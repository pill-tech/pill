//! What a snapshot of the hub's folder is kept as, and what it keeps of the
//! hub's keys.
//!
//! - **Private**: `backups/` and each folder in it is its owner's alone
//!   (`0700`; on Windows an owner-only access list what is made inside
//!   inherits), and so is each file copied there or back (`0600`, or `0400`
//!   where it was read-only), through the descriptor it was made with, from
//!   before its first byte is in it.
//! - **No key older than the lock** ([`refresh_key_backups`]): a snapshot
//!   from before the Vault password was set holds every vault item under the
//!   hub's master key alone, and one from before it was changed still opens
//!   with the password before.
//! - **No secret let go since** ([`rewrite_key_backups`]): one deleted, or no
//!   longer kept here, is taken out of each copy, which stays its own.

use std::fs::{self, File};
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// The hub's own keys and secrets.
pub const KEYS_DB: &str = "keys.db";

/// Makes the folder `path` and those missing above it, each its owner's
/// alone, and takes others' access from one there already. A folder that is
/// there and cannot be tightened (a disk that keeps no modes, another
/// user's) is said and used as it is: a swap never stops on it.
pub fn make_dir(path: &Path) -> io::Result<()> {
    let there = fs::symlink_metadata(path).is_ok();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().recursive(true).mode(0o700).create(path)?;
    }
    #[cfg(not(unix))]
    fs::create_dir_all(path)?;
    if there || cfg!(windows) {
        if let Err(err) = tighten_dir(path) {
            eprintln!("pill-watchdog: {} could not be made its owner's alone: {err}", path.display());
        }
    }
    Ok(())
}

/// Makes the folder `path`, its owner's alone, in one that is there: never
/// one there already, nor what a link there names (`AlreadyExists`).
pub fn make_new_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)
    }
    #[cfg(not(unix))]
    {
        fs::create_dir(path)?;
        if let Err(err) = tighten_dir(path) {
            eprintln!("pill-watchdog: {} could not be made its owner's alone: {err}", path.display());
        }
        Ok(())
    }
}

/// Takes others' access from the folder `path`. A link is left as it is:
/// the folder it names is someone's to share as they mean to, and what is
/// made in it here is private by itself.
fn tighten_dir(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path)?.file_type().is_symlink() {
        return Ok(());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let folder = fs::OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW).open(path)?;
        let mode = folder.metadata()?.permissions().mode() & 0o7777;
        if mode & 0o077 != 0 {
            folder.set_permissions(fs::Permissions::from_mode(mode & 0o700))?;
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        pill_platform::storage::windows::protect_dir(path)
    }
    #[cfg(not(any(unix, windows)))]
    Ok(())
}

/// The mode a copy of a file of `mode` has: its owner's reads and writes.
#[cfg(unix)]
pub(crate) fn owner_only(mode: u32) -> u32 {
    (mode & 0o600) | 0o400
}

/// A new file only its owner may open, for writing. Nothing may be there.
pub(crate) fn new_file(path: &Path) -> io::Result<File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)
    }
    #[cfg(windows)]
    {
        use pill_platform::storage::{OsStorage, PrivateStorage};
        OsStorage.create_file_private(path)
    }
    #[cfg(not(any(unix, windows)))]
    fs::OpenOptions::new().write(true).create_new(true).open(path)
}

/// Copies `src` to the new file `dst`, its owner's alone from the start.
pub(crate) fn copy_file(src: &Path, dst: &Path) -> io::Result<u64> {
    let from = File::open(src)?;
    let mut to = new_file(dst)?;
    let copied = io::copy(&mut BufReader::with_capacity(1 << 20, &from), &mut to)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        to.set_permissions(fs::Permissions::from_mode(owner_only(from.metadata()?.permissions().mode())))?;
    }
    Ok(copied)
}

/// Takes others' access from the file `path`, a copy made another way (a
/// clone, the hub's warm copy).
pub(crate) fn tighten_file(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let file = fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)?;
        tighten_open(&file, path)
    }
    #[cfg(windows)]
    {
        pill_platform::storage::windows::protect(path)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        Ok(())
    }
}

/// [`tighten_file`] of `file`, opened at `path` (named in an error alone),
/// through its own descriptor or handle: whatever became of that name since,
/// nothing else is touched.
pub(crate) fn tighten_open(file: &fs::File, path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = path;
        let mode = file.metadata()?.permissions().mode() & 0o7777;
        if mode != owner_only(mode) {
            file.set_permissions(fs::Permissions::from_mode(owner_only(mode)))?;
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        pill_platform::storage::windows::protect_open(file, path)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (file, path);
        Ok(())
    }
}

/// Whether a file of the hub's folder, or of a copy of it, holds its keys:
/// `keys.db` with its log and journal, a key's own file, or one of those
/// half written by [`refresh_key_backups`], or whole and not yet in its place
/// ([`READY`]).
fn holds_keys(name: &str) -> bool {
    let name = name.strip_prefix('.').unwrap_or(name);
    let name = name.strip_suffix(NEW).or_else(|| name.strip_suffix(".ready")).unwrap_or(name);
    name == KEYS_DB || is_keys_log(name) || name.ends_with(".key")
}

/// What a file being put in a snapshot is named until it is whole:
/// `.<name>.new`.
const NEW: &str = ".new";

/// The folder in a backup its copy of `keys.db` is read in as it is written
/// anew ([`rewrite_key_backups`]): one that [`holds_keys`].
const WORK: &str = ".keys.db-work";

/// A backup's `keys.db` written anew ([`rewrite_key_backups`]), whole and on
/// disk, from before the log of the one it is made from goes until it is in
/// that one's place. All that log held may be in it alone by then: it is never
/// deleted, but finished ([`finish_rewrite`]) by whoever comes upon it.
const READY: &str = ".keys.db.ready";

/// Whether `name` is a log or journal of `keys.db`.
pub(crate) fn is_keys_log(name: &str) -> bool {
    name.strip_prefix(KEYS_DB).is_some_and(|rest| rest.starts_with('-'))
}

fn names_in(dir: &Path) -> io::Result<Vec<String>> {
    Ok(fs::read_dir(dir)?.flatten().filter_map(|entry| entry.file_name().to_str().map(str::to_owned)).collect())
}

/// Whether nothing at all is at `path`, not even a link to nowhere.
fn is_gone(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err_and(|err| err.kind() == io::ErrorKind::NotFound)
}

/// Makes what was made, renamed or deleted in the folder `dir` outlast a power
/// cut, where its disk can say so (Windows keeps a log of names itself).
fn sync_dir(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    match File::open(dir)?.sync_all() {
        Err(err) if err.raw_os_error().is_some_and(|code| [libc::EINVAL, libc::ENOTSUP, libc::EOPNOTSUPP].contains(&code)) => {}
        done => return done,
    }
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

/// Lets the file `path` be deleted or replaced: on Windows a read-only one is
/// neither.
fn let_replace(path: &Path) -> io::Result<()> {
    if !cfg!(windows) || is_gone(path) {
        return Ok(());
    }
    let mut mode = fs::symlink_metadata(path)?.permissions();
    if mode.readonly() {
        #[allow(clippy::permissions_set_readonly_false)]
        mode.set_readonly(false);
        fs::set_permissions(path, mode)?;
    }
    Ok(())
}

/// Leaves no key in `<data>/backups` older than `fresh`, a whole copy of
/// `keys.db` as it is now (one file, no log beside it).
///
/// A snapshot a rollback may put back (`pre-*`) is given `fresh` and the key
/// files the hub has now in place of its own, never left without: a rollback
/// moves the live ones aside and puts back what the snapshot lists, so one
/// with none would start the old hub with no secrets at all. Every other
/// folder there (what a failed run left, a warm copy, one being deleted) is
/// never put back, and only loses them. All else a snapshot holds stays.
///
/// Each folder is done whatever became of the others; the first error is
/// answered, and it is safe to do again.
pub fn refresh_key_backups(data: &Path, fresh: &Path) -> io::Result<()> {
    each_backup(data, |dir, listed| match listed {
        Some(listed) => refresh_snapshot(data, dir, listed, fresh),
        None => drop_keys(dir),
    })
}

/// Writes every copy of `keys.db` in `<data>/backups` anew, each by
/// `rewrite`: given the backup's folder, the copy with its log beside it in a
/// folder of its own, and the empty file, its owner's alone, to write the
/// whole of it to. Nothing else of a folder is touched, its key files neither:
/// a snapshot can be put back before, after, and wherever this stops
/// ([`finish_rewrite`]). One being deleted (`.trash-*`) only loses its keys.
///
/// Each folder is done whatever became of the others; the first error is
/// answered, and it is safe to do again.
pub fn rewrite_key_backups(data: &Path, rewrite: impl FnMut(&Path, &Path, &Path) -> io::Result<()>) -> io::Result<()> {
    rewrite_with(data, rewrite, |from, to| fs::rename(from, to))
}

/// [`rewrite_key_backups`], each new copy put in its place with `rename`.
fn rewrite_with(data: &Path, mut rewrite: impl FnMut(&Path, &Path, &Path) -> io::Result<()>, rename: impl Fn(&Path, &Path) -> io::Result<()>) -> io::Result<()> {
    each_backup(data, |dir, _| {
        let (work, new) = (dir.join(WORK), dir.join(format!(".{KEYS_DB}{NEW}")));
        let done = rewrite_copy(dir, &work, &new, &mut rewrite, &rename);
        // Neither is left with what was to go, whatever became of it.
        let left = crate::remove_any(&work).and_then(|()| crate::remove_any(&new));
        done.and(left)
    })
}

/// Does `each` of the folders in `<data>/backups`, with the `snapshot.json`
/// of one a rollback may put back ([`listed_in`]); one being deleted
/// (`.trash-*`) only loses its keys, and nothing is made in it. The first
/// error is answered, once all were tried; a folder a prune took meanwhile
/// has none, but one that is there still does, whatever is missing in it.
fn each_backup(data: &Path, mut each: impl FnMut(&Path, Option<Value>) -> io::Result<()>) -> io::Result<()> {
    let _one = crate::PRUNING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let backups = data.join("backups");
    let folders = match fs::read_dir(&backups) {
        Ok(folders) => folders,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    let mut failed = None;
    for folder in folders.flatten() {
        if !folder.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let dir = folder.path();
        if let Err(err) = tighten_dir(&dir) {
            eprintln!("pill-watchdog: {} could not be made its owner's alone: {err}", dir.display());
        }
        let named = |start: &str| folder.file_name().to_str().is_some_and(|name| name.starts_with(start));
        let done = if named(".trash-") {
            drop_keys(&dir)
        } else if named("pre-") {
            listed_in(&dir).and_then(|listed| each(&dir, listed))
        } else {
            each(&dir, None)
        };
        if let Err(err) = done {
            if !is_gone(&dir) {
                failed.get_or_insert(io::Error::new(err.kind(), format!("{}: {err}", dir.display())));
            }
        }
    }
    failed.map_or(Ok(()), Err)
}

/// [`rewrite_key_backups`] for one folder: the new copy is whole, on disk and
/// named [`READY`] before anything of the old one goes.
fn rewrite_copy(dir: &Path, work: &Path, new: &Path, rewrite: &mut impl FnMut(&Path, &Path, &Path) -> io::Result<()>, rename: &impl Fn(&Path, &Path) -> io::Result<()>) -> io::Result<()> {
    // One cut short has in it what its log no longer does; and it is written
    // anew itself below, for what was let go since.
    finish_with(dir, rename)?;
    crate::remove_any(work)?;
    crate::remove_any(new)?;
    if is_gone(&dir.join(KEYS_DB)) {
        // A log with no database is of none.
        return drop_logs(dir);
    }
    make_new_dir(work)?;
    // Written to, whatever the mode of the copy. Never its `-shm`, which is
    // made anew from the log.
    let logs = names_in(dir)?.into_iter().filter(|name| is_keys_log(name) && !name.ends_with("-shm"));
    let mut held = 0;
    for name in std::iter::once(KEYS_DB.to_owned()).chain(logs) {
        held += io::copy(&mut File::open(dir.join(&name))?, &mut new_file(&work.join(&name))?)?;
    }
    drop(new_file(new)?);
    rewrite(dir, &work.join(KEYS_DB), new)?;
    let fresh = fs::OpenOptions::new().write(true).open(new)?;
    if held > 0 && fresh.metadata()?.len() == 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "its keys.db was written anew as an empty file: the one there is kept"));
    }
    fresh.sync_all()?;
    drop(fresh);
    fs::rename(new, dir.join(READY))?;
    sync_dir(dir)?;
    finish_with(dir, rename)
}

/// A backup's `keys.db` written anew and not yet in its place, if it has one.
pub(crate) fn ready_in(dir: &Path) -> Option<PathBuf> {
    Some(dir.join(READY)).filter(|ready| !is_gone(ready))
}

/// Puts a `keys.db` written anew ([`READY`]) in its place, where a rewrite of
/// the backup `dir` stopped before it did; nothing where there is none.
pub(crate) fn finish_rewrite(dir: &Path) -> io::Result<()> {
    finish_with(dir, &|from: &Path, to: &Path| fs::rename(from, to))
}

/// [`finish_rewrite`], renaming with `rename`. Each step is on disk before the
/// next, and it is safe to do again from any: a log is never beside a database
/// it is not of.
fn finish_with(dir: &Path, rename: &impl Fn(&Path, &Path) -> io::Result<()>) -> io::Result<()> {
    let Some(ready) = ready_in(dir) else { return Ok(()) };
    drop_logs(dir)?;
    let at = dir.join(KEYS_DB);
    let_replace(&at)?;
    rename(&ready, &at)?;
    // What it was written from, where that was left too.
    crate::remove_any(&dir.join(WORK))?;
    sync_dir(dir)
}

/// Deletes the logs of a backup's `keys.db`, each unlisted in its
/// `snapshot.json` first: a rollback never looks for one that is gone.
fn drop_logs(dir: &Path) -> io::Result<()> {
    if let Some(mut listed) = listed_in(dir)? {
        let files = listed["files"].as_array().cloned().unwrap_or_default();
        let kept: Vec<Value> = files.iter().filter(|name| !name.as_str().is_some_and(is_keys_log)).cloned().collect();
        if kept.len() < files.len() {
            listed["files"] = json!(kept);
            crate::write_json(&dir.join("snapshot.json"), &listed)?;
        }
    }
    for name in names_in(dir)?.iter().filter(|name| is_keys_log(name)) {
        let log = dir.join(name);
        let_replace(&log)?;
        crate::remove_any(&log)?;
    }
    sync_dir(dir)
}

/// A whole snapshot's `snapshot.json`. None for one cut off before it was
/// whole, which nothing puts back; an error where it is there and could not
/// be read, when the snapshot is one a rollback may still need.
fn listed_in(dir: &Path) -> io::Result<Option<Value>> {
    let bytes = match fs::read(dir.join("snapshot.json")) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    Ok(serde_json::from_slice::<Value>(&bytes).ok().filter(|listed| listed["files"].is_array()))
}

fn drop_keys(dir: &Path) -> io::Result<()> {
    for name in names_in(dir)?.iter().filter(|name| holds_keys(name)) {
        match crate::remove_any(&dir.join(name)) {
            // A prune deleting the folder took it first.
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            done => done?,
        }
    }
    Ok(())
}

/// [`refresh_key_backups`] for one snapshot. A stop at any step leaves one a
/// rollback can still use: a file is listed only once it is there, and a log
/// goes, and is unlisted, before the database it is not of takes its place.
fn refresh_snapshot(data: &Path, dir: &Path, mut listed: Value, fresh: &Path) -> io::Result<()> {
    // Never left for a rollback to put in the place of `fresh`.
    finish_rewrite(dir)?;
    let put = |from: &Path, name: &str| -> io::Result<PathBuf> {
        let new = dir.join(format!(".{name}{NEW}"));
        crate::remove_any(&new)?;
        copy_file(from, &new)?;
        File::open(&new)?.sync_all()?;
        Ok(new)
    };
    let keys: Vec<String> = names_in(data)?.into_iter().filter(|name| name.ends_with(".key") && !name.starts_with('.') && data.join(name).is_file()).collect();
    for name in &keys {
        fs::rename(put(&data.join(name), name)?, dir.join(name))?;
    }
    let new = put(fresh, KEYS_DB)?;
    let at = dir.join(KEYS_DB);
    if fs::symlink_metadata(&at).is_err() {
        // Its log, if it left one, is of no database.
        for name in names_in(dir)?.iter().filter(|name| holds_keys(name) && name.starts_with("keys.db-")) {
            crate::remove_any(&dir.join(name))?;
        }
        fs::rename(&new, &at)?;
    }
    let mut files: Vec<String> = listed["files"].as_array().into_iter().flatten().filter_map(|name| name.as_str()).filter(|name| !holds_keys(name)).map(str::to_owned).collect();
    files.push(KEYS_DB.to_owned());
    files.extend(keys.iter().cloned());
    files.sort();
    listed["files"] = json!(files);
    crate::write_json(&dir.join("snapshot.json"), &listed)?;
    for name in names_in(dir)?.iter().filter(|name| name.starts_with("keys.db-")) {
        crate::remove_any(&dir.join(name))?;
    }
    if fs::symlink_metadata(&new).is_ok() {
        fs::rename(&new, &at)?;
    }
    for name in names_in(dir)?.iter().filter(|name| holds_keys(name) && !files.contains(name)) {
        crate::remove_any(&dir.join(name))?;
    }
    if let Ok(folder) = File::open(dir) {
        let _ = folder.sync_all();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{restore, snapshot, warm_dir};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-watchdog-private-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn read(path: impl AsRef<Path>) -> String {
        fs::read_to_string(path).unwrap()
    }

    /// A folder made anew is its owner's alone, and never one there already
    /// nor what a link there names: each is refused and left as it was.
    #[cfg(unix)]
    #[test]
    fn a_new_folder_is_its_owners_alone_and_never_one_there_already() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("new-dir");
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        make_new_dir(&dir.join("new")).unwrap();
        assert_eq!(mode(&dir.join("new")), 0o700);
        let there = dir.join("there");
        fs::create_dir(&there).unwrap();
        fs::set_permissions(&there, fs::Permissions::from_mode(0o755)).unwrap();
        std::os::unix::fs::symlink(&there, dir.join("link")).unwrap();
        std::os::unix::fs::symlink(dir.join("nowhere"), dir.join("dangling")).unwrap();
        for name in ["there", "link", "dangling"] {
            assert_eq!(make_new_dir(&dir.join(name)).unwrap_err().kind(), io::ErrorKind::AlreadyExists, "{name}");
        }
        assert_eq!(mode(&there), 0o755, "left as it was");
        assert!(!dir.join("nowhere").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    /// Every file under `dir` that holds `what`.
    fn holding(dir: &Path, what: &str) -> Vec<PathBuf> {
        let mut found = Vec::new();
        for entry in fs::read_dir(dir).unwrap().flatten() {
            if entry.path().is_dir() {
                found.extend(holding(&entry.path(), what));
            } else if String::from_utf8_lossy(&fs::read(entry.path()).unwrap()).contains(what) {
                found.push(entry.path());
            }
        }
        found
    }

    /// The hub's folder with a snapshot, a failed run, a warm copy and one
    /// being deleted, each holding the keys from before.
    fn hub(name: &str) -> (PathBuf, PathBuf) {
        let data = scratch(name);
        fs::write(data.join("record.db"), "the record").unwrap();
        fs::write(data.join("keys.db"), "OLD keys").unwrap();
        fs::write(data.join("keys.db-wal"), "OLD log").unwrap();
        fs::write(data.join("master.key"), "a master key").unwrap();
        fs::write(data.join("local.key"), "OLD local").unwrap();
        let snap = snapshot(&data, "0.2.0").unwrap();
        for other in [data.join("backups/failed-0.1.0-7"), warm_dir(&data, "0.3.0"), data.join("backups/.trash-pre-0.0.9-5")] {
            fs::create_dir_all(&other).unwrap();
            fs::write(other.join("keys.db"), "OLD keys").unwrap();
            fs::write(other.join("keys.db-journal"), "OLD journal").unwrap();
            fs::write(other.join("master.key"), "OLD master").unwrap();
            fs::write(other.join("record.db"), "its record").unwrap();
        }
        fs::remove_file(data.join("keys.db-wal")).unwrap();
        fs::write(data.join("keys.db"), "NEW keys").unwrap();
        fs::write(data.join("local.key"), "NEW local").unwrap();
        fs::write(data.join("fresh"), "NEW keys").unwrap();
        (data, snap)
    }

    #[test]
    fn no_backup_keeps_the_keys_from_before_and_a_rollback_still_has_some() {
        let (data, snap) = hub("refresh");
        assert!(!holding(&data.join("backups"), "OLD").is_empty(), "the premise");
        refresh_key_backups(&data, &data.join("fresh")).unwrap();
        assert_eq!(holding(&data.join("backups"), "OLD"), Vec::<PathBuf>::new());
        // What is no key stays, everywhere.
        for other in ["pre-0.2.0", "failed-0.1.0-7", ".pre-0.3.0.warm", ".trash-pre-0.0.9-5"] {
            assert!(data.join("backups").join(other).join("record.db").exists(), "{other}");
        }
        assert_eq!((read(snap.join("keys.db")), read(snap.join("master.key")), read(snap.join("local.key"))), ("NEW keys".into(), "a master key".into(), "NEW local".into()));
        let listed: Value = serde_json::from_slice(&fs::read(snap.join("snapshot.json")).unwrap()).unwrap();
        assert_eq!(listed["files"], json!(["keys.db", "local.key", "master.key", "record.db"]));
        assert!(listed["at"].is_i64(), "the rest of it stands");
        // Done again, it is the same.
        refresh_key_backups(&data, &data.join("fresh")).unwrap();
        assert_eq!(names_in(&snap).unwrap().len(), 5);

        fs::write(data.join("record.db"), "migrated").unwrap();
        restore(&data, &snap, "0.2.0").unwrap();
        assert_eq!((read(data.join("record.db")), read(data.join("keys.db")), read(data.join("master.key"))), ("the record".into(), "NEW keys".into(), "a master key".into()));
        let _ = fs::remove_dir_all(data);
    }

    /// Each copy is written anew from itself and its log, never from the live
    /// file, and nothing else of its folder is touched.
    #[test]
    fn each_copy_is_written_anew_and_stays_its_own() {
        let (data, snap) = hub("rewrite");
        let failed = data.join("backups/failed-0.1.0-7");
        // A hub stopped in the middle left these.
        fs::create_dir_all(snap.join(WORK)).unwrap();
        fs::write(snap.join(WORK).join("keys.db"), "OLD half").unwrap();
        fs::write(snap.join(".keys.db.new"), "OLD half").unwrap();
        // A log left with no database.
        let bare = data.join("backups/failed-0.0.9-1");
        fs::create_dir_all(&bare).unwrap();
        fs::write(bare.join("keys.db-wal"), "OLD log").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(snap.join("keys.db"), fs::Permissions::from_mode(0o400)).unwrap();
        }
        let mut given = Vec::new();
        rewrite_key_backups(&data, |_, copy, fresh| {
            let log = copy.with_file_name("keys.db-wal");
            given.push((read(copy), log.exists().then(|| read(&log))));
            fs::OpenOptions::new().write(true).open(copy)?;
            assert_eq!(read(fresh), "", "there, and empty");
            fs::write(fresh, format!("{} anew", read(copy).replace("OLD", "its own")))
        })
        .unwrap();
        assert_eq!(given.iter().filter(|(db, log)| db == "OLD keys" && log.as_deref() == Some("OLD log")).count(), 1, "{given:?}");
        assert_eq!((read(snap.join("keys.db")), read(failed.join("keys.db"))), ("its own keys anew".into(), "its own keys anew".into()));
        assert_eq!((read(snap.join("local.key")), read(failed.join("master.key"))), ("OLD local".into(), "OLD master".into()), "its key files stay");
        for dir in [&snap, &failed, &bare] {
            assert!(names_in(dir).unwrap().iter().all(|name| !name.starts_with("keys.db-") && !name.starts_with(".keys.db")), "{}", dir.display());
        }
        let listed: Value = serde_json::from_slice(&fs::read(snap.join("snapshot.json")).unwrap()).unwrap();
        assert_eq!(listed["files"], json!(["keys.db", "local.key", "master.key", "record.db"]));
        assert!(listed["at"].is_i64(), "the rest of it stands");
        restore(&data, &snap, "0.2.0").unwrap();
        assert_eq!((read(data.join("keys.db")), read(data.join("local.key"))), ("its own keys anew".into(), "OLD local".into()));
        let _ = fs::remove_dir_all(data);
    }

    /// One that cannot be written anew is left as it was, with nothing beside
    /// it, and keeps none of the others from it.
    #[test]
    fn a_copy_that_cannot_be_written_anew_stays_as_it_was() {
        let (data, snap) = hub("rewrite-fails");
        let refused = rewrite_key_backups(&data, |_, copy, fresh| {
            fs::write(fresh, "half")?;
            if copy.with_file_name("keys.db-wal").exists() {
                return Err(io::Error::other("no"));
            }
            fs::write(fresh, "anew")
        })
        .unwrap_err();
        assert!(refused.to_string().contains("pre-0.2.0"), "{refused}");
        assert_eq!((read(snap.join("keys.db")), read(snap.join("keys.db-wal"))), ("OLD keys".into(), "OLD log".into()));
        assert!(!snap.join(WORK).exists() && !snap.join(".keys.db.new").exists());
        assert_eq!(read(data.join("backups/failed-0.1.0-7/keys.db")), "anew");
        fs::remove_dir_all(data.join("backups")).unwrap();
        rewrite_key_backups(&data, |_, _, _| unreachable!()).unwrap();
        let _ = fs::remove_dir_all(data);
    }

    /// Stands in for SQLite: what the log alone holds is in the new copy, and
    /// what is OLD is not.
    fn folded(_: &Path, copy: &Path, fresh: &Path) -> io::Result<()> {
        let log = copy.with_file_name("keys.db-wal");
        let all = read(copy) + &if log.exists() { read(log) } else { String::new() };
        fs::write(fresh, all.replace("OLD", ""))
    }

    /// What is only in a copy's log outlives a stop, or a rename that fails,
    /// with that log gone and the new copy not yet in its place: a rollback
    /// puts it back, and so does one that cannot write to the snapshot; and
    /// the next sweep finishes it.
    #[test]
    fn what_only_the_log_held_outlives_a_rewrite_cut_short() {
        for (case, stopped) in [("a failed rename", false), ("a stop", true)] {
            for next in ["rollback", "rollback that cannot finish it", "sweep", "refresh"] {
                let what = format!("{case}, then a {next}");
                let (data, snap) = hub("only-the-log");
                fs::write(snap.join("keys.db"), "OLD base").unwrap();
                fs::write(snap.join("keys.db-wal"), "OLD but this").unwrap();
                let refused = rewrite_with(&data, folded, |_, to| {
                    let dir = to.parent().unwrap();
                    assert!(!names_in(dir).unwrap().iter().any(|name| is_keys_log(name)), "no log is beside a database it is not of");
                    Err(io::Error::other("no rename"))
                });
                assert!(refused.unwrap_err().to_string().contains("no rename"), "{what}");
                assert_eq!((read(snap.join("keys.db")), read(snap.join(READY))), ("OLD base".into(), " base but this".into()), "{what}: the premise");
                assert!(!snap.join("keys.db-wal").exists() && !snap.join(WORK).exists() && !snap.join(".keys.db.new").exists(), "{what}");
                if stopped {
                    fs::create_dir(snap.join(WORK)).unwrap();
                    fs::write(snap.join(WORK).join("keys.db"), "OLD base").unwrap();
                }
                match next {
                    "sweep" => {
                        // Written anew once more, for what was let go since.
                        rewrite_key_backups(&data, |dir, copy, fresh| folded(dir, copy, fresh).and_then(|()| fs::write(fresh, read(fresh).replace("but", "and")))).unwrap();
                        assert_eq!(read(snap.join("keys.db")), " base and this", "{what}");
                        assert_eq!(read(data.join("backups/failed-0.1.0-7/keys.db")), " keys", "{what}");
                    }
                    "refresh" => {
                        refresh_key_backups(&data, &data.join("fresh")).unwrap();
                        assert_eq!(read(snap.join("keys.db")), "NEW keys", "{what}");
                    }
                    "rollback" => {
                        restore(&data, &snap, "0.2.0").unwrap();
                        assert_eq!((read(data.join("keys.db")), read(snap.join("keys.db"))), (" base but this".into(), " base but this".into()), "{what}");
                    }
                    _ => {
                        // Nothing takes the place of a folder that holds another.
                        fs::remove_file(snap.join("keys.db")).unwrap();
                        fs::create_dir_all(snap.join("keys.db/in")).unwrap();
                        restore(&data, &snap, "0.2.0").unwrap();
                        assert_eq!(read(data.join("keys.db")), " base but this", "{what}");
                        assert!(snap.join(READY).exists() && !data.join("keys.db-wal").exists(), "{what}");
                    }
                }
                if next != "rollback that cannot finish it" {
                    assert!(names_in(&snap).unwrap().iter().all(|name| !name.starts_with(".keys.db")), "{what}");
                    assert_eq!(holding(&snap, "OLD"), [snap.join("local.key")].into_iter().filter(|_| next != "refresh").collect::<Vec<_>>(), "{what}");
                }
                let _ = fs::remove_dir_all(data);
            }
        }
    }

    /// A rewrite that says it is done and wrote nothing replaces nothing: the
    /// copy, its log and what lists them are as they were.
    #[test]
    fn a_copy_written_anew_as_nothing_takes_no_ones_place() {
        let (data, snap) = hub("empty");
        let listed = read(snap.join("snapshot.json"));
        let refused = rewrite_key_backups(&data, |_, _, _| Ok(())).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::InvalidData, "{refused}");
        assert_eq!((read(snap.join("keys.db")), read(snap.join("keys.db-wal")), read(snap.join("snapshot.json"))), ("OLD keys".into(), "OLD log".into(), listed));
        assert!(names_in(&snap).unwrap().iter().all(|name| !name.starts_with(".keys.db")));
        let _ = fs::remove_dir_all(data);
    }

    /// A folder being deleted only loses its keys, with nothing made in it;
    /// and a file missing in one that is there is no folder gone.
    #[test]
    fn only_a_folder_that_is_gone_has_nothing_left_to_do() {
        let (data, snap) = hub("gone");
        let trash = data.join("backups/.trash-pre-0.0.9-5");
        let mut given = Vec::new();
        rewrite_key_backups(&data, |dir, copy, fresh| {
            given.push(dir.to_path_buf());
            fs::copy(copy, fresh).map(drop)
        })
        .unwrap();
        assert!(!given.contains(&trash) && given.contains(&snap), "{given:?}");
        assert_eq!(names_in(&trash).unwrap(), ["record.db"]);

        // Taken by a prune as it is done.
        rewrite_key_backups(&data, |dir, copy, fresh| {
            if dir == snap {
                fs::remove_dir_all(dir).unwrap();
                return Err(io::Error::other("cannot be read"));
            }
            fs::copy(copy, fresh).map(drop)
        })
        .unwrap();
        #[cfg(unix)]
        {
            let failed = data.join("backups/failed-0.1.0-7");
            fs::remove_file(failed.join("keys.db")).unwrap();
            std::os::unix::fs::symlink(data.join("nowhere"), failed.join("keys.db")).unwrap();
            let refused = rewrite_key_backups(&data, |_, copy, fresh| fs::copy(copy, fresh).map(drop)).unwrap_err();
            assert!(refused.to_string().contains("failed-0.1.0-7"), "{refused}");
        }
        let _ = fs::remove_dir_all(data);
    }

    /// Cut off at any file it writes, it leaves a snapshot that can be put
    /// back, and is finished the next time.
    #[test]
    fn one_cut_short_is_still_put_back_and_done_the_next_time() {
        let (data, snap) = hub("cut");
        fs::write(snap.join(".keys.db.new"), "OLD half").unwrap();
        // The log is gone and unlisted, the database not yet replaced.
        let mut listed = listed_in(&snap).unwrap().unwrap();
        listed["files"] = json!(["keys.db", "local.key", "master.key", "record.db"]);
        crate::write_json(&snap.join("snapshot.json"), &listed).unwrap();
        fs::remove_file(snap.join("keys.db-wal")).unwrap();
        refresh_key_backups(&data, &data.join("fresh")).unwrap();
        assert_eq!(holding(&data.join("backups"), "OLD"), Vec::<PathBuf>::new());
        // A key the hub keeps elsewhere now is not left in the snapshot, nor
        // is one listed that is not there.
        fs::remove_file(data.join("master.key")).unwrap();
        fs::remove_file(snap.join("keys.db")).unwrap();
        refresh_key_backups(&data, &data.join("fresh")).unwrap();
        assert!(!snap.join("master.key").exists());
        restore(&data, &snap, "0.2.0").unwrap();
        assert_eq!(read(data.join("keys.db")), "NEW keys");
        // One never whole only loses its keys; no backups at all is fine.
        let part = data.join("backups/pre-0.4.0");
        fs::create_dir_all(&part).unwrap();
        fs::write(part.join("keys.db"), "OLD keys").unwrap();
        refresh_key_backups(&data, &data.join("fresh")).unwrap();
        assert!(part.exists() && !part.join("keys.db").exists());
        fs::remove_dir_all(data.join("backups")).unwrap();
        refresh_key_backups(&data, &data.join("fresh")).unwrap();
        let _ = fs::remove_dir_all(data);
    }

    #[test]
    fn what_holds_keys_is_told_by_name() {
        for name in ["keys.db", "keys.db-wal", "keys.db-shm", "keys.db-journal", "master.key", "local.key", ".keys.db.new", ".master.key.new", WORK, READY] {
            assert!(holds_keys(name), "{name}");
        }
        for name in ["record.db", "record.db-wal", "snapshot.json", "keys.dbx", "monkeys.db", "master.key.lock", "warm.json", "keys.db.old"] {
            assert!(!holds_keys(name), "{name}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_snapshot_and_what_it_puts_back_are_the_owners_alone() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let set = |path: &Path, mode| fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        let data = scratch("modes");
        for (name, was) in [("record.db", 0o644), ("keys.db", 0o666), ("master.key", 0o400)] {
            fs::write(data.join(name), name).unwrap();
            set(&data.join(name), was);
        }
        // One an older watchdog made, open to all.
        fs::create_dir(data.join("backups")).unwrap();
        set(&data.join("backups"), 0o755);
        for reflink in [true, false] {
            let snap = crate::snapshot_with(&data, "0.2.0", None, reflink).unwrap().dir;
            assert_eq!((mode(&data.join("backups")), mode(&snap)), (0o700, 0o700));
            assert_eq!((mode(&snap.join("record.db")), mode(&snap.join("keys.db")), mode(&snap.join("master.key"))), (0o600, 0o600, 0o400));
        }
        let kept = restore(&data, &data.join("backups/pre-0.2.0"), "0.2.0").unwrap();
        assert_eq!((mode(&kept), mode(&data.join("record.db")), mode(&data.join("master.key"))), (0o700, 0o600, 0o400));
        let _ = fs::remove_dir_all(data);
    }
}
