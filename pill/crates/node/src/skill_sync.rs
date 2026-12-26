//! The hub's skills on a node (`architecture/centralized-skills-and-mcp`,
//! Slice 2): fetched into a cache by their content, laid out for each turn
//! in the thread's working folder, and the skill folders the node still
//! holds on its own disk listed for the hub.
//!
//! - **A cache by content.** Each bundle a turn is given
//!   (`StartTurn::skills`) is kept once, in `<data>/skill_cache/sha256-<hex>/`
//!   ([`pill_proto::skill_cache_name`]: no `:` in a folder's name), read
//!   only: its files `0444`, or `0555` when they run. One not there is
//!   fetched from the hub a piece at a time ([`NodeFrame::ReadSkillBlob`],
//!   answered by [`HubFrame::SkillBlobPiece`]), at most
//!   [`SKILL_BLOB_PIECE_MOST`] each, every piece checked against what was
//!   asked and the file's size; every file checked against its hash, the
//!   bundle against its hash and its paths against
//!   [`pill_proto::resolved_skill_check`] (plain relative NFC paths, no
//!   `..`, `.git`, control character or twin, the caps) before a byte is
//!   fetched. It is written into a folder of its own beside the cache
//!   (unique to this process and call), then moved into place whole: a
//!   reader never sees half a bundle, and two turns fetching the same one
//!   (on one node, at once) fetch it once ([`Cache`]'s lock per bundle).
//!   Each file is kept as soon as it is fetched and checked, by its hash,
//!   in `<data>/skill_cache/blobs/<sha256>` ([`BLOBS`]): a fetch cut off
//!   (a turn's [`LAY_OUT_WITHIN`], a dropped line) goes on from there the
//!   next time, a file shared by two skills (or two versions of one) is
//!   fetched once, and up to [`BLOB_FETCH_AT_ONCE`] files of a bundle are
//!   fetched at once.
//! - **Laid out per turn.** Before each turn, the thread's working folder
//!   gets exactly the skills the turn was given
//!   ([`crate::harness_tools::put_hub_skills`]), in every folder a harness
//!   reads a thread's skills from; what was laid out before and is not
//!   given now is taken away, and what the node linked of its own skills
//!   before the hub kept them is taken away too
//!   ([`crate::harness_tools::clear_project_skills`]).
//! - **A node's own folders, listed.** [`detect`] reads the skill folders
//!   a person or an older node left on this machine (each harness's own,
//!   the node's homes and its `skills/`), never changing them and never
//!   following a link out of a skill's folder, bounded in depth, entries and
//!   bytes, for `node.detect_local_skills`.

use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pill_proto::wire::{HubFrame, NodeFrame};
use pill_proto::{resolved_skill_check, sha256_hex, skill_cache_name, LocalSkillDetected, ReadSkillBlob, ResolvedSkill, SkillBlobPiece, SkillFileEntry, SKILL_BLOB_PIECE_MOST, SKILL_MD};
use tokio::sync::oneshot;

use crate::node::Node;

/// The node's cache of the hub's skills, in its folder.
pub const SKILL_CACHE: &str = "skill_cache";
/// How long the hub has to answer for one piece.
pub const PIECE_WITHIN: Duration = Duration::from_secs(20);
/// How often one piece is asked for before the bundle is given up.
const PIECE_TRIES: u32 = 4;
/// How long the hub, busy, is given before a piece is asked for again.
const BUSY_WAIT: Duration = Duration::from_millis(250);
/// How long fetching one bundle may take.
pub const BUNDLE_WITHIN: Duration = Duration::from_secs(180);
/// A bundle no turn used for this long is let go from the cache.
pub const CACHE_KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// The most bytes the cache keeps: past them, the bundles used longest ago
/// go first (none a fetch holds now).
pub const CACHE_MAX_BYTES: u64 = 512 * 1024 * 1024;
/// How long a stage a fetch left (one that stopped part way) is kept.
pub const STAGE_KEPT: Duration = Duration::from_secs(10 * 60);
/// How often the cache is swept with nothing fetched.
const SWEEP_EVERY: Duration = Duration::from_secs(60 * 60);
/// How long laying out one turn's skills may wait on the hub, all of them
/// together: past it, those not fetched yet are left out of that turn.
pub const LAY_OUT_WITHIN: Duration = Duration::from_secs(30);
/// How many bundles one turn fetches at once.
pub const FETCH_AT_ONCE: usize = 4;
/// The file in a cached bundle's folder that names its hash, and whose age
/// is the last time a turn used it.
const CACHE_MARK: &str = ".pill-bundle";
/// What a bundle being fetched is named in the cache until it is whole.
const CACHE_STAGE: &str = ".stage-";
/// The folder of the cache that keeps each file fetched and checked, by
/// its hash, until the bundles it is in are put together.
pub const BLOBS: &str = "blobs";
/// What a file being written into [`BLOBS`] is named until it is whole.
const BLOB_STAGE: &str = ".tmp-";
/// How many files of one bundle are fetched at once (the hub reads at
/// most four for a node at once, and holds sixteen waiting).
pub const BLOB_FETCH_AT_ONCE: usize = 4;
/// How many pieces this node asks the hub for at once, every turn's
/// fetches together: well under what the hub holds waiting for a node
/// (sixteen, which its attachments' reads share), so turns fetching at
/// once are never all told the hub is busy.
pub const PIECES_AT_ONCE: usize = 6;
/// The most bytes [`BLOBS`] keeps: past them, the files used longest ago
/// go first.
pub const BLOBS_MAX_BYTES: u64 = 512 * 1024 * 1024;

// ----------------------------------------------------- pieces from the hub

/// Reads of the hub's skills' files waiting for their piece, by the read's id.
#[derive(Default)]
pub struct Waiting {
    open: Mutex<HashMap<String, oneshot::Sender<SkillBlobPiece>>>,
}

impl Waiting {
    fn open(&self) -> std::sync::MutexGuard<'_, HashMap<String, oneshot::Sender<SkillBlobPiece>>> {
        self.open.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A piece from the hub, to the read that waits for it. Whether one did:
    /// a piece nobody waits for (it came too late) is dropped.
    pub fn answered(&self, piece: SkillBlobPiece) -> bool {
        match self.open().remove(&piece.id) {
            Some(to) => to.send(piece).is_ok(),
            None => false,
        }
    }

    /// How many reads wait.
    pub fn len(&self) -> usize {
        self.open().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Takes the read off the waiting list however it ends.
struct Wait<'a> {
    waiting: &'a Waiting,
    id: String,
}

impl Drop for Wait<'_> {
    fn drop(&mut self) {
        self.waiting.open().remove(&self.id);
    }
}

/// One piece asked of the hub through the node's line, waited for at most
/// [`PIECE_WITHIN`].
pub async fn ask_hub(node: &Node, req: ReadSkillBlob) -> Result<SkillBlobPiece, String> {
    // No hub now: said at once, never waited for.
    if !node.link.connected() {
        return Err("the hub is not connected".into());
    }
    let (to, from) = oneshot::channel();
    node.pending_skill_blobs.open().insert(req.id.clone(), to);
    let _wait = Wait { waiting: &node.pending_skill_blobs, id: req.id.clone() };
    node.link.send(NodeFrame::ReadSkillBlob(req));
    match tokio::time::timeout(PIECE_WITHIN, from).await {
        Ok(Ok(piece)) => Ok(piece),
        Ok(Err(_)) => Err("the hub did not answer: it went away".into()),
        Err(_) => Err(format!("the hub did not answer within {} s", PIECE_WITHIN.as_secs())),
    }
}

/// A frame from the hub this module takes as it comes, never behind a
/// thread's line: a piece, to the read that waits; an order to list the
/// node's own skill folders, read off the line. Whether it was one.
pub fn take(node: &Arc<Node>, frame: &HubFrame) -> bool {
    match frame {
        HubFrame::SkillBlobPiece(piece) => {
            node.pending_skill_blobs.answered(piece.clone());
            true
        }
        HubFrame::DetectLocalSkills(order) => {
            let (node, id) = (node.clone(), order.id.clone());
            tokio::spawn(async move {
                let (paths, settings) = (node.shared.config.paths(), node.shared.settings());
                let found = tokio::task::spawn_blocking(move || detect(&paths, &settings)).await;
                let answer = match found {
                    Ok(skills) => pill_proto::LocalSkillsDetected { id, skills, error: None },
                    Err(err) => pill_proto::LocalSkillsDetected { id, skills: Vec::new(), error: Some(format!("the node's skill folders could not be read: {err}")) },
                };
                node.link.send(NodeFrame::LocalSkillsDetected(answer));
            });
            true
        }
        _ => false,
    }
}

// ---------------------------------------------------------------- the cache

/// The node's cache of the hub's skills ([`SKILL_CACHE`]), and a lock per
/// bundle so turns fetching the same one at once fetch it once.
pub struct Cache {
    root: PathBuf,
    locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    swept: Mutex<Option<std::time::Instant>>,
    /// The pieces asked of the hub at once, by every fetch of this node
    /// ([`PIECES_AT_ONCE`]).
    pieces: tokio::sync::Semaphore,
}

impl Cache {
    pub fn new(root: PathBuf) -> Cache {
        Cache { root, locks: Mutex::default(), swept: Mutex::default(), pieces: tokio::sync::Semaphore::new(PIECES_AT_ONCE) }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn lock_of(&self, name: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self.locks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // A bundle no fetch holds any more is forgotten.
        locks.retain(|_, lock| Arc::strong_count(lock) > 1);
        locks.entry(name.to_owned()).or_default().clone()
    }

    /// The folder `skill`'s bundle is kept in, fetched first when it is not
    /// there whole (through `fetch`, one piece at a time), within
    /// [`BUNDLE_WITHIN`]. Refused before a byte is fetched when the skill is
    /// not one a node may lay out ([`resolved_skill_check`]).
    pub async fn ensure<F, Fut>(&self, skill: &ResolvedSkill, fetch: F) -> Result<PathBuf, String>
    where
        F: Fn(ReadSkillBlob) -> Fut,
        Fut: Future<Output = Result<SkillBlobPiece, String>>,
    {
        self.ensure_fetched(skill, fetch).await.map(|(dir, _)| dir)
    }

    /// [`Cache::ensure`], and whether the bundle was fetched from the hub
    /// now (not found whole in the cache).
    pub async fn ensure_fetched<F, Fut>(&self, skill: &ResolvedSkill, fetch: F) -> Result<(PathBuf, bool), String>
    where
        F: Fn(ReadSkillBlob) -> Fut,
        Fut: Future<Output = Result<SkillBlobPiece, String>>,
    {
        resolved_skill_check(skill)?;
        let name = skill_cache_name(&skill.bundle_hash).ok_or("its bundle hash is no SHA-256")?;
        let dir = self.root.join(&name);
        let lock = self.lock_of(&name);
        let _one = lock.lock().await;
        let (check, files) = (dir.clone(), skill.files.clone());
        let hash = skill.bundle_hash.clone();
        if tokio::task::spawn_blocking(move || cached_whole(&check, &hash, &files)).await.unwrap_or(false) {
            return Ok((dir, false));
        }
        let blobs = self.root.join(BLOBS);
        let fetched = tokio::time::timeout(BUNDLE_WITHIN, fetch_all(skill, &fetch, &blobs, &self.pieces)).await.map_err(|_| format!("its files did not all come within {} s", BUNDLE_WITHIN.as_secs()))??;
        let (root, skill) = (self.root.clone(), skill.clone());
        tokio::task::spawn_blocking(move || put_bundle(&root, &name, &skill, &blobs)).await.map_err(|err| err.to_string())??;
        Ok((dir, fetched > 0))
    }

    /// Whether [`Cache::sweep`] would look now, not swept in the last hour.
    fn sweep_due(&self) -> bool {
        self.swept.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_none_or(|at| at.elapsed() >= SWEEP_EVERY)
    }

    /// Lets go of the bundles no turn used for [`CACHE_KEPT`], of stages a
    /// fetch left more than [`STAGE_KEPT`] ago, and of the bundles used
    /// longest ago while the cache holds more than [`CACHE_MAX_BYTES`]: at
    /// most once an hour, or at once with `now` (a bundle was fetched).
    /// Never one a fetch holds. Blocking.
    pub fn sweep(&self, now: bool) {
        {
            let mut swept = self.swept.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !now && swept.is_some_and(|at| at.elapsed() < SWEEP_EVERY) {
                return;
            }
            *swept = Some(std::time::Instant::now());
        }
        let held: BTreeSet<String> = self.locks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().filter(|(_, lock)| Arc::strong_count(lock) > 1).map(|(name, _)| name.clone()).collect();
        sweep_cache(&self.root, CACHE_KEPT, STAGE_KEPT, CACHE_MAX_BYTES, &held);
        sweep_blobs(&self.root.join(BLOBS), CACHE_KEPT, STAGE_KEPT, BLOBS_MAX_BYTES);
    }
}

/// Whether `dir` holds the bundle `hash` names whole: its mark names that
/// hash, and each file is a file of its own of its size (the cache is the
/// node's own, written only here: its bytes were checked as it was
/// written, and are checked again as they are laid out). A bundle found
/// whole is made young again.
fn cached_whole(dir: &Path, hash: &str, files: &[SkillFileEntry]) -> bool {
    let mark = dir.join(CACHE_MARK);
    if !std::fs::read_to_string(&mark).is_ok_and(|said| said.trim() == hash) {
        return false;
    }
    let whole = files.iter().all(|file| std::fs::symlink_metadata(dir.join(&file.path)).is_ok_and(|meta| meta.file_type().is_file() && meta.len() == file.size));
    if whole {
        let _ = std::fs::File::options().write(true).open(&mark).and_then(|file| file.set_modified(std::time::SystemTime::now()));
    }
    whole
}

/// Every file of `skill` kept whole in `blobs` ([`BLOBS`]), by its hash:
/// one there already (a real file of its size) is not fetched again; the
/// others are fetched, up to [`BLOB_FETCH_AT_ONCE`] at once, each piece
/// what was asked (its hash, its offset, at most [`SKILL_BLOB_PIECE_MOST`],
/// the file's size), the hub asked again while busy, each file checked
/// against its size and hash and kept as soon as it is (so a fetch cut off
/// goes on from there). A file named twice by its hash is fetched once.
/// How many were fetched now.
async fn fetch_all<F, Fut>(skill: &ResolvedSkill, fetch: &F, blobs: &Path, pieces: &tokio::sync::Semaphore) -> Result<usize, String>
where
    F: Fn(ReadSkillBlob) -> Fut,
    Fut: Future<Output = Result<SkillBlobPiece, String>>,
{
    use futures::StreamExt;
    let mut seen = BTreeSet::new();
    let unique: Vec<SkillFileEntry> = skill.files.iter().filter(|file| seen.insert(file.sha256.clone())).cloned().collect();
    let (dir, wanted) = (blobs.to_path_buf(), unique.clone());
    // A file kept already is made young again at once: a sweep meanwhile
    // (another turn's) never lets it go before the bundle is put together.
    let kept: BTreeSet<String> = tokio::task::spawn_blocking(move || {
        wanted
            .iter()
            .filter(|file| blob_kept(&dir, file))
            .inspect(|file| {
                let _ = pill_platform::sealed_root::open_no_follow(std::fs::File::options().write(true), &dir.join(&file.sha256), false).and_then(|kept| kept.set_modified(std::time::SystemTime::now()));
            })
            .map(|file| file.sha256.clone())
            .collect()
    })
    .await
    .map_err(|err| err.to_string())?;
    let missing: Vec<SkillFileEntry> = unique.into_iter().filter(|file| !kept.contains(&file.sha256)).collect();
    let count = missing.len();
    let mut fetching = futures::stream::iter(missing)
        .map(|file| async move {
            let bytes = fetch_file(skill, &file, fetch, pieces).await?;
            let (dir, sha) = (blobs.to_path_buf(), file.sha256.clone());
            tokio::task::spawn_blocking(move || put_blob(&dir, &sha, &bytes)).await.map_err(|err| err.to_string())?.map_err(|why| format!("`{}`: {why}", file.path))
        })
        .buffer_unordered(BLOB_FETCH_AT_ONCE);
    // The first file that cannot be fetched ends the rest; what came whole
    // before it is kept.
    while let Some(done) = fetching.next().await {
        done?;
    }
    Ok(count)
}

/// One file of `skill`, fetched whole a piece at a time and checked against
/// its size and hash.
async fn fetch_file<F, Fut>(skill: &ResolvedSkill, file: &SkillFileEntry, fetch: &F, pieces: &tokio::sync::Semaphore) -> Result<Vec<u8>, String>
where
    F: Fn(ReadSkillBlob) -> Fut,
    Fut: Future<Output = Result<SkillBlobPiece, String>>,
{
    let mut bytes: Vec<u8> = Vec::with_capacity(usize::try_from(file.size).unwrap_or(0));
    loop {
        let offset = bytes.len() as u64;
        if offset >= file.size {
            break;
        }
        let req = ReadSkillBlob { id: format!("skill:{}:{}", skill.id, uniq()), sha256: file.sha256.clone(), offset, length: SKILL_BLOB_PIECE_MOST.min(file.size - offset) };
        let piece = {
            let _one = pieces.acquire().await.map_err(|err| err.to_string())?;
            piece_of(fetch, req.clone()).await.map_err(|why| format!("`{}`: {why}", file.path))?
        };
        let data = checked_piece(&req, &piece, file.size).map_err(|why| format!("`{}`: {why}", file.path))?;
        bytes.extend_from_slice(&data);
    }
    if bytes.len() as u64 != file.size || sha256_hex(&bytes) != file.sha256 {
        return Err(format!("`{}` came from the hub as other bytes than the skill names", file.path));
    }
    Ok(bytes)
}

/// Whether `blobs` keeps `file` whole by what it is: a file of its own
/// (never a link) of its size, named by its hash. Its bytes are checked
/// against the hash as the bundle is put together ([`put_bundle`]).
fn blob_kept(blobs: &Path, file: &SkillFileEntry) -> bool {
    pill_proto::sha256_hex_ok(&file.sha256) && std::fs::symlink_metadata(blobs.join(&file.sha256)).is_ok_and(|meta| meta.file_type().is_file() && meta.len() == file.size)
}

/// Keeps `bytes` (checked already) as `blobs/<sha>`: written beside it under
/// a name of its own (`0600`, never through a link), then moved onto it.
/// Nothing is left on an error. Blocking.
fn put_blob(blobs: &Path, sha: &str, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    if !pill_proto::sha256_hex_ok(sha) {
        return Err("no SHA-256 to keep it by".into());
    }
    pill_platform::sealed_root::create_dir_all_mode(blobs, 0o700).map_err(|err| format!("the cache's files could not be kept: {err}"))?;
    let temp = blobs.join(format!("{BLOB_STAGE}{sha}.{}.{}", std::process::id(), uniq()));
    let written = (|| -> std::io::Result<()> {
        let mut out = pill_platform::sealed_root::create_new_no_follow(&temp, 0o600)?;
        out.write_all(bytes)?;
        out.sync_all()?;
        drop(out);
        std::fs::rename(&temp, blobs.join(sha))
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written.map_err(|err| format!("it could not be kept: {err}"))
}

/// A number no other read of this process takes.
fn uniq() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// One piece, asked again while the hub says it is busy or does not
/// answer, at most [`PIECE_TRIES`] times.
async fn piece_of<F, Fut>(fetch: &F, req: ReadSkillBlob) -> Result<SkillBlobPiece, String>
where
    F: Fn(ReadSkillBlob) -> Fut,
    Fut: Future<Output = Result<SkillBlobPiece, String>>,
{
    let mut last = String::new();
    for _ in 0..PIECE_TRIES {
        match fetch(req.clone()).await {
            Ok(piece) if piece.busy => {
                last = piece.error.unwrap_or_else(|| "the hub is busy".into());
                tokio::time::sleep(BUSY_WAIT).await;
            }
            Ok(piece) => return Ok(piece),
            Err(why) => last = why,
        }
    }
    Err(last)
}

/// The bytes of `piece`, when it answers `req` as asked: no error, its
/// hash and offset `req`'s, the file's size `size`, its length what it
/// holds, at most [`SKILL_BLOB_PIECE_MOST`] and not past the end, and some
/// bytes while there are more.
fn checked_piece(req: &ReadSkillBlob, piece: &SkillBlobPiece, size: u64) -> Result<Vec<u8>, String> {
    if let Some(why) = &piece.error {
        return Err(why.clone());
    }
    if piece.sha256 != req.sha256 || piece.offset != req.offset || piece.size != size {
        return Err("the hub answered for another file or place in it".into());
    }
    if piece.length > SKILL_BLOB_PIECE_MOST || piece.length > req.length.max(1) || req.offset.saturating_add(piece.length) > size || (piece.length == 0 && req.offset < size) {
        return Err("the hub sent a piece of a length not asked".into());
    }
    // Too long to be that piece: not decoded at all.
    if piece.base64.len() as u64 > piece.length.div_ceil(3) * 4 + 4 {
        return Err("the hub sent more than the piece says".into());
    }
    let data = pill_proto::sandbox_tunnel::b64_decode(&piece.base64).map_err(|_| "the hub sent a piece that is not base64".to_owned())?;
    if data.len() as u64 != piece.length {
        return Err("the hub sent a piece of another length than it says".into());
    }
    Ok(data)
}

/// Writes `skill`'s files, from what `blobs` keeps of them by hash
/// ([`fetch_all`]), into a folder of its own beside the cache, read only
/// and runnable as the bundle says, its mark last, then moves it into
/// place as `name`. Each file is copied from its blob (sharing its blocks
/// where the disk can) and its copy checked against its size and hash: a
/// blob that is not what it names is let go, fetched again for the next
/// turn. One already there whole (put by another node process sharing the
/// folder) is kept. Nothing is left on an error. Blocking.
fn put_bundle(root: &Path, name: &str, skill: &ResolvedSkill, blobs: &Path) -> Result<(), String> {
    std::fs::create_dir_all(root).map_err(|err| format!("the cache could not be made: {err}"))?;
    // The node's alone, as its homes are.
    pill_platform::sealed_root::set_path_mode(root, 0o700).map_err(|err| format!("the cache could not be made the node's alone: {err}"))?;
    let stage = root.join(format!("{CACHE_STAGE}{name}.{}.{}", std::process::id(), uniq()));
    std::fs::create_dir(&stage).map_err(|err| format!("the cache could not be written: {err}"))?;
    let written = (|| -> Result<(), String> {
        for file in &skill.files {
            if !blob_kept(blobs, file) {
                return Err(format!("`{}` was not fetched", file.path));
            }
            let blob = blobs.join(&file.sha256);
            let to = stage.join(&file.path);
            if let Some(up) = to.parent() {
                std::fs::create_dir_all(up).map_err(|err| format!("`{}`: {err}", file.path))?;
            }
            std::fs::copy(&blob, &to).map_err(|err| format!("`{}`: {err}", file.path))?;
            let copied = std::fs::read(&to).map_err(|err| format!("`{}`: {err}", file.path))?;
            if copied.len() as u64 != file.size || sha256_hex(&copied) != file.sha256 {
                let _ = std::fs::remove_file(&blob);
                return Err(format!("`{}` kept on this node is not the file the skill names: it is fetched again", file.path));
            }
            // Used now: the last to go from the node's files.
            let _ = std::fs::File::options().write(true).open(&blob).and_then(|kept| kept.set_modified(std::time::SystemTime::now()));
            let mode = if file.executable { 0o555 } else { 0o444 };
            pill_platform::sealed_root::set_path_mode(&to, mode).map_err(|err| format!("`{}`: {err}", file.path))?;
        }
        std::fs::write(stage.join(CACHE_MARK), format!("{}\n", skill.bundle_hash)).map_err(|err| format!("its mark: {err}"))?;
        let at = root.join(name);
        match std::fs::rename(&stage, &at) {
            Ok(()) => Ok(()),
            // Put there meanwhile, whole: kept. Else (a bundle left half
            // there by a node before this one) it goes, and this one takes
            // its place.
            Err(_) if cached_whole(&at, &skill.bundle_hash, &skill.files) => {
                let _ = std::fs::remove_dir_all(&stage);
                Ok(())
            }
            Err(_) => {
                std::fs::remove_dir_all(&at).map_err(|err| format!("an old bundle there could not be taken away: {err}"))?;
                std::fs::rename(&stage, &at).map_err(|err| format!("it could not be moved into place: {err}"))
            }
        }
    })();
    if written.is_err() {
        let _ = std::fs::remove_dir_all(&stage);
    }
    written
}

/// The bytes of the files in a bundle's folder, links not followed, at
/// most as deep and as many as a bundle holds.
fn bundle_bytes(dir: &Path, depth: usize) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .take(pill_proto::SKILL_FILES_MOST * 4)
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_file() => entry.metadata().map(|meta| meta.len()).unwrap_or(0),
            Ok(kind) if kind.is_dir() && depth > 0 => bundle_bytes(&entry.path(), depth - 1),
            _ => 0,
        })
        .sum()
}

/// Lets go, in `root`, of the bundles whose mark is older than `kept` and
/// of stages older than `stage_kept`, then of the bundles used longest ago
/// while all of them hold more than `most` bytes; never one `held` by a
/// fetch now. Anything not ours is left.
fn sweep_cache(root: &Path, kept: Duration, stage_kept: Duration, most: u64, held: &BTreeSet<String>) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    let age = |at: &Path| std::fs::symlink_metadata(at).and_then(|meta| meta.modified()).ok().and_then(|at| at.elapsed().ok());
    let mut bundles: Vec<(Duration, u64, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let stage = name.starts_with(CACHE_STAGE);
        let bundle = name.strip_prefix("sha256-").is_some_and(pill_proto::sha256_hex_ok);
        if !(stage || bundle) || held.iter().any(|held| name == *held || (stage && name.contains(held.as_str()))) {
            continue;
        }
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        if stage {
            if age(&entry.path()).is_none_or(|age| age >= stage_kept) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
            continue;
        }
        let used = age(&entry.path().join(CACHE_MARK));
        if used.is_none_or(|age| age >= kept) {
            let _ = std::fs::remove_dir_all(entry.path());
            continue;
        }
        bundles.push((used.unwrap_or_default(), bundle_bytes(&entry.path(), 32), entry.path()));
    }
    let mut total: u64 = bundles.iter().map(|(_, bytes, _)| bytes).sum();
    // Used longest ago first.
    bundles.sort_by_key(|bundle| std::cmp::Reverse(bundle.0));
    for (_, bytes, at) in bundles {
        if total <= most {
            break;
        }
        if std::fs::remove_dir_all(&at).is_ok() {
            total = total.saturating_sub(bytes);
        }
    }
}

/// Lets go, in `blobs` ([`BLOBS`]), of the files not used for `kept`, of
/// files left half written more than `stage_kept` ago, then of the files
/// used longest ago while all of them hold more than `most` bytes: never
/// one used within `stage_kept` (a fetch may be putting its bundle
/// together). Anything not ours is left.
fn sweep_blobs(blobs: &Path, kept: Duration, stage_kept: Duration, most: u64) {
    let Ok(entries) = std::fs::read_dir(blobs) else { return };
    let mut files: Vec<(Duration, u64, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let stage = name.starts_with(BLOB_STAGE);
        if !(stage || pill_proto::sha256_hex_ok(&name)) {
            continue;
        }
        let Ok(meta) = entry.path().symlink_metadata() else { continue };
        if !meta.file_type().is_file() {
            continue;
        }
        let age = meta.modified().ok().and_then(|at| at.elapsed().ok()).unwrap_or(Duration::MAX);
        if (stage && age >= stage_kept) || (!stage && age >= kept) {
            let _ = std::fs::remove_file(entry.path());
            continue;
        }
        if !stage {
            files.push((age, meta.len(), entry.path()));
        }
    }
    let mut total: u64 = files.iter().map(|(_, bytes, _)| bytes).sum();
    // Used longest ago first.
    files.sort_by_key(|file| std::cmp::Reverse(file.0));
    for (age, bytes, at) in files {
        if total <= most || age < stage_kept {
            break;
        }
        if std::fs::remove_file(&at).is_ok() {
            total = total.saturating_sub(bytes);
        }
    }
}

// ------------------------------------------------------------ per turn

/// What laying out a turn's skills came to ([`lay_out`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayOutResult {
    /// Whether what is laid out for the thread changed: a harness process
    /// started before then lists other skills.
    pub changed: bool,
}

/// Where a thread's skills go: its working folder, when that is its alone
/// (a folder the node made for it, or a cloud sandbox's workspace of a
/// thread no other started); else its own folder of them
/// ([`crate::harness_tools::HUB_SKILLS_OWN`]), never the shared one: a
/// member's checkout, the folder of the thread that started it.
pub fn shares_folder(paths: &crate::harness_tools::Paths, row: &crate::store::ThreadRow, sandbox_server: bool) -> bool {
    if sandbox_server {
        return row.parent.is_some();
    }
    !crate::harness_tools::owned_by(paths, Path::new(&row.folder), &[row.thread.as_str()])
}

/// The hub's skills a turn is given, laid out for its thread before it
/// runs. Each is fetched into the cache if it is not there, up to
/// [`FETCH_AT_ONCE`] at a time and all within [`LAY_OUT_WITHIN`] (one that
/// cannot be is left out of the turn and said; a copy laid out before that
/// is still as it should be is kept). Then exactly those are laid out in
/// the running harness's folder of skills ([`crate::harness_tools::put_hub_skills`]):
/// in the thread's working folder when it is its alone, else in its own
/// folder of them ([`shares_folder`]), where its harness is pointed
/// ([`crate::harness_tools::hub_skills_env`]). What was laid out before
/// and is not given now is taken away; once the hub gives turns their
/// skills, so is what the node linked of its own skills before. Never stops
/// the turn.
///
/// A turn given none, with none left to take away ([`nothing_to_lay_out`]),
/// is done at once: the disk is looked at, nothing is locked or waited for.
pub async fn lay_out(node: &Arc<Node>, row: &crate::store::ThreadRow, skills: &[ResolvedSkill]) -> LayOutResult {
    use futures::StreamExt;
    if skills.is_empty() && nothing_to_lay_out(row, &node.shared.settings(), &node.shared.config.paths(), node.shared.is_sandbox_server(), node.shared.hub_skills()) {
        // The cache is still swept in its time, the turn not waiting on it.
        if node.skill_cache.sweep_due() {
            let node = node.clone();
            tokio::task::spawn_blocking(move || node.skill_cache.sweep(false));
        }
        return LayOutResult::default();
    }
    let deadline = tokio::time::Instant::now() + LAY_OUT_WITHIN;
    let got: Vec<((ResolvedSkill, Option<PathBuf>), bool)> = futures::stream::iter(skills.iter().cloned())
        .map(|skill| async move {
            match tokio::time::timeout_at(deadline, node.skill_cache.ensure_fetched(&skill, |req| ask_hub(node, req))).await {
                Ok(Ok((dir, fetched))) => ((skill, Some(dir)), fetched),
                Ok(Err(why)) => {
                    tracing::warn!(thread = %row.thread, skill = %skill.slug, "a skill the hub gave the turn could not be fetched: {why}");
                    ((skill, None), false)
                }
                Err(_) => {
                    tracing::warn!(thread = %row.thread, skill = %skill.slug, "a skill the hub gave the turn was not fetched within {} s", LAY_OUT_WITHIN.as_secs());
                    ((skill, None), false)
                }
            }
        })
        .buffered(FETCH_AT_ONCE)
        .collect()
        .await;
    // Only a bundle fetched from the hub now has the cache swept at once.
    let fetched_any = got.iter().any(|(_, fetched)| *fetched);
    let fetched: Vec<(ResolvedSkill, Option<PathBuf>)> = got.into_iter().map(|(given, _)| given).collect();
    let (paths, settings) = (node.shared.config.paths(), node.shared.settings());
    let (sandbox_server, hub_skills) = (node.shared.is_sandbox_server(), node.shared.hub_skills());
    // The thread's Antigravity sessions, whose brains alone go back from
    // a home of its own the node made, should that go: read only when the
    // thread has such a folder.
    let sessions = if crate::harness_tools::thread_own(&paths, row.thread.as_str()).join(crate::harness_tools::HUB_OVERLAYS).symlink_metadata().is_ok() {
        antigravity_sessions(node, &row.thread)
    } else {
        Some(Vec::new())
    };
    let (row, cache) = (row.clone(), node.clone());
    let laid = tokio::task::spawn_blocking(move || lay_out_on_disk(&fetched, fetched_any, &row, &settings, &paths, sandbox_server, hub_skills, &cache.skill_cache, sessions.as_deref())).await;
    match laid {
        Ok(result) => result,
        Err(err) => {
            tracing::warn!("the hub's skills were not laid out for the turn: {err}");
            LayOutResult::default()
        }
    }
}

/// Whether a turn of `row` given no skill has nothing to do on the disk:
/// its working folder is its alone, and none laid out or linked before is
/// left in any place they may be ([`crate::harness_tools::no_skills_left`]).
/// Looked for anew each turn, so what an earlier turn (or an earlier run of
/// the node) laid out is always taken away. Never of a thread that shares
/// its folder: its own folder of skills is made each turn.
fn nothing_to_lay_out(row: &crate::store::ThreadRow, settings: &pill_proto::wire::Settings, paths: &crate::harness_tools::Paths, sandbox_server: bool, hub_skills: bool) -> bool {
    !shares_folder(paths, row, sandbox_server) && crate::harness_tools::no_skills_left(settings, &row.harness, Path::new(&row.folder), row.thread.as_str(), paths, hub_skills)
}

/// The Antigravity sessions `thread` ran, by their ids. None when they
/// cannot be read (warned of): never taken for none, so a home of the
/// thread's own is then kept, never taken away with brains not handed back.
pub fn antigravity_sessions(node: &Node, thread: &pill_proto::ThreadId) -> Option<Vec<String>> {
    match node.shared.store.sessions_of_thread(thread) {
        Ok(ran) => Some(ran.into_iter().filter(|(harness, _)| pill_proto::api::harness_id(harness) == "antigravity").map(|(_, session)| session).collect()),
        Err(err) => {
            tracing::warn!(thread = %thread, "the thread's Antigravity sessions could not be read: {err}");
            None
        }
    }
}

/// [`lay_out`] on the disk, once its skills are fetched. Blocking.
#[allow(clippy::too_many_arguments)]
fn lay_out_on_disk(
    fetched: &[(ResolvedSkill, Option<PathBuf>)],
    fetched_any: bool,
    row: &crate::store::ThreadRow,
    settings: &pill_proto::wire::Settings,
    paths: &crate::harness_tools::Paths,
    sandbox_server: bool,
    hub_skills: bool,
    cache: &Cache,
    sessions: Option<&[String]>,
) -> LayOutResult {
    use crate::harness_tools::{clear_overlays, hub_skill_dir, hub_skill_dir_apart, hub_skill_dirs, hub_skill_dirs_apart, put_hub_skills, shared_gemini_home, thread_own, HubLayout};
    let thread = row.thread.as_str();
    let folder = Path::new(&row.folder);
    if let Some(table) = crate::settings::for_harness(settings, &row.harness)
        && let Err(why) = crate::harness_tools::clear_legacy_skills(settings, table, Some((folder, std::slice::from_ref(&thread))), paths, hub_skills)
    {
        tracing::warn!(thread = %row.thread, "the node's own skills linked before could not all be taken away: {why}");
    }
    let shares = shares_folder(paths, row, sandbox_server);
    // The folder the node made for the thread: its own folder of skills
    // (`.pill-skills`) and its overlays (`.pill-overlays`) are in it.
    let own = thread_own(paths, thread);
    let (apart, apart_known) = (hub_skill_dir_apart(settings, &row.harness), hub_skill_dirs_apart(settings));
    let mut result = LayOutResult::default();
    let laid = if shares {
        if let Err(err) = std::fs::create_dir_all(own.join(crate::harness_tools::HUB_SKILLS_OWN)) {
            tracing::warn!(thread = %row.thread, at = %own.display(), "the thread's own folder of skills could not be made: {err}");
        }
        let laid = put_hub_skills(&HubLayout { skills: fetched, active: &apart, known: &apart_known, read_only: true, exclude: false }, &own, &[thread], false, paths);
        // Another harness's overlay, the thread having switched: taken away.
        clear_overlays(paths, thread, Some(row.harness.as_str()), shared_gemini_home(settings, paths).as_deref(), sessions);
        laid
    } else {
        // Its own folder of them, from when it shared one: emptied, and its
        // overlays taken away.
        let pruned = put_hub_skills(&HubLayout { skills: &[], active: &apart, known: &apart_known, read_only: true, exclude: false }, &own, &[thread], false, paths);
        result.changed |= pruned.is_ok_and(|pruned| pruned.changed);
        clear_overlays(paths, thread, None, shared_gemini_home(settings, paths).as_deref(), sessions);
        let (active, known) = (hub_skill_dir(settings, &row.harness), hub_skill_dirs(settings));
        put_hub_skills(&HubLayout { skills: fetched, active: &active, known: &known, read_only: false, exclude: true }, folder, &[thread], sandbox_server, paths)
    };
    match laid {
        Ok(laid) => result.changed |= laid.changed,
        Err(why) => tracing::warn!(thread = %row.thread, "the hub's skills were not laid out for the turn: {why}"),
    }
    cache.sweep(fetched_any);
    result
}

// ------------------------------------------------- the node's own folders

/// The most skill folders listed.
pub const DETECT_MOST: usize = 500;
/// The most folders a skill folders' folder is read for.
const DETECT_ENTRIES_MOST: usize = 1024;
/// How deep a skill's folder is walked.
const DETECT_DEPTH: usize = 8;
/// How long the whole look may take: less than the hub waits for it
/// (`pill_hub::skills::DETECT_WAIT`), so it answers with what it found.
pub const DETECT_WITHIN: Duration = Duration::from_secs(20);
/// The most files and folders one skill's walk counts.
const DETECT_WALK_MOST: usize = 4096;

/// The folders skills are kept in on this machine, for [`detect`]: each
/// harness's own in the person's home (only read), the folder of skills
/// each harness's settings name in the node's homes, every home's
/// `skills`, and the node's own `skills/` (the deprecated
/// `node.set_skills`' entries).
fn detect_roots(paths: &crate::harness_tools::Paths, settings: &pill_proto::wire::Settings) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if !paths.real_home.as_os_str().is_empty() {
        for at in [".claude/skills", ".agents/skills", ".gemini/skills", ".codex/skills", ".config/opencode/skills", ".config/opencode/skill", ".pi/agent/skills"] {
            roots.push(paths.real_home.join(at));
        }
    }
    for table in &settings.harnesses {
        if let Some(folder) = table.tools.as_ref().and_then(|tools| tools.skills.as_deref())
            && let Ok(at) = paths.write_target(&table.harness, folder)
        {
            roots.push(at);
        }
    }
    let homes = paths.data.join(crate::harness_tools::HOMES);
    if let Ok(entries) = std::fs::read_dir(&homes) {
        for entry in entries.flatten().take(DETECT_ENTRIES_MOST) {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                roots.push(entry.path().join("skills"));
            }
        }
    }
    roots.push(paths.data.join(crate::harness_tools::SKILLS));
    roots
}

/// A folder's name as a slug: lowercase, any other character than a
/// letter, digit, `-` or `_` as `-`, at most 64 characters, starting with a
/// letter or digit. None when nothing of it is left.
fn slug_of(name: &str) -> Option<String> {
    let lower: String = name.chars().map(|c| c.to_ascii_lowercase()).map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_' { c } else { '-' }).collect();
    let trimmed: String = lower.trim_start_matches(['-', '_']).chars().take(64).collect();
    (!trimmed.is_empty()).then_some(trimmed)
}

/// What a skill's folder holds, walked where it really is, never through
/// a link (one is not counted), at most [`DETECT_DEPTH`] deep and
/// [`DETECT_WALK_MOST`] entries: its files and their bytes, from their
/// sizes alone (nothing is read).
fn walk(dir: &Path, depth: usize, until: std::time::Instant, seen: &mut usize, files: &mut u32, bytes: &mut u64) {
    if depth == 0 || std::time::Instant::now() >= until {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        if *seen >= DETECT_WALK_MOST {
            return;
        }
        *seen += 1;
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            if entry.file_name() != ".git" {
                walk(&entry.path(), depth - 1, until, seen, files, bytes);
            }
        } else if kind.is_file() {
            *files += 1;
            *bytes = bytes.saturating_add(entry.metadata().map(|meta| meta.len()).unwrap_or(0));
        }
    }
}

/// The skill folders on this machine ([`detect_roots`]), read and never
/// changed: each folder (or a link to one, followed once, as the node's
/// own entries and links are) in one of them, with its slug, where it is,
/// its files and bytes and whether it has a `SKILL.md` at its root. Inside
/// a skill's folder no link is followed. The same folder reached twice is
/// listed once. At most [`DETECT_MOST`], each folder of them read for at
/// most [`DETECT_ENTRIES_MOST`]. `already_on_hub` is the hub's to say.
/// Blocking.
pub fn detect(paths: &crate::harness_tools::Paths, settings: &pill_proto::wire::Settings) -> Vec<LocalSkillDetected> {
    detect_within(paths, settings, DETECT_WITHIN)
}

/// [`detect`], stopping with what it found once `within` has passed.
pub fn detect_within(paths: &crate::harness_tools::Paths, settings: &pill_proto::wire::Settings, within: Duration) -> Vec<LocalSkillDetected> {
    let until = std::time::Instant::now() + within;
    let mut found = Vec::new();
    let mut seen: BTreeSet<PathBuf> = BTreeSet::new();
    for root in detect_roots(paths, settings) {
        let Ok(entries) = std::fs::read_dir(&root) else { continue };
        let mut names: Vec<std::fs::DirEntry> = entries.flatten().take(DETECT_ENTRIES_MOST).collect();
        names.sort_by_key(|entry| entry.file_name());
        for entry in names {
            if found.len() >= DETECT_MOST || std::time::Instant::now() >= until {
                return found;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let Some(slug) = slug_of(&name) else { continue };
            // A link (the node's own entries, a home's links) is followed
            // once, to the folder it names; nothing in it is followed.
            let Ok(real) = std::fs::canonicalize(entry.path()) else { continue };
            if !real.is_dir() || !seen.insert(real.clone()) {
                continue;
            }
            let has_skill_md = std::fs::symlink_metadata(real.join(SKILL_MD)).is_ok_and(|meta| meta.file_type().is_file());
            let (mut walked, mut file_count, mut total_bytes) = (0usize, 0u32, 0u64);
            walk(&real, DETECT_DEPTH, until, &mut walked, &mut file_count, &mut total_bytes);
            found.push(LocalSkillDetected { slug, path: entry.path().to_string_lossy().into_owned(), file_count, total_bytes, has_skill_md, already_on_hub: false });
        }
    }
    found
}

#[cfg(test)]
mod tests;
