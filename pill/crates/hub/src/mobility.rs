//! Moving the hub to another machine (spec 18, "Hub Mobility Matrix").
//!
//! A node never moves: only the hub's folder does. The cutover is one
//! command on the hub that is left (`pill-hub snapshot export <folder>`):
//!
//! 1. A move must be under way (`workspace.move_hub`), and this copy not
//!    demoted already.
//! 2. The hub is paused, so no new turn starts, and the turns running are
//!    given a while to finish. Still running after it, the export is
//!    refused, naming how many, and the hub is resumed. Otherwise the
//!    attachments still being fetched are waited for, within what is left
//!    of that while, and what the channels' debounce holds is flushed to
//!    the record, the flush returning only once a batch its timer was
//!    already handing on is in too: a burst held at the cutover is in the
//!    copy. The debounce stays open.
//! 3. The folder is copied into a private folder beside `<folder>`, each
//!    SQLite database with `VACUUM INTO` (a consistent copy, WAL included;
//!    page for page where only Memory's search index is damaged),
//!    with a manifest of every file's SHA-256 and a fresh `export_id`. The
//!    node on this machine (`local-node/`: its id, its key, its harness
//!    homes) is never copied: a node stays on its machine.
//! 4. Once every file and the manifest are written, a private marker
//!    (`pending-export.json`) names the staged copy and where it goes, then
//!    this hub is demoted (`hub.demoted`, which names the export), and only
//!    then is the copy put at `<folder>` and the marker removed. Any failure
//!    before the demotion leaves nothing at `<folder>` and the hub as it
//!    was: the member can export again or call the move off. A stop at any
//!    point leaves one hub (TEAR-W8-FU1 F2): before the demotion nothing
//!    usable is at `<folder>` and this hub starts again as the hub (its
//!    start drops the marker and the staged copy); after it, this copy is
//!    demoted, and its start puts the staged copy at `<folder>`
//!    ([`finish_pending_export`]).
//!
//! The copy is made before the demotion, so the record that moves is not
//! demoted; the copy left here is, and `hub.moved` refuses a demoted
//! record, so this machine can never take the hub back with the token.
//!
//! The new machine checks every sum before it takes the copy
//! (`pill-hub move-in`), and its hub, started with the move's token,
//! finishes the move (`hub.moved`); a token that is not taken stops that
//! hub's start.
//!
//! `keys.db` moves sealed: the new machine opens it with the same master
//! key (`PILL_MASTER_KEY_HEX`, `PILL_KEY_FILE`, or the system keychain's).

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use pill_proto::command::HubDemoted;
use pill_proto::{Actor, Command, Envelope, HubState, Workspace, WORKSPACE_KEY};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::record::Record;

/// The manifest of a snapshot.
pub const MANIFEST: &str = "manifest.json";
/// Left in a hub's folder by `move-in`: the move's token and how the new
/// machine runs. Taken at the hub's start.
pub const MOVE_FILE: &str = "move.json";
/// Left in the folder of the hub being moved from the staging of its copy
/// until the copy is at the folder it goes to: where the staged copy is,
/// where it goes, and its export's id. Read at the hub's start
/// ([`finish_pending_export`]); never carried by a snapshot.
pub const PENDING_EXPORT_FILE: &str = "pending-export.json";
/// Left in a hub's folder while it runs no node on its machine.
pub const STANDALONE_FILE: &str = "standalone";
/// Left in a hub's folder when it moved to a machine that is a node
/// already: that node, started on its own, is the hub's node there, and
/// the hub never starts another.
pub const EXISTING_NODE_FILE: &str = "existing-node";

/// Folders a snapshot never carries: a node's identity, its keys and its
/// harnesses' homes stay on its machine, and what a running hub keeps of
/// itself is made again where it runs. So are its own updates: the
/// release files it fetched (fetched again if needed), the watchdog's
/// backups of this machine's binaries, and its swap's requests and answers.
/// So is what it keeps to seed cloud sandboxes with their repositories: the
/// folder it clones in (`seeding/`, a clone's key file among it while it
/// clones) and its cache of packed clones (`seeding-cache/`, up to 4 GiB),
/// cloned again from their forges where the hub goes. And what an older hub
/// left that no hub reads any more: [`RETIRED_DIR`], written out here as
/// PillBench reads this list from the source (`bench/kit/kit.test.mjs`) and
/// its `SNAPSHOT_SKIPPED_DIRS` holds the same one.
const SKIPPED_DIRS: &[&str] = &[crate::local::LOCAL_NODE_DIR, "run", "homes", "releases", "backups", "upgrade", "seeding", "seeding-cache", "craft"];

/// Where an older hub kept the web apps it downloaded for a studio since
/// removed: public release files alone, up to 239 MB an app. Nothing reads
/// it now: removed as the hub starts ([`remove_retired`]).
const RETIRED_DIR: &str = "craft";

/// Removes what an older hub left in `data` that no hub reads any more
/// ([`RETIRED_DIR`]); answers whether there was any. Only a folder of the
/// hub's own: a link or a file by that name is someone else's, and stays.
pub(crate) fn remove_retired(data: &Path) -> std::io::Result<bool> {
    let dir = data.join(RETIRED_DIR);
    match std::fs::symlink_metadata(&dir) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&dir).map(|()| true),
        Ok(_) => Ok(false),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

/// Folders of content kept by the hub as it was given (a skill's files, an
/// upload, a held file the owner chose to see, a picture, a page): every
/// file under them is copied byte for byte, never opened as a database,
/// whatever its first bytes say, and whatever its name (a sender's
/// `Cargo.lock`, `manifest.json` or `homes` is theirs, not the hub's).
/// Only the hub's own half-written files there stay behind
/// ([`content_partial`], [`upload_copying`], [`upload_listing`]). A member's
/// `.sqlite` upload travels as sent, and a file that only starts like a
/// database never stops the snapshot.
const BYTE_FOR_BYTE_DIRS: &[&str] = &["skill_blobs", "uploads", "quarantine", "wiki_assets", "pictures", "pages"];

/// The content folders the hub writes into itself, beside its own
/// half-written files (`.<name>.partial`, renamed into place once whole).
/// Uploads and held files are named for their senders instead, and are
/// written elsewhere first (`.staging`, `.incoming`), or where a drive
/// cannot link them into place, copied beside it ([`upload_copying`]).
const HUB_WRITTEN_DIRS: &[&str] = &["skill_blobs", "wiki_assets", "pictures", "pages"];

/// Whether this system holds two names that differ by case alone for one
/// file, as Windows does (`NODE.KEY` opens `node.key`): the names a snapshot
/// leaves out are then matched in any case.
const ANY_CASE: bool = cfg!(windows);

/// A path as the lists here are matched against it: in lower case where the
/// system takes names in `any_case` (every name in the lists is in lower
/// case), else as it is. Only ever matched: a file is read, copied and named
/// in the manifest by its own spelling. For names this system holds alone:
/// joined again on Windows, a part such as `a:b` would replace those before
/// it, as a drive does ([`left_behind`] joins none).
fn as_matched(rel: &Path, any_case: bool) -> PathBuf {
    if any_case {
        rel.components().map(|part| part.as_os_str().to_string_lossy().to_lowercase()).collect()
    } else {
        rel.to_path_buf()
    }
}

/// The first part of a path, when it is a plain name.
fn first_part(rel: &Path) -> Option<&str> {
    match rel.components().next() {
        Some(std::path::Component::Normal(first)) => first.to_str(),
        _ => None,
    }
}

/// Whether a file in the folder `under` (relative to the hub's) is content
/// copied byte for byte ([`BYTE_FOR_BYTE_DIRS`]).
fn byte_for_byte(under: &Path) -> bool {
    first_part(under).is_some_and(|first| BYTE_FOR_BYTE_DIRS.contains(&first))
}

/// Whether a file named `name` in the folder `under` is one the hub was
/// still writing into a content folder of its own ([`HUB_WRITTEN_DIRS`]):
/// a dot, then `.partial` at its end. Never carried.
fn content_partial(under: &Path, name: &str) -> bool {
    first_part(under).is_some_and(|first| HUB_WRITTEN_DIRS.contains(&first)) && name.starts_with('.') && name.ends_with(".partial")
}

/// Whether a file named `name` in the folder `under` is an upload or a held
/// file still being copied into place, or what a crash left of one
/// ([`pill_files::ingest::is_copy_part`]): it may be gone by the time it is
/// read. Left out when a snapshot is made; one that carries it (made
/// before) is still taken, so [`never_carried`] does not name it.
fn upload_copying(under: &Path, name: &str) -> bool {
    first_part(under).is_some_and(|first| first == "uploads" || first == "quarantine") && pill_files::ingest::is_copy_part(name)
}

/// Whether a file named `name` in the folder `under` is what the hub says
/// of an upload or a held file (its index, its lists by content) while it is
/// written, or what a crash left of one
/// ([`crate::attachments::is_list_temp`]). As [`upload_copying`]: left out
/// when a snapshot is made, still taken from one made before.
fn upload_listing(under: &Path, name: &str) -> bool {
    ["uploads", "quarantine"].iter().any(|store| under.strip_prefix(store).is_ok_and(|under| crate::attachments::is_list_temp(under, name)))
}

/// Files a snapshot never carries: what a running hub writes of itself.
fn skipped(name: &str) -> bool {
    name.ends_with("-wal")
        || name.ends_with("-shm")
        || name.ends_with("-journal")
        || name.ends_with(".addr")
        || name.ends_with(".sock")
        || name.ends_with(".lock")
        || name.ends_with(".pid")
        // A download not finished (a dictation model's file) is not the
        // model: it is fetched again where the hub goes.
        || name.ends_with(".partial")
        || name == "node.key"
        || name == crate::gateway::LOG_FILE
        || name == crate::gateway::SPOOL_FILE
        || name == crate::gateway::SETUP_FILE
        || name == crate::gateway::PROGRAM_FILE
        || name == MOVE_FILE
        || name == PENDING_EXPORT_FILE
        || name == MANIFEST
        || name == STANDALONE_FILE
        || name == EXISTING_NODE_FILE
        // The key keys.db is sealed under never travels beside it: the new
        // machine is given it the way this one was (`PILL_MASTER_KEY_HEX`,
        // `PILL_KEY_FILE`, or a `master.key` the owner puts there).
        || name == crate::keys::kek::MASTER_FILE
        // The relay key kept in a plain file before keys.db held it: moved
        // into keys.db (or dropped) where it was, never carried.
        || name == crate::relay::LEGACY_IDENTITY_FILE
}

/// Whether a file's path in a snapshot is one a snapshot never carries: as
/// [`copy_tree`] leaves out, so what it copies is always taken. Under a
/// content folder that is the hub's half-written files alone. The folders
/// it names ([`SKIPPED_DIRS`], `homes`) are folders here too: a plain file
/// so named is carried (Git keeps a branch `homes` as one).
fn never_carried(rel: &Path) -> bool {
    if byte_for_byte(rel) {
        let under = rel.parent().unwrap_or(rel);
        return rel.file_name().and_then(|n| n.to_str()).is_some_and(|name| content_partial(under, name));
    }
    let under = rel.parent().unwrap_or(Path::new(""));
    first_part(under).is_some_and(|first| SKIPPED_DIRS.contains(&first)) || under.components().any(|c| c.as_os_str() == "homes") || rel.file_name().and_then(|n| n.to_str()).is_some_and(skipped)
}

/// Whether [`copy_tree`] leaves out the folder (`dir`) or file at `rel` in
/// the hub's folder, its names matched in `any_case` or as they are
/// ([`as_matched`]). What it does not leave out is never one
/// [`never_carried`] refuses where the names are read the same way.
fn left_out(rel: &Path, dir: bool, any_case: bool) -> bool {
    let at = as_matched(rel, any_case);
    let under = at.parent().unwrap_or(Path::new(""));
    let Some(name) = at.file_name().and_then(|name| name.to_str()) else { return false };
    if !dir {
        return if byte_for_byte(under) { content_partial(under, name) || upload_copying(under, name) || upload_listing(under, name) } else { skipped(name) };
    }
    // Uploads still being put together (`uploads/.staging`) or
    // stored (`uploads/.incoming`, `quarantine/.incoming`) are not
    // made again from a snapshot: left out when one is made. One
    // that carries them (made before) is still taken.
    let transient = (under == Path::new("uploads") && (name == crate::attachments::STAGING || name == ".incoming")) || (under == Path::new("quarantine") && name == ".incoming");
    // The runners the hub installed for dictation are this
    // machine's programs: the hub there installs its own platform's
    // as it starts (`Dictation::follow`).
    // Recordings still coming in, or being written down, are never
    // carried: speech, and nothing the hub there could go on with.
    let dictation = under == Path::new("dictation") && (name == "runners" || name == "streams");
    // Read aloud's runners, the same (`Tts::follow`): its voice models are
    // carried, each file's sum checked where it is taken.
    let tts = under == Path::new("tts") && name == "runners";
    // A folder a sender named `homes` is theirs: only the hub's own
    // harness homes stay.
    let homes = name == "homes" && !byte_for_byte(under);
    (under.as_os_str().is_empty() && SKIPPED_DIRS.contains(&name)) || homes || transient || dictation || tts
}

/// Whether a path an older hub's manifest names is left behind, neither
/// checked nor taken: what is in its sandbox seeding and seed cache
/// (0.1.1-redpill.38), both made again from their forges, and in
/// [`RETIRED_DIR`], which no hub reads any more. A plain file by one of
/// those names is someone else's, and carried. Asked before the path is held
/// to this system's names: nothing is opened by it, so one it could not hold
/// (`seeding/repo/a:b`) never stops the move. Its parts are looked at where
/// they are, never joined again ([`as_matched`]).
fn left_behind(rel: &Path, any_case: bool) -> bool {
    let Some(first) = first_part(rel) else { return false };
    let first = if any_case { first.to_lowercase() } else { first.to_owned() };
    rel.components().nth(1).is_some() && ["seeding", "seeding-cache", RETIRED_DIR].contains(&first.as_str())
}

/// A path a snapshot's manifest names, as this system tells names apart
/// ([`as_named_here`]); none when it is left behind ([`left_behind`]).
/// Refused when it is outside the snapshot, no name here, or never carried.
/// Asked of every file as a snapshot is taken ([`verify`]) and, before the
/// hub that makes it is demoted, as it is made ([`manifest_of`]).
fn named_in_snapshot(rel: &Path) -> Result<Option<PathBuf>, String> {
    if rel.is_absolute() || rel.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
        return Err(format!("{} is outside the snapshot", rel.display()));
    }
    if left_behind(rel, ANY_CASE) {
        return Ok(None);
    }
    let named = as_named_here(rel)?;
    if never_carried(&named) {
        return Err(format!("{} is never part of a hub's snapshot: a node's identity and keys stay on its machine", rel.display()));
    }
    Ok(Some(named))
}

/// Whether `path` is an SQLite database, by its first 16 bytes.
///
/// Read with `pread` on the hub's kept descriptor of the file
/// ([`crate::fleet::open_live_readonly_if`]), never one opened and closed
/// again: an export runs with the hub up, and closing any descriptor of a
/// live database lets go of every SQLite lock (POSIX `fcntl`) the hub
/// holds on it. Only a database's descriptor stays open (as a warm
/// snapshot's do); any other file's is closed again, as copying it does.
///
/// A file shorter than a header is not a database. Any other error (no
/// descriptor left, a file that cannot be read) is said, never taken for
/// "not a database": that would copy a live database byte for byte. One
/// whose read failed keeps its descriptor.
///
/// On Windows the header is read at its offset by a read that names it
/// (`win_os::read_exact_at`), never racing the kept handle's position.
fn is_sqlite(path: &Path) -> Result<bool, String> {
    #[cfg(unix)]
    use std::os::unix::fs::FileExt as _;
    let mut read = Ok(false);
    crate::fleet::open_live_readonly_if(path, |file| {
        let mut head = [0u8; 16];
        #[cfg(unix)]
        let got = file.read_exact_at(&mut head, 0);
        #[cfg(windows)]
        let got = crate::win_os::read_exact_at(file, &mut head, 0);
        read = match got {
            Ok(()) => Ok(&head == b"SQLite format 3\0"),
            Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => Ok(false),
            Err(err) => Err(err),
        };
        !matches!(read, Ok(false))
    })
    .map_err(|err| format!("{}: {err}", path.display()))?;
    read.map_err(|err| format!("{}: {err}", path.display()))
}

fn sum_of(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|err| format!("{}: {err}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut buf).map_err(|err| format!("{}: {err}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(crate::keys::hex(&hasher.finalize()))
}

/// A folder only this user may enter.
fn private_dir(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path).map_err(|err| format!("{}: {err}", path.display()))?;
    set_mode(path, 0o700)
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).map_err(|err| format!("{}: {err}", path.display()))
}

/// Windows keeps no mode, only a file's read-only attribute, which a copy
/// takes from its original: taken off a file its owner may write, as Unix's
/// `0600` does, or the copy could neither be forced to disk nor written
/// again.
#[cfg(not(unix))]
#[allow(clippy::permissions_set_readonly_false)] // not Unix: opens it to no one else
fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    let said = |err: std::io::Error| format!("{}: {err}", path.display());
    let meta = std::fs::metadata(path).map_err(said)?;
    let mut permissions = meta.permissions();
    if meta.is_file() && mode & 0o200 != 0 && permissions.readonly() {
        permissions.set_readonly(false);
        std::fs::set_permissions(path, permissions).map_err(said)?;
    }
    Ok(())
}

/// Whether a sync failed only because the file system does not offer it
/// (TEAR-W8-FU1 r1/r2): macOS's `F_FULLFSYNC` on a USB stick, a network
/// share or exFAT, or a folder's `fsync` where folders cannot be synced.
fn sync_unsupported(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::Unsupported || unsupported_errno(err)
}

/// Whether the system's error says the call is not offered there.
#[cfg(unix)]
fn unsupported_errno(err: &std::io::Error) -> bool {
    err.raw_os_error().is_some_and(|code| [libc::EINVAL, libc::ENOTSUP, libc::EOPNOTSUPP].contains(&code))
}

/// Windows's `ERROR_INVALID_FUNCTION` and `ERROR_NOT_SUPPORTED`: what a
/// file system that has no such call answers.
#[cfg(not(unix))]
fn unsupported_errno(err: &std::io::Error) -> bool {
    err.raw_os_error().is_some_and(|code| [1, 50].contains(&code))
}

/// A plain `fsync`: on macOS, what `sync_all`'s `F_FULLFSYNC` falls back to
/// where the file system does not take it.
#[cfg(unix)]
fn plain_fsync(file: &std::fs::File) -> std::io::Result<()> {
    use std::os::unix::io::AsRawFd as _;
    // SAFETY: the descriptor is the open file's own, alive for the call.
    if unsafe { libc::fsync(file.as_raw_fd()) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(not(unix))]
fn plain_fsync(file: &std::fs::File) -> std::io::Result<()> {
    file.sync_all()
}

/// Forces an open file to disk with `full` (`sync_all`), falling back to a
/// plain `fsync` (`plain`) where the file system does not offer the full one.
fn sync_with(file: &std::fs::File, full: impl FnOnce(&std::fs::File) -> std::io::Result<()>, plain: impl FnOnce(&std::fs::File) -> std::io::Result<()>) -> std::io::Result<()> {
    match full(file) {
        Err(err) if sync_unsupported(&err) => plain(file),
        done => done,
    }
}

/// A file's bytes forced to disk: `sync_all`, or a plain `fsync` where the
/// file system does not take the full one (TEAR-W8-FU1 r1).
#[cfg(any(test, not(target_vendor = "apple")))] // macOS syncs a copy all at once (`Unsynced::sync_rest`)
fn sync_file(path: &Path) -> Result<(), String> {
    open_to_sync(path)
        .and_then(|f| sync_with(&f, |f| f.sync_all(), plain_fsync))
        .map_err(|err| format!("{} was not written to disk: {err}", path.display()))
}

/// A file opened to be forced to disk, its bytes left as they are. Unix
/// syncs whatever descriptor it is given; Windows flushes only a handle that
/// may write (`FlushFileBuffers` answers access denied to any other).
#[cfg(any(test, not(target_vendor = "apple")))] // macOS syncs a copy all at once (`Unsynced::sync_rest`)
fn open_to_sync(path: &Path) -> std::io::Result<std::fs::File> {
    #[cfg(windows)]
    {
        std::fs::OpenOptions::new().write(true).open(path)
    }
    #[cfg(not(windows))]
    {
        std::fs::File::open(path)
    }
}

/// What a folder's sync came to: done, or not offered by its file system
/// (said, never failing the move: TEAR-W8-FU1 r2).
fn dir_synced(path: &Path, synced: std::io::Result<()>) -> Result<(), String> {
    match synced {
        Ok(()) => Ok(()),
        Err(err) if sync_unsupported(&err) => {
            eprintln!("pill-hub: {}'s entries could not be forced to disk here ({err}): its file system does not offer it", path.display());
            Ok(())
        }
        Err(err) => Err(format!("{} was not written to disk: {err}", path.display())),
    }
}

/// A folder's entries (a file made, renamed or removed in it) forced to
/// disk: the step that makes a rename survive a power cut.
#[cfg(unix)]
fn sync_dir(path: &Path) -> Result<(), String> {
    dir_synced(path, std::fs::File::open(path).and_then(|f| f.sync_all()))
}

/// On Windows the folder's buffers are flushed, through a handle that may
/// write it: no folder opens there as a file does.
#[cfg(windows)]
fn sync_dir(path: &Path) -> Result<(), String> {
    dir_synced(path, pill_platform::sealed_root::sync_dir(path))
}

/// What a copy made and still has to force to disk, once every file is
/// written (TEAR-W8-FU1 r1): its files, then its folders, deepest first.
#[derive(Default)]
struct Unsynced {
    files: Vec<PathBuf>,
    dirs: Vec<PathBuf>,
}

impl Unsynced {
    /// Forces all of it to disk in one pass after the copy, so the disk
    /// writes the copy back while it is made rather than one file at a
    /// time. On Linux one `syncfs` of the staged copy's file system does it
    /// all. On macOS each file and folder gets a plain `fsync` (to the
    /// drive's cache), then one `F_FULLFSYNC` flushes the drive once for
    /// all of them, rather than once each (TEAR-W8-FU2 m1). Elsewhere, or
    /// where those fail, each file and folder is synced in turn.
    fn sync(&self, root: &Path) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::io::AsRawFd as _;
            if let Ok(dir) = std::fs::File::open(root) {
                // SAFETY: the descriptor is the open folder's own.
                if unsafe { libc::syncfs(dir.as_raw_fd()) } == 0 {
                    return Ok(());
                }
            }
        }
        self.sync_rest(root)
    }

    /// Elsewhere than macOS (or where Linux's `syncfs` failed): each file,
    /// then each folder, deepest first.
    #[cfg(not(target_vendor = "apple"))]
    fn sync_rest(&self, _root: &Path) -> Result<(), String> {
        for file in &self.files {
            sync_file(file)?;
        }
        for dir in self.dirs.iter().rev() {
            sync_dir(dir)?;
        }
        Ok(())
    }

    /// macOS: a plain `fsync` of each file and folder, then one
    /// `F_FULLFSYNC` on the copy's folder, the drive flush they all share.
    /// A drive that takes no `F_FULLFSYNC` has had its plain `fsync`s.
    #[cfg(target_vendor = "apple")]
    fn sync_rest(&self, root: &Path) -> Result<(), String> {
        use std::os::unix::io::AsRawFd as _;
        for file in &self.files {
            std::fs::File::open(file).and_then(|f| plain_fsync(&f)).map_err(|err| format!("{} was not written to disk: {err}", file.display()))?;
        }
        for dir in self.dirs.iter().rev() {
            dir_synced(dir, std::fs::File::open(dir).and_then(|f| plain_fsync(&f)))?;
        }
        let folder = std::fs::File::open(root).map_err(|err| format!("{}: {err}", root.display()))?;
        // SAFETY: the descriptor is the open folder's own.
        if unsafe { libc::fcntl(folder.as_raw_fd(), libc::F_FULLFSYNC) } == -1 {
            let err = std::io::Error::last_os_error();
            if !sync_unsupported(&err) {
                return Err(format!("{} was not written to disk: {err}", root.display()));
            }
        }
        Ok(())
    }
}

/// What the entry at `rel` in the hub's folder is, from the answer (`read`)
/// the system gave; none when it is gone and is one [`copy_tree`] leaves
/// out by its name, as a file or as a folder. Some file systems tell what an
/// entry is only by looking at it again, and a file the hub was still
/// writing may be renamed or removed since it was listed. Anything else gone
/// stops the snapshot: it should have been carried.
fn kind_of(rel: &Path, read: std::io::Result<std::fs::FileType>) -> Result<Option<std::fs::FileType>, String> {
    match read {
        Ok(kind) => Ok(Some(kind)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound && (left_out(rel, false, ANY_CASE) || left_out(rel, true, ANY_CASE)) => Ok(None),
        Err(err) => Err(format!("{}: {err}", rel.display())),
    }
}

/// Copies `from` into `to`, the databases by `VACUUM INTO` (never a file
/// of content, [`BYTE_FOR_BYTE_DIRS`], copied as it is), every folder
/// this user's alone and every file readable by this user alone. Returns
/// each file's path under `to` with its sum and size.
fn copy_tree(from: &Path, to: &Path, under: &Path, out: &mut Vec<(String, String, u64)>, unsynced: &mut Unsynced) -> Result<(), String> {
    private_dir(to)?;
    unsynced.dirs.push(to.to_path_buf());
    let as_sent = byte_for_byte(&as_matched(under, ANY_CASE));
    let entries = std::fs::read_dir(from).map_err(|err| format!("{}: {err}", from.display()))?;
    for entry in entries {
        let entry = entry.map_err(|err| format!("{}: {err}", from.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        let rel = under.join(&name);
        let Some(kind) = kind_of(&rel, entry.file_type())? else { continue };
        if kind.is_symlink() {
            continue;
        }
        let target = to.join(&name);
        if kind.is_dir() {
            if left_out(&rel, true, ANY_CASE) {
                continue;
            }
            copy_tree(&path, &target, &rel, out, unsynced)?;
            continue;
        }
        if !kind.is_file() || left_out(&rel, false, ANY_CASE) {
            continue;
        }
        if !as_sent && is_sqlite(&path)? {
            let conn = rusqlite::Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)
                .map_err(|err| format!("{}: {err}", path.display()))?;
            conn.busy_timeout(Duration::from_secs(10)).map_err(|err| err.to_string())?;
            // Past a damaged table of the record's search index that SQLite
            // can neither read nor drop, or the hub could never move.
            pill_record::copy_database(&conn, &target).map_err(|err| format!("{} was not copied: {err}", path.display()))?;
        } else {
            std::fs::copy(&path, &target).map_err(|err| format!("{} was not copied: {err}", path.display()))?;
        }
        set_mode(&target, 0o600)?;
        unsynced.files.push(target.clone());
        let size = std::fs::metadata(&target).map(|m| m.len()).map_err(|err| format!("{}: {err}", target.display()))?;
        out.push((manifest_path(&rel), sum_of(&target)?, size));
    }
    Ok(())
}

/// A copied file's path as the manifest names it: its parts joined by `/`
/// whatever system made the snapshot, so a hub moves between them. (On Unix
/// a backslash is a character of a name, and stays.)
fn manifest_path(rel: &Path) -> String {
    let rel = rel.to_string_lossy();
    if cfg!(windows) { rel.replace('\\', "/") } else { rel.into_owned() }
}

/// Whether `to` may take a snapshot: absent, or an empty folder.
fn free_for_snapshot(to: &Path) -> Result<(), String> {
    if to.exists() && std::fs::read_dir(to).map_err(|err| format!("{}: {err}", to.display()))?.next().is_some() {
        return Err(format!("{} is not empty", to.display()));
    }
    Ok(())
}

/// Makes `to` ready to take the snapshot by a rename alone, before the hub
/// is demoted (TEAR-W8-FU1 P1-1): absent is ready; an empty folder the
/// member made for it is removed now, so a folder that cannot be replaced
/// (a mount point, one in a sticky folder another user owns) fails here,
/// while the hub is still the hub. A link, a file or a folder that is not
/// empty is refused. Answers whether an empty folder was removed (made
/// again if the demotion does not happen).
fn prepare_destination(to: &Path) -> Result<bool, String> {
    if !check_destination(to)? {
        return Ok(false);
    }
    std::fs::remove_dir(to).map_err(|err| format!("{} cannot be replaced by the snapshot ({err}): name a new folder, inside it for instance", to.display()))?;
    Ok(true)
}

/// What `to` is, looked at without changing it: `false` when absent,
/// `true` when an empty folder; a link, a file or a folder that is not
/// empty is refused. Cheap: the export asks it first, before it pauses,
/// freezes or copies anything (TEAR-W8-FU1 r3), and again just before the
/// demotion ([`prepare_destination`]).
fn check_destination(to: &Path) -> Result<bool, String> {
    let meta = match std::fs::symlink_metadata(to) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(format!("{}: {err}", to.display())),
    };
    if meta.file_type().is_symlink() {
        return Err(format!("{} is a link: name a folder itself, new or empty", to.display()));
    }
    if !meta.is_dir() {
        return Err(format!("{} is not a folder", to.display()));
    }
    free_for_snapshot(to)?;
    Ok(true)
}

/// Waits while the file `var` names exists (20 s at most): a test holds an
/// export there, between the demotion and the copy being put in place.
async fn paused_for_test(var: &str) {
    let Some(path) = std::env::var_os(var).map(PathBuf::from) else { return };
    let until = tokio::time::Instant::now() + Duration::from_secs(20);
    while path.exists() && tokio::time::Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The manifest of the files copied, each its path, sum and size. Refused
/// when it would name one [`verify`] refuses by its name: found here, the
/// hub is still the hub.
fn manifest_of(files: &[(String, String, u64)], dest: &str, export_id: &str) -> Result<Value, String> {
    for (path, _, _) in files {
        named_in_snapshot(Path::new(path))?;
    }
    Ok(json!({
        "pill_snapshot": 1,
        "export_id": export_id,
        "made_at": crate::now_ms(),
        "to": dest,
        "files": files.iter().map(|(path, sum, size)| json!({ "path": path, "sha256": sum, "bytes": size })).collect::<Vec<_>>(),
    }))
}

/// The snapshot, made whole in `staging`: every file, then the manifest.
/// `to`, where it will go, is left untouched, and must still be free for it
/// ([`free_for_snapshot`]). Answers how many files and bytes it holds.
fn stage_snapshot(data: &Path, staging: &Path, to: &Path, dest: &str, export_id: &str) -> Result<(usize, u64), String> {
    let mut files = Vec::new();
    let mut unsynced = Unsynced::default();
    copy_tree(data, staging, Path::new(""), &mut files, &mut unsynced)?;
    let bytes: u64 = files.iter().map(|f| f.2).sum();
    let manifest = manifest_of(&files, dest, export_id)?;
    write_private(&staging.join(MANIFEST), &serde_json::to_vec_pretty(&manifest).map_err(|err| err.to_string())?)?;
    // Every file and folder copied, forced to disk in one pass, so the copy
    // is whole on disk before the hub is demoted.
    unsynced.sync(staging)?;
    if let Some(parent) = staging.parent() {
        sync_dir(parent)?;
    }
    free_for_snapshot(to)?;
    Ok((files.len(), bytes))
}

/// The staged snapshot takes `to`'s place. An empty folder the member made
/// for it is replaced; one that is not empty is never touched.
fn place_snapshot(staging: &Path, to: &Path) -> Result<Placed, String> {
    place_snapshot_with(staging, to, sync_dir)
}

/// A snapshot renamed into place, and whether the rename is on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Placed {
    /// At `to`, its folder forced to disk: the marker may go.
    Synced,
    /// At `to`, but its folder could not be forced to disk (why): placed
    /// all the same, never reported as not put in place, and the marker
    /// kept, so a power cut that loses the rename is finished at the next
    /// start (TEAR-W8-FU2 m3, m5).
    Unsynced(String),
}

impl Placed {
    /// Whether the marker is kept for the next start.
    fn keeps_marker(&self) -> bool {
        matches!(self, Placed::Unsynced(_))
    }
}

/// [`place_snapshot`], its folder's sync given (a test makes it fail).
fn place_snapshot_with(staging: &Path, to: &Path, sync_parent: impl FnOnce(&Path) -> Result<(), String>) -> Result<Placed, String> {
    if to.exists() {
        std::fs::remove_dir(to).map_err(|err| format!("{}: {err}", to.display()))?;
    }
    std::fs::rename(staging, to).map_err(|err| format!("the snapshot could not be put at {}: {err}", to.display()))?;
    // The rename itself, on disk. The snapshot is at `to` already: a
    // failure here is said, never reported as the copy not put in place
    // (TEAR-W8-FU2 r1, m3).
    match to.parent().map(sync_parent) {
        Some(Err(why)) => {
            eprintln!("pill-hub: the snapshot is at {}, but its folder was not forced to disk: {why}; the move's marker is kept for the next start", to.display());
            Ok(Placed::Unsynced(why))
        }
        _ => Ok(Placed::Synced),
    }
}

/// The snapshot staged and put at `to` at once, with no demotion between:
/// as the tests of what a snapshot carries make one.
#[cfg(test)]
fn make_snapshot(data: &Path, staging: &Path, to: &Path, dest: &str, export_id: &str) -> Result<(usize, u64), String> {
    let made = stage_snapshot(data, staging, to, dest, export_id)?;
    prepare_destination(to)?;
    place_snapshot(staging, to)?;
    Ok(made)
}

/// A move's export whose copy is staged and not yet at the folder it goes
/// to ([`PENDING_EXPORT_FILE`]).
#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingExport {
    staging: PathBuf,
    to: PathBuf,
    export_id: String,
}

/// The marker, written whole or not at all: to a file beside it (never
/// carried: `.partial`), forced to disk, renamed into place, and the folder
/// forced to disk.
fn write_pending(data: &Path, pending: &PendingExport) -> Result<(), String> {
    let body = json!({ "staging": pending.staging, "to": pending.to, "export_id": pending.export_id });
    let partial = data.join(format!("{PENDING_EXPORT_FILE}.partial"));
    let written = write_private(&partial, &serde_json::to_vec(&body).map_err(|err| err.to_string())?)
        .and_then(|()| std::fs::rename(&partial, data.join(PENDING_EXPORT_FILE)).map_err(|err| format!("{}: {err}", data.join(PENDING_EXPORT_FILE).display())))
        .and_then(|()| sync_dir(data));
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    written
}

fn read_pending(data: &Path) -> Result<Option<PendingExport>, String> {
    let path = data.join(PENDING_EXPORT_FILE);
    let text = match std::fs::read(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("{}: {err}", path.display())),
    };
    let body: Value = serde_json::from_slice(&text).map_err(|err| format!("{}: {err}", path.display()))?;
    let field = |name: &str| body[name].as_str().filter(|v| !v.is_empty()).map(str::to_owned).ok_or_else(|| format!("{} names no {name}", path.display()));
    Ok(Some(PendingExport { staging: PathBuf::from(field("staging")?), to: PathBuf::from(field("to")?), export_id: field("export_id")? }))
}

fn remove_pending(data: &Path) -> Result<(), String> {
    match std::fs::remove_file(data.join(PENDING_EXPORT_FILE)) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("{}: {err}", data.join(PENDING_EXPORT_FILE).display())),
    }
}

/// Whether `staging` is a folder an export staged (`.<name>.partial-<id>`):
/// only such a folder is ever removed for a stale marker.
fn is_staging_of(staging: &Path, export_id: &str) -> bool {
    staging.file_name().and_then(|n| n.to_str()).is_some_and(|name| name.starts_with('.') && name.ends_with(&format!(".partial-{export_id}")))
}

/// Whether the snapshot at `to` is this export's.
fn placed(to: &Path, export_id: &str) -> bool {
    std::fs::read(to.join(MANIFEST))
        .ok()
        .and_then(|text| serde_json::from_slice::<Value>(&text).ok())
        .is_some_and(|manifest| manifest["export_id"].as_str() == Some(export_id))
}

/// Why a move's export left unfinished could not be finished at the
/// hub's start ([`finish_pending_export`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unfinished {
    /// The hub must not start: its record is not demoted, yet the
    /// export's snapshot is in place for a new machine to take (a demotion
    /// lost to a power cut on a disk that does not keep the record's
    /// commits): two hubs could run.
    RefuseStart(String),
    /// Said, and the hub starts as its record says.
    Said(String),
}

/// Finishes, at the hub's start, a move's export that a stop cut short
/// (TEAR-W8-FU1 F2), by what the record says of this copy (`demoted`: its
/// workspace's `moved_to` is set):
///
/// - demoted: the stop came after `hub.demoted`, so the staged copy is put
///   at the folder it goes to (unless it is there already) and the marker
///   removed. The hub that moves is that copy; this one runs nothing.
/// - not demoted: the stop came before `hub.demoted`, so nothing usable was
///   put anywhere and this hub is still the hub. The marker (whole or not)
///   and the staged copy are let go. A snapshot of this export already in
///   place refuses the start ([`Unfinished::RefuseStart`]).
///
/// `None` when no export was pending; else what was done, to be said.
/// Blocking: it may remove a large staged copy.
pub fn finish_pending_export(data: &Path, demoted: bool) -> Result<Option<String>, Unfinished> {
    let pending = match read_pending(data) {
        Ok(Some(pending)) => pending,
        Ok(None) => return Ok(None),
        // Not demoted: whatever the marker named was never put in place,
        // so a marker that does not read is let go.
        Err(why) if !demoted => {
            remove_pending(data).map_err(Unfinished::Said)?;
            return Ok(Some(format!("a move's export left a marker that did not read ({why}): this hub was never demoted, so it was removed and the hub runs as it did")));
        }
        Err(why) => return Err(Unfinished::Said(why)),
    };
    let PendingExport { staging, to, export_id } = &pending;
    if !demoted {
        if placed(to, export_id) {
            return Err(Unfinished::RefuseStart(format!(
                "this hub's record is not demoted, but its move's snapshot ({export_id}) is at {}, for a new machine to take with the move's token: two hubs could run. If the move is off, remove the snapshot at {} (this hub then starts, and lets its marker go itself); if the new machine runs the hub, leave this one stopped",
                to.display(),
                to.display()
            )));
        }
        if is_staging_of(staging, export_id) && staging.exists() {
            let _ = std::fs::remove_dir_all(staging);
        }
        remove_pending(data).map_err(Unfinished::Said)?;
        return Ok(Some(format!("a move's export ({export_id}) stopped before this hub was demoted: its staged copy was let go, and this hub runs as it did")));
    }
    if placed(to, export_id) {
        remove_pending(data).map_err(Unfinished::Said)?;
        return Ok(Some(format!("the move's snapshot ({export_id}) is at {} already", to.display())));
    }
    if !staging.is_dir() {
        return Err(Unfinished::Said(format!("this hub was demoted for a move ({export_id}), but its staged snapshot at {} is gone and nothing is at {}", staging.display(), to.display())));
    }
    let placed = place_snapshot(staging, to)
        .map_err(|why| Unfinished::Said(format!("this hub was demoted for a move ({export_id}); its snapshot is staged at {}, but {why}: move that folder to {} by hand", staging.display(), to.display())))?;
    if !placed.keeps_marker() {
        remove_pending(data).map_err(Unfinished::Said)?;
    }
    Ok(Some(format!("the move's snapshot ({export_id}), staged before a stop, is at {} now", to.display())))
}

/// Whether an export whose `hub.demoted` came back failed
/// (`Rejected::Failed`: the writer stopped, or its commit failed in SQLite,
/// `Stop::Sql`) keeps its marker and staged copy for the next start: unless
/// the record, read again, says plainly this copy is not demoted
/// (`Ok(Some(false))`), when the export may be undone (TEAR-W8-FU2 r4, m2:
/// only once the hub's resume has also been committed after it).
/// `moved`: whether the workspace read back has `moved_to` set.
fn keep_after_failed_demotion(moved: &Result<Option<bool>, String>) -> bool {
    !matches!(moved, Ok(Some(false)))
}

/// Whether the export is undone after a failed `hub.demoted`: the hub's
/// resume committed after it (`resumed`: a later commit has landed, so the
/// failed one is never replayed), and the record, read once more, still
/// says not demoted (TEAR-W8-FU2 m2). A hub that was not paused here has
/// no such commit to prove it: its export is kept for the next start.
fn undo_after_failed_demotion(resumed: bool, moved: &Result<Option<bool>, String>) -> bool {
    resumed && !keep_after_failed_demotion(moved)
}

/// How long running turns are given to finish before a move's copy.
pub const DRAIN: Duration = Duration::from_secs(30);

/// The turns running now.
async fn running(record: &Record) -> Result<usize, String> {
    record
        .read(|store| Ok(store.running_threads()?.len()))
        .await
        .map_err(|err| err.to_string())
}

/// The cutover on the hub that is left, asked by `actor` (a member): the
/// hub paused and its turns drained, its folder copied into `to` (a folder
/// that is new or empty, outside the hub's), and only then the hub demoted
/// and its relay key let go here (the snapshot's `keys.db` carries it).
/// A move must be under way. `drain` is how long running turns are given
/// and, within what is left of it, the attachment fetches in flight after
/// them. `debounce`, the channels' (none where the hub runs no channels),
/// is waited on for those fetches, then flushed just before the freeze: a
/// burst it holds then, or its timer is handing on, is in the copy.
pub async fn export(record: &Record, keys: &crate::keys::Keys, debounce: Option<&crate::debounce::Engine>, data: &Path, to: &Path, actor: &Actor, drain: Duration) -> Result<Value, String> {
    if !matches!(actor, Actor::Member { .. }) {
        return Err("moving the hub is a member's to do".into());
    }
    let to = std::path::absolute(to).map_err(|err| err.to_string())?;
    let data_abs = std::fs::canonicalize(data).unwrap_or_else(|_| data.to_path_buf());
    let parent = to.parent().ok_or("name a folder for the snapshot, not the root")?.to_path_buf();
    let parent_abs = std::fs::canonicalize(&parent).map_err(|err| format!("{}: {err}", parent.display()))?;
    if to.starts_with(data) || parent_abs.starts_with(&data_abs) || data_abs.starts_with(parent_abs.join(to.file_name().unwrap_or_default())) {
        return Err("put the snapshot outside the hub's folder".into());
    }
    // Before anything is paused, frozen or copied: a folder that can never
    // take the snapshot is refused at once (TEAR-W8-FU1 r3).
    check_destination(&to)?;
    let ws = record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(|err| err.to_string())?.ok_or("no workspace")?;
    if let Some(went) = &ws.moved_to {
        return Err(format!("this hub moved to {went} already: it makes no more snapshots"));
    }
    let moving = ws.hub_move.clone().ok_or("no move is under way: start one first (workspace.move_hub)")?;
    let dest = if moving.to.is_empty() { "a new machine".to_owned() } else { moving.to.clone() };

    // One before it left the hub frozen for its next start to look at.
    if record.is_unsettled() {
        return Err(crate::record::UNSETTLED.to_owned());
    }

    // No new turn starts; the running ones are given a while to finish.
    let paused_here = ws.hub_state == HubState::Running;
    if paused_here {
        let id = format!("move-pause:{}", crate::now_ms());
        record.apply(Envelope::new(id, actor.clone(), Command::WorkspacePauseHub(Default::default()))).await.map_err(|err| format!("the hub was not paused: {err}"))?;
    }
    // The hub resumed, if it was paused here: whether that resume was
    // committed (`false` when it was not paused here).
    let resume_hub = || async {
        if !paused_here {
            return false;
        }
        let id = format!("move-resume:{}", crate::now_ms());
        record.apply(Envelope::new(id, actor.clone(), Command::WorkspaceResumeHub(Default::default()))).await.is_ok()
    };
    let resume = || async {
        resume_hub().await;
    };
    let until = tokio::time::Instant::now() + drain;
    let left = loop {
        let left = match running(record).await {
            Ok(left) => left,
            Err(err) => {
                resume().await;
                return Err(err);
            }
        };
        if left == 0 || tokio::time::Instant::now() >= until {
            break left;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    if left > 0 {
        resume().await;
        return Err(format!(
            "{left} {} still running after {} s: let {} finish, or stop {}, then export again",
            if left == 1 { "turn is" } else { "turns are" },
            drain.as_secs(),
            if left == 1 { "it" } else { "them" },
            if left == 1 { "it" } else { "them" },
        ));
    }

    // What the channels' debounce holds goes to the record now, or the
    // freeze would refuse it and the copy leave it behind. A flush, not a
    // close: if the copy fails the hub resumes with its debounce as it was.
    // An attachment still being fetched is waited for first, within what is
    // left of the drain's while, so a photo is not split from its caption.
    if let Some(debounce) = debounce {
        let _ = tokio::time::timeout_at(until, debounce.fetches_done()).await;
        let handed_on = debounce.flush().await;
        if handed_on > 0 {
            eprintln!("pill-hub: {handed_on} message(s) channels brought, held a moment, handed on to the record before the move's copy");
        }
    }

    // From here to the demotion nothing is written, so nothing committed
    // after the copy is lost: the record refuses every command but the
    // demotion (or the resume, if the copy fails), and its tick waits.
    // Named before the freeze: a failure here leaves nothing frozen.
    let export_id = match crate::keys::random_hex(16) {
        Ok(id) => id,
        Err(err) => {
            resume().await;
            return Err(err);
        }
    };
    record.freeze(true).await;
    // `keys.db` is written apart from the record. A change of the Vault
    // password, and whatever may have to put back what it wrote there, holds
    // a lock it takes before it looks at the freeze: one under way is done
    // before the copy, and any later one is refused. From here on nothing at
    // all is written there, whoever would.
    keys.closed_for_copy().await;
    let resume = || async {
        keys.opened_after_copy();
        record.freeze(false).await;
        resume().await;
    };

    // The copy, made whole beside the folder it goes to.
    let staging = parent.join(format!(".{}.partial-{export_id}", to.file_name().and_then(|n| n.to_str()).unwrap_or("snapshot")));
    let made = {
        let (data, staging, to, dest, export_id) = (data.to_path_buf(), staging.clone(), to.clone(), dest.clone(), export_id.clone());
        tokio::task::spawn_blocking(move || stage_snapshot(&data, &staging, &to, &dest, &export_id)).await.map_err(|err| err.to_string()).and_then(|made| made)
    };
    let (files, bytes) = match made {
        Ok(made) => made,
        Err(why) => {
            let _ = std::fs::remove_dir_all(&staging);
            resume().await;
            return Err(format!("the snapshot was not made, and the hub is as it was: {why}"));
        }
    };

    // `to` made ready for a rename alone, while the hub is still the hub:
    // a folder that cannot take the snapshot fails here, not after the
    // demotion (TEAR-W8-FU1 P1-1).
    let made_again = |removed: bool| {
        if removed {
            let _ = std::fs::create_dir(&to);
        }
    };
    let removed = match prepare_destination(&to) {
        Ok(removed) => removed,
        Err(why) => {
            let _ = std::fs::remove_dir_all(&staging);
            resume().await;
            return Err(format!("the snapshot was not made, and the hub is as it was: {why}"));
        }
    };

    // Named before the demotion, so a stop between the demotion and the copy
    // being put in place is finished at the next start, and a stop before
    // the demotion is undone there ([`finish_pending_export`]). Whole on
    // disk, with the staged copy, before the demotion is committed.
    let pending = PendingExport { staging: staging.clone(), to: to.clone(), export_id: export_id.clone() };
    if let Err(why) = write_pending(data, &pending) {
        let _ = std::fs::remove_dir_all(&staging);
        made_again(removed);
        resume().await;
        return Err(format!("the snapshot was not made, and the hub is as it was: {why}"));
    }

    // Only now is this hub the hub no longer. Nothing usable is at `to`
    // yet: a stop before this commits leaves one hub, this one.
    let demoted = HubDemoted { to: dest.clone(), export_id: export_id.clone() };
    match record.hub(format!("demoted:{export_id}"), Command::HubDemoted(demoted)).await {
        Ok(_) => {}
        // The writer stopped: the demotion may be on disk or not. What the
        // record says decides (its readers still answer): not demoted, the
        // export is undone as for any refusal; demoted, or not known, the
        // marker and the staged copy are kept for the next start to finish
        // or undo (TEAR-W8-FU1 m4, r4).
        //
        // Undone only once a commit after the failure has landed (the hub's
        // resume, when it was paused here) and the record still says not
        // demoted: a failed commit (`SQLITE_IOERR_FSYNC`) can leave its
        // frame in the log, and only a later commit proves recovery will
        // not replay the demotion (TEAR-W8-FU2 m2).
        //
        // The record stays frozen and `keys.db` closed all the while (the
        // resume is taken frozen): they are let go only once it is known this
        // is the hub still. Demoted, the record is told so. Not known, both
        // stay as they are until the hub is started again, so nothing single
        // use is spent here for a copy that may be the hub.
        Err(pill_proto::Rejected::Failed { error }) => {
            let read_moved = || async { record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map(|ws| ws.map(|ws| ws.moved_to.is_some())).map_err(|err| err.to_string()) };
            let unknown = || {
                format!(
                    "it is not known whether the hub was demoted ({error}): start it again, and its start puts the snapshot at {} if it was, or lets the staged copy go if it was not",
                    to.display()
                )
            };
            let mut moved = read_moved().await;
            let mut undone = !keep_after_failed_demotion(&moved);
            if !matches!(moved, Ok(Some(true))) {
                let resumed = resume_hub().await;
                moved = read_moved().await;
                undone = undone && undo_after_failed_demotion(resumed, &moved);
            }
            if matches!(moved, Ok(Some(true))) {
                record.found_demoted();
                record.freeze(false).await;
                return Err(format!("the hub is demoted, though that was not answered ({error}): start it again, and its start puts the snapshot at {}", to.display()));
            }
            if !undone {
                record.left_unsettled();
                return Err(unknown());
            }
            keys.opened_after_copy();
            record.freeze(false).await;
            let _ = remove_pending(data);
            let _ = std::fs::remove_dir_all(&staging);
            made_again(removed);
            return Err(format!("the hub was not demoted ({error}), so its staged snapshot was removed and nothing was put at {}", to.display()));
        }
        Err(err) => {
            let _ = remove_pending(data);
            let _ = std::fs::remove_dir_all(&staging);
            made_again(removed);
            resume().await;
            return Err(format!("the hub was not demoted, so its staged snapshot was removed and nothing was put at {}: {err}", to.display()));
        }
    }
    paused_for_test("PILL_HUB_TEST_PAUSE_BEFORE_PLACE").await;

    // Demoted: the copy goes where it was asked. A failure here leaves this
    // hub demoted and the copy staged, named by the marker: the next start
    // puts it in place.
    let placing = {
        let (staging, to) = (staging.clone(), to.clone());
        tokio::task::spawn_blocking(move || place_snapshot(&staging, &to)).await.map_err(|err| err.to_string()).and_then(|placed| placed)
    };
    let placed_err = match placing {
        // Placed, its folder not on disk: the marker stays for the next
        // start, which finds the snapshot in place and lets it go.
        Ok(placed) if placed.keeps_marker() => None,
        Ok(_) => {
            if let Err(why) = remove_pending(data) {
                eprintln!("pill-hub: the move's snapshot is at {}, but its marker was not removed: {why}", to.display());
            }
            None
        }
        Err(why) => Some(why),
    };
    // The hub's relay key went with the snapshot's keys.db: the machine
    // left behind lets its copy go, so it cannot answer screens as the hub
    // that moved.
    match keys.clear_relay_identity() {
        Ok(_) => {}
        Err(err) => eprintln!("pill-hub: the relay key left on this machine was not removed: {err}"),
    }
    crate::relay::remove_legacy(data);
    // Demoted: the copy here takes no more commands anyway, and nothing is
    // written to its `keys.db` again.
    record.freeze(false).await;
    if let Some(why) = placed_err {
        return Err(format!(
            "this hub is demoted, but its snapshot could not be put at {}: {why}. It is staged at {}: move that folder to {} by hand, or start this hub again, which puts it there",
            to.display(),
            staging.display(),
            to.display()
        ));
    }
    Ok(json!({ "files": files, "bytes": bytes, "export_id": export_id, "to": to, "demoted": true }))
}

/// A path in a snapshot's manifest as this system's file names are told
/// apart. On Windows in lower case, as it holds `NODE.KEY` for `node.key`,
/// and refused where a part is not the name it reads as there (`node.key.`,
/// `node.key::$DATA`, a device's): what a snapshot never carries is not
/// taken under another spelling.
#[cfg(windows)]
fn as_named_here(rel: &Path) -> Result<PathBuf, String> {
    let parts = pill_platform::sealed_root::windows_relative(rel).map_err(|err| format!("{} cannot be taken here: {err}", rel.display()))?;
    Ok(parts.into_iter().map(str::to_lowercase).collect())
}

#[cfg(not(windows))]
fn as_named_here(rel: &Path) -> Result<PathBuf, String> {
    Ok(rel.to_path_buf())
}

/// Every file a snapshot's manifest names, with the sum it gives. Refused
/// when one is missing, changed, or outside the snapshot.
pub fn verify(from: &Path) -> Result<Vec<PathBuf>, String> {
    let text = std::fs::read(from.join(MANIFEST)).map_err(|err| format!("{}: no manifest: {err}", from.display()))?;
    let manifest: Value = serde_json::from_slice(&text).map_err(|err| format!("the manifest is not JSON: {err}"))?;
    if manifest["pill_snapshot"].as_u64() != Some(1) {
        return Err("this is not a snapshot of a pill hub".into());
    }
    let (mut files, mut record) = (Vec::new(), false);
    for file in manifest["files"].as_array().ok_or("the manifest names no files")? {
        let rel = file["path"].as_str().ok_or("a file with no path")?;
        let rel = Path::new(rel);
        let Some(named) = named_in_snapshot(rel)? else { continue };
        let want = file["sha256"].as_str().ok_or("a file with no sum")?;
        let got = sum_of(&from.join(rel))?;
        if got != want {
            return Err(format!("{} changed since it was copied: its checksum does not match", rel.display()));
        }
        // As this system opens it: `RECORD.DB` is the record on Windows.
        record |= named == Path::new("record.db");
        files.push(rel.to_path_buf());
    }
    if !record {
        return Err("the snapshot holds no record".into());
    }
    Ok(files)
}

/// How the new machine runs once the hub is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The hub alone.
    Standalone,
    /// The hub and a new node it starts there.
    WithNode,
    /// The hub, on a machine that is a node already: that node keeps its
    /// own identity and folder, and the hub starts no other.
    ExistingNode,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Standalone => "standalone",
            Mode::WithNode => "with_node",
            Mode::ExistingNode => "existing_node",
        }
    }
}

/// The new machine takes a snapshot: checked, copied into `data` (which
/// holds no record), and the move's token left for the hub's start. What
/// is copied is this user's alone to read.
pub fn import(from: &Path, data: &Path, token: &str, mode: Mode) -> Result<Value, String> {
    if !token.starts_with("hm_") {
        return Err("that is not a move's token (it starts hm_)".into());
    }
    if data.join("record.db").exists() {
        return Err(format!("{}: a hub's record is here already", data.display()));
    }
    let files = verify(from)?;
    private_dir(data)?;
    for rel in &files {
        let target = data.join(rel);
        if let Some(parent) = target.parent() {
            private_dir(parent)?;
        }
        std::fs::copy(from.join(rel), &target).map_err(|err| format!("{}: {err}", rel.display()))?;
        set_mode(&target, 0o600)?;
    }
    let left = json!({ "token": token, "mode": mode.as_str() });
    write_private(&data.join(MOVE_FILE), &serde_json::to_vec(&left).map_err(|err| err.to_string())?)?;
    let (standalone, existing) = (data.join(STANDALONE_FILE), data.join(EXISTING_NODE_FILE));
    match mode {
        Mode::Standalone => {
            write_private(&standalone, b"")?;
            let _ = std::fs::remove_file(&existing);
        }
        Mode::WithNode => {
            let _ = std::fs::remove_file(&standalone);
            let _ = std::fs::remove_file(&existing);
        }
        Mode::ExistingNode => {
            let _ = std::fs::remove_file(&standalone);
            write_private(&existing, b"")?;
        }
    }
    Ok(json!({ "files": files.len(), "mode": mode.as_str() }))
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    write_private_with(path, bytes, |f| f.sync_all())
}

/// [`write_private`], its full sync given (a test makes it one the file
/// system does not offer): it falls back to a plain `fsync` as
/// [`sync_file`] does (TEAR-W8-FU2 P2-1), so the manifest and the marker
/// are written on a disk that takes no `F_FULLFSYNC`.
fn write_private_with(path: &Path, bytes: &[u8], full: impl FnOnce(&std::fs::File) -> std::io::Result<()>) -> Result<(), String> {
    use std::io::Write as _;
    #[cfg(unix)]
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(path).map_err(|err| format!("{}: {err}", path.display()))?;
    file.write_all(bytes).map_err(|err| err.to_string())?;
    sync_with(&file, full, plain_fsync).map_err(|err| format!("{} was not written to disk: {err}", path.display()))
}

/// The move's token `move-in` left, if any.
pub fn left_token(data: &Path) -> Option<String> {
    let text = std::fs::read(data.join(MOVE_FILE)).ok()?;
    let left: Value = serde_json::from_slice(&text).ok()?;
    left["token"].as_str().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Neither the relay key's old plain file nor the key keys.db is sealed
    /// under ever goes into a snapshot.
    #[test]
    fn a_snapshot_never_carries_the_relay_keys_old_file() {
        assert!(skipped(crate::relay::LEGACY_IDENTITY_FILE));
        assert!(skipped(crate::keys::kek::MASTER_FILE));
        assert!(!skipped("keys.db"));
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-mobility-{name}-{}-{}", std::process::id(), crate::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// An export runs with the hub up: telling its databases from its
    /// other files never lets go of the hub's SQLite locks (POSIX `fcntl`,
    /// dropped by closing any descriptor of the file). Looked at from
    /// another process (`F_GETLK`, and a read-write SQLite connection
    /// opened, read and closed) after the snapshot is staged as
    /// [`export`] stages it, and again after more is written: the lock
    /// held, the log never checkpointed away nor deleted by the other
    /// process, and the copy a database with every row.
    #[test]
    fn an_export_never_drops_the_hubs_sqlite_locks() {
        use crate::fleet::tests::probe_from_another_process;
        let dir = scratch("export-locks");
        let (data, to) = (dir.join("data"), dir.join("to"));
        std::fs::create_dir_all(&data).unwrap();
        let db = data.join("record.db");
        let writer = rusqlite::Connection::open(&db).unwrap();
        writer.execute_batch("PRAGMA journal_mode = WAL; CREATE TABLE t (id INTEGER PRIMARY KEY, body BLOB);").unwrap();
        let insert = |from: i64, upto: i64| {
            writer.execute_batch("BEGIN").unwrap();
            for id in from..upto {
                writer.execute("INSERT INTO t (id, body) VALUES (?1, randomblob(4000))", [id]).unwrap();
            }
            writer.execute_batch("COMMIT").unwrap();
        };
        insert(0, 100);
        std::fs::write(data.join("notes.txt"), b"not a database").unwrap();
        assert_eq!(probe_from_another_process(&db, true).0, "rdlck", "the hub's SHARED lock, before");

        let (files, _) = stage_snapshot(&data, &dir.join(".staging"), &to, "a new machine", "e-locks").unwrap();
        assert_eq!(files, 2);
        assert_eq!(probe_from_another_process(&db, false), ("rdlck".to_owned(), Some(100)), "the hub's lock holds through the export");
        let copy = rusqlite::Connection::open_with_flags(dir.join(".staging/record.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let rows: i64 = copy.query_row("SELECT count(*) FROM t", [], |row| row.get(0)).unwrap();
        assert_eq!(rows, 100, "the copy is the database");
        drop(copy);
        assert_eq!(std::fs::read(dir.join(".staging/notes.txt")).unwrap(), b"not a database");
        assert!(crate::fleet::live_read_file_kept(&db), "the database's descriptor is kept");
        assert!(!crate::fleet::live_read_file_kept(&data.join("notes.txt")), "no other file's is");

        // Written more: the log stays, never taken by the other process's
        // connection closing.
        insert(100, 130);
        let log = PathBuf::from(format!("{}-wal", db.display()));
        assert!(std::fs::metadata(&log).is_ok_and(|m| m.len() > 0), "the log holds what was written");
        assert_eq!(probe_from_another_process(&db, false), ("rdlck".to_owned(), Some(130)), "after more is written");
        assert!(std::fs::metadata(&log).is_ok_and(|m| m.len() > 0), "the other process never checkpointed the log away nor deleted it");

        // The probe tells a lock dropped: one descriptor of the database
        // opened and closed outside SQLite (as the export once did) lets go
        // of the hub's lock.
        drop(std::fs::File::open(&db).unwrap());
        assert_eq!(probe_from_another_process(&db, true).0, "unlck", "closing any descriptor drops the process's locks");
        drop(writer);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A record with a damaged table of Memory's index left in it for good,
    /// which SQLite can neither drop nor copy, still moves: its export is
    /// staged and taken as any other, the hub's locks kept. With its history
    /// damaged besides, the export says so and what to do.
    #[test]
    fn a_record_with_damage_left_in_its_index_still_moves() {
        use crate::fleet::tests::probe_from_another_process;
        let dir = scratch("export-damaged");
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let db = data.join("record.db");
        crate::record::init(&db, "A workspace", "Its owner", &crate::ManualClock::at(1_900_000_000_000)).unwrap();
        let damage = |name: &str| {
            let conn = rusqlite::Connection::open(&db).unwrap();
            conn.execute_batch("UPDATE curated_state SET dirty = 1").unwrap();
            let number = |sql: &str| conn.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap() as usize;
            let (page, size) = (number(&format!("SELECT rootpage FROM sqlite_master WHERE name = '{name}'")), number("PRAGMA page_size"));
            conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).unwrap();
            drop(conn);
            let mut bytes = std::fs::read(&db).unwrap();
            bytes[(page - 1) * size..page * size].fill(0);
            std::fs::write(&db, bytes).unwrap();
        };
        damage("curated_fts_content");
        let store = pill_record::SqliteStore::open(&db).unwrap();
        assert!(store.curated_health().set_aside_tables > Some(0), "the premise");
        let looked = rusqlite::Connection::open(&db).unwrap();
        let said = looked.execute("VACUUM INTO ?1", [dir.join("vacuumed.db").to_string_lossy().as_ref()]).unwrap_err();
        assert_eq!(said.sqlite_error_code(), Some(rusqlite::ErrorCode::DatabaseCorrupt), "the premise");
        let events = |conn: &rusqlite::Connection| -> i64 { conn.query_row("SELECT count(*) FROM events", [], |row| row.get(0)).unwrap() };
        let had = events(&looked);

        let (to, taken) = (dir.join("to"), dir.join("taken"));
        make_snapshot(&data, &dir.join(".staging"), &to, "a new machine", "e-damaged").unwrap();
        assert_eq!(probe_from_another_process(&db, true).0, "rdlck", "the hub's lock holds through the export");
        verify(&to).unwrap();
        import(&to, &taken, "hm_x", Mode::Standalone).unwrap();
        let there = pill_record::SqliteStore::open(taken.join("record.db")).unwrap();
        assert_eq!(there.curated_health(), store.curated_health(), "in use there too");
        drop(there);
        assert_eq!(events(&rusqlite::Connection::open(taken.join("record.db")).unwrap()), had);
        drop((looked, store));

        damage("events");
        let why = stage_snapshot(&data, &dir.join(".staging-2"), &dir.join("to-2"), "a new machine", "e-damaged-2").unwrap_err();
        assert!(why.contains("record.db was not copied") && why.contains("events") && why.contains("put back a copy"), "{why}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What an export takes for a database: a file with SQLite's header
    /// alone, whose descriptor alone is kept; a file shorter than a header
    /// is not one; a file that cannot be read is said, never copied as it is.
    #[test]
    fn is_sqlite_keeps_databases_alone_and_says_what_it_cannot_read() {
        let dir = scratch("is-sqlite");
        let db = dir.join("record.db");
        rusqlite::Connection::open(&db).unwrap().execute_batch("CREATE TABLE t (id INTEGER PRIMARY KEY)").unwrap();
        let (short, other) = (dir.join("short.db"), dir.join("other.db"));
        std::fs::write(&short, b"SQLite").unwrap();
        std::fs::write(&other, b"not a database, but long enough").unwrap();
        assert_eq!(is_sqlite(&db), Ok(true));
        assert_eq!(is_sqlite(&db), Ok(true), "again, on the kept descriptor");
        assert_eq!(is_sqlite(&short), Ok(false), "shorter than a header");
        assert_eq!(is_sqlite(&other), Ok(false));
        assert!(crate::fleet::live_read_file_kept(&db));
        assert!(!crate::fleet::live_read_file_kept(&short) && !crate::fleet::live_read_file_kept(&other), "closed again");
        assert!(is_sqlite(&dir.join("gone.db")).unwrap_err().contains("gone.db"), "a file gone is said");
        // A folder is refused by its `stat`, before any open
        // (`InvalidInput`): said, never "not a database".
        std::fs::create_dir(dir.join("folder.db")).unwrap();
        assert!(is_sqlite(&dir.join("folder.db")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_snapshot_changed_after_it_was_made_is_refused() {
        let dir = scratch("changed");
        let (from, to) = (dir.join("from"), dir.join("to"));
        std::fs::create_dir_all(from.join("pages")).unwrap();
        std::fs::write(from.join("record.db"), b"not really sqlite").unwrap();
        std::fs::write(from.join("pages/a.md"), b"hello").unwrap();
        std::fs::write(from.join("nodes.addr"), b"127.0.0.1:1").unwrap();
        let (files, _) = make_snapshot(&from, &dir.join(".staging"), &to, "a new machine", "e1").unwrap();
        assert_eq!(files, 2, "the address file is not carried");
        assert!(!dir.join(".staging").exists(), "the staging folder became the snapshot");
        assert_eq!(verify(&to).unwrap().len(), 2);
        std::fs::write(to.join("pages/a.md"), b"changed").unwrap();
        assert!(verify(&to).unwrap_err().contains("checksum"));
        let data = dir.join("data");
        assert!(import(&to, &data, "pj_x", Mode::Standalone).unwrap_err().contains("hm_"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn sqlite_at(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let conn = rusqlite::Connection::open(path).unwrap();
        conn.execute_batch("CREATE TABLE t (a TEXT); INSERT INTO t VALUES ('kept as sent');").unwrap();
    }

    /// A database or a file that only starts like one, kept as content (a
    /// skill's file, an upload), travels byte for byte: never rewritten by
    /// `VACUUM INTO`, never stopping the snapshot.
    #[test]
    fn content_that_looks_like_a_database_travels_byte_for_byte() {
        let dir = scratch("bytes");
        let (from, to) = (dir.join("from"), dir.join("to"));
        let blob = format!("skill_blobs/{}", "a".repeat(64));
        sqlite_at(&from.join(&blob));
        sqlite_at(&from.join("uploads/ab/abcd/sample.sqlite"));
        // A held file the owner chose to see: a stranger's bytes.
        sqlite_at(&from.join("quarantine/cd/cdef/theirs.sqlite"));
        let fake = format!("skill_blobs/{}", "b".repeat(64));
        for at in [fake.as_str(), "uploads/ab/abcd/fake.bin", "quarantine/cd/cdef/fake.bin"] {
            std::fs::create_dir_all(from.join(at).parent().unwrap()).unwrap();
            std::fs::write(from.join(at), b"SQLite format 3\0not-a-db").unwrap();
        }
        std::fs::write(from.join("quarantine/cd/cdef/junk.bin"), [0u8, 159, 146, 150, 255]).unwrap();
        // A hub database at the root, in WAL mode, is still copied by
        // `VACUUM INTO`.
        let root = rusqlite::Connection::open(from.join("record.db")).unwrap();
        root.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE r (a TEXT); INSERT INTO r VALUES ('in the wal');").unwrap();
        let (files, _) = make_snapshot(&from, &dir.join(".snap-staging"), &to, "a new machine", "e1").unwrap();
        drop(root);
        assert_eq!(files, 8);
        let content = [blob.as_str(), "uploads/ab/abcd/sample.sqlite", fake.as_str(), "uploads/ab/abcd/fake.bin", "quarantine/cd/cdef/theirs.sqlite", "quarantine/cd/cdef/fake.bin", "quarantine/cd/cdef/junk.bin"];
        for at in content {
            let (sent, kept) = (std::fs::read(from.join(at)).unwrap(), std::fs::read(to.join(at)).unwrap());
            assert_eq!(sent, kept, "{at} byte for byte");
            assert_eq!(sum_of(&from.join(at)).unwrap(), sum_of(&to.join(at)).unwrap(), "{at}");
        }
        let copied = rusqlite::Connection::open(to.join("record.db")).unwrap();
        let said: String = copied.query_row("SELECT a FROM r", [], |row| row.get(0)).unwrap();
        assert_eq!(said, "in the wal");
        assert_eq!(verify(&to).unwrap().len(), 8);
        assert!(byte_for_byte(Path::new("uploads/ab")) && byte_for_byte(Path::new("skill_blobs")) && byte_for_byte(Path::new("quarantine/cd")));
        assert!(!byte_for_byte(Path::new("")) && !byte_for_byte(Path::new("dictation")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A sender's file is carried whatever its name, even one a hub's own
    /// file has (`homes`, `Cargo.lock`, `manifest.json`), and what is
    /// carried is always taken on the new machine: only the hub's own
    /// half-written files in its content folders stay behind.
    #[test]
    fn content_named_like_the_hubs_own_files_is_carried_and_taken() {
        let dir = scratch("names");
        let (from, to, data) = (dir.join("from"), dir.join("to"), dir.join("data"));
        let names = ["homes", "Cargo.lock", "manifest.json", "x.db-wal", "y.pid"];
        for folder in ["uploads/ab/abcd", "quarantine/cd/cdef"] {
            std::fs::create_dir_all(from.join(folder)).unwrap();
            for name in names {
                std::fs::write(from.join(folder).join(name), format!("{folder}/{name}")).unwrap();
            }
        }
        // A folder a sender named `homes` too.
        std::fs::create_dir_all(from.join("uploads/ab/homes")).unwrap();
        std::fs::write(from.join("uploads/ab/homes/note.txt"), b"a note").unwrap();
        // The hub's own half-written blob, and a blob kept whole.
        let sha = "c".repeat(64);
        std::fs::create_dir_all(from.join("skill_blobs")).unwrap();
        std::fs::write(from.join(format!("skill_blobs/.{sha}.1.partial")), b"half").unwrap();
        std::fs::write(from.join(format!("skill_blobs/{sha}")), b"whole").unwrap();
        std::fs::write(from.join("record.db"), b"a record").unwrap();
        // The hub's own files at the root still stay.
        std::fs::write(from.join("hub.pid"), b"1").unwrap();
        std::fs::create_dir_all(from.join("homes/claude")).unwrap();
        std::fs::write(from.join("homes/claude/settings.json"), b"{}").unwrap();

        let (files, _) = make_snapshot(&from, &dir.join(".snap-staging"), &to, "a new machine", "e1").unwrap();
        assert_eq!(files, 2 * names.len() + 3, "every sender's file, the blob, the note and the record");
        assert!(!to.join(format!("skill_blobs/.{sha}.1.partial")).exists(), "a half-written blob stays");
        assert!(!to.join("hub.pid").exists() && !to.join("homes").exists());
        let taken = verify(&to).unwrap();
        assert_eq!(taken.len(), files);
        import(&to, &data, "hm_test", Mode::Standalone).unwrap();
        for folder in ["uploads/ab/abcd", "quarantine/cd/cdef"] {
            for name in names {
                assert_eq!(std::fs::read_to_string(data.join(folder).join(name)).unwrap(), format!("{folder}/{name}"), "{folder}/{name}");
            }
        }
        assert_eq!(std::fs::read(data.join("uploads/ab/homes/note.txt")).unwrap(), b"a note");
        assert_eq!(std::fs::read(data.join(format!("skill_blobs/{sha}"))).unwrap(), b"whole");

        // What it never carries, it refuses: the hub's half-written files,
        // never a sender's file of the same shape outside them.
        assert!(never_carried(Path::new(&format!("skill_blobs/.{sha}.1.partial"))));
        assert!(never_carried(Path::new("wiki_assets/.abc.1-1.partial")));
        assert!(!never_carried(Path::new("uploads/ab/abcd/homes")));
        assert!(!never_carried(Path::new("uploads/ab/abcd/Cargo.lock")));
        assert!(!never_carried(Path::new("quarantine/cd/cdef/manifest.json")));
        assert!(!never_carried(Path::new("uploads/ab/abcd/.notes.partial")), "a sender's file, not the hub's");
        assert!(never_carried(Path::new("homes/claude/settings.json")) && never_carried(Path::new("hub.pid")) && never_carried(Path::new("dictation/model.bin.partial")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Uploads still being put together (`uploads/.staging/*.part`) or
    /// stored (`.incoming/*.part`) never travel; the files kept do.
    #[test]
    fn a_snapshot_carries_no_upload_still_being_put_together() {
        let dir = scratch("pieces");
        let (from, to) = (dir.join("from"), dir.join("to"));
        for (folder, file) in [("uploads/.staging", "up-1.part"), ("uploads/.staging", "notes"), ("uploads/.incoming", "att-1.part"), ("uploads/ab/abcd", "kept.pdf"), ("uploads/aa/aabb", "clip.mp4.part")] {
            std::fs::create_dir_all(from.join(folder)).unwrap();
            std::fs::write(from.join(folder).join(file), b"x").unwrap();
        }
        let (files, _) = make_snapshot(&from, &dir.join(".snap-staging"), &to, "a new machine", "e1").unwrap();
        assert_eq!(files, 2, "the kept files alone");
        assert!(to.join("uploads/ab/abcd/kept.pdf").exists());
        assert!(to.join("uploads/aa/aabb/clip.mp4.part").exists(), "a kept upload named `.part` travels");
        assert!(!to.join("uploads/.staging").exists());
        assert!(!to.join("uploads/.incoming").exists());
        // Nothing of an upload is a path a snapshot may not carry: one made
        // before, carrying them, is still taken.
        assert!(!never_carried(Path::new("uploads/aa/aabb/clip.mp4.part")));
        assert!(!never_carried(Path::new("uploads/.incoming/leftover.part")));
        assert!(!never_carried(Path::new("uploads/.staging/up-1.part")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An upload or a held file still being copied into place, or what a
    /// crash left of one (`.copy-*.part` beside it), never travels; a
    /// sender's file of a like name does, and so does a file so named
    /// in the hub's other content folders.
    #[test]
    fn a_snapshot_carries_no_upload_still_being_copied_into_place() {
        let dir = scratch("copying");
        let (from, to, data) = (dir.join("from"), dir.join("to"), dir.join("data"));
        let part = ".copy-4242-7-1798700000000000000.part";
        let kept = ["uploads/ab/abcd/kept.pdf", "uploads/ab/abcd/copy-1-2-3.part", "uploads/ab/abcd/.copy-notes.txt", "quarantine/cd/cdef/held.bin", "pages/.copy-1-2-3.part"];
        let left = [format!("uploads/ab/abcd/{part}"), format!("uploads/ef/efab/{part}"), format!("quarantine/cd/cdef/{part}")];
        for at in kept.iter().copied().chain(left.iter().map(String::as_str)) {
            std::fs::create_dir_all(from.join(at).parent().unwrap()).unwrap();
            std::fs::write(from.join(at), at).unwrap();
        }
        std::fs::write(from.join("record.db"), b"a record").unwrap();
        let (files, _) = make_snapshot(&from, &dir.join(".snap-staging"), &to, "a new machine", "e1").unwrap();
        assert_eq!(files, kept.len() + 1, "the kept files and the record alone");
        for at in kept {
            assert_eq!(std::fs::read_to_string(to.join(at)).unwrap(), at);
        }
        for at in &left {
            assert!(!to.join(at).exists(), "{at} stays");
            assert!(left_out(Path::new(at), false, false) && left_out(Path::new(at), false, true), "{at}");
        }
        assert_eq!(verify(&to).unwrap().len(), files);

        // One made before, carrying them, is still taken.
        let older = dir.join("older");
        std::fs::create_dir_all(older.join("uploads/ab/abcd")).unwrap();
        std::fs::write(older.join("record.db"), b"a record").unwrap();
        std::fs::write(older.join(&left[0]), b"half").unwrap();
        let listed: Vec<_> = ["record.db", left[0].as_str()].into_iter().map(|at| (at.to_owned(), sum_of(&older.join(at)).unwrap(), std::fs::metadata(older.join(at)).unwrap().len())).collect();
        std::fs::write(older.join(MANIFEST), manifest_of(&listed, "a new machine", "e0").unwrap().to_string()).unwrap();
        import(&older, &data, "hm_test", Mode::Standalone).unwrap();
        assert_eq!(std::fs::read(data.join(&left[0])).unwrap(), b"half");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What the hub says of an upload or a held file, while it is written
    /// (`.<name>.<hex>` in its index and lists), never travels; the entries
    /// themselves do, and so does a file so named anywhere else.
    #[test]
    fn a_snapshot_carries_no_upload_index_entry_still_being_written() {
        let dir = scratch("listing");
        let (from, to, data) = (dir.join("from"), dir.join("to"), dir.join("data"));
        let hex = "0123456789abcdef";
        let kept = [
            "uploads/.index/att_1.json".to_owned(),
            "uploads/.index/att_1.made_in".to_owned(),
            "uploads/.index/.made-in-backfilled.v1".to_owned(),
            "uploads/.refs/.backfilled-v1".to_owned(),
            "uploads/.refs/abcd/att_1".to_owned(),
            "quarantine/.index/att_2.json".to_owned(),
            format!("uploads/ab/abcd/.notes.{hex}"),
            format!("pages/.index/.x.{hex}"),
        ];
        let left = [
            format!("uploads/.index/.att_1.{hex}"),
            format!("uploads/.index/.att_1.owner.{hex}"),
            format!("uploads/.refs/.backfilled-v1.{hex}"),
            format!("uploads/.refs/abcd/.att_1.{hex}"),
            format!("uploads/.drefs/abcd/.att_1.{hex}"),
            format!("uploads/.ask-dropped/.att_1.{hex}"),
            format!("quarantine/.index/.att_2.{hex}"),
        ];
        for at in kept.iter().chain(&left) {
            std::fs::create_dir_all(from.join(at).parent().unwrap()).unwrap();
            std::fs::write(from.join(at), at).unwrap();
        }
        std::fs::write(from.join("record.db"), b"a record").unwrap();
        let (files, _) = make_snapshot(&from, &dir.join(".snap-staging"), &to, "a new machine", "e1").unwrap();
        for at in &kept {
            assert_eq!(&std::fs::read_to_string(to.join(at)).unwrap(), at);
        }
        for at in &left {
            assert!(!to.join(at).exists(), "{at} stays");
            assert!(left_out(Path::new(at), false, false) && left_out(Path::new(at), false, true), "{at}");
            assert!(!never_carried(Path::new(at)), "{at} is still taken from a snapshot made before");
        }
        assert_eq!(files, kept.len() + 1, "the entries and the record alone");
        assert_eq!(verify(&to).unwrap().len(), files);

        // One made before, carrying one, is still taken.
        let older = dir.join("older");
        std::fs::create_dir_all(older.join("uploads/.index")).unwrap();
        std::fs::write(older.join("record.db"), b"a record").unwrap();
        std::fs::write(older.join(&left[0]), b"half").unwrap();
        let listed: Vec<_> = ["record.db", left[0].as_str()].into_iter().map(|at| (at.to_owned(), sum_of(&older.join(at)).unwrap(), std::fs::metadata(older.join(at)).unwrap().len())).collect();
        std::fs::write(older.join(MANIFEST), manifest_of(&listed, "a new machine", "e0").unwrap().to_string()).unwrap();
        import(&older, &data, "hm_test", Mode::Standalone).unwrap();
        assert_eq!(std::fs::read(data.join(&left[0])).unwrap(), b"half");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An entry gone between its listing and the look at what it is stops
    /// the snapshot only when it should have been carried.
    #[test]
    fn an_entry_left_out_may_be_gone_before_it_is_looked_at() {
        let dir = scratch("gone");
        let gone = || std::fs::symlink_metadata(dir.join("gone")).map(|meta| meta.file_type());
        assert_eq!(gone().unwrap_err().kind(), std::io::ErrorKind::NotFound);
        for at in ["uploads/ab/abcd/.copy-1-2-3.part", "uploads/.index/.att_1.0123456789abcdef", "pages/.x.partial", "record.db-wal", "uploads/.incoming", "homes"] {
            assert!(kind_of(Path::new(at), gone()).unwrap().is_none(), "{at}");
        }
        for at in ["record.db", "uploads/ab/abcd/kept.pdf", "uploads/.index/att_1.json"] {
            let why = kind_of(Path::new(at), gone()).unwrap_err();
            assert!(why.contains(at), "{why}");
        }
        // Any other error is said, whatever the name.
        let refused = Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        assert!(kind_of(Path::new("pages/.x.partial"), refused).is_err());
        // One still there is what it is.
        std::fs::write(dir.join("there"), b"x").unwrap();
        let there = std::fs::symlink_metadata(dir.join("there")).map(|meta| meta.file_type());
        assert!(kind_of(Path::new("there"), there).unwrap().unwrap().is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The dictation and read-aloud runners the hub installed stay on its
    /// machine: the models travel, and the hub there installs its own
    /// platform's runner.
    #[test]
    fn a_snapshot_carries_dictation_models_but_not_the_runners() {
        let dir = std::env::temp_dir().join(format!("pill-snap-runners-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (from, to) = (dir.join("hub"), dir.join("snap"));
        for (path, body) in [("dictation/models/m/model.json", "{}"), ("dictation/runners/parakeet_onnx/bin/sherpa-onnx-offline", "#!"), ("dictation/runners/parakeet_onnx/runner.json", "{}"), ("dictation/streams/ab12/speech.wav", "RIFF"), ("tts/models/m/model.json", "{}"), ("tts/models/m/a.onnx.2.partial", "half"), ("tts/runners/phonon_ptts/ptts", "#!")] {
            std::fs::create_dir_all(from.join(path).parent().unwrap()).unwrap();
            std::fs::write(from.join(path), body).unwrap();
        }
        let (files, _) = make_snapshot(&from, &dir.join(".snap-staging"), &to, "a new machine", "e2").unwrap();
        assert_eq!(files, 2);
        assert!(to.join("dictation/models/m/model.json").exists() && to.join("tts/models/m/model.json").exists());
        assert!(!to.join("tts/runners").exists());
        assert!(!to.join("dictation/runners").exists());
        assert!(!to.join("dictation/streams").exists(), "speech still being taken is never carried");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A snapshot made before uploads were left out of it, carrying one
    /// still being stored, is verified and taken all the same.
    #[test]
    fn an_older_snapshot_with_an_upload_being_stored_is_taken() {
        let dir = scratch("older");
        let (from, to) = (dir.join("from"), dir.join("to"));
        std::fs::create_dir_all(from.join("uploads/ab/abcd")).unwrap();
        std::fs::write(from.join("uploads/ab/abcd/kept.pdf"), b"x").unwrap();
        std::fs::write(from.join("record.db"), b"a record").unwrap();
        make_snapshot(&from, &dir.join(".snap-staging"), &to, "a new machine", "e1").unwrap();
        verify(&to).unwrap();
        // As one made before would have it: a leftover being stored, and
        // in the manifest beside the rest.
        std::fs::create_dir_all(to.join("uploads/.incoming")).unwrap();
        std::fs::write(to.join("uploads/.incoming/leftover.part"), b"left").unwrap();
        let manifest_path = to.join(MANIFEST);
        let mut manifest: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
        let files = manifest["files"].as_array_mut().expect("the manifest lists its files");
        let mut entry = files[0].clone();
        entry["path"] = serde_json::json!("uploads/.incoming/leftover.part");
        entry["sha256"] = serde_json::json!(sum_of(&to.join("uploads/.incoming/leftover.part")).unwrap());
        entry["bytes"] = serde_json::json!(4);
        files.push(entry);
        std::fs::write(&manifest_path, manifest.to_string()).unwrap();
        let checked = verify(&to).unwrap();
        assert!(checked.iter().any(|p| p.ends_with("leftover.part")), "{checked:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_snapshot_carries_none_of_the_hubs_own_updates() {
        let dir = scratch("updates");
        let (from, to) = (dir.join("from"), dir.join("to"));
        for (folder, file) in [("releases/v0.2.0", "pill-v0.2.0-linux-x86_64.tar.gz"), ("backups/0.1.0", "pill-hub"), ("upgrade", "last.json")] {
            std::fs::create_dir_all(from.join(folder)).unwrap();
            std::fs::write(from.join(folder).join(file), b"x").unwrap();
        }
        std::fs::write(from.join("fleet.json"), b"{}").unwrap();
        let (files, _) = make_snapshot(&from, &dir.join(".staging"), &to, "a new machine", "e1").unwrap();
        assert_eq!(files, 1, "the rollout's book goes; the release files, backups and swaps stay");
        for folder in ["releases", "backups", "upgrade"] {
            assert!(!to.join(folder).exists(), "{folder}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What the hub keeps to seed cloud sandboxes (a clone being made, its
    /// key's file, the cache of packed clones) never goes into a snapshot;
    /// the hub's own state beside it still does.
    #[test]
    fn a_snapshot_carries_no_sandbox_seeding_or_seed_cache() {
        let dir = scratch("seeding");
        let (from, to) = (dir.join("from"), dir.join("to"));
        for (path, body) in [
            ("seeding/pill-seed-abc/key", "ghp_secret"),
            ("seeding/pill-seed-abc/repo.tgz", "packed"),
            ("seeding-cache/0123abcd.tgz", "packed"),
            ("seeding-cache/0123abcd.meta", "pill-seed-cache v1"),
            ("pages/a.md", "hello"),
            ("record.db", "a record"),
        ] {
            std::fs::create_dir_all(from.join(path).parent().unwrap()).unwrap();
            std::fs::write(from.join(path), body).unwrap();
        }
        let (files, _) = make_snapshot(&from, &dir.join(".staging"), &to, "a new machine", "e1").unwrap();
        assert_eq!(files, 2, "the record and the page go; the seeding stays");
        assert!(!to.join("seeding").exists() && !to.join("seeding-cache").exists());
        let checked = verify(&to).unwrap();
        assert!(checked.iter().all(|p| !p.starts_with("seeding") && !p.starts_with("seeding-cache")), "{checked:?}");
        for path in ["seeding/pill-seed-abc/key", "seeding/pill-seed-abc/repo.tgz", "seeding-cache/0123abcd.tgz", "seeding-cache/0123abcd.meta"] {
            assert!(never_carried(Path::new(path)), "{path}");
        }
        // Only the hub's own folders by those names: a page or an upload so
        // named is the hub's state, carried.
        for path in ["record.db", "pages/a.md", "pages/seeding-cache/a.md", "uploads/ab/abcd/seeding/x.tgz", "seeding.json"] {
            assert!(!never_carried(Path::new(path)), "{path}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A snapshot an older hub made, carrying its sandbox seeding and seed
    /// cache, is still taken: those are left behind and the rest is copied.
    /// A path that only starts with `seeding` yet leaves the snapshot is
    /// still refused.
    #[test]
    fn an_older_snapshot_with_sandbox_seeding_is_taken_without_it() {
        let dir = scratch("older-seeding");
        let legacy = dir.join("legacy");
        let cache = format!("seeding-cache/{}.tgz", "ab".repeat(32));
        for (path, body) in [("record.db", "a record"), ("seeding/pill-seed-x/key", "ghp_secret"), (cache.as_str(), "packed")] {
            std::fs::create_dir_all(legacy.join(path).parent().unwrap()).unwrap();
            std::fs::write(legacy.join(path), body).unwrap();
        }
        let file = |p: &str| json!({ "path": p, "sha256": sum_of(&legacy.join(p)).unwrap(), "bytes": 1 });
        let manifest = json!({ "pill_snapshot": 1, "files": [file("record.db"), file("seeding/pill-seed-x/key"), file(&cache)] });
        std::fs::write(legacy.join(MANIFEST), manifest.to_string()).unwrap();
        assert_eq!(verify(&legacy).unwrap(), vec![PathBuf::from("record.db")]);
        let data = dir.join("data");
        import(&legacy, &data, "hm_legacy", Mode::Standalone).unwrap();
        assert_eq!(std::fs::read_to_string(data.join("record.db")).unwrap(), "a record");
        assert!(!data.join("seeding").exists() && !data.join("seeding-cache").exists());

        // Leaving the snapshot by way of `seeding/..` is refused all the same.
        let forged = dir.join("forged");
        std::fs::create_dir_all(forged.join("seeding")).unwrap();
        std::fs::write(forged.join("record.db"), b"r").unwrap();
        let entry = json!({ "path": "seeding/../record.db", "sha256": sum_of(&forged.join("record.db")).unwrap(), "bytes": 1 });
        std::fs::write(forged.join(MANIFEST), json!({ "pill_snapshot": 1, "files": [entry] }).to_string()).unwrap();
        assert!(verify(&forged).unwrap_err().contains("outside the snapshot"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The apps an older hub downloaded for a removed studio are neither put
    /// in a snapshot nor taken from one an older hub made (which is still
    /// taken, the rest of it copied). Only the hub's own folder: a page's or
    /// an upload's `craft` is carried.
    #[test]
    fn a_snapshot_carries_no_retired_apps_and_an_older_one_is_taken_without_them() {
        let dir = scratch("retired");
        let (from, to) = (dir.join("from"), dir.join("to"));
        let app = "craft/sheets/1.2.3/index.html";
        for path in [app, "craft/sheets/.1.2.4.partial.77-1", "pages/craft/a.md", "uploads/ab/craft/x.html", "record.db"] {
            std::fs::create_dir_all(from.join(path).parent().unwrap()).unwrap();
            std::fs::write(from.join(path), path).unwrap();
        }
        let (files, _) = make_snapshot(&from, &dir.join(".staging"), &to, "a new machine", "e1").unwrap();
        assert_eq!(files, 3, "the record, the page and the upload go; the apps stay");
        assert!(!to.join("craft").exists());
        assert!(to.join("pages/craft/a.md").exists() && to.join("uploads/ab/craft/x.html").exists());

        // As an older hub made it: the apps in its files and its manifest.
        let file = |p: &str| json!({ "path": p, "sha256": sum_of(&from.join(p)).unwrap(), "bytes": 1 });
        std::fs::write(from.join(MANIFEST), json!({ "pill_snapshot": 1, "files": [file("record.db"), file(app)] }).to_string()).unwrap();
        assert_eq!(verify(&from).unwrap(), vec![PathBuf::from("record.db")]);
        let data = dir.join("data");
        import(&from, &data, "hm_retired", Mode::Standalone).unwrap();
        assert_eq!(std::fs::read_to_string(data.join("record.db")).unwrap(), "record.db");
        assert!(!data.join("craft").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Only the folder is left behind: a plain file by that name at the top
    /// is exported, taken and kept, byte for byte.
    #[test]
    fn a_plain_file_where_retired_apps_were_moves_with_the_hub() {
        assert!(SKIPPED_DIRS.contains(&RETIRED_DIR), "the list names the retired folder");
        let dir = scratch("retired-file");
        let (from, to, data) = (dir.join("from"), dir.join("to"), dir.join("data"));
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("record.db"), b"r").unwrap();
        std::fs::write(from.join("craft"), b"mine").unwrap();
        let (files, _) = make_snapshot(&from, &dir.join(".staging"), &to, "a new machine", "e1").unwrap();
        assert_eq!(files, 2, "the record and the file");
        assert!(verify(&to).unwrap().contains(&PathBuf::from("craft")));
        import(&to, &data, "hm_retired", Mode::Standalone).unwrap();
        assert_eq!(std::fs::read(data.join("craft")).unwrap(), b"mine");
        assert!(!remove_retired(&data).unwrap());
        assert_eq!(std::fs::read(data.join("craft")).unwrap(), b"mine");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn retired_apps_are_removed_once_and_nothing_else_is() {
        let dir = scratch("retired-removed");
        std::fs::create_dir_all(dir.join("craft/sheets/1.2.3")).unwrap();
        std::fs::write(dir.join("craft/sheets/1.2.3/index.html"), b"x").unwrap();
        std::fs::create_dir_all(dir.join("pages/craft")).unwrap();
        std::fs::write(dir.join("pages/craft/a.md"), b"kept").unwrap();
        assert!(remove_retired(&dir).unwrap());
        assert!(!dir.join("craft").exists() && dir.join("pages/craft/a.md").exists());
        assert!(!remove_retired(&dir).unwrap(), "nothing left: nothing done");
        // A file by that name is not the hub's folder.
        std::fs::write(dir.join("craft"), b"mine").unwrap();
        assert!(!remove_retired(&dir).unwrap());
        assert_eq!(std::fs::read(dir.join("craft")).unwrap(), b"mine");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A link by that name: neither it nor what it points at is touched.
    #[cfg(unix)]
    #[test]
    fn a_link_where_retired_apps_were_is_left_with_what_it_points_at() {
        let dir = scratch("retired-link");
        let (data, theirs) = (dir.join("data"), dir.join("theirs"));
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&theirs).unwrap();
        std::fs::write(theirs.join("a"), b"kept").unwrap();
        std::os::unix::fs::symlink(&theirs, data.join("craft")).unwrap();
        assert!(!remove_retired(&data).unwrap());
        assert!(data.join("craft").exists() && theirs.join("a").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_snapshot_carries_no_node_identity_keys_or_harness_homes_and_is_private() {
        let dir = scratch("private");
        let (from, to) = (dir.join("from"), dir.join("to"));
        std::fs::create_dir_all(from.join("local-node/data/homes/claude")).unwrap();
        std::fs::write(from.join("local-node/id"), b"nod_x").unwrap();
        std::fs::write(from.join("local-node/key"), b"secret").unwrap();
        std::fs::write(from.join("local-node/node.key"), b"secret").unwrap();
        std::fs::write(from.join("local-node/data/homes/claude/auth.json"), b"secret").unwrap();
        std::fs::create_dir_all(from.join("providers/homes/x")).unwrap();
        std::fs::write(from.join("providers/homes/x/token"), b"secret").unwrap();
        std::fs::create_dir_all(from.join("run")).unwrap();
        std::fs::write(from.join("run/node.sock"), b"").unwrap();
        std::fs::write(from.join("node.key"), b"secret").unwrap();
        std::fs::write(from.join("gateway.pid"), b"1").unwrap();
        std::fs::write(from.join("gateway.program"), b"{}").unwrap();
        std::fs::write(from.join("standalone"), b"").unwrap();
        std::fs::write(from.join("record.db"), b"not really sqlite").unwrap();
        std::fs::write(from.join("keys.db"), b"sealed").unwrap();
        make_snapshot(&from, &dir.join(".staging"), &to, "a new machine", "e2").unwrap();
        let mut all = Vec::new();
        fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                out.push(e.path());
                if e.file_type().unwrap().is_dir() {
                    walk(&e.path(), out);
                }
            }
        }
        walk(&to, &mut all);
        let names: Vec<String> = all.iter().map(|p| p.strip_prefix(&to).unwrap().to_string_lossy().into_owned()).collect();
        assert!(names.iter().all(|n| !n.starts_with("local-node") && !n.contains("homes") && !n.ends_with("node.key") && !n.starts_with("run")), "{names:?}");
        assert!(!names.iter().any(|n| n == "gateway.pid" || n == "gateway.program" || n == "standalone"), "{names:?}");
        assert!(names.iter().any(|n| n == "keys.db") && names.iter().any(|n| n == MANIFEST), "{names:?}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&to), 0o700);
            for p in &all {
                let want = if p.is_dir() { 0o700 } else { 0o600 };
                assert_eq!(mode(p), want, "{}", p.display());
            }
            // What the new machine takes is as private.
            let data = dir.join("data");
            import(&to, &data, "hm_x", Mode::ExistingNode).unwrap();
            assert_eq!(mode(&data), 0o700);
            assert_eq!(mode(&data.join("keys.db")), 0o600);
            assert_eq!(mode(&data.join(MOVE_FILE)), 0o600);
            assert!(data.join(EXISTING_NODE_FILE).exists() && !data.join(STANDALONE_FILE).exists());
            assert!(!data.join("local-node").exists(), "a node's folder is never made by a move");
        }
        // A manifest that names a node's key is refused before anything is taken.
        let forged = dir.join("forged");
        std::fs::create_dir_all(forged.join("local-node")).unwrap();
        std::fs::write(forged.join("record.db"), b"r").unwrap();
        std::fs::write(forged.join("local-node/key"), b"k").unwrap();
        let file = |p: &str| json!({ "path": p, "sha256": sum_of(&forged.join(p)).unwrap(), "bytes": 1 });
        std::fs::write(forged.join(MANIFEST), json!({ "pill_snapshot": 1, "files": [file("record.db"), file("local-node/key")] }).to_string()).unwrap();
        assert!(verify(&forged).unwrap_err().contains("never part"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// TEAR-W8-FU1 F2: a staged snapshot leaves `to` as it was, and one
    /// that is not free is refused before anything would be demoted.
    #[test]
    fn a_staged_snapshot_leaves_its_folder_untouched() {
        let dir = scratch("staged");
        let (from, to, staging) = (dir.join("from"), dir.join("to"), dir.join(".to.partial-e5"));
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("record.db"), b"r").unwrap();
        std::fs::write(from.join(PENDING_EXPORT_FILE), b"{}").unwrap();
        let (files, _) = stage_snapshot(&from, &staging, &to, "a new machine", "e5").unwrap();
        assert_eq!(files, 1, "the marker is never carried");
        assert!(!to.exists(), "nothing usable at the folder before the demotion");
        assert!(staging.join(MANIFEST).exists());
        place_snapshot(&staging, &to).unwrap();
        assert!(placed(&to, "e5") && !staging.exists());
        assert_eq!(verify(&to).unwrap().len(), 1);
        let taken = dir.join("taken");
        std::fs::create_dir_all(&taken).unwrap();
        std::fs::write(taken.join("theirs"), b"x").unwrap();
        assert!(stage_snapshot(&from, &dir.join(".taken.partial-e6"), &taken, "a new machine", "e6").unwrap_err().contains("not empty"));
        assert!(never_carried(Path::new(PENDING_EXPORT_FILE)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// TEAR-W8-FU1 F2: what a stop leaves of an export is finished at the
    /// next start by whether the copy was demoted. Never demoted: the
    /// staged copy and the marker go, and nothing is at `to` (one hub, this
    /// one). Demoted: the staged copy is put at `to` (one hub, the copy).
    #[test]
    fn a_pending_export_is_finished_by_whether_the_copy_was_demoted() {
        let stage = |dir: &Path, id: &str| -> (PathBuf, PathBuf, PathBuf) {
            let (data, to) = (dir.join("data"), dir.join(format!("to-{id}")));
            let staging = dir.join(format!(".to-{id}.partial-{id}"));
            std::fs::create_dir_all(&data).unwrap();
            std::fs::write(data.join("record.db"), b"r").unwrap();
            stage_snapshot(&data, &staging, &to, "a new machine", id).unwrap();
            write_pending(&data, &PendingExport { staging: staging.clone(), to: to.clone(), export_id: id.to_owned() }).unwrap();
            (data, staging, to)
        };
        let dir = scratch("pending");
        assert_eq!(finish_pending_export(&dir, true).unwrap(), None, "nothing pending");

        // Stopped before `hub.demoted`: let go.
        let (data, staging, to) = stage(&dir, "e7");
        let said = finish_pending_export(&data, false).unwrap().expect("said");
        assert!(said.contains("before this hub was demoted"), "{said}");
        assert!(!staging.exists() && !to.exists() && !data.join(PENDING_EXPORT_FILE).exists());

        // Stopped after `hub.demoted`, before the copy was put in place.
        let dir = scratch("pending-demoted");
        let (data, staging, to) = stage(&dir, "e8");
        let said = finish_pending_export(&data, true).unwrap().expect("said");
        assert!(said.contains("is at"), "{said}");
        assert!(!staging.exists() && placed(&to, "e8") && !data.join(PENDING_EXPORT_FILE).exists());
        assert_eq!(verify(&to).unwrap().len(), 1);
        // Stopped after the copy was put in place, before the marker went.
        write_pending(&data, &PendingExport { staging, to: to.clone(), export_id: "e8".into() }).unwrap();
        assert!(finish_pending_export(&data, true).unwrap().expect("said").contains("already"));
        assert!(!data.join(PENDING_EXPORT_FILE).exists() && placed(&to, "e8"));

        // A marker naming a folder an export never staged removes nothing
        // but itself.
        let dir = scratch("pending-foreign");
        let data = dir.join("data");
        let theirs = dir.join("theirs");
        std::fs::create_dir_all(&theirs).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        write_pending(&data, &PendingExport { staging: theirs.clone(), to: dir.join("to"), export_id: "e9".into() }).unwrap();
        finish_pending_export(&data, false).unwrap();
        assert!(theirs.exists() && !data.join(PENDING_EXPORT_FILE).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// TEAR-W8-FU1 P1-1: what `to` may be is settled before the demotion.
    /// Absent or an empty folder (removed now) is ready; a link, a file or
    /// a folder that is not empty is refused, and left as it was.
    #[test]
    fn a_destination_is_made_ready_or_refused_before_the_demotion() {
        let dir = scratch("dest");
        assert_eq!(prepare_destination(&dir.join("absent")), Ok(false));
        let empty = dir.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert_eq!(prepare_destination(&empty), Ok(true));
        assert!(!empty.exists(), "an empty folder is removed, so a rename alone puts the copy there");
        let target = dir.join("target");
        std::fs::create_dir_all(&target).unwrap();
        #[cfg_attr(not(unix), allow(unused_variables))]
        let link = dir.join("link");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&target, &link).unwrap();
            assert!(prepare_destination(&link).unwrap_err().contains("is a link"));
            assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink() && target.is_dir());
        }
        let file = dir.join("file");
        std::fs::write(&file, b"x").unwrap();
        assert!(prepare_destination(&file).unwrap_err().contains("not a folder"));
        let full = dir.join("full");
        std::fs::create_dir_all(&full).unwrap();
        std::fs::write(full.join("theirs"), b"x").unwrap();
        assert!(prepare_destination(&full).unwrap_err().contains("not empty"));
        assert!(full.join("theirs").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// TEAR-W8-FU1 m7/P2-2/m5: what a start does with what an export left
    /// in the edge cases. Demoted: a staged copy gone, or a folder taken
    /// meanwhile, is said and the marker kept. Not demoted: an unreadable
    /// marker is removed; this export's snapshot in place refuses the start
    /// (two hubs could run), the marker kept.
    #[test]
    fn a_pending_export_in_its_edge_cases() {
        let pending = |dir: &Path, id: &str| -> (PathBuf, PathBuf, PathBuf) {
            let (data, to) = (dir.join("data"), dir.join(format!("to-{id}")));
            let staging = dir.join(format!(".to-{id}.partial-{id}"));
            std::fs::create_dir_all(&data).unwrap();
            std::fs::write(data.join("record.db"), b"r").unwrap();
            stage_snapshot(&data, &staging, &to, "a new machine", id).unwrap();
            write_pending(&data, &PendingExport { staging: staging.clone(), to: to.clone(), export_id: id.to_owned() }).unwrap();
            (data, staging, to)
        };
        // Demoted, its staged copy gone.
        let dir = scratch("edge-gone");
        let (data, staging, _) = pending(&dir, "g1");
        std::fs::remove_dir_all(&staging).unwrap();
        assert!(matches!(finish_pending_export(&data, true), Err(Unfinished::Said(why)) if why.contains("is gone")));
        assert!(data.join(PENDING_EXPORT_FILE).exists(), "kept");

        // Demoted, its folder taken by someone's files meanwhile.
        let dir = scratch("edge-taken");
        let (data, staging, to) = pending(&dir, "g2");
        std::fs::create_dir_all(&to).unwrap();
        std::fs::write(to.join("theirs"), b"x").unwrap();
        assert!(matches!(finish_pending_export(&data, true), Err(Unfinished::Said(why)) if why.contains("by hand")));
        assert!(staging.join(MANIFEST).exists() && to.join("theirs").exists() && data.join(PENDING_EXPORT_FILE).exists(), "nothing is lost");

        // A marker that does not read: removed when not demoted, kept when demoted.
        let dir = scratch("edge-corrupt");
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join(PENDING_EXPORT_FILE), b"{ half").unwrap();
        assert!(matches!(finish_pending_export(&data, true), Err(Unfinished::Said(_))));
        assert!(data.join(PENDING_EXPORT_FILE).exists());
        assert!(finish_pending_export(&data, false).unwrap().expect("said").contains("did not read"));
        assert!(!data.join(PENDING_EXPORT_FILE).exists());

        // Not demoted, yet this export's snapshot is in place.
        let dir = scratch("edge-split");
        let (data, staging, to) = pending(&dir, "g3");
        place_snapshot(&staging, &to).unwrap();
        let refused = finish_pending_export(&data, false);
        let Err(Unfinished::RefuseStart(why)) = refused else { panic!("{refused:?}") };
        // TEAR-W8-FU2 r5: it says to remove the snapshot, never only the marker.
        assert!(why.contains("two hubs") && why.contains(&format!("remove the snapshot at {}", to.display())), "{why}");
        assert!(!why.contains(PENDING_EXPORT_FILE), "never tells the member to remove only the marker: {why}");
        assert!(placed(&to, "g3") && data.join(PENDING_EXPORT_FILE).exists(), "left for the member");

        // The marker is written whole: no `.partial` beside it.
        assert!(!data.join(format!("{PENDING_EXPORT_FILE}.partial")).exists());
        assert!(skipped(&format!("{PENDING_EXPORT_FILE}.partial")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// TEAR-W8-FU2 r1/r2: a file system that does not offer the full sync
    /// (macOS's `F_FULLFSYNC` on a USB stick, a share, exFAT) falls back to
    /// a plain `fsync`; one that cannot sync a folder only says so. Any
    /// other failure still fails.
    #[test]
    fn a_sync_the_file_system_does_not_offer_falls_back_or_is_said() {
        let dir = scratch("sync");
        let path = dir.join("f");
        std::fs::write(&path, b"x").unwrap();
        let file = std::fs::File::open(&path).unwrap();
        let errno = |code: i32| std::io::Error::from_raw_os_error(code);
        let plain_ran = std::cell::Cell::new(0);
        let plain = |_: &std::fs::File| {
            plain_ran.set(plain_ran.get() + 1);
            Ok(())
        };
        assert!(sync_with(&file, |_| Err(std::io::Error::from(std::io::ErrorKind::Unsupported)), plain).is_ok());
        #[cfg(unix)]
        for code in [libc::EINVAL, libc::ENOTSUP, libc::EOPNOTSUPP] {
            assert!(sync_with(&file, |_| Err(errno(code)), plain).is_ok(), "{code}");
        }
        #[cfg(windows)]
        for code in [1, 50] {
            assert!(sync_with(&file, |_| Err(errno(code)), plain).is_ok(), "{code}");
        }
        assert!(plain_ran.get() >= 3, "the plain fsync ran in their place");
        let before = plain_ran.get();
        #[cfg(unix)]
        {
            assert_eq!(sync_with(&file, |_| Err(errno(libc::EIO)), plain).unwrap_err().raw_os_error(), Some(libc::EIO), "a real failure stays one");
            assert_eq!(plain_ran.get(), before, "and is never retried as a plain fsync");
        }
        assert!(sync_with(&file, |_| Ok(()), plain).is_ok() && plain_ran.get() == before);

        // A folder: not offered is said and the move goes on; a real failure fails.
        assert!(dir_synced(&dir, Ok(())).is_ok());
        #[cfg(unix)]
        {
            assert!(dir_synced(&dir, Err(errno(libc::EINVAL))).is_ok());
            assert!(dir_synced(&dir, Err(errno(libc::EIO))).unwrap_err().contains("not written to disk"));
        }
        assert_eq!((sync_file(&path), sync_dir(&dir)), (Ok(()), Ok(())));
        assert_eq!(std::fs::read(&path).unwrap(), b"x", "a file forced to disk keeps its bytes");
        assert!(sync_file(&dir.join("gone")).is_err() && !dir.join("gone").exists(), "one not there is never made");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A manifest changed to name a node's key, or a harness's home, as this
    /// system would open it is refused, whatever its spelling.
    #[test]
    fn a_manifest_names_nothing_never_carried_under_another_spelling() {
        let dir = scratch("spelling");
        std::fs::write(dir.join("record.db"), b"r").unwrap();
        let sum = sum_of(&dir.join("record.db")).unwrap();
        let taken = |path: &str| {
            let files = json!([{ "path": "record.db", "sha256": sum }, { "path": path, "sha256": sum }]);
            std::fs::write(dir.join(MANIFEST), json!({ "pill_snapshot": 1, "files": files }).to_string()).unwrap();
            verify(&dir)
        };
        for path in ["node.key", "homes/claude/x", "run/x"] {
            assert!(taken(path).unwrap_err().contains("never part of"), "{path}");
        }
        #[cfg(windows)]
        {
            for path in ["NODE.KEY", "Homes/claude/x", "RUN/x", r"Run\x"] {
                assert!(taken(path).unwrap_err().contains("never part of"), "{path}");
            }
            for path in ["node.key.", "node.key ", "node.key::$DATA", "homes./x", "pages/nul.md"] {
                assert!(taken(path).unwrap_err().contains("cannot be taken here"), "{path}");
            }
            assert_eq!(taken("Record.db").unwrap(), [PathBuf::from("record.db"), PathBuf::from("Record.db")], "its own spelling is kept");
            assert_eq!(taken("Craft/sheets/x").unwrap(), [PathBuf::from("record.db")], "what no hub reads any more is left behind under any spelling");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The names a snapshot leaves out are matched in lower case where a
    /// system takes them in any case, so every one is written so.
    #[test]
    fn every_name_a_snapshot_is_matched_against_is_in_lower_case() {
        use crate::gateway::{LOG_FILE, PROGRAM_FILE, SETUP_FILE, SPOOL_FILE};
        let files = [LOG_FILE, SPOOL_FILE, SETUP_FILE, PROGRAM_FILE, MOVE_FILE, PENDING_EXPORT_FILE, MANIFEST, STANDALONE_FILE, EXISTING_NODE_FILE, crate::keys::kek::MASTER_FILE, crate::relay::LEGACY_IDENTITY_FILE];
        for name in SKIPPED_DIRS.iter().chain(BYTE_FOR_BYTE_DIRS).chain(HUB_WRITTEN_DIRS).chain(&files).chain(&[RETIRED_DIR, crate::attachments::STAGING]).chain(crate::attachments::LISTS) {
            assert_eq!(*name, name.to_lowercase());
        }
        assert!(files.iter().all(|name| skipped(name)));
    }

    /// Whether [`copy_tree`] would carry the file at `rel`: neither it nor a
    /// folder above it is left out.
    fn carried(rel: &str, any_case: bool) -> bool {
        let rel = Path::new(rel);
        let mut above = rel.ancestors().skip(1).filter(|dir| !dir.as_os_str().is_empty());
        !above.any(|dir| left_out(dir, true, any_case)) && !left_out(rel, false, any_case)
    }

    /// Never the hub's to carry, spelled as Windows also opens them.
    const LEFT_IN_ANY_CASE: &[&str] = &[
        "Local-Node/x", "RUN/x", "Homes/claude/x", "Releases/x", "BACKUPS/x", "Upgrade/x", "Seeding/x", "SEEDING-CACHE/x", "Craft/sheets/x", "sub/Homes/x", "Uploads/.STAGING/x", "UPLOADS/.Incoming/x", "Quarantine/.INCOMING/x", "Dictation/Runners/x", "DICTATION/STREAMS/x", "NODE.KEY",
        "sub/Node.Key", "foo.LOCK", "hub.PID", "hub.Addr", "hub.SOCK", "record.db-WAL", "record.db-Shm", "record.db-JOURNAL", "MOVE.JSON", "Pending-Export.json", "MANIFEST.json", "Standalone", "Existing-Node", "MASTER.KEY", "Relay-Identity.KEY", "Gateway.LOG", "GATEWAY.json", "model.PARTIAL",
        "PAGES/.x.PARTIAL", "Skill_Blobs/.x.Partial", "UPLOADS/ab/.Copy-1.PART", "Quarantine/cd/.COPY-1.Part", "UPLOADS/.Index/.ATT_1.0123456789ABCDEF", "Quarantine/.REFS/ab/.Att_1.0123456789ABCDEF",
    ];

    /// Carried whatever their case: a sender's names, and the hub's state.
    const CARRIED_IN_ANY_CASE: &[&str] = &["RECORD.DB", "Fleet.json", "PAGES/a.md", "UPLOADS/foo.LOCK", "Uploads/ab/Homes/note.txt", "UPLOADS/ab/MANIFEST.JSON", "Uploads/ab/.x.PARTIAL", "QUARANTINE/cd/NODE.KEY", "Pages/Craft/a.md", "Dictation/Models/m/model.json", "CRAFT"];

    /// Plain files by the names of folders left out: never those folders, so
    /// carried, in any case. The first is a branch in the hub's Git cache.
    const FILES_NAMED_AS_FOLDERS: &[&str] = &["git-handoffs/cache/refs/heads/Homes", "HOMES", "Run", "Releases", "BACKUPS", "Upgrade", "Local-Node", "Seeding", "SEEDING-CACHE", "Craft"];

    /// Where a name opens the same file in any case, a snapshot leaves out
    /// just what the machine it goes to would refuse, so an export always
    /// verifies; elsewhere a name of another case is another file's, carried.
    #[test]
    fn what_an_export_leaves_out_is_matched_as_the_system_tells_names_apart() {
        for rel in LEFT_IN_ANY_CASE {
            assert!(!carried(rel, true), "{rel} is left out in any case");
            assert!(!carried(&rel.to_lowercase(), true) && !carried(&rel.to_lowercase(), false), "{rel} in lower case is always left out");
            assert!(carried(rel, false), "{rel} is its own name where case tells");
        }
        for rel in CARRIED_IN_ANY_CASE.iter().chain(FILES_NAMED_AS_FOLDERS) {
            assert!(carried(rel, true) && carried(rel, false) && carried(&rel.to_lowercase(), true), "{rel}");
        }
        for rel in LEFT_IN_ANY_CASE.iter().chain(CARRIED_IN_ANY_CASE).chain(FILES_NAMED_AS_FOLDERS) {
            for (rel, any_case) in [((*rel).to_owned(), true), ((*rel).to_owned(), false), (rel.to_lowercase(), true), (rel.to_lowercase(), false)] {
                if carried(&rel, any_case) {
                    let rel = Path::new(&rel);
                    assert!(!never_carried(&as_matched(rel, any_case)), "{rel:?} would be carried, then refused");
                    assert!(!left_behind(rel, any_case), "{rel:?} would be carried, then dropped");
                }
            }
        }
        for name in SKIPPED_DIRS {
            assert!(!never_carried(Path::new(name)) && (never_carried(&Path::new(name).join("x")) && !carried(&format!("{name}/x"), false)), "{name}, the folder alone");
        }
        assert!(byte_for_byte(&as_matched(Path::new("UPLOADS/ab"), true)) && !byte_for_byte(&as_matched(Path::new("UPLOADS/ab"), false)));
    }

    /// Every path of up to three parts over the names matched here: what an
    /// export carries is always taken where it goes, never refused there nor
    /// dropped, in any case or as spelled.
    #[test]
    fn whatever_an_export_carries_is_taken_where_it_goes() {
        let names: Vec<String> = SKIPPED_DIRS.iter().chain(BYTE_FOR_BYTE_DIRS).copied().chain(["dictation", "runners", "streams", ".staging", ".incoming", "node.key", "manifest.json", "x.lock", ".x.partial", ".copy-1.part", ".index", ".x.0123456789abcdef", "refs", "a"]).flat_map(|name| [name.to_owned(), name.to_uppercase()]).collect();
        let (mut paths, mut last) = (Vec::new(), vec![String::new()]);
        for _ in 0..3 {
            last = last.iter().flat_map(|under| names.iter().map(move |name| if under.is_empty() { name.clone() } else { format!("{under}/{name}") })).collect();
            paths.extend(last.iter().cloned());
        }
        let mut kept = 0;
        for (path, any_case) in paths.iter().flat_map(|path| [(path, true), (path, false)]) {
            if carried(path, any_case) {
                kept += 1;
                let rel = Path::new(path);
                assert!(!never_carried(&as_matched(rel, any_case)) && !left_behind(rel, any_case), "{path} (any case: {any_case})");
            }
        }
        assert!(kept > 1000, "{kept} of {} carried", paths.len());
    }

    /// A plain file by the name of a folder left out goes through a whole
    /// move: a branch `homes` in the hub's Git cache never strands it.
    #[test]
    fn files_named_as_folders_left_out_move_with_the_hub() {
        let dir = scratch("files-as-folders");
        let (from, to, data) = (dir.join("from"), dir.join("to"), dir.join("data"));
        for path in FILES_NAMED_AS_FOLDERS.iter().map(|path| path.to_lowercase()).chain(["record.db".to_owned()]) {
            std::fs::create_dir_all(from.join(&path).parent().unwrap()).unwrap();
            std::fs::write(from.join(&path), &path).unwrap();
        }
        let (files, _) = make_snapshot(&from, &dir.join(".staging"), &to, "a new machine", "e1").unwrap();
        assert_eq!(files, FILES_NAMED_AS_FOLDERS.len() + 1);
        assert_eq!(verify(&to).unwrap().len(), files);
        import(&to, &data, "hm_files", Mode::Standalone).unwrap();
        for path in FILES_NAMED_AS_FOLDERS.iter().map(|path| path.to_lowercase()) {
            assert_eq!(std::fs::read_to_string(data.join(&path)).unwrap(), path);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A name the new machine would refuse is refused as the manifest is
    /// made, before the hub is demoted.
    #[test]
    fn a_manifest_is_never_made_with_a_name_that_would_be_refused() {
        let file = |path: &str| (path.to_owned(), "0".repeat(64), 1);
        let made = manifest_of(&[file("record.db"), file("homes")], "a new machine", "e1").unwrap();
        assert_eq!(made["files"].as_array().unwrap().len(), 2);
        for path in ["node.key", "homes/claude/x", "run/x", "sub/homes/x"] {
            assert!(manifest_of(&[file("record.db"), file(path)], "a new machine", "e1").unwrap_err().contains("never part of"), "{path}");
        }
        assert!(manifest_of(&[file("../record.db")], "a new machine", "e1").unwrap_err().contains("outside the snapshot"));
        #[cfg(windows)]
        assert!(manifest_of(&[file("pages/nul.md")], "a new machine", "e1").unwrap_err().contains("cannot be taken here"));
    }

    /// The same through a whole export on Windows: only what verifies is
    /// carried, under its own spelling, and a sender's database as sent.
    #[cfg(windows)]
    #[test]
    fn an_export_on_windows_leaves_out_every_spelling_and_verifies() {
        let dir = scratch("any-case");
        // One folder each: names here differ by case alone in some.
        for (n, left) in LEFT_IN_ANY_CASE.iter().enumerate() {
            let (from, to) = (dir.join(format!("from-{n}")), dir.join(format!("to-{n}")));
            std::fs::create_dir_all(from.join(left).parent().unwrap()).unwrap();
            std::fs::write(from.join(left), b"left").unwrap();
            std::fs::write(from.join("RECORD.DB"), b"r").unwrap();
            make_snapshot(&from, &dir.join(format!(".staging-{n}")), &to, "a new machine", "e1").unwrap();
            assert_eq!(verify(&to).unwrap(), [PathBuf::from("RECORD.DB")], "{left}");
        }
        let (from, to) = (dir.join("from"), dir.join("to"));
        for path in CARRIED_IN_ANY_CASE {
            std::fs::create_dir_all(from.join(path).parent().unwrap()).unwrap();
            std::fs::write(from.join(path), path).unwrap();
        }
        std::fs::write(from.join("Uploads/ab/fake.sqlite"), b"SQLite format 3\0not-a-db").unwrap();
        let (files, _) = make_snapshot(&from, &dir.join(".staging"), &to, "a new machine", "e1").unwrap();
        assert_eq!(files, CARRIED_IN_ANY_CASE.len() + 1);
        assert_eq!(verify(&to).unwrap().len(), files);
        assert_eq!(std::fs::read(to.join("uploads/ab/fake.sqlite")).unwrap(), b"SQLite format 3\0not-a-db");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What an older hub's snapshot carried and no hub takes is left behind
    /// before its names are held to this system's: one Windows could not
    /// hold never stops the move there.
    #[test]
    fn what_is_left_behind_need_not_be_a_name_this_system_holds() {
        // `a:b` reads as a drive's on Windows, where joining it again would
        // drop the folders before it.
        let older = ["seeding/repo/a:b", "seeding/a:b/record.db", "seeding/repo/ab:c", "seeding/CON", "seeding-cache/foo.", "seeding-cache/a:b", "craft/sheets/a:b"];
        for path in older {
            assert!(left_behind(Path::new(path), true) && left_behind(Path::new(path), false), "{path}");
        }
        for path in ["Seeding/CON", "SEEDING/repo/a:b", "SEEDING-CACHE/foo.", "Craft/sheets/a:b"] {
            assert!(left_behind(Path::new(path), true) && !left_behind(Path::new(path), false), "{path}");
        }
        for path in ["craft", "Craft", "seeding", "Seeding", "seeding-cache", "seeding.json", "pages/seeding/a:b", "pages/craft/a.md", "record.db", "node.key", "homes/x"] {
            assert!(!left_behind(Path::new(path), true) && !left_behind(Path::new(path), false), "{path}");
        }

        let dir = scratch("older-names");
        std::fs::write(dir.join("record.db"), b"r").unwrap();
        let sum = sum_of(&dir.join("record.db")).unwrap();
        let taken = |paths: &[&str]| {
            let files: Vec<Value> = paths.iter().map(|path| json!({ "path": path, "sha256": sum })).collect();
            std::fs::write(dir.join(MANIFEST), json!({ "pill_snapshot": 1, "files": files }).to_string()).unwrap();
            verify(&dir)
        };
        let mut paths = vec!["record.db"];
        paths.extend(older);
        assert_eq!(taken(&paths).unwrap(), [PathBuf::from("record.db")], "none of them is there, and none is asked for");
        assert!(taken(&older).unwrap_err().contains("holds no record"));
        #[cfg(windows)]
        {
            assert_eq!(taken(&["record.db", "Seeding/CON", "SEEDING/repo/a:b", r"SEEDING-CACHE\foo.", "Craft/sheets/a:b"]).unwrap(), [PathBuf::from("record.db")]);
            assert_eq!(taken(&["RECORD.DB"]).unwrap(), [PathBuf::from("RECORD.DB")], "the record, as this system opens it");
            assert!(taken(&["record.db", "pages/a:b"]).unwrap_err().contains("cannot be taken here"));
        }
        #[cfg(target_os = "linux")]
        {
            std::fs::write(dir.join("RECORD.DB"), b"r").unwrap();
            assert!(taken(&["RECORD.DB"]).unwrap_err().contains("holds no record"), "another file, where case tells names apart");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A read-only file (Git keeps its objects so) is carried as any other:
    /// Windows copies the attribute, and flushes no handle that cannot write.
    /// Every path in the manifest is written with `/`, whatever system made it.
    #[test]
    fn a_read_only_file_is_carried_and_every_path_is_named_with_slashes() {
        let dir = scratch("read-only");
        let (from, staging, to, data) = (dir.join("from"), dir.join(".staging"), dir.join("to"), dir.join("data"));
        std::fs::create_dir_all(from.join("pages/deep")).unwrap();
        std::fs::write(from.join("record.db"), b"r").unwrap();
        let kept = from.join("pages/deep/kept.md");
        std::fs::write(&kept, b"kept").unwrap();
        let mut permissions = std::fs::metadata(&kept).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&kept, permissions).unwrap();
        make_snapshot(&from, &staging, &to, "a new machine", "ro").unwrap();
        assert!(std::fs::metadata(&kept).unwrap().permissions().readonly(), "the original is left as it was");
        let carried = to.join("pages/deep/kept.md");
        assert_eq!(std::fs::read(&carried).unwrap(), b"kept");
        assert!(!std::fs::metadata(&carried).unwrap().permissions().readonly(), "the copy is its owner's to write");
        let manifest: Value = serde_json::from_slice(&std::fs::read(to.join(MANIFEST)).unwrap()).unwrap();
        let mut named: Vec<&str> = manifest["files"].as_array().unwrap().iter().filter_map(|file| file["path"].as_str()).collect();
        named.sort_unstable();
        assert_eq!(named, ["pages/deep/kept.md", "record.db"]);
        import(&to, &data, "hm_x", Mode::Standalone).unwrap();
        assert_eq!(std::fs::read(data.join("pages/deep/kept.md")).unwrap(), b"kept");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// TEAR-W8-FU2 r1: the copy is written whole first and forced to disk
    /// in one pass after: every file it lists is there, with its sum, and
    /// every folder it made was queued for its sync.
    #[test]
    fn a_copy_is_written_whole_then_synced_in_one_pass() {
        let dir = scratch("batched");
        let (from, staging) = (dir.join("from"), dir.join(".staging"));
        for (path, body) in [("record.db", "r"), ("pages/a.md", "a"), ("pages/deep/b.md", "b"), ("uploads/ab/abcd/c.bin", "c")] {
            std::fs::create_dir_all(from.join(path).parent().unwrap()).unwrap();
            std::fs::write(from.join(path), body).unwrap();
        }
        let (mut files, mut unsynced) = (Vec::new(), Unsynced::default());
        copy_tree(&from, &staging, Path::new(""), &mut files, &mut unsynced).unwrap();
        assert_eq!(files.len(), 4);
        assert_eq!(unsynced.files.len(), 4, "every file copied is synced after");
        assert!(unsynced.dirs.contains(&staging) && unsynced.dirs.contains(&staging.join("pages/deep")), "{:?}", unsynced.dirs);
        unsynced.sync(&staging).unwrap();
        for (rel, sum, _) in &files {
            assert_eq!(&sum_of(&staging.join(rel)).unwrap(), sum, "{rel}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// TEAR-W8-FU2 r3: `to` is looked at without being changed, cheaply,
    /// before the export pauses, freezes or copies anything.
    #[test]
    fn a_destination_is_checked_without_being_changed() {
        let dir = scratch("check");
        assert_eq!(check_destination(&dir.join("absent")), Ok(false));
        let empty = dir.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert_eq!(check_destination(&empty), Ok(true));
        assert!(empty.is_dir(), "left as it was: only `prepare_destination` removes it, just before the demotion");
        #[cfg(unix)]
        {
            let link = dir.join("link");
            std::os::unix::fs::symlink(&empty, &link).unwrap();
            assert!(check_destination(&link).unwrap_err().contains("is a link"));
        }
        std::fs::write(dir.join("file"), b"x").unwrap();
        assert!(check_destination(&dir.join("file")).unwrap_err().contains("not a folder"));
        std::fs::write(empty.join("theirs"), b"x").unwrap();
        assert!(check_destination(&empty).unwrap_err().contains("not empty"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// TEAR-W8-FU2 r4: a demotion that came back failed (the writer
    /// stopped) is undone at once only when the record, read again, says
    /// plainly the copy is not demoted; demoted, no workspace, or a read
    /// that fails keeps the marker and staged copy for the next start.
    #[test]
    fn a_failed_demotion_is_undone_only_when_the_record_says_it_did_not_happen() {
        assert!(!keep_after_failed_demotion(&Ok(Some(false))), "not demoted: undone now");
        assert!(keep_after_failed_demotion(&Ok(Some(true))), "demoted: the next start puts the copy in place");
        assert!(keep_after_failed_demotion(&Ok(None)), "no workspace read back: not known");
        assert!(keep_after_failed_demotion(&Err("the record's readers have stopped".into())), "not known");
    }

    /// TEAR-W8-FU2 r1: the snapshot renamed into place is reported placed,
    /// whatever its folder's sync says after.
    #[test]
    fn a_placed_snapshot_is_never_reported_unplaced() {
        let dir = scratch("placed");
        let (from, staging, to) = (dir.join("from"), dir.join(".to.partial-p1"), dir.join("to"));
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("record.db"), b"r").unwrap();
        stage_snapshot(&from, &staging, &to, "a new machine", "p1").unwrap();
        assert_eq!(place_snapshot(&staging, &to), Ok(Placed::Synced));
        assert!(placed(&to, "p1") && !staging.exists());

        // TEAR-W8-FU2 m3/m5: the folder's sync fails for real (EIO) after
        // the rename: the snapshot is placed all the same, never reported
        // "could not be put", and the marker is kept for the next start.
        let (staging, to) = (dir.join(".to2.partial-p2"), dir.join("to2"));
        stage_snapshot(&from, &staging, &to, "a new machine", "p2").unwrap();
        let placed_now = place_snapshot_with(&staging, &to, |parent| Err(format!("{} was not written to disk: Input/output error (os error 5)", parent.display()))).expect("placed");
        assert!(matches!(&placed_now, Placed::Unsynced(why) if why.contains("Input/output error") && !why.contains("could not be put")), "{placed_now:?}");
        assert!(placed_now.keeps_marker() && !Placed::Synced.keeps_marker());
        assert!(placed(&to, "p2") && !staging.exists(), "the snapshot is at `to`");
        // The marker kept: the next start, demoted, finds it in place and lets it go.
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        write_pending(&data, &PendingExport { staging, to: to.clone(), export_id: "p2".into() }).unwrap();
        assert!(finish_pending_export(&data, true).unwrap().expect("said").contains("already"));
        assert!(!data.join(PENDING_EXPORT_FILE).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// TEAR-W8-FU2 P2-1: the manifest and the marker are written on a disk
    /// that takes no full sync: a plain `fsync` in its place, never a
    /// failed move. A real failure still fails.
    #[test]
    fn a_private_file_is_written_where_the_full_sync_is_not_offered() {
        let dir = scratch("private-sync");
        let path = dir.join(MANIFEST);
        write_private_with(&path, b"{}", |_| Err(std::io::Error::from(std::io::ErrorKind::Unsupported))).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"{}");
        #[cfg(unix)]
        {
            write_private_with(&path, b"[]", |_| Err(std::io::Error::from_raw_os_error(libc::ENOTSUP))).unwrap();
            assert_eq!(std::fs::read(&path).unwrap(), b"[]");
            assert!(write_private_with(&path, b"x", |_| Err(std::io::Error::from_raw_os_error(libc::EIO))).unwrap_err().contains("not written to disk"));
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// TEAR-W8-FU2 m2: after a failed demotion the export is undone only
    /// once the hub's resume was committed after it and the record still
    /// says not demoted; a hub not paused here (no such commit), a failed
    /// resume, or any doubt keeps the marker and staged copy.
    #[test]
    fn a_failed_demotion_is_undone_only_after_a_later_commit() {
        assert!(undo_after_failed_demotion(true, &Ok(Some(false))));
        assert!(!undo_after_failed_demotion(false, &Ok(Some(false))), "no commit after it: kept");
        assert!(!undo_after_failed_demotion(true, &Ok(Some(true))));
        assert!(!undo_after_failed_demotion(true, &Ok(None)));
        assert!(!undo_after_failed_demotion(true, &Err("readers stopped".into())));
    }

    #[test]
    fn a_snapshot_that_cannot_be_put_in_place_leaves_nothing() {
        let dir = scratch("fails");
        let from = dir.join("from");
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("record.db"), b"r").unwrap();
        // `to` is a non-empty folder: putting the snapshot there fails.
        let to = dir.join("to");
        std::fs::create_dir_all(&to).unwrap();
        std::fs::write(to.join("theirs"), b"x").unwrap();
        let staging = dir.join(".staging");
        assert!(make_snapshot(&from, &staging, &to, "a new machine", "e3").is_err());
        assert!(to.join("theirs").exists(), "what was there is left");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A hub with a move under way, and its owner.
    async fn moving_hub(name: &str) -> (PathBuf, crate::Hub, Actor) {
        let dir = scratch(name);
        let clock = std::sync::Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(dir.join("hub"));
        std::fs::create_dir_all(dir.join("hub")).unwrap();
        let member = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let owner = Actor::Member { member };
        hub.way.send(owner.clone(), None, "workspace.move_hub", json!({ "dest": { "kind": "new", "mode": "standalone" } }), vec![]).await.unwrap();
        (dir, hub, owner)
    }

    async fn exported(dir: &Path, hub: &crate::Hub, owner: &Actor) -> Result<Value, String> {
        export(&hub.record, &hub.keys, None, &dir.join("hub"), &dir.join("snapshot"), owner, Duration::from_secs(5)).await
    }

    async fn state_of(hub: &crate::Hub) -> HubState {
        hub.record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap().hub_state
    }

    /// An export that fails once `keys.db` is closed for its copy opens it
    /// again: the hub is as it was, and keeps what it is given.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_export_that_fails_lets_the_vault_be_written_again() {
        let (dir, hub, owner) = moving_hub("reopened").await;
        // Its marker cannot be put in place: a folder is there, not empty.
        let marker = dir.join("hub").join(PENDING_EXPORT_FILE);
        std::fs::create_dir_all(marker.join("in-the-way")).unwrap();
        let why = exported(&dir, &hub, &owner).await.unwrap_err();
        assert!(why.contains("the hub is as it was") && why.contains(PENDING_EXPORT_FILE), "past the close: {why}");
        std::fs::remove_dir_all(&marker).unwrap();
        assert!(!hub.record.is_frozen() && !dir.join("snapshot").exists());
        assert_eq!(state_of(&hub).await, HubState::Running);
        hub.keys.stays().expect("written again");
        hub.keys.put_secret("after", "kept", 1).expect("written again");
        // And then moves.
        exported(&dir, &hub, &owner).await.unwrap();
        assert!(hub.record.is_demoted());
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A demotion that failed (its commit, in SQLite) is undone only where a
    /// later commit proves it did not land; `keys.db` is written again then
    /// alone. Not proven, the hub stays frozen until it is started again, and
    /// spends nothing that is good once; and one a later commit brings back is
    /// the demotion it was (#86089 P1-1).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hub_whose_demotion_failed_writes_its_vault_again_only_once_it_is_known_to_be_the_hub() {
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum After {
            /// Paused by the move, and resumed after the failure.
            Resumed,
            /// Paused by its owner before the move: nothing is committed after.
            NoCommit,
            /// The resume brings the failed demotion back.
            Replayed,
        }
        for after in [After::Resumed, After::NoCommit, After::Replayed] {
            let (dir, hub, owner) = moving_hub(&format!("demotion-failed-{after:?}")).await;
            if after == After::NoCommit {
                hub.way.send(owner.clone(), None, "workspace.pause_hub", json!({}), vec![]).await.unwrap();
            }
            let db = rusqlite::Connection::open(hub.config.record_path()).unwrap();
            db.busy_timeout(Duration::from_secs(10)).unwrap();
            db.execute_batch(
                "CREATE TABLE test_fails (n INTEGER); INSERT INTO test_fails VALUES (1);
                 CREATE TRIGGER test_demotion_fails BEFORE UPDATE ON r_workspace
                 WHEN json_extract(NEW.body, '$.moved_to') IS NOT NULL AND EXISTS (SELECT 1 FROM test_fails)
                 BEGIN SELECT RAISE(ABORT, 'the disk failed'); END;",
            )
            .unwrap();
            if after == After::Replayed {
                db.execute_batch(
                    "CREATE TRIGGER test_demotion_back AFTER UPDATE ON r_workspace
                     WHEN json_extract(OLD.body, '$.hub_state') = 'paused' AND COALESCE(json_extract(NEW.body, '$.hub_state'), 'running') = 'running'
                     BEGIN DELETE FROM test_fails; UPDATE r_workspace SET body = json_set(body, '$.moved_to', 'a new machine'); END;",
                )
                .unwrap();
            }
            drop(db);

            let why = exported(&dir, &hub, &owner).await.unwrap_err();
            assert!(why.contains("the disk failed"), "{after:?}: the premise: {why}");
            assert!(!dir.join("snapshot").exists(), "{after:?}: nothing is put there now");
            let marked = dir.join("hub").join(PENDING_EXPORT_FILE).exists();
            let put = hub.keys.put_secret("after", "kept", 1);
            match after {
                After::Resumed => {
                    assert!(why.contains("was not demoted"), "{why}");
                    assert!(!hub.record.is_frozen() && !marked);
                    assert_eq!(state_of(&hub).await, HubState::Running);
                    hub.keys.stays().expect("the hub still");
                    put.expect("written again");
                }
                After::NoCommit => {
                    assert!(why.contains("it is not known"), "{why}");
                    assert!(hub.record.is_frozen() && !hub.record.is_demoted() && marked);
                    assert_eq!(hub.keys.stays().unwrap_err(), crate::record::UNSETTLED);
                    assert_eq!(put.unwrap_err(), crate::record::UNSETTLED);
                    let refused = hub.way.send(owner.clone(), None, "secret.save", json!({ "name": "mine", "kind": "api_key", "value": "a-value" }), vec![]).await.unwrap_err();
                    assert_eq!(refused, pill_proto::Rejected::not_allowed(crate::record::UNSETTLED));
                    assert_eq!(exported(&dir, &hub, &owner).await.unwrap_err(), crate::record::UNSETTLED, "no second move over the first");
                }
                After::Replayed => {
                    assert!(why.contains("the hub is demoted"), "{why}");
                    assert!(hub.record.is_demoted() && !hub.record.thawed().await && marked);
                    assert_eq!(hub.keys.stays().unwrap_err(), crate::keys::MOVED);
                    assert_eq!(put.unwrap_err(), crate::keys::MOVED);
                }
            }
            let (config, clock) = (hub.config.clone(), std::sync::Arc::new(crate::ManualClock::at(1_900_000_000_000)));
            tokio::time::timeout(Duration::from_secs(60), hub.stop()).await.expect("it stops, frozen or not");
            if after != After::Resumed {
                // Its next start looks, and settles it.
                let again = crate::Hub::start((*config).clone(), clock).await.unwrap();
                assert!(!again.record.is_frozen() && !dir.join("hub").join(PENDING_EXPORT_FILE).exists(), "{after:?}");
                assert_eq!(again.record.is_demoted(), after == After::Replayed);
                assert_eq!(dir.join("snapshot").exists(), after == After::Replayed);
                assert_eq!(again.keys.put_secret("after", "kept", 1).is_ok(), after == After::NoCommit);
                again.stop().await;
            }
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
