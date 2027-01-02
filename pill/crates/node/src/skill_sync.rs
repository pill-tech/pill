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
//!   (a turn's time, [`fetch_all`], or a dropped line) goes on from there the
//!   next time, a file shared by two skills (or two versions of one) is
//!   fetched once, and up to [`BLOB_FETCH_AT_ONCE`] files of a bundle are
//!   fetched at once. A bundle's file and its blob are one file on the disk
//!   where they can be (a hard link, both in this folder and read only).
//! - **Whole, where the hub can.** A bundle lacking [`PACKED_FROM`] files or
//!   more, and enough of it ([`packed_pays`]), is asked for in one archive
//!   ([`NodeFrame::ReadSkillBundle`]) of a hub that says it sends them,
//!   unpacked in memory, and nothing of it kept
//!   unless it holds exactly the files the skill names, each of its size and
//!   hash. A name in it is only ever compared, never written to. Refused,
//!   unanswered or not that, the files are fetched one by one, as they are
//!   the next time too after an archive that did not come whole: those are
//!   kept as they come, so a slow line always gets there. One the line was
//!   too slow for is not asked for again; one that failed any other way (cut
//!   off with the line, refused, given up early) may be once the hub welcomes
//!   the node anew ([`Tried`]).
//! - **Checked once per process.** Nothing is flushed to the disk file by
//!   file, so a crash may leave a bundle marked whole with other bytes in
//!   it: one found on the disk has every file checked against its hash the
//!   first time this process uses it, and is put together again if one is
//!   not what it names. So is a copy laid out for a thread before
//!   ([`crate::harness_tools::put_hub_skills`]).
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
use std::convert::Infallible;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use pill_proto::wire::{HubFrame, NodeFrame};
use pill_proto::{resolved_skill_check, sha256_hex, skill_archive_most, skill_cache_name, LocalSkillDetected, ReadSkillBlob, ReadSkillBundle, ResolvedSkill, SkillBlobPiece, SkillBundlePiece, SkillFileEntry, SKILL_BLOB_PIECE_MOST, SKILL_MD};
use tokio::sync::{oneshot, watch};
use tokio::time::Instant;

use crate::node::Node;

/// The node's cache of the hub's skills, in its folder.
pub const SKILL_CACHE: &str = "skill_cache";
/// How long the hub has to answer for one piece, once nothing else asked of
/// it comes either ([`Waiting::late`]).
pub const PIECE_WITHIN: Duration = Duration::from_secs(20);
/// How long it has at most, however steadily others come: well within
/// [`LAY_OUT_MAX_WITHIN`], so that one that was lost is still asked for
/// another way.
pub const PIECE_MOST_WITHIN: Duration = Duration::from_secs(60);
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
/// How long laying out one turn's skills waits on a hub that sends nothing
/// of any of them: past it, those not fetched yet are left out of that turn.
/// More than [`PIECE_WITHIN`], so a piece not answered is asked for again.
pub const LAY_OUT_WITHIN: Duration = Duration::from_secs(30);
/// How long laying out one turn's skills may take in all, however steadily
/// they come: a node with none of them yet, far from the hub, gets there in
/// its first turn, and no turn waits longer. Well under the 120 s the hub
/// gives a turn it sent to start (`ghost_turn_ms` in its config): a
/// compaction's time runs while its skills are laid out.
pub const LAY_OUT_MAX_WITHIN: Duration = Duration::from_secs(90);
/// How many bundles one turn fetches at once.
pub const FETCH_AT_ONCE: usize = 4;
/// How many bundles this node looks for on its disk at once, every turn's
/// together: the first look at one reads all of it.
const LOOKS_AT_ONCE: usize = 4;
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
/// most four for a node at once, and holds sixteen waiting: more asked than
/// read keeps the next ones there, not a round trip away).
pub const BLOB_FETCH_AT_ONCE: usize = 10;
/// How many pieces this node asks the hub for at once, every turn's
/// fetches together: under what the hub holds waiting for a node
/// (sixteen, which its attachments' reads share), so turns fetching at
/// once are never all told the hub is busy.
pub const PIECES_AT_ONCE: usize = 14;
/// How many of a bundle's files must be lacking for it to be asked for
/// whole, in one archive: one alone is fetched by itself.
pub const PACKED_FROM: usize = 2;
/// How many lacking files may make the archive worth it though they are
/// under half the skill's bytes ([`packed_pays`]).
pub const PACKED_MANY: usize = 8;
/// How many bytes the node already has may come again in the archive for each
/// lacking file it spares asking for by itself, where they are many
/// ([`PACKED_MANY`]): about what a round trip to the hub is worth.
pub const PACKED_SPARED: u64 = 32 * 1024;
/// How many bytes of an archive are asked for at once, under
/// [`SKILL_BLOB_PIECE_MOST`]: nothing says that a piece is on its way before
/// all of it is here, so on a line slowed by others a large one looks lost.
pub const PACKED_PIECE: u64 = 256 * 1024;
/// How many pieces of one archive are asked for at once: 2 MiB, so that a
/// large one takes few round trips to a hub far away.
const PACKED_PIECES_AT_ONCE: usize = 8;
/// The most bytes [`BLOBS`] keeps: past them, the files used longest ago
/// go first.
pub const BLOBS_MAX_BYTES: u64 = 512 * 1024 * 1024;

// ----------------------------------------------------- pieces from the hub

/// Reads of one kind waiting for their piece, by the read's id.
type Open<P> = Mutex<HashMap<String, oneshot::Sender<P>>>;

fn open<P>(waiting: &Open<P>) -> std::sync::MutexGuard<'_, HashMap<String, oneshot::Sender<P>>> {
    waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Reads of the hub's skills, of a file or of a whole bundle's archive,
/// waiting for their piece, by the read's id.
#[derive(Default)]
pub struct Waiting {
    blobs: Open<SkillBlobPiece>,
    bundles: Open<SkillBundlePiece>,
    /// When a piece last came to a read that waited for it.
    came: Mutex<Option<Instant>>,
}

impl Waiting {
    /// Ends once a read asked at `asked` is to wait no longer: nothing of any
    /// read came for [`PIECE_WITHIN`], or [`PIECE_MOST_WITHIN`] went by. All
    /// share the one line, each behind those before it, so while any comes
    /// the others are on their way: given up then, what is half here would
    /// come again. How long it had.
    async fn late(&self, asked: Instant) -> Duration {
        loop {
            let last = self.came.lock().unwrap_or_else(std::sync::PoisonError::into_inner).map_or(asked, |came| came.max(asked));
            let until = (last + PIECE_WITHIN).min(asked + PIECE_MOST_WITHIN);
            if Instant::now() >= until {
                return asked.elapsed();
            }
            tokio::time::sleep_until(until).await;
        }
    }

    fn heard(&self, waited: bool) -> bool {
        if waited {
            *self.came.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Instant::now());
        }
        waited
    }

    /// A piece of a file from the hub, to the read that waits for it.
    /// Whether one did: a piece nobody waits for (it came too late) is
    /// dropped.
    pub fn answered(&self, piece: SkillBlobPiece) -> bool {
        let to = open(&self.blobs).remove(&piece.id);
        self.heard(to.is_some_and(|to| to.send(piece).is_ok()))
    }

    /// [`Waiting::answered`], of a piece of a bundle's archive.
    pub fn answered_bundle(&self, piece: SkillBundlePiece) -> bool {
        let to = open(&self.bundles).remove(&piece.id);
        self.heard(to.is_some_and(|to| to.send(piece).is_ok()))
    }

    /// How many reads wait.
    pub fn len(&self) -> usize {
        open(&self.blobs).len() + open(&self.bundles).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Takes the read off the waiting list however it ends.
struct Wait<'a, P> {
    waiting: &'a Open<P>,
    id: String,
}

impl<P> Drop for Wait<'_, P> {
    fn drop(&mut self) {
        open(self.waiting).remove(&self.id);
    }
}

/// One piece of a file asked of the hub through the node's line, waited for
/// as long as [`Waiting::late`] says.
pub async fn ask_hub(node: &Node, req: ReadSkillBlob) -> Result<SkillBlobPiece, String> {
    ask(node, |waiting| &waiting.blobs, req.id.clone(), NodeFrame::ReadSkillBlob(req)).await
}

/// [`ask_hub`], of a piece of a bundle's archive.
pub async fn ask_hub_bundle(node: &Node, req: ReadSkillBundle) -> Result<SkillBundlePiece, String> {
    ask(node, |waiting| &waiting.bundles, req.id.clone(), NodeFrame::ReadSkillBundle(req)).await
}

async fn ask<P>(node: &Node, of: impl Fn(&Waiting) -> &Open<P>, id: String, frame: NodeFrame) -> Result<P, String> {
    // No hub now: said at once, never waited for.
    if !node.link.connected() {
        return Err("the hub is not connected".into());
    }
    answer_to(&node.pending_skill_blobs, of, id, || node.link.send(frame)).await
}

/// The answer to the read `id`, asked by `send`, waited for among `all`.
async fn answer_to<P>(all: &Waiting, of: impl Fn(&Waiting) -> &Open<P>, id: String, send: impl FnOnce()) -> Result<P, String> {
    let (to, from) = oneshot::channel();
    let waiting = of(all);
    open(waiting).insert(id.clone(), to);
    let _wait = Wait { waiting, id };
    let asked = Instant::now();
    send();
    tokio::select! {
        biased;
        piece = from => piece.map_err(|_| "the hub did not answer: it went away".into()),
        had = all.late(asked) => Err(format!("the hub did not answer within {} s", had.as_secs())),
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
        HubFrame::SkillBundlePiece(piece) => {
            node.pending_skill_blobs.answered_bundle(piece.clone());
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

/// One bundle turns look for or fetch now.
#[derive(Clone, Default)]
struct Flight {
    /// Held by the one that looks for it or fetches it.
    one: Arc<tokio::sync::Mutex<()>>,
    /// Moved on each time a piece of it comes from the hub, for every turn
    /// that waits for it ([`Cache::each_piece`]).
    came: watch::Sender<()>,
}

/// What a look for a bundle found ([`Cache::look`]).
struct Looked {
    /// Its name in the cache, and its folder there.
    name: String,
    dir: PathBuf,
    /// Whether it is there whole.
    whole: bool,
    /// [`Flight::came`].
    came: watch::Sender<()>,
    /// [`Flight::one`], held.
    _one: tokio::sync::OwnedMutexGuard<()>,
}

/// The node's cache of the hub's skills ([`SKILL_CACHE`]), and a lock per
/// bundle so turns fetching the same one at once fetch it once.
pub struct Cache {
    root: PathBuf,
    flights: Mutex<HashMap<String, Flight>>,
    /// The looks at the disk going on ([`LOOKS_AT_ONCE`]).
    looks: tokio::sync::Semaphore,
    swept: Mutex<Option<std::time::Instant>>,
    /// The pieces asked of the hub at once, by every fetch of this node
    /// ([`PIECES_AT_ONCE`]).
    pieces: tokio::sync::Semaphore,
    /// Whether the hub sends a bundle whole ([`Cache::hub_packs`]).
    packs: AtomicBool,
    /// The bundles whose archive was asked for and is not here: fetched file
    /// by file, each kept as it comes, until they are.
    unpacked: Mutex<Unpacked>,
    /// The bundles whose every byte this process has checked, as it put
    /// them together or as it first found them on the disk
    /// ([`cached_checked`]): a crash ends the process, so what it may have
    /// left is always looked at again.
    checked: Mutex<BTreeSet<String>>,
}

/// The archives asked for whose bundles are not here ([`Cache`]).
#[derive(Default)]
struct Unpacked {
    /// By the bundle's name in the cache, whether the line was too slow for
    /// its archive ([`Tried`]).
    asked: HashMap<String, bool>,
    /// How many times the hub welcomed the node.
    welcomes: u64,
}

/// One try at a bundle's archive, noted however it ends, given up with its
/// turn too. Slow is one that had its time ([`PIECE_WITHIN`] since it was
/// first asked for) on one line that still brought bytes from the hub, and
/// did not come: asked for again on the next line, it would only take that
/// turn's time again. One that ended any other way (its line gone, or silent
/// and not yet found gone; its turn stopped, or nearly out of time as it
/// began) is forgotten at the next welcome ([`Cache::hub_packs`]).
struct Tried<'a, H: Fn() -> Option<Instant>> {
    cache: &'a Cache,
    name: &'a str,
    /// When the hub was last heard on the line that stands now
    /// ([`crate::link::Link::heard_at`]).
    heard: &'a H,
    /// [`Unpacked::welcomes`] as it was asked for.
    welcomes: u64,
    /// When its first piece was asked for: unset while it waits for its turn
    /// to ask ([`PIECES_AT_ONCE`]).
    asked: OnceLock<Instant>,
    /// Whether it ran out of time, should its line have stood: true until it
    /// is known to have ended another way.
    late: bool,
}

impl<H: Fn() -> Option<Instant>> Tried<'_, H> {
    /// Whether it had its time, and the hub was heard within the last
    /// [`PIECE_WITHIN`] of it: a line that stands brings at least the answer
    /// to a heartbeat in that time, one cut off with no word nothing.
    fn had_its_time(&self) -> bool {
        let (Some(asked), Some(heard)) = (self.asked.get(), (self.heard)()) else { return false };
        asked.elapsed() >= PIECE_WITHIN && heard.elapsed() < PIECE_WITHIN
    }
}

impl<H: Fn() -> Option<Instant>> Drop for Tried<'_, H> {
    fn drop(&mut self) {
        if !self.late || !self.had_its_time() {
            return;
        }
        let mut unpacked = self.cache.unpacked();
        if unpacked.welcomes == self.welcomes {
            unpacked.asked.insert(self.name.to_owned(), true);
        }
    }
}

impl Cache {
    pub fn new(root: PathBuf) -> Cache {
        Cache { root, flights: Mutex::default(), looks: tokio::sync::Semaphore::new(LOOKS_AT_ONCE), swept: Mutex::default(), pieces: tokio::sync::Semaphore::new(PIECES_AT_ONCE), packs: AtomicBool::new(false), unpacked: Mutex::default(), checked: Mutex::default() }
    }

    /// Notes whether the hub, as its welcome said
    /// ([`pill_proto::wire::SKILL_BUNDLES_FEATURE`]), sends a bundle whole:
    /// one that does not is only ever asked for its files. An archive that
    /// was cut off with the line before this welcome, or refused, may be asked
    /// for again; one the line was too slow for is not ([`Tried`]).
    pub fn hub_packs(&self, packs: bool) {
        self.packs.store(packs, Ordering::Release);
        let mut unpacked = self.unpacked();
        unpacked.welcomes += 1;
        unpacked.asked.retain(|_, slow| *slow);
    }

    fn unpacked(&self) -> std::sync::MutexGuard<'_, Unpacked> {
        self.unpacked.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A try at the archive of the bundle `name`, noted from now on. None
    /// when one was made already ([`Cache::unpacked`]).
    fn try_packed<'a, H: Fn() -> Option<Instant>>(&'a self, name: &'a str, heard: &'a H) -> Option<Tried<'a, H>> {
        let mut unpacked = self.unpacked();
        if unpacked.asked.contains_key(name) {
            return None;
        }
        unpacked.asked.insert(name.to_owned(), false);
        Some(Tried { cache: self, name, heard, welcomes: unpacked.welcomes, asked: OnceLock::new(), late: true })
    }

    fn checked(&self) -> std::sync::MutexGuard<'_, BTreeSet<String>> {
        self.checked.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn flight(&self, name: &str) -> Flight {
        let mut flights = self.flights.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // A bundle no turn waits for any more is forgotten.
        flights.retain(|_, flight| Arc::strong_count(&flight.one) > 1);
        flights.entry(name.to_owned()).or_default().clone()
    }

    /// Calls `came` each time a piece of `skill`'s bundle comes from the hub,
    /// whichever turn asked for it. Never ends.
    async fn each_piece(&self, skill: &ResolvedSkill, came: impl Fn()) -> Infallible {
        if let Some(name) = skill_cache_name(&skill.bundle_hash) {
            // Held all the while, so it is the one every fetch of the bundle
            // moves on.
            let flight = self.flight(&name);
            let mut pieces = flight.came.subscribe();
            while pieces.changed().await.is_ok() {
                came();
            }
        }
        std::future::pending().await
    }

    /// Looks for `skill`'s bundle on the disk, once no other turn looks for
    /// it or fetches it. Refused when the skill is not one a node may lay out
    /// ([`resolved_skill_check`]).
    async fn look(&self, skill: &ResolvedSkill) -> Result<Looked, String> {
        resolved_skill_check(skill)?;
        let name = skill_cache_name(&skill.bundle_hash).ok_or("its bundle hash is no SHA-256")?;
        let dir = self.root.join(&name);
        let Flight { one, came } = self.flight(&name);
        let one = one.lock_owned().await;
        let _look = self.looks.acquire().await.map_err(|err| err.to_string())?;
        let (check, files) = (dir.clone(), skill.files.clone());
        let hash = skill.bundle_hash.clone();
        let checked = self.checked().contains(&name);
        // The lock goes with the look: a turn given up meanwhile never has
        // its look take away what the next one puts there.
        let look = move || (if checked { cached_whole(&check, &hash, &files) } else { cached_checked(&check, &hash, &files) }, one);
        let (whole, _one) = tokio::task::spawn_blocking(look).await.map_err(|err| err.to_string())?;
        if whole {
            self.checked().insert(name.clone());
            self.unpacked().asked.remove(&name);
        } else {
            self.checked().remove(&name);
        }
        Ok(Looked { name, dir, whole, came, _one })
    }

    /// The folder `skill`'s bundle is kept in, if it is there whole now:
    /// nothing is asked of the hub, though another turn's fetch of it is
    /// waited for.
    async fn kept(&self, skill: &ResolvedSkill) -> Result<Option<PathBuf>, String> {
        self.look(skill).await.map(|found| found.whole.then_some(found.dir))
    }

    /// The folder `skill`'s bundle is kept in, if this process has checked it
    /// and it is there whole now: unlike [`Cache::kept`], no other turn is
    /// waited for, and nothing but its mark is read.
    async fn kept_now(&self, skill: &ResolvedSkill) -> Option<PathBuf> {
        resolved_skill_check(skill).ok()?;
        let name = skill_cache_name(&skill.bundle_hash)?;
        if !self.checked().contains(&name) {
            return None;
        }
        let dir = self.root.join(name);
        let (check, hash, files) = (dir.clone(), skill.bundle_hash.clone(), skill.files.clone());
        let whole = tokio::task::spawn_blocking(move || cached_whole(&check, &hash, &files)).await.ok()?;
        whole.then_some(dir)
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
        let never = |_: ReadSkillBundle| std::future::ready(Err(String::new()));
        self.ensure_from(skill, fetch, never, || None, false).await.map(|(dir, _)| dir)
    }

    /// [`Cache::ensure`], from a hub that may send the bundle whole (a piece
    /// of its archive at a time, through `packed`), and whether anything was
    /// fetched from the hub now (not found whole in the cache). `heard` says
    /// when the hub was last heard on the line that stands now, if one does:
    /// an archive that did not come in time from one still heard is not asked
    /// for again ([`Tried`]).
    pub async fn ensure_fetched<F, Fut, B, BFut, H>(&self, skill: &ResolvedSkill, fetch: F, packed: B, heard: H) -> Result<(PathBuf, bool), String>
    where
        F: Fn(ReadSkillBlob) -> Fut,
        Fut: Future<Output = Result<SkillBlobPiece, String>>,
        B: Fn(ReadSkillBundle) -> BFut,
        BFut: Future<Output = Result<SkillBundlePiece, String>>,
        H: Fn() -> Option<Instant>,
    {
        self.ensure_from(skill, fetch, packed, heard, self.packs.load(Ordering::Acquire)).await
    }

    async fn ensure_from<F, Fut, B, BFut, H>(&self, skill: &ResolvedSkill, fetch: F, packed: B, heard: H, packs: bool) -> Result<(PathBuf, bool), String>
    where
        F: Fn(ReadSkillBlob) -> Fut,
        Fut: Future<Output = Result<SkillBlobPiece, String>>,
        B: Fn(ReadSkillBundle) -> BFut,
        BFut: Future<Output = Result<SkillBundlePiece, String>>,
        H: Fn() -> Option<Instant>,
    {
        let Looked { name, dir, whole, came, _one } = self.look(skill).await?;
        if whole {
            return Ok((dir, false));
        }
        let (fetch, packed, came) = (&fetch, &packed, &came);
        let told = move || {
            came.send_replace(());
        };
        let fetch = move |req| said_to(told, fetch(req));
        let packed = move |req| said_to(told, packed(req));
        let blobs = self.root.join(BLOBS);
        let fetching = async {
            let missing = missing_files(skill, &blobs).await?;
            let tried = if packs && packed_pays(&missing, &skill.files) { self.try_packed(&name, &heard) } else { None };
            if let Some(mut tried) = tried {
                // A read that ends with no piece at all was not answered in
                // time (or its line went, which `tried` tells apart).
                let unanswered = AtomicBool::new(false);
                let asked = |req| {
                    tried.asked.get_or_init(Instant::now);
                    let piece = packed(req);
                    let unanswered = &unanswered;
                    async move {
                        let piece = piece.await;
                        unanswered.fetch_or(piece.is_err(), Ordering::Relaxed);
                        piece
                    }
                };
                let came = fetch_packed(skill, &missing, &asked, &blobs, &self.pieces).await;
                tried.late = came.is_err() && unanswered.load(Ordering::Relaxed);
                drop(tried);
                match came {
                    Ok(()) => return Ok(missing.len()),
                    Err(why) => tracing::info!(skill = %skill.slug, "a skill's bundle did not come whole, its files are fetched one by one: {why}"),
                }
            }
            let count = missing.len();
            fetch_files(skill, missing, &fetch, &blobs, &self.pieces).await.map(|()| count)
        };
        let fetched = tokio::time::timeout(BUNDLE_WITHIN, fetching).await.map_err(|_| format!("its files did not all come within {} s", BUNDLE_WITHIN.as_secs()))??;
        let (root, skill, put) = (self.root.clone(), skill.clone(), name.clone());
        tokio::task::spawn_blocking(move || put_bundle(&root, &put, &skill, &blobs)).await.map_err(|err| err.to_string())??;
        self.checked().insert(name.clone());
        self.unpacked().asked.remove(&name);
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
        let held: BTreeSet<String> = self.flights.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().filter(|(_, flight)| Arc::strong_count(&flight.one) > 1).map(|(name, _)| name.clone()).collect();
        sweep_cache(&self.root, CACHE_KEPT, STAGE_KEPT, CACHE_MAX_BYTES, &held);
        sweep_blobs(&self.root.join(BLOBS), CACHE_KEPT, STAGE_KEPT, BLOBS_MAX_BYTES);
        // What is no longer there is forgotten.
        self.checked().retain(|name| self.root.join(name).is_dir());
    }
}

/// Whether `dir` holds the bundle `hash` names whole by what it looks like:
/// its mark names that hash, and each file is a file of its own of its size
/// (the cache is the node's own, written only here). Its bytes are not
/// read: enough only once this process has checked them
/// ([`cached_checked`]). A bundle found whole is made young again.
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

/// [`cached_whole`], each file read back and checked against its hash too:
/// a crash may have left one of its size with other bytes, and where the
/// disk clones files nothing after this reads them
/// ([`crate::harness_tools::put_hub_skills`]). A bundle with such a file is
/// let go; one that could not be read is only not taken for whole. Blocking.
fn cached_checked(dir: &Path, hash: &str, files: &[SkillFileEntry]) -> bool {
    if !cached_whole(dir, hash, files) {
        return false;
    }
    for file in files {
        let mut how = std::fs::File::options();
        match pill_platform::sealed_root::open_no_follow(how.read(true), &dir.join(&file.path), true).and_then(|mut kept| holds(&mut kept, file)) {
            Ok(true) => {}
            Ok(false) => {
                tracing::warn!(bundle = %hash, "`{}` in the skill cache is not the file the skill names: the cached bundle is put together again", file.path);
                let _ = std::fs::remove_dir_all(dir);
                return false;
            }
            Err(_) => return false,
        }
    }
    true
}

/// Whether what `kept` holds is `file`: its size and its hash. An error when
/// it could not be read, which says nothing of what it holds.
fn holds(kept: &mut std::fs::File, file: &SkillFileEntry) -> std::io::Result<bool> {
    use std::io::Read;
    let mut bytes = Vec::with_capacity(usize::try_from(file.size).unwrap_or(0));
    kept.take(file.size.saturating_add(1)).read_to_end(&mut bytes)?;
    Ok(bytes.len() as u64 == file.size && sha256_hex(&bytes) == file.sha256)
}

/// Whether the `missing` files of a skill of `files` are worth its whole
/// archive: several of them ([`PACKED_FROM`]), and either half the skill's
/// bytes, or many ([`PACKED_MANY`]: each by itself is a read of its own)
/// with few enough bytes beside them that the node has already
/// ([`PACKED_SPARED`] for each). A few small files edited in a large skill
/// are not, be they two or eight.
fn packed_pays(missing: &[SkillFileEntry], files: &[SkillFileEntry]) -> bool {
    let bytes = |files: &[SkillFileEntry]| files.iter().fold(0u64, |sum, file| sum.saturating_add(file.size));
    let (lacking, all) = (bytes(missing), bytes(files));
    let spared = PACKED_SPARED.saturating_mul(missing.len() as u64);
    missing.len() >= PACKED_FROM && (lacking.saturating_mul(2) >= all || (missing.len() >= PACKED_MANY && all.saturating_sub(lacking) <= spared))
}

/// The files of `skill` that `blobs` ([`BLOBS`]) does not keep whole, one
/// of each hash. A file it keeps is read back and checked against its hash
/// here, once, before the bundle is put together from it: one that is not
/// what it names is missing.
async fn missing_files(skill: &ResolvedSkill, blobs: &Path) -> Result<Vec<SkillFileEntry>, String> {
    let mut seen = BTreeSet::new();
    let unique: Vec<SkillFileEntry> = skill.files.iter().filter(|file| seen.insert(file.sha256.clone())).cloned().collect();
    let dir = blobs.to_path_buf();
    tokio::task::spawn_blocking(move || unique.into_iter().filter(|file| !blob_whole(&dir, file)).collect()).await.map_err(|err| err.to_string())
}

/// Fetches the `missing` files of `skill` into `blobs`, up to
/// [`BLOB_FETCH_AT_ONCE`] at once, each piece what was asked (its hash, its
/// offset, at most [`SKILL_BLOB_PIECE_MOST`], the file's size), the hub
/// asked again while busy, each file checked against its size and hash and
/// kept as soon as it is (so a fetch cut off goes on from there).
async fn fetch_files<F, Fut>(skill: &ResolvedSkill, missing: Vec<SkillFileEntry>, fetch: &F, blobs: &Path, pieces: &tokio::sync::Semaphore) -> Result<(), String>
where
    F: Fn(ReadSkillBlob) -> Fut,
    Fut: Future<Output = Result<SkillBlobPiece, String>>,
{
    use futures::StreamExt;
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
    Ok(())
}

/// Fetches `skill`'s archive whole, a piece at a time, and keeps its
/// `missing` files in `blobs`: only once all of it is what the skill names
/// ([`unpack`]). A piece not answered is not asked for again (the files are
/// then fetched one by one), a busy hub is.
async fn fetch_packed<B, BFut>(skill: &ResolvedSkill, missing: &[SkillFileEntry], packed: &B, blobs: &Path, pieces: &tokio::sync::Semaphore) -> Result<(), String>
where
    B: Fn(ReadSkillBundle) -> BFut,
    BFut: Future<Output = Result<SkillBundlePiece, String>>,
{
    use futures::{StreamExt, TryStreamExt};
    // The piece at `offset`, and the size of the archive it says it is of.
    let piece_at = move |offset: u64| async move {
        let req = ReadSkillBundle { id: format!("bundle:{}:{}", skill.id, uniq()), bundle_hash: skill.bundle_hash.clone(), offset, length: PACKED_PIECE };
        let _one = pieces.acquire().await.map_err(|err| err.to_string())?;
        let piece = piece_of(packed, req, false).await?;
        if piece.error.is_none() && piece.bundle_hash != skill.bundle_hash {
            return Err("the hub answered for another bundle".to_owned());
        }
        Ok(piece)
    };
    let first = piece_at(0).await?;
    let size = first.size;
    if first.error.is_none() && (size == 0 || size > skill_archive_most(&skill.files)) {
        return Err(format!("the hub says its archive holds {size} bytes"));
    }
    let mut archive = packed_piece(&first, 0, size)?;
    let offsets = (1..size.div_ceil(PACKED_PIECE)).map(|n| n * PACKED_PIECE);
    let mut rest = futures::stream::iter(offsets).map(|offset| async move { packed_piece(&piece_at(offset).await?, offset, size) }).buffered(PACKED_PIECES_AT_ONCE);
    while let Some(data) = rest.try_next().await? {
        archive.extend_from_slice(&data);
    }
    let (skill, dir) = (skill.clone(), blobs.to_path_buf());
    let mut wanted: BTreeSet<String> = missing.iter().map(|file| file.sha256.clone()).collect();
    tokio::task::spawn_blocking(move || {
        for (sha, bytes) in unpack(&skill, &archive)? {
            // A file named twice by its hash is kept once.
            if wanted.remove(&sha) {
                put_blob(&dir, &sha, &bytes)?;
            }
        }
        Ok(())
    })
    .await
    .map_err(|err| err.to_string())?
}

/// The files of `skill`, by their hashes, out of its archive (a gzipped tar
/// of them by path, [`ReadSkillBundle`]): exactly those it names, each a
/// plain file at its path, runnable as it says, of its size and hash, and
/// no more bytes unpacked than they make. Anything else in it, or anything
/// short, refuses all of it. Nothing is written, and no path in it is used.
fn unpack(skill: &ResolvedSkill, archive: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    use std::io::Read;
    let broken = |err: std::io::Error| format!("its archive could not be read: {err}");
    let mut files: Vec<&SkillFileEntry> = skill.files.iter().collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let mut wanted = files.into_iter();
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(archive).take(skill_archive_most(&skill.files)));
    let mut out = Vec::with_capacity(skill.files.len());
    for entry in tar.entries().map_err(broken)? {
        let mut entry = entry.map_err(broken)?;
        let file = wanted.next().ok_or("its archive holds more files than the skill")?;
        let runs = entry.header().mode().map_err(broken)? & 0o111 != 0;
        if entry.header().entry_type() != tar::EntryType::Regular || entry.path_bytes().as_ref() != file.path.as_bytes() || runs != file.executable {
            return Err(format!("its archive does not hold `{}` as the skill names it", file.path));
        }
        let mut bytes = Vec::with_capacity(usize::try_from(file.size).unwrap_or(0));
        (&mut entry).take(file.size.saturating_add(1)).read_to_end(&mut bytes).map_err(broken)?;
        if bytes.len() as u64 != file.size || sha256_hex(&bytes) != file.sha256 {
            return Err(format!("`{}` came from the hub as other bytes than the skill names", file.path));
        }
        out.push((file.sha256.clone(), bytes));
    }
    if let Some(file) = wanted.next() {
        return Err(format!("its archive ends before `{}`", file.path));
    }
    // To its end, so that what ends it is checked too.
    let mut rest = tar.into_inner();
    std::io::copy(&mut rest, &mut std::io::sink()).map_err(broken)?;
    if rest.limit() == 0 {
        return Err("its archive holds more than the skill's files".into());
    }
    Ok(out)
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
            piece_of(fetch, req.clone(), true).await.map_err(|why| format!("`{}`: {why}", file.path))?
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
/// (never a link) of its size, named by its hash. Its bytes are checked by
/// [`blob_whole`].
fn blob_kept(blobs: &Path, file: &SkillFileEntry) -> bool {
    pill_proto::sha256_hex_ok(&file.sha256) && std::fs::symlink_metadata(blobs.join(&file.sha256)).is_ok_and(|meta| meta.file_type().is_file() && meta.len() == file.size)
}

/// Whether `blobs` keeps `file` whole, its bytes read back and checked
/// against its hash: they may have been there for weeks, through a crash.
/// One that is not, or could not be read, is taken for missing and left
/// where it is, never taken away: the fetch that follows moves the right one
/// onto it whole ([`put_blob`]). Another bundle holding the same file may
/// have done so since it was read here, and taking away what is at its name
/// now would take away that one. One that is whole is made young again, so a
/// sweep meanwhile (another turn's) never lets it go before the bundle is
/// put together. Blocking.
fn blob_whole(blobs: &Path, file: &SkillFileEntry) -> bool {
    if !blob_kept(blobs, file) {
        return false;
    }
    let at = blobs.join(&file.sha256);
    // Its time is set through the file held open: on Unix its owner may,
    // read only as it is; Windows wants it open to write (never read only
    // there).
    let mut how = std::fs::File::options();
    how.read(true).write(cfg!(windows));
    let whole = pill_platform::sealed_root::open_no_follow(&mut how, &at, false).and_then(|mut kept| {
        let whole = holds(&mut kept, file)?;
        if whole {
            let _ = kept.set_modified(std::time::SystemTime::now());
        }
        Ok(whole)
    });
    whole.unwrap_or(false)
}

/// Keeps `bytes` (checked already) as `blobs/<sha>`: written beside it under
/// a name of its own (`0600`, never through a link), then moved onto it.
/// Not flushed to the disk file by file: a crash leaves at worst a file
/// that is not what it names, found as it is read back ([`blob_whole`], and
/// [`cached_checked`] for a bundle it is linked into).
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
    use std::sync::atomic::AtomicU64;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// A piece the hub answered with, and whether it said to ask again, or
/// refused.
trait Piece {
    fn busy(&self) -> Option<String>;
    fn refused(&self) -> bool;
}

/// `piece`, `came` called once it is here: not for a hub that only says it
/// is busy, or refuses, which sends nothing.
async fn said_to<P: Piece>(came: impl Fn(), piece: impl Future<Output = Result<P, String>>) -> Result<P, String> {
    piece.await.inspect(|piece| {
        if piece.busy().is_none() && !piece.refused() {
            came();
        }
    })
}

impl Piece for SkillBlobPiece {
    fn busy(&self) -> Option<String> {
        self.busy.then(|| self.error.clone().unwrap_or_else(|| "the hub is busy".into()))
    }

    fn refused(&self) -> bool {
        self.error.is_some()
    }
}

impl Piece for SkillBundlePiece {
    fn busy(&self) -> Option<String> {
        self.busy.then(|| self.error.clone().unwrap_or_else(|| "the hub is busy".into()))
    }

    fn refused(&self) -> bool {
        self.error.is_some()
    }
}

/// One piece, asked again while the hub says it is busy, or with
/// `unanswered` does not answer, at most [`PIECE_TRIES`] times.
async fn piece_of<R, P, F, Fut>(fetch: &F, req: R, unanswered: bool) -> Result<P, String>
where
    R: Clone,
    P: Piece,
    F: Fn(R) -> Fut,
    Fut: Future<Output = Result<P, String>>,
{
    let mut last = String::new();
    for _ in 0..PIECE_TRIES {
        match fetch(req.clone()).await {
            Ok(piece) => match piece.busy() {
                Some(why) => {
                    last = why;
                    tokio::time::sleep(BUSY_WAIT).await;
                }
                None => return Ok(piece),
            },
            Err(why) if unanswered => last = why,
            Err(why) => return Err(why),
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
    piece_bytes(&piece.base64, piece.length)
}

/// The bytes of `piece` of an archive of `size` bytes, asked for from
/// `offset`: no error, of that archive and place in it, and as long as a
/// piece there is.
fn packed_piece(piece: &SkillBundlePiece, offset: u64, size: u64) -> Result<Vec<u8>, String> {
    if let Some(why) = &piece.error {
        return Err(why.clone());
    }
    if piece.offset != offset || piece.size != size || piece.length != PACKED_PIECE.min(size.saturating_sub(offset)) {
        return Err("the hub sent a piece of its archive that was not asked".into());
    }
    piece_bytes(&piece.base64, piece.length)
}

/// The bytes a piece carries: exactly `length` of them.
fn piece_bytes(base64: &str, length: u64) -> Result<Vec<u8>, String> {
    // Too long to be that piece: not decoded at all.
    if base64.len() as u64 > length.div_ceil(3) * 4 + 4 {
        return Err("the hub sent more than the piece says".into());
    }
    let data = pill_proto::sandbox_tunnel::b64_decode(base64).map_err(|_| "the hub sent a piece that is not base64".to_owned())?;
    if data.len() as u64 != length {
        return Err("the hub sent a piece of another length than it says".into());
    }
    Ok(data)
}

/// Writes `skill`'s files, from what `blobs` keeps of them by hash, into a
/// folder of its own beside the cache, read only and runnable as the bundle
/// says, its mark last, then moves it into place as `name`. Each file is its
/// blob where it can be ([`link_or_copy`]), whose bytes were checked moments
/// ago, as they were fetched or read back ([`missing_files`]), and are not
/// read again. One already there whole, its bytes checked (put by another
/// node process sharing the folder), is kept. Nothing is left on an error.
/// Blocking.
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
            link_or_copy(&blob, &to, file.executable).map_err(|err| format!("`{}`: {err}", file.path))?;
        }
        std::fs::write(stage.join(CACHE_MARK), format!("{}\n", skill.bundle_hash)).map_err(|err| format!("its mark: {err}"))?;
        let at = root.join(name);
        match std::fs::rename(&stage, &at) {
            Ok(()) => Ok(()),
            // Put there meanwhile, whole: kept. Else (a bundle left half
            // there, or with other bytes, by a node before this one) it goes,
            // and this one takes its place.
            Err(_) if cached_checked(&at, &skill.bundle_hash, &skill.files) => {
                let _ = std::fs::remove_dir_all(&stage);
                Ok(())
            }
            Err(_) => {
                // Gone already where the check just let it go.
                std::fs::remove_dir_all(&at).or_else(|err| if err.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(err) }).map_err(|err| format!("an old bundle there could not be taken away: {err}"))?;
                std::fs::rename(&stage, &at).map_err(|err| format!("it could not be moved into place: {err}"))
            }
        }
    })();
    if written.is_err() {
        let _ = std::fs::remove_dir_all(&stage);
    }
    written
}

/// Puts `blob` at `to`, read only, and runnable if it is. One that does not
/// run is the blob itself, linked (never leaving the cache: what is laid
/// out for a turn is always a copy), or a copy where the disk links none
/// (another disk, too many links). One that runs is always a copy: a mode
/// is the file's, under all its names, and the same bytes may run in one
/// bundle and not in another. So is any on Windows, where a read-only file
/// cannot be let go of.
fn link_or_copy(blob: &Path, to: &Path, executable: bool) -> std::io::Result<()> {
    let linked = cfg!(unix) && !executable && std::fs::hard_link(blob, to).is_ok();
    if !linked {
        std::fs::copy(blob, to)?;
    }
    pill_platform::sealed_root::set_path_mode(to, if executable { 0o555 } else { 0o444 })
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

/// When the fetches of one turn's skills began, and when anything last came
/// of any of them.
struct Progress {
    began: Instant,
    last: Mutex<Instant>,
}

impl Progress {
    fn new() -> Progress {
        let began = Instant::now();
        Progress { began, last: Mutex::new(began) }
    }

    fn came(&self) {
        *self.last.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Instant::now();
    }

    /// When the turn is to wait no longer, unless something comes before.
    fn until(&self) -> Instant {
        let quiet = *self.last.lock().unwrap_or_else(std::sync::PoisonError::into_inner) + LAY_OUT_WITHIN;
        quiet.min(self.began + LAY_OUT_MAX_WITHIN)
    }

    /// Why the turn is to wait no longer, once it is not: nothing came for
    /// [`LAY_OUT_WITHIN`], or [`LAY_OUT_MAX_WITHIN`] went by.
    fn over(&self) -> Option<String> {
        let now = Instant::now();
        if now >= self.began + LAY_OUT_MAX_WITHIN {
            return Some(format!("the turn's skills did not all come within {} s", LAY_OUT_MAX_WITHIN.as_secs()));
        }
        (now >= self.until()).then(|| format!("nothing of the turn's skills came from the hub for {} s", LAY_OUT_WITHIN.as_secs()))
    }

    /// Ends once the turn is to wait no longer, saying why
    /// ([`Progress::over`]).
    async fn out_of_time(&self) -> String {
        loop {
            if let Some(why) = self.over() {
                return why;
            }
            tokio::time::sleep_until(self.until()).await;
        }
    }
}

/// Each of `skills`, in the order given (the first of two of one name is the
/// one laid out), with the folder of the cache it is in and whether it was
/// fetched now ([`Cache::ensure_fetched`]), or why it is not there. All are
/// looked for on the disk first, so that one there never waits behind those
/// that are not; those are fetched as they are found missing, up to
/// [`FETCH_AT_ONCE`] at a time, one still coming never holding back the next.
/// They share one time: it goes on while any piece of any of them comes, though
/// another turn asked for it (of a file, or of an archive, which keeps none of
/// its files until it is whole), or one is found whole, and ends as
/// [`Progress::out_of_time`] says. One another turn has put on the disk by
/// then, while it waited behind others here, is handed on all the same. What
/// came whole by then is kept, so the next turn goes on from there.
async fn fetch_all<F, Fut, B, BFut, H>(cache: &Cache, skills: &[ResolvedSkill], fetch: F, packed: B, heard: H) -> Vec<(ResolvedSkill, Result<(PathBuf, bool), String>)>
where
    F: Fn(ReadSkillBlob) -> Fut,
    Fut: Future<Output = Result<SkillBlobPiece, String>>,
    B: Fn(ReadSkillBundle) -> BFut,
    BFut: Future<Output = Result<SkillBundlePiece, String>>,
    H: Fn() -> Option<Instant>,
{
    let (progress, fetches) = (Progress::new(), tokio::sync::Semaphore::new(FETCH_AT_ONCE));
    let (progress, fetches, fetch, packed, heard) = (&progress, &fetches, &fetch, &packed, &heard);
    // Nothing is asked of the hub once the turn is to wait no longer: one of
    // its fetches given up, or another turn's, lets go of what the next was
    // waiting for before that one is given up too. A piece that comes as the
    // time runs out is counted at once, before the next is asked for.
    let fetch = move |req| async move {
        match progress.over() {
            Some(why) => Err(why),
            None => said_to(|| progress.came(), fetch(req)).await,
        }
    };
    let packed = move |req| async move {
        match progress.over() {
            Some(why) => Err(why),
            None => said_to(|| progress.came(), packed(req)).await,
        }
    };
    let each = skills.iter().map(|skill| async move {
        let getting = async {
            if let Some(dir) = cache.kept(skill).await? {
                return Ok((dir, false));
            }
            let _one = fetches.acquire().await.map_err(|err| err.to_string())?;
            // Let go by one given up for want of time: too late for this one
            // too, and its archive is not noted as asked for.
            if let Some(why) = progress.over() {
                return Err(why);
            }
            cache.ensure_fetched(skill, fetch, packed, heard).await
        };
        let came = tokio::select! {
            biased;
            came = getting => came,
            never = cache.each_piece(skill, || progress.came()) => match never {},
            why = progress.out_of_time() => Err(why),
        };
        let came = match came {
            // Found only now, it gives the others no more time.
            Err(why) if progress.over().is_some() => cache.kept_now(skill).await.map(|dir| (dir, false)).ok_or(why),
            Err(why) => Err(why),
            Ok(found) => {
                progress.came();
                Ok(found)
            }
        };
        (skill.clone(), came)
    });
    futures::future::join_all(each).await
}

/// The hub's skills a turn is given, laid out for its thread before it
/// runs. Each is fetched into the cache if it is not there, up to
/// [`FETCH_AT_ONCE`] at a time and for as long as they keep coming
/// ([`fetch_all`]; one that cannot be is left out of the turn and said; a
/// copy laid out before that is still as it should be is kept). Then exactly
/// those are laid out in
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
    if skills.is_empty() && nothing_to_lay_out(row, &node.shared.settings(), &node.shared.config.paths(), node.shared.is_sandbox_server(), node.shared.hub_skills()) {
        // The cache is still swept in its time, the turn not waiting on it.
        if node.skill_cache.sweep_due() {
            let node = node.clone();
            tokio::task::spawn_blocking(move || node.skill_cache.sweep(false));
        }
        return LayOutResult::default();
    }
    let got = fetch_all(&node.skill_cache, skills, |req| ask_hub(node, req), |req| ask_hub_bundle(node, req), || node.link.heard_at()).await;
    // Only a bundle fetched from the hub now has the cache swept at once.
    let mut fetched_any = false;
    let mut fetched: Vec<(ResolvedSkill, Option<PathBuf>)> = Vec::with_capacity(got.len());
    for (skill, came) in got {
        let dir = match came {
            Ok((dir, now)) => {
                fetched_any |= now;
                Some(dir)
            }
            Err(why) => {
                tracing::warn!(thread = %row.thread, skill = %skill.slug, "a skill the hub gave the turn could not be fetched: {why}");
                None
            }
        };
        fetched.push((skill, dir));
    }
    let (paths, settings) = (node.shared.config.paths(), node.shared.settings());
    let (sandbox_server, hub_skills) = (node.shared.is_sandbox_server(), node.shared.hub_skills());
    // The thread's Antigravity sessions, whose brains alone go back from
    // a home of its own the node made, should that go: read only when the
    // thread has such a folder.
    let sessions = if crate::harness_tools::thread_own(&paths, row.thread.as_str()).join(crate::harness_tools::HUB_OVERLAYS).symlink_metadata().is_ok() {
        crate::vm::driver::aside(|| antigravity_sessions(node, &row.thread))
    } else {
        Some(Vec::new())
    };
    let made = crate::vm::driver::aside(|| node.shared.made_worktree(&row.thread));
    let (row, cache) = (row.clone(), node.clone());
    let laid = tokio::task::spawn_blocking(move || lay_out_on_disk(&fetched, fetched_any, &row, &settings, &paths, sandbox_server, hub_skills, &cache.skill_cache, sessions.as_deref(), made.as_ref())).await;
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
    made: Option<&crate::harness_tools::MadeWorktree>,
) -> LayOutResult {
    use crate::harness_tools::{clear_overlays, hub_skill_dir, hub_skill_dir_apart, hub_skill_dirs, hub_skill_dirs_apart, put_hub_skills, shared_gemini_home, thread_own, HubLayout};
    let thread = row.thread.as_str();
    let folder = Path::new(&row.folder);
    if let Some(table) = crate::settings::for_harness(settings, &row.harness)
        && let Err(why) = crate::harness_tools::clear_legacy_skills(settings, table, Some((folder, std::slice::from_ref(&thread))), paths, made, hub_skills)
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
        let laid = put_hub_skills(&HubLayout { skills: fetched, active: &apart, known: &apart_known, read_only: true, exclude: false, made: None }, &own, &[thread], false, paths);
        // Another harness's overlay, the thread having switched: taken away.
        clear_overlays(paths, thread, Some(row.harness.as_str()), shared_gemini_home(settings, paths).as_deref(), sessions);
        laid
    } else {
        // Its own folder of them, from when it shared one: emptied, and its
        // overlays taken away.
        let pruned = put_hub_skills(&HubLayout { skills: &[], active: &apart, known: &apart_known, read_only: true, exclude: false, made: None }, &own, &[thread], false, paths);
        result.changed |= pruned.is_ok_and(|pruned| pruned.changed);
        clear_overlays(paths, thread, None, shared_gemini_home(settings, paths).as_deref(), sessions);
        let (active, known) = (hub_skill_dir(settings, &row.harness), hub_skill_dirs(settings));
        put_hub_skills(&HubLayout { skills: fetched, active: &active, known: &known, read_only: false, exclude: true, made }, folder, &[thread], sandbox_server, paths)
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
