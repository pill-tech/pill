//! Starting turns: leases, nodes, dispatch, sources and what a node says it holds.

use super::*;
use crate::mcp_proxy::Judged;
use pill_proto::{AskFrom, Job, JobState};
use std::collections::BTreeSet;

/// The most providers in turn a turn waits for its sandbox to be made at
/// before it fails ([`Msg::NoNodeCheck`]).
const SANDBOX_TRIES_WAITED: usize = 4;

/// Why a turn waits whose machine is away while every other it may run at
/// is full.
const ROOM_ELSEWHERE: &str = "its machine is away, and every other it may run on is full";

/// How long a turn's start waits for a shared reader to take its optional
/// context read: its project's pulse and relevance, the owner's
/// cross-project pulse. With every shared reader held by long reads, the
/// turn starts without it rather than waiting behind them
/// ([`turn_context_read`]). How long one may run once begun is
/// [`TURN_CONTEXT_RUN_BUDGET`]'s.
pub(crate) const TURN_CONTEXT_READ_BUDGET: Duration = Duration::from_millis(200);

/// How long a turn's start waits for its optional context read in all, the
/// wait for a reader included: one that runs longer is left out of the turn
/// as one no reader took is, and the next turn is told it. The read itself
/// goes on to its end on its reader, for nobody.
pub(crate) const TURN_CONTEXT_RUN_BUDGET: Duration = Duration::from_millis(500);

/// How many turns are prepared at once on the record's `readers` short-read
/// readers ([`Runner::prepare_dispatch`]): all but one, so one is always
/// left to the runner's own look-ups and to tool calls; and one where there
/// is only one ([`crate::record::fast_readers_for`]), a look-up then waiting
/// behind one turn at most.
pub(super) fn prepared_at_once(readers: usize) -> usize {
    readers.saturating_sub(1).max(1)
}

/// How many turns that read every contact ([`reads_contacts`]) are prepared
/// at once, on the shared readers: apart from the rest, which never wait
/// behind one.
const PREPARED_SHARED_AT_ONCE: usize = 2;

/// How many pulses are read at once on the shared readers for turns being
/// prepared ([`bounded_context_read`]): apart from the turns' own reads,
/// and far fewer than the readers. One given up on still counts until its
/// reader is done with it, so a burst of slow ones never holds them all.
const PULSES_AT_ONCE: usize = 2;

/// How long an assistant thread's turn waits for what its other
/// conversations just said to be written, before they are read
/// ([`crate::assistant_pulse`]).
const PULSE_FLUSH_MOST: Duration = Duration::from_millis(100);

/// How long the record may take to give what a turn needs, once its read
/// has its room: past it the turn is prepared again.
const PREP_MOST: Duration = Duration::from_secs(30);

/// How many times over a turn is prepared again because what it was
/// prepared from changed meanwhile: past them it goes with what was read
/// last. One the record says anew what it runs on is always prepared again.
pub(super) const PREP_AGAIN_MOST: u8 = 2;

/// How old what was read for a turn may be and still be used again: once its
/// sandbox is ready or its lease there has come ([`KeptPrep`]), or as it is
/// prepared again for what changed beside it ([`CarriedContext`]). Past it
/// everything is read anew.
const KEPT_PREP_MOST: Duration = Duration::from_secs(60);

/// Why a turn whose walls moved is looked at again only in a moment
/// ([`Runner::look_again`]).
const WALLS_MOVED: &str = "whose words it may be told changed as it was made ready";

/// How long until a turn waiting for somewhere to run is looked at again,
/// where its time ran out as it was being prepared; and until one the record
/// could not be read for is, the first time ([`unread_wait`]).
const PREP_LOOK_AGAIN: Duration = Duration::from_millis(250);

/// How many times a turn is given back because the machine it was placed on
/// takes no turn any more ([`withheld_now`]), and prepared again: at once
/// the first time, a little later each time after ([`withheld_wait`]). Past
/// them, a machine still switched on and off under it, it waits for one as
/// a turn with nowhere to run does.
pub(super) const WITHHELD_MOST: u8 = 4;

/// How long before a turn given back `times` times over (from one) is
/// prepared again.
pub(super) fn withheld_wait(times: u8) -> Duration {
    match times {
        0 | 1 => Duration::ZERO,
        more => unread_wait(more - 1),
    }
}

/// How many times a turn the record cannot be read for is looked at again
/// (about half a minute in all): past them it is looked at only every
/// [`UNREAD_REST`].
pub(super) const UNREAD_MOST: u8 = 9;

/// How long a turn that ran out of looks ([`UNREAD_MOST`]) rests before it
/// is looked at afresh. Short of its node coming back, nothing else would
/// look: its message is queued still, and the stale sweep takes no running
/// thread with one queued.
const UNREAD_REST: Duration = Duration::from_secs(60);

/// How long `thread`'s turn waits to be looked at again: `wait`, but for a
/// test's thread that never waits long (`prep_gate::hurry`).
#[cfg_attr(not(test), allow(unused_variables))]
fn look_wait(thread: &ThreadId, wait: Duration) -> Duration {
    #[cfg(test)]
    if prep_gate::hurries(thread) && !(wait == UNREAD_REST && prep_gate::rests(thread)) {
        return wait.min(prep_gate::HURRIED);
    }
    wait
}

/// How long before the look numbered `tries` (from one) at a turn the record
/// could not be read for: twice as long each time, five seconds at most.
pub(super) fn unread_wait(tries: u8) -> Duration {
    PREP_LOOK_AGAIN.saturating_mul(1 << tries.saturating_sub(1).min(5)).min(Duration::from_secs(5))
}

/// How long a turn's start may take, from its `TurnStarted` to its message
/// out of the queue, before where the time went is said ([`TurnHops`]).
const SLOW_TURN_START_MS: u64 = 500;

/// What a turn's optional context read gives
/// ([`crate::record::Record::read_within_wait`] at
/// [`TURN_CONTEXT_READ_BUDGET`]): `None` when it gives nothing, fails, or no
/// shared reader took it. One left unread is said in one line naming the
/// thread and `what` was left out, and why: skipped at once with the
/// shared queue backed up ([`WithinWait::BackedUp`], never queued), or not
/// begun within its wait with every shared reader busy
/// ([`WithinWait::TimedOut`]: a reader that comes to it later skips it).
/// Nothing is noted as handed: the next turn reads it again.
///
/// [`WithinWait::BackedUp`]: crate::record::WithinWait::BackedUp
/// [`WithinWait::TimedOut`]: crate::record::WithinWait::TimedOut
pub(crate) fn turn_context_read<T>(thread: &ThreadId, what: &str, read: Result<crate::record::WithinWait<Option<T>>, crate::record::RecordError>) -> Option<T> {
    use crate::record::WithinWait;
    match read {
        Ok(WithinWait::Read(read)) => read,
        Ok(WithinWait::BackedUp) => {
            eprintln!("pill-hub: turn context read skipped at once for {thread} (shared reader queue backed up; never queued); proceeding without {what}");
            None
        }
        Ok(WithinWait::TimedOut) => {
            eprintln!("pill-hub: turn context read not begun within {} ms for {thread} (shared readers busy); proceeding without {what}", TURN_CONTEXT_READ_BUDGET.as_millis());
            None
        }
        Err(_) => None,
    }
}

/// What a turn's optional context is read with.
#[derive(Clone, Debug)]
pub(super) struct ContextAsk {
    /// Its harness starts afresh, so it is told the whole pulse.
    pub(super) fresh: bool,
    /// The pulses it was last handed.
    pub(super) last: Option<ProjectPulseSent>,
    pub(super) last_cross: Option<CrossPulseSent>,
    pub(super) at: Millis,
    /// Its message's words, to look up what bears on them.
    pub(super) asked: Option<String>,
}

/// A turn's optional context, and what it was read with: good for a turn
/// that is still so.
pub(super) struct ContextRead {
    fresh: bool,
    last: Option<ProjectPulseSent>,
    last_cross: Option<CrossPulseSent>,
    /// Whose words it could be told as this was read
    /// ([`access_of`]): handed only while that is so.
    access: Option<u64>,
    project: Option<ProjectPulseTurn>,
    cross: Option<pill_record::CrossProjectPulse>,
}

/// How long `thread`'s turn waits for a part of its optional context: `most`,
/// but for a test's thread that waits it out (`prep_gate::wait_out`).
#[cfg_attr(not(test), allow(unused_variables))]
fn context_wait(thread: &ThreadId, most: Duration) -> Duration {
    #[cfg(test)]
    if prep_gate::waits_out(thread) {
        return prep_gate::WAITED_OUT;
    }
    most
}

/// [`turn_context_read`] of `read` on the shared readers, a few at once
/// (`room`, [`PULSES_AT_ONCE`]), waited for at most
/// [`TURN_CONTEXT_RUN_BUDGET`] in all.
async fn bounded_context_read<T: Send + 'static>(record: &Record, room: Arc<tokio::sync::Semaphore>, thread: &ThreadId, what: &str, read: impl FnOnce(&SqliteStore) -> Result<Option<T>, StoreError> + Send + 'static) -> Option<T> {
    #[cfg(test)]
    let gated = thread.clone();
    let bounded = async {
        let Ok(room) = room.acquire_owned().await else { return Err(crate::record::RecordError::Stopped) };
        record
            .read_within_wait(context_wait(thread, TURN_CONTEXT_READ_BUDGET), move |store| {
                // Its room is its reader's: given back once the read is over,
                // though nobody waits for it any more.
                let _room = room;
                #[cfg(test)]
                prep_gate::pass_pulse(&gated);
                read(store)
            })
            .await
    };
    match tokio::time::timeout(context_wait(thread, TURN_CONTEXT_RUN_BUDGET), bounded).await {
        Ok(read) => turn_context_read(thread, what, read),
        Err(_) => {
            eprintln!("pill-hub: turn context read not done after {} ms for {thread}; proceeding without {what}", TURN_CONTEXT_RUN_BUDGET.as_millis());
            None
        }
    }
}

/// Reads what `row`'s turn is told beside its message where it is told any:
/// its project's pulse and relevance, or an assistant thread's of its other
/// conversations ([`project_turn_context`], [`crate::assistant_pulse`]), the
/// owner's cross-project pulse ([`cross_project_pulse`]). Bounded, and never
/// a reason the turn does not start.
async fn read_context(record: Record, room: Arc<tokio::sync::Semaphore>, transcripts: Transcripts, row: Thread, on_assistant: bool, ask: ContextAsk) -> ContextRead {
    let ContextAsk { fresh, last, last_cross, at, asked } = ask;
    let theirs = is_contacts(&row, on_assistant);
    // Before anything is read: what is walled off from here on shows.
    let access = access_of(&record, &row).await;
    // An assistant thread outside projects (the owner's own, or a contact's
    // conversation) is read for its hive mind too (Assistant Hive Mind S2):
    // what its circle keeps that bears on the turn. Never the owner's
    // cross-project pulse, below, for a contact's.
    let hive = row.project.is_none() && (on_assistant || row.assistant.is_some());
    let project = async {
        if !hive && (theirs || (row.project.is_none() && !crate::workflow_guides::reaches_home(crate::workflow_guides::shipped()))) {
            return None;
        }
        let (of, last) = (row.clone(), last.clone());
        // What its other conversations said a moment ago is on disk before
        // it is read, so it is told however recent. Never waited for long.
        if crate::assistant_pulse::may_be_told(&row, on_assistant) {
            let _ = tokio::time::timeout(context_wait(&row.id, PULSE_FLUSH_MOST), transcripts.flush()).await;
        }
        bounded_context_read(&record, room.clone(), &row.id, "its project pulse and relevance", move |store| {
            let current = |thread: &mut Thread| as_a_reader_sees(&transcripts, thread);
            let hive = crate::assistant_pulse::for_turn(store, &transcripts, &of, on_assistant, last.as_ref().and_then(|last| last.assistant.as_ref()), fresh, at);
            Ok(project_turn_context(store, &of, on_assistant, last.as_ref(), fresh, at, &current, asked.as_deref(), hive))
        })
        .await
    };
    let cross = async {
        if theirs || row.project.is_some() {
            return None;
        }
        // Within its cooldown, whether an outward action changed since the
        // last one handed is one index look-up, read on the fast readers:
        // only a pulse that may be due goes to the shared queue.
        let due = cross_pulse_may_be_due(last_cross.as_ref(), fresh, at, 0)
            || tokio::time::timeout(TURN_CONTEXT_RUN_BUDGET, record.read_fast(|store| store.outward_action_max_rev())).await.is_ok_and(|read| read.is_ok_and(|rev| cross_pulse_may_be_due(last_cross.as_ref(), fresh, at, rev)));
        if !due {
            return None;
        }
        let of = row.clone();
        bounded_context_read(&record, room.clone(), &row.id, "its cross-project pulse", move |store| Ok(cross_project_pulse(store, &of, on_assistant, at))).await
    };
    let (project, cross) = tokio::join!(project, cross);
    ContextRead { fresh, last, last_cross, access, project, cross }
}

/// Whose words an assistant thread's turn may be told, as one number that
/// changes with any contact's access, a compartment, or which thread is the
/// owner's assistant (`SqliteStore::assistant_access_print`): zero for any
/// other thread. None where it cannot be read, which stands for none.
async fn access_of(record: &Record, row: &Thread) -> Option<u64> {
    // A project's own work, on no line: no assistant's, with nothing read.
    if row.project.is_some() && row.assistant.is_none() && !matches!(row.origin, pill_proto::ThreadOrigin::Channel { .. }) {
        return Some(0);
    }
    let of = row.clone();
    record.read_fast(move |store| store.assistant_access_print(&of)).await.ok()
}

/// What a turn is prepared from ([`prep_basis`]), its row by what it says
/// rather than by its revision: what the hub itself writes there of a turn's
/// wait as it waits (`hub.sandbox_status`, `hub.lease_wait`) is nothing a
/// turn is prepared from, and says no more than that it waits. Every other
/// change of the row still shows.
///
/// With it, after its project, the walls between projects and the rules
/// (`SqliteStore::walls_print`, `SqliteStore::rules_rev`): a turn that waits
/// for its sandbox is kept far longer than one is prepared, and is never
/// sent a rule changed meanwhile as it was, nor told of a project sealed
/// since.
fn turn_basis(store: &SqliteStore, thread: &ThreadId) -> Result<Vec<u64>, StoreError> {
    // Read ahead of the rest: a row written meanwhile shows as changed.
    let Some(mut row) = store.find::<Thread>(thread.as_str())? else { return Ok(Vec::new()) };
    row.rev = pill_proto::Revision::ZERO;
    row.sandbox_status = None;
    row.lease_wait = None;
    let mut basis = prep_basis(store, thread)?;
    if let (Some(of_row), Ok(said)) = (basis.first_mut(), serde_json::to_vec(&row)) {
        *of_row = pill_proto::fnv1a64(&said);
    }
    // None where its row went meanwhile.
    if basis.len() >= OF_ITSELF {
        basis.splice(OF_ITSELF..OF_ITSELF, [store.walls_print()?, store.rules_rev()?]);
    }
    Ok(basis)
}

/// How many of [`prep_basis`] come first: a thread's row, role and project.
const OF_ITSELF: usize = 3;

/// The part of [`turn_basis`] a turn's optional context is read by: its row,
/// its role and its project, the walls between projects, and the rules (what
/// bears on a turn may be one), never the workspace, the places or the nodes.
fn context_basis(basis: &[u64]) -> Option<&[u64]> {
    basis.get(..OF_ITSELF + 2)
}

/// Where a turn that is to run in a cloud sandbox of its own, with none
/// ready, has it made: the providers [`Runner::dispatch_prepared`] would wake
/// it at, by the same target, reach and gate. None for a turn that runs
/// anywhere else, or whose sandbox is up.
fn sandbox_to_wake(links: &crate::sandbox_links::SandboxLinks, outbox: &Outbox, ready: &Ready, lives_on: Option<&NodeId>) -> Option<Vec<pill_proto::SandboxProvider>> {
    let placing = ready.placing.as_ref()?;
    let online = |n: &NodeId| outbox.connected(n);
    // How busy a machine is, and how its VMs reach the network, is never
    // asked: nothing is placed on one here.
    let seen = crate::targets::Seen { online: &online, withheld: &ready.withheld, load: &|_: &NodeId| 0, network: &|_: &NodeId| true };
    let Ok(crate::targets::Placement::Sandbox { candidates }) = crate::targets::place_classified(placing, lives_on, &seen) else { return None };
    (ready.gate.refused(true).is_none() && links.live_at(&ready.row.id, &candidates).is_none()).then_some(candidates)
}

/// Whether a turn prepared with `prepared` ([`prep_access`]) may still be
/// told what was read for it, whose words it may be told being `now`
/// ([`access_of`]). One that cannot be read is taken as changed, but for a
/// thread that was no assistant's (zero): nothing of a contact's was read
/// for it, so there is nothing to keep back.
pub(super) fn access_held(prepared: u64, now: Option<u64>) -> bool {
    now.map_or(prepared == 0, |now| now == prepared)
}

/// A turn there is something to send of ([`Runner::dispatch_due`]).
struct Due {
    row: Thread,
    view: ThreadView,
    /// What it is to run: a cut turn's run again, else its queue's head.
    message: QueuedMessage,
    /// Handed to its node before, for this very turn.
    handed: bool,
}

/// A turn [`Runner::dispatch_prepared`] did not hand, nothing of it sent.
/// But for [`GivenBack::Walled`] and [`GivenBack::Waits`], nothing of it is
/// told the record either, and what it waits for is as it was.
enum GivenBack {
    /// The machine it was placed on takes no turn as the record is now
    /// ([`withheld_now`]).
    Withheld(Box<Due>),
    /// Whether it does could not be read, and why.
    Unread(String),
    /// Whose words it may be told changed as it was placed
    /// ([`access_held`]).
    Walled,
    /// It waits for its cloud sandbox, or for a lease there: what was
    /// prepared for it is as good once that has come ([`KeptPrep`]).
    Waits(Box<(Ready, Option<ContextRead>)>),
}

/// What a look at a thread's turn finds ([`Runner::dispatch_due`]).
enum Look {
    /// It is still to be sent.
    Due(Box<Due>),
    /// It runs, and is to be sent later: something it waits for looks again.
    Waits,
    /// Nothing of it is to be sent: it is over, its node has it, or a
    /// compaction of the hub's own goes first.
    Nothing,
    /// Its row could not be read: nothing is known of it.
    Unread(String),
}

/// What a turn is prepared for: its thread's running turn and the message
/// it is to run. Another of either is another preparation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PrepKey {
    turn: Option<pill_proto::TurnId>,
    message: String,
}

impl PrepKey {
    fn of(due: &Due) -> PrepKey {
        PrepKey { turn: due.row.turn.clone(), message: due.message.id.clone() }
    }
}

/// What came for a turn while it was not on its node yet.
struct HeldEvent {
    event: Event,
    /// The frame it is written down under among the orders kept for nodes
    /// ([`crate::orders`]): a hub that stops meanwhile still has it.
    on_disk: Option<String>,
}

/// What a turn's preparation was asked with, kept until it is handed.
#[derive(Default)]
struct PrepAsk {
    runs: Option<Runs>,
    fresh: bool,
    /// What came for the running turn meanwhile (a steer, a peer's word):
    /// told once it is handed, in the order it came ([`Runner::told_running`]).
    held: Vec<HeldEvent>,
    /// Times it was prepared again for what changed under it.
    again: u8,
    /// Times it was prepared again at once because whose words it may be
    /// told changed under it ([`Runner::prep_moved`]).
    walled: u8,
    /// Times it was looked at again in a moment: the record could not be
    /// read for it, or its walls moved past [`PREP_AGAIN_MOST`].
    unread: u8,
    /// Times it was given back for the machine it was placed on
    /// ([`GivenBack::Withheld`]).
    withheld: u8,
    /// Asked for since with what the record said it runs on (`runs`): what
    /// was prepared before is of no use.
    reask: bool,
    /// The optional context read for it before, where it is prepared again
    /// for what that was not read from.
    carried: Option<CarriedContext>,
}

/// A turn's optional context, read for a preparation that is made again:
/// used for that one rather than read again, where it would be read the same
/// ([`CarriedContext::good_for`]).
struct CarriedContext {
    context: ContextRead,
    /// [`context_basis`] as it was read.
    basis: Vec<u64>,
    on_assistant: bool,
    read_at: std::time::Instant,
}

impl CarriedContext {
    /// Whether the context of a turn prepared from `basis`, asked with `ask`,
    /// is this one. Never an assistant thread's, which may be told what was
    /// said anywhere a moment ago.
    fn good_for(&self, basis: &[u64], access: u64, on_assistant: bool, ask: &ContextAsk) -> bool {
        let ContextRead { fresh, last, last_cross, access: read_with, .. } = &self.context;
        access == 0
            && *read_with == Some(0)
            && self.on_assistant == on_assistant
            && context_basis(basis) == Some(self.basis.as_slice())
            && (*fresh, last, last_cross) == (ask.fresh, &ask.last, &ask.last_cross)
            && self.read_at.elapsed() < KEPT_PREP_MOST
    }
}

/// A turn being prepared off the runner's loop.
pub(crate) struct Prep {
    /// None: its row could not be read yet ([`Runner::look_again`]).
    key: Option<PrepKey>,
    ask: PrepAsk,
    generation: u64,
    /// Asked for again since: it answers for that too.
    joined: bool,
    /// Its message went to its node before, for this turn: a stop of it is
    /// its node's to carry out.
    resent: bool,
    task: tokio::task::AbortHandle,
}

/// What a preparation read of the record.
struct Prepared {
    /// What it was read from ([`turn_basis`]).
    basis: Vec<u64>,
    /// Whose words it might be told as it was read
    /// ([`access_of`]).
    access: u64,
    /// None: the record has no such thread.
    ready: Option<Box<Ready>>,
    context: Option<ContextRead>,
    /// When the oldest of it was read.
    read_at: std::time::Instant,
    /// How long its optional context took to read for this preparation.
    context_ms: u64,
    /// The wake of its sandbox asked for as it was read
    /// ([`crate::sandbox_links::SandboxLinks::wake_early`]). None for one kept
    /// ([`KeptPrep`]): it was placed once with it.
    waking: Option<u64>,
}

/// What was prepared for a turn that waits for its cloud sandbox, or for a
/// lease there: handed once that has come, rather than all of it read again,
/// where it is the same turn with the same message, and what it was prepared
/// from has not changed ([`Runner::hand_prepared`] holds it to the record as
/// any preparation is). Never an assistant thread's.
struct KeptPrep {
    key: PrepKey,
    prepared: Prepared,
}

/// What a preparation came to.
enum Got {
    Read(Box<Prepared>),
    Failed(String),
    /// Nothing was read: it is time to look at the turn again
    /// ([`Runner::look_again`]).
    LookAgain,
}

/// A preparation done, told to the runner's loop.
pub(crate) struct PrepDone {
    pub(crate) thread: ThreadId,
    generation: u64,
    got: Got,
}

/// What came for a turn while it was prepared, kept while the turn waits to
/// be sent for something that comes by itself (a lease, its node back from
/// closing, its sign-in's read, the gateway, a handoff's brief): told behind
/// its start, or once it is over ([`Runner::keep_for_waiting`]).
struct Waiting {
    /// None: its row was never read, from its first look on. Its turn is
    /// then the one what is held names ([`DispatchPreps::is_of`]).
    key: Option<PrepKey>,
    /// As [`Prep::resent`].
    resent: bool,
    held: Vec<HeldEvent>,
}

/// What becomes of what was held for a turn once its preparation is done.
enum After {
    /// Told now: the turn is on its node, or over.
    Tell(Vec<HeldEvent>),
    /// Kept: the turn still waits to be sent.
    Keep(Waiting),
    /// The turn was stopped, nothing of it sent ([`Runner::tell_stopped`]).
    Stopped(Vec<HeldEvent>),
    /// It is being prepared, or looked at, again: kept with it.
    Again,
}

/// Tells the runner a preparation is done, however it goes: one whose task
/// panicked or was dropped is told as failed, so its thread never waits on
/// it for good.
struct PrepTold {
    tx: mpsc::UnboundedSender<PrepDone>,
    done: Option<(ThreadId, u64)>,
}

impl PrepTold {
    fn tell(&mut self, got: Got) {
        if let Some((thread, generation)) = self.done.take() {
            let _ = self.tx.send(PrepDone { thread, generation, got });
        }
    }
}

impl Drop for PrepTold {
    fn drop(&mut self) {
        self.tell(Got::Failed("its preparation stopped".into()));
    }
}

/// What was let go of for a thread ([`DispatchPreps::take`]).
pub(super) struct LetGo {
    key: Option<PrepKey>,
    /// Asked for again since it began, with `ask`.
    joined: bool,
    ask: PrepAsk,
}

/// The turns being prepared off the runner's loop, at most one a thread,
/// and the starts under way as they are timed.
pub(crate) struct DispatchPreps {
    pub(super) flight: HashMap<ThreadId, Prep>,
    /// What is kept for turns that wait to be sent, none of them in
    /// `flight`: only where something was held.
    waiting: HashMap<ThreadId, Waiting>,
    /// What was prepared for turns that wait for their sandbox
    /// ([`KeptPrep`]), none of them in `flight`.
    ahead: HashMap<ThreadId, KeptPrep>,
    /// The threads whose turn the record had only then started (`fresh`) as
    /// it ran out of looks ([`UNREAD_MOST`]): the next look at it, whatever
    /// asks for it, is told so, once.
    rested_fresh: std::collections::HashSet<ThreadId>,
    pub(super) hops: HashMap<ThreadId, TurnHops>,
    /// Rises with each preparation: one done late, let go of since, is
    /// told apart from the one under way.
    generation: u64,
    room: Arc<tokio::sync::Semaphore>,
    shared_room: Arc<tokio::sync::Semaphore>,
    pulse_room: Arc<tokio::sync::Semaphore>,
    tx: mpsc::UnboundedSender<PrepDone>,
    /// Taken by the loop as it starts ([`DispatchPreps::open`]).
    rx: Option<mpsc::UnboundedReceiver<PrepDone>>,
}

impl Default for DispatchPreps {
    fn default() -> DispatchPreps {
        let (tx, rx) = mpsc::unbounded_channel();
        DispatchPreps {
            flight: HashMap::new(),
            waiting: HashMap::new(),
            ahead: HashMap::new(),
            rested_fresh: std::collections::HashSet::new(),
            hops: HashMap::new(),
            generation: 0,
            room: Arc::new(tokio::sync::Semaphore::new(1)),
            shared_room: Arc::new(tokio::sync::Semaphore::new(PREPARED_SHARED_AT_ONCE)),
            pulse_room: Arc::new(tokio::sync::Semaphore::new(PULSES_AT_ONCE)),
            tx,
            rx: Some(rx),
        }
    }
}

impl DispatchPreps {
    /// As the loop starts: turns are prepared on the record's `readers`
    /// short-read readers from here, each told on what this gives.
    pub(super) fn open(&mut self, readers: usize) -> mpsc::UnboundedReceiver<PrepDone> {
        self.room = Arc::new(tokio::sync::Semaphore::new(prepared_at_once(readers)));
        self.rx.take().expect("the runner's loop starts once")
    }

    /// Has the preparation under way for `thread`, if any, answer for one
    /// asked for now. Whichever turn or message it is asked for: what was
    /// prepared is held to the record's as it is once it is done.
    fn join(&mut self, thread: &ThreadId, runs: Option<&Runs>, fresh: bool) -> bool {
        let Some(prep) = self.flight.get_mut(thread) else { return false };
        prep.joined = true;
        prep.ask.fresh |= fresh;
        if let Some(runs) = runs {
            prep.ask.runs = Some(runs.clone());
            prep.ask.reask = true;
        }
        true
    }

    /// Keeps `event` for once `thread`'s turn is handed, where it is being
    /// prepared, or waits with what was kept for it so before (a steer or a
    /// stop, in its order behind that): handed back where it is not. So is a
    /// stop of one that waits with its row never read: whether its node has
    /// it is not known, and nothing says when it will be.
    pub(super) fn hold(&mut self, thread: &ThreadId, event: Event) -> Option<Event> {
        let held = match self.flight.get_mut(thread) {
            Some(prep) => &mut prep.ask.held,
            None => match self.waiting.get_mut(thread) {
                Some(waiting) if event.kind == EventKind::ThreadSteered || (event.kind == EventKind::ThreadInterruptAsked && waiting.key.is_some()) => &mut waiting.held,
                _ => return Some(event),
            },
        };
        held.push(HeldEvent { event, on_disk: None });
        None
    }

    /// What is held for `thread`'s turn, being prepared or waiting.
    fn held(&mut self, thread: &ThreadId) -> Option<&mut Vec<HeldEvent>> {
        match self.flight.get_mut(thread) {
            Some(prep) => Some(&mut prep.ask.held),
            None => self.waiting.get_mut(thread).map(|waiting| &mut waiting.held),
        }
    }

    /// Whether a stop is held for `thread`'s turn, being prepared or waiting.
    pub(super) fn holds_stop(&self, thread: &ThreadId) -> bool {
        let held = self.flight.get(thread).map(|prep| &prep.ask.held).or_else(|| self.waiting.get(thread).map(|waiting| &waiting.held));
        held.is_some_and(|held| held.iter().any(|held| held.event.kind == EventKind::ThreadInterruptAsked))
    }

    /// `thread`'s turn ended: the next is not the one that rested, nor the
    /// one prepared.
    pub(super) fn rested_turn_ended(&mut self, thread: &ThreadId) {
        self.ahead.remove(thread);
        self.rested_fresh.remove(thread);
    }

    /// The turn kept here for `thread`, and whether its node was sent it
    /// before.
    fn kept(&self, thread: &ThreadId) -> Option<(&PrepKey, bool)> {
        match self.flight.get(thread) {
            Some(prep) => prep.key.as_ref().map(|key| (key, prep.resent)),
            None => self.waiting.get(thread).and_then(|waiting| waiting.key.as_ref().map(|key| (key, waiting.resent))),
        }
    }

    /// Whether `thread`'s turn `turn` (None: whichever) is being prepared,
    /// or waits with what was kept for it so, with nothing of it on a node.
    pub(super) fn unsent(&self, thread: &ThreadId, turn: Option<&str>) -> bool {
        self.kept(thread).is_some_and(|(key, resent)| !resent && key.turn.as_ref().is_some_and(|of| turn.is_none_or(|turn| of.as_str() == turn)))
    }

    /// Whether what is kept here for `thread` is `turn`'s, sent before or
    /// not: by what is held for it, where its row was never read, whether it
    /// is being looked at or waits.
    pub(super) fn is_of(&self, thread: &ThreadId, turn: Option<&str>) -> bool {
        let unread = match self.flight.get(thread) {
            Some(prep) => prep.key.is_none().then_some(&prep.ask.held),
            None => self.waiting.get(thread).filter(|waiting| waiting.key.is_none()).map(|waiting| &waiting.held),
        };
        if let Some(held) = unread {
            return turn.is_some() && held.iter().any(|held| held.event.detail["turn"].as_str() == turn);
        }
        self.kept(thread).is_some_and(|(key, _)| key.turn.as_ref().map(pill_proto::TurnId::as_str) == turn)
    }

    /// Whether something is kept for `thread`'s turn to go behind its start
    /// sent again, its node sent it before.
    fn waits_resent(&self, thread: &ThreadId) -> bool {
        self.waiting.get(thread).is_some_and(|waiting| waiting.resent)
    }

    /// Lets go of what is being prepared or kept for `thread`, given back;
    /// and of its having rested, fresh ([`DispatchPreps::rested_fresh`]): the
    /// turn it has next, if any (its node may begin that one, put away and
    /// back), is not the one that did.
    pub(super) fn take(&mut self, thread: &ThreadId) -> Option<LetGo> {
        self.ahead.remove(thread);
        self.rested_fresh.remove(thread);
        if let Some(prep) = self.flight.remove(thread) {
            prep.task.abort();
            return Some(LetGo { key: prep.key, joined: prep.joined, ask: prep.ask });
        }
        self.waiting.remove(thread).map(|waiting| LetGo { key: waiting.key, joined: false, ask: PrepAsk { held: waiting.held, ..PrepAsk::default() } })
    }

    /// The preparation `generation` of `thread`, done; None for one let go
    /// of since.
    fn done(&mut self, thread: &ThreadId, generation: u64) -> Option<Prep> {
        self.flight.get(thread).filter(|prep| prep.generation == generation)?;
        self.flight.remove(thread)
    }

    /// How many preparations were started so far, and whose are under way.
    #[cfg(test)]
    pub(super) fn probe(&self) -> (u64, Vec<ThreadId>) {
        (self.generation, self.flight.keys().cloned().collect())
    }

    /// A turn the record started is taken up, `lag_ms` after it was.
    pub(super) fn turn_started(&mut self, thread: &ThreadId, turn: Option<&str>, lag_ms: Millis) {
        self.ahead.remove(thread);
        self.hops.insert(thread.clone(), TurnHops::new(turn, lag_ms));
    }

    /// `thread`'s turn has come to `hop`.
    pub(super) fn hop(&mut self, thread: &ThreadId, hop: Hop) {
        if let Some(hops) = self.hops.get_mut(thread) {
            hops.at[hop as usize] = Some(hops.began.elapsed().as_millis() as u64);
        }
    }

    /// [`DispatchPreps::hop`], for `turn` alone: a late answer of another
    /// says nothing of the one timed.
    fn hop_of(&mut self, thread: &ThreadId, turn: Option<&str>, hop: Hop) {
        if self.hops.get(thread).is_some_and(|hops| hops.turn.as_deref() == turn) {
            self.hop(thread, hop);
        }
    }

    /// [`Hop::Sent`], on `node`'s line.
    fn sent_to(&mut self, thread: &ThreadId, node: &NodeId) {
        self.hop(thread, Hop::Sent);
        if let Some(hops) = self.hops.get_mut(thread) {
            hops.sent = Some((node.clone(), std::time::Instant::now()));
        }
    }

    /// `turn`'s start is over: where its time went is said, if it was slow.
    /// `skills`: when a node or link was last given a piece of a skill.
    fn started(&mut self, thread: &ThreadId, turn: Option<&str>, skills: &crate::hub_skills::SkillGrants) {
        if self.hops.get(thread).is_some_and(|hops| hops.turn.as_deref() == turn) {
            let Some(mut hops) = self.hops.remove(thread) else { return };
            hops.skill_sync_ms = hops.sent.as_ref().and_then(|(node, sent)| skills.last_served(node)?.checked_duration_since(*sent)).map(|took| took.as_millis() as u64);
            if let Some(line) = hops.slow(thread) {
                eprintln!("{line}");
            }
        }
    }
}

/// What was held for a turn, kept while it waits to be sent.
fn keep_waiting(key: Option<PrepKey>, resent: bool, held: Vec<HeldEvent>) -> After {
    After::Keep(Waiting { key, resent, held })
}

/// How many turns done being prepared are taken in a row while other
/// messages wait ([`next_up`]).
const PREPARED_IN_A_ROW: usize = 4;

/// What the runner's loop takes next.
pub(super) enum NextUp<P, M> {
    Prepared(P),
    Message(M),
}

/// What the loop takes next: a turn done being prepared goes ahead of the
/// messages that wait, but after [`PREPARED_IN_A_ROW`] of them (`in_a_row`)
/// one message is taken, if any waits, so a burst of turns never holds a
/// canary, a node's answer or a stop back. None once no message can come.
pub(super) async fn next_up<P, M>(prepared: &mut mpsc::UnboundedReceiver<P>, messages: &mut mpsc::UnboundedReceiver<M>, in_a_row: &mut usize) -> Option<NextUp<P, M>> {
    if *in_a_row >= PREPARED_IN_A_ROW {
        *in_a_row = 0;
        match messages.try_recv() {
            Ok(message) => return Some(NextUp::Message(message)),
            Err(mpsc::error::TryRecvError::Disconnected) => return None,
            Err(mpsc::error::TryRecvError::Empty) => {}
        }
    }
    tokio::select! {
        biased;
        Some(done) = prepared.recv() => {
            *in_a_row += 1;
            Some(NextUp::Prepared(done))
        }
        message = messages.recv() => {
            *in_a_row = 0;
            message.map(NextUp::Message)
        }
    }
}

/// A step of a turn's start, in the order they come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hop {
    /// What it needs of the record was read, and the turn is still to go.
    Prepared,
    /// A lease was asked for it, and answered.
    LeaseAsked,
    Leased,
    /// The record was told where it runs (`hub.turn_started`).
    Placed,
    /// Its `StartTurn` was handed to the node's line.
    Sent,
    /// The runner took up its node's answer.
    Applied,
    /// Its message is out of the queue (`hub.queued_sent`).
    QueuedSent,
}

/// The names of [`Hop`]'s steps as the log says them, in their order.
const HOPS: [&str; 7] = ["prepared_ms", "lease_asked_ms", "leased_ms", "placed_ms", "sent_ms", "applied_ms", "queued_sent_ms"];

/// When each step of a turn's start was come to, in milliseconds from when
/// the runner took the turn up: each the last time it was, for one come to
/// twice.
pub(super) struct TurnHops {
    turn: Option<String>,
    /// How long after the record started it the runner took it up.
    lag_ms: Millis,
    began: std::time::Instant,
    /// Times it was prepared, everything read for it.
    preps: u32,
    /// Times what was prepared for it before was used again ([`KeptPrep`]).
    reused: u32,
    at: [Option<u64>; HOPS.len()],
    /// How long its optional context took to read, in all.
    context_ms: Option<u64>,
    /// When it came to wait for its cloud sandbox, and how long it was until
    /// it was last taken up again since.
    boot_from: Option<std::time::Instant>,
    boot_ms: Option<u64>,
    /// The line its `StartTurn` was handed to, and when; and how long after
    /// that the last piece of its skills was given there.
    sent: Option<(NodeId, std::time::Instant)>,
    skill_sync_ms: Option<u64>,
}

impl TurnHops {
    pub(super) fn new(turn: Option<&str>, lag_ms: Millis) -> TurnHops {
        TurnHops {
            turn: turn.map(str::to_owned),
            lag_ms: lag_ms.max(0),
            began: std::time::Instant::now(),
            preps: 0,
            reused: 0,
            at: [None; HOPS.len()],
            context_ms: None,
            boot_from: None,
            boot_ms: None,
            sent: None,
            skill_sync_ms: None,
        }
    }

    /// One line of where the time went, for a start that took
    /// [`SLOW_TURN_START_MS`] or more in all; a step never come to is `-`.
    /// After the steps, how long its parts took: its optional context's
    /// reads, the wait for its sandbox, its lease, and its skills' files
    /// from its `StartTurn` on.
    pub(super) fn slow(&self, thread: &ThreadId) -> Option<String> {
        let last = self.at.iter().flatten().max().copied().unwrap_or(0);
        if last.saturating_add(self.lag_ms as u64) < SLOW_TURN_START_MS {
            return None;
        }
        let mut line = format!("pill-hub: slow turn start: thread={thread} turn={} taken_up_ms={} preps={}", self.turn.as_deref().unwrap_or("-"), self.lag_ms, self.preps);
        let at = |hop: Hop| self.at[hop as usize];
        let lease_ms = at(Hop::Leased).zip(at(Hop::LeaseAsked)).and_then(|(leased, asked)| leased.checked_sub(asked));
        let parts = [("context_ms", self.context_ms), ("boot_ms", self.boot_ms), ("lease_ms", lease_ms), ("skill_sync_ms", self.skill_sync_ms), ("reused", Some(u64::from(self.reused)))];
        for (name, at) in HOPS.into_iter().zip(self.at).chain(parts) {
            line.push_str(&match at {
                Some(at) => format!(" {name}={at}"),
                None => format!(" {name}=-"),
            });
        }
        Some(line)
    }

    #[cfg(test)]
    pub(super) fn set(&mut self, hop: Hop, at: u64) {
        self.at[hop as usize] = Some(at);
    }

    #[cfg(test)]
    pub(super) fn set_parts(&mut self, context_ms: u64, boot_ms: u64, skill_sync_ms: u64) {
        (self.context_ms, self.boot_ms, self.skill_sync_ms) = (Some(context_ms), Some(boot_ms), Some(skill_sync_ms));
    }
}

/// How a turn still shown open on a machine its thread no longer lives on is
/// closed ([`Runner::close_left_turn`]).
pub(super) fn left_turn() -> Meta {
    Meta::Outcome { outcome: TurnOutcome::Interrupted, error: Some("the thread left the machine this turn ran on".into()) }
}

/// For tests alone: holds what a thread's turn is prepared with on its
/// reader once it is read, as a slow read would be, until let go; its
/// pulse's read the same; fails looks at its row; and has its turns wait
/// their optional context out.
#[cfg(test)]
pub(crate) mod prep_gate {
    use std::collections::HashMap;
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::Duration;

    #[derive(Default)]
    struct State {
        open: bool,
        /// Reads still let by while it is not open.
        let_by: usize,
        /// Reads that came to it.
        reads: usize,
    }

    type Gate = Arc<(Mutex<State>, Condvar)>;

    static GATES: Mutex<Option<HashMap<String, Gate>>> = Mutex::new(None);
    static UNREADABLE: Mutex<Option<HashMap<String, usize>>> = Mutex::new(None);
    static WAIT_OUT: Mutex<Vec<String>> = Mutex::new(Vec::new());
    static HURRY: Mutex<Vec<String>> = Mutex::new(Vec::new());
    static RESTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

    /// The longest a hurried thread's turn waits between looks.
    pub(super) const HURRIED: Duration = Duration::from_millis(5);

    /// How long a turn that waits its context out waits for each part of it:
    /// its flush and its read together under what a turn is prepared in
    /// (`PREP_MOST`).
    pub(super) const WAITED_OUT: Duration = Duration::from_secs(10);

    pub(crate) struct Held {
        name: String,
        gate: Gate,
    }

    fn hold_named(name: String) -> Held {
        let gate = Gate::default();
        GATES.lock().unwrap().get_or_insert_default().insert(name.clone(), gate.clone());
        Held { name, gate }
    }

    pub(crate) fn hold(thread: &pill_proto::ThreadId) -> Held {
        hold_named(thread.to_string())
    }

    pub(crate) fn hold_pulse(thread: &pill_proto::ThreadId) -> Held {
        hold_named(format!("pulse:{thread}"))
    }

    /// The next `times` looks at `thread`'s row fail.
    pub(crate) fn unreadable(thread: &pill_proto::ThreadId, times: usize) {
        UNREADABLE.lock().unwrap().get_or_insert_default().insert(thread.to_string(), times);
    }

    /// How many looks at `thread`'s row are still to fail.
    pub(crate) fn unreadable_left(thread: &pill_proto::ThreadId) -> usize {
        UNREADABLE.lock().unwrap().as_ref().and_then(|left| left.get(thread.as_str()).copied()).unwrap_or(0)
    }

    /// From here on `thread`'s turns wait their optional context out, where
    /// a hub's would go without it past its budget: for a test of what that
    /// context says, which a machine slow for a moment would else fail.
    pub(crate) fn wait_out(thread: &pill_proto::ThreadId) {
        WAIT_OUT.lock().unwrap().push(thread.to_string());
    }

    pub(super) fn waits_out(thread: &pill_proto::ThreadId) -> bool {
        WAIT_OUT.lock().unwrap().iter().any(|kept| kept == thread.as_str())
    }

    /// From here on `thread`'s turns wait only a moment between looks
    /// ([`super::look_wait`]).
    pub(crate) fn hurry(thread: &pill_proto::ThreadId) {
        HURRY.lock().unwrap().push(thread.to_string());
    }

    pub(super) fn hurries(thread: &pill_proto::ThreadId) -> bool {
        HURRY.lock().unwrap().iter().any(|kept| kept == thread.as_str())
    }

    /// [`hurry`], but its rest once its looks run out
    /// ([`super::UNREAD_REST`]) is as long as a hub's: for a test of what
    /// comes in it.
    pub(crate) fn hurry_to_rest(thread: &pill_proto::ThreadId) {
        RESTS.lock().unwrap().push(thread.to_string());
        hurry(thread);
    }

    pub(super) fn rests(thread: &pill_proto::ThreadId) -> bool {
        RESTS.lock().unwrap().iter().any(|kept| kept == thread.as_str())
    }

    pub(super) fn fails(thread: &pill_proto::ThreadId) -> bool {
        let mut left = UNREADABLE.lock().unwrap();
        match left.get_or_insert_default().get_mut(thread.as_str()) {
            Some(left) if *left > 0 => {
                *left -= 1;
                true
            }
            _ => false,
        }
    }

    impl Held {
        /// How many reads came to it so far.
        pub(crate) fn reads(&self) -> usize {
            self.gate.0.lock().unwrap().reads
        }

        /// Lets one read by, and holds the next.
        pub(crate) fn let_one_by(&self) {
            self.gate.0.lock().unwrap().let_by += 1;
            self.gate.1.notify_all();
        }

        pub(crate) fn release(&self) {
            self.gate.0.lock().unwrap().open = true;
            self.gate.1.notify_all();
        }
    }

    impl Drop for Held {
        fn drop(&mut self) {
            self.release();
            GATES.lock().unwrap().get_or_insert_default().remove(&self.name);
        }
    }

    fn pass_named(name: &str) {
        let Some(gate) = GATES.lock().unwrap().as_ref().and_then(|gates| gates.get(name).cloned()) else { return };
        let mut state = gate.0.lock().unwrap();
        state.reads += 1;
        let (mut state, _) = gate.1.wait_timeout_while(state, Duration::from_secs(60), |state| !state.open && state.let_by == 0).unwrap();
        state.let_by = state.let_by.saturating_sub(1);
    }

    pub(super) fn pass(thread: &pill_proto::ThreadId) {
        pass_named(thread.as_str());
    }

    pub(super) fn pass_pulse(thread: &pill_proto::ThreadId) {
        pass_named(&format!("pulse:{thread}"));
    }

    /// Holds each slice of `node`'s threads looked at for handoffs left
    /// running ([`super::Runner::sweep_idle_orphan_handoffs`]), once read.
    pub(crate) fn hold_orphans(node: &pill_proto::NodeId) -> Held {
        hold_named(format!("orphans:{node}"))
    }

    pub(crate) fn pass_orphans(node: &pill_proto::NodeId) {
        pass_named(&format!("orphans:{node}"));
    }

    /// Holds the end of each wait before `node`'s threads are looked at again
    /// for those ([`super::Runner::look_again_for_orphans`]).
    pub(crate) fn hold_orphan_waits(node: &pill_proto::NodeId) -> Held {
        hold_named(format!("orphan-waits:{node}"))
    }

    pub(crate) async fn pass_orphan_wait(node: &pill_proto::NodeId) {
        let name = format!("orphan-waits:{node}");
        if GATES.lock().unwrap().as_ref().is_some_and(|gates| gates.contains_key(&name)) {
            let _ = tokio::task::spawn_blocking(move || pass_named(&name)).await;
        }
    }
}

/// A handoff entry frame's number in this run of the hub: two said in the
/// same millisecond (running, then failed) are two frames to the node.
static HANDOFF_ENTRY_NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A turn waiting on a lease the grant broker could not give yet: its
/// message, how often it was asked for, since when, and until when it waits.
#[derive(Clone, Debug)]
pub struct LeaseHold {
    pub message: String,
    pub attempts: u32,
    pub since: Millis,
    pub until: Millis,
    /// What a turn that could not start waits for (`signin_held`): one held
    /// while Pill's gateway is not connected to the hub
    /// ([`Runner::hold_gateway_link`]) goes as soon as the gateway is back.
    /// Of no meaning for a lease (`lease_held`).
    pub hold: HoldFor,
    /// The hub's one notice of this wait is posted
    /// ([`Runner::tell_provider_wait`]): kept as the message is held again,
    /// so no later try posts it again. Of no meaning for a lease.
    pub noticed: bool,
    /// How many times it waited for what its node has still to send
    /// ([`Runner::hold_for_pieces`]): kept as the message is held again, so
    /// it waits for that only so often. Of no meaning for a lease.
    pub behind: u32,
}

/// A message refused for what its thread runs on
/// ([`Runner::runs_refused`]), and which kind of refusal it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunsRefused {
    pub head: String,
    pub kind: RunsRefusalKind,
}

/// What a message was refused for, of what its thread runs on: what may
/// repair it differs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunsRefusalKind {
    /// No harness is named for it: pill-router answering again, or serving
    /// a model again, names it none. One of its models served to other
    /// harnesses may.
    NoHarness,
    /// A model Antigravity cannot run where it is signed in (B129), or one
    /// Codex Security may not: where that is judged by what pill-router
    /// says it serves, pill-router answering again, or any model turned on
    /// there (by whatever name the thread has it), may lift it.
    PolicyOrRouter,
}

/// What a broker said as it refused a lease worth asking again for: the
/// harness leased for, how long it said to wait, why, and whether none of
/// its accounts could be leased or it could not answer for them at all.
#[derive(Clone, Copy, Debug)]
pub(super) struct LeaseRefusal<'a> {
    pub harness: &'a str,
    pub retry_after: Option<Duration>,
    pub why: &'a str,
    pub no_eligible: bool,
    pub broker_transient: bool,
}

/// The most characters a lease wait's reason shows.
pub(super) const LEASE_WAIT_REASON_MOST: usize = 160;

/// Why a turn waits for its lease, as its screen names it: the broker not
/// answering for its accounts, every account at a limit, or none free now
/// for another reason.
pub(super) fn lease_wait_kind(why: &str, no_eligible: bool, broker_transient: bool) -> pill_proto::LeaseWaitKind {
    let lower = why.to_ascii_lowercase();
    if broker_transient {
        pill_proto::LeaseWaitKind::Broker
    } else if no_eligible || lower.contains("429") || lower.contains("rate limit") || lower.contains("quota") {
        pill_proto::LeaseWaitKind::Quota
    } else {
        pill_proto::LeaseWaitKind::Unavailable
    }
}

/// What a broker said, made safe to show on a thread's screen: one line,
/// no raw JSON or markup (a proxy's HTML error page is cut at its first
/// tag), no broker address (`pill-router at <url> cannot be reached` is
/// `pill-router cannot be reached`: a tailnet or LAN address is never
/// shown), nothing shaped like a token or key, at most
/// [`LEASE_WAIT_REASON_MOST`] characters.
pub(super) fn lease_wait_reason(why: &str) -> String {
    let flat = why.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut = match flat.find(['{', '[', '<']) {
        Some(at) => flat[..at].trim_end_matches([' ', ':', ',']),
        None => flat.as_str(),
    };
    let mut words: Vec<String> = Vec::new();
    let mut after_bearer = false;
    let mut said = cut.split(' ').filter(|w| !w.is_empty()).peekable();
    while let Some(word) = said.next() {
        // `at <url>`: the address left out, what ended it (`:`, `,`) kept
        // on the word before.
        if word.eq_ignore_ascii_case("at") && said.peek().is_some_and(|next| next.contains("://")) {
            let url = said.next().unwrap_or_default();
            let end = &url[url.trim_end_matches([':', ',', ';', '.']).len()..];
            match words.last_mut() {
                Some(last) => last.push_str(end),
                None => words.push(end.to_owned()),
            }
            after_bearer = false;
            continue;
        }
        let secret = after_bearer || token_like(word);
        after_bearer = word.eq_ignore_ascii_case("bearer");
        words.push(if secret { "[redacted]".to_owned() } else { word.to_owned() });
    }
    let line = words.into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    let line = line.trim_end_matches([' ', ':', ',']).to_owned();
    if line.chars().count() <= LEASE_WAIT_REASON_MOST {
        return line;
    }
    let mut short: String = line.chars().take(LEASE_WAIT_REASON_MOST - 1).collect();
    short.truncate(short.trim_end().len());
    short.push('…');
    short
}

/// Whether a word looks like a credential: a known token prefix, a JWT, or
/// a long unbroken run of key characters with both letters and digits.
fn token_like(word: &str) -> bool {
    let word = word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-');
    const PREFIXES: [&str; 8] = ["sk-", "ya29.", "gho_", "ghp_", "ghs_", "github_pat_", "xox", "eyJ"];
    if PREFIXES.iter().any(|p| word.starts_with(p)) && word.len() >= 12 {
        return true;
    }
    word.len() >= 32
        && word.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | '+' | '='))
        && word.chars().any(|c| c.is_ascii_digit())
        && word.chars().any(|c| c.is_ascii_alphabetic())
}

/// Why a fork waits for its machine (`create_base`), in plain words.
pub(super) fn fork_needs_update(machine: Option<&str>) -> String {
    match machine {
        Some(name) => format!("update Pill on {name} to run a forked thread"),
        None => "update Pill on its machine to run a forked thread".to_owned(),
    }
}

/// The first line of what a carry-on says of the asks a cut withdrew
/// ([`withdrawn_asks_said`]): told apart by it as the hub's words, never
/// someone's folded in ([`is_withdrawn_asks_paragraph`]).
pub(super) const WITHDRAWN_ASKS_HEADER: &str = "Asks raised in the interrupted turn that were withdrawn when it was cut short (re-raise if still needed):";

/// The words a carry-on adds for `asks` a cut withdrew ([`Runner::cut_as`]):
/// those of pill's alone, in id order, each title on one line and kept
/// short; `None` when none is pill's. One in `cut_held` (its withdrawal said
/// `cut`: the record holds its item for this carry-on) names that item and
/// what becomes of it, since leaving the ask unraised now hands the item to
/// the hub once the turn ends.
pub(super) fn withdrawn_asks_said(mut asks: Vec<Ask>, cut_held: &BTreeSet<String>) -> Option<String> {
    asks.retain(|ask| ask.from == AskFrom::Pill);
    if asks.is_empty() {
        return None;
    }
    asks.sort_by(|a, b| a.id.cmp(&b.id));
    asks.dedup_by(|a, b| a.id == b.id);
    let mut said = String::from(WITHDRAWN_ASKS_HEADER);
    for ask in &asks {
        let title: String = ask.title.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect();
        said.push_str(&format!("\n- `{}` — {title}", ask.id));
        if let Some(item) = ask.item.as_ref().filter(|_| cut_held.contains(ask.id.as_str())) {
            said.push_str(&format!(" (`{item}` stays held for this turn; the hub starts it when this turn ends unless you raise this ask again or hold the item)"));
        }
    }
    Some(said)
}

/// Whether `paragraph` (one of a message's, between blank lines) is what a
/// carry-on says of withdrawn asks ([`withdrawn_asks_said`]): its header
/// line, then one or more lines each naming an ask. Someone's words that
/// only quote the header are never taken for it.
pub(super) fn is_withdrawn_asks_paragraph(paragraph: &str) -> bool {
    let Some(after) = paragraph.trim().strip_prefix(WITHDRAWN_ASKS_HEADER) else {
        return false;
    };
    let Some(lines) = after.strip_prefix("\r\n").or_else(|| after.strip_prefix('\n')) else {
        return false;
    };
    let mut lines = lines.lines().peekable();
    lines.peek().is_some() && lines.all(|line| line.starts_with("- `"))
}

/// The first line of what a carry-on says of the jobs its thread still has
/// going ([`active_jobs_said`]): told apart by it as the hub's words, never
/// someone's folded in ([`is_active_jobs_paragraph`]).
pub(super) const ACTIVE_JOBS_HEADER: &str = "Jobs of this thread still queued or running from before the interruption (wait with `op_wait` or read with `job_output` instead of starting duplicates):";

/// The most characters of a job's command a carry-on says.
const ACTIVE_JOB_COMMAND_MOST: usize = 120;

/// The words a carry-on adds for `jobs` of its thread: those queued or
/// running that the thread did not stop itself, in id order, each command on
/// one line and kept short; `None` when there is none. A turn cut as its
/// `job_start` waited never read the job's id, and would start it again.
/// The row of a job that waits or runs keeps its command whole, for it to
/// run: the user part of every address and every link's key in it are cut
/// here ([`pill_proto::link_tokens::redact`]), before it is kept short, so
/// no part of one is left at its end.
pub(super) fn active_jobs_said(mut jobs: Vec<Job>) -> Option<String> {
    jobs.retain(|job| matches!(job.state, JobState::Queued | JobState::Running) && !job.self_stopped);
    if jobs.is_empty() {
        return None;
    }
    jobs.sort_by(|a, b| a.id.cmp(&b.id));
    jobs.dedup_by(|a, b| a.id == b.id);
    let mut said = String::from(ACTIVE_JOBS_HEADER);
    for job in &jobs {
        let state = if job.state == JobState::Queued { "queued" } else { "running" };
        let command: String = pill_proto::link_tokens::redact(&job.command).split(|c: char| c.is_whitespace() || c.is_control()).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ");
        let short = match command.char_indices().nth(ACTIVE_JOB_COMMAND_MOST) {
            Some(_) => format!("{}\u{2026}", command.chars().take(ACTIVE_JOB_COMMAND_MOST - 1).collect::<String>().trim_end()),
            None => command,
        };
        said.push_str(&format!("\n- `{}` ({state}) \u{2014} {short}", job.id));
    }
    Some(said)
}

/// Whether `paragraph` (one of a message's, between blank lines) is what a
/// carry-on says of its thread's jobs ([`active_jobs_said`]): its header
/// line, then one or more lines each naming a job. Someone's words that
/// only quote the header are never taken for it.
pub(super) fn is_active_jobs_paragraph(paragraph: &str) -> bool {
    let Some(after) = paragraph.trim().strip_prefix(ACTIVE_JOBS_HEADER) else {
        return false;
    };
    let Some(lines) = after.strip_prefix("\r\n").or_else(|| after.strip_prefix('\n')) else {
        return false;
    };
    let mut lines = lines.lines().peekable();
    lines.peek().is_some() && lines.all(|line| line.starts_with("- `job_"))
}

/// The hub's carry-on `text` as it is handed: what it says of its thread's
/// jobs (`note`, [`active_jobs_said`]) right after the prompt it starts with
/// (one of `prompts`, or one an earlier hub wrote), before anyone's words
/// folded in, so the hub's words come first; and any said in it before is
/// gone, never said twice nor of a job that ended since. `text` as it is
/// when it starts with none of them: not the hub's carry-on.
pub(super) fn with_active_jobs(text: &str, prompts: &[String], note: Option<&str>) -> String {
    let Some(prompt) = leading_carry_on(text, prompts) else { return text.to_owned() };
    let (said, rest) = text.split_at(prompt);
    let rest: Vec<&str> = rest.split("\n\n").filter(|paragraph| !is_active_jobs_paragraph(paragraph)).collect();
    let rest = rest.join("\n\n");
    let Some(note) = note else { return format!("{said}{rest}") };
    // Always a paragraph of its own, whatever followed the prompt; the
    // indentation of the next line is someone's.
    let breaks = |c: char| c == '\n' || c == '\r';
    let line = rest.trim_start_matches([' ', '\t']);
    let rest = if line.is_empty() || line.starts_with(breaks) { line.trim_start_matches(breaks) } else { line };
    match rest.trim().is_empty() {
        true => format!("{said}\n\n{note}"),
        false => format!("{said}\n\n{note}\n\n{rest}"),
    }
}

/// What a fork's harness is told before the conversation it was copied
/// with, when it edits a repository: its worktree is cut afresh from the
/// folder's current `HEAD`, never from the branch its source worked on.
pub(super) const FORK_FRESH_CHECKOUT: &str = "This thread was forked from another one. Its folder is a fresh checkout of the repository's current HEAD: changes the conversation below describes on the other thread's branch are not here unless they were merged.";

/// A thread whose turn the record could not be asked for, the store failing
/// to read ([`Runner::hold_want`]): the head of its queue it was asked for
/// (None where its row could not be read at all), how often it was asked,
/// since when, until when it waits before it is asked again, and the
/// generation of the timer that asks ([`Runner::want_gen`]): a timer of an
/// earlier wait finds nothing to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WantHold {
    pub message: Option<String>,
    pub attempts: u32,
    pub since: Millis,
    pub until: Millis,
    pub generation: u64,
}

/// Whether the stop asked for a thread (`asked`, the turn's id) stops the
/// turn the record runs now (`turn`): that very turn, or any while it runs
/// none ([`Runner::stop_asked`]).
pub(super) fn stop_asked_for(asked: Option<&String>, turn: Option<&pill_proto::TurnId>) -> bool {
    asked.is_some_and(|asked| turn.is_none_or(|turn| turn.to_string() == *asked))
}

/// Whether a member is told a turn could not start ([`Runner::fail_turn_as`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    /// A real refusal: a notice says why, and the message waits, refused,
    /// until something changes.
    Told,
    /// [`Refusal::Told`], at a limit its harness's watch waits out
    /// ([`Runner::keeps_watched_at_limit`]): the watch resumes the thread with
    /// the message, which is kept for it whatever it says.
    Watched,
    /// A start that did not fail, so nothing is said: one the hub's own stop
    /// cut short, whose message runs once the thread is taken up again; or one
    /// refused as its thread was moved off the cloud sandbox it was being
    /// placed in ([`Runner::place_moved_off`]), whose message, refused by
    /// nothing, is placed again at once where the thread runs now.
    Quiet,
}

/// Which part of a turn's start read ([`Runner::dispatch`]) failed: each
/// holds the turn with its own words.
enum StartRead {
    /// Where its heavy jobs run.
    HeavyJobs(String),
    /// What its sign-in is decided from.
    Signin(String),
}

/// What a turn's sign-in is decided from: the workspace (its routing),
/// its accounts, the row of the model `wanted` names, and every model.
type SigninRead = (Option<Workspace>, Vec<pill_proto::Account>, Option<pill_proto::Model>, Vec<pill_proto::Model>);

pub(super) fn signin_of(store: &SqliteStore, wanted: Option<&str>) -> Result<SigninRead, StoreError> {
    let row = match wanted {
        Some(name) => store.find::<pill_proto::Model>(name)?,
        None => None,
    };
    Ok((store.find::<Workspace>(WORKSPACE_KEY)?, store.all::<pill_proto::Account>()?, row, store.all::<pill_proto::Model>()?))
}

/// Whether a paused project keeps this thread going: one of its outcomes,
/// or an open item it claims, is kept through the pause.
pub(crate) fn kept_through_pause(store: &SqliteStore, project: &Project, thread: &Thread) -> Result<bool, StoreError> {
    let Some(pause) = &project.pause else { return Ok(false) };
    let kept_outcome = |outcome: Option<&pill_proto::OutcomeId>| -> Result<bool, StoreError> {
        let mut next = outcome.cloned();
        let mut steps = 0;
        while let Some(id) = next {
            if pause.keep.outcomes.contains(&id) {
                return Ok(true);
            }
            steps += 1;
            if steps > 64 {
                break;
            }
            next = store.find::<pill_proto::Outcome>(id.as_str())?.and_then(|o| o.parent);
        }
        Ok(false)
    };
    if pause.keep.outcomes.is_empty() && pause.keep.items.is_empty() {
        return Ok(false);
    }
    for outcome in &thread.outcomes {
        if kept_outcome(Some(outcome))? {
            return Ok(true);
        }
    }
    // Only this thread's open claims, by the `claim_thread` index: a hold
    // check between turns (`reach::Holds::held_thread`) and every seat
    // (`reach::seats`) read as many items as the thread claims, not every
    // item of the workspace.
    for item in store.open_items_claimed_by(&thread.id)? {
        if pause.keep.items.contains(&item.id) || kept_outcome(item.outcome.as_ref())? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// How many pieces before a turn's start, and after it, are read for the
/// message its node began it with: the node writes that message just before
/// the start, or (late) just after.
pub(super) const BEGAN_LOOK_BACK: u64 = 8;

pub(super) const BEGAN_LOOK_ON: u64 = 4;

/// Whether `pieces` (read from before the turn that starts at `seq`) show a
/// member's message as what that turn took: one written after the turn
/// before it ended, and before the turn's own end; or the turn's start says
/// so itself (a member's steer the node wrote above the last turn's end,
/// which this turn takes up).
pub(super) fn member_began(pieces: &[wire::EntryFrame], seq: u64) -> bool {
    let mut member = false;
    for piece in pieces {
        if piece.seq > seq + BEGAN_LOOK_ON {
            break;
        }
        match (&piece.turn, &piece.entry) {
            (Some(TurnMark::Started { member: true, .. }), _) if piece.seq == seq => return true,
            // The turn before it ended: what came before was that turn's.
            (Some(TurnMark::Ended { .. }), _) if piece.seq < seq => member = false,
            (Some(TurnMark::Ended { .. }), _) => break,
            (_, Some(pill_proto::transcript::EntryBody::Message { from: MessageFrom::Member { .. }, .. })) => member = true,
            _ => {}
        }
    }
    member
}

/// Whether a thread waits in the queue (`state`) with nothing that runs
/// by itself: nothing queued (`queued_empty`), or only words held from
/// running until someone acts (`held_words`: a member's stop kept them,
/// [`Runner::kept_hold`], or its head is refused); no carry-on of the
/// hub's to run again (`again`, [`Runner::again`]); and no run its node
/// asked for waiting for room on its place (`asked`, [`Runner::held`]).
/// Such a wait, let in, would start a turn with no word to run, or run
/// words that wait for someone to act.
pub(super) fn waits_with_nothing_to_run(state: ThreadState, queued_empty: bool, again: bool, asked: bool, held_words: bool) -> bool {
    state == ThreadState::Queued && !again && !asked && (queued_empty || held_words)
}

/// Whether a turn was asked for because its node begins it: a helper's
/// run that the hub allowed, or a turn the node showed before the record
/// knew of it. The command that asked says so in its id.
pub(super) fn begun_by_node(cause: &Cause, thread: &ThreadId) -> bool {
    match cause {
        Cause::Command { id } => {
            *id == format!("helper:{thread}")
                || id.starts_with(&format!("helper:{thread}:"))
                || id.starts_with(&format!("turn-wanted:{thread}:helper:"))
                || id.starts_with(&format!("turn-begun:{thread}:"))
        }
        Cause::Tick => false,
    }
}

/// The hub's move-up of a thread it read as waiting in the queue, for a
/// person now waiting on it. Only moved up: a thread no longer waiting
/// (its wait cancelled since the hub read it) is refused, never started or
/// queued again.
pub(super) fn move_up(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: true })
}

/// Whether a person waits on the turn asked for with `first` at its head
/// (M3): its head is a member's, or a member's message waits anywhere in
/// the queue, as the record reads it (`person_waits`). A member's message
/// behind a hub's `job-ended:` or `told:` head ends that head's gathering
/// at once ([`remaining_gather_wait`]), and the turn it asks for goes ahead
/// of work nobody waits on when room is full, as the person's own would.
pub(super) fn person_waits_on(first: &QueuedMessage, queued: &[QueuedMessage]) -> bool {
    std::iter::once(first).chain(queued).any(|message| matches!(message.by, Actor::Member { .. }))
}

/// Whether a thread's row was written after the revision it was read at
/// (`seen`) a moment ago (N1): what wrote it has events of its own on their
/// way. Never for a row read with no revision to hold it to.
pub(super) fn moved_since(seen: Option<pill_proto::Revision>, row: &Thread) -> bool {
    seen.is_some_and(|seen| row.rev != seen)
}

/// The order that has a node read a folder of past sessions. Its id is the
/// row's own, so a node told twice reads it once.
pub(super) fn source_order(row: &SessionSource) -> HubFrame {
    HubFrame::Source(order_of(row))
}

pub(super) fn order_of(row: &SessionSource) -> wire::SourceOrder {
    let format = match &row.format {
        SourceFormat::Harness { harness } => wire::SourceFormat::Harness { harness: harness.clone() },
        SourceFormat::Open => wire::SourceFormat::Open,
    };
    wire::SourceOrder { id: format!("source:{}:{}", row.path, row.created_rev), folder: row.path.clone(), format, remove: false, again: None }
}

/// A folder to be read again: an order of its own (a node takes an order
/// once), with what to read again.
pub(super) fn source_again(row: &SessionSource, seq: u64, full: bool) -> HubFrame {
    let mut order = order_of(row);
    order.id = format!("{}:again:{seq}", order.id);
    order.again = Some(full);
    HubFrame::Source(order)
}

impl Runner {
    /// A thread has a message waiting: ask the record for a turn. The
    /// record starts it, queues it, or says an ask of the thread's own
    /// blocks it.
    ///
    /// Where the store fails to read (the thread's row, or what admitting
    /// its turn reads), the admission is held and asked for again by itself
    /// ([`Runner::hold_want`]), up to the hub's `retry_tries_most` tries and
    /// `retry_for_most_ms`. Past them, a head that was read is refused,
    /// still queued; a give-up while the row itself could not be read
    /// refuses nothing (there is no head to refuse), and the next ask starts
    /// afresh. A record whose writer has stopped (or whose read could not
    /// begin) is not asked again. A member's new message, the thread's node
    /// coming back, or a record change that may repair what it reads (an
    /// account usable again, the routing, pill-router or what a thread runs
    /// on: [`super::AfterBatch`]) asks at once rather than at the end of the
    /// wait. One the record turns away only because it is frozen for a
    /// move's copy is asked for again once it thaws ([`Runner::hold_thaw`]),
    /// never counted as a try.
    pub(super) async fn want(&mut self, thread: &ThreadId) {
        self.want_as_read(thread, None).await;
    }

    /// As [`Runner::want`], for a thread whose row was read a moment ago at
    /// revision `seen` (the stale sweep's snapshot, N1): a row written since
    /// ([`moved_since`]) holds a change whose own events are on their way (a
    /// project's stop, a `queue.cancel`, a restore), so it is left to them
    /// and nothing is asked for. Returns whether it was left so. `None`
    /// reads the row as it is, as [`Runner::want`] does.
    pub(super) async fn want_as_read(&mut self, thread: &ThreadId, seen: Option<pill_proto::Revision>) -> bool {
        // A rewind holds the thread: no turn starts until it lets go, which
        // asks again ([`Msg::RewindEnded`]). Left to that, so a sweep does
        // not count its head as asked for.
        if crate::rewinds::holds(thread) {
            return true;
        }
        // Its row could not be read a moment ago: it is read again when its
        // wait is up, not each time something else asks.
        if want_waits(self.want_held.get(thread), None, self.clock.now()) {
            return false;
        }
        // Held here by a test, a member's stop lands before the row is read.
        #[cfg(debug_assertions)]
        Box::pin(paused_for_test("PILL_HUB_TEST_PAUSE_WANT")).await;
        let id = thread.clone();
        let row = match self.record.read_fast(move |store| store.find::<Thread>(id.as_str())).await {
            Ok(Some(row)) => row,
            // Gone, or the record stops: nothing to ask for.
            Ok(None) | Err(crate::record::RecordError::Stopped) => {
                self.setups_held.remove(thread);
                self.want_held.remove(thread);
                self.gathering.remove(thread);
                return false;
            }
            Err(crate::record::RecordError::Store(err) | crate::record::RecordError::Open(err)) => {
                Box::pin(self.hold_want(thread, None, &err)).await;
                return false;
            }
        };
        // Written since the caller read it: left to that write's events.
        if moved_since(seen, &row) {
            return true;
        }
        // Looked at afresh from here: held as a setup only if this finds it so.
        // Until its row is read it stays held, for the next wake or sweep.
        self.setups_held.remove(thread);
        // A member's message for a thread already waiting in the queue: it
        // waits for a person from now on, so it goes ahead of work nobody
        // waits on.
        if row.state == ThreadState::Queued {
            if let Some(said) = row.queued.iter().find(|message| matches!(message.by, Actor::Member { .. })) {
                let id = format!("turn-wanted:{thread}:{}:person", said.id);
                // Only moved up: a wait cancelled since the read above
                // stays cancelled.
                let _ = self.record.hub(id, move_up(thread)).await;
            }
            self.want_held.remove(thread);
            self.gathering.remove(thread);
            return false;
        }
        // A message for a thread that is running waits for its turn to end.
        if matches!(row.state, ThreadState::Running | ThreadState::Archived) {
            self.want_held.remove(thread);
            self.gathering.remove(thread);
            return false;
        }
        // A message that was handed to the node, in a thread whose turn has
        // since ended, was delivered: it is no longer queued.
        let row = self.delivered(row).await;
        // Words a member's stop kept wait, held on disk, for someone to act
        // (HC-R2 FU M2): nothing lets them run by themselves.
        if Box::pin(self.kept_hold(thread, &row)).await {
            self.want_held.remove(thread);
            self.gathering.remove(thread);
            return false;
        }
        // A cut turn's carry-on, or a steer that did not reach its turn,
        // goes ahead of the queue.
        let ahead = self.again.get(thread).cloned();
        let Some(first) = ahead.as_ref().or(row.queued.first()) else {
            self.want_held.remove(thread);
            self.gathering.remove(thread);
            return false;
        };
        if self.refused.get(thread) == Some(&first.id) {
            // A hidden check-in whose failed message is refused, with a newer
            // one queued behind it and no watch waiting to resume it, is
            // never wedged by it: the refusal is lifted.
            // Never one refused for where its target says it runs: every
            // message of the thread places as it does, so lifting it only
            // fails the next at once, and the next, in a loop (Review 1
            // P1-1).
            let parked = self.limit_watch.is_watching(thread) || self.limit_watch.is_outage_parked(thread);
            // Nor one parked for its sandbox: woken for on its own backoff,
            // never cut short by a line queued behind it (#48008), nor one
            // whose sandbox could not be started: the next would fail the
            // same. Nor one behind a cut turn still to be taken up: its
            // carry-on goes first. Nor one its worker's fence left queued:
            // the hub's own lines for it (its board watch, a job's end, a
            // wake) wait behind that head until someone writes to it or its
            // ask is answered. Its scope's lines never do: the record tells
            // a hidden thread whose last turn failed nothing more of it (a
            // fresh one opens).
            let lasting = self.fence_holds(thread) || self.refusal_lasts(thread, &first.id) || self.awaits_cut_recovery(&row);
            if !wedged_lift(&row, parked, lasting) {
                self.want_held.remove(thread);
                return false;
            }
            self.unrefuse(thread);
        } else if ahead.is_none() && self.moved_head_waits_behind_cut(&row) {
            self.want_held.remove(thread);
            self.gathering.remove(thread);
            return false;
        }
        // Held for this very message: asked again when its wait is up, not
        // each time something else asks (no second timer, no extra try).
        if want_waits(self.want_held.get(thread), Some(first.id.as_str()), self.clock.now()) {
            return false;
        }
        // Held for a message no longer at the head: the head is asked for
        // now, on tries of its own.
        if self.want_held.get(thread).is_some_and(|held| held.message.as_deref().is_some_and(|message| message != first.id)) {
            self.want_held.remove(thread);
        }
        // A new project's setup opening with nothing to run it on yet (no
        // harness connected, no model picked): it waits in its queue, no
        // turn asked for, so none fails and nothing is said to have. Kept
        // apart from the refused (nothing was tried), it is asked for again
        // by whatever may name something to run on
        // ([`Runner::wake_setups_held`]) and by each stale sweep.
        if ahead.is_none() {
            let waits = Box::pin(self.setup_waits_for_a_model(&row, first)).await;
            match waits {
                Ok(true) => {
                    self.setups_held.insert(thread.clone(), first.id.clone());
                    self.want_held.remove(thread);
                    self.gathering.remove(thread);
                    return false;
                }
                Ok(false) => {}
                // The record stops: nothing to ask for.
                Err(crate::record::RecordError::Stopped) => {
                    self.want_held.remove(thread);
                    self.gathering.remove(thread);
                    return false;
                }
                // Unread, it may have nothing to run on: read again shortly,
                // never sent on to fail.
                Err(crate::record::RecordError::Store(err) | crate::record::RecordError::Open(err)) => {
                    let message = first.id.clone();
                    Box::pin(self.hold_want(thread, Some(&message), &err)).await;
                    return false;
                }
            }
        }
        // What the record tells a thread gathers for a moment, so what
        // comes close together is one turn: once. Asking again for an
        // admission already held for this message never gathers again.
        //
        // The window runs from when the head was queued, not from now: a
        // head that waited it out behind a running turn (or the runner's
        // backlog) is asked for at once, as is one with a member's or a
        // peer's message behind it. The gathering is kept by the head's
        // message, so a timer armed for an earlier head does nothing.
        let retrying_same = self.want_held.get(thread).and_then(|held| held.message.as_deref()) == Some(first.id.as_str());
        if ahead.is_none() && !retrying_same && gathers(first) {
            let wait = remaining_gather_wait(&row.queued, self.clock.now(), self.config.gather_ms);
            if wait.is_zero() {
                self.gathering.remove(thread);
            } else {
                match self.gathering.get(thread) {
                    Some((head, true)) if head == &first.id => {
                        self.gathering.remove(thread);
                    }
                    Some((head, false)) if head == &first.id => return false,
                    _ => {
                        self.gathering.insert(thread.clone(), (first.id.clone(), false));
                        self.later(wait, Msg::Gathered { thread: thread.clone(), message: first.id.clone() });
                        return false;
                    }
                }
            }
        } else {
            self.gathering.remove(thread);
        }
        let person_waiting = person_waits_on(first, &row.queued);
        let id = format!("turn-wanted:{thread}:{}:{}", first.id, self.record.revision());
        let wanted = Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting, move_up_only_if_queued: false });
        match self.record.hub(id, wanted).await {
            Ok(applied) => {
                self.want_held.remove(thread);
                if let Output::Blocked { ask } = applied.output {
                    let waiting = self.blocked.entry(ask).or_default();
                    if !waiting.contains(thread) {
                        waiting.push(thread.clone());
                    }
                }
            }
            // Frozen for a move's copy: asked again once it thaws, as a
            // channel's message is, never dropped (N2).
            Err(err) if crate::record::is_frozen_out(&err) => {
                let message = first.id.clone();
                self.hold_thaw(thread, &message);
            }
            // The store failed reading what the admission reads: asked again.
            Err(err) if is_want_retryable(&err) => {
                let message = first.id.clone();
                Box::pin(self.hold_want(thread, Some(&message), &err.to_string())).await;
            }
            Err(err) => {
                self.want_held.remove(thread);
                eprintln!("pill-hub: a turn for {thread} could not be asked for: {err}");
            }
        }
        false
    }

    /// Whether `first`, all that `row` has queued, is the hub's opening of a
    /// new project's setup discussion with nothing to run it on: nothing
    /// named by the record, nor a harness of the hub's own. With anything
    /// queued behind it (a member's message, an agent's), someone waits for
    /// an answer: its turn is asked for, and says what is missing.
    async fn setup_waits_for_a_model(&self, row: &Thread, first: &QueuedMessage) -> Result<bool, crate::record::RecordError> {
        if !row.project_setup || row.queued.len() != 1 || self.config.harness.is_some() || !first.id.starts_with(pill_record::PROJECT_SETUP_OPENING) {
            return Ok(false);
        }
        let id = row.id.clone();
        self.record.read_fast(move |store| store.nothing_to_run_on(&id)).await
    }

    /// Something that may name what a held setup discussion runs on changed
    /// ([`super::limits::may_end_a_setups_wait`]): each is asked for again,
    /// and held again where it still has nothing. Not one whose project is
    /// archived or stopped, as a reconcile leaves it: once a stopped one is
    /// started again, the next stale sweep asks for its setup
    /// ([`Runner::sweep_idle_thread`]).
    pub(super) async fn wake_setups_held(&mut self) {
        let held: Vec<ThreadId> = self.setups_held.keys().cloned().collect();
        for thread in held {
            let Some(row) = self.thread(&thread).await else { continue };
            if !self.project_shut(&row).await {
                Box::pin(self.want_as_read(&thread, None)).await;
            }
        }
    }

    /// Takes out of a thread's queue the message its node was handed, when
    /// the record still lists it. Returns the row as it is afterwards.
    pub(super) async fn delivered(&mut self, row: Thread) -> Thread {
        let kept = self.transcripts.view(&row.id).map(|view| view.sent).unwrap_or_default();
        let sent = sent_parts(&kept).1.to_owned();
        match row.queued.first() {
            Some(first) if !sent.is_empty() && first.id == sent => {
                let gone = Command::HubQueuedSent(QueuedOne { thread: row.id.clone(), message: sent.clone() });
                let turn = row.turn.as_ref().map(|turn| turn.to_string());
                let _ = self.record.hub(queued_sent_id(&row.id, turn.as_deref(), &sent), gone).await;
                self.thread(&row.id).await.unwrap_or(row)
            }
            _ => row,
        }
    }

    /// A project's check-in turn ended (`TurnEnded`): its scorecard goes
    /// to the record, with the calls it made and how it began, from a task
    /// of its own so the turn's end never waits on that write. What it did
    /// is counted up to the revision its turn ended at (`end_rev`): a next
    /// turn begun before that write lands is never this one's. An end of
    /// another turn of the thread than the one counted scores nothing.
    pub(super) fn score_check_in(&mut self, thread: &ThreadId, event: &Event) {
        let Some(start) = self.check_in_turns.get(thread) else { return };
        if event.detail["turn"].as_str().is_some_and(|ended| ended != start.turn.to_string()) {
            return;
        }
        let Some(start) = self.check_in_turns.remove(thread) else { return };
        let calls = self.tools.check_in_turns().end(thread).unwrap_or_default();
        let outcome = check_in_outcome(event.detail["how"].as_str());
        let scored = Command::HubCheckInScored(pill_proto::command::CheckInScored {
            project: start.project,
            thread: thread.clone(),
            started_at: start.started_at,
            start_rev: start.start_rev,
            end_rev: Some(event.rev.0),
            tool_calls: calls.tool_calls,
            read_calls: calls.read_calls,
            free_slots_before: start.free_slots_before,
            outcome: outcome.to_owned(),
        });
        let (record, id, thread) = (self.record.clone(), format!("check-in-scored:{thread}:{}", start.turn), thread.clone());
        tokio::spawn(async move {
            if let Err(why) = record.hub(id, scored).await {
                eprintln!("pill-hub: the scorecard of check-in {thread} was not kept: {why:?}");
            }
        });
    }

    /// No turn of `thread` is counted for a check-in's scorecard any more
    /// (it was archived or removed): what was counted is let go of.
    pub(super) fn forget_check_in(&mut self, thread: &ThreadId) {
        if self.check_in_turns.remove(thread).is_some() {
            self.tools.check_in_turns().end(thread);
        }
    }

    /// Tells the record the thread's turn has ended, and how. `id` names
    /// the end, so telling it twice ends one turn. `true` when this call
    /// ended the turn.
    pub(super) async fn end_turn(&mut self, thread: &ThreadId, id: String, how: HowEnded, reason: Option<String>) -> bool {
        self.end_turn_of_upto(thread, None, id, how, reason, None).await
    }

    /// [`Runner::end_turn`] for `turn` alone: nothing is done when the
    /// thread runs another turn now, or none.
    pub(super) async fn end_turn_of(&mut self, thread: &ThreadId, turn: Option<pill_proto::TurnId>, id: String, how: HowEnded, reason: Option<String>) -> bool {
        self.end_turn_of_upto(thread, turn, id, how, reason, None).await
    }

    /// [`Runner::end_turn_of`] with the end it tells, at piece `upto`: only
    /// ends up to it are accounted for ([`Runner::account_ends_upto`]). With
    /// no `turn`, whichever the thread runs.
    pub(super) async fn end_turn_of_upto(&mut self, thread: &ThreadId, turn: Option<pill_proto::TurnId>, id: String, how: HowEnded, reason: Option<String>, upto: Option<u64>) -> bool {
        Box::pin(self.end_turn_of_upto_inner(thread, turn, id, how, reason, upto)).await
    }

    async fn end_turn_of_upto_inner(&mut self, thread: &ThreadId, turn: Option<pill_proto::TurnId>, id: String, how: HowEnded, reason: Option<String>, upto: Option<u64>) -> bool {
        let row = self.thread(thread).await;
        let current = row.as_ref().and_then(|row| row.turn.clone());
        if turn.is_some() && current != turn {
            return false;
        }
        // The turn's message was taken: what was noted for it, and for any
        // message no longer waiting, goes.
        self.prune_steered(thread, row.as_ref());
        // A handoff sent with this turn settles with it: done where the
        // turn ran to its end in the new harness, failed otherwise.
        let ended = turn.clone().or(current.clone());
        // Stopped by a member, however its end came to be told (its node's
        // own word of it, its node gone), with its message still queued: its
        // node's answer for the start is late, or never comes. The message
        // is over with its turn, never left waiting nor run after the stop.
        if how != HowEnded::Completed && self.is_user_stopped(thread, ended.as_ref()) {
            if let Some((row, message)) = row.as_ref().and_then(|row| self.waiting_take(row).map(|message| (row, message))) {
                let turn = ended.as_ref().map(ToString::to_string);
                let began = self.transcripts.view(thread).is_some_and(|view| began_handed_turn(&view, turn.as_deref(), &message));
                Box::pin(self.drop_stopped_take(row, turn.as_deref(), &message, began)).await;
            }
        }
        self.handoff_turn_ended(thread, ended.as_ref(), how).await;
        // Before a fresh session not yet confirmed is let go of below: it
        // says whose the context held is.
        if let Some(row) = row.as_ref().filter(|row| row.turn == ended) {
            self.progress_at_end(thread, row).await;
        }
        // What was sent for the turn has nothing left to reach.
        self.orders_turn_ended(thread);
        self.turn_tags.remove(thread);
        self.turn_via.remove(thread);
        self.turn_default_reply.remove(thread);
        self.turn_input.remove(thread);
        self.handed_over.remove(thread);
        // A rotation's frame whose answer never came: the rotation is still
        // pending in the record, and the next turn is sent fresh again.
        self.fresh_sent.remove(thread);
        // How far its row was brought up to is the turn's own: the next
        // one's is told from its start.
        self.progressed.remove(thread);
        self.signed_in_again.remove(thread);
        self.signin_runs.remove(thread);
        self.cut_from.remove(thread);
        self.stop_asked.remove(thread);
        // A compaction handed for the turn is over with it: it holds
        // nothing back after. A standalone one (of no turn) goes on.
        if self.compacting.get(thread).is_some_and(|compacting| compacting.turn.is_some()) {
            self.compacting.remove(thread);
        }
        self.compacting_let_go.remove(thread);
        // Its run of turns taken up again after passing provider faults is
        // over: the next fault, in a turn to come, has a budget of its own.
        self.clear_resumed(thread);
        self.clear_resume_wait(thread);
        self.signin_held.remove(thread);
        let command = match turn.or(current) {
            Some(turn) => {
                let reason = match how {
                    HowEnded::Completed => None,
                    _ => Some(reason.filter(|why| !why.trim().is_empty()).unwrap_or_else(|| "no reason was given".into())),
                };
                Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn: Some(turn), how, reason })
            }
            // A row from before turns had ids.
            None => Command::HubTurnEnded(OnThread { thread: thread.clone() }),
        };
        // Tests only (#26999): while the file the variable names is there,
        // the record refuses a turn's end told as completed (or, where the
        // file names them, as each way it names: `interrupted`, `failed`),
        // as a record that cannot take it would. Release builds have none
        // of it.
        #[cfg(debug_assertions)]
        let refused_for_test = std::env::var_os("PILL_HUB_TEST_REFUSE_TURN_END").and_then(|path| std::fs::read_to_string(path).ok()).is_some_and(|named| {
            let how_named = serde_json::to_value(how).ok().and_then(|value| value.as_str().map(str::to_owned)).unwrap_or_default();
            if named.trim().is_empty() { how == HowEnded::Completed } else { named.split_whitespace().any(|word| word == how_named) }
        });
        #[cfg(not(debug_assertions))]
        let refused_for_test = false;
        let applied = if refused_for_test {
            Err(Rejected::Conflict { reason: "refused for a test (PILL_HUB_TEST_REFUSE_TURN_END)".into() })
        } else {
            self.record.hub(id.clone(), command).await
        };
        match applied {
            Ok(applied) => {
                self.account_ends_upto(thread, upto);
                self.chunked.preps.hops.remove(thread);
                self.started_turn.remove(thread);
                // Only now: refused, the turn still runs, and is ended again
                // for the message it had, never what heads the queue since.
                // What its stop found is kept: its start may be refused yet
                // ([`Runner::refused_as_stopped`]).
                self.prepared_takes.remove(thread);
                self.untold_seen.remove(thread);
                self.untold_logged.remove(thread);
                // Whatever ended it (its node's end, that node gone, a stop,
                // a turn that never began), no carry-on is kept for it: one
                // left would be taken for a later turn's, and what it was
                // handed told twice (HM-15b). Not for an end told before, or
                // one that ended nothing: a carry-on handed since is another
                // turn's.
                let done = !applied.replayed && matches!(applied.output, Output::Done);
                if done {
                    self.carry_on_flight.remove(thread);
                }
                // What the turn committed in a cloud sandbox is backed up,
                // off the runner's way: its provider may drop it before it
                // ever sleeps.
                if !applied.replayed {
                    if let Some(links) = &self.sandbox_links {
                        links.schedule_checkpoint_refresh(thread, "auto-checkpoint after turn");
                    }
                }
                done
            }
            // Refused, nothing is kept under the id (a refused command is
            // never stored, #26999): an end its node wrote stays untold, and
            // the stale sweep tells it again under the same id.
            Err(err) => {
                eprintln!("pill-hub: thread {thread}: the record refused its turn's end ({id}): {err}");
                false
            }
        }
    }

    /// The record has the thread's turn over (ended, cut, or told so
    /// before): every end its node shows now, up to `upto` when given, is
    /// accounted for ([`ThreadView::told_seq`]), whichever turn it was, so
    /// no reconcile ends or holds a turn that runs after it with that end,
    /// a hub restarted meanwhile included. An end of the turn that was
    /// over that still comes (a stuck or away turn's) is its writer's to
    /// account for ([`Meta::Cut`]).
    ///
    /// `upto` is the end being handled, for an end its node sent: a later
    /// end written meanwhile (a turn its node began by itself, failed at
    /// once) has its own mark still to come, and is that mark's to account
    /// for or not. One held at a limit stays unaccounted, so a restarted
    /// hub holds it again ([`Runner::hold`]).
    pub(super) fn account_ends_upto(&self, thread: &ThreadId, upto: Option<u64>) {
        let Some(view) = self.transcripts.view(thread) else { return };
        let seq = upto.map_or(view.ended_seq, |upto| view.ended_seq.min(upto));
        if seq > view.told_seq {
            self.transcripts.set(thread, Meta::Told(seq));
        }
    }

    /// Forgets the context a thread's old session had in use, keeping its
    /// window: its turn goes on in a fresh session, which says its own once
    /// it has any. Until then no progress says the old session's again, to
    /// be written over the record's cleared one ([`Runner::progress`]).
    pub(super) fn clear_cached_context(&self, thread: &ThreadId) {
        let Some(view) = self.transcripts.view(thread) else { return };
        if view.context_used.is_some() {
            self.transcripts.set(thread, Meta::Context { used: None, limit: view.context_limit });
        }
    }

    /// Marks the thread's rotation due as its turn is about to be handed for
    /// the first time, where its session is at its role's mark (`over`) or
    /// past it ([`crate::session_rotation::over_mark_due_for_dispatch`]), and
    /// takes what the record then holds into `row`, so this very turn starts
    /// the fresh session: the sweep looks only once a minute, and a thread
    /// woken in between would go on in the old one. Not in the turn it was
    /// compacted for ([`Runner::compacted_in`]): that made its room. `held`:
    /// the context in use as the hub holds it, newer than the row's unless
    /// it may be a session's already left.
    async fn rotate_over_mark(&self, thread: &ThreadId, row: &mut Thread, over: Option<u64>, workspace: Option<&Workspace>, held: Option<u64>) {
        let (Some(over), Some(workspace)) = (over, workspace) else { return };
        if row.rotation.is_pending() || self.compacted_in.get(thread).is_some_and(|turn| *turn == row.turn) {
            return;
        }
        let fresh_unconfirmed = self.fresh_sent.contains_key(thread) || self.purge_fresh.contains_key(thread);
        let used = held.filter(|_| !fresh_unconfirmed).or_else(|| row.context.as_ref().map(|context| context.used));
        if !crate::session_rotation::over_mark_due_for_dispatch(row, workspace, over, used, self.clock.now()) {
            return;
        }
        if crate::session_rotation::mark_due(&self.record, row).await {
            if let Some(marked) = self.thread(thread).await {
                row.rotation = marked.rotation;
            }
        }
    }

    /// Says to the record what `row`'s turn, about to be told over, came to
    /// since [`Runner::progress`] last looked: its last piece and its context
    /// in use, which nothing reads once it is no longer open. A turn over
    /// within one look, or whose context came last, would otherwise leave its
    /// row on the turn before's. Waited on, so it is there before the end.
    /// Nothing where the row has it already; the context is left out while a
    /// fresh session is not confirmed, as [`Runner::progress`] does. One still
    /// open that has only replied to its nudge is quiet, and its row is left
    /// as it is; over, it is quiet no more, and that reply is told.
    async fn progress_at_end(&self, thread: &ThreadId, row: &Thread) {
        let Some(turn) = row.turn.clone().filter(|_| row.state == ThreadState::Running) else { return };
        let Some(view) = self.transcripts.view(thread).filter(|view| view.last_seq >= row.last_seq && !(view.turn_open && still_quiet(view))) else { return };
        let fresh_unconfirmed = row.rotation.is_pending() || self.fresh_sent.contains_key(thread) || self.purge_fresh.contains_key(thread);
        let context = context_told(&view, fresh_unconfirmed);
        let moved = view.last_seq > row.last_seq || context.as_ref().is_some_and(|now| row.context.as_ref().map(|was| (was.used, was.limit)) != Some((now.used, now.limit)));
        if !moved {
            return;
        }
        let id = match &context {
            Some(context) => format!("progress:{thread}:{turn}:end:{}:{}:{}", view.last_seq, context.used, context.limit),
            None => format!("progress:{thread}:{turn}:end:{}", view.last_seq),
        };
        let command = Command::HubProgress(TurnProgress { thread: thread.clone(), turn, last_seq: view.last_seq, last_line: Some(view.last_line), last_at: view.last_at, context });
        if let Err(err) = self.record.hub(id, command).await {
            eprintln!("pill-hub: thread {thread}: how far its turn came was not noted as it ended: {err}");
        }
    }

    /// Brings the row of each running turn up to its last piece safely
    /// written: its last line, its time, its context in use. A context said
    /// with no new piece (`NodeFrame::Context` is none) moves it too. The
    /// commands go together, so the record writes them under one commit, and
    /// are in its queue before this returns: what is told of the same turn
    /// later, here or as it ends, is written after them.
    pub(super) async fn progress(&mut self) {
        let open = self.transcripts.open_turns();
        self.progressed.retain(|thread, _| open.contains(thread));
        let moved: Vec<(ThreadId, ThreadView)> = open
            .into_iter()
            .filter_map(|thread| self.transcripts.view(&thread).map(|view| (thread, view)))
            .filter(|(thread, view)| self.progressed.get(thread).copied().unwrap_or_default().moved_by(view))
            // A nudged turn that has only replied to its nudge is still
            // quiet: its row moves when it does something more.
            .filter(|(_, view)| !still_quiet(view))
            .collect();
        if moved.is_empty() {
            return;
        }
        let ids: Vec<ThreadId> = moved.iter().map(|(thread, _)| thread.clone()).collect();
        // Each running turn, and whether its thread waits for a fresh
        // session the record has not yet seen start (a rotation pending).
        let turns = self
            .record
            .read_fast(move |store| {
                let mut turns = HashMap::new();
                for id in ids {
                    if let Some(row) = store.find::<Thread>(id.as_str())? {
                        if row.state == ThreadState::Running {
                            if let Some(turn) = row.turn {
                                turns.insert(id, (turn, row.rotation.is_pending()));
                            }
                        }
                    }
                }
                Ok(turns)
            })
            .await
            .unwrap_or_default();
        for (thread, view) in moved {
            let Some((turn, rotation_pending)) = turns.get(&thread).cloned() else { continue };
            // While a fresh session is pending or not yet confirmed (the
            // record's rotation, or a fresh start sent and not yet answered),
            // the context the hub holds may be the old session's: said now,
            // it would be written back over the record's cleared one once
            // the rotation starts. Left out, the row keeps what it has; the
            // fresh session says its own once it has any.
            let fresh_unconfirmed = rotation_pending || self.fresh_sent.contains_key(&thread) || self.purge_fresh.contains_key(&thread);
            let context = context_told(&view, fresh_unconfirmed);
            // A context left out is not taken as told: looked at again until
            // the fresh session is confirmed. With no new piece either, there
            // is nothing to say yet.
            let was = self.progressed.get(&thread).copied().unwrap_or_default();
            if context.is_none() && view.last_seq <= was.last_seq {
                continue;
            }
            let told = context.as_ref().map(|context| (context.used, context.limit));
            let emits = was.emits + 1;
            self.progressed.insert(thread.clone(), Progressed { last_seq: view.last_seq, context: told.or(was.context), emits });
            // Named by its context too, and by how many were told before it:
            // one that moved with no new piece is another command, never the
            // last one said again, nor one before it where it moved back.
            let id = match told {
                Some((used, limit)) => format!("progress:{thread}:{turn}:{}:{used}:{limit}:{emits}", view.last_seq),
                None => format!("progress:{thread}:{turn}:{}", view.last_seq),
            };
            let on_err = format!("thread {thread}'s progress was not recorded");
            let command = Command::HubProgress(TurnProgress {
                thread,
                turn,
                last_seq: view.last_seq,
                last_line: Some(view.last_line),
                last_at: view.last_at,
                context,
            });
            self.record.hub_detached(id, command, on_err);
        }
    }

    /// A node says a turn was cut under its harness: the engine or the node
    /// went down, nobody asked. The turn is recorded as cut, and the thread
    /// takes it up again as its next turn, ahead of its queue, with one
    /// message saying so: its history holds what it did, so nothing it was
    /// told is sent again and no work is repeated. Never a turn someone
    /// stopped ([`Runner::stop_asked`]): false, and it ends as it ends.
    pub(super) async fn cut(&mut self, thread: &ThreadId, seq: u64, reason: Option<String>) -> bool {
        // Told to pick up as the hub's own words (HC-R2): nobody is asked,
        // and nobody has to say "continue".
        let carry_on = self.config.carry_on.clone();
        self.cut_as(thread, seq, reason, carry_on).await
    }

    /// [`Runner::cut`], told `carry_on` when it runs again.
    pub(super) async fn cut_as(&mut self, thread: &ThreadId, seq: u64, reason: Option<String>, carry_on: String) -> bool {
        let Some(turn) = self.thread(thread).await.filter(|row| row.state == ThreadState::Running).and_then(|row| row.turn) else {
            return false;
        };
        // A turn someone stopped is never run again, even one cut under it
        // (its node crashed, or came back without it, with the stop kept
        // for it meanwhile): it ends as it ends (B47 Review 2 R5). Nor one
        // whose stop is kept only on disk now (HC-R2): its order done, or
        // the hub restarted since.
        if self.is_user_stopped(thread, Some(&turn)) {
            return false;
        }
        // Steers kept for this turn go into the carry-on message, and so
        // does one folded in already; a kept stop is for another turn (one
        // for this turn kept it from being cut, above), with nothing left
        // to stop.
        // Where the hub's prompt ends in the carry-on: what it says of
        // withdrawn asks goes right after it.
        let prompt_len = carry_on.len();
        let mut text = carry_on;
        // The tags the cut turn was given go with it, and those of what is
        // folded in.
        let mut mentions = self.turn_tags.remove(thread).unwrap_or_default();
        // And the channel its message came in on, or what was folded in.
        let mut via = self.turn_via.remove(thread);
        // What its messages said a send with no `to` answers goes with the
        // cut turn: the carry-on says no one.
        self.turn_default_reply.remove(thread);
        let mut attachments = Vec::new();
        // Whether any of what is folded in was sent with the hub's local key
        // alone ([`Runner::on_retry`] keeps it the same), and the routine that
        // held the sender of any of it as it was sent.
        let mut local_key = false;
        let mut sender_hold = None;
        // Someone outside's words folded in already are never the hub's: they
        // wait right behind the carry-on as their own message, with who sent
        // them and where ([`Runner::on_retry`] does the same).
        let mut behind = None;
        // Whether someone else's words go into the hub's: its summary says so.
        let mut steered = false;
        // Whose words go into it: the hub's note first, then each folded in.
        let mut senders = Folded::of([&Actor::Hub]);
        // What of it was told only for its turn ([`Steered::turn_words`]).
        let mut turn_words = Vec::new();
        match self.again.remove(thread) {
            Some(folded) if matches!(folded.by, Actor::Outside { .. }) => behind = Some(folded),
            Some(folded) => {
                // An earlier run-again prompt of the hub's alone is one with
                // this one: never said twice ([`Runner::coalesces_retry_prompt`]).
                let coalesced = self.coalesces_retry_prompt(thread, &text, via.as_deref(), &folded);
                steered |= self.holds_others(thread, &folded);
                senders.join_all(&self.folded_in(thread, &folded));
                // Taken into this one: its own summary goes with it.
                turn_words.extend(self.clear_steered(thread, &folded.id).map(|noted| noted.turn_words).unwrap_or_default());
                if !coalesced {
                    text = format!("{text}\n\n{}", folded.text);
                }
                local_key |= folded.local_key;
                sender_hold = folded.sender_hold;
                merge_tags(&mut mentions, &folded.mentions);
                via = via.or(folded.via);
                attachments = folded.attachments;
            }
            None => {}
        }
        // What a line brought in, or someone outside sent, keeps who sent
        // it and where, and its files: it goes into the thread's next
        // message of its own, right after the carry-on, with all that is
        // kept after it.
        // What it was told of claims taken from it while its node was away
        // goes ahead of them, into the carry-on alone: that runs whatever it
        // says ([`Runner::on_retry`] does the same).
        let revoked = self.kept_revocations(thread, Some(turn.as_str()));
        turn_words.extend(revoked.iter().map(|told| told.text.clone()));
        let (plain, channel) = split_plain(self.kept_steers(thread));
        for steer in revoked.into_iter().chain(plain) {
            steered |= !matches!(steer.by, Actor::Hub);
            senders.join(&steer.by);
            text = format!("{text}\n\n{}", steer.text);
            local_key |= steer.channel.local_key;
            sender_hold = sender_hold.or(steer.channel.sender_hold);
            merge_tags(&mut mentions, &steer.mentions);
            // A member's files sent from the app go with his words.
            attachments.extend(steer.channel.attachments);
        }
        self.mark_steered(thread, &format!("{AGAIN}{seq}"), steered, senders);
        self.note_turn_words(thread, &format!("{AGAIN}{seq}"), turn_words);
        let message = QueuedMessage { id: format!("{AGAIN}{seq}"), text, by: Actor::Hub, at: self.clock.now(), via, via_id: None, via_from: None, via_group: None, via_event: Default::default(), attachments, mentions, via_reply_to: None, via_reply_to_text: None, via_parts: Vec::new(), from_routine: None, via_unproven: false, via_from_name: None, job_ended: Vec::new(), execution_target: None, directed_by: None, local_key, attached: Some(false), opened_file: false, coalesced_ids: Vec::new(), coalesced_from: Vec::new(), sender_hold, in_transcript: false };
        self.again.insert(thread.clone(), message);
        let reason = reason.filter(|why| !why.trim().is_empty()).unwrap_or_else(|| "its harness or its node went down under it".into());
        let reason_kept = reason.clone();
        let cut_turn = turn.clone();
        let cut = Command::HubTurnCut(TurnCut { thread: thread.clone(), turn, reason });
        match self.record.hub(format!("turn-cut:{thread}:{seq}"), cut).await {
            Ok(applied) => {
                // Asks of pill's the cut withdrew (blocking ones, so the
                // turn may start again) are said in its carry-on: the
                // history it goes on from shows them raised, never gone.
                // Said before the carry-on is kept anywhere, so it goes
                // wherever the carry-on goes; right after the hub's prompt,
                // before anyone's words folded in, so the hub's words come
                // first ([`folded_tag`]) and are told apart as the hub's
                // ([`hub_prompt_rest`]).
                if let Some(note) = self.withdrawn_asks_note(thread, &cut_turn, &applied.events).await {
                    if let Some(again) = self.again.get_mut(thread).filter(|again| again.id == format!("{AGAIN}{seq}")) {
                        let at = if again.text.is_char_boundary(prompt_len) { prompt_len } else { again.text.len() };
                        again.text.insert_str(at, &format!("\n\n{note}"));
                    }
                }
                // It waits in the queue for a resource and takes no turn
                // until it has it: the carry-on waits in its queue in the
                // record, first, for the turn the record starts then. A hub
                // that restarts meanwhile loses none of it.
                // So does one waiting for room (HC-R2): its carry-on then
                // outlives a hub restart before the room comes.
                if matches!(applied.output, Output::Queued { .. }) {
                    self.keep_room_wait_carry_on(thread, seq).await;
                }
                if let Some(folded) = &behind {
                    self.requeue(thread, format!("cut-behind:{thread}:{seq}"), folded, false, false).await;
                }
                if !channel.is_empty() {
                    self.fold(thread, channel).await;
                }
                self.cut_from.insert(thread.clone(), seq);
                self.account_ends_upto(thread, Some(seq));
                // Its carry-on, held in memory to be handed, is kept on
                // disk until its node begins it (HC-R2): a hub stopped
                // first loses none of it.
                self.hold_pickup(thread, seq, &reason_kept).await;
                true
            }
            Err(_) => {
                // Not cut: what was folded in waits as it did, and the
                // carry-on made for it says nothing of a later one that
                // reuses its id.
                self.clear_steered(thread, &format!("{AGAIN}{seq}"));
                match behind {
                    Some(folded) => self.again.insert(thread.clone(), folded),
                    None => self.again.remove(thread),
                };
                false
            }
        }
    }

    /// What a turn's carry-on says of the asks of pill's its cut withdrew
    /// (`events`, the cut's, of `thread`'s turn `turn`): each by id and
    /// title, in id order; `None` when it withdrew none. The harness's own
    /// requests are its own, never raised by the agent: not said. An ask
    /// the cut's events withdrew as a side effect elsewhere (another
    /// thread's, or another turn's) is not this turn's: not said either.
    async fn withdrawn_asks_note(&self, thread: &ThreadId, turn: &pill_proto::TurnId, events: &[Event]) -> Option<String> {
        let withdrawn = || events.iter().filter(|event| event.kind == EventKind::AskWithdrawn && event.row.kind == RowKind::Ask);
        let ids: Vec<String> = withdrawn().map(|event| event.row.id.clone()).collect();
        // Those whose item the record holds for this carry-on.
        let cut_held: BTreeSet<String> = withdrawn().filter(|event| event.detail["cut"] == true).map(|event| event.row.id.clone()).collect();
        if ids.is_empty() {
            return None;
        }
        let read = self
            .record
            .read(move |store| {
                let mut asks = Vec::new();
                for id in &ids {
                    asks.extend(store.find::<Ask>(id)?);
                }
                Ok(asks)
            })
            .await;
        let asks = match read {
            Ok(asks) => asks,
            Err(err) => {
                eprintln!("pill-hub: the asks a cut of {thread} withdrew were not read, so its carry-on does not name them: {err}");
                return None;
            }
        };
        withdrawn_asks_said(asks.into_iter().filter(|ask| ask.thread.as_ref() == Some(thread) && ask.turn.as_ref() == Some(turn)).collect(), &cut_held)
    }

    /// The words `message` is handed with: a carry-on of the hub's
    /// ([`is_hub_carry_on`]) says which of its thread's jobs are still
    /// queued or running ([`with_active_jobs`]), read as it is handed, so
    /// one that ended while the carry-on waited is never named; any other
    /// message its own words. Said in the turn's frame alone, never kept in
    /// the queue or on disk. Jobs that could not be read are left out: they
    /// never hold a recovery back.
    async fn words_handed(&self, thread: &ThreadId, message: &QueuedMessage) -> String {
        let prompts = self.carry_ons();
        if !is_hub_carry_on(message, &prompts) {
            return message.text.clone();
        }
        let of = thread.clone();
        let jobs = match self.record.read_fast(move |store| store.active_jobs_of(&of)).await {
            Ok(jobs) => jobs,
            Err(err) => {
                eprintln!("pill-hub: the jobs of {thread} still going were not read, so its carry-on does not name them: {err}");
                Vec::new()
            }
        };
        with_active_jobs(&message.text, &prompts, active_jobs_said(jobs).as_deref())
    }

    /// Notes the thread's run once more of a sign-in, run again by cutting
    /// `cut` ([`Runner::signed_in_again`]): the turn the record runs or
    /// queues it as, read now the cut is applied; or, with none yet (it
    /// waits for a resource), the record's next after `cut`.
    pub(super) async fn signed_in_again_after(&mut self, thread: &ThreadId, cut: Option<pill_proto::TurnId>) {
        let next = self.thread(thread).await.and_then(|row| row.turn);
        if let Some(again) = sign_in_again_of(next, cut) {
            self.signed_in_again.insert(thread.clone(), again);
        }
    }

    /// Why Antigravity cannot run `model` for a turn, as it is signed in now
    /// ([`validate_antigravity_model`]); `None` for any other harness, no
    /// model, or one it runs. On pill-router or its own account (or nothing
    /// set up, the environment's broker leasing one) a turn runs on an
    /// account; on an API provider, through the gateway.
    pub(super) async fn antigravity_model_refusal(&self, harness: &str, model: Option<&str>) -> Option<String> {
        if pill_proto::api::harness_id(harness) != "antigravity" {
            return None;
        }
        let model = model?.to_owned();
        let wanted = model.clone();
        let (workspace, accounts, row, models) = self
            .record
            .read_fast(move |store| Ok((store.find::<Workspace>(WORKSPACE_KEY)?, store.all::<pill_proto::Account>()?, store.find::<pill_proto::Model>(&wanted)?, store.all::<pill_proto::Model>()?)))
            .await
            // Unread, never judged against nothing: the turn's start reads
            // its sign-in next, and waits for the record if it cannot.
            .ok()?;
        let pill_router = workspace.as_ref().and_then(|w| w.pill_router.clone());
        let routing = workspace.map(|w| w.routing).unwrap_or_default();
        let auth = match pill_proto::api::harness_auth(harness, &routing, &accounts) {
            pill_proto::api::EffectiveAuth::Api { .. } => wire::TurnAuth::Api,
            pill_proto::api::EffectiveAuth::Account { .. } | pill_proto::api::EffectiveAuth::PillRouter | pill_proto::api::EffectiveAuth::NotSetUp => wire::TurnAuth::Account { grant: None },
        };
        validate_antigravity_model(harness, Some(&model), &auth, &routing, &accounts, row.as_ref(), &models, pill_router.as_ref()).err()
    }

    /// What a lease for `harness`'s turn is asked with: the routing, the
    /// accounts, and the harness's own name for `model` on its account.
    /// A record that cannot be read gives its error, never empty routing
    /// and accounts: read as nothing, Antigravity would look to be on the
    /// environment's broker, or on nothing, and its grant be taken back.
    pub(super) async fn lease_context(&self, harness: &str, model: Option<String>, effort: Option<&str>) -> Result<(pill_proto::Routing, Vec<pill_proto::Account>, Option<String>), crate::record::RecordError> {
        let wanted = model.clone();
        let (routing, accounts, row) = self
            .record
            .read_fast(move |store| {
                let row = match &wanted {
                    Some(name) => store.find::<pill_proto::Model>(name)?,
                    None => None,
                };
                Ok((store.find::<Workspace>(WORKSPACE_KEY)?.map(|w| w.routing).unwrap_or_default(), store.all::<pill_proto::Account>()?, row))
            })
            .await?;
        let on_account = pill_proto::api::harness_auth(harness, &routing, &accounts).account().and_then(|name| accounts.iter().find(|a| a.name == name));
        let named = model_named_for(model.as_deref(), effort, harness, &wire::TurnAuth::Account { grant: None }, row.as_ref(), on_account);
        Ok((routing, accounts, named))
    }

    /// Asks the grant broker for a lease for `node`, off this loop: one at a
    /// time for a node, every thread that waits on it dispatched again when
    /// it is answered ([`Msg::Leased`]).
    pub(super) fn ask_lease(&mut self, node: NodeId, thread: ThreadId, message: String, harness: String, request: crate::grant_broker::LeaseRequest) {
        self.chunked.preps.hop(&thread, Hop::LeaseAsked);
        let waiting = self.leasing.entry(node.clone()).or_default();
        let asked = !waiting.is_empty();
        match waiting.iter_mut().find(|(t, _, _)| *t == thread) {
            Some(waits) => {
                waits.1 = message;
                waits.2 = harness;
            }
            None => waiting.push((thread, message, harness)),
        }
        if asked {
            return;
        }
        let tx = self.tx.clone();
        // pill-router changed, switched off or disconnected since the lease
        // was found needed: answered as refused, so no thread waits on it.
        let Some(broker) = self.grants.broker_for(&request.source) else {
            let result = Err(crate::grants::stale_lease());
            let _ = tx.send(Msg::Leased { node, request, result });
            return;
        };
        tokio::spawn(async move {
            let result = broker.lease(&request).await;
            let _ = tx.send(Msg::Leased { node, request, result });
        });
    }

    /// Whether `thread` still runs and `message` is still the one it is to run.
    pub(super) async fn still_waits(&self, thread: &ThreadId, message: &str) -> bool {
        let Some(row) = self.thread(thread).await.filter(|row| row.state == ThreadState::Running) else { return false };
        let next = self.again.get(thread).map(|m| m.id.clone()).or_else(|| row.queued.first().map(|m| m.id.clone()));
        next.as_deref() == Some(message)
    }

    /// The grant broker answered a lease asked for `node`: the threads that
    /// waited on it are dispatched again. Where it gave none, the thread
    /// that asked waits and asks again where it is worth it, or its turn is
    /// refused; the others ask for their own.
    pub(super) async fn on_leased(&mut self, node: NodeId, request: crate::grant_broker::LeaseRequest, result: Result<crate::grant_broker::Lease, crate::grant_broker::LeaseError>) {
        use crate::grant_broker::LeaseError;
        let waiting = self.leasing.remove(&node).unwrap_or_default();
        let taken = self.grants.lease_taken(&node, &request, result, self.clock.now());
        for (at, (thread, message, harness)) in waiting.into_iter().enumerate() {
            self.chunked.preps.hop(&thread, Hop::Leased);
            match &taken {
                Ok(_) => self.dispatch(&thread, None, false).await,
                Err(_) if at > 0 => self.dispatch(&thread, None, false).await,
                Err(_) if !self.still_waits(&thread, &message).await => {
                    self.lease_held.remove(&thread);
                    self.clear_lease_wait(&thread, None).await;
                }
                Err(LeaseError::Retryable { retry_after, message: why, no_eligible, broker_transient }) => {
                    let refused = LeaseRefusal { harness: &harness, retry_after: *retry_after, why, no_eligible: *no_eligible, broker_transient: *broker_transient };
                    self.hold_lease(&thread, &message, refused).await
                }
                Err(err @ LeaseError::Permanent { .. }) => {
                    self.lease_held.remove(&thread);
                    self.lease_wait_said.remove(&thread);
                    // Every account it could lease failed this turn at a
                    // limit (the last pooled account's quota, say): not a dead
                    // end. The turn fails saying so, with the limit it hit
                    // as it said it, so a hub restarted after reads it as a
                    // limit (and its reset) and watches the thread again; and
                    // its harness's watch resumes it once an account is
                    // leased again. Every account failing on anything else
                    // (turned away, a refused token) is no limit: it fails
                    // with what the broker said, and is not watched. Nor is
                    // one its accounts do not offer the model of: it fails
                    // saying so.
                    let limit = err.message().contains(crate::grants::EVERY_ACCOUNT_FAILED).then(|| self.grants.turn_limit(thread.as_str())).flatten();
                    let why = match &limit {
                        Some(limit) => {
                            eprintln!("pill-hub: thread {thread} has no Antigravity account left to lease ({err}); every one it could lease is at a usage limit");
                            every_account_limited(&limit.reason)
                        }
                        None => self.lease_refused_why(&thread, err.to_string()),
                    };
                    let stopped = self.stop_asked_now(&thread).await;
                    let watched = limit.is_some() && self.keeps_watched_at_limit(&thread).await;
                    self.fail_turn_as(&thread, &message, &why, if watched { Refusal::Watched } else { Refusal::Told }).await;
                    // Not one a person stopped. Any other goes to the watch,
                    // kept on it or not: past its automatic resumes, that
                    // lets it go and says so.
                    if let Some(limit) = limit.filter(|_| !stopped) {
                        self.watch_stopped(&thread, 0, &limit.reason, true, Some(limit.at)).await;
                    }
                }
            }
        }
    }

    /// Whether a stop was asked for the turn `thread` runs now. Read before
    /// that turn is ended, which forgets the stop (#5178 P2-2).
    async fn stop_asked_now(&self, thread: &ThreadId) -> bool {
        self.stop_asked.contains_key(thread) && {
            let turn = self.thread(thread).await.and_then(|row| row.turn);
            stop_asked_for(self.stop_asked.get(thread), turn.as_ref())
        }
    }

    /// Why `thread`'s turn fails on a lease refused for good (`why`, as the
    /// refusal says it): where every account it could lease failed it, none
    /// at a limit, and one does not offer its model, that; else as it is.
    pub(super) fn lease_refused_why(&self, thread: &ThreadId, why: String) -> String {
        if !why.contains(crate::grants::EVERY_ACCOUNT_FAILED) || self.grants.turn_limit(thread.as_str()).is_some() {
            return why;
        }
        match self.grants.turn_unadvertised(thread.as_str()) {
            Some(reason) => {
                eprintln!("pill-hub: thread {thread} has no Antigravity account left to lease that offers its model ({why})");
                every_account_unadvertised(&reason)
            }
            None => why,
        }
    }

    /// A turn waits for a lease the broker could not give yet, and asks
    /// again after what it said to wait (else the hub's interval, or sooner
    /// at first where the broker itself did not answer), within
    /// the tries and the time any turn at a limit is given: past them, it is
    /// refused.
    /// Its screen shows it waiting meanwhile (`hub.lease_wait`): for which
    /// harness, why, how many times it was refused and when it asks again.
    pub(super) async fn hold_lease(&mut self, thread: &ThreadId, message: &str, refused: LeaseRefusal<'_>) {
        let LeaseRefusal { harness, retry_after, why, no_eligible, broker_transient } = refused;
        let now = self.clock.now();
        let before = self.lease_held.get(thread).filter(|held| held.message == message).cloned();
        let attempts = before.as_ref().map_or(0, |held| held.attempts) + 1;
        let since = before.as_ref().map_or(now, |held| held.since);
        let held_for = u64::try_from(now.saturating_sub(since)).unwrap_or(0);
        if attempts > self.config.retry_tries_most || held_for >= self.config.retry_for_most_ms {
            self.lease_held.remove(thread);
            self.lease_wait_said.remove(thread);
            let why = format!("Antigravity's account could not be leased: {why} (asked {} times over {}s)", attempts - 1, held_for / 1_000);
            // No capacity to lease is a limit like any other: watched, unless
            // a person stopped it.
            let stopped = self.stop_asked_now(thread).await;
            let watched = self.keeps_watched_at_limit(thread).await;
            self.fail_turn_as(thread, message, &why, if watched { Refusal::Watched } else { Refusal::Told }).await;
            if !stopped {
                self.watch_stopped(thread, 0, &why, true, None).await;
            }
            return;
        }
        let most = Duration::from_millis(self.config.retry_most_ms);
        let least = Duration::from_millis(self.config.retry_least_ms).min(most);
        let every = Duration::from_millis(self.config.retry_ms);
        let wait = match retry_after {
            // The broker could not answer for its accounts (out of reach,
            // failing, or holding the hub's key to its rate limit, which it
            // says with no wait), most often for a moment: asked again soon
            // at first, then less and less often, up to the hub's interval.
            // One that refused its accounts is asked at that interval from
            // the start.
            None if broker_transient => super::retry::backoff(least, every.min(most).max(least), attempts, thread.as_str()),
            after => after.unwrap_or(every),
        }
        .min(most)
        .max(least);
        let until = now + wait.as_millis() as Millis;
        self.lease_held.insert(thread.clone(), LeaseHold { message: message.to_owned(), attempts, since, until, hold: HoldFor::Record, noticed: false, behind: 0 });
        eprintln!("pill-hub: thread {thread} waits for an Antigravity lease ({why}); asking again in {}s (attempt {attempts})", wait.as_secs());
        self.later(wait, Msg::LeaseRetry { thread: thread.clone(), message: message.to_owned() });
        let shown = pill_proto::LeaseWait {
            harness: pill_proto::api::harness_id(harness),
            kind: lease_wait_kind(why, no_eligible, broker_transient),
            reason: lease_wait_reason(why),
            since,
            retry_at: Some(until),
            reset_at: retry_after.map(|d| now.saturating_add(Millis::try_from(d.as_millis()).unwrap_or(Millis::MAX))).filter(|reset| *reset > until),
            attempt: attempts,
        };
        if let Some(row) = self.thread(thread).await.filter(|row| row.state == ThreadState::Running) {
            self.lease_waiting(thread, row.turn.as_ref(), shown).await;
        }
        self.watch_held(thread).await;
    }

    /// Time to ask again for the lease `thread`'s turn waits on.
    pub(super) async fn on_lease_retry(&mut self, thread: ThreadId, message: String) {
        match self.lease_held.get_mut(&thread) {
            Some(held) if held.message == message => held.until = 0,
            _ => return,
        }
        self.dispatch(&thread, None, false).await;
    }

    /// Whether the turn `ended` is older than the one a thread's node was
    /// last handed: that one was handed for another turn of the record's.
    /// An end that names no turn, or a hand-over that names none, is taken
    /// as the handed turn's.
    pub(super) fn handed_later(&self, thread: &ThreadId, ended: Option<&str>) -> bool {
        match (self.handed.get(thread).and_then(|(_, _, _, turn)| turn.as_deref()), ended) {
            (Some(handed), Some(ended)) => handed != ended,
            _ => false,
        }
    }

    /// Whether the thread's node was handed the turn the record runs now
    /// (`running`): a hand-over noted for another turn is stale, as a cut
    /// turn's is once the record lets its carry-on in as a turn of its own,
    /// until that one is handed in turn. One that names no turn, or no turn
    /// to match, is taken as the running turn's.
    pub(super) fn handed_running(&self, thread: &ThreadId, running: Option<&str>) -> bool {
        self.handed.get(thread).is_some_and(|(_, _, _, handed)| handed_for(handed.as_deref(), running))
    }

    /// A turn ended: the next queued message, if there is one, asks for
    /// the next turn.
    pub(super) async fn after_turn(&mut self, thread: &ThreadId) {
        self.naming_turn_ended(thread);
        self.waiting.remove(thread);
        self.waits_for_room.remove(thread);
        self.sandbox_said.remove(thread);
        self.lease_wait_said.remove(thread);
        // A standalone compaction (of no turn) goes on, holding its node.
        if self.compacting.get(thread).is_some_and(|compacting| compacting.turn.is_none()) {
            self.want(thread).await;
            return;
        }
        self.busy.remove(thread);
        self.handed.remove(thread);
        self.compacting.remove(thread);
        self.compacting_let_go.remove(thread);
        // Taken out of the queue while it waited for room, let in already
        // (`queue.cancel`): what it leaves queued rests until something new
        // comes, as for one still waiting to be let in. Never for a wait for
        // a resource, cancelled as its turn went on: what is queued behind
        // that turn runs.
        if self.sweep_rested.get(thread) == Some(&true) {
            return;
        }
        self.want(thread).await;
    }

    /// The node a thread's turn runs on. A thread that lives on a node
    /// runs there and nowhere else. A new thread goes to the node named
    /// like the place the record put it at, or else to the connected node
    /// with the fewest turns in hand.
    /// A node withheld (its place is off, or it is paused) takes no thread.
    /// `flexible`: the place is one the hub made for a machine and nothing
    /// keeps the thread there, so with that machine away it runs at the
    /// least busy connected one of `fallback` (the places its project, its
    /// role and its reach allow), whose place is answered beside the node;
    /// with none of those connected, it waits.
    /// A machine that does not reach its work (`machines`) never runs it,
    /// however it is come to: the one it lives on (its project sealed
    /// since), its place's, one named like its place, or any connected one.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn node_for(&self, view: &ThreadView, place: Option<&str>, place_node: Option<&NodeId>, flexible: bool, fallback: &[(PlaceId, NodeId)], withheld: &[NodeId], machines: &MachineReach) -> Option<(NodeId, Option<PlaceId>)> {
        self.node_among(view, place, place_node, flexible, fallback, withheld, &|node| machines.reaches(node))
    }

    /// Why [`Runner::node_for`] found no machine, when reach alone kept
    /// it from one: a connected machine it would have sent the turn to
    /// (not withheld nor revoked) does not reach its work. The machine the
    /// thread is bound to (the one it lives on, its place's, one named like
    /// its place) by name; any other (a flexible place's fallback, or any
    /// connected machine) by none. `None` when it would wait whatever
    /// reach said: nothing connected, all withheld, or a flexible place's
    /// machine away with none of its fallback places connected (those
    /// places are what it may run at; a connected machine at none of them
    /// is no machine it would ever be sent to).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn unreached_why(&self, view: &ThreadView, place: Option<&str>, place_node: Option<&NodeId>, flexible: bool, fallback: &[(PlaceId, NodeId)], withheld: &[NodeId], machines: &MachineReach) -> Option<String> {
        const NONE_REACHES: &str = "no connected machine reaches its work";
        let paired = self.keys.nodes();
        let (node, moved) = self.node_among(view, place, place_node, flexible, fallback, withheld, &|_| true)?;
        if machines.reaches(&node) {
            return None;
        }
        // Bound to it by living there, its place or its place's name,
        // rather than any (or a fallback place's) connected machine.
        let named = place.is_some_and(|place| paired.iter().any(|n| !n.revoked && n.name == place && n.id == node));
        let bound = moved.is_none() && (view.node.as_ref() == Some(&node) || place_node == Some(&node) || named);
        match bound {
            true => {
                let name = paired.into_iter().find(|n| n.id == node).map(|n| n.name).unwrap_or_else(|| node.to_string());
                Some(format!("{name} does not reach its work"))
            }
            false => Some(NONE_REACHES.into()),
        }
    }

    /// Why [`Runner::node_for`] found no machine, when remote commands
    /// turned off alone kept it from one: a connected machine that would run
    /// the turn but takes no work from other places, and the thread runs by
    /// the word of one elsewhere ([`crate::targets::exec_withheld`]). Without
    /// it, a turn left waiting for a paused machine that does take such work
    /// says nothing of the running one that does not. Named as
    /// [`Runner::unreached_why`] names one: only the machine it is bound to.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn takes_none_why(&self, view: &ThreadView, place: Option<&str>, place_node: Option<&NodeId>, flexible: bool, fallback: &[(PlaceId, NodeId)], withheld: &[NodeId], machines: &MachineReach) -> Option<String> {
        let off_places = withheld_nodes(&machines.places);
        // Held back by that alone: neither paused, off, nor at a place off.
        let by_that = |id: &NodeId| !off_places.contains(id) && machines.nodes.iter().any(|n| &n.id == id && n.state.takes_work() && !n.remote_commands);
        let others: Vec<NodeId> = withheld.iter().filter(|id| !by_that(id)).cloned().collect();
        if others.len() == withheld.len() {
            return None;
        }
        let (node, moved) = self.node_among(view, place, place_node, flexible, fallback, &others, &|node| machines.reaches(node))?;
        let row = machines.nodes.iter().find(|n| n.id == node)?;
        let bound = moved.is_none() && (place_node == Some(&node) || (place_node.is_none() && place == Some(row.name.as_str())));
        Some(match bound {
            true => format!("{} takes no work from other places (its remote commands are off)", row.name),
            false => "no connected machine it may run on takes work from other places (their remote commands are off)".into(),
        })
    }

    /// [`Runner::node_for`], with which machines reach the work (`reaches`)
    /// given.
    #[allow(clippy::too_many_arguments)]
    fn node_among(&self, view: &ThreadView, place: Option<&str>, place_node: Option<&NodeId>, flexible: bool, fallback: &[(PlaceId, NodeId)], withheld: &[NodeId], reaches: &dyn Fn(&NodeId) -> bool) -> Option<(NodeId, Option<PlaceId>)> {
        let paired = self.keys.nodes();
        let jobs = |node: &NodeId| withheld.contains(node) || !reaches(node);
        if let Some(node) = &view.node {
            return (self.outbox.connected(node) && !jobs(node)).then(|| (node.clone(), None));
        }
        // A place that names its node runs its threads there and nowhere
        // else, unless it is a machine's own place the thread is not kept
        // to: then, with that machine away, the least busy connected place
        // it may run at, or none.
        if let Some(node) = place_node {
            if self.outbox.connected(node) && !jobs(node) {
                return Some((node.clone(), None));
            }
            if !flexible {
                return None;
            }
            return fallback
                .iter()
                .filter(|(_, node)| self.outbox.connected(node) && !jobs(node) && paired.iter().any(|known| &known.id == node && !known.revoked))
                .min_by_key(|(place, node)| (self.busy.values().filter(|holder| *holder == node).count(), place.clone()))
                .map(|(place, node)| (node.clone(), Some(place.clone())));
        }
        // Only a place that names no node is matched to one by its name.
        if let Some(place) = place {
            if let Some(named) = paired.iter().find(|node| !node.revoked && node.name == place) {
                return (self.outbox.connected(&named.id) && !jobs(&named.id)).then(|| (named.id.clone(), None));
            }
        }
        self.outbox
            .nodes()
            .into_iter()
            .filter(|node| paired.iter().any(|known| &known.id == node && !known.revoked) && !jobs(node))
            .min_by_key(|node| (self.busy.values().filter(|holder| *holder == node).count(), node.clone()))
            .map(|node| (node, None))
    }

    /// The hub's skills a turn of `row` sent to `node` is given
    /// ([`crate::hub_skills::resolve`]), where it runs: in its cloud
    /// sandbox, in an Isolated VM on `node`, or on `node`. Only for a node
    /// or link that takes them; noted for it as what it may read
    /// ([`crate::hub_skills::SkillGrants`]). A record that cannot be read
    /// gives none.
    pub(super) async fn turn_skills(&self, row: &Thread, node: &NodeId, in_sandbox: bool, provider: Option<pill_proto::SandboxProviderId>, vm: bool) -> Vec<pill_proto::ResolvedSkill> {
        if !self.skill_grants.speaks(node) {
            return Vec::new();
        }
        let provider = provider.filter(|_| in_sandbox);
        let runtime = crate::hub_skills::turn_runtime(node, in_sandbox, provider, vm);
        let (at, on) = (row.clone(), runtime.clone());
        let skills = match self.record.read_fast(move |store| crate::hub_skills::resolve(store, &at, on.as_ref())).await {
            Ok(skills) => skills,
            Err(err) => {
                eprintln!("pill-hub: the skills for a turn of {} could not be read, so it is given none: {err}", row.id);
                Vec::new()
            }
        };
        self.skill_grants.give(node, &row.id, runtime.as_ref(), &skills);
        skills
    }

    /// The hub's MCP servers a turn of `row` sent to `node` may use
    /// ([`crate::mcp_proxy::resolve`]), where it runs, as [`Self::turn_skills`]
    /// works its skills out: only for a node or link that takes them, each
    /// `local` where the turn runs on the server's own host (never in a
    /// sandbox or a VM). Noted for it, so the hub passes on its calls to
    /// those alone ([`crate::mcp_proxy::McpHub::give`]). `judged`: how the
    /// thread's turns stood as this one was judged to be sent
    /// ([`Runner::dispatch_due`]), which its node may have begun, and ended,
    /// since. `frame`: the id its start goes under, whose node's answer has
    /// what it was given in place held to the record once more
    /// ([`crate::mcp_proxy::McpHub::start_taken`]). A record that cannot be
    /// read gives none.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn turn_mcp_servers(&self, row: &Thread, judged: Judged, frame: &str, node: &NodeId, in_sandbox: bool, provider: Option<pill_proto::SandboxProviderId>, vm: bool) -> Vec<pill_proto::ResolvedMcpServer> {
        if !self.mcp_hub.speaks(node) {
            self.mcp_hub.give_start(node, &row.id, row.turn.as_ref().map(|turn| (turn, judged)), None, &[], Some((frame, self.mcp_hub.starting())));
            return Vec::new();
        }
        let provider = provider.filter(|_| in_sandbox);
        let runtime = crate::hub_skills::turn_runtime(node, in_sandbox, provider, vm);
        let in_place = !in_sandbox && !vm;
        // Integrations' MCP servers too (Bridge 1, `crate::mcp_proxy::Bridge`).
        let before = self.mcp_hub.starting();
        let (servers, starting) = match self.mcp_hub.resolve_start(row, runtime.as_ref(), node, in_place).await {
            Ok(resolved) => resolved,
            Err(err) => {
                eprintln!("pill-hub: the MCP servers for a turn of {} could not be read, so it is given none: {err}", row.id);
                (Vec::new(), before)
            }
        };
        #[cfg(test)]
        self.outbox.paused("mcp:giving").await;
        // With the turn it is for: its harness may reach them before the
        // turn's start is written (its first `initialize`).
        self.mcp_hub.give_start(node, &row.id, row.turn.as_ref().map(|turn| (turn, judged)), runtime.as_ref(), &servers, Some((frame, starting)));
        #[cfg(test)]
        self.outbox.paused("mcp:given").await;
        servers
    }

    /// The record says a thread's turn has started: send it to its node.
    /// `fresh` when the record has only now started it; otherwise the hub
    /// is looking again at a turn it may have sent before.
    ///
    /// Only what says whether there is anything to send is looked at here
    /// ([`Runner::dispatch_due`]: its row, by key). What the turn needs
    /// from the record ([`ready_bounded`], its project's or the owner's
    /// pulse) is read off this loop ([`Runner::prepare_dispatch`]), and the
    /// turn placed and handed once it is back, looked at again as the
    /// record is then ([`Runner::on_prepared`]). So nothing of the turn is
    /// sent when this returns.
    ///
    /// One asked for while its thread's turn is being prepared already (a
    /// lease or a sandbox come, a reconcile, a retry) reads nothing and
    /// starts nothing: the one under way answers for both.
    pub(super) async fn dispatch(&mut self, thread: &ThreadId, runs: Option<Runs>, fresh: bool) {
        // Taken by whatever looks first, never brought by the look its rest
        // ends in: that one may come once another handed the turn, and
        // would then end it as one the record started with nothing to run.
        let fresh = self.chunked.preps.rested_fresh.remove(thread) || fresh;
        if self.chunked.preps.join(thread, runs.as_ref(), fresh) {
            return;
        }
        // A rewind holds the thread: the turn is sent once it lets go,
        // unless the rewind was taken (which stops it).
        if crate::rewinds::holds(thread) {
            crate::rewinds::defer(thread, fresh);
            return;
        }
        let began = std::time::Instant::now();
        let ask = PrepAsk { runs, fresh, ..PrepAsk::default() };
        match Box::pin(self.dispatch_due(thread, fresh, None)).await {
            Look::Due(due) => self.prepare_dispatch(thread, *due, ask),
            Look::Waits => {}
            Look::Nothing => self.let_go_of_prep(thread).await,
            Look::Unread(why) => {
                let _ = self.look_again(thread, None, false, ask, &why);
            }
        }
        // One thread's dispatch that held the loop past `SLOW_DISPATCH_MS`
        // is said, with the thread and how long: whatever else waited, it
        // waited on this.
        if let Some(line) = slow_step("dispatch step", thread, began.elapsed()) {
            eprintln!("{line}");
        }
    }

    /// A rewind let go of the thread: a turn whose sending it put off is
    /// sent now, unless the record took the rewind; and whatever waits is
    /// asked for.
    ///
    /// One taken with a stop kept to go behind a start sent again
    /// ([`Runner::keep_for_waiting`]) sends that start no more: the stop is
    /// told now, to the node that may have the turn from before.
    pub(super) async fn on_rewind_ended(&mut self, thread: ThreadId, applied: bool) {
        if !applied {
            if let Some(fresh) = crate::rewinds::take_deferred(&thread) {
                self.dispatch(&thread, None, fresh).await;
            }
        } else if self.chunked.preps.waits_resent(&thread) {
            self.let_go_of_prep(&thread).await;
        }
        self.want(&thread).await;
    }

    /// Whether `thread`'s turn is to be sent now, judged from its row alone
    /// and what the hub holds of it: before anything more is read for it,
    /// and again once that is back. [`Look::Nothing`] where there is nothing
    /// to send: it runs no turn, has a turn open on its node, or its
    /// message is with its node already, unanswered.
    ///
    /// `prepared`: what the turn was prepared for, when it was: a message
    /// gone since (cancelled) with nothing of the turn handed leaves it
    /// nothing to run, and it ends, as one the record starts with no
    /// message does.
    async fn dispatch_due(&mut self, thread: &ThreadId, fresh: bool, prepared: Option<&PrepKey>) -> Look {
        let id = thread.clone();
        let read = self.record.read_fast(move |store| store.find::<Thread>(id.as_str())).await;
        #[cfg(test)]
        let read = if prep_gate::fails(thread) { Err(crate::record::RecordError::Store("refused for a test".into())) } else { read };
        let row = match read {
            Ok(Some(row)) => row,
            Ok(None) => return Look::Nothing,
            Err(err) => return Look::Unread(err.to_string()),
        };
        if row.state != ThreadState::Running {
            return Look::Nothing;
        }
        // Run again after a passing provider fault, and its spread wait
        // not over: handed over when it is (`Msg::ResumeDue`).
        if self.resume_after.get(thread).is_some_and(|due| *due > tokio::time::Instant::now()) {
            return Look::Waits;
        }
        // Its wait over, and handed by anything else before its own wake
        // ([`Runner::on_resume_due`]): a run again bound to an epoch is
        // checked against it here too, never let past a fence.
        if let Some(epoch) = self.resume_epochs.get(thread).cloned() {
            if self.resume_fenced(&row, &epoch.claims).await {
                Box::pin(self.fence_resumed(thread)).await;
                return Look::Nothing;
            }
        }
        self.clear_resume_wait(thread);
        let mut view = self.transcripts.view(thread).unwrap_or_default();
        // Open on a server its thread left (a piece being written as it did
        // showed it so again): let go of, or nothing would ever close it. So
        // is a compaction held there, whose end is not heard either.
        if (view.turn_open || self.compacting.contains_key(thread)) && self.leave_refusing_server(thread).await {
            view = self.transcripts.view(thread).unwrap_or_default();
        }
        // Or open on none: its start was written as the thread left its
        // machine, and the hub stopped before it closed it.
        if open_nowhere(&row, &view) {
            self.close_left_turn(thread);
            view = self.transcripts.view(thread).unwrap_or_default();
        }
        // A turn its node began by itself before this one was handed is over
        // there, its mark still to be taken: accounted for now, or that end
        // would be this turn's once handed. This one is looked at as just
        // started, whatever it was held back by.
        let ahead = self.let_go_untold_ahead(&row, &view).await;
        if ahead {
            view.told_seq = view.ended_seq;
        }
        let fresh = fresh || ahead;
        // A turn that was cut runs again first.
        let Some(message) = self.again.get(thread).cloned().or_else(|| row.queued.first().cloned()) else {
            // Started with nothing to say to it. When the hub is looking
            // again, the message has been handed over and the node is about
            // to show the turn. When the record has only now started it,
            // there is nothing to run. Nor is there for one that waits for
            // somewhere to run, its message cancelled meanwhile: nothing of
            // it is on a node, and it would hold its room for good.
            let gone = (prepared.is_some_and(|key| key.turn == row.turn) || self.waiting.contains_key(thread)) && !sent_for_turn(&view.sent, row.turn.as_ref());
            if (fresh || gone) && !view.turn_open {
                self.end_turn(thread, format!("turn-ended:{thread}:empty:{}", self.record.revision()), HowEnded::Completed, None).await;
            }
            return Look::Nothing;
        };
        // Started by the record itself as it let the thread in from its
        // queue (its place cancelled, room or a resource come), on words
        // held until someone acts (a durable hold, [`Runner::kept_hold`]:
        // a fenced pickup's, a stop's): nothing is handed. The turn ends at
        // once, the words left held in its queue (R2-P2-1 a), and what it
        // was let in with is given back; its end asks for no other, the
        // hold holding `want` back. A refusal alone (a pickup parked for
        // its node, one with no node there) is no hold: its turn goes on to
        // wait for a node as any does, keeping what it holds (R2c-1).
        if fresh && !view.turn_open && !self.again.contains_key(thread) && Box::pin(self.kept_hold(thread, &row)).await {
            let turn = row.turn.as_ref().map(ToString::to_string).unwrap_or_default();
            eprintln!("pill-hub: thread {thread}'s turn started on words held until someone acts; nothing is handed");
            // A resource it was let in with is given back: no turn uses it.
            Box::pin(self.let_go_of_resources(thread, false)).await;
            self.end_turn(thread, format!("turn-ended:{thread}:{turn}:held"), HowEnded::Interrupted, Some("its words wait for someone to act on the thread".into())).await;
            return Look::Nothing;
        }
        // Handed to the node before, for this turn, and the hub never heard
        // that it was taken: the same frame again, which the node does once.
        let handed = {
            let (sent_turn, sent) = sent_parts(&view.sent);
            sent == message.id && (sent_turn.is_none() || sent_turn.map(str::to_owned) == row.turn.as_ref().map(|turn| turn.to_string()))
        };
        // A turn is running in it: this message, if it is not that turn's,
        // waits for the turn to end; and if it is, its node has it and runs
        // it already. Never handed again (nor leased again) while it runs: a
        // second lease for the same message would be what its failure is
        // blamed on, though its process runs on the first. A turn whose end
        // the node never says is closed by the node's own watch, and then
        // this message goes as any other.
        if view.turn_open {
            // What runs there may be a standalone compaction of it (idle,
            // before its cache expired): this turn is its now, and its
            // message waits behind it ([`compaction`]).
            self.attach_standalone_compaction(thread, &row, &message.id);
            return Look::Nothing;
        }
        // Its node took this turn's own message, or was seen to begin the
        // turn (one it began by itself was handed nothing: `sent` still
        // names an earlier turn's), and wrote the turn's end, and the record
        // is still to be told of it (its mark waits behind what the loop
        // takes now, or for its probe): this is another message, the next
        // turn's. Handed for the turn that is over, it would run in one the
        // record does not hold running, a steer or a stop for it refused.
        // That end, told by its mark or found by the stale sweep, asks for
        // its turn. The same message handed again is this turn's own, and a
        // compaction's end is the hub's own: neither waits here.
        let running = row.turn.as_ref().map(ToString::to_string);
        let compacted = sent_parts(&view.sent).1.starts_with(COMPACT_MESSAGE);
        let own_taken = taken_for(&view.sent, running.as_deref(), Some(&message.id)).is_some();
        let begun = !handed && self.started_turn.get(thread).is_some_and(|(turn, at, _)| Some(turn) == row.turn.as_ref() && view.ended_seq > *at);
        if (own_taken || begun) && !compacted && self.untold_end(&row, &view) {
            return Look::Nothing;
        }
        // The hub's carry-on parked in its queue for its node or sandbox
        // (HC-R2), let out by anything but its node's return (someone's new
        // message lifting its refusal, the routing changing, room or a
        // resource coming) with somewhere to run it: checked by the claims
        // kept with it as it parked, never handed past its fence (Review 2b
        // Minor 4). Fenced ([`Runner::fence_parked`]), its turn ends, saying
        // why. A pure carry-on leaves its queue for good, and what waits
        // behind it (the message that let it out) runs after, as any does.
        // One with someone else's words folded in (a peer's steer) loses
        // only the hub's prompt: those words stay at the head, held until
        // someone acts ([`Runner::kept_hold`]), and a message queued before
        // that hold was written waits behind them. A person's words waiting
        // bypass the fence, as ever ([`pickup_fenced`]).
        if !handed && !self.again.contains_key(thread) {
            let parked = view.pending_recovery.as_deref().filter(|pending| pending.parked && !pending.unstarted && pending.queued.as_deref() == Some(message.id.as_str())).cloned();
            if let Some(parked) = parked {
                if Box::pin(self.pickup_fenced_now(&row, &parked)).await {
                    Box::pin(self.fence_parked(thread, &row)).await;
                    return Look::Nothing;
                }
            }
        }
        // A standalone compaction of it (idle, before its cache expired)
        // still handed: this turn is its now, and its message waits behind
        // it ([`compaction`]). Only here, past every early end above (a
        // durable hold, a fence), so a turn ended at once never takes a
        // compaction with it.
        self.attach_standalone_compaction(thread, &row, &message.id);
        // Its context being compacted first by a turn of the hub's own: the
        // message waits for that turn's end ([`compaction`]).
        if self.compaction_holds(thread, row.turn.as_ref()) {
            return Look::Nothing;
        }
        // Sent on the connection its node has now, for this very turn, and
        // not yet answered: never prepared, nor sent, a second time. What an
        // earlier connection was sent may never have arrived.
        let turn = row.turn.as_ref().map(ToString::to_string);
        if self.handed.get(thread).is_some_and(|(to, on, sent, of)| *sent == message.id && *of == turn && self.outbox.connection(to) == Some(*on)) {
            return Look::Nothing;
        }
        Look::Due(Box::new(Due { row, view, message, handed }))
    }

    /// Reads what `thread`'s turn needs of the record off this loop, a few
    /// turns at once ([`prepared_at_once`]), and has the loop hand it once
    /// it is read ([`Runner::on_prepared`]): however long that takes, the
    /// loop takes everything else meanwhile.
    ///
    /// The turn's context and opening ([`ready_bounded`]) is read on the
    /// short-read readers, so it never waits behind the long reads that
    /// can hold every reader of the shared queue (`record_rows`, a broad
    /// `since`): every row it reads is one by key, its own project's by
    /// their index (its wiki's index among them), or a small config table.
    /// Only a thread whose turn reads every contact ([`reads_contacts`]: a
    /// contact's conversation) is read again on the shared queue; the
    /// owner's assistant and his line find his contact by its index. Its
    /// optional context ([`read_context`]) is on the shared queue too, and
    /// left out where it takes too long. The reads
    /// [`Runner::dispatch_prepared`] makes after it are bounded
    /// (`allowed_threads_of`, `turn_channel` and its facts but for a
    /// contact's message, `active_duplicate_block`, the tool list), but for
    /// a group's `group_note`.
    ///
    /// A turn that is to run in a cloud sandbox of its own has it made or
    /// woken as soon as that is known, ahead of its optional context: what
    /// is read for it is read as its sandbox starts. One that waited for
    /// that sandbox, or for a lease there, is handed what was prepared for
    /// it before ([`KeptPrep`]), only what waits in its queue read again.
    fn prepare_dispatch(&mut self, thread: &ThreadId, due: Due, mut ask: PrepAsk) {
        ask.reask = false;
        let carried = ask.carried.take();
        let key = PrepKey::of(&due);
        let kept = self.chunked.preps.ahead.remove(thread).filter(|kept| kept.key == key && ask.runs.is_none() && kept.prepared.read_at.elapsed() < KEPT_PREP_MOST);
        let now = self.clock.now();
        let offered = offered_by(&self.tools, thread);
        let default_harness = self.config.harness.clone();
        let plugins = self.tools.agents_catalog();
        let (record, transcripts, id, runs) = (self.record.clone(), self.transcripts.clone(), thread.clone(), ask.runs.clone());
        // Foreseen, not known until it is placed: a turn that turns out
        // otherwise reads its context again then.
        let fresh = due.view.opening.is_empty() || due.row.rotation.is_pending() || due.view.owes_carryover() || self.transcripts.session_purge_owed(thread);
        let context = ContextAsk { fresh, last: self.project_pulse_sent.get(thread).cloned(), last_cross: self.cross_pulse_sent.get(thread).copied(), at: now, asked: relevance_query(&due.message) };

        let turn = due.row.turn.as_ref().map(ToString::to_string);
        // What the turn takes, however long it waits to be sent.
        if let Some(turn) = &turn {
            self.prepared_takes.insert(thread.clone(), PreparedTake { turn: turn.clone(), message: due.message.id.clone() });
        }
        let preps = &mut self.chunked.preps;
        if preps.hops.get(thread).is_none_or(|hops| hops.turn != turn) {
            preps.turn_started(thread, turn.as_deref(), 0);
        }
        if let Some(hops) = preps.hops.get_mut(thread) {
            match kept {
                Some(_) => hops.reused += 1,
                None => hops.preps += 1,
            }
            if let Some(from) = hops.boot_from {
                hops.boot_ms = Some(from.elapsed().as_millis() as u64);
            }
        }
        preps.generation += 1;
        let generation = preps.generation;
        let (room, shared_room, pulse_room) = (preps.room.clone(), preps.shared_room.clone(), preps.pulse_room.clone());
        let mut told = PrepTold { tx: preps.tx.clone(), done: Some((thread.clone(), generation)) };
        if let Some(KeptPrep { mut prepared, .. }) = kept {
            let task = tokio::spawn(async move {
                // Nothing it was prepared from says so as a helper of its own
                // comes to wait, or no longer does. Left as it was where that
                // cannot be read, as it is left out of one read anew.
                let helpers = record.read_fast(move |store| store.queued_helpers(&id));
                if let (Some(ready), Ok(Ok(helpers))) = (&mut prepared.ready, tokio::time::timeout(TURN_CONTEXT_RUN_BUDGET, helpers).await) {
                    ready.queued_helpers = helpers;
                }
                told.tell(Got::Read(Box::new(prepared)));
            })
            .abort_handle();
            self.put_in_flight(thread, Prep { key: Some(key), ask, generation, joined: false, resent: due.handed, task });
            return;
        }
        let (links, outbox, lives_on) = (self.sandbox_links.clone(), self.outbox.clone(), due.view.node.clone());
        let read = async move {
            let Ok(room) = room.acquire_owned().await else { return Err("the hub is stopping".to_owned()) };
            let reads = async {
                let mut read_at = std::time::Instant::now();
                let (fast_id, fast_runs, fast_offered, fast_harness, fast_plugins) = (id.clone(), runs.clone(), offered.clone(), default_harness.clone(), plugins.clone());
                let read = record
                    .read_fast(move |store| {
                        // Its room is its reader's: given back once the read
                        // is over, though nobody waits for it any more.
                        let _room = room;
                        let read = (prep_access(store, &fast_id)?, turn_basis(store, &fast_id)?, ready_bounded(store, &fast_id, fast_runs, now, &fast_offered, fast_harness.as_deref(), &fast_plugins)?);
                        #[cfg(test)]
                        prep_gate::pass(&fast_id);
                        Ok(read)
                    })
                    .await
                    .map_err(|err| err.to_string())?;
                let (access, basis, ready) = match read {
                    (access, basis, BoundedReady::Ready(ready)) => (access, basis, Some(ready)),
                    (access, basis, BoundedReady::NoThread) => (access, basis, None),
                    (_, _, BoundedReady::NeedsShared) => {
                        let Ok(room) = shared_room.acquire_owned().await else { return Err("the hub is stopping".to_owned()) };
                        record
                            .read(move |store| {
                                let _room = room;
                                Ok((prep_access(store, &id)?, turn_basis(store, &id)?, ready(store, &id, runs, now, &offered, default_harness.as_deref(), &plugins)?.map(Box::new)))
                            })
                            .await
                            .map_err(|err| err.to_string())?
                    }
                };
                // Its sandbox starts as the rest is read. Asked for again as
                // the turn is placed, which is then the same wake, over by
                // then or not (`SandboxLinks::wake_prepared`): that one's end
                // is the turn's.
                let mut waking = None;
                if let (Some(links), Some(ready)) = (&links, &ready) {
                    if let Some(candidates) = sandbox_to_wake(links, &outbox, ready, lives_on.as_ref()) {
                        waking = Some(links.wake_early(&ready.row.id, candidates, crate::sandbox_links::opts_of(&ready.row)));
                    }
                }
                let mut context_ms = 0;
                let context = match &ready {
                    Some(ready) => match carried.filter(|carried| carried.good_for(&basis, access, ready.on_assistant, &context)) {
                        Some(carried) => {
                            read_at = carried.read_at;
                            Some(carried.context)
                        }
                        None => {
                            let began = std::time::Instant::now();
                            let read = read_context(record, pulse_room, transcripts, ready.row.clone(), ready.on_assistant, context).await;
                            context_ms = began.elapsed().as_millis() as u64;
                            Some(read)
                        }
                    },
                    None => None,
                };
                Ok(Prepared { basis, access, ready, context, read_at, context_ms, waking })
            };
            tokio::time::timeout(PREP_MOST, reads).await.unwrap_or_else(|_| Err(format!("the record did not answer within {}s", PREP_MOST.as_secs())))
        };
        let task = tokio::spawn(async move { told.tell(read.await.map_or_else(Got::Failed, |got| Got::Read(Box::new(got)))) }).abort_handle();
        self.put_in_flight(thread, Prep { key: Some(key), ask, generation, joined: false, resent: due.handed, task });
    }

    /// Keeps `prep` as what is under way for `thread`, with what was kept
    /// for its turn while it waited ahead of what `prep` holds. One whose
    /// turn could not be read yet is of the turn that waited, so what is
    /// held is kept for it again, never told ahead of its start.
    fn put_in_flight(&mut self, thread: &ThreadId, mut prep: Prep) {
        let preps = &mut self.chunked.preps;
        if let Some(waiting) = preps.waiting.remove(thread) {
            prep.ask.held.splice(0..0, waiting.held);
            if prep.key.is_none() {
                (prep.key, prep.resent) = (waiting.key, waiting.resent);
            }
        }
        if let Some(before) = preps.flight.insert(thread.clone(), prep) {
            before.task.abort();
        }
    }

    /// The record could not be read for `thread`'s turn (`why`): it is
    /// looked at again in a moment ([`unread_wait`]), held as being prepared
    /// meanwhile, so nothing held for it is told early, and a store failing
    /// for a moment never leaves it unsent. Past [`UNREAD_MOST`] looks what
    /// it was asked with is given back, and it is looked at afresh after a
    /// rest ([`UNREAD_REST`]), so one failing for long never does either.
    fn look_again(&mut self, thread: &ThreadId, key: Option<PrepKey>, resent: bool, mut ask: PrepAsk, why: &str) -> Result<(), Box<PrepAsk>> {
        ask.unread += 1;
        if ask.unread > UNREAD_MOST {
            eprintln!("pill-hub: thread {thread}'s turn could not be made ready {UNREAD_MOST} times ({why}); looked at again in {} s", UNREAD_REST.as_secs());
            if ask.fresh {
                self.chunked.preps.rested_fresh.insert(thread.clone());
            }
            self.later(look_wait(thread, UNREAD_REST), Msg::LookAgain { thread: thread.clone() });
            return Err(Box::new(ask));
        }
        let wait = look_wait(thread, unread_wait(ask.unread));
        eprintln!("pill-hub: thread {thread}'s turn could not be made ready ({why}); looked at again in {} ms", wait.as_millis());
        self.look_in(thread, key, resent, ask, wait);
        Ok(())
    }

    /// Has `thread`'s turn looked at again after `wait`, held as being
    /// prepared meanwhile.
    fn look_in(&mut self, thread: &ThreadId, key: Option<PrepKey>, resent: bool, ask: PrepAsk, wait: Duration) {
        let preps = &mut self.chunked.preps;
        preps.generation += 1;
        let generation = preps.generation;
        let mut told = PrepTold { tx: preps.tx.clone(), done: Some((thread.clone(), generation)) };
        let task = tokio::spawn(async move {
            tokio::time::sleep(wait).await;
            told.tell(Got::LookAgain);
        })
        .abort_handle();
        self.put_in_flight(thread, Prep { key, ask, generation, joined: false, resent, task });
    }

    /// What a thread's turn needs was read ([`Runner::prepare_dispatch`]):
    /// it is handed, if it is still to be; and what came for it meanwhile
    /// is told, behind it: kept while it still waits to be sent.
    pub(super) async fn on_prepared(&mut self, done: PrepDone) {
        let PrepDone { thread, generation, got } = done;
        let Some(prep) = self.chunked.preps.done(&thread, generation) else { return };
        let began = std::time::Instant::now();
        match Box::pin(self.hand_prepared(&thread, prep, got)).await {
            After::Tell(held) => {
                // What was kept for it came before what was held.
                self.send_kept_behind_start(&thread).await;
                self.tell_held(&thread, held).await;
            }
            After::Stopped(held) => Box::pin(self.tell_stopped(&thread, held)).await,
            After::Keep(waiting) => Box::pin(self.keep_for_waiting(&thread, waiting)).await,
            After::Again => {}
        }
        if let Some(line) = slow_step("dispatch step", &thread, began.elapsed()) {
            eprintln!("{line}");
        }
    }

    /// Hands a turn that was prepared, judged again by the record as it is
    /// now: still running, not stopped, not on its node already, the same
    /// turn with the same message, and what it was prepared from unchanged.
    /// Otherwise nothing of it is sent, or it is prepared again. Says what
    /// becomes of what was held for it.
    async fn hand_prepared(&mut self, thread: &ThreadId, prep: Prep, got: Got) -> After {
        let Prep { key, mut ask, resent, .. } = prep;
        // A rewind took hold of the thread as it was prepared: put off as
        // one asked for now is ([`Runner::dispatch`]), what came for it kept.
        if crate::rewinds::holds(thread) {
            crate::rewinds::defer(thread, ask.fresh);
            return keep_waiting(key, resent, ask.held);
        }
        let due = match Box::pin(self.dispatch_due(thread, ask.fresh, key.as_ref())).await {
            Look::Due(due) => *due,
            Look::Nothing => return After::Tell(ask.held),
            Look::Waits => return keep_waiting(key, resent, ask.held),
            Look::Unread(why) => return self.unread(thread, key, resent, ask, &why),
        };
        let now = PrepKey::of(&due);
        // Sent before, for this very turn, and its message out of the queue
        // since: its node took it (its answer read before its first piece
        // was), and what heads the queue now is the next turn's. Watched, as
        // a message taken is, should it have left for any other reason.
        if let Some(sent) = key.as_ref().filter(|key| resent && key.turn == now.turn && key.message != now.message && !due.row.queued.iter().any(|queued| queued.id == key.message)) {
            if !self.handed_over.contains_key(thread) {
                self.watch_handed_over(thread, now.turn.as_ref().map(ToString::to_string), sent.message.clone());
            }
            return After::Tell(ask.held);
        }
        // Stopped before anything of it was sent (a stop its node was told
        // of, having no turn to stop): never sent now.
        let turn = now.turn.as_ref().map(ToString::to_string);
        if !due.handed && turn.is_some() && (self.asked_to_stop(thread, turn.as_deref()) || self.is_user_stopped(thread, now.turn.as_ref())) {
            // What it was to run, never what heads the queue since the stop
            // let go of its carry-on.
            let carry_on = self.again.get(thread).is_some_and(|again| again.id == due.message.id);
            let message = if carry_on { Some(due.message.id.clone()) } else { self.waiting_take(&due.row) };
            Box::pin(self.stop_unsent(thread, turn.as_deref(), message.as_deref())).await;
            return After::Stopped(ask.held);
        }
        // Another turn, or another message heads its queue.
        if key.as_ref() != Some(&now) {
            if key.is_some_and(|key| key.turn != now.turn) && !ask.reask {
                ask.runs = None;
            }
            (ask.again, ask.walled, ask.withheld) = (0, 0, 0);
            self.prepare_dispatch(thread, due, ask);
            return After::Again;
        }
        let got = match got {
            Got::Read(got) if !ask.reask => *got,
            // What the record said it runs on since is never passed over,
            // however often it was prepared again.
            Got::Read(_) | Got::LookAgain => {
                self.prepare_dispatch(thread, due, ask);
                return After::Again;
            }
            Got::Failed(why) => return self.unread(thread, key, resent, ask, &why),
        };
        if let Some(hops) = self.chunked.preps.hops.get_mut(thread) {
            *hops.context_ms.get_or_insert(0) += got.context_ms;
        }
        // Whose words it may be told changed since (a contact narrowed,
        // made private, read only or blocked, a project sealed): what was
        // read for it, its opening's wikis as its recall and pulse, may be
        // someone's now walled off. Never passed over, however often it was
        // prepared again: at once the first times, then after a wait that
        // grows, and past its looks after a rest.
        //
        // With it, in the same look at the record, whether what the turn was
        // prepared from changed: the walls are judged first, by themselves.
        let (access_moved, basis_moved) = self.prep_moved(thread, got.access, &got.basis).await;
        if access_moved {
            if ask.walled >= PREP_AGAIN_MOST {
                return self.unread(thread, key, resent, ask, WALLS_MOVED);
            }
            ask.walled += 1;
            self.prepare_dispatch(thread, due, ask);
            return After::Again;
        }
        if ask.again < PREP_AGAIN_MOST && basis_moved {
            ask.again += 1;
            // Its context was read from less than the turn was.
            ask.carried = match (got.context, &got.ready, context_basis(&got.basis)) {
                (Some(context), Some(ready), Some(basis)) => Some(CarriedContext { context, basis: basis.to_vec(), on_assistant: ready.on_assistant, read_at: got.read_at }),
                _ => None,
            };
            self.prepare_dispatch(thread, due, ask);
            return After::Again;
        }
        let Some(ready) = got.ready else { return After::Tell(ask.held) };
        self.chunked.preps.hop(thread, Hop::Prepared);
        let handed = due.handed;
        let given_back = Box::pin(self.dispatch_prepared(thread, due, *ready, got.context, got.access, ask.withheld < WITHHELD_MOST, got.waking)).await;
        // Handed, or not after all: what it held back of its thread's name
        // is told now either way.
        Box::pin(self.settle_naming(thread)).await;
        match given_back {
            None => {}
            // What is read next knows of that machine, so the turn is placed
            // on another, or waits. However often it was prepared again
            // before, that read is held to what changed since at least once:
            // the machine may take work again by then.
            Some(GivenBack::Withheld(due)) => {
                ask.withheld += 1;
                ask.again = ask.again.min(PREP_AGAIN_MOST - 1);
                let wait = withheld_wait(ask.withheld);
                if wait.is_zero() {
                    self.prepare_dispatch(thread, *due, ask);
                } else {
                    self.look_in(thread, key, resent, ask, wait);
                }
                return After::Again;
            }
            Some(GivenBack::Unread(why)) => return self.unread(thread, key, resent, ask, &why),
            // Its walls moved as it was placed: nothing of its turn was sent.
            // It is prepared from the record as it is now, in a moment.
            Some(GivenBack::Walled) => return self.unread(thread, Some(now), handed, ask, WALLS_MOVED),
            // An assistant thread's is read anew: what it may be told is
            // what was said anywhere until it starts.
            Some(GivenBack::Waits(prepared)) if got.access == 0 => {
                let (ready, context) = *prepared;
                let prepared = Prepared { basis: got.basis, access: got.access, ready: Some(Box::new(ready)), context, read_at: got.read_at, context_ms: 0, waking: None };
                self.chunked.preps.ahead.insert(thread.clone(), KeptPrep { key: now.clone(), prepared });
            }
            Some(GivenBack::Waits(_)) => {}
        }
        if !ask.held.is_empty() && self.still_to_start(thread, now.turn.as_ref()).await {
            return keep_waiting(Some(now), handed, ask.held);
        }
        After::Tell(ask.held)
    }

    /// [`Runner::look_again`] of a turn that was being prepared: past its
    /// looks, what was held for it is kept for when it is next sent.
    fn unread(&mut self, thread: &ThreadId, key: Option<PrepKey>, resent: bool, ask: PrepAsk, why: &str) -> After {
        match self.look_again(thread, key.clone(), resent, ask, why) {
            Ok(()) => After::Again,
            Err(ask) => keep_waiting(key, resent, ask.held),
        }
    }

    /// Whether `thread`'s turn `turn` runs in the record with nothing of it
    /// on its node's line: it was to be handed, and waits (for a lease, a
    /// node or sandbox, the gateway, its sign-in's read, a handoff's brief).
    /// Not one a compaction of the hub's own goes ahead of, which takes
    /// what comes for it its own way ([`Runner::on_order`]).
    async fn still_to_start(&self, thread: &ThreadId, turn: Option<&pill_proto::TurnId>) -> bool {
        let named = turn.map(ToString::to_string);
        let sent = self.handed.get(thread).is_some_and(|(to, on, _, of)| *of == named && self.outbox.connection(to) == Some(*on));
        if sent || self.compacting.contains_key(thread) || self.transcripts.view(thread).is_some_and(|view| view.turn_open) {
            return false;
        }
        let id = thread.clone();
        match self.record.read_fast(move |store| store.find::<Thread>(id.as_str())).await {
            Ok(row) => row.is_some_and(|row| row.state == ThreadState::Running && row.turn.as_ref() == turn),
            // Not known to be over: kept until it is, or it is sent.
            Err(_) => true,
        }
    }

    /// Keeps what came for `thread`'s turn as it was prepared while the turn
    /// waits to be sent (`waiting`), rather than have it find no turn on a
    /// node: a stop of a turn its node was sent before goes behind the
    /// start sent again, never ahead of it, and a steer goes into this turn,
    /// written down meanwhile ([`Runner::keep_on_disk`]).
    ///
    /// Not a steer of a turn with nowhere to run (no node, or a sandbox
    /// still to be made): that may last, so its words are told now, and wait
    /// in the thread's queue behind the turn's own message, where they show
    /// (B67). Nor what another thread asked or answered: the turn's start
    /// tells it what it is asked, and an answer is queued for good. Nor one
    /// of a turn whose row was never read and that its node has already:
    /// there is no start for it to go behind.
    ///
    /// A stop held for a turn never read, told now, ends that turn here: its
    /// steers go once its end is heard of ([`Runner::prep_turn_ended`]), or a
    /// look comes before that ([`Runner::tell_held`]).
    async fn keep_for_waiting(&mut self, thread: &ThreadId, waiting: Waiting) {
        let Waiting { key, resent, held } = waiting;
        let nowhere = self.waiting.contains_key(thread);
        let unread = key.is_none();
        let open = unread && self.transcripts.view(thread).is_some_and(|view| view.turn_open);
        let on_node = |event: &Event| open || (unread && self.handed_running(thread, event.detail["turn"].as_str()));
        let (keep, now): (Vec<HeldEvent>, Vec<HeldEvent>) = held.into_iter().partition(|held| match held.event.kind {
            EventKind::ThreadInterruptAsked => resent,
            EventKind::ThreadSteered => !nowhere && !on_node(&held.event),
            _ => false,
        });
        self.tell_held(thread, now).await;
        if !keep.is_empty() {
            self.chunked.preps.waiting.insert(thread.clone(), Waiting { key, resent, held: keep });
            self.keep_on_disk(thread).await;
        }
    }

    /// Writes down each steer kept for `thread`'s turn while it is prepared or
    /// waits, as one kept for a node away is: a hub that stops before the turn
    /// is sent starts again with it, though the steer was written down as
    /// taken ([`Runner::steer_taken`]). Not one only for the turn, which goes
    /// with it.
    pub(super) async fn keep_on_disk(&mut self, thread: &ThreadId) {
        let Some(held) = self.chunked.preps.held(thread) else { return };
        let steers: Vec<(usize, Event)> = held.iter().enumerate().filter(|(_, held)| held.on_disk.is_none() && held.event.kind == EventKind::ThreadSteered && !ephemeral_of(&held.event.detail)).map(|(at, held)| (at, held.event.clone())).collect();
        for (at, event) in steers {
            let (turn, order) = Box::pin(self.steer_of(thread, &event)).await;
            self.orders.keep(turn.as_deref(), &order);
            if let Some(held) = self.chunked.preps.held(thread).and_then(|held| held.get_mut(at)) {
                held.on_disk = Some(crate::orders::frame_id(&order));
            }
        }
    }

    /// The harness `thread`'s last turn was started in, as its node said
    /// ([`crate::transcripts::Transcripts::started_harness`]). The disk is
    /// read off the async threads, and not at all where no turn of it ever
    /// started, as what the hub holds in memory says: a new thread's first
    /// turn, never a fork or a thread put back, whose copy says one did.
    async fn started_in(&self, thread: &ThreadId) -> Option<String> {
        if self.transcripts.view(thread)?.started_seq == 0 {
            return None;
        }
        let (transcripts, id) = (self.transcripts.clone(), thread.clone());
        tokio::task::spawn_blocking(move || transcripts.started_harness(&id)).await.ok().flatten()
    }

    /// Whether whose words `thread`'s turn may be told is no longer what it
    /// was prepared with ([`prep_access`], [`access_held`]), and whether what
    /// it was prepared from (`basis`, [`turn_basis`]) has changed since: one
    /// look at the record for both, each judged by itself. Whose words that
    /// cannot be read is taken as changed ([`access_held`]); a basis that
    /// cannot be is not: the record judges where it is placed all the same.
    async fn prep_moved(&self, thread: &ThreadId, access: u64, basis: &[u64]) -> (bool, bool) {
        let id = thread.clone();
        let (access_now, basis_now) = self.record.read_fast(move |store| Ok((prep_access(store, &id).ok(), turn_basis(store, &id).ok()))).await.unwrap_or_default();
        (!access_held(access, access_now), basis_now.is_some_and(|now| now != basis))
    }

    /// Whether the order `frame` is among those kept for `thread`.
    fn keeps(&self, thread: &ThreadId, frame: &str) -> bool {
        self.kept.get(thread).is_some_and(|kept| kept.iter().any(|kept| crate::orders::frame_id(&kept.order) == frame))
    }

    /// Tells what was held for `thread`'s running turn as it was prepared,
    /// in the order it came.
    ///
    /// Not steers of a turn stopped and over already: a look at the thread
    /// may come between the stop, which ended the turn here, and the word of
    /// its end ([`Runner::prep_turn_ended`]), and told as any are they would
    /// run by themselves. They are held as a stopped turn's are
    /// ([`Runner::tell_stopped`]).
    async fn tell_held(&mut self, thread: &ThreadId, held: Vec<HeldEvent>) {
        let of = held.iter().filter(|held| held.event.kind == EventKind::ThreadSteered).find_map(|held| pill_proto::TurnId::parse(held.event.detail["turn"].as_str()?).ok());
        if of.is_some() && self.is_user_stopped(thread, of.as_ref()) && self.thread(thread).await.is_some_and(|row| row.turn != of) {
            Box::pin(self.tell_stopped(thread, held)).await;
            return;
        }
        for HeldEvent { event, on_disk } in held {
            Box::pin(self.told_running(thread, &event)).await;
            // Kept or sent, it stays written down as any order is. Folded or
            // dropped, it is done with, and only now: a hub that stops before
            // that starts again with it.
            if let Some(frame) = on_disk.filter(|frame| !self.keeps(thread, frame)) {
                self.orders.done(&frame);
            }
        }
    }

    /// Tells what was held for a turn of `thread` stopped before anything of
    /// it was sent. A person's or a thread's words among it are never lost,
    /// nor do they run by themselves, or the stop would not hold: queued,
    /// they are held on disk, as words a stop kept are
    /// ([`Runner::kept_hold`]), until someone acts on the thread. Where
    /// other messages waited in its queue already, those run after a stop as
    /// ever, and these with them.
    async fn tell_stopped(&mut self, thread: &ThreadId, mut held: Vec<HeldEvent>) {
        held.retain(|held| held.event.kind != EventKind::ThreadInterruptAsked);
        if held.is_empty() {
            return;
        }
        let ids = |row: Option<Thread>| row.map(|row| row.queued.into_iter().map(|queued| queued.id).collect::<Vec<_>>()).unwrap_or_default();
        let waited = !ids(self.thread(thread).await).is_empty();
        let kept = |view: Option<ThreadView>| view.and_then(|view| view.pending_recovery).filter(|pending| pending.kept);
        let before = kept(self.transcripts.view(thread)).is_some();
        // What another thread answered, queued as any answer is: its being
        // queued, told of later, would read as someone acting.
        let mut answers: Vec<String> = Vec::new();
        for HeldEvent { event, .. } in held {
            // Written down already or not, it is one order, done with as it
            // is queued.
            if event.kind == EventKind::ThreadSteered {
                // Queued as the hub puts a message back: no reason to run it.
                let (turn, order) = Box::pin(self.steer_of(thread, &event)).await;
                self.orders.keep(turn.as_deref(), &order);
                self.kept.entry(thread.clone()).or_default().push(crate::orders::KeptOrder { turn, order, sent: false, node: None });
                self.drain_kept_held(thread).await;
            } else {
                let had = ids(self.thread(thread).await);
                Box::pin(self.told_running(thread, &event)).await;
                answers.extend(ids(self.thread(thread).await).into_iter().filter(|id| !had.contains(id)));
            }
        }
        if waited && !before {
            return;
        }
        let Some(row) = self.thread(thread).await else { return };
        if matches!(row.state, ThreadState::Running | ThreadState::Queued | ThreadState::Archived) {
            return;
        }
        let Some(head) = row.queued.first() else { return };
        let mut hold = kept(self.transcripts.view(thread)).map(|pending| *pending).unwrap_or_else(|| crate::transcripts::PendingRecovery {
            turn: row.last_turn.as_ref().map(|last| last.turn.to_string()).unwrap_or_default(),
            why: "a member's stop kept these words".into(),
            kept: true,
            // The one an event is still to tell of, where one is, is known
            // for no one acting ([`Runner::someone_acted`]).
            queued: answers.first().or(Some(&head.id)).cloned(),
            by: Some(head.word().clone()),
            ..Default::default()
        });
        hold.at = self.clock.now();
        // More of them than the hold names: told apart by when they came.
        if answers.iter().any(|id| hold.queued.as_ref() != Some(id)) {
            hold.at += 1;
        }
        self.transcripts.set_durable(thread, Meta::PendingRecovery(Some(Box::new(hold)))).await;
        self.refused.insert(thread.clone(), head.id.clone());
    }

    /// Lets go of what is being prepared or kept for `thread`: its node has
    /// its turn, or the thread is put away. What was held is told now.
    pub(super) async fn let_go_of_prep(&mut self, thread: &ThreadId) {
        if let Some(gone) = self.chunked.preps.take(thread) {
            self.tell_held(thread, gone.ask.held).await;
        }
    }

    /// `turn`, which was being prepared for `thread` or waited with what was
    /// kept for it, is over: nothing of it is sent, sent before or not. A
    /// stop of it has nothing left to stop; the rest is told as what comes
    /// for a turn that is over is. One asked for again meanwhile is looked
    /// at afresh: that may have been for the thread's next turn.
    pub(super) async fn prep_turn_ended(&mut self, thread: &ThreadId, turn: Option<&str>) {
        let Some(LetGo { joined, mut ask, .. }) = self.chunked.preps.take(thread) else { return };
        let mut held = std::mem::take(&mut ask.held);
        held.retain(|held| held.event.kind != EventKind::ThreadInterruptAsked);
        let of = turn.and_then(|turn| pill_proto::TurnId::parse(turn).ok());
        if self.is_user_stopped(thread, of.as_ref()) {
            Box::pin(self.tell_stopped(thread, held)).await;
        } else {
            self.tell_held(thread, held).await;
        }
        if joined {
            Box::pin(self.dispatch(thread, ask.runs.filter(|_| ask.reask), ask.fresh)).await;
        }
    }

    /// A stop of `thread`'s turn while it was being prepared, or waited with
    /// what was kept for it ([`DispatchPreps::unsent`]): nothing of it is on
    /// a node, so it ends here.
    pub(super) async fn stop_prepared(&mut self, thread: &ThreadId) {
        let Some(LetGo { key: Some(key), ask, .. }) = self.chunked.preps.take(thread) else { return };
        if let Some(turn) = &key.turn {
            self.stop_asked.insert(thread.clone(), turn.to_string());
        }
        // What its node still runs opens nothing more, as for any stop.
        self.refuse_node_turn(thread, None);
        let turn = key.turn.as_ref().map(ToString::to_string);
        // Its own message, unless it was prepared with the edit it is stopped
        // for ([`Runner::note_stopped_take`]).
        let row = self.thread(thread).await.filter(|row| row.turn == key.turn);
        let edited_away = !key.message.starts_with(AGAIN) && row.as_ref().is_some_and(|row| waits_as_edit(row, &key.message) && self.waiting_take(row).is_none());
        self.stop_unsent(thread, turn.as_deref(), (!edited_away).then_some(key.message.as_str())).await;
        self.tell_stopped(thread, ask.held).await;
    }

    /// Ends `thread`'s turn `turn`, stopped with nothing of it sent: its
    /// message leaves the queue and stays said in the thread, as one stopped
    /// before it began on its node ([`Runner::stopped_before_it_began`]);
    /// with no `message` of its own in the queue (it was to run a carry-on,
    /// let go with the stop), the turn alone ends. What its earlier harnesses still drain stops too, as on any stop
    /// ([`Runner::send_order`]): their leases go now, and its node, where it
    /// is connected, ends their work.
    pub(super) async fn stop_unsent(&mut self, thread: &ThreadId, turn: Option<&str>, message: Option<&str>) {
        let stopped_carry_on = format!("{AGAIN}stopped");
        let message = message.unwrap_or(&stopped_carry_on);
        let sent = self.let_go_unsent(thread, turn, message).await;
        let of = turn.and_then(|turn| pill_proto::TurnId::parse(turn).ok());
        self.unsend_other(thread, of.as_ref(), message);
        Box::pin(self.stopped_before_it_began(thread, turn, message, message.starts_with(AGAIN))).await;
        // A standalone compaction its node was handed before the turn is
        // still that node's, away with it, say: known by this alone once it
        // is back, or its start would be taken for a turn of the thread's.
        if compaction::standalone_message(&sent).is_some() {
            self.transcripts.set(thread, Meta::Sent(sent));
        }
    }

    /// What a turn stopped with nothing of it sent leaves of earlier ones
    /// and of its own waits, let go of. What its node is said to hold is
    /// given back, the caller's to forget.
    async fn let_go_unsent(&mut self, thread: &ThreadId, turn: Option<&str>, message: &str) -> String {
        // Never a stop to another project's server: with nothing of the
        // turn sent, there is none of it there to end.
        let withheld = self.leave_refusing_server(thread).await;
        if !self.tokens.revoke_draining(thread).is_empty() {
            self.ask_again(thread);
        }
        self.drain_cap_refused.remove(thread);
        if let Some(node) = self.transcripts.view(thread).and_then(|view| view.runner()).filter(|node| !withheld && self.outbox.connected(node)) {
            let id = format!("interrupt:{thread}:unsent:{}", turn.unwrap_or(message));
            self.transcripts.send_after(&node, &HubFrame::Interrupt(ThreadOrder { id, thread: thread.clone() }));
        }
        // It waits for no lease, node or read any more.
        self.lease_held.remove(thread);
        self.no_longer_waits(thread);
        self.transcripts.view(thread).map(|view| view.sent).unwrap_or_default()
    }

    /// A rewind's stop of `thread`'s turn while it was being prepared, or
    /// waited with what was kept for it ([`DispatchPreps::unsent`]): it ends
    /// here, as one put off while the rewind held the thread does. Its queue
    /// stays as the rewind left it, what waits there being the rewound
    /// version's; what was held for the turn is told as its end is
    /// ([`Runner::prep_turn_ended`]).
    pub(super) async fn stop_rewound(&mut self, thread: &ThreadId, seq: u64) {
        let Some((turn, message)) = self.chunked.preps.kept(thread).map(|(key, _)| (key.turn.as_ref().map(ToString::to_string), key.message.clone())) else { return };
        let sent = self.let_go_unsent(thread, turn.as_deref(), &message).await;
        // What an earlier turn was handed is not this one's.
        if !sent.is_empty() {
            self.transcripts.set(thread, Meta::Sent(String::new()));
        }
        // A cut turn's carry-on goes with the conversation set aside.
        if self.again.get(thread).is_some_and(|carry| carry.id.starts_with(AGAIN)) {
            if let Some(gone) = self.again.remove(thread) {
                self.clear_steered(thread, &gone.id);
            }
        }
        self.drain_kept(thread).await;
        let why = "it was stopped by a rewind before it reached its machine";
        self.transcripts.set(thread, Meta::Outcome { outcome: TurnOutcome::Interrupted, error: Some(why.into()) });
        self.end_turn(thread, format!("turn-ended:{thread}:rewind-stop:{seq}"), HowEnded::Interrupted, Some(why.into())).await;
        // A standalone compaction its node was handed before the turn is
        // still that node's, away with it, say: known by this alone once it
        // is back, or its start would be taken for a turn of the thread's.
        if compaction::standalone_message(&sent).is_some() {
            self.transcripts.set(thread, Meta::Sent(sent));
        }
    }

    /// Places and hands `thread`'s turn, which is still to be sent (`due`,
    /// read a moment ago), with what was prepared for it off this loop.
    /// Given back where the machine it was placed on takes no turn as the
    /// record is now: it is to be prepared again. Not where it was given
    /// back as often as it may be (`gives_back` false): it waits then, as
    /// one with nowhere to run.
    ///
    /// `access`: whose words it might be told as it was prepared
    /// ([`prep_access`]). Where that moved as it was placed, no turn is sent,
    /// nor its opening noted, and it is given back too.
    ///
    /// `waking`: the wake of its sandbox asked for as it was prepared
    /// ([`Prepared::waking`]).
    #[allow(clippy::too_many_arguments)]
    async fn dispatch_prepared(&mut self, thread: &ThreadId, due: Due, ready: Ready, told: Option<ContextRead>, access: u64, gives_back: bool, waking: Option<u64>) -> Option<GivenBack> {
        let Due { mut row, mut view, message, handed } = due;
        let judged = Judged::of(&view);
        // Its row is the one read last, never the one it was prepared from.
        let Ready { row: _, runs, role_harness, opening, preamble, quiet_after_ms, place, ask_before, reads_only, place_node, place_flexible, fallback_places, full_places, withheld, placing, gate, machines, input, caller, share, recall_held, tools: exposed, on_assistant, queued_helpers, context: policy, no_ai_attribution } = ready;
        // What was prepared, whole again, for a turn that waits with nothing
        // of it used ([`GivenBack::Waits`]).
        macro_rules! waits_prepared {
            () => {
                Some(GivenBack::Waits(Box::new((
                    Ready { row, runs, role_harness, opening, preamble, quiet_after_ms, place, ask_before, reads_only, place_node, place_flexible, fallback_places, full_places, withheld, placing, gate, machines, input, caller, share, recall_held, tools: exposed, on_assistant, queued_helpers, context: policy, no_ai_attribution },
                    told,
                ))))
            };
        }
        // Noted on an Agent-Managed server its row no longer names and that
        // refuses its work (it moved before the hub let go of one here, or
        // as it stopped): it lives on no machine, so it is placed afresh,
        // never refused by that server's name.
        let left = row.node.is_none() && view.node.as_ref().and_then(|lives| machines.nodes.iter().find(|n| &n.id == lives)).is_some_and(|n| server_turns_away(n, &row, &machines.reaching));
        if left {
            Box::pin(self.lives_on_no_machine(thread)).await;
            view.last_host = view.prev_host();
            view.node = None;
            // Nor is a compaction let go of with it noted as handed again,
            // should the turn not be sent after all ([`GivenBack`]).
            if sent_parts(&view.sent).1.starts_with(COMPACT_MESSAGE) {
                view.sent.clear();
            }
        }
        // A target the thread, its project or the workspace names decides
        // where it runs, and whether in its node's Isolated VM. Without
        // one: where the places send it.
        let mut isolated = None;
        let mut why = None;
        // The place it runs at instead of its own, when its machine is away.
        let mut moved_to: Option<PlaceId> = None;
        // Its machine is away and the others it may run at are up, but full.
        let mut for_room = false;
        // Those others, by place: where it waits for room, should it.
        let others_up = self.places_up(fallback_places.iter().chain(&full_places), &withheld, &machines);
        // It runs in a cloud sandbox of its own, over that sandbox's link:
        // never a node, so no row names one.
        let mut in_sandbox = false;
        // The provider of that sandbox's link, read with the link itself.
        let mut sandbox_provider: Option<pill_proto::SandboxProviderId> = None;
        // How many providers its sandbox is being made at, in turn.
        let mut sandbox_wait = 0;
        // The wake that makes it ready, whose failure is this turn's.
        let mut wake = None;
        // What to tell the record of its sandbox being made ready, once the
        // placing is done: being started, woken or updated, or reached.
        let mut sandbox_note: Option<Option<pill_proto::SandboxReadying>> = None;
        // Why the record would refuse where it is placed (`hub.turn_started`,
        // `hub::placement_gate`), read with the rest of the turn.
        let mut refused: Option<String> = None;
        // That refusal lasts: where its target says it runs cannot take it
        // until where it may run changes ([`crate::targets::Unplaced`]).
        let mut lasting = false;
        let node = match &placing {
            Some(placing) => {
                let outbox = &self.outbox;
                let busy = &self.busy;
                let online = |n: &NodeId| outbox.connected(n);
                let load = |n: &NodeId| busy.values().filter(|holder| *holder == n).count();
                let network = |n: &NodeId| outbox.speaks(n).microvm_network;
                let seen = crate::targets::Seen { online: &online, withheld: &withheld, load: &load, network: &network };
                match crate::targets::place_classified(placing, view.node.as_ref(), &seen) {
                    Ok(crate::targets::Placement::Sandbox { candidates }) => {
                        // One provider is named by name; several, tried in
                        // order, are not yet one.
                        let named = match candidates.as_slice() {
                            [one] => format!("{} sandbox", one.name),
                            _ => "sandbox".to_owned(),
                        };
                        // Never a sandbox for work that may not run in
                        // one: none made, woken or reached for it.
                        if let Some(gated) = gate.refused(true) {
                            refused = Some(gated.to_owned());
                            None
                        } else {
                            match self.sandbox_links.clone() {
                                Some(links) => match links.use_live_on(thread, &candidates, &crate::sandbox_links::opts_of(&row)) {
                                    Some((link, provider)) => {
                                        in_sandbox = true;
                                        sandbox_provider = Some(provider);
                                        sandbox_note = Some(None);
                                        Some(link)
                                    }
                                    // Made, woken or reached off this loop; the
                                    // turn is sent once it is ready.
                                    None => {
                                        sandbox_note = Some(Some(links.readying(thread)));
                                        wake = Some(links.wake_prepared(thread, candidates.clone(), crate::sandbox_links::opts_of(&row), waking));
                                        why = Some(format!("its {named} is being made ready"));
                                        sandbox_wait = candidates.len();
                                        None
                                    }
                                },
                                None => {
                                    why = Some(format!("this hub runs no thread in a {named}"));
                                    None
                                }
                            }
                        }
                    }
                    // A node from before Isolated VMs would run the turn
                    // on its machine: it is never sent one.
                    Ok(crate::targets::Placement::Node(node, Some(_))) if self.outbox.link(&node).is_some_and(|(_, speaks)| !speaks.microvm) => {
                        let name = placing.nodes.iter().find(|n| n.id == node).map(|n| n.name.clone()).unwrap_or_else(|| "its node".into());
                        why = Some(no_vm_there(&name));
                        None
                    }
                    Ok(crate::targets::Placement::Node(node, iso)) => {
                        isolated = iso;
                        Some(node)
                    }
                    // Where its target says it runs cannot take it, and
                    // waiting changes nothing of that: it fails at once,
                    // saying why, its message still queued and refused
                    // until where it may run changes (its target, its
                    // role's, project's or the workspace's, a node, a
                    // place, a sandbox provider or a reach), never tried
                    // again for a model, an account or the routing
                    // (itm_01M9XBNJKDJERC7D0XDQNBXXND).
                    Err(unplaced) if unplaced.lasting => {
                        refused = Some(unplaced.reason);
                        lasting = true;
                        None
                    }
                    Err(unplaced) => {
                        why = Some(unplaced.reason);
                        None
                    }
                }
            }
            // Sealed work at no place runs on no machine: refused at once
            // (`NO_PLACE_SEALED`), as `hub.turn_started` refuses it, rather
            // than waiting for a machine that reaches it, which none does.
            // Nor does open work at no place that its role keeps to the
            // places it may use, or that places of the workspace would
            // take (`NO_PLACE_CONFINED`, `NO_PLACE_UNPLACED`): its target
            // cleared after it was let in, any connected machine is no
            // place the record would have let it in at.
            // A machine it lives on that no longer reaches its work (its
            // project sealed since, or the pool sandbox's provider removed
            // or narrowed past it) runs it no more, nor does another:
            // refused too, saying what would let it run, and lasting until
            // a reach, a place or a provider changes, so a queued line or a
            // node coming up fails nothing again. Else where the
            // places send it, waiting (saying why) when reach alone keeps
            // it from every connected machine. At no place, the gate says so
            // of the machine it lives on first: that lasts the same.
            None => match (gate.refused(false), view.node.as_ref().filter(|lives| !machines.reaches(lives))) {
                (Some(gated), lives) => {
                    refused = Some(gated.to_owned());
                    lasting = crate::targets::refusal_lasts(&gate, lives.is_some());
                    None
                }
                (None, Some(lives)) => {
                    let name = self.keys.nodes().into_iter().find(|n| &n.id == lives).map(|n| n.name).unwrap_or_else(|| lives.to_string());
                    refused = Some(machines.refusal(lives, &name));
                    lasting = true;
                    None
                }
                (None, None) => match self.node_for(&view, place.as_deref(), place_node.as_ref(), place_flexible, &fallback_places, &withheld, &machines) {
                    Some((node, to)) => {
                        moved_to = to;
                        Some(node)
                    }
                    None => {
                        for_room = view.node.is_none() && !others_up.is_empty();
                        why = match for_room {
                            true => Some(ROOM_ELSEWHERE.into()),
                            false => self
                                .unreached_why(&view, place.as_deref(), place_node.as_ref(), place_flexible, &fallback_places, &withheld, &machines)
                                .or_else(|| self.takes_none_why(&view, place.as_deref(), place_node.as_ref(), place_flexible, &fallback_places, &withheld, &machines)),
                        };
                        None
                    }
                },
            },
        };
        // Where it was placed, judged as `hub.turn_started` judges it, with
        // the target read now: a sealed turn at no place on a machine (its
        // sandbox target cleared after it was let in, so the places sent it
        // to any connected node), or one in its cloud sandbox across a
        // sealed wall, is never sent there, nor anything of it made there.
        // It fails at once, saying why, its message still queued: waiting
        // would change nothing the record does not tell it of anyway.
        if refused.is_none() && node.is_some() {
            refused = gate.refused(in_sandbox).map(str::to_owned);
            lasting |= crate::targets::refusal_lasts(&gate, false);
        }
        // One that edits its folder itself is never sent to an Isolated VM,
        // wherever the target that puts it there is set (its own, its role's,
        // its project's, the workspace's): `thread.set_target` refuses its
        // own alone. Lasting: only where it runs changing lets it run.
        if refused.is_none() && node.is_some() && never_in_vm(isolated.is_some(), &row, reads_only) {
            refused = Some(pill_proto::targets::SHARED_FOLDER_NO_VM.to_owned());
            lasting = true;
        }
        // What it was last refused for where it runs is looked at afresh.
        self.placement_refused.remove(thread);
        if let Some(why) = refused {
            self.refuse_placing(thread, &message.id, &why).await;
            if lasting && self.refused.get(thread) == Some(&message.id) {
                self.placement_refused.insert(thread.clone(), message.id.clone());
            }
            return None;
        }
        #[cfg(test)]
        self.outbox.paused("dispatch:placed").await;
        // The connection it is handed on, and what that one reads: one look,
        // for all of it. A line takes frames from before the runner hears
        // its node is up, and may be replaced as this turn is made ready, so
        // what it holds is made for this connection and sent on no other
        // ([`crate::transcripts::Transcripts::send_after_on`]); a newer
        // one's `NodeUp` has it made again, for that one. One gone since it
        // was placed is as one gone before: it waits for it to be back.
        let link = node.as_ref().and_then(|at| self.outbox.link(at));
        let mut node = node.filter(|_| link.is_some());
        if in_sandbox && link.is_none() {
            sandbox_wait = sandbox_wait.max(1);
        }
        let (connection, speaks) = link.unwrap_or_default();
        #[cfg(test)]
        self.outbox.paused("dispatch:linked").await;
        match sandbox_note {
            Some(Some(readying)) => self.sandbox_readying(thread, row.turn.as_ref(), readying).await,
            // Reached only while its link is there: one gone since waits
            // for it, as said before.
            Some(None) if link.is_none() => {}
            // Reached, or placed at no sandbox (moved to a machine while its
            // sandbox was made, say): it waits for none any more. Were that
            // left said, a turn waiting for a machine would be passed over
            // as where it may run changes ([`Runner::waiters`]).
            Some(None) | None => self.sandbox_ready(thread, row.turn.as_ref().filter(|_| row.sandbox_status.is_some())).await,
        }
        // Placed in its node's Isolated VM by an earlier look at its
        // connections: held to what this very one does, so a node back as
        // an older build meanwhile never runs the turn on its machine, nor
        // in a VM that reaches more than it may.
        if let Some(at) = &node {
            let name = || placing.as_ref().and_then(|placing| placing.nodes.iter().find(|n| n.id == *at)).map_or_else(|| "its node".to_owned(), |n| n.name.clone());
            match isolated_on(isolated.take(), &speaks, name) {
                Ok(held) => isolated = held,
                Err(said) => {
                    why = Some(said);
                    node = None;
                }
            }
        }
        // A fork (`thread.fork`) is made on a node numbered after the
        // conversation copied into it (`CreateThread::base`): a node from
        // before that would number it from 1, and what its first turn says
        // would land on what the copy holds and be lost. It waits for that
        // node to be updated.
        let is_fork = row.parent.as_ref().is_some_and(|under| under.parent_as == pill_proto::ParentAs::Fork);
        let node = match node {
            Some(at) if is_fork && !in_sandbox && !view.created && view.last_seq > 0 && !speaks.create_base => {
                let id = at.clone();
                let name = self.record.read_fast(move |store| store.find::<pill_proto::Node>(id.as_str())).await.ok().flatten().map(|n| n.name).filter(|n| !n.trim().is_empty());
                why = Some(fork_needs_update(name.as_deref()));
                None
            }
            other => other,
        };
        // The machine it was placed on, judged as the record is now: what the
        // turn was prepared from may be older than that machine's pairing,
        // or than its being paused or switched off. Before anything is asked
        // for the turn there (a lease of its account), told the record, or
        // let go of what it waits for. A cloud sandbox's link is no machine
        // of the record's. One sent on this connection already never comes
        // here ([`Runner::dispatch_due`]).
        let node = match node {
            Some(at) if !in_sandbox => {
                let (of, on) = (row.clone(), at.clone());
                match self.record.read_fast(move |store| withheld_now(store, &of, &on)).await {
                    Ok(false) => Some(at),
                    Ok(true) if gives_back => return Some(GivenBack::Withheld(Box::new(Due { row, view, message, handed }))),
                    Ok(true) => {
                        let name = self.keys.nodes().into_iter().find(|n| n.id == at).map_or_else(|| "its machine".to_owned(), |n| n.name);
                        why = Some(format!("{name} takes no work now"));
                        None
                    }
                    Err(err) => return Some(GivenBack::Unread(format!("whether its machine takes work: {err}"))),
                }
            }
            other => other,
        };
        // Whether the row says it waits for a lease this hub has not yet
        // cleared: each clear below says it is over once, never twice.
        let mut lease_row_shown = row.lease_wait.is_some();
        let Some(node) = node else {
            // Nowhere to run it for now: what it said of waiting for a lease
            // is over unless it still waits to ask again.
            if !self.lease_still_held(thread, &message.id) {
                self.clear_lease_wait(thread, row.turn.as_ref().filter(|_| lease_row_shown)).await;
            }
            // Nowhere to run it for now. It keeps its room for a set time.
            match why {
                Some(why) => self.wait_why.insert(thread.clone(), WaitWhy { why, start_failed: false, wake }),
                None => self.wait_why.remove(thread),
            };
            let for_room = for_room && self.wait_for_room(thread, &row, others_up).await;
            // It waited for room at machines that are gone now: its wait for
            // a node is from now, not from when it first found them full.
            let left = !for_room && self.waits_for_room.remove(thread);
            if left || !self.waiting.contains_key(thread) {
                let since = self.clock.now();
                self.waiting.insert(thread.clone(), since);
                // A sandbox being made or woken has longer than a node: as
                // long for each provider it may be made at in turn, up to
                // four.
                let wait = match sandbox_wait {
                    0 => self.config.no_node_ms,
                    tries => self.config.sandbox_wake_ms.max(self.config.no_node_ms).saturating_mul(tries.min(SANDBOX_TRIES_WAITED) as u64),
                };
                self.later(Duration::from_millis(wait), Msg::NoNodeCheck { thread: thread.clone(), since });
            }
            // Its sandbox is being made ready: nothing of what the turn says
            // is of which one, so it is ready to go once that is.
            if wake.is_some() {
                if let Some(hops) = self.chunked.preps.hops.get_mut(thread) {
                    hops.boot_from.get_or_insert_with(std::time::Instant::now);
                }
                return waits_prepared!();
            }
            return None;
        };
        self.no_longer_waits(thread);
        // Where this turn runs, and whether that is anywhere but where its
        // last turn was taken (Thread Mobility): another machine, a cloud
        // sandbox from a machine or back, another sandbox. Read from what
        // the hub keeps on disk, so a move is seen across a restart too.
        // The session there has none of its conversation, or an older part
        // of it: it is made there, given its tools and whole opening, and
        // its harness starts afresh with the conversation so far.
        let host = crate::transcripts::Host::of(&node, in_sandbox);
        let host_changed = view.host_changed(&host);
        // Sent on this connection already, and not yet answered. What an
        // earlier connection was sent may never have arrived.
        if self.handed.get(thread).is_some_and(|(to, on, sent, _)| *to == node && *on == connection && *sent == message.id) {
            return None;
        }
        // Its node is closing under this hub's own stop (Track C): nothing
        // is handed, nor kept as handed. What it would take (a carry-on
        // held, kept on disk) goes once it is back, or to the hub that comes
        // back. Said in the log once a closing.
        if let Some((_, said)) = self.closing_nodes.get_mut(&node) {
            if !std::mem::replace(said, true) {
                eprintln!("pill-hub: node {node} is closing under the hub's stop; nothing more is handed to it until it is back (thread {thread} waits)");
            }
            if !self.lease_still_held(thread, &message.id) {
                self.clear_lease_wait(thread, row.turn.as_ref().filter(|_| lease_row_shown)).await;
            }
            return None;
        }
        // A turn waiting to read again what it starts from waits, before
        // anything more is read for it: held for that, no more for a lease.
        if self.signin_held.get(thread).is_some_and(|held| held.message == message.id && held.until > self.clock.now()) {
            self.clear_lease_wait(thread, row.turn.as_ref().filter(|_| lease_row_shown)).await;
            return None;
        }
        // B129: a model Antigravity cannot run where it is signed in is
        // refused before anything is leased or granted for it, or any turn
        // sent: it would drop it and settle every prompt with nothing. Its
        // message stays queued, refused until something changes.
        if let Some(harness) = runs.harness.clone().or_else(|| self.config.harness.clone()) {
            if let Some(why) = self.antigravity_model_refusal(&harness, runs.model.as_deref()).await {
                self.lease_held.remove(thread);
                self.lease_wait_said.remove(thread);
                self.signin_held.remove(thread);
                self.refuse_runs(thread, &message.id, &why, RunsRefusalKind::PolicyOrRouter).await;
                return None;
            }
        }
        // Antigravity on a lease from the grant broker, where its node's
        // lease will not do for this turn: leased first, off this loop, and
        // the turn dispatched again once it is (or held, or refused). A turn
        // waiting to ask again waits.
        let leased_harness = runs.harness.clone().or_else(|| self.config.harness.clone()).filter(|h| self.grants.leases_antigravity() && pill_proto::api::harness_id(h) == "antigravity");
        if let Some(harness) = leased_harness {
            if self.lease_still_held(thread, &message.id) {
                return None;
            }
            let (routing, accounts, lease_model) = match self.lease_context(&harness, runs.model.clone(), runs.effort.as_deref()).await {
                Ok(context) => context,
                Err(err) => {
                    self.clear_lease_wait(thread, row.turn.as_ref().filter(|_| lease_row_shown)).await;
                    self.hold_signin(thread, &message.id, &format!("what its lease is asked with could not be read from the record ({err})")).await;
                    return None;
                }
            };
            let turn_key = row.turn.as_ref().map(|turn| turn.to_string());
            let turn = crate::grants::TurnOf { thread: Some(thread.as_str()), message: Some(&message.id), turn: turn_key.as_deref(), model: lease_model.as_deref(), keeps_grant: false };
            if let Some(request) = self.grants.lease_needed(&node, &harness, &routing, &accounts, &turn, self.clock.now()) {
                self.ask_lease(node, thread.clone(), message.id.clone(), harness, request);
                // On a machine it may be placed on another once it has it.
                return if in_sandbox { waits_prepared!() } else { None };
            }
        }
        // Leased, or no lease to wait for (the broker no longer leases, or
        // the thread moved to another harness): whatever its screen said of
        // waiting for one is over (and a row a restarted hub left saying
        // so, cleared). Said once: the sign-in below says nothing more.
        self.clear_lease_wait(thread, row.turn.as_ref().filter(|_| lease_row_shown)).await;
        lease_row_shown = false;
        // Where heavy jobs run from the node it runs on, and what the turn's
        // sign-in is decided from (the workspace's routing, its accounts,
        // the model's row and every model), read before the thread is held
        // busy or anything of the turn is written: a record that cannot be
        // read sends nothing, rather than an opening without the rule, and
        // never grants from nothing. Read as empty, the sign-in would take
        // the node's grant back and leave the turn without its account;
        // instead the turn is not started, and is tried again in a moment,
        // when the record answers. Both in one read of the point look-up
        // readers (a few rows by their keys, and the small tables of
        // accounts and models), so a turn's start never queues behind the
        // shared queue's long reads; each part that fails holds the turn
        // with its own words, as two reads did.
        // And, in the same read, for a thread whose harness is given no
        // `pill_cua`, where a `computer_use` ask would set computer use up
        // (`computer_use_setup_of`): only a hint, so a failure to read it
        // never holds the turn; it is left out of this turn's opening.
        let start = {
            let (of, on, wanted) = (row.clone(), node.clone(), runs.model.clone());
            let screens = self.tools.way().offers_feature(crate::sandbox_screens::FEATURE);
            self.record
                .read_fast(move |store| {
                    let heavy_jobs = match heavy_jobs_rules_of(store, &of, &on, screens) {
                        Ok(rules) => rules,
                        Err(err) => return Ok(Err(StartRead::HeavyJobs(err.to_string()))),
                    };
                    let cua_setup = computer_use_setup_of(store, &of.id, &on).map_err(|err| err.to_string());
                    Ok(signin_of(store, wanted.as_deref()).map(|signin| (heavy_jobs, cua_setup, signin)).map_err(|err| StartRead::Signin(err.to_string())))
                })
                .await
        };
        let (heavy_jobs, cua_setup, (workspace, accounts, model_row, models)) = match start {
            Ok(Ok((heavy_jobs, cua_setup, signin))) => (
                heavy_jobs,
                cua_setup.unwrap_or_else(|err| {
                    eprintln!("pill-hub: where a computer_use ask would set computer use up for {thread} could not be read; its opening says nothing of it: {err}");
                    None
                }),
                signin,
            ),
            // The record not answering at all fails where the heavy jobs'
            // read, the first of the two, did.
            Err(err) => {
                self.hold_signin(thread, &message.id, &format!("where its heavy jobs run could not be read from the record ({err})")).await;
                return None;
            }
            Ok(Err(StartRead::HeavyJobs(err))) => {
                self.hold_signin(thread, &message.id, &format!("where its heavy jobs run could not be read from the record ({err})")).await;
                return None;
            }
            Ok(Err(StartRead::Signin(err))) => {
                self.hold_signin(thread, &message.id, &format!("its sign-in could not be read from the record ({err})")).await;
                return None;
            }
        };
        // Codex Security: never an Antigravity, Google or Gemini model or
        // account, nor anything a pill-router may serve that it may not
        // (`AntigravityModelBlocked`, the owner's anti-ban rule), judged from
        // this one read of the record its sign-in is decided from, with
        // nothing awaited. Refused before the thread is held busy or anything
        // is granted. An API provider not yet asked whether it is a
        // pill-router is asked off this loop: the turn is held meanwhile and
        // read again once the answer is kept (`Msg::SigninRetry`), never
        // started unchecked.
        if let Some(harness) = runs.harness.as_deref().or(self.config.harness.as_deref()).filter(|h| pill_proto::api::is_codex_security(h)) {
            let routing = workspace.as_ref().map(|w| w.routing.clone()).unwrap_or_default();
            let pill_router = workspace.as_ref().and_then(|w| w.pill_router.clone());
            match crate::codex_security::turn_check(harness, runs.model.as_deref(), &routing, &accounts, pill_router.as_ref(), &self.keys) {
                crate::codex_security::TurnCheck::Allow => {}
                crate::codex_security::TurnCheck::Refuse(why) => {
                    self.signin_held.remove(thread);
                    self.refuse_runs(thread, &message.id, &why, RunsRefusalKind::PolicyOrRouter).await;
                    return None;
                }
                // Its provider gave no answer, which may pass: neither
                // refused nor failed, but asked again in a while.
                crate::codex_security::TurnCheck::Defer(why) => {
                    self.hold_provider_answer(thread, &message.id, &why).await;
                    return None;
                }
                crate::codex_security::TurnCheck::Probe { address, key } => {
                    let now = self.clock.now();
                    let wait = crate::codex_security::PROBE_WITHIN.as_millis() as Millis + 1_000;
                    let before = self.signin_held.get(thread).filter(|held| held.message == message.id).cloned();
                    self.signin_held.insert(thread.clone(), held_while_asked(before, &message.id, now, now + wait));
                    let (tx, waiting, about) = (self.tx.clone(), thread.clone(), message.id.clone());
                    crate::codex_security::probe_in_background(address, key, move || {
                        let _ = tx.send(Msg::SigninRetry { thread: waiting, message: about });
                    });
                    return None;
                }
            }
        }
        // A turn that signs in through Pill's gateway, while the gateway is
        // not connected to the hub (either just restarted): never started,
        // as its harness would only be refused a sign-in and fail. It waits,
        // nothing granted, taken back or sent, and goes once the gateway is
        // back. No gateway kept here: nothing to wait for.
        if self.gateway.as_ref().is_some_and(|gateway| !gateway.view().link.connected) {
            let routing = workspace.as_ref().map(|w| w.routing.clone()).unwrap_or_default();
            let pill_router = workspace.as_ref().and_then(|w| w.pill_router.as_ref());
            let on_gateway = |harness: &str| {
                let routing = pill_proto::api::routing_for_turn_of(harness, model_row.as_ref(), runs.model.as_deref(), runs.source.as_deref(), &routing, &accounts, pill_router);
                uses_gateway_auth(harness, &routing, &accounts)
            };
            if runs.harness.as_deref().or(self.config.harness.as_deref()).is_some_and(on_gateway) {
                self.hold_gateway_link(thread, &message.id).await;
                return None;
            }
        }
        // A handoff that needs a distilled brief nothing has written yet:
        // written off this loop first, its turn held meanwhile and handed
        // again once it is (or once it could not be: a recovery packet).
        // About what its opening takes of a new harness's window besides
        // the history a handoff carries: read from what the record opens it
        // with now, the same each time it is read for this turn, and only on
        // a node that takes the hub's handoffs.
        let handoff_opening_tokens = if speaks.cross_harness { crate::handoff::opening_tokens(&serde_json::to_string(&opening).unwrap_or_default()) + HANDOFF_OPENING_MARGIN } else { 0 };
        // What a handoff an earlier run of the hub left running noted is put
        // right first: the brief, and whether this turn is a handoff at all,
        // are read from it. Held a moment where what its node has still to
        // send may say otherwise.
        if let Some(harness) = runs.harness.clone().or_else(|| self.config.harness.clone()) {
            if Box::pin(self.put_back_before_dispatch(thread, &message.id, &harness)).await {
                return None;
            }
        }
        if self.handoff_brief_held(thread, &row, &message, (speaks.cross_harness, in_sandbox, share == PathShare::Hub, reads_only, host_changed), &runs, workspace.as_ref(), &accounts, &models, handoff_opening_tokens).await {
            return None;
        }
        self.signin_held.remove(thread);
        // Refused before the thread is held busy, as the refusals above.
        let Some(harness) = runs.harness.clone().or_else(|| self.config.harness.clone()) else {
            let why = no_harness_why(&row, role_harness.as_deref(), runs.model.as_deref());
            self.refuse_runs(thread, &message.id, &why, RunsRefusalKind::NoHarness).await;
            return None;
        };
        self.busy.insert(thread.clone(), node.clone());
        let token = match self.tokens.for_thread(thread, self.clock.now()) {
            Ok(token) => token,
            Err(err) => {
                self.fail_turn(thread, &message.id, &format!("the hub could not make the thread's token: {err}")).await;
                return None;
            }
        };
        // Where the turn runs goes to the record before anything of it is
        // written for the node or sent there: the record judges the placing
        // against the record as it is now (`hub::placement_gate`), and a
        // placing it refuses leaves nothing on the node's side (no link or
        // node noted, no thread made, no frame) and ends failed with its
        // message still queued. Any other answer (this placing told
        // already) leaves it to go. Keyed by where it runs too: placed again
        // somewhere else (its target changed, its machine away), the record
        // judges the new placing rather than answering with the first.
        // Launched isolated from any machine, as the record judges it too
        // (`run::turn_started`): in the node's VM, or in a sandbox its
        // provider keeps isolated.
        let launched_isolated = isolated.is_some() || (in_sandbox && placing.as_ref().is_some_and(|p| crate::targets::sandbox_isolates(&p.providers, sandbox_provider.as_ref())));
        if let Some(turn) = row.turn.clone() {
            let start = Command::HubTurnStarted(TurnStart {
                thread: thread.clone(),
                turn: turn.clone(),
                // A cloud sandbox's link is no node: the row names none.
                node: (!in_sandbox).then(|| node.clone()),
                harness: Some(harness.clone()),
                model: runs.model.clone(),
                after: Some(view.last_seq),
                place: moved_to.clone(),
                // What it takes: a carry-on in no queue too, so nothing
                // queued is taken for it.
                message: Some(message.id.clone()),
                // The provider of the sandbox it runs in: its own live
                // link's, as handed above, so the record knows where a
                // `sandbox:auto` or chained thread runs this turn.
                sandbox_provider: sandbox_provider.clone(),
                // And, for a thread given no folder, where it works there:
                // the workspace recorded for the sandbox over this very
                // link, whatever its provider made it at, so a job may bring
                // files back into it unasked. A thread given a folder works
                // in that folder, never the workspace.
                sandbox_workspace: match (in_sandbox, &self.sandbox_links) {
                    (true, Some(links)) if row.folder.as_deref().is_none_or(|f| f.trim().is_empty()) => links.workspace_at(thread, &node),
                    _ => None,
                },
                // In its node's Isolated VM: held there to the turn's end,
                // whatever its target becomes meanwhile.
                in_vm: isolated.is_some(),
                node_begun: false,
            });
            let at = if in_sandbox {
                match &sandbox_provider {
                    Some(provider) => format!("sandbox:{provider}"),
                    None => "sandbox".to_owned(),
                }
            } else {
                begun_at(&node, isolated.is_some())
            };
            // A member's turn, or one a person waits on: its start goes ahead
            // of the hub's other writes, as its message did, since nothing
            // is sent to the node before it is applied.
            let member_priority = matches!(row.turn_by, Some(Actor::Member { .. })) || person_waits_on(&message, &row.queued);
            // Told already of a turn its node began by itself there, ahead of
            // this one ([`Self::note_begun_on_link`]): what this one takes is
            // said beside it, never answered as that was.
            let behind = if !row.turn_unsaid && row.turn_message.is_none() && never_handed(&row, &view) { ":behind" } else { "" };
            let id = format!("turn-started:{thread}:{turn}:{at}{behind}");
            let started = if member_priority { self.record.hub_priority(id, start).await } else { self.record.hub(id, start).await };
            // Its turn is over (taken out of the queue as it was placed,
            // say): nothing of it is sent. Its end is on its way here.
            if matches!(&started, Ok(applied) if !applied.replayed && matches!(applied.output, Output::Skipped { .. })) {
                self.busy.remove(thread);
                return None;
            }
            // Where it was placed is full: nothing of it was written. Its
            // machine is away, and the room it found elsewhere went to
            // another turn since it was read: it waits for room, as if it
            // had found none. Or its machine is back just as the record gave
            // it room elsewhere: it is placed there, as the record has it.
            if let Err(Rejected::Full { .. }) = &started {
                self.busy.remove(thread);
                match moved_to {
                    Some(_) => {
                        self.wait_why.insert(thread.clone(), WaitWhy { why: ROOM_ELSEWHERE.into(), start_failed: false, wake: None });
                        self.wait_for_room(thread, &row, others_up).await;
                    }
                    None => self.later(PREP_LOOK_AGAIN, Msg::PlaceAgain { thread: thread.clone() }),
                }
                if !self.waiting.contains_key(thread) {
                    let since = self.clock.now();
                    self.waiting.insert(thread.clone(), since);
                    self.later(Duration::from_millis(self.config.no_node_ms), Msg::NoNodeCheck { thread: thread.clone(), since });
                }
                return None;
            }
            if let Err(Rejected::Invalid { reason }) = started {
                if let Some(why) = placement_refusal(&reason) {
                    if why != pill_record::MOVED_OFF_SANDBOX || !Box::pin(self.place_moved_off(thread, &message.id, why)).await {
                        self.refuse_placing(thread, &message.id, why).await;
                    }
                    // Moved since it was placed: what moved them came before
                    // this refusal and lifts it no more, so its message is
                    // asked for again now, to run where they run. Only then:
                    // refused where they still are, it waits as any does.
                    if why == pill_record::CONTACT_NOT_ISOLATED && self.thread(thread).await.is_some_and(|now| now.runs_at != row.runs_at) {
                        self.unrefuse(thread);
                        Box::pin(self.want(thread)).await;
                    }
                    return None;
                }
            }
            self.moved_off_retried.remove(thread);
            // A contact that leaves the machine its harness was launched on:
            // that harness is ended there first, ahead of the turn and
            // whatever becomes of it: one that fails on its way, or that its
            // node refuses, would leave it up. A node from before it looked
            // would run this turn in it besides, on the machine. On one that
            // tells the two apart ([`pill_proto::wire::HOST_END_FEATURE`])
            // the VM the thread may have there already is never at stake.
            //
            // But not ahead of the same start sent again into the same VM (its
            // node away and back, say) on a node that tells them apart: it may
            // be making that VM ready still, and another end would stop it, its
            // message lost. The end made for that start is the one it is owed,
            // and as it takes the turn it ends what is on the machine itself.
            let again = handed && !in_sandbox && isolated.is_some() && speaks.host_end && view.node.as_ref() == Some(&node) && view.sent_to_vm.as_deref() == Some(&node);
            let leaves = (launched_isolated && row.contact_conversation() && !row.session_isolated && !again).then(|| view.node.clone()).flatten();
            // What its machine is still owed goes ahead of the turn: come
            // behind it, that end would stop it.
            if !in_sandbox && leaves.as_ref() != Some(&node) {
                self.send_host_end(thread, &node);
            }
            if let Some(was_on) = leaves {
                self.end_host_session(thread, &was_on);
            }
            self.chunked.preps.hop(thread, Hop::Placed);
            // Why it woke, so usage measures what each kind of wake costs
            // (Token Efficiency Fix 1 and 5.1b): its first message decides
            // ([`crate::usage::wakes::cause_of_message`]).
            if let Some(gateway) = self.gateway.as_ref() {
                let cause = crate::usage::wakes::cause_of_message(&message, is_project_check_in(&row));
                let (feed, of, turn) = (gateway.feed().clone(), thread.clone(), turn.to_string());
                // From when it began running, so the requests it already
                // made are looked for in a range of the thread's, by time.
                let started_at = row.running_since.unwrap_or_else(|| self.clock.now());
                tokio::task::spawn_blocking(move || {
                    if let Err(err) = feed.requests().note_turn_wake(&of, &turn, started_at, cause) {
                        eprintln!("pill-hub: why turn {turn} of thread {of} woke could not be kept with its usage: {err}");
                    }
                });
            }
        }
        // Which node holds the thread, and which message it is handed, are
        // on disk before the node hears of either: the frames below go out
        // behind these writes, and this task does not wait for them.
        if in_sandbox && view.link.as_ref() != Some(&node) {
            self.transcripts.set(thread, Meta::Link(Some(node.clone())));
        }
        // Moved into a cloud sandbox from a machine: it lives on no machine
        // now, and nothing the machine still says of it is its own.
        if in_sandbox && view.node.is_some() {
            self.transcripts.set(thread, Meta::NoNode);
        }
        // Placed somewhere new: what its questions kept while it had no
        // node is said there once it is made (below), or let go on a
        // sandbox's link, which takes no entries.
        let placed = if in_sandbox { view.link.as_ref() != Some(&node) } else { view.node.as_ref() != Some(&node) };
        if placed && !in_sandbox {
            self.transcripts.set(thread, Meta::Node(node.clone()));
        }
        // On a machine: a cloud sandbox's link no longer runs it (it moved
        // out, or a move into one never happened). The sandbox is kept (it
        // may come back to it), but nothing from it is the thread's now.
        // Looked at once the machine is noted, never as `view` was read: its
        // sandbox reached meanwhile may have noted its link since.
        if !in_sandbox && self.transcripts.view(thread).is_some_and(|view| view.link.is_some()) {
            self.transcripts.set(thread, Meta::Link(None));
        }
        // Nor, on a machine or in a sandbox of its own, does the link of the
        // thread it helped, placed here by this turn or by one before links
        // let go of theirs: that link is not gone back to once this machine
        // or this sandbox is left.
        if let Some(links) = &self.sandbox_links {
            links.unbind_helper(thread);
        }
        // What the node that held it before said it holds, kept while that
        // node might be back in a moment, counts no longer: only the node
        // that holds a thread is heard.
        if placed {
            for thread in self.tokens.clear_holds_work_for([thread]) {
                self.ask_again(&thread);
            }
            // Nor is anything a slot of it still drains there (NH-3): said
            // lost on the node once the thread is made there (below).
            self.slots_moved_away(thread);
        }
        if !handed {
            let sent = sent_value(row.turn.as_ref(), &message.id);
            // Whether its node writes no message to open the turn: what tells
            // a steer from its opener once it ends ([`silent_untouched`]).
            if message.in_transcript || view.sent_silent.as_deref() == Some(sent.as_str()) {
                self.transcripts.set(thread, Meta::SentSilent(message.in_transcript.then(|| sent.clone())));
            }
            self.transcripts.set(thread, Meta::Sent(sent));
            // What its node begins from here on is this message's.
            self.compacting_let_go.remove(thread);
        }
        // A turn recorded as over while this node was away may still be
        // going there: it is stopped before the next one is sent, whichever
        // of the two the hub comes to first.
        if view.cut_seq != 0 {
            let id = format!("interrupt:{thread}:away:{}", view.cut_seq);
            self.transcripts.send_after(&node, &HubFrame::Interrupt(ThreadOrder { id, thread: thread.clone() }));
        }
        let ran_by = harness.clone();
        let auth_harness = harness.clone();
        // A thread that said something elsewhere, in a sandbox made fresh
        // for it: made there under its name, opened whole, and its first
        // turn there given the conversation so far.
        let sandbox_carryover = in_sandbox && self.sandbox_links.as_ref().is_some_and(|links| links.needs_carryover(thread));
        // Either way its conversation is carried: a fresh sandbox's, a move
        // to anywhere but where its last turn was taken, or a thread with a
        // conversation that is not made where it runs (its node lost it:
        // [`Runner::remake_lost_thread`]), kept on disk as unmade, so a hub
        // that restarts meanwhile still owes it.
        let carryover = sandbox_carryover || host_changed || view.owes_carryover();
        // A fork (`thread.fork`) whose first turn is still owed the
        // conversation it was copied with (`fork_carry`, kept until a node
        // takes a turn of it, so one refused is given it again): given it,
        // its name kept. Made on its node numbered after the copy whenever
        // it is made there.
        let fork_carryover = is_fork && !in_sandbox && view.fork_carry && view.last_seq > 0;
        let fork_base = if is_fork && !in_sandbox && !view.created { view.last_seq } else { 0 };
        // Made again in a fresh sandbox, or where it moved, whatever the
        // view says: a hub that stopped before it noted the thread unmade
        // there would otherwise send its turn to a sandbox that has no such
        // thread. Making it is the same done twice on a node that has it (a
        // thread back where it ran before).
        let makes_it = !view.created || carryover;
        // The threads whose own folders in the node's state it may work
        // in: its line, held to sealed walls, which the node holds its
        // folder to wherever it keeps its data ([`allowed_threads_of`]).
        // Read once a turn: told as the thread is made, and with every
        // turn ([`StartTurn::folder_threads`]), so a thread made before its
        // node kept a line, or whose line changed since, is held to it as
        // it is now. A read that fails gives its own alone: closed, never
        // open.
        let lined = row.clone();
        let folder_threads = match self.record.read_fast(move |store| allowed_threads_of(store, &lined)).await {
            Ok(allowed) => allowed,
            Err(err) => {
                eprintln!("pill-hub: the line of thread {thread} could not be read; it is held to its own folder alone: {err}");
                vec![thread.clone()]
            }
        };
        if makes_it {
            let (rename, by_model) = if carryover || is_fork { (None, None) } else { first_naming(&row.title, row.named_by, &message) };
            let title = title_told(rename.as_deref(), &row.title);
            // Its node is told that name now. The record is, and a better one
            // is asked of the small model Naming runs on (for a thread named
            // from its words), only once the turn is on its way
            // ([`Runner::settle_naming`]): neither holds it up.
            if let Some(quick) = by_model {
                self.hold_naming(thread, &message, rename, quick);
            }
            // Named for this turn: one whose making failed before is made
            // afresh, and what was said of that failure is let go with it.
            let id = create_frame_id(thread, row.turn.as_ref().map(ToString::to_string).as_deref(), &message.id);
            self.unmade.remove(thread);
            // Readers share the folder it was started in, as does one sent
            // to work in that folder itself; any other thread that edits
            // gets a worktree of its own made from it. A thread is
            // never made from an imported past session: those are Memory
            // only, searched and read.
            // In a cloud sandbox, a thread works in the sandbox's
            // workspace, seeded with its project's repositories
            // ([`crate::sandbox_git`]): never a machine's folder, which is
            // not there.
            let folder = made_in(in_sandbox, host_changed, row.folder.as_ref(), || self.sandbox_links.as_ref().and_then(|links| links.workspace_of(thread)));
            let frame = HubFrame::CreateThread(CreateThread {
                id,
                thread: thread.clone(),
                title,
                harness,
                model: runs.model.clone(),
                worktree: gets_worktree(in_sandbox, isolated.is_some(), folder.is_some(), reads_only, row.shares_folder),
                folder,
                ask_before,
                // And its harness runs read-only on the node.
                reads_only,
                // Moved here: a folder not on this node is passed over for
                // one of its own rather than fail it.
                moved: host_changed,
                base: fork_base,
                folder_threads: folder_threads.clone(),
            });
            self.transcripts.send_after_on(&node, connection, &frame);
        }
        // The tools the thread may call, when its node does not have the
        // list as it is now: after the thread is made, before its turn.
        // Anywhere it moved to, or a fresh sandbox, has none of them,
        // whatever the hub last noted it sent.
        let (tools, order) = self.tools.order_for(thread).await;
        if view.tools != tools || carryover {
            self.transcripts.send_after_on(&node, connection, &order);
        }
        // What its consults and its questions to and from other threads kept
        // while it had no node is said there now: behind what makes it there.
        if placed {
            self.tools.consults().thread_placed(thread);
            self.tools.peer_entries().thread_placed(thread);
        }
        // And what a slot of it drained where it ran before, lost with the
        // move (Review 2 P2-8b): behind what makes it there too. A turn sent
        // where it already was, to a node that keeps slots draining (one
        // just back, its turn sent by `reconcile`), leaves that to the
        // grace its node has to say which slots it still drains
        // ([`Runner::lost_drains_node_up`]). One this turn makes there says
        // so now too: the grace passes over a thread not made yet.
        if says_lost_drains_at_dispatch(placed || makes_it, speaks.draining_slots) {
            self.say_lost_drains(thread, &node, Some((connection, speaks)));
        }
        // A project or Hive thread is told to register before it works, and
        // an hour on, that its registration is stale: in what opens its
        // turn, never by waking it. The hourly one is stamped so it is not
        // said again within the hour. Register-first goes only with a whole
        // opening (its first, or one whose role or rules changed), never on
        // its own on each turn it stays unregistered (`opening_to_send`).
        let mut opening = opening;
        let mut note = RegistryNote::WithOpening;
        // Stamped only once the turn is handed (below the compaction), so a
        // compaction of the hub's own first never swallows the nudge.
        let mut stamp_nudge = false;
        if let Some(preamble) = preamble {
            if preamble.stamp {
                note = RegistryNote::Always;
                stamp_nudge = true;
            }
            opening.registry = Some(preamble.text);
        }
        // Memory's standing instruction, [`RECALL_INSTRUCTION`], for a
        // thread that may use Memory, then where heavy jobs run from the
        // node it runs on: last among the opening's rules, said once and
        // again only when they change (a contact's memory switched off, a
        // sandbox taking heavy jobs or no longer, the thread moved onto or
        // off one) or after its context was compacted. Found again each
        // turn from the record as it is now, so the opening's digest
        // follows them.
        let reads = recall_held && self.tools.offers_recall_to(&caller);
        // Then, given no `pill_cua`, the ask that sets computer use up: said
        // once, and gone once it is set up.
        let mut heavy_jobs = heavy_jobs;
        heavy_jobs.extend(cua_setup.map(|setup| fit_reachable(&computer_use_off_rule(&setup), &exposed)).filter(|said| !said.is_empty()));
        let opening = with_static_rules(opening, reads.then(|| fit(RECALL_INSTRUCTION, &exposed)), heavy_jobs);
        // A turn that begins a version (`thread.edit`) starts its harness
        // afresh, given only the conversation before the edited message:
        // it is opened whole, whatever its node had.
        let fork_version = crate::versions::begins(&row, &message.id);
        // The harness the node said its last turn of the thread started in
        // (read from disk, so kept across a restart): a node that held the
        // thread in another harness than the hub started it on (one before
        // B134a, sent another harness's auth while it ran its own) says so
        // there, never in `runs_on`.
        let started_in = self.started_in(thread).await;
        // What the node has of the opening as it is now, after the awaits
        // above: a compaction written meanwhile has forgotten it.
        let view_now = self.transcripts.view(thread).unwrap_or_default();
        // A turn in another harness than the thread's last starts a session
        // there that has nothing of the opening the last one was given: it
        // is opened whole. The last is the one the hub started it on, or the
        // one its node said it ran in: a thread wedged in another harness
        // than the hub's `runs_on` heals with its opening whole. What the
        // node held of it is forgotten now, so a turn that never reaches the
        // new harness (refused, its sign-in failed) leaves the next one
        // opened whole too, until a turn there is taken and its opening noted.
        let other_harness = harness_moved(self.transcripts.runs_on_harness(thread).as_deref(), &auth_harness) || harness_moved(started_in.as_deref(), &auth_harness);
        // The window the model it runs on now has, as the account that runs
        // it says: what a handoff is fitted to.
        let handoff_caps = handoff_caps(&auth_harness, runs.model.as_deref(), runs.source.as_deref(), workspace.as_ref(), &accounts, &models);
        // Tier 0: the same harness on another model, whose session has used
        // more than that model takes in place: a fresh session there, given
        // the conversation compiled to fit, rather than a first turn its
        // provider refuses as too long. Only where its node takes the hub's
        // handoffs (elsewhere it goes on in place, as before), never over
        // background work its session still runs, a version's fork or a
        // fresh sandbox's carry-over (those start fresh anyway).
        let shrinks = !other_harness
            && fork_version.is_none()
            && !carryover
            && !row.holds_work
            && speaks.cross_harness
            && self.shrinks_in_place(thread, runs.model.as_deref(), view_now.context_used, &handoff_caps);
        let other_harness = other_harness || shrinks;
        if other_harness && !view_now.opening.is_empty() {
            self.transcripts.set(thread, Meta::Opening { digest: String::new(), at: view_now.last_seq });
        }
        // A turn that starts its harness afresh anyway: a version's fork, a
        // fresh sandbox's carry-over, a move to another harness, or a fresh
        // projected segment in the same one (Tier 0), each handed the
        // conversation. It is never asked to rotate as well: its fresh
        // start stands in for a rotation ([`crate::session_rotation::FreshSent::subsumed`]),
        // never `fresh_session` and a continuity brief beside a handoff.
        let starts_fresh = fork_version.is_some() || carryover || other_harness || shrinks;
        // A session rotated in place starts fresh too, opened whole and told
        // a continuity brief ([`crate::session_rotation`]): only on a node
        // that rotates sessions. On any other the rotation stays pending.
        // What this frame (`{turn}:{message}`) was told, if it was handed
        // as a fresh one before: kept in memory, else on disk (a restart, or
        // a frame let go of). Nothing kept and never handed, it is a first
        // send, whatever held its dispatch (a lease, a sandbox made ready, a
        // handoff's brief, its node's welcome): the brief made now is what
        // its node is told, stamped so. Handed with nothing kept, its node
        // may have taken an older brief, or none: its stamp is not known
        // (RB-1, P2-1). That is a row from before frames were kept, but
        // mostly (m1) a frame first handed plain (no rotation pending then,
        // so nothing was kept) and sent again by a reconcile or a restart's
        // re-look after a rotation was asked. Unknown costs no note: at
        // worst one rotation more, when the rotation changed between its
        // ask and the send again.
        let frame = sent_value(row.turn.as_ref(), &message.id);
        let kept = self.fresh_sent.get(thread).filter(|sent| sent.frame == frame).cloned().or_else(|| view_now.rotation_sent.clone().filter(|sent| sent.frame == frame));
        // One known never to have left the hub (its connection was gone each
        // time) is a first send as well: its node knows nothing of it. So one
        // that was to take up a slot still draining, which marks it as
        // starting no session, starts afresh now if that slot is not to be
        // taken up any more. Where its node may have it, it stays marked.
        let never_left = handed && self.transcripts.start_never_left(thread, &frame);
        let kept = kept.filter(|sent| !(sent.reclaimed && never_left));
        let first_sent = kept.is_none() && (!handed || never_left);
        // A thread that owes its harness session a purge for an
        // integration's retention policy (its node could not purge it, or
        // was away) starts a fresh session too, told no brief of the old
        // one: what it held of that integration's data is never carried on.
        // It leaves its session anyway: its size marks no rotation besides.
        let purge_owed = !starts_fresh && speaks.session_rotation && self.transcripts.session_purge_owed(thread);
        // A turn held for its provider and run again is the same turn, its
        // work half done in its session: never one between two turns, though
        // it is a first send under an id of its own.
        let held_retry = message.id.starts_with(&format!("{AGAIN}retry-"));
        if !starts_fresh && !purge_owed && speaks.session_rotation && first_sent && !held_retry {
            self.rotate_over_mark(thread, &mut row, policy.auto_rotate_over, workspace.as_ref(), view_now.context_used).await;
        }
        let rotated = if !starts_fresh && speaks.session_rotation {
            crate::session_rotation::fresh_or_resent(&row, &frame, &message.by, kept.as_ref(), first_sent)
        } else {
            None
        };
        // A fresh start in place of a pending rotation is told the
        // rotation's handoff note in its context, never dropped (RB-4); a
        // version's fork, which goes back before the note, takes it untold.
        // Never one that takes up a slot still draining: its live session
        // goes on, nothing fresh, so the rotation stays pending, its note
        // untold (known below, once the handoff is compiled, or as this very
        // frame was sent before: [`crate::session_rotation::FreshSent::reclaimed`]).
        let mut reclaimed = starts_fresh && kept.as_ref().is_some_and(|sent| sent.reclaimed);
        let mut taken_up: Option<LiveSlot> = None;
        let mut subsumed = (starts_fresh && !reclaimed && speaks.session_rotation)
            .then(|| crate::session_rotation::subsumed_for(&row, &frame, &message.by, kept.as_ref(), first_sent, fork_version.is_none()));
        // Only the fresh session of a purge owed, told no brief, clears the
        // thread's taint once its node says it rotated: as of now, so a call
        // made after this dispatch is never wiped
        // ([`Runner::rotation_answered`]).
        if purge_owed {
            self.purge_fresh.insert(thread.clone(), (message.id.clone(), self.clock.now()));
        } else {
            self.purge_fresh.remove(thread);
        }
        // Compacted first, by a turn of the hub's own, where asked or due at
        // a cold boundary ([`compaction`]): never a session that starts
        // afresh or is about to be purged anyway. Its message waits in the
        // queue, and runs once that turn ends.
        if let Some(instructions) = self.compaction_due(thread, &row, speaks.hub_compact, &auth_harness, starts_fresh || fork_carryover || rotated.is_some() || purge_owed || makes_it, policy) {
            let send = CompactSend { node: node.clone(), connection, speaks, judged, after_seq: view_now.last_seq, harness: auth_harness.clone(), runs: runs.clone(), workspace: workspace.clone(), accounts: accounts.clone(), model_row: model_row.clone(), models: models.clone(), token: token.clone(), quiet_after_ms, ask_before, reads_only, in_sandbox, sandbox_provider: sandbox_provider.clone(), isolated: isolated.clone(), host_access: host_access_of(&caller, &row, on_assistant, reads_only, isolated.is_some()), on_assistant, window: policy.window, prompt_cache_ttl: policy.cache_ttl_for(&row), no_ai_attribution, instructions, waiting: message.id.clone(), folder_threads: folder_threads.clone() };
            if Box::pin(self.send_compaction(thread, &row, send)).await {
                return None;
            }
        }
        if stamp_nudge {
            let nudged = Command::HubRegistryNudged(pill_proto::command::RegistryNudged {
                thread: thread.clone(),
                delivery: pill_proto::command::NudgeDelivery::Preamble,
            });
            let _ = self.record.hub(format!("registry-nudge:{thread}:{}", message.id), nudged).await;
        }
        let had = if starts_fresh || rotated.is_some() || purge_owed { "" } else { view_now.opening.as_str() };
        let (opening, digest) = opening_to_send(opening, had, note);
        // The owner's cross-project pulse, read now for every turn of his
        // own thread outside projects, handed only when due
        // ([`cross_pulse_due`]) and noted as handed only once the turn is.
        // Not read at all within the cooldown on a harness that holds the
        // opening, unless an outward action changed since the last one
        // handed (one index lookup): it could not be handed whatever it
        // says.
        let pulse_at = self.clock.now();
        let (last_cross, fresh) = (self.cross_pulse_sent.get(thread).copied(), had.is_empty());
        // A Discussion's project pulse, read only now, for every turn of
        // it ([`project_pulse_for_turn`]): the whole pulse where its
        // harness starts afresh or was never handed one, else what changed
        // since the last one handed, when due. Noted as handed only once
        // its node takes the turn, so one refused, or that goes no further
        // than waiting for a lease or a node, is told it when it runs. Only a thread that could be told one is read for it:
        // never a worker, a helper, a check-in, a routine's run or a
        // contact's conversation. With it, every project thread's turn
        // (a worker's too) is told what its words find in its project's
        // memory ([`project_turn_context`], Wave HM-6). A Home thread is
        // read only where a built-in workflow guide could be cued to it
        // (Foundations F1-A): with none, nothing is read for it.
        //
        // Both pulses are read with the rest of what the turn needs, off
        // this loop ([`read_context`]). Read again here only where the turn
        // turns out to start its harness afresh, or not, against what was
        // foreseen, or was told one since; never for longer than
        // [`TURN_CONTEXT_RUN_BUDGET`].
        //
        // Nor is it handed what was read before a contact was walled off
        // from it: placing the turn takes a while, so whose words it may be
        // told is looked at again here. Its opening holds their wikis as its
        // pulse holds their words, so where that moved (or cannot be read)
        // the turn is not sent at all: it is prepared again.
        let last = self.project_pulse_sent.get(thread).cloned();
        let told = match access_held(access, access_of(&self.record, &row).await) {
            false => None,
            true => match told.filter(|told| told.fresh == fresh && told.last == last && told.last_cross == last_cross && access_held(access, told.access)) {
                Some(told) => Some(told),
                None => {
                    let told = Box::pin(read_context(self.record.clone(), self.chunked.preps.pulse_room.clone(), self.transcripts.clone(), row.clone(), on_assistant, ContextAsk { fresh, last, last_cross, at: pulse_at, asked: relevance_query(&message) })).await;
                    let held = access_held(access, told.access) && access_held(access, access_of(&self.record, &row).await);
                    held.then_some(told)
                }
            },
        };
        let Some(told) = told else {
            // Not sent after all: it is no turn its node may have.
            if !handed {
                self.transcripts.set(thread, Meta::Sent(view.sent.clone()));
            }
            return Some(GivenBack::Walled);
        };
        if opening.is_some() {
            self.openings.insert(message.id.clone(), (digest, view_now.last_seq));
        }
        let pulse = told.project;
        let (pulse, pulse_note, quiet_to, told_ids) = pulse.map_or((None, None, None, Default::default()), |told| (told.text, told.note, told.quiet_to, told.told_ids));
        if let Some(rev) = quiet_to {
            advance_project_pulse(&mut self.project_pulse_sent, thread, row.project.as_ref(), rev);
        }
        let cross = told.cross;
        let cross = cross
            .map(|pulse| (pill_proto::fnv1a64(pulse.text.as_bytes()), pulse.max_outward_rev, pulse.text))
            .filter(|(digest, outward_rev, _)| cross_pulse_due(last_cross.as_ref(), *digest, *outward_rev, fresh, pulse_at));
        // Noted as handed only once the turn is (after its `StartTurn`),
        // so a turn refused its sign-in or lease is told it again.
        let cross_note = cross.as_ref().map(|(digest, outward_rev, _)| (*digest, *outward_rev));
        self.handed.insert(thread.clone(), (node.clone(), connection, message.id.clone(), row.turn.as_ref().map(ToString::to_string)));
        // The roles, models or projects the message tags, read against the
        // record as it is now: what the agent is told before the message's
        // words, and the tags fit to go with it (never a project the thread
        // no longer sees).
        let (tagged, tags_sent) = if message.mentions.is_empty() {
            self.turn_tags.remove(thread);
            (None, Vec::new())
        } else {
            self.turn_tags.insert(thread.clone(), message.mentions.clone());
            // A steer folded back (`hub.steer_folded`) is told as carried
            // in, never as a member's tag that grants.
            let by = if message.id.starts_with(pill_record::FOLDED) || message.id.starts_with(pill_record::FAILED) { Actor::Hub } else { message.by.clone() };
            let (tags, at) = (message.mentions.clone(), thread.clone());
            match self.record.read_fast(move |store| crate::mentions::told(store, &at, &by, &tags)).await.ok() {
                Some(told) => (told.context, told.mentions),
                // Unread: no project tag goes, unchecked.
                None => (None, crate::mentions::for_node(&message.mentions, false)),
            }
        };
        // And before those, the channel it came in on, when it did: its
        // words stay as they were written. Kept, as its tags are, for a turn
        // taken up again.
        match message.via.as_deref().map(str::trim).filter(|via| !via.is_empty()) {
            Some(via) => self.turn_via.insert(thread.clone(), via.to_owned()),
            None => self.turn_via.remove(thread),
        };
        // What the channel is told as the turn starts, and the message's
        // id where the agent may react to it or answer it in particular.
        // And, in the same read, the names its sender is told by
        // ([`sender_message_context`]): only where they are said; and, for
        // a contact's own conversation, whether it and this message are
        // still theirs and whether it may name others ([`ConversationFacts`]).
        let wants_names = needs_sender_names(&message.by, thread, &message.text, message.via.as_deref());
        let sends = exposed.offers("channel_send");
        // On the short readers (its names and facts by key, the channel and
        // its plugin by key) unless only every contact or other threads'
        // sends can say it ([`turn_channel_bounded`]): then all of it on the
        // shared queue, as one read.
        let (on_channel, names, facts) = {
            let (at, said, told) = (row.clone(), message.clone(), thread.clone());
            let fast = self
                .record
                .read_fast(move |store| {
                    let on_channel = match turn_channel_bounded(store, &at, &said, sends, true) {
                        Ok(BoundedChannel::NeedsShared) => return Ok(None),
                        Ok(BoundedChannel::Ready(on_channel)) => on_channel,
                        Err(_) => TurnChannel::default(),
                    };
                    let names = if wants_names { sender_names(store, &said.by, &told).unwrap_or_default() } else { SenderNames::default() };
                    let facts = ConversationFacts::read(store, &at, &said).unwrap_or_default();
                    Ok(Some((on_channel, names, facts)))
                })
                .await;
            match fast {
                Ok(Some(read)) => read,
                _ => {
                    let (at, said, told) = (row.clone(), message.clone(), thread.clone());
                    self.record
                        .read(move |store| {
                            let names = if wants_names { sender_names(store, &said.by, &told).unwrap_or_default() } else { SenderNames::default() };
                            let facts = ConversationFacts::read(store, &at, &said).unwrap_or_default();
                            Ok((turn_channel(store, &at, &said, sends, true).unwrap_or_default(), names, facts))
                        })
                        .await
                        .unwrap_or_default()
                }
            }
        };
        let later_via = another_sender_queued(&row.queued, &message) || reply_on_elsewhere(&row, &message, facts.contacts_own());
        // Who of a group wrote it, as the record knows them now: read only
        // for a group's message. On the shared queue: it reads every
        // contact ([`group_note`]), never a short read.
        let group = match message.via_group.is_some() {
            true => {
                let said = message.clone();
                self.record.read(move |store| group_note(store, &said)).await.ok().flatten()
            }
            false => None,
        };
        let (channel, signal) = with_turn_channel(message_context(message.via.as_deref(), &message.by, group.as_ref(), on_assistant, later_via, &exposed), on_channel, handed);
        // Whom its note says a send with no `to` answers, for a live steer
        // that moves the thread's `reply_on` to say it no longer does.
        match TurnReplyDefault::from_note(&row, &message, group.as_ref(), later_via, tracks_reply_default(&row, on_assistant, sends, facts.may_name)) {
            Some(default) => self.turn_default_reply.insert(thread.clone(), default),
            None => self.turn_default_reply.remove(thread),
        };
        // The pulse last, nearest the message's words: the message's own
        // context (its channel, its tags) stays first as it always was.
        // The questions other threads asked it that are this turn's to
        // answer, and how: a thread woken by one is told who asked and its
        // id. Not those still waiting behind this message for a turn of
        // their own, and none for a thread that cannot answer.
        let peers = match exposed.reaches("thread_answer_peer") {
            true => {
                let open: Vec<pill_proto::PeerQuestion> = row.peer_questions.iter().filter(|q| q.id == message.id || !row.queued.iter().any(|m| m.id == q.id)).cloned().collect();
                // Which of them a contact's conversation asked, and whose
                // (Assistant Hive Mind S2): said as theirs, untrusted.
                let askers: Vec<ThreadId> = open.iter().map(|q| q.from.clone()).collect();
                let asked = thread.clone();
                let contacts: Vec<(ThreadId, String)> = match askers.is_empty() {
                    true => Vec::new(),
                    false => self
                        .record
                        .read_fast(move |store| {
                            let mut out = Vec::new();
                            for from in askers {
                                if let Some(label) = super::context::contact_frame_of(store, &from, &asked)? {
                                    out.push((from, label));
                                }
                            }
                            Ok(out)
                        })
                        .await
                        .unwrap_or_default(),
                };
                peer_questions_note(&open, Some(&message.id), &contacts)
            }
            false => None,
        };
        let context = join_context(join_context(join_context(join_context(channel.as_deref(), tagged).as_deref(), peers).as_deref(), pulse).as_deref(), cross.map(|(_, _, text)| text));
        // A project's check-in hears the sandbox job queue as it is now,
        // beside the digest it was told: live, never written to the record,
        // and only of the providers its work reaches.
        let queue = match row.project.as_ref().filter(|_| is_project_check_in(&row)) {
            Some(project) => self.tools.sandbox_queue_line(project, thread).await,
            None => None,
        };
        let context = join_context(context.as_deref(), queue);
        // A periodic check-in, its project's token use, only past the bar
        // (zero bytes while healthy, and for every other turn).
        let context = join_context(context.as_deref(), self.check_in_token_line(&row, &message.text).await);
        // Its helpers that wait in the queue now, in the message's context
        // (never the opening, which stays as cached): nothing when none do.
        // Read with the rest of the turn (`ready`), never on its own here.
        let context = join_context(context.as_deref(), queued_helpers_note(&queued_helpers, self.clock.now()));
        // The changes other threads made that bear on its work, kept for
        // this turn (HM-9b): told once, at most 600 bytes, in the message's
        // context (never the opening, which stays as cached). What this
        // turn's relevance block or pulse delta tells already (`told_ids`,
        // `ProjectPulseTurn::told_ids`) is left out: told once, not twice.
        // A stale-work wake's message (or the same message handed again, put
        // back or run again) makes this turn reacted work; any other ends it.
        // A folded message is one only as the hub's own carry-on of a cut
        // turn (`keep_carry_on`): a person's late steer folded into the next
        // message is theirs, never reacted work.
        let hubs_carry_on = message.id.starts_with(pill_record::FOLDED) && matches!(message.by, Actor::Hub);
        let follow_on = message.id.starts_with(pill_record::FAILED) || hubs_carry_on || message.id.starts_with(AGAIN);
        // A member's or a thread's own turn ends the planner's hold on
        // waking it again (HM-15b).
        self.stale_work.handed_by(thread, &message.id, &message.by, follow_on, self.clock.now());
        // A held turn's run again of its unread message (`again-retry-`)
        // keeps what it is handed under that message's id, as its project
        // pulse is ([`Runner::project_pulse_taken`]): the hold and the
        // message put back take it back by that id (HM-15b).
        let stale_key = self.in_flight.get(thread).filter(|flight| flight.held && message.id.starts_with(&format!("{AGAIN}retry-"))).map_or_else(|| message.id.clone(), |flight| flight.message.id.clone());
        let context = join_context(context.as_deref(), self.stale_work.take_pending_advisory(thread, &stale_key, &told_ids, self.clock.now()));
        // Its request already underway in another thread of its project
        // (HM-10): told once, in the message's context, never the opening.
        let duplicate = self.active_duplicate_block(&row, &message, follow_on).await;
        let context = join_context(context.as_deref(), duplicate);
        let words = Box::pin(self.words_handed(thread, &message)).await;
        // Said apart from the context: the node puts it before the context
        // and words only once it has rotated the session.
        let brief = match &rotated {
            // Owed a purge: told nothing of the old session, a pending note
            // included (it may hold what the retention policy purges).
            _ if purge_owed => None,
            Some(crate::session_rotation::Rotated { brief: Some(told), .. }) => Some(told.clone()),
            Some(_) => Some(crate::session_rotation::brief_for(&self.record, &self.transcripts, &row).await),
            None => None,
        };
        // A turn that begins a version (`thread.edit`) starts its harness
        // afresh, given the conversation before the edited message.
        let fork = match fork_version {
            Some(version) => {
                let transcripts = self.transcripts.clone();
                let (id, versions) = (thread.clone(), row.versions.clone());
                // The files its earlier messages carried, described to it as
                // a turn's own are: recalled from what the hub keeps.
                let uploads = crate::attachments::Stores::under(&self.config.data).uploads;
                let by_path = share == PathShare::Hub;
                tokio::task::spawn_blocking(move || {
                    let recall = |id: &pill_proto::AttachmentId| crate::attachments::recall(&uploads, id);
                    let files = crate::versions::EarlierFiles { recall: &recall, by_path };
                    crate::versions::fork_of(&transcripts, &id, &versions, &version, Some(&files))
                })
                .await
                .ok()
            }
            // Its fresh sandbox's harness, the one where it moved, or a fork's
            // first, starts with the conversation so far, as the version that
            // runs shows it: never an older session's resume there.
            None if (carryover || fork_carryover) && view_now.last_seq > 0 => {
                let transcripts = self.transcripts.clone();
                let (id, versions, last) = (thread.clone(), row.versions.clone(), view_now.last_seq);
                // With the files its messages carried, as a version's fork is.
                let uploads = crate::attachments::Stores::under(&self.config.data).uploads;
                let by_path = share == PathShare::Hub;
                tokio::task::spawn_blocking(move || {
                    let recall = |id: &pill_proto::AttachmentId| crate::attachments::recall(&uploads, id);
                    let files = crate::versions::EarlierFiles { recall: &recall, by_path };
                    crate::versions::fork_for_carryover(&transcripts, &id, &versions, last, Some(&files))
                })
                .await
                .ok()
                .filter(|fork| !fork.earlier.trim().is_empty())
                // A fork that edits works in a worktree cut from the
                // folder's HEAD, not its source's branch: said first.
                .map(|mut fork| {
                    if fork_carryover && !sandbox_carryover && row.folder.is_some() && !reads_only {
                        fork.earlier = format!("{FORK_FRESH_CHECKOUT}\n\n{}", fork.earlier);
                    }
                    fork
                })
            }
            None => None,
        };
        // A version's fork or a fresh sandbox's carry-over starts its
        // harness afresh with the conversation so far: what a same-harness
        // handoff still owed it is given by that (NH-2 R2 note #3).
        if handoff_debt_paid(view_now.handoff_owed, fork.is_some(), false) {
            self.transcripts.set(thread, Meta::HandoffOwed(false));
        }
        // A turn in another harness than the thread's last, on a node that
        // takes the hub's handoffs: the hub alone compiles what the new
        // harness is given, from its transcript as the running version shows
        // it (its node's engine replays nothing of its own). Neither a
        // version's fork nor a fresh sandbox's carry-over: those carry their
        // own. Read before `runs_on` below names the new harness. Its
        // generation is the record's revision now: never lower than any
        // handoff of the thread before it.
        let takes_handoff = speaks.cross_harness;
        let moves = other_harness && fork.is_none() && !carryover;
        // A node from before the hub's handoffs would carry the thread over
        // by its engine's own replay (raw tool calls, a contact's words
        // unquoted), ending what its harness still runs and keeping no
        // read-only check of the next: a thread with anything to carry is
        // never sent there. It waits, its message at the head.
        // Nor, over work its harness still finishes in the background, to a
        // node that cannot leave that harness draining (NH-3): it waits.
        let waits_for_drain = moves && takes_handoff && row.holds_work && !speaks.draining_slots;
        if (moves && !takes_handoff && (view_now.last_seq > 0 || reads_only || row.holds_work)) || waits_for_drain {
            let why = older_node_refusal(&auth_harness, waits_for_drain);
            self.openings.remove(&message.id);
            self.project_pulses_pending.remove(&message.id);
            self.stale_work.restore_advisory(thread, &stale_key);
            // Refused before it ran: the next try never says the harness it
            // leaves failed its last turn.
            self.handoff_refused.insert(thread.clone());
            self.fail_turn(thread, &message.id, &why).await;
            return None;
        }
        // A handoff still pending from an earlier try is superseded first,
        // before anything below notes where the thread runs.
        if moves && takes_handoff {
            self.settle_handoff_on(thread, false, Some((&node, (connection, speaks))));
        }
        let mut handoff = if moves && takes_handoff {
            // The harness it leaves: whichever of the hub's note and the
            // node's word is not the one it goes to (a note a refused try
            // left on the target says nothing of where it ran). The same
            // harness on another model (Tier 0): the model it leaves.
            let noted = self.transcripts.runs_on_harness(thread);
            let leaves = |harness: &Option<String>| harness.as_deref().is_some_and(|harness| harness_moved(Some(harness), &auth_harness));
            let (from_harness, from_model) = if shrinks {
                (noted.or_else(|| started_in.clone()), self.transcripts.runs_on_model(thread))
            } else if leaves(&noted) {
                (noted, self.transcripts.runs_on_model(thread))
            } else if leaves(&started_in) {
                (started_in.clone(), None)
            } else {
                (noted.or_else(|| started_in.clone()), None)
            };
            let generation = self.record.revision().0;
            // Its last turn failed in the harness it leaves: never a try of
            // this handoff that was refused before it ran. Kept until this
            // try is compiled, so a try that fails here says so again.
            let refused_before = self.handoff_refused.contains(thread);
            let previous_failed = !refused_before && row.last_turn.as_ref().is_some_and(|last| last.how == pill_proto::HowEnded::Failed);
            // Fitted to the target's window, tightened a tier down where
            // its target refused the last try as too long.
            let (tighten, floor) = self.handoff_tightened(thread, &auth_harness, runs.model.as_deref());
            let budget = crate::handoff::history_budget(&handoff_caps, handoff_opening_tokens, crate::handoff::estimate_tokens(&words), tighten);
            let known = match self.handoff_briefs.get(thread) {
                Some(crate::handoff::BriefState::Written(key, brief)) => Some((*key, brief.clone())),
                _ => None,
            };
            // What its outgoing session was given besides the history's
            // lines: the outputs its actions returned, so the use it
            // reported is weighed against like for like.
            let detail_tokens = if view_now.context_used.is_some() {
                let (transcripts, id) = (self.transcripts.clone(), thread.clone());
                tokio::task::spawn_blocking(move || transcripts.detail_chars(&id).unwrap_or(0)).await.unwrap_or(0).div_ceil(4)
            } else {
                0
            };
            let (transcripts, id, versions, last) = (self.transcripts.clone(), thread.clone(), row.versions.clone(), view_now.last_seq);
            let (to_harness, to_model, effort) = (auth_harness.clone(), runs.model.clone(), runs.effort.clone());
            let (caps, reported_used) = (handoff_caps, view_now.context_used);
            // The files its messages carried, described as a fork's are.
            let uploads = crate::attachments::Stores::under(&self.config.data).uploads;
            let by_path = share == PathShare::Hub;
            let compiled = tokio::task::spawn_blocking(move || {
                let recall = |id: &pill_proto::AttachmentId| crate::attachments::recall(&uploads, id);
                let files = crate::versions::EarlierFiles { recall: &recall, by_path };
                let handing = crate::handoff::Handing { generation, from_harness: from_harness.as_deref(), from_model: from_model.as_deref(), to_harness: &to_harness, to_model: to_model.as_deref(), effort: effort.as_deref(), previous_failed };
                let fit = crate::handoff::Fit { caps, budget, floor, reported_used, besides_tokens: handoff_opening_tokens + HANDOFF_HARNESS_TOKENS + detail_tokens, files: Some(&files) };
                crate::handoff::prepare_from(&transcripts, &id, &versions, last, &handing, &fit, known.as_ref())
            })
            .await
            .map_err(|err| err.to_string())
            .and_then(|compiled| compiled);
            match compiled {
                Ok(mut compiled) => {
                    self.handoff_refused.remove(thread);
                    // The brief it was held for is taken: the next handoff
                    // finds it kept beside the transcript.
                    self.handoff_briefs.remove(thread);
                    // NH-3: what the slot it leaves is kept with, whether it
                    // may be left draining, and a native resume of the slot
                    // it goes back to where that is a short detour. Kept
                    // out of this frame (`nh3_fill`, `nh3_told`): each local
                    // here costs every turn's dispatch its stack.
                    let covered = if view_now.ended_seq > 0 && !view_now.turn_open { view_now.ended_seq.min(last) } else { last };
                    let resume = self.nh3_fill(&mut compiled.payload, &row, speaks.draining_slots, covered, view_now.context_used, shrinks);
                    if let Some(version) = resume {
                        let resumed = Box::pin(self.delta_resume(thread, &node, &compiled.payload.to_slot, version, last, &row.versions, &handoff_caps, row.rotation.session_generation, crate::session_rotation::takes_pending(&row, &message.by))).await;
                        if let Some((_, Some(live))) = &resumed {
                            (reclaimed, subsumed, taken_up) = (true, None, Some(*live));
                        }
                        compiled.payload.delta = resumed.map(|(delta, _)| delta);
                    }
                    nh3_told(thread, &compiled, shrinks, handoff_caps.context_window);
                    // A fresh session in the same harness (Tier 0) is owed its
                    // projected history again on every try until one settles
                    // done, whatever that session then says it used.
                    if shrinks {
                        self.transcripts.set(thread, Meta::HandoffOwed(true));
                    }
                    Some(((compiled.payload, compiled.entry), last))
                }
                // Fail closed: never a handoff carrying nothing while the
                // node's engine replays none of its own. Refused before it
                // ran: the next try never says the harness it leaves failed.
                Err(err) => {
                    let why = format!("this thread's conversation could not be read to carry it to {auth_harness}: {err}");
                    self.handoff_refused.insert(thread.clone());
                    self.openings.remove(&message.id);
                    self.project_pulses_pending.remove(&message.id);
                    self.stale_work.restore_advisory(thread, &stale_key);
                    self.fail_turn(thread, &message.id, &why).await;
                    return None;
                }
            }
        } else {
            None
        };
        // Who wrote the words, last of all, right above them: past the pulse
        // and anything else the turn is told, so the agent always reads who
        // the exact words that follow are from, and whose they are when
        // several's were folded into it ([`Runner::again_steered`]).
        // The handoff note of a rotation this fresh start takes the place
        // of (RB-4): above who wrote the words, which stay last.
        let context = join_context(context.as_deref(), subsumed.as_ref().and_then(|subsumed| subsumed.note.clone()));
        // A sandbox made fresh in place of one the thread lost: told, once
        // and in the message's context (the opening stays as cached), of
        // the unpublished commits that one's checkpoint kept on the hub
        // and how to fetch them. Nothing for any other turn.
        let backup = if sandbox_carryover && !reads_only && !crate::sandbox_links::opts_of(&row).contact {
            self.sandbox_links.as_ref().and_then(|links| row.project.as_ref().and_then(|project| links.replacement_checkpoint_note(thread, project)))
        } else {
            None
        };
        let context = join_context(context.as_deref(), backup);
        // What still waits in its queue behind this message (behind a
        // steer put back ahead of it, a member's message, another target, or
        // past what one turn takes together): in the message's context,
        // never the opening. Nothing, and nothing read, when none does.
        let pending = match row.queued.iter().any(|queued| queued.id != message.id) {
            true => Box::pin(self.pending_behind(&row, &message.id, QueueReader::of(&exposed))).await,
            false => None,
        };
        let context = join_context(context.as_deref(), pending);
        let sender = sender_message_context(&message.by, thread, &message.text, message.via.as_deref(), self.noted(thread, &message.id), &names, SentWhen::of(&message, self.clock.now()));
        let context = join_context(context.as_deref(), sender);
        // What the hub noted the thread ran on, put back should its sign-in
        // be refused below: a turn that never went anywhere moved nothing.
        let noted_before = (self.transcripts.runs_on_harness(thread), self.transcripts.runs_on_model(thread));
        // Where the turn runs goes into the thread's row, and where in its
        // transcript the turn begins.
        // The start the node writes for this turn says what it runs on, so
        // each turn keeps its own model when the thread's changes later.
        self.transcripts.runs_on(thread, Some(ran_by.clone()), runs.model.clone());
        // A project's check-in turn: counted from here for its scorecard,
        // once per turn however often it is handed over.
        if let (Some(turn), Some(project)) = (row.turn.clone(), row.project.clone()) {
            if is_project_check_in(&row) && self.check_in_turns.get(thread).is_none_or(|start| start.turn != turn) {
                let (of, now) = (project.clone(), self.clock.now());
                let start_rev = self.record.revision().0;
                let free_slots_before = self.record.read_fast(move |store| store.check_in_free_slots(&of, now)).await.unwrap_or(0);
                self.check_in_turns.insert(thread.clone(), CheckInStart { turn, project, started_at: now, start_rev, free_slots_before });
                self.tools.check_in_turns().begin(thread);
            }
        }
        // How its harness is signed in: its own account, with a grant
        // written on the node first, or an API provider through the gateway.
        // A harness on API that no provider can serve is refused here: what
        // the hub granted its node is taken back, and the turn ends failed
        // with its message still queued.
        let turn_key = row.turn.as_ref().map(|turn| turn.to_string());
        // The running turn, where its row says it waits for a lease: told
        // it is over once its sign-in is had.
        let lease_shown = row.turn.clone().filter(|_| lease_row_shown);
        let (auth, turn_model, api_models, sign_in) = {
            // Read above, before the thread was held busy.
            let row = model_row;
            let pill_router = workspace.as_ref().and_then(|w| w.pill_router.clone());
            let full = workspace.map(|w| w.routing).unwrap_or_default();
            // A multi-source harness (OpenCode, Pi) runs this turn on one of
            // its sources: the thread's choice, else the first that serves
            // its model. Everything below reads that one.
            let routing = pill_proto::api::routing_for_turn_of(&auth_harness, row.as_ref(), runs.model.as_deref(), runs.source.as_deref(), &full, &accounts, pill_router.as_ref()).into_owned();
            let keeps_grant = pill_proto::api::keeps_account_grant(&auth_harness, &full, &routing, &accounts);
            let sign_in = pill_proto::api::harness_auth(&auth_harness, &routing, &accounts);
            let on_account = sign_in.account().and_then(|name| accounts.iter().find(|a| a.name == name));
            let feed = self.gateway.as_ref().map(|g| g.feed().clone());
            // The harness's own name for the model, as its account runs it:
            // what a lease is asked for.
            let lease_model = model_named_for(runs.model.as_deref(), runs.effort.as_deref(), &auth_harness, &wire::TurnAuth::Account { grant: None }, row.as_ref(), on_account);
            let turn = crate::grants::TurnOf { thread: Some(thread.as_str()), message: Some(&message.id), turn: turn_key.as_deref(), model: lease_model.as_deref(), keeps_grant };
            let (auth, back) = self.grants.for_turn(feed.as_deref(), &node, &auth_harness, &routing, &accounts, turn, self.clock.now()).await;
            if auth.is_ok() {
                self.lease_held.remove(thread);
                self.clear_lease_wait(thread, lease_shown.as_ref()).await;
            }
            if let Some(back) = back {
                self.transcripts.send_after(&node, &HubFrame::Grant(back));
            }
            match auth {
                Ok(auth) => {
                    let model = model_named_for(runs.model.as_deref(), runs.effort.as_deref(), &auth_harness, &auth, row.as_ref(), on_account);
                    let api_models = api_models_for(&auth_harness, &auth, &routing, &accounts, &models, pill_router.as_ref(), runs.model.as_deref(), |provider| crate::codex_security::provider_key(&self.keys, provider));
                    (auth, model, api_models, sign_in)
                }
                Err(why) => {
                    self.openings.remove(&message.id);
                    self.project_pulses_pending.remove(&message.id);
                    self.stale_work.restore_advisory(thread, &stale_key);
                    if noted_before.0.is_some() {
                        self.transcripts.runs_on(thread, noted_before.0.clone(), noted_before.1.clone());
                    }
                    if handoff.is_some() {
                        self.handoff_refused.insert(thread.clone());
                    }
                    let why = self.lease_refused_why(thread, why);
                    self.fail_turn(thread, &message.id, &why).await;
                    return None;
                }
            }
        };
        // The token the turn's harness runs on (NH-3): on a node that keeps
        // slots draining, its slot's own lease, pinned to the harness and
        // the generation it runs at, so a turn moved to another harness by
        // any road (a handoff, a role's change, a fallback) asks the model
        // as that harness alone. A handoff that leaves a slot behind turns
        // its lease draining first, in place: the process there may still
        // finish work as its own harness. Elsewhere, the thread's token.
        let token = if speaks.draining_slots {
            match self.slot_token(thread, &node, handoff.as_mut().map(|((payload, _), _)| payload), &auth_harness, row.rotation.session_generation) {
                Ok(lease) => lease,
                // Never the thread's own token in its place (Review 1 M2):
                // that one is a caller of the hub's tools, and every slot's
                // token is derived from it. Refused, its message kept.
                Err(why) => {
                    self.openings.remove(&message.id);
                    self.project_pulses_pending.remove(&message.id);
                    self.stale_work.restore_advisory(thread, &stale_key);
                    if noted_before.0.is_some() {
                        self.transcripts.runs_on(thread, noted_before.0.clone(), noted_before.1.clone());
                    }
                    if handoff.is_some() {
                        self.handoff_refused.insert(thread.clone());
                    }
                    self.fail_turn(thread, &message.id, &format!("the hub could not lease the thread's slot: {why}")).await;
                    return None;
                }
            }
        } else {
            token
        };
        // The message from its queue the turn is handed, kept until its end
        // says whether its harness took it ([`Runner::unanswered`]). A
        // carry-on of the hub's own is in no queue.
        // A held turn run again with its own message keeps it. A carry-on
        // with someone's words in it is kept as a queued message is: they
        // are nowhere else, and one its harness never read would lose them
        // (#56225).
        let hubs_alone = message.id.starts_with(AGAIN) && !self.carries_words(thread, &message);
        let held_again = message.id.starts_with(&format!("{AGAIN}retry-")) && self.in_flight.get(thread).is_some_and(|flight| flight.held);
        if hubs_alone || held_again {
            if !held_again {
                self.in_flight.remove(thread);
                self.forget_in_flight(thread);
                // A carry-on of the hub's own, in no queue: kept by its id
                // and the piece it was handed after, so one that fails
                // before its harness writes takes back what it was handed
                // (HM-15b, [`Runner::carry_on_unwritten`]).
                let after = self.transcripts.view(thread).map_or(0, |view| view.last_seq);
                self.carry_on_flight.insert(thread.clone(), (message.id.clone(), after));
            } else {
                self.carry_on_flight.remove(thread);
                // What this run writes comes after here, never what the run
                // before it wrote of the message. Sent again, it may have
                // written already: left as it was.
                if !handed {
                    let since_seq = self.transcripts.view(thread).map_or(0, |view| view.last_seq);
                    if let Some(flight) = self.in_flight.get_mut(thread) {
                        flight.since_seq = since_seq;
                    }
                }
            }
        } else if self.in_flight.get(thread).is_none_or(|flight| flight.message.id != message.id || (flight.turn.is_some() && flight.turn != row.turn)) {
            let tries = self.requeue_tries.remove(&message.id).map(|(_, tries)| tries);
            let view = self.transcripts.view(thread);
            // Sent again for the same turn by a hub started again since: its
            // node may have written it already, so it is as it was kept when
            // first handed, never as one handed only now.
            let kept = view.as_ref().and_then(|view| view.in_flight.as_deref()).filter(|kept| kept.message.id == message.id && row.turn.as_ref().is_some_and(|turn| kept.turn == turn.as_str()));
            let requeues = tries.or(kept.map(|kept| kept.requeues)).unwrap_or(0);
            let since_seq = kept.map_or_else(|| view.as_ref().map_or(0, |view| view.last_seq), |kept| kept.since_seq);
            let mut taken = message.clone().taken();
            taken.in_transcript |= kept.is_some_and(|kept| kept.message.in_transcript);
            self.in_flight.insert(thread.clone(), InFlight { turn: row.turn.clone(), message: taken, requeued: None, held: false, requeues, since_seq });
            self.keep_in_flight(thread);
        }
        if !hubs_alone && !held_again {
            self.carry_on_flight.remove(thread);
        }
        // The turn's first model request can come before the record's
        // events reach the task that seats threads: the gateway is told now
        // that the token is good, before the node hears of the turn.
        self.tokens.clear_refused_running(thread);
        self.reseat(thread).await;
        // The handoff's entry goes into the transcript as running, just ahead
        // of the turn it begins (behind everything handed to the node before
        // it): settled done once the turn ends, or failed, its message kept
        // at the head of the queue ([`Runner::settle_handoff`]). A handoff
        // already pending for an earlier turn that never ended is failed
        // first: a newer generation fences it.
        // What an earlier run of the hub left open is closed first, so this
        // run's own handoff never hides it. Looked for again when the turn
        // is handed again: what was said with it before went out on that
        // connection alone, and may have been lost with it.
        if handoff.is_some() && (handed || !self.handoffs_swept.contains(thread)) {
            self.sweep_orphan_handoffs(thread, Some((&node, (connection, speaks)))).await;
        }
        let handoff = handoff.map(|((payload, entry), dispatched_seq)| {
            let mut pending = crate::handoff::Pending {
                generation: payload.generation,
                turn: row.turn.clone(),
                phase: crate::handoff::Phase::Requested,
                entry,
                from_harness: payload.from_harness.clone(),
                from_model: payload.from_model.clone(),
                to_harness: payload.to_harness.clone(),
                node: node.clone(),
                dispatched_seq,
                resumed: payload.delta.is_some(),
            };
            for phase in [crate::handoff::Phase::Preparing, crate::handoff::Phase::Ready, crate::handoff::Phase::Dispatching] {
                pending.go(phase);
            }
            self.say_handoff(&node, (connection, speaks), true, thread, &pending.key(), true, pending.entry.clone());
            // Its entries are this run's own to settle: never swept as left
            // by an earlier run.
            self.handoffs_swept.insert(thread.clone());
            self.handoffs.insert(thread.clone(), pending);
            payload
        });
        // The hub's skills the turn is given where it runs, as the record
        // says now: noted for the node or link it goes to, which is served
        // their files and no others.
        // And the hub's MCP servers it may use there, by id and name alone.
        // Each reads the record as it is now for itself, neither waiting on
        // the other.
        let frame_id = turn_frame_id(thread, turn_key.as_deref(), &message.id);
        let (skills, mcp_servers) = tokio::join!(
            Box::pin(self.turn_skills(&row, &node, in_sandbox, sandbox_provider.clone(), isolated.is_some())),
            Box::pin(self.turn_mcp_servers(&row, judged, &frame_id, &node, in_sandbox, sandbox_provider.clone(), isolated.is_some())),
        );
        // Whether its harness may reach the whole host: read before
        // `isolated` moves into the frame.
        let host_access = host_access_of(&caller, &row, on_assistant, reads_only, isolated.is_some());
        // What this frame tells of a rotation, kept by its frame: a fresh
        // session and its brief, or a fresh start in place of a rotation,
        // pending or not, with the note it was told. Once its node took the
        // latter, the session's clock starts again from it (and the rotation
        // pending it told is done; one asked or changed since, or one it
        // could not take, stays pending), so it is not rotated soon after.
        let fresh_sent = match (&rotated, &subsumed) {
            (Some(rotated), _) => Some(crate::session_rotation::FreshSent {
                frame: frame.clone(),
                generation: rotated.generation,
                brief: brief.clone().unwrap_or_default(),
                kind: rotated.kind,
                subsumed: false,
                reclaimed: false,
                stamp: rotated.stamp,
            }),
            (None, Some(subsumed)) => Some(crate::session_rotation::FreshSent {
                frame: frame.clone(),
                generation: row.rotation.session_generation,
                brief: subsumed.note.clone().unwrap_or_default(),
                kind: pill_proto::RotationKind::Rotated,
                subsumed: true,
                reclaimed: false,
                stamp: subsumed.stamp,
            }),
            // A slot still draining taken up again: no fresh session, so its
            // node's answer starts none. Kept, so the frame sent again (its
            // slot no longer draining as the hub knows it) says none either.
            (None, None) if reclaimed && speaks.session_rotation => Some(crate::session_rotation::FreshSent {
                frame: frame.clone(),
                generation: row.rotation.session_generation,
                brief: String::new(),
                kind: pill_proto::RotationKind::Rotated,
                subsumed: false,
                reclaimed: true,
                stamp: Some(0),
            }),
            // A purge's fresh session, told no brief, kept as telling none
            // of any rotation (`Some(0)`, N-b): once its node says it
            // rotated, a rotation pending (held back from it, or asked while
            // it was in flight) stays pending for a session told its note,
            // never ended untold by the stampless fallback.
            (None, None) if purge_owed => Some(crate::session_rotation::FreshSent {
                frame: frame.clone(),
                generation: row.rotation.session_generation,
                brief: String::new(),
                kind: pill_proto::RotationKind::Cleared,
                subsumed: false,
                reclaimed: false,
                stamp: Some(0),
            }),
            (None, None) => None,
        };
        // A node whose engine sends no PDF natively (an older one) is routed
        // none: its PDFs go as descriptors, never left out unsaid (MM-2).
        let input = if speaks.native_pdf { input } else { input.without_pdf() };
        // What this thread's harness session already holds natively: nothing
        // where this turn starts it afresh (a fresh start, a rotation, a
        // purge), else what its turns sent since (MM-2 P2-4). One taken up
        // again live holds what it did, which is not known: what was sent
        // since it was left stands for it.
        let fresh_session = (starts_fresh && !reclaimed) || rotated.is_some() || purge_owed;
        if fresh_session {
            self.inline_spent.remove(thread);
        }
        // Counted by this turn's frame: one made again (its line replaced
        // before its node took it) takes the place of what it counted before.
        // Each turn made, one made again too, ages what was given up before
        // it ([`inline::SessionInline::next_turn`]).
        if let Some(held) = self.inline_spent.get_mut(thread) {
            let kept = self.kept.get(thread);
            held.next_turn(&frame_id, |steer| kept.is_some_and(|kept| kept.iter().any(|kept| kept.sent && crate::orders::frame_id(&kept.order) == steer)));
        }
        let beside = inline::beside(&self.inline_spent, thread, &frame_id);
        let mut spent = beside;
        // In a block of its own: a frame this large kept in scope across the
        // awaits below would sit in `dispatch`'s future (`future_sizes`).
        {
        let mut start = StartTurn {
            id: frame_id.clone(),
            thread: thread.clone(),
            message: {
                // Each attachment routed by what this turn's model
                // takes, decided again every turn: a model switched
                // mid-thread is judged by its own input.
                // A clip's or recording's smaller copy, or a HEIC's
                // preview, the hub made in the background since it was
                // kept is read now.
                let uploads = crate::attachments::Stores::under(&self.config.data).uploads;
                let (notes, attachments, staged) = with_attachments_now(&message, &uploads, &input, &share, speaks.staged_by_path, &mut spent);
                inline::sent(&mut self.inline_spent, thread, &frame_id, beside, spent, &staged);
                // The node it goes to may copy them onto its machine.
                self.staged_grants.grant(&node, thread, staged.iter().map(|file| file.id.clone()));
                // The words as the queue held them, a carry-on's with its
                // thread's jobs: the transcript's.
                let (text, attachment_notes) = notes_for(words, notes, speaks.attachment_notes);
                let files = message_files(&message.attachments);
                let (via_from, sender_name) = turn_sender(message.via_from.as_ref(), message.via_from_name.as_deref(), message.via_unproven);
                TurnMessage { id: message.id.clone(), from: self.sender_for(speaks.system_message, thread, &message), text, attachment_notes, files, attachments, mentions: crate::mentions::for_node(&tags_sent, speaks.project_mentions), context, staged, via: entry_via(&message.by, message.via.as_deref()), in_app: in_app(&message.by, message.via.as_deref()), via_from, sender_name, attached: message.attached, silent: message.in_transcript }
            },
            opening,
            // What is said with every turn: nothing now, the static
            // rules riding in the opening (`with_static_rules`).
            turn_rules: Vec::new(),
            // The harness this turn runs in, every turn: one the record
            // moved the thread to since it was made (a fallback, its
            // role changed) is where its node runs it, signs it in and
            // keeps it, never the one it was made in.
            harness: Some(auth_harness.clone()),
            model: turn_model,
            token,
            quiet_after_ms: quiet_after_ms.or(self.config.quiet_after_ms),
            isolated,
            fork,
            auth: Some(auth),
            api_models,
            effort: runs.effort.clone(),
            // Its role's context window, where it caps it, and for a Claude
            // Code turn whose project takes no AI attribution, that; else
            // the run goes on its defaults (Codex Security interactive).
            model_options: with_prompt_cache_ttl(turn_model_options(&auth_harness, policy.window, no_ai_attribution, runs.speed.as_deref()), &auth_harness, policy.cache_ttl_for(&row)),
            // Every turn, so a change to the role or to System reaches
            // a thread already made.
            ask_before: Some(ask_before),
            // And whether it only reads: a role switched to or from
            // read-only reaches a thread already made.
            reads_only: Some(reads_only),
            // Every turn too: the node's skills and MCP servers named for
            // it reach its runs, a thread moved since included.
            project: row.project.clone(),
            // The owner's assistant and channel threads stay warm on
            // their node, out of reach of project churn.
            keep_warm: row.keep_warm(on_assistant),
            // Background work (helpers, workers, check-ins) goes before
            // any open Discussion when its node trims idle sessions.
            idle_priority: row.idle_priority(),
            skills,
            mcp_servers,
            // Every turn as well: whether its harness may reach the
            // whole host, which the node holds to and restarts on.
            host_access,
            // A node that takes the hub's handoffs is told the slot the
            // turn runs in, every turn: its engine then replays nothing
            // of its own into it. The handoff, and its generation, only
            // with a turn that moves the thread to another harness.
            slot_id: takes_handoff.then(|| pill_proto::wire::foreground_slot(&auth_harness)),
            generation: handoff.as_ref().map(|handoff| handoff.generation),
            handoff,
            fresh_session: rotated.is_some() || purge_owed,
            rotation_brief: brief.clone(),
            rotation_kind: rotated.as_ref().map(|rotated| rotated.kind).or(purge_owed.then_some(pill_proto::RotationKind::Cleared)),
            // Every turn: the line of folders it may work in, as the
            // record says now, which the node keeps before it looks at
            // its folder (a thread made before its node kept one heals).
            folder_threads: Some(folder_threads),
            compact: None,
        };
        // A native resume is taken only under the very posture its slot ran
        // under: said as the node reads it from this very frame.
        stamp_fingerprint(&mut start);
        // A turn of it is sent: a refusal for the drain cap is this turn's
        // to say again, if it comes (Review 2 P2-9).
        self.drain_cap_refused.remove(thread);
        self.host_sent.insert(thread.clone(), (message.id.clone(), host.clone()));
        // On disk before the frame goes, as a rotation's is (below): a hub
        // that restarts still knows a turn that VM's harness begins by itself
        // for one in the VM.
        self.note_sent_to_vm(thread, start.isolated.is_some().then_some(&node));
        // What the frame tells of a rotation is on disk before the frame
        // goes: a hub that restarts, or lets go of what it handed, says it
        // again for that very frame (P2-1).
        if let Some(sent) = &fresh_sent {
            self.transcripts.set(thread, Meta::RotationSent(Some(sent.clone())));
        }
        // The prompt cache it leaves is of what it runs with, whatever is set
        // once it is over ([`idle_compaction`]).
        self.note_cache_run(thread, idle_compaction::CacheRun { since: self.clock.now(), harness: auth_harness.clone(), model: runs.model.clone(), set: policy.cache_ttl_for(&row), sign_in });
        self.transcripts.send_start_on(&node, connection, &HubFrame::StartTurn(start), thread, &frame, first_sent);
        self.chunked.preps.sent_to(thread, &node);
        // Sent in a fresh session: the context the old one had in use is
        // no longer the thread's (#52276).
        if fresh_session {
            self.clear_cached_context(thread);
        } else if let Some(live) = taken_up {
            // Or in one taken up again: the context in use is that one's, as
            // it was left, of its own model's window, not the one's the
            // thread comes from.
            self.transcripts.set(thread, Meta::Context { used: live.used, limit: Some(handoff_caps.context_window).filter(|window| *window > 0) });
        }
        }
        // Noted as started only once the node says it rotated
        // ([`Runner::rotation_answered`]): until then the rotation stays
        // pending, and the same frame sent again is told the same brief.
        if let Some(sent) = fresh_sent {
            self.fresh_sent.insert(thread.clone(), sent);
        }
        if let Some((digest, outward_rev)) = cross_note {
            note_cross_pulse(&mut self.cross_pulse_sent, thread, digest, outward_rev, pulse_at);
        }
        // Noted once its node takes the turn ([`Runner::project_pulse_taken`]).
        match pulse_note {
            Some(note) => self.project_pulses_pending.insert(message.id.clone(), note),
            None => self.project_pulses_pending.remove(&message.id),
        };
        // The message is read, and an answer may be coming: told on its
        // channel once per message, never holding the turn.
        let signal = read_once(&mut self.signalled_read, thread, signal);
        signal_once(&mut self.signalled, self.signals.as_ref(), thread, &message.id, signal);
        // A file steered into this turn is routed by what its model takes.
        self.turn_input.insert(thread.clone(), (input, share));
        None
    }

    /// Holds back what `thread`'s first turn, on `message`, does about its
    /// name until the turn is on its way: the `title` its node is told with
    /// it already, to be written in the record, and a better one than
    /// `quick`, to be asked of a model. Asked for ahead of the turn, Naming's
    /// own harness starts beside the turn's and slows it. The same message
    /// handed again holds nothing more: it is asked about once.
    fn hold_naming(&mut self, thread: &ThreadId, message: &QueuedMessage, title: Option<String>, quick: String) {
        if let Some(held) = self.naming.get_mut(thread).filter(|held| held.message == message.id) {
            // Unwritten the first time: tried again.
            held.title = title;
            return;
        }
        // Never what other threads may not read of it in its name.
        let ask = pill_record::words_to_name(message).map(|words| (words.into_owned(), quick));
        self.naming.insert(thread.clone(), HeldNaming { message: message.id.clone(), title, ask, settled: false });
    }

    /// `thread`'s turn is handed, or is not to be for now: the title held
    /// back is written in the record, unless the thread was given one
    /// meanwhile, and the better name is asked for as the turn first says
    /// something ([`Msg::FirstOutput`]), as it ends
    /// ([`Runner::naming_turn_ended`]) or once [`Config::naming_held_ms`] is
    /// out ([`Msg::NamingDue`]), whichever comes first. Nothing for a turn
    /// that held nothing back.
    async fn settle_naming(&mut self, thread: &ThreadId) {
        let Some(held) = self.naming.get_mut(thread) else { return };
        let (title, message) = (held.title.take(), held.message.clone());
        let first = !std::mem::replace(&mut held.settled, true);
        if first {
            self.transcripts.tell_first_output(thread);
            self.later(Duration::from_millis(self.config.naming_held_ms), Msg::NamingDue { thread: thread.clone(), message });
        }
        let Some(title) = title else { return };
        let id = thread.clone();
        // Not known to have one: written, as the record refuses it over a
        // member's.
        let named = self.record.read_fast(move |store| Ok(store.find::<Thread>(id.as_str())?.is_some_and(|row| !row.title.trim().is_empty()))).await.unwrap_or(false);
        if !named {
            let rename = Command::ThreadRename(ThreadRename { thread: thread.clone(), title });
            let _ = self.record.hub(format!("title:{thread}"), rename).await;
        }
    }

    /// Asks for the better name `thread`'s first turn held back, once: the
    /// first of its first output, its end and its time (`message`, whose time
    /// is up: nothing for another's) to come.
    pub(super) fn name_now(&mut self, thread: &ThreadId, message: Option<&str>) {
        let Some(held) = self.naming.get_mut(thread).filter(|held| held.settled && message.is_none_or(|message| held.message == message)) else { return };
        let Some((text, quick)) = held.ask.take() else { return };
        self.transcripts.first_output_past(thread);
        self.name_by_model(thread.clone(), text, quick);
    }

    /// `thread`'s turn is over: a better name still held back is asked for
    /// now, and what was held is let go of. Not one of a turn that ends as
    /// it is being handed, which [`Runner::settle_naming`] is still to see.
    fn naming_turn_ended(&mut self, thread: &ThreadId) {
        self.name_now(thread, None);
        if self.naming.get(thread).is_some_and(|held| held.settled) {
            self.naming.remove(thread);
        }
    }

    /// Names a thread given none by the small model Naming runs on
    /// (`decisions::job_accounts` for `titles`, at `low` effort), in the
    /// background: only an account whose reach covers the thread's is sent
    /// its first message, and only a name the member has not changed (still
    /// `quick`, the one made from its first words) is replaced. Nothing
    /// happens where no such account serves a model.
    pub(super) fn name_by_model(&self, thread: ThreadId, text: String, quick: String) {
        let (record, decider) = (self.record.clone(), self.decider.clone());
        tokio::spawn(async move {
            let id = thread.clone();
            // Read as the thread is now, which may be a while after its turn
            // was handed: one named otherwise since, put away or gone is not
            // asked about, and its reach is what it may be told to today.
            let was = quick.clone();
            let required = record
                .read_fast(move |store| match store.find::<Thread>(id.as_str())? {
                    Some(row) if still_to_name(&row, &was) => Ok(Some(vec![crate::reach::reaching(store, &row)?])),
                    _ => Ok(None),
                })
                .await;
            let Ok(Some(required)) = required else { return };
            let named = match tokio::time::timeout(NAMING_WITHIN, decider.name_thread(&text, &required)).await {
                Ok(Ok(Some(named))) => named,
                Ok(Ok(None)) => return,
                Ok(Err(why)) => {
                    eprintln!("pill-hub: thread {thread} keeps the name from its first words: {why}");
                    return;
                }
                Err(_) => {
                    eprintln!("pill-hub: thread {thread} keeps the name from its first words: Naming gave no name within {} s", NAMING_WITHIN.as_secs());
                    return;
                }
            };
            if named.text == quick {
                return;
            }
            let (id, was) = (thread.clone(), quick.clone());
            let still = record
                .read_fast(move |store| Ok(store.find::<Thread>(id.as_str())?.is_some_and(|row| row.title == was && row.named_by != pill_proto::NamedBy::Member)))
                .await
                .unwrap_or(false);
            if still {
                let rename = Command::ThreadRename(ThreadRename { thread: thread.clone(), title: named.text });
                let _ = record.hub(format!("title-model:{thread}"), rename).await;
            }
        });
    }

    /// A turn's start its node did not do because the thread was stopped
    /// (or parked, or archived) while the turn's files were copied
    /// ([`wire::Applied::stopped`]): never a refusal, and never a notice.
    /// - Parked: its message stays queued, for when its project goes on.
    /// - Stopped by a member or an agent (a stop kept for its node, or one
    ///   asked of the record for this turn: [`Runner::asked_to_stop`]),
    ///   archived or gone: its message leaves the queue (`again`: a cut
    ///   turn's, never queued, let go), and a turn still running ends
    ///   Interrupted, as a stop does. A member's stop leaves the message in
    ///   the thread as it was sent ([`Runner::say_stopped_message`]), as a
    ///   stop after the turn began does, to send again or edit.
    /// - Stopped by a stop the hub sent itself, for something else of the
    ///   thread's (a turn its node began by itself, a turn found over): the
    ///   turn ends Interrupted with no notice, and its message stays where
    ///   it waited (queued, or the hub's run again) with no refusal, so it
    ///   runs once the thread is taken up again ([`Refusal::Quiet`]).
    /// - An answer for an earlier turn than the one running (sent again
    ///   after a reconnect): nothing of the running turn's is touched.
    pub(super) async fn stopped_before_it_began(&mut self, thread: &ThreadId, frame_turn: Option<&str>, message: &str, again: bool) {
        let row = self.thread(thread).await;
        let state = row.as_ref().map(|row| row.state);
        let current = row.as_ref().and_then(|row| row.turn.as_ref()).map(ToString::to_string);
        if state == Some(ThreadState::Running) && frame_turn.is_some() && frame_turn != current.as_deref() {
            return;
        }
        let asked = self.stopped_start_asked(thread, row.as_ref(), frame_turn);
        if state == Some(ThreadState::Running) && !asked {
            self.openings.remove(message);
            self.fail_turn_as(thread, message, pill_proto::wire::STOPPED_BEFORE_BEGAN, Refusal::Quiet).await;
            return;
        }
        self.settle_stopped_start(thread, row.as_ref(), frame_turn, message, again, asked).await;
    }

    /// Whether a member or an agent asked for the stop that kept the start of
    /// `thread`'s turn `frame_turn` (none named: the one running in `row`)
    /// from beginning: asked on this run of the hub ([`Runner::asked_to_stop`]),
    /// or kept on disk with the thread, the turn over some other way or the
    /// hub restarted since. Not one its project's stop ended: its message
    /// waits for the project.
    pub(super) fn stopped_start_asked(&self, thread: &ThreadId, row: Option<&Thread>, frame_turn: Option<&str>) -> bool {
        let current = row.and_then(|row| row.turn.as_ref()).map(ToString::to_string);
        if self.asked_to_stop(thread, frame_turn.or(current.as_deref())) {
            return true;
        }
        let turn = frame_turn.and_then(|turn| pill_proto::TurnId::parse(turn).ok());
        turn.is_some() && self.is_user_stopped(thread, turn.as_ref()) && !row.is_some_and(|row| ended_by_park(row.last_turn.as_ref(), frame_turn))
    }

    /// What a start stopped before it began leaves ([`Runner::stopped_before_it_began`],
    /// and a stop its node came back still copying for,
    /// [`Runner::send_kept`]): the start is let go, its message leaves the
    /// queue (a parked thread's stays), a member's stopped message is said
    /// into its thread (`asked`), and a turn still running ends Interrupted.
    /// One whose turn alone was stopped ([`steer::StoppedTake::turn_alone`])
    /// and never began stays queued. Said twice (a late answer after it was
    /// settled), it changes nothing of what the hub handed since.
    pub(super) async fn settle_stopped_start(&mut self, thread: &ThreadId, row: Option<&Thread>, frame_turn: Option<&str>, message: &str, again: bool, asked: bool) {
        let state = row.map(|row| row.state);
        self.openings.remove(message);
        self.project_pulses_pending.remove(message);
        // Settled already, and something else handed since: that is left
        // as it is.
        let handed_since = self.transcripts.view(thread).is_some_and(|view| {
            let (_, sent) = sent_parts(&view.sent);
            !sent.is_empty() && sent != message
        });
        let mut flight = None;
        // Its node wrote the message as it began the turn: not said twice.
        let began = self.transcripts.view(thread).is_some_and(|view| began_handed_turn(&view, frame_turn, message));
        if !handed_since {
            self.handed.remove(thread);
            // Its turn ends here, never through its node's end (HM-15b).
            self.carry_on_flight.remove(thread);
            self.busy.remove(thread);
            flight = self.in_flight.remove(thread);
            self.forget_in_flight(thread);
            self.transcripts.set(thread, Meta::Sent(String::new()));
        }
        // Parked, or queued since for the turn its project's stop ended (a
        // steer kept for it drained, a message sent, or its project started
        // again with no room for it yet): what it was handed waits for it
        // all the same. Read off the row, never the queue's hold, which
        // the project's start rewrites.
        let park_ended = row.is_some_and(|row| ended_by_park(row.last_turn.as_ref(), frame_turn));
        let parked = parked_for_stopped_start(state, asked, park_ended);
        // A cut turn's carry-on is never run again once stopped. A held
        // turn's run again, its thread parked, leaves what it carried (a
        // steer folded in, and whose it was) on the unread message put
        // back below ([`let_go_stopped_run_again`]).
        if again && self.again.get(thread).is_some_and(|carry| carry.id == message) {
            if let Some(gone) = self.again.remove(thread) {
                let_go_stopped_run_again(&mut self.again_steered, thread, parked, flight.as_mut(), &gone);
            }
        }
        if parked {
            // A held turn's run again, parked before it began: its message
            // left the queue on the first try, so it goes back at the head
            // for when the thread is taken up again.
            if let Some(mut flight) = flight.filter(|flight| flight.held && message.starts_with(AGAIN)) {
                // Held no longer: a `ThreadParked` read after this finds
                // nothing in hand nor kept on disk to put back twice
                // ([`Runner::park_thread`]).
                self.retrying.remove(thread);
                self.limit_watch.release_held(thread);
                if self.transcripts.view(thread).is_some_and(|view| view.retry.is_some()) {
                    self.transcripts.set(thread, Meta::Retry(None));
                }
                // A pure run-again prompt of the hub's goes with the turn.
                if self.is_pure_run_again_content(thread, &flight.message) {
                    self.clear_steered(thread, &flight.message.id);
                    return;
                }
                Box::pin(self.note_shown(thread, flight.since_seq, &mut flight.message)).await;
                self.unsee_project_pulse(thread, &flight.message.id);
                // One put back before keeps a `failed-` id and its count.
                let failed = flight.requeues > 0;
                if let Some(head) = self.requeue(thread, format!("{REQUEUE_PARKED}{thread}:{message}"), &flight.message, true, failed).await {
                    if failed {
                        self.requeue_tries.insert(head, (thread.clone(), flight.requeues));
                    }
                }
            }
            return;
        }
        // The turn stopped where it was to run, and not its message (its
        // machine turned off): nobody stopped that, and it stays queued. One
        // its node began was run, and is never run twice.
        let turn = frame_turn.or_else(|| row.and_then(|row| row.turn.as_ref()).map(pill_proto::TurnId::as_str));
        let left = !began && state != Some(ThreadState::Archived) && turn.is_some_and(|turn| self.stopped_take(thread, turn).is_some_and(|take| take.turn_alone));
        if !again && !left {
            // Stopped, not archived nor gone: what was sent stays in the
            // thread, though no turn wrote it there.
            if asked && !began && !handed_since && state.is_some_and(|state| state != ThreadState::Archived) {
                if let Some(row) = row {
                    Box::pin(self.drop_stopped_take(row, frame_turn, message, false)).await;
                }
            } else {
                // Out of the queue for good, and with it what was noted for
                // it: a refusal of it holds nothing back.
                Box::pin(self.dequeue_put_back(thread, message.to_owned(), frame_turn.map(str::to_owned))).await;
            }
        }
        if state == Some(ThreadState::Running) {
            let why = "it was stopped";
            self.transcripts.set(thread, Meta::Outcome { outcome: TurnOutcome::Interrupted, error: Some(why.into()) });
            let turn = frame_turn.and_then(|turn| pill_proto::TurnId::parse(turn).ok()).or_else(|| row.and_then(|row| row.turn.clone()));
            let key = turn.as_ref().map(ToString::to_string).unwrap_or_else(|| self.record.revision().to_string());
            self.end_turn_of(thread, turn, format!("turn-ended:{thread}:stopped:{message}:{key}"), HowEnded::Interrupted, Some(why.into())).await;
        }
    }

    /// A message stopped while its turn's files were copied, said into its
    /// thread as it was sent, under a key of its own: no turn wrote it, and
    /// it has left the queue. Only where the thread's node takes the hub's
    /// entries ([`pill_proto::wire::THREAD_ENTRY_FEATURE`]); an older one
    /// shows it nowhere, as before. Nothing where the thread shows it
    /// already, by an earlier turn that failed on it
    /// ([`QueuedMessage::in_transcript`]).
    pub(super) fn say_stopped_message(&self, thread: &ThreadId, queued: &QueuedMessage) {
        if queued.in_transcript {
            return;
        }
        let system = self.transcripts.view(thread).and_then(|view| view.runner()).is_some_and(|node| self.outbox.speaks(&node).system_message);
        self.tools.peer_entries().say(thread, &format!("stopped:{}", queued.id), stopped_entry(thread, queued, system));
    }

    /// Whether a member or an agent asked to stop `thread`'s turn `turn`
    /// (`None`: whichever runs): a stop still kept for its node, or one
    /// asked of the record since the turn began ([`Runner::stop_asked`]).
    pub(super) fn asked_to_stop(&self, thread: &ThreadId, turn: Option<&str>) -> bool {
        let kept = self.kept.get(thread).is_some_and(|kept| {
            kept.iter().any(|kept| matches!(kept.order, Order::Interrupt { .. }) && (turn.is_none() || kept.turn.is_none() || kept.turn.as_deref() == turn))
        });
        kept || self.stop_asked.get(thread).is_some_and(|asked| turn.is_none_or(|turn| asked == turn))
    }

    /// Whether a node's refusal of the start of `thread`'s turn `frame_turn`
    /// comes of a stop asked of that turn: it still runs in the record, or it
    /// ended Interrupted since (the node's own word of its end read first).
    /// An engine stopped as it takes a run up refuses the run, which is no
    /// failure: its message is never refused, waiting in the queue for good.
    async fn refused_as_stopped(&self, thread: &ThreadId, frame_turn: Option<&str>) -> bool {
        let Some(turn) = frame_turn.and_then(|turn| pill_proto::TurnId::parse(turn).ok()) else { return false };
        if !self.asked_to_stop(thread, frame_turn) && !self.is_user_stopped(thread, Some(&turn)) {
            return false;
        }
        // Its machine was turned off, say: its message runs elsewhere.
        if self.stopped_take(thread, turn.as_str()).is_some_and(|take| take.turn_alone) {
            return false;
        }
        let Some(row) = self.thread(thread).await else { return false };
        if row.state == ThreadState::Running {
            return row.turn.as_ref() == Some(&turn);
        }
        row.last_turn.as_ref().is_some_and(|last| last.turn == turn && last.how == HowEnded::Interrupted) && !ended_by_park(row.last_turn.as_ref(), frame_turn)
    }

    /// The message kept as the one `thread`'s node was last handed
    /// ([`sent_value`]), when it was handed for `turn` and not yet answered
    /// either way: its node shows no turn of it, and it still waits to run
    /// (a cut turn's run again, or still queued: a start the node took
    /// leaves the queue, though what was handed is kept). An answer clears
    /// it ([`Runner::fail_turn`], [`Runner::stopped_before_it_began`]), and
    /// a turn's end hands the next.
    pub(super) fn handed_unanswered(&self, row: &Thread, turn: &str) -> Option<String> {
        let view = self.transcripts.view(&row.id)?;
        let (sent_turn, message) = sent_parts(&view.sent);
        let waits = message.starts_with(AGAIN) || row.queued.iter().any(|queued| queued.id == message);
        (sent_turn == Some(turn) && !message.is_empty() && !view.turn_open && waits).then(|| message.to_owned())
    }

    /// A turn its node began by itself (a helper's run its parent started,
    /// a harness waking itself, a message given as the last turn ended, a
    /// cut turn run again), let in by the record, on a cloud sandbox's
    /// link: the record is told where it runs, as [`Self::dispatch`] tells
    /// it of a turn it sends (`hub.turn_started`, naming no node and the
    /// provider of that very link's sandbox, read with the link: a helper
    /// over its parent's link is in its parent's sandbox). Judged by the
    /// record as that is: the provider kept only where the thread's target
    /// allows it. Where the record refuses the placing (`hub::placement_gate`)
    /// it says why, and the caller ends the turn and stops it on the link
    /// rather than leave it running there: admission judges the same, so
    /// this is only ever a second line. Never for a thread that is not
    /// running: nothing to say then. Nor for a turn on a machine of the
    /// workspace, save one the record shows in a sandbox still, not placed
    /// itself yet (`turn_unsaid`): work the turn before left in its sandbox
    /// (`Thread::holds_work`) keeps that one there until the next is placed,
    /// and the thread was moved to the machine since. Told that machine, so
    /// its turn is never taken to run in the sandbox it left. And save one
    /// not placed itself yet that began in that machine's Isolated VM, where
    /// the hub last sent it a turn ([`Runner::sent_to_vm_of`]): told so, or a thread set
    /// to run on the machine meanwhile would be taken to run outside the VM.
    /// And save a contact's not placed itself yet: what began is the harness
    /// left up on the machine, where they may run no more. Passed over, it
    /// would be taken for the turn let in, and run it there.
    pub(super) async fn note_begun_on_link(&self, thread: &ThreadId) -> Result<(), String> {
        self.note_turn_on_link(thread, None).await
    }

    /// [`Self::note_begun_on_link`], only while the thread runs `of` (None:
    /// whichever it runs).
    pub(super) async fn note_turn_on_link(&self, thread: &ThreadId, of: Option<&pill_proto::TurnId>) -> Result<(), String> {
        let Some(view) = self.transcripts.view(thread) else { return Ok(()) };
        // What is noted as the thread's link is a sandbox's, let go of since or
        // not (`SandboxLinks::forget_expired` leaves its thread on it): its id is
        // never taken for a machine's.
        let (on, on_sandbox) = match (view.node, view.link) {
            (Some(node), _) => {
                let on_sandbox = self.outbox.is_sandbox_link(&node);
                (node, on_sandbox)
            }
            (None, Some(link)) => (link, true),
            (None, None) => return Ok(()),
        };
        if self.note_begun_on(thread, &on, on_sandbox, of).await? {
            self.note_ran_over(thread, &on);
        }
        Ok(())
    }

    /// Let run over the link of the thread it helps, that `link` is where
    /// `thread` last ran ([`crate::transcripts::ThreadView::last_host`]): no turn
    /// the hub sends would say so, and a hub started again tells by it a helper
    /// run there last from one noted there once
    /// ([`crate::sandbox_links::SandboxLinks::start`]).
    pub(super) fn note_ran_over(&self, thread: &ThreadId, link: &NodeId) {
        if self.sandbox_links.as_ref().is_some_and(|links| links.helper_link(thread).as_ref() == Some(link)) {
            self.transcripts.set(thread, Meta::LastHost(crate::transcripts::Host::Sandbox(link.clone())));
        }
    }

    /// [`Self::note_begun_on_link`], on `link`, a sandbox's or not (`on_sandbox`)
    /// as its caller knows it: one let go of since is never told as a machine.
    /// Only while the thread runs `of` (None: whichever it runs).
    /// Whether there was anything to tell of it: where it last ran is then its
    /// caller's to note ([`Self::note_ran_over`]).
    pub(super) async fn note_begun_on(&self, thread: &ThreadId, link: &NodeId, on_sandbox: bool, of: Option<&pill_proto::TurnId>) -> Result<bool, String> {
        let Some(row) = self.thread(thread).await.filter(|row| row.state == ThreadState::Running && (of.is_none() || row.turn.as_ref() == of)) else { return Ok(false) };
        let in_vm = self.sent_to_vm_of(thread, link);
        if !on_sandbox && !(row.turn_unsaid && (row.turn_in_sandbox || in_vm || row.contact_conversation())) {
            return Ok(false);
        }
        let Some(turn) = row.turn.clone() else { return Ok(false) };
        let (provider, sandbox_workspace) = match on_sandbox {
            true => self.placed_on_link(thread, &row, link).await,
            false => (None, None),
        };
        let at = match &provider {
            _ if !on_sandbox => begun_at(link, in_vm),
            Some(provider) => format!("sandbox:{provider}"),
            None => "sandbox".to_owned(),
        };
        let start = Command::HubTurnStarted(TurnStart {
            thread: thread.clone(),
            turn: turn.clone(),
            node: (!on_sandbox).then(|| link.clone()),
            harness: None,
            model: None,
            after: None,
            place: None,
            message: None,
            sandbox_provider: provider,
            sandbox_workspace,
            in_vm,
            node_begun: true,
        });
        // Keyed as the dispatch's own for the same turn and place: told
        // there already, it is answered as it was.
        match self.record.hub(format!("turn-started:{thread}:{turn}:{at}"), start).await {
            Ok(_) | Err(Rejected::IdReused { .. }) => Ok(true),
            Err(Rejected::Invalid { reason }) if placement_refusal(&reason).is_some() => {
                let on = if on_sandbox { "a sandbox link" } else { "a machine" };
                eprintln!("pill-hub: thread {thread}'s turn its node began on {on} may not run there ({reason}): it is ended and stopped");
                Err(placement_refusal(&reason).unwrap_or(&reason).to_owned())
            }
            Err(err) => {
                eprintln!("pill-hub: where thread {thread}'s turn its node began runs was not told: {err}");
                // A contact's that runs only isolated is never left running
                // where the record does not know it is.
                let of = row.clone();
                let held = self.record.read_fast(move |store| crate::targets::requires_isolation(store, &of)).await;
                match held.unwrap_or_else(|_| row.contact_conversation()) {
                    true => Err(format!("where it runs could not be told: {err}")),
                    false => Ok(true),
                }
            }
        }
    }

    /// Where what runs over the sandbox `link` for `row`'s thread runs: that
    /// sandbox's provider, read with the link (a helper over its parent's
    /// link is in its parent's sandbox), and the workspace it works in
    /// there. What the record is told of a turn its node began
    /// ([`TurnBegun`], [`Self::note_begun_on_link`]) and of the work its
    /// harness holds ([`Self::tell_holds_work`]), the record judging both.
    pub(super) async fn placed_on_link(&self, thread: &ThreadId, row: &Thread, link: &NodeId) -> (Option<pill_proto::SandboxProviderId>, Option<String>) {
        let Some(links) = &self.sandbox_links else { return (None, None) };
        // Where it works there, as [`Self::dispatch`] tells it of a turn it
        // sends, so a job may bring files back into it unasked: for a thread
        // given no folder running in a sandbox of its own, the workspace
        // recorded for the sandbox over this very link. A thread given a
        // folder works in that folder, never the workspace. A helper over
        // its parent's link works where that parent's running turn does:
        // told the workspace only when, as it begins, the parent's turn it
        // was asked for still runs and was itself told that very workspace.
        // That is checked once, here; the record (`job::turn_sandbox`)
        // walks the helper's parents again whenever one of its jobs pulls,
        // so the trust ends when the parent's turn ends. A parent given a
        // folder, a node or a place is told no workspace, so it never
        // widens its helper; a contact's conversation is left out by name
        // (`up.contact_conversation()` here, `takes_sandbox_workspace` in
        // the record), not by being told none. And so on down a helper's
        // own helpers.
        (links.provider_of_link(link), self.begun_sandbox_workspace(links, thread, row, link).await)
    }

    /// The workspace a turn begun on the sandbox `link` works in
    /// ([`Self::note_begun_on_link`]), failing closed: `None` for a thread
    /// given a folder, or no workspace recorded for the sandbox over `link`.
    /// A helper over another thread's link takes it only from its parent,
    /// asked for as a helper in a turn of it that still runs, not a
    /// contact's conversation, and was told that same workspace.
    async fn begun_sandbox_workspace(&self, links: &crate::sandbox_links::SandboxLinks, thread: &ThreadId, row: &Thread, link: &NodeId) -> Option<String> {
        if row.folder.as_deref().is_some_and(|f| !f.trim().is_empty()) {
            return None;
        }
        let ws = links.workspace_at(thread, link)?;
        if !links.helps_in_sandbox(thread) {
            return Some(ws);
        }
        let parent = row.parent.as_ref().filter(|p| p.parent_as == pill_proto::ParentAs::Helper)?;
        let of_turn = row.helper_of_turn.as_ref()?;
        let up = self.thread(&parent.thread).await?;
        if up.state != ThreadState::Running || up.turn.as_ref() != Some(of_turn) || up.contact_conversation() {
            return None;
        }
        let up_ws = up.turn_sandbox_workspace?;
        (pill_proto::sandbox_workspace_ok(&ws).as_deref() == Some(up_ws.as_str())).then_some(ws)
    }

    /// Whether `head`, refused for `thread`, is held through a line of the
    /// hub's own queued behind it: refused for where its target says it runs
    /// (`placement_refused`), parked for its cloud sandbox
    /// (`sandbox_parked`), its sandbox could not be started
    /// (`sandbox_start_refused`), or refused for what it runs on
    /// (`runs_refused`).
    pub(super) fn refusal_lasts(&self, thread: &ThreadId, head: &str) -> bool {
        [&self.placement_refused, &self.sandbox_parked, &self.sandbox_start_refused].iter().any(|marked| marked.get(thread).is_some_and(|marked| marked == head)) || self.runs_refused.get(thread).is_some_and(|runs| runs.head == head)
    }

    /// Lets go of what `thread` was refused, and with it any mark that the
    /// refusal was one for where its target says it runs, or its fence's:
    /// never left to read a later refusal of the same head, for another
    /// reason, as one that lasts (Review 1 M2).
    pub(super) fn unrefuse(&mut self, thread: &ThreadId) -> Option<String> {
        self.placement_refused.remove(thread);
        self.sandbox_parked.remove(thread);
        self.fenced_refused.remove(thread);
        self.sandbox_start_refused.remove(thread);
        self.runs_refused.remove(thread);
        self.refused.remove(thread)
    }

    /// Whether `thread`'s refused message is one refused for what the thread
    /// runs on (`runs_refused`).
    pub(super) fn runs_refusal_holds(&self, thread: &ThreadId) -> bool {
        self.refused.get(thread).is_some_and(|head| self.runs_refused.get(thread).is_some_and(|runs| runs.head == *head))
    }

    /// [`Runner::fail_turn`] for what the thread runs on: no harness named
    /// for it, or a model its harness may not run. Marked as lasting
    /// (`runs_refused`), as `kind`: only a change of that lets it run, never
    /// a node coming back.
    async fn refuse_runs(&mut self, thread: &ThreadId, message: &str, why: &str, kind: RunsRefusalKind) {
        let before = self.refused.get(thread).cloned();
        self.fail_turn(thread, message, why).await;
        // A held turn's run again is put back in the queue under another id,
        // and refused by that one ([`Runner::keep_unanswered_as`]).
        if let Some(head) = self.refused.get(thread).filter(|head| *head == message || before.as_ref() != Some(*head)).cloned() {
            self.runs_refused.insert(thread.clone(), RunsRefused { head, kind });
        }
    }

    /// `thread` lives on no machine now: its next turn is placed as a new
    /// thread's is. Where it last ran is noted first for one from before
    /// that was kept ([`ThreadView::last_host`]), which read as the machine
    /// it lived on: else its next machine, taken for the one that has it,
    /// would be handed a turn of a thread it never made.
    ///
    /// Nothing the server says of it is heard from here on, so what it said
    /// last is let go of now, as when a thread is placed somewhere new: work
    /// held in the background there (which kept its token served, and the
    /// record's row held), and slots still draining. Its token goes too, as
    /// when its node is unpaired: the server has a copy, which would be
    /// served again, with its new project's reach, once a turn of it runs
    /// anywhere. It is given another as that turn is sent.
    ///
    /// A turn still shown open there, one the server began by itself that
    /// the record kept out, is closed here, as its end is taken from the
    /// server no more: left open, it would hold back every turn after it.
    /// Nor is the refusal of it kept, so a thread that waits in the queue
    /// for that end is weighed again now ([`Runner::reweigh_after_refusal`]).
    ///
    /// Nor is a compaction of the hub's own there waited for
    /// ([`Runner::compaction_left`]). Whether a turn of the record's waited
    /// behind one, for the caller to dispatch.
    async fn lives_on_no_machine(&mut self, thread: &ThreadId) -> bool {
        let Some(view) = self.transcripts.view(thread) else { return false };
        let Some(node) = view.node else { return false };
        let waited = self.compaction_left(thread, &node);
        if self.busy.get(thread) == Some(&node) {
            self.busy.remove(thread);
        }
        if view.last_host.is_none() {
            self.transcripts.set(thread, Meta::LastHost(crate::transcripts::Host::Node(node.clone())));
        }
        self.transcripts.set(thread, Meta::NoNode);
        if view.turn_open {
            self.close_left_turn(thread);
        }
        self.tokens.clear_holds_work_for([thread]);
        self.slots_moved_away(thread);
        // Nor is its word taken any more of a call made there between turns:
        // it neither gives one up nor says one has its answer.
        self.tools.ops().node_gone(thread);
        // Nor is anything noted as given to a turn of it there: what one
        // was made ready with, and never sent, included.
        self.skill_grants.give(&node, thread, None, &[]);
        self.mcp_hub.give(&node, thread, None, None, &[]);
        // One not dropped from disk is said there, and dropped later.
        let _ = self.tokens.forget(thread);
        self.ask_again(thread);
        self.holds_work_clear_deferred.remove(thread);
        let at = format!("left-server:{}:{}", self.record.revision(), self.clock.now());
        self.tell_holds_work(thread, false, false, &at).await;
        let refused = self.refused_begun.get(thread).map(|refused| refused.started);
        if let Some(started) = refused.max(view.turn_open.then_some(view.started_seq)) {
            Box::pin(self.reweigh_after_refusal(thread, started)).await;
        }
        waited
    }

    /// Closes the turn `thread` shows open on a machine it no longer lives
    /// on, as one interrupted: nothing more of it is taken. It was none of
    /// the record's, which has no turn of it to end.
    pub(super) fn close_left_turn(&mut self, thread: &ThreadId) {
        self.transcripts.set(thread, left_turn());
    }

    /// What a move let go of on an Agent-Managed server (`let_go` of
    /// `thread.moved`): the thread moved, and each helper under it, that
    /// lived there ([`Runner::server_let_go`]).
    pub(super) async fn servers_let_go(&mut self, moved: &serde_json::Value) {
        for freed in moved["let_go"].as_array().into_iter().flatten().filter(|freed| freed["node"] == true) {
            let Some(thread) = freed["thread"].as_str().and_then(|id| ThreadId::parse(id).ok()) else { continue };
            self.server_let_go(&thread).await;
        }
    }

    /// `thread` let go of the Agent-Managed server it lived on, as the record
    /// says: it lives on no machine now, that server told to end it first
    /// ([`Runner::last_order`]), and what it was refused for is let go, so
    /// its next turn is placed afresh where its project runs. Said twice of
    /// one thread (by its move, and of itself), the second finds it on none.
    ///
    /// Only where one look at the record, now, says both that its row names
    /// that server no more and that the server refuses it. One placed again
    /// since (this event taken up behind that turn) keeps the machine it has,
    /// and so does one moved back before this was heard, which the server
    /// takes again. A record that cannot be read lets go of nothing and sends
    /// nothing: whatever is next to go there for the thread asks again
    /// ([`Runner::leave_refusing_server`]).
    pub(super) async fn server_let_go(&mut self, thread: &ThreadId) {
        let mut waited = false;
        if let Some(lives) = self.transcripts.view(thread).and_then(|view| view.node) {
            let (of, on) = (thread.clone(), lives.clone());
            let read = self
                .record
                .read_fast(move |store| {
                    let elsewhere = store.find::<Thread>(of.as_str())?.is_none_or(|row| row.node.as_ref() != Some(&on));
                    Ok(elsewhere && server_refuses_in(store, &of, &on)?)
                })
                .await;
            #[cfg(test)]
            let read = if prep_gate::fails(thread) { Err(crate::record::RecordError::Store("refused for a test".into())) } else { read };
            match read {
                Ok(true) => {
                    self.last_order(thread, &lives);
                    waited = self.lives_on_no_machine(thread).await;
                }
                Ok(false) => {}
                Err(err) => eprintln!("pill-hub: whether thread {thread} left its Agent-Managed server could not be read (asked again before anything is sent there): {err}"),
            }
        }
        self.unrefuse(thread);
        if waited {
            Box::pin(self.dispatch(thread, None, false)).await;
        }
    }

    /// The one order `server` is still sent of `thread`, which has left it:
    /// to end what it runs of it (its harness, and work that one left in the
    /// background). It carries the thread's id, which that server has, and
    /// nothing of where the thread went.
    ///
    /// Never `ArchiveThread`: the thread is not archived, and its node would
    /// mark its folder so, which keeps what is there for less long. Nor does
    /// `EndThread` take away a file it placed outside its folder
    /// (`unplace`): that stays.
    ///
    /// As best it can: a server away as the thread left it, one let go of
    /// elsewhere first ([`Runner::leave_refusing_server`]) and one left as
    /// the hub started ([`servers_let_go_at_start`]) are never told.
    fn last_order(&self, thread: &ThreadId, server: &NodeId) {
        let id = format!("end:{thread}:left:{}", self.record.revision());
        self.transcripts.send_after(server, &HubFrame::EndThread(ThreadOrder { id, thread: thread.clone() }));
    }

    /// Before an order is sent for `thread` to the machine it is noted to
    /// live on: whether none may be, the machine an Agent-Managed server
    /// that refuses its work ([`server_refuses_in`]). Fails closed: a record
    /// that cannot be read, or has no such thread, sends none. The server is
    /// let go of only where the record says the thread left it: its row
    /// gone, or naming that server no more, though it names another machine
    /// ([`Runner::server_let_go`]). Noted on none, one a compaction of it is
    /// still held on is asked of: that is let go of with it.
    pub(super) async fn leave_refusing_server(&mut self, thread: &ThreadId) -> bool {
        let noted = self.transcripts.view(thread).and_then(|view| view.node);
        let Some(node) = noted.or_else(|| self.compacting.get(thread).map(|compacting| compacting.node.clone())) else { return false };
        let (of, held_on) = (thread.clone(), node.clone());
        let read = self
            .record
            .read_fast(move |store| {
                let refuses = server_refuses_in(store, &of, &node)?;
                Ok((refuses, refuses && store.find::<Thread>(of.as_str())?.is_none_or(|row| row.node.as_ref() != Some(&node))))
            })
            .await;
        #[cfg(test)]
        let read = if prep_gate::fails(thread) { Err(crate::record::RecordError::Store("refused for a test".into())) } else { read };
        let (refuses, left) = read.unwrap_or((true, false));
        if left {
            self.lives_on_no_machine(thread).await;
            self.compaction_left(thread, &held_on);
        }
        refuses
    }

    /// Nothing of `thread` waits for somewhere to run any more: its turn
    /// has a node, or is over.
    pub(super) fn no_longer_waits(&mut self, thread: &ThreadId) {
        self.waiting.remove(thread);
        self.wait_why.remove(thread);
        self.waits_for_room.remove(thread);
    }

    /// Those of `places` whose machine could run a turn now, but for their
    /// room: connected, not withheld nor revoked, and reaching its work, as
    /// [`Runner::node_for`] takes one.
    fn places_up<'a>(&self, places: impl Iterator<Item = &'a (PlaceId, NodeId)>, withheld: &[NodeId], machines: &MachineReach) -> Vec<PlaceId> {
        let paired = self.keys.nodes();
        let mut up: Vec<PlaceId> = places
            .filter(|(_, node)| self.outbox.connected(node) && !withheld.contains(node) && machines.reaches(node) && paired.iter().any(|known| &known.id == node && !known.revoked))
            .map(|(place, _)| place.clone())
            .collect();
        up.sort();
        up
    }

    /// `thread`'s turn, its machine away, waits for room at `places` in the
    /// record's queue (`hub.turn_stranded`), in the order it had there, so
    /// nothing behind it takes that room first. The record weighs it at once,
    /// and says when it has some ([`limits::room_given`]). False where the
    /// record does not take it so: it waits for a node, as any turn does.
    async fn wait_for_room(&mut self, thread: &ThreadId, row: &Thread, places: Vec<PlaceId>) -> bool {
        let (Some(turn), Some(place)) = (row.turn.clone(), row.place.clone()) else { return false };
        let id = format!("turn-stranded:{thread}:{turn}:{}:{}", self.clock.now(), self.chunked.preps.generation);
        let told = self.record.hub(id, Command::HubTurnStranded(pill_proto::command::TurnStranded { thread: thread.clone(), turn, place, places })).await;
        match told.map(|applied| applied.output) {
            Ok(Output::Done) => {
                self.waits_for_room.insert(thread.clone());
                true
            }
            // Moved in the record since it was read: looked at again as it
            // is now.
            Ok(_) => {
                self.later(PREP_LOOK_AGAIN, Msg::PlaceAgain { thread: thread.clone() });
                false
            }
            Err(why) => {
                eprintln!("pill-hub: thread {thread}'s turn could not wait in the queue for room: {why}");
                false
            }
        }
    }

    /// A turn placed where the record refuses it (`hub::placement_gate`):
    /// nothing waits for it any more, and it ends failed with why, its
    /// message still queued, refused until something changes.
    pub(super) async fn refuse_placing(&mut self, thread: &ThreadId, message: &str, why: &str) {
        self.no_longer_waits(thread);
        self.sandbox_said.remove(thread);
        self.lease_wait_said.remove(thread);
        self.openings.remove(message);
        self.fail_turn(thread, message, why).await;
    }

    /// A turn placed in a cloud sandbox its thread was moved off meanwhile, to
    /// a machine or another provider's sandbox
    /// ([`pill_record::MOVED_OFF_SANDBOX`]), nothing of it sent: it ends
    /// Interrupted, with no notice and its message not refused
    /// ([`Refusal::Quiet`]), so the thread asks for a turn again as that end
    /// is heard and is let in where it runs now. Once for a message: `false`,
    /// with nothing done, where that was tried for it already, and for a held
    /// turn's run again, whose message has left the queue and has tries of its
    /// own. The caller then refuses it, so none is placed again without end.
    pub(super) async fn place_moved_off(&mut self, thread: &ThreadId, message: &str, why: &str) -> bool {
        let held = self.in_flight.get(thread).is_some_and(|flight| flight.held && message.starts_with(AGAIN));
        if held || self.moved_off_retried.get(thread).is_some_and(|tried| tried == message) {
            return false;
        }
        self.moved_off_retried.insert(thread.clone(), message.to_owned());
        self.no_longer_waits(thread);
        self.sandbox_said.remove(thread);
        self.lease_wait_said.remove(thread);
        self.openings.remove(message);
        self.fail_turn_as(thread, message, why, Refusal::Quiet).await;
        true
    }

    /// Notes the node whose Isolated VM `thread`'s turn is sent to, or that
    /// it is sent to none ([`ThreadView::sent_to_vm`]); written only as it
    /// changes.
    pub(super) fn note_sent_to_vm(&self, thread: &ThreadId, node: Option<&NodeId>) {
        let known = self.transcripts.view(thread).and_then(|view| view.sent_to_vm);
        if known.as_deref() != node {
            self.transcripts.set(thread, Meta::SentToVm(node.cloned()));
        }
    }

    /// Whether the hub last sent `thread` a turn in `node`'s Isolated VM
    /// ([`ThreadView::sent_to_vm`]), so one that node begins by itself runs
    /// there too.
    pub(super) fn sent_to_vm_of(&self, thread: &ThreadId, node: &NodeId) -> bool {
        self.transcripts.view(thread).and_then(|view| view.sent_to_vm).as_deref() == Some(node)
    }

    /// Says a handoff's `entry` into `thread`'s transcript under `key`, on
    /// `node`, behind everything handed to it before: only a node that takes
    /// the hub's handoffs is ever sent one (it says `thread_entry` too), as
    /// its connection `link` says. `pinned`: on that connection alone, for
    /// what is said with a turn being handed on it: it goes with what makes
    /// the thread there, or not at all, never ahead of that to a newer one.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn say_handoff(&self, node: &NodeId, (conn, speaks): Link, pinned: bool, thread: &ThreadId, key: &str, open: bool, entry: pill_proto::transcript::EntryBody) {
        if !speaks.cross_harness {
            return;
        }
        let id = format!("thread-entry:{thread}:{key}:{}.{}", self.clock.now(), HANDOFF_ENTRY_NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        let frame = HubFrame::ThreadEntry(pill_proto::wire::ThreadEntryOrder { id, thread: thread.clone(), key: key.to_owned(), open, entry });
        match pinned {
            true => self.transcripts.send_after_on(node, conn, &frame),
            false => self.transcripts.send_after(node, &frame),
        }
    }

    /// The thread's pending handoff settles: done, once the new harness
    /// took its turn and made progress there (or the turn completed);
    /// failed otherwise (refused, its sign-in failed, its session never
    /// started, stopped before it wrote anything), its message kept at
    /// the head of the queue by the turn's own end, unless it was stopped. Said once, on the node
    /// or link its running entry was said on; nothing when none is pending.
    /// Failed, the hub notes the thread as running where it ran before
    /// (only while its note still says this handoff's target: a newer one
    /// is never clobbered), so its next try is a handoff again and its
    /// history is sent again.
    pub(super) fn settle_handoff(&mut self, thread: &ThreadId, done: bool) {
        self.settle_handoff_on(thread, done, None);
    }

    /// [`Runner::settle_handoff`], as a turn is handed on a connection of a
    /// node's (`handing`): said there, on that connection alone, where the
    /// node is the one its running entry was said on.
    pub(super) fn settle_handoff_on(&mut self, thread: &ThreadId, done: bool, handing: Option<(&NodeId, Link)>) {
        let Some(mut pending) = self.handoffs.remove(thread) else { return };
        let moved = if done {
            pending.go(crate::handoff::Phase::Accepted);
            pending.go(crate::handoff::Phase::Active)
        } else {
            pending.go(crate::handoff::Phase::Failed)
        };
        if !moved {
            return;
        }
        handoff_settled_told(thread, &pending, done, self.transcripts.view(thread).and_then(|view| view.context_used));
        if done {
            if self.transcripts.view(thread).is_some_and(|view| view.handoff_owed) {
                self.transcripts.set(thread, Meta::HandoffOwed(false));
            }
        } else {
            let still_target = self.transcripts.runs_on_harness(thread).is_some_and(|noted| !harness_moved(Some(noted.as_str()), &pending.to_harness));
            if still_target {
                self.transcripts.runs_on(thread, pending.from_harness.clone(), pending.from_model.clone());
            }
            self.handoff_refused.insert(thread.clone());
            // A same-harness try that failed: what its fresh session was
            // opened with is gone with it, so the next try opens it whole.
            let same_harness = pending.from_harness.as_deref().is_some_and(|from| !harness_moved(Some(from), &pending.to_harness));
            if same_harness {
                if let Some(view) = self.transcripts.view(thread).filter(|view| !view.opening.is_empty()) {
                    self.transcripts.set(thread, Meta::Opening { digest: String::new(), at: view.last_seq });
                }
            }
        }
        // Its node away: its entry stays running there until a later turn's
        // end sweeps it, by what came after it ([`Runner::handoff_turn_ended`]).
        let pinned = handing.filter(|(node, _)| **node == pending.node).map(|(_, link)| link);
        let Some(link) = pinned.or_else(|| self.outbox.link(&pending.node)).filter(|(_, speaks)| speaks.cross_harness) else {
            self.handoffs_swept.remove(thread);
            return;
        };
        self.say_handoff(&pending.node, link, pinned.is_some(), thread, &pending.key(), false, pending.settled(done));
    }

    /// The NH-3 fields of a handoff the dispatch compiled (`payload`): the
    /// thread's version, the last piece the slot it leaves saw and what it
    /// used, and whether it may be left draining. The version to weigh a
    /// native resume at, where one may be ([`Runner::delta_resume`]).
    #[inline(never)]
    pub(super) fn nh3_fill(&self, payload: &mut pill_proto::wire::HandoffPayload, row: &Thread, drains_here: bool, covered: u64, used: Option<u64>, shrinks: bool) -> Option<u32> {
        let version = pill_proto::ThreadVersion::current(&row.versions);
        payload.thread_version = version;
        // What the slot it leaves saw: through its last turn's end, never
        // what the hub wrote after it (Review 1 M7), which a resume of it
        // is told as part of what came since.
        payload.through_seq = covered;
        payload.from_used_tokens = used;
        // Said draining only once its lease is demoted ([`Runner::slot_token`]).
        payload.drains = false;
        (drains_here && !shrinks).then_some(version)
    }

    /// The token a turn of `thread` runs on at a node that keeps slots
    /// draining (NH-3): its slot's own lease, pinned to the harness and the
    /// generation it runs at, so a turn moved to another harness by any
    /// road (a handoff, a role's change, a fallback) asks the model as that
    /// harness alone. A handoff that leaves a slot behind turns its lease
    /// draining first, in place: the process there may still finish work as
    /// its own harness. The handoff says it drains only where a lease was
    /// demoted (Review 1 M3): a process on the thread's own token (warm from
    /// before) is never left draining unleased. Refused (an ended thread, a
    /// stale generation): the turn is not sent at all (Review 1 M2).
    /// `session_generation`: the thread's now, kept with the slot it leaves.
    #[inline(never)]
    pub(super) fn slot_token(&mut self, thread: &ThreadId, node: &NodeId, handoff: Option<&mut pill_proto::wire::HandoffPayload>, harness: &str, session_generation: u64) -> Result<String, String> {
        let generation = handoff.as_ref().map(|payload| payload.generation);
        if let Some(payload) = handoff {
            let leaves = payload.from_slot.clone().filter(|from| *from != payload.to_slot);
            if let Some(from_slot) = leaves {
                let demoted = self.tokens.demote_slot_to_draining(thread, &from_slot, crate::tokens::DRAIN_LEASE_TTL);
                payload.drains = demoted > 0;
                if demoted > 0 {
                    // Its lease lapses at its time even with nothing said
                    // of it (Review 1 P2-4).
                    self.later(crate::tokens::DRAIN_LEASE_TTL + Duration::from_secs(1), Msg::LeasesLapse { thread: thread.clone() });
                }
                let left = crate::handoff::LeftSlot {
                    node: node.clone(),
                    harness: payload.from_harness.clone().unwrap_or_default(),
                    version: payload.thread_version,
                    through_seq: payload.through_seq,
                    used_tokens: payload.from_used_tokens,
                    left_at: self.clock.now(),
                    session_generation,
                };
                let left = left_again(self.left_slots.get(thread).and_then(|slots| slots.get(&from_slot)), left);
                // The node is told the same: it resumes the slot only from the
                // very piece it was left at.
                payload.through_seq = left.through_seq;
                payload.from_used_tokens = left.used_tokens;
                self.transcripts.keep_left_slot(thread, Some(&from_slot), Some(left.clone()));
                self.left_slots.entry(thread.clone()).or_default().insert(from_slot, left);
            }
        }
        let slot = pill_proto::wire::foreground_slot(harness);
        let lease = self.tokens.foreground_lease(thread, &slot, generation, harness, self.clock.now())?;
        // The slot it takes is the foreground: no resume of it is weighed
        // again until it is left once more.
        self.forget_left_slot(thread, &slot);
        // A handoff turned one lease draining, revoked another or took one
        // up again: what the gateway holds of the thread's tokens is asked
        // again.
        if generation.is_some() {
            self.ask_again(thread);
        }
        Ok(lease)
    }

    /// `thread`'s session `from` ended as a turn started another harness
    /// afresh, telling and taking no rotation: a slot left in it is as good to
    /// go back to as before, so it is kept with the session after it. One left
    /// before a rotation or a clear was done keeps the session it was left in,
    /// and is resumed no more ([`crate::handoff::rotated_since`]).
    fn left_slots_go_on(&mut self, thread: &ThreadId, from: u64) {
        let Some(slots) = self.left_slots.get_mut(thread) else { return };
        for (slot, left) in slots.iter_mut().filter(|(_, left)| left.session_generation == from) {
            left.session_generation = from + 1;
            self.transcripts.keep_left_slot(thread, Some(slot), Some(left.clone()));
        }
    }

    /// No resume of `thread`'s slot `slot` is weighed any more (NH-3).
    pub(super) fn forget_left_slot(&mut self, thread: &ThreadId, slot: &str) {
        if self.left_slots.get_mut(thread).is_some_and(|left| left.remove(slot).is_some()) {
            self.transcripts.keep_left_slot(thread, Some(slot), None);
        }
    }

    /// No resume of any slot `thread` left is weighed any more (NH-3).
    pub(super) fn forget_left_slots(&mut self, thread: &ThreadId) {
        if self.left_slots.remove(thread).is_some() {
            self.transcripts.keep_left_slot(thread, None, None);
        }
    }

    /// The thread is placed somewhere new, or its node went for good (NH-3):
    /// what a slot of it still drained where it ran goes, its leases revoked
    /// now, and is kept to be said lost in its transcript (spec B.4/D.1,
    /// Review 2 P2-8b) once a node that holds the thread can hear it
    /// ([`Runner::say_lost_drains`]); no slot it left there is resumed.
    #[inline(never)]
    pub(super) fn slots_moved_away(&mut self, thread: &ThreadId) {
        let gone = self.tokens.revoke_draining(thread);
        if !gone.is_empty() {
            self.ask_again(thread);
            let at = self.clock.now();
            self.pending_lost_drains.entry(thread.clone()).or_default().extend(gone.into_iter().map(|(slot, harness)| LostDrain { slot, harness, at, said_on: None }));
        }
        self.forget_left_slots(thread);
    }

    /// `node` is back (Review 2 P2-8b): what [`Runner::slots_moved_away`]
    /// kept of the threads it holds is said lost there; where it keeps slots
    /// draining, a moment on, past the slots it says it still has
    /// ([`Runner::on_draining_slots`] takes those back).
    #[inline(never)]
    pub(super) fn lost_drains_node_up(&mut self, node: &NodeId) {
        if self.draining_nodes.contains(node) {
            if !self.pending_lost_drains.is_empty() {
                self.later(LOST_DRAINS_GRACE, Msg::LostDrainsDue { node: node.clone() });
            }
        } else {
            self.say_lost_drains_on(node);
        }
    }

    /// [`Runner::say_lost_drains`] for each thread `node` holds and has made.
    #[inline(never)]
    pub(super) fn say_lost_drains_on(&mut self, node: &NodeId) {
        let here: Vec<ThreadId> = self.pending_lost_drains.keys().filter(|thread| self.transcripts.view(thread).is_some_and(|view| view.created && view.runner().as_ref() == Some(node))).cloned().collect();
        for thread in here {
            self.say_lost_drains(&thread, node, None);
        }
    }

    /// What [`Runner::slots_moved_away`] kept of `thread` is said lost on
    /// `node`, which holds it now and has it made: each slot once, under a
    /// key of its own, so one said again is said in place. `handing`: with
    /// a turn being handed on that connection, on it alone. Kept then until
    /// the node takes the turn ([`Runner::lost_drains_taken`]), so one lost
    /// with the connection is said on the next. Kept too while the node is
    /// away or takes none (an older one).
    #[inline(never)]
    pub(super) fn say_lost_drains(&mut self, thread: &ThreadId, node: &NodeId, handing: Option<Link>) {
        if !self.pending_lost_drains.contains_key(thread) {
            return;
        }
        let Some(link) = handing.or_else(|| self.outbox.link(node)).filter(|(_, speaks)| speaks.cross_harness) else { return };
        let Some(mut gone) = self.pending_lost_drains.remove(thread) else { return };
        for lost in gone.iter_mut().filter(|lost| lost.said_on != Some(link.0)) {
            let text = format!("{} · {} · {} · lost: the thread moved to another place, or its node went, while it drained", pill_proto::wire::DRAINED_NOTE_HEAD, lost.harness, lost.slot);
            let key = format!("drain-lost:{}:{}", lost.slot, lost.at);
            self.say_handoff(node, link, handing.is_some(), thread, &key, false, pill_proto::transcript::EntryBody::Note { text, divider: None });
            lost.said_on = handing.map(|(conn, _)| conn);
        }
        gone.retain(|lost| lost.said_on.is_some());
        if !gone.is_empty() {
            self.pending_lost_drains.insert(thread.clone(), gone);
        }
    }

    /// The node took `thread`'s turn: what was said lost with it, ahead of
    /// it on the same connection, reached it.
    #[inline(never)]
    pub(super) fn lost_drains_taken(&mut self, thread: &ThreadId) {
        if let Some(gone) = self.pending_lost_drains.get_mut(thread) {
            gone.retain(|lost| lost.said_on.is_none());
            if gone.is_empty() {
                self.pending_lost_drains.remove(thread);
            }
        }
    }

    /// A native resume of `thread`'s slot `to_slot` on `node` (NH-3), where
    /// the hub left that slot there a short detour ago: what came after it
    /// was left, its drift, and the bounds the node checks again against its
    /// own checkpoint. None anywhere else (another node, an edit since, too
    /// many turns or tokens or too long since, past its window, or a resume
    /// of it its harness already refused), the handoff then carrying the
    /// whole conversation alone.
    ///
    /// With it, the session it takes up again where that slot still drains
    /// ([`LiveSlot`]). With a rotation pending that this turn takes
    /// (`rotates`, [`crate::session_rotation::takes_pending`]) only such a one
    /// is: what it runs in the background is never cut off for a rotation,
    /// which waits. Any other was left before the fresh session asked for
    /// since, so it is not resumed: the thread starts afresh, as asked.
    ///
    /// Neither is once a rotation or a clear was done elsewhere since it was
    /// left ([`crate::handoff::rotated_since`], `session_generation` the
    /// thread's now): nothing waits any more, and its session holds what the
    /// thread's fresh one was started without.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn delta_resume(&self, thread: &ThreadId, node: &NodeId, to_slot: &str, version: u32, last: u64, versions: &[pill_proto::ThreadVersion], caps: &crate::handoff::TargetCaps, session_generation: u64, rotates: bool) -> Option<(pill_proto::wire::DeltaResume, Option<LiveSlot>)> {
        let left = self.left_slots.get(thread)?.get(to_slot)?.clone();
        // A slot still draining there is taken up again live, never started
        // beside itself: what came since is all it is told, however long the
        // detour, on the same node and version.
        let live = self.tokens.slot_is_draining(thread, to_slot);
        if !live && (rotates || self.resume_refused.contains(&(thread.clone(), to_slot.to_owned()))) {
            return None;
        }
        let (transcripts, id, versions_owned, from) = (self.transcripts.clone(), thread.clone(), versions.to_vec(), left.through_seq);
        let delta = tokio::task::spawn_blocking(move || crate::handoff::delta_from(&transcripts, &id, &versions_owned, from, last)).await.ok()?.ok()??;
        // A live slot's detour is never bounded by turns or time (its
        // session runs on), but always by its window (Review 1 P2-5c).
        let budget = crate::handoff::resume_window(caps);
        let refused = if crate::handoff::rotated_since(&left, session_generation) {
            Some(crate::handoff::ROTATED_SINCE)
        } else if live {
            if &left.node != node || left.version != version {
                Some("another node or version")
            } else if left.used_tokens.unwrap_or(0).saturating_add(delta.tokens) > budget {
                Some("over its window")
            } else {
                None
            }
        } else {
            crate::handoff::delta_refusal(&left, node, version, session_generation, self.clock.now(), &delta, left.used_tokens, caps)
        };
        if let Some(why) = refused {
            eprintln!("pill-hub: thread {thread}'s slot {to_slot} is not resumed natively ({why}): it is given the whole conversation");
            return None;
        }
        let resume = pill_proto::wire::DeltaResume {
            from_seq: left.through_seq,
            expected_version: version,
            expected_fingerprint: String::new(),
            intervening_turns: delta.turns,
            delta_tokens: delta.tokens,
            budget_tokens: budget,
            text: delta.text,
            drift: delta.drift,
        };
        Some((resume, live.then_some(LiveSlot { used: left.used_tokens })))
    }

    /// A turn of `thread` ended `how`: the handoff sent with it settles
    /// ([`Runner::settle_handoff`]), by what its new harness wrote since it
    /// was dispatched: done once it completed, or once it wrote anything of
    /// its own (even where its node's word that it took the turn was lost on
    /// a reconnect). Its node's word that it took the turn is not enough:
    /// stopped before its harness wrote anything, no session there may hold
    /// the history, and the start says the harness it was meant for, so only
    /// `runs_on`, put back, has the next turn carry it again. With none
    /// pending, any handoff entry of the thread its transcript still shows
    /// running is closed ([`Runner::sweep_orphan_handoffs`]). A turn that
    /// ended well or was stopped ends a run once more after an overflow.
    pub(super) async fn handoff_turn_ended(&mut self, thread: &ThreadId, turn: Option<&pill_proto::TurnId>, how: HowEnded) {
        // A turn that completed: its target took what it was given, so the
        // floor a refusal set is over. One that completed or was stopped:
        // its message's run once more is over with it.
        if how == HowEnded::Completed {
            self.handoff_overflow.remove(thread);
        }
        if matches!(how, HowEnded::Completed | HowEnded::Interrupted) {
            self.handoff_retried.remove(thread);
        }
        // A brief still being written for a turn that ended (stopped while
        // it waited) is waited for no longer.
        if matches!(self.handoff_briefs.get(thread), Some(crate::handoff::BriefState::Distilling { .. })) {
            self.handoff_briefs.remove(thread);
        }
        let pending = self.handoffs.get(thread).filter(|pending| pending.turn.is_none() || pending.turn.as_ref() == turn).map(|pending| pending.dispatched_seq);
        if let Some(after) = pending {
            let progressed = how != HowEnded::Completed && {
                let (transcripts, id) = (self.transcripts.clone(), thread.clone());
                tokio::task::spawn_blocking(move || transcripts.read(&id, after, 2_000, false).map(|pieces| crate::handoff::progressed(&pieces)).unwrap_or(false)).await.unwrap_or(false)
            };
            self.settle_handoff(thread, how == HowEnded::Completed || progressed);
            return;
        }
        if !self.handoffs_swept.contains(thread) {
            self.sweep_orphan_handoffs(thread, None).await;
        }
    }

    /// Closes any handoff entry of `thread` its transcript still shows
    /// running with no handoff of this run pending ([`crate::handoff::orphans`]):
    /// said on the sandbox link it runs over now, else its node. Once per
    /// thread in a run of the hub, and only once said: with its node away,
    /// or its transcript unread, it is looked at again at a later turn's
    /// end. Only what it wrote since it was last found with none open is
    /// looked at ([`crate::transcripts::HandoffLook::of`]), and cheaply
    /// first, so a thread that never moved harness is never read whole for
    /// it; found with none open again, that is kept. `handing`:
    /// as a turn is handed on that connection of its node's, said on it
    /// alone.
    pub(super) async fn sweep_orphan_handoffs(&mut self, thread: &ThreadId, handing: Option<(&NodeId, Link)>) {
        let Some(view) = self.transcripts.view(thread) else { return };
        let Some(node) = view.link.clone().or_else(|| view.node.clone()) else { return };
        let pinned = handing.filter(|(on, _)| **on == node).map(|(_, link)| link);
        let Some(link) = pinned.or_else(|| self.outbox.link(&node)).filter(|(_, speaks)| speaks.cross_harness) else { return };
        // Written nothing since it was found with none open: nothing to read.
        let mut open = Vec::new();
        if let Some(look) = crate::transcripts::HandoffLook::of(thread, &view) {
            let transcripts = self.transcripts.clone();
            let looked = tokio::task::spawn_blocking(move || transcripts.orphan_handoffs(&[look], || false)).await.unwrap_or_default();
            let Some(looked) = looked.into_iter().next() else { return };
            open = looked.open;
            if open.is_empty() && self.transcripts.view(thread).is_some_and(|view| view.last_seq == looked.through) {
                self.transcripts.set(thread, Meta::HandoffSwept(looked.through));
            }
        }
        // As a turn is handed, where it runs is noted already: what an
        // earlier try noted is no longer there to put back.
        if handing.is_none() {
            self.put_back_orphaned(thread, &open);
        }
        self.settle_orphan_handoffs(thread, &node, link, pinned.is_some(), open);
    }

    /// The hub notes `thread` as running where it ran before the handoffs in
    /// `open` (as a sweep found them, oldest first) that settle failed, as
    /// [`Runner::settle_handoff`] does for one of this run: what those noted
    /// at their dispatch is kept on disk, past the restart that lost them.
    /// Only while the note still says that handoff's target. Newest first, so
    /// a chain of them goes back to where the thread last got anywhere.
    pub(super) fn put_back_orphaned(&self, thread: &ThreadId, open: &[(u64, pill_proto::transcript::EntryBody)]) {
        use pill_proto::transcript::{EntryBody, HandoffEnd, Progress};
        for (_, settled) in open.iter().rev() {
            let EntryBody::Handoff { state: Progress::Failed, from: HandoffEnd::Model { model, harness: Some(from), .. }, to: HandoffEnd::Model { harness: Some(to), .. }, .. } = settled else { return };
            let still_target = self.transcripts.runs_on_harness(thread).is_some_and(|noted| !harness_moved(Some(noted.as_str()), to));
            if !still_target {
                return;
            }
            self.transcripts.runs_on(thread, Some(from.clone()), Some(model.clone()).filter(|model| !model.is_empty()));
        }
    }

    /// [`Runner::put_back_orphaned`] for a turn of `thread` about to be
    /// handed `message` in `harness`, where no sweep has looked at the thread
    /// in this run yet (its node was away as that turn ended, or it is handed
    /// before its node's sweep comes to it): without it the turn would go on
    /// in the new harness, which was given nothing of the conversation.
    /// Nothing is said here: the sweep the turn's own dispatch makes closes
    /// the entry. Nothing is read unless the hub's note names `harness`
    /// already, the turn a handoff in any case where it does not.
    ///
    /// Whether the turn is held instead ([`Runner::hold_for_pieces`]): a
    /// handoff looks to have got nowhere, and its node, still connected, said
    /// it wrote more than has come ([`Runner::holds_all`]), as just after it
    /// is back. The rest may say it got somewhere, and put back then, its
    /// harness would be given the conversation it has again. Waited for only
    /// so long: past that it is put back all the same, since a conversation
    /// given twice is better than one its harness never had. Not held, it
    /// waits for its node no longer, whatever its dispatch waits for next
    /// (a handoff's brief, above all): a stop then ends that wait, not this.
    pub(super) async fn put_back_before_dispatch(&mut self, thread: &ThreadId, message: &str, harness: &str) -> bool {
        let held = self.put_back_or_hold(thread, message, harness).await;
        if !held && self.signin_held.get(thread).is_some_and(|held| held.hold == HoldFor::Pieces) {
            self.signin_held.remove(thread);
        }
        held
    }

    /// [`Runner::put_back_before_dispatch`], but for a wait that is over.
    async fn put_back_or_hold(&mut self, thread: &ThreadId, message: &str, harness: &str) -> bool {
        if self.handoffs_swept.contains(thread) || self.handoffs.contains_key(thread) {
            return false;
        }
        if !self.transcripts.runs_on_harness(thread).is_some_and(|noted| !harness_moved(Some(noted.as_str()), harness)) {
            return false;
        }
        let Some(look) = self.transcripts.view(thread).filter(|view| !view.turn_open).and_then(|view| crate::transcripts::HandoffLook::of(thread, &view)) else { return false };
        // Pieces taken and not written yet may say it got somewhere.
        if self.transcripts.unwritten(thread) {
            let _ = tokio::time::timeout(PULSE_FLUSH_MOST, self.transcripts.flush()).await;
        }
        // Asked before the read: what comes during it may not be in it.
        let behind = self.transcripts.view(thread).is_some_and(|view| self.more_to_come(thread, &view));
        let transcripts = self.transcripts.clone();
        let looked = tokio::task::spawn_blocking(move || transcripts.orphan_handoffs(&[look], || false)).await.unwrap_or_default();
        let Some(looked) = looked.first() else { return false };
        let nowhere = matches!(looked.open.last(), Some((_, pill_proto::transcript::EntryBody::Handoff { state: pill_proto::transcript::Progress::Failed, .. })));
        if nowhere && behind && self.hold_for_pieces(thread, message) {
            return true;
        }
        self.put_back_orphaned(thread, &looked.open);
        false
    }

    /// Whether pieces of `thread` its node said it wrote are on their way
    /// here: not all held ([`Runner::holds_all`]), none given up on
    /// ([`stops_at_a_gap`]), and what runs the thread connected to send them:
    /// the sandbox link it runs over now, else its node.
    fn more_to_come(&self, thread: &ThreadId, view: &ThreadView) -> bool {
        !self.holds_all(thread, view) && !stops_at_a_gap(view) && view.link.as_ref().or(view.node.as_ref()).is_some_and(|on| self.outbox.connected(on))
    }

    /// What a sweep of `thread` found still running (`open`, each settled by
    /// what came after it) is said so on `node`, and the thread is swept.
    pub(super) fn settle_orphan_handoffs(&mut self, thread: &ThreadId, node: &NodeId, link: Link, pinned: bool, open: Vec<(u64, pill_proto::transcript::EntryBody)>) {
        self.handoffs_swept.insert(thread.clone());
        // One settled done gave its fresh session the projected history: a
        // same-harness handoff's debt is paid (NH-2 R2 note #3).
        let done = open.iter().any(|(_, settled)| matches!(settled, pill_proto::transcript::EntryBody::Handoff { state: pill_proto::transcript::Progress::Done, .. }));
        if handoff_debt_paid(self.transcripts.view(thread).is_some_and(|view| view.handoff_owed), false, done) {
            self.transcripts.set(thread, Meta::HandoffOwed(false));
        }
        for (generation, settled) in open {
            self.say_handoff(node, link, pinned, thread, &format!("handoff:{generation}"), false, settled);
        }
    }

    /// Whether a same-harness switch to `model` (from the model the thread
    /// was last started on) is past what its session takes in place (Tier
    /// 0): its last reported use above [`crate::handoff::SHRINK_GUARD_PERCENT`]
    /// of the new model's usable window.
    /// A thread owed its projected history from a same-harness handoff
    /// that has not settled done ([`crate::transcripts::ThreadView::handoff_owed`])
    /// is, whatever its fresh session now says it used.
    pub(super) fn shrinks_in_place(&self, thread: &ThreadId, model: Option<&str>, used: Option<u64>, caps: &crate::handoff::TargetCaps) -> bool {
        if self.transcripts.view(thread).is_some_and(|view| view.handoff_owed) {
            return true;
        }
        let Some(model) = model.map(str::trim).filter(|model| !model.is_empty()) else { return false };
        let moved = self.transcripts.runs_on_model(thread).is_some_and(|noted| noted != model);
        moved && used.is_some_and(|used| crate::handoff::shrinks(used, caps))
    }

    /// How a handoff of `thread` to `harness`/`model` is tightened now: in
    /// tenths of its budget and the tier it starts from. Only once its
    /// target refused one as too long ([`crate::handoff::Overflow`]): kept
    /// for every try to that target until a turn there completes; one to
    /// another target is a retarget, and forgets it.
    pub(super) fn handoff_tightened(&mut self, thread: &ThreadId, harness: &str, model: Option<&str>) -> (u64, pill_proto::transcript::HandoffMode) {
        let untouched = (10, pill_proto::transcript::HandoffMode::Verbatim);
        let Some(overflow) = self.handoff_overflow.get(thread) else { return untouched };
        if harness_moved(Some(overflow.to_harness.as_str()), harness) || overflow.to_model.as_deref() != model {
            self.handoff_overflow.remove(thread);
            return untouched;
        }
        (overflow.tighten_tenths, overflow.floor)
    }

    /// Holds a turn whose handoff needs a distilled brief nothing has
    /// written yet: the brief is written off the runner's loop (held to
    /// the thread's reach and to [`crate::handoff::DISTILL_WITHIN`]) and
    /// kept beside the transcript, and the turn is handed again once it is
    /// (or could not be: then it steps down to a recovery packet, never
    /// waiting again for the same one). True: held. Read as the turn's own
    /// dispatch decides below whether it is a handoff at all.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn handoff_brief_held(&mut self, thread: &ThreadId, row: &Thread, message: &QueuedMessage, (takes_handoff, in_sandbox, by_path, reads_only, host_moved): (bool, bool, bool, bool, bool), runs: &Runs, workspace: Option<&Workspace>, accounts: &[pill_proto::Account], models: &[pill_proto::Model], opening_tokens: u64) -> bool {
        let Some(harness) = runs.harness.clone().or_else(|| self.config.harness.clone()) else { return false };
        // One being written waits, unless it is for another version or
        // target (an edit, a retarget since) or past its deadline: then it
        // is let go, and what it would have been is never waited for again.
        if let Some(crate::handoff::BriefState::Distilling { key, since, to_harness, to_model }) = self.handoff_briefs.get(thread) {
            let stale = key.version != pill_proto::ThreadVersion::current(&row.versions) || harness_moved(Some(to_harness.as_str()), &harness) || to_model.as_deref() != runs.model.as_deref();
            if stale {
                self.handoff_briefs.remove(thread);
            } else if since.elapsed() > crate::handoff::DISTILL_WITHIN + crate::handoff::DISTILL_SLACK {
                eprintln!("pill-hub: thread {thread}'s handoff brief never came back: it carries a recovery packet");
                let key = *key;
                self.handoff_briefs.insert(thread.clone(), crate::handoff::BriefState::Written(key, None));
            } else {
                return true;
            }
        }
        // Nor for a turn that moves the thread to another machine or
        // sandbox (Thread Mobility): its conversation goes there whole.
        if !takes_handoff || host_moved || crate::versions::begins(row, &message.id).is_some() || (in_sandbox && self.sandbox_links.as_ref().is_some_and(|links| links.needs_carryover(thread))) {
            return false;
        }
        // A read-only thread moving to a harness that cannot hold it so is
        // refused by its node: nothing is distilled for it.
        if reads_only && !pill_proto::api::holds_read_only(&harness) {
            return false;
        }
        let view = self.transcripts.view(thread).unwrap_or_default();
        if view.last_seq == 0 {
            return false;
        }
        let started_in = self.started_in(thread).await;
        let noted = self.transcripts.runs_on_harness(thread);
        let caps = handoff_caps(&harness, runs.model.as_deref(), runs.source.as_deref(), workspace, accounts, models);
        let other = harness_moved(noted.as_deref(), &harness) || harness_moved(started_in.as_deref(), &harness);
        let shrinks = !other && !row.holds_work && self.shrinks_in_place(thread, runs.model.as_deref(), view.context_used, &caps);
        if !other && !shrinks {
            return false;
        }
        let (tighten, floor) = self.handoff_tightened(thread, &harness, runs.model.as_deref());
        let budget = crate::handoff::history_budget(&caps, opening_tokens, crate::handoff::estimate_tokens(&message.text), tighten);
        let detail_tokens = if view.context_used.is_some() {
            let (transcripts, id) = (self.transcripts.clone(), thread.clone());
            tokio::task::spawn_blocking(move || transcripts.detail_chars(&id).unwrap_or(0)).await.unwrap_or(0).div_ceil(4)
        } else {
            0
        };
        let (transcripts, id, versions, last) = (self.transcripts.clone(), thread.clone(), row.versions.clone(), view.last_seq);
        let (to_harness, to_model, reported_used) = (harness.clone(), runs.model.clone(), view.context_used);
        let uploads = crate::attachments::Stores::under(&self.config.data).uploads;
        let wanted = tokio::task::spawn_blocking(move || {
            // Its messages' files described as its dispatch describes them,
            // so the brief it asks for is that dispatch's.
            let recall = |id: &pill_proto::AttachmentId| crate::attachments::recall(&uploads, id);
            let files = crate::versions::EarlierFiles { recall: &recall, by_path };
            let handing = crate::handoff::Handing { generation: 0, from_harness: None, from_model: None, to_harness: &to_harness, to_model: to_model.as_deref(), effort: None, previous_failed: false };
            let fit = crate::handoff::Fit { caps, budget, floor, reported_used, besides_tokens: opening_tokens + HANDOFF_HARNESS_TOKENS + detail_tokens, files: Some(&files) };
            crate::handoff::brief_wanted(&transcripts, &id, &versions, last, &handing, &fit)
        })
        .await
        .ok()
        .and_then(Result::ok)
        .flatten();
        let Some((ask, kept)) = wanted else { return false };
        if kept || matches!(self.handoff_briefs.get(thread), Some(crate::handoff::BriefState::Written(key, _)) if crate::handoff::brief_fits(key, &ask.key)) {
            return false;
        }
        // Held to the thread's whole reach: a reach that cannot be read now,
        // or a thread no brief may be written for, sends nothing anywhere
        // and holds nothing: the handoff steps down at once instead.
        let of = row.clone();
        let reaching = self.record.read_fast(move |store| crate::reach::reaching(store, &of)).await.ok();
        let harnesses: Vec<String> = [Some(harness.clone()), noted, started_in].into_iter().flatten().collect();
        let names: Vec<&str> = harnesses.iter().map(String::as_str).collect();
        let Some(reaching) = reaching.filter(|_| crate::decisions::brief_allowed(&names)) else {
            self.handoff_briefs.insert(thread.clone(), crate::handoff::BriefState::Written(ask.key, None));
            return false;
        };
        self.handoff_briefs.insert(thread.clone(), crate::handoff::BriefState::Distilling { key: ask.key, since: tokio::time::Instant::now(), to_harness: harness.clone(), to_model: runs.model.clone() });
        let (decider, tx, transcripts, id, at) = (self.decider.clone(), self.tx.clone(), self.transcripts.clone(), thread.clone(), self.clock.now());
        tokio::spawn(async move {
            // Whatever ends this task (a panic in the distiller or its
            // asker included), the turn held for it is told.
            let mut told = BriefTold::new(tx, id.clone(), ask.key);
            let required = vec![reaching];
            let names: Vec<&str> = harnesses.iter().map(String::as_str).collect();
            let began = std::time::Instant::now();
            let brief = match tokio::time::timeout(crate::handoff::DISTILL_WITHIN, decider.distill_handoff(&ask.prefix, ask.most_tokens, &required, &names)).await {
                Ok(Ok(brief)) => brief,
                Ok(Err(why)) => {
                    eprintln!("pill-hub: thread {id}'s handoff brief could not be written ({why}): it carries a recovery packet");
                    None
                }
                Err(_) => {
                    eprintln!("pill-hub: thread {id}'s handoff brief took past {} s: it carries a recovery packet", crate::handoff::DISTILL_WITHIN.as_secs());
                    None
                }
            };
            // Telemetry (NH-3 spec D.2, Review 1 M12).
            eprintln!("pill-hub: handoff brief thread={id} brief_ms={} written={} brief_tokens={}", began.elapsed().as_millis(), brief.is_some(), brief.as_deref().map_or(0, crate::handoff::estimate_tokens));
            if let Some(brief) = &brief {
                transcripts.keep_projection(&id, ask.key, brief.clone(), crate::handoff::estimate_tokens(brief), at);
            }
            told.tell(brief);
        });
        true
    }

    /// A handoff's brief was written, or could not be: the turn held for it
    /// is handed again, the brief (or its absence) known by its key.
    pub(super) async fn on_handoff_brief(&mut self, thread: ThreadId, key: crate::transcripts::ProjectionKey, brief: Option<String>) {
        match self.handoff_briefs.get(&thread) {
            Some(crate::handoff::BriefState::Distilling { key: waits, .. }) if *waits == key => {}
            _ => return,
        }
        self.handoff_briefs.insert(thread.clone(), crate::handoff::BriefState::Written(key, brief));
        self.dispatch(&thread, None, false).await;
    }

    /// A turn the record started could not be run. The record is told it
    /// ended, a member is told why, and the message stays queued.
    pub(super) async fn fail_turn(&mut self, thread: &ThreadId, message: &str, why: &str) {
        self.fail_turn_as(thread, message, why, Refusal::Told).await
    }

    /// [`Runner::fail_turn`], told (`Refusal::Told`, or `Refusal::Watched`
    /// where its harness's watch resumes the thread) or not: a start the
    /// hub's own stop cut short (`Refusal::Quiet`) failed at nothing, so
    /// its turn ends Interrupted, no notice says it could not start, and its
    /// message is not refused: it runs once the thread is taken up again.
    pub(super) async fn fail_turn_as(&mut self, thread: &ThreadId, message: &str, why: &str, refusal: Refusal) {
        Box::pin(self.fail_turn_inner(thread, message, why, refusal)).await
    }

    async fn fail_turn_inner(&mut self, thread: &ThreadId, message: &str, why: &str, refusal: Refusal) {
        let quiet = refusal == Refusal::Quiet;
        // Never taken: what it would have been told is not noted.
        self.project_pulses_pending.remove(message);
        // Nor is a carry-on its node never ends kept for one (HM-15b).
        self.carry_on_flight.remove(thread);
        // A held turn's run again: its message left the queue on the first
        // try, so it is put back (once), never lost with the carry-on.
        // What it carried (the message, and the answers and steers joined
        // into the run again) is what is put back. One that says nothing but
        // that claims were taken, told for that turn alone, goes with the
        // turn instead ([`Runner::tells_turn_alone`]): put back, it would
        // start the thread again. Kept for a watch all the same, which runs
        // the thread again whatever it says: that run is told.
        let watched = refusal == Refusal::Watched;
        self.forget_in_flight(thread);
        let held = self.in_flight.remove(thread).filter(|flight| flight.held && message.starts_with(AGAIN));
        let mut still_queued = true;
        // What the notice says of what it was to run: put back in its
        // queue, still there, a run again the hub keeps (a carry-on, the
        // turn's harness having read its message already), or nothing.
        let waits = match held {
            // Cut short by the hub's own stop: put back at the head as it
            // was, with the count it had, neither refused nor counted as a
            // failure, and nothing said.
            Some(flight) if quiet => {
                let carried = if self.again.get(thread).is_some_and(|again| again.id == message) { self.again.remove(thread) } else { None };
                let mut back = carried.unwrap_or(flight.message);
                if self.tells_turn_alone(thread, &back) {
                    self.let_go_turn_words(thread, &back);
                } else {
                    Box::pin(self.note_shown(thread, flight.since_seq, &mut back)).await;
                    self.unsee_project_pulse(thread, &back.id);
                    let failed = flight.requeues > 0;
                    if let Some(head) = self.requeue(thread, format!("requeue-stopped-here:{thread}:{message}"), &back, true, failed).await {
                        if failed {
                            self.requeue_tries.insert(head, (thread.clone(), flight.requeues));
                        }
                    }
                }
                None
            }
            Some(flight) => {
                let carried = if self.again.get(thread).is_some_and(|again| again.id == message) { self.again.remove(thread) } else { None };
                let turn = match self.thread(thread).await.and_then(|row| row.turn) {
                    Some(turn) => turn.to_string(),
                    None => self.record.revision().to_string(),
                };
                // Refused by its node, it may have been written there all the
                // same; refused before it was handed, it never was.
                let mut back = carried.unwrap_or(flight.message);
                if !watched && self.tells_turn_alone(thread, &back) {
                    // Nothing waits: the notice says only why it could not
                    // start.
                    self.let_go_turn_words(thread, &back);
                    None
                } else {
                    Box::pin(self.note_shown(thread, flight.since_seq, &mut back)).await;
                    still_queued = self.keep_unanswered_as(thread, &back, flight.requeues, &format!("{turn}:{message}"), watched).await;
                    Some(FAILED_QUEUED)
                }
            }
            // Never handed: it waits where it waited, the queue's head or
            // the hub's run again, refused until something changes. Cut
            // short by the hub's own stop: not refused, and nothing said.
            None if quiet => None,
            None => {
                self.refused.insert(thread.clone(), message.to_owned());
                // Refused for the drain cap (NH-3): tried again once a slot
                // of it is done draining (Review 2 P2-9).
                if why.contains(pill_proto::wire::DRAIN_CAP_REFUSED) {
                    self.drain_cap_refused.insert(thread.clone());
                }
                if self.again.get(thread).is_some_and(|again| again.id == message) {
                    Some(FAILED_RUNS_AGAIN)
                } else if self.thread(thread).await.is_some_and(|row| row.queued.iter().any(|queued| queued.id == message)) {
                    Some(FAILED_QUEUED)
                } else {
                    None
                }
            }
        };
        self.handed.remove(thread);
        if quiet {
            self.busy.remove(thread);
        }
        // A run again the hub keeps, refused before it was handed (no account
        // left to lease, say): what was handed last is the run of this turn
        // that ended before it, and stays noted as after any end, so a hub
        // restarted knows that end for this turn's own
        // ([`Runner::kept_stop_carries_on`]).
        let ran_before = !quiet && self.again.get(thread).is_some_and(|again| again.id == message) && {
            let turn = self.thread(thread).await.and_then(|row| row.turn);
            self.transcripts.view(thread).is_some_and(|view| !view.turn_open && sent_parts(&view.sent).1 != message && turn.is_some_and(|turn| sent_names_turn(&view.sent, &turn)))
        };
        if !ran_before {
            self.transcripts.set(thread, Meta::Sent(String::new()));
        }
        let (outcome, how, kind) = if quiet { (TurnOutcome::Interrupted, HowEnded::Interrupted, "stopped-here") } else { (TurnOutcome::Failed, HowEnded::Failed, "refused") };
        self.transcripts.set(thread, Meta::Outcome { outcome, error: Some(why.to_owned()) });
        // The end is named for this turn: the same message refused again
        // (retried after a node's welcome or an auth change) is a new turn,
        // and an id the record already took for another would be refused,
        // leaving the thread running with nothing running it. The notice
        // stays one per message.
        let turn = match self.thread(thread).await.and_then(|row| row.turn) {
            Some(turn) => turn.to_string(),
            None => self.record.revision().to_string(),
        };
        self.end_turn(thread, format!("turn-ended:{thread}:{kind}:{message}:{turn}"), how, Some(why.to_owned())).await;
        // A cut turn's run again the hub keeps, cut short by its own stop:
        // the record knows nothing of it, so it is asked for again here.
        if quiet && self.again.get(thread).is_some_and(|again| again.id == message) {
            Box::pin(self.want(thread)).await;
        }
        // Let go instead: its own notice said so.
        if still_queued && !quiet {
            let why = why.trim_end_matches(['.', ' ']);
            let text = match waits {
                Some(waits) => format!("A turn in thread {thread} could not start: {why}. {waits}"),
                None => format!("A turn in thread {thread} could not start: {why}."),
            };
            self.notice(text, format!("turn-refused:{thread}:{message}"), Some(thread)).await;
        }
    }

    /// Ends the harness `thread` left up on `node`'s machine, its background
    /// work with it: the thread stays, and its next turn launches one anew.
    /// A node that tells the two apart
    /// ([`pill_proto::wire::HOST_END_FEATURE`]) leaves the thread's VM alone. Owed
    /// to the node, on disk, until it says it carried it out
    /// ([`Self::host_end_answered`]): one that is away, or gone without the
    /// hub knowing yet, is sent it once it is back ([`Self::settle_host_ends`]).
    pub(super) fn end_host_session(&mut self, thread: &ThreadId, node: &NodeId) {
        // An id of its own each time: a node carries one out once, and the
        // harness may be up again since the last.
        let id = pill_proto::wire::host_end_id(thread, format_args!("{}-{}", self.record.revision(), crate::now_ms()));
        self.orders.owe_host_end(thread, node, &id);
        self.host_ends_owed.insert((thread.clone(), node.clone()), id);
        self.send_host_end(thread, node);
    }

    /// Sends `node`, if it is up, the end it is owed of what `thread` left
    /// there, if any, as it was made: a node that carried it out already only
    /// says so again, and no start it took since is stopped by it.
    pub(super) fn send_host_end(&self, thread: &ThreadId, node: &NodeId) {
        let Some(id) = self.host_ends_owed.get(&(thread.clone(), node.clone())).filter(|id| !id.is_empty()) else { return };
        if self.outbox.connected(node) {
            self.transcripts.send_after(node, &HubFrame::EndThread(ThreadOrder { id: id.clone(), thread: thread.clone() }));
        }
    }

    /// Sends `node`, back now, every end it is owed, wherever the thread has
    /// run since. One it could not carry out is made anew, as it would only
    /// say the same of it again: but for a thread whose session is isolated on
    /// that node by now, or whose turn is being made ready so, which a new end
    /// could stop. That one waits for the next time it is back.
    pub(super) async fn settle_host_ends(&mut self, node: &NodeId) {
        let owed: Vec<(ThreadId, bool)> = self.host_ends_owed.iter().filter(|((_, at), _)| at == node).map(|((thread, _), id)| (thread.clone(), id.is_empty())).collect();
        for (thread, failed) in owed {
            if !failed {
                self.send_host_end(&thread, node);
                continue;
            }
            let there = self.transcripts.view(&thread).and_then(|view| view.runner()).as_ref() == Some(node);
            let isolated = there && self.thread(&thread).await.is_some_and(|row| row.session_isolated || (row.state == ThreadState::Running && row.turn_isolated));
            if !isolated {
                self.end_host_session(&thread, node);
            }
        }
    }

    /// `node`'s answer to an end of what `thread` left there: carried out, or
    /// the node has no such thread, and it is owed no more. Only where it is the
    /// one owed: an earlier one's says nothing of what came up since.
    fn host_end_answered(&mut self, node: &NodeId, thread: &ThreadId, applied: &wire::Applied) {
        let owed = (thread.clone(), node.clone());
        if self.host_ends_owed.get(&owed) != Some(&applied.id) {
            return;
        }
        if applied.ok || applied.error.as_deref().is_some_and(no_thread_there) {
            self.host_ends_owed.remove(&owed);
            self.orders.host_ended(thread, node);
            return;
        }
        eprintln!("pill-hub: what thread {thread} left up on node {node} could not be ended ({}): tried again once that node is back", applied.error.as_deref().unwrap_or("no reason given"));
        self.host_ends_owed.insert(owed, String::new());
        self.orders.owe_host_end(thread, node, "");
    }

    /// Ends every harness of a contact's that may be up where they may run
    /// no more ([`crate::targets::session_exposed`]): between turns it stays
    /// warm, its background work goes on, and it wakes itself. Never one
    /// under a turn that runs unless that turn was stopped: the record says
    /// which are. On a node that is away, once it is back: `back` names one
    /// that is, whose threads alone are looked at; what it is owed was settled
    /// first, as far as this hub knows (one started again since knows of
    /// none). A node that leaves the thread's VM alone ends each of them, but
    /// for one whose turn runs isolated. Of an older one's, only what is not
    /// set to run isolated: one that is, from before its session was kept, may
    /// be in its VM already.
    pub(super) async fn end_exposed_sessions(&mut self, back: Option<&NodeId>) {
        // A sandbox's link is no machine: nothing is set to run on it so.
        if back.is_some_and(|back| self.outbox.is_sandbox_link(back)) {
            return;
        }
        let tells_apart = back.is_some_and(|back| self.outbox.speaks(back).host_end);
        let read = self.record.read(move |store| {
            let mut found = Vec::new();
            let providers = store.find::<Workspace>(WORKSPACE_KEY)?.map(|w| w.sandbox_providers).unwrap_or_default();
            for row in store.open_assistant_threads()? {
                if row.contact_conversation() && crate::targets::session_exposed(store, &row)? {
                    let bare = match &row.runs_at {
                        Some(pill_proto::RunsAt::Sandbox(provider)) => !crate::targets::sandbox_isolates(&providers, Some(provider)),
                        at => !at.as_ref().is_some_and(pill_proto::RunsAt::is_isolated),
                    };
                    let running = row.state == ThreadState::Running;
                    found.push((row.id.clone(), running, bare || (tells_apart && !(running && row.turn_isolated))));
                }
            }
            Ok(found)
        });
        let found = match read.await {
            Ok(found) => found,
            Err(err) => {
                eprintln!("pill-hub: which contacts' harnesses are to be ended could not be read: {err}");
                return;
            }
        };
        for (thread, running, ends) in found {
            let Some(node) = self.transcripts.view(&thread).and_then(|view| view.runner()) else { continue };
            match back {
                Some(back) if &node != back || !ends => continue,
                None if running && !self.stop_asked.contains_key(&thread) => continue,
                _ => {}
            }
            self.end_host_session(&thread, &node);
        }
    }

    /// An archived thread's processes are ended, and what its node placed
    /// for it is taken away. A parked one's turn is stopped first.
    pub(super) async fn end_thread(&mut self, thread: &ThreadId, interrupt: bool) {
        // What its harness asked in the background, with no turn of the
        // record's open, is answered by nobody now.
        self.asks_of_ended_turn(thread).await;
        self.held.remove(thread);
        self.context_rejections.forget(thread);
        self.dead_turns.forget(thread);
        self.in_flight.remove(thread);
        self.forget_in_flight(thread);
        self.carry_on_flight.remove(thread);
        forget_requeue_tries(&mut self.requeue_tries, thread, !interrupt);
        // Nor does a run again's wait, nor the epoch it was bound to.
        self.clear_resume_wait(thread);
        // Archived or parked: no failed message of its stays refused, so
        // brought back it runs as it would.
        self.unrefuse(thread);
        // Nor does its setup wait for a model: brought back from the archive
        // it is at rest, and no model connected starts it.
        self.setups_held.remove(thread);
        // Nor does anything its earlier harnesses drained go on (NH-3).
        if !self.tokens.revoke_draining(thread).is_empty() {
            self.ask_again(thread);
        }
        self.tokens.clear_refused_running(thread);
        self.refused_begun.remove(thread);
        self.lease_held.remove(thread);
        self.lease_wait_said.remove(thread);
        self.signin_held.remove(thread);
        self.want_held.remove(thread);
        // Nothing gathers for it, rests or was swept any more.
        self.gathering.remove(thread);
        self.sweep_rested.remove(thread);
        self.swept_idle.remove(thread);
        self.unmade.remove(thread);
        self.handoff_briefs.remove(thread);
        self.handoff_overflow.remove(thread);
        self.handoff_retried.remove(thread);
        self.forget_left_slots(thread);
        self.resume_refused.retain(|(of, _)| of != thread);
        self.pending_lost_drains.remove(thread);
        self.drain_cap_refused.remove(thread);
        self.host_sent.remove(thread);
        self.moved_off_retried.remove(thread);
        self.remade.retain(|(of, _)| of != thread);
        self.grants.forget_thread(thread.as_str());
        // A compaction of it is stopped and let go of; nothing more is looked
        // at for it until a turn of it ends again.
        self.stop_compaction(thread).await;
        self.pre_expiry_due.remove(thread);
        self.observed_cache_ttl.remove(thread);
        self.cache_ran.remove(thread);
        // An Agent-Managed server that does not take its work (it left that
        // project) is told nothing, and is let go of.
        let withheld = self.leave_refusing_server(thread).await;
        let Some(node) = self.transcripts.view(thread).and_then(|view| view.runner()).filter(|_| !withheld) else { return };
        let rev = self.record.revision();
        if interrupt {
            let id = format!("interrupt:{thread}:parked:{rev}");
            self.transcripts.send_after(&node, &HubFrame::Interrupt(ThreadOrder { id, thread: thread.clone() }));
        }
        // An archived thread's node also takes away what it placed for it
        // outside its own folder; a parked one keeps it.
        let frame = if interrupt {
            HubFrame::EndThread(ThreadOrder { id: format!("end:{thread}:{rev}"), thread: thread.clone() })
        } else {
            HubFrame::ArchiveThread(wire::ArchiveThread { id: format!("archive:{thread}:{rev}"), thread: thread.clone(), remove: false })
        };
        self.transcripts.send_after(&node, &frame);
    }

    /// An archived or removed thread's cloud sandbox is destroyed and its
    /// secret dropped, after what was said to it went out; off this loop.
    pub(super) fn sandbox_gone(&self, thread: &ThreadId) {
        let Some(links) = self.sandbox_links.clone() else { return };
        // Even with none kept yet: one being made now is waited for, and
        // destroyed once it is.
        let (thread, transcripts) = (thread.clone(), self.transcripts.clone());
        tokio::spawn(async move {
            transcripts.flush().await;
            links.teardown(&thread, None).await;
        });
    }

    /// [`Runner::sandbox_gone`] for a thread whose project was archived: it
    /// is not archived itself, and what runs in its sandbox (a job, a
    /// helper's turn, a member's terminal, background work) goes on, so one
    /// in use is kept ([`crate::sandbox_links::SandboxLinks::teardown_unless_used`]).
    pub(super) fn sandbox_gone_unless_used(&self, thread: &ThreadId) {
        let Some(links) = self.sandbox_links.clone() else { return };
        let (thread, transcripts) = (thread.clone(), self.transcripts.clone());
        tokio::spawn(async move {
            transcripts.flush().await;
            links.teardown_unless_used(&thread).await;
        });
    }

    /// Whether `node` is an Agent-Managed server that did not take
    /// `thread`'s work as it was removed. [`server_refuses_in`] has every
    /// server refuse a removed thread; its own project's still has what it
    /// placed for it to take away, so its kept row and reach
    /// ([`crate::reach::reaching_any`]) are weighed here. Fails closed.
    async fn server_refused_removed(&self, thread: &ThreadId, node: &NodeId) -> bool {
        let (of, on) = (thread.clone(), node.clone());
        let read = self.record.read_fast(move |store| {
            let Some(server) = store.find::<pill_proto::Node>(on.as_str())?.filter(|node| node.agent_managed.is_some()) else { return Ok(false) };
            let Some(row) = store.find_any_thread(of.as_str())? else { return Ok(true) };
            Ok(server_turns_away(&server, &row, &crate::reach::reaching_any(store, &row)?))
        });
        read.await.unwrap_or(true)
    }

    /// A thread the record removed: its node stops its turn, if one runs,
    /// and takes away everything it placed for it. An Agent-Managed server
    /// it had left is told nothing.
    pub(super) async fn remove_thread(&mut self, thread: &ThreadId) {
        self.asks_of_ended_turn(thread).await;
        if let Some(gone) = self.chunked.preps.take(thread) {
            gone.ask.held.iter().filter_map(|held| held.on_disk.as_deref()).for_each(|frame| self.orders.done(frame));
        }
        self.chunked.preps.hops.remove(thread);
        self.handed_over.remove(thread);
        self.forget_compactions(thread);
        self.forget_check_in(thread);
        self.context_rejections.forget(thread);
        self.dead_turns.forget(thread);
        self.signed_in_again.remove(thread);
        self.signin_runs.remove(thread);
        self.cut_from.remove(thread);
        self.stop_asked.remove(thread);
        self.stopped_takes.remove(thread);
        self.prepared_takes.remove(thread);
        self.in_flight.remove(thread);
        self.requeue_tries.retain(|_, (of, _)| of != thread);
        self.clear_resume_wait(thread);
        self.unrefuse(thread);
        self.setups_held.remove(thread);
        self.node_seq.remove(thread);
        self.spoken_on.values_mut().for_each(|(_, threads)| {
            threads.remove(thread);
        });
        self.refused_begun.remove(thread);
        self.signalled.remove(thread);
        self.signalled_read.remove(thread);
        self.turn_input.remove(thread);
        self.inline_spent.remove(thread);
        self.turn_default_reply.remove(thread);
        self.naming.remove(thread);
        self.transcripts.first_output_past(thread);
        self.held.remove(thread);
        self.tokens.clear_refused_running(thread);
        // Gone from the record: its token ends here and at the gateway,
        // whatever it was running or holding (no row is left to seat).
        if self.tokens.end(thread) {
            if let Some(gateway) = &self.gateway {
                gateway.thread_gone(thread);
            }
        }
        self.lease_held.remove(thread);
        self.lease_wait_said.remove(thread);
        self.signin_held.remove(thread);
        self.want_held.remove(thread);
        // Nothing gathers for it, rests or was swept any more.
        self.gathering.remove(thread);
        self.sweep_rested.remove(thread);
        self.swept_idle.remove(thread);
        self.unmade.remove(thread);
        self.handoff_briefs.remove(thread);
        self.handoff_overflow.remove(thread);
        self.handoff_retried.remove(thread);
        self.forget_left_slots(thread);
        self.resume_refused.retain(|(of, _)| of != thread);
        self.pending_lost_drains.remove(thread);
        self.drain_cap_refused.remove(thread);
        self.host_sent.remove(thread);
        self.note_sent_to_vm(thread, None);
        self.moved_off_retried.remove(thread);
        self.remade.retain(|(of, _)| of != thread);
        self.grants.forget_thread(thread.as_str());
        // A compaction of it is stopped and let go of; nothing more is looked
        // at for it until a turn of it ends again.
        self.stop_compaction(thread).await;
        self.pre_expiry_due.remove(thread);
        self.observed_cache_ttl.remove(thread);
        self.cache_ran.remove(thread);
        let Some(node) = self.transcripts.view(thread).and_then(|view| view.runner()) else { return };
        if self.server_refused_removed(thread, &node).await {
            return;
        }
        let rev = self.record.revision();
        let id = format!("interrupt:{thread}:removed:{rev}");
        self.transcripts.send_after(&node, &HubFrame::Interrupt(ThreadOrder { id, thread: thread.clone() }));
        let frame = HubFrame::ArchiveThread(wire::ArchiveThread { id: format!("remove:{thread}:{rev}"), thread: thread.clone(), remove: true });
        self.transcripts.send_after(&node, &frame);
    }

    // ---------------------------------------------------------- past sessions

    pub(super) async fn source(&self, key: &str) -> Option<SessionSource> {
        let key = key.to_owned();
        // A key alone: on the short-read readers, never behind a long read.
        self.record.read_fast(move |store| store.find::<SessionSource>(&key)).await.ok().flatten()
    }

    /// The node's past-session folders, by their key's range
    /// ([`pill_record::SqliteStore::session_sources_of`]): never every
    /// node's, read on each `NodeUp` and `NodeDown`.
    pub(super) async fn sources_on(&self, node: &NodeId) -> Vec<SessionSource> {
        let node = node.clone();
        self.record.read(move |store| store.session_sources_of(&node)).await.unwrap_or_default()
    }

    /// A node that is back is told every folder it is to read: one it reads
    /// already changes nothing.
    pub(super) async fn sources_of(&self, node: &NodeId) {
        for row in self.sources_on(node).await {
            self.outbox.send(node, &source_order(&row));
        }
    }

    /// A node that is gone: its folders are offline until it is back.
    pub(super) async fn sources_offline(&self, node: &NodeId, at: Millis) {
        for row in self.sources_on(node).await {
            let read = Command::HubSourceRead(SourceRead {
                node: node.clone(),
                path: row.path.clone(),
                sessions: row.sessions,
                indexed: row.indexed,
                state: SourceState::Offline,
                ingested: None,
                unreadable: None,
                unreadable_folders: None,
            });
            let _ = self.record.hub(format!("source-offline:{node}:{}:{at}", row.path), read).await;
        }
    }

    /// A folder the record no longer has: its node stops reading it, and the
    /// hub forgets its rows. The sessions stay where they are.
    pub(super) async fn forget_source(&self, node: &NodeId, path: &str, why: String) {
        let order = wire::SourceOrder { id: format!("source-remove:{path}:{why}"), folder: path.to_owned(), format: wire::SourceFormat::Open, remove: true, again: None };
        self.outbox.send(node, &HubFrame::Source(order));
        let (past, node, path) = (self.past.clone(), node.clone(), path.to_owned());
        let _ = tokio::task::spawn_blocking(move || past.forget(&node, &path)).await;
    }

    /// How a folder of past sessions stands, as its node says: into the
    /// record's row of it, when that changes it. A word older than the last
    /// one taken is passed over ([`SourceMark`]), and so is one of a
    /// connection (`conn`) that is not the node's present one: the folder is
    /// offline by then, or stands as the newer connection says.
    pub(super) async fn on_source_state(&mut self, node: NodeId, conn: u64, frame: wire::SourceStateFrame) {
        if self.up_on.get(&node) != Some(&conn) {
            return;
        }
        let marked = (node.clone(), frame.source.clone());
        let key = format!("{node}:{}", frame.source);
        // A read that failed is not a row that is gone: the write below says
        // which.
        let row = match self.record.read_fast(move |store| store.find::<SessionSource>(&key)).await {
            Ok(None) => {
                self.source_marks.remove(&marked);
                self.forget_source(&node, &frame.source, format!("unknown:{}", frame.at)).await;
                return;
            }
            Ok(Some(row)) => Some(row),
            Err(_) => None,
        };
        let mark = SourceMark::of(&frame);
        let last = self.source_marks.get(&marked);
        if last.is_some_and(|last| mark.before(last)) {
            return;
        }
        let mark = mark.taken_after(last);
        let state = match frame.state {
            wire::SourceState::Indexing => SourceState::Indexing,
            wire::SourceState::Ready => SourceState::Ready,
            wire::SourceState::Offline => SourceState::Offline,
            wire::SourceState::Failed => SourceState::Failed { reason: frame.reason.clone().unwrap_or_else(|| "no reason was given".into()) },
        };
        let sessions = frame.found.max(frame.sessions);
        let (ingested, unreadable) = self.ingested(&node, &frame.source).await;
        let stands = |row: &SessionSource| {
            row.state == state && (row.sessions, row.indexed, row.ingested, row.unreadable, row.unreadable_folders) == (sessions, frame.sessions, ingested, unreadable, frame.unreadable)
        };
        if row.as_ref().is_some_and(stands) {
            self.source_marks.insert(marked, mark);
            return;
        }
        // The state and the row's revision are in the id: one word is
        // written once, two said in one millisecond are two, and one said
        // again after the node was away is taken again.
        let tag = match frame.state {
            wire::SourceState::Indexing => "indexing",
            wire::SourceState::Ready => "ready",
            wire::SourceState::Offline => "offline",
            wire::SourceState::Failed => "failed",
        };
        let rev = row.map_or_else(|| format!("unread-{}", self.clock.now()), |row| row.rev.to_string());
        let id = format!("source-read:{node}:{}:{}:{}:{tag}:{rev}", frame.source, frame.version, frame.at);
        let read = Command::HubSourceRead(SourceRead {
            node: node.clone(),
            path: frame.source.clone(),
            sessions,
            indexed: frame.sessions,
            state,
            ingested: Some(ingested),
            unreadable: Some(unreadable),
            unreadable_folders: Some(frame.unreadable),
        });
        match self.record.hub(id, read).await {
            Ok(_) => {
                self.source_marks.insert(marked, mark);
            }
            Err(Rejected::NotFound { .. }) => {
                self.source_marks.remove(&marked);
                self.forget_source(&node, &frame.source, format!("unknown:{}", frame.at)).await;
            }
            Err(_) => {}
        }
    }

    pub(super) async fn ingested(&self, node: &NodeId, source: &str) -> (u64, u64) {
        let (past, node, source) = (self.past.clone(), node.clone(), source.to_owned());
        tokio::task::spawn_blocking(move || past.ingested(&node, &source)).await.unwrap_or((0, 0))
    }

    /// Sessions of a folder came in whole: how many the hub holds whole now
    /// goes into the record's row, when that changed.
    pub(super) async fn on_source_ingested(&mut self, node: NodeId, source: String) {
        let key = format!("{node}:{source}");
        let Some(row) = self.source(&key).await else { return };
        let (ingested, unreadable) = self.ingested(&node, &source).await;
        if (ingested, unreadable) == (row.ingested, row.unreadable) {
            return;
        }
        let read = Command::HubSourceRead(SourceRead {
            node: node.clone(),
            path: source.clone(),
            sessions: row.sessions,
            indexed: row.indexed.min(row.sessions),
            state: row.state.clone(),
            ingested: Some(ingested),
            unreadable: Some(unreadable),
            unreadable_folders: None,
        });
        let _ = self.record.hub(format!("source-ingested:{node}:{source}:{ingested}:{}", self.clock.now()), read).await;
    }

    /// Whether a turn its node began is for a person: a member's message
    /// waits in the thread's queue, or is what the node gave the turn (a
    /// member's message written after the turn before it ended, up to a few
    /// pieces past its start).
    pub(super) async fn member_waits(&self, thread: &ThreadId, row: &Thread, seq: u64) -> bool {
        if row.queued.iter().any(|message| matches!(message.by, Actor::Member { .. })) {
            return true;
        }
        let (transcripts, id) = (self.transcripts.clone(), thread.clone());
        let from = seq.saturating_sub(BEGAN_LOOK_BACK + 1);
        let pieces = tokio::task::spawn_blocking(move || transcripts.read(&id, from, (BEGAN_LOOK_BACK + 1 + BEGAN_LOOK_ON) as usize, false)).await;
        let Ok(Ok(pieces)) = pieces else { return false };
        member_began(&pieces, seq)
    }

    /// The gateway, where the hub keeps one, asks again about the thread's
    /// token when it is next used.
    pub(super) fn ask_again(&self, thread: &ThreadId) {
        if let Some(gateway) = &self.gateway {
            gateway.ask_again(thread);
        }
    }

    /// What the gateway is told of a thread, brought up to the record as it
    /// stands now rather than when the record's events reach the task that
    /// seats threads: a gateway that holds the old answer asks again.
    pub(super) async fn reseat(&self, thread: &ThreadId) {
        if let Some((row, reach)) = self.thread_reach(thread).await {
            if self.tokens.seat(&row, reach) {
                self.ask_again(thread);
            }
        }
    }

    /// The thread's row while what its harness asks may be put to someone:
    /// the same as whether its token is served now ([`Tokens::turn_open`]),
    /// a turn the record runs (one its node began by itself too, once let
    /// in), or work its node holds in the background while nothing holds the
    /// thread. Its seat is first brought up to the record, so a pause,
    /// stop, park or archive the seating task has not yet taken up is
    /// never missed. None for a thread the record no longer has.
    pub(super) async fn live_for_ask(&self, thread: &ThreadId) -> Option<Thread> {
        let (row, reach) = self.thread_reach(thread).await?;
        if self.tokens.seat(&row, reach) {
            self.ask_again(thread);
        }
        self.tokens.turn_open(thread).then_some(row)
    }

    /// The hub refused or stopped the turn the thread's node runs, begun at
    /// piece `started` (None: the last turn its node began, as the hub
    /// holds it): what the node said it runs is kept open no longer, and
    /// what it says next opens nothing until it says it runs none or that
    /// turn ends ([`crate::tokens::Tokens::refuse_node_turn`]). Nothing is
    /// latched where its node already said it runs none (B50 R2), but for a
    /// word from before a turn that is open still: that one says nothing of
    /// it ([`crate::tokens::Tokens::refuse_open_turn`]).
    pub(super) fn refuse_node_turn(&mut self, thread: &ThreadId, started: Option<u64>) {
        let (began, open) = self.transcripts.view(thread).map_or((0, false), |view| (view.started_seq, view.turn_open));
        let started = started.unwrap_or(began);
        let refused = if open && started == began { self.tokens.refuse_open_turn(thread, started) } else { self.tokens.refuse_node_turn(thread, started) };
        if refused {
            self.ask_again(thread);
        }
    }

    /// A failed turn of `thread`, on an account leased from the grant
    /// broker, told to the broker and its lease let go
    /// ([`crate::grants::Grants::report_failed_turn_with`]). The message the
    /// hub handed its node names the turn only where it was handed for the
    /// record's turn now (or before turns were kept with it); otherwise the
    /// node began the turn on its own (a background task woke it), and it is
    /// reported against the lease its node holds, where its harness runs on
    /// one. It counts towards its turn's tries on another account.
    pub(super) async fn report_lease_failure(&mut self, thread: &ThreadId, error: &str, stopped: bool, grant: Option<&wire::TurnGrant>) -> Option<crate::grants::Reported> {
        if stopped || !self.grants.leases_antigravity() {
            return None;
        }
        let view = self.transcripts.view(thread).unwrap_or_default();
        let row = self.thread(thread).await;
        let turn = row.as_ref().and_then(|row| row.turn.as_ref()).map(ToString::to_string);
        let (sent_turn, sent) = sent_parts(&view.sent);
        let message = (!sent.trim().is_empty() && (sent_turn.is_none() || sent_turn == turn.as_deref())).then(|| sent.to_owned());
        let harness = row.as_ref().and_then(|row| row.harness.clone()).or_else(|| self.config.harness.clone());
        // A turn its node began on its own is blamed on the node's lease only
        // where its harness runs on one now: never one of another harness, nor
        // Antigravity moved to an API provider.
        if message.is_none() {
            let harness = harness.as_deref().filter(|h| pill_proto::api::harness_id(h) == "antigravity")?;
            let model = row.as_ref().and_then(|row| row.model.clone());
            // Unread: not blamed on a lease it may not run on.
            let (routing, accounts, _) = self.lease_context(harness, model, None).await.ok()?;
            if !self.grants.runs_on_lease(harness, &routing, &accounts) {
                return None;
            }
        }
        let node = view.runner();
        self.grants.report_failed_turn_with(crate::grants::TurnFailure {
            thread: thread.as_str(),
            message: message.as_deref(),
            turn: turn.as_deref(),
            harness: harness.as_deref(),
            node: node.as_ref(),
            error,
            stopped,
            now: self.clock.now(),
            grant,
        })
    }

    /// A thread that waits in the queue with nothing to run
    /// ([`waits_with_nothing_to_run`]: no message queued, or only words held
    /// from running by themselves (`held_words`: a stop kept them, or its
    /// head is refused); no carry-on to run again; and no run its node asked
    /// for waiting on its place) leaves it. `why` names the leaving, once.
    /// True when it left.
    pub(super) async fn leave_queue_if_idle(&mut self, thread: &ThreadId, row: &Thread, why: &str, held_words: bool) -> bool {
        if !waits_with_nothing_to_run(row.state, row.queued.is_empty(), self.again.contains_key(thread), self.held.contains_key(thread), held_words) {
            return false;
        }
        let cancel = Command::QueueCancel(OnQueued { who: pill_proto::Runner::Thread { thread: thread.clone() } });
        let _ = self.record.hub(format!("queue-cancel:{thread}:{why}"), cancel).await;
        // A message that came meanwhile still wants its turn. Words held
        // still are held by `want` too (a stop's kept words, a refused
        // head): asking runs nothing for them.
        if self.thread(thread).await.is_some_and(|row| row.state != ThreadState::Queued && !row.queued.is_empty()) {
            self.want(thread).await;
        }
        true
    }

    // ------------------------------------------------------------------ nodes

    /// Why a turn its node refused failed: the node's words, unless all they
    /// say is that it has no such thread after it said it could not make it
    /// (a node from before it said why itself), then why it could not.
    pub(super) fn turn_failure(&self, thread: &ThreadId, why: String) -> String {
        match self.unmade.get(thread) {
            Some(unmade) if why.starts_with("this node has no thread") => format!("the thread could not be created: {unmade}"),
            _ => why,
        }
    }

    /// A node answered the turn frame for `message` of `thread`: a fresh
    /// session it was sent for it is noted as started only when the node
    /// says it rotated (`rotated`). Refused, failed, or run on the old
    /// session (its harness held live work), the rotation stays pending in
    /// the record: the next turn is sent fresh again, with its brief and
    /// its whole opening. A turn that started afresh in place of a rotation
    /// (a handoff to another harness, a fork, a sandbox's carry-over:
    /// [`crate::session_rotation::FreshSent::subsumed`]) is noted as started
    /// once taken (`ok`), its session's clock starting again; refused, it
    /// changes nothing. A node that rotated a session the hub no longer
    /// remembers sending (it restarted, or the turn ended first) ended the
    /// one the record has pending, as of a brief the hub cannot say. Every
    /// `started` names its frame (`frame_turn`, `message`): the record
    /// starts one session per frame, so the same answer said again (a
    /// retransmit, a node's inbox answering a frame sent again) after a
    /// newer rotation was asked starts nothing (RB-3).
    async fn rotation_answered(&mut self, thread: &ThreadId, frame_turn: Option<&str>, message: &str, ok: bool, rotated: bool) {
        // Matched by its frame (`{turn}:{message}`), never its message
        // alone (M1): kept in memory, else on disk (a restart).
        let frame = match frame_turn {
            Some(turn) => format!("{turn}:{message}"),
            None => message.to_owned(),
        };
        let in_memory = self.fresh_sent.get(thread).filter(|sent| sent.frame == frame).cloned();
        if in_memory.is_some() {
            self.fresh_sent.remove(thread);
        }
        let kept = in_memory.or_else(|| self.transcripts.view(thread).and_then(|view| view.rotation_sent).filter(|sent| sent.frame == frame));
        let sent = kept.map(|sent| (sent.generation, sent.subsumed, sent.stamp));
        let subsumed = sent.is_some_and(|(_, subsumed, _)| subsumed);
        // A fresh session sent for a purge owed, told no brief, holds
        // nothing a retention-bound integration gave the old one: as of its
        // dispatch the thread is no longer tainted and owes no purge. A
        // routine rotation, a handoff, a fork or a carry-over carries a
        // brief or the history itself, and so carries the taint on.
        let purged = self.purge_fresh.get(thread).filter(|(sent_for, _)| sent_for == message).map(|(_, as_of)| *as_of);
        if purged.is_some() {
            self.purge_fresh.remove(thread);
        }
        if !(ok && (rotated || subsumed)) {
            return;
        }
        // The fresh session is taken: what the hub still holds of the old
        // one's context (kept since its start, or said again by a node that
        // came back after a restart) is no longer the thread's (#52276).
        self.clear_cached_context(thread);
        if let (Some(as_of), true) = (purged, rotated) {
            self.transcripts.session_cleared(thread, as_of, false);
        }
        // Nothing kept for it anywhere (a row from before frames were kept,
        // or, m1, a frame first handed plain and sent again once a rotation
        // was asked; a purge's is kept, told none, N-b): only the record's
        // running turn's frame ends the rotation it has pending, never an
        // older turn's (M2), its stamp not known.
        let (generation, stamp) = match sent {
            Some((generation, _, stamp)) => (Some(generation), stamp),
            None => (
                self.thread(thread)
                    .await
                    .filter(|row| row.rotation.is_pending() && frame_turn.is_none_or(|turn| row.turn.as_ref().is_some_and(|running| running.to_string() == turn)))
                    .map(|row| row.rotation.session_generation),
                None,
            ),
        };
        if let Some(generation) = generation {
            // A move to another harness starts a session there, counted as any
            // is, though no rotation was done by it: read before it is noted,
            // the one pending (if any) being none it told or took.
            let moved_alone = subsumed && self.thread(thread).await.is_some_and(|row| crate::session_rotation::takes_none(&row, generation, stamp));
            crate::session_rotation::started(&self.record, thread, generation, stamp, Some(frame.clone())).await;
            // Only once the record says that very start is the session now:
            // anything else leaves the slots as they were left, refused.
            if moved_alone && self.thread(thread).await.is_some_and(|row| row.rotation.session_generation == generation + 1 && row.rotation.started_by.as_ref() == Some(&frame)) {
                self.left_slots_go_on(thread, generation);
            }
        }
    }

    /// Its node took the turn handed for `message`: where that turn runs
    /// is where it last ran ([`crate::transcripts::ThreadView::last_host`]),
    /// and its next turn there goes on from that session. Anything else
    /// handed since is left to its own answer.
    pub(super) fn host_taken(&mut self, thread: &ThreadId, message: &str) {
        if self.host_sent.get(thread).is_some_and(|(sent, _)| sent == message) {
            if let Some((_, host)) = self.host_sent.remove(thread) {
                self.transcripts.set(thread, Meta::LastHost(host));
            }
        }
    }

    /// The node refused the turn handed for `message` because it has no such
    /// thread (it lost it: its store gone, or a thread the hub took for made
    /// there that never was), while nothing says making it failed
    /// ([`Runner::unmade`]): the thread is noted as unmade there, its tools
    /// and opening as not held, which owes its next turn the conversation
    /// so far ([`crate::transcripts::ThreadView::owes_carryover`], kept on
    /// disk), and the turn ends interrupted, its message still queued, so a
    /// new turn takes it at once and makes the thread there again. Once for
    /// each message: refused so again, the turn fails as any refused one
    /// does, never in a loop. Where it last ran is left as it is (noted only
    /// when a node takes a turn), and the next turn's handing notes it again
    /// ([`Runner::host_taken`]). True when it was so.
    pub(super) async fn remake_lost_thread(&mut self, thread: &ThreadId, turn: Option<&str>, message: &str, error: Option<&str>) -> bool {
        if !error.is_some_and(no_thread_there) || self.unmade.contains_key(thread) {
            return false;
        }
        // Only the record's running turn, for a message it holds in its
        // queue: a run again the hub keeps (in no queue) fails as before.
        let Some(row) = self.thread(thread).await else { return false };
        let running = row.state == ThreadState::Running && turn.is_none_or(|turn| row.turn.as_ref().is_some_and(|now| now.to_string() == turn));
        if !running || !row.queued.iter().any(|queued| queued.id == message) {
            return false;
        }
        if !self.remade.insert((thread.clone(), message.to_owned())) {
            return false;
        }
        eprintln!("pill-hub: thread {thread}'s node no longer has it: made there again, with its conversation, on its next turn");
        let last = self.transcripts.view(thread).map(|view| view.last_seq).unwrap_or(0);
        self.transcripts.set(thread, Meta::Created(false));
        self.transcripts.set(thread, Meta::Tools(String::new()));
        self.transcripts.set(thread, Meta::Opening { digest: String::new(), at: last });
        self.openings.remove(message);
        self.project_pulses_pending.remove(message);
        self.settle_handoff(thread, false);
        self.handed.remove(thread);
        self.transcripts.set(thread, Meta::Sent(String::new()));
        let turn = row.turn.as_ref().map(ToString::to_string).unwrap_or_else(|| self.record.revision().to_string());
        let why = "its machine no longer had the thread: it is made there again, with its conversation";
        self.end_turn(thread, format!("turn-ended:{thread}:remade:{message}:{turn}"), HowEnded::Interrupted, Some(why.to_owned())).await;
        true
    }

    /// Whether a node's refusal of a turn's frame (`message`, handed for
    /// `frame_turn`) is of a turn over before its node answered, so it fails
    /// nothing now:
    /// - The thread runs another turn: the one refused was cut, or ended,
    ///   and the next began. A frame that names no turn (from before they
    ///   did) is never said to be of an older one here.
    /// - The thread runs none, the hub no longer holds the frame as handed
    ///   (what was last handed names another, or nothing), and its message
    ///   waits nowhere (neither queued, nor the hub's run again): say a stop
    ///   settled as its node came back, and what ran after it over too. A
    ///   held turn's run again still in flight is never so: its message left
    ///   the queue on its first try, and its failure puts it back.
    async fn answers_an_older_turn(&self, thread: &ThreadId, frame_turn: Option<&str>, message: &str) -> bool {
        let row = self.thread(thread).await;
        if let Some(row) = row.as_ref().filter(|row| row.state == ThreadState::Running) {
            return frame_turn.is_some_and(|answered| row.turn.as_ref().is_some_and(|running| running.as_str() != answered));
        }
        let held = self.in_flight.get(thread).is_some_and(|flight| flight.held && message.starts_with(AGAIN));
        // One that names no turn, the frame or what is kept of it, is taken
        // as still handed.
        let still_handed = self.transcripts.view(thread).is_some_and(|view| {
            let (turn, sent) = sent_parts(&view.sent);
            sent == message && (turn.is_none() || frame_turn.is_none() || turn == frame_turn)
        });
        let waits = row.is_some_and(|row| row.queued.iter().any(|queued| queued.id == message)) || self.again.get(thread).is_some_and(|again| again.id == message);
        !held && !still_handed && !waits
    }

    /// Lets go of what was kept for the start of a turn that is over
    /// ([`Runner::answers_an_older_turn`]), unless its message was handed
    /// since for another turn: that one's own answer settles it.
    fn forget_older_start(&mut self, thread: &ThreadId, frame_turn: Option<&str>, message: &str) {
        let handed_since = self.transcripts.view(thread).is_some_and(|view| {
            let (turn, sent) = sent_parts(&view.sent);
            sent == message && turn != frame_turn
        });
        if !handed_since {
            self.openings.remove(message);
            self.project_pulses_pending.remove(message);
        }
    }

    /// `node`'s answer to an order the hub sent it.
    pub(super) async fn on_applied(&mut self, node: &NodeId, applied: wire::Applied) {
        let mut parts = applied.id.splitn(3, ':');
        let (Some(kind), Some(thread)) = (parts.next(), parts.next()) else { return };
        let rest = parts.next().unwrap_or_default();
        let Ok(thread) = ThreadId::parse(thread) else { return };
        if wire::is_host_end(&applied.id) {
            self.host_end_answered(node, &thread, &applied);
            return;
        }
        // Its node has the start now, or never will: what it gave the turn in
        // place that was taken away as it was on its way is closed behind it.
        if kind == "turn" {
            self.mcp_hub.start_taken(node, &thread, &applied.id);
        }
        // A turn frame names its turn before its message.
        let (frame_turn, rest) = if kind == "turn" { turn_frame_parts(rest) } else { (None, rest) };
        // A stop a member or an agent asked for, carried out: the turn it
        // was for, looked at again in a moment.
        if kind == "interrupt" && applied.ok {
            let turn = self.kept.get(&thread).and_then(|kept| kept.iter().find(|kept| crate::orders::frame_id(&kept.order) == applied.id)).and_then(|kept| kept.turn.clone());
            if let Some(turn) = turn {
                let started_seq = self.transcripts.view(&thread).map(|view| view.started_seq).unwrap_or_default();
                self.later(STOP_SETTLE, Msg::StopCheck { thread: thread.clone(), turn, started_seq });
            }
        }
        // The files it brought are the session's now, or never came into it.
        // A refusal counts from the machine that runs the thread alone: the
        // frame goes under the same id to the next one, whose session may
        // hold them though the machine it left refuses it late.
        if (kind == "turn" || kind == "steer") && (applied.ok || self.transcripts.view(&thread).is_some_and(|view| view.held_by(node))) {
            if let Some(held) = self.inline_spent.get_mut(&thread) {
                held.answered(&applied.id, applied.ok);
            }
        }
        // A steer or a stop the node answered, either way, is done with.
        if kind == "steer" || kind == "interrupt" {
            if let Some(kept) = self.kept.get_mut(&thread) {
                kept.retain(|kept| crate::orders::frame_id(&kept.order) != applied.id);
                if kept.is_empty() {
                    self.kept.remove(&thread);
                }
            }
            self.sent_on.remove(&applied.id);
            self.orders.done(&applied.id);
        }
        // Its start stopped as its files were copied, or refused as it was
        // stopped: a stop either way, never a failure to start.
        let refused = kind == "turn" && !applied.ok && !applied.stopped && Box::pin(self.refused_as_stopped(&thread, frame_turn)).await;
        if refused {
            // Said here alone: nobody is told a turn they stopped did not start.
            eprintln!("pill-hub: thread {thread}'s node refused the start of a turn asked to stop ({}): taken as stopped", applied.error.as_deref().unwrap_or("no reason given"));
        }
        let stopped = applied.stopped || refused;
        match kind {
            "create" => {
                if applied.ok {
                    self.unmade.remove(&thread);
                    self.transcripts.set(&thread, Meta::Created(true));
                } else {
                    let why = applied.error.clone().unwrap_or_else(|| "no reason given".into());
                    eprintln!("pill-hub: a node could not make thread {thread}: {why}");
                    self.unmade.insert(thread.clone(), why);
                }
            }
            // A compaction turn of the hub's own: its end is what counts;
            // refused, the message it held back goes as it is.
            "turn" if rest.starts_with(COMPACT_MESSAGE) => {
                // Not begun because a member stopped the thread meanwhile:
                // its message leaves the queue and the record's turn ends,
                // as a turn's would; never the message run after it.
                if !applied.ok && !(stopped && Box::pin(self.compaction_stopped_before_it_began(&thread, frame_turn, rest)).await) {
                    Box::pin(self.compaction_refused(&thread, rest, applied.error.as_deref())).await;
                }
            }
            // A refusal of a turn over since, come late: the turn that runs
            // now, if any, is not the one refused, so nothing of it is let
            // go, failed or ended, and no notice says it could not start
            // ([`Runner::answers_an_older_turn`]).
            "turn" if !applied.ok && !stopped && Box::pin(self.answers_an_older_turn(&thread, frame_turn, rest)).await => {
                self.forget_older_start(&thread, frame_turn, rest);
                eprintln!("pill-hub: a node refused a turn of thread {thread} that is over ({}); the thread is left as it is", applied.error.as_deref().unwrap_or("no reason given"));
            }
            "turn" if rest.starts_with(AGAIN) => {
                self.rotation_answered(&thread, frame_turn, rest, applied.ok, applied.rotated).await;
                // A cut turn's message is the node's again; it was never
                // in the record's queue. One answered as stopped is let go
                // there, or kept to run again when the stop was the hub's
                // own ([`Runner::stopped_before_it_began`]).
                // A held turn's run again let go here leaves what it carried
                // (a steer folded in while it was held, and whose it was) on
                // the message its harness never read, which stays in flight:
                // a run that fails unread again keeps them ([`unread_with_run_again`]).
                if !(stopped && !applied.ok) && self.again.get(&thread).is_some_and(|message| message.id == rest) {
                    self.carry_run_again_onto_unread(&thread, rest);
                    self.again.remove(&thread);
                }
                if applied.ok {
                    // Its node has it: a carry-on kept on disk for it is
                    // handed (HC-R2).
                    self.pickup_begun(&thread);
                    // Its node has it: its summary was told. This clears
                    // what is noted for a run again other than a held
                    // turn's (`retry-`); a held turn's note moved onto the
                    // unread message in flight already
                    // ([`Runner::carry_run_again_onto_unread`]). One kept in
                    // flight for the words in it keeps whose they are, until
                    // its turn's end.
                    if self.in_flight.get(&thread).is_none_or(|flight| flight.message.id != rest) {
                        self.clear_steered(&thread, rest);
                    }
                    self.chunked.preps.hop_of(&thread, frame_turn, Hop::Applied);
                    let now_running = self.taken(&thread, frame_turn, rest).await;
                    // In no queue: nothing is to leave one.
                    self.chunked.preps.started(&thread, frame_turn, &self.skill_grants);
                    // Its node took it: a handoff sent with it is accepted
                    // there, and settles done whenever the turn ends.
                    if now_running {
                        if let Some(pending) = self.handoffs.get_mut(&thread) {
                            pending.go(crate::handoff::Phase::Accepted);
                        }
                    }
                    // Opened with it, as any turn: the node has the opening.
                    if let Some((digest, at)) = self.openings.remove(rest) {
                        self.transcripts.set(&thread, Meta::Opening { digest, at });
                    }
                    // What it was told of its project is noted only for the
                    // turn running now: a late answer (the thread archived
                    // or removed since) notes nothing back.
                    if now_running {
                        self.project_pulse_taken(&thread, rest);
                    } else {
                        self.project_pulses_pending.remove(rest);
                    }
                    // A carry-on that was a fresh sandbox's first turn started
                    // it from the conversation so far, as any first turn
                    // there does: later turns go on from its own session.
                    if let Some(links) = &self.sandbox_links {
                        links.mark_carried_over(&thread);
                    }
                    self.host_taken(&thread, rest);
                    self.lost_drains_taken(&thread);
                    // A fork's first turn, taken, had its conversation.
                    self.fork_carried(&thread);
                } else if stopped {
                    self.stopped_before_it_began(&thread, frame_turn, rest, true).await;
                } else {
                    self.openings.remove(rest);
                    self.project_pulses_pending.remove(rest);
                    let why = self.turn_failure(&thread, applied.error.unwrap_or_else(|| "the node refused it".into()));
                    // Refused before it ran there (the node's own checks of
                    // the target, a stale generation): the handoff failed,
                    // the slot it would leave untouched.
                    self.settle_handoff(&thread, false);
                    self.fail_turn(&thread, rest, &why).await;
                }
            }
            "turn" => {
                self.rotation_answered(&thread, frame_turn, rest, applied.ok, applied.rotated).await;
                if applied.ok {
                    self.chunked.preps.hop_of(&thread, frame_turn, Hop::Applied);
                    let now_running = self.taken(&thread, frame_turn, rest).await;
                    // Its node took it: a handoff sent with it is accepted
                    // there, and settles done whenever the turn ends.
                    if now_running {
                        if let Some(pending) = self.handoffs.get_mut(&thread) {
                            pending.go(crate::handoff::Phase::Accepted);
                        }
                    }
                    // The node holds the message: it is no longer queued.
                    // That message alone, by its id: a late answer, of a turn
                    // over since, never takes out what heads the queue now.
                    let sent = Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: rest.to_owned() });
                    if self.record.hub(queued_sent_id(&thread, frame_turn, rest), sent).await.is_ok() {
                        self.chunked.preps.hop_of(&thread, frame_turn, Hop::QueuedSent);
                    }
                    self.chunked.preps.started(&thread, frame_turn, &self.skill_grants);
                    // What lines brought while it waited for this turn goes
                    // into it now, steered in as it would have been had it
                    // come while the turn ran: never left waiting for the
                    // turn after. Only where its node keeps a steer whose
                    // turn ended before it came (`durable_steer`), and never
                    // into a turn that tries again a message put back after
                    // its turn failed: what waited apart behind it must not
                    // fail with it.
                    if now_running && !rest.starts_with(pill_record::FAILED) && self.steers_waiting_channel_messages(&thread).await {
                        let key = format!("steer-queued:{thread}:{}", frame_turn.unwrap_or(rest));
                        let turn = frame_turn.and_then(|turn| pill_proto::TurnId::parse(turn).ok());
                        let steer = SteerQueuedChannels { thread: thread.clone(), turn, message: Some(rest.to_owned()) };
                        let _ = self.record.hub(key, Command::HubSteerQueuedChannels(steer)).await;
                    }
                    if let Some((digest, at)) = self.openings.remove(rest) {
                        self.transcripts.set(&thread, Meta::Opening { digest, at });
                    }
                    if now_running {
                        self.project_pulse_taken(&thread, rest);
                    } else {
                        self.project_pulses_pending.remove(rest);
                    }
                    // Its fresh sandbox started from the conversation so far:
                    // later turns there go on from its own session. One that
                    // was refused is given it again.
                    if let Some(links) = &self.sandbox_links {
                        links.mark_carried_over(&thread);
                    }
                    // And where it moved, likewise.
                    self.host_taken(&thread, rest);
                    self.lost_drains_taken(&thread);
                    // A fork's first turn, taken, had its conversation; one
                    // refused is given it again.
                    self.fork_carried(&thread);
                } else if !stopped && Box::pin(self.remake_lost_thread(&thread, frame_turn, rest, applied.error.as_deref())).await {
                    // Its node had lost the thread: made there again with
                    // its conversation on the next turn, once.
                } else if stopped {
                    self.stopped_before_it_began(&thread, frame_turn, rest, false).await;
                } else {
                    self.openings.remove(rest);
                    self.project_pulses_pending.remove(rest);
                    let why = self.turn_failure(&thread, applied.error.unwrap_or_else(|| "the node refused it".into()));
                    // Refused before it ran there (the node's own checks of
                    // the target, a stale generation): the handoff failed,
                    // the slot it would leave untouched.
                    self.settle_handoff(&thread, false);
                    self.fail_turn(&thread, rest, &why).await;
                }
            }
            // The node has the thread's list of tools.
            "tools" => {
                if applied.ok {
                    self.transcripts.set(&thread, Meta::Tools(rest.to_owned()));
                } else {
                    // Not taken: the node noted the order as failed and
                    // answers it again from that note, so its name is
                    // spent and the list goes again under a new one.
                    eprintln!(
                        "pill-hub: a node could not take thread {thread}'s tools ({rest}): {}",
                        applied.error.as_deref().unwrap_or("no reason given")
                    );
                    self.tools.not_taken(&thread, rest);
                }
            }
            // The harness no longer waited on what it was answered: its
            // turn had ended, or it had the answer already.
            "answer" => {
                if !applied.ok {
                    eprintln!(
                        "pill-hub: an answer for thread {thread} was not taken by its node: {}",
                        applied.error.as_deref().unwrap_or("no reason given")
                    );
                }
            }
            // The node could not take the hub's leave for a run: nothing
            // waited for it any more. The room it was given is given back.
            "helper" => {
                if !applied.ok {
                    let why = applied.error.clone().unwrap_or_else(|| "its node no longer waited for leave to run it".into());
                    // A helper that never ran was never made on its node (the
                    // node let its chat go and kept no row), so the hub no
                    // longer thinks it there: the next message makes it again,
                    // never "this node has no thread". Before its turn ends, so
                    // nothing waiting is sent to the node in between.
                    let never_ran = self.transcripts.view(&thread).is_none_or(|view| view.last_seq == 0);
                    let helper = self.thread(&thread).await.is_some_and(|row| row.parent.is_some());
                    if never_ran && helper {
                        self.transcripts.set_durable(&thread, Meta::Unplaced).await;
                        self.handed.remove(&thread);
                    }
                    // The thread stays, even a helper that never ran: the hub
                    // never settles a thread; a member or an agent does.
                    self.end_turn(&thread, format!("turn-ended:{thread}:ungranted:{rest}"), HowEnded::Failed, Some(why)).await;
                }
            }
            // A steer or a stop the node could not carry out.
            "steer" => {
                if let Some(sent) = self.steers.remove(&applied.id) {
                    // Taken: one of the hub's own durable steers, which the
                    // node may hand back should the turn never take it
                    // ([`returned`]), is kept here with its words.
                    if applied.ok {
                        self.returnable.note_taken(node, &sent);
                    }
                    // Its turn was gone: what it said is not lost, unless it
                    // was only for that turn; nor where it came from, who
                    // sent it, or its files.
                    let thread = sent.thread.clone();
                    if let (false, Some(late)) = (applied.ok, Late::of_sent(sent)) {
                        self.fold(&thread, vec![late]).await;
                    }
                }
                // What was kept unsent behind it goes now, after it: never
                // into a turn whose stop its node has answered.
                let goes = applied.ok && !self.stop_answered(&thread).await;
                self.release_kept(&thread, goes).await;
            }
            "interrupt" if !applied.ok => {
                eprintln!("pill-hub: the node did not carry out {}: {}", applied.id, applied.error.as_deref().unwrap_or("no reason given"));
            }
            _ => {}
        }
    }

    /// Tells the record whether a thread's harness holds background work,
    /// when that differs from what it was last told (`hub.thread_holds_work`).
    /// `at` keeps each telling its own command. Awaited, in order: a start
    /// and an end told close together reach the record as they happened.
    /// The cache holds only what the record took (`Done`): it starts from
    /// the record's threads that hold work ([`Runner::seed_holds_work`]), so
    /// a thread not in it holds none, and one holding none is never written.
    pub(super) async fn tell_holds_work(&mut self, thread: &ThreadId, holds_work: bool, drains: bool, at: &str) {
        // What was told: held (with whether it drains), or nothing held.
        let drains = holds_work && drains;
        let told = self.holds_work.get(thread).copied() == holds_work.then_some(drains);
        // Held in a cloud sandbox: with where, should the record not know
        // (the turn it was left by ended before this word came, or a hub
        // from before never kept it). So told again then, though the same.
        let (sandbox_provider, sandbox_workspace) = match holds_work {
            true => self.work_unplaced_on_link(thread).await,
            false => (None, None),
        };
        if told && sandbox_provider.is_none() {
            return;
        }
        // With where, a word of its own: its node says the same frame again as
        // it comes back, told before with no place (by a hub from before, say).
        let placed = sandbox_provider.as_ref().map(|provider| format!(":sandbox:{provider}")).unwrap_or_default();
        let command = Command::HubThreadHoldsWork(pill_proto::command::ThreadHoldsWork { thread: thread.clone(), holds_work, drains, sandbox_provider, sandbox_workspace });
        let id = format!("holds-work:{thread}:{holds_work}:{drains}:{at}{placed}");
        match self.record.hub(id, command).await {
            Ok(applied) if !applied.replayed && applied.output == Output::Done => {
                if holds_work {
                    self.holds_work.insert(thread.clone(), drains);
                } else {
                    self.holds_work.remove(thread);
                }
            }
            // Its id told before (an earlier run of the hub said the same):
            // answered as then, nothing changed now. The cache is read again
            // from what the record holds, never taken from that answer, so
            // a thread the record still holds is never dropped from it (and
            // a later word is told again), not even when that read fails.
            Ok(applied) if applied.replayed => {
                let id = thread.clone();
                let read = Box::pin(self.record.read_fast(move |store| Ok(store.find::<Thread>(id.as_str())?.map(|row| (row.holds_work, row.holds_work_drains))))).await;
                apply_replayed_holds_work(&mut self.holds_work, thread, read);
            }
            // Skipped (a settled thread, one gone): nothing is kept, so the
            // next word is told again.
            Ok(_) => {}
            Err(err) => eprintln!("pill-hub: whether {thread} holds background work was not taken: {err}"),
        }
    }

    /// Where the background work of `thread`, over a cloud sandbox's link,
    /// runs ([`Self::placed_on_link`]), when the record knows no sandbox it
    /// runs in; none otherwise, nor for a thread on a machine or at a place.
    async fn work_unplaced_on_link(&self, thread: &ThreadId) -> (Option<pill_proto::SandboxProviderId>, Option<String>) {
        let Some(link) = self.transcripts.view(thread).and_then(|view| view.runner()).filter(|link| self.outbox.is_sandbox_link(link)) else { return (None, None) };
        match self.thread(thread).await {
            Some(row) if unplaced(&row) && row.node.is_none() && row.place.is_none() => self.placed_on_link(thread, &row, &link).await,
            _ => (None, None),
        }
    }

    /// The threads the record holds as holding background work, read once
    /// when the hub starts: the cache [`Runner::tell_holds_work`] keeps.
    pub(super) async fn seed_holds_work(&mut self) {
        let held = match self
            .record
            .read(|store| Ok(store.all::<Thread>()?.into_iter().filter(|row| row.holds_work).map(|row| (row.id, row.holds_work_drains)).collect::<Vec<_>>()))
            .await
        {
            Ok(held) => held,
            // Starts empty: a node's later "no background work" for a thread
            // the record still marks as holding it is never passed on, so
            // that thread stays held (the safe side) until the hub restarts.
            Err(err) => {
                eprintln!("pill-hub: which threads hold background work could not be read; those the record marks so stay held until the hub restarts: {err}");
                Vec::new()
            }
        };
        // Whether what each holds drains, as the record last kept it
        // (Review 2): said again by its node's next word.
        self.holds_work = held.into_iter().collect();
    }

    /// A turn of a fork was taken: the conversation it was copied with is
    /// owed no longer (`fork_carry`), so later turns go on from the session
    /// that first one started.
    pub(super) fn fork_carried(&self, thread: &ThreadId) {
        if self.transcripts.view(thread).is_some_and(|view| view.fork_carry) {
            self.transcripts.set(thread, Meta::ForkCarry(false));
        }
    }

    /// Tells the record, once for each, that the thread's running turn waits
    /// for its cloud sandbox to be made, woken or updated: its screen says so
    /// calmly.
    pub(super) async fn sandbox_readying(&mut self, thread: &ThreadId, turn: Option<&pill_proto::TurnId>, readying: pill_proto::SandboxReadying) {
        let Some(turn) = turn else { return };
        if self.sandbox_said.get(thread).is_some_and(|(t, r)| t == turn && *r == readying) {
            return;
        }
        self.sandbox_said.insert(thread.clone(), (turn.clone(), readying));
        self.tell_sandbox_status(thread, turn, Some(readying)).await;
    }

    /// How the thread's sandbox is being made ready changed on the way
    /// ([`Msg::SandboxStatus`]): said of the turn that waits for it, and of
    /// none otherwise, so one that comes late (the turn reached it, ended or
    /// was moved, or the sandbox was woken for no turn) brings nothing back.
    pub(super) async fn on_sandbox_status(&mut self, thread: &ThreadId, status: pill_proto::SandboxReadying) {
        if let Some((turn, _)) = self.sandbox_said.get(thread).cloned() {
            self.sandbox_readying(thread, Some(&turn), status).await;
        }
    }

    /// The turn reached its sandbox, or was placed at none (moved to a
    /// machine, say): what the record was told of it being made ready is
    /// over, and the turn, where it waits still, is placed again as where it
    /// may run changes ([`Runner::waiters`]). `held`: the running turn, when its row still
    /// says its sandbox is being made ready though this hub said nothing of
    /// it (the hub restarted since): cleared too, never left until the
    /// turn ends.
    pub(super) async fn sandbox_ready(&mut self, thread: &ThreadId, held: Option<&pill_proto::TurnId>) {
        match self.sandbox_said.remove(thread) {
            Some((turn, _)) => self.tell_sandbox_status(thread, &turn, None).await,
            None => {
                if let Some(turn) = held {
                    self.tell_sandbox_status(thread, turn, None).await;
                }
            }
        }
    }

    /// Told in order, on the loop: a ready said fast never comes before the
    /// wait it ends. A write to the record each time what it says changes: a
    /// few a turn at most.
    pub(super) async fn tell_sandbox_status(&self, thread: &ThreadId, turn: &pill_proto::TurnId, status: Option<pill_proto::SandboxReadying>) {
        let said = status.map(|s| match s {
            pill_proto::SandboxReadying::Starting => "starting",
            pill_proto::SandboxReadying::Waking => "waking",
            pill_proto::SandboxReadying::Updating => "updating",
        });
        // Numbered: one said, changed and said again within a millisecond (an
        // update that fails at once) is never taken for the first told twice.
        static SAID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = SAID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let id = format!("sandbox-status:{thread}:{turn}:{}:{}:{n}", said.unwrap_or("ready"), self.clock.now());
        let command = Command::HubSandboxStatus(pill_proto::command::SandboxStatusSet { thread: thread.clone(), turn: turn.clone(), status });
        let _ = self.record.hub(id, command).await;
    }

    /// Whether the thread's turn (`message`) still waits to ask for its
    /// lease again: held, its retry not yet due.
    pub(super) fn lease_still_held(&self, thread: &ThreadId, message: &str) -> bool {
        self.lease_held.get(thread).is_some_and(|held| held.message == message && held.until > self.clock.now())
    }

    /// Tells the record the thread's running turn waits for its harness's
    /// account lease, and why: once for each time it is refused, never
    /// twice the same.
    pub(super) async fn lease_waiting(&mut self, thread: &ThreadId, turn: Option<&pill_proto::TurnId>, wait: pill_proto::LeaseWait) {
        let Some(turn) = turn else { return };
        if self.lease_wait_said.get(thread).is_some_and(|(t, w)| t == turn && *w == wait) {
            return;
        }
        self.lease_wait_said.insert(thread.clone(), (turn.clone(), wait.clone()));
        self.tell_lease_wait(thread, turn, Some(wait)).await;
    }

    /// The turn was leased its account, or waits for it no more: what the
    /// record was told of it waiting is over. `held`: the running turn,
    /// when its row still says it waits though this hub said nothing of it
    /// (the hub restarted since): cleared too, never left until the turn
    /// ends.
    pub(super) async fn clear_lease_wait(&mut self, thread: &ThreadId, held: Option<&pill_proto::TurnId>) {
        match self.lease_wait_said.remove(thread) {
            Some((turn, _)) => self.tell_lease_wait(thread, &turn, None).await,
            None => {
                if let Some(turn) = held {
                    self.tell_lease_wait(thread, turn, None).await;
                }
            }
        }
    }

    /// Told in order, on the loop: a clearing never comes before the wait
    /// it ends. A write to the record each time a lease is refused, and
    /// once as it is over.
    pub(super) async fn tell_lease_wait(&self, thread: &ThreadId, turn: &pill_proto::TurnId, wait: Option<pill_proto::LeaseWait>) {
        let said = wait.as_ref().map_or_else(|| "clear".to_owned(), |w| w.attempt.to_string());
        let id = format!("lease-wait:{thread}:{turn}:{said}:{}", self.clock.now());
        let command = Command::HubLeaseWait(pill_proto::command::LeaseWaitSet { thread: thread.clone(), turn: turn.clone(), wait });
        let _ = self.record.hub(id, command).await;
    }

    /// The thread's cloud sandbox could not be made ready by `wake`: the
    /// turn that waits for it fails at once, saying why.
    pub(super) async fn on_sandbox_failed(&mut self, thread: ThreadId, wake: u64, why: String) {
        let Some(since) = self.waiting.get(&thread).copied() else { return };
        if !self.waits_for_wake_else_placed_again(&thread, wake).await {
            return;
        }
        self.wait_why.insert(thread.clone(), WaitWhy { why, start_failed: true, wake: None });
        Box::pin(self.on_no_node(thread, since)).await;
    }

    /// Whether the thread's waiting turn waits for `wake`, which made no
    /// sandbox ready: what that says is the turn's own only then. Moved to a
    /// machine since, it waits for that one, and nothing is done. So it is
    /// while the turn is being prepared, as one just moved is: it is placed
    /// in a moment, and wakes a sandbox afresh if it still needs one. Waiting
    /// for a sandbox asked for since (it was moved to another provider), it
    /// is placed again here, as `wake` may have been in the way of making
    /// that: false is answered of it too.
    async fn waits_for_wake_else_placed_again(&mut self, thread: &ThreadId, wake: u64) -> bool {
        let Some(waited) = self.wait_why.get(thread).and_then(|waits| waits.wake) else { return false };
        if self.chunked.preps.flight.contains_key(thread) {
            return false;
        }
        if waited != wake {
            self.dispatch(thread, None, false).await;
        }
        waited == wake
    }

    /// No more cloud sandboxes may be awake, and the thread's running turn
    /// needs its own: the turn, which nothing took yet, goes back to wait in
    /// the queue for room, the same turn, its role's room free meanwhile.
    /// One its sandbox was handed or began, or a watch's probe, fails for
    /// now as any its sandbox is not ready for.
    /// `limits`: each one found full, for the line it waits in.
    pub(super) async fn on_sandbox_full(&mut self, thread: ThreadId, wake: u64, provider: Option<pill_proto::SandboxProviderId>, limits: Vec<Option<pill_proto::SandboxProviderId>>, why: String) {
        let Some(since) = self.waiting.get(&thread).copied() else { return };
        if !self.waits_for_wake_else_placed_again(&thread, wake).await {
            return;
        }
        let view = self.transcripts.view(&thread).unwrap_or_default();
        let row = self.thread(&thread).await.filter(|row| row.state == ThreadState::Running);
        let handed = view.turn_open || row.as_ref().and_then(|row| row.queued.first()).is_some_and(|first| sent_parts(&view.sent).1 == first.id);
        let turn = row.and_then(|row| row.turn).filter(|_| !handed && self.limit_watch.anchor_of(&thread).is_none());
        if let (Some(turn), Some(links)) = (turn, self.sandbox_links.clone()) {
            let id = format!("sandbox-wait:{thread}:{turn}:{since}");
            let command = Command::HubTurnSandboxWait(pill_proto::command::TurnSandboxWait { thread: thread.clone(), turn, provider });
            if self.record.hub(id, command).await.is_ok_and(|applied| matches!(applied.output, Output::Queued { .. })) {
                self.no_longer_waits(&thread);
                self.sandbox_said.remove(&thread);
                // Prepared anew once let in, with what heads its queue then.
                self.prepared_takes.remove(&thread);
                self.chunked.preps.ahead.remove(&thread);
                links.waits_for_room(limits);
                return;
            }
        }
        // Short of room, never a start that failed: it is tried again as any
        // that waited is.
        self.wait_why.insert(thread.clone(), WaitWhy { why, start_failed: false, wake: None });
        Box::pin(self.on_no_node(thread, since)).await;
    }

    pub(super) async fn on_no_node(&mut self, thread: ThreadId, since: Millis) {
        if self.waiting.get(&thread) != Some(&since) {
            return;
        }
        // Somewhere to run it may have come: its turn is being prepared, and
        // is placed in a moment. Looked at again once it was.
        if self.chunked.preps.flight.contains_key(&thread) {
            self.later(PREP_LOOK_AGAIN, Msg::NoNodeCheck { thread, since });
            return;
        }
        // Machines are there to run it, only full: it waits for their room
        // in the record's queue, never failed for want of a node. Looked at
        // again now and then all the same, for a machine that takes no work
        // any more without having gone away.
        if self.waits_for_room.contains(&thread) && self.thread(&thread).await.is_some_and(|row| row.state == ThreadState::Running) {
            self.later(Duration::from_millis(self.config.no_node_ms), Msg::NoNodeCheck { thread: thread.clone(), since });
            self.dispatch(&thread, None, false).await;
            return;
        }
        self.waits_for_room.remove(&thread);
        self.waiting.remove(&thread);
        self.chunked.preps.ahead.remove(&thread);
        self.sandbox_said.remove(&thread);
        let (said, start_failed) = self.wait_why.remove(&thread).map_or((None, false), |waited| (Some(waited.why), waited.start_failed));
        let Some(mut row) = self.thread(&thread).await else { return };
        if row.state != ThreadState::Running {
            return;
        }
        // A carry-on its node was handed and never began, that node gone:
        // still to be run, as when its node goes away ([`Runner::on_away`]),
        // so it parks below as one never handed does. Kept as handed, it
        // would stay ahead of the queue in memory alone, asked for again the
        // moment this turn ends, or never.
        if self.again_handed(&thread) && !self.transcripts.view(&thread).is_some_and(|view| view.turn_open) {
            self.transcripts.set(&thread, Meta::Sent(String::new()));
            self.handed.remove(&thread);
            // Its turn stopped meanwhile (the stop kept for that node): it
            // goes, as the stop would have taken it, someone's words in it
            // held.
            if self.is_user_stopped(&thread, row.turn.as_ref()) {
                Box::pin(self.forget_pickup(&thread, Forget::Stop)).await;
                // All the turn was to run: over as any stopped one, never as
                // one that could not start.
                if !self.again.contains_key(&thread) {
                    let turn = row.turn.as_ref().map(ToString::to_string);
                    Box::pin(self.stop_unsent(&thread, turn.as_deref(), None)).await;
                    return;
                }
                let Some(now) = self.thread(&thread).await else { return };
                row = now;
            }
        }
        // Stopped meanwhile: over as any stop of a turn never begun.
        if self.is_user_stopped(&thread, row.turn.as_ref()) && Box::pin(self.settle_stop_beside_idle(&row)).await {
            return;
        }
        let why = said.as_deref().unwrap_or("no node was there to run it");
        if let Some(first) = row.queued.first() {
            self.refused.insert(thread.clone(), first.id.clone());
        }
        // An outage probe of a harness's watch that found no node: no
        // notice, it simply waits on the outage again.
        let probe = self.limit_watch.anchor_of(&thread).map(|anchor| anchor.harness.clone());
        // A pickup it held and never handed waits in its queue for a node
        // (HC-R2 P2-1): nobody is told the turn could not start.
        let parked = self.park_pickup(&thread, &row, since.max(0) as u64, false).await;
        // Its worker's claims settled while its pickup waited: let go for
        // good, its turn ended already, and nobody told; an outage probe
        // among them is let go by its watch rather than parked on it again.
        if parked == ParkOutcome::Fenced {
            if let Some(harness) = probe {
                if self.limit_watch.canary_harness(&thread).is_some() {
                    let every = self.limit_watch_every().as_millis() as u64;
                    self.limit_watch.canary_failed(&harness, self.clock.now(), every);
                }
                self.watch_forget(&thread, CLAIMS_SETTLED);
            }
            return;
        }
        let parked = parked == ParkOutcome::Parked;
        // A message parked for its cloud sandbox whose wake could not
        // reach it parks again, until its time to live (HC-R2 FU-2 F3).
        // So does a message its sandbox was handed and never began, its
        // link gone before the turn did and the sandbox not reached again
        // (parked for the first time here when this comes before the away
        // wait does).
        let view = self.transcripts.view(&thread).unwrap_or_default();
        let handed = !view.turn_open && row.queued.first().is_some_and(|first| sent_parts(&view.sent).1 == first.id);
        if handed {
            // Handed and never begun: still to be run, as when its node
            // goes away ([`Runner::on_away`]). Never taken for delivered as
            // the turn ends (`delivered`), so it stays in its queue.
            self.transcripts.set(&thread, Meta::Sent(String::new()));
            self.handed.remove(&thread);
        }
        // A message never handed, whose sandbox could not be made ready for
        // now (its provider not reached, slow, down, full or rate limited),
        // parks for it too, the first time as well: cloud providers coming
        // back send no `NodeUp`, so refused it would wait for good. One
        // refused for good (a key, a bill, what was asked) never parks, and
        // one parked before is let go, so the failure is said, once per
        // message; so is one whose repository's clone was too slow a few
        // times over.
        let transient = !handed && said.as_deref().is_some_and(is_transient_sandbox_start_error);
        let permanent = !handed && said.as_deref().is_some_and(is_permanent_sandbox_start_error);
        let slow = !handed && said.as_deref().is_some_and(is_slow_clone_start_error);
        let slow_spent = slow && self.slow_clones_spent(&thread, &row);
        if (permanent || slow_spent) && !parked && probe.is_none() {
            Box::pin(self.let_go_unstarted(&thread, &row, slow_spent)).await;
        }
        let unstarted = if parked || probe.is_some() || permanent || slow_spent { ParkUnstarted::NotParked } else { Box::pin(self.park_unstarted(&thread, &row, handed || transient, slow)).await };
        // Waiting in its queue to be tried again (a pickup, or a message
        // its sandbox never began): its turn ended for now, interrupted as
        // when its node goes away ([`Runner::on_away`]), never failed, so
        // a helper's parent still waits on it and nobody is told it
        // stopped. One let go past its time to live failed, said once
        // already ([`Runner::unstarted_expired`]).
        let parked_for_retry = parked || unstarted == ParkUnstarted::Parked;
        let quiet = parked_for_retry || unstarted == ParkUnstarted::Expired;
        // Its sandbox could not be started, for a reason not known to pass
        // (one for good, or a clone too slow too often, among them): marked
        // so, or each node of the workspace coming up would start it to fail
        // again. Never one that waited for a machine, or its provider's
        // pool, to connect: that coming up is what runs it.
        let lasts = start_failed && said.as_deref().is_some_and(|why| slow_spent || !is_transient_sandbox_start_error(why));
        if lasts && !quiet && probe.is_none() && self.sandbox_held(&thread, &row).await {
            if let Some(head) = self.refused.get(&thread).cloned() {
                self.sandbox_start_refused.insert(thread.clone(), head);
            }
        }
        // What this turn was to run: a carry-on ahead of the queue still
        // (one its node began, say: never parked above), else the queue's
        // head.
        let ahead = self.again.get(&thread).filter(|_| !parked).map(|again| again.id.clone());
        let (outcome, how) = if parked_for_retry && probe.is_none() { (TurnOutcome::Interrupted, HowEnded::Interrupted) } else { (TurnOutcome::Failed, HowEnded::Failed) };
        // Its crash counts go on through the turn the pickup waits for,
        // as when its node goes away ([`Runner::on_away`]).
        let kept = self.transcripts.view(&thread).and_then(|view| view.resumed);
        self.transcripts.set(&thread, Meta::Outcome { outcome, error: Some(why.into()) });
        let ended = self.end_turn(&thread, format!("turn-ended:{thread}:no-node:{since}"), how, Some(why.into())).await;
        if let Some(harness) = probe {
            if self.limit_watch.canary_harness(&thread).is_some() {
                let every = self.limit_watch_every().as_millis() as u64;
                self.limit_watch.canary_failed(&harness, self.clock.now(), every);
            }
            self.repark_outage_probe(&harness, &thread).await;
            return;
        }
        if parked_for_retry && kept.is_some() {
            self.transcripts.set_durable(&thread, Meta::Resumed(kept)).await;
        }
        if ended && !quiet {
            let (text, key) = no_node_notice(&thread, why, ahead.as_deref(), row.queued.first().map(|first| first.id.as_str()), since);
            self.notice(text, key, Some(&thread)).await;
        }
    }

    /// A node took a turn's message: until it shows the turn begin, the
    /// hub keeps watch, so a message taken and never run (a frame the node
    /// had done before, a harness that never began) cannot leave the
    /// thread running for good.
    pub(super) async fn taken(&mut self, thread: &ThreadId, turn: Option<&str>, message: &str) -> bool {
        let row = self.thread(thread).await.filter(|row| row.state == ThreadState::Running);
        let current = row.as_ref().and_then(|row| row.turn.as_ref()).map(|turn| turn.to_string());
        // A late answer for a frame of an earlier turn (sent again after a
        // reconnect) says nothing of the turn running now.
        let Some(row) = row.filter(|_| current.is_some() && (turn.is_none() || turn.map(str::to_owned) == current)) else {
            return false;
        };
        // Its node's word that it took the frame, come late (#26999): the
        // message is taken all the same (`true`), but a turn whose end is
        // being probed, or whose node wrote an end the record was never
        // told of, is left to that end, nothing watched; one begun and
        // dropped with no end is watched as a stale turn, never as a
        // message its node never began.
        if self.delegation_probing(thread) {
            return true;
        }
        let view = self.transcripts.view(thread).unwrap_or_default();
        if self.untold_end(&row, &view) {
            return true;
        }
        if self.began_unended(thread, row.turn.as_ref(), &view) {
            let wait = self.taken_wait_of(&row, &view);
            self.watch_handed_over_in(thread, current, format!("{STALE}{thread}"), wait);
            return true;
        }
        self.watch_handed_over(thread, current, message.to_owned());
        true
    }

    /// Whether the hub holds every piece the thread's node said it had
    /// written: until it does, what it shows of the thread may be behind.
    pub(super) fn holds_all(&self, thread: &ThreadId, view: &ThreadView) -> bool {
        self.node_seq.get(thread).is_none_or(|seq| view.last_seq >= *seq)
    }
}

/// The folder a thread is made in where its turn runs now: in a cloud
/// sandbox, the sandbox's workspace (`workspace`), never a machine's folder,
/// which is not there; on a machine, the folder it was started in, unless
/// it moved there (Thread Mobility): that folder is the machine it left's,
/// so none, and the node gives it one of its own (a node it comes back to
/// has it made already, in its folder). An older `pill-node` that does not
/// read `moved` never fails on a folder it does not have.
pub(super) fn made_in(in_sandbox: bool, moved: bool, folder: Option<&String>, workspace: impl FnOnce() -> Option<String>) -> Option<String> {
    if in_sandbox {
        return workspace();
    }
    folder.filter(|_| !moved).cloned()
}

/// Whether a thread made in a `folder` on a machine gets a git worktree of
/// its own there: one that edits does, unless it was started to work in the
/// folder itself ([`Thread::shares_folder`]). Never heeded in an Isolated VM
/// (`in_vm`), where no such thread's turn is sent ([`never_in_vm`]). None in
/// a cloud sandbox, which has its own workspace.
pub(super) fn gets_worktree(in_sandbox: bool, in_vm: bool, folder: bool, reads_only: bool, shares_folder: bool) -> bool {
    !in_sandbox && folder && !reads_only && (in_vm || !shares_folder)
}

/// Whether `row`'s turn, placed in an Isolated VM (`in_vm`), is never sent
/// there: it edits the folder it was given itself
/// ([`Thread::shares_folder`]), which its node would share into the VM to be
/// written in, and the person's own git would run what was written from in
/// there (a checkout's hooks). Asked at each turn, as where it runs and
/// whether its role only reads may have changed since it was made.
pub(super) fn never_in_vm(in_vm: bool, row: &Thread, reads_only: bool) -> bool {
    in_vm && row.shares_folder && row.folder.is_some() && !reads_only
}

/// The threads whose own folders in a node's state (`<data>/threads/<id>`)
/// `row` may work in, as [`CreateThread::folder_threads`] and
/// [`StartTurn::folder_threads`] tell its node. Its own always first; then
/// its line, walked up both the threads it comes from (`origin` a thread:
/// a helper's starter) and the thread it was forked from (`parent` as
/// [`pill_proto::ParentAs::Fork`]), so a fork, a fork of a fork and a
/// helper a fork starts keep the line of what they were copied from; at
/// most [`pill_record::LINEAGE_MOST`] threads, each once, never round a
/// loop. Each one only while `row` still sees it
/// ([`pill_proto::sees_thread`]): the walk stops at one gone from the
/// record or across a sealed wall, and never goes on through it.
///
/// Then, for `row` and each of its line a member or the hub started
/// (`origin` [`pill_proto::ThreadOrigin::Member`] or [`pill_proto::ThreadOrigin::Hub`]), the thread
/// whose own folder its folder names (`.../threads/<id>/...`, wherever the
/// node keeps its data): a member may point a thread at any folder, so one
/// named so is kept, only if it is still in the record and `row` sees it.
/// Never for a thread an agent started (`origin` a thread), a routine's,
/// a channel's, an import's or a View's: theirs is no member's word.
pub(crate) fn allowed_threads_of(store: &pill_record::SqliteStore, row: &Thread) -> Result<Vec<ThreadId>, pill_record::StoreError> {
    let mine = crate::reach::reaching(store, row)?;
    let sees = |other: &Thread| -> Result<bool, pill_record::StoreError> { Ok(pill_proto::sees_thread(&mine, &crate::reach::reaching(store, other)?)) };
    let mut allowed = vec![row.id.clone()];
    // Those of the line a member's word stands for: `row` itself, then each
    // ancestor seen.
    //
    // Invariant: the origin stands in for who named `Thread.folder`. That
    // holds only because `folder` is set when a thread is created and never
    // after, and an agent always creates with `origin: Thread`. A future
    // command that lets an agent set `folder` on a Member- or Hub-origin
    // thread would let it name another thread's folder here and widen
    // `folder_threads`: it must not, or this must check who set it.
    let mut named_by_member: Vec<Option<String>> = Vec::new();
    if matches!(row.origin, pill_proto::ThreadOrigin::Member { .. } | pill_proto::ThreadOrigin::Hub { .. }) {
        named_by_member.push(row.folder.clone());
    }
    let mut next = line_step(row);
    while allowed.len() < pill_record::LINEAGE_MOST {
        let Some(id) = next else { break };
        if allowed.contains(&id) {
            break;
        }
        // Gone, or across a wall it does not see: neither kept nor walked
        // through.
        let Some(other) = store.find::<Thread>(id.as_str())? else { break };
        if !sees(&other)? {
            break;
        }
        allowed.push(id);
        if matches!(other.origin, pill_proto::ThreadOrigin::Member { .. } | pill_proto::ThreadOrigin::Hub { .. }) {
            named_by_member.push(other.folder.clone());
        }
        next = line_step(&other);
    }
    for folder in named_by_member.iter().flatten() {
        for id in folder_names_threads(folder) {
            if allowed.len() >= pill_record::LINEAGE_MOST || allowed.contains(&id) {
                continue;
            }
            let Some(other) = store.find::<Thread>(id.as_str())? else { continue };
            if sees(&other)? {
                allowed.push(id);
            }
        }
    }
    Ok(allowed)
}

/// The next thread up `row`'s line ([`allowed_threads_of`]): the thread it
/// comes from, or else the one it was forked from.
fn line_step(row: &Thread) -> Option<ThreadId> {
    if let pill_proto::ThreadOrigin::Thread { thread } = &row.origin {
        return Some(thread.clone());
    }
    row.parent.as_ref().filter(|parent| parent.parent_as == pill_proto::ParentAs::Fork).map(|parent| parent.thread.clone())
}

/// The threads whose own folders in a node's state `folder` names: each
/// `threads/<id>` in it whose `<id>` reads as a thread's, wherever the
/// node keeps its data (`~/.pill/node`, or elsewhere by `PILL_NODE_DATA`).
pub(crate) fn folder_names_threads(folder: &str) -> Vec<ThreadId> {
    let parts: Vec<&str> = folder.split(['/', '\\']).filter(|part| !part.is_empty()).collect();
    let mut named = Vec::new();
    for pair in parts.windows(2) {
        if pair[0] == "threads" {
            if let Ok(id) = ThreadId::parse(pair[1]) {
                if !named.contains(&id) {
                    named.push(id);
                }
            }
        }
    }
    named
}

/// What is told of a turn of `thread` that found nowhere to run (`why`), and
/// the notice's key ([`Runner::on_no_node`]). One per message, as a refused
/// turn's is ([`Runner::fail_turn_as`]): tried again (a node came, a setting
/// changed) and failed again, it is a new turn, and nobody is told of it
/// twice. The message is the carry-on the hub keeps `ahead` of the queue,
/// else the queue's `first`; with neither, the turn is named by when it
/// began to wait (`since`), and nothing is said to wait still.
fn no_node_notice(thread: &ThreadId, why: &str, ahead: Option<&str>, first: Option<&str>, since: Millis) -> (String, String) {
    let could_not = format!("A turn in thread {thread} could not start: {why}.");
    let (text, of) = match (ahead, first) {
        (Some(again), _) => (format!("{could_not} {FAILED_RUNS_AGAIN}"), again.to_owned()),
        (None, Some(first)) => (format!("{could_not} {FAILED_QUEUED}"), first.to_owned()),
        (None, None) => (could_not, since.to_string()),
    };
    (text, format!("no-node:{thread}:{of}"))
}

/// Whether a thread's next message gathers for a moment before its turn is
/// asked for, so what comes close together is one turn: what the record
/// told it (`told:`), and the end of its jobs (`job-ended:`), which jobs
/// ending close together join in the record.
pub(super) fn gathers(first: &QueuedMessage) -> bool {
    matches!(first.by, Actor::Hub) && (first.id.starts_with(pill_record::TOLD) || first.id.starts_with(pill_record::JOB_ENDED_MSG))
}

/// How much longer a thread's queue gathers before its turn is asked for
/// ([`gathers`]): what is left of `gather_ms` since its head was queued.
/// Nothing is left when gathering is off, when the head does not gather,
/// when anything behind it does not gather (a member's or a peer's
/// message waits on no window), or when the head has waited the window
/// out already (behind a running turn, or the runner's backlog). A head
/// queued after `now` (a clock that went back) waits the whole window.
pub(super) fn remaining_gather_wait(queued: &[QueuedMessage], now: Millis, gather_ms: u64) -> Duration {
    let Some(first) = queued.first() else {
        return Duration::ZERO;
    };
    if gather_ms == 0 || !gathers(first) || queued.iter().skip(1).any(|message| !gathers(message)) {
        return Duration::ZERO;
    }
    let age_ms = u64::try_from(now.saturating_sub(first.at)).unwrap_or(0);
    Duration::from_millis(gather_ms.saturating_sub(age_ms))
}

/// Why a turn has no harness to start in, in words that say what its thread
/// does name: its role's harness (`role_harness`) is passed over by a thread
/// put on a model of its own (`chosen`), so a role that names one is never
/// said to name none. `model`: what the turn would run on. With neither a
/// model nor a role's harness, as on a fresh install, there is nothing of its
/// own to say: it says what to do instead.
pub(super) fn no_harness_why(row: &Thread, role_harness: Option<&str>, model: Option<&str>) -> String {
    let why = match (row.chosen, row.role.is_some(), model, role_harness) {
        (_, _, None, None) => return "there is no model to run it on. Connect a harness or pick a model".to_owned(),
        (true, _, Some(m), Some(h)) => format!("it chose model `{m}` without a harness (overriding its role's harness `{h}`), and `{m}` does not uniquely decide a harness"),
        (true, _, Some(m), None) => format!("it chose model `{m}` without a harness, and `{m}` does not uniquely decide a harness"),
        (true, _, None, Some(_)) => "its chosen configuration names neither a harness nor a model that decides one".to_owned(),
        (false, true, Some(m), Some(h)) => format!("its role's harness `{h}` was not applied to model `{m}` and `{m}` does not uniquely decide another harness"),
        (false, true, None, Some(h)) => format!("its role's harness `{h}` could not be paired and no model decides another harness"),
        (false, true, Some(m), None) => format!("its role names none and model `{m}` does not uniquely decide one"),
        (false, false, Some(m), _) => format!("it has no role and model `{m}` does not uniquely decide a harness"),
        (false, false, None, Some(_)) => "it has no role and no model to decide a harness".to_owned(),
    };
    format!("no harness is named for this thread: {why}")
}

/// Whether a hand-over noted for the turn `handed` holds the turn the
/// record runs now (`running`) open ([`Runner::handed_running`]): only the
/// same turn's, or one where either names none.
pub(super) fn handed_for(handed: Option<&str>, running: Option<&str>) -> bool {
    match (handed, running) {
        (Some(handed), Some(running)) => handed == running,
        _ => true,
    }
}

/// Where on a machine a turn is said to run, in the id `hub.turn_started` is
/// told by: its Isolated VM apart from the machine itself, so the same turn
/// placed again in the other is judged anew.
fn begun_at(node: &NodeId, in_vm: bool) -> String {
    if in_vm { format!("{node}:vm") } else { node.to_string() }
}

/// The words of `hub.turn_started`'s refusal of where a turn was placed
/// (`TURN_PLACEMENT_REFUSED`), without its lead: what the turn's failure
/// says, as a refusal read before it is placed says it. Any other refusal:
/// none.
pub(super) fn placement_refusal(reason: &str) -> Option<&str> {
    reason.strip_prefix(pill_record::TURN_PLACEMENT_REFUSED).map(|rest| rest.trim_start_matches(':').trim_start())
}

/// What is allowed for an opening's rules, its registry note and its
/// heavy-jobs rule added after the record's opening is read, in tokens.
const HANDOFF_OPENING_MARGIN: u64 = 2_000;

/// About what a target harness's own system prompt and tools take, for
/// the calibration of a handoff's estimate ([`crate::handoff::calibration`]).
const HANDOFF_HARNESS_TOKENS: u64 = 12_000;

/// Why a turn moving a thread to `harness` is not sent to its node: one
/// from before threads were carried to another harness, or (`drains`) one
/// that cannot leave the harness it leaves finishing its work (NH-3).
#[inline(never)]
fn older_node_refusal(harness: &str, drains: bool) -> String {
    if drains {
        format!("this thread goes on in {harness} from this turn, and its harness still finishes work in the background on a machine whose pill.dev cannot leave it finishing there: it moves once that work is done, or update pill.dev there")
    } else {
        format!("this thread goes on in {harness} from this turn, and the machine it runs on has a pill.dev from before threads were carried safely to another harness: update pill.dev there")
    }
}

/// A turn's native resume (NH-3) is stamped with the fingerprint of the
/// very frame it goes in ([`pill_proto::wire::turn_fingerprint`]).
#[inline(never)]
pub(super) fn stamp_fingerprint(start: &mut StartTurn) {
    let fingerprint = pill_proto::wire::turn_fingerprint(start);
    if let Some(delta) = start.handoff.as_mut().and_then(|handoff| handoff.delta.as_mut()) {
        delta.expected_fingerprint = fingerprint;
    }
}

/// What a settled handoff is said as in the hub's log (NH-3 telemetry, spec
/// D.2, Review 1 M12): how it settled, how it resumed, and what its target
/// reported it used (`actual_tokens`) against what was estimated.
#[inline(never)]
fn handoff_settled_told(thread: &ThreadId, pending: &crate::handoff::Pending, done: bool, used: Option<u64>) {
    let estimated = match &pending.entry {
        pill_proto::transcript::EntryBody::Handoff { carried_tokens, .. } => carried_tokens.unwrap_or(0),
        _ => 0,
    };
    eprintln!(
        "pill-hub: handoff settled thread={thread} generation={} from_harness={} to_harness={} done={done} resume_path={} estimated_tokens={estimated} actual_tokens={}",
        pending.generation,
        pending.from_harness.as_deref().unwrap_or("-"),
        pending.to_harness,
        if pending.resumed { "delta" } else { "canonical" },
        used.map_or_else(|| "-".to_owned(), |used| used.to_string()),
    );
}

/// What a compiled handoff is said as in the hub's log (NH-3 telemetry):
/// its tier, how it resumes, what it carries and the window it fits.
#[inline(never)]
fn nh3_told(thread: &ThreadId, compiled: &crate::handoff::Prepared, shrinks: bool, target_window: u64) {
    let payload = &compiled.payload;
    eprintln!(
        "pill-hub: handoff compiled thread={thread} from_harness={} to_harness={} tier={} mode={:?} resume_path={} estimated_tokens={} target_window={target_window} drains={} brief_source={}",
        payload.from_harness.as_deref().unwrap_or("-"),
        payload.to_harness,
        if shrinks { 0 } else { crate::handoff::tier_of(payload.mode) },
        payload.mode,
        if payload.delta.is_some() { "delta" } else { "canonical" },
        payload.carried_tokens,
        payload.drains,
        if compiled.asked.is_some() { "brief" } else { "none" },
    );
}

/// The window a handoff to `harness`/`model` is fitted to: the model's, as
/// the account that runs it there says ([`crate::handoff::target_caps`]).
pub(super) fn handoff_caps(harness: &str, model: Option<&str>, source: Option<&str>, workspace: Option<&Workspace>, accounts: &[pill_proto::Account], models: &[pill_proto::Model]) -> crate::handoff::TargetCaps {
    let routing = workspace.map(|w| w.routing.clone()).unwrap_or_default();
    let pill_router = workspace.and_then(|w| w.pill_router.as_ref());
    // Its own account, or the API provider it is routed to (pi, OpenCode
    // or any harness on a provider; a multi-source one's that serves the
    // model). Pill-router names no account of the workspace's: its models
    // fall back to their family's window.
    let row = model.and_then(|model| models.iter().find(|m| m.name == model));
    let auth = pill_proto::api::resolve_turn_auth_of(harness, row, model, source, &routing, accounts, pill_router);
    let on_account = auth.account().or_else(|| auth.api()).and_then(|name| accounts.iter().find(|a| a.name == name));
    crate::handoff::target_caps(model, on_account, models)
}

/// Tells the runner a handoff's brief came back, or not: told once, by
/// [`BriefTold::tell`], or as none when the task that writes it ends any
/// other way (a panic, the runtime dropping it), so the turn held for it is
/// never held for good.
struct BriefTold {
    tx: mpsc::UnboundedSender<Msg>,
    thread: ThreadId,
    key: crate::transcripts::ProjectionKey,
    told: bool,
}

impl BriefTold {
    fn new(tx: mpsc::UnboundedSender<Msg>, thread: ThreadId, key: crate::transcripts::ProjectionKey) -> BriefTold {
        BriefTold { tx, thread, key, told: false }
    }

    fn tell(&mut self, brief: Option<String>) {
        self.told = true;
        let _ = self.tx.send(Msg::HandoffBrief { thread: self.thread.clone(), key: self.key, brief });
    }
}

impl Drop for BriefTold {
    fn drop(&mut self) {
        if !self.told {
            let _ = self.tx.send(Msg::HandoffBrief { thread: self.thread.clone(), key: self.key, brief: None });
        }
    }
}

/// How long after a node that keeps slots draining is back the slots its
/// threads drained when it went for good are said lost (NH-3, Review 2
/// P2-8b): past the slots it says it still has, which it says at once.
const LOST_DRAINS_GRACE: Duration = Duration::from_secs(3);

/// Why a turn placed in its node's Isolated VM is not sent to `name`, a
/// node from before them: it would run it on its machine.
pub(super) fn no_vm_there(name: &str) -> String {
    format!("{name} runs a version of pill that cannot run an Isolated VM: update it there")
}

/// The Isolated VM a turn was placed in (`isolated`), as the connection it
/// is handed on (`speaks`) takes it: refused, saying why, where that one
/// runs none, or cannot be told to keep it narrower than the default
/// network. A network no narrower is not named to one that reads none.
pub(super) fn isolated_on(isolated: Option<pill_proto::vm::Isolation>, speaks: &Speaks, name: impl Fn() -> String) -> Result<Option<pill_proto::vm::Isolation>, String> {
    let Some(mut isolation) = isolated else { return Ok(None) };
    if !speaks.microvm {
        return Err(no_vm_there(&name()));
    }
    if !speaks.microvm_network {
        if isolation.network.as_ref().is_some_and(|network| network.narrows_default()) {
            return Err(format!("{} cannot keep this thread's VM off the network: update it", name()));
        }
        isolation.network = None;
    }
    Ok(Some(isolation))
}

/// Whether a turn sent to a node says there at once what its thread's
/// draining slots lost (NH-3 Review 2b): always where the thread was just
/// placed or is made by this turn (nothing drains for it there, and
/// [`Runner::say_lost_drains_on`] passes over a thread not made yet), and
/// where its node keeps no slots draining. A turn of a thread already there, on a node that keeps slots
/// draining, waits for [`LOST_DRAINS_GRACE`]: the node, just back, may
/// still say it drains them ([`Runner::on_draining_slots`]).
pub(super) fn says_lost_drains_at_dispatch(placed_or_made: bool, node_keeps_drains: bool) -> bool {
    placed_or_made || !node_keeps_drains
}

/// The harness options a turn runs with: its role's context window, where
/// it caps it (`modelOptions.contextWindow`); none otherwise. Never another
/// model.
pub(super) fn model_options_of(window: Option<pill_proto::ContextWindow>) -> serde_json::Map<String, serde_json::Value> {
    let mut options = serde_json::Map::new();
    if window == Some(pill_proto::ContextWindow::Cap200k) {
        options.insert("contextWindow".into(), serde_json::json!(pill_proto::ContextWindow::Cap200k.as_str()));
    }
    options
}

/// The session of a slot still draining that a turn takes up again live
/// ([`Runner::delta_resume`]): the context it had in use as it was left.
#[derive(Clone, Copy, Debug)]
pub(super) struct LiveSlot {
    used: Option<u64>,
}

/// What a compaction turn is sent with, read as its message's turn would
/// be ([`Runner::send_compaction`]).
pub(super) struct CompactSend {
    pub(super) node: NodeId,
    pub(super) connection: u64,
    /// What that connection reads.
    pub(super) speaks: Speaks,
    /// As [`Runner::turn_mcp_servers`] is told it.
    pub(super) judged: Judged,
    pub(super) after_seq: u64,
    pub(super) harness: String,
    pub(super) runs: Runs,
    pub(super) workspace: Option<Workspace>,
    pub(super) accounts: Vec<pill_proto::Account>,
    pub(super) model_row: Option<pill_proto::Model>,
    pub(super) models: Vec<pill_proto::Model>,
    pub(super) token: String,
    pub(super) quiet_after_ms: Option<u64>,
    pub(super) ask_before: AskBefore,
    pub(super) reads_only: bool,
    pub(super) in_sandbox: bool,
    pub(super) sandbox_provider: Option<pill_proto::SandboxProviderId>,
    pub(super) isolated: Option<pill_proto::vm::Isolation>,
    pub(super) host_access: bool,
    pub(super) on_assistant: bool,
    pub(super) window: Option<pill_proto::ContextWindow>,
    /// Its prompt cache lifetime ([`ContextPolicy::cache_ttl_for`]): kept on
    /// its compaction turn's frame, so `/compact` never drops a 1h session
    /// back to the CLI's default.
    pub(super) prompt_cache_ttl: Option<pill_proto::PromptCacheTtl>,
    /// Its project takes no AI attribution ([`super::context::Ready::no_ai_attribution`]):
    /// its frame keeps the option its turns carry, so a live-applied
    /// setting is never flipped off around `/compact`.
    pub(super) no_ai_attribution: bool,
    pub(super) instructions: String,
    /// The message the compaction holds back ([`Compacting::waiting`]).
    pub(super) waiting: String,
    pub(super) folder_threads: Vec<ThreadId>,
}

impl Runner {
    /// Hands a compaction turn ([`compaction`]) where the thread's message
    /// was about to go: signed in, slotted and configured as that turn
    /// would be, so its harness's session is the one compacted, and told
    /// only `/compact` and what to keep. The message stays in its queue.
    /// False where it could not be signed in or slotted: counted as tried
    /// in the record's turn, and the message goes as it is.
    pub(super) async fn send_compaction(&mut self, thread: &ThreadId, row: &Thread, send: CompactSend) -> bool {
        let CompactSend { node, connection, speaks, judged, after_seq, harness, runs, workspace, accounts, model_row, models, token, quiet_after_ms, ask_before, reads_only, in_sandbox, sandbox_provider, isolated, host_access, on_assistant, window, prompt_cache_ttl, no_ai_attribution, instructions, waiting, folder_threads } = send;
        let message = format!("{COMPACT_MESSAGE}{}-{}", self.record.revision().0, self.next_compact_seq);
        self.next_compact_seq += 1;
        let turn_key = row.turn.as_ref().map(ToString::to_string);
        let pill_router = workspace.as_ref().and_then(|w| w.pill_router.clone());
        let full = workspace.map(|w| w.routing).unwrap_or_default();
        let routing = pill_proto::api::routing_for_turn_of(&harness, model_row.as_ref(), runs.model.as_deref(), runs.source.as_deref(), &full, &accounts, pill_router.as_ref()).into_owned();
        let keeps_grant = pill_proto::api::keeps_account_grant(&harness, &full, &routing, &accounts);
        let on_account = pill_proto::api::harness_auth(&harness, &routing, &accounts).account().and_then(|name| accounts.iter().find(|a| a.name == name));
        let feed = self.gateway.as_ref().map(|g| g.feed().clone());
        let lease_model = model_named_for(runs.model.as_deref(), runs.effort.as_deref(), &harness, &wire::TurnAuth::Account { grant: None }, model_row.as_ref(), on_account);
        let turn = crate::grants::TurnOf { thread: Some(thread.as_str()), message: Some(&message), turn: turn_key.as_deref(), model: lease_model.as_deref(), keeps_grant };
        let (auth, back) = self.grants.for_turn(feed.as_deref(), &node, &harness, &routing, &accounts, turn, self.clock.now()).await;
        if let Some(back) = back {
            self.transcripts.send_after(&node, &HubFrame::Grant(back));
        }
        // Standalone ([`Runner::send_standalone_compaction`]): no message
        // of the record's waits behind it.
        let standalone = waiting.is_empty();
        // The member's `thread.compact` it is told, where that is what it is
        // told: met by this one once it completes.
        let carried_ask = self.compact_asked.get(thread).filter(|asked| **asked == instructions).cloned();
        let gave_up = |runner: &mut Runner, why: String| {
            if standalone {
                // A member's `thread.compact` it carried still waits for
                // the next turn; nothing of the record's turn is counted.
                eprintln!("pill-hub: idle thread {thread} is not compacted ({why}); it is left as it is");
                return;
            }
            eprintln!("pill-hub: thread {thread} is not compacted first ({why}); its turn runs as it is");
            runner.compacted_in.insert(thread.clone(), row.turn.clone());
            runner.compact_asked.remove(thread);
        };
        let (auth, model, api_models) = match auth {
            Ok(auth) => {
                let model = model_named_for(runs.model.as_deref(), runs.effort.as_deref(), &harness, &auth, model_row.as_ref(), on_account);
                let api_models = api_models_for(&harness, &auth, &routing, &accounts, &models, pill_router.as_ref(), runs.model.as_deref(), |provider| crate::codex_security::provider_key(&self.keys, provider));
                (auth, model, api_models)
            }
            Err(why) => {
                gave_up(self, why);
                return false;
            }
        };
        let token = if speaks.draining_slots {
            match self.slot_token(thread, &node, None, &harness, row.rotation.session_generation) {
                Ok(lease) => lease,
                Err(why) => {
                    gave_up(self, why);
                    return false;
                }
            }
        } else {
            token
        };
        let skills = self.turn_skills(row, &node, in_sandbox, sandbox_provider.clone(), isolated.is_some()).await;
        let frame_id = turn_frame_id(thread, turn_key.as_deref(), &message);
        let mcp_servers = self.turn_mcp_servers(row, judged, &frame_id, &node, in_sandbox, sandbox_provider, isolated.is_some()).await;
        let from = if speaks.system_message { MessageFrom::System { summary: None } } else { MessageFrom::Thread { thread: thread.clone() } };
        let mut start = StartTurn {
            id: frame_id,
            thread: thread.clone(),
            message: TurnMessage { id: message.clone(), from, text: "/compact".into(), attachment_notes: None, files: Vec::new(), attachments: Vec::new(), mentions: Vec::new(), context: None, staged: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: Some(false), silent: false },
            opening: None,
            turn_rules: Vec::new(),
            harness: Some(harness.clone()),
            model,
            token,
            quiet_after_ms: quiet_after_ms.or(self.config.quiet_after_ms),
            isolated,
            fork: None,
            auth: Some(auth),
            api_models,
            effort: runs.effort.clone(),
            model_options: with_prompt_cache_ttl(turn_model_options(&harness, window, no_ai_attribution, runs.speed.as_deref()), &harness, prompt_cache_ttl),
            ask_before: Some(ask_before),
            reads_only: Some(reads_only),
            project: row.project.clone(),
            keep_warm: row.keep_warm(on_assistant),
            idle_priority: row.idle_priority(),
            skills,
            mcp_servers,
            host_access,
            slot_id: speaks.cross_harness.then(|| pill_proto::wire::foreground_slot(&harness)),
            generation: None,
            handoff: None,
            fresh_session: false,
            rotation_brief: None,
            rotation_kind: None,
            folder_threads: Some(folder_threads),
            compact: Some(compact_turn_for(&harness, instructions)),
        };
        stamp_fingerprint(&mut start);
        #[cfg(test)]
        self.outbox.paused("compaction:made").await;
        // An idle thread may have moved while its sign-in, skills and MCP
        // servers were read (a running one's move is refused): asked again,
        // with nothing left to wait for before it is sent.
        if standalone && server_refuses(&self.record, thread, &node).await {
            self.leave_refusing_server(thread).await;
            return false;
        }
        // Handed in the message's place: what the node is said to hold is
        // this turn's, so the message is handed afresh once it ends.
        self.handed.insert(thread.clone(), (node.clone(), connection, message.clone(), turn_key));
        self.transcripts.set(thread, Meta::Sent(sent_value(row.turn.as_ref(), &message)));
        self.compacting_let_go.remove(thread);
        self.compacting.insert(thread.clone(), Compacting { message: message.clone(), node: node.clone(), connection, turn: row.turn.clone(), after_seq, waiting, carried_ask, pre_expiry: false });
        // Its start may name the turn it goes ahead of, and come once that is
        // given up and another runs: never said to be of the files sent for
        // that turn before.
        if let Some((turn, held)) = row.turn.as_ref().zip(self.inline_spent.get_mut(thread)) {
            held.compacts_ahead(turn, after_seq);
        }
        // What an earlier one carried off with its node is over.
        self.carried_away.remove(thread);
        // A standalone one meets a member's ask only once it completes
        // ([`Runner::compaction_mark`]).
        if !standalone {
            self.compact_asked.remove(thread);
        }
        self.later(Duration::from_millis(self.config.compact_deadline_ms), Msg::CompactDue { thread: thread.clone(), message });
        // On disk before the frame goes, as any turn's is.
        self.note_sent_to_vm(thread, start.isolated.is_some().then_some(&node));
        self.transcripts.send_after_on(&node, connection, &HubFrame::StartTurn(start));
        true
    }
}

impl Runner {
    /// Compacts an idle thread's session by a turn of the hub's own in no
    /// turn of the record's ([`Compacting::turn`] none): its prompt cache
    /// still warm, so `/compact` reads it cheaply, and the thread stays
    /// idle, its queue and its times untouched. `instructions`: what it is
    /// told to keep (none: the checkpoint, [`compact_instructions`]). Only
    /// where its last turn ran and its next would run as it is: the session
    /// made there, on a connected node that runs a compaction of the hub's
    /// own, in a harness with `/compact`, not moving, forking, rotating,
    /// purging or handing off, not holding background work, nothing of it
    /// handed or running, its last turn completed, neither its project nor
    /// the hub paused. Signed in, slotted and configured as its next
    /// turn would be ([`Runner::send_compaction`]), its cache lifetime kept.
    /// False where it is not sent.
    pub(super) async fn send_standalone_compaction(&mut self, thread: &ThreadId, instructions: Option<String>) -> bool {
        if self.compacting.contains_key(thread) || self.busy.contains_key(thread) || self.handed.contains_key(thread) || self.handoffs.contains_key(thread) || self.again.contains_key(thread) {
            return false;
        }
        // A rewind holds the thread: nothing of it is started.
        if crate::rewinds::holds(thread) {
            return false;
        }
        let view = self.transcripts.view(thread).unwrap_or_default();
        if view.turn_open || !view.created || view.last_seq == 0 || view.pending_recovery.is_some() || self.transcripts.session_purge_owed(thread) {
            return false;
        }
        let Some(node) = view.runner() else { return false };
        // The connection it is handed on, taken up already, and what that one
        // reads: one look for all of it, sent on no other. Replaced
        // meanwhile, its `NodeUp` lets go of it ([`Runner::settle`]).
        let Some((connection, speaks)) = self.outbox.link(&node).filter(|(now, _)| self.up_on.get(&node) == Some(now)) else { return false };
        if !speaks.hub_compact || self.closing_nodes.contains_key(&node) {
            return false;
        }
        let now = self.clock.now();
        let (id, offered, default_harness, plugins) = (thread.clone(), offered_by(&self.tools, thread), self.config.harness.clone(), self.tools.agents_catalog());
        let (shared_id, shared_offered, shared_harness, shared_plugins) = (id.clone(), offered.clone(), default_harness.clone(), plugins.clone());
        let ready = match self.record.read_fast(move |store| ready_bounded(store, &id, None, now, &offered, default_harness.as_deref(), &plugins)).await {
            Ok(BoundedReady::Ready(ready)) => Some(*ready),
            Ok(BoundedReady::NoThread) => None,
            // The runner's loop waits for this one, on the shared readers
            // long reads can hold: never for long. Left as it is then.
            Ok(BoundedReady::NeedsShared) => {
                let read = self.record.read(move |store| ready(store, &shared_id, None, now, &shared_offered, shared_harness.as_deref(), &shared_plugins));
                tokio::time::timeout(TURN_CONTEXT_RUN_BUDGET, read).await.ok().and_then(Result::ok).flatten()
            }
            Err(_) => None,
        };
        let Some(Ready { row, runs, quiet_after_ms, ask_before, reads_only, placing, gate, caller, on_assistant, context: policy, no_ai_attribution, withheld, .. }) = ready else { return false };
        if !matches!(row.state, ThreadState::Warm | ThreadState::Asleep) || !row.queued.is_empty() || row.holds_work || row.rotation.rotation_pending.is_some() {
            return false;
        }
        // Only after a turn that completed, whoever asks: one stopped at a
        // limit, cut or failed is carried on from what its node was handed
        // last, which a compaction would write over.
        if row.last_turn.as_ref().is_none_or(|last| last.how != HowEnded::Completed) {
            return false;
        }
        // Rewound and not gone on since: its next turn starts a session
        // afresh, so the one there now is never read again.
        if crate::versions::waits_first_turn(&row) {
            return false;
        }
        let Some(harness) = runs.harness.clone().or_else(|| self.config.harness.clone()) else { return false };
        if !harness_compacts(&harness) || pill_proto::api::is_codex_security(&harness) {
            return false;
        }
        // Where its next turn would run: the very node or sandbox its
        // session is on, else nothing (a move starts it afresh anyway).
        let in_sandbox = view.link.as_ref() == Some(&node);
        let mut isolated = None;
        match &placing {
            Some(placing) => {
                let outbox = &self.outbox;
                let busy = &self.busy;
                let online = |n: &NodeId| outbox.connected(n);
                let load = |n: &NodeId| busy.values().filter(|holder| *holder == n).count();
                let network = |n: &NodeId| outbox.speaks(n).microvm_network;
                let seen = crate::targets::Seen { online: &online, withheld: &withheld, load: &load, network: &network };
                match crate::targets::place_classified(placing, view.node.as_ref(), &seen) {
                    // Held to what this very connection does, as a turn is.
                    Ok(crate::targets::Placement::Node(at, iso)) if at == node && !in_sandbox => match isolated_on(iso, &speaks, String::new) {
                        Ok(held) => isolated = held,
                        Err(_) => return false,
                    },
                    Ok(crate::targets::Placement::Sandbox { .. }) if in_sandbox => {}
                    _ => return false,
                }
            }
            None if in_sandbox || view.node.as_ref() != Some(&node) => return false,
            None => {}
        }
        // Nor where its session is on that machine and this would run in its
        // Isolated VM, or the other way round: no turn of the record's, it would
        // launch the harness there with nothing saying so.
        if !in_sandbox && self.sent_to_vm_of(thread, &node) != isolated.is_some() {
            return false;
        }
        if gate.refused(in_sandbox).is_some() || never_in_vm(isolated.is_some(), &row, reads_only) {
            return false;
        }
        let sandbox_provider = if in_sandbox { self.sandbox_links.as_ref().and_then(|links| links.provider_of_link(&node)) } else { None };
        let (wanted, lined) = (runs.model.clone(), row.clone());
        let read = self.record.read_fast(move |store| Ok((signin_of(store, wanted.as_deref())?, allowed_threads_of(store, &lined).unwrap_or_else(|_| vec![lined.id.clone()]), crate::reach::paused(store, &lined)?))).await;
        let Ok(((workspace, accounts, model_row, models), folder_threads, paused)) = read else { return false };
        // Nothing is begun, nor spent, while the hub or its project is
        // paused. An ask of its own it waits on is no bar: what comes back
        // from it runs on the compacted session.
        if paused {
            return false;
        }
        // Signed in through the gateway while it is away: never sent.
        if self.gateway.as_ref().is_some_and(|gateway| !gateway.view().link.connected) {
            let routing = workspace.as_ref().map(|w| w.routing.clone()).unwrap_or_default();
            let pill_router = workspace.as_ref().and_then(|w| w.pill_router.as_ref());
            let routing = pill_proto::api::routing_for_turn_of(&harness, model_row.as_ref(), runs.model.as_deref(), runs.source.as_deref(), &routing, &accounts, pill_router);
            if uses_gateway_auth(&harness, &routing, &accounts) {
                return false;
            }
        }
        // An Agent-Managed server that does not take its work (it left that
        // project since its last turn) is given neither its token nor its
        // session to compact, and is let go of.
        if server_refuses(&self.record, thread, &node).await {
            self.leave_refusing_server(thread).await;
            return false;
        }
        let Ok(token) = self.tokens.for_thread(thread, now) else { return false };
        let host_access = host_access_of(&caller, &row, on_assistant, reads_only, isolated.is_some());
        let send = CompactSend {
            node: node.clone(),
            connection,
            speaks,
            judged: Judged::of(&view),
            after_seq: view.last_seq,
            harness,
            runs,
            workspace,
            accounts,
            model_row,
            models,
            token,
            quiet_after_ms,
            ask_before,
            reads_only,
            in_sandbox,
            sandbox_provider,
            isolated,
            host_access,
            on_assistant,
            window: policy.window,
            prompt_cache_ttl: policy.cache_ttl_for(&row),
            no_ai_attribution,
            instructions: instructions.unwrap_or_else(|| compact_instructions(None)),
            waiting: String::new(),
            folder_threads,
        };
        // Held busy on its node while it runs, so nothing sweeps its
        // session as idle meanwhile; every end of it lets go.
        self.busy.insert(thread.clone(), node);
        if Box::pin(self.send_compaction(thread, &row, send)).await {
            // Sent once for this turn, whoever asked and however it goes:
            // no pre-expiry one for it after ([`idle_compaction`]).
            if let Some(last) = &row.last_turn {
                self.pre_expiry_tried_at.insert(thread.clone(), last.at);
            }
            return true;
        }
        self.busy.remove(thread);
        false
    }
}

/// What a thread's put-back heads were tried (`tries`, [`Runner::requeue_tries`])
/// as the thread ends ([`Runner::end_thread`]): forgotten where it is
/// archived (`archived`); kept where it is parked, so a held turn's message
/// put back as it parks ([`Runner::park_thread`],
/// [`Runner::settle_stopped_start`]) and a `failed-` head waiting in its
/// queue keep their counts for when it is taken up again.
pub(super) fn forget_requeue_tries(tries: &mut HashMap<String, (ThreadId, u8)>, thread: &ThreadId, archived: bool) {
    if archived {
        tries.retain(|_, (of, _)| of != thread);
    }
}

/// Whether a start stopped before it began finds its thread parked
/// ([`Runner::settle_stopped_start`]): parked (`state`), or queued since
/// the stop of its project ended the turn it was handed for (`park_ended`,
/// [`ended_by_park`]: a steer kept for it drained or a message sent as it
/// parked, or its project started again with no room for it yet), with no
/// one having asked to stop it (`asked`). Then what it was handed is never
/// taken for sent: it waits in its queue to run.
pub(super) fn parked_for_stopped_start(state: Option<ThreadState>, asked: bool, park_ended: bool) -> bool {
    state == Some(ThreadState::Parked) || (!asked && state == Some(ThreadState::Queued) && park_ended)
}

/// Why the record ends a running turn as its project is stopped and its
/// thread parked (`project::stop`, `turn_gone`): the record's own words.
pub(super) const PROJECT_STOPPED: &str = "its project was stopped";

/// Whether the thread's last turn (`last`) was ended by its project's stop,
/// and is the one a late answer names (`frame_turn`; any, from a node that
/// names none) ([`Runner::settle_stopped_start`]).
pub(super) fn ended_by_park(last: Option<&pill_proto::TurnOver>, frame_turn: Option<&str>) -> bool {
    last.is_some_and(|last| last.how == HowEnded::Interrupted && last.reason.as_deref() == Some(PROJECT_STOPPED) && frame_turn.is_none_or(|turn| turn == last.turn.to_string()))
}

/// A message stopped while its turn's files were copied, as it is said
/// into its thread ([`Runner::say_stopped_message`]): as it was sent, by
/// whom, on what channel and from whom there, with its tags, its files
/// drawn as chips beside its words as a turn's are, and whether
/// `thread.send_attached` wrote it. `system`: whether the thread's node
/// draws the hub's own messages as the system's.
pub(super) fn stopped_entry(thread: &ThreadId, queued: &QueuedMessage, system: bool) -> pill_proto::transcript::EntryBody {
    let (via_from, sender_name) = turn_sender(queued.via_from.as_ref(), queued.via_from_name.as_deref(), queued.via_unproven);
    pill_proto::transcript::EntryBody::Message {
        from: from_of(&queued.by, thread, &queued.text, system),
        text: queued.text.clone(),
        mentions: queued.mentions.clone(),
        files: message_files(&queued.attachments),
        via: entry_via(&queued.by, queued.via.as_deref()),
        in_app: in_app(&queued.by, queued.via.as_deref()),
        via_from,
        sender_name,
        attached: queued.attached,
    }
}

/// Whether the record knows no provider whose cloud sandbox `row` runs in:
/// for a thread over a sandbox's link, that where it runs is still to be
/// told ([`Runner::note_begun_on_link`]).
pub(super) fn unplaced(row: &Thread) -> bool {
    !row.turn_in_sandbox || row.turn_sandbox_provider.is_none()
}

/// Whether the turn `view` shows open is on no machine, so nothing would ever
/// say its end: the thread last ran on a machine, and is noted on none. Never
/// one a cloud sandbox may run: its link is kept in memory alone, and a hub
/// started again knows none until the sandbox is back.
pub(super) fn open_nowhere(row: &Thread, view: &ThreadView) -> bool {
    let on_machine = matches!(view.last_host, Some(crate::transcripts::Host::Node(_)));
    view.turn_open && view.runner().is_none() && on_machine && row.sandbox_provider.is_none() && !row.turn_in_sandbox
}

/// Whether a node's `error` for an order says it has no such thread.
fn no_thread_there(error: &str) -> bool {
    error.starts_with("this node has no thread")
}

/// Whether where `row`'s running turn runs is still to be told
/// ([`Runner::note_begun_on_link`]): the record knows no sandbox for it, or
/// the one it shows is the turn before's, kept for the work that turn left
/// there (`Thread::holds_work`), nothing being said of this one yet
/// (`turn_unsaid`). Told then even where it is the same sandbox, so the
/// record judges this turn's placing as it stands now.
pub(super) fn turn_unplaced(row: &Thread) -> bool {
    unplaced(row) || row.turn_unsaid
}

/// Brings the cache of threads that hold background work
/// ([`Runner::holds_work`]) to what the record holds of `thread`, as `read`
/// again after a word answered as before ([`Runner::tell_holds_work`]):
/// whether it holds work, and whether that drains; none for a thread gone.
/// A read that failed says nothing of it, so the cache is left as it was:
/// dropped from it, a thread the record still holds would never be told
/// done.
fn apply_replayed_holds_work<E: std::fmt::Display>(cache: &mut HashMap<ThreadId, bool>, thread: &ThreadId, read: Result<Option<(bool, bool)>, E>) {
    match read {
        Ok(Some((true, drains))) => {
            cache.insert(thread.clone(), drains);
        }
        Ok(Some((false, _)) | None) => {
            cache.remove(thread);
        }
        Err(err) => eprintln!("pill-hub: whether {thread} still holds background work could not be read again, kept as last known: {err}"),
    }
}

/// What a slot left (`left`) is kept as, where it may be kept already
/// (`before`): it is let go of as a turn runs in it again
/// ([`Runner::forget_left_slot`]), so one still kept, on the same node and in
/// the same session, ran nothing since. That is a handoff stopped before its
/// new harness wrote anything, and handed over again: the slot saw none of
/// what came meanwhile, so it stays as it was first left, and a later resume
/// of it is told all of that.
fn left_again(before: Option<&crate::handoff::LeftSlot>, left: crate::handoff::LeftSlot) -> crate::handoff::LeftSlot {
    match before {
        Some(before) if before.node == left.node && before.session_generation == left.session_generation && before.through_seq < left.through_seq => before.clone(),
        _ => left,
    }
}

#[cfg(test)]
mod tests {
    //! What a carry-on says of the asks a cut withdrew
    //! ([`withdrawn_asks_said`]), and how it is told apart as the hub's
    //! ([`is_withdrawn_asks_paragraph`]); the same of the jobs its thread
    //! still has going ([`active_jobs_said`]); and what a word answered as
    //! before leaves of the threads that hold background work
    //! ([`apply_replayed_holds_work`]).
    //! And what is told of a turn that found nowhere to run
    //! ([`no_node_notice`]).
    use super::*;

    fn told(thread: &ThreadId, kind: EventKind, turn: &str) -> Event {
        Event { seq: 1, rev: pill_proto::Revision(1), at: 0, actor: Actor::Hub, cause: Cause::Tick, kind, row: pill_proto::RowRef::new(RowKind::Thread, thread.as_str()), detail: serde_json::json!({ "turn": turn }) }
    }

    /// What is let go of for a thread takes with it that its turn rested
    /// fresh, whether anything was kept for that turn or not: the thread put
    /// away and back, its next turn is another.
    #[test]
    fn a_turn_let_go_of_leaves_no_word_that_it_rested_fresh() {
        let thread: ThreadId = pill_proto::IdGen::new().id(1);
        for kept in [false, true] {
            let mut preps = DispatchPreps::default();
            preps.rested_fresh.insert(thread.clone());
            if kept {
                preps.waiting.insert(thread.clone(), Waiting { key: None, resent: false, held: Vec::new() });
            }
            assert_eq!(preps.take(&thread).is_some(), kept);
            assert!(preps.rested_fresh.is_empty(), "kept: {kept}");
        }
    }

    /// A turn that waits with its row never read is told by the steers held
    /// for it, so its end lets go of them; it takes more steers behind those,
    /// and no stop. So it is told as it is looked at again. One whose row was
    /// read is told by that alone.
    #[tokio::test]
    async fn a_turn_never_read_is_told_by_what_is_held_for_it() {
        let mut ids = pill_proto::IdGen::new();
        let (thread, turn, other): (ThreadId, pill_proto::TurnId, pill_proto::TurnId) = (ids.id(1), ids.id(2), ids.id(3));
        let steer = || told(&thread, EventKind::ThreadSteered, turn.as_str());
        let mut preps = DispatchPreps::default();
        let waits = |key| Waiting { key, resent: false, held: vec![HeldEvent { event: steer(), on_disk: None }] };
        preps.waiting.insert(thread.clone(), waits(None));
        assert!(preps.is_of(&thread, Some(turn.as_str())) && !preps.is_of(&thread, Some(other.as_str())) && !preps.is_of(&thread, None));
        assert!(!preps.unsent(&thread, Some(turn.as_str())), "whether its node has it is not known");
        assert!(preps.hold(&thread, steer()).is_none());
        assert!(preps.hold(&thread, told(&thread, EventKind::ThreadInterruptAsked, turn.as_str())).is_some(), "its stop is told at once");
        assert_eq!(preps.take(&thread).map(|gone| gone.ask.held.len()), Some(2));

        preps.waiting.insert(thread.clone(), waits(Some(PrepKey { turn: Some(other.clone()), message: "m-1".into() })));
        assert!(preps.is_of(&thread, Some(other.as_str())) && !preps.is_of(&thread, Some(turn.as_str())));
        assert!(preps.hold(&thread, told(&thread, EventKind::ThreadInterruptAsked, other.as_str())).is_none(), "a stop behind its start");
        preps.take(&thread);

        let ask = PrepAsk { held: vec![HeldEvent { event: steer(), on_disk: None }], ..PrepAsk::default() };
        let task = tokio::spawn(std::future::pending::<()>()).abort_handle();
        preps.flight.insert(thread.clone(), Prep { key: None, ask, generation: 1, joined: false, resent: false, task });
        assert!(preps.is_of(&thread, Some(turn.as_str())) && !preps.is_of(&thread, Some(other.as_str())) && !preps.is_of(&thread, None), "looked at again");
    }

    /// A slot left again with nothing run in it since stays as it was first
    /// left; left on another node, in another session, or no later than
    /// before, it is as it is left now.
    #[test]
    fn a_slot_left_again_before_it_ran_stays_as_it_was_first_left() {
        let node = |at: i64| -> NodeId { pill_proto::IdGen::new().id(at) };
        let first = crate::handoff::LeftSlot { node: node(1), harness: "claude-code".into(), version: 1, through_seq: 4, used_tokens: Some(5_000), left_at: 1_000, session_generation: 3 };
        let again = crate::handoff::LeftSlot { version: 2, through_seq: 9, used_tokens: Some(8_000), left_at: 2_000, ..first.clone() };
        assert_eq!(left_again(None, again.clone()), again, "none kept: as it is left");
        assert_eq!(left_again(Some(&first), again.clone()), first, "what came meanwhile, it never saw");
        for now in [
            crate::handoff::LeftSlot { node: node(2), ..again.clone() },
            crate::handoff::LeftSlot { session_generation: 4, ..again.clone() },
            crate::handoff::LeftSlot { through_seq: 4, ..again.clone() },
        ] {
            assert_eq!(left_again(Some(&first), now.clone()), now);
        }
    }

    /// One notice per message: keyed by the carry-on kept ahead of the
    /// queue, else by the queue's head, else by the turn's own wait; and
    /// only a message that is queued is said to be.
    #[test]
    fn a_turn_that_found_nowhere_to_run_is_told_by_what_it_was_to_run() {
        let thread: ThreadId = pill_proto::IdGen::new().id(1);
        let told = |ahead: Option<&str>, first: Option<&str>| no_node_notice(&thread, "My laptop is offline", ahead, first, 42);
        let could_not = format!("A turn in thread {thread} could not start: My laptop is offline.");

        assert_eq!(told(None, Some("m-1")), (format!("{could_not} Its message is still queued."), format!("no-node:{thread}:m-1")));
        // The carry-on goes first, whatever is queued behind it: tried
        // again, it is the same one told of.
        for first in [None, Some("m-1")] {
            assert_eq!(told(Some("again-7"), first), (format!("{could_not} It carries on once it can run again."), format!("no-node:{thread}:again-7")), "{first:?}");
        }
        // Nothing queued nor kept: nothing is said to be.
        assert_eq!(told(None, None), (could_not.clone(), format!("no-node:{thread}:42")));
    }

    const FIRST: &str = "ask_01ARZ3NDEKTSV4RRFFQ69G5FA1";
    const SECOND: &str = "ask_01ARZ3NDEKTSV4RRFFQ69G5FA2";
    const THIRD: &str = "ask_01ARZ3NDEKTSV4RRFFQ69G5FA3";

    fn ask(id: &str, title: &str, from: AskFrom) -> Ask {
        let ask: Ask = serde_json::from_value(serde_json::json!({
            "id": id,
            "title": title,
            "state": "open",
            "parts": [],
            "raised": { "by": { "kind": "hub" }, "at": 1 },
            "rev": 1,
            "created_rev": 1,
        }))
        .unwrap_or_else(|err| panic!("an ask: {err}"));
        Ask { from, ..ask }
    }

    fn pill(id: &str, title: &str) -> Ask {
        ask(id, title, AskFrom::Pill)
    }

    /// Several asks are said in id order, whatever order the cut's events
    /// named them in: the same words every run.
    #[test]
    fn withdrawn_asks_are_said_in_id_order() {
        let want = format!("{WITHDRAWN_ASKS_HEADER}\n- `{FIRST}` \u{2014} First\n- `{SECOND}` \u{2014} Second\n- `{THIRD}` \u{2014} Third");
        let said = withdrawn_asks_said(vec![pill(THIRD, "Third"), pill(FIRST, "First"), pill(SECOND, "Second")], &BTreeSet::new());
        assert_eq!(said.as_deref(), Some(want.as_str()));
        let again = withdrawn_asks_said(vec![pill(SECOND, "Second"), pill(THIRD, "Third"), pill(FIRST, "First")], &BTreeSet::new());
        assert_eq!(again, said, "stable across orders");
    }

    /// An ask named twice (a cut's events may say one more than once) is
    /// said once.
    #[test]
    fn a_withdrawn_ask_named_twice_is_said_once() {
        let said = withdrawn_asks_said(vec![pill(SECOND, "Second"), pill(FIRST, "First"), pill(SECOND, "Second")], &BTreeSet::new()).unwrap_or_default();
        assert_eq!(said.matches(SECOND).count(), 1, "{said}");
        assert_eq!(said.lines().count(), 3, "the header and two asks: {said}");
    }

    /// The harness's own requests are withdrawn too but never said: the
    /// agent never raised them. With none of pill's, nothing is said.
    #[test]
    fn only_pills_asks_are_said() {
        let said = withdrawn_asks_said(vec![ask(FIRST, "Allow Bash: rm -rf target?", AskFrom::Harness), pill(SECOND, "May I tag the release?")], &BTreeSet::new()).unwrap_or_default();
        assert!(said.contains(&format!("- `{SECOND}` \u{2014} May I tag the release?")), "{said}");
        assert!(!said.contains(FIRST) && !said.contains("rm -rf"), "{said}");
        assert_eq!(withdrawn_asks_said(Vec::new(), &BTreeSet::new()), None, "none withdrawn");
        assert_eq!(withdrawn_asks_said(vec![ask(FIRST, "Allow Bash?", AskFrom::Harness), ask(SECOND, "Allow Edit?", AskFrom::Harness)], &BTreeSet::new()), None, "the harness's alone");
    }

    /// An ask whose item the cut held for the carry-on (its withdrawal said
    /// `cut`) names that item and what becomes of it; one about an item not
    /// held, or held but about no item, is said as before. Still the hub's
    /// words, told apart as ever.
    #[test]
    fn a_cut_held_asks_item_is_named_with_what_becomes_of_it() {
        const ITEM: &str = "itm_01ARZ3NDEKTSV4RRFFQ69G5FA9";
        let about = |id: &str, title: &str| Ask { item: Some(pill_proto::ItemId::parse(ITEM).unwrap_or_else(|err| panic!("an item id: {err:?}"))), ..pill(id, title) };
        let held: BTreeSet<String> = [FIRST.to_owned(), THIRD.to_owned()].into_iter().collect();
        let said = withdrawn_asks_said(vec![about(FIRST, "May I release it?"), about(SECOND, "May I tag it?"), pill(THIRD, "Which day?")], &held).unwrap_or_default();
        let lines: Vec<&str> = said.lines().collect();
        assert_eq!(lines[0], WITHDRAWN_ASKS_HEADER);
        assert_eq!(
            lines[1],
            format!("- `{FIRST}` \u{2014} May I release it? (`{ITEM}` stays held for this turn; the hub starts it when this turn ends unless you raise this ask again or hold the item)")
        );
        assert_eq!(lines[2], format!("- `{SECOND}` \u{2014} May I tag it?"), "not held: said as before");
        assert_eq!(lines[3], format!("- `{THIRD}` \u{2014} Which day?"), "held but about no item: said as before");
        assert!(is_withdrawn_asks_paragraph(&said));
    }

    /// A title is said on one line, its whitespace collapsed, and cut at
    /// 160 characters, never inside one (multi-byte titles too).
    #[test]
    fn a_long_title_is_one_line_cut_at_160_characters() {
        let title = format!("Ship\n\n  the   release\t{}", "\u{e9}\u{1f680}".repeat(100));
        let said = withdrawn_asks_said(vec![pill(FIRST, &title)], &BTreeSet::new()).unwrap_or_default();
        let line = said.lines().nth(1).unwrap_or_default();
        let shown = line.strip_prefix(&format!("- `{FIRST}` \u{2014} ")).unwrap_or_else(|| panic!("by id: {line}"));
        let want: String = format!("Ship the release {}", "\u{e9}\u{1f680}".repeat(100)).chars().take(160).collect();
        assert_eq!(shown, want);
        assert_eq!(shown.chars().count(), 160);
        assert_eq!(said.lines().count(), 2, "{said}");
    }

    /// What [`withdrawn_asks_said`] says is told apart as the hub's, with
    /// any line ending; someone's words that quote its header, or add to
    /// it, are never taken for it.
    #[test]
    fn a_withdrawn_asks_paragraph_is_told_apart_from_someones_words() {
        let said = withdrawn_asks_said(vec![pill(FIRST, "First"), pill(SECOND, "Second")], &BTreeSet::new()).unwrap_or_default();
        assert!(is_withdrawn_asks_paragraph(&said));
        assert!(is_withdrawn_asks_paragraph(&format!("  {said}\n")), "trimmed");
        assert!(is_withdrawn_asks_paragraph(&said.replace('\n', "\r\n")), "CRLF");
        assert!(!is_withdrawn_asks_paragraph(""));
        assert!(!is_withdrawn_asks_paragraph(WITHDRAWN_ASKS_HEADER), "the header alone names no ask");
        assert!(!is_withdrawn_asks_paragraph(&format!("{WITHDRAWN_ASKS_HEADER}\n")), "nor with a line break after it");
        assert!(!is_withdrawn_asks_paragraph(&format!("Why did it say \"{WITHDRAWN_ASKS_HEADER}\"?")), "quoted");
        assert!(!is_withdrawn_asks_paragraph(&format!("{WITHDRAWN_ASKS_HEADER} I'd rather you did not.\n- `{FIRST}` \u{2014} First")), "more on its line");
        assert!(!is_withdrawn_asks_paragraph(&format!("{WITHDRAWN_ASKS_HEADER}\nPlease re-raise them.")), "prose under it");
        assert!(!is_withdrawn_asks_paragraph(&format!("{said}\nAnd ship it")), "prose after the asks");
    }

    const JOB_A: &str = "job_01ARZ3NDEKTSV4RRFFQ69G5FA1";
    const JOB_B: &str = "job_01ARZ3NDEKTSV4RRFFQ69G5FA2";
    const JOB_C: &str = "job_01ARZ3NDEKTSV4RRFFQ69G5FA3";

    fn job(id: &str, command: &str, state: JobState) -> Job {
        let job: Job = serde_json::from_value(serde_json::json!({
            "id": id,
            "thread": a_thread(),
            "command": command,
            "state": "queued",
            "rev": 1,
            "created_rev": 1,
        }))
        .unwrap_or_else(|err| panic!("a job: {err}"));
        Job { state, ..job }
    }

    /// The jobs still going are said in id order, each once, whatever order
    /// they were read in, with how each stands.
    #[test]
    fn active_jobs_are_said_once_each_in_id_order() {
        let (a, b) = (job(JOB_A, "make", JobState::Running), job(JOB_B, "make test", JobState::Queued));
        let want = format!("{ACTIVE_JOBS_HEADER}\n- `{JOB_A}` (running) \u{2014} make\n- `{JOB_B}` (queued) \u{2014} make test");
        assert_eq!(active_jobs_said(vec![b.clone(), a.clone(), b.clone()]).as_deref(), Some(want.as_str()));
        assert_eq!(active_jobs_said(vec![a, b]).as_deref(), Some(want.as_str()), "stable across orders");
    }

    /// A job that ended, or that the thread stopped itself, is never said;
    /// with no other, nothing is.
    #[test]
    fn ended_and_self_stopped_jobs_are_never_said() {
        let over = || [JobState::Done, JobState::Failed, JobState::Stopped].map(|state| job(JOB_A, "make", state));
        let stopping = || Job { self_stopped: true, ..job(JOB_B, "make test", JobState::Running) };
        assert_eq!(active_jobs_said(Vec::new()), None);
        assert_eq!(active_jobs_said(over().into_iter().chain([stopping()]).collect()), None);
        let said = active_jobs_said(over().into_iter().chain([stopping(), job(JOB_C, "make docs", JobState::Running)]).collect()).unwrap_or_default();
        assert_eq!(said, format!("{ACTIVE_JOBS_HEADER}\n- `{JOB_C}` (running) \u{2014} make docs"));
    }

    /// The key of a link in a job's command, and an address's password, are
    /// never said, waiting or running, nor any part of one where the command
    /// is cut short.
    #[test]
    fn no_key_of_a_link_in_a_jobs_command_is_said() {
        let hub = "abcdefghijklmnopqrstuvwxyz234567";
        let key = "Zq7".repeat(15);
        for (command, told) in [
            (format!("curl 'https://h/?_token={key}&x=1'"), "curl 'https://h/?_token=[redacted]&x=1'".to_owned()),
            (format!("curl -O https://r/d/{hub}/{key}/a.zip"), format!("curl -O https://r/d/{hub}/[redacted]/a.zip")),
            (format!("git clone https://bot:{key}@git.example/r"), "git clone https://***@git.example/r".to_owned()),
        ] {
            for state in [JobState::Queued, JobState::Running] {
                let said = active_jobs_said(vec![job(JOB_A, &command, state)]).unwrap_or_default();
                assert!(said.ends_with(&format!(" \u{2014} {told}")), "{said}");
                assert!(is_active_jobs_paragraph(&said), "{said}");
            }
            for lead in 0..ACTIVE_JOB_COMMAND_MOST {
                let said = active_jobs_said(vec![job(JOB_A, &format!("{} {command}", "x".repeat(lead)), JobState::Running)]).unwrap_or_default();
                assert!(!["Zq7", "q7Z", "7Zq"].iter().any(|part| said.contains(part)), "{lead}: {said}");
            }
        }
    }

    /// A command is said on one line, its whitespace and control characters
    /// collapsed, and cut at 120 characters, never inside one.
    #[test]
    fn a_jobs_command_is_one_line_cut_at_120_characters() {
        let shown = |command: &str| {
            let said = active_jobs_said(vec![job(JOB_A, command, JobState::Running)]).unwrap_or_default();
            assert_eq!(said.lines().count(), 2, "{said}");
            assert!(is_active_jobs_paragraph(&said), "{said}");
            said.lines().nth(1).and_then(|line| line.strip_prefix(&format!("- `{JOB_A}` (running) \u{2014} "))).unwrap_or_else(|| panic!("by id: {said}")).to_owned()
        };
        assert_eq!(shown("cd app &&\n\n\tcargo   test\r\n\u{1b}[0m\u{0}--locked"), "cd app && cargo test [0m --locked");
        let whole = "\u{e9}".repeat(ACTIVE_JOB_COMMAND_MOST);
        assert_eq!(shown(&whole), whole, "as long as it may be");
        let cut = shown(&format!("{whole}\u{1f680}"));
        assert_eq!(cut, format!("{}\u{2026}", "\u{e9}".repeat(ACTIVE_JOB_COMMAND_MOST - 1)));
        assert_eq!(cut.chars().count(), ACTIVE_JOB_COMMAND_MOST);
    }

    /// What [`active_jobs_said`] says is told apart as the hub's, with any
    /// line ending; someone's words that quote its header, or add to it, are
    /// never taken for it.
    #[test]
    fn an_active_jobs_paragraph_is_told_apart_from_someones_words() {
        let said = active_jobs_said(vec![job(JOB_A, "make", JobState::Running), job(JOB_B, "make test", JobState::Queued)]).unwrap_or_default();
        assert!(is_active_jobs_paragraph(&said));
        assert!(is_active_jobs_paragraph(&format!("  {said}\n")), "trimmed");
        assert!(is_active_jobs_paragraph(&said.replace('\n', "\r\n")), "CRLF");
        assert!(!is_active_jobs_paragraph(""));
        assert!(!is_active_jobs_paragraph(ACTIVE_JOBS_HEADER), "the header alone names no job");
        assert!(!is_active_jobs_paragraph(&format!("{ACTIVE_JOBS_HEADER}\n")), "nor with a line break after it");
        assert!(!is_active_jobs_paragraph(&format!("Why did it say \"{ACTIVE_JOBS_HEADER}\"?")), "quoted");
        assert!(!is_active_jobs_paragraph(&format!("{ACTIVE_JOBS_HEADER} stop them.\n- `{JOB_A}` (running) \u{2014} make")), "more on its line");
        assert!(!is_active_jobs_paragraph(&format!("{ACTIVE_JOBS_HEADER}\n- `{FIRST}` \u{2014} First")), "names no job");
        assert!(!is_active_jobs_paragraph(&format!("{said}\nAnd stop them")), "prose after the jobs");
        assert!(!is_withdrawn_asks_paragraph(&said));
    }

    /// The jobs go right after the hub's prompt, before what its cut
    /// withdrew and anyone's words, kept as written; said again, the old
    /// ones are replaced, never said twice, and gone once none is going.
    #[test]
    fn a_carry_on_says_its_jobs_once_right_after_the_prompt() {
        let prompts = ["Carry on.".to_owned(), "Carry on. Check first.".to_owned(), String::new()];
        let old = active_jobs_said(vec![job(JOB_A, "make", JobState::Running)]).unwrap_or_default();
        let new = active_jobs_said(vec![job(JOB_B, "make test", JobState::Queued)]).unwrap_or_default();
        let asks = withdrawn_asks_said(vec![pill(FIRST, "First")], &BTreeSet::new()).unwrap_or_default();
        let with = |text: &str, note: Option<&str>| with_active_jobs(text, &prompts, note);
        assert_eq!(with("Carry on.", Some(&new)), format!("Carry on.\n\n{new}"));
        assert_eq!(with("Carry on. Check first.", Some(&new)), format!("Carry on. Check first.\n\n{new}"), "after the whole prompt, never the shorter one it starts with");
        assert_eq!(with("Continue where you left off.", Some(&new)), format!("Continue where you left off.\n\n{new}"), "an earlier hub's");
        let words = "    let x = 1;\n\n\n\nThen ship it";
        assert_eq!(with(&format!("Carry on.\n\n{asks}\n\n{words}"), Some(&new)), format!("Carry on.\n\n{new}\n\n{asks}\n\n{words}"));
        assert_eq!(with("Carry on.\nShip it", Some(&new)), format!("Carry on.\n\n{new}\n\nShip it"), "someone's words are never run into its last line");
        assert_eq!(with("Carry on. Ship it", Some(&new)), format!("Carry on.\n\n{new}\n\nShip it"));
        // Said before: replaced, or gone.
        for before in [format!("Carry on.\n\n{old}\n\nShip it"), format!("Carry on.\n\nShip it\n\n{old}"), format!("Carry on.\n\n{old}\n\n{old}\n\nShip it")] {
            assert_eq!(with(&before, Some(&new)), format!("Carry on.\n\n{new}\n\nShip it"), "{before}");
            assert_eq!(with(&before, None), "Carry on.\n\nShip it", "{before}");
        }
        // Nothing going, or not the hub's carry-on: as it was.
        assert_eq!(with(&format!("Carry on.\n\n{words}"), None), format!("Carry on.\n\n{words}"));
        assert_eq!(with("Count the links", Some(&new)), "Count the links");
        // Whatever it says, what is kept of it is someone's words alone.
        assert_eq!(hub_prompt_rest(&with(&format!("Carry on.\n\n{asks}\n\n{words}"), Some(&new)), &prompts).as_deref(), Some(words));
    }

    fn a_thread() -> ThreadId {
        "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap_or_else(|err| panic!("a thread id: {err}"))
    }

    /// What the cache holds of a thread after `read`, from `before`; another
    /// thread's entry is never touched.
    fn after_replay(before: Option<bool>, read: Result<Option<(bool, bool)>, &str>) -> Option<bool> {
        let thread = a_thread();
        let other: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap_or_else(|err| panic!("a thread id: {err}"));
        let mut cache = HashMap::from([(other.clone(), true)]);
        cache.extend(before.map(|drains| (thread.clone(), drains)));
        apply_replayed_holds_work(&mut cache, &thread, read);
        assert_eq!(cache.get(&other), Some(&true), "another's is left alone");
        cache.get(&thread).copied()
    }

    /// After a word answered as before, the cache is what the record holds:
    /// the thread with whether its work drains, or no longer there when it
    /// holds none or is gone.
    #[test]
    fn a_replayed_word_leaves_what_the_record_holds() {
        for before in [None, Some(false), Some(true)] {
            for drains in [false, true] {
                assert_eq!(after_replay(before, Ok(Some((true, drains)))), Some(drains), "held, from {before:?}");
                assert_eq!(after_replay(before, Ok(Some((false, drains)))), None, "holds none, from {before:?}");
            }
            assert_eq!(after_replay(before, Ok(None)), None, "gone, from {before:?}");
        }
    }

    /// A read that failed never drops a thread the cache holds, nor adds
    /// one it does not.
    #[test]
    fn a_replayed_word_whose_read_failed_changes_nothing() {
        for before in [None, Some(false), Some(true)] {
            assert_eq!(after_replay(before, Err("the disk is full")), before);
        }
    }
}
