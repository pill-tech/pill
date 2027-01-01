//! The gateway as it runs: its threads, and what each one does.
//!
//! - One **accept thread** for each address. It does nothing but accept,
//!   note the time, and hand the connection on. The time a request takes is
//!   counted from that note, so time spent waiting for a busy worker shows
//!   in the record and is not mistaken for nothing.
//! - **Workers**. Each is one thread with one loop of its own, and carries
//!   the requests handed to it from start to end.
//! - The **watch thread** ([`crate::watch`]) keeps every deadline and
//!   every worker's beat from outside the workers.
//! - The **liveness thread** ([`crate::live`]) answers on its own address.
//! - The **ledger thread** ([`crate::ledger`]) writes what was used and
//!   tells the hub what changed.
//!
//! The gateway listens only on the addresses it is given. It has no
//! default address.

use std::collections::HashMap;
use std::convert::Infallible;
use std::io;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use pill_proto::{AccountState, IdGen, Millis};
use serde::{Deserialize, Serialize};
use socket2::{Domain, Protocol, SockRef, Socket, TcpKeepalive, Type};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, ReadBuf};
use tokio::sync::mpsc::unbounded_channel;

use crate::credentials::Keeper;
use crate::subscription::Via;
use crate::format::{self, Format};
use crate::heap::MemoryView;
use crate::hub::{Hub, ModelState};
use crate::ledger::{Ledger, Note};
use crate::link::{GatewayLink, LinkView};
use crate::pick::{model_states, spent_lock, Rules};
use crate::relay;
use crate::upstream::{self, Client, READ_BUFFER};
use crate::waits::Waits;
use crate::watch::{Accepted, Beat, Carried, Release, SockId, Started, Watch, WorkerId, WorkerView};

/// How often a worker's loop marks that it ran while it carries a request.
const BEAT: Duration = Duration::from_millis(25);
/// How often, at most, one that carries none does ([`idle_beat`]). A loop
/// marks each time it wakes too, so one woken and then held is counted
/// from its waking, never from the last of these.
const IDLE_BEAT: Duration = Duration::from_millis(500);
/// How often model states are worked out again with nothing having happened.
const RECHECK: Duration = Duration::from_secs(1);
/// How long the hub is given to take what was recorded, when asked for.
const SETTLE: Duration = Duration::from_secs(5);
/// How long the hub is given, as the gateway stops, to hear that it listens
/// nowhere before its ports are let go of. With [`SETTLE`], less than the
/// hub gives a gateway to stop before it kills it.
const WITHDRAW: Duration = Duration::from_secs(2);
/// How long a caller still sending when its connection ends is read from
/// before the socket is closed ([`read_out`]).
const LINGER: Duration = Duration::from_millis(500);
/// The most read from it meanwhile.
const LINGER_MOST: usize = 4 * 1024 * 1024;

/// How the gateway is set up.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// The addresses model requests are taken on. There is no default: the
    /// gateway listens only where it is told to. Each must be bound, or the
    /// gateway does not start.
    pub listen: Vec<SocketAddr>,
    /// Addresses model requests are taken on too, where they can be had:
    /// one that cannot be bound (another program holds it) is said loudly
    /// and passed over, and the gateway serves on `listen` all the same.
    /// Which were passed over, and why, is in [`Gateway::failed_optional`]
    /// and is told to the hub over the link.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub listen_optional: Vec<SocketAddr>,
    /// The address liveness is answered on.
    pub live: Option<SocketAddr>,
    /// The name of the secret a liveness caller must send.
    pub live_token: String,
    /// How many workers. 0: one for each processor, eight at most.
    pub workers: usize,
    /// The largest request body taken.
    pub max_request_bytes: usize,
    /// A request no larger than this is held whole, and so can be sent to
    /// an account again, or to another. A larger one is passed on as it
    /// arrives, and can be sent once.
    pub hold_request_bytes: usize,
    /// Files of certificates, in PEM, trusted besides the system's when an
    /// account's address is reached over TLS.
    ///
    /// Each is trusted as a root (`crate::tls`, rustls). A certificate the
    /// address signs itself is accepted only if it is a server's:
    /// `basicConstraints=CA:FALSE` (not `openssl req -x509`'s default
    /// `CA:TRUE`) and a `subjectAltName` naming the address (`DNS:<host>` or
    /// `IP:<address>`; a common name alone is not taken). Otherwise trust the
    /// separate CA that signed the address's certificate. A request refused
    /// for either says so in plain words.
    pub trusted_certificates: Vec<PathBuf>,
    /// A worker whose loop has not run for this long is replaced.
    pub stuck_after_ms: u64,
    /// Records are written when this many are waiting,
    pub batch: usize,
    /// or when this long has passed.
    pub batch_every_ms: u64,
    /// How many notes may wait to be written. More than this are dropped
    /// and counted.
    pub queue: usize,
    pub waits: Waits,
    pub rules: Rules,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            listen: Vec::new(),
            listen_optional: Vec::new(),
            live: None,
            live_token: String::new(),
            workers: 0,
            max_request_bytes: 64 * 1024 * 1024,
            hold_request_bytes: 4 * 1024 * 1024,
            trusted_certificates: Vec::new(),
            stuck_after_ms: 2_000,
            batch: 256,
            batch_every_ms: 500,
            queue: 65_536,
            waits: Waits::default(),
            rules: Rules::default(),
        }
    }
}

/// An address in [`Config::listen_optional`] the gateway could not listen
/// on, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailedListener {
    pub addr: SocketAddr,
    pub error: String,
}

/// The time now, as the record counts it.
pub(crate) fn wall_now() -> Millis {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as Millis)
        .unwrap_or(0)
}

// -------------------------------------------------------------------- stats

#[derive(Default)]
pub(crate) struct Stats {
    pub accepted: AtomicU64,
    pub requests: AtomicU64,
    pub in_flight: AtomicUsize,
    pub answers_under_way: AtomicUsize,
    pub held_now: AtomicUsize,
    pub held_most: AtomicUsize,
}

/// What the gateway says about itself. Counters only.
#[derive(Clone, Debug, Serialize)]
pub struct Snapshot {
    pub ok: bool,
    pub workers: Vec<WorkerSnapshot>,
    /// Connections accepted since the start.
    pub accepted: u64,
    /// Requests begun since the start.
    pub requests: u64,
    /// Requests being worked on now.
    pub in_flight: usize,
    /// Answers being passed on now.
    pub answers_under_way: usize,
    /// Bytes of answers read from providers and not yet passed on, now.
    pub held_now: usize,
    /// The most that was ever held at once.
    pub held_most: usize,
    /// Sockets the watch closed because their time was up.
    pub closed_at_deadline: u64,
    /// Workers given up on and replaced.
    pub workers_replaced: u64,
    /// Notes dropped because the ledger's queue was full.
    pub notes_dropped: u64,
    /// The link to the hub, where the gateway has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<LinkView>,
    /// Addresses of [`Config::listen_optional`] that could not be had.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub failed_optional: Vec<FailedListener>,
    /// The allocator's bytes in use and bytes held, and the process's
    /// bytes in memory. Said at the liveness address, where the allocator
    /// can be asked, and only there: it is not a counter, it is worked out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<MemoryView>,
}

#[derive(Clone, Debug, Serialize)]
pub struct WorkerSnapshot {
    pub slot: usize,
    pub beat_age_ms: u64,
    pub replaced: u64,
    pub sockets: usize,
}

impl From<WorkerView> for WorkerSnapshot {
    fn from(view: WorkerView) -> Self {
        Self {
            slot: view.slot,
            beat_age_ms: view.beat_age_ms,
            replaced: view.replaced,
            sockets: view.sockets,
        }
    }
}

// -------------------------------------------------------------------- board

/// Three 429s on one account and model within a minute, while the
/// provider's quota reads free, mean its quota figures are not to be
/// trusted for now: the pair is locked for [`STRIKE_LOCK_MS`].
pub const STRIKES: usize = 3;
/// The minute those 429s are counted within ([`Board::strike`]).
pub const STRIKE_WINDOW_MS: Millis = 60_000;
/// How long the pair is locked once they come.
pub const STRIKE_LOCK_MS: Millis = 15 * 60_000;

/// What the gateway remembers between requests and may lose at a restart:
/// which accounts have stopped answering, how often in a row each was told
/// to try later, and the model states it last told the hub.
///
/// Each call is given the time, and the rules where it needs them: none
/// reads the clock or a socket. So a test can make one with
/// [`Board::default`] and drive it on a clock of its own, as the gateway
/// drives it on the wall clock.
#[derive(Default)]
pub struct Board {
    inner: Mutex<BoardInner>,
    /// Woken whenever an account's trial ([`Trial`]) changes so a request
    /// parked behind it may go: its canary answered or let go, its canary
    /// failed and shut it (those parked look for another account), a probe
    /// opened it again, or it ended.
    pub(crate) trial_changed: tokio::sync::Notify,
    /// Told when an address is found not answering, by a request or by a
    /// probe: the worker that sends probes works out when the next is due
    /// ([`Board::probes_due`]).
    pub(crate) probes_moved: tokio::sync::Notify,
}

#[derive(Default)]
struct BoardInner {
    /// Accounts whose last sends all failed, with no answer between.
    failing: HashMap<String, Failing>,
    /// "Try later" answers in a row, by account and model.
    put_off: HashMap<(String, String), u32>,
    /// When each recent 429 came, by account and model: the strike breaker.
    strikes: HashMap<(String, String), Vec<Millis>>,
    /// 402s ("out of what it pays with") by account and model: how many in
    /// a row, and when the lock the last of them set ends. Apart from the
    /// "try later" count, so 429s do not lengthen a 402's lock or the other
    /// way round.
    spent: HashMap<(String, String), Spent>,
    told: HashMap<String, ModelState>,
    /// The gateway's own probes of addresses not answering
    /// ([`crate::reprobe`]), by account.
    probes: HashMap<String, Probe>,
    /// The last [`Probe::generation`] handed out: every probe sent gets the
    /// next, so only the latest one sent for an account says anything.
    probe_generation: u64,
    /// Accounts a probe found answering again, on trial until a real
    /// request to them answers ([`Board::admit`]).
    trials: HashMap<String, Trial>,
    /// The last [`Admit::Canary`] ticket handed out.
    canary_ticket: u64,
    /// The last [`Trial::epoch`] handed out: every trial a probe opens (or
    /// opens again) gets the next. A send is of the epoch it went in
    /// ([`Board::epoch`]); one sent before a trial opened says nothing of
    /// it ([`Board::answered`], [`Board::served`]).
    trial_epoch: u64,
}

/// An account a probe lifted ([`Board::probed`]): a probe asks only
/// whether its address answers a `GET`, not whether its sends are served.
/// So one real request (the canary) is sent to it first, and every other
/// request for it waits ([`Board::admit`]), at most as long as a short lock
/// ([`Rules::short_lock_ms`]): past that, a waiter is refused (503) with
/// nothing sent, and may send again. The canary's answer (any below 500)
/// ends the trial and the others go at once, unless the account has left
/// the address it came from: that says nothing of where it is now, and the
/// trial stays open ([`Board::answered_before_move`]). Its failure (or that
/// of any send of the trial's epoch or later: [`Board::failed`]) counts the
/// address not answering again at once and the others go to another
/// account that serves, or are refused at once where none can, never parked
/// for the next probe nor all woken to fail on it together (Track C R1
/// Minor 8). A canary still out past its due time ([`Slot::due`]), or one
/// that ended with no verdict of its address (slow, silent, out of time:
/// [`Board::canary_unjudged`]), ends the trial: the rest go together.
struct Trial {
    /// A probe opened it: a canary may go. A canary's failure shuts it
    /// until the next probe that finds the address answering; shut, the
    /// account is passed over wherever another can serve ([`Board::down`]).
    open: bool,
    /// The canary under way.
    canary: Option<Slot>,
    /// Which opening this is ([`BoardInner::trial_epoch`]): only a send of
    /// this epoch or later ends it by its answer.
    epoch: u64,
}

/// The canary under way on a trial.
#[derive(Clone, Copy)]
struct Slot {
    ticket: u64,
    /// Past this with no word from it, the trial ends ([`Board::admit`]):
    /// a canary held up (its worker wedged, an answer slower than a
    /// failover's first byte) never keeps the rest parked for longer.
    due: Millis,
}

/// What a request bound for an account is to do ([`Board::admit`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admit {
    /// No trial: it goes as any request.
    Go,
    /// It is the canary of the account's trial, by this ticket: said back
    /// with [`Board::canary_gone`] once it has gone, whatever came of it.
    Canary(u64),
    /// Another is the canary, under way until this due time: it waits for
    /// [`Board::trial_changed`], or at most until then, and asks again.
    Wait(Millis),
    /// The trial is shut: its canary failed, and the address is not
    /// answering until a later probe finds it answering again. Nothing
    /// waits on it: a request bound only for it is refused at once, never
    /// parked for a probe that may be a minute off.
    Shut,
}

/// One account's probes ([`Board::probes_due`]).
struct Probe {
    /// When the next is sent. Set past a probe's own time when one is sent,
    /// so a probe that never comes back (its worker replaced) is sent again.
    due: Millis,
    /// The wait before the next: [`Rules::probe_down_ms`], doubled after
    /// each probe up to [`Rules::probe_down_max_ms`], and only started
    /// again by a real request answered.
    wait: Millis,
    /// A probe found the address answering and lifted what was held
    /// against it, with no real request answered since: when it stops
    /// answering again, its next probe waits the longer wait.
    lifted: bool,
    /// Which probe sent is the one whose word counts
    /// ([`Board::probed`]): one sent before (its worker gone, an earlier
    /// outage) never lifts a later outage.
    generation: u64,
}

struct Spent {
    /// How many 402s in a row set a lock.
    in_a_row: u32,
    /// When the lock the last of them set ends.
    until: Millis,
}

/// What a 402 does to an account's lock for a model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpentLock {
    /// A new lock, until then.
    New(Millis),
    /// A lock set by an earlier 402 is still on, until then: this one
    /// came from a request already in flight when it was set, and changes
    /// nothing.
    Held(Millis),
}

struct Failing {
    /// How many in a row.
    count: u32,
    /// When the first of them was.
    since: Millis,
    /// Until then it is passed over where another account can serve.
    next_try: Millis,
    /// The address the last of them was at, or the last probe that did not
    /// reach the account ([`Board::probed`]): once the account has moved,
    /// an answer from there says nothing of a failure where it is now
    /// ([`Board::answered_before_move`]).
    at: String,
}

impl Board {
    /// A send of trial epoch `sent` ([`Board::epoch`]) to the account, at
    /// `address`, got no answer, or its provider failed. Returns true when
    /// that changes whether its address counts as answering. It always
    /// counts against the address; a send that went before the account's
    /// trial opened (one already under way when its probe lifted it, failing
    /// only now) says nothing of that trial: it is left open, its canary
    /// still out.
    pub fn failed(&self, account: &str, address: &str, now: Millis, rules: &Rules, sent: u64) -> bool {
        let down = self.count_failed(account, address, now, rules, sent);
        if down {
            self.probes_moved.notify_one();
        }
        down
    }

    fn count_failed(&self, account: &str, address: &str, now: Millis, rules: &Rules, sent: u64) -> bool {
        let mut inner = self.inner.lock().unwrap();
        let inner = &mut *inner;
        let entry = inner.failing.entry(account.to_owned()).or_insert(Failing {
            count: 0,
            since: now,
            next_try: 0,
            at: String::new(),
        });
        entry.count += 1;
        address.trim().clone_into(&mut entry.at);
        entry.next_try = now + rules.retry_down_ms;
        // A send of the trial's epoch or later to an account on trial
        // failed: its canary, or one sent while its trial was shut. Its
        // sends are still not served whatever its probe found, so it is not
        // answering again at once, and the trial is shut: nothing more is
        // sent to it before the next probe, never every waiter woken to
        // fail on it together. One from before the trial opened is no word
        // of what its probe found: counted, and nothing more (Track C FU
        // R2 m4).
        if let Some(trial) = inner.trials.get_mut(account).filter(|trial| trial.epoch <= sent) {
            trial.open = false;
            trial.canary = None;
            // Those parked behind it wake to look again: shut, it counts
            // as not answering ([`Board::down`]), and they go to another
            // account where one can serve them, or are refused at once
            // ([`Admit::Shut`]) where none can.
            self.trial_changed.notify_waiters();
            let was = entry.count - 1;
            entry.count = entry.count.max(rules.down_after);
            return was < rules.down_after && entry.count >= rules.down_after;
        }
        entry.count == rules.down_after
    }

    /// The account answered a send of trial epoch `sent` ([`Board::epoch`]).
    /// Whatever was held against its address is lifted. Returns true when
    /// it had counted as not answering. A send that went before the
    /// account's trial opened (a stream committed before its outage,
    /// ending only now) says nothing of it: nothing is lifted or ended.
    pub fn answered(&self, account: &str, down_after: u32, sent: u64) -> bool {
        let mut inner = self.inner.lock().unwrap();
        if inner.trials.get(account).is_some_and(|trial| trial.epoch > sent) {
            return false;
        }
        // A send answered: an account on trial serves its sends again.
        self.end_trial(&mut inner, account);
        // A probe still out says nothing now ([`Board::probed`]): its word
        // coming back would open a trial on an address already answering.
        // The wait its probes grew stays; only a request served resets it.
        if let Some(probe) = inner.probes.get_mut(account) {
            probe.generation = 0;
        }
        if inner.failing.is_empty() {
            return false;
        }
        inner
            .failing
            .remove(account)
            .is_some_and(|failing| failing.count >= down_after)
    }

    /// `address`, which the account has left since, answered a send. That
    /// lifts what was held against the account there, with a trial a
    /// failure there shut, and returns true when it had counted as not
    /// answering. It says nothing of where the account is now: failures
    /// counted there stand, an open trial stays open for a request sent
    /// there, and its probes' wait stays as it grew.
    pub fn answered_before_move(&self, account: &str, address: &str, down_after: u32) -> bool {
        let mut inner = self.inner.lock().unwrap();
        if inner.failing.get(account).is_none_or(|failing| failing.at != address.trim()) {
            return false;
        }
        if inner.trials.get(account).is_some_and(|trial| !trial.open) {
            self.end_trial(&mut inner, account);
        }
        if let Some(probe) = inner.probes.get_mut(account) {
            probe.generation = 0;
        }
        inner
            .failing
            .remove(account)
            .is_some_and(|failing| failing.count >= down_after)
    }

    /// Whether the account's address counts as not answering.
    pub fn is_down(&self, account: &str, down_after: u32) -> bool {
        let inner = self.inner.lock().unwrap();
        inner
            .failing
            .get(account)
            .is_some_and(|failing| failing.count >= down_after)
    }

    /// The accounts to pass over now, where another can serve: those whose
    /// address is not answering, but for any that is due to be tried again,
    /// and those whose trial its canary shut, due or not: a request for one
    /// of those would only park until the next probe ([`Board::admit`]).
    pub fn down(&self, now: Millis, down_after: u32) -> Vec<String> {
        let inner = self.inner.lock().unwrap();
        if inner.failing.is_empty() && inner.trials.is_empty() {
            return Vec::new();
        }
        let mut down: Vec<String> = inner
            .failing
            .iter()
            .filter(|(_, failing)| failing.count >= down_after && now < failing.next_try)
            .map(|(name, _)| name.clone())
            .collect();
        for (name, trial) in &inner.trials {
            if !trial.open && !down.contains(name) {
                down.push(name.clone());
            }
        }
        down
    }

    /// A request is about to be sent to the account. If its address was not
    /// answering, this request is the one that tries it, and the others
    /// pass it over for a while longer.
    pub fn trying(&self, account: &str, now: Millis, rules: &Rules) {
        let mut inner = self.inner.lock().unwrap();
        if inner.failing.is_empty() {
            return;
        }
        if let Some(failing) = inner.failing.get_mut(account) {
            if failing.count >= rules.down_after {
                failing.next_try = now + rules.retry_down_ms;
            }
        }
    }

    /// One more "try later" from this account for this model. Returns how
    /// many in a row that makes.
    pub fn put_off(&self, account: &str, model: &str) -> u32 {
        let mut inner = self.inner.lock().unwrap();
        let count = inner
            .put_off
            .entry((account.to_owned(), model.to_owned()))
            .or_insert(0);
        *count += 1;
        *count
    }

    /// A 402 from this account for this model. Where a lock an earlier
    /// 402 set is still on (a request already in flight when it was set),
    /// that lock stands and the count does not grow. Otherwise one more in
    /// a row, and a new lock: [`spent_lock`] long, from now.
    pub fn spent(&self, account: &str, model: &str, now: Millis, rules: &Rules) -> SpentLock {
        let mut inner = self.inner.lock().unwrap();
        let entry = inner
            .spent
            .entry((account.to_owned(), model.to_owned()))
            .or_insert(Spent { in_a_row: 0, until: 0 });
        if entry.until > now {
            return SpentLock::Held(entry.until);
        }
        entry.in_a_row = entry.in_a_row.saturating_add(1);
        entry.until = now.saturating_add(spent_lock(rules, entry.in_a_row));
        SpentLock::New(entry.until)
    }

    /// The account served this model, on a send of trial epoch `sent`
    /// ([`Board::epoch`]).
    pub fn served(&self, account: &str, model: &str, sent: u64) {
        let mut inner = self.inner.lock().unwrap();
        if !inner.put_off.is_empty() {
            inner
                .put_off
                .remove(&(account.to_owned(), model.to_owned()));
        }
        if !inner.spent.is_empty() {
            inner.spent.remove(&(account.to_owned(), model.to_owned()));
        }
        if !inner.strikes.is_empty() {
            inner.strikes.remove(&(account.to_owned(), model.to_owned()));
        }
        // A real request served: probes of it start again from the shortest
        // wait. An answer that serves nothing (a 429, a 4xx) lifts what was
        // held against the address ([`Board::answered`]) but leaves the
        // probes' wait as it grew. One sent before the account's trial
        // opened says nothing of it, nor of its probes ([`Board::answered`]).
        if inner.trials.get(account).is_some_and(|trial| trial.epoch > sent) {
            return;
        }
        if !inner.probes.is_empty() {
            inner.probes.remove(account);
        }
        self.end_trial(&mut inner, account);
    }

    /// The trial epoch a send going now is of ([`Trial::epoch`]): taken
    /// just before it goes.
    pub fn epoch(&self) -> u64 {
        self.inner.lock().unwrap().trial_epoch
    }

    /// Whether a request bound for `account` goes now ([`Trial`]). Called
    /// only where the account's answer is judged. A canary it lets go is
    /// due back within `canary_ttl_ms`: one still out past that, with no
    /// word, ends the trial, and this request and every other go.
    pub fn admit(&self, account: &str, now: Millis, canary_ttl_ms: Millis) -> Admit {
        let mut inner = self.inner.lock().unwrap();
        if inner.trials.is_empty() {
            return Admit::Go;
        }
        let inner = &mut *inner;
        let Some(trial) = inner.trials.get_mut(account) else { return Admit::Go };
        if !trial.open {
            return Admit::Shut;
        }
        let canary = trial.canary;
        match canary {
            Some(slot) if now < slot.due => Admit::Wait(slot.due),
            Some(_) => {
                // Its canary held past its time with no word: the trial
                // ends, and this request and every other go.
                self.end_trial(inner, account);
                Admit::Go
            }
            None => {
                inner.canary_ticket += 1;
                let ticket = inner.canary_ticket;
                let due = now.saturating_add(canary_ttl_ms.max(1));
                if let Some(trial) = inner.trials.get_mut(account) {
                    trial.canary = Some(Slot { ticket, due });
                }
                Admit::Canary(ticket)
            }
        }
    }

    /// Seconds until the next probe of `account`'s address is due, between
    /// 1 and 60, where one is ahead: what a caller refused for an address
    /// not answering is told to wait before it tries again.
    pub fn probe_wait_secs(&self, account: &str, now: Millis) -> Option<u64> {
        let inner = self.inner.lock().unwrap();
        let probe = inner.probes.get(account)?;
        // Lifted by a probe and not yet looked at again by the probe loop,
        // its next probe goes the wait after it does ([`Board::probes_due`]),
        // not at the due time the lifting probe left.
        let due = if probe.lifted { now.saturating_add(probe.wait) } else { probe.due };
        (due > now).then(|| ((due - now).max(1) as u64).div_ceil(1000).clamp(1, 60))
    }

    /// The canary `ticket` of `account`'s trial has gone, whatever came of
    /// it. One still holding its slot went with no word of the address at
    /// all (its caller gone before its due time): another goes in its
    /// place.
    pub fn canary_gone(&self, account: &str, ticket: u64) {
        let mut inner = self.inner.lock().unwrap();
        if inner.trials.is_empty() {
            return;
        }
        if let Some(trial) = inner.trials.get_mut(account).filter(|trial| trial.canary.is_some_and(|slot| slot.ticket == ticket)) {
            trial.canary = None;
            self.trial_changed.notify_waiters();
        }
    }

    /// The canary `ticket` of `account`'s trial ended with no verdict of
    /// the address: no first byte in its time, silent, or out of time. The
    /// trial ends, and the rest go together, never one canary after another
    /// each waiting its whole time.
    pub fn canary_unjudged(&self, account: &str, ticket: u64) {
        let mut inner = self.inner.lock().unwrap();
        if inner.trials.get(account).is_some_and(|trial| trial.canary.is_some_and(|slot| slot.ticket == ticket)) {
            self.end_trial(&mut inner, account);
        }
    }

    /// The account is not one to send to now (off, a sign-in, nothing to
    /// send with): its trial ends, and what waits on it looks again, to
    /// find it so.
    pub fn drop_trial(&self, account: &str) {
        let mut inner = self.inner.lock().unwrap();
        self.end_trial(&mut inner, account);
    }

    /// Whether `account` is on trial ([`Trial`]): a probe lifted it, and
    /// no real request has ended its trial since.
    pub fn on_trial(&self, account: &str) -> bool {
        self.inner.lock().unwrap().trials.contains_key(account)
    }

    /// The trial of `account` is over: what waits on it goes.
    fn end_trial(&self, inner: &mut BoardInner, account: &str) {
        if !inner.trials.is_empty() && inner.trials.remove(account).is_some() {
            self.trial_changed.notify_waiters();
        }
    }

    /// One more 429 from this account for this model. Returns how many
    /// came within the last [`STRIKE_WINDOW_MS`], this one among them.
    pub fn strike(&self, account: &str, model: &str, now: Millis) -> usize {
        let mut inner = self.inner.lock().unwrap();
        // Strikes of other pairs that have aged out are let go of.
        inner.strikes.retain(|_, times| times.iter().any(|at| now - at < STRIKE_WINDOW_MS));
        let times = inner.strikes.entry((account.to_owned(), model.to_owned())).or_default();
        times.retain(|at| now - at < STRIKE_WINDOW_MS);
        times.push(now);
        let count = times.len();
        if count >= STRIKES {
            // The lock that follows starts the count again.
            times.clear();
        }
        count
    }

    /// The accounts whose address is not answering that are due to be
    /// probed now ([`crate::reprobe`]): none while every address answers,
    /// and none where [`Rules::probe_down_ms`] is 0. An address found not
    /// answering is first probed [`Rules::probe_down_ms`] after (or, where
    /// a probe lifted it before with no real answer since, the longer wait
    /// that left). Each one handed out is not handed out again before its
    /// probe has had its time and the wait after it. Each comes with its
    /// generation, said back with what it found ([`Board::probed`]).
    pub fn probes_due(&self, now: Millis, rules: &Rules) -> Vec<(String, u64)> {
        let mut inner = self.inner.lock().unwrap();
        if rules.probe_down_ms <= 0 || inner.failing.is_empty() {
            return Vec::new();
        }
        let inner = &mut *inner;
        let mut due = Vec::new();
        for (name, failing) in &inner.failing {
            if failing.count < rules.down_after {
                continue;
            }
            // Looked up first: the name is copied only for an account
            // first found down, never on every beat.
            if !inner.probes.contains_key(name.as_str()) {
                let first = Probe { due: now + rules.probe_down_ms, wait: rules.probe_down_ms, lifted: false, generation: 0 };
                inner.probes.insert(name.clone(), first);
            }
            let Some(probe) = inner.probes.get_mut(name.as_str()) else { continue };
            if probe.lifted {
                probe.lifted = false;
                probe.due = now + probe.wait;
            }
            if probe.due <= now {
                probe.due = now + rules.probe_timeout_ms.max(0) + probe.wait;
                inner.probe_generation += 1;
                probe.generation = inner.probe_generation;
                due.push((name.clone(), probe.generation));
            }
        }
        due
    }

    /// How long after `now` the first probe is due, as [`Board::probes_due`]
    /// just left them. None while every address answers.
    pub(crate) fn next_probe(&self, now: Millis, rules: &Rules) -> Option<Duration> {
        let inner = self.inner.lock().unwrap();
        if rules.probe_down_ms <= 0 {
            return None;
        }
        let down = inner.failing.iter().filter(|(_, failing)| failing.count >= rules.down_after);
        down.map(|(name, _)| inner.probes.get(name.as_str()).map_or(now, |probe| probe.due))
            .min()
            .map(|due| Duration::from_millis(due.saturating_sub(now).max(0) as u64))
    }

    /// What a probe of the account at `address`, where it still is, found
    /// ([`crate::reprobe`]): `reached`, the address answered over HTTP below
    /// 500. The wait before its next probe doubles either way, up to
    /// [`Rules::probe_down_max_ms`]. Where it answered, what was held
    /// against it is lifted, as a real answer lifts it, and true is returned
    /// when that changes whether it counts as answering. Where it did not,
    /// what is held against the account is held at `address` from now on: a
    /// late answer from one it left before lifts nothing. Nothing where a
    /// real answer came meanwhile, nor from a probe sent before the latest
    /// (`generation`): its worker gone, or an earlier outage's. One whose
    /// account has left `address` since is [`Board::probe_left`].
    pub fn probed(&self, account: &str, address: &str, generation: u64, reached: bool, now: Millis, rules: &Rules) -> bool {
        let mut inner = self.inner.lock().unwrap();
        let inner = &mut *inner;
        let Some(probe) = inner.probes.get_mut(account).filter(|probe| probe.generation == generation) else {
            return false;
        };
        probe.wait = probe.wait.saturating_mul(2).min(rules.probe_down_max_ms.max(rules.probe_down_ms)).max(1);
        if !reached {
            probe.due = now + probe.wait;
            self.probes_moved.notify_one();
            if let Some(failing) = inner.failing.get_mut(account) {
                address.trim().clone_into(&mut failing.at);
            }
            // A trial its canary shut, its address not answering at all
            // now: what waited on it is let go, to be passed over as for
            // any address not answering.
            self.end_trial(inner, account);
            return false;
        }
        probe.lifted = true;
        // Its word is taken: no probe sent so far says anything of what
        // comes after (a later outage waits for one sent for it).
        probe.generation = 0;
        // On trial: one real request goes first ([`Trial`]), of a new
        // epoch, so no send from before it ends it.
        inner.trial_epoch += 1;
        let epoch = inner.trial_epoch;
        inner.trials.insert(account.to_owned(), Trial { open: true, canary: None, epoch });
        self.trial_changed.notify_waiters();
        inner
            .failing
            .remove(account)
            .is_some_and(|failing| failing.count >= rules.down_after)
    }

    /// The probe of the account came back from an address it has left since.
    /// Whatever it found says nothing of where the account is now: what is
    /// held against it stands, its trial too, and its next probe, of where
    /// it is now, is due at once, the wait after it as it grew. Nothing
    /// where [`Board::probed`] would take no word from it.
    pub fn probe_left(&self, account: &str, generation: u64, now: Millis) {
        let mut inner = self.inner.lock().unwrap();
        if let Some(probe) = inner.probes.get_mut(account).filter(|probe| probe.generation == generation) {
            probe.generation = 0;
            probe.due = now;
            self.probes_moved.notify_one();
        }
    }

    /// The account is not one to probe now (off, a sign-in): it is looked
    /// at again after the longest wait.
    pub fn probe_later(&self, account: &str, now: Millis, rules: &Rules) {
        let mut inner = self.inner.lock().unwrap();
        if let Some(probe) = inner.probes.get_mut(account) {
            probe.due = now + rules.probe_down_max_ms.max(rules.probe_down_ms);
        }
    }

    /// The account is gone: whatever was held against it and its probes go
    /// with it. One added again under its name starts afresh.
    pub fn forget(&self, account: &str) {
        let mut inner = self.inner.lock().unwrap();
        inner.failing.remove(account);
        inner.probes.remove(account);
        self.end_trial(&mut inner, account);
    }

    fn unreachable(&self, down_after: u32) -> HashMap<String, Millis> {
        let inner = self.inner.lock().unwrap();
        inner
            .failing
            .iter()
            .filter(|(_, failing)| failing.count >= down_after)
            .map(|(name, failing)| (name.clone(), failing.since))
            .collect()
    }
}

// --------------------------------------------------------------------- core

/// Everything the workers share.
pub(crate) struct Core {
    pub config: Config,
    pub hub: Hub,
    pub formats: Vec<Arc<dyn Format>>,
    pub keeper: Arc<Keeper>,
    pub watch: Arc<Watch>,
    pub ledger: Ledger,
    pub board: Board,
    pub stats: Stats,
    pub stopping: AtomicBool,
    /// The moment every time kept as a number is counted from.
    pub began: Instant,
    pub tls: upstream::Tls,
    /// The client probes of addresses not answering go out on
    /// ([`crate::reprobe`]): apart from the workers', and keeps nothing.
    pub prober: crate::reprobe::Client,
    /// Makes the id of each request's record.
    pub ids: Mutex<IdGen>,
    /// What the link to the hub says about itself, where there is one.
    pub link: Option<Arc<dyn Fn() -> LinkView + Send + Sync>>,
    /// See [`Gateway::failed_optional`].
    pub failed_optional: Vec<FailedListener>,
}

impl Core {
    /// The id of the record of a request that arrived now. It sorts by
    /// time, and is not made again by this gateway or by a later one: 80
    /// of its bits are drawn at random.
    pub fn record_id(&self, now: Millis) -> String {
        let ulid = self.ids.lock().unwrap_or_else(|p| p.into_inner()).ulid(now);
        format!("req_{ulid}")
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            ok: self.watch.all_beating(),
            workers: self.watch.workers().into_iter().map(Into::into).collect(),
            accepted: self.stats.accepted.load(Ordering::Relaxed),
            requests: self.stats.requests.load(Ordering::Relaxed),
            in_flight: self.stats.in_flight.load(Ordering::Relaxed),
            answers_under_way: self.stats.answers_under_way.load(Ordering::Relaxed),
            held_now: self.stats.held_now.load(Ordering::Relaxed),
            held_most: self.stats.held_most.load(Ordering::Relaxed),
            closed_at_deadline: self.watch.closed_at_deadline.load(Ordering::Relaxed),
            workers_replaced: self.watch.replaced.load(Ordering::Relaxed),
            notes_dropped: self.ledger.dropped(),
            link: self.link.as_ref().map(|view| view()),
            failed_optional: self.failed_optional.clone(),
            memory: None,
        }
    }

    /// Works out every model's state again and tells the hub what changed.
    pub async fn recheck(&self) {
        let accounts = self.hub.accounts.copy().await;
        let unreachable = self.board.unreachable(self.config.rules.down_after);
        let states = model_states(&accounts, wall_now(), |name| unreachable.get(name).copied());
        let mut board = self.board.inner.lock().unwrap();
        // Probes of an account no longer there go with it (one lifted is
        // kept for its wait, and would be kept for good).
        if !board.probes.is_empty() {
            board.probes.retain(|name, _| accounts.iter().any(|account| &account.name == name));
        }
        // And trials, of an account gone or not one to send to now (off, a
        // sign-in, nothing to send with): what waits on one goes, to find
        // the account so.
        if !board.trials.is_empty() {
            let before = board.trials.len();
            board.trials.retain(|name, _| {
                accounts.iter().any(|account| {
                    &account.name == name
                        && Via::of(account).sendable()
                        && !matches!(account.state, AccountState::Off | AccountState::SignIn)
                })
            });
            if board.trials.len() != before {
                self.board.trial_changed.notify_waiters();
            }
        }
        // A model no account lists any longer is off.
        let gone: Vec<String> = board
            .told
            .keys()
            .filter(|told| !states.iter().any(|(name, _)| &name == told))
            .cloned()
            .collect();
        let gone = gone.into_iter().map(|name| (name, ModelState::Off));
        for (model, state) in states.into_iter().chain(gone) {
            if board.told.get(&model) != Some(&state) {
                board.told.insert(model.clone(), state.clone());
                self.ledger.note(Note::State(model, state));
            }
        }
    }
}

// ------------------------------------------------------------------ gateway

/// A gateway that is running. Dropping it stops it.
pub struct Gateway {
    core: Arc<Core>,
    addrs: Vec<SocketAddr>,
    failed_optional: Vec<FailedListener>,
    live: Option<SocketAddr>,
    threads: Vec<JoinHandle<()>>,
    ledger_thread: Option<JoinHandle<()>>,
    /// The link to the hub, where the hub is another process.
    link: Option<GatewayLink>,
    stopped: bool,
}

impl Gateway {
    /// Starts the gateway on the addresses in `config`.
    pub fn start(config: Config, hub: Hub) -> Result<Gateway, String> {
        Self::start_with(config, hub, None)
    }

    /// Starts the gateway with its hub at the other end of a link. The
    /// gateway keeps the link, and ends it when it stops, after the hub has
    /// been given what was recorded.
    pub fn start_linked(config: Config, link: GatewayLink) -> Result<Gateway, String> {
        let hub = link.hub();
        Self::start_with(config, hub, Some(link))
    }

    fn start_with(config: Config, hub: Hub, link: Option<GatewayLink>) -> Result<Gateway, String> {
        if config.listen.is_empty() {
            return Err(
                "no address to listen on: the gateway listens only where it is told to".into(),
            );
        }
        config.waits.check()?;
        let live_token = match config.live {
            Some(_) => {
                let token = hub
                    .secrets
                    .get(&config.live_token)
                    .filter(|t| !t.expose().is_empty());
                Some(token.ok_or_else(|| {
                    "the liveness address needs a token: name a secret that holds one in `live_token`".to_string()
                })?)
            }
            None => None,
        };
        let worker_count = match config.workers {
            0 => std::thread::available_parallelism()
                .map_or(1, |n| n.get())
                .min(8),
            n => n,
        };

        let mut listeners = Vec::new();
        for addr in &config.listen {
            listeners.push(listen(*addr).map_err(|e| format!("cannot listen on {addr}: {e}"))?);
        }
        let mut addrs: Vec<SocketAddr> = listeners
            .iter()
            .filter_map(|l| l.local_addr().ok())
            .collect();
        // Where it can be had, and passed over where it cannot: what is on
        // `listen` is served all the same.
        let mut failed_optional = Vec::new();
        for addr in &config.listen_optional {
            if addrs.contains(addr) || config.listen.contains(addr) {
                continue;
            }
            match listen(*addr) {
                Ok(listener) => {
                    addrs.push(listener.local_addr().unwrap_or(*addr));
                    listeners.push(listener);
                }
                Err(e) => {
                    eprintln!("pill-gateway: WARNING: optional listener {addr} could not bind ({e}); primary listener(s) remain active");
                    failed_optional.push(FailedListener {
                        addr: *addr,
                        error: e.to_string(),
                    });
                }
            }
        }
        let live_listener = match config.live {
            Some(addr) => Some(listen(addr).map_err(|e| format!("cannot listen on {addr}: {e}"))?),
            None => None,
        };
        let live = live_listener.as_ref().and_then(|l| l.local_addr().ok());

        let watch = Arc::new(Watch::new(
            Duration::from_millis(config.stuck_after_ms.max(1)),
            config.waits.grace(),
        ));
        let (ledger, ledger_thread) = Ledger::start(
            hub.usage.clone(),
            hub.reports.clone(),
            config.queue,
            config.batch,
            Duration::from_millis(config.batch_every_ms.max(1)),
        );
        // A TLS library that cannot start is found here, not on a request.
        let tls = upstream::tls(&config.trusted_certificates)?;
        let prober = crate::reprobe::client(&tls, config.waits.connect());
        let core = Arc::new(Core {
            keeper: Arc::new(Keeper::new(hub.credentials.clone())),
            formats: format::all(),
            watch: watch.clone(),
            ledger,
            board: Board::default(),
            stats: Stats::default(),
            stopping: AtomicBool::new(false),
            began: Instant::now(),
            tls,
            prober,
            ids: Mutex::new(IdGen::new()),
            link: link.as_ref().map(GatewayLink::viewer),
            failed_optional: failed_optional.clone(),
            config,
            hub,
        });
        // What is held for an account goes as soon as the hub says it is
        // gone or has moved, with no request needed to see it so.
        let keeper = Arc::downgrade(&core.keeper);
        core.hub.accounts.on_copy(Box::new(move |accounts| {
            if let Some(keeper) = keeper.upgrade() {
                keeper.keep_only(accounts);
            }
        }));

        let for_workers = core.clone();
        watch.seat_workers(worker_count, |id| start_worker(for_workers.clone(), id));

        let mut threads = Vec::new();
        let for_watch = core.clone();
        threads.push(spawn("pill-gw-watch", move || {
            while !for_watch.stopping.load(Ordering::Relaxed) {
                let replaced = for_watch
                    .watch
                    .look(|id| start_worker(for_watch.clone(), id));
                for (slot, stuck_for_ms) in replaced {
                    for_watch.ledger.note(Note::Replaced(slot, stuck_for_ms));
                }
                for_watch.watch.rest(&for_watch.stopping);
            }
        }));
        for listener in listeners {
            let core = core.clone();
            threads.push(spawn("pill-gw-accept", move || accept(core, listener)));
        }
        if let (Some(listener), Some(token)) = (live_listener, live_token) {
            let core = core.clone();
            threads.push(spawn("pill-gw-live", move || {
                crate::live::serve(core, listener, token)
            }));
        }

        // The hub is told where the gateway listens, and where it could
        // not: now, and again each time the link is made.
        if let Some(link) = &link {
            link.set_listeners(addrs.clone(), failed_optional.clone());
        }

        Ok(Gateway {
            core,
            addrs,
            failed_optional,
            live,
            threads,
            ledger_thread: Some(ledger_thread),
            link,
            stopped: false,
        })
    }

    /// The addresses model requests are taken on: every one of
    /// [`Config::listen`], and those of [`Config::listen_optional`] that
    /// could be had.
    pub fn addrs(&self) -> &[SocketAddr] {
        &self.addrs
    }

    /// The addresses of [`Config::listen_optional`] that could not be had,
    /// and why.
    pub fn failed_optional(&self) -> &[FailedListener] {
        &self.failed_optional
    }

    /// The address liveness is answered on.
    pub fn live_addr(&self) -> Option<SocketAddr> {
        self.live
    }

    pub fn snapshot(&self) -> Snapshot {
        self.core.snapshot()
    }

    /// Waits until every record and report made so far has been handed to
    /// the hub: over the link, where there is one, for as long as the link
    /// is up.
    pub fn flush(&self) {
        self.core.ledger.flush();
        if let Some(link) = &self.link {
            link.settle(SETTLE);
        }
    }

    /// What the link to the hub says about itself, where there is one.
    pub fn link(&self) -> Option<LinkView> {
        self.link.as_ref().map(GatewayLink::view)
    }

    /// Stops the gateway: no new connections, every open one closed, and
    /// everything recorded so far written out.
    pub fn stop(mut self) {
        self.stop_now();
    }

    fn stop_now(&mut self) {
        if std::mem::replace(&mut self.stopped, true) {
            return;
        }
        // The hub stops sending requests here before any port is free for
        // another program to take: an accept thread ends, and its listener
        // with it, at the first connection once `stopping` is set.
        if let Some(link) = &self.link {
            if !link.withdraw_listeners(WITHDRAW) {
                eprintln!(
                    "pill-gateway: WARNING: the hub did not hear within {} s that the gateway stops; stopping all the same",
                    WITHDRAW.as_secs()
                );
            }
        }
        self.core.stopping.store(true, Ordering::Relaxed);
        self.core.watch.wake();
        // Each accept thread is waiting in `accept`: a connection wakes it.
        for addr in self.addrs.iter().chain(self.live.iter()) {
            let _ = TcpStream::connect_timeout(addr, Duration::from_millis(200));
        }
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
        self.core.watch.close_all();
        // Workers end as their doors close, and their records follow.
        std::thread::sleep(BEAT * 3);
        self.core.ledger.flush();
        self.core.ledger.stop();
        if let Some(thread) = self.ledger_thread.take() {
            let _ = thread.join();
        }
        // The hub is given what the ledger wrote last, and the link ends.
        if let Some(link) = self.link.take() {
            link.settle(SETTLE);
            link.stop();
        }
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        self.stop_now();
    }
}

fn spawn(name: &str, run: impl FnOnce() + Send + 'static) -> JoinHandle<()> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(run)
        .expect("a thread starts")
}

/// Listens on `addr` as the gateway does. The hub looks with it too at
/// whether a gateway could listen somewhere, so the two never differ.
///
/// On Windows the address is this socket's alone: no other program can
/// listen on it as well (with `SO_REUSEADDR`) and be sent what is meant for
/// the gateway, and a wildcard is had only where no other socket has its
/// port on any address of the family, and keeps every other off it.
pub fn listen(addr: SocketAddr) -> io::Result<TcpListener> {
    let socket = Socket::new(Domain::for_address(addr), Type::STREAM, Some(Protocol::TCP))?;
    // On Unix it lets a port be had again while old connections to it end.
    // On Windows it would let the gateway listen on an address another
    // program already listens on, and say it has it.
    #[cfg(unix)]
    socket.set_reuse_address(true)?;
    #[cfg(windows)]
    exclusive(&socket)?;
    socket.bind(&addr.into())?;
    socket.listen(1024)?;
    Ok(socket.into())
}

/// Has the address `socket` is bound to next be its alone
/// (`SO_EXCLUSIVEADDRUSE`).
#[cfg(windows)]
fn exclusive(socket: &Socket) -> io::Result<()> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{setsockopt, SOCKET, SOL_SOCKET, SO_EXCLUSIVEADDRUSE};
    let on: i32 = 1;
    // SAFETY: the socket is open for the call, and the value is an `i32`
    // alive for it, of the size given.
    let set = unsafe { setsockopt(socket.as_raw_socket() as SOCKET, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, (&on as *const i32).cast(), std::mem::size_of::<i32>() as i32) };
    if set != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

// ------------------------------------------------------------------- accept

fn accept(core: Arc<Core>, listener: TcpListener) {
    let keep_alive = TcpKeepalive::new()
        .with_time(Duration::from_secs(30))
        .with_interval(Duration::from_secs(10));
    loop {
        let accepted = listener.accept();
        let at = Instant::now();
        if core.stopping.load(Ordering::Relaxed) {
            return;
        }
        match accepted {
            Ok((stream, _)) => {
                core.stats.accepted.fetch_add(1, Ordering::Relaxed);
                // Probes on a quiet line keep it open through whatever sits
                // between the caller and here.
                let _ = SockRef::from(&stream).set_tcp_keepalive(&keep_alive);
                core.watch.hand(stream, at, core.config.waits.head());
            }
            Err(error) => match error.kind() {
                io::ErrorKind::Interrupted | io::ErrorKind::ConnectionAborted => {}
                // Out of files, most likely: let some close.
                _ => std::thread::sleep(Duration::from_millis(10)),
            },
        }
    }
}

// ------------------------------------------------------------------ workers

/// What one worker's requests share.
pub(crate) struct Worker {
    pub core: Arc<Core>,
    pub client: Client,
    beat: Arc<Beat>,
}

impl Worker {
    /// This worker carries one more request until what this returns is
    /// dropped: meanwhile its loop beats every [`BEAT`].
    pub fn carry(&self) -> Carried {
        self.beat.carry()
    }
}

/// How often a loop that carries nothing marks that it ran: well within the
/// time after which it would be taken for stuck.
fn idle_beat(stuck_after: Duration) -> Duration {
    (stuck_after / 4).clamp(BEAT, IDLE_BEAT)
}

fn start_worker(core: Arc<Core>, id: WorkerId) -> Started {
    let beat = Arc::new(Beat::new(core.watch.now_ms()));
    let (door, mut handed) = unbounded_channel::<Accepted>();
    let its_beat = beat.clone();
    let (woken, watch) = (beat.clone(), core.watch.clone());
    let run = move || {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            // The loop wakes: however long what woke it then holds it is
            // counted from here.
            .on_thread_unpark(move || woken.at.store(watch.now_ms(), Ordering::Relaxed))
            .build()
        else {
            return;
        };
        runtime.block_on(async move {
            let client = upstream::client(core.watch.clone(), id, &core.config.waits, &core.tls);
            let worker = Arc::new(Worker {
                core: core.clone(),
                client,
                beat: its_beat.clone(),
            });
            let idle = idle_beat(Duration::from_millis(core.config.stuck_after_ms));
            // One worker tells every model's state when it starts, without
            // waiting for a first request or a first tick of the clock,
            let mut rechecked = Instant::now();
            if id.slot == 0 {
                let core = core.clone();
                tokio::spawn(async move { core.recheck().await });
            }
            loop {
                its_beat.at.store(core.watch.now_ms(), Ordering::Relaxed);
                if its_beat.retired.load(Ordering::Relaxed) || core.stopping.load(Ordering::Relaxed) {
                    break;
                }
                let mut wait = if its_beat.carries() { BEAT } else { idle };
                if id.slot == 0 {
                    // and looks at them again as time passes: a limit ends
                    // without anything happening.
                    if rechecked.elapsed() >= RECHECK {
                        rechecked = Instant::now();
                        let core = core.clone();
                        tokio::spawn(async move { core.recheck().await });
                    }
                    // An address that stopped answering is asked on its
                    // own, so a model down with no request left to try it
                    // comes back up. Nothing while all answer.
                    let now = wall_now();
                    for (account, generation) in core.board.probes_due(now, &core.config.rules) {
                        tokio::spawn(crate::reprobe::probe(core.clone(), account, generation));
                    }
                    wait = wait.min(RECHECK.saturating_sub(rechecked.elapsed()));
                    if let Some(probe) = core.board.next_probe(now, &core.config.rules) {
                        wait = wait.min(probe);
                    }
                    wait = wait.max(BEAT);
                }
                tokio::select! {
                    _ = tokio::time::sleep(wait) => {}
                    // The first request of a worker that carried none: it
                    // beats fast from here.
                    _ = its_beat.begun() => {}
                    // An address was just found not answering: the wait
                    // before its next probe begins now.
                    _ = core.board.probes_moved.notified(), if id.slot == 0 => {}
                    accepted = handed.recv() => match accepted {
                        Some(accepted) => {
                            tokio::spawn(serve(worker.clone(), accepted));
                        }
                        None => break,
                    },
                }
            }
        });
        // The loop is over. Dropping it drops every request it carried and
        // closes every socket it held.
    };
    std::thread::Builder::new()
        .name(format!("pill-gw-worker-{}", id.slot))
        .spawn(run)
        .expect("a worker thread starts");
    (beat, door)
}

/// One caller's connection, for as long as it is open.
pub(crate) struct Conn {
    pub sock: SockId,
    accepted: Instant,
    first: AtomicBool,
    /// When the first bytes of the request now being read arrived, in
    /// nanoseconds since the gateway began. 0: none yet.
    mark: AtomicU64,
}

impl Conn {
    /// When the request now starting arrived: for the first on a
    /// connection, when the connection was accepted; for a later one, when
    /// its first bytes were read. See [`arrival_of`].
    pub fn arrival(&self, began: Instant, now: Instant, head: Duration) -> Instant {
        let first = self.first.swap(false, Ordering::Relaxed);
        arrival_of(first, self.accepted, self.mark.load(Ordering::Relaxed), began, now, head)
    }

    /// The request is over: the next bytes read belong to the next one.
    pub fn rest(&self) {
        self.mark.store(0, Ordering::Relaxed);
    }
}

/// When a request arrived, as [`Conn::arrival`] works it out: for the first
/// on a connection, `accepted`; for a later one, its `mark` (nanoseconds
/// since `began` of its first bytes read; 0, none yet: `now`).
///
/// Never more than `head` before `now`. The first request's head is read
/// within that of accept (the watch closes the socket otherwise), so this
/// changes nothing for it. A later one's mark can be set early: by bytes of
/// the last request read after it was over (a body the gateway refused
/// before reading, drained so the connection can be used again). The time
/// the connection then rested is not the next request's: at most `head` of
/// it is charged to that request, never all of it.
fn arrival_of(first: bool, accepted: Instant, mark: u64, began: Instant, now: Instant, head: Duration) -> Instant {
    let at = if first {
        accepted
    } else {
        match mark {
            0 => now,
            nanos => (began + Duration::from_nanos(nanos)).min(now),
        }
    };
    match now.checked_sub(head) {
        Some(earliest) => at.max(earliest),
        None => at,
    }
}

async fn serve(worker: Arc<Worker>, accepted: Accepted) {
    let core = worker.core.clone();
    let Accepted {
        release,
        stream,
        at,
        sock,
        cut,
    } = accepted;
    let adopted = core.watch.adopt(sock, move || {
        stream.set_nonblocking(true)?;
        tokio::net::TcpStream::from_std(stream)
    });
    let Some(stream) = adopted else {
        return;
    };
    let _ = stream.set_nodelay(true);
    let conn = Arc::new(Conn {
        sock,
        accepted: at,
        first: AtomicBool::new(true),
        mark: AtomicU64::new(0),
    });
    let io = TokioIo::new(Stamped {
        _held: release,
        inner: stream,
        conn: conn.clone(),
        began: core.began,
        eof: false,
    });
    let service = service_fn(move |request| {
        let worker = worker.clone();
        let conn = conn.clone();
        async move { Ok::<_, Infallible>(relay::handle(worker, conn, request).await) }
    });
    let mut serving = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(core.config.waits.rest())
        .max_buf_size(READ_BUFFER)
        .serve_connection(io, service);
    let served = async move {
        // Ended by the gateway, its last answer written and its side shut.
        if Pin::new(&mut serving).await.is_ok() {
            let mut caller = serving.into_parts().io.into_inner();
            if !caller.eof {
                read_out(&mut caller).await;
            }
        }
    };
    // Shut down by the watch: the connection is dropped, with the request
    // it carried and what was read for it. A write waiting on a caller
    // that takes nothing is not woken by the shutdown on Windows.
    tokio::select! {
        _ = served => {}
        _ = cut.notified() => {}
    }
}

/// Reads and drops what a caller still sends on a connection the gateway
/// has shut its side of, until the caller closes its own (RFC 9112, 9.6).
/// A request refused before its body was read is answered while the caller
/// is still sending. Closed then, with bytes unread or still to come, the
/// socket is reset, and the caller finds a broken pipe where the refusal
/// was. For at most [`LINGER`] and [`LINGER_MOST`]: a caller that stalls or
/// never stops is closed on. Not called for one seen to close its side
/// already ([`Stamped::eof`]): nothing of it is left to read.
async fn read_out(caller: &mut (impl AsyncRead + Unpin)) {
    let mut left = LINGER_MOST;
    let _ = tokio::time::timeout(LINGER, async {
        let mut sink = vec![0; 16 * 1024];
        while left > 0 {
            match caller.read(&mut sink).await {
                Ok(0) | Err(_) => return,
                Ok(read) => left = left.saturating_sub(read),
            }
        }
    })
    .await;
}

/// A caller's socket that notes when the bytes of each request arrive.
struct Stamped {
    /// Before the socket: it is let go from the watch, then closed.
    _held: Release,
    inner: tokio::net::TcpStream,
    conn: Arc<Conn>,
    began: Instant,
    /// The caller has closed its side, and all it sent was read.
    eof: bool,
}

impl AsyncRead for Stamped {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        let room = buf.remaining() > 0;
        let read = Pin::new(&mut this.inner).poll_read(cx, buf);
        if room && matches!(read, Poll::Ready(Ok(()))) && buf.filled().len() == before {
            this.eof = true;
        }
        if buf.filled().len() > before && this.conn.mark.load(Ordering::Relaxed) == 0 {
            let nanos = this.began.elapsed().as_nanos() as u64;
            this.conn.mark.store(nanos.max(1), Ordering::Relaxed);
        }
        read
    }
}

impl AsyncWrite for Stamped {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().inner).poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }

    fn poll_write_vectored(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().inner).poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: Duration = Duration::from_millis(500);

    /// An address the gateway listens on is had by no other listener, one
    /// that asks to share it (`SO_REUSEADDR`) included; nor does the gateway
    /// take one another has so. A wildcard has its loopback to itself both
    /// ways.
    #[cfg(windows)]
    #[test]
    fn on_windows_an_address_the_gateway_listens_on_is_its_alone() {
        let sharing = |addr: SocketAddr| {
            let socket = Socket::new(Domain::for_address(addr), Type::STREAM, Some(Protocol::TCP))?;
            socket.set_reuse_address(true)?;
            socket.bind(&addr.into())?;
            socket.listen(16)?;
            Ok::<TcpListener, io::Error>(socket.into())
        };
        let on = |ip: &str, port: u16| SocketAddr::new(ip.parse().unwrap(), port);
        for (ip, other) in [("127.0.0.1", "127.0.0.1"), ("0.0.0.0", "0.0.0.0"), ("0.0.0.0", "127.0.0.1")] {
            let ours = listen(on(ip, 0)).unwrap();
            let port = ours.local_addr().unwrap().port();
            assert!(sharing(on(other, port)).is_err(), "{other} was shared with the gateway on {ip}");
            assert!(listen(on(other, port)).is_err(), "{other} was had beside the gateway on {ip}");
            drop(ours);
            let theirs = sharing(on(other, 0)).unwrap();
            let port = theirs.local_addr().unwrap().port();
            assert!(listen(on(ip, port)).is_err(), "the gateway took {ip} beside a program on {other}");
        }
    }

    /// When the gateway began, and a `now` a minute after.
    fn clock() -> (Instant, Instant) {
        let began = Instant::now();
        (began, began + Duration::from_secs(60))
    }

    /// A read at `at`, as the connection marks it.
    fn mark(began: Instant, at: Instant) -> u64 {
        at.duration_since(began).as_nanos() as u64
    }

    #[test]
    fn a_first_request_arrived_when_its_connection_was_accepted() {
        let (began, now) = clock();
        let accepted = now - Duration::from_millis(200);
        assert_eq!(arrival_of(true, accepted, 0, began, now, HEAD), accepted);
        // The mark plays no part in the first.
        let read = mark(began, now - Duration::from_millis(100));
        assert_eq!(arrival_of(true, accepted, read, began, now, HEAD), accepted);
        // Accepted longer than `head` ago: no more than `head` is counted.
        let long_ago = now - Duration::from_secs(5);
        assert_eq!(arrival_of(true, long_ago, 0, began, now, HEAD), now - HEAD);
    }

    #[test]
    fn a_later_request_with_nothing_read_yet_arrived_now() {
        let (began, now) = clock();
        let accepted = now - Duration::from_secs(30);
        assert_eq!(arrival_of(false, accepted, 0, began, now, HEAD), now);
    }

    #[test]
    fn a_stale_mark_charges_no_more_than_head() {
        // Bytes of the last request drained 20 s ago, then the connection
        // rested: the next request is charged `head` of that, not 20 s.
        let (began, now) = clock();
        let accepted = now - Duration::from_secs(30);
        let stale = mark(began, now - Duration::from_secs(20));
        assert_eq!(arrival_of(false, accepted, stale, began, now, HEAD), now - HEAD);
    }

    #[test]
    fn a_mark_within_head_is_when_the_request_arrived() {
        let (began, now) = clock();
        let accepted = now - Duration::from_secs(30);
        let at = now - Duration::from_millis(300);
        assert_eq!(arrival_of(false, accepted, mark(began, at), began, now, HEAD), at);
        // A mark after `now` (read meanwhile) is taken as `now`.
        let later = mark(began, now + Duration::from_millis(5));
        assert_eq!(arrival_of(false, accepted, later, began, now, HEAD), now);
    }

    #[test]
    fn conn_arrival_takes_the_first_request_once() {
        // `first` is swapped off by the first call: the same logic as
        // `Conn::arrival`, on the flag it keeps.
        let first = AtomicBool::new(true);
        let (began, now) = clock();
        let accepted = now - Duration::from_millis(100);
        let one = arrival_of(first.swap(false, Ordering::Relaxed), accepted, 0, began, now, HEAD);
        let two = arrival_of(first.swap(false, Ordering::Relaxed), accepted, 0, began, now, HEAD);
        assert_eq!((one, two), (accepted, now));
    }

    /// A caller is taken to have closed its side only by a read that had room
    /// for more and found none: never by one with no room, nor while bytes
    /// of it wait. What it is not taken to have done, [`read_out`] waits for.
    #[test]
    fn a_caller_is_known_to_have_closed_once_a_read_with_room_finds_nothing() {
        let watch = Arc::new(Watch::new(Duration::from_secs(60), Duration::ZERO));
        let (door, mut handed) = unbounded_channel();
        let beat = Arc::new(Beat::new(watch.now_ms()));
        watch.seat_workers(1, |_| (beat.clone(), door.clone()));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut caller = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (stream, _) = listener.accept().unwrap();
        watch.hand(stream, Instant::now(), Duration::from_secs(60));
        let accepted = handed.try_recv().expect("the connection, handed over");
        accepted.stream.set_nonblocking(true).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let mut socket = Stamped {
                _held: accepted.release,
                inner: tokio::net::TcpStream::from_std(accepted.stream).unwrap(),
                conn: Arc::new(Conn {
                    sock: accepted.sock,
                    accepted: accepted.at,
                    first: AtomicBool::new(true),
                    mark: AtomicU64::new(0),
                }),
                began: Instant::now(),
                eof: false,
            };
            io::Write::write_all(&mut caller, b"ab").unwrap();
            let mut byte = [0; 1];
            assert_eq!(socket.read(&mut byte).await.unwrap(), 1);
            assert_eq!(socket.read(&mut []).await.unwrap(), 0);
            assert!(!socket.eof, "no room to read into");
            drop(caller);
            assert_eq!(socket.read(&mut byte).await.unwrap(), 1);
            assert!(!socket.eof, "its last byte was still to read");
            assert_eq!(socket.read(&mut byte).await.unwrap(), 0);
            assert!(socket.eof);
        });
    }
}
