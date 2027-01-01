//! Sandbox plugins that stay running (`docs/pill-sandbox-plugin-spec.md`,
//! v1.7 `capabilities.daemon`).
//!
//! A plugin is run once per command ([`crate::sandboxes::call_env`]). One
//! that says it takes a daemon is started once instead, as
//! `pill-sandbox-<name> daemon`, and asked over its stdin, a JSON line per
//! request, many at once, so the connections it holds to its provider are
//! made once.
//!
//! - **One per provider**, by its id, its program and the secret it is given
//!   ([`Key`]): a changed secret or program ends the old one, once what it was
//!   asked is answered, and starts another. A program upgraded in place is
//!   seen by its file ([`Stamp`]). One nobody asks anything is let go.
//! - **Held to what a command is.** It is given the same environment, in a
//!   process group of its own, killed with it. Every answer is read as a
//!   command's output is ([`crate::sandboxes::read_answer`]): any secret it
//!   was given is redacted, and an answer that held one is dropped.
//! - **Never what a provider hangs on.** One that does not start, or keeps
//!   ending, is passed over for a while (longer each time), and its commands
//!   are run one by one as a v1 plugin's are. What was asked of one that ended
//!   before it answered is run so too, but for what may not be done twice
//!   ([`may_ask_again`]).
//! - **Nothing asked is left behind.** What its caller lets go of, or that
//!   runs out of time, is cancelled there, and a daemon that leaves that
//!   unanswered is asked whether it answers at all ([`settle`]). A sandbox
//!   made for a `create` cancelled so is destroyed ([`destroy_made`]).
//!   One let go of before it was written is never written, and a daemon that
//!   reads nothing of what waits for it is ended ([`write_line`]): what it
//!   never got is run as commands.
//!
//! What a call says is the same either way ([`call`]), so nothing that reads
//! a plugin's answer knows which it was. A heavy job is given its provider's
//! program and secret alone (`crate::sandboxes::JobRun`), so the daemon is
//! found by those ([`ROUTES`]).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{json, Map, Value};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};

use crate::sandboxes::{self, BulkUploadLimiter, Called, Described, Group, TarUpload, OUTPUT_MOST, TIMEOUT_VAR, TTL_VAR};

/// The longest line either side writes, its line break left out: 4 MiB of
/// stdout and of stderr in base64, with room to spare. The same number as
/// `pill_sandbox_sdk::DAEMON_MAX_LINE_BYTES` and the spec's, held to it by a
/// test on each side: the hub does not depend on the SDK.
pub(crate) const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;
/// The most bytes of requests that wait to be written to a daemon that is
/// slow to read them: past it, the next is run as a command instead.
const QUEUED_MOST: usize = 4 * MAX_LINE_BYTES;
/// How long after each try to destroy a sandbox nobody waits for the next
/// comes: tried once more than there are waits.
const DESTROY_AGAIN: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(5)];
/// How long a daemon whose stdout ended may take to exit by itself.
const EXIT_WITHIN: Duration = Duration::from_millis(500);
/// The longest a daemon that keeps failing is passed over for.
const PASSED_OVER_MOST: Duration = Duration::from_secs(300);
/// The longest a provider's `upload_tar` that keeps hanging is passed over for.
const TAR_PASSED_OVER_MOST: Duration = Duration::from_secs(60 * 60);
/// How much longer than [`Times::tar_least`] an `upload_tar` is given for
/// each MiB before running out of time says that it hangs, not that its
/// archive is large.
const TAR_PER_MIB: Duration = Duration::from_secs(1);
/// The most of one line of a daemon's stderr read, of it logged, and how many
/// lines are logged a minute.
const STDERR_LINE_MOST: usize = 16 * 1024;
const STDERR_SHOWN_MOST: usize = 400;
const STDERR_LINES_A_MINUTE: u32 = 20;
/// How long after a `resume` was answered what a daemon says on its stderr
/// may be of it still: the two come by ways of their own.
const SAID_LATE: Duration = Duration::from_secs(2);

/// How long each thing a daemon does may take.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Times {
    /// From its start to its `ready` line.
    pub ready: Duration,
    /// From a request's cancel to its answer.
    pub grace: Duration,
    /// How long one that left a cancel unanswered has to answer a `ping`.
    pub ping: Duration,
    /// How long one that failed is passed over at first, doubled each time.
    pub pass_over: Duration,
    /// How long one must have run for its end not to count as failing again.
    pub steady: Duration,
    /// How long one nobody asks anything is kept.
    pub idle: Duration,
    /// How long a request let go of may take to be answered all the same,
    /// before it is forgotten. A `create` has its own time where that is more.
    pub settle: Duration,
    /// How long one may read nothing at all of a line written to it.
    pub unread: Duration,
    /// The least an `upload_tar` is given for its running out of time to say
    /// that it hangs.
    pub tar_least: Duration,
    /// How long a provider whose `upload_tar` hung is sent no archive at
    /// first, doubled each time.
    pub tar_pass_over: Duration,
}

impl Default for Times {
    fn default() -> Times {
        Times { ready: Duration::from_secs(5), grace: Duration::from_secs(3), ping: Duration::from_secs(10), pass_over: Duration::from_secs(5), steady: Duration::from_secs(60), idle: Duration::from_secs(10 * 60), settle: Duration::from_secs(60), unread: Duration::from_secs(10), tar_least: Duration::from_secs(30), tar_pass_over: Duration::from_secs(5 * 60) }
    }
}

/// What a provider's plugin said it takes of v1.7.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Takes {
    pub daemon: bool,
    pub upload_tar: bool,
}

impl Takes {
    pub(crate) fn of(described: &Described) -> Takes {
        Takes { daemon: described.daemon, upload_tar: described.upload_tar }
    }
}

fn held<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whose daemon one is: its provider, its program, and what of a secret it
/// is given, as a hash.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    provider: String,
    program: PathBuf,
    secrets: [u8; 32],
}

impl Key {
    fn of(provider: &str, program: &Path, secrets: &[(String, String)]) -> Key {
        use sha2::Digest;
        let mut digest = sha2::Sha256::new();
        for part in secrets.iter().flat_map(|(name, value)| [name, value]) {
            digest.update((part.len() as u64).to_le_bytes());
            digest.update(part.as_bytes());
        }
        Key { provider: provider.to_owned(), program: program.to_path_buf(), secrets: digest.finalize().into() }
    }
}

/// A program's file as it was when a daemon was started from it, or when it
/// said what it cannot do: another is a plugin upgraded in place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stamp(Option<(u64, Option<SystemTime>)>);

impl Stamp {
    pub fn of(program: &Path) -> Stamp {
        Stamp(std::fs::metadata(program).ok().map(|meta| (meta.len(), meta.modified().ok())))
    }
}

/// How a provider's plugin is asked now ([`DaemonPool::note`]), by whose it
/// is, for every [`DaemonPool`] of this process: a job knows its provider's
/// program and secret, never the pool. One given an older secret than its
/// provider has now finds none, and runs its commands one by one.
static ROUTES: LazyLock<Mutex<HashMap<Key, Route>>> = LazyLock::new(Mutex::default);

struct Route {
    pool: Weak<DaemonPool>,
    takes: Takes,
}

/// The daemons of one [`crate::sandboxes::Sandboxes`], ended with it.
#[derive(Default)]
pub(crate) struct DaemonPool {
    each: Mutex<HashMap<Key, Arc<Keeper>>>,
    /// The providers removed ([`DaemonPool::leave`]), read and written under
    /// [`ROUTES`]' lock.
    left: Mutex<HashSet<String>>,
    /// The providers whose `upload_tar` hung, and none came whole since.
    hung: Mutex<HashMap<Key, Hung>>,
    times: Times,
    /// Its hub's bound on bulk uploads, for the jobs of its providers
    /// ([`bulk_uploads`]); none but a hub's own pool has one.
    bulk: Option<Arc<BulkUploadLimiter>>,
}

/// A provider's `upload_tar` that ran out of its time: what would be sent so
/// is sent over `exec` meanwhile, never waiting that long again in each new
/// sandbox.
struct Hung {
    /// How often in a row.
    times: u32,
    /// When that was last counted: calls under way together count once.
    counted: Instant,
    /// None is asked before then.
    again_at: Instant,
    /// The program that hung: another in its place is asked at once.
    of: Stamp,
}

impl DaemonPool {
    /// As that of a hub whose bulk uploads `bulk` bounds.
    pub(crate) fn with_bulk_uploads(mut self, bulk: Arc<BulkUploadLimiter>) -> DaemonPool {
        self.bulk = Some(bulk);
        self
    }

    #[cfg(all(test, target_os = "linux"))] // as the tests that use it
    pub(crate) fn with_times(times: Times) -> DaemonPool {
        DaemonPool { times, ..DaemonPool::default() }
    }

    /// Notes what a provider's plugin takes, and the secret it is given now.
    /// A daemon of the same provider with another program or secret is let
    /// go, as is one of a plugin that says it takes none any more. A provider
    /// removed has none, whatever its plugin takes.
    pub(crate) fn note(self: &Arc<Self>, provider: &str, program: &Path, secrets: &[(String, String)], mut takes: Takes) {
        let key = Key::of(provider, program, secrets);
        let ours = Arc::downgrade(self);
        {
            let mut routes = held(&ROUTES);
            takes.daemon &= !held(&self.left).contains(provider);
            routes.retain(|k, route| route.pool.strong_count() > 0 && (k.provider != provider || *k == key || !route.pool.ptr_eq(&ours)));
            routes.insert(key.clone(), Route { pool: ours, takes });
        }
        // Ended only once the lock is let go.
        let _gone: Vec<Arc<Keeper>> = {
            let mut each = held(&self.each);
            let old: Vec<Key> = each.keys().filter(|k| k.provider == provider && (**k != key || !takes.daemon)).cloned().collect();
            old.iter().filter_map(|k| each.remove(k)).collect()
        };
        held(&self.hung).retain(|k, _| k.provider != provider || *k == key);
    }

    /// Lets go of a provider's daemon, and of the secret it was given: that is
    /// kept no more. What it was asked is answered first.
    pub(crate) fn forget(self: &Arc<Self>, provider: &str) {
        self.let_go(provider, false);
    }

    /// [`DaemonPool::forget`], of a provider that is removed: no other daemon
    /// is started for it, whatever is still asked of it.
    pub(crate) fn leave(self: &Arc<Self>, provider: &str) {
        self.let_go(provider, true);
    }

    fn let_go(self: &Arc<Self>, provider: &str, for_good: bool) {
        let ours = Arc::downgrade(self);
        {
            let mut routes = held(&ROUTES);
            if for_good {
                held(&self.left).insert(provider.to_owned());
            }
            routes.retain(|k, route| k.provider != provider || !route.pool.ptr_eq(&ours));
        }
        // Ended only once the lock is let go.
        let _gone: Vec<Arc<Keeper>> = {
            let mut each = held(&self.each);
            let old: Vec<Key> = each.keys().filter(|k| k.provider == provider).cloned().collect();
            old.iter().filter_map(|k| each.remove(k)).collect()
        };
        held(&self.hung).retain(|k, _| k.provider != provider);
    }

    /// Whether a provider's `upload_tar` is passed over now, having hung.
    fn tar_passed_over(&self, key: &Key) -> bool {
        held(&self.hung).get(key).is_some_and(|hung| Instant::now() < hung.again_at && hung.of == Stamp::of(&key.program))
    }

    fn keeper(&self, key: Key) -> Arc<Keeper> {
        held(&self.each).entry(key).or_insert_with(|| Arc::new(Keeper { times: self.times, now: tokio::sync::Mutex::default() })).clone()
    }
}

/// What a provider's plugin takes, as last noted ([`DaemonPool::note`]):
/// nothing of v1.7 where nothing was. No archive while its `upload_tar` is
/// passed over, having hung ([`TarCall`]).
pub(crate) fn takes(provider: &str, program: &Path, secrets: &[(String, String)]) -> Takes {
    let key = Key::of(provider, program, secrets);
    let Some((pool, mut takes)) = route_of(&key) else { return Takes::default() };
    takes.upload_tar &= !pool.tar_passed_over(&key);
    takes
}

/// The bound on the bulk uploads of the hub a provider's plugin was last
/// noted by ([`DaemonPool::note`]), whether it keeps a daemon or not: a job
/// knows its provider's program and secret, never its hub. By another secret
/// where that one was replaced since, as the job goes on with the one it
/// began with. None where none noted it, or it was let go of.
pub(crate) fn bulk_uploads(provider: &str, program: &Path, secrets: &[(String, String)]) -> Option<Arc<BulkUploadLimiter>> {
    let pool = match route_of(&Key::of(provider, program, secrets)) {
        Some((pool, _)) => pool,
        None => held(&ROUTES).iter().filter(|(k, _)| k.provider == provider && k.program == program).find_map(|(_, route)| route.pool.upgrade())?,
    };
    pool.bulk.clone()
}

/// Whose daemons a provider's are, and what its plugin takes, as last noted.
fn route_of(key: &Key) -> Option<(Arc<DaemonPool>, Takes)> {
    held(&ROUTES).get(key).and_then(|route| Some((route.pool.upgrade()?, route.takes)))
}

/// One `upload_tar` under way: whether it hung is noted for its provider's
/// next ([`DaemonPool::hung`]), as it ends or is let go of.
struct TarCall {
    pool: Weak<DaemonPool>,
    key: Key,
    began: Instant,
    within: Duration,
    /// The least it had to be given for its running out of time to count.
    least: Duration,
    /// Until when it has the provider's others wait on it, where it is the
    /// one that asks whether a hung `upload_tar` works again.
    asks_until: Option<Instant>,
    /// Whether it unpacked its archive.
    done: bool,
}

impl TarCall {
    /// None where its plugin takes no archive now ([`takes`]): nothing is to
    /// be sent. That is asked, and the one that asks a hung one again told
    /// apart, under one lock: of any that come together as a pause ends, one
    /// alone is sent.
    fn begin(provider: &str, program: &Path, secrets: &[(String, String)], archive: &Path, within: Duration) -> Option<TarCall> {
        let key = Key::of(provider, program, secrets);
        let (pool, _) = route_of(&key).filter(|(_, takes)| takes.upload_tar)?;
        let mib = std::fs::metadata(archive).map_or(0, |meta| u32::try_from(meta.len().div_ceil(1024 * 1024)).unwrap_or(u32::MAX));
        let least = pool.times.tar_least.saturating_add(TAR_PER_MIB.saturating_mul(mib));
        let of = Stamp::of(&key.program);
        let mut asks_until = None;
        let mut hung = held(&pool.hung);
        // Read under the lock: one that waited for it sees what is so now.
        let began = Instant::now();
        if let Some(hung) = hung.get_mut(&key).filter(|hung| hung.of == of) {
            if began < hung.again_at {
                return None;
            }
            // The one that asks whether it works again: no other waits on it.
            hung.again_at = began + within;
            asks_until = Some(hung.again_at);
        }
        drop(hung);
        Some(TarCall { pool: Arc::downgrade(&pool), key, began, within, least, asks_until, done: false })
    }
}

impl Drop for TarCall {
    fn drop(&mut self) {
        let Some(pool) = self.pool.upgrade() else { return };
        let key = &self.key;
        let mut hung = held(&pool.hung);
        if self.done {
            hung.remove(key);
            return;
        }
        // A plugin told its time answers a little before it is up: nearly all
        // of it spent is all of it.
        let now = Instant::now();
        if self.within < self.least || now.duration_since(self.began) < self.within.mul_f64(0.9) {
            // It says nothing, so the next asks in its place; not before a
            // pause another's hanging began meanwhile is over.
            if let Some(hung) = hung.get_mut(key).filter(|hung| Some(hung.again_at) == self.asks_until) {
                hung.again_at = now;
            }
            return;
        }
        let of = Stamp::of(&key.program);
        let times = match hung.get(key).filter(|hung| hung.of == of) {
            Some(before) if before.counted > self.began => before.times,
            Some(before) => before.times.saturating_add(1),
            None => 1,
        };
        let wait = pool.times.tar_pass_over.saturating_mul(1u32 << (times - 1).min(16)).min(TAR_PASSED_OVER_MOST);
        eprintln!("pill-hub: {} upload-tar spent all {} s it had: what would be sent so is sent over exec for {} s", key.program.display(), self.within.as_secs(), wait.as_secs());
        hung.insert(key.clone(), Hung { times, counted: now, again_at: now + wait, of });
    }
}

/// The keeper of a provider's daemon, where its plugin takes one.
fn keeper_of(provider: &str, program: &Path, secrets: &[(String, String)]) -> Option<Arc<Keeper>> {
    let key = Key::of(provider, program, secrets);
    // Under the one lock, so none is kept once its provider was let go of.
    let routes = held(&ROUTES);
    let pool = routes.get(&key).filter(|route| route.takes.daemon)?.pool.upgrade()?;
    let keeper = pool.keeper(key);
    drop(routes);
    Some(keeper)
}

/// Keeps one provider's daemon: starts it when it is first asked something,
/// again when it ended, and not at all for a while when it keeps failing.
struct Keeper {
    times: Times,
    now: tokio::sync::Mutex<Kept>,
}

#[derive(Default)]
struct Kept {
    daemon: Option<Arc<Daemon>>,
    /// How often in a row it did not start, or ended soon after.
    failed: u32,
    /// Not started before then.
    again_at: Option<Instant>,
    /// The program those failures are of: another in its place starts anew.
    of: Option<Stamp>,
}

impl Kept {
    /// Counts a failure: passed over from now, longer each time.
    fn pass_over(&mut self, times: &Times) {
        self.failed = self.failed.saturating_add(1);
        let wait = times.pass_over.saturating_mul(1u32 << (self.failed - 1).min(16)).min(PASSED_OVER_MOST);
        self.again_at = Some(Instant::now() + wait);
    }
}

impl Keeper {
    /// Its daemon, started now if there is none; none while it is passed
    /// over. Whoever asks while it starts waits for the same one.
    async fn daemon(self: &Arc<Self>, program: &Path, secrets: &[(String, String)]) -> Option<Arc<Daemon>> {
        let mut now = self.now.lock().await;
        let stamp = Stamp::of(program);
        if let Some(daemon) = now.daemon.take() {
            let ended = daemon.asked.ended();
            if ended.is_none() && daemon.stamp == stamp {
                now.daemon = Some(daemon.clone());
                return Some(daemon);
            }
            if let Some(why) = ended {
                eprintln!("pill-hub: {}'s daemon {why}", program.display());
                if daemon.born.elapsed() >= self.times.steady {
                    now.failed = 0;
                }
                // The first time, another is started at once.
                if now.failed == 0 {
                    now.failed = 1;
                } else {
                    now.pass_over(&self.times);
                }
            }
        }
        // Upgraded, it is not passed over for what the one before it did.
        if now.of.as_ref() != Some(&stamp) {
            (now.failed, now.again_at, now.of) = (0, None, Some(stamp));
        }
        if now.again_at.is_some_and(|at| Instant::now() < at) {
            return None;
        }
        match Daemon::start(program, secrets, self.times).await {
            Ok(daemon) => {
                now.again_at = None;
                now.daemon = Some(daemon.clone());
                tokio::spawn(let_go_idle(Arc::downgrade(self), Arc::downgrade(&daemon), self.times.idle));
                Some(daemon)
            }
            Err(why) => {
                now.pass_over(&self.times);
                eprintln!("pill-hub: {}'s daemon {why}; its commands are run one by one meanwhile", program.display());
                None
            }
        }
    }

    /// As [`Keeper::daemon`], waited for `within` at most: past that there is
    /// none for whoever asks, and it goes on starting for the next to.
    async fn daemon_within(self: &Arc<Self>, program: &Path, secrets: &[(String, String)], within: Duration) -> Option<Arc<Daemon>> {
        let (keeper, program, secrets) = (self.clone(), program.to_path_buf(), secrets.to_vec());
        let starting = tokio::spawn(async move { keeper.daemon(&program, &secrets).await });
        tokio::time::timeout(within, starting).await.ok()?.ok()?
    }
}

/// Lets go of a daemon nobody asked anything for `idle` (its provider was
/// removed, say): it is started again when it is.
async fn let_go_idle(keeper: Weak<Keeper>, daemon: Weak<Daemon>, idle: Duration) {
    loop {
        tokio::time::sleep(idle / 4).await;
        let Some(keeper) = keeper.upgrade() else { return };
        let mut now = keeper.now.lock().await;
        let Some(kept) = now.daemon.as_ref().filter(|kept| std::ptr::eq(Arc::as_ptr(kept), daemon.as_ptr())) else { return };
        // Held by its keeper alone: nothing asked of it is under way.
        if Arc::strong_count(kept) == 1 && held(&kept.used).elapsed() >= idle {
            // It ran well: what ended before it is no failure in a row.
            if kept.born.elapsed() >= keeper.times.steady {
                now.failed = 0;
            }
            now.daemon = None;
            return;
        }
    }
}

/// A task ended as this is dropped.
struct Task(tokio::task::JoinHandle<()>);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// One answer, and whether it held a secret (redacted from it).
struct Frame {
    said: Value,
    leaked: bool,
}

/// Why a request came to no answer.
#[derive(Debug, PartialEq, Eq)]
enum Missed {
    /// It was never given to the daemon, whole: nothing was done of it.
    Unsent,
    /// The daemon ended first: it may have been done, or not.
    Lost,
    TimedOut,
}

/// A request that waits for its answer.
struct Waiting {
    method: &'static str,
    /// Whether any of it may have reached the daemon.
    sent: bool,
    tell: oneshot::Sender<Result<Frame, Missed>>,
}

/// A line on its way to a daemon's stdin: a request's, or a `cancel`.
struct Outgoing {
    id: Option<u64>,
    line: Vec<u8>,
}

/// What a daemon was asked and has not answered, each to be told once.
#[derive(Default)]
struct Asked {
    now: Mutex<AskedNow>,
}

#[derive(Default)]
struct AskedNow {
    each: HashMap<u64, Waiting>,
    /// The id given last.
    last: u64,
    /// The bytes that wait to be written.
    queued: usize,
    /// Why the daemon is asked nothing any more.
    ended: Option<String>,
    /// The sandboxes it was asked to `resume`, by the request's id, and when
    /// each was answered ([`Asked::resumes`]).
    resumes: Vec<(u64, String, Option<Instant>)>,
}

impl AskedNow {
    /// Lets go of each `resume` over for long enough to say no more of.
    fn forget_resumes(&mut self) {
        let each = &self.each;
        self.resumes.retain(|(id, _, answered)| answered.map_or(each.contains_key(id), |at| at.elapsed() < SAID_LATE));
    }
}

impl Asked {
    fn ended(&self) -> Option<String> {
        held(&self.now).ended.clone()
    }

    /// The sandboxes it is asked to `resume` now, or was a moment ago: a line
    /// of its stderr names no request, and a plugin warns there of one it
    /// could not keep running longer ([`crate::sandboxes::Sandboxes::renew`]).
    fn resumes(&self) -> Vec<String> {
        let mut now = held(&self.now);
        now.forget_resumes();
        let mut each: Vec<String> = now.resumes.iter().map(|(_, sandbox, _)| sandbox.clone()).collect();
        each.sort();
        each.dedup();
        each
    }

    /// Lets go of a request that waits to be written still: it never is, and
    /// whoever waits for it is told so. Whether it did.
    fn unsend(&self, id: u64) -> bool {
        let mut now = held(&self.now);
        if now.each.get(&id).is_none_or(|waiting| waiting.sent) {
            return false;
        }
        if let Some(waiting) = now.each.remove(&id) {
            let _ = waiting.tell.send(Err(Missed::Unsent));
        }
        true
    }

    /// Nothing more is asked of it; what it wrote already is still heard.
    fn close(&self, why: &str) {
        held(&self.now).ended.get_or_insert_with(|| why.to_owned());
    }

    /// The daemon ended: whoever waits is told, and whether it was given
    /// what they asked.
    fn end(&self, why: &str) {
        self.close(why);
        let left = std::mem::take(&mut held(&self.now).each);
        for waiting in left.into_values() {
            let _ = waiting.tell.send(Err(if waiting.sent { Missed::Lost } else { Missed::Unsent }));
        }
    }

    /// It ended by itself, with `code`: that says more than how it was seen.
    fn exited(&self, code: i32) {
        held(&self.now).ended = Some(format!("exited {code}"));
    }

    /// Whether a line may be written, and from now on may have been read. Not
    /// a request let go of meanwhile ([`Asked::unsend`]). Never once the daemon ended: what waits is told it was not sent, and
    /// is run another way, so it is not to reach one that runs on a moment.
    fn sending(&self, id: Option<u64>) -> bool {
        let mut now = held(&self.now);
        if now.ended.is_some() {
            return false;
        }
        match id {
            None => true,
            Some(id) => now.each.get_mut(&id).map(|waiting| waiting.sent = true).is_some(),
        }
    }

    /// A line was written, or (`whole` false) could not be to its end: a
    /// request cut short is none.
    fn wrote(&self, out: &Outgoing, whole: bool) {
        let mut now = held(&self.now);
        now.queued = now.queued.saturating_sub(out.line.len());
        if let Some(waiting) = out.id.filter(|_| !whole).and_then(|id| now.each.get_mut(&id)) {
            waiting.sent = false;
        }
    }

    /// Reads a line of its stdout. Only a request's one answer is anything:
    /// an answer to none (or a second one), a frame that ends nothing (the
    /// `stream` frames kept for later versions) and a line that is no frame
    /// are passed over.
    fn hear(&self, line: &[u8], hidden: &[&str]) {
        let text = String::from_utf8_lossy(line);
        let Ok(mut said) = serde_json::from_str::<Value>(&text) else { return };
        let (Some(id), Some(ok)) = (said["id"].as_u64(), said["ok"].as_bool()) else { return };
        let Some(Waiting { method, tell, .. }) = ({
            let mut now = held(&self.now);
            now.resumes.iter_mut().filter(|(of, ..)| *of == id).for_each(|(_, _, answered)| *answered = Some(Instant::now()));
            now.each.remove(&id)
        }) else {
            return;
        };
        // What a command printed is looked through once it is decoded
        // ([`as_called`]): its base64 may hold a short secret's letters by
        // chance, and cut there it could not be decoded.
        let printed: Vec<(&str, Value)> = match said.get_mut("result").and_then(Value::as_object_mut) {
            Some(result) if ok && method == "exec" => PRINTED.iter().filter_map(|field| Some((*field, result.remove(*field)?))).collect(),
            _ => Vec::new(),
        };
        let text = if printed.is_empty() { text } else { said.to_string().into() };
        // Written plainly, or another way in JSON (`\u…`).
        let leaked = hidden.iter().any(|s| text.contains(s)) | sandboxes::scrub(&mut said, hidden);
        for (field, value) in printed {
            said["result"][field] = value;
        }
        let _ = tell.send(Ok(Frame { said, leaked }));
    }
}

/// What a command printed, in an `exec`'s answer.
const PRINTED: [&str; 2] = ["stdout_b64", "stderr_b64"];

/// A line of a daemon's stdout.
enum Line {
    Whole(Vec<u8>),
    /// Longer than [`MAX_LINE_BYTES`].
    TooLong,
    /// Its stdout ended; a line it cut short is none.
    End,
}

async fn next_line<R: AsyncBufRead + Unpin>(from: &mut R, most: usize) -> Line {
    let mut line = Vec::new();
    loop {
        let got = match from.fill_buf().await {
            Ok(got) if !got.is_empty() => got,
            _ => return Line::End,
        };
        let end = got.iter().position(|b| *b == b'\n');
        let part = &got[..end.unwrap_or(got.len())];
        if line.len() + part.len() > most {
            return Line::TooLong;
        }
        line.extend_from_slice(part);
        let read = part.len() + usize::from(end.is_some());
        from.consume(read);
        if end.is_some() {
            return Line::Whole(line);
        }
    }
}

/// Why a line could not be written ([`write_line`]).
#[derive(Debug, PartialEq, Eq)]
struct Unwritten {
    /// As [`Asked::end`] says it.
    why: &'static str,
    /// Whether all of it was taken all the same, so it may be read.
    whole: bool,
}

/// Writes `line` whole. Why not: nobody reads it any more, or `most` passed
/// with nothing more of it read, what was taken to be written included.
async fn write_line(to: &mut (impl AsyncWrite + Unpin), line: &[u8], most: Duration) -> Result<(), Unwritten> {
    const CLOSED: &str = "closed its stdin";
    const UNREAD: &str = "reads nothing any more";
    let mut rest = line;
    while !rest.is_empty() {
        match tokio::time::timeout(most, to.write(rest)).await {
            Ok(Ok(wrote)) if wrote > 0 => rest = &rest[wrote..],
            Ok(_) => return Err(Unwritten { why: CLOSED, whole: false }),
            Err(_) => return Err(Unwritten { why: UNREAD, whole: false }),
        }
    }
    match tokio::time::timeout(most, to.flush()).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(_)) => Err(Unwritten { why: CLOSED, whole: true }),
        Err(_) => Err(Unwritten { why: UNREAD, whole: true }),
    }
}

/// Has `say` log what a daemon says on its stderr, no secret in it, and keeps
/// its last line in `last`. It belongs to no request, so none is dropped for
/// it; one that may be of a `resume` names its sandbox ([`Asked::resumes`]).
async fn hear_stderr(from: impl AsyncRead + Unpin, shown: String, hidden: Vec<String>, last: Arc<Mutex<String>>, asked: Arc<Asked>, say: impl Fn(String)) {
    // A secret of many lines comes a line at a time here.
    let mut hidden = hidden;
    let parts: Vec<String> = hidden.iter().filter(|s| s.contains('\n')).flat_map(|s| s.lines()).map(str::trim).filter(|l| l.len() >= 8).map(str::to_owned).collect();
    hidden.extend(parts);
    let hidden = sandboxes::looked_for(&hidden);
    let mut from = BufReader::new(from);
    let (mut line, mut since, mut said) = (Vec::new(), Instant::now(), 0u32);
    loop {
        let (read, whole) = match from.fill_buf().await {
            Ok(got) if !got.is_empty() => {
                let end = got.iter().position(|b| *b == b'\n');
                let part = &got[..end.unwrap_or(got.len())];
                let room = STDERR_LINE_MOST.saturating_sub(line.len());
                line.extend_from_slice(&part[..part.len().min(room)]);
                (part.len() + usize::from(end.is_some()), end.is_some())
            }
            _ => (0, true),
        };
        from.consume(read);
        if whole {
            let text = sandboxes::redact_token(&sandboxes::redact(&String::from_utf8_lossy(&line), &hidden));
            line.clear();
            let text: String = pill_proto::places::escape_unseen_line(text.trim()).chars().take(STDERR_SHOWN_MOST).collect();
            if !text.is_empty() {
                if since.elapsed() >= Duration::from_secs(60) {
                    (since, said) = (Instant::now(), 0);
                }
                said = said.saturating_add(1);
                if said <= STDERR_LINES_A_MINUTE {
                    let of = match asked.resumes() {
                        none if none.is_empty() => String::new(),
                        some => format!(" (asked to keep running or wake {})", some.join(", ")),
                    };
                    say(format!("pill-hub: {shown}'s daemon{of}: {text}"));
                }
                *held(&last) = text;
            }
        }
        if read == 0 {
            return;
        }
    }
}

/// A plugin that runs, and what it was asked. Its process group is killed
/// as it is dropped: its keeper let it go, and nothing asked is under way.
struct Daemon {
    program: PathBuf,
    secrets: Vec<(String, String)>,
    /// Its lines on their way to its stdin, [`QUEUED_MOST`] bytes of
    /// requests at most.
    to: mpsc::UnboundedSender<Outgoing>,
    asked: Arc<Asked>,
    stamp: Stamp,
    born: Instant,
    /// When it was last asked something, or answered.
    used: Mutex<Instant>,
    times: Times,
    /// Whether it is being asked if it still answers at all.
    pinged: AtomicBool,
    group: Arc<Mutex<Group>>,
    _tasks: [Task; 3],
}

impl Drop for Daemon {
    fn drop(&mut self) {
        held(&self.group).kill();
    }
}

impl Daemon {
    /// Starts a plugin's daemon and waits for its `ready` line. Why it did
    /// not start, no secret in it, otherwise: nothing of it is left running.
    async fn start(program: &Path, secrets: &[(String, String)], times: Times) -> Result<Arc<Daemon>, String> {
        let stamp = Stamp::of(program);
        let (mut child, group) = sandboxes::start_plugin(program, &["daemon"], secrets, &[], true).await?;
        let group = Arc::new(Mutex::new(group));
        let hidden = sandboxes::hidden_values(secrets);
        let (Some(mut stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else { return Err("could not be asked anything".into()) };
        let last = Arc::new(Mutex::new(String::new()));
        let asked = Arc::new(Asked::default());
        let mut erring = Task(tokio::spawn(hear_stderr(stderr, program.display().to_string(), hidden.clone(), last.clone(), asked.clone(), |line| eprintln!("{line}"))));
        let mut stdout = BufReader::with_capacity(64 * 1024, stdout);
        let first = match tokio::time::timeout(times.ready, next_line(&mut stdout, MAX_LINE_BYTES)).await {
            Ok(Line::Whole(line)) => sandboxes::read_answer(&line, b"", Some(0), &sandboxes::looked_for(&hidden)),
            Ok(Line::TooLong) => return Err("printed no `ready` line".into()),
            Ok(Line::End) => {
                let exited = tokio::time::timeout(EXIT_WITHIN, child.wait()).await.ok().and_then(Result::ok).and_then(|status| status.code());
                held(&group).kill();
                let _ = tokio::time::timeout(EXIT_WITHIN, &mut erring.0).await;
                let why = Some(held(&last).clone()).filter(|l| !l.is_empty()).map(|l| format!(": {l}")).unwrap_or_default();
                return Err(format!("ended before it was ready ({}){why}", exited.map_or_else(|| "stopped".to_owned(), |code| format!("exited {code}"))));
            }
            Err(_) => return Err(format!("was not ready within {} s", times.ready.as_secs_f32())),
        };
        if first.leaked {
            return Err("printed its secret".into());
        }
        if first.out["ready"] != true || first.out["api"].as_u64() != Some(1) {
            // One that fails may say why as a command does.
            let why = first.out["error"]["message"].as_str().map(|m| format!(": {}", pill_proto::places::escape_unseen_line(&sandboxes::redact_token(m)))).unwrap_or_default();
            return Err(format!("did not say it is ready for the Pill Sandbox Plugin API 1{why}"));
        }
        if !first.out["protocol"].as_str().is_some_and(speaks) {
            return Err("did not say it speaks protocol 1.7 or later (`\"protocol\": \"1.7\"`)".into());
        }

        let (to, mut lines) = mpsc::unbounded_channel::<Outgoing>();
        let writing = Task(tokio::spawn({
            let (asked, group) = (asked.clone(), group.clone());
            async move {
                while let Some(out) = lines.recv().await {
                    if !asked.sending(out.id) {
                        asked.wrote(&out, false);
                        continue;
                    }
                    let wrote = write_line(&mut stdin, &out.line, times.unread).await;
                    asked.wrote(&out, wrote.as_ref().map_or_else(|cut| cut.whole, |()| true));
                    if let Err(Unwritten { why, .. }) = wrote {
                        // It can be asked nothing any more, whether it runs on
                        // or something it started holds its stdout open.
                        held(&group).kill();
                        asked.end(why);
                        return;
                    }
                }
            }
        }));
        let reading = Task(tokio::spawn({
            let (asked, group) = (asked.clone(), group.clone());
            async move {
                let hidden = sandboxes::looked_for(&hidden);
                let lines = async {
                    loop {
                        match next_line(&mut stdout, MAX_LINE_BYTES).await {
                            Line::Whole(line) => asked.hear(&line, &hidden),
                            Line::TooLong => break true,
                            Line::End => break false,
                        }
                    }
                };
                tokio::pin!(lines);
                let (mut exited, too_long) = tokio::select! {
                    too_long = &mut lines => (None, too_long),
                    status = child.wait() => {
                        // What it wrote before is read still, though not for
                        // long where something it started holds its stdout.
                        asked.close("was stopped");
                        (status.ok(), tokio::time::timeout(sandboxes::AFTER_EXIT, &mut lines).await.unwrap_or(false))
                    }
                };
                if too_long {
                    held(&group).kill();
                    asked.end(&format!("printed a line longer than {} MiB", MAX_LINE_BYTES / (1024 * 1024)));
                }
                // Before it is waited for: nothing is asked of it meanwhile.
                asked.end("closed its stdout");
                if exited.is_none() {
                    exited = tokio::time::timeout(EXIT_WITHIN, child.wait()).await.ok().and_then(Result::ok);
                }
                // It, or what it started, may still run: none is left.
                held(&group).kill();
                let exited = match exited {
                    Some(status) => Some(status),
                    None => child.wait().await.ok(),
                };
                if let Some(code) = exited.and_then(|status| status.code()) {
                    asked.exited(code);
                }
            }
        }));
        let now = Instant::now();
        Ok(Arc::new(Daemon {
            program: program.to_path_buf(),
            secrets: secrets.to_vec(),
            to,
            asked,
            stamp,
            born: now,
            used: Mutex::new(now),
            times,
            pinged: AtomicBool::new(false),
            group,
            _tasks: [erring, writing, reading],
        }))
    }

    /// Queues a request: its id, and where its answer comes. None where it
    /// ended already, the request is longer than a line may be, or too much
    /// waits to be written (but a `ping`, which asks why). Ids are given and
    /// lines queued under one lock, so a larger id is always written later.
    fn write(&self, method: &'static str, params: Value, told: Duration) -> Option<(u64, oneshot::Receiver<Result<Frame, Missed>>)> {
        let told = u64::try_from(told.as_millis()).unwrap_or(u64::MAX);
        let resumes = (method == "resume").then(|| params["sandbox_id"].as_str().map(str::to_owned)).flatten();
        let mut line = serde_json::to_vec(&json!({ "method": method, "params": params, "timeout_ms": told })).ok()?;
        // Its id goes in last, with nothing written over under the lock.
        line.pop();
        line.reserve(32);
        let (tell, answer) = oneshot::channel();
        let id = {
            let mut now = held(&self.asked.now);
            let id = now.last + 1;
            line.extend_from_slice(format!(",\"id\":{id}}}").as_bytes());
            let full = now.queued.saturating_add(line.len()) > QUEUED_MOST && method != "ping";
            if now.ended.is_some() || full || line.len() > MAX_LINE_BYTES {
                return None;
            }
            line.push(b'\n');
            let len = line.len();
            self.to.send(Outgoing { id: Some(id), line }).ok()?;
            now.last = id;
            now.queued += len;
            now.each.insert(id, Waiting { method, sent: false, tell });
            now.forget_resumes();
            now.resumes.extend(resumes.map(|sandbox| (id, sandbox, None)));
            id
        };
        *held(&self.used) = Instant::now();
        Some((id, answer))
    }

    /// Lets go of a request: never written if it was not yet, else cancelled
    /// there.
    fn cancel(&self, id: u64) {
        if self.asked.unsend(id) {
            return;
        }
        let mut line = json!({ "method": "cancel", "params": { "id": id } }).to_string().into_bytes();
        line.push(b'\n');
        let mut now = held(&self.asked.now);
        now.queued += line.len();
        let _ = self.to.send(Outgoing { id: None, line });
    }

    /// Asks one thing, told `told` as its time, and waits `within` for its
    /// answer. Past that it is cancelled, and out of time whatever comes of
    /// it but an answer that says more: a sandbox a `create` made by then
    /// may not be the one asked for (its options not all in force yet), and is
    /// destroyed. `keep` is held until it is answered, whoever still waits.
    async fn ask(self: &Arc<Self>, method: &'static str, params: Value, told: Duration, within: Duration, keep: Option<Arc<Staged>>) -> Result<Frame, Missed> {
        let (id, answer) = self.write(method, params, told).ok_or(Missed::Unsent)?;
        let mut waits = Waits { daemon: self.clone(), id, method, answer: Some(answer), within, cancelled: None, keep };
        if let Ok(came) = tokio::time::timeout(within, waits.answered()).await {
            return came;
        }
        waits.cancel();
        match tokio::time::timeout(self.times.grace, waits.answered()).await {
            Ok(Ok(frame)) if method == "create" && frame.said["ok"] == true => {
                tokio::spawn(destroy_made(self.clone(), frame));
                Err(Missed::TimedOut)
            }
            Ok(Ok(frame)) if frame.said["ok"] == true || frame.said["error"]["code"] != "cancelled" => Ok(frame),
            // Not answered yet, it is seen to as `waits` is dropped.
            _ => Err(Missed::TimedOut),
        }
    }

    /// It left a cancelled request unanswered: asked whether it answers
    /// anything, and ended if not, so the next to ask starts another.
    fn check(self: &Arc<Self>) {
        if self.pinged.swap(true, Ordering::Relaxed) {
            return;
        }
        let daemon = self.clone();
        tokio::spawn(async move {
            let deaf = match daemon.write("ping", json!({}), daemon.times.ping) {
                Some((id, answer)) => {
                    let unanswered = tokio::time::timeout(daemon.times.ping, answer).await.is_err();
                    held(&daemon.asked.now).each.remove(&id);
                    unanswered
                }
                None => daemon.asked.ended().is_none(),
            };
            if deaf {
                held(&daemon.group).kill();
                daemon.asked.end("answers nothing any more");
            }
            daemon.pinged.store(false, Ordering::Relaxed);
        });
    }
}

/// Whether a daemon's `protocol` is one this hub speaks: 1.7, or a later 1.
fn speaks(protocol: &str) -> bool {
    protocol.split_once('.').is_some_and(|(major, minor)| major == "1" && minor.parse::<u32>().is_ok_and(|minor| minor >= 7))
}

/// A request waited for. Let go of before its answer, it is cancelled, and
/// what came of it seen to ([`settle`]).
struct Waits {
    daemon: Arc<Daemon>,
    id: u64,
    method: &'static str,
    answer: Option<oneshot::Receiver<Result<Frame, Missed>>>,
    /// The time it had.
    within: Duration,
    cancelled: Option<Instant>,
    keep: Option<Arc<Staged>>,
}

impl Waits {
    async fn answered(&mut self) -> Result<Frame, Missed> {
        let Some(answer) = self.answer.as_mut() else { return Err(Missed::Lost) };
        let came = answer.await.unwrap_or(Err(Missed::Lost));
        self.answer = None;
        *held(&self.daemon.used) = Instant::now();
        came
    }

    /// Cancels it, once: when that was.
    fn cancel(&mut self) -> Instant {
        *self.cancelled.get_or_insert_with(|| {
            self.daemon.cancel(self.id);
            Instant::now()
        })
    }
}

impl Drop for Waits {
    fn drop(&mut self) {
        let Some(answer) = self.answer.take() else { return };
        let cancelled = self.cancel();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(settle(self.daemon.clone(), self.id, self.method, answer, cancelled, self.within, self.keep.take()));
        }
    }
}

/// Waits for the answer of a request nobody waits for any more, holding what
/// it was given until then. One that does not come soon after it was
/// `cancelled` has the daemon asked whether it answers at all
/// ([`Daemon::check`]). A sandbox its `create` made is destroyed: nothing
/// else knows of it, so its answer is given all the time it had (`within`)
/// once more, or until the daemon ends.
async fn settle(daemon: Arc<Daemon>, id: u64, method: &'static str, mut answer: oneshot::Receiver<Result<Frame, Missed>>, cancelled: Instant, within: Duration, keep: Option<Arc<Staged>>) {
    let mut came = tokio::time::timeout_at((cancelled + daemon.times.grace).into(), &mut answer).await;
    if came.is_err() {
        daemon.check();
        let settle = daemon.times.settle;
        let last = if method == "create" { settle.max(within) } else { settle };
        came = tokio::time::timeout_at((cancelled + last).into(), answer).await;
    }
    drop(keep);
    held(&daemon.asked.now).each.remove(&id);
    if method != "create" {
        return;
    }
    match came {
        Ok(Ok(Ok(frame))) => destroy_made(daemon, frame).await,
        // It never got to it.
        Ok(Ok(Err(Missed::Unsent))) => {}
        _ => eprintln!("pill-hub: {}'s daemon never answered a `create` that was let go of: a sandbox it made may be left at its provider", daemon.program.display()),
    }
}

/// Destroys the sandbox a `create` nobody waits for any more made, if it made
/// one: tried again where that fails, so none runs on, billed, unseen.
async fn destroy_made(daemon: Arc<Daemon>, frame: Frame) {
    if frame.said["ok"] != true {
        return;
    }
    let Some(sandbox) = frame.said["result"]["id"].as_str().and_then(|id| sandboxes::sandbox_id(id).ok()) else {
        eprintln!("pill-hub: {}'s daemon answered a `create` that was let go of with no sandbox id: one may be left at its provider", daemon.program.display());
        return;
    };
    let mut waits = DESTROY_AGAIN.iter();
    loop {
        let why = match sandboxes::call(&daemon.program, &["destroy", "--", sandbox], &daemon.secrets, Duration::from_secs(30)).await {
            Ok(called) => match sandboxes::answer_err(called, "destroy") {
                Ok(_) => return,
                Err(err) if err.code.as_deref().is_some_and(sandboxes::is_not_found) => return,
                Err(err) => err.message,
            },
            Err(why) => why,
        };
        let Some(wait) = waits.next() else {
            eprintln!("pill-hub: sandbox {sandbox}, made by {} for a `create` that was let go of, could not be destroyed and may be left running: {}", daemon.program.display(), sandboxes::redact_token(&why));
            return;
        };
        tokio::time::sleep(*wait).await;
    }
}

/// An archive put beside its own for one upload, removed as this is
/// dropped: a daemon may still read it after its caller let the upload go
/// (and removed its own).
pub(crate) struct Staged {
    file: PathBuf,
    /// The folder made for it alone, where it could not be put beside.
    folder: Option<PathBuf>,
}

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
        if let Some(folder) = &self.folder {
            let _ = std::fs::remove_dir(folder);
        }
    }
}

impl Staged {
    /// Another name of the same file, or a copy where there can be none.
    async fn of(archive: &Path) -> std::io::Result<Staged> {
        let archive = archive.to_path_buf();
        tokio::task::spawn_blocking(move || Staged::put(&archive, |from, to| std::fs::hard_link(from, to), new_private)).await.map_err(std::io::Error::other)?
    }

    /// Beside `archive`, or in a folder of the hub's own where nothing may be
    /// written there: by `link`, else copied into what `create` makes.
    fn put(archive: &Path, link: impl Fn(&Path, &Path) -> std::io::Result<()>, create: impl Fn(&Path) -> std::io::Result<std::fs::File>) -> std::io::Result<Staged> {
        use std::io::ErrorKind::{AlreadyExists, PermissionDenied, ReadOnlyFilesystem};
        let random = || crate::keys::random_hex(8).map_err(std::io::Error::other);
        let mut from = std::fs::File::open(archive)?;
        let mut folder = None;
        loop {
            // Its own name first: what sweeps the folder of archives left
            // behind takes this one too.
            let mut name = archive.file_name().unwrap_or_default().to_owned();
            name.push(format!(".{}.staged", random()?));
            let file = folder.as_deref().map_or_else(|| archive.with_file_name(&name), |folder: &Path| folder.join(&name));
            if link(archive, &file).is_ok() {
                return Ok(Staged { file, folder });
            }
            match create(&file) {
                Ok(mut to) => {
                    let staged = Staged { file, folder };
                    std::io::copy(&mut from, &mut to)?;
                    return Ok(staged);
                }
                Err(err) if err.kind() == AlreadyExists => {}
                Err(err) if folder.is_none() && matches!(err.kind(), PermissionDenied | ReadOnlyFilesystem) => {
                    let own = std::env::temp_dir().join(format!("pill-hub-staged-{}", random()?));
                    #[cfg_attr(not(unix), allow(unused_mut))]
                    let mut making = std::fs::DirBuilder::new();
                    #[cfg(unix)]
                    std::os::unix::fs::DirBuilderExt::mode(&mut making, 0o700);
                    making.create(&own)?;
                    folder = Some(own);
                }
                Err(err) => {
                    if let Some(folder) = &folder {
                        let _ = std::fs::remove_dir(folder);
                    }
                    return Err(err);
                }
            }
        }
    }
}

/// A file nobody else may read, made anew: never one that is there already,
/// nor what a link there leads to.
fn new_private(path: &Path) -> std::io::Result<std::fs::File> {
    let mut making = std::fs::OpenOptions::new();
    making.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut making, 0o600);
    making.open(path)
}

/// A command as a daemon is asked it, from the arguments (and variables) a
/// v1 plugin is given for it, so the two never say different things: the
/// method is the command, and each option a parameter of its name, with `_`
/// for `-`. None for a command a daemon has no method for.
fn request(args: &[&str], plain: &[(&str, String)], stdin: Option<&[u8]>) -> Option<(&'static str, Value)> {
    let sandbox = |id: &str| json!({ "sandbox_id": id });
    Some(match args {
        ["create", options @ ..] => ("create", Value::Object(options_said(options)?)),
        ["status", "--", id] => ("status", sandbox(id)),
        ["stop", "--", id] => ("stop", sandbox(id)),
        ["kill", "--", id] => ("kill", sandbox(id)),
        ["destroy", "--", id] => ("destroy", sandbox(id)),
        ["resume", "--", id] => {
            let mut params = sandbox(id);
            if let Some(ttl) = plain.iter().find(|(name, _)| *name == TTL_VAR).and_then(|(_, v)| v.parse::<u64>().ok()) {
                params["ttl_s"] = json!(ttl);
            }
            ("resume", params)
        }
        ["exec", "--", id, command @ ..] => {
            let mut params = json!({ "sandbox_id": id, "command": command });
            if let Some(stdin) = stdin {
                params["stdin_b64"] = Value::String(crate::pictures::base64_encode(stdin));
            }
            ("exec", params)
        }
        ["endpoint", "--", id, options @ ..] => ("endpoint", with_sandbox(id, options)?),
        ["endpoint-revoke", "--", id, options @ ..] => ("endpoint_revoke", with_sandbox(id, options)?),
        ["upload-tar", "--", id, options @ ..] => {
            let mut params = with_sandbox(id, options)?;
            params["source_path"] = params.as_object_mut()?.remove("file")?;
            ("upload_tar", params)
        }
        ["sync", "--to", to, "--", id] => ("sync", json!({ "sandbox_id": id, "to": to })),
        ["count"] => ("count", json!({})),
        ["list", options @ ..] => ("list", Value::Object(options_said(options)?)),
        ["warm", "list", options @ ..] => ("warm_list", Value::Object(options_said(options)?)),
        ["warm", "save", "--name", name, "--", id] => ("warm_save", json!({ "name": name, "sandbox_id": id })),
        ["warm", "delete", "--name", name] => ("warm_delete", json!({ "name": name })),
        ["warm", "delete", "--id", id] => ("warm_delete", json!({ "id": id })),
        _ => return None,
    })
}

fn with_sandbox(id: &str, options: &[&str]) -> Option<Value> {
    let mut params = options_said(options)?;
    params.insert("sandbox_id".into(), json!(id));
    Some(Value::Object(params))
}

/// `--name value` options as parameters: a count as a number, one with no
/// value as true.
fn options_said(options: &[&str]) -> Option<Map<String, Value>> {
    const FLAGS: [&str; 3] = ["--isolated", "--ephemeral", "--public"];
    const COUNTS: [&str; 5] = ["--ttl", "--vcpu", "--ram-gb", "--port", "--endpoint-port"];
    let mut said = Map::new();
    let mut options = options.iter();
    while let Some(option) = options.next() {
        let name = option.strip_prefix("--").filter(|name| !name.is_empty())?.replace('-', "_");
        let value = if FLAGS.contains(option) {
            Value::Bool(true)
        } else {
            let value = options.next()?;
            if COUNTS.contains(option) {
                json!(value.parse::<u64>().ok()?)
            } else {
                json!(value)
            }
        };
        said.insert(name, value);
    }
    Some(said)
}

/// Whether what was asked of a daemon that ended may be asked again: what
/// reads, or leaves the same done twice. Never a `create` or a `warm save`
/// (another made), nor a command run in a sandbox.
fn may_ask_again(method: &str) -> bool {
    matches!(method, "status" | "list" | "count" | "warm_list" | "endpoint" | "endpoint_revoke" | "resume" | "stop" | "kill" | "destroy" | "upload_tar")
}

/// What a v1 plugin exits with, failing with this error code.
fn exit_of(code: &str) -> i32 {
    match code {
        "bad_args" | "invalid_input" | "unknown_command" => 2,
        "unsupported" => 3,
        _ => 1,
    }
}

/// A daemon's answer as the command it stands for would have printed it.
fn as_called(program: &Path, what: &str, method: &str, frame: Frame, hidden: &[&str]) -> Result<Called, String> {
    let Frame { mut said, leaked } = frame;
    let mut called = if said["ok"] == false {
        let error = said["error"].take();
        let code = exit_of(error["code"].as_str().unwrap_or_default());
        sandboxes::read_answer(json!({ "error": error }).to_string().as_bytes(), b"", Some(code), hidden)
    } else if method == "exec" {
        let result = said["result"].take();
        let bad = |field: &str| format!("{} {what}: its daemon gave no usable `{field}`", program.display());
        let code = result["exit_code"].as_i64().and_then(|code| i32::try_from(code).ok()).ok_or_else(|| bad("exit_code"))?;
        let printed = |field: &str| match &result[field] {
            Value::Null => Ok(Vec::new()),
            text => text.as_str().and_then(|text| crate::pictures::base64_decode(text).ok()).ok_or_else(|| bad(field)),
        };
        let (out, mut err) = (printed("stdout_b64")?, printed("stderr_b64")?);
        if out.len() > OUTPUT_MOST {
            return Err(sandboxes::printed_too_much(program, what));
        }
        err.truncate(OUTPUT_MOST);
        sandboxes::read_answer(&out, &err, Some(code), hidden)
    } else {
        sandboxes::read_answer(said["result"].take().to_string().as_bytes(), b"", Some(0), hidden)
    };
    called.leaked |= leaked;
    Ok(called)
}

/// Runs one command of a provider's plugin, as [`sandboxes::call_env`] does
/// and answered the same: by its daemon where the provider keeps one, else
/// by running it.
pub(crate) async fn call(provider: &str, program: &Path, args: &[&str], secrets: &[(String, String)], plain: &[(&str, String)], within: Duration, stdin: Option<Vec<u8>>) -> Result<Called, String> {
    call_holding(provider, program, args, secrets, plain, within, stdin, None).await
}

#[allow(clippy::too_many_arguments)]
async fn call_holding(provider: &str, program: &Path, args: &[&str], secrets: &[(String, String)], plain: &[(&str, String)], within: Duration, stdin: Option<Vec<u8>>, keep: Option<Arc<Staged>>) -> Result<Called, String> {
    let keeper = keeper_of(provider, program, secrets);
    let (Some(keeper), Some((method, params))) = (keeper, request(args, plain, stdin.as_deref())) else {
        return sandboxes::call_env(program, args, secrets, plain, within, stdin).await;
    };
    let what = args.first().copied().unwrap_or("");
    let began = Instant::now();
    let left = || within.saturating_sub(began.elapsed()).max(Duration::from_secs(1));
    // What it is told it has, where that is less than it is waited for.
    let told = plain.iter().find(|(name, _)| *name == TIMEOUT_VAR).and_then(|(_, v)| v.parse().ok()).map_or(within, Duration::from_secs);
    // Half its time at most goes to a daemon that starts: the rest is left to
    // run it as a command.
    if let Some(daemon) = keeper.daemon_within(program, secrets, left() / 2).await {
        let hidden = sandboxes::hidden_values(secrets);
        match daemon.ask(method, params, told.min(left()), left(), keep).await {
            Ok(frame) => return as_called(program, what, method, frame, &sandboxes::looked_for(&hidden)),
            Err(Missed::TimedOut) => return Err(sandboxes::unanswered(program, what, within)),
            // Said as a lost answer is ("unexpected eof"): what asked it may
            // try again, where it does so for one.
            Err(Missed::Lost) if !may_ask_again(method) => return Err(format!("{} {what}: its daemon ended before it answered (unexpected eof)", program.display())),
            Err(Missed::Lost | Missed::Unsent) => {}
        }
    }
    // Run once, in what is left of its time, and told so: it answers before
    // the hub stops waiting.
    let left = left();
    let plain: Vec<(&str, String)> = plain.iter().map(|(name, v)| if *name == TIMEOUT_VAR { (*name, told.min(left).as_secs().max(1).to_string()) } else { (*name, v.clone()) }).collect();
    sandboxes::call_env(program, args, secrets, &plain, left, stdin).await
}

/// How an `upload_tar` that was sent went.
#[derive(Debug)]
pub(crate) struct TarSent {
    pub(crate) called: Result<Called, String>,
    /// Whether it asked, for all of its provider's, if one that hung works
    /// again, and came to no unpacked archive: that it works is still to be
    /// shown, by the next sent.
    pub(crate) unproven: bool,
}

/// Runs a plugin's `upload-tar` (v1.7) of an archive, by its daemon where
/// the provider keeps one. None, with nothing sent, where the plugin takes no
/// archive now ([`TarCall::begin`]), however lately [`takes`] said it did. The daemon reads a file of its own ([`Staged`]),
/// there until it answers whatever becomes of the caller, or of `tar`'s. One
/// that hangs has the provider's next passed over for a while ([`takes`]).
/// Takes no place among the hub's bulk uploads: whoever calls it holds one
/// ([`BulkUploadLimiter`]).
pub(crate) async fn upload_tar(provider: &str, program: &Path, secrets: &[(String, String)], sandbox: &str, tar: &TarUpload<'_>, within: Duration) -> Option<TarSent> {
    let mut call = TarCall::begin(provider, program, secrets, tar.archive, within)?;
    let called = call_tar(provider, program, secrets, sandbox, tar, within).await;
    call.done = called.as_ref().is_ok_and(|called| called.code == Some(0));
    Some(TarSent { called, unproven: call.asks_until.is_some() && !call.done })
}

async fn call_tar(provider: &str, program: &Path, secrets: &[(String, String)], sandbox: &str, tar: &TarUpload<'_>, within: Duration) -> Result<Called, String> {
    let keep = match takes(provider, program, secrets).daemon {
        true => Some(Arc::new(Staged::of(tar.archive).await.map_err(|err| format!("the archive could not be read: {err}"))?)),
        false => None,
    };
    let file = keep.as_ref().map_or(tar.archive, |staged| staged.file.as_path());
    let file = file.to_str().ok_or("the archive's path is not text")?;
    let mut args = vec!["upload-tar", "--", sandbox, "--dest", tar.dest, "--compression", tar.compression.as_str(), "--file", file];
    if let Some(sha256) = tar.sha256 {
        args.extend(["--sha256", sha256]);
    }
    let plain = [(TIMEOUT_VAR, within.as_secs().max(1).to_string())];
    call_holding(provider, program, &args, secrets, &plain, within, None, keep.clone()).await
}

/// Whether a plugin's daemon starts and answers a `ping` (`pill-hub plugin
/// test`): what was wrong otherwise, no secret in it.
pub(crate) async fn check(program: &Path, secrets: &[(String, String)]) -> Result<(), String> {
    let times = Times::default();
    let daemon = Daemon::start(program, secrets, times).await.map_err(|why| format!("it {why}"))?;
    match daemon.ask("ping", json!({}), times.ping, times.ping, None).await {
        Ok(frame) if frame.leaked => Err("it printed its secret".into()),
        Ok(frame) if frame.said["ok"] == true => Ok(()),
        Ok(_) => Err("it refused a `ping`".into()),
        Err(_) => Err("it did not answer a `ping`".into()),
    }
}

#[cfg(all(test, target_os = "linux"))]
pub(crate) mod tests {
    use super::*;
    use crate::sandboxes::{secret_env, TarCompression};
    use std::sync::atomic::AtomicU64;

    /// A v1.7 plugin that answers the same run once per command and as a
    /// daemon, its sandboxes folders beside it (`boxes`). Each command run
    /// is noted in `cli`, each daemon started in `started` (its pid), each
    /// request there in `asked`, each cancel in `cancels`, what `create` was
    /// given in `creates`, what it made in `made`, what was destroyed in
    /// `destroyed`, and each archive in `tars`. `describe` says what
    /// `describes` holds beside it, if it is there.
    ///
    /// `exec` runs its command in the sandbox's folder, but `die` (the
    /// program ends at once), `long` (it answers a line longer than any may
    /// be) and `wedge` (nothing is answered from then on). Beside it,
    /// `create-slow` has each `create` take until it is cancelled,
    /// `endpoint-fails` has its address fail, `count-dies` ends the program
    /// at the next `count`, `leaks` has `count` answer with its secret
    /// (`plain`, `escaped` or as an `error`), `no-daemon` has a daemon fail
    /// to start, saying its secret, `tar-slow` has each archive wait until
    /// that is gone, and `tar-says` refuses each with the code it holds. One
    /// of zstd is refused with the code and the words in `no-zstd`, else is
    /// unpacked from the same tar as `unzstd` names, not compressed: the
    /// machine may have no `zstd` of its own.
    /// `create-late` has each `create` take until that is gone, cancelled or
    /// not, `destroy-fails` has as many `destroy`s fail as it says, `dies-at`
    /// ends the daemon at the method it names, `slow-start` has it take that
    /// many seconds to be ready, and `ready-says` is what it says then.
    ///
    /// What its daemon alone does with an `exec`: `orphan` ends it with a
    /// child left that holds its stdout, `deaf` closes its stdin, `mute` its
    /// stdout, and `stuck` reads nothing more, each running on. The ids it is
    /// asked with are in `ids`, as they come.
    pub(crate) const PLUGIN: &str = r##"#!/usr/bin/env python3
import base64, json, os, subprocess, sys, threading, time
here = os.path.dirname(os.path.abspath(__file__))
secret = os.environ.get("PILL_SANDBOX_CREDENTIAL", "")
at = lambda name: os.path.join(here, name)
there = lambda name: os.path.exists(at(name))
box = lambda id: os.path.join(here, "boxes", id)
wedged = threading.Event()
def read(name):
    with open(at(name)) as f: return f.read().strip()
def note(name, text):
    with open(at(name), "a") as f: f.write(str(text) + "\n")
class Fail(Exception):
    def __init__(self, code, message): self.code, self.message = code, message
def describe():
    if there("describes"): return json.loads(read("describes"))
    return {"api": 1, "name": "Lab", "fields": {"active_count": True, "live_sandboxes": True}, "create": ["endpoint_port"], "capabilities": {"endpoint": True, "daemon": True, "upload_tar": True}}
def run(p, cancelled):
    child = subprocess.Popen(p["command"], cwd=box(p["sandbox_id"]), stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    got = {}
    reads = threading.Thread(target=lambda: got.update(all=child.communicate(base64.b64decode(p.get("stdin_b64", "")))))
    reads.start()
    while reads.is_alive():
        reads.join(0.01)
        if cancelled.is_set():
            child.kill()
            raise Fail("cancelled", "cancelled")
    out, err = got["all"]
    return {"exit_code": child.returncode, "stdout_b64": base64.b64encode(out).decode(), "stderr_b64": base64.b64encode(err).decode()}
def do(method, p, cancelled):
    if method == "ping": return {}
    if method == "create":
        note("creates", json.dumps(p, sort_keys=True))
        id = "sb-%d-%d" % (os.getpid(), time.monotonic_ns())
        os.makedirs(box(id)); note("made", id)
        while there("create-slow"):
            if cancelled.wait(0.01): return {"id": id, "state": "starting"}
        while there("create-late"): time.sleep(0.01)
        out = {"id": id, "state": "running"}
        if p.get("endpoint_port"):
            if there("endpoint-fails"): out["endpoint_error"] = {"code": "network", "message": "no way to https://sb.example/?_token=k3y in"}
            else: out["endpoint"] = {"url": "https://sb.example/?_token=k3y", "port": p["endpoint_port"], "public": False}
        return out
    if method == "count":
        if there("count-dies"): os.remove(at("count-dies")); os._exit(7)
        if there("leaks"):
            if read("leaks") == "error": raise Fail("unauthorized", "refused " + secret)
            return {"active": 1, "note": secret}
        return {"active": len(os.listdir(at("boxes")))}
    if method == "list": return {"sandboxes": [{"id": id} for id in sorted(os.listdir(at("boxes")))], "next": None}
    id = p.get("sandbox_id", "")
    if method == "destroy":
        if there("destroy-fails") and int(read("destroy-fails")) > 0:
            left = int(read("destroy-fails")) - 1
            with open(at("destroy-fails"), "w") as f: f.write(str(left))
            raise Fail("network", "no way there")
        note("destroyed", id); subprocess.run(["rm", "-rf", box(id)])
        return {"id": id, "state": "destroyed"}
    if not os.path.isdir(box(id)): raise Fail("not_found", "no such sandbox")
    if method == "status": return {"id": id, "state": "running"}
    if method == "exec": return run(p, cancelled)
    if method == "upload_tar":
        note("tars", json.dumps(p, sort_keys=True))
        if there("tar-says"): raise Fail(read("tar-says"), "not this one")
        source, zstd = p["source_path"], p.get("compression") == "zstd"
        if zstd and there("no-zstd"): raise Fail(*json.loads(read("no-zstd")))
        while there("tar-slow"): time.sleep(0.01)
        size = os.path.getsize(p["source_path"])
        os.makedirs(p["dest"], exist_ok=True)
        if zstd: source = read("unzstd")
        done = subprocess.run(["tar", "-xof", source, "-C", p["dest"]], stderr=subprocess.PIPE)
        note("tars-done", size)
        if done.returncode: raise Fail("bad_archive", done.stderr.decode())
        return {"bytes_uploaded": size, "extract_ms": 5}
    raise Fail("unsupported", "not here")
def daemon():
    note("started", os.getpid())
    if there("no-daemon"):
        print("no key like " + secret, file=sys.stderr); sys.exit(4)
    lock, under_way = threading.Lock(), {}
    def write(line):
        with lock:
            sys.stdout.write(line + "\n"); sys.stdout.flush()
    def answer(asked):
        id, p = asked["id"], asked["params"]
        what = p.get("command", [""])[0]
        if what == "die": os._exit(9)
        if what == "wedge": wedged.set()
        if wedged.is_set(): return
        if what == "long": write(json.dumps({"id": id, "ok": True, "result": "x" * (16 * 1024 * 1024 + 1)})); return
        try: said = {"id": id, "ok": True, "result": do(asked["method"], p, under_way[id])}
        except Fail as f: said = {"id": id, "ok": False, "error": {"code": f.code, "message": f.message}}
        text = json.dumps(said)
        if there("leaks") and read("leaks") == "escaped": text = text.replace(secret, "\\u%04x" % ord(secret[0]) + secret[1:])
        # What is no answer of a request's is passed over.
        write("no frame at all"); write(json.dumps({"id": id, "stream": "stdout", "data_b64": ""}))
        write(text); write(text)
    if there("slow-start"): time.sleep(float(read("slow-start")))
    write(read("ready-says") if there("ready-says") else json.dumps({"ready": True, "api": 1, "protocol": "1.7"}))
    for line in sys.stdin:
        asked = json.loads(line)
        if asked["method"] == "cancel":
            note("cancels", asked["params"]["id"])
            if asked["params"]["id"] in under_way: under_way[asked["params"]["id"]].set()
            continue
        note("asked", asked["method"]); note("ids", asked["id"])
        if there("dies-at") and read("dies-at") == asked["method"]: os._exit(7)
        what = (asked["params"].get("command") or [""])[0]
        if what == "orphan":
            note("orphans", subprocess.Popen(["sleep", "60"], stdin=subprocess.DEVNULL).pid); os._exit(9)
        if what in ("deaf", "mute", "stuck"):
            if what != "stuck": os.close(0 if what == "deaf" else 1)
            note("turned", what); time.sleep(600)
        under_way[asked["id"]] = threading.Event()
        threading.Thread(target=answer, args=(asked,), daemon=True).start()
    os._exit(0)
args = sys.argv[1:]
os.makedirs(at("boxes"), exist_ok=True)
if args == ["describe"]: print(json.dumps(describe())); sys.exit(0)
if args == ["daemon"]: daemon()
note("cli", " ".join(args))
if args[0] == "exec":
    os.chdir(box(args[2])); os.execvp(args[3], args[3:])
method = "_".join(args[:2]) if args[0] == "warm" else args[0].replace("-", "_")
p = {}
if "--" in args: p["sandbox_id"] = args[args.index("--") + 1]
for flag, name in [("--dest", "dest"), ("--file", "source_path"), ("--endpoint-port", "endpoint_port"), ("--compression", "compression")]:
    if flag in args: p[name] = args[args.index(flag) + 1]
if "endpoint_port" in p: p["endpoint_port"] = int(p["endpoint_port"])
try: print(json.dumps(do(method, p, threading.Event())))
except Fail as f: print(json.dumps({"error": {"code": f.code, "message": f.message}})); sys.exit(3 if f.code == "unsupported" else 1)
"##;

    const SECRET: &str = "sk-live-0123456789abcdef";
    const SOON: Duration = Duration::from_secs(20);

    /// A plugin in a folder of its own, its provider's name (no other
    /// test's), and the daemons of its hub.
    struct Lab {
        dir: PathBuf,
        plugin: PathBuf,
        provider: String,
        secrets: Vec<(String, String)>,
        pool: Arc<DaemonPool>,
    }

    impl Drop for Lab {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl Lab {
        fn new(name: &str, times: Times) -> Lab {
            use std::os::unix::fs::PermissionsExt;
            static N: AtomicU64 = AtomicU64::new(0);
            let provider = format!("sbx-{name}-{}-{}-{}", std::process::id(), crate::now_ms(), N.fetch_add(1, Ordering::Relaxed));
            let dir = std::env::temp_dir().join(&provider);
            std::fs::create_dir_all(dir.join("boxes/sb-1")).unwrap();
            let plugin = dir.join("pill-sandbox-lab");
            std::fs::write(&plugin, PLUGIN).unwrap();
            std::fs::set_permissions(&plugin, std::fs::Permissions::from_mode(0o755)).unwrap();
            let lab = Lab { dir, plugin, provider, secrets: secret_env(&[], SECRET), pool: Arc::new(DaemonPool::with_times(times)) };
            lab.note(Takes { daemon: true, upload_tar: true });
            lab
        }

        fn note(&self, takes: Takes) {
            self.pool.note(&self.provider, &self.plugin, &self.secrets, takes);
        }

        async fn call(&self, args: &[&str], within: Duration, stdin: Option<Vec<u8>>) -> Result<Called, String> {
            call(&self.provider, &self.plugin, args, &self.secrets, &[], within, stdin).await
        }

        async fn create(&self, within: Duration) -> Result<Called, String> {
            self.call(&["create", "--image", "default", "--thread", "t"], within, None).await
        }

        /// A `create` let go of once `made` sandboxes are made.
        async fn create_let_go_of(&self, made: usize) {
            tokio::select! {
                came = self.create(SOON) => panic!("{came:?}"),
                () = until("made", || self.lines("made").len() == made) => {}
            }
        }

        async fn sh(&self, line: &str) -> Result<Called, String> {
            self.call(&["exec", "--", "sb-1", "sh", "-c", line], SOON, None).await
        }

        /// An archive sent where none is passed over.
        async fn send(&self, tar: &TarUpload<'_>, within: Duration) -> Result<Called, String> {
            upload_tar(&self.provider, &self.plugin, &self.secrets, "sb-1", tar, within).await.expect("not passed over").called
        }

        /// An `upload_tar` of an archive of no size, begun and not sent.
        fn begin(&self, within: Duration) -> Option<TarCall> {
            TarCall::begin(&self.provider, &self.plugin, &self.secrets, &self.dir.join("none.tar"), within)
        }

        /// One that has all of its time and no answer.
        fn hang(&self) {
            drop(self.begin(Duration::ZERO).expect("not passed over"));
        }

        fn put(&self, name: &str, text: &str) {
            std::fs::write(self.dir.join(name), text).unwrap();
        }

        fn lift(&self, name: &str) {
            std::fs::remove_file(self.dir.join(name)).unwrap();
        }

        fn lines(&self, name: &str) -> Vec<String> {
            std::fs::read_to_string(self.dir.join(name)).unwrap_or_default().lines().map(str::to_owned).collect()
        }

        fn pids(&self) -> Vec<i32> {
            self.lines("started").iter().map(|pid| pid.parse().unwrap()).collect()
        }

        /// Files left beside the archives sent.
        fn staged(&self) -> Vec<PathBuf> {
            std::fs::read_dir(&self.dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "staged")).collect()
        }
    }

    async fn until(what: &str, mut so: impl FnMut() -> bool) {
        let started = Instant::now();
        while !so() {
            assert!(started.elapsed() < SOON, "never: {what}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    fn runs(pid: i32) -> bool {
        std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| !stat.rsplit(')').next().unwrap_or("").trim_start().starts_with(['Z', 'X']))
    }

    /// Each command is asked of a daemon as v1 spells it, and nothing a
    /// daemon has no method for is.
    #[test]
    fn a_command_is_asked_of_a_daemon_as_it_is_run() {
        let ttl = [(TIMEOUT_VAR, "9".to_owned()), (TTL_VAR, "1800".to_owned())];
        let cases: Vec<(Vec<&str>, &str, Value)> = vec![
            (
                vec!["create", "--image", "default", "--thread", "thr_1", "--ttl", "600", "--isolated", "--ephemeral", "--size", "8", "--vcpu", "2", "--ram-gb", "4", "--endpoint-port", "41932"],
                "create",
                json!({ "image": "default", "thread": "thr_1", "ttl": 600, "isolated": true, "ephemeral": true, "size": "8", "vcpu": 2, "ram_gb": 4, "endpoint_port": 41932 }),
            ),
            (vec!["status", "--", "sb"], "status", json!({ "sandbox_id": "sb" })),
            (vec!["stop", "--", "sb"], "stop", json!({ "sandbox_id": "sb" })),
            (vec!["kill", "--", "sb"], "kill", json!({ "sandbox_id": "sb" })),
            (vec!["destroy", "--", "sb"], "destroy", json!({ "sandbox_id": "sb" })),
            (vec!["resume", "--", "sb"], "resume", json!({ "sandbox_id": "sb", "ttl_s": 1800 })),
            (vec!["exec", "--", "sb", "echo", "--port", "--"], "exec", json!({ "sandbox_id": "sb", "command": ["echo", "--port", "--"], "stdin_b64": "aGk=" })),
            (vec!["endpoint", "--", "sb", "--port", "80"], "endpoint", json!({ "sandbox_id": "sb", "port": 80 })),
            (vec!["endpoint-revoke", "--", "sb", "--port", "80"], "endpoint_revoke", json!({ "sandbox_id": "sb", "port": 80 })),
            (vec!["upload-tar", "--", "sb", "--dest", "/w", "--compression", "gzip", "--file", "/tmp/a"], "upload_tar", json!({ "sandbox_id": "sb", "dest": "/w", "compression": "gzip", "source_path": "/tmp/a" })),
            (vec!["sync", "--to", "/tmp/x", "--", "sb"], "sync", json!({ "sandbox_id": "sb", "to": "/tmp/x" })),
            (vec!["count"], "count", json!({})),
            (vec!["list"], "list", json!({})),
            (vec!["list", "--cursor", "7"], "list", json!({ "cursor": "7" })),
            (vec!["warm", "list", "--cursor", "c"], "warm_list", json!({ "cursor": "c" })),
            (vec!["warm", "save", "--name", "base", "--", "sb"], "warm_save", json!({ "name": "base", "sandbox_id": "sb" })),
            (vec!["warm", "delete", "--name", "base"], "warm_delete", json!({ "name": "base" })),
            (vec!["warm", "delete", "--id", "b1"], "warm_delete", json!({ "id": "b1" })),
        ];
        for (args, method, params) in cases {
            assert_eq!(request(&args, &ttl, Some(b"hi")), Some((method, params)), "{args:?}");
        }
        for args in [vec!["describe"], vec!["screen-start", "--", "sb"], vec!["create", "--ttl", "soon"], vec!["create", "--image"], vec!["upload-tar", "--", "sb", "--dest", "/w"], vec![]] {
            assert_eq!(request(&args, &[], None), None, "{args:?}");
        }
    }

    #[tokio::test]
    async fn a_line_longer_than_any_may_be_is_never_read_whole() {
        let mut from = BufReader::with_capacity(4, &b"12345\n\n123456\n"[..]);
        assert!(matches!(next_line(&mut from, 5).await, Line::Whole(l) if l == b"12345"));
        assert!(matches!(next_line(&mut from, 5).await, Line::Whole(l) if l.is_empty()));
        assert!(matches!(next_line(&mut from, 5).await, Line::TooLong));
        let mut cut = BufReader::new(&b"{\"id\":1"[..]);
        assert!(matches!(next_line(&mut cut, 50).await, Line::End), "a line cut short is none");
    }

    /// Many are asked at once of one program, each told its own answer
    /// whichever comes first; what a command is given, prints and exits with
    /// is as it is when run.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn many_are_asked_at_once_and_answered_in_any_order() {
        let lab = Lab::new("many", Times::default());
        let order = Mutex::new(Vec::new());
        // The first ends only once the second was answered.
        let (slow, fast, state) = tokio::join!(
            async {
                let called = lab.sh("while [ ! -f go ]; do sleep 0.02; done; echo slow").await.unwrap();
                held(&order).push("slow");
                called
            },
            async {
                let called = lab.sh("echo fast; echo err >&2; exit 3").await.unwrap();
                held(&order).push("fast");
                std::fs::write(lab.dir.join("boxes/sb-1/go"), "").unwrap();
                called
            },
            lab.call(&["status", "--", "sb-1"], SOON, None),
        );
        assert_eq!((slow.code, slow.stdout.as_str()), (Some(0), "slow\n"));
        assert_eq!((fast.code, fast.stdout.as_str(), fast.stderr.as_str()), (Some(3), "fast\n", "err\n"));
        assert_eq!(state.unwrap().out["state"], "running");
        assert_eq!(*held(&order), ["fast", "slow"]);
        let given = lab.call(&["exec", "--", "sb-1", "cat"], SOON, Some(b"a\0b".to_vec())).await.unwrap();
        assert_eq!(given.stdout, "a\0b");
        let gone = lab.call(&["status", "--", "sb-none"], SOON, None).await.unwrap();
        assert_eq!((gone.code, &gone.out["error"]["code"]), (Some(1), &json!("not_found")));
        assert_eq!((lab.pids().len(), lab.lines("cli").len()), (1, 0), "one program, and none run per command");
    }

    /// What runs out of time is cancelled there, and the daemon goes on. A
    /// sandbox its `create` made by then is destroyed, never its answer: one
    /// answered `starting` in its time is.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_runs_out_of_time_is_cancelled_and_a_sandbox_made_by_then_destroyed() {
        let lab = Lab::new("late", Times::default());
        let why = lab.call(&["exec", "--", "sb-1", "sleep", "60"], Duration::from_secs(1), None).await.unwrap_err();
        assert!(why.ends_with("exec did not answer within 1 s"), "{why}");
        assert_eq!(lab.lines("cancels").len(), 1);
        // Answered as it is cancelled.
        lab.put("create-slow", "");
        let why = lab.create(Duration::from_secs(1)).await.unwrap_err();
        assert!(why.ends_with("create did not answer within 1 s"), "{why}");
        until("destroyed", || lab.lines("destroyed").len() == 1).await;
        lab.lift("create-slow");
        // Answered once nobody waits any more.
        lab.put("create-late", "");
        let why = lab.create(Duration::from_secs(1)).await.unwrap_err();
        assert!(why.ends_with("create did not answer within 1 s"), "{why}");
        assert_eq!(lab.lines("destroyed").len(), 1);
        lab.lift("create-late");
        until("destroyed too", || lab.lines("destroyed") == lab.lines("made")).await;
        assert_eq!((lab.lines("made").len(), lab.lines("cancels").len(), lab.pids().len()), (2, 3, 1));
        assert!(lab.lines("cli").iter().all(|line| line.starts_with("destroy ")), "never made again as a command");
    }

    /// A `create` its caller let go of leaves no sandbox behind, however late
    /// it is answered in its time, nor where it is not destroyed at once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sandbox_made_for_a_create_let_go_of_is_destroyed() {
        let lab = Lab::new("let-go", Times { grace: Duration::from_millis(50), settle: Duration::from_millis(100), ..Times::default() });
        lab.put("create-slow", "");
        lab.put("destroy-fails", "2");
        lab.create_let_go_of(1).await;
        until("destroyed at the third try", || lab.lines("destroyed") == lab.lines("made")).await;
        assert_eq!((lab.lines("cancels").len(), lab.lines("cli").len()), (1, 3));
        lab.lift("create-slow");

        lab.put("create-late", "");
        lab.create_let_go_of(2).await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(lab.lines("destroyed").len(), 1, "it has not answered yet");
        lab.lift("create-late");
        until("destroyed", || lab.lines("destroyed") == lab.lines("made")).await;
        assert!(lab.pids().len() == 1 && runs(lab.pids()[0]), "slow to answer one is no reason to end it");
    }

    /// A daemon that ends takes what it was asked with it, said so: what may
    /// be asked again is run instead, what may not is not. The next to ask
    /// starts another; one that keeps ending is passed over.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_daemon_that_ends_is_started_again_and_one_that_keeps_ending_is_passed_over() {
        let lab = Lab::new("ends", Times { pass_over: Duration::from_secs(600), ..Times::default() });
        let (other, died) = tokio::join!(lab.sh("sleep 60"), async {
            until("asked", || lab.lines("asked").len() == 1).await;
            lab.call(&["exec", "--", "sb-1", "die"], SOON, None).await
        });
        for why in [other.unwrap_err(), died.unwrap_err()] {
            assert!(why.contains("its daemon ended before it answered (unexpected eof)"), "{why}");
        }
        assert!(lab.lines("cli").is_empty(), "a command is never run twice");
        assert_eq!(lab.sh("echo again").await.unwrap().stdout, "again\n");
        assert_eq!(lab.pids().len(), 2);
        lab.put("count-dies", "");
        assert_eq!(lab.call(&["count"], SOON, None).await.unwrap().out["active"], 1);
        assert_eq!(lab.lines("cli"), ["count"], "a read is asked again");
        // Its second end in a row.
        assert_eq!(lab.sh("echo by itself").await.unwrap().stdout, "by itself\n");
        assert_eq!((lab.pids().len(), lab.lines("cli").len()), (2, 2));
        assert!(lab.pids().into_iter().all(|pid| !runs(pid)));
    }

    /// What makes something, or runs a command, is never done twice: its
    /// daemon ended before it answered, it failed.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_may_not_be_done_twice_is_never_asked_again() {
        for (method, args) in [
            ("create", vec!["create", "--image", "default", "--thread", "t"]),
            ("exec", vec!["exec", "--", "sb-1", "true"]),
            ("sync", vec!["sync", "--to", "/tmp/x", "--", "sb-1"]),
            ("warm_save", vec!["warm", "save", "--name", "base", "--", "sb-1"]),
            ("warm_delete", vec!["warm", "delete", "--name", "base"]),
        ] {
            let lab = Lab::new("once", Times::default());
            lab.put("dies-at", method);
            let why = lab.call(&args, SOON, None).await.unwrap_err();
            assert!(why.contains("its daemon ended before it answered (unexpected eof)"), "{method}: {why}");
            assert_eq!((lab.lines("asked"), lab.lines("cli").len()), (vec![method.to_owned()], 0), "{method}");
        }
    }

    /// A daemon that ends while something it started holds its stdout is seen
    /// to have ended all the same: what it was asked fails soon, nothing of
    /// it is left, and the next to ask starts another.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_daemon_whose_child_holds_its_stdout_is_seen_to_end() {
        let lab = Lab::new("orphan", Times::default());
        let began = Instant::now();
        let (other, died) = tokio::join!(lab.sh("sleep 60"), async {
            until("asked", || lab.lines("asked").len() == 1).await;
            lab.call(&["exec", "--", "sb-1", "orphan"], SOON, None).await
        });
        for why in [other.unwrap_err(), died.unwrap_err()] {
            assert!(why.contains("its daemon ended before it answered (unexpected eof)"), "{why}");
        }
        assert!(began.elapsed() < sandboxes::AFTER_EXIT + Duration::from_secs(8), "{:?}", began.elapsed());
        let (first, orphan) = (lab.pids()[0], lab.lines("orphans")[0].parse().unwrap());
        until("its child ended", || !runs(orphan)).await;
        assert!(!Path::new(&format!("/proc/{first}")).exists(), "waited for, never left a zombie");
        assert_eq!(lab.sh("echo on").await.unwrap().stdout, "on\n");
        assert_eq!((lab.pids().len(), lab.lines("cli").len()), (2, 0));
    }

    /// One that closes its stdin can be asked nothing: the first to ask is
    /// run as a command, nothing given to it, what it was asked before fails,
    /// and the next starts another.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_daemon_that_closes_its_stdin_is_ended() {
        let lab = Lab::new("deaf", Times::default());
        let (deaf, made) = tokio::join!(lab.call(&["exec", "--", "sb-1", "deaf"], SOON, None), async {
            until("deaf", || lab.lines("turned").len() == 1).await;
            lab.create(SOON).await
        });
        assert!(deaf.unwrap_err().contains("(unexpected eof)"));
        assert_eq!(made.unwrap().out["state"], "running", "never given to it, it is run once");
        assert_eq!((lab.lines("made").len(), lab.lines("cli").len()), (1, 1));
        until("ended", || !runs(lab.pids()[0])).await;
        assert_eq!(lab.sh("echo on").await.unwrap().stdout, "on\n");
        assert_eq!((lab.pids().len(), lab.lines("cli").len()), (2, 1));
    }

    /// One whose stdout ended is asked nothing more, though it runs on for a
    /// moment: what is asked then goes to another, never lost with it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_daemon_that_closes_its_stdout_is_asked_nothing_more() {
        let lab = Lab::new("mute", Times::default());
        let (mute, made) = tokio::join!(lab.call(&["exec", "--", "sb-1", "mute"], SOON, None), async {
            until("mute", || lab.lines("turned").len() == 1).await;
            tokio::time::sleep(Duration::from_millis(100)).await;
            lab.create(SOON).await
        });
        assert!(mute.unwrap_err().contains("(unexpected eof)"));
        assert_eq!(made.unwrap().out["state"], "running");
        assert_eq!((lab.pids().len(), lab.lines("made").len()), (2, 1));
    }

    /// What was told it was never sent is not sent after all: it is run
    /// another way, and would be done twice. What may have been is lost.
    #[test]
    fn what_waits_as_a_daemon_ends_is_never_written_after() {
        let asked = Asked::default();
        let mut answers = Vec::new();
        for id in 1..=3 {
            let (tell, answer) = oneshot::channel();
            held(&asked.now).each.insert(id, Waiting { method: "create", sent: false, tell });
            answers.push(answer);
        }
        assert!(asked.sending(Some(1)) && asked.sending(Some(2)) && asked.sending(None));
        // The second could not be written to its end.
        asked.wrote(&Outgoing { id: Some(1), line: vec![b'1'] }, true);
        asked.wrote(&Outgoing { id: Some(2), line: vec![b'2'] }, false);
        // Seen to end, it is written nothing more; told, no more either.
        asked.close("was stopped");
        assert!(!asked.sending(Some(3)) && !asked.sending(None));
        asked.end("closed its stdout");
        assert!(!asked.sending(Some(3)));
        let told: Vec<Missed> = answers.iter_mut().map(|answer| answer.try_recv().unwrap().err().unwrap()).collect();
        assert_eq!(told, [Missed::Lost, Missed::Unsent, Missed::Unsent]);
        assert_eq!(asked.ended().as_deref(), Some("was stopped"));
    }

    /// However many ask at once and however long what they ask is, a larger
    /// id always comes later.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ids_come_in_order() {
        let lab = Arc::new(Lab::new("order", Times::default()));
        let asking: Vec<_> = (0..60)
            .map(|n| {
                let lab = lab.clone();
                tokio::spawn(async move {
                    match n % 3 {
                        0 => lab.call(&["exec", "--", "sb-1", "wc", "-c"], SOON * 3, Some(vec![b'x'; 512 * 1024])).await,
                        _ => lab.call(&["count"], SOON * 3, None).await,
                    }
                })
            })
            .collect();
        for asked in asking {
            assert_eq!(asked.await.unwrap().unwrap().code, Some(0));
        }
        let ids: Vec<u64> = lab.lines("ids").iter().map(|id| id.parse().unwrap()).collect();
        assert_eq!((ids.len(), lab.lines("cli").len()), (60, 0));
        assert!(ids.is_sorted_by(|a, b| a < b), "{ids:?}");
    }

    /// What waits for a daemon that reads nothing is held to a size: past it
    /// nothing more is given to it, but a `ping` and what is let go of.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn no_more_than_so_much_waits_to_be_written() {
        let lab = Lab::new("stuck", Times::default());
        let daemon = Daemon::start(&lab.plugin, &lab.secrets, Times::default()).await.unwrap();
        let _stuck = daemon.write("exec", json!({ "command": ["stuck"] }), SOON).unwrap();
        until("stuck", || lab.lines("turned").len() == 1).await;
        let big = "x".repeat(MAX_LINE_BYTES - 1024);
        let mut taken = Vec::new();
        while let Some(asked) = daemon.write("exec", json!({ "command": [big] }), SOON) {
            taken.push(asked);
            assert!(taken.len() <= 4, "{} waiting", held(&daemon.asked.now).queued);
        }
        assert_eq!((taken.len(), daemon.asked.ended()), (4, None));
        daemon.cancel(taken[0].0);
        assert!(daemon.write("ping", json!({}), SOON).is_some());
    }

    /// A daemon slow to start keeps no one longer than they have: it goes on
    /// starting, for the next.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_daemon_slow_to_start_is_not_waited_for_past_ones_time() {
        let lab = Lab::new("slow", Times { ready: SOON, ..Times::default() });
        lab.put("slow-start", "6");
        let began = Instant::now();
        assert_eq!(lab.call(&["count"], Duration::from_secs(4), None).await.unwrap().out["active"], 1);
        assert!(began.elapsed() < Duration::from_millis(5500), "{:?}", began.elapsed());
        assert_eq!(lab.lines("cli").len(), 1);
        assert_eq!(lab.call(&["count"], SOON, None).await.unwrap().out["active"], 1);
        assert_eq!((lab.lines("cli").len(), lab.pids().len()), (1, 1));
    }

    /// One that does not say it speaks this protocol is not asked anything.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_daemon_says_which_protocol_it_speaks() {
        for (protocol, ok) in [("1.7", true), ("1.12", true), ("1.6", false), ("2.0", false), ("1.", false), ("1", false), ("", false), ("v1.7", false)] {
            assert_eq!(speaks(protocol), ok, "{protocol:?}");
        }
        let lab = Lab::new("protocol", Times::default());
        for says in [r#"{"ready":true,"api":1}"#, r#"{"ready":true,"api":1,"protocol":1.7}"#, r#"{"ready":true,"api":1,"protocol":"1.6"}"#] {
            lab.put("ready-says", says);
            let why = check(&lab.plugin, &lab.secrets).await.unwrap_err();
            assert!(why.contains("did not say it speaks protocol 1.7 or later"), "{says}: {why}");
        }
        lab.put("ready-says", r#"{"ready":true,"api":1,"protocol":"1.8","more":1}"#);
        assert_eq!(check(&lab.plugin, &lab.secrets).await, Ok(()));
    }

    /// The spec's number, and the SDK's own (`DAEMON_MAX_LINE_BYTES`, held to
    /// it by a test there): one changed is all three.
    #[test]
    fn a_line_is_as_long_as_the_spec_says() {
        assert_eq!(MAX_LINE_BYTES, 16_777_216);
    }

    /// One that does not start never fails a command: each is run by itself,
    /// and it is tried again later.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_daemon_that_does_not_start_leaves_its_commands_to_be_run() {
        let lab = Lab::new("no-start", Times { pass_over: Duration::from_secs(3), ..Times::default() });
        lab.put("no-daemon", "");
        for n in 1..=2 {
            assert_eq!(lab.call(&["count"], SOON, None).await.unwrap().out["active"], 1);
            assert_eq!((lab.lines("cli").len(), lab.pids().len()), (n, 1), "not tried at every command");
        }
        let why = Daemon::start(&lab.plugin, &lab.secrets, Times::default()).await.err().unwrap();
        assert!(why.contains("exited 4") && why.contains("no key like [redacted]") && !why.contains(SECRET), "{why}");
        assert!(check(&lab.plugin, &lab.secrets).await.is_err());
        lab.lift("no-daemon");
        tokio::time::sleep(Duration::from_millis(3100)).await;
        assert_eq!(lab.call(&["count"], SOON, None).await.unwrap().out["active"], 1);
        assert_eq!(lab.lines("cli").len(), 2, "asked of its daemon now");
        assert_eq!(check(&lab.plugin, &lab.secrets).await, Ok(()));
    }

    /// A plugin upgraded in place is not passed over for what the one before
    /// it did, nor is one for an end long before a daemon that ran well.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_old_failure_is_forgotten() {
        let long = Duration::from_secs(600);
        let lab = Lab::new("upgraded", Times { pass_over: long, ..Times::default() });
        lab.put("no-daemon", "");
        for _ in 0..2 {
            lab.call(&["count"], SOON, None).await.unwrap();
        }
        assert_eq!((lab.lines("cli").len(), lab.pids().len()), (2, 1));
        lab.lift("no-daemon");
        lab.put("pill-sandbox-lab", &format!("{PLUGIN}\n"));
        lab.call(&["count"], SOON, None).await.unwrap();
        assert_eq!((lab.lines("cli").len(), lab.pids().len()), (2, 2));

        let lab = Lab::new("ran-well", Times { steady: Duration::ZERO, idle: Duration::from_millis(400), ..Times::default() });
        lab.call(&["exec", "--", "sb-1", "die"], SOON, None).await.unwrap_err();
        lab.sh("true").await.unwrap();
        let keeper = lab.pool.keeper(Key::of(&lab.provider, &lab.plugin, &lab.secrets));
        assert_eq!(keeper.now.lock().await.failed, 1);
        until("let go", || lab.pids().into_iter().all(|pid| !runs(pid))).await;
        assert_eq!(keeper.now.lock().await.failed, 0);
    }

    /// Another secret, or another program in its place, is another daemon;
    /// the old one is ended. One asked with the old secret still runs its
    /// commands one by one.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_changed_secret_or_program_is_another_daemon() {
        let mut lab = Lab::new("changed", Times::default());
        lab.sh("true").await.unwrap();
        let old = lab.secrets.clone();
        lab.secrets = secret_env(&[], "sk-live-another-0123456789");
        lab.note(Takes { daemon: true, upload_tar: true });
        let first = lab.pids()[0];
        until("the old one ended", || !runs(first)).await;
        let told = lab.sh("printf %s \"$PILL_SANDBOX_CREDENTIAL\" | wc -c").await.unwrap();
        assert_eq!((told.stdout.trim(), lab.pids().len()), ("26", 2));
        call(&lab.provider, &lab.plugin, &["count"], &old, &[], SOON, None).await.unwrap();
        assert_eq!((lab.lines("cli").len(), lab.pids().len()), (1, 2));

        // Upgraded in place.
        lab.put("pill-sandbox-lab", &format!("{PLUGIN}\n"));
        lab.sh("true").await.unwrap();
        assert_eq!(lab.pids().len(), 3);
        // It takes none any more.
        lab.note(Takes { daemon: false, upload_tar: true });
        until("ended", || lab.pids().into_iter().all(|pid| !runs(pid))).await;
        lab.sh("true").await.unwrap();
        assert_eq!((lab.lines("cli").len(), lab.pids().len()), (2, 3));

        // Forgotten, its secret kept no more.
        lab.note(Takes { daemon: true, upload_tar: true });
        lab.sh("true").await.unwrap();
        assert_eq!(lab.pids().len(), 4);
        lab.pool.forget(&lab.provider);
        until("ended", || lab.pids().into_iter().all(|pid| !runs(pid))).await;
        assert_eq!(takes(&lab.provider, &lab.plugin, &lab.secrets), Takes::default());
    }

    /// None is left running: not once its hub lets its daemons go, nor one
    /// nobody asks anything.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn no_daemon_outlives_its_hub_or_its_use() {
        let mut lab = Lab::new("outlives", Times::default());
        lab.sh("true").await.unwrap();
        assert!(runs(lab.pids()[0]));
        lab.pool = Arc::default();
        until("ended with its pool", || !runs(lab.pids()[0])).await;
        assert_eq!(takes(&lab.provider, &lab.plugin, &lab.secrets), Takes::default());

        let lab = Lab::new("idle", Times { idle: Duration::from_millis(400), ..Times::default() });
        lab.sh("sleep 1").await.unwrap();
        assert!(runs(lab.pids()[0]), "never while it is asked something");
        until("let go", || !runs(lab.pids()[0])).await;
        lab.sh("true").await.unwrap();
        assert_eq!(lab.pids().len(), 2, "and started again when it is asked");
    }

    /// Neither side takes a line longer than any may be: a request that long
    /// is run as a command, and a daemon that writes one is ended.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_line_too_long_is_neither_sent_nor_taken() {
        let lab = Lab::new("long", Times::default());
        let big = vec![b'x'; MAX_LINE_BYTES / 4 * 3];
        let called = lab.call(&["exec", "--", "sb-1", "wc", "-c"], SOON, Some(big.clone())).await.unwrap();
        assert_eq!((called.stdout.trim(), lab.lines("cli").len()), (big.len().to_string().as_str(), 1));
        let why = lab.call(&["exec", "--", "sb-1", "long"], SOON, None).await.unwrap_err();
        assert!(why.contains("its daemon ended"), "{why}");
        until("ended", || !runs(lab.pids()[0])).await;
        assert_eq!(lab.sh("echo on").await.unwrap().stdout, "on\n");
        let much = lab.sh("head -c 4194305 /dev/zero").await.unwrap_err();
        assert!(much.ends_with("exec printed more than 4 MiB"), "{much}");
    }

    /// An answer that holds its secret is one a command printed it in:
    /// redacted, and dropped, however it is written.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_answer_that_holds_its_secret_is_dropped() {
        let lab = Lab::new("leaks", Times::default());
        for how in ["plain", "escaped", "error"] {
            lab.put("leaks", how);
            let called = lab.call(&["count"], SOON, None).await.unwrap();
            assert!(called.leaked && !format!("{called:?}").contains(SECRET), "{how}: {called:?}");
            let why = sandboxes::answer_err(called, "count").unwrap_err();
            assert_eq!((why.leaked, why.code.as_deref()), if how == "error" { (false, Some("unauthorized")) } else { (true, None) }, "{how}: {why:?}");
        }
        lab.lift("leaks");
        let printed = lab.sh("echo \"k=$PILL_SANDBOX_CREDENTIAL\"; echo \"$PILL_SANDBOX_CREDENTIAL\" >&2").await.unwrap();
        assert_eq!((printed.leaked, printed.stdout.as_str(), printed.stderr.as_str()), (true, "k=[redacted]\n", "[redacted]\n"));
        assert!(lab.lines("cli").is_empty());
    }

    /// A short secret whose letters are in what a command printed only as
    /// base64 writes it is no secret printed: one it did print is.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_secret_is_looked_for_in_what_a_command_printed_not_in_its_base64() {
        let mut lab = Lab::new("short", Times::default());
        lab.secrets = secret_env(&[], "aGVs");
        lab.note(Takes { daemon: true, upload_tar: true });
        assert!(crate::pictures::base64_encode(b"hello\n").contains("aGVs"));
        let called = lab.sh("echo hello; echo hello >&2").await.unwrap();
        assert_eq!((called.leaked, called.stdout.as_str(), called.stderr.as_str()), (false, "hello\n", "hello\n"));
        let called = lab.sh("echo aGVs; echo hello").await.unwrap();
        assert_eq!((called.leaked, called.stdout.as_str()), (true, "[redacted]\nhello\n"));
        assert!(lab.lines("cli").is_empty());
    }

    /// Its caller gone, one that answers nothing any more is ended as soon as
    /// it would be with one, and what it was given is not kept for it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_daemon_that_answers_nothing_is_ended_though_nobody_waits() {
        let quick = Duration::from_millis(300);
        let lab = Lab::new("wedged-alone", Times { grace: quick, ping: quick, ..Times::default() });
        let archive = lab.dir.join("a.tar");
        lab.put("a.tar", "a");
        lab.put("tar-slow", "");
        let tar = TarUpload { archive: &archive, dest: "/w", compression: TarCompression::None, sha256: None };
        tokio::select! {
            came = async { tokio::join!(upload_tar(&lab.provider, &lab.plugin, &lab.secrets, "sb-1", &tar, SOON * 3), lab.call(&["exec", "--", "sb-1", "wedge"], SOON * 3, None)) } => panic!("{came:?}"),
            () = until("asked", || lab.lines("asked").len() == 2) => {}
        }
        assert_eq!(lab.staged().len(), 1);
        // Sooner than either is forgotten.
        until("ended", || !runs(lab.pids()[0]) && lab.staged().is_empty()).await;
        assert_eq!(lab.sh("echo on").await.unwrap().stdout, "on\n");
        assert_eq!((lab.pids().len(), lab.lines("cli").len()), (2, 0));
    }

    /// One that answers nothing any more, a cancel and a `ping` least of
    /// all, is ended, and the next to ask starts another.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_daemon_that_answers_nothing_is_ended() {
        let quick = Duration::from_millis(300);
        let lab = Lab::new("wedged", Times { grace: quick, ping: quick, ..Times::default() });
        let why = lab.call(&["exec", "--", "sb-1", "wedge"], Duration::from_secs(1), None).await.unwrap_err();
        assert!(why.contains("did not answer within 1 s"), "{why}");
        until("ended", || !runs(lab.pids()[0])).await;
        assert_eq!(lab.sh("echo on").await.unwrap().stdout, "on\n");
        assert_eq!((lab.pids().len(), lab.lines("cli").len()), (2, 0));
    }

    /// A daemon reads an archive of the upload's own, there until it answers
    /// and removed then, even once its caller let go of both. Run as a
    /// command, the plugin is named the caller's.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_archive_is_there_until_its_upload_is_answered() {
        let lab = Lab::new("archive", Times::default());
        let archive = lab.dir.join("job_1.tgz");
        let dest = lab.dir.join("boxes/sb-1/deep/er").to_string_lossy().into_owned();
        std::fs::create_dir_all(lab.dir.join("src")).unwrap();
        lab.put("src/a.txt", "a");
        assert!(std::process::Command::new("tar").arg("-czf").arg(&archive).arg("-C").arg(lab.dir.join("src")).arg("a.txt").status().unwrap().success());
        let size = std::fs::metadata(&archive).unwrap().len();
        let tar = TarUpload { archive: &archive, dest: &dest, compression: TarCompression::Gzip, sha256: None };
        let send = || lab.send(&tar, SOON);
        let done = send().await.unwrap();
        assert_eq!((done.code, &done.out["bytes_uploaded"]), (Some(0), &json!(size)));
        assert_eq!(std::fs::read_to_string(Path::new(&dest).join("a.txt")).unwrap(), "a");
        let asked: Value = serde_json::from_str(&lab.lines("tars")[0]).unwrap();
        let read = Path::new(asked["source_path"].as_str().unwrap()).file_name().unwrap().to_string_lossy().into_owned();
        assert!(read.starts_with("job_1.tgz.") && asked["dest"] == dest.as_str() && asked["compression"] == "gzip", "{asked}");
        assert!(lab.staged().is_empty() && archive.exists());

        lab.put("tar-slow", "");
        tokio::select! {
            done = send() => panic!("{done:?}"),
            () = until("asked", || lab.lines("tars").len() == 2) => {}
        }
        std::fs::remove_file(&archive).unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(lab.staged().len(), 1, "it has not answered yet");
        lab.lift("tar-slow");
        until("removed", || lab.staged().is_empty()).await;
        assert_eq!(lab.lines("tars-done"), [size.to_string(), size.to_string()], "read whole, once its caller was gone");

        std::fs::write(&archive, "").unwrap();
        lab.note(Takes { daemon: false, upload_tar: true });
        let _ = send().await.unwrap();
        assert_eq!(lab.lines("cli"), [format!("upload-tar -- sb-1 --dest {dest} --compression gzip --file {}", archive.display())]);
    }

    /// A job that began with a secret replaced since is still one of its
    /// hub's bulk uploads, though it is asked nothing whole any more; not
    /// once its provider is let go of, nor for another program or provider.
    #[test]
    fn a_job_keeps_its_hubs_bulk_bound_past_its_secret() {
        let bulk = Arc::new(BulkUploadLimiter::new(2));
        let pool = Arc::new(DaemonPool::default().with_bulk_uploads(Arc::clone(&bulk)));
        let (provider, program) = (format!("sbx-rotated-{}", std::process::id()), Path::new("/opt/mock/pill-sandbox-rotated"));
        let (old, new) = (secret_env(&[], "old-key"), secret_env(&[], "new-key"));
        let all = Takes { daemon: true, upload_tar: true };
        let bound = |provider: &str, program: &Path, secrets: &[(String, String)]| bulk_uploads(provider, program, secrets).is_some_and(|of| Arc::ptr_eq(&of, &bulk));
        assert!(!bound(&provider, program, &old), "noted by none");
        pool.note(&provider, program, &old, all);
        assert!(bound(&provider, program, &old));

        pool.note(&provider, program, &new, all);
        assert!(bound(&provider, program, &new) && bound(&provider, program, &old));
        assert!(!takes(&provider, program, &old).upload_tar, "its own route is gone");
        assert!(!bound(&provider, Path::new("/opt/mock/pill-sandbox-another"), &old) && !bound("sbx-another", program, &old));

        pool.forget(&provider);
        assert!(!bound(&provider, program, &old) && !bound(&provider, program, &new));
        pool.note(&provider, program, &new, all);
        pool.leave(&provider);
        assert!(!bound(&provider, program, &old) && !bound(&provider, program, &new));
    }

    /// A provider whose `upload_tar` hung is sent no archive for a while,
    /// longer each time it hangs again, asked by one alone in between (by the
    /// next at once where that one ends early), until one is unpacked there
    /// or its plugin is another. Calls that hang together, and one let go of
    /// as its time is up, count once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_upload_that_hangs_is_not_asked_again_for_a_while() {
        const GIVEN: Duration = Duration::from_secs(1);
        for daemon in [true, false] {
            let lab = Lab::new("tar-hangs", Times { tar_least: Duration::ZERO, grace: Duration::from_millis(100), ..Times::default() });
            let plain = Takes { daemon, upload_tar: true };
            lab.note(plain);
            let (archive, dest) = (lab.dir.join("a.tar"), lab.dir.join("boxes/sb-1/w").to_string_lossy().into_owned());
            assert!(std::process::Command::new("tar").arg("-cf").arg(&archive).arg("-C").arg(&lab.dir).arg("pill-sandbox-lab").status().unwrap().success());
            let tar = TarUpload { archive: &archive, dest: &dest, compression: TarCompression::None, sha256: None };
            let send = |within| lab.send(&tar, within);
            let now = || takes(&lab.provider, &lab.plugin, &lab.secrets);
            let times = || held(&lab.pool.hung).values().map(|hung| hung.times).collect::<Vec<_>>();
            let waits = || held(&lab.pool.hung).values().map(|hung| hung.again_at.duration_since(hung.counted)).next().unwrap();
            let over = || held(&lab.pool.hung).values_mut().for_each(|hung| hung.again_at = Instant::now());
            assert_eq!(now(), plain);

            lab.put("tar-slow", "");
            let (one, two) = tokio::join!(send(GIVEN * 2), send(GIVEN * 2));
            assert!(one.is_err() && two.is_err(), "{one:?} {two:?}");
            assert_eq!((now(), times()), (Takes { daemon, upload_tar: false }, vec![1]), "daemon {daemon}");
            assert_eq!(waits(), Times::default().tar_pass_over);
            // What it says of itself is read again meanwhile.
            lab.note(plain);
            assert!(!now().upload_tar);

            // Asked again after that, by one alone.
            over();
            assert_eq!(now(), plain);
            tokio::select! {
                came = send(SOON) => panic!("{came:?}"),
                () = until("no other asks", || !now().upload_tar) => {}
            }
            assert_eq!((now(), times()), (plain, vec![1]), "let go of early: says nothing, and the next asks at once");
            // Refused early is no answer either.
            lab.put("tar-says", "network");
            assert_eq!(send(SOON).await.unwrap().code, Some(1));
            assert_eq!((now(), times()), (plain, vec![1]), "daemon {daemon}");
            // Within a pause nothing is sent, and it goes on.
            held(&lab.pool.hung).values_mut().for_each(|hung| hung.again_at = Instant::now() + SOON);
            let sent = lab.lines("tars").len();
            assert!(upload_tar(&lab.provider, &lab.plugin, &lab.secrets, "sb-1", &tar, GIVEN * 2).await.is_none());
            assert_eq!((now().upload_tar, lab.lines("tars").len()), (false, sent));
            lab.lift("tar-says");
            over();
            {
                // Let go of once nearly all its time is spent, counted from
                // when it has begun (it has by its first look), and looked at
                // no more then: a busy machine may look late, when it would
                // have ended by itself.
                use std::future::Future as _;
                let mut sent = std::pin::pin!(send(GIVEN * 2));
                let ended = std::future::poll_fn(|cx| std::task::Poll::Ready(sent.as_mut().poll(cx).is_ready())).await;
                assert!(!ended && !now().upload_tar, "it asks again");
                tokio::select! {
                    biased;
                    () = tokio::time::sleep(GIVEN * 2 - Duration::from_millis(100)) => {}
                    came = &mut sent => panic!("{came:?}"),
                }
            }
            assert_eq!((now().upload_tar, times()), (false, vec![2]), "let go of as its time was up");
            assert_eq!(waits(), Times::default().tar_pass_over * 2);

            // Another plugin in its place is asked at once.
            lab.put("pill-sandbox-lab", &format!("{PLUGIN}\n"));
            assert_eq!(now(), plain);
            lab.lift("tar-slow");
            assert_eq!(send(SOON).await.unwrap().code, Some(0));
            assert_eq!((now(), times()), (plain, Vec::new()), "unpacked: forgotten");
        }
    }

    /// However many come together as a hung provider's pause ends, one alone
    /// is sent there, and the next once that one says nothing.
    #[test]
    fn of_uploads_that_begin_together_one_alone_asks_again() {
        let lab = Lab::new("tar-together", Times { tar_least: Duration::ZERO, ..Times::default() });
        lab.hang();
        assert!(lab.begin(SOON).is_none());
        let together = std::sync::Barrier::new(8);
        for round in 0..100 {
            held(&lab.pool.hung).values_mut().for_each(|hung| hung.again_at = Instant::now());
            // Each kept until all have begun: none asks in another's place.
            let begun: Vec<Option<TarCall>> = std::thread::scope(|s| {
                let each: Vec<_> = (0..8).map(|_| s.spawn(|| { together.wait(); lab.begin(SOON) })).collect();
                each.into_iter().map(|one| one.join().unwrap()).collect()
            });
            let asks: Vec<_> = begun.iter().flatten().map(|call| call.asks_until.is_some()).collect();
            assert_eq!(asks, [true], "round {round}");
        }
    }

    /// One that asks a hung provider again and ends with no answer leaves the
    /// pause that another's hanging began meanwhile as it is.
    #[test]
    fn one_that_asks_again_ends_no_pause_begun_since() {
        let lab = Lab::new("tar-since", Times { tar_least: Duration::ZERO, ..Times::default() });
        let again_at = || held(&lab.pool.hung).values().map(|hung| hung.again_at).next().unwrap();
        let given = Duration::from_millis(50);
        // On its way since before any was known to hang.
        let late = lab.begin(given).unwrap();
        lab.hang();
        held(&lab.pool.hung).values_mut().for_each(|hung| hung.again_at = Instant::now());
        let asks = lab.begin(SOON).unwrap();
        assert_eq!(asks.asks_until, Some(again_at()));
        std::thread::sleep(given);
        drop(late);
        let pause = again_at();
        assert_ne!(asks.asks_until, Some(pause), "a pause of its own");
        drop(asks);
        assert_eq!(again_at(), pause);
        assert!(lab.begin(SOON).is_none() && !takes(&lab.provider, &lab.plugin, &lab.secrets).upload_tar);
    }

    /// Too little time for its archive says nothing of a provider, nor does
    /// a refusal: the next is sent whole there as well.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_upload_given_too_little_time_or_refused_is_asked_again() {
        let lab = Lab::new("tar-short", Times { grace: Duration::from_millis(100), ..Times::default() });
        let archive = lab.dir.join("a.tar");
        lab.put("a.tar", "a");
        let tar = TarUpload { archive: &archive, dest: "/w", compression: TarCompression::None, sha256: None };
        let send = |within| lab.send(&tar, within);
        lab.put("tar-slow", "");
        assert!(send(Duration::from_secs(1)).await.is_err());
        lab.lift("tar-slow");
        lab.put("tar-says", "network");
        assert_eq!(send(SOON * 3).await.unwrap().code, Some(1));
        assert!(held(&lab.pool.hung).is_empty() && takes(&lab.provider, &lab.plugin, &lab.secrets).upload_tar);
    }

    /// Where an archive can have no other name it is copied, for the hub
    /// alone to read; where nothing may be put beside it, into a folder that
    /// is the hub's alone. Neither is left behind.
    #[test]
    fn an_archive_is_copied_for_the_hub_alone() {
        use std::io::{Error, ErrorKind};
        use std::os::unix::fs::PermissionsExt;
        let lab = Lab::new("staged", Times::default());
        let archive = lab.dir.join("a.tgz");
        lab.put("a.tgz", "whole");
        std::fs::set_permissions(&archive, std::fs::Permissions::from_mode(0o644)).unwrap();
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let no_link = |_: &Path, _: &Path| Err(Error::from(ErrorKind::CrossesDevices));

        // The first name taken, another is.
        let tried = Mutex::new(Vec::new());
        let taken_once = |path: &Path| {
            held(&tried).push(path.to_path_buf());
            if held(&tried).len() == 1 { Err(Error::from(ErrorKind::AlreadyExists)) } else { new_private(path) }
        };
        let staged = Staged::put(&archive, no_link, taken_once).unwrap();
        let tried = held(&tried).clone();
        assert!(tried.len() == 2 && tried[0] != tried[1]);
        assert_eq!((staged.file.parent(), mode(&staged.file)), (Some(lab.dir.as_path()), 0o600));
        assert_eq!(std::fs::read_to_string(&staged.file).unwrap(), "whole");
        drop(staged);
        assert!(lab.staged().is_empty());

        for denied in [ErrorKind::PermissionDenied, ErrorKind::ReadOnlyFilesystem] {
            let not_beside = |path: &Path| if path.starts_with(&lab.dir) { Err(Error::from(denied)) } else { new_private(path) };
            let staged = Staged::put(&archive, no_link, not_beside).unwrap();
            let folder = staged.file.parent().unwrap().to_path_buf();
            assert_eq!((mode(&folder), mode(&staged.file)), (0o700, 0o600));
            assert_eq!(std::fs::read_to_string(&staged.file).unwrap(), "whole");
            drop(staged);
            assert!(!folder.exists());
        }
        // Any other trouble is said, not worked around.
        let full = |_: &Path| Err(Error::from(ErrorKind::StorageFull));
        assert_eq!(Staged::put(&archive, no_link, full).err().map(|err| err.kind()), Some(ErrorKind::StorageFull));

        // Never through a link that waits there.
        let link = lab.dir.join("link");
        std::os::unix::fs::symlink(&archive, &link).unwrap();
        assert_eq!(new_private(&link).unwrap_err().kind(), ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(&archive).unwrap(), "whole");
    }

    /// What is let go of before it was written is never written, nor its
    /// cancel: nothing is run for nobody. What was written is cancelled.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_is_let_go_of_before_it_was_written_never_is() {
        let asked = Asked::default();
        let wait = |id, sent| {
            let (tell, answer) = oneshot::channel();
            held(&asked.now).each.insert(id, Waiting { method: "exec", sent, tell });
            answer
        };
        let (mut waits, mut sent) = (wait(1, false), wait(2, true));
        assert!(asked.unsend(1) && !asked.unsend(2) && !asked.unsend(3));
        assert_eq!(waits.try_recv().unwrap().err(), Some(Missed::Unsent));
        assert!(sent.try_recv().is_err(), "it may have been read");
        assert!(!asked.sending(Some(1)) && asked.sending(Some(2)));

        // Behind a line longer than a pipe holds, and a daemon slow to read it.
        let lab = Lab::new("unsent", Times::default());
        let daemon = Daemon::start(&lab.plugin, &lab.secrets, Times::default()).await.unwrap();
        let _stuck = daemon.write("exec", json!({ "command": ["stuck"] }), SOON).unwrap();
        until("stuck", || lab.lines("turned").len() == 1).await;
        let _long = daemon.write("exec", json!({ "command": ["x".repeat(1 << 20)] }), SOON).unwrap();
        let (last, mut answer) = daemon.write("create", json!({}), SOON).unwrap();
        daemon.cancel(last);
        assert_eq!(answer.try_recv().unwrap().err(), Some(Missed::Unsent));
        let queued = held(&daemon.asked.now).queued;
        assert!(queued < (1 << 20) + 4096, "no cancel of it is queued: {queued}");
    }

    /// A daemon that reads nothing more of what is written to it is ended
    /// once that has lasted, with nobody out of time yet: what it never got is
    /// run as a command, in the time its caller has left.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_daemon_that_reads_nothing_more_is_ended_and_what_waits_is_run() {
        let lab = Lab::new("unread", Times { unread: Duration::from_secs(2), ..Times::default() });
        let long = SOON * 3;
        let waits = || held(&lab.pool.each).values().any(|keeper| keeper.now.try_lock().is_ok_and(|now| now.daemon.as_ref().is_some_and(|daemon| held(&daemon.asked.now).queued > 1 << 20)));
        let (stuck, fed, made) = tokio::join!(
            lab.call(&["exec", "--", "sb-1", "stuck"], long, None),
            async {
                until("stuck", || lab.lines("turned").len() == 1).await;
                lab.call(&["exec", "--", "sb-1", "wc", "-c"], long, Some(vec![b'x'; 1 << 20])).await
            },
            async {
                // Behind the long one, which no pipe holds whole.
                until("the long one is being written", waits).await;
                lab.create(long).await
            }
        );
        assert!(stuck.unwrap_err().contains("(unexpected eof)"), "it may have been done");
        assert_eq!(fed.unwrap().stdout.trim(), (1 << 20).to_string(), "cut short on its way, it was not");
        assert_eq!(made.unwrap().out["state"], "running");
        assert_eq!(lab.lines("made").len(), 1, "once");
        until("ended", || !runs(lab.pids()[0])).await;
        assert_eq!(lab.lines("cli").len(), 2);
    }

    /// A line is written whole however slowly it is read, so long as it is.
    #[tokio::test(start_paused = true)]
    async fn a_line_read_slowly_is_written_whole_and_one_not_read_is_not() {
        use tokio::io::AsyncReadExt;
        let most = Duration::from_secs(10);
        let (mut to, mut from) = tokio::io::duplex(4);
        let read = tokio::spawn(async move {
            let mut got = Vec::new();
            while got.len() < 20 {
                tokio::time::sleep(Duration::from_secs(9)).await;
                let mut some = [0u8; 4];
                from.read_exact(&mut some).await.unwrap();
                got.extend(some);
            }
            (got, from)
        });
        assert_eq!(write_line(&mut to, &[7u8; 20], most).await, Ok(()));
        let (got, from) = read.await.unwrap();
        assert_eq!(got, [7u8; 20]);
        assert_eq!(write_line(&mut to, &[7u8; 20], most).await, Err(Unwritten { why: "reads nothing any more", whole: false }));
        drop(from);
        assert_eq!(write_line(&mut to, &[7u8; 20], most).await, Err(Unwritten { why: "closed its stdin", whole: false }));
    }

    /// A pipe that takes all it is given, and then fails to pass it on, or
    /// never does.
    struct Unpassed {
        fails: bool,
    }

    impl AsyncWrite for Unpassed {
        fn poll_write(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>, bytes: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
            std::task::Poll::Ready(Ok(bytes.len()))
        }

        fn poll_flush(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
            if self.fails { std::task::Poll::Ready(Err(std::io::ErrorKind::BrokenPipe.into())) } else { std::task::Poll::Pending }
        }

        fn poll_shutdown(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
    }

    /// A line taken whole may be read, whatever came after: it is said so, and
    /// never waited on for good. What asked it is not told it was never sent.
    #[tokio::test(start_paused = true)]
    async fn a_line_taken_whole_and_not_passed_on_may_have_been_read() {
        for (fails, why) in [(true, "closed its stdin"), (false, "reads nothing any more")] {
            assert_eq!(write_line(&mut Unpassed { fails }, b"{}\n", Duration::from_secs(10)).await, Err(Unwritten { why, whole: true }));
        }
        let asked = Asked::default();
        let (tell, mut answer) = oneshot::channel();
        held(&asked.now).each.insert(1, Waiting { method: "exec", sent: false, tell });
        assert!(asked.sending(Some(1)));
        asked.wrote(&Outgoing { id: Some(1), line: b"{}\n".to_vec() }, true);
        asked.end("closed its stdin");
        assert_eq!(answer.try_recv().unwrap().err(), Some(Missed::Lost));
    }

    /// A provider removed has its daemon ended at once, and no other is
    /// started for what is still asked of it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_removed_providers_daemon_is_ended_and_none_started_again() {
        let lab = Lab::new("left", Times::default());
        assert_eq!(lab.sh("echo on").await.unwrap().stdout, "on\n");
        let pid = lab.pids()[0];
        lab.pool.leave(&lab.provider);
        until("ended", || !runs(pid)).await;
        assert!(held(&lab.pool.each).is_empty());
        // Asked again, to destroy what is left there.
        lab.note(Takes { daemon: true, upload_tar: true });
        assert_eq!(takes(&lab.provider, &lab.plugin, &lab.secrets), Takes { daemon: false, upload_tar: true });
        assert_eq!(lab.sh("echo still").await.unwrap().stdout, "still\n");
        assert_eq!((lab.pids().len(), lab.lines("cli").len()), (1, 1));
        // A secret let go of alone, it is had again.
        let other = Lab::new("forgot", Times::default());
        other.sh("echo on").await.unwrap();
        other.pool.forget(&other.provider);
        other.note(Takes { daemon: true, upload_tar: true });
        other.sh("echo on").await.unwrap();
        assert_eq!(other.pids().len(), 2);
    }

    /// What a daemon warns of on its stderr as it is asked to keep a sandbox
    /// running longer names that sandbox, though it does not; nothing else it
    /// says there does.
    #[tokio::test]
    async fn a_warning_of_a_renewal_names_its_sandbox() {
        let asked = Arc::new(Asked::default());
        let ask = |id: u64, sandbox: &str| {
            let (tell, _) = oneshot::channel();
            let mut now = held(&asked.now);
            now.each.insert(id, Waiting { method: "resume", sent: true, tell });
            now.resumes.push((id, sandbox.to_owned(), None));
        };
        let said = |text: &'static str| {
            let asked = asked.clone();
            async move {
                let lines = Mutex::new(Vec::new());
                hear_stderr(text.as_bytes(), "/p/lab".into(), vec!["hush-hush".into()], Arc::default(), asked, |line| held(&lines).push(line)).await;
                lines.into_inner().unwrap()
            }
        };
        assert_eq!(said("up\n").await, ["pill-hub: /p/lab's daemon: up"]);
        ask(1, "sb-b");
        ask(2, "sb-a");
        assert_eq!(said("warning: hush-hush not moved on\n").await, ["pill-hub: /p/lab's daemon (asked to keep running or wake sb-a, sb-b): warning: [redacted] not moved on"]);
        // Answered: what it said just before may still come.
        asked.hear(br#"{"id":1,"ok":true,"result":{"state":"running"}}"#, &[]);
        assert_eq!(asked.resumes(), ["sb-a", "sb-b"]);
        held(&asked.now).resumes.iter_mut().filter(|(id, ..)| *id == 1).for_each(|r| r.2 = Instant::now().checked_sub(SAID_LATE));
        assert_eq!(asked.resumes(), ["sb-a"]);
        // Let go of unanswered, it is no more asked.
        held(&asked.now).each.remove(&2);
        assert!(asked.resumes().is_empty() && held(&asked.now).resumes.is_empty());
    }
}
