//! Where and when a sandbox job runs: the hub's placement-aware scheduler.
//!
//! A sandbox job asks for a provider once it is checked, and waits queued
//! until one has room. Admission is placement: whenever a job asks, a job
//! lets its provider go, a cooldown ends or the limits change, the waiting
//! jobs are walked in a fair order and each is started on the first of its
//! providers that may take it now. Nothing waits behind a job it does not
//! compete with: a job pinned to a provider looks at that provider alone.
//!
//! - **Caps.** Each provider runs at most its own `max_jobs`, and the
//!   workspace at most `at_once` across every provider (its own setting,
//!   else the hub's `PILL_HUB_SANDBOX_JOBS`, else the heavy-job providers'
//!   `max_jobs` together, at least 16; unlimited while one of them is).
//!   That last default is those providers' own, so it counts and holds the
//!   jobs on them alone: a job named to a provider that takes no heavy jobs
//!   goes by that one's `max_jobs`. A cap set holds every job alike.
//!   Either may be set unlimited: no cap of Pill's, so only the provider
//!   saying it is out of capacity (its cooldown), its breaker, its budgets
//!   and its overflow policy hold it back. A number is held to 1 to
//!   [`pill_proto::places::SANDBOX_JOBS_MOST`]. Both are read from the
//!   record as it is now, so a change applies without a restart.
//! - **Follow-ups.** A job run in a sandbox kept already
//!   ([`Ask::existing_sandbox`]) makes none: it takes no slot of its
//!   provider's nor of the workspace's, and waits for no cooldown (what is
//!   out of capacity is making sandboxes). Its sandbox alone holds it back,
//!   running at most [`Pace::followup_at_once`] of them at once. It counts
//!   as running, and its minutes are counted, as any other job's.
//! - **Urgent jobs.** A job of high priority ([`Ask::high_priority`]), or one
//!   said to run next ([`Scheduler::run_next`]), goes ahead of every other
//!   (those said to run next first). A provider of at least
//!   [`RESERVED_HIGH_MIN_MAX_JOBS`] jobs at once keeps its last
//!   [`RESERVED_HIGH_SLOTS`] for them, so one starts at once however many
//!   long builds fill the rest.
//! - **One thread's share.** A thread's jobs start only while it runs fewer
//!   than [`Pace::per_thread_max_jobs`]; its others wait behind other
//!   threads' until one of its own ends. Urgent jobs and follow-ups are
//!   never held to it.
//! - **Threads' sandboxes.** The same lock keeps which threads' sandboxes
//!   are awake (told by [`crate::sandbox_links`] as each changes) and which
//!   are about to be ([`ThreadSlot`]), so jobs and threads are held to the
//!   limits on both together (`max_sandboxes`, `sandboxes_at_once`), and
//!   threads to their own (`max_threads`, `threads_at_once`), with no two
//!   ever taking the same room. A follow-up counts to neither: it makes no
//!   sandbox. Under a limit on both, a slot freed goes to
//!   a job and to a thread waiting in the queue in turn
//!   ([`Scheduler::threads_wait`]), but first to a thread said to run next
//!   or one a person waits on.
//! - **Primary before overflow.** Whenever jobs compete for the same slots
//!   at once (the workspace's cap is tight, or a provider has fewer free
//!   slots than jobs that may take them), a job that would run on its first
//!   provider (or one pinned, or failing over) is started before one that
//!   would overflow onto a provider behind it.
//! - **Fairness.** Jobs are taken round-robin by project (a thread's own
//!   when it has none): each project's oldest waiting job first, oldest
//!   project first, then each one's second, and so on. Within its project,
//!   a job's place only improves as it waits; a project served less
//!   recently still goes ahead of another's later jobs, and overflow work
//!   waits behind primary, pinned and failover work until a slot is free
//!   for it or its own first provider opens up. A follow-up takes no slot,
//!   so it never costs its project a turn at one: follow-ups take turns
//!   among those of their own sandbox alone.
//! - **Pinned only.** A provider set aside (`routing: pinned_only`, until
//!   turned off or for a while) takes the jobs that name it or a sandbox of
//!   it, and no other, those waiting already when it was set aside too. The
//!   others go by it as if it were not there: neither full nor failed, so
//!   the next one is their first, but never past its minute budget. With
//!   nowhere else to go they wait for its time to be up, or, where it has
//!   none, are told.
//! - **Overflow.** A provider behind a full one takes the job by its own
//!   policy: `when_full` at once, `after_wait` once the job has waited its
//!   `overflow_wait_s`, `never` not at all. A provider out of capacity (it
//!   said so) cools down for a short while, and jobs go past it at once. A
//!   job it turned away waits for one after it that may take the job, even
//!   past the cooldown, and asks it again only while none after it may, or
//!   once a sandbox there is gone: each gives one such job one try. A job
//!   in line for one ahead of it still goes past to it. A provider whose
//!   minute budget is spent takes no more overflow.
//! - **Failover.** A provider that fails is passed over for the next with no
//!   policy to wait on. After [`Pace::breaker_after`] failures in a row it is
//!   skipped for [`Pace::breaker_open`] and the member is told: a broken
//!   plugin is said aloud, never hidden behind a paid fallback. A sandbox
//!   made for a job that dies before its command's start is asked counts
//!   against its provider; a job whose command ran there (it exited, or was
//!   stopped or out of time after it started while its looks answered)
//!   clears its count and closes its breaker, unless the provider failed a
//!   job since this one was given it. A start never confirmed, a halt while
//!   its looks were failing (or before any answered), or a command lost
//!   once it ran, does neither.
//! - **Operator pauses.** A provider whose operator paused it turns every
//!   job away, however many of its slots are free. Once a `create` said so
//!   ([`Scheduler::note_paused`]) the waiting jobs go past it as past one
//!   that failed, and wait for another rather than take its free slots, for
//!   as long as that sighting holds. Then one job alone asks it
//!   ([`OperatorPause::probe`]), the others held until it is answered. Never
//!   held back: a job that names it, a follow-up there, and, while the
//!   sighting holds, one with no other provider to wait for.
//!
//! Counts, times and provider names alone are said (and to a follow-up, the
//! sandbox it named); never whose a job is.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use pill_proto::places::{JobCap, OverflowPolicy, ProviderJobLimits, ProviderJobRouting, SandboxJobLimits};
use pill_proto::sandbox_jobs::PlacementReason;
use pill_proto::{Millis, SandboxProviderId, ThreadId, Workspace};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot, watch, Notify};
use tokio::time::Instant;

/// How many follow-up jobs one kept sandbox runs at once: enough for one
/// that serves in the foreground and a few that look at it.
pub const DEFAULT_FOLLOWUP_AT_ONCE: usize = 4;

/// How many jobs one thread runs at once in sandboxes made for them, urgent
/// ones and follow-ups aside: past these, other threads' go first.
pub const PER_THREAD_MAX_JOBS: usize = 3;

/// How many of a provider's `max_jobs` are kept for urgent jobs
/// ([`Ask::urgent`]), where it has [`RESERVED_HIGH_MIN_MAX_JOBS`] or more.
pub const RESERVED_HIGH_SLOTS: usize = 2;

/// The fewest `max_jobs` a provider keeps slots for urgent jobs with: a
/// smaller one's are all any job's, as are an unlimited one's.
pub const RESERVED_HIGH_MIN_MAX_JOBS: usize = 16;

/// How the scheduler is paced.
#[derive(Clone, Debug)]
pub struct Pace {
    /// How long a provider that said it is out of capacity is passed over.
    pub cooldown: Duration,
    /// How many failures in a row open a provider's breaker.
    pub breaker_after: u32,
    /// How long a provider whose breaker opened is passed over.
    pub breaker_open: Duration,
    /// The longest a job whose every provider is out of capacity keeps
    /// asking again before it fails.
    pub requeue_most: Duration,
    /// How often limits are read again and budgets counted while any job
    /// waits or runs.
    pub tick: Duration,
    /// How often the minutes used are written to disk while jobs run.
    pub save_every: Duration,
    /// How many jobs run at once in one sandbox kept already
    /// ([`Ask::existing_sandbox`]), at least 1.
    pub followup_at_once: usize,
    /// How many jobs one thread runs at once ([`PER_THREAD_MAX_JOBS`]), at
    /// least 1.
    pub per_thread_max_jobs: usize,
}

/// The longest the run loop sleeps toward the end of a provider's
/// pinned-only time: that is a time of the system's clock, which a machine
/// asleep, or set by hand, moves without the timers knowing.
const PINNED_LOOK_MOST: Duration = Duration::from_secs(60);

/// How long the record is given to take a provider's pinned-only time being
/// up before it is told again.
const PINNED_TOLD_AGAIN: Duration = Duration::from_secs(60);

/// A provider's pinned-only time is up, for the record to be told
/// ([`Scheduler::on_routing_expired`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoutingExpired {
    pub provider: SandboxProviderId,
    /// When it was to end.
    pub until: Millis,
    /// How many times it was told before.
    pub again: u32,
}

/// A length of time as a waiting job's line and a digest say it, rounded up
/// to whole seconds, then minutes: `45s`, `28m`, `1h 5m`, `2d 3h`.
fn left_words(ms: Millis) -> String {
    let secs = secs_left(ms);
    if secs < 60 {
        return format!("{secs}s");
    }
    let mins = secs.div_ceil(60);
    let two = |a: u64, one: &str, b: u64, other: &str| if b == 0 { format!("{a}{one}") } else { format!("{a}{one} {b}{other}") };
    match mins {
        0..60 => format!("{mins}m"),
        60..1440 => two(mins / 60, "h", mins % 60, "m"),
        _ => two(mins / 1440, "d", mins % 1440 / 60, "h"),
    }
}

/// Milliseconds as whole seconds, rounded up.
fn secs_left(ms: Millis) -> u64 {
    u64::try_from(ms).unwrap_or(0).div_ceil(1000)
}

impl Default for Pace {
    fn default() -> Pace {
        Pace {
            cooldown: Duration::from_secs(20),
            breaker_after: 3,
            breaker_open: Duration::from_secs(5 * 60),
            requeue_most: Duration::from_secs(30 * 60),
            tick: Duration::from_secs(1),
            save_every: Duration::from_secs(60),
            followup_at_once: DEFAULT_FOLLOWUP_AT_ONCE,
            per_thread_max_jobs: PER_THREAD_MAX_JOBS,
        }
    }
}

/// The hub's own sandbox jobs at once (`PILL_HUB_SANDBOX_JOBS`), when it
/// says one: a number, held to 1 to 64; anything else (or nothing) is None,
/// and the workspace's providers set it ([`Scheduler::new_with_override`]).
pub fn hub_jobs_at_once_env(said: Option<&str>) -> Option<usize> {
    let most = pill_proto::places::HUB_ENV_JOBS_MOST as usize;
    said.and_then(|n| n.trim().parse::<usize>().ok()).map(|n| n.clamp(1, most))
}

/// How the workspace's sandbox jobs at once is set when the record sets
/// none (`PILL_HUB_SANDBOX_JOBS`): a number, held to 1 to 64; anything else
/// (or nothing) is the default.
pub fn hub_jobs_at_once(said: Option<&str>) -> usize {
    hub_jobs_at_once_env(said).unwrap_or(pill_proto::places::WORKSPACE_JOBS_DEFAULT as usize)
}

/// A cap held as a count ([`usize::MAX`]: unlimited) as Settings, a
/// digest and a waiting job's line say it.
fn cap_of(n: usize) -> JobCap {
    if n == usize::MAX {
        JobCap::Unlimited
    } else {
        JobCap::Count(u32::try_from(n).unwrap_or(u32::MAX))
    }
}

fn cap_out<S: serde::Serializer>(n: &usize, s: S) -> Result<S::Ok, S::Error> {
    cap_of(*n).serialize(s)
}

/// Why a job passed a provider over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    /// It said it is out of capacity: overflow goes past it until then (its
    /// cooldown's end), and it may be tried again after, once none behind
    /// it may take the job or a sandbox there is gone.
    Full(Instant),
    /// It failed, or could not be run: failover goes past it for good.
    Failed,
    /// It was lately seen paused by its operator: failover goes past it
    /// until then (when that sighting is let go), and it may be tried
    /// again after, or sooner once every other could not take the job.
    Paused(Instant),
    /// Passed over as paused before, and now asked all the same: every other
    /// could not take the job. Its operator's pause, as the scheduler knows
    /// it ([`Scheduler::note_paused`]), holds the job back no more.
    Released,
}

impl Out {
    pub fn is_failed(&self) -> bool {
        matches!(self, Out::Failed)
    }

    pub fn is_paused(&self) -> bool {
        matches!(self, Out::Paused(_))
    }
}

/// Whether a job passes a provider over now, by why it passed it over
/// before: for good once it failed, while it cools down once it was full,
/// while it is taken as paused once it was seen paused, and not at all once
/// it is asked all the same.
pub fn is_excluded(out: Option<&Out>, now: Instant) -> bool {
    match out {
        Some(Out::Failed) => true,
        Some(Out::Full(until) | Out::Paused(until)) => *until > now,
        Some(Out::Released) | None => false,
    }
}

/// A provider last seen paused by its operator ([`Scheduler::note_paused`]),
/// until a `create` there says it no longer is ([`Scheduler::note_unpaused`]).
#[derive(Clone, Copy, Debug)]
struct OperatorPause {
    /// When that sighting is let go: paused or not from then on, nobody
    /// knows until a job asks.
    until: Instant,
    /// The one job asking since then ([`Held`]'s number), until it lets the
    /// provider go or its `create` is answered: no other is given the
    /// provider just to be turned away beside it.
    probe: Option<u64>,
}

/// A job picked from the line, given a provider; or why it never gets one.
type Picked = Result<Placed, String>;

/// What a picked job was given ([`Grant`]).
struct Placed {
    provider: SandboxProviderId,
    reason: PlacementReason,
    /// Its permit's number.
    number: u64,
    lately_paused: bool,
}

/// What a job pinned to its provider (it named it, or a sandbox of it) is
/// told while it waits: it never overflows elsewhere.
pub const PINNED_WAITS: &str = "pinned there, so it never moves to another provider";

/// What a waiting job is given now.
enum Pick {
    /// That provider, for that reason.
    Now(SandboxProviderId, PlacementReason),
    /// Nothing yet.
    Wait,
    /// Nothing ever, and why.
    Never(String),
}

/// What a dry run of a job's ask says now ([`Scheduler::probe`]): the
/// provider it may go to has room for it (that one), it would wait, or it
/// never gets one, and why. The workspace's own cap (`at_once`) is left
/// out: it holds every job alike, so it never decides which job's folder is
/// packed first. A wait for overflow (`after_wait`) is taken as not yet
/// over: the job's wait for a provider starts again once its folder is
/// read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Probe {
    Now(SandboxProviderId),
    Wait,
    Never(String),
}

/// Why a waiting job gets no provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoGrant {
    /// The scheduler is gone (the hub runs no sandbox jobs any more).
    Gone,
    /// It can never be given one, and why.
    Refused(String),
}

/// What a job asks for.
#[derive(Clone, Debug)]
pub struct Ask {
    /// Who it is fair among: its project, else its thread.
    pub group: String,
    /// The thread it is for, held to its share
    /// ([`Pace::per_thread_max_jobs`]). None: held to none.
    pub thread: Option<ThreadId>,
    /// It goes ahead of every job of normal priority, the oldest first.
    pub high_priority: bool,
    /// It was said to run next ([`Scheduler::run_next`], or while it waited
    /// for its upload turn): urgent as one of high priority is.
    pub run_next: bool,
    /// The providers it may run on, in order.
    pub candidates: Vec<SandboxProviderId>,
    /// It named its provider or its sandbox: it waits for that one alone.
    pub pinned: bool,
    /// False: it never overflows past a full provider.
    pub overflow: bool,
    /// The providers it already passed over, and why.
    pub out: HashMap<SandboxProviderId, Out>,
    /// When it first asked: its wait for `after_wait` and its place in line.
    pub since: Instant,
    /// Not before then (it asks again after every provider was full).
    pub not_before: Option<Instant>,
    /// The shape of sandbox it asks for (`image`, `size`, `vcpu`, `ram_gb`,
    /// `gpu`), canonical, when it is not the provider's default: a provider
    /// out of capacity for that shape cools down for it alone
    /// ([`Scheduler::capacity_exhausted_for`]). None: the default shape.
    pub capacity_key: Option<String>,
    /// Its folder was packed and read already, under one of the hub's
    /// upload turns (`crate::jobs`' spool gate): pinned too, it never makes
    /// others take a turn ([`Scheduler::queued_providers`]).
    pub spooled: bool,
    /// The sandbox kept already that it runs in, by its provider's id for
    /// it: none is made for it, so only that sandbox's own follow-ups at
    /// once hold it back ([`Pace::followup_at_once`]). None: a fresh one.
    pub existing_sandbox: Option<String>,
}

/// What a dry run says of a job waiting for its upload turn
/// ([`Scheduler::look`]), all as of one moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    pub probe: Probe,
    /// For an unpinned job that would wait: the providers it may take once
    /// they have room ([`Scheduler::reach`]). None for any other.
    pub takes: Vec<SandboxProviderId>,
    /// How many more jobs its thread may run now. None: it is held to no
    /// share ([`Ask::shares`]).
    pub thread_left: Option<usize>,
}

impl Ask {
    /// It is of high priority or said to run next: it may take the slots a
    /// provider keeps ([`RESERVED_HIGH_SLOTS`]), and is held to no thread's
    /// share.
    pub fn urgent(&self) -> bool {
        self.high_priority || self.run_next
    }

    /// The thread whose share it is held to ([`Pace::per_thread_max_jobs`]):
    /// none for an urgent job, nor for one run in a kept sandbox.
    fn shares(&self) -> Option<&ThreadId> {
        self.thread.as_ref().filter(|_| !self.urgent() && self.existing_sandbox.is_none())
    }

    /// The kept sandbox it waits for alone, and at which provider (a job
    /// naming a sandbox has one); None for one a sandbox is made for.
    fn kept(&self) -> Option<(Option<&SandboxProviderId>, &str)> {
        self.existing_sandbox.as_deref().map(|sandbox| (self.candidates.first(), sandbox))
    }
}

/// How many jobs are on their way into each kept sandbox
/// ([`Ask::existing_sandbox`]), by its provider and its id there.
pub type FollowupsOnTheirWay = HashMap<(SandboxProviderId, String), usize>;

/// A provider given to a job, and its room there until it is let go.
pub struct Grant {
    pub provider: SandboxProviderId,
    pub reason: PlacementReason,
    pub permit: Permit,
    /// When it was given: a failure of the provider since then is newer
    /// than this job's own success there ([`Scheduler::succeeded_since`]).
    pub at: Instant,
    /// Its provider was last seen paused by its operator, and no `create`
    /// there was answered otherwise since: it may well turn this job away,
    /// so the job is not said to be on it until it made its sandbox. Never
    /// for a follow-up, which needs none made.
    pub lately_paused: bool,
}

/// A job's room on a provider: let go, and its minutes counted, however the
/// job ends (it is dropped with it).
pub struct Permit {
    scheduler: Weak<Scheduler>,
    number: u64,
}

impl Grant {
    /// Lets the provider go for a job nothing ran for there (it was turned
    /// away, or ended first): none of its minutes are kept, and its group's
    /// place in the fair order is as if it had never been given it.
    pub fn discard_unstarted(mut self) {
        // Taken, so the permit's own drop lets nothing go again.
        if let Some(scheduler) = std::mem::take(&mut self.permit.scheduler).upgrade() {
            scheduler.let_go(self.permit.number, LetGo::Unstarted);
        }
    }

    /// [`Grant::discard_unstarted`] of one its job never took: its provider
    /// was never asked, so a try it was given for is the next job's.
    fn discard_untaken(mut self) {
        if let Some(scheduler) = std::mem::take(&mut self.permit.scheduler).upgrade() {
            scheduler.let_go(self.permit.number, LetGo::Untaken);
        }
    }
}

/// How a job lets its provider go ([`Scheduler::let_go`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum LetGo {
    /// It ran there: a sandbox is gone, and its minutes are counted.
    Ran,
    /// Nothing ran for it there: it may ask for another.
    Unstarted,
    /// It left before it took it.
    Untaken,
}

impl Drop for Permit {
    fn drop(&mut self) {
        if let Some(scheduler) = self.scheduler.upgrade() {
            scheduler.let_go(self.number, LetGo::Ran);
        }
    }
}

/// What a waiting job is sent: a provider, or why it never gets one.
type Answer = Result<Grant, String>;

/// A job waiting for a provider. Dropped, it leaves the line, and lets go
/// one it was given and never took ([`Grant::discard_untaken`]).
pub struct Waiting {
    scheduler: Arc<Scheduler>,
    ticket: u64,
    rx: oneshot::Receiver<Answer>,
    /// An answer read and not yet taken.
    said: Option<Answer>,
}

impl Waiting {
    pub fn ticket(&self) -> u64 {
        self.ticket
    }

    fn peek(&mut self) {
        if self.said.is_none() {
            self.said = self.rx.try_recv().ok();
        }
    }

    /// The provider given, if one was already.
    pub fn try_take(&mut self) -> Option<Grant> {
        self.peek();
        match self.said.take() {
            Some(Ok(grant)) => Some(grant),
            other => {
                self.said = other;
                None
            }
        }
    }

    /// Why it was refused, if it was already.
    pub fn refused(&mut self) -> Option<String> {
        self.peek();
        match &self.said {
            Some(Err(why)) => Some(why.clone()),
            _ => None,
        }
    }

    /// Waits until a provider is given, left here to take
    /// ([`Waiting::try_take`]); or why none ever will be.
    pub async fn ready(&mut self) -> Result<(), NoGrant> {
        if self.said.is_none() {
            self.said = Some((&mut self.rx).await.map_err(|_| NoGrant::Gone)?);
        }
        match &self.said {
            Some(Err(why)) => Err(NoGrant::Refused(why.clone())),
            _ => Ok(()),
        }
    }

    /// The provider given, once one is; or why none ever will be.
    pub async fn granted(&mut self) -> Result<Grant, NoGrant> {
        self.ready().await?;
        self.try_take().ok_or(NoGrant::Gone)
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        // One given and never taken: nothing ran for it. Closed first, so
        // one given from here on goes back the same way ([`Scheduler::pump`]).
        self.rx.close();
        if let Some(grant) = self.try_take() {
            grant.discard_untaken();
        }
        self.scheduler.leave(self.ticket);
    }
}

/// What the hub tells the member: a key (posted once) and words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub key: String,
    pub text: String,
}

/// One provider's sandbox job queue, as a check-in's digest says it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProviderQueue {
    pub id: SandboxProviderId,
    pub name: String,
    pub running: usize,
    /// [`usize::MAX`]: unlimited (said as `"unlimited"`).
    #[serde(serialize_with = "cap_out")]
    pub max: usize,
    pub queued: usize,
    pub longest_wait_s: u64,
    pub cooling_s: Option<u64>,
    pub skipped_after_failures: bool,
    pub over_budget: bool,
    /// Of `queued`, those pinned to it (named its provider or sandbox):
    /// they wait for it alone, never overflowing elsewhere.
    #[serde(default)]
    pub pinned_queued: usize,
    /// Jobs pinned to it waiting for it to have room before their folder
    /// is packed (the hub's upload spool turns): never in `queued`.
    #[serde(default)]
    pub spool_waiting: usize,
    /// Threads' own sandboxes live there (being made, running or waking),
    /// never in `running`: a provider that takes no heavy jobs may still
    /// be full of them. Seen alone, never a gate on a wake.
    #[serde(default)]
    pub thread_vms: usize,
    /// Threads' own sandboxes asleep there.
    #[serde(default)]
    pub threads_sleeping: usize,
    /// It takes only jobs that name it, or a sandbox of it.
    #[serde(default)]
    pub pinned_only: bool,
    /// For how long still, in seconds; None: until it is turned off.
    #[serde(default)]
    pub pinned_remaining_s: Option<u64>,
    /// Its operator paused it, as last seen: it makes no sandbox, however
    /// many of its slots are free.
    #[serde(default)]
    pub paused: bool,
    /// For how long still that sighting holds, in seconds; None: one job
    /// asks it again now.
    #[serde(default)]
    pub paused_s: Option<u64>,
}

impl ProviderQueue {
    /// Nothing a check-in acts on: nothing waits for it, and it is neither
    /// cooling, skipped, over its budget, paused nor set aside, however much
    /// runs there.
    pub fn quiet(&self) -> bool {
        self.queued == 0 && self.pinned_queued == 0 && self.spool_waiting == 0 && self.cooling_s.is_none() && !self.skipped_after_failures && !self.over_budget && !self.pinned_only && !self.paused
    }
}

/// The sandbox job queue in all and on each provider: live, never
/// written to the record ([`Scheduler::digest_summary`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct QueueDigest {
    pub running: usize,
    /// [`usize::MAX`]: unlimited (said as `"unlimited"`).
    #[serde(serialize_with = "cap_out")]
    pub max: usize,
    pub queued: usize,
    /// Of those queued, how many a provider has room for now and only the
    /// workspace's cap (`at_once`) holds back.
    pub cap_blocked: usize,
    pub longest_wait_s: u64,
    pub providers: Vec<ProviderQueue>,
    /// Jobs waiting for one of the hub's upload spool turns, before their
    /// folder is packed (`crate::jobs`' spool gate): never in `queued`.
    #[serde(default)]
    pub spool_waiting: usize,
    /// Jobs holding an upload spool turn while their folder is packed and
    /// read onto the hub.
    #[serde(default)]
    pub spool_packing: usize,
    /// How long the longest of `spool_waiting` has waited.
    #[serde(default)]
    pub spool_longest_wait_s: u64,
    /// Threads' own sandboxes live at every provider
    /// ([`ProviderQueue::thread_vms`]): never in `running`.
    #[serde(default)]
    pub thread_vms: usize,
    /// Threads' own sandboxes asleep at every provider.
    #[serde(default)]
    pub threads_sleeping: usize,
}

impl QueueDigest {
    /// One line: `Sandbox queue: total R/M (Q queued, longest wait Ws) —
    /// Provider R/M (Q queued), ...`, each provider's trouble said after it;
    /// `, C held by workspace cap` after the queued only when some are;
    /// a provider's `, P pinned` right after its queued only when some are;
    /// a provider's `, S spool-queued` last in its parentheses (after its
    /// queued and their longest wait) only when some are;
    /// ` · spool P packing, S queued, longest Ls` before the providers only
    /// while jobs pack or wait for an upload spool turn;
    /// ` · thread VMs L live, A asleep` after it (and the same last in a
    /// provider's segment, after its trouble) only while threads have
    /// sandboxes.
    pub fn line(&self) -> String {
        self.said(|_| true)
    }

    /// [`QueueDigest::line`] for a digest short of room: only the providers
    /// that are not [`ProviderQueue::quiet`] are named, the rest counted
    /// before them (` — +7 quiet, Provider R/M ...`, or ` — 8 quiet` with
    /// none to name), so a line cut short never loses the count.
    pub fn tight_line(&self) -> String {
        self.said(|p| !p.quiet())
    }

    /// The line, naming the providers `names` picks and counting the rest.
    fn said(&self, names: impl Fn(&ProviderQueue) -> bool) -> String {
        let held = if self.cap_blocked > 0 { format!(", {} held by workspace cap", self.cap_blocked) } else { String::new() };
        let mut line = format!("Sandbox queue: total {}/{} ({} queued{held}, longest wait {}s)", self.running, cap_of(self.max).words(), self.queued, self.longest_wait_s);
        if self.spool_waiting > 0 || self.spool_packing > 0 {
            line.push_str(&format!(" · spool {} packing, {} queued", self.spool_packing, self.spool_waiting));
            if self.spool_waiting > 0 {
                line.push_str(&format!(", longest {}s", self.spool_longest_wait_s));
            }
        }
        line.push_str(&thread_vms_said(self.thread_vms, self.threads_sleeping));
        let mut providers: Vec<String> = self
            .providers
            .iter()
            .filter(|p| names(p))
            .map(|p| {
                let mut said = format!("{} {}/{} ({} queued", p.name, p.running, cap_of(p.max).words(), p.queued);
                if p.pinned_queued > 0 {
                    said.push_str(&format!(", {} pinned", p.pinned_queued));
                }
                if p.queued > 0 {
                    said.push_str(&format!(", longest wait {}s", p.longest_wait_s));
                }
                if p.spool_waiting > 0 {
                    said.push_str(&format!(", {} spool-queued", p.spool_waiting));
                }
                said.push(')');
                if let Some(cooling) = p.cooling_s {
                    said.push_str(&format!(" out of capacity for {cooling}s"));
                }
                if p.skipped_after_failures {
                    said.push_str(" skipped after failures");
                }
                if p.over_budget {
                    said.push_str(" over its minute budget");
                }
                if p.paused {
                    said.push_str(" paused by operator");
                }
                if p.pinned_only {
                    said.push_str(" pinned-only");
                    if let Some(secs) = p.pinned_remaining_s {
                        said.push_str(&format!(" ({} left)", left_words(Millis::try_from(secs).unwrap_or(Millis::MAX).saturating_mul(1000))));
                    }
                }
                // Its trouble said with its jobs; its threads' sandboxes after.
                said.push_str(&thread_vms_said(p.thread_vms, p.threads_sleeping));
                said
            })
            .collect();
        match self.providers.len() - providers.len() {
            0 => {}
            left if providers.is_empty() => providers.push(format!("{left} quiet")),
            // First: a digest cuts a long line at its end.
            left => providers.insert(0, format!("+{left} quiet")),
        }
        if !providers.is_empty() {
            line.push_str(" — ");
            line.push_str(&providers.join(", "));
        }
        line
    }
}

/// ` · thread VMs L live, A asleep`, or nothing while there are none.
fn thread_vms_said(live: usize, sleeping: usize) -> String {
    if live == 0 && sleeping == 0 {
        return String::new();
    }
    format!(" · thread VMs {live} live, {sleeping} asleep")
}

impl QueueDigest {
    /// Kept to the providers whoever reads it may be told of (`told`): the
    /// others are left out, by name and in every count. While any is, what
    /// is said of all is only what those kept add up to, so nothing left
    /// out is told by the difference; what no provider answers for (held by
    /// the workspace's cap, the hub's upload spool) is said as none, and the
    /// most at once is `caps`, those kept alone ([`Scheduler::caps_kept_to`]).
    /// With none left out it is as it was, but for threads' sandboxes at a
    /// provider it does not name; one that names none says no count at all.
    pub fn kept_to(mut self, told: impl Fn(&SandboxProviderId) -> bool, caps: Caps) -> QueueDigest {
        let all = self.providers.len();
        self.providers.retain(|p| told(&p.id));
        let sum = |of: fn(&ProviderQueue) -> usize| self.providers.iter().map(of).fold(0usize, usize::saturating_add);
        if all > 0 && self.providers.len() == all {
            return QueueDigest { thread_vms: sum(|p| p.thread_vms), threads_sleeping: sum(|p| p.threads_sleeping), ..self };
        }
        QueueDigest {
            running: sum(|p| p.running),
            max: caps.at_once,
            queued: sum(|p| p.queued),
            cap_blocked: 0,
            longest_wait_s: self.providers.iter().map(|p| p.longest_wait_s).max().unwrap_or(0),
            spool_waiting: 0,
            spool_packing: 0,
            spool_longest_wait_s: 0,
            thread_vms: sum(|p| p.thread_vms),
            threads_sleeping: sum(|p| p.threads_sleeping),
            providers: self.providers,
        }
    }

    /// Puts threads' own sandboxes beside the jobs: on each provider it
    /// names, and in all (those at a provider it does not name too).
    pub fn with_thread_vms<'a>(mut self, counts: impl IntoIterator<Item = (&'a SandboxProviderId, usize, usize)>) -> QueueDigest {
        for (id, live, sleeping) in counts {
            if let Some(p) = self.providers.iter_mut().find(|p| &p.id == id) {
                p.thread_vms = live;
                p.threads_sleeping = sleeping;
            }
            self.thread_vms = self.thread_vms.saturating_add(live);
            self.threads_sleeping = self.threads_sleeping.saturating_add(sleeping);
        }
        self
    }
}

/// Puts threads' own sandboxes beside the sandbox jobs `places.list` says
/// (`sandbox_jobs`, [`Scheduler::status`]), as [`QueueDigest::with_thread_vms`]
/// does for its line: on each provider it names, `thread_vms` (live: being
/// made, running or waking), `threads_sleeping`, and `in_use` (jobs placed
/// there now, `running`, plus its threads' live sandboxes; never its jobs'
/// `max`). `in_use` is an approximation: a job's kept sandbox between runs
/// is not counted. In all, the same counts (those at a provider it does not
/// name too). A provider full of threads' sandboxes so reads full, never
/// `0/60` as if it were idle or down. Nothing else is changed; a status
/// that is not an object is left as it is.
pub fn with_thread_vms_status<'a>(status: &mut Value, counts: impl IntoIterator<Item = (&'a SandboxProviderId, usize, usize)>) {
    let Some(all) = status.as_object_mut() else { return };
    let counts: Vec<_> = counts.into_iter().collect();
    if let Some(providers) = all.get_mut("providers").and_then(Value::as_array_mut) {
        for provider in providers.iter_mut().filter_map(Value::as_object_mut) {
            let id = provider.get("id").and_then(Value::as_str);
            let (live, sleeping) = counts.iter().find(|(p, _, _)| Some(p.as_str()) == id).map(|&(_, l, s)| (l, s)).unwrap_or_default();
            let running = provider.get("running").and_then(Value::as_u64).unwrap_or(0);
            provider.insert("thread_vms".into(), Value::from(live));
            provider.insert("threads_sleeping".into(), Value::from(sleeping));
            provider.insert("in_use".into(), Value::from(running.saturating_add(live as u64)));
        }
    }
    let (live, sleeping) = counts.iter().fold((0usize, 0usize), |(l, s), &(_, cl, cs)| (l.saturating_add(cl), s.saturating_add(cs)));
    all.insert("thread_vms".into(), Value::from(live));
    all.insert("threads_sleeping".into(), Value::from(sleeping));
}

/// The sandbox jobs `places.list` says ([`Scheduler::status`]) kept to the
/// providers whoever reads it may be told of, as [`QueueDigest::kept_to`]
/// keeps a check-in's: what is said of all is what those kept add up to.
pub fn status_kept_to(status: &mut Value, told: impl Fn(&str) -> bool, caps: Caps) {
    let Some(all) = status.as_object_mut() else { return };
    let Some(providers) = all.get_mut("providers").and_then(Value::as_array_mut) else {
        all.clear();
        return;
    };
    let before = providers.len();
    providers.retain(|p| p["id"].as_str().is_some_and(&told));
    let whole = before > 0 && providers.len() == before;
    let count = |key: &str| providers.iter().filter_map(|p| p[key].as_u64()).collect::<Vec<u64>>();
    let sum = |key: &str| count(key).into_iter().fold(0u64, u64::saturating_add);
    let mut said: Vec<(&str, Value)> = ["thread_vms", "threads_sleeping", "live_sandboxes"].map(|key| (key, sum(key).into())).into();
    if !whole {
        said.extend(["running", "queued", "pinned_queued", "cap_blocked", "spool_waiting"].map(|key| (key, sum(key).into())));
        said.extend(["spool_packing", "spool_held", "spool_longest_wait_s"].map(|key| (key, 0.into())));
        said.push(("longest_wait_s", count("longest_wait_s").into_iter().max().unwrap_or(0).into()));
        said.push(("max", json!(cap_of(caps.at_once))));
        said.push(("unlimited", (caps.at_once == usize::MAX).into()));
        said.push(("hub_max", json!(cap_of(caps.default_at_once))));
        said.push(("providers_max", json!(cap_of(caps.heavy))));
    }
    for (key, value) in said {
        // Only what it said already: a count not read stays unsaid.
        if let Some(at) = all.get_mut(key) {
            *at = value;
        }
    }
}

/// The most sandbox jobs at once: in effect, by default (the member set
/// none), and the heavy-job providers' together ([`usize::MAX`]: unlimited).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caps {
    pub at_once: usize,
    pub default_at_once: usize,
    pub heavy: usize,
}

/// A provider as the scheduler knows it.
#[derive(Clone, Debug)]
struct Known {
    name: String,
    limits: ProviderJobLimits,
    /// It takes heavy jobs (`use_for_heavy_jobs`): its `max_jobs` counts
    /// toward the workspace's default cap.
    heavy: bool,
}

/// Where a waiting job stands in the fair order ([`Scheduler::fair`]), the
/// smallest first: whether it may not go yet, when it was said to run next
/// (`u64::MAX` when never; the latest said, the smallest), whether it is of
/// normal priority, its rank in its group, and when its group was last
/// served.
type FairKey = (bool, u64, bool, usize, u64);

struct Entry {
    ticket: u64,
    ask: Ask,
    tx: oneshot::Sender<Answer>,
}

struct Held {
    provider: SandboxProviderId,
    group: String,
    /// The thread it is for: counted toward its share, urgent or not.
    thread: Option<ThreadId>,
    since: Instant,
    counted_to: Instant,
    /// Of the minutes used today and this month, those it was counted for
    /// (in seconds): given back should nothing run for it.
    day_s: f64,
    month_s: f64,
    /// Its group's [`State::served`] before it was given the provider, and
    /// as that set it (0: it never did, a job reattached or a follow-up).
    prev_served: Option<u64>,
    served_stamp: u64,
    /// The kept sandbox it runs in ([`Ask::existing_sandbox`]): it holds
    /// that one's room, never a slot of the provider's or the workspace's.
    existing_sandbox: Option<String>,
    /// Its provider had turned it away for capacity, and it was given it on
    /// a try of [`State::recovered_full`].
    recovered: bool,
    /// The other providers that turned its job away for capacity, and until
    /// when it passes each over: should this one turn it away too, it may
    /// ask them again on a try of [`State::saved_full`].
    full_elsewhere: Vec<(SandboxProviderId, Instant)>,
}

impl Held {
    fn new(provider: SandboxProviderId, group: String, thread: Option<ThreadId>, now: Instant, prev_served: Option<u64>, served_stamp: u64, existing_sandbox: Option<String>) -> Held {
        Held { provider, group, thread, since: now, counted_to: now, day_s: 0.0, month_s: 0.0, prev_served, served_stamp, existing_sandbox, recovered: false, full_elsewhere: Vec::new() }
    }
}

/// Minutes used, by provider id, in the period they were used in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Used {
    day: String,
    month: String,
    #[serde(default)]
    day_s: HashMap<String, f64>,
    #[serde(default)]
    month_s: HashMap<String, f64>,
    /// The budget notices posted this period: `<provider>:<d|m>:<percent>`.
    #[serde(default)]
    warned: HashSet<String>,
}

/// Room for a thread's sandbox, taken and not yet used.
#[derive(Clone, Debug)]
struct Claim {
    provider: SandboxProviderId,
    /// It has its room. Else it waits for a sandbox to be put to sleep for
    /// it: counted already, so nothing else takes what that frees.
    firm: bool,
    /// How soon it is to have room jobs wait for too.
    turn: Turn,
    number: u64,
}

/// A limit on threads' sandboxes awake: a provider's (`Some`) or the
/// workspace's.
enum ThreadLimit {
    /// On threads' alone.
    Threads(Option<SandboxProviderId>),
    /// On jobs' and threads' together.
    Both(Option<SandboxProviderId>),
}

/// Which limit keeps a thread's sandbox from being awake: a provider's
/// (`Some`), or the one across them all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadCap {
    pub provider: Option<SandboxProviderId>,
    /// What is full, in words.
    pub why: String,
}

/// Room for a thread's sandbox at a provider (`Scheduler::thread_slot`),
/// counted from when it is taken. Dropped, it is let go: by then the
/// sandbox is awake, and counted as itself, or is not to be.
pub struct ThreadSlot {
    scheduler: Weak<Scheduler>,
    thread: ThreadId,
    number: u64,
    pub provider: SandboxProviderId,
    /// What it still waits for. None: it has its room.
    pub short: Option<ThreadCap>,
    /// Let go untold to threads ([`ThreadSlot::let_go_untold`]).
    untold: bool,
}

impl ThreadSlot {
    /// Looks again once a sandbox was put to sleep for it: whether it has
    /// its room now ([`ThreadSlot::short`] says what it lacks else). A
    /// waiting job whose turn it is has that room first.
    pub fn settle(&mut self) -> bool {
        if let Some(scheduler) = self.scheduler.upgrade().filter(|_| self.short.is_some()) {
            scheduler.offer_jobs(&self.thread, self.number);
            self.short = scheduler.firm_up(&self.thread, self.number, &self.provider);
        }
        self.short.is_none()
    }

    /// Lets it go with jobs told and threads not: for whoever looks for
    /// room for the threads waiting, which would only wake itself.
    pub fn let_go_untold(mut self) {
        self.untold = true;
    }
}

impl Drop for ThreadSlot {
    fn drop(&mut self) {
        if let Some(scheduler) = self.scheduler.upgrade() {
            scheduler.let_go_slot(&self.thread, self.number, &self.provider, self.untold);
        }
    }
}

/// A thread's sandbox counted as awake while it is being stopped, whatever
/// else is claimed or lowered meanwhile ([`Scheduler::hold_awake_slot`]).
/// Dropped, its room is let go, unless the sandbox is awake after all.
pub struct AwakeSlot {
    scheduler: Weak<Scheduler>,
    number: u64,
}

impl Drop for AwakeSlot {
    fn drop(&mut self) {
        if let Some(scheduler) = self.scheduler.upgrade() {
            scheduler.let_go_awake(self.number);
        }
    }
}

/// How soon a thread waiting for a sandbox, or a waiting job, is to have
/// the next room both could take.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Turn {
    /// In turn with the other kind.
    Fair,
    /// A person waits on it: before every job not said to run next, but
    /// for the turn those have after [`PERSONS_PAST_JOBS_MOST`].
    Person,
    /// Said to run next.
    Next,
}

/// A thread waiting in the queue for a cloud sandbox to have room
/// ([`Scheduler::threads_wait`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadWait {
    /// Where its sandbox may be.
    pub providers: Vec<SandboxProviderId>,
    pub turn: Turn,
}

/// How long jobs leave room to the threads waiting for it with none taking
/// it, nor looked for again: past any look, so jobs never wait on one that
/// does not come.
const THREADS_TAKE_WITHIN: Duration = Duration::from_secs(45);

/// How many threads a person waits on may have room past the jobs waiting
/// for it before one of those has a turn: however many people write, the
/// jobs are never held up for good.
const PERSONS_PAST_JOBS_MOST: u32 = 4;

/// How many tries are kept for jobs about to ask again
/// ([`State::returning_full`]): each asks at once or never, so past these
/// the oldest are let go.
const RETURNING_MOST: usize = 256;

type OnRoom = Box<dyn Fn() + Send + Sync>;

type OnRoutingExpired = Box<dyn Fn(RoutingExpired) + Send + Sync>;

/// A thread's sandbox being stopped ([`AwakeSlot`]).
struct Stopping {
    thread: ThreadId,
    provider: SandboxProviderId,
    /// It was awake there as this was taken, or since: one is gone once it
    /// is let go. Else none is.
    awake: bool,
}

#[derive(Default)]
struct State {
    /// The hub's clock as this lock was last taken ([`Scheduler::state`]):
    /// what a provider's pinned-only time is held against, one moment for
    /// all that is done under it.
    wall: Millis,
    /// Which threads' sandboxes are awake (being made, running or waking),
    /// and where.
    threads: HashMap<ThreadId, SandboxProviderId>,
    /// Threads whose sandbox is about to be, beside those awake.
    claims: HashMap<ThreadId, Claim>,
    /// Threads' sandboxes being stopped ([`AwakeSlot`]), by number: each has
    /// its room until its provider stopped it.
    stopping: HashMap<u64, Stopping>,
    /// Threads' sandboxes let go that their provider could not destroy yet:
    /// each may run still, beside whatever its thread has since.
    undestroyed: HashSet<(SandboxProviderId, String)>,
    /// The threads waiting in the queue for room, as last looked at.
    waiting: Vec<ThreadWait>,
    /// The limits on jobs and threads together (None: the workspace's) whose
    /// last room both waited for went to a job: a thread has the next.
    jobs_had_last: HashSet<Option<SandboxProviderId>>,
    /// Under each limit, how many threads a person waits on had room past a
    /// waiting job since a job last had some.
    persons_past_jobs: HashMap<Option<SandboxProviderId>, u32>,
    /// Since when jobs leave room to the threads waiting.
    left_since: Option<Instant>,
    /// The most sandboxes at once, jobs' and threads' ([`usize::MAX`]:
    /// unlimited), and whether the workspace set it; the same of threads'.
    sandboxes_at_once: usize,
    sandboxes_at_once_set: bool,
    threads_at_once: usize,
    threads_at_once_set: bool,
    /// The workspace was read at least once: its time zone is known, so the
    /// day and month minutes are counted in may roll over.
    configured: bool,
    /// The workspace's revision last taken up: an older one is not.
    workspace_rev: u64,
    /// The revision a provider's routing was last taken up at by itself
    /// ([`Scheduler::take_routing`]): no workspace from before it is.
    routing_rev: u64,
    /// The routing told so before any workspace was taken up: kept over an
    /// older one's, should the first taken up be older.
    routing_told: HashMap<SandboxProviderId, (Option<ProviderJobRouting>, Option<Millis>)>,
    /// The pinned-only times that are up and the record was told of: when
    /// each was to end, when it was told, and how many times.
    expired_told: HashMap<SandboxProviderId, (Millis, Instant, u32)>,
    at_once: usize,
    /// The workspace set its own `at_once`.
    at_once_set: bool,
    /// `at_once` is the heavy-job providers' `max_jobs` together, nothing
    /// having set it: it holds the jobs on those alone
    /// ([`Scheduler::jobs_full`]).
    heavy_alone: bool,
    /// Its `at_once` when it sets none: the hub's own, else the heavy-job
    /// providers' `max_jobs` together (at least 16; [`usize::MAX`],
    /// unlimited, while one of them is).
    default_at_once: usize,
    /// The heavy-job providers' `max_jobs` together ([`usize::MAX`] with
    /// one unlimited).
    heavy_cap: usize,
    /// Every provider, in the workspace's order.
    order: Vec<SandboxProviderId>,
    providers: HashMap<SandboxProviderId, Known>,
    timezone: String,
    queue: Vec<Entry>,
    /// The waiting jobs said to run next (`queue.run_next`), by ticket,
    /// each with when it was said (a count): served ahead of every other
    /// waiting job, the latest said first, as the record's queue serves
    /// an entry run next. Let go with its ticket.
    first: HashMap<u64, u64>,
    /// The count `first` is stamped with.
    firsts: u64,
    held: HashMap<u64, Held>,
    next: u64,
    /// Provider-wide cooldowns: out of capacity for a default-shape job.
    cooling: HashMap<SandboxProviderId, Instant>,
    /// Cooldowns for one shape alone (an [`Ask::capacity_key`]), by
    /// provider: never the provider's own, nor said as its.
    shape_cooling: HashMap<SandboxProviderId, HashMap<String, Instant>>,
    /// How many jobs in line each provider may be asked by again, though it
    /// turned them away for capacity and one after it may take them: one for
    /// each sandbox gone from it since, never more than there are such jobs
    /// ([`Scheduler::note_capacity_freed`]).
    recovered_full: HashMap<SandboxProviderId, usize>,
    /// The tries past those: for the jobs out of line on another provider
    /// ([`Held::full_elsewhere`]), should that one turn them away too. Each
    /// is the count (`next`) as it was saved, oldest first: for a job given
    /// its provider before then alone, never one that came later, and never
    /// more than there are such jobs ([`Scheduler::prune_saved_full`]).
    saved_full: HashMap<SandboxProviderId, Vec<u64>>,
    /// The tries of those turned away there, until each asks again: its
    /// group, the provider, and until when it passes that over (which tells
    /// it from every other job of its group).
    returning_full: VecDeque<(String, SandboxProviderId, Instant)>,
    failures: HashMap<SandboxProviderId, u32>,
    /// When each provider last failed a job.
    last_failed: HashMap<SandboxProviderId, Instant>,
    open_until: HashMap<SandboxProviderId, Instant>,
    /// The providers last seen paused by their operator.
    paused: HashMap<SandboxProviderId, OperatorPause>,
    /// When each group was last given a slot, by a count of those given
    /// (never by its follow-ups, which take none).
    served: HashMap<String, u64>,
    grants: u64,
    used: Used,
    dirty: bool,
}

pub struct Scheduler {
    state: Mutex<State>,
    wake: Notify,
    /// Counted up whenever what [`Scheduler::probe`] says may have changed
    /// (a provider let go or given, its cooldown or breaker, the limits):
    /// what jobs waiting before their folder is packed wake on.
    changes: watch::Sender<u64>,
    pace: Pace,
    /// The workspace's sandbox jobs at once when it sets none, as the hub
    /// says it (`PILL_HUB_SANDBOX_JOBS`); None: its providers set it.
    hub_at_once_override: Option<usize>,
    notices: mpsc::UnboundedSender<Notice>,
    /// Where the minutes used are kept across restarts.
    used_file: Option<PathBuf>,
    /// One write of the minutes at a time, the newest last.
    saving: Mutex<u64>,
    /// Told whenever a waiting thread's sandbox may have room: a job let its
    /// provider go, a thread's sandbox went to sleep, or the limits changed.
    on_room: OnceLock<OnRoom>,
    /// Told once a provider's pinned-only time is up.
    on_routing_expired: OnceLock<OnRoutingExpired>,
    /// What [`State::wall`] is read from.
    clock: Arc<dyn crate::clock::Clock>,
    me: Weak<Scheduler>,
}

/// A wall-clock time's day and month in a time zone (`auto`: this
/// machine's; UTC when it is not one): `2026-12-10` and `2026-12`.
fn periods(at: Millis, timezone: &str) -> (String, String) {
    let tz: chrono_tz::Tz = pill_proto::settings::resolved_timezone(timezone).parse().unwrap_or(chrono_tz::UTC);
    let when = chrono::DateTime::from_timestamp_millis(at).unwrap_or_default().with_timezone(&tz);
    (when.format("%Y-%m-%d").to_string(), when.format("%Y-%m").to_string())
}

impl Scheduler {
    /// A scheduler whose workspace runs `hub_at_once` sandbox jobs at once
    /// when it sets none, the notices it posts, and where it keeps minutes
    /// used.
    pub fn new(hub_at_once: usize, pace: Pace, used_file: Option<PathBuf>) -> (Arc<Scheduler>, mpsc::UnboundedReceiver<Notice>) {
        Self::new_with_override(Some(hub_at_once), pace, used_file)
    }

    /// A scheduler as [`Scheduler::new`]; with no `hub_at_once_override`, a
    /// workspace that sets no `at_once` runs as many at once as its
    /// heavy-job providers' `max_jobs` together (at least 16; unlimited
    /// while one of them is).
    pub fn new_with_override(hub_at_once_override: Option<usize>, pace: Pace, used_file: Option<PathBuf>) -> (Arc<Scheduler>, mpsc::UnboundedReceiver<Notice>) {
        Self::new_with_clock(hub_at_once_override, pace, used_file, Arc::new(crate::clock::SystemClock))
    }

    /// A scheduler as [`Scheduler::new_with_override`], holding a
    /// provider's pinned-only time against `clock`: the record's own, which
    /// that time was counted from.
    pub fn new_with_clock(hub_at_once_override: Option<usize>, pace: Pace, used_file: Option<PathBuf>, clock: Arc<dyn crate::clock::Clock>) -> (Arc<Scheduler>, mpsc::UnboundedReceiver<Notice>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let used: Used = used_file.as_ref().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let most = pill_proto::places::SANDBOX_JOBS_MOST as usize;
        let hub_at_once_override = hub_at_once_override.map(|n| n.clamp(1, most));
        let default_at_once = hub_at_once_override.unwrap_or(pill_proto::places::WORKSPACE_JOBS_DEFAULT as usize).clamp(1, most);
        let state = State { at_once: default_at_once, default_at_once, timezone: "UTC".into(), used, sandboxes_at_once: usize::MAX, threads_at_once: usize::MAX, ..State::default() };
        let scheduler = Arc::new_cyclic(|me| Scheduler { state: Mutex::new(state), wake: Notify::new(), changes: watch::Sender::new(0), pace, hub_at_once_override, notices: tx, used_file, saving: Mutex::new(0), on_room: OnceLock::new(), on_routing_expired: OnceLock::new(), clock, me: me.clone() });
        (scheduler, rx)
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        let mut st = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        st.wall = self.clock.now();
        st
    }

    pub fn pace(&self) -> &Pace {
        &self.pace
    }

    /// Wakes whoever watches [`Scheduler::changes`].
    fn changed(&self) {
        self.changes.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// Told whenever what [`Scheduler::probe`] says may have changed: a
    /// provider let go or given, out of capacity, failing or cleared, or
    /// the limits taken up again; and when a job joins the line to wait for
    /// a provider none there waits for yet ([`Scheduler::queued_providers`]).
    /// Times alone ([`Scheduler::next_wake_for`]) are never told.
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    /// A dry run of `ask` now, as [`Scheduler::pump`] would place it with
    /// the workspace's cap left out ([`Probe`]): nothing is queued or
    /// changed.
    pub fn probe(&self, ask: &Ask) -> Probe {
        self.probe_with_extra(ask, &HashMap::new())
    }

    /// [`Scheduler::probe`] as if each provider in `extra` ran that many
    /// more jobs (those already on their way to it, not yet given it).
    pub fn probe_with_extra(&self, ask: &Ask, extra: &HashMap<SandboxProviderId, usize>) -> Probe {
        self.probe_with_bound(ask, extra, &FollowupsOnTheirWay::new())
    }

    /// [`Scheduler::probe_with_extra`], and as if each kept sandbox in
    /// `followups` ran that many more. `extra` counts toward a provider's
    /// slots alone, `followups` toward each sandbox's own room alone.
    pub fn probe_with_bound(&self, ask: &Ask, extra: &HashMap<SandboxProviderId, usize>, followups: &FollowupsOnTheirWay) -> Probe {
        let st = self.state();
        match self.choose_in(&st, ask, Instant::now(), extra, followups, &st.recovered_full, false) {
            Pick::Now(provider, _) => Probe::Now(provider),
            Pick::Wait => Probe::Wait,
            Pick::Never(why) => Probe::Never(why),
        }
    }

    /// [`Scheduler::probe_with_bound`], and what else a job waiting for its
    /// upload turn is weighed by ([`Look`]).
    pub fn look(&self, ask: &Ask, extra: &HashMap<SandboxProviderId, usize>, followups: &FollowupsOnTheirWay) -> Look {
        let now = Instant::now();
        let st = self.state();
        let thread_left = self.thread_left(&st, ask);
        let (probe, takes) = match self.choose_in(&st, ask, now, extra, followups, &st.recovered_full, false) {
            Pick::Now(provider, _) => (Probe::Now(provider), Vec::new()),
            Pick::Wait if ask.pinned => (Probe::Wait, Vec::new()),
            Pick::Wait => (Probe::Wait, Self::reach(&st, ask, now)),
            Pick::Never(why) => (Probe::Never(why), Vec::new()),
        };
        Look { probe, takes, thread_left }
    }

    /// Whether any provider keeps slots for urgent jobs
    /// ([`RESERVED_HIGH_SLOTS`]).
    pub fn keeps_slots(&self) -> bool {
        self.state().providers.values().any(|k| slots_for(k, false) < slots_for(k, true))
    }

    /// The providers some job waiting in line may take a slot of before a
    /// job still to pack its folder ([`Self::waits_for`]): one freed goes
    /// to the line ([`Scheduler::let_go`]) before anyone is told of it.
    ///
    /// Said rather too often than too seldom: also of a job that may not
    /// take the next slot yet, as it asks again only later (`not_before`),
    /// passed the provider over as full for now, or waits for its breaker
    /// to close. Nobody is told as such a time passes
    /// ([`Scheduler::changes`]), so leaving those out could miss it.
    pub fn queued_providers(&self) -> HashSet<SandboxProviderId> {
        let now = Instant::now();
        let st = self.state();
        st.queue.iter().flat_map(|e| self.waits_for(&st, &e.ask, now)).collect()
    }

    /// The providers `ask`, waiting in line, counts for in
    /// [`Scheduler::queued_providers`]: those it may take ([`Self::reach`]),
    /// but one with room for it already (only the workspace's cap holds it,
    /// or it is being given its slot right now). None for a pinned job that
    /// had its upload turn: were it counted, each would bring the next one
    /// pinned there a turn, and they alone could hold every turn. None for
    /// one run in a kept sandbox: it takes none of its provider's slots.
    fn waits_for(&self, st: &State, ask: &Ask, now: Instant) -> Vec<SandboxProviderId> {
        if ask.existing_sandbox.is_some() || (ask.pinned && ask.spooled) {
            return Vec::new();
        }
        let mut on = Self::reach(st, ask, now);
        if let Pick::Now(provider, _) = self.choose(st, ask, now) {
            on.retain(|id| *id != provider);
        }
        on
    }

    /// Whether the job waiting as `ticket` counts for a provider that none
    /// waiting before it does ([`Scheduler::queued_providers`]). Only those
    /// before it are looked at: of two joining at once the first always
    /// says so, never each leaving it to the other.
    fn waits_for_more(&self, ticket: u64) -> bool {
        let now = Instant::now();
        let st = self.state();
        let Some(entry) = st.queue.iter().find(|e| e.ticket == ticket) else { return false };
        let mut more = self.waits_for(&st, &entry.ask, now);
        for e in st.queue.iter().filter(|e| e.ticket < ticket) {
            if more.is_empty() {
                break;
            }
            let on = self.waits_for(&st, &e.ask, now);
            more.retain(|id| !on.contains(id));
        }
        !more.is_empty()
    }

    /// The providers that take only jobs that name them now.
    pub fn pinned_only(&self) -> HashSet<SandboxProviderId> {
        let st = self.state();
        st.providers.iter().filter(|(_, k)| k.limits.is_pinned_only(st.wall)).map(|(id, _)| id.clone()).collect()
    }

    /// Whether the job waiting as `ticket` has only pinned-only providers
    /// left, none of which it names: it waits for one's time to be up,
    /// however long that is, and for nothing else.
    pub fn waits_out_pinned_only(&self, ticket: u64) -> bool {
        let now = Instant::now();
        let st = self.state();
        st.queue.iter().find(|e| e.ticket == ticket).is_some_and(|e| Self::waits_out(&st, &e.ask, now).is_some())
    }

    /// The same of a job not in line yet, in the words
    /// [`Scheduler::waiting_on`] has for it: "A is in pinned-only mode
    /// (resumes in 28m)". None: it waits for something else, or for nothing.
    pub fn pinned_only_wait(&self, ask: &Ask) -> Option<String> {
        let st = self.state();
        Self::waits_out(&st, ask, Instant::now())
    }

    /// What `ask` waits out, in words, where that is a pinned-only time.
    fn waits_out(st: &State, ask: &Ask, now: Instant) -> Option<String> {
        let known = Self::first_waiting(st, ask, now).filter(|id| Self::set_aside(st, ask, id)).and_then(|id| st.providers.get(&id))?;
        let ends = known.limits.pinned_remaining_ms(st.wall).map(|ms| format!(" (resumes in {})", left_words(ms))).unwrap_or_default();
        Some(format!("{} is in pinned-only mode{ends}", known.name))
    }

    /// Whether `ask` goes by `id` as pinned-only now: one it does not name.
    fn set_aside(st: &State, ask: &Ask, id: &SandboxProviderId) -> bool {
        !ask.pinned && st.providers.get(id).is_some_and(|k| k.limits.is_pinned_only(st.wall))
    }

    /// How many providers the scheduler knows now, taking heavy jobs or not:
    /// a job may name any of them.
    pub fn provider_count(&self) -> usize {
        self.state().providers.len()
    }

    /// How many jobs `thread` runs now that count toward its share
    /// ([`Pace::per_thread_max_jobs`]).
    pub fn thread_running(&self, thread: &ThreadId) -> usize {
        Self::running_for(&self.state(), thread)
    }

    /// The provider the job waiting as `ticket` is pinned to, and the kept
    /// sandbox there it names. None: it names neither, or waits no more.
    pub fn pinned_on(&self, ticket: u64) -> Option<(Option<SandboxProviderId>, Option<String>)> {
        let st = self.state();
        let ask = &st.queue.iter().find(|e| e.ticket == ticket)?.ask;
        ask.pinned.then(|| (ask.candidates.first().cloned(), ask.existing_sandbox.clone()))
    }

    /// The name of a provider the scheduler knows now.
    pub fn provider_name(&self, id: &SandboxProviderId) -> Option<String> {
        self.state().providers.get(id).map(|known| known.name.clone())
    }

    /// The next time what [`Scheduler::probe`] says of `ask` may change on
    /// its own, with nothing told ([`Scheduler::changes`]): a cooldown of
    /// one of its providers ending (or a breaker, or its operator's pause as
    /// last seen, unless it is pinned: a pinned job looks past both; none of
    /// them for a job run in a kept sandbox), one it passed over as full
    /// cooling down, or when it may ask again. A wait for overflow never is
    /// (a dry run takes it as not yet over); or, unless it is pinned, one's
    /// pinned-only time being up.
    /// None when nothing is due.
    pub fn next_wake_for(&self, ask: &Ask) -> Option<Instant> {
        let now = Instant::now();
        let st = self.state();
        let mut at: Option<Instant> = None;
        let mut sooner = |when: Instant| {
            if when > now && at.is_none_or(|at| when < at) {
                at = Some(when);
            }
        };
        ask.not_before.into_iter().for_each(&mut sooner);
        for id in &ask.candidates {
            if ask.existing_sandbox.is_none() {
                let (broken, paused) = (st.open_until.get(id), st.paused.get(id).map(|pause| &pause.until));
                st.cooling.get(id).into_iter().chain(shape_cooling_until(&st, id, ask.capacity_key.as_deref())).chain(broken.into_iter().chain(paused).filter(|_| !ask.pinned)).for_each(|w| sooner(*w));
            }
            if let Some(Out::Full(until) | Out::Paused(until)) = ask.out.get(id) {
                sooner(*until);
            }
            if !ask.pinned {
                st.providers.get(id).and_then(|k| k.limits.pinned_remaining_ms(st.wall)).map(|ms| now + millis(ms)).into_iter().for_each(&mut sooner);
            }
        }
        at
    }

    /// Takes up the workspace's providers and limits as the record has them
    /// now, and starts what may start under them. None (it could not be
    /// read) keeps what was taken up last; a workspace older than that (a
    /// job's own earlier read) is not taken up either.
    pub fn configure(&self, workspace: Option<&Workspace>) {
        if let Some(w) = workspace {
            if self.take_up(&w.sandbox_providers.iter().map(|p| (p.id.clone(), p.name.clone(), p.use_for_heavy_jobs)).collect::<Vec<_>>(), &w.sandbox_jobs, &w.timezone, w.rev.0) {
                self.changed();
                self.room();
                // The run loop, asleep with nothing waiting, keeps time for
                // what this may have set (a pinned-only time) from now on.
                self.wake.notify_one();
            }
        }
        self.pump(Instant::now());
    }

    /// A provider's routing as the record just set it, in the change of
    /// revision `rev`: taken up as that is told, before whoever made it is
    /// answered, so no job is placed by the routing from before once they
    /// are. The rest of that change is read by the run loop, woken now: it
    /// places what may start and tells whoever watches. Only written, as it
    /// is called on the record's writer.
    pub fn take_routing(&self, provider: &SandboxProviderId, limits: &ProviderJobLimits, rev: u64) {
        {
            let mut st = self.state();
            if rev > st.workspace_rev.max(st.routing_rev) {
                st.routing_rev = rev;
                if !st.configured {
                    st.routing_told.insert(provider.clone(), (limits.routing, limits.pinned_until));
                }
                if let Some(known) = st.providers.get_mut(provider) {
                    (known.limits.routing, known.limits.pinned_until) = (limits.routing, limits.pinned_until);
                }
            }
        }
        self.wake.notify_one();
    }

    /// Tells `listen` once a provider's pinned-only time is up, for the
    /// record to say so: jobs go to it by then whatever the record says
    /// still. Again every so often while the record holds it. Set once; it
    /// is told with no lock held, and never blocks.
    pub fn on_routing_expired(&self, listen: impl Fn(RoutingExpired) + Send + Sync + 'static) {
        let _ = self.on_routing_expired.set(Box::new(listen));
    }

    /// The pinned-only times that are up and not told of (lately): jobs may
    /// go there again, whoever watches looks again, and the record is told.
    fn expire_routing(&self) {
        let now = Instant::now();
        let expired: Vec<RoutingExpired> = {
            let mut guard = self.state();
            let st = &mut *guard;
            let over: HashMap<SandboxProviderId, Millis> = st.providers.iter().filter_map(|(id, k)| Some((id.clone(), k.limits.pinned_ran_out(st.wall)?))).collect();
            st.expired_told.retain(|id, (until, ..)| over.get(id).is_some_and(|now_until| *now_until == *until));
            let mut expired = Vec::new();
            for (provider, until) in over {
                let again = match st.expired_told.get(&provider) {
                    Some((_, at, _)) if now < *at + PINNED_TOLD_AGAIN => continue,
                    Some((.., n)) => *n,
                    None => 0,
                };
                st.expired_told.insert(provider.clone(), (until, now, again + 1));
                expired.push(RoutingExpired { provider, until, again });
            }
            expired
        };
        if expired.is_empty() {
            return;
        }
        self.pump(now);
        self.changed();
        if let Some(listen) = self.on_routing_expired.get() {
            expired.into_iter().for_each(listen);
        }
    }

    /// When a provider's pinned-only time is to be looked at next: as it is
    /// up ([`PINNED_LOOK_MOST`] at most), at once for one up and not told
    /// of, and once it is to be told again.
    fn routing_due(st: &State, now: Instant) -> Option<Instant> {
        st.providers
            .iter()
            .filter_map(|(id, k)| match (k.limits.pinned_remaining_ms(st.wall), k.limits.pinned_ran_out(st.wall)) {
                (Some(left), _) => Some(now + millis(left).min(PINNED_LOOK_MOST)),
                (None, Some(until)) => Some(st.expired_told.get(id).filter(|(told, ..)| *told == until).map_or(now, |(_, at, _)| *at + PINNED_TOLD_AGAIN)),
                (None, None) => None,
            })
            .min()
    }

    /// Tells `listen` whenever a waiting thread's sandbox may have room. Set
    /// once; it is told with no lock held, and never blocks.
    pub fn on_room(&self, listen: impl Fn() + Send + Sync + 'static) {
        let _ = self.on_room.set(Box::new(listen));
    }

    fn room(&self) {
        if let Some(listen) = self.on_room.get() {
            listen();
        }
    }

    /// Every thread's sandbox awake now, as they are kept on disk: told once
    /// as the hub starts, each change after by [`Scheduler::note_thread`].
    /// Only written, as [`Scheduler::note_thread`] is.
    pub fn note_threads(&self, awake: impl IntoIterator<Item = (ThreadId, SandboxProviderId)>) {
        self.state().threads = awake.into_iter().collect();
    }

    /// A thread's sandbox is awake at `provider`, or (None) no longer is.
    /// Only written: called as that is kept on disk, under its lock, so the
    /// two never disagree. True when room was made, for the caller to tell
    /// once it lets that lock go ([`Scheduler::threads_changed`]). Not while
    /// a slot of the thread's holds that room still: letting go of the slot
    /// tells it.
    pub fn note_thread(&self, thread: &ThreadId, provider: Option<SandboxProviderId>) -> bool {
        let mut st = self.state();
        let was = match &provider {
            Some(provider) => {
                st.stopping.values_mut().filter(|s| s.thread == *thread && s.provider == *provider).for_each(|s| s.awake = true);
                st.threads.insert(thread.clone(), provider.clone())
            }
            None => st.threads.remove(thread),
        };
        let Some(was) = was.filter(|was| Some(was) != provider.as_ref() && !Self::counted_at(&st, thread, was)) else { return false };
        Self::note_capacity_freed(&mut st, &was);
        true
    }

    /// Whether `thread` still takes room at `provider`: awake there, about
    /// to be, or being stopped there.
    fn counted_at(st: &State, thread: &ThreadId, provider: &SandboxProviderId) -> bool {
        st.threads.get(thread) == Some(provider) || st.claims.get(thread).is_some_and(|c| c.provider == *provider) || st.stopping.values().any(|s| s.thread == *thread && s.provider == *provider)
    }

    /// The threads waiting in the queue for room, as just looked at: all
    /// those whose providers were full, none that something else holds.
    /// From now on jobs leave them their share of the room freed under a
    /// limit on both ([`Self::left_to_threads`]). What the look left free is
    /// the jobs' to take.
    pub fn threads_wait(&self, waiting: Vec<ThreadWait>) {
        {
            let mut st = self.state();
            st.left_since = None;
            st.waiting = waiting;
        }
        self.pump(Instant::now());
    }

    /// Threads' sandboxes take less room now: jobs waiting look again, and
    /// threads.
    pub fn threads_changed(&self) {
        self.pump(Instant::now());
        self.changed();
        self.room();
    }

    /// [`Scheduler::thread_slot_for`] a thread nobody waits on.
    #[cfg(test)]
    fn thread_slot(&self, thread: &ThreadId, provider: &SandboxProviderId) -> ThreadSlot {
        self.thread_slot_for(thread, provider, Turn::Fair)
    }

    /// Room for `thread`'s sandbox at `provider`, counted from now, in
    /// place of any it had taken. With none free it is counted all the same
    /// and says what is full ([`ThreadSlot::short`]): the caller puts an
    /// idle sandbox to sleep for it ([`ThreadSlot::settle`]), or drops it.
    pub fn thread_slot_for(&self, thread: &ThreadId, provider: &SandboxProviderId, turn: Turn) -> ThreadSlot {
        let (number, short) = {
            let mut st = self.state();
            st.claims.remove(thread);
            let short = Self::thread_short(&st, thread, provider, true);
            let number = st.next;
            st.next += 1;
            st.claims.insert(thread.clone(), Claim { provider: provider.clone(), firm: short.is_none(), turn, number });
            if short.is_none() {
                Self::thread_had_room(&mut st, thread, provider, turn);
            }
            (number, short)
        };
        ThreadSlot { scheduler: self.me.clone(), thread: thread.clone(), number, provider: provider.clone(), short, untold: false }
    }

    /// Counts `thread`'s sandbox at `provider` as awake until this is let
    /// go, for whoever stops it: marked asleep, it has its room until its
    /// provider stopped it. Never short of room, nor let another take it: it
    /// has it already, whatever the limits say now. The thread's own claims
    /// (`Scheduler::thread_slot`) stand beside it.
    pub fn hold_awake_slot(&self, thread: &ThreadId, provider: &SandboxProviderId) -> AwakeSlot {
        let mut st = self.state();
        let number = st.next;
        st.next += 1;
        let awake = st.threads.get(thread) == Some(provider) || st.stopping.values().any(|s| s.awake && s.thread == *thread && s.provider == *provider);
        st.stopping.insert(number, Stopping { thread: thread.clone(), provider: provider.clone(), awake });
        AwakeSlot { scheduler: self.me.clone(), number }
    }

    fn let_go_awake(&self, number: u64) {
        {
            let mut st = self.state();
            let Some(Stopping { thread, provider, awake }) = st.stopping.remove(&number) else { return };
            if Self::counted_at(&st, &thread, &provider) {
                return;
            }
            if awake {
                Self::note_capacity_freed(&mut st, &provider);
            }
        }
        self.threads_changed();
    }

    /// A thread's sandbox let go that its provider could not destroy: it may
    /// run still, so it has its room until [`Scheduler::note_destroyed`].
    pub fn note_undestroyed(&self, provider: SandboxProviderId, sandbox: String) {
        self.state().undestroyed.insert((provider, sandbox));
    }

    /// Those noted by [`Scheduler::note_undestroyed`] and not gone yet.
    pub fn undestroyed(&self) -> Vec<(SandboxProviderId, String)> {
        self.state().undestroyed.iter().cloned().collect()
    }

    /// These are gone from their providers: their room is let go.
    pub fn note_destroyed(&self, gone: &[(SandboxProviderId, String)]) {
        let freed = {
            let mut st = self.state();
            let mut freed = false;
            for one in gone {
                if st.undestroyed.remove(one) {
                    Self::note_capacity_freed(&mut st, &one.0);
                    freed = true;
                }
            }
            freed
        };
        if freed {
            self.threads_changed();
        }
    }

    /// Room was just made for the claim `number` of `thread`, short until
    /// now: the jobs waiting have it first where it is their turn, as they
    /// would had it come free by itself ([`Self::left_to_threads`]). Claims
    /// short of room are in no job's way here: each has a sandbox of its
    /// own put to sleep. All under one lock, so nothing else takes it.
    fn offer_jobs(&self, thread: &ThreadId, number: u64) {
        let answers = {
            let mut st = self.state();
            let Some((provider, turn)) = st.claims.get(thread).filter(|c| c.number == number).map(|c| (c.provider.clone(), c.turn)) else { return };
            if st.queue.is_empty() {
                return;
            }
            let (firm, short): (HashMap<_, _>, HashMap<_, _>) = std::mem::take(&mut st.claims).into_iter().partition(|(_, c)| c.firm);
            st.claims = firm;
            // It waits for this room too, whether or not it was in the queue
            // as that was last looked at.
            let known = st.waiting.iter().any(|w| w.turn == turn && w.providers.contains(&provider));
            if !known {
                st.waiting.push(ThreadWait { providers: vec![provider], turn });
            }
            st.left_since = None;
            let answers = self.pump_in(&mut st, Instant::now());
            if !known {
                st.waiting.pop();
            }
            st.claims.extend(short);
            answers
        };
        self.answer(answers);
    }

    /// Whether the claim `number` of `thread` at `provider` has its room
    /// now: marked so, or what it lacks. Those still waiting for theirs are
    /// not in its way: each has a sandbox of its own put to sleep. One
    /// replaced by a newer claim of the thread's never has room.
    fn firm_up(&self, thread: &ThreadId, number: u64, provider: &SandboxProviderId) -> Option<ThreadCap> {
        let mut st = self.state();
        if !st.claims.get(thread).is_some_and(|c| c.number == number) {
            return Some(ThreadCap { provider: Some(provider.clone()), why: "a newer try has this thread's place".into() });
        }
        let short = Self::thread_short(&st, thread, provider, false);
        if short.is_none() {
            let turn = st.claims.get_mut(thread).map_or(Turn::Fair, |claim| {
                claim.firm = true;
                claim.turn
            });
            Self::thread_had_room(&mut st, thread, provider, turn);
        }
        short
    }

    /// A slot let go. Room it had and did not use, or kept others from as
    /// it waited for its own, is told; one that never had any, with every
    /// limit as full as before, is told to jobs alone: a thread waiting
    /// would look, find the same, and be told of its own claim let go again.
    fn let_go_slot(&self, thread: &ThreadId, number: u64, provider: &SandboxProviderId, untold: bool) {
        let room = {
            let mut st = self.state();
            if !st.claims.get(thread).is_some_and(|c| c.number == number) {
                return;
            }
            let firm = st.claims.remove(thread).is_some_and(|c| c.firm);
            // Its sandbox awake (or being stopped) is counted as itself:
            // nothing was freed.
            if Self::counted_at(&st, thread, provider) {
                return;
            }
            !untold && (firm || Self::thread_short(&st, thread, provider, true).is_none())
        };
        self.pump(Instant::now());
        self.changed();
        if room {
            self.room();
        }
    }

    /// The threads' sandboxes awake, about to be or being stopped, by
    /// provider: `but` left out, and with `short` those whose room is still
    /// being made. Each thread's once at a provider; and those let go that
    /// may run still, whoever's they were.
    fn threads_in<'a>(st: &'a State, but: Option<&'a ThreadId>, short: bool) -> impl Iterator<Item = &'a SandboxProviderId> {
        let claimed = st.claims.iter().filter(move |(t, c)| (short || c.firm) && !st.threads.contains_key(*t)).map(|(t, c)| (t, &c.provider));
        let stopping = st
            .stopping
            .iter()
            .filter(move |(n, Stopping { thread: t, provider: p, .. })| {
                let claimed = st.claims.get(t).is_some_and(|c| (short || c.firm) && c.provider == *p);
                let twice = st.stopping.iter().any(|(m, s)| m < *n && s.thread == *t && s.provider == *p);
                st.threads.get(t) != Some(p) && !claimed && !twice
            })
            .map(|(_, s)| (&s.thread, &s.provider));
        st.threads.iter().chain(claimed).chain(stopping).filter(move |(t, _)| Some(*t) != but).map(|(_, p)| p).chain(st.undestroyed.iter().map(|(p, _)| p))
    }

    fn threads_on(st: &State, id: &SandboxProviderId) -> usize {
        Self::threads_in(st, None, true).filter(|p| *p == id).count()
    }

    /// The tightest limit on one more thread's sandbox at `provider`, and
    /// how many more it lets be awake: the provider's before the
    /// workspace's, threads' own before both together. `beside`: with one
    /// more job running there.
    fn thread_room(st: &State, but: Option<&ThreadId>, provider: &SandboxProviderId, short: bool, beside: Option<&SandboxProviderId>) -> (usize, ThreadLimit) {
        let (mut here, mut all) = (0usize, 0usize);
        for at in Self::threads_in(st, but, short) {
            all += 1;
            here += usize::from(at == provider);
        }
        let mut limits = Vec::with_capacity(4);
        if let Some(known) = st.providers.get(provider) {
            let jobs = Self::cap_running_on(st, provider) + usize::from(beside == Some(provider));
            limits.push((known.limits.max_threads().as_usize().saturating_sub(here), ThreadLimit::Threads(Some(provider.clone()))));
            limits.push((known.limits.max_sandboxes().as_usize().saturating_sub(here.saturating_add(jobs)), ThreadLimit::Both(Some(provider.clone()))));
        }
        let jobs = Self::cap_held_all(st) + usize::from(beside.is_some());
        limits.push((st.threads_at_once.saturating_sub(all), ThreadLimit::Threads(None)));
        limits.push((st.sandboxes_at_once.saturating_sub(all.saturating_add(jobs)), ThreadLimit::Both(None)));
        // Of several as tight, the first.
        limits.into_iter().min_by_key(|(left, _)| *left).expect("the workspace's are always there")
    }

    /// The limit that keeps one more thread's sandbox from being awake at
    /// `provider`. None: it may be.
    fn thread_short(st: &State, thread: &ThreadId, provider: &SandboxProviderId, short: bool) -> Option<ThreadCap> {
        let (left, limit) = Self::thread_room(st, Some(thread), provider, short, None);
        if left > 0 {
            return None;
        }
        let known = st.providers.get(provider);
        let why = match &limit {
            ThreadLimit::Threads(Some(_)) => known.map(|k| format!("{} runs {} threads' sandboxes at once", k.name, k.limits.max_threads().words())),
            ThreadLimit::Both(Some(_)) => known.map(|k| format!("{} runs {} sandboxes at once", k.name, k.limits.max_sandboxes().words())),
            ThreadLimit::Threads(None) => Some(format!("{} threads' sandboxes run at once", cap_of(st.threads_at_once).words())),
            ThreadLimit::Both(None) => Some(format!("{} sandboxes run at once", cap_of(st.sandboxes_at_once).words())),
        };
        let (ThreadLimit::Threads(provider) | ThreadLimit::Both(provider)) = limit;
        Some(ThreadCap { provider, why: why.unwrap_or_default() })
    }

    /// A thread was given room at `provider`: a job has the next both wait
    /// for there, and under the workspace's limit. One a person waits on
    /// (`turn`) went past any job waiting for it.
    fn thread_had_room(st: &mut State, thread: &ThreadId, provider: &SandboxProviderId, turn: Turn) {
        st.left_since = None;
        if st.threads.contains_key(thread) {
            return;
        }
        for limit in [Some(provider.clone()), None] {
            st.jobs_had_last.remove(&limit);
            if !st.queue.iter().any(|e| e.ask.existing_sandbox.is_none() && limit.as_ref().is_none_or(|at| e.ask.candidates.contains(at))) {
                st.persons_past_jobs.remove(&limit);
            } else if turn == Turn::Person {
                *st.persons_past_jobs.entry(limit).or_default() += 1;
            }
        }
    }

    /// Whether a waiting job, `next` when it is urgent, leaves
    /// the room it could take at `provider` to the threads waiting in the
    /// queue: as much as those ahead of it want ([`Turn`]), and one more in
    /// its turn. Those a person waits on are ahead of it until
    /// [`PERSONS_PAST_JOBS_MOST`] had room past the jobs. Only room it takes
    /// from them: under a limit on both, and room a thread may use now. Err:
    /// it does not, but takes a thread's next under these limits, so a
    /// thread has the one after.
    ///
    /// Whose turn it is is kept by limit. With the workspace's as tight as
    /// the provider's it is the workspace's, as a thread that may go to
    /// another provider takes that room there, and never a turn here; the
    /// provider's own is then for those that may run there alone.
    fn left_to_threads(st: &State, provider: &SandboxProviderId, next: bool, now: Instant) -> Result<(), Vec<Option<SandboxProviderId>>> {
        if st.waiting.is_empty() || st.left_since.is_some_and(|since| now.saturating_duration_since(since) >= THREADS_TAKE_WITHIN) {
            return Err(Vec::new());
        }
        let turn = if next { Turn::Next } else { Turn::Fair };
        let mut had = Vec::new();
        for at in &st.order {
            let there = || st.waiting.iter().filter(|w| w.providers.contains(at));
            if !there().any(|w| w.turn >= turn) {
                continue;
            }
            let (before, _) = Self::thread_room(st, None, at, true, None);
            let (after, limit) = Self::thread_room(st, None, at, true, Some(provider));
            if after >= before {
                continue;
            }
            let (ThreadLimit::Threads(limit) | ThreadLimit::Both(limit)) = limit;
            let workspaces_as_tight = limit.is_some() && Self::workspace_left(st, 1) <= after;
            let turns = if workspaces_as_tight { vec![(None, false), (limit, true)] } else { vec![(limit, false)] };
            for (limit, there_alone) in turns {
                let of = || there().filter(|w| !there_alone || w.providers.len() == 1);
                let overdue = !next && st.persons_past_jobs.get(&limit).is_some_and(|n| *n >= PERSONS_PAST_JOBS_MOST);
                let ahead = of().filter(|w| w.turn > if overdue { Turn::Person } else { turn }).count();
                let in_turn = of().any(|w| w.turn == turn);
                if after < ahead || (in_turn && after == ahead && st.jobs_had_last.contains(&limit)) {
                    return Ok(());
                }
                if in_turn && after == ahead {
                    had.push(limit);
                }
            }
        }
        Err(had)
    }

    /// How many more sandboxes, jobs' and threads' together, the workspace
    /// lets run with `more` jobs beside those that do.
    fn workspace_left(st: &State, more: usize) -> usize {
        st.sandboxes_at_once.saturating_sub(Self::threads_in(st, None, true).count().saturating_add(Self::cap_held_all(st)).saturating_add(more))
    }

    /// Whether the workspace has no room for one more job on `id`: it runs
    /// as many jobs at once as it may there ([`Self::jobs_full`]), or as
    /// many sandboxes, threads' among them.
    fn workspace_full(st: &State, id: &SandboxProviderId) -> bool {
        Self::jobs_full(st, id) || (st.sandboxes_at_once != usize::MAX && Self::cap_held_all(st).saturating_add(Self::threads_in(st, None, true).count()) >= st.sandboxes_at_once)
    }

    /// Whether the workspace's `at_once` holds back one more job on `id`.
    fn jobs_full(st: &State, id: &SandboxProviderId) -> bool {
        Self::in_at_once(st, id) && st.held.values().filter(|h| h.existing_sandbox.is_none() && Self::in_at_once(st, &h.provider)).count() >= st.at_once
    }

    /// Whether the jobs on `id` take the workspace's `at_once`: all do where
    /// it was set, and those on a heavy-job provider (or one removed since)
    /// where it is those providers' own sum.
    fn in_at_once(st: &State, id: &SandboxProviderId) -> bool {
        !st.heavy_alone || st.providers.get(id).is_none_or(|k| k.heavy)
    }

    /// Whether `id` may run one more job, `urgent` or not, beside the `more`
    /// already on their way to it: under its jobs' limit (less those it
    /// keeps, [`slots_for`]), and its sandboxes' with its threads' counted.
    fn has_room(st: &State, id: &SandboxProviderId, known: &Known, more: usize, urgent: bool) -> bool {
        let jobs = Self::cap_running_on(st, id).saturating_add(more);
        let both = known.limits.max_sandboxes().as_usize();
        jobs < slots_for(known, urgent) && (both == usize::MAX || jobs.saturating_add(Self::threads_on(st, id)) < both)
    }

    /// How many jobs `thread` runs in sandboxes made for them.
    fn running_for(st: &State, thread: &ThreadId) -> usize {
        st.held.values().filter(|h| h.existing_sandbox.is_none() && h.thread.as_ref() == Some(thread)).count()
    }

    /// How many more jobs the thread `ask` is held to the share of may run
    /// now. None: it is held to none ([`Ask::shares`]).
    fn thread_left(&self, st: &State, ask: &Ask) -> Option<usize> {
        ask.shares().map(|thread| self.pace.per_thread_max_jobs.max(1).saturating_sub(Self::running_for(st, thread)))
    }

    /// Whether a workspace newer than the one taken up last (or the first)
    /// was taken up. The first may be older than a routing told since
    /// ([`Scheduler::take_routing`]): it is taken up all the same, as jobs
    /// need its providers, but for that routing.
    fn take_up(&self, providers: &[(SandboxProviderId, String, bool)], limits: &SandboxJobLimits, timezone: &str, rev: u64) -> bool {
        {
            let mut st = self.state();
            if st.configured && rev < st.workspace_rev.max(st.routing_rev) {
                return false;
            }
            let newer = !st.configured || rev > st.workspace_rev;
            st.configured = true;
            st.workspace_rev = rev;
            st.order = providers.iter().map(|(id, ..)| id.clone()).collect();
            st.providers = providers.iter().map(|(id, name, heavy)| (id.clone(), Known { name: name.clone(), limits: limits.of(id), heavy: *heavy })).collect();
            let State { paused, providers, .. } = &mut *st;
            paused.retain(|id, _| providers.contains_key(id));
            let told = std::mem::take(&mut st.routing_told);
            if rev < st.routing_rev {
                for (id, (routing, until)) in told {
                    if let Some(known) = st.providers.get_mut(&id) {
                        (known.limits.routing, known.limits.pinned_until) = (routing, until);
                    }
                }
            }
            (st.heavy_cap, st.default_at_once) = self.default_caps(st.providers.values());
            st.at_once_set = limits.at_once.is_some();
            // The sandboxes' limit, where set, stands in for an unset `at_once`.
            st.heavy_alone = self.hub_at_once_override.is_none() && limits.at_once.is_none() && limits.sandboxes_at_once.is_none();
            st.at_once = limits.jobs_at_once(cap_of(st.default_at_once)).as_usize();
            st.sandboxes_at_once_set = limits.sandboxes_at_once.is_some();
            st.sandboxes_at_once = limits.sandboxes_at_once().as_usize();
            st.threads_at_once_set = limits.threads_at_once.is_some();
            st.threads_at_once = limits.threads_at_once().as_usize();
            st.timezone = timezone.to_owned();
            newer
        }
    }

    /// The heavy-job ones' `max_jobs` of `providers` together, and the most
    /// at once by default with those alone.
    fn default_caps<'a>(&self, providers: impl Iterator<Item = &'a Known>) -> (usize, usize) {
        let heavy = providers.filter(|k| k.heavy).fold(0usize, |sum, k| sum.saturating_add(k.limits.max_jobs().as_usize()));
        let default = match self.hub_at_once_override {
            // Held to its bounds when the scheduler was made.
            Some(n) => n,
            // A heavy-job provider set unlimited is never held back by
            // a default: the workspace follows it, unlimited too.
            None if heavy == usize::MAX => usize::MAX,
            None => heavy.max(pill_proto::places::WORKSPACE_JOBS_DEFAULT as usize).clamp(1, pill_proto::places::SANDBOX_JOBS_MOST as usize),
        };
        (heavy, default)
    }

    /// The caps as they would be were the providers `told` the only ones:
    /// what a reader told of those alone is said. A cap the member set for
    /// the workspace (its jobs', or the sandboxes' that stands in for it),
    /// or the hub's own, is no provider's, and stays.
    pub fn caps_kept_to(&self, told: impl Fn(&SandboxProviderId) -> bool) -> Caps {
        let st = self.state();
        let (heavy, default_at_once) = self.default_caps(st.providers.iter().filter(|(id, _)| told(id)).map(|(_, k)| k));
        Caps { at_once: if st.at_once_set || st.sandboxes_at_once_set { st.at_once } else { default_at_once }, default_at_once, heavy }
    }

    /// A job asks for a provider: given one at once when one has room, else
    /// it waits in line.
    pub fn ask(&self, ask: Ask) -> Waiting {
        let (tx, rx) = oneshot::channel();
        let ticket = {
            let mut st = self.state();
            let ticket = st.next;
            st.next += 1;
            let back = Self::back_for(&mut st, &ask);
            // Said to run next before it asked: first in line from the first
            // look on, never after a job that look would give its slot to.
            if ask.run_next {
                st.firsts += 1;
                let said = st.firsts;
                st.first.insert(ticket, said);
            }
            st.queue.push(Entry { ticket, ask, tx });
            for provider in &back {
                Self::note_capacity_freed(&mut st, provider);
            }
            ticket
        };
        self.pump(Instant::now());
        // It waits, for a provider none waited for: jobs pinned there that
        // are still to pack their folders look again. Another after the same
        // one changes nothing for them, so a burst wakes them once.
        if self.waits_for_more(ticket) {
            self.changed();
        }
        // The run loop keeps time for it from now on: its wait for overflow,
        // a cooldown's end, the limits read again.
        self.wake.notify_one();
        let scheduler = self.me.upgrade().expect("the scheduler is held while it is asked");
        Waiting { scheduler, ticket, rx, said: None }
    }

    /// A waiting job is said to run next: from now on it goes ahead of
    /// every other waiting job (the latest said first) for the next room
    /// it may take, and is urgent ([`Ask::urgent`]). It still waits for room:
    /// on its providers' caps and the workspace's, never past them. False: the
    /// ticket waits no more (it was given a provider, refused, or left).
    pub fn run_next(&self, ticket: u64) -> bool {
        {
            let mut st = self.state();
            let Some(entry) = st.queue.iter_mut().find(|e| e.ticket == ticket) else { return false };
            entry.ask.run_next = true;
            st.firsts += 1;
            let said = st.firsts;
            st.first.insert(ticket, said);
        }
        self.pump(Instant::now());
        self.wake.notify_one();
        true
    }

    fn leave(&self, ticket: u64) {
        let gone = {
            let mut st = self.state();
            st.first.remove(&ticket);
            let before = st.queue.len();
            st.queue.retain(|e| e.ticket != ticket);
            let gone = st.queue.len() != before;
            if gone {
                Self::prune_recovered_full(&mut st);
            }
            gone
        };
        if gone {
            // A job that left may have held others back from a fair turn.
            self.wake.notify_one();
        }
    }

    /// A job already running on `provider` when the hub started again
    /// (reattached to its sandbox): counted as holding its room there at
    /// once, never queued behind a job waiting, nor held to a cap (it runs
    /// whatever the caps say now), so what runs and how many minutes it
    /// uses stay true. Its room is let go as any other's, with its grant.
    /// `existing_sandbox`: the kept sandbox it was run in, whose room it
    /// holds rather than a slot ([`Ask::existing_sandbox`]). `thread`: whose
    /// share it counts toward ([`Ask::thread`]).
    pub fn attach(&self, provider: SandboxProviderId, group: String, thread: Option<ThreadId>, existing_sandbox: Option<String>) -> Grant {
        let now = Instant::now();
        let number = {
            let mut st = self.state();
            let number = st.next;
            st.next += 1;
            st.held.insert(number, Held::new(provider.clone(), group, thread, now, None, 0, existing_sandbox));
            number
        };
        self.changed();
        Grant { provider, reason: PlacementReason::Pinned, permit: Permit { scheduler: self.me.clone(), number }, at: now, lately_paused: false }
    }

    /// A job lets its provider go: one that ran with its minutes counted,
    /// one nothing ran for as if it was never given it
    /// ([`Grant::discard_unstarted`]).
    fn let_go(&self, number: u64, how: LetGo) {
        let now = Instant::now();
        let notices = {
            let mut st = self.state();
            // However it ended, it asks its provider no more: another may.
            st.paused.values_mut().filter(|pause| pause.probe == Some(number)).for_each(|pause| pause.probe = None);
            let unstarted = if how == LetGo::Ran { None } else { Self::forget_unstarted(&mut st, number) };
            let notices = self.count(&mut st, now, crate::now_ms());
            let gone = if how == LetGo::Ran { st.held.remove(&number) } else { unstarted };
            if let Some(gone) = gone.filter(|h| h.existing_sandbox.is_none()) {
                if how == LetGo::Unstarted {
                    Self::take_saved(&mut st, number, gone);
                } else if how == LetGo::Ran || gone.recovered {
                    Self::note_capacity_freed(&mut st, &gone.provider);
                }
                Self::prune_saved_full(&mut st);
            }
            notices
        };
        self.post(notices);
        self.save();
        self.pump(now);
        // Its provider has room again (unless a waiting job took it).
        self.changed();
        self.room();
    }

    /// A sandbox is gone from `provider`: one more of the jobs in line that
    /// it turned away for capacity may ask it again, though one after it may
    /// take the job ([`Self::scan`]). One each, so a provider still full
    /// turns one job away and never the whole line. With a try for each of
    /// those already, it is saved for one out of line on another provider.
    fn note_capacity_freed(st: &mut State, provider: &SandboxProviderId) {
        let tries = st.recovered_full.get(provider).copied().unwrap_or(0);
        if tries < Self::turned_away_by(&st.queue, provider) {
            st.recovered_full.insert(provider.clone(), tries + 1);
        } else {
            Self::save_tries(st, provider, 1);
        }
    }

    /// Lets go the tries no job in line is left for: never kept for one
    /// turned away later, only for those out of line on another provider.
    fn prune_recovered_full(st: &mut State) {
        let State { recovered_full, queue, .. } = &mut *st;
        let mut past: Vec<(SandboxProviderId, usize)> = Vec::new();
        recovered_full.retain(|provider, tries| {
            let waiting = Self::turned_away_by(queue, provider);
            if *tries > waiting {
                past.push((provider.clone(), *tries - waiting));
                *tries = waiting;
            }
            *tries > 0
        });
        for (provider, tries) in past {
            Self::save_tries(st, &provider, tries);
        }
    }

    /// Saves tries at `provider` for the jobs given another one by now that
    /// it turned away before ([`State::saved_full`]).
    fn save_tries(st: &mut State, provider: &SandboxProviderId, tries: usize) {
        let saved = st.next;
        st.saved_full.entry(provider.clone()).or_default().extend(std::iter::repeat_n(saved, tries));
        Self::prune_saved_full(st);
    }

    /// Lets go the saved tries no job is left for. Past one for each, the
    /// oldest go: a newer one is for every job an older one is for.
    fn prune_saved_full(st: &mut State) {
        let State { saved_full, held, .. } = st;
        saved_full.retain(|provider, saved| {
            let jobs: Vec<u64> = held.iter().filter(|(_, h)| h.full_elsewhere.iter().any(|(p, _)| p == provider)).map(|(number, _)| *number).collect();
            saved.retain(|at| jobs.iter().any(|number| number < at));
            saved.drain(..saved.len().saturating_sub(jobs.len()));
            !saved.is_empty()
        });
    }

    /// The job that held `number` was turned away there too: it takes a try
    /// saved for it at each other provider that has one, for as it asks
    /// again ([`Self::back_for`]).
    fn take_saved(st: &mut State, number: u64, gone: Held) {
        for (provider, until) in gone.full_elsewhere {
            let Some(saved) = st.saved_full.get_mut(&provider) else { continue };
            let Some(at) = saved.iter().position(|at| number < *at) else { continue };
            saved.remove(at);
            st.returning_full.push_back((gone.group.clone(), provider, until));
        }
        let over = st.returning_full.len().saturating_sub(RETURNING_MOST);
        st.returning_full.drain(..over);
    }

    /// The providers `ask` comes back to line with a try for
    /// ([`State::returning_full`]), no longer kept there.
    fn back_for(st: &mut State, ask: &Ask) -> Vec<SandboxProviderId> {
        if ask.existing_sandbox.is_some() {
            return Vec::new();
        }
        let mut back = Vec::new();
        for (provider, out) in &ask.out {
            let Out::Full(until) = out else { continue };
            if let Some(at) = st.returning_full.iter().position(|(group, p, over)| *group == ask.group && p == provider && over == until) {
                st.returning_full.remove(at);
                back.push(provider.clone());
            }
        }
        back
    }

    /// How many jobs in line `provider` turned away for capacity: those run
    /// in a kept sandbox left out, as they need none of it.
    fn turned_away_by(queue: &[Entry], provider: &SandboxProviderId) -> usize {
        queue.iter().filter(|e| e.ask.existing_sandbox.is_none() && matches!(e.ask.out.get(provider), Some(Out::Full(_)))).count()
    }

    /// Takes back what giving a job its provider counted: its minutes so
    /// far (each tick counts them), and its group's turn, unless that was
    /// served again since (then the later one goes back to before this).
    /// What it held, for its caller to do the rest.
    fn forget_unstarted(st: &mut State, number: u64) -> Option<Held> {
        let gone = st.held.remove(&number)?;
        let State { held, used, served, dirty, .. } = &mut *st;
        for (used, counted) in [(&mut used.day_s, gone.day_s), (&mut used.month_s, gone.month_s)] {
            if let Some(secs) = used.get_mut(gone.provider.as_str()).filter(|_| counted > 0.0) {
                *secs = (*secs - counted).max(0.0);
                *dirty = true;
            }
        }
        for later in held.values_mut().filter(|h| h.group == gone.group && h.prev_served == Some(gone.served_stamp)) {
            later.prev_served = gone.prev_served;
        }
        if served.get(&gone.group) == Some(&gone.served_stamp) {
            match gone.prev_served {
                Some(prev) => served.insert(gone.group.clone(), prev),
                None => served.remove(&gone.group),
            };
        }
        Some(gone)
    }

    /// When each of `ids`' cooldowns for a job of `shape` (its
    /// [`Ask::capacity_key`]) ends or ended, as told so far: none for one
    /// that never cooled down.
    pub fn cooling_until<'a>(&self, ids: impl IntoIterator<Item = &'a SandboxProviderId>, shape: Option<&str>) -> HashMap<SandboxProviderId, Instant> {
        let st = self.state();
        ids.into_iter().filter_map(|id| st.cooling.get(id).into_iter().chain(shape_cooling_until(&st, id, shape)).max().map(|until| (id.clone(), *until))).collect()
    }

    /// The provider said it is out of capacity: passed over for a while,
    /// until the time it returns.
    pub fn capacity_exhausted(&self, provider: &SandboxProviderId) -> Instant {
        self.capacity_exhausted_for(provider, None)
    }

    /// The provider said it is out of capacity for a job of `shape` (its
    /// [`Ask::capacity_key`]): None, the default shape, cools the provider
    /// down for every job; a shape, for jobs of that shape alone (it may
    /// still have room for smaller ones), never said as the provider's own
    /// cooldown. Returns when it ends.
    pub fn capacity_exhausted_for(&self, provider: &SandboxProviderId, shape: Option<&str>) -> Instant {
        let now = Instant::now();
        let until = now + self.pace.cooldown;
        {
            let mut st = self.state();
            match shape {
                None => {
                    st.cooling.insert(provider.clone(), until);
                    // What was let go there before is no room now: no try
                    // is left, saved, or to be given back.
                    st.recovered_full.remove(provider);
                    st.saved_full.remove(provider);
                    st.returning_full.retain(|(_, p, _)| p != provider);
                    st.held.values_mut().filter(|h| h.provider == *provider).for_each(|h| h.recovered = false);
                }
                Some(key) => {
                    // Those over are let go: it never grows past the shapes
                    // cooling now.
                    st.shape_cooling.retain(|_, shapes| {
                        shapes.retain(|_, u| *u > now);
                        !shapes.is_empty()
                    });
                    st.shape_cooling.entry(provider.clone()).or_default().insert(key.to_owned(), until);
                }
            }
        }
        self.wake.notify_one();
        self.changed();
        until
    }

    /// The provider failed a job: after enough in a row it is passed over,
    /// and the member told.
    pub fn failed(&self, provider: &SandboxProviderId) {
        let notice = self.failed_at(provider, Instant::now());
        self.post(notice.into_iter().collect());
        self.wake.notify_one();
        self.changed();
    }

    fn failed_at(&self, provider: &SandboxProviderId, now: Instant) -> Option<Notice> {
        let mut st = self.state();
        st.last_failed.insert(provider.clone(), now);
        let n = {
            let n = st.failures.entry(provider.clone()).or_default();
            *n += 1;
            *n
        };
        if n < self.pace.breaker_after.max(1) {
            return None;
        }
        let was_open = st.open_until.get(provider).is_some_and(|until| *until > now);
        st.open_until.insert(provider.clone(), now + self.pace.breaker_open);
        if was_open {
            return None;
        }
        let name = st.providers.get(provider).map(|k| k.name.clone()).unwrap_or_else(|| "A sandbox provider".into());
        let minutes = self.pace.breaker_open.as_secs().div_ceil(60).max(1);
        Some(Notice {
            key: format!("sandbox-breaker:{provider}:{}", crate::now_ms() / 60_000),
            text: format!("{name} failed {n} sandbox jobs in a row. Heavy jobs skip it for {minutes} min and fail over to the next provider. Check its plugin and key in Settings, Places, Cloud sandboxes."),
        })
    }

    /// A job given the provider at `since` had its command run there (it
    /// exited, or was stopped or out of time after it started while its
    /// looks answered): the provider did its part, so its failures in a row
    /// start again and its breaker closes. Not when it failed a job since
    /// then: a long job ending hours later never clears failures newer than
    /// its own start, nor closes the breaker they opened.
    ///
    /// Said at the job's end, never once its start is confirmed: the folder
    /// is unpacked after the start answers, and a sandbox lost after that is
    /// only seen by later looks, so a confirmed start alone proves nothing.
    pub fn succeeded_since(&self, provider: &SandboxProviderId, since: Instant) {
        let closed = {
            let mut st = self.state();
            if st.last_failed.get(provider).is_some_and(|at| *at >= since) {
                return;
            }
            st.failures.remove(provider);
            st.open_until.remove(provider).is_some_and(|until| until > Instant::now())
        };
        if closed {
            // Jobs held back by its breaker may start on it now.
            self.wake.notify_one();
            self.changed();
        }
    }

    /// Counts minutes used on a provider today and this month, as jobs
    /// running on it would have (tests elsewhere in the hub).
    #[cfg(test)]
    pub(crate) fn count_minutes(&self, provider: &SandboxProviderId, minutes: f64) {
        let mut st = self.state();
        let (day, month) = periods(crate::now_ms(), &st.timezone);
        st.used.day = day;
        st.used.month = month;
        *st.used.day_s.entry(provider.to_string()).or_default() += minutes * 60.0;
        *st.used.month_s.entry(provider.to_string()).or_default() += minutes * 60.0;
    }

    /// Whether a provider's breaker is open now (tests elsewhere in the hub).
    #[cfg(test)]
    pub(crate) fn breaker_open(&self, provider: &SandboxProviderId) -> bool {
        self.state().open_until.get(provider).is_some_and(|until| *until > Instant::now())
    }

    /// How many follow-up jobs run in a provider's kept `sandbox` now
    /// (tests elsewhere in the hub).
    #[cfg(test)]
    pub(crate) fn followups_in(&self, provider: &SandboxProviderId, sandbox: &str) -> usize {
        Self::followup_running_on(&self.state(), provider, sandbox)
    }

    fn post(&self, notices: Vec<Notice>) {
        for notice in notices {
            let _ = self.notices.send(notice);
        }
    }

    /// The minutes used, written to disk when they changed: one write at a
    /// time, each to a file of its own renamed into place, so two jobs ending
    /// together never tear it.
    fn save(&self) {
        let Some(file) = &self.used_file else { return };
        let mut writes = self.saving.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let body = {
            let mut st = self.state();
            if !st.dirty {
                return;
            }
            st.dirty = false;
            serde_json::to_vec(&st.used).unwrap_or_default()
        };
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        *writes += 1;
        let tmp = file.with_extension(format!("json.{}-{}.tmp", std::process::id(), *writes));
        let kept = std::fs::write(&tmp, body).and_then(|()| std::fs::rename(&tmp, file));
        if kept.is_err() {
            let _ = std::fs::remove_file(&tmp);
            // Written again next time.
            self.state().dirty = true;
        }
    }

    /// Counts the time each job held its provider since last counted into
    /// the day's and the month's minutes, and the budget notices now due.
    fn count(&self, st: &mut State, now: Instant, wall: Millis) -> Vec<Notice> {
        // Before the workspace's time zone is known, its day is not: the
        // minutes kept are left as they are.
        if !st.configured {
            return Vec::new();
        }
        let (day, month) = periods(wall, &st.timezone);
        if st.used.day != day {
            st.used.day = day.clone();
            st.used.day_s.clear();
            st.held.values_mut().for_each(|h| h.day_s = 0.0);
            st.used.warned.retain(|w| !w.contains(":d:"));
            st.dirty = true;
        }
        if st.used.month != month {
            st.used.month = month.clone();
            st.used.month_s.clear();
            st.held.values_mut().for_each(|h| h.month_s = 0.0);
            st.used.warned.retain(|w| !w.contains(":m:"));
            st.dirty = true;
        }
        let State { held, used, dirty, .. } = &mut *st;
        for h in held.values_mut() {
            let secs = now.saturating_duration_since(h.counted_to).as_secs_f64();
            if secs > 0.0 {
                *used.day_s.entry(h.provider.to_string()).or_default() += secs;
                *used.month_s.entry(h.provider.to_string()).or_default() += secs;
                h.day_s += secs;
                h.month_s += secs;
                h.counted_to = now;
                *dirty = true;
            }
        }
        let mut notices = Vec::new();
        let order = st.order.clone();
        for id in order {
            let Some(known) = st.providers.get(&id).cloned() else { continue };
            for (kind, budget, used_s, period, word) in [
                ("d", known.limits.daily_minutes, st.used.day_s.get(id.as_str()).copied().unwrap_or(0.0), &day, "daily"),
                ("m", known.limits.monthly_minutes, st.used.month_s.get(id.as_str()).copied().unwrap_or(0.0), &month, "monthly"),
            ] {
                let Some(budget) = budget.filter(|b| *b > 0) else { continue };
                let used_min = used_s / 60.0;
                let share = used_min / f64::from(budget);
                // The highest step crossed and not yet said: a jump past two
                // says the higher alone.
                let Some(step) = [100u32, 80, 50].into_iter().find(|s| share * 100.0 >= f64::from(*s)) else { continue };
                let mark = format!("{id}:{kind}:{step}");
                if st.used.warned.contains(&mark) {
                    continue;
                }
                for lower in [50u32, 80, 100].into_iter().filter(|s| *s <= step) {
                    st.used.warned.insert(format!("{id}:{kind}:{lower}"));
                }
                st.dirty = true;
                let used_min = used_min.floor() as u64;
                let text = if step >= 100 {
                    format!("{} used its {word} sandbox job minutes ({used_min} of {budget} min). It takes no more overflow or failover jobs this period: they wait for the providers ahead of it. Jobs pinned to it still run.", known.name)
                } else {
                    format!("{} has used {step}% of its {word} sandbox job minutes ({used_min} of {budget} min). At 100% it stops taking overflow or failover jobs.", known.name)
                };
                notices.push(Notice { key: format!("sandbox-budget:{id}:{kind}:{period}:{step}"), text });
            }
        }
        notices
    }

    /// Whether a provider's minute budget is spent this period.
    fn spent(st: &State, id: &SandboxProviderId, known: &Known) -> bool {
        let over = |budget: Option<u32>, used_s: Option<f64>| budget.filter(|b| *b > 0).is_some_and(|b| used_s.unwrap_or(0.0) / 60.0 >= f64::from(b));
        over(known.limits.daily_minutes, st.used.day_s.get(id.as_str()).copied()) || over(known.limits.monthly_minutes, st.used.month_s.get(id.as_str()).copied())
    }

    /// Which of a provider's budgets is spent, in words.
    fn spent_words(st: &State, id: &SandboxProviderId, known: &Known) -> String {
        let over = |budget: Option<u32>, used_s: Option<f64>| budget.filter(|b| *b > 0).is_some_and(|b| used_s.unwrap_or(0.0) / 60.0 >= f64::from(b));
        let which = if over(known.limits.daily_minutes, st.used.day_s.get(id.as_str()).copied()) { "daily" } else { "monthly" };
        format!("{} used its {which} sandbox job minutes", known.name)
    }

    /// Every job running on a provider, as it is said: its slots taken
    /// ([`Self::cap_running_on`]) and those in kept sandboxes.
    fn running_on(st: &State, id: &SandboxProviderId) -> usize {
        st.held.values().filter(|h| &h.provider == id).count()
    }

    /// The jobs that take one of a provider's `max_jobs`: those a sandbox
    /// was made for.
    fn cap_running_on(st: &State, id: &SandboxProviderId) -> usize {
        st.held.values().filter(|h| &h.provider == id && h.existing_sandbox.is_none()).count()
    }

    /// The jobs a sandbox was made for, on every provider.
    fn cap_held_all(st: &State) -> usize {
        st.held.values().filter(|h| h.existing_sandbox.is_none()).count()
    }

    /// The follow-up jobs running in a provider's kept `sandbox`.
    fn followup_running_on(st: &State, id: &SandboxProviderId, sandbox: &str) -> usize {
        st.held.values().filter(|h| &h.provider == id && h.existing_sandbox.as_deref() == Some(sandbox)).count()
    }

    /// The waiting jobs, as indices into the queue, in the order they are
    /// served: those said to run next first, the latest said first
    /// ([`Scheduler::run_next`]); then those of high priority, the oldest
    /// first; then round-robin by group; then those past their thread's
    /// share ([`Pace::per_thread_max_jobs`]), the oldest first, which push
    /// no other job of their group back. A job's rank is
    /// how many of its group's run or wait ahead of it; within a rank, the
    /// group served longest ago (or never) goes first, then the job that
    /// waited longest. Jobs a sandbox is made for are ranked by those alone,
    /// and each kept sandbox's follow-ups by that sandbox's (then the one
    /// that waited longest): neither ever pushes the other's back.
    fn fair(&self, st: &State, now: Instant) -> Vec<usize> {
        self.fair_without(st, now, &HashSet::new())
    }

    /// [`Self::fair`], leaving out the jobs whose tickets are in `skip`
    /// (already given a provider, or told they never get one, earlier in
    /// the same pass): they neither rank nor push another of their
    /// project's back, as each runs already (and is counted so) or is gone.
    fn fair_without(&self, st: &State, now: Instant, skip: &HashSet<u64>) -> Vec<usize> {
        let queue = &st.queue;
        let mut by_age: Vec<usize> = (0..queue.len()).filter(|&i| !skip.contains(&queue[i].ticket)).collect();
        by_age.sort_by_key(|&i| (queue[i].ask.since, queue[i].ticket));
        let mut seen: HashMap<_, usize> = HashMap::new();
        for h in st.held.values() {
            let kept = h.existing_sandbox.as_deref().map(|sandbox| (Some(&h.provider), sandbox));
            *seen.entry((kept, h.group.as_str())).or_default() += 1;
        }
        // How many jobs each thread runs, and has ahead of the next here.
        let mut shares: HashMap<&ThreadId, usize> = HashMap::new();
        for thread in st.held.values().filter(|h| h.existing_sandbox.is_none()).filter_map(|h| h.thread.as_ref()) {
            *shares.entry(thread).or_default() += 1;
        }
        let share = self.pace.per_thread_max_jobs.max(1);
        let mut keyed: Vec<(FairKey, usize)> = by_age
            .into_iter()
            .map(|i| {
                let group = queue[i].ask.group.as_str();
                let kept = queue[i].ask.kept();
                let high = queue[i].ask.high_priority;
                let within_share = |thread| {
                    let n = shares.entry(thread).or_default();
                    *n += 1;
                    *n <= share
                };
                let ready = queue[i].ask.not_before.is_none_or(|at| at <= now) && queue[i].ask.shares().is_none_or(within_share);
                let rank = if ready {
                    let n = seen.entry((kept, group)).or_default();
                    *n += 1;
                    *n - 1
                } else {
                    usize::MAX
                };
                // Said to run next: ahead of every rank, the latest said
                // first; any other job after all of them.
                let first = st.first.get(&queue[i].ticket).map_or(u64::MAX, |said| u64::MAX - 1 - said);
                // When its group was last given a slot: nothing to a
                // follow-up, which takes none.
                let served = if kept.is_none() { st.served.get(group).copied().unwrap_or(0) } else { 0 };
                // Of high priority: the oldest first, whosever it is. It
                // still counts ahead of its group's others.
                let (rank, served) = if high && ready { (0, 0) } else { (rank, served) };
                ((!ready, first, !high, rank, served), i)
            })
            .collect();
        // Stable: within a key, the oldest first.
        keyed.sort_by_key(|(key, _)| *key);
        keyed.into_iter().map(|(_, i)| i).collect()
    }

    /// Where a waiting job may start now, and why there; or that it waits;
    /// or that it never can.
    fn choose(&self, st: &State, ask: &Ask, now: Instant) -> Pick {
        self.choose_with_extra(st, ask, now, &HashMap::new(), &st.recovered_full)
    }

    /// [`Self::choose`] as if each provider in `extra` ran that many more
    /// jobs: what a dry run of [`Self::pump`] places on it counts toward
    /// its `max_jobs`. `recovered`: the tries left
    /// ([`State::recovered_full`]), less those that dry run used.
    fn choose_with_extra(&self, st: &State, ask: &Ask, now: Instant, extra: &HashMap<SandboxProviderId, usize>, recovered: &HashMap<SandboxProviderId, usize>) -> Pick {
        self.choose_in(st, ask, now, extra, &FollowupsOnTheirWay::new(), recovered, true)
    }

    /// [`Self::choose_with_extra`], and as if each kept sandbox in
    /// `followups` ran that many more; a wait for overflow past a busy
    /// provider (`after_wait`) counted as over once it is when `waited`,
    /// never otherwise (a dry run: [`Scheduler::probe_with_extra`]).
    #[allow(clippy::too_many_arguments)]
    fn choose_in(&self, st: &State, ask: &Ask, now: Instant, extra: &HashMap<SandboxProviderId, usize>, followups: &FollowupsOnTheirWay, recovered: &HashMap<SandboxProviderId, usize>, waited_counts: bool) -> Pick {
        // Every provider it may still run on was removed (or failed it): it
        // can never start, so it is told now rather than left waiting.
        if ask.candidates.iter().filter(|id| !ask.out.get(*id).is_some_and(Out::is_failed)).all(|id| !st.providers.contains_key(id)) {
            let why = if ask.candidates.iter().all(|id| ask.out.get(id).is_some_and(Out::is_failed)) {
                "every sandbox provider it may run on failed it"
            } else {
                "the sandbox provider it may run on was removed"
            };
            return Pick::Never(why.into());
        }
        if ask.not_before.is_some_and(|at| at > now) {
            return Pick::Wait;
        }
        // Past its thread's share, it waits whatever room there is; but one
        // that can never start is told all the same.
        if self.thread_left(st, ask) == Some(0) {
            return match Self::scan(st, ask, now, extra, recovered, waited_counts, 0).0 {
                never @ Pick::Never(_) => never,
                _ => Pick::Wait,
            };
        }
        // Run in a sandbox kept already: none is made, so neither the
        // provider's cap, those on their way to it (`extra`) nor its
        // cooldown hold it back; its sandbox's own room alone does, those on
        // their way into it counted (`followups`).
        if let Some(sandbox) = ask.existing_sandbox.as_deref() {
            let Some(id) = ask.candidates.iter().find(|id| !is_excluded(ask.out.get(*id), now) && st.providers.contains_key(*id)) else { return Pick::Wait };
            let on_their_way = followups.get(&(id.clone(), sandbox.to_owned())).copied().unwrap_or(0);
            let room = Self::followup_running_on(st, id, sandbox).saturating_add(on_their_way) < self.pace.followup_at_once.max(1);
            return if room { Pick::Now(id.clone(), PlacementReason::Pinned) } else { Pick::Wait };
        }
        // Turned away by one for capacity, it waits for one after it that
        // may take it but for its cap, though the first one's cooldown is
        // over: that one may have room by its own cap alone (its host is
        // full), and would turn it away again, for ever; unless a sandbox
        // there is gone since (`recovered`). One with none such after it is
        // asked again: a job never waits behind a busy provider ahead of it
        // while newer jobs overflow past that one.
        let mut ask_again_from = 0;
        let full_over = |id: &SandboxProviderId| matches!(ask.out.get(id), Some(Out::Full(until)) if *until <= now);
        if !ask.pinned && ask.candidates.iter().any(full_over) {
            let (pick, at_cap) = Self::scan(st, ask, now, extra, recovered, waited_counts, usize::MAX);
            if !matches!(pick, Pick::Wait) {
                return pick;
            }
            ask_again_from = at_cap.map_or(0, |(_, last)| last + 1);
        }
        Self::scan(st, ask, now, extra, recovered, waited_counts, ask_again_from).0
    }

    /// One look at a job's providers in order, for [`Self::choose_in`]: what
    /// it is given, and the first and the last (their places in its order)
    /// that may take it but for their caps. One that turned it away for
    /// capacity is passed over while it cools down, and after too when it is
    /// before `ask_again_from` in its order, unless it has room and a try
    /// left in `recovered`. One that is pinned-only, and not named, is gone
    /// by as if it were not there, whatever became of it: but never onto one
    /// whose minutes are spent, as with failover.
    fn scan(st: &State, ask: &Ask, now: Instant, extra: &HashMap<SandboxProviderId, usize>, recovered: &HashMap<SandboxProviderId, usize>, waited_counts: bool, ask_again_from: usize) -> (Pick, Option<(usize, usize)>) {
        // Why each provider ahead was passed over: full by its cap, out of
        // capacity (or cooling down), or failed. `held` notes one that may
        // take the job again later (its breaker closes); `spent` the
        // providers failover would go to but whose minutes are spent.
        let (mut full, mut failed, mut held) = (false, false, false);
        let mut at_cap: Option<(usize, usize)> = None;
        let mut spent: Vec<String> = Vec::new();
        // Whether any was gone by as pinned-only; those that may take the
        // job once they no longer are (never one that failed it), by name;
        // and whether one's time is to be up by itself.
        let mut gone_by = false;
        let (mut aside, mut aside_ends): (Vec<&str>, bool) = (Vec::new(), false);
        for (n, id) in ask.candidates.iter().enumerate() {
            let Some(known) = st.providers.get(id) else {
                failed = true;
                continue;
            };
            let cooling = || is_cooling(st, id, ask.capacity_key.as_deref(), now);
            let broken = || st.open_until.get(id).is_some_and(|until| *until > now);
            let on_their_way = extra.get(id).copied().unwrap_or(0);
            let paused = || Self::held_by_pause(st, ask, id, now, on_their_way);
            let room = || Self::has_room(st, id, known, on_their_way, ask.urgent());
            // Only where it could start: else it is passed over as full, as
            // ever, never as busy or failing, which those after it weigh.
            let try_again = || recovered.get(id).is_some_and(|tries| *tries > 0) && !cooling() && !broken() && !paused() && room();
            match ask.out.get(id) {
                // Neither full nor failed, whatever it told this job before:
                // the next one is its first.
                out if Self::set_aside(st, ask, id) => {
                    gone_by = true;
                    if !out.is_some_and(Out::is_failed) {
                        aside.push(&known.name);
                        aside_ends |= known.limits.pinned_until.is_some();
                    }
                    continue;
                }
                Some(Out::Failed) => {
                    failed = true;
                    continue;
                }
                out @ Some(Out::Full(_)) if is_excluded(out, now) || (n < ask_again_from && !try_again()) => {
                    full = true;
                    continue;
                }
                // Paused by its operator for now: passed over as failed (a
                // provider after it takes the job as failover), and held,
                // as one whose breaker is open: it may take the job later.
                out @ Some(Out::Paused(_)) if is_excluded(out, now) => {
                    failed = true;
                    held = true;
                    continue;
                }
                _ => {}
            }
            let (cooling, room) = (cooling(), room());
            if ask.pinned {
                let pick = if room && !cooling { Pick::Now(id.clone(), PlacementReason::Pinned) } else { Pick::Wait };
                return (pick, None);
            }
            if broken() || paused() {
                failed = true;
                held = true;
                continue;
            }
            if cooling {
                full = true;
                continue;
            }
            // Overflow whenever one ahead is healthy but busy or full, even
            // if another ahead failed: its policy and the job's own say.
            // Failover only past providers that failed alone.
            let reason = if at_cap.is_some() || full {
                PlacementReason::Overflow
            } else if failed {
                PlacementReason::Failover
            } else {
                PlacementReason::Primary
            };
            match reason {
                PlacementReason::Overflow => {
                    if !ask.overflow {
                        return (Pick::Wait, at_cap);
                    }
                    let waited = now.saturating_duration_since(ask.since);
                    let allowed = match known.limits.overflow() {
                        OverflowPolicy::Never => false,
                        OverflowPolicy::WhenFull => true,
                        // Past a provider out of capacity at once; past one
                        // merely busy, once the job waited.
                        OverflowPolicy::AfterWait => at_cap.is_none() || (waited_counts && waited >= Duration::from_secs(u64::from(known.limits.overflow_wait_s()))),
                    };
                    if !allowed || Self::spent(st, id, known) {
                        continue;
                    }
                }
                // A spent budget holds failover back too: a broken first
                // provider never runs up a paid one past its minutes. Nor
                // does one set aside, though the next is a job's first.
                _ if (failed || gone_by) && Self::spent(st, id, known) => {
                    spent.push(Self::spent_words(st, id, known));
                    continue;
                }
                _ => {}
            }
            if !room {
                at_cap = Some((at_cap.map_or(n, |(first, _)| first), n));
                continue;
            }
            return (Pick::Now(id.clone(), reason), at_cap);
        }
        // Every provider ahead failed for good and every one left has spent
        // its minutes, or is pinned-only until somebody turns that off: it
        // would wait for a new day or month, or for ever, so it is told.
        if !(at_cap.is_some() || full || held || aside_ends) {
            let mut whys = Vec::new();
            if !spent.is_empty() {
                let ahead = if failed || aside.is_empty() { "the providers ahead failed and " } else { "" };
                whys.push(format!("{ahead}{}", spent.join(" and ")));
            }
            if !aside.is_empty() {
                whys.push(pinned_only_refused(&aside));
            }
            if !whys.is_empty() {
                return (Pick::Never(whys.join("; ")), at_cap);
            }
        }
        (Pick::Wait, at_cap)
    }

    /// The providers `ask` may take once they have room, in its order: the
    /// one it is pinned to, else its first and those behind it that its
    /// overflow or failover may reach, as [`Self::choose_in`] passes
    /// providers over. Never one that failed it, nor one closed to it (its
    /// overflow policy or the job's own, spent minutes). One whose breaker
    /// is open, or taken as paused (by the job or for every one), may take
    /// the job later: it is reached, and so are those behind it, by
    /// failover. One that is pinned-only, and not named, is not; those
    /// behind it are, unless their minutes are spent.
    fn reach(st: &State, ask: &Ask, now: Instant) -> Vec<SandboxProviderId> {
        let (mut busy, mut failed, mut gone_by) = (false, false, false);
        let mut reached = Vec::new();
        for id in &ask.candidates {
            if Self::set_aside(st, ask, id) {
                gone_by = true;
                continue;
            }
            let out = ask.out.get(id);
            let Some(known) = st.providers.get(id).filter(|_| !out.is_some_and(Out::is_failed)) else {
                failed = true;
                continue;
            };
            if ask.pinned {
                return vec![id.clone()];
            }
            let closed = busy && (!ask.overflow || known.limits.overflow() == OverflowPolicy::Never);
            if closed || ((busy || failed || gone_by) && Self::spent(st, id, known)) {
                continue;
            }
            reached.push(id.clone());
            // Not asked through [`Self::held_by_pause`], which asks this.
            let paused = st.paused.get(id).is_some_and(|pause| pause.until > now || pause.probe.is_some());
            if paused || st.open_until.get(id).is_some_and(|until| *until > now) || out.is_some_and(|o| o.is_paused() && is_excluded(Some(o), now)) {
                failed = true;
            } else {
                busy = true;
            }
        }
        reached
    }

    /// Whether `ask` is kept from `id` by its operator's pause
    /// ([`State::paused`]), `on_their_way` more jobs being on their way
    /// there: while the sighting holds, where it has another provider to
    /// wait for; and while one job asks whether the pause is over, or is on
    /// its way to, whatever else it may take. Never one that names `id`, a
    /// follow-up, nor one let ask it all the same ([`Out::Released`]).
    fn held_by_pause(st: &State, ask: &Ask, id: &SandboxProviderId, now: Instant, on_their_way: usize) -> bool {
        if ask.pinned || ask.existing_sandbox.is_some() || matches!(ask.out.get(id), Some(Out::Released)) {
            return false;
        }
        st.paused.get(id).is_some_and(|pause| pause.probe.is_some() || on_their_way > 0 || (pause.until > now && Self::may_wait_past(st, ask, id, now)))
    }

    /// Whether `ask` may take another provider than `id`, now or once it has
    /// room ([`Self::reach`]), that is not seen paused itself: one whose
    /// sighting is over is waited for, a job asking it by now or the next
    /// one to.
    fn may_wait_past(st: &State, ask: &Ask, id: &SandboxProviderId, now: Instant) -> bool {
        let paused = |other: &SandboxProviderId| st.paused.get(other).is_some_and(|pause| pause.until > now) || ask.out.get(other).is_some_and(|out| out.is_paused() && is_excluded(Some(out), now));
        Self::reach(st, ask, now).iter().any(|other| other != id && !paused(other))
    }

    /// The providers `ask` may take ([`Self::reach`]) seen paused by their
    /// operator and not said to be back since: it was held from them
    /// ([`Self::held_by_pause`]) and passed none over itself, so they are
    /// what it has left once no other could take it.
    pub fn paused_for(&self, ask: &Ask) -> Vec<SandboxProviderId> {
        let st = self.state();
        let mut reached = Self::reach(&st, ask, Instant::now());
        reached.retain(|id| st.paused.contains_key(id));
        reached
    }

    /// A `create` on `id` said its operator paused it: waiting jobs go past
    /// it until `until`, when one of them asks it again. Called under the
    /// lock the sightings are kept under, so it takes this one's alone: the
    /// run loop starts those that now go elsewhere.
    pub fn note_paused(&self, id: &SandboxProviderId, until: Instant) {
        self.state().paused.entry(id.clone()).and_modify(|pause| pause.until = until).or_insert(OperatorPause { until, probe: None });
        self.wake.notify_one();
        // Jobs still to pack their folders go elsewhere too, and look again
        // once this is over.
        self.changed();
    }

    /// A `create` on `id` was answered as by one that is not paused: every
    /// job may take it again. Nothing of one that was not seen paused.
    pub fn note_unpaused(&self, id: &str) {
        let known = {
            let mut st = self.state();
            let before = st.paused.len();
            st.paused.retain(|paused, _| paused.as_str() != id);
            st.paused.len() != before
        };
        if known {
            self.wake.notify_one();
            self.changed();
        }
    }

    /// Whether `id` is said to be paused by its operator now, and for how
    /// long that sighting still holds, in seconds (none: a job asks it again).
    fn paused_said(st: &State, id: &SandboxProviderId, now: Instant) -> (bool, Option<u64>) {
        let Some(pause) = st.paused.get(id) else { return (false, None) };
        let left = (pause.until > now).then(|| pause.until.duration_since(now).as_secs());
        (left.is_some() || pause.probe.is_some(), left)
    }

    /// Whether a job turned away by a provider has another it may go to as
    /// it asks now, and which: the first with room that would be given it
    /// now, as [`Self::scan`] has it. Else, with one at its cap, the one it
    /// is given as it gets in line ([`Self::choose`]): one out of capacity
    /// before whose cooldown is over, asked again once behind the last at
    /// its cap, or on a try of [`State::recovered_full`]. Given none, the
    /// first at its cap, which it waits in line for. Skips any other it
    /// passed over (with none at its cap, one out of capacity too, though
    /// its cooldown is over: the job's own backoff asks that one again),
    /// failing, cooling down, paused by its operator
    /// ([`Self::held_by_pause`]), spent, or closed to its overflow; one that
    /// takes overflow only after a wait is not named over one at its cap
    /// until the job waited that long. Err: none, room or not, and why each
    /// one it did not pass over before was skipped (it waits for those that
    /// turned it away, or fails saying so).
    pub fn elsewhere(&self, ask: &Ask) -> Result<SandboxProviderId, Vec<String>> {
        if ask.pinned {
            return Err(Vec::new());
        }
        let now = Instant::now();
        let st = self.state();
        let (mut busy, mut failed, mut gone_by) = (false, false, false);
        let mut first_at_cap: Option<SandboxProviderId> = None;
        let mut skipped: Vec<String> = Vec::new();
        for id in &ask.candidates {
            let Some(known) = st.providers.get(id) else {
                failed = true;
                if !ask.out.contains_key(id) {
                    skipped.push("a sandbox provider it may run on was removed".into());
                }
                continue;
            };
            match ask.out.get(id) {
                out if Self::set_aside(&st, ask, id) => {
                    gone_by = true;
                    if !out.is_some_and(Out::is_failed) {
                        skipped.push(format!("{} is in pinned-only mode", known.name));
                    }
                    continue;
                }
                Some(Out::Failed) => {
                    failed = true;
                    continue;
                }
                Some(Out::Full(_)) => {
                    busy = true;
                    continue;
                }
                out if is_excluded(out, now) => {
                    failed = true;
                    continue;
                }
                _ => {}
            }
            if Self::held_by_pause(&st, ask, id, now, 0) {
                failed = true;
                skipped.push(format!("{} is paused by its operator", known.name));
                continue;
            }
            if st.open_until.get(id).is_some_and(|until| *until > now) {
                failed = true;
                skipped.push(format!("{} is skipped for now after failing jobs in a row", known.name));
                continue;
            }
            if is_cooling(&st, id, ask.capacity_key.as_deref(), now) {
                busy = true;
                skipped.push(format!("{} is out of capacity for now", known.name));
                continue;
            }
            if busy {
                if !ask.overflow {
                    skipped.push(format!("{} takes no overflow for this job (`overflow: false`)", known.name));
                    continue;
                }
                if known.limits.overflow() == OverflowPolicy::Never {
                    skipped.push(format!("{} takes no overflow", known.name));
                    continue;
                }
                if Self::spent(&st, id, known) {
                    skipped.push(Self::spent_words(&st, id, known));
                    continue;
                }
                // Past one merely busy, only once the job waited. Nothing to
                // say of it: the one at its cap is named.
                let waited = now.saturating_duration_since(ask.since);
                if first_at_cap.is_some() && known.limits.overflow() == OverflowPolicy::AfterWait && waited < Duration::from_secs(u64::from(known.limits.overflow_wait_s())) {
                    continue;
                }
            } else if (failed || gone_by) && Self::spent(&st, id, known) {
                skipped.push(Self::spent_words(&st, id, known));
                continue;
            }
            // Healthy but at its cap: any after it takes the job as overflow.
            if !Self::has_room(&st, id, known, 0, ask.urgent()) {
                first_at_cap.get_or_insert_with(|| id.clone());
                busy = true;
                continue;
            }
            return Ok(id.clone());
        }
        let Some(at_cap) = first_at_cap else { return Err(skipped) };
        match self.choose(&st, ask, now) {
            Pick::Now(id, _) => Ok(id),
            _ => Ok(at_cap),
        }
    }

    /// Whether `ask` may wait in line for a provider it did not pass over,
    /// though none can take it now: one cooling down, skipped after
    /// failures or at its cap takes it once that is over, as
    /// [`Scheduler::choose`] has it. Never one removed, nor one behind
    /// another whose minutes are spent; never for a pinned job. For an ask
    /// that passed none over as full: those are asked again by its own
    /// backoff. One that is pinned-only is waited for where its time is to
    /// be up, and never where it has no end.
    pub fn in_line(&self, ask: &Ask) -> bool {
        if ask.pinned {
            return false;
        }
        let now = Instant::now();
        let st = self.state();
        let mut passed = false;
        ask.candidates.iter().any(|id| {
            if Self::set_aside(&st, ask, id) && !ask.out.get(id).is_some_and(Out::is_failed) {
                passed = true;
                return st.providers.get(id).is_some_and(|known| known.limits.pinned_until.is_some());
            }
            let waits = st.providers.get(id).is_some_and(|known| !is_excluded(ask.out.get(id), now) && !(passed && Self::spent(&st, id, known)));
            passed = true;
            waits
        })
    }

    /// Starts every waiting job that may start now, in the fair order, and
    /// tells those that never can. Two passes: the first starts only jobs
    /// on their first provider, pinned or failing over (and tells every job
    /// that never can); the second, in the fair order again (leaving out
    /// the jobs the first pass answered), the overflow. So whenever jobs
    /// compete in one pump, under a tight workspace cap or for a provider's
    /// own free slots, a job that would overflow onto a provider behind
    /// never takes a slot a job on its first provider can use now. A job
    /// run in a kept sandbox takes none of the workspace's slots, so its
    /// cap never holds it back.
    fn pump(&self, now: Instant) {
        let answers = self.pump_in(&mut self.state(), now);
        self.answer(answers);
    }

    /// [`Self::pump`] under the lock its caller holds: whom to tell what,
    /// once that is let go ([`Self::answer`]).
    fn pump_in(&self, st: &mut State, now: Instant) -> Vec<(oneshot::Sender<Answer>, Answer)> {
        let mut picks: Vec<(u64, Picked)> = Vec::new();
        let mut done: HashSet<u64> = HashSet::new();
        let mut deferred = false;
        for overflow_pass in [false, true] {
            if overflow_pass && (!deferred || st.order.iter().all(|id| Self::workspace_full(st, id))) {
                break;
            }
            for i in self.fair_without(st, now, &done) {
                let ticket = st.queue[i].ticket;
                if done.contains(&ticket) {
                    continue;
                }
                let pick = self.choose(st, &st.queue[i].ask, now);
                let (provider, reason) = match pick {
                    Pick::Never(why) => {
                        done.insert(ticket);
                        picks.push((ticket, Err(why)));
                        continue;
                    }
                    Pick::Wait => continue,
                    Pick::Now(ref provider, _) if st.queue[i].ask.existing_sandbox.is_none() && Self::workspace_full(st, provider) => continue,
                    Pick::Now(_, PlacementReason::Overflow) if !overflow_pass => {
                        deferred = true;
                        continue;
                    }
                    Pick::Now(provider, reason) => (provider, reason),
                };
                let existing_sandbox = st.queue[i].ask.existing_sandbox.clone();
                // A follow-up takes no room a thread could have, so it leaves
                // none to them and is no turn of the jobs'.
                if existing_sandbox.is_none() {
                    let next = st.queue[i].ask.urgent();
                    match Self::left_to_threads(st, &provider, next, now) {
                        Ok(()) => {
                            st.left_since.get_or_insert(now);
                            continue;
                        }
                        Err(had) => st.jobs_had_last.extend(had),
                    }
                    // A job had a turn: threads a person waits on go first again.
                    st.persons_past_jobs.remove(&Some(provider.clone()));
                    st.persons_past_jobs.remove(&None);
                }
                let number = st.next;
                st.next += 1;
                let (group, thread) = (st.queue[i].ask.group.clone(), st.queue[i].ask.thread.clone());
                // A follow-up takes no slot, so no turn at one either:
                // it has none to give back ([`Self::forget_unstarted`]).
                let (prev, stamp) = if existing_sandbox.is_none() {
                    st.grants += 1;
                    let stamp = st.grants;
                    (st.served.insert(group.clone(), stamp), stamp)
                } else {
                    (None, 0)
                };
                let full_elsewhere = if existing_sandbox.is_none() {
                    let full = |(p, out): (&SandboxProviderId, &Out)| match out {
                        Out::Full(until) if *p != provider => Some((p.clone(), *until)),
                        _ => None,
                    };
                    st.queue[i].ask.out.iter().filter_map(full).collect()
                } else {
                    Vec::new()
                };
                // Seen paused, and that sighting over: this job asks for all.
                let lately_paused = existing_sandbox.is_none() && st.paused.contains_key(&provider);
                if lately_paused && !st.queue[i].ask.pinned {
                    if let Some(pause) = st.paused.get_mut(&provider).filter(|pause| pause.until <= now && pause.probe.is_none()) {
                        pause.probe = Some(number);
                    }
                }
                let recovered = existing_sandbox.is_none() && matches!(st.queue[i].ask.out.get(&provider), Some(Out::Full(_))) && use_try(&mut st.recovered_full, &provider);
                st.held.insert(number, Held { recovered, full_elsewhere, ..Held::new(provider.clone(), group, thread, now, prev, stamp, existing_sandbox) });
                done.insert(ticket);
                picks.push((ticket, Ok(Placed { provider, reason, number, lately_paused })));
            }
        }
        // Only the groups still waiting or running are remembered.
        if st.served.len() > st.queue.len() + st.held.len() + 64 {
            let live: HashSet<String> = st.queue.iter().map(|e| e.ask.group.clone()).chain(st.held.values().map(|h| h.group.clone())).collect();
            st.served.retain(|g, _| live.contains(g));
        }
        let mut out = Vec::with_capacity(picks.len());
        for (ticket, pick) in picks {
            let at = st.queue.iter().position(|e| e.ticket == ticket).expect("picked from the queue");
            let entry = st.queue.remove(at);
            st.first.remove(&ticket);
            let answer = pick.map(|Placed { provider, reason, number, lately_paused }| Grant { provider, reason, permit: Permit { scheduler: self.me.clone(), number }, at: now, lately_paused });
            out.push((entry.tx, answer));
        }
        if !out.is_empty() {
            Self::prune_recovered_full(st);
        }
        out
    }

    /// Tells each job what [`Self::pump_in`] says of it, that lock let go.
    fn answer(&self, answers: Vec<(oneshot::Sender<Answer>, Answer)>) {
        // Sent once the lock is let go: a job gone meanwhile never took its
        // grant, so its provider is let go again as for one nothing ran for.
        let granted = answers.iter().any(|(_, answer)| answer.is_ok());
        for (tx, answer) in answers {
            if let Err(Ok(grant)) = tx.send(answer) {
                grant.discard_untaken();
            }
        }
        // A provider given has less room now.
        if granted {
            self.changed();
        }
    }

    /// The provider a waiting job waits on: past any that turned it away for
    /// capacity, cools down or is skipped after failures, the one that may
    /// take it but for its cap; else the first it may still run on. Past one
    /// that is pinned-only, and not named: never one behind it whose minutes
    /// are spent, and where those left turned the job away or are taken as
    /// paused for now, the first of them. One its operator's pause keeps the
    /// job from ([`Self::held_by_pause`]) only where there is none but
    /// those; the pinned-only one only where there is no other at all: of
    /// several, the one whose time is up first.
    fn first_waiting(st: &State, ask: &Ask, now: Instant) -> Option<SandboxProviderId> {
        if !ask.pinned {
            let on = match Self::scan(st, ask, now, &HashMap::new(), &HashMap::new(), true, usize::MAX) {
                (Pick::Now(id, _), _) => Some(id),
                (_, at_cap) => at_cap.map(|(first, _)| ask.candidates[first].clone()),
            };
            if on.is_some() {
                return on;
            }
        }
        let mut gone_by = false;
        let mut paused: Option<&SandboxProviderId> = None;
        for id in &ask.candidates {
            if Self::set_aside(st, ask, id) {
                gone_by = true;
                continue;
            }
            let Some(known) = st.providers.get(id) else { continue };
            if !is_excluded(ask.out.get(id), now) && !((gone_by || paused.is_some()) && Self::spent(st, id, known)) {
                if !Self::held_by_pause(st, ask, id, now, 0) {
                    return Some(id.clone());
                }
                paused.get_or_insert(id);
            }
        }
        if paused.is_some() {
            return paused.cloned();
        }
        if !gone_by {
            return None;
        }
        let until = |id: &SandboxProviderId| st.providers.get(id).and_then(|k| k.limits.pinned_until).unwrap_or(Millis::MAX);
        let aside = || ask.candidates.iter().filter(|id| Self::set_aside(st, ask, id) && !ask.out.get(*id).is_some_and(Out::is_failed)).min_by_key(|id| until(id)).cloned();
        Self::reach(st, ask, now).into_iter().next().or_else(aside)
    }

    /// Which provider each waiting job waits on (in the queue's order), and
    /// whether only the workspace's cap holds it back. While the cap is
    /// reached, a dry run of [`Self::pump`] with the cap lifted says which
    /// jobs would start and where, each placed counting toward its
    /// provider's `max_jobs` for the jobs after it: those are held by the
    /// cap, on that provider. Every other job waits on the one
    /// [`Self::first_waiting`] says (one run in a kept sandbox always: the
    /// cap never holds it back, nor does it take a slot from another).
    /// Reads only.
    fn waiting_snapshot(&self, st: &State, now: Instant) -> Vec<(Option<SandboxProviderId>, bool)> {
        let mut placed: HashMap<u64, SandboxProviderId> = HashMap::new();
        if st.order.iter().any(|id| Self::workspace_full(st, id)) {
            let mut extra: HashMap<SandboxProviderId, usize> = HashMap::new();
            let mut shares: HashMap<&ThreadId, usize> = HashMap::new();
            let mut recovered = st.recovered_full.clone();
            let mut done: HashSet<u64> = HashSet::new();
            let mut deferred = false;
            for overflow_pass in [false, true] {
                if overflow_pass && !deferred {
                    break;
                }
                for i in self.fair_without(st, now, &done) {
                    let ticket = st.queue[i].ticket;
                    if done.contains(&ticket) || st.queue[i].ask.existing_sandbox.is_some() {
                        continue;
                    }
                    match self.choose_with_extra(st, &st.queue[i].ask, now, &extra, &recovered) {
                        Pick::Never(_) => {
                            done.insert(ticket);
                        }
                        Pick::Wait => {}
                        Pick::Now(_, PlacementReason::Overflow) if !overflow_pass => deferred = true,
                        // Those placed here fill its thread's share: it waits
                        // for that, not for the workspace's cap.
                        Pick::Now(..) if self.thread_left(st, &st.queue[i].ask).is_some_and(|left| st.queue[i].ask.thread.as_ref().and_then(|t| shares.get(t)).copied().unwrap_or(0) >= left) => {}
                        Pick::Now(provider, _) => {
                            if let Some(thread) = &st.queue[i].ask.thread {
                                *shares.entry(thread).or_default() += 1;
                            }
                            *extra.entry(provider.clone()).or_insert(0) += 1;
                            if matches!(st.queue[i].ask.out.get(&provider), Some(Out::Full(_))) {
                                use_try(&mut recovered, &provider);
                            }
                            done.insert(ticket);
                            placed.insert(ticket, provider);
                        }
                    }
                }
            }
        }
        st.queue
            .iter()
            .map(|e| match placed.get(&e.ticket) {
                Some(p) => (Some(p.clone()), Self::workspace_full(st, p)),
                None => (Self::first_waiting(st, &e.ask, now), false),
            })
            .collect()
    }

    /// How many wait ahead of a job, in the order they are served, for the
    /// room it waits for: a job run in a kept sandbox is behind that
    /// sandbox's others alone, and any other job behind none of those.
    pub fn ahead(&self, ticket: u64) -> usize {
        let st = self.state();
        let Some(entry) = st.queue.iter().find(|e| e.ticket == ticket) else { return 0 };
        self.fair(&st, Instant::now()).into_iter().filter(|&i| st.queue[i].ask.kept() == entry.ask.kept()).position(|i| st.queue[i].ticket == ticket).unwrap_or(0)
    }

    /// How many run now in all, and the longest for how long.
    pub fn running(&self) -> (usize, Duration) {
        let st = self.state();
        let now = Instant::now();
        (st.held.len(), st.held.values().map(|h| now.saturating_duration_since(h.since)).max().unwrap_or_default())
    }

    /// What a waiting job waits on, in a few words: the workspace's cap, or
    /// its provider's ([`Self::first_waiting`]); for a job pinned to its
    /// provider, that and `; ` [`PINNED_WAITS`]; for one run in a kept
    /// sandbox, that sandbox's own jobs at once, never a cap it does not
    /// wait for; for one with only pinned-only providers left, that; for one
    /// past its thread's share, that.
    pub fn waiting_on(&self, ticket: u64) -> String {
        let st = self.state();
        let all = || match cap_of(st.at_once) {
            JobCap::Count(n) => format!("{n} sandbox jobs run at once"),
            JobCap::Unlimited => "its providers take it in turn".to_owned(),
        };
        let now = Instant::now();
        let entry = st.queue.iter().find(|e| e.ticket == ticket);
        if let Some((entry, sandbox)) = entry.and_then(|e| Some((e, e.ask.existing_sandbox.as_deref()?))) {
            let most = self.pace.followup_at_once.max(1);
            let full = Self::first_waiting(&st, &entry.ask, now).is_some_and(|id| Self::followup_running_on(&st, &id, sandbox) >= most);
            return if full { format!("sandbox `{sandbox}` runs {most} follow-up job{} at once", if most == 1 { "" } else { "s" }) } else { format!("sandbox `{sandbox}` takes it in turn") };
        }
        // Whatever the caps: none of them would let it start.
        if let Some(words) = entry.and_then(|e| Self::waits_out(&st, &e.ask, now)) {
            return words;
        }
        if let Some(words) = entry.and_then(|e| self.share_full(&st, &e.ask)) {
            return words;
        }
        let first = entry.and_then(|e| Self::first_waiting(&st, &e.ask, now));
        let held_by = |full: fn(&State, &SandboxProviderId) -> bool| first.as_ref().map_or_else(|| st.order.iter().any(|id| full(&st, id)), |id| full(&st, id));
        if held_by(Self::jobs_full) {
            return all();
        }
        if held_by(Self::workspace_full) {
            return format!("{} sandboxes run at once", cap_of(st.sandboxes_at_once).words());
        }
        let Some(entry) = entry else { return all() };
        let turned_away = first.as_ref().and_then(|id| entry.ask.out.get(id)).filter(|out| is_excluded(Some(*out), now));
        let said = match first.as_ref().and_then(|id| st.providers.get(id).map(|k| (id, k))) {
            Some((id, known)) if turned_away.is_some_and(Out::is_paused) || Self::held_by_pause(&st, &entry.ask, id, now, 0) => format!("{} is paused by its operator", known.name),
            Some((id, known)) if turned_away.is_some() || is_cooling(&st, id, entry.ask.capacity_key.as_deref(), now) => format!("{} is out of capacity", known.name),
            Some((id, known)) if Self::cap_running_on(&st, id) < slots_for(known, entry.ask.urgent()) && !Self::has_room(&st, id, known, 0, entry.ask.urgent()) => format!("{} runs {} sandboxes at once", known.name, known.limits.max_sandboxes().words()),
            Some((_, known)) => match known.limits.max_jobs() {
                JobCap::Count(n) => match kept_for_urgent(known, entry.ask.urgent()) {
                    0 => format!("{} runs {n} jobs at once", known.name),
                    kept => format!("{} runs {n} jobs at once, {kept} of them kept for high-priority jobs", known.name),
                },
                JobCap::Unlimited => format!("{} takes it in turn", known.name),
            },
            None => return all(),
        };
        // Pinned (it named its provider or sandbox): it waits for that one
        // alone, whatever another's room or overflow policy, so it is said
        // rather than left to look like an overflow that never came.
        if entry.ask.pinned {
            format!("{said}; {PINNED_WAITS}")
        } else {
            said
        }
    }

    /// What `ask` waits out, in words, where that is its thread's share.
    fn share_full(&self, st: &State, ask: &Ask) -> Option<String> {
        (self.thread_left(st, ask)? == 0).then(|| {
            let n = ask.thread.as_ref().map_or(0, |thread| Self::running_for(st, thread));
            format!("this thread already runs {n} job{} at once", if n == 1 { "" } else { "s" })
        })
    }

    /// What keeps a job still waiting for its upload turn from a provider, in
    /// a few words with the counts as they are now: its thread's share, its
    /// kept sandbox, the workspace's cap, or the provider it waits on
    /// ([`Self::first_waiting`]) full, paused or out of capacity. None: nothing of
    /// those does, so it waits for the turn alone.
    pub fn held_up_by(&self, ask: &Ask) -> Option<String> {
        let now = Instant::now();
        let st = self.state();
        if let Some(words) = self.share_full(&st, ask) {
            return Some(words);
        }
        let id = Self::first_waiting(&st, ask, now)?;
        let known = st.providers.get(&id)?;
        if let Some(sandbox) = ask.existing_sandbox.as_deref() {
            let (running, most) = (Self::followup_running_on(&st, &id, sandbox), self.pace.followup_at_once.max(1));
            return (running >= most).then(|| format!("sandbox `{sandbox}` full at {running}/{most} running"));
        }
        if Self::held_by_pause(&st, ask, &id, now, 0) {
            return Some(format!("{} is paused by its operator", known.name));
        }
        if is_cooling(&st, &id, ask.capacity_key.as_deref(), now) {
            return Some(format!("{} is out of capacity", known.name));
        }
        let running = Self::cap_running_on(&st, &id);
        if running >= slots_for(known, ask.urgent()) {
            let kept = match kept_for_urgent(known, ask.urgent()) {
                0 => String::new(),
                kept => format!(", {kept} kept for high-priority jobs"),
            };
            return Some(format!("{} full at {running}/{} running{kept}", known.name, known.limits.max_jobs().words()));
        }
        if !Self::has_room(&st, &id, known, 0, ask.urgent()) {
            return Some(format!("{} runs {} sandboxes at once", known.name, known.limits.max_sandboxes().words()));
        }
        if Self::jobs_full(&st, &id) {
            let running = st.held.values().filter(|h| h.existing_sandbox.is_none() && Self::in_at_once(&st, &h.provider)).count();
            return Some(format!("workspace full at {running}/{} running", cap_of(st.at_once).words()));
        }
        Self::workspace_full(&st, &id).then(|| format!("workspace runs {} sandboxes at once", cap_of(st.sandboxes_at_once).words()))
    }

    /// The jobs running and waiting, in all and on each provider, with each
    /// provider's limits and minutes used: what Settings and `places_list`
    /// show (`sandbox_jobs`).
    pub fn status(&self) -> Value {
        let now = Instant::now();
        let notices = {
            let mut st = self.state();
            self.count(&mut st, now, crate::now_ms())
        };
        self.post(notices);
        let st = self.state();
        let waiting = self.waiting_snapshot(&st, now);
        let cap_blocked = waiting.iter().filter(|(_, held)| *held).count();
        let waited = |e: &Entry| now.saturating_duration_since(e.ask.since).as_secs();
        let providers: Vec<Value> = st
            .order
            .iter()
            .filter_map(|id| st.providers.get(id).map(|k| (id, k)))
            .map(|(id, known)| {
                let minutes = |s: Option<&f64>| (s.copied().unwrap_or(0.0) / 60.0 * 10.0).round() / 10.0;
                let (paused, paused_s) = Self::paused_said(&st, id, now);
                json!({
                    "id": id,
                    "running": Self::running_on(&st, id),
                    "max": known.limits.max_jobs(),
                    "unlimited": known.limits.max_jobs().is_unlimited(),
                    "max_jobs_set": known.limits.max_jobs.is_some(),
                    "max_sandboxes": known.limits.max_sandboxes(),
                    "max_sandboxes_set": known.limits.max_sandboxes.is_some(),
                    "max_threads": known.limits.max_threads(),
                    "max_threads_set": known.limits.max_threads.is_some(),
                    "live_sandboxes": Self::cap_running_on(&st, id) + Self::threads_on(&st, id),
                    "queued": waiting.iter().filter(|(on, _)| on.as_ref() == Some(id)).count(),
                    "pinned_queued": waiting.iter().zip(&st.queue).filter(|((on, _), e)| e.ask.pinned && on.as_ref() == Some(id)).count(),
                    // How long its longest has waited, and the longest of
                    // those pinned to it (they never overflow, whatever its
                    // `overflow_wait_s`: that is overflow onto it).
                    "longest_wait_s": waiting.iter().zip(&st.queue).filter(|((on, _), _)| on.as_ref() == Some(id)).map(|(_, e)| waited(e)).max().unwrap_or(0),
                    "pinned_longest_wait_s": waiting.iter().zip(&st.queue).filter(|((on, _), e)| e.ask.pinned && on.as_ref() == Some(id)).map(|(_, e)| waited(e)).max().unwrap_or(0),
                    "cap_blocked": waiting.iter().filter(|(on, held)| *held && on.as_ref() == Some(id)).count(),
                    "overflow": known.limits.overflow().as_str(),
                    "overflow_wait_s": known.limits.overflow_wait_s(),
                    "daily_minutes": known.limits.daily_minutes,
                    "monthly_minutes": known.limits.monthly_minutes,
                    "minutes_today": minutes(st.used.day_s.get(id.as_str())),
                    "minutes_month": minutes(st.used.month_s.get(id.as_str())),
                    "over_budget": Self::spent(&st, id, known),
                    "cooling_s": st.cooling.get(id).map(|until| until.saturating_duration_since(now).as_secs()).filter(|s| *s > 0),
                    "skipped_after_failures": st.open_until.get(id).is_some_and(|until| *until > now),
                    // By its operator, as last seen: it makes no sandbox,
                    // whatever room its limits leave.
                    "paused": paused,
                    "paused_s": paused_s,
                    // As it is now, its time up or not told of yet.
                    "routing": known.limits.effective_routing(st.wall).as_str(),
                    "pinned_until": known.limits.pinned_until.filter(|_| known.limits.is_pinned_only(st.wall)),
                    "pinned_remaining_s": known.limits.pinned_remaining_ms(st.wall).map(secs_left),
                })
            })
            .collect();
        json!({
            "running": st.held.len(),
            "max": cap_of(st.at_once),
            "unlimited": st.at_once == usize::MAX,
            "max_set": st.at_once_set,
            "sandboxes_max": cap_of(st.sandboxes_at_once),
            "sandboxes_max_set": st.sandboxes_at_once_set,
            "threads_max": cap_of(st.threads_at_once),
            "threads_max_set": st.threads_at_once_set,
            "live_sandboxes": Self::cap_held_all(&st) + Self::threads_in(&st, None, true).count(),
            "hub_max": cap_of(st.default_at_once),
            "providers_max": cap_of(st.heavy_cap),
            "queued": st.queue.len(),
            "pinned_queued": st.queue.iter().filter(|e| e.ask.pinned).count(),
            "longest_wait_s": st.queue.iter().map(waited).max().unwrap_or(0),
            "cap_blocked": cap_blocked,
            "providers": providers,
        })
    }

    /// The jobs running and waiting, in all and on each provider, with how
    /// long the longest has waited: what a check-in's digest says of the
    /// sandbox queue ([`QueueDigest::line`]). Reads only.
    pub fn digest_summary(&self) -> QueueDigest {
        let now = Instant::now();
        let st = self.state();
        let waiting = self.waiting_snapshot(&st, now);
        let waited = |e: &Entry| now.saturating_duration_since(e.ask.since).as_secs();
        let providers = st
            .order
            .iter()
            .filter_map(|id| st.providers.get(id).map(|k| (id, k)))
            .map(|(id, known)| {
                let waiting: Vec<&Entry> = st.queue.iter().zip(&waiting).filter(|(_, (on, _))| on.as_ref() == Some(id)).map(|(e, _)| e).collect();
                let (paused, paused_s) = Self::paused_said(&st, id, now);
                ProviderQueue {
                    id: id.clone(),
                    name: known.name.clone(),
                    running: Self::running_on(&st, id),
                    max: known.limits.max_jobs().as_usize(),
                    queued: waiting.len(),
                    longest_wait_s: waiting.iter().map(|e| waited(e)).max().unwrap_or(0),
                    cooling_s: st.cooling.get(id).map(|until| until.saturating_duration_since(now).as_secs()).filter(|s| *s > 0),
                    skipped_after_failures: st.open_until.get(id).is_some_and(|until| *until > now),
                    over_budget: Self::spent(&st, id, known),
                    pinned_queued: waiting.iter().filter(|e| e.ask.pinned).count(),
                    // The hub's spool gate fills it in (`Jobs::sandbox_queue_digest`).
                    spool_waiting: 0,
                    // The hub's thread sandboxes fill these in (`Jobs::sandbox_queue_digest`).
                    thread_vms: 0,
                    threads_sleeping: 0,
                    pinned_only: known.limits.is_pinned_only(st.wall),
                    pinned_remaining_s: known.limits.pinned_remaining_ms(st.wall).map(secs_left),
                    paused,
                    paused_s,
                }
            })
            .collect();
        QueueDigest {
            running: st.held.len(),
            max: st.at_once,
            queued: st.queue.len(),
            cap_blocked: waiting.iter().filter(|(_, held)| *held).count(),
            longest_wait_s: st.queue.iter().map(waited).max().unwrap_or(0),
            providers,
            // The hub's spool gate fills these in (`Jobs::sandbox_queue_digest`).
            spool_waiting: 0,
            spool_packing: 0,
            spool_longest_wait_s: 0,
            // The hub's thread sandboxes fill these in (`Jobs::sandbox_queue_digest`).
            thread_vms: 0,
            threads_sleeping: 0,
        }
    }

    /// When the run loop should look again: None while nothing waits or
    /// runs; else at the next tick, or sooner when something waiting may
    /// start sooner (a job's wait for overflow ends, a cooldown, a breaker or
    /// an operator's pause as last seen ends, a job may ask again). A
    /// provider's pinned-only time is looked at as it is up either way: the
    /// record is to be told.
    fn next_look(&self, now: Instant) -> Option<Instant> {
        let st = self.state();
        let routing = Self::routing_due(&st, now);
        if st.queue.is_empty() && st.held.is_empty() {
            return routing;
        }
        let mut at = now + self.pace.tick;
        let mut sooner = |when: Instant| {
            if when > now && when < at {
                at = when;
            }
        };
        if !st.queue.is_empty() {
            st.cooling.values().chain(st.shape_cooling.values().flat_map(HashMap::values)).chain(st.open_until.values()).chain(st.paused.values().map(|pause| &pause.until)).for_each(|w| sooner(*w));
        }
        for e in &st.queue {
            e.ask.not_before.into_iter().for_each(&mut sooner);
            for out in e.ask.out.values() {
                if let Out::Full(until) | Out::Paused(until) = out {
                    sooner(*until);
                }
            }
            for id in &e.ask.candidates {
                if let Some(known) = st.providers.get(id).filter(|k| k.limits.overflow() == OverflowPolicy::AfterWait) {
                    sooner(e.ask.since + Duration::from_secs(u64::from(known.limits.overflow_wait_s())));
                }
            }
        }
        Some(routing.map_or(at, |due| due.min(at)))
    }

    /// Keeps the scheduler going: reads the workspace first (its limits and
    /// time zone before any minute is counted), then while anything waits or
    /// runs reads it again every tick (so a change applies without a
    /// restart), counts minutes and starts what may start, waking sooner for
    /// what is due sooner; idle, it waits to be woken (a job asks, the
    /// limits change) or for a provider's pinned-only time to be up.
    pub async fn run<F, Fut>(self: Arc<Self>, read: F)
    where
        F: Fn() -> Fut,
        Fut: std::future::Future<Output = Option<Workspace>>,
    {
        let mut saved = Instant::now();
        loop {
            let workspace = read().await;
            self.configure(workspace.as_ref());
            self.expire_routing();
            let now = Instant::now();
            let notices = {
                let mut st = self.state();
                self.count(&mut st, now, crate::now_ms())
            };
            self.post(notices);
            if saved.elapsed() >= self.pace.save_every {
                self.save();
                saved = Instant::now();
            }
            match self.next_look(Instant::now()) {
                Some(at) => {
                    tokio::select! {
                        _ = self.wake.notified() => {}
                        _ = tokio::time::sleep_until(at) => {}
                    }
                }
                None => self.wake.notified().await,
            }
        }
    }
}

/// Milliseconds of the hub's clock as a length of time.
fn millis(ms: Millis) -> Duration {
    Duration::from_millis(u64::try_from(ms).unwrap_or(0))
}

/// Why a job that names none of the providers it may run on never starts:
/// `names` take only those that do, until somebody turns that off.
fn pinned_only_refused(names: &[&str]) -> String {
    let (are, take, them) = if names.len() == 1 { ("is", "takes", "it") } else { ("are", "take", "one") };
    format!("{} {are} in pinned-only mode and {take} only jobs that name {them}: set Heavy-job routing back to Normal in Settings, Places, Cloud sandboxes (or `sandbox_provider_update` with `routing: \"normal\"`), or, for work {them} is kept for, name {them} (`sandbox: {{ provider }}`)", names.join(" and "))
}

/// Uses one of `provider`'s tries in `recovered` ([`State::recovered_full`]):
/// false when it has none.
fn use_try(recovered: &mut HashMap<SandboxProviderId, usize>, provider: &SandboxProviderId) -> bool {
    let Some(tries) = recovered.get_mut(provider) else { return false };
    *tries -= 1;
    if *tries == 0 {
        recovered.remove(provider);
    }
    true
}

/// How many jobs a provider runs at once for one `urgent` or not
/// ([`Ask::urgent`]): all its `max_jobs`, or those less the ones it keeps.
fn slots_for(known: &Known, urgent: bool) -> usize {
    known.limits.max_jobs().as_usize() - kept_for_urgent(known, urgent)
}

/// How many of a provider's `max_jobs` are kept from a job that is not
/// `urgent` ([`RESERVED_HIGH_SLOTS`]).
fn kept_for_urgent(known: &Known, urgent: bool) -> usize {
    let most = known.limits.max_jobs().as_usize();
    if urgent || most == usize::MAX || most < RESERVED_HIGH_MIN_MAX_JOBS {
        0
    } else {
        RESERVED_HIGH_SLOTS
    }
}

/// When `id`'s cooldown for jobs of `shape` alone ends, if one was set
/// (over or not). None for the default shape.
fn shape_cooling_until<'a>(st: &'a State, id: &SandboxProviderId, shape: Option<&str>) -> Option<&'a Instant> {
    st.shape_cooling.get(id).and_then(|shapes| shapes.get(shape?))
}

/// Whether `id` cools down for a job of `shape` now: its own (provider-wide)
/// cooldown, or one for that shape alone.
fn is_cooling(st: &State, id: &SandboxProviderId, shape: Option<&str>, now: Instant) -> bool {
    st.cooling.get(id).is_some_and(|until| *until > now) || shape_cooling_until(st, id, shape).is_some_and(|until| *until > now)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u8) -> SandboxProviderId {
        SandboxProviderId::parse(&format!("sbx_01JD00000000000000000000{n:02}")).unwrap()
    }

    /// A workspace with providers `A`, `B` (`C` and `D`), each with its limits.
    fn workspace(at_once: Option<u32>, limits: &[ProviderJobLimits]) -> Workspace {
        let mut w: Workspace = serde_json::from_value(json!({ "name": "W", "rev": 1, "created_rev": 1 })).unwrap();
        for (n, l) in limits.iter().enumerate() {
            let name = ["A", "B", "C", "D"][n];
            let p: pill_proto::SandboxProvider = serde_json::from_value(json!({ "id": id(n as u8 + 1), "name": name, "kind": "custom", "plugin": format!("/opt/p{n}"), "added_at": 1, "use_for_heavy_jobs": true })).unwrap();
            w.sandbox_providers.push(p);
            if !l.is_empty() {
                w.sandbox_jobs.providers.insert(id(n as u8 + 1), l.clone());
            }
        }
        w.sandbox_jobs.at_once = at_once.map(JobCap::Count);
        w
    }

    fn limits(max: u32, overflow: OverflowPolicy) -> ProviderJobLimits {
        ProviderJobLimits { max_jobs: Some(JobCap::Count(max)), overflow: Some(overflow), ..Default::default() }
    }

    fn fast() -> Pace {
        Pace { cooldown: Duration::from_millis(60), breaker_after: 3, breaker_open: Duration::from_millis(200), requeue_most: Duration::from_secs(1), tick: Duration::from_millis(10), save_every: Duration::from_millis(10), followup_at_once: DEFAULT_FOLLOWUP_AT_ONCE, per_thread_max_jobs: PER_THREAD_MAX_JOBS }
    }

    fn scheduler(w: &Workspace) -> (Arc<Scheduler>, mpsc::UnboundedReceiver<Notice>) {
        scheduler_paced(w, fast())
    }

    fn scheduler_paced(w: &Workspace, pace: Pace) -> (Arc<Scheduler>, mpsc::UnboundedReceiver<Notice>) {
        let (s, rx) = Scheduler::new(16, pace, None);
        s.configure(Some(w));
        (s, rx)
    }

    /// As [`fast`], with cooldowns and breakers that outlast a test on a
    /// slow machine: one that asserts them open never sees them close.
    fn steady() -> Pace {
        Pace { cooldown: Duration::from_secs(60), breaker_open: Duration::from_secs(60), ..fast() }
    }

    fn ask(group: &str, candidates: &[u8]) -> Ask {
        Ask { group: group.into(), thread: None, high_priority: false, run_next: false, candidates: candidates.iter().map(|n| id(*n)).collect(), pinned: false, overflow: true, out: HashMap::new(), since: Instant::now(), not_before: None, capacity_key: None, spooled: false, existing_sandbox: None }
    }

    fn pinned(group: &str, n: u8) -> Ask {
        Ask { pinned: true, ..ask(group, &[n]) }
    }

    /// A job run in provider `n`'s kept `sandbox`.
    fn followup(group: &str, n: u8, sandbox: &str) -> Ask {
        Ask { existing_sandbox: Some(sandbox.into()), ..pinned(group, n) }
    }

    fn waited(a: Ask, secs: u64) -> Ask {
        Ask { since: Instant::now().checked_sub(Duration::from_secs(secs)).unwrap(), ..a }
    }

    /// `a`, for thread `n`.
    fn of(n: u8, a: Ask) -> Ask {
        Ask { thread: Some(thread(n)), ..a }
    }

    fn high(a: Ask) -> Ask {
        Ask { high_priority: true, ..a }
    }

    /// A provider of 16 keeps its last two slots for urgent jobs: the 15th
    /// normal one waits, and says so, while two of high priority start at
    /// once; one said to run next takes a kept slot too. One of 15 keeps
    /// none.
    #[tokio::test]
    async fn a_big_provider_keeps_its_last_slots_for_urgent_jobs() {
        let (s, _) = scheduler_paced(&workspace(None, &[limits(16, OverflowPolicy::Never)]), steady());
        assert!(s.keeps_slots());
        let mut normal: Vec<Grant> = (0..14).map(|n| s.ask(ask("a", &[1])).try_take().unwrap_or_else(|| panic!("normal job {n}"))).collect();
        let mut fifteenth = s.ask(ask("a", &[1]));
        assert!(fifteenth.try_take().is_none(), "the last two are kept");
        assert_eq!(s.probe(&ask("b", &[1])), Probe::Wait);
        assert_eq!(s.probe(&high(ask("b", &[1]))), Probe::Now(id(1)));
        assert_eq!(s.waiting_on(fifteenth.ticket()), "A runs 16 jobs at once, 2 of them kept for high-priority jobs");
        assert_eq!(s.held_up_by(&ask("b", &[1])).as_deref(), Some("A full at 14/16 running, 2 kept for high-priority jobs"));
        assert_eq!(s.held_up_by(&high(ask("b", &[1]))), None, "one is kept for it");
        let first = s.ask(high(ask("b", &[1]))).try_take().expect("a kept slot");
        // Said to run next, the one that waits has the other.
        assert!(s.run_next(fifteenth.ticket()));
        let second = fifteenth.try_take().expect("the other kept slot");
        let mut third = s.ask(high(ask("b", &[1])));
        assert!(third.try_take().is_none(), "all 16 run");
        assert_eq!(s.held_up_by(&high(ask("b", &[1]))).as_deref(), Some("A full at 16/16 running"));
        // A slot freed past the kept ones is no normal job's.
        let mut waiting = s.ask(ask("a", &[1]));
        drop(normal.pop());
        let third = third.try_take().expect("ahead of the normal one");
        drop((first, second));
        assert!(waiting.try_take().is_none(), "14 run: 13 normal, one urgent");
        drop(third);
        assert!(waiting.try_take().is_some());

        let (s, _) = scheduler_paced(&workspace(None, &[limits(15, OverflowPolicy::Never)]), steady());
        assert!(!s.keeps_slots());
        let all: Vec<Option<Grant>> = (0..15).map(|_| s.ask(ask("a", &[1])).try_take()).collect();
        assert!(all.iter().all(Option::is_some), "a smaller one keeps none");
    }

    /// Jobs of high priority go ahead of every normal one, whoever's and
    /// however long those waited, the oldest first; one said to run next
    /// goes ahead of them all.
    #[tokio::test]
    async fn high_priority_jobs_go_first_oldest_first_behind_those_run_next() {
        let (s, _) = scheduler_paced(&workspace(None, &[limits(1, OverflowPolicy::Never)]), steady());
        let mut running = s.ask(ask("z", &[1])).try_take();
        let mut line = vec![
            ("normal", s.ask(waited(ask("a", &[1]), 600))),
            // Its group was served last, and has more ahead of it: neither
            // holds the older one back.
            ("older high", s.ask(high(waited(ask("z", &[1]), 20)))),
            ("newer high", s.ask(high(waited(ask("b", &[1]), 10)))),
            ("run next", s.ask(ask("z", &[1]))),
        ];
        assert!(s.run_next(line[3].1.ticket()));
        assert_eq!(line.iter().map(|(_, w)| s.ahead(w.ticket())).collect::<Vec<_>>(), [3, 1, 2, 0]);
        let mut order = Vec::new();
        while !line.is_empty() {
            drop(running.take());
            let at = line.iter_mut().position(|(_, w)| {
                running = w.try_take();
                running.is_some()
            });
            order.push(line.remove(at.expect("one starts")).0);
        }
        assert_eq!(order, ["run next", "older high", "newer high", "normal"]);
    }

    /// A thread's normal jobs past three at once wait for its own to end,
    /// whatever room there is, and another thread's start meanwhile; urgent
    /// jobs and follow-ups of its start all the same.
    #[tokio::test]
    async fn a_thread_runs_three_at_once_and_its_others_wait_for_its_own() {
        let (s, _) = scheduler_paced(&workspace(None, &[limits(10, OverflowPolicy::Never)]), steady());
        let mut a: Vec<Waiting> = (0..5).map(|_| s.ask(of(1, ask("p", &[1])))).collect();
        let mut running: Vec<Option<Grant>> = a.iter_mut().map(Waiting::try_take).collect();
        assert_eq!(running.iter().map(Option::is_some).collect::<Vec<_>>(), [true, true, true, false, false]);
        assert_eq!(s.waiting_on(a[3].ticket()), "this thread already runs 3 jobs at once");
        assert_eq!(s.held_up_by(&of(1, ask("p", &[1]))).as_deref(), Some("this thread already runs 3 jobs at once"));
        assert_eq!(s.probe(&of(1, ask("p", &[1]))), Probe::Wait);
        assert_eq!((s.look(&of(1, ask("p", &[1])), &HashMap::new(), &HashMap::new()).thread_left, s.look(&of(2, ask("p", &[1])), &HashMap::new(), &HashMap::new()).thread_left), (Some(0), Some(3)));
        let _b: Vec<Grant> = (0..2).map(|_| s.ask(of(2, ask("p", &[1]))).try_take().expect("another thread's start at once")).collect();
        let _followup = s.ask(of(1, followup("p", 1, "bx_1"))).try_take().expect("a follow-up is held to no share");
        let urgent = s.ask(high(of(1, ask("p", &[1])))).try_take().expect("nor is an urgent one");
        // It counts toward the share while it runs.
        drop(running[0].take());
        assert!(a[3].try_take().is_none(), "three still run");
        drop(urgent);
        assert!(a[3].try_take().is_some_and(|grant| {
            running.push(Some(grant));
            true
        }), "its fourth, once two of its own ended");
        assert!(a[4].try_take().is_none());
        assert!(s.run_next(a[4].ticket()));
        assert!(a[4].try_take().is_some(), "said to run next, past its share");
    }

    /// A thread's jobs past its share push no other thread's of their
    /// project back; and one that runs since before the hub started again
    /// counts toward it.
    #[tokio::test]
    async fn jobs_past_their_threads_share_wait_behind_every_other() {
        let (s, _) = scheduler_paced(&workspace(None, &[limits(4, OverflowPolicy::Never)]), steady());
        let mut full: Vec<Grant> = (0..4).map(|_| s.ask(ask("z", &[1])).try_take().unwrap()).collect();
        let mut many: Vec<Waiting> = (0..6).map(|n| s.ask(of(1, waited(ask("p", &[1]), 60 - n)))).collect();
        let mut other = s.ask(of(2, ask("p", &[1])));
        assert_eq!(s.ahead(other.ticket()), 3, "behind the three its project's first thread may run alone");
        assert_eq!(many.iter().map(|w| s.ahead(w.ticket())).collect::<Vec<_>>(), [0, 1, 2, 4, 5, 6]);
        full.clear();
        let running: Vec<Grant> = many.iter_mut().filter_map(Waiting::try_take).collect();
        assert_eq!(running.len(), 3, "its share, though a fourth slot is free");
        assert!(other.try_take().is_some(), "the other thread's, before the first's older fourth");

        let (s, _) = scheduler_paced(&workspace(None, &[limits(8, OverflowPolicy::Never)]), steady());
        let _attached: Vec<Grant> = (0..3).map(|_| s.attach(id(1), "p".into(), Some(thread(1)), None)).collect();
        assert!(s.ask(of(1, ask("p", &[1]))).try_take().is_none(), "three of its own run already");
    }

    /// A job past its thread's share that can never start is told, rather
    /// than left to wait for its thread.
    #[tokio::test]
    async fn a_job_past_its_threads_share_is_still_told_it_never_starts() {
        let (s, _) = scheduler_paced(&workspace(None, &[limits(8, OverflowPolicy::Never)]), steady());
        let _running: Vec<Grant> = (0..3).map(|_| s.ask(of(1, ask("p", &[1]))).try_take().unwrap()).collect();
        assert!(matches!(s.probe(&of(1, ask("p", &[9]))), Probe::Never(_)));
        assert!(s.ask(of(1, ask("p", &[9]))).refused().is_some());
    }

    /// A job said to run next before it asks is first in line from that
    /// ask's own look on: ahead of one that could start then, came before
    /// it, and whose group was served longer ago.
    #[tokio::test]
    async fn a_job_that_asks_said_to_run_next_goes_before_one_that_could_start_then() {
        for run_next in [true, false] {
            let (s, _) = scheduler_paced(&workspace(None, &[limits(1, OverflowPolicy::Never)]), steady());
            // The marked one's group was served; the other's never was.
            drop(s.ask(ask("served", &[1])).try_take().expect("room"));
            // Ready by the next look, and not looked at until then.
            let soon = Instant::now() + Duration::from_millis(20);
            let mut normal = s.ask(Ask { not_before: Some(soon), ..ask("fresh", &[1]) });
            assert!(normal.try_take().is_none(), "the premise: not yet");
            while Instant::now() <= soon {
                std::thread::sleep(Duration::from_millis(5));
            }
            let mut marked = s.ask(Ask { run_next, ..ask("served", &[1]) });
            assert_eq!((marked.try_take().is_some(), normal.try_take().is_some()), (run_next, !run_next), "said to run next: {run_next}");
            drop((marked, normal));
            assert!(s.state().first.is_empty(), "every mark let go with its ticket");
        }
    }

    /// Where a grant went and why, by provider letter.
    fn on(g: &Grant) -> (char, PlacementReason) {
        let n = ["sbx_01JD0000000000000000000001", "sbx_01JD0000000000000000000002", "sbx_01JD0000000000000000000003"].iter().position(|x| *x == g.provider.as_str()).unwrap();
        (['A', 'B', 'C'][n], g.reason)
    }

    fn thread(n: u8) -> ThreadId {
        ThreadId::parse(&format!("thr_01JD00000000000000000000{n:02}")).unwrap()
    }

    fn caps(sandboxes: Option<u32>, threads: Option<u32>) -> ProviderJobLimits {
        ProviderJobLimits { max_sandboxes: sandboxes.map(JobCap::Count), max_threads: threads.map(JobCap::Count), overflow: Some(OverflowPolicy::Never), ..Default::default() }
    }

    /// Jobs and threads' sandboxes share a provider's room: a job waits
    /// while threads fill it, starts as one sleeps, and then keeps a thread
    /// out; `max_threads` alone holds threads and no job.
    #[tokio::test]
    async fn jobs_and_threads_share_a_providers_sandboxes() {
        let (s, _n) = scheduler(&workspace(None, &[caps(Some(2), None)]));
        s.note_threads([(thread(1), id(1)), (thread(2), id(1))]);
        let mut job = s.ask(ask("p", &[1]));
        assert!(job.try_take().is_none(), "two threads fill it");
        assert_eq!(s.waiting_on(job.ticket()), "A runs 2 sandboxes at once");
        assert!(s.note_thread(&thread(2), None));
        s.threads_changed();
        let grant = job.try_take().expect("room as one sleeps");
        let full = s.thread_slot(&thread(3), &id(1));
        assert_eq!(full.short.as_ref().map(|c| (c.provider.clone(), c.why.as_str())), Some((Some(id(1)), "A runs 2 sandboxes at once")));
        drop(full);
        drop(grant);
        assert!(s.thread_slot(&thread(3), &id(1)).short.is_none(), "the job let its room go");

        let (s, _n) = scheduler(&workspace(None, &[ProviderJobLimits { max_jobs: Some(JobCap::Count(5)), ..caps(None, Some(1)) }]));
        s.note_threads([(thread(1), id(1))]);
        assert!(s.thread_slot(&thread(2), &id(1)).short.is_some(), "one thread at once");
        assert!(s.ask(ask("p", &[1])).try_take().is_some(), "and no job held by it");
    }

    /// The workspace's own: threads and jobs together across providers, and
    /// threads alone; said as no provider's.
    #[tokio::test]
    async fn the_workspaces_sandboxes_hold_jobs_and_threads_across_providers() {
        let mut w = workspace(None, &[caps(None, None), caps(None, None)]);
        w.sandbox_jobs.sandboxes_at_once = Some(JobCap::Count(2));
        let (s, _n) = scheduler(&w);
        s.note_threads([(thread(1), id(1))]);
        let grant = s.ask(ask("p", &[2])).try_take().expect("one thread, one job");
        let mut second = s.ask(ask("p", &[2]));
        assert!(second.try_take().is_none());
        assert_eq!(s.waiting_on(second.ticket()), "2 sandboxes run at once");
        assert_eq!(s.digest_summary().cap_blocked, 1, "held by the workspace's alone");
        assert_eq!(s.thread_slot(&thread(2), &id(2)).short.as_ref().map(|c| c.provider.clone()), Some(None));
        drop(second);
        drop(grant);
        assert!(s.thread_slot(&thread(2), &id(2)).short.is_none());

        w.sandbox_jobs = SandboxJobLimits { threads_at_once: Some(JobCap::Count(1)), ..Default::default() };
        w.rev = pill_proto::Revision(2);
        s.configure(Some(&w));
        assert_eq!(s.thread_slot(&thread(2), &id(2)).short.as_ref().map(|c| c.why.as_str()), Some("1 threads' sandboxes run at once"));
        assert!(s.thread_slot(&thread(1), &id(1)).short.is_none(), "one awake already takes no more room");
    }

    /// Room is taken once: what a thread claims is no one else's, a job's
    /// neither; one short of room holds what is freed for it until it is
    /// let go, and two making room at once each need one freed.
    #[tokio::test]
    async fn a_threads_room_is_its_own_from_when_it_is_claimed() {
        let (s, _n) = scheduler(&workspace(None, &[caps(Some(2), None)]));
        let first = s.thread_slot(&thread(1), &id(1));
        s.note_thread(&thread(1), Some(id(1)));
        assert!(first.short.is_none());
        drop(first);
        let second = s.thread_slot(&thread(2), &id(1));
        assert!(second.short.is_none(), "one awake, not counted twice");
        s.note_thread(&thread(2), Some(id(1)));
        drop(second);

        // Ahead of any job: a waiting one is not offered what is made for it.
        let next = |t: u8| s.thread_slot_for(&thread(t), &id(1), Turn::Next);
        let (mut a, mut b) = (next(3), next(4));
        assert!(a.short.is_some() && b.short.is_some());
        assert!(!a.settle(), "nothing freed yet");
        let mut job = s.ask(ask("p", &[1]));
        s.note_thread(&thread(1), None);
        s.threads_changed();
        assert!(job.try_take().is_none(), "freed for a thread, never a job's");
        assert!(a.settle());
        assert!(!b.settle(), "one freed is one thread's");
        s.note_thread(&thread(2), None);
        assert!(b.settle());
        drop(a);
        assert!(job.try_take().is_some(), "let go unused, it is the job's");
        drop(b);
    }

    /// Whoever waits is told as a job ends, a thread's sandbox sleeps, a
    /// claim is let go and the limits change; never as room is taken.
    #[tokio::test]
    async fn room_is_told_as_it_is_made() {
        let w = workspace(None, &[caps(Some(2), None)]);
        let (s, _n) = scheduler(&w);
        let told = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counts = told.clone();
        s.on_room(move || {
            counts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        let so_far = || told.swap(0, std::sync::atomic::Ordering::SeqCst);
        let grant = s.ask(ask("p", &[1])).try_take().unwrap();
        let slot = s.thread_slot(&thread(1), &id(1));
        assert_eq!(so_far(), 0);
        drop(slot);
        assert_eq!(so_far(), 1);
        drop(grant);
        assert_eq!(so_far(), 1);
        let mut more = w.clone();
        more.rev = pill_proto::Revision(2);
        s.configure(Some(&more));
        assert_eq!(so_far(), 1);
        s.configure(Some(&more));
        assert_eq!(so_far(), 0, "nothing newer");
    }

    /// Counts what [`Scheduler::on_room`] is told.
    fn told(s: &Scheduler) -> impl Fn() -> usize {
        let told = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counts = told.clone();
        s.on_room(move || {
            counts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        move || told.swap(0, std::sync::atomic::Ordering::SeqCst)
    }

    /// A claim that never had room tells no thread as it is let go: whoever
    /// looks for the threads waiting would wake itself with each look. Nor
    /// does one a look lets go untold; jobs take that room. One that kept
    /// others from room freed meanwhile does.
    #[tokio::test]
    async fn a_claim_that_never_had_room_tells_no_thread() {
        let (s, _n) = scheduler(&workspace(None, &[caps(Some(1), None)]));
        s.note_threads([(thread(1), id(1))]);
        let so_far = told(&s);
        for _ in 0..100 {
            assert!(s.thread_slot(&thread(2), &id(1)).short.is_some());
        }
        assert_eq!(so_far(), 0, "nothing changed");

        let short = s.thread_slot(&thread(2), &id(1));
        assert!(s.note_thread(&thread(1), None));
        s.threads_changed();
        assert_eq!(so_far(), 1);
        assert!(s.thread_slot(&thread(3), &id(1)).short.is_some(), "kept for the first");
        assert_eq!(so_far(), 0);
        drop(short);
        assert_eq!(so_far(), 1, "free for any now");

        let firm = s.thread_slot(&thread(2), &id(1));
        let mut job = s.ask(ask("p", &[1]));
        assert!(firm.short.is_none() && job.try_take().is_none());
        firm.let_go_untold();
        assert_eq!(so_far(), 0);
        assert!(job.try_take().is_some(), "the job's");
    }

    /// A claim a newer one of the same thread's replaced never has room.
    #[tokio::test]
    async fn a_replaced_claim_is_short_of_room() {
        let (s, _n) = scheduler(&workspace(None, &[caps(Some(1), None)]));
        s.note_threads([(thread(1), id(1))]);
        let mut old = s.thread_slot(&thread(2), &id(1));
        let mut new = s.thread_slot(&thread(2), &id(1));
        s.note_thread(&thread(1), None);
        assert!(!old.settle(), "its place is the newer one's");
        assert_eq!(old.short.as_ref().map(|c| c.provider.clone()), Some(Some(id(1))));
        assert!(new.settle());
        drop(old);
        assert!(s.thread_slot(&thread(3), &id(1)).short.is_some(), "the newer one's still");
    }

    /// A sandbox being stopped has its room until it is: while another
    /// makes room of its own, with the limit lowered under what runs, and
    /// when its stop fails and it runs on. Told once, as it is over.
    #[tokio::test]
    async fn a_sandbox_being_stopped_has_its_room_until_it_is() {
        let mut w = workspace(None, &[caps(Some(2), None)]);
        let (s, _n) = scheduler(&w);
        s.note_threads([(thread(1), id(1)), (thread(2), id(1))]);
        let so_far = told(&s);
        let mut job = s.ask(ask("p", &[1]));
        // Another makes room for itself meanwhile: not firm, it is in no
        // one's way, nor is this one in its. A person waits on it: the job
        // comes after.
        let mut making = s.thread_slot_for(&thread(3), &id(1), Turn::Person);
        let stopping = s.hold_awake_slot(&thread(1), &id(1));
        assert!(!s.note_thread(&thread(1), None), "no room yet");
        assert!(!making.settle(), "it runs still");
        assert!(job.try_take().is_none());
        assert_eq!(s.status()["live_sandboxes"], json!(3), "both awake and the one to be");
        drop(stopping);
        assert_eq!(so_far(), 1);
        assert!(making.settle(), "stopped: room for the one that made it");
        assert!(job.try_take().is_none());
        drop(making);
        assert!(job.try_take().is_some());
        drop(job);

        // The limit lowered under what runs, then a stop: still full.
        s.note_thread(&thread(1), Some(id(1)));
        w.sandbox_jobs.providers.insert(id(1), caps(Some(1), None));
        w.rev = pill_proto::Revision(2);
        s.configure(Some(&w));
        let stopping = s.hold_awake_slot(&thread(1), &id(1));
        s.note_thread(&thread(1), None);
        let mut making = s.thread_slot(&thread(3), &id(1));
        assert!(!making.settle());
        drop(stopping);
        assert!(!making.settle(), "one runs still, of one");
        // Its stop failed: it runs on, and nothing was freed.
        so_far();
        let stopping = s.hold_awake_slot(&thread(2), &id(1));
        assert!(!s.note_thread(&thread(2), None));
        assert!(!making.settle());
        s.note_thread(&thread(2), Some(id(1)));
        drop(stopping);
        assert!(!making.settle());
        assert_eq!(so_far(), 0);
    }

    /// Threads stopped, by a member or for room, and started, at random and
    /// with the limit changed under them: with each one's room held until
    /// its stop is over, none starts past the limit as it stands then.
    #[tokio::test]
    async fn stops_and_starts_at_random_never_pass_the_limit() {
        // A small generator of its own: the same runs every time.
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut roll = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for _ in 0..200 {
            let mut w = workspace(None, &[caps(Some(3), None)]);
            let (s, _n) = scheduler(&w);
            let mut most = 3usize;
            // What its provider runs: from a start until a stop succeeded.
            let mut runs = std::collections::BTreeSet::<u8>::new();
            let mut stopping: Vec<(u8, AwakeSlot)> = Vec::new();
            for step in 0..120u64 {
                match roll(6) {
                    0 | 1 => {
                        let t = roll(8) as u8 + 1;
                        if !runs.contains(&t) {
                            let mut slot = s.thread_slot(&thread(t), &id(1));
                            // As an eviction looks again for the room it made.
                            if slot.short.is_none() || slot.settle() {
                                assert!(runs.len() < most, "{} run of {most}", runs.len());
                                runs.insert(t);
                                s.note_thread(&thread(t), Some(id(1)));
                            }
                        }
                    }
                    2 | 3 => {
                        if let Some(&t) = runs.iter().find(|t| !stopping.iter().any(|(at, _)| at == *t)) {
                            stopping.push((t, s.hold_awake_slot(&thread(t), &id(1))));
                            s.note_thread(&thread(t), None);
                        }
                    }
                    4 if !stopping.is_empty() => {
                        let (t, held) = stopping.swap_remove(roll(stopping.len()));
                        if roll(4) == 0 {
                            s.note_thread(&thread(t), Some(id(1)));
                        } else {
                            runs.remove(&t);
                        }
                        drop(held);
                    }
                    5 if roll(4) == 0 => {
                        most = roll(4) + 1;
                        w.sandbox_jobs.providers.insert(id(1), caps(Some(most as u32), None));
                        w.rev = pill_proto::Revision(step + 2);
                        s.configure(Some(&w));
                    }
                    _ => {}
                }
            }
        }
    }

    /// The hub's look at the threads waiting for room, as `sandbox_links`
    /// has it: each in turn takes room where it may, and what is left waits.
    struct Waits {
        waiting: Vec<(u8, ThreadWait)>,
    }

    impl Waits {
        fn of(threads: impl IntoIterator<Item = (u8, Turn)>, at: &[u8]) -> Waits {
            Waits { waiting: threads.into_iter().map(|(t, turn)| (t, ThreadWait { providers: at.iter().map(|n| id(*n)).collect(), turn })).collect() }
        }

        /// Those let in now, awake from here on.
        fn look(&mut self, s: &Scheduler) -> Vec<u8> {
            let mut started = Vec::new();
            self.waiting.retain(|(t, wait)| {
                let slot = wait.providers.iter().find_map(|p| Some(s.thread_slot_for(&thread(*t), p, wait.turn)).filter(|slot| slot.short.is_none()));
                if let Some(slot) = &slot {
                    s.note_thread(&thread(*t), Some(slot.provider.clone()));
                    started.push(*t);
                }
                slot.is_none()
            });
            s.threads_wait(self.waiting.iter().map(|(_, w)| w.clone()).collect());
            started
        }
    }

    fn sleeps(s: &Scheduler, t: u8) {
        s.note_thread(&thread(t), None);
        s.threads_changed();
    }

    /// Who has each room freed at a limit of one, as each in turn lets it
    /// go: `j<n>` a job, by its place in line, `t<n>` a thread.
    fn served(s: &Scheduler, jobs: &mut Vec<(usize, Waiting)>, waits: &mut Waits, mut held: Option<Grant>) -> Vec<String> {
        let mut order = Vec::new();
        let mut awake: Option<u8> = None;
        loop {
            drop(held.take());
            if let Some(t) = awake.take() {
                sleeps(s, t);
            }
            let started = waits.look(s);
            let granted = jobs.iter_mut().enumerate().find_map(|(at, (n, job))| job.try_take().map(|grant| (at, *n, grant)));
            assert!(started.len() + usize::from(granted.is_some()) <= 1, "past the limit: {started:?}");
            if let Some((at, n, grant)) = granted {
                jobs.remove(at);
                order.push(format!("j{n}"));
                held = Some(grant);
            } else if let [t] = started[..] {
                order.push(format!("t{t}"));
                awake = Some(t);
            } else {
                return order;
            }
        }
    }

    /// One room, a backlog of jobs and threads waiting: neither has every
    /// room freed. They take it in turn, and each is served in the end; at
    /// a provider's limit on both and at the workspace's alike.
    #[tokio::test]
    async fn jobs_and_threads_waiting_share_the_room_freed() {
        for workspaces in [false, true] {
            let mut w = workspace(None, &[caps((!workspaces).then_some(1), None)]);
            w.sandbox_jobs.sandboxes_at_once = workspaces.then_some(JobCap::Count(1));
            let (s, _n) = scheduler(&w);
            let held = s.ask(ask("p", &[1])).try_take();
            assert!(held.is_some());
            let mut jobs: Vec<(usize, Waiting)> = (1..=20).map(|n| (n, s.ask(ask("p", &[1])))).collect();
            let mut waits = Waits::of([(1, Turn::Fair), (2, Turn::Fair), (3, Turn::Fair)], &[1]);
            assert!(waits.look(&s).is_empty(), "full");
            let order = served(&s, &mut jobs, &mut waits, held);
            assert_eq!(order[..7], ["j1", "t1", "j2", "t2", "j3", "t3", "j4"], "{order:?}");
            assert_eq!(order.len(), 23, "every one: {order:?}");
        }
    }

    /// A thread said to run next, or one a person waits on, has the next
    /// room before a backlog of jobs; a job said to run next goes before
    /// those not said to.
    #[tokio::test]
    async fn a_thread_said_to_run_next_goes_before_the_jobs_waiting() {
        for (turn, first) in [(Turn::Next, "t1"), (Turn::Person, "t1"), (Turn::Fair, "j1")] {
            let (s, _n) = scheduler(&workspace(None, &[caps(Some(1), None)]));
            let held = s.ask(ask("p", &[1])).try_take();
            let mut jobs: Vec<(usize, Waiting)> = (1..=5).map(|n| (n, s.ask(ask("p", &[1])))).collect();
            let mut waits = Waits::of([(1, turn)], &[1]);
            waits.look(&s);
            let order = served(&s, &mut jobs, &mut waits, held);
            assert_eq!((order[0].as_str(), order.len()), (first, 6), "{turn:?}: {order:?}");
        }
        let (s, _n) = scheduler(&workspace(None, &[caps(Some(1), None)]));
        let held = s.ask(ask("p", &[1])).try_take();
        let mut jobs: Vec<(usize, Waiting)> = (1..=3).map(|n| (n, s.ask(ask("p", &[1])))).collect();
        let mut waits = Waits::of([(1, Turn::Person)], &[1]);
        waits.look(&s);
        assert!(s.run_next(jobs[2].1.ticket()));
        assert_eq!(served(&s, &mut jobs, &mut waits, held), ["j3", "t1", "j1", "j2"]);
    }

    /// How many jobs, and threads' turns of each kind, ended.
    #[derive(Debug)]
    struct Shares {
        jobs: usize,
        turns: Vec<usize>,
    }

    /// Endings of jobs and of threads' turns, of `endings`, with a backlog of
    /// both kept waiting under a limit of `most` on both ([`shares_among`]).
    fn shares(workspaces: bool, most: usize, turn: Turn, endings: usize) -> (usize, usize) {
        let mut w = workspace(None, &[caps((!workspaces).then_some(most as u32), None)]);
        w.sandbox_jobs.sandboxes_at_once = workspaces.then_some(JobCap::Count(most as u32));
        let got = shares_among(w, 1, &[&[1]], turn, endings);
        (got.jobs, got.turns[0])
    }

    /// Endings of jobs that run at `jobs_at` alone and of threads' turns, of
    /// `endings`, with a backlog of jobs and of each of `kinds` of threads
    /// (the providers each may run at, in order) kept waiting under `w`'s
    /// limits, and the room for each thread made as the hub makes it: an
    /// idle sandbox counted until its stop is over
    /// ([`Scheduler::hold_awake_slot`]), then looked at again
    /// ([`ThreadSlot::settle`]). None ever starts past a limit.
    fn shares_among(mut w: Workspace, jobs_at: u8, kinds: &[&[u8]], turn: Turn, endings: usize) -> Shares {
        w.sandbox_jobs.at_once = Some(JobCap::Unlimited);
        let (s, _n) = scheduler(&w);
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut roll = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let kind = |t: u8| usize::from(t) % kinds.len();
        let most = w.sandbox_jobs.sandboxes_at_once().as_usize();
        let most_at = |p: u8| w.sandbox_jobs.of(&id(p)).max_sandboxes().as_usize();
        let mut backlog: Vec<Waiting> = Vec::new();
        let mut running: Vec<Grant> = Vec::new();
        // Each with where its sandbox is.
        let mut busy: Vec<(u8, u8)> = Vec::new();
        let mut idle: Vec<(u8, u8)> = Vec::new();
        let mut waiting: Vec<u8> = Vec::new();
        let mut fresh = (1..=90u8).cycle();
        let mut got = Shares { jobs: 0, turns: vec![0; kinds.len()] };
        while got.jobs + got.turns.iter().sum::<usize>() < endings {
            // A look: each in turn, at each of its providers in order.
            waiting.retain(|&t| {
                for &at in kinds[kind(t)] {
                    let mut slot = s.thread_slot_for(&thread(t), &id(at), turn);
                    for _ in 0..2 {
                        let Some(cap) = &slot.short else { break };
                        let Some(sleeps) = idle.iter().position(|(_, p)| cap.provider.as_ref().is_none_or(|full| *full == id(*p))) else { break };
                        let (sleeps, there) = idle.remove(sleeps);
                        let stopping = s.hold_awake_slot(&thread(sleeps), &id(there));
                        s.note_thread(&thread(sleeps), None);
                        drop(stopping);
                        slot.settle();
                    }
                    if slot.short.is_none() {
                        s.note_thread(&thread(t), Some(id(at)));
                        busy.push((t, at));
                        return false;
                    }
                }
                true
            });
            for of in 0..kinds.len() {
                while waiting.iter().filter(|t| kind(**t) == of).count() < 5 {
                    let t = fresh.next().unwrap();
                    if kind(t) == of && !waiting.contains(&t) && !busy.iter().chain(&idle).any(|(at_work, _)| *at_work == t) {
                        waiting.push(t);
                    }
                }
            }
            s.threads_wait(waiting.iter().map(|t| ThreadWait { providers: kinds[kind(*t)].iter().map(|p| id(*p)).collect(), turn }).collect());
            backlog.retain_mut(|job| job.try_take().map(|grant| running.push(grant)).is_none());
            while backlog.len() < 5 {
                backlog.push(s.ask(ask("p", &[jobs_at])));
            }
            let live = running.len() + busy.len() + idle.len();
            assert!(live <= most, "{live} of {most}");
            for at in (1..=w.sandbox_providers.len()).map(|p| p as u8) {
                let live = busy.iter().chain(&idle).filter(|(_, p)| *p == at).count() + if at == jobs_at { running.len() } else { 0 };
                assert!(live <= most_at(at), "{live} of {} at {at}", most_at(at));
            }
            // One of those at work ends, whichever.
            let at = roll((running.len() + busy.len()).max(1));
            if at < running.len() {
                drop(running.swap_remove(at));
                got.jobs += 1;
            } else if at - running.len() < busy.len() {
                let (t, there) = busy.swap_remove(at - running.len());
                idle.push((t, there));
                got.turns[kind(t)] += 1;
            }
        }
        got
    }

    /// A workspace whose limit on both is `most`, with A unlimited and B
    /// held to `at_b`.
    fn two_providers(most: u32, at_b: u32) -> Workspace {
        let mut w = workspace(None, &[caps(None, None), caps(Some(at_b), None)]);
        w.sandbox_jobs.sandboxes_at_once = Some(JobCap::Count(most));
        w
    }

    /// With the workspace's limit and a provider's both down to their last,
    /// jobs for that provider have their turns though the threads waiting go
    /// to another first, those a person waits on too; and so do the threads
    /// that may run at that provider alone.
    #[tokio::test]
    async fn jobs_have_turns_with_both_limits_as_tight() {
        for (most, at_b, fair, person) in [(4, 1, 400..=600, 280..=420), (4, 2, 700..=950, 300..=500), (10, 1, 130..=250, 110..=230)] {
            let w = || two_providers(most, at_b);
            let got = shares_among(w(), 2, &[&[1, 2]], Turn::Fair, 2_000);
            assert!(fair.contains(&got.jobs), "{most} in all, {at_b} at B: {got:?}");
            let got = shares_among(w(), 2, &[&[1, 2]], Turn::Person, 2_000);
            assert!(person.contains(&got.jobs), "a person waiting, {most} in all, {at_b} at B: {got:?}");

            let got = shares_among(w(), 2, &[&[1, 2], &[2]], Turn::Fair, 2_000);
            assert!(got.jobs >= 70 && got.jobs.abs_diff(got.turns[1]) <= got.jobs / 5, "as many jobs as threads for B alone, {most} in all, {at_b} at B: {got:?}");
            let got = shares_among(w(), 2, &[&[1, 2], &[2]], Turn::Person, 2_000);
            assert!(got.jobs >= 25 && got.turns[1] > got.jobs, "those a person waits on first, {most} in all, {at_b} at B: {got:?}");
        }
    }

    /// Room made by putting an idle sandbox to sleep is shared as room that
    /// comes free by itself is: with both backlogs kept full, threads no one
    /// waits on and jobs end as many; those a person waits on go first, yet
    /// never shut the jobs out.
    #[tokio::test]
    async fn room_made_by_eviction_is_shared_with_the_jobs_waiting() {
        for workspaces in [false, true] {
            for most in [1, 4, 10] {
                let (jobs, turns) = shares(workspaces, most, Turn::Fair, 2_000);
                assert!((900..=1_100).contains(&jobs), "at {most}: {jobs} jobs, {turns} turns");
                let (jobs, turns) = shares(workspaces, most, Turn::Person, 2_000);
                assert!((300..=500).contains(&jobs), "a person waiting, at {most}: {jobs} jobs, {turns} turns");
            }
        }
    }

    /// However many threads a person waits on, a job waiting has a turn
    /// after [`PERSONS_PAST_JOBS_MOST`] of them; one said to run next has
    /// the first, and a thread said to run next still goes before a job
    /// whose turn it is.
    #[tokio::test]
    async fn a_job_has_a_turn_among_threads_people_wait_on() {
        let start = |run_next: bool, threads: Vec<(u8, Turn)>| {
            let (s, _n) = scheduler(&workspace(None, &[caps(Some(1), None)]));
            let held = s.ask(ask("p", &[1])).try_take();
            let mut jobs: Vec<(usize, Waiting)> = (1..=2).map(|n| (n, s.ask(ask("p", &[1])))).collect();
            let mut waits = Waits::of(threads, &[1]);
            waits.look(&s);
            if run_next {
                assert!(s.run_next(jobs[1].1.ticket()));
            }
            served(&s, &mut jobs, &mut waits, held)
        };
        let people = |n: u8| (1..=n).map(|t| (t, Turn::Person));
        assert_eq!(start(false, people(10).collect()), ["t1", "t2", "t3", "t4", "j1", "t5", "t6", "t7", "t8", "j2", "t9", "t10"]);
        assert_eq!(start(true, people(5).collect()), ["j2", "t1", "t2", "t3", "t4", "j1", "t5"]);

        // Four went past the job; the next room is a thread's said to run next.
        let (s, _n) = scheduler(&workspace(None, &[caps(Some(1), None)]));
        let held = s.ask(ask("p", &[1])).try_take();
        let mut job = s.ask(ask("p", &[1]));
        let mut waits = Waits::of(people(6), &[1]);
        waits.look(&s);
        drop(held);
        for t in 1..=4 {
            assert_eq!(waits.look(&s), [t]);
            if t == 4 {
                waits.waiting.insert(0, (9, ThreadWait { providers: vec![id(1)], turn: Turn::Next }));
                waits.look(&s);
            }
            sleeps(&s, t);
            assert!(job.try_take().is_none(), "after {t}");
        }
        assert_eq!(waits.look(&s), [9]);
        sleeps(&s, 9);
        assert!(job.try_take().is_some(), "its turn");
    }

    /// People passing no job that waits count for nothing: one that comes
    /// after them waits its turn as any.
    #[tokio::test]
    async fn threads_that_passed_no_job_bring_no_turn_forward() {
        let (s, _n) = scheduler(&workspace(None, &[caps(Some(1), None)]));
        for t in 1..=8 {
            let slot = s.thread_slot_for(&thread(t), &id(1), Turn::Person);
            assert!(slot.short.is_none());
            s.note_thread(&thread(t), Some(id(1)));
            drop(slot);
            if t < 8 {
                sleeps(&s, t);
            }
        }
        let mut job = s.ask(ask("p", &[1]));
        let mut waits = Waits::of([(9, Turn::Person)], &[1]);
        waits.look(&s);
        sleeps(&s, 8);
        assert!(job.try_take().is_none());
        assert_eq!(waits.look(&s), [9]);
    }

    /// A sandbox let go that could not be destroyed has its room until it
    /// is, beside one its thread has since; then it is told, once.
    #[tokio::test]
    async fn a_sandbox_not_destroyed_yet_has_its_room() {
        let (s, _n) = scheduler(&workspace(None, &[caps(Some(2), None)]));
        s.note_threads([(thread(1), id(1)), (thread(2), id(1))]);
        let left = (id(1), "sb-1".to_owned());
        let going = s.hold_awake_slot(&thread(1), &id(1));
        s.note_undestroyed(left.0.clone(), left.1.clone());
        s.note_thread(&thread(1), None);
        drop(going);
        let mut job = s.ask(ask("p", &[1]));
        assert!(job.try_take().is_none());
        assert!(s.thread_slot(&thread(1), &id(1)).short.is_some(), "its thread's next one is one more");
        assert_eq!((s.status()["live_sandboxes"].clone(), s.undestroyed()), (json!(2), vec![left.clone()]));
        let so_far = told(&s);
        s.note_destroyed(&[(id(1), "sb-other".into())]);
        assert!(so_far() == 0 && job.try_take().is_none());
        s.note_destroyed(std::slice::from_ref(&left));
        let grant = job.try_take();
        assert!(so_far() == 1 && grant.is_some());
        s.note_destroyed(&[left]);
        assert_eq!(so_far(), 0);
    }

    /// Room for several at once: every thread ahead of the jobs has its
    /// own, and jobs the rest. What threads alone are held by is not
    /// theirs to keep jobs from.
    #[tokio::test]
    async fn jobs_leave_room_for_each_thread_ahead_of_them_and_no_more() {
        let mut w = workspace(None, &[caps(Some(1), None)]);
        let (s, _n) = scheduler(&w);
        s.note_threads([(thread(9), id(1))]);
        let mut jobs: Vec<Waiting> = (0..6).map(|_| s.ask(ask("p", &[1]))).collect();
        let mut waits = Waits::of([(1, Turn::Person), (2, Turn::Person)], &[1]);
        waits.look(&s);
        w.sandbox_jobs.providers.insert(id(1), caps(Some(5), None));
        w.rev = pill_proto::Revision(2);
        s.configure(Some(&w));
        let ran: Vec<Grant> = jobs.iter_mut().filter_map(Waiting::try_take).collect();
        assert_eq!(ran.len(), 2, "four free, two of them the threads'");
        assert_eq!(waits.look(&s), [1, 2]);

        // Threads at their own limit: no room a job could take is theirs.
        let (s, _n) = scheduler(&workspace(None, &[caps(Some(3), Some(1))]));
        s.note_threads([(thread(9), id(1))]);
        let mut waits = Waits::of([(1, Turn::Next)], &[1]);
        waits.look(&s);
        let ran: Vec<Grant> = (0..3).filter_map(|_| s.ask(ask("p", &[1])).try_take()).collect();
        assert_eq!(ran.len(), 2, "the two threads may not use");
    }

    /// Room left to threads that do not come for it is the jobs' again: as
    /// soon as a look finds none waiting, or with no look at all, in a
    /// while.
    #[tokio::test]
    async fn room_no_thread_comes_for_is_the_jobs_again() {
        let one = || {
            let (s, _n) = scheduler(&workspace(None, &[caps(Some(1), None)]));
            let held = s.ask(ask("p", &[1])).try_take();
            let mut job = s.ask(ask("p", &[1]));
            s.threads_wait(vec![ThreadWait { providers: vec![id(1)], turn: Turn::Next }]);
            drop(held);
            assert!(job.try_take().is_none(), "left to the thread");
            (s, job)
        };
        let (s, mut job) = one();
        s.threads_wait(Vec::new());
        assert!(job.try_take().is_some());
        let (s, mut job) = one();
        s.pump(Instant::now() + THREADS_TAKE_WITHIN / 2);
        assert!(job.try_take().is_none());
        s.pump(Instant::now() + THREADS_TAKE_WITHIN + Duration::from_secs(1));
        assert!(job.try_take().is_some());
    }

    /// `places.list` says each limit as it holds, whether the member set
    /// it, and how many are awake or running.
    #[tokio::test]
    async fn the_status_says_every_limit_and_what_is_live() {
        let mut w = workspace(None, &[caps(Some(50), Some(40)), ProviderJobLimits::default()]);
        w.sandbox_jobs.sandboxes_at_once = Some(JobCap::Count(100));
        let (s, _n) = scheduler(&w);
        s.note_threads([(thread(1), id(1)), (thread(2), id(2))]);
        let _grant = s.ask(ask("p", &[1])).try_take().unwrap();
        let said = s.status();
        assert_eq!((&said["sandboxes_max"], &said["threads_max"], &said["max"], &said["live_sandboxes"]), (&json!(100), &json!(100), &json!(100), &json!(3)));
        assert_eq!((&said["sandboxes_max_set"], &said["threads_max_set"]), (&json!(true), &json!(false)));
        let (a, b) = (&said["providers"][0], &said["providers"][1]);
        assert_eq!((&a["max_sandboxes"], &a["max_threads"], &a["max"], &a["live_sandboxes"]), (&json!(50), &json!(40), &json!(50), &json!(2)));
        assert_eq!((&a["max_sandboxes_set"], &a["max_threads_set"], &a["max_jobs_set"]), (&json!(true), &json!(true), &json!(false)));
        assert_eq!((&b["max_sandboxes"], &b["max_threads"], &b["max"], &b["live_sandboxes"]), (&json!("unlimited"), &json!("unlimited"), &json!(8), &json!(1)));
    }

    #[test]
    fn the_hubs_own_jobs_at_once_is_held_to_1_to_64_and_16_by_default() {
        assert_eq!(hub_jobs_at_once(None), 16);
        assert_eq!(hub_jobs_at_once(Some("12")), 12);
        assert_eq!(hub_jobs_at_once(Some(" 3 ")), 3);
        assert_eq!(hub_jobs_at_once(Some("0")), 1);
        assert_eq!(hub_jobs_at_once(Some("500")), 64);
        assert_eq!(hub_jobs_at_once(Some("many")), 16);
        assert_eq!(hub_jobs_at_once(Some("-2")), 16);
    }

    /// Each provider runs its own cap; past it a job overflows when the next
    /// provider's policy lets it, and waits otherwise; a freed slot goes to
    /// the waiting job on the first provider again.
    #[tokio::test]
    async fn each_provider_runs_its_own_cap_and_overflow_follows_its_policy() {
        let w = workspace(None, &[limits(2, OverflowPolicy::AfterWait), limits(2, OverflowPolicy::WhenFull)]);
        let (s, _) = scheduler(&w);
        let mut got = Vec::new();
        for n in 0..4 {
            let mut w = s.ask(ask(&format!("p{n}"), &[1, 2]));
            got.push(w.try_take().expect("room"));
        }
        assert_eq!(got.iter().map(on).collect::<Vec<_>>(), [('A', PlacementReason::Primary), ('A', PlacementReason::Primary), ('B', PlacementReason::Overflow), ('B', PlacementReason::Overflow)]);
        let mut fifth = s.ask(ask("p5", &[1, 2]));
        assert!(fifth.try_take().is_none(), "both full: it waits");
        assert_eq!(s.status()["queued"], 1);
        assert_eq!(s.status()["providers"][0]["running"], 2);
        assert_eq!(s.status()["providers"][0]["queued"], 1, "it waits on A first");
        drop(got.remove(0));
        assert_eq!(on(&fifth.try_take().expect("A's slot is free")), ('A', PlacementReason::Primary));
        assert_eq!(s.status()["queued"], 0);
    }

    /// A job reattached after a restart holds its room at once, past every
    /// cap and ahead of every job waiting, and lets it go with its grant.
    #[tokio::test]
    async fn a_reattached_job_holds_its_room_at_once_and_lets_it_go_with_its_grant() {
        let w = workspace(None, &[limits(1, OverflowPolicy::Never)]);
        let (s, _) = scheduler(&w);
        let mut waiting = s.ask(ask("p0", &[1]));
        let first = waiting.try_take().expect("room");
        // Over A's cap of one: it ran before the hub restarted.
        let attached = s.attach(id(1), "p1".into(), None, None);
        assert_eq!(on(&attached), ('A', PlacementReason::Pinned));
        assert_eq!(s.status()["providers"][0]["running"], 2);
        assert_eq!(s.running().0, 2);
        drop(first);
        let mut next = s.ask(ask("p2", &[1]));
        assert!(next.try_take().is_none(), "the reattached job still holds A's room");
        drop(attached);
        assert_eq!(on(&next.try_take().expect("its room is let go with its grant")), ('A', PlacementReason::Primary));
    }

    /// A job run in a kept sandbox starts at once whatever holds a fresh
    /// one back: the provider's cap (at it, or past it by jobs reattached),
    /// the workspace's, and the provider out of capacity for every shape or
    /// for its own.
    #[tokio::test]
    async fn a_followup_starts_at_once_past_every_cap_and_cooldown() {
        // At the provider's cap, then past it.
        let (s, _) = scheduler(&workspace(None, &[limits(1, OverflowPolicy::Never)]));
        let _full = s.ask(ask("a", &[1])).try_take().expect("room");
        assert!(s.ask(pinned("b", 1)).try_take().is_none(), "a fresh one waits");
        let first = s.ask(followup("b", 1, "bx_1")).try_take().expect("no slot is needed");
        assert_eq!(on(&first), ('A', PlacementReason::Pinned));
        let _over = [s.attach(id(1), "c".into(), None, None), s.attach(id(1), "c".into(), None, None)];
        assert!(s.ask(followup("b", 1, "bx_1")).try_take().is_some(), "over the cap");

        // At the workspace's cap.
        let (s, _) = scheduler(&workspace(Some(1), &[limits(8, OverflowPolicy::Never)]));
        let _full = s.ask(ask("a", &[1])).try_take().expect("room");
        assert!(s.ask(pinned("b", 1)).try_take().is_none(), "a fresh one waits");
        assert!(s.ask(followup("b", 1, "bx_1")).try_take().is_some());

        // Out of capacity: for every job, then for its shape alone.
        let (s, _) = scheduler_paced(&workspace(None, &[limits(8, OverflowPolicy::Never)]), steady());
        s.capacity_exhausted(&id(1));
        assert!(s.ask(pinned("b", 1)).try_take().is_none(), "a fresh one waits");
        assert!(s.ask(followup("b", 1, "bx_1")).try_take().is_some());
        assert_eq!((s.next_wake_for(&pinned("b", 1)).is_some(), s.next_wake_for(&followup("b", 1, "bx_1"))), (true, None), "no cooldown's end is waited for");
        let (s, _) = scheduler_paced(&workspace(None, &[limits(8, OverflowPolicy::Never)]), steady());
        s.capacity_exhausted_for(&id(1), Some("large"));
        assert!(s.ask(shaped(pinned("b", 1), "large")).try_take().is_none(), "a fresh one waits");
        assert!(s.ask(shaped(followup("b", 1, "bx_1"), "large")).try_take().is_some());
        assert_eq!(s.next_wake_for(&shaped(followup("b", 1, "bx_1"), "large")), None);
    }

    /// Nor is it held to the limits on jobs' and threads' sandboxes together:
    /// it starts with either full, takes no room from a thread, and is no
    /// turn of the jobs' where a thread has the next.
    #[tokio::test]
    async fn a_followup_makes_no_sandbox_the_limits_count() {
        for workspaces in [false, true] {
            let mut w = workspace(None, &[caps((!workspaces).then_some(1), None)]);
            w.sandbox_jobs.sandboxes_at_once = workspaces.then_some(JobCap::Count(1));
            let (s, _n) = scheduler(&w);
            let first = s.ask(followup("p", 1, "bx_1")).try_take().expect("nothing awake");
            assert!(s.thread_slot(&thread(1), &id(1)).short.is_none(), "it takes no room from a thread");
            s.note_threads([(thread(1), id(1))]);
            assert_eq!((s.status()["live_sandboxes"].clone(), s.status()["running"].clone()), (json!(1), json!(1)));
            let mut fresh = s.ask(ask("p", &[1]));
            assert!(fresh.try_take().is_none(), "full for a job that makes one");
            let second = s.ask(followup("p", 1, "bx_1")).try_take().expect("full, and it makes none");
            assert_eq!(s.digest_summary().cap_blocked, usize::from(workspaces), "the fresh one alone is held");
            drop((fresh, first, second));

            // A job had the last room: the next is a thread's, whatever
            // follow-ups start meanwhile, and they leave none to it.
            assert!(s.note_thread(&thread(1), None));
            s.threads_wait(vec![ThreadWait { providers: vec![id(1)], turn: Turn::Fair }]);
            let held = s.ask(ask("p", &[1])).try_take().expect("the jobs' turn");
            let mut next = s.ask(ask("p", &[1]));
            let _followup = s.ask(followup("p", 1, "bx_1")).try_take().expect("it waits for no turn");
            drop(held);
            assert!(next.try_take().is_none(), "the thread's turn");
            let _another = s.ask(followup("p", 1, "bx_1")).try_take().expect("nor for the thread's");
            assert!(s.thread_slot(&thread(2), &id(1)).short.is_none());
            assert!(next.try_take().is_some(), "had, and let go: the job's again");
        }
    }

    /// A job run in a kept sandbox takes no slot from a fresh one, on its
    /// provider or in the workspace, though it is said running; one
    /// reattached after a restart neither.
    #[tokio::test]
    async fn a_followup_takes_no_slot_from_a_fresh_job() {
        for (at_once, max) in [(None, 1), (Some(1), 8)] {
            let (s, _) = scheduler(&workspace(at_once, &[limits(max, OverflowPolicy::Never)]));
            let _asked = s.ask(followup("a", 1, "bx_1")).try_take().expect("room");
            let _attached = s.attach(id(1), "a".into(), None, Some("bx_1".into()));
            {
                let st = s.state();
                assert_eq!((Scheduler::followup_running_on(&st, &id(1), "bx_1"), Scheduler::cap_running_on(&st, &id(1)), Scheduler::cap_held_all(&st)), (2, 0, 0));
            }
            let _fresh = s.ask(ask("b", &[1])).try_take().expect("the slot is free still");
            let mut next = s.ask(ask("c", &[1]));
            assert!(next.try_take().is_none(), "and one alone");
            // Every one that runs is said running.
            let (status, digest) = (s.status(), s.digest_summary());
            assert_eq!((s.running().0, status["running"].as_u64(), status["providers"][0]["running"].as_u64()), (3, Some(3), Some(3)));
            assert_eq!((digest.running, digest.providers[0].running), (3, 3));
            // The fresh one that waits is held by the cap that holds it.
            assert_eq!(digest.cap_blocked, usize::from(at_once.is_some()));
            let said = s.waiting_on(next.ticket());
            assert_eq!(said, if at_once.is_some() { "1 sandbox jobs run at once" } else { "A runs 1 jobs at once" });
        }
    }

    /// One kept sandbox runs so many follow-ups at once: the next waits for
    /// that sandbox alone, and is told so, while another's start at once
    /// (the same id at another provider is another); it starts as one ends.
    #[tokio::test]
    async fn a_kept_sandbox_runs_so_many_followups_at_once() {
        let pace = Pace { followup_at_once: 2, ..fast() };
        let (s, _) = scheduler_paced(&workspace(Some(1), &[limits(2, OverflowPolicy::Never), limits(1, OverflowPolicy::Never)]), pace);
        // The workspace's one slot is taken; A has room for one more, so of
        // the fresh ones that wait, the cap alone holds one back.
        let _slot = s.ask(ask("z", &[1])).try_take().expect("room");
        let _fresh_waits: Vec<Waiting> = (0..3).map(|n| s.ask(ask(&format!("q{n}"), &[1]))).collect();
        let one = s.ask(followup("a", 1, "bx_1")).try_take().expect("first");
        let _two = s.ask(followup("b", 1, "bx_1")).try_take().expect("second");
        let mut third = s.ask(followup("c", 1, "bx_1"));
        let mut fourth = s.ask(followup("d", 1, "bx_1"));
        assert!(third.try_take().is_none() && fourth.try_take().is_none(), "its two are taken");
        assert_eq!(s.probe(&followup("c", 1, "bx_1")), Probe::Wait);
        assert_eq!(s.waiting_on(third.ticket()), "sandbox `bx_1` runs 2 follow-up jobs at once");
        assert_eq!((s.ahead(third.ticket()), s.ahead(fourth.ticket())), (0, 1), "never behind those waiting for a slot");
        assert_eq!(s.digest_summary().cap_blocked, 1, "no cap holds a follow-up, nor takes one a fresh job's place");
        assert!(s.ask(followup("c", 1, "bx_2")).try_take().is_some(), "another sandbox");
        assert!(s.ask(followup("c", 2, "bx_1")).try_take().is_some(), "another provider's");
        drop(one);
        assert_eq!(on(&third.try_take().expect("one ended")), ('A', PlacementReason::Pinned));
        assert!(fourth.try_take().is_some(), "the third, not kept, ended too");

        // Never none at once.
        let (s, _) = scheduler_paced(&workspace(None, &[limits(1, OverflowPolicy::Never)]), Pace { followup_at_once: 0, ..fast() });
        let _one = s.ask(followup("a", 1, "bx_1")).try_take().expect("one at least");
        let waits = s.ask(followup("a", 1, "bx_1"));
        assert_eq!(s.waiting_on(waits.ticket()), "sandbox `bx_1` runs 1 follow-up job at once");
    }

    /// What else holds a job back holds one run in a kept sandbox too: its
    /// provider removed or failed (told so), when it may ask again, and the
    /// provider passed over as full or paused until then.
    #[tokio::test]
    async fn a_followup_still_waits_for_its_time_and_is_refused_without_its_provider() {
        let (s, _) = scheduler(&workspace(None, &[limits(8, OverflowPolicy::Never)]));
        let soon = Instant::now() + Duration::from_secs(60);
        assert!(s.ask(followup("a", 2, "bx_1")).refused().expect("no such provider").contains("was removed"));
        let out = |out: Out| Ask { out: HashMap::from([(id(1), out)]), ..followup("a", 1, "bx_1") };
        assert!(s.ask(out(Out::Failed)).refused().expect("it failed it").contains("failed it"));
        for held in [out(Out::Full(soon)), out(Out::Paused(soon)), Ask { not_before: Some(soon), ..followup("a", 1, "bx_1") }] {
            assert_eq!(s.probe(&held), Probe::Wait, "{held:?}");
            assert_eq!(s.next_wake_for(&held), Some(soon), "{held:?}");
            let mut waiting = s.ask(held);
            assert!(waiting.try_take().is_none() && waiting.refused().is_none());
            assert_eq!(s.waiting_on(waiting.ticket()), "sandbox `bx_1` takes it in turn");
        }
        let past = Instant::now();
        assert!(s.ask(out(Out::Full(past))).try_take().is_some(), "over: it may again");
    }

    /// A dry run counts jobs on their way by the room each takes: to a
    /// provider's slots never against a job run in a kept sandbox there, to
    /// a kept sandbox only against that one's.
    #[tokio::test]
    async fn a_dry_run_counts_jobs_on_their_way_by_the_room_they_take() {
        let (s, _) = scheduler(&workspace(None, &[limits(2, OverflowPolicy::Never)]));
        let _one = s.ask(ask("a", &[1])).try_take().expect("room");
        let (fresh, on_1, on_2) = (pinned("b", 1), followup("b", 1, "bx_1"), followup("b", 1, "bx_2"));
        for n in [1, 9] {
            let extra = HashMap::from([(id(1), n)]);
            assert_eq!(s.probe_with_extra(&fresh, &extra), Probe::Wait);
            assert_eq!(s.probe_with_extra(&on_1, &extra), Probe::Now(id(1)));
        }
        let probe = |ask: &Ask, on_their_way: usize| s.probe_with_bound(ask, &HashMap::new(), &HashMap::from([((id(1), "bx_1".to_owned()), on_their_way)]));
        assert_eq!(probe(&on_1, DEFAULT_FOLLOWUP_AT_ONCE - 1), Probe::Now(id(1)));
        assert_eq!(probe(&on_1, DEFAULT_FOLLOWUP_AT_ONCE), Probe::Wait, "those on their way fill it");
        assert_eq!(probe(&on_2, DEFAULT_FOLLOWUP_AT_ONCE), Probe::Now(id(1)), "another sandbox");
        assert_eq!(probe(&fresh, DEFAULT_FOLLOWUP_AT_ONCE), Probe::Now(id(1)), "they take no slot");
        // One running there and those on their way are counted together.
        let _runs = s.ask(followup("c", 1, "bx_1")).try_take().expect("room");
        assert_eq!(probe(&on_1, DEFAULT_FOLLOWUP_AT_ONCE - 1), Probe::Wait);
    }

    /// Two projects after one provider's slots: neither the follow-ups one
    /// runs, nor one it has waiting, nor having just been given one, costs
    /// it its turn at a slot.
    #[tokio::test]
    async fn a_projects_followups_never_cost_it_its_turn_at_a_slot() {
        let pace = Pace { followup_at_once: 2, ..fast() };
        let (s, _) = scheduler_paced(&workspace(None, &[limits(2, OverflowPolicy::Never)]), pace);
        let mut b_runs: Vec<Grant> = (0..2).map(|_| s.ask(ask("b", &[1])).try_take().expect("room")).collect();
        // One of A's was reattached after a restart.
        let _a_followups = [s.ask(followup("a", 1, "bx_1")).try_take().expect("its sandbox has room"), s.attach(id(1), "a".into(), None, Some("bx_1".into()))];
        let mut a_waits_on_its_sandbox = s.ask(waited(followup("a", 1, "bx_1"), 30));
        assert!(a_waits_on_its_sandbox.try_take().is_none());
        // B's backlog came first, and A has one job for a slot.
        let mut backlog: Vec<Waiting> = (0..3).map(|_| s.ask(waited(ask("b", &[1]), 20))).collect();
        let mut a_fresh = s.ask(ask("a", &[1]));
        assert_eq!(s.ahead(a_fresh.ticket()), 0, "A holds no slot, B one or more");
        drop(b_runs.pop());
        let a_runs = a_fresh.try_take().expect("the first slot freed is A's");
        assert!(backlog.iter_mut().all(|w| w.try_take().is_none()));
        drop(a_runs);
        assert!(backlog[0].try_take().is_some(), "then B's");

        // Neither runs any: the one that waited longest goes first, though
        // it was given a follow-up since the other was given anything.
        let (s, _) = scheduler(&workspace(None, &[limits(1, OverflowPolicy::Never)]));
        let holds = s.ask(ask("z", &[1])).try_take().expect("room");
        let mut a_fresh = s.ask(waited(ask("a", &[1]), 20));
        let mut b_fresh = s.ask(waited(ask("b", &[1]), 10));
        drop(s.ask(followup("a", 1, "bx_1")).try_take().expect("room"));
        drop(holds);
        assert!(b_fresh.try_take().is_none());
        assert!(a_fresh.try_take().is_some(), "it waited longest");
    }

    /// A check-in's digest says the queue as `status` counts it, in all and
    /// on each provider, with how long the longest has waited, in one line.
    #[tokio::test]
    async fn the_digest_summary_counts_running_and_queued_per_provider_and_in_all() {
        let w = workspace(Some(3), &[limits(1, OverflowPolicy::Never), limits(2, OverflowPolicy::Never)]);
        let (s, _) = scheduler(&w);
        let empty = s.digest_summary();
        assert_eq!((empty.running, empty.max, empty.queued, empty.longest_wait_s), (0, 3, 0, 0));
        assert_eq!(empty.line(), "Sandbox queue: total 0/3 (0 queued, longest wait 0s) — A 0/1 (0 queued), B 0/2 (0 queued)");
        let mut on_a = s.ask(ask("p1", &[1]));
        let held = on_a.try_take().expect("room on A");
        let mut waiting = s.ask(waited(ask("p2", &[1]), 40));
        assert!(waiting.try_take().is_none(), "A is full");
        let digest = s.digest_summary();
        assert_eq!((digest.running, digest.queued), (1, 1));
        assert!(digest.longest_wait_s >= 40, "{digest:?}");
        let a = &digest.providers[0];
        assert_eq!((a.name.as_str(), a.running, a.max, a.queued), ("A", 1, 1, 1));
        assert_eq!((digest.providers[1].running, digest.providers[1].queued), (0, 0));
        assert_eq!(s.status()["queued"], digest.queued);
        assert!(digest.line().starts_with("Sandbox queue: total 1/3 (1 queued, longest wait 4"), "{}", digest.line());
        assert!(digest.line().contains("A 1/1 (1 queued, longest wait 4"), "{}", digest.line());
        drop(held);
    }

    /// `after_wait`: a job overflows past a busy provider once it waited its
    /// time; `never` takes no overflow; a job with `overflow: false` waits.
    #[tokio::test]
    async fn after_wait_never_and_a_jobs_own_no_overflow() {
        let w = workspace(None, &[limits(1, OverflowPolicy::AfterWait), ProviderJobLimits { overflow_wait_s: Some(90), ..limits(4, OverflowPolicy::AfterWait) }, limits(4, OverflowPolicy::Never)]);
        let (s, _) = scheduler(&w);
        let _busy = s.ask(ask("a", &[1, 2, 3])).try_take().unwrap();
        assert!(s.ask(ask("b", &[1, 2, 3])).try_take().is_none(), "fresh: it waits for A");
        let mut old = s.ask(waited(ask("c", &[1, 2, 3]), 91));
        assert_eq!(on(&old.try_take().expect("waited past 90s")), ('B', PlacementReason::Overflow));
        assert!(s.ask(waited(ask("d", &[1, 3]), 3_600)).try_take().is_none(), "C never takes overflow");
        assert!(s.ask(waited(Ask { overflow: false, ..ask("e", &[1, 2]) }, 3_600)).try_take().is_none(), "the job never overflows");
    }

    /// A job pinned to a provider waits on that provider alone: never behind
    /// jobs queued for another, and never taking another's freed slot.
    #[tokio::test]
    async fn a_pinned_job_never_waits_behind_another_providers_line() {
        let w = workspace(None, &[limits(1, OverflowPolicy::Never), limits(1, OverflowPolicy::Never)]);
        let (s, _) = scheduler(&w);
        let a = s.ask(ask("x", &[1])).try_take().unwrap();
        let mut line: Vec<Waiting> = (0..5).map(|n| s.ask(ask(&format!("q{n}"), &[1]))).collect();
        assert!(line.iter_mut().all(|w| w.try_take().is_none()), "A is full");
        let b = s.ask(pinned("y", 2)).try_take().expect("B has room: nothing ahead of it on B");
        assert_eq!(on(&b), ('B', PlacementReason::Pinned));
        let mut next_b = s.ask(pinned("z", 2));
        assert!(next_b.try_take().is_none());
        drop(a);
        assert!(next_b.try_take().is_none(), "A's freed slot is A's line's");
        assert!(line[0].try_take().is_some());
        drop(b);
        assert!(next_b.try_take().is_some());
    }

    /// The workspace's cap holds across providers and is changed in place:
    /// raised, a waiting job starts at once.
    #[tokio::test]
    async fn the_workspace_cap_holds_across_providers_and_changes_without_a_restart() {
        let mut w = workspace(Some(2), &[limits(8, OverflowPolicy::WhenFull), limits(8, OverflowPolicy::WhenFull)]);
        let (s, _) = scheduler(&w);
        let _one = s.ask(ask("a", &[1, 2])).try_take().unwrap();
        let _two = s.ask(pinned("b", 2)).try_take().unwrap();
        let mut third = s.ask(ask("c", &[1, 2]));
        assert!(third.try_take().is_none(), "2 at once across both");
        assert!(s.waiting_on(third.ticket()).contains("2 sandbox jobs run at once"), "{}", s.waiting_on(third.ticket()));
        w.sandbox_jobs.at_once = Some(JobCap::Count(3));
        s.configure(Some(&w));
        assert_eq!(on(&third.try_take().expect("the cap rose")), ('A', PlacementReason::Primary));
        assert_eq!(s.status()["max"], 3);
        assert_eq!(s.status()["max_set"], true);
        // Back to the hub's default.
        w.sandbox_jobs.at_once = None;
        s.configure(Some(&w));
        assert_eq!(s.status()["max"], 16);
    }

    /// Waiting jobs are served round-robin by project: a project with many
    /// queued never holds back another's first.
    #[tokio::test]
    async fn waiting_jobs_are_served_round_robin_by_project() {
        let w = workspace(Some(1), &[limits(8, OverflowPolicy::Never)]);
        let (s, _) = scheduler(&w);
        let mut running = s.ask(ask("z", &[1])).try_take().unwrap();
        let mut x: Vec<Waiting> = (0..3).map(|_| s.ask(ask("x", &[1]))).collect();
        let mut y = s.ask(ask("y", &[1]));
        assert_eq!(s.ahead(y.ticket()), 1, "y's first is second in line: after x's oldest");
        let mut order = Vec::new();
        for _ in 0..4 {
            drop(running);
            running = if let Some(g) = x[0].try_take() {
                order.push("x0");
                g
            } else if let Some(g) = y.try_take() {
                order.push("y0");
                g
            } else if let Some(g) = x[1].try_take() {
                order.push("x1");
                g
            } else if let Some(g) = x[2].try_take() {
                order.push("x2");
                g
            } else {
                panic!("none started: {order:?}");
            };
        }
        assert_eq!(order, ["x0", "y0", "x1", "x2"]);
        x.clear();
    }

    /// A provider out of capacity cools down: other jobs go past it at once
    /// (overflow, whatever its wait), one pinned to it waits for the cooldown
    /// to end and then starts.
    #[tokio::test]
    async fn a_provider_out_of_capacity_cools_down_and_jobs_go_past_it() {
        let w = workspace(None, &[limits(8, OverflowPolicy::AfterWait), limits(8, OverflowPolicy::AfterWait)]);
        let (s, _) = scheduler(&w);
        s.capacity_exhausted(&id(1));
        assert_eq!(on(&s.ask(ask("a", &[1, 2])).try_take().expect("past A at once")), ('B', PlacementReason::Overflow));
        let mut pinned_a = s.ask(pinned("b", 1));
        assert!(pinned_a.try_take().is_none(), "A cools down");
        assert!(s.waiting_on(pinned_a.ticket()).contains("A is out of capacity"));
        assert!(s.status()["providers"][0]["cooling_s"].is_u64() || s.status()["providers"][0]["cooling_s"].is_null());
        tokio::time::sleep(Duration::from_millis(80)).await;
        s.configure(Some(&w));
        assert_eq!(on(&pinned_a.try_take().expect("cooled down")), ('A', PlacementReason::Pinned));
    }

    /// Failures in a row open a provider's breaker: the member is told once,
    /// jobs fail over past it, and a success closes it.
    #[tokio::test]
    async fn failures_in_a_row_open_a_breaker_that_is_said_once() {
        let w = workspace(None, &[limits(8, OverflowPolicy::AfterWait), limits(8, OverflowPolicy::Never)]);
        // Open for a minute: never closed by time on a slow machine before
        // the asks below see it open.
        let (s, mut notices) = scheduler_paced(&w, steady());
        s.failed(&id(1));
        s.failed(&id(1));
        assert!(notices.try_recv().is_err(), "two is not yet a breaker");
        assert_eq!(on(&s.ask(ask("a", &[1, 2])).try_take().unwrap()), ('A', PlacementReason::Primary));
        s.failed(&id(1));
        let said = notices.try_recv().expect("said once it opened");
        assert!(said.text.starts_with("A failed 3 sandbox jobs in a row.") && said.text.contains("fail over to the next provider"), "{}", said.text);
        s.failed(&id(1));
        assert!(notices.try_recv().is_err(), "said once while open");
        // Failover is not overflow: `never` does not hold it back.
        assert_eq!(on(&s.ask(ask("b", &[1, 2])).try_take().unwrap()), ('B', PlacementReason::Failover));
        assert_eq!(s.status()["providers"][0]["skipped_after_failures"], true);
        // A job pinned to it still tries it, and its command having run there
        // closes the breaker.
        let pinned_c = s.ask(pinned("c", 1)).try_take().unwrap();
        assert_eq!(on(&pinned_c), ('A', PlacementReason::Pinned));
        s.succeeded_since(&id(1), pinned_c.at);
        assert_eq!(on(&s.ask(ask("d", &[1, 2])).try_take().unwrap()), ('A', PlacementReason::Primary));
        // A job's own failure on a provider: the next, as failover.
        let failed_here = Ask { out: HashMap::from([(id(1), Out::Failed)]), ..ask("e", &[1, 2]) };
        assert_eq!(on(&s.ask(failed_here).try_take().unwrap()), ('B', PlacementReason::Failover));
    }

    /// A job given a provider before newer failures there ends long after:
    /// its success is older than they are, so the breaker they opened stays
    /// open and their count stands; a job given it after them closes it.
    #[tokio::test]
    async fn a_long_job_ending_never_closes_a_breaker_opened_after_it_was_given_its_provider() {
        let w = workspace(None, &[limits(8, OverflowPolicy::WhenFull), limits(8, OverflowPolicy::WhenFull)]);
        let (s, _) = scheduler_paced(&w, steady());
        let long = s.ask(ask("a", &[1, 2])).try_take().unwrap();
        assert_eq!(on(&long), ('A', PlacementReason::Primary));
        tokio::time::sleep(Duration::from_millis(5)).await;
        for _ in 0..3 {
            s.failed(&id(1));
        }
        assert!(s.breaker_open(&id(1)));
        s.succeeded_since(&id(1), long.at);
        assert!(s.breaker_open(&id(1)), "the newer failures stand");
        assert_eq!(on(&s.ask(ask("b", &[1, 2])).try_take().unwrap()), ('B', PlacementReason::Failover));
        // A job given it after them: its command having run closes it.
        tokio::time::sleep(Duration::from_millis(5)).await;
        let later = s.ask(pinned("c", 1)).try_take().unwrap();
        s.succeeded_since(&id(1), later.at);
        assert!(!s.breaker_open(&id(1)), "a job given it after the failures closes it");
        s.failed(&id(1));
        s.failed(&id(1));
        assert!(!s.breaker_open(&id(1)), "its count started again");
        s.failed(&id(1));
        assert!(s.breaker_open(&id(1)));
    }

    /// Where a job turned away by a provider may go next: the first
    /// provider it did not pass over and that may take it as it asks now,
    /// one with room before one at its cap; else why each later one was
    /// skipped, in order, never naming those it passed over itself.
    #[tokio::test]
    async fn elsewhere_names_the_next_provider_or_why_each_later_one_was_skipped() {
        let budget = |l: ProviderJobLimits| ProviderJobLimits { daily_minutes: Some(1), ..l };
        let failed_on = |ids: &[u8], a: Ask| Ask { out: ids.iter().map(|n| (id(*n), Out::Failed)).collect(), ..a };
        let full_on = |n: u8, a: Ask| Ask { out: HashMap::from([(id(n), Out::Full(Instant::now() + Duration::from_secs(60)))]), ..a };
        let err = |r: Result<SandboxProviderId, Vec<String>>| r.expect_err("nowhere else");

        // None has room: the next healthy one, though at its cap.
        let w = workspace(None, &[limits(8, OverflowPolicy::WhenFull), limits(1, OverflowPolicy::WhenFull)]);
        let (s, _) = scheduler_paced(&w, steady());
        let _busy = s.ask(pinned("x", 2)).try_take().unwrap();
        assert_eq!(s.elsewhere(&failed_on(&[1], ask("a", &[1, 2]))), Ok(id(2)));
        // Pinned: never elsewhere, and nothing to say.
        assert_eq!(s.elsewhere(&failed_on(&[1], pinned("a", 1))), Err(Vec::new()));
        // Every one passed over by the job itself: none named.
        assert_eq!(s.elsewhere(&failed_on(&[1, 2], ask("a", &[1, 2]))), Err(Vec::new()));

        // Its breaker open.
        let (s, _) = scheduler_paced(&w, steady());
        for _ in 0..3 {
            s.failed(&id(2));
        }
        assert_eq!(err(s.elsewhere(&failed_on(&[1], ask("a", &[1, 2])))), vec!["B is skipped for now after failing jobs in a row".to_owned()]);

        // Out of capacity, cooling down.
        let (s, _) = scheduler_paced(&w, steady());
        s.capacity_exhausted(&id(2));
        assert_eq!(err(s.elsewhere(&failed_on(&[1], ask("a", &[1, 2])))), vec!["B is out of capacity for now".to_owned()]);

        // Removed while the job waited.
        assert_eq!(err(s.elsewhere(&failed_on(&[1], ask("a", &[1, 3])))), vec!["a sandbox provider it may run on was removed".to_owned()]);

        // Past a full one it would be overflow: the job's own flag, the
        // provider's policy, its spent minutes.
        let (s, _) = scheduler_paced(&w, steady());
        assert_eq!(err(s.elsewhere(&full_on(1, Ask { overflow: false, ..ask("a", &[1, 2]) }))), vec!["B takes no overflow for this job (`overflow: false`)".to_owned()]);
        let never = workspace(None, &[limits(8, OverflowPolicy::WhenFull), limits(8, OverflowPolicy::Never)]);
        let (s, _) = scheduler_paced(&never, steady());
        assert_eq!(err(s.elsewhere(&full_on(1, ask("a", &[1, 2])))), vec!["B takes no overflow".to_owned()]);
        // Past one that failed it is failover: `never` holds it not back.
        assert_eq!(s.elsewhere(&failed_on(&[1], ask("a", &[1, 2]))), Ok(id(2)));
        let spent = workspace(None, &[limits(8, OverflowPolicy::WhenFull), budget(limits(8, OverflowPolicy::WhenFull))]);
        let (s, _) = scheduler_paced(&spent, steady());
        s.count_minutes(&id(2), 5.0);
        assert_eq!(err(s.elsewhere(&full_on(1, ask("a", &[1, 2])))), vec!["B used its daily sandbox job minutes".to_owned()]);
        assert_eq!(err(s.elsewhere(&failed_on(&[1], ask("a", &[1, 2])))), vec!["B used its daily sandbox job minutes".to_owned()], "failover holds to a spent budget too");

        // Several later ones: each said, in order.
        let three = workspace(None, &[limits(8, OverflowPolicy::WhenFull), limits(8, OverflowPolicy::WhenFull), budget(limits(8, OverflowPolicy::WhenFull))]);
        let (s, _) = scheduler_paced(&three, steady());
        for _ in 0..3 {
            s.failed(&id(2));
        }
        s.count_minutes(&id(3), 5.0);
        assert_eq!(err(s.elsewhere(&failed_on(&[1], ask("a", &[1, 2, 3])))), vec!["B is skipped for now after failing jobs in a row".to_owned(), "C used its daily sandbox job minutes".to_owned()]);
    }

    /// A provider's minute budget: the member is told at 50%, 80% and 100%
    /// (each once), and at 100% it takes no more overflow.
    #[tokio::test]
    async fn a_minute_budget_warns_at_50_80_and_100_and_then_stops_overflow() {
        let budget = ProviderJobLimits { daily_minutes: Some(10), ..limits(8, OverflowPolicy::WhenFull) };
        let w = workspace(None, &[limits(1, OverflowPolicy::Never), budget]);
        let (s, mut notices) = scheduler(&w);
        let _a = s.ask(ask("a", &[1, 2])).try_take().unwrap();
        let wall = crate::now_ms();
        let used = |s: &Scheduler, min: f64| {
            let mut st = s.state();
            let (day, month) = periods(wall, "UTC");
            st.used.day = day;
            st.used.month = month;
            st.used.day_s.insert(id(2).to_string(), min * 60.0);
        };
        let said = |s: &Scheduler, notices: &mut mpsc::UnboundedReceiver<Notice>| {
            let got = {
                let mut st = s.state();
                s.count(&mut st, Instant::now(), wall)
            };
            s.post(got);
            let mut out = Vec::new();
            while let Ok(n) = notices.try_recv() {
                out.push(n.text);
            }
            out
        };
        used(&s, 4.0);
        assert!(said(&s, &mut notices).is_empty());
        used(&s, 5.0);
        assert_eq!(said(&s, &mut notices), ["B has used 50% of its daily sandbox job minutes (5 of 10 min). At 100% it stops taking overflow or failover jobs."]);
        assert!(said(&s, &mut notices).is_empty(), "said once");
        used(&s, 8.2);
        assert_eq!(said(&s, &mut notices), ["B has used 80% of its daily sandbox job minutes (8 of 10 min). At 100% it stops taking overflow or failover jobs."]);
        let mut before = s.ask(ask("b", &[1, 2]));
        assert_eq!(on(&before.try_take().unwrap()), ('B', PlacementReason::Overflow), "under budget: it overflows");
        used(&s, 10.0);
        assert_eq!(said(&s, &mut notices), ["B used its daily sandbox job minutes (10 of 10 min). It takes no more overflow or failover jobs this period: they wait for the providers ahead of it. Jobs pinned to it still run."]);
        assert_eq!(s.status()["providers"][1]["over_budget"], true);
        assert!(s.ask(ask("c", &[1, 2])).try_take().is_none(), "spent: no more overflow");
        assert_eq!(on(&s.ask(pinned("d", 2)).try_take().unwrap()), ('B', PlacementReason::Pinned), "a job pinned to it still runs");
        // A new day: counted from nothing again.
        let next_day = wall + 86_400_000;
        let fresh = {
            let mut st = s.state();
            s.count(&mut st, Instant::now(), next_day)
        };
        assert!(fresh.is_empty());
        assert!(s.state().used.day_s.get(id(2).as_str()).copied().unwrap_or(0.0) < 60.0);
    }

    /// Minutes are counted while a job holds its provider and kept on disk.
    #[tokio::test]
    async fn minutes_used_are_counted_and_kept_across_a_restart() {
        let dir = std::env::temp_dir().join(format!("pill-placement-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("sandbox-minutes.json");
        let w = workspace(None, &[limits(8, OverflowPolicy::WhenFull)]);
        let (s, _) = Scheduler::new(16, fast(), Some(file.clone()));
        s.configure(Some(&w));
        let grant = s.ask(ask("a", &[1])).try_take().unwrap();
        tokio::time::sleep(Duration::from_millis(120)).await;
        drop(grant);
        let kept: Used = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        let secs = kept.day_s.get(id(1).as_str()).copied().unwrap_or(0.0);
        assert!(secs >= 0.1, "{secs}");
        let (again, _) = Scheduler::new(16, fast(), Some(file));
        assert_eq!(again.state().used.day_s.get(id(1).as_str()).copied(), Some(secs));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A job that stops waiting leaves the line: the jobs behind it move up.
    #[tokio::test]
    async fn a_job_that_stops_waiting_leaves_the_line() {
        let w = workspace(Some(1), &[limits(8, OverflowPolicy::Never)]);
        let (s, _) = scheduler(&w);
        let running = s.ask(ask("a", &[1])).try_take().unwrap();
        let first = s.ask(ask("b", &[1]));
        let mut second = s.ask(ask("c", &[1]));
        assert_eq!(s.ahead(second.ticket()), 1);
        drop(first);
        assert_eq!(s.ahead(second.ticket()), 0);
        drop(running);
        let granted = second.try_take();
        assert!(granted.is_some());
        assert_eq!(s.running().0, 1);
        drop(granted);
        assert_eq!(s.running().0, 0, "let go with its grant");
    }

    /// B122: a waiting job said to run next (`queue.run_next`) goes ahead
    /// of every other waiting job, whatever its project's turn, the latest
    /// said first; it still waits for room (the cap holds), and a ticket
    /// that waits no more (given a provider, or gone) is not put anywhere.
    #[tokio::test]
    async fn a_job_said_to_run_next_goes_first_the_latest_said_first() {
        let w = workspace(Some(1), &[limits(8, OverflowPolicy::Never)]);
        let (s, _) = scheduler(&w);
        let running = s.ask(ask("z", &[1])).try_take().unwrap();
        let mut x = s.ask(ask("x", &[1]));
        let mut x2 = s.ask(ask("x", &[1]));
        let mut y = s.ask(ask("y", &[1]));
        assert_eq!((s.ahead(x.ticket()), s.ahead(y.ticket()), s.ahead(x2.ticket())), (0, 1, 2), "fair order before");
        assert!(s.run_next(x2.ticket()));
        assert_eq!((s.ahead(x2.ticket()), s.ahead(x.ticket()), s.ahead(y.ticket())), (0, 1, 2), "x2 first, the rest as they were");
        assert!(x2.try_take().is_none(), "said to run next, it still waits for room: the workspace runs 1");
        assert!(s.run_next(y.ticket()));
        assert_eq!((s.ahead(y.ticket()), s.ahead(x2.ticket()), s.ahead(x.ticket())), (0, 1, 2), "the latest said first");
        drop(running);
        let y_runs = y.try_take().expect("y takes the room freed");
        assert!(x.try_take().is_none() && x2.try_take().is_none());
        assert!(!s.run_next(y.ticket()), "given a provider, it waits no more");
        drop(y_runs);
        let x2_runs = x2.try_take().expect("x2 next, ahead of x");
        assert!(x.try_take().is_none());
        let gone = x.ticket();
        drop(x);
        assert!(!s.run_next(gone), "gone from the line, it is put nowhere");
        assert!(s.state().first.is_empty(), "every mark let go with its ticket");
        drop(x2_runs);
    }

    /// The run loop reads the workspace again and starts what a change lets
    /// start, with nothing else waking it.
    #[tokio::test]
    async fn the_run_loop_takes_up_a_change_without_a_restart() {
        let w = workspace(Some(1), &[limits(8, OverflowPolicy::Never)]);
        let (s, _) = scheduler(&w);
        let shared = Arc::new(Mutex::new(w.clone()));
        let read = {
            let shared = shared.clone();
            move || {
                let w = shared.lock().unwrap().clone();
                async move { Some(w) }
            }
        };
        tokio::spawn(s.clone().run(read));
        let _running = s.ask(ask("a", &[1])).try_take().unwrap();
        let mut waiting = s.ask(ask("b", &[1]));
        assert!(waiting.try_take().is_none());
        shared.lock().unwrap().sandbox_jobs.at_once = Some(JobCap::Count(2));
        let got = tokio::time::timeout(Duration::from_secs(2), waiting.granted()).await.expect("started once the cap rose");
        assert!(got.is_ok());
    }

    /// A reader of the workspace for the run loop, as `w` is now.
    fn reading(w: &Workspace) -> impl Fn() -> std::future::Ready<Option<Workspace>> {
        let w = w.clone();
        move || std::future::ready(Some(w.clone()))
    }

    /// The run loop, idle, is woken by a job asking: a job that waited out
    /// `after_wait` overflows on time with nothing else calling the
    /// scheduler (no release, no status read, no limit change).
    #[tokio::test]
    async fn an_idle_run_loop_overflows_a_waiting_job_on_time() {
        let w = workspace(None, &[limits(1, OverflowPolicy::Never), ProviderJobLimits { overflow_wait_s: Some(1), ..limits(1, OverflowPolicy::AfterWait) }]);
        let (s, _) = Scheduler::new(16, Pace { tick: Duration::from_secs(60), ..fast() }, None);
        tokio::spawn(s.clone().run(reading(&w)));
        // Parked idle in `wake.notified()`.
        tokio::time::sleep(Duration::from_millis(50)).await;
        let _first = s.ask(ask("a", &[1, 2])).try_take().expect("A has room");
        let mut second = s.ask(ask("b", &[1, 2]));
        assert!(second.try_take().is_none(), "fresh: it waits for A");
        let got = tokio::time::timeout(Duration::from_secs(3), second.granted()).await.expect("overflowed within 3s").expect("granted");
        assert_eq!(on(&got), ('B', PlacementReason::Overflow));
    }

    /// A job turned away by a provider out of capacity, with nowhere else
    /// it may go, is given that provider again once it cooled down: it
    /// never overflows when it says it must not, nor onto a `never`.
    #[tokio::test]
    async fn a_job_turned_away_for_capacity_gets_the_provider_back_after_its_cooldown() {
        for (second, job_overflows) in [(OverflowPolicy::WhenFull, false), (OverflowPolicy::Never, true)] {
            let w = workspace(None, &[limits(8, OverflowPolicy::AfterWait), limits(8, second)]);
            let (s, _) = scheduler(&w);
            let until = s.capacity_exhausted(&id(1));
            let turned = Ask { overflow: job_overflows, out: HashMap::from([(id(1), Out::Full(until))]), ..ask("a", &[1, 2]) };
            assert_eq!(s.elsewhere(&turned).ok(), None, "nowhere else: it asks again with backoff");
            let mut again = s.ask(turned);
            assert!(again.try_take().is_none() && again.refused().is_none(), "A cools down");
            tokio::time::sleep(Duration::from_millis(80)).await;
            s.configure(Some(&w));
            assert_eq!(on(&again.try_take().expect("A again once cooled")), ('A', PlacementReason::Primary), "{second:?}");
        }
    }

    /// One provider failed the job, the other turned it away for capacity:
    /// nowhere else now, and once the second cooled down it runs there as
    /// failover, never on the one that failed.
    #[tokio::test]
    async fn a_job_failed_on_one_and_turned_away_by_the_other_waits_for_the_other() {
        let w = workspace(None, &[limits(8, OverflowPolicy::AfterWait), limits(8, OverflowPolicy::AfterWait)]);
        let (s, _) = scheduler(&w);
        let until = s.capacity_exhausted(&id(2));
        let turned = Ask { out: HashMap::from([(id(1), Out::Failed), (id(2), Out::Full(until))]), ..ask("a", &[1, 2]) };
        assert_eq!(s.elsewhere(&turned).ok(), None);
        let mut again = s.ask(turned);
        assert!(again.try_take().is_none());
        tokio::time::sleep(Duration::from_millis(80)).await;
        s.configure(Some(&w));
        assert_eq!(on(&again.try_take().expect("B once cooled")), ('B', PlacementReason::Failover));
        // Somewhere else to go: the provider behind one out of capacity.
        let until = s.capacity_exhausted(&id(1));
        assert_eq!(s.elsewhere(&Ask { out: HashMap::from([(id(1), Out::Full(until))]), ..ask("b", &[1, 2]) }).ok(), Some(id(2)));
    }

    /// A, B (room by their caps) and C (one job, held): the scheduler, C's
    /// holder and a job A and B turned away for capacity, their cooldowns
    /// over, that waits.
    fn turned_away_by_a_and_b(w: &Workspace) -> (Arc<Scheduler>, Grant, Waiting) {
        let (s, _) = scheduler_paced(w, steady());
        let holder = s.ask(pinned("holder", 3)).try_take().expect("C has room");
        let over = Instant::now();
        let mut waiting = s.ask(Ask { out: HashMap::from([(id(1), Out::Full(over)), (id(2), Out::Full(over))]), ..ask("a", &[1, 2, 3]) });
        // The run loop's ticks past the cooldowns.
        for _ in 0..3 {
            s.configure(Some(w));
        }
        assert!(waiting.try_take().is_none() && waiting.refused().is_none(), "it waits");
        (s, holder, waiting)
    }

    /// A job two providers turned away for capacity waits for the third, at
    /// its cap, past their cooldowns: never given back to one with room by
    /// its cap alone, it is said to wait on the third, and runs there.
    #[tokio::test]
    async fn a_job_turned_away_for_capacity_waits_for_the_next_past_the_cooldown() {
        let w = workspace(None, &[limits(8, OverflowPolicy::AfterWait), limits(8, OverflowPolicy::WhenFull), limits(1, OverflowPolicy::AfterWait)]);
        let (s, holder, mut waiting) = turned_away_by_a_and_b(&w);
        assert_eq!(s.waiting_on(waiting.ticket()), "C runs 1 jobs at once");
        assert_eq!(s.digest_summary().providers.iter().map(|p| p.queued).collect::<Vec<_>>(), [0, 0, 1]);
        assert_eq!(s.status()["providers"].as_array().unwrap().iter().map(|p| p["queued"].as_u64().unwrap()).collect::<Vec<_>>(), [0, 0, 1]);
        // A job neither turned away still runs on A.
        let b = s.ask(ask("b", &[1, 2, 3])).try_take().expect("A has room");
        assert_eq!(on(&b), ('A', PlacementReason::Primary));
        assert!(waiting.try_take().is_none());
        assert_eq!(s.waiting_on(waiting.ticket()), "C runs 1 jobs at once");
        drop(holder);
        assert_eq!(on(&waiting.try_take().expect("C's slot is free")), ('C', PlacementReason::Overflow));
    }

    /// A job of `group` in line, that `by` turned away for capacity until
    /// `until`.
    fn turned_away(s: &Scheduler, group: &str, by: &[u8], candidates: &[u8], until: Instant) -> Waiting {
        s.ask(Ask { out: by.iter().map(|n| (id(*n), Out::Full(until))).collect(), ..ask(group, candidates) })
    }

    /// A and B with room by their caps, C with one slot, held; and D.
    fn three_and_a_paid_one() -> Workspace {
        workspace(None, &[limits(8, OverflowPolicy::AfterWait), limits(8, OverflowPolicy::WhenFull), limits(1, OverflowPolicy::AfterWait), limits(8, OverflowPolicy::AfterWait)])
    }

    /// The tries left at `n`, for jobs it turned away.
    fn tries(s: &Scheduler, n: u8) -> usize {
        s.state().recovered_full.get(&id(n)).copied().unwrap_or(0)
    }

    /// A job ends on a provider that turned another away: that one, in line
    /// for a later one at its cap, goes back there at once, rather than wait
    /// on or overflow to one behind.
    #[tokio::test]
    async fn a_job_turned_away_goes_back_as_a_sandbox_there_is_gone() {
        let w = three_and_a_paid_one();
        let (s, _) = scheduler_paced(&w, steady());
        let on_a = s.ask(pinned("x", 1)).try_take().expect("A has room");
        let _holder = s.ask(pinned("holder", 3)).try_take().expect("C has room");
        let mut waiting = turned_away(&s, "a", &[1, 2], &[1, 2, 3], Instant::now());
        s.configure(Some(&w));
        assert!(waiting.try_take().is_none());
        assert_eq!(s.waiting_on(waiting.ticket()), "C runs 1 jobs at once");
        drop(on_a);
        assert_eq!(on(&waiting.try_take().expect("A has room again")), ('A', PlacementReason::Primary));

        // Held by the workspace's cap alone, D open to it by now: A first.
        let w = Workspace { sandbox_jobs: SandboxJobLimits { at_once: Some(JobCap::Count(2)), ..w.sandbox_jobs.clone() }, ..w };
        let (s, _) = scheduler_paced(&w, steady());
        let on_a = s.ask(pinned("x", 1)).try_take().expect("A has room");
        let _holder = s.ask(pinned("holder", 3)).try_take().expect("C has room");
        let over = Instant::now();
        let full = HashMap::from([(id(1), Out::Full(over)), (id(2), Out::Full(over))]);
        let long = Ask { out: full, ..waited(ask("a", &[1, 2, 3, 4]), 600) };
        assert_eq!(s.probe(&long), Probe::Wait, "a dry run counts no wait for overflow");
        let mut waiting = s.ask(long);
        assert!(waiting.try_take().is_none());
        drop(on_a);
        assert_eq!(on(&waiting.try_take().expect("A before D")), ('A', PlacementReason::Primary));
    }

    /// Each sandbox gone lets one job try again, in the fair order: never
    /// the whole line at once.
    #[tokio::test]
    async fn each_sandbox_gone_brings_back_one_job_turned_away() {
        let w = three_and_a_paid_one();
        let (s, _) = scheduler_paced(&w, steady());
        let [first, second] = ["x", "y"].map(|g| s.ask(pinned(g, 1)).try_take().expect("A has room"));
        let _holder = s.ask(pinned("holder", 3)).try_take().expect("C has room");
        let over = Instant::now();
        let [mut w1, mut w2, mut w3] = ["w1", "w2", "w3"].map(|g| turned_away(&s, g, &[1], &[1, 3], over));
        drop(first);
        let _g1 = w1.try_take().expect("the first in line");
        for _ in 0..3 {
            s.configure(Some(&w));
        }
        assert!(w2.try_take().is_none() && w3.try_take().is_none());
        drop(second);
        let _g2 = w2.try_take().expect("the next");
        s.configure(Some(&w));
        assert!(w3.try_take().is_none());
        assert_eq!(s.waiting_on(w3.ticket()), "C runs 1 jobs at once");
        assert_eq!(tries(&s, 1), 0);
    }

    /// A job nothing ran for, or one run in a kept sandbox, frees nothing.
    #[tokio::test]
    async fn no_sandbox_gone_brings_no_job_back() {
        let w = three_and_a_paid_one();
        let (s, _) = scheduler_paced(&w, steady());
        let unstarted = s.ask(pinned("x", 1)).try_take().expect("A has room");
        let followed = s.ask(followup("y", 1, "sb-1")).try_take().expect("its sandbox has room");
        let _holder = s.ask(pinned("holder", 3)).try_take().expect("C has room");
        let mut waiting = turned_away(&s, "a", &[1], &[1, 3], Instant::now());
        unstarted.discard_unstarted();
        assert!(waiting.try_take().is_none() && tries(&s, 1) == 0, "nothing ran");
        drop(followed);
        assert!(waiting.try_take().is_none() && tries(&s, 1) == 0, "its sandbox is kept");
    }

    /// One gone while the job still passes its provider over is kept for it:
    /// it goes back as that is over, looked at then, and never before.
    #[tokio::test(start_paused = true)]
    async fn a_sandbox_gone_during_the_cooldown_counts_once_it_is_over() {
        let w = three_and_a_paid_one();
        let (s, _) = scheduler_paced(&w, Pace { tick: Duration::from_secs(600), ..steady() });
        let on_a = s.ask(pinned("x", 1)).try_take().expect("A has room");
        let _holder = s.ask(pinned("holder", 3)).try_take().expect("C has room");
        let until = Instant::now() + Duration::from_secs(30);
        let mut waiting = turned_away(&s, "a", &[1], &[1, 3], until);
        drop(on_a);
        assert!(waiting.try_take().is_none(), "not before");
        assert_eq!(tries(&s, 1), 1);
        assert_eq!(s.next_look(Instant::now()), Some(until));
        tokio::time::advance(Duration::from_secs(29)).await;
        s.configure(Some(&w));
        assert!(waiting.try_take().is_none(), "nor just before");
        tokio::time::advance(Duration::from_secs(1)).await;
        s.configure(Some(&w));
        assert_eq!(on(&waiting.try_take().expect("over")), ('A', PlacementReason::Primary));
        assert_eq!(tries(&s, 1), 0);
    }

    /// Out of capacity again for every job, what was let go before counts no
    /// more; for one shape alone, a job of another still goes back.
    #[tokio::test(start_paused = true)]
    async fn out_of_capacity_again_ends_the_tries_but_for_other_shapes() {
        let w = three_and_a_paid_one();
        for shape in [None, Some("size=xlarge")] {
            let (s, _) = scheduler_paced(&w, steady());
            let on_a = s.ask(pinned("x", 1)).try_take().expect("A has room");
            let _holder = s.ask(pinned("holder", 3)).try_take().expect("C has room");
            let until = Instant::now() + Duration::from_secs(5);
            let out = || HashMap::from([(id(1), Out::Full(until))]);
            // The larger one is ahead in line.
            let mut xlarge = s.ask(shaped(Ask { out: out(), ..ask("a", &[1, 3]) }, "size=xlarge"));
            let mut medium = s.ask(shaped(Ask { out: out(), ..ask("b", &[1, 3]) }, "size=medium"));
            drop(on_a);
            assert_eq!(tries(&s, 1), 1);
            s.capacity_exhausted_for(&id(1), shape);
            assert_eq!(tries(&s, 1), usize::from(shape.is_some()), "{shape:?}");
            tokio::time::advance(Duration::from_secs(6)).await;
            s.configure(Some(&w));
            assert!(xlarge.try_take().is_none(), "{shape:?}: A cools down for it");
            assert_eq!(medium.try_take().map(|g| on(&g)), shape.map(|_| ('A', PlacementReason::Primary)), "{shape:?}");
            // Its cooldown over, the provider-wide one leaves no try.
            if shape.is_none() {
                tokio::time::advance(Duration::from_secs(60)).await;
                s.configure(Some(&w));
                assert!(xlarge.try_take().is_none() && medium.try_take().is_none());
            }
        }
    }

    /// A try no job in line is left for is let go: one turned away later
    /// has none of it.
    #[tokio::test]
    async fn tries_end_with_the_jobs_they_were_for() {
        let w = three_and_a_paid_one();
        let later = || Instant::now() + Duration::from_secs(60);
        for leaves in [true, false] {
            let (s, _) = scheduler_paced(&w, steady());
            let on_a = s.ask(pinned("x", 1)).try_take().expect("A has room");
            let holder = s.ask(pinned("holder", 3)).try_take().expect("C has room");
            let mut waiting = turned_away(&s, "a", &[1], &[1, 3], later());
            drop(on_a);
            assert_eq!(tries(&s, 1), 1);
            let _on_c = if leaves {
                drop(waiting);
                holder
            } else {
                drop(holder);
                waiting.try_take().expect("C's slot is free")
            };
            assert_eq!(tries(&s, 1), 0, "leaves: {leaves}");
            let mut next = turned_away(&s, "b", &[1], &[1, 3], Instant::now());
            s.configure(Some(&w));
            assert!(next.try_take().is_none(), "leaves: {leaves}");
        }
        // Two for two jobs, and one of those leaves: one.
        let (s, _) = scheduler_paced(&w, steady());
        let both = ["x", "y"].map(|g| s.ask(pinned(g, 1)).try_take().expect("A has room"));
        let _holder = s.ask(pinned("holder", 3)).try_take().expect("C has room");
        let [one, _two] = ["a", "b"].map(|g| turned_away(&s, g, &[1], &[1, 3], later()));
        drop(both);
        assert_eq!(tries(&s, 1), 2);
        drop(one);
        assert_eq!(tries(&s, 1), 1);
    }

    /// A thread's sandbox gone from a provider, however it goes, brings a
    /// job turned away there back too.
    #[tokio::test]
    async fn a_threads_sandbox_gone_brings_back_a_job_turned_away() {
        let w = three_and_a_paid_one();
        for how in ["asleep", "moved", "stopped", "destroyed"] {
            let (s, _) = scheduler_paced(&w, steady());
            s.note_threads([(thread(1), id(1))]);
            let _holder = s.ask(pinned("holder", 3)).try_take().expect("C has room");
            let mut waiting = turned_away(&s, "a", &[1], &[1, 3], Instant::now());
            match how {
                "asleep" | "moved" => {
                    assert!(s.note_thread(&thread(1), (how == "moved").then(|| id(2))));
                    s.threads_changed();
                }
                "stopped" => {
                    let stopping = s.hold_awake_slot(&thread(1), &id(1));
                    assert!(!s.note_thread(&thread(1), None));
                    s.threads_changed();
                    assert!(waiting.try_take().is_none(), "it runs until it is stopped");
                    drop(stopping);
                }
                _ => {
                    s.note_undestroyed(id(1), "sb-1".into());
                    s.note_destroyed(&[(id(1), "sb-other".into())]);
                    assert!(waiting.try_take().is_none() && tries(&s, 1) == 0, "none of those noted");
                    s.note_destroyed(&[(id(1), "sb-1".into())]);
                }
            }
            assert_eq!(on(&waiting.try_take().unwrap_or_else(|| panic!("{how}: A again"))), ('A', PlacementReason::Primary), "{how}");
        }
    }

    /// A try given to a job that left before it took it is the next one's;
    /// one a job took and was turned away on is used.
    #[tokio::test]
    async fn a_try_never_taken_is_the_next_jobs() {
        let w = three_and_a_paid_one();
        for taken in [false, true] {
            let (s, _) = scheduler_paced(&w, steady());
            let on_a = s.ask(pinned("x", 1)).try_take().expect("A has room");
            let _holder = s.ask(pinned("holder", 3)).try_take().expect("C has room");
            let over = Instant::now();
            let [mut first, mut second] = ["a", "b"].map(|g| turned_away(&s, g, &[1], &[1, 3], over));
            drop(on_a);
            assert!(second.try_take().is_none(), "the first has it");
            if taken {
                first.try_take().expect("given").discard_unstarted();
            } else {
                drop(first);
            }
            assert_eq!(second.try_take().map(|g| on(&g)), (!taken).then_some(('A', PlacementReason::Primary)), "taken: {taken}");
        }
    }

    /// The provider a job was given turned it away for capacity, told as the
    /// hub tells it: then it asks again, passing that one over too.
    fn turned_away_again(s: &Scheduler, given: Grant, group: &str, candidates: &[u8], mut out: HashMap<SandboxProviderId, Out>) -> Waiting {
        out.insert(given.provider.clone(), Out::Full(s.capacity_exhausted(&given.provider)));
        given.discard_unstarted();
        s.ask(Ask { out, ..ask(group, candidates) })
    }

    /// The tries saved at `n`, for jobs given another provider by now.
    fn saved(s: &Scheduler, n: u8) -> usize {
        s.state().saved_full.get(&id(n)).map_or(0, Vec::len)
    }

    /// Two providers that turned a job away each let a sandbox go: turned
    /// away by the first again, it still has its try at the second, once.
    #[tokio::test(start_paused = true)]
    async fn a_job_turned_away_again_keeps_its_try_at_the_next() {
        let (s, _) = scheduler_paced(&three_and_a_paid_one(), steady());
        let [on_a, on_b] = [1, 2].map(|n| s.ask(pinned("x", n)).try_take().expect("room"));
        let _holder = s.ask(pinned("holder", 3)).try_take().expect("C has room");
        let until = Instant::now() + Duration::from_secs(30);
        let mut waiting = turned_away(&s, "a", &[1, 2], &[1, 2, 3], until);
        drop((on_a, on_b));
        assert_eq!((tries(&s, 1), tries(&s, 2)), (1, 1));
        tokio::time::advance(Duration::from_secs(30)).await;
        s.pump(Instant::now());
        let given = waiting.try_take().expect("over");
        assert_eq!(on(&given), ('A', PlacementReason::Primary));
        assert_eq!((tries(&s, 2), saved(&s, 2)), (0, 1), "no job in line has it");
        let out = HashMap::from([(id(2), Out::Full(until))]);
        let mut waiting = turned_away_again(&s, given, "a", &[1, 2, 3], out);
        let given = waiting.try_take().expect("B's try is its own still");
        assert_eq!(on(&given), ('B', PlacementReason::Overflow));
        // B too, with A's cooldown over: none is left at either.
        let a_until = Instant::now();
        let mut waiting = turned_away_again(&s, given, "a", &[1, 2, 3], HashMap::from([(id(1), Out::Full(a_until))]));
        tokio::time::advance(Duration::from_secs(61)).await;
        s.pump(Instant::now());
        assert!(waiting.try_take().is_none());
        assert_eq!((tries(&s, 1), tries(&s, 2), saved(&s, 1), saved(&s, 2)), (0, 0, 0, 0));
    }

    /// A sandbox gone from one provider while the job tries another counts
    /// for it as it asks again, whichever other job that one turned away
    /// runs elsewhere meanwhile, given its provider before it or after.
    #[tokio::test(start_paused = true)]
    async fn a_sandbox_gone_while_a_job_tries_another_provider_counts_for_it() {
        for runs_first in [true, false] {
            let (s, _) = scheduler_paced(&three_and_a_paid_one(), steady());
            let on_b = s.ask(pinned("x", 2)).try_take().expect("B has room");
            let over = Instant::now();
            let on_c = || turned_away(&s, "r", &[2], &[2, 3], over + Duration::from_secs(1)).try_take().expect("C has room");
            let tries_a = || turned_away(&s, "a", &[2], &[1, 2, 3], over).try_take().expect("A has room");
            let (_runs, given) = if runs_first {
                let runs = on_c();
                (runs, tries_a())
            } else {
                let given = tries_a();
                (on_c(), given)
            };
            assert_eq!(on(&given), ('A', PlacementReason::Primary));
            drop(on_b);
            assert_eq!((tries(&s, 2), saved(&s, 2)), (0, 1), "one gone, one try");
            let mut waiting = turned_away_again(&s, given, "a", &[1, 2, 3], HashMap::from([(id(2), Out::Full(over))]));
            let on_b = waiting.try_take().unwrap_or_else(|| panic!("runs first: {runs_first}: B has room again"));
            assert_eq!(on(&on_b).0, 'B');
            assert_eq!((tries(&s, 2), saved(&s, 2)), (0, 0), "used");
        }
    }

    /// A try saved for a job that runs elsewhere is never another's: not
    /// while it runs, nor once it ends or leaves, nor for one turned away
    /// by another provider since.
    #[tokio::test(start_paused = true)]
    async fn a_try_saved_for_a_job_out_of_line_is_never_anothers() {
        for ends in ["runs", "ran", "left"] {
            let (s, _) = scheduler_paced(&three_and_a_paid_one(), steady());
            let on_b = s.ask(pinned("x", 2)).try_take().expect("B has room");
            let over = Instant::now();
            // It runs on C, and holds C's slot.
            let mut first = turned_away(&s, "w", &[2], &[2, 3], over);
            let mut runs = if ends == "left" { None } else { first.try_take() };
            drop(on_b);
            assert_eq!((tries(&s, 2), saved(&s, 2)), (0, 1), "{ends}");
            let mut later = turned_away(&s, "w2", &[2], &[2, 3], over);
            s.pump(Instant::now());
            assert!(later.try_take().is_none(), "{ends}: while it runs");
            // Given A after B's sandbox was gone, and turned away there.
            let out = HashMap::from([(id(2), Out::Full(over))]);
            let given = s.ask(Ask { out: out.clone(), ..ask("w3", &[1, 2, 3]) }).try_take().expect("A has room");
            let mut third = turned_away_again(&s, given, "w3", &[1, 2, 3], out);
            assert!(third.try_take().is_none(), "{ends}: it came later");
            assert_eq!((tries(&s, 2), saved(&s, 2)), (0, 1), "{ends}");
            // Keeps C full once the first lets it go.
            let mut holder = s.ask(pinned("holder", 3));
            assert!(s.run_next(holder.ticket()));
            match ends {
                "ran" => drop(runs.take()),
                "left" => drop(first),
                _ => continue,
            }
            let _holder = holder.try_take().expect("C's slot is free");
            assert!(later.try_take().is_none() && third.try_take().is_none(), "{ends}");
            assert_eq!((tries(&s, 2), saved(&s, 2)), (0, 0), "{ends}");
        }
    }

    /// A provider out of capacity for every job ends every try there: one
    /// given and never taken, one saved, and one its job is to come back to.
    #[tokio::test(start_paused = true)]
    async fn out_of_capacity_again_ends_the_tries_out_of_line_too() {
        // Given on a try, then never taken.
        let (s, _) = scheduler_paced(&three_and_a_paid_one(), steady());
        let on_a = s.ask(pinned("x", 1)).try_take().expect("A has room");
        let _holder = s.ask(pinned("holder", 3)).try_take().expect("C has room");
        let over = Instant::now();
        let [w1, mut w2] = ["w1", "w2"].map(|g| turned_away(&s, g, &[1], &[1, 3], over));
        drop(on_a);
        assert!(s.state().held.values().any(|h| h.recovered), "the first has it");
        s.capacity_exhausted(&id(1));
        drop(w1);
        assert_eq!(tries(&s, 1), 0);
        tokio::time::advance(Duration::from_secs(61)).await;
        s.pump(Instant::now());
        assert!(w2.try_take().is_none(), "none is gone since");

        // Saved for one trying A, or taken by it as it is about to ask again.
        for asks_soon in [false, true] {
            let (s, _) = scheduler_paced(&three_and_a_paid_one(), steady());
            let on_b = s.ask(pinned("x", 2)).try_take().expect("B has room");
            let _holder = s.ask(pinned("holder", 3)).try_take().expect("C has room");
            let over = Instant::now();
            let given = turned_away(&s, "w", &[2], &[1, 2, 3], over).try_take().expect("A has room");
            drop(on_b);
            let a_until = s.capacity_exhausted(&id(1));
            if asks_soon {
                given.discard_unstarted();
                assert_eq!(s.state().returning_full.len(), 1);
                s.capacity_exhausted(&id(2));
            } else {
                s.capacity_exhausted(&id(2));
                given.discard_unstarted();
            }
            assert!(s.state().returning_full.is_empty(), "asks soon: {asks_soon}");
            assert_eq!(saved(&s, 2), 0, "asks soon: {asks_soon}");
            let mut waiting = s.ask(Ask { out: HashMap::from([(id(1), Out::Full(a_until)), (id(2), Out::Full(over))]), ..ask("w", &[1, 2, 3]) });
            tokio::time::advance(Duration::from_secs(61)).await;
            s.pump(Instant::now());
            assert!(waiting.try_take().is_none(), "asks soon: {asks_soon}");
        }
    }

    /// Room held for a thread's stop frees a sandbox only where one was
    /// awake meanwhile.
    #[tokio::test]
    async fn a_stop_of_a_thread_not_awake_frees_no_sandbox() {
        for wakes in [false, true] {
            let (s, _) = scheduler_paced(&three_and_a_paid_one(), steady());
            let _holder = s.ask(pinned("holder", 3)).try_take().expect("C has room");
            let mut waiting = turned_away(&s, "a", &[1], &[1, 3], Instant::now());
            let stopping = s.hold_awake_slot(&thread(1), &id(1));
            if wakes {
                s.note_thread(&thread(1), Some(id(1)));
                assert!(!s.note_thread(&thread(1), None), "it is being stopped still");
            }
            // One more, taken while it is: the last let go tells it.
            drop(s.hold_awake_slot(&thread(1), &id(1)));
            assert!(waiting.try_take().is_none());
            drop(stopping);
            assert_eq!(waiting.try_take().is_some(), wakes);
            assert_eq!(tries(&s, 1), 0);
        }
    }

    /// A slot let go that another job has by now: the one turned away still
    /// passes that provider over as full, so it overflows at once as before,
    /// never held to the wait past one merely busy.
    #[tokio::test]
    async fn a_try_with_no_room_left_never_holds_up_overflow() {
        let w = workspace(None, &[limits(1, OverflowPolicy::AfterWait), limits(8, OverflowPolicy::AfterWait), limits(1, OverflowPolicy::AfterWait)]);
        let (s, _) = scheduler_paced(&w, steady());
        let on_a = s.ask(pinned("x", 1)).try_take().expect("A has room");
        let holder = s.ask(pinned("holder", 3)).try_take().expect("C has room");
        let mut named = s.ask(pinned("y", 1));
        assert!(s.run_next(named.ticket()));
        let mut waiting = turned_away(&s, "a", &[1], &[1, 3], Instant::now());
        drop(on_a);
        let _on_a = named.try_take().expect("said to run next");
        assert!(waiting.try_take().is_none());
        assert_eq!((tries(&s, 1), s.waiting_on(waiting.ticket())), (1, "C runs 1 jobs at once".to_owned()));
        drop(holder);
        assert_eq!(on(&waiting.try_take().expect("C's slot is free")), ('C', PlacementReason::Overflow));
    }

    /// Under the workspace's cap, the status says one job per try is held
    /// where it was turned away, and uses none of them up.
    #[tokio::test]
    async fn the_status_counts_one_job_for_each_try() {
        let mut w = three_and_a_paid_one();
        let (s, _) = scheduler_paced(&w, steady());
        let on_a = s.ask(pinned("x", 1)).try_take().expect("A has room");
        let on_b = s.ask(pinned("y", 2)).try_take().expect("B has room");
        let _holder = s.ask(pinned("holder", 3)).try_take().expect("C has room");
        let over = Instant::now();
        let [mut first, mut second] = ["a", "b"].map(|g| turned_away(&s, g, &[1], &[1, 3], over));
        w.sandbox_jobs.at_once = Some(JobCap::Count(2));
        w.rev = pill_proto::Revision(2);
        s.configure(Some(&w));
        drop(on_a);
        for _ in 0..2 {
            assert_eq!(s.digest_summary().providers.iter().map(|p| p.queued).collect::<Vec<_>>(), [1, 0, 1, 0]);
            assert_eq!(tries(&s, 1), 1);
        }
        assert!(first.try_take().is_none() && second.try_take().is_none(), "two run of two");
        drop(on_b);
        // Held: let go, it would bring the second back too.
        let _on_a = first.try_take().expect("a slot is free");
        assert!(second.try_take().is_none());
    }

    /// Only one at its cap *behind* a provider that turned the job away
    /// holds it back from that one: past its cooldown the job overflows to
    /// it from the line of one ahead, as any newer job would.
    #[tokio::test]
    async fn a_job_turned_away_is_held_back_only_by_one_at_its_cap_behind() {
        let (over, later) = (Instant::now(), Instant::now() + Duration::from_secs(60));
        let overflow = |c: char| Some((c, PlacementReason::Overflow));
        // Those at their cap, those that turned it away and until when,
        // where it goes, and the one it is said to wait for.
        let cases = [
            (vec![1], vec![(2, over)], overflow('B'), ""),
            (vec![1], vec![(2, later)], None, "A runs 1 jobs at once"),
            (vec![1, 3], vec![(2, over)], None, "A runs 1 jobs at once"),
            (vec![2], vec![(1, over), (3, over)], overflow('C'), ""),
            (vec![2], vec![(1, over), (3, later)], None, "B runs 1 jobs at once"),
            (vec![3], vec![(1, over), (2, over)], None, "C runs 1 jobs at once"),
        ];
        for (at_cap, full, goes, waits_on) in cases {
            let w = workspace(None, &[1, 2, 3].map(|n| limits(if at_cap.contains(&n) { 1 } else { 8 }, OverflowPolicy::WhenFull)));
            let (s, _) = scheduler_paced(&w, steady());
            let _holders: Vec<Grant> = at_cap.iter().map(|n| s.ask(pinned("holder", *n)).try_take().expect("room")).collect();
            // The third is one of its providers only in the cases with it.
            let candidates: Vec<u8> = (1..=3).filter(|n| at_cap.contains(n) || full.iter().any(|(f, _)| f == n)).collect();
            let mut waiting = s.ask(Ask { out: full.iter().map(|(n, until)| (id(*n), Out::Full(*until))).collect(), ..ask("a", &candidates) });
            for _ in 0..3 {
                s.configure(Some(&w));
            }
            let case = format!("at their cap {at_cap:?}, turned away by {full:?}");
            if goes.is_none() {
                assert_eq!(s.waiting_on(waiting.ticket()), waits_on, "{case}");
            }
            assert_eq!(waiting.try_take().map(|g| on(&g)), goes, "{case}");
        }
    }

    /// A job past providers skipped after failures or cooling down is said to
    /// wait on the one after them at its cap, whether one turned it away or
    /// none did; with none after them, on the first of them.
    #[tokio::test]
    async fn a_job_past_failing_or_cooling_providers_is_said_to_wait_on_the_one_at_its_cap() {
        let w = workspace(None, &[limits(8, OverflowPolicy::AfterWait), limits(8, OverflowPolicy::WhenFull), limits(1, OverflowPolicy::AfterWait)]);
        for failing in [true, false] {
            for turned_away in [true, false] {
                let (s, _) = scheduler_paced(&w, steady());
                let _holder = s.ask(pinned("holder", 3)).try_take().expect("C has room");
                let skip = |n: u8| match failing {
                    true => (0..s.pace().breaker_after).for_each(|_| s.failed(&id(n))),
                    false => {
                        s.capacity_exhausted(&id(n));
                    }
                };
                skip(1);
                let mut out = HashMap::new();
                if turned_away {
                    out.insert(id(2), Out::Full(Instant::now()));
                } else {
                    skip(2);
                }
                let mut waiting = s.ask(Ask { out: out.clone(), ..ask("a", &[1, 2, 3]) });
                let case = format!("failing: {failing}, turned away: {turned_away}");
                assert!(waiting.try_take().is_none() && waiting.refused().is_none(), "{case}");
                assert_eq!(s.waiting_on(waiting.ticket()), "C runs 1 jobs at once", "{case}");
                assert_eq!(s.digest_summary().providers.iter().map(|p| p.queued).collect::<Vec<_>>(), [0, 0, 1], "{case}");
                let alone = s.ask(ask("b", &[1]));
                assert!(s.waiting_on(alone.ticket()).starts_with("A "), "{case}: {}", s.waiting_on(alone.ticket()));
            }
        }
    }

    /// The one it waits for may take it no more: it asks one that turned it
    /// away again, its cooldown over, rather than wait for ever.
    #[tokio::test]
    async fn a_job_turned_away_for_capacity_goes_back_once_no_other_may_take_it() {
        for gone in ["removed", "never", "spent", "failing", "cooling"] {
            let third = ProviderJobLimits { daily_minutes: Some(10), ..limits(1, OverflowPolicy::WhenFull) };
            let mut w = workspace(None, &[limits(8, OverflowPolicy::AfterWait), limits(8, OverflowPolicy::WhenFull), third]);
            let (s, _holder, mut waiting) = turned_away_by_a_and_b(&w);
            w.rev = pill_proto::Revision(2);
            match gone {
                "removed" => w.sandbox_providers.retain(|p| p.id != id(3)),
                "never" => {
                    w.sandbox_jobs.providers.insert(id(3), limits(1, OverflowPolicy::Never));
                }
                "spent" => s.count_minutes(&id(3), 10.0),
                "failing" => (0..s.pace().breaker_after).for_each(|_| s.failed(&id(3))),
                _ => {
                    s.capacity_exhausted(&id(3));
                }
            }
            s.configure(Some(&w));
            assert_eq!(on(&waiting.try_take().unwrap_or_else(|| panic!("C {gone}: A again"))), ('A', PlacementReason::Primary), "{gone}");
        }
        // Nor while C is taken as paused.
        let w = workspace(None, &[limits(8, OverflowPolicy::AfterWait), limits(8, OverflowPolicy::WhenFull), limits(1, OverflowPolicy::WhenFull)]);
        let (s, _) = scheduler(&w);
        let over = Instant::now();
        let paused = Ask { out: HashMap::from([(id(1), Out::Full(over)), (id(2), Out::Full(over)), (id(3), Out::Paused(over + Duration::from_secs(60)))]), ..ask("a", &[1, 2, 3]) };
        assert_eq!(on(&s.ask(paused).try_take().expect("A again")), ('A', PlacementReason::Primary));
        // Nor does one that takes no overflow wait for C.
        let w = workspace(None, &[limits(8, OverflowPolicy::AfterWait), limits(8, OverflowPolicy::WhenFull), limits(1, OverflowPolicy::WhenFull)]);
        let (s, _) = scheduler(&w);
        let own = Ask { overflow: false, out: HashMap::from([(id(1), Out::Full(Instant::now()))]), ..ask("a", &[1, 3]) };
        assert_eq!(on(&s.ask(own).try_take().expect("A again")), ('A', PlacementReason::Primary));
    }

    /// Every provider turned the job away for capacity: nowhere else, though
    /// an earlier one's cooldown ended while a later one took long to say
    /// so. One not yet asked is still somewhere to go.
    #[tokio::test]
    async fn elsewhere_never_names_one_that_turned_the_job_away_though_its_cooldown_is_over() {
        let w = workspace(None, &[limits(8, OverflowPolicy::WhenFull), limits(8, OverflowPolicy::WhenFull), limits(8, OverflowPolicy::WhenFull)]);
        let (s, _) = scheduler(&w);
        let (over, later) = (Instant::now(), Instant::now() + Duration::from_secs(60));
        let mut turned = Ask { out: HashMap::from([(id(1), Out::Full(over)), (id(2), Out::Full(over))]), ..ask("a", &[1, 2, 3]) };
        assert_eq!(s.elsewhere(&turned), Ok(id(3)));
        turned.out.insert(id(3), Out::Full(later));
        assert_eq!(s.elsewhere(&turned), Err(Vec::new()));
        turned.out.insert(id(3), Out::Failed);
        assert_eq!(s.elsewhere(&turned), Err(Vec::new()));
    }

    /// One at its cap is named only when none after it, with room, would be
    /// given the job now: past it, those are overflow, held to their policy,
    /// the wait it asks for and the job's own flag.
    #[tokio::test]
    async fn elsewhere_names_one_with_room_over_one_at_its_cap() {
        use OverflowPolicy::{AfterWait, Never, WhenFull};
        let after = |wait_s: u32| ProviderJobLimits { overflow_wait_s: Some(wait_s), ..limits(8, AfterWait) };
        // Each with `at_cap`'s one slot taken by another job.
        let held = |at_cap: u8, all: &[ProviderJobLimits]| {
            let (s, _) = scheduler_paced(&workspace(None, all), steady());
            let slot = s.ask(pinned("x", at_cap)).try_take().unwrap();
            (s, slot)
        };
        let full_b = |a: Ask| Ask { out: HashMap::from([(id(2), Out::Full(Instant::now() + Duration::from_secs(60)))]), ..a };
        let failed_a = |a: Ask| Ask { out: HashMap::from([(id(1), Out::Failed)]), ..a };

        // A at its cap, B turned it away: C has room.
        let (s, _slot) = held(1, &[limits(1, WhenFull), limits(8, WhenFull), limits(8, WhenFull)]);
        let asks = full_b(ask("a", &[1, 2, 3]));
        assert_eq!(s.elsewhere(&asks), Ok(id(3)));
        assert_eq!(on(&s.ask(asks).try_take().unwrap()), ('C', PlacementReason::Overflow), "where it then goes");

        // C takes overflow past a busy one only once the job waited.
        let (s, _slot) = held(1, &[limits(1, WhenFull), limits(8, WhenFull), after(60)]);
        assert_eq!(s.elsewhere(&full_b(ask("a", &[1, 2, 3]))), Ok(id(1)));
        assert_eq!(s.elsewhere(&full_b(waited(ask("a", &[1, 2, 3]), 61))), Ok(id(3)));

        // Not C yet, but D behind it.
        let (s, _slot) = held(1, &[limits(1, WhenFull), limits(8, WhenFull), after(60), limits(8, WhenFull)]);
        assert_eq!(s.elsewhere(&full_b(ask("a", &[1, 2, 3, 4]))), Ok(id(4)));

        // A failed it, B is at its cap: past B it is overflow, no failover.
        let (s, _slot) = held(2, &[limits(8, WhenFull), limits(1, WhenFull), limits(8, Never)]);
        assert_eq!(s.elsewhere(&failed_a(ask("a", &[1, 2, 3]))), Ok(id(2)));
        let (s, _slot) = held(2, &[limits(8, WhenFull), limits(1, WhenFull), limits(8, WhenFull)]);
        assert_eq!(s.elsewhere(&failed_a(ask("a", &[1, 2, 3]))), Ok(id(3)));
        assert_eq!(s.elsewhere(&failed_a(Ask { overflow: false, ..ask("a", &[1, 2, 3]) })), Ok(id(2)));
    }

    /// With none but one at its cap left to ask, one that turned the job
    /// away is named once it would be given it again: its cooldown over,
    /// behind the last at its cap, and open to its overflow. Until then, and
    /// ahead of the one at its cap, that one is, which it waits for.
    #[tokio::test]
    async fn elsewhere_names_a_cooled_down_one_it_would_be_given_over_one_at_its_cap() {
        use OverflowPolicy::{Never, WhenFull};
        let asks = |full: u8, until: Instant, failed: u8| Ask { out: HashMap::from([(id(full), Out::Full(until)), (id(failed), Out::Failed)]), ..ask("a", &[1, 2, 3]) };
        let (over, later) = (Instant::now(), Instant::now() + Duration::from_secs(60));
        let w = workspace(None, &[limits(1, WhenFull), limits(8, WhenFull), limits(8, WhenFull)]);
        let (s, _) = scheduler_paced(&w, steady());
        let _slot = s.ask(pinned("x", 1)).try_take().unwrap();

        // A at its cap, B cooled down, C just failed it.
        assert_eq!(s.elsewhere(&asks(2, over, 3)), Ok(id(2)));
        assert_eq!(on(&s.ask(asks(2, over, 3)).try_take().unwrap()), ('B', PlacementReason::Overflow), "where it then goes");
        // B still cooling down for it, or the job takes no overflow.
        for waits in [asks(2, later, 3), Ask { overflow: false, ..asks(2, over, 3) }] {
            assert_eq!(s.elsewhere(&waits), Ok(id(1)));
            assert!(s.ask(waits).try_take().is_none(), "it waits in line");
        }
        // B takes no overflow.
        let (s, _) = scheduler_paced(&workspace(None, &[limits(1, WhenFull), limits(8, Never), limits(8, WhenFull)]), steady());
        let _slot = s.ask(pinned("x", 1)).try_take().unwrap();
        assert_eq!(s.elsewhere(&asks(2, over, 3)), Ok(id(1)));

        // A cooled down, ahead of B at its cap: it waits for B.
        let (s, _) = scheduler_paced(&workspace(None, &[limits(8, WhenFull), limits(1, WhenFull), limits(8, WhenFull)]), steady());
        let _slot = s.ask(pinned("x", 2)).try_take().unwrap();
        assert_eq!(s.elsewhere(&asks(1, over, 3)), Ok(id(2)));
        assert!(s.ask(asks(1, over, 3)).try_take().is_none(), "it waits in line");
    }

    /// A group whose job was given a provider that then turned it away keeps
    /// its place: it goes ahead of one asking after it, where a job that ran
    /// would have put it behind.
    #[tokio::test]
    async fn a_grant_nothing_ran_for_never_costs_its_group_its_turn() {
        for (ran, first) in [(false, "a"), (true, "b")] {
            let w = workspace(None, &[limits(1, OverflowPolicy::Never)]);
            let (s, _) = scheduler(&w);
            let given = s.ask(ask("a", &[1])).try_take().expect("room");
            if ran {
                drop(given);
            } else {
                given.discard_unstarted();
            }
            assert_eq!(s.running().0, 0, "its room is let go");
            let holder = s.ask(ask("holder", &[1])).try_take().expect("room");
            let mut a = s.ask(waited(ask("a", &[1]), 20));
            let mut b = s.ask(waited(ask("b", &[1]), 10));
            drop(holder);
            let went = if a.try_take().is_some() { "a" } else { "b" };
            assert_eq!(went, first, "ran: {ran}");
            assert!(ran || b.try_take().is_some(), "a's room, let go, goes to b");
        }
    }

    /// A provider given to a job that leaves before it takes it, or left
    /// already, is let go as one nothing ran for: its group keeps its turn.
    #[tokio::test]
    async fn a_grant_never_taken_never_costs_its_group_its_turn() {
        let w = workspace(None, &[limits(1, OverflowPolicy::Never)]);
        let (s, _) = scheduler(&w);
        let served = || s.state().served.get("a").copied();
        let untaken = s.ask(ask("a", &[1]));
        assert_eq!((s.running().0, served()), (1, Some(1)), "given");
        drop(untaken);
        assert_eq!((s.running().0, served()), (0, None), "left before it took it");
        // Seen given, still not taken.
        let mut seen = s.ask(ask("a", &[1]));
        seen.ready().await.expect("given");
        drop(seen);
        assert_eq!((s.running().0, served()), (0, None));
        // Gone as it is given: nobody hears of it.
        let holder = s.ask(ask("holder", &[1])).try_take().expect("room");
        let mut gone = s.ask(ask("a", &[1]));
        gone.rx.close();
        drop(holder);
        assert_eq!((s.running().0, served()), (0, None), "nobody to take it");
        // Taken and let go, it ran.
        drop(s.ask(ask("a", &[1])).try_take().expect("room"));
        assert!(served().is_some());
    }

    /// Several of a group's grants given back, in either order, leave its
    /// turn as it was before them all; one that ran keeps its own.
    #[tokio::test]
    async fn grants_given_back_in_any_order_restore_the_turn_before_them() {
        let w = workspace(None, &[limits(8, OverflowPolicy::Never)]);
        let (s, _) = scheduler(&w);
        let give = || s.ask(ask("a", &[1])).try_take().expect("room");
        let served = || s.state().served.get("a").copied();
        for before in [None, Some(1)] {
            if before.is_some() {
                s.state().grants = 0;
                drop(give());
            }
            assert_eq!(served(), before);
            for earlier_first in [true, false] {
                let (one, two) = (give(), give());
                let (x, y) = if earlier_first { (one, two) } else { (two, one) };
                x.discard_unstarted();
                y.discard_unstarted();
                assert_eq!(served(), before, "{earlier_first}");
            }
        }
        let (one, two) = (give(), give());
        let latest = served();
        one.discard_unstarted();
        drop(two);
        assert_eq!(served(), latest, "the later one ran");
        // One reattached never took a turn, so has none to give back.
        s.attach(id(1), "a".into(), None, None).discard_unstarted();
        assert_eq!(served(), latest);
    }

    /// A follow-up given its sandbox's room and then let go with nothing run
    /// gives back that room and its minutes alone: its group's turn at a
    /// slot, which it never took, stays as the group's fresh jobs left it.
    #[tokio::test]
    async fn a_followup_nothing_ran_for_gives_back_its_room_and_no_turn() {
        let w = workspace(None, &[limits(8, OverflowPolicy::Never)]);
        let (s, _) = scheduler(&w);
        let served = || s.state().served.get("a").copied();
        let used = || (s.state().used.day_s.get(id(1).as_str()).copied().unwrap_or(0.0) / 60.0).round();
        for fresh_first in [false, true] {
            let _fresh = fresh_first.then(|| s.ask(ask("a", &[1])).try_take().expect("room"));
            let before = served();
            assert_eq!(before.is_some(), fresh_first);
            let given = s.ask(followup("a", 1, "bx_1")).try_take().expect("its sandbox has room");
            assert_eq!((served(), s.followups_in(&id(1), "bx_1")), (before, 1), "it takes no turn");
            let minutes = used();
            {
                let mut st = s.state();
                s.count(&mut st, Instant::now() + Duration::from_secs(600), crate::now_ms());
            }
            assert_eq!(used(), minutes + if fresh_first { 20.0 } else { 10.0 });
            given.discard_unstarted();
            assert_eq!((served(), s.followups_in(&id(1), "bx_1")), (before, 0), "nor gives one back");
            assert_eq!(used(), minutes + if fresh_first { 10.0 } else { 0.0 }, "its own minutes alone");
        }
    }

    /// A follow-up waits for its sandbox's room alone, though its provider
    /// turned jobs away for capacity and cools down, and is at its cap: it
    /// is never sent past to another, nor held by what holds a fresh job.
    #[tokio::test]
    async fn a_followup_never_waits_on_its_providers_capacity() {
        let w = workspace(None, &[limits(1, OverflowPolicy::WhenFull), limits(8, OverflowPolicy::WhenFull)]);
        let (s, _) = scheduler_paced(&w, Pace { followup_at_once: 1, ..steady() });
        let _holder = s.ask(pinned("holder", 1)).try_take().expect("room");
        s.capacity_exhausted(&id(1));
        let running = s.ask(followup("a", 1, "bx_1")).try_take().expect("its sandbox has room");
        assert_eq!(on(&running), ('A', PlacementReason::Pinned));
        let mut next = s.ask(followup("a", 1, "bx_1"));
        assert!(next.try_take().is_none(), "its sandbox is full");
        assert_eq!(s.waiting_on(next.ticket()), "sandbox `bx_1` runs 1 follow-up job at once");
        running.discard_unstarted();
        assert_eq!(on(&next.try_take().expect("its sandbox has room again")), ('A', PlacementReason::Pinned));
    }

    /// The minutes a job held a provider that then turned it away, counted
    /// on every tick meanwhile, are given back; those of a job that ran
    /// beside it are kept.
    #[tokio::test]
    async fn a_grant_nothing_ran_for_gives_its_minutes_back() {
        let w = workspace(None, &[limits(8, OverflowPolicy::Never)]);
        let (s, _) = scheduler(&w);
        let used = || {
            let st = s.state();
            [&st.used.day_s, &st.used.month_s].map(|u| (u.get(id(1).as_str()).copied().unwrap_or(0.0) / 60.0).round())
        };
        let (turned, ran) = (s.ask(ask("a", &[1])).try_take().unwrap(), s.ask(ask("b", &[1])).try_take().unwrap());
        let (now, wall) = (Instant::now(), crate::now_ms());
        for minutes in [5, 10] {
            let mut st = s.state();
            s.count(&mut st, now + Duration::from_secs(minutes * 60), wall);
        }
        assert_eq!(used(), [20.0, 20.0]);
        turned.discard_unstarted();
        assert_eq!(used(), [10.0, 10.0]);
        // A new day since: only what was counted in it is given back.
        let next = s.ask(ask("a", &[1])).try_take().unwrap();
        for (minutes, days) in [(20, 0), (25, 40)] {
            let mut st = s.state();
            s.count(&mut st, now + Duration::from_secs(minutes * 60), wall + days * 86_400_000);
        }
        assert_eq!(used(), [10.0, 10.0], "5 each, of the new day and month");
        {
            let mut st = s.state();
            Scheduler::forget_unstarted(&mut st, next.permit.number);
        }
        assert_eq!(used(), [5.0, 5.0]);
        drop((ran, next));
    }

    /// A job whose providers were all removed while it waited is told so,
    /// never left waiting.
    #[tokio::test]
    async fn a_job_whose_providers_were_removed_is_refused() {
        let mut w = workspace(Some(1), &[limits(8, OverflowPolicy::Never), limits(8, OverflowPolicy::Never)]);
        let (s, _) = scheduler(&w);
        let _running = s.ask(ask("a", &[1])).try_take().unwrap();
        let mut pinned_b = s.ask(pinned("b", 2));
        let mut on_a = s.ask(ask("c", &[1, 2]));
        assert!(pinned_b.try_take().is_none() && pinned_b.refused().is_none(), "the workspace is full");
        w.sandbox_providers.retain(|p| p.id != id(2));
        w.rev = pill_proto::Revision(2);
        s.configure(Some(&w));
        let why = tokio::time::timeout(Duration::from_secs(1), pinned_b.granted()).await.expect("told at once").err();
        assert_eq!(why, Some(NoGrant::Refused("the sandbox provider it may run on was removed".into())));
        assert!(on_a.refused().is_none(), "A is still there");
    }

    /// Failover respects a spent budget: past a broken first provider, a
    /// spent one takes no job; once the first failed the job for good and
    /// nothing else is left, the job is told why.
    #[tokio::test]
    async fn failover_never_runs_up_a_spent_budget() {
        let spent = ProviderJobLimits { daily_minutes: Some(10), ..limits(8, OverflowPolicy::WhenFull) };
        let w = workspace(None, &[limits(8, OverflowPolicy::AfterWait), spent]);
        let (s, _) = scheduler_paced(&w, steady());
        {
            let mut st = s.state();
            let (day, month) = periods(crate::now_ms(), "UTC");
            st.used.day = day;
            st.used.month = month;
            st.used.day_s.insert(id(2).to_string(), 600.0);
        }
        for _ in 0..3 {
            s.failed(&id(1));
        }
        let mut held = s.ask(ask("a", &[1, 2]));
        assert!(held.try_take().is_none() && held.refused().is_none(), "A's breaker closes in time: it waits");
        let mut gone = s.ask(Ask { out: HashMap::from([(id(1), Out::Failed)]), ..ask("b", &[1, 2]) });
        assert_eq!(gone.refused().as_deref(), Some("the providers ahead failed and B used its daily sandbox job minutes"));
        assert_eq!(on(&s.ask(pinned("c", 2)).try_take().unwrap()), ('B', PlacementReason::Pinned), "pinned still runs");
    }

    /// Nor does a provider set aside run up a spent one behind it, though
    /// that one is a job's first now: the job goes past it to the next, or
    /// waits the time out, or, where that has no end, is told both.
    #[tokio::test]
    async fn a_provider_set_aside_never_runs_up_a_spent_budget() {
        let world = |until: Option<Millis>| {
            let spent = ProviderJobLimits { daily_minutes: Some(10), ..limits(8, OverflowPolicy::WhenFull) };
            let (s, clock, rx) = clocked(&workspace(None, &[aside(limits(8, OverflowPolicy::WhenFull), until), spent, limits(8, OverflowPolicy::Never)]), steady());
            s.count_minutes(&id(2), 11.0);
            (s, clock, rx)
        };
        let failed = |on: u8, of: &[u8]| Ask { out: HashMap::from([(id(on), Out::Failed)]), ..ask("p", of) };
        let both = "B used its daily sandbox job minutes; A is in pinned-only mode and takes only jobs that name it: ";

        // For a while: it waits for A, and holds no turn to pack meanwhile.
        let (s, clock, _rx) = world(Some(T0 + 60_000));
        assert_eq!(on(&s.ask(ask("p", &[1, 2, 3])).try_take().expect("C takes it")), ('C', PlacementReason::Primary), "past a spent B, and never as overflow, which C takes none of");
        let mut waiting = s.ask(ask("p", &[1, 2]));
        assert!(waiting.try_take().is_none() && waiting.refused().is_none(), "B has room, and its minutes are spent");
        assert_eq!(s.waiting_on(waiting.ticket()), "A is in pinned-only mode (resumes in 1m)");
        assert_eq!(s.pinned_only_wait(&ask("p", &[1, 2])).as_deref(), Some("A is in pinned-only mode (resumes in 1m)"));
        assert!(s.waits_out_pinned_only(waiting.ticket()) && s.in_line(&ask("p", &[1, 2])));
        assert_eq!(s.look(&ask("p", &[1, 2]), &HashMap::new(), &FollowupsOnTheirWay::new()), Look { probe: Probe::Wait, takes: vec![], thread_left: None });
        assert_eq!(s.elsewhere(&ask("p", &[1, 2])), Err(vec!["A is in pinned-only mode".into(), "B used its daily sandbox job minutes".into()]));
        assert_eq!(on(&s.ask(pinned("p", 2)).try_take().expect("B takes it")), ('B', PlacementReason::Pinned), "pinned still runs");
        assert_eq!(on(&s.ask(ask("p", &[2, 1])).try_take().expect("B takes it")), ('B', PlacementReason::Primary), "its own first, none set aside ahead");
        clock.set(T0 + 60_000);
        s.configure(None);
        assert_eq!(on(&waiting.try_take().expect("A takes it")), ('A', PlacementReason::Primary));

        // For good: told both, and that A failed it where it did.
        let (s, _, _rx) = world(None);
        let why = s.ask(ask("p", &[1, 2])).refused().expect("it is told");
        assert!(why.starts_with(both), "{why}");
        assert!(!s.in_line(&ask("p", &[1, 2])));
        assert_eq!(s.ask(failed(1, &[1, 2])).refused().as_deref(), Some("the providers ahead failed and B used its daily sandbox job minutes"));
        // A timed one that failed the job is never waited for.
        let (s, _, _rx) = world(Some(T0 + 60_000));
        assert_eq!(s.ask(failed(1, &[1, 2])).refused().as_deref(), Some("the providers ahead failed and B used its daily sandbox job minutes"));
        assert!(!s.in_line(&failed(1, &[1, 2])));
    }

    /// A provider a job passed over as lately paused by its operator: the
    /// next takes the job as failover while it is (`never` overflow does not
    /// hold it), `elsewhere` goes past it as failed, a spent next makes the
    /// job wait for it rather than fail, and once that sighting is let go
    /// the idle run loop gives it the job on time.
    #[tokio::test]
    async fn a_provider_passed_over_as_paused_takes_the_job_again_once_that_is_let_go() {
        let w = workspace(None, &[limits(8, OverflowPolicy::Never), ProviderJobLimits { daily_minutes: Some(10), ..limits(1, OverflowPolicy::Never) }]);
        let (s, _) = Scheduler::new(16, Pace { tick: Duration::from_secs(60), ..steady() }, None);
        tokio::spawn(s.clone().run(reading(&w)));
        tokio::time::sleep(Duration::from_millis(50)).await;
        let paused = |group: &str, until: Instant| Ask { out: HashMap::from([(id(1), Out::Paused(until))]), ..ask(group, &[1, 2]) };
        let later = Instant::now() + Duration::from_secs(60);
        assert!(is_excluded(Some(&Out::Paused(later)), Instant::now()) && !is_excluded(Some(&Out::Paused(Instant::now())), Instant::now() + Duration::from_millis(1)));
        assert_eq!(s.elsewhere(&paused("e", later)).ok(), Some(id(2)), "past it as failed, never as busy");
        let on_b = s.ask(paused("a", later)).try_take().expect("B has room");
        assert_eq!(on(&on_b), ('B', PlacementReason::Failover));
        // B at its cap: the job waits, for A once its pause is let go.
        let soon = Instant::now() + Duration::from_millis(300);
        let mut waiting = s.ask(paused("b", soon));
        assert!(waiting.try_take().is_none() && waiting.refused().is_none(), "it waits");
        assert_eq!(s.next_wake_for(&paused("b", soon)), Some(soon));
        let got = tokio::time::timeout(Duration::from_secs(3), waiting.granted()).await.expect("given A once its pause is let go").expect("granted");
        assert_eq!(on(&got), ('A', PlacementReason::Primary));
        // Past a paused A, a spent B: it waits for A, never told it failed.
        {
            let mut st = s.state();
            let (day, month) = periods(crate::now_ms(), "UTC");
            st.used.day = day;
            st.used.month = month;
            st.used.day_s.insert(id(2).to_string(), 600.0);
        }
        let mut held = s.ask(paused("c", later));
        assert!(held.try_take().is_none() && held.refused().is_none(), "held for A, not refused");
        drop((on_b, got));
    }

    /// A job that one provider failed waits in line for the other while that
    /// one cools down, is skipped after failures or has room; never for one
    /// it passed over too, whose minutes are spent, or that was removed;
    /// never pinned.
    #[tokio::test]
    async fn a_job_waits_in_line_for_a_provider_it_did_not_pass_over() {
        let w = workspace(None, &[limits(8, OverflowPolicy::Never), ProviderJobLimits { daily_minutes: Some(10), ..limits(8, OverflowPolicy::Never) }]);
        let past = |out: Out| Ask { out: HashMap::from([(id(1), out)]), ..ask("a", &[1, 2]) };
        let later = Instant::now() + Duration::from_secs(60);
        let (s, _) = scheduler_paced(&w, steady());
        assert!(s.in_line(&past(Out::Failed)), "it has room");
        s.capacity_exhausted(&id(2));
        assert!(s.elsewhere(&past(Out::Failed)).is_err(), "the premise: it cools down");
        assert!(s.in_line(&past(Out::Failed)) && s.in_line(&past(Out::Paused(later))), "it cools down");
        let (s, _) = scheduler_paced(&w, steady());
        (0..3).for_each(|_| s.failed(&id(2)));
        assert!(s.breaker_open(&id(2)) && s.elsewhere(&past(Out::Failed)).is_err(), "the premise: it is skipped");
        assert!(s.in_line(&past(Out::Failed)) && s.in_line(&past(Out::Paused(later))), "it is skipped for now");
        for out in [Out::Failed, Out::Paused(later)] {
            assert!(!s.in_line(&Ask { out: HashMap::from([(id(1), Out::Failed), (id(2), out)]), ..ask("a", &[1, 2]) }), "none left: {out:?}");
        }
        assert!(!s.in_line(&pinned("p", 2)), "pinned, it is asked again by its own backoff");
        assert!(!s.in_line(&Ask { candidates: vec![id(1), id(9)], ..past(Out::Failed) }), "one removed never comes");
        // Its minutes spent: never past another that failed it, though a job
        // first in line there still waits for it.
        s.count_minutes(&id(2), 11.0);
        assert!(!s.in_line(&past(Out::Failed)), "spent");
        assert!(s.in_line(&ask("a", &[2, 1])));
        assert!(s.in_line(&Ask { out: HashMap::from([(id(1), Out::Failed)]), ..ask("a", &[2, 1]) }), "its own first");
    }

    /// With three providers, the first busy and the second broken, the third
    /// is overflow (its policy and the job's own apply), never failover.
    #[tokio::test]
    async fn past_a_busy_and_a_broken_provider_the_third_is_overflow() {
        let mut w = workspace(None, &[limits(1, OverflowPolicy::AfterWait), limits(8, OverflowPolicy::WhenFull), limits(8, OverflowPolicy::Never)]);
        let (s, _) = scheduler_paced(&w, steady());
        let _busy = s.ask(ask("a", &[1])).try_take().unwrap();
        for _ in 0..3 {
            s.failed(&id(2));
        }
        assert!(s.ask(ask("b", &[1, 2, 3])).try_take().is_none(), "C takes no overflow");
        assert!(s.ask(Ask { out: HashMap::from([(id(2), Out::Failed)]), ..ask("c", &[1, 2, 3]) }).try_take().is_none(), "nor past a failed B");
        w.sandbox_jobs.providers.insert(id(3), limits(8, OverflowPolicy::WhenFull));
        s.configure(Some(&w));
        assert!(s.ask(Ask { overflow: false, ..ask("d", &[1, 2, 3]) }).try_take().is_none(), "the job's own `overflow: false` holds");
        assert_eq!(on(&s.ask(ask("e", &[1, 2, 3])).try_take().unwrap()), ('C', PlacementReason::Overflow));
    }

    /// A job's own older read of the workspace never undoes a newer one.
    #[tokio::test]
    async fn an_older_workspace_never_undoes_a_newer_one() {
        let mut w = workspace(Some(3), &[limits(8, OverflowPolicy::Never)]);
        w.rev = pill_proto::Revision(5);
        let (s, _) = scheduler(&w);
        let mut old = w.clone();
        old.rev = pill_proto::Revision(4);
        old.sandbox_jobs.at_once = Some(JobCap::Count(1));
        s.configure(Some(&old));
        assert_eq!(s.status()["max"], 3);
        s.configure(None);
        assert_eq!(s.status()["max"], 3, "a failed read keeps what was taken up");
        assert_eq!(s.status()["providers"].as_array().map(Vec::len), Some(1));
    }

    /// Started in a time zone whose day is not UTC's, the minutes kept for
    /// today there are kept: nothing is counted before the zone is read.
    #[tokio::test]
    async fn minutes_kept_survive_a_start_in_a_time_zone_not_utc() {
        let dir = std::env::temp_dir().join(format!("pill-placement-tz-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("sandbox-minutes.json");
        let wall = crate::now_ms();
        // One of the two is always on another day than UTC.
        let tz = ["Pacific/Kiritimati", "Pacific/Pago_Pago"].into_iter().find(|tz| periods(wall, tz).0 != periods(wall, "UTC").0).unwrap();
        let (day, month) = periods(wall, tz);
        let kept = Used { day, month, day_s: HashMap::from([(id(1).to_string(), 600.0)]), month_s: HashMap::from([(id(1).to_string(), 600.0)]), warned: HashSet::new() };
        std::fs::write(&file, serde_json::to_vec(&kept).unwrap()).unwrap();
        let mut w = workspace(None, &[ProviderJobLimits { daily_minutes: Some(60), ..limits(8, OverflowPolicy::WhenFull) }]);
        w.timezone = tz.into();
        let (s, _) = Scheduler::new(16, fast(), Some(file.clone()));
        let _ = s.status();
        tokio::spawn(s.clone().run(reading(&w)));
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(s.status()["providers"][0]["minutes_today"], 10.0, "{tz}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A workspace on `auto` counts its minutes by the day it is where the
    /// hub is, not by UTC's.
    #[test]
    fn periods_on_auto_are_this_machines_days() {
        const CHILD: &str = "PILL_TEST_PERIODS_ON_AUTO";
        // 2026-12-31 12:00 UTC: already the next year in Kiritimati (+14).
        let at = 1_798_718_400_000;
        assert_eq!(periods(at, "UTC"), ("2026-12-31".into(), "2026-12".into()));
        if std::env::var_os(CHILD).is_some() {
            for auto in ["auto", "AUTO", ""] {
                assert_eq!(periods(at, auto), ("2027-01-01".into(), "2027-01".into()), "`{auto}`");
            }
            return;
        }
        // In a process of its own: `TZ` is read from the environment, which
        // the other tests here share.
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "placement::tests::periods_on_auto_are_this_machines_days", "--nocapture"])
            .env(CHILD, "1")
            .env("TZ", "Pacific/Kiritimati")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&out.stderr));
    }

    #[test]
    fn the_hubs_own_override_is_none_unless_it_says_a_number() {
        assert_eq!(hub_jobs_at_once_env(None), None);
        assert_eq!(hub_jobs_at_once_env(Some("12")), Some(12));
        assert_eq!(hub_jobs_at_once_env(Some(" 3 ")), Some(3));
        assert_eq!(hub_jobs_at_once_env(Some("0")), Some(1));
        assert_eq!(hub_jobs_at_once_env(Some("500")), Some(64));
        assert_eq!(hub_jobs_at_once_env(Some("many")), None);
        assert_eq!(hub_jobs_at_once_env(Some("-2")), None);
    }

    /// With no cap of its own and none from the hub, the workspace runs as
    /// many at once as its heavy-job providers together: never fewer than
    /// 16, with no 64 ceiling, and a provider that takes no heavy jobs adds
    /// nothing. Its own cap wins while set; the hub's own wins over the sum.
    #[tokio::test]
    async fn an_unset_cap_is_the_heavy_job_providers_max_jobs_together() {
        let (s, _) = Scheduler::new_with_override(None, fast(), None);
        assert_eq!((s.status()["max"].clone(), s.status()["hub_max"].clone()), (json!(16), json!(16)), "before the workspace is read");
        let mut w = workspace(None, &[limits(8, OverflowPolicy::AfterWait), limits(20, OverflowPolicy::AfterWait)]);
        s.configure(Some(&w));
        let st = s.status();
        assert_eq!((&st["max"], &st["hub_max"], &st["max_set"], &st["providers_max"], &st["cap_blocked"]), (&json!(28), &json!(28), &json!(false), &json!(28), &json!(0)), "{st}");
        // A third provider that takes no heavy jobs adds nothing.
        w = workspace(None, &[limits(8, OverflowPolicy::AfterWait), limits(20, OverflowPolicy::AfterWait), limits(20, OverflowPolicy::WhenFull)]);
        w.sandbox_providers[2].use_for_heavy_jobs = false;
        w.rev = pill_proto::Revision(2);
        s.configure(Some(&w));
        assert_eq!((&s.status()["max"], &s.status()["providers_max"]), (&json!(28), &json!(28)));
        // Its own cap wins while set, and the default is still said.
        w.sandbox_jobs.at_once = Some(JobCap::Count(12));
        w.rev = pill_proto::Revision(3);
        s.configure(Some(&w));
        let st = s.status();
        assert_eq!((&st["max"], &st["max_set"], &st["hub_max"]), (&json!(12), &json!(true), &json!(28)), "{st}");
        w.sandbox_jobs.at_once = None;
        w.rev = pill_proto::Revision(4);
        s.configure(Some(&w));
        assert_eq!((&s.status()["max"], &s.status()["max_set"]), (&json!(28), &json!(false)));
        // Small providers: 16 at least.
        let small = workspace(None, &[limits(2, OverflowPolicy::AfterWait), limits(3, OverflowPolicy::AfterWait)]);
        let (s2, _) = Scheduler::new_with_override(None, fast(), None);
        s2.configure(Some(&small));
        assert_eq!((&s2.status()["max"], &s2.status()["providers_max"]), (&json!(16), &json!(5)));
        // Past 64: no 64 ceiling any more; the sanity bound past that.
        let big = workspace(None, &[limits(40, OverflowPolicy::AfterWait), limits(40, OverflowPolicy::AfterWait)]);
        let (s3, _) = Scheduler::new_with_override(None, fast(), None);
        s3.configure(Some(&big));
        assert_eq!((&s3.status()["max"], &s3.status()["hub_max"], &s3.status()["providers_max"]), (&json!(80), &json!(80), &json!(80)));
        let huge = workspace(None, &[limits(9_000, OverflowPolicy::AfterWait), limits(9_000, OverflowPolicy::AfterWait)]);
        let (s5, _) = Scheduler::new_with_override(None, fast(), None);
        s5.configure(Some(&huge));
        assert_eq!((&s5.status()["max"], &s5.status()["providers_max"]), (&json!(pill_proto::places::SANDBOX_JOBS_MOST), &json!(18_000)));
        // The hub's own (`PILL_HUB_SANDBOX_JOBS`) wins over the sum.
        let (s4, _) = Scheduler::new_with_override(Some(10), fast(), None);
        s4.configure(Some(&workspace(None, &[limits(8, OverflowPolicy::AfterWait), limits(20, OverflowPolicy::AfterWait)])));
        assert_eq!((&s4.status()["max"], &s4.status()["hub_max"], &s4.status()["providers_max"]), (&json!(10), &json!(10), &json!(28)));
    }

    /// A provider set unlimited takes every job at once, far past 64: with
    /// no workspace cap of its own (and none from the hub) the workspace
    /// follows it, unlimited too, while a finite workspace cap still holds.
    /// Settings and the digest say `unlimited`. Its cooldown and breaker
    /// still pass it over, and a number again holds again.
    #[tokio::test]
    async fn an_unlimited_provider_and_workspace_take_every_job_and_still_cool_down_and_break() {
        let unlimited = ProviderJobLimits { max_jobs: Some(JobCap::Unlimited), overflow: Some(OverflowPolicy::WhenFull), ..Default::default() };
        let mut w = workspace(Some(64), &[unlimited.clone(), limits(8, OverflowPolicy::WhenFull)]);
        let (s, mut notices) = Scheduler::new_with_override(None, steady(), None);
        s.configure(Some(&w));
        let st = s.status();
        assert_eq!((&st["max"], &st["unlimited"], &st["max_set"], &st["hub_max"], &st["providers_max"]), (&json!(64), &json!(false), &json!(true), &json!("unlimited"), &json!("unlimited")), "{st}");
        assert_eq!((&st["providers"][0]["max"], &st["providers"][0]["unlimited"]), (&json!("unlimited"), &json!(true)), "{st}");
        // A finite workspace cap still holds them.
        let mut held: Vec<Grant> = (0..64).map(|n| s.ask(ask(&format!("p{n}"), &[1, 2])).try_take().expect("room")).collect();
        assert!(held.iter().all(|g| on(g) == ('A', PlacementReason::Primary)));
        let mut sixty_fifth = s.ask(ask("p64", &[1, 2]));
        assert!(sixty_fifth.try_take().is_none(), "the workspace's own cap holds");
        assert_eq!(s.status()["cap_blocked"], 1);
        // Left unset, it follows the unlimited provider: never clamped to 16 or 64.
        w.sandbox_jobs.at_once = None;
        w.rev = pill_proto::Revision(2);
        s.configure(Some(&w));
        let st = s.status();
        assert_eq!((&st["max"], &st["unlimited"], &st["max_set"], &st["hub_max"]), (&json!("unlimited"), &json!(true), &json!(false), &json!("unlimited")), "{st}");
        held.push(sixty_fifth.try_take().expect("unlimited by default now"));
        // The hub's own override still wins over the providers' sum.
        let (hub_capped, _) = Scheduler::new_with_override(Some(10), steady(), None);
        hub_capped.configure(Some(&w));
        assert_eq!((&hub_capped.status()["max"], &hub_capped.status()["hub_max"]), (&json!(10), &json!(10)));
        // Set unlimited explicitly too: the same, and said as set.
        w.sandbox_jobs.at_once = Some(JobCap::Unlimited);
        w.rev = pill_proto::Revision(3);
        s.configure(Some(&w));
        assert_eq!(s.status()["max_set"], true);
        for n in 65..300 {
            held.push(s.ask(ask(&format!("p{n}"), &[1, 2])).try_take().expect("unlimited takes every job"));
        }
        assert!(held.iter().all(|g| on(g) == ('A', PlacementReason::Primary)), "A never fills");
        let st = s.status();
        assert_eq!((&st["running"], &st["max"], &st["unlimited"], &st["max_set"], &st["cap_blocked"]), (&json!(300), &json!("unlimited"), &json!(true), &json!(true), &json!(0)), "{st}");
        let digest = s.digest_summary();
        assert!(digest.line().starts_with("Sandbox queue: total 300/unlimited (0 queued"), "{}", digest.line());
        assert!(digest.line().contains("A 300/unlimited (0 queued)"), "{}", digest.line());
        assert_eq!(serde_json::to_value(&digest).unwrap()["providers"][0]["max"], "unlimited");
        // Out of capacity, it cools down: the next job overflows past it.
        s.capacity_exhausted(&id(1));
        assert_eq!(on(&s.ask(ask("cool", &[1, 2])).try_take().expect("past A")), ('B', PlacementReason::Overflow));
        let mut pinned_a = s.ask(pinned("pin", 1));
        assert!(pinned_a.try_take().is_none());
        assert!(s.waiting_on(pinned_a.ticket()).contains("A is out of capacity"), "{}", s.waiting_on(pinned_a.ticket()));
        drop(pinned_a);
        // Failures in a row still open its breaker: failover past it.
        for _ in 0..3 {
            s.failed(&id(1));
        }
        assert!(notices.try_recv().expect("breaker said").text.starts_with("A failed 3 sandbox jobs in a row."));
        assert_eq!(on(&s.ask(ask("broken", &[1, 2])).try_take().unwrap()).0, 'B');
        assert_eq!(s.status()["providers"][0]["skipped_after_failures"], true);
        held.clear();
        // A number again holds again.
        let mut w2 = workspace(Some(2), &[limits(1, OverflowPolicy::Never), limits(8, OverflowPolicy::Never)]);
        w2.rev = pill_proto::Revision(3);
        let (s2, _) = scheduler(&w2);
        let one = s2.ask(ask("n1", &[1])).try_take().expect("room");
        assert!(s2.ask(ask("n2", &[1])).try_take().is_none(), "A runs 1");
        assert_eq!(s2.status()["providers"][0]["unlimited"], false);
        drop(one);
    }

    /// A provider that takes no heavy jobs adds nothing to the workspace's
    /// default, unlimited or not: an unset cap stays finite (the heavy-job
    /// providers' sum, 16 at least) and says so. It holds the jobs on those
    /// providers alone, so none pinned to the unlimited one; set, it holds
    /// them too.
    #[tokio::test]
    async fn a_provider_that_takes_no_heavy_jobs_set_unlimited_leaves_an_unset_cap_finite() {
        let unlimited = ProviderJobLimits { max_jobs: Some(JobCap::Unlimited), ..Default::default() };
        let mut w = workspace(None, &[limits(8, OverflowPolicy::AfterWait), unlimited]);
        w.sandbox_providers[1].use_for_heavy_jobs = false;
        let (s, _) = Scheduler::new_with_override(None, fast(), None);
        s.configure(Some(&w));
        let st = s.status();
        assert_eq!((&st["max"], &st["unlimited"], &st["max_set"], &st["hub_max"], &st["providers_max"]), (&json!(16), &json!(false), &json!(false), &json!(16), &json!(8)), "{st}");
        assert_eq!((&st["providers"][1]["max"], &st["providers"][1]["unlimited"]), (&json!("unlimited"), &json!(true)), "{st}");
        // Past the workspace's default of 16: B has no cap, and that one is A's.
        let held: Vec<Grant> = (0..20).map(|n| s.ask(pinned(&format!("p{n}"), 2)).try_take().expect("no cap of its own")).collect();
        assert!(held.iter().all(|g| on(g) == ('B', PlacementReason::Pinned)));
        assert_eq!(s.status()["cap_blocked"], 0);
        // Set to the same 16, it holds every job.
        w.sandbox_jobs.at_once = Some(JobCap::Count(16));
        w.rev = pill_proto::Revision(2);
        s.configure(Some(&w));
        let mut next = s.ask(pinned("p20", 2));
        assert!(next.try_take().is_none(), "the workspace's own cap holds");
        assert_eq!(s.status()["cap_blocked"], 1);
        assert!(s.waiting_on(next.ticket()).contains("16 sandbox jobs run at once"), "{}", s.waiting_on(next.ticket()));
        drop(held);
    }

    /// The default cap is the heavy-job providers' own: with them full, a
    /// job on an idle provider that takes no heavy jobs starts (named, or
    /// overflowing onto it from a list), and jobs there never keep a
    /// heavy-job provider's slots. Each still holds its own `max_jobs`, and
    /// a job waiting on one is said to wait on that. (A's jobs are urgent
    /// ones, which its last two slots are kept for.)
    #[tokio::test]
    async fn an_unset_cap_never_holds_a_job_on_a_provider_that_takes_no_heavy_jobs() {
        let mut w = workspace(None, &[limits(16, OverflowPolicy::Never), limits(3, OverflowPolicy::WhenFull)]);
        w.sandbox_providers[1].use_for_heavy_jobs = false;
        let new = || {
            let (s, _) = Scheduler::new_with_override(None, fast(), None);
            s.configure(Some(&w));
            s
        };
        let s = new();
        assert_eq!(s.status()["max"], 16);
        let mut on_a: Vec<Grant> = (0..16).map(|n| s.ask(high(ask(&format!("a{n}"), &[1]))).try_take().expect("A runs 16")).collect();
        let _named: Vec<Grant> = (0..2).map(|n| s.ask(pinned(&format!("b{n}"), 2)).try_take().expect("B is idle")).collect();
        let listed = s.ask(ask("listed", &[1, 2])).try_take().expect("B takes the overflow");
        assert_eq!(on(&listed), ('B', PlacementReason::Overflow));
        // Both full: each job waits on its own provider, B's never on the workspace.
        let mut next_a = s.ask(high(ask("next-a", &[1])));
        let mut next_b = s.ask(pinned("next-b", 2));
        assert!(next_a.try_take().is_none() && next_b.try_take().is_none());
        assert!(s.waiting_on(next_b.ticket()).starts_with("B runs 3 jobs at once"), "{}", s.waiting_on(next_b.ticket()));
        let st = s.status();
        assert_eq!((&st["cap_blocked"], &st["providers"][0]["queued"], &st["providers"][1]["queued"]), (&json!(0), &json!(1), &json!(1)), "{st}");
        // A slot freed on A goes to A's job, B's three running beside.
        on_a.pop();
        assert_eq!(on(&next_a.try_take().expect("A has a slot")), ('A', PlacementReason::Primary));
        assert!(next_b.try_take().is_none(), "B is still full");

        // The other way: B's jobs first leave A all of its 16.
        let s = new();
        let _b: Vec<Grant> = (0..3).map(|n| s.ask(pinned(&format!("b{n}"), 2)).try_take().expect("B runs 3")).collect();
        let _a: Vec<Grant> = (0..16).map(|n| s.ask(high(ask(&format!("a{n}"), &[1]))).try_take().expect("A runs all 16")).collect();
    }

    /// A cap that was set, by the member, the hub's own environment or the
    /// limit on sandboxes, holds every job, on whichever provider.
    #[tokio::test]
    async fn a_cap_that_was_set_holds_jobs_on_every_provider() {
        let of = |jobs: Option<u32>, sandboxes: Option<u32>| {
            let mut w = workspace(jobs, &[limits(16, OverflowPolicy::Never), limits(3, OverflowPolicy::Never)]);
            w.sandbox_providers[1].use_for_heavy_jobs = false;
            w.sandbox_jobs.sandboxes_at_once = sandboxes.map(JobCap::Count);
            w
        };
        for (what, hub, w) in [("the member's", None, of(Some(2), None)), ("the hub's", Some(2), of(None, None)), ("the sandboxes'", None, of(None, Some(2)))] {
            let (s, _) = Scheduler::new_with_override(hub, fast(), None);
            s.configure(Some(&w));
            let _a: Vec<Grant> = (0..2).map(|n| s.ask(ask(&format!("a{n}"), &[1])).try_take().expect("room for 2")).collect();
            let mut held = s.ask(pinned("b", 2));
            assert!(held.try_take().is_none(), "{what} holds it");
            assert_eq!(s.status()["cap_blocked"], 1, "{what}");
            assert!(s.waiting_on(held.ticket()).starts_with("2 sandbox jobs run at once"), "{what}: {}", s.waiting_on(held.ticket()));
        }
    }

    /// A workspace set unlimited holds no job on a cap of its own, while each
    /// provider's number still holds (boat.dev at 50): past A's 50 a job
    /// overflows onto B, past B's 8 it waits on A's cap (never the
    /// workspace's), and a slot freed on A takes it. Settings and the digest
    /// say the workspace is unlimited and each provider its own number. (A's
    /// jobs are urgent ones, which its last two slots are kept for.)
    #[tokio::test]
    async fn an_unlimited_workspace_still_holds_each_providers_own_cap() {
        let mut w = workspace(None, &[limits(50, OverflowPolicy::Never), limits(8, OverflowPolicy::WhenFull)]);
        w.sandbox_jobs.at_once = Some(JobCap::Unlimited);
        let (s, _) = Scheduler::new_with_override(None, steady(), None);
        s.configure(Some(&w));
        let st = s.status();
        assert_eq!((&st["max"], &st["unlimited"], &st["max_set"]), (&json!("unlimited"), &json!(true), &json!(true)), "{st}");
        assert_eq!((&st["providers"][0]["max"], &st["providers"][0]["unlimited"], &st["providers"][1]["max"]), (&json!(50), &json!(false), &json!(8)), "{st}");
        let mut on_a: Vec<Grant> = (0..50).map(|n| s.ask(high(ask(&format!("a{n}"), &[1, 2]))).try_take().expect("A runs 50")).collect();
        assert!(on_a.iter().all(|g| on(g) == ('A', PlacementReason::Primary)));
        let on_b: Vec<Grant> = (0..8).map(|n| s.ask(ask(&format!("b{n}"), &[1, 2])).try_take().expect("B takes the overflow")).collect();
        assert!(on_b.iter().all(|g| on(g) == ('B', PlacementReason::Overflow)));
        // Both full: it waits on A's own cap, and no job is said held by the workspace's.
        let mut next = s.ask(high(ask("next", &[1, 2])));
        assert!(next.try_take().is_none(), "A and B are full");
        assert!(s.waiting_on(next.ticket()).contains("A runs 50 jobs at once"), "{}", s.waiting_on(next.ticket()));
        let st = s.status();
        assert_eq!((&st["running"], &st["cap_blocked"]), (&json!(58), &json!(0)), "{st}");
        let line = s.digest_summary().line();
        assert!(line.starts_with("Sandbox queue: total 58/unlimited (1 queued, longest wait"), "{line}");
        assert!(!line.contains("held by workspace cap"), "{line}");
        assert!(line.contains("A 50/50") && line.contains("B 8/8"), "{line}");
        // A slot freed on A takes it.
        drop(on_a.pop());
        let freed = tokio::time::timeout(Duration::from_secs(5), next.granted()).await.expect("placed once A has room").expect("granted");
        assert_eq!(on(&freed), ('A', PlacementReason::Primary));
        drop((on_a, on_b, freed));
    }

    /// Under a tight workspace cap, a slot freed goes to a job on its first
    /// provider before an older job that would overflow onto the next; the
    /// overflow starts once a slot is free with no such job left.
    #[tokio::test]
    async fn under_a_tight_cap_a_primary_job_wins_a_slot_over_an_overflow() {
        let w = workspace(Some(2), &[limits(2, OverflowPolicy::AfterWait), limits(4, OverflowPolicy::WhenFull)]);
        let (s, _) = scheduler(&w);
        let on_a = s.ask(ask("r1", &[1])).try_take().expect("room on A");
        let on_b = s.ask(pinned("r2", 2)).try_take().expect("room on B");
        // Older, and A turned it away for capacity: it would overflow onto B.
        let turned = Ask { out: HashMap::from([(id(1), Out::Full(Instant::now() + Duration::from_secs(60)))]), ..waited(ask("p1", &[1, 2]), 5) };
        let mut overflow = s.ask(turned);
        let mut primary = s.ask(ask("p2", &[1, 2]));
        assert!(overflow.try_take().is_none() && primary.try_take().is_none(), "2 at once");
        assert_eq!(s.ahead(overflow.ticket()), 0, "the overflow is first in the fair order");
        assert_eq!(s.status()["cap_blocked"], 2, "{}", s.status());
        drop(on_b);
        let started = primary.try_take().expect("the freed slot goes to the job on its first provider");
        assert_eq!(on(&started), ('A', PlacementReason::Primary));
        assert!(overflow.try_take().is_none(), "no slot left for the overflow");
        drop(on_a);
        assert_eq!(on(&overflow.try_take().expect("a free slot and no primary job waiting")), ('B', PlacementReason::Overflow));
    }

    /// Pinned, failover and primary jobs still take turns in the fair order
    /// under a tight cap: none starves the others.
    #[tokio::test]
    async fn under_a_tight_cap_pinned_failover_and_primary_take_fair_turns() {
        let w = workspace(Some(1), &[limits(8, OverflowPolicy::AfterWait), limits(8, OverflowPolicy::Never)]);
        let (s, _) = scheduler(&w);
        let mut running = s.ask(ask("r", &[1])).try_take().unwrap();
        let mut failover = s.ask(waited(Ask { out: HashMap::from([(id(1), Out::Failed)]), ..ask("f", &[1, 2]) }, 30));
        let mut pin = s.ask(waited(pinned("p", 2), 20));
        let mut primary = s.ask(waited(ask("q", &[1, 2]), 10));
        let mut order = Vec::new();
        for _ in 0..3 {
            drop(running);
            running = if let Some(g) = failover.try_take() {
                order.push(on(&g));
                g
            } else if let Some(g) = pin.try_take() {
                order.push(on(&g));
                g
            } else if let Some(g) = primary.try_take() {
                order.push(on(&g));
                g
            } else {
                panic!("none started: {order:?}");
            };
        }
        assert_eq!(order, [('B', PlacementReason::Failover), ('B', PlacementReason::Pinned), ('A', PlacementReason::Primary)]);
    }

    /// A job a provider has room for now, held back only by the workspace's
    /// cap, is counted on that provider and as held by the cap; one still
    /// waiting for its first provider is counted there. Raised, the cap
    /// lets it start at once.
    #[tokio::test]
    async fn a_job_held_only_by_the_workspace_cap_is_counted_where_it_would_run() {
        let mut w = workspace(Some(2), &[limits(1, OverflowPolicy::AfterWait), ProviderJobLimits { overflow_wait_s: Some(90), ..limits(4, OverflowPolicy::AfterWait) }]);
        let (s, _) = scheduler(&w);
        let _a = s.ask(ask("a", &[1])).try_take().unwrap();
        let _b = s.ask(pinned("b", 2)).try_take().unwrap();
        let mut fresh = s.ask(ask("c", &[1, 2]));
        assert!(fresh.try_take().is_none());
        let st = s.status();
        assert_eq!((&st["cap_blocked"], &st["providers"][0]["queued"], &st["providers"][1]["queued"]), (&json!(0), &json!(1), &json!(0)), "fresh: it waits on A, {st}");
        assert_eq!(s.digest_summary().cap_blocked, 0);
        assert!(!s.digest_summary().line().contains("held by workspace cap"));
        let mut old = s.ask(waited(ask("d", &[1, 2]), 91));
        assert!(old.try_take().is_none(), "2 at once");
        let st = s.status();
        assert_eq!((&st["cap_blocked"], &st["providers"][0]["queued"], &st["providers"][1]["queued"]), (&json!(1), &json!(1), &json!(1)), "past its wait: B would take it, {st}");
        let digest = s.digest_summary();
        assert_eq!((digest.cap_blocked, digest.providers[1].queued), (1, 1));
        assert!(digest.line().starts_with("Sandbox queue: total 2/2 (2 queued, 1 held by workspace cap, longest wait 9"), "{}", digest.line());
        w.sandbox_jobs.at_once = Some(JobCap::Count(3));
        s.configure(Some(&w));
        assert_eq!(on(&old.try_take().expect("the cap rose")), ('B', PlacementReason::Overflow));
        assert!(fresh.try_take().is_none(), "fresh: still waits for A");
        assert_eq!(s.status()["cap_blocked"], 0);
        assert_eq!(s.digest_summary().cap_blocked, 0);
    }

    /// A, 1 of 2 running, and B (after 90s), 1 of 4, under 2 at once.
    fn tight_a_and_b() -> (Workspace, Arc<Scheduler>, Vec<Grant>) {
        let w = workspace(Some(2), &[limits(2, OverflowPolicy::AfterWait), ProviderJobLimits { overflow_wait_s: Some(90), ..limits(4, OverflowPolicy::AfterWait) }]);
        let (s, _) = scheduler(&w);
        let a = s.ask(pinned("ra", 1)).try_take().unwrap();
        let b = s.ask(pinned("rb", 2)).try_take().unwrap();
        (w, s, vec![a, b])
    }

    /// Held by the cap counts only the jobs that would start if it were
    /// lifted: three fresh jobs aiming at A's one free slot are one held by
    /// the cap and two waiting for A, not three held.
    #[tokio::test]
    async fn only_the_jobs_a_lifted_cap_would_start_are_held_by_it() {
        let (mut w, s, _running) = tight_a_and_b();
        let mut jobs: Vec<Waiting> = (0..3).map(|n| s.ask(ask(&format!("p{n}"), &[1, 2]))).collect();
        assert!(jobs.iter_mut().all(|j| j.try_take().is_none()), "2 at once");
        let st = s.status();
        assert_eq!(st["cap_blocked"], 1, "{st}");
        assert_eq!((&st["providers"][0]["queued"], &st["providers"][0]["cap_blocked"]), (&json!(3), &json!(1)), "{st}");
        assert_eq!((&st["providers"][1]["queued"], &st["providers"][1]["cap_blocked"]), (&json!(0), &json!(0)), "{st}");
        let digest = s.digest_summary();
        assert_eq!(digest.cap_blocked, 1);
        assert!(digest.line().contains("(3 queued, 1 held by workspace cap,"), "{}", digest.line());
        w.sandbox_jobs.at_once = Some(JobCap::Count(5));
        s.configure(Some(&w));
        let started: Vec<Grant> = jobs.iter_mut().filter_map(Waiting::try_take).collect();
        assert_eq!(started.iter().map(on).collect::<Vec<_>>(), [('A', PlacementReason::Primary)], "the cap rose: one starts, as said");
        let st = s.status();
        assert_eq!((&st["queued"], &st["cap_blocked"]), (&json!(2), &json!(0)), "{st}");
    }

    /// Past their wait, jobs held by the cap are counted on the provider
    /// each would start on, A's free slot first and then B's; one neither
    /// has room for waits on A, not held by the cap.
    #[tokio::test]
    async fn jobs_held_by_the_cap_fill_each_providers_free_slots_in_turn() {
        let (_w, s, _running) = tight_a_and_b();
        let mut jobs: Vec<Waiting> = (0..3).map(|n| s.ask(waited(ask(&format!("p{n}"), &[1, 2]), 100 - n))).collect();
        assert!(jobs.iter_mut().all(|j| j.try_take().is_none()), "2 at once");
        let st = s.status();
        assert_eq!(st["cap_blocked"], 3, "{st}");
        assert_eq!((&st["providers"][0]["queued"], &st["providers"][0]["cap_blocked"]), (&json!(1), &json!(1)), "{st}");
        assert_eq!((&st["providers"][1]["queued"], &st["providers"][1]["cap_blocked"]), (&json!(2), &json!(2)), "{st}");

        let (_w, s, _running) = tight_a_and_b();
        let mut jobs: Vec<Waiting> = (0..5).map(|n| s.ask(waited(ask(&format!("p{n}"), &[1, 2]), 100 - n))).collect();
        assert!(jobs.iter_mut().all(|j| j.try_take().is_none()), "2 at once");
        let st = s.status();
        assert_eq!(st["cap_blocked"], 4, "B has 3 free slots and A 1: {st}");
        assert_eq!((&st["providers"][0]["queued"], &st["providers"][0]["cap_blocked"]), (&json!(2), &json!(1)), "the fifth waits on A: {st}");
        assert_eq!((&st["providers"][1]["queued"], &st["providers"][1]["cap_blocked"]), (&json!(3), &json!(3)), "{st}");
        assert_eq!(s.digest_summary().cap_blocked, 4);
    }

    /// The overflow pass leaves out the jobs the first pass started: a
    /// project given a slot there is not counted twice, so the last slot
    /// goes to the project running fewer, not to one already running more.
    #[tokio::test]
    async fn the_overflow_pass_never_counts_a_job_the_first_pass_started_twice() {
        let mut w = workspace(Some(2), &[limits(1, OverflowPolicy::WhenFull), limits(8, OverflowPolicy::WhenFull)]);
        let (s, _) = scheduler(&w);
        let _h1 = s.ask(pinned("H", 2)).try_take().unwrap();
        let _h2 = s.ask(pinned("H", 2)).try_take().unwrap();
        let mut g1 = s.ask(waited(ask("G", &[1, 2]), 30));
        let mut k1 = s.ask(waited(ask("H", &[1, 2]), 20));
        let mut g2 = s.ask(waited(ask("G", &[1, 2]), 10));
        assert!(g1.try_take().is_none() && k1.try_take().is_none() && g2.try_take().is_none(), "2 at once");
        w.sandbox_jobs.at_once = Some(JobCap::Count(4));
        w.rev = pill_proto::Revision(2);
        s.configure(Some(&w));
        // Each grant is held: a grant dropped lets its slot go to the next job.
        let first = g1.try_take().expect("A's slot, first pass");
        assert_eq!(on(&first), ('A', PlacementReason::Primary));
        let last = g2.try_take().expect("the last slot: G runs 1, H runs 2");
        assert_eq!(on(&last), ('B', PlacementReason::Overflow));
        assert!(k1.try_take().is_none(), "H already runs 2");
    }

    /// With room under the workspace's cap, a job on its first provider
    /// still wins that provider's one free slot over an older job that
    /// would overflow onto it in the same pump.
    #[tokio::test]
    async fn a_primary_job_wins_a_providers_free_slot_over_an_overflow_under_a_loose_cap() {
        let w = workspace(Some(10), &[limits(1, OverflowPolicy::WhenFull), limits(2, OverflowPolicy::WhenFull)]);
        let (s, _) = scheduler(&w);
        let _a = s.ask(pinned("ra", 1)).try_take().unwrap();
        let b1 = s.ask(pinned("rb1", 2)).try_take().unwrap();
        let _b2 = s.ask(pinned("rb2", 2)).try_take().unwrap();
        let mut overflow = s.ask(waited(ask("o", &[1, 2]), 30));
        let mut primary = s.ask(ask("p", &[2, 1]));
        assert!(overflow.try_take().is_none() && primary.try_take().is_none(), "A and B are full");
        assert_eq!(s.ahead(overflow.ticket()), 0, "the overflow is first in the fair order");
        drop(b1);
        let started = primary.try_take().expect("B's slot goes to the job whose first provider it is");
        assert_eq!(on(&started), ('B', PlacementReason::Primary));
        assert!(overflow.try_take().is_none(), "no slot left on B");
    }

    /// Many saves at once never tear the minutes kept, nor leave a file
    /// of their own behind.
    #[tokio::test]
    async fn saves_at_once_never_tear_the_minutes_kept() {
        let dir = std::env::temp_dir().join(format!("pill-placement-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("sandbox-minutes.json");
        let (s, _) = Scheduler::new(16, fast(), Some(file.clone()));
        std::thread::scope(|scope| {
            for t in 0..8 {
                let s = &s;
                scope.spawn(move || {
                    for n in 0..40 {
                        {
                            let mut st = s.state();
                            st.used.day_s.insert(format!("p{t}"), f64::from(n));
                            st.dirty = true;
                        }
                        s.save();
                    }
                });
            }
        });
        let kept: Used = serde_json::from_slice(&std::fs::read(&file).unwrap()).expect("whole");
        assert_eq!(kept.day_s.len(), 8);
        assert!(kept.day_s.values().all(|v| *v == 39.0), "{:?}", kept.day_s);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no file left behind");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A dry run says where a job would go now, queueing nothing: room on
    /// its provider (the workspace's cap left out), a wait, or never, and
    /// why. Whoever watches is told when a provider is given, let go or
    /// out of capacity, and when a cooldown ends is said for the job.
    #[tokio::test]
    async fn a_dry_run_says_where_a_job_would_go_and_wakes_whoever_watches() {
        let spent_b = ProviderJobLimits { daily_minutes: Some(1), ..limits(2, OverflowPolicy::WhenFull) };
        let w = workspace(Some(1), &[limits(1, OverflowPolicy::Never), spent_b]);
        let (s, _notices) = scheduler_paced(&w, steady());
        assert_eq!(s.provider_count(), 2);
        let mut changes = s.changes();
        assert_eq!(s.probe(&pinned("g", 1)), Probe::Now(id(1)));
        assert_eq!(s.digest_summary().queued, 0, "a dry run queues nothing");
        let mut held = s.ask(pinned("g", 1));
        let grant = held.try_take().expect("A has room");
        assert!(changes.has_changed().unwrap(), "a provider given is told");
        changes.mark_unchanged();
        // A is full; B still has room, though the workspace's cap of one is
        // reached: that cap holds every job alike and is left out.
        assert_eq!(s.probe(&pinned("g", 1)), Probe::Wait);
        assert_eq!(s.probe(&pinned("g", 2)), Probe::Now(id(2)));
        assert_eq!(s.next_wake_for(&pinned("g", 1)), None, "nothing is due on its own");
        drop(grant);
        assert!(changes.has_changed().unwrap(), "a provider let go is told");
        changes.mark_unchanged();
        assert_eq!(s.probe(&pinned("g", 1)), Probe::Now(id(1)));
        // Out of capacity: told, and when it may take jobs again is due.
        let until = s.capacity_exhausted(&id(1));
        assert!(changes.has_changed().unwrap(), "a provider out of capacity is told");
        assert_eq!(s.probe(&pinned("g", 1)), Probe::Wait);
        assert_eq!(s.next_wake_for(&pinned("g", 1)), Some(until));
        assert_eq!(s.next_wake_for(&pinned("g", 2)), None);
        // The provider ahead failed it and the one left spent its minutes:
        // never, and why.
        s.count_minutes(&id(2), 5.0);
        let failed_a = Ask { out: HashMap::from([(id(1), Out::Failed)]), ..ask("g", &[1, 2]) };
        assert_eq!(s.probe(&failed_a), Probe::Never("the providers ahead failed and B used its daily sandbox job minutes".into()));
        assert_eq!(s.digest_summary().queued, 0);
    }

    /// A dry run counts the jobs already on their way to a provider as
    /// running there, takes a wait for overflow as not yet over, and every
    /// provider is counted, taking heavy jobs or not; a pinned job is never woken for a
    /// breaker it looks past.
    #[tokio::test]
    async fn a_dry_run_counts_jobs_on_their_way_and_never_a_wait_for_overflow() {
        let after = ProviderJobLimits { overflow_wait_s: Some(1), ..limits(4, OverflowPolicy::AfterWait) };
        let mut w = workspace(None, &[limits(2, OverflowPolicy::Never), after, limits(1, OverflowPolicy::Never)]);
        w.sandbox_providers[2].use_for_heavy_jobs = false;
        let (s, _notices) = scheduler_paced(&w, steady());
        assert_eq!(s.provider_count(), 3, "one taking no heavy jobs too");
        let extra = |n: usize| HashMap::from([(id(1), n)]);
        assert_eq!(s.probe_with_extra(&pinned("g", 1), &extra(1)), Probe::Now(id(1)));
        assert_eq!(s.probe_with_extra(&pinned("g", 1), &extra(2)), Probe::Wait, "two on their way fill it");
        // A full (by jobs on their way), B overflows only after a wait:
        // never in a dry run, however long the job waited, and never due.
        let long = waited(ask("g", &[1, 2]), 60);
        assert_eq!(s.probe_with_extra(&long, &extra(2)), Probe::Wait);
        assert_eq!(s.next_wake_for(&long), None);
        // A pinned job looks past a breaker: never woken for it.
        for _ in 0..3 {
            s.failed(&id(1));
        }
        assert!(s.breaker_open(&id(1)));
        assert_eq!(s.next_wake_for(&pinned("g", 1)), None);
        assert!(s.next_wake_for(&ask("g", &[1])).is_some(), "an unpinned one is");
    }

    /// The providers a waiting job takes the next slot of: those its order,
    /// its overflow and what failed it let it reach, never one closed to
    /// it, nor one with room for it that only the workspace's cap keeps
    /// from it.
    #[tokio::test]
    async fn queued_providers_are_those_a_waiting_job_takes_the_next_slot_of() {
        let set = |ids: &[u8]| ids.iter().map(|n| id(*n)).collect::<HashSet<_>>();
        let (s, _notices) = scheduler(&workspace(Some(9), &[limits(1, OverflowPolicy::Never), limits(1, OverflowPolicy::Never), limits(1, OverflowPolicy::WhenFull)]));
        let may_take = |a: Ask| Scheduler::reach(&s.state(), &a, Instant::now());
        assert_eq!(may_take(pinned("g", 2)), vec![id(2)]);
        assert_eq!(may_take(ask("g", &[1, 2, 3])), vec![id(1), id(3)], "B takes no overflow");
        assert_eq!(may_take(Ask { overflow: false, ..ask("g", &[1, 2, 3]) }), vec![id(1)], "nor does the job go past A");
        assert_eq!(may_take(Ask { out: HashMap::from([(id(1), Out::Failed)]), ..ask("g", &[1, 2, 3]) }), vec![id(2), id(3)], "A failed it: B is its first now");
        assert_eq!(may_take(Ask { out: HashMap::from([(id(1), Out::Full(Instant::now() + Duration::from_secs(9)))]), ..ask("g", &[1, 2]) }), vec![id(1)], "A was only full: it waits for it");
        let _a = s.ask(pinned("g", 1)).try_take().expect("A has room");
        assert_eq!(s.queued_providers(), set(&[]), "one running waits for nothing");
        let waiting = s.ask(ask("g", &[1, 2]));
        assert_eq!(s.queued_providers(), set(&[1]));
        drop(waiting);
        assert_eq!(s.queued_providers(), set(&[]), "it left the line");
        // Held by the workspace's cap alone, B has room for it: B's slot is
        // not what it waits for.
        let (s, _notices) = scheduler(&workspace(Some(1), &[limits(1, OverflowPolicy::Never), limits(1, OverflowPolicy::WhenFull)]));
        let _a = s.ask(pinned("g", 1)).try_take().expect("A has room");
        let _capped = s.ask(ask("g", &[1, 2]));
        assert_eq!(s.queued_providers(), set(&[1]));
    }

    /// A job waiting for its kept sandbox waits for none of its provider's
    /// slots: it counts for no provider, nobody is told of it, and it never
    /// hides the first that does wait for one.
    #[tokio::test]
    async fn a_waiting_followup_counts_for_no_provider() {
        let pace = Pace { followup_at_once: 1, ..fast() };
        let (s, _notices) = scheduler_paced(&workspace(None, &[limits(1, OverflowPolicy::Never)]), pace);
        let _slot = s.ask(pinned("g", 1)).try_take().expect("A has room");
        let _runs = s.ask(followup("g", 1, "bx_1")).try_take().expect("its sandbox has room");
        let mut changes = s.changes();
        changes.mark_unchanged();
        let mut waits = s.ask(followup("g", 1, "bx_1"));
        assert!(waits.try_take().is_none(), "its sandbox is full");
        assert!(s.queued_providers().is_empty());
        assert!(!changes.has_changed().unwrap(), "nobody is told");
        let _fresh = s.ask(pinned("g", 1));
        assert_eq!(s.queued_providers(), HashSet::from([id(1)]));
        assert!(changes.has_changed().unwrap(), "the first after A's slot");
    }

    /// A job joining the line is told to whoever watches only when it waits
    /// for a provider none before it does: a burst after one full provider
    /// wakes them once. A pinned job that had its upload turn counts for
    /// none and is never told; one that sends no folder is.
    #[tokio::test]
    async fn a_job_joining_the_line_is_told_only_when_it_waits_for_a_provider_none_did() {
        let (s, _notices) = scheduler(&workspace(Some(9), &[limits(1, OverflowPolicy::Never), limits(1, OverflowPolicy::WhenFull)]));
        let _a = s.ask(pinned("g", 1)).try_take().expect("A has room");
        let _b = s.ask(pinned("g", 2)).try_take().expect("B has room");
        let mut changes = s.changes();
        let mut joins = |a: Ask| {
            changes.mark_unchanged();
            let waiting = s.ask(a);
            (changes.has_changed().unwrap(), waiting)
        };
        let spooled = |n: u8| Ask { spooled: true, ..pinned("g", n) };
        let (told, _packed) = joins(spooled(1));
        assert!(!told, "pinned, its folder packed already");
        assert!(s.queued_providers().is_empty());
        let (told, first) = joins(ask("g", &[1]));
        assert!(told, "the first after A");
        let (told, second) = joins(ask("h", &[1]));
        assert!(!told, "A is waited for already");
        let (told, _packed_too) = joins(spooled(1));
        assert!(!told);
        let (told, both) = joins(Ask { spooled: true, ..ask("g", &[1, 2]) });
        assert!(told, "the first after B, by overflow; an unpinned one counts, packed or not");
        assert_eq!(s.queued_providers(), HashSet::from([id(1), id(2)]));
        let (told, bare) = joins(pinned("g", 2));
        assert!(!told, "B is waited for already");
        drop((first, second, both, bare));
        assert!(s.queued_providers().is_empty(), "only those pinned that packed are left");
        let (told, _again) = joins(pinned("g", 1));
        assert!(told, "one sending no folder, the first after A again");
    }

    /// The digest's line says the hub's upload spool turns only while jobs
    /// pack or wait for one: otherwise it is as it always was.
    #[test]
    fn the_digest_line_says_spool_turns_only_while_some_are_used() {
        let quiet = QueueDigest { running: 1, max: 4, queued: 2, longest_wait_s: 7, ..QueueDigest::default() };
        assert_eq!(quiet.line(), "Sandbox queue: total 1/4 (2 queued, longest wait 7s)");
        let packing = QueueDigest { spool_packing: 3, ..quiet.clone() };
        assert_eq!(packing.line(), "Sandbox queue: total 1/4 (2 queued, longest wait 7s) · spool 3 packing, 0 queued");
        let waiting = QueueDigest { spool_packing: 2, spool_waiting: 5, spool_longest_wait_s: 12, ..quiet.clone() };
        assert_eq!(waiting.line(), "Sandbox queue: total 1/4 (2 queued, longest wait 7s) · spool 2 packing, 5 queued, longest 12s");
        // A provider's jobs pinned to it waiting for room are said in its
        // own segment, only while some are.
        let provider = |spool_waiting: usize| ProviderQueue { id: id(1), name: "A".into(), running: 1, max: 1, queued: 0, longest_wait_s: 0, cooling_s: None, skipped_after_failures: false, over_budget: false, pinned_queued: 0, spool_waiting, thread_vms: 0, threads_sleeping: 0, pinned_only: false, pinned_remaining_s: None, paused: false, paused_s: None };
        let quiet_a = QueueDigest { providers: vec![provider(0)], ..quiet.clone() };
        assert_eq!(quiet_a.line(), "Sandbox queue: total 1/4 (2 queued, longest wait 7s) — A 1/1 (0 queued)");
        let held_a = QueueDigest { providers: vec![provider(3)], ..quiet.clone() };
        assert_eq!(held_a.line(), "Sandbox queue: total 1/4 (2 queued, longest wait 7s) — A 1/1 (0 queued, 3 spool-queued)");
        assert_eq!(serde_json::to_value(&held_a).unwrap()["providers"][0]["spool_waiting"], 3);
        // Its longest wait stays with its queued: the spool-queued come after.
        let queued_a = QueueDigest { providers: vec![ProviderQueue { queued: 2, longest_wait_s: 9, ..provider(3) }], ..quiet.clone() };
        assert_eq!(queued_a.line(), "Sandbox queue: total 1/4 (2 queued, longest wait 7s) — A 1/1 (2 queued, longest wait 9s, 3 spool-queued)");
        let json = serde_json::to_value(&waiting).unwrap();
        assert_eq!((json["spool_waiting"].as_u64(), json["spool_packing"].as_u64(), json["spool_longest_wait_s"].as_u64()), (Some(5), Some(2), Some(12)));
    }

    /// Short of room, the line names only the providers with something
    /// waiting or in trouble and counts the rest; what it says in all, and
    /// of each it names, is as the whole line says it.
    #[test]
    fn the_tight_line_names_only_providers_that_are_not_quiet() {
        let provider = |n: u8, name: &str| ProviderQueue { id: id(n), name: name.into(), running: 3, max: 12, queued: 0, longest_wait_s: 0, cooling_s: None, skipped_after_failures: false, over_budget: false, pinned_queued: 0, spool_waiting: 0, thread_vms: 4, threads_sleeping: 9, pinned_only: false, pinned_remaining_s: None, paused: false, paused_s: None };
        let queue = |providers: Vec<ProviderQueue>| QueueDigest { running: 9, max: 50, thread_vms: 12, threads_sleeping: 27, providers, ..QueueDigest::default() };
        let quiet = queue(vec![provider(1, "A"), provider(2, "B"), provider(3, "C")]);
        assert_eq!(quiet.tight_line(), "Sandbox queue: total 9/50 (0 queued, longest wait 0s) · thread VMs 12 live, 27 asleep — 3 quiet");
        assert!(quiet.line().contains("A 3/12") && quiet.line().contains("C 3/12") && !quiet.line().contains("quiet"), "{}", quiet.line());
        let one = queue(vec![provider(1, "A"), ProviderQueue { queued: 2, longest_wait_s: 9, ..provider(2, "B") }, provider(3, "C")]);
        assert_eq!(one.tight_line(), "Sandbox queue: total 9/50 (0 queued, longest wait 0s) · thread VMs 12 live, 27 asleep — +2 quiet, B 3/12 (2 queued, longest wait 9s) · thread VMs 4 live, 9 asleep");
        let troubled = queue(vec![ProviderQueue { cooling_s: Some(30), ..provider(1, "A") }]);
        assert_eq!(troubled.tight_line(), troubled.line(), "none quiet: the same line");
        assert_eq!(queue(Vec::new()).tight_line(), queue(Vec::new()).line());
    }

    /// With many providers waiting or cooling the line is longer than a
    /// digest says of it: how many are quiet is said before them, so it is
    /// never what the cut takes.
    #[test]
    fn the_quiet_count_outlives_the_cut_of_a_long_line() {
        let provider = |n: u8| ProviderQueue { id: id(n), name: format!("Home Sandbox Heavy {n}"), running: 3, max: 12, queued: 0, longest_wait_s: 0, cooling_s: None, skipped_after_failures: false, over_budget: false, pinned_queued: 0, spool_waiting: 0, thread_vms: 4, threads_sleeping: 9, pinned_only: false, pinned_remaining_s: None, paused: false, paused_s: None };
        for busy in [8u8, 12] {
            let waiting = (1..=busy).map(|n| match n % 2 {
                0 => ProviderQueue { cooling_s: Some(30), ..provider(n) },
                _ => ProviderQueue { queued: 2, longest_wait_s: 90, ..provider(n) },
            });
            let providers: Vec<ProviderQueue> = waiting.chain((1..=3).map(|n| provider(busy + n))).collect();
            let queue = QueueDigest { running: 33, max: 50, queued: 8, longest_wait_s: 90, thread_vms: 44, threads_sleeping: 99, providers, ..QueueDigest::default() };
            let line = queue.tight_line();
            assert!(line.chars().count() > 600, "the premise: past what a digest says of it: {} characters", line.chars().count());
            assert_eq!(line.matches("quiet").count(), 1, "{line}");
            let digest = pill_record::render_within(&pill_record::CheckInDigest::default(), &[line.as_str()], pill_record::DIGEST_MOST_BYTES);
            let said = digest.lines().last().unwrap();
            assert!(said.starts_with("  Sandbox queue: total 33/50 ") && said.ends_with('…'), "the premise: cut: {said}");
            assert!(said.contains(" — +3 quiet, Home Sandbox Heavy 1 3/12 (2 queued"), "{said}");
        }
    }

    fn shaped(a: Ask, key: &str) -> Ask {
        Ask { capacity_key: Some(key.into()), ..a }
    }

    /// A provider out of capacity for one shape (`image: "medium"`) cools
    /// down for jobs of that shape alone: default-shape and other shapes
    /// still start there, pinned or not; an unpinned job of that shape goes
    /// past it, one pinned to it waits and is woken when it ends; and the
    /// provider itself is never said to be out of capacity.
    #[tokio::test]
    async fn a_shape_out_of_capacity_cools_down_that_shape_alone() {
        let w = workspace(None, &[limits(8, OverflowPolicy::AfterWait), limits(8, OverflowPolicy::AfterWait)]);
        let (s, _) = scheduler_paced(&w, steady());
        let changes = s.changes();
        let until = s.capacity_exhausted_for(&id(1), Some("img=medium"));
        assert!(changes.has_changed().unwrap(), "a shape out of capacity is told");
        let primary = s.ask(ask("a", &[1, 2])).try_take().expect("default shape");
        assert_eq!(on(&primary), ('A', PlacementReason::Primary), "a default-shape job is never held back by a shape's cooldown");
        assert_eq!(on(&s.ask(shaped(ask("b", &[1, 2]), "size=small")).try_take().unwrap()), ('A', PlacementReason::Primary), "nor one of another shape");
        assert_eq!(on(&s.ask(pinned("c", 1)).try_take().unwrap()), ('A', PlacementReason::Pinned));
        assert_eq!(on(&s.ask(shaped(ask("d", &[1, 2]), "img=medium")).try_take().unwrap()), ('B', PlacementReason::Overflow), "its own shape goes past A at once");
        let mut pinned_medium = s.ask(shaped(pinned("e", 1), "img=medium"));
        assert!(pinned_medium.try_take().is_none(), "pinned, its shape waits for A's cooldown");
        assert!(s.waiting_on(pinned_medium.ticket()).contains("A is out of capacity"), "{}", s.waiting_on(pinned_medium.ticket()));
        assert_eq!(s.elsewhere(&shaped(ask("f", &[1, 2]), "img=medium")), Ok(id(2)));
        assert_eq!(s.elsewhere(&ask("f", &[1, 2])), Ok(id(1)));
        assert_eq!(s.next_wake_for(&shaped(pinned("g", 1), "img=medium")), Some(until));
        assert_eq!(s.next_wake_for(&pinned("g", 1)), None, "a default-shape job waits on no shape's cooldown");
        assert_eq!(s.probe(&shaped(pinned("g", 1), "img=medium")), Probe::Wait);
        assert_eq!(s.probe(&pinned("g", 1)), Probe::Now(id(1)));
        // Never the provider's own cooldown: no false "out of capacity".
        assert!(s.status()["providers"][0]["cooling_s"].is_null(), "{}", s.status());
        let digest = s.digest_summary();
        assert_eq!(digest.providers[0].cooling_s, None);
        assert!(!digest.line().contains("out of capacity"), "{}", digest.line());
        // The run loop looks again when it ends.
        let paced = Pace { tick: Duration::from_secs(600), ..steady() };
        let (s2, _) = scheduler_paced(&w, paced);
        let until2 = s2.capacity_exhausted_for(&id(1), Some("img=medium"));
        let _waits = s2.ask(shaped(pinned("h", 1), "img=medium"));
        assert_eq!(s2.next_look(Instant::now()), Some(until2));
    }

    /// A shape's cooldown ends: a job of that shape pinned to it starts, and
    /// those over are let go once another is set (never kept on).
    #[tokio::test]
    async fn a_shape_cooldown_ends_and_is_let_go() {
        let w = workspace(None, &[limits(8, OverflowPolicy::AfterWait), limits(8, OverflowPolicy::AfterWait)]);
        let (s, _) = scheduler(&w);
        // Whether it still holds the job back is `steady()`'s to test (no
        // race on a slow machine): here only that it ends, past its time.
        s.capacity_exhausted_for(&id(1), Some("img=medium"));
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert_eq!(s.next_wake_for(&shaped(pinned("a", 1), "img=medium")), None, "over: nothing due");
        assert_eq!(on(&s.ask(shaped(pinned("a", 1), "img=medium")).try_take().expect("cooled down")), ('A', PlacementReason::Pinned));
        assert!(s.state().shape_cooling.contains_key(&id(1)), "kept until another is set");
        s.capacity_exhausted_for(&id(2), Some("size=large"));
        let st = s.state();
        assert!(!st.shape_cooling.contains_key(&id(1)), "the one over is let go");
        assert_eq!(st.shape_cooling.get(&id(2)).map(HashMap::len), Some(1));
        assert!(st.cooling.is_empty(), "never a provider-wide cooldown");
    }

    /// The digest kept to those a reader may be told of: the rest are gone
    /// by name and from every count, so what is said of all never gives
    /// their load away; with none left out it is as it was.
    #[test]
    fn a_digest_kept_to_a_reader_says_nothing_of_the_rest() {
        let on = |n: u8, name: &str, running: usize, queued: usize| ProviderQueue {
            id: id(n),
            name: name.into(),
            running,
            max: 8,
            queued,
            longest_wait_s: 10 * u64::from(n),
            cooling_s: None,
            paused: false,
            paused_s: None,
            skipped_after_failures: false,
            over_budget: false,
            pinned_queued: 0,
            pinned_only: false,
            pinned_remaining_s: None,
            spool_waiting: 0,
            thread_vms: running,
            threads_sleeping: queued,
        };
        let whole = QueueDigest {
            running: 7,
            max: 16,
            queued: 5,
            cap_blocked: 1,
            longest_wait_s: 20,
            providers: vec![on(1, "Crypt", 2, 1), on(2, "Harbor", 5, 4)],
            spool_waiting: 3,
            spool_packing: 2,
            spool_longest_wait_s: 9,
            thread_vms: 8,
            threads_sleeping: 6,
        };
        let caps = Caps { at_once: 16, default_at_once: 16, heavy: 8 };
        // None left out: as it was, but for sandboxes at a provider unnamed.
        assert_eq!(whole.clone().kept_to(|_| true, caps), QueueDigest { thread_vms: 7, threads_sleeping: 5, ..whole.clone() });
        let kept = QueueDigest { max: 72, ..whole.clone() }.kept_to(|p| *p == id(1), caps);
        assert_eq!(kept.line(), "Sandbox queue: total 2/16 (1 queued, longest wait 10s) · thread VMs 2 live, 1 asleep — Crypt 2/8 (1 queued, longest wait 10s) · thread VMs 2 live, 1 asleep");
        let said = serde_json::to_value(&kept).unwrap();
        assert!(!said.to_string().contains("Harbor") && !said.to_string().contains(id(2).as_str()), "{said}");
        // None in reach, and none named at all: no count of the hub's own.
        for digest in [whole.clone(), QueueDigest { providers: Vec::new(), ..whole }] {
            let none = digest.kept_to(|_| false, Caps { heavy: 0, ..caps });
            assert_eq!(none.line(), "Sandbox queue: total 0/16 (0 queued, longest wait 0s)");
            assert!(none.providers.is_empty() && none.cap_blocked == 0);
        }
    }

    /// What a reader is told while a provider is left out is, word for word,
    /// what a workspace without that provider would say, however much the
    /// one left out may run and whatever runs there: its caps give nothing
    /// away. A cap the member set himself is said as it is.
    #[tokio::test]
    async fn a_provider_left_out_changes_nothing_a_reader_is_told() {
        let near = limits(20, OverflowPolicy::Never);
        let unlimited = ProviderJobLimits { max_jobs: Some(JobCap::Unlimited), overflow: Some(OverflowPolicy::Never), ..Default::default() };
        let only = |p: &SandboxProviderId| *p == id(1);
        // No cap of the hub's own, which would stand whatever is left out.
        let scheduler = |w: &Workspace| {
            let (s, rx) = Scheduler::new_with_override(None, steady(), None);
            s.configure(Some(w));
            (s, rx)
        };
        let said = |s: &Scheduler| {
            let caps = s.caps_kept_to(only);
            let mut status = s.status();
            status_kept_to(&mut status, |p| p == id(1).as_str(), caps);
            (serde_json::to_value(s.digest_summary().kept_to(only, caps)).unwrap(), status)
        };
        for at_once in [None, Some(40)] {
            let (alone, _rx) = scheduler(&workspace(at_once, std::slice::from_ref(&near)));
            let expected = said(&alone);
            assert_eq!((&expected.0["max"], &expected.1["max"]), (&json!(at_once.unwrap_or(20)), &json!(at_once.unwrap_or(20))));
            for hidden in [limits(64, OverflowPolicy::Never), unlimited.clone()] {
                let (both, _rx) = scheduler(&workspace(at_once, &[near.clone(), hidden]));
                let _there = both.ask(ask("theirs", &[2])).try_take().expect("room");
                assert_ne!(both.digest_summary().running, 0, "the premise");
                assert_eq!(said(&both), expected);
            }
        }
    }

    /// Out of capacity for the default shape cools the provider down for
    /// every job, of any shape, and is said as its own.
    #[tokio::test]
    async fn a_default_shape_out_of_capacity_cools_down_every_shape() {
        let w = workspace(None, &[limits(8, OverflowPolicy::AfterWait), limits(8, OverflowPolicy::AfterWait)]);
        let (s, _) = scheduler_paced(&w, steady());
        let until = s.capacity_exhausted_for(&id(1), None);
        assert!(s.ask(shaped(pinned("a", 1), "img=medium")).try_take().is_none(), "a shape waits too");
        assert!(s.ask(pinned("b", 1)).try_take().is_none());
        assert_eq!(on(&s.ask(shaped(ask("c", &[1, 2]), "img=medium")).try_take().unwrap()), ('B', PlacementReason::Overflow));
        assert_eq!(s.next_wake_for(&shaped(pinned("d", 1), "img=medium")), Some(until));
        assert!(s.status()["providers"][0]["cooling_s"].is_u64(), "{}", s.status());
        assert!(s.digest_summary().providers[0].cooling_s.is_some());
    }

    /// The jobs queued for a provider that are pinned to it are counted, in
    /// the status and the digest, and said in its line only while some are.
    #[tokio::test]
    async fn pinned_jobs_waiting_are_counted_and_said() {
        let w = workspace(None, &[limits(1, OverflowPolicy::Never)]);
        let (s, _) = scheduler_paced(&w, steady());
        let _busy = s.ask(ask("x", &[1])).try_take().unwrap();
        assert_eq!(s.digest_summary().providers[0].pinned_queued, 0);
        assert!(!s.digest_summary().line().contains("pinned"));
        let _pinned = s.ask(pinned("p", 1));
        let _unpinned = s.ask(ask("u", &[1]));
        let digest = s.digest_summary();
        assert_eq!((digest.providers[0].queued, digest.providers[0].pinned_queued), (2, 1));
        assert!(digest.line().contains(" — A 1/1 (2 queued, 1 pinned, longest wait "), "{}", digest.line());
        let status = s.status();
        assert_eq!((status["pinned_queued"].as_u64(), status["providers"][0]["pinned_queued"].as_u64()), (Some(1), Some(1)), "{status}");
        // Said right after its queued, before its longest wait and spool.
        let quiet = QueueDigest { running: 1, max: 4, queued: 2, longest_wait_s: 7, ..Default::default() };
        let a = ProviderQueue { id: id(1), name: "A".into(), running: 1, max: 1, queued: 2, longest_wait_s: 9, cooling_s: Some(5), skipped_after_failures: false, over_budget: false, pinned_queued: 1, spool_waiting: 3, thread_vms: 0, threads_sleeping: 0, pinned_only: false, pinned_remaining_s: None, paused: false, paused_s: None };
        let line = QueueDigest { providers: vec![a.clone()], ..quiet.clone() }.line();
        assert_eq!(line, "Sandbox queue: total 1/4 (2 queued, longest wait 7s) — A 1/1 (2 queued, 1 pinned, longest wait 9s, 3 spool-queued) out of capacity for 5s");
        let none = QueueDigest { providers: vec![ProviderQueue { pinned_queued: 0, ..a }], ..quiet }.line();
        assert_eq!(none, "Sandbox queue: total 1/4 (2 queued, longest wait 7s) — A 1/1 (2 queued, longest wait 9s, 3 spool-queued) out of capacity for 5s");
    }

    /// As reported (itm_01MA6JXKJ0R0BRE03EPT7KGHP2): Home Sandbox (60,
    /// `after_wait` 90s) ahead of boat.dev (unlimited, `after_wait` 90s),
    /// Home's host full of threads' sandboxes. The unpinned half tests the
    /// `after_wait` overflow rule for a heavy-eligible provider ahead of
    /// boat.dev (live Home has `use_for_heavy_jobs: false`, so takes no
    /// unpinned heavy jobs at all): a job it turned away out of capacity
    /// goes to boat.dev at once, never after 90s (a provider's
    /// `overflow_wait_s` is for overflow onto it, past a busy one ahead),
    /// and so does the next. A job pinned to Home waits for Home alone,
    /// however long: said as pinned, with its wait, in `status` and in what
    /// it waits on; and `places.list` says Home's threads' sandboxes beside
    /// its jobs, so a full Home never reads `0/60` as if idle.
    #[tokio::test]
    async fn home_out_of_capacity_overflows_at_once_and_pinned_jobs_are_said() {
        let home = ProviderJobLimits { overflow_wait_s: Some(90), ..limits(60, OverflowPolicy::AfterWait) };
        let boat = ProviderJobLimits { max_jobs: Some(JobCap::Unlimited), overflow: Some(OverflowPolicy::AfterWait), overflow_wait_s: Some(90), ..Default::default() };
        let mut w = workspace(None, &[home, boat]);
        w.sandbox_jobs.at_once = Some(JobCap::Unlimited);
        let (s, _) = scheduler_paced(&w, steady());
        // Home has job room by its cap: the job is given it first.
        let first = s.ask(ask("p", &[1, 2])).try_take().expect("room on Home by its cap");
        assert_eq!(on(&first), ('A', PlacementReason::Primary));
        drop(first);
        // Home says it is out of capacity: the job asks again, passing it.
        let until = s.capacity_exhausted(&id(1));
        let turned_away = Ask { out: HashMap::from([(id(1), Out::Full(until))]), ..ask("p", &[1, 2]) };
        assert_eq!(s.elsewhere(&turned_away), Ok(id(2)), "boat.dev may take it");
        let moved = s.ask(turned_away).try_take().expect("at once, never after 90s");
        assert_eq!(on(&moved), ('B', PlacementReason::Overflow));
        // A new job while Home cools down: past it at once too.
        let next = s.ask(ask("q", &[1, 2])).try_take().expect("past Home at once");
        assert_eq!(on(&next), ('B', PlacementReason::Overflow));
        // Pinned to Home, waiting well past 90s: it waits for Home alone.
        let mut stuck = s.ask(waited(pinned("r", 1), 420));
        assert!(stuck.try_take().is_none(), "pinned: never moved to boat.dev");
        let on_home = s.waiting_on(stuck.ticket());
        assert_eq!(on_home, format!("A is out of capacity; {PINNED_WAITS}"));
        let mut status = s.status();
        let a = &status["providers"][0];
        assert_eq!((a["running"].as_u64(), a["queued"].as_u64(), a["pinned_queued"].as_u64()), (Some(0), Some(1), Some(1)), "{status}");
        assert!(a["pinned_longest_wait_s"].as_u64().is_some_and(|w| w >= 420) && a["longest_wait_s"].as_u64().is_some_and(|w| w >= 420), "{status}");
        assert!(status["longest_wait_s"].as_u64().is_some_and(|w| w >= 420), "{status}");
        assert_eq!(status["providers"][1]["queued"].as_u64(), Some(0), "{status}");
        // Home's host full of threads' sandboxes, beside its jobs.
        let (home, boat, other) = (id(1), id(2), id(9));
        let counts = [(&home, 60, 4), (&boat, 1, 0), (&other, 2, 1)];
        with_thread_vms_status(&mut status, counts);
        let a = &status["providers"][0];
        assert_eq!((a["running"].as_u64(), a["max"].as_u64(), a["thread_vms"].as_u64(), a["threads_sleeping"].as_u64(), a["in_use"].as_u64()), (Some(0), Some(60), Some(60), Some(4), Some(60)), "{status}");
        let b = &status["providers"][1];
        assert_eq!((b["running"].as_u64(), b["thread_vms"].as_u64(), b["in_use"].as_u64()), (Some(2), Some(1), Some(3)), "{status}");
        // In all, a provider it does not name too.
        assert_eq!((status["thread_vms"].as_u64(), status["threads_sleeping"].as_u64()), (Some(63), Some(5)), "{status}");
        // None anywhere: zeros, said all the same.
        let mut quiet = s.status();
        with_thread_vms_status(&mut quiet, []);
        assert_eq!((quiet["thread_vms"].as_u64(), quiet["providers"][0]["thread_vms"].as_u64(), quiet["providers"][0]["in_use"].as_u64()), (Some(0), Some(0), Some(0)), "{quiet}");
        // Not an object: left as it is.
        let mut null = Value::Null;
        with_thread_vms_status(&mut null, counts);
        assert!(null.is_null());
    }

    /// An unpinned job waits on its first provider's own cap: what it waits
    /// on never says pinned.
    #[tokio::test]
    async fn only_pinned_jobs_are_said_pinned_while_they_wait() {
        let w = workspace(None, &[limits(1, OverflowPolicy::Never)]);
        let (s, _) = scheduler_paced(&w, steady());
        let _busy = s.ask(ask("x", &[1])).try_take().unwrap();
        let unpinned = s.ask(ask("u", &[1]));
        assert_eq!(s.waiting_on(unpinned.ticket()), "A runs 1 jobs at once");
        let pinned_a = s.ask(pinned("p", 1));
        assert_eq!(s.waiting_on(pinned_a.ticket()), format!("A runs 1 jobs at once; {PINNED_WAITS}"));
    }

    /// Threads' own sandboxes are said beside the jobs, at each provider
    /// and in all, in its line and its JSON, a provider that takes no heavy
    /// jobs (`running` 0) too; nothing is said while there are none.
    #[test]
    fn the_digest_says_threads_sandboxes_beside_the_jobs() {
        let provider = |n: u8, name: &str, running: usize, max: usize| ProviderQueue {
            id: id(n),
            name: name.into(),
            running,
            max,
            queued: 0,
            longest_wait_s: 0,
            cooling_s: None,
            paused: false,
            paused_s: None,
            skipped_after_failures: false,
            over_budget: false,
            pinned_queued: 0,
            spool_waiting: 0,
            thread_vms: 0,
            threads_sleeping: 0,
            pinned_only: false,
            pinned_remaining_s: None,
        };
        let quiet = QueueDigest { running: 3, max: 64, providers: vec![provider(1, "Home Sandbox", 0, 60), provider(2, "boat.dev", 3, 64)], ..QueueDigest::default() };
        assert_eq!(quiet.clone().with_thread_vms([]).line(), "Sandbox queue: total 3/64 (0 queued, longest wait 0s) — Home Sandbox 0/60 (0 queued), boat.dev 3/64 (0 queued)");
        // A provider the scheduler does not name is counted in all alone.
        let (home, boat, other) = (id(1), id(2), id(9));
        let full = quiet.with_thread_vms([(&home, 60, 80), (&boat, 0, 2), (&other, 1, 0)]);
        assert_eq!((full.thread_vms, full.threads_sleeping), (61, 82));
        assert_eq!((full.providers[0].running, full.providers[0].thread_vms, full.providers[0].threads_sleeping), (0, 60, 80), "jobs and threads apart");
        assert_eq!(
            full.line(),
            "Sandbox queue: total 3/64 (0 queued, longest wait 0s) · thread VMs 61 live, 82 asleep — Home Sandbox 0/60 (0 queued) · thread VMs 60 live, 80 asleep, boat.dev 3/64 (0 queued) · thread VMs 0 live, 2 asleep"
        );
        // Its trouble stays with its jobs, its threads' sandboxes after.
        let mut troubled = full.clone();
        troubled.providers[0].cooling_s = Some(30);
        troubled.providers[0].skipped_after_failures = true;
        assert!(troubled.line().contains("Home Sandbox 0/60 (0 queued) out of capacity for 30s skipped after failures · thread VMs 60 live, 80 asleep, boat.dev"), "{}", troubled.line());
        let json = serde_json::to_value(&full).unwrap();
        assert_eq!((json["thread_vms"].as_u64(), json["threads_sleeping"].as_u64()), (Some(61), Some(82)));
        assert_eq!((json["providers"][0]["running"].as_u64(), json["providers"][0]["max"].as_u64(), json["providers"][0]["thread_vms"].as_u64()), (Some(0), Some(60), Some(60)));
    }

    /// A provider that takes only jobs that name it, until `until` or until
    /// turned off.
    fn aside(l: ProviderJobLimits, until: Option<Millis>) -> ProviderJobLimits {
        ProviderJobLimits { routing: Some(ProviderJobRouting::PinnedOnly), pinned_until: until, ..l }
    }

    /// When [`clocked`]'s clock starts.
    const T0: Millis = 1_800_000_000_000;

    /// As [`scheduler_paced`], its clock moved by the test alone.
    fn clocked(w: &Workspace, pace: Pace) -> (Arc<Scheduler>, Arc<crate::clock::ManualClock>, mpsc::UnboundedReceiver<Notice>) {
        let clock = Arc::new(crate::clock::ManualClock::at(T0));
        let (s, rx) = Scheduler::new_with_clock(Some(16), pace, None, clock.clone());
        s.configure(Some(w));
        (s, clock, rx)
    }

    /// `w` as the record has it after one more change.
    fn next(w: &Workspace, change: impl FnOnce(&mut Workspace)) -> Workspace {
        let mut w = w.clone();
        w.rev.0 += 1;
        change(&mut w);
        w
    }

    /// Goes by A as if it were not there: B, which takes no overflow, is an
    /// unpinned job's first, by whatever made it look past A. A job that
    /// names A, or a sandbox of it, runs there.
    #[tokio::test]
    async fn a_pinned_only_provider_is_gone_by_as_if_it_were_not_there() {
        for until in [None, Some(T0 + 60_000)] {
            let w = workspace(None, &[aside(limits(2, OverflowPolicy::WhenFull), until), limits(1, OverflowPolicy::Never), limits(1, OverflowPolicy::WhenFull)]);
            let (s, _, _rx) = clocked(&w, steady());
            let first = s.ask(ask("p", &[1, 2, 3])).try_take().expect("B takes it");
            assert_eq!(on(&first), ('B', PlacementReason::Primary), "neither past a full provider nor a failed one");
            let second = s.ask(ask("p", &[1, 2, 3])).try_take().expect("C takes it");
            assert_eq!(on(&second), ('C', PlacementReason::Overflow), "past B, which is full");
            let mut third = s.ask(ask("p", &[1, 2, 3]));
            assert!(third.try_take().is_none(), "never A, which has room");
            assert_eq!(s.waiting_on(third.ticket()), "B runs 1 jobs at once");
            // Turned away by A, failed by it (or not ready at all), or by
            // its breaker, before it was set aside: B is its first all the
            // same, never failover.
            drop((first, second, third));
            for (out, reason) in [(Out::Full(Instant::now() + Duration::from_secs(60)), PlacementReason::Primary), (Out::Paused(Instant::now() + Duration::from_secs(60)), PlacementReason::Primary), (Out::Failed, PlacementReason::Primary)] {
                let mut a = ask("p", &[1, 2]);
                a.out.insert(id(1), out);
                assert_eq!(on(&s.ask(a).try_take().expect("B takes it")), ('B', reason), "{out:?}");
            }
            (0..3).for_each(|_| s.failed(&id(1)));
            s.capacity_exhausted(&id(1));
            assert_eq!(on(&s.ask(ask("p", &[1, 2])).try_take().expect("B takes it")), ('B', PlacementReason::Primary));
        }
    }

    /// Where a job turned away goes next is never one set aside, though it
    /// has room: it is the first after it with room, else one at its cap.
    #[tokio::test]
    async fn elsewhere_goes_by_a_pinned_only_provider_to_one_with_room() {
        use OverflowPolicy::{AfterWait, WhenFull};
        let full = |n: u8, a: Ask| Ask { out: HashMap::from([(id(n), Out::Full(Instant::now() + Duration::from_secs(60)))]), ..a };
        let open = || limits(8, WhenFull);

        // A set aside, B at its cap, C turned it away: D has room.
        let (s, _, _rx) = clocked(&workspace(None, &[aside(open(), None), limits(1, WhenFull), open(), open()]), steady());
        let _slot = s.ask(pinned("x", 2)).try_take().unwrap();
        assert_eq!(s.elsewhere(&full(3, ask("a", &[1, 2, 3, 4]))), Ok(id(4)));
        // With no D it waits in line for B, never named as going to A.
        assert_eq!(s.elsewhere(&full(3, ask("a", &[1, 2, 3]))), Ok(id(2)));
        // With neither, there is nowhere to go, and A is why.
        assert_eq!(s.elsewhere(&full(3, ask("a", &[1, 3]))), Err(vec!["A is in pinned-only mode".into()]));

        // A at its cap, B set aside: C takes overflow only after a wait.
        let after = ProviderJobLimits { overflow_wait_s: Some(60), ..limits(8, AfterWait) };
        let (s, _, _rx) = clocked(&workspace(None, &[limits(1, WhenFull), aside(open(), None), after]), steady());
        let _slot = s.ask(pinned("x", 1)).try_take().unwrap();
        assert_eq!(s.elsewhere(&ask("a", &[1, 2, 3])), Ok(id(1)));
        assert_eq!(s.elsewhere(&waited(ask("a", &[1, 2, 3]), 61)), Ok(id(3)));
    }

    #[tokio::test]
    async fn a_job_that_names_a_pinned_only_provider_or_its_sandbox_runs_there() {
        let w = workspace(None, &[aside(limits(1, OverflowPolicy::WhenFull), None), limits(1, OverflowPolicy::WhenFull)]);
        let (s, _, _rx) = clocked(&w, steady());
        let mine = s.ask(pinned("p", 1)).try_take().expect("A takes it");
        assert_eq!(on(&mine), ('A', PlacementReason::Pinned));
        assert_eq!(on(&s.ask(followup("p", 1, "sb")).try_take().expect("its sandbox takes it")), ('A', PlacementReason::Pinned));
        // The next waits for A's own room, as ever, and says so.
        let mut next = s.ask(pinned("p", 1));
        assert!(next.try_take().is_none());
        assert_eq!(s.waiting_on(next.ticket()), format!("A runs 1 jobs at once; {PINNED_WAITS}"));
        assert!(!s.waits_out_pinned_only(next.ticket()));
        drop(mine);
        assert_eq!(on(&next.try_take().expect("A takes it")), ('A', PlacementReason::Pinned));
    }

    /// A set aside while jobs wait for it: its next free slot goes to none
    /// of them, from the moment the record told it, before any workspace is
    /// read again.
    #[tokio::test]
    async fn jobs_waiting_already_never_race_onto_a_provider_set_aside() {
        let w = workspace(None, &[limits(1, OverflowPolicy::WhenFull), limits(1, OverflowPolicy::Never)]);
        let (s, _, _rx) = clocked(&w, steady());
        let holder = s.ask(ask("p", &[1, 2])).try_take().unwrap();
        let on_b = s.ask(pinned("p", 2)).try_take().unwrap();
        let mut waiting = s.ask(ask("p", &[1, 2]));
        assert_eq!(s.waiting_on(waiting.ticket()), "A runs 1 jobs at once");
        let set = next(&w, |w| { w.sandbox_jobs.providers.insert(id(1), aside(limits(1, OverflowPolicy::WhenFull), None)); });
        s.take_routing(&id(1), &set.sandbox_jobs.of(&id(1)), set.rev.0);
        drop(holder);
        assert!(waiting.try_take().is_none(), "A has room, and is set aside");
        // A workspace read before that change undoes nothing.
        s.configure(Some(&w));
        assert!(waiting.try_take().is_none(), "an older read never gives it back");
        let mut mine = s.ask(pinned("p", 1));
        assert_eq!(on(&mine.try_take().expect("A takes the job that names it")), ('A', PlacementReason::Pinned));
        s.configure(Some(&set));
        assert!(waiting.try_take().is_none());
        drop(on_b);
        assert_eq!(on(&waiting.try_take().expect("B is its first now")), ('B', PlacementReason::Primary));
    }

    /// Told of a routing before any workspace was read: the first taken up,
    /// read before that change, gives its providers and never undoes it.
    #[tokio::test]
    async fn an_older_first_read_never_undoes_a_routing_told_before_it() {
        let mut w = workspace(None, &[limits(1, OverflowPolicy::WhenFull), aside(limits(1, OverflowPolicy::Never), None)]);
        w.rev.0 = 9;
        let set = next(&w, |w| { w.sandbox_jobs.providers.insert(id(1), aside(limits(1, OverflowPolicy::WhenFull), None)); });
        let clock = Arc::new(crate::clock::ManualClock::at(T0));
        let (s, _rx) = Scheduler::new_with_clock(Some(16), steady(), None, clock);
        s.take_routing(&id(1), &set.sandbox_jobs.of(&id(1)), set.rev.0);
        s.configure(Some(&w));
        assert_eq!(s.pinned_only(), HashSet::from([id(1), id(2)]), "A as it was told, B as it was read");
        assert_eq!(on(&s.ask(pinned("p", 1)).try_take().expect("A is known")), ('A', PlacementReason::Pinned));
        assert!(s.ask(ask("p", &[1, 2])).refused().is_some());
        // Read again since: as the record has it.
        s.configure(Some(&w));
        assert_eq!(s.pinned_only().len(), 2, "the older one is let be from now on");
        s.configure(Some(&next(&set, |w| { w.sandbox_jobs.providers.clear(); })));
        assert!(s.pinned_only().is_empty());
        // The first read being the newer, nothing told is kept over it.
        let (s, _rx) = Scheduler::new_with_clock(Some(16), steady(), None, Arc::new(crate::clock::ManualClock::at(T0)));
        s.take_routing(&id(1), &set.sandbox_jobs.of(&id(1)), set.rev.0);
        s.configure(Some(&next(&set, |w| { w.sandbox_jobs.providers.clear(); })));
        assert!(s.pinned_only().is_empty());
    }

    /// A job turned away for now by a provider that takes any job waits for
    /// that one, and says so, never for one set aside however soon its time
    /// is up; for the one set aside once none other is left.
    #[tokio::test]
    async fn a_job_waits_for_the_provider_that_turned_it_away_before_one_set_aside() {
        for until in [None, Some(T0 + 4 * 3_600_000)] {
            let w = workspace(None, &[limits(1, OverflowPolicy::WhenFull), aside(limits(1, OverflowPolicy::WhenFull), until)]);
            let (s, _, _rx) = clocked(&w, steady());
            let later = Instant::now() + Duration::from_secs(60);
            for (out, said) in [(Out::Paused(later), "A is paused by its operator"), (Out::Full(later), "A is out of capacity")] {
                let turned = Ask { out: HashMap::from([(id(1), out)]), ..ask("p", &[1, 2]) };
                let mut waiting = s.ask(turned.clone());
                assert!(waiting.try_take().is_none() && waiting.refused().is_none(), "{out:?}");
                assert_eq!(s.waiting_on(waiting.ticket()), said);
                assert!(!s.waits_out_pinned_only(waiting.ticket()) && s.pinned_only_wait(&turned).is_none());
                let status = s.status();
                assert_eq!((status["providers"][0]["queued"].as_u64(), status["providers"][1]["queued"].as_u64()), (Some(1), Some(0)), "{status}");
            }
        }
        let w = workspace(None, &[limits(1, OverflowPolicy::WhenFull), aside(limits(1, OverflowPolicy::WhenFull), Some(T0 + 60_000))]);
        let (s, _, _rx) = clocked(&w, steady());
        let waiting = s.ask(Ask { out: HashMap::from([(id(1), Out::Failed)]), ..ask("p", &[1, 2]) });
        assert_eq!(s.waiting_on(waiting.ticket()), "B is in pinned-only mode (resumes in 1m)");
    }

    /// With every provider it may run on set aside until somebody turns
    /// that off, a job is told, waiting already or not, and what to do; with
    /// the others failed or spent, that too. While one is only busy, it
    /// waits.
    #[tokio::test]
    async fn a_job_with_only_providers_set_aside_for_good_is_told() {
        let open = workspace(None, &[limits(1, OverflowPolicy::WhenFull), limits(1, OverflowPolicy::WhenFull)]);
        let (s, _, _rx) = clocked(&open, steady());
        let _held = [s.ask(pinned("p", 1)).try_take().unwrap(), s.ask(pinned("p", 2)).try_take().unwrap()];
        let mut waiting = s.ask(ask("p", &[1, 2]));
        let one = next(&open, |w| { w.sandbox_jobs.providers.insert(id(1), aside(limits(1, OverflowPolicy::WhenFull), None)); });
        s.configure(Some(&one));
        assert_eq!((waiting.refused(), s.waiting_on(waiting.ticket()).as_str()), (None, "B runs 1 jobs at once"));
        let both = next(&one, |w| { w.sandbox_jobs.providers.insert(id(2), aside(limits(1, OverflowPolicy::WhenFull), None)); });
        s.configure(Some(&both));
        let why = waiting.refused().expect("it is told");
        assert!(why.starts_with("A and B are in pinned-only mode and take only jobs that name one: set Heavy-job routing back to Normal in Settings, Places, Cloud sandboxes"), "{why}");
        assert!(why.contains("(or `sandbox_provider_update` with `routing: \"normal\"`)"), "{why}");
        assert_eq!(s.probe(&ask("p", &[1, 2])), Probe::Never(why), "before its folder is packed too");
        let alone = s.ask(ask("p", &[1])).refused().unwrap();
        assert!(alone.starts_with("A is in pinned-only mode and takes only jobs that name it: "), "{alone}");
        assert!(!s.in_line(&ask("p", &[1, 2])), "nothing to wait in line for");
        assert_eq!(s.elsewhere(&ask("p", &[1, 2])), Err(vec!["A is in pinned-only mode".into(), "B is in pinned-only mode".into()]));
        // B failed it, and A is set aside.
        let mut failed = ask("p", &[2, 1]);
        failed.out.insert(id(2), Out::Failed);
        s.configure(Some(&next(&both, |w| { w.sandbox_jobs.providers.remove(&id(2)); })));
        assert!(s.ask(failed).refused().unwrap().starts_with("A is in pinned-only mode"));
    }

    /// Set aside for a while: a job with nowhere else to go waits, saying
    /// for whom and how long, and starts as that is up, which the run loop
    /// wakes for by itself; the record is told once.
    #[tokio::test(start_paused = true)]
    async fn a_job_waits_out_a_pinned_only_time_and_starts_as_it_is_up() {
        let w = workspace(None, &[aside(limits(1, OverflowPolicy::WhenFull), Some(T0 + 28 * 60_000)), aside(limits(1, OverflowPolicy::WhenFull), None)]);
        let (s, clock, _rx) = clocked(&w, Pace { tick: Duration::from_secs(3_600), ..steady() });
        let (tell, mut told) = mpsc::unbounded_channel();
        s.on_routing_expired(move |one| drop(tell.send(one)));
        let mut waiting = s.ask(ask("p", &[2, 1]));
        assert_eq!((waiting.refused(), s.waiting_on(waiting.ticket()).as_str()), (None, "A is in pinned-only mode (resumes in 28m)"));
        assert!(s.waits_out_pinned_only(waiting.ticket()) && s.in_line(&ask("p", &[2, 1])));
        assert_eq!(s.next_wake_for(&ask("p", &[2, 1])), Some(Instant::now() + Duration::from_secs(28 * 60)));
        assert_eq!(s.next_wake_for(&pinned("p", 1)), None, "nothing to one that names it");
        clock.set(T0 + 28 * 60_000 - 1_500);
        assert_eq!(s.waiting_on(waiting.ticket()), "A is in pinned-only mode (resumes in 2s)");
        assert_eq!(s.next_look(Instant::now()), Some(Instant::now() + Duration::from_millis(1_500)));
        let read = reading(&w);
        let run = tokio::spawn(s.clone().run(read));
        tokio::time::sleep(Duration::from_millis(1_000)).await;
        assert!(waiting.try_take().is_none() && told.try_recv().is_err());
        clock.set(T0 + 28 * 60_000);
        tokio::time::sleep(Duration::from_millis(600)).await;
        let grant = waiting.try_take().expect("A takes every job again");
        assert_eq!(on(&grant), ('A', PlacementReason::Primary));
        assert_eq!(told.try_recv().ok(), Some(RoutingExpired { provider: id(1), until: T0 + 28 * 60_000, again: 0 }));
        assert!(told.try_recv().is_err(), "once");
        // The record holds it still: told again, later, as another try.
        tokio::time::sleep(PINNED_TOLD_AGAIN + Duration::from_secs(1)).await;
        assert_eq!(told.try_recv().ok().map(|t| t.again), Some(1));
        run.abort();
    }

    /// With nothing waiting or running, the run loop still wakes as a
    /// provider's time is up, set while it slept too; with none set, it
    /// sleeps until it is woken.
    #[tokio::test(start_paused = true)]
    async fn an_idle_hub_wakes_as_a_pinned_only_time_is_up() {
        let w = workspace(None, &[limits(1, OverflowPolicy::WhenFull)]);
        let (s, clock, _rx) = clocked(&w, steady());
        assert_eq!(s.next_look(Instant::now()), None);
        let (tell, mut told) = mpsc::unbounded_channel();
        s.on_routing_expired(move |one| drop(tell.send(one)));
        let set = next(&w, |w| { w.sandbox_jobs.providers.insert(id(1), aside(limits(1, OverflowPolicy::WhenFull), Some(T0 + 10_000))); });
        let kept = Arc::new(Mutex::new(w.clone()));
        let read = kept.clone();
        let run = tokio::spawn(s.clone().run(move || std::future::ready(Some(read.lock().unwrap().clone()))));
        tokio::time::sleep(Duration::from_secs(1)).await;
        *kept.lock().unwrap() = set.clone();
        // As the record tells it: the loop, asleep, reads it now.
        s.take_routing(&id(1), &set.sandbox_jobs.of(&id(1)), set.rev.0);
        let mut changes = s.changes();
        changes.borrow_and_update();
        tokio::time::sleep(Duration::from_millis(1)).await;
        assert!(changes.has_changed().unwrap(), "whoever watches looks again");
        assert_eq!(s.pinned_only(), HashSet::from([id(1)]));
        clock.set(T0 + 10_000);
        assert!(s.pinned_only().is_empty(), "up at once, told or not");
        tokio::time::sleep(Duration::from_secs(10)).await;
        assert_eq!(told.recv().await.map(|t| (t.provider, t.until)), Some((id(1), T0 + 10_000)));
        // Taken back by the record: nothing is left to look at.
        *kept.lock().unwrap() = next(&set, |w| { w.sandbox_jobs.providers.remove(&id(1)); });
        s.take_routing(&id(1), &ProviderJobLimits::default(), set.rev.0 + 1);
        tokio::time::sleep(Duration::from_millis(1)).await;
        assert_eq!(s.next_look(Instant::now()), None);
        run.abort();
    }

    /// An unpinned job that waits stands in no pinned-only provider's way:
    /// it counts for none, as a job is still to pack its folder.
    #[tokio::test]
    async fn a_waiting_job_counts_for_no_pinned_only_provider() {
        let w = workspace(None, &[aside(limits(1, OverflowPolicy::WhenFull), Some(T0 + 60_000)), limits(1, OverflowPolicy::WhenFull)]);
        let (s, _, _rx) = clocked(&w, steady());
        let _held = [s.ask(pinned("p", 1)).try_take().unwrap(), s.ask(pinned("p", 2)).try_take().unwrap()];
        let none = FollowupsOnTheirWay::new();
        assert_eq!(s.look(&ask("p", &[1, 2]), &HashMap::new(), &none), Look { probe: Probe::Wait, takes: vec![id(2)], thread_left: None });
        assert_eq!(s.look(&ask("p", &[1]), &HashMap::new(), &none), Look { probe: Probe::Wait, takes: vec![], thread_left: None });
        let waiting = s.ask(ask("p", &[1, 2]));
        assert_eq!(s.queued_providers(), HashSet::from([id(2)]));
        assert!(!s.waits_out_pinned_only(waiting.ticket()), "B may take it");
    }

    #[tokio::test]
    async fn the_status_and_the_digest_say_a_pinned_only_provider_and_its_time_left() {
        let w = workspace(None, &[aside(limits(1, OverflowPolicy::WhenFull), Some(T0 + 27 * 60_000 + 1)), aside(limits(1, OverflowPolicy::WhenFull), None), limits(1, OverflowPolicy::WhenFull)]);
        let (s, clock, _rx) = clocked(&w, steady());
        let said = |n: usize| {
            let p = s.status()["providers"][n].clone();
            (p["routing"].clone(), p["pinned_until"].clone(), p["pinned_remaining_s"].clone())
        };
        assert_eq!(said(0), (json!("pinned_only"), json!(T0 + 27 * 60_000 + 1), json!(27 * 60 + 1)));
        assert_eq!(said(1), (json!("pinned_only"), Value::Null, Value::Null));
        assert_eq!(said(2), (json!("normal"), Value::Null, Value::Null));
        let digest = s.digest_summary();
        assert_eq!(digest.providers.iter().map(|p| (p.pinned_only, p.pinned_remaining_s, p.quiet())).collect::<Vec<_>>(), [(true, Some(27 * 60 + 1), false), (true, None, false), (false, None, true)]);
        assert_eq!(digest.tight_line(), "Sandbox queue: total 0/16 (0 queued, longest wait 0s) — +1 quiet, A 0/1 (0 queued) pinned-only (28m left), B 0/1 (0 queued) pinned-only");
        clock.set(T0 + 28 * 60_000);
        assert_eq!(said(0), (json!("normal"), Value::Null, Value::Null), "its time is up, the record told or not");
        assert!(!s.digest_summary().providers[0].pinned_only);
        assert!(s.next_look(Instant::now()).is_some_and(|at| at <= Instant::now()), "and the record is to be told now");
    }

    #[test]
    fn a_time_left_is_said_short_and_rounded_up() {
        for (ms, said) in [(1, "1s"), (45_000, "45s"), (59_001, "1m"), (60_000, "1m"), (60_001, "2m"), (28 * 60_000, "28m"), (3_600_000, "1h"), (3_660_000, "1h 1m"), (86_400_000, "1d"), (7 * 86_400_000 - 1, "7d"), (27 * 3_600_000, "1d 3h"), (-5, "0s")] {
            assert_eq!(left_words(ms), said, "{ms}");
        }
    }

    // --------------------------------------------- an operator's pause

    /// A (eight slots) and B (`b_max`), each open to overflow.
    fn a_and_b(b_max: u32) -> Workspace {
        workspace(None, &[limits(8, OverflowPolicy::WhenFull), limits(b_max, OverflowPolicy::WhenFull)])
    }

    fn in_secs(secs: u64) -> Instant {
        Instant::now() + Duration::from_secs(secs)
    }

    /// Whether a job in line is neither given a provider nor told it never is.
    fn waits(w: &mut Waiting) -> bool {
        w.try_take().is_none() && w.refused().is_none()
    }

    /// The incident: a provider paused by its operator has every slot free
    /// and makes no sandbox. A job that may wait for another goes past it,
    /// waits for the other at its cap rather than take its free slots, and is
    /// said to wait for that one; the paused one is said to be paused
    /// wherever the queue is shown. It takes jobs again once it is not.
    #[tokio::test(start_paused = true)]
    async fn a_paused_providers_free_slots_go_to_no_job_that_may_wait_for_another() {
        let (s, _) = scheduler_paced(&a_and_b(1), steady());
        s.note_paused(&id(1), in_secs(120));
        let on_b = s.ask(ask("a", &[1, 2])).try_take().expect("B has room");
        assert_eq!((on(&on_b), on_b.lately_paused), (('B', PlacementReason::Failover), false));
        let mut waiting = s.ask(ask("b", &[1, 2]));
        assert!(waits(&mut waiting), "never A's free slot");
        s.pump(Instant::now());
        assert!(waits(&mut waiting));
        assert_eq!(s.waiting_on(waiting.ticket()), "B runs 1 jobs at once");
        assert_eq!(s.held_up_by(&ask("c", &[1, 2])).as_deref(), Some("B full at 1/1 running"));

        let digest = s.digest_summary();
        let said = |p: &ProviderQueue| (p.paused, p.paused_s, p.queued, p.quiet());
        assert_eq!(said(&digest.providers[0]), (true, Some(120), 0, false), "paused, and never quiet");
        assert_eq!(said(&digest.providers[1]), (false, None, 1, false));
        assert!(digest.line().contains("A 0/8 (0 queued) paused by operator, B 1/1 (1 queued"), "{}", digest.line());
        let status = s.status();
        assert_eq!((&status["providers"][0]["paused"], &status["providers"][0]["paused_s"]), (&json!(true), &json!(120)));
        assert_eq!((&status["providers"][1]["paused"], &status["providers"][1]["paused_s"]), (&json!(false), &Value::Null));

        s.note_unpaused(id(1).as_str());
        s.pump(Instant::now());
        let got = waiting.try_take().expect("A takes jobs again");
        assert_eq!((on(&got), got.lately_paused), (('A', PlacementReason::Primary), false));
        assert!(!s.digest_summary().line().contains("paused"));
    }

    /// Never held back by a pause: a job that names the provider, one run in
    /// a sandbox kept there, and one let ask it once every other could not
    /// take it. The first and last are told it was lately paused; a
    /// follow-up needs no sandbox made.
    #[tokio::test(start_paused = true)]
    async fn a_pause_never_holds_a_pinned_job_a_followup_or_one_let_ask_it() {
        let (s, _) = scheduler_paced(&a_and_b(1), steady());
        let _busy = s.ask(pinned("x", 2)).try_take().unwrap();
        s.note_paused(&id(1), in_secs(60));
        let named = s.ask(pinned("p", 1)).try_take().expect("it names A");
        let inside = s.ask(followup("p", 1, "sb-1")).try_take().expect("its sandbox is there");
        let released = Ask { out: HashMap::from([(id(1), Out::Released)]), ..ask("r", &[1, 2]) };
        let released = s.ask(released).try_take().expect("let ask A");
        assert_eq!((named.lately_paused, inside.lately_paused, released.lately_paused), (true, false, true));
        assert!(waits(&mut s.ask(ask("a", &[1, 2]))), "the premise: any other waits");
        // One it names holds nobody back once the sighting is over: it asks
        // for itself alone, and the first of the others asks for them.
        tokio::time::advance(Duration::from_secs(60)).await;
        assert_eq!(on(&s.ask(ask("a", &[1, 2])).try_take().expect("the one that asks")), ('A', PlacementReason::Primary));
    }

    /// Held for nothing, a job would wait out the pause where asking may
    /// well show it is over: with no other provider to wait for (none, every
    /// other paused too, one that failed it, or with its minutes spent), the
    /// pause never holds it.
    #[tokio::test(start_paused = true)]
    async fn a_pause_never_holds_a_job_with_no_other_provider_to_wait_for() {
        let spent = workspace(None, &[limits(8, OverflowPolicy::WhenFull), ProviderJobLimits { daily_minutes: Some(1), ..limits(8, OverflowPolicy::WhenFull) }]);
        let failed = |n: u8, a: Ask| Ask { out: HashMap::from([(id(n), Out::Failed)]), ..a };
        let paused = |n: u8, a: Ask| Ask { out: HashMap::from([(id(n), Out::Paused(in_secs(60)))]), ..a };
        for (case, w, both, a) in [
            ("its only one", a_and_b(8), false, ask("a", &[1])),
            ("both paused", a_and_b(8), true, ask("a", &[1, 2])),
            ("B seen paused by the job alone", a_and_b(8), false, paused(2, ask("a", &[1, 2]))),
            ("B failed it", a_and_b(8), false, failed(2, ask("a", &[1, 2]))),
            ("B spent", spent, false, ask("a", &[1, 2])),
        ] {
            let (s, _) = scheduler_paced(&w, steady());
            s.count_minutes(&id(2), 5.0);
            s.note_paused(&id(1), in_secs(60));
            if both {
                s.note_paused(&id(2), in_secs(60));
            }
            assert_eq!(s.probe(&a), Probe::Now(id(1)), "{case}");
            let got = s.ask(a).try_take().unwrap_or_else(|| panic!("{case}: held"));
            assert_eq!((on(&got).0, got.lately_paused), ('A', true), "{case}");
        }
    }

    /// Once a pause's sighting is over, one job alone asks the provider
    /// whether it is paused still: the others are held until it is answered,
    /// and one of them asks in its turn should that job let it go unanswered,
    /// however it did. Paused still: none asks for as long again.
    #[tokio::test(start_paused = true)]
    async fn one_job_alone_asks_a_provider_whose_pause_is_over() {
        let (s, _) = scheduler_paced(&a_and_b(1), steady());
        let _busy = s.ask(pinned("x", 2)).try_take().unwrap();
        s.note_paused(&id(1), in_secs(60));
        let mut line: Vec<Waiting> = (0..5).map(|_| s.ask(ask("a", &[1, 2]))).collect();
        let given = |line: &mut Vec<Waiting>| {
            let mut got = Vec::new();
            line.retain_mut(|w| match w.try_take() {
                Some(grant) => {
                    got.push(grant);
                    false
                }
                None => true,
            });
            got
        };
        s.pump(Instant::now());
        assert!(given(&mut line).is_empty());
        tokio::time::advance(Duration::from_secs(60)).await;
        // Let go unanswered, whichever way: the next asks.
        for how in ["ended", "nothing ran", "never taken"] {
            s.pump(Instant::now());
            let mut asks = given(&mut line);
            assert_eq!(asks.len(), 1, "{how}: one alone");
            let probe = asks.remove(0);
            assert!(on(&probe).0 == 'A' && probe.lately_paused, "{how}");
            s.pump(Instant::now());
            assert!(given(&mut line).is_empty(), "{how}: the others wait for its answer");
            let a = s.digest_summary().providers[0].clone();
            assert_eq!((a.paused, a.paused_s), (true, None), "{how}: asked now");
            match how {
                "ended" => drop(probe),
                "nothing ran" => probe.discard_unstarted(),
                _ => probe.discard_untaken(),
            }
        }
        // The fourth asks, and is told it is paused still.
        s.pump(Instant::now());
        let mut asks = given(&mut line);
        assert_eq!((asks.len(), line.len()), (1, 1));
        s.note_paused(&id(1), in_secs(60));
        drop(asks.remove(0));
        s.pump(Instant::now());
        assert!(given(&mut line).is_empty(), "paused still: none asks yet");
        tokio::time::advance(Duration::from_secs(60)).await;
        line.extend((0..2).map(|_| s.ask(ask("a", &[1, 2]))));
        s.pump(Instant::now());
        let probe = given(&mut line);
        assert_eq!((probe.len(), line.len()), (1, 2));
        // It is not: every one takes it.
        s.note_unpaused(id(1).as_str());
        s.pump(Instant::now());
        assert_eq!(given(&mut line).iter().filter(|g| on(g).0 == 'A' && !g.lately_paused).count(), 2);
    }

    /// Two providers seen paused a little apart: as the first's time is up
    /// one job asks it, and no other takes it nor the one whose sighting
    /// still holds; as the second's is, one more asks that one.
    #[tokio::test(start_paused = true)]
    async fn pauses_over_one_after_the_other_each_have_one_job_ask() {
        let (s, _) = scheduler_paced(&a_and_b(8), steady());
        s.note_paused(&id(1), in_secs(10));
        s.note_paused(&id(2), in_secs(12));
        tokio::time::advance(Duration::from_secs(10)).await;
        // On their way to A already, as the upload turns count them: one is
        // as many as ask it.
        assert_eq!(s.probe(&ask("a", &[1, 2])), Probe::Now(id(1)));
        assert_eq!(s.probe_with_extra(&ask("a", &[1, 2]), &HashMap::from([(id(1), 1)])), Probe::Wait);
        let on_a = s.ask(ask("a", &[1, 2])).try_take().expect("the first asks A");
        assert_eq!((on(&on_a).0, on_a.lately_paused), ('A', true));
        let mut line: Vec<Waiting> = (0..6).map(|_| s.ask(ask("a", &[1, 2]))).collect();
        s.pump(Instant::now());
        assert!(line.iter_mut().all(waits), "neither A nor B");
        tokio::time::advance(Duration::from_secs(2)).await;
        s.pump(Instant::now());
        let asks: Vec<Grant> = line.iter_mut().filter_map(Waiting::try_take).collect();
        assert_eq!(asks.iter().map(|g| (on(g).0, g.lately_paused)).collect::<Vec<_>>(), [('B', true)], "one alone asks B");
        // A is not paused: the rest run there.
        s.note_unpaused(id(1).as_str());
        s.pump(Instant::now());
        assert_eq!(line.iter_mut().filter_map(Waiting::try_take).filter(|g| on(g).0 == 'A').count(), 5);
    }

    /// A job is never said to go elsewhere to a paused provider while some
    /// other may take it yet, full or cooling down: it would be held there,
    /// not run. Only where none is left is the paused one named, and then it
    /// is given it. What is said and a dry run of the same ask agree.
    #[tokio::test(start_paused = true)]
    async fn elsewhere_names_a_paused_provider_only_where_no_other_is_left() {
        let w = workspace(None, &[limits(8, OverflowPolicy::WhenFull), limits(1, OverflowPolicy::WhenFull), limits(8, OverflowPolicy::WhenFull)]);
        // C just failed the job.
        let past = |more: &[(u8, Out)]| Ask { out: [(3, Out::Failed)].iter().chain(more).map(|(n, out)| (id(*n), *out)).collect(), ..ask("a", &[3, 1, 2]) };
        let a_paused = "A is paused by its operator".to_owned();

        // B cools down.
        let (s, _) = scheduler_paced(&w, steady());
        s.note_paused(&id(1), in_secs(600));
        s.capacity_exhausted(&id(2));
        assert_eq!(s.elsewhere(&past(&[])), Err(vec![a_paused.clone(), "B is out of capacity for now".into()]));
        assert_eq!(s.probe(&past(&[])), Probe::Wait);
        assert!(s.in_line(&past(&[])), "it waits for B");
        // B turned the job itself away for capacity: it asks B again by its
        // own backoff.
        let full = past(&[(2, Out::Full(in_secs(60)))]);
        assert_eq!((s.elsewhere(&full), s.probe(&full)), (Err(vec![a_paused.clone()]), Probe::Wait));
        // B's breaker is open.
        let (s, _) = scheduler_paced(&w, steady());
        s.note_paused(&id(1), in_secs(600));
        (0..3).for_each(|_| s.failed(&id(2)));
        assert_eq!(s.elsewhere(&past(&[])), Err(vec![a_paused.clone(), "B is skipped for now after failing jobs in a row".into()]));
        assert_eq!(s.probe(&past(&[])), Probe::Wait);

        // B has room, then is at its cap: B, which it waits in line for.
        let (s, _) = scheduler_paced(&w, steady());
        s.note_paused(&id(1), in_secs(600));
        assert_eq!((s.elsewhere(&past(&[])), s.probe(&past(&[]))), (Ok(id(2)), Probe::Now(id(2))));
        let _busy = s.ask(pinned("x", 2)).try_take().unwrap();
        assert_eq!((s.elsewhere(&past(&[])), s.probe(&past(&[]))), (Ok(id(2)), Probe::Wait));

        // B failed it too: A is asked, paused or not.
        let none_left = past(&[(2, Out::Failed)]);
        assert_eq!((s.elsewhere(&none_left), s.probe(&none_left)), (Ok(id(1)), Probe::Now(id(1))));
        // But not while another job asks it.
        tokio::time::advance(Duration::from_secs(600)).await;
        let asks = s.ask(none_left.clone()).try_take().expect("A is asked");
        assert!(asks.lately_paused);
        assert_eq!((s.elsewhere(&none_left), s.probe(&none_left)), (Err(vec![a_paused]), Probe::Wait));
        assert!(s.in_line(&none_left), "it waits for the answer");
        let waiting = s.ask(none_left);
        assert_eq!(s.waiting_on(waiting.ticket()), "A is paused by its operator");
    }

    /// What a job has left once no other could take it: the paused ones it
    /// was held from, over or not, until one is said to be back; never one
    /// that failed it or that its overflow does not reach.
    #[tokio::test(start_paused = true)]
    async fn the_paused_providers_a_job_was_held_from_are_what_it_has_left() {
        let (s, _) = scheduler_paced(&a_and_b(8), steady());
        let full = Ask { out: HashMap::from([(id(2), Out::Full(in_secs(600)))]), ..ask("a", &[2, 1]) };
        assert!(s.paused_for(&full).is_empty());
        s.note_paused(&id(1), in_secs(60));
        assert_eq!(s.paused_for(&full), [id(1)]);
        assert!(s.paused_for(&Ask { overflow: false, ..full.clone() }).is_empty(), "closed to it");
        assert!(s.paused_for(&Ask { out: HashMap::from([(id(1), Out::Failed)]), ..full.clone() }).is_empty());
        tokio::time::advance(Duration::from_secs(60)).await;
        assert_eq!(s.paused_for(&full), [id(1)], "nobody asked it yet");
        s.note_unpaused(id(1).as_str());
        assert!(s.paused_for(&full).is_empty());
    }

    /// Who waits outside the line (for an upload turn) is told of a pause as
    /// it is seen and as it is over, and knows when its sighting is: a pinned
    /// job and a follow-up look past it.
    #[tokio::test(start_paused = true)]
    async fn a_pause_wakes_those_still_to_join_the_line() {
        let (s, _) = scheduler_paced(&a_and_b(1), steady());
        let mut changes = s.changes();
        changes.borrow_and_update();
        let until = in_secs(60);
        s.note_paused(&id(1), until);
        assert!(changes.has_changed().unwrap(), "seen");
        assert_eq!(s.next_wake_for(&ask("a", &[1, 2])), Some(until));
        assert_eq!((s.next_wake_for(&pinned("a", 1)), s.next_wake_for(&followup("a", 1, "sb-1"))), (None, None));
        changes.borrow_and_update();
        s.note_unpaused(id(2).as_str());
        assert!(!changes.has_changed().unwrap(), "B was never seen paused");
        s.note_unpaused(id(1).as_str());
        assert!(changes.has_changed().unwrap(), "over");
        assert_eq!(s.next_wake_for(&ask("a", &[1, 2])), None);
    }

    /// The run loop, idle till its next tick, gives a waiting job the
    /// provider as its pause is over, whether its time was up or it was told.
    #[tokio::test(start_paused = true)]
    async fn the_run_loop_gives_a_provider_on_time_once_its_pause_is_over() {
        for told in [false, true] {
            let w = a_and_b(1);
            let (s, _) = Scheduler::new(16, Pace { tick: Duration::from_secs(3600), ..steady() }, None);
            tokio::spawn(s.clone().run(reading(&w)));
            tokio::time::sleep(Duration::from_millis(50)).await;
            let _busy = s.ask(pinned("x", 2)).try_take().unwrap();
            s.note_paused(&id(1), in_secs(60));
            let (asked, mut waiting) = (Instant::now(), s.ask(ask("a", &[1, 2])));
            if told {
                let s = s.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    s.note_unpaused(id(1).as_str());
                });
            }
            let got = waiting.granted().await.expect("given A");
            let took = asked.elapsed().as_secs();
            assert_eq!((on(&got).0, got.lately_paused), ('A', !told));
            let on_time = if told { 5..10 } else { 60..70 };
            assert!(on_time.contains(&took), "{told}: {took} s");
        }
    }

    /// A provider removed is forgotten with its pause: one added again with
    /// that id starts anew.
    #[tokio::test(start_paused = true)]
    async fn a_removed_providers_pause_goes_with_it() {
        let mut w = a_and_b(1);
        let (s, _) = scheduler_paced(&w, steady());
        s.note_paused(&id(1), in_secs(60));
        s.note_paused(&id(2), in_secs(60));
        w.rev = pill_proto::Revision(2);
        let gone = w.sandbox_providers.remove(0);
        s.configure(Some(&w));
        assert_eq!(s.state().paused.keys().cloned().collect::<Vec<_>>(), [id(2)]);
        w.rev = pill_proto::Revision(3);
        w.sandbox_providers.insert(0, gone);
        s.configure(Some(&w));
        assert!(!s.ask(ask("a", &[1, 2])).try_take().expect("A has room").lately_paused);
    }
}
