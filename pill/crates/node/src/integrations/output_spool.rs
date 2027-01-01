//! A run's standard output past what one answer holds
//! ([`EXEC_OUTPUT_FILE_INLINE_MOST`]), kept for the hub to read a piece at a
//! time into the calling thread's `output_file`.
//!
//! - **Scrubbed first.** Only what [`super::finished_raw`] gave is written:
//!   no byte of a secret, a link or a card reaches the file.
//! - **Private.** `<data>/integrations/outputs/<token>`: `0600`, in a `0700`
//!   folder no run is granted, its name 128 random bits, checked before it
//!   is ever joined to a path ([`output_spool_token_check`]); never a link.
//! - **Bounded.** At most [`OUTPUT_SPOOLS_MOST`] files of
//!   [`OUTPUT_SPOOLS_TOTAL_BYTES_MOST`] in all, each kept
//!   [`OUTPUT_SPOOL_TTL`] at most: the hub has one removed as it reads the
//!   last piece or gives up, what it never came back for is removed once its
//!   time is up, and a crash's are swept at start
//!   ([`sweep_orphaned_outputs`]). A run that may write more than there is
//!   room for is refused before it starts ([`room_for`]).

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine as _;
use pill_proto::integrations_exec::{output_spool_token_check, IntegrationResult, OutputSpool, EXEC_OUTPUT_PIECE_MOST};
use sha2::Digest as _;

use super::uber_guard::tried;
use super::{private_dir, private_dir_there, DIR, OUTPUTS};

/// How long an output is kept for the hub to read.
pub(super) const OUTPUT_SPOOL_TTL: Duration = Duration::from_secs(10 * 60);
/// How many are kept at once.
pub(super) const OUTPUT_SPOOLS_MOST: usize = 16;
/// How many bytes they hold together.
pub(super) const OUTPUT_SPOOLS_TOTAL_BYTES_MOST: u64 = 256 * 1024 * 1024;

/// What is said of an output that is not there: read already, past its
/// time, or never here.
const GONE: &str = "that output is no longer kept on this machine";

/// Taken while room is found and claimed for one more output, so runs that
/// end together never pass the bounds between them.
static ROOM: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Whether an output of `most` bytes could be kept now, asked before the run
/// that may write it starts, so what it did is not paid for and its output
/// then lost. Nothing is held for it: [`keep`] looks again once it ran. A
/// folder or a disk that cannot be looked at is left to `keep` to say.
/// Blocking.
pub(super) fn room_for(data: &Path, most: u64) -> Result<(), String> {
    let (files, held) = folder(data).ok().flatten().map_or((0, 0), |dir| prune(&dir));
    room(files, held, crate::store::free_bytes(data).unwrap_or(u128::MAX), most)
}

/// [`room_for`], `files` of `held` bytes kept already and `free` bytes free
/// on the disk.
fn room(files: usize, held: u64, free: u128, most: u64) -> Result<(), String> {
    const SMALLER: &str = "or ask for at most 8 MiB (`output_kb` 8192), which needs no room here";
    if full(files, held, most) {
        return Err(format!("nothing was run: this machine keeps {files} large outputs ({held} bytes) waiting to be read, too many to keep {most} bytes more. Retry in a few minutes, {SMALLER}"));
    }
    if free < u128::from(most) {
        return Err(format!("nothing was run: this machine's disk has {free} bytes free, and its output may take {most}. Free some, {SMALLER}"));
    }
    Ok(())
}

/// Whether one more of `size` bytes would pass the bounds, `files` of `held`
/// bytes kept already.
fn full(files: usize, held: u64, size: u64) -> bool {
    files >= OUTPUT_SPOOLS_MOST || held.saturating_add(size) > OUTPUT_SPOOLS_TOTAL_BYTES_MOST
}

/// Keeps `bytes`, scrubbed already, and says how the hub reads them. Refused,
/// with nothing left behind, where there is no room or the disk fails.
/// Blocking: never on an async worker.
pub(super) fn keep(data: &Path, bytes: &[u8]) -> Result<OutputSpool, String> {
    let root = data.join(DIR);
    let dir = root.join(OUTPUTS);
    private_dir(&root)?;
    private_dir(&dir)?;
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|err| format!("no random bytes to name it by: {err}"))?;
    let token = hex(&random);
    let path = dir.join(&token);
    let size = bytes.len() as u64;
    let failed = |err: std::io::Error| {
        let _ = std::fs::remove_file(&path);
        format!("it could not be written: {err}")
    };
    let mut file = {
        let _turn = ROOM.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (files, held) = prune(&dir);
        if full(files, held, size) {
            return Err(format!("this machine already keeps {files} large outputs ({held} bytes) waiting to be read: retry in a few minutes"));
        }
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        let file = options.open(&path).map_err(|err| format!("it could not be written: {err}"))?;
        // Its whole size, counted from here by the next to look for room.
        if let Err(err) = file.set_len(size) {
            drop(file);
            return Err(failed(err));
        }
        file
    };
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    written.map_err(failed)?;
    Ok(OutputSpool { token, bytes: size, sha256: hex(&sha2::Sha256::digest(bytes)) })
}

/// A piece of a kept output, or, with `release` and no `length`, the output
/// removed, there or not ([`IntegrationOp::ReadOutputPiece`]). Blocking.
///
/// [`IntegrationOp::ReadOutputPiece`]: pill_proto::integrations_exec::IntegrationOp::ReadOutputPiece
pub(super) fn piece(data: &Path, token: &str, offset: u64, length: u64, release: bool) -> Result<IntegrationResult, String> {
    if !output_spool_token_check(token) {
        return Err("that names no output kept on this machine".into());
    }
    let dir = folder(data).map_err(|_| "this machine's folder of kept outputs is not a folder of its own".to_owned())?;
    if release && length == 0 {
        if let Some(dir) = dir {
            forget(&dir.join(token))?;
        }
        return Ok(IntegrationResult::OutputPiece { offset: 0, size: 0, base64: String::new() });
    }
    let Some(dir) = dir else { return Err(GONE.into()) };
    prune(&dir);
    piece_at(&dir.join(token), offset, length, release)
}

/// [`piece`] of the output at `path`, those past their time looked for
/// already: one whose time came up since is removed here, never read.
pub(super) fn piece_at(path: &Path, offset: u64, length: u64, release: bool) -> Result<IntegrationResult, String> {
    if !plain_file(path)? {
        return Err(GONE.into());
    }
    let unread = |err: std::io::Error| format!("that output could not be read: {err}");
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let mut file = match options.open(path) {
        // Removed since it was looked at.
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Err(GONE.into()),
        opened => opened.map_err(unread)?,
    };
    let meta = file.metadata().map_err(unread)?;
    if !meta.is_file() {
        return Err(GONE.into());
    }
    // Its time came up since they were looked through.
    if expired(&meta) {
        drop(file);
        forget(path)?;
        return Err(GONE.into());
    }
    let size = meta.len();
    if offset > size {
        drop(file);
        if release {
            forget(path)?;
        }
        return Err(format!("that output holds {size} bytes: nothing starts at {offset}"));
    }
    let want = length.min(EXEC_OUTPUT_PIECE_MOST).min(size - offset);
    let mut bytes = vec![0u8; want as usize];
    file.seek(SeekFrom::Start(offset)).and_then(|_| file.read_exact(&mut bytes)).map_err(unread)?;
    drop(file);
    if release {
        forget(path)?;
    }
    Ok(IntegrationResult::OutputPiece { offset, size, base64: base64::engine::general_purpose::STANDARD.encode(&bytes) })
}

/// Outputs past their time removed once this one's is up, for a hub that
/// never came back for it.
pub(super) fn expire_later(data: &Path) {
    let data = data.to_path_buf();
    tokio::spawn(async move {
        tokio::time::sleep(OUTPUT_SPOOL_TTL + Duration::from_secs(1)).await;
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(Some(dir)) = folder(&data) {
                prune(&dir);
            }
        })
        .await;
    });
}

/// How many outputs are kept and not read to their end: each until the hub
/// has it removed, or its time is up. Only looks: nothing is removed.
pub(super) fn unread_count(data: &Path) -> usize {
    let Ok(Some(dir)) = folder(data) else { return 0 };
    entries(&dir).iter().filter(|path| std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file() && !expired(&meta))).count()
}

/// Removes every output a crash left in `<data>/integrations/outputs`: run
/// at the node's start, before any could be waited for. Never follows a
/// link: one is unlinked, and a folder that is one is left as it is. Never
/// fatal: what cannot be removed is logged and left. Says how many were
/// removed.
pub fn sweep_orphaned_outputs(data: &Path) -> usize {
    let Ok(Some(dir)) = folder(data) else { return 0 };
    let mut removed = 0;
    for path in entries(&dir) {
        let gone = match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&path),
            Ok(_) => std::fs::remove_file(&path),
            Err(err) => Err(err),
        };
        match gone {
            Ok(()) => removed += 1,
            Err(err) => tracing::warn!("a run's output left behind could not be removed: {err}"),
        }
    }
    removed
}

/// The folder outputs are kept in, where there is one: refused where it, or
/// the integrations folder above it, is a link or no folder.
fn folder(data: &Path) -> Result<Option<PathBuf>, String> {
    let root = data.join(DIR);
    let dir = root.join(OUTPUTS);
    Ok((private_dir_there(&root)? && private_dir_there(&dir)?).then_some(dir))
}

/// Removes the outputs past their time, and says how many are left and how
/// many bytes they hold: one another caller removed first is not left. Only
/// plain files, never what a link names.
fn prune(dir: &Path) -> (usize, u64) {
    let (mut files, mut held) = (0usize, 0u64);
    for path in entries(dir) {
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        if !meta.is_file() || (expired(&meta) && forget(&path).is_ok()) {
            continue;
        }
        files += 1;
        held = held.saturating_add(meta.len());
    }
    (files, held)
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).map(|entries| entries.flatten().map(|entry| entry.path()).collect()).unwrap_or_default()
}

/// Whether a file was written longer ago than [`OUTPUT_SPOOL_TTL`]. One
/// from the future (the clock was set back) is not.
fn expired(meta: &std::fs::Metadata) -> bool {
    meta.modified().ok().and_then(|at| at.elapsed().ok()).is_some_and(|age| age > OUTPUT_SPOOL_TTL)
}

/// Whether a plain file is at `path`: none is `false`, anything else there
/// (a link, a folder) is refused.
fn plain_file(path: &Path) -> Result<bool, String> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(true),
        Ok(_) => Err("that output is not a file of this machine's own".into()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(format!("that output could not be looked at: {err}")),
    }
}

/// Removes one output; one gone already is no failure. Tried again on
/// Windows, where one that another caller is removing is refused (access
/// denied) until it is gone, and one that is open may be.
fn forget(path: &Path) -> Result<(), String> {
    if cfg!(windows) { tried(|| forget_now(path)) } else { forget_now(path) }
}

fn forget_now(path: &Path) -> Result<(), String> {
    if !plain_file(path)? {
        return Ok(());
    }
    match std::fs::remove_file(path) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(format!("that output could not be removed: {err}")),
        _ => Ok(()),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Room is for all a run may write, within the bounds and on the disk.
    #[test]
    fn room_is_for_all_a_run_may_write() {
        let most = 64 << 20;
        assert!(room(0, 0, u128::MAX, most).is_ok());
        assert!(room(OUTPUT_SPOOLS_MOST - 1, OUTPUT_SPOOLS_TOTAL_BYTES_MOST - most, u128::from(most), most).is_ok(), "to the last byte");
        for (files, held, free, said) in [
            (OUTPUT_SPOOLS_MOST, 0, u128::MAX, "waiting to be read"),
            (4, OUTPUT_SPOOLS_TOTAL_BYTES_MOST - most + 1, u128::MAX, "waiting to be read"),
            (0, 0, u128::from(most) - 1, "disk has"),
        ] {
            let why = room(files, held, free, most).unwrap_err();
            assert!(why.starts_with("nothing was run: ") && why.contains(said) && why.contains("`output_kb` 8192"), "{why}");
        }
    }

    /// Callers that look at once race to remove the same outputs past their
    /// time: one that another removed first is not counted as kept.
    #[test]
    fn outputs_removed_by_another_at_once_are_not_counted() {
        let dir = std::env::temp_dir().join(format!("pill-int-prune-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let old = std::time::SystemTime::now() - OUTPUT_SPOOL_TTL - Duration::from_secs(5);
        std::fs::write(dir.join("kept"), b"new").unwrap();
        for _ in 0..50 {
            for n in 0..OUTPUT_SPOOLS_MOST {
                let file = std::fs::File::create(dir.join(format!("old-{n}"))).unwrap();
                file.set_len(8).unwrap();
                file.set_modified(old).unwrap();
            }
            let together = std::sync::Barrier::new(8);
            let look = || {
                together.wait();
                prune(&dir)
            };
            let seen: Vec<(usize, u64)> = std::thread::scope(|scope| {
                let looking: Vec<_> = (0..8).map(|_| scope.spawn(look)).collect();
                looking.into_iter().map(|one| one.join().unwrap()).collect()
            });
            assert!(seen.iter().all(|left| *left == (1, 3)), "{seen:?}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// One past its time that Windows will not remove, as another program has
    /// it open, is still there and still counted, until it is let go.
    #[cfg(windows)]
    #[test]
    fn an_output_that_cannot_be_removed_is_still_counted() {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        let dir = std::env::temp_dir().join(format!("pill-int-held-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("old");
        std::fs::write(&file, b"old").unwrap();
        crate::test_files::set_file_modified(&file, std::time::SystemTime::now() - OUTPUT_SPOOL_TTL - Duration::from_secs(5));
        let held = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&file).unwrap();
        assert_eq!(prune(&dir), (1, 3));
        assert!(forget(&file).unwrap_err().contains("could not be removed"));
        drop(held);
        assert_eq!(prune(&dir), (0, 0));
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
