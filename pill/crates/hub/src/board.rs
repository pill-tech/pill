//! A project's agent board, as the hub serves it: the reads of
//! `pill_proto::reads` (`board.*` among them), and what the hub adds to
//! the record's board commands on the way in.
//!
//! Reads. A thread reads its own project's board, as it writes only there;
//! the member and an outside caller with the hub's key read any. Reading
//! changes nothing. `board.read` with `wait` holds the call open until a
//! matching message lands (at most five minutes), so an agent waits
//! without polling.
//!
//! On the way in, for a thread or an outside caller:
//!
//! - A rate shaper: 20 calls at once, 5 a second after that, per caller.
//!   Past it a call is refused `rate_limited` with `retry_after` in
//!   milliseconds. A batch (`board.post_many`, `board.task_plan`) is one
//!   call: batching is the way to say a lot. Settling a held claim is never
//!   shaped.
//! - Claim tokens. A claim's epoch and token are kept here, per thread,
//!   and filled in when the thread renews or settles its task without
//!   them (an empty one is the same as none). They are kept for as long as
//!   the lease runs, renewals included, and let go once it has passed or
//!   the task is settled. A thread that names its token but not its epoch
//!   is given the epoch only when the token is the one held. Beside memory
//!   they are kept sealed in `keys.db`'s own `meta` (never among the
//!   secrets members see or name; the record keeps only a digest), so a
//!   restarted hub still fills them in: the first board command of a
//!   thread after a start reads them back, and lets go of any the record
//!   no longer shows that thread holding at that epoch. A thread is only
//!   ever given its own: another thread's claim is never filled in.
//! - `board.task_claim` with `wait`: when nothing is ready the call is
//!   tried again each time the record moves (at most ten minutes). Claimers
//!   with the same filter (project, scope, labels, trusted seeders) take
//!   their tries in turn, first come first served; nothing is held while
//!   one waits, so a waiter never holds up a claimer of another filter.
//!
//! Reads are sifted through the caller's grants: a thread's own board is
//! read where no grant narrows `read`; an outside caller reads only the
//! channels a grant gives it `read` on.
//!
//! Members never post: the record refuses it, and this way in refuses it
//! before the record is asked.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use pill_proto::board::{BOARD_READ_THREADS_MOST, CLAIM_WAIT_MOST, READ_WAIT_MOST};
use pill_proto::command::Expect;
use pill_proto::places::escape_unseen;
use pill_proto::reads::{BoardGrantsExplain, BoardListChannels, BoardOnProject, BoardReadArgs, BoardSearchArgs, BoardStatsArgs, BoardTasksArgs};
use pill_proto::{
    actor_key, member_may, Actor, Applied, BoardPerm, BoardReason, BoardScope, BoardTaskClaim, ClaimGrant, Millis, Output, ProjectId, Rejected,
    Shown, TaskState, Thread, ThreadId,
};
use pill_record::{BoardQuery, ReadGate, RecordStore};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::deliverables::OnHeap;
use crate::keys::Keys;
use crate::reads::built_on_heap;
use crate::record::Record;
use crate::way_in::WayIn;

/// Calls let through at once.
pub const RATE_BURST: f64 = 20.0;
/// Calls a second after the burst.
pub const RATE_PER_SECOND: f64 = 5.0;
/// Past this many pacing buckets, full ones are let go.
const BUCKETS_KEPT: usize = 256;
/// The most grants kept of fenced commands that were done
/// ([`BoardHub::remember_settled`]).
const SETTLED_KEPT: usize = 512;
/// How long a done fenced command's grant is kept for its retries.
const SETTLED_FOR_MS: Millis = 60 * 60 * 1000;
/// The least time between two tries of a waiting call.
const TRY_EVERY: Duration = Duration::from_millis(200);

/// The version of how held claims are kept in `keys.db`. A hub that reads
/// another version keeps none of them, and writes over them only once a
/// claim of its own changes.
const CLAIMS_KEPT_VERSION: u32 = 1;

/// The held claims as kept in `keys.db`: the hub's own shape, apart from
/// the wire's `ClaimGrant`, so a change there never quietly drops them.
#[derive(Deserialize)]
struct StoredClaims {
    #[serde(default)]
    claims: Vec<StoredClaim>,
}

/// The version alone, read first: another version's claims are never
/// taken for garbled ones.
#[derive(Deserialize)]
struct StoredVersion {
    version: u32,
}

#[derive(Deserialize)]
struct StoredClaim {
    thread: ThreadId,
    seq: u64,
    epoch: u32,
    token: String,
    until: Millis,
    #[serde(default)]
    path: String,
}

impl Drop for StoredClaim {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.token);
    }
}

/// [`StoredClaims`] as written: borrowed, so no token is copied to write it.
#[derive(Serialize)]
struct StoringClaims<'a> {
    version: u32,
    claims: Vec<StoringClaim<'a>>,
}

#[derive(Serialize)]
struct StoringClaim<'a> {
    thread: &'a ThreadId,
    seq: u64,
    epoch: u32,
    token: &'a str,
    until: Millis,
    path: &'a str,
}

/// Whether a claim kept before a restart still holds, as the record says.
pub(crate) enum Restored {
    /// The record shows the thread holding it at that epoch, until then.
    Live(Millis),
    /// It does not: let go.
    Stale,
}

#[derive(Clone, Copy, Debug)]
struct Bucket {
    tokens: f64,
    at: Millis,
}

/// What the hub keeps of the board beside the record.
#[derive(Default)]
pub struct BoardHub {
    buckets: Mutex<HashMap<String, Bucket>>,
    /// Each thread's held claims, by task seq.
    claims: Mutex<HashMap<(ThreadId, u64), ClaimGrant>>,
    /// The lines claimers wait in, by project and scope.
    lines: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// `keys.db`, once attached: every change to `claims` is written there,
    /// sealed. Unattached (tests), claims are kept in memory only.
    store: OnceLock<Arc<Keys>>,
    /// Done once the claims kept before a start are read back and checked
    /// against the record.
    restored: tokio::sync::OnceCell<()>,
    /// The claim each fenced command that was done had filled in, by the
    /// command's id, and when it was done: the same command sent again
    /// (under its idempotency key, or as the same call) is filled the same
    /// way, so the record gives back what it did instead of `id_reused`,
    /// though the claim itself was let go. In memory only, a few and for an
    /// hour ([`SETTLED_KEPT`], [`SETTLED_FOR_MS`]).
    settled: Mutex<HashMap<String, (ClaimGrant, Millis)>>,
}

/// Lets go of claims whose lease passed; whether any was.
fn lapse(claims: &mut HashMap<(ThreadId, u64), ClaimGrant>, now: Millis) -> bool {
    let before = claims.len();
    claims.retain(|_, g| g.until > now);
    claims.len() != before
}

impl BoardHub {
    /// Takes one call from a caller's bucket, or says how long until one
    /// is let through.
    pub fn take(&self, who: &str, now: Millis) -> Result<(), u64> {
        let mut buckets = self.buckets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // A bucket that has filled up again is the same as none: let it go,
        // so callers that come and go leave nothing behind.
        if buckets.len() > BUCKETS_KEPT {
            buckets.retain(|_, b| b.tokens + (now - b.at).max(0) as f64 / 1000.0 * RATE_PER_SECOND < RATE_BURST);
        }
        let bucket = buckets.entry(who.to_owned()).or_insert(Bucket { tokens: RATE_BURST, at: now });
        let passed = (now - bucket.at).max(0) as f64 / 1000.0;
        bucket.tokens = (bucket.tokens + passed * RATE_PER_SECOND).min(RATE_BURST);
        bucket.at = now;
        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            return Ok(());
        }
        let short = 1.0 - bucket.tokens;
        Err(((short / RATE_PER_SECOND) * 1000.0).ceil().max(1.0) as u64)
    }

    /// Keeps a claim the record just granted. A grant with no token (a
    /// replayed command's, which the record keeps blanked) is not kept.
    pub fn keep(&self, thread: &ThreadId, grant: ClaimGrant, now: Millis) {
        let mut claims = self.claims();
        let mut changed = lapse(&mut claims, now);
        if !grant.token.is_empty() {
            claims.insert((thread.clone(), grant.seq), grant);
            changed = true;
        }
        if changed {
            self.save(&claims);
        }
    }

    /// A kept claim's lease was renewed to `until`: it is kept that long.
    /// The renewal gives no token again, so without this the token would be
    /// let go when the first lease would have ended.
    pub fn extend(&self, thread: &ThreadId, seq: u64, until: Millis, now: Millis) {
        let mut claims = self.claims();
        let mut changed = lapse(&mut claims, now);
        if let Some(grant) = claims.get_mut(&(thread.clone(), seq)) {
            if until > grant.until {
                grant.until = until;
                changed = true;
            }
        }
        if changed {
            self.save(&claims);
        }
    }

    /// A claim still held, until its lease passes.
    pub fn held(&self, thread: &ThreadId, seq: u64, now: Millis) -> Option<ClaimGrant> {
        let mut claims = self.claims();
        if lapse(&mut claims, now) {
            self.save(&claims);
        }
        claims.get(&(thread.clone(), seq)).cloned()
    }

    /// How many claims and pacing buckets are kept: for tests.
    pub fn kept(&self) -> (usize, usize) {
        (self.claims().len(), self.buckets.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len())
    }

    /// A claim settled, released or lost: let go, here and in `keys.db`.
    pub fn drop_claim(&self, thread: &ThreadId, seq: u64, now: Millis) {
        let mut claims = self.claims();
        let lapsed = lapse(&mut claims, now);
        if claims.remove(&(thread.clone(), seq)).is_some() || lapsed {
            self.save(&claims);
        }
    }

    /// A fenced command was refused `claim_lost` with `sent` as its token
    /// and epoch: the held claim is let go only when both were its own. An
    /// old token sent for a task the thread holds again, at a newer epoch,
    /// leaves the newer claim held; so does the held token sent with
    /// another epoch, or another token with the held epoch, both of which
    /// the record refuses whether or not the claim is still live.
    pub fn drop_lost(&self, thread: &ThreadId, seq: u64, sent: Option<(&str, u64)>, now: Millis) {
        let mut claims = self.claims();
        let mut changed = lapse(&mut claims, now);
        let key = (thread.clone(), seq);
        if sent.is_some_and(|(token, epoch)| claims.get(&key).is_some_and(|held| held.token == token && u64::from(held.epoch) == epoch)) {
            claims.remove(&key);
            changed = true;
        }
        if changed {
            self.save(&claims);
        }
    }

    /// Writes every change to the claims through to `keys.db` from now on,
    /// and reads back the claims kept there before (a restart): those whose
    /// lease has not passed, and that no claim kept since stands in for.
    /// What it read back is returned, to be checked against the record
    /// ([`BoardHub::settle_restored`]). Attaching again reads nothing.
    ///
    /// When `keys.db` cannot be read it is not attached, and what it keeps
    /// is left as it is: the next board command tries again.
    pub(crate) fn attach(&self, keys: &Arc<Keys>, now: Millis) -> Result<Vec<(ThreadId, ClaimGrant)>, String> {
        let mut claims = self.claims();
        if self.store.get().is_some() {
            return Ok(Vec::new());
        }
        let mut changed = false;
        let mut kept = Vec::new();
        if let Some(plain) = keys.load_board_claims()? {
            // An error is never printed: it can quote the value.
            let read = match serde_json::from_slice::<StoredVersion>(&plain) {
                Ok(StoredVersion { version: CLAIMS_KEPT_VERSION }) => serde_json::from_slice::<StoredClaims>(&plain).map(|stored| Some(stored.claims)).map_err(|_| ()),
                Ok(StoredVersion { version }) => {
                    eprintln!("pill-hub: the board's kept claims are of version {version}, not {CLAIMS_KEPT_VERSION}: none read back");
                    Ok(None)
                }
                Err(_) => Err(()),
            };
            match read {
                Ok(Some(claims)) => kept = claims,
                Ok(None) => {}
                Err(()) => {
                    eprintln!("pill-hub: the board's kept claims do not read: let go");
                    changed = true;
                }
            }
        }
        let mut back = Vec::new();
        for mut stored in kept {
            if stored.until <= now || stored.token.is_empty() {
                // Lapsed while the hub was down: kept no more.
                changed = true;
                continue;
            }
            let grant = ClaimGrant { seq: stored.seq, epoch: stored.epoch, token: std::mem::take(&mut stored.token), until: stored.until, path: std::mem::take(&mut stored.path) };
            match claims.entry((stored.thread.clone(), stored.seq)) {
                std::collections::hash_map::Entry::Vacant(free) => {
                    back.push((stored.thread.clone(), grant.clone()));
                    free.insert(grant);
                }
                // A claim kept since the start stands in for it.
                std::collections::hash_map::Entry::Occupied(_) => changed = true,
            }
        }
        let _ = self.store.set(keys.clone());
        changed |= lapse(&mut claims, now);
        // Claims kept in memory before it was attached are written now.
        if changed || claims.len() != back.len() {
            self.save(&claims);
        }
        Ok(back)
    }

    /// What the record says of the claims read back at a start: a live one
    /// is kept until its lease ends, a stale one let go. Only the claim read
    /// back is touched: one the thread was granted since stays.
    pub(crate) fn settle_restored(&self, checked: Vec<(ThreadId, ClaimGrant, Restored)>, now: Millis) {
        let mut claims = self.claims();
        let mut changed = lapse(&mut claims, now);
        for (thread, grant, verdict) in checked {
            let key = (thread, grant.seq);
            let Some(held) = claims.get_mut(&key) else { continue };
            if held.epoch != grant.epoch || held.token != grant.token {
                continue;
            }
            match verdict {
                Restored::Live(until) if until > now => {
                    if until != held.until {
                        held.until = until;
                        changed = true;
                    }
                }
                _ => {
                    claims.remove(&key);
                    changed = true;
                }
            }
        }
        if changed {
            self.save(&claims);
        }
    }

    /// Keeps the claims as they are now in `keys.db`, sealed; none kept is
    /// none left there. Called with the claims' lock held, so writes land
    /// in the order the changes were made. A failure is logged (never a
    /// token), and the claims are still held in memory.
    fn save(&self, claims: &HashMap<(ThreadId, u64), ClaimGrant>) {
        let Some(keys) = self.store.get() else { return };
        let kept = if claims.is_empty() {
            keys.clear_board_claims().map(|_| ())
        } else {
            let storing = StoringClaims {
                version: CLAIMS_KEPT_VERSION,
                claims: claims
                    .iter()
                    .map(|((thread, _), g)| StoringClaim { thread, seq: g.seq, epoch: g.epoch, token: &g.token, until: g.until, path: &g.path })
                    .collect(),
            };
            // Written once into room enough, so no copy of a token is left
            // behind unwiped by the buffer growing.
            let room = 64 + claims.values().map(|g| 160 + g.token.len() + g.path.len()).sum::<usize>();
            let mut plain = zeroize::Zeroizing::new(Vec::with_capacity(room));
            serde_json::to_writer(&mut *plain, &storing).map_err(|err| err.to_string()).and_then(|()| keys.save_board_claims(&plain))
        };
        if let Err(why) = kept {
            eprintln!("pill-hub: the board's held claims could not be kept: {why}");
        }
    }

    /// The claim a fenced command done under `id` had filled in, if it is
    /// still kept.
    pub fn settled_for(&self, id: &str, now: Millis) -> Option<ClaimGrant> {
        let settled = self.settled.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        settled.get(id).filter(|(_, at)| now - *at < SETTLED_FOR_MS).map(|(grant, _)| grant.clone())
    }

    /// A fenced command done under `id` had `grant` filled in: kept for its
    /// retries. Past [`SETTLED_FOR_MS`] or [`SETTLED_KEPT`], the oldest go.
    pub fn remember_settled(&self, id: &str, grant: ClaimGrant, now: Millis) {
        let mut settled = self.settled.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        settled.retain(|_, (_, at)| now - *at < SETTLED_FOR_MS);
        while settled.len() >= SETTLED_KEPT {
            let Some(oldest) = settled.iter().min_by_key(|(_, (_, at))| *at).map(|(id, _)| id.clone()) else { break };
            settled.remove(&oldest);
        }
        settled.insert(id.to_owned(), (grant, now));
    }

    fn claims(&self) -> std::sync::MutexGuard<'_, HashMap<(ThreadId, u64), ClaimGrant>> {
        self.claims.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn line(&self, key: String) -> Arc<tokio::sync::Mutex<()>> {
        let mut lines = self.lines.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // A line nobody waits in is let go.
        lines.retain(|_, line| Arc::strong_count(line) > 1);
        lines.entry(key).or_default().clone()
    }
}

fn rate_limited(retry_after: u64) -> Rejected {
    Rejected::Board {
        reason: BoardReason::RateLimited,
        message: format!("too many board calls at once: wait {retry_after} ms, or batch with `board.post_many`"),
        next: vec!["pill board post --many FILE".into()],
        retry_after: Some(retry_after),
    }
}

/// The settling commands that use a held claim. `board.task_move` does
/// wherever its caller holds one: filled in only then, and let go once it
/// moved, whichever way.
fn fences(name: &str) -> bool {
    matches!(name, "board.task_renew" | "board.task_complete" | "board.task_fail" | "board.task_block" | "board.task_release" | "board.task_move")
}

/// Whether a fenced command settles a task its caller holds, and so is not
/// held to the board's rate ("settling a held claim is never shaped"):
/// every one but a `board.task_move` that cancels, or that moves a task
/// to `ready` with no claim it carries (`held`, the claim filled in or
/// named), which unblocks or reopens and is shaped as `board.task_cancel`,
/// `_unblock` and `_reopen` are. A `ready` that carries a claim gives it
/// back, as `board.task_release` by its holder.
fn settles_held(name: &str, args: &Value, held: bool) -> bool {
    name != "board.task_move"
        || match args.get("to").and_then(Value::as_str) {
            Some("completed" | "failed" | "awaiting_approval" | "needs_input") => true,
            Some("ready") => held,
            _ => false,
        }
}

/// Fills a thread's held claim into a fenced command's arguments.
///
/// - Neither `claim` nor `token` names a token (missing, null or empty):
///   the held token and its epoch are filled in, and the empty spelling
///   dropped, so the two never both reach the record.
/// - One names a token and `epoch` is missing or null: the held epoch is
///   filled in only when that token is the one held. A held epoch is never
///   paired with another token.
///
/// Whether anything of the grant was filled in.
fn fill_claim(map: &mut serde_json::Map<String, Value>, grant: &ClaimGrant) -> bool {
    let named = |map: &serde_json::Map<String, Value>, key: &str| map.get(key).is_some_and(|v| !v.is_null() && v.as_str() != Some(""));
    if !named(map, "claim") && !named(map, "token") {
        map.remove("token");
        map.insert("claim".into(), json!(grant.token));
        map.insert("epoch".into(), json!(grant.epoch));
        return true;
    }
    for key in ["claim", "token"] {
        if map.contains_key(key) && !named(map, key) {
            map.remove(key);
        }
    }
    let sent = ["claim", "token"].iter().find_map(|key| map.get(*key).and_then(Value::as_str));
    if map.get("epoch").is_none_or(Value::is_null) && sent == Some(grant.token.as_str()) {
        map.insert("epoch".into(), json!(grant.epoch));
        return true;
    }
    false
}

/// A board command on its way in: shaped, its claim filled in, waited on
/// when it asks to wait, and its claim kept once it is answered. The record
/// is told what its sender `shown` the hub, as of any other command: who it
/// wakes keeps that mark.
pub(crate) async fn send(way: &WayIn, shown: Shown, actor: Actor, id: Option<String>, name: &str, mut args: Value, expect: Vec<Expect>) -> Result<Applied, Rejected> {
    if matches!(actor, Actor::Member { .. }) && !member_may(name) {
        let why = match pill_proto::board_perm_of(name) {
            Some(BoardPerm::Claim) => "members seed and settle tasks; agents hold the leases",
            _ => "members steer agents in their threads; the board takes posts from agents only",
        };
        return Err(Rejected::NotAllowed { reason: why.into() });
    }
    let thread = match &actor {
        Actor::Thread { thread } => Some(thread.clone()),
        _ => None,
    };
    // The claims kept before a start, read back before any is filled in
    // (once: `restore` reads `keys.db` a single time).
    if thread.is_some() {
        restore(way).await;
    }
    // A thread's own claim, filled in: for a command done before under the
    // same id, the claim it had then (let go since, or held again under a
    // newer epoch), so it is the same command again; else the one held.
    let fenced = fences(name).then(|| args.get("seq").and_then(Value::as_u64)).flatten();
    let mut filled: Option<ClaimGrant> = None;
    if let (Some(thread), Some(seq)) = (&thread, fenced) {
        let now = way.clock.now();
        let grant = id.as_deref().and_then(|id| way.board.settled_for(id, now)).filter(|grant| grant.seq == seq).or_else(|| way.board.held(thread, seq, now));
        if let (Some(map), Some(grant)) = (args.as_object_mut(), grant) {
            if fill_claim(map, &grant) {
                filled = Some(grant);
            }
        }
    }
    let settles = id.clone().zip(filled);
    // The token and epoch the command carries to the record, once filled in.
    let sent = fenced
        .and_then(|_| ["claim", "token"].iter().find_map(|key| args.get(*key).and_then(Value::as_str).filter(|t| !t.is_empty())))
        .zip(args.get("epoch").and_then(Value::as_u64))
        .map(|(token, epoch)| (token.to_owned(), epoch));
    // Shaped once the claim is known, so a move that gives back the
    // caller's own claim is never shaped.
    let shaped = matches!(actor, Actor::Thread { .. } | Actor::Outside { .. }) && !(fences(name) && settles_held(name, &args, sent.is_some())) && name != "board.mark_read";
    if shaped {
        way.board.take(&actor_key(&actor), way.clock.now()).map_err(rate_limited)?;
    }
    let answer = if name == "board.task_claim" {
        claim(way, shown, &actor, id, args, expect).await
    } else {
        way.send_now_shown(shown, actor.clone(), id, name, args, expect).await
    };
    if let Some(thread) = &thread {
        match &answer {
            Ok(applied) => {
                if let Output::Board { board } = &applied.output {
                    // A claim given back again has its token blanked: the
                    // one kept when it was made stays.
                    if let Some(grant) = board.claim.as_ref().filter(|_| !applied.replayed) {
                        way.board.keep(thread, grant.clone(), way.clock.now());
                    }
                    if let (Some(seq), Some(until), "board.task_renew") = (fenced, board.until, name) {
                        way.board.extend(thread, seq, until, way.clock.now());
                    }
                }
                // Kept before the claim is let go, for the same command
                // sent again.
                if let Some((id, grant)) = settles {
                    way.board.remember_settled(&id, grant, way.clock.now());
                }
                if let Some(seq) = fenced.filter(|_| name != "board.task_renew") {
                    way.board.drop_claim(thread, seq, way.clock.now());
                }
            }
            Err(Rejected::Board { reason: BoardReason::ClaimLost, .. }) => {
                if let Some(seq) = fenced {
                    way.board.drop_lost(thread, seq, sent.as_ref().map(|(token, epoch)| (token.as_str(), *epoch)), way.clock.now());
                }
            }
            Err(_) => {}
        }
    }
    answer
}

/// Reads back, once, the claims kept in `keys.db` before this start, and
/// keeps only those the record still shows their thread holding at that
/// epoch. Where the record cannot be read they are kept as they are: the
/// record checks every token it is given anyway. Where `keys.db` cannot
/// be read nothing is read back, and the next board command tries again.
async fn restore(way: &WayIn) {
    let done = way
        .board
        .restored
        .get_or_try_init(|| async {
            let back = way.board.attach(&way.keys, way.clock.now())?;
            if back.is_empty() {
                return Ok::<(), String>(());
            }
            let now = way.clock.now();
            let mut by_thread: HashMap<ThreadId, Vec<ClaimGrant>> = HashMap::new();
            for (thread, grant) in back {
                by_thread.entry(thread).or_default().push(grant);
            }
            let mut checked = Vec::new();
            for (thread, grants) in by_thread {
                let id = thread.clone();
                let leases = way
                    .record
                    .read(move |store| {
                        let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok(None) };
                        let Some(project) = row.project else { return Ok(None) };
                        store.board_leases(&project, Some(&id), now).map(Some)
                    })
                    .await;
                match leases {
                    Ok(leases) => {
                        let leases = leases.unwrap_or_default();
                        for grant in grants {
                            let verdict = leases
                                .iter()
                                .find(|l| l.seq == grant.seq && l.epoch == grant.epoch && l.holder == thread)
                                .map_or(Restored::Stale, |l| Restored::Live(l.until));
                            checked.push((thread.clone(), grant, verdict));
                        }
                    }
                    Err(why) => eprintln!("pill-hub: the claims of {thread} kept as they are: {why}"),
                }
            }
            way.board.settle_restored(checked, now);
            Ok(())
        })
        .await;
    if let Err(why) = done {
        eprintln!("pill-hub: the board's kept claims are not read back yet: {why}");
    }
}

/// A claim, waited for when it asks to and nothing is ready. Its `wait` is
/// the hub's alone and never goes to the record (B93): a node sends a long
/// poll again after a reconnect asking only for the wait it has left, and
/// that must be the same command under the same id, never `id_reused`.
async fn claim(way: &WayIn, shown: Shown, actor: &Actor, id: Option<String>, mut args: Value, expect: Vec<Expect>) -> Result<Applied, Rejected> {
    let asked: BoardTaskClaim = crate::tool_args::from_args(args.clone()).map_err(|err| Rejected::invalid(format!("`board.task_claim`: {err}")))?;
    if let Some(map) = args.as_object_mut() {
        map.remove("wait");
    }
    let wait = asked.wait.unwrap_or(0).min(CLAIM_WAIT_MOST);
    if wait == 0 || asked.seq.is_some() {
        return way.send_now_shown(shown, actor.clone(), id, "board.task_claim", args, expect).await;
    }
    let deadline = crate::call_hold::until(tokio::time::Instant::now() + Duration::from_secs(u64::from(wait)));
    let project = match reader(&way.record, actor, asked.project.clone()).await {
        Ok(who) => who.project,
        // Refused as the record refuses it.
        Err(_) => return way.send_now_shown(shown, actor.clone(), id, "board.task_claim", args, expect).await,
    };
    let key = line_key(&project, &asked);
    claim_in_line(&way.board, key, deadline, way.record.follow(), |_| {
        // Every try under the one id: a refused one is not kept, so the
        // next try is the same command again, and the try that claims is
        // kept under the id the call gave. The same claim asked for again
        // (its idempotency key, or the call sent again) is that claim.
        way.send_now_shown(shown.clone(), actor.clone(), id.clone(), "board.task_claim", args.clone(), expect.clone())
    })
    .await
}

/// Which line a waiting claim is in: its whole filter, so claimers of
/// other roles or labels never wait behind it.
fn line_key(project: &ProjectId, asked: &BoardTaskClaim) -> String {
    let mut labels = asked.labels.clone();
    labels.sort();
    let mut from = asked.from.clone();
    from.sort();
    format!("{project}|{}|{}|{}", asked.ready.as_deref().unwrap_or("*"), labels.join("&"), from.join("&"))
}

/// Tries a claim until it is not `nothing_ready` or the deadline passes,
/// again each time the record moves (and every few seconds). Only the try
/// itself is taken in turn with the claimers of the same line: the wait in
/// between holds nothing, so no claimer of any line is held up by it.
pub(crate) async fn claim_in_line<A, T, F, Fut>(hub: &BoardHub, key: String, deadline: tokio::time::Instant, mut follow: tokio::sync::watch::Receiver<T>, mut attempt: F) -> Result<A, Rejected>
where
    F: FnMut(u32) -> Fut,
    Fut: std::future::Future<Output = Result<A, Rejected>>,
{
    let line = hub.line(key);
    let mut tries = 0u32;
    loop {
        let answer = {
            // First come, first served among this line's tries; past the
            // deadline it tries once anyway.
            let _turn = tokio::time::timeout_at(deadline, line.clone().lock_owned()).await.ok();
            attempt(tries).await
        };
        tries += 1;
        match &answer {
            Err(Rejected::Board { reason: BoardReason::NothingReady, .. }) if tokio::time::Instant::now() < deadline => {}
            _ => return answer,
        }
        // Tried again when the record moves (a release, a lapse, a new
        // task), and every few seconds besides.
        let moved = tokio::time::timeout_at(deadline.min(tokio::time::Instant::now() + Duration::from_secs(5)), follow.changed()).await;
        if matches!(moved, Ok(Err(_))) {
            return answer;
        }
        tokio::time::sleep(TRY_EVERY).await;
    }
}

// --------------------------------------------------------------- reads

const OWN: &str = "a thread reads its own project's board";

/// Who is reading: the project they read, the handle `me` stands for, and
/// what of the board their grants let them read.
struct Reader {
    project: ProjectId,
    me: Option<String>,
    thread: Option<ThreadId>,
    gate: ReadGate,
}

const NO_READ: &str = "read on this board is not granted to this caller";

/// What the owner's own thread outside projects may do on a project's
/// board by default, and at most whatever a grant says.
const FROM_OUTSIDE: &str = "read, post and label on a board it works on from outside its project; no claims, channel or task admin, or grants, whatever a grant says";
const OUTSIDE_PERMS: [pill_proto::BoardPerm; 3] = [pill_proto::BoardPerm::Read, pill_proto::BoardPerm::Post, pill_proto::BoardPerm::Label];

/// The project a thread works in: `Ok(None)` for a caller that is not a
/// thread.
/// What a `sandboxes.list` read is decided by, read at once: the
/// workspace, the work's effective target (its thread's, else its
/// project's, else the workspace's) and, for a thread, its project and
/// that project's name (`Some(None)`: a thread outside any project).
pub(crate) struct ListScope {
    pub ws: pill_proto::Workspace,
    pub target: Option<pill_proto::targets::ExecTarget>,
    pub own: Option<Option<(ProjectId, String)>>,
    /// A thread's work as a provider's reach weighs it; none for the
    /// member, who sees every provider (`sandbox_jobs::list_provider_for`).
    pub reaching: Option<pill_proto::Reaching>,
}

/// The scope of a `sandboxes.list` read by `actor`. The inner error: no
/// workspace, a thread the record does not have, or a caller that is
/// neither a thread nor who sees every provider (the member, the hub).
pub(crate) fn list_scope(store: &pill_record::SqliteStore, actor: &Actor) -> Result<Result<ListScope, String>, pill_record::StoreError> {
    let Some(ws) = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)? else { return Ok(Err("no workspace".into())) };
    let thread = match actor {
        Actor::Thread { thread } => match store.find::<Thread>(thread.as_str())? {
            Some(row) => Some(row),
            None => return Ok(Err(format!("thread {thread} does not exist"))),
        },
        Actor::Member { .. } | Actor::Hub => None,
        Actor::Routine { .. } | Actor::Outside { .. } | Actor::Page { .. } => return Ok(Err("a sandbox provider's list is read by the member or a thread".into())),
    };
    let project = match thread.as_ref().and_then(|t| t.project.as_ref()) {
        Some(p) => store.find::<pill_proto::Project>(p.as_str())?,
        None => None,
    };
    let target = match &thread {
        Some(row) => crate::targets::effective_named(store, row, project.as_ref().and_then(|p| p.target.as_ref()), ws.default_target.as_ref())?,
        None => pill_proto::targets::effective(None, project.as_ref().and_then(|p| p.target.as_ref()), ws.default_target.as_ref()),
    };
    let reaching = match &thread {
        Some(row) => Some(crate::reach::reaching(store, row)?),
        None => None,
    };
    let own = thread.map(|t| t.project.map(|id| (id, project.map(|p| p.name).unwrap_or_default())));
    Ok(Ok(ListScope { ws, target, own, reaching }))
}

/// The sandboxes the hub's heavy jobs made at `provider` and still note
/// (`sandbox-jobs.json`): none when the ledger is missing or unreadable.
pub(crate) fn leased_for(ledger: &crate::sandboxes::Ledger, provider: &pill_proto::SandboxProviderId) -> Vec<crate::sandboxes::Leased> {
    let here = provider.to_string();
    ledger.all().into_iter().filter(|l| l.provider == here).collect()
}

/// What the record says of the threads `threads` and `named` name, and of
/// each job sandbox `leased` (its job's command and thread, and that
/// thread's title and project), read at once. A job the record no longer
/// has gives its sandbox and job alone. `now`: a running job's sandbox is
/// at work now.
pub(crate) fn member_facts(
    store: &pill_record::SqliteStore,
    threads: &[ThreadId],
    named: &[String],
    leased: Vec<crate::sandboxes::Leased>,
    now: Millis,
) -> Result<(HashMap<String, crate::sandboxes::ThreadFacts>, Vec<crate::sandboxes::BoundJob>), pill_record::StoreError> {
    /// A thread's title and project, once each.
    fn look(store: &pill_record::SqliteStore, id: &str, facts: &mut HashMap<String, crate::sandboxes::ThreadFacts>) -> Result<(), pill_record::StoreError> {
        if facts.contains_key(id) {
            return Ok(());
        }
        if let Some(row) = store.find::<Thread>(id)? {
            let title = Some(row.title.trim().to_owned()).filter(|t| !t.is_empty());
            facts.insert(id.to_owned(), crate::sandboxes::ThreadFacts { title, project: row.project.map(|p| p.to_string()) });
        }
        Ok(())
    }
    let mut facts: HashMap<String, crate::sandboxes::ThreadFacts> = HashMap::new();
    for thread in threads {
        look(store, thread.as_str(), &mut facts)?;
    }
    for thread in named {
        look(store, thread, &mut facts)?;
    }
    let mut jobs = Vec::new();
    for l in leased {
        let job = store.find::<pill_proto::Job>(&l.job)?;
        let thread = job.as_ref().map(|j| j.thread.to_string());
        if let Some(t) = &thread {
            look(store, t, &mut facts)?;
        }
        let of = thread.as_ref().and_then(|t| facts.get(t)).cloned().unwrap_or_default();
        jobs.push(crate::sandboxes::BoundJob {
            sandbox: l.sandbox,
            job: l.job,
            job_name: job.as_ref().map(|j| crate::sandboxes::job_name_from_command(&j.command)).filter(|n| !n.is_empty()),
            thread,
            thread_title: of.title,
            project: of.project,
            last_active_at: job.as_ref().map(|j| if j.state == pill_proto::JobState::Running { now } else { j.ended.or(j.started).unwrap_or(j.at) }),
        });
    }
    Ok((facts, jobs))
}

/// Of the sandboxes `listed` at `provider`, those a job made to keep and
/// asked to go without background snapshots (`snapshots: false`): a stop
/// erases each. Read from the job that made it, which says so for as long as
/// it is there: by the ledger's note of it (`leased`) while that job runs,
/// before its row says which sandbox it got, and by the row once it does,
/// whatever became of the job, the note or the hub since, or whichever job
/// runs in it now. Never one its job does not keep, nor one kept with its
/// snapshots on.
fn without_snapshots(store: &pill_record::SqliteStore, provider: &pill_proto::SandboxProviderId, leased: &[crate::sandboxes::Leased], listed: &[String]) -> Result<HashSet<String>, pill_record::StoreError> {
    let asked = |job: &pill_proto::Job| job.sandbox.as_ref().is_some_and(|s| s.sandbox.is_none() && s.keep && s.without_snapshots());
    let mut off = HashSet::new();
    for id in listed {
        let mut made = false;
        for l in leased.iter().filter(|l| l.kept && &l.sandbox == id) {
            made |= store.find::<pill_proto::Job>(&l.job)?.is_some_and(|job| asked(&job));
        }
        if made || store.kept_sandbox_jobs(id)?.iter().any(|job| job.kept_sandbox(provider, id) && asked(job)) {
            off.insert(id.clone());
        }
    }
    Ok(off)
}

/// Which of a provider's listed sandboxes (`items`) a project's thread may
/// be told the job of: of the ledger's (`leased`), those the provider lists
/// now; and, by id, the sandboxes listed under one of the thread's project
/// labels (`labels`, its name or id) the ledger notes no job in, for
/// [`kept_leases`] to look up. Never a sandbox a thread has as its own
/// (`own`, read once from the provider's bindings): its binding says whose
/// it is.
pub(crate) fn thread_job_candidates(mut leased: Vec<crate::sandboxes::Leased>, items: &[Value], own: &HashSet<String>, labels: &[String]) -> (Vec<crate::sandboxes::Leased>, Vec<String>) {
    leased.retain(|l| !own.contains(&l.sandbox) && items.iter().any(|i| i["id"].as_str() == Some(l.sandbox.as_str())));
    let unleased = items
        .iter()
        .filter(|i| i["project"].as_str().is_some_and(|p| !p.is_empty() && labels.iter().any(|l| l == p)))
        .filter_map(|i| i["id"].as_str().filter(|id| !id.is_empty()))
        .filter(|id| !own.contains(*id) && !leased.iter().any(|l| l.sandbox == *id))
        .map(str::to_owned)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    (leased, unleased)
}

/// Each of `sandboxes` (listed by `provider`, its job not in the ledger)
/// as the newest job that made and keeps it there and has not destroyed it
/// says (`Job::keeps_sandbox`): a `job_start` with `keep` whose answer was
/// lost is found again by its sandbox once its job has ended. One no such
/// job keeps is left out; [`agent_jobs`] decides who may be told it.
pub(crate) fn kept_leases(store: &pill_record::SqliteStore, provider: &pill_proto::SandboxProviderId, sandboxes: Vec<String>) -> Result<Vec<crate::sandboxes::Leased>, pill_record::StoreError> {
    let mut leased = Vec::new();
    for sandbox in sandboxes {
        let newest = store.kept_sandbox_jobs(&sandbox)?.into_iter().filter(|j| j.keeps_sandbox(provider, &sandbox)).max_by_key(|j| (j.at, j.id.to_string()));
        if let Some(job) = newest {
            leased.push(crate::sandboxes::Leased { provider: provider.to_string(), sandbox, job: job.id.to_string(), doomed: false, kept: true });
        }
    }
    Ok(leased)
}

/// The job sandboxes of `leased` a project's thread (`caller`, in
/// `project`) is told whose they are: each whose job the record has, run
/// for a thread of `project` that the caller sees (as `may_read_job` lets a
/// peer in its own project read a job: never one across a sealed wall),
/// with that job's command, thread and title. Anything else (another
/// project's, a sealed thread's, a job the record no longer has, a caller
/// it does not have) is bound to nothing: fail closed. The caller's sight
/// is read only when some job could be its to see, and then for those
/// jobs' threads alone ([`crate::reads::sight_among`]), never every thread
/// of the record.
pub(crate) fn agent_jobs(store: &pill_record::SqliteStore, caller: &ThreadId, project: &ProjectId, leased: Vec<crate::sandboxes::Leased>) -> Result<Vec<crate::sandboxes::BoundJob>, pill_record::StoreError> {
    let mut candidates = Vec::new();
    for l in leased {
        let Some(job) = store.find::<pill_proto::Job>(&l.job)? else { continue };
        let Some(row) = store.find::<Thread>(job.thread.as_str())? else { continue };
        if row.project.as_ref() != Some(project) {
            continue;
        }
        candidates.push((l, job, row));
    }
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    let Some(me) = store.find::<Thread>(caller.as_str())? else { return Ok(Vec::new()) };
    if me.project.as_ref() != Some(project) {
        return Ok(Vec::new());
    }
    let sight = crate::reads::sight_among(store, &me, candidates.iter().map(|(_, _, row)| row.id.clone()))?;
    Ok(candidates
        .into_iter()
        .filter(|(_, _, row)| sight.sees_thread(row))
        .map(|(l, job, row)| crate::sandboxes::BoundJob {
            sandbox: l.sandbox,
            job: l.job,
            // Secrets in it (a URL's credentials) never told to a peer.
            job_name: Some(crate::sandboxes::job_name_from_command(&pill_proto::userinfo::redact(&job.command))).filter(|n| !n.is_empty()),
            thread: Some(row.id.to_string()),
            thread_title: Some(row.title.trim().to_owned()).filter(|t| !t.is_empty()),
            project: None,
            last_active_at: None,
        })
        .collect())
}

/// Of the threads a provider's items name (`named`), those a project's
/// thread (`caller`, in `project`) sees: the caller's sight read for those
/// threads alone ([`crate::reads::sight_among`]), and of `project` alone
/// (as [`agent_jobs`]): so a thread of its own project across a sealed
/// wall (a straddler under a sealed parent), another project's thread
/// (open or sealed), a thread the record does not have, or any thread at
/// all for a caller it does not have or of another project, is not among
/// them: fail closed.
pub(crate) fn agent_seen_threads(store: &pill_record::SqliteStore, caller: &ThreadId, project: &ProjectId, named: Vec<ThreadId>) -> Result<HashSet<ThreadId>, pill_record::StoreError> {
    let mut candidates = Vec::new();
    for id in named.into_iter().collect::<HashSet<_>>() {
        let Some(row) = store.find::<Thread>(id.as_str())? else { continue };
        if row.project.as_ref() == Some(project) {
            candidates.push(row.id);
        }
    }
    if candidates.is_empty() {
        return Ok(HashSet::new());
    }
    let Some(me) = store.find::<Thread>(caller.as_str())? else { return Ok(HashSet::new()) };
    if me.project.as_ref() != Some(project) {
        return Ok(HashSet::new());
    }
    let sight = crate::reads::sight_among(store, &me, candidates.iter().cloned())?;
    Ok(candidates.into_iter().filter(|t| sight.sees_thread_id(t)).collect())
}

/// Puts `threads_running` on each provider of a `sandbox_jobs` status: how
/// many threads' sandboxes run there now (`counts`, [`ThreadVms::running`]),
/// zero where none do. Counts alone: no thread, title or project. Only
/// with counts read: where they could not be, a provider says none, and
/// its row falls back to what it has.
///
/// [`ThreadVms::running`]: crate::sandbox_links::ThreadVms::running
fn annotate_threads_running(status: &mut Value, counts: &HashMap<pill_proto::SandboxProviderId, crate::sandbox_links::ThreadVms>) {
    let Some(providers) = status.get_mut("providers").and_then(Value::as_array_mut) else { return };
    for provider in providers.iter_mut().filter_map(Value::as_object_mut) {
        let n = provider.get("id").and_then(Value::as_str).and_then(|id| counts.iter().find(|(p, _)| p.as_str() == id)).map_or(0, |(_, c)| c.running);
        provider.insert("threads_running".into(), Value::from(n));
    }
}

/// What the member's list of a provider's active sandboxes is told beside
/// the provider's own list (`items`): the threads' sandboxes the hub keeps
/// there (`links`), the sandboxes its heavy jobs run in (`ledger`, the
/// hub's `sandbox-jobs.json`), and every thread those and the items name,
/// each with its title and project as the record has them now
/// ([`member_facts`]); and which of the items a job made without background
/// snapshots ([`without_snapshots`]), where the provider offers that
/// ([`crate::sandboxes::Sandboxes::takes_ephemeral`], asked only when there
/// is one, and no later than `until`: not known by then, none is said).
/// Only the workspace's owner (`member`) is told a sandbox's link and
/// whether it takes terminals: a terminal is the owner's alone
/// ([`crate::terminals`]).
async fn member_bindings(record: &Record, places: &crate::places::Places, member: &pill_proto::MemberId, links: Option<&crate::sandbox_links::SandboxLinks>, provider: &pill_proto::SandboxProvider, items: &[Value], until: Option<tokio::time::Instant>) -> Result<crate::sandboxes::MemberBindings, String> {
    use crate::sandbox_links::BindingState;
    let ledger = crate::sandboxes::Ledger::new(places.config.data.join("sandbox-jobs.json"));
    let kept = links.map(|l| l.list_bindings(&provider.id)).unwrap_or_default();
    let leased = leased_for(&ledger, &provider.id);
    let named: Vec<String> = items.iter().filter_map(crate::sandboxes::named_thread).collect();
    // A thread's own sandbox is never a job's.
    let listed: Vec<String> = items.iter().filter_map(|i| i["id"].as_str()).filter(|id| !kept.iter().any(|b| b.sandbox_id == *id)).map(str::to_owned).collect();
    if kept.is_empty() && leased.is_empty() && named.is_empty() && listed.is_empty() {
        return Ok(crate::sandboxes::MemberBindings::default());
    }
    let threads: Vec<ThreadId> = kept.iter().map(|b| b.thread.clone()).collect();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as Millis).unwrap_or(0);
    let member = pill_proto::Actor::Member { member: member.clone() };
    let on = provider.id.clone();
    let ((facts, jobs), mut snapshots_off, owner) = record
        .read(move |store| {
            let owner = crate::integrations::is_owner(store, &member)?;
            let off = without_snapshots(store, &on, &leased, &listed)?;
            Ok((member_facts(store, &threads, &named, leased, now)?, off, owner))
        })
        .await
        .map_err(store_err)?;
    if !snapshots_off.is_empty() {
        let takes = places.sandboxes.takes_ephemeral(provider);
        let takes = match until {
            Some(until) => tokio::time::timeout_at(until, takes).await.unwrap_or(false),
            None => takes.await,
        };
        if !takes {
            snapshots_off.clear();
        }
    }
    let threads = kept
        .into_iter()
        .map(|b| {
            let of = facts.get(b.thread.as_str()).cloned().unwrap_or_default();
            crate::sandboxes::BoundSandbox {
                project: of.project,
                thread_title: of.title,
                id: b.sandbox_id,
                thread: b.thread.to_string(),
                state: match b.state {
                    BindingState::Sleeping => "sleeping",
                    BindingState::Creating | BindingState::Waking => "starting",
                    _ => "running",
                },
                last_active_at: b.last_active_at,
                node_id: owner.then_some(b.link),
                terminal_pty: owner && b.terminal_pty,
            }
        })
        .collect();
    Ok(crate::sandboxes::MemberBindings { threads, jobs, named: facts, snapshots_off })
}

/// How long each provider has to answer a list that asks several at once,
/// unless set (`Config::sandbox_list_each_ms`).
pub(crate) const LIST_EACH_WITHIN: std::time::Duration = std::time::Duration::from_secs(20);

/// How long each provider has to answer a list that asks several at once:
/// what is set, and never past three quarters of the hub's own deadline for
/// a read ([`crate::tools::read_deadline_for`]), so one that hangs is said
/// beside the others' sandboxes before the whole read is given up.
fn list_each_within(config: &crate::Config) -> std::time::Duration {
    std::time::Duration::from_millis(config.sandbox_list_each_ms).min(crate::tools::read_deadline_for(config.tool_wait_ms) * 3 / 4)
}

/// `provider`'s own live items and whether they were cut at their most, or
/// why it gave none, naming it. Given `within`, one that has not answered by
/// then gave none: its plugin is stopped as the read is dropped.
async fn provider_items(places: &crate::places::Places, provider: &pill_proto::SandboxProvider, within: Option<std::time::Duration>) -> Result<(Vec<Value>, bool), String> {
    let read = places.sandboxes.member_items(provider);
    let got = match within {
        Some(within) => tokio::time::timeout(within, read).await.unwrap_or_else(|_| Err(format!("list: no answer within {} s", within.as_secs_f64()))),
        None => read.await,
    };
    got.map_err(|why| crate::sandboxes::not_listed(provider, false, &why))
}

/// `member`'s live list of `provider`, before it is merged: its own items,
/// whether they were cut at their most, and what the hub knows beside them.
async fn member_live(record: &Record, places: &crate::places::Places, member: &pill_proto::MemberId, provider: &pill_proto::SandboxProvider, within: Option<std::time::Duration>) -> Result<(Vec<Value>, bool, crate::sandboxes::MemberBindings), String> {
    let links = places.sandbox_links()?;
    let until = within.map(|within| tokio::time::Instant::now() + within);
    let (items, capped) = provider_items(places, provider, within).await?;
    let bindings = member_bindings(record, places, member, links.as_deref(), provider, &items, until).await?;
    Ok((items, capped, bindings))
}

/// A provider's live list as a project's thread is about to be shown it:
/// the raw items, the jobs it may read of there, and the threads it sees.
struct ThreadLive {
    items: Vec<Value>,
    capped: bool,
    jobs: Vec<crate::sandboxes::BoundJob>,
    seen: HashSet<ThreadId>,
}

/// Whether `provider` has no live list for the member: it lists nothing of
/// its own, runs no thread, and holds no thread's sandbox (`bindings`) from
/// when it did.
fn lists_none(provider: &pill_proto::SandboxProvider, bindings: &crate::sandboxes::MemberBindings) -> bool {
    !provider.fields.live_sandboxes && !provider.supports_threads() && bindings.threads.is_empty()
}

/// Reads [`ThreadLive`] of `provider` for `caller`, a thread of `project`,
/// which the provider's items name by any of `labels` (its name or its id).
async fn thread_live(record: &Record, places: &crate::places::Places, provider: &pill_proto::SandboxProvider, caller: &ThreadId, project: &ProjectId, labels: &[String], within: Option<std::time::Duration>) -> Result<ThreadLive, String> {
    let (items, capped) = provider_items(places, provider, within).await?;
    // Its own project's job sandboxes, told whose they are where the
    // thread may read that job (never across a sealed wall), before
    // the list is searched and paged.
    let ledger = crate::sandboxes::Ledger::new(places.config.data.join("sandbox-jobs.json"));
    // Only those the provider lists now: no other is bound to any item.
    // Never a thread's own sandbox; one of its project the ledger notes no
    // job in is looked up as a job kept it.
    let own: HashSet<String> = places.sandbox_links()?.map(|l| l.list_bindings(&provider.id).into_iter().map(|b| b.sandbox_id).collect()).unwrap_or_default();
    let (leased, unleased) = thread_job_candidates(leased_for(&ledger, &provider.id), &items, &own, labels);
    // Each thread the provider names (its `thread`, or a `thr_` /
    // `thr-` in its `id`, `name` or `image`: boat.dev's `pill-thr_…`,
    // Instabox's and Blaxel's `pill-thr-…`) is kept on the page only
    // where the caller sees it: `thread`, `name` and `image` scrubbed
    // of one it does not, an item whose `id` names one dropped; never
    // one across a sealed wall, never by `q` ([`agent_seen_threads`]).
    let named: Vec<ThreadId> = items.iter().flat_map(crate::sandboxes::threads_named).collect();
    let (jobs, seen) = if leased.is_empty() && unleased.is_empty() && named.is_empty() {
        (Vec::new(), HashSet::new())
    } else {
        let (caller, of, at) = (caller.clone(), project.clone(), provider.id.clone());
        record
            .read(move |store| {
                let mut leased = leased;
                if !unleased.is_empty() {
                    leased.extend(kept_leases(store, &at, unleased)?);
                }
                let jobs = if leased.is_empty() { Vec::new() } else { agent_jobs(store, &caller, &of, leased)? };
                Ok((jobs, agent_seen_threads(store, &caller, &of, named)?))
            })
            .await
            .map_err(store_err)?
    };
    Ok(ThreadLive { items, capped, jobs, seen })
}

/// A live `sandboxes.list` naming no provider, where several reach the work:
/// all of them asked at once, on one page
/// ([`crate::sandboxes::page_of_several`]). None where that is not how it is
/// answered: one provider or none in reach, none in reach that lists to this
/// caller (for the member, nor holds a thread's sandbox), or a caller that is
/// neither the member nor a project's thread. Only providers in reach are
/// ever asked or named, and each has only so long to answer
/// ([`list_each_within`]).
async fn list_several(record: &Record, places: &crate::places::Places, actor: &Actor, scope: &ListScope, asked: &pill_proto::reads::SandboxesList) -> Option<Result<Value, String>> {
    let live = pill_proto::reads::SandboxList::Live;
    let reached: Vec<&pill_proto::SandboxProvider> = scope.ws.sandbox_providers.iter().filter(|p| pill_proto::targets::provider_covers(scope.reaching.as_ref(), p)).collect();
    if reached.len() < 2 {
        return None;
    }
    let mut asked = asked.clone();
    let within = Some(list_each_within(&places.config));
    match (actor, &scope.own) {
        (Actor::Member { member }, None) => {
            // One that lists nothing now may still hold threads' sandboxes
            // from when it ran them: shown, as when it is named.
            let links = places.sandbox_links_here();
            let holds = |p: &pill_proto::SandboxProvider| links.as_ref().is_some_and(|links| !links.list_bindings(&p.id).is_empty());
            if !reached.iter().any(|p| p.fields.live_sandboxes || p.supports_threads() || holds(p)) {
                return None;
            }
            let parts = futures_util::future::join_all(reached.into_iter().map(|p| async move {
                let got = member_live(record, places, member, p, within).await.and_then(|(items, capped, bindings)| {
                    if lists_none(p, &bindings) {
                        return Err(format!("{} reports a count of its sandboxes, not a list", p.name));
                    }
                    Ok((crate::sandboxes::merged(items, bindings, p.effective_capabilities().resume), capped))
                });
                (p, got)
            }))
            .await;
            Some(crate::sandboxes::page_of_several(parts, &asked, true))
        }
        (Actor::Thread { thread }, Some(Some((project, name)))) => {
            if !reached.iter().any(|p| p.fields.live_sandboxes && thread_list_refusal(live, p).is_none()) {
                return None;
            }
            let labels = [name.clone(), project.to_string()];
            let labels = &labels;
            let parts = futures_util::future::join_all(reached.into_iter().map(|p| async move {
                if let Some(why) = thread_list_refusal(live, p) {
                    return (p, Err(why));
                }
                if !p.fields.live_sandboxes {
                    return (p, Err(format!("{} reports a count of its sandboxes, not a list", p.name)));
                }
                let got = thread_live(record, places, p, thread, project, labels, within).await;
                (p, got.map(|l| (crate::sandboxes::of_project(crate::sandboxes::thread_items(l.items, &l.jobs, &l.seen), labels), l.capped)))
            }))
            .await;
            // Each provider's are its own project's already, by whichever
            // word that provider has for it.
            asked.project = None;
            Some(crate::sandboxes::page_of_several(parts, &asked, false).map(|mut page| {
                page["projects"] = json!([project]);
                page
            }))
        }
        _ => None,
    }
}

/// Why a project's thread is refused a `sandboxes.list`, if it is. Warm
/// bases are the workspace's, never one project's, so only the member
/// lists them; live sandboxes need a provider that says which project
/// each is for. A warm refusal points to `live` only where that answers.
fn thread_list_refusal(list: pill_proto::reads::SandboxList, provider: &pill_proto::SandboxProvider) -> Option<String> {
    const WARM: &str = "warm bases are workspace-wide, not per-project: only the member lists them";
    match (list, provider.fields.owning_thread) {
        (pill_proto::reads::SandboxList::Warm, true) => Some(format!("{WARM} (use list: \"live\" to see this project's active sandboxes)")),
        (pill_proto::reads::SandboxList::Warm, false) => Some(format!("{WARM}, and {} does not say which project a sandbox is for: a thread sees none of its sandboxes", provider.name)),
        (pill_proto::reads::SandboxList::Live, false) => Some(format!("{} does not say which project a sandbox is for: a thread sees none of its sandboxes", provider.name)),
        (pill_proto::reads::SandboxList::Live, true) => None,
    }
}

/// Who reads a project's board, and what of it: on the short readers
/// ([`Record::read_fast`]), since each is look-ups by key (the thread, the
/// owner's workspace and the thread's parents, `assistant_is_owners`) and
/// the board's grants by their project. A thread's is one snapshot, never
/// two or three turns in the shared readers' queue behind long reads.
async fn reader(record: &Record, actor: &Actor, asked: Option<ProjectId>) -> Result<Reader, String> {
    let Actor::Thread { thread } = actor else {
        let project = asked.ok_or("name the project whose board to read: `project`")?;
        let (at, by) = (project.clone(), actor.clone());
        let gate = record.read_fast(move |store| store.board_read_gate(&at, &by)).await.map_err(|err| err.to_string())?;
        if !gate.any() {
            return Err(NO_READ.into());
        }
        return Ok(Reader { project, me: None, thread: None, gate });
    };
    let (id, by) = (thread.clone(), actor.clone());
    record
        .read_fast(move |store| {
            let Some(row) = store.find::<Thread>(id.as_str())? else {
                return Ok(Err(format!("thread {id} does not exist")));
            };
            let project = match row.project.clone() {
                // The owner's own thread outside projects (his assistant
                // thread, a run of a routine of his) reads any project's
                // board it may see, named by `project`; the record refuses a
                // missing project and one across a sealed compartment alike
                // (`board::read_gate`).
                None => {
                    if !store.assistant_is_owners(&row)? {
                        return Ok(Err("a thread outside any project has no board".into()));
                    }
                    match asked {
                        Some(project) => project,
                        None => return Ok(Err("name the project whose board to read: `project`".into())),
                    }
                }
                Some(own) => {
                    if asked.is_some_and(|asked| asked != own) {
                        return Ok(Err(OWN.into()));
                    }
                    own
                }
            };
            let gate = store.board_read_gate(&project, &by)?;
            Ok(Ok(Reader { project, me: Some(row.handle).filter(|h| !h.is_empty()), thread: Some(row.id), gate }))
        })
        .await
        .map_err(|err| err.to_string())?
}

impl Reader {
    fn scope(&self, scope: &BoardScope) -> Result<(), String> {
        if self.gate.allows_scope(scope) {
            Ok(())
        } else {
            Err(format!("{NO_READ}: {scope}"))
        }
    }
}

fn scope_of(text: Option<&str>) -> Result<BoardScope, String> {
    match text.map(str::trim).filter(|t| !t.is_empty()) {
        None => Ok(BoardScope::All),
        Some(text) => BoardScope::parse(text),
    }
}

/// A scope as the reader's board knows it, before its grant is checked: a
/// channel named by its id (`bch_…`, as `board.list_channels` gives it) is
/// that channel's path. An id that names no channel of this project, or
/// one the reader may not read, is refused in the same words for each, so
/// the refusal tells the reader neither that the channel exists nor where.
async fn board_scope(record: &Record, who: &Reader, scope: BoardScope) -> Result<BoardScope, String> {
    if !matches!(&scope, BoardScope::Channel(path) if pill_record::channel_id_named(path).is_some()) {
        return Ok(scope);
    }
    // A channel by its key: on the short readers ([`Record::read_fast`]).
    let (project, gate) = (who.project.clone(), who.gate.clone());
    record.read_fast(move |store| store.board_scope(&project, scope, &gate)).await.map_err(store_err)
}

fn states_of(text: Option<&str>) -> Result<Vec<TaskState>, String> {
    const ALL: [&str; 7] = ["waiting", "ready", "claimed", "blocked", "completed", "failed", "canceled"];
    let every = || ALL.iter().filter_map(|s| TaskState::parse(s));
    Ok(match text.map(str::trim).unwrap_or("open") {
        "all" => every().collect(),
        "open" => every().filter(|s| !s.finished()).collect(),
        other => other
            .split(['|', ','])
            .map(|s| TaskState::parse(s.trim()).ok_or_else(|| format!("`{s}` is not a task state: waiting, ready, claimed, blocked, completed, failed, canceled, open or all")))
            .collect::<Result<_, _>>()?,
    })
}

fn store_err(err: impl std::fmt::Display) -> String {
    err.to_string()
}

/// A board read as a thread is given it, the member's left whole: a poll
/// for a thread's replies (`thread` and `after` at or past its root)
/// without the root the caller already has (a task's root always comes:
/// its state changes), and each message without what the read says once
/// (`project`, `channel`, `rev`) or that only a screen uses (`hue`,
/// `created_rev`), nor `deleted: false`, `revision: 0` or a `null`.
/// Everything `pill board read` prints stays.
fn lean_for_a_thread(out: &mut Value, drop_root: bool) {
    let Value::Object(view) = out else { return };
    if drop_root {
        view.remove("root");
    }
    let channel_said = view.get("channel").is_some_and(|channel| !channel.is_null());
    let lean = |post: &mut Value| lean_post(post, channel_said);
    if let Some(root) = view.get_mut("root") {
        lean(root);
    }
    if let Some(Value::Array(posts)) = view.get_mut("posts") {
        posts.iter_mut().for_each(lean);
    }
    if let Some(Value::Array(threads)) = view.get_mut("threads") {
        for summary in threads {
            for key in ["root", "last"] {
                if let Some(post) = summary.get_mut(key) {
                    lean(post);
                }
            }
        }
    }
}

/// A board read as a thread's page (Hill-Climb Wave 3): each message
/// `brief` ([`crate::projection::brief_board_post`]) unless it asks `full`
/// or names `fields`, only the `fields` it names, and the page held near
/// [`crate::projection::AGENT_READ_BYTE_CAP`] bytes, at least one entry
/// kept. One thread read with no `view` comes whole when it fits, else
/// brief. A page read on (`after`, or one thread from its start) keeps its
/// first entries and reads on `after` the last kept; one read back (no
/// `after`: a channel's newest threads, the firehose's newest messages)
/// keeps its last and reads on `before` the first kept. `more`, `cursor`,
/// `next`, `remaining` and `note` say so.
///
/// `fields` are held to a message's keys ([`board_post_keys`]), whichever
/// the page's shape (messages, or threads by their root and last), an
/// empty page too.
fn page_for_a_thread(out: &mut Value, asked: &BoardReadArgs, moved: &[Option<u64>], at: &str) -> Result<(), String> {
    use crate::projection::{self, AGENT_READ_BYTE_CAP, NOTE_RESERVE};
    use pill_proto::reads::ReadView;
    use std::cell::Cell;
    let shape = out["shape"].as_str().unwrap_or("stream").to_owned();
    let single = shape == "thread";
    // The record's own page: more past it, and (one thread read on, when
    // it filters none out) how many.
    let record_more = out["more"] == json!(true);
    let past_page = out["remaining"].as_u64();
    let fields = projection::has_fields(&asked.fields);
    let mut view = projection::effective_view(asked.view, true, fields, false);
    if single && asked.view.is_none() && !fields {
        // Whole when it fits, with what it says of more past it.
        if projection::json_bytes(out) <= AGENT_READ_BYTE_CAP {
            let mut said = out.clone();
            more_in_the_thread(&mut said, asked, past_page);
            if projection::json_bytes(&said) <= AGENT_READ_BYTE_CAP {
                *out = said;
                return Ok(());
            }
        }
        view = ReadView::Brief;
    }
    let channel_said = out.get("channel").is_some_and(|channel| !channel.is_null());
    let checked = if fields { projection::check_fields(&asked.fields, &board_post_keys(channel_said), view)? } else { projection::FieldsCheck::default() };
    let key = if shape == "threads" { "threads" } else { "posts" };
    let mut items: Vec<Value> = match out.get_mut(key).map(Value::take) {
        Some(Value::Array(items)) => items,
        _ => Vec::new(),
    };
    // Where each entry is, read before `fields` may take its `seq` away:
    // every cursor below comes from these, never from the shaped entries.
    let seqs: Vec<Option<u64>> = items.iter().map(|entry| if key == "threads" { entry["root"]["seq"].as_u64() } else { entry["seq"].as_u64() }).collect();
    let root_seq = out["root"]["seq"].as_u64();
    let cut = Cell::new(false);
    let shape_post = |post: &mut Value| {
        if view == ReadView::Brief && projection::brief_board_post(post) {
            cut.set(true);
        }
        if fields {
            *post = projection::select_fields(std::mem::take(post), &asked.fields);
        }
    };
    if let Some(root) = out.get_mut("root") {
        shape_post(root);
    }
    for item in &mut items {
        if key == "threads" {
            for part in ["root", "last"] {
                if let Some(post) = item.get_mut(part) {
                    shape_post(post);
                }
            }
        } else {
            shape_post(item);
        }
    }
    out["view"] = json!(view);
    out[key] = json!([]);
    checked.mark(out);
    let overhead = projection::json_bytes(out) + NOTE_RESERVE + checked.note_bytes();
    // Several threads (`threads`) keep the order asked, whatever the read;
    // what is left off is named, and needs room to be.
    let batch = !asked.threads.is_empty();
    let overhead = if batch { overhead + 3 * projection::json_bytes(&json!(asked.threads)) } else { overhead };
    // Read back: the newest entries are at the end of the page.
    let back = !batch && asked.after.is_none() && (!single || asked.before.is_some());
    let total = items.len();
    let (kept, dropped) = if back { projection::cap_json_array_tail(items, AGENT_READ_BYTE_CAP, overhead) } else { projection::cap_json_array(items, AGENT_READ_BYTE_CAP, overhead) };
    // The seqs of the first and last entries kept: a tail kept when read
    // back, a head otherwise.
    let (first, last) = if kept.is_empty() {
        (None, None)
    } else if back {
        (seqs[dropped], seqs[total - 1])
    } else {
        (seqs[0], seqs[kept.len() - 1])
    };
    if dropped > 0 && batch {
        // The threads left off this page, then those the read's scan
        // budget left for the next one ([`read_threads`]), in the order
        // asked.
        let deferred: Vec<u64> = out["remaining_threads"].as_array().map(|seqs| seqs.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
        let remaining: Vec<u64> = seqs[kept.len()..].iter().flatten().copied().chain(deferred.iter().copied()).collect();
        let after = asked.after.map(|after| format!(", \"after\":{after}")).unwrap_or_default();
        out["more"] = json!(true);
        out["remaining"] = json!(dropped + deferred.len());
        out["remaining_threads"] = json!(remaining);
        // Read on from where this read began: the threads left off have
        // not been seen yet.
        out["cursor"] = json!(asked.after.unwrap_or(0));
        // Then every thread asked that is there, on from what this read
        // saw: a caller looping on `next` drops none of them.
        let all: Vec<u64> = asked.threads.iter().copied().filter(|seq| !out["missing"].as_array().is_some_and(|missing| missing.contains(&json!(seq)))).collect();
        let head = out["head"].as_u64().unwrap_or(0);
        out["next"] = json!([format!("board_read {{\"threads\":{}{after}}}", json!(remaining)), format!("board_read {{\"threads\":{},\"after\":{head}}}", json!(all))]);
        out["note"] = json!(format!("{} threads left off this page to keep it under {AGENT_READ_BYTE_CAP} B; read them with threads={}{after} (or latest_only, or fewer threads)", remaining.len(), json!(remaining)));
    } else if dropped > 0 {
        let target = if single { asked.thread.or(root_seq).map(|seq| seq.to_string()).unwrap_or_else(|| at.to_owned()) } else { at.to_owned() };
        let bound = asked.before.filter(|_| !back).map(|before| format!(" --before {before}")).unwrap_or_default();
        out["more"] = json!(true);
        // Read on, a thread's replies past the record's page are left too.
        let beyond = if back { 0 } else { past_page.unwrap_or(0) };
        out["remaining"] = json!(dropped as u64 + beyond);
        if back {
            if let Some(first) = first {
                let mut next: Vec<Value> = out["next"].as_array().cloned().unwrap_or_default();
                next.retain(|n| !n.as_str().is_some_and(|n| n.contains("--before")));
                next.push(json!(format!("pill board read {target} --before {first}")));
                out["next"] = Value::Array(next);
                out["next_before"] = json!(first);
                // A thread's page is capped whatever its view, so
                // `view="full"` is no way on; one thread read by its seq is,
                // for a page of several.
                let or_one = if single { "" } else { " (or one thread by its seq)" };
                out["note"] = json!(format!("{dropped} older left off this page to keep it under {AGENT_READ_BYTE_CAP} B; pass before={first} for them{or_one}"));
            }
        } else {
            let last = if key == "threads" { moved.get(kept.len().saturating_sub(1)).copied().flatten().or(last) } else { last };
            if let Some(last) = last {
                out["cursor"] = json!(last);
                out["next"] = json!([format!("pill board read {target} --after {last}{bound}")]);
                let and_past = match (single && record_more, past_page) {
                    (true, Some(beyond)) if beyond > 0 => format!(", and {beyond} more of this thread past them"),
                    (true, None) => ", and more may match past them".to_owned(),
                    _ => String::new(),
                };
                out["note"] = json!(format!("{dropped} more left off this page to keep it under {AGENT_READ_BYTE_CAP} B{and_past}; pass after={last} for them"));
            }
        }
    } else if cut.get() {
        let cut_note = "bodies cut short (`body_truncated`): pass view=\"full\" for them whole";
        // A note already there (threads a batch read left for another)
        // keeps its words; this one follows it.
        out["note"] = match out["note"].as_str() {
            Some(said) if !said.is_empty() => json!(format!("{said}; {cut_note}")),
            _ => json!(cut_note),
        };
    }
    // One thread read on whose page held all the record gave, with more
    // past it (the record's `limit`): say so, and how to read on now, not
    // only by waiting. Replies sent with `reply_to` are in it like any.
    if single && !back && dropped == 0 {
        more_in_the_thread(out, asked, past_page);
    }
    // Read back with older entries still beyond this page (the record's own
    // `more`): where to read on, the same way.
    if back && dropped == 0 && out["more"] == json!(true) {
        if let Some(first) = first {
            out["next_before"] = json!(first);
        }
    }
    debug_assert!(kept.len() + dropped == total);
    out[key] = Value::Array(kept);
    checked.say(out);
    Ok(())
}

/// The most characters of its own words a thread's search says back.
const SEARCH_QUERY_CHARS: usize = 200;

/// A board's leases, schedules or watches (`out[key]`) as a thread reads
/// them: its own first, then the newest, and the answer held near
/// [`crate::projection::AGENT_READ_BYTE_CAP`] bytes, at least one row kept.
/// Only an answer cut short says so: `total`, `remaining`, and a `note`
/// naming `mine: true` unless it asked that already.
fn own_first_for_a_thread(out: &mut Value, key: &str, me: &ThreadId, mine: bool) {
    use crate::projection::{self, AGENT_READ_BYTE_CAP, NOTE_RESERVE};
    let whose = match key {
        "leases" => "holder",
        "schedules" => "by",
        _ => "thread",
    };
    let Some(Value::Array(rows)) = out.get_mut(key) else { return };
    // A lease has no id: its task's seq tells two of one moment apart.
    rows.sort_by(|a, b| {
        let order = |row: &Value| (row[whose].as_str() != Some(me.as_str()), std::cmp::Reverse(row["at"].as_i64()), row["seq"].as_u64());
        order(a).cmp(&order(b)).then_with(|| a["id"].as_str().cmp(&b["id"].as_str()))
    });
    if projection::json_bytes(out) <= AGENT_READ_BYTE_CAP {
        return;
    }
    let rows = match out.get_mut(key).map(Value::take) {
        Some(Value::Array(rows)) => rows,
        _ => return,
    };
    let total = rows.len();
    out[key] = json!([]);
    let overhead = projection::json_bytes(out) + NOTE_RESERVE;
    let (kept, dropped) = projection::cap_json_array(rows, AGENT_READ_BYTE_CAP, overhead);
    out[key] = json!(kept);
    if dropped > 0 {
        out["total"] = json!(total);
        out["remaining"] = json!(dropped);
        let or_mine = if mine { "" } else { "; pass `mine: true` for your own alone" };
        out["note"] = json!(format!("{dropped} more {key} left off to keep this under {AGENT_READ_BYTE_CAP} B{or_mine}"));
    }
}

/// A board search as a thread's page, the member's left whole: each hit
/// lean ([`lean_post`]) and brief ([`crate::projection::brief_board_post`]),
/// and the page held near [`crate::projection::AGENT_READ_BYTE_CAP`] bytes,
/// at least one hit kept. Its hits are those the reader may read already,
/// newest first, so the newest are kept and `next_before` (the oldest
/// kept's seq) reads on for the `remaining` ones, as a `board.read` page
/// says them.
fn search_for_a_thread(out: &mut Value) {
    use crate::projection::{self, AGENT_READ_BYTE_CAP, NOTE_RESERVE};
    let mut posts: Vec<Value> = match out.get_mut("posts").map(Value::take) {
        Some(Value::Array(posts)) => posts,
        _ => Vec::new(),
    };
    let seqs: Vec<u64> = posts.iter().filter_map(|post| post["seq"].as_u64()).collect();
    let mut cut = false;
    for post in &mut posts {
        lean_post(post, false);
        cut |= projection::brief_board_post(post);
    }
    out["posts"] = json!([]);
    if let Some(query) = out["query"].as_str() {
        out["query"] = json!(projection::truncate_utf8_chars(query, SEARCH_QUERY_CHARS).0);
    }
    let overhead = projection::json_bytes(out) + NOTE_RESERVE;
    let (kept, dropped) = projection::cap_json_array(posts, AGENT_READ_BYTE_CAP, overhead);
    let mut said = Vec::new();
    if dropped > 0 {
        if let Some(oldest) = seqs.get(kept.len() - 1) {
            out["more"] = json!(true);
            out["remaining"] = json!(dropped);
            out["next_before"] = json!(oldest);
            said.push(format!("{dropped} older hits left off to keep this under {AGENT_READ_BYTE_CAP} B; pass before={oldest} for them"));
        }
    }
    if cut {
        // Its project named: an assistant's thread is in none of its own.
        let project = out["project"].as_str().map(|project| format!(" project={project}")).unwrap_or_default();
        said.push(format!("a cut body (`body_truncated`) whole: board_read{project} thread=<root_seq or seq> after=<seq - 1> view=\"full\""));
    }
    if !said.is_empty() {
        out["note"] = json!(said.join("; "));
    }
    out["posts"] = Value::Array(kept);
}

/// One thread read on (`after`, or from its start) whose page held all the
/// record gave, with more past it (the record's `limit`): the note says
/// so, how many when the record counted them (`past_page`), and to read on
/// `after` its cursor now, not only by waiting.
fn more_in_the_thread(out: &mut Value, asked: &BoardReadArgs, past_page: Option<u64>) {
    // Only its newest reply (`latest_only`): `more` is of older ones,
    // read back `--before` it (`next` says so), never past it.
    let read_on = asked.after.is_some() || asked.before.is_none();
    if asked.latest_only || !read_on || out["more"] != json!(true) {
        return;
    }
    let Some(cursor) = out["cursor"].as_u64() else { return };
    let more_note = match past_page {
        Some(left) => format!("{left} more in this thread past this page: pass after={cursor} for them"),
        None => format!("more in this thread may match past this page: pass after={cursor} for them"),
    };
    out["note"] = match out["note"].as_str() {
        Some(said) if !said.is_empty() => json!(format!("{more_note}; {said}")),
        _ => json!(more_note),
    };
}

/// The keys of a board message as a thread reads it, as `fields` names
/// them: a [`pill_proto::BoardPost`]'s own (by its schema) but those a
/// thread's read leaves out (`lean_post`); brief, without its post and
/// parent ids and author (its `seq`, `root_seq` and `handle` say them), and
/// with what was cut ([`crate::projection::brief_board_post`]).
///
/// A read of one channel or thread says its channel once, at the top
/// (`channel_said`): its messages then have no `channel` of their own.
pub fn board_post_keys(channel_said: bool) -> crate::projection::EntryKeys {
    let (all, open) = pill_proto::reads::schema_keys::<pill_proto::BoardPost>();
    let full: Vec<String> = all.into_iter().filter(|key| !LEAN_DROPS.contains(&key.as_str()) && !(channel_said && key == "channel")).collect();
    let brief: Vec<String> = full.iter().filter(|key| !["id", "parent", "by"].contains(&key.as_str())).cloned().chain(["body_truncated", "body_bytes", "data_bytes"].map(str::to_owned)).collect();
    let mut keys = crate::projection::EntryKeys { entry: "a board message".into(), full, brief, open, ..Default::default() };
    let threads = "A channel's threads are each said by their `root` and `last` message: `fields` picks a message's keys";
    keys.unknown_hint = Some(if channel_said { format!("This read says its channel once, at the top (`channel`), not on each message. {threads}") } else { threads.to_owned() });
    keys
}

/// What a thread's read never gives of a message (`lean_post`).
const LEAN_DROPS: &[&str] = &["project", "hue", "rev", "created_rev"];

fn lean_post(post: &mut Value, channel_said: bool) {
    let Value::Object(post) = post else { return };
    for key in LEAN_DROPS {
        post.remove(*key);
    }
    if channel_said {
        post.remove("channel");
    }
    if post.get("deleted") == Some(&Value::Bool(false)) {
        post.remove("deleted");
    }
    if post.get("revision").and_then(Value::as_u64) == Some(0) {
        post.remove("revision");
    }
    post.retain(|_, value| !value.is_null());
    // The task's own unset fields too; a message's `data` is its author's,
    // kept as written.
    if let Some(task) = post.get_mut("task") {
        crate::reads::strip_nulls(task);
    }
}

/// The refusal of a read of a thread the caller may not read: the record's
/// for a seq no message has, word for word (`record::board::not_on_board`).
fn not_on_board(seq: u64) -> String {
    Rejected::board(BoardReason::NotFound, format!("#{seq} is not on this board"), vec!["pill board read --all".into()]).to_string()
}

/// `latest_only` with `re` and neither `thread` nor `threads` is a read of
/// the thread `re` names, by `thread` (Hill-Climb Wave 23D). That `re`; none,
/// and `asked` as it was, for any other read.
fn re_as_thread(asked: &mut BoardReadArgs) -> Option<u64> {
    if !asked.latest_only || asked.thread.is_some() || !asked.threads.is_empty() {
        return None;
    }
    asked.thread = asked.filter.re.take();
    asked.thread
}

/// A read of `threads` is of those threads alone, and never waits; at
/// most [`BOARD_READ_THREADS_MOST`] of them. `latest_only` is a read of one
/// thread or of `threads`.
fn check_threads_read(asked: &BoardReadArgs) -> Result<(), String> {
    if asked.threads.is_empty() {
        if asked.latest_only && asked.thread.is_none() {
            return Err("`latest_only` reads one thread, by `thread` or `re` (its root), or several by `threads`: name them".into());
        }
        return Ok(());
    }
    if asked.threads.len() > BOARD_READ_THREADS_MOST {
        return Err(format!("`threads` reads at most {BOARD_READ_THREADS_MOST} threads at once ({} named): read the rest in another call", asked.threads.len()));
    }
    if asked.thread.is_some() || asked.all || asked.wait.is_some_and(|w| w > 0) {
        return Err("`threads` reads those threads alone (a `channel` beside them only asserts where they are): leave out `thread`, `all` and `wait` (watch them with `board_watch`)".into());
    }
    Ok(())
}

/// The seqs asked (each once, in the order asked) of threads the caller
/// may read that are not in `within`, each with its thread's real channel.
/// A seq of no thread the caller may read is left out, as `missing` would
/// be in the read itself: a refusal never tells a hidden thread's channel.
fn threads_elsewhere(store: &pill_record::SqliteStore, project: &ProjectId, seqs: &[u64], within: &BoardScope, gate: &ReadGate) -> Result<Vec<(u64, String)>, pill_record::StoreError> {
    let mut out: Vec<(u64, String)> = Vec::new();
    for &seq in seqs {
        let root = match store.board_post(project, seq)? {
            Some(post) => match post.root_seq.filter(|_| post.parent.is_some()) {
                Some(root) => store.board_post(project, root)?,
                None => Some(post),
            },
            None => None,
        };
        let Some(root) = root.filter(|root| gate.allows(&root.path)) else { continue };
        if !within.covers(&root.path) && !out.iter().any(|(at, _)| *at == seq) {
            out.push((seq, root.path));
        }
    }
    Ok(out)
}

/// The refusal of a read of `threads` whose `channel` some of them are not
/// in: the whole read, never part of it, naming each and where it is.
fn elsewhere_refusal(within: &BoardScope, elsewhere: &[(u64, String)]) -> String {
    let named: Vec<String> = elsewhere.iter().map(|(seq, path)| format!("#{seq} is in `{path}`")).collect();
    format!(
        "`channel` `{within}` asserts where `threads` are, and {}: nothing was read. Leave out `channel` to read them wherever they are, or name only threads in `{within}`",
        named.join(", ")
    )
}

/// What a thread's root keeps, beside its newest reply, in a `latest_only`
/// read of `threads`: where it is and what it is, never its words or data.
const ROOT_HEADER: &[&str] = &["seq", "path", "handle", "kind", "deleted", "labels", "task", "replies"];

/// Each root that has a `last` reply beside it said by its header alone
/// ([`ROOT_HEADER`]), so more threads fit a page.
fn header_only_roots(out: &mut Value) {
    let Some(Value::Array(threads)) = out.get_mut("threads") else { return };
    for summary in threads {
        if summary.get("last").is_none_or(Value::is_null) {
            continue;
        }
        if let Some(Value::Object(root)) = summary.get_mut("root") {
            root.retain(|key, _| ROOT_HEADER.contains(&key.as_str()));
        }
    }
}

/// Whether a `board.read` of `threads` goes on the record's fast readers
/// ([`Record::read_fast`], #52771): any batch a read may name (at most
/// [`BOARD_READ_THREADS_MOST`]; a bigger one is refused before any read),
/// unfiltered, notices included (a batch's default). Then each thread's
/// newest reply is the first its index (`parent`, `seq` newest first)
/// gives, so the record reads at most a couple of messages per thread by
/// key and index, its root by key, and (a `channel` asserted) where each
/// is: a few look-ups each, never the record's scan cap (`SCAN_MOST`).
///
/// Never a filtered batch (`by`, `labels`, `text`, `re`, `mentions`: each
/// may pass over many messages to find a thread's newest match), nor one
/// without notices (`notices: false`, or `latest_only` that leaves them
/// out by default: it passes over them): those stay on the shared readers.
/// The count is checked here too, so what is fast stays bounded whoever
/// calls.
fn board_read_threads_is_fast(asked: &BoardReadArgs, notices: bool) -> bool {
    !asked.threads.is_empty() && asked.threads.len() <= BOARD_READ_THREADS_MOST && asked.filter.is_empty() && notices
}

/// `board.read` of `threads`: each by any seq in it, a summary each in the
/// order asked; a seq of no thread the caller may read is `missing`, never
/// told apart from one of a thread it may not read. On `after` a seq, the
/// threads with nothing new are `unchanged`.
async fn read_threads(record: &Record, actor: &Actor, who: &Reader, asked: &BoardReadArgs, agent: bool) -> Result<Value, String> {
    let (project, filter, me, by, gate) = (who.project.clone(), asked.filter.clone(), who.me.clone(), actor.clone(), who.gate.clone());
    let (seqs, after, before) = (asked.threads.clone(), asked.after, asked.before);
    // Bookkeeping notices only when asked for under `latest_only`: the
    // newest reply is then someone's words, not a lease's.
    let notices = asked.notices.unwrap_or(!asked.latest_only);
    // A `channel` beside `threads` only asserts where they are: a read of
    // threads all in it is the read of `threads` alone, word for word; one
    // that is elsewhere refuses the whole read.
    let within = match asked.channel.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        Some(channel) => Some(board_scope(record, who, scope_of(Some(channel))?).await?),
        None => None,
    };
    let asserted = within.clone();
    // A small unfiltered batch with its notices (`board_read_threads_is_fast`)
    // is read on the short readers, never behind a long read; anything that
    // may pass over many messages per thread on the shared ones.
    let fast = board_read_threads_is_fast(asked, notices);
    let read = move |store: &pill_record::SqliteStore| -> Result<_, pill_record::StoreError> {
        if let Some(within) = &asserted {
            let elsewhere = threads_elsewhere(store, &project, &seqs, within, &gate)?;
            if !elsewhere.is_empty() {
                return Ok((store.revision(), Err(elsewhere)));
            }
        }
        let mut matcher = store.board_matcher(&project, &by, BoardScope::All, &filter, me.as_deref())?;
        matcher.notices = notices;
        Ok((store.revision(), Ok(store.board_read_threads(&project, &seqs, &matcher, after, before, &gate)?)))
    };
    let (rev, view) = if fast { record.read_fast(read).await } else { record.read(read).await }.map_err(store_err)?;
    let view = match (view, &within) {
        (Ok(view), _) => view,
        (Err(elsewhere), Some(within)) => return Err(elsewhere_refusal(within, &elsewhere)),
        (Err(_), None) => unreachable!("only an asserted channel refuses"),
    };
    let moved: Vec<Option<u64>> = view.threads.iter().map(|t| t.moved).collect();
    // Read on: the same threads (those there to read), after the newest
    // message this read reached.
    let found: Vec<u64> = asked.threads.iter().copied().filter(|seq| !view.missing.contains(seq)).collect();
    let next = if found.is_empty() { Vec::new() } else { vec![format!("board_read {{\"threads\":{},\"after\":{}}}", json!(found), view.cursor)] };
    let deferred = view.deferred.clone();
    let mut out = serde_json::to_value(&view).map_err(store_err)?;
    out["rev"] = json!(rev);
    out["next"] = json!(next);
    if !deferred.is_empty() {
        defer_threads(&mut out, asked, &found, &deferred);
    }
    if agent {
        lean_for_a_thread(&mut out, false);
        if asked.latest_only {
            header_only_roots(&mut out);
        }
        page_for_a_thread(&mut out, asked, &moved, "--threads")?;
    }
    Ok(out)
}

/// A read of `threads` whose one scan budget was spent before every thread
/// asked was read: the rest (`deferred`, in the order asked) are named as
/// the threads left off (`remaining_threads`), and the read goes on from
/// where it began, as a page cut to its byte cap does
/// ([`page_for_a_thread`]): they have not been seen yet, so `cursor` is
/// not moved past them.
fn defer_threads(out: &mut Value, asked: &BoardReadArgs, found: &[u64], deferred: &[u64]) {
    let mut bound = asked.after.map(|after| format!(", \"after\":{after}")).unwrap_or_default();
    if let Some(before) = asked.before {
        bound.push_str(&format!(", \"before\":{before}"));
    }
    let head = out["head"].as_u64().unwrap_or(0);
    out["more"] = json!(true);
    out["remaining"] = json!(deferred.len());
    out["remaining_threads"] = json!(deferred);
    out["cursor"] = json!(asked.after.unwrap_or(0));
    out["next"] = json!([format!("board_read {{\"threads\":{}{bound}}}", json!(deferred)), format!("board_read {{\"threads\":{},\"after\":{head}}}", json!(found))]);
    out["note"] = json!(format!("{} threads left for another read: this one looked at as many messages as one read may; read them with threads={}{bound}", deferred.len(), json!(deferred)));
}

/// Does one read for a caller. The answer is JSON, as a tool returns it.
///
/// A plain function, as [`read_here`] is: each read's future is made on the
/// heap in a frame gone before it is polled ([`built_on_heap`]), so whoever
/// awaits this holds a pointer, whichever read it is. An unoptimised build
/// (every test run, and CI's) gives an async fn's poll a stack slot for each
/// arm's temporaries and futures: `read_here`'s frame was over half a MiB of
/// a worker's 2 MiB when it was one (wiki `engineering/hub-debug-stack-headroom`).
pub fn read<'a>(record: &'a Record, with: &'a crate::registry::ReadWith<'a>, actor: &'a Actor, name: &'a str, args: Value) -> OnHeap<'a, Result<Value, String>> {
    // The reads another module answers whole go on before [`read_here`]: a
    // View's (whose `sidebar_page.call` calls Pill again, through here) and
    // those of `crate::reads`.
    if crate::sidebar_pages::READS.contains(&name) {
        let args = if args.is_null() { json!({}) } else { args };
        return built_on_heap(|| crate::sidebar_pages::read(record, with, actor, name, args));
    }
    // A mounted View's typed data: the member's app's alone, never a tool
    // (`pill_proto::reads::APP_ONLY_READS`).
    if pill_proto::reads::VIEW_CONTRACT_READS.contains(&name) {
        return built_on_heap(|| crate::view_contracts::read(record, with, actor, name, args));
    }
    // A View offer (Foundations F4-A): the member's app's alone, never a
    // tool (`pill_proto::reads::VIEW_OFFER_READS`).
    if pill_proto::reads::VIEW_OFFER_READS.contains(&name) {
        return built_on_heap(|| crate::view_offers::read(record, with, actor, name, args));
    }
    // An agent-made secret's earlier versions (AVW-1): the owner's Vault
    // screen's alone, never a tool (`pill_proto::reads::APP_ONLY_READS`).
    if name == pill_proto::reads::SECRET_HISTORY_READ {
        return built_on_heap(|| crate::vault_store::history(with, actor, args));
    }
    if sent_to_reads(name) {
        let args = if args.is_null() { json!({}) } else { args };
        return built_on_heap(|| crate::reads::read(record, with, actor, name, args));
    }
    read_here(record, with, actor, name, args)
}

/// The most messages one thread's page read on the short readers
/// ([`board_read_is_fast`]) may ask for.
const BOARD_READ_FAST_LIMIT: u32 = 50;

/// Whether a `board.read` goes on the record's fast readers
/// ([`Record::read_fast`]): one thread's page (`thread`, not `threads`),
/// unfiltered, notices included (a single thread's default), of at most
/// [`BOARD_READ_FAST_LIMIT`] messages. Then every message the record walks
/// by the thread's index (`parent`, after its root by key) is one it gives,
/// so it reads at most `limit + 1` of them, never the record's scan cap
/// (`SCAN_MOST`). Beside them, the project's live schedules by their index
/// (`project`, `state`), kept to this thread's (`thread_seq`) as read: as
/// many as the project has live, which nothing caps but are few.
///
/// Never a filtered read (`by`, `labels`, `text`, `re`, `mentions`: each
/// may pass over many messages to find a page), `latest_only` (it walks for
/// the newest match), one without notices (it passes over them), a page of
/// more than [`BOARD_READ_FAST_LIMIT`], a channel, subtree or whole-board
/// read, or a batch of `threads`: those stay on the shared readers.
fn board_read_is_fast(asked: &BoardReadArgs, limit: u32, notices: bool) -> bool {
    asked.thread.is_some() && asked.threads.is_empty() && !asked.latest_only && asked.filter.is_empty() && notices && limit <= BOARD_READ_FAST_LIMIT
}

/// Whether a `deliverables.*` read goes on the record's fast readers
/// ([`Record::read_fast`]): those bounded by one deliverable's caps or one
/// pin's subject.
///
/// - `deliverables.get`: its row, its head, at most
///   [`pill_proto::PROPOSED_SHOWN_MOST`] proposals, indexed counts, and
///   the reader's held edits, a walk of at most 500 committed revisions
///   (`pill_record`'s `HELD_EDITS_WALK_MOST`) that deserializes none:
///   SQLite reads each one's `held` flag, and a held one's author, out of
///   its body.
/// - `deliverables.notes`: at most [`pill_proto::DELIVERABLE_PAGE_MOST`]
///   notes a page, though SQLite may sort up to the
///   [`pill_proto::NOTES_MOST`] notes one deliverable keeps before its
///   `LIMIT`.
/// - `deliverables.revisions` without inline patches: at most
///   [`pill_proto::DELIVERABLE_PAGE_MOST`] whole rows read, inline patches
///   and all, with the patches left out of the answer.
/// - `deliverables.revisions` with `include_inline_patch` and a `limit` of
///   [`pill_proto::DELIVERABLE_WHOLE_MOST`] or fewer: fewer rows read than
///   a page without patches, each one sent whole. This is Compare's read.
/// - `deliverables.pins` of one `notice` or one `ask`.
///
/// Never `deliverables.list` (every deliverable the caller sees), whole
/// revisions with a `limit` left out or over
/// [`pill_proto::DELIVERABLE_WHOLE_MOST`] (the record refuses them), or a
/// batch of pins (`notices`, `asks`): those stay on the shared readers.
/// Arguments it cannot tell bounded go to the shared readers.
fn deliverables_read_uses_fast_pool(name: &str, args: &Value) -> bool {
    let named = |key: &str| args.get(key).is_some_and(|value| !value.is_null());
    match name {
        "deliverables.get" | "deliverables.notes" => true,
        "deliverables.revisions" => match args.get("include_inline_patch") {
            None | Some(Value::Null | Value::Bool(false)) => true,
            Some(Value::Bool(true)) => args.get("limit").and_then(Value::as_u64).is_some_and(|limit| limit <= u64::from(pill_proto::DELIVERABLE_WHOLE_MOST)),
            Some(_) => false,
        },
        "deliverables.pins" => {
            let many = |key: &str| args.get(key).is_some_and(|value| !value.is_null() && value.as_array().is_none_or(|all| !all.is_empty()));
            usize::from(named("notice")) + usize::from(named("ask")) == 1 && !many("notices") && !many("asks")
        }
        _ => false,
    }
}

/// The parity reads [`read_here`] answers itself, ahead of `crate::reads`
/// (an arm of its own before its parity arm): [`read`] sends every other
/// parity read on to `crate::reads` before `read_here`'s frame is made.
const PARITY_ANSWERED_HERE: &[&str] = &["thread.find"];

/// The reads that are no parity read and that `crate::reads` answers all
/// the same: a project's check-in state (Hive Check-In v2), and the latest
/// location someone shares with a line, asked of its plugin under every
/// check a send there passes.
const ANSWERED_BY_READS: &[&str] = &["project.check_in_state", "channel.location"];

/// Whether [`read`] sends `name` on to `crate::reads`.
fn sent_to_reads(name: &str) -> bool {
    (pill_proto::reads::PARITY_READS.contains(&name) && !PARITY_ANSWERED_HERE.contains(&name)) || ANSWERED_BY_READS.contains(&name)
}

/// Why a read's arguments could not be read.
fn shape(name: &str) -> impl Fn(serde_json::Error) -> String + '_ {
    move |err| format!("the arguments of `{name}`: {err}")
}

/// The reads [`read`] does not send on whole. A plain function (see
/// [`read`]): an arm that does more than call another module's read is an
/// async fn of its own below, never a block here.
fn read_here<'a>(record: &'a Record, with: &'a crate::registry::ReadWith<'a>, actor: &'a Actor, name: &'a str, args: Value) -> OnHeap<'a, Result<Value, String>> {
    let args = if args.is_null() { json!({}) } else { args };
    let now = with.now;
    match name {
        "board.list_channels" => built_on_heap(|| answer_board_list_channels(record, actor, name, args)),
        "board.read" => built_on_heap(|| answer_board_read(record, actor, name, args)),
        "board.search" => built_on_heap(|| answer_board_search(record, actor, name, args)),
        "board.tasks" => built_on_heap(|| answer_board_tasks(record, actor, name, args)),
        "board.leases" | "board.schedules" | "board.watches" => built_on_heap(|| answer_board_held(record, actor, name, args, now)),
        "board.stats" => built_on_heap(|| answer_board_stats(record, actor, name, args, now)),
        "board.grants_explain" => built_on_heap(|| answer_board_grants_explain(record, actor, name, args)),
        "accounts.list" => built_on_heap(|| crate::upkeep::read(record, name, actor, now)),
        "places.list" => built_on_heap(|| answer_places_list(record, with, actor, name, now)),
        "places.targets" => built_on_heap(|| crate::targets::read(record, with.places, actor, args)),
        "agent_node.list" => built_on_heap(|| answer_agent_node_list(record, with, actor, args)),
        "providers.list" => Box::pin(std::future::ready(Ok(crate::providers::with_api_presets(crate::providers::registry().public())))),
        pill_proto::reads::MODELS_SEARCH_READ => built_on_heap(|| answer_models_search(record, with, actor, args)),
        "sandboxes.list" => built_on_heap(|| answer_sandboxes_list(record, with, actor, name, args)),
        "sandbox.preview" => built_on_heap(|| answer_sandbox_preview(record, with, actor, name, args)),
        "sandbox.preview_revoke" => built_on_heap(|| answer_sandbox_preview_revoke(record, with, actor, name, args)),
        "sandbox.destroy" => built_on_heap(|| answer_sandbox_destroy(record, with, actor, name, args)),
        // A move of the hub checked, never started: a lazy tool since TP-2,
        // never a contact's conversation's or a sealed compartment's.
        "hub.move_preflight" => built_on_heap(|| answer_hub_move_preflight(record, with, actor, name, args)),
        "fleet.status" => built_on_heap(|| crate::fleet::status(record, with, actor, args)),
        "fleet.check" => built_on_heap(|| crate::fleet::check(record, with, actor, args)),
        "release.whats_new" => built_on_heap(|| crate::reads::release_whats_new(record, with, actor, args)),
        // The member's own past messages in a thread, for the composer's
        // Up, and a thread's lazy tool (TP-2), held to what it sees.
        pill_proto::reads::THREAD_MEMBER_MESSAGES_READ => built_on_heap(|| crate::reads::thread_member_messages(record, with, actor, args)),
        // A look at a pill-router, connected or not (Settings → Harnesses,
        // and a thread's lazy tool since TP-2).
        "pill_router.probe" => built_on_heap(|| pill_router_probe(record, with, actor, args, now)),
        "threads.index" | "recall.search" | "recall.read" | "recall.ask" => built_on_heap(|| crate::registry::read(record, with, actor, name, args)),
        "threads.search" => built_on_heap(|| crate::thread_search::search(record, with, actor, args)),
        "thread.find" => built_on_heap(|| crate::thread_search::find(record, with, actor, args)),
        "wiki.index" | "wiki.read" | "wiki.search" | "wiki.history" | "wiki.asset_list" => built_on_heap(|| crate::wiki::read(record, actor, name, args, now)),
        "wiki.asset_read" => built_on_heap(|| answer_wiki_asset_read(record, with, actor, name, args)),
        n if crate::sidebar_pages::READS.contains(&n) => built_on_heap(|| crate::sidebar_pages::read(record, with, actor, name, args)),
        "outward.list" => built_on_heap(|| answer_outward_list(record, actor, args)),
        "deliverables.list" | "deliverables.get" | "deliverables.revisions" | "deliverables.notes" | "deliverables.pins" => built_on_heap(|| answer_deliverables(record, actor, name, args)),
        // A skill's file, held to the skills that reach the thread; a
        // node's own skill folders, the workspace's (lazy tools since TP-2).
        "skill.get_file" => built_on_heap(|| answer_skill_get_file(record, with, actor, name, args)),
        "node.detect_local_skills" => built_on_heap(|| answer_node_detect_local_skills(record, with, actor, name, args)),
        // What the machines are signed in to on forges, and a Git account
        // checked before it is added: the workspace's, never across a
        // sealed wall. A thread never sends a token: it names a kept
        // secret (`sign_in.secret_ref`).
        "git.detect" | "git.verify" => built_on_heap(|| answer_git(record, with, actor, name, args)),
        // What there is to bring into Memory, and bringing it in (which
        // writes Memory: never a thread that only reads).
        "memory.detect" | "memory.import_sessions" => built_on_heap(|| answer_memory(record, with, actor, name, args)),
        "files.list_on_node" | "files.read_from_node" | "files.grep" | "files.volumes" | "files.find" | "files.recent" | "files.reveal" => built_on_heap(|| answer_node_files(record, with, actor, name, args)),
        "render.image" => built_on_heap(|| crate::visual_render::read(with, actor, args)),
        // A kept file's bytes: a thread's only one it may send, never a
        // contact's conversation's nor a sealed compartment's (lazy tools
        // since TP-2): an id is no wall, and a sealed thread's own file
        // reads stay its harness's own.
        "attachment.picture" | "attachment.file" => built_on_heap(|| answer_attachment(record, with, actor, name, args)),
        crate::file_stream::TICKET_READ => built_on_heap(|| answer_stream_ticket(record, with, actor, args)),
        crate::file_stream::UPLOAD_TICKET_READ => built_on_heap(|| answer_upload_ticket(with, actor, args)),
        // A temporary public link to a file through pill.link: it mints a
        // live capability, so never a contact's conversation's, a sealed
        // compartment's, a thread's that only reads, a routine's or a
        // page's (`Held::Writes`); the file is read as the caller's own
        // read of it (`file_downloads::link`).
        pill_proto::reads::DOWNLOAD_LINK_READ => built_on_heap(|| answer_download_link(record, with, actor, name, args)),
        // Metered media renders (NI-W7): the member's app's (a thread's own
        // through `media_render_status`), held to what the caller sees.
        n if pill_proto::media_render::MEDIA_RENDER_READS.contains(&n) => built_on_heap(|| answer_media_render(with, actor, name, args)),
        // A cloud provider's documents (DL-4): the member's app's alone
        // (`pill_proto::reads::APP_ONLY_READS`).
        n if crate::deliverable_providers::READS.contains(&n) => built_on_heap(|| answer_cloud_document(with, actor, name, args)),
        // pill.link cards in the In-app chat and the Active shared links
        // ledger (PC-3): the member's app's alone
        // (`pill_proto::reads::APP_ONLY_READS`).
        n if crate::cards::app::READS.contains(&n) => built_on_heap(|| answer_cards(with, actor, name, args)),
        // Where a Deliverable's signature stands (NI-W6): the member's
        // app's alone, held to the Deliverables the caller sees.
        pill_proto::reads::SIGNATURE_STATUS_READ => built_on_heap(|| answer_signature_status(record, with, actor, args)),
        n if n.starts_with("assistant.") => built_on_heap(|| crate::assistant::read(record, with, actor, name, args)),
        "hub.reset_plan" => built_on_heap(|| crate::quota::reset_plan(record, actor, args, record.now())),
        // Never a secret's value: a key is named, and said to be kept or not.
        "dictation.status" => built_on_heap(|| answer_dictation_status(record, with, actor, name, args)),
        "dictation.vocab" => built_on_heap(|| answer_dictation_vocab(record, with, actor, name, args)),
        "tts.status" => built_on_heap(|| answer_tts_status(record, with, actor, name, args)),
        // A step of an extension's setup from the owner's screen: the
        // owner's alone, held there (`crate::integrations::client_extension_pair`).
        "integration.extension_pair" => built_on_heap(|| answer_integration_extension_pair(with, actor, args)),
        // What the catalog holds and what each machine can do with it, for
        // Settings (Wave B); never a secret.
        // A thread reads it as anyone but the owner does, never from a
        // contact's conversation (`crate::integrations::catalog_for_thread`).
        crate::integrations::CATALOG_READ => built_on_heap(|| answer_integration_catalog(with, actor, args)),
        // Each Link account's cards, bank accounts and balance: the
        // owner's alone, never a card's number.
        crate::integrations::WALLET_LIST_READ => built_on_heap(|| answer_wallet_list(with, actor, args)),
        // A ticket to a cloud sandbox screen's VNC: the owner's app's alone.
        pill_proto::reads::SESSION_VNC_TICKET_READ => built_on_heap(|| answer_session_vnc_ticket(with, actor, args)),
        // Which of a profile's secrets its machine keeps: the owner's, or a
        // thread's that sets integrations up for him, never one in an
        // Isolated VM (`crate::integrations::secrets_status_for_thread`);
        // never a value.
        crate::integrations::SECRETS_STATUS_READ => built_on_heap(|| answer_secrets_status(record, with, actor, name, args)),
        // Sent on by [`read`] before here, but for `PARITY_ANSWERED_HERE`
        // (each answered by an arm above).
        parity if pill_proto::reads::PARITY_READS.contains(&parity) => built_on_heap(|| crate::reads::read(record, with, actor, parity, args)),
        other => Box::pin(std::future::ready(Err(format!("`{other}` is not one of the reads")))),
    }
}

/// `board.list_channels`, for [`read_here`].
async fn answer_board_list_channels(record: &Record, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    let asked: BoardListChannels = crate::tool_args::from_args(args).map_err(shape(name))?;
    let who = reader(record, actor, asked.project).await?;
    let (project, by, archived) = (who.project.clone(), actor.clone(), asked.archived);
    let (rev, head, (channels, seen)) = record
        .read(move |store| Ok((store.revision(), store.board_head(&project)?, store.board_channels(&project, Some(&by), archived)?)))
        .await
        .map_err(store_err)?;
    let channels: Vec<_> = channels.into_iter().filter(|c| who.gate.allows(&c.channel.path)).collect();
    Ok(json!({
        "rev": rev,
        "project": who.project,
        "head": head,
        "channels": channels,
        "pinned": seen.as_ref().map(|r| r.pinned.clone()).unwrap_or_default(),
        "muted": seen.as_ref().map(|r| r.muted.clone()).unwrap_or_default(),
        "next": ["pill board read <channel>", "pill board read --all --after <seq>"],
    }))
}

/// `board.read`, for [`read_here`].
async fn answer_board_read(record: &Record, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    let mut asked: BoardReadArgs = crate::tool_args::from_args(args).map_err(shape(name))?;
    let mut by_re = re_as_thread(&mut asked);
    if asked.wait.is_some_and(|w| w > 0) && asked.before.is_some() {
        return Err("`wait` waits for messages newer than `after`: leave out `before` to wait".into());
    }
    if let (Some(after), Some(before)) = (asked.after, asked.before) {
        if after >= before {
            return Err(format!("a range reads the seqs strictly between `after` and `before`: `after` ({after}) must be below `before` ({before})"));
        }
    }
    check_threads_read(&asked)?;
    let who = reader(record, actor, asked.project.clone()).await?;
    let agent = matches!(actor, Actor::Thread { .. });
    // `fields` no message could hold are refused now, never after
    // a wait: what the page says of its channel is checked with it.
    if agent && crate::projection::has_fields(&asked.fields) {
        let view = crate::projection::effective_view(asked.view, true, true, false);
        crate::projection::check_fields(&asked.fields, &board_post_keys(false), view)?;
    }
    if !asked.threads.is_empty() {
        return read_threads(record, actor, &who, &asked, agent).await;
    }
    let scope = if asked.all { BoardScope::All } else { scope_of(asked.channel.as_deref())? };
    let scope = board_scope(record, &who, scope).await?;
    if asked.thread.is_none() {
        who.scope(&scope)?;
    }
    let wait = asked.wait.unwrap_or(0).min(READ_WAIT_MOST);
    let deadline = crate::call_hold::until(tokio::time::Instant::now() + Duration::from_secs(u64::from(wait)));
    // Woken only when some board moves (`Record::follow_board`), and
    // read again only when this project's has: never on every
    // commit of the workspace.
    let mut follow = record.follow_board();
    loop {
        // Taken before the read: a board that moves after this is
        // seen by the wait below, never lost between the read and it.
        follow.borrow_and_update();
        let gen_before = record.board_gen(&who.project);
        let (project, filter, me, within) = (who.project.clone(), asked.filter.clone(), who.me.clone(), scope.clone());
        // Every reader's default is `BOARD_READ_DEFAULT` (a thread's
        // look over a channel had fewer threads of its own until it
        // came down to the same); `more` and `next` say there are others.
        let limit = pill_record::read_limit(asked.limit);
        let (thread, after, before) = (asked.thread, asked.after, asked.before);
        let notices = asked.notices.unwrap_or(thread.is_some() && !asked.latest_only);
        let by = actor.clone();
        let latest_only = asked.latest_only;
        // One thread's page as it is (`board_read_is_fast`) is read
        // on the short readers, never behind a long read; anything
        // that may look past its page on the shared ones.
        let fast = board_read_is_fast(&asked, limit, notices);
        let read = move |store: &pill_record::SqliteStore| {
            let mut matcher = store.board_matcher(&project, &by, within.clone(), &filter, me.as_deref())?;
            matcher.notices = notices;
            let query = BoardQuery { project, scope: within, thread, matcher, after, before, limit };
            let view = if latest_only { store.board_read_latest(&query)? } else { store.board_read(&query)? };
            Ok((store.revision(), view))
        };
        let (rev, mut view) = if fast { record.read_fast(read).await } else { record.read(read).await }.map_err(store_err)?;
        // A thread the caller may not read is refused as one that
        // is not there, word for word: a read never tells a hidden
        // thread, or where it is, from none.
        if let (Some(root), Some(seq)) = (&view.root, thread) {
            if !who.gate.allows(&root.path) {
                return Err(not_on_board(seq));
            }
            // `re` names a thread by its root alone, where `thread` is any
            // seq in it: a reply's is read as any read by `re` is, never as
            // its root's. After the gate, so a thread the caller may not read
            // is refused by any seq in it alike.
            if by_re.take().is_some_and(|re| re != root.seq) {
                who.scope(&scope)?;
                (asked.filter.re, asked.thread, asked.latest_only) = (Some(seq), None, false);
                continue;
            }
        }
        view.posts.retain(|p| who.gate.allows(&p.path));
        view.threads.retain(|t| who.gate.allows(&t.root.path));
        let empty = view.posts.is_empty() && view.threads.is_empty();
        if !empty || wait == 0 || tokio::time::Instant::now() >= deadline {
            let mut next = pill_record::next_of(&view, &scope);
            // Only the newest reply came: older ones that match are
            // read back from it.
            if let (true, true, Some(root), Some(newest)) = (asked.latest_only, view.more, &view.root, view.posts.first()) {
                next.push(format!("pill board read {} --before {}", root.seq, newest.seq));
            }
            // Which message brought each thread into a page read on
            // `after` a seq: a cut page reads on from its last.
            let moved: Vec<Option<u64>> = view.threads.iter().map(|t| t.moved).collect();
            // A poll for replies from the root on: the caller has
            // the root already. From before it, the root is new. A
            // task's root always comes: its state, claim and result
            // change after it was posted.
            let drop_root = asked.thread.is_some()
                && matches!((asked.after, &view.root), (Some(after), Some(root)) if after >= root.seq && root.task.is_none());
            let mut out = serde_json::to_value(&view).map_err(store_err)?;
            out["rev"] = json!(rev);
            out["next"] = json!(next);
            if agent {
                lean_for_a_thread(&mut out, drop_root);
                let at = match &scope {
                    BoardScope::All => "--all".to_owned(),
                    other => other.to_string(),
                };
                page_for_a_thread(&mut out, &asked, &moved, &at)?;
            }
            // Each read `next` says to run is filtered as this one
            // was: following it never widens the read.
            let flags = pill_record::filter_flags(&asked.filter);
            if let (false, Some(next)) = (flags.is_empty(), out["next"].as_array_mut()) {
                for line in next.iter_mut() {
                    if let Some(read) = line.as_str().filter(|l| l.starts_with("pill board read ")) {
                        *line = json!(format!("{read}{flags}"));
                    }
                }
            }
            return Ok(out);
        }
        // Nothing yet: wait for this project's board to move. Another
        // project's board moving is waited past without a read.
        loop {
            match tokio::time::timeout_at(deadline, follow.changed()).await {
                Ok(Err(_)) => return Err("the record stopped".into()),
                // The deadline: read once more, and answer.
                Err(_) => break,
                Ok(Ok(())) if record.board_gen(&who.project) == gen_before => continue,
                Ok(Ok(())) => {
                    // A burst of posts is read once, never past the deadline.
                    tokio::time::sleep(TRY_EVERY.min(deadline.saturating_duration_since(tokio::time::Instant::now()))).await;
                    break;
                }
            }
        }
    }
}

/// `board.search`, for [`read_here`].
async fn answer_board_search(record: &Record, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    let asked: BoardSearchArgs = crate::tool_args::from_args(args).map_err(shape(name))?;
    let who = reader(record, actor, asked.project.clone()).await?;
    let within = scope_of(asked.within.as_deref())?;
    let within = board_scope(record, &who, within).await?;
    who.scope(&within)?;
    let limit = pill_record::list_limit(asked.limit);
    let (project, words, before) = (who.project.clone(), asked.query.clone(), asked.before);
    let (rev, mut posts) = record
        .read(move |store| Ok((store.revision(), store.board_search(&project, &words, &within, before, limit)?)))
        .await
        .map_err(store_err)?;
    posts.retain(|p| who.gate.allows(&p.path));
    let next: Vec<String> = posts.first().map(|p| vec![format!("pill board read {}", p.thread_seq())]).unwrap_or_default();
    let mut out = json!({ "rev": rev, "project": who.project, "query": asked.query, "posts": posts, "next": next });
    if matches!(actor, Actor::Thread { .. }) {
        search_for_a_thread(&mut out);
    }
    Ok(out)
}

/// `board.tasks`, for [`read_here`].
async fn answer_board_tasks(record: &Record, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    let asked: BoardTasksArgs = crate::tool_args::from_args(args).map_err(shape(name))?;
    let who = reader(record, actor, asked.project.clone()).await?;
    let scope = scope_of(asked.channel.as_deref())?;
    let scope = board_scope(record, &who, scope).await?;
    who.scope(&scope)?;
    let states = states_of(asked.state.as_deref())?;
    let limit = pill_record::list_limit(asked.limit);
    let filter = pill_proto::BoardFilter { labels: asked.labels.clone(), by: asked.by.iter().cloned().collect(), ..Default::default() };
    let (project, me, within, by) = (who.project.clone(), who.me.clone(), scope.clone(), actor.clone());
    let (rev, mut tasks) = record
        .read(move |store| {
            let matcher = store.board_matcher(&project, &by, within.clone(), &filter, me.as_deref())?;
            Ok((store.revision(), store.board_tasks(&project, &within, &states, &matcher, limit)?))
        })
        .await
        .map_err(store_err)?;
    tasks.retain(|t| who.gate.allows(&t.path));
    let at = match &scope {
        BoardScope::All => "*".to_owned(),
        other => other.to_string(),
    };
    Ok(json!({ "rev": rev, "project": who.project, "tasks": tasks, "next": [format!("pill board tasks claim --ready {at} --wait 10m")] }))
}

/// `board.leases` and `board.schedules` and `board.watches`, for [`read_here`].
async fn answer_board_held(record: &Record, actor: &Actor, name: &str, args: Value, now: Millis) -> Result<Value, String> {
    let asked: BoardOnProject = crate::tool_args::from_args(args).map_err(shape(name))?;
    let who = reader(record, actor, asked.project.clone()).await?;
    let mine = if asked.mine { who.thread.clone() } else { None };
    if asked.mine && mine.is_none() {
        return Err("`mine` is a thread's: only a thread holds leases, schedules and watches".into());
    }
    // A thread is shown only what is held by a thread it sees: never
    // a lease, schedule or watch of one held from it (the
    // assistant's conversations, the owner's own) or across a
    // sealed compartment, as the threads index holds them.
    let sight = match &who.thread {
        Some(_) => Some(crate::reads::sight(record, actor).await?),
        None => None,
    };
    let sees = move |thread: &ThreadId| sight.as_ref().is_none_or(|s| s.sees_thread_id(thread));
    let (project, what, gate) = (who.project.clone(), name.to_owned(), who.gate.clone());
    let (rev, rows) = record
        .read(move |store| {
            let rows = match what.as_str() {
                "board.leases" => serde_json::to_value(store.board_leases(&project, mine.as_ref(), now)?.into_iter().filter(|l| gate.allows(&l.path) && sees(&l.holder)).collect::<Vec<_>>())?,
                "board.schedules" => serde_json::to_value(store.board_schedules(&project, mine.as_ref())?.into_iter().filter(|s| gate.allows(&s.path) && sees(&s.by)).collect::<Vec<_>>())?,
                _ => serde_json::to_value(store.board_watches(&project, mine.as_ref())?.into_iter().filter(|w| sees(&w.thread)).collect::<Vec<_>>())?,
            };
            Ok((store.revision(), rows))
        })
        .await
        .map_err(store_err)?;
    let key = name.trim_start_matches("board.");
    let mut out = json!({ "rev": rev, "project": who.project, "now": now, key: rows });
    if let Some(me) = &who.thread {
        own_first_for_a_thread(&mut out, key, me, asked.mine);
    }
    Ok(out)
}

/// `board.stats`, for [`read_here`].
async fn answer_board_stats(record: &Record, actor: &Actor, name: &str, args: Value, now: Millis) -> Result<Value, String> {
    let asked: BoardStatsArgs = crate::tool_args::from_args(args).map_err(shape(name))?;
    let who = reader(record, actor, asked.project.clone()).await?;
    let scope = scope_of(asked.channel.as_deref())?;
    let scope = board_scope(record, &who, scope).await?;
    who.scope(&scope)?;
    let since = now - i64::from(asked.since.unwrap_or(3600)) * 1000;
    // Counted over the channels the caller may read only: with no
    // channel named the scope is the whole board, hidden ones too.
    let (project, gate) = (who.project.clone(), who.gate.clone());
    let (rev, stats) = record.read(move |store| Ok((store.revision(), store.board_stats(&project, &scope, &gate, since, now)?))).await.map_err(store_err)?;
    let mut out = serde_json::to_value(&stats).map_err(store_err)?;
    out["rev"] = json!(rev);
    out["project"] = json!(who.project);
    Ok(out)
}

/// `board.grants_explain`, for [`read_here`].
async fn answer_board_grants_explain(record: &Record, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    let asked: BoardGrantsExplain = crate::tool_args::from_args(args).map_err(shape(name))?;
    let who = reader(record, actor, Some(asked.project.clone())).await?;
    let path = pill_proto::board_path(&asked.channel)?;
    let (project, typed, at) = (who.project.clone(), asked.who.clone(), path.clone());
    let by = actor.clone();
    let (grants, (whom, shown), from_outside) = record
        .read(move |store| {
            let (whom, shown) = store.board_who(&project, &by, &typed)?;
            // A thread of no project here: the owner's own thread
            // outside projects, the only one `board_who` finds so.
            let from_outside = match &whom.thread {
                Some(thread) => store.find::<Thread>(thread.as_str())?.is_some_and(|row| row.project.as_ref() != Some(&project)),
                None => false,
            };
            Ok((store.board_grants(&project)?, (whom, shown), from_outside))
        })
        .await
        .map_err(store_err)?;
    let decided = pill_record::grant_for(&grants, &whom, &at).cloned();
    let default = if whom.outside.is_some() {
        "nothing: an outside caller needs a grant"
    } else if from_outside {
        FROM_OUTSIDE
    } else {
        "read, post, label and claim on its own project's board; Hive threads administer it too"
    };
    // From outside the project a grant narrows read, post and label
    // and never widens past them (`reduce::board::may_on`): only
    // what it may do is said.
    let perms = decided.as_ref().map(|g| g.perms.iter().filter(|p| !from_outside || OUTSIDE_PERMS.contains(p)).map(|p| p.as_str()).collect::<Vec<_>>());
    let mut said = json!({
        "who": shown,
        "channel": path,
        "grant": decided,
        "perms": perms,
        "default": decided.is_none().then_some(default),
        "grants": grants,
    });
    if from_outside && decided.is_some() {
        said["cap"] = json!(FROM_OUTSIDE);
    }
    Ok(said)
}

/// `places.list`, for [`read_here`].
async fn answer_places_list(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, name: &str, now: Millis) -> Result<Value, String> {
    let mut list = crate::upkeep::read(record, name, actor, now).await?;
    // Agent-Managed nodes, by the integration they were made
    // through: never among the machines.
    list["agent_managed_sandboxes"] = built_on_heap(|| crate::agent_managed_nodes::for_places_list(record, with.places, actor)).await;
    // Each machine's version and its part in a rollout.
    if let Some(fleet) = with.places.and_then(|p| p.fleet.get()) {
        fleet.annotate(&mut list).await;
    }
    // How the relay connection is now, live: beside how screens
    // reach the hub, for whoever is shown that.
    if let (Some(relay), false) = (with.places.and_then(|p| p.relay.get()), list["connection"].is_null()) {
        list["relay_status"] = serde_json::to_value(relay.status()).unwrap_or_default();
    }
    // Sandbox jobs running and waiting, in all and on each provider,
    // with their caps, overflow and minutes used: counts alone, and to
    // anyone but the member and the hub, only of the providers the
    // caller's work reaches.
    if let Some(jobs) = with.places.and_then(|p| p.jobs.get()).cloned() {
        // On the heap: a read's future stays small (`way_in::future_sizes`).
        if let Some(mut status) = built_on_heap(|| jobs.sandbox_status()).await {
            // Threads' own sandboxes share their provider's host with
            // its jobs: said beside them, so one full of them never
            // reads as idle (`0/60`). Live here is running, starting
            // or waking. Then each provider's threads running in a
            // sandbox now (`running` alone, as its row says it):
            // counts alone, as its jobs are. One read of them for
            // both; none said when it fails, never a zero.
            if let Some(counts) = with.places.and_then(|p| p.sandbox_links_here()).and_then(|links| links.thread_vm_counts()) {
                crate::placement::with_thread_vms_status(&mut status, counts.iter().map(|(id, c)| (id, c.live, c.sleeping)));
                annotate_threads_running(&mut status, &counts);
            }
            if !matches!(actor, Actor::Member { .. } | Actor::Hub) {
                let told = built_on_heap(|| jobs.sandbox_providers_told(None, actor.thread())).await.unwrap_or_default();
                jobs.sandbox_status_kept_to(&mut status, &told);
            }
            list["sandbox_jobs"] = status;
        }
    }
    // Last, over all of the above: the member's and the hub's stay whole.
    if matches!(actor, Actor::Thread { .. }) {
        slim_places_list_for_thread(&mut list);
    }
    Ok(list)
}

/// Leaves out of a thread's `places.list` what no agent reads, so it fits
/// in one tool result: where each skill comes from and where the
/// computer-use driver was found (paths on the member's machines), the
/// settings a machine runs under where they are the ones it was set to, and
/// what is unset (`null` alone, never `false`, `0` or an empty value) at the
/// top and of each sandbox provider's jobs.
fn slim_places_list_for_thread(list: &mut Value) {
    fn rows<'a>(of: &'a mut Value, key: &str) -> impl Iterator<Item = &'a mut Value> {
        of.get_mut(key).and_then(Value::as_array_mut).into_iter().flatten()
    }
    fn unsourced(row: &mut Value) {
        for skill in rows(row, "skills").filter_map(Value::as_object_mut) {
            skill.remove("from");
        }
    }
    rows(list, "places").for_each(unsourced);
    rows(list, "nodes").for_each(unsourced);
    list.get_mut("hub_node").into_iter().for_each(unsourced);
    for machine in rows(list, "machines") {
        let Some(computer_use) = machine.get_mut("computer_use").and_then(Value::as_object_mut) else { continue };
        let set = computer_use.get("settings").cloned();
        let Some(status) = computer_use.get_mut("status").and_then(Value::as_object_mut) else { continue };
        status.remove("binary");
        // Kept where they differ: the machine does not run as it was set.
        if status.get("settings") == set.as_ref() {
            status.remove("settings");
        }
    }
    if let Some(jobs) = list.get_mut("sandbox_jobs") {
        for provider in rows(jobs, "providers").filter_map(Value::as_object_mut) {
            provider.retain(|_, value| !value.is_null());
        }
    }
    if let Some(list) = list.as_object_mut() {
        list.retain(|_, value| !value.is_null());
    }
}

/// `agent_node.list`, for [`read_here`].
async fn answer_agent_node_list(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, args: Value) -> Result<Value, String> {
    let _: pill_proto::reads::ReadAll = crate::tool_args::from_args(if args.is_null() { json!({}) } else { args }).map_err(|err| format!("the arguments of `agent_node.list`: {err}"))?;
    // On the heap: a read's future stays small (`way_in::future_sizes`).
    built_on_heap(|| crate::agent_managed_nodes::read(record, with.places, actor)).await
}

/// `sandboxes.list`, for [`read_here`].
async fn answer_sandboxes_list(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    let mut asked: pill_proto::reads::SandboxesList = crate::tool_args::from_args(args).map_err(shape(name))?;
    let places = with.places.ok_or("sandbox providers are read on the hub")?;
    // The provider named, else the workspace's default: its only
    // one, the one heavy jobs go to, or the sandbox the work's
    // target (its thread's, project's, or the workspace's) names.
    // A thread is never listed a provider whose reach leaves its
    // work out, named or by default.
    let by = actor.clone();
    let scope = record.read(move |store| list_scope(store, &by)).await.map_err(|err| err.to_string())??;
    // None named: every provider in reach that lists is asked, so
    // one that fails is said beside the others' sandboxes. With none
    // that lists, or a warm list, the default is taken as below.
    if asked.provider.is_none() && asked.list == pill_proto::reads::SandboxList::Live {
        // On the heap: a read's future stays small (`way_in::future_sizes`).
        if let Some(page) = built_on_heap(|| list_several(record, places, actor, &scope, &asked)).await {
            return page;
        }
    }
    let provider = pill_proto::sandbox_jobs::list_provider_for(&scope.ws.sandbox_providers, asked.provider.as_ref(), scope.target.as_ref(), scope.reaching.as_ref())?;
    // A thread sees its own project's sandboxes alone, and only of
    // a provider that says which project each is: nothing of
    // another project, sealed or not, is named to it.
    let Some(own) = scope.own else {
        // The member sees the threads' sandboxes the hub keeps
        // beside the provider's own list, asleep ones too.
        // Every live read of the member's is told apart (a thread's or
        // a job's, how it stands, what it runs), whatever the provider
        // runs: a provider for jobs alone too.
        if let (Actor::Member { member }, pill_proto::reads::SandboxList::Live) = (actor, asked.list) {
            let (items, capped, bindings) = member_live(record, places, member, provider, None).await?;
            // A provider that lists nothing, runs no thread and holds
            // none is refused as any list of it is.
            if lists_none(provider, &bindings) {
                return places.sandboxes.list(provider, &asked).await;
            }
            return Ok(crate::sandboxes::member_page(items, capped, bindings, &asked, provider.effective_capabilities().resume));
        }
        return places.sandboxes.list(provider, &asked).await;
    };
    let Some((project, name)) = own else { return Err("a thread outside any project sees no sandboxes".into()) };
    if let Some(why) = thread_list_refusal(asked.list, provider) {
        return Err(why);
    }
    let Actor::Thread { thread: caller } = actor else { return Err("a thread outside any project sees no sandboxes".into()) };
    // Live alone here (`thread_list_refusal`): one that lists none is
    // refused as any list of it is.
    if !provider.fields.live_sandboxes {
        return places.sandboxes.list(provider, &asked).await;
    }
    let labels = [name, project.to_string()];
    let ThreadLive { items, capped, jobs, seen } = thread_live(record, places, provider, caller, &project, &labels, None).await?;
    // Its own project's alone, by whichever words the provider has
    // for it: `projects` says those, or its id where there is none.
    let items = crate::sandboxes::of_project(items, &labels);
    asked.project = None;
    let mut answer = crate::sandboxes::thread_page(items, &jobs, &seen, &asked, capped);
    if answer["projects"].as_array().is_none_or(Vec::is_empty) {
        answer["projects"] = json!([project]);
    }
    Ok(answer)
}

/// `sandbox.preview`, for [`read_here`].
async fn answer_sandbox_preview(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    let asked: pill_proto::reads::SandboxPreview = crate::tool_args::from_args(args).map_err(shape(name))?;
    // A sandbox a job kept: its owner's (the thread's, its project's
    // Hive, or the member), through the provider's private address.
    // Held to its owner, not to the provider's reach now: it was
    // made while the reach covered the work, and like a job the hub
    // reattaches to (`jobs::reattachable`) or a destroy
    // (`sandbox.destroy`) it reaches a sandbox already made, never
    // picks a provider. A new job in it is held to that reach
    // (`sandbox_jobs::job_providers_for`).
    if let Some(sandbox) = &asked.sandbox {
        let places = with.places.ok_or("sandboxes are reached on the hub")?;
        let (provider, job) = kept_sandbox_reached(record, actor, sandbox, asked.provider.as_ref()).await?;
        if let Some(why) = kept_preview_refusal(&job, sandbox, record.now()) {
            return Err(why);
        }
        if asked.port == 0 {
            return Err("a port is 1 to 65535".into());
        }
        let endpoint = places.sandboxes.private_endpoint(&provider, sandbox, asked.port, places.config.sandbox_loopback_endpoints).await?;
        return Ok(kept_preview(&endpoint, asked.port, sandbox, &job, provider.effective_capabilities().endpoint_revoke));
    }
    let links = with.places.map(|p| p.sandbox_links()).transpose()?.flatten().ok_or("this hub runs no thread in a cloud sandbox")?;
    // A thread asks for its own sandbox's alone; the member names one.
    let thread = match (actor, &asked.thread) {
        (Actor::Thread { thread }, Some(named)) if named != thread => return Err("a thread previews its own sandbox alone".into()),
        (Actor::Thread { thread }, _) => thread.clone(),
        (Actor::Member { .. } | Actor::Hub, Some(named)) => named.clone(),
        (Actor::Member { .. } | Actor::Hub, None) => return Err("name the `thread` whose sandbox to preview".into()),
        _ => return Err("a thread or the member previews a sandbox".into()),
    };
    links.preview(&thread, asked.port).await
}

/// `sandbox.preview_revoke`, for [`read_here`].
async fn answer_sandbox_preview_revoke(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    // Refused here too, however it is asked: its tool is held from a
    // contact's conversation and a thread that only reads.
    crate::reads::held_from_thread(record, actor, name, crate::reads::Held::Changes).await?;
    let asked: pill_proto::reads::SandboxPreviewRevoke = crate::tool_args::from_args(args).map_err(shape(name))?;
    // A sandbox a job kept: whoever may preview it, while it may be.
    if let Some(sandbox) = &asked.sandbox {
        let places = with.places.ok_or("sandboxes are reached on the hub")?;
        let (provider, job) = kept_sandbox_reached(record, actor, sandbox, asked.provider.as_ref()).await?;
        if let Some(why) = kept_preview_refusal(&job, sandbox, record.now()) {
            return Err(why);
        }
        if asked.port == 0 {
            return Err("a port is 1 to 65535".into());
        }
        // A thread's own cloud sandbox is never reached so, even one
        // a job's id were to name: this path does not know its
        // server's port, whose link the hub runs the thread over.
        if places.sandbox_links()?.and_then(|links| links.bound_thread(&provider.id, sandbox)).is_some() {
            return Err(format!("`{}` is a thread's own cloud sandbox: name its `thread`, not `sandbox`", escape_unseen(sandbox)));
        }
        let done = places.sandboxes.revoke_private_endpoint(&provider, sandbox, asked.port).await?;
        return Ok(json!({ "port": done.port, "public": done.public, "sandbox": sandbox, "job": job.id, "revoked": done.revoked, "was_open": done.was_open }));
    }
    let links = with.places.map(|p| p.sandbox_links()).transpose()?.flatten().ok_or("this hub runs no thread in a cloud sandbox")?;
    // A thread revokes its own sandbox's; its project's Hive another
    // thread's of the project too, so a link a worker leaked is
    // ended at once; the member names one.
    let thread = match (actor, asked.thread) {
        (Actor::Thread { thread }, None) => thread.clone(),
        (Actor::Thread { thread }, Some(named)) if named == *thread => named,
        (Actor::Thread { thread }, Some(named)) => {
            let (me, of) = (thread.clone(), named.clone());
            if !record.read(move |store| hive_revokes_for(store, &me, &of)).await.map_err(store_err)? {
                return Err("a thread revokes its own sandbox's links alone, or as its project's Hive those of a thread of the project".into());
            }
            named
        }
        (Actor::Member { .. } | Actor::Hub, Some(named)) => named,
        (Actor::Member { .. } | Actor::Hub, None) => return Err("name the `thread` whose sandbox's links to revoke".into()),
        _ => return Err("a thread or the member revokes a sandbox's links".into()),
    };
    links.revoke_preview(&thread, asked.port).await
}

/// `sandbox.destroy`, for [`read_here`].
async fn answer_sandbox_destroy(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    let asked: pill_proto::reads::SandboxDestroy = crate::tool_args::from_args(args).map_err(shape(name))?;
    let places = with.places.ok_or("sandboxes are destroyed on the hub")?;
    // Never by a thread from under a person who drives a screen of it, nor
    // does one take it over until this is done. A sandbox it does not reach
    // is refused below, its screen unsaid.
    let _turns = match (actor, with.way) {
        (Actor::Thread { .. }, Some(way)) => match built_on_heap(|| kept_sandbox_reached(record, actor, &asked.sandbox, asked.provider.as_ref())).await {
            Ok((provider, _)) => built_on_heap(|| crate::sandbox_screens::turns_to_destroy(way, &provider.id, &asked.sandbox)).await?,
            Err(_) => Vec::new(),
        },
        _ => Vec::new(),
    };
    let done = built_on_heap(|| destroy_kept_sandbox(record, places, actor, asked)).await?;
    // A screen it had is stopped with it.
    if let (Some(way), Some(sandbox), Ok(provider)) = (with.way, done["sandbox"].as_str(), serde_json::from_value::<pill_proto::SandboxProviderId>(done["provider"].clone())) {
        built_on_heap(|| crate::sandbox_screens::sandbox_destroyed(way, &provider, sandbox)).await;
    }
    Ok(done)
}

/// Destroys a sandbox a job kept, for `actor`, as `sandbox.destroy` does:
/// whom it is reached by, never from under a job in it, and the record told.
pub(crate) async fn destroy_kept_sandbox(record: &Record, places: &crate::places::Places, actor: &Actor, asked: pill_proto::reads::SandboxDestroy) -> Result<Value, String> {
    let (provider, job) = match kept_sandbox_reached(record, actor, &asked.sandbox, asked.provider.as_ref()).await {
        Ok(kept) => kept,
        // No job says it kept it: one a job left as it was being
        // made (the hub restarted before its answer came), perhaps.
        // On the heap: a read's future stays small (`way_in::future_sizes`).
        Err(why) if why == no_kept_sandbox(&asked.sandbox) => return built_on_heap(|| destroy_orphan(record, places, actor, asked, why)).await,
        Err(why) => return Err(why),
    };
    // A thread's own cloud sandbox is never a job's to destroy, even
    // one a job's id were to name.
    if places.sandbox_links()?.and_then(|links| links.bound_thread(&provider.id, &asked.sandbox)).is_some() {
        return Err(format!("`{}` is a thread's own cloud sandbox: it is never destroyed here", escape_unseen(&asked.sandbox)));
    }
    // Never pulled out from under a job running in it, nor from
    // under the thread that keeps it while that thread works.
    let (who, id, on, keeper, now) = (actor.clone(), asked.sandbox.clone(), provider.id.clone(), job.clone(), record.now());
    if let Some(why) = record.read(move |store| kept_destroy_refusal(store, &who, &on, &id, &keeper, now)).await.map_err(|err| err.to_string())? {
        return Err(why);
    }
    // Marked being destroyed before the provider is asked: the
    // record weighs that mark with every `job.start` in its one
    // writer, refusing it while a job is queued or running in the
    // sandbox (one started since the check above) and refusing a
    // job in it while marked, so none starts there mid-destroy.
    let mark = |destroying: bool| {
        let id = format!("job-sandbox-destroying:{}:{destroying}:{}:{}", job.id, record.now(), DESTROY_MARKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        record.hub(id, pill_proto::command::Command::HubSandboxDestroying(pill_proto::command::SandboxDestroying { job: job.id.clone(), destroying }))
    };
    if let Err(refused) = mark(true).await {
        // Said to the hub, of every job in it: `actor` is told only
        // of those it may know of.
        let (who, on, id) = (actor.clone(), provider.id.clone(), asked.sandbox.clone());
        return Err(record.read(move |store| mark_destroy_refusal(store, &who, &on, &id, &refused)).await.map_err(store_err)?);
    }
    // The provider is asked every time, the record's word or not: a
    // sandbox its time to live ended, or one whose last destroy was
    // never recorded, is let go of all the same. One already gone is
    // destroyed as far as anyone may tell.
    let was_there = match places.sandboxes.destroy_gone_ok(&provider, &asked.sandbox).await {
        Ok(was_there) => was_there,
        Err(why) => {
            // Still there, as far as anyone may tell: run in again.
            // A destroy that timed out may yet have gone through;
            // its error is not told apart from a refusal here, so
            // the mark is cleared all the same (a job then started
            // in it fails `not_found`, as before the mark).
            if let Err(err) = mark(false).await {
                eprintln!("pill-hub: `{}` was not destroyed, and its mark could not be cleared (it lapses by itself): {err}", escape_unseen(&asked.sandbox));
            }
            return Err(format!("{} could not destroy `{}`: {why}", provider.name, escape_unseen(&asked.sandbox)));
        }
    };
    note_kept_destroyed(record, places, &provider.id, &job, &asked.sandbox).await?;
    Ok(json!({ "sandbox": asked.sandbox, "provider": provider.id, "job": job.id, "destroyed": true, "was_there": was_there }))
}

/// The sandbox `sandbox` that `job` kept is destroyed: what was sent into it
/// is let go, and the journal and the record say it is gone.
async fn note_kept_destroyed(record: &Record, places: &crate::places::Places, provider: &pill_proto::SandboxProviderId, job: &pill_proto::Job, sandbox: &str) -> Result<(), String> {
    forget_destroyed_uploads(&places.config.data, provider, sandbox);
    if let Some(jobs) = places.jobs.get() {
        jobs.kept_destroyed(job).await;
    }
    if !job.sandbox_destroyed {
        let command = pill_proto::command::Command::HubJobState(pill_proto::command::JobStateSet {
            job: job.id.clone(),
            state: job.state,
            exit_code: job.exit_code,
            reason: None,
            placement: None,
            output_bytes: 0,
            output_tail: None,
            sandbox_id: None,
            sandbox_destroyed: true,
        });
        record.hub(format!("job-sandbox-destroyed:{}", job.id), command).await.map_err(|why| format!("`{}` was destroyed, and the record could not be told: {why:?}", escape_unseen(sandbox)))?;
    }
    Ok(())
}

/// Destroys a sandbox on the member's word that it go now (`sandbox.stop`
/// with `kill`, Settings' Destroy), one that is no thread's own. Its
/// provider's `destroy`, never its `kill`, which may only stop it and keep
/// its disk (boat.dev's does). Unlike `sandbox.destroy`, a job in it does
/// not hold this off: the member was told it ends, and it fails as its
/// sandbox is gone. One already gone is destroyed.
pub(crate) async fn destroy_for_member(record: &Record, places: &crate::places::Places, provider: &pill_proto::SandboxProvider, sandbox: &str) -> Result<(), String> {
    let (id, on, now) = (sandbox.to_owned(), provider.id.clone(), record.now());
    let (keeper, in_use) = record
        .read(move |store| {
            let keeper = kept_sandbox_for(store, &Actor::Hub, &id, Some(&on), now)?.ok().map(|(_, job)| job);
            Ok((keeper, !store.active_jobs_in_sandbox(&on, &id)?.is_empty()))
        })
        .await
        .map_err(store_err)?;
    if keeper.is_some() && !in_use {
        // Marked first, so no job starts in it meanwhile.
        let asked = pill_proto::reads::SandboxDestroy { sandbox: sandbox.to_owned(), provider: Some(provider.id.clone()) };
        return destroy_kept_sandbox(record, places, &Actor::Hub, asked).await.map(|_| ());
    }
    places.sandboxes.destroy_gone_ok_fast(provider, sandbox).await.map_err(|why| format!("{} could not destroy `{}`: {why}", provider.name, escape_unseen(sandbox)))?;
    match keeper {
        Some(job) => note_kept_destroyed(record, places, &provider.id, &job, sandbox).await?,
        None => {
            forget_destroyed_uploads(&places.config.data, &provider.id, sandbox);
            if let Some(jobs) = places.jobs.get() {
                jobs.orphan_destroyed(&provider.id, sandbox);
            }
        }
    }
    Ok(())
}

/// `hub.move_preflight`, for [`read_here`].
async fn answer_hub_move_preflight(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    crate::reads::held_from_thread(record, actor, name, crate::reads::Held::Sealed).await?;
    let asked: pill_proto::reads::MovePreflight = crate::tool_args::from_args(args).map_err(shape(name))?;
    // Each check walks the hub's data folder: a thread checks a
    // few times a minute at most (TP-2 Review 2 N7).
    if let Actor::Thread { thread } = actor {
        if !crate::places::thread_preflight_allowed(thread) {
            return Err(format!("at most {} checks of a move a minute from one thread: wait, then check again", crate::places::THREAD_PREFLIGHTS_PER_MINUTE));
        }
    }
    let places = with.places.ok_or("a move is checked on the hub")?;
    // Each machine it would say something of, to a thread, is one its
    // work reaches: any other reads as one that is not there.
    if let Some(told) = crate::targets::machines_told(record, actor).await? {
        crate::places::preflight_told(record, &asked, told).await?;
    }
    crate::places::preflight(places, asked).await
}

/// `wiki.asset_read`, for [`read_here`].
async fn answer_wiki_asset_read(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    crate::reads::held_from_thread(record, actor, name, crate::reads::Held::Contacts).await?;
    crate::wiki::asset_read(with.way, record, actor, args).await
}

/// `outward.list`, for [`read_here`].
async fn answer_outward_list(record: &Record, actor: &Actor, args: Value) -> Result<Value, String> {
    let asked: pill_proto::OutwardListArgs = crate::tool_args::from_args(if args.is_null() { serde_json::json!({}) } else { args }).map_err(|err| format!("the arguments of `outward.list`: {err}"))?;
    let (who, limit) = (actor.clone(), asked.limit);
    let (rev, answer) = record.read(move |store| Ok((store.revision(), store.outward_list(&who, &asked)))).await.map_err(|err| err.to_string())?;
    let mut answer = answer.map_err(|err| err.to_string())?;
    answer["rev"] = serde_json::json!(rev);
    if matches!(actor, Actor::Thread { .. }) {
        outward_for_a_thread(&mut answer, limit);
    }
    Ok(answer)
}

/// A list of outward actions as a thread reads it, the member's left whole:
/// the newest, held under [`crate::projection::AGENT_READ_BYTE_CAP`] bytes,
/// at least one kept (Hill-Climb Wave 22B). Each is whole, as no other read
/// gives one by its id. Only a list cut here says so (`truncated`, `note`);
/// `total` counts all it may see, as before.
///
/// A `limit` the caller gave is given whole, past the cap or not, as
/// `page.read`'s `max_lines` is: with no cursor, it is how a thread reads
/// the older ones.
fn outward_for_a_thread(answer: &mut Value, limit: Option<u32>) {
    use crate::projection::{self, AGENT_READ_BYTE_CAP, NOTE_RESERVE};
    if limit.is_some() || projection::json_bytes(answer) <= AGENT_READ_BYTE_CAP {
        return;
    }
    let Some(Value::Array(actions)) = answer.get_mut("actions").map(Value::take) else { return };
    answer["actions"] = json!([]);
    let overhead = projection::json_bytes(answer) + NOTE_RESERVE;
    let (kept, dropped) = projection::cap_json_array(actions, AGENT_READ_BYTE_CAP, overhead);
    answer["actions"] = json!(kept);
    if dropped > 0 {
        answer["truncated"] = json!(true);
        answer["note"] = json!(format!("{dropped} more left off to keep this under {AGENT_READ_BYTE_CAP} B: narrow it with `project`, `query` or `status`, or pass a `limit` to get that many whole"));
    }
}

/// `deliverables.list` and `deliverables.get` and `deliverables.revisions` and `deliverables.notes` and `deliverables.pins`, for [`read_here`].
async fn answer_deliverables(record: &Record, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    // One deliverable's or one pin's reads are bounded look-ups a
    // person waits on (the Side Panel, Compare, a notice's card): on
    // the fast readers, never behind a scan; a list, whole revisions
    // past their cap or a batch of pins on the shared ones.
    let fast = deliverables_read_uses_fast_pool(name, &args);
    let (who, name) = (actor.clone(), name.to_owned());
    let read = move |store: &pill_record::SqliteStore| Ok((store.revision(), store.deliverables_read_with(&who, &name, args, &mut crate::tool_args::WithPath)));
    let (rev, answer) = if fast { record.read_fast(read).await } else { record.read(read).await }.map_err(|err| err.to_string())?;
    let mut answer = answer.map_err(|err| err.to_string())?;
    answer["rev"] = serde_json::json!(rev);
    Ok(answer)
}

/// `skill.get_file`, for [`read_here`].
async fn answer_skill_get_file(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    crate::reads::held_from_thread(record, actor, name, crate::reads::Held::Contacts).await?;
    crate::skills::get_file(with.way, record, actor, args).await
}

/// `node.detect_local_skills`, for [`read_here`].
async fn answer_node_detect_local_skills(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    crate::reads::held_from_thread(record, actor, name, crate::reads::Held::Sealed).await?;
    crate::reads::held_from_vm(record, actor, name).await?;
    crate::skills::detect_local_skills(with.way, record, actor, &with.owners_machines(record, actor).await?, args).await
}

/// `git.detect` and `git.verify`, for [`read_here`].
async fn answer_git(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    crate::reads::held_from_thread(record, actor, name, crate::reads::Held::Sealed).await?;
    if matches!(actor, Actor::Thread { .. }) && args.get("token").is_some_and(|token| !token.is_null()) {
        return Err("a thread never sends a token: keep it as a secret and name it in `sign_in` (`secret_ref`)".into());
    }
    // Either may have a machine's own CLI asked who is signed in.
    crate::reads::held_from_vm(record, actor, name).await?;
    let way = with.way.ok_or("Git accounts are checked on the hub")?;
    crate::git_setup::read(way, actor, &with.owners_machines(record, actor).await?, name, args).await
}

/// `memory.detect` and `memory.import_sessions`, for [`read_here`].
async fn answer_memory(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    let held = if name == "memory.import_sessions" { crate::reads::Held::Writes } else { crate::reads::Held::Sealed };
    crate::reads::held_from_thread(record, actor, name, held).await?;
    if name == "memory.detect" {
        crate::reads::held_from_vm(record, actor, name).await?;
    }
    let way = with.way.ok_or("Memory is filled on the hub")?;
    crate::memory_import::read(way, actor, &with.owners_machines(record, actor).await?, name, args).await
}

/// `files.list_on_node` and `files.read_from_node` and `files.grep` and `files.volumes` and `files.find` and `files.recent` and `files.reveal`, for [`read_here`].
async fn answer_node_files(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    let way = with.way.ok_or("files on a node are read on the hub")?;
    let files = way.files.get().ok_or("this hub reads no files yet")?;
    let machines = with.owners_machines(record, actor).await?;
    // On the heap: its walls and its answers stay out of every read's future.
    built_on_heap(|| files.agent_read_with(record, Some(way), actor, &machines, name, args, None)).await
}

/// `attachment.picture` and `attachment.file`, for [`read_here`].
async fn answer_attachment(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    crate::reads::held_from_thread(record, actor, name, crate::reads::Held::Sealed).await?;
    if name == "attachment.picture" {
        crate::visual_render::picture(with, actor, args).await
    } else {
        crate::visual_render::file(with, actor, args).await
    }
}

/// A ticket to stream a file (`TICKET_READ`), for [`read_here`].
async fn answer_stream_ticket(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, args: Value) -> Result<Value, String> {
    let way = with.way.ok_or("a file is streamed from the hub")?;
    way.streams.ticket(record, with, actor, args).await
}

/// A ticket to send a file up (`UPLOAD_TICKET_READ`), for [`read_here`].
async fn answer_upload_ticket(with: &crate::registry::ReadWith<'_>, actor: &Actor, args: Value) -> Result<Value, String> {
    let way = with.way.ok_or("a file is sent up to the hub")?;
    way.streams.upload_ticket(with, actor, args).await
}

/// A temporary public link to a file (`DOWNLOAD_LINK_READ`), for [`read_here`].
async fn answer_download_link(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    crate::reads::held_from_thread(record, actor, name, crate::reads::Held::Writes).await?;
    built_on_heap(|| crate::file_downloads::link(record, with, actor, args)).await
}

/// A metered media render (`MEDIA_RENDER_READS`), for [`read_here`].
async fn answer_media_render(with: &crate::registry::ReadWith<'_>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    let way = with.way.ok_or("renders are read through the hub")?;
    crate::integrations::media_render::read(way, actor, name, args).await
}

/// A cloud provider's document (`deliverable_providers::READS`), for [`read_here`].
async fn answer_cloud_document(with: &crate::registry::ReadWith<'_>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    let way = with.way.ok_or("a cloud document is synced on the hub")?;
    built_on_heap(|| crate::deliverable_providers::read(way, actor, name, args)).await
}

/// pill.link cards (`cards::app::READS`), for [`read_here`].
async fn answer_cards(with: &crate::registry::ReadWith<'_>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    let way = with.way.ok_or("cards are kept on the hub")?;
    // The member's own press makes a link public: never the hub's local
    // key's alone once a device is paired, no more than an answer is.
    if crate::cards::app::OPENS_LINKS.contains(&name) && with.machines(&way.record, actor).await? != crate::registry::Machines::Any {
        return Err(pill_record::DEVICE_ONLY.to_owned());
    }
    built_on_heap(|| crate::cards::app::read(way, actor, name, args)).await
}

/// Where a Deliverable's signature stands (NI-W6), for [`read_here`].
async fn answer_signature_status(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, args: Value) -> Result<Value, String> {
    let way = with.way.ok_or("signatures are followed on the hub")?;
    let envelopes = way.envelopes.get().ok_or("the hub is still starting: retry")?.clone();
    built_on_heap(|| envelopes.read(record, actor, args, record.now())).await
}

/// `dictation.status`, for [`read_here`]: the member's own prompt, never
/// across a sealed wall. A name or password in the provider's address is the
/// member's alone to read.
async fn answer_dictation_status(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    crate::reads::held_from_thread(record, actor, name, crate::reads::Held::Sealed).await?;
    let _: pill_proto::dictation::StatusRead = crate::tool_args::from_args(if args.is_null() { json!({}) } else { args }).map_err(shape(name))?;
    let places = with.places.ok_or("dictation is read on the hub")?;
    let mut status = places.dictation.status().await?;
    if !matches!(actor, Actor::Member { .. }) {
        status.transcription.base_url = pill_proto::userinfo::redact_address(&status.transcription.base_url);
    }
    serde_json::to_value(status).map_err(|err| err.to_string())
}

/// `tts.status`, for [`read_here`]: on a hub that offers read aloud of its
/// own, never across a sealed wall. A name or password in the provider's
/// address is the member's alone to read.
async fn answer_tts_status(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    crate::reads::held_from_thread(record, actor, name, crate::reads::Held::Sealed).await?;
    let _: pill_proto::tts::StatusRead = crate::tool_args::from_args(if args.is_null() { json!({}) } else { args }).map_err(shape(name))?;
    let places = with.places.ok_or("read aloud is read on the hub")?;
    if !with.way.is_some_and(|way| way.offers_feature(pill_proto::tts::HUB_TTS_FEATURE)) {
        return Err(crate::tools::TTS_NOT_OFFERED.into());
    }
    let mut status = places.tts.status().await?;
    if !matches!(actor, Actor::Member { .. }) {
        status.config.base_url = pill_proto::userinfo::redact_address(&status.config.base_url);
    }
    serde_json::to_value(status).map_err(|err| err.to_string())
}

/// `dictation.vocab`, for [`read_here`]: the member's own words and their
/// notes, never across a sealed wall.
async fn answer_dictation_vocab(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    crate::reads::held_from_thread(record, actor, name, crate::reads::Held::Sealed).await?;
    let asked: pill_proto::dictation::VocabRead = crate::tool_args::from_args(if args.is_null() { json!({}) } else { args }).map_err(shape(name))?;
    let places = with.places.ok_or("dictation is read on the hub")?;
    places.dictation.vocab(asked.query.as_deref()).await
}

/// `integration.extension_pair`, for [`read_here`].
async fn answer_integration_extension_pair(with: &crate::registry::ReadWith<'_>, actor: &Actor, args: Value) -> Result<Value, String> {
    let way = with.way.ok_or("an extension is set up through the hub")?;
    // It runs the browser's own program on its machine to look: never for the
    // hub's local key alone once a device is paired, as no step of the setup is
    // (`socket::HELD_BY_NAME`).
    if with.machines(&way.record, actor).await? != crate::registry::Machines::Any {
        return Err(pill_record::DEVICE_ONLY.to_owned());
    }
    crate::integrations::client_extension_pair(way, actor, &args).await
}

/// The integrations catalog (`CATALOG_READ`), for [`read_here`].
async fn answer_integration_catalog(with: &crate::registry::ReadWith<'_>, actor: &Actor, args: Value) -> Result<Value, String> {
    let way = with.way.ok_or("the catalog is read through the hub")?;
    match actor {
        Actor::Thread { thread } => crate::integrations::catalog_for_thread(way, thread, &args).await,
        _ => crate::integrations::client_catalog(way, actor, &args).await,
    }
}

/// A wallet's cards and accounts (`WALLET_LIST_READ`), for [`read_here`].
async fn answer_wallet_list(with: &crate::registry::ReadWith<'_>, actor: &Actor, args: Value) -> Result<Value, String> {
    let way = with.way.ok_or("a wallet is read through the hub")?;
    // It runs Link's program on each account's machine and says its cards,
    // bank accounts and balance: never for the hub's local key alone once a
    // device is paired, no more than an integration's setup is.
    if with.machines(&way.record, actor).await? != crate::registry::Machines::Any {
        return Err(pill_record::DEVICE_ONLY.to_owned());
    }
    crate::integrations::stripe_link::wallet_list(way, actor, &args).await
}

/// A ticket to a screen's VNC (`SESSION_VNC_TICKET_READ`), for [`read_here`]:
/// it drives a machine, so never for the hub's local key alone once a device
/// is paired, no more than taking the screen over is.
async fn answer_session_vnc_ticket(with: &crate::registry::ReadWith<'_>, actor: &Actor, args: Value) -> Result<Value, String> {
    let way = with.way.ok_or("a screen is watched through the hub")?;
    if with.machines(&way.record, actor).await? != crate::registry::Machines::Any {
        return Err(pill_record::DEVICE_ONLY.to_owned());
    }
    way.screens_vnc.ticket(way, actor, args).await
}

/// Which of a profile's secrets are kept (`SECRETS_STATUS_READ`), for [`read_here`].
async fn answer_secrets_status(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    crate::reads::held_from_vm(record, actor, name).await?;
    let way = with.way.ok_or("a profile's secrets are read through the hub")?;
    match actor {
        Actor::Thread { thread } => crate::integrations::secrets_status_for_thread(way, thread, &args).await,
        _ => crate::integrations::client_secrets_status(way, actor, &args).await,
    }
}

/// A kept sandbox the member destroyed: what the hub noted last sent into
/// it ([`crate::sandboxes::Ledger::upload_manifest`]) is let go at once,
/// not left for the manifests' own expiry.
fn forget_destroyed_uploads(data: &std::path::Path, provider: &pill_proto::SandboxProviderId, sandbox: &str) {
    crate::sandboxes::Ledger::new(data.join("sandbox-jobs.json")).clear_upload_manifest(provider.as_str(), sandbox);
}

/// What anyone is told of a sandbox they may not reach, or that is not there.
fn no_kept_sandbox(sandbox: &str) -> String {
    let sandbox = escape_unseen(sandbox);
    format!("no sandbox a job of yours kept is `{sandbox}` (`sandbox`, as its job said: `kept <id>`)")
}

/// `sandbox.destroy` of a sandbox no job says it kept: one a heavy job left
/// at its provider with nothing on the hub knowing its id (the hub
/// restarted while it was being made). Found in the provider's own list,
/// read again for one it does not show only so often
/// ([`crate::sandboxes::Sandboxes::member_item_for_lookup`]), and destroyed
/// only where [`orphan_refusal`] has nothing against it. One not there, not a job's, or not `actor`'s to reach is
/// said (`not_here`) as any other that is not there.
async fn destroy_orphan(record: &Record, places: &crate::places::Places, actor: &Actor, asked: pill_proto::reads::SandboxDestroy, not_here: String) -> Result<Value, String> {
    let sandbox = asked.sandbox;
    let who = actor.clone();
    // A contact's conversation reaches none, and is told nothing of providers.
    let scope = record.read(move |store| match &who {
        Actor::Thread { thread } if store.find::<Thread>(thread.as_str())?.is_none_or(|row| row.contact_conversation()) => Ok(None),
        _ => list_scope(store, &who).map(Result::ok),
    });
    let Some(scope) = scope.await.map_err(store_err)? else { return Err(not_here) };
    // The default, as `sandboxes.list` picks it: never one whose reach leaves
    // the thread's work out. One it names is held to whose the sandbox is,
    // not to the provider's reach now (the sandbox was made while it covered
    // the work), and one out of reach is never named to it before that.
    let reached = |named: Option<&pill_proto::SandboxProviderId>| pill_proto::sandbox_jobs::list_provider_for(&scope.ws.sandbox_providers, named, scope.target.as_ref(), scope.reaching.as_ref());
    let (provider, in_reach) = match &asked.provider {
        Some(id) => match scope.ws.sandbox_providers.iter().find(|p| &p.id == id) {
            Some(provider) => (provider.clone(), reached(Some(id)).is_ok()),
            None => return Err(not_here),
        },
        None => match reached(None) {
            Ok(provider) => (provider.clone(), true),
            // Several and none the default: naming one may find it.
            Err(why) if !scope.ws.sandbox_providers.is_empty() => return Err(format!("{not_here}; {why}")),
            Err(_) => return Err(not_here),
        },
    };
    if !provider.fields.live_sandboxes || !provider.fields.stop_action {
        return Err(not_here);
    }
    let item = match places.sandboxes.member_item_for_lookup(&provider, &sandbox).await {
        Ok(Some(item)) => item,
        Ok(None) => return Err(not_here),
        Err(why) if in_reach => return Err(format!("{} could not list its sandboxes, so `{}` could not be looked for: {why}", provider.name, escape_unseen(&sandbox))),
        Err(_) => return Err(not_here),
    };
    let job = item["job"].as_str().map(str::to_owned);
    // What the hub notes of the provider's sandboxes, all read after its
    // list was: the jobs asking for one first, then the ledger, which holds
    // a sandbox before its job stops asking.
    let jobs = places.jobs.get();
    let bound = places.sandbox_links()?.and_then(|links| links.bound_thread(&provider.id, &sandbox));
    let (who, on, id) = (actor.clone(), provider.id.clone(), sandbox.clone());
    let asking = {
        let (jobs, on) = (jobs.cloned(), provider.id.clone());
        move |job: &str| jobs.as_ref().is_some_and(|jobs| jobs.sandbox_asked_for(&on, job))
    };
    let ledger = crate::sandboxes::Ledger::new(places.config.data.join("sandbox-jobs.json"));
    let refused = record.read(move |store| orphan_refusal(store, &who, &on, &id, &item, bound.as_ref(), &asking, || leased_for(&ledger, &on))).await.map_err(store_err)?;
    match refused {
        None => {}
        Some(Refused::NotHere) => return Err(not_here),
        Some(Refused::Why(why)) => return Err(why),
    }
    let was_there = places.sandboxes.destroy_gone_ok(&provider, &sandbox).await.map_err(|why| format!("{} could not destroy `{}`: {why}", provider.name, escape_unseen(&sandbox)))?;
    forget_destroyed_uploads(&places.config.data, &provider.id, &sandbox);
    if let Some(jobs) = jobs {
        jobs.orphan_destroyed(&provider.id, &sandbox);
    }
    Ok(json!({ "sandbox": sandbox, "provider": provider.id, "job": job, "destroyed": true, "was_there": was_there, "orphaned": true }))
}

/// Why a sandbox no job says it kept is not destroyed ([`orphan_refusal`]).
#[derive(Debug, PartialEq)]
pub(crate) enum Refused {
    /// Not `actor`'s to know of: said as one that is not there.
    NotHere,
    Why(String),
}

/// Why the sandbox `sandbox` of `provider`, as its list has it now (`item`)
/// and which no job of the record kept, is not `actor`'s to destroy, if it
/// is not. Whose it is, first: never said to anyone else.
/// - It is a heavy job's by its provider's word, for a thread the record
///   has: its job's, else the one it names. A thread destroys its own; its
///   project's Hive, one of a thread of the project it sees (never across a
///   sealed wall, nor a contact's conversation's), and not while that
///   thread works. The member and the hub, any.
/// - Never a thread's own cloud sandbox (`bound`: that thread), said so only
///   to whom that thread is reached by the same rule, whatever the provider
///   says of it.
/// - Never one a job may be using or getting now: one the ledger
///   (`leased`, this provider's) notes and not as doomed; one a queued or
///   running job names; one of a job still queued or running, or whose
///   sandbox the hub is asking for (`asking`). One that names no job (made
///   before jobs were labelled) may be any sandbox its thread's jobs are
///   getting: refused while one of them runs there and its sandbox is not
///   known yet. The job is named only to whom it is told ([`JobsTold`]):
///   anyone else is refused all the same, and told no more than that.
#[allow(clippy::too_many_arguments)]
pub(crate) fn orphan_refusal(
    store: &pill_record::SqliteStore,
    actor: &Actor,
    provider: &pill_proto::SandboxProviderId,
    sandbox: &str,
    item: &Value,
    bound: Option<&ThreadId>,
    asking: &dyn Fn(&str) -> bool,
    leased: impl FnOnce() -> Vec<crate::sandboxes::Leased>,
) -> Result<Option<Refused>, pill_record::StoreError> {
    let job = item["job"].as_str();
    let job_s = job.is_some() || item["kind"] == "job" || item["name"].as_str().is_some_and(|n| n.trim().starts_with("pill-job-"));
    let row = match job {
        Some(job) => store.find::<pill_proto::Job>(job)?,
        None => None,
    };
    let named = crate::sandboxes::named_thread(item);
    // A provider that says a job's sandbox is another thread's is believed
    // of neither.
    if row.as_ref().zip(named.as_ref()).is_some_and(|(row, named)| row.thread.as_str() != named) {
        return Ok(Some(Refused::NotHere));
    }
    let owner = match row.as_ref().map(|row| row.thread.to_string()).or(named) {
        Some(thread) => store.find::<Thread>(&thread)?,
        None => None,
    };
    match actor {
        Actor::Member { .. } | Actor::Hub => {}
        Actor::Thread { thread } => {
            let (Some(me), Some(owner)) = (store.find::<Thread>(thread.as_str())?, &owner) else { return Ok(Some(Refused::NotHere)) };
            let reached = |of: &Thread| Ok::<bool, pill_record::StoreError>(!me.contact_conversation() && !of.contact_conversation() && (of.id == me.id || hive_reaches(store, &me, of)?));
            if !reached(owner)? {
                return Ok(Some(Refused::NotHere));
            }
            if let Some(bound) = bound.filter(|bound| **bound != owner.id) {
                let of = store.find::<Thread>(bound.as_str())?;
                if !of.as_ref().map(reached).transpose()?.unwrap_or(false) {
                    return Ok(Some(Refused::NotHere));
                }
            }
        }
        _ => return Ok(Some(Refused::NotHere)),
    }
    let why = |why: String| Ok(Some(Refused::Why(why)));
    // The id as a refusal says it: one from before ids were held to what
    // shows may hold anything.
    let said = escape_unseen(sandbox);
    if bound.is_some() {
        return why(format!("`{said}` is a thread's own cloud sandbox: it is never destroyed here"));
    }
    // Not said to be a job's, or one a job the caller does not reach kept.
    if !job_s || store.kept_sandbox_jobs(sandbox)?.iter().any(|row| row.kept_sandbox(provider, sandbox)) {
        return Ok(Some(Refused::NotHere));
    }
    // By these jobs, each with its thread where the record has it: the
    // first `actor` is told of is named, or none is.
    let in_use = |by: Vec<(&str, Option<&ThreadId>)>| {
        let told = JobsTold::of(store, actor, by.iter().filter_map(|(_, thread)| *thread))?;
        why(match by.iter().find(|(_, thread)| told.names(*thread)) {
            Some((job, _)) => format!("`{said}` is in use: job `{job}` runs in it, or it is being made for it, now. Wait for its end, or stop it first (`job_stop`), then destroy the sandbox"),
            None => format!("`{said}` is in use: another active job runs in it, or it is being made for one, now. Wait for it to end, then destroy the sandbox"),
        })
    };
    // Before the ledger is read: see [`destroy_orphan`].
    let active: Vec<(bool, pill_proto::Job)> = store.active_sandbox_jobs()?.into_iter().map(|row| (asking(row.id.as_str()), row)).collect();
    if let Some(job) = job.filter(|job| asking(job)) {
        return in_use(vec![(job, row.as_ref().map(|row| &row.thread))]);
    }
    let leased = leased();
    let noted: Vec<&str> = leased.iter().filter(|l| l.sandbox == sandbox && !l.doomed).map(|l| l.job.as_str()).collect();
    if !noted.is_empty() {
        let rows = noted.iter().map(|job| store.find::<pill_proto::Job>(job)).collect::<Result<Vec<_>, _>>()?;
        return in_use(noted.into_iter().zip(rows.iter().map(|row| row.as_ref().map(|row| &row.thread))).collect());
    }
    if let Some(row) = row.as_ref().filter(|row| !row.state.ended()) {
        return in_use(vec![(row.id.as_str(), Some(&row.thread))]);
    }
    let mut by = Vec::new();
    for (asking, row) in &active {
        let Some(asked) = &row.sandbox else { continue };
        // On this provider: placed there, or, placed nowhere yet, one it
        // may run on as asked.
        let here = match &row.placement {
            Some(p) => &p.provider == provider,
            None => asked.allows_provider(provider),
        };
        if here && (asked.sandbox.as_deref() == Some(sandbox) || row.sandbox_id.as_deref() == Some(sandbox)) {
            by.push((row.id.as_str(), Some(&row.thread)));
            continue;
        }
        // Which job it is for is not said: any its thread's jobs are getting.
        let may_be_its = job.is_none() && owner.as_ref().is_none_or(|owner| owner.id == row.thread);
        // Queued and never placed: none was asked for it yet.
        let placed_here = row.placement.as_ref().is_some_and(|p| &p.provider == provider) || (row.placement.is_none() && row.state == pill_proto::JobState::Running && here);
        // Its own sandbox known: the one named, the one it keeps, or the one
        // the ledger notes (one it does not keep is never on its row).
        let known = asked.sandbox.is_some() || row.sandbox_id.is_some() || leased.iter().any(|l| l.job == row.id.as_str() && !l.doomed);
        if may_be_its && (*asking || (placed_here && !known)) {
            by.push((row.id.as_str(), Some(&row.thread)));
        }
    }
    if !by.is_empty() {
        return in_use(by);
    }
    if let (Actor::Thread { thread }, Some(owner)) = (actor, &owner) {
        if thread != &owner.id {
            if let Some(said) = working_owner_refusal(sandbox, owner) {
                return why(said);
            }
        }
    }
    Ok(None)
}

/// Whose jobs an actor is told of by name (a job's id, its thread and its
/// state) where one keeps a sandbox from being destroyed. What it is not
/// told of refuses it all the same, and is never named nor counted.
enum JobsTold {
    /// The member and the hub: any, one the record has no row of too.
    All,
    /// A thread: its own, and those of its project's threads it sees
    /// ([`agent_seen_threads`]: never one across a sealed wall), never a
    /// contact's conversation's. A contact's conversation, a thread the
    /// record does not have and any other actor: none.
    Of(HashSet<ThreadId>),
}

impl JobsTold {
    /// Read for the jobs of `threads` alone, in one look.
    fn of<'a>(store: &pill_record::SqliteStore, actor: &Actor, threads: impl Iterator<Item = &'a ThreadId>) -> Result<JobsTold, pill_record::StoreError> {
        let me = match actor {
            Actor::Member { .. } | Actor::Hub => return Ok(JobsTold::All),
            Actor::Thread { thread } => store.find::<Thread>(thread.as_str())?.filter(|me| !me.contact_conversation()),
            _ => None,
        };
        let Some(me) = me else { return Ok(JobsTold::Of(HashSet::new())) };
        let mut told = HashSet::from([me.id.clone()]);
        let mut others = Vec::new();
        for id in threads.filter(|id| **id != me.id).collect::<HashSet<_>>() {
            if store.find::<Thread>(id.as_str())?.is_some_and(|row| !row.contact_conversation()) {
                others.push(id.clone());
            }
        }
        if let Some(project) = me.project.as_ref().filter(|_| !others.is_empty()) {
            told.extend(agent_seen_threads(store, &me.id, project, others)?);
        }
        Ok(JobsTold::Of(told))
    }

    /// Whether a job of `thread` is named (none: the record has no such job).
    fn names(&self, thread: Option<&ThreadId>) -> bool {
        match self {
            JobsTold::All => true,
            JobsTold::Of(told) => thread.is_some_and(|thread| told.contains(thread)),
        }
    }
}

/// Whether `me` is its project's Hive and `owner` a thread of that project
/// it sees: never one across a sealed wall.
fn hive_reaches(store: &pill_record::SqliteStore, me: &Thread, owner: &Thread) -> Result<bool, pill_record::StoreError> {
    Ok(me.project.is_some() && owner.project == me.project && is_hive_thread(store, me)? && sees_of_its_project(store, me, owner)?)
}

/// Whether `caller` may revoke the preview links of `named`'s sandbox, not
/// being that thread: as its project's Hive alone, and one that writes (as
/// `job.stop`'s own rule, `thread_answers_for`); never a parent, a peer,
/// another project's Hive nor one across a sealed wall, and never from or
/// for a contact's conversation. One that is not there is refused alike.
fn hive_revokes_for(store: &pill_record::SqliteStore, caller: &ThreadId, named: &ThreadId) -> Result<bool, pill_record::StoreError> {
    let (Some(me), Some(owner)) = (store.find::<Thread>(caller.as_str())?, store.find::<Thread>(named.as_str())?) else { return Ok(false) };
    if me.contact_conversation() || owner.contact_conversation() {
        return Ok(false);
    }
    Ok(hive_reaches(store, &me, &owner)? && !crate::runner::reads_only_of(store, &me)?)
}

/// Whether `owner` is a thread of `me`'s project that `me` sees: never one
/// across a sealed wall. What a Hive reaches, `me` known to be one.
pub(crate) fn sees_of_its_project(store: &pill_record::SqliteStore, me: &Thread, owner: &Thread) -> Result<bool, pill_record::StoreError> {
    let Some(project) = &me.project else { return Ok(false) };
    Ok(agent_seen_threads(store, &me.id, project, vec![owner.id.clone()])?.contains(&owner.id))
}

/// Whether a thread is its project's Hive.
pub(crate) fn is_hive_thread(store: &pill_record::SqliteStore, me: &Thread) -> Result<bool, pill_record::StoreError> {
    let Some(project) = &me.project else { return Ok(false) };
    let project = store.find::<pill_proto::Project>(project.as_str())?;
    let role = match &me.role {
        Some(role) => store.find::<pill_proto::Role>(role.as_str())?,
        None => None,
    };
    Ok(project.is_some_and(|p| pill_record::is_hive(&p, me, role.as_ref())))
}

/// Why another thread does not destroy a sandbox of `owner`'s now: it works.
fn working_owner_refusal(sandbox: &str, owner: &Thread) -> Option<String> {
    matches!(owner.state, pill_proto::ThreadState::Running | pill_proto::ThreadState::Queued).then(|| {
        format!(
            "`{}` is kept by thread `{}`, which is working now and may be using it (a preview, a hub it runs): ask it (`thread_ask_peer`) to destroy it once done, or stop its turn first",
            escape_unseen(sandbox),
            owner.id
        )
    })
}

/// The provider and the job of a sandbox a job made and kept, when `actor`
/// may reach it: the member or the hub any; a thread one its own job kept,
/// or one a job of a thread of its project it sees kept, as its project's
/// Hive or as the thread that took over that job's work (the record's one
/// rule, `pill_record::keeper_reached`: never across a sealed wall); never
/// a contact's conversation, never another project's, never one no job kept
/// (a thread's own cloud sandbox among them). One not reached is said not
/// to be there, whether it is or not. One kept from before ids were held to
/// what shows is reached too, to be destroyed: any other call to its
/// provider refuses it.
async fn kept_sandbox_reached(record: &Record, actor: &Actor, sandbox: &str, provider: Option<&pill_proto::SandboxProviderId>) -> Result<(pill_proto::SandboxProvider, pill_proto::Job), String> {
    crate::sandboxes::sandbox_id_let_go(sandbox)?;
    let (who, id, named) = (actor.clone(), sandbox.to_owned(), provider.cloned());
    let now = record.now();
    record.read(move |store| kept_sandbox_for(store, &who, &id, named.as_ref(), now)).await.map_err(|err| err.to_string())?
}

/// [`kept_sandbox_reached`], read from the record at `now` (the record's
/// clock, which a successor's lease is weighed by).
pub(crate) fn kept_sandbox_for(store: &pill_record::SqliteStore, actor: &Actor, sandbox: &str, provider: Option<&pill_proto::SandboxProviderId>, now: pill_proto::Millis) -> Result<Result<(pill_proto::SandboxProvider, pill_proto::Job), String>, pill_record::StoreError> {
    let not_here = || Err(no_kept_sandbox(sandbox));
    let caller: Option<Thread> = match actor {
        Actor::Member { .. } | Actor::Hub => None,
        Actor::Thread { thread } => match store.find::<Thread>(thread.as_str())? {
            Some(row) if !row.contact_conversation() => Some(row),
            _ => return Ok(not_here()),
        },
        _ => return Ok(Err("a thread or the member reaches a sandbox a job kept".into())),
    };
    // Asked once, not again for each job that kept one of this id.
    let hive = match &caller {
        Some(me) => is_hive_thread(store, me)?,
        None => false,
    };
    let providers = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.map(|w| w.sandbox_providers).unwrap_or_default();
    // What the caller took over, read once, and only when a job neither its
    // own nor seen as Hive needs it.
    let mut succession: Option<pill_record::Succession> = None;
    let mut reached: Vec<(pill_proto::SandboxProvider, pill_proto::Job)> = Vec::new();
    for job in store.kept_sandbox_jobs(sandbox)? {
        let Some(on) = job.placement.as_ref().map(|p| p.provider.clone()) else { continue };
        if provider.is_some_and(|named| *named != on) || !job.kept_sandbox(&on, sandbox) {
            continue;
        }
        let mine = match &caller {
            None => true,
            Some(me) if job.thread == me.id => true,
            Some(me) => {
                let owner = store.find::<Thread>(job.thread.as_str())?;
                if !hive && succession.is_none() {
                    succession = Some(store.kept_sandbox_succession(me, now)?);
                }
                let none = pill_record::Succession::default();
                pill_record::keeper_reached(me, hive, owner.as_ref(), &job, succession.as_ref().unwrap_or(&none), |owner| sees_of_its_project(store, me, owner))?
            }
        };
        if !mine {
            continue;
        }
        let Some(found) = providers.iter().find(|p| p.id == on) else { continue };
        reached.push((found.clone(), job));
    }
    // A sandbox's newest job first: the one that keeps it now.
    reached.sort_by_key(|(_, job)| std::cmp::Reverse(job.at));
    let providers_of: std::collections::BTreeSet<String> = reached.iter().map(|(p, _)| p.id.to_string()).collect();
    Ok(match (reached.into_iter().next(), providers_of.len()) {
        (None, _) => not_here(),
        (Some(_), n) if n > 1 => Err(format!("`{}` is kept on {n} providers: name its `provider`", escape_unseen(sandbox))),
        (Some(found), _) => Ok(found),
    })
}

/// Tells each mark of a kept sandbox being destroyed, or cleared, from
/// another made in the same millisecond (`hub.sandbox_destroying`).
static DESTROY_MARKS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Why the sandbox `sandbox` on `provider`, kept by `keeper`, is not
/// destroyed for `actor` now, if it is not:
/// - a job is queued or running in it (run again in it, `sandbox: <id>`,
///   or the job keeping it not ended yet), or stopping (`job_stop` asked,
///   its end not yet in): its command would be cut off mid-run, its
///   sandbox gone (`404 not_found`) under it
///   ([`kept_active_jobs_refusal`]);
/// - `actor` is another thread (its project's Hive, or the one that took
///   over its work) and the thread that keeps it is working now (its turn running or queued): that thread may
///   be using it outside any job, as through `sandbox_preview`.
///
/// The member is held to the first alone. A destroyed one, or one past its
/// time to live at `now`, is never refused (destroying it again is harmless).
///
/// A preview's link handed on to another thread (a QA thread given it in a
/// handoff, which may not ask for it itself) is not seen by the hub: its
/// traffic goes to the provider, never through here, and nothing records
/// who holds the link. That borrower's work is not weighed here: whoever
/// lent the link (the keeping thread, or its project's Hive) destroys the
/// sandbox only after the borrower's verdict is in (`playbooks/qa-preview`
/// §6). The record's own check, as the sandbox is marked being destroyed
/// (`hub.sandbox_destroying`), refuses the first alone again, atomically
/// with every `job.start`.
pub(crate) fn kept_destroy_refusal(store: &pill_record::SqliteStore, actor: &Actor, provider: &pill_proto::SandboxProviderId, sandbox: &str, keeper: &pill_proto::Job, now: Millis) -> Result<Option<String>, pill_record::StoreError> {
    if keeper.sandbox_destroyed || keeper.sandbox_lapsed(now) {
        return Ok(None);
    }
    if let Some(why) = kept_active_jobs_refusal(store, actor, provider, sandbox)? {
        return Ok(Some(why));
    }
    if let Actor::Thread { thread } = actor {
        if thread != &keeper.thread {
            if let Some(owner) = store.find::<Thread>(keeper.thread.as_str())? {
                if let Some(why) = working_owner_refusal(sandbox, &owner) {
                    return Ok(Some(why));
                }
            }
        }
    }
    Ok(None)
}

/// Why the sandbox `sandbox` on `provider` is not destroyed while jobs are
/// queued, running or stopping in it, if any are. Only those `actor` is
/// told of ([`JobsTold`]) are named and counted, in the record's own words
/// ([`pill_record::kept_sandbox_in_use_refusal`]); with none of them, it is
/// refused all the same and told no more ([`kept_in_use_redacted`]).
fn kept_active_jobs_refusal(store: &pill_record::SqliteStore, actor: &Actor, provider: &pill_proto::SandboxProviderId, sandbox: &str) -> Result<Option<String>, pill_record::StoreError> {
    let mut active = store.active_jobs_in_sandbox(provider, sandbox)?;
    if active.is_empty() {
        return Ok(None);
    }
    let told = JobsTold::of(store, actor, active.iter().map(|job| &job.thread))?;
    active.retain(|job| told.names(Some(&job.thread)));
    // Of none left the record's words say nothing: never read as free.
    Ok(Some(pill_record::kept_sandbox_in_use_refusal(&escape_unseen(sandbox), &active).unwrap_or_else(|| kept_in_use_redacted(sandbox))))
}

/// What a caller is told of a kept sandbox in use by jobs it is told
/// nothing of.
fn kept_in_use_redacted(sandbox: &str) -> String {
    format!("`{}` is in use: another active job runs in it now. Wait for it to end, then destroy the sandbox", escape_unseen(sandbox))
}

/// What `actor` is told when the record refuses to mark the sandbox
/// `sandbox` on `provider` as being destroyed (`refused`). The mark is the
/// hub's, so the record names every job in it, one started since
/// [`kept_destroy_refusal`] was asked: the member and the hub are told
/// that. Anyone else is told again of the jobs there now, as `actor` may
/// know of them, or, with none left, only that it is in use. Any other
/// conflict is taken for that one, so none is ever passed on that names a
/// job. Two name none, and are: that another destroy holds it, and that the
/// hub is frozen for its move ([`crate::record::is_frozen_out`]). The
/// record says a sandbox's id as it is kept, so its words are written out
/// here ([`escape_unseen`]), once they are told apart.
fn mark_destroy_refusal(store: &pill_record::SqliteStore, actor: &Actor, provider: &pill_proto::SandboxProviderId, sandbox: &str, refused: &pill_proto::Rejected) -> Result<String, pill_record::StoreError> {
    let names_jobs = match (actor, refused) {
        (Actor::Member { .. } | Actor::Hub, _) => false,
        (_, refused) if crate::record::is_frozen_out(refused) => false,
        (_, pill_proto::Rejected::Conflict { reason }) => *reason != format!("`{sandbox}` is being destroyed already: wait for that destroy's end"),
        _ => false,
    };
    if !names_jobs {
        return Ok(escape_unseen(&refused.to_string()));
    }
    Ok(kept_active_jobs_refusal(store, actor, provider, sandbox)?.unwrap_or_else(|| kept_in_use_redacted(sandbox)))
}

/// Why the sandbox `sandbox` that `job` kept is never offered to preview
/// at `now` (the record's clock), if it is not: destroyed or being
/// destroyed, or past the time to live its job kept it for. Its provider
/// may not have ended it yet then (a later job's keep-alive or a member's
/// wake moves its end, which the record is not told), so the words do not
/// say it has: a destroy still works ([`kept_destroy_refusal`]).
pub(crate) fn kept_preview_refusal(job: &pill_proto::Job, sandbox: &str, now: pill_proto::Millis) -> Option<String> {
    let sandbox = escape_unseen(sandbox);
    if job.sandbox_destroyed {
        return Some(format!("the sandbox `{sandbox}` was destroyed"));
    }
    if job.sandbox_destroying_at(now) {
        return Some(format!("the sandbox `{sandbox}` is being destroyed (`sandbox_destroy`)"));
    }
    if job.sandbox_lapsed(now) {
        return Some(format!("the sandbox `{sandbox}` reached the time to live its job kept it for, and its provider may have ended it: run the job in a new sandbox, or destroy this one (`sandbox_destroy`) to be sure it is gone"));
    }
    None
}

/// A kept sandbox's preview, as a thread's is said
/// (`SandboxLinks::preview`): its private address, the headers it takes,
/// only when it takes any, and whether its links can be revoked early
/// (`revocable`). It stops working when its plugin says, or as the
/// sandbox's own time to live runs out (`job`'s), whichever comes first.
/// Where that is the sandbox's, its lifetime is `ttl`: no plugin's
/// `until_revoked` or `until_stopped`, nor silence, is said beside a time
/// it ends at all the same. Any other word of the plugin's own is kept.
fn kept_preview(endpoint: &crate::sandboxes::SandboxEndpoint, port: u16, sandbox: &str, job: &pill_proto::Job, revocable: bool) -> Value {
    let mut said = json!({ "url": endpoint.url, "port": port, "public": false, "sandbox": sandbox, "job": job.id, "revocable": revocable });
    if !endpoint.headers.is_empty() {
        said["headers"] = json!(endpoint.headers);
    }
    let sandbox_ends = job.sandbox_expires_at();
    if let Some(at) = endpoint.expires_at.into_iter().chain(sandbox_ends).min() {
        said["expires_at"] = json!(at);
    }
    let capped = sandbox_ends.is_some_and(|ends| endpoint.expires_at.is_none_or(|at| ends < at));
    let lifetime = match endpoint.lifetime.as_deref() {
        None | Some("until_revoked" | "until_stopped") if capped => Some("ttl"),
        lifetime => lifetime,
    };
    if let Some(lifetime) = lifetime {
        said["lifetime"] = json!(lifetime);
    }
    said
}

/// `models.search`: models.dev's catalog, searched in the hub's own copy.
/// It may read models.dev, so never for a contact's conversation or a
/// sealed compartment's thread, nor for anyone but a member or a thread.
async fn answer_models_search(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, args: Value) -> Result<Value, String> {
    crate::reads::held_from_thread(record, actor, pill_proto::reads::MODELS_SEARCH_READ, crate::reads::Held::Sealed).await?;
    match with.way {
        Some(way) => crate::models_dev::search(way, args).await,
        None => Err("this hub cannot search models.dev here".into()),
    }
}

/// `pill_router.probe`: a look at a pill-router, connected or not, at the
/// address given (left out: the connected one's, else pill-router on this
/// machine). The member's app may send the key the member typed
/// (`api_key`), never the one the hub keeps. A thread (a lazy tool since
/// TP-2; never a contact's conversation's or a sealed compartment's) sends
/// no key: the key the hub keeps (`pill-router:key`) goes only to the
/// pill-router the workspace connected, at its own address, never to an
/// address a thread names. What it found is said back, never a key.
async fn pill_router_probe(record: &Record, with: &crate::registry::ReadWith<'_>, actor: &Actor, args: Value, now: Millis) -> Result<Value, String> {
    let thread = match actor {
        Actor::Member { .. } => false,
        Actor::Thread { .. } => {
            crate::reads::held_from_thread(record, actor, "pill_router.probe", crate::reads::Held::Sealed).await?;
            true
        }
        _ => return Err("looking at a pill-router is a member's or a thread's".into()),
    };
    if thread && args.get("api_key").is_some_and(|key| !key.is_null()) {
        return Err("a thread sends no key to a pill-router: the one the hub keeps goes to the connected pill-router alone".into());
    }
    // Read as one: the key goes to the address it was kept for alone.
    let (connected, kept) = match with.way {
        Some(way) if thread => crate::pill_router::connected(record, &way.keys).await.map_err(store_err)?.map_or((None, None), |now| (Some(now.router), now.key)),
        _ => (record.read(|store| Ok(store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.and_then(|ws| ws.pill_router))).await.map_err(store_err)?, None),
    };
    let given = args.get("url").and_then(Value::as_str).map(str::trim).filter(|url| !url.is_empty());
    let given = match (given, &connected) {
        (Some(url), _) => url.to_owned(),
        (None, Some(router)) if thread => router.url.clone(),
        (None, _) => crate::pill_router::DEFAULT_URL.to_owned(),
    };
    let url = pill_proto::api::check_pill_router_url(&given)?;
    let kept = kept.filter(|_| connected.as_ref().is_some_and(|router| router.url == url));
    let typed = if thread { None } else { args.get("api_key").and_then(Value::as_str).map(str::trim).filter(|key| !key.is_empty()) };
    let key = typed.or(kept.as_ref().map(|(value, _)| value.as_str()));
    let mut probed = crate::pill_router::probe(&url, key).await;
    probed.status.checked_at = now;
    Ok(json!({ "url": url, "status": probed.status, "models": probed.models }))
}

#[cfg(test)]
mod future_sizes {
    //! Every read's future stays on the heap, whoever awaits it. Read off
    //! the functions' types, as `way_in::future_sizes` is: nothing is called.

    use super::*;

    fn of_read<'a, F, Fut>(_: F) -> usize
    where
        F: FnOnce(&'a Record, &'a crate::registry::ReadWith<'a>, &'a Actor, &'a str, Value) -> Fut,
    {
        std::mem::size_of::<Fut>()
    }

    /// Made `async` again, either would put every arm's future in one poll
    /// frame, on every read's stack.
    #[test]
    fn every_reads_future_stays_on_the_heap() {
        let pointer = std::mem::size_of::<OnHeap<'static, ()>>();
        assert_eq!(of_read(read), pointer, "`read` keeps each read's work on the heap");
        assert_eq!(of_read(read_here), pointer, "`read_here` keeps each arm's work on the heap");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A thread's `places.list` leaves out where skills and the desktop's
    /// driver are kept, the settings a machine runs under where they are the
    /// ones it was set to, and what is unset: nothing else.
    #[test]
    fn a_threads_places_list_leaves_out_paths_repeats_and_nulls_alone() {
        let skills = json!([
            { "name": "every", "from": "/Users/someone/skills/every", "on": true },
            { "name": "off", "from": "", "on": false, "projects": ["prj_a"] },
        ]);
        let slim_skills = json!([{ "name": "every", "on": true }, { "name": "off", "on": false, "projects": ["prj_a"] }]);
        let mcp = json!([{ "name": "a-server", "from": "kept", "on": true }]);
        let place = |skills: &Value| json!({ "id": "plc_a", "skills": skills, "mcp_servers": mcp, "region": null, "at_once": 0 });
        let set = json!({ "enabled": true, "pip_fps": 5 });
        let differs = json!({ "enabled": false, "pip_fps": 5 });
        let status = |settings: &Value| json!({ "available": true, "running": false, "binary": "/Applications/Pill.app/cua-driver", "driver_version": "0.9.1", "bundle_identity": "dev.pill", "host_app_name": "Pill", "lease": {}, "settings": settings });
        let mut list = json!({
            "rev": 7,
            "hub": null,
            "connection": null,
            "hub_state": false,
            "hub_host": "",
            "count": 0,
            "agent_managed_sandboxes": [],
            "routing": {},
            "hub_node": place(&skills),
            "places": [place(&skills), { "id": "plc_none" }],
            "nodes": [{ "id": "nod_a", "skills": skills, "carries": null }],
            "machines": [
                { "id": "nod_same", "vm_reach": null, "computer_use": { "settings": set, "status": status(&set) } },
                { "id": "nod_differs", "computer_use": { "settings": set, "status": status(&differs) } },
                { "id": "nod_silent", "computer_use": { "settings": set, "status": null } },
            ],
            "sandbox_jobs": { "max": null, "providers": [{ "id": "sbx_a", "cooling_s": null, "daily_minutes": null, "monthly_minutes": 0, "over_budget": false, "overflow": "", "held": [], "by": {} }] },
        });
        slim_places_list_for_thread(&mut list);

        let told = |settings: Option<&Value>| {
            let mut said = json!({ "available": true, "running": false, "driver_version": "0.9.1", "bundle_identity": "dev.pill", "host_app_name": "Pill", "lease": {} });
            if let Some(settings) = settings {
                said["settings"] = settings.clone();
            }
            said
        };
        assert_eq!(
            list,
            json!({
                "rev": 7,
                "hub_state": false,
                "hub_host": "",
                "count": 0,
                "agent_managed_sandboxes": [],
                "routing": {},
                "hub_node": place(&slim_skills),
                "places": [place(&slim_skills), { "id": "plc_none" }],
                "nodes": [{ "id": "nod_a", "skills": slim_skills, "carries": null }],
                "machines": [
                    { "id": "nod_same", "vm_reach": null, "computer_use": { "settings": set, "status": told(None) } },
                    { "id": "nod_differs", "computer_use": { "settings": set, "status": told(Some(&differs)) } },
                    { "id": "nod_silent", "computer_use": { "settings": set, "status": null } },
                ],
                "sandbox_jobs": { "max": null, "providers": [{ "id": "sbx_a", "monthly_minutes": 0, "over_budget": false, "overflow": "", "held": [], "by": {} }] },
            })
        );
        // A list with none of these is left as it is.
        let mut bare = json!({ "rev": 1 });
        slim_places_list_for_thread(&mut bare);
        assert_eq!(bare, json!({ "rev": 1 }));
    }

    /// The parity ratchet's own reads (TP-4 Step 4 F5): every read [`read`]
    /// and [`read_here`] answer is declared in `pill_proto::reads` (one of the
    /// reads, a parity read or the app's own, which the audited kernel holds
    /// one by one), or is the hub's own tool by the parity tables. Read from
    /// this file, arm by arm, and a constant an arm names by what it holds:
    /// one not known here fails until it is said, so none slips by unseen.
    #[test]
    fn every_read_answered_here_is_declared() {
        use pill_proto::reads;
        // What a constant named in an arm, or before them, holds.
        let holds = |named: &str| -> Vec<&'static str> {
            match named {
                "pill_proto::reads::THREAD_MEMBER_MESSAGES_READ" => vec![reads::THREAD_MEMBER_MESSAGES_READ],
                "pill_proto::reads::DOWNLOAD_LINK_READ" => vec![reads::DOWNLOAD_LINK_READ],
                "pill_proto::reads::SIGNATURE_STATUS_READ" => vec![reads::SIGNATURE_STATUS_READ],
                "pill_proto::reads::SECRET_HISTORY_READ" => vec![reads::SECRET_HISTORY_READ],
                "pill_proto::reads::MODELS_SEARCH_READ" => vec![reads::MODELS_SEARCH_READ],
                "pill_proto::reads::VIEW_CONTRACT_READS" => reads::VIEW_CONTRACT_READS.to_vec(),
                "pill_proto::reads::VIEW_OFFER_READS" => reads::VIEW_OFFER_READS.to_vec(),
                "pill_proto::reads::PARITY_READS" => reads::PARITY_READS.to_vec(),
                "pill_proto::media_render::MEDIA_RENDER_READS" => pill_proto::media_render::MEDIA_RENDER_READS.to_vec(),
                "crate::file_stream::TICKET_READ" => vec![crate::file_stream::TICKET_READ],
                "crate::file_stream::UPLOAD_TICKET_READ" => vec![crate::file_stream::UPLOAD_TICKET_READ],
                "crate::sidebar_pages::READS" => crate::sidebar_pages::READS.to_vec(),
                "crate::deliverable_providers::READS" => crate::deliverable_providers::READS.to_vec(),
                "crate::cards::app::READS" => crate::cards::app::READS.to_vec(),
                "crate::integrations::CATALOG_READ" => vec![crate::integrations::CATALOG_READ],
                "crate::integrations::WALLET_LIST_READ" => vec![crate::integrations::WALLET_LIST_READ],
                "pill_proto::reads::SESSION_VNC_TICKET_READ" => vec![pill_proto::reads::SESSION_VNC_TICKET_READ],
                "crate::integrations::SECRETS_STATUS_READ" => vec![crate::integrations::SECRETS_STATUS_READ],
                other => panic!("say what `{other}` holds here: it names a read this file answers"),
            }
        };
        let quoted = |arm: &'static str| -> Vec<&'static str> { arm.split('"').skip(1).step_by(2).collect() };
        let source = include_str!("board.rs");
        let body = |head: &str| -> &'static str {
            let from = source.find(head).unwrap_or_else(|| panic!("`{head}`"));
            &source[from..from + source[from..].find("\n}\n").expect("its end")]
        };
        let mut answered: Vec<&str> = ANSWERED_BY_READS.iter().chain(PARITY_ANSWERED_HERE).copied().collect();
        // Those sent on whole before the arms.
        let mut sent_on = 0;
        for line in body("pub fn read<'a>(").lines().filter_map(|line| line.strip_prefix("    if ")) {
            sent_on += 1;
            let when = line.strip_suffix(" {").unwrap_or_else(|| panic!("a condition on one line: {line}"));
            match (when.strip_suffix(".contains(&name)"), when.strip_prefix("name == ")) {
                (Some(list), _) => answered.extend(holds(list)),
                (_, Some(one)) => answered.extend(holds(one)),
                // `PARITY_READS` and `ANSWERED_BY_READS`.
                _ => assert_eq!(when, "sent_to_reads(name)", "say what this sends on"),
            }
        }
        // And each arm.
        let mut arms = 0;
        for line in body("fn read_here<'a>(").lines() {
            let Some(arm) = line.strip_prefix("        ").filter(|arm| !arm.starts_with([' ', '/'])) else { continue };
            let arm = arm.split_once(" => ").unwrap_or_else(|| panic!("an arm on one line: {arm}")).0;
            arms += 1;
            if arm.starts_with('"') {
                answered.extend(quoted(arm));
            } else if arm == "n if n.starts_with(\"assistant.\")" {
                let its = include_str!("assistant.rs").lines().map(str::trim_start).filter(|line| line.starts_with("\"assistant.") && line.contains(" => ") || line.starts_with("if name == \"assistant."));
                let its: Vec<&str> = its.filter_map(|line| quoted(line).first().copied()).collect();
                assert!(its.len() > 10, "the assistant's reads were not found: {its:?}");
                answered.extend(its);
            } else if let Some((_, when)) = arm.split_once(" if ") {
                let list = when.split_once(".contains(&").unwrap_or_else(|| panic!("say what this answers: {arm}")).0;
                answered.extend(holds(list));
            } else if arm != "other" {
                answered.extend(holds(arm));
            }
        }
        assert!(sent_on >= 5 && arms > 40, "the reads were not found: {sent_on} sent on, {arms} arms");
        assert!(answered.contains(&"board.read") && answered.contains(&"integration.wallet_list"), "{answered:?}");
        let declared: HashSet<&str> = reads::read_names().into_iter().chain(reads::PARITY_READS.iter().copied()).chain(reads::APP_ONLY_READS.iter().copied()).collect();
        for name in answered {
            // An extension's pairing, polled from the owner's screen as a
            // read: the command of the same name, a tool of the hub's own.
            let bridged = name == "integration.extension_pair" && pill_proto::parity::UNRECORDED_REACH.contains(&(name, pill_proto::parity::Reach::Tool(crate::integrations::EXTENSION_PAIR_TOOL)));
            assert!(declared.contains(name) || bridged, "`{name}` is answered here and declared nowhere: add it to `pill_proto::reads` (an app's own to `APP_ONLY_READS` and the parity kernel)");
        }
    }

    /// Wave 21A: a thread's leases, schedules and watches come its own
    /// first, then the newest, held under the cap; only a cut answer says
    /// `total`, `remaining` and a note, which names `mine: true` unless it
    /// was asked already.
    #[test]
    fn a_threads_leases_schedules_and_watches_come_its_own_first_under_the_cap() {
        let cap = crate::projection::AGENT_READ_BYTE_CAP;
        let me: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        for (key, whose) in [("leases", "holder"), ("schedules", "by"), ("watches", "thread")] {
            // Two of the caller's among the oldest; each moment held twice.
            let row = |n: usize| {
                let by = if n == 1 || n == 4 { me.as_str() } else { "thr_other" };
                let mut row = json!({ whose: by, "at": n / 2, "words": "w".repeat(200) });
                if key == "leases" { row["seq"] = json!(100 - n) } else { row["id"] = json!(format!("row_{:02}", 100 - n)) }
                row
            };
            let answer = |count: usize| json!({ "rev": 1, "project": "prj_1", "now": 9, key: (0..count).map(row).collect::<Vec<_>>() });
            let order = |out: &Value| out[key].as_array().unwrap().iter().map(|row| 100 - row["seq"].as_u64().unwrap_or_else(|| row["id"].as_str().unwrap()[4..].parse().unwrap())).collect::<Vec<u64>>();
            // All of it fits: sorted, and nothing else said.
            let mut few = answer(8);
            own_first_for_a_thread(&mut few, key, &me, false);
            assert_eq!(order(&few), [4, 1, 7, 6, 5, 3, 2, 0], "{key}");
            assert_eq!(few.as_object().unwrap().len(), 4, "{few}");
            for mine in [false, true] {
                let mut cut = answer(60);
                own_first_for_a_thread(&mut cut, key, &me, mine);
                assert!(cut.to_string().len() <= cap, "{key}: {} B", cut.to_string().len());
                let kept = order(&cut);
                assert_eq!(kept[..4], [4, 1, 59, 58], "{key}");
                assert_eq!((cut["total"].as_u64(), cut["remaining"].as_u64()), (Some(60), Some(60 - kept.len() as u64)), "{key}");
                let note = cut["note"].as_str().unwrap();
                assert!(note.starts_with(&format!("{} more {key} left off", 60 - kept.len())), "{note}");
                assert_eq!(note.contains("`mine: true`"), !mine, "{note}");
            }
        }
        // One row past the cap by itself is still given, and nothing is
        // said of more.
        let mut one = json!({ "rev": 1, "schedules": [{ "id": "a", "by": me, "at": 1, "body": "b".repeat(2 * cap) }] });
        let sent = one.clone();
        own_first_for_a_thread(&mut one, "schedules", &me, false);
        assert_eq!(one, sent);
    }

    /// Wave 22B: a thread's outward actions are held under the cap, the
    /// newest kept, each whole, and only a list cut says so; `total` stays
    /// what it was. One past the cap by itself is still given.
    #[test]
    fn a_threads_outward_actions_are_whole_and_held_under_the_cap() {
        let cap = crate::projection::AGENT_READ_BYTE_CAP;
        let row = |n: usize| json!({ "id": format!("oac_{n}"), "summary": "s".repeat(400), "references": ["INV-1", "4242"] });
        let answer = |count: usize| json!({ "rev": 1, "total": 90, "actions": (0..count).map(row).collect::<Vec<_>>() });
        let mut few = answer(5);
        outward_for_a_thread(&mut few, None);
        assert_eq!(few.to_string(), answer(5).to_string());
        let mut cut = answer(50);
        outward_for_a_thread(&mut cut, None);
        assert!(cut.to_string().len() <= cap, "{} B", cut.to_string().len());
        let kept = cut["actions"].as_array().unwrap().clone();
        assert!(kept.len() > 1);
        assert_eq!(kept, (0..kept.len()).map(row).collect::<Vec<_>>());
        assert_eq!((&cut["total"], &cut["truncated"], cut.get("next_cursor")), (&json!(90), &json!(true), None));
        let note = cut["note"].as_str().unwrap();
        assert!(note.starts_with(&format!("{} more left off", 50 - kept.len())) && ["`project`", "`query`", "`status`", "`limit`"].iter().all(|word| note.contains(word)) && !note.contains("smaller"), "{note}");
        assert!(crate::projection::json_bytes(&cut["note"]) <= crate::projection::NOTE_RESERVE, "{note}");
        // A `limit` asked for: every row it gave, past the cap, nothing said.
        let mut asked = answer(50);
        outward_for_a_thread(&mut asked, Some(50));
        assert!(asked.to_string().len() > cap);
        assert_eq!(asked.to_string(), answer(50).to_string());
        let large = json!({ "id": "oac_0", "summary": "s".repeat(2 * cap) });
        let mut one = json!({ "rev": 1, "total": 1, "actions": [large] });
        let sent = one.clone();
        outward_for_a_thread(&mut one, None);
        assert_eq!(one, sent);
        let mut first = json!({ "rev": 1, "total": 2, "actions": [large, row(1)] });
        outward_for_a_thread(&mut first, None);
        assert_eq!((&first["actions"], &first["truncated"]), (&json!([large]), &json!(true)));
    }

    /// A search's page keeps its newest hit however large, says where the
    /// next page starts, and never its own words at length.
    #[test]
    fn a_threads_search_page_keeps_one_hit_however_large() {
        let labels: serde_json::Map<String, Value> = (0..64).map(|n| (format!("label-{n}"), json!("v".repeat(100)))).collect();
        let post = |seq: u64| json!({ "seq": seq, "id": format!("bpo_{seq}"), "channel": "bch_1", "path": "dev/hub", "handle": "Worker", "kind": "post", "body": "é".repeat(8_000), "labels": labels, "at": 1 });
        let mut out = json!({ "rev": 1, "project": "prj_1", "query": "é ".repeat(5_000), "posts": [post(9), post(7), post(3)], "next": [] });
        search_for_a_thread(&mut out);
        assert_eq!(out["posts"].as_array().unwrap().len(), 1);
        assert_eq!((out["posts"][0]["seq"].clone(), out["next_before"].clone(), out["remaining"].clone(), out["more"].clone()), (json!(9), json!(9), json!(2), json!(true)));
        assert!(out["query"].as_str().unwrap().chars().count() <= SEARCH_QUERY_CHARS + 3);
        assert!(out["note"].as_str().unwrap().contains("board_read project=prj_1 thread="), "{}", out["note"]);
        // None found: nothing said of more.
        let mut none = json!({ "rev": 1, "project": "prj_1", "query": "heron", "posts": [], "next": [] });
        let as_it_was = none.clone();
        search_for_a_thread(&mut none);
        assert_eq!(none, as_it_was);
    }

    /// What [`read`] sends on before [`read_here`] is what `read_here` would
    /// have sent on itself: a View's reads are all `sidebar_page.*` and no
    /// parity read, and each parity read `read_here` answers itself is one.
    #[test]
    fn the_reads_sent_on_early_are_the_ones_read_here_would_send_on() {
        for name in crate::sidebar_pages::READS {
            assert!(name.starts_with("sidebar_page.") && !pill_proto::reads::PARITY_READS.contains(name), "{name}");
        }
        for name in PARITY_ANSWERED_HERE {
            assert!(pill_proto::reads::PARITY_READS.contains(name), "{name} is no parity read");
        }
        for name in ANSWERED_BY_READS {
            assert!(!pill_proto::reads::PARITY_READS.contains(name) && sent_to_reads(name), "{name}");
        }
        for name in pill_proto::reads::PARITY_READS {
            assert!(!name.starts_with("board.") && !name.starts_with("assistant.") && !crate::deliverable_providers::READS.contains(name), "{name}");
        }
    }

    /// TEAR-W12-FU1 (m1): a kept sandbox is offered to preview until the
    /// time to live its job kept it for runs out by the record's clock
    /// (`Record::now`, which `sandbox.preview` passes), then refused as
    /// ended; a destroyed one is refused as destroyed first.
    #[test]
    fn a_kept_sandbox_past_its_time_to_live_is_never_offered_to_preview() {
        use pill_proto::command::{Command, JobStart, JobStateSet, SandboxProviderAdd};
        use pill_proto::places::SandboxKind;
        use pill_proto::sandbox_jobs::{JobPlacement, PlacementReason};
        use pill_proto::{Envelope, JobSandbox, JobState};
        use pill_record::SqliteStore;

        let mut store = SqliteStore::in_memory().unwrap();
        let mut now = 1_800_000_000_000;
        let member = store.init("A workspace", "The owner", now).unwrap();
        let me = Actor::Member { member };
        let mut n = 0;
        let mut apply = |store: &mut SqliteStore, actor: &Actor, command: Command, now: pill_proto::Millis| -> Option<String> {
            n += 1;
            match store.apply(&Envelope::new(format!("c{n}"), actor.clone(), command), now).unwrap().output {
                Output::Created { row } => Some(row.id),
                _ => None,
            }
        };
        let add = SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true };
        apply(&mut store, &me, Command::SandboxProviderAdd(add), now);
        let boat = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
        let thread: ThreadId = apply(&mut store, &me, Command::ThreadCreate(serde_json::from_value(json!({ "title": "Build" })).unwrap()), now).unwrap().parse().unwrap();
        let start = JobStart { secret_ask: None, secrets: Default::default(), id: None, thread, command: "make".into(), place: None, sandbox: Some(JobSandbox { keep: true, ttl_s: Some(7_200), ..JobSandbox::default() }), notify_on_end: None, node: None, folder: None, if_allowed: false };
        let job: pill_proto::JobId = apply(&mut store, &me, Command::JobStart(start), now).unwrap().parse().unwrap();
        now += 1_000;
        let said = |destroyed: bool| Command::HubJobState(JobStateSet {
            job: job.clone(),
            state: JobState::Running,
            exit_code: None,
            reason: None,
            placement: Some(JobPlacement { provider: boat.clone(), reason: PlacementReason::Primary }),
            output_bytes: 0,
            output_tail: None,
            sandbox_id: Some("sb-1".into()),
            sandbox_destroyed: destroyed,
        });
        apply(&mut store, &Actor::Hub, said(false), now);
        let row = store.find::<pill_proto::Job>(job.as_str()).unwrap().unwrap();
        let expires = row.started.unwrap() + 7_200_000;
        assert_eq!(kept_preview_refusal(&row, "sb-1", expires - 1), None, "a millisecond left: offered");
        let why = kept_preview_refusal(&row, "sb-1", expires).expect("refused once its time ran out");
        assert!(why.contains("time to live") && why.contains("may have ended it") && why.contains("`sandbox_destroy`"), "{why}");
        apply(&mut store, &Actor::Hub, said(true), now);
        let row = store.find::<pill_proto::Job>(job.as_str()).unwrap().unwrap();
        assert_eq!(kept_preview_refusal(&row, "sb-1", now).as_deref(), Some("the sandbox `sb-1` was destroyed"));
    }

    /// A kept sandbox's preview carries the headers its address takes, as a
    /// thread's does; none said when it takes none. It says whether its
    /// links can be revoked, and stops working at its plugin's time or its
    /// sandbox's, whichever comes first.
    #[test]
    fn a_kept_sandboxs_preview_carries_its_endpoints_headers_and_lifetime() {
        let job = |ttl_s: Option<u32>| -> pill_proto::Job {
            use pill_proto::command::{Command, JobStart, SandboxProviderAdd};
            let mut store = pill_record::SqliteStore::in_memory().unwrap();
            let now = 1_800_000_000_000;
            let me = Actor::Member { member: store.init("A workspace", "The owner", now).unwrap() };
            let mut n = 0;
            let mut apply = |command: Command| {
                n += 1;
                match store.apply(&pill_proto::Envelope::new(format!("c{n}"), me.clone(), command), now).unwrap().output {
                    Output::Created { row } => row.id,
                    other => format!("{other:?}"),
                }
            };
            apply(Command::SandboxProviderAdd(SandboxProviderAdd { kind: pill_proto::places::SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true }));
            let thread: ThreadId = apply(Command::ThreadCreate(serde_json::from_value(json!({ "title": "Build" })).unwrap())).parse().unwrap();
            let sandbox = pill_proto::JobSandbox { keep: true, ttl_s, ..Default::default() };
            let id = apply(Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread, command: "make".into(), place: None, sandbox: Some(sandbox), notify_on_end: None, node: None, folder: None, if_allowed: false }));
            store.find::<pill_proto::Job>(&id).unwrap().unwrap()
        };
        let endpoint = |expires_at: Option<i64>, lifetime: Option<&str>| crate::sandboxes::SandboxEndpoint { url: "https://a.example/?_token=t".into(), headers: Default::default(), expires_at, lifetime: lifetime.map(str::to_owned) };
        let (open, timed) = (job(None), job(Some(7_200)));
        let ends = timed.sandbox_expires_at().unwrap();
        assert_eq!(open.sandbox_expires_at(), None, "the premise");

        let said = kept_preview(&endpoint(None, None), 8080, "sb-1", &open, false);
        assert_eq!(said, json!({ "url": "https://a.example/?_token=t", "port": 8080, "public": false, "sandbox": "sb-1", "job": open.id, "revocable": false }), "nothing said that is not known");
        let guarded = crate::sandboxes::SandboxEndpoint { headers: [("X-Blaxel-Preview-Token".to_owned(), "tok".to_owned())].into(), ..endpoint(None, None) };
        let said = kept_preview(&guarded, 8080, "sb-1", &open, true);
        assert_eq!((&said["headers"], &said["revocable"]), (&json!({ "X-Blaxel-Preview-Token": "tok" }), &json!(true)));
        for (plugin, of, at, lifetime) in [
            (endpoint(None, None), &timed, Some(ends), Some("ttl")),
            (endpoint(None, Some("until_stopped")), &timed, Some(ends), Some("ttl")),
            (endpoint(None, Some("until_revoked")), &timed, Some(ends), Some("ttl")),
            (endpoint(Some(ends + 1), Some("until_revoked")), &timed, Some(ends), Some("ttl")),
            (endpoint(None, Some("one_use")), &timed, Some(ends), Some("one_use")),
            (endpoint(Some(ends - 1), Some("until_stopped")), &timed, Some(ends - 1), Some("until_stopped")),
            (endpoint(None, Some("until_stopped")), &open, None, Some("until_stopped")),
            (endpoint(Some(ends + 1), Some("ttl")), &timed, Some(ends), Some("ttl")),
            (endpoint(Some(ends - 1), Some("ttl")), &timed, Some(ends - 1), Some("ttl")),
            (endpoint(Some(ends), Some("ttl")), &open, Some(ends), Some("ttl")),
            (endpoint(None, Some("until_revoked")), &open, None, Some("until_revoked")),
        ] {
            let said = kept_preview(&plugin, 8080, "sb-1", of, true);
            assert_eq!((said["expires_at"].as_i64(), said["lifetime"].as_str()), (at, lifetime), "{plugin:?}");
        }
    }

    /// N2: a kept sandbox the member destroys has what was last sent into
    /// it let go at once, from the ledger `sandbox.destroy` reads (the
    /// hub's data folder); another sandbox's note stays.
    #[test]
    fn a_destroyed_kept_sandbox_has_its_upload_manifest_let_go() {
        let data = std::env::temp_dir().join(format!("pill-hub-destroy-manifest-{}-{}", std::process::id(), crate::now_ms()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();
        let provider = pill_proto::SandboxProviderId::parse("sbx_01JD0000000000000000000001").unwrap();
        let ledger = crate::sandboxes::Ledger::new(data.join("sandbox-jobs.json"));
        let files: std::collections::BTreeSet<String> = ["a".to_owned(), "b".to_owned()].into();
        ledger.set_upload_manifest(provider.as_str(), "sb-1", &files);
        ledger.set_upload_manifest(provider.as_str(), "sb-2", &files);
        let noted = |sandbox: &str| std::fs::read_dir(data.join("sandbox-upload-manifests")).unwrap().flatten().count() > 0 && ledger.upload_manifest(provider.as_str(), sandbox).is_some();
        assert!(noted("sb-1") && noted("sb-2"));
        forget_destroyed_uploads(&data, &provider, "sb-1");
        assert_eq!(ledger.upload_manifest(provider.as_str(), "sb-1"), None, "let go at once");
        assert_eq!(ledger.upload_manifest(provider.as_str(), "sb-2"), Some(files), "another sandbox's note stays");
        assert_eq!(std::fs::read_dir(data.join("sandbox-upload-manifests")).unwrap().flatten().count(), 1, "its file is gone");
        let _ = std::fs::remove_dir_all(&data);
    }
    use rusqlite::OptionalExtension;

    /// P0-A1 Minor 4: a batch read of `threads` whose one scan budget was
    /// spent names the threads it left for another read as the ones left
    /// off, reads on from where it began, and a page then cut to its byte
    /// cap names those it dropped first, then those, in the order asked.
    #[test]
    fn threads_a_batch_read_left_for_another_are_named_with_those_its_page_cut() {
        let summary = |seq: u64, bytes: usize| json!({ "root": { "seq": seq, "body": "x".repeat(bytes) }, "last": null, "replies": 0, "moved": seq + 40 });
        let asked = BoardReadArgs { threads: vec![1, 2, 3, 4], after: Some(10), view: Some(pill_proto::reads::ReadView::Full), ..BoardReadArgs::default() };
        let read = |bytes: usize| {
            let mut out = json!({ "shape": "threads", "head": 50, "more": true, "cursor": 42, "threads": [summary(1, bytes), summary(2, bytes)] });
            defer_threads(&mut out, &asked, &[1, 2, 3, 4], &[3, 4]);
            out
        };
        // Left for another read: named, and read on from `after`, not from
        // what the threads read reached.
        let out = read(10);
        assert_eq!((out["remaining_threads"].clone(), out["remaining"].clone(), out["cursor"].clone(), out["more"].clone()), (json!([3, 4]), json!(2), json!(10), json!(true)), "{out}");
        assert_eq!(out["next"], json!(["board_read {\"threads\":[3,4], \"after\":10}", "board_read {\"threads\":[1,2,3,4],\"after\":50}"]), "{out}");
        assert!(out["note"].as_str().unwrap().contains("threads=[3,4]"), "{out}");
        // A page within its cap keeps them so.
        let mut paged = out.clone();
        page_for_a_thread(&mut paged, &asked, &[Some(41), Some(42)], "--threads").unwrap();
        assert_eq!((paged["remaining_threads"].clone(), paged["remaining"].clone()), (json!([3, 4]), json!(2)), "{paged}");
        assert_eq!(paged["threads"].as_array().unwrap().len(), 2);
        // A page cut to its cap: the one it dropped, then those.
        let mut paged = read(3_000);
        page_for_a_thread(&mut paged, &asked, &[Some(41), Some(42)], "--threads").unwrap();
        assert_eq!(paged["threads"].as_array().unwrap().len(), 1, "{paged}");
        assert_eq!((paged["remaining_threads"].clone(), paged["remaining"].clone(), paged["cursor"].clone()), (json!([2, 3, 4]), json!(3), json!(10)), "{paged}");
        assert_eq!(paged["next"][0], json!("board_read {\"threads\":[2,3,4], \"after\":10}"), "{paged}");
        assert!(paged["note"].as_str().unwrap().starts_with("3 threads left off"), "{paged}");
    }

    /// A thread's board page is held to the cap whatever its view, so a
    /// page cut short never offers `view="full"` as a way on (read back or
    /// on, one thread or several), and offers one thread by its seq only
    /// to a page of several; a page that fits with bodies cut short still
    /// says `view="full"` reads them whole.
    #[test]
    fn a_board_pages_paging_note_never_offers_a_full_view() {
        use pill_proto::reads::ReadView;
        let post = |seq: u64| json!({ "id": format!("bpo_{seq}"), "seq": seq, "by": { "kind": "hub" }, "body": "x".repeat(600) });
        let posts = |count: u64| Value::Array((2..2 + count).map(post).collect());
        let cap = crate::projection::AGENT_READ_BYTE_CAP;
        for view in [None, Some(ReadView::Brief), Some(ReadView::Full)] {
            // A channel's newest, read back: before the first kept, or one
            // thread by its seq.
            let asked = BoardReadArgs { view, ..BoardReadArgs::default() };
            let mut back = json!({ "shape": "stream", "posts": posts(30) });
            page_for_a_thread(&mut back, &asked, &[], "dev/hub").unwrap();
            let note = back["note"].as_str().unwrap_or_else(|| panic!("{view:?}: {back}"));
            let first = back["next_before"].as_u64().unwrap();
            assert!(note.ends_with(&format!("B; pass before={first} for them (or one thread by its seq)")), "{view:?}: {note}");
            assert!(!note.contains("view="), "{view:?}: {note}");
            assert!(back.to_string().len() <= cap, "{view:?}: {} B", back.to_string().len());
            // One thread read back from `before`: before the first kept.
            let asked = BoardReadArgs { view, thread: Some(1), before: Some(100), ..BoardReadArgs::default() };
            let mut one = json!({ "shape": "thread", "root": post(1), "posts": posts(30) });
            page_for_a_thread(&mut one, &asked, &[], "dev/hub").unwrap();
            let note = one["note"].as_str().unwrap_or_else(|| panic!("{view:?}: {one}"));
            let first = one["next_before"].as_u64().unwrap();
            assert!(note.ends_with(&format!("B; pass before={first} for them")), "{view:?}: {note}");
            assert!(!note.contains("view=") && !note.contains("one thread by its seq"), "{view:?}: {note}");
            assert!(one.to_string().len() <= cap, "{view:?}: {} B", one.to_string().len());
            // Read on `after`: after the last kept.
            let asked = BoardReadArgs { view, after: Some(1), ..BoardReadArgs::default() };
            let mut on = json!({ "shape": "stream", "posts": posts(30) });
            page_for_a_thread(&mut on, &asked, &[], "dev/hub").unwrap();
            let note = on["note"].as_str().unwrap_or_else(|| panic!("{view:?}: {on}"));
            let last = on["cursor"].as_u64().unwrap();
            assert!(note.ends_with(&format!("B; pass after={last} for them")), "{view:?}: {note}");
            assert!(!note.contains("view="), "{view:?}: {note}");
            assert!(on.to_string().len() <= cap, "{view:?}: {} B", on.to_string().len());
        }
        // Nothing left off, bodies cut short: `view="full"` reads them whole.
        let asked = BoardReadArgs { after: Some(1), ..BoardReadArgs::default() };
        let mut cut = json!({ "shape": "stream", "posts": posts(2) });
        page_for_a_thread(&mut cut, &asked, &[], "dev/hub").unwrap();
        assert_eq!(cut["note"], json!("bodies cut short (`body_truncated`): pass view=\"full\" for them whole"), "{cut}");
        assert!(cut.to_string().len() <= cap, "{} B", cut.to_string().len());
        let asked = BoardReadArgs { after: Some(1), view: Some(ReadView::Full), ..BoardReadArgs::default() };
        let mut whole = json!({ "shape": "stream", "posts": posts(2) });
        page_for_a_thread(&mut whole, &asked, &[], "dev/hub").unwrap();
        assert!(whole.get("note").is_none(), "{whole}");
    }

    /// One thread read on whose page the record's `limit` filled, not its
    /// byte cap: the page says how many of the thread are past it and to
    /// read on `after` its cursor; a page cut by its cap counts those past
    /// the record's page as well. (Pill Issue itm_01MABA9CWZG3JA2M8Z5H7RHQZA.)
    #[test]
    fn a_thread_page_with_more_past_the_records_limit_says_how_many_and_reads_on() {
        use pill_proto::reads::ReadView;
        let post = |seq: u64, bytes: usize| json!({ "id": format!("bpo_{seq}"), "seq": seq, "by": { "kind": "hub" }, "body": "x".repeat(bytes) });
        let asked = BoardReadArgs { thread: Some(2305), after: Some(2367), limit: Some(1), view: Some(ReadView::Full), ..BoardReadArgs::default() };
        let mut out = json!({ "shape": "thread", "root": post(2305, 10), "posts": [post(2368, 10)], "more": true, "remaining": 6, "cursor": 2368, "next": ["pill board read 2305 --after 2368"] });
        page_for_a_thread(&mut out, &asked, &[], "gate/mm").unwrap();
        assert_eq!((out["remaining"].clone(), out["more"].clone(), out["next"].clone()), (json!(6), json!(true), json!(["pill board read 2305 --after 2368"])), "{out}");
        assert_eq!(out["note"], json!("6 more in this thread past this page: pass after=2368 for them"), "{out}");
        // As a thread reads it by default, whole: the same.
        let plain = BoardReadArgs { view: None, ..asked.clone() };
        let mut whole = json!({ "shape": "thread", "root": post(2305, 10), "posts": [post(2368, 10)], "more": true, "remaining": 6, "cursor": 2368 });
        page_for_a_thread(&mut whole, &plain, &[], "gate/mm").unwrap();
        assert_eq!(whole["note"], json!("6 more in this thread past this page: pass after=2368 for them"), "{whole}");
        assert_eq!(whole["posts"][0]["body"], json!("x".repeat(10)), "{whole}");
        // Filtered, uncounted: still said.
        let mut out = json!({ "shape": "thread", "root": post(2305, 10), "posts": [post(2368, 10)], "more": true, "cursor": 2368 });
        page_for_a_thread(&mut out, &asked, &[], "gate/mm").unwrap();
        assert!(out["note"].as_str().unwrap().starts_with("more in this thread may match past this page: pass after=2368"), "{out}");
        // Cut by its cap too: those it left off and those past the record's page.
        let asked = BoardReadArgs { thread: Some(2305), limit: Some(5), view: Some(ReadView::Full), ..BoardReadArgs::default() };
        let posts: Vec<Value> = [2307, 2367, 2368, 2383, 2404].into_iter().map(|seq| post(seq, 1_500)).collect();
        let mut out = json!({ "shape": "thread", "root": post(2305, 10), "posts": posts, "more": true, "remaining": 5, "cursor": 2404 });
        page_for_a_thread(&mut out, &asked, &[], "gate/mm").unwrap();
        let kept = out["posts"].as_array().unwrap().len();
        let last = out["cursor"].as_u64().unwrap();
        assert!(kept < 5, "{out}");
        assert_eq!(out["remaining"], json!((5 - kept + 5) as u64), "{out}");
        assert_eq!(out["next"], json!([format!("pill board read 2305 --after {last}")]), "{out}");
        assert!(out["note"].as_str().unwrap().contains(", and 5 more of this thread past them; pass after="), "{out}");
        assert!(out.to_string().len() <= crate::projection::AGENT_READ_BYTE_CAP, "{} B", out.to_string().len());
        // A read to the thread's end says nothing of more.
        let asked = BoardReadArgs { thread: Some(2305), after: Some(2426), ..BoardReadArgs::default() };
        let mut end = json!({ "shape": "thread", "root": post(2305, 10), "posts": [post(2431, 10)], "more": false, "cursor": 2431 });
        page_for_a_thread(&mut end, &asked, &[], "gate/mm").unwrap();
        assert!(end.get("note").is_none() && end.get("remaining").is_none(), "{end}");
    }

    /// Settling a held claim is never shaped: a holder's moves, and a
    /// `ready` that carries its claim (given back); a `board.task_move` that
    /// cancels, or moves to `ready` carrying no claim (an unblock or a
    /// reopen), is shaped as `board.task_cancel`, `_unblock` and `_reopen`.
    #[test]
    fn a_move_is_shaped_only_where_it_settles_no_claim_of_the_callers() {
        let to = |to: &str| json!({ "seq": 4, "to": to });
        for held in [true, false] {
            for kept in ["completed", "failed", "awaiting_approval", "needs_input"] {
                assert!(settles_held("board.task_move", &to(kept), held), "{kept} {held}");
            }
            assert!(!settles_held("board.task_move", &to("canceled"), held), "canceled {held}");
            assert!(!settles_held("board.task_move", &json!({ "seq": 4 }), held), "no `to` {held}");
            for other in ["board.task_renew", "board.task_complete", "board.task_fail", "board.task_block", "board.task_release"] {
                assert!(settles_held(other, &json!({ "seq": 4 }), held), "{other} {held}");
            }
        }
        assert!(settles_held("board.task_move", &to("ready"), true), "its own claim, given back");
        assert!(!settles_held("board.task_move", &to("ready"), false), "an unblock or a reopen");
    }

    /// With two providers and neither taking heavy jobs, the target decides
    /// a `sandboxes.list` with no `provider`: the thread's, else its
    /// project's, else the workspace's, read from the record as a turn's is.
    #[test]
    fn a_sandboxes_list_with_no_provider_follows_the_threads_then_projects_then_workspaces_target() {
        use pill_proto::command::{Command, NodePair, ProjectCreate, ProjectSetTarget, SandboxProviderAdd, SetTarget, ThreadCreate, ThreadSetTarget, TurnStart, TurnWanted};
        use pill_proto::places::{SandboxFields, SandboxKind};
        use pill_proto::targets::ExecTarget;
        use pill_proto::Envelope;
        use pill_record::SqliteStore;

        let mut store = SqliteStore::in_memory().unwrap();
        let now = 1_800_000_000_000;
        let member = store.init("A workspace", "The owner", now).unwrap();
        let me = Actor::Member { member };
        let mut n = 0;
        let mut apply = |store: &mut SqliteStore, command: Command| -> Option<String> {
            n += 1;
            match store.apply(&Envelope::new(format!("c{n}"), me.clone(), command), now).unwrap().output {
                Output::Created { row } => Some(row.id),
                _ => None,
            }
        };
        for (plugin, name) in [("/opt/pill-sandbox-lab", "Lab"), ("/opt/pill-sandbox-rack", "Rack")] {
            let add = SandboxProviderAdd { kind: SandboxKind::Custom, plugin: plugin.into(), name: Some(name.into()), credential: None, fields: Some(SandboxFields { owning_thread: true, ..Default::default() }), capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false };
            apply(&mut store, Command::SandboxProviderAdd(add));
        }
        let ws = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY).unwrap().unwrap();
        let id_of = |name: &str| ws.sandbox_providers.iter().find(|p| p.name == name).unwrap().id.clone();
        let (lab, rack) = (id_of("Lab"), id_of("Rack"));
        let on = |p: &pill_proto::SandboxProviderId| Some(ExecTarget::Sandbox { provider: p.clone() });
        let project: ProjectId = apply(&mut store, Command::ProjectCreate(ProjectCreate { id: None, name: "Engineering".into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None })).unwrap().parse().unwrap();
        let thread = |project: Option<&ProjectId>| -> ThreadCreate { serde_json::from_value(json!({ "project": project, "title": "A thread" })).unwrap() };
        let worker: ThreadId = apply(&mut store, Command::ThreadCreate(thread(Some(&project)))).unwrap().parse().unwrap();
        let pinned: ThreadId = apply(&mut store, Command::ThreadCreate(thread(Some(&project)))).unwrap().parse().unwrap();
        let home: ThreadId = apply(&mut store, Command::ThreadCreate(thread(None))).unwrap().parse().unwrap();

        // What each reader is listed with no `provider`.
        let listed = |store: &SqliteStore, actor: Actor| -> Result<String, String> {
            let scope = list_scope(store, &actor).unwrap()?;
            pill_proto::sandbox_jobs::list_provider_for(&scope.ws.sandbox_providers, None, scope.target.as_ref(), scope.reaching.as_ref()).map(|p| p.name.clone())
        };
        let as_thread = |t: &ThreadId| Actor::Thread { thread: t.clone() };
        // No target anywhere: two providers and no default.
        let why = listed(&store, me.clone()).unwrap_err();
        assert!(why.contains("2 sandbox providers are set up and none is the default") && why.contains("Lab (`") && why.contains("Rack (`"), "{why}");
        assert!(listed(&store, as_thread(&worker)).is_err());
        // The workspace's: for the member and every thread.
        apply(&mut store, Command::WorkspaceSetTarget(SetTarget { target: on(&lab) }));
        for actor in [me.clone(), as_thread(&worker), as_thread(&pinned), as_thread(&home)] {
            assert_eq!(listed(&store, actor).unwrap(), "Lab");
        }
        // The project's, over the workspace's, for its threads alone.
        apply(&mut store, Command::ProjectSetTarget(ProjectSetTarget { project: project.clone(), target: on(&rack) }));
        assert_eq!(listed(&store, as_thread(&worker)).unwrap(), "Rack");
        assert_eq!(listed(&store, as_thread(&home)).unwrap(), "Lab");
        assert_eq!(listed(&store, me.clone()).unwrap(), "Lab");
        // The thread's own, over its project's.
        apply(&mut store, Command::ThreadSetTarget(ThreadSetTarget { thread: pinned.clone(), target: on(&lab), continue_with: None }));
        assert_eq!(listed(&store, as_thread(&pinned)).unwrap(), "Lab");
        assert_eq!(listed(&store, as_thread(&worker)).unwrap(), "Rack");
        // A thread that lives on a machine is listed by what its targets
        // name, never by the machine it stays on.
        let mac: pill_proto::NodeId = apply(&mut store, Command::NodePair(NodePair { id: None, name: "MacBook Pro".into(), public_key: format!("sha256:{}", "7c".repeat(32)) })).unwrap().parse().unwrap();
        let hub = |store: &mut SqliteStore, n: &str, command: Command| store.apply(&Envelope::new(format!("h{n}"), Actor::Hub, command), now).unwrap();
        hub(&mut store, "1", Command::HubTurnWanted(TurnWanted { thread: worker.clone(), person_waiting: false, move_up_only_if_queued: false }));
        let turn = store.find::<Thread>(worker.as_str()).unwrap().unwrap().turn.unwrap();
        hub(&mut store, "2", Command::HubTurnStarted(TurnStart { thread: worker.clone(), turn, node: Some(mac.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false }));
        assert_eq!(store.find::<Thread>(worker.as_str()).unwrap().unwrap().node, Some(mac));
        assert_eq!(listed(&store, as_thread(&worker)).unwrap(), "Rack");

        // Slice 1 P2-2: Rack narrowed to another project alone (the record
        // refuses it while Engineering's threads run there, so that target
        // is cleared first). Its threads there are listed it; a thread whose
        // work it leaves out is never, by name (refused as one not set up,
        // never named), but the one left in reach; the member sees every one.
        apply(&mut store, Command::ProjectSetTarget(ProjectSetTarget { project: project.clone(), target: None }));
        let other: ProjectId = apply(&mut store, Command::ProjectCreate(ProjectCreate { id: None, name: "Other".into(), icon: None, description: None, rank: None, hive: None, workhorse: None, metadata: None, setup_thread: None })).unwrap().parse().unwrap();
        let elsewhere: ThreadId = apply(&mut store, Command::ThreadCreate(thread(Some(&other)))).unwrap().parse().unwrap();
        let narrowed = pill_proto::command::ReachSet {
            target: pill_proto::ReachTarget::SandboxProvider { provider: rack.clone() },
            reach: Some(pill_proto::Reach { projects: pill_proto::ProjectReach::Only { projects: vec![other.clone()] }, ..pill_proto::Reach::nowhere() }),
            force: true,
            inherit: false,
        };
        apply(&mut store, Command::ReachSet(narrowed));
        let rack_reach = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.into_iter().find(|p| p.id == rack).unwrap().reach;
        assert!(rack_reach.is_some(), "the reach was kept on the provider");
        assert_eq!(listed(&store, as_thread(&worker)).unwrap(), "Lab", "the one left in reach");
        let named = |store: &SqliteStore, actor: Actor, id: &pill_proto::SandboxProviderId| -> Result<String, String> {
            let scope = list_scope(store, &actor).unwrap()?;
            pill_proto::sandbox_jobs::list_provider_for(&scope.ws.sandbox_providers, Some(id), scope.target.as_ref(), scope.reaching.as_ref()).map(|p| p.name.clone())
        };
        let why = named(&store, as_thread(&worker), &rack).unwrap_err();
        assert!(why.contains(&format!("no such sandbox provider `{rack}`")) && !why.contains("Rack"), "{why}");
        assert_eq!(named(&store, as_thread(&elsewhere), &rack).unwrap(), "Rack", "in reach: listed");
        assert_eq!(named(&store, me.clone(), &rack).unwrap(), "Rack", "the member: every provider");
        assert_eq!(named(&store, as_thread(&worker), &lab).unwrap(), "Lab");
        let why = named(&store, as_thread(&home), &rack).unwrap_err();
        assert!(why.contains("no such sandbox provider") && !why.contains("Rack"), "outside projects, left out too: {why}");

        // A thread's project comes with it, named; the member has none.
        let own = |actor: Actor| list_scope(&store, &actor).unwrap().unwrap().own;
        assert_eq!(own(as_thread(&worker)), Some(Some((project.clone(), "Engineering".to_owned()))));
        assert_eq!(own(as_thread(&home)), Some(None));
        assert_eq!(own(me.clone()), None);
        let stranger = ThreadId::parse("thr_01JD0000000000000000000099").unwrap();
        assert!(list_scope(&store, &as_thread(&stranger)).unwrap().err().unwrap().contains("does not exist"));
        // The hub sees every one, as the member does; any other caller none.
        assert!(list_scope(&store, &Actor::Hub).unwrap().unwrap().reaching.is_none());
        let routine = Actor::Routine { routine: "rtn_01JD0000000000000000000099".parse().unwrap() };
        assert!(list_scope(&store, &routine).unwrap().is_err() && list_scope(&store, &Actor::Outside { name: "A caller".into() }).unwrap().is_err());
    }

    /// A provider that hangs is given up on before the hub gives up on the
    /// whole read, however short a wait the hub is set to.
    #[test]
    fn a_provider_asked_beside_others_has_less_than_the_hubs_read_deadline() {
        let mut config = crate::Config::at(std::path::Path::new("/nowhere"));
        assert_eq!(list_each_within(&config), std::time::Duration::from_secs(20));
        for wait in [None, Some(1), Some(10_000), Some(30_000), Some(150_000)] {
            config.tool_wait_ms = wait;
            let (each, whole) = (list_each_within(&config), crate::tools::read_deadline_for(wait));
            assert!(!each.is_zero() && each < whole && each <= LIST_EACH_WITHIN, "{wait:?}: {each:?} of {whole:?}");
        }
        config.sandbox_list_each_ms = 300;
        assert_eq!(list_each_within(&config), std::time::Duration::from_millis(300), "set smaller, taken as it is");
    }

    /// The `sandboxes.list` read itself, across a sealed wall: a thread is
    /// answered with the providers its work reaches alone, whatever it asks.
    /// An id beyond its reach is refused in the very words of one no provider
    /// has, one behind the wall is never the default (the heavy jobs one, or
    /// the workspace's target) nor counted, and none is ever named. The
    /// member's own reads name and take every one.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn sandboxes_list_never_names_a_provider_across_a_sealed_wall() {
        use pill_proto::{Command, Envelope, SandboxProviderId};

        /// Removes the hub's folder however the test ends.
        struct Gone(std::path::PathBuf);
        impl Drop for Gone {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let dir = Gone(std::env::temp_dir().join(format!("pill-hub-board-list-reach-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&dir.0);
        std::fs::create_dir_all(&dir.0).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir.0);
        let me = Actor::Member { member: crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap() };
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let n = std::sync::atomic::AtomicUsize::new(0);
        let sent = async |name: &str, args: Value| -> String {
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|why| panic!("{name}: {why}"));
            let key = format!("list-reach-{}", n.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
            match hub.record.apply(Envelope::new(key, me.clone(), command)).await.unwrap_or_else(|why| panic!("{name}: {why:?}")).output {
                Output::Created { row } => row.id,
                _ => String::new(),
            }
        };
        let shop = sent("project.create", json!({ "name": "Shop" })).await;
        let vault = sent("project.create", json!({ "name": "Client A" })).await;
        let wall = sent("compartment.create", json!({ "name": "Clients", "sealed": true })).await;
        sent("project.set_compartment", json!({ "project": vault, "compartment": wall })).await;
        let open = Actor::Thread { thread: sent("thread.create", json!({ "project": shop, "title": "Open" })).await.parse().unwrap() };
        let sealed = Actor::Thread { thread: sent("thread.create", json!({ "project": vault, "title": "Sealed" })).await.parse().unwrap() };

        // Two providers each side of the wall. None lists its sandboxes, so
        // the one a read takes is the one its refusal names.
        let everywhere = json!({ "projects": { "kind": "all" }, "threads": { "kind": "all_outside" } });
        let only = |project: &str| json!({ "projects": { "kind": "only", "projects": [project] }, "threads": { "kind": "none" } });
        let mut ids: Vec<SandboxProviderId> = Vec::new();
        for (name, reach) in [("Harbor", &everywhere), ("Quay", &everywhere), ("Crypt", &only(&vault)), ("Safe", &only(&vault))] {
            sent("sandbox_provider.add", json!({ "kind": "custom", "plugin": format!("/opt/{name}"), "name": name, "fields": {} })).await;
            let ws = hub.record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap().unwrap();
            let id = ws.sandbox_providers.into_iter().find(|p| p.name == name).unwrap().id;
            sent("reach.set", json!({ "target": { "kind": "sandbox_provider", "provider": id }, "reach": reach, "force": true })).await;
            ids.push(id);
        }
        let all: Vec<(&str, SandboxProviderId)> = ["Harbor", "Quay", "Crypt", "Safe"].into_iter().zip(ids).collect();
        let (outside, inside) = all.split_at(2);

        let with = crate::registry::ReadWith { now: crate::now_ms(), transcripts: None, past: None, places: Some(hub.places.as_ref()), way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
        let why = async |actor: &Actor, args: Value| read(&hub.record, &with, actor, "sandboxes.list", args).await.unwrap_err();
        let names = |why: &str, those: &[(&str, SandboxProviderId)]| those.iter().all(|(name, id)| why.contains(name) && why.contains(id.as_str()));
        let silent = |why: &str, those: &[(&str, SandboxProviderId)]| those.iter().all(|(name, id)| !why.contains(name) && !why.contains(id.as_str()));
        let gone = "sbx_01JD00000000000000000000ZZ";

        for (who, actor, reached, hidden) in [("sealed", &sealed, inside, outside), ("open", &open, outside, inside)] {
            // None named, several in reach and no default: those alone.
            let said = why(actor, json!({})).await;
            assert!(said.contains("2 sandbox providers are set up and none is the default") && names(&said, reached) && silent(&said, hidden), "{who}: {said}");
            // An id no provider has: those alone.
            let unknown = why(actor, json!({ "provider": gone })).await;
            assert!(unknown.contains(&format!("no such sandbox provider `{gone}`")) && names(&unknown, reached) && silent(&unknown, hidden), "{who}: {unknown}");
            // One across the wall: the same words, so nothing tells it is there.
            for (_, id) in hidden {
                assert_eq!(why(actor, json!({ "provider": id })).await, unknown.replace(gone, id.as_str()), "{who}");
            }
            // One in reach is taken.
            for (name, id) in reached {
                let said = why(actor, json!({ "provider": id })).await;
                assert!(said.starts_with(&format!("{name} does not say which project")), "{who}: {said}");
            }
        }
        // The member: every one counted, named and taken.
        let said = why(&me, json!({})).await;
        assert!(said.contains("4 sandbox providers are set up") && names(&said, &all), "{said}");
        let said = why(&me, json!({ "provider": gone })).await;
        assert!(names(&said, &all), "{said}");
        for (name, id) in &all {
            let said = why(&me, json!({ "provider": id })).await;
            assert!(said.starts_with(&format!("{name} reports a count")), "{said}");
        }

        // The workspace's target, across the wall, is the member's and the
        // open thread's default, never the sealed one's.
        sent("workspace.set_target", json!({ "target": format!("sandbox:{}", outside[0].1) })).await;
        assert!(why(&me, json!({})).await.starts_with("Harbor reports a count"));
        assert!(why(&open, json!({})).await.starts_with("Harbor does not say which project"));
        let said = why(&sealed, json!({})).await;
        assert!(said.contains("2 sandbox providers are set up and none is the default") && names(&said, inside) && silent(&said, outside), "{said}");

        // The heavy jobs one, across the wall, is the member's and the open
        // thread's default, never the sealed one's.
        sent("sandbox_provider.update", json!({ "provider": outside[1].1, "use_for_heavy_jobs": true })).await;
        assert!(why(&me, json!({})).await.starts_with("Quay reports a count"));
        assert!(why(&open, json!({})).await.starts_with("Quay does not say which project"));
        let said = why(&sealed, json!({})).await;
        assert!(said.contains("2 sandbox providers are set up and none is the default") && silent(&said, outside), "{said}");

        // One left in reach is the default; with none, none is named.
        sent("reach.set", json!({ "target": { "kind": "sandbox_provider", "provider": inside[1].1 }, "reach": only(&shop), "force": true })).await;
        assert!(why(&sealed, json!({})).await.starts_with("Crypt does not say which project"));
        sent("reach.set", json!({ "target": { "kind": "sandbox_provider", "provider": inside[0].1 }, "reach": only(&shop), "force": true })).await;
        for args in [json!({}), json!({ "provider": gone })] {
            let said = why(&sealed, args).await;
            assert!(said.contains("reaches this work") && silent(&said, &all), "{said}");
        }
        // Nor does it tell whether any is set up beyond the wall.
        let (by_name, by_default) = (why(&sealed, json!({ "provider": gone })).await, why(&sealed, json!({})).await);
        for (_, id) in &all {
            sent("sandbox_provider.remove", json!({ "provider": id })).await;
        }
        assert_eq!((why(&sealed, json!({ "provider": gone })).await, why(&sealed, json!({})).await), (by_name, by_default));
    }

    /// A sandbox a job kept is reached by its owner alone: the member, the
    /// hub, the thread whose job kept it, and its project's Hive; never
    /// another project's Hive or thread, nor a thread of its own project
    /// that is not its owner, nor on another provider. Destroyed, it is
    /// still found (a destroy again is harmless), and said so.
    #[test]
    fn a_kept_sandbox_is_reached_by_its_owner_alone() {
        use pill_proto::command::{Command, JobStart, JobStateSet, ProjectCreate, SandboxProviderAdd};
        use pill_proto::places::SandboxKind;
        use pill_proto::sandbox_jobs::{JobPlacement, PlacementReason};
        use pill_proto::{Envelope, JobSandbox, JobState, ProjectRole, Role};
        use pill_record::SqliteStore;

        let mut store = SqliteStore::in_memory().unwrap();
        let now = 1_800_000_000_000;
        let member = store.init("A workspace", "The owner", now).unwrap();
        let me = Actor::Member { member };
        let mut n = 0;
        let mut apply = |store: &mut SqliteStore, actor: &Actor, command: Command| -> Option<String> {
            n += 1;
            match store.apply(&Envelope::new(format!("c{n}"), actor.clone(), command), now).unwrap().output {
                Output::Created { row } => Some(row.id),
                _ => None,
            }
        };
        let add = SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true };
        apply(&mut store, &me, Command::SandboxProviderAdd(add));
        let lab = SandboxProviderAdd { kind: SandboxKind::Custom, plugin: "/opt/pill-sandbox-lab".into(), name: Some("Lab".into()), credential: None, fields: Some(pill_proto::places::SandboxFields::default()), capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false };
        apply(&mut store, &me, Command::SandboxProviderAdd(lab));
        let ws = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY).unwrap().unwrap();
        let id_of = |name: &str| ws.sandbox_providers.iter().find(|p| p.name == name).unwrap().id.clone();
        let (boat, lab) = (id_of("boat.dev"), id_of("Lab"));
        let role_of = |store: &SqliteStore, p: &ProjectId, kind: ProjectRole| store.all::<Role>().unwrap().into_iter().find(|r| r.project_role == Some(kind) && matches!(&r.scope, pill_proto::Scope::Project { project } if project == p)).unwrap().id;
        // A member's thread in a project, naming no role, is its Hive; the
        // Hive starts the project's workers in its workhorse role.
        let mut project = |store: &mut SqliteStore, name: &str| -> (ProjectId, ThreadId) {
            let p: ProjectId = apply(store, &me, Command::ProjectCreate(ProjectCreate { id: None, name: name.into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None })).unwrap().parse().unwrap();
            let hive: ThreadId = apply(store, &me, Command::ThreadCreate(serde_json::from_value(json!({ "project": p, "title": "Hive" })).unwrap())).unwrap().parse().unwrap();
            assert_eq!(store.find::<Thread>(hive.as_str()).unwrap().unwrap().role, Some(role_of(store, &p, ProjectRole::Hive)));
            (p, hive)
        };
        let (web, web_hive) = project(&mut store, "Web");
        let (ops, ops_hive) = project(&mut store, "Ops");
        let mut thread = |store: &mut SqliteStore, p: &ProjectId, hive: &ThreadId| -> ThreadId {
            let role = role_of(store, p, ProjectRole::Workhorse);
            apply(store, &Actor::Thread { thread: hive.clone() }, Command::ThreadCreate(serde_json::from_value(json!({ "project": p, "title": "A thread", "role": role })).unwrap())).unwrap().parse().unwrap()
        };
        let (owner, sibling, stranger) = (thread(&mut store, &web, &web_hive), thread(&mut store, &web, &web_hive), thread(&mut store, &ops, &ops_hive));
        let start = JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: owner.clone(), command: "make".into(), place: None, sandbox: Some(JobSandbox { keep: true, ttl_s: Some(7_200), ..JobSandbox::default() }), notify_on_end: None, node: None, folder: None, if_allowed: false };
        let job: pill_proto::JobId = apply(&mut store, &me, Command::JobStart(start)).unwrap().parse().unwrap();
        let said = |destroyed: bool, sandbox: Option<&str>| Command::HubJobState(JobStateSet {
            job: job.clone(),
            state: JobState::Running,
            exit_code: None,
            reason: None,
            placement: Some(JobPlacement { provider: boat.clone(), reason: PlacementReason::Primary }),
            output_bytes: 0,
            output_tail: None,
            sandbox_id: sandbox.map(str::to_owned),
            sandbox_destroyed: destroyed,
        });
        apply(&mut store, &Actor::Hub, said(false, Some("sb-1")));

        let as_thread = |t: &ThreadId| Actor::Thread { thread: t.clone() };
        let reach = |store: &SqliteStore, actor: Actor, provider: Option<&pill_proto::SandboxProviderId>| kept_sandbox_for(store, &actor, "sb-1", provider, now).unwrap();
        for actor in [me.clone(), Actor::Hub, as_thread(&owner), as_thread(&web_hive)] {
            let (provider, found) = reach(&store, actor.clone(), None).unwrap_or_else(|why| panic!("{actor:?}: {why}"));
            assert_eq!((provider.id, found.id.clone(), found.sandbox_destroyed), (boat.clone(), job.clone(), false), "{actor:?}");
            assert!(reach(&store, actor.clone(), Some(&boat)).is_ok(), "{actor:?}");
        }
        for actor in [as_thread(&ops_hive), as_thread(&sibling), as_thread(&stranger)] {
            let why = reach(&store, actor.clone(), None).unwrap_err();
            assert!(why.contains("no sandbox a job of yours kept is `sb-1`"), "{actor:?}: {why}");
        }
        assert!(reach(&store, me.clone(), Some(&lab)).is_err(), "on another provider");
        // Another thread's preview links are its project's Hive's alone to
        // revoke: never a sibling's, a worker's (its Hive's own among
        // them), another project's Hive's, nor of or by one not there.
        let revokes = |store: &SqliteStore, me: &ThreadId, of: &ThreadId| hive_revokes_for(store, me, of).unwrap();
        assert!(revokes(&store, &web_hive, &owner) && revokes(&store, &web_hive, &sibling) && revokes(&store, &ops_hive, &stranger));
        let nobody = ThreadId::parse("thr_01JD0000000000000000000009").unwrap();
        for (by, of) in [(&sibling, &owner), (&owner, &web_hive), (&stranger, &owner), (&ops_hive, &owner), (&web_hive, &stranger), (&web_hive, &nobody), (&nobody, &owner)] {
            assert!(!revokes(&store, by, of), "{by} for {of}");
        }
        // Nor a parent's for its helper, not being the Hive.
        let helper: ThreadId = apply(&mut store, &as_thread(&owner), Command::ThreadCreate(serde_json::from_value(json!({ "project": web, "title": "Helps", "parent": { "thread": owner, "as": "helper" } })).unwrap())).unwrap().parse().unwrap();
        assert!(!revokes(&store, &owner, &helper) && revokes(&store, &web_hive, &helper));
        assert!(kept_sandbox_for(&store, &me, "sb-none", None, now).unwrap().is_err());
        let _ = ops;
        // Review 1 P2-2: the thread that took over the item the owner held
        // when its job kept the sandbox reaches it as the record lets it run
        // there (to preview or destroy it); a thread of the project that
        // took nothing over, or one that let the item go again, does not.
        apply(&mut store, &me, Command::OutcomeCreate(serde_json::from_value(json!({ "project": web, "title": "Sweep" })).unwrap()));
        let outcome = store.all::<pill_proto::Outcome>().unwrap().into_iter().find(|o| o.title == "Sweep").unwrap().id;
        apply(&mut store, &me, Command::ItemFile(serde_json::from_value(json!({ "outcome": outcome, "title": "Sweep", "closes_on": { "kind": "manual" } })).unwrap()));
        let item = store.all::<pill_proto::Item>().unwrap().into_iter().find(|i| i.title == "Sweep").unwrap().id;
        let claim = |thread: &ThreadId| Command::ItemClaim(pill_proto::command::ItemClaim { item: item.clone(), thread: Some(thread.clone()), lease: 600_000 });
        let release = || Command::ItemRelease(pill_proto::command::ItemRelease { item: item.clone(), note: None });
        // Claimed, then the job kept the sandbox at the same instant: within the claim.
        let held = |store: &mut SqliteStore, n: usize, actor: &Actor, command: Command| {
            store.apply(&Envelope::new(format!("succ{n}"), actor.clone(), command), now).unwrap();
        };
        held(&mut store, 1, &as_thread(&owner), claim(&owner));
        held(&mut store, 2, &as_thread(&owner), release());
        assert!(reach(&store, as_thread(&sibling), None).is_err(), "nothing taken over yet");
        held(&mut store, 3, &as_thread(&sibling), claim(&sibling));
        let (_, found) = reach(&store, as_thread(&sibling), None).unwrap_or_else(|why| panic!("the successor: {why}"));
        assert_eq!(found.id, job);
        assert!(reach(&store, as_thread(&sibling), Some(&boat)).is_ok());
        assert!(reach(&store, as_thread(&stranger), None).is_err(), "another project's thread");
        held(&mut store, 4, &as_thread(&sibling), release());
        let why = reach(&store, as_thread(&sibling), None).unwrap_err();
        assert!(why.contains("no sandbox a job of yours kept is `sb-1`"), "let go again: {why}");
        // Destroyed: still its owner's to destroy again, and said so.
        apply(&mut store, &Actor::Hub, said(true, None));
        let (_, found) = reach(&store, as_thread(&owner), None).unwrap();
        assert!(found.sandbox_destroyed);
    }

    /// A kept sandbox across a sealed wall (a thread of the Hive's own
    /// project under a sealed parent keeps it) is not its Hive's to preview
    /// or destroy, and is said in the very words of one that is not there:
    /// by the reach both share, and by the look for an orphan a destroy
    /// falls back to. So the other way, for a Hive of that project under the
    /// wall, and for a contact's conversation in it, as caller and as keeper.
    /// So too for a thread that took over the item its keeper held when its
    /// job kept it. On its own side of the wall a Hive reaches as before,
    /// and an id kept on both sides is the seen one's alone.
    #[test]
    fn a_kept_sandbox_across_a_sealed_wall_is_not_there_to_its_projects_hive() {
        use pill_proto::command::{Command, JobStateSet};
        use pill_proto::sandbox_jobs::{JobPlacement, PlacementReason};
        use pill_proto::{Envelope, JobId, JobState, ProjectRole, Role, SandboxProviderId};
        use pill_record::SqliteStore;

        let mut store = SqliteStore::in_memory().unwrap();
        let now = 1_800_000_000_000;
        let member = store.init("A workspace", "The owner", now).unwrap();
        let me = Actor::Member { member };
        let mut n = 0;
        let mut apply = |store: &mut SqliteStore, actor: &Actor, name: &str, args: Value| -> Option<String> {
            n += 1;
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            match store.apply(&Envelope::new(format!("c{n}"), actor.clone(), command), now).unwrap().output {
                Output::Created { row } => Some(row.id),
                _ => None,
            }
        };
        for (name, heavy) in [("Lab", true), ("Rack", false)] {
            apply(&mut store, &me, "sandbox_provider.add", json!({ "kind": "custom", "plugin": format!("/opt/pill-sandbox-{name}"), "name": name, "fields": {}, "use_for_heavy_jobs": heavy }));
        }
        let ws = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY).unwrap().unwrap();
        let id_of = |name: &str| ws.sandbox_providers.iter().find(|p| p.name == name).unwrap().id.clone();
        let (lab, rack) = (id_of("Lab"), id_of("Rack"));
        let as_thread = |t: &ThreadId| Actor::Thread { thread: t.clone() };
        // A project, its Hive, and a worker its Hive started.
        let mut project = |store: &mut SqliteStore, name: &str| -> (ProjectId, ThreadId, ThreadId) {
            let p: ProjectId = apply(store, &me, "project.create", json!({ "name": name })).unwrap().parse().unwrap();
            let hive: ThreadId = apply(store, &me, "thread.create", json!({ "project": p, "title": "Hive" })).unwrap().parse().unwrap();
            let role = store.all::<Role>().unwrap().into_iter().find(|r| r.project_role == Some(ProjectRole::Workhorse) && matches!(&r.scope, pill_proto::Scope::Project { project } if project == &p)).unwrap().id;
            let worker: ThreadId = apply(store, &as_thread(&hive), "thread.create", json!({ "project": p, "title": "Builds", "role": role })).unwrap().parse().unwrap();
            (p, hive, worker)
        };
        let (web, web_hive, worker) = project(&mut store, "Web");
        let (client, client_hive, client_worker) = project(&mut store, "Client A");
        // Of the Hive's own project, but under a sealed thread: across the wall.
        let walled: ThreadId = apply(&mut store, &me, "thread.create", json!({ "project": web, "title": "From Client A", "parent": { "thread": client_hive, "as": "helper" } })).unwrap().parse().unwrap();
        // It holds an item of the project, claimed before the wall goes up
        // (across it, it sees none to claim), as its jobs keep sandboxes;
        // the open worker takes it over after.
        let outcome = apply(&mut store, &me, "outcome.create", json!({ "project": web, "title": "Sweep" })).unwrap();
        apply(&mut store, &me, "item.file", json!({ "outcome": outcome, "title": "Sweep", "closes_on": { "kind": "manual" } }));
        let item = store.all::<pill_proto::Item>().unwrap().into_iter().find(|i| i.title == "Sweep").unwrap().id;
        apply(&mut store, &me, "item.claim", json!({ "item": item, "thread": walled, "lease": 600_000 }));
        let compartment = apply(&mut store, &me, "compartment.create", json!({ "name": "Client A work", "sealed": true })).unwrap();
        apply(&mut store, &me, "project.set_compartment", json!({ "project": client, "compartment": compartment }));

        // The premise: the Hive of its own project, which it does not see.
        let row = |store: &SqliteStore, t: &ThreadId| store.find::<Thread>(t.as_str()).unwrap().unwrap();
        assert!(is_hive_thread(&store, &row(&store, &web_hive)).unwrap(), "the premise");
        assert_eq!(row(&store, &walled).project, row(&store, &web_hive).project, "the premise");
        assert!(is_hive_thread(&store, &row(&store, &walled)).unwrap(), "the premise: a Hive of that project too");
        let talk = contact_conversation_in(&mut store, &me, &web, now);

        let mut h = 0;
        let mut kept = |store: &mut SqliteStore, of: &ThreadId, on: &SandboxProviderId, sandbox: &str| -> JobId {
            let job: JobId = apply(store, &me, "job.start", json!({ "thread": of, "command": "make", "sandbox": { "keep": true, "ttl_s": 7_200 } })).unwrap().parse().unwrap();
            for (state, sandbox_id) in [(JobState::Running, Some(sandbox.to_owned())), (JobState::Done, None)] {
                h += 1;
                let said = Command::HubJobState(JobStateSet {
                    job: job.clone(),
                    state,
                    exit_code: state.ended().then_some(0),
                    reason: None,
                    placement: Some(JobPlacement { provider: on.clone(), reason: PlacementReason::Primary }),
                    output_bytes: 0,
                    output_tail: None,
                    sandbox_id,
                    sandbox_destroyed: false,
                });
                store.apply(&Envelope::new(format!("h{h}"), Actor::Hub, said), now).unwrap();
            }
            job
        };
        let seen = kept(&mut store, &worker, &lab, "sb-seen");
        let hidden = kept(&mut store, &walled, &lab, "sb-walled");
        let clients = kept(&mut store, &client_worker, &lab, "sb-client");
        // One id, kept on both sides of the wall, on two providers.
        let both = kept(&mut store, &worker, &lab, "sb-both");
        let walled_both = kept(&mut store, &walled, &rack, "sb-both");
        let contacts = kept(&mut store, &talk, &lab, "sb-contact");
        apply(&mut store, &me, "item.release", json!({ "item": item }));
        apply(&mut store, &me, "item.claim", json!({ "item": item, "thread": worker, "lease": 600_000 }));
        let took = store.kept_sandbox_succession(&row(&store, &worker), now).unwrap();
        assert!(took.takes_over(&walled, store.find::<pill_proto::Job>(hidden.as_str()).unwrap().unwrap().at), "the premise: only the wall keeps it from the successor");

        let reach = |actor: &Actor, sandbox: &str, on: Option<&SandboxProviderId>| kept_sandbox_for(&store, actor, sandbox, on, now).unwrap().map(|(_, job)| job.id);

        // Across the wall: not there, in the words of one that is not.
        for on in [None, Some(&lab)] {
            for (hive, sandbox) in [
                (&web_hive, "sb-walled"),
                (&web_hive, "sb-client"),
                (&client_hive, "sb-walled"),
                (&client_hive, "sb-seen"),
                // The other way: a Hive of the open project under the wall.
                (&walled, "sb-seen"),
                (&walled, "sb-client"),
                // Nor the thread that took its keeper's item over.
                (&worker, "sb-walled"),
                // A contact's conversation reaches none, its own neither;
                // nor does its project's Hive reach one it kept.
                (&talk, "sb-contact"),
                (&talk, "sb-seen"),
                (&web_hive, "sb-contact"),
            ] {
                let why = reach(&as_thread(hive), sandbox, on).unwrap_err();
                assert_eq!(why, no_kept_sandbox(sandbox), "{sandbox}");
                assert_eq!(why, reach(&as_thread(hive), "sb-none", on).unwrap_err().replace("sb-none", sandbox), "{sandbox}");
            }
        }
        // A destroy then looks for an orphan: not there either, even where
        // the provider says whose it is.
        for item in [json!({ "id": "sb-walled", "thread": walled, "kind": "job", "job": hidden }), json!({ "id": "sb-walled", "thread": walled, "kind": "job" })] {
            let refused = orphan_refusal(&store, &as_thread(&web_hive), &lab, "sb-walled", &item, None, &|_: &str| false, Vec::new).unwrap();
            assert_eq!(refused, Some(Refused::NotHere), "{item}");
        }
        // Nor where it says the sandbox is a thread's the Hive sees: a job
        // across the wall kept it there.
        let spoofed = json!({ "id": "sb-both", "thread": worker, "kind": "job" });
        let refused = orphan_refusal(&store, &as_thread(&web_hive), &rack, "sb-both", &spoofed, None, &|_: &str| false, Vec::new).unwrap();
        assert_eq!(refused, Some(Refused::NotHere));

        // Nor are a thread's preview links across it a Hive's to revoke,
        // either way, nor a contact's conversation's, nor by one.
        for (by, of) in [(&web_hive, &walled), (&walled, &worker), (&client_hive, &walled), (&client_hive, &worker), (&web_hive, &client_worker), (&web_hive, &talk), (&talk, &worker)] {
            assert!(!hive_revokes_for(&store, by, of).unwrap(), "{by} for {of}");
        }
        assert!(hive_revokes_for(&store, &web_hive, &worker).unwrap() && hive_revokes_for(&store, &client_hive, &client_worker).unwrap());

        // Its own thread, the member and the hub: as before.
        for actor in [&as_thread(&walled), &me, &Actor::Hub] {
            assert_eq!(reach(actor, "sb-walled", None), Ok(hidden.clone()), "{actor:?}");
        }
        for actor in [&me, &Actor::Hub] {
            assert_eq!(reach(actor, "sb-contact", None), Ok(contacts.clone()), "{actor:?}");
        }
        // Each Hive, on its own side of the wall: as before.
        assert_eq!(reach(&as_thread(&web_hive), "sb-seen", None), Ok(seen));
        assert_eq!(reach(&as_thread(&client_hive), "sb-client", None), Ok(clients), "inside the wall");
        // The one across it is neither counted nor reached by naming where.
        assert_eq!(reach(&as_thread(&worker), "sb-both", None), Ok(both.clone()));
        assert_eq!(reach(&as_thread(&web_hive), "sb-both", None), Ok(both));
        assert_eq!(reach(&as_thread(&web_hive), "sb-both", Some(&rack)), Err(no_kept_sandbox("sb-both")));
        assert_eq!(reach(&as_thread(&walled), "sb-both", None), Ok(walled_both));
        assert_eq!(reach(&as_thread(&walled), "sb-both", Some(&lab)), Err(no_kept_sandbox("sb-both")));
        assert!(reach(&me, "sb-both", None).unwrap_err().contains("kept on 2 providers"));
    }

    /// A kept sandbox is never destroyed from under what uses it: a job
    /// queued or running in it (run again in it, or the job keeping it not
    /// ended yet) refuses everyone, the member too, naming the job; the
    /// thread that keeps it, while it works (its turn queued or running),
    /// refuses its project's Hive alone, never itself nor the member. A job
    /// stopping in it (`job_stop` asked) still refuses, saying so. Marked
    /// being destroyed (`hub.sandbox_destroying`) while nothing runs in it,
    /// no job starts in it until the mark is cleared, lapses or the
    /// sandbox is said destroyed. A job in a sandbox of the same
    /// id on another provider, one ended, or a sandbox destroyed or past its
    /// time to live refuses nothing.
    #[test]
    fn a_kept_sandbox_is_never_destroyed_from_under_a_job_or_its_working_thread() {
        use pill_proto::command::{Command, JobStart, JobStateSet, OnJob, ProjectCreate, SandboxDestroying, SandboxProviderAdd, TurnStart, TurnWanted};
        use pill_proto::places::SandboxKind;
        use pill_proto::sandbox_jobs::{JobPlacement, PlacementReason};
        use pill_proto::{Envelope, JobId, JobSandbox, JobState, ProjectRole, Role, SANDBOX_DESTROYING_HOLD_MS};
        use pill_record::SqliteStore;

        let mut store = SqliteStore::in_memory().unwrap();
        let now = 1_800_000_000_000;
        let member = store.init("A workspace", "The owner", now).unwrap();
        let me = Actor::Member { member };
        let mut n = 0;
        let mut apply = |store: &mut SqliteStore, actor: &Actor, command: Command| -> Option<String> {
            n += 1;
            match store.apply(&Envelope::new(format!("c{n}"), actor.clone(), command), now).unwrap().output {
                Output::Created { row } => Some(row.id),
                _ => None,
            }
        };
        let add = SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true };
        apply(&mut store, &me, Command::SandboxProviderAdd(add));
        let lab = SandboxProviderAdd { kind: SandboxKind::Custom, plugin: "/opt/pill-sandbox-lab".into(), name: Some("Lab".into()), credential: None, fields: Some(pill_proto::places::SandboxFields::default()), capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false };
        apply(&mut store, &me, Command::SandboxProviderAdd(lab));
        let ws = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY).unwrap().unwrap();
        let id_of = |name: &str| ws.sandbox_providers.iter().find(|p| p.name == name).unwrap().id.clone();
        let (boat, lab) = (id_of("boat.dev"), id_of("Lab"));
        let p: ProjectId = apply(&mut store, &me, Command::ProjectCreate(ProjectCreate { id: None, name: "Web".into(), icon: None, description: None, rank: None, hive: None, workhorse: None, metadata: None, setup_thread: None })).unwrap().parse().unwrap();
        let hive: ThreadId = apply(&mut store, &me, Command::ThreadCreate(serde_json::from_value(json!({ "project": p, "title": "Hive" })).unwrap())).unwrap().parse().unwrap();
        let workhorse = store.all::<Role>().unwrap().into_iter().find(|r| r.project_role == Some(ProjectRole::Workhorse) && matches!(&r.scope, pill_proto::Scope::Project { project } if project == &p)).unwrap().id;
        let owner: ThreadId = apply(&mut store, &Actor::Thread { thread: hive.clone() }, Command::ThreadCreate(serde_json::from_value(json!({ "project": p, "title": "Keeps it", "role": workhorse })).unwrap())).unwrap().parse().unwrap();

        let start = |sandbox: JobSandbox| JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: owner.clone(), command: "make".into(), place: None, sandbox: Some(sandbox), notify_on_end: None, node: None, folder: None, if_allowed: false };
        let set = |job: &JobId, state: JobState, on: &pill_proto::SandboxProviderId, sandbox: Option<&str>, destroyed: bool| {
            Command::HubJobState(JobStateSet {
                job: job.clone(),
                state,
                exit_code: state.ended().then_some(0),
                reason: None,
                placement: Some(JobPlacement { provider: on.clone(), reason: PlacementReason::Primary }),
                output_bytes: 0,
                output_tail: None,
                sandbox_id: sandbox.map(str::to_owned),
                sandbox_destroyed: destroyed,
            })
        };
        let keeper: JobId = apply(&mut store, &me, Command::JobStart(start(JobSandbox { keep: true, ttl_s: Some(14_400), ..JobSandbox::default() }))).unwrap().parse().unwrap();
        apply(&mut store, &Actor::Hub, set(&keeper, JobState::Running, &boat, Some("sb-1"), false));

        let as_thread = |t: &ThreadId| Actor::Thread { thread: t.clone() };
        let refusal = |store: &SqliteStore, actor: Actor, at: Millis| -> Option<String> {
            let job = store.find::<pill_proto::Job>(keeper.as_str()).unwrap().unwrap();
            kept_destroy_refusal(store, &actor, &boat, "sb-1", &job, at).unwrap()
        };
        // The job keeping it still runs: refused for everyone, named.
        for actor in [me.clone(), as_thread(&owner), as_thread(&hive)] {
            let why = refusal(&store, actor.clone(), now).unwrap_or_else(|| panic!("{actor:?}: not refused"));
            assert!(why.contains("`sb-1` is in use") && why.contains(keeper.as_str()) && why.contains("job_stop"), "{actor:?}: {why}");
        }
        apply(&mut store, &Actor::Hub, set(&keeper, JobState::Done, &boat, None, false));
        for actor in [me.clone(), as_thread(&owner), as_thread(&hive)] {
            assert_eq!(refusal(&store, actor.clone(), now), None, "{actor:?}");
        }

        // Run again in it (`sandbox: sb-1`): queued, then running there.
        let again: JobId = apply(&mut store, &me, Command::JobStart(start(JobSandbox { sandbox: Some("sb-1".into()), upload: false, ..JobSandbox::default() }))).unwrap().parse().unwrap();
        assert_eq!(store.find::<pill_proto::Job>(again.as_str()).unwrap().unwrap().state, JobState::Queued);
        let why = refusal(&store, as_thread(&hive), now).expect("a queued job in it refuses");
        assert!(why.contains(again.as_str()) && why.contains("queued"), "{why}");
        apply(&mut store, &Actor::Hub, set(&again, JobState::Running, &boat, None, false));
        for actor in [me.clone(), as_thread(&owner), as_thread(&hive)] {
            let why = refusal(&store, actor.clone(), now).unwrap_or_else(|| panic!("{actor:?}: not refused"));
            assert!(why.contains(again.as_str()) && why.contains(owner.as_str()) && why.contains("running"), "{actor:?}: {why}");
        }
        // Its stop asked (`job_stop`), its end not in yet: still refused,
        // said stopping, to be destroyed once it has ended.
        apply(&mut store, &me, Command::JobStop(OnJob { job: again.clone() }));
        let row = store.find::<pill_proto::Job>(again.as_str()).unwrap().unwrap();
        assert!(row.state == JobState::Running && row.stopped_by.is_some(), "{row:?}");
        for actor in [me.clone(), as_thread(&hive)] {
            let why = refusal(&store, actor.clone(), now).unwrap_or_else(|| panic!("{actor:?}: not refused"));
            assert!(why.contains(again.as_str()) && why.contains("stopping") && why.contains("once it has ended"), "{actor:?}: {why}");
        }
        // A sandbox of the same id another provider runs a job in: not this one.
        let kept = store.find::<pill_proto::Job>(keeper.as_str()).unwrap().unwrap();
        assert_eq!(kept_destroy_refusal(&store, &me, &lab, "sb-1", &kept, now).unwrap(), None, "on another provider");
        // Destroyed already, or past its time to live: never refused.
        assert_eq!(refusal(&store, me.clone(), now + 14_400 * 1_000 + 1), None, "past its time to live");
        apply(&mut store, &Actor::Hub, set(&again, JobState::Failed, &boat, None, false));
        assert_eq!(refusal(&store, me.clone(), now), None, "its job ended");

        // Marked being destroyed (`hub.sandbox_destroying`) before its
        // provider is asked, in the record's one writer: never while a job
        // is queued or running in it, and no job starts in it while marked.
        let mut m = 0;
        let mut weigh = |store: &mut SqliteStore, actor: &Actor, command: Command, at: Millis| {
            m += 1;
            store.apply(&Envelope::new(format!("w{m}"), actor.clone(), command), at).map(|applied| applied.output)
        };
        let mark = |destroying: bool| Command::HubSandboxDestroying(SandboxDestroying { job: keeper.clone(), destroying });
        let keeper_row = |store: &SqliteStore| store.find::<pill_proto::Job>(keeper.as_str()).unwrap().unwrap();
        let in_it = || Command::JobStart(start(JobSandbox { sandbox: Some("sb-1".into()), upload: false, ..JobSandbox::default() }));
        let queued: JobId = match weigh(&mut store, &me, in_it(), now).unwrap() {
            Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("{other:?}"),
        };
        let why = weigh(&mut store, &Actor::Hub, mark(true), now).expect_err("a queued job in it holds it").to_string();
        assert!(why.contains("`sb-1` is in use") && why.contains(queued.as_str()) && why.contains("queued"), "{why}");
        assert_eq!(keeper_row(&store).sandbox_destroying, None);
        apply(&mut store, &me, Command::JobStop(OnJob { job: queued.clone() }));
        assert!(matches!(weigh(&mut store, &Actor::Hub, mark(true), now), Ok(Output::Done)));
        assert_eq!(keeper_row(&store).sandbox_destroying, Some(now));
        let why = weigh(&mut store, &Actor::Hub, mark(true), now).expect_err("one destroy at a time").to_string();
        assert!(why.contains("being destroyed already"), "{why}");
        // Marked: no job starts in it, whoever asks; nor is it previewed.
        let why = weigh(&mut store, &me, in_it(), now + 1).expect_err("never started in a sandbox being destroyed").to_string();
        assert!(why.contains("`sb-1` is being destroyed"), "{why}");
        assert_eq!(kept_preview_refusal(&keeper_row(&store), "sb-1", now + 1).as_deref(), Some("the sandbox `sb-1` is being destroyed (`sandbox_destroy`)"));
        // A mark a hub that stopped mid-destroy left lapses: run in again.
        let late = now + SANDBOX_DESTROYING_HOLD_MS;
        let after: JobId = match weigh(&mut store, &me, in_it(), late).unwrap() {
            Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("a lapsed mark holds nothing: {other:?}"),
        };
        apply(&mut store, &me, Command::JobStop(OnJob { job: after }));
        // Its provider refused: the mark cleared, run in again at once.
        assert!(matches!(weigh(&mut store, &Actor::Hub, mark(false), now + 2), Ok(Output::Done)));
        assert_eq!(keeper_row(&store).sandbox_destroying, None);
        assert!(matches!(weigh(&mut store, &Actor::Hub, mark(false), now + 2), Ok(Output::Skipped { .. })), "nothing to clear");
        let cleared: JobId = match weigh(&mut store, &me, in_it(), now + 3).unwrap() {
            Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("cleared, it is run in again: {other:?}"),
        };
        apply(&mut store, &me, Command::JobStop(OnJob { job: cleared }));
        // Past its time to live, nothing to mark.
        assert!(matches!(weigh(&mut store, &Actor::Hub, mark(true), now + 14_400 * 1_000), Ok(Output::Skipped { .. })));
        assert_eq!(keeper_row(&store).sandbox_destroying, None);

        // The thread that keeps it is working (its turn running, later
        // queued): its Hive is refused, never the thread itself nor the
        // member.
        let hub = |store: &mut SqliteStore, n: &str, command: Command| store.apply(&Envelope::new(format!("h{n}"), Actor::Hub, command), now).unwrap();
        hub(&mut store, "1", Command::HubTurnWanted(TurnWanted { thread: owner.clone(), person_waiting: false, move_up_only_if_queued: false }));
        let turn = store.find::<Thread>(owner.as_str()).unwrap().unwrap().turn.unwrap();
        hub(&mut store, "2", Command::HubTurnStarted(TurnStart { thread: owner.clone(), turn, node: None, harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false }));
        assert_eq!(store.find::<Thread>(owner.as_str()).unwrap().unwrap().state, pill_proto::ThreadState::Running);
        let why = refusal(&store, as_thread(&hive), now).expect("the Hive is refused while its keeper works");
        assert!(why.contains(owner.as_str()) && why.contains("working now") && why.contains("thread_ask_peer"), "{why}");
        assert_eq!(refusal(&store, as_thread(&owner), now), None, "its own thread");
        assert_eq!(refusal(&store, me.clone(), now), None, "the member");
        // Its turn ended, then wanted again where there is no room (a place
        // running one at once, the Hive's turn in it): queued, it still
        // counts as working.
        hub(&mut store, "3", Command::HubTurnEnded(pill_proto::command::OnThread { thread: owner.clone() }));
        assert_eq!(refusal(&store, as_thread(&hive), now), None, "at rest");
        let place = pill_proto::command::PlaceAdd {
            region: None,
            reach: None,
            kind: pill_proto::PlaceKind::Node,
            id: None,
            keeps_idle: None,
            updates: None,
            provider: String::new(),
            name: "The one machine".into(),
            location: pill_proto::Where::Here,
            at_once: 1,
            when_full: pill_proto::WhenFull::Queue,
        };
        apply(&mut store, &me, Command::PlaceAdd(place));
        let wanted = |thread: &ThreadId| Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false });
        let took = hub(&mut store, "4", wanted(&hive)).output;
        assert_eq!(took, Output::Started, "the Hive takes the room");
        let waits = hub(&mut store, "5", wanted(&owner)).output;
        assert_eq!(store.find::<Thread>(owner.as_str()).unwrap().unwrap().state, pill_proto::ThreadState::Queued, "{waits:?}");
        let why = refusal(&store, as_thread(&hive), now).expect("the Hive is refused while its keeper's turn is queued");
        assert!(why.contains(owner.as_str()) && why.contains("working now") && why.contains("thread_ask_peer"), "{why}");
        assert_eq!(refusal(&store, as_thread(&owner), now), None, "its own thread");
        assert_eq!(refusal(&store, me.clone(), now), None, "the member");
        // Destroyed: refused never again, its mark let go with it.
        assert!(matches!(store.apply(&Envelope::new("mark-last", Actor::Hub, mark(true)), now), Ok(applied) if matches!(applied.output, Output::Done)));
        apply(&mut store, &Actor::Hub, set(&keeper, JobState::Done, &boat, None, true));
        assert_eq!(refusal(&store, as_thread(&hive), now), None, "destroyed");
        let row = keeper_row(&store);
        assert!(row.sandbox_destroyed && row.sandbox_destroying.is_none(), "{row:?}");
        assert!(matches!(store.apply(&Envelope::new("mark-gone", Actor::Hub, mark(true)), now), Ok(applied) if matches!(applied.output, Output::Skipped { .. })), "destroyed: marked no more");
    }

    /// A contact's own conversation in `project`, opened as a line opens
    /// one: its rule sends what they write there, and `me` approves them.
    fn contact_conversation_in(store: &mut pill_record::SqliteStore, me: &Actor, project: &ProjectId, now: Millis) -> ThreadId {
        use pill_proto::command::{ChannelAdd, ChannelReceived, ChannelRuleSet, Command, PlaceAdd, PluginInstall};
        use pill_proto::{AccessChoice, AssistantRequest, ChannelAddress, ContactApprove, Envelope, PlaceKind, PluginOffers, PluginPermissions, PluginSource, RunsAt, Tier, WhenFull, Where};

        let phone = |number: &str| ChannelAddress { kind: "phone".into(), address: number.into() };
        let mut n = 0;
        let mut apply = |store: &mut pill_record::SqliteStore, actor: &Actor, command: Command| {
            n += 1;
            store.apply(&Envelope::new(format!("talk{n}"), actor.clone(), command), now).unwrap().output
        };
        let plugin = PluginInstall {
            id: "dev.pill.sendblue".into(),
            name: "iMessage".into(),
            version: "1.0.0".into(),
            kind: "channel".into(),
            manifest_hash: "sha256:1".into(),
            source: PluginSource::BuiltIn,
            package: "/hub/plugins/dev.pill.sendblue".into(),
            permissions: PluginPermissions::default(),
            offers: PluginOffers { audience: pill_proto::Audience::Groups, addresses: vec!["phone".into(), "group_id".into()], ..PluginOffers::default() },
        };
        apply(store, &Actor::Hub, Command::HubPluginBuiltIn(plugin));
        apply(store, me, Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some("dev.pill.sendblue".into()), assistant: true, member_address: Some(phone("+15550100")), ..ChannelAdd::default() }));
        let guests = PlaceAdd { region: None, reach: None, kind: PlaceKind::Node, id: None, keeps_idle: None, updates: None, provider: String::new(), name: "Guests".into(), location: Where::Here, at_once: 4, when_full: WhenFull::Queue };
        let Output::Created { row: place } = apply(store, me, Command::PlaceAdd(guests)) else { panic!("a place") };
        apply(store, me, Command::ChannelRuleSet(ChannelRuleSet { channel: "imessage".into(), matches: "+15550111".into(), project: Some(project.clone()), place: None, on: true, reply: String::new() }));
        apply(store, &Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", phone("+15550111"), "hi it's Maya", 1)));
        let request = store.all::<AssistantRequest>().unwrap().into_iter().find(|asked| asked.from.address == "+15550111").expect("her request").id;
        let runs_at = Some(RunsAt::Place(place.id.parse().unwrap()));
        apply(store, me, Command::AssistantContactApprove(ContactApprove { request, access: AccessChoice::preset(Tier::Trusted), runs_at, name: Some("Maya".into()), contact: None, confirm_preapproval: false, preapproval: None, messages: Vec::new(), change_access: false }));
        let talk = store.all::<Thread>().unwrap().into_iter().find(Thread::contact_conversation).expect("her conversation");
        assert_eq!(talk.project.as_ref(), Some(project), "the premise: of the project");
        talk.id
    }

    /// An open project's Hive and two workers of it, and the threads whose
    /// jobs none of them is told of: one of the same project across a
    /// sealed wall, another project's, and a contact's conversation in it.
    struct Told {
        store: pill_record::SqliteStore,
        me: Actor,
        n: u32,
        lab: pill_proto::SandboxProviderId,
        hive: ThreadId,
        worker: ThreadId,
        sibling: ThreadId,
        walled: ThreadId,
        stranger: ThreadId,
        talk: ThreadId,
    }

    impl Told {
        const NOW: Millis = 1_800_000_000_000;

        fn new() -> Told {
            use pill_proto::{ProjectRole, Role};
            let mut store = pill_record::SqliteStore::in_memory().unwrap();
            let me = Actor::Member { member: store.init("A workspace", "The owner", Told::NOW).unwrap() };
            let nobody = ThreadId::parse("thr_01JD0000000000000000000097").unwrap();
            let lab = pill_proto::SandboxProviderId::parse("sbx_01JD0000000000000000000097").unwrap();
            let mut w = Told { store, me: me.clone(), n: 0, lab, hive: nobody.clone(), worker: nobody.clone(), sibling: nobody.clone(), walled: nobody.clone(), stranger: nobody.clone(), talk: nobody };
            let fields = json!({ "live_sandboxes": true, "owning_thread": true, "stop_action": true });
            w.apply(&me, "sandbox_provider.add", json!({ "kind": "custom", "plugin": "/opt/pill-sandbox-lab", "name": "Lab", "fields": fields, "use_for_heavy_jobs": true }));
            w.lab = w.store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.iter().find(|p| p.name == "Lab").unwrap().id.clone();
            let web: ProjectId = w.made(&me, "project.create", json!({ "name": "Web" }));
            let ops: ProjectId = w.made(&me, "project.create", json!({ "name": "Ops" }));
            let client: ProjectId = w.made(&me, "project.create", json!({ "name": "Client A" }));
            let compartment = w.apply(&me, "compartment.create", json!({ "name": "Client A work", "sealed": true })).unwrap();
            w.apply(&me, "project.set_compartment", json!({ "project": client, "compartment": compartment }));
            w.hive = w.made(&me, "thread.create", json!({ "project": web, "title": "Hive" }));
            let role = w.store.all::<Role>().unwrap().into_iter().find(|r| r.project_role == Some(ProjectRole::Workhorse) && matches!(&r.scope, pill_proto::Scope::Project { project } if project == &web)).unwrap().id;
            let hive = Told::thread(&w.hive);
            w.worker = w.made(&hive, "thread.create", json!({ "project": web, "title": "Builds", "role": role }));
            w.sibling = w.made(&hive, "thread.create", json!({ "project": web, "title": "Docs", "role": role }));
            w.stranger = w.made(&me, "thread.create", json!({ "project": ops, "title": "Keys" }));
            let secret: ThreadId = w.made(&me, "thread.create", json!({ "project": client, "title": "Figures" }));
            w.walled = w.made(&me, "thread.create", json!({ "project": web, "title": "From Client A", "parent": { "thread": secret, "as": "helper" } }));
            w.talk = contact_conversation_in(&mut w.store, &me, &web, Told::NOW);
            w
        }

        fn thread(of: &ThreadId) -> Actor {
            Actor::Thread { thread: of.clone() }
        }

        fn apply(&mut self, actor: &Actor, name: &str, args: Value) -> Option<String> {
            self.n += 1;
            let command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            match self.store.apply(&pill_proto::Envelope::new(format!("c{}", self.n), actor.clone(), command), Told::NOW).unwrap().output {
                Output::Created { row } => Some(row.id),
                _ => None,
            }
        }

        fn made<T: std::str::FromStr<Err: std::fmt::Debug>>(&mut self, actor: &Actor, name: &str, args: Value) -> T {
            self.apply(actor, name, args).expect("a row").parse().unwrap()
        }

        /// A job of `of` queued in the sandbox `sandbox` of the lab.
        fn queued(&mut self, of: &ThreadId, sandbox: &str) -> pill_proto::Job {
            let args = json!({ "thread": of, "command": "make", "sandbox": { "provider": self.lab, "sandbox": sandbox, "upload": false } });
            let me = self.me.clone();
            let id: String = self.made(&me, "job.start", args);
            self.job(&id)
        }

        fn job(&self, id: &str) -> pill_proto::Job {
            self.store.find::<pill_proto::Job>(id).unwrap().unwrap()
        }

        fn set(&mut self, job: &pill_proto::Job, state: pill_proto::JobState, sandbox: Option<&str>) {
            use pill_proto::sandbox_jobs::{JobPlacement, PlacementReason};
            self.n += 1;
            let said = pill_proto::command::Command::HubJobState(pill_proto::command::JobStateSet {
                job: job.id.clone(),
                state,
                exit_code: state.ended().then_some(0),
                reason: None,
                placement: Some(JobPlacement { provider: self.lab.clone(), reason: PlacementReason::Primary }),
                output_bytes: 0,
                output_tail: None,
                sandbox_id: sandbox.map(str::to_owned),
                sandbox_destroyed: false,
            });
            self.store.apply(&pill_proto::Envelope::new(format!("h{}", self.n), Actor::Hub, said), Told::NOW).unwrap();
        }

        /// Asks `job_stop` of a running job: its end is not in yet.
        fn stopping(&mut self, job: &pill_proto::Job) {
            let me = self.me.clone();
            self.apply(&me, "job.stop", json!({ "job": job.id }));
            let row = self.job(job.id.as_str());
            assert!(row.state == pill_proto::JobState::Running && row.stopped_by.is_some(), "the premise: stopping: {row:?}");
        }

        /// A job of the worker's that ended and keeps the sandbox `sandbox`.
        fn keeper(&mut self, sandbox: &str) -> pill_proto::Job {
            let me = self.me.clone();
            let id: String = self.made(&me, "job.start", json!({ "thread": self.worker, "command": "make", "sandbox": { "keep": true, "ttl_s": 14_400 } }));
            let job = self.job(&id);
            self.set(&job, pill_proto::JobState::Running, Some(sandbox));
            self.set(&job, pill_proto::JobState::Done, None);
            self.job(&id)
        }

        /// The hub marks the sandbox `keeper` keeps as being destroyed.
        fn mark(&mut self, keeper: &pill_proto::Job) -> Result<Output, pill_proto::Rejected> {
            use pill_proto::command::{Command, SandboxDestroying};
            self.n += 1;
            let mark = Command::HubSandboxDestroying(SandboxDestroying { job: keeper.id.clone(), destroying: true });
            self.store.apply(&pill_proto::Envelope::new(format!("m{}", self.n), Actor::Hub, mark), Told::NOW).map(|applied| applied.output)
        }

        /// The words say the sandbox is in use, and nothing whatever of
        /// `hidden`, a job the caller is not told of.
        fn says_nothing_of(why: &str, sandbox: &str, hidden: &pill_proto::Job) {
            assert!(why.contains(&format!("`{sandbox}` is in use")), "{why}");
            for never in [hidden.id.as_str(), hidden.thread.as_str(), " more"] {
                assert!(!why.contains(never), "{never}: {why}");
            }
        }

        /// As [`Told::says_nothing_of`], with no other job to name either.
        fn names_none(why: &str, sandbox: &str, hidden: &pill_proto::Job) {
            Told::says_nothing_of(why, sandbox, hidden);
            for never in ["job_0", "thr_", "queued", "running", "stopping", "job_stop"] {
                assert!(!why.contains(never), "{never}: {why}");
            }
        }
    }

    /// A kept sandbox a job the caller is not told of runs in (across a
    /// sealed wall, another project's, a contact's conversation's) is
    /// refused all the same, and neither the job, its thread, its state nor
    /// that there is one more is said: to its keeper, its project's Hive, a
    /// contact's conversation or a caller that is no thread. The member and
    /// the hub are told every job.
    #[test]
    fn a_kept_sandbox_in_use_names_only_the_jobs_its_caller_is_told_of() {
        use pill_proto::JobState;

        let mut w = Told::new();
        let me = w.me.clone();
        let keeper = w.keeper("sb-1");
        let refusal = |w: &Told, actor: &Actor| kept_destroy_refusal(&w.store, actor, &w.lab, "sb-1", &keeper, Told::NOW).unwrap();
        let (hive, worker, sibling, talk) = (Told::thread(&w.hive), Told::thread(&w.worker), Told::thread(&w.sibling), Told::thread(&w.talk));
        let ghost = Told::thread(&ThreadId::parse("thr_01JD0000000000000000000098").unwrap());
        let outside = Actor::Outside { name: "a script".into() };
        assert_eq!(refusal(&w, &worker), None, "the premise: nothing runs in it");

        // Only one it is not told of, queued, then running, then stopping.
        for of in [w.walled.clone(), w.stranger.clone(), w.talk.clone()] {
            let hidden = w.queued(&of, "sb-1");
            for word in ["queued", "running", "stopping"] {
                match word {
                    "running" => w.set(&hidden, JobState::Running, None),
                    "stopping" => w.stopping(&hidden),
                    _ => {}
                }
                for actor in [&hive, &worker, &talk, &ghost, &outside] {
                    Told::names_none(&refusal(&w, actor).unwrap_or_else(|| panic!("{actor:?}: not refused")), "sb-1", &hidden);
                }
                for actor in [&me, &Actor::Hub] {
                    let why = refusal(&w, actor).expect("refused");
                    assert!(why.contains(hidden.id.as_str()) && why.contains(of.as_str()) && why.contains(word) && why.contains("job_stop"), "{actor:?}: {why}");
                }
            }
            w.set(&hidden, JobState::Done, None);
            assert_eq!(refusal(&w, &worker), None, "it ended");
        }

        // One it is told of, stopping, is said so; beside a hidden one that
        // runs, that alone is weighed.
        let hidden = w.queued(&w.walled.clone(), "sb-1");
        w.set(&hidden, JobState::Running, None);
        let seen = w.queued(&w.worker.clone(), "sb-1");
        w.set(&seen, JobState::Running, None);
        w.stopping(&seen);
        for actor in [&hive, &worker, &sibling] {
            let why = refusal(&w, actor).expect("refused");
            Told::says_nothing_of(&why, "sb-1", &hidden);
            assert!(why.contains(seen.id.as_str()) && why.contains("stopping") && why.contains("Its stop") && !why.contains("running"), "{actor:?}: {why}");
        }
        let why = refusal(&w, &me).expect("refused");
        assert!(why.contains("stopping") && why.contains("running") && !why.contains("Its stop"), "{why}");
        w.set(&seen, JobState::Stopped, None);
        w.set(&hidden, JobState::Done, None);
        assert_eq!(refusal(&w, &worker), None, "both ended");

        // Across the wall it is told of its own alone.
        let hidden = w.queued(&w.walled.clone(), "sb-1");
        let seen = w.queued(&w.worker.clone(), "sb-1");
        let why = refusal(&w, &Told::thread(&w.walled)).expect("refused");
        assert!(why.contains(hidden.id.as_str()) && !why.contains(seen.id.as_str()) && !why.contains(w.worker.as_str()) && !why.contains(" more"), "{why}");
        // Beside one it is told of: that one alone is named, and counted.
        for actor in [&hive, &worker, &sibling] {
            let why = refusal(&w, actor).expect("refused");
            Told::says_nothing_of(&why, "sb-1", &hidden);
            assert!(why.contains(seen.id.as_str()) && why.contains(w.worker.as_str()) && why.contains("job_stop"), "{actor:?}: {why}");
        }
        let why = refusal(&w, &me).expect("refused");
        assert!(why.contains(hidden.id.as_str()) && why.contains(seen.id.as_str()), "{why}");
        // Past the three named, only those it is told of are counted.
        for _ in 0..3 {
            w.queued(&w.worker.clone(), "sb-1");
        }
        for (actor, more) in [(&hive, " and 1 more "), (&worker, " and 1 more "), (&me, " and 2 more "), (&Actor::Hub, " and 2 more ")] {
            let why = refusal(&w, actor).expect("refused");
            assert!(why.contains(more), "{actor:?}: {why}");
        }
        assert!(!refusal(&w, &hive).unwrap().contains(hidden.id.as_str()));
    }

    /// A job started in a kept sandbox after its destroy was weighed: the
    /// record refuses the hub's mark, naming it. A thread is never told
    /// those words, but again of the jobs it may know of, or, with none or
    /// with that job ended since, only that the sandbox is in use. That
    /// another destroy holds it, that the hub is frozen for its move, and
    /// any refusal that is no conflict, is said as it is; the member and the
    /// hub are told all of it.
    #[test]
    fn a_destroy_refused_as_it_is_marked_names_only_the_jobs_its_caller_is_told_of() {
        use pill_proto::{JobState, Rejected};

        let mut w = Told::new();
        let me = w.me.clone();
        let (hive, worker) = (Told::thread(&w.hive), Told::thread(&w.worker));
        let keeper = w.keeper("sb-1");
        let told = |w: &Told, actor: &Actor, refused: &Rejected| mark_destroy_refusal(&w.store, actor, &w.lab, "sb-1", refused).unwrap();
        let conflict = |w: &mut Told| match w.mark(&keeper) {
            Err(refused @ Rejected::Conflict { .. }) => refused,
            other => panic!("the premise: a conflict: {other:?}"),
        };

        // Only one it is not told of.
        let hidden = w.queued(&w.walled.clone(), "sb-1");
        for word in ["queued", "running", "stopping"] {
            match word {
                "running" => w.set(&hidden, JobState::Running, None),
                "stopping" => w.stopping(&hidden),
                _ => {}
            }
            let refused = conflict(&mut w);
            let raw = refused.to_string();
            assert!(raw.contains(hidden.id.as_str()) && raw.contains(w.walled.as_str()) && raw.contains(word), "the premise: {raw}");
            for actor in [&hive, &worker] {
                Told::names_none(&told(&w, actor, &refused), "sb-1", &hidden);
            }
            for actor in [&me, &Actor::Hub] {
                assert_eq!(told(&w, actor, &refused), raw, "{actor:?}");
            }
        }
        // The hub frozen for its move: to try again, whatever runs in it.
        let frozen = Rejected::conflict("the hub is being copied for its move: try again in a moment");
        assert!(crate::record::is_frozen_out(&frozen), "the premise: {frozen}");
        for actor in [&hive, &worker, &me, &Actor::Hub] {
            assert_eq!(told(&w, actor, &frozen), frozen.to_string(), "{actor:?}");
        }
        // It ended before the jobs there were read again.
        let refused = conflict(&mut w);
        w.set(&hidden, JobState::Done, None);
        assert_eq!(kept_active_jobs_refusal(&w.store, &worker, &w.lab, "sb-1").unwrap(), None, "the premise: nothing runs in it now");
        for actor in [&hive, &worker] {
            Told::names_none(&told(&w, actor, &refused), "sb-1", &hidden);
        }

        // Beside one it is told of: that one alone.
        let hidden = w.queued(&w.walled.clone(), "sb-1");
        let seen = w.queued(&w.worker.clone(), "sb-1");
        let refused = conflict(&mut w);
        for actor in [&hive, &worker] {
            let why = told(&w, actor, &refused);
            Told::says_nothing_of(&why, "sb-1", &hidden);
            assert!(why.contains(seen.id.as_str()) && why.contains(w.worker.as_str()) && why.contains("queued"), "{actor:?}: {why}");
        }
        for job in [&hidden, &seen] {
            w.set(job, JobState::Running, None);
            w.set(job, JobState::Done, None);
        }

        // Held by another destroy: in the record's own words, to anyone.
        assert!(matches!(w.mark(&keeper), Ok(Output::Done)));
        let refused = conflict(&mut w);
        let invalid = Rejected::Invalid { reason: "the job keeps no sandbox".into() };
        for actor in [&hive, &worker, &me, &Actor::Hub] {
            let why = told(&w, actor, &refused);
            assert!(why.contains("`sb-1` is being destroyed already") && why == refused.to_string(), "{actor:?}: {why}");
            assert_eq!(told(&w, actor, &invalid), "the job keeps no sandbox", "{actor:?}");
        }
    }

    /// A sandbox kept from before ids were held to what shows is still
    /// reached to be destroyed, and no refusal says its id raw: what turns
    /// text round, hides or breaks it is written out, once, in the record's
    /// words passed on too.
    #[test]
    fn no_refusal_says_a_kept_sandboxs_id_raw() {
        use pill_proto::JobState;

        const RAW: &str = "sb\u{202E}1\u{200B}\t\u{1B}[2K";
        const SAID: &str = "`sb\\u{202e}1\\u{200b}\\u{9}\\u{1b}[2K`";
        let plain = |why: &str, words: &str| {
            assert!(why.contains(SAID) && why.contains(words), "{words}: {why:?}");
            assert!(why.chars().all(pill_proto::places::sandbox_provider_name_takes), "{why:?}");
        };
        let mut w = Told::new();
        let me = w.me.clone();
        let (hive, worker, talk) = (Told::thread(&w.hive), Told::thread(&w.worker), Told::thread(&w.talk));
        plain(&no_kept_sandbox(RAW), "no sandbox a job of yours kept");
        plain(&kept_sandbox_for(&w.store, &worker, RAW, None, Told::NOW).unwrap().unwrap_err(), "no sandbox a job of yours kept");

        // The job keeping it still runs: named, or not, and as it is marked.
        let id: String = w.made(&me, "job.start", json!({ "thread": w.worker, "command": "make", "sandbox": { "keep": true, "ttl_s": 14_400 } }));
        let started = w.job(&id);
        w.set(&started, JobState::Running, Some(RAW));
        let keeper = w.job(&id);
        assert_eq!(keeper.sandbox_id.as_deref(), Some(RAW), "the premise: kept as it was");
        let refused = w.mark(&keeper).expect_err("the job keeping it runs");
        for (actor, words) in [(&me, "is in use: job"), (&worker, "is in use: job"), (&hive, "is in use: job"), (&talk, "is in use: another active job")] {
            plain(&kept_destroy_refusal(&w.store, actor, &w.lab, RAW, &keeper, Told::NOW).unwrap().expect("refused"), words);
            plain(&mark_destroy_refusal(&w.store, actor, &w.lab, RAW, &refused).unwrap(), words);
        }
        w.set(&started, JobState::Done, None);

        // Its thread works.
        let mut owner = w.store.find::<Thread>(w.worker.as_str()).unwrap().unwrap();
        owner.state = pill_proto::ThreadState::Running;
        plain(&working_owner_refusal(RAW, &owner).expect("it works"), "is kept by thread");

        // Another destroy holds it: still told apart from a job in it.
        assert!(matches!(w.mark(&keeper), Ok(Output::Done)));
        let refused = w.mark(&keeper).expect_err("one destroy at a time");
        for actor in [&hive, &worker, &me, &Actor::Hub] {
            plain(&mark_destroy_refusal(&w.store, actor, &w.lab, RAW, &refused).unwrap(), "is being destroyed already");
        }
        let mut row = w.job(&id);
        plain(&kept_preview_refusal(&row, RAW, Told::NOW).unwrap(), "is being destroyed (");
        plain(&kept_preview_refusal(&row, RAW, Told::NOW + 14_400_001).unwrap(), "reached the time to live");
        row.sandbox_destroyed = true;
        plain(&kept_preview_refusal(&row, RAW, Told::NOW).unwrap(), "was destroyed");

        // Left being made, on a provider no job kept it on.
        let lab = w.lab.clone();
        w.apply(&me, "sandbox_provider.add", json!({ "kind": "custom", "plugin": "/opt/pill-sandbox-rack", "name": "Rack", "fields": { "live_sandboxes": true, "owning_thread": true, "stop_action": true }, "use_for_heavy_jobs": false }));
        let rack = w.store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.iter().find(|p| p.name == "Rack").unwrap().id.clone();
        let item = json!({ "id": RAW, "thread": w.worker, "kind": "job" });
        let leased = || vec![crate::sandboxes::Leased { provider: rack.to_string(), sandbox: RAW.into(), job: "job_01JD0000000000000000000099".into(), doomed: false, kept: false }];
        for (actor, bound, words) in [(&worker, Some(&w.worker), "is a thread's own cloud sandbox"), (&worker, None, "is in use: another active job"), (&me, None, "is in use: job")] {
            match orphan_refusal(&w.store, actor, &rack, RAW, &item, bound, &|_: &str| false, leased).unwrap() {
                Some(Refused::Why(why)) => plain(&why, words),
                other => panic!("{words}: {other:?}"),
            }
        }

        // Kept there too: which one is asked for.
        w.lab = rack;
        w.keeper(RAW);
        w.lab = lab;
        plain(&kept_sandbox_for(&w.store, &me, RAW, None, Told::NOW).unwrap().unwrap_err(), "is kept on 2 providers");
    }

    /// A sandbox left being made that a job the caller is not told of may be
    /// using is refused all the same, and that job is not named: one in it
    /// now, one the ledger notes, one the ledger or its label names that the
    /// record does not have. One it is told of is named before one it is
    /// not. The member and the hub are told each.
    #[test]
    fn a_sandbox_left_being_made_in_use_names_only_a_job_its_caller_is_told_of() {
        use pill_proto::JobState;

        let mut w = Told::new();
        let me = w.me.clone();
        let (hive, worker) = (Told::thread(&w.hive), Told::thread(&w.worker));
        let lab = w.lab.to_string();
        let leased = |job: &str| crate::sandboxes::Leased { provider: lab.clone(), sandbox: "bx_1".into(), job: job.into(), doomed: false, kept: false };
        let item = json!({ "id": "bx_1", "thread": w.worker, "kind": "job" });
        let said = |w: &Told, actor: &Actor, item: &Value, asking: &[&str], ledger: Vec<crate::sandboxes::Leased>| orphan_refusal(&w.store, actor, &w.lab, "bx_1", item, None, &|job: &str| asking.contains(&job), move || ledger).unwrap();
        let refusal = |w: &Told, actor: &Actor, item: &Value, asking: &[&str], ledger: Vec<crate::sandboxes::Leased>| match said(w, actor, item, asking, ledger) {
            Some(Refused::Why(why)) => why,
            other => panic!("{actor:?}: {other:?}"),
        };
        assert_eq!(said(&w, &worker, &item, &[], vec![]), None, "the premise: nothing uses it");

        for of in [w.walled.clone(), w.stranger.clone(), w.talk.clone()] {
            // In it now, queued and then running.
            let hidden = w.queued(&of, "bx_1");
            for state in [JobState::Queued, JobState::Running] {
                if state == JobState::Running {
                    w.set(&hidden, state, None);
                }
                for actor in [&hive, &worker] {
                    Told::names_none(&refusal(&w, actor, &item, &[], vec![]), "bx_1", &hidden);
                }
                for actor in [&me, &Actor::Hub] {
                    let why = refusal(&w, actor, &item, &[], vec![]);
                    assert!(why.contains(hidden.id.as_str()) && why.contains("job_stop"), "{actor:?}: {why}");
                }
            }
            w.set(&hidden, JobState::Done, None);
            assert_eq!(said(&w, &worker, &item, &[], vec![]), None, "it ended");
            // Noted in the ledger.
            for actor in [&hive, &worker] {
                Told::names_none(&refusal(&w, actor, &item, &[], vec![leased(hidden.id.as_str())]), "bx_1", &hidden);
            }
            for actor in [&me, &Actor::Hub] {
                assert!(refusal(&w, actor, &item, &[], vec![leased(hidden.id.as_str())]).contains(hidden.id.as_str()), "{actor:?}");
            }
        }

        // One the record does not have: by the ledger, or by the label of a
        // sandbox the hub is asking for.
        let gone = "job_01JD0000000000000000000099";
        let labelled = json!({ "id": "bx_1", "thread": w.worker, "kind": "job", "job": gone });
        for (item, asking, ledger) in [(&item, vec![], vec![leased(gone)]), (&labelled, vec![gone], vec![])] {
            for actor in [&hive, &worker] {
                let why = refusal(&w, actor, item, &asking, ledger.clone());
                assert!(why.contains("`bx_1` is in use") && !why.contains(gone) && !why.contains("job_stop"), "{actor:?}: {why}");
            }
            for actor in [&me, &Actor::Hub] {
                assert!(refusal(&w, actor, item, &asking, ledger.clone()).contains(gone), "{actor:?}");
            }
        }

        // One of its own the hub is asking for a sandbox for: named.
        let mine = w.queued(&w.worker.clone(), "bx_2");
        w.set(&mine, JobState::Running, None);
        w.set(&mine, JobState::Done, None);
        let labelled = json!({ "id": "bx_1", "thread": w.worker, "kind": "job", "job": mine.id });
        for actor in [&hive, &worker, &me, &Actor::Hub] {
            assert_eq!(said(&w, actor, &labelled, &[], vec![]), None, "the premise: only the asking holds it: {actor:?}");
            let why = refusal(&w, actor, &labelled, &[mine.id.as_str()], vec![]);
            assert!(why.contains(mine.id.as_str()) && why.contains("job_stop"), "{actor:?}: {why}");
        }

        // Beside one it is told of, that one is named, in either place.
        let hidden = w.queued(&w.walled.clone(), "bx_1");
        let seen = w.queued(&w.worker.clone(), "bx_1");
        for ledger in [vec![], vec![leased(gone), leased(hidden.id.as_str()), leased(seen.id.as_str())]] {
            for actor in [&hive, &worker] {
                let why = refusal(&w, actor, &item, &[], ledger.clone());
                Told::says_nothing_of(&why, "bx_1", &hidden);
                assert!(why.contains(seen.id.as_str()) && !why.contains(gone) && why.contains("job_stop"), "{actor:?}: {why}");
            }
        }
    }

    /// A sandbox no job says it kept, as its provider lists it, is destroyed
    /// for the thread it was made for, its project's Hive while that thread
    /// is idle, the member and the hub; to anyone else (another thread or
    /// project, a Hive across a sealed wall) it is not there, nor is one
    /// that is no job's. Never a thread's own, nor one a job may be using or
    /// getting: by its label, by the ledger, by the hub asking for it, or,
    /// with no label, by any job of its thread's whose sandbox is not known.
    #[test]
    fn a_sandbox_left_being_made_is_its_owners_alone_and_never_one_a_job_may_use() {
        use pill_proto::command::{Command, JobStateSet, TurnStart, TurnWanted};
        use pill_proto::sandbox_jobs::{JobPlacement, PlacementReason};
        use pill_proto::{Envelope, JobId, JobState, ProjectRole, Role};
        use pill_record::SqliteStore;

        let mut store = SqliteStore::in_memory().unwrap();
        let now = 1_800_000_000_000;
        let member = store.init("A workspace", "The owner", now).unwrap();
        let me = Actor::Member { member };
        let mut n = 0;
        let mut apply = |store: &mut SqliteStore, actor: &Actor, name: &str, args: Value| -> Option<String> {
            n += 1;
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            match store.apply(&Envelope::new(format!("c{n}"), actor.clone(), command), now).unwrap().output {
                Output::Created { row } => Some(row.id),
                _ => None,
            }
        };
        let fields = json!({ "live_sandboxes": true, "owning_thread": true, "stop_action": true });
        for (name, heavy) in [("Lab", true), ("Rack", false)] {
            apply(&mut store, &me, "sandbox_provider.add", json!({ "kind": "custom", "plugin": format!("/opt/pill-sandbox-{name}"), "name": name, "fields": fields, "use_for_heavy_jobs": heavy }));
        }
        let ws = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY).unwrap().unwrap();
        let id_of = |name: &str| ws.sandbox_providers.iter().find(|p| p.name == name).unwrap().id.clone();
        let (lab, rack) = (id_of("Lab"), id_of("Rack"));
        let as_thread = |t: &ThreadId| Actor::Thread { thread: t.clone() };
        let mut project = |store: &mut SqliteStore, name: &str| -> (ProjectId, ThreadId, pill_proto::RoleId) {
            let p: ProjectId = apply(store, &me, "project.create", json!({ "name": name })).unwrap().parse().unwrap();
            let hive: ThreadId = apply(store, &me, "thread.create", json!({ "project": p, "title": "Hive" })).unwrap().parse().unwrap();
            let role = store.all::<Role>().unwrap().into_iter().find(|r| r.project_role == Some(ProjectRole::Workhorse) && matches!(&r.scope, pill_proto::Scope::Project { project } if project == &p)).unwrap().id;
            (p, hive, role)
        };
        let (web, web_hive, web_role) = project(&mut store, "Web");
        let (ops, ops_hive, ops_role) = project(&mut store, "Ops");
        let (client, client_hive, _) = project(&mut store, "Client A");
        let compartment = apply(&mut store, &me, "compartment.create", json!({ "name": "Client A work", "sealed": true })).unwrap();
        apply(&mut store, &me, "project.set_compartment", json!({ "project": client, "compartment": compartment }));
        let owner: ThreadId = apply(&mut store, &as_thread(&web_hive), "thread.create", json!({ "project": web, "title": "Builds", "role": web_role })).unwrap().parse().unwrap();
        let sibling: ThreadId = apply(&mut store, &as_thread(&web_hive), "thread.create", json!({ "project": web, "title": "Docs", "role": web_role })).unwrap().parse().unwrap();
        let stranger: ThreadId = apply(&mut store, &as_thread(&ops_hive), "thread.create", json!({ "project": ops, "title": "Keys", "role": ops_role })).unwrap().parse().unwrap();
        // Of the Hive's own project, but under a sealed thread: across the wall.
        let walled: ThreadId = apply(&mut store, &me, "thread.create", json!({ "project": web, "title": "From Client A", "parent": { "thread": client_hive, "as": "helper" } })).unwrap().parse().unwrap();

        let mut job = |store: &mut SqliteStore, of: &ThreadId, sandbox: Value| -> JobId { apply(store, &me, "job.start", json!({ "thread": of, "command": "make", "sandbox": sandbox })).unwrap().parse().unwrap() };
        let mut h = 0;
        let mut hub = |store: &mut SqliteStore, command: Command| {
            h += 1;
            store.apply(&Envelope::new(format!("h{h}"), Actor::Hub, command), now).unwrap();
        };
        let set = |job: &JobId, state: JobState, on: Option<&pill_proto::SandboxProviderId>, sandbox: Option<&str>| {
            Command::HubJobState(JobStateSet {
                job: job.clone(),
                state,
                exit_code: None,
                reason: None,
                placement: on.map(|on| JobPlacement { provider: on.clone(), reason: PlacementReason::Primary }),
                output_bytes: 0,
                output_tail: None,
                sandbox_id: sandbox.map(str::to_owned),
                sandbox_destroyed: false,
            })
        };
        // The job the hub's restart failed as its sandbox was being made.
        let lost = job(&mut store, &owner, json!({}));
        hub(&mut store, set(&lost, JobState::Running, Some(&lab), None));
        hub(&mut store, set(&lost, JobState::Failed, None, None));

        let leased = |sandbox: &str, job: &str, doomed: bool| crate::sandboxes::Leased { provider: lab.to_string(), sandbox: sandbox.into(), job: job.into(), doomed, kept: false };
        let refused = |store: &SqliteStore, actor: &Actor, item: &Value, bound: Option<&ThreadId>, asking: &[&str], ledger: Vec<crate::sandboxes::Leased>| {
            orphan_refusal(store, actor, &lab, "bx_1", item, bound, &|job: &str| asking.contains(&job), move || ledger).unwrap()
        };
        let plain = |store: &SqliteStore, actor: &Actor, item: &Value| refused(store, actor, item, None, &[], vec![]);
        let in_use = |said: Option<Refused>, by: &str| match said {
            Some(Refused::Why(why)) => assert!(why.contains("`bx_1` is in use") && why.contains(by), "{by}: {why}"),
            other => panic!("{by}: {other:?}"),
        };
        let labelled = json!({ "id": "bx_1", "thread": owner, "name": format!("pill-{owner}"), "kind": "job", "job": lost });
        let legacy = json!({ "id": "bx_1", "thread": owner, "name": format!("pill-{owner}"), "kind": "job" });

        // Whose it is.
        for item in [&labelled, &legacy] {
            for actor in [&me, &Actor::Hub, &as_thread(&owner), &as_thread(&web_hive)] {
                assert_eq!(plain(&store, actor, item), None, "{actor:?} {item}");
            }
            for actor in [&as_thread(&sibling), &as_thread(&stranger), &as_thread(&ops_hive), &as_thread(&client_hive), &as_thread(&walled)] {
                assert_eq!(plain(&store, actor, item), Some(Refused::NotHere), "{actor:?} {item}");
                // Nor told why it could not be anyway.
                assert_eq!(refused(&store, actor, item, Some(&owner), &[lost.as_str()], vec![leased("bx_1", lost.as_str(), false)]), Some(Refused::NotHere), "{actor:?} {item}");
            }
        }
        let across = json!({ "id": "bx_1", "thread": walled, "kind": "job" });
        assert_eq!(plain(&store, &as_thread(&web_hive), &across), Some(Refused::NotHere), "across a sealed wall");
        assert_eq!(plain(&store, &as_thread(&walled), &across), None, "its own");
        // No job's, no thread's, or a job and a thread that do not agree.
        let not_a_jobs = json!({ "id": "bx_1", "thread": owner, "name": format!("pill-{owner}") });
        let disagrees = json!({ "id": "bx_1", "thread": sibling, "kind": "job", "job": lost });
        for actor in [&me, &as_thread(&owner), &as_thread(&sibling), &as_thread(&web_hive)] {
            assert_eq!(plain(&store, actor, &not_a_jobs), Some(Refused::NotHere), "{actor:?}");
            assert_eq!(plain(&store, actor, &disagrees), Some(Refused::NotHere), "{actor:?}");
            assert_eq!(plain(&store, actor, &json!({ "id": "bx_1", "name": "nightly" })), Some(Refused::NotHere), "{actor:?}");
        }
        let nobodys = json!({ "id": "bx_1", "name": "pill-job-7" });
        assert_eq!(plain(&store, &as_thread(&owner), &nobodys), Some(Refused::NotHere));
        assert_eq!(plain(&store, &me, &nobodys), None, "the member's, whosever it was");

        // A thread's own cloud sandbox.
        for actor in [&me, &as_thread(&owner), &as_thread(&web_hive)] {
            assert!(matches!(refused(&store, actor, &labelled, Some(&owner), &[], vec![]), Some(Refused::Why(why)) if why.contains("own cloud sandbox")), "{actor:?}");
        }
        // Another thread's, which its provider says is the caller's job's:
        // said to be a thread's only to who reaches that thread.
        for theirs in [&sibling, &stranger, &walled] {
            assert_eq!(refused(&store, &as_thread(&owner), &labelled, Some(theirs), &[], vec![]), Some(Refused::NotHere), "{theirs}");
            assert!(matches!(refused(&store, &me, &labelled, Some(theirs), &[], vec![]), Some(Refused::Why(_))), "the member");
        }
        assert!(matches!(refused(&store, &as_thread(&web_hive), &labelled, Some(&sibling), &[], vec![]), Some(Refused::Why(_))), "its Hive");
        for theirs in [&stranger, &walled] {
            assert_eq!(refused(&store, &as_thread(&web_hive), &labelled, Some(theirs), &[], vec![]), Some(Refused::NotHere), "{theirs}: beyond the Hive");
        }
        let gone = ThreadId::parse("thr_01JD0000000000000000000097").unwrap();
        assert_eq!(refused(&store, &as_thread(&owner), &labelled, Some(&gone), &[], vec![]), Some(Refused::NotHere));
        // Noted in the ledger, or asked for now; doomed is as good as gone.
        for item in [&labelled, &legacy] {
            in_use(refused(&store, &as_thread(&owner), item, None, &[], vec![leased("bx_1", lost.as_str(), false)]), lost.as_str());
            assert_eq!(refused(&store, &as_thread(&owner), item, None, &[], vec![leased("bx_1", lost.as_str(), true)]), None);
        }
        in_use(refused(&store, &me, &labelled, None, &[lost.as_str()], vec![]), lost.as_str());

        // Its thread's next job there, its sandbox not known yet: it may be
        // this one, where this one names no job.
        let next = job(&mut store, &owner, json!({}));
        assert_eq!(plain(&store, &as_thread(&owner), &legacy), None, "queued, nothing asked for it yet");
        hub(&mut store, set(&next, JobState::Running, Some(&lab), None));
        for actor in [&me, &as_thread(&owner), &as_thread(&web_hive)] {
            in_use(plain(&store, actor, &legacy), next.as_str());
            assert_eq!(plain(&store, actor, &labelled), None, "another job's by its label: {actor:?}");
            // Known, and another: by the ledger, for one it does not keep.
            assert_eq!(refused(&store, actor, &legacy, None, &[], vec![leased("bx_2", next.as_str(), false)]), None, "{actor:?}");
            in_use(refused(&store, actor, &legacy, None, &[next.as_str()], vec![leased("bx_2", next.as_str(), false)]), next.as_str());
            in_use(refused(&store, actor, &legacy, None, &[], vec![leased("bx_2", next.as_str(), true)]), next.as_str());
        }
        // Another thread's says nothing of it; but of one with no thread it may.
        let theirs = json!({ "id": "bx_1", "thread": sibling, "kind": "job" });
        assert_eq!(plain(&store, &as_thread(&sibling), &theirs), None);
        in_use(plain(&store, &me, &nobodys), next.as_str());
        // Its own label, while it runs.
        in_use(plain(&store, &as_thread(&owner), &json!({ "id": "bx_1", "thread": owner, "kind": "job", "job": next })), next.as_str());
        hub(&mut store, set(&next, JobState::Failed, None, None));
        // On another provider: not this one.
        let elsewhere = job(&mut store, &owner, json!({ "provider": rack }));
        hub(&mut store, set(&elsewhere, JobState::Running, Some(&rack), None));
        assert_eq!(plain(&store, &as_thread(&owner), &legacy), None);
        // One that keeps its sandbox says which on its row.
        let keeps = job(&mut store, &owner, json!({ "keep": true, "ttl_s": 7200 }));
        hub(&mut store, set(&keeps, JobState::Running, Some(&lab), Some("bx_2")));
        assert_eq!(plain(&store, &as_thread(&owner), &legacy), None);

        // Its thread at work: not its Hive's to destroy meanwhile.
        hub(&mut store, Command::HubTurnWanted(TurnWanted { thread: owner.clone(), person_waiting: false, move_up_only_if_queued: false }));
        let turn = store.find::<Thread>(owner.as_str()).unwrap().unwrap().turn.unwrap();
        hub(&mut store, Command::HubTurnStarted(TurnStart { thread: owner.clone(), turn, node: None, harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false }));
        assert!(matches!(plain(&store, &as_thread(&web_hive), &labelled), Some(Refused::Why(why)) if why.contains(owner.as_str()) && why.contains("working now")));
        for actor in [&me, &as_thread(&owner)] {
            assert_eq!(plain(&store, actor, &labelled), None, "{actor:?}");
        }
    }

    /// The member's list is told of the hub's job sandboxes at one provider
    /// alone (a missing or unreadable ledger is none), each with its job's
    /// command and thread, that thread's title and project; a job the
    /// record no longer has keeps its sandbox and job, nothing more; and
    /// the threads its items name, by title.
    #[test]
    fn the_members_list_is_told_each_job_and_thread_a_sandbox_names() {
        use pill_proto::command::{Command, ProjectCreate, SandboxProviderAdd};
        use pill_proto::places::SandboxKind;
        use pill_proto::Envelope;
        use pill_record::SqliteStore;

        let mut store = SqliteStore::in_memory().unwrap();
        let now = 1_800_000_000_000;
        let member = store.init("A workspace", "The owner", now).unwrap();
        let me = Actor::Member { member };
        let mut n = 0;
        let mut apply = |store: &mut SqliteStore, command: Command| -> Option<String> {
            n += 1;
            match store.apply(&Envelope::new(format!("c{n}"), me.clone(), command), now).unwrap().output {
                Output::Created { row } => Some(row.id),
                _ => None,
            }
        };
        // A custom provider comes with the fields the hub read from its plugin.
        let fields = pill_proto::places::SandboxFields { live_sandboxes: true, ..Default::default() };
        let add = SandboxProviderAdd { kind: SandboxKind::Custom, plugin: "/opt/pill-sandbox-lab".into(), name: Some("Lab".into()), credential: None, fields: Some(fields), capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true };
        apply(&mut store, Command::SandboxProviderAdd(add));
        let lab = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
        let project: ProjectId = apply(&mut store, Command::ProjectCreate(ProjectCreate { id: None, name: "Engineering".into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None })).unwrap().parse().unwrap();
        let thread = |title: &str| -> Command { serde_json::from_value(json!({ "name": "thread.create", "args": { "project": project, "title": title } })).unwrap() };
        let fixer: ThreadId = apply(&mut store, thread("  Fix the hub  ")).unwrap().parse().unwrap();
        let docs: ThreadId = apply(&mut store, thread("Ship the docs")).unwrap().parse().unwrap();
        let start: Command = serde_json::from_value(json!({ "name": "job.start", "args": { "thread": fixer, "command": "set -e; cd pill && cargo test -p pill-hub", "sandbox": { "provider": lab } } })).unwrap();
        let job = apply(&mut store, start).expect("a job row");

        // The ledger: the hub's file, read for one provider alone.
        let dir = std::env::temp_dir().join(format!("pill-hub-member-facts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ledger = crate::sandboxes::Ledger::new(dir.join("sandbox-jobs.json"));
        assert!(leased_for(&ledger, &lab).is_empty(), "no ledger yet: none");
        std::fs::write(dir.join("sandbox-jobs.json"), "{ not json").unwrap();
        assert!(leased_for(&ledger, &lab).is_empty(), "an unreadable ledger: none");
        let leased = |sandbox: &str, provider: &str, job: &str| crate::sandboxes::Leased { provider: provider.into(), sandbox: sandbox.into(), job: job.into(), doomed: false, kept: false };
        ledger.add(leased("bx_1", lab.as_str(), &job));
        ledger.add(leased("bx_gone", lab.as_str(), "job_01JD0000000000000000000099"));
        ledger.add(leased("bx_else", "sbx_01JD000000000000000000OTHR", &job));
        let mine = leased_for(&ledger, &lab);
        assert_eq!(mine.iter().map(|l| l.sandbox.as_str()).collect::<Vec<_>>(), ["bx_1", "bx_gone"], "another provider's sandboxes are not this one's");

        let (facts, jobs) = member_facts(&store, &[], &[docs.to_string(), "thr_01JD0000000000000000000098".into()], mine, now + 5).unwrap();
        assert_eq!(jobs.len(), 2);
        let j = &jobs[0];
        assert_eq!((j.sandbox.as_str(), j.job.as_str(), j.job_name.as_deref()), ("bx_1", job.as_str(), Some("cargo test -p pill-hub")));
        assert_eq!((j.thread.as_deref(), j.thread_title.as_deref(), j.project.as_deref()), (Some(fixer.as_str()), Some("Fix the hub"), Some(project.as_str())));
        // Not yet run: when it was asked for (a running one's is now).
        assert_eq!(j.last_active_at, Some(now));
        assert_eq!(jobs[1], crate::sandboxes::BoundJob { sandbox: "bx_gone".into(), job: "job_01JD0000000000000000000099".into(), ..Default::default() }, "a job the record no longer has: its sandbox and job alone");
        assert_eq!(facts.get(docs.as_str()), Some(&crate::sandboxes::ThreadFacts { title: Some("Ship the docs".into()), project: Some(project.to_string()) }));
        assert!(!facts.contains_key("thr_01JD0000000000000000000098"), "a thread the record does not have: nothing");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The member's live list says `snapshots: false` of a sandbox a job made
    /// to keep and asked to go without them, from the ledger's note while the
    /// job's row does not name it yet, and from the row ever after: the job
    /// ended and its note gone, or another job run in it since. Never of one
    /// kept with its snapshots on or unsaid, nor one its job does not keep,
    /// nor any at all where the plugin takes no `ephemeral`.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_members_list_says_which_kept_sandboxes_have_no_snapshots() {
        use pill_proto::command::JobStateSet;
        use pill_proto::sandbox_jobs::{JobPlacement, PlacementReason};
        use pill_proto::{Command, Envelope, JobId, JobState, SandboxProviderId};
        use std::os::unix::fs::PermissionsExt;

        /// Removes the hub's folder however the test ends.
        struct Gone(std::path::PathBuf);
        impl Drop for Gone {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let dir = Gone(std::env::temp_dir().join(format!("pill-hub-board-no-snapshots-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&dir.0);
        std::fs::create_dir_all(&dir.0).unwrap();
        // Each lists the same ids; only the first takes `ephemeral`. Each
        // `describe` leaves a line.
        const LISTED: [&str; 8] = ["bx_making", "bx_off", "bx_on", "bx_unsaid", "bx_once", "bx_reused", "bx_other", "bx_bare"];
        let plugin = |name: &str, create: &str| -> String {
            let home = dir.0.join(name);
            std::fs::create_dir_all(&home).unwrap();
            let items: Vec<Value> = LISTED.iter().map(|id| json!({ "id": id })).collect();
            std::fs::write(home.join("items.json"), json!({ "sandboxes": items, "next": null }).to_string()).unwrap();
            let text = format!("#!/bin/sh\nhere=$(dirname \"$0\")\ncase \"$1\" in\ndescribe) echo d >> \"$here/described\"; echo '{{\"api\":1,\"name\":\"{name}\",\"create\":{create},\"fields\":{{\"live_sandboxes\":true}}}}' ;;\nlist) cat \"$here/items.json\" ;;\n*) echo '{{\"error\":{{\"code\":\"unsupported\"}}}}'; exit 3 ;;\nesac\n");
            let at = home.join("plugin");
            std::fs::write(&at, text).unwrap();
            std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
            at.display().to_string()
        };
        let (lab, rack) = (plugin("Lab", "[\"ttl\",\"ephemeral\"]"), plugin("Rack", "[\"ttl\"]"));

        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(dir.0.join("hub"));
        std::fs::create_dir_all(&config.data).unwrap();
        let ledger = crate::sandboxes::Ledger::new(config.data.join("sandbox-jobs.json"));
        let me = Actor::Member { member: crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap() };
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let n = std::sync::atomic::AtomicUsize::new(0);
        let apply = async |actor: Actor, command: Command| -> String {
            let key = format!("no-snapshots-{}", n.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
            match hub.record.apply(Envelope::new(key, actor, command)).await.unwrap().output {
                Output::Created { row } => row.id,
                _ => String::new(),
            }
        };
        let sent = async |name: &str, args: Value| -> String { apply(me.clone(), serde_json::from_value(json!({ "name": name, "args": args })).unwrap()).await };
        for (name, plugin) in [("Lab", &lab), ("Rack", &rack)] {
            sent("sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin, "name": name, "fields": { "live_sandboxes": true } })).await;
        }
        let ws = hub.record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap().unwrap();
        let id_of = |name: &str| ws.sandbox_providers.iter().find(|p| p.name == name).unwrap().id.clone();
        let (lab, rack) = (id_of("Lab"), id_of("Rack"));
        let project = sent("project.create", json!({ "name": "Shop" })).await;
        let thread = sent("thread.create", json!({ "project": project, "title": "Builds" })).await;
        let job = async |on: &SandboxProviderId, mut sandbox: Value| -> JobId {
            sandbox["provider"] = json!(on);
            sent("job.start", json!({ "thread": thread, "command": "make", "sandbox": sandbox })).await.parse().unwrap()
        };
        let set = async |job: &JobId, state: JobState, on: &SandboxProviderId, sandbox: Option<&str>| {
            let said = JobStateSet {
                job: job.clone(),
                state,
                exit_code: None,
                reason: None,
                placement: Some(JobPlacement { provider: on.clone(), reason: PlacementReason::Primary }),
                output_bytes: 0,
                output_tail: None,
                sandbox_id: sandbox.map(str::to_owned),
                sandbox_destroyed: false,
            };
            apply(Actor::Hub, Command::HubJobState(said)).await;
        };
        let with = crate::registry::ReadWith { now: crate::now_ms(), transcripts: None, past: None, places: Some(hub.places.as_ref()), way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
        // The ids said to have none, each a job's; no other says a word of it.
        let off = async |on: &SandboxProviderId| -> Vec<String> {
            let page = read(&hub.record, &with, &me, "sandboxes.list", json!({ "provider": on })).await.unwrap();
            let items = page["items"].as_array().unwrap();
            assert_eq!(items.len(), LISTED.len(), "{page}");
            let mut ids: Vec<String> = items
                .iter()
                .filter(|i| i.get("snapshots").is_some())
                .map(|i| {
                    assert_eq!((&i["snapshots"], &i["kind"]), (&json!(false), &json!("job")), "{i}");
                    i["id"].as_str().unwrap().to_owned()
                })
                .collect();
            ids.sort();
            ids
        };
        let described = |name: &str| std::fs::read_to_string(dir.0.join(name).join("described")).unwrap_or_default().lines().count();

        // None yet: nothing said, and the plugin not asked what it takes.
        assert!(off(&lab).await.is_empty());
        assert_eq!(described("Lab"), 0, "asked only when a job asked for none");

        let keep = |snapshots: Option<bool>| {
            let mut sandbox = json!({ "keep": true, "ttl_s": 7200 });
            if let Some(on) = snapshots {
                sandbox["snapshots"] = json!(on);
            }
            sandbox
        };
        let note = |on: &SandboxProviderId, sandbox: &str, job: &JobId, kept: bool| ledger.add(crate::sandboxes::Leased { provider: on.to_string(), sandbox: sandbox.into(), job: job.to_string(), doomed: false, kept });
        // Running, its row not naming the sandbox yet: the ledger's note does.
        let making = job(&lab, keep(Some(false))).await;
        set(&making, JobState::Running, &lab, None).await;
        note(&lab, "bx_making", &making, true);
        // Not kept, whatever it says of snapshots: gone with its job.
        let once = job(&lab, json!({ "snapshots": false })).await;
        set(&once, JobState::Running, &lab, None).await;
        note(&lab, "bx_once", &once, false);
        assert_eq!(off(&lab).await, ["bx_making"]);

        // Ended, its note gone: its row still says so.
        for (sandbox, asked) in [("bx_off", Some(false)), ("bx_on", Some(true)), ("bx_unsaid", None), ("bx_reused", Some(false))] {
            let made = job(&lab, keep(asked)).await;
            note(&lab, sandbox, &made, true);
            set(&made, JobState::Running, &lab, Some(sandbox)).await;
            set(&made, JobState::Done, &lab, Some(sandbox)).await;
            ledger.forget_kept(made.as_str());
        }
        // Another job run in it since, which says nothing of snapshots.
        let again = job(&lab, json!({ "sandbox": "bx_reused" })).await;
        set(&again, JobState::Running, &lab, Some("bx_reused")).await;
        // The same id on another provider is another sandbox, and that
        // provider's plugin takes no `ephemeral`: none there goes without.
        let other = job(&rack, keep(Some(false))).await;
        set(&other, JobState::Running, &rack, Some("bx_other")).await;
        assert_eq!(off(&lab).await, ["bx_making", "bx_off", "bx_reused"]);
        assert_eq!(described("Lab"), 1, "asked once, then known");
        assert!(off(&rack).await.is_empty());
        assert_eq!(described("Rack"), 1, "asked, as one was asked for without");

        // Asked of every provider at once: the same.
        let page = read(&hub.record, &with, &me, "sandboxes.list", json!({ "per_page": 100 })).await.unwrap();
        let mut said: Vec<(&str, &str)> = page["items"].as_array().unwrap().iter().filter(|i| i.get("snapshots").is_some()).map(|i| (i["provider"].as_str().unwrap(), i["id"].as_str().unwrap())).collect();
        said.sort_unstable();
        assert_eq!(said, [(lab.as_str(), "bx_making"), (lab.as_str(), "bx_off"), (lab.as_str(), "bx_reused")], "{page}");
    }

    /// A project's thread's live list is told whose each job sandbox is
    /// only for a job of a thread of its own project that it sees: never
    /// another project's, never one across a sealed wall (a thread of its
    /// project under a sealed parent), never a job the record no longer
    /// has. Bound before it is searched, so `q` finds one by its job.
    #[test]
    fn an_agents_live_list_is_told_its_own_projects_jobs_alone() {
        use pill_proto::command::Command;
        use pill_proto::Envelope;
        use pill_record::SqliteStore;

        let mut store = SqliteStore::in_memory().unwrap();
        let now = 1_800_000_000_000;
        let member = store.init("A workspace", "The owner", now).unwrap();
        let me = Actor::Member { member };
        let mut n = 0;
        let mut apply = |store: &mut SqliteStore, name: &str, args: Value| -> Option<String> {
            n += 1;
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            match store.apply(&Envelope::new(format!("c{n}"), me.clone(), command), now).unwrap().output {
                Output::Created { row } => Some(row.id),
                _ => None,
            }
        };
        let add = json!({ "kind": "custom", "plugin": "/opt/pill-sandbox-lab", "name": "Lab", "fields": { "live_sandboxes": true, "owning_thread": true }, "use_for_heavy_jobs": true });
        apply(&mut store, "sandbox_provider.add", add);
        let lab = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
        let mut project = |store: &mut SqliteStore, name: &str| -> ProjectId { apply(store, "project.create", json!({ "name": name })).unwrap().parse().unwrap() };
        let (eng, ops, client) = (project(&mut store, "Engineering"), project(&mut store, "Ops"), project(&mut store, "Client A"));
        let compartment = apply(&mut store, "compartment.create", json!({ "name": "Client A work", "sealed": true })).unwrap();
        apply(&mut store, "project.set_compartment", json!({ "project": client, "compartment": compartment }));
        let mut thread = |store: &mut SqliteStore, args: Value| -> ThreadId { apply(store, "thread.create", args).unwrap().parse().unwrap() };
        let fixer = thread(&mut store, json!({ "project": eng, "title": "  Fix the hub  " }));
        let peer = thread(&mut store, json!({ "project": eng, "title": "Ship the docs" }));
        let stranger = thread(&mut store, json!({ "project": ops, "title": "Rotate keys" }));
        let secret = thread(&mut store, json!({ "project": client, "title": "Client figures" }));
        // Of its own project, but under the sealed thread: across the wall.
        let straddler = thread(&mut store, json!({ "project": eng, "title": "Launch, from Client A", "parent": { "thread": secret, "as": "helper" } }));
        let mut job = |store: &mut SqliteStore, of: &ThreadId, command: &str| -> String { apply(store, "job.start", json!({ "thread": of, "command": command, "sandbox": { "provider": lab } })).expect("a job row") };
        let (mine, theirs, walled, sealed) = (
            job(&mut store, &fixer, "set -e; cd pill && cargo test -p pill-hub"),
            job(&mut store, &stranger, "make keys"),
            job(&mut store, &straddler, "make launch"),
            job(&mut store, &secret, "make figures"),
        );
        let leased = |sandbox: &str, job: &str| crate::sandboxes::Leased { provider: lab.to_string(), sandbox: sandbox.into(), job: job.into(), doomed: false, kept: false };
        let ledger = || vec![leased("bx_mine", &mine), leased("bx_ops", &theirs), leased("bx_walled", &walled), leased("bx_sealed", &sealed), leased("bx_gone", "job_01JD0000000000000000000099")];
        // The premise: the peer does not see the thread across the wall.
        let sight = crate::reads::sight_of(&store, store.find::<Thread>(peer.as_str()).unwrap().unwrap()).unwrap();
        assert!(sight.sees_thread_id(&fixer) && !sight.sees_thread_id(&straddler) && !sight.sees_thread_id(&secret), "the premise");

        // A peer of its own project: its project's job it sees alone.
        let jobs = agent_jobs(&store, &peer, &eng, ledger()).unwrap();
        let want = crate::sandboxes::BoundJob { sandbox: "bx_mine".into(), job: mine.clone(), job_name: Some("cargo test -p pill-hub".into()), thread: Some(fixer.to_string()), thread_title: Some("Fix the hub".into()), project: None, last_active_at: None };
        assert_eq!(jobs, vec![want.clone()]);
        assert_eq!(agent_jobs(&store, &fixer, &eng, ledger()).unwrap(), vec![want], "its own job alike");
        // Another project's thread: its own project's alone.
        let ops_jobs = agent_jobs(&store, &stranger, &ops, ledger()).unwrap();
        assert_eq!(ops_jobs.iter().map(|j| j.sandbox.as_str()).collect::<Vec<_>>(), ["bx_ops"]);
        // A project named that is not the caller's: nothing.
        assert!(agent_jobs(&store, &stranger, &eng, ledger()).unwrap().is_empty(), "never another project's");
        // A caller the record has not: nothing.
        let ghost = ThreadId::parse("thr_01JD0000000000000000000098").unwrap();
        assert!(agent_jobs(&store, &ghost, &eng, ledger()).unwrap().is_empty());

        // On the page: bound before it is searched, the rest told nothing.
        // The provider (`owning_thread`) names each sandbox's thread itself,
        // as `thread` and as boat.dev's `pill-thr_…` name, Instabox's
        // `pill-thr-<ulid>-<hex>` machine name, Blaxel's sandbox id of that
        // form, or an image: the straddler's too, though no job of its is
        // bound.
        let slug = |t: &ThreadId, suffix: &str| format!("pill-thr-{}-{suffix}", t.as_str()[4..].to_ascii_lowercase());
        let snap = |t: &ThreadId| format!("snap-thr-{}", t.as_str()[4..].to_ascii_lowercase());
        let (blaxel_peer, blaxel_walled) = (slug(&peer, "9f8e7d6c"), slug(&straddler, "5e4d3c2b"));
        let items = vec![
            json!({ "id": "bx_mine", "project": "Engineering", "thread": fixer, "name": format!("pill-{fixer}") }),
            json!({ "id": "bx_walled", "project": "Engineering", "thread": straddler, "name": format!("pill-{straddler}") }),
            json!({ "id": "bx_gone", "project": "Engineering" }),
            json!({ "id": "bx_peer", "project": "Engineering", "thread": peer, "name": format!("pill-{peer}") }),
            json!({ "id": "bx_named", "project": "Engineering", "name": format!("pill-{}", straddler.as_str().to_ascii_lowercase()) }),
            json!({ "id": "bx_ops", "project": "Ops", "thread": stranger }),
            json!({ "id": "ib_peer", "project": "Engineering", "name": slug(&peer, "0a1b2c3d") }),
            json!({ "id": "ib_walled", "project": "Engineering", "name": slug(&straddler, "0a1b2c3d") }),
            json!({ "id": &blaxel_peer, "project": "Engineering" }),
            json!({ "id": &blaxel_walled, "project": "Engineering" }),
            json!({ "id": "bx_img_peer", "project": "Engineering", "image": snap(&peer) }),
            json!({ "id": "bx_img_walled", "project": "Engineering", "image": snap(&straddler) }),
        ];
        let named: Vec<ThreadId> = items.iter().flat_map(crate::sandboxes::threads_named).collect();
        let seen = agent_seen_threads(&store, &peer, &eng, named.clone()).unwrap();
        assert_eq!(seen, [fixer.clone(), peer.clone()].into_iter().collect::<HashSet<_>>(), "the straddler unseen, and another project's (open) thread never its to see");
        // The premise of that: an open project's thread is one its sight reaches.
        assert!(sight.sees_thread_id(&stranger), "the premise");
        // A caller the record has not, or of another project: sees none of them.
        assert!(agent_seen_threads(&store, &ThreadId::parse("thr_01JD0000000000000000000098").unwrap(), &eng, named.clone()).unwrap().is_empty());
        assert!(agent_seen_threads(&store, &stranger, &eng, named.clone()).unwrap().is_empty());
        let asked = |q: Option<&str>| pill_proto::reads::SandboxesList { provider: None, list: pill_proto::reads::SandboxList::Live, q: q.map(str::to_owned), project: Some("Engineering".into()), thread: None, page: 1, per_page: Some(50) };
        let page = crate::sandboxes::thread_page(items.clone(), &jobs, &seen, &asked(None), false);
        assert_eq!(page["total"].as_u64(), Some(10), "the straddler's Blaxel sandbox dropped whole: {page}");
        let by_id = |id: &str| page["items"].as_array().unwrap().iter().find(|i| i["id"] == id).cloned().unwrap();
        let bound = by_id("bx_mine");
        assert_eq!((bound["kind"].as_str(), bound["job"].as_str(), bound["job_name"].as_str()), (Some("job"), Some(mine.as_str()), Some("cargo test -p pill-hub")), "{bound}");
        assert_eq!((bound["thread"].as_str(), bound["thread_title"].as_str()), (Some(fixer.as_str()), Some("Fix the hub")), "{bound}");
        assert_eq!(bound["name"].as_str(), Some(format!("pill-{fixer}").as_str()), "a seen thread's name kept: {bound}");
        for id in ["bx_walled", "bx_gone", "bx_named", "ib_walled", "bx_img_walled"] {
            let item = by_id(id);
            for field in ["kind", "job", "job_name", "thread", "thread_title", "name", "image"] {
                assert!(item.get(field).is_none(), "{id} told its `{field}`: {item}");
            }
        }
        // A visible peer's sandbox: the provider's word of it intact.
        assert_eq!(by_id("bx_peer"), json!({ "id": "bx_peer", "project": "Engineering", "thread": peer, "name": format!("pill-{peer}") }));
        assert_eq!(by_id("ib_peer"), json!({ "id": "ib_peer", "project": "Engineering", "name": slug(&peer, "0a1b2c3d") }));
        assert_eq!(by_id(&blaxel_peer), json!({ "id": &blaxel_peer, "project": "Engineering" }));
        assert_eq!(by_id("bx_img_peer"), json!({ "id": "bx_img_peer", "project": "Engineering", "image": snap(&peer) }));
        assert!(page["items"].as_array().unwrap().iter().all(|i| i["id"] != blaxel_walled.as_str()), "{page}");
        let text = page.to_string();
        for hidden in [&walled, &sealed, &theirs] {
            assert!(!text.contains(hidden.as_str()), "{hidden} named: {text}");
        }
        let upper = text.to_ascii_uppercase();
        for hidden in [&straddler, &secret, &stranger] {
            assert!(!upper.contains(&hidden.as_str()[4..].to_ascii_uppercase()), "{hidden} named: {text}");
        }
        assert!(!text.contains("Launch, from Client A") && !text.contains("5e4d3c2b"), "{text}");
        let found = crate::sandboxes::thread_page(items.clone(), &jobs, &seen, &asked(Some(&mine)), false);
        assert_eq!((found["total"].as_u64(), found["items"][0]["id"].as_str()), (Some(1), Some("bx_mine")), "{found}");
        assert_eq!(crate::sandboxes::thread_page(items.clone(), &jobs, &seen, &asked(Some(&walled)), false)["total"].as_u64(), Some(0), "never found by a job across the wall");
        // Nor by the straddler's thread, as the provider names it.
        let walled_qs = [
            straddler.to_string(),
            format!("pill-{straddler}"),
            straddler.as_str()[4..].to_ascii_lowercase(),
            format!("thr-{}", straddler.as_str()[4..].to_ascii_lowercase()),
            slug(&straddler, "0a1b2c3d"),
            blaxel_walled.clone(),
            snap(&straddler),
            "5e4d3c2b".into(),
        ];
        for q in walled_qs {
            assert_eq!(crate::sandboxes::thread_page(items.clone(), &jobs, &seen, &asked(Some(&q)), false)["total"].as_u64(), Some(0), "found by {q}");
        }
        // A visible thread is still found by its own.
        let by_peer = crate::sandboxes::thread_page(items.clone(), &jobs, &seen, &asked(Some(peer.as_str())), false);
        assert_eq!((by_peer["total"].as_u64(), by_peer["items"][0]["id"].as_str()), (Some(1), Some("bx_peer")), "{by_peer}");
        // And in every form a provider names it (`thr-`, lowercased).
        let by_ulid = crate::sandboxes::thread_page(items, &jobs, &seen, &asked(Some(&peer.as_str()[4..].to_ascii_lowercase())), false);
        let mut ids: Vec<&str> = by_ulid["items"].as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap()).collect();
        ids.sort_unstable();
        assert_eq!(ids, ["bx_img_peer", "bx_peer", "ib_peer", blaxel_peer.as_str()], "{by_ulid}");
    }

    /// A project's thread asking for warm bases is told they are the
    /// member's, whatever the provider reports; asking for live ones of a
    /// provider that names no project is told that, and nothing else.
    #[test]
    fn a_threads_warm_list_is_refused_for_what_it_is() {
        use pill_proto::reads::SandboxList;
        let provider = |owning_thread: bool| -> pill_proto::SandboxProvider {
            serde_json::from_value(json!({ "id": "sbx_01JD000000000000000000AAAA", "name": "Lab", "kind": "custom", "plugin": "/opt/pill-sandbox-lab", "fields": { "owning_thread": owning_thread }, "added_at": 0 })).unwrap()
        };
        // Of a provider that names each sandbox's project: pointed to `live`.
        let why = thread_list_refusal(SandboxList::Warm, &provider(true)).unwrap();
        assert_eq!(why, "warm bases are workspace-wide, not per-project: only the member lists them (use list: \"live\" to see this project's active sandboxes)");
        // Of one that names none: never pointed to a `live` that is refused too.
        let why = thread_list_refusal(SandboxList::Warm, &provider(false)).unwrap();
        assert_eq!(why, "warm bases are workspace-wide, not per-project: only the member lists them, and Lab does not say which project a sandbox is for: a thread sees none of its sandboxes");
        assert!(!why.contains("list: \"live\""), "{why}");
        let why = thread_list_refusal(SandboxList::Live, &provider(false)).unwrap();
        assert_eq!(why, "Lab does not say which project a sandbox is for: a thread sees none of its sandboxes");
        assert_eq!(thread_list_refusal(SandboxList::Live, &provider(true)), None);
    }

    #[test]
    fn the_shaper_lets_twenty_through_at_once_then_five_a_second() {
        let hub = BoardHub::default();
        let at = 1_000_000;
        for _ in 0..20 {
            assert!(hub.take("thr_a", at).is_ok());
        }
        let wait = hub.take("thr_a", at).unwrap_err();
        assert!((190..=200).contains(&wait), "{wait}");
        // Another caller has its own bucket.
        assert!(hub.take("thr_b", at).is_ok());
        // A second later: five more.
        for _ in 0..5 {
            assert!(hub.take("thr_a", at + 1000).is_ok());
        }
        assert!(hub.take("thr_a", at + 1000).is_err());
        // Sustained at five a second, it never runs dry.
        let mut t = at + 1000;
        for _ in 0..50 {
            t += 200;
            assert!(hub.take("thr_a", t).is_ok(), "at {t}");
        }
    }

    #[test]
    fn a_refusal_for_pace_says_when_to_try_again() {
        let no = rate_limited(200);
        let json = serde_json::to_value(&no).unwrap();
        assert_eq!(json["reason"], "rate_limited");
        assert_eq!(json["retry_after"], 200);
    }

    #[test]
    fn claims_are_kept_per_thread_and_seq() {
        let hub = BoardHub::default();
        let a = ThreadId::parse("thr_01JD0000000000000000000011").unwrap();
        let b = ThreadId::parse("thr_01JD0000000000000000000022").unwrap();
        hub.keep(&a, ClaimGrant { seq: 7, epoch: 2, token: "t".into(), until: 10_000, path: "dev/hub".into() }, 0);
        assert_eq!(hub.held(&a, 7, 1).unwrap().epoch, 2);
        assert!(hub.held(&b, 7, 1).is_none());
        hub.drop_claim(&a, 7, 0);
        assert!(hub.held(&a, 7, 1).is_none());
        // A replayed grant carries no token: nothing is kept.
        hub.keep(&a, ClaimGrant { seq: 8, epoch: 1, token: String::new(), until: 10_000, path: "dev/hub".into() }, 0);
        assert!(hub.held(&a, 8, 1).is_none());
    }

    #[test]
    fn claims_whose_lease_passed_and_full_buckets_are_let_go() {
        let hub = BoardHub::default();
        let a = ThreadId::parse("thr_01JD0000000000000000000011").unwrap();
        for seq in 0..50 {
            hub.keep(&a, ClaimGrant { seq, epoch: 1, token: "t".into(), until: 1_000, path: "dev/hub".into() }, 0);
        }
        assert_eq!(hub.kept().0, 50);
        assert!(hub.held(&a, 3, 1_000).is_none(), "its lease has passed");
        assert_eq!(hub.kept().0, 0, "every lapsed claim is let go");
        let at = 1_000_000;
        for n in 0..1_000 {
            hub.take(&format!("thr_{n}"), at).unwrap();
        }
        // A minute on, every bucket has filled again: they are let go.
        hub.take("thr_new", at + 60_000).unwrap();
        assert!(hub.kept().1 <= 2, "{:?}", hub.kept());
    }

    /// A folder of its own for a test's `keys.db`, gone when dropped.
    struct Scratch(std::path::PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn keys_in(name: &str) -> (Scratch, Arc<Keys>) {
        let dir = std::env::temp_dir().join(format!("pill-hub-board-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        (Scratch(dir), keys)
    }

    /// The sealed blob as it is in `keys.db`, read past the hub.
    fn raw_blob(dir: &Scratch) -> Option<Vec<u8>> {
        let raw = rusqlite::Connection::open(dir.0.join("keys.db")).unwrap();
        raw.query_row("SELECT value FROM meta WHERE name = 'board_claims'", [], |r| r.get(0)).optional().unwrap()
    }

    fn grant(seq: u64, epoch: u32, token: &str, until: Millis) -> ClaimGrant {
        ClaimGrant { seq, epoch, token: token.into(), until, path: "dev/hub".into() }
    }

    /// A restart is a new `BoardHub` on the same `keys.db`: what the first
    /// kept is read back, sealed at rest in `meta`, never among the
    /// secrets, and each thread is given only its own.
    #[test]
    fn held_claims_outlive_a_restart_sealed_in_keys_db() {
        let (dir, keys) = keys_in("restart");
        let (a, b) = (ThreadId::parse("thr_01JD0000000000000000000011").unwrap(), ThreadId::parse("thr_01JD0000000000000000000022").unwrap());
        let first = BoardHub::default();
        assert!(first.attach(&keys, 0).unwrap().is_empty(), "nothing kept yet");
        first.keep(&a, grant(7, 2, "token-of-a-7", 10_000), 0);
        first.keep(&a, grant(8, 1, "token-of-a-8", 10_000), 0);
        first.extend(&a, 7, 20_000, 5_000);
        // Kept, and sealed: the token is in no file of the store as written.
        let kept = keys.load_board_claims().unwrap().expect("kept in keys.db");
        assert!(kept.windows(12).any(|w| w == b"token-of-a-7"));
        for file in ["keys.db", "keys.db-wal"] {
            let bytes = std::fs::read(dir.0.join(file)).unwrap_or_default();
            assert!(!bytes.windows(12).any(|w| w == b"token-of-a-7"), "{file} holds a token plain");
        }
        // Never a secret: not listed, not nameable, no version.
        assert!(keys.secret_names().is_empty(), "{:?}", keys.secret_names());
        assert!(keys.try_secret("hub:board-claims").unwrap().is_none());
        drop(first);

        let second = BoardHub::default();
        let back = second.attach(&keys, 6_000).unwrap();
        assert_eq!(back.len(), 2, "both read back");
        let held = second.held(&a, 7, 15_000).expect("the renewed lease, read back");
        assert_eq!((held.epoch, held.token.as_str(), held.until, held.path.as_str()), (2, "token-of-a-7", 20_000, "dev/hub"));
        assert!(second.held(&b, 7, 6_000).is_none(), "never another thread's");
        // Attaching again reads nothing.
        assert!(second.attach(&keys, 6_000).unwrap().is_empty());

        // Settled: let go here and in keys.db.
        second.drop_claim(&a, 7, 7_000);
        second.drop_claim(&a, 8, 7_000);
        assert!(!keys.board_claims_kept(), "none held: none kept");
        let third = BoardHub::default();
        assert!(third.attach(&keys, 7_000).unwrap().is_empty());
        assert_eq!(third.kept().0, 0);
    }

    /// Lapsed claims are not read back, and the record's word on the rest
    /// is kept: a stale one is let go, a live one held until its lease
    /// ends, and one granted since the start is never touched.
    #[test]
    fn claims_read_back_are_pruned_by_lease_and_by_the_record() {
        let (_dir, keys) = keys_in("prune");
        let a = ThreadId::parse("thr_01JD0000000000000000000011").unwrap();
        let first = BoardHub::default();
        first.attach(&keys, 0).unwrap();
        first.keep(&a, grant(1, 1, "lapses", 1_000), 0);
        first.keep(&a, grant(2, 1, "stale", 50_000), 0);
        first.keep(&a, grant(3, 1, "live", 50_000), 0);
        first.keep(&a, grant(4, 1, "old", 50_000), 0);
        drop(first);

        let second = BoardHub::default();
        // Granted again before the check ends: epoch 2 stands in for it.
        second.keep(&a, grant(4, 2, "new", 60_000), 2_000);
        let back = second.attach(&keys, 2_000).unwrap();
        let mut seqs: Vec<u64> = back.iter().map(|(_, g)| g.seq).collect();
        seqs.sort();
        assert_eq!(seqs, vec![2, 3], "the lapsed one and the one granted since are not read back");
        let checked = vec![
            (a.clone(), grant(2, 1, "stale", 50_000), Restored::Stale),
            (a.clone(), grant(3, 1, "live", 50_000), Restored::Live(70_000)),
            (a.clone(), grant(4, 1, "old", 50_000), Restored::Stale),
        ];
        second.settle_restored(checked, 2_500);
        assert!(second.held(&a, 2, 3_000).is_none(), "the record no longer shows it held");
        assert_eq!(second.held(&a, 3, 3_000).unwrap().until, 70_000, "held until the record's lease ends");
        assert_eq!(second.held(&a, 4, 3_000).unwrap().token, "new", "a claim granted since is never let go by the check");
        drop(second);
        let third = BoardHub::default();
        let mut back: Vec<u64> = third.attach(&keys, 3_000).unwrap().into_iter().map(|(_, g)| g.seq).collect();
        back.sort();
        assert_eq!(back, vec![3, 4], "keys.db holds what is held");
    }

    /// Attaching writes only when something changed: a start that reads
    /// back what is kept, all of it live, leaves the sealed blob as it is.
    #[test]
    fn attaching_writes_nothing_when_nothing_changed() {
        let (dir, keys) = keys_in("unchanged");
        let a = ThreadId::parse("thr_01JD0000000000000000000011").unwrap();
        let first = BoardHub::default();
        first.attach(&keys, 0).unwrap();
        first.keep(&a, grant(1, 1, "t", 50_000), 0);
        let before = raw_blob(&dir).expect("kept");
        let second = BoardHub::default();
        assert_eq!(second.attach(&keys, 1_000).unwrap().len(), 1);
        assert_eq!(raw_blob(&dir).unwrap(), before, "not sealed again");
        // Nothing kept and nothing held: nothing written either.
        let (dir, keys) = keys_in("unchanged-empty");
        BoardHub::default().attach(&keys, 0).unwrap();
        assert!(raw_blob(&dir).is_none());
    }

    /// When `keys.db` cannot be read the hub is not attached and what it
    /// keeps is left as it is; the next try reads it back, beside what was
    /// granted meanwhile.
    #[test]
    fn a_failed_read_wipes_nothing_and_is_tried_again() {
        let (dir, keys) = keys_in("unreadable");
        let a = ThreadId::parse("thr_01JD0000000000000000000011").unwrap();
        let first = BoardHub::default();
        first.attach(&keys, 0).unwrap();
        first.keep(&a, grant(1, 1, "kept", 50_000), 0);
        let raw = rusqlite::Connection::open(dir.0.join("keys.db")).unwrap();
        raw.execute_batch("ALTER TABLE meta RENAME TO meta_away").unwrap();

        let second = BoardHub::default();
        assert!(second.attach(&keys, 1_000).is_err(), "the read fails");
        // Granted meanwhile: held in memory only.
        second.keep(&a, grant(2, 1, "meanwhile", 50_000), 1_000);
        raw.execute_batch("ALTER TABLE meta_away RENAME TO meta").unwrap();
        let back = second.attach(&keys, 2_000).unwrap();
        assert_eq!(back.len(), 1, "what was kept is still there");
        let third = BoardHub::default();
        let mut seqs: Vec<u64> = third.attach(&keys, 3_000).unwrap().into_iter().map(|(_, g)| g.seq).collect();
        seqs.sort();
        assert_eq!(seqs, vec![1, 2], "both are kept once attached");
    }

    /// What does not read is let go, never a crash; a kept shape of
    /// another version is read as none and left for its own hub.
    #[test]
    fn kept_claims_that_do_not_read_are_let_go_and_other_versions_left_alone() {
        let (dir, keys) = keys_in("garbled");
        keys.save_board_claims(b"not json").unwrap();
        assert!(BoardHub::default().attach(&keys, 0).unwrap().is_empty());
        assert!(!keys.board_claims_kept(), "garbled: let go");

        // Sealed under another binding (moved from another row): let go.
        let raw = rusqlite::Connection::open(dir.0.join("keys.db")).unwrap();
        raw.execute("INSERT INTO meta (name, value) VALUES ('board_claims', x'5041453100')", []).unwrap();
        assert!(keys.load_board_claims().unwrap().is_none());
        assert!(!keys.board_claims_kept(), "does not open: let go");

        let later = br#"{"version":2,"claims":{"thr_01JD0000000000000000000011":[{"seq":"1"}]}}"#;
        keys.save_board_claims(later).unwrap();
        assert!(BoardHub::default().attach(&keys, 0).unwrap().is_empty(), "another version: none read back");
        assert_eq!(keys.load_board_claims().unwrap().unwrap().as_slice(), later.as_slice(), "left as it is");

        // Our version, with a field the wire may add later and no path:
        // still read back.
        keys.save_board_claims(br#"{"version":1,"claims":[{"thread":"thr_01JD0000000000000000000011","seq":4,"epoch":3,"token":"t","until":50000,"later":true}]}"#).unwrap();
        let back = BoardHub::default().attach(&keys, 0).unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!((back[0].1.seq, back[0].1.epoch, back[0].1.path.as_str()), (4, 3, ""));
    }

    /// The held claim is filled in for a fenced command: whole when no
    /// token is named, its epoch alone when the held token is named
    /// without one, and nothing when another token is named.
    #[test]
    fn a_held_claim_is_filled_in_and_its_epoch_only_beside_its_own_token() {
        let held = grant(9, 4, "held", 50_000);
        let fill = |args: Value| {
            let mut args = args;
            fill_claim(args.as_object_mut().unwrap(), &held);
            args
        };
        // Nothing named, or an empty or null spelling: both filled in.
        for args in [json!({ "seq": 9 }), json!({ "seq": 9, "claim": "" }), json!({ "seq": 9, "token": null }), json!({ "seq": 9, "claim": null, "token": "" })] {
            assert_eq!(fill(args.clone()), json!({ "seq": 9, "claim": "held", "epoch": 4 }), "{args}");
        }
        // The held token named, by either spelling, without an epoch.
        assert_eq!(fill(json!({ "seq": 9, "claim": "held" })), json!({ "seq": 9, "claim": "held", "epoch": 4 }));
        assert_eq!(fill(json!({ "seq": 9, "token": "held", "epoch": null })), json!({ "seq": 9, "token": "held", "epoch": 4 }));
        assert_eq!(fill(json!({ "seq": 9, "token": "held", "claim": "" })), json!({ "seq": 9, "token": "held", "epoch": 4 }), "the empty spelling is dropped");
        // An epoch named is the caller's own.
        assert_eq!(fill(json!({ "seq": 9, "claim": "held", "epoch": 3 })), json!({ "seq": 9, "claim": "held", "epoch": 3 }));
        // Another token: never given the held epoch.
        assert_eq!(fill(json!({ "seq": 9, "claim": "other" })), json!({ "seq": 9, "claim": "other" }));
        assert_eq!(fill(json!({ "seq": 9, "token": "other" })), json!({ "seq": 9, "token": "other" }));
    }

    /// `claim_lost` lets go of the held claim only when it was the token
    /// and epoch sent: an old token leaves a newer claim held.
    #[test]
    fn a_lost_claim_is_let_go_only_when_it_was_the_one_held() {
        let (_dir, keys) = keys_in("lost");
        let a = ThreadId::parse("thr_01JD0000000000000000000011").unwrap();
        let hub = BoardHub::default();
        hub.attach(&keys, 0).unwrap();
        hub.keep(&a, grant(5, 2, "newer", 50_000), 0);
        hub.drop_lost(&a, 5, Some(("older", 1)), 1_000);
        hub.drop_lost(&a, 5, None, 1_000);
        assert_eq!(hub.held(&a, 5, 1_000).unwrap().token, "newer", "an old token's refusal leaves the newer claim");
        // Another token at the held epoch (a typo, say): the token alone
        // differs, and the claim is still held.
        hub.drop_lost(&a, 5, Some(("older", 2)), 1_000);
        assert_eq!(hub.held(&a, 5, 1_000).unwrap().token, "newer", "another token at the held epoch leaves the claim");
        assert!(keys.board_claims_kept());
        hub.drop_lost(&a, 5, Some(("newer", 2)), 1_000);
        assert!(hub.held(&a, 5, 1_000).is_none());
        assert!(!keys.board_claims_kept());
    }

    /// A stale `claim_lost` never drops a newer epoch: the held token sent
    /// beside another epoch (an old one, or one the caller got wrong) is
    /// refused by the record though the claim is live, and leaves it held.
    #[test]
    fn a_stale_epochs_claim_lost_leaves_the_newer_epoch_held() {
        let (_dir, keys) = keys_in("stale-epoch");
        let a = ThreadId::parse("thr_01JD0000000000000000000011").unwrap();
        let hub = BoardHub::default();
        hub.attach(&keys, 0).unwrap();
        hub.keep(&a, grant(5, 3, "held", 50_000), 0);
        // 2^32 + 3 is 3 once cut to 32 bits: a truncating guard would drop it.
        for stale in [0, 2, 4, u64::from(u32::MAX) + 4] {
            hub.drop_lost(&a, 5, Some(("held", stale)), 1_000);
            let kept = hub.held(&a, 5, 1_000).unwrap_or_else(|| panic!("epoch {stale} dropped the claim at epoch 3"));
            assert_eq!((kept.epoch, kept.token.as_str()), (3, "held"), "epoch {stale}");
        }
        assert!(keys.board_claims_kept(), "still kept in keys.db");
        // Another token at the held epoch: the token alone differs.
        hub.drop_lost(&a, 5, Some(("not-held", 3)), 1_000);
        assert_eq!(hub.held(&a, 5, 1_000).map(|g| g.token), Some("held".to_owned()), "another token at epoch 3 dropped the claim");
        // Another thread's loss never touches it either.
        let b = ThreadId::parse("thr_01JD0000000000000000000012").unwrap();
        hub.drop_lost(&b, 5, Some(("held", 3)), 1_000);
        assert!(hub.held(&a, 5, 1_000).is_some());
        // Its own token and epoch: let go.
        hub.drop_lost(&a, 5, Some(("held", 3)), 1_000);
        assert!(hub.held(&a, 5, 1_000).is_none());
        assert!(!keys.board_claims_kept());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_waiting_claimer_never_holds_up_one_of_another_filter() {
        let hub = Arc::new(BoardHub::default());
        let (_tx, rx) = tokio::sync::watch::channel(0u64);
        let nothing = || Rejected::Board { reason: BoardReason::NothingReady, message: "nothing".into(), next: vec![], retry_after: None };
        let p = ProjectId::parse("prj_01JD0000000000000000000011").unwrap();
        let ask = |label: &str| BoardTaskClaim { ready: Some("*".into()), labels: vec![label.into()], wait: Some(10), ..BoardTaskClaim::default() };
        let (workhorse, reviewer) = (line_key(&p, &ask("role=workhorse")), line_key(&p, &ask("role=reviewer")));
        assert_ne!(workhorse, reviewer);
        // One waits on role=workhorse for ten seconds: nothing is ready.
        let waiting = {
            let (hub, rx) = (hub.clone(), rx.clone());
            tokio::spawn(async move {
                let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
                claim_in_line::<u32, _, _, _>(&hub, workhorse, deadline, rx, |_| async { Err(nothing()) }).await
            })
        };
        tokio::time::sleep(Duration::from_millis(300)).await;
        // A reviewer task is ready: claimed at once.
        let started = std::time::Instant::now();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let got = claim_in_line::<u32, _, _, _>(&hub, reviewer, deadline, rx.clone(), |_| async { Ok(7) }).await;
        assert_eq!(got.unwrap(), 7);
        assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
        // Even the same filter is never held up by a waiter's wait: only by its try.
        let same = line_key(&p, &ask("role=workhorse"));
        let started = std::time::Instant::now();
        let got = claim_in_line::<u32, _, _, _>(&hub, same, deadline, rx, |_| async { Ok(8) }).await;
        assert_eq!(got.unwrap(), 8);
        assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
        assert!(!waiting.is_finished(), "the first still waits");
        waiting.abort();
    }

    #[test]
    fn a_threads_message_keeps_what_the_cli_prints_and_a_tombstone() {
        let post = |deleted: bool, revision: u32| {
            json!({
                "id": "bpo_x", "seq": 7, "channel": "bch_x", "project": "prj_x", "path": "dev/hub", "root_seq": 3,
                "by": { "kind": "thread", "thread": "thr_x" }, "handle": "worker-1", "hue": 4, "kind": "message",
                "body": "Done", "data": { "kept": null }, "task": { "state": "open", "claim": null },
                "replies": 0, "revision": revision, "deleted": deleted, "edited_at": null, "at": 1, "rev": 9, "created_rev": 8,
            })
        };
        let mut view = json!({ "project": "prj_x", "channel": { "path": "dev/hub" }, "root": post(false, 0), "posts": [post(true, 2)], "cursor": 7 });
        lean_for_a_thread(&mut view, false);
        assert_eq!(
            view["root"],
            json!({
                "id": "bpo_x", "seq": 7, "path": "dev/hub", "root_seq": 3, "by": { "kind": "thread", "thread": "thr_x" }, "handle": "worker-1",
                "kind": "message", "body": "Done", "data": { "kept": null }, "task": { "state": "open" }, "replies": 0, "at": 1,
            })
        );
        // A tombstone and an edit still say so.
        assert_eq!((view["posts"][0]["deleted"].clone(), view["posts"][0]["revision"].clone()), (json!(true), json!(2)));
        // A reply poll gives no root; a stream's messages keep their channel.
        lean_for_a_thread(&mut view, true);
        assert!(view.get("root").is_none() && view["cursor"] == 7);
        let mut stream = json!({ "project": "prj_x", "posts": [post(false, 0)] });
        lean_for_a_thread(&mut stream, false);
        assert_eq!(stream["posts"][0]["channel"], "bch_x");
    }

    #[test]
    fn task_states_read_as_typed() {
        assert_eq!(states_of(Some("open")).unwrap().len(), 4);
        assert_eq!(states_of(Some("all")).unwrap().len(), 7);
        assert_eq!(states_of(Some("ready|claimed")).unwrap(), vec![TaskState::Ready, TaskState::Claimed]);
        assert!(states_of(Some("done")).is_err());
    }

    #[test]
    fn each_sandbox_jobs_provider_is_told_its_threads_running() {
        let mut ids = pill_proto::IdGen::new();
        let (a, b): (pill_proto::SandboxProviderId, pill_proto::SandboxProviderId) = (ids.id(1), ids.id(2));
        let mut status = json!({ "running": 4, "providers": [{ "id": a.as_str(), "running": 3 }, { "id": b.as_str(), "running": 1 }, { "running": 0 }] });
        let counts = HashMap::from([(a.clone(), crate::sandbox_links::ThreadVms { live: 90, sleeping: 4, running: 83 })]);
        annotate_threads_running(&mut status, &counts);
        assert_eq!(status["providers"][0]["threads_running"], 83, "running now, never all those live");
        assert_eq!(status["providers"][0]["running"], 3, "its jobs kept as they were");
        assert_eq!(status["providers"][1]["threads_running"], 0, "none running there: zero, never absent");
        assert_eq!(status["providers"][2]["threads_running"], 0);
        assert!(status.get("threads_running").is_none(), "per provider only");
        // A status with no providers is left alone.
        let mut bare = json!({ "running": 0 });
        annotate_threads_running(&mut bare, &counts);
        assert_eq!(bare, json!({ "running": 0 }));
    }

    /// UX-53/UX-54: a read bounded to one deliverable or one pin's subject
    /// goes on the fast readers, whole revisions at their cap of 10 or
    /// under among them; a list, whole revisions past it, a batch of pins,
    /// arguments it cannot tell bounded and every other read do not.
    #[test]
    fn only_a_bounded_deliverables_read_goes_on_the_fast_readers() {
        let one = json!({ "deliverable": "dlv_01JD0000000000000000000001" });
        for (name, args, fast) in [
            ("deliverables.get", one.clone(), true),
            ("deliverables.get", Value::Null, true),
            ("deliverables.notes", json!({ "deliverable": "dlv_01JD0000000000000000000001", "limit": 100, "status": "open" }), true),
            ("deliverables.revisions", one.clone(), true),
            ("deliverables.revisions", json!({ "deliverable": "dlv_01JD0000000000000000000001", "limit": 100, "include_inline_patch": false }), true),
            ("deliverables.revisions", json!({ "deliverable": "dlv_01JD0000000000000000000001", "include_inline_patch": null }), true),
            // Whole revisions: on the fast readers at their cap or under it.
            ("deliverables.revisions", json!({ "deliverable": "dlv_01JD0000000000000000000001", "limit": 10, "include_inline_patch": true }), true),
            ("deliverables.revisions", json!({ "deliverable": "dlv_01JD0000000000000000000001", "limit": 2, "include_inline_patch": true }), true),
            ("deliverables.revisions", json!({ "deliverable": "dlv_01JD0000000000000000000001", "limit": 0, "include_inline_patch": true }), true),
            // Past the cap, left out (50, refused) or not a whole number.
            ("deliverables.revisions", json!({ "deliverable": "dlv_01JD0000000000000000000001", "limit": 11, "include_inline_patch": true }), false),
            ("deliverables.revisions", json!({ "deliverable": "dlv_01JD0000000000000000000001", "include_inline_patch": true }), false),
            ("deliverables.revisions", json!({ "deliverable": "dlv_01JD0000000000000000000001", "limit": null, "include_inline_patch": true }), false),
            ("deliverables.revisions", json!({ "deliverable": "dlv_01JD0000000000000000000001", "limit": -1, "include_inline_patch": true }), false),
            ("deliverables.revisions", json!({ "deliverable": "dlv_01JD0000000000000000000001", "limit": 2.5, "include_inline_patch": true }), false),
            ("deliverables.revisions", json!({ "deliverable": "dlv_01JD0000000000000000000001", "limit": "10", "include_inline_patch": true }), false),
            ("deliverables.revisions", json!({ "deliverable": "dlv_01JD0000000000000000000001", "include_inline_patch": "yes" }), false),
            ("deliverables.revisions", json!({ "deliverable": "dlv_01JD0000000000000000000001", "limit": 10, "include_inline_patch": "yes" }), false),
            ("deliverables.pins", json!({ "notice": "ntc_01JD0000000000000000000001" }), true),
            ("deliverables.pins", json!({ "ask": "ask_01JD0000000000000000000001" }), true),
            ("deliverables.pins", json!({ "ask": "ask_01JD0000000000000000000001", "notice": null, "notices": [], "asks": [] }), true),
            ("deliverables.pins", json!({ "notice": "ntc_01JD0000000000000000000001", "ask": "ask_01JD0000000000000000000001" }), false),
            ("deliverables.pins", json!({ "notice": "ntc_01JD0000000000000000000001", "notices": ["ntc_01JD0000000000000000000002"] }), false),
            ("deliverables.pins", json!({ "asks": ["ask_01JD0000000000000000000001"] }), false),
            ("deliverables.pins", json!({ "notice": "ntc_01JD0000000000000000000001", "asks": "ask_01JD0000000000000000000001" }), false),
            ("deliverables.pins", json!({}), false),
            ("deliverables.pins", Value::Null, false),
            ("deliverables.list", json!({}), false),
            ("deliverables.list", json!({ "limit": 1 }), false),
            ("board.read", one, false),
        ] {
            assert_eq!(deliverables_read_uses_fast_pool(name, &args), fast, "{name} {args}");
        }
    }

    /// UX-53/UX-54: with every shared reader held by a long read and more
    /// waiting behind them, a person's read of one deliverable (its head,
    /// notes, revisions, Compare's whole revisions at their cap) and of one
    /// notice's pins is answered at once
    /// through `board::read`, while `deliverables.list` waits its turn.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn one_deliverables_reads_are_answered_while_every_shared_reader_is_held() {
        use pill_proto::{Command, Envelope};
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::time::Instant;

        let dir = std::env::temp_dir().join(format!("pill-hub-deliverables-fast-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(64), tx.clone()).unwrap();
        let record = Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let me = Actor::Member { member: owner };
        let project = match record.apply(Envelope::new("fast-project", me.clone(), Command::ProjectCreate(serde_json::from_value(json!({ "name": "Docs" })).unwrap()))).await.unwrap().output {
            pill_proto::Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let register = json!({ "project": project, "name": "Plan", "media_type": "application/pdf", "source": { "kind": "provider", "provider": "docs.example", "external_id": "plan-1" } });
        record.apply(Envelope::new("fast-register", me.clone(), Command::DeliverableRegister(serde_json::from_value(register).unwrap()))).await.unwrap();
        let plan = record.read(|store| Ok(store.all::<pill_proto::Deliverable>()?.into_iter().next().expect("the deliverable").id)).await.unwrap();
        let with = crate::registry::ReadWith { now: crate::now_ms(), transcripts: None, past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
        // Answered when nothing holds the readers, as the fast ones read it.
        let head = read(&record, &with, &me, "deliverables.get", json!({ "deliverable": plan })).await.unwrap();
        assert_eq!(head["deliverable"]["id"], json!(plan), "{head}");

        // Every shared reader held, and as many reads again waiting in line.
        let held = Arc::new(AtomicBool::new(true));
        let inside = Arc::new(AtomicUsize::new(0));
        let long: Vec<_> = (0..record.readers() * 2)
            .map(|_| {
                let (record, held, inside) = (record.clone(), held.clone(), inside.clone());
                tokio::spawn(async move {
                    record
                        .read(move |_| {
                            inside.fetch_add(1, Ordering::SeqCst);
                            while held.load(Ordering::SeqCst) {
                                std::thread::sleep(Duration::from_millis(5));
                            }
                            Ok(())
                        })
                        .await
                })
            })
            .collect();
        let until = Instant::now() + Duration::from_secs(5);
        // Both: the last of the reads may still be on their way into the
        // queue once every reader is held.
        while (inside.load(Ordering::SeqCst) < record.readers() || record.read_queue_depth() < record.readers()) && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(inside.load(Ordering::SeqCst), record.readers(), "every shared reader held");
        assert!(record.read_queue_depth() >= record.readers(), "and more waiting behind them");

        // A list waits behind the held reads.
        let list = tokio::time::timeout(Duration::from_millis(300), read(&record, &with, &me, "deliverables.list", json!({}))).await;
        assert!(list.is_err(), "deliverables.list waits on the shared readers");
        // One deliverable's reads, and one notice's pins, do not.
        let notice = "ntc_01JD0000000000000000000001";
        for (name, args) in [
            ("deliverables.get", json!({ "deliverable": plan })),
            ("deliverables.notes", json!({ "deliverable": plan })),
            ("deliverables.revisions", json!({ "deliverable": plan, "limit": 100 })),
            ("deliverables.pins", json!({ "notice": notice })),
        ] {
            let began = Instant::now();
            let answer = tokio::time::timeout(Duration::from_millis(1_000), read(&record, &with, &me, name, args))
                .await
                .unwrap_or_else(|_| panic!("{name} is answered while every shared reader is held"))
                .unwrap_or_else(|err| panic!("{name}: {err}"));
            assert!(answer["rev"].is_u64(), "{name}: {answer}");
            assert!(began.elapsed() < Duration::from_millis(1_000), "{name}: {:?}", began.elapsed());
        }
        assert_eq!(record.fast_read_queue_depth(), 0);
        // Compare's whole revisions, at their cap, do not wait either.
        let whole = tokio::time::timeout(Duration::from_millis(1_000), read(&record, &with, &me, "deliverables.revisions", json!({ "deliverable": plan, "limit": 10, "include_inline_patch": true })))
            .await
            .expect("whole revisions at their cap are answered while every shared reader is held")
            .expect("whole revisions at their cap");
        assert!(whole["revisions"].is_array() && whole["rev"].is_u64(), "{whole}");
        assert_eq!(record.fast_read_queue_depth(), 0);
        // Whole revisions with no `limit` (50, past the cap) stay on the
        // shared readers, where the record refuses them.
        let uncapped = tokio::time::timeout(Duration::from_millis(300), read(&record, &with, &me, "deliverables.revisions", json!({ "deliverable": plan, "include_inline_patch": true }))).await;
        assert!(uncapped.is_err(), "whole revisions past their cap wait on the shared readers");

        held.store(false, Ordering::SeqCst);
        for read in long {
            read.await.unwrap().unwrap();
        }
        drop((record, transcripts));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Hill-Climb Wave 23D: `re` stands for `thread` only under
    /// `latest_only` with no `thread` nor `threads`; any other read is as it
    /// was asked.
    #[test]
    fn re_is_the_thread_of_a_latest_only_read_that_names_no_other() {
        let asked = |args: Value| serde_json::from_value::<BoardReadArgs>(args).unwrap();
        let mut one = asked(json!({ "re": 7, "latest_only": true, "text": "x", "after": 3 }));
        assert_eq!(re_as_thread(&mut one), Some(7));
        assert_eq!(one, asked(json!({ "thread": 7, "latest_only": true, "text": "x", "after": 3 })));
        assert!(check_threads_read(&one).is_ok());
        for args in [json!({ "re": 7 }), json!({ "re": 7, "latest_only": true, "thread": 8 }), json!({ "re": 7, "latest_only": true, "threads": [8] }), json!({ "latest_only": true }), json!({ "thread": 7, "latest_only": true })] {
            let mut same = asked(args.clone());
            assert_eq!(re_as_thread(&mut same), None, "{args}");
            assert_eq!(same, asked(args));
        }
        let said = check_threads_read(&asked(json!({ "latest_only": true }))).unwrap_err();
        assert!(["`thread`", "`re`", "`threads`"].iter().all(|word| said.contains(word)), "{said}");
    }

    /// Only one board thread's unfiltered page, notices included, of at
    /// most `BOARD_READ_FAST_LIMIT` messages goes on the fast readers.
    #[test]
    fn only_one_threads_bounded_unfiltered_page_goes_on_the_fast_readers() {
        use pill_proto::BoardFilter;

        let one = BoardReadArgs { thread: Some(7), after: Some(7), ..BoardReadArgs::default() };
        assert!(board_read_is_fast(&one, pill_record::read_limit(None), true));
        assert!(board_read_is_fast(&one, BOARD_READ_FAST_LIMIT, true));
        assert!(board_read_is_fast(&BoardReadArgs { before: Some(9), ..one.clone() }, 15, true));
        assert!(!board_read_is_fast(&one, BOARD_READ_FAST_LIMIT + 1, true), "past the fast page");
        assert!(!board_read_is_fast(&one, 15, false), "notices passed over");
        assert!(!board_read_is_fast(&BoardReadArgs { latest_only: true, ..one.clone() }, 15, true), "latest_only");
        assert!(!board_read_is_fast(&BoardReadArgs { thread: None, ..one.clone() }, 15, true), "no thread");
        assert!(!board_read_is_fast(&BoardReadArgs { thread: None, channel: Some("dev/hub".into()), ..one.clone() }, 15, true), "a channel");
        assert!(!board_read_is_fast(&BoardReadArgs { thread: None, all: true, ..one.clone() }, 15, true), "the whole board");
        assert!(!board_read_is_fast(&BoardReadArgs { threads: vec![7, 8], ..one.clone() }, 15, true), "a batch");
        for filter in [
            BoardFilter { by: vec!["me".into()], ..BoardFilter::default() },
            BoardFilter { labels: vec!["kind=bug".into()], ..BoardFilter::default() },
            BoardFilter { text: Some("needle".into()), ..BoardFilter::default() },
            BoardFilter { re: Some(7), ..BoardFilter::default() },
            BoardFilter { mentions: Some("me".into()), ..BoardFilter::default() },
        ] {
            assert!(!board_read_is_fast(&BoardReadArgs { filter: filter.clone(), ..one.clone() }, 15, true), "{filter:?}");
        }
    }

    /// With every shared reader held by a long read and more waiting behind
    /// them, one board thread's unfiltered page is answered at once through
    /// `board::read`, for a member and for a thread alike (its reader, its
    /// scope and its page all on the fast readers), while a filtered read,
    /// one without notices, a page past `BOARD_READ_FAST_LIMIT`,
    /// `latest_only`, a channel's and the whole board's wait their turn.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn one_board_threads_page_is_answered_while_every_shared_reader_is_held() {
        use pill_proto::{BoardPostArgs, Command, Envelope};
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::time::Instant;

        let dir = std::env::temp_dir().join(format!("pill-hub-board-read-fast-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(64), tx.clone()).unwrap();
        let record = Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let me = Actor::Member { member: owner };
        let created = |applied: pill_proto::Applied| match applied.output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let project = created(record.apply(Envelope::new("board-fast-project", me.clone(), Command::ProjectCreate(serde_json::from_value(json!({ "name": "Work" })).unwrap()))).await.unwrap());
        let thread = created(record.apply(Envelope::new("board-fast-thread", me.clone(), Command::ThreadCreate(serde_json::from_value(json!({ "project": project, "title": "Reads" })).unwrap()))).await.unwrap());
        let agent = Actor::Thread { thread: ThreadId::parse(&thread).unwrap() };
        let post = |key: &str, body: &str, reply: Option<u64>| {
            let args = BoardPostArgs { channel: reply.is_none().then(|| "dev/hub".to_owned()), thread: reply, body: body.into(), ..BoardPostArgs::default() };
            Envelope::new(key, agent.clone(), Command::BoardPost(args))
        };
        let seq_of = |applied: pill_proto::Applied| match applied.output {
            Output::Board { board } => board.seq.expect("a seq"),
            other => panic!("{other:?}"),
        };
        let root = seq_of(record.apply(post("board-fast-root", "A plan", None)).await.unwrap());
        for (n, body) in ["One step", "A needle in it", "Another step"].into_iter().enumerate() {
            record.apply(post(&format!("board-fast-reply-{n}"), body, Some(root))).await.unwrap();
        }
        let with = crate::registry::ReadWith { now: crate::now_ms(), transcripts: None, past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
        let member_page = json!({ "project": project, "thread": root, "after": root, "view": "full" });
        let agent_page = json!({ "thread": root, "after": root, "view": "full" });
        // Answered when nothing holds the readers.
        let page = read(&record, &with, &me, "board.read", member_page.clone()).await.unwrap();
        assert_eq!(page["posts"].as_array().map(Vec::len), Some(3), "{page}");
        let found = read(&record, &with, &me, "board.read", json!({ "project": project, "thread": root, "text": "needle" })).await.unwrap();
        assert_eq!(found["posts"].as_array().map(Vec::len), Some(1), "{found}");

        // Every shared reader held, and as many reads again waiting in line.
        let held = Arc::new(AtomicBool::new(true));
        let inside = Arc::new(AtomicUsize::new(0));
        let long: Vec<_> = (0..record.readers() * 2)
            .map(|_| {
                let (record, held, inside) = (record.clone(), held.clone(), inside.clone());
                tokio::spawn(async move {
                    record
                        .read(move |_| {
                            inside.fetch_add(1, Ordering::SeqCst);
                            while held.load(Ordering::SeqCst) {
                                std::thread::sleep(Duration::from_millis(5));
                            }
                            Ok(())
                        })
                        .await
                })
            })
            .collect();
        let until = Instant::now() + Duration::from_secs(5);
        // Both: the last of the reads may still be on their way into the
        // queue once every reader is held.
        while (inside.load(Ordering::SeqCst) < record.readers() || record.read_queue_depth() < record.readers()) && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(inside.load(Ordering::SeqCst), record.readers(), "every shared reader held");
        assert!(record.read_queue_depth() >= record.readers(), "and more waiting behind them");

        // One thread's page, for a member and for a thread: at once.
        for (who, args) in [(&me, member_page.clone()), (&agent, agent_page.clone())] {
            let began = Instant::now();
            let answer = tokio::time::timeout(Duration::from_millis(1_000), read(&record, &with, who, "board.read", args))
                .await
                .unwrap_or_else(|_| panic!("{who:?}: one thread's page is answered while every shared reader is held"))
                .unwrap_or_else(|err| panic!("{who:?}: {err}"));
            assert_eq!(answer["posts"].as_array().map(Vec::len), Some(3), "{who:?}: {answer}");
            assert!(began.elapsed() < Duration::from_millis(1_000), "{who:?}: {:?}", began.elapsed());
        }
        assert_eq!(record.fast_read_queue_depth(), 0);

        // Anything that may look past one page waits on the shared readers.
        let page_with = |extra: Value| {
            let mut args = member_page.clone();
            args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            args
        };
        for (why, args) in [
            ("a filtered thread", page_with(json!({ "text": "needle" }))),
            ("a thread without notices", page_with(json!({ "notices": false }))),
            ("a page past the fast limit", page_with(json!({ "limit": BOARD_READ_FAST_LIMIT + 1 }))),
            ("the newest reply alone", page_with(json!({ "latest_only": true }))),
            ("a channel", json!({ "project": project, "channel": "dev/hub" })),
            ("the whole board", json!({ "project": project, "all": true })),
        ] {
            let waited = tokio::time::timeout(Duration::from_millis(300), read(&record, &with, &me, "board.read", args)).await;
            assert!(waited.is_err(), "{why} waits on the shared readers: {waited:?}");
        }
        let agent_filtered = tokio::time::timeout(Duration::from_millis(300), read(&record, &with, &agent, "board.read", json!({ "thread": root, "text": "needle" }))).await;
        assert!(agent_filtered.is_err(), "a thread's filtered read waits on the shared readers too");

        held.store(false, Ordering::SeqCst);
        for read in long {
            read.await.unwrap().unwrap();
        }
        drop((record, transcripts));
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// #52771: only a batch of 1 to `BOARD_READ_THREADS_MOST`
    /// threads, unfiltered, notices included, goes on the fast readers.
    #[test]
    fn only_a_small_unfiltered_batch_of_threads_goes_on_the_fast_readers() {
        use pill_proto::BoardFilter;

        let batch = |n: u64| BoardReadArgs { threads: (1..=n).collect(), ..BoardReadArgs::default() };
        for n in [1, 2, BOARD_READ_THREADS_MOST as u64] {
            assert!(board_read_threads_is_fast(&batch(n), true), "{n} threads");
            assert!(!board_read_threads_is_fast(&batch(n), false), "{n} threads, notices passed over");
        }
        assert!(!board_read_threads_is_fast(&batch(BOARD_READ_THREADS_MOST as u64 + 1), true), "past the most a read may name");
        assert!(!board_read_threads_is_fast(&BoardReadArgs::default(), true), "no threads");
        assert!(!board_read_threads_is_fast(&BoardReadArgs { thread: Some(7), ..BoardReadArgs::default() }, true), "one thread's page is not a batch");
        // `latest_only` leaves notices out unless they are asked for.
        let latest = BoardReadArgs { latest_only: true, ..batch(3) };
        assert!(!board_read_threads_is_fast(&latest, latest.notices.unwrap_or(!latest.latest_only)), "latest_only");
        let latest_noticed = BoardReadArgs { notices: Some(true), ..latest.clone() };
        assert!(board_read_threads_is_fast(&latest_noticed, latest_noticed.notices.unwrap_or(!latest_noticed.latest_only)), "latest_only with notices asked");
        for filter in [
            BoardFilter { by: vec!["me".into()], ..BoardFilter::default() },
            BoardFilter { labels: vec!["kind=bug".into()], ..BoardFilter::default() },
            BoardFilter { text: Some("needle".into()), ..BoardFilter::default() },
            BoardFilter { re: Some(7), ..BoardFilter::default() },
            BoardFilter { mentions: Some("me".into()), ..BoardFilter::default() },
        ] {
            assert!(!board_read_threads_is_fast(&BoardReadArgs { filter: filter.clone(), ..batch(2) }, true), "{filter:?}");
        }
    }

    /// #52771: with every shared reader held by a long read and more
    /// waiting behind them, a small unfiltered `threads` batch is answered
    /// at once through `board::read`, for a member and for a thread alike,
    /// while a filtered batch, one without notices and `latest_only` wait
    /// their turn. One past `BOARD_READ_THREADS_MOST` waits for nothing: it
    /// is refused at once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_small_threads_batch_is_answered_while_every_shared_reader_is_held() {
        use pill_proto::{BoardPostArgs, Command, Envelope};
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::time::Instant;

        let dir = std::env::temp_dir().join(format!("pill-hub-board-threads-fast-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(64), tx.clone()).unwrap();
        let record = Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let me = Actor::Member { member: owner };
        let created = |applied: pill_proto::Applied| match applied.output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let project = created(record.apply(Envelope::new("threads-fast-project", me.clone(), Command::ProjectCreate(serde_json::from_value(json!({ "name": "Work" })).unwrap()))).await.unwrap());
        let thread = created(record.apply(Envelope::new("threads-fast-thread", me.clone(), Command::ThreadCreate(serde_json::from_value(json!({ "project": project, "title": "Reads" })).unwrap()))).await.unwrap());
        let agent = Actor::Thread { thread: ThreadId::parse(&thread).unwrap() };
        let post = |key: &str, body: &str, reply: Option<u64>| {
            let args = BoardPostArgs { channel: reply.is_none().then(|| "dev/hub".to_owned()), thread: reply, body: body.into(), ..BoardPostArgs::default() };
            Envelope::new(key, agent.clone(), Command::BoardPost(args))
        };
        let seq_of = |applied: pill_proto::Applied| match applied.output {
            Output::Board { board } => board.seq.expect("a seq"),
            other => panic!("{other:?}"),
        };
        let mut roots = Vec::new();
        for r in 0..2 {
            // Each its own words: the same again is taken for a retry.
            let root = seq_of(record.apply(post(&format!("threads-fast-root-{r}"), &format!("Plan {r}"), None)).await.unwrap());
            for (n, body) in ["One step", "A needle in it"].into_iter().enumerate() {
                record.apply(post(&format!("threads-fast-reply-{r}-{n}"), body, Some(root))).await.unwrap();
            }
            roots.push(root);
        }
        let with = crate::registry::ReadWith { now: crate::now_ms(), transcripts: None, past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
        let member_batch = json!({ "project": project, "threads": roots, "view": "full" });
        let agent_batch = json!({ "threads": roots, "view": "full" });
        // Answered when nothing holds the readers.
        let batch = read(&record, &with, &me, "board.read", member_batch.clone()).await.unwrap();
        assert_eq!(batch["threads"].as_array().map(Vec::len), Some(2), "{batch}");

        // Every shared reader held, and as many reads again waiting in line.
        let held = Arc::new(AtomicBool::new(true));
        let inside = Arc::new(AtomicUsize::new(0));
        let long: Vec<_> = (0..record.readers() * 2)
            .map(|_| {
                let (record, held, inside) = (record.clone(), held.clone(), inside.clone());
                tokio::spawn(async move {
                    record
                        .read(move |_| {
                            inside.fetch_add(1, Ordering::SeqCst);
                            while held.load(Ordering::SeqCst) {
                                std::thread::sleep(Duration::from_millis(5));
                            }
                            Ok(())
                        })
                        .await
                })
            })
            .collect();
        let until = Instant::now() + Duration::from_secs(5);
        // Both: the last of the reads may still be on their way into the
        // queue once every reader is held.
        while (inside.load(Ordering::SeqCst) < record.readers() || record.read_queue_depth() < record.readers()) && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(inside.load(Ordering::SeqCst), record.readers(), "every shared reader held");
        assert!(record.read_queue_depth() >= record.readers(), "and more waiting behind them");

        for (who, args) in [(&me, member_batch.clone()), (&agent, agent_batch.clone())] {
            let began = Instant::now();
            let answer = tokio::time::timeout(Duration::from_millis(1_000), read(&record, &with, who, "board.read", args))
                .await
                .unwrap_or_else(|_| panic!("{who:?}: a small batch is answered while every shared reader is held"))
                .unwrap_or_else(|err| panic!("{who:?}: {err}"));
            assert_eq!(answer["threads"].as_array().map(Vec::len), Some(2), "{who:?}: {answer}");
            assert!(began.elapsed() < Duration::from_millis(1_000), "{who:?}: {:?}", began.elapsed());
        }
        assert_eq!(record.fast_read_queue_depth(), 0);

        let batch_with = |extra: Value| {
            let mut args = member_batch.clone();
            args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            args
        };
        for (why, args) in [
            ("a filtered batch", batch_with(json!({ "text": "needle" }))),
            ("a batch without notices", batch_with(json!({ "notices": false }))),
            ("the newest replies alone", batch_with(json!({ "latest_only": true }))),
        ] {
            let waited = tokio::time::timeout(Duration::from_millis(300), read(&record, &with, &me, "board.read", args)).await;
            assert!(waited.is_err(), "{why} waits on the shared readers: {waited:?}");
        }
        // One thread more than a read may name: refused at once, before any
        // read is queued.
        let too_many: Vec<u64> = (1..=BOARD_READ_THREADS_MOST as u64 + 1).collect();
        let refused = tokio::time::timeout(Duration::from_millis(1_000), read(&record, &with, &me, "board.read", json!({ "project": project, "threads": too_many }))).await.expect("refused at once");
        assert!(refused.unwrap_err().contains(&format!("reads at most {BOARD_READ_THREADS_MOST} threads")));

        held.store(false, Ordering::SeqCst);
        for read in long {
            read.await.unwrap().unwrap();
        }
        drop((record, transcripts));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A board's long poll is woken only by its own project's board: with
    /// every shared reader held (so any read it tried would wait in their
    /// queue), commits that are no board's and posts to another project's
    /// board leave its generation where it was and it reads nothing; a post
    /// to its own board moves it, and the poll reads again at once and
    /// answers with it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_boards_long_poll_wakes_for_its_own_project_alone() {
        use pill_proto::{Command, Envelope};
        use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
        use std::time::Instant;

        let dir = std::env::temp_dir().join(format!("pill-hub-board-poll-gate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(64), tx.clone()).unwrap();
        let record = Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let me = Actor::Member { member: owner };
        let made = AtomicU32::new(0);
        let apply_as = |actor: &Actor, name: &str, args: Value| {
            let id = format!("poll-gate-{}", made.fetch_add(1, Ordering::Relaxed));
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"));
            let (record, actor) = (&record, actor.clone());
            async move { record.apply(Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{why:?}")) }
        };
        let apply = |name: &str, args: Value| apply_as(&me, name, args);
        let created = |applied: pill_proto::Applied| match applied.output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let seq_of = |applied: pill_proto::Applied| match applied.output {
            Output::Board { board } => board.seq.expect("a seq"),
            other => panic!("{other:?}"),
        };
        let a = created(apply("project.create", json!({ "name": "Alpha" })).await);
        let b = created(apply("project.create", json!({ "name": "Beta" })).await);
        for project in [&a, &b] {
            apply("board.create_channel", json!({ "project": project, "path": "dev/hub" })).await;
        }
        // The board takes posts from agents alone: one in each project.
        let in_a = Actor::Thread { thread: ThreadId::parse(&created(apply("thread.create", json!({ "project": a, "title": "Alpha's agent" })).await)).unwrap() };
        let in_b = Actor::Thread { thread: ThreadId::parse(&created(apply("thread.create", json!({ "project": b, "title": "Beta's agent" })).await)).unwrap() };
        let root = seq_of(apply_as(&in_a, "board.post", json!({ "project": a, "channel": "dev/hub", "body": "The plan" })).await);
        let project_a = ProjectId::parse(&a).unwrap();

        // Parked on Alpha's channel, past its newest message: nothing yet.
        let poll = {
            let (record, me, a) = (record.clone(), me.clone(), a.clone());
            tokio::spawn(async move {
                let with = crate::registry::ReadWith { now: crate::now_ms(), transcripts: None, past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
                read(&record, &with, &me, "board.read", json!({ "project": a, "channel": "dev/hub", "after": root, "wait": 5 })).await
            })
        };
        // Its first read done and waiting (nothing queued on any reader).
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!poll.is_finished(), "nothing to answer yet");

        // Every shared reader held, none waiting: a read the poll tries now
        // waits in their queue, where it is seen.
        let held = Arc::new(AtomicBool::new(true));
        let inside = Arc::new(AtomicUsize::new(0));
        let long: Vec<_> = (0..record.readers())
            .map(|_| {
                let (record, held, inside) = (record.clone(), held.clone(), inside.clone());
                tokio::spawn(async move {
                    record
                        .read(move |_| {
                            inside.fetch_add(1, Ordering::SeqCst);
                            while held.load(Ordering::SeqCst) {
                                std::thread::sleep(Duration::from_millis(5));
                            }
                            Ok(())
                        })
                        .await
                })
            })
            .collect();
        let until = Instant::now() + Duration::from_secs(5);
        while inside.load(Ordering::SeqCst) < record.readers() && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(inside.load(Ordering::SeqCst), record.readers(), "every shared reader held");
        assert_eq!(record.read_queue_depth(), 0, "and none waiting");

        // No board's commits, and Beta's board: Alpha's generation stays,
        // and the poll reads nothing.
        let gen = record.board_gen(&project_a);
        apply("thread.create", json!({ "project": a, "title": "Builds" })).await;
        apply("project.create", json!({ "name": "Gamma" })).await;
        for n in 0..3 {
            apply_as(&in_b, "board.post", json!({ "project": b, "channel": "dev/hub", "body": format!("Beta's news {n}") })).await;
        }
        record.tick();
        record.maintain(|_| Ok(())).await.unwrap();
        tokio::time::sleep(Duration::from_millis(700)).await;
        assert_eq!(record.board_gen(&project_a), gen, "no commit moved Alpha's board");
        assert_eq!(record.read_queue_depth(), 0, "the poll read nothing on commits that are not its board's");
        assert!(!poll.is_finished());

        // Alpha's board: its generation moves, and the poll reads at once.
        let posted = Instant::now();
        apply_as(&in_a, "board.post", json!({ "project": a, "channel": "dev/hub", "body": "Alpha's news" })).await;
        assert_ne!(record.board_gen(&project_a), gen, "Alpha's post moved its board");
        let until = Instant::now() + Duration::from_secs(1);
        while record.read_queue_depth() == 0 && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(record.read_queue_depth(), 1, "the poll reads again within a second of Alpha's post: {:?}", posted.elapsed());
        held.store(false, Ordering::SeqCst);
        for read in long {
            read.await.unwrap().unwrap();
        }
        let answer = tokio::time::timeout(Duration::from_secs(2), poll).await.expect("answered once read").unwrap().unwrap();
        assert!(answer.to_string().contains("Alpha's news"), "{answer}");
        assert!(!answer.to_string().contains("Beta's news"), "{answer}");
        drop((record, transcripts));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A caller's `deliverables.*` read refused for its arguments says where
    /// in them, what was sent cut and made plain, and what it may be whole.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_deliverables_read_refused_is_said_short_and_plain() {
        let dir = std::env::temp_dir().join(format!("pill-hub-board-deliverables-refused-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(64), tx.clone()).unwrap();
        let record = Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let me = Actor::Member { member: owner };
        for sent in ["x".repeat(100_000), "`\n\u{1b}\u{2028}".repeat(1_000)] {
            for name in ["deliverables.get", "deliverables.revisions", "deliverables.notes"] {
                let why = answer_deliverables(&record, &me, name, json!({ "deliverable": sent })).await.unwrap_err();
                assert!(why.contains(&format!("the arguments of `{name}`: deliverable: expected an id starting with `del_`, got `")), "{why}");
                assert!(why.chars().count() < 400 && !why.contains(['\n', '\u{1b}', '\u{2028}']), "{why}");
            }
            let why = answer_deliverables(&record, &me, "deliverables.list", json!({ "kind": sent })).await.unwrap_err();
            assert!(why.contains("the arguments of `deliverables.list`: kind: unknown variant `") && why.contains("…`, expected one of `") && why.ends_with('`'), "{why}");
        }
        let read = answer_deliverables(&record, &me, "deliverables.list", Value::Null).await.unwrap();
        assert_eq!(read["deliverables"], json!([]));
        drop((record, transcripts));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod thread_job_tests {
    //! #29213: a project's thread's `sandboxes_list(list: "live")` names
    //! each of its project's sandboxes by the job it may read that runs
    //! there (the hub's ledger) or made and kept it (the record), its
    //! command redacted; never a job of another project, a contact's
    //! conversation, or one the record no longer has, nor a destroyed kept
    //! sandbox, a thread's own sandbox, or one the provider does not list.

    use super::*;
    use pill_proto::{Command, Envelope};

    const PROVIDER: &str = "sbx_01JD0000000000000000000001";

    struct World {
        dir: std::path::PathBuf,
        record: Record,
        _transcripts: crate::transcripts::Transcripts,
        me: Actor,
        made: u32,
    }

    impl World {
        fn start(name: &str) -> World {
            let dir = std::env::temp_dir().join(format!("pill-hub-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
            let path = dir.join("record.db");
            let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
            let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(64), tx.clone()).unwrap();
            let record = Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
            World { dir, record, _transcripts: transcripts, me: Actor::Member { member: owner }, made: 0 }
        }

        async fn member(&mut self, name: &str, args: Value) -> String {
            self.made += 1;
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            let applied = self.record.apply(Envelope::new(format!("jobs-{}", self.made), self.me.clone(), command)).await.unwrap_or_else(|why| panic!("{name} was refused: {why:?}"));
            match applied.output {
                pill_proto::Output::Created { row } => row.id,
                _ => String::new(),
            }
        }

        /// A job of `thread` running `command`.
        async fn job(&mut self, thread: &str, command: &str) -> String {
            let job = self.member("job.start", json!({ "thread": thread, "command": command })).await;
            assert!(job.starts_with("job_"), "a job was made: {job}");
            job
        }

        fn raw(&self) -> rusqlite::Connection {
            let raw = rusqlite::Connection::open(self.dir.join("record.db")).unwrap();
            raw.busy_timeout(Duration::from_secs(10)).unwrap();
            raw
        }

        /// As the hub keeps a job that made and kept `sandbox` at the
        /// provider: `sandbox.keep`, its placement, and the sandbox's id.
        fn kept(&self, job: &str, sandbox: &str, destroyed: bool) {
            let changed = self
                .raw()
                .execute(
                    "UPDATE r_job SET body = json_set(body, '$.sandbox', json(?2), '$.placement', json(?3), '$.sandbox_id', ?4, '$.sandbox_destroyed', json(?5)) WHERE id = ?1",
                    rusqlite::params![
                        job,
                        json!({ "provider": PROVIDER, "keep": true }).to_string(),
                        json!({ "provider": PROVIDER, "reason": "pinned" }).to_string(),
                        sandbox,
                        if destroyed { "true" } else { "false" },
                    ],
                )
                .unwrap();
            assert_eq!(changed, 1, "{job} is kept");
        }

        /// Tags `thread` a contact's own conversation (the Assistant talking
        /// with someone not of the owner's tier), as `reads`'s tests do.
        fn contacts(&self, thread: &str) {
            let tag = json!({ "session_context": "message_assistant", "contact_id": "ctc_01JD0000000000000000000009", "contact_name": "Dana", "contact_tier": "trusted", "line": "iMessage" });
            let changed = self.raw().execute("UPDATE r_thread SET body = json_set(body, '$.assistant', json(?2)) WHERE id = ?1", rusqlite::params![thread, tag.to_string()]).unwrap();
            assert_eq!(changed, 1, "{thread} is tagged");
        }

        fn finish(self) {
            let dir = self.dir.clone();
            drop(self);
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_thread_is_told_the_jobs_of_its_projects_sandboxes_it_may_read_and_no_other() {
        let mut w = World::start("thread-job-candidates");
        let launch = w.member("project.create", json!({ "name": "Spring launch" })).await;
        let books = w.member("project.create", json!({ "name": "Client books" })).await;
        let me = w.member("thread.create", json!({ "project": launch, "title": "Release" })).await;
        let peer = w.member("thread.create", json!({ "project": launch, "title": "Build" })).await;
        let theirs = w.member("thread.create", json!({ "project": books, "title": "Ledger" })).await;
        // Of its own project, but a contact's conversation: held from work.
        let dana = w.member("thread.create", json!({ "project": launch, "title": "Dana's questions" })).await;
        w.contacts(&dana);

        let running = w.job(&peer, "git clone https://bot:hunter2@github.com/acme/site && cargo test").await;
        let kept = w.job(&me, "cargo build --release").await;
        w.kept(&kept, "bx_kept", false);
        let destroyed = w.job(&me, "make destroyed").await;
        w.kept(&destroyed, "bx_destroyed", true);
        let other = w.job(&theirs, "./deploy-books.sh").await;
        let contact_running = w.job(&dana, "./dana-private-figures.sh").await;
        let contact_kept = w.job(&dana, "./dana-kept-report.sh").await;
        w.kept(&contact_kept, "bx_contact_kept", false);
        let owned = w.job(&me, "on its own sandbox").await;
        let unlisted = w.job(&peer, "never listed").await;

        let lease = |sandbox: &str, job: &str| crate::sandboxes::Leased { provider: PROVIDER.into(), sandbox: sandbox.into(), job: job.into(), doomed: false, kept: false };
        let ledger = vec![
            lease("bx_vas8p4y5", &running),
            lease("bx_theirs", &other),
            lease("bx_contact", &contact_running),
            lease("bx_orphan", "job_01JD0000000000000000000099"),
            lease("bx_own", &owned),
            lease("bx_unlisted", &unlisted),
            lease("bx_elsewhere", &running),
        ];
        let item = |id: &str, project: &str| json!({ "id": id, "project": project });
        let items = vec![
            item("bx_vas8p4y5", &launch),
            item("bx_kept", &launch),
            item("bx_destroyed", &launch),
            item("bx_theirs", &launch),
            item("bx_contact", &launch),
            item("bx_contact_kept", &launch),
            item("bx_orphan", &launch),
            item("bx_own", &launch),
            // Listed under another project: never looked up as kept.
            item("bx_elsewhere", &books),
        ];
        let own: HashSet<String> = ["bx_own".to_owned()].into();
        let labels = vec!["Spring launch".to_owned(), launch.clone()];
        let (leased, mut unleased) = thread_job_candidates(ledger, &items, &own, &labels);
        unleased.sort();
        let mut ledgered: Vec<&str> = leased.iter().map(|l| l.sandbox.as_str()).collect();
        ledgered.sort_unstable();
        assert_eq!(ledgered, ["bx_contact", "bx_elsewhere", "bx_orphan", "bx_theirs", "bx_vas8p4y5"], "listed, never its own");
        assert_eq!(unleased, ["bx_contact_kept", "bx_destroyed", "bx_kept"], "its project's listed sandboxes the ledger names no job in");

        let provider = pill_proto::SandboxProviderId::parse(PROVIDER).unwrap();
        let caller = ThreadId::parse(&me).unwrap();
        let project: ProjectId = launch.parse().unwrap();
        let jobs = w
            .record
            .read(move |store| {
                let mut leased = leased;
                leased.extend(kept_leases(store, &provider, unleased)?);
                agent_jobs(store, &caller, &project, leased)
            })
            .await
            .unwrap();

        let by: HashMap<&str, &crate::sandboxes::BoundJob> = jobs.iter().map(|j| (j.sandbox.as_str(), j)).collect();
        let bound = by.get("bx_vas8p4y5").expect("a peer's running job, from the ledger");
        assert_eq!(bound.job, running);
        let name = bound.job_name.as_deref().expect("its command, in a few words");
        assert!(name.contains("cargo test") && !name.contains("hunter2"), "redacted: {name}");
        assert_eq!(by.get("bx_kept").map(|j| j.job.as_str()), Some(kept.as_str()), "a kept sandbox, from the record");
        // Another project's job, a contact's (running or kept), a job the
        // record no longer has, a destroyed kept sandbox, the thread's own:
        // never named. One the provider lists under another project, of a
        // peer's job, is bound but never on this thread's page (below).
        let mut named: Vec<&str> = by.keys().copied().collect();
        named.sort_unstable();
        assert_eq!(named, ["bx_elsewhere", "bx_kept", "bx_vas8p4y5"], "{jobs:?}");

        // As the list says it: found by its job's id; nothing else told.
        let asked = |q: Option<&str>| pill_proto::reads::SandboxesList { provider: None, list: pill_proto::reads::SandboxList::Live, q: q.map(str::to_owned), project: None, thread: None, page: 1, per_page: None };
        let items = crate::sandboxes::of_project(items, &labels);
        let page = crate::sandboxes::thread_page(items.clone(), &jobs, &HashSet::new(), &asked(None), false);
        assert!(page["items"].as_array().unwrap().iter().all(|i| i["id"] != "bx_elsewhere"), "another project's listing is never on the page: {page}");
        let said = page.to_string();
        for leak in [&other, &contact_running, &contact_kept, &owned, &destroyed, &dana] {
            assert!(!said.contains(leak.as_str()), "{leak} told: {said}");
        }
        for leak in ["deploy-books", "dana-private-figures", "dana-kept-report", "Dana's questions", "hunter2"] {
            assert!(!said.contains(leak), "{leak} told: {said}");
        }
        let found = crate::sandboxes::thread_page(items.clone(), &jobs, &HashSet::new(), &asked(Some(&running)), false);
        assert_eq!((found["total"].as_u64(), found["items"][0]["id"].as_str(), found["items"][0]["kind"].as_str()), (Some(1), Some("bx_vas8p4y5"), Some("job")), "{found}");
        for hidden in [&contact_running, &contact_kept] {
            assert_eq!(crate::sandboxes::thread_page(items.clone(), &jobs, &HashSet::new(), &asked(Some(hidden)), false)["total"].as_u64(), Some(0), "never found by a contact's job");
        }
        w.finish();
    }
}
