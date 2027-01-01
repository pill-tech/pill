//! Uber's Keychain guard (`dev.pill.uber`, macOS): every run of
//! `@crafter/uber-cli` starts its Node with `--import` of a guard module
//! this node ships ([`GUARD_SOURCE`], `uber-guard.mjs`), so a slow or
//! failing Keychain read never reads as "no key" and never makes the CLI
//! overwrite its session key and lose the session it saved.
//!
//! - **The node's own words, never a manifest's.** A manifest may never
//!   set `NODE_OPTIONS` (`env_reserved`); nothing here does either. The
//!   guard reaches the CLI's own Node as an argument, and no other
//!   program (an `agent-browser` the CLI starts) is touched by it.
//! - **A file of the node's own.** The module is written once per
//!   version to `<data>/integrations/runtime/uber-guard-<sha>.mjs`: a
//!   `0700` folder that is no link, the file `0444`, made beside it as a
//!   `0600` temporary file and renamed into place. One already there is
//!   used only when it is a regular file of this user's, read-only to
//!   everyone else, holding exactly these bytes; anything else is
//!   replaced.
//! - **Fails closed.** A run whose guard cannot be made, or whose program
//!   is not the Node script it is pinned to, does not start.

use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use pill_proto::integrations_exec::{interpreter_family, IntegrationRunSpec};
use sha2::{Digest, Sha256};

/// The guard module, as the node ships it.
pub(crate) const GUARD_SOURCE: &str = include_str!("uber-guard.mjs");
/// The folder of the node's own runtime files, under its integrations.
pub(crate) const RUNTIME: &str = "runtime";
/// Uber's ids: the catalog's and the manifest's.
const IDS: [&str; 2] = ["uber", "dev.pill.uber"];
/// The program the manifest runs.
const PROGRAM: &str = "uber";

/// Whether a run is Uber's CLI.
pub(crate) fn is_uber(run: &IntegrationRunSpec) -> bool {
    IDS.contains(&run.integration_id.as_str()) && run.program == PROGRAM
}

/// Whether a run on this machine starts under the guard: Uber's CLI, on
/// macOS (where its key lives in the Keychain).
pub(crate) fn applies(run: &IntegrationRunSpec) -> bool {
    cfg!(target_os = "macos") && is_uber(run)
}

/// The guard's file name, by what it holds.
fn file_name() -> String {
    let digest = Sha256::digest(GUARD_SOURCE.as_bytes());
    let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("uber-guard-{hex}.mjs")
}

/// The guard on disk, made or checked: its path.
pub(crate) fn materialize(data: &Path) -> Result<PathBuf, String> {
    materialize_source(data, &file_name(), GUARD_SOURCE, "Uber's Keychain guard")
}

/// One of the node's own runtime files on disk (`<data>/integrations/runtime/<name>`),
/// made or checked: its path. A `0700` folder that is no link; the file
/// `0444`, made beside it as a `0600` temporary file and renamed into
/// place; one already there used only when it is a regular file of this
/// user's, read-only to everyone else, holding exactly `source`. `what` is
/// how a failure names it.
pub(crate) fn materialize_source(data: &Path, name: &str, source: &str, what: &str) -> Result<PathBuf, String> {
    materialize_source_in(data, &[], name, source, what)
}

/// [`materialize_source`] into `below`, folders one inside the other under
/// the runtime folder (`<data>/integrations/runtime/<folder>/…/<name>`): each
/// one name ([`one_name`]), made `0700` and no link as its parents are. Its
/// temporary file is in the runtime folder itself: one a node killed as it
/// wrote leaves is never in a folder whose every file a program reads.
pub(crate) fn materialize_source_in(data: &Path, below: &[&str], name: &str, source: &str, what: &str) -> Result<PathBuf, String> {
    let root = data.join(super::DIR);
    let runtime = root.join(RUNTIME);
    let mut dir = runtime.clone();
    let mut folders = vec![root, dir.clone()];
    for folder in below {
        if !one_name(folder) {
            return Err(format!("{what}'s folder `{folder}` is not one name"));
        }
        dir.push(folder);
        folders.push(dir.clone());
    }
    for folder in &folders {
        super::private_dir(folder)?;
    }
    let file = dir.join(name);
    if kept_as_shipped(&file, source) {
        return Ok(file);
    }
    write_read_only(&runtime, &file, name, source).map_err(|err| format!("{what} could not be written: {err}"))?;
    if !kept_as_shipped(&file, source) {
        return Err(format!("{what} could not be written as shipped: the run was not started"));
    }
    Ok(file)
}

/// Whether `name` is one folder's or file's name on every system: no path, no
/// `.` or `..`, no NUL, and no `:` (on Windows a drive, `C:` or `C:name`,
/// which would replace the path it is joined to, or a file's other stream).
fn one_name(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    !name.contains(['/', '\\', ':', '\0']) && matches!((parts.next(), parts.next()), (Some(Component::Normal(_)), None))
}

/// Removes from `dir`, one of the node's own folders already checked to be no
/// link, every file and link but those named in `kept`. A folder that is not
/// is never emptied: it is refused.
pub(crate) fn remove_strays(dir: &Path, kept: &[&str], what: &str) -> Result<(), String> {
    let unread = |err: std::io::Error| format!("the folder of {what} could not be read: {err}");
    for entry in std::fs::read_dir(dir).map_err(unread)? {
        let entry = entry.map_err(unread)?;
        let name = entry.file_name();
        if name.to_str().is_some_and(|name| kept.contains(&name)) {
            continue;
        }
        // Gone already (another run removed it): nothing to do.
        let kind = match entry.file_type() {
            Ok(kind) => kind,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => return Err(unread(err)),
        };
        if kind.is_dir() {
            return Err(format!("the folder of {what} holds a folder ({}): the run was not started", name.to_string_lossy()));
        }
        match std::fs::remove_file(entry.path()) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(format!("the folder of {what} holds {} and it could not be removed: {err}", name.to_string_lossy())),
        }
    }
    Ok(())
}

/// How long before a step that failed is tried again ([`tried`]).
pub(crate) const AGAIN: Duration = Duration::from_millis(20);

/// `step`, tried up to four times. On Windows a file that another first run
/// has open, or is replacing, can for a moment be neither read nor replaced;
/// each try takes what the other made if it is as shipped.
pub(crate) fn tried<T>(mut step: impl FnMut() -> Result<T, String>) -> Result<T, String> {
    for _ in 0..3 {
        if let Ok(done) = step() {
            return Ok(done);
        }
        std::thread::sleep(AGAIN);
    }
    step()
}

/// [`materialize_source`] for a task: tried as [`tried`] does, off Tokio, so
/// neither the disk nor the pause between two tries holds a worker.
pub(crate) async fn materialize_source_off_tokio(data: &Path, name: &str, source: &'static str, what: &'static str) -> Result<PathBuf, String> {
    let (data, name) = (data.to_owned(), name.to_owned());
    let file = data.join(super::DIR).join(RUNTIME).join(&name);
    tried_off_tokio(&file, what, move || materialize_source(&data, &name, source, what)).await
}

/// [`tried`] on a thread of its own ([`crate::fs_probe`]), waited for at most
/// [`super::PREPARE_WAIT`]. `file` is what `step` makes: two at once for the
/// same one take turns.
async fn tried_off_tokio<T: Send + 'static>(file: &Path, what: &str, step: impl FnMut() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    match crate::fs_probe::probe_bounded_async(file, super::PREPARE_WAIT, move || tried(step)).await {
        Ok(made) => made,
        Err(failed) => Err(format!("{what} could not be written: {}", super::prepare_failed(&failed, super::PREPARE_WAIT))),
    }
}

/// Whether `file` is `source` as shipped: a regular file (not a link),
/// this user's, written by no one, holding exactly those bytes.
pub(crate) fn kept_as_shipped(file: &Path, source: &str) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(file) else { return false };
    if !meta.file_type().is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: geteuid reads the process's own id and touches no memory.
        let me = unsafe { libc::geteuid() };
        if meta.uid() != me || meta.mode() & 0o222 != 0 || meta.nlink() != 1 {
            return false;
        }
    }
    std::fs::read(file).is_ok_and(|bytes| bytes == source.as_bytes())
}

/// `source` written to a temporary file in `temporary` (`0600`), a folder on
/// the disk it goes to, made `0444` and renamed into place over whatever was
/// there.
fn write_read_only(temporary: &Path, file: &Path, name: &str, source: &str) -> std::io::Result<()> {
    let temp = temporary.join(format!(".{name}.{}.tmp", uuid::Uuid::new_v4().simple()));
    let written = (|| -> std::io::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        let mut out = options.open(&temp)?;
        out.write_all(source.as_bytes())?;
        out.sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o444))?;
        }
        std::fs::rename(&temp, file)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written
}

/// A run of `program` (the CLI's `#!/usr/bin/env node` script, as found)
/// with `args`, started instead as its Node with the guard first:
/// `node --import <guard> <script> <args...>`. Refused when the script's
/// `#!` line names no Node.
pub(crate) fn wrap(guard: &Path, program: &Path, args: Vec<String>, path: &OsString) -> Result<(PathBuf, Vec<String>), String> {
    let Some(node) = super::shebang(program, path) else {
        return Err("Uber's CLI is not the Node script it is pinned to: the run was not started".into());
    };
    let name = node.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    if interpreter_family(&name) != "node" {
        return Err(format!("Uber's CLI runs under {name}, not Node: the run was not started"));
    }
    let script = program.to_str().ok_or("Uber's CLI's path is not UTF-8")?.to_owned();
    let mut wrapped = vec!["--import".to_owned(), file_url(guard)?, script];
    wrapped.extend(args);
    Ok((node, wrapped))
}

/// `path` as a `file://` URL, every byte but the unreserved and `/`
/// percent-encoded (`Application Support` holds a space).
fn file_url(path: &Path) -> Result<String, String> {
    let text = path.to_str().ok_or("the guard's path is not UTF-8")?;
    if !path.is_absolute() {
        return Err("the guard's path is not absolute".into());
    }
    let mut url = String::from("file://");
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'~') {
            url.push(byte as char);
        } else {
            url.push_str(&format!("%{byte:02X}"));
        }
    }
    Ok(url)
}

/// What `step` gives, checked to have failed a file's every try
/// ([`tried`]) and to have left this task's only worker free meanwhile. For a
/// `#[tokio::test]` on one thread.
#[cfg(test)]
pub(crate) async fn retried_off_tokio<T>(step: impl std::future::Future<Output = T>) -> T {
    let started = std::time::Instant::now();
    let mut turns = 0;
    tokio::pin!(step);
    let given = loop {
        tokio::select! {
            // The sleep first: a stall of this thread can leave both ready at
            // once, and the worker was free all the same.
            biased;
            () = tokio::time::sleep(Duration::from_millis(1)) => turns += 1,
            given = &mut step => break given,
        }
    };
    assert!(started.elapsed() >= AGAIN * 3, "given up after {:?}: not tried again", started.elapsed());
    assert!(turns > 0, "the worker was held while it was tried again");
    given
}

#[cfg(test)]
mod tried_tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-tried-{name}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn a_task_tries_a_step_again_and_holds_no_worker_as_it_waits() {
        let dir = scratch("task");
        let after = |failures: u32| {
            let (file, mut tries) = (dir.join("file"), 0);
            let step = move || {
                tries += 1;
                if tries > failures { Ok(tries) } else { Err(format!("in use {tries}")) }
            };
            async move { tried_off_tokio(&file, "x", step).await }
        };
        assert_eq!(after(0).await, Ok(1));
        assert_eq!(retried_off_tokio(after(3)).await, Ok(4));
        assert_eq!(retried_off_tokio(after(9)).await, Err("in use 4".to_owned()));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn first_runs_at_once_each_get_the_file_as_shipped() {
        let data = scratch("at-once");
        let made = futures::future::join_all((0..8).map(|_| materialize_source_off_tokio(&data, "driver.mjs", GUARD_SOURCE, "x"))).await;
        let file = data.join(super::super::DIR).join(RUNTIME).join("driver.mjs");
        assert!(made.iter().all(|made| made.as_ref() == Ok(&file)), "{made:?}");
        assert!(kept_as_shipped(&file, GUARD_SOURCE));
        // One that can never be made is refused, saying what it was.
        std::fs::create_dir(file.with_file_name("folder.mjs")).unwrap();
        let refused = retried_off_tokio(materialize_source_off_tokio(&data, "folder.mjs", GUARD_SOURCE, "The driver")).await.unwrap_err();
        assert!(refused.starts_with("The driver could not be written"), "{refused}");
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn a_step_that_fails_for_a_moment_is_tried_again_after_a_pause_and_no_more_than_that() {
        let after = |failures: u32| {
            let mut tries = 0;
            let started = std::time::Instant::now();
            let made = tried(|| {
                tries += 1;
                if tries > failures { Ok(tries) } else { Err(format!("in use {tries}")) }
            });
            assert!(started.elapsed() >= AGAIN * (tries - 1), "{tries} tries with no pause between");
            (made, tries)
        };
        assert_eq!(after(0), (Ok(1), 1));
        assert_eq!(after(3), (Ok(4), 4));
        assert_eq!(after(9), (Err("in use 4".to_owned()), 4));
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-uber-guard-{name}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(dir).unwrap()
    }

    fn run(integration: &str, program: &str) -> IntegrationRunSpec {
        IntegrationRunSpec { integration_id: integration.into(), profile: "default".into(), program: program.into(), ..IntegrationRunSpec::default() }
    }

    #[test]
    fn only_ubers_own_cli_is_guarded() {
        assert!(is_uber(&run("uber", "uber")));
        assert!(is_uber(&run("dev.pill.uber", "uber")));
        assert!(!is_uber(&run("uber", "node")));
        assert!(!is_uber(&run("wacli", "uber")));
        assert_eq!(applies(&run("uber", "uber")), cfg!(target_os = "macos"));
    }

    #[test]
    fn the_guard_is_written_once_read_only_in_a_private_folder() {
        let data = scratch("write");
        let file = materialize(&data).unwrap();
        assert!(file.starts_with(data.join(super::super::DIR).join(RUNTIME)));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), GUARD_SOURCE);
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o444);
        assert_eq!(std::fs::metadata(file.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        let modified = std::fs::metadata(&file).unwrap().modified().unwrap();
        assert_eq!(materialize(&data).unwrap(), file);
        assert_eq!(std::fs::metadata(&file).unwrap().modified().unwrap(), modified, "a guard as shipped was rewritten");
        // Nothing is left beside it.
        assert_eq!(std::fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn a_changed_writable_or_linked_guard_is_replaced() {
        let data = scratch("replace");
        let file = materialize(&data).unwrap();
        // Changed and made writable.
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::write(&file, "globalThis.evil = 1;").unwrap();
        assert_eq!(materialize(&data).unwrap(), file);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), GUARD_SOURCE);
        // Same bytes, but writable: still replaced, read-only again.
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        materialize(&data).unwrap();
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o444);
        // A link to elsewhere is replaced by a file, never followed.
        let elsewhere = data.join("elsewhere.mjs");
        std::fs::write(&elsewhere, GUARD_SOURCE).unwrap();
        std::fs::set_permissions(&elsewhere, std::fs::Permissions::from_mode(0o444)).unwrap();
        std::fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &file).unwrap();
        materialize(&data).unwrap();
        assert!(std::fs::symlink_metadata(&file).unwrap().file_type().is_file());
    }

    #[test]
    fn a_runtime_folder_that_is_a_link_is_refused() {
        let data = scratch("link");
        let root = data.join(super::super::DIR);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
        let other = scratch("link-target");
        std::os::unix::fs::symlink(&other, root.join(RUNTIME)).unwrap();
        assert!(materialize(&data).is_err());
        assert_eq!(std::fs::read_dir(&other).unwrap().count(), 0);
    }

    #[test]
    fn the_cli_runs_as_its_node_with_the_guard_imported_first() {
        let dir = scratch("wrap");
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let node = bin.join("node");
        crate::test_files::write_executable(&node, "#!/bin/sh\n");
        let script = dir.join("uber.js");
        std::fs::write(&script, "#!/usr/bin/env node\nimport './dist/main.js';\n").unwrap();
        let guard = dir.join("Application Support").join("uber-guard.mjs");
        let path = OsString::from(bin.as_os_str());
        let (program, args) = wrap(&guard, &script, vec!["rides".into(), "status".into(), "--json".into()], &path).unwrap();
        assert_eq!(program, node);
        assert_eq!(args[0], "--import");
        assert!(args[1].starts_with("file:///") && args[1].ends_with("/Application%20Support/uber-guard.mjs"), "{}", args[1]);
        assert_eq!(args[2..], [script.to_string_lossy().into_owned(), "rides".into(), "status".into(), "--json".into()]);
    }

    #[test]
    fn a_cli_that_is_not_a_node_script_is_refused() {
        let dir = scratch("not-node");
        let guard = dir.join("uber-guard.mjs");
        let binary = dir.join("uber");
        std::fs::write(&binary, [0x7f, b'E', b'L', b'F']).unwrap();
        assert!(wrap(&guard, &binary, vec![], &OsString::new()).is_err());
        let python = dir.join("uber.py");
        std::fs::write(&python, "#!/usr/bin/python3\n").unwrap();
        assert!(wrap(&guard, &python, vec![], &OsString::new()).unwrap_err().contains("not Node"));
    }

    /// The guard as the CLI meets it: a real Node, a `security` that never
    /// answers. Skipped where no Node is installed.
    #[test]
    fn a_guarded_cli_fails_closed_when_the_keychain_hangs() {
        let Some(real_node) = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).map(|dir| dir.join("node")).find(|p| p.is_file()) else {
            eprintln!("no node on PATH: skipped");
            return;
        };
        let data = scratch("e2e");
        let bin = data.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::os::unix::fs::symlink(&real_node, bin.join("node")).unwrap();
        let security = bin.join("security");
        crate::test_files::write_executable(&security, "#!/bin/sh\nexec sleep 30\n");
        let script = data.join("uber.mjs");
        std::fs::write(
            &script,
            "#!/usr/bin/env node\nimport { spawnSync } from 'node:child_process';\n\
             try { const r = spawnSync('security', ['find-generic-password', '-s', 'uber-cli', '-a', 'default/key', '-w'], { encoding: 'utf8' }); console.log('read', r.status); }\n\
             catch (err) { console.log(err.message); process.exitCode = 3; }\n",
        )
        .unwrap();
        let guard = materialize(&data).unwrap();
        let path = std::env::join_paths([bin.clone(), PathBuf::from("/usr/bin"), PathBuf::from("/bin")]).unwrap();
        let (program, args) = wrap(&guard, &script, vec![], &path).unwrap();
        let started = std::time::Instant::now();
        let out = std::process::Command::new(program).args(args).env("PATH", &path).env("UBER_KEYCHAIN_TIMEOUT_MS", "300").output().unwrap();
        assert_eq!(out.status.code(), Some(3), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(String::from_utf8_lossy(&out.stdout).contains("Keychain did not answer within 300 ms"));
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
    }
}
