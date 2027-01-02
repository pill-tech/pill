//! A run's temporary folder, and the one a tool keeps its Unix sockets in,
//! where their paths are short.
//!
//! A Unix socket's path holds 103 bytes on macOS and 107 on Linux. A
//! profile's own `tmp` is already past that under the default data folder
//! once Chrome adds its own (`/.org.chromium.Chromium.XXXXXX/SingletonSocket`):
//! it refuses to start (`Socket path too long`), and Lighthouse waits for it
//! for ever. So on Unix both are in one folder of the profile's own, in this
//! user's one folder of Pill's in the system's temporary one:
//! `/var/tmp/pill-<uid>/<16 hex>/{t,s}`, at most [`SHORT_DIR_MOST`] bytes.
//!
//! - **Pill's own data, wherever it lies.** What is in them (Chrome's
//!   cookies) was behind the walls around Pill's data while it was in the
//!   profile's folder, and still is: every name this user's folder may have
//!   ([`parents`]) is one of Pill's roots on this machine
//!   ([`crate::drive::pill_data_roots`]), made yet or not, so no agent
//!   lists, reads, searches or writes in it, nor makes it first. Not one
//!   somebody else holds, which no run is ever given: a link another user put
//!   there would wall whatever it leads to.
//! - **As private as the profile's folder.** `0700` from the start, never a
//!   link, and this user's own: it is made in a folder others write in, so one
//!   somebody else made at its name is never taken, nor one put there by a
//!   link; the next name is ([`NAMES_TRIED`]).
//! - **Two for each profile.** A run from this machine and a call from
//!   elsewhere never share one ([`For`]): this machine's own runs are not
//!   confined, and a browser one of them left running answers whoever
//!   reaches its socket. Not where no short one can be made either: then both
//!   are in the node's data ([`KEPT`]), beside the profiles and never in one,
//!   as a call from elsewhere may write all of its profile's folder. A call
//!   kept from its profile's folder ([`KEPT_APART`]) has neither: its run has
//!   its own, short for a tool that opens a browser alone, and gone with it
//!   ([`make_once`]).
//! - **Kept between runs**, as the profile's `tmp` was (Agent Browser's
//!   browser outlives the call that opened it), and removed with the profile
//!   ([`remove`]). What is left when Pill's data was deleted by hand, or a
//!   removal cut short, goes at a node's next start ([`sweep`]), from
//!   [`KEPT`] too. Every node of this user's keeps its own here, so each
//!   folder says which it is of ([`OWNER`]).
//! - **Not where nothing may be run** (`noexec`, as hardened Linux machines
//!   mount `/var/tmp`): a tool that unpacks a helper in its `TMPDIR` and runs
//!   it could not, so its folders are in the node's data there. But for the
//!   tools that open a browser ([`OPENS_BROWSER`]), which run nothing from it
//!   and do not start where its path is long.
//!
//! Not `/tmp`, where `/var/tmp` cannot be used: a child the node starts on
//! Linux is let write in `/tmp` whole only while nothing in it is walled
//! (`data_walls::clear_of`).

use std::path::PathBuf;

use super::*;

/// The most bytes [`Dirs::tmp`] and [`Dirs::sockets`] may be where they are
/// short: what Chrome adds (46) and more still fits a Unix socket's path on
/// macOS (103).
#[cfg_attr(not(unix), allow(dead_code))]
pub(super) const SHORT_DIR_MOST: usize = 55;

/// The folder of the node's integrations they are in where no short one can
/// be made: too long a path for a socket, and right for everything else.
pub(crate) const KEPT: &str = "temporary";

/// The programs that keep a Unix socket where a variable says, by catalog
/// id: Agent Browser's service, in `~/.agent-browser` without it, which a
/// call from elsewhere may not touch on macOS (`File exists (os error 17)`).
const SOCKET_DIR_ENV: &[(&str, &str)] = &[("agent-browser", "AGENT_BROWSER_SOCKET_DIR")];

/// The tools that open a browser on this machine, by catalog id: Chrome puts
/// a socket in its `TMPDIR` and nothing it runs, so a short one is right for
/// them where nothing may be run from it too. (Quarto draws a document's
/// Mermaid diagrams in one for PDF and Word. What the document's own code
/// builds in its `TMPDIR` and loads is refused there, as it is outside Pill.)
///
/// Before a tool written in Python is added to [`KEPT_APART`]: its calls from
/// elsewhere have their `TMPDIR` in the node's data, a long path, unless it is
/// here. `multiprocessing`'s `forkserver`, the default on Linux from Python
/// 3.14, puts a Unix socket there, which fits on Linux where `TMPDIR` is at most
/// 75 bytes (it adds 32, of the 107 a path may be). Past that 3.12 fails
/// (`AF_UNIX path too long`), and 3.14 goes to `/tmp`, no folder of the run's.
#[cfg(unix)]
const OPENS_BROWSER: &[&str] = &["agent-browser", "excalidraw", "lighthouse", "playwright", "quarto"];

/// Whether `integration` is one of [`OPENS_BROWSER`], spaces around its id or
/// not.
#[cfg(unix)]
fn opens_browser(integration: &str) -> bool {
    OPENS_BROWSER.contains(&integration.trim())
}

/// The file in a profile's short folder that says whose it is ([`Owner`]):
/// the number of the disk the node's data folder is on, a space, that folder
/// as it really is, and a line break (one without it was cut short, and says
/// nothing). One made before the number was kept has the folder alone. The
/// number is first so that a node from then, which takes all of it for a
/// folder's path, finds none here and leaves it. Beside `t` and `s`, where no
/// confined run writes.
#[cfg(unix)]
const OWNER: &str = "node";

/// How long a node's start waits to be told of another node's data folder: a
/// disk that does not answer never holds it.
#[cfg(unix)]
const OWNER_WAIT: std::time::Duration = std::time::Duration::from_millis(500);

/// The variable `integration` is told its sockets' folder in, where it has
/// one: spaces around its id or not, as its profile's folder is found.
pub(super) fn socket_dir_env(integration: &str) -> Option<&'static str> {
    SOCKET_DIR_ENV.iter().find(|(id, _)| *id == integration.trim()).map(|(_, var)| *var)
}

/// Whose runs a folder is for: never one for both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum For {
    /// This machine's own runs, and its owner's steps: not confined.
    ThisMachine,
    /// Calls from elsewhere, held in the OS's sandbox.
    Elsewhere,
}

impl For {
    pub(super) fn of(proxied: bool) -> For {
        if proxied { For::Elsewhere } else { For::ThisMachine }
    }
}

/// A profile's folders. A confined run writes in the two alone, never in the
/// one both are in, so it never puts a link where one of them was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Dirs {
    /// Its `TMPDIR`.
    pub(super) tmp: PathBuf,
    /// Its Unix sockets'.
    pub(super) sockets: PathBuf,
}

/// The system's temporary folder this user's is in: on disk, where `/tmp` is
/// often memory, as a render's temporary files are large.
#[cfg(unix)]
const BASE: &str = "/var/tmp";

/// How many names this user's folder may have: another user who guessed the
/// first is stepped around.
#[cfg(unix)]
const NAMES_TRIED: u32 = 4;

/// Every folder this user's short ones are or may yet be in, the one used
/// first: what the walls around Pill's data hold
/// ([`crate::drive::pill_data_roots`]). By the system's own name for it
/// (`/private/var/tmp` on macOS). None where there are no short ones.
///
/// Only a name where nothing is, or this user's own plain folder: what
/// somebody else put at one (a link, above all) is never used
/// ([`make_in`]), so nothing of Pill's is there. It is left out here, and
/// not by the walls, as each of them follows a root's links.
pub(crate) fn parents() -> Vec<PathBuf> {
    #[cfg(unix)]
    {
        ours_in(&base())
    }
    #[cfg(not(unix))]
    {
        Vec::new()
    }
}

/// Every name [`parents`] may ever give, whatever is there now: for walls
/// made once and kept ([`crate::data_walls::DataWalls`]), where a link that
/// is at one may be gone, and Pill's folder there, by the time they hold.
/// Names alone: whoever takes them follows no link at them.
pub(crate) fn names() -> Vec<PathBuf> {
    #[cfg(unix)]
    {
        names_in(&base())
    }
    #[cfg(not(unix))]
    {
        Vec::new()
    }
}

/// Where this user's folder is: [`BASE`], and in a test a folder of the test
/// run's own in it, gone as it ends.
#[cfg(unix)]
fn base() -> PathBuf {
    #[cfg(test)]
    {
        tests::base_here()
    }
    #[cfg(not(test))]
    {
        PathBuf::from(BASE)
    }
}

/// The names of [`names_in`] that are this user's, or nobody's yet.
#[cfg(unix)]
fn ours_in(base: &Path) -> Vec<PathBuf> {
    let free = |name: &Path| std::fs::symlink_metadata(name).is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound);
    names_in(base).into_iter().filter(|name| free(name) || mine(name)).collect()
}

/// Every name this user's folder may have in `base`, whatever is there.
#[cfg(unix)]
fn names_in(base: &Path) -> Vec<PathBuf> {
    let base = std::fs::canonicalize(base).unwrap_or_else(|_| base.to_path_buf());
    let uid = me();
    (0..NAMES_TRIED).map(|nth| base.join(if nth == 0 { format!("pill-{uid}") } else { format!("pill-{uid}-{nth}") })).collect()
}

/// The name of a profile's folder in this user's. Made of the profile, whose
/// runs it is for and the node's data folder, so two nodes of a user never
/// share one.
#[cfg(unix)]
fn name(data: &Path, integration: &str, profile: &str, whose: For) -> String {
    use sha2::{Digest, Sha256};
    use std::os::unix::ffi::OsStrExt;
    let data = std::fs::canonicalize(data).unwrap_or_else(|_| data.to_path_buf());
    let mut seed = Sha256::new();
    for part in [data.as_os_str().as_bytes(), integration.as_bytes(), profile.as_bytes(), format!("{whose:?}").as_bytes()] {
        // Each with its length: no two profiles are ever one run of bytes.
        seed.update((part.len() as u64).to_le_bytes());
        seed.update(part);
    }
    seed.finalize().iter().take(8).map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(unix)]
fn me() -> u32 {
    // SAFETY: no arguments, and it never fails.
    unsafe { libc::geteuid() }
}

/// Whether a private folder made in `base` stays this user's: it is the
/// system's or this user's own, and, where others write in it, one that lets
/// nobody rename or remove another's (the sticky bit).
#[cfg(unix)]
fn usable_base(base: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(base).is_ok_and(|meta| {
        let held = meta.mode() & 0o022 == 0 || meta.mode() & 0o1000 != 0;
        meta.is_dir() && held && (meta.uid() == 0 || meta.uid() == me())
    })
}

/// Whether nothing in `base` may be run, by how the disk it is on is
/// mounted. Asked on Linux alone, where hardening guides mount it so.
#[cfg(unix)]
fn noexec(base: &Path) -> bool {
    #[cfg(test)]
    if tests::NOEXEC_HERE.get() {
        return true;
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::ffi::OsStrExt;
        let Ok(path) = std::ffi::CString::new(base.as_os_str().as_bytes()) else { return false };
        // SAFETY: a zeroed `statvfs` is a valid value to fill.
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: a NUL-ended path and a `statvfs` of our own to fill.
        unsafe { libc::statvfs(path.as_ptr(), &mut stat) == 0 && stat.f_flag & libc::ST_NOEXEC != 0 }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = base;
        false
    }
}

/// Whether `dir` is there as a plain folder of this user's own.
#[cfg(unix)]
fn mine(dir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::symlink_metadata(dir).is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink() && meta.uid() == me())
}

/// The folders of `profile` of `integration`, made where they are not there:
/// short ones, else ones in the node's data. Off Unix, where a run's sandbox is
/// another and no socket has a path, one in `dir`: the profile's own folder for
/// a call from elsewhere, and for a run from this machine the one such a call
/// never has ([`local_state`]).
pub(super) fn make(data: &Path, integration: &str, profile: &str, dir: &Path, whose: For) -> Result<Dirs, String> {
    #[cfg(unix)]
    {
        let _ = dir;
        make_in(&base(), data, integration, profile, whose)
    }
    #[cfg(not(unix))]
    {
        let _ = (data, integration, profile);
        let tmp = dir.join(if whose == For::Elsewhere { "tmp-elsewhere" } else { "tmp" });
        private_dir(&tmp)?;
        Ok(Dirs { sockets: tmp.clone(), tmp })
    }
}

/// One run's short folder, gone with it. One left by a node that did not stop
/// goes at its next start, as no profile's is named so ([`sweep`]).
#[cfg_attr(not(unix), allow(dead_code))]
pub(super) struct Once(PathBuf);

impl Drop for Once {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Err(err) = remove_one(&self.0) {
            tracing::warn!(folder = %self.0.display(), "a run's short temporary folder could not be removed: tried again at the next start: {err}");
        }
    }
}

/// The folders of one run alone, of `integration`, nothing of which is its
/// profile's: in `own`, the run's own folder, but short for a tool that opens a
/// browser ([`OPENS_BROWSER`]), and then removed as [`Once`] is dropped.
pub(super) fn make_once(data: &Path, integration: &str, own: &Path) -> Result<(Dirs, Option<Once>), String> {
    #[cfg(unix)]
    {
        make_once_in(&base(), data, integration, own)
    }
    #[cfg(not(unix))]
    {
        let _ = (data, integration);
        Ok((in_own(own)?, None))
    }
}

#[cfg(unix)]
fn make_once_in(base: &Path, data: &Path, integration: &str, own: &Path) -> Result<(Dirs, Option<Once>), String> {
    if opens_browser(integration) {
        let name = uuid::Uuid::new_v4().simple().to_string().split_off(16);
        if let Some(dirs) = short_in(base, data, integration, &name) {
            let once = dirs.tmp.parent().map(|dir| Once(dir.to_path_buf()));
            return Ok((dirs, once));
        }
        tracing::warn!(integration, "no short temporary folder could be made for a run: a browser it opens may not start");
    }
    Ok((in_own(own)?, None))
}

/// [`Dirs`] in `own`, a run's own folder.
fn in_own(own: &Path) -> Result<Dirs, String> {
    let dirs = Dirs { tmp: own.join("tmp"), sockets: own.join("s") };
    private_dir(&dirs.tmp)?;
    private_dir(&dirs.sockets)?;
    Ok(dirs)
}

#[cfg(unix)]
fn make_in(base: &Path, data: &Path, integration: &str, profile: &str, whose: For) -> Result<Dirs, String> {
    let name = name(data, integration, profile, whose);
    if let Some(dirs) = short_in(base, data, integration, &name) {
        return Ok(dirs);
    }
    if usable_base(base) && !may_be_short(base, integration) {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::info!(base = %base.display(), "nothing may be run from the system's temporary folder (noexec): the tools that open no browser have theirs in the node's data"));
    } else {
        tracing::warn!(integration, "no short temporary folder could be made for a run: a tool that opens a Unix socket there may not start");
    }
    let kept = data.join(DIR).join(KEPT);
    private_dir(&data.join(DIR))?;
    let dirs = Dirs { tmp: kept.join(&name).join("t"), sockets: kept.join(&name).join("s") };
    made_in(&kept, &name, &dirs)?;
    Ok(dirs)
}

/// Whether the folders of `integration` are right in `base`, by what may be
/// run from it ([`noexec`]).
#[cfg(unix)]
fn may_be_short(base: &Path, integration: &str) -> bool {
    opens_browser(integration) || !noexec(base)
}

/// The short folders named `name`, for a run of `integration`, made where they
/// are not there: none where none can be.
#[cfg(unix)]
fn short_in(base: &Path, data: &Path, integration: &str, name: &str) -> Option<Dirs> {
    if usable_base(base) && may_be_short(base, integration) {
        for parent in names_in(base) {
            let dirs = Dirs { tmp: parent.join(name).join("t"), sockets: parent.join(name).join("s") };
            if dirs.tmp.as_os_str().len() > SHORT_DIR_MOST {
                break;
            }
            // Made, or there already: this user's own either way, looked at
            // after. In a folder that keeps others' hands off it, what is
            // this user's now stays so.
            if private_dir_make(&parent).is_ok() && mine(&parent) && made_in(&parent, name, &dirs).is_ok() {
                if let Err(err) = say_owner(&parent.join(name), data) {
                    tracing::warn!(integration, "a short temporary folder does not say whose it is, so it is left behind if its profile's data is deleted by hand: {err}");
                }
                return Some(dirs);
            }
        }
    }
    None
}

/// `parent`, the profile's folder `name` in it and `dirs` in that, each
/// `0700` and never a link.
#[cfg(unix)]
fn made_in(parent: &Path, name: &str, dirs: &Dirs) -> Result<(), String> {
    [parent, &parent.join(name), &dirs.tmp, &dirs.sockets].into_iter().try_for_each(private_dir)
}

/// Removes every one of a removed profile's folders, both whose runs they
/// were for, the short ones and those in the node's data: each only where it
/// is this user's own plain folder, never through a link.
pub(super) fn remove(data: &Path, integration: &str, profile: &str) -> Result<(), String> {
    #[cfg(unix)]
    {
        remove_in(&base(), data, integration, profile)
    }
    #[cfg(not(unix))]
    {
        let _ = (data, integration, profile);
        Ok(())
    }
}

#[cfg(unix)]
fn remove_in(base: &Path, data: &Path, integration: &str, profile: &str) -> Result<(), String> {
    let mut failed = None;
    for parent in names_in(base).into_iter().chain([data.join(DIR).join(KEPT)]).filter(|parent| mine(parent)) {
        for whose in [For::ThisMachine, For::Elsewhere] {
            let dir = parent.join(name(data, integration, profile, whose));
            if mine(&dir)
                && let Err(err) = remove_one(&dir)
            {
                failed = Some(format!("the profile's temporary files could not be removed: {err}"));
            }
        }
    }
    failed.map_or(Ok(()), Err)
}

/// Removes a profile's folder `dir`, following no link in it, however deep a
/// run made what is there. What says whose it is goes last: one that could
/// not all be removed is tried again at the next start.
#[cfg(unix)]
fn remove_one(dir: &Path) -> std::io::Result<()> {
    use pill_platform::sealed_root::at::remove_tree;
    remove_tree(&dir.join("t"))?;
    remove_tree(&dir.join("s"))?;
    remove_tree(dir)
}

/// Writes in the short folder `dir` that it is of the node whose data is
/// `data`, and the disk that is on, unless it says so.
#[cfg(unix)]
fn say_owner(dir: &Path, data: &Path) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;
    let data = std::fs::canonicalize(data)?;
    let disk = std::fs::metadata(&data)?.dev();
    let now = Owner { data, disk: Some(disk) };
    if owner(dir).as_ref() == Some(&now) {
        return Ok(());
    }
    let file = dir.join(OWNER);
    match std::fs::remove_file(&file) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err),
        _ => {}
    }
    let mut said = format!("{disk} ").into_bytes();
    said.extend_from_slice(now.data.as_os_str().as_bytes());
    said.push(b'\n');
    match pill_platform::sealed_root::create_new_no_follow(&file, 0o600) {
        Ok(mut file) => file.write_all(&said),
        // Another run of the profile's says it.
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(err) => Err(err),
    }
}

/// Whose a short folder is.
#[cfg(unix)]
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Owner {
    /// Its node's data folder, as it really is.
    pub(super) data: PathBuf,
    /// The disk that was on (`st_dev`), where it says.
    disk: Option<u64>,
}

/// Whose the short folder `dir` is, where it says ([`OWNER`]).
#[cfg(unix)]
pub(super) fn owner(dir: &Path) -> Option<Owner> {
    use std::io::Read;
    use std::os::unix::ffi::OsStringExt;
    let file = pill_platform::sealed_root::open_no_follow(std::fs::OpenOptions::new().read(true), &dir.join(OWNER), true).ok()?;
    if !file.metadata().is_ok_and(|meta| meta.is_file()) {
        return None;
    }
    let mut said = Vec::new();
    file.take(64 << 10).read_to_end(&mut said).ok()?;
    if said.pop() != Some(b'\n') {
        return None;
    }
    let disk = if said.starts_with(b"/") {
        None
    } else {
        let end = said.iter().position(|byte| *byte == b' ')?;
        let disk = std::str::from_utf8(&said[..end]).ok()?.parse().ok()?;
        said.drain(..=end);
        Some(disk)
    };
    Some(Owner { data: PathBuf::from(std::ffi::OsString::from_vec(said)), disk }).filter(|owner| owner.data.is_absolute())
}

/// At a node's start, before any run: removes the short folders whose profile
/// is gone, those of the node whose data is `data` and those of a node whose
/// data was deleted ([`deleted`]), then this user's own folder if that leaves
/// it empty. One that does not say whose it is, or is another node's, is left:
/// their names alone tell nothing. Those in `data` itself ([`KEPT`]) are this
/// node's without saying so. Never through a link, nor in what is not this
/// user's own. Never fatal; says how many were removed.
pub(super) fn sweep(data: &Path) -> usize {
    #[cfg(unix)]
    {
        sweep_in(&base(), data)
    }
    #[cfg(not(unix))]
    {
        let _ = data;
        0
    }
}

#[cfg(unix)]
fn sweep_in(base: &Path, data: &Path) -> usize {
    let Ok(data) = std::fs::canonicalize(data) else { return 0 };
    let live = live(&data);
    let gone = |name: &std::ffi::OsStr| live.as_ref().is_some_and(|live| !name.to_str().is_some_and(|name| live.contains(name)));
    let mut removed = sweep_of(&data.join(DIR).join(KEPT), |_, name| gone(name));
    // Where others may rename what is this user's, what is looked at here
    // may be another folder by the time it is removed.
    if !usable_base(base) {
        return removed;
    }
    for parent in names_in(base) {
        removed += sweep_of(&parent, |dir, name| match owner(dir) {
            Some(owner) if owner.data == data => gone(name),
            Some(owner) => deleted(&owner),
            None => false,
        });
        // Only where nothing is left in it.
        if mine(&parent) {
            let _ = std::fs::remove_dir(&parent);
        }
    }
    removed
}

/// Removes every folder in `parent` that `orphan` says is one, by its path and
/// name: each only where it and `parent` are this user's own plain folders.
/// How many were.
#[cfg(unix)]
fn sweep_of(parent: &Path, orphan: impl Fn(&Path, &std::ffi::OsStr) -> bool) -> usize {
    if !mine(parent) {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(parent) else { return 0 };
    let mut removed = 0;
    for entry in entries.flatten() {
        let dir = entry.path();
        if !mine(&dir) || !orphan(&dir, &entry.file_name()) {
            continue;
        }
        match remove_one(&dir) {
            Ok(()) => removed += 1,
            Err(err) => tracing::warn!(folder = %dir.display(), "a removed profile's temporary files could not be removed: tried again at the next start: {err}"),
        }
    }
    removed
}

/// The names of the folders of every profile in the node's `data`, both whose
/// runs they are for. None where they cannot all be read: then no profile is
/// known to be gone.
#[cfg(unix)]
fn live(data: &Path) -> Option<std::collections::HashSet<String>> {
    let listed = |dir: &Path| match std::fs::read_dir(dir) {
        Ok(entries) => entries.map(|entry| entry.map(|entry| (entry.path(), entry.file_name()))).collect::<std::io::Result<Vec<_>>>().ok(),
        Err(err) if matches!(err.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => Some(Vec::new()),
        Err(_) => None,
    };
    let mut live = std::collections::HashSet::new();
    for (dir, integration) in listed(&data.join(DIR).join(PROFILES))? {
        for (_, profile) in listed(&dir)? {
            if let (Some(integration), Some(profile)) = (integration.to_str(), profile.to_str()) {
                live.extend([For::ThisMachine, For::Elsewhere].map(|whose| name(data, integration, profile, whose)));
            }
        }
    }
    Some(live)
}

/// Whether the data folder of the node `owner` was deleted ([`is_deleted`]),
/// waiting at most [`OWNER_WAIT`]: on a disk that does not answer by then, or
/// one not known ([`Owner::disk`]), it was not.
#[cfg(unix)]
fn deleted(owner: &Owner) -> bool {
    let Some(disk) = owner.disk else { return false };
    let data = owner.data.clone();
    crate::fs_probe::probe_bounded(&owner.data, OWNER_WAIT, move || is_deleted(&data, disk)).unwrap_or_else(|_| {
        tracing::warn!(data = %owner.data.display(), "another node's data folder did not answer: its temporary files are kept until the next start");
        false
    })
}

/// Whether the node's data folder `data` was deleted, and is not on a disk
/// that is not here now: it is not there, it was not where disks are mounted,
/// and the nearest folder above it that is there is on the `disk` it was on,
/// and is this user's own or a temporary one. In doubt it was not.
#[cfg(unix)]
fn is_deleted(data: &Path, disk: u64) -> bool {
    use std::os::unix::fs::MetadataExt;
    const DISKS: [&str; 4] = ["/Volumes", "/mnt", "/media", "/run/media"];
    let absent = |err: &std::io::Error| err.kind() == std::io::ErrorKind::NotFound;
    if DISKS.iter().any(|disks| data.starts_with(disks)) || !std::fs::symlink_metadata(data).is_err_and(|err| absent(&err)) {
        return false;
    }
    for above in data.ancestors().skip(1) {
        match std::fs::metadata(above) {
            Ok(meta) => return above.parent().is_some() && meta.dev() == disk && (meta.uid() == me() || meta.mode() & 0o1000 != 0),
            Err(err) if absent(&err) => {}
            Err(_) => return false,
        }
    }
    false
}

#[cfg(all(test, unix))]
pub(crate) mod tests {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;

    thread_local! {
        /// The folder this user's is in instead of [`base_here`]'s own, on
        /// this thread, for a test of what the walls make of another user's
        /// link.
        static BASE_HERE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
        /// Whether [`noexec`] says so of any folder, on this thread.
        pub(super) static NOEXEC_HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// The folder this user's is in, in a test: one of this test process's
    /// own in the system's, so no test leaves anything in the person's, nor
    /// meets what is there. Removed as the process ends.
    pub(super) fn base_here() -> PathBuf {
        static OWN: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        extern "C" fn remove_own() {
            if let Some(own) = OWN.get() {
                let _ = std::fs::remove_dir_all(own);
            }
        }
        if let Some(base) = BASE_HERE.with_borrow(Clone::clone) {
            return base;
        }
        OWN.get_or_init(|| {
            let own = Path::new(BASE).join(format!("p{}", &uuid::Uuid::new_v4().simple().to_string()[..6]));
            private_dir_make(&own).unwrap();
            // SAFETY: a function that takes nothing and never unwinds.
            assert_eq!(unsafe { libc::atexit(remove_own) }, 0);
            own
        })
        .clone()
    }

    /// Runs `check` on this thread with the names in a folder of its own, a
    /// link to `target` at the first of them: given the names left, all not
    /// made yet.
    pub(crate) fn with_a_link_planted(target: &Path, check: impl FnOnce(&[PathBuf])) {
        struct Put(PathBuf);
        impl Drop for Put {
            fn drop(&mut self) {
                BASE_HERE.set(None);
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let put = Put(base());
        let names = names_in(&put.0);
        symlink(target, &names[0]).unwrap();
        BASE_HERE.set(Some(put.0.clone()));
        check(&names[1..]);
    }

    const BOTH: [For; 2] = [For::ThisMachine, For::Elsewhere];

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-short-{name}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(dir).unwrap()
    }

    /// A system's temporary folder to make short ones in, short itself.
    fn base() -> PathBuf {
        let base = PathBuf::from(format!("/tmp/{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
        std::fs::create_dir(&base).unwrap();
        std::fs::canonicalize(base).unwrap()
    }

    fn mode(path: &Path) -> u32 {
        std::fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
    }

    /// The longest a Unix socket's path may be, its closing NUL left out:
    /// macOS's, the shorter.
    const SUN_PATH: usize = 103;

    /// A real socket opens where Chrome puts its own, however long the
    /// node's data folder, integration and profile are.
    #[test]
    fn chromes_socket_fits_whatever_the_profiles_folder_is() {
        let deep = scratch("deep").join("a-long-home-folder-name".repeat(6));
        std::fs::create_dir_all(&deep).unwrap();
        let (integration, profile) = (&"i".repeat(60), &"p".repeat(60));
        let dir = deep.join("integrations/profiles").join(integration).join(profile);
        assert!(dir.join("tmp/.org.chromium.Chromium.AbCdEf/SingletonSocket").as_os_str().len() > SUN_PATH, "the profile's own is too long");
        let mut made = Vec::new();
        for whose in BOTH {
            let dirs = make(&deep, integration, profile, &dir, whose).unwrap();
            for folder in [&dirs.tmp, &dirs.sockets] {
                assert_eq!(mode(folder), 0o700, "{}", folder.display());
                assert!(folder.as_os_str().len() <= SHORT_DIR_MOST, "{}", folder.display());
                assert!(parents().iter().any(|parent| folder.starts_with(parent) && mode(parent) == 0o700), "in this user's one folder: {}", folder.display());
            }
            let chrome = dirs.tmp.join(".org.chromium.Chromium.AbCdEf");
            std::fs::create_dir(&chrome).unwrap();
            let socket = chrome.join("SingletonSocket");
            assert!(socket.as_os_str().len() <= SUN_PATH);
            std::os::unix::net::UnixListener::bind(&socket).unwrap();
            assert_eq!(make(&deep, integration, profile, &dir, whose).unwrap(), dirs, "the same on the next run");
            assert!(socket.exists(), "and what a browser left running keeps there is kept");
            made.push(dirs);
        }
        remove(&deep, integration, profile).unwrap();
        assert!(made.iter().all(|dirs| !dirs.tmp.exists() && !dirs.sockets.exists()));
    }

    /// A tool that opens a browser has a short folder of one run's own, new each
    /// time and gone with it; any other, or one with no short folder to be had,
    /// has the run's own folder, and nothing is left in the node's data. One a
    /// node that did not stop left goes at its next start.
    #[test]
    fn one_runs_own_folders_are_gone_with_it() {
        let (base, data, own) = (base(), scratch("once-data"), scratch("once-own"));
        for id in ["lighthouse", " excalidraw "] {
            let (first, held) = make_once_in(&base, &data, id, &own).unwrap();
            let (second, other) = make_once_in(&base, &data, id, &own).unwrap();
            assert!(held.is_some() && other.is_some() && first != second, "{id}: {first:?}");
            for dirs in [&first, &second] {
                assert!(dirs.tmp.starts_with(&names_in(&base)[0]) && dirs.tmp.as_os_str().len() <= SHORT_DIR_MOST && mode(&dirs.tmp) == 0o700, "{id}: {dirs:?}");
            }
            std::fs::write(first.tmp.join("x"), "x").unwrap();
            drop(held);
            assert!(!first.tmp.parent().unwrap().exists() && second.tmp.is_dir(), "{id}: its own alone");
            std::mem::forget(other);
            assert_eq!(sweep_in(&base, &data), 1, "{id}");
            assert!(!second.tmp.exists(), "{id}");
        }
        for (base, id) in [(&base, "pandoc"), (&base.join("absent"), "lighthouse")] {
            let (dirs, once) = make_once_in(base, &data, id, &own).unwrap();
            assert!(once.is_none() && dirs.tmp == own.join("tmp") && mode(&dirs.tmp) == 0o700, "{id}: {dirs:?}");
        }
        assert!(!data.join(DIR).exists(), "nothing in the node's data");
        for dir in [base, data, own] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// The longest name any user's folder may have still fits.
    #[test]
    fn the_longest_users_folder_fits_on_a_mac() {
        let longest = format!("/private/var/tmp/pill-{}-{}/{}/t", u32::MAX, NAMES_TRIED - 1, "0".repeat(16));
        assert!(longest.len() <= SHORT_DIR_MOST, "{} bytes: {longest}", longest.len());
    }

    /// No two of: another profile, another integration, another node, a call
    /// from elsewhere, are ever given one folder.
    #[test]
    fn each_profile_and_each_side_has_its_own() {
        let mut names: Vec<String> = [
            ("/data/a", "x", "yz", For::ThisMachine),
            ("/data/a", "x", "yz", For::Elsewhere),
            ("/data/a", "xy", "z", For::ThisMachine),
            ("/data/a", "x", "y", For::ThisMachine),
            ("/data/b", "x", "yz", For::ThisMachine),
        ]
        .map(|(data, integration, profile, whose)| name(Path::new(data), integration, profile, whose))
        .to_vec();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 5);
    }

    /// What stands at a name already, and is not this user's own plain
    /// folder, is never used, followed or changed: the next name is.
    #[test]
    fn a_link_or_a_file_planted_at_its_name_is_stepped_around() {
        let (base, outside, data) = (base(), scratch("planted-outside"), scratch("planted-data"));
        std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o755)).unwrap();
        let names = names_in(&base);
        symlink(&outside, &names[0]).unwrap();
        std::fs::write(&names[1], "theirs").unwrap();
        let dirs = make_in(&base, &data, "x", "y", For::ThisMachine).unwrap();
        assert!(dirs.tmp.starts_with(&names[2]), "{dirs:?}");
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0, "nothing made through the link");
        assert_eq!(mode(&outside), 0o755, "nor its folder's mode changed");
        remove_in(&base, &data, "x", "y").unwrap();
        assert!(!dirs.tmp.exists() && outside.is_dir() && names[0].is_symlink() && names[1].is_file(), "removed alone");
        for dir in [base, outside, data] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// L7-A Review 2 P2-1: the walls hold a name nobody has yet and this
    /// user's own folder, never what somebody else put at one, nor where it
    /// leads.
    #[test]
    fn the_walls_hold_only_a_name_that_is_ours_or_nobodys() {
        let (base, outside) = (base(), scratch("ours-outside"));
        let names = names_in(&base);
        assert_eq!(ours_in(&base), names, "none made yet");
        symlink(&outside, &names[0]).unwrap();
        symlink(outside.join("absent"), &names[1]).unwrap();
        std::fs::create_dir(&names[2]).unwrap();
        assert_eq!(ours_in(&base), names[2..], "a link is left out, one to nothing too");
        // Only root may give a folder away: nothing to show as anyone else.
        if std::os::unix::fs::chown(&names[2], Some(12345), None).is_ok() {
            assert_eq!(ours_in(&base), names[3..], "another user's folder is left out");
        }
        for dir in [base, outside] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// Another user's folder at its name is not taken, even by a node that
    /// runs as root and could change its mode.
    #[test]
    fn another_users_folder_is_never_taken() {
        let (base, data) = (base(), scratch("theirs-data"));
        let names = names_in(&base);
        std::fs::create_dir(&names[0]).unwrap();
        // Only root may give a folder away: nothing to show as anyone else.
        if std::os::unix::fs::chown(&names[0], Some(12345), None).is_ok() {
            assert!(!mine(&names[0]));
            let dirs = make_in(&base, &data, "x", "y", For::Elsewhere).unwrap();
            assert!(dirs.tmp.starts_with(&names[1]), "{dirs:?}");
            remove_in(&base, &data, "x", "y").unwrap();
            assert!(names[0].is_dir(), "nor removed");
        }
        for dir in [base, data] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// Where no short folder can be made (every name taken, no such place, a
    /// place anyone may rename others' things in, one too deep), this
    /// machine's runs and calls from elsewhere still never share one, for
    /// their sockets neither; and neither is in the profile's folder, which a
    /// call from elsewhere may write whole. Removed with the profile.
    #[test]
    fn with_no_short_folder_the_two_sides_still_have_one_each_out_of_the_profile() {
        let outside = scratch("fallback-outside");
        let taken = base();
        for name in names_in(&taken) {
            symlink(&outside, name).unwrap();
        }
        let open = base();
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o777)).unwrap();
        let deep = base().join("d".repeat(SHORT_DIR_MOST));
        std::fs::create_dir(&deep).unwrap();
        for (what, base) in [("taken", &taken), ("no such place", &taken.join("absent")), ("open to all", &open), ("too deep", &deep)] {
            let data = scratch("fallback-data");
            let [here, elsewhere] = BOTH.map(|whose| make_in(base, &data, "x", "y", whose).unwrap());
            let all = [&here.tmp, &here.sockets, &elsewhere.tmp, &elsewhere.sockets];
            for (at, one) in all.iter().enumerate() {
                assert!(one.starts_with(data.join(DIR).join(KEPT)) && !one.starts_with(data.join(DIR).join(PROFILES)) && mode(one) == 0o700, "{what}: {}", one.display());
                assert!(all[at + 1..].iter().all(|other| !one.starts_with(other) && !other.starts_with(one)), "{what}: each its own: {all:?}");
            }
            assert_eq!(make_in(base, &data, "x", "y", For::Elsewhere).unwrap(), elsewhere, "{what}: the same on the next run");
            remove_in(base, &data, "x", "y").unwrap();
            assert!(all.iter().all(|one| !one.exists()), "{what}");
            let _ = std::fs::remove_dir_all(data);
        }
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0, "nothing made through a link");
        for dir in [&outside, &taken, &open, deep.parent().unwrap()] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// A folder anyone may rename others' things in is no place for one.
    #[test]
    fn a_shared_folder_with_no_sticky_bit_is_not_used() {
        let base = scratch("shared");
        for (bits, usable) in [(0o777, false), (0o1777, true), (0o700, true)] {
            std::fs::set_permissions(&base, std::fs::Permissions::from_mode(bits)).unwrap();
            assert_eq!(usable_base(&base), usable, "{bits:o}");
        }
        assert!(!usable_base(&base.join("absent")));
        let _ = std::fs::remove_dir_all(base);
    }

    /// S2-M4: where nothing may be run, a tool's folders are where it may,
    /// but a browser's stay short; removed with the profile either way.
    #[test]
    fn where_nothing_may_be_run_only_a_browsers_folders_are_short() {
        let (base, data) = (base(), scratch("noexec-data"));
        let short = |integration: &str| make_in(&base, &data, integration, "y", For::ThisMachine).unwrap().tmp.starts_with(&base);
        assert!(short("x") && short("lighthouse"));
        NOEXEC_HERE.set(true);
        assert!(!short("x"));
        assert!(OPENS_BROWSER.iter().all(|integration| short(integration)));
        for integration in OPENS_BROWSER.iter().copied().chain(["x"]) {
            remove_in(&base, &data, integration, "y").unwrap();
        }
        NOEXEC_HERE.set(false);
        assert_eq!(std::fs::read_dir(&names_in(&base)[0]).unwrap().count(), 0, "the short one made before is gone too");
        assert_eq!(std::fs::read_dir(data.join(DIR).join(KEPT)).unwrap().count(), 0);
        for dir in [base, data] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// How many warnings this thread logged.
    #[derive(Clone, Default)]
    struct Warnings(std::sync::Arc<std::sync::atomic::AtomicUsize>);

    impl tracing::Subscriber for Warnings {
        fn enabled(&self, of: &tracing::Metadata<'_>) -> bool {
            *of.level() <= tracing::Level::WARN
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, _: &tracing::Event<'_>) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    /// A tool whose folders are in the node's data as nothing may be run from
    /// the short ones is warned of by nothing; one that could have none is.
    #[test]
    fn only_a_run_that_could_have_no_short_folder_is_warned_of() {
        let (base, data) = (base(), scratch("warned-data"));
        let warnings = Warnings::default();
        let _here = crate::test_log::listen(warnings.clone());
        let warned = |base: &Path, integration: &str| {
            make_in(base, &data, integration, "y", For::ThisMachine).unwrap();
            warnings.0.swap(0, std::sync::atomic::Ordering::SeqCst)
        };
        NOEXEC_HERE.set(true);
        assert_eq!((warned(&base, "x"), warned(&base, "x"), warned(&base, "lighthouse")), (0, 0, 0));
        assert_eq!((warned(&base.join("absent"), "x"), warned(&base.join("absent"), "lighthouse")), (1, 1));
        NOEXEC_HERE.set(false);
        assert_eq!((warned(&base, "x"), warned(&base.join("absent"), "x")), (0, 1));
        for dir in [base, data] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// What the system says of how a disk is mounted is read right: against
    /// its own list, for the mounts every Linux has.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_disk_mounted_noexec_is_known() {
        let mounts = std::fs::read_to_string("/proc/self/mountinfo").unwrap();
        for at in ["/", "/proc", "/sys", "/dev/shm", "/var/tmp"] {
            // The last mounted there is the one seen; its own options are the sixth field.
            let Some(options) = mounts.lines().filter_map(|line| line.split(' ').nth(4).filter(|on| *on == at).and_then(|_| line.split(' ').nth(5))).next_back() else { continue };
            assert_eq!(noexec(Path::new(at)), options.split(',').any(|option| option == "noexec"), "{at}: {options}");
        }
        assert!(!noexec(Path::new("/no such place")));
    }

    /// S2-M3: what a profile or a node's whole data left behind goes at a
    /// node's start, and nothing else does: not a profile's that is there,
    /// another node's, one that does not say whose it is, nor anything a
    /// link leads to.
    #[test]
    fn what_no_profile_is_left_of_goes_at_the_start_and_nothing_else() {
        let (base, data, other, outside) = (base(), scratch("sweep-data"), scratch("sweep-other"), scratch("sweep-outside"));
        std::fs::write(outside.join("theirs"), "theirs").unwrap();
        let made = |data: &Path, integration: &str| {
            let dirs = BOTH.map(|whose| make_in(&base, data, integration, "work", whose).unwrap());
            dirs.map(|dirs| {
                std::fs::write(dirs.tmp.join("Cookies"), "session").unwrap();
                symlink(&outside, dirs.tmp.join("link")).unwrap();
                dirs.tmp.parent().unwrap().to_path_buf()
            })
        };
        let there = |dirs: &[PathBuf]| dirs.iter().all(|dir| dir.join("t/Cookies").is_file());
        let gone = |dirs: &[PathBuf]| dirs.iter().all(|dir| std::fs::symlink_metadata(dir).is_err());
        let profile = data.join(DIR).join(PROFILES).join("kept/work");
        std::fs::create_dir_all(&profile).unwrap();
        let (kept, orphan, others) = (made(&data, "kept"), made(&data, "orphan"), made(&other, "orphan"));
        let [silent, cut] = made(&data, "silent");
        std::fs::remove_file(silent.join(OWNER)).unwrap();
        std::fs::write(cut.join(OWNER), "/no/such").unwrap();
        let parent = names_in(&base)[0].clone();
        symlink(&outside, parent.join("0123456789abcdef")).unwrap();
        symlink(&outside, &names_in(&base)[1]).unwrap();

        assert_eq!(sweep_in(&base, &data), 2);
        assert!(gone(&orphan) && there(&kept) && there(&others) && there(&[silent.clone(), cut.clone()]));
        assert_eq!(std::fs::read_to_string(outside.join("theirs")).unwrap(), "theirs");
        assert!(parent.join("0123456789abcdef").is_symlink() && names_in(&base)[1].is_symlink());
        assert_eq!(sweep_in(&base, &data), 0, "nothing more the next time");

        // Its profiles unread, none is known to be gone.
        let profiles = data.join(DIR).join(PROFILES);
        std::fs::remove_dir_all(&profiles).unwrap();
        symlink(&profiles, &profiles).unwrap();
        assert_eq!((sweep_in(&base, &data), there(&kept)), (0, true));
        std::fs::remove_file(&profiles).unwrap();

        // The other node's data deleted, by any node that starts; and this one's profiles.
        std::fs::remove_dir_all(&other).unwrap();
        assert_eq!(sweep_in(&base, &data), 4);
        assert!(gone(&others) && gone(&kept));

        // This user's folder goes once nothing is in it.
        assert!(parent.is_dir());
        std::fs::remove_file(parent.join("0123456789abcdef")).unwrap();
        for dir in [silent, cut] {
            std::fs::remove_dir_all(dir).unwrap();
        }
        assert_eq!(sweep_in(&base, &data), 0);
        assert!(!parent.exists() && outside.join("theirs").is_file());
        for dir in [base, data, outside] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// A start sweeps nothing where others may rename what is there.
    #[test]
    fn nothing_is_swept_in_a_folder_open_to_all() {
        let (base, data) = (base(), scratch("sweep-open"));
        let dir = make_in(&base, &data, "x", "y", For::ThisMachine).unwrap().tmp;
        std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert_eq!((sweep_in(&base, &data), dir.is_dir()), (0, true));
        std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!((sweep_in(&base, &data), dir.exists()), (1, false));
        for dir in [base, data] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// Folders in one another past what a stack holds, as a call from
    /// elsewhere may make, neither end the node at its start nor stay.
    #[test]
    fn what_a_run_made_very_deep_is_swept_too() {
        let (base, data) = (base(), scratch("sweep-deep"));
        let dirs = make_in(&base, &data, "x", "y", For::Elsewhere).unwrap();
        crate::test_files::very_deep(&dirs.tmp);
        let swept = crate::test_files::on_a_workers_stack({
            let (base, data) = (base.clone(), data.clone());
            move || sweep_in(&base, &data)
        });
        assert!(swept == 1 && !dirs.tmp.exists());
        for dir in [base, data] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    fn disk(dir: &Path) -> u64 {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(dir).unwrap().dev()
    }

    /// A data folder is deleted only where the disk it was on is still here.
    #[test]
    fn a_data_folder_on_a_disk_not_here_is_not_deleted() {
        let home = scratch("deleted");
        let here = disk(&home);
        let deleted = |data: &Path, disk: Option<u64>| deleted(&Owner { data: data.to_path_buf(), disk });
        assert!(!deleted(&home, Some(here)), "there");
        for gone in [home.join("node"), home.join(".pill/node")] {
            assert!(deleted(&gone, Some(here)), "gone, and the folder above it with it");
            assert!(!deleted(&gone, Some(here + 1)), "it was on a disk mounted in this user's own folder");
            assert!(!deleted(&gone, None), "its disk is not known");
        }
        for absent in ["/Volumes/External/pill/node", "/mnt/disk/node", "/media/ada/disk/node", "/run/media/ada/disk/node", "/no-such-disk/node"] {
            assert!(!deleted(Path::new(absent), Some(here)), "{absent}");
        }
        std::fs::write(home.join("file"), "").unwrap();
        assert!(!deleted(&home.join("file/node"), Some(here)), "not known");
        let _ = std::fs::remove_dir_all(home);
    }

    /// Another node's data folder on a disk that does not answer neither
    /// holds a node's start nor is taken for deleted.
    #[test]
    fn a_disk_that_does_not_answer_does_not_hold_the_start() {
        let (base, data, other) = (base(), scratch("held-data"), scratch("held-other"));
        let dir = make_in(&base, &other, "x", "y", For::ThisMachine).unwrap().tmp;
        std::fs::remove_dir_all(&other).unwrap();
        let (let_go, held) = std::sync::mpsc::channel::<()>();
        let holding = std::thread::spawn({
            let other = other.clone();
            move || crate::fs_probe::probe_bounded(&other, std::time::Duration::from_secs(60), move || held.recv().is_err())
        });
        while !crate::fs_probe::Probes::global().is_held(&other) {
            std::thread::yield_now();
        }
        let (send, swept) = std::sync::mpsc::channel();
        std::thread::spawn({
            let (base, data) = (base.clone(), data.clone());
            move || send.send(sweep_in(&base, &data))
        });
        assert_eq!(swept.recv_timeout(std::time::Duration::from_secs(20)), Ok(0), "the start went on");
        assert!(dir.is_dir(), "kept");
        drop(let_go);
        assert!(holding.join().unwrap().unwrap(), "it answered in the end");
        // Its answer comes before its key is let go, and a sweep in between is
        // refused at once.
        while crate::fs_probe::Probes::global().is_held(&other) {
            std::thread::yield_now();
        }
        assert_eq!((sweep_in(&base, &data), dir.exists()), (1, false), "gone at the next start");
        for dir in [base, data] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// What a folder says of whose it is, as this node writes it and as one
    /// before the disk was kept did, which says so anew on its next run.
    #[test]
    fn a_folder_says_whose_it_is_and_on_which_disk() {
        let (base, data) = (base(), scratch("owner data"));
        let make = || make_in(&base, &data, "x", "y", For::ThisMachine).unwrap().tmp.parent().unwrap().to_path_buf();
        let dir = make();
        let (path, here) = (data.to_str().unwrap(), disk(&data));
        let now = Owner { data: data.clone(), disk: Some(here) };
        assert_eq!(std::fs::read_to_string(dir.join(OWNER)).unwrap(), format!("{here} {path}\n"));
        assert_eq!(owner(&dir).as_ref(), Some(&now));
        for (said, disk) in [(format!("{path}\n"), None), (format!("{} {path}\n", here + 1), Some(here + 1))] {
            std::fs::write(dir.join(OWNER), &said).unwrap();
            assert_eq!(owner(&dir), Some(Owner { data: data.clone(), disk }), "{said:?}");
            assert_eq!(make(), dir);
            assert_eq!(owner(&dir).as_ref(), Some(&now), "{said:?}: put right on the next run");
        }
        for said in ["", "\n", "1\n", "1 \n", "1 relative\n", "x /data\n", " /data\n", "-1 /data\n", "1 /data", "/data"] {
            std::fs::write(dir.join(OWNER), said).unwrap();
            assert_eq!(owner(&dir), None, "{said:?}");
        }
        for dir in [base, data] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// What is left of a removed profile in the node's own data goes at its
    /// start too, whatever the system's temporary folder is; a profile's that
    /// is there stays, as does what a link leads to.
    #[test]
    fn what_no_profile_is_left_of_goes_from_the_nodes_data_too() {
        let (base, data, outside) = (base(), scratch("kept-data"), scratch("kept-outside"));
        let absent = base.join("absent");
        std::fs::create_dir_all(data.join(DIR).join(PROFILES).join("kept/work")).unwrap();
        for base in [&base, &absent] {
            let [kept, orphan] = ["kept", "orphan"].map(|integration| BOTH.map(|whose| make_in(&absent, &data, integration, "work", whose).unwrap()));
            let within = data.join(DIR).join(KEPT);
            assert!(kept.iter().chain(&orphan).all(|dirs| dirs.tmp.starts_with(&within)));
            let link = within.join("0123456789abcdef");
            let _ = std::fs::remove_file(&link);
            symlink(&outside, &link).unwrap();
            assert_eq!(sweep_in(base, &data), 2);
            assert!(kept.iter().all(|dirs| dirs.tmp.is_dir() && dirs.sockets.is_dir()) && orphan.iter().all(|dirs| !dirs.tmp.parent().unwrap().exists()));
            assert!(link.is_symlink() && outside.is_dir());
            assert_eq!(sweep_in(base, &data), 0, "nothing more the next time");
        }
        for dir in [base, data, outside] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
