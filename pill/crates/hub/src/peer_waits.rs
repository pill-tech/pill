//! The turns that wait on a blocking peer question (`thread_ask_peer` with
//! `blocking`), and what ends each wait: the answer, the asked thread
//! giving it back unanswered, the wait's time running out
//! (`ThreadPeerWaited`), the asking turn ending, or its node giving the
//! call up.
//!
//! The tools' call that asks watches its thread *before* it sends the
//! command, so nothing the runner reads after the record took the question
//! can be missed, however fast the peer answers. What ends a wait is kept
//! only while a call watches that thread, and a watch goes when its call
//! does (dropped, done or given up), so nothing is left behind.
//!
//! What the runner settles is taken by a call only while that call still
//! waits on that very question and its node has not given it up:
//! [`PeerWaits::settle`] says whether one did, and when none did the runner
//! delivers the outcome another way (a steer into the asking turn, which
//! outlives it), so no answer is ever dropped. A call that stops waiting
//! looks once more at what was settled, under the same lock: it takes an
//! outcome settled before it stopped waiting and before it was given up,
//! and leaves one settled after either to the runner. So an outcome is
//! either taken by it or left to the runner, never neither and never both.
//!
//! A call's question has no name here until the record answers its command
//! ([`PeerWatch::asked`]), and the peer may answer before that: a call sent
//! again after a hub restart, its question out all along, most of all. An
//! outcome settled in between is held for the call
//! ([`PeerWaits::settle_or_hold`]), told to nobody: the call whose question
//! proves to be that one takes it; once every call it is held for is named
//! another, given up or gone unnamed, it is let go, to an `op_wait` that
//! watches it, else to the runner ([`PeerWaits::set_fallback`]).
//!
//! The same goes for an `op_wait` on a question's handle (`pa_<id>`,
//! [`PeerWaits::watch_op`]), whatever the question was asked as: every
//! outcome is settled here ([`PeerWaits::settle_op`]), kept a while for a
//! wait that comes later (as delivered already), and one that would have
//! been steered into the asking turn is taken by an `op_wait` still
//! watching it instead. Should that wait be dropped before it answers it
//! (its node gave it up, or a wait on several was cut short), the last
//! watch to go hands the outcome back to the runner, which steers it as it
//! would have ([`PeerWaits::set_fallback`]): never lost. So does one that
//! answered with it, where its node has not the answer: it refused it, gave
//! the call up, or said nothing by the turn's end ([`TakenPeer`]).
//!
//! The record closes a question before the runner settles it here. So the
//! questions asked through this hub and not settled yet are kept too
//! ([`PeerWaits::note_asked`], at most [`ASKED_KEPT`]): an `op_wait` that
//! comes in between knows the question for its thread's own, its outcome on
//! its way, whatever its transcript says of it. A thread archived, removed
//! or parked keeps none of them ([`PeerWaits::turn_ended`]): an archived
//! one's are told no outcome.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use pill_proto::ThreadId;
use tokio::sync::watch;

/// What ended a blocking peer question's wait.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PeerOutcome {
    /// The asked thread answered.
    Answered { by: String, text: String },
    /// The asked thread will not answer (its turn ended, it was archived,
    /// stuck or removed), with why.
    Unanswered { by: String, text: String },
    /// The time the question set ran out: the question stays open, and a
    /// later answer still reaches the asker.
    Waited { why: String },
}

/// What a watched thread has been told since it was first watched.
#[derive(Clone, Debug)]
enum Told {
    /// A question's outcome, by the question's id.
    Question(String, PeerOutcome),
    /// One of its turns ended (`None`: whichever it runs, as when it is
    /// archived, removed or parked).
    TurnEnded(Option<String>),
    /// The node gave up the call of this id.
    Cancelled(String),
}

/// A watch still waiting: the call it is for, the question once the
/// record has named it, and whether its node gave the call up. A call
/// given up takes no outcome from then on, even before its task wakes to
/// stop waiting: what is settled for it is the runner's to deliver.
struct Open {
    call: String,
    question: Option<String>,
    given_up: bool,
}

struct Slot {
    /// What it was told, each with its number: a watch reads only what was
    /// told since it began.
    told: watch::Sender<Vec<(u64, Told)>>,
    /// The number of what it is told next.
    next_told: u64,
    /// Every watch of the thread, by its number: those still waiting.
    open: HashMap<u64, Open>,
    /// How many watches of the thread are alive, waiting or not.
    watchers: usize,
    /// The outcomes settled while no call was known to wait on them and
    /// some call's question had no name yet.
    held: Vec<Held>,
}

/// An outcome held for the calls whose question may yet prove to be its own
/// ([`PeerWaits::settle_or_hold`]). No watch is told of it, nor is it settled
/// for an `op_wait`, until one of them claims it or the last lets it go
/// ([`Inner::named`]).
struct Held {
    question: String,
    outcome: PeerOutcome,
    /// The watches it is held for: each unnamed yet, and not given up. Never
    /// empty.
    by: Vec<u64>,
    /// What the runner delivers when it is none of theirs.
    back: PeerFallback,
}

/// Who has an outcome, as [`PeerWaits::settle_or_hold`] says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettledFor {
    /// A call waits on that very question, and takes it.
    Call,
    /// A call may yet prove to wait on it. Whoever has it in the end, it is
    /// settled here then (for an `op_wait` too): nothing is left to the
    /// caller.
    Held,
    /// No call: it is the caller's to deliver.
    Nobody,
}

impl Slot {
    /// Whether a call still waiting on `question` takes its outcome.
    fn waits_on(&self, question: &str) -> bool {
        self.open.values().any(|open| !open.given_up && open.question.as_deref() == Some(question))
    }

    fn tell(&mut self, told: Told) {
        let at = self.next_told;
        self.next_told += 1;
        self.told.send_modify(|all| all.push((at, told)));
    }

    /// Tells `question`'s outcome to a call that takes it, or may yet prove
    /// to. That its time ran out, told before, is told no more: the outcome
    /// came while the call still waited (asked again, its wait set anew),
    /// and the call would read the first alone.
    fn tell_outcome(&mut self, question: &str, outcome: PeerOutcome) {
        if !matches!(outcome, PeerOutcome::Waited { .. }) {
            self.told.send_modify(|all| all.retain(|(_, told)| !matches!(told, Told::Question(of, PeerOutcome::Waited { .. }) if of == question)));
        }
        self.tell(Told::Question(question.to_owned(), outcome));
    }
}

/// The most outcomes kept for `op_wait`s that come after they settled.
pub const SETTLED_KEPT: usize = 512;

/// The most questions kept as asked and not settled yet, the oldest let go
/// first: one let go is known by the record and its asker's transcript
/// alone, as one asked before this hub started is.
pub const ASKED_KEPT: usize = 512;

/// What the runner would have steered into the asking turn, handed back to
/// it when the `op_wait` (or `op_cancel`) that took it instead is dropped
/// before it answers, or its node has not the answer ([`TakenPeer`]); or
/// when no blocking call it was held for proves to wait on it
/// ([`PeerWaits::settle_or_hold`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeerFallback {
    pub asker: ThreadId,
    pub question: String,
    pub by: String,
    pub answered: bool,
    pub text: String,
    /// The record's event the outcome came in, for the steer's id.
    pub seq: u64,
    /// When that event was: when the answer was sent, as its steer says.
    pub at: pill_proto::Millis,
    /// The asking turn it goes into, while that runs.
    pub turn: Option<String>,
    /// The routine whose run the answer was given on (invariant 9): the
    /// steer handed back keeps that run's mark, as the runner's would.
    pub routine: Option<pill_proto::RoutineId>,
}

/// A question's outcome as `op_wait` reads it: whether its asking thread
/// has had it yet (`delivered_to_thread`), and what to steer should the
/// wait holding it be dropped first. One the record `queued` as a message
/// for its asker (its asking turn was over, or runs on without waiting for
/// it and is of another routine's run than the answer) counts as delivered
/// here: the record knows whether a turn took that message yet, and a wait
/// that answers it has it let go there (`hub.peer_observed`). So a queued
/// outcome keeps `delivered_to_thread` true ([`PeerOpWatch::undelivered`]
/// false), and `op_wait` with `mode: "any"` never answers early for it; but
/// while the turn that asked still runs (`asking_turn`) and no wait read
/// it, it is news to that turn, which nothing else brings it to.
struct SettledPeer {
    outcome: PeerOutcome,
    delivered_to_thread: bool,
    fallback: Option<PeerFallback>,
    queued: bool,
    /// The turn that asked, while it runs: only of one `queued`.
    asking_turn: Option<String>,
}

/// The `op_wait`s watching one question: what wakes them, and how many.
struct OpSlot {
    tx: watch::Sender<bool>,
    waiters: usize,
}

type OpKey = (ThreadId, String);

#[derive(Default)]
struct Inner {
    slots: HashMap<ThreadId, Slot>,
    /// The `op_wait`s watching each question, by its asker and its id.
    ops: HashMap<OpKey, OpSlot>,
    /// The outcomes settled lately, by asker and question, and the order
    /// they came in (at most [`SETTLED_KEPT`]).
    settled: HashMap<OpKey, SettledPeer>,
    settled_order: VecDeque<OpKey>,
    /// The questions asked through this hub and not settled yet, by asker
    /// and question, oldest first (at most [`ASKED_KEPT`]).
    asked: VecDeque<OpKey>,
    /// Calls the node gave up before they watched, by thread and call: a
    /// watch begun for one is given up at once. Kept only while the call
    /// is in flight ([`PeerWaits::call_done`]).
    given_up: std::collections::HashSet<(ThreadId, String)>,
    next: u64,
}

/// The waits of every thread with a blocking peer question out. Shared by
/// the runner, which settles them, and the tools, which wait on them.
#[derive(Default)]
pub struct PeerWaits {
    inner: Mutex<Inner>,
    /// How an outcome an `op_wait` took and never answered, or one held for
    /// a call that never waited on it, goes back to the runner
    /// ([`PeerWaits::set_fallback`]).
    fallback: OnceLock<Box<dyn Fn(PeerFallback) + Send + Sync>>,
}

impl PeerWaits {
    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Starts watching `thread` for its call `call`, before the question is
    /// sent: everything settled for it from now on is kept for the watch
    /// until it is dropped, and nothing told before is its own. A call its
    /// node gave up already starts given up.
    pub fn watch(self: &Arc<Self>, thread: &ThreadId, call: &str) -> PeerWatch {
        let mut inner = self.inner();
        inner.next += 1;
        let id = inner.next;
        let given_up = inner.given_up.contains(&(thread.clone(), call.to_owned()));
        let slot = inner.slots.entry(thread.clone()).or_insert_with(|| Slot { told: watch::channel(Vec::new()).0, next_told: 0, open: HashMap::new(), watchers: 0, held: Vec::new() });
        slot.watchers += 1;
        slot.open.insert(id, Open { call: call.to_owned(), question: None, given_up });
        let since = slot.next_told;
        if given_up {
            slot.tell(Told::Cancelled(call.to_owned()));
        }
        let told = slot.told.subscribe();
        PeerWatch { waits: self.clone(), thread: thread.clone(), id, since, told }
    }

    /// A question of `thread`'s that its turn waited on has its outcome.
    /// True when a call still waiting on that very question takes it;
    /// false when none does (a call its node gave up counts as none), and
    /// the outcome is the caller's to deliver. For an outcome nothing need
    /// steer: a wait's time run out, one the record queued, or one the asker
    /// withdrew. Any other goes through [`PeerWaits::settle_or_hold`].
    pub fn settle(&self, thread: &ThreadId, question: &str, outcome: PeerOutcome) -> bool {
        let mut inner = self.inner();
        let Some(slot) = inner.slots.get_mut(thread) else { return false };
        let waits = slot.waits_on(question);
        // Told whether a call is known to wait on it or not: a watch that
        // has not had its question named yet may prove to be this one's.
        slot.tell_outcome(question, outcome);
        waits
    }

    /// [`PeerWaits::settle`] for an outcome the runner steers (`back`) when
    /// no call takes it. A call whose question the record has not named here
    /// may yet prove to wait on it: it is held for such calls, and nobody is
    /// told of it meanwhile, no `op_wait` either. The call whose question
    /// proves to be this one takes it, even one begun since. Named another,
    /// given up or gone, the last of those it is held for lets it go: to an
    /// `op_wait` watching it, else to the runner
    /// ([`PeerWaits::set_fallback`]). So it is delivered once, whichever of
    /// the call's naming and this comes first.
    pub fn settle_or_hold(&self, thread: &ThreadId, question: &str, outcome: PeerOutcome, back: PeerFallback) -> SettledFor {
        let mut inner = self.inner();
        let Some(slot) = inner.slots.get_mut(thread) else { return SettledFor::Nobody };
        if slot.waits_on(question) {
            slot.tell_outcome(question, outcome);
            return SettledFor::Call;
        }
        let by: Vec<u64> = slot.open.iter().filter(|(_, open)| !open.given_up && open.question.is_none()).map(|(id, _)| *id).collect();
        if by.is_empty() {
            return SettledFor::Nobody;
        }
        slot.held.push(Held { question: question.to_owned(), outcome, by, back });
        SettledFor::Held
    }

    /// A turn of `thread`'s ended (`None`: whichever turn it runs): a call
    /// of that turn's still waiting stops waiting (the record ended its
    /// wait with the turn), and what the record queued for the thread is
    /// news to no turn of its any more: its message brings it.
    ///
    /// `None` is a thread archived, removed or parked: its questions are
    /// kept as asked no longer. The record tells an archived asker nothing
    /// of what comes back, so one answered meanwhile would never settle
    /// here, and would read as still on its way once the thread is
    /// restored. One still open is found in the record all the same.
    pub fn turn_ended(&self, thread: &ThreadId, turn: Option<&str>) {
        let mut inner = self.inner();
        if turn.is_none() {
            inner.asked.retain(|(of, _)| of != thread);
        }
        for (_, settled) in inner.settled.iter_mut().filter(|((of, _), _)| of == thread) {
            if turn.is_none() || settled.asking_turn.as_deref() == turn {
                settled.asking_turn = None;
            }
        }
        if let Some(slot) = inner.slots.get_mut(thread) {
            slot.tell(Told::TurnEnded(turn.map(str::to_owned)));
        }
    }

    /// The node gave up `thread`'s call `call`: a watch of it takes no
    /// outcome from now on and stops waiting as soon as its task wakes; one
    /// not begun yet starts given up. What was settled for it once its
    /// question had a name stays its own (nobody else has it); what is only
    /// held for it, its question unnamed, is let go.
    pub fn give_up(&self, thread: &ThreadId, call: &str) {
        let mut inner = self.inner();
        let mut watching = false;
        let mut unnamed = Vec::new();
        if let Some(slot) = inner.slots.get_mut(thread) {
            for (id, open) in slot.open.iter_mut().filter(|(_, open)| open.call == call) {
                open.given_up = true;
                watching = true;
                if open.question.is_none() {
                    unnamed.push(*id);
                }
            }
            if watching {
                slot.tell(Told::Cancelled(call.to_owned()));
            }
        }
        if !watching {
            inner.given_up.insert((thread.clone(), call.to_owned()));
        }
        let back = unnamed.into_iter().flat_map(|id| inner.named(thread, id, None)).collect();
        drop(inner);
        self.fall_back(back);
    }

    /// `thread`'s call `call` is done: what was kept of its being given up
    /// goes.
    pub fn call_done(&self, thread: &ThreadId, call: &str) {
        self.inner().given_up.remove(&(thread.clone(), call.to_owned()));
    }

    /// How an outcome an `op_wait` took and dropped unanswered, or one held
    /// for a call that never waited on it, goes back to the runner, which
    /// steers it as it would have: set once, by the hub.
    pub fn set_fallback(&self, deliver: impl Fn(PeerFallback) + Send + Sync + 'static) {
        let _ = self.fallback.set(Box::new(deliver));
    }

    fn fall_back(&self, fallbacks: Vec<PeerFallback>) {
        for fallback in fallbacks {
            match self.fallback.get() {
                Some(deliver) => deliver(fallback),
                None => eprintln!("pill-hub: the answer to question {} of thread {} had no way back", fallback.question, fallback.asker),
            }
        }
    }

    /// The record took question `question` of `thread`: known for its own
    /// from before its call answers (so before any `op_wait` can name it)
    /// until it settles, or the thread is archived, removed or parked
    /// ([`PeerWaits::turn_ended`]). One settled already is not kept: its
    /// outcome is.
    /// One asked again (the record gave the same question back) is kept
    /// once, as the newest.
    pub fn note_asked(&self, thread: &ThreadId, question: &str) {
        let key = (thread.clone(), question.to_owned());
        let mut inner = self.inner();
        if inner.settled.contains_key(&key) {
            return;
        }
        inner.asked.retain(|asked| *asked != key);
        inner.asked.push_back(key);
        while inner.asked.len() > ASKED_KEPT {
            inner.asked.pop_front();
        }
    }

    /// Starts an `op_wait`'s watch of question `question` asked by
    /// `thread`, before anything is read of it: whatever settles from now
    /// on is kept for it.
    pub fn watch_op(self: &Arc<Self>, thread: &ThreadId, question: &str) -> PeerOpWatch {
        let key = (thread.clone(), question.to_owned());
        let mut inner = self.inner();
        // One settled already (lately, kept) starts its watch settled.
        let settled = inner.settled.contains_key(&key);
        let slot = inner.ops.entry(key.clone()).or_insert_with(|| OpSlot { tx: watch::channel(settled).0, waiters: 0 });
        slot.waiters += 1;
        let rx = slot.tx.subscribe();
        PeerOpWatch { waits: self.clone(), key, rx }
    }

    /// What came back for question `question` of `thread`, whatever it was
    /// asked as. With `fallback` (the runner would steer it into the asking
    /// turn), an `op_wait` still watching it takes it instead: true, and the
    /// runner steers nothing; else (none watches, or it reached the thread
    /// another way, `fallback` none) false. Either way it is kept a while,
    /// for a wait that comes later.
    pub fn settle_op(&self, thread: &ThreadId, question: &str, outcome: PeerOutcome, fallback: Option<PeerFallback>) -> bool {
        self.settle_op_as(thread, question, outcome, fallback, None)
    }

    /// What came back for question `question` of `thread` that the record
    /// queued as a message for it: its asking turn was over, or it runs
    /// still (`asking_turn`), of another routine's run than the answer. Kept
    /// as [`PeerWaits::settle_op`] keeps one delivered another way, marked
    /// queued, so the `op_wait` that takes it has that message let go
    /// (`hub.peer_observed`, [`TakenPeer::queued`]). Nothing is ever handed
    /// back for it: the message is the record's to deliver. It is kept
    /// delivered (`delivered_to_thread`, [`PeerOpWatch::undelivered`]
    /// false), so `op_wait` with `mode: "any"` never answers early for it,
    /// but while `asking_turn` runs and no wait of it read it.
    pub fn settle_op_queued(&self, thread: &ThreadId, question: &str, outcome: PeerOutcome, asking_turn: Option<&str>) {
        self.settle_op_as(thread, question, outcome, None, Some(asking_turn.map(str::to_owned)));
    }

    /// A wait's answer with what came back for question `question` of
    /// `thread`, queued by the record, reached the thread: it is news to
    /// its asking turn no more ([`PeerOpWatch::undelivered`]). It stays
    /// marked queued: the record says whether its message still waits.
    pub fn read_by_a_wait(&self, thread: &ThreadId, question: &str) {
        if let Some(settled) = self.inner().settled.get_mut(&(thread.clone(), question.to_owned())) {
            settled.asking_turn = None;
        }
    }

    fn settle_op_as(&self, thread: &ThreadId, question: &str, outcome: PeerOutcome, fallback: Option<PeerFallback>, queued: Option<Option<String>>) -> bool {
        let (taken, gone) = self.inner().settle_op((thread.clone(), question.to_owned()), outcome, fallback, queued);
        self.fall_back(gone);
        taken
    }

    /// How many `op_wait` watches there are, and outcomes kept: tests alone.
    #[doc(hidden)]
    pub fn ops_watched(&self) -> (usize, usize) {
        let inner = self.inner();
        (inner.ops.values().map(|slot| slot.waiters).sum(), inner.settled.len())
    }

    /// How many outcomes are held for calls whose question has no name yet
    /// ([`PeerWaits::settle_or_hold`]): tests alone.
    #[doc(hidden)]
    pub fn held(&self) -> usize {
        self.inner().slots.values().map(|slot| slot.held.len()).sum()
    }

    /// How many questions are kept as asked and not settled yet: tests alone.
    #[doc(hidden)]
    pub fn asked_kept(&self) -> usize {
        self.inner().asked.len()
    }

    /// Forgets every outcome settled lately, as a restart (or one let go
    /// past [`SETTLED_KEPT`]) would: tests alone.
    #[doc(hidden)]
    pub fn clear_settled_for_tests(&self) {
        let mut inner = self.inner();
        inner.settled.clear();
        inner.settled_order.clear();
    }

    /// How many threads are watched now, and calls given up still kept:
    /// tests alone.
    #[doc(hidden)]
    pub fn watched(&self) -> (usize, usize) {
        let inner = self.inner();
        (inner.slots.len(), inner.given_up.len())
    }
}

/// One call's watch of its thread. Dropped, it stops watching; the last
/// watch of a thread takes what was kept for it along.
pub struct PeerWatch {
    waits: Arc<PeerWaits>,
    thread: ThreadId,
    id: u64,
    /// The number of the first it was told: what the thread's other watches
    /// were told before is not its own.
    since: u64,
    told: watch::Receiver<Vec<(u64, Told)>>,
}

/// How a wait ended, as [`PeerWatch::until`] says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WaitOver {
    Settled(PeerOutcome),
    /// The asking turn ended while it waited.
    TurnEnded,
    /// The node gave the call up.
    GivenUp,
    /// Nothing came within the time given.
    TimedOut,
    /// The call held as long as one call may ([`pill_proto::PEER_CALL_MOST`])
    /// and the turn still waits in the record: until `until` (`None`: no end
    /// of its own), `left_ms` from now, on a thread now in state `peer`
    /// (`None`: not read). An answer from now on comes into the turn; asking
    /// the same again waits on it again.
    StillWaits { until: Option<pill_proto::Millis>, left_ms: Option<pill_proto::Millis>, peer: Option<String> },
}

impl Inner {
    /// Watch `id` of `thread` is unnamed no more: its question is `question`,
    /// or it takes none (`None`: given up, or gone). What is held of that
    /// question is its own from now on, whoever it was held for, and told to
    /// it. Anything else is held for the others alone; what is held for
    /// nobody any more goes to an `op_wait` watching it, else it is given
    /// back for the runner to deliver (with the lock let go). Either way it
    /// is settled for `op_wait` only here, as what it proved to be:
    /// delivered by the call, or not yet.
    fn named(&mut self, thread: &ThreadId, id: u64, question: Option<&str>) -> Vec<PeerFallback> {
        let Some(slot) = self.slots.get_mut(thread) else { return Vec::new() };
        let mut over = Vec::new();
        for mut held in std::mem::take(&mut slot.held) {
            if question == Some(held.question.as_str()) {
                slot.tell_outcome(&held.question, held.outcome.clone());
                over.push((held, true));
                continue;
            }
            held.by.retain(|by| *by != id);
            match held.by.is_empty() {
                true => over.push((held, false)),
                false => slot.held.push(held),
            }
        }
        let mut back = Vec::new();
        for (Held { question, outcome, back: steer, .. }, claimed) in over {
            let (taken, gone) = self.settle_op((thread.clone(), question), outcome, (!claimed).then(|| steer.clone()), None);
            back.extend(gone);
            if !claimed && !taken {
                back.push(steer);
            }
        }
        back
    }

    /// [`PeerWaits::settle_op`], under the lock: whether an `op_wait` took
    /// it, and what goes back to the runner once the lock is let go.
    fn settle_op(&mut self, key: OpKey, outcome: PeerOutcome, fallback: Option<PeerFallback>, queued: Option<Option<String>>) -> (bool, Vec<PeerFallback>) {
        self.asked.retain(|asked| *asked != key);
        let watched = self.ops.get(&key).is_some_and(|slot| slot.waiters > 0);
        // Each question settles once: one settled already keeps its first
        // outcome, and the runner delivers this one as it would have.
        let already_settled = self.settled.contains_key(&key);
        let taken = watched && fallback.is_some() && !already_settled;
        let gone = if already_settled {
            Vec::new()
        } else {
            let settled = SettledPeer { outcome, delivered_to_thread: !taken, fallback: fallback.filter(|_| taken), queued: queued.is_some(), asking_turn: queued.flatten() };
            self.keep(key.clone(), settled)
        };
        if let Some(slot) = self.ops.get(&key) {
            slot.tx.send_replace(true);
        }
        (taken, gone)
    }

    /// Keeps an outcome, the oldest let go past [`SETTLED_KEPT`]: one let
    /// go that its thread never had is handed back to the runner (what the
    /// caller does with what this gives back).
    fn keep(&mut self, key: OpKey, settled: SettledPeer) -> Vec<PeerFallback> {
        self.settled.insert(key.clone(), settled);
        self.settled_order.push_back(key);
        let mut gone = Vec::new();
        // Oldest first, past the most kept; never one an `op_wait` still
        // watches (its watch reads it settled until it lets go). Those are
        // kept in order and looked at again on the next keep.
        let mut watched = VecDeque::new();
        while self.settled_order.len() + watched.len() > SETTLED_KEPT {
            let Some(old) = self.settled_order.pop_front() else { break };
            if self.ops.get(&old).is_some_and(|slot| slot.waiters > 0) {
                watched.push_back(old);
                continue;
            }
            if let Some(old) = self.settled.remove(&old) {
                if !old.delivered_to_thread {
                    gone.extend(old.fallback);
                }
            }
        }
        while let Some(kept) = watched.pop_back() {
            self.settled_order.push_front(kept);
        }
        gone
    }
}

/// An `op_wait`'s watch of one question ([`PeerWaits::watch_op`]). Dropped,
/// it stops watching; the last watch of a question dropped with its outcome
/// taken and never answered hands it back to the runner.
pub struct PeerOpWatch {
    waits: Arc<PeerWaits>,
    key: OpKey,
    rx: watch::Receiver<bool>,
}

impl PeerOpWatch {
    /// Something to wake on when the question settles.
    pub fn receiver(&self) -> watch::Receiver<bool> {
        self.rx.clone()
    }

    /// Whether it settled (since it was watched, or lately before).
    pub fn settled(&self) -> bool {
        self.waits.inner().settled.contains_key(&self.key)
    }

    /// Whether it settled, or what came back is held for a blocking call
    /// that may yet prove to wait on it ([`PeerWaits::settle_or_hold`]): it
    /// settles here in a moment, as that call has it or not. Both are read
    /// under one lock: read apart, one let go in between is seen as neither.
    pub fn settled_or_held(&self) -> bool {
        let inner = self.waits.inner();
        inner.settled.contains_key(&self.key) || inner.slots.get(&self.key.0).is_some_and(|slot| slot.held.iter().any(|held| held.question == self.key.1))
    }

    /// Whether its thread asked it through this hub and it has not settled
    /// here yet ([`PeerWaits::note_asked`]). False as it settles, so one
    /// that reads false is looked at once more
    /// with [`PeerOpWatch::settled_or_held`].
    pub fn asked(&self) -> bool {
        self.waits.inner().asked.contains(&self.key)
    }

    /// Whether it settled and its thread has not had it yet: a wait now is
    /// the first to. So is one the record queued, to the turn that asked.
    pub fn undelivered(&self) -> bool {
        self.waits.inner().settled.get(&self.key).is_some_and(|settled| !settled.delivered_to_thread || settled.asking_turn.is_some())
    }

    /// Its outcome once settled, and whether its thread had it already: the
    /// first to take it delivers it. What it takes from the runner is held
    /// in the [`TakenPeer`] until the node of the call that answers with it
    /// has that answer ([`TakenPeer::delivered`]); dropped before then (the
    /// call aborted, its answer refused, its turn over), the runner steers
    /// it after all.
    pub fn take(&self) -> Option<TakenPeer> {
        let mut inner = self.waits.inner();
        let settled = inner.settled.get_mut(&self.key)?;
        let already = settled.delivered_to_thread;
        settled.delivered_to_thread = true;
        let back = settled.fallback.take();
        Some(TakenPeer { outcome: settled.outcome.clone(), already, queued: settled.queued, back, waits: self.waits.clone() })
    }
}

/// An outcome an `op_wait` (or `op_cancel`) took ([`PeerOpWatch::take`]),
/// held until its thread has it: until the node of the call that answers
/// with it says so ([`crate::ops`]). Dropped first, what it took from the
/// runner goes back to it, so a call cut short, or an answer its node had
/// nothing waiting for, loses nothing.
pub struct TakenPeer {
    pub outcome: PeerOutcome,
    /// Its thread had it already (taken before, steered, queued).
    pub already: bool,
    /// The record queued it as a message for its thread: whether a turn
    /// took that message yet is the record's to say, and it is let go
    /// (`hub.peer_observed`) once the node of the call that answers with it
    /// has that answer ([`crate::ops`]).
    pub queued: bool,
    back: Option<PeerFallback>,
    waits: Arc<PeerWaits>,
}

impl TakenPeer {
    /// Whether it was taken from the runner, which steers it should its
    /// thread not have it after all: held until the node says it has.
    pub fn owed(&self) -> bool {
        self.back.is_some()
    }

    /// Its thread has it: it is never steered. Its outcome, and
    /// whether the thread had it already.
    pub fn delivered(mut self) -> (PeerOutcome, bool) {
        self.back = None;
        (self.outcome.clone(), self.already)
    }
}

impl Drop for TakenPeer {
    fn drop(&mut self) {
        if let Some(back) = self.back.take() {
            self.waits.fall_back(vec![back]);
        }
    }
}

impl Drop for PeerOpWatch {
    fn drop(&mut self) {
        let mut inner = self.waits.inner();
        let last = match inner.ops.get_mut(&self.key) {
            Some(slot) => {
                slot.waiters = slot.waiters.saturating_sub(1);
                slot.waiters == 0
            }
            None => false,
        };
        if !last {
            return;
        }
        inner.ops.remove(&self.key);
        // Taken for this wait (or another, gone too) and never answered:
        // the runner steers it as it would have.
        let back = inner.settled.get_mut(&self.key).filter(|settled| !settled.delivered_to_thread).and_then(|settled| {
            settled.delivered_to_thread = true;
            settled.fallback.take()
        });
        drop(inner);
        self.waits.fall_back(back.into_iter().collect());
    }
}

impl PeerWatch {
    /// The record named the question this watch is for: from now on an
    /// outcome of it is this watch's to take, and so is one held for a call
    /// unnamed; one of another question held for it alone is let go. A call
    /// already given up stays given up, and takes nothing.
    pub fn asked(&mut self, question: &str) {
        let mut inner = self.waits.inner();
        let Some(slot) = inner.slots.get_mut(&self.thread) else { return };
        let Some(open) = slot.open.get_mut(&self.id) else { return };
        open.question = Some(question.to_owned());
        let takes = (!open.given_up).then_some(question);
        let back = inner.named(&self.thread, self.id, takes);
        drop(inner);
        self.waits.fall_back(back);
    }

    /// Waits for `question`'s outcome, the end of `turn` (the asking turn,
    /// when known), the node giving the call up, or `within`, whichever is
    /// first; then stops waiting. What was settled since the watch began
    /// counts: an outcome settled before the call was given up, up to the
    /// moment it stops waiting, is still taken (`settle` said a call took
    /// it). One settled after it stops waiting, or after its node gave it
    /// up, is not this watch's: the runner delivers it.
    pub async fn until(&mut self, question: &str, turn: Option<&str>, within: Duration) -> WaitOver {
        let call = self.call();
        let since = self.since;
        let ends = |all: &Vec<(u64, Told)>| {
            all.iter().filter(|(at, _)| *at >= since).find_map(|(_, told)| match told {
                Told::Question(id, outcome) if id == question => Some(WaitOver::Settled(outcome.clone())),
                Told::TurnEnded(ended) if ended.is_none() || turn.is_none() || ended.as_deref() == turn => Some(WaitOver::TurnEnded),
                Told::Cancelled(of) if Some(of) == call.as_ref() => Some(WaitOver::GivenUp),
                _ => None,
            })
        };
        let waited = match tokio::time::timeout(within, self.told.wait_for(|all| ends(all).is_some())).await {
            Ok(Ok(all)) => ends(&all).unwrap_or(WaitOver::TimedOut),
            // The sender lives while this watch does: never closed here.
            Ok(Err(_)) | Err(_) => WaitOver::TimedOut,
        };
        // No longer waiting, under the lock `settle` takes: an outcome of
        // this question settled before now is taken here, whatever ended
        // the wait; one settled after it is the runner's to deliver. So is
        // one settled after the call was given up (`settle` counted it as
        // nobody's): what was told is in the order it was told.
        let mut inner = self.waits.inner();
        let Some(slot) = inner.slots.get_mut(&self.thread) else { return waited };
        slot.open.remove(&self.id);
        let settled = slot.told.borrow().iter().filter(|(at, _)| *at >= since).find_map(|(_, told)| match told {
            Told::Question(id, outcome) if id == question => Some(Some(WaitOver::Settled(outcome.clone()))),
            Told::Cancelled(of) if Some(of) == call.as_ref() => Some(None),
            _ => None,
        });
        settled.flatten().unwrap_or(waited)
    }

    fn call(&self) -> Option<String> {
        self.waits.inner().slots.get(&self.thread).and_then(|slot| slot.open.get(&self.id)).map(|open| open.call.clone())
    }
}

impl Drop for PeerWatch {
    fn drop(&mut self) {
        let mut inner = self.waits.inner();
        let Some(slot) = inner.slots.get_mut(&self.thread) else { return };
        slot.open.remove(&self.id);
        slot.watchers = slot.watchers.saturating_sub(1);
        let last = slot.watchers == 0;
        // Gone before its question had a name (its command refused): what
        // was held for it alone is let go.
        let back = inner.named(&self.thread, self.id, None);
        if last {
            inner.slots.remove(&self.thread);
        }
        drop(inner);
        self.waits.fall_back(back);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thread(n: u8) -> ThreadId {
        format!("thr_01JD00000000000000000000{n:02}").parse().unwrap()
    }

    fn answered(text: &str) -> PeerOutcome {
        PeerOutcome::Answered { by: "thr_peer".into(), text: text.into() }
    }

    #[tokio::test]
    async fn an_answer_settled_before_the_call_waits_is_not_lost() {
        let waits = Arc::new(PeerWaits::default());
        let mut watch = waits.watch(&thread(1), "c1");
        watch.asked("q1");
        assert!(waits.settle(&thread(1), "q1", answered("yes")), "a call waits on it");
        let over = watch.until("q1", Some("turn-1"), Duration::from_secs(5)).await;
        assert_eq!(over, WaitOver::Settled(answered("yes")));
    }

    #[tokio::test]
    async fn a_wait_ends_on_its_answer_only() {
        let waits = Arc::new(PeerWaits::default());
        let mut watch = waits.watch(&thread(1), "c1");
        watch.asked("q1");
        let settling = waits.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            assert!(!settling.settle(&thread(1), "another", answered("no")), "nobody waits on another question");
            assert!(!settling.settle(&thread(2), "q1", answered("not this thread's")));
            tokio::time::sleep(Duration::from_millis(20)).await;
            assert!(settling.settle(&thread(1), "q1", PeerOutcome::Waited { why: "no answer yet".into() }));
        });
        let over = watch.until("q1", None, Duration::from_secs(5)).await;
        assert_eq!(over, WaitOver::Settled(PeerOutcome::Waited { why: "no answer yet".into() }));
    }

    #[tokio::test]
    async fn the_asking_turn_ending_stops_the_wait_and_an_earlier_turns_end_does_not() {
        let waits = Arc::new(PeerWaits::default());
        let mut watch = waits.watch(&thread(1), "c1");
        watch.asked("q1");
        waits.turn_ended(&thread(1), Some("turn-0"));
        assert_eq!(watch.until("q1", Some("turn-1"), Duration::from_millis(50)).await, WaitOver::TimedOut);
        let mut watch = waits.watch(&thread(1), "c2");
        watch.asked("q2");
        waits.turn_ended(&thread(1), Some("turn-1"));
        assert_eq!(watch.until("q2", Some("turn-1"), Duration::from_secs(5)).await, WaitOver::TurnEnded);
    }

    #[tokio::test]
    async fn any_turn_ending_stops_the_wait_when_the_thread_is_archived() {
        let waits = Arc::new(PeerWaits::default());
        let mut watch = waits.watch(&thread(1), "c1");
        watch.asked("q1");
        waits.turn_ended(&thread(1), None);
        assert_eq!(watch.until("q1", Some("turn-1"), Duration::from_secs(5)).await, WaitOver::TurnEnded);
    }

    #[tokio::test]
    async fn nothing_is_kept_for_a_thread_nobody_watches() {
        let waits = Arc::new(PeerWaits::default());
        assert!(!waits.settle(&thread(1), "q1", answered("early, unwatched")), "nobody took it");
        assert_eq!(waits.watched(), (0, 0));
        {
            let _one = waits.watch(&thread(1), "c1");
            let _two = waits.watch(&thread(1), "c2");
            assert_eq!(waits.watched(), (1, 0));
        }
        assert_eq!(waits.watched(), (0, 0), "the last watch dropped takes its slot along");
        let mut watch = waits.watch(&thread(1), "c3");
        watch.asked("q1");
        assert_eq!(watch.until("q1", None, Duration::from_millis(30)).await, WaitOver::TimedOut, "what came before the watch is not kept");
    }

    #[tokio::test]
    async fn two_watches_of_one_thread_each_take_their_own_question() {
        let waits = Arc::new(PeerWaits::default());
        let mut first = waits.watch(&thread(1), "c1");
        let mut second = waits.watch(&thread(1), "c2");
        first.asked("q1");
        second.asked("q2");
        assert!(waits.settle(&thread(1), "q2", answered("two")));
        assert!(waits.settle(&thread(1), "q1", answered("one")));
        assert_eq!(second.until("q2", None, Duration::from_secs(5)).await, WaitOver::Settled(answered("two")));
        assert_eq!(first.until("q1", None, Duration::from_secs(5)).await, WaitOver::Settled(answered("one")));
        drop(first);
        assert_eq!(waits.watched(), (1, 0), "the slot stays while one watch lives");
        drop(second);
        assert_eq!(waits.watched(), (0, 0));
    }

    #[tokio::test]
    async fn once_a_call_stops_waiting_its_outcome_is_left_to_the_runner() {
        let waits = Arc::new(PeerWaits::default());
        let mut watch = waits.watch(&thread(1), "c1");
        watch.asked("q1");
        assert_eq!(watch.until("q1", None, Duration::from_millis(20)).await, WaitOver::TimedOut);
        assert!(!waits.settle(&thread(1), "q1", answered("late")), "the watch no longer waits: the runner delivers it");
    }

    #[tokio::test]
    async fn a_watch_dropped_mid_wait_takes_nothing_after() {
        let waits = Arc::new(PeerWaits::default());
        let mut watch = waits.watch(&thread(1), "c1");
        watch.asked("q1");
        let waiting = tokio::spawn(async move { watch.until("q1", None, Duration::from_secs(30)).await });
        tokio::time::sleep(Duration::from_millis(20)).await;
        waiting.abort();
        let _ = waiting.await;
        assert_eq!(waits.watched(), (0, 0), "dropped mid-wait, its slot is gone");
        assert!(!waits.settle(&thread(1), "q1", answered("after the drop")));
    }

    #[tokio::test]
    async fn a_call_given_up_stops_waiting_whenever_it_is_given_up() {
        let waits = Arc::new(PeerWaits::default());
        let mut watch = waits.watch(&thread(1), "c1");
        watch.asked("q1");
        let giving = waits.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            giving.give_up(&thread(1), "c-other");
            giving.give_up(&thread(1), "c1");
        });
        assert_eq!(watch.until("q1", None, Duration::from_secs(5)).await, WaitOver::GivenUp);
        assert!(!waits.settle(&thread(1), "q1", answered("after")), "left to the runner");
        drop(watch);
        // Given up before it watched (only `c-other` was, above): it starts
        // given up, and what is kept of it goes once the call is done.
        let mut early = waits.watch(&thread(1), "c-other");
        early.asked("q2");
        assert_eq!(early.until("q2", None, Duration::from_secs(5)).await, WaitOver::GivenUp);
        drop(early);
        assert_eq!(waits.watched(), (0, 1));
        waits.call_done(&thread(1), "c-other");
        assert_eq!(waits.watched(), (0, 0));
    }

    /// #2939 P2: a call its node gave up takes no outcome from the moment
    /// it is given up, before its task wakes to stop waiting: the runner
    /// delivers it instead (a steer), so it is never lost with the call.
    #[tokio::test]
    async fn a_call_given_up_takes_no_outcome_before_its_task_wakes() {
        let waits = Arc::new(PeerWaits::default());
        let mut watch = waits.watch(&thread(1), "c1");
        watch.asked("q1");
        waits.give_up(&thread(1), "c1");
        assert!(!waits.settle(&thread(1), "q1", answered("after the give-up")), "given up: the runner delivers it");
        assert_eq!(watch.until("q1", None, Duration::from_secs(5)).await, WaitOver::GivenUp, "nor does the call take it too");
        drop(watch);

        // Given up before it watched: `asked` does not arm it again.
        waits.give_up(&thread(2), "c2");
        let mut early = waits.watch(&thread(2), "c2");
        early.asked("q2");
        assert!(!waits.settle(&thread(2), "q2", answered("never this call's")), "a call given up before it watched takes nothing");
        drop(early);
        waits.call_done(&thread(2), "c2");

        // Another call of the same thread still takes its own.
        let mut gone = waits.watch(&thread(3), "c3");
        let mut live = waits.watch(&thread(3), "c4");
        gone.asked("q3");
        live.asked("q4");
        waits.give_up(&thread(3), "c3");
        assert!(!waits.settle(&thread(3), "q3", answered("left to the runner")));
        assert!(waits.settle(&thread(3), "q4", answered("still waited on")));
        assert_eq!(live.until("q4", None, Duration::from_secs(5)).await, WaitOver::Settled(answered("still waited on")));
        drop((gone, live));
        assert_eq!(waits.watched(), (0, 0));
    }

    /// #4042 m3: the other side of the give-up rule. An outcome settled
    /// while the call still waited was taken (`settle` said so, and the
    /// runner delivered no copy): the call still takes it after a later
    /// give-up, so it is never neither.
    #[tokio::test]
    async fn an_outcome_settled_before_the_give_up_is_still_taken() {
        let waits = Arc::new(PeerWaits::default());
        let mut watch = waits.watch(&thread(1), "c1");
        watch.asked("q1");
        assert!(waits.settle(&thread(1), "q1", answered("before the give-up")), "a call waits on it");
        waits.give_up(&thread(1), "c1");
        assert_eq!(watch.until("q1", None, Duration::from_secs(5)).await, WaitOver::Settled(answered("before the give-up")));
        drop(watch);
        assert_eq!(waits.watched(), (0, 0));
    }

    fn fallback(question: &str) -> PeerFallback {
        PeerFallback { asker: thread(1), question: question.into(), by: "thr_peer".into(), answered: true, text: "yes".into(), seq: 7, at: 5, turn: Some("turn-1".into()), routine: None }
    }

    /// Every fallback the runner is handed, in order.
    fn handed(waits: &PeerWaits) -> Arc<Mutex<Vec<PeerFallback>>> {
        let handed = Arc::new(Mutex::new(Vec::new()));
        let into = handed.clone();
        waits.set_fallback(move |fallback| into.lock().unwrap().push(fallback));
        handed
    }

    /// itm_01MB1V193PXX3J257NBSZX0VYW: an answer settled after a call began
    /// to watch and before the record named its question (a call sent again
    /// after a hub restart, its question already out) is that call's alone:
    /// `settle_or_hold` says so, so the runner delivers no copy of it.
    #[tokio::test]
    async fn an_answer_settled_before_its_question_is_named_is_taken_once() {
        let waits = Arc::new(PeerWaits::default());
        let handed = handed(&waits);
        let mut watch = waits.watch(&thread(1), "c1");
        assert_eq!(waits.settle_or_hold(&thread(1), "q1", answered("yes"), fallback("q1")), SettledFor::Held, "held for the call: the runner delivers nothing");
        watch.asked("q1");
        assert_eq!(watch.until("q1", Some("turn-1"), Duration::from_secs(5)).await, WaitOver::Settled(answered("yes")));
        drop(watch);
        assert!(handed.lock().unwrap().is_empty(), "taken: nothing handed back");
        assert_eq!(waits.watched(), (0, 0));

        // Named first: taken as ever, and nothing is held.
        let mut watch = waits.watch(&thread(1), "c2");
        watch.asked("q2");
        assert_eq!(waits.settle_or_hold(&thread(1), "q2", answered("two"), fallback("q2")), SettledFor::Call);
        assert_eq!(watch.until("q2", None, Duration::from_secs(5)).await, WaitOver::Settled(answered("two")));
        drop(watch);
        assert!(handed.lock().unwrap().is_empty());
    }

    /// One held for a call that proves to wait on another question, or that
    /// goes unnamed (its command refused), is handed back once, and no later
    /// call takes it as well.
    #[tokio::test]
    async fn an_answer_held_for_a_call_it_is_not_for_goes_back_once() {
        let waits = Arc::new(PeerWaits::default());
        let handed = handed(&waits);
        let mut other = waits.watch(&thread(1), "c1");
        assert_eq!(waits.settle_or_hold(&thread(1), "q1", answered("yes"), fallback("q1")), SettledFor::Held);
        other.asked("q2");
        assert_eq!(*handed.lock().unwrap(), vec![fallback("q1")], "another question's: the runner's");
        let mut later = waits.watch(&thread(1), "c2");
        later.asked("q1");
        assert_eq!(later.until("q1", None, Duration::from_millis(20)).await, WaitOver::TimedOut, "the runner has it: never both");
        drop((other, later));
        assert_eq!(handed.lock().unwrap().len(), 1);

        let refused = waits.watch(&thread(1), "c3");
        assert_eq!(waits.settle_or_hold(&thread(1), "q3", answered("yes"), fallback("q3")), SettledFor::Held);
        drop(refused);
        assert_eq!(handed.lock().unwrap().last(), Some(&fallback("q3")), "gone unnamed: handed back");
        assert_eq!((handed.lock().unwrap().len(), waits.watched()), (2, (0, 0)));
    }

    /// Held for two unnamed calls, it is let go only once neither is its
    /// own; the one it proves to be for takes it, whatever the other is.
    #[tokio::test]
    async fn an_answer_held_for_two_calls_goes_to_the_one_that_waits_on_it() {
        let waits = Arc::new(PeerWaits::default());
        let handed = handed(&waits);
        let mut first = waits.watch(&thread(1), "c1");
        let mut second = waits.watch(&thread(1), "c2");
        assert_eq!(waits.settle_or_hold(&thread(1), "q1", answered("yes"), fallback("q1")), SettledFor::Held);
        first.asked("q2");
        assert!(handed.lock().unwrap().is_empty(), "the second may be its own yet");
        second.asked("q1");
        assert_eq!(second.until("q1", None, Duration::from_secs(5)).await, WaitOver::Settled(answered("yes")));
        drop((first, second));
        assert!(handed.lock().unwrap().is_empty());
    }

    /// #90476 F3: a call its node gave up takes nothing it is only held: given up before
    /// the answer settled, it is held nothing; given up after, still unnamed,
    /// it hands the answer back, once. Held for another call too, it stays
    /// that one's.
    #[tokio::test]
    async fn an_answer_is_held_for_no_call_given_up() {
        let waits = Arc::new(PeerWaits::default());
        let handed = handed(&waits);
        let mut watch = waits.watch(&thread(1), "c1");
        waits.give_up(&thread(1), "c1");
        assert_eq!(waits.settle_or_hold(&thread(1), "q1", answered("after"), fallback("q1")), SettledFor::Nobody, "the runner's to deliver");
        watch.asked("q1");
        assert_eq!(watch.until("q1", None, Duration::from_secs(5)).await, WaitOver::GivenUp, "never both");
        drop(watch);
        assert_eq!(waits.settle_or_hold(&thread(1), "q3", answered("unwatched"), fallback("q3")), SettledFor::Nobody, "nobody watches");
        assert!(handed.lock().unwrap().is_empty());

        let mut watch = waits.watch(&thread(1), "c2");
        assert_eq!(waits.settle_or_hold(&thread(1), "q2", answered("before"), fallback("q2")), SettledFor::Held);
        waits.give_up(&thread(1), "c2");
        assert_eq!(*handed.lock().unwrap(), vec![fallback("q2")], "handed back as it is given up");
        watch.asked("q2");
        assert_eq!(watch.until("q2", None, Duration::from_secs(5)).await, WaitOver::GivenUp, "never both");
        drop(watch);
        assert_eq!(handed.lock().unwrap().len(), 1, "once");

        let (dead, mut live) = (waits.watch(&thread(1), "c3"), waits.watch(&thread(1), "c4"));
        assert_eq!(waits.settle_or_hold(&thread(1), "q4", answered("four"), fallback("q4")), SettledFor::Held);
        waits.give_up(&thread(1), "c3");
        live.asked("q4");
        assert_eq!(live.until("q4", None, Duration::from_secs(5)).await, WaitOver::Settled(answered("four")));
        drop((dead, live));
        assert_eq!((handed.lock().unwrap().len(), waits.held(), waits.watched()), (1, 0, (0, 0)));
    }

    /// #90476 F1: a call begun after an answer was held for another takes it if its
    /// question proves to be that one, and then the other hands nothing
    /// back, however it ends. Let go before that, the answer is the runner's
    /// alone, and the later call reads nothing of it.
    #[tokio::test]
    async fn an_answer_held_for_another_call_is_told_once_to_one_begun_after() {
        let waits = Arc::new(PeerWaits::default());
        let handed = handed(&waits);
        for first_named in [true, false] {
            let mut first = waits.watch(&thread(1), "c1");
            assert_eq!(waits.settle_or_hold(&thread(1), "q1", answered("yes"), fallback("q1")), SettledFor::Held);
            let mut second = waits.watch(&thread(1), "c2");
            second.asked("q1");
            assert_eq!(second.until("q1", None, Duration::from_secs(5)).await, WaitOver::Settled(answered("yes")));
            if first_named {
                first.asked("q2");
            }
            drop((first, second));
            assert!(handed.lock().unwrap().is_empty(), "taken: never handed back too (first named: {first_named})");
        }

        let first = waits.watch(&thread(1), "c1");
        assert_eq!(waits.settle_or_hold(&thread(1), "q3", answered("yes"), fallback("q3")), SettledFor::Held);
        let mut second = waits.watch(&thread(1), "c2");
        drop(first);
        assert_eq!(*handed.lock().unwrap(), vec![fallback("q3")]);
        second.asked("q3");
        assert_eq!(second.until("q3", None, Duration::from_millis(20)).await, WaitOver::TimedOut, "the runner has it: never both");
        drop(second);
        assert_eq!((handed.lock().unwrap().len(), waits.held(), waits.watched()), (1, 0, (0, 0)));
    }

    /// #90476 F1: a call given up before it began to watch takes no answer held, or
    /// taken by another call, before it: it is given up, and the answer goes
    /// where it would have without it.
    #[tokio::test]
    async fn a_call_given_up_before_it_watched_takes_no_earlier_answer() {
        let waits = Arc::new(PeerWaits::default());
        let handed = handed(&waits);
        let first = waits.watch(&thread(1), "c1");
        assert_eq!(waits.settle_or_hold(&thread(1), "q1", answered("yes"), fallback("q1")), SettledFor::Held);
        waits.give_up(&thread(1), "c2");
        let mut dead = waits.watch(&thread(1), "c2");
        dead.asked("q1");
        assert_eq!(dead.until("q1", None, Duration::from_secs(5)).await, WaitOver::GivenUp);
        assert!(handed.lock().unwrap().is_empty(), "the first may be its own yet");
        drop(first);
        assert_eq!(*handed.lock().unwrap(), vec![fallback("q1")], "handed back once");
        drop(dead);

        let mut first = waits.watch(&thread(1), "c3");
        first.asked("q3");
        assert_eq!(waits.settle_or_hold(&thread(1), "q3", answered("three"), fallback("q3")), SettledFor::Call);
        let mut dead = waits.watch(&thread(1), "c2");
        dead.asked("q3");
        assert_eq!(dead.until("q3", None, Duration::from_secs(5)).await, WaitOver::GivenUp, "told before it began: not its own");
        assert_eq!(first.until("q3", None, Duration::from_secs(5)).await, WaitOver::Settled(answered("three")));
        drop((first, dead));
        assert_eq!(handed.lock().unwrap().len(), 1);
    }

    /// #90476 F2: asked again as its time runs out, a call told so and then
    /// answered takes the answer, held for it or not, a queued one too: never
    /// "no answer yet", with the answer told to nobody.
    #[tokio::test]
    async fn an_answer_after_the_time_ran_out_is_not_lost_behind_it() {
        let waits = Arc::new(PeerWaits::default());
        let handed = handed(&waits);
        let ran_out = || PeerOutcome::Waited { why: "no answer yet".into() };

        let mut watch = waits.watch(&thread(1), "c1");
        assert!(!waits.settle(&thread(1), "q1", ran_out()));
        assert_eq!(waits.settle_or_hold(&thread(1), "q1", answered("held"), fallback("q1")), SettledFor::Held);
        watch.asked("q1");
        assert_eq!(watch.until("q1", None, Duration::from_secs(5)).await, WaitOver::Settled(answered("held")));

        let mut watch = waits.watch(&thread(1), "c2");
        watch.asked("q2");
        assert!(waits.settle(&thread(1), "q2", ran_out()));
        assert_eq!(waits.settle_or_hold(&thread(1), "q2", answered("named"), fallback("q2")), SettledFor::Call);
        assert_eq!(watch.until("q2", None, Duration::from_secs(5)).await, WaitOver::Settled(answered("named")));

        let mut watch = waits.watch(&thread(1), "c3");
        watch.asked("q3");
        assert!(waits.settle(&thread(1), "q3", ran_out()) && waits.settle(&thread(1), "q3", answered("queued")));
        assert_eq!(watch.until("q3", None, Duration::from_secs(5)).await, WaitOver::Settled(answered("queued")));

        // A queued one that comes before the question is named (#90589).
        let mut watch = waits.watch(&thread(1), "c5");
        assert!(!waits.settle(&thread(1), "q5", ran_out()) && !waits.settle(&thread(1), "q5", answered("queued")));
        watch.asked("q5");
        assert_eq!(watch.until("q5", None, Duration::from_secs(5)).await, WaitOver::Settled(answered("queued")));

        // Nothing after it: its time ran out, as ever.
        let mut watch = waits.watch(&thread(1), "c4");
        assert!(!waits.settle(&thread(1), "q4", ran_out()));
        watch.asked("q4");
        assert_eq!(watch.until("q4", None, Duration::from_secs(5)).await, WaitOver::Settled(ran_out()));
        drop(watch);
        assert!(handed.lock().unwrap().is_empty());
    }

    /// #90476 F4: an `op_wait` is told nothing of an answer held for a call. The
    /// call claims it: it settles as delivered. The last call lets it go,
    /// however it does: the `op_wait` takes it as news, and the runner is
    /// handed nothing, unless that wait goes unanswered, or none watches.
    #[tokio::test]
    async fn an_op_wait_beside_a_held_answer_has_it_as_it_proves_to_be() {
        let waits = Arc::new(PeerWaits::default());
        let handed = handed(&waits);
        waits.note_asked(&thread(1), "q1");
        let op = waits.watch_op(&thread(1), "q1");
        let mut call = waits.watch(&thread(1), "c1");
        assert_eq!(waits.settle_or_hold(&thread(1), "q1", answered("yes"), fallback("q1")), SettledFor::Held);
        assert!(op.settled_or_held() && op.asked() && !op.settled() && !op.undelivered() && op.take().is_none(), "not settled yet");
        assert!(!*op.receiver().borrow(), "nor woken");
        call.asked("q1");
        assert!(op.settled_or_held() && !op.asked() && op.settled() && !op.undelivered(), "the call has it");
        assert_eq!(op.take().map(TakenPeer::delivered), Some((answered("yes"), true)));
        assert_eq!(call.until("q1", None, Duration::from_secs(5)).await, WaitOver::Settled(answered("yes")));
        drop((op, call));
        assert!(handed.lock().unwrap().is_empty());

        for (question, how) in [("q2", "named another"), ("q3", "given up"), ("q4", "gone")] {
            let op = waits.watch_op(&thread(1), question);
            let mut call = waits.watch(&thread(1), how);
            assert_eq!(waits.settle_or_hold(&thread(1), question, answered("yes"), fallback(question)), SettledFor::Held);
            let mut woken = op.receiver();
            match how {
                "named another" => call.asked("other"),
                "given up" => waits.give_up(&thread(1), how),
                _ => drop(call),
            }
            assert!(*woken.borrow_and_update() && op.undelivered(), "{how}: news to the op_wait");
            assert_eq!(op.take().map(TakenPeer::delivered), Some((answered("yes"), false)), "{how}");
            drop(op);
            assert!(handed.lock().unwrap().is_empty(), "{how}: the op_wait answered it, the runner steers nothing");
        }

        // The wait goes before it answers: handed back then, once.
        let (op, call) = (waits.watch_op(&thread(1), "q5"), waits.watch(&thread(1), "c5"));
        assert_eq!(waits.settle_or_hold(&thread(1), "q5", answered("yes"), fallback("q5")), SettledFor::Held);
        drop(call);
        assert!(handed.lock().unwrap().is_empty());
        drop(op);
        assert_eq!(*handed.lock().unwrap(), vec![fallback("q5")]);

        // The wait goes while it is held: handed back as it is let go.
        let (op, call) = (waits.watch_op(&thread(1), "q6"), waits.watch(&thread(1), "c6"));
        assert_eq!(waits.settle_or_hold(&thread(1), "q6", answered("yes"), fallback("q6")), SettledFor::Held);
        drop(op);
        assert_eq!(handed.lock().unwrap().len(), 1, "held yet");
        drop(call);
        assert_eq!(*handed.lock().unwrap(), vec![fallback("q5"), fallback("q6")]);
        let later = waits.watch_op(&thread(1), "q6");
        assert!(later.settled() && !later.undelivered(), "steered: kept as delivered");
    }

    /// #90589: an answer let go by the call it was held for, on another
    /// thread, is seen held or settled at every moment, never neither: an
    /// `op_wait` that saw neither would say it from the transcript, and the
    /// runner steer it too.
    #[test]
    fn an_answer_let_go_is_never_seen_neither_held_nor_settled() {
        let waits = Arc::new(PeerWaits::default());
        for round in 0..2_000 {
            let question = format!("q{round}");
            let (op, call) = (waits.watch_op(&thread(1), &question), waits.watch(&thread(1), "c1"));
            assert!(!op.settled_or_held(), "nothing came back yet");
            assert_eq!(waits.settle_or_hold(&thread(1), &question, answered("yes"), fallback(&question)), SettledFor::Held);
            let start = std::sync::Barrier::new(2);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    start.wait();
                    drop(call);
                });
                start.wait();
                loop {
                    assert!(op.settled_or_held(), "round {round}: seen as neither");
                    if op.settled() {
                        break;
                    }
                }
            });
            assert_eq!(op.take().map(TakenPeer::delivered), Some((answered("yes"), false)));
        }
    }

    /// itm_01MAMYXYKMW19SANMJBV07116A: a question asked is kept, once, for
    /// its own thread until it settles (however it does), the oldest let go
    /// past the most kept; one settled first is never kept.
    #[test]
    fn a_question_asked_is_kept_until_it_settles_and_never_past_the_most() {
        let waits = Arc::new(PeerWaits::default());
        waits.note_asked(&thread(1), "q1");
        waits.note_asked(&thread(1), "q1");
        assert_eq!(waits.asked_kept(), 1, "asked again: kept once");
        assert!(waits.watch_op(&thread(1), "q1").asked());
        assert!(!waits.watch_op(&thread(2), "q1").asked(), "another thread's");
        assert!(!waits.settle_op(&thread(2), "q1", answered("not this thread's"), None));
        assert_eq!(waits.asked_kept(), 1);
        waits.settle_op(&thread(1), "q1", answered("yes"), None);
        assert_eq!(waits.asked_kept(), 0, "let go as it settles");
        waits.note_asked(&thread(1), "q1");
        assert_eq!(waits.asked_kept(), 0, "settled already: its outcome is kept instead");
        waits.note_asked(&thread(1), "q2");
        waits.settle_op_queued(&thread(1), "q2", answered("queued"), None);
        assert_eq!(waits.asked_kept(), 0, "queued, it settled all the same");

        for n in 0..ASKED_KEPT {
            waits.note_asked(&thread(3), &format!("n{n}"));
        }
        // Asked again: the newest now, so the next oldest goes first.
        waits.note_asked(&thread(3), "n0");
        waits.note_asked(&thread(3), "one more");
        assert_eq!(waits.asked_kept(), ASKED_KEPT);
        let known = |question: &str| waits.watch_op(&thread(3), question).asked();
        assert!(known("n0") && !known("n1") && known("n2") && known("one more"));
    }

    /// itm_01MANPJ7DAHDJ5J4EZS9QHHM9S: a thread archived, removed or parked
    /// keeps none of its questions as asked (the record tells an archived
    /// asker no outcome, so they would never settle); another thread's stay,
    /// and so do its own as a turn of its ends.
    #[test]
    fn a_thread_put_away_keeps_no_question_as_asked() {
        let waits = Arc::new(PeerWaits::default());
        for (asker, question) in [(1, "q1"), (2, "q2"), (1, "q3")] {
            waits.note_asked(&thread(asker), question);
        }
        let known = |asker, question: &str| waits.watch_op(&thread(asker), question).asked();
        waits.turn_ended(&thread(1), Some("t1"));
        assert!(known(1, "q1") && known(2, "q2") && known(1, "q3"), "a turn's end lets none go");
        waits.turn_ended(&thread(1), None);
        assert!(!known(1, "q1") && !known(1, "q3"), "put away: all its own go");
        assert!(known(2, "q2"), "another thread's stays");
        waits.note_asked(&thread(1), "q4");
        assert!(known(1, "q4"), "restored, it asks as before");
    }

    /// Phase 3a: an `op_wait` watching a question takes the outcome the
    /// runner would have steered (`settle_op` says so), once; a later wait
    /// has it as delivered already. Nothing is handed back.
    #[tokio::test]
    async fn an_op_wait_takes_what_would_have_been_steered_once() {
        let waits = Arc::new(PeerWaits::default());
        let handed = handed(&waits);
        let watch = waits.watch_op(&thread(1), "q1");
        assert!(!watch.settled() && !watch.undelivered());
        assert!(waits.settle_op(&thread(1), "q1", answered("yes"), Some(fallback("q1"))), "watched: the runner steers nothing");
        assert!(watch.settled() && watch.undelivered());
        assert_eq!(watch.take().map(TakenPeer::delivered), Some((answered("yes"), false)), "the first to take it");
        assert_eq!(watch.take().map(TakenPeer::delivered), Some((answered("yes"), true)));
        drop(watch);
        assert!(handed.lock().unwrap().is_empty(), "answered: nothing handed back");
        let later = waits.watch_op(&thread(1), "q1");
        assert!(later.settled() && !later.undelivered(), "kept for a wait that comes later, as delivered");
        assert!(waits.watch_op(&thread(2), "q1").take().is_none(), "never another thread's");
        assert!(*waits.watch_op(&thread(1), "q1").receiver().borrow(), "a watch of one settled starts settled");
    }

    /// Zero loss: a wait dropped (its node gave it up, a wait on several
    /// cut short) after it took an outcome and before it answered hands it
    /// back to the runner, once, when its last watch goes.
    #[tokio::test]
    async fn an_op_wait_dropped_unanswered_hands_its_outcome_back() {
        let waits = Arc::new(PeerWaits::default());
        let handed = handed(&waits);
        let first = waits.watch_op(&thread(1), "q1");
        let second = waits.watch_op(&thread(1), "q1");
        assert!(waits.settle_op(&thread(1), "q1", answered("yes"), Some(fallback("q1"))));
        drop(first);
        assert!(handed.lock().unwrap().is_empty(), "another still watches");
        drop(second);
        assert_eq!(*handed.lock().unwrap(), vec![fallback("q1")], "the last to go hands it back");
        assert_eq!(waits.ops_watched(), (0, 1));
        let later = waits.watch_op(&thread(1), "q1");
        assert!(!later.undelivered(), "steered by the runner: delivered");
        drop(later);
        assert_eq!(handed.lock().unwrap().len(), 1, "never twice");

        // A wait aborted mid-wait drops its watch the same way.
        let watch = waits.watch_op(&thread(1), "q2");
        let mut woken = watch.receiver();
        let waiting = tokio::spawn(async move {
            let _held = watch;
            std::future::pending::<()>().await;
        });
        assert!(waits.settle_op(&thread(1), "q2", answered("two"), Some(fallback("q2"))));
        let _ = woken.wait_for(|settled| *settled).await;
        waiting.abort();
        let _ = waiting.await;
        assert_eq!(handed.lock().unwrap().last(), Some(&fallback("q2")), "the abort hands it back");
    }

    /// HM-9 R2 M-a: a routine's run's answer an `op_wait` took in place of
    /// the runner's steer keeps that run's mark when the wait is dropped
    /// unanswered (invariant 9): what is handed back names the routine,
    /// as settled; an unmarked one stays unmarked.
    #[tokio::test]
    async fn a_routines_answer_handed_back_keeps_its_mark() {
        let waits = Arc::new(PeerWaits::default());
        let handed = handed(&waits);
        let routine: pill_proto::RoutineId = "rtn_01JD0000000000000000000051".parse().unwrap();
        let marked = PeerFallback { routine: Some(routine.clone()), ..fallback("q1") };
        let watch = waits.watch_op(&thread(1), "q1");
        assert!(waits.settle_op(&thread(1), "q1", answered("yes"), Some(marked.clone())), "watched: the runner steers nothing");
        drop(watch);
        let back = handed.lock().unwrap().clone();
        assert_eq!(back, vec![marked], "handed back as settled");
        assert_eq!(back[0].routine.as_ref(), Some(&routine), "the routine's run's still");

        let watch = waits.watch_op(&thread(1), "q2");
        assert!(waits.settle_op(&thread(1), "q2", answered("no"), Some(fallback("q2"))));
        drop(watch);
        assert_eq!(handed.lock().unwrap().last().map(|f| f.routine.clone()), Some(None), "control: none's stays none's");
    }

    /// One the runner delivered another way (queued, a blocking call took
    /// it, the asker withdrew it: no fallback) or nobody watched is kept as
    /// delivered; no `op_wait` takes it in place of anything.
    #[tokio::test]
    async fn an_outcome_delivered_another_way_is_kept_as_delivered() {
        let waits = Arc::new(PeerWaits::default());
        let handed = handed(&waits);
        let watch = waits.watch_op(&thread(1), "q1");
        assert!(!waits.settle_op(&thread(1), "q1", answered("queued"), None), "no fallback: not taken");
        assert_eq!(watch.take().map(TakenPeer::delivered), Some((answered("queued"), true)));
        assert!(!waits.settle_op(&thread(1), "q3", answered("unwatched"), Some(fallback("q3"))), "nobody watches: the runner steers it");
        assert!(!waits.watch_op(&thread(1), "q3").undelivered());
        drop(watch);
        assert!(handed.lock().unwrap().is_empty());
    }

    /// One the record queued as a message for its asker, its asking turn
    /// over, is kept as delivered, as the record's message delivers
    /// it, and marked queued for the wait that takes it to let that message
    /// go; nothing is ever handed back for it. A question settles once: a
    /// queued outcome after another keeps the first, unmarked.
    #[tokio::test]
    async fn an_outcome_the_record_queued_is_taken_marked_and_never_handed_back() {
        let waits = Arc::new(PeerWaits::default());
        let handed = handed(&waits);
        let watch = waits.watch_op(&thread(1), "q1");
        waits.settle_op_queued(&thread(1), "q1", answered("queued"), None);
        assert!(watch.settled() && !watch.undelivered(), "the record's message delivers it");
        let taken = watch.take().expect("settled");
        assert!(taken.queued && taken.already, "marked queued");
        drop(taken);
        drop(watch);
        assert!(handed.lock().unwrap().is_empty(), "never handed back: the record delivers it");

        // Settled before any wait watched: a later one takes it marked too.
        waits.settle_op_queued(&thread(1), "q2", answered("later"), None);
        let later = waits.watch_op(&thread(1), "q2");
        assert_eq!(later.take().map(|taken| (taken.queued, taken.delivered())), Some((true, (answered("later"), true))));

        // Read by a wait: still marked, as the record says what waits.
        waits.read_by_a_wait(&thread(1), "q2");
        assert_eq!(later.take().map(|taken| (taken.queued, taken.delivered())), Some((true, (answered("later"), true))));
        // Nothing kept for it: nothing happens.
        waits.read_by_a_wait(&thread(1), "q9");
        assert!(!waits.watch_op(&thread(1), "q9").settled());

        // One delivered another way is never marked queued, nor made so.
        assert!(!waits.settle_op(&thread(1), "q3", answered("steered"), None));
        waits.settle_op_queued(&thread(1), "q3", answered("again"), Some("turn-1"));
        let other = waits.watch_op(&thread(1), "q3");
        assert_eq!(other.take().map(|taken| (taken.queued, taken.delivered())), Some((false, (answered("steered"), true))));
        assert!(handed.lock().unwrap().is_empty());
    }

    /// One the record queued while the turn that asked still runs is news to
    /// that turn, until a wait read it or the turn ended; another turn's
    /// end changes nothing of it.
    #[tokio::test]
    async fn an_outcome_queued_past_its_running_turn_is_news_to_that_turn_alone() {
        let waits = Arc::new(PeerWaits::default());
        for (question, over) in [("q1", None), ("q2", Some("turn-1"))] {
            waits.settle_op_queued(&thread(1), question, answered("queued"), Some("turn-1"));
            let watch = waits.watch_op(&thread(1), question);
            assert!(watch.undelivered(), "{question}");
            waits.turn_ended(&thread(1), Some("turn-0"));
            waits.turn_ended(&thread(2), None);
            assert!(watch.undelivered(), "{question}: another turn's end, or another thread's");
            waits.turn_ended(&thread(1), over);
            assert!(watch.settled() && !watch.undelivered(), "{question}: its message brings it now");
            assert!(watch.take().expect("settled").queued, "{question}: still the record's to let go");
        }
        waits.settle_op_queued(&thread(1), "q3", answered("queued"), Some("turn-1"));
        let watch = waits.watch_op(&thread(1), "q3");
        waits.read_by_a_wait(&thread(1), "q3");
        assert!(!watch.undelivered(), "read once");
    }

    /// The `ThreadPeerWaited` path (`settle` with `Waited`) settles a
    /// blocking call alone: an `op_wait` on the question still waits.
    #[tokio::test]
    async fn a_waited_question_is_no_settled_operation() {
        let waits = Arc::new(PeerWaits::default());
        let watch = waits.watch_op(&thread(1), "q1");
        assert!(!waits.settle(&thread(1), "q1", PeerOutcome::Waited { why: "no answer yet".into() }));
        assert!(!watch.settled(), "still open");
    }

    /// At most `SETTLED_KEPT` outcomes are kept; one let go that its
    /// thread never had is handed back, never lost. One an `op_wait` still
    /// watches is never let go, however many settle after it (#25677 P2-3):
    /// its watch would read it settled and find nothing.
    #[tokio::test]
    async fn the_outcomes_kept_are_bounded_and_a_watched_one_is_never_let_go() {
        let waits = Arc::new(PeerWaits::default());
        let handed = handed(&waits);
        let held = waits.watch_op(&thread(1), "first");
        assert!(waits.settle_op(&thread(1), "first", answered("one"), Some(fallback("first"))));
        let unwatched = waits.watch_op(&thread(1), "second");
        assert!(waits.settle_op(&thread(1), "second", answered("two"), Some(fallback("second"))));
        drop(unwatched);
        assert_eq!(*handed.lock().unwrap(), vec![fallback("second")], "dropped unanswered: handed back");
        for n in 0..(SETTLED_KEPT * 2) {
            waits.settle_op(&thread(1), &format!("q{n}"), answered("many"), None);
        }
        assert_eq!(waits.ops_watched(), (1, SETTLED_KEPT), "bounded");
        assert!(held.settled() && held.undelivered(), "still kept for the wait that watches it");
        assert_eq!(held.take().map(TakenPeer::delivered), Some((answered("one"), false)));
        drop(held);
        assert_eq!(handed.lock().unwrap().len(), 1, "taken and answered: nothing more handed back");
        waits.settle_op(&thread(1), "last", answered("last"), None);
        assert_eq!(waits.ops_watched(), (0, SETTLED_KEPT), "let go once nobody watches it");
    }

    /// A taken outcome dropped before its call answers (aborted while it
    /// wrote the rest of its answer) goes back to the runner; one answered
    /// does not.
    #[tokio::test]
    async fn a_taken_outcome_dropped_unanswered_goes_back() {
        let waits = Arc::new(PeerWaits::default());
        let handed = handed(&waits);
        let watch = waits.watch_op(&thread(1), "q1");
        assert!(waits.settle_op(&thread(1), "q1", answered("yes"), Some(fallback("q1"))));
        let taken = watch.take().expect("settled");
        assert!(!taken.already);
        drop(taken);
        assert_eq!(*handed.lock().unwrap(), vec![fallback("q1")], "the abort hands it back");
        assert!(watch.take().is_some_and(|again| again.already), "delivered by the runner now");
        drop(watch);
        assert_eq!(handed.lock().unwrap().len(), 1, "once");
        // Settled twice (never, today): the first outcome stays, the second
        // is the runner's.
        let watch = waits.watch_op(&thread(1), "q2");
        assert!(waits.settle_op(&thread(1), "q2", answered("first"), Some(fallback("q2"))));
        assert!(!waits.settle_op(&thread(1), "q2", answered("second"), Some(fallback("q2"))), "settled already: not taken");
        assert_eq!(watch.take().map(TakenPeer::delivered), Some((answered("first"), false)));
    }

    #[tokio::test]
    async fn an_outcome_settled_as_the_wait_ends_is_still_taken() {
        let waits = Arc::new(PeerWaits::default());
        let mut watch = waits.watch(&thread(1), "c1");
        watch.asked("q1");
        waits.turn_ended(&thread(1), None);
        assert!(waits.settle(&thread(1), "q1", answered("just in time")), "still waiting when it was settled");
        assert_eq!(watch.until("q1", None, Duration::from_secs(5)).await, WaitOver::Settled(answered("just in time")), "taken, not lost to the turn's end");
    }
}
