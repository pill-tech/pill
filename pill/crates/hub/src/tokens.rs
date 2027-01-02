//! Each thread's token.
//!
//! The hub makes one token for a thread. It is known to the hub and, for
//! the length of a turn, to the node running it, which gives it to the agent
//! harness as its key for model requests. The gateway asks whose a token is
//! through [`Threads`], and is answered from memory.
//!
//! A token is good for model requests only while its thread has work going:
//! the record has a turn open for it, its node runs a turn in it or holds
//! work of its harness in the background that asks the model (agents of
//! its own, a wake turn that is due, [`Tokens::note_node_state`]). A turn
//! its node began by itself is the record's once let in, over room or not
//! (`hub.turn_begun`). A thread with none of these, idle between turns, is
//! refused: the gateway is told it is closed ([`Whose::Closed`]), which it
//! never remembers as a refusal, so the request sent as the next turn opens
//! is asked about afresh. What its node says counts only while the thread may start new
//! work: a thread held (its project paused or stopped and not kept, the
//! hub paused or off, or blocked by its own ask: `SeatReach::held`) is
//! served for the record's own turn alone, which it is let finish. A parked
//! thread is closed whatever its node says. The other refusal the gateway
//! knows, that a thread has ended, it remembers for ten minutes, so that
//! one is kept for a thread that is archived or removed.
//!
//! A turn that ends cleanly leaves its thread a short grace
//! ([`POST_TURN_SIDE_GRACE_MS`]): the harness may still send a request
//! beside the turn (Codex compacting its context in the background,
//! `POST /v1/responses/compact`), and the gateway is told so
//! ([`Whose::SideGrace`]), serving that kind of request alone and refusing
//! every other as closed. The grace ends early the moment the thread is
//! ended, parked, held, refused or stopped, or a new turn opens; it is never
//! remembered by the gateway, so it ends when the hub says it has.
//!
//! A thread idle while a command it left running goes on is closed too, and
//! wakes by itself once that ends: its harness asks the model some 10 ms
//! after it says so, often before its node's word that it woke has crossed
//! to the hub. A model request refused there is waited for a moment
//! ([`Tokens::whose_asks_wait`]), and served as soon as that word opens the
//! thread. Only a thread its node says holds background work, and that
//! may start new work, is waited for: every other is refused at once. A
//! wait opens nothing itself: how it ends is what the thread is then.
//!
//! A gateway holds what it was told of a token. So each time a thread's
//! work begins or ends, [`Tokens::seat`] and the setters say that what a
//! model request is answered has changed, and the hub tells the gateway to
//! ask again: the gateway that served the token a moment ago refuses it
//! between turns, and serves it again in the thread's next turn. A gateway
//! that connects names every token it holds and is told of each afresh, so
//! nothing held from before a hub was started again outlives that.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use pill_gateway::hub::{Fut, Seat, Threads, Whose, WAKE_WAIT};
use pill_proto::{wire, CompartmentId, IdGen, Millis, Node, NodeId, ProjectId, RoleId, Thread, ThreadId, ThreadState, TurnId};
use pill_record::{SqliteStore, StoreError};

use crate::keys::{hex, random_hex, Keys};
use crate::reach::SeatReach;
use crate::transcripts::{Host, Transcripts};

/// How long after a thread's turn ends cleanly a request beside the turn
/// (`Route::Side`: a compaction, a count of tokens) is still served with its
/// token: a harness compacting in the background as its turn ends.
pub const POST_TURN_SIDE_GRACE_MS: u64 = 60_000;

/// What the gateway is told of a thread: taken from its row each time the
/// row changes.
#[derive(Clone, Debug, PartialEq)]
struct SeatNow {
    role: Option<RoleId>,
    project: Option<ProjectId>,
    harness: Option<String>,
    root: Option<ThreadId>,
    compartment: Option<CompartmentId>,
    /// The accounts whose reach covers it: it is served by these alone.
    eligible: Vec<String>,
    /// The accounts it is put on first ([`SeatReach::prefer`]).
    prefer: Vec<String>,
    ended: bool,
    /// Parked: closed whatever its node says, until it is taken up again,
    /// and then opened by nothing said or held before.
    parked: bool,
    /// It may start no new work now (`SeatReach::held`): what its node
    /// says it holds does not open it.
    held: bool,
    /// The record has a turn open for it.
    running: bool,
    /// That turn, while it runs: each request's record names it, so its
    /// usage is kept with why the turn woke. A new turn is a new seat, so
    /// the gateway asks again and never names the one before.
    turn: Option<TurnId>,
}

impl SeatNow {
    fn seat(&self, thread: ThreadId) -> Seat {
        Seat {
            thread,
            role: self.role.clone(),
            project: self.project.clone(),
            harness: self.harness.clone(),
            root: self.root.clone(),
            compartment: self.compartment.clone(),
            eligible: Some(self.eligible.clone()),
            turn: self.turn.clone(),
            prefer: self.prefer.clone(),
        }
    }
}

/// Every thread's seat, and the work beside its row that keeps its token
/// good: under one lock, so that a row's change and a node's word are never
/// taken against each other's old state.
#[derive(Default)]
struct Seats {
    rows: HashMap<ThreadId, SeatNow>,
    /// Threads whose node says it runs a turn in them, or holds work of
    /// their harness in the background.
    holds_work: HashSet<ThreadId>,
    /// Threads whose node says their harness holds background work of any
    /// kind (`StateFrame::holds_background`), a shell left running too. It
    /// opens no seat: it only says a wake may come by itself, which a model
    /// request is waited a moment for ([`Seats::may_wake`]).
    holds_background: HashSet<ThreadId>,
    /// Threads in `holds_work` or `holds_background` whose node went and
    /// came back, waiting for it to say again what they hold ([`Tokens::await_word`]): each with the
    /// reconnection it waits on. What the node says of one takes it out.
    unconfirmed: HashMap<ThreadId, u64>,
    /// Threads whose turn on their node the hub refused or stopped (not
    /// admitted, stopped by the member, cut as stuck or over): what the node
    /// says it runs keeps no seat open until it says it runs none (a state
    /// that is not `Running`), or the record admits or sends the thread a
    /// turn ([`Tokens::clear_refused_running`]). So a refused turn, a frame
    /// said again on a new connection, or background work flipping
    /// meanwhile never opens it again. Kept here, beside `holds_work`, so a
    /// node's word and the hub's refusal are never taken against each
    /// other's old state. Each with the piece that began the turn refused,
    /// so that turn's own end lets go of it too ([`Tokens::lift_refusal`]).
    refused_running: HashMap<ThreadId, u64>,
    /// What each thread's node last said it is doing
    /// ([`Tokens::note_node_state`]), kept beside the refusal it decides: a
    /// refusal latches only while the node's last word is that it runs a
    /// turn, or it has said nothing yet ([`Tokens::refuse_node_turn`]).
    /// Each with the last piece the node had given as it said so (0: not
    /// told), so a word from before a turn began is known for one
    /// ([`Tokens::refuse_open_turn`]).
    node_said: HashMap<ThreadId, (wire::LiveState, u64)>,
    /// Threads whose record turn ended cleanly a moment ago, each with when
    /// its post-turn grace ends ([`POST_TURN_SIDE_GRACE_MS`]): a side
    /// request alone is served with its token until then, while it is
    /// closed. Ended early the moment it is ended, parked, held, refused or
    /// stopped, or a turn opens.
    side_grace: HashMap<ThreadId, Instant>,
    /// Threads whose turn the hub refused, stopped or cut
    /// ([`Tokens::refuse_node_turn`]): that turn's end leaves no post-turn
    /// grace, even where the node's word that it runs none
    /// ([`Tokens::note_node_state`]) has ended the refusal before the record
    /// ends the turn. Let go only when the record opens a turn of it again
    /// ([`Tokens::seat`]) or admits one ([`Tokens::clear_refused_running`]),
    /// or the thread ends; never by what its node says.
    no_side_grace: HashSet<ThreadId>,
    /// Threads the hub itself compacts between turns
    /// ([`Tokens::set_hub_compacts`]): served while it does, held or not, as
    /// it is the hub's own request and never work the thread began.
    hub_compacts: HashSet<ThreadId>,
    /// The seating generation each thread was last seated (or ended) at
    /// ([`Tokens::seat_generation`]): a seating read before that, as one
    /// of every thread off the runner's loop is, never takes back a newer
    /// one ([`Tokens::seat_unless_newer`]).
    seated_at: HashMap<ThreadId, u64>,
    /// The newest seating generation handed out.
    generation: u64,
}

impl Seats {
    /// The next seating generation, the thread marked seated at it.
    fn seated(&mut self, thread: &ThreadId) -> u64 {
        self.generation += 1;
        self.seated_at.insert(thread.clone(), self.generation);
        self.generation
    }

    /// Whether a side request (never a model request) with the thread's
    /// token is served now, its token being closed: its turn ended cleanly
    /// within [`POST_TURN_SIDE_GRACE_MS`] and nothing has ended the grace.
    fn in_side_grace(&self, thread: &ThreadId, now: Instant) -> bool {
        self.side_grace.get(thread).is_some_and(|until| now < *until)
            && !self.refused_running.contains_key(thread)
            && self.rows.get(thread).is_some_and(|seat| !seat.ended && !seat.parked && !seat.held && !seat.running)
    }

    /// Whether the thread, its token closed, may wake by itself at any
    /// moment and be served: its node says it holds background work, the
    /// thread may start new work, and no refusal of a turn its node runs
    /// stands. A turn stopped, refused or cut before (`no_side_grace`) is
    /// no bar once its node says it runs none: a shell it left running
    /// outlives it, and wakes the harness as any other does. This only says
    /// a request is waited for, never that it is served ([`Seats::open`]).
    fn may_wake(&self, thread: &ThreadId) -> bool {
        self.holds_background.contains(thread)
            && !self.refused_running.contains_key(thread)
            && self.rows.get(thread).is_some_and(|seat| !seat.ended && !seat.parked && !seat.held)
    }

    /// Whether a model request with the thread's token is served now: the
    /// record's turn (a turn its node began by itself is the record's once
    /// let in, over room or not), a compaction of the hub's own between
    /// turns, or work its node says it holds while the thread may start new
    /// work.
    fn open(&self, thread: &ThreadId) -> bool {
        self.rows.get(thread).is_some_and(|seat| {
            !seat.ended
                && !seat.parked
                && (seat.running || self.hub_compacts.contains(thread) || (!seat.held && self.holds_work.contains(thread)))
        })
    }

    /// What a request waiting for the thread's wake waits on: whether its
    /// token is served, and whether it may wake still.
    fn wake_stands(&self, thread: &ThreadId) -> WakeStands {
        WakeStands { open: self.open(thread), may_wake: self.may_wake(thread) }
    }

    /// Sets one of the marks beside a row: true when that changed whether
    /// the thread's token is served. An ended thread takes none: it is
    /// never opened again by what is said of it.
    fn mark(&mut self, thread: &ThreadId, set: bool, which: fn(&mut Seats) -> &mut HashSet<ThreadId>) -> bool {
        let set = set && !self.rows.get(thread).is_some_and(|seat| seat.ended);
        let before = self.open(thread);
        let marks = which(self);
        if set {
            marks.insert(thread.clone());
        } else {
            marks.remove(thread);
        }
        before != self.open(thread)
    }
}

/// Where a thread stands for a request waiting for its wake
/// ([`Seats::wake_stands`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WakeStands {
    open: bool,
    may_wake: bool,
}

impl WakeStands {
    /// Whether going from this to `now` ends a wait: the thread is served
    /// now, or may wake no longer. Nobody waits for a thread that is served
    /// or may not wake, so no other change is worth waking a waiter for.
    fn ends_a_wait(self, now: WakeStands) -> bool {
        (!self.open && now.open) || (self.may_wake && !now.may_wake)
    }
}

pub struct Tokens {
    keys: Arc<Keys>,
    by_token: RwLock<HashMap<String, ThreadId>>,
    by_thread: RwLock<HashMap<ThreadId, String>>,
    /// The threads whose token was taken away ([`Tokens::forget`]) and is in
    /// `keys.db` still, which refused to drop it (a move copies the file):
    /// left there, it would be the thread's again at the hub's next start.
    /// Dropped as the record thaws ([`Tokens::drop_as_it_thaws`]), written
    /// over by a new one, or, the hub gone before either, found again as it
    /// starts ([`Tokens::drop_left_behind`]). Changed only with `by_thread` held to
    /// write, so no drop takes a token made since.
    undropped: Mutex<HashSet<ThreadId>>,
    seats: RwLock<Seats>,
    /// Told, once the lock is let go, when a change ends a wait some request
    /// may be in ([`Tokens::whose_asks_wait`]), and at no other: a thread
    /// opened or may wake no longer ([`WakeStands::ends_a_wait`]), or a
    /// token that may be waited on (a thread's own, or a foreground lease)
    /// went or changed what it is. Every waiter looks again at each, so the
    /// hub's other traffic must not tell it.
    seats_changed: tokio::sync::Notify,
    /// The seats of system jobs asked of a harness through the gateway
    /// ([`Tokens::open_ephemeral_seat`]), by token: in memory alone, never in
    /// `keys.db`, and gone when the job is.
    ephemeral: RwLock<HashMap<String, Seat>>,
    /// The ids of system jobs' seats lately gone, newest last: a note from
    /// the gateway about one (its binding, sent before the seat went) is
    /// known for what it is, and never written to the record as a thread's.
    ended_ephemeral: RwLock<(VecDeque<ThreadId>, HashSet<ThreadId>)>,
    /// Slot-scoped execution leases ([`ExecutionLease`]), by their own
    /// opaque token: in memory alone, never in `keys.db`, and gone with the
    /// slot, its thread, or a newer generation of its thread's foreground.
    leases: RwLock<Leases>,
    /// The hub's one id generator ([`Tokens::load_sharing`]): a system
    /// job's seat's id is made by it, so ids made in one millisecond are in
    /// the order made. Its guard is held for one statement, never with
    /// another lock of these tokens'.
    ids: Arc<Mutex<IdGen>>,
}

/// What a slot's execution lease is for ([`ExecutionLease::role`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LeaseRole {
    /// The slot the thread's turns run in: served as the thread's own
    /// token is (while its work goes on), and fenced by its generation.
    Foreground,
    /// A slot a handoff left still finishing background work in its own
    /// harness (NH-3): served until its lease expires or is revoked,
    /// authenticated strictly as that harness.
    Draining,
}

/// One execution slot's lease at the gateway (NH-1,
/// `architecture/native-cross-harness-handoff` §5.2): the harness behind
/// its token is the slot's own, never the thread's now, so a slot left
/// draining in one harness authenticates as that harness against its own
/// accounts while the thread's foreground runs in another, and the
/// gateway's per-harness checks (`forbidden_pair` among them) hold for
/// each slot apart.
#[derive(Clone, Debug, PartialEq)]
pub struct ExecutionLease {
    pub thread: ThreadId,
    pub slot_id: String,
    /// The handoff generation it was issued at: a foreground lease of an
    /// older generation than its thread's newest is stale, and refused.
    pub generation: u64,
    pub harness: String,
    pub role: LeaseRole,
    /// When it lapses on its own; None: with its slot or thread alone.
    pub expires_at: Option<Instant>,
}

/// How long a slot a handoff left still finishing background work keeps its
/// lease at most ([`Tokens::demote_slot_to_draining`]): its node says sooner
/// once the work is done ([`wire::NodeFrame::SlotDrained`]), and the lease
/// goes then.
pub const DRAIN_LEASE_TTL: Duration = Duration::from_secs(15 * 60);

/// Every slot lease, and each thread's newest foreground generation.
#[derive(Default)]
struct Leases {
    by_token: HashMap<String, ExecutionLease>,
    fences: HashMap<ThreadId, u64>,
}

/// How many gone system jobs' ids are remembered: far more than the notes
/// that can be on their way when one goes.
const ENDED_EPHEMERAL_MOST: usize = 4096;

/// A system job's seat at the gateway, for as long as the job runs: its
/// token serves model requests as a thread's would, held to the same
/// accounts (`Seat::eligible`, from the job's reach), and is forgotten when
/// this is dropped. It is never a caller of the hub's tools
/// ([`Tokens::caller`] knows no such token), so a job can never ask Memory
/// or start anything.
pub struct EphemeralSeat {
    tokens: Arc<Tokens>,
    token: String,
    thread: ThreadId,
    /// Told the job's id once its seat is gone: the gateway lets go of what
    /// it held of the token.
    #[allow(clippy::type_complexity)]
    gone: Option<Box<dyn Fn(&ThreadId) + Send + Sync>>,
}

impl EphemeralSeat {
    /// The token the harness gives the gateway as its key.
    pub fn token(&self) -> &str {
        &self.token
    }

    /// The id the gateway knows the job by (a thread id no row has).
    pub fn thread(&self) -> &ThreadId {
        &self.thread
    }

    /// Calls `gone` with the job's id once the seat is dropped.
    pub fn on_gone(mut self, gone: impl Fn(&ThreadId) + Send + Sync + 'static) -> EphemeralSeat {
        self.gone = Some(Box::new(gone));
        self
    }
}

impl Drop for EphemeralSeat {
    fn drop(&mut self) {
        self.tokens.ephemeral.write().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&self.token);
        {
            let mut ended = self.tokens.ended_ephemeral.write().unwrap_or_else(std::sync::PoisonError::into_inner);
            let (order, known) = &mut *ended;
            if known.insert(self.thread.clone()) {
                order.push_back(self.thread.clone());
            }
            while order.len() > ENDED_EPHEMERAL_MOST {
                if let Some(old) = order.pop_front() {
                    known.remove(&old);
                }
            }
        }
        if let Some(gone) = self.gone.take() {
            gone(&self.thread);
        }
    }
}

impl std::fmt::Debug for EphemeralSeat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EphemeralSeat").field("thread", &self.thread).finish_non_exhaustive()
    }
}

/// Where the hub last noted a thread with a token, of those a token may have
/// been left behind by ([`left_behind`]).
#[derive(Debug)]
enum Noted {
    /// It lives on this machine.
    On(NodeId),
    /// It ran on a machine last, and lives on none.
    OffMachines,
}

impl Noted {
    /// None for one that never ran on a machine, or ran in a cloud sandbox
    /// last.
    fn of(view: crate::transcripts::ThreadView) -> Option<Noted> {
        match (view.node, view.last_host) {
            (Some(node), _) => Some(Noted::On(node)),
            (None, Some(Host::Node(_))) => Some(Noted::OffMachines),
            (None, _) => None,
        }
    }
}

/// The threads of `noted` whose token was to go, as the record has them now:
/// its machine was unpaired; it is an Agent-Managed server that no longer
/// takes the thread's work, which the thread's row left; or the thread left
/// it and has been placed nowhere since. One that moved into a cloud sandbox
/// keeps its token ([`in_no_sandbox`]), as does one whose row still names a
/// machine, or is gone: where it is not certain that nothing runs with it, it
/// is kept.
fn left_behind(store: &SqliteStore, noted: Vec<(ThreadId, Noted)>) -> Result<Vec<ThreadId>, StoreError> {
    // The machines that may have been left: most threads are on none of them,
    // and their rows are not read.
    let nodes: HashMap<NodeId, Node> = store.all::<Node>()?.into_iter().filter(|node| node.revoked || node.agent_managed.is_some()).map(|node| (node.id.clone(), node)).collect();
    let mut left = Vec::new();
    for (thread, noted) in noted {
        let on_no_machine = || Ok::<_, StoreError>(store.find::<Thread>(thread.as_str())?.filter(|row| row.node.is_none()));
        let goes = match &noted {
            Noted::On(node) => match nodes.get(node) {
                None => false,
                Some(node) if node.revoked => true,
                Some(node) => on_no_machine()?.is_some() && crate::runner::server_refuses_in(store, &thread, &node.id)?,
            },
            Noted::OffMachines => on_no_machine()?.is_some_and(|row| in_no_sandbox(&row)),
        };
        if goes {
            left.push(thread);
        }
    }
    Ok(left)
}

/// Whether nothing `row` says puts it in a cloud sandbox, now or as it was
/// last placed: any one of what may say so is enough, as where the record
/// holds a thread to one (`containment::kept`, `left_off_machines`). A helper
/// its parent's harness runs over that parent's sandbox link has
/// `Thread::turn_off_machines` alone, and a row from before
/// `Thread::sandbox_provider` was kept only what its turn says.
fn in_no_sandbox(row: &Thread) -> bool {
    row.sandbox_provider.is_none() && !row.turn_in_sandbox && row.turn_sandbox_provider.is_none() && row.turn_off_machines.is_none()
}

impl Tokens {
    /// The tokens `keys` holds, with an id generator of their own: for
    /// tests, and what never opens a system job's seat.
    pub fn load(keys: Arc<Keys>) -> Result<Tokens, String> {
        Tokens::load_sharing(keys, Arc::default())
    }

    /// The tokens `keys` holds, their system jobs' seats' ids from `ids`
    /// (the hub's).
    pub fn load_sharing(keys: Arc<Keys>, ids: Arc<Mutex<IdGen>>) -> Result<Tokens, String> {
        let mut by_token = HashMap::new();
        let mut by_thread = HashMap::new();
        for (thread, token) in keys.tokens()? {
            by_token.insert(token.clone(), thread.clone());
            by_thread.insert(thread, token);
        }
        Ok(Tokens {
            keys,
            by_token: RwLock::new(by_token),
            by_thread: RwLock::new(by_thread),
            undropped: Mutex::default(),
            seats: RwLock::new(Seats::default()),
            seats_changed: tokio::sync::Notify::new(),
            ephemeral: RwLock::new(HashMap::new()),
            ended_ephemeral: RwLock::new((VecDeque::new(), HashSet::new())),
            leases: RwLock::new(Leases::default()),
            ids,
        })
    }

    /// Issues a slot's execution lease, and its opaque token: in memory
    /// alone. A foreground lease raises its thread's fence to its
    /// generation and revokes every older foreground lease of the thread
    /// (and any other slot's at the same generation): one foreground at a
    /// time. One of an older generation than the fence is refused as
    /// stale. A draining lease is for a slot a handoff left (`ttl` bounds
    /// it), never above the fence.
    pub fn issue_lease(&self, thread: &ThreadId, slot_id: &str, generation: u64, harness: &str, role: LeaseRole, ttl: Option<Duration>) -> Result<String, String> {
        if harness.trim().is_empty() || slot_id.trim().is_empty() {
            return Err("a lease names its slot and its harness".into());
        }
        if self.seats.read().unwrap_or_else(std::sync::PoisonError::into_inner).rows.get(thread).is_some_and(|seat| seat.ended) {
            return Err(format!("{thread} has ended: no lease is issued for it"));
        }
        let token = random_hex(32)?;
        let mut leases = self.leases.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = leases.by_token.len();
        let fence = leases.fences.get(thread).copied().unwrap_or(0);
        match role {
            LeaseRole::Foreground => {
                if generation < fence {
                    return Err(format!("generation {generation} of {thread} is stale: its foreground is at {fence}"));
                }
                leases.fences.insert(thread.clone(), generation);
                leases.by_token.retain(|_, lease| !(lease.thread == *thread && lease.role == LeaseRole::Foreground));
            }
            LeaseRole::Draining => {
                if generation > fence {
                    return Err(format!("a draining slot of {thread} is never ahead of its foreground ({generation} > {fence})"));
                }
            }
        }
        let revoked = leases.by_token.len() < before;
        let lease = ExecutionLease { thread: thread.clone(), slot_id: slot_id.to_owned(), generation, harness: harness.to_owned(), role, expires_at: ttl.map(|ttl| Instant::now() + ttl) };
        leases.by_token.insert(token.clone(), lease);
        drop(leases);
        self.stir(revoked);
        Ok(token)
    }

    /// The token of `thread`'s slot `slot_id` in `harness`: the same every
    /// time it is asked (NH-3), made one way from the thread's own token
    /// (kept in `keys.db`, made here the first time), so the token a harness
    /// process was started on is the one its slot's lease holds after the
    /// hub starts again, and its slot's lease is demoted, promoted or
    /// renewed in place rather than handed a token the running process
    /// never reads. Nothing of the thread's token can be read back from it.
    fn slot_token(&self, thread: &ThreadId, slot_id: &str, harness: &str, now: Millis) -> Result<String, String> {
        let base = self.for_thread(thread, now)?;
        Ok(derived_slot_token(&base, slot_id, harness))
    }

    /// The thread's foreground lease in `slot_id`, for a turn of `harness`
    /// (NH-3): its token the slot's own ([`Tokens::slot_token`]). At
    /// `generation` (a handoff's) the thread's fence is raised to it and
    /// every other foreground lease of the thread revoked; with none (a turn
    /// that moves nothing) it holds the fence as it is. A slot left draining
    /// is taken up again in place ([`Tokens::promote_slot_to_foreground`]).
    /// Refused for an ended thread, or a generation older than the fence.
    pub fn foreground_lease(&self, thread: &ThreadId, slot_id: &str, generation: Option<u64>, harness: &str, now: Millis) -> Result<String, String> {
        if harness.trim().is_empty() || slot_id.trim().is_empty() {
            return Err("a lease names its slot and its harness".into());
        }
        if self.seats.read().unwrap_or_else(std::sync::PoisonError::into_inner).rows.get(thread).is_some_and(|seat| seat.ended) {
            return Err(format!("{thread} has ended: no lease is issued for it"));
        }
        let token = self.slot_token(thread, slot_id, harness, now)?;
        let mut leases = self.leases.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        let fence = leases.fences.get(thread).copied().unwrap_or(0);
        let generation = generation.unwrap_or(fence);
        if generation < fence {
            return Err(format!("generation {generation} of {thread} is stale: its foreground is at {fence}"));
        }
        leases.fences.insert(thread.clone(), generation);
        let before = leases.by_token.len();
        leases.by_token.retain(|kept, lease| !(lease.thread == *thread && lease.role == LeaseRole::Foreground && *kept != token));
        let revoked = leases.by_token.len() < before;
        let lease = ExecutionLease { thread: thread.clone(), slot_id: slot_id.to_owned(), generation, harness: harness.to_owned(), role: LeaseRole::Foreground, expires_at: None };
        leases.by_token.insert(token.clone(), lease);
        drop(leases);
        self.stir(revoked);
        Ok(token)
    }

    /// A handoff leaves `thread`'s slot `slot_id` still finishing background
    /// work (NH-3): its foreground lease is turned draining in place, its
    /// token and harness as they were (the process running there holds that
    /// token in its environment, and goes on authenticating strictly as its
    /// own harness), lapsing after `ttl`. Called before the new foreground's
    /// lease is issued, which would otherwise revoke it. How many it turned.
    pub fn demote_slot_to_draining(&self, thread: &ThreadId, slot_id: &str, ttl: Duration) -> usize {
        let mut leases = self.leases.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        let until = Instant::now() + ttl;
        let mut demoted = 0;
        for lease in leases.by_token.values_mut() {
            if lease.thread == *thread && lease.slot_id == slot_id && lease.role == LeaseRole::Foreground {
                lease.role = LeaseRole::Draining;
                lease.expires_at = Some(until);
                demoted += 1;
            }
        }
        drop(leases);
        // A request waiting on it is served now, as its own slot's.
        self.stir(demoted > 0);
        demoted
    }

    /// The thread goes back to its slot `slot_id` while it still holds a
    /// lease (NH-3): a switch back to a draining slot, or a handoff its node
    /// refused (the slot it was to leave runs on). That lease is the
    /// foreground again in place, at `generation` (raising the fence, and
    /// revoking the foreground it supersedes), its token as it was. None
    /// when the slot holds no lease, or `generation` is older than the
    /// fence.
    pub fn promote_slot_to_foreground(&self, thread: &ThreadId, slot_id: &str, generation: u64) -> Option<String> {
        let mut leases = self.leases.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        let fence = leases.fences.get(thread).copied().unwrap_or(0);
        if generation < fence {
            return None;
        }
        let token = leases.by_token.iter().find(|(_, lease)| lease.thread == *thread && lease.slot_id == slot_id).map(|(token, _)| token.clone())?;
        leases.fences.insert(thread.clone(), generation);
        let before = leases.by_token.len();
        leases.by_token.retain(|kept, lease| !(lease.thread == *thread && lease.role == LeaseRole::Foreground && *kept != token));
        let revoked = leases.by_token.len() < before;
        let lease = leases.by_token.get_mut(&token)?;
        lease.role = LeaseRole::Foreground;
        lease.generation = generation;
        lease.expires_at = None;
        drop(leases);
        self.stir(revoked);
        Some(token)
    }

    /// The thread's newest foreground generation, as its leases are fenced.
    pub fn lease_fence(&self, thread: &ThreadId) -> u64 {
        self.leases.read().unwrap_or_else(std::sync::PoisonError::into_inner).fences.get(thread).copied().unwrap_or(0)
    }

    /// Whether the thread's slot `slot_id` holds a draining lease now.
    pub fn slot_is_draining(&self, thread: &ThreadId, slot_id: &str) -> bool {
        let now = Instant::now();
        self.leases
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .by_token
            .values()
            .any(|lease| lease.thread == *thread && lease.slot_id == slot_id && lease.role == LeaseRole::Draining && lease.expires_at.is_none_or(|at| at > now))
    }

    /// Revokes every draining lease of the thread (its node went for good,
    /// or the thread moved to another place, or the member stopped it):
    /// the slots and harnesses they were, each once.
    pub fn revoke_draining(&self, thread: &ThreadId) -> Vec<(String, String)> {
        let mut leases = self.leases.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut gone: Vec<(String, String)> = Vec::new();
        leases.by_token.retain(|_, lease| {
            let drains = lease.thread == *thread && lease.role == LeaseRole::Draining;
            if drains && !gone.iter().any(|(slot, _)| *slot == lease.slot_id) {
                gone.push((lease.slot_id.clone(), lease.harness.clone()));
            }
            !drains
        });
        gone
    }

    /// The thread's slot `slot_id` drained, was lost or let go, as the
    /// handoff of `generation` left it (Review 1 P2-2): its draining lease
    /// goes, never a lease of it the foreground took up again since (the
    /// same derived token, promoted) nor one a newer handoff left. 0: any
    /// draining lease of the slot. How many.
    pub fn revoke_draining_slot(&self, thread: &ThreadId, slot_id: &str, generation: u64) -> usize {
        let mut leases = self.leases.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = leases.by_token.len();
        leases.by_token.retain(|_, lease| !(lease.thread == *thread && lease.slot_id == slot_id && lease.role == LeaseRole::Draining && (generation == 0 || lease.generation <= generation)));
        before - leases.by_token.len()
    }

    /// The thread's slot a handoff of `generation` was to leave runs on as
    /// its foreground: its node refused the handoff (Review 1 P2-2). Taken
    /// back as the foreground in place, but only while the thread's fence
    /// is still that handoff's: a later frame never overturns what came
    /// after it. The token, when it was.
    pub fn keep_slot_foreground(&self, thread: &ThreadId, slot_id: &str, generation: u64) -> Option<String> {
        if generation != 0 && self.lease_fence(thread) != generation {
            return None;
        }
        self.promote_slot_to_foreground(thread, slot_id, self.lease_fence(thread))
    }

    /// Puts back, after the hub started again, the draining lease of a slot
    /// its node says still drains (Review 1 P2-5a): the token its process
    /// holds ([`Tokens::slot_token`]), draining for what is left of its
    /// time. Nothing for a thread with no token of its own, one not seated
    /// (archived before the hub started: never seated) or ended, or a slot
    /// holding a lease already. True when put back.
    pub fn restore_draining_lease(&self, thread: &ThreadId, slot_id: &str, harness: &str, generation: u64, left: Duration) -> bool {
        if harness.trim().is_empty() || left.is_zero() || !self.seated_live(thread) {
            return false;
        }
        let Some(base) = self.by_thread.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(thread).cloned() else {
            return false;
        };
        let token = derived_slot_token(&base, slot_id, harness);
        let mut leases = self.leases.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        if leases.by_token.contains_key(&token) {
            return false;
        }
        leases.by_token.insert(token, ExecutionLease { thread: thread.clone(), slot_id: slot_id.to_owned(), generation, harness: harness.to_owned(), role: LeaseRole::Draining, expires_at: Some(Instant::now() + left) });
        true
    }

    /// Lets go of the thread's leases whose time is up (Review 1 P2-4): a
    /// lapsed one is refused when asked already, and is forgotten here so
    /// nothing keeps it. True when one went: the gateway is then told to ask
    /// again of the thread.
    pub fn prune_lapsed(&self, thread: &ThreadId) -> bool {
        let now = Instant::now();
        let mut leases = self.leases.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = leases.by_token.len();
        leases.by_token.retain(|_, lease| !(lease.thread == *thread && lease.expires_at.is_some_and(|at| at <= now)));
        let pruned = before != leases.by_token.len();
        drop(leases);
        self.stir(pruned);
        pruned
    }

    /// Puts back, after the hub started again, the foreground lease of a
    /// thread whose node came back running it in `harness` (NH-3): the
    /// token its process was started on ([`Tokens::slot_token`]), at the
    /// fence as it is now, so its background work goes on asking the model
    /// before its next turn is sent. The hub puts every thread's back as it
    /// starts ([`Tokens::restore_foreground_leases`]); a draining node coming
    /// back puts back any missing since. Nothing for a thread whose
    /// foreground holds a lease already, whose slot's token holds one (a
    /// draining one kept), that has no token of its own yet, or that is not
    /// seated (archived before the hub started: never seated) or has ended.
    /// True when put back.
    pub fn restore_foreground_lease(&self, thread: &ThreadId, harness: &str) -> bool {
        if harness.trim().is_empty() || !self.seated_live(thread) {
            return false;
        }
        let Some(base) = self.by_thread.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(thread).cloned() else {
            return false;
        };
        let slot_id = wire::foreground_slot(harness);
        let token = derived_slot_token(&base, &slot_id, harness);
        let mut leases = self.leases.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        // A draining lease of another slot of the thread never stands in
        // its way; its own foreground, or a lease on this very token (a
        // draining one kept), does.
        if leases.by_token.contains_key(&token) || leases.by_token.values().any(|lease| lease.thread == *thread && lease.role == LeaseRole::Foreground) {
            return false;
        }
        let generation = leases.fences.get(thread).copied().unwrap_or(0);
        leases.by_token.insert(token, ExecutionLease { thread: thread.clone(), slot_id, generation, harness: harness.to_owned(), role: LeaseRole::Foreground, expires_at: None });
        true
    }

    /// [`Tokens::restore_foreground_lease`] for many threads at once, as the
    /// hub starts (each thread with the harness its process runs in): one
    /// pass over the leases held, whatever their number, never one per
    /// thread. A thread named twice is put back once. One lock at a time,
    /// as everywhere here. How many were put back.
    pub fn restore_foreground_leases<'a>(&self, threads: impl IntoIterator<Item = (&'a ThreadId, &'a str)>) -> usize {
        let live: Vec<(&ThreadId, &str)> = {
            let seats = self.seats.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            threads.into_iter().filter(|(thread, harness)| !harness.trim().is_empty() && seats.rows.get(*thread).is_some_and(|seat| !seat.ended)).collect()
        };
        let wanted: Vec<(ThreadId, String, String, String)> = {
            let by_thread = self.by_thread.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            live.into_iter()
                .filter_map(|(thread, harness)| {
                    let base = by_thread.get(thread)?;
                    let slot_id = wire::foreground_slot(harness);
                    let token = derived_slot_token(base, &slot_id, harness);
                    Some((thread.clone(), slot_id, harness.to_owned(), token))
                })
                .collect()
        };
        let mut leases = self.leases.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut foreground: HashSet<ThreadId> = leases.by_token.values().filter(|lease| lease.role == LeaseRole::Foreground).map(|lease| lease.thread.clone()).collect();
        let mut restored = 0;
        for (thread, slot_id, harness, token) in wanted {
            if leases.by_token.contains_key(&token) || foreground.contains(&thread) {
                continue;
            }
            let generation = leases.fences.get(&thread).copied().unwrap_or(0);
            leases.by_token.insert(token, ExecutionLease { thread: thread.clone(), slot_id, generation, harness, role: LeaseRole::Foreground, expires_at: None });
            foreground.insert(thread);
            restored += 1;
        }
        restored
    }

    /// Whether the thread is seated and has not ended: a thread archived
    /// before the hub started is never seated, and is no live thread.
    fn seated_live(&self, thread: &ThreadId) -> bool {
        self.seats.read().unwrap_or_else(std::sync::PoisonError::into_inner).rows.get(thread).is_some_and(|seat| !seat.ended)
    }

    /// The lease a token is, while it holds.
    pub fn lease(&self, token: &str) -> Option<ExecutionLease> {
        self.leases.read().unwrap_or_else(std::sync::PoisonError::into_inner).by_token.get(token).cloned()
    }

    /// Revokes one lease at once (its slot exited, was cancelled, or ran
    /// past its spend): true when it held.
    pub fn revoke_lease(&self, token: &str) -> bool {
        let revoked = self.leases.write().unwrap_or_else(std::sync::PoisonError::into_inner).by_token.remove(token).is_some();
        self.stir(revoked);
        revoked
    }

    /// Revokes every lease of a thread's slot `slot_id`: how many.
    pub fn revoke_slot(&self, thread: &ThreadId, slot_id: &str) -> usize {
        let mut leases = self.leases.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = leases.by_token.len();
        leases.by_token.retain(|_, lease| !(lease.thread == *thread && lease.slot_id == slot_id));
        let revoked = before - leases.by_token.len();
        drop(leases);
        self.stir(revoked > 0);
        revoked
    }

    /// Revokes every lease of a thread, and forgets its fence: it ended,
    /// or was removed or unpaired.
    fn revoke_thread_leases(&self, thread: &ThreadId) {
        let mut leases = self.leases.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = leases.by_token.len();
        leases.by_token.retain(|_, lease| lease.thread != *thread);
        leases.fences.remove(thread);
        let revoked = leases.by_token.len() < before;
        drop(leases);
        self.stir(revoked);
    }

    /// Wakes every request waiting for its thread's wake to look again,
    /// when `ended`: a change just made may have ended its wait
    /// (`seats_changed`). Called with no lock of these tokens' held.
    fn stir(&self, ended: bool) {
        if ended {
            self.seats_changed.notify_waiters();
        }
    }

    /// Whose a slot lease's token is for a model request, if it is one:
    /// its thread's seat with the slot's own harness. Stale (a foreground
    /// below its thread's fence) or lapsed: closed. A foreground lease is
    /// served as its thread's token is (open while its work goes on); a
    /// draining one while it holds and its thread is neither parked nor
    /// held.
    fn whose_lease(&self, token: &str) -> Option<Whose> {
        let lease = {
            let leases = self.leases.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            let lease = leases.by_token.get(token)?.clone();
            let fence = leases.fences.get(&lease.thread).copied().unwrap_or(0);
            if lease.role == LeaseRole::Foreground && lease.generation < fence {
                return Some(Whose::Closed(lease.thread));
            }
            lease
        };
        if lease.expires_at.is_some_and(|at| at <= Instant::now()) {
            return Some(Whose::Closed(lease.thread));
        }
        let seats = self.seats.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        let thread = lease.thread.clone();
        let as_slot = |seat: &SeatNow| Seat { harness: Some(lease.harness.clone()), ..seat.seat(thread.clone()) };
        Some(match seats.rows.get(&thread) {
            None => Whose::Ended(thread),
            Some(seat) if seat.ended => Whose::Ended(thread),
            Some(seat) if seat.parked || seat.held => match lease.role {
                LeaseRole::Foreground if seats.open(&thread) => Whose::Thread(as_slot(seat)),
                _ => Whose::Closed(thread),
            },
            Some(seat) => match lease.role {
                LeaseRole::Draining => Whose::Thread(as_slot(seat)),
                LeaseRole::Foreground if seats.open(&thread) => Whose::Thread(as_slot(seat)),
                LeaseRole::Foreground if seats.in_side_grace(&thread, Instant::now()) => Whose::SideGrace(as_slot(seat)),
                LeaseRole::Foreground => Whose::Closed(thread),
            },
        })
    }

    /// Opens a seat for a system job run by `harness` through the gateway,
    /// served by the accounts of `reach` alone (its compartment and its
    /// eligible accounts, worked out as a thread's are). Nothing is written
    /// to `keys.db`; the seat goes when what this returns is dropped.
    pub fn open_ephemeral_seat(self: &Arc<Self>, harness: &str, reach: SeatReach, now: Millis) -> Result<EphemeralSeat, String> {
        self.open_ephemeral_seat_for(harness, reach, now, None, None)
    }

    /// [`Tokens::open_ephemeral_seat`], its usage counted to `project` and
    /// `role` (a thread's question to another model, `consult_model`, is
    /// its project's and role's work). The seat is still the job's own: a
    /// thread of its own with no row, so nothing is written for it and no
    /// thread's own seat or binding is touched.
    pub fn open_ephemeral_seat_for(self: &Arc<Self>, harness: &str, reach: SeatReach, now: Millis, project: Option<ProjectId>, role: Option<RoleId>) -> Result<EphemeralSeat, String> {
        let token = random_hex(32)?;
        let thread: ThreadId = self.ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner).id(now);
        let seat = Seat {
            thread: thread.clone(),
            role,
            project,
            harness: Some(harness.to_owned()),
            root: reach.root,
            compartment: reach.compartment,
            eligible: Some(reach.eligible),
            turn: None,
            prefer: reach.prefer,
        };
        self.ephemeral.write().unwrap_or_else(std::sync::PoisonError::into_inner).insert(token.clone(), seat);
        Ok(EphemeralSeat { tokens: self.clone(), token, thread, gone: None })
    }

    /// Whether `thread` is a system job's seat, open now or lately gone: it
    /// has no row, and nothing is ever written for it.
    pub fn was_ephemeral(&self, thread: &ThreadId) -> bool {
        self.is_ephemeral(thread) || self.ended_ephemeral.read().unwrap_or_else(std::sync::PoisonError::into_inner).1.contains(thread)
    }

    /// Whether `thread` is a system job's seat ([`Tokens::open_ephemeral_seat`])
    /// that is still open: it has no row, and nothing is written for it.
    pub fn is_ephemeral(&self, thread: &ThreadId) -> bool {
        self.ephemeral.read().unwrap_or_else(std::sync::PoisonError::into_inner).values().any(|seat| &seat.thread == thread)
    }

    /// The thread's token, made the first time it is asked for.
    pub fn for_thread(&self, thread: &ThreadId, now: Millis) -> Result<String, String> {
        if let Some(token) = self.by_thread.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(thread) {
            return Ok(token.clone());
        }
        let mut by_thread = self.by_thread.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(token) = by_thread.get(thread) {
            return Ok(token.clone());
        }
        let token = random_hex(32)?;
        self.keys.put_token(thread, &token, now)?;
        // Written over whatever row a refused drop left.
        self.undropped().remove(thread);
        self.by_token.write().unwrap_or_else(std::sync::PoisonError::into_inner).insert(token.clone(), thread.clone());
        by_thread.insert(thread.clone(), token.clone());
        Ok(token)
    }

    /// Whether a token has been made for the thread.
    pub fn has(&self, thread: &ThreadId) -> bool {
        self.by_thread.read().unwrap_or_else(std::sync::PoisonError::into_inner).contains_key(thread)
    }

    /// The thread a token was made for, whatever has become of the thread.
    pub fn thread_of(&self, token: &str) -> Option<ThreadId> {
        self.by_token.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(token).cloned()
    }

    /// Takes a thread's token away, so that nobody has it: the node that
    /// held it was unpaired. The thread gets a new one when it next runs.
    /// Refused by `keys.db`, it is taken no longer all the same, and dropped
    /// from there later ([`Tokens::drop_as_it_thaws`]).
    pub fn forget(&self, thread: &ThreadId) -> Result<(), String> {
        self.forget_each(std::slice::from_ref(thread))
    }

    /// [`Tokens::forget`] for each of `threads`, dropped from `keys.db` in
    /// one write.
    fn forget_each(&self, threads: &[ThreadId]) -> Result<(), String> {
        for thread in threads {
            self.revoke_thread_leases(thread);
        }
        let mut by_thread = self.by_thread.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut taken = Vec::new();
        // Let go of before the disk is written: every model request reads it.
        let mut by_token = self.by_token.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        for thread in threads {
            let Some(token) = by_thread.remove(thread) else { continue };
            by_token.remove(&token);
            taken.push(thread.clone());
        }
        drop(by_token);
        if taken.is_empty() {
            return Ok(());
        }
        // Held until the rows are dropped: a token made meanwhile would lose
        // its own.
        let dropped = self.keys.drop_tokens(&taken);
        if let Err(why) = &dropped {
            for thread in &taken {
                eprintln!("pill-hub: the token taken from thread {thread} is not dropped from disk yet: {why}");
            }
            self.undropped().extend(taken);
        }
        drop(by_thread);
        self.stir(true);
        dropped
    }

    /// As the hub starts, before anything is told of a token: takes away each
    /// one `keys.db` still has that was to go with the machine it was on
    /// ([`left_behind`]). Its drop was refused as a move copied the file and
    /// was owed in memory alone ([`Tokens::undropped`]), so a hub started
    /// again, or the one the copy became, would have it back; or the hub
    /// stopped before it dropped it. Says how many.
    pub(crate) async fn drop_left_behind(&self, record: &crate::record::Record, transcripts: &Transcripts) -> Result<usize, String> {
        let noted: Vec<(ThreadId, Noted)> = {
            let by_thread = self.by_thread.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            by_thread.keys().filter_map(|thread| Some((thread.clone(), Noted::of(transcripts.view(thread)?)?))).collect()
        };
        if noted.is_empty() {
            return Ok(0);
        }
        let left = record.read(move |store| left_behind(store, noted)).await.map_err(|err| err.to_string())?;
        if left.is_empty() {
            return Ok(0);
        }
        // One refused is owed again, and said.
        let _ = self.forget_each(&left);
        Ok(left.len())
    }

    fn undropped(&self) -> std::sync::MutexGuard<'_, HashSet<ThreadId>> {
        self.undropped.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Drops from `keys.db` each token [`Tokens::forget`] could not, every
    /// time a move's copy is called off; it ends once this copy is demoted
    /// or its record gone. `thaws` is taken as this is called, so none after
    /// is missed.
    pub(crate) async fn drop_as_it_thaws(self: Arc<Self>, mut thaws: crate::record::Thaws) {
        while thaws.next().await {
            self.drop_undropped();
        }
    }

    /// Waits for a move to demote this copy, then ends what is served of
    /// every token here: whoever waits for a thread's wake looks again, and
    /// `ask_again` is told each thread, so the gateway lets go of an answer
    /// it holds from before. Returns with nothing done where the record is
    /// gone first. A hub started as such a copy needs none of it: nothing
    /// waits, and a gateway says what it holds as it connects, and is
    /// answered anew ([`Tokens::whose_asks`]).
    pub(crate) async fn end_once_demoted(self: Arc<Self>, mut thaws: crate::record::Thaws, ask_again: impl Fn(&ThreadId)) {
        while thaws.next().await {}
        if !self.keys.is_demoted() {
            return;
        }
        let mut threads: HashSet<ThreadId> = self.by_thread.read().unwrap_or_else(std::sync::PoisonError::into_inner).keys().cloned().collect();
        threads.extend(self.ephemeral.read().unwrap_or_else(std::sync::PoisonError::into_inner).values().map(|seat| seat.thread.clone()));
        self.stir(true);
        for thread in &threads {
            ask_again(thread);
        }
    }

    /// Those `keys.db` refuses again wait for the next thaw. `by_thread` is
    /// held throughout: one [`Tokens::forget`] was refused just before the
    /// thaw is among them, and none has a token made since. All go in one
    /// write, so whoever asks for a token waits for that one alone.
    fn drop_undropped(&self) {
        let _by_thread = self.by_thread.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        let owed: Vec<ThreadId> = self.undropped().iter().cloned().collect();
        if owed.is_empty() {
            return;
        }
        match self.keys.drop_tokens(&owed) {
            Ok(()) => self.undropped().clear(),
            Err(why) => eprintln!("pill-hub: the tokens taken from {} threads are still not dropped from disk: {why}", owed.len()),
        }
    }

    /// The thread's row changed, or what reaches it: keep what the gateway
    /// is told of it. Says whether that changed what a model request is
    /// answered: a turn of the thread began or ended, it is in another role
    /// or project, or other accounts reach it. A gateway that holds the old
    /// answer is then told to ask again. What its node said of it is kept:
    /// a turn of the record's ending leaves the work it left going served.
    pub fn seat(&self, row: &Thread, reach: SeatReach) -> bool {
        let mut seats = self.seats.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        seats.seated(&row.id);
        let before = seats.wake_stands(&row.id);
        let (answer, archived) = Self::seat_in(&mut seats, row, reach);
        let ended = before.ends_a_wait(seats.wake_stands(&row.id));
        drop(seats);
        self.archived_now(&row.id, archived);
        self.stir(ended);
        answer
    }

    /// Archived just now: every slot's lease goes with it, a draining one
    /// too. Taken with the seats let go.
    fn archived_now(&self, thread: &ThreadId, archived: bool) {
        if archived {
            self.revoke_thread_leases(thread);
        }
    }

    /// A generation to seat by, taken before the record is read for a
    /// seating done off the runner's loop ([`Tokens::seat_unless_newer`]).
    pub fn seat_generation(&self) -> u64 {
        let mut seats = self.seats.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        seats.generation += 1;
        seats.generation
    }

    /// [`Tokens::seat`] for a row read after `generation` was taken, unless
    /// the thread was seated or ended since by a read of its own: that one
    /// read the record later, and stands. None when it was left as it is.
    pub fn seat_unless_newer(&self, row: &Thread, reach: SeatReach, generation: u64) -> Option<bool> {
        let mut seats = self.seats.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        if seats.seated_at.get(&row.id).is_some_and(|at| *at > generation) {
            return None;
        }
        seats.seated_at.insert(row.id.clone(), generation);
        let before = seats.wake_stands(&row.id);
        let (answer, archived) = Self::seat_in(&mut seats, row, reach);
        let ended = before.ends_a_wait(seats.wake_stands(&row.id));
        drop(seats);
        self.archived_now(&row.id, archived);
        self.stir(ended);
        Some(answer)
    }

    /// Seats a row under the seats' lock: whether a model request is
    /// answered differently now, and whether it was archived just now (its
    /// leases to be revoked once the lock is let go).
    fn seat_in(seats: &mut Seats, row: &Thread, reach: SeatReach) -> (bool, bool) {
        let ended = row.state == ThreadState::Archived;
        let seat = SeatNow {
            role: row.role.clone(),
            project: row.project.clone(),
            harness: row.harness.clone(),
            root: reach.root,
            compartment: reach.compartment,
            eligible: reach.eligible,
            prefer: reach.prefer,
            ended,
            parked: row.state == ThreadState::Parked,
            held: reach.held,
            running: row.state == ThreadState::Running,
            turn: (row.state == ThreadState::Running).then(|| row.turn.clone()).flatten(),
        };
        let before = seats.open(&row.id);
        let was_ended = seats.rows.get(&row.id).is_some_and(|seat| seat.ended);
        let changed = seats.rows.get(&row.id) != Some(&seat);
        let parked = seat.parked;
        // A turn of the record's that ended cleanly leaves its grace; a turn
        // opening, or the thread ended, parked or held, ends one.
        let was_running = seats.rows.get(&row.id).is_some_and(|seat| seat.running);
        // A turn of the record's opening is not the one the hub refused.
        if seat.running && !was_running {
            seats.no_side_grace.remove(&row.id);
        }
        if seat.running || seat.ended || seat.parked || seat.held {
            seats.side_grace.remove(&row.id);
        } else if was_running && !seats.refused_running.contains_key(&row.id) && !seats.no_side_grace.contains(&row.id) {
            seats.side_grace.insert(row.id.clone(), Instant::now() + Duration::from_millis(POST_TURN_SIDE_GRACE_MS));
        }
        seats.rows.insert(row.id.clone(), seat);
        // A parked thread's node is told to end it: nothing it ran or held,
        // nor a compaction of the hub's own, opens it as it is taken up again.
        if parked {
            seats.holds_work.remove(&row.id);
            seats.holds_background.remove(&row.id);
            seats.unconfirmed.remove(&row.id);
            seats.hub_compacts.remove(&row.id);
        }
        // An archived thread's work is over for good; one that comes back
        // (unarchived) starts with none: nothing said before opens it.
        if ended || was_ended {
            seats.holds_work.remove(&row.id);
            seats.holds_background.remove(&row.id);
            seats.unconfirmed.remove(&row.id);
            seats.refused_running.remove(&row.id);
            seats.node_said.remove(&row.id);
            seats.side_grace.remove(&row.id);
            seats.no_side_grace.remove(&row.id);
            seats.hub_compacts.remove(&row.id);
        }
        (changed || before != seats.open(&row.id), ended && !was_ended)
    }

    /// The thread is gone from the record (removed): its token ends as an
    /// archived thread's does, and nothing said of it opens it again. True
    /// when it was not ended already.
    pub fn end(&self, thread: &ThreadId) -> bool {
        self.revoke_thread_leases(thread);
        let mut seats = self.seats.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        seats.seated(thread);
        let before = seats.wake_stands(thread);
        seats.holds_work.remove(thread);
        seats.holds_background.remove(thread);
        seats.unconfirmed.remove(thread);
        seats.refused_running.remove(thread);
        seats.node_said.remove(thread);
        seats.side_grace.remove(thread);
        seats.no_side_grace.remove(thread);
        seats.hub_compacts.remove(thread);
        let ended = match seats.rows.get_mut(thread) {
            Some(seat) if seat.ended => false,
            Some(seat) => {
                seat.ended = true;
                seat.running = false;
                seat.turn = None;
                true
            }
            // Never seated: a token made for it is still nobody's now.
            None => false,
        };
        let ends_a_wait = before.ends_a_wait(seats.wake_stands(thread));
        drop(seats);
        self.stir(ends_a_wait);
        ended
    }

    /// The thread's node says whether it runs a turn in the thread, or holds
    /// work of its harness in the background, with no turn of the record's
    /// open: either keeps the thread's token served. True when that changed
    /// whether it is: the gateway is then told to ask again.
    #[cfg(test)]
    pub(crate) fn set_holds_work(&self, thread: &ThreadId, holds: bool) -> bool {
        let mut seats = self.seats.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        seats.unconfirmed.remove(thread);
        seats.mark(thread, holds, |seats| &mut seats.holds_work)
    }

    /// The hub hands the thread a compaction of its own between turns
    /// (`compacts`), or that one is over: its requests are served from
    /// before its node hears of it until it ends, though the record has no
    /// turn open for it and the thread may start no new work (it waits on a
    /// blocking ask of its own, say). A turn of it refused or stopped ends
    /// that too ([`Tokens::refuse_node_turn`]). True when that changed
    /// whether the token is served: the gateway is then told to ask again.
    pub(crate) fn set_hub_compacts(&self, thread: &ThreadId, compacts: bool) -> bool {
        let mut seats = self.seats.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = seats.wake_stands(thread);
        let changed = seats.mark(thread, compacts, |seats| &mut seats.hub_compacts);
        let ended = before.ends_a_wait(seats.wake_stands(thread));
        drop(seats);
        self.stir(ended);
        changed
    }

    /// What the thread's node says of it now (a [`wire::StateFrame`] from
    /// the node or sandbox link holding it), taken at once as it is read:
    /// a turn it runs keeps the token served unless the hub refused or
    /// stopped that turn ([`Tokens::refuse_node_turn`]); warm, work it
    /// holds in the background does, and a refusal is over; asleep, nothing
    /// does, and a refusal is over. Its word is in, so it no longer waits
    /// on a reconnection ([`Tokens::await_word`]). `holds_background`, work
    /// of any kind, opens nothing by itself: it is kept for
    /// [`Tokens::whose_asks_wait`]. Of a parked thread, which its node is
    /// told to end, what it runs or holds is not kept: said late, it would
    /// open the thread as it is taken up again. True when that changed
    /// whether the token is served: the gateway is then told to ask again.
    pub fn note_node_state(&self, thread: &ThreadId, state: wire::LiveState, holds_work: bool, holds_background: bool) -> bool {
        self.note_node_state_at(thread, state, 0, holds_work, holds_background)
    }

    /// [`Tokens::note_node_state`], said once the node had given the thread's
    /// piece `last_seq` ([`wire::StateFrame::last_seq`]; 0: not told).
    pub fn note_node_state_at(&self, thread: &ThreadId, state: wire::LiveState, last_seq: u64, holds_work: bool, holds_background: bool) -> bool {
        let mut seats = self.seats.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = seats.wake_stands(thread);
        // An ended thread keeps no word: one that comes back starts with none.
        if !seats.rows.get(thread).is_some_and(|seat| seat.ended) {
            seats.node_said.insert(thread.clone(), (state, last_seq));
        }
        let works = match state {
            wire::LiveState::Running => !seats.refused_running.contains_key(thread),
            wire::LiveState::Warm => {
                seats.refused_running.remove(thread);
                holds_work
            }
            wire::LiveState::Asleep => {
                seats.refused_running.remove(thread);
                false
            }
        };
        let parked = seats.rows.get(thread).is_some_and(|seat| seat.parked);
        seats.unconfirmed.remove(thread);
        seats.mark(thread, holds_background && !parked && state != wire::LiveState::Asleep, |seats| &mut seats.holds_background);
        let changed = seats.mark(thread, works && !parked, |seats| &mut seats.holds_work);
        let ended = before.ends_a_wait(seats.wake_stands(thread));
        drop(seats);
        self.stir(ended);
        changed
    }

    /// The hub refused or stopped the turn the thread's node runs, begun at
    /// piece `started`: what the node said it runs is kept open no longer,
    /// and what it says next opens nothing until it says it runs none
    /// ([`Tokens::note_node_state`]), that turn ends ([`Tokens::lift_refusal`])
    /// or the record gives it a turn ([`Tokens::clear_refused_running`]).
    ///
    /// Only while its node's last word is that it runs a turn, or it has said
    /// nothing yet (its word, to come, settles it): a node that already said
    /// it runs none (warm or asleep) runs nothing to refuse, and says nothing
    /// more to lift a latch set now. So a stop racing the node's own end, an
    /// "over" end of a turn its node shows none of, or a warm frame read
    /// before the runner got here never closes the background work its node
    /// holds, nor refuses the wake it runs next (B50 R2). Either way that
    /// turn's end leaves no post-turn grace. An ended thread is marked with
    /// nothing. True when that changed whether the token is served.
    pub fn refuse_node_turn(&self, thread: &ThreadId, started: u64) -> bool {
        self.refuse(thread, started, false)
    }

    /// [`Tokens::refuse_node_turn`] of a turn whose start is read and whose
    /// end is not. The node's last word that it runs none may be from before
    /// that start, its word that it runs one still to come (the two travel
    /// apart): it then says nothing of this turn, and the refusal latches.
    /// The word to come would else open what was refused. This turn's end,
    /// still to come, lets go of it ([`Tokens::lift_refusal`]), whatever its
    /// node says or does not say: so never for one that has ended, which a
    /// node may never have said it ran.
    pub fn refuse_open_turn(&self, thread: &ThreadId, started: u64) -> bool {
        self.refuse(thread, started, true)
    }

    fn refuse(&self, thread: &ThreadId, started: u64, open: bool) -> bool {
        let mut seats = self.seats.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = seats.wake_stands(thread);
        let ended = seats.rows.get(thread).is_some_and(|seat| seat.ended);
        if !ended {
            // Nor does its end, whenever the record ends it.
            seats.no_side_grace.insert(thread.clone());
        }
        // A turn refused or stopped leaves no grace behind it, and is served
        // no longer where it is the hub's own compaction.
        seats.side_grace.remove(thread);
        let compacted = seats.mark(thread, false, |seats| &mut seats.hub_compacts);
        let runs = seats.node_said.get(thread).is_none_or(|(said, last_seq)| *said == wire::LiveState::Running || (open && *last_seq != 0 && *last_seq < started));
        let changed = runs && {
            if !ended {
                seats.refused_running.insert(thread.clone(), started);
            }
            seats.unconfirmed.remove(thread);
            seats.holds_background.remove(thread);
            seats.mark(thread, false, |seats| &mut seats.holds_work)
        };
        let ends_a_wait = before.ends_a_wait(seats.wake_stands(thread));
        drop(seats);
        self.stir(ends_a_wait);
        changed || compacted
    }

    /// The turn of the thread's node that ended at piece `ended` is over: a
    /// refusal of it, or of any turn begun before that end, is let go of, so
    /// a latch its node's word never lifted (a frame lost, or never sent
    /// once the turn was over) does not outlive the turn it was set for. A
    /// refusal of a turn begun after that end stands. Its end still leaves
    /// no post-turn grace. True when a refusal was let go of.
    pub fn lift_refusal(&self, thread: &ThreadId, ended: u64) -> bool {
        let mut seats = self.seats.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        if seats.refused_running.get(thread).is_some_and(|started| *started < ended) {
            seats.refused_running.remove(thread);
            return true;
        }
        false
    }

    /// The record admitted or sent the thread a turn, or it is gone: a turn
    /// its node says it runs is served again, and that turn's clean end
    /// leaves its grace.
    pub fn clear_refused_running(&self, thread: &ThreadId) {
        let mut seats = self.seats.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        seats.refused_running.remove(thread);
        seats.no_side_grace.remove(thread);
    }

    /// Whether the thread's node said it runs a turn in it or holds work of
    /// its harness in the background, as last taken.
    pub fn holds_work(&self, thread: &ThreadId) -> bool {
        self.seats.read().unwrap_or_else(std::sync::PoisonError::into_inner).holds_work.contains(thread)
    }

    /// Whether the hub refused or stopped the turn the thread's node runs,
    /// and the node has not said since that it runs none.
    #[cfg(test)]
    pub(crate) fn is_refused_running(&self, thread: &ThreadId) -> bool {
        self.seats.read().unwrap_or_else(std::sync::PoisonError::into_inner).refused_running.contains_key(thread)
    }

    /// The node that held these threads is gone for good: what it said they
    /// hold is let go. Gives the threads whose token is served no longer.
    /// A link that only drops for a moment lets go of nothing: the harness
    /// there keeps working, and asks the model with the thread's token. A
    /// turn the hub refused stays refused ([`Tokens::refuse_node_turn`]):
    /// back, what the node says it runs opens nothing until it runs none.
    pub fn clear_holds_work_for<'a>(&self, threads: impl IntoIterator<Item = &'a ThreadId>) -> Vec<ThreadId> {
        let mut seats = self.seats.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut ended = false;
        let closed = threads
            .into_iter()
            .filter(|thread| {
                let before = seats.wake_stands(thread);
                seats.unconfirmed.remove(*thread);
                seats.holds_background.remove(*thread);
                let closed = seats.mark(thread, false, |seats| &mut seats.holds_work);
                ended |= before.ends_a_wait(seats.wake_stands(thread));
                closed
            })
            .cloned()
            .collect();
        drop(seats);
        self.stir(ended);
        closed
    }

    /// The node holding these threads came back (reconnection `epoch`): of
    /// those it said hold work, each is kept served until the node says
    /// again what it holds ([`Tokens::note_node_state`]), or until
    /// [`Tokens::clear_unconfirmed`] for this reconnection finds it has not.
    /// Gives how many wait on its word from this reconnection. A thread
    /// already waiting on a later one is left to it: an older connection's
    /// coming back, taken late, never puts a newer one's wait back.
    pub fn await_word<'a>(&self, threads: impl IntoIterator<Item = &'a ThreadId>, epoch: u64) -> usize {
        let mut seats = self.seats.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut waiting = 0;
        for thread in threads {
            if !seats.holds_work.contains(thread) && !seats.holds_background.contains(thread) {
                continue;
            }
            match seats.unconfirmed.get_mut(thread) {
                Some(at) if *at >= epoch => {}
                Some(at) => {
                    *at = epoch;
                    waiting += 1;
                }
                None => {
                    seats.unconfirmed.insert(thread.clone(), epoch);
                    waiting += 1;
                }
            }
        }
        waiting
    }

    /// The node that came back at reconnection `epoch` has said again what
    /// its threads hold: those it said nothing of hold nothing it knows of
    /// (its harness went with a restart, or the thread was let go there).
    /// Their work is let go. Gives the threads whose token is served no
    /// longer. A thread waiting on a later reconnection is left to that one.
    pub fn clear_unconfirmed(&self, epoch: u64) -> Vec<ThreadId> {
        let mut seats = self.seats.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        let silent: Vec<ThreadId> = seats.unconfirmed.iter().filter(|(_, at)| **at == epoch).map(|(thread, _)| thread.clone()).collect();
        let mut ended = false;
        let closed = silent
            .into_iter()
            .filter(|thread| {
                let before = seats.wake_stands(thread);
                seats.unconfirmed.remove(thread);
                seats.holds_background.remove(thread);
                let closed = seats.mark(thread, false, |seats| &mut seats.holds_work);
                ended |= before.ends_a_wait(seats.wake_stands(thread));
                closed
            })
            .collect();
        drop(seats);
        self.stir(ended);
        closed
    }

    /// Whether the node holding the thread came back and has not yet said
    /// again what it holds ([`Tokens::await_word`]).
    #[cfg(test)]
    pub(crate) fn awaits_word(&self, thread: &ThreadId) -> bool {
        self.seats.read().unwrap_or_else(std::sync::PoisonError::into_inner).unconfirmed.contains_key(thread)
    }

    /// Whose a token is, as things are now. On a copy a hub move left, closed
    /// for whoever it is ([`Tokens::left_by_a_move`]).
    pub fn whose_now(&self, token: &str) -> Whose {
        self.left_by_a_move(self.whose_here(token))
    }

    fn whose_here(&self, token: &str) -> Whose {
        let Some(thread) = self.thread_of(token) else {
            return Whose::Unknown;
        };
        match self.seats.read().unwrap_or_else(std::sync::PoisonError::into_inner).rows.get(&thread) {
            // The hub made a token for it, and no row of it is left.
            None => Whose::Ended(thread),
            Some(seat) if seat.ended => Whose::Ended(thread),
            Some(seat) => Whose::Thread(seat.seat(thread)),
        }
    }

    /// Nothing is served on a copy a hub move left: its threads' turns run on
    /// the hub it moved to, which has the same tokens. None can be taken away
    /// here (`keys.db` refuses it, and no runner is there to ask it), so each
    /// is closed for as long as the copy is there, one whose thread left its
    /// machine with a turn open among them. Looked at once the answer is
    /// made, so none made before the demotion is given after it.
    fn left_by_a_move(&self, whose: Whose) -> Whose {
        match whose {
            Whose::Thread(seat) | Whose::SideGrace(seat) if self.keys.is_demoted() => Whose::Closed(seat.thread),
            whose => whose,
        }
    }

    /// Whose a token is for a model request: its thread's, while it has work
    /// going ([`Tokens::turn_open`]); closed, between turns, and on a copy a
    /// hub move left ([`Tokens::left_by_a_move`]).
    pub fn whose_asks(&self, token: &str) -> Whose {
        self.left_by_a_move(self.whose_asks_here(token))
    }

    fn whose_asks_here(&self, token: &str) -> Whose {
        if let Some(seat) = self.ephemeral.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(token) {
            return Whose::Thread(seat.clone());
        }
        if let Some(whose) = self.whose_lease(token) {
            return whose;
        }
        let Some(thread) = self.thread_of(token) else {
            return Whose::Unknown;
        };
        let seats = self.seats.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        match seats.rows.get(&thread) {
            None => Whose::Ended(thread),
            Some(seat) if seat.ended => Whose::Ended(thread),
            // Closed, but its turn ended cleanly a moment ago: a side
            // request alone (the gateway checks which it is).
            Some(seat) if !seats.open(&thread) && seats.in_side_grace(&thread, Instant::now()) => Whose::SideGrace(seat.seat(thread)),
            Some(_) if !seats.open(&thread) => Whose::Closed(thread),
            Some(seat) => Whose::Thread(seat.seat(thread)),
        }
    }

    /// [`Tokens::whose_asks`] for a model request about to be refused: a
    /// thread closed (in its post-turn grace or past it) that may wake by
    /// itself at any moment ([`Tokens::may_wake`]) is waited for, up to
    /// `wait`, and answered the moment its seat opens or it may wake no
    /// longer. Every other token is answered at once.
    pub async fn whose_asks_wait(&self, token: &str, wait: Duration) -> Whose {
        let until = tokio::time::Instant::now() + wait;
        loop {
            // Listening before looking: a change in between wakes it still.
            let changed = self.seats_changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            let whose = self.whose_asks(token);
            if !matches!(whose, Whose::Closed(_) | Whose::SideGrace(_)) {
                return whose;
            }
            // Asked again: the word that ended its background work may have
            // opened its seat too, after the look above.
            if !self.may_wake(token) || tokio::time::timeout_at(until, changed).await.is_err() {
                return self.whose_asks(token);
            }
        }
    }

    /// Whether a closed token's thread may wake by itself at any moment
    /// ([`Seats::may_wake`]). Of a slot's lease, only the foreground's while
    /// it holds: a stale or lapsed one is never served again. None on a copy
    /// a hub move left, where no thread wakes.
    fn may_wake(&self, token: &str) -> bool {
        if self.keys.is_demoted() {
            return false;
        }
        let lease = {
            let leases = self.leases.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            leases.by_token.get(token).map(|lease| {
                let fence = leases.fences.get(&lease.thread).copied().unwrap_or(0);
                let holds = lease.role == LeaseRole::Foreground && lease.generation >= fence && lease.expires_at.is_none_or(|at| at > Instant::now());
                (lease.thread.clone(), holds)
            })
        };
        let thread = match lease {
            Some((_, false)) => return false,
            Some((thread, true)) => Some(thread),
            None => self.thread_of(token),
        };
        thread.is_some_and(|thread| self.seats.read().unwrap_or_else(std::sync::PoisonError::into_inner).may_wake(&thread))
    }

    /// Ends the thread's post-turn grace as if its time were up.
    #[cfg(test)]
    pub(crate) fn end_side_grace_now(&self, thread: &ThreadId) {
        let mut seats = self.seats.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(until) = seats.side_grace.get_mut(thread) {
            *until = Instant::now();
        }
    }

    /// Whether a thread's token is good for model requests now: the record
    /// has a turn open for it, or its node runs one or holds work for it in
    /// the background; and it is neither archived nor parked. Never on a copy
    /// of the hub a move left, which serves no token ([`Tokens::whose_asks`]).
    pub fn turn_open(&self, thread: &ThreadId) -> bool {
        !self.keys.is_demoted() && self.seats.read().unwrap_or_else(std::sync::PoisonError::into_inner).open(thread)
    }

    /// The caller a token speaks as on the local socket: its thread, while
    /// the thread has not ended.
    pub fn caller(&self, token: &str) -> Option<ThreadId> {
        match self.whose_now(token) {
            Whose::Thread(seat) => Some(seat.thread),
            // The post-turn grace is the gateway's alone, for a side request
            // to a model: never a caller of the hub's tools.
            Whose::SideGrace(_) | Whose::Ended(_) | Whose::Closed(_) | Whose::Unknown | Whose::Away => None,
        }
    }
}

/// The token of a thread's slot ([`Tokens::slot_token`]): one way from the
/// thread's own token, its slot and its harness (by id).
fn derived_slot_token(base: &str, slot_id: &str, harness: &str) -> String {
    use sha2::Digest;
    let mut hasher = sha2::Sha256::new();
    hasher.update(b"pill-slot-lease-v1\0");
    hasher.update(base.as_bytes());
    hasher.update(b"\0");
    hasher.update(slot_id.as_bytes());
    hasher.update(b"\0");
    hasher.update(pill_proto::api::harness_id(harness).as_bytes());
    hex(&hasher.finalize())
}

impl Threads for Tokens {
    fn whose<'a>(&'a self, token: &'a str) -> Fut<'a, Whose> {
        Box::pin(async move { self.whose_asks(token) })
    }

    fn woken<'a>(&'a self, token: &'a str, _said: Whose) -> Fut<'a, Whose> {
        Box::pin(self.whose_asks_wait(token, WAKE_WAIT))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reach::tests::row;
    use std::sync::Mutex;

    /// A thread with a token, seated in `state`.
    fn seated(tokens: &Tokens, state: ThreadState) -> (ThreadId, String) {
        let thread: ThreadId = pill_proto::IdGen::new().id(1_900_000_000_000);
        let token = tokens.for_thread(&thread, 1_900_000_000_000).unwrap();
        tokens.seat(&row(&thread, state), SeatReach::default());
        (thread, token)
    }

    /// The background seating racing a named reseat on the runner's loop
    /// (Review 1 P2-1): its rows are seated and told on the loop after the
    /// named one, so an older read of a thread is never seated over the
    /// newer one nor told to the gateway after it, and the newer binding
    /// stands in both.
    #[test]
    fn a_stale_full_reseat_after_a_newer_named_one_leaves_the_newer_in_tokens_and_gateway() {
        let (tokens, dir) = tokens("reseat-race");
        let (thread, token) = seated(&tokens, ThreadState::Running);
        let other: ThreadId = pill_proto::IdGen::new().id(1_900_000_000_700);
        // What the gateway was told, in order: (thread, archived).
        let mut gateway: Vec<(ThreadId, bool)> = Vec::new();
        // The seating task takes its generation and reads every thread:
        // `thread` running then, on the old account.
        let generation = tokens.seat_generation();
        let old = SeatReach { eligible: vec!["old-account".into()], ..SeatReach::default() };
        let read = vec![(row(&thread, ThreadState::Running), old.clone()), (row(&other, ThreadState::Running), old)];
        // Meanwhile the loop seats `thread` from a newer read, archived, and
        // tells the gateway at once.
        let archived = row(&thread, ThreadState::Archived);
        let new = SeatReach { eligible: vec!["new-account".into()], ..SeatReach::default() };
        assert!(tokens.seat(&archived, new));
        gateway.push((thread.clone(), true));
        // The read comes back to the loop after: only what nothing seated
        // since is seated and told.
        for row in crate::reach::seat_unless_newer(&tokens, read, generation) {
            gateway.push((row.id.clone(), row.state == ThreadState::Archived));
        }
        assert_eq!(gateway, vec![(thread.clone(), true), (other.clone(), false)], "the stale read of the archived thread is never told");
        assert_eq!(gateway.iter().rev().find(|(id, _)| id == &thread), Some(&(thread.clone(), true)), "the gateway's last word on it is the newer");
        assert_eq!(tokens.whose_asks(&token), Whose::Ended(thread.clone()), "and its token stays ended");
        assert!(tokens.turn_open(&other));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A seating of every thread read off the runner's loop never takes
    /// back what a later read of a thread seated: an archived thread its
    /// older read still had live stays ended; one nothing seated since is
    /// seated as it read.
    #[test]
    fn an_older_seating_of_every_thread_never_takes_back_a_newer_one() {
        let (tokens, dir) = tokens("unless-newer");
        let (thread, token) = seated(&tokens, ThreadState::Warm);
        let other: ThreadId = pill_proto::IdGen::new().id(1_900_000_000_500);
        let generation = tokens.seat_generation();
        // Seated since, by the runner's own read: archived.
        assert!(tokens.seat(&row(&thread, ThreadState::Archived), SeatReach::default()));
        // The older read had it running; it is left as the newer said.
        assert_eq!(tokens.seat_unless_newer(&row(&thread, ThreadState::Running), SeatReach::default(), generation), None);
        assert_eq!(tokens.whose_asks(&token), Whose::Ended(thread.clone()));
        // Nothing seated the other since: it is seated as read.
        assert_eq!(tokens.seat_unless_newer(&row(&other, ThreadState::Running), SeatReach::default(), generation), Some(true));
        assert!(tokens.turn_open(&other));
        // An older seating still after that one leaves it as the newer had it.
        let older = generation - 1;
        assert_eq!(tokens.seat_unless_newer(&row(&other, ThreadState::Warm), SeatReach::default(), older), None);
        assert!(tokens.turn_open(&other));
        // A thread ended (gone from the record) since is never seated again.
        let next = tokens.seat_generation();
        assert!(tokens.end(&other));
        assert_eq!(tokens.seat_unless_newer(&row(&other, ThreadState::Running), SeatReach::default(), next), None);
        assert!(!tokens.turn_open(&other));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Between turns a thread's token is refused as closed (never as no
    /// thread's), unless its node holds work for it in the background:
    /// served while that lasts, closed again the moment it is over. An
    /// archived thread has ended, whatever its node said.
    #[test]
    fn work_held_in_the_background_keeps_a_warm_threads_token_served() {
        let (tokens, dir) = tokens("holds");
        let (thread, token) = seated(&tokens, ThreadState::Warm);
        assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()), "idle between turns");
        assert!(!tokens.turn_open(&thread));
        assert!(matches!(tokens.whose_now(&token), Whose::Thread(_)), "still a caller of the hub's tools");

        assert!(tokens.set_holds_work(&thread, true), "opened: the gateway is told to ask again");
        assert!(!tokens.set_holds_work(&thread, true), "said again, nothing changes");
        assert!(matches!(tokens.whose_asks(&token), Whose::Thread(seat) if seat.thread == thread));
        assert!(tokens.turn_open(&thread));
        // A turn of the record's begins and ends meanwhile: the work its
        // node holds is not forgotten with it.
        tokens.seat(&row(&thread, ThreadState::Running), SeatReach::default());
        assert!(tokens.turn_open(&thread));
        tokens.seat(&row(&thread, ThreadState::Warm), SeatReach::default());
        assert!(tokens.turn_open(&thread), "the turn ended, the work it left goes on");

        assert!(tokens.set_holds_work(&thread, false), "closed: the gateway is told to ask again");
        assert!(
            matches!(tokens.whose_asks(&token), Whose::SideGrace(seat) if seat.thread == thread),
            "its record turn ended cleanly a moment ago: a side request alone"
        );
        assert!(!tokens.turn_open(&thread));
        tokens.end_side_grace_now(&thread);
        assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()));

        // Parked: closed whatever its node says; archived: ended.
        tokens.set_holds_work(&thread, true);
        assert!(tokens.seat(&row(&thread, ThreadState::Parked), SeatReach::default()));
        assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()));
        assert!(tokens.seat(&row(&thread, ThreadState::Archived), SeatReach::default()));
        assert_eq!(tokens.whose_asks(&token), Whose::Ended(thread.clone()));
        assert!(!tokens.turn_open(&thread));
        assert!(!tokens.set_holds_work(&thread, true), "an ended thread opens for nothing");
        assert_eq!(tokens.whose_asks(&token), Whose::Ended(thread.clone()));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The gateway is told the turn the record has open (N4: each request's
    /// record names it): a new turn is a change it is told to ask again
    /// about, and between turns, or once the thread ends, no turn is named.
    #[test]
    fn the_turn_open_is_said_and_a_new_one_asks_again() {
        let (tokens, dir) = tokens("turn");
        let (thread, token) = seated(&tokens, ThreadState::Warm);
        let mut ids = pill_proto::IdGen::new();
        let (first, second): (TurnId, TurnId) = (ids.id(1_900_000_000_001), ids.id(1_900_000_000_002));
        let running = |turn: &TurnId| Thread { turn: Some(turn.clone()), ..row(&thread, ThreadState::Running) };
        let turn_said = |tokens: &Tokens| match tokens.whose_asks(&token) {
            Whose::Thread(seat) => seat.turn,
            other => panic!("served: {other:?}"),
        };
        assert!(tokens.seat(&running(&first), SeatReach::default()));
        assert_eq!(turn_said(&tokens), Some(first.clone()));
        assert!(!tokens.seat(&running(&first), SeatReach::default()), "the same turn again: nothing to ask again");
        assert!(tokens.seat(&running(&second), SeatReach::default()), "the next turn: asked again");
        assert_eq!(turn_said(&tokens), Some(second.clone()));
        // Between turns its node's background work is served with no turn.
        tokens.set_holds_work(&thread, true);
        assert!(tokens.seat(&Thread { turn: Some(second.clone()), ..row(&thread, ThreadState::Warm) }, SeatReach::default()));
        assert_eq!(turn_said(&tokens), None, "a turn the row names but does not run is none");
        assert!(tokens.seat(&running(&first), SeatReach::default()));
        assert!(tokens.end(&thread));
        assert_eq!(tokens.seats.read().unwrap().rows.get(&thread).and_then(|seat| seat.turn.clone()), None, "ended: no turn");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A held thread (its project paused and not kept, the hub off, or
    /// blocked by its own ask) is served for the record's own turn alone,
    /// which it is let finish: never for what its node says it holds. Freed
    /// again, what its node still holds is served.
    #[test]
    fn a_held_thread_is_served_for_the_records_turn_alone() {
        let (tokens, dir) = tokens("held");
        let (thread, token) = seated(&tokens, ThreadState::Warm);
        let held = SeatReach { held: true, ..SeatReach::default() };
        tokens.seat(&row(&thread, ThreadState::Warm), held.clone());
        assert!(!tokens.set_holds_work(&thread, true), "held: background work opens nothing");
        assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()));
        assert!(!tokens.turn_open(&thread));

        // The record's own turn, running when the project paused, finishes.
        assert!(tokens.seat(&row(&thread, ThreadState::Running), held.clone()));
        assert!(matches!(tokens.whose_asks(&token), Whose::Thread(_)));
        assert!(tokens.seat(&row(&thread, ThreadState::Warm), held.clone()));
        assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()), "its background work is not served");

        // Resumed: what its node still holds is served again.
        assert!(tokens.seat(&row(&thread, ThreadState::Warm), SeatReach::default()), "the gateway is told to ask again");
        assert!(matches!(tokens.whose_asks(&token), Whose::Thread(_)));
        assert!(tokens.seat(&row(&thread, ThreadState::Warm), held), "held again: closed, and told");
        assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A compaction of the hub's own between turns is served from before its
    /// node says it runs anything until it is over, the thread held or not,
    /// with its own token and its slot's lease alike. It is closed with it,
    /// and sooner where the thread is parked or ended, or the hub refuses
    /// what its node runs.
    #[test]
    fn a_held_thread_is_served_while_the_hub_compacts_it() {
        use wire::LiveState::{Running, Warm};
        let (tokens, dir) = tokens("hub-compacts");
        let (thread, token) = seated(&tokens, ThreadState::Warm);
        let lease = tokens.foreground_lease(&thread, "fg:codex", Some(1), "codex", 1_000).unwrap();
        for held in [true, false] {
            let reach = || SeatReach { held, ..SeatReach::default() };
            let seat = |state| tokens.seat(&row(&thread, state), reach());
            seat(ThreadState::Warm);
            assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()), "held {held}: between turns");

            assert!(tokens.set_hub_compacts(&thread, true), "the gateway is told to ask again");
            assert!(matches!(tokens.whose_asks(&token), Whose::Thread(_)), "held {held}: before its node says so");
            assert!(matches!(tokens.whose_asks(&lease), Whose::Thread(_)), "held {held}: by its slot's lease");
            tokens.note_node_state(&thread, Running, false, false);
            seat(ThreadState::Warm);
            assert!(matches!(tokens.whose_asks(&token), Whose::Thread(_)), "held {held}: seated again meanwhile");
            tokens.note_node_state(&thread, Warm, false, false);
            assert!(tokens.set_hub_compacts(&thread, false), "over, and told");
            assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()), "held {held}: over");

            tokens.set_hub_compacts(&thread, true);
            seat(ThreadState::Parked);
            assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()), "held {held}: parked");
            for state in [ThreadState::Queued, ThreadState::Warm] {
                seat(state);
                assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()), "held {held}: nor is it served for it once {state:?}");
            }
            assert!(tokens.set_hub_compacts(&thread, true), "held {held}: one handed since is");
            assert!(tokens.refuse_node_turn(&thread, 3), "held {held}: refused, and told");
            assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()), "held {held}: refused");
        }
        tokens.set_hub_compacts(&thread, true);
        tokens.seat(&row(&thread, ThreadState::Archived), SeatReach::default());
        assert!(!tokens.set_hub_compacts(&thread, true), "an ended thread takes none");
        tokens.seat(&row(&thread, ThreadState::Warm), SeatReach::default());
        assert!(!tokens.turn_open(&thread), "nor is one from before kept as it comes back");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An ended thread takes no mark, and one that comes back (unarchived)
    /// keeps none of what was said of it before: idle, it is closed.
    #[test]
    fn an_ended_thread_is_opened_by_nothing_said_of_it() {
        let (tokens, dir) = tokens("ended");
        let (thread, token) = seated(&tokens, ThreadState::Warm);
        tokens.seat(&row(&thread, ThreadState::Archived), SeatReach::default());
        assert!(!tokens.set_holds_work(&thread, true));
        tokens.seat(&row(&thread, ThreadState::Asleep), SeatReach::default());
        assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()), "unarchived and idle: closed");
        assert!(!tokens.turn_open(&thread));

        // Marks set while it lived are gone once it ended and came back.
        tokens.set_holds_work(&thread, true);
        assert!(tokens.turn_open(&thread));
        tokens.seat(&row(&thread, ThreadState::Archived), SeatReach::default());
        tokens.seat(&row(&thread, ThreadState::Warm), SeatReach::default());
        assert!(!tokens.turn_open(&thread));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A thread removed from the record ends: its token is refused as
    /// ended, its marks are gone, and nothing said of it opens it again.
    #[test]
    fn a_removed_thread_ends_whatever_it_was_doing() {
        let (tokens, dir) = tokens("removed");
        let (thread, token) = seated(&tokens, ThreadState::Running);
        tokens.set_holds_work(&thread, true);
        assert!(tokens.end(&thread), "ended now");
        assert!(!tokens.end(&thread), "ended once");
        assert_eq!(tokens.whose_asks(&token), Whose::Ended(thread.clone()));
        assert!(matches!(tokens.whose_now(&token), Whose::Ended(_)), "no caller of the hub's tools either");
        assert!(!tokens.set_holds_work(&thread, true));
        assert!(!tokens.turn_open(&thread));
        assert_eq!(tokens.whose_asks(&token), Whose::Ended(thread));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A node that goes lets go of the work it said it held: only the
    /// threads that close with it are given back.
    #[test]
    fn a_node_gone_closes_what_it_held_open() {
        let (tokens, dir) = tokens("gone");
        let (held, held_token) = seated(&tokens, ThreadState::Warm);
        let (running, _) = seated(&tokens, ThreadState::Running);
        let (idle, _) = seated(&tokens, ThreadState::Warm);
        tokens.set_holds_work(&held, true);
        tokens.set_holds_work(&running, true);
        let closed = tokens.clear_holds_work_for([&held, &running, &idle]);
        assert_eq!(closed, vec![held.clone()], "the running thread's turn is the record's");
        assert_eq!(tokens.whose_asks(&held_token), Whose::Closed(held));
        assert!(tokens.turn_open(&running));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A node that comes back after a moment's drop keeps what it held
    /// served while it says again what it holds: a thread it says still
    /// holds work stays open throughout, one it says nothing of is let go
    /// when its reconnection settles, and an older reconnection's settling
    /// leaves a newer one's threads alone.
    #[test]
    fn a_node_back_keeps_what_it_held_until_it_says_again() {
        let (tokens, dir) = tokens("flap");
        let (working, working_token) = seated(&tokens, ThreadState::Warm);
        let (silent, silent_token) = seated(&tokens, ThreadState::Warm);
        let (idle, _) = seated(&tokens, ThreadState::Warm);
        tokens.set_holds_work(&working, true);
        tokens.set_holds_work(&silent, true);

        assert_eq!(tokens.await_word([&working, &silent, &idle], 1), 2, "only what held work waits");
        assert!(tokens.awaits_word(&working) && tokens.awaits_word(&silent) && !tokens.awaits_word(&idle));
        assert!(matches!(tokens.whose_asks(&working_token), Whose::Thread(_)), "served while it waits");
        assert!(matches!(tokens.whose_asks(&silent_token), Whose::Thread(_)));

        // The node says the one still holds work: never closed.
        assert!(!tokens.set_holds_work(&working, true), "nothing changed for the gateway");
        assert!(!tokens.awaits_word(&working));

        // A later reconnection's settling is its own.
        assert!(tokens.clear_unconfirmed(0).is_empty());
        assert_eq!(tokens.clear_unconfirmed(1), vec![silent.clone()]);
        assert_eq!(tokens.whose_asks(&silent_token), Whose::Closed(silent.clone()));
        assert!(matches!(tokens.whose_asks(&working_token), Whose::Thread(_)));

        // Gone for good: let go at once, waiting or not.
        tokens.set_holds_work(&silent, true);
        tokens.await_word([&silent], 2);
        assert_eq!(tokens.clear_holds_work_for([&working, &silent]), vec![working, silent.clone()]);
        assert!(!tokens.awaits_word(&silent));
        assert!(tokens.clear_unconfirmed(2).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What a node says of a thread, taken as it is read: running or warm
    /// with work held opens it, warm with none or asleep closes it, and
    /// each takes it out of waiting on a reconnection. An ended or parked
    /// thread is opened by none of it, and a held one by none of it but the
    /// record's own turn.
    #[test]
    fn a_nodes_state_opens_and_closes_the_seat_at_once() {
        use wire::LiveState::{Asleep, Running, Warm};
        let (tokens, dir) = tokens("state");
        let (thread, token) = seated(&tokens, ThreadState::Warm);

        assert!(tokens.note_node_state(&thread, Running, false, false), "running: opened");
        assert!(tokens.holds_work(&thread));
        assert!(matches!(tokens.whose_asks(&token), Whose::Thread(_)));
        assert!(!tokens.note_node_state(&thread, Running, false, false), "said again: nothing changes");
        assert!(!tokens.note_node_state(&thread, Warm, true, false), "warm with work: still open");
        assert!(tokens.note_node_state(&thread, Warm, false, false), "warm with none: closed");
        assert!(!tokens.holds_work(&thread));
        assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()));
        assert!(tokens.note_node_state(&thread, Warm, true, false), "warm with work: opened");
        assert!(tokens.note_node_state(&thread, Asleep, true, false), "asleep: closed whatever it holds");
        assert!(!tokens.holds_work(&thread));

        // Its word takes it out of waiting on a reconnection, open or not.
        tokens.note_node_state(&thread, Running, false, false);
        assert_eq!(tokens.await_word([&thread], 7), 1);
        assert!(!tokens.note_node_state(&thread, Running, false, false));
        assert!(!tokens.awaits_word(&thread));
        assert_eq!(tokens.await_word([&thread], 8), 1);
        assert!(tokens.note_node_state(&thread, Warm, false, false));
        assert!(!tokens.awaits_word(&thread));
        assert!(tokens.clear_unconfirmed(8).is_empty(), "nothing left to let go");

        // Held: its node's word is kept, never served.
        let held = SeatReach { held: true, ..SeatReach::default() };
        tokens.seat(&row(&thread, ThreadState::Warm), held.clone());
        assert!(!tokens.note_node_state(&thread, Running, false, false), "held: opens nothing");
        assert!(tokens.holds_work(&thread));
        assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()));
        assert!(tokens.seat(&row(&thread, ThreadState::Warm), SeatReach::default()), "freed: what it holds is served");
        assert!(tokens.turn_open(&thread));

        // Parked: closed whatever its node says, and taken up again it is
        // opened by nothing said before, or while it was parked.
        for (said, holds) in [(None, false), (Some(Running), false), (Some(Warm), true)] {
            tokens.note_node_state(&thread, Running, false, true);
            assert!(tokens.turn_open(&thread), "the premise: {said:?}");
            assert!(tokens.seat(&row(&thread, ThreadState::Parked), SeatReach::default()));
            if let Some(said) = said {
                assert!(!tokens.note_node_state(&thread, said, holds, true));
            }
            assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()));
            for state in [ThreadState::Queued, ThreadState::Warm] {
                tokens.seat(&row(&thread, state), SeatReach::default());
                assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()), "{said:?}, then {state:?}");
                assert!(!tokens.holds_work(&thread), "{said:?}, then {state:?}");
            }
            assert!(tokens.note_node_state(&thread, Running, false, false), "{said:?}: what it runs from then on is served");
        }

        // Ended: no mark taken at all.
        tokens.seat(&row(&thread, ThreadState::Archived), SeatReach::default());
        assert!(!tokens.note_node_state(&thread, Running, false, false));
        assert!(!tokens.holds_work(&thread));
        assert_eq!(tokens.whose_asks(&token), Whose::Ended(thread));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A turn the hub refused or stopped closes the seat at once, and what
    /// the node goes on saying it runs opens nothing, until it says it runs
    /// none (warm or asleep), the record gives it a turn, or the thread
    /// ends. Its node going for good lets go of what it said, never of the
    /// refusal: back, what it says it runs still opens nothing.
    #[test]
    fn a_refused_turn_stays_closed_until_its_node_runs_none() {
        use wire::LiveState::{Asleep, Running, Warm};
        let (tokens, dir) = tokens("refused");
        let (thread, token) = seated(&tokens, ThreadState::Warm);

        tokens.note_node_state(&thread, Running, false, false);
        tokens.await_word([&thread], 3);
        assert!(tokens.refuse_node_turn(&thread, 1), "closed: the gateway is told to ask again");
        assert!(!tokens.holds_work(&thread) && !tokens.awaits_word(&thread) && tokens.is_refused_running(&thread));
        assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()));
        assert!(!tokens.refuse_node_turn(&thread, 1), "refused again: nothing changes");
        assert!(!tokens.note_node_state(&thread, Running, false, false), "still running: still refused");
        assert!(!tokens.turn_open(&thread));

        // Warm with work: the refusal is over, and the work is served.
        assert!(tokens.note_node_state(&thread, Warm, true, false));
        assert!(!tokens.is_refused_running(&thread));
        assert!(!tokens.note_node_state(&thread, Running, false, false), "running again: open");
        assert!(tokens.turn_open(&thread));

        // Asleep: the refusal is over.
        tokens.refuse_node_turn(&thread, 1);
        assert!(!tokens.note_node_state(&thread, Asleep, false, false));
        assert!(!tokens.is_refused_running(&thread));
        assert!(tokens.note_node_state(&thread, Running, false, false));

        // The record gives it a turn.
        tokens.refuse_node_turn(&thread, 1);
        tokens.clear_refused_running(&thread);
        assert!(tokens.note_node_state(&thread, Running, false, false));

        // Its node gone for good: the refusal outlives it. Back, the turn it
        // still says it runs opens nothing; it says it runs none, and the
        // refusal is over.
        tokens.refuse_node_turn(&thread, 1);
        assert!(tokens.clear_holds_work_for([&thread]).is_empty(), "already closed");
        assert!(tokens.is_refused_running(&thread), "a refusal survives its node going");
        assert!(!tokens.note_node_state(&thread, Running, false, false), "back and still running: still refused");
        assert!(!tokens.turn_open(&thread));
        assert!(!tokens.note_node_state(&thread, Warm, false, false));
        assert!(!tokens.is_refused_running(&thread));
        assert!(tokens.note_node_state(&thread, Running, false, false));

        // Archived, and back: nothing of before.
        tokens.refuse_node_turn(&thread, 1);
        tokens.seat(&row(&thread, ThreadState::Archived), SeatReach::default());
        assert!(!tokens.is_refused_running(&thread));
        assert!(!tokens.refuse_node_turn(&thread, 1), "an ended thread takes no mark");
        assert!(!tokens.is_refused_running(&thread));
        tokens.seat(&row(&thread, ThreadState::Warm), SeatReach::default());
        assert!(tokens.note_node_state(&thread, Running, false, false), "unarchived: what it runs is served");

        // Removed.
        tokens.refuse_node_turn(&thread, 1);
        assert!(tokens.end(&thread));
        assert!(!tokens.is_refused_running(&thread));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A turn refused once its start is read and before its node's word that
    /// it runs is: the word from before that start, that it runs none, says
    /// nothing of it, and the one to come opens nothing. Its end lets go of
    /// that. A word as of its start or after, one that tells no piece, and a
    /// turn that has ended latch nothing, as before (B50 R2).
    #[test]
    fn a_word_from_before_an_open_turn_never_keeps_its_refusal_from_latching() {
        use wire::LiveState::{Asleep, Running, Warm};
        let (tokens, dir) = tokens("refused-before-its-word");
        for said in [Warm, Asleep] {
            let (thread, _) = seated(&tokens, ThreadState::Warm);
            tokens.note_node_state_at(&thread, said, 3, false, false);
            assert!(tokens.set_hub_compacts(&thread, true), "{said:?}: served for the hub's compaction");
            assert!(tokens.refuse_open_turn(&thread, 4), "{said:?}: closed");
            assert!(tokens.is_refused_running(&thread), "{said:?}: as of the turn before");
            assert!(!tokens.note_node_state_at(&thread, Running, 4, true, false), "{said:?}: its word, come late, opens nothing");
            assert!(!tokens.turn_open(&thread), "{said:?}");
            assert!(tokens.lift_refusal(&thread, 5), "{said:?}: until its end");
            assert!(tokens.note_node_state_at(&thread, Running, 6, false, false), "{said:?}: what it runs next is served");
        }
        for (what, last_seq, open) in [("as of its start", 4, true), ("after it", 5, true), ("telling no piece", 0, true), ("of a turn that ended", 3, false)] {
            let (thread, _) = seated(&tokens, ThreadState::Warm);
            tokens.note_node_state_at(&thread, Warm, last_seq, true, false);
            if open { tokens.refuse_open_turn(&thread, 4) } else { tokens.refuse_node_turn(&thread, 4) };
            assert!(!tokens.is_refused_running(&thread), "{what}");
            assert!(tokens.holds_work(&thread), "{what}: its background work is kept");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// B50 R2: a refusal latches only while the node's last word is that it
    /// runs a turn (or it has said nothing yet). A stop racing the node's own
    /// end, an "over" end of a turn its node shows none of, or a warm frame
    /// read first leaves what the node holds served, and the wake it runs
    /// next is never refused by a latch nothing would lift. Either way that
    /// turn's end leaves no grace.
    #[test]
    fn a_refusal_after_its_node_runs_none_latches_nothing() {
        use wire::LiveState::{Asleep, Running, Warm};
        let (tokens, dir) = tokens("refused-stale");

        // Warm, holding background agents: the stop closes none of them.
        let (thread, token) = seated(&tokens, ThreadState::Running);
        assert!(!tokens.note_node_state(&thread, Warm, true, false), "the record's turn: served already");
        assert!(!tokens.refuse_node_turn(&thread, 1), "nothing it runs to refuse: nothing changes");
        assert!(!tokens.is_refused_running(&thread));
        assert!(tokens.holds_work(&thread), "its background work is kept");
        tokens.seat(&row(&thread, ThreadState::Warm), SeatReach::default());
        assert!(tokens.turn_open(&thread), "the turn over: its background work is served");
        assert!(matches!(tokens.whose_asks(&token), Whose::Thread(_)));
        // The wake it runs next is served.
        assert!(!tokens.note_node_state(&thread, Running, false, false));
        assert!(tokens.turn_open(&thread), "a wake after a stale stop is served");

        // Warm and idle: no grace, no latch; its wake is served.
        let (idle, idle_token) = seated(&tokens, ThreadState::Running);
        tokens.note_node_state(&idle, Warm, false, false);
        tokens.refuse_node_turn(&idle, 1);
        tokens.seat(&row(&idle, ThreadState::Warm), SeatReach::default());
        assert_eq!(tokens.whose_asks(&idle_token), Whose::Closed(idle.clone()), "a refused turn's end leaves no grace");
        assert!(tokens.note_node_state(&idle, Running, false, false), "its wake is served");

        // Asleep: the same.
        let (asleep, _) = seated(&tokens, ThreadState::Warm);
        tokens.note_node_state(&asleep, Asleep, false, false);
        tokens.refuse_node_turn(&asleep, 1);
        assert!(!tokens.is_refused_running(&asleep));
        assert!(tokens.note_node_state(&asleep, Running, false, false), "woken: served");

        // Running, or nothing said yet: latched as before.
        let (running, _) = seated(&tokens, ThreadState::Warm);
        tokens.note_node_state(&running, Running, true, false);
        assert!(tokens.refuse_node_turn(&running, 1));
        assert!(tokens.is_refused_running(&running));
        let (unsaid, _) = seated(&tokens, ThreadState::Warm);
        tokens.refuse_node_turn(&unsaid, 1);
        assert!(tokens.is_refused_running(&unsaid), "its word, to come, settles it");
        assert!(!tokens.note_node_state(&unsaid, Running, true, false), "still refused");

        // Archived and back: what it said before decides nothing.
        tokens.note_node_state(&running, Warm, false, false);
        tokens.seat(&row(&running, ThreadState::Archived), SeatReach::default());
        tokens.seat(&row(&running, ThreadState::Warm), SeatReach::default());
        tokens.refuse_node_turn(&running, 9);
        assert!(tokens.is_refused_running(&running), "back with no word: latched");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// B50 R2: the end of the turn a refusal was set for lets go of it, as a
    /// backstop for a node's "runs none" that never came; an end of an
    /// earlier turn, read late, never lets go of a refusal of a later one.
    /// Its end leaves no grace all the same.
    #[test]
    fn a_refused_turns_own_end_lifts_the_refusal() {
        use wire::LiveState::Running;
        let (tokens, dir) = tokens("refused-lift");
        let (thread, token) = seated(&tokens, ThreadState::Running);
        tokens.note_node_state(&thread, Running, false, false);
        assert!(!tokens.refuse_node_turn(&thread, 5), "the record's turn keeps the seat open: nothing closes yet");
        assert!(tokens.is_refused_running(&thread), "latched: its node said it runs the turn");
        assert!(!tokens.lift_refusal(&thread, 4), "an end before the turn began");
        assert!(!tokens.lift_refusal(&thread, 5), "its own start is no end");
        assert!(tokens.is_refused_running(&thread));
        assert!(!tokens.note_node_state(&thread, Running, false, false), "still refused");

        assert!(tokens.lift_refusal(&thread, 6), "its own end");
        assert!(!tokens.is_refused_running(&thread));
        assert!(!tokens.lift_refusal(&thread, 6), "nothing left to lift");
        tokens.seat(&row(&thread, ThreadState::Warm), SeatReach::default());
        assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()), "no grace after a refused turn, lifted or not");
        assert!(tokens.note_node_state(&thread, Running, false, false), "the wake it runs next is served");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A reconnection taken late never puts back a newer one's wait: the
    /// newer epoch is kept, so the older one settling closes nothing, and
    /// only the newer one's settling lets go of what its node never said.
    #[test]
    fn an_older_reconnection_never_downgrades_a_newer_ones_wait() {
        let (tokens, dir) = tokens("epochs");
        let (thread, token) = seated(&tokens, ThreadState::Warm);
        tokens.note_node_state(&thread, wire::LiveState::Warm, true, false);

        assert_eq!(tokens.await_word([&thread], 5), 1);
        assert_eq!(tokens.await_word([&thread], 4), 0, "older: left to the newer");
        assert!(tokens.clear_unconfirmed(4).is_empty(), "the older settling closes nothing");
        assert!(tokens.turn_open(&thread));
        assert_eq!(tokens.await_word([&thread], 5), 0, "the same: nothing new");
        assert_eq!(tokens.await_word([&thread], 6), 1, "newer: taken");
        assert!(tokens.clear_unconfirmed(5).is_empty());
        assert_eq!(tokens.clear_unconfirmed(6), vec![thread.clone()]);
        assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()));

        // Its word, once in, ends the wait: the settling closes nothing.
        tokens.note_node_state(&thread, wire::LiveState::Warm, true, false);
        assert_eq!(tokens.await_word([&thread], 9), 1);
        tokens.note_node_state(&thread, wire::LiveState::Warm, true, false);
        assert!(!tokens.awaits_word(&thread));
        assert!(tokens.clear_unconfirmed(9).is_empty());
        assert!(tokens.turn_open(&thread));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A record turn that ends cleanly leaves its thread a post-turn grace:
    /// closed for model requests (`turn_open` false), said to the gateway
    /// as [`Whose::SideGrace`] so a side request alone is served. Its time
    /// running out ends it, and so, at once, do the thread being ended,
    /// parked, held, refused or stopped, or a new turn opening. A thread
    /// that was never running, or whose turn was refused, has none. Never a
    /// caller of the hub's tools through it.
    #[test]
    fn a_clean_turn_end_leaves_a_bounded_side_grace_that_anything_else_ends() {
        let (tokens, dir) = tokens("side-grace");
        let side = |token: &str, thread: &ThreadId| matches!(tokens.whose_asks(token), Whose::SideGrace(seat) if &seat.thread == thread);
        let (thread, token) = seated(&tokens, ThreadState::Warm);
        assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()), "never running: no grace");

        let ended = |thread: &ThreadId| {
            tokens.seat(&row(thread, ThreadState::Running), SeatReach::default());
            assert!(matches!(tokens.whose_asks(&token), Whose::Thread(_)), "in its turn");
            assert!(tokens.seat(&row(thread, ThreadState::Warm), SeatReach::default()), "the gateway is told to ask again");
        };

        // Its time running out.
        ended(&thread);
        assert!(side(&token, &thread), "a side request alone, a moment after a clean end");
        assert!(!tokens.turn_open(&thread), "closed for model requests");
        assert!(matches!(tokens.whose_now(&token), Whose::Thread(_)));
        tokens.end_side_grace_now(&thread);
        assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()), "its time up");

        // A new turn opening ends it; that turn ending begins another.
        ended(&thread);
        tokens.seat(&row(&thread, ThreadState::Running), SeatReach::default());
        assert!(matches!(tokens.whose_asks(&token), Whose::Thread(_)));
        tokens.seat(&row(&thread, ThreadState::Warm), SeatReach::default());
        assert!(side(&token, &thread));

        // Held.
        ended(&thread);
        tokens.seat(&row(&thread, ThreadState::Warm), SeatReach { held: true, ..SeatReach::default() });
        assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()), "held: none");
        tokens.seat(&row(&thread, ThreadState::Warm), SeatReach::default());
        assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()), "freed: not given back");

        // A turn ending held leaves none.
        tokens.seat(&row(&thread, ThreadState::Running), SeatReach { held: true, ..SeatReach::default() });
        tokens.seat(&row(&thread, ThreadState::Warm), SeatReach { held: true, ..SeatReach::default() });
        assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()), "ended held: none");
        tokens.seat(&row(&thread, ThreadState::Warm), SeatReach::default());

        // Refused or stopped.
        ended(&thread);
        tokens.refuse_node_turn(&thread, 1);
        assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()), "refused: none");
        tokens.clear_refused_running(&thread);

        // A turn ending while its node's turn stands refused leaves none.
        tokens.seat(&row(&thread, ThreadState::Running), SeatReach::default());
        tokens.refuse_node_turn(&thread, 1);
        tokens.seat(&row(&thread, ThreadState::Warm), SeatReach::default());
        assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()), "ended refused: none");
        tokens.clear_refused_running(&thread);

        // Parked.
        ended(&thread);
        tokens.seat(&row(&thread, ThreadState::Parked), SeatReach::default());
        assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()), "parked: none");
        tokens.seat(&row(&thread, ThreadState::Warm), SeatReach::default());
        assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()));

        // Archived.
        ended(&thread);
        tokens.seat(&row(&thread, ThreadState::Archived), SeatReach::default());
        assert_eq!(tokens.whose_asks(&token), Whose::Ended(thread.clone()));
        tokens.seat(&row(&thread, ThreadState::Warm), SeatReach::default());
        assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()), "unarchived: none of before");

        // Removed.
        ended(&thread);
        assert!(tokens.end(&thread));
        assert_eq!(tokens.whose_asks(&token), Whose::Ended(thread.clone()));

        // A thread in its grace is still a caller of the hub's tools, as any
        // live thread is: the grace itself is the gateway's alone and grants
        // nothing there.
        let (other, other_token) = seated(&tokens, ThreadState::Running);
        tokens.seat(&row(&other, ThreadState::Warm), SeatReach::default());
        assert!(side(&other_token, &other));
        assert_eq!(tokens.caller(&other_token), Some(other.clone()), "the hub's tools go by the thread, not its turn");
        tokens.seat(&row(&other, ThreadState::Archived), SeatReach::default());
        assert_eq!(tokens.caller(&other_token), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A turn the hub refused, stopped or cut never leaves a post-turn
    /// grace, even where its node says it runs none (warm or asleep) before
    /// the record ends the turn: that word ends the refusal, never the
    /// mark. A new record turn opening lets go of the mark, and its clean
    /// end leaves a grace again.
    #[test]
    fn a_refused_turn_leaves_no_side_grace_whatever_its_node_says_first() {
        use wire::LiveState::{Asleep, Warm};
        let (tokens, dir) = tokens("no-side-grace");
        for (said, after) in [(Warm, ThreadState::Warm), (Asleep, ThreadState::Asleep)] {
            let (thread, token) = seated(&tokens, ThreadState::Running);
            tokens.note_node_state(&thread, wire::LiveState::Running, false, false);
            // Stopped while the record's turn still runs: still served, as
            // the record's own turn is, until the record ends it.
            tokens.refuse_node_turn(&thread, 1);
            assert!(tokens.is_refused_running(&thread), "{said:?}: stopped");
            assert!(!tokens.note_node_state(&thread, said, false, false), "{said:?}: runs none");
            assert!(!tokens.is_refused_running(&thread), "{said:?}: the refusal is over");
            tokens.seat(&row(&thread, after), SeatReach::default());
            assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()), "{said:?}: no grace after a stopped turn");

            // A new turn of the record's, ending cleanly: its grace.
            tokens.seat(&row(&thread, ThreadState::Running), SeatReach::default());
            assert!(matches!(tokens.whose_asks(&token), Whose::Thread(_)));
            tokens.seat(&row(&thread, after), SeatReach::default());
            assert!(matches!(tokens.whose_asks(&token), Whose::SideGrace(seat) if seat.thread == thread), "{said:?}: a clean end after it");
        }

        // A row change while the stopped turn still runs keeps the mark.
        let (thread, token) = seated(&tokens, ThreadState::Running);
        tokens.refuse_node_turn(&thread, 1);
        tokens.note_node_state(&thread, Warm, false, false);
        tokens.seat(&row(&thread, ThreadState::Running), SeatReach { eligible: vec!["another-account".into()], ..SeatReach::default() });
        tokens.seat(&row(&thread, ThreadState::Warm), SeatReach::default());
        assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()), "still the stopped turn");

        // The record admitting a turn lets go of it too.
        tokens.refuse_node_turn(&thread, 1);
        tokens.clear_refused_running(&thread);
        tokens.seat(&row(&thread, ThreadState::Running), SeatReach::default());
        tokens.seat(&row(&thread, ThreadState::Warm), SeatReach::default());
        assert!(matches!(tokens.whose_asks(&token), Whose::SideGrace(_)));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A slot's lease authenticates as its slot's own harness, never the
    /// thread's now: a foreground lease is served as the thread's token is,
    /// fenced by its generation (a newer foreground revokes the older, an
    /// older one is refused as stale); a draining slot is served in its own
    /// harness while the foreground runs in another, until it lapses or is
    /// revoked; all of them go with the thread. Nothing reaches `keys.db`.
    #[test]
    fn a_slot_lease_is_served_in_its_own_harness_and_fenced_by_its_generation() {
        let (tokens, dir) = tokens("leases");
        let (thread, token) = seated(&tokens, ThreadState::Running);
        let thread_tokens_before = tokens.keys.tokens().unwrap().len();
        // Claude Code's foreground at generation 3.
        let claude = tokens.issue_lease(&thread, "fg:claude-code", 3, "claude-code", LeaseRole::Foreground, None).unwrap();
        assert_ne!(claude, token, "a token of its own");
        match tokens.whose_asks(&claude) {
            Whose::Thread(seat) => assert_eq!((seat.thread.clone(), seat.harness.as_deref()), (thread.clone(), Some("claude-code"))),
            other => panic!("served: {other:?}"),
        }
        // Handed to Pi at generation 5: Pi's foreground, Claude Code's slot
        // left draining its background work as Claude Code.
        let pi = tokens.issue_lease(&thread, "fg:pi", 5, "pi", LeaseRole::Foreground, None).unwrap();
        assert!(tokens.lease(&claude).is_none(), "the older foreground is revoked");
        assert_eq!(tokens.whose_asks(&claude), Whose::Unknown, "its token holds nothing now");
        let draining = tokens.issue_lease(&thread, "fg:claude-code", 3, "claude-code", LeaseRole::Draining, Some(Duration::from_secs(60))).unwrap();
        let harness_of = |token: &str| match tokens.whose_asks(token) {
            Whose::Thread(seat) => seat.harness,
            other => panic!("served: {other:?}"),
        };
        assert_eq!(harness_of(&pi).as_deref(), Some("pi"), "the foreground authenticates as Pi");
        assert_eq!(harness_of(&draining).as_deref(), Some("claude-code"), "the draining slot strictly as Claude Code");
        // A stale foreground (older than the fence) is refused, and a
        // draining slot is never ahead of the foreground.
        assert!(tokens.issue_lease(&thread, "fg:codex", 4, "codex", LeaseRole::Foreground, None).is_err());
        assert!(tokens.issue_lease(&thread, "fg:codex", 6, "codex", LeaseRole::Draining, None).is_err());
        // Between turns the foreground closes as the thread's token does;
        // the draining slot goes on while its lease holds.
        tokens.seat(&row(&thread, ThreadState::Warm), SeatReach::default());
        tokens.end_side_grace_now(&thread);
        assert_eq!(tokens.whose_asks(&pi), Whose::Closed(thread.clone()));
        assert_eq!(harness_of(&draining).as_deref(), Some("claude-code"));
        // Lapsed: closed. Revoked: unknown.
        let lapsed = tokens.issue_lease(&thread, "fg:claude-code", 3, "claude-code", LeaseRole::Draining, Some(Duration::ZERO)).unwrap();
        assert_eq!(tokens.whose_asks(&lapsed), Whose::Closed(thread.clone()));
        assert!(tokens.revoke_lease(&draining));
        assert_eq!(tokens.whose_asks(&draining), Whose::Unknown);
        assert_eq!(tokens.revoke_slot(&thread, "fg:claude-code"), 1, "the lapsed one");
        // The thread's own token is untouched, and nothing was written.
        assert_eq!(tokens.thread_of(&token), Some(thread.clone()));
        assert_eq!(tokens.keys.tokens().unwrap().len(), thread_tokens_before, "leases live in memory alone");
        assert_eq!(tokens.caller(&pi), None, "a lease is never a caller of the hub's tools");
        // The thread ends: every lease goes with it.
        assert!(tokens.end(&thread));
        assert_eq!(tokens.whose_asks(&pi), Whose::Unknown);
        assert!(tokens.issue_lease(&thread, "fg:pi", 9, "pi", LeaseRole::Foreground, None).is_err(), "none for an ended thread");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// NH-3: a slot's foreground lease keeps one token for its slot and
    /// harness (the running process's), is demoted in place as a handoff
    /// leaves it draining (still served strictly as its own harness while
    /// the new foreground is served as another), promoted back in place on a
    /// switch back or a refused handoff, lapses or is revoked, comes back
    /// the same after the hub restarts, and goes when its thread is archived.
    #[test]
    fn a_slots_lease_is_demoted_and_promoted_in_place_and_survives_a_restart() {
        let (tokens, dir) = tokens("slot-leases");
        let (thread, token) = seated(&tokens, ThreadState::Running);
        let now = 1_900_000_000_000;
        let claude = tokens.foreground_lease(&thread, "fg:claude-code", Some(3), "claude-code", now).unwrap();
        assert_ne!(claude, token, "a token of its own");
        assert_eq!(tokens.foreground_lease(&thread, "fg:claude-code", None, "claude-code", now).unwrap(), claude, "every turn of the slot the same token: a warm process keeps it");
        assert_eq!(derived_slot_token(&token, "fg:claude-code", "Claude Code"), claude, "one token per slot and harness id, whatever its name is written as");
        assert_eq!(tokens.lease_fence(&thread), 3);
        let harness_of = |token: &str| match tokens.whose_asks(token) {
            Whose::Thread(seat) => seat.harness,
            other => panic!("served: {other:?}"),
        };
        assert_eq!(harness_of(&claude).as_deref(), Some("claude-code"));

        // Handed to Pi while Claude Code still drains: demoted in place first.
        assert_eq!(tokens.demote_slot_to_draining(&thread, "fg:claude-code", Duration::from_secs(60)), 1);
        let pi = tokens.foreground_lease(&thread, "fg:pi", Some(5), "pi", now).unwrap();
        assert_ne!(pi, claude);
        let kept = tokens.lease(&claude).expect("the draining lease stays");
        assert_eq!((kept.role, kept.harness.as_str(), kept.generation), (LeaseRole::Draining, "claude-code", 3));
        assert!(kept.expires_at.is_some());
        assert_eq!(harness_of(&claude).as_deref(), Some("claude-code"), "the draining slot strictly as Claude Code");
        assert_eq!(harness_of(&pi).as_deref(), Some("pi"));
        assert!(tokens.slot_is_draining(&thread, "fg:claude-code") && !tokens.slot_is_draining(&thread, "fg:pi"));
        assert!(tokens.foreground_lease(&thread, "fg:codex", Some(4), "codex", now).is_err(), "stale");

        // Between turns the foreground closes; the draining slot goes on.
        tokens.seat(&row(&thread, ThreadState::Warm), SeatReach::default());
        tokens.end_side_grace_now(&thread);
        assert_eq!(tokens.whose_asks(&pi), Whose::Closed(thread.clone()));
        assert_eq!(harness_of(&claude).as_deref(), Some("claude-code"));
        tokens.seat(&row(&thread, ThreadState::Running), SeatReach::default());

        // Back to Claude Code while it drains: promoted in place, Pi's
        // foreground revoked.
        assert_eq!(tokens.promote_slot_to_foreground(&thread, "fg:claude-code", 7), Some(claude.clone()));
        let back = tokens.lease(&claude).unwrap();
        assert_eq!((back.role, back.generation, back.expires_at), (LeaseRole::Foreground, 7, None));
        assert!(tokens.lease(&pi).is_none());
        assert_eq!(tokens.whose_asks(&pi), Whose::Unknown);
        assert_eq!(tokens.promote_slot_to_foreground(&thread, "fg:pi", 8), None, "no lease to promote");
        assert_eq!(tokens.promote_slot_to_foreground(&thread, "fg:claude-code", 6), None, "never below the fence");

        // A late drained frame of an older handoff never revokes the
        // foreground the slot is again (Review 1 P2-2).
        assert_eq!(tokens.revoke_draining_slot(&thread, "fg:claude-code", 3), 0, "promoted: not draining");
        assert!(tokens.lease(&claude).is_some());
        // A refused handoff keeps its slot only while its fence stands.
        assert_eq!(tokens.keep_slot_foreground(&thread, "fg:claude-code", 5), None, "the fence moved on");
        assert_eq!(tokens.keep_slot_foreground(&thread, "fg:claude-code", 7), Some(claude.clone()));
        // Lapsed: closed, then pruned; drained: revoked.
        tokens.demote_slot_to_draining(&thread, "fg:claude-code", Duration::ZERO);
        assert_eq!(tokens.whose_asks(&claude), Whose::Closed(thread.clone()));
        assert!(!tokens.slot_is_draining(&thread, "fg:claude-code"), "a lapsed lease drains nothing");
        assert!(tokens.prune_lapsed(&thread));
        assert!(!tokens.prune_lapsed(&thread));
        assert_eq!(tokens.whose_asks(&claude), Whose::Unknown);
        tokens.demote_slot_to_draining(&thread, "fg:claude-code", Duration::from_secs(60));
        assert!(tokens.lease(&claude).is_none(), "pruned: nothing to demote");
        assert!(tokens.restore_draining_lease(&thread, "fg:claude-code", "claude-code", 7, Duration::from_secs(60)));
        assert!(!tokens.restore_draining_lease(&thread, "fg:claude-code", "claude-code", 7, Duration::from_secs(60)), "once");
        assert!(tokens.slot_is_draining(&thread, "fg:claude-code"));
        assert_eq!(tokens.revoke_draining_slot(&thread, "fg:claude-code", 6), 0, "a frame older than the lease revokes nothing");
        assert_eq!(tokens.revoke_draining(&thread), vec![("fg:claude-code".to_owned(), "claude-code".to_owned())]);
        assert_eq!(tokens.whose_asks(&claude), Whose::Unknown);
        assert_eq!(tokens.caller(&claude), None, "a lease is never a caller of the hub's tools");

        // The hub starts again: the process's token comes back as it was.
        let again = Arc::new(Tokens::load(Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap())).unwrap());
        again.seat(&row(&thread, ThreadState::Running), SeatReach::default());
        assert!(again.restore_foreground_lease(&thread, "claude-code"));
        assert!(!again.restore_foreground_lease(&thread, "claude-code"), "once");
        assert!(again.lease(&claude).is_some_and(|lease| lease.role == LeaseRole::Foreground), "the token its process holds");
        assert_eq!(again.foreground_lease(&thread, "fg:claude-code", None, "claude-code", now).unwrap(), claude);
        assert!(!again.restore_foreground_lease(&ThreadId::parse("thr_01JD0000000000000000000099").unwrap(), "pi"), "no token of its own yet");

        // Archived: every lease goes with it.
        again.seat(&row(&thread, ThreadState::Archived), SeatReach::default());
        assert!(again.lease(&claude).is_none());
        assert!(again.foreground_lease(&thread, "fg:pi", Some(9), "pi", now).is_err(), "none for an ended thread");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// NH-3 (#36550): a foreground lease is put back beside a draining
    /// lease of another slot of its thread, each served strictly as its own
    /// harness; never over a foreground lease the thread holds already, nor
    /// over a draining lease on the very token it would be.
    #[test]
    fn a_foreground_lease_is_put_back_beside_another_slots_draining_lease_and_never_over_one() {
        let (tokens, dir) = tokens("restore-beside-draining");
        let (thread, base) = seated(&tokens, ThreadState::Running);
        let claude = derived_slot_token(&base, "fg:claude-code", "claude-code");
        let pi = derived_slot_token(&base, "fg:pi", "pi");
        assert!(tokens.restore_draining_lease(&thread, "fg:claude-code", "claude-code", 3, Duration::from_secs(60)));
        assert!(tokens.restore_foreground_lease(&thread, "pi"), "another slot's draining lease never stands in its way");
        let harness_of = |token: &str| match tokens.whose_asks(token) {
            Whose::Thread(seat) => seat.harness,
            other => panic!("served: {other:?}"),
        };
        assert_eq!(harness_of(&pi).as_deref(), Some("pi"));
        assert_eq!(harness_of(&claude).as_deref(), Some("claude-code"), "the draining slot strictly as its own harness");
        assert_eq!(tokens.lease(&pi).map(|lease| (lease.role, lease.slot_id)), Some((LeaseRole::Foreground, "fg:pi".to_owned())));
        assert_eq!(tokens.lease(&claude).map(|lease| lease.role), Some(LeaseRole::Draining));
        // Its foreground holds a lease already: nothing more, in any harness.
        assert!(!tokens.restore_foreground_lease(&thread, "pi"), "once");
        assert!(!tokens.restore_foreground_lease(&thread, "codex"), "one foreground per thread");
        assert!(tokens.lease(&derived_slot_token(&base, "fg:codex", "codex")).is_none());

        // The draining lease is on the very token the foreground's would be:
        // left as it is, never turned foreground nor its lapse lifted.
        let (other, other_base) = seated(&tokens, ThreadState::Running);
        let same = derived_slot_token(&other_base, "fg:claude-code", "claude-code");
        assert!(tokens.restore_draining_lease(&other, "fg:claude-code", "claude-code", 2, Duration::from_secs(60)));
        assert!(!tokens.restore_foreground_lease(&other, "claude-code"), "never over the draining lease on its token");
        let kept = tokens.lease(&same).expect("the draining lease stays");
        assert_eq!((kept.role, kept.generation), (LeaseRole::Draining, 2));
        assert!(kept.expires_at.is_some(), "its lapse kept");
        assert!(matches!(tokens.whose_asks(&same), Whose::Thread(seat) if seat.thread == other && seat.harness.as_deref() == Some("claude-code")));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// NH-3 (#36550): as the hub starts, before the gateway can ask, every
    /// thread the record keeps is seated (an archived one never is: the
    /// record's seating leaves it out) and every foreground lease put back in
    /// one pass, as `Hub::start` does: a running thread's slot token is
    /// served at once; a warm, parked or held one's is refused as closed,
    /// never as no thread's; a thread archived before the start (never
    /// seated), one archived since, or one with no token of its own, gets
    /// none, by either way of putting back, nor a draining lease.
    #[test]
    fn a_foreground_lease_put_back_as_the_hub_starts_is_served_only_while_its_turn_is_open() {
        let (tokens, dir) = tokens("restore-at-start");
        let now = 1_900_000_000_000;
        let mut rows = Vec::new();
        for state in [ThreadState::Running, ThreadState::Warm, ThreadState::Parked, ThreadState::Warm] {
            let thread: ThreadId = pill_proto::IdGen::new().id(now);
            let base = tokens.for_thread(&thread, now).unwrap();
            rows.push((thread, base, state));
        }
        let unseated: ThreadId = pill_proto::IdGen::new().id(now);
        let unseated_base = tokens.for_thread(&unseated, now).unwrap();
        let archived: ThreadId = pill_proto::IdGen::new().id(now);
        let archived_base = tokens.for_thread(&archived, now).unwrap();
        let tokenless: ThreadId = pill_proto::IdGen::new().id(now);

        // The hub starts again: what `keys.db` holds, no lease. The record's
        // threads are seated (the held one held); the one archived before
        // the start is not.
        let again = Arc::new(Tokens::load(Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap())).unwrap());
        for (n, (thread, _, state)) in rows.iter().enumerate() {
            let reach = SeatReach { held: n == 3, ..SeatReach::default() };
            again.seat(&row(thread, *state), reach);
        }
        again.seat(&row(&tokenless, ThreadState::Running), SeatReach::default());
        let mut named: Vec<(&ThreadId, &str)> = rows.iter().map(|(thread, _, _)| (thread, "claude-code")).collect();
        named.extend([(&unseated, "claude-code"), (&tokenless, "claude-code")]);
        assert_eq!(again.restore_foreground_leases(named.iter().copied()), 4, "every seated thread with a token of its own");
        assert_eq!(again.restore_foreground_leases(named.iter().copied()), 0, "once");

        let slot = |base: &str| derived_slot_token(base, "fg:claude-code", "claude-code");
        let (running, running_base, _) = &rows[0];
        match again.whose_asks(&slot(running_base)) {
            Whose::Thread(seat) => assert_eq!((&seat.thread, seat.harness.as_deref()), (running, Some("claude-code"))),
            other => panic!("the running thread's slot, served: {other:?}"),
        }
        for (what, (thread, base, _)) in ["warm", "parked", "held"].iter().zip(&rows[1..4]) {
            assert_eq!(again.whose_asks(&slot(base)), Whose::Closed(thread.clone()), "{what}: closed between turns, never no thread's");
        }
        // Archived before the start, never seated: no lease of any kind, by
        // either way of putting one back (a draining node coming back still
        // holds it), its slot no thread's, its own token ended.
        assert!(!again.restore_foreground_lease(&unseated, "claude-code"), "a thread never seated is no live thread");
        assert!(!again.restore_foreground_lease(&unseated, "pi"));
        assert!(!again.restore_draining_lease(&unseated, "fg:claude-code", "claude-code", 1, Duration::from_secs(60)));
        assert_eq!(again.restore_foreground_leases([(&unseated, "claude-code")]), 0);
        assert!(again.lease(&slot(&unseated_base)).is_none());
        assert_eq!(again.whose_asks(&slot(&unseated_base)), Whose::Unknown);
        assert_eq!(again.whose_asks(&unseated_base), Whose::Ended(unseated.clone()));
        // Archived since the start (seated so): the same.
        again.seat(&row(&archived, ThreadState::Archived), SeatReach::default());
        assert!(!again.restore_foreground_lease(&archived, "claude-code"));
        assert!(!again.restore_draining_lease(&archived, "fg:claude-code", "claude-code", 1, Duration::from_secs(60)));
        assert_eq!(again.restore_foreground_leases([(&archived, "claude-code")]), 0);
        assert_eq!(again.whose_asks(&slot(&archived_base)), Whose::Unknown);
        assert_eq!(again.whose_asks(&archived_base), Whose::Ended(archived.clone()));
        // No token of its own yet: nothing either way.
        assert!(!again.restore_foreground_lease(&tokenless, "claude-code"), "no token of its own yet");
        assert!(!again.restore_draining_lease(&tokenless, "fg:claude-code", "claude-code", 1, Duration::from_secs(60)));
        // A non-draining node's thread token is answered as before.
        assert!(matches!(again.whose_asks(running_base), Whose::Thread(seat) if seat.thread == *running));
        // Its next turn takes the same slot's lease up: the same token.
        assert_eq!(again.foreground_lease(running, "fg:claude-code", None, "claude-code", now).unwrap(), slot(running_base));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// NH-3 (#36550, Review 1 P2-1): the hub's one pass puts back each
    /// thread's foreground lease as the one at a time does: beside another
    /// slot's draining lease, never over the thread's foreground or a lease
    /// on its very token, never for a harness not named, and once for a
    /// thread named twice (the first named).
    #[test]
    fn the_hubs_one_pass_puts_back_what_one_at_a_time_would_and_each_thread_once() {
        let (tokens, dir) = tokens("restore-in-one-pass");
        let now = 1_900_000_000_000;
        let (beside, beside_base) = seated(&tokens, ThreadState::Running);
        let (holding, holding_base) = seated(&tokens, ThreadState::Running);
        let (same, same_base) = seated(&tokens, ThreadState::Running);
        let (twice, twice_base) = seated(&tokens, ThreadState::Warm);
        let (unnamed, _) = seated(&tokens, ThreadState::Running);
        assert!(tokens.restore_draining_lease(&beside, "fg:claude-code", "claude-code", 2, Duration::from_secs(60)));
        let held = tokens.foreground_lease(&holding, "fg:codex", Some(3), "codex", now).unwrap();
        assert!(tokens.restore_draining_lease(&same, "fg:claude-code", "claude-code", 4, Duration::from_secs(60)));

        let named = [(&beside, "pi"), (&holding, "pi"), (&same, "claude-code"), (&twice, "pi"), (&twice, "codex"), (&unnamed, " ")];
        assert_eq!(tokens.restore_foreground_leases(named), 2, "beside a draining slot, and the thread named twice once");
        let role_of = |base: &str, slot: &str, harness: &str| tokens.lease(&derived_slot_token(base, slot, harness)).map(|lease| lease.role);
        // Beside the draining slot: both served, each as its own harness.
        assert_eq!(role_of(&beside_base, "fg:pi", "pi"), Some(LeaseRole::Foreground));
        assert_eq!(role_of(&beside_base, "fg:claude-code", "claude-code"), Some(LeaseRole::Draining));
        assert!(matches!(tokens.whose_asks(&derived_slot_token(&beside_base, "fg:pi", "pi")), Whose::Thread(seat) if seat.harness.as_deref() == Some("pi")));
        assert!(matches!(tokens.whose_asks(&derived_slot_token(&beside_base, "fg:claude-code", "claude-code")), Whose::Thread(seat) if seat.harness.as_deref() == Some("claude-code")));
        // Its foreground holds a lease already: left as it is.
        assert_eq!(role_of(&holding_base, "fg:pi", "pi"), None);
        assert_eq!(tokens.lease(&held).map(|lease| (lease.role, lease.generation)), Some((LeaseRole::Foreground, 3)));
        // The draining lease on its very token: kept, its lapse with it.
        let kept = tokens.lease(&derived_slot_token(&same_base, "fg:claude-code", "claude-code")).unwrap();
        assert_eq!((kept.role, kept.generation, kept.expires_at.is_some()), (LeaseRole::Draining, 4, true));
        // Named twice: the first, alone; closed between turns.
        assert_eq!(role_of(&twice_base, "fg:pi", "pi"), Some(LeaseRole::Foreground));
        assert_eq!(role_of(&twice_base, "fg:codex", "codex"), None);
        assert_eq!(tokens.whose_asks(&derived_slot_token(&twice_base, "fg:pi", "pi")), Whose::Closed(twice.clone()));
        // No harness: nothing.
        assert!(tokens.leases.read().unwrap().by_token.values().all(|lease| lease.thread != unnamed));
        // As one at a time would have: nothing left to put back.
        assert!(!tokens.restore_foreground_lease(&beside, "pi") && !tokens.restore_foreground_lease(&twice, "codex"));
        let _ = std::fs::remove_dir_all(dir);
    }

    fn tokens(name: &str) -> (Arc<Tokens>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("pill-tokens-{name}-{}-{}", std::process::id(), random_hex(4).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        (Arc::new(Tokens::load(keys).unwrap()), dir)
    }

    /// The tokens as a hub started again on `dir` would have them.
    fn reloaded(dir: &std::path::Path) -> Tokens {
        Tokens::load(Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap())).unwrap()
    }

    /// `keys.db` closed for a move's copy, as `mobility::export` closes it.
    async fn copying(record: &crate::record::Record, keys: &Keys) {
        record.freeze(true).await;
        keys.closed_for_copy().await;
    }

    async fn called_off(record: &crate::record::Record, keys: &Keys) {
        keys.opened_after_copy();
        record.freeze(false).await;
    }

    /// A token taken away while a move copies `keys.db` is nobody's at once,
    /// and gone from disk once the copy is called off: a hub started again
    /// does not have it back.
    #[tokio::test]
    async fn a_token_taken_away_as_a_move_copies_the_hub_stays_gone_after_it_is_called_off() {
        let (tokens, dir) = tokens("undropped");
        let record = crate::record::Record::stopped();
        tokens.keys.moves_with(&record);
        let (thread, token) = seated(&tokens, ThreadState::Warm);
        let dropping = tokio::spawn(tokens.clone().drop_as_it_thaws(record.each_thaw()));

        copying(&record, &tokens.keys).await;
        tokens.forget(&thread).expect_err("the premise: refused as it is copied");
        assert!(!tokens.has(&thread) && tokens.thread_of(&token).is_none(), "nobody's at once");
        assert!(tokens.for_thread(&thread, 2).is_err(), "nor is one made meanwhile");
        assert_eq!(reloaded(&dir).thread_of(&token), Some(thread.clone()), "the premise: on disk still");

        called_off(&record, &tokens.keys).await;
        for _ in 0..500 {
            if tokens.undropped().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(tokens.keys.tokens().unwrap().is_empty(), "dropped from disk");
        let again = reloaded(&dir);
        assert!(!again.has(&thread) && again.thread_of(&token).is_none(), "and not back after a restart");

        // The hub gone with a later copy: nothing here waits for a thaw.
        record.found_demoted();
        tokio::time::timeout(Duration::from_secs(5), dropping).await.expect("it ends").unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The drop still owed takes no token made for the thread since, and one
    /// a second copy refuses waits for the next thaw.
    #[tokio::test]
    async fn a_drop_owed_never_takes_a_token_made_since() {
        let (tokens, dir) = tokens("undropped-remade");
        let record = crate::record::Record::stopped();
        tokens.keys.moves_with(&record);
        let (remade, old) = seated(&tokens, ThreadState::Warm);
        let gone = ThreadId::parse("thr_01JD0000000000000000000077").unwrap();
        tokens.for_thread(&gone, 1).unwrap();
        copying(&record, &tokens.keys).await;
        for thread in [&remade, &gone] {
            tokens.forget(thread).expect_err("the premise: refused as it is copied");
        }
        // Tried while a copy still refuses it.
        tokens.drop_undropped();
        assert_eq!(tokens.undropped().len(), 2, "refused again, owed still");
        called_off(&record, &tokens.keys).await;

        let new = tokens.for_thread(&remade, 2).unwrap();
        assert_ne!(new, old);
        tokens.drop_undropped();
        assert!(tokens.undropped().is_empty());
        assert_eq!(tokens.for_thread(&remade, 3).unwrap(), new);
        let again = reloaded(&dir);
        assert_eq!((again.thread_of(&new), again.thread_of(&old)), (Some(remade), None), "the new one is kept");
        assert!(!again.has(&gone));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Every drop owed goes in one write: where one cannot, none has, and all
    /// are owed still.
    #[tokio::test]
    async fn the_drops_owed_go_all_at_once_or_not_at_all() {
        let (tokens, dir) = tokens("undropped-batch");
        let record = crate::record::Record::stopped();
        tokens.keys.moves_with(&record);
        let threads: Vec<ThreadId> = (1..=3).map(|n| ThreadId::parse(&format!("thr_01JD000000000000000000008{n}")).unwrap()).collect();
        for thread in &threads {
            tokens.for_thread(thread, 1).unwrap();
        }
        copying(&record, &tokens.keys).await;
        for thread in &threads {
            tokens.forget(thread).expect_err("the premise: refused as it is copied");
        }
        called_off(&record, &tokens.keys).await;

        let beside = rusqlite::Connection::open(dir.join("keys.db")).unwrap();
        beside.busy_timeout(Duration::from_secs(5)).unwrap();
        beside.execute_batch(&format!("CREATE TRIGGER stuck BEFORE DELETE ON token WHEN OLD.thread = '{}' BEGIN SELECT RAISE(ABORT, 'stuck'); END", threads[1])).unwrap();
        tokens.drop_undropped();
        assert_eq!(tokens.undropped().len(), 3, "all owed still");
        assert_eq!(tokens.keys.tokens().unwrap().len(), 3, "and none dropped alone");

        beside.execute_batch("DROP TRIGGER stuck").unwrap();
        tokens.drop_undropped();
        assert!(tokens.undropped().is_empty());
        assert!(tokens.keys.tokens().unwrap().is_empty(), "dropped from disk");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A token taken away as the copy is called off is owed only once
    /// [`Tokens::forget`] lets the tokens go: the retry waits for it.
    #[test]
    fn a_drop_refused_just_before_the_thaw_is_not_missed() {
        let (tokens, dir) = tokens("undropped-late");
        let (thread, token) = seated(&tokens, ThreadState::Warm);
        // As `forget` stands, refused and yet to say so.
        let mut by_thread = tokens.by_thread.write().unwrap();
        by_thread.remove(&thread);
        tokens.by_token.write().unwrap().remove(&token);
        std::thread::scope(|scope| {
            let retry = scope.spawn(|| tokens.drop_undropped());
            std::thread::sleep(Duration::from_millis(50));
            assert!(!retry.is_finished(), "it waits its turn");
            tokens.undropped().insert(thread.clone());
            drop(by_thread);
        });
        assert!(tokens.undropped().is_empty());
        assert!(tokens.keys.tokens().unwrap().is_empty(), "dropped from disk");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The hub itself drops it: the task that waits for the thaw is run from
    /// its start.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_running_hub_drops_what_a_called_off_copy_refused() {
        let dir = std::env::temp_dir().join(format!("pill-tokens-hub-undropped-{}-{}", std::process::id(), random_hex(4).unwrap()));
        let config = crate::Config::at(dir.join("hub"));
        std::fs::create_dir_all(dir.join("hub")).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let thread = ThreadId::parse("thr_01JD0000000000000000000077").unwrap();
        hub.way.tokens.for_thread(&thread, 1).unwrap();
        let on_disk = || hub.keys.tokens().unwrap().iter().any(|(kept, _)| *kept == thread);
        copying(&hub.record, &hub.keys).await;
        hub.way.tokens.forget(&thread).expect_err("the premise: refused as it is copied");
        called_off(&hub.record, &hub.keys).await;
        for _ in 0..500 {
            if !on_disk() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(!on_disk(), "dropped once the copy was called off");
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Asks as a model request about to be refused does, waiting up to
    /// `wait`: what it is told, and after how long.
    async fn asked(tokens: &Tokens, token: &str, wait: Duration) -> (Whose, Duration) {
        let began = Instant::now();
        let whose = tokens.whose_asks_wait(token, wait).await;
        (whose, began.elapsed())
    }

    /// Asks as [`asked`] with a wait far past the test's own, does `then`
    /// once it waits, and gives what it is told: at once, never at the
    /// wait's end.
    async fn asked_while(tokens: &Arc<Tokens>, token: &str, what: &str, then: impl FnOnce()) -> Whose {
        let waiting = tokio::spawn({
            let (tokens, token) = (tokens.clone(), token.to_owned());
            async move { tokens.whose_asks_wait(&token, Duration::from_secs(60)).await }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!waiting.is_finished(), "{what}: waited for");
        then();
        tokio::time::timeout(Duration::from_secs(5), waiting).await.unwrap_or_else(|_| panic!("{what}: answered at once")).unwrap()
    }

    /// A thread whose last turn ended cleanly, idle while a shell it left
    /// running goes on: in its post-turn grace, or past it.
    fn waiting_on_a_shell(tokens: &Tokens, in_grace: bool) -> (ThreadId, String) {
        let (thread, token) = seated(tokens, ThreadState::Running);
        tokens.note_node_state(&thread, wire::LiveState::Running, false, true);
        tokens.seat(&row(&thread, ThreadState::Warm), SeatReach::default());
        tokens.note_node_state(&thread, wire::LiveState::Warm, false, true);
        if !in_grace {
            tokens.end_side_grace_now(&thread);
        }
        assert!(!tokens.turn_open(&thread), "a shell left running opens nothing");
        assert_eq!(matches!(tokens.whose_asks(&token), Whose::SideGrace(_)), in_grace);
        (thread, token)
    }

    /// A harness woken by its background work asks the model before its
    /// node's word of it is in: waited for, in the post-turn grace and past
    /// it, on the thread's token and its slot's lease, and served the moment
    /// that word comes, even one that says the background work is over.
    #[tokio::test]
    async fn a_wakes_first_request_is_served_once_its_nodes_word_is_in() {
        use wire::LiveState::{Running, Warm};
        let (tokens, dir) = tokens("wake-wait");
        for in_grace in [true, false] {
            for (state, holds_work, holds_background) in [(Warm, true, true), (Running, true, true), (Running, false, false)] {
                for leased in [false, true] {
                    let what = format!("in grace {in_grace}, {state:?} {holds_work} {holds_background}, leased {leased}");
                    let (thread, own) = waiting_on_a_shell(&tokens, in_grace);
                    let token = if leased { tokens.foreground_lease(&thread, "fg:claude-code", None, "claude-code", 1_900_000_000_000).unwrap() } else { own };
                    let whose = asked_while(&tokens, &token, &what, || {
                        tokens.note_node_state(&thread, state, holds_work, holds_background);
                    })
                    .await;
                    assert!(matches!(whose, Whose::Thread(seat) if seat.thread == thread), "{what}");
                }
            }
            // The record's own turn opening serves it too.
            let (thread, token) = waiting_on_a_shell(&tokens, in_grace);
            let whose = asked_while(&tokens, &token, "the record's turn", || {
                tokens.seat(&row(&thread, ThreadState::Running), SeatReach::default());
            })
            .await;
            assert!(matches!(whose, Whose::Thread(_)));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `itm_01MB9KH117EEVYVSGRV8AGAZFX`: a copy a hub move left serves no
    /// token, whatever its thread has going: a turn, the grace after one, a
    /// slot's lease or a system job. Each is closed, not unknown, and is on
    /// disk as it was. One that waits for a wake is answered at once, and
    /// the gateway is told of each. A copy called off closes none.
    #[tokio::test]
    async fn a_copy_a_move_left_serves_no_token() {
        let (tokens, dir) = tokens("moved-away");
        let record = crate::record::Record::stopped();
        tokens.keys.moves_with(&record);
        let told = Arc::new(Mutex::new(HashSet::<ThreadId>::new()));
        let ending = tokio::spawn(tokens.clone().end_once_demoted(record.each_thaw(), {
            let told = told.clone();
            move |thread| {
                told.lock().unwrap().insert(thread.clone());
            }
        }));
        let (running, runs) = seated(&tokens, ThreadState::Running);
        let leased = tokens.foreground_lease(&running, "fg:claude-code", None, "claude-code", 1_900_000_000_000).unwrap();
        let (graced, grace) = waiting_on_a_shell(&tokens, true);
        let (waiting, waits) = waiting_on_a_shell(&tokens, false);
        let job = tokens.open_ephemeral_seat("opencode", SeatReach::default(), 1_900_000_000_000).unwrap();
        let (asks, jobs) = (job.token().to_owned(), job.thread().clone());

        copying(&record, &tokens.keys).await;
        called_off(&record, &tokens.keys).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!ending.is_finished() && told.lock().unwrap().is_empty(), "a copy called off ends nothing");
        for token in [&runs, &leased, &asks] {
            assert!(matches!(tokens.whose_asks(token), Whose::Thread(_)), "served still");
        }
        assert!(matches!(tokens.whose_asks(&grace), Whose::SideGrace(_)));
        assert_eq!(tokens.caller(&runs), Some(running.clone()));
        assert!(tokens.turn_open(&running), "its token is said to be good");
        let kept = tokens.keys.tokens().unwrap();

        let whose = asked_while(&tokens, &waits, "a wake that will not come", || record.found_demoted()).await;
        assert!(matches!(whose, Whose::Closed(of) if of == waiting));
        for (what, token, thread) in [("a turn", &runs, &running), ("a lease", &leased, &running), ("a grace", &grace, &graced), ("a job", &asks, &jobs)] {
            assert!(matches!(tokens.whose_asks(token), Whose::Closed(of) if of == *thread), "{what}");
            assert_eq!(tokens.caller(token), None, "{what}");
        }
        assert!(!tokens.turn_open(&running), "nor is it said to be good");
        assert!(matches!(tokens.whose_asks("no token of any"), Whose::Unknown));
        tokio::time::timeout(Duration::from_secs(5), ending).await.expect("it ends").unwrap();
        assert_eq!(*told.lock().unwrap(), HashSet::from([running, graced, waiting, jobs]), "the gateway is told of each");
        assert_eq!(tokens.keys.tokens().unwrap(), kept, "on disk as they were");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// No wake heard of in time: refused as it was, once the wait is over.
    #[tokio::test]
    async fn a_wake_never_heard_of_is_refused_after_the_wait() {
        let (tokens, dir) = tokens("wake-none");
        let wait = Duration::from_millis(120);
        for in_grace in [true, false] {
            let (thread, token) = waiting_on_a_shell(&tokens, in_grace);
            // Other threads' changes meanwhile never end or lengthen it.
            let busy = tokio::spawn({
                let tokens = tokens.clone();
                async move {
                    loop {
                        seated(&tokens, ThreadState::Running);
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                }
            });
            let (whose, after) = asked(&tokens, &token, wait).await;
            busy.abort();
            assert!(after >= wait && after < Duration::from_secs(5), "{after:?}");
            match whose {
                Whose::SideGrace(seat) if in_grace => assert_eq!(seat.thread, thread),
                Whose::Closed(closed) if !in_grace => assert_eq!(closed, thread),
                other => panic!("refused: {other:?}"),
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Only a thread that may wake by itself is waited for: one with no
    /// background work, held, parked, refused (its node still running what
    /// was refused) or ended, or a lease that no longer holds, is answered
    /// at once.
    #[tokio::test]
    async fn a_thread_that_may_not_wake_is_never_waited_for() {
        use wire::LiveState::{Asleep, Running, Warm};
        let (tokens, dir) = tokens("wake-refused");
        let held = || SeatReach { held: true, ..SeatReach::default() };
        let mut refused: Vec<(&str, String)> = Vec::new();
        for in_grace in [true, false] {
            let (thread, token) = waiting_on_a_shell(&tokens, in_grace);
            tokens.note_node_state(&thread, Warm, false, false);
            refused.push(("idle, nothing in the background", token));
        }
        let (thread, token) = waiting_on_a_shell(&tokens, true);
        tokens.note_node_state(&thread, Asleep, false, true);
        refused.push(("asleep", token));
        let (thread, token) = waiting_on_a_shell(&tokens, true);
        tokens.seat(&row(&thread, ThreadState::Parked), SeatReach::default());
        refused.push(("parked", token));
        let (thread, token) = waiting_on_a_shell(&tokens, true);
        tokens.seat(&row(&thread, ThreadState::Warm), held());
        refused.push(("held", token));
        for in_grace in [true, false] {
            let (thread, token) = waiting_on_a_shell(&tokens, in_grace);
            tokens.note_node_state(&thread, Running, false, true);
            tokens.refuse_node_turn(&thread, 1);
            refused.push(("refused, nothing said since", token));
            let (thread, token) = waiting_on_a_shell(&tokens, in_grace);
            tokens.note_node_state(&thread, Running, false, true);
            tokens.refuse_node_turn(&thread, 1);
            tokens.note_node_state(&thread, Running, true, true);
            refused.push(("refused, its node still running it", token));
        }
        // Stopped, and its shells went with it.
        for (state, holds_background) in [(Warm, false), (Asleep, true)] {
            let (_, token) = stopped_leaving_a_shell(&tokens, state, holds_background);
            refused.push(("stopped, nothing left running", token));
        }
        let (thread, token) = waiting_on_a_shell(&tokens, true);
        tokens.seat(&row(&thread, ThreadState::Archived), SeatReach::default());
        // Unarchived: nothing said before it was archived counts.
        tokens.seat(&row(&thread, ThreadState::Warm), SeatReach::default());
        refused.push(("archived and back", token));
        let (thread, _) = waiting_on_a_shell(&tokens, true);
        let lapsed = tokens.issue_lease(&thread, "fg:claude-code", 0, "claude-code", LeaseRole::Foreground, Some(Duration::ZERO)).unwrap();
        refused.push(("a lapsed lease", lapsed));
        let (thread, _) = waiting_on_a_shell(&tokens, true);
        let stale = tokens.issue_lease(&thread, "fg:claude-code", 3, "claude-code", LeaseRole::Foreground, None).unwrap();
        tokens.leases.write().unwrap().fences.insert(thread, 4);
        refused.push(("a stale lease", stale));
        for (what, token) in refused {
            let (whose, after) = asked(&tokens, &token, Duration::from_secs(60)).await;
            assert!(matches!(whose, Whose::Closed(_) | Whose::SideGrace(_)), "{what}: {whose:?}");
            assert!(after < Duration::from_secs(1), "{what}: {after:?}");
        }
        let (thread, token) = waiting_on_a_shell(&tokens, true);
        tokens.end(&thread);
        assert_eq!(asked(&tokens, &token, Duration::from_secs(60)).await.0, Whose::Ended(thread));
        assert_eq!(asked(&tokens, "nobody's", Duration::from_secs(60)).await.0, Whose::Unknown);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What ends a thread's leave to wake ends the wait at once, refused.
    #[tokio::test]
    async fn a_wait_ends_the_moment_its_thread_may_wake_no_longer() {
        use wire::LiveState::{Asleep, Warm};
        type Ends = fn(&Tokens, &ThreadId);
        let ends: [(&str, Ends); 8] = [
            ("asleep", |tokens, thread| {
                let _ = tokens.note_node_state(thread, Asleep, false, false);
            }),
            ("its work over", |tokens, thread| {
                let _ = tokens.note_node_state(thread, Warm, false, false);
            }),
            ("parked", |tokens, thread| {
                let _ = tokens.seat(&row(thread, ThreadState::Parked), SeatReach::default());
            }),
            ("held", |tokens, thread| {
                let _ = tokens.seat(&row(thread, ThreadState::Warm), SeatReach { held: true, ..SeatReach::default() });
            }),
            ("its node gone", |tokens, thread| {
                let _ = tokens.clear_holds_work_for([thread]);
            }),
            ("its node back, saying nothing of it", |tokens, thread| {
                assert_eq!(tokens.await_word([thread], 1), 1);
                assert!(tokens.clear_unconfirmed(1).is_empty(), "no seat was open");
            }),
            ("archived", |tokens, thread| {
                let _ = tokens.seat(&row(thread, ThreadState::Archived), SeatReach::default());
            }),
            ("removed", |tokens, thread| {
                let _ = tokens.end(thread);
            }),
        ];
        let (tokens, dir) = tokens("wake-ends");
        for in_grace in [true, false] {
            for (what, end) in ends {
                let (thread, token) = waiting_on_a_shell(&tokens, in_grace);
                let whose = asked_while(&tokens, &token, what, || end(&tokens, &thread)).await;
                assert!(!matches!(whose, Whose::Thread(_) | Whose::Unknown | Whose::Away), "{what}: {whose:?}");
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A thread whose turn was stopped as its node ran it, the node then
    /// saying `state` and whether a shell the turn left is running still,
    /// and the record having ended the turn: closed, with no grace.
    fn stopped_leaving_a_shell(tokens: &Tokens, state: wire::LiveState, holds_background: bool) -> (ThreadId, String) {
        let (thread, token) = seated(tokens, ThreadState::Running);
        tokens.note_node_state(&thread, wire::LiveState::Running, false, true);
        tokens.refuse_node_turn(&thread, 1);
        tokens.note_node_state(&thread, state, false, holds_background);
        tokens.seat(&row(&thread, ThreadState::Warm), SeatReach::default());
        assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()), "stopped: closed, no grace");
        (thread, token)
    }

    /// A shell outlives the stop of the turn that began it, and wakes the
    /// harness as any other does: once the node says it runs none, that
    /// wake's first request is waited for too, on the thread's token and
    /// its slot's lease. The wait opens nothing: with no wake it is refused
    /// as before, and a turn refused meanwhile ends it.
    #[tokio::test]
    async fn a_shell_that_outlives_a_stop_may_wake_its_thread_and_opens_nothing() {
        use wire::LiveState::{Running, Warm};
        let (tokens, dir) = tokens("wake-after-stop");
        for leased in [false, true] {
            let stopped = || {
                let (thread, own) = stopped_leaving_a_shell(&tokens, Warm, true);
                let token = if leased { tokens.foreground_lease(&thread, "fg:claude-code", None, "claude-code", 1_900_000_000_000).unwrap() } else { own };
                (thread, token)
            };
            for (state, holds_work) in [(Running, false), (Warm, true)] {
                let (thread, token) = stopped();
                let whose = asked_while(&tokens, &token, "the shell's wake", || {
                    tokens.note_node_state(&thread, state, holds_work, false);
                })
                .await;
                assert!(matches!(whose, Whose::Thread(seat) if seat.thread == thread), "{state:?}, leased {leased}");
            }

            // No wake: refused once the wait is over, never served.
            let (thread, token) = stopped();
            let wait = Duration::from_millis(120);
            let (whose, after) = asked(&tokens, &token, wait).await;
            assert_eq!(whose, Whose::Closed(thread.clone()));
            assert!(after >= wait, "{after:?}");
            assert!(!tokens.turn_open(&thread));

            // Held meanwhile: refused at once, its wake opening nothing.
            let (thread, token) = stopped();
            let whose = asked_while(&tokens, &token, "held", || {
                tokens.seat(&row(&thread, ThreadState::Warm), SeatReach { held: true, ..SeatReach::default() });
            })
            .await;
            assert_eq!(whose, Whose::Closed(thread.clone()));
            tokens.note_node_state(&thread, Running, true, true);
            assert_eq!(asked(&tokens, &token, Duration::from_secs(60)).await.0, Whose::Closed(thread));

            // Its wake refused: closed at once, whatever its node says of it
            // until it says it runs none.
            let (thread, token) = stopped();
            tokens.note_node_state(&thread, Running, true, true);
            tokens.refuse_node_turn(&thread, 3);
            tokens.note_node_state(&thread, Running, true, true);
            let (whose, after) = asked(&tokens, &token, Duration::from_secs(60)).await;
            assert_eq!(whose, Whose::Closed(thread));
            assert!(after < Duration::from_secs(1), "{after:?}");
        }

        // A stop as its node idles stops nothing it runs: its shell may
        // wake it still, and a request already waited for goes on waiting.
        let (thread, token) = waiting_on_a_shell(&tokens, true);
        let whose = asked_while(&tokens, &token, "a stop with nothing running", || {
            tokens.refuse_node_turn(&thread, 1);
            assert_eq!(tokens.whose_asks(&token), Whose::Closed(thread.clone()), "its grace is over");
            tokens.note_node_state(&thread, Running, false, false);
        })
        .await;
        assert!(matches!(whose, Whose::Thread(seat) if seat.thread == thread));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A token taken away or changed as a request waits on it ends the wait
    /// at once: revoked, forgotten, lapsed or superseded, it is refused; its
    /// slot left draining, it is served as that slot's.
    #[tokio::test]
    async fn a_wait_ends_the_moment_its_token_changes() {
        const SLOT: &str = "fg:claude-code";
        const NOW: Millis = 1_900_000_000_000;
        type Change = fn(&Tokens, &ThreadId, &str);
        let gone: [(&str, Change); 7] = [
            ("its lease revoked", |tokens, _, token| assert!(tokens.revoke_lease(token))),
            ("its slot revoked", |tokens, thread, _| assert_eq!(tokens.revoke_slot(thread, SLOT), 1)),
            ("a newer foreground", |tokens, thread, _| {
                tokens.foreground_lease(thread, "fg:codex", Some(1), "codex", NOW).unwrap();
            }),
            ("a newer foreground issued", |tokens, thread, _| {
                tokens.issue_lease(thread, "fg:codex", 1, "codex", LeaseRole::Foreground, None).unwrap();
            }),
            ("another slot promoted", |tokens, thread, _| {
                tokens.issue_lease(thread, "fg:codex", 0, "codex", LeaseRole::Draining, None).unwrap();
                assert!(tokens.promote_slot_to_foreground(thread, "fg:codex", 1).is_some());
            }),
            ("lapsed and pruned", |tokens, thread, token| {
                tokens.leases.write().unwrap().by_token.get_mut(token).unwrap().expires_at = Some(Instant::now());
                assert!(tokens.prune_lapsed(thread));
            }),
            ("forgotten", |tokens, thread, _| tokens.forget(thread).unwrap()),
        ];
        let (tokens, dir) = tokens("wake-token");
        for in_grace in [true, false] {
            for (what, change) in gone {
                let (thread, _) = waiting_on_a_shell(&tokens, in_grace);
                let token = tokens.foreground_lease(&thread, SLOT, None, "claude-code", NOW).unwrap();
                let whose = asked_while(&tokens, &token, what, || change(&tokens, &thread, &token)).await;
                assert_eq!(whose, Whose::Unknown, "{what}");
            }
            let (thread, token) = waiting_on_a_shell(&tokens, in_grace);
            let whose = asked_while(&tokens, &token, "the thread's own token forgotten", || tokens.forget(&thread).unwrap()).await;
            assert_eq!(whose, Whose::Unknown);

            let (thread, _) = waiting_on_a_shell(&tokens, in_grace);
            let token = tokens.foreground_lease(&thread, SLOT, None, "claude-code", NOW).unwrap();
            let whose = asked_while(&tokens, &token, "left draining", || assert_eq!(tokens.demote_slot_to_draining(&thread, SLOT, DRAIN_LEASE_TTL), 1)).await;
            assert!(matches!(whose, Whose::Thread(seat) if seat.thread == thread && seat.harness.as_deref() == Some("claude-code")));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Requests waiting are told of what may end a wait and nothing else:
    /// the hub's other traffic, said again or of a thread nobody can be
    /// waiting on, wakes none of them.
    #[tokio::test]
    async fn only_what_may_end_a_wait_wakes_those_waiting() {
        use wire::LiveState::{Running, Warm};
        const SLOT: &str = "fg:claude-code";
        let (tokens, dir) = tokens("wake-quiet");
        let told = |then: &dyn Fn()| {
            let changed = tokens.seats_changed.notified();
            tokio::pin!(changed);
            assert!(!changed.as_mut().enable());
            then();
            changed.as_mut().enable()
        };
        let seat = |thread: &ThreadId, state| {
            tokens.seat(&row(thread, state), SeatReach::default());
        };
        let (thread, _) = waiting_on_a_shell(&tokens, true);
        let other = SeatReach { eligible: vec!["another-account".into()], ..SeatReach::default() };

        assert!(!told(&|| seat(&thread, ThreadState::Warm)), "the same row");
        assert!(!told(&|| assert!(tokens.seat(&row(&thread, ThreadState::Warm), other.clone()))), "other accounts");
        assert!(!told(&|| assert_eq!(tokens.seat_unless_newer(&row(&thread, ThreadState::Warm), SeatReach::default(), tokens.seat_generation()), Some(true))), "a reseat");
        assert!(!told(&|| assert!(!tokens.note_node_state(&thread, Warm, false, true))), "the same word");
        assert!(!told(&|| assert_eq!(tokens.await_word([&thread], 1), 1)), "its node back");
        assert!(!told(&|| assert!(tokens.clear_unconfirmed(9).is_empty())), "another reconnection's");
        assert!(!told(&|| {
            tokens.foreground_lease(&thread, SLOT, None, "claude-code", 1_900_000_000_000).unwrap();
        }), "its first lease");
        assert!(!told(&|| {
            tokens.foreground_lease(&thread, SLOT, None, "claude-code", 1_900_000_000_000).unwrap();
        }), "its lease again");
        assert!(!told(&|| assert_eq!(tokens.revoke_slot(&thread, "fg:codex"), 0)), "a slot with no lease");
        assert!(!told(&|| assert!(!tokens.revoke_lease("nobody's"))), "no lease");
        assert!(!told(&|| assert!(!tokens.prune_lapsed(&thread))), "nothing lapsed");
        assert!(told(&|| assert!(tokens.note_node_state(&thread, Running, false, true))), "its wake");
        assert!(!told(&|| assert!(!tokens.note_node_state(&thread, Running, true, true))), "served already");
        assert!(!told(&|| seat(&thread, ThreadState::Running)), "the record's turn, served already");
        assert!(!told(&|| assert!(!tokens.note_node_state(&thread, Warm, false, true))), "its node done first");
        assert!(!told(&|| seat(&thread, ThreadState::Warm)), "closed, and may wake: nobody waited while it was served");
        assert!(told(&|| assert!(!tokens.note_node_state(&thread, Warm, false, false))), "its shell over");
        assert!(!told(&|| assert!(!tokens.note_node_state(&thread, Warm, false, true))), "another shell");
        assert!(told(&|| assert!(tokens.end(&thread))), "removed");
        assert!(!told(&|| assert!(!tokens.end(&thread))), "removed already");
        assert!(!told(&|| assert!(tokens.clear_holds_work_for([&thread]).is_empty())), "nothing held");

        // One with nothing in the background is never waited on: closing it
        // wakes nobody, and its turn opening does.
        let (idle, _) = seated(&tokens, ThreadState::Warm);
        assert!(told(&|| seat(&idle, ThreadState::Running)), "opened");
        assert!(!told(&|| seat(&idle, ThreadState::Warm)), "closed");
        assert!(!told(&|| seat(&idle, ThreadState::Parked)), "parked, closed already");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A system job's seat's id comes from the generator the tokens share
    /// (the hub's, [`Tokens::load_sharing`]), never a throwaway one:
    /// bracketed in one millisecond between two ids the shared generator
    /// made one after the other, so no other generator's id falls between.
    #[test]
    fn an_ephemeral_seats_id_comes_from_the_shared_generator() {
        let dir = std::env::temp_dir().join(format!("pill-tokens-shared-ids-{}-{}", std::process::id(), random_hex(4).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let ids: Arc<Mutex<IdGen>> = Arc::default();
        let tokens = Arc::new(Tokens::load_sharing(keys, ids.clone()).unwrap());
        let now: Millis = 1_900_000_000_000;
        let reach = || SeatReach { root: None, compartment: None, eligible: vec!["Broad".into()], held: false, prefer: Vec::new() };
        let a: ThreadId = ids.lock().unwrap().id(now);
        let first = tokens.open_ephemeral_seat("opencode", reach(), now).unwrap();
        let b: ThreadId = ids.lock().unwrap().id(now);
        let second = tokens.open_ephemeral_seat_for("codex", reach(), now, None, None).unwrap();
        let c: ThreadId = ids.lock().unwrap().id(now);
        assert!(&a < first.thread() && first.thread() < &b, "a seat's id between the shared ids: {a}, {}, {b}", first.thread());
        assert!(&b < second.thread() && second.thread() < &c, "a seat's id between the shared ids: {b}, {}, {c}", second.thread());
        for seat in [&first, &second] {
            assert_eq!(seat.thread().made_at(), now, "made at the millisecond given: {}", seat.thread());
        }
        drop((first, second));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The hub starts its tokens on its one generator: a system job's seat,
    /// opened on a started hub, has its id bracketed in one frozen
    /// millisecond between two ULIDs the hub made one after the other, so
    /// tokens the hub gave a generator of their own would fail this.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_ephemeral_seats_id_comes_from_the_hubs_generator() {
        let dir = std::env::temp_dir().join(format!("pill-hub-seat-ids-{}-{}", std::process::id(), random_hex(4).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        let now = crate::Clock::now(clock.as_ref());
        let reach = SeatReach { root: None, compartment: None, eligible: vec!["Broad".into()], held: false, prefer: Vec::new() };
        let a = hub.way.fresh_ulid();
        let seat = hub.tokens.open_ephemeral_seat("opencode", reach, now).unwrap();
        let b = hub.way.fresh_ulid();
        let made = &seat.thread().as_str()[4..];
        assert!(a.as_str() < made && made < b.as_str(), "a seat's id between the hub's: {a}, {}, {b}", seat.thread());
        assert_eq!(seat.thread().made_at(), now, "made at the hub's clock: {}", seat.thread());
        drop(seat);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A system job's seat: served for model requests by its eligible
    /// accounts alone, never a caller of the hub's tools, never written to
    /// `keys.db`, and gone (the gateway told) when dropped.
    #[test]
    fn an_ephemeral_seat_asks_models_only_and_goes_when_dropped() {
        let (tokens, dir) = tokens("ephemeral");
        let reach = SeatReach { root: None, compartment: None, eligible: vec!["Broad".into()], held: false, prefer: Vec::new() };
        let told = Arc::new(Mutex::new(Vec::<ThreadId>::new()));
        let seat = tokens.open_ephemeral_seat("opencode", reach, 1_900_000_000_000).unwrap();
        let told2 = told.clone();
        let seat = seat.on_gone(move |thread| told2.lock().unwrap().push(thread.clone()));
        let (token, thread) = (seat.token().to_owned(), seat.thread().clone());
        assert!(tokens.is_ephemeral(&thread));
        match tokens.whose_asks(&token) {
            Whose::Thread(found) => {
                assert_eq!(found.thread, thread);
                assert_eq!(found.harness.as_deref(), Some("opencode"));
                assert_eq!(found.eligible, Some(vec!["Broad".to_owned()]));
            }
            _ => panic!("the job's token asks models"),
        }
        assert_eq!(tokens.caller(&token), None, "never a caller of the hub's tools");
        assert!(matches!(tokens.whose_now(&token), Whose::Unknown));
        assert!(!tokens.has(&thread) && tokens.thread_of(&token).is_none(), "nothing kept as a thread's token");
        assert!(tokens.keys.tokens().unwrap().is_empty(), "nothing written to keys.db");
        assert!(tokens.was_ephemeral(&thread));
        drop(seat);
        assert!(!tokens.is_ephemeral(&thread));
        assert!(tokens.was_ephemeral(&thread), "known for what it was after it went");
        assert!(matches!(tokens.whose_asks(&token), Whose::Unknown), "gone with its seat");
        assert_eq!(*told.lock().unwrap(), [thread], "the gateway is told once");
        let _ = std::fs::remove_dir_all(dir);
    }
}
