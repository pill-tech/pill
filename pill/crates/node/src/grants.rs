//! A harness's own account, as the hub grants it.
//!
//! Claude Code, Codex, Antigravity and Muse Code run on one account each,
//! straight against their providers through their own clients. The hub
//! keeps the account and renews it (for Muse Code, mints the API key that
//! is all a node is granted of it); before a turn on it, and again before what it
//! sent lapses, it sends the node a grant ([`HarnessGrant`]): the files the
//! harness reads its sign-in from. They are written here in the harness's
//! home inside the node's folder, whole and at once (beside first, then
//! moved into place), for this person alone (0600).
//!
//! A sign-in the harness already had on this machine is never touched until
//! a grant arrives. The first grant keeps aside what it writes over (the
//! whole file, or for Claude Code only its `claudeAiOauth`, so the MCP
//! sign-ins beside it stay the harness's own), and a grant `revoked` puts it
//! back. A grant older than the one written last is not written, and a
//! file that already holds what a grant would write is left as it is.
//!
//! How a run is signed in ([`RunAuth`]: its own account, or through the
//! gateway) is the run's own, never the node's: each turn says it
//! ([`take_turn`] gives it back), the node keeps it on the thread's row
//! (`threads.run_auth`) or the system job's [`crate::node::Ephemeral`], and
//! everything written or set for a run follows it ([`crate::settings`]).
//! Two turns of one harness on different modes at once never change each
//! other's (B126).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use pill_proto::wire::{GrantWrite, HarnessGrant, Settings, TurnAuth, TurnGrant, is_leased_account};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::antigravity_ccpa_proxy;
use crate::harness_tools::Paths;

/// The folder in the node's folder the grants' notes are kept in.
const GRANTS: &str = "grants";
/// Where an earlier node kept one mode per harness for every run (B126):
/// read once to fill in threads that have none ([`retire_modes`]), then
/// put aside.
const MODES: &str = "modes.json";
const MODES_RETIRED: &str = "modes.json.retired";

/// How one run of a harness is signed in: on its own account, or through
/// the gateway (an API provider, or pill-router). The run's own: a
/// thread's is kept on its row, a system job's on its job, and nothing of
/// the node's says it for every run of a harness.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RunAuth {
    Account,
    #[default]
    Api,
}

impl RunAuth {
    /// The mode a turn's auth names: its own account for `Account`, the
    /// gateway for `Api` and for none (an older hub says nothing).
    pub fn of(auth: Option<&TurnAuth>) -> RunAuth {
        match auth {
            Some(TurnAuth::Account { .. }) => RunAuth::Account,
            Some(TurnAuth::Api) | None => RunAuth::Api,
        }
    }

    /// As it is stored (`threads.run_auth`) and names a mode's home.
    pub fn as_str(self) -> &'static str {
        match self {
            RunAuth::Account => "account",
            RunAuth::Api => "api",
        }
    }

    /// As stored; anything else is not known.
    pub fn parse(text: &str) -> Option<RunAuth> {
        match text {
            "account" => Some(RunAuth::Account),
            "api" => Some(RunAuth::Api),
            _ => None,
        }
    }
}

/// One write at a time.
static WRITING: Mutex<()> = Mutex::new(());

/// Runs `f` as one of the grants' writes: none of them lands while it runs
/// (Muse's login carried back from a clean config root, compared and
/// replaced in one step against a grant written meanwhile).
pub(crate) fn with_write_lock<T>(f: impl FnOnce() -> T) -> T {
    let _one = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    f()
}

/// The grants' write lock held by a thread of its own till what this gives
/// is dropped, or `most` is over: how a test tells what waits on it where.
#[cfg(test)]
pub(crate) fn write_lock_held_elsewhere(most: Duration) -> std::sync::mpsc::Sender<()> {
    let (release, released) = std::sync::mpsc::channel::<()>();
    let (holds, held) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        with_write_lock(|| {
            let _ = holds.send(());
            let _ = released.recv_timeout(most);
        });
    });
    held.recv().unwrap();
    release
}

/// Tells apart the files [`write_private`] writes beside their targets, so
/// two writes in the same millisecond never meet on one name.
static BESIDE: AtomicU64 = AtomicU64::new(0);

/// Numbers what may race a grant's write, in the order the node took it
/// ([`next_order_epoch`]): a sandbox server's turn's start as it is put on
/// its thread's line (`crate::drive::take`; a desktop node's turns are not
/// numbered, so nothing holds them back), a grant taken back as it is
/// carried out, a sandbox's sign-ins taken back as it goes to sleep. Only
/// ever compared.
static ORDER_EPOCH: AtomicU64 = AtomicU64::new(0);

/// The next number of [`ORDER_EPOCH`]: above every one given before.
pub fn next_order_epoch() -> u64 {
    ORDER_EPOCH.fetch_add(1, Ordering::AcqRel) + 1
}

/// What holds a grant back from being written in one node's folder
/// (`paths.data`) (#11486 R1). Kept in [`FENCES`], under its own lock;
/// every grant's write, take-back and check of it is done under [`WRITING`]
/// too, so each is one step with what it checks. Only [`begin_session`]
/// changes it without [`WRITING`]: it clears [`Fence::sleep_revoked`]
/// alone (never on the runtime's threads waiting on a write).
#[derive(Debug, Default)]
struct Fence {
    /// When each harness's grant (by [`pill_proto::api::harness_id`]) was
    /// last taken back: a turn put on its line before then never writes
    /// its own, held there or not. Never forgotten, a session's end
    /// included.
    revoked_at: BTreeMap<String, u64>,
    /// A sandbox's sign-ins were all taken back as it goes to sleep
    /// ([`fence_sandbox_sleep`]): no grant is written until the hub
    /// welcomes the node on a new connection ([`begin_session`]).
    sleep_revoked: bool,
    /// When they were: a turn put on its line before then never writes
    /// its grant, on any harness, whatever connection it runs on after.
    sleep_revoked_at: u64,
    /// The harnesses (by their notes' names) whose take-back ended with a
    /// file still the grant's, till it is put back or a grant is written:
    /// known here though the note could not be written to say so
    /// ([`Held::taken_back`]), or read, or is gone since
    /// ([`settle_gone_note`]). Gone with the node, whose hub sends the
    /// take-back again.
    not_put_back: BTreeSet<String>,
    /// The harnesses whose note of what was taken back held none and was put
    /// aside ([`repair_corrupt_taken_back`]), whoever did that: a credential
    /// only it said was taken back can no longer be told. No turn is held
    /// back for that alone, but no sandbox sleeps till it is settled
    /// ([`mark_told`]). Nor does a grant written over a sign-in that may be
    /// one settle it, where that is kept ([`mark_granted`]).
    begun_again: BTreeSet<String>,
    /// Those of them over whose sign-in a sandbox could not sleep, as it may
    /// be the hub's ([`mark_untold`]); of [`Fence::not_put_back`] too.
    /// Nothing says it was put back, whatever their grant's note does.
    untold: BTreeSet<String>,
    /// What a take-back left to do, by its harness (the note's name), where
    /// its note could not be written to say so ([`left_of`]).
    unnoted: BTreeMap<String, Unnoted>,
}

/// What a take-back did that its note, which could be neither written nor
/// let go, does not say.
#[derive(Clone, Debug)]
struct Unnoted {
    /// The digest of the note it was done of ([`digest_of`] what
    /// [`note_of`] says): of any other, nothing is known here.
    note: String,
    /// What is left of it, but for what each file held before.
    left: Held,
    /// The files still to put back, by their whole path: the note has what
    /// each held.
    kept: BTreeSet<String>,
}

/// Each node folder's [`Fence`], by its `paths.data`: one node's, in a
/// node; never one test's another's.
static FENCES: Mutex<BTreeMap<PathBuf, Fence>> = Mutex::new(BTreeMap::new());

fn fenced<T>(paths: &Paths, f: impl FnOnce(&mut Fence) -> T) -> T {
    let mut fences = FENCES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    f(fences.entry(paths.data.clone()).or_default())
}

/// Why a turn's grant is not written: taken back after the turn was put on
/// its line.
pub const TAKEN_BACK_BEFORE_TURN: &str = "the sign-in was taken back before the turn started: nothing was written";
/// Why a grant is not written: the sandbox's sign-ins were taken back as it
/// goes to sleep.
pub const TAKEN_BACK_FOR_SLEEP: &str = "the sandbox's sign-ins were taken back as it goes to sleep: nothing is written until the hub connects again";

/// Why a grant for `harness` (put on its line at `enqueued`, if a turn's)
/// is not written now, if it is not. Under [`WRITING`].
fn held_back(paths: &Paths, harness: &str, enqueued: Option<u64>) -> Option<&'static str> {
    let id = pill_proto::api::harness_id(harness);
    fenced(paths, |fence| {
        if fence.sleep_revoked {
            return Some(TAKEN_BACK_FOR_SLEEP);
        }
        let enqueued = enqueued?;
        if enqueued < fence.sleep_revoked_at {
            return Some(TAKEN_BACK_FOR_SLEEP);
        }
        fence.revoked_at.get(&id).is_some_and(|at| enqueued < *at).then_some(TAKEN_BACK_BEFORE_TURN)
    })
}

/// Notes whether a file of `harness`'s grant is still where its harness
/// reads it after a take-back ([`Fence::not_put_back`]). Under [`WRITING`].
fn mark_not_put_back(paths: &Paths, harness: &str, left: bool) {
    fenced(paths, |fence| if left { fence.not_put_back.insert(harness.to_owned()) } else { fence.not_put_back.remove(harness) });
}

/// Notes that whether `harness`'s sign-in is the hub's can no longer be told
/// ([`Fence::untold`]): held for the hub's till it is gone, cannot be
/// ([`may_be_hubs`]), or a grant is written. Under [`WRITING`].
fn mark_untold(paths: &Paths, harness: &str) {
    fenced(paths, |fence| {
        fence.not_put_back.insert(harness.to_owned());
        fence.untold.insert(harness.to_owned());
    });
}

/// Settles both ([`Fence::begun_again`], [`Fence::untold`]): `harness`'s own
/// sign-in is put back, a grant is written, or its sign-in is gone or cannot
/// be the hub's ([`none_of_the_hubs_left`]). Under [`WRITING`].
fn mark_told(paths: &Paths, harness: &str) {
    fenced(paths, |fence| {
        fence.begun_again.remove(harness);
        fence.untold.remove(harness);
    });
}

/// Notes that what was taken back from `harness` was begun again
/// ([`Fence::begun_again`]). Under [`WRITING`].
fn mark_begun_again(paths: &Paths, harness: &str) {
    fenced(paths, |fence| fence.begun_again.insert(harness.to_owned()));
}

/// Notes that what is where `harness` reads its sign-in is the grant's `held`
/// says, whatever could not be told before. Where what it wrote over may be
/// the hub's still ([`Kept::is_unverified`]), that comes back with the
/// take-back: what was begun again stays so. Under [`WRITING`].
fn mark_granted(paths: &Paths, harness: &str, held: &Held) {
    mark_not_put_back(paths, harness, false);
    if held.kept.values().any(Kept::is_unverified) {
        fenced(paths, |fence| fence.untold.remove(harness));
    } else {
        mark_told(paths, harness);
    }
}

/// Settles what was begun again ([`Fence::begun_again`]) where Muse Code's
/// sign-in is gone or cannot be the hub's ([`none_of_the_hubs_left`]): a key
/// the person signs in with from then has the very shape of the hub's, and
/// would be held for one. Nothing is held back where it may be. No other
/// harness's: theirs is told by its shape whenever it is asked, and a process
/// still running may write the hub's there again before the sandbox sleeps or
/// a grant is written. Under [`WRITING`].
fn settle_begun_again(paths: &Paths, harness: &str) {
    if Copied::of(harness) == Some(Copied::Muse) && is_begun_again(paths, harness) && none_of_the_hubs_left(paths, harness, UNTOLD).is_ok() {
        mark_told(paths, harness);
    }
}

/// Whether what was taken back from `harness` was begun again
/// ([`Fence::begun_again`]), and nothing settled it since.
fn is_begun_again(paths: &Paths, harness: &str) -> bool {
    fenced(paths, |fence| fence.begun_again.contains(harness))
}

/// Whether [`mark_untold`] noted `harness`, and nothing settled it since.
fn is_untold(paths: &Paths, harness: &str) -> bool {
    fenced(paths, |fence| fence.untold.contains(harness))
}

/// Whether a take-back of `harness`'s left a file the grant's, as this node
/// knows it ([`Fence::not_put_back`]).
fn is_marked_not_put_back(paths: &Paths, harness: &str) -> bool {
    fenced(paths, |fence| fence.not_put_back.contains(harness))
}

/// Whether `held`, `harness`'s note, is of a grant taken back with a file of
/// it still where its harness reads it: a run on its account would be on
/// what the hub took back. As the note says, or as this node knows where the
/// note could not be written ([`Fence::not_put_back`]). So too where every
/// file is put back but the note still says otherwise ([`Fence::unnoted`]):
/// what was granted may not be noted as taken back either, so one its harness
/// writes again would not be known for the hub's. And so too, whatever the
/// note says, where whose sign-in is there can no longer be told
/// ([`Fence::untold`]).
fn is_put_back_pending(paths: &Paths, harness: &str, held: &Held) -> bool {
    is_untold(paths, harness) || (!held.is_left_over() && (held.taken_back || is_marked_not_put_back(paths, harness) || unnoted_of(paths, harness, held).is_some()))
}

/// What is known here of `held`, `harness`'s note, that it does not say
/// ([`Fence::unnoted`]).
fn unnoted_of(paths: &Paths, harness: &str, held: &Held) -> Option<Unnoted> {
    let known = fenced(paths, |fence| fence.unnoted.get(harness).cloned())?;
    note_of(held).is_ok_and(|note| digest_of(&note) == known.note).then_some(known)
}

/// `held`, `harness`'s note, less what a take-back did of it already though
/// the note could not be written to say so: a file put back is the person's
/// own from then, never written over by another try, nor what a grant since
/// is taken to have written over.
fn left_of(paths: &Paths, harness: &str, held: &Held) -> Held {
    match unnoted_of(paths, harness, held) {
        Some(Unnoted { left, kept, .. }) => Held { kept: held.kept.iter().filter(|(path, _)| kept.contains(*path)).map(|(path, before)| (path.clone(), before.clone())).collect(), ..left },
        None => held.clone(),
    }
}

/// Notes here what is `left` of `held`, `harness`'s note, which could not be
/// written to say it. Under [`WRITING`].
fn note_here(paths: &Paths, harness: &str, held: &Held, left: Held) {
    let Ok(note) = note_of(held) else { return };
    let kept = left.kept.keys().cloned().collect();
    let unnoted = Unnoted { note: digest_of(&note), left: Held { kept: BTreeMap::new(), ..left }, kept };
    fenced(paths, |fence| fence.unnoted.insert(harness.to_owned(), unnoted));
}

/// Lets go of what [`note_here`] noted of `harness`, once its note says it,
/// is gone, or its files are about to be a grant's. Under [`WRITING`].
fn forget_unnoted(paths: &Paths, harness: &str) -> Option<Unnoted> {
    fenced(paths, |fence| fence.unnoted.remove(harness))
}

/// Notes here that `path`, a file of `harness`'s a take-back put back though
/// its note could not say so ([`Fence::unnoted`]), holds the hub's
/// credential again, written there since by a process still running on it:
/// it is still to put back, with what the note has of it, and no turn runs
/// on the account till it is or a grant is written. Under [`WRITING`].
fn note_written_again(paths: &Paths, harness: &str, path: &str) {
    fenced(paths, |fence| {
        if let Some(unnoted) = fence.unnoted.get_mut(harness) {
            unnoted.kept.insert(path.to_owned());
        }
        fence.not_put_back.insert(harness.to_owned());
    });
}

/// The hub welcomed the node on a new connection: grants are written again
/// ([`fence_sandbox_sleep`] lifted). What was taken back before still holds
/// back every turn put on its line before then: one left over from the
/// connection before never writes its grant on this one.
pub fn begin_session(paths: &Paths) {
    fenced(paths, |fence| fence.sleep_revoked = false);
}

/// A sandbox goes to sleep (the hub's `sandbox-revoke:*` order, answered
/// only once this is done): every grant it still holds is taken back
/// (whatever wrote it since the hub's take-backs: a turn's start already on
/// its line, a renewal), and none is written again until the hub welcomes
/// it on a new connection ([`begin_session`]); a turn put on its line before
/// now never writes one, on that connection or any after. Nor is it said done
/// over a shared sign-in that may be the hub's once what was taken back could
/// not be read, now or by a take-back or a turn before ([`Fence::begun_again`]):
/// the hub sends its take-backs first. Says which harnesses' grants it took
/// back ([`SleepFenced`]).
pub fn fence_sandbox_sleep(paths: &Paths, settings: &Settings) -> SleepFenced {
    let mut drifted = Vec::new();
    let mut swept = Vec::new();
    let mut failed = {
        let _one = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let at = next_order_epoch();
        fenced(paths, |fence| {
            fence.sleep_revoked = true;
            fence.sleep_revoked_at = at;
        });
        // Antigravity's proxy sends nothing on from now, whatever is held.
        antigravity_ccpa_proxy::revoke(paths);
        let mut failed = Vec::new();
        // Not listed, what is held is not known: the barrier fails, and what
        // this node knows of is taken back all the same.
        let held_now = held_harnesses(paths).unwrap_or_else(|why| {
            failed.push(why);
            Vec::new()
        });
        // Every home the node has of a harness. Not all listed, one may hold
        // a sign-in of the hub's: the barrier fails the same way.
        let (homes, unlisted) = homes_there(paths);
        failed.extend(unlisted);
        let named: BTreeSet<String> = held_now.iter().cloned().chain(settings.harnesses.iter().map(|table| table.harness.clone())).chain(homes).collect();
        let of = |copied: Copied| named.iter().filter(|harness| Copied::of(harness) == Some(copied)).cloned().collect::<Vec<_>>();
        let agy = of(Copied::Antigravity);
        // With those whose note is listed, those an earlier take-back left a
        // file of: their notes may be gone since, or their folder not say
        // what is in it. Only a note that is not there when read is gone.
        let marked = fenced(paths, |fence| fence.not_put_back.clone());
        // Those whose own sign-in is put back here, and those said already to
        // have one that cannot be told.
        let mut own_again = BTreeSet::new();
        let mut said_untold = BTreeSet::new();
        for harness in held_now.into_iter().chain(marked).collect::<BTreeSet<_>>() {
            let held = match read_held(paths, &harness) {
                Ok(Some(held)) => held,
                Ok(None) => {
                    if let Err(why) = settle_gone_note(paths, &harness) {
                        if why.contains(UNTOLD) {
                            said_untold.insert(harness.clone());
                        }
                        failed.push(why);
                    }
                    continue;
                }
                Err(why) => {
                    mark_not_put_back(paths, &harness, true);
                    failed.push(format!("{harness}: {why}"));
                    continue;
                }
            };
            // Its proxy refuses every token of the account from now: no
            // process started on one is kept as served by it.
            if is_antigravity(&harness) {
                demote_proxied_account(&held.account);
            }
            // By the very name its note is kept under, whatever name the
            // settings give its harness now: one they name otherwise since
            // is taken back all the same, never passed over as none held.
            let at = next_order_epoch();
            fenced(paths, |fence| {
                fence.revoked_at.insert(pill_proto::api::harness_id(&harness), at);
            });
            let mut own = false;
            match put_back_noting(paths, &harness, &held, &agy, &mut own) {
                Ok(()) => swept.push(harness.clone()),
                Err(why) => {
                    if why.contains(UNTOLD) {
                        said_untold.insert(harness.clone());
                    }
                    failed.push(format!("{harness}: {why}"));
                }
            }
            if own {
                own_again.insert(harness.clone());
            }
            let of_it = drop_drifted(paths, settings, &harness);
            if !of_it.is_empty() {
                drifted.push((harness.clone(), of_it));
            }
        }
        // One taken back before that its harness wrote into its shared home
        // since, no grant held.
        for harness in &named {
            if let Err(why) = clear_revoked_shared(paths, harness) {
                say_once(&mut failed, &why, |why| format!("{harness}: {why}"));
            }
        }
        if !swept.is_empty() {
            tracing::info!(harnesses = ?swept, "the sandbox goes to sleep: grants written since the hub's take-backs were taken back");
        }
        // Every copy of a sign-in left in a mode's or a thread's home, of
        // any home the node has, held or not, whoever's it is: one that
        // cannot be taken away fails the barrier as a note left does.
        // Then what was taken back is noted afresh where it cannot be read.
        let mut unswept = BTreeSet::new();
        for copied in Copied::ALL {
            let harnesses = of(copied);
            if let Err(why) = sweep_copies(paths, copied, &harnesses, Sweep::Every) {
                failed.push(format!("copies of {}'s sign-in: {why}", copied.name()));
                unswept.insert(copied.name());
            }
        }
        // Claude Code has no copies to go first.
        for harness in named.iter().filter(|harness| Copied::of(harness).is_none_or(|copied| !unswept.contains(copied.name()))) {
            failed.extend(repair_corrupt_taken_back(paths, harness, true).err().map(|why| format!("{harness}: {why}")));
        }
        // What a note put aside said is lost, whoever put it aside: a shared
        // sign-in the hub took back may be there, and nothing could tell it.
        // Left as it is, as it may be the person's only one, but never slept
        // on, now or the next time.
        for harness in fenced(paths, |fence| fence.begun_again.clone()) {
            let left = if own_again.contains(&harness) { Ok(()) } else { none_of_the_hubs_left(paths, &harness, UNTOLD) };
            match left {
                Ok(()) => mark_told(paths, &harness),
                Err(why) => {
                    mark_untold(paths, &harness);
                    // Said once of each, in whichever words came first.
                    if !said_untold.contains(&harness) {
                        say_once(&mut failed, &why, str::to_owned);
                    }
                }
            }
        }
        // Said done only where nothing is held now: a note left (one that
        // could not be read, or let go) fails the barrier, so the hub never
        // hears the sandbox sleeps with nothing on its disk when it may not.
        match held_harnesses(paths) {
            Ok(left) if left.is_empty() => {}
            Ok(left) => failed.push(format!("still held: {}", left.join(", "))),
            // Said once, where it could not be listed above either.
            Err(why) if failed.contains(&why) => {}
            Err(why) => failed.push(why),
        }
        failed
    };
    // As a grant taken back is ([`apply_noting`]): from OpenCode too, off
    // the writing lock (its server takes a while), the fence above already
    // up. Every OpenCode whose grant was swept now, and every one still
    // noted as handed a credential (a take-back of the hub's that failed
    // earlier, its grant's note gone since): said done only where none is
    // noted any longer, so the hub never hears the sandbox sleeps with a
    // credential of Pill's in OpenCode's store when it may not.
    let mut handed: Vec<String> = swept.iter().filter(|harness| opencode::is_opencode(harness)).cloned().collect();
    match opencode::synced_harnesses(paths) {
        Ok(noted) => handed.extend(noted),
        Err(why) => failed.push(format!("OpenCode's notes could not be read: {why}")),
    }
    handed.sort();
    handed.dedup();
    for harness in &handed {
        if let Err(why) = opencode::take_back_for_sleep(paths, settings, harness) {
            failed.push(format!("{harness}: not taken back from OpenCode: {why}"));
        }
    }
    match opencode::synced_harnesses(paths) {
        Ok(left) if left.is_empty() => {}
        Ok(left) => failed.push(format!("still synced in OpenCode: {}", left.join(", "))),
        Err(why) => failed.push(format!("still synced in OpenCode: its notes could not be read: {why}")),
    }
    let outcome = if failed.is_empty() { Ok(swept) } else { Err(failed.join("; ")) };
    SleepFenced { outcome, drifted }
}

/// What [`fence_sandbox_sleep`] came to: the harnesses whose grants it took
/// back (or why not all could be), and, by harness, the threads whose
/// starting processes that left on what is not known, whatever the outcome
/// (for `crate::drive::note_drifted`).
#[must_use]
#[derive(Debug)]
pub struct SleepFenced {
    pub outcome: Result<Vec<String>, String>,
    pub drifted: Vec<(String, Vec<Drift>)>,
}

/// The names of the homes the node has, by harness, and why not every one
/// could be listed, if so (a folder that can be entered but not listed among
/// that): one may be there all the same. None where there is no such folder.
fn homes_there(paths: &Paths) -> (Vec<String>, Option<String>) {
    let dir = paths.homes();
    let unlisted = |err: std::io::Error| Some(format!("{}: which homes the harnesses have could not be listed: {err}", dir.display()));
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return (Vec::new(), None),
        Err(err) => return (Vec::new(), unlisted(err)),
    };
    let mut names = Vec::new();
    for entry in entries {
        match entry {
            Ok(entry) => names.extend(entry.file_name().to_str().map(str::to_owned)),
            Err(err) => return (names, unlisted(err)),
        }
    }
    (names, None)
}

/// The harnesses whose grants' notes are in the node's folder
/// (`grants/<harness>.json`), by the names they were written under. None
/// where there is no such folder; an error where what is in it cannot be
/// told (one that can be entered but not listed among that): a note may be
/// there all the same, so nothing is said to be held by none.
fn held_harnesses(paths: &Paths) -> Result<Vec<String>, String> {
    let dir = grants_dir(paths);
    let unlisted = |err: std::io::Error| format!("{}: which sign-ins of the hub's are held could not be listed: {err}", dir.display());
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(unlisted(err)),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(unlisted)?;
        let name = entry.file_name();
        let Some(harness) = name.to_str().filter(|name| !name.starts_with('.') && *name != MODES).and_then(|name| name.strip_suffix(".json")) else { continue };
        match entry.file_type() {
            Ok(kind) if kind.is_file() => names.push(harness.to_owned()),
            Ok(_) => {}
            // Gone since it was listed.
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(unlisted(err)),
        }
    }
    names.sort();
    Ok(names)
}

/// When a file was last changed, as a note keeps it: since the Unix epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct FileTime {
    secs: u64,
    nanos: u32,
}

impl FileTime {
    /// The file `path` leads to's; none where it cannot be told.
    fn of(path: &Path) -> Option<FileTime> {
        let since = std::fs::metadata(path).ok()?.modified().ok()?.duration_since(SystemTime::UNIX_EPOCH).ok()?;
        Some(FileTime { secs: since.as_secs(), nanos: since.subsec_nanos() })
    }

    /// None for one a note says that no time can be.
    fn time(self) -> Option<SystemTime> {
        SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(self.secs))?.checked_add(Duration::from_nanos(self.nanos.into()))
    }
}

/// What a grant wrote over, to be put back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kept", rename_all = "snake_case")]
enum Kept {
    /// The whole file as it was; none where there was none. `modified`:
    /// when it was last changed, given back with it, so a sign-in put back
    /// is never taken for newer than one the person made since
    /// ([`crate::settings::adopt_account_token`]). None where that is not
    /// known, and in a note an earlier node wrote.
    File {
        body: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        modified: Option<FileTime>,
        /// A sign-in that may be the hub's, kept as it may be the person's
        /// all the same (Muse Code's, which nothing but its digest tells):
        /// what was taken back had been begun again as the grant was written
        /// over it ([`Fence::begun_again`]). Put back, it settles nothing.
        /// Said here, so it goes with it over every newer grant, a stuck
        /// note and a node started again.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        unverified: bool,
    },
    /// One key of the file's JSON object as it was; none where it had none.
    Key { key: String, value: Option<Value> },
}

impl Kept {
    fn is_unverified(&self) -> bool {
        matches!(self, Kept::File { unverified: true, .. })
    }
}

/// What the node holds of a harness's grants.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Held {
    account: String,
    version: u64,
    /// By the file's whole path.
    kept: BTreeMap<String, Kept>,
    /// When the access token of an Antigravity lease served through its
    /// Cloud Code proxy really lapses (Unix ms): its `acp_token.json` says
    /// [`antigravity_ccpa_proxy::SENTINEL_EXPIRY`] instead. None for any
    /// other grant, and in a note an earlier node wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expires_at: Option<i64>,
    /// A copy of a sign-in that was taken back may be left in a mode's or a
    /// thread's home ([`sweep_copies`]): looked for again at the next
    /// take-back, grant, turn or sleep, and none is taken for a sign-in of
    /// the harness's own till then ([`copies_left`]). With no `account`,
    /// that and `links_left` are all there is left to take back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    unswept: bool,
    /// The digests ([`digest_of`], never the credential) of what the hub
    /// granted Codex, Muse Code or Claude Code since the first grant held
    /// ([`note_granted`]): what a copy of the hub's, or one written into the
    /// shared home again, is told from the person's own by. None in a note
    /// an earlier node wrote: every copy is then taken for the hub's.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    granted_digests: BTreeSet<String>,
    /// The files put back already, by their whole path, that Windows' hard
    /// links in a mode's or a thread's home may still name as they were
    /// under the grant ([`crate::settings::clear_old_links`]): only those
    /// links are left to do, never the file, the person's own again.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    links_left: BTreeSet<String>,
    /// The grant was taken back, but not every file of it could be put back
    /// (`kept` says which are left): what is still there of it is handed to
    /// OpenCode no more ([`opencode::sync`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    taken_back: bool,
}

impl Held {
    /// Whether this is the note of a first grant that failed part way (or
    /// was cut short) ([`write_locked`]): what it wrote over is kept, but
    /// no account is held yet, so what is in the harness's home may be the
    /// hub's.
    fn is_part_written(&self) -> bool {
        self.account.trim().is_empty() && !self.kept.is_empty()
    }

    /// Whether no grant is held, nor any file of one left to put back: only
    /// what a take-back left behind (copies, links, or the note alone).
    fn is_left_over(&self) -> bool {
        self.account.trim().is_empty() && self.kept.is_empty()
    }
}

/// The harness's name on this node: the settings' own name for it, else the
/// grant's.
fn name_of(settings: &Settings, harness: &str) -> String {
    let id = pill_proto::api::harness_id(harness);
    settings.harnesses.iter().map(|h| h.harness.as_str()).find(|name| pill_proto::api::harness_id(name) == id).unwrap_or(harness).to_owned()
}

fn grants_dir(paths: &Paths) -> PathBuf {
    paths.data.join(GRANTS)
}

fn held_path(paths: &Paths, harness: &str) -> Result<PathBuf, String> {
    // A plain name only: the same check a harness's home is made with.
    paths.harness_home(harness)?;
    Ok(grants_dir(paths).join(format!("{harness}.json")))
}

fn read_held(paths: &Paths, harness: &str) -> Result<Option<Held>, String> {
    let path = held_path(paths, harness)?;
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).map(Some).map_err(|err| format!("{}: {err}", path.display())),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("{}: {err}", path.display())),
    }
}

/// Writes a grant, or puts back what grants wrote over when it is revoked.
/// Says whether anything changed: false for a grant taken back where none
/// is held, one older than the grant held, or one whose files (and the note
/// of it) already hold what it would write (the same grant again, sent with
/// every turn), so nothing need be looked at again for it. A file of it gone
/// or changed meanwhile is written again.
///
/// OpenCode keeps its sign-ins in its own store, which only it may write:
/// its grant's staging file is handed to it over its own loopback server
/// ([`opencode`]), off this call's thread, so the hub's frames behind a
/// grant never wait on it. A turn on its account hands it over itself
/// ([`take_turn`]), and fails where it cannot. A grant taken back is taken
/// back from OpenCode before this returns, so no credential outlives the
/// frame that took it back (a sandbox put to sleep once its revokes are
/// carried out); one with nothing to take back (none held, none handed
/// over: the take-back sent with every turn off its account) starts nothing.
pub fn apply(paths: &Paths, settings: &Settings, grant: &HarnessGrant) -> Result<bool, String> {
    apply_reporting_drift(paths, settings, grant).outcome
}

/// [`apply`], saying too which threads' starting processes the grant's
/// files left on what is not known ([`drop_drifted`]), whatever came of
/// it: what a frame that writes a grant goes by to note their runs
/// (`crate::drive::note_drifted`). [`apply`] alone is for a caller that
/// notes no run.
pub fn apply_reporting_drift(paths: &Paths, settings: &Settings, grant: &HarnessGrant) -> Written<bool> {
    let mut drifted = Vec::new();
    let outcome = apply_noting(paths, settings, grant, &mut drifted);
    Written { outcome, drifted }
}

fn apply_noting(paths: &Paths, settings: &Settings, grant: &HarnessGrant, drifted: &mut Vec<Drift>) -> Result<bool, String> {
    let harness = name_of(settings, &grant.harness);
    let (again, written) = write(paths, settings, grant, None, drifted);
    if opencode::is_opencode(&harness) {
        if grant.revoked {
            // Whatever came of its files: one that cannot be put back never
            // leaves the credential in OpenCode's store.
            let left = opencode::take_back_now(paths, settings, &harness, written.as_ref().copied().unwrap_or(true) && !again);
            // Both said, as a turn's take-back says them. A grant that was
            // taken back stays said so whatever is left in OpenCode's store
            // (noted there, to try again): what runs on it is ended for it.
            return match (written, left) {
                (Err(why), Err(left)) => Err(format!("{why}; {left}")),
                (written, _) => written,
            };
        } else if written.is_ok() {
            opencode::sync_in_background(paths, settings, &harness);
        }
    }
    written
}

/// Whether `harness`'s grant was taken back by an earlier try that could
/// not put back every file of it, as its note says ([`Held::taken_back`]) or
/// this node knows ([`is_put_back_pending`]; [`Fence::not_put_back`], its
/// note gone since). OpenCode was told
/// then: this try starts it again only where it is noted as holding a
/// credential still (that take-back failed; a credential is noted before it
/// is handed over, so one that could not be noted never was). Never so where
/// the note cannot be read: OpenCode is then told whatever is noted. Read by [`write`],
/// before the note may go and under the same hold of [`WRITING`]: a grant
/// written since the earlier try is never passed over as that one.
fn already_taken_back(paths: &Paths, harness: &str) -> bool {
    match read_held(paths, harness) {
        Ok(Some(held)) => held.taken_back || is_put_back_pending(paths, harness, &held),
        Ok(None) => is_marked_not_put_back(paths, harness),
        Err(_) => false,
    }
}

/// What writing a grant came to ([`apply_reporting_drift`],
/// [`take_turn_reporting_drift`]): its outcome, and the threads whose
/// starting process it left on what is not known ([`drop_drifted`]). Those
/// are said whatever the outcome: a write that failed part way may have
/// moved the sign-in all the same.
#[must_use]
#[derive(Debug)]
pub struct Written<T> {
    pub outcome: Result<T, String>,
    pub drifted: Vec<Drift>,
}

/// A thread whose harness process was starting as another sign-in was
/// written ([`drop_drifted`]): the engine's id for it, and when. Which
/// sign-in the process read is not known from then, so none of its runs is
/// put on an account from then (`crate::drive::note_drifted`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drift {
    pub chat: String,
    pub at: pill_proto::Millis,
}

/// [`apply`]'s files alone: written, or put back where it is revoked.
/// A process of the harness still starting (its sign-in not read yet, for
/// all the node knows) is noted as started on what is not known when what
/// is written is another sign-in ([`drop_drifted`]), and put in `drifted`.
/// Says first, of OpenCode's grant taken back, whether an earlier try took
/// it back already ([`already_taken_back`]); then what came of this one.
fn write(paths: &Paths, settings: &Settings, grant: &HarnessGrant, enqueued: Option<u64>, drifted: &mut Vec<Drift>) -> (bool, Result<bool, String>) {
    let harness = name_of(settings, &grant.harness);
    let _one = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let again = grant.revoked && opencode::is_opencode(&harness) && already_taken_back(paths, &harness);
    let wrote = write_locked(paths, settings, grant, enqueued);
    // Whatever came of it: a write that failed part way may have moved
    // the sign-in all the same.
    drifted.extend(drop_drifted(paths, settings, &harness));
    (again, wrote)
}

/// [`write`], under the node's writing lock. `enqueued`: when the turn
/// whose grant this is was put on its thread's line; none for a grant's
/// own frame. A grant taken back is noted as taken back now ([`Fence`]),
/// held here or not; one to write is not written where it is held back
/// ([`held_back`]), and nothing of it touches the disk.
fn write_locked(paths: &Paths, settings: &Settings, grant: &HarnessGrant, enqueued: Option<u64>) -> Result<bool, String> {
    let harness = name_of(settings, &grant.harness);
    let agy = is_antigravity(&harness);
    if grant.revoked {
        let at = next_order_epoch();
        fenced(paths, |fence| {
            fence.revoked_at.insert(pill_proto::api::harness_id(&harness), at);
        });
        // Refused by Antigravity's proxy at once, before anything else of
        // the take-back is done.
        if agy {
            antigravity_ccpa_proxy::revoke(paths);
        }
    } else if let Some(why) = held_back(paths, &harness, enqueued) {
        tracing::info!(harness = %harness, account = %grant.account, version = grant.version, "a grant was not written: {why}");
        return Err(why.to_owned());
    }
    let before = match read_held(paths, &harness) {
        Ok(before) => before,
        Err(why) => {
            // Nothing of it is put back.
            if grant.revoked {
                mark_not_put_back(paths, &harness, true);
            }
            return Err(why);
        }
    };
    if grant.revoked {
        // Nothing held: nothing to put back but a credential taken back
        // before that its harness wrote into its shared home since, and no
        // thread's home is walked (the take-back is sent with every turn
        // off the account) unless what was taken back must be noted afresh.
        // A copy of a sign-in left behind goes at the next run that adopts
        // its home's, or the sandbox's sleep.
        let Some(held) = before else {
            repair_corrupt_taken_back(paths, &harness, false)?;
            // Nor is it said done where an earlier one left a file, whose
            // note is gone since.
            let settled = settle_gone_note(paths, &harness)?;
            return clear_revoked_shared(paths, &harness).map(|cleared| cleared || settled);
        };
        if agy {
            // Its proxy refuses every token of the account from now.
            demote_proxied_account(&held.account);
        }
        let left_over = left_of(paths, &harness, &held).is_left_over();
        let mut failed: Vec<String> = put_back_held(paths, &harness, &held, std::slice::from_ref(&harness)).err().into_iter().collect();
        // Only what an earlier take-back left: no file was put back now, so
        // a credential taken back that is in the shared home was written
        // there since, as with nothing held.
        if left_over && let Err(why) = clear_revoked_shared(paths, &harness) {
            say_once(&mut failed, &why, str::to_owned);
        }
        if !failed.is_empty() {
            return Err(failed.join("; "));
        }
        tracing::info!(harness = %harness, account = %grant.account, "a grant was taken back; the harness's own sign-in, if it had one, is back");
        return Ok(true);
    }
    // Older than the one held: never written. For the same account, and
    // across leased accounts too: the hub numbers every lease it hands from
    // one rising count, so a lease of another account at a lower version is
    // one a slower turn carried, sent before the node was moved off it, and
    // writing it would put every thread back on the account it left. A
    // sign-in the hub keeps is numbered by its account alone: switching to
    // another at a lower version is still written.
    if let Some(held) = &before
        && grant.version < held.version
        && (held.account == grant.account || (is_leased_account(&held.account) && is_leased_account(&grant.account)))
    {
        // What is there is no grant held but one taken back: a turn on the
        // account would run on it, so what it had before is put back first,
        // as for a turn with no grant ([`retry_put_back`]). Its files moved
        // then, though nothing of this grant is written.
        if is_put_back_pending(paths, &harness, held) {
            retry_put_back(paths, &harness).and_then(|_| clear_revoked_shared(paths, &harness)).map_err(|why| format!("{why}; a grant older than the one taken back is not written"))?;
            tracing::info!(harness = %harness, account = %grant.account, version = grant.version, "a grant older than one taken back was not written; what was there before that one is back");
            return Ok(true);
        }
        tracing::info!(harness = %harness, held = %held.account, held_version = held.version, account = %grant.account, version = grant.version, "a grant older than the one held was not written");
        return Ok(false);
    }
    let home = paths.harness_home(&harness)?;
    // Antigravity on a lease its proxy serves: its `acp_token.json` says a
    // far expiry, and the proxy sends its calls on with the newest token.
    // Any other grant of Antigravity's: the proxy holds no lease, and no
    // copy of one is left in a mode's or a thread's home.
    let proxied = if agy { proxied_lease(paths, &harness, grant) } else { None };
    if agy && proxied.is_none() {
        antigravity_ccpa_proxy::revoke(paths);
        // Over a lease held (proxied, or of a leased account): its proxied
        // processes are served no longer, and its copies go. Nothing held,
        // or a renewable sign-in rewritten, nothing of a lease to take away.
        // A first grant that failed part way names no account: it may have
        // been a lease.
        if let Some(held) = before.as_ref().filter(|held| held.expires_at.is_some() || is_leased_account(&held.account) || held.is_part_written()) {
            demote_proxied_account(&held.account);
            sweep_held(paths, &harness, held)?;
        }
    }
    // What a take-back did of the note already is done, though it still says
    // otherwise: what is in a file put back is the person's, kept afresh.
    let mut held = before.as_ref().map(|held| left_of(paths, &harness, held)).unwrap_or_default();
    held.taken_back = false;
    // Copies a take-back left: this grant is written whatever comes of them,
    // and none is taken for its harness's own while the note says so. (Over
    // a lease of Antigravity's still held, one its proxy does not serve
    // never comes this far with a copy left: it stopped at the sweep above.)
    if held.unswept {
        match sweep_held(paths, &harness, &held) {
            Ok(()) => held.unswept = false,
            Err(why) => tracing::warn!(harness = %harness, "copies of a sign-in taken back are still left: {why}"),
        }
    }
    // Likewise the links to it.
    held.links_left.retain(|path| match crate::settings::clear_old_links(paths, &home, Path::new(path)) {
        Ok(()) => false,
        Err(why) => {
            tracing::warn!(harness = %harness, "links to a sign-in taken back are still left: {why}");
            true
        }
    });
    note_granted(paths, &harness, &home, grant, before.is_some(), &mut held);
    if agy {
        held.expires_at = proxied.as_ref().map(|lease| lease.expires_at_ms);
    }
    // The grant held is this one: a file of it its harness added keys to
    // since (Antigravity's `project_id` in `acp_token.json`) still holds it.
    let held_already = before.as_ref().is_some_and(|held| held.account == grant.account && held.version == grant.version);
    // Taken back before, its files not put back and its note gone since: a
    // sign-in there of the hub's shape is never kept as the person's own. Nor
    // one there once what was taken back was begun again, which may be what
    // only that said; but for Muse Code's, as the person's own key has the
    // very shape of the hub's: kept, and said to be `unverified`. A blank one
    // holds neither's.
    let may_be_left = |target: &Path, text: &str| {
        let gone = before.is_none() && is_marked_not_put_back(paths, &harness);
        let begun_again = Copied::of(&harness) != Some(Copied::Muse) && !text.trim().is_empty() && is_begun_again(paths, &harness);
        (gone || begun_again) && is_shared_sign_in(&harness, &home, target) && may_be_hubs(&harness, text)
    };
    let unverified = |target: &Path, own: Option<&str>| own.is_some_and(|text| !text.trim().is_empty() && is_begun_again(paths, &harness) && is_shared_sign_in(&harness, &home, target) && may_be_hubs(&harness, text));
    // Put back by a take-back whose note is stuck, and this very grant's
    // again, or any of the hub's (a process still running on it wrote it
    // back): never the person's own. What it held before is as the note still
    // says, and it is known here for one to put back from now, whatever comes
    // of this grant: only once that is written is it held.
    let written_again = |target: &Path, key: &str, held: &Held| {
        let was = before.as_ref().filter(|_| !held.kept.contains_key(key))?.kept.get(key)?;
        if sign_in_path(&harness).is_none_or(|at| *target != home.join(at)) {
            return None;
        }
        note_written_again(paths, &harness, key);
        Some(was.clone())
    };
    // What each file is to hold, looked at before any is written: one that
    // cannot be read leaves them all as they are.
    let mut to_write: Vec<(PathBuf, String)> = Vec::new();
    // What each of them held before, by its path.
    let mut initial_disk: BTreeMap<PathBuf, Option<String>> = BTreeMap::new();
    for file in &grant.files {
        let target = grant_target(paths, &harness, &file.path)?;
        let key = target.to_string_lossy().into_owned();
        let (now, on_disk) = match to_write.iter().rev().find(|(at, _)| *at == target) {
            Some((_, body)) => (Some(body.clone()), false),
            None => (text_of(&target)?, true),
        };
        let was = now.clone();
        // Whether the file holds what it would be written with already:
        // for one key, that key's value (however the harness laid it out).
        let (body, same) = match &file.write {
            GrantWrite::Key { key: name, value } => {
                let mut object = object_of(&target, now.as_deref())?;
                let same = object.get(name) == Some(value);
                // Claude Code's sign-in is told by its shape: whatever else
                // is in it, or an earlier grant's, the hub's has no refresh
                // token, and the person's own has. No other key of the file.
                let signs_in = is_claude_code(&harness) && name == CLAUDE_SIGN_IN_KEY;
                let hubs = signs_in && now.as_deref().is_some_and(|text| may_be_hubs(&harness, text));
                if (same || hubs) && let Some(was) = written_again(&target, &key, &held) {
                    held.kept.insert(key.clone(), was);
                }
                if !held.kept.contains_key(&key) {
                    let own = match &now {
                        Some(text) if signs_in && (may_be_left(&target, text) || is_hubs_left(paths, &harness, &home, &target, text, &held)?) => None,
                        _ => object.get(name).cloned(),
                    };
                    held.kept.insert(key.clone(), Kept::Key { key: name.clone(), value: own });
                }
                object.insert(name.clone(), value.clone());
                (format!("{:#}\n", Value::Object(object)), same)
            }
            GrantWrite::Whole { body } => {
                let body = match &proxied {
                    Some(lease) if target == lease.target => &lease.body,
                    _ => body,
                };
                let same = now.as_deref() == Some(body.as_str()) || (held_already && holds_all_of(now.as_deref(), body));
                // One half written is no one's sign-in: never the person's own
                // to keep, least of all over what the note still has of theirs.
                let half = now.as_deref().is_some_and(|text| is_half_written(&harness, &home, &target, text));
                // Codex's is told by its shape too, as an earlier node's note
                // has no digest of it. Muse Code's never is: the person's own
                // key has the very shape of the hub's.
                let hubs = match &now {
                    Some(text) if !same && !held.kept.contains_key(&key) && before.as_ref().is_some_and(|held| held.kept.contains_key(&key)) => {
                        half || (Copied::of(&harness) == Some(Copied::Codex) && is_sign_in_at(&harness, &home, &target) && may_be_hubs(&harness, text)) || is_hubs_left(paths, &harness, &home, &target, text, &held)?
                    }
                    _ => false,
                };
                if (same || hubs) && let Some(was) = written_again(&target, &key, &held) {
                    held.kept.insert(key.clone(), was);
                }
                if !held.kept.contains_key(&key) {
                    let own = match &now {
                        Some(text) if half || may_be_left(&target, text) || is_hubs_left(paths, &harness, &home, &target, text, &held)? => None,
                        own => own.clone(),
                    };
                    let modified = own.as_ref().and_then(|_| FileTime::of(&target));
                    let unverified = unverified(&target, own.as_deref());
                    held.kept.insert(key.clone(), Kept::File { body: own, modified, unverified });
                }
                (body.clone(), same)
            }
            GrantWrite::IfAbsent { body } => {
                if now.is_some() {
                    continue;
                }
                (body.clone(), false)
            }
        };
        // Left as it is only where it would be written: never through a
        // link out of the harness's home. A file of secrets only as this
        // person's alone (0600); a settings file the node's own settings
        // also write (0644), so long as it is a file of its own, never a
        // link: written again for its mode alone, it would be every turn.
        if same && writable_dir(paths, &home, &target).is_ok() && (private_file(&target) || (!secret_file(&target) && own_file(&target))) {
            continue;
        }
        if on_disk {
            initial_disk.insert(target.clone(), was);
        }
        to_write.push((target, body));
    }
    // What none of them could be written for is said before anything is noted.
    for (target, _) in &to_write {
        writable_dir(paths, &home, target)?;
    }
    let at = held_path(paths, &harness)?;
    let grants = grants_dir(paths);
    let mut wrote = false;
    // What it writes over, and what its copies are known by, noted before a
    // file of it is written: a node stopped in between, or a note that
    // cannot be written, never leaves the grant's credential where no
    // take-back knows of it. The rest of the note says what is held till
    // now: the grant is held only once its files are written.
    let mut noted_first = false;
    if !to_write.is_empty() {
        let was = before.clone().unwrap_or_default();
        let first = Held { account: was.account.clone(), version: was.version, expires_at: was.expires_at, taken_back: was.taken_back, ..held.clone() };
        if first != was {
            wrote |= write_private(paths, &grants, &at, &note_of(&first)?)?;
            noted_first = true;
        }
    }
    // From here the files are this grant's, to be put back whole.
    let unnoted = forget_unnoted(paths, &harness);
    // Held again from a take-back: a change, though every file and the note
    // may hold what they are to already.
    let held_again = unnoted.is_some();
    // Where it is not written or noted after all, what was known of the note
    // is still so if nothing changed (`as_before`); else a file may be the
    // grant's, though the note may not say it was ever taken back.
    let not_done = |as_before: bool| match unnoted {
        Some(unnoted) if as_before => drop(fenced(paths, |fence| fence.unnoted.insert(harness.clone(), unnoted))),
        Some(_) => mark_not_put_back(paths, &harness, true),
        None => {}
    };
    for (target, body) in &to_write {
        match write_private(paths, &home, target, body) {
            Ok(written) => wrote |= written,
            Err(why) => {
                // Nothing of it written: nothing to take back, and the note
                // would have a later take-back write what is kept in it over
                // a sign-in the person made since. Where any file changed,
                // or cannot be read, the note stays.
                let as_before = initial_disk.iter().all(|(target, was)| text_of(target).is_ok_and(|now| now == *was));
                if as_before && noted_first {
                    unnote_first(paths, &at, before.as_ref());
                }
                not_done(as_before);
                return Err(why);
            }
        }
    }
    held.account = grant.account.clone();
    held.version = grant.version;
    if before.as_ref() != Some(&held) || writable_dir(paths, &grants, &at).is_err() || !private_file(&at) {
        match note_of(&held).and_then(|note| write_private(paths, &grants, &at, &note)) {
            Ok(written) => wrote |= written,
            Err(why) => {
                not_done(!wrote && !noted_first);
                return Err(why);
            }
        }
    }
    // What is there now is this grant's, held.
    mark_granted(paths, &harness, &held);
    // Only once it is written (or held already): the proxy sends calls on
    // with it from now, a process started on an earlier token of the same
    // account included.
    if let Some(lease) = &proxied {
        antigravity_ccpa_proxy::publish(paths, &grant.account, &lease.token, lease.expires_at_ms, grant.version);
        // Rotated to another account: the proxy only drains the one before
        // (its processes finish on its own newest token, never this one's,
        // and are never noted as refreshed), so they are no longer noted as
        // proxied: never moved onto a later token, and ended before their
        // next turn.
        if let Some(held) = before.as_ref().filter(|held| held.account != grant.account) {
            demote_proxied_account(&held.account);
        }
        note_proxied_refresh(&grant.account, &lease.token);
    }
    if !wrote && !held_again {
        tracing::debug!(harness = %harness, account = %grant.account, version = grant.version, "a grant already written was not written again");
        return Ok(false);
    }
    tracing::info!(harness = %harness, account = %grant.account, version = grant.version, "a grant was written");
    Ok(true)
}

/// What the file at `path` reads; none where there is none.
fn text_of(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("{}: {err}", path.display())),
    }
}

/// The note at `at`, written ahead of a grant none of whose files were
/// written after all ([`write_locked`]), made what it was (`before`). Best
/// effort: one left says of the grant what a take-back needs all the same.
/// Under [`WRITING`].
fn unnote_first(paths: &Paths, at: &Path, before: Option<&Held>) {
    let undone = match before {
        None => match std::fs::remove_file(at) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {err}", at.display())),
            _ => Ok(()),
        },
        Some(before) => note_of(before).and_then(|note| write_private(paths, &grants_dir(paths), at, &note)).map(drop),
    };
    if let Err(why) = undone {
        tracing::warn!("the note of a grant that was not written is left: {why}");
    }
}

/// `held` as its note is written.
fn note_of(held: &Held) -> Result<String, String> {
    serde_json::to_value(held).map(|note| format!("{note:#}\n")).map_err(|err| err.to_string())
}

/// The most digests a note keeps ([`Held::granted_digests`],
/// [`TakenBack::digests`]): a grant held for months is renewed many times,
/// and its note is read every turn.
const MOST_DIGESTS: usize = 256;

/// The folder in the grants' folder where what was taken back is noted
/// (`taken-back/<harness>.json`, [`TakenBack`]): apart from the notes of
/// what is held ([`held_harnesses`]), as it outlives them.
const TAKEN_BACK: &str = "taken-back";

/// The credentials of the hub's taken back from a harness whose grants are
/// noted by them ([`is_noted_by_digest`]), kept once its grant's note is
/// gone: a process still running on one may write it again long after.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct TakenBack {
    /// Their digests ([`digest_of`]), the newest take-back's last.
    digests: Vec<String>,
}

fn taken_back_path(paths: &Paths, harness: &str) -> Result<PathBuf, String> {
    paths.harness_home(harness)?;
    Ok(grants_dir(paths).join(TAKEN_BACK).join(format!("{harness}.json")))
}

/// Why what was taken back cannot be read.
#[derive(Debug)]
enum Unread {
    /// A file of its own that holds no note: what it said is lost, and
    /// reading it again never helps ([`repair_corrupt_taken_back`]).
    Corrupt(String),
    /// The system's reason, or something else in its place (a folder, a
    /// link, which is never the node's own) or on the way to it: never
    /// written over.
    Refused(String),
}

/// `file` in `folder`, where `folder` and every folder on the way to it is
/// there and a folder of its own; none where one is not there. An error
/// where one is a link (or no folder), which could lead anywhere, or could
/// not be looked at: what is behind it is not looked at.
fn in_own_folders(folder: &Path, file: &Path) -> Result<Option<PathBuf>, String> {
    let mut at = folder.to_path_buf();
    for part in file.components() {
        if !crate::harness_tools::is_real_folder(&at)? {
            return match std::fs::symlink_metadata(&at) {
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(err) => Err(format!("{}: {err}", at.display())),
                Ok(_) => Err(format!("{}: a link, or no folder, so nothing is looked for through it", at.display())),
            };
        }
        at.push(part);
    }
    Ok(Some(at))
}

/// Never read through a folder that is a link ([`in_own_folders`]).
fn look_at_taken_back(paths: &Paths, harness: &str) -> Result<TakenBack, Unread> {
    let at = taken_back_path(paths, harness).map_err(Unread::Refused)?;
    let refused = |why: &dyn std::fmt::Display| Unread::Refused(format!("{}: {why}", at.display()));
    if in_own_folders(&grants_dir(paths), &Path::new(TAKEN_BACK).join(format!("{harness}.json"))).map_err(|why| refused(&why))?.is_none() {
        return Ok(TakenBack::default());
    }
    match std::fs::symlink_metadata(&at) {
        Ok(meta) if meta.is_file() && !pill_platform::sealed_root::is_link(&meta) => {}
        Ok(_) => return Err(refused(&"not a file of its own")),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(TakenBack::default()),
        Err(err) => return Err(refused(&err)),
    }
    let note = std::fs::read(&at).map_err(|err| refused(&err))?;
    serde_json::from_slice(&note).map_err(|err| Unread::Corrupt(format!("{}: {err}", at.display())))
}

fn read_taken_back(paths: &Paths, harness: &str) -> Result<TakenBack, String> {
    look_at_taken_back(paths, harness).map_err(|(Unread::Corrupt(why) | Unread::Refused(why))| why)
}

/// Where the note of what was taken back from `harness` is a file that holds
/// none, begins it again: put aside (`<harness>.json.corrupt`, the last such
/// alone), so what is taken back from now is noted again. What it said is
/// lost, so every copy goes first, as none can be told from the hub's any
/// more; where one cannot, nothing is begun again (`pre_swept`: every one is
/// gone already). Claude Code has none ([`Copied`]). The shared sign-in is
/// left as it is: it may be the person's only one. Nothing for a harness that
/// has no such note ([`is_noted_by_digest`]).
///
/// Done only where a grant is taken back, a held one's digests are begun
/// again, or the sandbox sleeps: whatever only asks what was taken back
/// ([`is_taken_back`], [`is_hubs_left`]) holds everything back meanwhile.
/// An error, and nothing done, where it cannot be read for another reason
/// ([`Unread::Refused`]), or a folder it is in is a link: what is there is
/// not the node's to move. One put aside is known here from then
/// ([`Fence::begun_again`]), for whatever comes after. Under [`WRITING`].
fn repair_corrupt_taken_back(paths: &Paths, harness: &str, pre_swept: bool) -> Result<(), String> {
    if !is_noted_by_digest(harness) {
        return Ok(());
    }
    let why = match look_at_taken_back(paths, harness) {
        Ok(_) => return Ok(()),
        Err(Unread::Refused(why)) => return Err(why),
        Err(Unread::Corrupt(why)) => why,
    };
    let at = taken_back_path(paths, harness)?;
    if !pre_swept && let Some(copied) = Copied::of(harness) {
        sweep_copies(paths, copied, std::slice::from_ref(&harness.to_owned()), Sweep::Every)?;
    }
    tracing::warn!(harness = %harness, "what was taken back could not be read, so it is put aside and noted afresh: {why}");
    std::fs::rename(&at, at.with_extension("json.corrupt")).map_err(|err| format!("{}: could not be put aside: {err}", at.display()))?;
    mark_begun_again(paths, harness);
    Ok(())
}

/// Notes `digests` as taken back from `harness`, the oldest let go past
/// [`MOST_DIGESTS`], never one of these. `pre_swept`: every copy is gone
/// already ([`repair_corrupt_taken_back`]). Under [`WRITING`].
fn note_taken_back(paths: &Paths, harness: &str, digests: &BTreeSet<String>, pre_swept: bool) -> Result<(), String> {
    if !is_noted_by_digest(harness) || digests.is_empty() {
        return Ok(());
    }
    repair_corrupt_taken_back(paths, harness, pre_swept)?;
    let mut noted = read_taken_back(paths, harness)?;
    // One taken back again is among the newest again.
    noted.digests.retain(|digest| !digests.contains(digest));
    noted.digests.extend(digests.iter().cloned());
    let over = noted.digests.len().saturating_sub(MOST_DIGESTS.max(digests.len()));
    noted.digests.drain(..over);
    let body = serde_json::to_value(&noted).map_err(|err| err.to_string())?;
    write_private(paths, &grants_dir(paths), &taken_back_path(paths, harness)?, &format!("{body:#}\n")).map(drop)
}

/// Whether a sign-in file of `harness`'s that reads `text` holds a
/// credential of the hub's taken back from it: never the harness's own to
/// keep. So too, whatever it reads, where what was taken back cannot be
/// read. Never for Antigravity, whose leases are known by their shape.
/// Under [`with_write_lock`].
///
/// Asked of a copy in a mode's or a thread's home, so told by its access
/// token alone, as [`Copied::is_persons_own`] tells one: a refresh token or
/// an API key put beside a token the hub took back makes it no one's own,
/// and letting a copy go costs the person nothing their shared home holds.
/// Of the shared sign-in itself, which may be their only one, the opposite
/// is asked ([`is_hubs_left`], [`clear_revoked_shared`]).
pub(crate) fn is_taken_back(paths: &Paths, harness: &str, text: &str) -> bool {
    let Some(copied @ (Copied::Codex | Copied::Muse)) = Copied::of(harness) else { return false };
    let (Ok(noted), Ok(held)) = (read_taken_back(paths, harness), read_held(paths, harness)) else { return true };
    // A take-back not done yet has them in its own note still.
    copied.credential_in(text).map(|credential| digest_of(&credential)).is_some_and(|digest| noted.digests.contains(&digest) || held.is_some_and(|held| held.granted_digests.contains(&digest)))
}

/// Whether the sign-in at `target`, which reads `text` and which a grant is
/// about to be written over, is one the hub granted before, left there:
/// never kept to be put back as the person's own. A Codex sign-in with a
/// refresh token or an API key, or a Claude Code one with a refresh token, is
/// the person's whatever its access token ([`hubs_credential_in`]): the hub
/// grants neither, and writing over it would lose their own sign-in (a copy
/// is told more strictly: [`is_taken_back`]). An error where what
/// was taken back cannot be read: it may be the person's only one, so it is
/// not written over then. Under [`WRITING`].
fn is_hubs_left(paths: &Paths, harness: &str, home: &Path, target: &Path, text: &str, held: &Held) -> Result<bool, String> {
    if !is_noted_by_digest(harness) || !is_sign_in_at(harness, home, target) {
        return Ok(false);
    }
    let Some(digest) = hubs_credential_in(harness, text).map(|credential| digest_of(&credential)) else { return Ok(false) };
    Ok(held.granted_digests.contains(&digest) || read_taken_back(paths, harness)?.digests.contains(&digest))
}

/// What `harness`'s shared sign-in reads, and where it is: none where there
/// is none, nor a file of its own (a link among that), nor text. An error
/// where it, or a folder on the way to it, cannot be looked at, or that
/// folder is a link ([`in_own_folders`]). So too, where it is to be `whole`,
/// for one that is neither blank nor a JSON object, half written say: whose
/// it is cannot be told, and only the person can mend it.
fn shared_sign_in(paths: &Paths, harness: &str, whole: bool) -> Result<Option<(PathBuf, String)>, String> {
    let Some(sign_in) = sign_in_path(harness) else { return Ok(None) };
    let Some(at) = in_own_folders(&paths.harness_home(harness)?, Path::new(sign_in))? else { return Ok(None) };
    let said = |err: std::io::Error| if err.kind() == std::io::ErrorKind::NotFound { Ok(None) } else { Err(format!("{}: {err}", at.display())) };
    match std::fs::symlink_metadata(&at) {
        Ok(meta) if meta.is_file() && !pill_platform::sealed_root::is_link(&meta) => {}
        Ok(_) => return Ok(None),
        Err(err) => return said(err),
    }
    let body = match std::fs::read(&at) {
        Ok(body) => body,
        Err(err) => return said(err),
    };
    if whole {
        object_in(&body).map_err(|why| format!("{}: {why}; left as it is: fix or remove that file, then sign in again", at.display()))?;
    }
    Ok(String::from_utf8(body).ok().map(|text| (at, text)))
}

/// Whether nothing at all is where `harness` reads its shared sign-in: not a
/// link, nor a folder, which [`shared_sign_in`] passes over the same. An error
/// where that cannot be looked at.
fn is_shared_sign_in_gone(paths: &Paths, harness: &str) -> Result<bool, String> {
    let Some(sign_in) = sign_in_path(harness) else { return Ok(false) };
    let Some(at) = in_own_folders(&paths.harness_home(harness)?, Path::new(sign_in))? else { return Ok(true) };
    match std::fs::symlink_metadata(&at) {
        Ok(_) => Ok(false),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(err) => Err(format!("{}: {err}", at.display())),
    }
}

/// Whether the sign-in at `target`, which reads `text` and which a grant is
/// about to be written over, is neither blank nor a JSON object, half written
/// say: no one can sign in with it, so it is not kept as the person's own.
/// Only of a harness whose grants are noted by digest ([`is_noted_by_digest`]).
fn is_half_written(harness: &str, home: &Path, target: &Path, text: &str) -> bool {
    is_noted_by_digest(harness) && is_sign_in_at(harness, home, target) && object_in(text.as_bytes()).is_err()
}

/// Why it is not known whether a credential taken back is where its harness
/// reads its sign-in: nothing says it is, unlike one that could not go
/// ([`clear_revoked_shared`]).
fn unchecked(why: String) -> String {
    format!("whether a sign-in that was taken back is still there could not be checked: {why}")
}

/// `why` put in `failed` as `said` says it, unless one there says it already.
fn say_once(failed: &mut Vec<String>, why: &str, said: impl FnOnce(&str) -> String) {
    if !failed.iter().any(|one| one.contains(why)) {
        failed.push(said(why));
    }
}

/// Where a take-back put `harness`'s sign-in back though its note could not
/// say so (`left` of `on_disk`, [`left_of`]), and the hub's credential is
/// there again, written since by a process still running on it: the file, as
/// the note names it, which alone still has what the person had before. Told
/// by its digest ([`is_hubs_left`]), and Codex's by its shape too
/// ([`is_codex_grant_copy`]), as an earlier node's note has none: a sign-in
/// the person made since is never one. None where what the note has is itself
/// the hub's: that goes as any does ([`clear_revoked_shared`]). An error
/// where it cannot be told: a file that is no JSON object, or, what was
/// taken back begun again since ([`Fence::begun_again`]), one that may be the
/// hub's ([`may_be_hubs`]) where the note has a sign-in of the person's to
/// lose. That one removed, as the error asks, the note's is put back: the file
/// is named here too, but only while that error holds the harness back, never
/// where the person signed out of one that ran, nor where the note's may be
/// the hub's too ([`Kept::is_unverified`]): removed, that one stays so. A link
/// or a folder in its place is no removal: an error still. Under [`WRITING`].
fn written_again_since(paths: &Paths, harness: &str, on_disk: &Held, left: &Held) -> Result<Option<String>, String> {
    if !is_noted_by_digest(harness) {
        return Ok(None);
    }
    let home = paths.harness_home(harness)?;
    let Some((key, kept)) = on_disk.kept.iter().find(|(key, _)| !left.kept.contains_key(*key) && is_shared_sign_in(harness, &home, Path::new(key))) else { return Ok(None) };
    let at = Path::new(key);
    let is_hubs = |text: &str| Ok::<_, String>((Copied::of(harness) == Some(Copied::Codex) && is_codex_grant_copy(text)) || is_hubs_left(paths, harness, &home, at, text, left)?);
    let before = match kept {
        Kept::File { body, .. } => body.clone(),
        Kept::Key { key, value } => value.as_ref().map(|value| Value::Object(Map::from_iter([(key.clone(), value.clone())])).to_string()),
    };
    let Some((_, text)) = shared_sign_in(paths, harness, true)? else {
        if kept.is_unverified() || !is_begun_again(paths, harness) || !is_marked_not_put_back(paths, harness) || before.map_or(Ok(true), |before| is_hubs(&before))? {
            return Ok(None);
        }
        if is_shared_sign_in_gone(paths, harness)? {
            return Ok(Some(key.clone()));
        }
        return Err(format!("{}: {UNTOLD}, and it is not a file of its own, so it is not looked at: remove it, then try again", at.display()));
    };
    if is_hubs(&text)? {
        let kept_hubs = before.map_or(Ok(false), |before| is_hubs(&before))?;
        return Ok((!kept_hubs).then(|| key.clone()));
    }
    if is_begun_again(paths, harness)
        && !text.trim().is_empty()
        && may_be_hubs(harness, &text)
        && let Some(before) = before
        && !is_hubs(&before)?
    {
        // The very one the note has, put back already: nothing to lose, and
        // put back once more it settles what it can.
        let as_kept = match kept {
            Kept::File { .. } => before == text,
            Kept::Key { key, value } => object_in(text.as_bytes()).is_ok_and(|object| object.get(key) == value.as_ref()),
        };
        if as_kept {
            return Ok(Some(key.clone()));
        }
        let then = if kept.is_unverified() { "remove that file, try again, then sign in again" } else { "remove that file, then try again, and the sign-in from before the hub's is put back" };
        return Err(format!("{}: {UNTOLD}, so whose it is cannot be told; left as it is: {then}", at.display()));
    }
    Ok(None)
}

/// Takes away `harness`'s shared sign-in where no grant is held and it is a
/// credential of the hub's taken back before: written there again, straight
/// into the shared home, by a process still running on it (Muse Code, Claude
/// Code; Codex on Unix, through its link). Codex's and Claude Code's only as
/// the hub writes it, as [`is_hubs_left`] tells it: one with a refresh token
/// (or Codex's with an API key) is the person's whatever its access token,
/// and is never taken away (a copy is told more strictly:
/// [`is_taken_back`]). Of Claude Code's file its sign-in's key alone goes:
/// the rest (its `mcpOAuth`) is the person's. Where a note that is stuck
/// still has what the person had before, that is put back instead
/// ([`written_again_since`]). Only a file of its own, and never
/// where what was taken back cannot be read: that is said by what notes it
/// ([`note_taken_back`]). Says whether it took one away; an error where one
/// was found and could not go, or, said apart ([`unchecked`]), it could not
/// be looked at ([`shared_sign_in`]), a folder on the way to it that is a
/// link among that: a grant may have been written through one that stays in
/// the home. Under [`WRITING`].
fn clear_revoked_shared(paths: &Paths, harness: &str) -> Result<bool, String> {
    if !is_noted_by_digest(harness) {
        return Ok(false);
    }
    // What the note still has of the take-back that left it, which may not
    // have been noted as taken back.
    let noted = match read_held(paths, harness).map(|held| held.map(|held| (left_of(paths, harness, &held), held))) {
        Ok(None) => None,
        // What an earlier take-back left to do alone: nothing is held,
        // though the note may not say so ([`Fence::unnoted`]).
        Ok(Some((left, held))) if left.is_left_over() => Some((left, held)),
        _ => return Ok(false),
    };
    let taken_back: BTreeSet<String> = match read_taken_back(paths, harness) {
        Ok(taken) => taken.digests.into_iter().chain(noted.iter().flat_map(|(left, _)| left.granted_digests.iter().cloned())).collect(),
        Err(why) => {
            tracing::warn!(harness = %harness, "whether the shared sign-in was taken back is not known: {why}");
            return Ok(false);
        }
    };
    if taken_back.is_empty() {
        return Ok(false);
    }
    // The rest of Claude Code's file is the person's: never passed over, nor
    // written over, where it cannot be read.
    let Some((shared, text)) = shared_sign_in(paths, harness, is_claude_code(harness)).map_err(unchecked)? else { return Ok(false) };
    if !hubs_credential_in(harness, &text).is_some_and(|credential| taken_back.contains(&digest_of(&credential))) {
        return Ok(false);
    }
    if let Some((left, on_disk)) = &noted
        && written_again_since(paths, harness, on_disk, left).map_err(unchecked)?.is_some()
    {
        return put_back_held(paths, harness, on_disk, std::slice::from_ref(&harness.to_owned())).map(|()| true);
    }
    let still_there = |why: String| format!("a sign-in that was taken back is still there: {why}");
    let home = paths.harness_home(harness).map_err(unchecked)?;
    if is_claude_code(harness) {
        let mut object = object_in(text.as_bytes()).map_err(|why| unchecked(format!("{}: {why}", shared.display())))?;
        object.remove(CLAUDE_SIGN_IN_KEY);
        write_private(paths, &home, &shared, &format!("{:#}\n", Value::Object(object))).map_err(still_there)?;
        tracing::info!(harness = %harness, "a sign-in taken back before was in the shared home again: taken out of its file");
        return Ok(true);
    }
    // Windows' links to it first; the file itself goes whatever came of
    // that. A link left is a copy from then: let go by what it holds
    // ([`is_taken_back`]) before a run reads it, and as the sandbox sleeps.
    let mut failed: Vec<String> = crate::settings::unlink_shared(paths, &home, &shared).err().into_iter().collect();
    match std::fs::remove_file(&shared) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => failed.push(format!("{}: {err}", shared.display())),
        _ => {}
    }
    if !failed.is_empty() {
        return Err(still_there(failed.join("; ")));
    }
    tracing::info!(harness = %harness, "a sign-in taken back before was in the shared home again: taken away");
    Ok(true)
}

/// Notes in `held` the digest of the credential `grant` writes, before it is
/// written: what a copy of it is known by once it is taken back. `noted`:
/// there was a note before this grant.
///
/// A note with none (an earlier node's) cannot tell the hub's copies from
/// before: every copy goes first (none is the harness's own to keep while a
/// grant is held; Claude Code has none), and until that is done none is
/// noted, so a take-back still takes every one for the hub's. So too, once
/// there are [`MOST_DIGESTS`], to begin them again: those let go are noted as
/// taken back first ([`note_taken_back`]), as a process still running on one
/// may write it again, and all are kept where they cannot be. Under
/// [`WRITING`].
fn note_granted(paths: &Paths, harness: &str, home: &Path, grant: &HarnessGrant, noted: bool, held: &mut Held) {
    let Some(sign_in) = sign_in_path(harness).filter(|_| is_noted_by_digest(harness)) else { return };
    let granted: Vec<String> = grant
        .files
        .iter()
        .filter(|file| grant_target(paths, harness, &file.path).is_ok_and(|target| is_sign_in_at(harness, home, &target)))
        .filter_map(|file| match &file.write {
            GrantWrite::Whole { body } | GrantWrite::IfAbsent { body } => credential_in(harness, body),
            GrantWrite::Key { key, value } if is_claude_code(harness) && key == CLAUDE_SIGN_IN_KEY => claude_grant_token(value),
            GrantWrite::Key { .. } => None,
        })
        .map(|credential| digest_of(&credential))
        .collect();
    if granted.iter().all(|digest| held.granted_digests.contains(digest)) {
        return;
    }
    let untold = noted && held.granted_digests.is_empty();
    if untold || held.granted_digests.len() >= MOST_DIGESTS {
        let swept = match Copied::of(harness) {
            Some(copied) => sweep_copies(paths, copied, std::slice::from_ref(&harness.to_owned()), Sweep::Every),
            None => Ok(()),
        };
        match swept {
            Ok(()) => {
                // The grant held till now, which a process of the harness's
                // may still write.
                let current = (!held.account.trim().is_empty())
                    .then(|| home.join(sign_in))
                    .and_then(|at| std::fs::read_to_string(at).ok())
                    .and_then(|text| credential_in(harness, &text))
                    .map(|credential| digest_of(&credential));
                let retiring: BTreeSet<String> = held.granted_digests.iter().filter(|digest| current.as_ref() != Some(*digest) && !granted.contains(digest)).cloned().collect();
                match note_taken_back(paths, harness, &retiring, true) {
                    Ok(()) => held.granted_digests = current.into_iter().collect(),
                    Err(why) => tracing::warn!(harness = %harness, "the grants before could not be noted as taken back, so they are kept with the one held: {why}"),
                }
            }
            Err(why) => {
                tracing::warn!(harness = %harness, "copies of an earlier grant may be left: {why}");
                if untold {
                    return;
                }
            }
        }
    }
    held.granted_digests.extend(granted);
}

/// Puts back what `harness`'s grants wrote over (`held`, its note under
/// that very name), takes away every copy of its sign-in the hub granted
/// (Antigravity's in the homes of each of `agy`), and lets the note go: the
/// grant is no longer held. Each step is done whatever came of another, and
/// everything that failed is said; the note is then kept for the next try,
/// with what is left to do alone. A file put back is the person's own again,
/// never written over nor taken away by that try, even where Windows' links
/// to the one taken back are left: only those are looked for again
/// ([`Held::links_left`]). What was granted is noted as taken back first
/// ([`note_taken_back`]), as the note that says it goes; where the note says
/// none (an earlier node's), what was taken back is still begun again where
/// it holds no note ([`repair_corrupt_taken_back`]). A note that can be
/// neither let go nor written is known here for what was done of it
/// ([`left_of`]); a sign-in put back then that is the hub's again since is
/// put back once more ([`written_again_since`]), and where that cannot be
/// told the note, which alone has what the person had before, is left as it
/// is. Under [`WRITING`].
fn put_back_held(paths: &Paths, harness: &str, held: &Held, agy: &[String]) -> Result<(), String> {
    put_back_noting(paths, harness, held, agy, &mut false)
}

/// [`put_back_held`], noting in `own_again` whether the harness's shared
/// sign-in was put back now as it was before the grants, whatever came of
/// the rest: never one that may be the hub's ([`Kept::is_unverified`]), over
/// which what was begun again is not settled.
fn put_back_noting(paths: &Paths, harness: &str, held: &Held, agy: &[String], own_again: &mut bool) -> Result<(), String> {
    let home = paths.harness_home(harness)?;
    let on_disk = held;
    let left = left_of(paths, harness, on_disk);
    let noted = if left.granted_digests.is_empty() { repair_corrupt_taken_back(paths, harness, false) } else { note_taken_back(paths, harness, &left.granted_digests, false) };
    let mut failed: Vec<String> = noted.err().into_iter().collect();
    // Before the note may go, or be written to say less.
    let again = written_again_since(paths, harness, on_disk, &left).map_err(unchecked);
    if let Ok(Some(key)) = &again {
        note_written_again(paths, harness, key);
    }
    let not_told = again.is_err();
    failed.extend(again.err());
    let held = &left_of(paths, harness, on_disk);
    let mut kept = BTreeMap::new();
    let mut links_left = BTreeSet::new();
    for (path, before) in &held.kept {
        let done = put_back(paths, &home, Path::new(path), before);
        if done.is_ok() && is_shared_sign_in(harness, &home, Path::new(path)) {
            if before.is_unverified() {
                mark_begun_again(paths, harness);
            } else {
                *own_again = true;
            }
        }
        match done {
            Ok(None) => {}
            Ok(Some(why)) => {
                failed.push(why);
                links_left.insert(path.clone());
            }
            Err(why) => {
                failed.push(why);
                kept.insert(path.clone(), before.clone());
            }
        }
    }
    // Those put back by an earlier try; the ones put back now looked for
    // their links already.
    for path in held.links_left.iter().filter(|path| !held.kept.contains_key(*path)) {
        if let Err(why) = crate::settings::clear_old_links(paths, &home, Path::new(path)) {
            failed.push(why);
            links_left.insert(path.clone());
        }
    }
    // OpenCode's staging file is the hub's alone, whatever was there
    // before it: gone, so nothing of it is handed to OpenCode again.
    let staged = if opencode::is_opencode(harness) { opencode::remove_staging(paths, harness).err() } else { None };
    // Nothing of the grant is where its harness reads it: only copies of it,
    // or links to it, may be left, and the harness runs on its own sign-in.
    let put_back = kept.is_empty() && staged.is_none();
    // Unless none could tell whose is there as a sandbox slept, and it may
    // be the hub's still.
    let was_untold = is_untold(paths, harness);
    let untold = if was_untold && !*own_again { none_of_the_hubs_left(paths, harness, UNTOLD).err() } else { None };
    if *own_again || (was_untold && untold.is_none()) {
        mark_told(paths, harness);
    } else if !not_told {
        // No run is held back for that alone.
        settle_begun_again(paths, harness);
    }
    // Known whatever comes of the note below.
    mark_not_put_back(paths, harness, !put_back || not_told || untold.is_some());
    // Said once, where the note could not be told by already.
    let untold = untold.filter(|_| !failed.iter().any(|why| why.contains(UNTOLD)));
    failed.extend(staged.into_iter().chain(untold));
    // After the files: the shared sign-in, by then the person's own, is told
    // from a copy by what it is.
    // Not again where an earlier try put back every file and took every copy
    // away: a copy there now is the person's, which an earlier node's note
    // (no digests) could not tell.
    let swept = if left.is_left_over() && !left.unswept {
        Ok(())
    } else if is_antigravity(harness) {
        sweep_copies(paths, Copied::Antigravity, agy, Sweep::Every)
    } else {
        sweep_held(paths, harness, held)
    };
    let unswept = swept.is_err();
    failed.extend(swept.err());
    let at = held_path(paths, harness)?;
    if failed.is_empty() {
        match std::fs::remove_file(&at) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => failed.push(format!("{}: {err}", at.display())),
            _ => {
                forget_unnoted(paths, harness);
                return Ok(());
            }
        }
    }
    let was = if put_back { Held::default() } else { held.clone() };
    let left = Held { kept, unswept, links_left, granted_digests: held.granted_digests.clone(), taken_back: !put_back, ..was };
    if not_told {
        note_here(paths, harness, on_disk, left);
        return Err(failed.join("; "));
    }
    match note_of(&left).and_then(|note| write_private(paths, &grants_dir(paths), &at, &note)) {
        Ok(_) => drop(forget_unnoted(paths, harness)),
        Err(why) => {
            note_here(paths, harness, on_disk, left);
            failed.push(why);
        }
    }
    Err(failed.join("; "))
}

/// Where `harness` reads its sign-in as a grant writes it, in its home (for
/// OpenCode, the staging file it is handed over from). None for a harness
/// with no grants.
pub(crate) fn sign_in_path(harness: &str) -> Option<&'static str> {
    Copied::of(harness).map(Copied::sign_in).or_else(|| sign_in_file(harness).map(|file| file.path))
}

/// Whether a sign-in file of `harness`'s that reads `text` may hold a
/// credential of the hub's, by its shape alone. Never one of Codex's or
/// Claude Code's with a refresh token (or Codex's with an API key), which
/// the hub keeps to itself, nor one with no credential where the hub writes
/// it. Any of Antigravity's may, and what cannot be told.
fn may_be_hubs(harness: &str, text: &str) -> bool {
    let Ok(Value::Object(whole)) = serde_json::from_str::<Value>(text) else { return true };
    match Copied::of(harness) {
        Some(Copied::Codex) => is_codex_grant_copy(text),
        Some(Copied::Muse) => muse_key_of(text).is_some(),
        Some(Copied::Antigravity) => true,
        None if is_claude_code(harness) => whole.get(CLAUDE_SIGN_IN_KEY).is_some_and(|own| !has_refresh_token(own)),
        None => true,
    }
}

/// Whether `harness` (any name of it) is Claude Code.
fn is_claude_code(harness: &str) -> bool {
    pill_proto::api::harness_id(harness) == "claude-code"
}

/// The key of Claude Code's `.credentials.json` that holds its sign-in; the
/// others (its `mcpOAuth`) are the person's own.
const CLAUDE_SIGN_IN_KEY: &str = "claudeAiOauth";

/// Whether `own`, a sign-in of Claude Code's ([`CLAUDE_SIGN_IN_KEY`]), has a
/// refresh token: the person's own then, never the hub's, which keeps its.
fn has_refresh_token(own: &Value) -> bool {
    own.get("refreshToken").and_then(Value::as_str).is_some_and(|refresh| !refresh.trim().is_empty())
}

/// The access token of `own`, a sign-in of Claude Code's, where the hub may
/// have granted it: none of one with a refresh token.
fn claude_grant_token(own: &Value) -> Option<String> {
    let token = own.get("accessToken").and_then(Value::as_str).map(str::trim).filter(|token| !token.is_empty())?;
    (!has_refresh_token(own)).then(|| token.to_owned())
}

/// Whether what the hub grants `harness` is noted by its digests
/// ([`Held::granted_digests`], [`TakenBack`]), so one its harness writes again
/// once it is taken back is known: Codex's, Codex Security's, Muse Code's and
/// Claude Code's. Never Antigravity's, whose leases are known by their shape.
fn is_noted_by_digest(harness: &str) -> bool {
    matches!(Copied::of(harness), Some(Copied::Codex | Copied::Muse)) || is_claude_code(harness)
}

/// Whether `target`, in `harness`'s `home`, is where it reads its sign-in.
fn is_sign_in_at(harness: &str, home: &Path, target: &Path) -> bool {
    match Copied::of(harness) {
        Some(_) => crate::settings::sign_in_of(home, target).is_some(),
        None => sign_in_path(harness).is_some_and(|at| *target == home.join(at)),
    }
}

/// Whether `at` is `harness`'s shared sign-in itself ([`sign_in_path`]).
fn is_shared_sign_in(harness: &str, home: &Path, at: &Path) -> bool {
    sign_in_path(harness).is_some_and(|sign_in| *at == home.join(sign_in))
}

/// The credential a sign-in file of `harness`'s that reads `text` has where
/// the hub grants it ([`Copied::credential_in`], [`claude_grant_token`]).
fn credential_in(harness: &str, text: &str) -> Option<String> {
    match Copied::of(harness) {
        Some(copied) => copied.credential_in(text),
        None if is_claude_code(harness) => claude_grant_token(serde_json::from_str::<Value>(text).ok()?.get(CLAUDE_SIGN_IN_KEY)?),
        None => None,
    }
}

/// [`credential_in`] of `harness`'s shared sign-in, none where that is the
/// person's own whatever its access token: Codex's or Claude Code's with a
/// refresh token, or Codex's with an API key, neither of which the hub
/// grants.
fn hubs_credential_in(harness: &str, text: &str) -> Option<String> {
    credential_in(harness, text).filter(|_| Copied::of(harness) != Some(Copied::Codex) || is_codex_grant_copy(text))
}

/// Why whether a sign-in is the hub's is not known ([`none_of_the_hubs_left`]):
/// what the harness had before is not, or what was taken back is not.
const NOTE_GONE: &str = "the note of what it had before is gone";
const UNTOLD: &str = "what was taken back could not be read";

/// An error where `harness`'s shared sign-in may be the hub's
/// ([`may_be_hubs`]), or whether it is cannot be told, `lost` saying why
/// nothing else tells. Never read through a link, nor anything but a file;
/// left as it is.
fn none_of_the_hubs_left(paths: &Paths, harness: &str, lost: &str) -> Result<(), String> {
    let said = |what: String| Err(format!("{harness}'s sign-in from the hub was taken back, but {lost}, {what}"));
    let Some(sign_in) = sign_in_path(harness) else { return said("so whether it is still there is not known".to_owned()) };
    let home = paths.harness_home(harness)?;
    let at = home.join(sign_in);
    let looked = in_own_folders(&home, Path::new(sign_in)).and_then(|there| match there.map(std::fs::symlink_metadata) {
        Some(Ok(meta)) if meta.is_file() && !pill_platform::sealed_root::is_link(&meta) => text_of(&at).map(Ok),
        Some(Ok(_)) => Ok(Err(())),
        Some(Err(err)) if err.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {err}", at.display())),
        _ => Ok(Ok(None)),
    });
    match looked {
        Ok(Ok(Some(text))) if may_be_hubs(harness, &text) => said(format!("and {} may still hold it: remove that file, try again, then sign in again", at.display())),
        Ok(Ok(_)) => Ok(()),
        Ok(Err(())) => said(format!("and {} is not a file of its own, so it is not looked at: remove it, then try again", at.display())),
        Err(why) => said(format!("and whether it is still there could not be checked: {why}")),
    }
}

/// A take-back of `harness`'s that left a file the grant's
/// ([`Fence::not_put_back`]) and whose note is gone since: let go by hand,
/// as the error of one that cannot be read names it. What the file held
/// before is lost with it, so it is never put back; nor is it taken away, as
/// it may be the person's by now. Done once the harness's sign-in is gone or
/// cannot be the hub's ([`may_be_hubs`]), and every copy is gone, as none
/// can be told from the hub's any more (OpenCode's staging file, the hub's
/// alone, is taken away here). Says whether there was one to settle; an
/// error while its credential may be there, so no run is on the account
/// till then, or till a grant is written. Under [`WRITING`].
fn settle_gone_note(paths: &Paths, harness: &str) -> Result<bool, String> {
    if !is_marked_not_put_back(paths, harness) {
        return Ok(false);
    }
    if is_antigravity(harness) {
        antigravity_ccpa_proxy::revoke(paths);
    }
    if opencode::is_opencode(harness) {
        opencode::remove_staging(paths, harness)?;
    }
    clear_revoked_shared(paths, harness)?;
    none_of_the_hubs_left(paths, harness, if is_untold(paths, harness) { UNTOLD } else { NOTE_GONE })?;
    if let Some(copied) = Copied::of(harness) {
        sweep_copies(paths, copied, std::slice::from_ref(&harness.to_owned()), Sweep::Every)?;
    }
    mark_not_put_back(paths, harness, false);
    mark_told(paths, harness);
    forget_unnoted(paths, harness);
    tracing::info!(harness = %harness, "nothing is left of a grant taken back whose note is gone");
    Ok(true)
}

/// What a take-back of `harness`'s left behind (copies, links, or its note
/// alone, which could not be let go) tried again,
/// where its files are put back and no grant is held since: on a turn with
/// no grant, or before a sign-in the harness wrote is kept, as no other
/// take-back may ever come (a node away from its hub). Best effort: what is
/// left still is said, and noted for the next. Nothing noted: nothing more
/// than a look for the note. Under [`WRITING`].
pub(crate) fn retry_pending_cleanup(paths: &Paths, harness: &str) {
    let Ok(Some(held)) = read_held(paths, harness) else { return };
    if !held.is_left_over() {
        return;
    }
    if let Err(why) = put_back_held(paths, harness, &held, std::slice::from_ref(&harness.to_owned())) {
        tracing::warn!(harness = %harness, "what a grant taken back left is still there: {why}");
    }
}

/// A take-back of `harness`'s that could not put back every file
/// ([`is_put_back_pending`]) tried again, on a turn with no grant. Says
/// whether there was one to try; an error where a file is still the
/// grant's, or where the note cannot be read, which may say so: no run may
/// be on its account then. So too where the note is gone, till nothing of
/// the grant is left ([`settle_gone_note`]); what was begun again of Muse
/// Code's is settled then too, where it can be ([`settle_begun_again`]). Never one for a grant held,
/// which such a turn runs on. Copies or links left alone are none: the harness reads its own
/// sign-in by then, and they are noted for the next try
/// ([`retry_pending_cleanup`]). Under [`WRITING`].
fn retry_put_back(paths: &Paths, harness: &str) -> Result<bool, String> {
    // A name no home can have never had a grant.
    if paths.harness_home(harness).is_err() {
        return Ok(false);
    }
    let held = match read_held(paths, harness) {
        Ok(Some(held)) if is_put_back_pending(paths, harness, &held) => held,
        Ok(Some(_)) => return Ok(false),
        Ok(None) => {
            let settled = settle_gone_note(paths, harness)?;
            settle_begun_again(paths, harness);
            return Ok(settled);
        }
        Err(why) => return Err(format!("whether {harness}'s sign-in from the hub was taken back cannot be read: {why}")),
    };
    if is_antigravity(harness) {
        // As its take-back did, whatever was handed to its proxy since.
        antigravity_ccpa_proxy::revoke(paths);
        demote_proxied_account(&held.account);
    }
    let Err(why) = put_back_held(paths, harness, &held, std::slice::from_ref(&harness.to_owned())) else {
        tracing::info!(harness = %harness, "a grant taken back before is put back now; the harness's own sign-in, if it had one, is back");
        return Ok(true);
    };
    // Its note says what is left; one that cannot be read, that all may be.
    match read_held(paths, harness) {
        // What is there may be the hub's, whatever was put back.
        _ if is_untold(paths, harness) => return Err(why),
        // No file is left to put back, but whose is there is not known.
        Ok(Some(held)) if is_marked_not_put_back(paths, harness) && left_of(paths, harness, &held).is_left_over() => return Err(why),
        // Every file is put back, but what was granted may not be noted as
        // taken back: not known for the hub's, were it written there again.
        Ok(Some(held)) if is_put_back_pending(paths, harness, &held) && left_of(paths, harness, &held).is_left_over() => {
            return Err(format!("{harness}'s sign-in from the hub was taken back and what it had before is back, but that could not be noted yet: {why}"));
        }
        Ok(Some(held)) if !is_put_back_pending(paths, harness, &held) => {}
        Ok(None) => {}
        Ok(Some(_)) | Err(_) => return Err(format!("{harness}'s sign-in from the hub was taken back, but what it had before could not be put back yet: {why}")),
    }
    tracing::warn!(harness = %harness, "what a grant taken back left is still there: {why}");
    Ok(true)
}

/// Whether `harness` (any name of it) is Antigravity.
fn is_antigravity(harness: &str) -> bool {
    pill_proto::api::harness_id(harness) == "antigravity"
}

/// Where Antigravity's server reads its sign-in, in its home.
const ANTIGRAVITY_SIGN_IN: &str = ".gemini/antigravity-acp/acp_token.json";
/// Its file's name, and the start of the name of one its credential store
/// writes beside it (`acp_token.json.<random>.tmp`).
const ANTIGRAVITY_TOKEN: &str = "acp_token.json";

/// An Antigravity lease its Cloud Code proxy serves ([`proxied_lease`]):
/// the file its `acp_token.json` is written with, and what the proxy is
/// handed of it.
struct ProxiedLease {
    /// `acp_token.json`, where it is written.
    target: PathBuf,
    /// The grant's own body, its `expiry` alone made
    /// [`antigravity_ccpa_proxy::SENTINEL_EXPIRY`].
    body: String,
    token: String,
    /// When the token really lapses (Unix ms): the grant's own
    /// `expires_at`, else its body's `expiry`; 0 where neither says.
    expires_at_ms: i64,
}

/// `grant` as a lease Antigravity's Cloud Code proxy serves, where it is
/// one: a leased account's ([`is_leased_account`]), the node's proxy
/// running, its `acp_token.json` written whole with an access token and no
/// refresh token. None for any other (a sign-in the hub keeps, with its
/// refresh token, is renewed by Antigravity itself).
fn proxied_lease(paths: &Paths, harness: &str, grant: &HarnessGrant) -> Option<ProxiedLease> {
    if !is_leased_account(&grant.account) || !antigravity_ccpa_proxy::is_active(paths) {
        return None;
    }
    let wanted = paths.harness_home(harness).ok()?.join(ANTIGRAVITY_SIGN_IN);
    let (target, body) = grant.files.iter().find_map(|file| match &file.write {
        GrantWrite::Whole { body } => grant_target(paths, harness, &file.path).ok().filter(|target| *target == wanted).map(|target| (target, body)),
        _ => None,
    })?;
    let Ok(Value::Object(mut token)) = serde_json::from_str::<Value>(body) else { return None };
    let (access, expires_at_ms) = lease_of_token(&token, grant.expires_at)?;
    token.insert("expiry".to_owned(), Value::String(antigravity_ccpa_proxy::SENTINEL_EXPIRY.to_owned()));
    Some(ProxiedLease { target, body: format!("{:#}\n", Value::Object(token)), token: access, expires_at_ms })
}

/// The access token of an Antigravity `acp_token.json` with no refresh
/// token, and when it lapses: `expires_at` (as the node noted it, or the
/// grant said), else its own `expiry` where that is not the sentinel; 0
/// (said) where neither is known, so the proxy holds it as lapsed. None
/// for one with a refresh token, or no access token.
fn lease_of_token(token: &Map<String, Value>, expires_at: Option<i64>) -> Option<(String, i64)> {
    let refresh = match token.get("refresh_token") {
        None | Some(Value::Null) => "",
        Some(Value::String(refresh)) => refresh.trim(),
        Some(_) => return None,
    };
    if !refresh.is_empty() {
        return None;
    }
    let access = ["token", "access_token"].iter().find_map(|key| token.get(*key).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()))?.to_owned();
    let expires_at_ms = expires_at
        .or_else(|| token.get("expiry").and_then(Value::as_str).filter(|expiry| *expiry != antigravity_ccpa_proxy::SENTINEL_EXPIRY).and_then(crate::past::rfc3339))
        .unwrap_or_else(|| {
            tracing::warn!("an Antigravity lease says no expiry: its proxy holds it as lapsed, and waits for the hub's next one");
            0
        });
    Some((access, expires_at_ms))
}

/// A thread's own home for Antigravity, in its folder
/// (`crate::harness_tools::hub_skills_env`'s `gemini-home`).
const GEMINI_OVERLAY: &str = "gemini-home";

/// Codex's sign-in, in its home and in each home that links it.
const CODEX_SIGN_IN: &str = "auth.json";

/// The harnesses whose sign-in is linked into homes of a mode's or a
/// thread's own, where one of them may write it over the link: a copy, which
/// a take-back must reach too. No other harness's sign-in is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Copied {
    Antigravity,
    /// Codex, and Codex Security.
    Codex,
    Muse,
}

impl Copied {
    const ALL: [Copied; 3] = [Copied::Antigravity, Copied::Codex, Copied::Muse];

    /// `harness`'s, by any name of it.
    fn of(harness: &str) -> Option<Copied> {
        match pill_proto::api::harness_id(harness).as_str() {
            "antigravity" => Some(Copied::Antigravity),
            "muse" => Some(Copied::Muse),
            id if id == "codex" || pill_proto::api::is_codex_security(id) => Some(Copied::Codex),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Copied::Antigravity => "Antigravity",
            Copied::Codex => "ChatGPT",
            Copied::Muse => "Muse",
        }
    }

    /// Where the grants' own is, in the harness's home.
    fn sign_in(self) -> &'static str {
        match self {
            Copied::Antigravity => ANTIGRAVITY_SIGN_IN,
            Copied::Codex => CODEX_SIGN_IN,
            Copied::Muse => MUSE_AUTH,
        }
    }

    /// The credential the hub grants, in a sign-in file of the harness's.
    /// None of Antigravity's is noted: every copy of its goes.
    fn credential_in(self, text: &str) -> Option<String> {
        match self {
            Copied::Antigravity => None,
            Copied::Codex => {
                let value: Value = serde_json::from_str(text).ok()?;
                value.pointer("/tokens/access_token").and_then(Value::as_str).map(str::trim).filter(|token| !token.is_empty()).map(str::to_owned)
            }
            Copied::Muse => muse_key_of(text),
        }
    }

    /// Whether a sign-in file that reads `text` is one the person signed in
    /// with themself: an object, of no credential of `granted` and not of
    /// the shape the hub writes. What cannot be told is not. Nor is a Codex
    /// one of a token of `granted` with a refresh token or an API key beside
    /// it, which in the shared home would be ([`is_hubs_left`]): this is
    /// asked of copies alone ([`is_taken_back`] says why).
    fn is_persons_own(self, text: &str, granted: &BTreeSet<String>) -> bool {
        serde_json::from_str::<Value>(text).is_ok_and(|value| value.is_object())
            && !(self == Copied::Codex && is_codex_grant_copy(text))
            && self.credential_in(text).is_none_or(|credential| !granted.contains(&digest_of(&credential)))
    }
}

/// Whether a Codex `auth.json` is of a grant of the hub's, never a sign-in
/// of the person's: an access token with no refresh token (in `tokens` or at
/// its top, as [`crate::ask::codex_holds_refresh_token`] looks for one) and
/// no API key (the hub keeps the refresh token). One that is not a JSON object says
/// nothing of it.
pub(crate) fn is_codex_grant_copy(text: &str) -> bool {
    let Ok(value) = serde_json::from_str::<Value>(text) else { return false };
    let empty = |at: &str| value.pointer(at).and_then(Value::as_str).is_none_or(|text| text.trim().is_empty());
    !empty("/tokens/access_token") && empty("/tokens/refresh_token") && empty("/refresh_token") && empty("/OPENAI_API_KEY")
}

/// Which copies [`sweep_copies`] takes away.
#[derive(Clone, Copy)]
enum Sweep<'a> {
    Every,
    /// Those of a grant of the hub's, by the digests noted of them: every
    /// one but a sign-in of the person's own ([`Copied::is_persons_own`]).
    /// With none noted (an earlier node's note), every one.
    Granted(&'a BTreeSet<String>),
}

/// The copies `held`'s grants may have left of `harness`'s sign-in taken
/// away ([`sweep_copies`]): Antigravity's every one, as its proxy's leases
/// are never the person's; Codex's and Muse Code's by what `held` granted
/// and by what was taken back before, the digests a long held grant let go
/// among it ([`note_granted`]). Every one where that cannot be read, as
/// none is then known for the person's own ([`is_taken_back`]). Nothing for
/// a harness that has none.
fn sweep_held(paths: &Paths, harness: &str, held: &Held) -> Result<(), String> {
    let Some(copied) = Copied::of(harness) else { return Ok(()) };
    let mut known = held.granted_digests.clone();
    let which = if copied == Copied::Antigravity {
        Sweep::Every
    } else if known.is_empty() {
        Sweep::Granted(&known)
    } else {
        match read_taken_back(paths, harness) {
            Ok(noted) => {
                known.extend(noted.digests);
                Sweep::Granted(&known)
            }
            Err(why) => {
                tracing::warn!(harness = %harness, "what was taken back before is not known, so every copy goes: {why}");
                Sweep::Every
            }
        }
    };
    sweep_copies(paths, copied, std::slice::from_ref(&harness.to_owned()), which)
}

/// Takes away the copies (`which`) of the sign-in of each of `harnesses`
/// (all of them `copied`'s) left as a file of its own, never a link, in its
/// homes of each mode and in the threads' own homes; with them, whatever
/// `which` says, those left half written beside it (`acp_token.json.*.tmp`)
/// and a link a node stopped part way left. Only the grants' own, in the
/// shared home, is a sign-in the harness reads; each of those homes links to
/// it. Muse Code's clean config roots ([`crate::signin::CleanConfig`]) hold a
/// copy too, looked for in their own folders alone. Says what could not be taken away, or looked at. Under [`WRITING`].
fn sweep_copies(paths: &Paths, copied: Copied, harnesses: &[String], which: Sweep<'_>) -> Result<(), String> {
    // Folders of the node's own it never uses through a link, so neither is
    // one swept through; the threads' folder may lie on another disk (as
    // [`crate::harness_tools::sign_in_links`] reads it).
    const NEVER_LINKED: [&str; 2] = [crate::harness_tools::CODEX_OVERLAYS, crate::harness_tools::MUSE_OVERLAYS];
    use crate::harness_tools::{CODEX_OVERLAYS, HUB_OVERLAYS, MUSE_OVERLAYS, THREADS, XDG_OVERLAY, codex_overlay_slot, in_real_folders, is_real_folder};
    use crate::signin::CLEAN_PREFIX;
    let muse_auth = Path::new("muse").join("auth.json");
    let mut failed = Vec::new();
    // Each folder of homes, what the name of one in it starts with, and
    // where the sign-in is in each of them.
    let mut places: Vec<(PathBuf, &str, PathBuf)> = Vec::new();
    let mut shared = Vec::new();
    for harness in harnesses {
        let Ok(home) = paths.harness_home(harness) else { continue };
        shared.push(home.join(copied.sign_in()));
        if copied == Copied::Codex {
            // By its slots' whole names: Codex's are never Codex Security's.
            let slots = [RunAuth::Account, RunAuth::Api].into_iter().filter_map(|mode| codex_overlay_slot(harness, mode));
            places.extend(slots.map(|slot| (paths.data.join(CODEX_OVERLAYS), "", Path::new(&slot).join(CODEX_SIGN_IN))));
        }
        // Folders alone, never a link: one could lead anywhere. Muse has
        // clean config roots beside its own too.
        let modes = (home.join(crate::settings::MODE_HOMES), "", PathBuf::from(copied.sign_in()));
        let clean = (copied == Copied::Muse).then(|| (home.join("xdg"), CLEAN_PREFIX, muse_auth.clone()));
        for (root, starts, sign_in) in std::iter::once(modes).chain(clean) {
            match is_real_folder(&home).and_then(|real| Ok(real && is_real_folder(&root)?)) {
                Ok(true) => places.push((root, starts, sign_in)),
                Ok(false) => {}
                Err(why) => failed.push(why),
            }
        }
    }
    let threads = || paths.data.join(THREADS);
    match copied {
        Copied::Antigravity => places.push((threads(), "", Path::new(HUB_OVERLAYS).join(GEMINI_OVERLAY).join("antigravity-acp").join(ANTIGRAVITY_TOKEN))),
        Copied::Codex => {}
        Copied::Muse => {
            places.push((threads(), "", Path::new(HUB_OVERLAYS).join(XDG_OVERLAY).join(&muse_auth)));
            places.push((paths.data.join(MUSE_OVERLAYS), "", muse_auth));
        }
    }
    let mut dirs = BTreeSet::new();
    for (root, starts, sign_in) in places {
        if NEVER_LINKED.iter().any(|name| root == paths.data.join(name)) {
            match is_real_folder(&root) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(why) => {
                    failed.push(why);
                    continue;
                }
            }
        }
        // The homes in it are never gone into through a link.
        let homes = match std::fs::read_dir(&root) {
            Ok(homes) => homes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => {
                failed.push(format!("{}: {err}", root.display()));
                continue;
            }
        };
        // One that cannot be looked at may hold a copy, and is said; the
        // others are looked at all the same.
        for home in homes {
            if home.as_ref().is_ok_and(|home| !home.file_name().to_string_lossy().starts_with(starts)) {
                continue;
            }
            match home.map_err(|err| format!("{}: {err}", root.display())).and_then(|home| in_real_folders(home.path(), &sign_in)) {
                Ok(at) => dirs.extend(at.and_then(|at| at.parent().map(Path::to_path_buf))),
                Err(why) => failed.push(why),
            }
        }
    }
    let token = Path::new(copied.sign_in()).file_name().and_then(|name| name.to_str()).unwrap_or_default();
    for dir in dirs {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => {
                failed.push(format!("{}: {err}", dir.display()));
                continue;
            }
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(err) => {
                    failed.push(format!("{}: {err}", dir.display()));
                    continue;
                }
            };
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            // Windows, and a Mac, open one file by a name in any letters.
            let name = &if crate::settings::ANY_CASE { name.to_ascii_lowercase() } else { name.to_owned() };
            let copy = name == token || (name.starts_with(&format!("{token}.")) && name.ends_with(".tmp"));
            // A link to it a node stopped part way left beside its place.
            #[cfg(any(windows, test))]
            let copy = copy || crate::settings::mode_links::left_beside(name, token);
            if !copy {
                continue;
            }
            let at = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_file() => {}
                Ok(_) => continue,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                Err(err) => {
                    failed.push(format!("{}: {err}", at.display()));
                    continue;
                }
            }
            if name == token {
                // Windows' link to the grants' own is the same file by a
                // second name: a link, as a symbolic one is, and no copy.
                if cfg!(windows) && shared.iter().any(|shared| same_file(&at, shared)) {
                    continue;
                }
                if let Sweep::Granted(granted) = which
                    && !granted.is_empty()
                    && std::fs::read_to_string(&at).is_ok_and(|text| copied.is_persons_own(&text, granted))
                {
                    tracing::info!(at = %at.display(), "a sign-in of the person's own, not of the grant taken back: left");
                    continue;
                }
                // Said first in a clean config root, whose look or sign-in
                // may be going on: it would take the login gone for a
                // sign-out. The copy goes whatever comes of that.
                if copied == Copied::Muse
                    && let Some(root) = dir.parent()
                {
                    crate::signin::note_swept(root);
                }
            }
            match std::fs::remove_file(&at) {
                Ok(()) => tracing::info!(at = %at.display(), "a copy of {}'s sign-in was taken away", copied.name()),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => failed.push(format!("{}: {err}", at.display())),
            }
        }
    }
    if failed.is_empty() { Ok(()) } else { Err(failed.join("; ")) }
}

/// Whether `at` and `shared` are one file, neither of them a link.
fn same_file(at: &Path, shared: &Path) -> bool {
    use pill_platform::sealed_root::FileIdentity;
    let of = |path: &Path| FileIdentity::of_path_unless_link(path).ok().flatten();
    of(at).is_some_and(|at| of(shared) == Some(at))
}

/// As the node starts, its Antigravity proxy running: the lease held from
/// before is handed to it again ([`antigravity_ccpa_proxy::publish`]), with
/// when it really lapses (the grant's note, else its file's own `expiry`),
/// and an `acp_token.json` an earlier node wrote with its real expiry is
/// written again with the sentinel's, so Antigravity never refreshes it.
/// Never one taken back whose file could not be put back yet
/// ([`is_put_back_pending`]): the next take-back or turn tries that again.
pub fn rehydrate_antigravity_proxy(paths: &Paths) {
    if !antigravity_ccpa_proxy::is_active(paths) {
        return;
    }
    let _one = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let held = match held_harnesses(paths) {
        Ok(held) => held,
        Err(why) => {
            tracing::warn!("Antigravity's lease from before, if there is one, is not served until the hub's next: {why}");
            return;
        }
    };
    for harness in held.into_iter().filter(|harness| is_antigravity(harness)) {
        let Ok(Some(mut held)) = read_held(paths, &harness) else { continue };
        if !is_leased_account(&held.account) || is_put_back_pending(paths, &harness, &held) {
            continue;
        }
        let Ok(home) = paths.harness_home(&harness) else { continue };
        let at = home.join(ANTIGRAVITY_SIGN_IN);
        let Ok(text) = std::fs::read_to_string(&at) else { continue };
        let Ok(Value::Object(mut token)) = serde_json::from_str::<Value>(&text) else { continue };
        let Some((access, expires_at_ms)) = lease_of_token(&token, held.expires_at) else { continue };
        antigravity_ccpa_proxy::publish(paths, &held.account, &access, expires_at_ms, held.version);
        if token.get("expiry").and_then(Value::as_str) != Some(antigravity_ccpa_proxy::SENTINEL_EXPIRY) {
            token.insert("expiry".to_owned(), Value::String(antigravity_ccpa_proxy::SENTINEL_EXPIRY.to_owned()));
            if let Err(why) = write_private(paths, &home, &at, &format!("{:#}\n", Value::Object(token))) {
                tracing::warn!(harness = %harness, "Antigravity's lease could not be written with the proxy's expiry: {why}");
                continue;
            }
            if held.expires_at.is_none() {
                held.expires_at = Some(expires_at_ms);
                let note = held_path(paths, &harness).and_then(|note| {
                    let body = serde_json::to_value(&held).map_err(|err| err.to_string())?;
                    write_private(paths, &grants_dir(paths), &note, &format!("{body:#}\n"))
                });
                if let Err(why) = note {
                    tracing::warn!(harness = %harness, "the note of Antigravity's lease could not keep its expiry: {why}");
                }
            }
        }
        tracing::info!(harness = %harness, account = %held.account, version = held.version, "Antigravity's lease from before is served by its proxy again");
    }
}

/// Antigravity's proxy sent a call of a process started on `account` on
/// with `token`, a newer one of the same account: each thread whose process
/// was noted as started on a proxied lease of that account is noted as
/// running on `token` from now, so its turns are said for the token they
/// really run on ([`active_turn_grant`]).
pub(crate) fn note_proxied_refresh(account: &str, token: &str) {
    let digest = digest_of(token);
    let mut started = STARTED_ON.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    for signed_in in started.values_mut() {
        if let SignedIn::Leased { account: was, token: noted, proxied: true } = signed_in
            && was == account
            && *noted != digest
        {
            noted.clone_from(&digest);
        }
    }
}

/// Antigravity's proxy no longer serves `account` as the lease: every token
/// of it let go (taken back, a sleep, a sign-in it does not serve written),
/// or only draining on its own newest token until it lapses (rotated to
/// another account):
/// each thread whose process was noted as started on a proxied lease of it
/// is noted as not proxied from now, its token's digest kept (what its
/// turns really started on). So [`note_proxied_refresh`] never moves it onto
/// a later token of the same account, and [`restart_for`] ends it, even
/// when the account (or the very token) comes back. Under [`WRITING`].
fn demote_proxied_account(account: &str) {
    let mut started = STARTED_ON.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    for signed_in in started.values_mut() {
        if let SignedIn::Leased { account: was, proxied, .. } = signed_in
            && was == account
            && *proxied
        {
            *proxied = false;
        }
    }
}

/// Whether `path` is a file of its own (not a link) for this person alone
/// (0600; on Windows, the owner-only access list `pill-platform` checks):
/// one a grant need not write again when it holds the same words.
fn private_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return false };
    if !meta.file_type().is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o777 == 0o600
    }
    #[cfg(not(unix))]
    {
        use pill_platform::storage::{OsStorage, PrivateStorage};
        OsStorage.check_private(path).is_ok()
    }
}

/// Whether `path` is a file of its own, not a link, that only its owner
/// may write (0644 is; one group or others may write is not, and is
/// written again for this person alone). Windows keeps no such middle
/// ground in a mode: there it is [`private_file`].
fn own_file(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file() && meta.permissions().mode() & 0o022 == 0)
    }
    #[cfg(not(unix))]
    {
        private_file(path)
    }
}

/// Whether a grant's file at `path` holds secrets (a token, a credential):
/// every one but a harness's `settings.json`, which says only how it signs
/// in and is written by the node's own settings too.
fn secret_file(path: &Path) -> bool {
    path.file_name().is_none_or(|name| name != "settings.json")
}

/// Whether the JSON object a file holds (`now`) has every key of the one a
/// grant would write (`body`) with the same value: keys its harness added
/// beside them are its own. False where either is not a JSON object.
fn holds_all_of(now: Option<&str>, body: &str) -> bool {
    let (Some(Ok(Value::Object(now))), Ok(Value::Object(granted))) = (now.map(serde_json::from_str::<Value>), serde_json::from_str::<Value>(body)) else {
        return false;
    };
    granted.iter().all(|(key, value)| now.get(key) == Some(value))
}

/// Where a grant's file is written: in the harness's own home alone, never
/// another harness's (or anywhere else in the node's folder).
fn grant_target(paths: &Paths, harness: &str, path: &str) -> Result<PathBuf, String> {
    let target = paths.write_target(harness, path)?;
    let home = paths.harness_home(harness)?;
    if !target.starts_with(&home) || target == home {
        return Err(format!("{}: a grant for {harness} is written only in its own home", path.trim()));
    }
    Ok(target)
}

/// The JSON object a file holds, to set one key of. None there, or empty:
/// a new one. Anything else that is not an object is refused, never
/// written over: what else it holds (Claude Code's `mcpOAuth`) would be lost.
fn object_of(path: &Path, text: Option<&str>) -> Result<Map<String, Value>, String> {
    object_in(text.unwrap_or_default().as_bytes()).map_err(|why| format!("{}: {why}; left as it is, the grant not written", path.display()))
}

/// The JSON object `body` is, a new one where it is blank; else why it is
/// none, saying nothing of what it holds.
fn object_in(body: &[u8]) -> Result<Map<String, Value>, &'static str> {
    match std::str::from_utf8(body).map_err(|_| "not UTF-8 text")?.trim() {
        "" => Ok(Map::new()),
        text => match serde_json::from_str::<Value>(text) {
            Ok(Value::Object(object)) => Ok(object),
            _ => Err("not a JSON object"),
        },
    }
}

/// Puts back the file at `path` as `kept` says it was. An error where it
/// could not be: it is still the grant's. Once it is, why Windows' links to
/// the grant's are left in a mode's or a thread's home, if any are: the file
/// is the person's own from then, whatever becomes of those.
fn put_back(paths: &Paths, home: &Path, path: &Path, kept: &Kept) -> Result<Option<String>, String> {
    match kept {
        Kept::File { body: Some(body), modified, .. } => write_private_dated(paths, home, path, body, modified.and_then(FileTime::time))?,
        Kept::File { body: None, .. } => {
            // First, so nothing of it is left under another name; the file
            // itself goes whatever came of that.
            let unlinked = crate::settings::unlink_shared(paths, home, path).err();
            return match std::fs::remove_file(path) {
                Ok(()) => Ok(unlinked),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(unlinked),
                Err(err) => Err(std::iter::once(format!("{}: {err}", path.display())).chain(unlinked).collect::<Vec<_>>().join("; ")),
            };
        }
        Kept::Key { key, value } => {
            let body = match std::fs::read(path) {
                Ok(body) => body,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Vec::new(),
                Err(err) => return Err(format!("{}: {err}", path.display())),
            };
            let mut object = object_in(&body).map_err(|why| format!("{}: {why}; left as it is: fix or remove that file, then try again", path.display()))?;
            match value {
                Some(value) => object.insert(key.clone(), value.clone()),
                None => object.remove(key),
            };
            write_private(paths, home, path, &format!("{:#}\n", Value::Object(object)))?
        }
    };
    Ok(crate::settings::none_left_of_before(paths, home, path).err())
}

/// Writes `body` at `path`, inside `root` (a folder of the node's) only:
/// beside it first, for this person alone (0600), then moved into place. A
/// link that leads out of `root`, or a `root` that is itself a link
/// elsewhere, is not written through. A file of its own (0600) that holds
/// `body` already is left as it is. Says whether it wrote.
pub(crate) fn write_private(paths: &Paths, root: &Path, path: &Path, body: &str) -> Result<bool, String> {
    write_private_dated(paths, root, path, body, None)
}

/// [`write_private`], the file said to have been last changed at `modified`
/// where that is given: best effort, as a file whose time cannot be set is
/// written all the same.
fn write_private_dated(paths: &Paths, root: &Path, path: &Path, body: &str, modified: Option<SystemTime>) -> Result<bool, String> {
    use pill_platform::storage::{OsStorage, PrivateStorage};
    use std::io::Write;
    let date = |file: &std::fs::File| {
        if let Some(at) = modified
            && let Err(err) = file.set_modified(at)
        {
            tracing::debug!(path = %path.display(), "a file's time could not be put back: {err}");
        }
    };
    let dir = writable_dir(paths, root, path)?;
    if private_file(path) && std::fs::read(path).is_ok_and(|now| now == body.as_bytes()) {
        // Opened to write (Windows sets a time through no other handle),
        // its words left as they are.
        if modified.is_some()
            && let Ok(file) = std::fs::File::options().write(true).open(path)
        {
            date(&file);
        }
        // Nothing to write, but a link to one before it is put right.
        return crate::settings::replace_shared(paths, root, path, || Ok(false));
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let beside = dir.join(format!(".{name}.{}.{}.{}", std::process::id(), crate::node::now_ms(), BESIDE.fetch_add(1, Ordering::Relaxed)));
    let written = (|| {
        let mut file = OsStorage.create_file_private(&beside).map_err(|err| format!("{}: {err}", beside.display()))?;
        file.write_all(body.as_bytes()).map_err(|err| format!("{}: {err}", beside.display()))?;
        date(&file);
        drop(file);
        // Synced, then moved onto `path` in one step (its folder synced
        // after); a private file never takes a looser list on the way.
        crate::settings::replace_shared(paths, root, path, || OsStorage.replace_atomic(&beside, path).map_err(|err| format!("{}: {err}", path.display())))
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    written.map(|()| true)
}

/// The folder `path` is written in, made where it is missing, so long as it
/// is inside `root` (a folder of the node's) and leads out of neither it
/// nor the node's folder through a link.
fn writable_dir<'a>(paths: &Paths, root: &Path, path: &'a Path) -> Result<&'a Path, String> {
    use pill_platform::storage::{OsStorage, PrivateStorage};
    paths.inside(path)?;
    let dir = path.parent().ok_or_else(|| format!("{}: no folder", path.display()))?;
    if !dir.is_dir() {
        OsStorage.create_dir_all_private(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    }
    if !path.starts_with(root) {
        return Err(format!("{}: outside {}; not written", path.display(), root.display()));
    }
    // Where it really is: a link out of the node's folder, or out of `root`,
    // is not written through.
    let real = std::fs::canonicalize(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    let data = std::fs::canonicalize(&paths.data).map_err(|err| format!("{}: {err}", paths.data.display()))?;
    let real_root = std::fs::canonicalize(root).map_err(|err| format!("{}: {err}", root.display()))?;
    let root_parent = root.parent().and_then(|p| std::fs::canonicalize(p).ok());
    let root_is_itself = match (root_parent, root.file_name()) {
        (Some(parent), Some(name)) => real_root == parent.join(name),
        _ => false,
    };
    if !real.starts_with(&data) || !real.starts_with(&real_root) || !root_is_itself {
        return Err(format!("{}: leads out of {}; not written", path.display(), root.display()));
    }
    Ok(dir)
}

/// Readies `harness` for a turn as the turn's auth says, and gives the
/// mode it runs in ([`RunAuth::of`]): on its own account, or through the
/// gateway (an older hub says nothing: the gateway). A grant the turn
/// carries is written first. Nothing of the node's is set for the mode:
/// the caller keeps it for the run alone (a thread's row, a job's
/// [`crate::node::Ephemeral`]).
///
/// A grant for another harness than the one the turn runs in is refused
/// before anything is written: written, the turn would run on its own
/// account with no sign-in of its own to read, and fail to sign in (B134a:
/// Antigravity's grant on a thread the node still held in Claude Code).
///
/// A turn with no grant, where an earlier take-back could not put back every
/// file, tries that again first ([`retry_put_back`]): on its account the
/// turn fails while one is still the grant's, or its note cannot be read,
/// never run on what the hub took back; through the gateway, which reads
/// none of it, it runs.
///
/// OpenCode on its account: the grant it holds is handed to OpenCode now,
/// before the turn ([`opencode::sync`]), and the turn fails, saying why,
/// where it cannot be (OpenCode not installed, not 2.x, or its server
/// refusing it). Through the gateway, anything left to take back from
/// OpenCode is taken back off the turn's way.
pub fn take_turn(paths: &Paths, settings: &Settings, harness: &str, auth: Option<&TurnAuth>) -> Result<RunAuth, String> {
    take_turn_reporting_drift(paths, settings, harness, auth).outcome
}

/// [`take_turn`], saying too which threads' starting processes the grant
/// it wrote left on what is not known ([`drop_drifted`]), whatever came of
/// it ([`Written`]): what a turn goes by to note their runs
/// (`crate::drive::note_drifted`). [`take_turn`] alone is for a caller
/// that notes no run.
pub fn take_turn_reporting_drift(paths: &Paths, settings: &Settings, harness: &str, auth: Option<&TurnAuth>) -> Written<RunAuth> {
    take_turn_reporting_drift_at(paths, settings, harness, auth, None)
}

/// [`take_turn_reporting_drift`] for a turn put on its thread's line at
/// `enqueued` ([`next_order_epoch`], stamped as the node took its frame):
/// its grant is not written, and the turn fails before anything else of it
/// is done, where the grant was taken back since ([`held_back`]). A turn
/// put on its line after a take-back writes the same grant again.
pub fn take_turn_reporting_drift_at(paths: &Paths, settings: &Settings, harness: &str, auth: Option<&TurnAuth>, enqueued: Option<u64>) -> Written<RunAuth> {
    let mut drifted = Vec::new();
    let outcome = take_turn_noting(paths, settings, harness, auth, enqueued, &mut drifted);
    Written { outcome, drifted }
}

fn take_turn_noting(paths: &Paths, settings: &Settings, harness: &str, auth: Option<&TurnAuth>, enqueued: Option<u64>, drifted: &mut Vec<Drift>) -> Result<RunAuth, String> {
    let mode = RunAuth::of(auth);
    let account = mode == RunAuth::Account;
    if let Some(TurnAuth::Account { grant: Some(grant) }) = auth
        && pill_proto::api::harness_id(&grant.harness) != pill_proto::api::harness_id(harness)
    {
        return Err(format!("the turn runs in {harness}, but its sign-in is a grant for {}: nothing was written", grant.harness));
    }
    let name = name_of(settings, harness);
    // A grant taken back that took a held one away: whatever of it OpenCode
    // may hold is taken back, noted or not.
    let mut take_back = false;
    if let Some(TurnAuth::Account { grant: Some(grant) }) = auth {
        let (again, written) = write(paths, settings, grant, enqueued, drifted);
        match written {
            Ok(wrote) => take_back = grant.revoked && wrote && !again,
            // A file that cannot be put back never leaves the credential in
            // OpenCode's store.
            Err(why) if grant.revoked && opencode::is_opencode(&name) => {
                let left = opencode::sync(paths, settings, &name, !again, account).err();
                return Err(std::iter::once(why).chain(left).collect::<Vec<_>>().join("; "));
            }
            Err(why) => return Err(why),
        }
    } else {
        // No take-back comes with this turn, and maybe none before the next.
        let (restored, cleared) = with_write_lock(|| {
            let restored = retry_put_back(paths, &name);
            if restored == Ok(false) {
                retry_pending_cleanup(paths, &name);
            } else {
                // Its files moved, as a take-back's do ([`write`]).
                drifted.extend(drop_drifted(paths, settings, &name));
            }
            (restored, clear_revoked_shared(paths, &name))
        });
        let mut failed: Vec<String> = restored.err().into_iter().collect();
        if let Err(why) = cleared {
            say_once(&mut failed, &why, str::to_owned);
        }
        if !failed.is_empty() {
            // It would run on a sign-in the hub took back.
            if account {
                // Nor is it left in OpenCode's store. Off the writing lock.
                if opencode::is_opencode(&name) {
                    failed.extend(opencode::sync(paths, settings, &name, false, true).err());
                }
                return Err(failed.join("; "));
            }
            tracing::warn!(harness = %name, "{}", failed.join("; "));
        }
    }
    if opencode::is_opencode(&name) {
        if account {
            opencode::sync(paths, settings, &name, take_back, true)?;
        } else {
            opencode::sync_in_background(paths, settings, &name);
        }
    }
    Ok(mode)
}

/// What an earlier node kept of each harness's mode, node-wide
/// (`grants/modes.json`, by the harness's name: true for its own account),
/// taken once to fill in threads that have no mode of their own yet, and the
/// file put aside (`modes.json.retired`) so nothing reads it again. None
/// where there is no such file (taken already, or never written).
pub fn retire_modes(data: &Path) -> Option<BTreeMap<String, bool>> {
    let dir = data.join(GRANTS);
    let at = dir.join(MODES);
    let text = std::fs::read_to_string(&at).ok()?;
    let modes: BTreeMap<String, bool> = serde_json::from_str(&text).unwrap_or_else(|err| {
        tracing::warn!(file = %at.display(), error = %err, "the modes an earlier node kept could not be read: threads with none run through the gateway until their next turn");
        BTreeMap::new()
    });
    Some(modes)
}

/// Puts the file [`retire_modes`] read aside, once its modes are kept.
pub fn modes_retired(data: &Path) {
    let dir = data.join(GRANTS);
    if let Err(err) = std::fs::rename(dir.join(MODES), dir.join(MODES_RETIRED))
        && err.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(error = %err, "the modes an earlier node kept could not be put aside: they are read again at the next start");
    }
}

/// The account of the grant `harness` holds, as the hub names it. None
/// where it holds none: it runs on the sign-in it had on this machine.
pub fn account_name(paths: &Paths, harness: &str) -> Option<String> {
    read_held(paths, harness).ok().flatten().map(|held| held.account).filter(|account| !account.trim().is_empty())
}

/// The account of the grant `harness` (as written anywhere: `agy`,
/// `Claude Code`) holds, kept under the name the hub's settings give it, as
/// [`apply`] and [`take_turn`] keep it ([`name_of`]). None where it holds
/// none.
pub fn held_account(paths: &Paths, settings: &Settings, harness: &str) -> Option<String> {
    account_name(paths, &name_of(settings, harness))
}

/// What a harness process reads its sign-in from, as far as ending it for a
/// new one goes (Antigravity and Claude Code).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignedIn {
    /// No grant of the hub's: the gateway, or a sign-in of the node's own.
    Own,
    /// A grant with a refresh token (a sign-in the hub keeps): the process
    /// renews it by itself, so a newer one need not end it.
    Renewable { account: String },
    /// A grant with no way to renew it (leased from pill-router, or Claude
    /// Code's, whose refresh token the hub keeps): the account, and a digest
    /// of the access token it holds. `proxied`: Antigravity's, served by
    /// its Cloud Code proxy ([`antigravity_ccpa_proxy`]), which sends its
    /// calls on with the newest token of the same account: a newer one of
    /// that account never ends its process.
    Leased { account: String, token: String, proxied: bool },
    /// Not known: another sign-in was written while the process was still
    /// starting, so which one it read cannot be told ([`drop_drifted`]). No
    /// lease is said for it, and its next turn ends it, whatever is held
    /// then. Never read from disk: only ever noted for a live process.
    Unknown,
}

/// Where a harness that keeps the sign-in it read at its start reads it, in
/// its home: the file, the key of its JSON object that holds the sign-in
/// (none: the object itself), and the names of its refresh and access
/// tokens. None for a harness whose process is never ended for a grant.
struct SignInFile {
    path: &'static str,
    key: Option<&'static str>,
    refresh: &'static [&'static str],
    access: &'static [&'static str],
}

/// Antigravity's server reads `acp_token.json`; Claude Code reads
/// `claudeAiOauth` in `.credentials.json`, as the hub's grant writes them;
/// OpenCode's server, the credential handed to it from its staging file.
fn sign_in_file(harness: &str) -> Option<SignInFile> {
    match pill_proto::api::harness_id(harness).as_str() {
        "antigravity" => Some(SignInFile { path: ".gemini/antigravity-acp/acp_token.json", key: None, refresh: &["refresh_token"], access: &["token", "access_token"] }),
        "claude-code" => Some(SignInFile { path: ".claude/.credentials.json", key: Some(CLAUDE_SIGN_IN_KEY), refresh: &["refreshToken"], access: &["accessToken"] }),
        // OpenCode's server keeps the credential it read; the hub's grant
        // (its staging file, handed to it before each turn) has no refresh
        // token of OpenCode's.
        "opencode" => Some(SignInFile { path: "xdg/state/pill-opencode-grant.json", key: None, refresh: &[], access: &["access"] }),
        _ => None,
    }
}

/// The sign-in a run of `harness` in `mode` reads now on this node: none
/// of the hub's through the gateway.
fn signed_in(paths: &Paths, settings: &Settings, harness: &str, file: &SignInFile, mode: RunAuth) -> SignedIn {
    if mode != RunAuth::Account {
        return SignedIn::Own;
    }
    held_sign_in(paths, &name_of(settings, harness), file)
}

/// The sign-in `name` (the harness's name on this node) holds now on its own
/// account, as its home has it: [`signed_in`] for a run on its account. None
/// of the hub's for OpenCode once its grant was taken back, even while its
/// staging file cannot go ([`is_put_back_pending`]): it is handed to it no
/// more, and a process that read it before is ended.
fn held_sign_in(paths: &Paths, name: &str, file: &SignInFile) -> SignedIn {
    let Some(held) = read_held(paths, name).ok().flatten().filter(|held| !held.account.trim().is_empty() && !(opencode::is_opencode(name) && is_put_back_pending(paths, name, held))) else { return SignedIn::Own };
    let text = paths.harness_home(name).ok().map(|home| home.join(file.path)).and_then(|path| std::fs::read_to_string(path).ok());
    let whole: Value = text.as_deref().and_then(|text| serde_json::from_str(text).ok()).unwrap_or(Value::Null);
    let token = match file.key {
        Some(key) => whole.get(key).cloned().unwrap_or(Value::Null),
        None => whole,
    };
    let first = |keys: &[&str]| keys.iter().find_map(|key| token.get(*key).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned));
    if first(file.refresh).is_some() {
        return SignedIn::Renewable { account: held.account };
    }
    let access = first(file.access).unwrap_or_default();
    // Antigravity's lease as its proxy serves it: written with the proxy's
    // expiry, the proxy running.
    let proxied = file.path == ANTIGRAVITY_SIGN_IN
        && is_leased_account(&held.account)
        && token.get("expiry").and_then(Value::as_str) == Some(antigravity_ccpa_proxy::SENTINEL_EXPIRY)
        && antigravity_ccpa_proxy::is_active(paths);
    SignedIn::Leased { account: held.account, token: digest_of(&access), proxied }
}

/// Whether `harness` (its name on this node) holds a leased grant of the
/// hub's now ([`SignedIn::Leased`]): a grant held whose sign-in in its home
/// has no refresh token. Its process cannot renew it, so a sign-in the
/// harness wrote of its own is never kept over it (B126 P2-2). Read under
/// [`with_write_lock`] by whoever acts on it, so no grant lands between.
pub(crate) fn holds_leased_grant(paths: &Paths, harness: &str) -> bool {
    sign_in_file(harness).is_some_and(|file| matches!(held_sign_in(paths, harness, &file), SignedIn::Leased { .. }))
}

/// Whether `harness` (its name on this node) holds a grant only the hub
/// renews: Antigravity's lease ([`holds_leased_grant`]; so too a first
/// grant of its that failed part way, which may be one, though no process is
/// said to run on it: [`held_sign_in`] is [`SignedIn::Own`] for it), and any
/// grant of Codex's, Codex Security's or Muse Code's. A sign-in found over a link to
/// it is never kept as the shared one. So too where the note cannot be read,
/// or is gone with a file of the grant's left ([`settle_gone_note`]).
/// Apart from [`sign_in_file`], which says whose processes end for a new
/// grant: Codex's and Muse's do not. Read under [`with_write_lock`], as
/// [`holds_leased_grant`] is.
pub(crate) fn holds_non_renewable_grant(paths: &Paths, harness: &str) -> bool {
    match Copied::of(harness) {
        Some(Copied::Codex | Copied::Muse) => says_or_unknown(paths, harness, |held| !held.is_left_over()),
        Some(Copied::Antigravity) => holds_leased_grant(paths, harness) || says_or_unknown(paths, harness, Held::is_part_written),
        None => holds_leased_grant(paths, harness),
    }
}

/// Whether a copy of a sign-in of `harness`'s that was taken back may still
/// be in a mode's or a thread's home ([`Held::unswept`]): one found there is
/// never the harness's own to keep. So too where the note cannot be read,
/// or is gone with a file of the grant's left ([`settle_gone_note`]). As
/// this node knows it where the note could not be written to say so
/// ([`left_of`]). Never for a harness that has none ([`Copied`]).
pub(crate) fn copies_left(paths: &Paths, harness: &str) -> bool {
    Copied::of(harness).is_some() && says_or_unknown(paths, harness, |held| left_of(paths, harness, held).unswept)
}

/// Whether `harness`'s note says `what`, or what it said is not known: it
/// cannot be read, or is gone with a file of its grant's left
/// ([`Fence::not_put_back`]).
fn says_or_unknown(paths: &Paths, harness: &str, what: impl FnOnce(&Held) -> bool) -> bool {
    match read_held(paths, harness) {
        Ok(Some(held)) => what(&held),
        Ok(None) => is_marked_not_put_back(paths, harness),
        Err(_) => true,
    }
}

/// The digest [`SignedIn::Leased`] names an access token by: the same the
/// hub reads a [`TurnGrant`] by ([`TurnGrant::token_digest_of`]).
fn digest_of(access: &str) -> String {
    TurnGrant::token_digest_of(access)
}

/// What a process started on `signed_in` says it runs on: a lease of a
/// grant broker's alone (an account and its token's digest, never the
/// token). None for a sign-in of the node's own, one the process renews,
/// or one the hub keeps (Claude Code's).
fn turn_grant_of(signed_in: &SignedIn) -> Option<TurnGrant> {
    match signed_in {
        SignedIn::Leased { account, token, .. } if is_leased_account(account) => Some(TurnGrant { account: account.clone(), token_digest: token.clone(), auth_rejected: false }),
        _ => None,
    }
}

/// Binds the sign-in a thread's harness process runs on as its run is
/// prepared (`crate::node::Shared`'s `before_run`), and says the leased
/// grant it is: what every turn of that process is blamed on.
///
/// `before_run` fires strictly as the engine spawns the process (a warm
/// process takes later turns through its steer mailbox, and what it read
/// at its start is said by [`active_turn_grant`]), so this binds afresh,
/// unconditionally, from what is on disk at that moment for the run's
/// `mode`: whatever was noted before belongs to a process that is gone.
/// Read under the node's writing lock, so it never tears against a grant
/// being written ([`apply`]), and noted ([`started_on`]). One that reads it
/// only in its setup (Antigravity's, on its own account) is marked starting
/// until it is through ([`STARTING`]): another sign-in written meanwhile
/// leaves what it read not known ([`drop_drifted`]). Through the gateway
/// it reads no sign-in of the hub's (its mode home has none, B126), so
/// nothing written can move it. `journal` is where the thread's run journal
/// stood as it was bound: only a `sessionStarted` written after it settles
/// the process ([`settle_run_grant`]), never one its last process wrote.
pub fn bind_run_grant(paths: &Paths, settings: &Settings, chat: &str, harness: &str, mode: RunAuth, journal: JournalAt) -> Option<TurnGrant> {
    let file = sign_in_file(harness)?;
    // Read, noted, and its start marked under the writing lock: a grant
    // written from now on finds the process starting ([`drop_drifted`]).
    let _one = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let now = signed_in(paths, settings, harness, &file, mode);
    let grant = turn_grant_of(&now);
    started_on(chat, now);
    let name = name_of(settings, harness);
    note_doubt(chat, mode == RunAuth::Account && may_hold_the_hubs(paths, &name));
    match paths.harness_home(&name) {
        Ok(home) if mode == RunAuth::Account && reads_sign_in_while_starting(harness) => {
            STARTING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(chat.to_owned(), Starting { harness: name, home, bound_at: journal });
        }
        _ => {
            STARTING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(chat);
        }
    }
    grant
}

/// Whether `harness`'s process reads its sign-in only well after it is
/// spawned: Antigravity's `agy_acp_server` reads `acp_token.json` in its
/// ACP handshake, some 4 to 6 seconds on (unpacking itself, `initialize`,
/// `authenticate`), from the home every thread of it on this node shares.
pub(crate) fn reads_sign_in_while_starting(harness: &str) -> bool {
    pill_proto::api::harness_id(harness) == "antigravity"
}

/// The threads whose harness process is starting: bound as it was spawned
/// ([`bind_run_grant`]) and not through its setup yet
/// ([`settle_run_grant`]), by the engine's id for the thread. Only a
/// harness that reads its sign-in in its setup
/// ([`reads_sign_in_while_starting`]).
///
/// Until it is through, the process may read whatever is written to its
/// home meanwhile: another thread's turn handed a newer lease, say. Where
/// that is another sign-in than the one it was bound to, which one it read
/// is not known: it is noted as such ([`drop_drifted`],
/// [`SignedIn::Unknown`]), so no turn of it is said to run on a lease it
/// may not hold, and its next turn ends it ([`stale_process`]), whatever is
/// held then, for one that reads the sign-in held then.
static STARTING: Mutex<BTreeMap<String, Starting>> = Mutex::new(BTreeMap::new());

/// What a starting process reads its sign-in from ([`STARTING`]).
#[derive(Clone, Debug)]
struct Starting {
    /// The harness's name on this node, as its grants are written.
    harness: String,
    /// Its home, the sign-in file in which it reads.
    home: PathBuf,
    /// Where the thread's run journal stood as it was bound: what it wrote
    /// up to there is its last process's ([`settle_run_grant`]).
    bound_at: JournalAt,
}

/// Where an event stands in a thread's run journal, as its list reads it:
/// the journal's era (`MergeState::journal_era`, one more each time the
/// journal is read again from its start, its events numbered from one
/// again) and the event's number in it. Ordered by era, then number, so an
/// event of a journal begun again is after every one of the journal before.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct JournalAt {
    pub era: u64,
    pub seq: u64,
}

/// A thread's harness process is through its setup (the engine's run said
/// its session started, in the event at `at` of its journal): it has read
/// its sign-in, and what it was bound to as it started stands, whatever is
/// written from now on. Says whether it was starting.
///
/// Only an event written after the process was bound ([`bind_run_grant`])
/// settles it: one its last process wrote, read late (the list behind the
/// journal as the next process is spawned), says nothing of this one, and
/// leaves it starting. One of a journal begun again since is after it,
/// whatever its number, so a journal begun again never leaves a process
/// starting for good.
pub fn settle_run_grant(chat: &str, at: JournalAt) -> bool {
    let mut starting = STARTING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    match starting.get(chat) {
        Some(of) if at > of.bound_at => starting.remove(chat).is_some(),
        _ => false,
    }
}

/// Under the node's writing lock, once `harness`'s files were written: each
/// thread whose process of it is still starting, bound to another sign-in
/// than the one its home holds now, is noted as started on what is not
/// known ([`SignedIn::Unknown`]: no lease said for it, and its next turn
/// ends it, whatever is held then), and no longer starting ([`STARTING`]).
/// The same sign-in written again (the same lease at a newer version, a
/// key the harness added) changes nothing; a thread whose processes ended
/// meanwhile ([`forget_started`]) is left as it is.
///
/// Says each thread it noted so, with when: from then on none of that
/// process's requests may be put on the account it was bound to
/// (`crate::drive::note_drifted`).
fn drop_drifted(paths: &Paths, settings: &Settings, harness: &str) -> Vec<Drift> {
    let mut drifted = Vec::new();
    let Ok(home) = paths.harness_home(harness) else { return drifted };
    let starting: Vec<String> = STARTING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().filter(|(_, of)| of.harness == harness && of.home == home).map(|(chat, _)| chat.clone()).collect();
    if starting.is_empty() {
        return drifted;
    }
    let Some(file) = sign_in_file(harness) else { return drifted };
    // Only a process on its own account is ever starting ([`bind_run_grant`]).
    let now = signed_in(paths, settings, harness, &file, RunAuth::Account);
    let doubted = may_hold_the_hubs(paths, harness);
    for chat in starting {
        if doubted {
            note_doubt(&chat, true);
        }
        let unmark = {
            let mut started = STARTED_ON.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match started.get_mut(&chat) {
                Some(was) if *was == now => false,
                // A newer token of the same account its proxy serves: the
                // proxy sends the process's calls on with it whichever it
                // read, so it is noted on it, and still starting.
                Some(was) if same_proxied_account(was, &now) => {
                    *was = now.clone();
                    false
                }
                Some(was) => {
                    tracing::warn!(chat = %chat, harness = %harness, was = %account_of(was), now = %account_of(&now), "another sign-in was written while the harness's process was starting: which one it read is not known, so its turns say no lease, and its next turn starts it again");
                    *was = SignedIn::Unknown;
                    drifted.push(Drift { chat: chat.clone(), at: crate::node::now_ms() });
                    true
                }
                // Its processes ended meanwhile ([`forget_started`]): nothing
                // is noted for it, nothing need be, and it is not starting.
                None => true,
            }
        };
        if unmark {
            STARTING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&chat);
        }
    }
    drifted
}

/// The account a sign-in is of, for the log: never a token or its digest.
fn account_of(signed_in: &SignedIn) -> &str {
    match signed_in {
        SignedIn::Own => "own",
        SignedIn::Unknown => "unknown",
        SignedIn::Renewable { account } | SignedIn::Leased { account, .. } => account,
    }
}

/// The leased grant a thread's harness process was started on, as noted
/// ([`bind_run_grant`], [`stale_process`]): what a turn of it opening now
/// runs on. None where it runs on no lease, or nothing is noted.
pub fn active_turn_grant(chat: &str) -> Option<TurnGrant> {
    let leased = STARTED_ON.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(chat).and_then(turn_grant_of);
    leased.or_else(|| MINTED_ON.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(chat).cloned())
}

/// Whether `chat`'s harness process is known to run on an account of the
/// person's own: their sign-in on this machine, or one the hub keeps for
/// them. Only what was noted as it started says so ([`bind_run_grant`],
/// [`started_mode`]): never one on a lease of a pool's, one started while
/// what its home held may have been the hub's ([`DOUBTED`]), one whose
/// sign-in moved under it ([`SignedIn::Unknown`]), one through the gateway (whose
/// accounts may be a pool's too, though it reads no grant here), nor one
/// nothing is noted of. [`active_turn_grant`] says None of all of those but
/// the first, so its None is no word that an account is the person's.
pub fn runs_on_own_account(chat: &str) -> bool {
    if started_mode_of(chat) != Some(RunAuth::Account) || active_turn_grant(chat).is_some() || DOUBTED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(chat) {
        return false;
    }
    match STARTED_ON.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(chat) {
        Some(SignedIn::Own) => true,
        Some(SignedIn::Renewable { account } | SignedIn::Leased { account, .. }) => !is_leased_account(account),
        Some(SignedIn::Unknown) | None => false,
    }
}

/// The threads whose harness process started, by the engine's id for each,
/// while the sign-in in its home may have been one of the hub's that its
/// note does not say ([`may_hold_the_hubs`]). Noted apart from
/// [`STARTED_ON`], which keeps saying [`SignedIn::Own`] of it: that decides
/// when a process is ended for another sign-in, and a doubt that lasts (a
/// copy a take-back could not reach) must not end one before every turn.
static DOUBTED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn note_doubt(chat: &str, doubted: bool) {
    let mut noted = DOUBTED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if doubted {
        noted.insert(chat.to_owned());
    } else {
        noted.remove(chat);
    }
}

/// Whether the sign-in in `harness`'s home (its name on this node) may be
/// one the hub granted and only the hub renews, a lease among them: its
/// note says so, cannot be read, or was only part written
/// ([`holds_non_renewable_grant`]), or one taken back may be left there
/// ([`copies_left`]). Read under [`WRITING`].
fn may_hold_the_hubs(paths: &Paths, harness: &str) -> bool {
    holds_non_renewable_grant(paths, harness) || copies_left(paths, harness)
}

/// The key of the hub's grant each thread's next turn runs on, by the
/// engine's id for the thread, for a harness that runs on a key the hub
/// mints (Muse Code): noted before each turn ([`note_minted_grant`]), as
/// Muse reads its `auth.json` again on every request, so a warm process
/// runs each turn on the key on disk as it begins. What a refusal of it is
/// reported against ([`rejects_key`]).
static MINTED_ON: Mutex<BTreeMap<String, TurnGrant>> = Mutex::new(BTreeMap::new());

/// Where Muse Code keeps its stored key, in its home.
pub(crate) const MUSE_AUTH: &str = "xdg/config/muse/auth.json";

/// Whether a turn on `harness` signed in as `mode` may run on a key the hub
/// minted ([`note_minted_grant`]): Muse Code's own account alone. On any
/// other nothing on disk says anything of one.
pub fn may_run_on_minted_key(harness: &str, mode: RunAuth) -> bool {
    mode == RunAuth::Account && pill_proto::api::harness_id(harness) == "muse"
}

/// [`note_minted_grant`] for a turn that runs on no minted key
/// ([`may_run_on_minted_key`]): what an earlier turn of `chat` was noted on
/// is let go. In memory alone, nothing read or waited for.
pub fn forget_minted_grant(chat: &str) {
    MINTED_ON.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(chat);
}

/// Notes, as a turn of `chat` on `harness` is about to begin, the hub grant
/// of a minted key it runs on (Muse Code's): the grant's account and the
/// digest of the key on disk, never the key. None, and nothing noted, where
/// it runs on no such grant (another harness, the gateway, or a sign-in of
/// the node's own).
pub fn note_minted_grant(paths: &Paths, settings: &Settings, chat: &str, harness: &str, mode: RunAuth) -> Option<TurnGrant> {
    let grant = minted_grant(paths, settings, harness, mode);
    let mut noted = MINTED_ON.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    match &grant {
        Some(grant) => noted.insert(chat.to_owned(), grant.clone()),
        None => noted.remove(chat),
    };
    grant
}

fn minted_grant(paths: &Paths, settings: &Settings, harness: &str, mode: RunAuth) -> Option<TurnGrant> {
    if !may_run_on_minted_key(harness, mode) {
        return None;
    }
    let id = pill_proto::api::harness_id(harness);
    // By its id, as the grant was written ([`apply`]): whatever the turn's
    // row calls it (`Muse Code`), the settings' own name for it, else `muse`.
    let name = name_of(settings, &id);
    let _one = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let held = read_held(paths, &name).ok().flatten().filter(|held| !held.account.trim().is_empty())?;
    let text = std::fs::read_to_string(paths.harness_home(&name).ok()?.join(MUSE_AUTH)).ok()?;
    let key = muse_key_of(&text)?;
    Some(TurnGrant { account: held.account, token_digest: digest_of(&key), auth_rejected: false })
}

/// The stored key a Muse `auth.json` holds (`providers.meta.api_key`).
pub fn muse_key_of(text: &str) -> Option<String> {
    let value: Value = serde_json::from_str(text).ok()?;
    value.pointer("/providers/meta/api_key").and_then(Value::as_str).map(str::trim).filter(|k| !k.is_empty()).map(str::to_owned)
}

/// What Muse Code's turn ends with when its provider refused the key it
/// ran on (its `authRequired` error, as the engine words it: the engine's
/// name for it, `Muse Code`, not the one Pill shows).
const MUSE_AUTH_REQUIRED: &str = "Muse Code isn't signed in.";

/// Whether a turn that ran on `grant` and ended with `error` was refused
/// the hub's minted key (Muse Code's `authRequired`): the hub mints a new
/// one. Never for a lease (pill-router's), whose refusals the hub reads
/// by its own words, nor with no grant.
pub fn rejects_key(grant: Option<&TurnGrant>, error: Option<&str>) -> bool {
    grant.is_some_and(|grant| !is_leased_account(&grant.account)) && error.is_some_and(|error| error.trim_start().starts_with(MUSE_AUTH_REQUIRED))
}

/// The sign-in each thread's harness process was started on, by the
/// engine's id for the thread.
///
/// Noted as the process starts ([`bind_run_grant`], from the run hook's
/// `before_run`): the engine prepares a thread's run only when it spawns
/// the harness's process, and a later turn of a process still up reaches
/// it through its steer mailbox, with no `before_run`. So what is noted
/// here is what the live process read at its start, whatever was written
/// to disk since; a process ended for a newer one is forgotten
/// ([`forget_started`]) and noted again as the next one spawns.
static STARTED_ON: Mutex<BTreeMap<String, SignedIn>> = Mutex::new(BTreeMap::new());

/// What [`stale_process`] says of a thread's harness process before its turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stale {
    /// Started on the sign-in held now (or nothing to end it for): kept.
    Kept,
    /// To be ended, so the next run starts one that reads the sign-in held
    /// now; once it is, note it ([`started_on`]).
    End(SignedIn),
    /// Started on another sign-in, but busy (background work or subagents
    /// still running, or a turn it began by itself): ending it would end that
    /// work, so it is kept, and nothing is noted. The next turn looks again;
    /// meanwhile a call refused a sign-in retires it at once (the harness
    /// fails the turn fast), and the hub runs that turn once more on a fresh
    /// process.
    Busy(SignedIn),
}

/// Whether a thread's harness process must be ended before its turn so the
/// one that runs it reads the sign-in held now: Antigravity's, Claude
/// Code's and OpenCode's. Each reads its sign-in once, when its process starts, and keeps it
/// in memory for as long as the process lives. A grant with no refresh token
/// (a lease of pill-router's; every Claude Code grant, the hub keeping its
/// refresh token) cannot be renewed by the process, so once it lapses every
/// call is refused (Claude Code retries a 401 ten times, about three and a
/// half minutes, before it gives up). So a thread whose process was started
/// on another access token (another account, a token renewed, a lease given
/// way to a sign-in of the hub's or of the node's), or, holding a leased
/// one, with nothing noted of what it started on (its first turn since the
/// node started), or started on what is not known ([`SignedIn::Unknown`]),
/// has it ended; the next run starts a new one, which resumes the
/// thread's session. The same token again (a lease reused, at any version)
/// never ends it, and neither does a sign-in the process renews by itself
/// (the node's own Claude Code login, which the CLI refreshes).
///
/// Claude Code's process keeps its background work (shells, subagents) for
/// as long as it lives, and so does Antigravity's `agy_acp_server` (its
/// background commands and timers, P1-E), and OpenCode's server its
/// subagents: one that `busy` says holds any is
/// never ended here ([`Stale::Busy`]), and is looked at again at its next
/// turn. Ending it would orphan that work and wedge the session for good.
/// `busy` is asked only when there is something to end.
///
/// A process started in another mode than the turn's (`mode`: its own
/// account, or through the gateway) is ended too, for every harness that
/// has an account of its own (Antigravity, Claude Code, Codex...): its
/// variables and the settings it read at its start are the other mode's.
/// A busy one of any harness is kept ([`Stale::Busy`]) and looked at again
/// at its next turn. A mode not known (no process started since the node
/// did) ends nothing.
pub fn stale_process(paths: &Paths, settings: &Settings, chat: &str, harness: &str, mode: RunAuth, busy: impl FnOnce() -> bool) -> Stale {
    let file = sign_in_file(harness);
    let now = file.as_ref().map_or(SignedIn::Own, |file| signed_in(paths, settings, harness, file, mode));
    let switched = started_mode_of(chat).is_some_and(|was| was != mode) && has_account(settings, harness);
    if switched {
        // Any harness's busy process is kept: a turn or a call of its runs
        // in it, which ending it would cut (Codex's, Muse's too, though they
        // keep no background work between turns).
        if busy() {
            tracing::info!(chat, harness, mode = mode.as_str(), "the thread's process was started in the other mode but is busy: kept, and looked at again at its next turn");
            return Stale::Busy(now);
        }
        tracing::info!(chat, harness, mode = mode.as_str(), "the thread's process was started in the other mode: it is ended for one that runs in this turn's");
        return Stale::End(now);
    }
    if file.is_none() {
        return Stale::Kept;
    }
    let mut started = STARTED_ON.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    match restart_for(started.get(chat), &now) {
        None => {
            // Kept, or nothing noted and nothing to end it for: noted as it is now.
            started.insert(chat.to_owned(), now);
            Stale::Kept
        }
        Some(now) if keeps_background(harness) && busy() => Stale::Busy(now),
        Some(now) => Stale::End(now),
    }
}

/// [`stale_process`] as a turn the hub asked for is about to begin.
/// `running_again`: the same turn, asked for again while it runs (a hub
/// that looked again after a reconnect sent it once more). Its process is
/// never ended under it and what it was started on stays noted as it is,
/// so the turn's end still says the grant it really ran on: kept, and
/// nothing looked at.
pub fn before_turn(paths: &Paths, settings: &Settings, chat: &str, harness: &str, mode: RunAuth, running_again: bool, busy: impl FnOnce() -> bool) -> Stale {
    if running_again {
        return Stale::Kept;
    }
    stale_process(paths, settings, chat, harness, mode, busy)
}

/// Whether the thread's Antigravity process was started on a leased token
/// that the folder's Cloud Code proxy no longer takes
/// ([`antigravity_ccpa_proxy::accepts_digest`]): neither the lease held now
/// nor a drain still lasting has it (taken back, its drain lapsed or let
/// go, an earlier stint of an account leased again). Every call it makes is
/// refused `410` at once, so the background work it holds can never run
/// again: it is no reason to keep it for a turn. False for any other
/// harness, a proxy not running, a process not started on a lease (its own
/// sign-in, one it renews, one not known, or nothing noted), or a token
/// still taken.
pub fn dead_proxied_lease(paths: &Paths, chat: &str, harness: &str) -> bool {
    proxied_token(paths, chat, harness).is_some_and(|token| !antigravity_ccpa_proxy::accepts_digest(paths, &token))
}

/// Whether the thread's Antigravity process may take no further turn on the
/// leased token it was started on: its lease is dead ([`dead_proxied_lease`]),
/// or its account was rotated out and drains for too short a time to carry a
/// turn, both told in one look ([`antigravity_ccpa_proxy::is_spent_digest`]). A drain is never
/// renewed, so a turn begun on one (often one that waits on a job or a timer
/// for many minutes) fails `410` ROTATED once it lapses, and that failure
/// ends the process and the background work it holds all the same: it is
/// ended before the turn instead, and the turn is told what ended with it
/// ([`crate::handoff::ended_work_note`]). One draining for longer is kept for its
/// background work, and looked at again at its next turn.
pub fn spent_proxied_lease(paths: &Paths, chat: &str, harness: &str) -> bool {
    proxied_token(paths, chat, harness).is_some_and(|token| antigravity_ccpa_proxy::is_spent_digest(paths, &token))
}

/// The digest of the leased token the thread's Antigravity process was
/// started on, where the folder's Cloud Code proxy serves it. None for any
/// other harness, a proxy not running, or a process not started on a lease.
fn proxied_token(paths: &Paths, chat: &str, harness: &str) -> Option<String> {
    if !is_antigravity(harness) || !antigravity_ccpa_proxy::is_active(paths) {
        return None;
    }
    // Read out: the proxy's lease is never locked under STARTED_ON.
    match STARTED_ON.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(chat) {
        Some(SignedIn::Leased { account, token, .. }) if is_leased_account(account) => Some(token.clone()),
        _ => None,
    }
}

/// What [`before_turn`]'s `busy` says of a thread's process: a turn still
/// running in it, or background work it holds. Not that work where its
/// lease is spent ([`spent_proxied_lease`]): it cannot outlast that lease,
/// so only a turn still running keeps it.
pub fn busy_for_turn(spent_lease: bool, holds_work: impl FnOnce() -> bool, turn_running: impl FnOnce() -> bool) -> bool {
    if spent_lease { turn_running() } else { holds_work() || turn_running() }
}

/// Whether `harness`'s settings give it an account of its own: only such a
/// harness runs in either mode.
fn has_account(settings: &Settings, harness: &str) -> bool {
    let id = pill_proto::api::harness_id(harness);
    settings.harnesses.iter().any(|table| pill_proto::api::harness_id(&table.harness) == id && table.account.is_some())
}

/// Whether ending `harness`'s process ends background work it holds: Claude
/// Code's shells and subagents live in its process, and Antigravity's
/// background commands and timers live in `agy_acp_server` (P1-E: ending it
/// mid-task left the session waiting on a task that never ends). OpenCode's
/// subagents live in its server. A busy one of any of them is kept for a new
/// grant until it is idle.
fn keeps_background(harness: &str) -> bool {
    matches!(pill_proto::api::harness_id(harness).as_str(), "claude-code" | "antigravity" | "opencode")
}

/// Whether a grant for `granted`, renewed or taken back as it arrives, has
/// the node look again at once at a parked process of a thread on `harness`
/// ([`stale_process`] on the thread's own line), not only at its next turn.
/// Only for the same harness, and only Claude Code's: a parked process with
/// a lapsed token is refused on every call it makes meanwhile (a wake when
/// its background work ends among them), and `busy` keeps one that holds
/// any background work. Antigravity runs on a lease per turn, so its
/// process is looked at only before a turn ([`before_turn`], where a busy
/// one is kept too), never swept between turns by a grant.
pub fn renewal_looks_at(settings: &Settings, granted: &str, harness: &str) -> bool {
    pill_proto::api::harness_id(harness) == "claude-code" && name_of(settings, granted) == name_of(settings, harness)
}

/// What a look at a thread's parked process came to after its harness's
/// sign-in was renewed or taken back ([`restart_parked`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Parked {
    /// No process left: its next run starts one afresh anyway.
    Gone,
    /// Started on the sign-in held now (or nothing to end it for): kept.
    Kept,
    /// Started on an earlier sign-in and idle: ended, and noted on the one
    /// held now. Says whether a process was there to end.
    Ended(bool),
    /// Started on an earlier sign-in but busy: kept, and not noted, so the
    /// thread's next turn looks again.
    Busy,
    /// Could not be ended: not noted, so the thread's next turn tries again.
    NotEnded(String),
}

/// A thread's parked harness process after its sign-in was renewed or
/// taken back, between turns: ended where it was started on the one
/// before, as before a turn ([`stale_process`]), so the next run starts
/// one that reads the sign-in held now. `has_process` and `busy` are asked
/// of the engine as it is now, and `end` ends its processes. One that
/// holds background work or subagents, or runs a turn, is kept: they would
/// die with it.
///
/// `mode`: the mode the thread's turns run in now, as its row keeps it.
#[allow(clippy::too_many_arguments)]
pub async fn restart_parked<F>(
    paths: &Paths,
    settings: &Settings,
    chat: &str,
    harness: &str,
    mode: RunAuth,
    has_process: impl FnOnce() -> bool,
    busy: impl FnOnce() -> bool,
    end: impl FnOnce() -> F,
) -> Parked
where
    F: std::future::Future<Output = anyhow::Result<bool>>,
{
    // Ended meanwhile (stopped, archived, reaped, or a turn failed).
    if !has_process() {
        return Parked::Gone;
    }
    match stale_process(paths, settings, chat, harness, mode, busy) {
        Stale::Kept => Parked::Kept,
        Stale::Busy(_) => Parked::Busy,
        Stale::End(signed_in) => match end().await {
            Ok(ended) => {
                started_on(chat, signed_in);
                STARTED_MODE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(chat);
                Parked::Ended(ended)
            }
            Err(err) => Parked::NotEnded(format!("{err:#}")),
        },
    }
}

/// The engine's ids of the threads whose harness process was started on a
/// sign-in noted here: the ones a renewed grant may have made stale.
pub fn started_chats() -> Vec<String> {
    STARTED_ON.lock().unwrap_or_else(std::sync::PoisonError::into_inner).keys().cloned().collect()
}

/// Notes the sign-in a thread's harness process runs on from now.
pub fn started_on(chat: &str, signed_in: SignedIn) {
    STARTED_ON.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(chat.to_owned(), signed_in);
}

/// A thread's processes ended (it was stopped for good, archived or
/// removed, or begins afresh): what they were started on is forgotten, and
/// none of them is starting any longer.
pub fn forget_started(chat: &str) {
    STARTED_ON.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(chat);
    STARTED_MODE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(chat);
    STARTING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(chat);
    note_doubt(chat, false);
}

/// The mode each thread's harness process was started in, by the engine's
/// id for the thread: noted as it starts (`crate::node::Shared`'s
/// `before_run`), beside [`STARTED_ON`], and forgotten with it.
static STARTED_MODE: Mutex<BTreeMap<String, RunAuth>> = Mutex::new(BTreeMap::new());

/// Notes the mode a thread's harness process is started in.
pub fn started_mode(chat: &str, mode: RunAuth) {
    STARTED_MODE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(chat.to_owned(), mode);
}

/// The mode a thread's harness process was started in, where noted.
pub fn started_mode_of(chat: &str) -> Option<RunAuth> {
    STARTED_MODE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(chat).copied()
}

/// Whether `chat`'s harness process, as noted, started on what is not
/// known: another sign-in was written while it started ([`drop_drifted`]).
/// A process is never bound so ([`bind_run_grant`] notes what is on disk),
/// so after a bind this says it drifted since: what `before_run` looks at
/// once it has noted the run, for a drift said before the run's note was
/// there to be put on no account (`crate::node::Shared`'s `note_bound_run`).
pub(crate) fn started_unknown(chat: &str) -> bool {
    matches!(STARTED_ON.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(chat), Some(SignedIn::Unknown))
}

#[cfg(test)]
pub(crate) fn is_starting(chat: &str) -> bool {
    STARTING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains_key(chat)
}

#[cfg(test)]
fn started_count(chat: &str) -> usize {
    STARTED_ON.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains_key(chat) as usize
}

#[cfg(test)]
fn started_as(chat: &str) -> Option<SignedIn> {
    STARTED_ON.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(chat).cloned()
}

/// What [`stale_process`] decides, from what the thread's process was
/// started on (`None` where nothing is noted, apart from
/// [`SignedIn::Unknown`], noted for what is not known) and the sign-in held
/// now.
fn restart_for(started: Option<&SignedIn>, now: &SignedIn) -> Option<SignedIn> {
    match started {
        // Started on what it may not hold (another sign-in written while it
        // started, [`drop_drifted`]): ended, whatever is held now, so the
        // next one reads it.
        Some(SignedIn::Unknown) => Some(now.clone()),
        Some(was) if was == now => None,
        // A newer token of the same account Antigravity's proxy serves:
        // kept, its calls sent on with it.
        Some(was) if same_proxied_account(was, now) => None,
        Some(_) => Some(now.clone()),
        // Nothing noted: ended where a leased token is to be read (ending a
        // thread with no process is nothing); a sign-in it renews itself,
        // or none, changes nothing.
        None if matches!(now, SignedIn::Leased { .. }) => Some(now.clone()),
        None => None,
    }
}

/// Whether `was` and `now` are both leases of one account that
/// Antigravity's proxy serves ([`SignedIn::Leased`]'s `proxied`), whatever
/// their tokens.
fn same_proxied_account(was: &SignedIn, now: &SignedIn) -> bool {
    matches!((was, now), (SignedIn::Leased { account: a, proxied: true, .. }, SignedIn::Leased { account: b, proxied: true, .. }) if a == b)
}

/// OpenCode's own account, as the hub grants it.
///
/// OpenCode keeps its sign-ins in its own store, which only OpenCode may
/// write: the node never opens it. The hub's grant leaves the sign-in in a
/// staging file in OpenCode's home ([`STAGING`], 0600); the node hands it
/// to OpenCode through OpenCode's own server, started for that alone on
/// the loopback address (`opencode serve`), behind a fresh password that
/// only its environment carries (never its arguments, which anyone on the
/// machine may read). The system gives it its port as it listens, and it is
/// sent nothing until it says that port on its own output, so that none of
/// it reaches another program. Only OpenCode 2 is ever started for it, and
/// only one that answers as OpenCode 2 is sent anything: OpenCode 1's
/// server passes what it does not know on to opencode.ai. Each credential
/// the node hands over is named [`PREFIX`]…: handing over a new one takes
/// back every other of Pill's, and a grant taken back takes back them all.
/// OpenCode's own sign-ins, of any other name, are never touched. The
/// server is ended, and waited on, however the hand-over ends.
///
/// What was handed over is noted by a digest of the staging file (never
/// the token): the same grant again starts nothing, and one not handed
/// over yet (OpenCode not installed when it came, or its server failing)
/// is at the next grant or turn.
pub(crate) mod opencode {
    use std::collections::BTreeMap;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::sync::{Arc, Mutex, OnceLock, PoisonError};
    use std::time::{Duration, Instant};

    use base64::Engine as _;
    use pill_proto::wire::Settings;
    use serde::{Deserialize, Serialize};
    use serde_json::{Map, Value, json};
    use sha2::{Digest, Sha256};
    use zeron_harness::opencode::{OPENCODE_2_INSTALL, is_opencode_1};

    use crate::harness_tools::Paths;

    /// Where the hub's grant leaves OpenCode's sign-in, in its home.
    pub(crate) const STAGING: &str = "{home}/xdg/state/pill-opencode-grant.json";
    /// What the id of every credential the node hands OpenCode starts with.
    pub(crate) const PREFIX: &str = "cred_pill_hub_";
    /// The folder in the grants' folder what was handed over is noted in.
    const SYNCED: &str = "opencode-synced";
    /// Where OpenCode keeps its store in its home, the sign-in handed over to
    /// it too: nothing a harness's settings name is written in it
    /// ([`crate::settings::never_a_sign_in`]).
    pub(crate) const STORE: &str = "xdg/data/opencode";
    /// OpenCode's folders in its home, its store's ([`STORE`]) among them.
    const DIRS: [&str; 4] = ["xdg/config/opencode", STORE, "xdg/state", "xdg/cache"];
    /// A config root of the hand-over's own, in OpenCode's home: the one its
    /// runs read names Pill's MCP servers (which `opencode serve` would start)
    /// and, through the gateway, the turn's model by variables it is not given.
    const CLEAN: &str = "xdg/state/pill-opencode-sync";
    const CLEAN_CONFIG: &str = "{\"$schema\":\"https://opencode.ai/config.json\",\"autoupdate\":false,\"share\":\"disabled\"}\n";
    /// How long OpenCode has to say its version.
    const VERSION_WITHIN: Duration = Duration::from_secs(10);
    /// How long OpenCode's server has to answer once started.
    const READY_WITHIN: Duration = Duration::from_secs(15);
    const POLL: Duration = Duration::from_millis(100);
    /// How long one call to it may take.
    const CALL_WITHIN: Duration = Duration::from_secs(10);
    /// How long it has to end once asked to, before it is killed (its
    /// group's end, Unix alone).
    #[cfg_attr(not(unix), allow(dead_code))]
    const STOP_WITHIN: Duration = Duration::from_secs(3);
    /// How long a turn's hand-over waits before its one more try.
    const RETRY_AFTER: Duration = Duration::from_millis(250);
    /// How long what its server said on its error output is waited for.
    const SAID_WITHIN: Duration = Duration::from_secs(1);
    /// The most of a line of its output read for its port.
    const LINE: u64 = 4096;
    /// The most of an answer read.
    const MOST: usize = 4 << 20;
    /// How long a credential with no expiry of its own is said to last.
    const LIFE_MS: u64 = 30 * 24 * 60 * 60 * 1000;
    const NOT_INSTALLED: &str = "OpenCode isn't installed on this machine, so the account Pill signed it in to can't be handed to it. Install it under Settings → Harnesses, then try again.";

    /// One hand-over at a time, so what is noted is always what OpenCode holds.
    static SYNCING: Mutex<()> = Mutex::new(());
    /// The hand-overs started off a grant's thread ([`sync_in_background`]).
    static PENDING: Mutex<Vec<std::thread::JoinHandle<()>>> = Mutex::new(Vec::new());
    /// The background hand-overs running, by the node's folder and harness:
    /// whether another was asked for meanwhile (run once more as it ends).
    static RUNNING: Mutex<BTreeMap<(PathBuf, String), bool>> = Mutex::new(BTreeMap::new());

    #[cfg(test)]
    thread_local! {
        /// [`READY_WITHIN`] and [`STOP_WITHIN`] for a test's own thread.
        static TIMEOUTS: std::cell::Cell<Option<(Duration, Duration)>> = const { std::cell::Cell::new(None) };
        /// What says a test's stand-in has started ([`with_timeouts`]).
        static STARTED: std::cell::RefCell<Option<Box<dyn Fn() -> bool>>> = const { std::cell::RefCell::new(None) };
    }

    /// Waits (30 s at most) for a test's stand-in to have started, so its
    /// short timeout is never spent on a slow machine starting Python.
    #[cfg(test)]
    fn wait_started() {
        let by = Instant::now() + Duration::from_secs(30);
        STARTED.with_borrow(|started| {
            while started.as_ref().is_some_and(|started| !started()) && Instant::now() < by {
                std::thread::sleep(Duration::from_millis(10));
            }
        });
    }

    #[cfg(test)]
    fn timeouts() -> Option<(Duration, Duration)> {
        TIMEOUTS.with(std::cell::Cell::get)
    }

    #[cfg(not(test))]
    fn timeouts() -> Option<(Duration, Duration)> {
        None
    }

    fn ready_within() -> Duration {
        timeouts().map_or(READY_WITHIN, |(ready, _)| ready)
    }

    #[cfg_attr(not(unix), allow(dead_code))]
    fn stop_within() -> Duration {
        timeouts().map_or(STOP_WITHIN, |(_, stop)| stop)
    }

    /// Runs `f` on this thread with OpenCode's server given `ready` to answer
    /// and `stop` to end: a test's timeouts, so it never waits 15 s. `ready`
    /// is counted from when `started` says the server has started.
    #[cfg(all(test, unix))]
    pub(crate) fn with_timeouts<T>(ready: Duration, stop: Duration, started: impl Fn() -> bool + 'static, f: impl FnOnce() -> T) -> T {
        TIMEOUTS.with(|cell| cell.set(Some((ready, stop))));
        STARTED.set(Some(Box::new(started)));
        let out = f();
        STARTED.set(None);
        TIMEOUTS.with(|cell| cell.set(None));
        out
    }

    /// Whether `harness` is OpenCode.
    pub(crate) fn is_opencode(harness: &str) -> bool {
        pill_proto::api::harness_id(harness) == "opencode"
    }

    /// What was last handed to OpenCode.
    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
    struct Synced {
        /// The credential's id.
        id: String,
        /// A digest of the staging file it was read from.
        digest: String,
    }

    /// The staging file, as the hub writes it. Never printed: it holds the token.
    #[derive(Deserialize)]
    struct Staged {
        schema_version: u64,
        id: String,
        #[serde(default, rename = "integrationID")]
        integration_id: Option<String>,
        #[serde(default, rename = "methodID")]
        method_id: Option<String>,
        access: String,
        #[serde(default)]
        expires: Option<u64>,
        #[serde(default)]
        server: Option<String>,
        #[serde(default, rename = "orgID")]
        org_id: Option<String>,
        #[serde(default, rename = "orgName")]
        org_name: Option<String>,
    }

    /// Why a hand-over through OpenCode's server failed, and whether one
    /// more try may go otherwise (it ended as it started, a call failed, a
    /// 5xx): never for what would fail the same again.
    #[derive(Debug)]
    struct Failure {
        why: String,
        transient: bool,
    }

    impl Failure {
        fn hard(why: impl Into<String>) -> Failure {
            Failure { why: why.into(), transient: false }
        }

        fn transient(why: impl Into<String>) -> Failure {
            Failure { why: why.into(), transient: true }
        }

        /// For an answer of `status` that is not a 2xx.
        fn of_status(status: u16, why: String) -> Failure {
            Failure { why, transient: status >= 500 }
        }
    }

    fn staging_path(paths: &Paths, harness: &str) -> Result<PathBuf, String> {
        let path = paths.write_target(harness, STAGING)?;
        paths.inside(&path)?;
        Ok(path)
    }

    fn read_staging(paths: &Paths, harness: &str) -> Result<Option<String>, String> {
        let path = staging_path(paths, harness)?;
        match std::fs::read_to_string(&path) {
            Ok(text) => Ok(Some(text)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(format!("{}: {err}", path.display())),
        }
    }

    /// Takes the staging file away: a grant taken back.
    pub(crate) fn remove_staging(paths: &Paths, harness: &str) -> Result<(), String> {
        let path = staging_path(paths, harness)?;
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(format!("{}: {err}", path.display())),
        }
    }

    fn synced_path(paths: &Paths, harness: &str) -> Result<PathBuf, String> {
        paths.harness_home(harness)?;
        Ok(super::grants_dir(paths).join(SYNCED).join(format!("{harness}.json")))
    }

    fn read_synced(paths: &Paths, harness: &str) -> Option<Synced> {
        let text = std::fs::read_to_string(synced_path(paths, harness).ok()?).ok()?;
        serde_json::from_str(&text).ok()
    }

    fn note_synced(paths: &Paths, harness: &str, synced: &Synced) -> Result<(), String> {
        let at = synced_path(paths, harness)?;
        let body = format!("{:#}\n", serde_json::to_value(synced).map_err(|err| err.to_string())?);
        super::write_private(paths, &super::grants_dir(paths), &at, &body).map(|_| ())
    }

    fn forget_synced(paths: &Paths, harness: &str) {
        if let Ok(at) = synced_path(paths, harness) {
            let _ = std::fs::remove_file(at);
        }
    }

    /// [`forget_synced`], saying why where the note could not be let go.
    fn forget_synced_strictly(paths: &Paths, harness: &str) -> Result<(), String> {
        let at = synced_path(paths, harness)?;
        match std::fs::remove_file(&at) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(format!("{}: {err}", at.display())),
        }
    }

    /// The harnesses noted as having handed OpenCode a credential of
    /// Pill's (`grants/opencode-synced/<harness>.json`), by the names they
    /// were noted under; none where the folder is not there, and why where
    /// it cannot be read.
    pub(crate) fn synced_harnesses(paths: &Paths) -> Result<Vec<String>, String> {
        let dir = super::grants_dir(paths).join(SYNCED);
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(format!("{}: {err}", dir.display())),
        };
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|err| format!("{}: {err}", dir.display()))?;
            let name = entry.file_name();
            if let Some(harness) = name.to_str().and_then(|name| name.strip_suffix(".json")).filter(|harness| !harness.is_empty() && !harness.starts_with('.')) {
                names.push(harness.to_owned());
            }
        }
        names.sort();
        Ok(names)
    }

    /// Takes back from OpenCode every credential of Pill's it holds, for a
    /// sandbox going to sleep ([`super::fence_sandbox_sleep`]): as [`sync`]
    /// does with `take_back`, but never said done while one may be left.
    /// Fails where its server fails (never tried twice), where its note
    /// cannot be let go, or where OpenCode 2 cannot be started while it is
    /// noted as handed one (OpenCode's store there): only an OpenCode 2 is
    /// ever handed one, so with none noted and none to start, none was.
    pub(crate) fn take_back_for_sleep(paths: &Paths, settings: &Settings, harness: &str) -> Result<(), String> {
        let _one = SYNCING.lock().unwrap_or_else(PoisonError::into_inner);
        let noted = match synced_path(paths, harness)?.symlink_metadata() {
            Ok(_) => true,
            Err(err) => err.kind() != std::io::ErrorKind::NotFound,
        };
        // Nothing of OpenCode's store here: nothing to take back.
        if !paths.harness_home(harness)?.join(STORE).is_dir() {
            return forget_synced_strictly(paths, harness);
        }
        let exe = match opencode_2(settings, harness) {
            Ok(exe) => exe,
            Err(why) if noted => return Err(why),
            Err(why) => {
                tracing::info!(harness = %harness, "nothing is noted as handed to OpenCode, and it cannot be started: nothing taken back from it: {why}");
                return Ok(());
            }
        };
        // Never tried twice: the hub's wait for the sleep's answer
        // (`REVOKE_WITHIN`) counts one server alone, and one that fails
        // keeps its note for the next.
        let taken_back = serve(paths, harness, &exe, false, Server::take_back_all)?;
        forget_synced_strictly(paths, harness)?;
        tracing::info!(harness = %harness, taken_back, "the sandbox goes to sleep: Pill's grants were taken back from OpenCode");
        Ok(())
    }

    fn digest_of(text: &str) -> String {
        Sha256::digest(text.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// An id that is safe in a path of OpenCode's API as it is.
    fn plain_id(id: &str) -> bool {
        !id.is_empty() && id.len() <= 200 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    }

    fn staged_of(text: &str) -> Result<Staged, String> {
        // Where it is not read, only where: serde's words may quote it.
        let staged: Staged = serde_json::from_str(text).map_err(|err| format!("OpenCode's grant could not be read (line {}, column {})", err.line(), err.column()))?;
        if staged.schema_version != 1 {
            return Err(format!("OpenCode's grant is of a version this node does not read ({})", staged.schema_version));
        }
        if !staged.id.starts_with(PREFIX) || !plain_id(&staged.id) {
            return Err("OpenCode's grant names a credential this node does not hand over".into());
        }
        if staged.integration_id.as_deref().is_some_and(|id| id != "opencode") {
            return Err("OpenCode's grant is for another integration than OpenCode's own".into());
        }
        if staged.access.trim().is_empty() {
            return Err("OpenCode's grant holds no token".into());
        }
        Ok(staged)
    }

    /// The credential OpenCode is handed: `POST /api/credential`'s body. Its
    /// refresh token is the hub's alone, so empty.
    fn credential_body(staged: &Staged, now_ms: u64) -> Value {
        let mut metadata = Map::new();
        for (key, value) in [("server", &staged.server), ("orgID", &staged.org_id), ("orgName", &staged.org_name)] {
            if let Some(value) = value.as_deref().map(str::trim).filter(|value| !value.is_empty()) {
                metadata.insert(key.to_owned(), json!(value));
            }
        }
        let method = staged.method_id.as_deref().map(str::trim).filter(|method| !method.is_empty()).unwrap_or("device");
        let expires = staged.expires.filter(|at| *at > 0).unwrap_or(now_ms.saturating_add(LIFE_MS));
        json!({
            "id": staged.id,
            "integrationID": "opencode",
            "value": {
                "type": "oauth",
                "methodID": method,
                "access": staged.access,
                "refresh": "",
                "expires": expires,
                "metadata": metadata,
            },
            "activate": true,
        })
    }

    /// OpenCode's command on this machine, as its settings find it.
    fn command(settings: &Settings, harness: &str) -> Option<PathBuf> {
        crate::settings::for_harness(settings, harness).and_then(|table| table.setup.as_ref()).and_then(crate::setup::find)
    }

    /// The version a line OpenCode printed names (`2.0.22`, `v1.18.21`,
    /// `opencode 2.0.22`), if any.
    pub(super) fn version_in(line: &str) -> Option<&str> {
        line.split_whitespace().find(|word| word.trim_start_matches(['v', 'V']).starts_with(|c: char| c.is_ascii_digit()))
    }

    /// What `exe --version` says (its version alone), asked with every
    /// harness's auto-update off, in throwaway folders and bounded; none
    /// where it says none.
    fn version_of(exe: &Path) -> Option<String> {
        let folders = crate::setup::ProbeFolders::new();
        let mut child = crate::process::with_spawn_lock(|| {
            Command::new(exe).arg("--version").envs(crate::setup::PROBE_NO_AUTO_UPDATE_ENV.iter().copied()).envs(folders.env()).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
        })
        .ok()?;
        let until = Instant::now() + VERSION_WITHIN;
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }
        }
        let output = child.wait_with_output().ok()?;
        if !output.status.success() {
            return None;
        }
        String::from_utf8_lossy(&output.stdout).lines().find_map(version_in).map(str::to_owned)
    }

    /// OpenCode's command, so long as it is OpenCode 2: anything else is
    /// never started for a hand-over, saying why.
    fn opencode_2(settings: &Settings, harness: &str) -> Result<PathBuf, String> {
        let exe = command(settings, harness).ok_or_else(|| NOT_INSTALLED.to_owned())?;
        match version_of(&exe) {
            Some(version) if !is_opencode_1(&version) => Ok(exe),
            Some(version) => Err(format!(
                "OpenCode 2.x is required for the account Pill signed it in to, and {} is OpenCode {version}. Install 2.x with `{OPENCODE_2_INSTALL}`, then try again.",
                exe.display()
            )),
            None => Err(format!("{} didn't say which OpenCode it is, so the account Pill signed it in to isn't handed to it", exe.display())),
        }
    }

    /// Whether the grant whose staging file may still be there was taken
    /// back, that file not put back yet ([`super::Held::taken_back`],
    /// [`super::is_put_back_pending`]): never handed over again. So too where
    /// the note cannot be read (its take-back, which reads it, could not be
    /// done), or is gone since ([`super::settle_gone_note`]).
    fn taken_back(paths: &Paths, harness: &str) -> bool {
        super::says_or_unknown(paths, harness, |held| held.taken_back || super::is_put_back_pending(paths, harness, held))
    }

    /// Whether [`sync`] has anything to do for `harness`: a staging file not
    /// handed over as it is, or one gone whose credential OpenCode may
    /// still hold (noted as handed over).
    fn wants_sync(paths: &Paths, harness: &str) -> bool {
        if taken_back(paths, harness) {
            return read_synced(paths, harness).is_some();
        }
        match read_staging(paths, harness) {
            Ok(Some(text)) => read_synced(paths, harness).is_none_or(|synced| synced.digest != digest_of(&text)),
            Ok(None) => read_synced(paths, harness).is_some(),
            Err(_) => true,
        }
    }

    /// Hands OpenCode the grant its staging file holds, where it was not
    /// handed over as it is; with none (or one taken back whose file could
    /// not go), takes back every credential of
    /// Pill's it holds, where one was handed over (or `take_back`: a held
    /// grant was just taken back, whatever is noted). `on_turn`: a turn on
    /// OpenCode's account waits on it, so OpenCode missing (or not 2.x) is
    /// an error, and a failure that may go otherwise is tried once more;
    /// otherwise it is handed over at the next grant or turn.
    pub(crate) fn sync(paths: &Paths, settings: &Settings, harness: &str, take_back: bool, on_turn: bool) -> Result<(), String> {
        let _one = SYNCING.lock().unwrap_or_else(PoisonError::into_inner);
        let staged_text = if take_back || taken_back(paths, harness) { None } else { read_staging(paths, harness)? };
        match staged_text {
            Some(text) => {
                let digest = digest_of(&text);
                if read_synced(paths, harness).is_some_and(|synced| synced.digest == digest) {
                    return Ok(());
                }
                let staged = staged_of(&text)?;
                let exe = match opencode_2(settings, harness) {
                    Ok(exe) => exe,
                    Err(why) if on_turn => return Err(why),
                    Err(why) => {
                        tracing::info!(harness = %harness, "OpenCode's grant is kept, and handed to it once it can be: {why}");
                        return Ok(());
                    }
                };
                // Noted as pending before anything is sent (its digest none
                // yet, so it is handed over again at the next try): a hand-over
                // that fails once OpenCode may hold the credential (its answer
                // lost, the list after it failed) still leaves a note, so every
                // take-back after it acts on it ([`take_back_for_sleep`]).
                // Only once the server is up and said it is 2.x: one never
                // sent anything leaves none.
                let pending = Synced { id: staged.id.clone(), digest: String::new() };
                let taken_back = serve(paths, harness, &exe, on_turn, |server| {
                    note_synced(paths, harness, &pending).map_err(Failure::hard)?;
                    server.hand_over(&staged)
                })?;
                note_synced(paths, harness, &Synced { id: staged.id.clone(), digest })?;
                tracing::info!(harness = %harness, taken_back, "OpenCode's grant was handed to it");
                Ok(())
            }
            None => {
                if !take_back && read_synced(paths, harness).is_none() {
                    return Ok(());
                }
                // Nothing of OpenCode's store here: nothing to take back.
                if !paths.harness_home(harness)?.join(STORE).is_dir() {
                    forget_synced(paths, harness);
                    return Ok(());
                }
                let exe = match opencode_2(settings, harness) {
                    Ok(exe) => exe,
                    Err(why) => {
                        tracing::info!(harness = %harness, "what Pill handed OpenCode is taken back once it can be: {why}");
                        return Ok(());
                    }
                };
                let taken_back = match serve(paths, harness, &exe, on_turn, Server::take_back_all) {
                    Ok(taken_back) => taken_back,
                    Err(why) => {
                        // A take-back that failed with nothing noted (a grant
                        // held whose hand-over left no note) is noted now, so
                        // the next take-back, and the sandbox's sleep, try
                        // again rather than take it as never handed over.
                        if take_back
                            && read_synced(paths, harness).is_none()
                            && let Err(err) = note_synced(paths, harness, &Synced::default())
                        {
                            tracing::warn!(harness = %harness, "a failed take-back from OpenCode could not be noted: {err}");
                        }
                        return Err(why);
                    }
                };
                forget_synced(paths, harness);
                tracing::info!(harness = %harness, taken_back, "Pill's grants were taken back from OpenCode");
                Ok(())
            }
        }
    }

    /// A grant taken back (`wrote`: a held one with it): taken back from
    /// OpenCode now, before the frame that took it back is done. Nothing
    /// held and nothing handed over: nothing started. A take-back that
    /// fails is said, and keeps its note, so the next tries again.
    pub(crate) fn take_back_now(paths: &Paths, settings: &Settings, harness: &str, wrote: bool) -> Result<(), String> {
        if !wrote && read_synced(paths, harness).is_none() {
            return Ok(());
        }
        sync(paths, settings, harness, true, false).inspect_err(|why| {
            tracing::warn!(harness = %harness, "what Pill handed OpenCode was not taken back; it is tried again: {why}");
        })
    }

    /// [`sync`] off the caller's thread, where it has anything to do: a
    /// grant from the hub, whose frames behind it never wait on OpenCode.
    /// One running for this node and harness already runs once more as it
    /// ends, rather than another beside it.
    pub(crate) fn sync_in_background(paths: &Paths, settings: &Settings, harness: &str) {
        if !wants_sync(paths, harness) {
            return;
        }
        let key = (paths.data.clone(), harness.to_owned());
        {
            let mut running = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(again) = running.get_mut(&key) {
                *again = true;
                return;
            }
            running.insert(key.clone(), false);
        }
        let (paths, settings, name, mine) = (paths.clone(), settings.clone(), harness.to_owned(), key.clone());
        let spawned = std::thread::Builder::new().name("opencode-grant".into()).spawn(move || {
            loop {
                if let Err(why) = sync(&paths, &settings, &name, false, false) {
                    tracing::warn!(harness = %name, "OpenCode's grant was not handed to it: {why}");
                }
                let mut running = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
                match running.get_mut(&mine) {
                    Some(again) if *again => *again = false,
                    _ => {
                        running.remove(&mine);
                        return;
                    }
                }
            }
        });
        match spawned {
            Ok(handle) => {
                let mut pending = PENDING.lock().unwrap_or_else(PoisonError::into_inner);
                pending.retain(|handle| !handle.is_finished());
                pending.push(handle);
            }
            Err(err) => {
                RUNNING.lock().unwrap_or_else(PoisonError::into_inner).remove(&key);
                tracing::warn!(harness = %harness, "OpenCode's grant was not handed to it: {err}");
            }
        }
    }

    /// Waits for every hand-over started off a grant's thread to end.
    #[cfg(test)]
    pub(crate) fn settle() {
        loop {
            let handles = std::mem::take(&mut *PENDING.lock().unwrap_or_else(PoisonError::into_inner));
            if handles.is_empty() {
                return;
            }
            for handle in handles {
                let _ = handle.join();
            }
        }
    }

    /// Runs `f` against OpenCode's server ([`with_server`]); `retry`: once
    /// more, on a server of its own, where the first failed in a way that
    /// may go otherwise.
    fn serve<T>(paths: &Paths, harness: &str, exe: &Path, retry: bool, f: impl Fn(&mut Server) -> Result<T, Failure>) -> Result<T, String> {
        match with_server(paths, harness, exe, &f) {
            Ok(out) => Ok(out),
            Err(failure) if retry && failure.transient => {
                tracing::info!(harness = %harness, "OpenCode's server failed once; trying once more: {}", failure.why);
                std::thread::sleep(RETRY_AFTER);
                with_server(paths, harness, exe, &f).map_err(|failure| failure.why)
            }
            Err(failure) => Err(failure.why),
        }
    }

    /// Runs `f` against OpenCode's server, started for it alone and ended
    /// (and waited on) however it ends.
    fn with_server<T>(paths: &Paths, harness: &str, exe: &Path, f: impl FnOnce(&mut Server) -> Result<T, Failure>) -> Result<T, Failure> {
        let mut server = Server::start(paths, harness, exe)?;
        server.ready()?;
        f(&mut server)
    }

    /// `opencode serve`, on the loopback address, in OpenCode's home.
    struct Server {
        child: Child,
        /// Its process group: it, and whatever it started.
        group: i32,
        /// The port it said it listens on, once it has.
        port: Arc<OnceLock<u16>>,
        /// `Authorization`'s value.
        auth: String,
        password: String,
        /// The last of what it said on its error output, and what reads it.
        said: Arc<Mutex<Vec<u8>>>,
        reader: Option<std::thread::JoinHandle<()>>,
    }

    fn make_dir(paths: &Paths, dir: &Path) -> Result<(), String> {
        use pill_platform::storage::{OsStorage, PrivateStorage};
        paths.inside(dir)?;
        OsStorage.create_dir_all_private(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
        paths.inside(dir)
    }

    /// The port in the line `opencode serve` prints once it listens (`server
    /// listening on http://127.0.0.1:4096`): none for any other line, or for
    /// another address than the one it was told to listen on.
    pub(super) fn port_said(line: &str) -> Option<u16> {
        let (_, url) = line.split_once("listening on http://")?;
        let address: SocketAddrV4 = url.trim().trim_end_matches('/').parse().ok()?;
        (*address.ip() == Ipv4Addr::LOCALHOST && address.port() != 0).then_some(address.port())
    }

    /// Reads all it prints, as long as it runs (a full pipe would hold it
    /// up), keeping the first port it says it listens on.
    pub(super) fn read_port(pipe: impl Read, port: &OnceLock<u16>) {
        let mut pipe = BufReader::new(pipe);
        let mut line = Vec::new();
        while matches!(pipe.by_ref().take(LINE).read_until(b'\n', &mut line), Ok(n) if n > 0) {
            // A line cut short may hold a port cut short.
            if line.ends_with(b"\n")
                && let Some(said) = port_said(&String::from_utf8_lossy(&line))
            {
                let _ = port.set(said);
            }
            line.clear();
        }
    }

    impl Server {
        fn start(paths: &Paths, harness: &str, exe: &Path) -> Result<Server, Failure> {
            // Its whole tree is ended with it: a process group, which only
            // Unix has here (`process_group`, `killpg` in `end_group`). Not
            // started where the process seam is not there, nor off Unix even
            // once it is (Windows' job objects, W1d): this server is never
            // held there until it is moved onto that seam.
            pill_platform::require(pill_platform::Seam::Process, &pill_platform::process::capability()).map_err(|err| Failure::hard(format!("OpenCode's server is not started here: {err}")))?;
            if !cfg!(unix) {
                return Err(Failure::hard("OpenCode's server is not started here: its process tree is ended only as a Unix process group"));
            }
            let home = paths.harness_home(harness).map_err(Failure::hard)?;
            for dir in DIRS {
                make_dir(paths, &home.join(dir)).map_err(Failure::hard)?;
            }
            let clean = home.join(CLEAN);
            make_dir(paths, &clean.join("opencode")).map_err(Failure::hard)?;
            let config = clean.join("opencode/opencode.json");
            super::write_private(paths, &home, &config, CLEAN_CONFIG).map_err(Failure::hard)?;
            let password = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
            let mut command = Command::new(exe);
            command
                // Port 0: a free one, its own from the moment it is chosen.
                // One chosen here could be another program's before it listens.
                .args(["serve", "--hostname", "127.0.0.1", "--port", "0"])
                .current_dir(&clean)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            #[cfg(unix)]
            std::os::unix::process::CommandExt::process_group(&mut command, 0);
            // Nothing of the node's own OpenCode, folders or model leaks in.
            for (name, _) in std::env::vars_os() {
                let said = name.to_string_lossy();
                if said.starts_with("OPENCODE") || said.starts_with("XDG_") || said.starts_with("PILL_MODEL") {
                    command.env_remove(&name);
                }
            }
            // As the harness starts it: its own folder first on its `PATH`
            // (a launcher's `node` or `bun` beside it), and the password by
            // both of OpenCode's names for it.
            if let Some(dir) = exe.parent().filter(|dir| !dir.as_os_str().is_empty()) {
                let rest = std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect::<Vec<_>>()).unwrap_or_default();
                if let Ok(path) = std::env::join_paths(std::iter::once(dir.to_path_buf()).chain(rest)) {
                    command.env("PATH", path);
                }
            }
            command
                .env("XDG_CONFIG_HOME", &clean)
                .env("XDG_DATA_HOME", home.join("xdg/data"))
                .env("XDG_STATE_HOME", home.join("xdg/state"))
                .env("XDG_CACHE_HOME", home.join("xdg/cache"))
                .env("OPENCODE_CONFIG", &config)
                .env("OPENCODE_DISABLE_AUTOUPDATE", "1")
                .env("DO_NOT_TRACK", "1")
                .env("OPENCODE_PASSWORD", &password)
                .env("OPENCODE_SERVER_PASSWORD", &password)
                .env("OPENCODE_SERVER_USERNAME", "opencode")
                .env("OPENCODE_CLIENT", "zeron");
            let mut child = crate::process::with_spawn_lock(|| command.spawn()).map_err(|err| Failure::hard(format!("OpenCode's server could not be started ({}): {err}", exe.display())))?;
            #[cfg(unix)]
            let group = i32::try_from(child.id()).unwrap_or(0);
            #[cfg(not(unix))]
            let group = 0;
            let port = Arc::new(OnceLock::new());
            if let Some(pipe) = child.stdout.take() {
                let port = port.clone();
                // Not started: its port is never known, so it is ended, its time up.
                let _ = std::thread::Builder::new().name("opencode-serve-stdout".into()).spawn(move || read_port(pipe, &port));
            }
            let said = Arc::new(Mutex::new(Vec::new()));
            let reader = child.stderr.take().and_then(|mut pipe| {
                let keep = said.clone();
                std::thread::Builder::new()
                    .name("opencode-serve-stderr".into())
                    .spawn(move || {
                        let mut buf = [0u8; 4096];
                        while let Ok(n) = pipe.read(&mut buf) {
                            if n == 0 {
                                break;
                            }
                            let mut kept = keep.lock().unwrap_or_else(PoisonError::into_inner);
                            kept.extend_from_slice(&buf[..n]);
                            let over = kept.len().saturating_sub(2048);
                            kept.drain(..over);
                        }
                    })
                    .ok()
            });
            let auth = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("opencode:{password}")));
            Ok(Server { child, group, port, auth, password, said, reader })
        }

        /// The last of what it said, its password never among it: once its
        /// error output has ended (it has), or a moment for it.
        fn said(&mut self) -> String {
            if let Some(reader) = self.reader.take() {
                let by = Instant::now() + SAID_WITHIN;
                while !reader.is_finished() && Instant::now() < by {
                    std::thread::sleep(Duration::from_millis(10));
                }
                if reader.is_finished() {
                    let _ = reader.join();
                }
            }
            let kept = self.said.lock().unwrap_or_else(PoisonError::into_inner);
            let text = String::from_utf8_lossy(&kept).replace(&self.password, "…");
            let text = text.trim();
            let from = text.char_indices().rev().nth(399).map_or(0, |(at, _)| at);
            if text.is_empty() {
                return String::new();
            }
            format!(": {}", &text[from..])
        }

        /// Waits for it to answer `GET /api/info` as OpenCode 2 (a version
        /// in JSON): anything else (a page, no version, OpenCode 1) is never
        /// sent anything more.
        fn ready(&mut self) -> Result<(), Failure> {
            #[cfg(test)]
            wait_started();
            let within = ready_within();
            let by = Instant::now() + within;
            loop {
                if let Ok(Some(status)) = self.child.try_wait() {
                    return Err(Failure::transient(format!("OpenCode's server ended before it answered ({status}){}", self.said())));
                }
                let last = match self.call("GET", "/api/info", None) {
                    Ok((status, body)) if (200..300).contains(&status) => {
                        return match version_said(&body) {
                            Some(version) if !is_opencode_1(&version) => Ok(()),
                            Some(version) => Err(Failure::hard(format!("OpenCode's server answered as OpenCode {version}; OpenCode 2.x is required, so nothing was sent to it"))),
                            None => Err(Failure::hard("OpenCode's server did not answer as OpenCode 2 (no version from /api/info), so nothing was sent to it")),
                        };
                    }
                    Ok((401 | 403, _)) => return Err(Failure::hard("OpenCode's server refused the password it was started with")),
                    Ok((status, _)) => format!("HTTP {status}"),
                    Err(failure) => failure.why,
                };
                if Instant::now() >= by {
                    return Err(Failure::hard(format!("OpenCode's server did not answer within {within:?} ({last})")));
                }
                std::thread::sleep(POLL);
            }
        }

        /// One call: its status and body. Nothing is sent before it said the
        /// port it listens on, nor once it has ended. Its errors never hold
        /// what was sent.
        fn call(&mut self, method: &str, path: &str, body: Option<&Value>) -> Result<(u16, Vec<u8>), Failure> {
            let Some(&port) = self.port.get() else {
                return Err(Failure::transient("it has not said which port it listens on"));
            };
            let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
            let failed = |err: std::io::Error| Failure::transient(format!("{method} {path}: {err}"));
            let mut stream = TcpStream::connect_timeout(&address, CALL_WITHIN).map_err(failed)?;
            // Asked once connected, before anything is sent: had it ended, its
            // port could be another program's by now. What it said is left out:
            // it may have been handed a token.
            match self.child.try_wait() {
                Ok(None) => {}
                Ok(Some(status)) => return Err(Failure::transient(format!("{method} {path}: OpenCode's server had ended ({status}), so nothing was sent"))),
                Err(err) => return Err(failed(err)),
            }
            stream.set_read_timeout(Some(CALL_WITHIN)).map_err(failed)?;
            stream.set_write_timeout(Some(CALL_WITHIN)).map_err(failed)?;
            let body = body.map(Value::to_string).unwrap_or_default();
            let mut head = format!(
                "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: {}\r\nAccept: application/json\r\nConnection: close\r\nContent-Length: {}\r\n",
                port,
                self.auth,
                body.len()
            );
            if !body.is_empty() {
                head.push_str("Content-Type: application/json\r\n");
            }
            head.push_str("\r\n");
            stream.write_all(head.as_bytes()).map_err(failed)?;
            stream.write_all(body.as_bytes()).map_err(failed)?;
            stream.flush().map_err(failed)?;
            let by = Instant::now() + CALL_WITHIN;
            let mut answer = Vec::new();
            let mut buf = [0u8; 16 * 1024];
            loop {
                let n = stream.read(&mut buf).map_err(failed)?;
                answer.extend_from_slice(&buf[..n]);
                if answer.len() > MOST {
                    return Err(Failure::hard(format!("{method} {path}: an answer past {MOST} bytes")));
                }
                if let Some(done) = response_of(&answer, n == 0).map_err(|why| Failure::transient(format!("{method} {path}: {why}")))? {
                    return Ok(done);
                }
                if Instant::now() >= by {
                    return Err(Failure::transient(format!("{method} {path}: no whole answer within {} s", CALL_WITHIN.as_secs())));
                }
            }
        }

        /// Hands it `staged`, then takes back every other credential of
        /// Pill's. Says how many were taken back.
        fn hand_over(&mut self, staged: &Staged) -> Result<usize, Failure> {
            let now = u64::try_from(crate::node::now_ms()).unwrap_or(0);
            let (status, _) = self.call("POST", "/api/credential", Some(&credential_body(staged, now)))?;
            if !(200..300).contains(&status) {
                return Err(Failure::of_status(status, format!("OpenCode refused the sign-in Pill handed it (HTTP {status})")));
            }
            let ids = self.credentials()?;
            if !ids.contains(&staged.id) {
                tracing::warn!("OpenCode did not list the credential Pill handed it");
            }
            self.take_back(ids.iter().filter(|id| **id != staged.id))
        }

        /// Takes back every credential of Pill's it holds.
        fn take_back_all(&mut self) -> Result<usize, Failure> {
            let ids = self.credentials()?;
            self.take_back(ids.iter())
        }

        /// The ids of the credentials it holds.
        fn credentials(&mut self) -> Result<Vec<String>, Failure> {
            let (status, body) = self.call("GET", "/api/credential", None)?;
            if !(200..300).contains(&status) {
                return Err(Failure::of_status(status, format!("OpenCode did not list its credentials (HTTP {status})")));
            }
            let value: Value = serde_json::from_slice(&body).map_err(|_| Failure::hard("OpenCode's list of credentials is not JSON"))?;
            Ok(ids_in(&value))
        }

        /// Takes back those of `ids` that are Pill's. Says how many.
        fn take_back<'a>(&mut self, ids: impl Iterator<Item = &'a String>) -> Result<usize, Failure> {
            let mut taken = 0;
            for id in ids.filter(|id| id.starts_with(PREFIX)) {
                if !plain_id(id) {
                    tracing::warn!("a credential of Pill's in OpenCode has an id this node does not send in a path: left");
                    continue;
                }
                let (status, _) = self.call("DELETE", &format!("/api/credential/{id}"), None)?;
                if !(200..300).contains(&status) && status != 404 {
                    return Err(Failure::of_status(status, format!("OpenCode did not take back an earlier sign-in of Pill's (HTTP {status})")));
                }
                taken += 1;
            }
            Ok(taken)
        }
    }

    impl Drop for Server {
        /// Ended however the hand-over went: asked to (SIGTERM to its whole
        /// group, what it started too, even once it has ended itself), then
        /// killed, and always waited on.
        fn drop(&mut self) {
            if self.group <= 0 {
                let _ = self.child.kill();
                let _ = self.child.wait();
                return;
            }
            #[cfg(unix)]
            self.end_group();
            let _ = self.child.wait();
        }
    }

    impl Server {
        /// SIGTERM to its whole group, a wait, then SIGKILL to what is left.
        #[cfg(unix)]
        fn end_group(&mut self) {
            if matches!(self.child.try_wait(), Ok(None)) || crate::routines::group_alive(self.group) {
                signal_group(self.group, libc::SIGTERM);
            }
            let by = Instant::now() + stop_within();
            loop {
                let ended = !matches!(self.child.try_wait(), Ok(None));
                if (ended && !crate::routines::group_alive(self.group)) || Instant::now() >= by {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            if crate::routines::group_alive(self.group) {
                signal_group(self.group, libc::SIGKILL);
            }
        }
    }

    #[cfg(unix)]
    fn signal_group(group: i32, signal: i32) {
        if group > 0 {
            // SAFETY: a signal to the process group of a server this node started.
            unsafe {
                libc::killpg(group, signal);
            }
        }
    }

    /// The version `GET /api/info` answers with: `version`, or `data.version`.
    pub(super) fn version_said(body: &[u8]) -> Option<String> {
        let value: Value = serde_json::from_slice(body).ok()?;
        value.get("version").or_else(|| value.pointer("/data/version")).and_then(Value::as_str).map(str::trim).filter(|version| !version.is_empty()).map(str::to_owned)
    }

    /// The credentials' ids in `GET /api/credential`'s answer: its `data`,
    /// or the list itself.
    fn ids_in(value: &Value) -> Vec<String> {
        let list = match value {
            Value::Array(items) => items.as_slice(),
            Value::Object(object) => object.get("data").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default(),
            _ => &[],
        };
        list.iter().filter_map(|item| item.get("id").and_then(Value::as_str)).map(str::to_owned).collect()
    }

    /// An HTTP/1 answer read so far (`ended`: all of it): its status and body
    /// once whole, none while more is to come.
    pub(super) fn response_of(answer: &[u8], ended: bool) -> Result<Option<(u16, Vec<u8>)>, String> {
        let Some(at) = answer.windows(4).position(|w| w == b"\r\n\r\n") else {
            return if ended { Err("the answer ended before its headers did".into()) } else { Ok(None) };
        };
        let head = String::from_utf8_lossy(&answer[..at]);
        let rest = &answer[at + 4..];
        let mut lines = head.split("\r\n");
        let status_line = lines.next().unwrap_or_default();
        let mut parts = status_line.split_whitespace();
        let (Some(version), Some(code)) = (parts.next(), parts.next()) else { return Err("no status line".into()) };
        if !version.starts_with("HTTP/1.") {
            return Err("not an HTTP/1 answer".into());
        }
        let status: u16 = code.parse().map_err(|_| "no status".to_owned())?;
        let (mut length, mut chunked) = (None, false);
        for line in lines {
            let Some((name, value)) = line.split_once(':') else { continue };
            let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
            if name == "content-length" {
                length = Some(value.parse::<usize>().map_err(|_| "a length that is no number".to_owned())?);
            } else if name == "transfer-encoding" && value.to_ascii_lowercase().contains("chunked") {
                chunked = true;
            }
        }
        if status == 204 || status == 304 || (100..200).contains(&status) {
            return Ok(Some((status, Vec::new())));
        }
        if chunked {
            return match dechunk(rest)? {
                Some(body) => Ok(Some((status, body))),
                None if ended => Err("the answer ended inside a chunk".into()),
                None => Ok(None),
            };
        }
        match length {
            Some(length) if rest.len() >= length => Ok(Some((status, rest[..length].to_vec()))),
            Some(_) if ended => Err("the answer ended before its body did".into()),
            Some(_) => Ok(None),
            None if ended => Ok(Some((status, rest.to_vec()))),
            None => Ok(None),
        }
    }

    /// A chunked body, once its last chunk is in.
    pub(super) fn dechunk(mut data: &[u8]) -> Result<Option<Vec<u8>>, String> {
        let mut body = Vec::new();
        loop {
            let Some(end) = data.windows(2).position(|w| w == b"\r\n") else { return Ok(None) };
            let line = String::from_utf8_lossy(&data[..end]);
            let size = usize::from_str_radix(line.split(';').next().unwrap_or_default().trim(), 16).map_err(|_| "a chunk's size that is no number".to_owned())?;
            data = &data[end + 2..];
            if size == 0 {
                return Ok(Some(body));
            }
            let whole = size.checked_add(2).filter(|_| size <= MOST).ok_or_else(|| "a chunk past what is read".to_owned())?;
            if data.len() < whole {
                return Ok(None);
            }
            body.extend_from_slice(&data[..size]);
            data = &data[whole..];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::wire::GrantFile;
    use serde_json::json;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    #[cfg(unix)]
    use std::time::Duration;

    /// Where a `sessionStarted` written after a process bound at
    /// [`JournalAt::default`] stands: it settles that process.
    const SETTLED_AT: JournalAt = JournalAt { era: 0, seq: 1 };

    fn grant(version: u64, files: Vec<GrantFile>) -> HarnessGrant {
        HarnessGrant { harness: "claude-code".into(), account: "Claude Max".into(), version, expires_at: None, files, revoked: false }
    }

    fn claude(token: &str) -> GrantFile {
        GrantFile { path: "{home}/.claude/.credentials.json".into(), write: GrantWrite::Key { key: "claudeAiOauth".into(), value: json!({ "accessToken": token, "refreshToken": "" }) } }
    }

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch() -> (Scratch, Paths) {
        let dir = std::env::temp_dir().join(format!("pill-node-grants-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let paths = Paths::with_home(&dir, PathBuf::new());
        (Scratch(dir), paths)
    }

    #[cfg(unix)]
    #[test]
    fn a_grant_keeps_the_harnesses_own_sign_in_aside_and_puts_it_back_when_revoked() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let file = paths.write_target("claude-code", "{home}/.claude/.credentials.json").unwrap();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        // Its own sign-in, and an MCP server's beside it.
        std::fs::write(&file, json!({ "claudeAiOauth": { "accessToken": "own", "refreshToken": "own-refresh" }, "mcpOAuth": { "x": 1 } }).to_string()).unwrap();
        apply(&paths, &settings, &grant(3, vec![claude("granted")])).unwrap();
        let now: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!((now["claudeAiOauth"]["accessToken"].as_str(), now["claudeAiOauth"]["refreshToken"].as_str()), (Some("granted"), Some("")));
        assert_eq!(now["mcpOAuth"]["x"], 1, "the keys beside it are kept");
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        // An older grant is not written; a newer one is.
        apply(&paths, &settings, &grant(2, vec![claude("older")])).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("granted"));
        apply(&paths, &settings, &grant(4, vec![claude("newer")])).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("newer"));
        // The MCP sign-in changed meanwhile: it stays as it is now.
        let mut now: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        now["mcpOAuth"]["x"] = json!(2);
        std::fs::write(&file, now.to_string()).unwrap();
        apply(&paths, &settings, &HarnessGrant { revoked: true, files: Vec::new(), ..grant(5, Vec::new()) }).unwrap();
        let back: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!((back["claudeAiOauth"]["refreshToken"].as_str(), back["mcpOAuth"]["x"].as_i64()), (Some("own-refresh"), Some(2)));
    }

    /// The access token Claude Code's credentials hold, if any.
    fn claude_token(paths: &Paths) -> Option<String> {
        let file = paths.write_target("claude-code", "{home}/.claude/.credentials.json").unwrap();
        let text = std::fs::read_to_string(file).ok()?;
        serde_json::from_str::<Value>(&text).ok()?["claudeAiOauth"]["accessToken"].as_str().map(str::to_owned)
    }

    fn turn_with(grant: HarnessGrant) -> TurnAuth {
        TurnAuth::Account { grant: Some(grant) }
    }

    fn taken_back(version: u64, account: &str) -> HarnessGrant {
        HarnessGrant { revoked: true, files: Vec::new(), account: account.into(), ..grant(version, Vec::new()) }
    }

    /// #11486 R1: a turn's start the node took before a grant was taken
    /// back (targeted, or blanket) never writes its grant once its thread's
    /// line reaches it, held before or not, and nothing of it touches the
    /// disk; the turn fails saying why.
    #[test]
    fn a_turn_taken_before_its_grant_was_taken_back_never_writes_it() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        // Nothing held yet when the targeted take-back came.
        let stamped = next_order_epoch();
        assert!(!apply(&paths, &settings, &taken_back(6, "Claude Max")).unwrap(), "nothing held: nothing put back");
        let refused = take_turn_reporting_drift_at(&paths, &settings, "claude-code", Some(&turn_with(grant(5, vec![claude("late")]))), Some(stamped));
        assert_eq!(refused.outcome, Err(TAKEN_BACK_BEFORE_TURN.to_owned()));
        assert_eq!(claude_token(&paths), None, "no credential written");
        assert!(!held_path(&paths, "claude-code").unwrap().exists(), "no note of it either");

        // The blanket take-back (no account, version 0) fences as well.
        let stamped = next_order_epoch();
        apply(&paths, &settings, &taken_back(0, "")).unwrap();
        let refused = take_turn_reporting_drift_at(&paths, &settings, "claude-code", Some(&turn_with(grant(5, vec![claude("late")]))), Some(stamped));
        assert_eq!(refused.outcome, Err(TAKEN_BACK_BEFORE_TURN.to_owned()));
        assert_eq!(claude_token(&paths), None);

        // Held before: put back by the take-back, never written again by
        // the turn taken before it.
        apply(&paths, &settings, &grant(5, vec![claude("held")])).unwrap();
        assert_eq!(claude_token(&paths).as_deref(), Some("held"));
        let stamped = next_order_epoch();
        assert!(apply(&paths, &settings, &taken_back(6, "Claude Max")).unwrap());
        assert_eq!(claude_token(&paths), None);
        assert!(take_turn_reporting_drift_at(&paths, &settings, "claude-code", Some(&turn_with(grant(5, vec![claude("held")]))), Some(stamped)).outcome.is_err());
        assert_eq!(claude_token(&paths), None);
        assert!(!held_path(&paths, "claude-code").unwrap().exists());

        // Another harness's take-back fences none of this one's turns.
        let stamped = next_order_epoch();
        apply(&paths, &settings, &HarnessGrant { harness: "codex".into(), ..taken_back(1, "") }).unwrap();
        assert_eq!(take_turn_reporting_drift_at(&paths, &settings, "claude-code", Some(&turn_with(grant(5, vec![claude("other")]))), Some(stamped)).outcome, Ok(RunAuth::Account));
        assert_eq!(claude_token(&paths).as_deref(), Some("other"));
    }

    /// A desktop node's turn is not numbered: one that waited on its thread's
    /// line as its grant was taken back writes it all the same, and it stays
    /// until the hub takes it back again, as it does before every turn off a
    /// grant on a node it ever granted the harness (`pill-hub`'s
    /// `Grants::take_back_once`), of any account and at version 0.
    #[test]
    fn a_grant_written_behind_its_take_back_goes_at_the_next() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        assert!(!apply(&paths, &settings, &taken_back(6, "Claude Max")).unwrap(), "nothing held yet");
        assert_eq!(take_turn_reporting_drift_at(&paths, &settings, "claude-code", Some(&turn_with(grant(5, vec![claude("late")]))), None).outcome, Ok(RunAuth::Account));
        assert_eq!(claude_token(&paths).as_deref(), Some("late"), "written behind the take-back");
        assert!(apply(&paths, &settings, &taken_back(0, "")).unwrap(), "taken back");
        assert_eq!(claude_token(&paths), None);
        assert!(!held_path(&paths, "claude-code").unwrap().exists());
        assert!(!apply(&paths, &settings, &taken_back(0, "")).unwrap(), "nothing left of it");
    }

    /// A sign-in the hub keeps is numbered by token refreshes alone: on one
    /// connection, Account (v5), then taken back (v6) for a turn on an API
    /// provider, then Account again carries the very same v5, and a turn
    /// taken after the take-back writes it.
    #[test]
    fn account_then_taken_back_then_account_writes_the_same_grant_again() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let first = next_order_epoch();
        assert_eq!(take_turn_reporting_drift_at(&paths, &settings, "claude-code", Some(&turn_with(grant(5, vec![claude("v5")]))), Some(first)).outcome, Ok(RunAuth::Account));
        assert_eq!(claude_token(&paths).as_deref(), Some("v5"));
        apply(&paths, &settings, &taken_back(6, "Claude Max")).unwrap();
        assert_eq!(claude_token(&paths), None);
        let again = next_order_epoch();
        assert_eq!(take_turn_reporting_drift_at(&paths, &settings, "claude-code", Some(&turn_with(grant(5, vec![claude("v5")]))), Some(again)).outcome, Ok(RunAuth::Account));
        assert_eq!(claude_token(&paths).as_deref(), Some("v5"));
        // The same after a blanket take-back.
        apply(&paths, &settings, &taken_back(0, "")).unwrap();
        let again = next_order_epoch();
        assert!(take_turn_reporting_drift_at(&paths, &settings, "claude-code", Some(&turn_with(grant(5, vec![claude("v5")]))), Some(again)).outcome.is_ok());
        assert_eq!(claude_token(&paths).as_deref(), Some("v5"));
        // A grant's own frame (no turn) is never held back by a take-back
        // before it.
        apply(&paths, &settings, &taken_back(6, "Claude Max")).unwrap();
        assert!(apply(&paths, &settings, &grant(5, vec![claude("frame")])).unwrap());
        assert_eq!(claude_token(&paths).as_deref(), Some("frame"));
    }

    /// The hub's `sandbox-revoke:*` order as a sandbox goes to sleep: what a
    /// straggler wrote since the hub's take-backs is taken back, nothing
    /// (a turn's grant or a grant's own frame) is written on the dying
    /// connection, the next session writes the same grant again, and a turn
    /// taken before the sleep still never does.
    #[test]
    fn a_sandbox_going_to_sleep_holds_no_grant_until_welcomed_again() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let before_sleep = next_order_epoch();
        // A straggler wrote after the hub's take-backs.
        apply(&paths, &settings, &grant(5, vec![claude("straggler")])).unwrap();
        assert_eq!(claude_token(&paths).as_deref(), Some("straggler"));

        let fenced = fence_sandbox_sleep(&paths, &settings);
        assert_eq!(fenced.outcome, Ok(vec!["claude-code".to_owned()]));
        assert_eq!(claude_token(&paths), None, "swept");
        assert!(!held_path(&paths, "claude-code").unwrap().exists());

        // On the dying connection: nothing written, a renewal or a turn.
        assert_eq!(apply(&paths, &settings, &grant(5, vec![claude("renewed")])), Err(TAKEN_BACK_FOR_SLEEP.to_owned()));
        let late = next_order_epoch();
        assert_eq!(take_turn_reporting_drift_at(&paths, &settings, "claude-code", Some(&turn_with(grant(5, vec![claude("late")]))), Some(late)).outcome, Err(TAKEN_BACK_FOR_SLEEP.to_owned()));
        assert_eq!(claude_token(&paths), None);
        // Swept again: nothing left to take back.
        assert_eq!(fence_sandbox_sleep(&paths, &settings).outcome, Ok(Vec::new()));

        // Woken on a new connection.
        begin_session(&paths);
        // A turn taken before the sleep, its line reached only now: never.
        assert_eq!(take_turn_reporting_drift_at(&paths, &settings, "claude-code", Some(&turn_with(grant(5, vec![claude("stale")]))), Some(before_sleep)).outcome, Err(TAKEN_BACK_FOR_SLEEP.to_owned()));
        assert_eq!(claude_token(&paths), None);
        // A turn taken now writes the very same grant (same account, same
        // version) again, as does a grant's own frame.
        let woken = next_order_epoch();
        assert_eq!(take_turn_reporting_drift_at(&paths, &settings, "claude-code", Some(&turn_with(grant(5, vec![claude("woken")]))), Some(woken)).outcome, Ok(RunAuth::Account));
        assert_eq!(claude_token(&paths).as_deref(), Some("woken"));
        assert!(apply(&paths, &settings, &grant(6, vec![claude("renewed")])).unwrap());
        assert_eq!(claude_token(&paths).as_deref(), Some("renewed"));
    }

    /// Step 4 M1: a held note is taken back by the very name it is kept
    /// under, even where the settings now give its harness another name;
    /// and a note that cannot be taken back (here, one that cannot be read)
    /// fails the sleep, never said done with it left on disk. The fence
    /// holds either way.
    #[test]
    fn a_sleep_takes_back_every_note_held_or_says_it_could_not() {
        let (_dir, paths) = scratch();
        apply(&paths, &Settings::default(), &grant(5, vec![claude("held")])).unwrap();
        assert!(held_path(&paths, "claude-code").unwrap().exists());
        // The settings name Claude Code otherwise now.
        let renamed = Settings { harnesses: vec![pill_proto::wire::HarnessSettings { harness: "claude".into(), ..Default::default() }], ..Settings::default() };
        assert_eq!(name_of(&renamed, "claude-code"), "claude", "the settings' name differs from the note's");
        assert_eq!(fence_sandbox_sleep(&paths, &renamed).outcome, Ok(vec!["claude-code".to_owned()]));
        assert_eq!(claude_token(&paths), None, "taken back by the note's own name");
        assert!(!held_path(&paths, "claude-code").unwrap().exists());

        begin_session(&paths);
        std::fs::write(grants_dir(&paths).join("codex.json"), "not a note").unwrap();
        let fenced = fence_sandbox_sleep(&paths, &Settings::default());
        let why = fenced.outcome.expect_err("a note left fails the sleep");
        assert!(why.contains("codex"), "{why}");
        assert!(why.contains("still held"), "{why}");
        assert_eq!(apply(&paths, &Settings::default(), &grant(6, vec![claude("late")])), Err(TAKEN_BACK_FOR_SLEEP.to_owned()), "fenced all the same");
    }

    /// Each node folder's fence is its own: one sandbox put to sleep holds
    /// back nothing of another folder's (tests run side by side in one
    /// process, as a node's harness homes never do).
    #[test]
    fn a_fence_holds_back_only_its_own_folders_grants() {
        let (_a, asleep) = scratch();
        let (_b, awake) = scratch();
        let settings = Settings::default();
        assert_eq!(fence_sandbox_sleep(&asleep, &settings).outcome, Ok(Vec::new()));
        let stamped = next_order_epoch();
        apply(&asleep, &settings, &taken_back(0, "")).unwrap();
        assert!(apply(&asleep, &settings, &grant(5, vec![claude("no")])).is_err());
        assert_eq!(take_turn_reporting_drift_at(&awake, &settings, "claude-code", Some(&turn_with(grant(5, vec![claude("yes")]))), Some(stamped)).outcome, Ok(RunAuth::Account));
        assert_eq!(claude_token(&awake).as_deref(), Some("yes"));
        assert_eq!(claude_token(&asleep), None);
    }

    /// A thread kept under another name of its harness (`Claude Code`,
    /// `claude`) finds the grant held under the name the hub's settings give
    /// it, as the grant was written and its turn is taken.
    #[test]
    fn a_held_grant_is_found_by_any_name_of_its_harness() {
        let (_dir, paths) = scratch();
        let settings = Settings { harnesses: vec![pill_proto::wire::HarnessSettings { harness: "claude-code".into(), ..Default::default() }], ..Settings::default() };
        assert_eq!(held_account(&paths, &settings, "claude-code"), None, "none held yet");
        apply(&paths, &settings, &HarnessGrant { harness: "Claude Code".into(), ..grant(1, vec![claude("granted")]) }).unwrap();
        for name in ["claude-code", "Claude Code", "claude", "claude_code", " CLAUDE "] {
            assert_eq!(held_account(&paths, &settings, name).as_deref(), Some("Claude Max"), "{name}");
        }
        assert_eq!(account_name(&paths, "claude-code").as_deref(), Some("Claude Max"), "kept under the settings' name");
        assert_eq!(held_account(&paths, &settings, "codex"), None, "another harness holds none");
    }

    /// Step 3 audit M3: `apply` says whether it changed anything, so a grant
    /// that changes nothing has no parked process looked at for it.
    #[test]
    fn a_grant_says_whether_it_changed_anything() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let revoke = |version| HarnessGrant { revoked: true, ..grant(version, Vec::new()) };
        assert_eq!(apply(&paths, &settings, &revoke(1)), Ok(false), "taken back with none held");
        assert_eq!(apply(&paths, &settings, &grant(3, vec![claude("granted")])), Ok(true), "written");
        assert_eq!(apply(&paths, &settings, &grant(2, vec![claude("older")])), Ok(false), "older than the one held");
        assert_eq!(apply(&paths, &settings, &grant(3, vec![claude("granted")])), Ok(false), "the same grant again, its files as it wrote them: not written again");
        assert_eq!(apply(&paths, &settings, &revoke(4)), Ok(true), "taken back");
        assert_eq!(apply(&paths, &settings, &revoke(5)), Ok(false), "taken back again: none held now");
    }

    #[cfg(unix)]
    #[test]
    fn a_whole_file_written_where_there_was_none_is_taken_away_when_revoked() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let codex = HarnessGrant {
            harness: "codex".into(),
            account: "Codex Pro".into(),
            version: 1,
            expires_at: None,
            files: vec![GrantFile { path: "{home}/auth.json".into(), write: GrantWrite::Whole { body: "{\"tokens\":{}}\n".into() } }],
            revoked: false,
        };
        apply(&paths, &settings, &codex).unwrap();
        let file = paths.write_target("codex", "{home}/auth.json").unwrap();
        assert!(file.is_file());
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        apply(&paths, &settings, &HarnessGrant { revoked: true, files: Vec::new(), ..codex }).unwrap();
        assert!(!file.exists());
    }

    #[cfg(unix)]
    fn muse_grant(version: u64, key: &str) -> HarnessGrant {
        let body = format!("{}\n", serde_json::json!({ "schema_version": 1, "providers": { "meta": { "api_key": key } } }));
        HarnessGrant {
            harness: "muse".into(),
            account: "Muse".into(),
            version,
            expires_at: None,
            files: vec![GrantFile { path: "{home}/xdg/config/muse/auth.json".into(), write: GrantWrite::Whole { body } }],
            revoked: false,
        }
    }

    /// Only a process noted as started on an account of the person's own is
    /// one: what [`active_turn_grant`] says None of is not (a sign-in that
    /// moved under it, the gateway, nothing noted at all).
    #[test]
    fn only_a_known_sign_in_of_the_persons_is_their_own_account() {
        let leased = || SignedIn::Leased { account: "pill-router:ag-1".into(), token: digest_of("t"), proxied: false };
        let cases = [
            ("own-1", Some(SignedIn::Own), Some(RunAuth::Account), true),
            ("own-2", Some(SignedIn::Renewable { account: "Antigravity".into() }), Some(RunAuth::Account), true),
            ("own-3", Some(SignedIn::Own), Some(RunAuth::Api), false),
            ("own-4", Some(SignedIn::Own), None, false),
            ("own-5", Some(leased()), Some(RunAuth::Account), false),
            ("own-6", Some(SignedIn::Renewable { account: "pill-router:ag-1".into() }), Some(RunAuth::Account), false),
            ("own-7", Some(SignedIn::Unknown), Some(RunAuth::Account), false),
            ("own-8", None, Some(RunAuth::Account), false),
            ("own-9", None, None, false),
        ];
        for (chat, on, mode, own) in cases {
            if let Some(on) = on {
                started_on(chat, on);
            }
            if let Some(mode) = mode {
                started_mode(chat, mode);
            }
            assert_eq!(runs_on_own_account(chat), own, "{chat}");
            forget_started(chat);
            assert!(!runs_on_own_account(chat), "{chat}: nothing is noted of it any longer");
        }
    }

    /// A process started while its home may have held one of the hub's is not
    /// known to run on the person's own account, though it is noted on no
    /// lease: the grant's note unreadable, only part written, or a copy of
    /// one taken back still to be looked for. Nor is one still starting as
    /// that comes to be. Its next turn ends it for none of that, and a
    /// process started once it is settled is known again.
    #[test]
    fn a_process_started_on_what_the_note_cannot_tell_is_not_their_own_account() {
        let (_scratch, paths) = scratch();
        let settings = Settings::default();
        let note = held_path(&paths, "antigravity").unwrap();
        let starts = |name: &str| {
            let chat = format!("{name}-{}", uuid::Uuid::new_v4());
            started_mode(&chat, RunAuth::Account);
            assert_eq!(bind_run_grant(&paths, &settings, &chat, "antigravity", RunAuth::Account, JournalAt::default()), None);
            assert_eq!(started_as(&chat), Some(SignedIn::Own), "{name}");
            chat
        };
        // Through its setup before any of it: what it read stands.
        let own = starts("none held");
        assert!(settle_run_grant(&own, SETTLED_AT));
        assert!(runs_on_own_account(&own));
        std::fs::create_dir_all(note.parent().unwrap()).unwrap();
        let held = |held: &Held| std::fs::write(&note, note_of(held).unwrap()).unwrap();
        let empty = Held { account: String::new(), version: 1, kept: BTreeMap::new(), expires_at: None, unswept: false, granted_digests: BTreeSet::new(), links_left: BTreeSet::new(), taken_back: false };
        let part = Held { kept: BTreeMap::from([("/a/acp_token.json".to_owned(), Kept::File { body: None, modified: None, unverified: false })]), ..empty.clone() };
        assert!(part.is_part_written());
        let unswept = Held { unswept: true, ..empty.clone() };
        for (case, write) in [
            ("unreadable", Box::new(|| std::fs::write(&note, "{ not json").unwrap()) as Box<dyn Fn()>),
            ("part written", Box::new(|| held(&part))),
            ("unswept", Box::new(|| held(&unswept))),
        ] {
            write();
            let chat = starts(case);
            assert!(!runs_on_own_account(&chat), "{case}");
            assert_eq!(active_turn_grant(&chat), None, "{case}: no lease is said for it");
            // Ended by its next turn for nothing but a sign-in that changed.
            assert_eq!(stale_process(&paths, &settings, &chat, "antigravity", RunAuth::Account, || false), Stale::Kept, "{case}");
            forget_started(&chat);

            // One bound before, still starting as the note came to be so.
            std::fs::remove_file(&note).unwrap();
            let starting = starts(case);
            assert!(runs_on_own_account(&starting), "{case}");
            write();
            drop_drifted(&paths, &settings, "antigravity");
            assert!(!runs_on_own_account(&starting), "{case}: it may have read it since");
            forget_started(&starting);
            std::fs::remove_file(&note).unwrap();
        }
        let own_again = starts("settled");
        assert!(runs_on_own_account(&own_again) && runs_on_own_account(&own));
        forget_started(&own_again);
        forget_started(&own);
    }

    /// Muse Code on the hub's key: its turn is noted as running on that key
    /// (by digest), a refusal of it is said as such, and taking it back puts
    /// the node's own `auth.json` back as it was (a Mac's Keychain pointer
    /// among them), byte for byte.
    #[cfg(unix)]
    #[test]
    fn muse_runs_on_the_hubs_key_and_gets_its_own_sign_in_back() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let file = paths.write_target("muse", "{home}/xdg/config/muse/auth.json").unwrap();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let own = "{\"schema_version\":2,\"storage\":\"keychain\"}\n";
        std::fs::write(&file, own).unwrap();
        // Before any grant: its own sign-in, no grant noted.
        assert_eq!(note_minted_grant(&paths, &settings, "chat-1", "muse", RunAuth::Account), None);
        take_turn(&paths, &settings, "muse", Some(&TurnAuth::Account { grant: Some(muse_grant(1, "mk-1")) })).unwrap();
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(muse_key_of(&std::fs::read_to_string(&file).unwrap()).as_deref(), Some("mk-1"));
        // A turn of it through the gateway, the grant held all the same: no
        // key of the hub's is what it runs on.
        assert_eq!(note_minted_grant(&paths, &settings, "chat-1", "muse", RunAuth::Api), None);
        let noted = note_minted_grant(&paths, &settings, "chat-1", "Muse Code", RunAuth::Account).expect("noted");
        assert_eq!(noted, TurnGrant { account: "Muse".into(), token_digest: TurnGrant::token_digest_of("mk-1"), auth_rejected: false });
        assert_eq!(active_turn_grant("chat-1"), Some(noted.clone()));
        // The same grant again writes nothing; a new key is written over it.
        assert!(!apply(&paths, &settings, &muse_grant(1, "mk-1")).unwrap());
        assert!(apply(&paths, &settings, &muse_grant(2, "mk-2")).unwrap());
        assert_eq!(note_minted_grant(&paths, &settings, "chat-1", "muse", RunAuth::Account).unwrap().token_digest, TurnGrant::token_digest_of("mk-2"));
        // A turn on no minted key lets go of what its thread's last was
        // noted on, its thread's alone, with nothing read: the same as noting
        // it, for every harness and sign-in that may not run on one.
        note_minted_grant(&paths, &settings, "chat-3", "muse", RunAuth::Account).expect("noted");
        forget_minted_grant("chat-1");
        assert_eq!(active_turn_grant("chat-1"), None);
        assert!(active_turn_grant("chat-3").is_some(), "another thread's stays");
        forget_minted_grant("chat-3");
        assert!(may_run_on_minted_key("muse", RunAuth::Account) && may_run_on_minted_key("Muse Code", RunAuth::Account));
        for (harness, mode) in [("muse", RunAuth::Api), ("Muse Code", RunAuth::Api), ("codex", RunAuth::Account), ("claude-code", RunAuth::Account), ("antigravity", RunAuth::Api)] {
            assert!(!may_run_on_minted_key(harness, mode), "{harness}");
            assert_eq!(note_minted_grant(&paths, &settings, "chat-1", harness, mode), None, "{harness}");
        }
        // Its refusal, and only Muse's own words for it on a hub grant.
        assert!(rejects_key(Some(&noted), Some("Muse Code isn't signed in. Run `muse` and sign in with /login")));
        assert!(!rejects_key(Some(&noted), Some("429 Too Many Requests")));
        assert!(!rejects_key(None, Some("Muse Code isn't signed in. Run `muse`")));
        let leased = TurnGrant { account: format!("{}ag", pill_proto::wire::LEASED_ACCOUNT_PREFIX), token_digest: "d".into(), auth_rejected: false };
        assert!(!rejects_key(Some(&leased), Some("Muse Code isn't signed in.")));
        // Taken back: the node's own file, byte for byte, and nothing noted.
        take_turn(&paths, &settings, "muse", Some(&TurnAuth::Account { grant: Some(HarnessGrant { revoked: true, files: Vec::new(), ..muse_grant(3, "") }) })).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), own);
        assert_eq!(note_minted_grant(&paths, &settings, "chat-1", "muse", RunAuth::Account), None);
        assert_eq!(active_turn_grant("chat-1"), None);
        // Another harness is never noted.
        assert_eq!(note_minted_grant(&paths, &settings, "chat-2", "codex", RunAuth::Account), None);
    }

    /// What the harness's Muse normaliser says of a turn Meta refused with
    /// `authRequired` (`crates/harness/src/muse/normalize.rs`, which a node
    /// cannot call: it is private to the harness crate) is what
    /// [`rejects_key`] knows a refused key by: reworded there, this fails,
    /// rather than the hub's re-mint on a refused key stopping unnoticed.
    #[test]
    fn a_refused_key_is_known_by_the_words_the_muse_normaliser_gives_it() {
        let source = std::fs::read_to_string(crate::test_files::source("../../../crates/harness/src/muse/normalize.rs")).unwrap();
        let arm = source.split("\"authRequired\" => Some(").nth(1).expect("the normaliser's authRequired arm");
        let said = arm.split('"').nth(1).expect("its words");
        let grant = TurnGrant { account: "Muse".into(), token_digest: TurnGrant::token_digest_of("mk"), auth_rejected: false };
        assert!(rejects_key(Some(&grant), Some(said)), "{said}");
        // As the normaliser adds Meta's own words after it.
        assert!(rejects_key(Some(&grant), Some(&format!("{said}. Muse said: your saved API key was rejected"))), "{said}");
    }

    #[test]
    fn a_turn_says_whether_its_harness_runs_on_its_account() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        assert_eq!(take_turn(&paths, &settings, "codex", Some(&TurnAuth::Account { grant: None })).unwrap(), RunAuth::Account);
        assert_eq!(take_turn(&paths, &settings, "codex", Some(&TurnAuth::Api)).unwrap(), RunAuth::Api);
        assert_eq!(take_turn(&paths, &settings, "codex", None).unwrap(), RunAuth::Api, "an older hub's turn runs through the gateway");
        assert!(!grants_dir(&paths).join(MODES).exists(), "nothing node-wide says how a harness runs");
        // A grant's path out of the harness's home is refused.
        let out = HarnessGrant { files: vec![GrantFile { path: "~/.claude/.credentials.json".into(), write: GrantWrite::Whole { body: "x".into() } }], ..grant(1, Vec::new()) };
        assert!(apply(&paths, &settings, &out).is_err());
    }

    #[test]
    fn a_credentials_file_that_cannot_be_read_as_an_object_is_never_written_over() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let file = paths.write_target("claude-code", "{home}/.claude/.credentials.json").unwrap();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        // Half-written by the harness: refused, and left as it was.
        std::fs::write(&file, "{\"mcpOAuth\": {\"x\": 1}, \"claudeAi").unwrap();
        assert!(apply(&paths, &settings, &grant(1, vec![claude("granted")])).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\"mcpOAuth\": {\"x\": 1}, \"claudeAi");
        // Not an object either.
        std::fs::write(&file, "[1, 2]").unwrap();
        assert!(apply(&paths, &settings, &grant(1, vec![claude("granted")])).is_err());
        // Empty: a new object.
        std::fs::write(&file, "").unwrap();
        apply(&paths, &settings, &grant(1, vec![claude("granted")])).unwrap();
        // Broken after the grant: taking it back refuses too, rather than drop what is there.
        std::fs::write(&file, "{ not json").unwrap();
        assert!(apply(&paths, &settings, &HarnessGrant { revoked: true, ..grant(2, Vec::new()) }).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ not json");
    }

    fn leased(account: &str, token: &str) -> SignedIn {
        SignedIn::Leased { account: account.into(), token: token.into(), proxied: false }
    }

    #[test]
    fn an_antigravity_process_started_on_another_token_is_ended_before_a_turn() {
        let x = leased("pill-router:ag-ar770", "d1");
        let renewed = leased("pill-router:ag-ar770", "d2");
        let rotated = leased("pill-router:ag-ar65", "d3");
        let hubs = SignedIn::Renewable { account: "Antigravity".into() };
        // Nothing noted yet: ended where a leased token is held, so it is read.
        assert_eq!(restart_for(None, &x), Some(x.clone()));
        assert_eq!(restart_for(None, &SignedIn::Own), None);
        assert_eq!(restart_for(None, &hubs), None, "a sign-in the process renews itself");
        // Started on the token held: kept.
        assert_eq!(restart_for(Some(&x), &x), None);
        assert_eq!(restart_for(Some(&hubs), &hubs), None);
        // Renewed, rotated to another account, or taken back: ended.
        assert_eq!(restart_for(Some(&x), &renewed), Some(renewed.clone()));
        assert_eq!(restart_for(Some(&x), &rotated), Some(rotated.clone()));
        assert_eq!(restart_for(Some(&rotated), &SignedIn::Own), Some(SignedIn::Own));
        assert_eq!(restart_for(Some(&rotated), &hubs), Some(hubs.clone()));
        assert_eq!(restart_for(Some(&hubs), &x), Some(x.clone()));
        // Started on what is not known (another sign-in written while it
        // started): ended, whatever is held now.
        assert_eq!(restart_for(Some(&SignedIn::Unknown), &x), Some(x));
        assert_eq!(restart_for(Some(&SignedIn::Unknown), &SignedIn::Own), Some(SignedIn::Own));
        assert_eq!(restart_for(Some(&SignedIn::Unknown), &hubs), Some(hubs));
        assert_eq!(turn_grant_of(&SignedIn::Unknown), None, "no lease said for it");
    }

    fn agy(version: u64, account: &str, token: &str, refresh: &str) -> HarnessGrant {
        HarnessGrant {
            harness: "antigravity".into(),
            account: account.into(),
            version,
            expires_at: None,
            files: vec![GrantFile {
                path: "{home}/.gemini/antigravity-acp/acp_token.json".into(),
                write: GrantWrite::Whole { body: format!("{}\n", json!({ "token": token, "refresh_token": refresh, "client_id": "", "client_secret": "" })) },
            }],
            revoked: false,
        }
    }

    /// B134a: Antigravity's grant on a turn the node would run in Claude Code
    /// (a thread whose row kept the harness it was made in) is refused before
    /// anything is written: no grant file, and nothing node-wide. In its own
    /// harness, by any of its names, the same grant is taken.
    #[test]
    fn a_grant_for_another_harness_than_the_turns_is_refused_and_writes_nothing() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let grant = agy(7, "pill-router:ag-1", "ya29.one", "");
        let why = take_turn(&paths, &settings, "claude-code", Some(&TurnAuth::Account { grant: Some(grant.clone()) })).unwrap_err();
        assert!(why.contains("claude-code") && why.contains("antigravity"), "{why}");
        assert!(!grants_dir(&paths).join(MODES).exists(), "nothing node-wide is written");
        assert_eq!(account_name(&paths, "antigravity"), None, "the grant is not written");
        assert_eq!(account_name(&paths, "claude-code"), None);
        assert!(!paths.harness_home("antigravity").unwrap().join(".gemini/antigravity-acp/acp_token.json").exists());
        // And the other way: Claude Code's grant on an Antigravity turn.
        let claude_grant = grant_with_harness("claude-code");
        assert!(take_turn(&paths, &settings, "antigravity", Some(&TurnAuth::Account { grant: Some(claude_grant) })).is_err());
        assert_eq!(account_name(&paths, "claude-code"), None);
        // In its own harness, the same grant is taken, the same harness by
        // another way of writing it too.
        assert_eq!(take_turn(&paths, &settings, "antigravity", Some(&TurnAuth::Account { grant: Some(grant.clone()) })).unwrap(), RunAuth::Account);
        assert_eq!(account_name(&paths, "antigravity").as_deref(), Some("pill-router:ag-1"));
        take_turn(&paths, &settings, "Antigravity", Some(&TurnAuth::Account { grant: Some(agy(8, "pill-router:ag-1", "ya29.two", "")) })).unwrap();
        // A turn with no grant, or on the gateway, is never refused for it.
        take_turn(&paths, &settings, "claude-code", Some(&TurnAuth::Account { grant: None })).unwrap();
        take_turn(&paths, &settings, "claude-code", Some(&TurnAuth::Api)).unwrap();
    }

    fn grant_with_harness(harness: &str) -> HarnessGrant {
        HarnessGrant { harness: harness.into(), ..grant(1, vec![claude("sk-ant-oat-x")]) }
    }

    fn turn(paths: &Paths, settings: &Settings, grant: Option<HarnessGrant>) {
        take_turn(paths, settings, "antigravity", Some(&TurnAuth::Account { grant })).unwrap();
    }

    /// Ends the process as the node does, noting what it starts on.
    fn ended_for(paths: &Paths, settings: &Settings, chat: &str, harness: &str, busy: bool) -> Option<SignedIn> {
        ended_in(paths, settings, chat, harness, RunAuth::Account, busy)
    }

    fn ended_in(paths: &Paths, settings: &Settings, chat: &str, harness: &str, mode: RunAuth, busy: bool) -> Option<SignedIn> {
        match stale_process(paths, settings, chat, harness, mode, || busy) {
            Stale::Kept => None,
            Stale::End(now) => {
                started_on(chat, now.clone());
                Some(now)
            }
            Stale::Busy(now) => panic!("{harness} is never kept busy here: {now:?}"),
        }
    }

    fn ended(paths: &Paths, settings: &Settings, chat: &str) -> Option<SignedIn> {
        ended_for(paths, settings, chat, "antigravity", false)
    }

    #[test]
    fn only_a_new_leased_token_ends_antigravitys_process() {
        let (_scratch, paths) = scratch();
        let settings = Settings::default();
        let chat = format!("chat-{}", uuid::Uuid::new_v4());
        turn(&paths, &settings, Some(agy(100, "pill-router:ag-1", "ya29.one", "")));
        let first = ended(&paths, &settings, &chat).expect("first turn on a lease: the token is read");
        assert!(matches!(&first, SignedIn::Leased { account, .. } if account == "pill-router:ag-1"));
        // The same grant again, and the same token at another version (a lease
        // reused): the process is kept.
        turn(&paths, &settings, None);
        assert_eq!(ended(&paths, &settings, &chat), None);
        turn(&paths, &settings, Some(agy(101, "pill-router:ag-1", "ya29.one", "")));
        assert_eq!(ended(&paths, &settings, &chat), None, "a version bump with the same token ends nothing");
        // A new token, or another account: ended.
        turn(&paths, &settings, Some(agy(102, "pill-router:ag-1", "ya29.two", "")));
        assert!(ended(&paths, &settings, &chat).is_some());
        turn(&paths, &settings, Some(agy(103, "pill-router:ag-2", "ya29.two", "")));
        assert!(ended(&paths, &settings, &chat).is_some());
        // A sign-in of the hub's (with a refresh token): ended once, to leave the
        // leased token; renewed after that, never again.
        turn(&paths, &settings, Some(agy(5, "Antigravity", "ya29.hub-1", "1//refresh")));
        assert_eq!(ended(&paths, &settings, &chat), Some(SignedIn::Renewable { account: "Antigravity".into() }));
        turn(&paths, &settings, Some(agy(6, "Antigravity", "ya29.hub-2", "1//refresh")));
        assert_eq!(ended(&paths, &settings, &chat), None, "a sign-in the process renews itself");
        // Moved to the gateway: the process started on a grant is ended too.
        let mode = take_turn(&paths, &settings, "antigravity", Some(&TurnAuth::Api)).unwrap();
        assert_eq!(ended_in(&paths, &settings, &chat, "antigravity", mode, false), Some(SignedIn::Own));
        // A thread first seen on a sign-in of the hub's: nothing ended.
        let other = format!("chat-{}", uuid::Uuid::new_v4());
        turn(&paths, &settings, Some(agy(7, "Antigravity", "ya29.hub-3", "1//refresh")));
        assert_eq!(ended(&paths, &settings, &other), None);
        // Antigravity's process holding background work (a command or a
        // timer, P1-E) is kept for a new lease, and looked at again at its
        // next turn; idle, it is ended.
        turn(&paths, &settings, Some(agy(104, "pill-router:ag-1", "ya29.three", "")));
        let restart = stale_process(&paths, &settings, &chat, "antigravity", RunAuth::Account, || true);
        assert!(matches!(restart, Stale::Busy(SignedIn::Leased { .. })), "{restart:?}");
        let restart = before_turn(&paths, &settings, &chat, "antigravity", RunAuth::Account, false, || true);
        assert!(matches!(restart, Stale::Busy(SignedIn::Leased { .. })), "still busy: {restart:?}");
        let restart = stale_process(&paths, &settings, &chat, "antigravity", RunAuth::Account, || false);
        assert!(matches!(restart, Stale::End(SignedIn::Leased { .. })), "{restart:?}");
        // Codex is never ended for a grant.
        assert_eq!(stale_process(&paths, &settings, &chat, "codex", RunAuth::Account, || true), Stale::Kept);
        // Ended for good: forgotten.
        assert_eq!(started_count(&chat), 1);
        forget_started(&chat);
        assert_eq!(started_count(&chat), 0);
    }

    /// B126: a thread's process started in one mode, whose next turn is in
    /// the other, is ended for every harness with an account of its own
    /// (its variables and the settings it read at its start are the other
    /// mode's), unless it is busy (any harness, M3); a harness with no account never runs in another mode; a mode
    /// not noted (no process since the node started) ends nothing.
    #[test]
    fn a_process_started_in_the_other_mode_is_ended() {
        let (_dir, paths) = scratch();
        let with_account = |name: &str| pill_proto::wire::HarnessSettings { harness: name.into(), account: Some(Default::default()), ..Default::default() };
        let settings = Settings {
            harnesses: vec![with_account("antigravity"), with_account("codex"), with_account("claude-code"), with_account("muse"), pill_proto::wire::HarnessSettings { harness: "pi".into(), ..Default::default() }],
            ..Settings::default()
        };
        for harness in ["antigravity", "codex"] {
            let chat = format!("chat-{}", uuid::Uuid::new_v4());
            started_mode(&chat, RunAuth::Account);
            assert!(matches!(stale_process(&paths, &settings, &chat, harness, RunAuth::Api, || false), Stale::End(_)), "{harness}");
            // Ended: forgotten with what it was started on.
            forget_started(&chat);
            assert_eq!(started_mode_of(&chat), None);
            assert_eq!(stale_process(&paths, &settings, &chat, harness, RunAuth::Api, || panic!("nothing to end")), Stale::Kept, "{harness}: not known, nothing ended");
            // The same mode again: kept.
            started_mode(&chat, RunAuth::Api);
            assert_eq!(stale_process(&paths, &settings, &chat, harness, RunAuth::Api, || panic!("nothing to end")), Stale::Kept, "{harness}");
            forget_started(&chat);
        }
        // Busy: kept for its live work, and looked at again next turn.
        let chat = format!("chat-{}", uuid::Uuid::new_v4());
        started_mode(&chat, RunAuth::Account);
        assert!(matches!(stale_process(&paths, &settings, &chat, "claude-code", RunAuth::Api, || true), Stale::Busy(SignedIn::Own)));
        assert!(matches!(stale_process(&paths, &settings, &chat, "claude-code", RunAuth::Api, || false), Stale::End(SignedIn::Own)));
        forget_started(&chat);
        // Codex (and Muse) hold no background work of their own, but a busy
        // one is kept all the same on a switch (M3): ended once idle.
        for harness in ["codex", "muse"] {
            let chat = format!("chat-{}", uuid::Uuid::new_v4());
            started_mode(&chat, RunAuth::Api);
            assert!(matches!(stale_process(&paths, &settings, &chat, harness, RunAuth::Account, || true), Stale::Busy(_)), "{harness}: busy, kept");
            assert!(matches!(stale_process(&paths, &settings, &chat, harness, RunAuth::Account, || false), Stale::End(_)), "{harness}: idle, ended");
            forget_started(&chat);
        }
        let chat = format!("chat-{}", uuid::Uuid::new_v4());
        // A harness with no account of its own: one mode only, never ended for it.
        started_mode(&chat, RunAuth::Account);
        assert_eq!(stale_process(&paths, &settings, &chat, "pi", RunAuth::Api, || panic!("nothing to end")), Stale::Kept);
        forget_started(&chat);
    }

    fn claude_turn(paths: &Paths, settings: &Settings, grant: Option<HarnessGrant>) {
        take_turn(paths, settings, "claude-code", Some(&TurnAuth::Account { grant })).unwrap();
    }

    /// Wave L1: a parked Claude Code process holds the access token it read
    /// at its start; the hub's grants carry no refresh token, so a renewed
    /// one ends it before the next turn, and the same one never does.
    #[test]
    fn a_claude_code_process_started_on_another_token_is_ended_before_a_turn() {
        let (_scratch, paths) = scratch();
        let settings = Settings::default();
        let chat = format!("chat-{}", uuid::Uuid::new_v4());
        claude_turn(&paths, &settings, Some(grant(10, vec![claude("sk-ant-oat01-one")])));
        // The first turn on a grant since the node started: its token is read.
        let first = ended_for(&paths, &settings, &chat, "claude-code", false).expect("a grant not known yet");
        assert!(matches!(&first, SignedIn::Leased { account, .. } if account == "Claude Max"), "{first:?}");
        // The same token again, at the same version or a later one: kept.
        claude_turn(&paths, &settings, None);
        assert_eq!(ended_for(&paths, &settings, &chat, "claude-code", false), None);
        claude_turn(&paths, &settings, Some(grant(11, vec![claude("sk-ant-oat01-one")])));
        assert_eq!(ended_for(&paths, &settings, &chat, "claude-code", false), None, "same token, another version");
        // The hub renewed it: ended, and noted on the new one.
        claude_turn(&paths, &settings, Some(grant(12, vec![claude("sk-ant-oat01-two")])));
        let renewed = ended_for(&paths, &settings, &chat, "claude-code", false).expect("a renewed token ends the process");
        assert_ne!(renewed, first);
        assert_eq!(started_as(&chat), Some(renewed.clone()));
        assert_eq!(ended_for(&paths, &settings, &chat, "claude-code", false), None, "once only");
        // Moved to the gateway: ended once, then kept.
        let mode = take_turn(&paths, &settings, "claude-code", Some(&TurnAuth::Api)).unwrap();
        assert_eq!(ended_in(&paths, &settings, &chat, "claude-code", mode, false), Some(SignedIn::Own));
        assert_eq!(ended_in(&paths, &settings, &chat, "claude-code", mode, false), None);
        // Back on a grant from the gateway or the node's own login (Own to
        // Leased): ended, as Antigravity's is, so the process reads the grant
        // and never renews a login of its own over it.
        claude_turn(&paths, &settings, Some(grant(13, vec![claude("sk-ant-oat01-three")])));
        assert!(matches!(ended_for(&paths, &settings, &chat, "claude-code", false), Some(SignedIn::Leased { .. })));
        forget_started(&chat);
    }

    /// The node's own Claude Code sign-in (no grant of the hub's, the CLI
    /// renewing it itself) never ends a process, however its file changes.
    #[test]
    fn a_claude_code_process_on_its_own_sign_in_is_never_ended() {
        let (_scratch, paths) = scratch();
        let settings = Settings::default();
        let file = paths.write_target("claude-code", "{home}/.claude/.credentials.json").unwrap();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let chat = format!("chat-{}", uuid::Uuid::new_v4());
        for (n, token) in ["own-1", "own-2", "own-3"].iter().enumerate() {
            // The CLI refreshed its own login and wrote it back.
            std::fs::write(&file, json!({ "claudeAiOauth": { "accessToken": token, "refreshToken": "own-refresh" } }).to_string()).unwrap();
            // On the gateway, or on its own account with no grant held.
            let auth = if n % 2 == 0 { TurnAuth::Api } else { TurnAuth::Account { grant: None } };
            let mode = take_turn(&paths, &settings, "claude-code", Some(&auth)).unwrap();
            assert_eq!(stale_process(&paths, &settings, &chat, "claude-code", mode, || panic!("nothing to end")), Stale::Kept, "{token}");
        }
        assert_eq!(started_as(&chat), Some(SignedIn::Own));
        // A grant that carries a refresh token (the process renews it): kept.
        let renewable = GrantFile { path: "{home}/.claude/.credentials.json".into(), write: GrantWrite::Key { key: "claudeAiOauth".into(), value: json!({ "accessToken": "a", "refreshToken": "r" }) } };
        claude_turn(&paths, &settings, Some(grant(1, vec![renewable.clone()])));
        let other = format!("chat-{}", uuid::Uuid::new_v4());
        assert_eq!(stale_process(&paths, &settings, &other, "claude-code", RunAuth::Account, || panic!("nothing to end")), Stale::Kept);
        assert_eq!(started_as(&other), Some(SignedIn::Renewable { account: "Claude Max".into() }));
        forget_started(&chat);
        forget_started(&other);
    }

    /// The safety rule of itm_01M98RM85GDK4JSCRTM6XS2MCN: a Claude Code
    /// process holding background work or live subagents is never ended for
    /// a renewed grant, and what it was started on is not moved on, so the
    /// next turn looks again and ends it once it is idle.
    #[test]
    fn a_busy_claude_code_process_is_kept_and_not_noted_as_renewed() {
        let (_scratch, paths) = scratch();
        let settings = Settings::default();
        let chat = format!("chat-{}", uuid::Uuid::new_v4());
        claude_turn(&paths, &settings, Some(grant(20, vec![claude("sk-ant-oat01-a")])));
        let first = ended_for(&paths, &settings, &chat, "claude-code", false).unwrap();
        claude_turn(&paths, &settings, Some(grant(21, vec![claude("sk-ant-oat01-b")])));
        // Busy: kept, and still noted on the token it started on.
        let busy = stale_process(&paths, &settings, &chat, "claude-code", RunAuth::Account, || true);
        assert!(matches!(&busy, Stale::Busy(SignedIn::Leased { .. })), "{busy:?}");
        assert_eq!(started_as(&chat), Some(first.clone()), "a kept process is not noted as renewed");
        assert!(matches!(stale_process(&paths, &settings, &chat, "claude-code", RunAuth::Account, || true), Stale::Busy(_)), "asked again while still busy");
        assert_eq!(started_as(&chat), Some(first.clone()));
        // Idle at the next turn: ended then, and noted.
        let renewed = ended_for(&paths, &settings, &chat, "claude-code", false).expect("ended once idle");
        assert_ne!(renewed, first);
        assert_eq!(started_as(&chat), Some(renewed));
        // Nothing to end: `busy` is never asked.
        assert_eq!(stale_process(&paths, &settings, &chat, "claude-code", RunAuth::Account, || panic!("not asked")), Stale::Kept);
        forget_started(&chat);
    }

    /// itm_01M98RM85GDK4JSCRTM6XS2MCN: a grant renewed while a Claude Code
    /// process is parked (the node only writes it, no turn) leaves that
    /// process on the token it read at its start. Looked at right away, an
    /// idle one is ended and noted on the new token; one holding background
    /// work is kept and not moved on, so its wake (or the next turn) still
    /// sees it as stale.
    #[test]
    fn a_grant_renewed_while_a_claude_code_process_is_parked_ends_it_unless_busy() {
        let (_scratch, paths) = scratch();
        let settings = Settings::default();
        let idle = format!("chat-{}", uuid::Uuid::new_v4());
        let waiting = format!("chat-{}", uuid::Uuid::new_v4());
        claude_turn(&paths, &settings, Some(grant(30, vec![claude("sk-ant-oat01-old")])));
        let first = ended_for(&paths, &settings, &idle, "claude-code", false).expect("the first turn on a grant reads it");
        started_on(&waiting, first.clone());
        let started = started_chats();
        assert!(started.contains(&idle) && started.contains(&waiting), "{started:?}");
        // The hub renews the grant between turns: written, nothing else.
        apply(&paths, &settings, &grant(31, vec![claude("sk-ant-oat01-new")])).unwrap();
        assert_eq!(started_as(&idle), Some(first.clone()), "writing a grant moves no process on by itself");
        // The idle process: ended, and noted on the new token at once.
        let renewed = ended_for(&paths, &settings, &idle, "claude-code", false).expect("a parked idle process on the old token is ended");
        assert!(matches!(&renewed, SignedIn::Leased { account, .. } if account == "Claude Max"), "{renewed:?}");
        assert_ne!(renewed, first, "noted on the new token");
        assert_eq!(started_as(&idle), Some(renewed.clone()));
        // The one still waiting on background work: kept, still on the old one.
        assert!(matches!(stale_process(&paths, &settings, &waiting, "claude-code", RunAuth::Account, || true), Stale::Busy(_)));
        assert_eq!(started_as(&waiting), Some(first.clone()), "a kept process is not noted as renewed");
        // The same grant again (sent twice, or an older one): nothing more ends.
        apply(&paths, &settings, &grant(31, vec![claude("sk-ant-oat01-new")])).unwrap();
        apply(&paths, &settings, &grant(29, vec![claude("sk-ant-oat01-older")])).unwrap();
        assert_eq!(stale_process(&paths, &settings, &idle, "claude-code", RunAuth::Account, || panic!("nothing to end")), Stale::Kept);
        // Once its work is done, the waiting one is ended for the new token.
        assert_eq!(ended_for(&paths, &settings, &waiting, "claude-code", false), Some(renewed.clone()));
        // Taken back: the processes on it are ended once, onto the sign-in
        // the node had before.
        apply(&paths, &settings, &HarnessGrant { revoked: true, ..grant(32, Vec::new()) }).unwrap();
        assert!(ended_for(&paths, &settings, &idle, "claude-code", false).is_some(), "a grant taken back ends a process on it");
        forget_started(&idle);
        forget_started(&waiting);
        assert!(!started_chats().contains(&idle));
    }

    /// Only a grant of Claude Code's has the node look at once at Claude
    /// Code's parked processes; Antigravity's (ended even while busy) and
    /// Codex's (never ended for a grant) wait for their next turn.
    #[test]
    fn a_grant_looks_at_parked_processes_of_its_own_claude_code_alone() {
        let settings = Settings::default();
        assert!(renewal_looks_at(&settings, "claude-code", "claude-code"));
        assert!(!renewal_looks_at(&settings, "antigravity", "claude-code"), "another harness's grant");
        assert!(!renewal_looks_at(&settings, "claude-code", "antigravity"));
        assert!(!renewal_looks_at(&settings, "antigravity", "antigravity"), "antigravity runs on a lease per turn: looked at before a turn alone, never between turns");
        assert!(!renewal_looks_at(&settings, "codex", "codex"));
    }

    /// itm_01M98RM85GDK4JSCRTM6XS2MCN: the node's look between turns at a
    /// parked Claude Code process after its grant was renewed, end to end
    /// through its decision: idle and stale, it is ended once and noted on
    /// the new token; busy, it is not ended and keeps its old marker; an
    /// end that fails notes nothing; on the token held now, nothing ends;
    /// with no process left, nothing is asked.
    #[tokio::test]
    async fn a_parked_process_is_ended_between_turns_only_when_idle_and_stale() {
        use std::cell::Cell;
        let (_scratch, paths) = scratch();
        let settings = Settings::default();
        claude_turn(&paths, &settings, Some(grant(40, vec![claude("sk-ant-oat01-old")])));
        let chat = format!("chat-{}", uuid::Uuid::new_v4());
        let first = ended_for(&paths, &settings, &chat, "claude-code", false).expect("the first turn on a grant reads it");
        apply(&paths, &settings, &grant(41, vec![claude("sk-ant-oat01-new")])).unwrap();
        let ends = Cell::new(0);
        let end = |result: anyhow::Result<bool>| {
            let ends = &ends;
            move || {
                ends.set(ends.get() + 1);
                std::future::ready(result)
            }
        };
        // No process left: neither busy nor end is asked, nothing is noted.
        let gone = restart_parked(&paths, &settings, &chat, "claude-code", RunAuth::Account, || false, || panic!("no process to ask"), end(Ok(true))).await;
        assert_eq!(gone, Parked::Gone);
        assert_eq!((ends.get(), started_as(&chat)), (0, Some(first.clone())));
        // Busy: kept, not ended, still on the old token.
        let busy = restart_parked(&paths, &settings, &chat, "claude-code", RunAuth::Account, || true, || true, end(Ok(true))).await;
        assert_eq!(busy, Parked::Busy);
        assert_eq!((ends.get(), started_as(&chat)), (0, Some(first.clone())), "a busy process is kept and its old marker stays");
        // The end fails: not noted, so the next turn tries again.
        let failed = restart_parked(&paths, &settings, &chat, "claude-code", RunAuth::Account, || true, || false, end(Err(anyhow::anyhow!("the engine said no")))).await;
        assert!(matches!(&failed, Parked::NotEnded(why) if why.contains("the engine said no")), "{failed:?}");
        assert_eq!((ends.get(), started_as(&chat)), (1, Some(first.clone())), "an end that failed notes nothing");
        // Idle and stale: ended once, and noted on the new token.
        let ended = restart_parked(&paths, &settings, &chat, "claude-code", RunAuth::Account, || true, || false, end(Ok(true))).await;
        assert_eq!(ended, Parked::Ended(true));
        assert_eq!(ends.get(), 2);
        let renewed = started_as(&chat).expect("noted");
        assert_ne!(renewed, first, "noted on the new token");
        // On the token held now: nothing to end, and busy is never asked.
        let kept = restart_parked(&paths, &settings, &chat, "claude-code", RunAuth::Account, || true, || panic!("not stale, so not asked"), end(Ok(true))).await;
        assert_eq!(kept, Parked::Kept);
        assert_eq!((ends.get(), started_as(&chat)), (2, Some(renewed)));
        forget_started(&chat);
    }

    #[cfg(unix)]
    #[test]
    fn a_grant_is_written_in_its_own_harnesses_home_alone() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let whole = |path: &str| GrantFile { path: path.into(), write: GrantWrite::Whole { body: "{}\n".into() } };
        // Into another harness's home, by its whole path or by `..`: refused.
        let codex_home = paths.harness_home("codex").unwrap();
        let into_codex = format!("{}/auth.json", codex_home.display());
        assert!(apply(&paths, &settings, &grant(1, vec![whole(&into_codex)])).is_err());
        assert!(apply(&paths, &settings, &grant(1, vec![whole("{home}/../codex/auth.json")])).is_err());
        assert!(apply(&paths, &settings, &grant(1, vec![whole("{data}/grants/claude-code.json")])).is_err());
        assert!(!codex_home.join("auth.json").exists());
        // Through a link out of its home into another's: refused.
        let claude_home = paths.harness_home("claude-code").unwrap();
        std::fs::create_dir_all(&claude_home).unwrap();
        std::fs::create_dir_all(&codex_home).unwrap();
        std::os::unix::fs::symlink(&codex_home, claude_home.join(".claude")).unwrap();
        assert!(apply(&paths, &settings, &grant(1, vec![claude("granted")])).is_err());
        assert!(!codex_home.join(".credentials.json").exists());
        // Its home itself a link to another's: refused.
        std::fs::remove_file(claude_home.join(".claude")).unwrap();
        std::fs::remove_dir(&claude_home).unwrap();
        std::os::unix::fs::symlink(&codex_home, &claude_home).unwrap();
        assert!(apply(&paths, &settings, &grant(1, vec![whole("{home}/x.json")])).is_err());
        assert!(!codex_home.join("x.json").exists());
    }

    /// B127: the same grant again (sent with every turn) writes nothing when
    /// its files and the note of it are as it wrote them, and still puts back
    /// a file gone or changed meanwhile.
    #[cfg(unix)]
    #[test]
    fn the_same_grant_again_writes_nothing_unless_a_file_of_it_is_gone_or_changed() {
        use std::os::unix::fs::MetadataExt;
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let whole = GrantFile { path: "{home}/token.json".into(), write: GrantWrite::Whole { body: "{\"a\":1}\n".into() } };
        let same = || grant(3, vec![claude("granted"), whole.clone()]);
        let creds = paths.write_target("claude-code", "{home}/.claude/.credentials.json").unwrap();
        let token_file = paths.write_target("claude-code", "{home}/token.json").unwrap();
        let held = held_path(&paths, "claude-code").unwrap();
        // A write moves a new file into place: a new inode.
        let inodes = || [&creds, &token_file, &held].map(|path| std::fs::metadata(path).unwrap().ino());
        assert_eq!(apply(&paths, &settings, &same()), Ok(true));
        let first = inodes();
        assert_eq!(apply(&paths, &settings, &same()), Ok(false), "the same grant again");
        assert_eq!(inodes(), first, "nothing written again");
        // A file of it gone: written again, and the others left as they are.
        std::fs::remove_file(&token_file).unwrap();
        assert_eq!(apply(&paths, &settings, &same()), Ok(true));
        assert_eq!(std::fs::read_to_string(&token_file).unwrap(), "{\"a\":1}\n");
        let now = inodes();
        assert_eq!((now[0], now[2]), (first[0], first[2]));
        // Changed: written again.
        std::fs::write(&token_file, "{\"a\":2}\n").unwrap();
        assert_eq!(apply(&paths, &settings, &same()), Ok(true));
        assert_eq!(std::fs::read_to_string(&token_file).unwrap(), "{\"a\":1}\n");
        // Its key changed (another token) beside the harness's own: written again, the rest kept.
        let mut object: Value = serde_json::from_str(&std::fs::read_to_string(&creds).unwrap()).unwrap();
        object["claudeAiOauth"]["accessToken"] = json!("lapsed");
        object["mcpOAuth"] = json!({ "x": 1 });
        std::fs::write(&creds, object.to_string()).unwrap();
        assert_eq!(apply(&paths, &settings, &same()), Ok(true));
        let object: Value = serde_json::from_str(&std::fs::read_to_string(&creds).unwrap()).unwrap();
        assert_eq!((object["claudeAiOauth"]["accessToken"].as_str(), object["mcpOAuth"]["x"].as_i64()), (Some("granted"), Some(1)));
        // The harness laid the same key out its own way: left as it is.
        std::fs::write(&creds, object.to_string()).unwrap();
        std::fs::set_permissions(&creds, std::fs::Permissions::from_mode(0o600)).unwrap();
        let laid_out = std::fs::read_to_string(&creds).unwrap();
        assert_eq!(apply(&paths, &settings, &same()), Ok(false));
        assert_eq!(std::fs::read_to_string(&creds).unwrap(), laid_out);
        // A file of secrets open to others: written again, for this person alone.
        std::fs::set_permissions(&token_file, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(apply(&paths, &settings, &same()), Ok(true));
        assert_eq!(std::fs::metadata(&token_file).unwrap().permissions().mode() & 0o777, 0o600);
        // The note of it gone: written again, and the grant still held.
        std::fs::remove_file(&held).unwrap();
        assert_eq!(apply(&paths, &settings, &same()), Ok(true));
        assert_eq!(read_held(&paths, "claude-code").unwrap().map(|held| (held.account, held.version)), Some(("Claude Max".to_owned(), 3)));
        assert_eq!(apply(&paths, &settings, &same()), Ok(false));
        // Another account at the same version: written.
        assert_eq!(apply(&paths, &settings, &HarnessGrant { account: "Claude Team".into(), ..same() }), Ok(true));
    }

    /// P0 (Antigravity rewrite storm): the same Antigravity grant again,
    /// with `acp_token.json` holding the `project_id` Antigravity adds at
    /// runtime and `settings.json` as the node's settings write it (0644,
    /// beside `artifactReviewPolicy`), writes nothing; a new token, or a
    /// granted field changed, still writes it.
    #[cfg(unix)]
    #[test]
    fn the_same_antigravity_grant_again_leaves_what_antigravity_and_the_settings_added() {
        use std::os::unix::fs::MetadataExt;
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let agy_grant = |version: u64, token: &str| HarnessGrant {
            harness: "antigravity".into(),
            account: "pill-router:ag-1".into(),
            version,
            expires_at: None,
            files: vec![
                GrantFile {
                    path: "{home}/.gemini/antigravity-acp/acp_token.json".into(),
                    write: GrantWrite::Whole { body: format!("{:#}\n", json!({ "token": token, "access_token": token, "refresh_token": "", "client_id": "" })) },
                },
                GrantFile { path: "{home}/.gemini/antigravity-acp/settings.json".into(), write: GrantWrite::Key { key: "auth".into(), value: json!({ "type": "oauth-personal" }) } },
            ],
            revoked: false,
        };
        let token_file = paths.write_target("antigravity", "{home}/.gemini/antigravity-acp/acp_token.json").unwrap();
        let settings_file = paths.write_target("antigravity", "{home}/.gemini/antigravity-acp/settings.json").unwrap();
        // The node's own settings were written first, as they are: 0644.
        std::fs::create_dir_all(settings_file.parent().unwrap()).unwrap();
        std::fs::write(&settings_file, "{\"auth\":{\"type\":\"oauth-personal\"},\"artifactReviewPolicy\":\"always-proceed\"}\n").unwrap();
        std::fs::set_permissions(&settings_file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let settings_now = || -> Value { serde_json::from_str(&std::fs::read_to_string(&settings_file).unwrap()).unwrap() };

        assert_eq!(apply(&paths, &settings, &agy_grant(7, "ya29.one")), Ok(true), "the token is written");
        assert_eq!(settings_now()["artifactReviewPolicy"], "always-proceed", "the review policy is kept beside the grant's auth");
        assert_eq!(settings_now()["auth"]["type"], "oauth-personal");

        // Antigravity adds its project; the node's settings are written
        // again, open to others, as they are every time.
        let mut token: Value = serde_json::from_str(&std::fs::read_to_string(&token_file).unwrap()).unwrap();
        token["project_id"] = json!("proj-1");
        std::fs::write(&token_file, format!("{token:#}\n")).unwrap();
        std::fs::set_permissions(&token_file, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::write(&settings_file, "{\"auth\":{\"type\":\"oauth-personal\"},\"artifactReviewPolicy\":\"always-proceed\"}\n").unwrap();
        std::fs::set_permissions(&settings_file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let inodes = || [&token_file, &settings_file].map(|path| std::fs::metadata(path).unwrap().ino());
        let before = inodes();
        for _ in 0..3 {
            assert_eq!(apply(&paths, &settings, &agy_grant(7, "ya29.one")), Ok(false), "the same grant again writes nothing");
        }
        assert_eq!(inodes(), before, "neither file is written again");
        let token: Value = serde_json::from_str(&std::fs::read_to_string(&token_file).unwrap()).unwrap();
        assert_eq!(token["project_id"], "proj-1", "Antigravity's own key is kept");
        assert_eq!(settings_now()["artifactReviewPolicy"], "always-proceed");

        // A secret file open to others is still written again, for this person alone.
        std::fs::set_permissions(&token_file, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(apply(&paths, &settings, &agy_grant(7, "ya29.one")), Ok(true));
        assert_eq!(std::fs::metadata(&token_file).unwrap().permissions().mode() & 0o777, 0o600);
        // A granted field changed on disk: written again.
        let mut token: Value = serde_json::from_str(&std::fs::read_to_string(&token_file).unwrap()).unwrap();
        token["token"] = json!("ya29.lapsed");
        std::fs::write(&token_file, format!("{token:#}\n")).unwrap();
        std::fs::set_permissions(&token_file, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(apply(&paths, &settings, &agy_grant(7, "ya29.one")), Ok(true));
        // A new token at a new version: written, and the settings left.
        let settings_inode = std::fs::metadata(&settings_file).unwrap().ino();
        assert_eq!(apply(&paths, &settings, &agy_grant(8, "ya29.two")), Ok(true));
        let token: Value = serde_json::from_str(&std::fs::read_to_string(&token_file).unwrap()).unwrap();
        assert_eq!(token["token"], "ya29.two");
        assert!(token.get("project_id").is_none(), "a new token's file is the grant's alone");
        assert_eq!(std::fs::metadata(&settings_file).unwrap().ino(), settings_inode);
        // One others may write is written again, for this person alone.
        std::fs::set_permissions(&settings_file, std::fs::Permissions::from_mode(0o666)).unwrap();
        assert_eq!(apply(&paths, &settings, &agy_grant(8, "ya29.two")), Ok(true), "a world-writable settings file is not left as it is");
        assert_eq!(std::fs::metadata(&settings_file).unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::set_permissions(&settings_file, std::fs::Permissions::from_mode(0o664)).unwrap();
        assert_eq!(apply(&paths, &settings, &agy_grant(8, "ya29.two")), Ok(true), "nor a group-writable one");
        assert_eq!(apply(&paths, &settings, &agy_grant(8, "ya29.two")), Ok(false));
        // A settings file that is a link is never left as it is.
        std::fs::remove_file(&settings_file).unwrap();
        let elsewhere = paths.write_target("antigravity", "{home}/elsewhere.json").unwrap();
        std::fs::write(&elsewhere, "{\"auth\":{\"type\":\"oauth-personal\"}}\n").unwrap();
        std::os::unix::fs::symlink(&elsewhere, &settings_file).unwrap();
        assert_eq!(apply(&paths, &settings, &agy_grant(8, "ya29.two")), Ok(true), "a link is replaced by a file of its own");
        assert!(std::fs::symlink_metadata(&settings_file).unwrap().file_type().is_file());
    }

    /// B127: writes of the same file in the same millisecond never meet on
    /// the name of the file written beside it.
    #[cfg(unix)]
    #[test]
    fn writes_of_one_file_in_the_same_millisecond_never_meet() {
        let (_dir, paths) = scratch();
        let root = grants_dir(&paths);
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("x.json");
        // Back to back, on one thread.
        for n in 0..200 {
            assert_eq!(write_private(&paths, &root, &path, &format!("{n}\n")), Ok(true));
        }
        assert_eq!(write_private(&paths, &root, &path, "199\n"), Ok(false), "the same words again are not written");
        // At once, from many.
        std::thread::scope(|scope| {
            for t in 0..8 {
                let (paths, root, path) = (&paths, &root, &path);
                scope.spawn(move || {
                    for n in 0..100 {
                        write_private(paths, root, path, &format!("{t}-{n}\n")).unwrap();
                    }
                });
            }
        });
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        let left: Vec<_> = std::fs::read_dir(&root).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        assert_eq!(left, vec![std::ffi::OsString::from("x.json")], "nothing left beside it");
    }

    // --- P0: grant-rotation feedback misattribution ------------------------

    /// A delayed turn's lease of Account A (an older version) arriving after
    /// the node was leased Account B is never written: the node stays on B.
    /// A sign-in the hub keeps, numbered by its own account, is still
    /// switched to at a lower version.
    #[test]
    fn an_older_lease_of_another_account_never_rolls_the_node_back() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let token = paths.write_target("antigravity", "{home}/.gemini/antigravity-acp/acp_token.json").unwrap();
        assert_eq!(apply(&paths, &settings, &agy(101, "pill-router:ag-b", "tok-b", "")), Ok(true));
        assert_eq!(apply(&paths, &settings, &agy(100, "pill-router:ag-a", "tok-a", "")), Ok(false), "an older lease of another account is not written");
        assert!(std::fs::read_to_string(&token).unwrap().contains("tok-b"));
        let held = read_held(&paths, "antigravity").unwrap().unwrap();
        assert_eq!((held.account.as_str(), held.version), ("pill-router:ag-b", 101));
        // A newer lease, of either account, is written.
        assert_eq!(apply(&paths, &settings, &agy(102, "pill-router:ag-a", "tok-a2", "")), Ok(true));
        assert!(std::fs::read_to_string(&token).unwrap().contains("tok-a2"));
        // Off a lease onto a sign-in the hub keeps, at its own lower count:
        // written, and back onto a lease after it too.
        assert_eq!(apply(&paths, &settings, &agy(5, "Antigravity", "ya29.hub", "1//refresh")), Ok(true));
        assert_eq!(apply(&paths, &settings, &agy(103, "pill-router:ag-c", "tok-c", "")), Ok(true));
        // Claude Code's sign-ins the hub keeps: another account at a lower
        // version is still switched to.
        assert_eq!(apply(&paths, &settings, &grant(5, vec![claude("max")])), Ok(true));
        assert_eq!(apply(&paths, &settings, &HarnessGrant { account: "Claude Team".into(), ..grant(2, vec![claude("team")]) }), Ok(true));
        let file = paths.write_target("claude-code", "{home}/.claude/.credentials.json").unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("team"));
    }

    /// A thread's process is bound to the lease it read as it started, and
    /// its turns say that one: a live process keeps it while the node is
    /// moved to another; its next turn ends it (stale), and the process
    /// started after reads the lease held then. A delayed older lease never
    /// moves it back. No raw token is ever said, and nothing for a run on
    /// no lease.
    #[test]
    fn a_process_is_bound_to_the_lease_it_started_on() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let chat = format!("chat-{}", uuid::Uuid::new_v4());
        turn(&paths, &settings, Some(agy(100, "pill-router:ag-a", "tok-a", "")));
        let a = bind_run_grant(&paths, &settings, &chat, "antigravity", RunAuth::Account, JournalAt::default()).expect("a lease");
        assert_eq!(a, TurnGrant { account: "pill-router:ag-a".into(), token_digest: TurnGrant::token_digest_of("tok-a"), auth_rejected: false });
        assert_eq!(active_turn_grant(&chat), Some(a.clone()));
        // Through its setup: it read A.
        assert!(settle_run_grant(&chat, SETTLED_AT));
        assert!(!format!("{a:?}").contains("tok-a") && !serde_json::to_string(&a).unwrap().contains("tok-a"));
        // Another thread's turn moves the node to B: the live process still
        // runs on A, and says so.
        turn(&paths, &settings, Some(agy(101, "pill-router:ag-b", "tok-b", "")));
        assert_eq!(active_turn_grant(&chat), Some(a.clone()), "a live process keeps what it read");
        // Its next turn while it holds background work (P1-E): kept, and
        // still noted on A, so its turns go on saying the lease it runs on.
        let busy = before_turn(&paths, &settings, &chat, "antigravity", RunAuth::Account, false, || true);
        assert!(matches!(busy, Stale::Busy(SignedIn::Leased { .. })), "a busy process on A is kept: {busy:?}");
        assert_eq!(active_turn_grant(&chat), Some(a.clone()), "kept on A");
        // Its next turn once idle: started on A, B held: ended, and bound
        // afresh as the next process starts.
        match before_turn(&paths, &settings, &chat, "antigravity", RunAuth::Account, false, || false) {
            Stale::End(SignedIn::Leased { .. }) => forget_started(&chat),
            other => panic!("an idle process on A with B held is ended: {other:?}"),
        }
        assert_eq!(active_turn_grant(&chat), None);
        let b = bind_run_grant(&paths, &settings, &chat, "antigravity", RunAuth::Account, JournalAt::default()).expect("a lease");
        assert_eq!(b, TurnGrant { account: "pill-router:ag-b".into(), token_digest: TurnGrant::token_digest_of("tok-b"), auth_rejected: false });
        // A delayed turn's older lease of A: not written, the process kept.
        turn(&paths, &settings, Some(agy(100, "pill-router:ag-a", "tok-a", "")));
        assert_eq!(stale_process(&paths, &settings, &chat, "antigravity", RunAuth::Account, || false), Stale::Kept);
        assert_eq!(active_turn_grant(&chat), Some(b));
        // Through the gateway: no lease, nothing said.
        let mode = take_turn(&paths, &settings, "antigravity", None).unwrap();
        assert_eq!(mode, RunAuth::Api);
        assert_eq!(bind_run_grant(&paths, &settings, &chat, "antigravity", mode, JournalAt::default()), None);
        assert_eq!(active_turn_grant(&chat), None);
        // Claude Code on a sign-in the hub keeps: no broker lease, none said;
        // a harness whose process is never ended for a grant: none either.
        let claude_chat = format!("chat-{}", uuid::Uuid::new_v4());
        claude_turn(&paths, &settings, Some(grant(3, vec![claude("granted")])));
        assert_eq!(bind_run_grant(&paths, &settings, &claude_chat, "claude-code", RunAuth::Account, JournalAt::default()), None);
        assert!(matches!(started_as(&claude_chat), Some(SignedIn::Leased { .. })), "noted all the same");
        assert_eq!(bind_run_grant(&paths, &settings, &format!("chat-{}", uuid::Uuid::new_v4()), "codex", RunAuth::Account, JournalAt::default()), None);
        forget_started(&chat);
        forget_started(&claude_chat);
    }

    /// Review 1 P2-2: the same turn asked for again while it runs, its
    /// lease rotated on disk meanwhile (A to B), leaves its process as it is
    /// and what it was started on noted as A; not asked again, the same
    /// process is ended for B.
    #[test]
    fn a_turn_asked_for_again_while_it_runs_keeps_its_process_and_what_it_started_on() {
        let (_scratch, paths) = scratch();
        let settings = Settings::default();
        let chat = format!("chat-{}", uuid::Uuid::new_v4());
        turn(&paths, &settings, Some(agy(100, "pill-router:ag-a", "tok-a", "")));
        let a = bind_run_grant(&paths, &settings, &chat, "antigravity", RunAuth::Account, JournalAt::default()).expect("a lease");
        assert!(settle_run_grant(&chat, SETTLED_AT), "through its setup, on A");
        // Another thread's turn rotates the node onto B mid-turn.
        turn(&paths, &settings, Some(agy(101, "pill-router:ag-b", "tok-b", "")));
        // Asked for again while it runs: kept, even though it is not busy
        // in the background, and still noted on A.
        assert_eq!(before_turn(&paths, &settings, &chat, "antigravity", RunAuth::Account, true, || panic!("nothing is looked at")), Stale::Kept);
        assert_eq!(active_turn_grant(&chat), Some(a.clone()));
        assert!(matches!(started_as(&chat), Some(SignedIn::Leased { account, .. }) if account == "pill-router:ag-a"));
        // Its next turn, not running: started on A, B held: ended.
        assert!(matches!(before_turn(&paths, &settings, &chat, "antigravity", RunAuth::Account, false, || false), Stale::End(SignedIn::Leased { account, .. }) if account == "pill-router:ag-b"));
        forget_started(&chat);
    }

    // --- P2-3: a lease written while Antigravity's server starts ---------

    /// Antigravity's server reads `acp_token.json` seconds after it is
    /// spawned. Another lease written in between (another thread's turn was
    /// handed B) leaves which one it read unknown: no lease is said for it,
    /// never A, and its next turn ends it; the process started then is bound
    /// to the lease held then. Once a process is through its setup, a lease
    /// written after leaves what it was bound to as it is.
    #[test]
    fn a_lease_written_while_antigravity_starts_is_never_said_for_its_process() {
        let (_scratch, paths) = scratch();
        let settings = Settings::default();
        let chat = format!("chat-{}", uuid::Uuid::new_v4());
        turn(&paths, &settings, Some(agy(100, "pill-router:ag-a", "tok-a", "")));
        let a = bind_run_grant(&paths, &settings, &chat, "antigravity", RunAuth::Account, JournalAt::default()).expect("a lease");
        assert!(is_starting(&chat), "spawned, its sign-in not read yet");
        assert_eq!(active_turn_grant(&chat), Some(a));
        // Another thread's turn hands the node B while it starts.
        turn(&paths, &settings, Some(agy(101, "pill-router:ag-b", "tok-b", "")));
        assert_eq!(active_turn_grant(&chat), None, "it may have read A or B: neither is said");
        assert_eq!(started_as(&chat), Some(SignedIn::Unknown), "noted as not known");
        assert!(!is_starting(&chat));
        assert!(!settle_run_grant(&chat, SETTLED_AT), "its setup's end finds nothing starting");
        // Its next turn, idle: ended, and the process started then is bound
        // to B.
        match before_turn(&paths, &settings, &chat, "antigravity", RunAuth::Account, false, || false) {
            Stale::End(SignedIn::Leased { account, .. }) if account == "pill-router:ag-b" => forget_started(&chat),
            other => panic!("a process on what the node does not know, B held, is ended: {other:?}"),
        }
        let b = bind_run_grant(&paths, &settings, &chat, "antigravity", RunAuth::Account, JournalAt::default()).expect("a lease");
        assert_eq!(b, TurnGrant { account: "pill-router:ag-b".into(), token_digest: TurnGrant::token_digest_of("tok-b"), auth_rejected: false });
        // Through its setup: B stands, whatever is written after.
        assert!(settle_run_grant(&chat, SETTLED_AT));
        assert!(!is_starting(&chat));
        turn(&paths, &settings, Some(agy(102, "pill-router:ag-c", "tok-c", "")));
        assert_eq!(active_turn_grant(&chat), Some(b), "a process through its setup keeps what it read");
        // And its next turn ends it for C, as any process on another lease.
        assert!(matches!(before_turn(&paths, &settings, &chat, "antigravity", RunAuth::Account, false, || false), Stale::End(SignedIn::Leased { account, .. }) if account == "pill-router:ag-c"));
        forget_started(&chat);
    }

    /// Residual M1 of Review 1 #18951: a process bound to lease A whose
    /// home was moved, while it started, onto a sign-in no lease (a sign-in
    /// the hub keeps, that the process would renew; or the lease taken back,
    /// the node's own): it may have read A all the same, so its next turn
    /// ends it, and a busy one is kept, still not known. Nothing is said for
    /// it meanwhile.
    #[test]
    fn a_process_that_started_as_its_home_left_a_lease_is_ended_whatever_is_held_then() {
        let (_scratch, paths) = scratch();
        let settings = Settings::default();
        // Onto a sign-in the hub keeps (with a refresh token).
        let chat = format!("chat-{}", uuid::Uuid::new_v4());
        turn(&paths, &settings, Some(agy(100, "pill-router:ag-a", "tok-a", "")));
        bind_run_grant(&paths, &settings, &chat, "antigravity", RunAuth::Account, JournalAt::default()).expect("a lease");
        turn(&paths, &settings, Some(agy(5, "Antigravity", "ya29.hub", "1//refresh")));
        assert_eq!(active_turn_grant(&chat), None);
        assert_eq!(started_as(&chat), Some(SignedIn::Unknown));
        let busy = before_turn(&paths, &settings, &chat, "antigravity", RunAuth::Account, false, || true);
        assert_eq!(busy, Stale::Busy(SignedIn::Renewable { account: "Antigravity".into() }), "a busy one is kept");
        assert_eq!(started_as(&chat), Some(SignedIn::Unknown), "and still not known");
        assert_eq!(before_turn(&paths, &settings, &chat, "antigravity", RunAuth::Account, false, || false), Stale::End(SignedIn::Renewable { account: "Antigravity".into() }));
        forget_started(&chat);

        // The lease taken back: the node's own sign-in.
        let chat = format!("chat-{}", uuid::Uuid::new_v4());
        turn(&paths, &settings, Some(agy(101, "pill-router:ag-b", "tok-b", "")));
        bind_run_grant(&paths, &settings, &chat, "antigravity", RunAuth::Account, JournalAt::default()).expect("a lease");
        turn(&paths, &settings, Some(HarnessGrant { revoked: true, ..agy(102, "pill-router:ag-b", "", "") }));
        assert_eq!(active_turn_grant(&chat), None);
        assert_eq!(started_as(&chat), Some(SignedIn::Unknown));
        assert!(matches!(before_turn(&paths, &settings, &chat, "antigravity", RunAuth::Account, false, || false), Stale::End(_)), "ended, never kept on what it may not hold");
        forget_started(&chat);
    }

    /// So too where a turn with no grant puts back what the take-back could
    /// not: said as drifted, the turn's own mode given.
    #[test]
    fn a_turn_that_puts_a_sign_in_back_says_the_thread_starting_drifted() {
        let (_scratch, paths) = scratch();
        let settings = Settings::default();
        let chat = format!("chat-{}", uuid::Uuid::new_v4());
        turn(&paths, &settings, Some(agy(100, "pill-router:ag-a", "tok-a", "")));
        bind_run_grant(&paths, &settings, &chat, "antigravity", RunAuth::Account, JournalAt::default()).expect("a lease");
        let held = Held { taken_back: true, ..read_held(&paths, "antigravity").unwrap().unwrap() };
        std::fs::write(held_path(&paths, "antigravity").unwrap(), note_of(&held).unwrap()).unwrap();
        let taken = take_turn_reporting_drift(&paths, &settings, "antigravity", Some(&TurnAuth::Account { grant: None }));
        assert_eq!(taken.outcome, Ok(RunAuth::Account));
        assert_eq!(taken.drifted.iter().map(|drift| drift.chat.as_str()).collect::<Vec<_>>(), [chat.as_str()]);
        assert_eq!((started_as(&chat), read_held(&paths, "antigravity")), (Some(SignedIn::Unknown), Ok(None)));
        forget_started(&chat);
    }

    /// B126: an Antigravity process through the gateway reads no sign-in of
    /// the hub's (its mode's home has none), so it is never marked starting,
    /// and no grant written while it starts drifts it.
    #[test]
    fn an_antigravity_process_through_the_gateway_never_drifts() {
        let (_scratch, paths) = scratch();
        let settings = Settings::default();
        let chat = format!("chat-{}", uuid::Uuid::new_v4());
        turn(&paths, &settings, Some(agy(100, "pill-router:ag-a", "tok-a", "")));
        assert_eq!(bind_run_grant(&paths, &settings, &chat, "antigravity", RunAuth::Api, JournalAt::default()), None, "no lease said through the gateway");
        assert!(!is_starting(&chat), "not starting: it reads no sign-in of the hub's");
        let moved = take_turn_reporting_drift(&paths, &settings, "antigravity", Some(&TurnAuth::Account { grant: Some(agy(101, "pill-router:ag-b", "tok-b", "")) }));
        assert_eq!((moved.outcome, moved.drifted), (Ok(RunAuth::Account), Vec::new()));
        assert_eq!(started_as(&chat), Some(SignedIn::Own));
        forget_started(&chat);
    }

    /// The drifted process's usage (item `itm_01MA24R0VB36G058V2QBYSFZN9`):
    /// a lease written while Antigravity's server starts, bound to another,
    /// says that thread drifted, with when, once, whatever writes it (a
    /// turn, a grant's frame), so its runs are noted on no account from
    /// then (`crate::drive::note_drifted`). The same lease again, or a
    /// process through its setup, says nothing. A write that fails after
    /// moving the sign-in (its `acp_token.json` written, a later file of
    /// the grant not) still says it, a grant's frame's and a turn's alike.
    #[test]
    fn a_lease_written_while_antigravity_starts_says_the_thread_drifted() {
        let (_scratch, paths) = scratch();
        let settings = Settings::default();
        let chat = format!("chat-{}", uuid::Uuid::new_v4());
        turn(&paths, &settings, Some(agy(100, "pill-router:ag-a", "tok-a", "")));
        bind_run_grant(&paths, &settings, &chat, "antigravity", RunAuth::Account, JournalAt::default()).expect("a lease");
        // The same lease again: nothing drifted.
        let same = take_turn_reporting_drift(&paths, &settings, "antigravity", Some(&TurnAuth::Account { grant: Some(agy(101, "pill-router:ag-a", "tok-a", "")) }));
        assert_eq!((same.outcome, same.drifted), (Ok(RunAuth::Account), Vec::new()));
        // Another thread's turn hands the node B while it starts.
        let before = crate::node::now_ms();
        let moved = take_turn_reporting_drift(&paths, &settings, "antigravity", Some(&TurnAuth::Account { grant: Some(agy(102, "pill-router:ag-b", "tok-b", "")) }));
        let after = crate::node::now_ms();
        assert_eq!(moved.outcome, Ok(RunAuth::Account));
        assert_eq!(moved.drifted.iter().map(|drift| drift.chat.as_str()).collect::<Vec<_>>(), vec![chat.as_str()], "{:?}", moved.drifted);
        assert!((before..=after).contains(&moved.drifted[0].at), "when it drifted: {:?}", moved.drifted[0]);
        assert_eq!(started_as(&chat), Some(SignedIn::Unknown));
        // Said once: written again, it is no longer starting.
        assert_eq!(apply_reporting_drift(&paths, &settings, &agy(103, "pill-router:ag-c", "tok-c", "")).drifted, Vec::new());
        forget_started(&chat);

        // Through its setup: what is written after drifts nothing.
        let settled = format!("chat-{}", uuid::Uuid::new_v4());
        bind_run_grant(&paths, &settings, &settled, "antigravity", RunAuth::Account, JournalAt::default()).expect("a lease");
        assert!(settle_run_grant(&settled, SETTLED_AT));
        assert_eq!(apply_reporting_drift(&paths, &settings, &agy(104, "pill-router:ag-d", "tok-d", "")).drifted, Vec::new());
        forget_started(&settled);

        // A grant's frame that moves it says so too.
        let framed = format!("chat-{}", uuid::Uuid::new_v4());
        bind_run_grant(&paths, &settings, &framed, "antigravity", RunAuth::Account, JournalAt::default()).expect("a lease");
        let written = apply_reporting_drift(&paths, &settings, &agy(105, "pill-router:ag-e", "tok-e", ""));
        assert_eq!(written.outcome, Ok(true));
        assert_eq!(written.drifted.iter().map(|drift| drift.chat.as_str()).collect::<Vec<_>>(), vec![framed.as_str()]);
        forget_started(&framed);

        // A write that fails after moving the sign-in: the grant's
        // `acp_token.json` is written, then a later file of it cannot be
        // (its name leaves no room for the longer one written beside it).
        // The process may have read the new one: said all the same, by a
        // grant's frame and by a turn.
        let token = paths.write_target("antigravity", "{home}/.gemini/antigravity-acp/acp_token.json").unwrap();
        let blocked = format!("{{home}}/.gemini/antigravity-acp/{}", "b".repeat(250));
        let with_later = |version: u64, account: &str, token: &str, later: &str| {
            let mut grant = agy(version, account, token, "");
            grant.files.push(GrantFile { path: later.into(), write: GrantWrite::Whole { body: "{}\n".into() } });
            grant
        };
        let failing = |version: u64, account: &str, token: &str| with_later(version, account, token, &blocked);
        let failed = format!("chat-{}", uuid::Uuid::new_v4());
        bind_run_grant(&paths, &settings, &failed, "antigravity", RunAuth::Account, JournalAt::default()).expect("a lease");
        let written = apply_reporting_drift(&paths, &settings, &failing(106, "pill-router:ag-f", "tok-f"));
        assert!(written.outcome.is_err(), "a later file fails: {:?}", written.outcome);
        assert!(std::fs::read_to_string(&token).unwrap().contains("tok-f"), "the sign-in moved before it failed");
        assert_eq!(written.drifted.iter().map(|drift| drift.chat.as_str()).collect::<Vec<_>>(), vec![failed.as_str()]);
        assert_eq!(started_as(&failed), Some(SignedIn::Unknown));
        assert_eq!(active_turn_grant(&failed), None, "no lease said for it");
        forget_started(&failed);

        let turned = format!("chat-{}", uuid::Uuid::new_v4());
        bind_run_grant(&paths, &settings, &turned, "antigravity", RunAuth::Account, JournalAt::default()).expect("a lease");
        let written = take_turn_reporting_drift(&paths, &settings, "antigravity", Some(&TurnAuth::Account { grant: Some(failing(107, "pill-router:ag-g", "tok-g")) }));
        assert!(written.outcome.is_err(), "a later file fails: {:?}", written.outcome);
        assert!(std::fs::read_to_string(&token).unwrap().contains("tok-g"), "the sign-in moved before it failed");
        assert_eq!(written.drifted.iter().map(|drift| drift.chat.as_str()).collect::<Vec<_>>(), vec![turned.as_str()]);
        assert_eq!(started_as(&turned), Some(SignedIn::Unknown));
        forget_started(&turned);

        // A later file that cannot even be read (a folder in its place):
        // the grant fails before any of it is written, so nothing moved and
        // nothing drifted.
        let folder = "{home}/.gemini/antigravity-acp/folder.json";
        std::fs::create_dir_all(paths.write_target("antigravity", folder).unwrap()).unwrap();
        let unmoved = format!("chat-{}", uuid::Uuid::new_v4());
        bind_run_grant(&paths, &settings, &unmoved, "antigravity", RunAuth::Account, JournalAt::default()).expect("a lease");
        let written = apply_reporting_drift(&paths, &settings, &with_later(108, "pill-router:ag-h", "tok-h", folder));
        assert!(written.outcome.is_err() && written.drifted.is_empty(), "{written:?}");
        assert!(std::fs::read_to_string(&token).unwrap().contains("tok-g"), "left as it was");
        forget_started(&unmoved);
    }

    /// Deferred M2 of Review 1 #18951 (Review #19849 N4): only a
    /// `sessionStarted` written after a process was bound settles it. One
    /// its last process wrote (at or before where the journal stood as it
    /// was bound), read late, leaves it starting, so a lease written then
    /// still marks it not known; one written after settles it. A journal
    /// begun again (a newer era, numbered from one) settles it whatever the
    /// number, so it is never left starting for good.
    #[test]
    fn only_a_session_started_after_the_bind_settles_a_starting_process() {
        let (_scratch, paths) = scratch();
        let settings = Settings::default();
        let chat = format!("chat-{}", uuid::Uuid::new_v4());
        turn(&paths, &settings, Some(agy(100, "pill-router:ag-a", "tok-a", "")));
        let bound = JournalAt { era: 2, seq: 10 };
        bind_run_grant(&paths, &settings, &chat, "antigravity", RunAuth::Account, bound).expect("a lease");
        // The last process's, read late: at the journal's end as it was
        // bound, before it, or of an earlier era.
        for stale in [bound, JournalAt { era: 2, seq: 3 }, JournalAt { era: 1, seq: 99 }] {
            assert!(!settle_run_grant(&chat, stale), "{stale:?} is the last process's");
            assert!(is_starting(&chat), "{stale:?} leaves it starting");
        }
        // Still starting: B written now leaves what it read not known.
        turn(&paths, &settings, Some(agy(101, "pill-router:ag-b", "tok-b", "")));
        assert_eq!(started_as(&chat), Some(SignedIn::Unknown));
        forget_started(&chat);

        // Bound again; its own `sessionStarted`, after: settled.
        let a = bind_run_grant(&paths, &settings, &chat, "antigravity", RunAuth::Account, JournalAt { era: 2, seq: 20 }).expect("a lease");
        assert!(settle_run_grant(&chat, JournalAt { era: 2, seq: 21 }));
        assert!(!is_starting(&chat));
        turn(&paths, &settings, Some(agy(102, "pill-router:ag-c", "tok-c", "")));
        assert_eq!(active_turn_grant(&chat), Some(a), "through its setup, it keeps what it read");
        forget_started(&chat);

        // Its journal begun again since it was bound: numbered from one in
        // a newer era, its `sessionStarted` settles it all the same.
        bind_run_grant(&paths, &settings, &chat, "antigravity", RunAuth::Account, JournalAt { era: 2, seq: 40 }).expect("a lease");
        assert!(settle_run_grant(&chat, JournalAt { era: 3, seq: 1 }));
        assert!(!is_starting(&chat));
        forget_started(&chat);
    }

    /// Residual M6 of Review 1 #18951: a thread whose processes ended
    /// (`forget_started`) while a sign-in was being written is left with
    /// nothing noted, never marked not known, and not starting.
    #[test]
    fn a_thread_forgotten_as_a_sign_in_is_written_is_left_as_it_is() {
        let (_scratch, paths) = scratch();
        let settings = Settings::default();
        let chat = format!("chat-{}", uuid::Uuid::new_v4());
        turn(&paths, &settings, Some(agy(100, "pill-router:ag-a", "tok-a", "")));
        bind_run_grant(&paths, &settings, &chat, "antigravity", RunAuth::Account, JournalAt::default()).expect("a lease");
        // `forget_started` half done: what it started on is forgotten, its
        // mark as starting not yet.
        STARTED_ON.lock().unwrap().remove(&chat);
        assert!(is_starting(&chat));
        turn(&paths, &settings, Some(agy(101, "pill-router:ag-b", "tok-b", "")));
        assert_eq!(started_as(&chat), None, "nothing noted for it");
        assert!(!is_starting(&chat));
        forget_started(&chat);
    }

    /// Only another sign-in written while Antigravity's server starts
    /// unbinds it: the same lease sent again at a newer version, or an older
    /// one refused, leaves it bound and starting. Another node's home (a
    /// home of its own) is never looked at for a write here. A harness that
    /// reads its sign-in as it starts (Claude Code) is never marked
    /// starting, and a thread's processes ended mid-start leave nothing
    /// starting.
    #[test]
    fn only_another_sign_in_written_while_antigravity_starts_unbinds_it() {
        let (_scratch, paths) = scratch();
        let settings = Settings::default();
        let chat = format!("chat-{}", uuid::Uuid::new_v4());
        turn(&paths, &settings, Some(agy(100, "pill-router:ag-a", "tok-a", "")));
        let a = bind_run_grant(&paths, &settings, &chat, "antigravity", RunAuth::Account, JournalAt::default()).expect("a lease");
        // The same lease again, at a newer version: the same token.
        turn(&paths, &settings, Some(agy(101, "pill-router:ag-a", "tok-a", "")));
        // An older lease of another account: refused, nothing written.
        turn(&paths, &settings, Some(agy(99, "pill-router:ag-b", "tok-b", "")));
        assert!(std::fs::read_to_string(paths.write_target("antigravity", "{home}/.gemini/antigravity-acp/acp_token.json").unwrap()).unwrap().contains("tok-a"));
        assert!(is_starting(&chat), "still starting");
        assert_eq!(active_turn_grant(&chat), Some(a.clone()), "still bound to A");

        // A process starting in another home: a lease written here moves
        // this one alone.
        let (_other_scratch, other_paths) = scratch();
        let other_chat = format!("chat-{}", uuid::Uuid::new_v4());
        turn(&other_paths, &settings, Some(agy(100, "pill-router:ag-a", "tok-a", "")));
        let other = bind_run_grant(&other_paths, &settings, &other_chat, "antigravity", RunAuth::Account, JournalAt::default()).expect("a lease");
        turn(&paths, &settings, Some(agy(102, "pill-router:ag-b", "tok-b", "")));
        assert_eq!(active_turn_grant(&chat), None, "moved under it");
        assert_eq!(active_turn_grant(&other_chat), Some(other), "another home's, untouched");
        assert!(is_starting(&other_chat));
        // Its processes ended before it was through: nothing starting.
        forget_started(&other_chat);
        assert!(!is_starting(&other_chat));
        assert_eq!(active_turn_grant(&other_chat), None);

        // Claude Code reads its sign-in as it starts: never marked starting,
        // and a token written after it started leaves what it read noted.
        let claude_chat = format!("chat-{}", uuid::Uuid::new_v4());
        claude_turn(&paths, &settings, Some(grant(3, vec![claude("sk-ant-oat01-one")])));
        assert_eq!(bind_run_grant(&paths, &settings, &claude_chat, "claude-code", RunAuth::Account, JournalAt::default()), None);
        assert!(!is_starting(&claude_chat));
        let read = started_as(&claude_chat);
        claude_turn(&paths, &settings, Some(grant(4, vec![claude("sk-ant-oat01-two")])));
        assert_eq!(started_as(&claude_chat), read, "what it read stays noted");
        forget_started(&chat);
        forget_started(&claude_chat);
    }

    // --- OpenCode: its grant handed over through its own loopback server ---

    /// A node's folder with a stand-in for OpenCode's server
    /// (`tests/fixtures/stand-in-opencode.py`) as its command, beside its
    /// logs; or none installed.
    struct OpenCode {
        dir: PathBuf,
        paths: Paths,
        settings: Settings,
    }

    impl Drop for OpenCode {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn opencode_table() -> pill_proto::wire::HarnessSettings {
        let text = std::fs::read_to_string(crate::test_files::source("../../harnesses/opencode.json")).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    impl OpenCode {
        fn new(installed: bool) -> OpenCode {
            let dir = std::env::temp_dir().join(format!("pill-node-opencode-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(dir.join("bin")).unwrap();
            let exe = dir.join("bin/opencode");
            if installed {
                crate::test_files::write_executable(&exe, std::fs::read(crate::test_files::source("tests/fixtures/stand-in-opencode.py")).unwrap());
            }
            let mut table = opencode_table();
            table.setup.as_mut().unwrap().command = exe.to_string_lossy().into_owned();
            let paths = Paths::with_home(&dir.join("node"), dir.join("realhome"));
            OpenCode { settings: Settings { harnesses: vec![table], ..Settings::default() }, paths, dir }
        }

        /// Installs the stand-in where the settings look for OpenCode.
        #[cfg(unix)]
        fn install(&self) {
            let exe = self.dir.join("bin/opencode");
            crate::test_files::write_executable(&exe, std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/stand-in-opencode.py")).unwrap());
        }

        fn home(&self) -> PathBuf {
            self.paths.harness_home("opencode").unwrap()
        }

        /// What the stand-in's store holds.
        #[cfg(unix)]
        fn credentials(&self) -> Vec<Value> {
            match std::fs::read_to_string(self.home().join("xdg/data/opencode/stand-in-credentials.json")) {
                Ok(text) => serde_json::from_str(&text).unwrap(),
                Err(_) => Vec::new(),
            }
        }

        #[cfg(unix)]
        fn ids(&self) -> Vec<String> {
            self.credentials().iter().map(|c| c["id"].as_str().unwrap().to_owned()).collect()
        }

        fn spawns(&self) -> Vec<Value> {
            std::fs::read_to_string(self.dir.join("bin/spawns.log")).unwrap_or_default().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
        }

        /// Whether it is started once more than it has been by now, asked
        /// later: for [`opencode::with_timeouts`].
        #[cfg(unix)]
        fn started_again(&self) -> impl Fn() -> bool + 'static {
            let log = self.dir.join("bin/spawns.log");
            let count = move || std::fs::read_to_string(&log).unwrap_or_default().matches('\n').count();
            let before = count();
            move || count() > before
        }

        /// How many times it was asked its version.
        #[cfg(unix)]
        fn versions(&self) -> usize {
            std::fs::read_to_string(self.dir.join("bin/versions.log")).unwrap_or_default().lines().count()
        }

        #[cfg(unix)]
        fn requests(&self) -> Vec<String> {
            std::fs::read_to_string(self.dir.join("bin/requests.log")).unwrap_or_default().lines().map(str::to_owned).collect()
        }

        fn say(&self, name: &str, text: &str) {
            std::fs::write(self.dir.join("bin").join(name), text).unwrap();
        }

        #[cfg(unix)]
        fn unsay(&self, name: &str) {
            let _ = std::fs::remove_file(self.dir.join("bin").join(name));
        }

        /// The stand-in answers every list of its credentials
        /// (`GET /api/credential`) with a 500 from now on (its `fail_list`
        /// mode, until `unsay("fail_list")`), keeping what it is handed all
        /// the same: a hand-over that fails once OpenCode holds the
        /// credential.
        #[cfg(unix)]
        fn failing_lists(&self) {
            self.say("fail_list", "");
        }

        fn synced(&self) -> Option<Value> {
            std::fs::read_to_string(grants_dir(&self.paths).join("opencode-synced/opencode.json")).ok().map(|text| serde_json::from_str(&text).unwrap())
        }
    }

    fn staging_body(account: &str, version: u64, access: &str) -> String {
        format!(
            "{:#}\n",
            json!({
                "schema_version": 1,
                "id": format!("{}{account}_v{version}", opencode::PREFIX),
                "account": account,
                "version": version,
                "integrationID": "opencode",
                "methodID": "device",
                "access": access,
                "expires": 1_799_879_743_589u64,
                "server": "https://opencode.ai/console",
                "orgID": "org_1",
                "orgName": "Personal",
            })
        )
    }

    fn opencode_grant(version: u64, access: &str) -> HarnessGrant {
        HarnessGrant {
            harness: "opencode".into(),
            account: "OpenCode Go".into(),
            version,
            expires_at: None,
            files: vec![GrantFile { path: opencode::STAGING.into(), write: GrantWrite::Whole { body: staging_body("opencode_go", version, access) } }],
            revoked: false,
        }
    }

    fn on_account(grant: Option<HarnessGrant>) -> TurnAuth {
        TurnAuth::Account { grant }
    }

    /// Whether a process is still there (a zombie not waited on counts).
    #[cfg(unix)]
    fn alive(pid: i64) -> bool {
        // SAFETY: signal 0 only asks whether the process is there.
        pid > 0 && unsafe { libc::kill(pid as i32, 0) } == 0
    }

    /// The hard rules of the hand-over: OpenCode's grant reaches it through
    /// its own loopback server (`opencode serve --hostname 127.0.0.1 --port
    /// 0`, the token never on its arguments), behind the password only its
    /// environment holds, in OpenCode's home inside the node's folder; with
    /// an empty refresh token; the server always ended and waited on; the
    /// same grant again starts nothing; a new version takes back the one
    /// before (and only Pill's); a grant taken back takes back every one of
    /// Pill's, its staging file and its note.
    #[cfg(unix)]
    #[test]
    fn opencodes_grant_is_handed_to_it_over_its_loopback_server_and_taken_back() {
        let oc = OpenCode::new(true);
        // OpenCode's own sign-in, of another name: never touched.
        oc.say("credentials.json", &json!([{ "id": "cred_own_1", "integrationID": "opencode", "value": { "type": "oauth", "access": "own" } }]).to_string());
        assert_eq!(take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(Some(opencode_grant(1, "oc-secret-one"))))).unwrap(), RunAuth::Account);
        let staging = oc.paths.write_target("opencode", opencode::STAGING).unwrap();
        assert_eq!(std::fs::metadata(&staging).unwrap().permissions().mode() & 0o777, 0o600);

        let credentials = oc.credentials();
        let pill = credentials.iter().find(|c| c["id"] == "cred_pill_hub_opencode_go_v1").expect("handed over");
        assert_eq!(pill["integrationID"], "opencode");
        assert_eq!(pill["activate"], true);
        assert_eq!(pill["value"]["type"], "oauth");
        assert_eq!(pill["value"]["methodID"], "device");
        assert_eq!(pill["value"]["access"], "oc-secret-one");
        assert_eq!(pill["value"]["refresh"], "", "the refresh token is the hub's alone");
        assert_eq!(pill["value"]["expires"], 1_799_879_743_589u64);
        assert_eq!(pill["value"]["metadata"], json!({ "server": "https://opencode.ai/console", "orgID": "org_1", "orgName": "Personal" }));
        assert!(oc.ids().contains(&"cred_own_1".to_owned()));

        // Started as `opencode serve` on the loopback address, the token and
        // password never among its arguments, in OpenCode's home alone.
        let spawns = oc.spawns();
        assert_eq!(spawns.len(), 1, "{spawns:?}");
        let spawn = &spawns[0];
        let args: Vec<&str> = spawn["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
        assert_eq!(args, ["serve", "--hostname", "127.0.0.1", "--port", "0"], "a port of its own, never one another program could take first");
        assert!(!args.iter().any(|a| a.contains("oc-secret")), "no token on its arguments: {args:?}");
        assert_eq!(spawn["password"], true, "a password in its environment");
        assert_eq!(spawn["same_password"], true, "by both of OpenCode's names for it");
        assert_eq!((spawn["username"].as_str(), spawn["client"].as_str()), (Some("opencode"), Some("zeron")));
        assert_eq!(spawn["path0"].as_str(), Some(oc.dir.join("bin").to_str().unwrap()), "its own folder first on its PATH");
        assert_eq!(spawn["model_key"], false, "no gateway token");
        let home = oc.home();
        assert_eq!(spawn["xdg_data"].as_str(), Some(home.join("xdg/data").to_str().unwrap()), "its own store, in its home");
        assert_eq!(spawn["xdg_state"].as_str(), Some(home.join("xdg/state").to_str().unwrap()));
        assert_eq!(spawn["xdg_cache"].as_str(), Some(home.join("xdg/cache").to_str().unwrap()));
        for key in ["xdg_config", "opencode_config", "cwd"] {
            let at = spawn[key].as_str().unwrap();
            assert!(Path::new(at).starts_with(&home), "{key}: {at} is in OpenCode's home");
            assert!(!at.contains("realhome"), "{key}: nothing of the person's own home");
        }
        assert!(home.join("xdg/config/opencode").is_dir() && home.join("xdg/data/opencode").is_dir());
        assert!(!home.join("xdg/data/opencode/opencode.db").exists(), "OpenCode's own store is never made or opened by the node");
        let pid = spawn["pid"].as_i64().unwrap();
        assert!(!alive(pid), "its server is ended and waited on");
        let synced = oc.synced().expect("noted");
        assert_eq!(synced["id"], "cred_pill_hub_opencode_go_v1");
        assert!(!synced.to_string().contains("oc-secret"), "the note holds no token");

        // The same grant again, as every turn sends it: nothing started.
        take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(Some(opencode_grant(1, "oc-secret-one"))))).unwrap();
        take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(None))).unwrap();
        assert_eq!(apply(&oc.paths, &oc.settings, &opencode_grant(1, "oc-secret-one")), Ok(false));
        opencode::settle();
        assert_eq!(oc.spawns().len(), 1, "the same grant again starts nothing");

        // A new version: handed over, and the one before taken back.
        take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(Some(opencode_grant(2, "oc-secret-two"))))).unwrap();
        let mut ids = oc.ids();
        ids.sort();
        assert_eq!(ids, vec!["cred_own_1".to_owned(), "cred_pill_hub_opencode_go_v2".to_owned()]);
        assert_eq!(oc.credentials().iter().find(|c| c["id"] == "cred_pill_hub_opencode_go_v2").unwrap()["value"]["access"], "oc-secret-two");
        assert!(oc.requests().contains(&"DELETE /api/credential/cred_pill_hub_opencode_go_v1 204".to_owned()), "{:?}", oc.requests());
        assert!(!oc.requests().iter().any(|r| r.contains("cred_own_1")), "OpenCode's own sign-in is never asked about by id");
        assert_eq!(oc.spawns().len(), 2);
        assert!(oc.spawns().iter().all(|s| !alive(s["pid"].as_i64().unwrap())));

        // Taken back: every one of Pill's, its staging file and its note.
        take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(Some(HarnessGrant { revoked: true, files: Vec::new(), ..opencode_grant(3, "") })))).unwrap();
        assert_eq!(oc.ids(), vec!["cred_own_1".to_owned()]);
        assert!(!staging.exists());
        assert_eq!(oc.synced(), None);
        assert!(oc.spawns().iter().all(|s| !alive(s["pid"].as_i64().unwrap())));
        let started = oc.spawns().len();
        // Taken back again: nothing held, nothing started.
        take_turn(&oc.paths, &oc.settings, "opencode", Some(&TurnAuth::Api)).unwrap();
        opencode::settle();
        assert_eq!(oc.spawns().len(), started);
    }

    /// The hub's grant, pushed to every node: written at once, and handed to
    /// OpenCode off the grant's own thread.
    #[cfg(unix)]
    #[test]
    fn a_grant_from_the_hub_is_handed_to_opencode_off_its_thread() {
        let oc = OpenCode::new(true);
        assert_eq!(apply(&oc.paths, &oc.settings, &opencode_grant(4, "oc-bg")), Ok(true));
        opencode::settle();
        assert_eq!(oc.ids(), vec!["cred_pill_hub_opencode_go_v4".to_owned()]);
        assert!(oc.spawns().iter().all(|s| !alive(s["pid"].as_i64().unwrap())));
        // Taken back by the hub, between turns: taken back from OpenCode too.
        assert_eq!(apply(&oc.paths, &oc.settings, &HarnessGrant { revoked: true, files: Vec::new(), ..opencode_grant(5, "") }), Ok(true));
        opencode::settle();
        assert!(oc.ids().is_empty());
        assert_eq!(oc.synced(), None);
    }

    /// OpenCode not installed yet: the hub's grant is kept and nothing fails;
    /// a turn on its account says why it cannot run; once it is installed,
    /// the next turn hands the grant over.
    #[test]
    fn a_grant_waits_for_opencode_to_be_installed() {
        let oc = OpenCode::new(false);
        assert_eq!(apply(&oc.paths, &oc.settings, &opencode_grant(1, "oc-later")), Ok(true), "kept, no noise");
        opencode::settle();
        assert!(oc.paths.write_target("opencode", opencode::STAGING).unwrap().is_file());
        assert_eq!(oc.synced(), None, "not handed over");
        let why = take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(None))).unwrap_err();
        assert!(why.contains("OpenCode isn't installed"), "{why}");
        assert!(!why.contains("oc-later"));
        // The stand-in it is installed as is a script: Unix alone runs it.
        #[cfg(unix)]
        {
            oc.install();
            take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(None))).unwrap();
            assert_eq!(oc.ids(), vec!["cred_pill_hub_opencode_go_v1".to_owned()]);
            assert!(oc.synced().is_some());
        }
    }

    /// A hand-over that fails (after its one more try) fails the turn,
    /// notes it only as pending (so the next one tries again, and a
    /// take-back acts on it: OpenCode may hold what was sent), and still
    /// ends its server; one whose server ends before it answers says so.
    #[cfg(unix)]
    #[test]
    fn a_failed_hand_over_fails_the_turn_and_is_tried_again() {
        let oc = OpenCode::new(true);
        oc.say("fail_post", "");
        let why = take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(Some(opencode_grant(1, "oc-fail"))))).unwrap_err();
        assert!(why.contains("HTTP 500"), "{why}");
        assert!(!why.contains("oc-fail"), "no token in what it says: {why}");
        let pending = oc.synced().expect("noted pending before it was sent");
        assert_eq!((pending["id"].as_str(), pending["digest"].as_str()), (Some("cred_pill_hub_opencode_go_v1"), Some("")));
        assert!(oc.spawns().iter().all(|s| !alive(s["pid"].as_i64().unwrap())), "ended on failure too");
        oc.unsay("fail_post");
        oc.say("exit_at_once", "");
        let why = take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(None))).unwrap_err();
        assert!(why.contains("ended before it answered") && why.contains("told to end at once"), "{why}");
        oc.unsay("exit_at_once");
        take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(None))).unwrap();
        assert_eq!(oc.ids(), vec!["cred_pill_hub_opencode_go_v1".to_owned()]);
        // Each failing turn was tried once more (both failures may go
        // otherwise), then the one that worked.
        assert_eq!(oc.spawns().len(), 5);
        assert!(oc.spawns().iter().all(|s| !alive(s["pid"].as_i64().unwrap())));
    }

    /// A staging file that is not the hub's (another prefix, an id unsafe in
    /// a path, no token) is never handed over.
    #[cfg(unix)]
    #[test]
    fn a_staging_file_not_the_hubs_is_never_handed_over() {
        let oc = OpenCode::new(true);
        for (id, access) in [("cred_own_x", "t"), ("cred_pill_hub_../x", "t"), ("cred_pill_hub_ok", " ")] {
            let body = format!("{}\n", json!({ "schema_version": 1, "id": id, "access": access }));
            let grant = HarnessGrant { files: vec![GrantFile { path: opencode::STAGING.into(), write: GrantWrite::Whole { body } }], ..opencode_grant(1, "") };
            assert!(take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(Some(grant)))).is_err(), "{id}");
        }
        assert!(oc.spawns().is_empty());
    }

    /// The loopback client reads an answer whole: by its length, chunked,
    /// or to its end, and waits while more is to come.
    #[test]
    fn an_answer_is_read_whole_however_it_is_sent() {
        use opencode::{dechunk, response_of};
        assert_eq!(response_of(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}", false), Ok(Some((200, b"{}".to_vec()))));
        assert_eq!(response_of(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\n{}", false), Ok(None));
        assert!(response_of(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\n{}", true).is_err());
        assert_eq!(response_of(b"HTTP/1.1 204 No Content\r\n\r\n", false), Ok(Some((204, Vec::new()))));
        assert_eq!(response_of(b"HTTP/1.0 200 OK\r\n\r\nall", true), Ok(Some((200, b"all".to_vec()))));
        assert_eq!(response_of(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2;x=y\r\nde\r\n0\r\n\r\n", false), Ok(Some((200, b"abcde".to_vec()))));
        assert_eq!(response_of(b"HTTP/1.1 200 OK\r\ntransfer-encoding: Chunked\r\n\r\n3\r\nab", false), Ok(None));
        assert!(response_of(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nab", true).is_err());
        assert_eq!(response_of(b"HTTP/1.1 200 OK\r\nContent", false), Ok(None));
        assert!(response_of(b"SSH-2.0\r\n\r\n", true).is_err());
        assert_eq!(dechunk(b"0\r\n\r\n"), Ok(Some(Vec::new())));
        assert!(dechunk(b"zz\r\n").is_err());
        // A chunk too big to read, or to add its line's end to: refused, never a panic.
        assert!(dechunk(b"ffffffffffffffff\r\nab").is_err());
        assert!(dechunk(format!("{:x}\r\n", (4usize << 20) + 1).as_bytes()).is_err());
    }

    /// What OpenCode says of its version, by `--version` and by `/api/info`.
    #[test]
    fn opencodes_version_is_read_from_what_it_says() {
        use opencode::{version_in, version_said};
        assert_eq!(version_in("2.0.22"), Some("2.0.22"));
        assert_eq!(version_in("opencode 1.18.21"), Some("1.18.21"));
        assert_eq!(version_in("v2.1.0"), Some("v2.1.0"));
        assert_eq!(version_in("0.0.0-beta-17236"), Some("0.0.0-beta-17236"));
        assert_eq!(version_in("no version here"), None);
        assert_eq!(version_said(br#"{"version":"2.0.22"}"#).as_deref(), Some("2.0.22"));
        assert_eq!(version_said(br#"{"data":{"version":"2.0.22"}}"#).as_deref(), Some("2.0.22"));
        assert_eq!(version_said(br#"{"version":" "}"#), None);
        assert_eq!(version_said(br#"{"healthy":true}"#), None);
        assert_eq!(version_said(b"<!doctype html><html></html>"), None);
    }

    #[cfg(unix)]
    fn revoked(version: u64) -> HarnessGrant {
        HarnessGrant { revoked: true, files: Vec::new(), ..opencode_grant(version, "") }
    }

    /// Review 1 P1-1: the take-back the hub sends with every turn off
    /// OpenCode's account, with nothing held and nothing handed over,
    /// starts nothing: no server, not even a look at its version.
    #[cfg(unix)]
    #[test]
    fn a_take_back_with_nothing_to_take_back_starts_nothing() {
        let oc = OpenCode::new(true);
        // A home as the node's settings make it: OpenCode's store's folder there.
        std::fs::create_dir_all(oc.home().join("xdg/data/opencode")).unwrap();
        assert_eq!(apply(&oc.paths, &oc.settings, &revoked(0)), Ok(false));
        take_turn(&oc.paths, &oc.settings, "opencode", Some(&TurnAuth::Api)).unwrap();
        take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(Some(revoked(0))))).unwrap();
        assert_eq!(apply(&oc.paths, &oc.settings, &revoked(1)), Ok(false));
        opencode::settle();
        assert!(oc.spawns().is_empty(), "{:?}", oc.spawns());
        assert_eq!(oc.versions(), 0);
    }

    /// Review 1 P1-2: a grant the hub takes back is taken back from
    /// OpenCode before `apply` returns (a sandbox is put to sleep once its
    /// revokes are carried out). One that fails keeps its note, and the
    /// next take-back tries again.
    #[cfg(unix)]
    #[test]
    fn a_grant_taken_back_is_taken_back_from_opencode_before_apply_returns() {
        let oc = OpenCode::new(true);
        assert_eq!(apply(&oc.paths, &oc.settings, &opencode_grant(1, "oc-one")), Ok(true));
        opencode::settle();
        assert_eq!(oc.ids(), vec!["cred_pill_hub_opencode_go_v1".to_owned()]);
        assert_eq!(apply(&oc.paths, &oc.settings, &revoked(2)), Ok(true));
        assert!(oc.ids().is_empty(), "taken back by the time apply returned, no settle: {:?}", oc.ids());
        assert_eq!(oc.synced(), None);
        assert!(oc.spawns().iter().all(|s| !alive(s["pid"].as_i64().unwrap())));
        // Handed over again; its take-back fails: the note is kept.
        assert_eq!(apply(&oc.paths, &oc.settings, &opencode_grant(3, "oc-three")), Ok(true));
        opencode::settle();
        assert_eq!(oc.ids(), vec!["cred_pill_hub_opencode_go_v3".to_owned()]);
        oc.say("exit_at_once", "");
        assert_eq!(apply(&oc.paths, &oc.settings, &revoked(4)), Ok(true));
        assert_eq!(oc.ids(), vec!["cred_pill_hub_opencode_go_v3".to_owned()]);
        assert!(oc.synced().is_some(), "kept, to take back again");
        // The next take-back (none held now) tries again, and takes it back.
        oc.unsay("exit_at_once");
        assert_eq!(apply(&oc.paths, &oc.settings, &revoked(5)), Ok(false));
        assert!(oc.ids().is_empty());
        assert_eq!(oc.synced(), None);
        assert!(oc.spawns().iter().all(|s| !alive(s["pid"].as_i64().unwrap())));
    }

    /// A grant taken back whose staging file cannot go is taken back from
    /// OpenCode all the same, by a frame and by a turn; the file left is
    /// never handed over again, until a grant is.
    #[cfg(unix)]
    #[test]
    fn a_staging_file_that_cannot_go_never_leaves_the_credential_in_opencode() {
        for by_turn in [false, true] {
            let oc = OpenCode::new(true);
            assert_eq!(apply(&oc.paths, &oc.settings, &opencode_grant(1, "oc-one")), Ok(true));
            opencode::settle();
            assert_eq!(oc.ids().len(), 1);
            let staging = oc.paths.write_target("opencode", opencode::STAGING).unwrap();
            let take_back = || {
                if by_turn { take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(Some(revoked(2))))).map(drop) } else { apply(&oc.paths, &oc.settings, &revoked(2)).map(drop) }
            };
            let stuck = super::proxied_tests::shut(staging.parent().unwrap(), 0o500, || {
                let why = take_back().unwrap_err();
                assert!(why.contains("pill-opencode-grant.json"), "{why}");
                assert!(staging.is_file(), "it could not go");
                assert!(oc.ids().is_empty() && oc.synced().is_none(), "by_turn {by_turn}: {:?}", oc.ids());
                let spawns = oc.spawns().len();
                take_turn(&oc.paths, &oc.settings, "opencode", Some(&TurnAuth::Api)).unwrap();
                opencode::settle();
                let why = take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(None))).unwrap_err();
                assert!(why.contains("pill-opencode-grant.json"), "{why}");
                assert!(oc.ids().is_empty(), "never handed over again");
                assert_eq!(oc.spawns().len(), spawns, "nothing started for it");
            });
            if stuck.is_none() {
                return;
            }
            take_back().unwrap();
            assert!(!staging.exists() && read_held(&oc.paths, "opencode") == Ok(None));
            assert_eq!(apply(&oc.paths, &oc.settings, &opencode_grant(3, "oc-three")), Ok(true));
            opencode::settle();
            assert_eq!(oc.ids(), vec!["cred_pill_hub_opencode_go_v3".to_owned()], "a new grant is");
        }
    }

    /// The take-back of a grant whose staging file is stuck, sent again and
    /// again: OpenCode's store cleared by the first, nothing is started for
    /// the others; not cleared, each tries until one does. What a frame's
    /// take-back failed at is all said.
    #[cfg(unix)]
    #[test]
    fn a_stuck_staging_file_starts_opencode_only_while_it_holds_the_credential() {
        for by_turn in [false, true] {
            for cleared_first in [true, false] {
                let oc = OpenCode::new(true);
                assert_eq!(apply(&oc.paths, &oc.settings, &opencode_grant(1, "oc-one")), Ok(true));
                opencode::settle();
                // A folder in its place: no file to take away, for root either.
                let staging = oc.paths.write_target("opencode", opencode::STAGING).unwrap();
                std::fs::remove_file(&staging).unwrap();
                std::fs::create_dir(&staging).unwrap();
                let take_back = |version| {
                    if by_turn {
                        take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(Some(revoked(version))))).map(drop).unwrap_err()
                    } else {
                        apply(&oc.paths, &oc.settings, &revoked(version)).unwrap_err()
                    }
                };
                if !cleared_first {
                    oc.say("exit_at_once", "");
                    let why = take_back(2);
                    assert!(why.contains("pill-opencode-grant.json") && why.contains("; ") && why.contains("OpenCode's server"), "{why}");
                    assert!(oc.synced().is_some() && oc.ids().len() == 1, "still there, and noted");
                    oc.unsay("exit_at_once");
                }
                let why = take_back(3);
                assert!(why.contains("pill-opencode-grant.json") && !why.contains("OpenCode's server"), "{why}");
                assert!(oc.ids().is_empty() && oc.synced().is_none(), "by_turn {by_turn}, cleared_first {cleared_first}");
                let (spawns, versions) = (oc.spawns().len(), oc.versions());
                for version in 4..7 {
                    take_back(version);
                }
                assert_eq!((oc.spawns().len(), oc.versions()), (spawns, versions), "nothing started again");
                // A note that cannot be read says nothing of that: OpenCode
                // is told all the same.
                std::fs::write(held_path(&oc.paths, "opencode").unwrap(), "not a note").unwrap();
                take_back(8);
                assert_eq!(oc.spawns().len(), spawns + 1);
            }
        }
    }

    /// Whether an earlier try took a grant back is read as the take-back is
    /// written: a grant written while one waits its turn is no grant taken
    /// back before, and OpenCode is told whatever is noted.
    #[cfg(unix)]
    #[test]
    fn a_grant_written_as_its_take_back_waits_is_taken_back_from_opencode() {
        for by_turn in [false, true] {
            let oc = OpenCode::new(true);
            assert_eq!(apply(&oc.paths, &oc.settings, &opencode_grant(1, "oc-one")), Ok(true));
            opencode::settle();
            // A folder in its place: no file to take away, for root either.
            let staging = oc.paths.write_target("opencode", opencode::STAGING).unwrap();
            std::fs::remove_file(&staging).unwrap();
            std::fs::create_dir(&staging).unwrap();
            apply(&oc.paths, &oc.settings, &revoked(2)).unwrap_err();
            assert!(already_taken_back(&oc.paths, "opencode") && oc.synced().is_none());
            let spawns = oc.spawns().len();
            let (waiting, granted, before) = with_write_lock(|| {
                let (paths, settings) = (oc.paths.clone(), oc.settings.clone());
                let waiting = std::thread::spawn(move || {
                    if by_turn { take_turn(&paths, &settings, "opencode", Some(&on_account(Some(revoked(4))))).map(drop) } else { apply(&paths, &settings, &revoked(4)).map(drop) }
                });
                std::thread::sleep(Duration::from_millis(200));
                // Granted again meanwhile, its hand-over not noted yet.
                std::fs::remove_dir(&staging).unwrap();
                let granted = write_locked(&oc.paths, &oc.settings, &opencode_grant(3, "oc-three"), None);
                (waiting, granted, already_taken_back(&oc.paths, "opencode"))
            });
            assert_eq!((granted, before), (Ok(true), false), "by_turn {by_turn}");
            assert_eq!(waiting.join().unwrap(), Ok(()));
            assert_eq!(read_held(&oc.paths, "opencode"), Ok(None));
            assert_eq!(oc.spawns().len(), spawns + 1, "by_turn {by_turn}: OpenCode was told");
        }
    }

    /// A grant's note that cannot be read fails its take-back before the
    /// staging file goes: OpenCode's store is cleared, and no later turn
    /// hands that file over.
    #[cfg(unix)]
    #[test]
    fn a_note_that_cannot_be_read_never_hands_opencode_its_grant_again() {
        let oc = OpenCode::new(true);
        assert_eq!(apply(&oc.paths, &oc.settings, &opencode_grant(1, "oc-one")), Ok(true));
        opencode::settle();
        assert_eq!(oc.ids().len(), 1);
        std::fs::write(held_path(&oc.paths, "opencode").unwrap(), "not a note").unwrap();
        apply(&oc.paths, &oc.settings, &revoked(2)).unwrap_err();
        assert!(oc.paths.write_target("opencode", opencode::STAGING).unwrap().is_file(), "left there");
        assert!(oc.ids().is_empty() && oc.synced().is_none());
        let spawns = oc.spawns().len();
        take_turn(&oc.paths, &oc.settings, "opencode", Some(&TurnAuth::Api)).unwrap();
        opencode::settle();
        let why = take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(None))).unwrap_err();
        assert!(why.contains("opencode.json"), "{why}");
        assert!(oc.ids().is_empty(), "never handed over again");
        assert_eq!(oc.spawns().len(), spawns);
    }

    /// Nor where neither the staging file could go nor the note be written to
    /// say it was taken back: this node knows all the same.
    #[cfg(unix)]
    #[test]
    fn a_note_that_cannot_be_written_never_hands_opencode_its_grant_again() {
        use super::proxied_tests::shut;
        let oc = OpenCode::new(true);
        assert_eq!(apply(&oc.paths, &oc.settings, &opencode_grant(1, "oc-one")), Ok(true));
        opencode::settle();
        let staging = oc.paths.write_target("opencode", opencode::STAGING).unwrap();
        shut(staging.parent().unwrap(), 0o500, || {
            shut(&grants_dir(&oc.paths), 0o500, || {
                apply(&oc.paths, &oc.settings, &revoked(2)).unwrap_err();
                assert!(!read_held(&oc.paths, "opencode").unwrap().unwrap().taken_back, "the note does not say so");
                assert!(staging.is_file() && oc.ids().is_empty() && oc.synced().is_none());
                take_turn(&oc.paths, &oc.settings, "opencode", Some(&TurnAuth::Api)).unwrap();
                opencode::settle();
                assert!(take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(None))).unwrap_err().contains("pill-opencode-grant.json"));
                assert!(oc.ids().is_empty(), "never handed over again: {:?}", oc.ids());
                assert_eq!(held_sign_in(&oc.paths, "opencode", &sign_in_file("opencode").unwrap()), SignedIn::Own);
            });
        });
    }

    /// Nor once that note is let go by hand: its staging file, the hub's
    /// alone, goes before a turn runs, and none runs on the account while it
    /// cannot.
    #[cfg(unix)]
    #[test]
    fn a_note_that_is_gone_never_hands_opencode_its_grant_again() {
        for stuck in [false, true] {
            let oc = OpenCode::new(true);
            assert_eq!(apply(&oc.paths, &oc.settings, &opencode_grant(1, "oc-one")), Ok(true));
            opencode::settle();
            let noted = held_path(&oc.paths, "opencode").unwrap();
            std::fs::write(&noted, "not a note").unwrap();
            apply(&oc.paths, &oc.settings, &revoked(2)).unwrap_err();
            std::fs::remove_file(&noted).unwrap();
            let staging = oc.paths.write_target("opencode", opencode::STAGING).unwrap();
            assert!(staging.is_file() && oc.ids().is_empty() && oc.synced().is_none(), "left there");
            let spawns = oc.spawns().len();
            opencode::sync(&oc.paths, &oc.settings, "opencode", false, true).unwrap();
            assert!(oc.ids().is_empty(), "never handed over again: {:?}", oc.ids());
            if stuck {
                // A folder in its place: no file to take away, for root either.
                std::fs::remove_file(&staging).unwrap();
                std::fs::create_dir(&staging).unwrap();
                for version in 3..5 {
                    assert!(take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(None))).unwrap_err().contains("pill-opencode-grant.json"));
                    take_turn(&oc.paths, &oc.settings, "opencode", Some(&TurnAuth::Api)).unwrap();
                    apply(&oc.paths, &oc.settings, &revoked(version)).unwrap_err();
                }
                opencode::settle();
                std::fs::remove_dir(&staging).unwrap();
            }
            assert_eq!(oc.spawns().len(), spawns, "nothing started for it");
            take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(None))).unwrap();
            assert!(!staging.exists() && oc.ids().is_empty(), "stuck {stuck}: {:?}", oc.ids());
        }
    }

    /// A take-back sent again and again whose note could not be written to
    /// say so starts OpenCode for the first alone, once that cleared its
    /// store; not cleared, each tries until one does.
    #[cfg(unix)]
    #[test]
    fn a_take_back_its_note_could_not_say_starts_opencode_once() {
        use super::proxied_tests::shut;
        for by_turn in [false, true] {
            for cleared_first in [true, false] {
                let oc = OpenCode::new(true);
                assert_eq!(apply(&oc.paths, &oc.settings, &opencode_grant(1, "oc-one")), Ok(true));
                opencode::settle();
                let staging = oc.paths.write_target("opencode", opencode::STAGING).unwrap();
                let take_back = |version| {
                    if by_turn {
                        take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(Some(revoked(version))))).map(drop).unwrap_err()
                    } else {
                        apply(&oc.paths, &oc.settings, &revoked(version)).unwrap_err()
                    }
                };
                shut(staging.parent().unwrap(), 0o500, || {
                    shut(&grants_dir(&oc.paths), 0o500, || {
                        if !cleared_first {
                            oc.say("exit_at_once", "");
                            take_back(2);
                            assert!(oc.synced().is_some() && oc.ids().len() == 1, "still there, and noted");
                            oc.unsay("exit_at_once");
                        }
                        take_back(3);
                        assert!(!read_held(&oc.paths, "opencode").unwrap().unwrap().taken_back, "the note does not say so");
                        assert!(oc.ids().is_empty() && oc.synced().is_none(), "by_turn {by_turn}, cleared_first {cleared_first}");
                        let (spawns, versions) = (oc.spawns().len(), oc.versions());
                        for version in 4..7 {
                            take_back(version);
                        }
                        assert_eq!((oc.spawns().len(), oc.versions()), (spawns, versions), "nothing started again");
                    })
                });
            }
        }
    }

    /// OpenCode's process that read a grant since taken back is ended before
    /// its next turn though the staging file cannot go, once; and a new grant
    /// that cannot be written leaves the old one taken back.
    #[cfg(unix)]
    #[test]
    fn a_warm_opencode_process_is_ended_though_its_staging_file_cannot_go() {
        let oc = OpenCode::new(true);
        apply(&oc.paths, &oc.settings, &opencode_grant(1, "oc-one")).unwrap();
        opencode::settle();
        let chat = format!("chat-{}", uuid::Uuid::new_v4());
        assert!(matches!(ended_for(&oc.paths, &oc.settings, &chat, "opencode", false), Some(SignedIn::Leased { .. })));
        assert_eq!(ended_for(&oc.paths, &oc.settings, &chat, "opencode", false), None, "kept while it is held");
        let staging = oc.paths.write_target("opencode", opencode::STAGING).unwrap();
        super::proxied_tests::shut(staging.parent().unwrap(), 0o500, || {
            apply(&oc.paths, &oc.settings, &revoked(2)).unwrap_err();
            assert!(staging.is_file());
            assert_eq!(ended_for(&oc.paths, &oc.settings, &chat, "opencode", false), Some(SignedIn::Own));
            assert_eq!(ended_for(&oc.paths, &oc.settings, &chat, "opencode", false), None, "ended once");
            apply(&oc.paths, &oc.settings, &opencode_grant(3, "oc-three")).unwrap_err();
            assert!(read_held(&oc.paths, "opencode").unwrap().unwrap().taken_back, "the file there is still the old one");
        });
        forget_started(&chat);
    }

    /// The same where OpenCode's take-back fails too: both are said.
    #[cfg(unix)]
    #[test]
    fn a_turns_take_back_says_all_that_failed() {
        let oc = OpenCode::new(true);
        take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(Some(opencode_grant(1, "oc-one"))))).unwrap();
        // A folder in its place: no file to take away, for root either.
        let staging = oc.paths.write_target("opencode", opencode::STAGING).unwrap();
        std::fs::remove_file(&staging).unwrap();
        std::fs::create_dir(&staging).unwrap();
        oc.say("exit_at_once", "");
        let why = take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(Some(revoked(2))))).unwrap_err();
        assert!(why.contains("pill-opencode-grant.json") && why.contains("OpenCode's server"), "{why}");
        assert_eq!(oc.ids().len(), 1, "noted, to try again: {:?}", oc.synced());
        assert!(oc.synced().is_some());
        // The file still stuck, the store is cleared at the next turn.
        oc.unsay("exit_at_once");
        assert!(take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(Some(revoked(3))))).is_err());
        assert!(oc.ids().is_empty() && oc.synced().is_none());
    }

    /// N2: a credential OpenCode was handed and never had taken back (the
    /// hub's take-back failed there, the grant's own note gone since) is
    /// taken back as the sandbox sleeps, and its note let go: said done.
    #[cfg(unix)]
    #[test]
    fn a_sleep_takes_back_what_opencode_still_holds_from_an_earlier_take_back() {
        let oc = OpenCode::new(true);
        assert_eq!(apply(&oc.paths, &oc.settings, &opencode_grant(1, "oc-left")), Ok(true));
        opencode::settle();
        assert_eq!(oc.ids(), vec!["cred_pill_hub_opencode_go_v1".to_owned()]);
        // The hub's take-back: the grant goes, OpenCode's take-back fails.
        oc.say("exit_at_once", "");
        assert_eq!(apply(&oc.paths, &oc.settings, &revoked(2)), Ok(true));
        assert!(!held_path(&oc.paths, "opencode").unwrap().exists(), "no grant held");
        assert_eq!(oc.ids(), vec!["cred_pill_hub_opencode_go_v1".to_owned()], "still in OpenCode");
        assert!(oc.synced().is_some(), "noted, to take back again");
        oc.unsay("exit_at_once");

        let fenced = fence_sandbox_sleep(&oc.paths, &oc.settings);
        assert_eq!(fenced.outcome, Ok(Vec::new()), "nothing held, and what OpenCode held taken back");
        assert!(oc.ids().is_empty(), "{:?}", oc.ids());
        assert_eq!(oc.synced(), None);
        assert!(oc.spawns().iter().all(|s| !alive(s["pid"].as_i64().unwrap())));
        assert_eq!(apply(&oc.paths, &oc.settings, &opencode_grant(3, "oc-late")), Err(TAKEN_BACK_FOR_SLEEP.to_owned()), "fenced");
        begin_session(&oc.paths);
    }

    /// N2: while OpenCode may still hold what it was handed (its server
    /// fails, or it is gone from the machine with its store left), the
    /// sleep is never said done: it fails saying so, the note is kept, and
    /// the fence holds all the same. Once OpenCode takes it back, the next
    /// sleep's barrier is done.
    #[cfg(unix)]
    #[test]
    fn a_sleep_fails_while_opencode_may_still_hold_what_it_was_handed() {
        let oc = OpenCode::new(true);
        assert_eq!(apply(&oc.paths, &oc.settings, &opencode_grant(1, "oc-held")), Ok(true));
        opencode::settle();
        assert_eq!(oc.ids(), vec!["cred_pill_hub_opencode_go_v1".to_owned()]);

        oc.say("exit_at_once", "");
        let why = fence_sandbox_sleep(&oc.paths, &oc.settings).outcome.expect_err("OpenCode's server failed");
        assert!(why.contains("not taken back from OpenCode"), "{why}");
        assert!(why.contains("still synced in OpenCode: opencode"), "{why}");
        assert!(!why.contains("oc-held"), "no token in what it says: {why}");
        assert!(!held_path(&oc.paths, "opencode").unwrap().exists(), "the grant itself taken back");
        assert!(oc.synced().is_some(), "kept, to take back again");
        assert_eq!(oc.ids(), vec!["cred_pill_hub_opencode_go_v1".to_owned()]);
        assert_eq!(apply(&oc.paths, &oc.settings, &opencode_grant(2, "oc-late")), Err(TAKEN_BACK_FOR_SLEEP.to_owned()), "fenced all the same");
        assert!(oc.spawns().iter().all(|s| !alive(s["pid"].as_i64().unwrap())));

        // OpenCode gone from the machine, its store left: fails too.
        oc.unsay("exit_at_once");
        std::fs::remove_file(oc.dir.join("bin/opencode")).unwrap();
        let why = fence_sandbox_sleep(&oc.paths, &oc.settings).outcome.expect_err("OpenCode is not there to take it back");
        assert!(why.contains("OpenCode isn't installed"), "{why}");
        assert!(why.contains("still synced in OpenCode: opencode"), "{why}");
        assert!(oc.synced().is_some());

        // Back: the next sleep's barrier takes it back, and is done.
        oc.install();
        assert_eq!(fence_sandbox_sleep(&oc.paths, &oc.settings).outcome, Ok(Vec::new()));
        assert!(oc.ids().is_empty(), "{:?}", oc.ids());
        assert_eq!(oc.synced(), None);
        assert!(oc.spawns().iter().all(|s| !alive(s["pid"].as_i64().unwrap())));
        begin_session(&oc.paths);
    }

    /// Step 4 P2-2: a hand-over that fails once OpenCode holds the
    /// credential (here, the list after it) leaves a pending note, so the
    /// hub's take-back that fails too keeps it, and the sandbox's sleep
    /// fails while OpenCode may still hold it, rather than say nothing was
    /// ever handed over. Once OpenCode answers again, the next sleep takes
    /// it back.
    #[cfg(unix)]
    #[test]
    fn a_hand_over_that_fails_once_sent_is_never_taken_as_nothing_handed() {
        let oc = OpenCode::new(true);
        oc.failing_lists();
        assert_eq!(apply(&oc.paths, &oc.settings, &opencode_grant(1, "oc-listless")), Ok(true));
        opencode::settle();
        assert_eq!(oc.ids(), vec!["cred_pill_hub_opencode_go_v1".to_owned()], "OpenCode holds it");
        assert!(oc.requests().contains(&"GET /api/credential 500".to_owned()), "{:?}", oc.requests());
        let pending = oc.synced().expect("noted before it was sent");
        assert_eq!(pending["digest"], "", "pending: handed over again at the next try");

        // The hub takes it back; OpenCode's take-back fails: the note stays.
        assert_eq!(apply(&oc.paths, &oc.settings, &revoked(2)), Ok(true));
        assert_eq!(oc.ids(), vec!["cred_pill_hub_opencode_go_v1".to_owned()]);
        assert!(oc.synced().is_some(), "kept, to take back again");

        let why = fence_sandbox_sleep(&oc.paths, &oc.settings).outcome.expect_err("OpenCode may still hold it");
        assert!(why.contains("still synced in OpenCode: opencode"), "{why}");
        assert!(!why.contains("oc-listless"), "no token in what it says: {why}");
        assert_eq!(oc.ids(), vec!["cred_pill_hub_opencode_go_v1".to_owned()]);

        oc.unsay("fail_list");
        assert_eq!(fence_sandbox_sleep(&oc.paths, &oc.settings).outcome, Ok(Vec::new()));
        assert!(oc.ids().is_empty(), "{:?}", oc.ids());
        assert_eq!(oc.synced(), None);
        assert!(oc.spawns().iter().all(|s| !alive(s["pid"].as_i64().unwrap())));
        begin_session(&oc.paths);
    }

    /// Step 4 P2-2: a take-back that fails with nothing noted (a grant held
    /// whose hand-over's note was lost) is noted then, so the sleep tries
    /// again and fails while it cannot.
    #[cfg(unix)]
    #[test]
    fn a_take_back_that_fails_with_nothing_noted_is_noted_to_try_again() {
        let oc = OpenCode::new(true);
        assert_eq!(apply(&oc.paths, &oc.settings, &opencode_grant(1, "oc-unnoted")), Ok(true));
        opencode::settle();
        assert_eq!(oc.ids(), vec!["cred_pill_hub_opencode_go_v1".to_owned()]);
        std::fs::remove_file(grants_dir(&oc.paths).join("opencode-synced/opencode.json")).unwrap();
        oc.failing_lists();
        assert_eq!(apply(&oc.paths, &oc.settings, &revoked(2)), Ok(true));
        assert_eq!(oc.synced(), Some(json!({ "id": "", "digest": "" })), "noted, to take back again");
        assert!(fence_sandbox_sleep(&oc.paths, &oc.settings).outcome.expect_err("not taken back").contains("still synced in OpenCode"));
        oc.unsay("fail_list");
        assert_eq!(fence_sandbox_sleep(&oc.paths, &oc.settings).outcome, Ok(Vec::new()));
        assert!(oc.ids().is_empty(), "{:?}", oc.ids());
        assert_eq!(oc.synced(), None);
        begin_session(&oc.paths);
    }

    /// The accepted N2 deviation: OpenCode's store is there, but no
    /// OpenCode 2 can be started (none installed, or 1.x) and nothing is
    /// noted as handed to it, so nothing can have been: the sleep takes the
    /// held grant back and is done, rather than fail at every sleep.
    #[test]
    fn a_sleep_with_no_opencode_2_and_nothing_handed_over_is_done() {
        // The 1.x installed is the stand-in, a script: Unix alone runs it.
        let cases: &[bool] = if cfg!(unix) { &[false, true] } else { &[false] };
        for &one_x in cases {
            let oc = OpenCode::new(one_x);
            if one_x {
                oc.say("version", "1.18.21");
            }
            std::fs::create_dir_all(oc.home().join("xdg/data/opencode")).unwrap();
            assert_eq!(apply(&oc.paths, &oc.settings, &opencode_grant(1, "oc-never-handed")), Ok(true));
            opencode::settle();
            assert!(held_path(&oc.paths, "opencode").unwrap().exists(), "held");
            assert_eq!(oc.synced(), None, "never handed over");
            assert_eq!(fence_sandbox_sleep(&oc.paths, &oc.settings).outcome, Ok(vec!["opencode".to_owned()]), "1.x: {one_x}");
            assert!(!held_path(&oc.paths, "opencode").unwrap().exists());
            assert!(!oc.paths.write_target("opencode", opencode::STAGING).unwrap().exists(), "its staging file taken back");
            assert!(oc.spawns().is_empty(), "no OpenCode started: {:?}", oc.spawns());
            begin_session(&oc.paths);
        }
    }

    /// Review 1 P1-3: OpenCode 1's server passes what it does not know on
    /// to opencode.ai, so only an OpenCode that says it is 2.x is started,
    /// and only a server that answers `/api/info` as 2.x (a version in
    /// JSON) is sent anything: never a page, never 1.x.
    #[cfg(unix)]
    #[test]
    fn only_opencode_2_is_ever_handed_a_grant() {
        let oc = OpenCode::new(true);
        oc.say("version", "1.18.21");
        let why = take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(Some(opencode_grant(1, "oc-v1"))))).unwrap_err();
        assert!(why.contains("OpenCode 2.x is required") && why.contains("1.18.21"), "{why}");
        assert!(!why.contains("oc-v1"));
        // From the hub, in the background: kept, as if not installed.
        assert_eq!(apply(&oc.paths, &oc.settings, &opencode_grant(2, "oc-v1")), Ok(true));
        opencode::settle();
        assert!(oc.spawns().is_empty(), "OpenCode 1 is never started: {:?}", oc.spawns());
        assert!(oc.requests().is_empty());
        assert_eq!(oc.synced(), None);
        // 2.x by `--version`, but its server answers with a page, or as 1.x.
        oc.say("version", "2.0.22");
        for info in ["html", "v1"] {
            oc.say("info", info);
            let why = take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(None))).unwrap_err();
            assert!(why.contains("nothing was sent to it"), "{info}: {why}");
        }
        assert!(!oc.requests().iter().any(|r| r.starts_with("POST")), "{:?}", oc.requests());
        assert_eq!(oc.spawns().len(), 2, "never tried again: it would answer the same");
        assert!(oc.spawns().iter().all(|s| !alive(s["pid"].as_i64().unwrap())));
        assert_eq!(oc.synced(), None);
        // As 2.x: handed over.
        oc.unsay("info");
        take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(None))).unwrap();
        assert_eq!(oc.ids(), vec!["cred_pill_hub_opencode_go_v2".to_owned()]);
    }

    /// Review 1 P2-1: OpenCode's server keeps the credential it read, so a
    /// thread's warm one is ended for a new token (or a grant taken back)
    /// when idle, kept when busy (its subagents live in it), and never for
    /// the same token again.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_opencode_server_started_on_another_token_is_ended_unless_busy() {
        let oc = OpenCode::new(true);
        let chat = format!("chat-{}", uuid::Uuid::new_v4());
        let turn = |grant: Option<HarnessGrant>| take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(grant))).unwrap();
        turn(Some(opencode_grant(1, "oc-tok-1")));
        let first = ended_for(&oc.paths, &oc.settings, &chat, "opencode", false).expect("the first turn on a grant reads it");
        assert!(matches!(&first, SignedIn::Leased { account, .. } if account == "OpenCode Go"), "{first:?}");
        // The same token again, at the same version or a later one: kept.
        turn(None);
        assert_eq!(ended_for(&oc.paths, &oc.settings, &chat, "opencode", false), None);
        turn(Some(opencode_grant(2, "oc-tok-1")));
        assert_eq!(ended_for(&oc.paths, &oc.settings, &chat, "opencode", false), None, "same token, another version");
        // A new token: busy, kept and still noted on the old one; idle, ended.
        turn(Some(opencode_grant(3, "oc-tok-2")));
        assert!(matches!(stale_process(&oc.paths, &oc.settings, &chat, "opencode", RunAuth::Account, || true), Stale::Busy(SignedIn::Leased { .. })));
        assert_eq!(started_as(&chat), Some(first.clone()));
        let parked = restart_parked(&oc.paths, &oc.settings, &chat, "opencode", RunAuth::Account, || true, || false, || std::future::ready(Ok(true))).await;
        assert_eq!(parked, Parked::Ended(true));
        let renewed = started_as(&chat).expect("noted");
        assert_ne!(renewed, first);
        // Taken back: ended, onto the node's own sign-in.
        turn(Some(revoked(4)));
        assert_eq!(ended_for(&oc.paths, &oc.settings, &chat, "opencode", false), Some(SignedIn::Own));
        forget_started(&chat);
    }

    /// Review 1 P2-2: a turn's hand-over that fails in a way that may go
    /// otherwise (its server ended as it started, a 5xx) is tried once
    /// more, on a server of its own.
    #[cfg(unix)]
    #[test]
    fn a_turns_hand_over_is_tried_once_more() {
        let oc = OpenCode::new(true);
        oc.say("exit_once", "");
        take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(Some(opencode_grant(1, "oc-retry"))))).unwrap();
        assert_eq!(oc.ids(), vec!["cred_pill_hub_opencode_go_v1".to_owned()]);
        assert_eq!(oc.spawns().len(), 2);
        oc.say("fail_post_once", "");
        take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(Some(opencode_grant(2, "oc-retry-2"))))).unwrap();
        assert_eq!(oc.ids(), vec!["cred_pill_hub_opencode_go_v2".to_owned()]);
        assert_eq!(oc.spawns().len(), 4);
        assert!(oc.spawns().iter().all(|s| !alive(s["pid"].as_i64().unwrap())));
    }

    /// Review 1 P2-3: a server that never answers is ended and waited on
    /// once its time is up; one that ignores SIGTERM too is killed.
    #[cfg(unix)]
    #[test]
    fn a_server_that_never_answers_is_ended_and_one_that_ignores_sigterm_is_killed() {
        let oc = OpenCode::new(true);
        oc.say("never_ready", "");
        let turn = || opencode::with_timeouts(Duration::from_millis(800), Duration::from_millis(400), oc.started_again(), || take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(Some(opencode_grant(1, "oc-slow"))))));
        let why = turn().unwrap_err();
        assert!(why.contains("did not answer within"), "{why}");
        assert_eq!(oc.spawns().len(), 1, "its time up is not tried again");
        assert!(!alive(oc.spawns()[0]["pid"].as_i64().unwrap()), "ended and waited on");
        oc.say("ignore_term", "");
        let started = std::time::Instant::now();
        let why = turn().unwrap_err();
        assert!(why.contains("did not answer within"), "{why}");
        assert!(started.elapsed() >= Duration::from_millis(1200), "SIGTERM was waited out before SIGKILL: {:?}", started.elapsed());
        assert_eq!(oc.spawns().len(), 2);
        assert!(oc.spawns().iter().all(|s| !alive(s["pid"].as_i64().unwrap())), "killed and waited on");
        assert_eq!(oc.synced(), None);
    }

    /// Nothing, its password included, is sent to a server that has not said
    /// which port it listens on: whatever answers there may be another's.
    #[cfg(unix)]
    #[test]
    fn a_server_that_never_says_its_port_is_sent_nothing() {
        let oc = OpenCode::new(true);
        oc.say("never_says", "");
        let why = opencode::with_timeouts(Duration::from_millis(800), Duration::from_millis(400), oc.started_again(), || take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(Some(opencode_grant(1, "oc-unsaid")))))).unwrap_err();
        assert!(why.contains("did not answer within") && why.contains("has not said which port"), "{why}");
        assert_eq!(oc.spawns().len(), 1);
        assert_eq!(oc.requests(), Vec::<String>::new());
        assert!(oc.ids().is_empty(), "{:?}", oc.ids());
        assert_eq!(oc.synced(), None);
        // Once it says it: handed over.
        oc.unsay("never_says");
        take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(None))).unwrap();
        assert_eq!(oc.ids(), vec!["cred_pill_hub_opencode_go_v1".to_owned()]);
    }

    /// A server that ended once it was ready is sent nothing more, its port
    /// another process's by then: the sign-in goes to the next one started.
    #[cfg(unix)]
    #[test]
    fn a_server_that_ended_once_ready_is_sent_nothing_more() {
        let oc = OpenCode::new(true);
        oc.say("replaced_once", "");
        take_turn(&oc.paths, &oc.settings, "opencode", Some(&on_account(Some(opencode_grant(1, "oc-replaced"))))).unwrap();
        assert_eq!(oc.spawns().len(), 2);
        assert_eq!(oc.requests(), ["GET /api/info 200", "GET /api/info 200", "POST /api/credential 200", "GET /api/credential 200"]);
        assert_eq!(oc.ids(), vec!["cred_pill_hub_opencode_go_v1".to_owned()]);
    }

    /// The port is read from whole lines alone, however they arrive.
    #[test]
    fn opencodes_port_is_read_from_whole_lines_alone() {
        use std::io::Read;

        /// Gives a byte at a time, as a pipe may.
        struct Slow<'a>(&'a [u8]);
        impl Read for Slow<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let n = self.0.len().min(buf.len()).min(1);
                buf[..n].copy_from_slice(&self.0[..n]);
                self.0 = &self.0[n..];
                Ok(n)
            }
        }
        let read = |text: &str| {
            let (whole, slow) = (std::sync::OnceLock::new(), std::sync::OnceLock::new());
            opencode::read_port(text.as_bytes(), &whole);
            opencode::read_port(Slow(text.as_bytes()), &slow);
            assert_eq!(whole.get(), slow.get(), "the same however it arrives: {text}");
            whole.get().copied()
        };
        let said = "server listening on http://127.0.0.1:42695";
        assert_eq!(read(&format!("starting\n{said}\nmore\n")), Some(42695));
        assert_eq!(read(&format!("{said}\r\n")), Some(42695));
        assert_eq!(read(&format!("{said}\nserver listening on http://127.0.0.1:4096\n")), Some(42695), "the first one said");
        // Cut short by its end: the port may be too.
        assert_eq!(read(said), None);
        assert_eq!(read(&format!("starting\n{said}")), None);
        // Cut short by the most read of a line (4096 bytes), inside the port:
        // never `42`, and the lines after it are still read.
        let long = format!("{}{said}", " ".repeat(4096 - (said.len() - 3)));
        assert!(long[..4096].ends_with("127.0.0.1:42"));
        assert_eq!(read(&format!("{long}\n")), None);
        assert_eq!(read(&format!("{long}\nserver listening on http://127.0.0.1:4096\n")), Some(4096));
        // Another address than the loopback one it was told to listen on.
        assert_eq!(read("server listening on http://0.0.0.0:42695\nserver listening on http://192.168.1.4:42695\n"), None);
    }

    #[test]
    fn opencodes_port_is_read_from_the_line_it_prints_as_it_listens() {
        // As 2.0.11, 2.0.22 and 2.7.0 print it, and as 1.x did.
        assert_eq!(opencode::port_said("server listening on http://127.0.0.1:42695\n"), Some(42695));
        assert_eq!(opencode::port_said("opencode server listening on http://127.0.0.1:4096/\r\n"), Some(4096));
        for line in [
            "",
            "http://127.0.0.1:4096",
            "server listening on http://127.0.0.1",
            "server listening on http://127.0.0.1:0",
            "server listening on http://127.0.0.1:70000",
            "server listening on http://0.0.0.0:4096",
            "server listening on http://192.168.1.4:4096",
            "server listening on http://127.0.0.1:4096.example.com",
        ] {
            assert_eq!(opencode::port_said(line), None, "{line}");
        }
    }
}

/// Antigravity's leases served by its Cloud Code proxy
/// ([`antigravity_ccpa_proxy`]).
#[cfg(test)]
mod proxied_tests {
    use super::*;
    use pill_proto::wire::GrantFile;
    use serde_json::json;

    /// The expiry the hub's leases are written with here.
    const EXPIRY: &str = "2026-12-20T18:00:00Z";
    /// When it is, in Unix ms.
    const EXPIRY_MS: i64 = 1_797_789_600_000;

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch() -> (Scratch, Paths) {
        let dir = std::env::temp_dir().join(format!("pill-node-grants-proxied-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let paths = Paths::with_home(&dir, PathBuf::new());
        (Scratch(dir), paths)
    }

    /// The node folder's proxy, running on a runtime of its own until
    /// dropped (the guard first).
    struct Proxied {
        _guard: antigravity_ccpa_proxy::ProxyGuard,
        _runtime: tokio::runtime::Runtime,
    }

    fn proxied(paths: &Paths) -> Proxied {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let guard = runtime.block_on(antigravity_ccpa_proxy::start(paths)).unwrap();
        Proxied { _guard: guard, _runtime: runtime }
    }

    /// [`proxied`], sending every call on to a Cloud Code of the test's own,
    /// which answers `200` and hands the test the `Authorization` it got.
    fn proxied_to_upstream(paths: &Paths) -> (Proxied, std::sync::mpsc::Receiver<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let upstream = runtime.block_on(async move {
            let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await.unwrap();
            let addr = listener.local_addr().unwrap();
            tokio::spawn(async move {
                while let Ok((mut stream, _)) = listener.accept().await {
                    let tx = tx.clone();
                    tokio::spawn(async move {
                        let mut got = Vec::new();
                        let mut buf = [0u8; 4096];
                        // The head, then as much body as it says.
                        loop {
                            let Ok(n) = stream.read(&mut buf).await else { return };
                            if n == 0 {
                                return;
                            }
                            got.extend_from_slice(&buf[..n]);
                            let text = String::from_utf8_lossy(&got).into_owned();
                            if let Some(end) = text.find("\r\n\r\n") {
                                let length = text[..end].lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                                if got.len() >= end + 4 + length {
                                    let bearer = text[..end].lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case("authorization")).map(|(_, v)| v.trim().to_owned()));
                                    let _ = tx.send(bearer.unwrap_or_default());
                                    break;
                                }
                            }
                        }
                        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").await;
                        let _ = stream.shutdown().await;
                    });
                }
            });
            addr
        });
        let config = antigravity_ccpa_proxy::Config { fixed_upstream: Some(format!("http://{upstream}")), direct: true, ..antigravity_ccpa_proxy::Config::default() };
        let guard = runtime.block_on(antigravity_ccpa_proxy::start_with_config(paths, config)).unwrap();
        (Proxied { _guard: guard, _runtime: runtime }, rx)
    }

    /// A call through the folder's proxy with `bearer`, as a run's process
    /// sends it; its status.
    fn call_through(proxy: &Proxied, paths: &Paths, bearer: &str) -> u16 {
        let url = format!("{}/v1internal:generateContent", antigravity_ccpa_proxy::base_url(paths).unwrap());
        let bearer = bearer.to_owned();
        proxy._runtime.block_on(async move {
            let client = reqwest::Client::builder().no_proxy().build().unwrap();
            client.post(url).bearer_auth(bearer).header("content-type", "application/json").body("{}").send().await.unwrap().status().as_u16()
        })
    }

    /// An account of a test's own: what the proxy notes of one account is
    /// never another test's.
    fn account() -> String {
        format!("pill-router:ag-{}", uuid::Uuid::new_v4())
    }

    fn chat() -> String {
        format!("chat-{}", uuid::Uuid::new_v4())
    }

    /// The token body of a lease, as the hub's grant broker writes it.
    fn lease_body(token: &str) -> Value {
        json!({
            "token": token,
            "access_token": token,
            "token_type": "Bearer",
            "token_uri": "https://oauth2.googleapis.com/token",
            "refresh_token": "",
            "client_id": "",
            "client_secret": "",
            "expiry": EXPIRY,
            "scopes": ["https://www.googleapis.com/auth/cloud-platform"],
            "project_id": "proj-1",
        })
    }

    fn lease(version: u64, account: &str, token: &str, expires_at: Option<i64>) -> HarnessGrant {
        HarnessGrant {
            harness: "antigravity".into(),
            account: account.into(),
            version,
            expires_at,
            files: vec![GrantFile { path: format!("{{home}}/{ANTIGRAVITY_SIGN_IN}"), write: GrantWrite::Whole { body: format!("{:#}\n", lease_body(token)) } }],
            revoked: false,
        }
    }

    fn renewable(version: u64, account: &str, token: &str) -> HarnessGrant {
        let body = json!({ "token": token, "refresh_token": "1//refresh", "client_id": "id", "client_secret": "secret", "expiry": EXPIRY });
        HarnessGrant { files: vec![GrantFile { path: format!("{{home}}/{ANTIGRAVITY_SIGN_IN}"), write: GrantWrite::Whole { body: format!("{body:#}\n") } }], ..lease(version, account, token, None) }
    }

    fn taken_back(account: &str) -> HarnessGrant {
        HarnessGrant { revoked: true, files: Vec::new(), ..lease(0, account, "", None) }
    }

    fn sign_in(paths: &Paths) -> PathBuf {
        paths.harness_home("antigravity").unwrap().join(ANTIGRAVITY_SIGN_IN)
    }

    fn token_on_disk(paths: &Paths) -> Value {
        serde_json::from_str(&std::fs::read_to_string(sign_in(paths)).unwrap()).unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn the_expiry_is_the_one_key_changed_of_a_lease_its_proxy_serves() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let _proxy = proxied(&paths);
        let ag = account();
        assert_eq!(apply(&paths, &settings, &lease(7, &ag, "ya29.one", Some(EXPIRY_MS))), Ok(true));
        let mut expected = lease_body("ya29.one");
        expected["expiry"] = json!(antigravity_ccpa_proxy::SENTINEL_EXPIRY);
        assert_eq!(token_on_disk(&paths), expected, "only the expiry is changed: no refresh token, nor anything else");
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(sign_in(&paths)).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert_eq!(read_held(&paths, "antigravity").unwrap().unwrap().expires_at, Some(EXPIRY_MS));
        assert!(holds_leased_grant(&paths, "antigravity"), "a lease all the same");
        assert_eq!(antigravity_ccpa_proxy::lease_of(&paths), Some((ag.clone(), digest_of("ya29.one"), EXPIRY_MS, 7)));
        // The same grant again: nothing written.
        assert_eq!(apply(&paths, &settings, &lease(7, &ag, "ya29.one", Some(EXPIRY_MS))), Ok(false));
        // Its process is bound to it, on the proxy.
        let chat = chat();
        let grant = bind_run_grant(&paths, &settings, &chat, "antigravity", RunAuth::Account, JournalAt::default()).expect("a lease");
        assert_eq!((grant.account.as_str(), grant.token_digest.as_str()), (ag.as_str(), digest_of("ya29.one").as_str()));
        assert_eq!(active_turn_grant(&chat), Some(grant));
        assert_eq!(started_as(&chat), Some(SignedIn::Leased { account: ag.clone(), token: digest_of("ya29.one"), proxied: true }));
        // With no expiry of the grant's own, its body's is the real one.
        assert_eq!(apply(&paths, &settings, &lease(8, &ag, "ya29.two", None)), Ok(true));
        assert_eq!(read_held(&paths, "antigravity").unwrap().unwrap().expires_at, crate::past::rfc3339(EXPIRY));
        assert_eq!(crate::past::rfc3339(EXPIRY), Some(EXPIRY_MS));
        assert_eq!(token_on_disk(&paths)["expiry"], antigravity_ccpa_proxy::SENTINEL_EXPIRY);
        forget_started(&chat);
    }

    /// An hour from now: a lease the proxy keeps draining once rotated out.
    fn lasting() -> i64 {
        crate::node::now_ms() + 3_600_000
    }

    /// Renewed on the same account: the process is kept, said on the new
    /// token, while it starts too. Rotated to another account: ended before
    /// its next turn (kept while busy); meanwhile the proxy drains the first
    /// account's tokens on its own lease, never as the lease leased now, and
    /// a take-back lets them go too.
    #[test]
    fn a_renewal_keeps_the_process_and_a_rotation_ends_it() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let _proxy = proxied(&paths);
        let (ag1, ag2) = (account(), account());
        let chat = chat();
        take_turn(&paths, &settings, "antigravity", Some(&TurnAuth::Account { grant: Some(lease(1, &ag1, "tok-1", Some(EXPIRY_MS))) })).unwrap();
        bind_run_grant(&paths, &settings, &chat, "antigravity", RunAuth::Account, JournalAt::default()).expect("a lease");

        // Renewed while it starts: noted on the newer token, still starting.
        let written = take_turn_reporting_drift(&paths, &settings, "antigravity", Some(&TurnAuth::Account { grant: Some(lease(2, &ag1, "tok-2", Some(EXPIRY_MS + 1))) }));
        assert_eq!(written.outcome, Ok(RunAuth::Account));
        assert!(written.drifted.is_empty(), "never drifted for a renewal its proxy serves: {:?}", written.drifted);
        assert!(is_starting(&chat));
        assert_eq!(started_as(&chat), Some(SignedIn::Leased { account: ag1.clone(), token: digest_of("tok-2"), proxied: true }));
        assert!(settle_run_grant(&chat, JournalAt { era: 0, seq: 1 }));

        // Renewed again once it runs: kept, its turns said on the newest.
        apply(&paths, &settings, &lease(3, &ag1, "tok-3", Some(lasting()))).unwrap();
        assert_eq!(stale_process(&paths, &settings, &chat, "antigravity", RunAuth::Account, || panic!("nothing to end")), Stale::Kept);
        assert_eq!(active_turn_grant(&chat).map(|grant| grant.token_digest), Some(digest_of("tok-3")));
        assert!(antigravity_ccpa_proxy::accepts(&paths, "tok-1") && antigravity_ccpa_proxy::accepts(&paths, "tok-3"));

        // Rotated: the first account's tokens drain on its own lease, never
        // the lease's now; the process is noted on what it ran on, and ended.
        apply(&paths, &settings, &lease(4, &ag2, "tok-b", Some(lasting()))).unwrap();
        assert!(!antigravity_ccpa_proxy::accepts(&paths, "tok-1") && !antigravity_ccpa_proxy::accepts(&paths, "tok-3"));
        assert!(antigravity_ccpa_proxy::accepts_draining(&paths, "tok-1") && antigravity_ccpa_proxy::accepts_draining(&paths, "tok-3"));
        assert!(antigravity_ccpa_proxy::accepts(&paths, "tok-b") && !antigravity_ccpa_proxy::accepts_draining(&paths, "tok-b"));
        assert_eq!(started_as(&chat), Some(SignedIn::Leased { account: ag1.clone(), token: digest_of("tok-3"), proxied: false }));
        assert_eq!(active_turn_grant(&chat).map(|grant| (grant.account, grant.token_digest)), Some((ag1.clone(), digest_of("tok-3"))));
        assert!(matches!(stale_process(&paths, &settings, &chat, "antigravity", RunAuth::Account, || true), Stale::Busy(SignedIn::Leased { account, .. }) if account == ag2));
        assert!(matches!(stale_process(&paths, &settings, &chat, "antigravity", RunAuth::Account, || false), Stale::End(SignedIn::Leased { account, proxied: true, .. }) if account == ag2));

        // Taken back: the draining account goes with the lease.
        assert_eq!(apply(&paths, &settings, &taken_back(&ag2)), Ok(true));
        assert!(!antigravity_ccpa_proxy::accepts_draining(&paths, "tok-1") && !antigravity_ccpa_proxy::accepts_draining(&paths, "tok-3"));
        assert!(antigravity_ccpa_proxy::lease_of(&paths).is_none());
        forget_started(&chat);
    }

    /// A process started on a proxied lease of `account` whose turns run:
    /// bound, and no longer starting.
    fn running_on(paths: &Paths, settings: &Settings, account: &str, token: &str, version: u64) -> String {
        running_on_until(paths, settings, account, token, version, EXPIRY_MS)
    }

    /// [`running_on`], its lease lapsing at `expires_at_ms`.
    fn running_on_until(paths: &Paths, settings: &Settings, account: &str, token: &str, version: u64, expires_at_ms: i64) -> String {
        let chat = chat();
        apply(paths, settings, &lease(version, account, token, Some(expires_at_ms))).unwrap();
        bind_run_grant(paths, settings, &chat, "antigravity", RunAuth::Account, JournalAt::default()).expect("a lease");
        assert!(settle_run_grant(&chat, JournalAt { era: 0, seq: 1 }));
        assert_eq!(started_as(&chat), Some(SignedIn::Leased { account: account.to_owned(), token: digest_of(token), proxied: true }));
        chat
    }

    /// The process is noted on what it started on, no longer served by the
    /// proxy: its turns are said on that token, and it is ended before its
    /// next one (kept while busy).
    fn ended_on_its_first_token(paths: &Paths, settings: &Settings, chat: &str, account: &str, first: &str) {
        assert_eq!(started_as(chat), Some(SignedIn::Leased { account: account.to_owned(), token: digest_of(first), proxied: false }));
        assert_eq!(active_turn_grant(chat).map(|grant| (grant.account, grant.token_digest)), Some((account.to_owned(), digest_of(first))), "never a later token's");
        assert!(matches!(stale_process(paths, settings, chat, "antigravity", RunAuth::Account, || true), Stale::Busy(SignedIn::Leased { proxied: true, .. })));
        assert!(matches!(stale_process(paths, settings, chat, "antigravity", RunAuth::Account, || false), Stale::End(SignedIn::Leased { account: ref now, proxied: true, .. }) if now == account));
    }

    /// P1-1: A, then B, then A again (a new token, or the very same one): the
    /// proxy moved A's tokens to a draining lease at B, never into A's next,
    /// so a process started on A's first finishes on it, is never kept as
    /// served on A's next, nor said on it.
    #[test]
    fn an_account_that_comes_back_after_a_rotation_ends_the_process_of_its_first_lease() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let _proxy = proxied(&paths);
        let (a, b) = (account(), account());
        let chat = running_on_until(&paths, &settings, &a, "a-t1", 1, lasting());
        apply(&paths, &settings, &lease(2, &b, "b-t2", Some(lasting()))).unwrap();
        assert_eq!(started_as(&chat), Some(SignedIn::Leased { account: a.clone(), token: digest_of("a-t1"), proxied: false }), "demoted at the rotation");
        apply(&paths, &settings, &lease(3, &a, "a-t3", Some(lasting()))).unwrap();
        assert!(!antigravity_ccpa_proxy::accepts(&paths, "a-t1"), "the lease of A now never takes the first token");
        assert!(antigravity_ccpa_proxy::accepts_draining(&paths, "a-t1"), "the first token drains on its own lease");
        ended_on_its_first_token(&paths, &settings, &chat, &a, "a-t1");
        forget_started(&chat);

        // A sandbox put to sleep lets the draining lease go with the lease.
        assert_eq!(fence_sandbox_sleep(&paths, &settings).outcome, Ok(vec!["antigravity".to_owned()]));
        assert!(!antigravity_ccpa_proxy::accepts_draining(&paths, "a-t1") && !antigravity_ccpa_proxy::accepts_draining(&paths, "b-t2"));
        assert!(antigravity_ccpa_proxy::lease_of(&paths).is_none());
        begin_session(&paths);

        // The very same token back: ended all the same.
        let (a, b) = (account(), account());
        let chat = running_on(&paths, &settings, &a, "a-same", 4);
        apply(&paths, &settings, &lease(5, &b, "b-other", Some(EXPIRY_MS))).unwrap();
        apply(&paths, &settings, &lease(6, &a, "a-same", Some(EXPIRY_MS))).unwrap();
        ended_on_its_first_token(&paths, &settings, &chat, &a, "a-same");
        forget_started(&chat);
    }

    /// P2-1(a): a call of an older stint of A, draining on that stint's newest
    /// token, never notes a refresh: a process started on A's lease now keeps
    /// what it started on, never moved back onto the draining token.
    #[test]
    fn a_draining_call_never_moves_a_process_of_the_lease_now() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let (proxy, upstream) = proxied_to_upstream(&paths);
        let (a, b) = (account(), account());
        let p = running_on_until(&paths, &settings, &a, "a-t1", 1, lasting());
        apply(&paths, &settings, &lease(2, &a, "a-t2", Some(lasting()))).unwrap();
        apply(&paths, &settings, &lease(3, &b, "b-t3", Some(lasting()))).unwrap();
        let q = running_on_until(&paths, &settings, &a, "a-t4", 4, lasting());

        // P's call, on A's first stint: sent on with that stint's newest token.
        assert_eq!(call_through(&proxy, &paths, "a-t1"), 200);
        assert_eq!(upstream.recv_timeout(std::time::Duration::from_secs(5)).unwrap(), "Bearer a-t2");
        assert_eq!(started_as(&q), Some(SignedIn::Leased { account: a.clone(), token: digest_of("a-t4"), proxied: true }), "never moved onto the draining token");
        assert_eq!(active_turn_grant(&q).map(|grant| (grant.account, grant.token_digest)), Some((a.clone(), digest_of("a-t4"))));
        assert_eq!(started_as(&p), Some(SignedIn::Leased { account: a.clone(), token: digest_of("a-t2"), proxied: false }), "P noted on what it ran on, demoted at the rotation");

        // Q's own call, on the lease now: served with its token, kept on it.
        assert_eq!(call_through(&proxy, &paths, "a-t4"), 200);
        assert_eq!(upstream.recv_timeout(std::time::Duration::from_secs(5)).unwrap(), "Bearer a-t4");
        assert_eq!(started_as(&q), Some(SignedIn::Leased { account: a.clone(), token: digest_of("a-t4"), proxied: true }));
        forget_started(&p);
        forget_started(&q);
    }

    /// P1-1: A taken back (or the sandbox put to sleep), then A again: the
    /// process started on A's first token is ended, never said on the next.
    #[test]
    fn an_account_that_comes_back_after_a_take_back_or_a_sleep_ends_the_process_of_its_first_lease() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let _proxy = proxied(&paths);
        let a = account();
        let chat = running_on(&paths, &settings, &a, "a-t1", 1);
        assert_eq!(apply(&paths, &settings, &taken_back(&a)), Ok(true));
        apply(&paths, &settings, &lease(3, &a, "a-t3", Some(EXPIRY_MS))).unwrap();
        ended_on_its_first_token(&paths, &settings, &chat, &a, "a-t1");
        forget_started(&chat);

        let a = account();
        let chat = running_on(&paths, &settings, &a, "a-s1", 4);
        assert_eq!(fence_sandbox_sleep(&paths, &settings).outcome, Ok(vec!["antigravity".to_owned()]));
        begin_session(&paths);
        apply(&paths, &settings, &lease(5, &a, "a-s2", Some(EXPIRY_MS))).unwrap();
        ended_on_its_first_token(&paths, &settings, &chat, &a, "a-s1");
        forget_started(&chat);

        // A sign-in the proxy does not serve written over A's lease.
        let a = account();
        let chat = running_on(&paths, &settings, &a, "a-r1", 6);
        apply(&paths, &settings, &renewable(7, "Antigravity", "ya29.hub")).unwrap();
        assert_eq!(started_as(&chat), Some(SignedIn::Leased { account: a.clone(), token: digest_of("a-r1"), proxied: false }));
        forget_started(&chat);
    }

    #[test]
    fn only_two_proxied_leases_of_one_account_keep_a_process() {
        let leased = |account: &str, token: &str, proxied: bool| SignedIn::Leased { account: account.into(), token: token.into(), proxied };
        let a1 = leased("pill-router:ag-1", "d1", true);
        assert_eq!(restart_for(Some(&a1), &leased("pill-router:ag-1", "d2", true)), None, "renewed, proxied");
        assert!(restart_for(Some(&a1), &leased("pill-router:ag-2", "d2", true)).is_some(), "rotated");
        assert!(restart_for(Some(&a1), &leased("pill-router:ag-1", "d2", false)).is_some(), "no longer proxied");
        assert!(restart_for(Some(&leased("pill-router:ag-1", "d1", false)), &leased("pill-router:ag-1", "d2", true)).is_some(), "not proxied as it started");
        assert!(restart_for(Some(&leased("pill-router:ag-1", "d1", false)), &leased("pill-router:ag-1", "d1", true)).is_some(), "demoted, its very token back");
        assert!(restart_for(Some(&a1), &SignedIn::Own).is_some(), "taken back");
        assert!(restart_for(Some(&SignedIn::Unknown), &a1).is_some(), "drifted");
        assert!(restart_for(None, &a1).is_some(), "nothing noted");
    }

    /// Copies of a sign-in left as files of their own in a mode's home and
    /// a thread's own home: `acp_token.json` and half-written ones.
    fn plant_copies(paths: &Paths) -> Vec<PathBuf> {
        let home = paths.harness_home("antigravity").unwrap();
        let account = home.join(".modes/account/.gemini/antigravity-acp");
        let overlay = paths.data.join("threads/thr_a/.pill-overlays/gemini-home/antigravity-acp");
        let mut copies = Vec::new();
        for dir in [&account, &overlay] {
            std::fs::create_dir_all(dir).unwrap();
            for name in ["acp_token.json", "acp_token.json.k3x9.tmp", ".acp_token.json.pill-link"] {
                let _ = std::fs::remove_file(dir.join(name));
                std::fs::write(dir.join(name), "{\"token\":\"copy\",\"refresh_token\":\"\"}").unwrap();
                copies.push(dir.join(name));
            }
        }
        copies
    }

    /// What a sweep never takes away: links (to the grants' own sign-in),
    /// other files, and anything reached through a linked folder.
    #[cfg(unix)]
    fn plant_kept(paths: &Paths, dir: &Path) -> Vec<PathBuf> {
        let home = paths.harness_home("antigravity").unwrap();
        let api = home.join(".modes/api/.gemini/antigravity-acp");
        let linked_thread = paths.data.join("threads/thr_b/.pill-overlays/gemini-home/antigravity-acp");
        std::fs::create_dir_all(&api).unwrap();
        std::fs::create_dir_all(&linked_thread).unwrap();
        let account = home.join(".modes/account/.gemini/antigravity-acp");
        std::fs::create_dir_all(&account).unwrap();
        let _ = std::fs::remove_file(api.join("acp_token.json"));
        std::os::unix::fs::symlink("../../../../.gemini/antigravity-acp/acp_token.json", api.join("acp_token.json")).unwrap();
        let _ = std::fs::remove_file(linked_thread.join("acp_token.json"));
        std::os::unix::fs::symlink(&account, linked_thread.join("acp_token.json")).unwrap();
        std::fs::write(account.join("settings.json"), "{}").unwrap();
        std::fs::write(account.join(".acp_token.json.tmp"), "half").unwrap();
        // A thread whose overlays are a link elsewhere: never followed.
        let elsewhere = dir.join("elsewhere/gemini-home/antigravity-acp");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("acp_token.json"), "{\"token\":\"elsewhere\"}").unwrap();
        let linked = paths.data.join("threads/thr_c");
        std::fs::create_dir_all(&linked).unwrap();
        let _ = std::fs::remove_file(linked.join(".pill-overlays"));
        std::os::unix::fs::symlink(dir.join("elsewhere"), linked.join(".pill-overlays")).unwrap();
        vec![api.join("acp_token.json"), linked_thread.join("acp_token.json"), account.join("settings.json"), account.join(".acp_token.json.tmp"), elsewhere.join("acp_token.json")]
    }

    fn exists(at: &Path) -> bool {
        std::fs::symlink_metadata(at).is_ok()
    }

    /// Whether the planted `copy` is gone: on Windows the account's home has
    /// a link to the sign-in just written in its place, never what was there,
    /// and under no other name.
    fn gone(paths: &Paths, copy: &Path) -> bool {
        !exists(copy) || (cfg!(windows) && copy.ends_with(ANTIGRAVITY_TOKEN) && same_file(copy, &sign_in(paths)) && !std::fs::read_to_string(copy).unwrap().contains("\"copy\""))
    }

    /// P1-1b: a lease taken back, or a sandbox put to sleep, is refused by
    /// the proxy at once, the sign-in Antigravity had of its own is back,
    /// and no copy of the lease is left in a mode's or a thread's home.
    #[cfg(unix)]
    #[test]
    fn a_take_back_and_a_sleep_clear_the_proxy_and_every_copy_of_the_lease() {
        let (dir, paths) = scratch();
        let settings = Settings::default();
        let _proxy = proxied(&paths);
        let ag = account();
        std::fs::create_dir_all(sign_in(&paths).parent().unwrap()).unwrap();
        std::fs::write(sign_in(&paths), "{\"token\":\"own\",\"refresh_token\":\"1//own\"}").unwrap();

        apply(&paths, &settings, &lease(1, &ag, "tok-1", Some(EXPIRY_MS))).unwrap();
        let copies = plant_copies(&paths);
        let kept = plant_kept(&paths, &dir.0);
        assert!(antigravity_ccpa_proxy::accepts(&paths, "tok-1"));
        assert_eq!(apply(&paths, &settings, &taken_back(&ag)), Ok(true));
        assert!(antigravity_ccpa_proxy::lease_of(&paths).is_none(), "refused from now");
        assert_eq!(std::fs::read_to_string(sign_in(&paths)).unwrap(), "{\"token\":\"own\",\"refresh_token\":\"1//own\"}", "its own sign-in is back");
        for copy in &copies {
            assert!(!exists(copy), "{} taken away", copy.display());
        }
        for at in &kept {
            assert!(exists(at), "{} left", at.display());
        }

        // Taken back with nothing held (sent with every turn off the
        // account): nothing to do, no thread's home walked. A sleep takes
        // away what is left all the same, nothing held or not.
        let copies = plant_copies(&paths);
        assert_eq!(apply(&paths, &settings, &taken_back(&ag)), Ok(false));
        assert!(copies.iter().all(|copy| exists(copy)), "a take-back with nothing held walks no home");
        let fenced = fence_sandbox_sleep(&paths, &settings);
        assert_eq!(fenced.outcome, Ok(Vec::new()));
        assert!(copies.iter().all(|copy| !exists(copy)), "a sleep sweeps with nothing held");
        begin_session(&paths);

        // A sandbox put to sleep.
        apply(&paths, &settings, &lease(2, &ag, "tok-2", Some(EXPIRY_MS))).unwrap();
        let copies = plant_copies(&paths);
        assert!(antigravity_ccpa_proxy::accepts(&paths, "tok-2"));
        let fenced = fence_sandbox_sleep(&paths, &settings);
        assert_eq!(fenced.outcome, Ok(vec!["antigravity".to_owned()]));
        assert!(antigravity_ccpa_proxy::lease_of(&paths).is_none());
        assert_eq!(std::fs::read_to_string(sign_in(&paths)).unwrap(), "{\"token\":\"own\",\"refresh_token\":\"1//own\"}");
        assert!(copies.iter().all(|copy| !exists(copy)));
        assert!(kept.iter().all(|at| exists(at)));
        begin_session(&paths);
    }

    /// A take-back that cannot put the sign-in's own file back fails, its
    /// note kept for the next try, and still leaves no copy of the lease in
    /// a mode's or a thread's home.
    #[test]
    fn a_take_back_that_fails_still_takes_every_copy_away() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let _proxy = proxied(&paths);
        let ag = account();
        apply(&paths, &settings, &lease(1, &ag, "tok-1", Some(EXPIRY_MS))).unwrap();
        // A folder where its file was: no file to take away.
        let own = sign_in(&paths);
        std::fs::remove_file(&own).unwrap();
        std::fs::create_dir(&own).unwrap();
        let copies = plant_copies(&paths);
        let why = apply(&paths, &settings, &taken_back(&ag)).unwrap_err();
        assert!(why.contains("acp_token.json"), "{why}");
        for copy in &copies {
            assert!(!exists(copy), "{} taken away", copy.display());
        }
        assert_eq!(held_harnesses(&paths), Ok(vec!["antigravity".to_owned()]), "still held: tried again");
        std::fs::remove_dir(&own).unwrap();
        assert_eq!(apply(&paths, &settings, &taken_back(&ag)), Ok(true));
        assert_eq!(held_harnesses(&paths), Ok(Vec::new()));
    }

    /// Every file a grant wrote is put back whatever came of another, and
    /// every one that could not be is said.
    #[test]
    fn each_file_is_put_back_whatever_came_of_another() {
        let (_dir, paths) = scratch();
        let home = paths.harness_home("codex").unwrap();
        let [a, b, c] = ["a.json", "b.json", "c.json"].map(|name| home.join(name));
        for stuck in [&a, &b] {
            std::fs::create_dir_all(stuck).unwrap();
        }
        std::fs::write(&c, "the grant's").unwrap();
        let gone = || Kept::File { body: None, modified: None, unverified: false };
        let kept = [(&a, gone()), (&b, gone()), (&c, Kept::File { body: Some("its own".into()), modified: None, unverified: false })].map(|(path, kept)| (path.to_string_lossy().into_owned(), kept));
        let held = Held { account: "Codex".into(), version: 3, kept: kept.into(), ..Held::default() };
        let why = put_back_held(&paths, "codex", &held, &[]).unwrap_err();
        assert!(why.contains("a.json") && why.contains("b.json") && !why.contains("c.json"), "{why}");
        assert_eq!(std::fs::read_to_string(&c).unwrap(), "its own");
        // Only what is left to put back is noted: the next try never writes
        // over what the person did with the rest since.
        std::fs::write(&c, "renewed since").unwrap();
        std::fs::remove_dir(&a).unwrap();
        let held = read_held(&paths, "codex").unwrap().unwrap();
        assert_eq!((held.account.as_str(), held.version, held.kept.len()), ("Codex", 3, 2));
        assert!(put_back_held(&paths, "codex", &held, &[]).unwrap_err().contains("b.json"));
        std::fs::remove_dir(&b).unwrap();
        let held = read_held(&paths, "codex").unwrap().unwrap();
        assert_eq!(held.kept.keys().collect::<Vec<_>>(), [&b.to_string_lossy().into_owned()]);
        assert_eq!(put_back_held(&paths, "codex", &held, &[]), Ok(()));
        assert_eq!(std::fs::read_to_string(&c).unwrap(), "renewed since");
        assert_eq!(read_held(&paths, "codex"), Ok(None));
    }

    /// `dir` with `mode` while `f` runs. None where that keeps nothing out
    /// (root): nothing to see there.
    #[cfg(unix)]
    pub(super) fn shut<T>(dir: &Path, mode: u32, f: impl FnOnce() -> T) -> Option<T> {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
        let probe = dir.join(".probe");
        let open = std::fs::write(&probe, "").is_ok();
        let done = (!open).then(f);
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let _ = std::fs::remove_file(&probe);
        done
    }

    /// Every file put back but a copy that cannot be taken away: the
    /// take-back fails, and is tried again until none is left. Meanwhile the
    /// harness runs on its own sign-in, which no later try writes over.
    #[cfg(unix)]
    #[test]
    fn a_take_back_whose_copies_are_left_is_tried_again() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let _proxy = proxied(&paths);
        let ag = account();
        std::fs::create_dir_all(sign_in(&paths).parent().unwrap()).unwrap();
        std::fs::write(sign_in(&paths), "{\"token\":\"own\",\"refresh_token\":\"1//own\"}").unwrap();
        apply(&paths, &settings, &lease(1, &ag, "tok-1", Some(EXPIRY_MS))).unwrap();
        let copies = plant_copies(&paths);
        let renewed = "{\"token\":\"renewed\",\"refresh_token\":\"1//own\"}";
        let stuck = shut(copies[0].parent().unwrap(), 0o500, || {
            let why = apply(&paths, &settings, &taken_back(&ag)).unwrap_err();
            assert!(why.contains("acp_token.json"), "{why}");
            assert!(std::fs::read_to_string(sign_in(&paths)).unwrap().contains("\"own\""), "its own is back");
            assert_eq!(read_held(&paths, "antigravity"), Ok(Some(Held { unswept: true, ..Held::default() })), "only the copies are left to do");
            assert_eq!(account_name(&paths, "antigravity"), None, "on its own sign-in");
            assert!(copies_left(&paths, "antigravity") && !holds_leased_grant(&paths, "antigravity"));
            std::fs::write(sign_in(&paths), renewed).unwrap();
            assert!(apply(&paths, &settings, &taken_back(&ag)).is_err(), "tried again");
            // A sleep tries too, and fails with it.
            let why = fence_sandbox_sleep(&paths, &settings).outcome.unwrap_err();
            assert!(why.contains("still held: antigravity"), "{why}");
            begin_session(&paths);
        });
        if stuck.is_none() {
            return;
        }
        assert_eq!(apply(&paths, &settings, &taken_back(&ag)), Ok(true));
        assert!(copies.iter().all(|copy| !exists(copy)));
        assert_eq!(read_held(&paths, "antigravity"), Ok(None));
        assert!(!copies_left(&paths, "antigravity"));
        assert_eq!(std::fs::read_to_string(sign_in(&paths)).unwrap(), renewed, "never written over");
        assert_eq!(apply(&paths, &settings, &taken_back(&ag)), Ok(false));
    }

    /// While a copy of a sign-in taken back may be left, one found in a
    /// thread's home is let go, never kept as the shared one, which would
    /// bring back what was taken back; and a new grant is written all the
    /// same, the copies looked for again with it.
    #[cfg(unix)]
    #[test]
    fn a_copy_left_by_a_take_back_is_never_kept_as_the_sign_in() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        apply(&paths, &settings, &renewable(1, "Antigravity", "ya29.hub")).unwrap();
        let copies = plant_copies(&paths);
        let copy = &copies[3];
        assert!(copy.starts_with(paths.data.join("threads")) && copy.ends_with(ANTIGRAVITY_TOKEN));
        let plant = || std::fs::write(copy, "{\"token\":\"ya29.hub\",\"refresh_token\":\"1//hub\"}").unwrap();
        let keep = || crate::settings::adopt_antigravity_token(&paths, "antigravity", copy);
        let stuck = shut(copies[0].parent().unwrap(), 0o500, || {
            apply(&paths, &settings, &taken_back("Antigravity")).unwrap_err();
            assert!(!exists(&sign_in(&paths)), "taken back");
            plant();
            assert_eq!(keep(), Ok(false));
            assert!(!exists(copy) && !exists(&sign_in(&paths)), "let go, not brought back");
            assert_eq!(apply(&paths, &settings, &renewable(2, "Antigravity", "ya29.next")), Ok(true));
            assert_eq!(account_name(&paths, "antigravity").as_deref(), Some("Antigravity"));
            assert!(copies_left(&paths, "antigravity"), "still noted");
        });
        if stuck.is_none() {
            return;
        }
        apply(&paths, &settings, &renewable(2, "Antigravity", "ya29.next")).unwrap();
        assert!(!copies_left(&paths, "antigravity") && copies.iter().all(|copy| !exists(copy)), "gone with the same grant sent again");
        // Taken back whole: what the harness writes from now is its own.
        assert_eq!(apply(&paths, &settings, &taken_back("Antigravity")), Ok(true));
        plant();
        assert_eq!(keep(), Ok(true));
    }

    /// Nor where the note could not be written to say a copy is left, whether
    /// it says the grant is held or taken back: the person's sign-in, put
    /// back, stays theirs. Once no copy is left none is said to be, though
    /// the note is still stuck.
    #[cfg(unix)]
    #[test]
    fn a_copy_its_note_cannot_say_is_left_is_never_kept_as_the_sign_in() {
        for said in [false, true] {
            let (_dir, paths) = scratch();
            let settings = Settings::default();
            let own = "{\"token\":\"own\",\"refresh_token\":\"1//own\"}";
            std::fs::create_dir_all(sign_in(&paths).parent().unwrap()).unwrap();
            std::fs::write(sign_in(&paths), own).unwrap();
            apply(&paths, &settings, &renewable(1, "Antigravity", "ya29.hub")).unwrap();
            if said {
                let held = Held { taken_back: true, ..read_held(&paths, "antigravity").unwrap().unwrap() };
                std::fs::write(held_path(&paths, "antigravity").unwrap(), note_of(&held).unwrap()).unwrap();
            }
            let copies = plant_copies(&paths);
            let take_back = || apply(&paths, &settings, &taken_back("Antigravity"));
            let is_own = || assert_eq!(std::fs::read_to_string(sign_in(&paths)).unwrap(), own, "said {said}");
            let done = shut(&grants_dir(&paths), 0o500, || {
                shut(copies[0].parent().unwrap(), 0o500, || {
                    take_back().unwrap_err();
                    is_own();
                    for _ in 0..2 {
                        std::fs::write(&copies[3], "{\"token\":\"ya29.hub\",\"refresh_token\":\"1//hub\"}").unwrap();
                        assert_eq!(crate::settings::adopt_antigravity_token(&paths, "antigravity", &copies[3]), Ok(false), "said {said}");
                        is_own();
                        assert!(!exists(&copies[3]) && copies_left(&paths, "antigravity"), "said {said}");
                    }
                })?;
                take_back().unwrap_err();
                assert!(!exists(&copies[0]) && !copies_left(&paths, "antigravity"), "said {said}: none is left");
                Some(())
            });
            if done.flatten().is_none() {
                return;
            }
            assert_eq!(take_turn(&paths, &settings, "antigravity", Some(&TurnAuth::Account { grant: None })), Ok(RunAuth::Account));
            is_own();
        }
    }

    /// A home that cannot be looked at may hold a copy: the take-back is not
    /// said done.
    #[cfg(unix)]
    #[test]
    fn a_home_that_cannot_be_looked_at_fails_the_take_back() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        apply(&paths, &settings, &renewable(1, "Antigravity", "ya29.hub")).unwrap();
        let copies = plant_copies(&paths);
        std::fs::write(paths.data.join("threads/a-file"), "no thread's folder").unwrap();
        let stuck = shut(&paths.data.join("threads/thr_a/.pill-overlays"), 0o000, || {
            let why = apply(&paths, &settings, &taken_back("Antigravity")).unwrap_err();
            assert!(why.contains("thr_a"), "{why}");
            assert!(!exists(&copies[0]), "the others are gone");
        });
        if stuck.is_some() {
            assert!(exists(&copies[3]));
            assert_eq!(apply(&paths, &settings, &taken_back("Antigravity")), Ok(true));
            assert!(copies.iter().all(|copy| !exists(copy)));
        }
    }

    /// The sleep barrier fails where a copy cannot be taken away.
    #[cfg(unix)]
    #[test]
    fn a_copy_that_cannot_be_taken_away_fails_the_sleep() {
        use std::os::unix::fs::PermissionsExt;
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let copies = plant_copies(&paths);
        let stuck = copies[0].parent().unwrap().to_path_buf();
        std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o500)).unwrap();
        // Root writes (and removes) whatever it likes: nothing to see there.
        let removable = std::fs::write(stuck.join(".probe"), "").is_ok();
        let fenced = fence_sandbox_sleep(&paths, &settings);
        std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o700)).unwrap();
        if !removable {
            assert!(fenced.outcome.as_ref().is_err_and(|why| why.contains("copies of Antigravity's sign-in")), "{:?}", fenced.outcome);
        }
        begin_session(&paths);
    }

    /// After a restart, the lease held from before is handed to the proxy
    /// again with its real expiry; one an earlier node wrote with it is
    /// written with the sentinel, its expiry kept in the note.
    #[test]
    fn the_lease_from_before_is_served_again_after_a_restart() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let ag = account();
        let proxy = proxied(&paths);
        apply(&paths, &settings, &lease(5, &ag, "tok-5", Some(EXPIRY_MS + 5))).unwrap();
        drop(proxy);
        assert!(!antigravity_ccpa_proxy::is_active(&paths));
        let proxy = proxied(&paths);
        assert!(antigravity_ccpa_proxy::lease_of(&paths).is_none());
        rehydrate_antigravity_proxy(&paths);
        assert_eq!(antigravity_ccpa_proxy::lease_of(&paths), Some((ag.clone(), digest_of("tok-5"), EXPIRY_MS + 5, 5)));
        drop(proxy);

        // Written by a node with no proxy: its real expiry on disk.
        apply(&paths, &settings, &lease(6, &ag, "tok-6", None)).unwrap();
        assert_eq!(token_on_disk(&paths)["expiry"], EXPIRY);
        assert_eq!(read_held(&paths, "antigravity").unwrap().unwrap().expires_at, None);
        let _proxy = proxied(&paths);
        rehydrate_antigravity_proxy(&paths);
        assert_eq!(antigravity_ccpa_proxy::lease_of(&paths), Some((ag.clone(), digest_of("tok-6"), EXPIRY_MS, 6)));
        let mut expected = lease_body("tok-6");
        expected["expiry"] = json!(antigravity_ccpa_proxy::SENTINEL_EXPIRY);
        assert_eq!(token_on_disk(&paths), expected);
        assert_eq!(read_held(&paths, "antigravity").unwrap().unwrap().expires_at, Some(EXPIRY_MS));
        // And once more: nothing changes.
        rehydrate_antigravity_proxy(&paths);
        assert_eq!(antigravity_ccpa_proxy::lease_of(&paths), Some((ag, digest_of("tok-6"), EXPIRY_MS, 6)));
        // A sign-in the hub keeps is never handed to it.
        let (_other_dir, other) = scratch();
        apply(&other, &settings, &renewable(1, "Antigravity", "ya29.hub")).unwrap();
        let _other_proxy = proxied(&other);
        rehydrate_antigravity_proxy(&other);
        assert!(antigravity_ccpa_proxy::lease_of(&other).is_none());
    }

    /// A lease taken back whose file could not be put back is never handed to
    /// the proxy again as the node starts.
    #[test]
    fn a_lease_taken_back_is_never_served_again_after_a_restart() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let ag = account();
        let proxy = proxied(&paths);
        apply(&paths, &settings, &lease(5, &ag, "tok-5", Some(EXPIRY_MS + 5))).unwrap();
        let held = read_held(&paths, "antigravity").unwrap().unwrap();
        let note = |taken_back| std::fs::write(held_path(&paths, "antigravity").unwrap(), note_of(&Held { taken_back, ..held.clone() }).unwrap()).unwrap();
        drop(proxy);
        let _proxy = proxied(&paths);
        note(true);
        let on_disk = token_on_disk(&paths);
        rehydrate_antigravity_proxy(&paths);
        assert!(antigravity_ccpa_proxy::lease_of(&paths).is_none() && !antigravity_ccpa_proxy::accepts(&paths, "tok-5"));
        assert_eq!(token_on_disk(&paths), on_disk, "left to what puts it back");
        note(false);
        rehydrate_antigravity_proxy(&paths);
        assert!(antigravity_ccpa_proxy::accepts(&paths, "tok-5"), "one held is");
    }

    /// Nor one whose note is gone since a take-back failed on it: no turn
    /// runs on the account while its file is there, and the proxy is handed
    /// it no more.
    #[test]
    fn a_lease_whose_note_is_gone_is_neither_run_on_nor_served() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let ag = account();
        let _proxy = proxied(&paths);
        apply(&paths, &settings, &lease(5, &ag, "tok-5", Some(EXPIRY_MS + 5))).unwrap();
        let noted = held_path(&paths, "antigravity").unwrap();
        std::fs::write(&noted, "not a note").unwrap();
        apply(&paths, &settings, &taken_back(&ag)).unwrap_err();
        std::fs::remove_file(&noted).unwrap();
        let turn = || take_turn(&paths, &settings, "antigravity", Some(&TurnAuth::Account { grant: None }));
        for _ in 0..2 {
            let why = turn().unwrap_err();
            assert!(why.contains(ANTIGRAVITY_TOKEN) && !why.contains("tok-5"), "{why}");
            rehydrate_antigravity_proxy(&paths);
            assert!(antigravity_ccpa_proxy::lease_of(&paths).is_none() && !antigravity_ccpa_proxy::accepts(&paths, "tok-5"));
            assert!(holds_non_renewable_grant(&paths, "antigravity") && copies_left(&paths, "antigravity"));
        }
        std::fs::remove_file(sign_in(&paths)).unwrap();
        assert_eq!(turn(), Ok(RunAuth::Account));
        assert!(!holds_non_renewable_grant(&paths, "antigravity") && !copies_left(&paths, "antigravity"));
    }

    /// A turn with no grant that tries a lease's take-back again lets the
    /// proxy's go first, put back then or not: it is refused from there, and
    /// a process started on it is said to be served by the proxy no longer.
    #[test]
    fn a_turn_that_tries_a_take_back_again_lets_the_proxys_lease_go() {
        for put_back in [true, false] {
            let (_dir, paths) = scratch();
            let settings = Settings::default();
            let _proxy = proxied(&paths);
            let ag = account();
            let chat = running_on(&paths, &settings, &ag, "tok-1", 1);
            let held = Held { taken_back: true, ..read_held(&paths, "antigravity").unwrap().unwrap() };
            std::fs::write(held_path(&paths, "antigravity").unwrap(), note_of(&held).unwrap()).unwrap();
            if !put_back {
                // A folder where its file was: no file to take away.
                std::fs::remove_file(sign_in(&paths)).unwrap();
                std::fs::create_dir(sign_in(&paths)).unwrap();
            }
            assert!(antigravity_ccpa_proxy::accepts(&paths, "tok-1"), "served till then");
            let turn = take_turn(&paths, &settings, "antigravity", Some(&TurnAuth::Account { grant: None }));
            assert_eq!(turn.is_ok(), put_back, "{turn:?}");
            assert!(antigravity_ccpa_proxy::lease_of(&paths).is_none() && !antigravity_ccpa_proxy::accepts(&paths, "tok-1"), "put back {put_back}");
            assert_eq!(started_as(&chat), Some(SignedIn::Leased { account: ag, token: digest_of("tok-1"), proxied: false }), "put back {put_back}");
            forget_started(&chat);
        }
    }

    /// A sign-in Antigravity renews itself (the hub's, with its refresh
    /// token; or a leased account's that carries one) is written as it is,
    /// lets the proxy's lease go, and leaves no copy of the lease behind.
    #[test]
    fn a_sign_in_antigravity_renews_is_never_proxied() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let _proxy = proxied(&paths);
        let ag = account();
        apply(&paths, &settings, &lease(1, &ag, "tok-1", Some(EXPIRY_MS))).unwrap();
        let copies = plant_copies(&paths);
        let own = renewable(2, "Antigravity", "ya29.hub");
        assert_eq!(apply(&paths, &settings, &own), Ok(true));
        let GrantWrite::Whole { body } = &own.files[0].write else { unreachable!() };
        assert_eq!(&std::fs::read_to_string(sign_in(&paths)).unwrap(), body, "written as it is");
        assert_eq!(read_held(&paths, "antigravity").unwrap().unwrap().expires_at, None);
        assert!(antigravity_ccpa_proxy::lease_of(&paths).is_none());
        assert!(!holds_leased_grant(&paths, "antigravity"));
        assert!(copies.iter().all(|copy| gone(&paths, copy)));
        // A leased account's sign-in with a refresh token: as it is too.
        let refreshing = renewable(9, &ag, "tok-r");
        apply(&paths, &settings, &refreshing).unwrap();
        assert_eq!(token_on_disk(&paths)["expiry"], EXPIRY);
        assert!(antigravity_ccpa_proxy::lease_of(&paths).is_none());
        // With no proxy running, a lease is written as it is.
        let (_bare_dir, bare) = scratch();
        apply(&bare, &settings, &lease(1, &ag, "tok-1", Some(EXPIRY_MS))).unwrap();
        assert_eq!(token_on_disk(&bare)["expiry"], EXPIRY);
        assert!(matches!(held_sign_in(&bare, "antigravity", &sign_in_file("antigravity").unwrap()), SignedIn::Leased { proxied: false, .. }));
    }

    /// A first lease that failed part way, no account noted yet: no process
    /// is said to run on it, nor sent to a proxy that never had it, but no
    /// sign-in found over a link is kept as the shared one, and its copies
    /// go once a sign-in that is no lease is written. So too for a note that
    /// cannot be read, where nothing is known.
    #[test]
    fn a_lease_written_in_part_is_taken_for_one() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let note = held_path(&paths, "antigravity").unwrap();
        assert!(!holds_non_renewable_grant(&paths, "antigravity"), "nothing held");
        let kept = BTreeMap::from([(sign_in(&paths).to_string_lossy().into_owned(), Kept::File { body: None, modified: None, unverified: false })]);
        let part = Held { kept, ..Held::default() };
        write_private(&paths, &grants_dir(&paths), &note, &note_of(&part).unwrap()).unwrap();
        std::fs::create_dir_all(sign_in(&paths).parent().unwrap()).unwrap();
        std::fs::write(sign_in(&paths), lease_body("ya29.part").to_string()).unwrap();
        assert!(holds_non_renewable_grant(&paths, "antigravity") && !holds_leased_grant(&paths, "antigravity"));
        let chat = chat();
        assert_eq!(bind_run_grant(&paths, &settings, &chat, "antigravity", RunAuth::Account, JournalAt::default()), None);
        assert_eq!(started_as(&chat), Some(SignedIn::Own));
        forget_started(&chat);
        let copies = plant_copies(&paths);
        assert!(copies.iter().all(|copy| exists(copy)));
        assert_eq!(apply(&paths, &settings, &renewable(1, "me@example.com", "ya29.own")), Ok(true));
        for copy in &copies {
            assert!(gone(&paths, copy), "{}", copy.display());
        }
        assert!(!holds_non_renewable_grant(&paths, "antigravity"), "one it renews itself");
        std::fs::write(&note, "not a note").unwrap();
        assert!(holds_non_renewable_grant(&paths, "antigravity"));
    }

    /// m3: a renewable sign-in (no lease, never proxied) written again over
    /// itself has no lease to take away: no thread's or mode's home is
    /// walked. Over a lease held, the copies still go.
    #[test]
    fn a_renewable_sign_in_written_again_walks_no_home() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let _proxy = proxied(&paths);
        assert_eq!(apply(&paths, &settings, &renewable(1, "Antigravity", "ya29.hub-1")), Ok(true));
        assert_eq!(read_held(&paths, "antigravity").unwrap().unwrap().expires_at, None);
        let copies = plant_copies(&paths);
        assert_eq!(apply(&paths, &settings, &renewable(2, "Antigravity", "ya29.hub-2")), Ok(true));
        // But what a node stopped part way left beside the account's own link:
        // Windows' link is pointed at the new sign-in, and takes it away.
        let beside = paths.harness_home("antigravity").unwrap().join(".modes/account/.gemini/antigravity-acp/.acp_token.json.pill-link");
        assert!(copies.contains(&beside));
        assert!(copies.iter().all(|copy| exists(copy) != (cfg!(windows) && *copy == beside)), "a renewable sign-in rewritten sweeps nothing");
        // A lease held, then a renewable sign-in over it: swept.
        let ag = account();
        apply(&paths, &settings, &lease(3, &ag, "tok-3", Some(EXPIRY_MS))).unwrap();
        let copies = plant_copies(&paths);
        assert_eq!(apply(&paths, &settings, &renewable(4, "Antigravity", "ya29.hub-4")), Ok(true));
        assert!(copies.iter().all(|copy| gone(&paths, copy)), "a lease's copies go");
    }

    /// [`proxied`], its proxy reading a clock the test moves by hand
    /// (starting now): a drain lapses without waiting for it.
    fn proxied_on_clock(paths: &Paths) -> (Proxied, std::sync::Arc<std::sync::atomic::AtomicI64>, i64) {
        let start = crate::node::now_ms();
        let at = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(start));
        let read = at.clone();
        let config = antigravity_ccpa_proxy::Config { now_ms: std::sync::Arc::new(move || read.load(std::sync::atomic::Ordering::SeqCst)), ..antigravity_ccpa_proxy::Config::default() };
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let guard = runtime.block_on(antigravity_ccpa_proxy::start_with_config(paths, config)).unwrap();
        (Proxied { _guard: guard, _runtime: runtime }, at, start)
    }

    /// A process's lease is dead only once the proxy takes its token no
    /// more: never while it is the lease held or drains unexpired; once its
    /// drain lapses, or the lease is taken back. Never for another harness,
    /// a sign-in not leased, nothing noted, or no proxy running.
    #[test]
    fn a_lease_is_dead_once_the_proxy_takes_its_token_no_more() {
        use std::sync::atomic::Ordering::SeqCst;
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let (_proxy, clock, start) = proxied_on_clock(&paths);
        let (a, b) = (account(), account());

        // The lease held: alive.
        let on_a = running_on_until(&paths, &settings, &a, "tok-a", 1, start + 600_000);
        assert!(!dead_proxied_lease(&paths, &on_a, "antigravity"));
        // Rotated to B, A draining unexpired: alive.
        apply(&paths, &settings, &lease(2, &b, "tok-b", Some(start + 3_600_000))).unwrap();
        assert!(antigravity_ccpa_proxy::accepts_draining(&paths, "tok-a"));
        assert!(!dead_proxied_lease(&paths, &on_a, "antigravity"));
        // A's drain lapsed: dead; for Antigravity alone.
        clock.store(start + 600_000, SeqCst);
        assert!(dead_proxied_lease(&paths, &on_a, "antigravity"));
        for other in ["claude-code", "opencode", "codex", "muse"] {
            assert!(!dead_proxied_lease(&paths, &on_a, other), "{other}");
        }
        // Taken back: a process on B's lease is dead too.
        let on_b = chat();
        started_on(&on_b, SignedIn::Leased { account: b.clone(), token: digest_of("tok-b"), proxied: true });
        assert!(!dead_proxied_lease(&paths, &on_b, "antigravity"));
        assert_eq!(apply(&paths, &settings, &taken_back(&b)), Ok(true));
        assert!(dead_proxied_lease(&paths, &on_b, "antigravity"));

        // Never for a sign-in not leased, one not known, nothing noted, or an
        // account not a grant broker's.
        let others = [SignedIn::Own, SignedIn::Renewable { account: a.clone() }, SignedIn::Unknown, SignedIn::Leased { account: "Antigravity".into(), token: digest_of("tok-x"), proxied: false }];
        for signed_in in others {
            let other = chat();
            started_on(&other, signed_in.clone());
            assert!(!dead_proxied_lease(&paths, &other, "antigravity"), "{signed_in:?}");
            forget_started(&other);
        }
        assert!(!dead_proxied_lease(&paths, &chat(), "antigravity"), "nothing noted");
        // No proxy running for the folder: never.
        let (_bare_dir, bare) = scratch();
        assert!(!dead_proxied_lease(&bare, &on_a, "antigravity"));
        forget_started(&on_a);
        forget_started(&on_b);
    }

    /// A process holding background work on a lease the proxy still takes
    /// is kept (P1-E); once its lease is dead that work keeps it no more,
    /// and it is ended before the turn, unless a turn still runs in it or
    /// the same turn is asked for again.
    #[test]
    fn a_process_on_a_dead_lease_is_ended_before_a_turn_whatever_background_work_it_holds() {
        use std::sync::atomic::Ordering::SeqCst;
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let (_proxy, clock, start) = proxied_on_clock(&paths);
        let (a, b) = (account(), account());
        let on_a = running_on_until(&paths, &settings, &a, "tok-a", 1, start + 600_000);
        apply(&paths, &settings, &lease(2, &b, "tok-b", Some(start + 3_600_000))).unwrap();
        let look = |holds_work: bool, turn_running: bool, running_again: bool| {
            let dead = !running_again && dead_proxied_lease(&paths, &on_a, "antigravity");
            before_turn(&paths, &settings, &on_a, "antigravity", RunAuth::Account, running_again, || busy_for_turn(dead, || holds_work, || turn_running))
        };
        let is_b = |stale: &Stale| matches!(stale, Stale::Busy(SignedIn::Leased { account, .. }) | Stale::End(SignedIn::Leased { account, .. }) if *account == b);

        // A still drains: its background work keeps it.
        let stale = look(true, false, false);
        assert!(matches!(stale, Stale::Busy(_)) && is_b(&stale), "{stale:?}");
        assert!(matches!(look(false, false, false), Stale::End(_)));

        // A's drain lapsed: background work alone no longer keeps it.
        clock.store(start + 600_000, SeqCst);
        let stale = look(true, false, false);
        assert!(matches!(stale, Stale::End(_)) && is_b(&stale), "{stale:?}");
        // A turn still running in it does; the same turn asked for again
        // leaves it as it is.
        assert!(matches!(look(true, true, false), Stale::Busy(_)));
        assert!(matches!(look(false, true, false), Stale::Busy(_)));
        assert_eq!(look(true, true, true), Stale::Kept);
        // Not a dead lease: what it was.
        assert!(busy_for_turn(false, || true, || false) && busy_for_turn(false, || false, || true) && !busy_for_turn(false, || false, || false));
        assert!(!busy_for_turn(true, || true, || false) && busy_for_turn(true, || true, || true));
        forget_started(&on_a);
    }

    /// A process whose account was rotated out, its drain too short to carry
    /// a turn, is ended before the turn whatever background work it holds,
    /// so the turn never fails ROTATED half way; one draining for longer is
    /// kept for that work. A turn still running in it, or the same turn
    /// asked for again, keeps it. The new process is only ever the new
    /// account's: the old one's token is never served by the new lease.
    #[test]
    fn a_process_on_a_drain_too_short_for_a_turn_is_ended_before_it() {
        use std::sync::atomic::Ordering::SeqCst;
        const MINUTE: i64 = 60_000;
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let (_proxy, clock, start) = proxied_on_clock(&paths);
        let (a, b) = (account(), account());
        let on_a = running_on_until(&paths, &settings, &a, "tok-a", 1, start + 60 * MINUTE);
        let look = |holds_work: bool, turn_running: bool, running_again: bool| {
            let spent = !running_again && spent_proxied_lease(&paths, &on_a, "antigravity");
            before_turn(&paths, &settings, &on_a, "antigravity", RunAuth::Account, running_again, || busy_for_turn(spent, || holds_work, || turn_running))
        };

        // The lease held now, however near its lapse: the hub renews it.
        clock.store(start + 55 * MINUTE, SeqCst);
        assert!(!spent_proxied_lease(&paths, &on_a, "antigravity"));
        assert_eq!(look(true, false, false), Stale::Kept);
        clock.store(start, SeqCst);

        // Rotated out with an hour left: its background work keeps it.
        apply(&paths, &settings, &lease(2, &b, "tok-b", Some(start + 120 * MINUTE))).unwrap();
        assert!(!spent_proxied_lease(&paths, &on_a, "antigravity"));
        assert!(matches!(look(true, false, false), Stale::Busy(_)));

        // Ten minutes left, as after a renewal onto another account: still
        // served, yet ended before the turn, for the account held now.
        clock.store(start + 50 * MINUTE, SeqCst);
        assert!(antigravity_ccpa_proxy::accepts_draining(&paths, "tok-a") && !dead_proxied_lease(&paths, &on_a, "antigravity"));
        assert!(spent_proxied_lease(&paths, &on_a, "antigravity"));
        for other in ["claude-code", "opencode", "codex", "muse"] {
            assert!(!spent_proxied_lease(&paths, &on_a, other), "{other}");
        }
        assert!(matches!(look(true, false, false), Stale::End(SignedIn::Leased { account, .. }) if account == b));
        assert!(!antigravity_ccpa_proxy::accepts(&paths, "tok-a"), "never served by the new account's lease");
        assert!(matches!(look(true, true, false), Stale::Busy(_)), "a turn runs in it");
        assert_eq!(look(true, true, true), Stale::Kept, "the same turn asked for again");

        // Lapsed: spent as ever. A process on the lease held now never is.
        clock.store(start + 60 * MINUTE, SeqCst);
        assert!(spent_proxied_lease(&paths, &on_a, "antigravity"));
        let on_b = chat();
        started_on(&on_b, SignedIn::Leased { account: b, token: digest_of("tok-b"), proxied: true });
        assert!(!spent_proxied_lease(&paths, &on_b, "antigravity"));
        forget_started(&on_a);
        forget_started(&on_b);
    }
}

/// Copies of Codex's and Muse Code's sign-ins in homes of a mode's or a
/// thread's own ([`Copied`]), once the grant they are of is taken back.
#[cfg(test)]
mod copies_tests {
    use super::*;
    use pill_proto::wire::GrantFile;
    use serde_json::json;

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch() -> (Scratch, Paths) {
        let dir = std::env::temp_dir().join(format!("pill-node-copies-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let paths = Paths::with_home(&dir.join("node"), dir.join("person"));
        std::fs::create_dir_all(&paths.data).unwrap();
        (Scratch(dir), paths)
    }

    const HARNESSES: [&str; 3] = ["codex", "codex-security", "muse"];

    /// A sign-in of `harness` as the hub grants it.
    fn hubs(harness: &str, token: &str) -> String {
        match harness {
            "muse" => json!({ "schema_version": 1, "providers": { "meta": { "api_key": token } } }),
            _ => json!({ "OPENAI_API_KEY": null, "tokens": { "id_token": "id", "access_token": token, "refresh_token": "", "account_id": "acc" } }),
        }
        .to_string()
    }

    /// One the person signed in with.
    fn persons(harness: &str) -> String {
        match harness {
            "muse" => json!({ "schema_version": 1, "providers": { "meta": { "api_key": "mk-own" } } }),
            _ => json!({ "OPENAI_API_KEY": null, "tokens": { "id_token": "id", "access_token": "at-own", "refresh_token": "rt-own" } }),
        }
        .to_string()
    }

    fn grant(harness: &str, version: u64, token: &str) -> HarnessGrant {
        let path = format!("{{home}}/{}", Copied::of(harness).unwrap().sign_in());
        HarnessGrant { harness: harness.into(), account: "Hub".into(), version, expires_at: None, files: vec![GrantFile { path, write: GrantWrite::Whole { body: hubs(harness, token) } }], revoked: false }
    }

    fn taken_back(harness: &str) -> HarnessGrant {
        HarnessGrant { revoked: true, files: Vec::new(), ..grant(harness, 99, "") }
    }

    fn shared(paths: &Paths, harness: &str) -> PathBuf {
        paths.harness_home(harness).unwrap().join(Copied::of(harness).unwrap().sign_in())
    }

    /// Every folder a home of a mode's or a thread's own has `harness`'s
    /// sign-in in, made.
    fn homes(paths: &Paths, harness: &str) -> Vec<PathBuf> {
        let dirs = match harness {
            "muse" => vec![
                paths.data.join("threads/thr_a/.pill-overlays/xdg-config/muse"),
                paths.data.join("muse-overlays/thr_b/muse"),
                paths.harness_home(harness).unwrap().join(".modes/account/xdg/config/muse"),
                paths.harness_home(harness).unwrap().join(".modes/api/xdg/config/muse"),
            ],
            _ => {
                let overlays = paths.data.join("codex-overlays/thr_a");
                vec![paths.harness_home(harness).unwrap().join(".modes/account"), overlays.join(format!("{harness}-account")), overlays.join(format!("{harness}-api"))]
            }
        };
        dirs.iter().for_each(|dir| std::fs::create_dir_all(dir).unwrap());
        dirs
    }

    fn adopt(paths: &Paths, harness: &str, at: &Path) -> Result<bool, String> {
        crate::settings::adopt_account_token(paths, harness, Copied::of(harness).unwrap().sign_in(), at)
    }

    /// `body` put at `at` as a harness puts a sign-in of its own there:
    /// written beside it, then moved onto the name. Never written in place:
    /// on Windows a grant has made the name a hard link to the shared
    /// sign-in by then, and that would be written instead.
    fn write_copy(at: &Path, body: &str) {
        let beside = at.with_file_name(".renewed");
        std::fs::write(&beside, body).unwrap();
        std::fs::rename(&beside, at).unwrap();
    }

    fn there(at: &Path) -> bool {
        std::fs::symlink_metadata(at).is_ok()
    }

    /// Every copy of the hub's goes with the grant, one of an earlier version
    /// too; a sign-in of the person's own is left, and so is another
    /// harness's.
    #[test]
    fn a_take_back_takes_the_hubs_copies_and_leaves_the_persons_own() {
        for harness in HARNESSES {
            let (_dir, paths) = scratch();
            let settings = Settings::default();
            let dirs = homes(&paths, harness);
            let other = homes(&paths, if harness == "codex" { "codex-security" } else { "codex" });
            apply(&paths, &settings, &grant(harness, 1, "tok-1")).unwrap();
            apply(&paths, &settings, &grant(harness, 2, "tok-2")).unwrap();
            let note = std::fs::read_to_string(held_path(&paths, harness).unwrap()).unwrap();
            assert!(!note.contains("tok-"), "digests alone: {note}");
            assert_eq!(read_held(&paths, harness).unwrap().unwrap().granted_digests, BTreeSet::from([digest_of("tok-1"), digest_of("tok-2")]));
            write_copy(&dirs[0].join("auth.json"), &hubs(harness, "tok-1"));
            write_copy(&dirs[1].join("auth.json"), &persons(harness));
            for dir in &dirs {
                std::fs::write(dir.join("auth.json.k3x9.tmp"), persons(harness)).unwrap();
                std::fs::write(dir.join(".auth.json.pill-link"), persons(harness)).unwrap();
                std::fs::write(dir.join("config.toml"), "").unwrap();
            }
            for dir in &other {
                write_copy(&dir.join("auth.json"), &hubs(harness, "tok-1"));
            }
            assert_eq!(apply(&paths, &settings, &taken_back(harness)), Ok(true), "{harness}");
            assert!(!there(&shared(&paths, harness)) && !there(&dirs[0].join("auth.json")), "{harness}");
            assert_eq!(std::fs::read_to_string(dirs[1].join("auth.json")).unwrap(), persons(harness));
            for dir in &dirs {
                assert!(!there(&dir.join("auth.json.k3x9.tmp")) && !there(&dir.join(".auth.json.pill-link")) && there(&dir.join("config.toml")), "{harness}");
            }
            assert!(other.iter().all(|dir| there(&dir.join("auth.json"))), "{harness}: another harness's");
            assert_eq!(read_held(&paths, harness), Ok(None));
            // What is the person's own is kept as such at the next run.
            assert_eq!(adopt(&paths, harness, &dirs[1].join("auth.json")), Ok(true));
            assert_eq!(std::fs::read_to_string(shared(&paths, harness)).unwrap(), persons(harness));
        }
    }

    /// What cannot be told from the hub's goes: nothing noted of what was
    /// granted (an earlier node's note), no JSON object, and Codex's of the
    /// hub's own shape with a token never noted.
    #[test]
    fn a_copy_that_cannot_be_told_from_the_hubs_goes() {
        for harness in HARNESSES {
            let settings = Settings::default();
            for (body, legacy) in [(persons(harness), true), ("half".into(), false), ("[]".into(), false), (hubs(harness, "never-noted"), harness == "muse")] {
                let (_dir, paths) = scratch();
                let at = homes(&paths, harness)[0].join("auth.json");
                apply(&paths, &settings, &grant(harness, 1, "tok-1")).unwrap();
                if legacy {
                    let held = Held { granted_digests: BTreeSet::new(), ..read_held(&paths, harness).unwrap().unwrap() };
                    std::fs::write(held_path(&paths, harness).unwrap(), serde_json::to_string(&held).unwrap()).unwrap();
                }
                write_copy(&at, &body);
                assert_eq!(apply(&paths, &settings, &taken_back(harness)), Ok(true));
                assert!(!there(&at), "{harness}: {body}");
            }
        }
    }

    /// A grant over an earlier node's note: that node's copies go first, as
    /// no later take-back could tell them, and the grant it held is noted.
    /// So too where a note's digests are begun again.
    #[test]
    fn a_grant_over_a_note_that_cannot_tell_takes_every_copy_first() {
        for harness in HARNESSES {
            let (_dir, paths) = scratch();
            let settings = Settings::default();
            let at = homes(&paths, harness)[0].join("auth.json");
            let shared = shared(&paths, harness);
            apply(&paths, &settings, &grant(harness, 1, "tok-1")).unwrap();
            let many: BTreeSet<String> = (0..MOST_DIGESTS).map(|n| digest_of(&n.to_string())).collect();
            for (version, digests) in [(2, BTreeSet::new()), (3, many)] {
                let held = Held { granted_digests: digests, ..read_held(&paths, harness).unwrap().unwrap() };
                std::fs::write(held_path(&paths, harness).unwrap(), serde_json::to_string(&held).unwrap()).unwrap();
                write_copy(&at, &hubs(harness, "tok-0"));
                apply(&paths, &settings, &grant(harness, version, &format!("tok-{version}"))).unwrap();
                // Nothing there, or Windows' new link to this very grant.
                let granted = std::fs::read_to_string(&shared).unwrap();
                assert_eq!(granted, hubs(harness, &format!("tok-{version}")));
                assert!(!there(&at) || (cfg!(windows) && same_file(&at, &shared)), "{harness} {version}: the copy is still there");
                let noted = BTreeSet::from([digest_of(&format!("tok-{}", version - 1)), digest_of(&format!("tok-{version}"))]);
                assert_eq!(read_held(&paths, harness).unwrap().unwrap().granted_digests, noted, "{harness}");
            }
        }
    }

    /// While a grant is held, or its note cannot be read, no sign-in found
    /// over a link is kept as the shared one; nor is a copy of the hub's a
    /// process writes after its grant was taken back.
    #[test]
    fn no_copy_is_kept_while_a_grant_is_held_nor_the_hubs_after() {
        for harness in HARNESSES {
            let (_dir, paths) = scratch();
            let settings = Settings::default();
            let at = homes(&paths, harness)[0].join("auth.json");
            let shared = shared(&paths, harness);
            apply(&paths, &settings, &grant(harness, 1, "tok-1")).unwrap();
            crate::test_files::set_file_modified(&shared, std::time::SystemTime::now() - std::time::Duration::from_secs(60));
            assert!(holds_non_renewable_grant(&paths, harness) && !holds_leased_grant(&paths, harness), "its process is never ended for a grant");
            write_copy(&at, &persons(harness));
            assert_eq!(adopt(&paths, harness, &at), Ok(false));
            assert!(!there(&at) && std::fs::read_to_string(&shared).unwrap().contains("tok-1"), "{harness}");
            apply(&paths, &settings, &taken_back(harness)).unwrap();
            assert!(!holds_non_renewable_grant(&paths, harness));
            write_copy(&at, &hubs(harness, "tok-1"));
            assert_eq!(adopt(&paths, harness, &at), Ok(false));
            assert!(!there(&at) && !there(&shared), "{harness}: never brought back");
            std::fs::write(held_path(&paths, harness).unwrap(), "not a note").unwrap();
            assert!(holds_non_renewable_grant(&paths, harness) && copies_left(&paths, harness));
            write_copy(&at, &persons(harness));
            assert_eq!(adopt(&paths, harness, &at), Ok(false), "{harness}: a note that cannot be read");
        }
    }

    #[test]
    fn codexs_grant_is_known_by_its_shape_and_nothing_else_is() {
        assert!(is_codex_grant_copy(&hubs("codex", "tok")));
        assert!(is_codex_grant_copy("{\"tokens\":{\"access_token\":\"a\"}}"));
        assert!(is_codex_grant_copy("{\"OPENAI_API_KEY\":\" \",\"tokens\":{\"access_token\":\"a\",\"refresh_token\":null}}"));
        for other in [persons("codex").as_str(), "{\"OPENAI_API_KEY\":\"sk\",\"tokens\":{\"access_token\":\"a\"}}", "{\"OPENAI_API_KEY\":\"sk\"}", "{\"refresh_token\":\"r\",\"tokens\":{\"access_token\":\"a\"}}", "{}", "renewed", ""] {
            assert!(!is_codex_grant_copy(other), "{other}");
        }
    }

    /// A sandbox asleep keeps no copy at all, a grant held or not.
    #[test]
    fn a_sleep_takes_every_copy_whoevers_it_is() {
        for held in [true, false] {
            let (_dir, paths) = scratch();
            let settings = Settings::default();
            let mut copies = Vec::new();
            for harness in HARNESSES {
                if held {
                    apply(&paths, &settings, &grant(harness, 1, "tok-1")).unwrap();
                }
                for dir in homes(&paths, harness) {
                    write_copy(&dir.join("auth.json"), &persons(harness));
                    copies.push(dir.join("auth.json"));
                }
            }
            fence_sandbox_sleep(&paths, &settings).outcome.unwrap();
            for copy in copies {
                assert!(!there(&copy), "held {held}: {}", copy.display());
            }
            begin_session(&paths);
        }
    }

    /// A copy that could not go is looked for again at a turn with no
    /// take-back of its own, and before a sign-in is kept: once it is gone,
    /// the person's own is kept again.
    #[cfg(unix)]
    #[test]
    fn a_copy_left_is_tried_again_with_no_take_back_to_come() {
        for harness in HARNESSES {
            for by_turn in [true, false] {
                let (_dir, paths) = scratch();
                let settings = Settings::default();
                let dirs = homes(&paths, harness);
                let (stuck, own) = (dirs[0].join("auth.json"), dirs[1].join("auth.json"));
                apply(&paths, &settings, &grant(harness, 1, "tok-1")).unwrap();
                write_copy(&stuck, &hubs(harness, "tok-1"));
                let shut = super::proxied_tests::shut(&dirs[0], 0o500, || {
                    let why = apply(&paths, &settings, &taken_back(harness)).unwrap_err();
                    assert!(why.contains("auth.json"), "{why}");
                    let left = Held { unswept: true, granted_digests: BTreeSet::from([digest_of("tok-1")]), ..Held::default() };
                    assert_eq!(read_held(&paths, harness), Ok(Some(left)));
                    take_turn(&paths, &settings, harness, Some(&TurnAuth::Api)).unwrap();
                    assert!(copies_left(&paths, harness), "still there, and the turn runs");
                    write_copy(&own, &persons(harness));
                    assert_eq!(adopt(&paths, harness, &own), Ok(false));
                });
                if shut.is_none() {
                    return;
                }
                if by_turn {
                    take_turn(&paths, &settings, harness, None).unwrap();
                    assert!(!there(&stuck) && read_held(&paths, harness) == Ok(None), "{harness}");
                }
                write_copy(&own, &persons(harness));
                assert_eq!(adopt(&paths, harness, &own), Ok(true), "{harness} {by_turn}");
                assert!(!there(&stuck));
                assert_eq!(std::fs::read_to_string(shared(&paths, harness)).unwrap(), persons(harness));
            }
        }
    }

    /// A folder that cannot be read is said as the system says it, and the
    /// others are swept all the same.
    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_read_is_said_and_the_rest_swept() {
        let (_dir, paths) = scratch();
        let dirs = homes(&paths, "muse");
        for dir in &dirs {
            write_copy(&dir.join("auth.json"), "a copy");
        }
        // Another disk's folder of threads, the node's own by a link.
        std::fs::rename(paths.data.join("threads"), paths.data.join("away")).unwrap();
        std::os::unix::fs::symlink("away", paths.data.join("threads")).unwrap();
        let sweep = || sweep_copies(&paths, Copied::Muse, &["muse".to_owned()], Sweep::Every);
        if let Some(why) = super::proxied_tests::shut(&dirs[1], 0o000, || sweep().unwrap_err()) {
            assert!(why.contains("thr_b") && why.contains("os error"), "{why}");
            assert!(!there(&dirs[0].join("auth.json")) && there(&dirs[1].join("auth.json")));
        }
        assert_eq!(sweep(), Ok(()));
        assert!(dirs.iter().all(|dir| !there(&dir.join("auth.json"))));
        // The node never uses its folder of homes apart through a link:
        // what one leads to is not the node's to take away.
        let elsewhere = paths.data.join("elsewhere");
        std::fs::rename(paths.data.join("muse-overlays"), &elsewhere).unwrap();
        std::os::unix::fs::symlink("elsewhere", paths.data.join("muse-overlays")).unwrap();
        std::fs::write(elsewhere.join("thr_b/muse/auth.json"), "not the node's").unwrap();
        assert_eq!(sweep(), Ok(()));
        assert!(there(&elsewhere.join("thr_b/muse/auth.json")));
    }

    /// A key a process still running writes again once its grant's take-back
    /// is all done is let go wherever it is found, and never kept as what a
    /// later grant puts back; a new one of the person's is kept.
    #[test]
    fn a_credential_taken_back_never_comes_back_however_late_it_is_written() {
        for harness in HARNESSES {
            let (_dir, paths) = scratch();
            let settings = Settings::default();
            let at = homes(&paths, harness)[0].join("auth.json");
            let shared = shared(&paths, harness);
            for (version, token) in [(1, "tok-1"), (2, "tok-2")] {
                apply(&paths, &settings, &grant(harness, version, token)).unwrap();
            }
            assert_eq!(apply(&paths, &settings, &taken_back(harness)), Ok(true));
            assert_eq!(read_held(&paths, harness), Ok(None));
            assert_eq!(held_harnesses(&paths), Ok(Vec::new()), "nothing said to be held");
            let note = std::fs::read_to_string(taken_back_path(&paths, harness).unwrap()).unwrap();
            assert!(!note.contains("tok-"), "digests alone: {note}");
            for token in ["tok-1", "tok-2"] {
                write_copy(&at, &hubs(harness, token));
                assert_eq!(adopt(&paths, harness, &at), Ok(false));
                assert!(!there(&at) && !there(&shared), "{harness} {token}");
            }
            // Written in the shared home itself: not the person's to put back.
            std::fs::write(&shared, hubs(harness, "tok-2")).unwrap();
            apply(&paths, &settings, &grant(harness, 3, "tok-3")).unwrap();
            let held = read_held(&paths, harness).unwrap().unwrap();
            assert_eq!(held.kept.values().collect::<Vec<_>>(), [&Kept::File { body: None, modified: None, unverified: false }], "{harness}");
            assert_eq!(apply(&paths, &settings, &taken_back(harness)), Ok(true));
            assert!(!there(&shared), "{harness}: gone with the grant");
            // The person's own is kept, by a run and by a grant over it.
            write_copy(&at, &persons(harness));
            assert_eq!(adopt(&paths, harness, &at), Ok(true));
            apply(&paths, &settings, &grant(harness, 4, "tok-4")).unwrap();
            assert_eq!(apply(&paths, &settings, &taken_back(harness)), Ok(true));
            assert_eq!(std::fs::read_to_string(&shared).unwrap(), persons(harness));
            assert_eq!(fence_sandbox_sleep(&paths, &settings).outcome, Ok(Vec::new()), "a note of what was taken back holds up no sleep");
            begin_session(&paths);
        }
    }

    /// A Codex sign-in of the person's whose access token the hub had too is
    /// theirs all the same: its refresh token is never the hub's.
    #[test]
    fn the_persons_codex_sign_in_is_put_back_though_the_hub_had_its_token() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let shared = shared(&paths, "codex");
        std::fs::create_dir_all(shared.parent().unwrap()).unwrap();
        std::fs::write(&shared, persons("codex")).unwrap();
        for version in 1..=2 {
            apply(&paths, &settings, &grant("codex", version, "at-own")).unwrap();
            assert_eq!(apply(&paths, &settings, &taken_back("codex")), Ok(true));
            assert_eq!(std::fs::read_to_string(&shared).unwrap(), persons("codex"), "{version}");
        }
    }

    /// What was taken back that cannot be read: no copy is kept, and no
    /// grant is written over a sign-in that may be the person's only one.
    #[test]
    fn what_was_taken_back_unread_keeps_no_copy_and_loses_no_sign_in() {
        for harness in HARNESSES {
            let (_dir, paths) = scratch();
            let settings = Settings::default();
            let at = homes(&paths, harness)[0].join("auth.json");
            let shared = shared(&paths, harness);
            apply(&paths, &settings, &grant(harness, 1, "tok-1")).unwrap();
            apply(&paths, &settings, &taken_back(harness)).unwrap();
            std::fs::write(taken_back_path(&paths, harness).unwrap(), "not a note").unwrap();
            write_copy(&at, &persons(harness));
            assert_eq!(adopt(&paths, harness, &at), Ok(false));
            assert!(!there(&at) && !there(&shared), "{harness}");
            std::fs::write(&shared, hubs(harness, "maybe-own")).unwrap();
            assert!(apply(&paths, &settings, &grant(harness, 2, "tok-2")).unwrap_err().contains(TAKEN_BACK));
            assert_eq!(std::fs::read_to_string(&shared).unwrap(), hubs(harness, "maybe-own"), "{harness}");
            assert_eq!(read_held(&paths, harness), Ok(None));
        }
    }

    /// The note of what was taken back keeps the newest, all of the last
    /// take-back's among them; one that cannot be written fails it.
    #[test]
    fn what_was_taken_back_is_noted_newest_kept() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let set = |from: usize, to: usize| (from..to).map(|n| format!("{n:04}")).collect::<BTreeSet<_>>();
        note_taken_back(&paths, "muse", &set(0, 200), false).unwrap();
        note_taken_back(&paths, "muse", &set(0, 1), false).unwrap();
        note_taken_back(&paths, "muse", &set(200, 300), false).unwrap();
        let noted = read_taken_back(&paths, "muse").unwrap().digests;
        assert_eq!((noted.len(), noted.first().unwrap().as_str(), noted.last().unwrap().as_str()), (MOST_DIGESTS, "0045", "0299"));
        assert!(noted.contains(&"0000".to_owned()), "taken back again since");
        note_taken_back(&paths, "muse", &set(1000, 1300), false).unwrap();
        assert_eq!(read_taken_back(&paths, "muse").unwrap().digests.len(), 300, "every one of a take-back's");
        // A folder in its place: the take-back is not done, nor its digests
        // lost, and a late copy is let go all the same.
        let note = taken_back_path(&paths, "muse").unwrap();
        std::fs::remove_file(&note).unwrap();
        std::fs::create_dir(&note).unwrap();
        apply(&paths, &settings, &grant("muse", 1, "tok-1")).unwrap();
        assert!(apply(&paths, &settings, &taken_back("muse")).unwrap_err().contains(TAKEN_BACK));
        assert!(!there(&shared(&paths, "muse")), "taken away all the same");
        let left = Held { granted_digests: BTreeSet::from([digest_of("tok-1")]), ..Held::default() };
        assert_eq!(read_held(&paths, "muse"), Ok(Some(left)));
        assert!(is_taken_back(&paths, "muse", &hubs("muse", "tok-1")));
        // Once it can be, the next turn's try is all it takes.
        std::fs::remove_dir(&note).unwrap();
        take_turn(&paths, &settings, "muse", Some(&TurnAuth::Api)).unwrap();
        assert_eq!(read_held(&paths, "muse"), Ok(None));
        assert_eq!(read_taken_back(&paths, "muse").unwrap().digests, [digest_of("tok-1")]);
    }

    /// A note left with nothing to do goes at the next turn.
    #[test]
    fn a_note_left_with_nothing_to_do_goes_at_the_next_turn() {
        let (_dir, paths) = scratch();
        write_private(&paths, &grants_dir(&paths), &held_path(&paths, "codex").unwrap(), &note_of(&Held::default()).unwrap()).unwrap();
        take_turn(&paths, &Settings::default(), "codex", Some(&TurnAuth::Api)).unwrap();
        assert_eq!(read_held(&paths, "codex"), Ok(None));
    }

    /// The note is written before the grant's files: where it cannot be, no
    /// credential is; where none of them could be, it is made what it was,
    /// so no later take-back writes over what the person did since; where
    /// some were, it stays, and a take-back knows of them.
    #[cfg(unix)]
    #[test]
    fn a_grant_is_noted_before_its_credential_is_written() {
        for harness in HARNESSES {
            let (_dir, paths) = scratch();
            let settings = Settings::default();
            let shared = shared(&paths, harness);
            std::fs::create_dir_all(shared.parent().unwrap()).unwrap();
            std::fs::write(&shared, persons(harness)).unwrap();
            std::fs::create_dir_all(grants_dir(&paths)).unwrap();
            let first = grant(harness, 1, "tok-1");
            let own = || std::fs::read_to_string(&shared).unwrap() == persons(harness);
            let shut = super::proxied_tests::shut(&grants_dir(&paths), 0o500, || {
                assert!(apply(&paths, &settings, &first).is_err());
                assert!(own(), "{harness}: no note, no credential");
            });
            if shut.is_none() {
                return;
            }
            // Its one file could not be written: no note is left of it, and
            // the sign-in the person makes next is theirs, whatever is taken
            // back.
            super::proxied_tests::shut(shared.parent().unwrap(), 0o500, || {
                assert!(apply(&paths, &settings, &first).unwrap_err().contains("auth.json"));
                assert!(own());
                assert_eq!(read_held(&paths, harness), Ok(None), "{harness}: nothing written, nothing noted");
            });
            let newer = persons(harness).replace("-own", "-newer");
            std::fs::write(&shared, &newer).unwrap();
            assert_eq!(apply(&paths, &settings, &taken_back(harness)), Ok(false));
            assert_eq!(std::fs::read_to_string(&shared).unwrap(), newer, "{harness}: never written over");
            std::fs::write(&shared, persons(harness)).unwrap();
            // The first of two written, the second not: the note stays, and
            // the take-back puts the person's back.
            let beside = shared.parent().unwrap().join("beside");
            std::fs::create_dir(&beside).unwrap();
            let path = beside.join("more.json").strip_prefix(paths.harness_home(harness).unwrap()).unwrap().to_string_lossy().into_owned();
            let mut two = first.clone();
            two.files.push(GrantFile { path: format!("{{home}}/{path}"), write: GrantWrite::Whole { body: "{}".into() } });
            super::proxied_tests::shut(&beside, 0o500, || {
                assert!(apply(&paths, &settings, &two).unwrap_err().contains("more.json"));
                assert_eq!(std::fs::read_to_string(&shared).unwrap(), hubs(harness, "tok-1"), "{harness}: written");
                let held = read_held(&paths, harness).unwrap().unwrap();
                assert!(matches!(&held.kept[&*shared.to_string_lossy()], Kept::File { body: Some(body), modified: Some(_), .. } if *body == persons(harness)));
                assert_eq!((held.kept.len(), held.granted_digests.clone()), (2, BTreeSet::from([digest_of("tok-1")])));
                assert_eq!((held.account.as_str(), account_name(&paths, harness)), ("", None), "not held yet");
                assert!(holds_non_renewable_grant(&paths, harness));
            });
            // The same grant again never takes what it wrote for the
            // person's, and the take-back puts theirs back.
            apply(&paths, &settings, &first).unwrap();
            assert_eq!(apply(&paths, &settings, &first), Ok(false), "{harness}: held as it is");
            // A later one that cannot be written leaves the note of the one
            // held as it was.
            let before = read_held(&paths, harness).unwrap();
            super::proxied_tests::shut(shared.parent().unwrap(), 0o500, || {
                apply(&paths, &settings, &grant(harness, 2, "tok-2")).unwrap_err();
                assert_eq!(read_held(&paths, harness).unwrap(), before, "{harness}");
            });
            assert_eq!(apply(&paths, &settings, &taken_back(harness)), Ok(true));
            assert!(own() && read_held(&paths, harness) == Ok(None), "{harness}");
        }
    }

    /// A sign-in with `token`, told from the hub's by nothing but it: a
    /// Codex one with a refresh token beside it.
    fn with_token(harness: &str, token: &str) -> String {
        if harness == "muse" { hubs(harness, token) } else { json!({ "OPENAI_API_KEY": null, "tokens": { "access_token": token, "refresh_token": "rt-own" } }).to_string() }
    }

    fn on_account() -> TurnAuth {
        TurnAuth::Account { grant: None }
    }

    /// A credential taken back that its harness writes into its shared home
    /// after, where no grant is held, goes at the next turn in either mode,
    /// take-back or sleep; the person's own, or anything while a grant is
    /// held, never does.
    #[test]
    fn a_credential_taken_back_written_into_the_shared_home_goes() {
        for harness in HARNESSES {
            let (_dir, paths) = scratch();
            let settings = Settings::default();
            let shared = shared(&paths, harness);
            assert_eq!(clear_revoked_shared(&paths, harness), Ok(false), "nothing taken back yet");
            apply(&paths, &settings, &grant(harness, 1, "tok-1")).unwrap();
            take_turn(&paths, &settings, harness, Some(&on_account())).unwrap();
            assert!(there(&shared), "{harness}: held");
            apply(&paths, &settings, &taken_back(harness)).unwrap();
            assert_eq!(clear_revoked_shared(&paths, harness), Ok(false), "{harness}: none there");
            for (way, by) in [("account", Some(on_account())), ("api", Some(TurnAuth::Api)), ("take-back", None)] {
                std::fs::write(&shared, hubs(harness, "tok-1")).unwrap();
                match by {
                    Some(auth) => drop(take_turn(&paths, &settings, harness, Some(&auth)).unwrap()),
                    None => assert_eq!(apply(&paths, &settings, &taken_back(harness)), Ok(true), "{harness}"),
                }
                assert!(!there(&shared), "{harness} by {way}");
                std::fs::write(&shared, persons(harness)).unwrap();
                take_turn(&paths, &settings, harness, Some(&on_account())).unwrap();
                assert_eq!(apply(&paths, &settings, &taken_back(harness)), Ok(false));
                assert_eq!(std::fs::read_to_string(&shared).unwrap(), persons(harness), "{harness}: the person's own");
            }
            // One an earlier take-back left to finish: none is held either.
            std::fs::write(&shared, hubs(harness, "tok-1")).unwrap();
            let left = Held { links_left: BTreeSet::from(["x".to_owned()]), ..Held::default() };
            write_private(&paths, &grants_dir(&paths), &held_path(&paths, harness).unwrap(), &note_of(&left).unwrap()).unwrap();
            assert_eq!(clear_revoked_shared(&paths, harness), Ok(true));
            std::fs::remove_file(held_path(&paths, harness).unwrap()).unwrap();
            // Granted again: held, though taken back once.
            apply(&paths, &settings, &grant(harness, 1, "tok-1")).unwrap();
            take_turn(&paths, &settings, harness, Some(&on_account())).unwrap();
            assert!(there(&shared), "{harness}: granted again");
            apply(&paths, &settings, &taken_back(harness)).unwrap();
            std::fs::write(&shared, hubs(harness, "tok-1")).unwrap();
            assert_eq!(fence_sandbox_sleep(&paths, &settings).outcome, Ok(Vec::new()));
            assert!(!there(&shared), "{harness} by sleep");
            std::fs::write(&shared, persons(harness)).unwrap();
            assert_eq!(fence_sandbox_sleep(&paths, &settings).outcome, Ok(Vec::new()));
            assert!(there(&shared), "{harness}: the person's own");
            begin_session(&paths);
        }
    }

    /// One that cannot go: no turn runs on it, and no take-back or sleep is
    /// said done; a turn through the gateway, which never reads it, runs. A
    /// link in its place is never taken away.
    #[cfg(unix)]
    #[test]
    fn a_shared_credential_taken_back_that_cannot_go_is_said() {
        for harness in HARNESSES {
            let (_dir, paths) = scratch();
            let settings = Settings::default();
            let shared = shared(&paths, harness);
            apply(&paths, &settings, &grant(harness, 1, "tok-1")).unwrap();
            apply(&paths, &settings, &taken_back(harness)).unwrap();
            std::fs::write(&shared, hubs(harness, "tok-1")).unwrap();
            let shut = super::proxied_tests::shut(shared.parent().unwrap(), 0o500, || {
                let why = take_turn(&paths, &settings, harness, Some(&on_account())).unwrap_err();
                assert!(why.contains("auth.json") && !why.contains("tok-1"), "{why}");
                take_turn(&paths, &settings, harness, Some(&TurnAuth::Api)).unwrap();
                apply(&paths, &settings, &taken_back(harness)).unwrap_err();
                let why = fence_sandbox_sleep(&paths, &settings).outcome.unwrap_err();
                assert!(why.contains(harness) && why.contains("auth.json"), "{why}");
                begin_session(&paths);
            });
            if shut.is_none() {
                return;
            }
            take_turn(&paths, &settings, harness, Some(&on_account())).unwrap();
            assert!(!there(&shared), "{harness}");
            let elsewhere = paths.data.join("elsewhere.json");
            std::fs::write(&elsewhere, hubs(harness, "tok-1")).unwrap();
            std::os::unix::fs::symlink(&elsewhere, &shared).unwrap();
            assert_eq!(clear_revoked_shared(&paths, harness), Ok(false));
            assert!(there(&shared) && there(&elsewhere), "{harness}: a link");
        }
    }

    /// `held` written as `harness`'s note.
    fn note(paths: &Paths, harness: &str, held: &Held) {
        write_private(paths, &grants_dir(paths), &held_path(paths, harness).unwrap(), &note_of(held).unwrap()).unwrap();
    }

    /// Claude Code's grant and sign-in file with the others', which are
    /// [`grant`]'s: one key of its file, the rest its own.
    fn any_grant(paths: &Paths, harness: &str, token: &str) -> (HarnessGrant, PathBuf, String) {
        if harness != "claude-code" {
            return (grant(harness, 1, token), shared(paths, harness), persons(harness));
        }
        let path = "{home}/.claude/.credentials.json".to_owned();
        let write = GrantWrite::Key { key: "claudeAiOauth".into(), value: json!({ "accessToken": token }) };
        let grant = HarnessGrant { harness: harness.into(), account: "Hub".into(), version: 1, expires_at: None, files: vec![GrantFile { path, write }], revoked: false };
        let own = json!({ "claudeAiOauth": { "accessToken": "own", "refreshToken": "own-refresh" } });
        (grant, paths.harness_home(harness).unwrap().join(".claude/.credentials.json"), own.to_string())
    }

    /// A take-back that could not put a sign-in back is tried again by a
    /// turn with no grant: while it still cannot be, none runs on the
    /// account, which would be on what the hub took back; one through the
    /// gateway does. Once it can be, the person's own is back before the turn
    /// runs, on the account or not.
    #[cfg(unix)]
    #[test]
    fn no_turn_runs_on_a_sign_in_taken_back_that_is_not_put_back_yet() {
        for harness in ["codex", "codex-security", "muse", "claude-code"] {
            for back_by in [on_account(), TurnAuth::Api] {
                let (_dir, paths) = scratch();
                let settings = Settings::default();
                let (grant, at, own) = any_grant(&paths, harness, "tok-1");
                std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                std::fs::write(&at, &own).unwrap();
                apply(&paths, &settings, &grant).unwrap();
                let shut = super::proxied_tests::shut(at.parent().unwrap(), 0o500, || {
                    apply(&paths, &settings, &HarnessGrant { revoked: true, files: Vec::new(), ..grant.clone() }).unwrap_err();
                    for _ in 0..2 {
                        let held = read_held(&paths, harness).unwrap().unwrap();
                        assert!(held.taken_back && held.kept.len() == 1, "{harness}: {held:?}");
                        let why = take_turn(&paths, &settings, harness, Some(&on_account())).unwrap_err();
                        assert!(why.contains("could not be put back yet") && why.contains(&*at.parent().unwrap().to_string_lossy()) && !why.contains("tok-1"), "{why}");
                        assert_eq!(take_turn(&paths, &settings, harness, Some(&TurnAuth::Api)), Ok(RunAuth::Api), "{harness}");
                        assert_eq!(take_turn(&paths, &settings, harness, None), Ok(RunAuth::Api), "{harness}: an older hub");
                    }
                    assert!(std::fs::read_to_string(&at).unwrap().contains("tok-1"), "{harness}: still the hub's");
                });
                if shut.is_none() {
                    return;
                }
                take_turn(&paths, &settings, harness, Some(&back_by)).unwrap();
                let (now, own): (Value, Value) = (serde_json::from_str(&std::fs::read_to_string(&at).unwrap()).unwrap(), serde_json::from_str(&own).unwrap());
                assert_eq!((now, read_held(&paths, harness)), (own, Ok(None)), "{harness}: the person's own");
                assert_eq!(take_turn(&paths, &settings, harness, Some(&on_account())), Ok(RunAuth::Account));
            }
        }
    }

    /// So too where the note could not be written either, and still says the
    /// grant is held: this node knows it was taken back, till it is put back
    /// or granted again. A grant held is run on by such a turn as ever.
    #[cfg(unix)]
    #[test]
    fn no_turn_runs_on_a_sign_in_taken_back_whose_note_could_not_say_so() {
        use super::proxied_tests::shut;
        for harness in ["codex", "codex-security", "muse", "claude-code"] {
            for granted_again in [false, true] {
                let (_dir, paths) = scratch();
                let settings = Settings::default();
                let (grant, at, own) = any_grant(&paths, harness, "tok-1");
                std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                std::fs::write(&at, &own).unwrap();
                apply(&paths, &settings, &grant).unwrap();
                let turn = |auth: TurnAuth| take_turn(&paths, &settings, harness, Some(&auth));
                assert_eq!(turn(on_account()), Ok(RunAuth::Account), "{harness}: held");
                assert!(std::fs::read_to_string(&at).unwrap().contains("tok-1"), "{harness}: and left as it is");
                let before = read_held(&paths, harness).unwrap();
                let shut = shut(at.parent().unwrap(), 0o500, || {
                    shut(&grants_dir(&paths), 0o500, || {
                        apply(&paths, &settings, &HarnessGrant { revoked: true, files: Vec::new(), ..grant.clone() }).unwrap_err();
                        for _ in 0..2 {
                            assert_eq!(read_held(&paths, harness).unwrap(), before, "{harness}: the note says it is held");
                            let why = turn(on_account()).unwrap_err();
                            assert!(why.contains("could not be put back yet") && !why.contains("tok-1"), "{why}");
                            assert_eq!(turn(TurnAuth::Api), Ok(RunAuth::Api), "{harness}");
                        }
                    })
                });
                if shut.flatten().is_none() {
                    return;
                }
                if granted_again {
                    apply(&paths, &settings, &grant).unwrap();
                    assert_eq!(turn(on_account()), Ok(RunAuth::Account), "{harness}");
                    assert!(std::fs::read_to_string(&at).unwrap().contains("tok-1"), "{harness}: held again");
                    continue;
                }
                assert_eq!(turn(on_account()), Ok(RunAuth::Account), "{harness}");
                let (now, own): (Value, Value) = (serde_json::from_str(&std::fs::read_to_string(&at).unwrap()).unwrap(), serde_json::from_str(&own).unwrap());
                assert_eq!((now, read_held(&paths, harness)), (own, Ok(None)), "{harness}: the person's own");
            }
        }
    }

    /// A note that cannot be read may say its grant was taken back: no turn
    /// with no grant runs on the account, one through the gateway does. A
    /// take-back that failed on it is known once it can be read again, though
    /// it says the grant is held.
    #[test]
    fn no_turn_runs_on_the_account_while_its_note_cannot_be_read() {
        for harness in ["codex", "codex-security", "muse", "claude-code"] {
            let (_dir, paths) = scratch();
            let settings = Settings::default();
            let (grant, at, own) = any_grant(&paths, harness, "tok-1");
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(&at, &own).unwrap();
            apply(&paths, &settings, &grant).unwrap();
            let noted = held_path(&paths, harness).unwrap();
            let said = std::fs::read_to_string(&noted).unwrap();
            std::fs::write(&noted, "not a note").unwrap();
            for taken_back in [false, true] {
                if taken_back {
                    apply(&paths, &settings, &HarnessGrant { revoked: true, files: Vec::new(), ..grant.clone() }).unwrap_err();
                }
                let why = take_turn(&paths, &settings, harness, Some(&on_account())).unwrap_err();
                assert!(why.contains(&format!("{harness}.json")) && !why.contains("tok-1"), "{why}");
                assert_eq!(take_turn(&paths, &settings, harness, Some(&TurnAuth::Api)), Ok(RunAuth::Api), "{harness}");
                assert_eq!(take_turn(&paths, &settings, harness, None), Ok(RunAuth::Api), "{harness}: an older hub");
            }
            std::fs::write(&noted, said).unwrap();
            assert_eq!(take_turn(&paths, &settings, harness, Some(&on_account())), Ok(RunAuth::Account));
            let (now, own): (Value, Value) = (serde_json::from_str(&std::fs::read_to_string(&at).unwrap()).unwrap(), serde_json::from_str(&own).unwrap());
            assert_eq!((now, read_held(&paths, harness)), (own, Ok(None)), "{harness}: the person's own");
        }
    }

    /// The harnesses with a sign-in a grant writes over in a home of theirs.
    const SIGNED_IN: [&str; 4] = ["codex", "codex-security", "muse", "claude-code"];

    fn json_at(at: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(at).unwrap()).unwrap()
    }

    /// `harness`'s grant written over the person's own, its note then one that
    /// cannot be read, a take-back failed on it, and the note let go by hand:
    /// that take-back, where the harness reads its sign-in, and the person's.
    fn note_let_go(paths: &Paths, harness: &str) -> (HarnessGrant, PathBuf, String) {
        let settings = Settings::default();
        let (grant, at, own) = any_grant(paths, harness, "tok-1");
        let back = HarnessGrant { revoked: true, files: Vec::new(), ..grant.clone() };
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, &own).unwrap();
        apply(paths, &settings, &grant).unwrap();
        let noted = held_path(paths, harness).unwrap();
        std::fs::write(&noted, "not a note").unwrap();
        apply(paths, &settings, &back).unwrap_err();
        std::fs::remove_file(&noted).unwrap();
        (back, at, own)
    }

    /// The note of a take-back that failed on it let go by hand: the hub's
    /// credential is where the harness reads it still, so no turn runs on the
    /// account, one that carries the take-back among them, till it is gone,
    /// is the person's, or a grant is written. A turn through the gateway
    /// runs all along.
    #[test]
    fn no_turn_runs_on_the_account_once_the_note_of_its_take_back_is_gone() {
        for harness in SIGNED_IN {
            for way in ["removed", "signed in again", "granted"] {
                let (_dir, paths) = scratch();
                let settings = Settings::default();
                let (back, at, own) = note_let_go(&paths, harness);
                let turn = |auth: TurnAuth| take_turn(&paths, &settings, harness, Some(&auth));
                let copied = Copied::of(harness).is_some();
                let copy = copied.then(|| homes(&paths, harness)[0].join("auth.json"));
                if let Some(copy) = &copy {
                    write_copy(copy, &hubs(harness, "tok-1"));
                }
                for _ in 0..2 {
                    for why in [turn(on_account()).unwrap_err(), turn(TurnAuth::Account { grant: Some(back.clone()) }).unwrap_err(), apply(&paths, &settings, &back).unwrap_err()] {
                        assert!(why.contains(&*at.to_string_lossy()) && !why.contains("tok-1"), "{harness}: {why}");
                    }
                    assert_eq!(turn(TurnAuth::Api), Ok(RunAuth::Api), "{harness}");
                    assert_eq!(take_turn(&paths, &settings, harness, None), Ok(RunAuth::Api), "{harness}: an older hub");
                    assert!(std::fs::read_to_string(&at).unwrap().contains("tok-1"), "{harness}: never taken away, as it may be the person's");
                    assert_eq!((copies_left(&paths, harness), holds_non_renewable_grant(&paths, harness)), (copied, copied), "{harness}: no copy is kept as the person's");
                }
                match way {
                    "removed" => {
                        std::fs::remove_file(&at).unwrap();
                        assert_eq!(turn(on_account()), Ok(RunAuth::Account), "{harness}");
                        std::fs::write(&at, &own).unwrap();
                    }
                    // Muse Code's own key is told from the hub's by nothing.
                    "signed in again" if harness == "muse" => {
                        std::fs::write(&at, &own).unwrap();
                        turn(on_account()).unwrap_err();
                        continue;
                    }
                    "signed in again" => std::fs::write(&at, &own).unwrap(),
                    _ => {
                        apply(&paths, &settings, &HarnessGrant { version: 2, ..any_grant(&paths, harness, "tok-2").0 }).unwrap();
                        assert_eq!(turn(on_account()), Ok(RunAuth::Account), "{harness}: held");
                        assert!(std::fs::read_to_string(&at).unwrap().contains("tok-2"), "{harness}");
                        apply(&paths, &settings, &HarnessGrant { version: 2, ..back }).unwrap();
                        assert!(!std::fs::read_to_string(&at).unwrap_or_default().contains("tok-"), "{harness}: the hub's from before is never put back");
                        assert_eq!(turn(on_account()), Ok(RunAuth::Account), "{harness}");
                        continue;
                    }
                }
                for _ in 0..2 {
                    assert_eq!(turn(on_account()), Ok(RunAuth::Account), "{harness} {way}");
                    assert_eq!(apply(&paths, &settings, &back), Ok(false), "{harness} {way}: nothing left");
                }
                assert_eq!(std::fs::read_to_string(&at).unwrap(), own, "{harness} {way}: the person's own");
                assert!(copy.is_none_or(|copy| !there(&copy)) && !copies_left(&paths, harness), "{harness} {way}: nor a copy of the hub's");
            }
        }
    }

    /// Nor does a sandbox sleep on it: no note says it is held.
    #[test]
    fn no_sandbox_sleeps_on_a_credential_whose_note_is_gone() {
        for harness in SIGNED_IN {
            let (_dir, paths) = scratch();
            let settings = Settings::default();
            let (_, at, _) = note_let_go(&paths, harness);
            let why = fence_sandbox_sleep(&paths, &settings).outcome.unwrap_err();
            assert!(why.contains(&*at.to_string_lossy()) && !why.contains("tok-1"), "{why}");
            std::fs::remove_file(&at).unwrap();
            assert_eq!(fence_sandbox_sleep(&paths, &settings).outcome, Ok(Vec::new()), "{harness}");
            begin_session(&paths);
        }
    }

    /// A sign-in put back while the note can be neither written nor let go
    /// is the person's from then: one they make since is never written over
    /// by a turn, a take-back or a sleep that tries again, nor lost to a
    /// grant after it. No turn runs on the account till the note is right.
    #[cfg(unix)]
    #[test]
    fn a_sign_in_put_back_is_never_put_back_again_though_its_note_is_stuck() {
        for harness in SIGNED_IN {
            for (said, granted_again) in [(true, false), (true, true), (false, false), (false, true)] {
                let (_dir, paths) = scratch();
                let settings = Settings::default();
                let (grant, at, own) = any_grant(&paths, harness, "tok-1");
                let back = HarnessGrant { revoked: true, files: Vec::new(), ..grant.clone() };
                let newer = own.replace("own", "newer");
                let is = |text: &str| assert_eq!(json_at(&at), serde_json::from_str::<Value>(text).unwrap(), "{harness} said {said}");
                std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                std::fs::write(&at, &own).unwrap();
                apply(&paths, &settings, &grant).unwrap();
                if said {
                    note(&paths, harness, &Held { taken_back: true, ..read_held(&paths, harness).unwrap().unwrap() });
                }
                let before = read_held(&paths, harness).unwrap();
                let turn = |auth: TurnAuth| take_turn(&paths, &settings, harness, Some(&auth));
                let shut = super::proxied_tests::shut(&grants_dir(&paths), 0o500, || {
                    apply(&paths, &settings, &back).unwrap_err();
                    is(&own);
                    std::fs::write(&at, &newer).unwrap();
                    for _ in 0..2 {
                        let why = turn(on_account()).unwrap_err();
                        assert!(why.contains("could not be noted yet") && !why.contains("tok-1"), "{why}");
                        is(&newer);
                        assert_eq!(turn(TurnAuth::Api), Ok(RunAuth::Api), "{harness}");
                        apply(&paths, &settings, &back).unwrap_err();
                        is(&newer);
                    }
                    fence_sandbox_sleep(&paths, &settings).outcome.unwrap_err();
                    begin_session(&paths);
                    is(&newer);
                    assert_eq!(read_held(&paths, harness).unwrap(), before, "{harness}: the note is stuck");
                    // A grant that cannot be noted is not written, and
                    // changes nothing of that.
                    apply(&paths, &settings, &grant).unwrap_err();
                    turn(on_account()).unwrap_err();
                    is(&newer);
                });
                if shut.is_none() {
                    return;
                }
                if granted_again {
                    assert_eq!(apply(&paths, &settings, &grant), Ok(true));
                    assert!(std::fs::read_to_string(&at).unwrap().contains("tok-1"));
                    assert_eq!(turn(on_account()), Ok(RunAuth::Account), "{harness}: held");
                    assert!(std::fs::read_to_string(&at).unwrap().contains("tok-1"), "{harness}: and left as it is");
                    apply(&paths, &settings, &back).unwrap();
                } else {
                    assert_eq!(turn(on_account()), Ok(RunAuth::Account), "{harness}");
                }
                is(&newer);
                assert_eq!(read_held(&paths, harness), Ok(None), "{harness}");
            }
        }
    }

    /// Nor is any of that lost to a grant that could not be noted either:
    /// one that had nothing to write (the person's file is where it writes
    /// only a missing one), or whose file was written before its note
    /// failed. No turn runs on the account, and a file put back is put back
    /// again only where that grant wrote it.
    #[cfg(unix)]
    #[test]
    fn a_grant_that_cannot_be_noted_forgets_nothing_of_the_take_back_before() {
        for harness in SIGNED_IN {
            for said in [true, false] {
                for way in ["only if missing", "written"] {
                    let (_dir, paths) = scratch();
                    let settings = Settings::default();
                    let (grant, at, own) = any_grant(&paths, harness, "tok-1");
                    let back = HarnessGrant { revoked: true, files: Vec::new(), ..grant.clone() };
                    let newer = own.replace("own", "newer");
                    let case = format!("{harness}, said {said}, {way}");
                    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                    std::fs::write(&at, &own).unwrap();
                    apply(&paths, &settings, &grant).unwrap();
                    let hubs = std::fs::read_to_string(&at).unwrap();
                    if said {
                        note(&paths, harness, &Held { taken_back: true, ..read_held(&paths, harness).unwrap().unwrap() });
                    }
                    let turn = || take_turn(&paths, &settings, harness, Some(&on_account()));
                    let is = |text: &str| assert_eq!(json_at(&at), serde_json::from_str::<Value>(text).unwrap(), "{case}");
                    let shut = super::proxied_tests::shut(&grants_dir(&paths), 0o500, || {
                        apply(&paths, &settings, &back).unwrap_err();
                        is(&own);
                        let again = match way {
                            "only if missing" => {
                                std::fs::write(&at, &newer).unwrap();
                                let files = grant.files.iter().map(|file| GrantFile { path: file.path.clone(), write: GrantWrite::IfAbsent { body: hubs.clone() } }).collect();
                                HarnessGrant { files, ..grant.clone() }
                            }
                            _ => HarnessGrant { version: 2, ..any_grant(&paths, harness, "tok-2").0 },
                        };
                        apply(&paths, &settings, &again).unwrap_err();
                        for _ in 0..2 {
                            let why = turn().expect_err(&case);
                            assert!(!why.contains("tok-"), "{why}");
                            apply(&paths, &settings, &back).unwrap_err();
                            fence_sandbox_sleep(&paths, &settings).outcome.unwrap_err();
                            begin_session(&paths);
                            match way {
                                "only if missing" => is(&newer),
                                _ => is(&own),
                            }
                        }
                    });
                    if shut.is_none() {
                        return;
                    }
                    assert_eq!((turn(), read_held(&paths, harness)), (Ok(RunAuth::Account), Ok(None)), "{case}");
                }
            }
        }
    }

    /// The hub's credential written again by a process still running on it
    /// once a take-back put the person's own back, and the very same grant
    /// sent again, the note stuck all along (or till that grant): it is never
    /// taken for the person's, nor for put back. Held again where the note
    /// says so; else no turn runs on the account till the person's own is
    /// back, whoever tries that and once the note is no longer stuck too.
    #[cfg(unix)]
    #[test]
    fn a_credential_written_again_and_granted_again_is_never_kept_for_the_persons() {
        // Antigravity's as the hub grants it, a renewable sign-in or a lease:
        // two files, the second no sign-in.
        let any = |paths: &Paths, case: &str| {
            let Some(account) = case.strip_prefix("antigravity on ") else { return (case.to_owned(), any_grant(paths, case, "tok-1")) };
            let refresh = if is_leased_account(account) { "" } else { "1//hub" };
            let token = GrantFile { path: format!("{{home}}/{ANTIGRAVITY_SIGN_IN}"), write: GrantWrite::Whole { body: format!("{:#}\n", json!({ "token": "tok-1", "refresh_token": refresh })) } };
            let auth = GrantFile { path: "{home}/.gemini/antigravity-acp/settings.json".into(), write: GrantWrite::Key { key: "auth".into(), value: json!({ "type": "oauth-personal" }) } };
            let grant = HarnessGrant { harness: "antigravity".into(), account: account.into(), version: 1, expires_at: None, files: vec![token, auth], revoked: false };
            ("antigravity".to_owned(), (grant, paths.harness_home("antigravity").unwrap().join(ANTIGRAVITY_SIGN_IN), json!({ "token": "own", "refresh_token": "1//own" }).to_string()))
        };
        for case in SIGNED_IN.into_iter().chain(["antigravity on Antigravity", "antigravity on pill-router:ag-1"]) {
            for said in [false, true] {
                for way in ["left till it can be noted", "tried again", "slept on", "granted once it can be noted"] {
                    let (_dir, paths) = scratch();
                    let settings = Settings::default();
                    let (harness, (grant, at, own)) = any(&paths, case);
                    let harness = harness.as_str();
                    let case = format!("{case}, said {said}, {way}");
                    let back = HarnessGrant { revoked: true, files: Vec::new(), ..grant.clone() };
                    let is_own = || assert_eq!(json_at(&at), serde_json::from_str::<Value>(&own).unwrap(), "{case}");
                    let is_hubs = || std::fs::read_to_string(&at).unwrap().contains("tok-1");
                    let turn = || take_turn(&paths, &settings, harness, Some(&on_account()));
                    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                    std::fs::write(&at, &own).unwrap();
                    apply(&paths, &settings, &grant).unwrap();
                    // As its harness writes it: Antigravity adds its project.
                    let mut hubs = json_at(&at);
                    if is_antigravity(harness) {
                        hubs["project_id"] = json!("proj-1");
                    }
                    if said {
                        note(&paths, harness, &Held { taken_back: true, ..read_held(&paths, harness).unwrap().unwrap() });
                    }
                    let shut = super::proxied_tests::shut(&grants_dir(&paths), 0o500, || {
                        apply(&paths, &settings, &back).unwrap_err();
                        is_own();
                        std::fs::write(&at, hubs.to_string()).unwrap();
                        if way == "granted once it can be noted" {
                            return;
                        }
                        let again = apply(&paths, &settings, &grant);
                        assert!(is_hubs(), "{case}");
                        if said {
                            again.expect_err(&case);
                            assert!(is_marked_not_put_back(&paths, harness), "{case}");
                        } else {
                            // The note says it is held, and what was there before.
                            assert_eq!(again, Ok(true), "{case}: held again");
                            assert_eq!((turn(), is_hubs()), (Ok(RunAuth::Account), true), "{case}");
                        }
                        match way {
                            "tried again" => {
                                for _ in 0..2 {
                                    apply(&paths, &settings, &back).unwrap_err();
                                    is_own();
                                    assert!(!turn().expect_err(&case).contains("tok-"), "{case}");
                                    is_own();
                                }
                            }
                            "slept on" => {
                                fence_sandbox_sleep(&paths, &settings).outcome.unwrap_err();
                                begin_session(&paths);
                                is_own();
                            }
                            _ => {}
                        }
                    });
                    if shut.is_none() {
                        return;
                    }
                    if way == "granted once it can be noted" {
                        assert_eq!(apply(&paths, &settings, &grant), Ok(true), "{case}");
                        assert_eq!((turn(), is_hubs()), (Ok(RunAuth::Account), true), "{case}: held");
                        apply(&paths, &settings, &back).unwrap();
                    } else if way == "left till it can be noted" && !said {
                        apply(&paths, &settings, &back).unwrap();
                    }
                    assert_eq!(turn(), Ok(RunAuth::Account), "{case}");
                    is_own();
                    assert_eq!(read_held(&paths, harness), Ok(None), "{case}");
                }
            }
        }
    }

    /// A grants' folder that can be entered but not listed may hold a note
    /// this node knows nothing of: no sandbox sleeps on it. One that is not
    /// there holds none.
    #[cfg(unix)]
    #[test]
    fn no_sandbox_sleeps_on_a_grants_folder_it_cannot_list() {
        use super::proxied_tests::shut;
        for harness in SIGNED_IN {
            for mode in [0o100, 0o111] {
                let (_dir, paths) = scratch();
                let settings = Settings::default();
                assert_eq!(held_harnesses(&paths), Ok(Vec::new()), "no folder");
                let (grant, at, own) = any_grant(&paths, harness, "tok-1");
                std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                std::fs::write(&at, &own).unwrap();
                apply(&paths, &settings, &grant).unwrap();
                let grants = grants_dir(&paths);
                let Some(why) = shut(&grants, mode, || {
                    assert!(read_held(&paths, harness).unwrap().is_some(), "{harness}: it can be entered");
                    held_harnesses(&paths).unwrap_err();
                    fence_sandbox_sleep(&paths, &settings).outcome.expect_err(harness)
                }) else {
                    return;
                };
                assert_eq!(why.matches(&*grants.to_string_lossy()).count(), 1, "{harness}: said once: {why}");
                assert!(!why.contains("tok-1"), "{why}");
                assert_eq!(fence_sandbox_sleep(&paths, &settings).outcome, Ok(vec![harness.to_owned()]), "{harness}: once it can be");
                assert_eq!(json_at(&at), serde_json::from_str::<Value>(&own).unwrap(), "{harness}: put back");
                begin_session(&paths);
            }
        }
    }

    /// `harness`'s sign-in file holding the hub's `token`, as a process still
    /// running on it writes it: Claude Code's beside an MCP server's.
    fn hubs_again(harness: &str, token: &str) -> String {
        if harness == "claude-code" { claude_file(Some(json!({ "accessToken": token }))).to_string() } else { hubs(harness, token) }
    }

    /// The hub's credential written again once a take-back put the person's
    /// own back, the note stuck: theirs, which that note alone still has, is
    /// put back again, whoever tries (a turn, a take-back, a sleep, or what
    /// looks for the hub's alone), while the note is stuck and once it is
    /// not. Where there was none, the hub's goes. What is beside Claude
    /// Code's stays, as does any the person made since.
    #[cfg(unix)]
    #[test]
    fn a_credential_written_again_gives_way_to_the_persons_though_the_note_is_stuck() {
        for harness in SIGNED_IN {
            for (had, said, fresh) in [(true, true, false), (true, false, false), (false, false, false), (true, false, true), (false, true, true)] {
                for way in ["account", "api", "take-back", "sleep", "look"] {
                    for stuck in [true, false] {
                        let case = format!("{harness}, had {had}, said {said}, fresh {fresh}, {way}, stuck {stuck}");
                        let (_dir, paths) = scratch();
                        let settings = Settings::default();
                        let (grant, at, own) = any_grant(&paths, harness, "tok-1");
                        let back = HarnessGrant { revoked: true, files: Vec::new(), ..grant.clone() };
                        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                        if had {
                            std::fs::write(&at, &own).unwrap();
                        }
                        apply(&paths, &settings, &grant).unwrap();
                        if said {
                            note(&paths, harness, &Held { taken_back: true, ..read_held(&paths, harness).unwrap().unwrap() });
                        }
                        // What is there after: their own, none of the hub's.
                        let newer = own.replace("own", "newer");
                        let is_own = || {
                            if harness == "claude-code" {
                                let own: Value = serde_json::from_str(if fresh { &newer } else { &own }).unwrap();
                                let own = (had || fresh).then(|| own["claudeAiOauth"].clone());
                                assert_eq!(json_at(&at), claude_file(own), "{case}");
                            } else if had || fresh {
                                assert_eq!(std::fs::read_to_string(&at).unwrap(), if fresh { &*newer } else { &*own }, "{case}");
                            } else {
                                assert!(!there(&at), "{case}");
                            }
                        };
                        let go = || match way {
                            "account" => take_turn(&paths, &settings, harness, Some(&on_account())).map(drop),
                            "api" => take_turn(&paths, &settings, harness, Some(&TurnAuth::Api)).map(drop),
                            "take-back" => apply(&paths, &settings, &back).map(drop),
                            "sleep" => {
                                let slept = fence_sandbox_sleep(&paths, &settings).outcome.map(drop);
                                begin_session(&paths);
                                slept
                            }
                            _ => clear_revoked_shared(&paths, harness).map(drop),
                        };
                        let shut = super::proxied_tests::shut(&grants_dir(&paths), 0o500, || {
                            apply(&paths, &settings, &back).unwrap_err();
                            let since = match (fresh, harness) {
                                (true, "claude-code") => claude_file(Some(serde_json::from_str::<Value>(&newer).unwrap()["claudeAiOauth"].clone())).to_string(),
                                (true, _) => newer.clone(),
                                _ => hubs_again(harness, "tok-1"),
                            };
                            std::fs::write(&at, &since).unwrap();
                            for _ in 0..if stuck { 2 } else { 0 } {
                                let done = go();
                                assert_eq!(done.is_ok(), way == "api" || (way == "look" && fresh), "{case}: {done:?}");
                                assert!(!done.is_err_and(|why| why.contains("tok-")), "{case}");
                                is_own();
                                if !fresh {
                                    std::fs::write(&at, &since).unwrap();
                                }
                            }
                        });
                        if shut.is_none() {
                            return;
                        }
                        assert_eq!(go(), Ok(()), "{case}: no longer stuck");
                        is_own();
                        assert_eq!(take_turn(&paths, &settings, harness, Some(&on_account())), Ok(RunAuth::Account), "{case}");
                        is_own();
                        assert_eq!(read_held(&paths, harness), Ok(None), "{case}");
                    }
                }
            }
        }
    }

    /// An earlier node's note has no digests: Codex's written again is told
    /// by its shape, which is never the person's. And where what a stuck note
    /// has of before is itself the hub's, that is never put back for theirs:
    /// none is left.
    #[cfg(unix)]
    #[test]
    fn a_stuck_note_of_an_earlier_nodes_gives_only_the_persons_back() {
        for harness in HARNESSES {
            for kept_hubs in [false, true] {
                if !kept_hubs && harness == "muse" {
                    continue;
                }
                let case = format!("{harness}, the hub's kept {kept_hubs}");
                let (_dir, paths) = scratch();
                let settings = Settings::default();
                let shared = shared(&paths, harness);
                std::fs::create_dir_all(shared.parent().unwrap()).unwrap();
                if kept_hubs {
                    apply(&paths, &settings, &grant(harness, 1, "tok-1")).unwrap();
                    apply(&paths, &settings, &taken_back(harness)).unwrap();
                }
                let before = if kept_hubs { hubs(harness, "tok-1") } else { persons(harness) };
                let kept = BTreeMap::from([(shared.to_string_lossy().into_owned(), Kept::File { body: Some(before), modified: None, unverified: false })]);
                note(&paths, harness, &Held { account: "Hub".into(), version: 1, kept, ..Held::default() });
                std::fs::write(&shared, hubs(harness, "tok-1")).unwrap();
                let shut = super::proxied_tests::shut(&grants_dir(&paths), 0o500, || {
                    for _ in 0..2 {
                        apply(&paths, &settings, &taken_back(harness)).unwrap_err();
                        std::fs::write(&shared, hubs(harness, "tok-1")).unwrap();
                        take_turn(&paths, &settings, harness, Some(&on_account())).unwrap_err();
                        assert_eq!(std::fs::read_to_string(&shared).ok(), (!kept_hubs).then(|| persons(harness)), "{case}");
                        std::fs::write(&shared, hubs(harness, "tok-1")).unwrap();
                    }
                });
                if shut.is_none() {
                    return;
                }
                assert_eq!(take_turn(&paths, &settings, harness, Some(&on_account())), Ok(RunAuth::Account), "{case}");
                assert_eq!((std::fs::read_to_string(&shared).ok(), read_held(&paths, harness)), ((!kept_hubs).then(|| persons(harness)), Ok(None)), "{case}");
            }
        }
    }

    /// Where the person's own cannot be put back again, or whose is there
    /// cannot be told, no turn runs on the account, and the note, which alone
    /// has it, is kept till it can be.
    #[cfg(unix)]
    #[test]
    fn a_note_that_alone_has_the_persons_sign_in_is_kept_till_it_is_back() {
        use super::proxied_tests::shut;
        for harness in SIGNED_IN {
            for (what, noted) in [("home shut", false), ("home shut", true), ("half written", true), ("a linked folder", true)] {
                let case = format!("{harness}, {what}, noted {noted}");
                let (_dir, paths) = scratch();
                let settings = Settings::default();
                let (grant, at, own) = any_grant(&paths, harness, "tok-1");
                let back = HarnessGrant { revoked: true, files: Vec::new(), ..grant.clone() };
                let folder = at.parent().unwrap();
                std::fs::create_dir_all(folder).unwrap();
                std::fs::write(&at, &own).unwrap();
                apply(&paths, &settings, &grant).unwrap();
                let turn = || take_turn(&paths, &settings, harness, Some(&on_account()));
                let stuck = |f: &dyn Fn()| shut(&grants_dir(&paths), 0o500, f);
                let first = stuck(&|| {
                    apply(&paths, &settings, &back).unwrap_err();
                    std::fs::write(&at, if what == "half written" { "{ half".to_owned() } else { hubs_again(harness, "tok-1") }).unwrap();
                });
                if first.is_none() {
                    return;
                }
                let fails = || {
                    for _ in 0..2 {
                        for why in [turn().expect_err(&case), apply(&paths, &settings, &back).expect_err(&case)] {
                            assert!(!why.contains("tok-") && why.contains(&*folder.to_string_lossy()), "{case}: {why}");
                            assert_eq!(why.contains("could not be checked"), what != "home shut", "{case}: {why}");
                            assert!(!why.contains("is back"), "{case}: {why}");
                            assert!(is_marked_not_put_back(&paths, harness), "{case}");
                        }
                        fence_sandbox_sleep(&paths, &settings).outcome.expect_err(&case);
                        begin_session(&paths);
                        assert_eq!(read_held(&paths, harness).unwrap().unwrap().kept.len(), 1, "{case}: noted still");
                    }
                };
                match what {
                    "home shut" if noted => drop(shut(folder, 0o500, fails)),
                    "home shut" => drop(shut(folder, 0o500, || stuck(&fails))),
                    "half written" => {
                        fails();
                        assert_eq!(std::fs::read_to_string(&at).unwrap(), "{ half", "{case}: left as it is");
                        std::fs::write(&at, hubs_again(harness, "tok-1")).unwrap();
                    }
                    _ => {
                        let outside = paths.data.join("outside");
                        // Only a folder of its own inside the home.
                        let folder = if folder == paths.harness_home(harness).unwrap() { continue } else { folder };
                        std::fs::rename(folder, &outside).unwrap();
                        std::os::unix::fs::symlink(&outside, folder).unwrap();
                        fails();
                        std::fs::remove_file(folder).unwrap();
                        std::fs::rename(&outside, folder).unwrap();
                    }
                }
                assert_eq!(turn(), Ok(RunAuth::Account), "{case}");
                let own: Value = serde_json::from_str(&own).unwrap();
                let now = json_at(&at);
                if harness == "claude-code" { assert_eq!(now["claudeAiOauth"], own["claudeAiOauth"], "{case}") } else { assert_eq!(now, own, "{case}") }
                assert_eq!(read_held(&paths, harness), Ok(None), "{case}");
            }
        }
    }

    /// `harness`'s take-back done while its note was stuck, the person's own
    /// put back, and `since` written over that: where it is, the person's, and
    /// the take-back. None where the note cannot be made stuck.
    #[cfg(unix)]
    fn put_back_then_written(paths: &Paths, harness: &str, since: &str) -> Option<(PathBuf, String, HarnessGrant)> {
        let settings = Settings::default();
        let (grant, at, own) = any_grant(paths, harness, "tok-1");
        let back = HarnessGrant { revoked: true, files: Vec::new(), ..grant.clone() };
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, &own).unwrap();
        apply(paths, &settings, &grant).unwrap();
        note(paths, harness, &Held { taken_back: true, ..read_held(paths, harness).unwrap().unwrap() });
        super::proxied_tests::shut(&grants_dir(paths), 0o500, || {
            apply(paths, &settings, &back).unwrap_err();
            std::fs::write(&at, since).unwrap();
        })?;
        Some((at, own, back))
    }

    /// So too where what was taken back held no note, and a credential only
    /// it said was taken back is written over the person's own: Codex's is
    /// told by its shape, and theirs is back. Muse Code's and Claude Code's
    /// cannot be told, so the note is kept, and a node started again puts
    /// theirs back from it.
    #[cfg(unix)]
    #[test]
    fn a_note_that_alone_has_the_persons_sign_in_outlives_what_was_taken_back() {
        for harness in SIGNED_IN {
            for way in ["turn", "take-back", "sleep"] {
                let case = format!("{harness}, {way}");
                let (_dir, paths) = scratch();
                let settings = Settings::default();
                let since = hubs_again(harness, "tok-0");
                let Some((at, own, back)) = put_back_then_written(&paths, harness, &since) else { return };
                let own: Value = serde_json::from_str(&own).unwrap();
                let taken = taken_back_path(&paths, harness).unwrap();
                std::fs::create_dir_all(taken.parent().unwrap()).unwrap();
                std::fs::write(&taken, "not a note").unwrap();
                let turn = || take_turn(&paths, &settings, harness, Some(&on_account()));
                let go = || match way {
                    "turn" => turn().map(drop),
                    "take-back" => apply(&paths, &settings, &back).map(drop),
                    _ => {
                        let slept = fence_sandbox_sleep(&paths, &settings).outcome.map(drop);
                        begin_session(&paths);
                        slept
                    }
                };
                if Copied::of(harness) == Some(Copied::Codex) {
                    assert_eq!((go(), json_at(&at), read_held(&paths, harness)), (Ok(()), own, Ok(None)), "{case}");
                    continue;
                }
                for _ in 0..2 {
                    for why in [go().expect_err(&case), turn().expect_err(&case)] {
                        assert!(why.contains("could not be checked") && why.contains(UNTOLD) && why.contains(&*at.to_string_lossy()), "{case}: {why}");
                        assert!(!why.contains("is back") && !why.contains("tok-"), "{case}: {why}");
                    }
                    assert_eq!(take_turn(&paths, &settings, harness, Some(&TurnAuth::Api)), Ok(RunAuth::Api), "{case}");
                    assert_eq!(std::fs::read_to_string(&at).unwrap(), since, "{case}: left as it is");
                    assert_eq!(read_held(&paths, harness).unwrap().unwrap().kept.len(), 1, "{case}: noted still");
                }
                FENCES.lock().unwrap().remove(&paths.data);
                assert_eq!((turn(), read_held(&paths, harness)), (Ok(RunAuth::Account), Ok(None)), "{case}");
                assert_eq!(json_at(&at)["claudeAiOauth"], own["claudeAiOauth"], "{case}");
                assert_eq!(json_at(&at)["providers"], own["providers"], "{case}");
            }
        }
    }

    /// A blank file over the person's own says nothing of the hub's: it is
    /// left so, and the note goes.
    #[cfg(unix)]
    #[test]
    fn a_blank_sign_in_file_keeps_no_note() {
        for harness in SIGNED_IN {
            let (_dir, paths) = scratch();
            let Some((at, ..)) = put_back_then_written(&paths, harness, " \n") else { return };
            assert_eq!(take_turn(&paths, &Settings::default(), harness, Some(&on_account())), Ok(RunAuth::Account), "{harness}");
            assert_eq!((std::fs::read_to_string(&at).unwrap().as_str(), read_held(&paths, harness)), (" \n", Ok(None)), "{harness}");
        }
    }

    /// What was taken back put aside before the sandbox sleeps, by the
    /// take-back the hub sends first, or a turn, is not forgotten by then: no
    /// sleep is said done over a sign-in that may be the hub's, the first nor
    /// the next. No turn is held back for it till then. Settled by a sleep
    /// that finds none, or the person's; by theirs put back; or by a grant.
    /// Muse Code's by a turn that finds so too.
    #[test]
    fn what_was_taken_back_put_aside_before_a_sleep_is_known_to_it() {
        for harness in SIGNED_IN {
            for (by, left_over) in [("take-back", false), ("take-back", true), ("account", true), ("api", true)] {
                for there_now in ["the hub's", "none", "the person's", "granted"] {
                    let case = format!("{harness}, by {by}, left over {left_over}, {there_now}");
                    let (_dir, paths) = scratch();
                    let settings = Settings::default();
                    let (grant, at, _) = any_grant(&paths, harness, "tok-1");
                    let back = HarnessGrant { revoked: true, files: Vec::new(), ..grant.clone() };
                    // A Muse Code key of the person's has the hub's shape.
                    let persons = if harness == "muse" { json!({ "schema_version": 1, "providers": {} }).to_string() } else { any_grant(&paths, harness, "").2 };
                    let hubs = hubs_again(harness, "tok-1");
                    apply(&paths, &settings, &grant).unwrap();
                    apply(&paths, &settings, &back).unwrap();
                    let _ = std::fs::remove_file(&at);
                    match there_now {
                        "the hub's" => std::fs::write(&at, &hubs).unwrap(),
                        "the person's" => std::fs::write(&at, &persons).unwrap(),
                        _ => {}
                    }
                    if left_over {
                        note(&paths, harness, &Held { links_left: BTreeSet::from([at.to_string_lossy().into_owned()]), ..Held::default() });
                    }
                    let taken = taken_back_path(&paths, harness).unwrap();
                    std::fs::write(&taken, "not a note").unwrap();
                    let turn = |auth: TurnAuth| take_turn(&paths, &settings, harness, Some(&auth)).map(drop);
                    let sleep = || {
                        let slept = fence_sandbox_sleep(&paths, &settings).outcome;
                        begin_session(&paths);
                        slept
                    };
                    let done = match by {
                        "take-back" => apply(&paths, &settings, &back).map(drop),
                        "account" => turn(on_account()),
                        _ => turn(TurnAuth::Api),
                    };
                    assert_eq!((done, turn(on_account())), (Ok(()), Ok(())), "{case}: no turn is held back");
                    assert!(!there(&taken), "{case}: put aside");
                    assert_eq!(is_begun_again(&paths, harness), harness != "muse" || there_now == "the hub's", "{case}");
                    assert_eq!(read_held(&paths, harness), Ok(None), "{case}");
                    match there_now {
                        "the hub's" => {
                            for _ in 0..2 {
                                let why = sleep().expect_err(&case);
                                assert!(why.contains(&*at.to_string_lossy()) && why.contains(UNTOLD) && !why.contains("tok-1"), "{case}: {why}");
                                assert_eq!(why.matches(UNTOLD).count(), 1, "{case}: said once: {why}");
                                assert_eq!(std::fs::read_to_string(&at).unwrap(), hubs, "{case}: left as it is");
                            }
                            std::fs::remove_file(&at).unwrap();
                        }
                        "granted" => {
                            apply(&paths, &settings, &HarnessGrant { version: 2, ..any_grant(&paths, harness, "tok-2").0 }).unwrap();
                            assert!(!is_begun_again(&paths, harness), "{case}");
                            continue;
                        }
                        _ => {}
                    }
                    assert_eq!(sleep(), Ok(Vec::new()), "{case}");
                    assert!(!is_begun_again(&paths, harness) && !is_untold(&paths, harness), "{case}: settled");
                }
            }
            // The person's own put back by the take-back: slept on, a Muse
            // Code key too, though it has the hub's shape.
            let (_dir, paths) = scratch();
            let settings = Settings::default();
            let (grant, at, own) = any_grant(&paths, harness, "tok-1");
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(&at, &own).unwrap();
            apply(&paths, &settings, &grant).unwrap();
            let taken = taken_back_path(&paths, harness).unwrap();
            std::fs::create_dir_all(taken.parent().unwrap()).unwrap();
            std::fs::write(&taken, "not a note").unwrap();
            apply(&paths, &settings, &HarnessGrant { revoked: true, files: Vec::new(), ..grant }).unwrap();
            assert_eq!((fence_sandbox_sleep(&paths, &settings).outcome, json_at(&at)), (Ok(Vec::new()), serde_json::from_str(&own).unwrap()), "{harness}: put back");
        }
    }

    /// The hub's credential written again once a take-back put the person's
    /// own back, the note stuck, and a newer grant then written over it: that
    /// one taken back gives the person's own back, never the hub's from
    /// before. A sign-in the person made since is theirs all the same, a key
    /// of Muse Code's too, which only its digest tells from the hub's. An
    /// earlier node's note has no digests: Codex's is told by its shape.
    #[cfg(unix)]
    #[test]
    fn a_newer_grant_over_one_written_again_keeps_the_persons_from_before() {
        for harness in SIGNED_IN {
            for (since, digests) in [("the hub's", true), ("the hub's", false), ("the person's", true)] {
                // Nothing tells Muse Code's or Claude Code's without one.
                if !digests && Copied::of(harness) != Some(Copied::Codex) {
                    continue;
                }
                for granted_stuck in [true, false] {
                    let case = format!("{harness}, {since}, digests {digests}, granted while stuck {granted_stuck}");
                    let (_dir, paths) = scratch();
                    let settings = Settings::default();
                    let (grant, at, own) = any_grant(&paths, harness, "tok-1");
                    let newer = HarnessGrant { version: 2, ..any_grant(&paths, harness, "tok-2").0 };
                    let back = |grant: &HarnessGrant| HarnessGrant { revoked: true, files: Vec::new(), ..grant.clone() };
                    let persons = own.replace("own", "newer");
                    let theirs: Value = serde_json::from_str(if since == "the person's" { &persons } else { &own }).unwrap();
                    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                    std::fs::write(&at, &own).unwrap();
                    apply(&paths, &settings, &grant).unwrap();
                    let hubs = std::fs::read_to_string(&at).unwrap();
                    if !digests {
                        note(&paths, harness, &Held { granted_digests: BTreeSet::new(), ..read_held(&paths, harness).unwrap().unwrap() });
                    }
                    let shut = super::proxied_tests::shut(&grants_dir(&paths), 0o500, || {
                        apply(&paths, &settings, &back(&grant)).unwrap_err();
                        std::fs::write(&at, if since == "the person's" { &persons } else { &hubs }).unwrap();
                        if granted_stuck {
                            apply(&paths, &settings, &newer).unwrap_err();
                            assert_eq!(is_marked_not_put_back(&paths, harness), since == "the hub's", "{case}");
                        }
                    });
                    if shut.is_none() {
                        return;
                    }
                    assert_eq!(apply(&paths, &settings, &newer), Ok(true), "{case}");
                    assert!(std::fs::read_to_string(&at).unwrap().contains("tok-2"), "{case}: granted");
                    assert_eq!(apply(&paths, &settings, &back(&newer)), Ok(true), "{case}");
                    assert_eq!((json_at(&at), read_held(&paths, harness)), (theirs, Ok(None)), "{case}");
                    assert_eq!(take_turn(&paths, &settings, harness, Some(&on_account())), Ok(RunAuth::Account), "{case}");
                }
            }
        }
    }

    /// What was taken back put aside as a sandbox sleeps, as it held no note:
    /// a shared sign-in of the hub's shape may be one it said was taken back,
    /// so no sleep is said done over it, the next one neither, and it is left
    /// as it is, till it is gone, is the person's, or is granted over. One
    /// that cannot be the hub's, or none, is slept on. So too with the note
    /// of an earlier take-back left, which puts nothing back.
    #[test]
    fn no_sandbox_sleeps_on_a_sign_in_none_can_tell_from_what_was_taken_back() {
        for harness in SIGNED_IN {
            for left_over in [false, true] {
                for there_now in ["none", "the person's", "removed", "signed in again", "granted", "half", "not text", "a folder"] {
                    let case = format!("{harness}, left over {left_over}, {there_now}");
                    let (_dir, paths) = scratch();
                    let settings = Settings::default();
                    let (grant, at, _) = any_grant(&paths, harness, "tok-1");
                    let back = HarnessGrant { revoked: true, files: Vec::new(), ..grant.clone() };
                    // A Muse Code key of the person's has the hub's shape.
                    let persons = if harness == "muse" { json!({ "schema_version": 1, "providers": {} }).to_string() } else { any_grant(&paths, harness, "").2 };
                    apply(&paths, &settings, &grant).unwrap();
                    apply(&paths, &settings, &back).unwrap();
                    let _ = std::fs::remove_file(&at);
                    match there_now {
                        "none" => {}
                        "the person's" => std::fs::write(&at, &persons).unwrap(),
                        "half" => std::fs::write(&at, "{ half").unwrap(),
                        "not text" => std::fs::write(&at, b"{\"a\":\"\xff\"}").unwrap(),
                        "a folder" => std::fs::create_dir(&at).unwrap(),
                        _ => std::fs::write(&at, hubs_again(harness, "tok-1")).unwrap(),
                    }
                    if left_over {
                        note(&paths, harness, &Held { links_left: BTreeSet::from([at.to_string_lossy().into_owned()]), ..Held::default() });
                    }
                    let taken = taken_back_path(&paths, harness).unwrap();
                    std::fs::write(&taken, "not a note").unwrap();
                    let was = std::fs::read(&at).ok();
                    let sleep = || {
                        let slept = fence_sandbox_sleep(&paths, &settings).outcome;
                        begin_session(&paths);
                        slept
                    };
                    let slept = sleep();
                    assert_eq!(std::fs::read_to_string(taken.with_file_name(format!("{harness}.json.corrupt"))).unwrap(), "not a note", "{case}: put aside");
                    assert_eq!(std::fs::read(&at).ok(), was, "{case}: left as it is");
                    if there_now == "none" || there_now == "the person's" {
                        assert!(slept.is_ok() && sleep().is_ok(), "{case}: {slept:?}");
                        assert_eq!(take_turn(&paths, &settings, harness, Some(&on_account())), Ok(RunAuth::Account), "{case}");
                        continue;
                    }
                    for slept in [slept, sleep(), sleep()] {
                        let why = slept.expect_err(&case);
                        assert!(why.contains(&*at.to_string_lossy()) && why.contains(UNTOLD) && !why.contains("tok-1"), "{case}: {why}");
                        assert_eq!(std::fs::read(&at).ok(), was, "{case}: left as it is");
                    }
                    take_turn(&paths, &settings, harness, Some(&on_account())).expect_err(&case);
                    assert_eq!(take_turn(&paths, &settings, harness, Some(&TurnAuth::Api)), Ok(RunAuth::Api), "{case}");
                    match there_now {
                        "signed in again" => std::fs::write(&at, &persons).unwrap(),
                        "granted" => {
                            apply(&paths, &settings, &HarnessGrant { version: 2, ..any_grant(&paths, harness, "tok-2").0 }).unwrap();
                            assert_eq!(sleep(), Ok(vec![harness.to_owned()]), "{case}");
                            assert!(!std::fs::read_to_string(&at).unwrap_or_default().contains("tok-"), "{case}");
                        }
                        "a folder" => std::fs::remove_dir(&at).unwrap(),
                        _ => std::fs::remove_file(&at).unwrap(),
                    }
                    assert_eq!(sleep(), Ok(Vec::new()), "{case}");
                    assert_eq!(take_turn(&paths, &settings, harness, Some(&on_account())), Ok(RunAuth::Account), "{case}");
                }
            }
        }
    }

    /// Nor is that forgotten where the note of the take-back is stuck as the
    /// sandbox sleeps, and no longer is at the next sleep, turn or take-back.
    /// One whose own sign-in that sleep puts back is slept on.
    #[cfg(unix)]
    #[test]
    fn a_sign_in_none_can_tell_is_not_forgotten_with_a_stuck_note() {
        use super::proxied_tests::shut;
        for harness in SIGNED_IN {
            for next in ["sleep", "turn", "take-back", "held"] {
                let case = format!("{harness}, {next}");
                let (_dir, paths) = scratch();
                let settings = Settings::default();
                let (grant, at, own) = any_grant(&paths, harness, "tok-1");
                let back = HarnessGrant { revoked: true, files: Vec::new(), ..grant.clone() };
                let taken = taken_back_path(&paths, harness).unwrap();
                std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                std::fs::write(&at, &own).unwrap();
                apply(&paths, &settings, &grant).unwrap();
                std::fs::create_dir_all(taken.parent().unwrap()).unwrap();
                let sleep = || {
                    let slept = fence_sandbox_sleep(&paths, &settings).outcome;
                    begin_session(&paths);
                    slept
                };
                if next == "held" {
                    std::fs::write(&taken, "not a note").unwrap();
                    assert_eq!((sleep(), sleep()), (Ok(vec![harness.to_owned()]), Ok(Vec::new())), "{case}");
                    assert_eq!(json_at(&at), serde_json::from_str::<Value>(&own).unwrap(), "{case}: put back");
                    continue;
                }
                note(&paths, harness, &Held { links_left: BTreeSet::from([at.to_string_lossy().into_owned()]), ..Held::default() });
                // One taken back long before, which only that note said.
                let hubs = hubs_again(harness, "tok-0");
                std::fs::write(&at, &hubs).unwrap();
                std::fs::write(&taken, "not a note").unwrap();
                let shut = shut(&grants_dir(&paths), 0o500, || sleep().unwrap_err());
                let Some(why) = shut else { return };
                assert!(why.contains(UNTOLD) && !why.contains("tok-"), "{case}: {why}");
                for _ in 0..2 {
                    let why = match next {
                        "sleep" => sleep().map(drop),
                        "turn" => take_turn(&paths, &settings, harness, Some(&on_account())).map(drop),
                        _ => apply(&paths, &settings, &back).map(drop),
                    };
                    assert!(why.as_ref().is_err_and(|why| why.contains(UNTOLD) && !why.contains("is back") && !why.contains("tok-")), "{case}: {why:?}");
                    assert_eq!(std::fs::read_to_string(&at).unwrap(), hubs, "{case}: left as it is");
                }
                std::fs::remove_file(&at).unwrap();
                assert!(sleep().is_ok(), "{case}");
                assert_eq!((read_held(&paths, harness), take_turn(&paths, &settings, harness, Some(&on_account()))), (Ok(None), Ok(RunAuth::Account)), "{case}");
            }
        }
    }

    /// `harness`'s sign-in taken back, what said so put aside as it held no
    /// note, and `there_now` where it reads its sign-in: where that is.
    fn begun_again_over(paths: &Paths, harness: &str, there_now: Option<&str>) -> PathBuf {
        let settings = Settings::default();
        let (grant, at, _) = any_grant(paths, harness, "tok-1");
        let back = HarnessGrant { revoked: true, files: Vec::new(), ..grant.clone() };
        apply(paths, &settings, &grant).unwrap();
        apply(paths, &settings, &back).unwrap();
        let _ = std::fs::remove_file(&at);
        if let Some(text) = there_now {
            std::fs::write(&at, text).unwrap();
        }
        std::fs::write(taken_back_path(paths, harness).unwrap(), "not a note").unwrap();
        apply(paths, &settings, &back).unwrap();
        assert!(is_begun_again(paths, harness) && !is_marked_not_put_back(paths, harness), "{harness}: put aside");
        at
    }

    /// Slept, and welcomed again.
    fn slept(paths: &Paths) -> Result<Vec<String>, String> {
        let slept = fence_sandbox_sleep(paths, &Settings::default()).outcome;
        begin_session(paths);
        slept
    }

    /// A grant written once what was taken back was put aside, over a sign-in
    /// that may be one only that said: Codex's and Claude Code's is told by
    /// its shape, never kept for the person's, and slept on once the grant is
    /// taken back. Muse Code's cannot be told, so it is kept, and settles
    /// nothing: no sandbox sleeps over it, however many grants are written
    /// over it, nor on a node started again meanwhile. The person's own, none
    /// and a blank one are kept as they are, and settled by the grant.
    #[test]
    fn a_grant_over_a_sign_in_none_can_tell_never_makes_it_the_persons() {
        for harness in SIGNED_IN {
            let muse = harness == "muse";
            for there_now in ["the hub's", "the person's", "an API key", "none", "blank"] {
                if there_now == "an API key" && Copied::of(harness) != Some(Copied::Codex) {
                    continue;
                }
                for (left_over, restarted, way) in [(false, false, "take-back"), (true, false, "take-back"), (false, true, "take-back"), (false, false, "sleep"), (true, true, "sleep")] {
                    let case = format!("{harness}, {there_now}, left over {left_over}, restarted {restarted}, {way}");
                    let (_dir, paths) = scratch();
                    let settings = Settings::default();
                    // A Muse Code key of the person's has the hub's shape.
                    let was = match there_now {
                        "the hub's" => Some(hubs_again(harness, "tok-1")),
                        "the person's" if muse => Some(json!({ "schema_version": 1, "providers": {} }).to_string()),
                        "the person's" => Some(any_grant(&paths, harness, "").2),
                        "an API key" => Some(json!({ "OPENAI_API_KEY": "sk-own", "tokens": { "access_token": "tok-1" } }).to_string()),
                        "blank" => Some(" \n".to_owned()),
                        _ => None,
                    };
                    let at = begun_again_over(&paths, harness, was.as_deref());
                    if left_over {
                        note(&paths, harness, &Held { links_left: BTreeSet::from([at.to_string_lossy().into_owned()]), ..Held::default() });
                    }
                    let untold = muse && there_now == "the hub's";
                    for version in [2, 3] {
                        let newer = HarnessGrant { version, ..any_grant(&paths, harness, &format!("tok-{version}")).0 };
                        assert_eq!(apply(&paths, &settings, &newer), Ok(true), "{case}");
                        assert_eq!(is_begun_again(&paths, harness), untold, "{case}: granted {version}");
                        assert_eq!(read_held(&paths, harness).unwrap().unwrap().kept.values().any(Kept::is_unverified), untold, "{case}");
                        assert_eq!(take_turn(&paths, &settings, harness, Some(&on_account())), Ok(RunAuth::Account), "{case}: no turn is held back");
                    }
                    if restarted {
                        FENCES.lock().unwrap().remove(&paths.data);
                    }
                    if way == "take-back" {
                        assert_eq!(apply(&paths, &settings, &taken_back_of(harness)), Ok(true), "{case}");
                        assert_eq!((is_begun_again(&paths, harness), is_untold(&paths, harness)), (untold, false), "{case}: taken back");
                        assert_eq!(take_turn(&paths, &settings, harness, Some(&on_account())), Ok(RunAuth::Account), "{case}: no turn is held back");
                    }
                    let first = slept(&paths);
                    let now = std::fs::read_to_string(&at).ok();
                    if untold {
                        assert_eq!(now, was, "{case}: never lost");
                        for slept in [first, slept(&paths)] {
                            let why = slept.expect_err(&case);
                            assert!(why.contains(UNTOLD) && why.contains(&*at.to_string_lossy()) && !why.contains("tok-"), "{case}: {why}");
                            assert!(is_untold(&paths, harness), "{case}");
                        }
                        take_turn(&paths, &settings, harness, Some(&on_account())).expect_err(&case);
                        std::fs::remove_file(&at).unwrap();
                        assert_eq!(take_turn(&paths, &settings, harness, Some(&on_account())), Ok(RunAuth::Account), "{case}: removed");
                    } else {
                        assert!(first.is_ok(), "{case}: {first:?}");
                        match (there_now, harness) {
                            // The rest of its file is the person's.
                            ("the hub's", "claude-code") => assert_eq!(json_at(&at), claude_file(None), "{case}"),
                            ("the person's", "claude-code") => assert_eq!(json_at(&at), serde_json::from_str::<Value>(&was.unwrap()).unwrap(), "{case}"),
                            ("none" | "blank", "claude-code") => assert_eq!(json_at(&at), json!({}), "{case}"),
                            ("the hub's", _) => assert_eq!(now, None, "{case}: gone"),
                            _ => assert_eq!(now, was, "{case}: theirs"),
                        }
                    }
                    assert!(slept(&paths).is_ok() && !is_begun_again(&paths, harness) && !is_untold(&paths, harness), "{case}: settled");
                }
            }
        }
    }

    fn taken_back_of(harness: &str) -> HarnessGrant {
        HarnessGrant { harness: harness.into(), account: "Hub".into(), version: 99, expires_at: None, files: Vec::new(), revoked: true }
    }

    /// Nor does a grant that could not be written settle anything, its note
    /// or its file stuck.
    #[cfg(unix)]
    #[test]
    fn a_grant_not_written_settles_nothing_that_was_begun_again() {
        for harness in SIGNED_IN {
            for stuck in ["the note", "the file"] {
                let case = format!("{harness}, {stuck}");
                let (_dir, paths) = scratch();
                let settings = Settings::default();
                let hubs = hubs_again(harness, "tok-1");
                let at = begun_again_over(&paths, harness, Some(&hubs));
                let newer = HarnessGrant { version: 2, ..any_grant(&paths, harness, "tok-2").0 };
                let dir = if stuck == "the note" { grants_dir(&paths) } else { at.parent().unwrap().to_path_buf() };
                let shut = super::proxied_tests::shut(&dir, 0o500, || apply(&paths, &settings, &newer).expect_err(&case));
                if shut.is_none() {
                    return;
                }
                assert!(is_begun_again(&paths, harness), "{case}");
                assert_eq!(std::fs::read_to_string(&at).unwrap(), hubs, "{case}");
                let why = slept(&paths).expect_err(&case);
                assert!(why.contains(UNTOLD) && !why.contains("tok-"), "{case}: {why}");
            }
        }
    }

    /// Muse Code's kept so, put back while its note is stuck, holds no turn
    /// back once that is not, as it is the very one the note has; and it is
    /// not slept on either.
    #[cfg(unix)]
    #[test]
    fn a_sign_in_none_can_tell_put_back_with_a_stuck_note_holds_no_turn_back() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let hubs = hubs("muse", "tok-1");
        let at = begun_again_over(&paths, "muse", Some(&hubs));
        apply(&paths, &settings, &grant("muse", 2, "tok-2")).unwrap();
        let shut = super::proxied_tests::shut(&grants_dir(&paths), 0o500, || {
            apply(&paths, &settings, &taken_back("muse")).unwrap_err();
            let _ = take_turn(&paths, &settings, "muse", Some(&on_account()));
        });
        if shut.is_none() {
            return;
        }
        assert_eq!(take_turn(&paths, &settings, "muse", Some(&on_account())), Ok(RunAuth::Account));
        assert_eq!((std::fs::read_to_string(&at).unwrap(), read_held(&paths, "muse")), (hubs, Ok(None)));
        assert!(is_begun_again(&paths, "muse"));
        assert!(slept(&paths).is_err_and(|why| why.contains(UNTOLD)) && slept(&paths).is_err());
    }

    /// The very one the stuck note has is the person's though what was taken
    /// back is begun again since, a key of Muse Code's too: nothing is held
    /// back over it.
    #[cfg(unix)]
    #[test]
    fn the_persons_own_as_a_stuck_note_has_it_is_known_for_theirs() {
        for harness in SIGNED_IN {
            let (_dir, paths) = scratch();
            let own = any_grant(&paths, harness, "").2;
            let Some((at, own, _)) = put_back_then_written(&paths, harness, &own) else { return };
            let taken = taken_back_path(&paths, harness).unwrap();
            std::fs::create_dir_all(taken.parent().unwrap()).unwrap();
            std::fs::write(&taken, "not a note").unwrap();
            assert_eq!(take_turn(&paths, &Settings::default(), harness, Some(&on_account())), Ok(RunAuth::Account), "{harness}");
            assert_eq!((there(&taken.with_extension("json.corrupt")), is_begun_again(&paths, harness)), (true, harness != "muse"), "{harness}: put aside");
            assert_eq!((slept(&paths), json_at(&at)), (Ok(Vec::new()), serde_json::from_str(&own).unwrap()), "{harness}");
        }
    }

    /// A file half written over the person's own once a take-back put it
    /// back, the note stuck, is no one's sign-in: a newer grant over it keeps
    /// theirs from the note, never the half. Nor is it kept where there was
    /// none before. A sign-in of theirs made since is, a key of Muse Code's
    /// too, and Claude Code's file, whose rest is theirs, is not written over.
    #[cfg(unix)]
    #[test]
    fn a_newer_grant_over_a_half_written_file_keeps_the_persons_from_before() {
        for harness in SIGNED_IN {
            for since in ["{ half", "[]", "123", "their newer one"] {
                let case = format!("{harness}, {since}");
                let (_dir, paths) = scratch();
                let settings = Settings::default();
                let newer = HarnessGrant { version: 2, ..any_grant(&paths, harness, "tok-2").0 };
                let theirs = any_grant(&paths, harness, "").2.replace("own", "newer");
                let half = since != "their newer one";
                let Some((at, own, _)) = put_back_then_written(&paths, harness, if half { since } else { &theirs }) else { return };
                if half && harness == "claude-code" {
                    let why = apply(&paths, &settings, &newer).expect_err(&case);
                    assert!(why.contains("the grant not written"), "{case}: {why}");
                    assert_eq!((std::fs::read_to_string(&at).unwrap().as_str(), read_held(&paths, harness).unwrap().unwrap().kept.len()), (since, 1), "{case}");
                    continue;
                }
                assert_eq!(apply(&paths, &settings, &newer), Ok(true), "{case}");
                assert_eq!(apply(&paths, &settings, &taken_back_of(harness)), Ok(true), "{case}");
                let back: Value = serde_json::from_str(if half { &own } else { &theirs }).unwrap();
                assert_eq!((json_at(&at), read_held(&paths, harness)), (back, Ok(None)), "{case}");
                if half {
                    std::fs::write(&at, since).unwrap();
                    assert_eq!((apply(&paths, &settings, &newer), apply(&paths, &settings, &taken_back_of(harness))), (Ok(true), Ok(true)), "{case}: none before");
                    assert!(!there(&at), "{case}: none before");
                }
            }
        }
    }

    /// `harness`'s take-back done while its note was stuck, what was taken
    /// back unread since, and one none can tell written there: where that is,
    /// and what the person had, if `had`.
    #[cfg(unix)]
    fn untold_with_a_stuck_note(paths: &Paths, harness: &str, had: bool) -> Option<(PathBuf, String)> {
        let since = hubs_again(harness, "tok-0");
        let (at, own) = if had {
            let (at, own, _) = put_back_then_written(paths, harness, &since)?;
            (at, own)
        } else {
            let settings = Settings::default();
            let (grant, at, own) = any_grant(paths, harness, "tok-1");
            apply(paths, &settings, &grant).unwrap();
            super::proxied_tests::shut(&grants_dir(paths), 0o500, || {
                apply(paths, &settings, &taken_back_of(harness)).unwrap_err();
                std::fs::write(&at, &since).unwrap();
            })?;
            (at, own)
        };
        let taken = taken_back_path(paths, harness).unwrap();
        std::fs::create_dir_all(taken.parent().unwrap()).unwrap();
        std::fs::write(&taken, "not a note").unwrap();
        Some((at, own))
    }

    /// The file removed as the error asks: the sign-in the stuck note alone
    /// still has is back at the very next try, whichever it is, and all is
    /// settled, so one signed in with after is slept on at once. A link or a
    /// folder put in its place is no removal: the note is kept, and nothing
    /// is settled or written through it.
    #[cfg(unix)]
    #[test]
    fn a_sign_in_none_can_tell_removed_gives_way_to_the_persons_at_once() {
        for harness in ["muse", "claude-code"] {
            for first in ["turn", "sleep"] {
                for way in ["account", "api", "take-back", "sleep"] {
                    for instead in ["nothing", "a link", "a dangling link", "a folder"] {
                        let case = format!("{harness}, {first}, {way}, {instead}");
                        let (dir, paths) = scratch();
                        let settings = Settings::default();
                        let Some((at, own)) = untold_with_a_stuck_note(&paths, harness, true) else { return };
                        let turn = || take_turn(&paths, &settings, harness, Some(&on_account()));
                        let go = || match way {
                            "account" => turn().map(drop),
                            "api" => take_turn(&paths, &settings, harness, Some(&TurnAuth::Api)).map(drop),
                            "take-back" => apply(&paths, &settings, &taken_back_of(harness)).map(drop),
                            _ => slept(&paths).map(drop),
                        };
                        let why = if first == "turn" { turn().map(drop) } else { slept(&paths).map(drop) }.expect_err(&case);
                        assert!(why.contains(UNTOLD) && why.contains("remove that file, then try again") && !why.contains("tok-"), "{case}: {why}");
                        std::fs::remove_file(&at).unwrap();
                        if instead != "nothing" {
                            let elsewhere = dir.0.join("elsewhere.json");
                            match instead {
                                "a folder" => std::fs::create_dir(&at).unwrap(),
                                _ => std::os::unix::fs::symlink(&elsewhere, &at).unwrap(),
                            }
                            if instead == "a link" {
                                std::fs::write(&elsewhere, &own).unwrap();
                            }
                            for _ in 0..2 {
                                let done = go();
                                assert_eq!(done.is_ok(), way == "api", "{case}: {done:?}");
                                assert!(is_begun_again(&paths, harness) && turn().is_err_and(|why| why.contains(UNTOLD)), "{case}");
                                assert_eq!(read_held(&paths, harness).unwrap().unwrap().kept.len(), 1, "{case}: noted still");
                                assert!(!std::fs::symlink_metadata(&at).unwrap().is_file(), "{case}: left as it is");
                                assert_eq!(std::fs::read_to_string(&elsewhere).ok(), (instead == "a link").then(|| own.clone()), "{case}");
                            }
                            if instead == "a folder" { std::fs::remove_dir(&at) } else { std::fs::remove_file(&at) }.unwrap();
                        }
                        assert_eq!(go(), Ok(()), "{case}: at once");
                        assert_eq!((json_at(&at), read_held(&paths, harness)), (serde_json::from_str(&own).unwrap(), Ok(None)), "{case}: theirs is back");
                        assert!(!is_begun_again(&paths, harness) && !is_untold(&paths, harness) && !is_marked_not_put_back(&paths, harness), "{case}: settled");
                        assert_eq!((slept(&paths), turn()), (Ok(Vec::new()), Ok(RunAuth::Account)), "{case}");
                        std::fs::write(&at, own.replace("own", "newer")).unwrap();
                        assert_eq!((slept(&paths), turn()), (Ok(Vec::new()), Ok(RunAuth::Account)), "{case}: signed in again");
                    }
                }
            }
        }
    }

    /// So too where the person had none before: the file removed and one
    /// turn run, a key signed in with after is slept on at the first try,
    /// whether the note was stuck still or gone by then.
    #[cfg(unix)]
    #[test]
    fn a_sign_in_made_once_one_none_can_tell_is_removed_is_slept_on() {
        for harness in ["muse", "claude-code"] {
            for way in ["stuck", "a turn before", "a sleep before", "removed first"] {
                let case = format!("{harness}, {way}");
                let (_dir, paths) = scratch();
                let settings = Settings::default();
                let Some((at, own)) = untold_with_a_stuck_note(&paths, harness, false) else { return };
                let turn = || take_turn(&paths, &settings, harness, Some(&on_account()));
                match way {
                    "stuck" => {
                        super::proxied_tests::shut(&grants_dir(&paths), 0o500, || {
                            let _ = turn();
                            assert!(is_begun_again(&paths, harness), "{case}");
                            std::fs::remove_file(&at).unwrap();
                            let _ = turn();
                        });
                    }
                    "a turn before" => {
                        assert_eq!(turn(), Ok(RunAuth::Account), "{case}: no turn is held back");
                        assert!(is_begun_again(&paths, harness), "{case}");
                        std::fs::remove_file(&at).unwrap();
                    }
                    "a sleep before" => {
                        slept(&paths).expect_err(&case);
                        std::fs::remove_file(&at).unwrap();
                    }
                    _ => std::fs::remove_file(&at).unwrap(),
                }
                if way != "stuck" {
                    assert_eq!(turn(), Ok(RunAuth::Account), "{case}");
                }
                // Claude Code's own is told by its shape: settled once asked.
                assert_eq!(is_begun_again(&paths, harness), harness != "muse" && way != "a sleep before", "{case}");
                assert!(!is_untold(&paths, harness) && !there(&at), "{case}");
                std::fs::write(&at, &own).unwrap();
                assert_eq!((slept(&paths).map(drop), turn()), (Ok(()), Ok(RunAuth::Account)), "{case}");
                assert_eq!(json_at(&at), serde_json::from_str::<Value>(&own).unwrap(), "{case}");
            }
        }
    }

    /// The person signed out of one that ran, its note stuck, is no removal
    /// asked for: they are not signed in again.
    #[cfg(unix)]
    #[test]
    fn a_person_signed_out_with_a_stuck_note_stays_so() {
        for harness in SIGNED_IN {
            let (_dir, paths) = scratch();
            let Some((at, _)) = untold_with_a_stuck_note(&paths, harness, true) else { return };
            std::fs::remove_file(&at).unwrap();
            assert_eq!(take_turn(&paths, &Settings::default(), harness, Some(&on_account())), Ok(RunAuth::Account), "{harness}");
            assert_eq!((there(&at), read_held(&paths, harness), is_begun_again(&paths, harness)), (false, Ok(None), harness != "muse"), "{harness}");
        }
    }

    /// Muse Code's kept though it may be the hub's, put back while its note is
    /// stuck, then removed as the error asks: it is never put back again, the
    /// note stuck still or not, and all is settled at the very next try. While
    /// the note is stuck a turn on the account waits on that alone, as after
    /// any take-back.
    #[cfg(unix)]
    #[test]
    fn a_sign_in_none_can_tell_removed_is_never_put_back() {
        let settings = Settings::default();
        for by in ["a sleep", "another key"] {
            for stuck in [true, false] {
                let case = format!("{by}, stuck {stuck}");
                let (_dir, paths) = scratch();
                let at = begun_again_over(&paths, "muse", Some(&hubs("muse", "tok-1")));
                apply(&paths, &settings, &grant("muse", 2, "tok-2")).unwrap();
                let turn = || take_turn(&paths, &settings, "muse", Some(&on_account()));
                let settled = || {
                    assert!(!there(&at), "{case}: removed for good");
                    assert!(!is_begun_again(&paths, "muse") && !is_untold(&paths, "muse") && !is_marked_not_put_back(&paths, "muse"), "{case}: settled");
                };
                let shut = super::proxied_tests::shut(&grants_dir(&paths), 0o500, || {
                    apply(&paths, &settings, &taken_back("muse")).unwrap_err();
                    assert!(std::fs::read_to_string(&at).unwrap().contains("tok-1"), "{case}: put back");
                    let why = if by == "a sleep" {
                        slept(&paths).unwrap_err()
                    } else {
                        std::fs::write(&at, hubs("muse", "tok-0")).unwrap();
                        turn().unwrap_err()
                    };
                    assert!(why.contains(UNTOLD) && why.contains("then sign in again") && !why.contains("is put back") && !why.contains("tok-"), "{case}: {why}");
                    assert_eq!((is_marked_not_put_back(&paths, "muse"), is_untold(&paths, "muse")), (true, by == "a sleep"), "{case}");
                    assert!(read_held(&paths, "muse").unwrap().unwrap().kept.values().any(Kept::is_unverified), "{case}: noted still");
                    std::fs::remove_file(&at).unwrap();
                    for _ in 0..if stuck { 2 } else { 0 } {
                        let why = turn().unwrap_err();
                        assert!(why.contains("could not be noted yet") && !why.contains(UNTOLD) && !why.contains("tok-"), "{case}: {why}");
                        settled();
                        assert_eq!(take_turn(&paths, &settings, "muse", Some(&TurnAuth::Api)), Ok(RunAuth::Api), "{case}");
                        settled();
                    }
                });
                if shut.is_none() {
                    return;
                }
                assert_eq!((turn(), read_held(&paths, "muse")), (Ok(RunAuth::Account), Ok(None)), "{case}");
                settled();
                std::fs::write(&at, persons("muse")).unwrap();
                assert_eq!((slept(&paths), turn()), (Ok(Vec::new()), Ok(RunAuth::Account)), "{case}: signed in again");
                assert_eq!(std::fs::read_to_string(&at).unwrap(), persons("muse"), "{case}");
            }
        }
    }

    /// A turn that finds none of the hub's settles nothing of Codex's or
    /// Claude Code's: a process still running on what was taken back may write
    /// it there after, and that is neither slept on, nor kept for the person's
    /// by a grant written over it.
    #[test]
    fn a_sign_in_written_after_a_turn_found_none_is_still_not_the_persons() {
        for harness in ["codex", "codex-security", "claude-code"] {
            for persons in [false, true] {
                for left_over in [false, true] {
                    for auth in [on_account(), TurnAuth::Api] {
                        for next in ["sleep", "grant"] {
                            let case = format!("{harness}, the person's {persons}, left over {left_over}, {auth:?}, {next}");
                            let (_dir, paths) = scratch();
                            let settings = Settings::default();
                            let own = any_grant(&paths, harness, "").2;
                            let at = begun_again_over(&paths, harness, persons.then_some(&*own));
                            if left_over {
                                note(&paths, harness, &Held { links_left: BTreeSet::from([at.to_string_lossy().into_owned()]), ..Held::default() });
                            }
                            take_turn(&paths, &settings, harness, Some(&auth)).unwrap();
                            assert_eq!((is_begun_again(&paths, harness), read_held(&paths, harness)), (true, Ok(None)), "{case}");
                            let hubs = hubs_again(harness, "tok-1");
                            std::fs::write(&at, &hubs).unwrap();
                            if next == "sleep" {
                                for _ in 0..2 {
                                    let why = slept(&paths).expect_err(&case);
                                    assert!(why.contains(UNTOLD) && !why.contains("tok-"), "{case}: {why}");
                                    assert_eq!(std::fs::read_to_string(&at).unwrap(), hubs, "{case}: left as it is");
                                }
                                continue;
                            }
                            apply(&paths, &settings, &HarnessGrant { version: 2, ..any_grant(&paths, harness, "tok-2").0 }).unwrap();
                            apply(&paths, &settings, &taken_back_of(harness)).unwrap();
                            assert!(!std::fs::read_to_string(&at).unwrap_or_default().contains("tok-"), "{case}: not kept");
                            assert_eq!(slept(&paths), Ok(Vec::new()), "{case}");
                        }
                    }
                }
            }
        }
    }

    /// Only Claude Code's sign-in is told so: any other key a grant writes of
    /// its file is kept as it was.
    #[test]
    fn another_key_of_claude_codes_file_is_kept_whatever_its_sign_in_is() {
        let (_dir, paths) = scratch();
        begun_again_over(&paths, "claude-code", Some(&hubs_again("claude-code", "tok-1")));
        let mut other = claude_grant(&paths, 2, "tok-2");
        other.files[0].write = GrantWrite::Key { key: "mcpOAuth".into(), value: json!({}) };
        apply(&paths, &Settings::default(), &other).unwrap();
        let held = read_held(&paths, "claude-code").unwrap().unwrap();
        assert_eq!(held.kept.values().collect::<Vec<_>>(), [&Kept::Key { key: "mcpOAuth".into(), value: Some(claude_file(None)["mcpOAuth"].clone()) }]);
    }

    /// A sleep over sign-ins none can tell, their notes stuck, says so once of
    /// each harness, and holds each back all the same: the next sleep fails,
    /// and every turn on the account.
    #[cfg(unix)]
    #[test]
    fn a_sleep_says_once_of_each_harness_that_none_can_tell_its_sign_in() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let harnesses = ["muse", "claude-code"];
        for harness in harnesses {
            if untold_with_a_stuck_note(&paths, harness, true).is_none() {
                return;
            }
        }
        for _ in 0..2 {
            let why = slept(&paths).unwrap_err();
            assert_eq!(why.matches(UNTOLD).count(), harnesses.len(), "{why}");
            for harness in harnesses {
                assert_eq!(why.matches(&*shared_at(&paths, harness).to_string_lossy()).count(), 1, "{harness}: {why}");
                assert!(is_untold(&paths, harness) && is_marked_not_put_back(&paths, harness), "{harness}");
            }
            assert!(!why.contains("tok-"), "{why}");
        }
        for harness in harnesses {
            take_turn(&paths, &settings, harness, Some(&on_account())).expect_err(harness);
        }
    }

    #[cfg(unix)]
    fn shared_at(paths: &Paths, harness: &str) -> PathBuf {
        any_grant(paths, harness, "").1
    }

    /// Claude Code's sign-in file: `own` its sign-in, if any, beside an MCP
    /// server's that is the person's.
    fn claude_file(own: Option<Value>) -> Value {
        let mut whole = json!({ "mcpOAuth": { "github": { "accessToken": "theirs" } } });
        if let Some(own) = own {
            whole["claudeAiOauth"] = own;
        }
        whole
    }

    fn claude_grant(paths: &Paths, version: u64, token: &str) -> HarnessGrant {
        HarnessGrant { version, ..any_grant(paths, "claude-code", token).0 }
    }

    /// The person's own Claude Code sign-in though its access token is the
    /// hub's: it has a refresh token, which the hub never grants.
    fn persons_with(token: &str) -> Value {
        json!({ "accessToken": token, "refreshToken": " own-refresh " })
    }

    /// Claude Code's sign-in of the hub's, taken back and written again by a
    /// process still running on it, the note gone: out of its file at the
    /// next turn, take-back or sleep, whatever is beside its token and
    /// whichever of the hub's it is. Nothing else in the file goes, nor ever
    /// the person's own.
    #[test]
    fn a_claude_code_credential_taken_back_goes_alone_from_its_file() {
        let harness = "claude-code";
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let (_, at, _) = any_grant(&paths, harness, "");
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, claude_file(None).to_string()).unwrap();
        for (version, token) in [(1, "tok-1"), (2, "tok-2")] {
            apply(&paths, &settings, &claude_grant(&paths, version, token)).unwrap();
        }
        let back = HarnessGrant { revoked: true, files: Vec::new(), ..claude_grant(&paths, 2, "") };
        apply(&paths, &settings, &back).unwrap();
        assert_eq!((json_at(&at), read_held(&paths, harness)), (claude_file(None), Ok(None)), "a clean take-back");
        let left = Held { links_left: BTreeSet::from(["x".to_owned()]), ..Held::default() };
        for way in ["account", "api", "take-back", "sleep", "left over"] {
            let go = || match way {
                "account" => assert_eq!(take_turn(&paths, &settings, harness, Some(&on_account())), Ok(RunAuth::Account)),
                "api" => assert_eq!(take_turn(&paths, &settings, harness, Some(&TurnAuth::Api)), Ok(RunAuth::Api)),
                "take-back" => {
                    apply(&paths, &settings, &back).unwrap();
                }
                "sleep" => {
                    assert_eq!(fence_sandbox_sleep(&paths, &settings).outcome, Ok(Vec::new()));
                    begin_session(&paths);
                }
                _ => {
                    note(&paths, harness, &left);
                    clear_revoked_shared(&paths, harness).unwrap();
                    std::fs::remove_file(held_path(&paths, harness).unwrap()).unwrap();
                }
            };
            for hubs in [json!({ "accessToken": "tok-1" }), json!({ "accessToken": " tok-2 ", "refreshToken": " ", "scopes": ["user:inference"], "added": 1 })] {
                std::fs::write(&at, claude_file(Some(hubs)).to_string()).unwrap();
                go();
                assert_eq!(json_at(&at), claude_file(None), "{way}: its sign-in alone");
                assert!(private_file(&at), "{way}");
            }
            for own in [persons_with("tok-1"), persons_with("own"), json!({ "accessToken": "own" })] {
                let own = claude_file(Some(own)).to_string();
                std::fs::write(&at, &own).unwrap();
                go();
                assert_eq!(std::fs::read_to_string(&at).unwrap(), own, "{way}: the person's own");
            }
        }
        // While a grant is held, it is the one held.
        std::fs::remove_file(&at).unwrap();
        apply(&paths, &settings, &claude_grant(&paths, 2, "tok-2")).unwrap();
        assert_eq!(take_turn(&paths, &settings, harness, Some(&on_account())), Ok(RunAuth::Account));
        assert_eq!(json_at(&at)["claudeAiOauth"]["accessToken"], "tok-2", "held");
    }

    /// Nor is it kept as the person's by a grant written over it, the same or
    /// a newer one: that grant taken back leaves none. The person's own, and
    /// what is beside it, comes back whole.
    #[test]
    fn a_claude_code_credential_taken_back_is_never_kept_by_a_grant_over_it() {
        for next in [(1, "tok-1"), (2, "tok-2")] {
            for (there, kept) in [(json!({ "accessToken": "tok-1", "added": 1 }), None), (persons_with("tok-1"), Some(persons_with("tok-1")))] {
                let (_dir, paths) = scratch();
                let settings = Settings::default();
                let (_, at, _) = any_grant(&paths, "claude-code", "");
                let back = || apply(&paths, &settings, &HarnessGrant { revoked: true, files: Vec::new(), ..claude_grant(&paths, next.0, "") }).unwrap();
                apply(&paths, &settings, &claude_grant(&paths, 1, "tok-1")).unwrap();
                back();
                std::fs::write(&at, claude_file(Some(there)).to_string()).unwrap();
                apply(&paths, &settings, &claude_grant(&paths, next.0, next.1)).unwrap();
                assert_eq!(json_at(&at), claude_file(Some(json!({ "accessToken": next.1 }))), "granted");
                let held = read_held(&paths, "claude-code").unwrap().unwrap();
                assert_eq!(held.kept.values().collect::<Vec<_>>(), [&Kept::Key { key: "claudeAiOauth".into(), value: kept.clone() }]);
                back();
                assert_eq!((json_at(&at), read_held(&paths, "claude-code")), (claude_file(kept), Ok(None)));
            }
        }
    }

    /// Where whether the hub's is there cannot be told, or it cannot go, no
    /// turn runs on the account, and no take-back or sleep is said done; one
    /// through the gateway runs. A link in its place is never written through.
    #[test]
    fn a_claude_code_credential_that_cannot_go_is_said() {
        let harness = "claude-code";
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let (grant, at, _) = any_grant(&paths, harness, "tok-1");
        // As these errors spell it: with one separator throughout on Windows.
        let at: PathBuf = at.components().collect();
        let back = HarnessGrant { revoked: true, files: Vec::new(), ..grant.clone() };
        let refused = || {
            let sleep = fence_sandbox_sleep(&paths, &settings).outcome;
            begin_session(&paths);
            for why in [take_turn(&paths, &settings, harness, Some(&on_account())).unwrap_err(), apply(&paths, &settings, &back).unwrap_err(), sleep.unwrap_err()] {
                assert!(why.contains(".claude") && !why.contains("tok-1"), "{why}");
            }
            assert_eq!(take_turn(&paths, &settings, harness, Some(&TurnAuth::Api)), Ok(RunAuth::Api));
        };
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        // Nothing of the hub's was ever here: none of it is looked at.
        std::fs::write(&at, "{ half").unwrap();
        assert_eq!(clear_revoked_shared(&paths, harness), Ok(false));
        std::fs::remove_file(&at).unwrap();
        apply(&paths, &settings, &grant).unwrap();
        apply(&paths, &settings, &back).unwrap();
        for unread in [&b"{\"claudeAiOauth\":{\"accessToken\":\"tok-1\""[..], b"[]", b"{\"claudeAiOauth\":\"\xff\"}"] {
            std::fs::write(&at, unread).unwrap();
            refused();
            // It says what to do, not that the hub's is there, nor of a grant.
            let sleep = fence_sandbox_sleep(&paths, &settings).outcome.unwrap_err();
            begin_session(&paths);
            mark_not_put_back(&paths, harness, true);
            let settled = [apply(&paths, &settings, &back).unwrap_err(), take_turn(&paths, &settings, harness, Some(&on_account())).unwrap_err()];
            mark_not_put_back(&paths, harness, false);
            for why in settled.into_iter().chain([take_turn(&paths, &settings, harness, Some(&on_account())).unwrap_err(), apply(&paths, &settings, &back).unwrap_err(), sleep]) {
                assert!(why.contains("could not be checked") && why.contains(&*at.to_string_lossy()) && why.contains("fix or remove that file, then sign in again"), "{why}");
                assert!(!why.contains("the grant not written") && !why.contains("is still there:") && !why.contains("tok-1"), "{why}");
                assert_eq!(why.matches(&*at.to_string_lossy()).count(), 1, "said once: {why}");
            }
            assert_eq!(std::fs::read(&at).unwrap(), unread, "left as it is");
            // Nor does a take-back that would put a sign-in back in it.
            let kept = Kept::Key { key: CLAUDE_SIGN_IN_KEY.into(), value: None };
            let why = put_back(&paths, &paths.harness_home(harness).unwrap(), &at, &kept).unwrap_err();
            assert!(why.contains("fix or remove that file") && !why.contains("the grant not written") && !why.contains("tok-1"), "{why}");
            assert_eq!(std::fs::read(&at).unwrap(), unread, "left as it is");
        }
        std::fs::write(&at, "[]").unwrap();
        assert!(apply(&paths, &settings, &grant).unwrap_err().contains("the grant not written"));
        for none in ["", " \n", "{}"] {
            std::fs::write(&at, none).unwrap();
            assert_eq!(clear_revoked_shared(&paths, harness), Ok(false), "{none:?}");
        }
        #[cfg(unix)]
        {
            let hubs = claude_file(Some(json!({ "accessToken": "tok-1" }))).to_string();
            std::fs::write(&at, &hubs).unwrap();
            super::proxied_tests::shut(at.parent().unwrap(), 0o500, || {
                refused();
                assert!(take_turn(&paths, &settings, harness, Some(&on_account())).unwrap_err().starts_with("a sign-in that was taken back is still there: "));
            });
            assert_eq!(std::fs::read_to_string(&at).unwrap(), hubs);
            let (folder, outside) = (at.parent().unwrap(), paths.data.join("outside"));
            std::fs::rename(folder, &outside).unwrap();
            std::os::unix::fs::symlink(&outside, folder).unwrap();
            refused();
            std::fs::remove_file(folder).unwrap();
            std::fs::rename(&outside, folder).unwrap();
            let elsewhere = paths.data.join("elsewhere.json");
            std::fs::rename(&at, &elsewhere).unwrap();
            std::os::unix::fs::symlink(&elsewhere, &at).unwrap();
            assert_eq!(clear_revoked_shared(&paths, harness), Ok(false), "a link");
            assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), hubs);
        }
    }

    /// What was taken back of Claude Code's that holds no note is put aside
    /// and noted afresh as the others' is, no copy to go first; till then a
    /// grant is not written over a sign-in that may be the hub's.
    #[test]
    fn what_was_taken_back_of_claude_codes_is_noted_as_the_others_is() {
        let harness = "claude-code";
        for by in ["held", "no digests", "none held", "sleep"] {
            let (_dir, paths) = scratch();
            let settings = Settings::default();
            let (grant, at, _) = any_grant(&paths, harness, "tok-1");
            let back = HarnessGrant { revoked: true, files: Vec::new(), ..grant.clone() };
            let taken = taken_back_path(&paths, harness).unwrap();
            apply(&paths, &settings, &grant).unwrap();
            apply(&paths, &settings, &back).unwrap();
            assert_eq!(read_taken_back(&paths, harness).unwrap().digests, [digest_of("tok-1")]);
            if by == "held" || by == "no digests" {
                apply(&paths, &settings, &claude_grant(&paths, 2, "tok-2")).unwrap();
            }
            if by == "no digests" {
                note(&paths, harness, &Held { granted_digests: BTreeSet::new(), ..read_held(&paths, harness).unwrap().unwrap() });
            }
            std::fs::write(&taken, "not a note").unwrap();
            if by == "none held" || by == "sleep" {
                let maybe = claude_file(Some(json!({ "accessToken": "maybe-own" }))).to_string();
                std::fs::write(&at, &maybe).unwrap();
                assert!(apply(&paths, &settings, &grant).unwrap_err().contains(TAKEN_BACK), "{by}");
                assert_eq!(std::fs::read_to_string(&at).unwrap(), maybe, "{by}: left as it is");
                assert_eq!(read_held(&paths, harness), Ok(None), "{by}");
            }
            match by {
                // Whose it is cannot be told any more: never slept on.
                "sleep" => {
                    for _ in 0..2 {
                        let why = fence_sandbox_sleep(&paths, &settings).outcome.unwrap_err();
                        assert!(why.contains(&*at.to_string_lossy()) && !why.contains("maybe-own"), "{why}");
                    }
                    assert!(std::fs::read_to_string(&at).unwrap().contains("maybe-own"), "left as it is");
                }
                "none held" => assert_eq!(apply(&paths, &settings, &back), Ok(false)),
                _ => assert_eq!(apply(&paths, &settings, &back), Ok(true)),
            }
            begin_session(&paths);
            assert_eq!(std::fs::read_to_string(taken.with_file_name("claude-code.json.corrupt")).unwrap(), "not a note", "{by}: put aside");
            let digests = if by == "held" { vec![digest_of("tok-2")] } else { Vec::new() };
            assert_eq!(read_taken_back(&paths, harness).unwrap().digests, digests, "{by}");
            assert_eq!(apply(&paths, &settings, &claude_grant(&paths, 3, "tok-3")), Ok(true), "{by}");
        }
    }

    /// A note of an earlier node's has no digests of Claude Code's grant: the
    /// one held is noted with the next. Those a grant held long lets go are
    /// noted as taken back.
    #[test]
    fn a_claude_code_grant_before_the_one_held_is_known_too() {
        let harness = "claude-code";
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        apply(&paths, &settings, &claude_grant(&paths, 1, "tok-1")).unwrap();
        let held = || read_held(&paths, harness).unwrap().unwrap();
        note(&paths, harness, &Held { granted_digests: BTreeSet::new(), ..held() });
        apply(&paths, &settings, &claude_grant(&paths, 2, "tok-2")).unwrap();
        assert_eq!(held().granted_digests, BTreeSet::from([digest_of("tok-1"), digest_of("tok-2")]));
        let earlier: BTreeSet<String> = (1..MOST_DIGESTS).map(|n| digest_of(&n.to_string())).collect();
        note(&paths, harness, &Held { granted_digests: earlier.iter().cloned().chain([digest_of("tok-2")]).collect(), ..held() });
        apply(&paths, &settings, &claude_grant(&paths, 3, "tok-3")).unwrap();
        assert_eq!(held().granted_digests, BTreeSet::from([digest_of("tok-2"), digest_of("tok-3")]));
        assert_eq!(read_taken_back(&paths, harness).unwrap().digests.into_iter().collect::<BTreeSet<_>>(), earlier);
    }

    /// While the note of a take-back is stuck, a credential of the hub's that
    /// Claude Code wrote again is known by its shape, though a key was added
    /// to it or a newer grant follows: never kept for the person's, whose own
    /// comes back. One they made since, with a refresh token, is theirs.
    #[cfg(unix)]
    #[test]
    fn a_claude_code_credential_written_again_is_known_by_its_shape_while_the_note_is_stuck() {
        let harness = "claude-code";
        for (case, there, next) in [
            ("a key added", json!({ "accessToken": "tok-1", "added": 1 }), (1, "tok-1")),
            ("a newer grant", json!({ "accessToken": "tok-1" }), (2, "tok-2")),
            ("the person's", persons_with("tok-1"), (1, "tok-1")),
            ("the person's, a newer grant", persons_with("tok-1"), (2, "tok-2")),
        ] {
            for said in [false, true] {
                for retried in [false, true] {
                    let case = format!("{case}, said {said}, retried {retried}");
                    let (_dir, paths) = scratch();
                    let settings = Settings::default();
                    let (grant, at, _) = any_grant(&paths, harness, "tok-1");
                    let back = HarnessGrant { revoked: true, files: Vec::new(), ..grant.clone() };
                    let own = claude_file(Some(json!({ "accessToken": "own", "refreshToken": "own-refresh" })));
                    let written = claude_file(Some(there.clone()));
                    let persons = has_refresh_token(&there);
                    let turn = || take_turn(&paths, &settings, harness, Some(&on_account()));
                    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                    std::fs::write(&at, own.to_string()).unwrap();
                    apply(&paths, &settings, &grant).unwrap();
                    if said {
                        note(&paths, harness, &Held { taken_back: true, ..read_held(&paths, harness).unwrap().unwrap() });
                    }
                    let shut = super::proxied_tests::shut(&grants_dir(&paths), 0o500, || {
                        apply(&paths, &settings, &back).unwrap_err();
                        assert_eq!(json_at(&at), own, "{case}: put back");
                        std::fs::write(&at, written.to_string()).unwrap();
                        let granted = apply(&paths, &settings, &claude_grant(&paths, next.0, next.1));
                        if persons {
                            granted.expect_err(&case);
                            assert!(!is_marked_not_put_back(&paths, harness), "{case}");
                            assert_eq!(json_at(&at), written, "{case}: not written over");
                        } else {
                            // Held again only where the note on disk says so.
                            assert_eq!(granted.is_ok(), !said && next.0 == 1, "{case}: {granted:?}");
                            assert_eq!(is_marked_not_put_back(&paths, harness), granted.is_err(), "{case}");
                        }
                        if retried {
                            apply(&paths, &settings, &back).unwrap_err();
                            assert!(!turn().unwrap_err().contains("tok-"), "{case}");
                            assert_eq!(&json_at(&at), if persons { &written } else { &own }, "{case}");
                        }
                    });
                    if shut.is_none() {
                        return;
                    }
                    apply(&paths, &settings, &back).unwrap();
                    assert_eq!(turn(), Ok(RunAuth::Account), "{case}");
                    assert_eq!((json_at(&at), read_held(&paths, harness)), (if persons { written } else { own }, Ok(None)), "{case}");
                }
            }
        }
    }

    /// A turn that carries a grant older than one taken back whose file could
    /// not be put back never runs on what is there, the note saying so or
    /// not: it is refused, as one with no grant is, while the person's own
    /// cannot be back, or that cannot be noted, and says which. Once it can,
    /// it is put back by that turn, or that grant's own frame, which says so,
    /// and the grant is not written. Over a grant held, it runs on that.
    #[cfg(unix)]
    #[test]
    fn a_grant_older_than_one_not_put_back_yet_is_refused() {
        use super::proxied_tests::shut;
        for harness in SIGNED_IN {
            for (home_shut, grants_shut) in [(true, false), (true, true), (false, true)] {
                for by_turn in [true, false] {
                    let case = format!("{harness}, home shut {home_shut}, grants shut {grants_shut}, by turn {by_turn}");
                    let (_dir, paths) = scratch();
                    let settings = Settings::default();
                    let (grant, at, own) = any_grant(&paths, harness, "tok-5");
                    let grant = HarnessGrant { version: 5, ..grant };
                    let older = HarnessGrant { version: 4, ..any_grant(&paths, harness, "tok-4").0 };
                    let back = HarnessGrant { revoked: true, files: Vec::new(), ..grant.clone() };
                    let turn = || take_turn(&paths, &settings, harness, Some(&TurnAuth::Account { grant: Some(older.clone()) }));
                    let is_own = || assert_eq!(json_at(&at), serde_json::from_str::<Value>(&own).unwrap(), "{case}: the person's own");
                    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
                    std::fs::write(&at, &own).unwrap();
                    apply(&paths, &settings, &grant).unwrap();
                    assert_eq!((turn(), apply(&paths, &settings, &older)), (Ok(RunAuth::Account), Ok(false)), "{case}: held");
                    let fail = || {
                        apply(&paths, &settings, &back).unwrap_err();
                        assert_eq!(read_held(&paths, harness).unwrap().unwrap().taken_back, !grants_shut, "{case}");
                        for why in [turn().unwrap_err(), apply(&paths, &settings, &older).unwrap_err()] {
                            assert_eq!((why.contains("could not be put back yet"), why.contains("could not be noted yet")), (home_shut, !home_shut), "{case}: {why}");
                            assert!(why.contains("a grant older than the one taken back is not written") && !why.contains("tok-"), "{case}: {why}");
                        }
                        if home_shut { assert!(std::fs::read_to_string(&at).unwrap().contains("tok-5"), "{case}: the hub's still") } else { is_own() }
                    };
                    let shut_grants = || {
                        if grants_shut {
                            return shut(&grants_dir(&paths), 0o500, fail);
                        }
                        fail();
                        Some(())
                    };
                    let done = if home_shut { shut(at.parent().unwrap(), 0o500, shut_grants).flatten() } else { shut_grants() };
                    if done.is_none() {
                        return;
                    }
                    if by_turn { assert_eq!(turn(), Ok(RunAuth::Account), "{case}") } else { assert_eq!(apply(&paths, &settings, &older), Ok(true), "{case}: its files moved") }
                    is_own();
                    assert_eq!(read_held(&paths, harness), Ok(None), "{case}: nothing is held, the older grant neither");
                    assert!(!is_marked_not_put_back(&paths, harness), "{case}");
                    assert_eq!(turn(), Ok(RunAuth::Account), "{case}");
                    assert!(std::fs::read_to_string(&at).unwrap().contains("tok-4"), "{case}: written, none being held");
                }
            }
        }
    }

    /// Nor does such a turn run where a credential taken back is there once
    /// its files are: what the note had was itself the hub's, and it cannot
    /// be looked at whether that is there.
    #[test]
    fn a_grant_older_than_one_taken_back_leaves_none_of_the_hubs() {
        for harness in HARNESSES {
            let (_dir, paths) = scratch();
            let settings = Settings::default();
            let shared = shared(&paths, harness);
            apply(&paths, &settings, &grant(harness, 5, "tok-1")).unwrap();
            apply(&paths, &settings, &taken_back(harness)).unwrap();
            // An earlier node kept the hub's as the person's.
            let kept = BTreeMap::from([(shared.to_string_lossy().into_owned(), Kept::File { body: Some(hubs(harness, "tok-1")), modified: None, unverified: false })]);
            note(&paths, harness, &Held { account: "Hub".into(), version: 5, kept, taken_back: true, ..Held::default() });
            std::fs::write(&shared, hubs(harness, "tok-2")).unwrap();
            assert_eq!(apply(&paths, &settings, &grant(harness, 4, "tok-4")), Ok(true), "{harness}");
            assert_eq!((there(&shared), read_held(&paths, harness)), (false, Ok(None)), "{harness}");
        }
    }

    /// The homes' folder that can be entered but not listed may have one with
    /// a sign-in of the hub's that nothing else names: no sandbox sleeps on
    /// it, though what is known of is taken back. One that is not there has
    /// none.
    #[cfg(unix)]
    #[test]
    fn no_sandbox_sleeps_on_a_homes_folder_it_cannot_list() {
        for harness in SIGNED_IN {
            for mode in [0o100, 0o111] {
                let (_dir, paths) = scratch();
                let settings = Settings::default();
                assert_eq!(fence_sandbox_sleep(&paths, &settings).outcome, Ok(Vec::new()), "no folder");
                begin_session(&paths);
                let (grant, at, _) = any_grant(&paths, harness, "tok-1");
                apply(&paths, &settings, &grant).unwrap();
                let hubs = std::fs::read_to_string(&at).unwrap();
                apply(&paths, &settings, &HarnessGrant { revoked: true, files: Vec::new(), ..grant }).unwrap();
                std::fs::write(&at, &hubs).unwrap();
                let other = if harness == "muse" { "codex" } else { "muse" };
                let (known, known_at, own) = any_grant(&paths, other, "tok-2");
                std::fs::create_dir_all(known_at.parent().unwrap()).unwrap();
                std::fs::write(&known_at, &own).unwrap();
                apply(&paths, &settings, &known).unwrap();
                let homes = paths.homes();
                let Some(why) = super::proxied_tests::shut(&homes, mode, || {
                    let why = fence_sandbox_sleep(&paths, &settings).outcome.expect_err(harness);
                    assert_eq!(std::fs::read_to_string(&at).unwrap(), hubs, "{harness}: nothing names it");
                    assert_eq!((std::fs::read_to_string(&known_at).unwrap(), read_held(&paths, other)), (own, Ok(None)), "{harness}: what is known goes");
                    why
                }) else {
                    return;
                };
                assert!(why.contains(&format!("{}: ", homes.display())) && !why.contains("tok-"), "{why}");
                assert_eq!(fence_sandbox_sleep(&paths, &settings).outcome, Ok(Vec::new()), "{harness}: once it can be");
                begin_session(&paths);
                assert!(!std::fs::read_to_string(&at).unwrap_or_default().contains("tok-1"), "{harness}: gone");
            }
        }
    }

    /// A note that cannot be looked at is not one that is gone: a sandbox
    /// going to sleep forgets nothing of the take-back that failed, though
    /// the person's own sign-in is there by then.
    #[cfg(unix)]
    #[test]
    fn a_sleep_never_takes_a_note_it_cannot_look_at_for_gone() {
        use super::proxied_tests::shut;
        for harness in SIGNED_IN {
            let (_dir, paths) = scratch();
            let settings = Settings::default();
            let (grant, at, own) = any_grant(&paths, harness, "tok-1");
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(&at, &own).unwrap();
            apply(&paths, &settings, &grant).unwrap();
            let failed = shut(at.parent().unwrap(), 0o500, || apply(&paths, &settings, &HarnessGrant { revoked: true, files: Vec::new(), ..grant.clone() }).unwrap_err());
            if failed.is_none() {
                return;
            }
            // Gone, so nothing but the note says there is anything left.
            std::fs::remove_file(&at).unwrap();
            let why = shut(&grants_dir(&paths), 0o000, || fence_sandbox_sleep(&paths, &settings).outcome.unwrap_err()).unwrap();
            assert!(why.contains(&format!("{harness}.json")), "{why}");
            assert!(is_marked_not_put_back(&paths, harness), "{harness}");
            assert_eq!(fence_sandbox_sleep(&paths, &settings).outcome, Ok(vec![harness.to_owned()]), "{harness}");
            assert_eq!((json_at(&at), read_held(&paths, harness)), (serde_json::from_str(&own).unwrap(), Ok(None)), "{harness}: put back");
            begin_session(&paths);
        }
    }

    /// The note gone, the harness's sign-in is never looked for through a
    /// link, in its place or on the way to it: no turn runs on the account
    /// till that is gone.
    #[cfg(unix)]
    #[test]
    fn a_sign_in_whose_note_is_gone_is_never_read_through_a_link() {
        use std::os::unix::fs::symlink;
        for harness in SIGNED_IN {
            for way in ["file", "nowhere", "folder"] {
                let (_dir, paths) = scratch();
                let settings = Settings::default();
                let (_, at, own) = note_let_go(&paths, harness);
                let elsewhere = paths.data.join("elsewhere");
                std::fs::create_dir_all(&elsewhere).unwrap();
                let file = elsewhere.join(at.file_name().unwrap());
                std::fs::write(&file, &own).unwrap();
                let link = if way == "folder" { at.parent().unwrap().to_path_buf() } else { at.clone() };
                if way == "folder" {
                    std::fs::remove_dir_all(&link).unwrap();
                    symlink(&elsewhere, &link).unwrap();
                } else {
                    std::fs::remove_file(&link).unwrap();
                    symlink(if way == "file" { file.clone() } else { elsewhere.join("none") }, &link).unwrap();
                }
                let turn = || take_turn(&paths, &settings, harness, Some(&on_account()));
                for _ in 0..2 {
                    let turned = turn();
                    assert!(turned.as_ref().is_err_and(|why| why.contains(&*link.to_string_lossy())), "{harness} {way}: {turned:?}");
                }
                assert!(there(&link) && std::fs::read_to_string(&file).unwrap() == own, "{harness} {way}: left as it is");
                std::fs::remove_file(&link).unwrap();
                assert_eq!(turn(), Ok(RunAuth::Account), "{harness} {way}");
            }
        }
    }

    /// Of a grant of two files, one put back and one that cannot be: only
    /// the other is tried again, though the note cannot say so.
    #[cfg(unix)]
    #[test]
    fn only_the_files_left_are_put_back_though_the_note_is_stuck() {
        use super::proxied_tests::shut;
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let at = shared(&paths, "codex");
        let other = paths.harness_home("codex").unwrap().join("beside/other.json");
        std::fs::create_dir_all(other.parent().unwrap()).unwrap();
        std::fs::write(&at, persons("codex")).unwrap();
        std::fs::write(&other, "{\"was\":1}").unwrap();
        let mut grant = grant("codex", 1, "tok-1");
        grant.files.push(GrantFile { path: "{home}/beside/other.json".into(), write: GrantWrite::Whole { body: "{\"hub\":1}".into() } });
        apply(&paths, &settings, &grant).unwrap();
        let newer = persons("codex").replace("own", "newer");
        let turn = || take_turn(&paths, &settings, "codex", Some(&on_account()));
        let shut = shut(other.parent().unwrap(), 0o500, || {
            shut(&grants_dir(&paths), 0o500, || {
                apply(&paths, &settings, &taken_back("codex")).unwrap_err();
                assert_eq!(std::fs::read_to_string(&at).unwrap(), persons("codex"));
                std::fs::write(&at, &newer).unwrap();
                for _ in 0..2 {
                    assert!(turn().unwrap_err().contains("could not be put back yet"));
                    apply(&paths, &settings, &taken_back("codex")).unwrap_err();
                }
            })
        });
        if shut.flatten().is_none() {
            return;
        }
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "{\"hub\":1}", "still the grant's");
        assert_eq!(turn(), Ok(RunAuth::Account));
        assert_eq!((std::fs::read_to_string(&at).unwrap(), std::fs::read_to_string(&other).unwrap()), (newer, "{\"was\":1}".to_owned()));
        assert_eq!(read_held(&paths, "codex"), Ok(None));
    }

    /// The same where there was no sign-in before, on every system; a folder
    /// is in the file's place.
    #[test]
    fn a_turn_puts_back_what_a_take_back_could_not() {
        for harness in HARNESSES {
            let (_dir, paths) = scratch();
            let settings = Settings::default();
            let shared = shared(&paths, harness);
            apply(&paths, &settings, &grant(harness, 1, "tok-1")).unwrap();
            std::fs::remove_file(&shared).unwrap();
            std::fs::create_dir(&shared).unwrap();
            apply(&paths, &settings, &taken_back(harness)).unwrap_err();
            assert!(take_turn(&paths, &settings, harness, Some(&on_account())).unwrap_err().contains("auth.json"), "{harness}");
            take_turn(&paths, &settings, harness, Some(&TurnAuth::Api)).unwrap();
            std::fs::remove_dir(&shared).unwrap();
            std::fs::write(&shared, hubs(harness, "tok-1")).unwrap();
            take_turn(&paths, &settings, harness, Some(&on_account())).unwrap();
            assert_eq!((there(&shared), read_held(&paths, harness)), (false, Ok(None)), "{harness}");

            // What it puts back is itself one the hub took back before (an
            // earlier node kept it as the person's): it goes too.
            let kept = BTreeMap::from([(shared.to_string_lossy().into_owned(), Kept::File { body: Some(hubs(harness, "tok-1")), modified: None, unverified: false })]);
            note(&paths, harness, &Held { account: "Hub".into(), kept, taken_back: true, ..Held::default() });
            std::fs::write(&shared, hubs(harness, "tok-2")).unwrap();
            take_turn(&paths, &settings, harness, Some(&on_account())).unwrap();
            assert_eq!((there(&shared), read_held(&paths, harness)), (false, Ok(None)), "{harness}: taken back before");
        }
    }

    /// Its files put back and only a copy left, the turn runs on its
    /// account: the harness reads the person's own by then, and the copy is
    /// noted for the next try.
    #[cfg(unix)]
    #[test]
    fn a_turn_runs_once_its_files_are_put_back_though_a_copy_is_left() {
        for harness in HARNESSES {
            let (_dir, paths) = scratch();
            let settings = Settings::default();
            let dirs = homes(&paths, harness);
            let shared = shared(&paths, harness);
            std::fs::create_dir_all(shared.parent().unwrap()).unwrap();
            std::fs::write(&shared, persons(harness)).unwrap();
            apply(&paths, &settings, &grant(harness, 1, "tok-1")).unwrap();
            note(&paths, harness, &Held { taken_back: true, ..read_held(&paths, harness).unwrap().unwrap() });
            write_copy(&dirs[0].join("auth.json"), &hubs(harness, "tok-1"));
            let shut = super::proxied_tests::shut(&dirs[0], 0o500, || {
                for _ in 0..2 {
                    assert_eq!(take_turn(&paths, &settings, harness, Some(&on_account())), Ok(RunAuth::Account), "{harness}");
                    assert_eq!(std::fs::read_to_string(&shared).unwrap(), persons(harness));
                    assert!(copies_left(&paths, harness) && account_name(&paths, harness).is_none());
                }
            });
            if shut.is_none() {
                return;
            }
            take_turn(&paths, &settings, harness, Some(&on_account())).unwrap();
            assert_eq!((there(&dirs[0].join("auth.json")), read_held(&paths, harness)), (false, Ok(None)), "{harness}");
        }
    }

    /// What an earlier take-back left, taken back again: a credential taken
    /// back that was written into the shared home since goes with it, a copy
    /// still stuck or not; the person's own stays.
    #[test]
    fn a_take_back_of_what_was_left_takes_the_shared_credential_too() {
        for harness in HARNESSES {
            for account in ["", " "] {
                let (_dir, paths) = scratch();
                let settings = Settings::default();
                let shared = shared(&paths, harness);
                apply(&paths, &settings, &grant(harness, 1, "tok-1")).unwrap();
                apply(&paths, &settings, &taken_back(harness)).unwrap();
                let left = Held { account: account.into(), unswept: true, granted_digests: BTreeSet::from([digest_of("tok-1")]), ..Held::default() };
                for (body, stays) in [(hubs(harness, "tok-1"), false), (persons(harness), true)] {
                    note(&paths, harness, &left);
                    std::fs::write(&shared, body).unwrap();
                    assert_eq!(apply(&paths, &settings, &taken_back(harness)), Ok(true));
                    assert_eq!((there(&shared), read_held(&paths, harness)), (stays, Ok(None)), "{harness}");
                }
                // A turn finishes one whose account is blank all the same.
                note(&paths, harness, &left);
                take_turn(&paths, &settings, harness, Some(&TurnAuth::Api)).unwrap();
                assert_eq!(read_held(&paths, harness), Ok(None), "{harness}");
                #[cfg(unix)]
                {
                    let dir = homes(&paths, harness).remove(0);
                    write_copy(&dir.join("auth.json"), &hubs(harness, "tok-1"));
                    note(&paths, harness, &left);
                    std::fs::write(&shared, hubs(harness, "tok-1")).unwrap();
                    super::proxied_tests::shut(&dir, 0o500, || {
                        apply(&paths, &settings, &taken_back(harness)).unwrap_err();
                        assert!(!there(&shared) && copies_left(&paths, harness), "{harness}: the copy alone is left");
                    });
                }
            }
        }
    }

    /// An earlier node's note, of a grant held or of nothing left, says no
    /// digests: its take-back begins what was taken back again all the same
    /// where that holds no note.
    #[test]
    fn a_take_back_with_no_digests_begins_what_was_taken_back_again() {
        for harness in HARNESSES {
            for holds in [true, false] {
                let (_dir, paths) = scratch();
                let settings = Settings::default();
                let taken = taken_back_path(&paths, harness).unwrap();
                if holds {
                    apply(&paths, &settings, &grant(harness, 1, "tok-1")).unwrap();
                    note(&paths, harness, &Held { granted_digests: BTreeSet::new(), ..read_held(&paths, harness).unwrap().unwrap() });
                } else {
                    note(&paths, harness, &Held::default());
                }
                std::fs::create_dir_all(taken.parent().unwrap()).unwrap();
                std::fs::write(&taken, "not a note").unwrap();
                assert_eq!(apply(&paths, &settings, &taken_back(harness)), Ok(true), "{harness} {holds}");
                assert_eq!(std::fs::read_to_string(taken.with_file_name(format!("{harness}.json.corrupt"))).unwrap(), "not a note");
                assert_eq!((there(&taken), read_held(&paths, harness)), (false, Ok(None)), "{harness} {holds}");
            }
        }
    }

    /// Nothing is taken away or moved through a folder that is a link: the
    /// shared sign-in's, or the one what was taken back is noted in.
    #[cfg(unix)]
    #[test]
    fn nothing_is_taken_away_or_moved_through_a_linked_folder() {
        for harness in HARNESSES {
            let (dir, paths) = scratch();
            let settings = Settings::default();
            let copy = homes(&paths, harness).remove(0).join("auth.json");
            apply(&paths, &settings, &grant(harness, 1, "tok-1")).unwrap();
            apply(&paths, &settings, &taken_back(harness)).unwrap();
            // `folder` moved out of the node's folder, a link in its place.
            let link = |folder: &Path| {
                let outside = dir.0.join(format!("outside-{}", uuid::Uuid::new_v4()));
                std::fs::rename(folder, &outside).unwrap();
                std::os::unix::fs::symlink(&outside, folder).unwrap();
                outside
            };
            let unlink = |folder: &Path, outside: &Path| {
                std::fs::remove_file(folder).unwrap();
                std::fs::rename(outside, folder).unwrap();
            };
            // Every folder from the harness's home to the shared sign-in's.
            let (home, shared) = (paths.harness_home(harness).unwrap(), shared(&paths, harness));
            std::fs::write(&shared, hubs(harness, "tok-1")).unwrap();
            for folder in shared.ancestors().skip(1).take_while(|folder| folder.starts_with(&home)) {
                let outside = link(folder);
                let why = clear_revoked_shared(&paths, harness).unwrap_err();
                assert!(why.contains(&*folder.to_string_lossy()), "{why}");
                assert_eq!(take_turn(&paths, &settings, harness, Some(&on_account())).unwrap_err(), why);
                assert!(why.starts_with("whether a sign-in that was taken back is still there could not be checked: "), "{why}");
                take_turn(&paths, &settings, harness, Some(&TurnAuth::Api)).unwrap();
                assert!(there(&shared), "{harness}: {}", folder.display());
                unlink(folder, &outside);
            }
            assert_eq!(clear_revoked_shared(&paths, harness), Ok(true), "{harness}: its own folders");

            let taken = taken_back_path(&paths, harness).unwrap();
            std::fs::write(&taken, "not a note").unwrap();
            write_copy(&copy, &persons(harness));
            for folder in [taken.parent().unwrap().to_path_buf(), grants_dir(&paths)] {
                let outside = link(&folder);
                assert!(matches!(look_at_taken_back(&paths, harness), Err(Unread::Refused(_))), "{harness}: not even read");
                let why = repair_corrupt_taken_back(&paths, harness, false).unwrap_err();
                assert!(why.contains(TAKEN_BACK), "{why}");
                assert_eq!(std::fs::read_to_string(&taken).unwrap(), "not a note", "{harness}: left there");
                assert!(there(&copy), "{harness}: and nothing done");
                unlink(&folder, &outside);
            }
            repair_corrupt_taken_back(&paths, harness, false).unwrap();
            assert!(!there(&taken) && !there(&copy), "{harness}");
        }
    }

    /// A grant none of whose files could be written, one of them no longer
    /// readable: whether it holds the grant's is not known, so the note
    /// stays, and a take-back does what it says.
    #[test]
    fn a_grant_not_written_stays_noted_where_a_file_of_it_cannot_be_read() {
        for harness in HARNESSES {
            let (_dir, paths) = scratch();
            let settings = Settings::default();
            let shared = shared(&paths, harness);
            // The second's folder is made where the first is to be: that can
            // be neither written nor read from then.
            let mut two = grant(harness, 1, "tok-1");
            let path = format!("{}/more.json", two.files[0].path);
            two.files.push(GrantFile { path, write: GrantWrite::Whole { body: "{}".into() } });
            assert!(apply(&paths, &settings, &two).unwrap_err().contains("auth.json"), "{harness}");
            assert!(text_of(&shared).is_err() && text_of(&shared.join("more.json")) == Ok(None), "{harness}");
            let held = read_held(&paths, harness).unwrap().unwrap();
            assert!(held.is_part_written() && held.kept.len() == 2, "{harness}: {held:?}");
            assert_eq!(held.granted_digests, BTreeSet::from([digest_of("tok-1")]));
            assert!(holds_non_renewable_grant(&paths, harness));
            std::fs::remove_dir(&shared).unwrap();
            assert_eq!(apply(&paths, &settings, &taken_back(harness)), Ok(true));
            assert_eq!(read_held(&paths, harness), Ok(None), "{harness}");
        }
    }

    /// An earlier node's note (no digests) of a take-back whose copies went
    /// already, tried again: a copy there now is the person's, and stays.
    /// One whose copies may be left still takes every one.
    #[test]
    fn a_take_back_finished_later_takes_no_copy_made_since() {
        for harness in HARNESSES {
            for (unswept, stays) in [(false, true), (true, false)] {
                let (_dir, paths) = scratch();
                let settings = Settings::default();
                let at = homes(&paths, harness)[0].join("auth.json");
                let left = Held { unswept, links_left: BTreeSet::from([shared(&paths, harness).to_string_lossy().into_owned()]), ..Held::default() };
                write_private(&paths, &grants_dir(&paths), &held_path(&paths, harness).unwrap(), &note_of(&left).unwrap()).unwrap();
                write_copy(&at, &persons(harness));
                take_turn(&paths, &settings, harness, Some(&TurnAuth::Api)).unwrap();
                assert_eq!((there(&at), read_held(&paths, harness)), (stays, Ok(None)), "{harness} unswept {unswept}");
                fence_sandbox_sleep(&paths, &settings).outcome.unwrap();
                assert!(!there(&at), "{harness}: a sleep takes every one");
            }
        }
    }

    /// The digests a grant held long lets go are noted as taken back, so a
    /// copy a process on one of them writes later goes too; where they
    /// cannot be noted, the grant's note keeps them all.
    #[test]
    fn the_digests_a_long_held_grant_lets_go_are_taken_back() {
        for harness in HARNESSES {
            for (noted, corrupt) in [(true, false), (true, true), (false, false)] {
                let (_dir, paths) = scratch();
                let settings = Settings::default();
                let dirs = homes(&paths, harness);
                apply(&paths, &settings, &grant(harness, 1, "tok-1")).unwrap();
                let earlier: BTreeSet<String> = (1..MOST_DIGESTS).map(|n| digest_of(&n.to_string())).collect();
                let all: BTreeSet<String> = earlier.iter().cloned().chain([digest_of("tok-1")]).collect();
                assert_eq!(all.len(), MOST_DIGESTS);
                let held = Held { granted_digests: all.clone(), ..read_held(&paths, harness).unwrap().unwrap() };
                std::fs::write(held_path(&paths, harness).unwrap(), note_of(&held).unwrap()).unwrap();
                let note = taken_back_path(&paths, harness).unwrap();
                if !noted {
                    std::fs::create_dir_all(&note).unwrap();
                }
                // One that holds no note is begun again with them.
                if corrupt {
                    std::fs::create_dir_all(note.parent().unwrap()).unwrap();
                    std::fs::write(&note, "not a note").unwrap();
                }
                apply(&paths, &settings, &grant(harness, 2, "tok-2")).unwrap();
                let now = read_held(&paths, harness).unwrap().unwrap().granted_digests;
                if !noted {
                    assert_eq!(now, all.into_iter().chain([digest_of("tok-2")]).collect(), "{harness}: none lost");
                    continue;
                }
                assert_eq!(now, BTreeSet::from([digest_of("tok-1"), digest_of("tok-2")]), "{harness}");
                assert_eq!(read_taken_back(&paths, harness).unwrap().digests.into_iter().collect::<BTreeSet<_>>(), earlier, "{harness}");
                assert_eq!(there(&note.with_file_name(format!("{harness}.json.corrupt"))), corrupt, "{harness}: put aside");
                // One of the newest the note keeps once the rest are added.
                let late = (1..MOST_DIGESTS).map(|n| n.to_string()).max_by_key(|n| digest_of(n)).unwrap();
                write_copy(&dirs[0].join("auth.json"), &with_token(harness, &late));
                write_copy(&dirs[1].join("auth.json"), &persons(harness));
                assert_eq!(apply(&paths, &settings, &taken_back(harness)), Ok(true));
                assert!(!there(&dirs[0].join("auth.json")), "{harness}: known by what was let go");
                assert!(there(&dirs[1].join("auth.json")), "{harness}: the person's own");
            }
        }
    }

    /// What was taken back that holds no note is put aside, every copy gone
    /// first, by a take-back (a grant held or not) or a sleep: from then
    /// what is taken back is noted again, and grants and sign-ins are kept as
    /// ever. The shared sign-in is left as it is.
    #[test]
    fn what_was_taken_back_unread_is_noted_afresh_by_a_take_back_or_a_sleep() {
        for harness in HARNESSES {
            for by in ["held", "none held", "sleep"] {
                let (_dir, paths) = scratch();
                let settings = Settings::default();
                let at = homes(&paths, harness)[0].join("auth.json");
                let shared = shared(&paths, harness);
                let note = taken_back_path(&paths, harness).unwrap();
                let aside = note.with_file_name(format!("{harness}.json.corrupt"));
                apply(&paths, &settings, &grant(harness, 1, "tok-1")).unwrap();
                apply(&paths, &settings, &taken_back(harness)).unwrap();
                if by == "held" {
                    apply(&paths, &settings, &grant(harness, 2, "tok-2")).unwrap();
                } else {
                    std::fs::write(&shared, hubs(harness, "maybe-own")).unwrap();
                }
                std::fs::write(&aside, "one before").unwrap();
                std::fs::write(&note, b"not a note \xff").unwrap();
                write_copy(&at, &persons(harness));
                // Whatever only asks begins nothing again.
                assert!(is_taken_back(&paths, harness, &persons(harness)));
                take_turn(&paths, &settings, harness, Some(&on_account())).unwrap();
                assert_eq!(std::fs::read(&note).unwrap(), b"not a note \xff");
                match by {
                    "held" => assert_eq!(apply(&paths, &settings, &taken_back(harness)), Ok(true)),
                    "none held" => assert_eq!(apply(&paths, &settings, &taken_back(harness)), Ok(false)),
                    // Whose the shared one is cannot be told any more: never
                    // slept on.
                    _ => {
                        for _ in 0..2 {
                            let why = fence_sandbox_sleep(&paths, &settings).outcome.unwrap_err();
                            assert!(why.contains(&*shared.to_string_lossy()) && !why.contains("maybe-own"), "{harness}: {why}");
                        }
                    }
                }
                begin_session(&paths);
                assert_eq!(std::fs::read(&aside).unwrap(), b"not a note \xff", "{harness} {by}: put aside");
                assert!(!there(&at), "{harness} {by}: every copy went");
                let digests = if by == "held" { vec![digest_of("tok-2")] } else { Vec::new() };
                assert_eq!(read_taken_back(&paths, harness).unwrap().digests, digests, "{harness} {by}");
                if by != "held" {
                    assert_eq!(std::fs::read_to_string(&shared).unwrap(), hubs(harness, "maybe-own"), "{harness} {by}");
                    std::fs::remove_file(&shared).unwrap();
                }
                if by == "sleep" {
                    assert_eq!(fence_sandbox_sleep(&paths, &settings).outcome, Ok(Vec::new()), "{harness}: gone");
                    begin_session(&paths);
                }
                write_copy(&at, &persons(harness));
                assert_eq!(adopt(&paths, harness, &at), Ok(true), "{harness} {by}: kept again");
                assert_eq!(apply(&paths, &settings, &grant(harness, 3, "tok-3")), Ok(true));
            }
        }
    }

    /// Nothing is begun again where a copy is left, nor where something else
    /// is in the note's place: a folder or a link stays, and no take-back or
    /// sleep is said done over it.
    #[cfg(unix)]
    #[test]
    fn what_was_taken_back_is_begun_again_only_over_a_file_with_no_copy_left() {
        for harness in HARNESSES {
            let (_dir, paths) = scratch();
            let settings = Settings::default();
            let dir = homes(&paths, harness).remove(0);
            std::fs::create_dir_all(paths.harness_home(harness).unwrap()).unwrap();
            let note = taken_back_path(&paths, harness).unwrap();
            std::fs::create_dir_all(note.parent().unwrap()).unwrap();
            std::fs::write(&note, "not a note").unwrap();
            write_copy(&dir.join("auth.json"), &persons(harness));
            super::proxied_tests::shut(&dir, 0o500, || {
                assert!(apply(&paths, &settings, &taken_back(harness)).unwrap_err().contains("auth.json"));
                fence_sandbox_sleep(&paths, &settings).outcome.unwrap_err();
                begin_session(&paths);
                assert_eq!(std::fs::read_to_string(&note).unwrap(), "not a note", "{harness}");
            });
            std::fs::remove_file(&note).unwrap();
            let elsewhere = paths.data.join("elsewhere.json");
            for (target, body) in [("a folder", None), ("a link to no note", Some("not a note")), ("a link to a note", Some("{\"digests\":[]}")), ("a link to nothing", None)] {
                let _ = std::fs::remove_file(&elsewhere);
                if let Some(body) = body {
                    std::fs::write(&elsewhere, body).unwrap();
                }
                if target == "a folder" { std::fs::create_dir(&note).unwrap() } else { std::os::unix::fs::symlink(&elsewhere, &note).unwrap() }
                assert!(is_taken_back(&paths, harness, &persons(harness)), "{harness}: {target}");
                assert!(apply(&paths, &settings, &taken_back(harness)).unwrap_err().contains(TAKEN_BACK), "{harness}: {target}");
                let why = fence_sandbox_sleep(&paths, &settings).outcome.unwrap_err();
                begin_session(&paths);
                assert!(why.contains(TAKEN_BACK), "{harness}: {target}: {why}");
                let is = std::fs::symlink_metadata(&note).unwrap();
                assert_eq!(is.is_dir(), target == "a folder", "{harness}: {target} left there");
                assert!(!there(&note.with_file_name(format!("{harness}.json.corrupt"))));
                if is.is_dir() { std::fs::remove_dir(&note).unwrap() } else { std::fs::remove_file(&note).unwrap() }
            }
        }
    }

    /// A Codex sign-in with a refresh token or an API key beside a token the
    /// hub took back: in the shared home it is the person's only one, never
    /// taken away nor lost to a grant; as a copy it is let go wherever it is
    /// found, so no revoked token comes back beside a made up refresh token.
    #[test]
    fn a_codex_token_taken_back_is_told_by_where_it_is() {
        for harness in ["codex", "codex-security"] {
            for beside in [json!({ "tokens": { "access_token": "tok-1", "refresh_token": "rt" } }), json!({ "refresh_token": "rt", "tokens": { "access_token": "tok-1" } }), json!({ "OPENAI_API_KEY": "sk", "tokens": { "access_token": "tok-1" } })] {
                let (_dir, paths) = scratch();
                let settings = Settings::default();
                let body = beside.to_string();
                let at = homes(&paths, harness)[0].join("auth.json");
                let shared = shared(&paths, harness);
                apply(&paths, &settings, &grant(harness, 1, "tok-1")).unwrap();
                apply(&paths, &settings, &taken_back(harness)).unwrap();
                // The shared home's.
                std::fs::write(&shared, &body).unwrap();
                take_turn(&paths, &settings, harness, Some(&on_account())).unwrap();
                assert_eq!(apply(&paths, &settings, &taken_back(harness)), Ok(false));
                assert_eq!(is_hubs_left(&paths, harness, &paths.harness_home(harness).unwrap(), &shared, &body, &Held::default()), Ok(false));
                apply(&paths, &settings, &grant(harness, 2, "tok-2")).unwrap();
                // A copy, by a sweep of what was granted.
                write_copy(&at, &body);
                assert!(!Copied::Codex.is_persons_own(&body, &BTreeSet::from([digest_of("tok-1")])));
                assert_eq!(apply(&paths, &settings, &taken_back(harness)), Ok(true));
                assert!(!there(&at), "{harness}: {body}");
                assert_eq!(std::fs::read_to_string(&shared).unwrap(), body, "{harness}: put back");
                // And by a run that finds it.
                std::fs::remove_file(&shared).unwrap();
                write_copy(&at, &body);
                assert!(is_taken_back(&paths, harness, &body));
                assert_eq!(adopt(&paths, harness, &at), Ok(false));
                assert!(!there(&at) && !there(&shared), "{harness}: {body}");
            }
        }
    }

    /// Muse Code's clean config roots hold a copy of its key: a take-back
    /// takes the hub's from each, and leaves a sign-in going on in one; a
    /// sleep takes every one. Its own root, a link, and any other folder
    /// beside them are never gone into.
    #[test]
    fn a_copy_in_a_clean_config_root_goes_as_any_other() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let xdg = paths.harness_home("muse").unwrap().join("xdg");
        let made = |root: &Path, body: &str| {
            std::fs::create_dir_all(root.join("muse")).unwrap();
            std::fs::write(root.join("muse/auth.json"), body).unwrap();
            root.join("muse/auth.json")
        };
        apply(&paths, &settings, &grant("muse", 1, "tok-1")).unwrap();
        let look = made(&xdg.join(".config-clean-look"), &hubs("muse", "tok-1"));
        let half = look.with_file_name("auth.json.k3x9.tmp");
        std::fs::write(&half, "half").unwrap();
        let sign_in = made(&xdg.join(".config-clean-sign-in"), &persons("muse"));
        let other = made(&xdg.join("other"), &hubs("muse", "tok-1"));
        let outside = made(&paths.data.join("outside"), &hubs("muse", "tok-1"));
        #[cfg(unix)]
        std::os::unix::fs::symlink(paths.data.join("outside"), xdg.join(".config-clean-link")).unwrap();
        assert_eq!(apply(&paths, &settings, &taken_back("muse")), Ok(true));
        assert!(!there(&look) && !there(&half), "the hub's");
        assert!(there(&sign_in), "the person's, being made");
        // Its shared sign-in, no copy, is what the grant wrote over: the
        // person's here.
        std::fs::write(shared(&paths, "muse"), persons("muse")).unwrap();
        fence_sandbox_sleep(&paths, &settings).outcome.unwrap();
        begin_session(&paths);
        assert!(!there(&sign_in), "every one, as the sandbox sleeps");
        assert!(there(&shared(&paths, "muse")) && there(&other) && there(&outside));
    }

    /// A sign-in put back is as old as it was: one the person made since,
    /// kept in another home, is the newer, and is kept over it.
    #[test]
    fn a_sign_in_put_back_never_beats_a_newer_one() {
        for harness in HARNESSES {
            let (_dir, paths) = scratch();
            let settings = Settings::default();
            let at = homes(&paths, harness)[0].join("auth.json");
            let shared = shared(&paths, harness);
            let made = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
            std::fs::create_dir_all(shared.parent().unwrap()).unwrap();
            std::fs::write(&shared, persons(harness)).unwrap();
            crate::test_files::set_file_modified(&shared, made);
            apply(&paths, &settings, &grant(harness, 1, "tok-1")).unwrap();
            apply(&paths, &settings, &grant(harness, 2, "tok-2")).unwrap();
            let newer = persons(harness).replace("-own", "-newer");
            write_copy(&at, &newer);
            crate::test_files::set_file_modified(&at, made + Duration::from_secs(60));
            assert_eq!(apply(&paths, &settings, &taken_back(harness)), Ok(true));
            assert_eq!(std::fs::read_to_string(&shared).unwrap(), persons(harness));
            assert_eq!(std::fs::metadata(&shared).unwrap().modified().unwrap(), made, "{harness}: as old as it was");
            assert_eq!(adopt(&paths, harness, &at), Ok(true), "{harness}: the newer is kept");
            assert_eq!(std::fs::read_to_string(&shared).unwrap(), newer);
        }
        // An earlier node's note says no time, and one that is no time none.
        assert_eq!(serde_json::from_str::<Kept>(r#"{"kept":"file","body":"x"}"#).unwrap(), Kept::File { body: Some("x".into()), modified: None, unverified: false });
        assert_eq!(serde_json::to_string(&Kept::File { body: None, modified: None, unverified: false }).unwrap(), r#"{"kept":"file","body":null}"#);
        assert_eq!(FileTime { secs: u64::MAX, nanos: u32::MAX }.time(), None);
    }

    /// Links left of a sign-in taken back are all a later try looks for: the
    /// file put back is never written again, nor taken away.
    #[test]
    fn a_retry_for_links_never_touches_the_persons_newer_sign_in() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let at = shared(&paths, "codex");
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, persons("codex")).unwrap();
        let left = Held { links_left: BTreeSet::from([at.to_string_lossy().into_owned()]), ..Held::default() };
        for by_turn in [true, false] {
            write_private(&paths, &grants_dir(&paths), &held_path(&paths, "codex").unwrap(), &serde_json::to_string(&left).unwrap()).unwrap();
            assert!(!holds_non_renewable_grant(&paths, "codex"), "no grant is held");
            if by_turn {
                take_turn(&paths, &settings, "codex", Some(&TurnAuth::Account { grant: None })).unwrap();
            } else {
                assert_eq!(apply(&paths, &settings, &taken_back("codex")), Ok(true));
            }
            assert_eq!(std::fs::read_to_string(&at).unwrap(), persons("codex"));
            assert_eq!(read_held(&paths, "codex"), Ok(None));
        }
    }

    /// `at` held open by another program that lets no one take it away.
    #[cfg(windows)]
    fn held_open(at: &Path) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        /// Of winnt.h: `FILE_SHARE_READ | FILE_SHARE_WRITE`.
        const FILE_SHARE_READ_WRITE: u32 = 0x3;
        std::fs::File::options().read(true).share_mode(FILE_SHARE_READ_WRITE).open(at).unwrap()
    }

    /// A copy another program has open fails the take-back, noted; once it
    /// is let go, the next try takes it away.
    #[cfg(windows)]
    #[test]
    fn a_copy_held_open_is_taken_away_once_let_go() {
        for harness in HARNESSES {
            let (_dir, paths) = scratch();
            let settings = Settings::default();
            let at = homes(&paths, harness)[0].join("auth.json");
            apply(&paths, &settings, &grant(harness, 1, "tok-1")).unwrap();
            write_copy(&at, &hubs(harness, "tok-1"));
            let open = held_open(&at);
            assert!(apply(&paths, &settings, &taken_back(harness)).unwrap_err().contains("auth.json"));
            assert!(read_held(&paths, harness).unwrap().unwrap().unswept && copies_left(&paths, harness), "{harness}");
            drop(open);
            assert_eq!(apply(&paths, &settings, &taken_back(harness)), Ok(true));
            assert!(!there(&at) && !copies_left(&paths, harness) && read_held(&paths, harness) == Ok(None));
        }
    }

    /// An old link another program has open is all that is left to do: the
    /// person signs in meanwhile, and no try writes over that.
    #[cfg(windows)]
    #[test]
    fn a_link_held_open_never_costs_the_persons_new_sign_in() {
        let (_dir, paths) = scratch();
        let settings = Settings::default();
        let at = homes(&paths, "codex")[0].join("auth.json");
        let shared = shared(&paths, "codex");
        apply(&paths, &settings, &grant("codex", 1, "tok-1")).unwrap();
        assert!(crate::settings::mode_links::link_file(&at, &shared).unwrap());
        // Replaced behind the node's back: the link is of the file before.
        std::fs::write(shared.with_extension("new"), hubs("codex", "tok-1")).unwrap();
        std::fs::rename(shared.with_extension("new"), &shared).unwrap();
        let open = held_open(&at);
        apply(&paths, &settings, &taken_back("codex")).unwrap_err();
        let held = read_held(&paths, "codex").unwrap().unwrap();
        assert!(held.kept.is_empty() && held.account.is_empty() && held.links_left.len() == 1, "{held:?}");
        assert!(!there(&shared), "put back: there was none");
        std::fs::write(&shared, persons("codex")).unwrap();
        apply(&paths, &settings, &taken_back("codex")).unwrap_err();
        assert_eq!(std::fs::read_to_string(&shared).unwrap(), persons("codex"));
        drop(open);
        assert_eq!(apply(&paths, &settings, &taken_back("codex")), Ok(true));
        assert_eq!(std::fs::read_to_string(&shared).unwrap(), persons("codex"));
        assert!(same_file(&at, &shared), "linked to the one there is");
        assert_eq!(read_held(&paths, "codex"), Ok(None));
    }
}
