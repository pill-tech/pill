//! Threads on this node: one task for each that is live.
//!
//! A thread's task reads the engine's two streams for it, runs them through
//! the merge, keeps each batch of pieces in the store and wakes the link. It
//! also does what the engine does not: it reports the thread's state, a turn
//! that has stopped making progress, how much of its context the thread has
//! used, and a helper's progress to the thread that started it. And it takes
//! the thread's token out of the store once its turn is done.
//!
//! It also holds a message that was sent into a running turn until the turn
//! can take it without being stopped ([`steer`]). The harnesses read a
//! message only between two steps. For some the engine makes one arrive at
//! once by stopping the action in progress and beginning a new turn; another
//! takes it in after the action. A steer is to mean the same on each, so the
//! node gives it when the action has returned, and says meanwhile that it is
//! held. If the turn ends of itself first, the message starts the next one,
//! while the thread still has its token. The token is the hub's leave for the
//! thread to run: it comes with each turn the hub starts and is taken out
//! [`TOKEN_KEPT`] after the turn ended. With no turn running and no token, the
//! node begins nothing ([`tokenless_steer`]): a message whose frame can still
//! be answered is handed back, and the hub carries it into the thread's next
//! turn (the one it runs again after a limit, or its queue, saying so); one
//! behind messages kept already, or with no frame to answer, is kept with
//! them for the next turn the hub starts, as after a stop. The token is never
//! taken out while a message is being given ([`Threads::giving`]).
//! If the member stopped the turn or it was cut, nothing starts a turn on its
//! own: what the member or another thread sent stays held as the thread's
//! queued message, given when the hub next sends the thread a message while
//! its token is kept, or starts a turn in it ([`settle_after_stop`]). Into a
//! turn the hub starts, it goes once the turn's first action has returned,
//! like any held message ([`give_kept`]).
//!
//! What the hub sends of itself (from the thread itself) only ever goes into
//! a turn that runs: it never starts or restarts one, since only the record
//! says when a thread may run. One that misses its turn (it has ended, or
//! was stopped or cut) is dropped when it was only for that turn (a nudge,
//! `ephemeral`), and else handed back: its frame is answered not done, and
//! the hub carries it into the thread's next turn. A held one's frame is
//! answered once it is given or has missed its turn, never before.
//!
//! A task exists only while its thread is live. Watching a thread's
//! transcript pins it in the engine's memory, so a thread asleep is not
//! watched. Nothing is missed by that: the journal is a file, and a task
//! that starts later reads it from where the last one stopped.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pill_proto::{ThreadId, TurnId};
use pill_proto::transcript::{ActionState, MessageFrom, Progress, SELF_SENT};
use zeron_proto::QuestionOrigin;
use pill_proto::wire::{AskAnswer, AskQuestion, ContextFrame, HeldFrame, HeldReturned, LiveState, NodeFrame, QuietFrame, ReturnedMessage, StateFrame, TurnEnd, TurnOutcome};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::drive::SteerTaken;
use crate::engine;
use crate::entries::{HubMessage, Merge, MergeState, Senders, StartOf};
use crate::holds::Holds;
use crate::node::{Node, now_ms};
use crate::store::{MessageRow, ThreadRow};
use crate::vm::driver::aside;

/// Streamed text is cut into a piece this long after its first word arrives.
const TEXT_PIECE: Duration = Duration::from_millis(50);
/// How long the first event of a turn waits for the message that started it
/// to show in the transcript, so the message comes first in the list.
const MESSAGE_FIRST: Duration = Duration::from_millis(300);
/// A call that started a helper is marked returned this long after the
/// helper ended, if the engine still shows it running.
const RETURN_GRACE_MS: i64 = 2_000;
/// A thread asleep this long is no longer watched.
const WATCH_AFTER_SLEEP: Duration = Duration::from_secs(30);
/// A turn shown as open is closed by the node when the engine has had no
/// process and no turn for it for this long.
const LOST_TURN: Duration = Duration::from_secs(5);
/// A turn shown as open is closed by the node when the engine has run no
/// turn for it this long and nothing has come of it, though its process
/// lives on: a warm harness whose turn ended without the end the node reads.
const LOST_TURN_WARM: Duration = Duration::from_secs(60);

/// Whether a turn the list shows as open, in a thread whose process lives
/// on, was lost: nothing is held to be read, nothing came of it for
/// [`LOST_TURN_WARM`], and the engine has run no turn in it for as long.
fn lost_warm_turn(open: bool, nothing_held: bool, has_process: bool, quiet: Duration, engine_idle: Option<Duration>) -> bool {
    open && nothing_held && has_process && quiet >= LOST_TURN_WARM && engine_idle.is_some_and(|idle| idle >= LOST_TURN_WARM)
}
/// A subagent still said working after its call returned, with no turn open,
/// is said ended by the node when its thread's process has been gone and
/// nothing has come for [`LOST_TURN`], or when its process lives on holding
/// no background work that asks a model and nothing has come for this long:
/// its end was never read.
const LOST_BACKGROUND_WARM: Duration = Duration::from_secs(300);

/// How the node ends the subagents still said working after their calls
/// returned (a background agent) while no turn is open, when nothing else
/// ever will: `None` while one may still end by itself. Not while a turn
/// runs or its events wait to be read (that turn's end decides), nor while
/// its process holds background work.
fn lost_background(
    running: bool,
    turn_open: bool,
    nothing_held: bool,
    turn_running: bool,
    has_process: bool,
    holds_model_work: bool,
    quiet: Duration,
) -> Option<ActionState> {
    if !running || turn_open || !nothing_held || turn_running {
        return None;
    }
    if !has_process {
        // Its process is gone, and the agent with it.
        return (quiet >= LOST_TURN).then_some(ActionState::Failed);
    }
    (!holds_model_work && quiet >= LOST_BACKGROUND_WARM).then_some(ActionState::Done)
}

/// Whether nothing is left for an asleep thread's task to do, so it may stop
/// watching: no message held, no event or text waiting, and no background
/// agent still said working or with steps of its trace still to carry (its
/// end, or the node's word that it ended, would never be said).
fn settled_to_unwatch(holding: bool, nothing_held: bool, text_waiting: bool, background_running: bool, progress_waiting: bool, trace_flush_due: bool) -> bool {
    !holding && nothing_held && !text_waiting && !background_running && !progress_waiting && !trace_flush_due
}

/// A thread's token stays in the store this long after its turn ended. A
/// turn that a crash cut is brought back within that time, by the engine or
/// by the node, and needs the token again.
const TOKEN_KEPT: Duration = Duration::from_secs(5);

/// Why a turn ended that the hub asked for and that never began.
const NEVER_BEGAN: &str = "the node stopped before this turn began";

/// How long a thread's engine may sit idle after its turn ended, its
/// process still up, before a message given past an action that the agent
/// never took is held again ([`hold_untaken`]): an engine that still has a
/// steer to give its parked runtime shows the thread working meanwhile.
const UNCONFIRMED_IDLE_GRACE: Duration = Duration::from_secs(2);

/// Since when the engine has run no turn in a thread, as its task last saw
/// it: marked on the task's second, and cleared whenever a turn begins or
/// ends ([`EngineIdle::turn_edge`]). A turn shorter than a second can begin
/// and end between two seconds, never seen running: the mark from before
/// it would else stand, and [`UNCONFIRMED_IDLE_GRACE`] pass in the very
/// pass that settles its end, with no grace at all.
#[derive(Debug, Default)]
struct EngineIdle(Option<Instant>);

impl EngineIdle {
    /// The second's look: how long the engine has been idle, counted from
    /// the first second it was seen so, or `None` while it runs a turn.
    fn second(&mut self, engine_running: bool, now: Instant) -> Option<Duration> {
        if engine_running {
            self.0 = None;
            return None;
        }
        Some(now.saturating_duration_since(*self.0.get_or_insert(now)))
    }

    /// A turn began or ended: the engine's idle is counted afresh from the
    /// next second.
    fn turn_edge(&mut self) {
        self.0 = None;
    }

    /// Whether the engine has sat idle the whole grace
    /// ([`UNCONFIRMED_IDLE_GRACE`]) since the last turn's edge.
    fn past_grace(&self, now: Instant) -> bool {
        self.0.is_some_and(|since| now.saturating_duration_since(since) >= UNCONFIRMED_IDLE_GRACE)
    }
}

/// What a thread's task is told from outside.
pub enum Note {
    /// A helper this thread started is running or has ended.
    Helper { helper: ThreadId, state: Progress },
    /// A thread this one's agent asked for may not start: what the call
    /// that asked is told.
    NotStarted { text: String },
    /// A message is held for this thread: give it when it can go.
    Held,
    /// The member's message that came in on a channel is held for this
    /// thread ([`member_on_channel`]): it, and the durable messages held
    /// ahead of it, go even while an action is in progress
    /// ([`release_action_bypass`]); what only goes into a running turn (the
    /// hub's nudge, another thread's question for this turn) stays held
    /// behind the action. Held, as [`Note::Held`].
    ChannelBypass,
    /// A turn the hub asked for with this message never began: the node
    /// stopped first (`why` is `None`), and it is ended as cut; or the
    /// engine refused its run, and it is ended as failed, with why. Whoever
    /// says so has marked the message to run again
    /// ([`crate::store::Store::cut_unbegun`],
    /// [`crate::store::Store::run_refused`]), as this is read only later.
    /// `marked`: every message whose row was seen to before this was said,
    /// which its end changes nothing of: this one, and, of a cut, every other
    /// of the thread the node's start found unbegun, one end answering all
    /// that wait. Those cut with it are marked so; one that was not has ended,
    /// or was asked for since and is the newer turn's.
    /// `turn_id`: the record's turn it was asked for in, if one. `let_go`:
    /// that turn was let go before the refusal, and the hub ended it then.
    NeverBegan { message: String, why: Option<String>, turn_id: Option<TurnId>, let_go: bool, marked: Vec<String> },
    /// The hub asked again for a turn whose message a turn had answered:
    /// nothing is run again, and that turn (`turn_id`, the one asked for
    /// now, never the one that answered it) ends at once.
    AnsweredAlready { message: String, turn_id: Option<TurnId> },
    /// `message` is about to be given to the engine, to begin the record's
    /// turn `turn_id` ([`Merge::note_waiting_turn`]).
    TurnWaits { message: String, turn_id: Option<TurnId> },
    /// The hub asked for `message`, which the engine has already, in the
    /// record's turn `now` rather than `was` ([`Merge::turn_now`]).
    TurnNow { message: String, was: Option<TurnId>, now: TurnId },
    /// The record's turn `turn_id` that `message` was to begin was let go
    /// unbegun ([`Merge::turn_gone`]). None: that of a hub that names none
    /// ([`Merge::unnamed_turn_gone`]).
    TurnGone { message: String, turn_id: Option<TurnId> },
    /// Something may have changed: look again.
    Look,
    /// An entry the hub says into the transcript (`HubFrame::ThreadEntry`):
    /// written under `key`, in place where it was said before.
    /// Boxed: an entry is large, every other note small.
    External { key: String, open: bool, entry: Box<pill_proto::transcript::EntryBody> },
    /// A steer of the member's or another thread's was accepted for the
    /// thread's turn (given, or held to be given): it goes into the list now,
    /// in its place, and what the agent does next comes after it
    /// ([`Merge::steered`]). Never for one that only goes into a running turn
    /// ([`turn_only`]: the hub's own, a question for that turn), which can
    /// miss its turn: it goes into the list when it arrives.
    Steered { message: String },
    /// A steer was given to the engine to begin a turn, or into one that may
    /// end before it reads it: the start of the turn it begins is said once
    /// the engine has it begun ([`begin_given`]).
    TurnGiven(TurnGiven),
    /// Computer use said something of this thread's: an action, or its
    /// hold on the desktop, said under `key` (again in place).
    Cua { key: String, open: bool, entry: Box<pill_proto::transcript::EntryBody> },
    /// The thread's foreground moved to another engine chat (NH-3: the one
    /// it ran in was left draining, or a draining one was taken up again):
    /// its follower lets go of the old chat and follows the new one from
    /// its start, keeping what it is told meanwhile. `from` is the chat it
    /// left, `to` the one it runs in now, and `drains` whether `from` was
    /// left draining, as the handoff decided it (never weighed again later,
    /// when that drain may already be over): the subagents of a chat left
    /// draining work on there, and are said ended only as its drain ends.
    Rechat { from: String, to: String, drains: bool },
    /// The drain of an engine chat the thread's foreground left (NH-3) ended:
    /// the subagents that worked on there are said ended (`finished`: its
    /// work done, else lost, cut off or stopped).
    DrainEnded { chat: String, finished: bool },
}

/// A steer given to the engine that begins a turn, or may
/// ([`Note::TurnGiven`]).
#[derive(Clone, Debug)]
pub struct TurnGiven {
    /// The engine's chat it was given in.
    chat: String,
    message: String,
    /// The engine's command for it.
    command: String,
    /// The last event of the chat's run journal before it was given.
    after: u64,
    /// Given into a turn that ran: it begins the next only if that one ends
    /// without having read it ([`Merge::next_start_of`]).
    into_running: bool,
    /// The engine drops it should the run go before its agent reads it
    /// (`onlyIfRunning`, not kept): a turn that completed without it may be
    /// the run's last, so its start waits until the agent was sent it.
    dropped_with_run: bool,
    at: Instant,
    /// When it was last found not sent yet, the turn before being over.
    unsent_at: Option<Instant>,
    /// What the turn it begins was given to run on, as the thread stood then.
    on: Option<crate::entries::RunsOn>,
}

impl TurnGiven {
    pub(crate) fn new(chat: &str, message: &str, command: String, after: u64) -> Self {
        Self { chat: chat.to_owned(), message: message.to_owned(), command, after, into_running: false, dropped_with_run: false, at: Instant::now(), unsent_at: None, on: None }
    }

    /// One given to run on `harness`, on `model` where one is named.
    pub(crate) fn on(self, harness: &str, model: Option<&str>) -> Self {
        Self { on: Some(crate::entries::RunsOn { harness: harness.to_owned(), model: model.map(str::to_owned) }), ..self }
    }

    /// One given into a turn that ran.
    pub(crate) fn into_running(self) -> Self {
        Self { into_running: true, ..self }
    }

    /// One the engine drops if the run goes before its agent reads it.
    pub(crate) fn dropped_with_run(self) -> Self {
        Self { dropped_with_run: true, ..self }
    }

    /// As one given, and last found unsent, `ago` earlier.
    #[cfg(test)]
    pub(crate) fn given_ago(self, ago: Duration) -> Self {
        let earlier = |at: Instant| at.checked_sub(ago).unwrap();
        Self { at: earlier(self.at), unsent_at: self.unsent_at.map(earlier), ..self }
    }

    /// Whether its start is looked for every [`BEGUN_LOOKED_EVERY`]: not
    /// while the turn it was given into goes on (`turn_open`), nor once it
    /// was given, or last found unsent with that turn over, a while ago.
    /// Each look that finds it unsent counts that anew, so one its harness
    /// holds back (ACP does for as long as its agent works on by itself,
    /// minutes at times) is looked for until it is sent, or its run goes.
    pub(crate) fn looked_for(&self, turn_open: bool) -> bool {
        self.unsent_at.unwrap_or(self.at).elapsed() < BEGUN_LOOKED_FOR && !(self.into_running && turn_open)
    }
}

/// How many steers wait for their turn's start at most; past that the oldest
/// is let go, its start said with its first words.
const GIVEN_KEPT: usize = 64;

/// Adds a steer to those whose turn's start is not said yet.
pub(crate) fn note_given(given: &mut Vec<TurnGiven>, turn: TurnGiven) {
    given.push(turn);
    if given.len() > GIVEN_KEPT {
        given.remove(0);
    }
}

/// How often, and for how long, a steer given to begin a turn is looked at
/// for its start ([`TurnGiven::looked_for`]); after that, with whatever else
/// the thread is.
pub(crate) const BEGUN_LOOKED_EVERY: Duration = Duration::from_millis(50);
pub(crate) const BEGUN_LOOKED_FOR: Duration = Duration::from_secs(10);

/// Says the start of a turn that a steer (`given`) began in a session that
/// lives already. Such a turn has no start of its own in the journal, and
/// opened by the first thing it says, it would run unknown to the hub while
/// its model thinks, and its first tool call reach the hub before it did.
///
/// Said only once the engine took the steer into its live runtime
/// (`began_live`, [`engine::Engine::steer_began_live`]) and runs a turn
/// (`running`), everything before it being read ([`Merge::start_of`]). So is
/// one given into a turn that ran and ended without it
/// ([`Merge::next_start_of`]): the engine shows the chat working on while a
/// steer it accepted is still to be read. That alone is no word of one the
/// engine drops with the run ([`TurnGiven::dropped_with_run`]): the runtime
/// may yet exit without reading it, and no turn would come. Its start waits
/// until the agent was sent it (`prompted`,
/// [`engine::Engine::steer_prompted`]) or said it took it. Let go with nothing said where its
/// start is said already, or the engine refused it, dropped it, held it, or
/// began it in a fresh session, whose own start says so. Let go too when it
/// was given a while ago ([`BEGUN_LOOKED_FOR`]) and the engine, done with it,
/// runs no turn: what it waits for never comes. Whether a start was said.
pub(crate) fn begin_given(given: &mut Vec<TurnGiven>, merge: &mut Merge, now: i64, who: &dyn Senders, began_live: impl Fn(&str) -> anyhow::Result<Option<bool>>, running: impl Fn() -> bool, prompted: impl Fn(&str) -> bool) -> bool {
    let mut began = false;
    given.retain_mut(|given| {
        let start = match given.into_running {
            true => merge.next_start_of(&given.message, given.after),
            false => merge.start_of(&given.message, given.after),
        };
        match start {
            StartOf::Said => return false,
            StartOf::Behind => return given.at.elapsed() < BEGUN_LOOKED_FOR || running() || matches!(began_live(&given.command), Ok(None)),
            StartOf::Due => {}
        }
        if given.dropped_with_run && !merge.took(&given.message, given.after) && !prompted(&given.message) {
            given.unsent_at = Some(Instant::now());
            return running();
        }
        match began_live(&given.command) {
            Ok(None) => true,
            Ok(Some(live)) => {
                // Shown running before it is resolved: over by now, what it
                // said is still to be read, and opens it.
                if live && running() {
                    merge.live_turn_began(now, given.on.clone(), who);
                    began = true;
                }
                false
            }
            Err(err) => {
                tracing::warn!(message = %given.message, command = %given.command, error = %err, "what the engine made of a steer's turn could not be read: its start is said with its first words");
                false
            }
        }
    });
    began
}

/// A stop the hub asked of a thread's turn ([`Threads::ask_stop`]).
#[derive(Clone, PartialEq, Eq)]
struct StopAsked {
    /// The engine's chat the turn ran in: where a journal stands says nothing
    /// of another chat's.
    chat: String,
    /// When that turn began, as the engine says it. Another run that takes
    /// its place began later.
    began: i64,
    /// Where the chat's run journal stood once the stop was over and the
    /// engine had no run of the thread left ([`Threads::stop_over`]). None
    /// where the stopped run outlasted the wait for its end.
    over: Option<u64>,
    /// The messages asked for since, each to begin a turn of its own
    /// ([`Threads::asks_turn`]).
    since: Vec<String>,
}

pub struct Threads {
    tasks: Mutex<HashMap<ThreadId, mpsc::UnboundedSender<Note>>>,
    /// How long each thread's turn may be quiet, when its turn said so.
    quiet_after: Mutex<HashMap<ThreadId, u64>>,
    /// The engine's ids of the threads it holds, from its own list.
    known: Mutex<HashSet<String>>,
    listed: tokio::sync::Notify,
    listed_once: std::sync::atomic::AtomicBool,
    /// The messages held for each thread, in the order they came. Whoever
    /// gives a thread a message into its turn holds the thread's lock on
    /// this, so two messages never pass each other. One lock per thread: a
    /// thread whose give waits on the engine holds up no other thread's.
    held: HeldQueues,
    /// Threads whose open turn has an action that has not returned.
    busy: Mutex<HashSet<ThreadId>>,
    /// Threads whose stopped turn is still being cleared up.
    stopping: Mutex<HashSet<ThreadId>>,
    /// Threads whose held messages wait for the hub's next turn: they were
    /// sent into a turn that the member stopped or that was cut, or they
    /// would have begun a turn the thread had no token for, or the thread's
    /// foreground moved to another chat ([`Moving::to`]). They start no
    /// turn of their own and go into the next turn the hub starts, or with
    /// the next message from the member or another thread when that one may
    /// begin a turn (the thread still has its token).
    for_next_turn: Mutex<HashSet<ThreadId>>,
    /// Threads whose foreground is about to move to another chat, while what
    /// runs in the one it leaves is ended ([`leaving`]): nothing is given
    /// there meanwhile.
    leaving: Mutex<HashSet<ThreadId>>,
    /// How many times running each thread's follower has failed with
    /// something held ([`Threads::stranded_again`]). An entry goes once a
    /// follower does not, or no more are started.
    stranded: Mutex<HashMap<ThreadId, u32>>,
    /// Threads whose kept messages the hub's new turn has freed, until that
    /// turn has begun an action or ended (or at once, where it was over
    /// already): before its first step, giving one could stop the turn where
    /// it stands.
    kept_for_step: Mutex<HashSet<ThreadId>>,
    /// Threads whose running turn the hub asked to stop, until the turn's end
    /// is read, or a later run's start ([`Threads::session_started`]).
    stop_asked: Mutex<HashMap<ThreadId, StopAsked>>,
    /// The rules each thread's last turn was given to say on every turn
    /// (`StartTurn::turn_rules`): a steer that starts the next turn itself,
    /// after the last one ended, says them too.
    turn_rules: Mutex<HashMap<ThreadId, Vec<String>>>,
    /// The frames of the hub's own held steers, and of those sent only for a
    /// running turn ([`Threads::only_running`]), by thread and message: each
    /// is answered once its message is given or has missed its turn.
    deferred: Mutex<HashMap<(ThreadId, String), String>>,
    /// Threads a message is being given to, how many at once, and when the
    /// last such give ended ([`Threads::giving`]): the thread's token is not
    /// taken out meanwhile, nor for [`TOKEN_KEPT`] after.
    giving: Mutex<HashMap<ThreadId, Giving>>,
    /// Each thread's token, held as a mark is taken and as it is taken out:
    /// one thread's wait for the store never holds up another's give.
    giving_holds: Holds<ThreadId>,
    /// The steers this node gave each thread's running turn that the agent
    /// has not yet said it took (`AgentEvent::Steered`), in the order they
    /// were given, as the engine's own ledger of routed steers has them.
    /// Each is kept with its message when it was a durable one given past
    /// an action in progress ([`member_on_channel`]): a stop or cut of the
    /// turn before the agent took it drops it in the harness and the
    /// engine, so the node holds it again for the thread's next turn
    /// ([`settle_after_stop`]). Pushed under the lock on `held`, before the
    /// give, so the agent's word cannot come first.
    unconfirmed_steers: Mutex<HashMap<ThreadId, Unconfirmed>>,
    /// The steers only for the running turn the engine has not yet said it
    /// took or refused, by thread and message, with the command each was
    /// queued as ([`watch_steer`]): given, but never counted so until the
    /// engine's verdict. Sent again meanwhile, one is not given twice.
    steers_watched: Mutex<HashMap<(ThreadId, String), WatchedSteer>>,
    /// The durable messages of the hub's own each thread held, their frames
    /// answered already, handed back to the hub with no turn to take them
    /// ([`hand_back`]), in the order they were: never given by the node,
    /// said in every held frame until the hub says it took them
    /// ([`returned_taken`]).
    returned: Mutex<HashMap<ThreadId, Vec<MessageRow>>>,
}

/// A steer whose verdict is watched for ([`Threads::steers_watched`]): the
/// command it was queued as, and the message, for a fork of the thread to
/// settle it ([`drop_held_for_fork`]).
#[derive(Clone, Debug)]
struct WatchedSteer {
    command: String,
    message: MessageRow,
}

/// The messages held for each thread ([`Threads::held`]), each thread's
/// behind a lock of its own. A thread's entry goes once its queue is empty
/// and no one else holds or waits for its lock.
#[derive(Default)]
pub(crate) struct HeldQueues {
    queues: Mutex<HashMap<ThreadId, Arc<tokio::sync::Mutex<VecDeque<MessageRow>>>>>,
}

impl HeldQueues {
    /// The thread's held messages, locked until the guard is dropped.
    async fn lock(&self, thread: &ThreadId) -> HeldQueue<'_> {
        let queue = self.queues.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(thread.clone()).or_default().clone();
        HeldQueue { queues: self, thread: thread.clone(), guard: Some(queue.lock_owned().await) }
    }

    /// Whether anything may be held for the thread, never waiting for its
    /// lock: true too while someone has that lock.
    fn may_hold(&self, thread: &ThreadId) -> bool {
        self.queues.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains_key(thread)
    }

    /// How many threads have an entry: held messages, or a lock taken.
    #[cfg(test)]
    fn entries(&self) -> usize {
        self.queues.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len()
    }
}

/// One thread's held messages, its lock held ([`HeldQueues::lock`]).
pub(crate) struct HeldQueue<'a> {
    queues: &'a HeldQueues,
    thread: ThreadId,
    guard: Option<tokio::sync::OwnedMutexGuard<VecDeque<MessageRow>>>,
}

impl std::ops::Deref for HeldQueue<'_> {
    type Target = VecDeque<MessageRow>;

    fn deref(&self) -> &Self::Target {
        self.guard.as_ref().expect("held until dropped")
    }
}

impl std::ops::DerefMut for HeldQueue<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.guard.as_mut().expect("held until dropped")
    }
}

impl Drop for HeldQueue<'_> {
    /// An empty queue's entry goes, decided under the map's lock, so no one
    /// takes the thread's lock out of it meanwhile. Only when no one else has
    /// it (the map and `mine` are its only holders): one waiting for the lock
    /// keeps it, and lets it go itself. The thread's own lock is let go first,
    /// under the map's: let go after, one that waited could be done with it
    /// before this guard's hold on it was gone, each leaving the entry to the
    /// other. So the queue is looked at again: one that waited may have put a
    /// message in it since, and be done with it already.
    fn drop(&mut self) {
        let Some(guard) = self.guard.take() else { return };
        if guard.is_empty() {
            let mut all = self.queues.queues.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mine = tokio::sync::OwnedMutexGuard::mutex(&guard).clone();
            drop(guard);
            if all.get(&self.thread).is_some_and(|queue| Arc::ptr_eq(queue, &mine) && Arc::strong_count(queue) == 2) && mine.try_lock().is_ok_and(|queue| queue.is_empty()) {
                all.remove(&self.thread);
            }
        }
    }
}

/// The steers given a thread's running turn the agent has not said it took
/// ([`Threads::unconfirmed_steers`]): each message's id, and the message
/// itself when a stop or cut is to hold it again.
type Unconfirmed = VecDeque<(String, Option<MessageRow>)>;

/// How a thread stands for messages being given to it.
#[derive(Default)]
struct Giving {
    now: usize,
    ended: Option<Instant>,
}

/// A message is being given to a thread while this lives: its token stays.
/// Dropped however the give ends, a panic included.
pub(crate) struct GivingMark<'a> {
    threads: &'a Threads,
    thread: ThreadId,
}

impl Drop for GivingMark<'_> {
    fn drop(&mut self) {
        let mut giving = self.threads.giving.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(stands) = giving.get_mut(&self.thread) {
            stands.now = stands.now.saturating_sub(1);
            stands.ended = Some(Instant::now());
        }
    }
}

impl Threads {
    pub fn new() -> Self {
        Self {
            tasks: Mutex::new(HashMap::new()),
            quiet_after: Mutex::new(HashMap::new()),
            known: Mutex::new(HashSet::new()),
            listed: tokio::sync::Notify::new(),
            listed_once: std::sync::atomic::AtomicBool::new(false),
            held: HeldQueues::default(),
            busy: Mutex::new(HashSet::new()),
            stopping: Mutex::new(HashSet::new()),
            for_next_turn: Mutex::new(HashSet::new()),
            leaving: Mutex::new(HashSet::new()),
            stranded: Mutex::new(HashMap::new()),
            kept_for_step: Mutex::new(HashSet::new()),
            stop_asked: Mutex::new(HashMap::new()),
            turn_rules: Mutex::new(HashMap::new()),
            deferred: Mutex::new(HashMap::new()),
            giving: Mutex::new(HashMap::new()),
            giving_holds: Holds::default(),
            unconfirmed_steers: Mutex::new(HashMap::new()),
            steers_watched: Mutex::new(HashMap::new()),
            returned: Mutex::new(HashMap::new()),
        }
    }

    /// What the thread handed back that the hub has not said it took.
    fn returned_of(&self, thread: &ThreadId) -> Vec<MessageRow> {
        self.returned.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(thread).cloned().unwrap_or_default()
    }

    /// The engine's verdict on `message`, queued as `command`, is watched
    /// for ([`watch_steer`]) from now: a watch of it before is over.
    fn begin_steer_watch(&self, thread: &ThreadId, message: &MessageRow, command: &str) {
        self.steers_watched
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert((thread.clone(), message.id.clone()), WatchedSteer { command: command.to_owned(), message: message.clone() });
    }

    /// Whether the engine's verdict on `message` is still watched for.
    fn steer_watched(&self, thread: &ThreadId, message: &str) -> bool {
        self.steers_watched.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains_key(&(thread.clone(), message.to_owned()))
    }

    /// Whether the watch of `message` is still the one of `command`.
    fn watching_steer(&self, thread: &ThreadId, message: &str, command: &str) -> bool {
        self.steers_watched.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&(thread.clone(), message.to_owned())).is_some_and(|watched| watched.command == command)
    }

    /// The watch of `message` by `command` ends: true when it was still
    /// that one, so its verdict is this caller's alone to settle.
    fn end_steer_watch(&self, thread: &ThreadId, message: &str, command: &str) -> bool {
        let mut all = self.steers_watched.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let key = (thread.clone(), message.to_owned());
        if all.get(&key).is_some_and(|watched| watched.command == command) {
            all.remove(&key);
            return true;
        }
        false
    }

    /// `message` is given again: any watch of an earlier give of it is
    /// over, never settling it after this give. Returns whether one was.
    fn forget_steer_watch(&self, thread: &ThreadId, message: &str) -> bool {
        self.steers_watched.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&(thread.clone(), message.to_owned())).is_some()
    }

    /// Every watch of the thread's steers ends, each one's message with it
    /// ([`drop_held_for_fork`]): none settles after this. Each comes with
    /// the frame that waited on its verdict ([`Threads::defer`]), taken out
    /// here: the caller answers it, as no verdict will now.
    fn take_steer_watches(&self, thread: &ThreadId) -> Vec<(WatchedSteer, Option<String>)> {
        let watches: Vec<WatchedSteer> = {
            let mut all = self.steers_watched.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let keys: Vec<(ThreadId, String)> = all.keys().filter(|(watched, _)| watched == thread).cloned().collect();
            keys.into_iter().filter_map(|key| all.remove(&key)).collect()
        };
        watches
            .into_iter()
            .map(|watched| {
                let frame = self.take_deferred(thread, &watched.message.id);
                (watched, frame)
            })
            .collect()
    }

    /// Marks a message being given to `thread` until the mark is dropped:
    /// taken before its token is read, so the token is not taken out from
    /// under a turn the message begins. The engine may take a moment more
    /// to show that turn running, so the token also stays [`TOKEN_KEPT`]
    /// after the last mark is dropped. Waits, off the runtime, for a token
    /// of this thread being taken out ([`Self::clear_token_unless_giving`]).
    pub(crate) fn giving(&self, thread: &ThreadId) -> GivingMark<'_> {
        let _hold = self.giving_holds.hold(thread);
        self.giving.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(thread.clone()).or_default().now += 1;
        GivingMark { threads: self, thread: thread.clone() }
    }

    /// Takes the thread's token out with `clear`, unless a message is being
    /// given to it or was within [`TOKEN_KEPT`]: true when it was taken out.
    /// Decided and done under the same hold of the thread a mark is taken
    /// under, so a give either sees the token gone or keeps it. `clear` may
    /// wait for the store: the marks' own lock is not held meanwhile, which
    /// every other thread's give takes.
    pub(crate) fn clear_token_unless_giving(&self, thread: &ThreadId, clear: impl FnOnce() -> anyhow::Result<()>) -> anyhow::Result<bool> {
        let _hold = self.giving_holds.hold(thread);
        let marks = || self.giving.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if marks().get(thread).is_some_and(|stands| stands.now > 0 || stands.ended.is_some_and(|ended| ended.elapsed() < TOKEN_KEPT)) {
            return Ok(false);
        }
        clear()?;
        marks().remove(thread);
        Ok(true)
    }

    /// The frame a held message came in, answered later: one of the hub's
    /// own, or one sent only for a running turn ([`Threads::only_running`]).
    fn defer(&self, thread: &ThreadId, message: &str, frame: &str) {
        self.deferred.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert((thread.clone(), message.to_owned()), frame.to_owned());
    }

    fn take_deferred(&self, thread: &ThreadId, message: &str) -> Option<String> {
        self.deferred.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&(thread.clone(), message.to_owned()))
    }

    /// Whether a frame waits to be answered for the held message `message`
    /// ([`Threads::defer`]).
    fn has_deferred(&self, thread: &ThreadId, message: &str) -> bool {
        self.deferred_of(thread, message).is_some()
    }

    /// The frame that waits to be answered for `message`, left waiting.
    fn deferred_of(&self, thread: &ThreadId, message: &str) -> Option<String> {
        self.deferred.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&(thread.clone(), message.to_owned())).cloned()
    }

    /// Whether held `message`, a durable one of the member's or another
    /// thread's, was sent only for a running turn (its frame said
    /// `only_running`): its frame waits while it is held, where any other
    /// such message's is answered as it is held. It goes only into a turn
    /// that runs, and one that ends, is stopped or cut first hands it back
    /// on that frame, for the hub to carry with its channel.
    fn only_running(&self, thread: &ThreadId, message: &MessageRow) -> bool {
        !turn_only(thread, message) && self.has_deferred(thread, &message.id)
    }

    /// The rules a thread's turn says on every turn, as its latest turn the
    /// hub started gave them.
    pub fn set_turn_rules(&self, thread: &ThreadId, rules: &[String]) {
        let mut all = self.turn_rules.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if rules.is_empty() {
            all.remove(thread);
        } else {
            all.insert(thread.clone(), rules.to_vec());
        }
    }

    /// The rules a thread's last turn was given to say on every turn.
    pub fn turn_rules(&self, thread: &ThreadId) -> Vec<String> {
        self.turn_rules.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(thread).cloned().unwrap_or_default()
    }

    /// The hub asked for the thread's running turn to stop: the one in the
    /// engine's `chat` that began at `began` ([`engine::Engine::turn_began`]).
    /// Asked again of the same turn, what was asked for since stays so.
    pub fn ask_stop(&self, thread: &ThreadId, chat: &str, began: i64) {
        let mut stops = self.stops_asked();
        let since = stops.remove(thread).filter(|asked| asked.chat == chat && asked.began == began).map(|asked| asked.since).unwrap_or_default();
        stops.insert(thread.clone(), StopAsked { chat: chat.to_owned(), began, over: None, since });
    }

    /// The stop asked of the thread is over and the engine has no run of its
    /// `chat` left, that chat's journal's last event being `journal`. The
    /// stopped turn's end may still be read, or come after `journal`; but it
    /// may never come: a start retry the stop overtook journals none once a
    /// newer run has the chat. Nothing where the stop was of another chat.
    pub fn stop_over(&self, thread: &ThreadId, chat: &str, journal: u64) {
        if let Some(asked) = self.stops_asked().get_mut(thread).filter(|asked| asked.chat == chat) {
            asked.over = Some(journal);
        }
    }

    /// `message` is about to be given to the engine to begin a turn of its
    /// own: a stop no end has answered yet is of a turn before it
    /// ([`Threads::asked_since_stop`]).
    pub fn asks_turn(&self, thread: &ThreadId, message: &str) {
        if let Some(asked) = self.stops_asked().get_mut(thread)
            && !asked.since.iter().any(|since| since == message)
        {
            asked.since.push(message.to_owned());
        }
    }

    /// A session of the thread started in `chat`, as that chat's journal's
    /// event `seq` says. Where it is a later run's than the one the hub asked
    /// to stop, the stopped turn has no end to come, and the next end is not
    /// one the hub asked for. Whether it was so.
    ///
    /// It is a later run's in another chat, whose journal counts by itself;
    /// after the stop was over with no run left; or, where the stopped run
    /// outlasted the wait for its end, once another has its place. `running`,
    /// asked only then: when the turn now running began, where that is the
    /// turn the event starts ([`engine::Engine::turn_began_by`]).
    fn session_started(&self, thread: &ThreadId, chat: &str, seq: u64, running: impl FnOnce() -> Option<i64>) -> bool {
        let Some(asked) = self.stops_asked().get(thread).cloned() else { return false };
        let later = asked.chat != chat
            || match asked.over {
                Some(journal) => seq > journal,
                None => running().is_some_and(|began| began != asked.began),
            };
        if later {
            self.forget_stop(thread, &asked);
        }
        later
    }

    /// The messages asked for since the hub asked for the thread's turn to
    /// stop, where the end that `chat`'s journal says at `seq`, no turn being
    /// open, is that stopped turn's: theirs are still to begin, and it is not
    /// their end. None where none was asked for since.
    ///
    /// A run the engine stopped says it was `interrupted`, and nothing once
    /// another has its place. Any other end that comes after the stop was
    /// over is a later turn's, which nobody asked to stop: the stop goes.
    fn asked_since_stop(&self, thread: &ThreadId, chat: &str, seq: u64, interrupted: bool) -> Vec<String> {
        let Some(asked) = self.stops_asked().get(thread).cloned().filter(|asked| !asked.since.is_empty()) else { return Vec::new() };
        if asked.chat == chat && (interrupted || asked.over.is_some_and(|journal| seq <= journal)) {
            return asked.since;
        }
        self.forget_stop(thread, &asked);
        Vec::new()
    }

    /// Whether `message` was asked for since the hub asked for the thread's
    /// turn to stop, and no end has answered that yet.
    fn waits_behind_stop(&self, thread: &ThreadId, message: &str) -> bool {
        self.stops_asked().get(thread).is_some_and(|asked| asked.since.iter().any(|since| since == message))
    }

    /// The stop `asked` goes, unless another was asked for meanwhile.
    fn forget_stop(&self, thread: &ThreadId, asked: &StopAsked) {
        let mut stops = self.stops_asked();
        if stops.get(thread) == Some(asked) {
            stops.remove(thread);
        }
    }

    /// Whether the hub asked for the thread's turn to stop, and no end has
    /// answered it yet. Looked at only: the end that answers it takes it.
    fn stop_pending(&self, thread: &ThreadId) -> bool {
        self.stops_asked().contains_key(thread)
    }

    fn take_stop_asked(&self, thread: &ThreadId) -> bool {
        self.stops_asked().remove(thread).is_some()
    }

    fn stops_asked(&self) -> std::sync::MutexGuard<'_, HashMap<ThreadId, StopAsked>> {
        self.stop_asked.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn flag(set: &Mutex<HashSet<ThreadId>>, thread: &ThreadId, on: bool) {
        let mut set = set.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if on {
            set.insert(thread.clone());
        } else {
            set.remove(thread);
        }
    }

    fn has(set: &Mutex<HashSet<ThreadId>>, thread: &ThreadId) -> bool {
        set.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(thread)
    }

    fn busy(&self, thread: &ThreadId) -> bool {
        self.busy.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(thread)
    }

    /// Whether the thread's stopped turn is still being cleared up.
    pub fn stopping(&self, thread: &ThreadId) -> bool {
        self.stopping.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(thread)
    }

    pub fn set_stopping(&self, thread: &ThreadId, on: bool) {
        Self::flag(&self.stopping, thread, on);
    }

    /// Whether the thread's foreground is about to leave its chat
    /// ([`leaving`]).
    fn leaving(&self, thread: &ThreadId) -> bool {
        Self::has(&self.leaving, thread)
    }

    /// The thread's foreground has left its chat, or is not to: whether it
    /// was about to.
    fn left(&self, thread: &ThreadId) -> bool {
        self.leaving.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(thread)
    }

    fn for_next_turn(&self, thread: &ThreadId) -> bool {
        self.for_next_turn.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(thread)
    }

    /// A follower of the thread has failed with something held, having run
    /// for `ran`: how long until one is started for it again, twice as long
    /// each time running ([`HELD_TOLD_AGAIN`], at most
    /// [`HELD_TOLD_AGAIN_AT_MOST`]). `None` once [`STRANDED_RETRIES`] were
    /// started in a row: no more are, and the count begins afresh. What is
    /// held then waits until another message is held for the thread, its
    /// foreground moves to another chat, or its next turn ends of itself: a
    /// follower started for anything else does not know of it. A next turn
    /// that is stopped or cut gives none of it: it waits on for the turn
    /// after ([`settle_after_stop`]). What waited for the hub's next turn
    /// already is freed as that turn starts, before it ends ([`give_kept`]).
    /// One that ran for [`STRANDED_FORGOTTEN`] failed of something else than
    /// the one before it: counted from one.
    fn stranded_again(&self, thread: &ThreadId, ran: Duration) -> Option<Duration> {
        let mut all = self.stranded.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = if ran >= STRANDED_FORGOTTEN { 0 } else { all.get(thread).copied().unwrap_or(0) };
        if before >= STRANDED_RETRIES {
            all.remove(thread);
            return None;
        }
        all.insert(thread.clone(), before + 1);
        Some(HELD_TOLD_AGAIN.saturating_mul(1 << before).min(HELD_TOLD_AGAIN_AT_MOST))
    }

    /// The thread's follower did not fail with something held, or gave all
    /// that was: the next one that does is the first.
    fn not_stranded(&self, thread: &ThreadId) {
        self.stranded.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(thread);
    }

    /// How many followers of the thread have failed in a row so far
    /// ([`Threads::stranded_again`]).
    fn stranded_times(&self, thread: &ThreadId) -> Option<u32> {
        self.stranded.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(thread).copied()
    }

    /// [`Threads::not_stranded`], unless another follower of the thread has
    /// failed since `times` was read ([`Threads::stranded_times`]): that count
    /// is its own to go on from.
    fn not_stranded_since(&self, thread: &ThreadId, times: Option<u32>) {
        let mut all = self.stranded.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if all.get(thread).copied() == times {
            all.remove(thread);
        }
    }

    /// The agent said it took a steer given its running turn: the one its
    /// word names (`message_id`, never another steer's: absent, nothing),
    /// else (an older engine's word) the oldest. Returns its id, and whether
    /// it was given past an action, kept in the store as untaken until now
    /// ([`crate::store::Store::note_untaken`]).
    fn steer_confirmed(&self, thread: &ThreadId, message_id: Option<&str>) -> Option<(String, bool)> {
        let mut all = self.unconfirmed_steers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let steers = all.get_mut(thread)?;
        let taken = match message_id {
            Some(id) => steers.iter().position(|(given, _)| given == id).and_then(|at| steers.remove(at)),
            None => steers.pop_front(),
        };
        if steers.is_empty() {
            all.remove(thread);
        }
        taken.map(|(id, message)| (id, message.is_some()))
    }

    /// Whether a durable message given past an action is among the steers
    /// the agent has not said it took ([`Threads::unconfirmed_steers`]).
    fn has_unconfirmed_past_action(&self, thread: &ThreadId) -> bool {
        self.unconfirmed_steers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(thread)
            .is_some_and(|steers| steers.iter().any(|(_, message)| message.is_some()))
    }

    /// A steer given the thread's turn that the engine refused, out of the
    /// ledger of those the agent has yet to take: the latest given under
    /// `message`. Returns whether it was there (a stop or the turn's end
    /// may have taken the ledger first).
    fn unnote_steer(&self, thread: &ThreadId, message: &str) -> bool {
        let mut all = self.unconfirmed_steers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(steers) = all.get_mut(thread) else { return false };
        let at = steers.iter().rposition(|(id, _)| id == message);
        if let Some(at) = at {
            steers.remove(at);
        }
        if steers.is_empty() {
            all.remove(thread);
        }
        at.is_some()
    }

    /// The steers given the thread's turn that the agent never said it
    /// took, in the order given: the turn is over, and the ledger with it.
    fn take_unconfirmed_steers(&self, thread: &ThreadId) -> Unconfirmed {
        self.unconfirmed_steers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(thread).unwrap_or_default()
    }

    pub fn set_quiet_after(&self, thread: &ThreadId, ms: Option<u64>) {
        let mut quiet = self.quiet_after.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match ms {
            Some(ms) => quiet.insert(thread.clone(), ms),
            None => quiet.remove(thread),
        };
    }

    fn quiet_after(&self, thread: &ThreadId) -> Option<u64> {
        self.quiet_after.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(thread).copied()
    }

    /// Whether a task follows the thread now. Asked by the retention sweep
    /// under its gate ([`crate::retention::gate`]), which [`ensure`] takes
    /// too, so no follower starts between this answer and what the sweep
    /// does on it.
    pub fn followed(&self, thread: &ThreadId) -> bool {
        self.tasks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(thread).is_some_and(|tx| !tx.is_closed())
    }

    /// Whether the engine holds the thread it knows by `chat`.
    pub fn engine_has(&self, chat: &str) -> bool {
        self.known.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(chat)
    }

    pub fn note_created(&self, chat: &str) {
        self.known.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(chat.to_owned());
    }

    /// Wait until the engine's list of threads has been read once.
    pub async fn listed(&self) {
        while !self.listed_once.load(std::sync::atomic::Ordering::Acquire) {
            let waiting = self.listed.notified();
            if self.listed_once.load(std::sync::atomic::Ordering::Acquire) {
                break;
            }
            let _ = tokio::time::timeout(Duration::from_secs(5), waiting).await;
        }
    }
}

impl Default for Threads {
    fn default() -> Self {
        Self::new()
    }
}

/// How long after a thread's follower failed with something held it is told
/// of it again ([`ensure`]): the first time, then twice as long each time
/// running ([`Threads::stranded_again`]).
const HELD_TOLD_AGAIN: Duration = Duration::from_secs(1);

/// The longest a thread whose follower keeps failing waits to be told again.
const HELD_TOLD_AGAIN_AT_MOST: Duration = Duration::from_secs(30);

/// How many times running a follower is started again for what is held for
/// its thread, each having failed, before it is left held: about a minute.
const STRANDED_RETRIES: u32 = 6;

/// A follower that ran this long before it failed was well: its failure is
/// the first, whatever came before it. Longer than any wait between two.
const STRANDED_FORGOTTEN: Duration = Duration::from_secs(60);

/// Start the task for a thread, if it has none. As it is called it only
/// looks at whether the thread's row is here, by the row's primary key's
/// index alone ([`crate::store::Store::thread_exists`]), and marks the
/// thread followed: a wait for the store or the sweep there is off the
/// runtime, and holds up what no other thread is told ([`claim_follower`]).
/// Its whole row (whose list of tools can be some hundreds
/// of KB) is read in the task it starts, on the runtime's blocking threads
/// (`load_follower_row`), by [`crate::store::Store::thread_for_follow`]: on
/// the read-only connection the walks use, once the file is in write-ahead
/// mode, so `db` stays free for writes, for `thread_exists`, for what the
/// node puts back as it starts (a thread at a time) and for the lists of
/// tools it says it holds as it greets the hub. That connection is shared
/// with the store's other walks. Those at start (`Store::startup_threads`,
/// `Store::live_thread_ids`) and the retention sweep's
/// (`Store::thread_chats`, `Store::thread_folders`,
/// `Store::current_sessions`) read only columns before the lists, but
/// [`crate::store::Store::lifecycle_dirs`] reads an archived row's
/// `archived_at`, stored after its list, and
/// [`crate::store::Store::helpers_under`] reads helpers' whole rows; and
/// every other follower reads its own whole row there too. So a follower may
/// still start behind another walk or follower over rows that hold their
/// lists, while `db` stays free. Where that connection is not open, the read
/// is on `db`. Whatever is told the thread meanwhile waits for its task.
pub fn ensure(node: &Arc<Node>, thread: &ThreadId) {
    let Some(rx) = claim_follower(&node.threads, thread, || node.store().thread_exists(thread)) else {
        return;
    };
    start_follower(node, thread, rx);
}

/// The task of a thread just claimed ([`claim_follower`]), which reads what
/// the thread is told from `rx`.
fn start_follower(node: &Arc<Node>, thread: &ThreadId, rx: mpsc::UnboundedReceiver<Note>) {
    let node = node.clone();
    let thread = thread.clone();
    tokio::spawn(async move {
        let failed_before = node.threads.stranded_times(&thread);
        let (store_node, load_thread) = (node.clone(), thread.clone());
        let (row, rx) = match load_follower_row(&node.threads, &thread, rx, move || store_node.store().thread_for_follow(&load_thread)).await {
            Ok(Some(loaded)) => loaded,
            // Gone: nothing is left to start one for.
            Ok(None) => {
                node.threads.not_stranded_since(&thread, failed_before);
                return;
            }
            // It may be read a moment later: a failure like any other. Told of
            // nothing held, it leaves the count to those that were.
            Err(held) => {
                if held.holding {
                    start_again(&node, &thread, held, Duration::ZERO).await;
                }
                return;
            }
        };
        let began = Instant::now();
        let (mut row, mut rx) = (row, rx);
        // The chat last followed, and whether what it holds is read to let
        // the thread's `live` mark go: never after a move to a chat whose
        // row could not be read (that old chat says nothing of the new one).
        // What is held for the thread goes on with it from chat to chat. None
        // at first: one kept from before a restart of the node is given again
        // by the node's start, never from here.
        let mut held = HeldOver::default();
        // Whether it stopped, other than by settling, with something held.
        let mut stranded = false;
        let (chat, release) = loop {
            let chat = row.chat.clone();
            match follow(&node, row, &mut rx, &mut held).await {
                // Its foreground moved chat (NH-3): followed there by the
                // same task, so nothing told the thread meanwhile is lost,
                // from where the move set its list to read the new chat's
                // journal, in a new era ([`crate::store::Store::set_thread_chat_at`]).
                Ok(true) => {
                    let (store_node, load_thread) = (node.clone(), thread.clone());
                    match tokio::task::spawn_blocking(move || store_node.store().thread_for_follow(&load_thread)).await {
                        Ok(Ok(Some(next))) => {
                            tracing::info!(%thread, from = %chat, to = %next.chat, "the thread's foreground runs in another chat: followed there");
                            row = next;
                            continue;
                        }
                        _ => {
                            stranded = held.holding;
                            break (chat, false);
                        }
                    }
                }
                Ok(false) => break (chat, true),
                Err(err) => {
                    tracing::warn!(%thread, error = %err, "a thread's task stopped");
                    stranded = held.holding;
                    break (chat, true);
                }
            }
        };
        // Before `rx` goes, so no follower started for it meanwhile can be
        // marked followed and then have the mark taken here.
        if release {
            let (of, thread, chat) = (node.clone(), thread.clone(), chat.clone());
            if let Err(err) = tokio::task::spawn_blocking(move || release_live_on_exit(&of, &thread, &chat)).await {
                tracing::warn!(error = %err, "the task letting a thread's followed mark go stopped");
            }
        }
        stranded |= held.left_unread(rx);
        // Nothing watches the thread now: a turn or work it last said it
        // held is not left standing at the hub.
        let idle = if node.engine.has_process(&chat) { LiveState::Warm } else { LiveState::Asleep };
        node.link.state_idle(&thread, idle);
        remove_closed_task(&node.threads, &thread);
        // It failed, or moved to a chat whose row could not be read, with
        // something held, or ended before it read that something is: a
        // follower started for it is told again, a moment later. Not one for a
        // thread that is gone; and never round and round: one that fails again
        // waits longer each time, and only so many times
        // ([`Threads::stranded_again`]).
        if !stranded {
            node.threads.not_stranded_since(&thread, failed_before);
            return;
        }
        start_again(&node, &thread, held, began.elapsed()).await;
    });
}

/// A follower of the thread has failed with something held (`held`), having
/// run for `ran`: one is started for it again, a while later, unless too many
/// failed in a row ([`Threads::stranded_again`]). Whether the thread is still
/// here may not be readable then either: that counts as one more failure.
async fn start_again(node: &Arc<Node>, thread: &ThreadId, held: HeldOver, ran: Duration) {
    let mut ran = ran;
    loop {
        let Some(wait) = node.threads.stranded_again(thread, ran) else {
            tracing::warn!(%thread, retries = STRANDED_RETRIES, "a thread's task failed each time it was started again for what is held for it: started no more for that, what is held stays held until another message is held, the thread moves to another chat or its next turn ends (stopped or cut: until the turn after; waiting for the hub's next turn already: until that starts)");
            return;
        };
        let failed = node.threads.stranded_times(thread);
        tokio::time::sleep(wait).await;
        let closing = node.closing.load(std::sync::atomic::Ordering::Acquire);
        // Told, a follower counts itself if it fails, or lets the count go.
        if !closing && noted(node, thread, held_note(held.channel_bypass, false)) {
            return;
        }
        if closing || matches!(aside(|| node.store().thread_exists(thread)), Ok(false)) {
            // None is started: nothing else would take its count out.
            node.threads.not_stranded_since(thread, failed);
            return;
        }
        ran = Duration::ZERO;
    }
}

/// A thread's follower has ended other than by the node stopping (its
/// transcript, journal or notes closed, or it failed): its `live` mark goes
/// unless the engine still runs a turn or work of the thread's (background
/// work of any kind, or model work such as a wake turn that is due), or its list
/// shows a turn open ([`crate::store::Store::release_live`]). Left, the mark
/// had the node follow it again and drop its stale hub rows at every start
/// (#9912). A follower that settled asleep let it go itself already. One
/// the node's stop ends keeps it: the next start reads its journal on.
fn release_live_on_exit(node: &Node, thread: &ThreadId, chat: &str) {
    let closing = node.closing.load(std::sync::atomic::Ordering::Acquire);
    if !releases_live_on_exit(closing, node.engine.turn_running(chat), node.engine.holds_work(chat), node.engine.holds_model_work(chat)) {
        return;
    }
    match aside(|| node.store().release_live(thread)) {
        Ok(true) => tracing::info!(%thread, "the thread's follower ended with no turn open: no longer followed at the next start"),
        Ok(false) => {}
        Err(err) => tracing::warn!(%thread, error = %err, "the thread's follower ended, and could not mark it no longer followed"),
    }
}

/// Whether a follower that ended may let its thread's `live` mark go, the
/// list's open turn aside (the store reads that): never as the node stops,
/// nor while the engine runs a turn or holds work of the thread's:
/// background work of any kind (`holds_background`,
/// [`crate::engine::Engine::holds_work`]) or model work such as a due wake
/// turn (`holds_model_work`, [`crate::engine::Engine::holds_model_work`]),
/// read as the follower's own pass reads them.
fn releases_live_on_exit(closing: bool, turn_running: bool, holds_background: bool, holds_model_work: bool) -> bool {
    !closing && !turn_running && !holds_background && !holds_model_work
}

/// Marks `thread` followed, once: what its task is to read what it is told
/// from, or `None` when it has a task already (`exists` is then never
/// asked, nor the sweep waited for), or `exists` says it is not here or
/// cannot say. Not while the retention sweep changes what a follower starts
/// from (its journal and where the list reads it from): the sweep's gate is
/// taken first, before the tasks, as the sweep takes them, and the thread is
/// marked before either is let go, so the sweep never sees it unfollowed in
/// between.
///
/// `exists` may wait for the store, and is asked with neither held: whatever
/// any thread is told takes the tasks. A thread whose row goes after it said
/// yes is found gone as its task reads the row (`load_follower_row`), as one
/// that goes just after it is marked. Both waits, for the store and for the
/// sweep, are off the runtime ([`aside`]).
fn claim_follower(threads: &Threads, thread: &ThreadId, exists: impl FnOnce() -> anyhow::Result<bool>) -> Option<mpsc::UnboundedReceiver<Note>> {
    if threads.followed(thread) {
        return None;
    }
    aside(|| {
        match exists() {
            Ok(true) => {}
            Ok(false) => return None,
            Err(err) => {
                tracing::warn!(%thread, error = %err, "could not see whether a thread exists");
                return None;
            }
        }
        let _sweep = crate::retention::gate();
        let mut tasks = threads.tasks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // Followed since, by another that was told of it.
        if tasks.get(thread).is_some_and(|tx| !tx.is_closed()) {
            return None;
        }
        let (tx, rx) = mpsc::unbounded_channel();
        tasks.insert(thread.clone(), tx);
        Some(rx)
    })
}

/// Forgets `thread`'s task once nothing reads what it is told: never one
/// started for it again since, which still reads.
fn remove_closed_task(threads: &Threads, thread: &ThreadId) {
    let mut tasks = threads.tasks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if tasks.get(thread).is_some_and(|tx| tx.is_closed()) {
        tasks.remove(thread);
    }
}

/// A claimed follower's whole row, read by `load` off the runtime's workers
/// (`spawn_blocking`), with what it is told meanwhile (`rx`, kept as it
/// was). With no row to follow the claim is let go: `rx` is closed first, so
/// the task is seen closed and is forgotten at once. `Ok(None)`: the thread
/// was forgotten since it was claimed. `Err`: it may still be here, but its
/// row could not be read, or the read failed outright; with what it was told
/// is held meanwhile, for a follower started again to be told.
async fn load_follower_row<L>(threads: &Threads, thread: &ThreadId, rx: mpsc::UnboundedReceiver<Note>, load: L) -> Result<Option<(ThreadRow, mpsc::UnboundedReceiver<Note>)>, HeldOver>
where
    L: FnOnce() -> anyhow::Result<Option<ThreadRow>> + Send + 'static,
{
    match tokio::task::spawn_blocking(load).await {
        Ok(Ok(Some(row))) => return Ok(Some((row, rx))),
        Ok(Ok(None)) => {
            drop(rx);
            remove_closed_task(threads, thread);
            return Ok(None);
        }
        Ok(Err(err)) => tracing::warn!(%thread, error = %err, "could not read a thread's row"),
        Err(err) => tracing::warn!(%thread, error = %err, "the task reading a thread's row stopped"),
    }
    let mut held = HeldOver::default();
    held.left_unread(rx);
    remove_closed_task(threads, thread);
    Err(held)
}

/// Tell a thread's task something, starting the task if need be.
pub fn note(node: &Arc<Node>, thread: &ThreadId, note: Note) {
    noted(node, thread, note);
}

/// [`note`]: whether a task was told it ([`tell`]).
fn noted(node: &Arc<Node>, thread: &ThreadId, note: Note) -> bool {
    let claim = || claim_follower(&node.threads, thread, || node.store().thread_exists(thread));
    tell(&node.threads, thread, note, claim, |rx| start_follower(node, thread, rx))
}

/// [`note`]: `claim` claims the thread if it has no task and is here, and
/// `start` starts the task of one so claimed. That task is told before it is
/// started: it could fail before it was told otherwise, and one that fails
/// with nothing held is not counted ([`Threads::stranded_again`]). Returns
/// whether a task was told: none is where the thread is not here, or whether
/// it is could not be read.
fn tell(threads: &Threads, thread: &ThreadId, note: Note, claim: impl Fn() -> Option<mpsc::UnboundedReceiver<Note>>, start: impl FnOnce(mpsc::UnboundedReceiver<Note>)) -> bool {
    let mut note = note;
    // Twice at most: a task there as `claim` looked may end before it is told.
    // It reads nothing more, or is forgotten already, and one claimed for the
    // thread since does.
    for _ in 0..2 {
        let claimed = claim();
        let told = match threads.tasks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(thread) {
            Some(tx) => tx.send(note).map_err(|mpsc::error::SendError(unsent)| unsent),
            None => Err(note),
        };
        if let Some(rx) = claimed {
            start(rx);
            return true;
        }
        match told {
            Ok(()) => return true,
            Err(unsent) => note = unsent,
        }
    }
    false
}

/// Whether the thread holds a token for model requests now, as the store
/// has it (a row read earlier may say otherwise). One the store cannot say
/// is taken to be there: the message is then given as before.
fn has_token(node: &Node, thread: &ThreadId) -> bool {
    match aside(|| node.store().thread(thread)) {
        Ok(row) => row.is_some_and(|row| row.token.is_some()),
        Err(err) => {
            tracing::warn!(%thread, error = %format!("{err:#}"), "the thread's token could not be read");
            true
        }
    }
}

/// Whether what is held for the thread can go into `row`'s chat: the thread's
/// foreground runs there, as the store has it now, and the engine has that
/// chat. If not, it stays held, for the follower of the chat it runs in to
/// weigh against that chat's own turn.
///
/// - A handoff moves the thread (NH-3) before its follower is told
///   ([`Note::Rechat`]) and leaves the old chat draining: given there, a
///   message would go to an agent the conversation has left, and the engine
///   never cancels one sent for the first time.
/// - The chat it moves to is only a name until the handoff's own turn makes it
///   in the engine ([`Threads::note_created`]). The engine takes a message for
///   a chat it has not, and then drops it, with nothing left to run it on.
/// - A thread about to move has what runs in its chat ended first
///   ([`leaving`]): given there, a message would go with it, or begin a turn
///   behind it in the chat the conversation leaves.
///
/// False too for a thread that is gone. The caller holds the thread's lock on
/// `held`, always taken before the store's.
fn goes_into_its_chat(node: &Node, row: &ThreadRow) -> anyhow::Result<bool> {
    if node.threads.leaving(&row.thread) {
        tracing::debug!(thread = %row.thread, chat = %row.chat, "the thread's foreground is about to leave this chat: what is held waits for the one it moves to");
        return Ok(false);
    }
    let runs_here = aside(|| node.store().thread_id_of_chat(&row.chat))?.is_some_and(|thread| thread == row.thread);
    if !runs_here {
        tracing::debug!(thread = %row.thread, chat = %row.chat, "the thread's foreground left this chat: what is held waits for the one it runs in");
        return Ok(false);
    }
    let made = node.threads.engine_has(&row.chat);
    if !made {
        tracing::debug!(thread = %row.thread, chat = %row.chat, "the engine has not the thread's chat yet: what is held waits for it");
    }
    Ok(made)
}

/// A thread whose foreground is about to move to another chat ([`leaving`]),
/// until [`Moving::to`] has moved it. Dropped before that (what ran in the
/// chat it was to leave could not be ended, say), it runs on where it was, and
/// its follower is told of what is held, which goes there again.
pub(crate) struct Leaving<'a> {
    node: &'a Arc<Node>,
    thread: &'a ThreadId,
}

/// Keeps what is held for the thread out of the chat its foreground is about
/// to leave while what runs there is ended, which is awaited: the lock
/// [`moving`] takes may not be held over that, since a release may wait on
/// it. A release under way gives nothing more there ([`Releaser::stopping`])
/// and is waited for, so what it was giving is given before this returns; one
/// that begins later gives nothing ([`goes_into_its_chat`]), and a message
/// that comes is held ([`must_hold`]). Only the thread's own line moves it,
/// so never twice at once.
pub(crate) async fn leaving<'a>(node: &'a Arc<Node>, thread: &'a ThreadId) -> Leaving<'a> {
    Threads::flag(&node.threads.leaving, thread, true);
    let leaving = Leaving { node, thread };
    drop(node.threads.held.lock(thread).await);
    leaving
}

impl Drop for Leaving<'_> {
    fn drop(&mut self) {
        // Moved: [`Moving::to`] took it out, and its follower knows.
        if !self.node.threads.left(self.thread) {
            return;
        }
        tracing::info!(thread = %self.thread, "the thread's foreground did not leave its chat: what is held goes there again");
        if self.node.threads.held.may_hold(self.thread) {
            note(self.node, self.thread, Note::Held);
        }
    }
}

/// A thread whose foreground is moving to another chat (NH-3), the lock on
/// what is held for it taken ([`moving`]): nothing held goes into either chat
/// until it has moved ([`Moving::to`]), or this is let go.
pub(crate) struct Moving<'a> {
    node: &'a Arc<Node>,
    thread: &'a ThreadId,
    _held: HeldQueue<'a>,
}

/// Keeps what is held for the thread where it is while its foreground moves to
/// another chat. Taken before the turn of a chat left draining is stopped: a
/// message released between that stop and the move would run in the chat the
/// conversation has left. Waits for a release under way, so never while
/// anything else is awaited that a release may wait on.
pub(crate) async fn moving<'a>(node: &'a Arc<Node>, thread: &'a ThreadId) -> Moving<'a> {
    Moving { node, thread, _held: node.threads.held.lock(thread).await }
}

impl Moving<'_> {
    /// Moves the thread's foreground from the chat `from` to `chat`, its list
    /// read from `at` in that chat's journal
    /// ([`crate::store::Store::set_thread_chat_at`]), and tells its follower.
    /// What is held, or is found to be held from the chat it leaves, waits for
    /// the turn that moves it ([`give_kept`]), or for the hub's next one where
    /// that turn never starts: released before, it would begin a turn of its
    /// own ahead of the handoff's, which has yet to tell the agent what came
    /// before.
    pub(crate) fn to(self, from: &str, chat: &str, at: u64, drains: bool) -> anyhow::Result<()> {
        aside(|| self.node.store().set_thread_chat_at(self.thread, chat, at))?;
        Threads::flag(&self.node.threads.for_next_turn, self.thread, true);
        // Left ([`leaving`]): from here the store says where it runs.
        self.node.threads.left(self.thread);
        note(self.node, self.thread, Note::Rechat { from: from.to_owned(), to: chat.to_owned(), drains });
        Ok(())
    }
}

/// Whether a message given now would begin a turn without the hub's leave:
/// no turn runs and the thread has no token. The token is that leave (each
/// turn the hub starts brings one), so with none the node begins nothing,
/// even where a harness could run without it (one on its own account, or a
/// warm runtime): one that goes through the gateway would fail at once ("the
/// thread has no token for model requests"). A turn the hub holds after a
/// limit, which the record shows running, is one such case. The store is
/// read only when no turn runs.
fn would_begin_tokenless(node: &Node, row: &ThreadRow) -> bool {
    !node.engine.turn_running(&row.chat) && !has_token(node, &row.thread)
}

/// What becomes of a message of the member's or another thread's that would
/// begin a turn without the hub's leave ([`would_begin_tokenless`]).
#[derive(Debug, PartialEq, Eq)]
enum Tokenless {
    /// Its frame is answered not done: the hub carries it into the thread's
    /// next turn, durably and saying so (into the turn it runs again after
    /// a limit, or the thread's queue).
    HandBack,
    /// Kept for the next turn the hub starts ([`wait_for_next_turn`]).
    Keep,
}

/// A message behind others kept already is kept with them, so none passes
/// another; so is one with no frame left to answer (the hub could not carry
/// it). Any other is handed back.
fn tokenless_steer(kept_already: bool, answerable: bool) -> Tokenless {
    if kept_already || !answerable { Tokenless::Keep } else { Tokenless::HandBack }
}

/// What a message handed back for want of the hub's leave says.
const NO_LEAVE_TO_BEGIN: &str = "no turn is running and the thread has no token to begin one: the hub carries it into the thread's next turn";

/// What a message only for a turn says when that turn ended before it
/// was given.
const TURN_ENDED: &str = "the turn it was sent into ended before it could be given";

/// What is held for a thread with no turn running and no token waits for
/// the hub's next turn: the member's and other threads' durable messages
/// stay queued, and what only goes into a running turn (the hub's own, a
/// question for that turn: [`turn_only`]) missed its turn, as after a stop
/// ([`settle_after_stop`]). The caller holds the lock on `held`.
fn wait_for_next_turn(node: &Arc<Node>, row: &ThreadRow, queue: &mut VecDeque<MessageRow>) {
    NodeRelease { node, row }.wait_for_next_turn(queue);
}

/// Take out of a thread's held queue what only goes into a running turn
/// ([`turn_only`]), in the order it came, but for what `keep` says stays;
/// what is kept for the next turn stays, in its own order.
fn take_turn_only(thread: &ThreadId, queue: &mut VecDeque<MessageRow>, keep: impl Fn(&MessageRow) -> bool) -> Vec<MessageRow> {
    take_held(queue, |message| turn_only(thread, message) && !keep(message))
}

/// Take out of a thread's held queue what `takes` says, in the order it came.
fn take_held(queue: &mut VecDeque<MessageRow>, takes: impl Fn(&MessageRow) -> bool) -> Vec<MessageRow> {
    let mut taken = Vec::new();
    queue.retain(|message| {
        if takes(message) {
            taken.push(message.clone());
            false
        } else {
            true
        }
    });
    taken
}

/// What only goes into a running turn and is still held missed its turn:
/// each is dropped when only for it, else handed back to the hub
/// ([`missed`]), and its frame answered. Returns whether any was. A durable
/// message of the hub's own whose frame was answered already
/// ([`answered_already`]) cannot be handed back: it stays held, for a turn
/// that runs. The caller holds the lock on `held`.
fn miss_turn_only(node: &Arc<Node>, row: &ThreadRow, queue: &mut VecDeque<MessageRow>, why: &str) -> bool {
    NodeRelease { node, row }.miss_turn_only(queue, why)
}

/// Whether a message for a thread's turn has to wait: giving it now would
/// stop the action in progress, or the turn has an action in progress and
/// its harness reads only between steps, or a turn that was stopped is
/// still being cleared up. Held behind an action that never returns, the
/// hub's own nudge would wait for ever: the hub sees it held (`HeldFrame`),
/// and once it has waited through enough quiet checks with nothing new it
/// stops the turn (B79), which ends the hung action, drops the nudge and
/// keeps the member's messages queued ([`settle_after_stop`]).
///
/// The member's message that came in on a channel ([`member_on_channel`]:
/// a personal assistant's or channel thread's) is never held only because
/// an action is in progress: the harness takes it at its next step, or (an
/// agent that cannot) preempts for it as soon as no live call holds. Held so
/// behind background or abandoned calls, an abort texted three times waited
/// 14 minutes (2026-12-11) while the turn carried on. Until the agent says
/// it took it, a stop or cut of the turn holds it again for the next
/// ([`settle_after_stop`]).
fn must_hold(node: &Node, row: &ThreadRow, message: &MessageRow) -> bool {
    // A rewind holds the thread, or the hub has yet to settle one: given
    // now it would begin a turn mid-restore, or in the version set aside.
    crate::checkpoints::rewinding(&row.thread)
        || crate::checkpoints::rewind_pending(&row.thread)
        // Its foreground is about to leave the chat: it goes into the next.
        || node.threads.leaving(&row.thread)
        || node.threads.stopping(&row.thread)
        || node.engine.steer_would_stop(&row.chat)
        || (!member_on_channel(message) && node.threads.busy(&row.thread) && node.engine.reads_between_steps(&row.harness))
}

/// A message the member sent in on a channel: what they text a personal
/// assistant or a channel thread. Only the member's: someone outside who
/// writes in on the thread's line comes from the hub as the thread's own
/// (`MessageFrom::Thread` naming this thread, with its `via`), and never
/// skips the hold behind an action, nor does the hub's own, another
/// thread's, or anything written in the app.
pub fn member_on_channel(message: &MessageRow) -> bool {
    message.via.is_some() && matches!(serde_json::from_str::<MessageFrom>(&message.sender), Ok(MessageFrom::Member { .. }))
}

/// How [`give_steer`] gives a message into the thread's turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SteerGive {
    /// As [`crate::drive::give_steer_until`] does: a steer only for its turn
    /// ([`turn_only`]) goes only into a running one, any other begins a
    /// turn when none runs.
    Normal,
    /// Only into the running turn, never beginning one
    /// ([`crate::drive::give_steer_until`]): a durable message the hub sent again
    /// only for a running turn. Once that turn took it, the engine keeps it
    /// (`keepIfOrphaned`): a turn that dies before the agent confirms it
    /// sends it again as a turn of its own, the hub counting it delivered.
    OnlyIfRunning,
    /// The member's message from a channel, or a durable message held ahead
    /// of it, going past an action in progress: only into the running turn,
    /// and kept in the ledger with its message, so a turn that ends before
    /// the agent took it holds it again ([`settle_after_stop`],
    /// [`settle_after_turn_end`], [`hold_untaken`]). Only into the running
    /// turn, so the engine never begins a turn with it beside the node's
    /// copy, and never kept by the engine past the turn (no
    /// `keepIfOrphaned`), so it never runs twice.
    PastAction,
}

/// Give a message into the thread's turn, `how` says how. A steer given
/// while a turn runs goes into the ledger of steers the agent has yet to
/// take ([`Threads::unconfirmed_steers`]) first, with its message when it
/// goes [`SteerGive::PastAction`]. One the engine refused is taken out
/// again. The caller holds the lock on `held`, so the ledger keeps the order
/// the engine is given them in.
///
/// One that goes [`SteerGive::PastAction`] is kept in the store as untaken
/// too, before it is given ([`crate::store::Store::note_untaken`]): the
/// engine writes it to its transcript as it is given, so a restart of the
/// node before the agent took it would otherwise find it arrived and never
/// hold it again ([`crate::drive::put_back`]). Kept so until the agent takes
/// it ([`untaken_confirmed`]), or it is given again any other way (here) or
/// dropped. One the engine refused stays kept only while its caller holds
/// it still (behind the action: [`release_action_bypass`], or
/// [`steer_marked`] past the action); a caller that drops it or hands it
/// back to the hub forgets it ([`missed`], and a refusal in
/// [`crate::drive`]'s steer).
///
/// A steer only for the running turn the engine has not got to yet is
/// [`SteerTaken::Pending`]: never counted given, it stays in the ledger
/// (and kept as untaken, past an action) until the engine's verdict, which
/// its caller waits for or watches on ([`watch_steer`]).
async fn give_steer(node: &Arc<Node>, row: &ThreadRow, message: &MessageRow, how: SteerGive) -> anyhow::Result<SteerTaken> {
    give_steer_until(node, row, message, how, &mut node.staging_stops.from_now(&row.thread), true).await
}

/// [`give_steer`], the wait for the engine's verdict on a steer only for
/// the running turn ended when the thread is stopped (`stopped`), or not
/// waited for at all (`wait_taken` false: see
/// [`crate::drive::give_steer_until`]). A verdict waited for after is
/// settled with [`settle_given`].
async fn give_steer_until(node: &Arc<Node>, row: &ThreadRow, message: &MessageRow, how: SteerGive, stopped: &mut crate::staging::Stopped, wait_taken: bool) -> anyhow::Result<SteerTaken> {
    // Given again: a watch of an earlier give of it never settles this one.
    // One the node holds and gives itself now (a turn's end or a stop took
    // it from the ledger and held it again, past an action) is the node's:
    // the frame its earlier give left waiting on the engine's word is
    // answered done, as a held message's is, never left unanswered for the
    // hub to send it again.
    if node.threads.takes_over_frame(&row.thread, message) {
        tracing::info!(thread = %row.thread, message = %message.id, "a message held again by the node while the engine's word on it was awaited: its frame answered as held");
        answer_held(node, row, message, Ok(()));
    }
    let noted = message.steer && node.engine.turn_running(&row.chat);
    let untaken = noted && how == SteerGive::PastAction;
    if untaken && let Err(err) = aside(|| node.store().note_untaken(&row.thread, &message.id, &message.prompt)) {
        tracing::warn!(thread = %row.thread, message = %message.id, error = %err, "a message given past an action could not be kept as untaken: a restart before the agent takes it loses it");
    }
    if noted {
        let kept = (how == SteerGive::PastAction).then(|| message.clone());
        let mut all = node.threads.unconfirmed_steers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        all.entry(row.thread.clone()).or_default().push_back((message.id.clone(), kept));
    }
    let given = match how {
        SteerGive::Normal => crate::drive::give_steer_until(node, row, message, stopped, false, false, wait_taken).await,
        // Past an action, the node keeps it until the agent takes it
        // ([`hold_untaken`]): the engine never keeps it too.
        SteerGive::OnlyIfRunning => crate::drive::give_steer_until(node, row, message, stopped, true, false, wait_taken).await,
        SteerGive::PastAction => crate::drive::give_steer_until(node, row, message, stopped, true, true, wait_taken).await,
    };
    settle_given(node, &row.thread, message, how, noted, &given);
    given
}

/// What a give of a steer came to, settled in the ledger of steers the
/// agent has yet to take and the store's untaken steers ([`give_steer`]):
/// one the engine refused is out of the ledger; one taken, but past an
/// action, is untaken no longer. `noted`: it went in the ledger. A pending
/// one is left as it is until its verdict.
fn settle_given(node: &Node, thread: &ThreadId, message: &MessageRow, how: SteerGive, noted: bool, given: &anyhow::Result<SteerTaken>) {
    match given {
        Err(_) if noted => {
            node.threads.unnote_steer(thread, &message.id);
        }
        // Given again some other way (a message held again after the agent
        // never took it, now going into a turn of its own): untaken no
        // longer.
        Ok(SteerTaken::Taken) if how != SteerGive::PastAction || !noted => forget_untaken(node, thread, &message.id),
        _ => {}
    }
}

/// What becomes of a steer only for the running turn whose verdict the
/// engine had not given when its giver stopped waiting ([`watch_steer`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SteerWatch {
    /// Refused: held again ([`settle_verdict`]: one given past an action,
    /// or the hub's durable own whose frame was answered already,
    /// [`answered_already`]), else it missed its turn ([`missed`]: dropped,
    /// or handed back) and its frame is answered ([`answer_held`]).
    hold_again: bool,
    /// Taken: noted in the thread's list (`Note::Steered`), a message of the
    /// member's or another thread's.
    listed: bool,
    /// Given past an action ([`SteerGive::PastAction`]): kept as untaken
    /// until the agent takes it, not only until the engine does.
    past_action: bool,
}

/// What came of a steer whose verdict was watched for ([`watch_steer`]).
#[derive(Debug)]
enum Verdict {
    /// The engine took it into the running turn.
    Taken,
    /// The engine refused it, or dropped it once taken, with why; or never
    /// took it up in time.
    Refused(String),
    /// Its thread is gone: nothing is held for it again.
    ThreadGone,
}

/// How often a watched steer whose thread's row cannot be read says so
/// again ([`watch_steer`]): it is looked at every
/// [`crate::drive::RUN_WATCHED_EVERY`] all the same.
const UNREAD_SAID_EVERY: std::time::Duration = std::time::Duration::from_secs(30);

/// A watched steer's looks at a thread's row that could not be read
/// ([`watch_steer`]): how many, and when that was last said.
#[derive(Debug, Default)]
struct UnreadRow {
    looks: u32,
    said: Option<tokio::time::Instant>,
}

/// What a look at a row that could not be read comes to ([`UnreadRow::look`]).
#[derive(Debug, PartialEq, Eq)]
enum UnreadLook {
    /// Past the watch's deadline: given up on, as an undecided engine is,
    /// never looked at until the node stops.
    GiveUp,
    /// Looked at again, and said: the first time, or
    /// [`UNREAD_SAID_EVERY`] since it last was.
    Say,
    /// Looked at again, quietly.
    Quiet,
}

impl UnreadRow {
    /// One more look at `now`, the watch given up on at `by`.
    fn look(&mut self, now: tokio::time::Instant, by: tokio::time::Instant) -> UnreadLook {
        self.looks += 1;
        if now >= by {
            UnreadLook::GiveUp
        } else if self.said.is_none_or(|said| now.duration_since(said) >= UNREAD_SAID_EVERY) {
            self.said = Some(now);
            UnreadLook::Say
        } else {
            UnreadLook::Quiet
        }
    }
}

/// The engine's verdict on a steer only for the running turn, queued as
/// `command` and still pending ([`SteerTaken::Pending`]), is watched for
/// until it comes, mirroring [`crate::drive::watch_run`]: taken, its frame
/// (if one waits: [`Threads::defer`]) is answered done; refused, or
/// dropped once taken, it is settled as `watch` says ([`settle_verdict`]).
/// Every [`crate::drive::RUN_WATCHED_EVERY`], for at most
/// [`crate::drive::RUN_WATCHED_FOR`], then given up on as refused. A thread
/// that is gone settles it as [`Verdict::ThreadGone`]; one whose row cannot
/// be read is looked at again until the same deadline, then refused
/// ([`UnreadRow`]: said at most every [`UNREAD_SAID_EVERY`]). A node that
/// stops first leaves its frame unanswered: the hub sends it again
/// (`only_running`) to the node that comes back. Only ids are kept between looks. The caller has begun the
/// watch ([`Threads::begin_steer_watch`]), and deferred the frame, first.
fn watch_steer(node: &Arc<Node>, thread: &ThreadId, chat: &str, message: &MessageRow, command: &str, watch: SteerWatch) {
    let weak = Arc::downgrade(node);
    let (thread, chat, message, command) = (thread.clone(), chat.to_owned(), message.clone(), command.to_owned());
    tokio::spawn(async move {
        let by = tokio::time::Instant::now() + crate::drive::RUN_WATCHED_FOR;
        let closing = |node: &Node| node.closing.load(std::sync::atomic::Ordering::Acquire);
        let mut unread = UnreadRow::default();
        loop {
            let Some(node) = weak.upgrade() else { return };
            if closing(&node) {
                return;
            }
            // Given again since, or settled by its giver: not this watch's.
            if !node.threads.watching_steer(&thread, &message.id, &command) {
                return;
            }
            let verdict = match aside(|| node.store().thread(&thread)) {
                Ok(None) => Some(Verdict::ThreadGone),
                Err(err) => match unread.look(tokio::time::Instant::now(), by) {
                    UnreadLook::GiveUp => {
                        tracing::warn!(%thread, message = %message.id, %command, error = %err, looks = unread.looks, "the thread of a watched steer could still not be read: it missed its turn");
                        Some(Verdict::Refused("its thread could not be read while the engine's word was awaited".into()))
                    }
                    UnreadLook::Say => {
                        tracing::warn!(%thread, message = %message.id, %command, error = %err, looks = unread.looks, "the thread of a watched steer could not be read: looked at again");
                        None
                    }
                    UnreadLook::Quiet => None,
                },
                Ok(Some(_)) if tokio::time::Instant::now() >= by => {
                    tracing::warn!(%thread, message = %message.id, %command, "the engine has still not taken up a steer only for the running turn: it missed its turn");
                    Some(Verdict::Refused("the engine never took it into the running turn".into()))
                }
                Ok(Some(_)) => match node.engine.command_outcome(&chat, &command) {
                    Ok(Some(engine::RunTaken::Refused(why) | engine::RunTaken::Dropped(why))) => Some(Verdict::Refused(why)),
                    Ok(Some(engine::RunTaken::Taken)) => Some(Verdict::Taken),
                    Ok(Some(engine::RunTaken::Pending) | None) => None,
                    // Unread, it is taken as given, as a run's wait takes it
                    // ([`crate::engine::Engine::run_taken_until`]).
                    Err(err) => {
                        tracing::warn!(%thread, message = %message.id, %command, error = %err, "what the engine made of a steer could not be read: taken as given");
                        Some(Verdict::Taken)
                    }
                },
            };
            if let Some(verdict) = verdict {
                // A node stopping since the look above (a read failing for
                // it, say) answers nothing: the hub sends it again.
                if closing(&node) {
                    return;
                }
                if let Some(result) = settle_verdict(&node, &thread, &message, &command, watch, verdict).await {
                    answer_held_in(&node, &thread, &message, result);
                }
                return;
            }
            // The node is not held between looks.
            drop(node);
            tokio::time::sleep(crate::drive::RUN_WATCHED_EVERY).await;
        }
    });
}

/// The engine's verdict on a steer whose watch is `command`'s
/// ([`watch_steer`]), settled once, under the thread's lock on `held`: a
/// frame of it sent again ([`steer_marked`]) finds it watched still, or
/// its frame answered, never neither. `None`: settled already or given
/// again since, or its frame answered here ([`answer_held`]); else what a
/// frame would have been answered with, none waiting.
///
/// - Taken: out of the store's untaken steers unless given past an
///   action, and noted in the thread's list when `watch.listed`.
/// - Refused: out of the ledger, then held again at the front of what is
///   held ([`SteerWatch::hold_again`]: waiting behind the action, as one
///   refused there does, [`held_note`]), or it missed its turn
///   ([`missed`]: dropped, or handed back). One given past an action that
///   a turn's end or a stop already took from the ledger and holds again
///   ([`settle_after_turn_end`], [`settle_after_stop`], [`hold_untaken`])
///   is the node's from there: never handed back too, its frame answered
///   done.
///
///   Held either way, one sent only for a running turn
///   ([`Threads::only_running`]) keeps its frame waiting: it is answered
///   once the message is given, or has missed its turn.
/// - Thread gone: out of the ledger, never held again; it missed its turn.
async fn settle_verdict(node: &Arc<Node>, thread: &ThreadId, message: &MessageRow, command: &str, watch: SteerWatch, verdict: Verdict) -> Option<anyhow::Result<()>> {
    let mut queue = node.threads.held.lock(thread).await;
    // Refused, dropped or gone: told its lazy harness's note, it owes
    // nothing (Hill-Climb Wave 14B).
    if !matches!(verdict, Verdict::Taken) {
        crate::drive::steer_missed_lazy_note(&node.shared, thread, command);
    }
    let settled = node.threads.settle_watched(thread, &mut queue, message, command, watch, verdict);
    let how = if watch.past_action { SteerGive::PastAction } else { SteerGive::OnlyIfRunning };
    let still_held = matches!(settled, Settled::HeldAgain { .. } | Settled::NodeHolds);
    if still_held && node.threads.only_running(thread, message) {
        if matches!(settled, Settled::HeldAgain { said: true }) {
            say_held(node, thread, &queue);
        }
        drop(queue);
        note(node, thread, Note::Held);
        return None;
    }
    let (result, then) = match settled {
        Settled::NotMine => return None,
        Settled::Taken => {
            settle_given(node, thread, message, how, true, &Ok(SteerTaken::Taken));
            (Ok(()), watch.listed.then(|| Note::Steered { message: message.id.clone() }))
        }
        Settled::HeldAgain { said } => {
            if said {
                say_held(node, thread, &queue);
            }
            (Ok(()), Some(Note::Held))
        }
        Settled::NodeHolds => (Ok(()), watch.listed.then(|| Note::Steered { message: message.id.clone() })),
        Settled::Missed(why) => (missed_in(node, thread, message, &why), None),
    };
    let unanswered = if node.threads.has_deferred(thread, &message.id) {
        answer_held_in(node, thread, message, result);
        None
    } else {
        Some(result)
    };
    drop(queue);
    if let Some(then) = then {
        note(node, thread, then);
    }
    unanswered
}

/// What a watched steer's verdict comes to ([`Threads::settle_watched`]).
#[derive(Debug, PartialEq, Eq)]
enum Settled {
    /// Settled already, or given again since: not this watch's.
    NotMine,
    /// Taken by the running turn.
    Taken,
    /// Refused, and held again at the front of what is held; `said`: it was
    /// put back (not held there already), so the hub is told.
    HeldAgain { said: bool },
    /// Refused, given past an action, and already held again by the node
    /// (a turn's end or a stop took it from the ledger): the node's from
    /// there, never handed back too.
    NodeHolds,
    /// It missed its turn, with why: dropped, or handed back ([`missed`]).
    Missed(String),
}

impl Threads {
    /// [`settle_verdict`]'s decision, on the watch registry, the ledger and
    /// the thread's held messages (`queue`, its lock held) alone: the watch
    /// of `message` by `command` ends, then the verdict is settled once.
    fn settle_watched(&self, thread: &ThreadId, queue: &mut VecDeque<MessageRow>, message: &MessageRow, command: &str, watch: SteerWatch, verdict: Verdict) -> Settled {
        if !self.end_steer_watch(thread, &message.id, command) {
            return Settled::NotMine;
        }
        match verdict {
            Verdict::Taken => Settled::Taken,
            Verdict::Refused(why) => {
                let was_unconfirmed = self.unnote_steer(thread, &message.id);
                if watch.hold_again {
                    Settled::HeldAgain { said: hold_again(thread, queue, vec![message.clone()], &why) }
                } else if watch.past_action && !was_unconfirmed && queue.iter().any(|held| held.id == message.id) {
                    tracing::info!(%thread, message = %message.id, %why, "a message given past an action the engine refused, held again by the node already: it goes from there");
                    Settled::NodeHolds
                } else {
                    Settled::Missed(why)
                }
            }
            // Never held again for a thread that is gone.
            Verdict::ThreadGone => {
                self.unnote_steer(thread, &message.id);
                Settled::Missed("the thread is gone".into())
            }
        }
    }

    /// A give of `message` takes it over from a watch of an earlier give
    /// ([`Threads::forget_steer_watch`]): whether the frame that give left
    /// waiting on the engine's word is the new give's to answer, done, now.
    /// Only for one the node holds and gives itself (not only for a running
    /// turn: such a one is never held again from the ledger), whose frame
    /// still waits.
    fn takes_over_frame(&self, thread: &ThreadId, message: &MessageRow) -> bool {
        self.forget_steer_watch(thread, &message.id) && !turn_only(thread, message) && self.has_deferred(thread, &message.id)
    }
}

/// A steer kept in the store as untaken ([`give_steer`]) is untaken no
/// longer.
fn forget_untaken(node: &Node, thread: &ThreadId, id: &str) {
    forget_untaken_in(node.store(), thread, id);
}

/// [`forget_untaken`], in `store`.
fn forget_untaken_in(store: &crate::store::Store, thread: &ThreadId, id: &str) {
    if let Err(err) = aside(|| store.forget_untaken(thread, id)) {
        tracing::warn!(thread = %thread, message = %id, error = %err, "a message given past an action could not be noted taken: a restart holds it again");
    }
}

/// The agent said it took a steer given its running turn
/// (`AgentEvent::Steered`): the one its word names (`message_id`), else
/// (an older engine's word, naming none) the oldest. Out of the ledger, and,
/// given past an action, out of the store's untaken steers ([`give_steer`]).
/// Told its lazy harness's note, that note is noted now (Hill-Climb Wave
/// 14B, [`crate::drive::steer_confirmed_lazy_note`]) — by the name itself
/// when the word gives one, so a steer told the note but not yet in the
/// ledger (between the give and its ledger entry) is noted all the same.
fn untaken_confirmed(node: &Node, thread: &ThreadId, message_id: Option<&str>) {
    untaken_confirmed_in(&node.threads, &node.shared, thread, message_id);
}

/// [`untaken_confirmed`], on the node's ledgers (`threads`) and what it
/// shares (`shared`: its store, its steers told the lazy note).
fn untaken_confirmed_in(threads: &Threads, shared: &crate::node::Shared, thread: &ThreadId, message_id: Option<&str>) {
    let confirmed = threads.steer_confirmed(thread, message_id);
    if let Some((id, true)) = &confirmed {
        forget_untaken_in(&shared.store, thread, id);
    }
    let Some(id) = message_id.or(confirmed.as_ref().map(|(id, _)| id.as_str())) else { return };
    aside(|| crate::drive::steer_confirmed_lazy_note(shared, thread, id));
}

/// The steers given the thread's turn that the agent never said it took
/// ([`Threads::take_unconfirmed_steers`]): the turn is over, and so are
/// the steers told its lazy harness's note into it, owing nothing
/// (Hill-Climb Wave 14B, [`crate::drive::forget_told_steers`]).
fn take_unconfirmed(node: &Node, thread: &ThreadId) -> Unconfirmed {
    crate::drive::forget_told_steers(&node.shared, thread);
    node.threads.take_unconfirmed_steers(thread)
}

/// What a held message tells the thread's task: the member's message from a
/// channel may go past the action in progress ([`Note::ChannelBypass`]),
/// unless the engine has just refused it there (an update of the harness
/// pending refuses every steer into the running turn): it then waits behind
/// the action as any held message does, never tried again on every pass.
fn held_note(on_channel: bool, refused_past_action: bool) -> Note {
    if on_channel && !refused_past_action { Note::ChannelBypass } else { Note::Held }
}

/// What a release past the action in progress came to
/// ([`release_action_bypass`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bypassed {
    /// It was tried: whether anything is still held.
    Held(bool),
    /// What is still held was not tried, nothing of it refused: it cannot go
    /// into this chat now ([`goes_into_its_chat`]), that could not be read, or
    /// the release was to stop first ([`Releaser::stopping`]).
    NotTried,
}

/// What the thread's task holds after a release past the action in progress
/// ([`release_action_bypass`]): whether anything is still held, and whether
/// to try going past the action again (never once tried: what was refused
/// waits behind the action, and a later message from a channel arms it anew;
/// not tried at all, it still is to be, by the follower of a new chat too).
fn after_action_bypass(result: &anyhow::Result<Bypassed>) -> (bool, bool) {
    match result {
        Ok(Bypassed::Held(still)) => (*still, false),
        Ok(Bypassed::NotTried) => (true, true),
        Err(_) => (true, false),
    }
}

/// The messages kept in the ledger of a turn that is over that the agent
/// never took ([`SteerGive::PastAction`]), in the order they were given.
fn untaken(steers: Unconfirmed) -> Vec<MessageRow> {
    steers.into_iter().filter_map(|(_, message)| message).collect()
}

/// Put `untaken` back at the front of what is held for the thread, in their
/// order, ahead of what was held since; one held already is left where it
/// is. Returns whether any was put back. The caller holds the thread's lock
/// on `held`, `queue` its messages.
fn hold_again(thread: &ThreadId, queue: &mut VecDeque<MessageRow>, untaken: Vec<MessageRow>, why: &str) -> bool {
    if untaken.is_empty() {
        return false;
    }
    let mut put = false;
    for message in untaken.into_iter().rev() {
        if !queue.iter().any(|known| known.id == message.id) {
            tracing::info!(thread = %thread, message = %message.id, %why, "a message given past an action that the agent never took: held again");
            queue.push_front(message);
            put = true;
        }
    }
    put
}

/// The thread's turn is over, its engine idle (its process gone, or idle a
/// while: [`UNCONFIRMED_IDLE_GRACE`]), and a message given past an action is
/// still in the ledger: the agent never took it, and the engine gives a
/// message given only into the running turn nowhere else (refused after the
/// node stopped waiting for its answer, or dropped as the run exited). It
/// is held again, to go as held messages go once the turn is over: into a
/// turn of its own, or kept for the hub's next one with no token. Returns
/// whether anything is held now.
async fn hold_untaken(node: &Arc<Node>, row: &ThreadRow) -> bool {
    let mut queue = node.threads.held.lock(&row.thread).await;
    let untaken = untaken(take_unconfirmed(node, &row.thread));
    if hold_again(&row.thread, &mut queue, untaken, "the turn is over and its engine idle") {
        // One sent only for the turn that is over, its frame waiting on the
        // engine's word still: handed back.
        miss_turn_only(node, row, &mut queue, TURN_ENDED);
        say_held(node, &row.thread, &queue);
    }
    !queue.is_empty()
}

/// Whether a frame of the thread's transcript only adds steers the node
/// gave it ([`steer_only_frame`]): nothing the agent did, so no progress of
/// its turn's. The message rows are the node's own notes.
fn is_steer_only_transcript(node: &Node, thread: &ThreadId, frame: &Value, usage_before: Option<&Value>) -> bool {
    steer_only_frame(frame, usage_before, |id| aside(|| node.store().message(thread, id)).is_ok_and(|message| message.is_some_and(|message| message.steer)))
}

/// Whether a transcript frame (`WATCH_TRANSCRIPT`'s delta) only adds steers
/// (`is_steer`, by their message's id): no reset, nothing removed, no text
/// appended or part patched, the context figure as it was (`usage_before`:
/// every frame carries it), and one entry or more upserted, each the user's
/// and a steer. A steer the node gives past an action is written to the
/// transcript as it is given: counted as progress, each would restart the
/// quiet count B79 stops a hung action on.
fn steer_only_frame(frame: &Value, usage_before: Option<&Value>, is_steer: impl Fn(&str) -> bool) -> bool {
    let empty = |field: &str| frame.get(field).is_none_or(|value| value.as_array().is_some_and(Vec::is_empty));
    let usage = frame.get("contextUsage").filter(|usage| !usage.is_null());
    let Some(upserts) = frame.get("upsert").and_then(Value::as_array).filter(|upserts| !upserts.is_empty()) else {
        return false;
    };
    frame.get("reset").is_none()
        && empty("remove")
        && empty("append")
        && empty("parts")
        && usage == usage_before.filter(|usage| !usage.is_null())
        && upserts.iter().all(|upsert| {
            let entry = upsert.get("entry");
            entry.and_then(|entry| entry.get("role")).and_then(Value::as_str) == Some("user")
                && entry.and_then(|entry| entry.get("id")).and_then(Value::as_str).is_some_and(&is_steer)
        })
}

/// Say what is held for a thread: `queue`, and what it handed back that the
/// hub has not said it took ([`hand_back`]), which is said every time, so a
/// frame lost on the way is said again.
fn say_held(node: &Node, thread: &ThreadId, queue: &VecDeque<MessageRow>) {
    say_held_on(&node.link, &node.threads, thread, queue);
}

/// [`say_held`], on the node's link and threads alone.
fn say_held_on(link: &crate::link::Link, threads: &Threads, thread: &ThreadId, queue: &VecDeque<MessageRow>) {
    link.held(held_frame(thread, queue, &threads.returned_of(thread), now_ms()));
}

/// [`say_held`]'s frame: every message held or handed back, by id, and
/// what is handed back with its words.
fn held_frame(thread: &ThreadId, queue: &VecDeque<MessageRow>, returned: &[MessageRow], at: pill_proto::Millis) -> HeldFrame {
    let mut messages: Vec<String> = queue.iter().map(|message| message.id.clone()).collect();
    for message in returned {
        if !messages.contains(&message.id) {
            messages.push(message.id.clone());
        }
    }
    let returned = returned.iter().map(|message| ReturnedMessage { id: message.id.clone(), text: message.text.clone() }).collect();
    HeldFrame { thread: thread.clone(), messages, at, returned }
}

/// Whether a message can be handed back by its words alone: one sent as the
/// system's ([`MessageFrom::System`]: an ask's answer, a wake, a routine's
/// run), with no line it came in on and no files, which the hub would not
/// have again from what the node says. Never someone outside's on the
/// thread's line ([`MessageFrom::Thread`]), nor what the thread sent itself
/// (also [`MessageFrom::System`], told apart by its summary, [`SELF_SENT`]):
/// a hub that no longer remembers sending it would tell it as the system's
/// own, without its line (Review 2 P1-A). Such a message waits for the hub's
/// next turn, as before.
fn returnable(message: &MessageRow) -> bool {
    message.via.is_none()
        && matches!(serde_json::from_str::<MessageFrom>(&message.sender), Ok(MessageFrom::System { summary }) if summary.as_deref() != Some(SELF_SENT))
        && message.attachments.is_empty()
        && (message.files.trim().is_empty() || serde_json::from_str::<Vec<Value>>(&message.files).is_ok_and(|files| files.is_empty()))
}

/// N1: durable messages of the hub's own given before
/// ([`answered_already`]), which no turn runs to take: handed back to a hub
/// that takes them ([`pill_proto::wire::HELD_RETURN_FEATURE`]). Only the
/// record says when the thread may run, so the node never begins a turn
/// with one; held for the hub's next turn, with the thread left at rest,
/// one would wait for ever. The hub queues it in the thread and says it
/// took it ([`returned_taken`]); until then it is said in every held frame
/// and never given here, so it goes once. Returns those not handed back (a
/// hub that does not take them, one with files): they wait for the hub's
/// next turn, as before. Each is noted arrived only once the hub took it,
/// so a node that stops first puts it back, and hands it back again
/// ([`hold_for_next_turn_by_id`]).
fn hand_back(node: &Node, thread: &ThreadId, messages: Vec<MessageRow>) -> Vec<MessageRow> {
    hand_back_on(&node.threads, &node.link, thread, messages)
}

/// [`hand_back`], on the node's threads and link alone, in order. A hub
/// that says it takes nothing back (a welcome without the feature) between
/// the look and the keep has it drained already, or it is taken back out
/// here and waits for the hub's next turn: never left where nothing gives it.
fn hand_back_on(threads: &Threads, link: &crate::link::Link, thread: &ThreadId, messages: Vec<MessageRow>) -> Vec<MessageRow> {
    if messages.is_empty() || !link.hub_takes_returns() {
        return messages;
    }
    let mut keep = Vec::new();
    for message in messages {
        if !returnable(&message) {
            keep.push(message);
            continue;
        }
        let id = message.id.clone();
        keep_returned(threads, thread, message.clone());
        if !link.hub_takes_returns() && unkeep_returned(threads, thread, &id) {
            keep.push(message);
            continue;
        }
        tracing::info!(%thread, message = %id, "a message of the hub's own given before, with no turn to take it: handed back to the hub");
    }
    keep
}

/// [`hold_for_next_turn_by_id`]'s hand-back of the hub's durable own whose
/// frame was answered already (one never answered is handed back on it
/// instead, [`crate::drive::put_back`]): to a hub that takes it, or before
/// any hub said whether it does, until one says ([`hub_takes_returns`]).
/// Returns the message when it is not handed back: it is held for the
/// hub's next turn, as before. One a hub that says no drains before or after
/// the keep is held once, by whichever took it out.
fn hand_back_cut(threads: &Threads, link: &crate::link::Link, thread: &ThreadId, message: MessageRow) -> Option<MessageRow> {
    let open = || link.hub_takes_returns() || link.hub_returns_unsaid();
    if !(keeps_answered(thread, &message, threads.has_deferred(thread, &message.id)) && returnable(&message) && open()) {
        return Some(message);
    }
    keep_returned(threads, thread, message.clone());
    if open() || !unkeep_returned(threads, thread, &message.id) {
        return None;
    }
    Some(message)
}

/// Keep `message` among what the thread handed back ([`Threads::returned`]),
/// once.
fn keep_returned(threads: &Threads, thread: &ThreadId, message: MessageRow) {
    let mut all = threads.returned.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let returned = all.entry(thread.clone()).or_default();
    if !returned.iter().any(|known| known.id == message.id) {
        returned.push(message);
    }
}

/// Take `message` out of what the thread handed back, if it is there.
fn unkeep_returned(threads: &Threads, thread: &ThreadId, message: &str) -> bool {
    let mut all = threads.returned.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(returned) = all.get_mut(thread) else { return false };
    let before = returned.len();
    returned.retain(|known| known.id != message);
    let taken = returned.len() != before;
    if returned.is_empty() {
        all.remove(thread);
    }
    taken
}

/// Take out of what `taken.thread` handed back what the hub says it took,
/// in order. One not handed back (an answer to an earlier frame) is none.
fn take_returned(threads: &Threads, taken: &HeldReturned) -> Vec<MessageRow> {
    let mut all = threads.returned.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(returned) = all.get_mut(&taken.thread) else { return Vec::new() };
    let (gone, left): (Vec<MessageRow>, Vec<MessageRow>) = std::mem::take(returned).into_iter().partition(|message| taken.messages.contains(&message.id));
    *returned = left;
    if returned.is_empty() {
        all.remove(&taken.thread);
    }
    gone
}

/// Note in the store that the hub took `gone` back: arrived, and untaken no
/// longer, so a restart never puts them back.
fn note_returned_taken(store: &crate::store::Store, thread: &ThreadId, gone: &[MessageRow]) {
    for message in gone {
        if let Err(err) = store.message_arrived(thread, &message.id) {
            tracing::warn!(%thread, message = %message.id, error = %err, "a message the hub took back could not be noted: a restart hands it back again");
        }
        if let Err(err) = store.forget_untaken(thread, &message.id) {
            tracing::warn!(%thread, message = %message.id, error = %err, "a message the hub took back could not be noted untaken no longer");
        }
    }
}

/// The hub took messages the thread handed back ([`hand_back`]): held no
/// longer at once, then noted arrived in the store, off the link's reader
/// that calls this, so a restart never puts them back; and what is held is
/// said again without them.
pub fn returned_taken(node: &Arc<Node>, taken: HeldReturned) {
    let gone = take_returned(&node.threads, &taken);
    if gone.is_empty() {
        return;
    }
    for message in &gone {
        tracing::info!(thread = %taken.thread, message = %message.id, "the hub took a message handed back to it");
    }
    let node = node.clone();
    let thread = taken.thread;
    tokio::spawn(async move {
        let (store_node, store_thread) = (node.clone(), thread.clone());
        if let Err(err) = tokio::task::spawn_blocking(move || note_returned_taken(store_node.store(), &store_thread, &gone)).await {
            tracing::warn!(%thread, error = %err, "messages the hub took back could not be noted: a restart hands them back again");
        }
        let held = node.threads.held.lock(&thread).await;
        say_held(&node, &thread, &held);
    });
}

/// How often what a thread handed back, not yet taken, is said again
/// ([`resay_returned`]): a hub that could not take it for a passing reason
/// is asked again without waiting for a reconnect.
const RETURNED_SAID_AGAIN: Duration = Duration::from_secs(30);

/// Say again what the thread holds and handed back, when it handed back
/// anything the hub has not taken yet.
async fn resay_returned(node: &Arc<Node>, thread: &ThreadId) {
    if node.threads.returned_of(thread).is_empty() {
        return;
    }
    let held = node.threads.held.lock(thread).await;
    say_held(node, thread, &held);
}

/// Say again what is held for a thread, some of it let go with no word said
/// by the way: as the node starts ([`crate::drive::put_back`]), when the hub
/// still shows what the node held as it went down.
pub async fn say_held_again(node: &Arc<Node>, thread: &ThreadId) {
    let held = node.threads.held.lock(thread).await;
    say_held(node, thread, &held);
}

/// What the hub's welcome said of taking back what the node held
/// ([`pill_proto::wire::HELD_RETURN_FEATURE`]). A hub that does not takes
/// nothing handed back to an earlier one, or put back as the node started
/// ([`hold_for_next_turn_by_id`]): it waits for the hub's next turn again,
/// ahead of what is held, as before ([`give_kept`]).
pub fn hub_takes_returns(node: &Arc<Node>, takes: bool) {
    node.link.set_hub_takes_returns(takes);
    if takes {
        return;
    }
    for (thread, messages) in drain_returned(&node.threads) {
        let node = node.clone();
        tokio::spawn(async move {
            ensure(&node, &thread);
            hold_again_ahead(&node.threads, &node.link, &thread, messages).await;
            note(&node, &thread, Note::Held);
        });
    }
}

/// Everything every thread handed back, taken out.
fn drain_returned(threads: &Threads) -> HashMap<ThreadId, Vec<MessageRow>> {
    std::mem::take(&mut *threads.returned.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
}

/// What a thread handed back, held again for the hub's next turn ahead of
/// what is held, in its own order, as [`release_held`] keeps such messages.
async fn hold_again_ahead(threads: &Threads, link: &crate::link::Link, thread: &ThreadId, messages: Vec<MessageRow>) {
    let mut held = threads.held.lock(thread).await;
    for message in messages.into_iter().rev() {
        tracing::info!(%thread, message = %message.id, "the hub takes nothing back: a message handed back waits for its next turn");
        if !held.iter().any(|known| known.id == message.id) {
            held.push_front(message);
        }
    }
    say_held_on(link, threads, thread, &held);
    drop(held);
    Threads::flag(&threads.for_next_turn, thread, true);
}

/// How a message for a thread's turn went.
#[derive(Debug, PartialEq, Eq)]
pub enum Steered {
    /// Given, held, or dropped: its frame is answered now.
    Done,
    /// The hub's own, or one sent only for a running turn, held for the turn
    /// that runs: its frame is answered once it is given or has missed its
    /// turn.
    Deferred,
    /// Its frame, sent again, was answered meanwhile: the message held for
    /// it was given, or missed its turn, while this one waited for the lock
    /// on what is held. Nothing more is done, nor answered again.
    Answered,
}

/// A durable message of the hub's own held with no frame left to answer:
/// its frame was answered already (held again for the next turn after a
/// cut, [`hold_for_next_turn`]), so the hub counts it given and never
/// carries it. Handed back, it would be lost: it is kept held instead, and
/// goes into a turn that runs, as a durable message of the member's does.
fn answered_already(node: &Node, thread: &ThreadId, message: &MessageRow) -> bool {
    keeps_answered(thread, message, node.threads.has_deferred(thread, &message.id))
}

/// [`answered_already`], with whether a frame waits for it (`deferred`).
fn keeps_answered(thread: &ThreadId, message: &MessageRow, deferred: bool) -> bool {
    from_the_hub(thread, message) && !is_ephemeral(thread, message) && !deferred
}

/// A message that only goes into a running turn ([`turn_only`]) and cannot
/// reach one: noted as arrived, so a restart never puts it back. Dropped
/// when it was only for that turn (a nudge, another thread's question: the
/// record gives that back unanswered as the turn ends); else, the hub's
/// durable own, handed back (`Err`), for the hub to carry into the thread's
/// next turn.
fn missed(node: &Node, row: &ThreadRow, message: &MessageRow, why: &str) -> anyhow::Result<()> {
    missed_in(node, &row.thread, message, why)
}

/// [`missed`], by the thread's id alone.
fn missed_in(node: &Node, thread: &ThreadId, message: &MessageRow, why: &str) -> anyhow::Result<()> {
    // Handed back on the frame that waits for it: that answer is kept with
    // the rest, or a node that stops between the two would answer it done
    // at its next start ([`crate::drive::put_back`]).
    let frame = node.threads.deferred_of(thread, &message.id).filter(|_| !is_ephemeral(thread, message));
    let noted = aside(|| match frame {
        Some(frame) => node.store().hand_back_steer(thread, &message.id, &frame, why),
        None => node.store().message_arrived(thread, &message.id),
    });
    if let Err(err) = noted {
        tracing::warn!(thread = %thread, message = %message.id, error = %err, "a message that missed its turn could not be noted");
    }
    // Dropped or handed back, never held here again: nor after a restart
    // ([`give_steer`] kept it as untaken when it went past an action).
    forget_untaken(node, thread, &message.id);
    if is_ephemeral(thread, message) {
        tracing::info!(thread = %thread, message = %message.id, %why, "a message only for a turn that is not running: dropped");
        Ok(())
    } else if from_the_hub(thread, message) {
        tracing::info!(thread = %thread, message = %message.id, %why, "the hub's own message for a turn that is not running: handed back to the hub");
        Err(anyhow::anyhow!("{why}"))
    } else {
        tracing::info!(thread = %thread, message = %message.id, %why, "a durable message sent again only for a running turn, and none runs: handed back to the hub");
        Err(anyhow::anyhow!("{why}"))
    }
}

/// Answers the frame a held message came in, if one waits, now that it was
/// given or missed its turn.
fn answer_held(node: &Arc<Node>, row: &ThreadRow, message: &MessageRow, result: anyhow::Result<()>) {
    answer_held_in(node, &row.thread, message, result);
}

/// [`answer_held`], by the thread's id alone.
fn answer_held_in(node: &Arc<Node>, thread: &ThreadId, message: &MessageRow, result: anyhow::Result<()>) {
    answer_frame(node, thread, message, node.threads.take_deferred(thread, &message.id), result);
}

/// [`answer_held_in`], its frame (if one waited) taken out already.
fn answer_frame(node: &Arc<Node>, thread: &ThreadId, message: &MessageRow, frame: Option<String>, result: anyhow::Result<()>) {
    match frame {
        Some(frame) => crate::drive::finish(node, frame, result),
        None => {
            if let Err(err) = result {
                tracing::warn!(thread = %thread, message = %message.id, error = %format!("{err:#}"), "a held message missed its turn, and no frame waits to hand it back");
            }
        }
    }
}

/// Give a message into a thread's turn, or hold it until it can go.
/// `frame`: the frame it came in, answered later when it is held and only
/// for a running turn, the hub's own or as `only_running_frame` says
/// ([`Steered::Deferred`]). A message of the member's or another
/// thread's that would begin a turn without the hub's leave (no turn runs,
/// no token) is handed back instead: `Err`, for the hub to carry into the
/// thread's next turn ([`tokenless_steer`]).
///
/// `only_running_frame`: the frame said `only_running` (a durable message
/// the hub sends again after the node was away, under the frame id it
/// first went out with). It never begins a turn, even with a token left
/// over: with none running it is handed back (`Err`), never kept here, so
/// the hub folds it into the thread's next message. With one running it is
/// given into it, or held for it as any message is while an action or an
/// earlier message waits, its frame unanswered: it then goes into that turn
/// alone ([`Threads::only_running`]), handed back should the turn end, be
/// stopped or be cut first. A frame the node did already never reaches here:
/// its note answers it.
pub async fn steer(node: &Arc<Node>, row: &ThreadRow, message: MessageRow, frame: Option<&str>, only_running_frame: bool) -> anyhow::Result<Steered> {
    // Marked before the token is read, until the message is given, kept or
    // handed back: the token is not taken out from under a turn it begins.
    let _giving = node.threads.giving(&row.thread);
    steer_marked(node, row, message, frame, only_running_frame).await
}

/// What becomes of a durable message sent again only for a running turn
/// ([`steer`]'s `only_running_frame`), before anything else is looked at.
#[derive(Debug, PartialEq, Eq)]
enum SentAgain {
    /// Held for the running turn already: its frame waits with it.
    HeldAlready,
    /// No turn runs: handed back to the hub, never beginning one nor kept.
    HandBack,
    /// A turn runs: given into it, or held for it, as any message.
    Give,
}

/// [`SentAgain`] for a message sent again only for a running turn.
fn sent_again(held_already: bool, turn_running: bool) -> SentAgain {
    if held_already {
        SentAgain::HeldAlready
    } else if !turn_running {
        SentAgain::HandBack
    } else {
        SentAgain::Give
    }
}

async fn steer_marked(node: &Arc<Node>, row: &ThreadRow, message: MessageRow, frame: Option<&str>, only_running_frame: bool) -> anyhow::Result<Steered> {
    ensure(node, &row.thread);
    let message_id = message.id.clone();
    let mut held = node.threads.held.lock(&row.thread).await;
    // Sent again while held: what is held is given or misses its turn under
    // this lock, its frame answered there ([`answer_held`]). A frame answered
    // between the look at the transcript and this lock is done with: given
    // again, the message would go twice.
    if let Some(frame) = frame
        && aside(|| node.store().done(frame))?.is_some()
    {
        tracing::info!(thread = %row.thread, message = %message.id, "a message sent again was given or handed back while it waited: nothing more to do");
        return Ok(Steered::Answered);
    }
    let hub = from_the_hub(&row.thread, &message);
    // Only for a running turn: the hub's own, or another thread's question
    // for the turn it was asked in (B112). It never begins a turn, is never
    // kept for the next one, and goes into the list only once it arrives.
    let only_running = turn_only(&row.thread, &message);
    // Sent only for a running turn before, and its frame waits still: it
    // stays so, whatever this send of it says (the hub marks one it sends
    // again by what it knows then). Taken as any other, it would be held
    // twice, and its frame answered done for a message no turn took.
    let only_running_frame = only_running_frame || node.threads.only_running(&row.thread, &message);
    // Sent again while the engine's verdict on it is still awaited
    // ([`watch_steer`]): given already, never twice. Its frame is answered
    // with that verdict, settled under this lock ([`settle_verdict`]).
    if (only_running || only_running_frame) && node.threads.steer_watched(&row.thread, &message.id) {
        tracing::info!(thread = %row.thread, message = %message.id, "a message sent again while the engine's word on it is awaited: answered with that word");
        return Ok(match frame {
            Some(frame) => {
                node.threads.defer(&row.thread, &message.id, frame);
                Steered::Deferred
            }
            None => Steered::Done,
        });
    }
    if only_running {
        // Sent again (the line dropped before it was answered): it is held
        // already, and the hub's own frame is answered once it goes.
        if held.iter().any(|known| known.id == message.id) {
            return Ok(match frame.filter(|_| hub) {
                Some(frame) => {
                    node.threads.defer(&row.thread, &message.id, frame);
                    Steered::Deferred
                }
                None => Steered::Done,
            });
        }
        // It only goes into a turn that runs: the one it was sent into has
        // ended, or was stopped or cut.
        if !node.engine.turn_running(&row.chat) {
            drop(held);
            return missed(node, row, &message, "the turn it was sent into is not running").map(|()| Steered::Done);
        }
    } else if only_running_frame {
        // A durable message of the member's or another thread's the hub
        // sent again after this node was away: it went out on a connection
        // that was dying, and the turn it was for may never have reached
        // this node. Only a turn that runs here now may take it. With none,
        // it is handed back for the hub to fold behind the thread's message
        // (a token left over from the last turn is no leave to begin one),
        // never kept here for the next.
        let held_already = held.iter().any(|known| known.id == message.id);
        match sent_again(held_already, node.engine.turn_running(&row.chat)) {
            SentAgain::HeldAlready => {
                return Ok(match frame {
                    Some(frame) => {
                        node.threads.defer(&row.thread, &message.id, frame);
                        Steered::Deferred
                    }
                    None => Steered::Done,
                });
            }
            SentAgain::HandBack => {
                drop(held);
                return missed(node, row, &message, TURN_ENDED).map(|()| Steered::Done);
            }
            SentAgain::Give => Threads::flag(&node.threads.for_next_turn, &row.thread, false),
        }
    } else {
        // No turn runs and the thread has no token: given now it would
        // begin a turn without the hub's leave. Handed back for the hub to
        // carry, or kept behind what was kept already.
        if would_begin_tokenless(node, row) {
            // Only what stays kept counts: what only goes into a running
            // turn is settled by `wait_for_next_turn`, never kept for the
            // next turn.
            let kept_already = held.iter().any(|kept| !turn_only(&row.thread, kept) && !node.threads.only_running(&row.thread, kept));
            if tokenless_steer(kept_already, frame.is_some()) == Tokenless::HandBack {
                drop(held);
                tracing::info!(thread = %row.thread, message = %message.id, "a message for a turn that is not running, with no token to begin one: handed back to the hub");
                anyhow::bail!("{NO_LEAVE_TO_BEGIN}");
            }
            tracing::info!(thread = %row.thread, message = %message.id, "a message for a turn that is not running, with no token to begin one: kept behind what waits for the hub's next turn");
            if !held.iter().any(|known| known.id == message.id) {
                held.push_back(message);
            }
            wait_for_next_turn(node, row, &mut held);
            drop(held);
            note(node, &row.thread, Note::Held);
            // Kept, never handed back: it is in the list from now, where it
            // waits for the turn that takes it.
            note(node, &row.thread, Note::Steered { message: message_id });
            return Ok(Steered::Done);
        }
        // The member or another thread has a message for the thread now:
        // whatever was kept for its next turn goes with this one, ahead of it.
        Threads::flag(&node.threads.for_next_turn, &row.thread, false);
    }
    // The member's message from a channel waits only behind durable
    // messages: what only goes into a running turn (the hub's nudge, held
    // behind the action for B79) stays held, and it passes that.
    let on_channel = member_on_channel(&message);
    let waiting = if on_channel { held.iter().any(|held| !turn_only(&row.thread, held)) } else { !held.is_empty() };
    let mut refused_past_action = false;
    if !waiting && !must_hold(node, row, &message) {
        // The member's message from a channel going past an action in
        // progress: given only into the running turn, as below, so a turn
        // stopped first never begins with it; it is held then instead.
        let past_action = on_channel && !only_running && node.threads.busy(&row.thread) && node.engine.reads_between_steps(&row.harness);
        // Sent again only for a running turn: the engine is told the same
        // (`onlyIfRunning`), so a turn that ends between this look and the
        // engine getting to it hands it back, never begins a turn with it.
        let how = if past_action {
            SteerGive::PastAction
        } else if only_running_frame {
            SteerGive::OnlyIfRunning
        } else {
            SteerGive::Normal
        };
        // What only goes into a running turn never falls back to being held
        // here, whatever the engine says of it: once the engine has it
        // queued, in the order it was given, the thread's lock goes before
        // the engine's verdict is waited for ([`steer_verdict`]), so nothing
        // of the thread's own (a turn's end settling, a stop) waits behind
        // that wait.
        let verdict_later = only_running || only_running_frame;
        let mut stopped = node.staging_stops.from_now(&row.thread);
        let given = give_steer_until(node, row, &message, how, &mut stopped, !verdict_later).await;
        if verdict_later {
            let watch = SteerWatch { hold_again: false, listed: !only_running, past_action: how == SteerGive::PastAction };
            // Watched from before the lock goes, its frame waiting on the
            // verdict: sent again meanwhile, it is never given twice.
            if let Ok(SteerTaken::Pending { command }) = &given {
                node.threads.begin_steer_watch(&row.thread, &message, command);
                if let Some(frame) = frame {
                    node.threads.defer(&row.thread, &message.id, frame);
                }
            }
            drop(held);
            return steer_verdict(node, row, &message, frame.is_some(), watch, given, &mut stopped).await;
        }
        match given {
            Ok(taken) => {
                // Past an action, the engine not at it yet: given, kept in
                // the ledger and as untaken, and held again should the
                // engine refuse it ([`watch_steer`]).
                if let SteerTaken::Pending { command } = taken {
                    node.threads.begin_steer_watch(&row.thread, &message, &command);
                    watch_steer(node, &row.thread, &row.chat, &message, &command, SteerWatch { hold_again: true, listed: false, past_action: how == SteerGive::PastAction });
                }
                drop(held);
                note(node, &row.thread, Note::Steered { message: message_id });
                return Ok(Steered::Done);
            }
            Err(err) if past_action => {
                tracing::info!(thread = %row.thread, message = %message.id, error = %format!("{err:#}"), "the member's message from a channel could not go past the action into the running turn: held behind it");
                refused_past_action = true;
            }
            Err(err) => return Err(err),
        }
    }
    tracing::info!(thread = %row.thread, message = %message.id, "a message for a running turn is held until the action in progress has returned");
    held.push_back(message.clone());
    say_held(node, &row.thread, &held);
    // Only for a turn that runs: its frame waits, so what becomes of it is
    // the hub's to know. Answered as held, a message on a line would begin a
    // turn here once this one ends, with no typing shown on its line and
    // nothing to answer there, or be held again after a restart.
    let steered = match frame.filter(|_| hub || only_running_frame) {
        Some(frame) => {
            node.threads.defer(&row.thread, &message.id, frame);
            Steered::Deferred
        }
        None => Steered::Done,
    };
    let waits = node.threads.only_running(&row.thread, &message);
    drop(held);
    note(node, &row.thread, held_note(on_channel, refused_past_action));
    // In the thread's list once it is given, where it may yet go back.
    if !only_running && !waits {
        note(node, &row.thread, Note::Steered { message: message_id });
    }
    Ok(steered)
}

/// [`steer_marked`]'s settling of a message only for a running turn once
/// it is in the engine's queue (`given`), the thread's lock on `held` let
/// go: taken, it goes in the thread's list (`watch.listed`); refused (the
/// turn ended first), it missed its turn ([`missed`]). Pending, its verdict
/// is waited for here as long as a give waits ([`crate::drive::steer_taken`]),
/// then watched on ([`watch_steer`]), never counted given until it comes.
/// `deferred`: its frame waits on the verdict ([`Threads::defer`], done by
/// the caller with the watch begun, before the lock went). A node stopping
/// as the verdict comes settles nothing, and answers no frame.
async fn steer_verdict(node: &Arc<Node>, row: &ThreadRow, message: &MessageRow, deferred: bool, watch: SteerWatch, given: anyhow::Result<SteerTaken>, stopped: &mut crate::staging::Stopped) -> anyhow::Result<Steered> {
    let waiting_on = if deferred { Steered::Deferred } else { Steered::Done };
    let command = match given {
        Ok(SteerTaken::Taken) => {
            if watch.listed {
                note(node, &row.thread, Note::Steered { message: message.id.clone() });
            }
            return Ok(Steered::Done);
        }
        Err(err) => return missed(node, row, message, &format!("{err:#}")).map(|()| Steered::Done),
        Ok(SteerTaken::Pending { command }) => command,
    };
    let verdict = match crate::drive::steer_taken(node, row, &command, stopped).await {
        Ok(SteerTaken::Pending { .. }) => {
            tracing::info!(thread = %row.thread, message = %message.id, %command, "the engine has not yet taken a steer only for the running turn: its word is watched for, its frame answered then");
            watch_steer(node, &row.thread, &row.chat, message, &command, watch);
            return Ok(waiting_on);
        }
        Ok(SteerTaken::Taken) => Verdict::Taken,
        Err(err) => Verdict::Refused(format!("{err:#}")),
    };
    // A node stopping as the verdict came settles nothing, as a watch does
    // ([`watch_steer`]): a read failing for the stop is taken as given
    // ([`crate::engine::Engine::run_taken_until`]), and its frame would be
    // answered done for a steer no turn took. Left unanswered, the hub
    // sends it again (`only_running`) to the node that comes back.
    if node.closing.load(std::sync::atomic::Ordering::Acquire) {
        tracing::info!(thread = %row.thread, message = %message.id, %command, ?verdict, "the node is stopping: a steer's verdict is not settled, its frame left for the hub to send again");
        return Ok(waiting_on);
    }
    match settle_verdict(node, &row.thread, message, &command, watch, verdict).await {
        Some(result) => result.map(|()| Steered::Done),
        None => Ok(waiting_on),
    }
}

/// Give a thread the messages held for it, in the order they came.
/// Keep a message that was sent into a turn which a stop of the node cut.
/// Given now it would begin a turn nobody asked for. It is held, the hub is
/// told so, and it goes into the next turn the hub starts in the thread.
pub async fn hold_for_next_turn(node: &Arc<Node>, row: &ThreadRow, message: MessageRow) {
    hold_for_next_turn_by_id(node, &row.thread, message).await;
}

/// [`hold_for_next_turn`] by a thread's id: the caller needs no
/// [`ThreadRow`] of it, as the node puts back as it starts
/// ([`crate::drive::put_back`]). Following the thread ([`ensure`]) looks
/// here only at whether its row is there, by the row's primary key alone;
/// a thread not followed yet has its whole row read in its own task.
pub(crate) async fn hold_for_next_turn_by_id(node: &Arc<Node>, thread: &ThreadId, message: MessageRow) {
    ensure(node, thread);
    // Only for the turn that was cut: never kept for another (B112). The
    // caller drops such a message ([`crate::drive::put_back`]); one that
    // reaches here all the same is dropped, not held.
    if is_ephemeral(thread, &message) {
        tracing::info!(thread = %thread, message = %message.id, "a message only for a turn that was cut: dropped, never kept for the next");
        if let Err(err) = aside(|| node.store().message_arrived(thread, &message.id)) {
            tracing::warn!(thread = %thread, message = %message.id, error = %err, "a dropped message could not be noted");
        }
        forget_untaken(node, thread, &message.id);
        return;
    }
    // The hub's durable own, its frame answered already: nothing takes it
    // while the thread is at rest, so it is handed back to a hub that takes
    // it ([`hand_back_cut`]), never held for a turn that may not come.
    let id = message.id.clone();
    let Some(message) = hand_back_cut(&node.threads, &node.link, thread, message) else {
        tracing::info!(%thread, message = %id, "the hub's own message for a turn that was cut, given before: handed back to the hub");
        let queue = node.threads.held.lock(thread).await;
        say_held(node, thread, &queue);
        return;
    };
    let (id, only_running) = (message.id.clone(), turn_only(thread, &message));
    let mut queue = node.threads.held.lock(thread).await;
    if !queue.iter().any(|known| known.id == message.id) {
        queue.push_back(message);
    }
    say_held(node, thread, &queue);
    drop(queue);
    Threads::flag(&node.threads.for_next_turn, thread, true);
    note(node, thread, Note::Held);
    // The member's or another thread's is in the list from now, where it
    // waits: a node that stopped before it went in puts it there.
    if !only_running {
        note(node, thread, Note::Steered { message: id });
    }
}

/// A message the hub sent of itself (a nudge, a wake): the hub says it is
/// the system's ([`MessageFrom::System`]), or (a hub from before
/// `system_message`) names the thread itself as who it is from.
pub fn from_the_hub(thread: &ThreadId, message: &MessageRow) -> bool {
    serde_json::from_str::<MessageFrom>(&message.sender).is_ok_and(|from| from.is_hubs_own(thread))
}

/// A message only for the turn it was sent into (a nudge, a reminder),
/// dropped, never carried on, when that turn is stopped or cut. The hub
/// says so; a hub from before did not, and then only its own messages
/// were such.
pub fn is_ephemeral(thread: &ThreadId, message: &MessageRow) -> bool {
    message.ephemeral.unwrap_or_else(|| from_the_hub(thread, message))
}

/// A message that only goes into a turn that runs, and never begins or is
/// kept for one: the hub's own (a nudge, a wake, an ask's answer), and any
/// message only for its turn ([`is_ephemeral`]), whoever it is from, such as
/// another thread's question for the turn it was asked in (B112). One that
/// misses its turn is dropped when only for it, else handed back to the hub
/// ([`missed`]). A durable message of the member's or another thread's is
/// never such: it is kept for the thread's next turn.
pub fn turn_only(thread: &ThreadId, message: &MessageRow) -> bool {
    from_the_hub(thread, message) || is_ephemeral(thread, message)
}

/// Whether a row the engine still queues for a thread is a steer only for
/// its turn ([`is_ephemeral`]): the hub's own nudge or hourly check-in, or
/// another thread's question for the turn it was asked in (B112). `message`
/// is the node's note of the row's message, if it has one. Such steers never
/// go into the engine's queue now (they are given only into a turn that
/// runs, `onlyIfRunning`), so such a row is one a node from before that gave
/// the engine to hold for its turn's end, and the engine keeps its queue
/// across restarts. Its turn is long over: left there, it would be given into
/// a later turn. Never such a row: what the member sent, another thread's
/// durable steer, the hub's durable steers (counted given when they were),
/// and a turn's own message, whoever it is from (a routine's or a contact's
/// turn the engine parked for the end of a turn of its own: the hub counts
/// that turn begun).
pub(crate) fn stale_hub_row(thread: &ThreadId, message: Option<&MessageRow>) -> bool {
    message.is_some_and(|message| message.steer && is_ephemeral(thread, message))
}

/// Whether a row the engine still queues for a thread goes when a turn
/// begins a new version of the thread, from an edited message: every steer
/// the node gave it (the member's, another thread's, the hub's) that the
/// engine queued instead of steering it into the running turn of the
/// version the edit replaces. Every harness shipped now steers mid-turn,
/// but the engine still queues a steer while the harness has an update
/// pending (`DeferredByUpdate`) or while the running turn has no mailbox
/// to take it (an unsteerable turn, such as a run being retired), and
/// would for a harness that reads a steer only
/// between turns (`SteeringMode::TurnBoundary`, as the test stand-in can).
/// Given after the edit, it would reach the new version unedited. `message`
/// is the node's note of the row's message, if it has one. Never a turn's
/// own message (the engine parked a turn the hub counts begun: dropped,
/// that turn would never end), nor a row the node has no note of.
pub(crate) fn forked_away_row(message: Option<&MessageRow>) -> bool {
    message.is_some_and(|message| message.steer)
}

/// Take out of the engine's queue for a thread every row `pick` picks, given
/// the node's note of its message, under the lock every delivery of the
/// queue takes: none of them begins a turn after this. Each is noted as
/// arrived, so a restart never gives it again. A row whose message cannot
/// be read is left queued. The ids taken, in queue order; none when the
/// engine has no such thread or its queue could not be read.
async fn drop_from_engine_queue(node: &Arc<Node>, row: &ThreadRow, pick: impl Fn(Option<&MessageRow>) -> bool) -> Vec<String> {
    drop_from_engine_queue_for(node, &row.thread, &row.chat, pick).await
}

/// [`drop_from_engine_queue`] by a thread's id and engine chat alone, with
/// no need of its whole row.
async fn drop_from_engine_queue_for(
    node: &Arc<Node>,
    thread: &ThreadId,
    chat: &str,
    pick: impl Fn(Option<&MessageRow>) -> bool,
) -> Vec<String> {
    if !node.threads.engine_has(chat) {
        return Vec::new();
    }
    let take = |id: &str| match aside(|| node.store().message(thread, id)) {
        Ok(message) => pick(message.as_ref()),
        Err(err) => {
            tracing::warn!(thread = %thread, message = %id, error = %err, "a queued row's message could not be read: left queued");
            false
        }
    };
    match node.engine.drop_queued(chat, take).await {
        Ok(taken) => {
            for id in &taken {
                if let Err(err) = aside(|| node.store().message_arrived(thread, id)) {
                    tracing::warn!(thread = %thread, message = %id, error = %err, "a dropped message could not be noted");
                }
            }
            taken
        }
        Err(err) => {
            tracing::warn!(thread = %thread, error = %format!("{err:#}"), "the engine's queue could not be cleared");
            Vec::new()
        }
    }
}

/// Take out of the engine's queue for a thread the messages only for a turn
/// that is over ([`stale_hub_row`]), the hub's own and other threads'
/// questions alike: left there, the engine gives
/// them as a turn of their own the moment a turn ends, even one that failed,
/// a turn the hub never started (B75). Done as a turn the hub started
/// begins, when a turn is stopped, cut or fails, and when the node starts
/// again. Nothing else in the queue is touched.
pub(crate) async fn drop_stale_hub_rows(node: &Arc<Node>, row: &ThreadRow) {
    drop_stale_hub_rows_for(node, &row.thread, &row.chat).await;
}

/// [`drop_stale_hub_rows`] by a thread's id and engine chat alone: what the
/// node puts back as it starts ([`crate::drive::put_back`]) never reads a
/// whole row (its list of tools) for it.
pub(crate) async fn drop_stale_hub_rows_for(node: &Arc<Node>, thread: &ThreadId, chat: &str) {
    for id in drop_from_engine_queue_for(node, thread, chat, |message| stale_hub_row(thread, message)).await {
        tracing::info!(thread = %thread, message = %id, "a message only for a turn that is over was still queued in the engine: dropped");
    }
}

/// How a turn that a batch ended ended, as [`after_crash`] reads it
/// ([`crate::entries::Batch`]'s `turn_*`).
pub(crate) struct TurnEnded<'a> {
    pub end: Option<TurnEnd>,
    pub error: Option<&'a str>,
    pub began: Option<pill_proto::Millis>,
    pub stop_asked: bool,
}

/// How long what a crashed harness left running is given to end when
/// asked, before it is made to (HC-R2).
const CRASH_REAP_GRACE: Duration = Duration::from_secs(1);

/// After a turn of `row` ended (HC-R2): when its harness crashed under it
/// ([`crate::process::is_crash`]) or it was cut while the node runs on, the
/// thread's processes are ended in the engine and what the dead harness
/// left running with the thread's mark, since the turn began, is reaped
/// ([`crate::process::reap_crash_orphans`]), off the node's own tasks;
/// after a kill ([`crate::process::kill_of`]: out of memory, or a plain
/// `SIGKILL` that may be the kernel's out-of-memory killer), idle warm
/// sessions are let go first ([`crate::engine::Engine::relieve_memory`]),
/// so the thread taken up again has room; only a kill said to be out of
/// memory is logged as one ([`kill_relief_said`]). Never for a turn that never
/// began (a message refused or cut before it opened: nothing ran), one the
/// hub asked to stop (its stop ends what it ran), nor while the node itself
/// is closing (its stop ends all it runs).
pub(crate) fn after_crash(node: &Arc<Node>, row: &ThreadRow, ended: TurnEnded<'_>) {
    if node.closing.load(std::sync::atomic::Ordering::Acquire) || ended.stop_asked {
        return;
    }
    let Some(began) = ended.began else { return };
    let error = ended.error;
    let crashed = ended.end == Some(TurnEnd::Failed) && error.is_some_and(crate::process::is_crash);
    if !crashed && ended.end != Some(TurnEnd::Cut) {
        return;
    }
    let kill = if crashed { error.and_then(crate::process::kill_of) } else { None };
    let (node, thread, chat) = (node.clone(), row.thread.to_string(), row.chat.clone());
    // What the turn started, as `left_by_turn` reads it: from the second
    // it began. A second's margin at the end: a process's start time is
    // read to the second, and may round past now. A harness the thread is
    // taken up again on is the node's own live child, never an orphan,
    // whenever it started.
    let since_s = (began / 1000).max(0) as u64;
    let cutoff_s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs()) + 1;
    tokio::spawn(async move {
        if let Some(kill) = kill {
            let asked = node.engine.relieve_memory(&chat);
            tracing::info!(%thread, asked, "{}", kill_relief_said(kill));
        }
        if crashed && let Err(err) = node.engine.end_processes(&chat).await {
            tracing::debug!(%thread, error = %err, "a crashed harness's processes could not be ended in the engine");
        }
        let reaped = tokio::task::spawn_blocking({
            let thread = thread.clone();
            move || crate::process::reap_crash_orphans(&thread, since_s, cutoff_s, CRASH_REAP_GRACE)
        })
        .await
        .unwrap_or_default();
        if !reaped.is_empty() {
            tracing::info!(%thread, reaped = ?reaped, "processes a crashed harness left running were ended");
        }
    });
}

/// What the node logs as it lets idle warm sessions go after a kill
/// ([`after_crash`]): out of memory only when the error said so, never for
/// a plain `SIGKILL` (signal 9, exit 137).
pub(crate) fn kill_relief_said(kill: crate::process::Kill) -> &'static str {
    match kill {
        crate::process::Kill::OutOfMemory => "out of memory: idle warm sessions asked to go before the thread is taken up again",
        crate::process::Kill::Sigkill => "harness killed (SIGKILL): idle warm sessions asked to go before the thread is taken up again",
    }
}

/// The member stopped the thread's turn, or it was cut. What only goes into
/// a running turn ([`turn_only`]: the hub's own, another thread's question
/// for that turn) and is still held missed its turn: dropped when only for
/// it, else handed back to the hub ([`missed`]), never kept for a next turn.
/// What the member or another thread sent to last stays held as the thread's
/// queued message and starts no turn on its own. So does a durable message
/// given past the action in progress with the member's message from a
/// channel ([`release_action_bypass`]) that the agent never said it took:
/// the stop dropped it in the harness and the engine, and it is held again,
/// ahead of what was held since, in the order it was given. Returns whether
/// anything is still held.
pub async fn settle_after_stop(node: &Arc<Node>, row: &ThreadRow) -> bool {
    // What the engine itself still queues only for the turn goes too. A
    // message given past an action never waits there: it goes only into the
    // running turn.
    drop_stale_hub_rows(node, row).await;
    let mut queue = node.threads.held.lock(&row.thread).await;
    let untaken = untaken(take_unconfirmed(node, &row.thread));
    hold_again(&row.thread, &mut queue, untaken, "the turn was stopped or cut");
    if queue.is_empty() {
        return false;
    }
    let dropped = miss_turn_only(node, row, &mut queue, "the turn it was sent into was stopped or cut");
    let still = !queue.is_empty();
    if still {
        tracing::info!(thread = %row.thread, held = queue.len(), "the turn was stopped or cut: what it held waits for the thread's next message");
        Threads::flag(&node.threads.for_next_turn, &row.thread, true);
    }
    if still || dropped {
        say_held(node, &row.thread, &queue);
    }
    still
}

/// A turn ended of itself (it completed, or failed, `end`): what only goes
/// into a running turn ([`turn_only`]: the hub's own, another thread's
/// question for that turn) and is still held missed it, as after a stop
/// ([`settle_after_stop`]), before anything held is given (B112 Review 1,
/// P2-1). Left held, it would go behind a durable message into the turn
/// that message begins, or into the next turn the hub starts. What the
/// member or another thread sent to last is left as it is: given next, as
/// before, and not kept for a next turn here.
///
/// A message given past an action that the agent never took
/// ([`SteerGive::PastAction`]) is held again ahead of it, to go next the
/// same way: the engine drops such a message with a run that exits (every
/// failed turn, and a completed one whose run ends rather than parks). A
/// completed turn whose process stays up may still give it to its parked
/// runtime: the ledger is kept until the agent takes it, or the engine has
/// been idle a while ([`hold_untaken`]). Returns whether anything is held.
pub async fn settle_after_turn_end(node: &Arc<Node>, row: &ThreadRow, end: Option<TurnEnd>) -> bool {
    let mut queue = node.threads.held.lock(&row.thread).await;
    let exited = end == Some(TurnEnd::Failed) || !node.engine.has_process(&row.chat);
    let untaken = if exited {
        untaken(take_unconfirmed(node, &row.thread))
    } else {
        if !node.threads.has_unconfirmed_past_action(&row.thread) {
            take_unconfirmed(node, &row.thread);
        }
        Vec::new()
    };
    let put = hold_again(&row.thread, &mut queue, untaken, "the turn ended of itself before the agent took it");
    if queue.is_empty() {
        return false;
    }
    let missed = miss_turn_only(node, row, &mut queue, TURN_ENDED);
    if put || missed {
        say_held(node, &row.thread, &queue);
    }
    !queue.is_empty()
}

/// A turn begins a new version of the thread, from an edited message: what
/// was held for the version it replaces never goes into the new one (a held
/// steer the member has just edited would otherwise be given unedited into
/// the edited version's first turn). Each is noted as arrived, so a restart
/// never gives it again; one only for its turn ([`turn_only`]: the hub's
/// own, another thread's question for it) misses its turn as after a stop
/// (dropped, or handed back), and the hub is told nothing is held.
/// Every steer the engine itself has queued for the thread
/// ([`forked_away_row`]) is dropped too and noted as arrived, and none of
/// those is handed back, the hub's included: its frame was answered when
/// it was given. A steer the node has given but the engine has not queued
/// yet (its delivery still in flight, a window of milliseconds) is not
/// caught here.
pub async fn drop_held_for_fork(node: &Arc<Node>, row: &ThreadRow) {
    // A rewind's fork drops only what was held when the rewind began: what
    // came since (sent once the rewind began) is kept for the new version.
    // An edit's drops all of it.
    let before = crate::checkpoints::held_before_rewind(&row.thread);
    {
        let mut held = node.threads.held.lock(&row.thread).await;
        let queue = match &before {
            None => std::mem::take(&mut *held),
            Some(before) => {
                let (gone, kept): (VecDeque<MessageRow>, VecDeque<MessageRow>) = std::mem::take(&mut *held).into_iter().partition(|message| before.contains(&message.id));
                if !kept.is_empty() {
                    tracing::info!(thread = %row.thread, kept = kept.len(), "messages held since the rewind began: kept for the rewound version");
                }
                *held = kept;
                gone
            }
        };
        // Nor is a steer given the replaced version held again, here or
        // after a restart.
        take_unconfirmed(node, &row.thread);
        if let Err(err) = aside(|| node.store().forget_all_untaken(&row.thread)) {
            tracing::warn!(thread = %row.thread, error = %err, "the messages given the replaced version past an action could not be noted dropped: a restart holds them again");
        }
        Threads::flag(&node.threads.for_next_turn, &row.thread, false);
        Threads::flag(&node.threads.kept_for_step, &row.thread, false);
        let replaced = |message: &MessageRow| {
            if turn_only(&row.thread, message) {
                missed(node, row, message, "the version of the thread it was sent into was replaced by an edit")
            } else {
                aside(|| node.store().message_arrived(&row.thread, &message.id))
            }
        };
        // A steer of the replaced version whose engine's word is still
        // awaited is settled now, as what is held is: its watch ends here,
        // so a refusal coming later never holds it again into the new
        // version, and the frame waiting on it, taken with the watch, is
        // answered.
        for (watched, frame) in node.threads.take_steer_watches(&row.thread) {
            tracing::info!(thread = %row.thread, message = %watched.message.id, command = %watched.command, "a steer of the version an edit replaces, its engine's word awaited: dropped");
            answer_frame(node, &row.thread, &watched.message, frame, replaced(&watched.message));
        }
        if !queue.is_empty() {
            for message in &queue {
                tracing::info!(thread = %row.thread, message = %message.id, "a message held for the version an edit replaces: dropped");
                answer_held(node, row, message, replaced(message));
            }
            say_held(node, &row.thread, &held);
        }
    }
    // What the engine itself queues of that version goes too, before its
    // processes are ended: that turn's end would otherwise give it. Taken
    // after the node's lock is let go: the engine's drain lock can be held
    // for seconds (a run settling as it is retired), and every thread's
    // steers on the node wait on that lock. Nothing the node holds for this
    // thread can reach the engine meanwhile: it holds nothing now, and only
    // this thread's line, busy with this turn, could give it more.
    for id in drop_from_engine_queue(node, row, forked_away_row).await {
        tracing::info!(thread = %row.thread, message = %id, "a steer the engine queued for the version an edit replaces: dropped");
    }
}

/// The ids of what is held for the thread now.
pub async fn held_ids(node: &Arc<Node>, thread: &ThreadId) -> std::collections::HashSet<String> {
    node.threads.held.lock(thread).await.iter().map(|message| message.id.clone()).collect()
}

/// The hub has started a turn in the thread: what was kept for it is held
/// for that turn like any message, behind the message that started it. It
/// goes when the turn's first action has returned, never before: a harness
/// that runs its first command at once would otherwise have that command
/// stopped by it. Where the turn ends with no action, it begins the next.
/// With nothing kept (a thread that moved chat with nothing held,
/// [`Moving::to`]), nothing waits for that step either: a message held for
/// this turn later goes as any does. One the agent has yet to say it took
/// past an action may still be held again ([`hold_untaken`]), and counts.
pub async fn give_kept(node: &Arc<Node>, row: &ThreadRow) {
    let held = node.threads.held.lock(&row.thread).await;
    if !node.threads.for_next_turn(&row.thread) {
        return;
    }
    Threads::flag(&node.threads.for_next_turn, &row.thread, false);
    if held.is_empty() && !node.threads.has_unconfirmed_past_action(&row.thread) {
        return;
    }
    Threads::flag(&node.threads.kept_for_step, &row.thread, true);
    tracing::info!(thread = %row.thread, "what was kept goes at the first step of the turn the hub started");
    drop(held);
    note(node, &row.thread, Note::Held);
}

/// Give what is held for the thread, in order, as far as it can go now.
/// Returns whether anything is still held: a message of the hub's own given
/// before ([`answered_already`]) put back to go into a turn that runs, what
/// waits for the hub's next turn, all of it where the thread's foreground
/// left `row`'s chat or the engine has not made it yet
/// ([`goes_into_its_chat`]), or what is left when the turn ends or begins
/// stopping mid-release, for the follower to settle
/// ([`settle_after_stop`], [`settle_after_turn_end`]) before it releases
/// again.
async fn release(node: &Arc<Node>, row: &ThreadRow) -> anyhow::Result<bool> {
    // A rewind holds the thread: nothing held goes until it ends (it is
    // looked at again then, or dropped with the version it was held for).
    if crate::checkpoints::rewinding(&row.thread) || crate::checkpoints::rewind_pending(&row.thread) {
        return Ok(!node.threads.held.lock(&row.thread).await.is_empty());
    }
    // Held while what is held goes: a message of the thread's own never
    // passes what is held ahead of it.
    let mut held = node.threads.held.lock(&row.thread).await;
    if held.is_empty() {
        return Ok(false);
    }
    // Looked at under the lock: moved to another chat, it is that chat's
    // follower's to give, once the engine has it.
    if !goes_into_its_chat(node, row)? {
        return Ok(true);
    }
    let queue = std::mem::take(&mut *held);
    let (queue, given) = release_held(&NodeRelease { node, row }, queue).await;
    *held = queue;
    let still = !held.is_empty();
    drop(held);
    given?;
    Ok(still)
}

/// What a release of held messages ([`release_held`]) reads of the thread
/// and does with it: the node's ([`NodeRelease`]), or a test's. The caller
/// holds the lock on `held`.
#[async_trait::async_trait]
trait Releaser: Sync {
    fn thread(&self) -> &ThreadId;
    /// Whether a turn runs in the thread now.
    fn turn_running(&self) -> bool;
    /// Whether nothing more is to be given in the thread's chat: its turn is
    /// being stopped now ([`Threads::stopping`]: set before the engine is
    /// told to stop, while the turn may still show running), or its foreground
    /// is about to leave the chat ([`leaving`]), what runs there ended next.
    fn stopping(&self) -> bool;
    /// [`answered_already`].
    fn answered_already(&self, message: &MessageRow) -> bool;
    /// [`Threads::only_running`].
    fn only_running(&self, message: &MessageRow) -> bool;
    /// [`would_begin_tokenless`].
    fn would_begin_tokenless(&self) -> bool;
    /// Give a held message ([`give_steer`]): into the running turn, or one
    /// it begins. [`HeldGiven::Later`]: only for the running turn, the
    /// engine not at it yet: the engine's verdict on it is watched for
    /// ([`watch_steer`]), which answers its frame, or holds it again.
    async fn give(&self, message: &MessageRow) -> anyhow::Result<HeldGiven>;
    /// Give a held message past the action in progress
    /// ([`SteerGive::PastAction`]): only into the running turn. One the
    /// engine is not at yet is watched for ([`watch_steer`]), and held again
    /// should the engine refuse it.
    async fn give_past_action(&self, message: &MessageRow) -> anyhow::Result<()>;
    /// [`missed`].
    fn missed(&self, message: &MessageRow, why: &str) -> anyhow::Result<()>;
    /// [`answer_held`].
    fn answer(&self, message: &MessageRow, result: anyhow::Result<()>);
    /// [`say_held`].
    fn say_held(&self, queue: &VecDeque<MessageRow>);
    /// What is held waits for the hub's next turn, never tried again at
    /// once (`for_next_turn`).
    fn keep_for_next_turn(&self);
    /// [`hand_back`]: returns what was not handed back.
    fn hand_back(&self, messages: Vec<MessageRow>) -> Vec<MessageRow>;

    /// Whether held `message` only goes into a turn that runs: whoever sent
    /// it says so ([`turn_only`]), or its frame does
    /// ([`Threads::only_running`]).
    fn goes_only_into_a_turn(&self, message: &MessageRow) -> bool {
        turn_only(self.thread(), message) || self.only_running(message)
    }

    /// What only goes into a running turn and is still held missed its
    /// turn ([`miss_turn_only`]). Returns whether any did.
    fn miss_turn_only(&self, queue: &mut VecDeque<MessageRow>, why: &str) -> bool {
        let taken = take_held(queue, |message| self.goes_only_into_a_turn(message) && !self.answered_already(message));
        for message in &taken {
            let result = self.missed(message, why);
            self.answer(message, result);
        }
        !taken.is_empty()
    }

    /// [`wait_for_next_turn`].
    fn wait_for_next_turn(&self, queue: &mut VecDeque<MessageRow>) {
        self.miss_turn_only(queue, TURN_ENDED);
        self.say_held(queue);
        self.keep_for_next_turn();
    }
}

/// How a held message went ([`Releaser::give`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HeldGiven {
    /// Given now: taken, or queued for a turn it may begin.
    Now,
    /// Only for the running turn, in the engine's queue but not yet taken:
    /// out of what is held, its frame (if one waits) answered with the
    /// engine's verdict when that comes ([`watch_steer`]), never here.
    Later,
}

/// A release on the node: its engine, store and link.
struct NodeRelease<'a> {
    node: &'a Arc<Node>,
    row: &'a ThreadRow,
}

impl NodeRelease<'_> {
    /// Whether `message`, about to be given, was sent only for a running
    /// turn ([`Threads::only_running`]): this give then answers its frame.
    /// A watch of an earlier give of it is over first, or the give would
    /// answer the frame as held ([`Threads::takes_over_frame`]), and a
    /// refusal after that could hand nothing back.
    fn takes_frame_along(&self, message: &MessageRow) -> bool {
        let only_running = self.node.threads.only_running(&self.row.thread, message);
        if only_running {
            self.node.threads.forget_steer_watch(&self.row.thread, &message.id);
        }
        only_running
    }
}

#[async_trait::async_trait]
impl Releaser for NodeRelease<'_> {
    fn thread(&self) -> &ThreadId {
        &self.row.thread
    }

    fn turn_running(&self) -> bool {
        self.node.engine.turn_running(&self.row.chat)
    }

    fn stopping(&self) -> bool {
        self.node.threads.stopping(&self.row.thread) || self.node.threads.leaving(&self.row.thread)
    }

    fn answered_already(&self, message: &MessageRow) -> bool {
        answered_already(self.node, &self.row.thread, message)
    }

    fn only_running(&self, message: &MessageRow) -> bool {
        self.node.threads.only_running(&self.row.thread, message)
    }

    fn would_begin_tokenless(&self) -> bool {
        would_begin_tokenless(self.node, self.row)
    }

    async fn give(&self, message: &MessageRow) -> anyhow::Result<HeldGiven> {
        let only_running = self.takes_frame_along(message);
        let how = if only_running { SteerGive::OnlyIfRunning } else { SteerGive::Normal };
        Ok(match give_steer(self.node, self.row, message, how).await? {
            SteerTaken::Taken => {
                if only_running {
                    note(self.node, &self.row.thread, Note::Steered { message: message.id.clone() });
                }
                HeldGiven::Now
            }
            SteerTaken::Pending { command } => {
                // The hub's durable own whose frame was answered already
                // cannot miss its turn: refused, it is held again.
                let hold_again = answered_already(self.node, &self.row.thread, message);
                self.node.threads.begin_steer_watch(&self.row.thread, message, &command);
                watch_steer(self.node, &self.row.thread, &self.row.chat, message, &command, SteerWatch { hold_again, listed: only_running, past_action: false });
                HeldGiven::Later
            }
        })
    }

    async fn give_past_action(&self, message: &MessageRow) -> anyhow::Result<()> {
        // Only into the running turn: a turn that ended first leaves it held,
        // and the engine never begins a turn with it.
        let only_running = self.takes_frame_along(message);
        match give_steer(self.node, self.row, message, SteerGive::PastAction).await? {
            SteerTaken::Taken if only_running => {
                self.answer(message, Ok(()));
                note(self.node, &self.row.thread, Note::Steered { message: message.id.clone() });
            }
            SteerTaken::Taken => {}
            // Not taken yet: given, kept in the ledger and as untaken, and
            // held again should the engine refuse it ([`watch_steer`]).
            SteerTaken::Pending { command } => {
                self.node.threads.begin_steer_watch(&self.row.thread, message, &command);
                watch_steer(self.node, &self.row.thread, &self.row.chat, message, &command, SteerWatch { hold_again: true, listed: only_running, past_action: true });
            }
        }
        Ok(())
    }

    fn missed(&self, message: &MessageRow, why: &str) -> anyhow::Result<()> {
        // Settled here: the engine's word on an earlier give of it, still
        // to come, settles nothing more.
        self.node.threads.forget_steer_watch(&self.row.thread, &message.id);
        missed(self.node, self.row, message, why)
    }

    fn answer(&self, message: &MessageRow, result: anyhow::Result<()>) {
        answer_held(self.node, self.row, message, result);
    }

    fn say_held(&self, queue: &VecDeque<MessageRow>) {
        say_held(self.node, &self.row.thread, queue);
    }

    fn keep_for_next_turn(&self) {
        Threads::flag(&self.node.threads.for_next_turn, &self.row.thread, true);
    }

    fn hand_back(&self, messages: Vec<MessageRow>) -> Vec<MessageRow> {
        hand_back(self.node, &self.row.thread, messages)
    }
}

/// [`release`]'s giving of what is held for the thread (`queue`), in order:
/// returns what is still held, and whether a give failed (`Err`: tried
/// again at the follower's next pass).
async fn release_held<R: Releaser>(release: &R, mut queue: VecDeque<MessageRow>) -> (VecDeque<MessageRow>, anyhow::Result<()>) {
    // A stop began since the follower looked (it waits for the lock on
    // `held` before this): nothing is given, missed or set aside, and
    // nothing is kept for the hub's next turn. The stop settles first
    // ([`settle_after_stop`]), or is called off ([`crate::stop::called_off`]).
    // Or the thread is about to leave the chat ([`leaving`]): it waits for the
    // one it moves to.
    if release.stopping() {
        tracing::info!(thread = %release.thread(), held = queue.len(), "the turn is stopping, or the thread leaving its chat: what is held stays held");
        return (queue, Ok(()));
    }
    // No turn runs: what only goes into a running turn missed its own, and
    // goes before anything held can begin another (B112 Review 1, P2-1),
    // which it would otherwise follow in.
    let running = release.turn_running();
    if !running && release.miss_turn_only(&mut queue, TURN_ENDED) {
        release.say_held(&queue);
    }
    // The hub's durable own, its frame answered already, kept from missing
    // its turn above: it never begins one. Set aside while what is behind it
    // goes (a durable message may begin a turn), and put back ahead of what
    // is still held, for a turn that runs ([`answered_already`]). Where the
    // turn ends mid-release, the release stops before it instead
    // ([`release_queue`]): the next pass, with no turn running, sets it
    // aside here.
    let aside = if running { Vec::new() } else { take_answered(release, &mut queue) };
    // A durable message behind it may begin a turn: the one put back goes
    // into that turn at the next release, while it runs.
    let given = release_queue(release, &mut queue, running).await;
    if !aside.is_empty() {
        // No turn runs (none began, or the engine does not show it yet):
        // nothing takes it here. Not when a give failed: what failed is
        // tried again at the next pass (B67 follow-up Review 2, P2-B), its
        // frame answered already, so the hub would never send it again. Nor
        // while a stop begun mid-release settles: [`settle_after_stop`]
        // decides what waits. Nor where the thread leaves the chat: it goes
        // on to the next one with the rest.
        let waits = given.is_ok() && !release.turn_running() && !release.stopping();
        // N1: handed back to a hub that takes it, which queues it in the
        // thread ([`hand_back`]): held for the hub's next turn, it would
        // wait for ever on a thread left at rest. Out of what is held from
        // now, never given here.
        let aside = if waits { release.hand_back(aside) } else { aside };
        let kept = !aside.is_empty();
        for message in aside.into_iter().rev() {
            if !queue.iter().any(|known| known.id == message.id) {
                queue.push_front(message);
            }
        }
        // What is not handed back waits for the hub's next turn, never
        // tried again at once.
        if waits && kept {
            tracing::info!(thread = %release.thread(), held = queue.len(), "a message of the hub's own given before waits for a turn that runs");
            release.keep_for_next_turn();
        }
        release.say_held(&queue);
    }
    (queue, given)
}

/// Take out of `queue` the hub's durable own whose frame was answered
/// already ([`answered_already`]), in order.
fn take_answered<R: Releaser>(release: &R, queue: &mut VecDeque<MessageRow>) -> Vec<MessageRow> {
    take_turn_only(release.thread(), queue, |message| !release.answered_already(message))
}

/// [`release_held`]'s giving of `queue`, in order: what is left of it is
/// still held when it stops. `running`: a turn ran when the release began.
/// That turn ending while what was ahead went stops it, whatever comes next.
async fn release_queue<R: Releaser>(release: &R, queue: &mut VecDeque<MessageRow>, running: bool) -> anyhow::Result<()> {
    let thread = release.thread();
    while let Some(message) = queue.front().cloned() {
        // A stop began while what was ahead went, the turn perhaps still
        // showing running (the engine is told to stop after the flag is
        // set): nothing more goes, whether a turn ran when the release began
        // or one an earlier give began is the one stopping. All that is left
        // stays held, never kept for the hub's next turn, until the flag
        // clears: the stop settles ([`settle_after_stop`], which decides
        // what waits for it) or is called off ([`crate::stop::called_off`]),
        // and the follower's next pass releases it. The look covers only
        // gives after it: one already in flight when the flag is set has
        // gone to the engine. The same where the thread is about to leave the
        // chat ([`leaving`], which waits for this release): what went in now
        // would be ended with what runs there. What is left goes on to the
        // chat it moves to, or here again if it stays.
        if release.stopping() {
            tracing::info!(%thread, message = %message.id, held = queue.len(), "the turn began stopping, or the thread leaving its chat, while held messages were given: what is left stays held");
            release.say_held(queue);
            return Ok(());
        }
        // The turn that ran when this release began has ended while what
        // was ahead went (a stop, or the turn ending of itself): the release
        // stops, and all that is left stays held, never kept for the hub's
        // next turn (B67 follow-up Review 2, P2-B, and its follow-up for any
        // message, not only the hub's own given before). The follower reads
        // the turn's end first ([`settle_after_stop`],
        // [`settle_after_turn_end`]) and releases again with no turn
        // running. So a durable message never begins a turn while a stop
        // settles; what only went into the turn that ended misses it, never
        // carried into one a durable message behind it begins (B112); and
        // the hub's durable own given before ([`answered_already`]), which
        // has no frame to hand it back on, is set aside for a turn that
        // runs, never missing it: met with no turn running, it stops the
        // release however it began.
        let answered = turn_only(thread, &message) && release.answered_already(&message);
        if (running || answered) && !release.turn_running() {
            tracing::info!(%thread, message = %message.id, held = queue.len(), "the turn ended while held messages were given: what is left stays held for the next release");
            release.say_held(queue);
            return Ok(());
        }
        // The hub's durable own given before goes into the turn that runs.
        if answered {
            release.give(&message).await?;
            queue.pop_front();
            tracing::info!(%thread, message = %message.id, "a held message was given");
            release.say_held(queue);
            continue;
        }
        // The hub's own, a question only for this turn, or one sent only for
        // a running turn, goes only into a turn that runs: one whose turn has
        // ended misses it, and starts none (B112: never carried into the next
        // turn).
        if release.goes_only_into_a_turn(&message) {
            let result = if release.turn_running() {
                match release.give(&message).await {
                    Ok(HeldGiven::Now) => {
                        tracing::info!(%thread, message = %message.id, "a held message was given");
                        Some(Ok(()))
                    }
                    // Its frame waits on the engine's verdict.
                    Ok(HeldGiven::Later) => {
                        tracing::info!(%thread, message = %message.id, "a held message was given: the engine's word on it is awaited");
                        None
                    }
                    Err(err) => Some(release.missed(&message, &format!("{err:#}"))),
                }
            } else {
                Some(release.missed(&message, TURN_ENDED))
            };
            queue.pop_front();
            if let Some(result) = result {
                release.answer(&message, result);
            }
            release.say_held(queue);
            continue;
        }
        // The turn has ended and the thread has no token: what is left would
        // begin a turn without the hub's leave. Its frame was answered when
        // it was held, so the hub cannot carry it: it waits for the next
        // turn the hub starts, which brings a token ([`give_kept`]). The turn
        // it was held in ran with no token: one the hub never started, which
        // the engine or the harness began of itself after the token was
        // taken out (a harness on its own account runs without one). While a
        // turn the hub started runs, or anything is held, the token stays.
        // This runs in the thread's own task, the only one that takes the
        // token out, so it cannot go between this look and the give below.
        if release.would_begin_tokenless() {
            tracing::info!(%thread, message = %message.id, held = queue.len(), "the turn ended and the thread has no token to begin another: what is held waits for the hub's next turn");
            release.wait_for_next_turn(queue);
            return Ok(());
        }
        release.give(&message).await?;
        queue.pop_front();
        tracing::info!(%thread, message = %message.id, "a held message was given");
        release.say_held(queue);
    }
    Ok(())
}

/// An action is in progress and the member's message from a channel is held
/// ([`Note::ChannelBypass`]): it goes now, and with it, in the order they
/// came, the durable messages held ahead of it. What only goes into a
/// running turn ([`turn_only`]: the hub's nudge, which B79 counts while it
/// is held behind a hung action, a question only for this turn) stays held
/// until the action has returned, and so does whatever came after the
/// member's message. Each given goes into the ledger of steers the agent
/// has yet to take with its message ([`give_steer`]), so a stop before the
/// agent took it holds it again ([`settle_after_stop`]). One that cannot be
/// given stays held where it was, with what follows it, behind the action
/// ([`after_action_bypass`]). Nothing goes once the thread's foreground left
/// `row`'s chat, nor before the engine has it, and nothing more once the turn
/// begins stopping or the thread is about to leave ([`Bypassed::NotTried`]).
async fn release_action_bypass(node: &Arc<Node>, row: &ThreadRow) -> anyhow::Result<Bypassed> {
    // Nothing goes past a rewind ([`release`]), a member's message from a
    // channel included.
    if crate::checkpoints::rewinding(&row.thread) || crate::checkpoints::rewind_pending(&row.thread) {
        return Ok(Bypassed::Held(!node.threads.held.lock(&row.thread).await.is_empty()));
    }
    let mut queue = node.threads.held.lock(&row.thread).await;
    if queue.is_empty() {
        return Ok(Bypassed::Held(false));
    }
    let Some(last) = queue.iter().rposition(member_on_channel) else {
        return Ok(Bypassed::Held(!queue.is_empty()));
    };
    let going: Vec<MessageRow> = queue.iter().take(last + 1).filter(|message| !turn_only(&row.thread, message)).cloned().collect();
    if going.is_empty() {
        return Ok(Bypassed::Held(true));
    }
    // As in [`release`]. One that could not be read was not refused past the
    // action: it is tried again.
    match goes_into_its_chat(node, row) {
        Ok(true) => {}
        Ok(false) => return Ok(Bypassed::NotTried),
        Err(err) => {
            tracing::warn!(thread = %row.thread, error = %format!("{err:#}"), "whether the thread still runs in this chat could not be read: a message held with the member's message from a channel is tried again");
            return Ok(Bypassed::NotTried);
        }
    }
    release_past_action(&NodeRelease { node, row }, &mut queue, going).await
}

/// [`release_action_bypass`]'s giving of `going`, in order, each out of
/// `queue` once given.
async fn release_past_action<R: Releaser>(release: &R, queue: &mut VecDeque<MessageRow>, going: Vec<MessageRow>) -> anyhow::Result<Bypassed> {
    let thread = release.thread();
    let mut gave = false;
    for message in going {
        // As in [`release_queue`]: not refused, so still to go past an action
        // where the stop is called off, or in the chat the thread moves to.
        if release.stopping() {
            tracing::info!(%thread, message = %message.id, held = queue.len(), "the turn is stopping, or the thread leaving its chat: what was to go past the action stays held");
            if gave {
                release.say_held(queue);
            }
            return Ok(Bypassed::NotTried);
        }
        if let Err(err) = release.give_past_action(&message).await {
            if gave {
                release.say_held(queue);
            }
            return Err(err);
        }
        gave = true;
        queue.retain(|known| known.id != message.id);
        tracing::info!(%thread, message = %message.id, "a held message was given past the action in progress, with the member's message from a channel");
    }
    release.say_held(queue);
    Ok(Bypassed::Held(!queue.is_empty()))
}

/// Watch the engine's own lists: which threads it holds (so one it lost in
/// a crash can be put back) and which are working (so a turn the node did
/// not start itself is still followed).
pub fn watch_engine(node: &Arc<Node>) {
    let lists = node.clone();
    tokio::spawn(async move {
        loop {
            match lists.engine.watch(engine::WATCH_THREADS, json!({ "changes": true })).await {
                Ok(mut frames) => {
                    while let Some(frame) = frames.recv().await {
                        let rows = match &frame {
                            Value::Array(rows) => rows.clone(),
                            other => other.get("changed").and_then(Value::as_array).cloned().unwrap_or_default(),
                        };
                        {
                            let mut known = lists.threads.known.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                            if frame.is_array() {
                                known.clear();
                            }
                            for gone in frame.get("removed").and_then(Value::as_array).into_iter().flatten() {
                                if let Some(id) = gone.as_str() {
                                    known.remove(id);
                                }
                            }
                            for row in &rows {
                                if let Some(id) = row.get("id").and_then(Value::as_str) {
                                    known.insert(id.to_owned());
                                }
                            }
                        }
                        lists.threads.listed_once.store(true, std::sync::atomic::Ordering::Release);
                        lists.threads.listed.notify_waiters();
                    }
                }
                Err(err) => tracing::warn!(error = %err, "could not watch the engine's threads"),
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });

    let sessions = node.clone();
    tokio::spawn(async move {
        loop {
            match sessions.engine.watch(engine::WATCH_SESSIONS, json!({ "changes": true })).await {
                Ok(mut frames) => {
                    while let Some(frame) = frames.recv().await {
                        let rows = match &frame {
                            Value::Array(rows) => rows.clone(),
                            other => other.get("changed").and_then(Value::as_array).cloned().unwrap_or_default(),
                        };
                        let working = |row: &Value| row.get("status").and_then(Value::as_str) == Some("working");
                        let chats: Vec<String> = rows.iter().filter(|row| working(row)).filter_map(|row| row.get("chatId").and_then(Value::as_str)).map(str::to_owned).collect();
                        if chats.is_empty() {
                            continue;
                        }
                        // Waited for, so the next frame is read after it.
                        let of = sessions.clone();
                        let looked = tokio::task::spawn_blocking(move || {
                            for chat in &chats {
                                if let Ok(Some(thread)) = of.store().thread_id_of_chat(chat) {
                                    ensure(&of, &thread);
                                }
                            }
                        });
                        if let Err(err) = looked.await {
                            tracing::warn!(error = %err, "the task following the engine's working sessions stopped");
                        }
                    }
                }
                Err(err) => tracing::warn!(error = %err, "could not watch the engine's sessions"),
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });
}

/// A message the hub sent, as the node kept it: none whose sender cannot
/// be read. Its tags, files and who of a group wrote it, each none or
/// empty where what is kept of them cannot be read.
fn hub_message_of(row: MessageRow) -> Option<HubMessage> {
    let from: MessageFrom = serde_json::from_str(&row.sender).ok()?;
    let mentions = serde_json::from_str(&row.mentions).unwrap_or_default();
    let files = serde_json::from_str(&row.files).unwrap_or_default();
    let via_from = row.via_from.as_deref().and_then(|from| serde_json::from_str(from).ok());
    Some(HubMessage { from, text: row.text, steer: row.steer, mentions, files, via: row.via, in_app: row.in_app, via_from, sender_name: row.sender_name, silent: row.silent, attached: row.attached, turn_id: row.turn_id })
}

/// What the merge asks as it goes. It asks in the middle of a step, where
/// nothing can be awaited, so each look at the store is taken there and then
/// with the worker's other tasks moved off it first ([`aside`]): the wait for
/// the store holds up this thread's list alone, and nothing is read or
/// merged in another order for it.
struct Who<'a> {
    node: &'a Node,
    thread: &'a ThreadId,
    /// The engine's id for the thread.
    chat: &'a str,
}

impl Senders for Who<'_> {
    fn hub_message(&self, id: &str) -> Option<HubMessage> {
        hub_message_of(aside(|| self.node.store().message(self.thread, id)).ok()??)
    }

    fn between_threads(&self, text: &str) -> Option<(String, String)> {
        engine::split_thread_message(text)
    }

    fn hub_speaks_system_message(&self) -> bool {
        self.node.link.hub_speaks_system_message()
    }

    fn thread_of(&self, engine_id: &str) -> Option<ThreadId> {
        if engine_id.is_empty() {
            return None;
        }
        aside(|| self.node.store().thread_id_of_chat(engine_id)).ok().flatten()
    }

    fn starts_a_thread(&self, call: &Value) -> bool {
        engine::starts_a_thread(call)
    }

    fn new_ask(&self) -> pill_proto::AskId {
        self.node.new_id()
    }

    fn asks_leave(&self, questions: &[AskQuestion], origins: &[QuestionOrigin]) -> bool {
        matches!((questions, origins), ([only], [origin]) if engine::asks_leave(*origin, &only.header, &only.text, &only.options))
    }

    fn tool_label(&self, call: &Value) -> Option<String> {
        engine::own_tool_label(call).map(str::to_owned).or_else(|| {
            let tool = crate::tools::tool_of(call)?;
            Some(crate::tools::label_for(&aside(|| self.node.store().tools(self.thread)).unwrap_or_default(), &tool))
        })
    }

    fn cut_why(&self) -> Option<String> {
        self.node.closing.load(std::sync::atomic::Ordering::Acquire).then(|| self.node.stop_why())
    }

    /// Only a stop asked of this thread (an interrupt, the end of its
    /// processes) is a stop. A node the hub stops whole (the hub itself
    /// stopping or restarting, an update) cuts its turns: nobody asked for
    /// them to end, so they are said `Cut` and taken up again once the node
    /// is back (HC-R2 C6), never `Stopped`, which would keep them ended.
    fn stop_asked(&self) -> bool {
        self.node.threads.take_stop_asked(self.thread)
    }

    fn session_started(&self, seq: u64) -> bool {
        self.node.threads.session_started(self.thread, self.chat, seq, || self.node.engine.turn_began_by(self.chat, seq))
    }

    fn asked_since_stop(&self, seq: u64, interrupted: bool) -> Vec<String> {
        self.node.threads.asked_since_stop(self.thread, self.chat, seq, interrupted)
    }

    fn waits_behind_stop(&self, message: &str) -> bool {
        self.node.threads.waits_behind_stop(self.thread, message)
    }

    fn run_grant(&self) -> Option<pill_proto::wire::TurnGrant> {
        crate::grants::active_turn_grant(self.chat)
    }

    /// The row's: each turn's harness and model are written there before its
    /// run is given ([`crate::store::Store::set_turn_settings`]). Not where
    /// the thread's foreground is another chat by now (NH-3): a turn of the
    /// one it left is that harness's own.
    fn runs_on(&self) -> Option<crate::entries::RunsOn> {
        let row = aside(|| self.node.store().thread(self.thread)).ok().flatten().filter(|row| row.chat == self.chat)?;
        Some(crate::entries::RunsOn { harness: row.harness, model: row.model })
    }

    fn integration_of_server(&self, server: &str) -> Option<String> {
        server_integration(&self.node.shared.mcp.servers_of(self.thread), server)
    }

    /// Leave to call one of the hub's tools is not a person's to give at
    /// the harness: the hub decides each call when it arrives. Where the
    /// question says that it is for a tool of the node's own tool server,
    /// the node says yes at once and nobody is asked.
    fn answers_itself(&self, questions: &[AskQuestion], origins: &[QuestionOrigin]) -> Option<Vec<AskAnswer>> {
        // Only an MCP server's own request: a model that writes "pill
        // asks" over a question of its own is asked like any other.
        let ([only], [QuestionOrigin::Mcp]) = (questions, origins) else { return None };
        let (server, _) = engine::tool_server_leave(&only.header, &only.text)?;
        let ours = server == crate::tools::SERVER || (server == pill_proto::cua::CUA_SERVER && self.node.shared.cua.offered());
        (ours && only.options.len() == 2)
            .then(|| vec![AskAnswer { question: only.id.clone(), labels: vec![only.options[0].clone()] }])
    }
}

/// The integration the server a harness calls `server` serves, of those a
/// turn was given: matched by name in any case, a harness's `_` for a `-`
/// (a harness that allows no `-` in a server's name says `better_stack`).
fn server_integration(servers: &[pill_proto::ResolvedMcpServer], server: &str) -> Option<String> {
    let plain = |name: &str| name.trim().to_ascii_lowercase().replace('-', "_");
    let wanted = plain(server);
    if wanted.is_empty() {
        return None;
    }
    servers.iter().find(|given| plain(&given.name) == wanted).and_then(|given| given.integration.clone())
}

/// Whether a journal event begins a turn when none is open.
fn begins_a_turn(event: &Value) -> bool {
    matches!(
        event.get("type").and_then(Value::as_str),
        Some("sessionStarted" | "textDelta" | "reasoningDelta" | "toolCall")
    )
}

/// Where a follower puts a journal event of its thread as it comes
/// ([`journaled`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Journaled {
    /// Held behind the events already waiting for the message that started
    /// their turn.
    Held,
    /// The first event of a turn while none is open: held, at most
    /// [`MESSAGE_FIRST`], for the message that started it.
    HeldFirst,
    /// Into the thread's list at once.
    Merged,
}

/// A journal event of `chat` (the engine's id for `thread`) as its
/// follower reads it, at `at` in its journal: where it goes, from whether
/// events are held already (`holding`), a turn is open, and a message came
/// since the last one.
///
/// A `sessionStarted` says the harness's process is through its setup
/// (Antigravity's ACP handshake, in which it read its sign-in): what it
/// was bound to as it started stands from now on
/// ([`crate::grants::settle_run_grant`]), where the event was written after
/// it was bound (one its last process wrote, read late, settles nothing).
/// Settled as the event comes, never after the hold that keeps a turn's
/// first events back.
fn journaled(chat: &str, thread: &str, at: crate::grants::JournalAt, event: &Value, holding: bool, turn_open: bool, message_since_turn: bool) -> Journaled {
    if event.get("type").and_then(Value::as_str) == Some("sessionStarted") && crate::grants::settle_run_grant(chat, at) {
        tracing::debug!(%thread, "the harness's process is through its setup: the sign-in it was bound to stands");
    }
    if holding {
        Journaled::Held
    } else if !turn_open && !message_since_turn && begins_a_turn(event) {
        Journaled::HeldFirst
    } else {
        Journaled::Merged
    }
}

/// What a follower makes of its thread's journal against where its list
/// read it to ([`journal_restart`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JournalStart {
    /// Read on from where the list was.
    Read,
    /// Removed on purpose, or gone altogether: read the next journal from
    /// its start, in a new era.
    Restart,
    /// Shorter than the list read, with no removal marked: a crash cut its
    /// last events. Read on from where the list was, never again from the
    /// start (that would put the journal in the list twice).
    CutShort(u64),
    /// A removal was marked and never done: the journal is whole. The mark
    /// goes.
    Unmark,
}

/// [`JournalStart`] for a list that read its journal up to `read`, with a
/// removal marked or not (`restarting`, `MergeState::journal_restarting`),
/// and the journal's last event on disk (`tail`,
/// [`crate::engine::Engine::journal_tail`]). One whose end cannot be told
/// changes nothing.
fn journal_restart(read: u64, restarting: bool, tail: Option<Option<u64>>) -> JournalStart {
    match tail {
        None => JournalStart::Read,
        Some(None) if read > 0 || restarting => JournalStart::Restart,
        Some(Some(last)) if last < read && restarting => JournalStart::Restart,
        Some(Some(last)) if last < read => JournalStart::CutShort(last),
        _ if restarting => JournalStart::Unmark,
        _ => JournalStart::Read,
    }
}

/// What woke a follower: a note told its thread, or something of its chat
/// ([`note_first`]).
enum Woken<T> {
    /// A note, or `None` once nothing can tell the thread anything more.
    Note(Option<Note>),
    Chat(T),
}

/// What of a followed chat (or the follower's own clocks) woke it.
enum Chat {
    Frame(Option<Value>),
    Event(Option<(u64, Value)>),
    HoldOver,
    CutDue,
    StateChanged,
    BegunDue,
    Second,
}

/// Waits for a note told the thread or for `chat`, whichever is ready
/// first, a note always first when both are (n1): a note already waiting is
/// taken with `try_recv` before anything is polled (that read is not
/// counted against tokio's per-task budget, which `recv` is, so a spent
/// budget never lets a replayed chat event go ahead of it), and the wait
/// after is biased toward `notes`. `chat` keeps its own sources fair among
/// themselves. One note at a time, in the order told: those behind it stay
/// in `notes`.
async fn note_first<T>(notes: &mut mpsc::UnboundedReceiver<Note>, chat: impl std::future::Future<Output = T>) -> Woken<T> {
    match notes.try_recv() {
        Ok(note) => return Woken::Note(Some(note)),
        Err(mpsc::error::TryRecvError::Disconnected) => return Woken::Note(None),
        Err(mpsc::error::TryRecvError::Empty) => {}
    }
    tokio::select! {
        biased;
        note = notes.recv() => Woken::Note(note),
        woke = chat => Woken::Chat(woke),
    }
}

/// Whether a journal event is an end that ends no turn when none is open:
/// a bare `done{interrupted}`, saying nothing went wrong (what retiring a
/// parked process wrote, #42815). An interrupted end that says why (an
/// engine restart's), and any other event, is not.
pub(crate) fn ends_no_turn(event: &Value) -> bool {
    event.get("type").and_then(Value::as_str) == Some("done")
        && event.get("status").and_then(Value::as_str) == Some("interrupted")
        && event.get("error").and_then(Value::as_str).is_none_or(|error| error.trim().is_empty())
}

/// What a follower has read of its chat and not merged into the list yet.
///
/// The transcript and the journal come apart: a figure read at a restart
/// may be that of a harness whose `sessionStarted` is still unread, and
/// measured against the last harness's it would be taken for a compaction;
/// a fresh session read before the compaction the session before it said
/// would leave that one waiting, to take the fresh session's first figure
/// for what it left. So what a frame says of the context waits for the
/// journal to be read as far as it goes.
#[derive(Default)]
pub(crate) struct Unmerged {
    /// The first events of a turn, held for the message that started it
    /// ([`MESSAGE_FIRST`]).
    pub(crate) events: VecDeque<(u64, Value)>,
    /// Steers accepted while they wait: they go in after that message, with
    /// those events.
    pub(crate) steers: VecDeque<String>,
    /// The context figure the transcript last carried, the newest alone.
    figure: Option<Value>,
    /// The transcript said a fresh session began (a `null` figure), and
    /// where in the journal that was.
    fresh: Option<engine::FreshAt>,
}

impl Unmerged {
    /// Takes what a transcript frame says of the context out of it, to
    /// wait. `fresh_at` is the journal's word as the frame is read
    /// ([`engine::Journal::fresh_at`]). With nothing unread, a `null` stays
    /// in its frame, unless one waits already: every frame says it again
    /// until there is a figure, the one bringing the message that held
    /// events wait for too. A figure that waited was the session's before.
    pub(crate) fn frame(&mut self, frame: &mut Value, fresh_at: Option<engine::FreshAt>) {
        match frame.get("contextUsage") {
            Some(Value::Object(_)) => self.figure = frame.as_object_mut().and_then(|frame| frame.remove("contextUsage")),
            Some(Value::Null) => {
                self.figure = None;
                self.fresh = self.fresh.or(fresh_at);
                if self.fresh.is_some()
                    && let Some(frame) = frame.as_object_mut()
                {
                    frame.remove("contextUsage");
                }
            }
            _ => {}
        }
    }

    /// Merges a journal event, a fresh session that began just before it
    /// first.
    pub(crate) fn event(&mut self, merge: &mut Merge, seq: u64, event: &Value, now: i64, who: &dyn Senders) {
        if matches!(self.fresh, Some(engine::FreshAt::Before(at)) if seq >= at) {
            self.fresh = None;
            merge.forget_context();
        }
        merge.journal(seq, event, now, who);
    }

    /// Merges what waited, unless a turn's first events still wait for
    /// their message (`holding`): those events, the steers after them, then
    /// what the transcript said of the context once what the journal
    /// already held is read (`caught_up`). Whether anything was merged.
    pub(crate) fn settle(&mut self, merge: &mut Merge, caught_up: bool, holding: bool, now: i64, who: &dyn Senders) -> bool {
        let due = caught_up && (self.figure.is_some() || self.fresh.is_some());
        if holding || (self.events.is_empty() && self.steers.is_empty() && !due) {
            return false;
        }
        while let Some((seq, event)) = self.events.pop_front() {
            self.event(merge, seq, &event, now, who);
        }
        while let Some(message) = self.steers.pop_front() {
            merge.steered(&message, now, who);
        }
        if due {
            if self.fresh.take().is_some() {
                merge.forget_context();
            }
            if let Some(usage) = self.figure.take() {
                merge.context_usage(&usage, now);
            }
        }
        true
    }
}

/// What a thread's follower knows of the messages held for it, told once as
/// each was held: handed on to the follower of the chat the thread's
/// foreground moved to, or they would wait there unlooked at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct HeldOver {
    /// A message is held for the thread ([`Note::Held`]).
    holding: bool,
    /// What is held has the member's message from a channel in it, to go past
    /// an action in progress ([`Note::ChannelBypass`]).
    channel_bypass: bool,
}

impl HeldOver {
    /// Takes in what a follower that has ended was told is held and never
    /// read, and says whether there was any. `notes` closes first, so whatever
    /// is told the thread from here goes to another follower ([`note`]).
    fn left_unread(&mut self, mut notes: mpsc::UnboundedReceiver<Note>) -> bool {
        notes.close();
        let mut unread = false;
        while let Ok(note) = notes.try_recv() {
            let on_channel = matches!(note, Note::ChannelBypass);
            if on_channel || matches!(note, Note::Held) {
                unread = true;
                self.holding = true;
                self.channel_bypass |= on_channel;
            }
        }
        unread
    }
}

/// What one pass of a thread's follower adds to its list, to be kept.
struct Pass {
    /// Each piece's number, when it was made, and its frame in JSON.
    pieces: Vec<(u64, i64, String)>,
    seen: Vec<String>,
    arrived: Vec<String>,
    answered: Vec<String>,
    showed: Vec<String>,
    state: String,
    /// The turn that ended in it was cut under its harness.
    cut: bool,
}

/// Keeps `pass` ([`crate::store::Store::append_following`]), and returns once
/// it is kept. All of it on the runtime's blocking threads, the wait for the
/// store included: another write can hold the store for seconds on a slow
/// disk, and a worker that waited for it would hold up the node's heartbeats
/// and every other thread's task.
async fn keep_pass(node: &Arc<Node>, thread: &ThreadId, chat: &str, pass: Pass) -> anyhow::Result<()> {
    let (node, thread, chat) = (node.clone(), thread.clone(), chat.to_owned());
    tokio::task::spawn_blocking(move || {
        let store = node.store();
        // First: what a stop in between leaves unkept is read again, and
        // says so again. Failed, the agent is told of its ended work twice,
        // never not at all.
        if !pass.showed.is_empty()
            && let Err(err) = store.ended_work_shown(&thread, &pass.showed)
        {
            tracing::warn!(%thread, error = %err, "the background work a turn was told ended is still noted: its next turn is told again");
        }
        store.append_following(&thread, Some(&chat), &pass.pieces, &pass.seen, &pass.arrived, &pass.answered, &pass.state)?;
        // A turn cut under its harness is run again when the hub asks for
        // it again; one that ran to its end or was stopped never is.
        if pass.cut {
            for message in &pass.answered {
                store.turn_cut(&thread, message)?;
            }
        }
        Ok(())
    })
    .await?
}

/// Asks `ask` of the node's store on the runtime's blocking threads, the wait
/// for the store included ([`keep_pass`] says why), and returns once it is
/// answered. `Err` only where `ask` panicked: it ends the follower, as it
/// would have on a worker.
async fn on_store<T: Send + 'static>(node: &Arc<Node>, ask: impl FnOnce(&Node) -> T + Send + 'static) -> anyhow::Result<T> {
    let node = node.clone();
    Ok(tokio::task::spawn_blocking(move || ask(&node)).await?)
}

/// Takes out the token of a thread whose turn is over, unless a message of it
/// is still to start a turn, the engine runs one (looked at again after the
/// wait for the store), or a message is being given, or was a moment ago: it
/// may begin a turn the engine does not show yet. Whether it was taken out.
fn clear_token_at_rest(node: &Node, thread: &ThreadId, chat: &str) -> anyhow::Result<bool> {
    if node.store().has_turn_to_run(thread)? || node.engine.turn_running(chat) {
        return Ok(false);
    }
    node.threads.clear_token_unless_giving(thread, || node.store().clear_token(thread))
}

/// Where a thread's list stands as its follower starts, from its row's
/// `merge`, told first of a journal removed since; and the messages in it.
fn list_as_kept(node: &Node, thread: &ThreadId, chat: &str, merge: &str) -> anyhow::Result<(MergeState, HashSet<String>)> {
    let mut state: MergeState = serde_json::from_str(merge).unwrap_or_default();
    // The retention sweep removed the journal and stopped before telling
    // the list (or the journal is gone altogether): its next events are
    // numbered from one again, and would be passed over as read. The list
    // reads it from its start, in a new era.
    match journal_restart(state.journal, state.journal_restarting, node.engine.journal_tail(chat)) {
        JournalStart::Read => {}
        JournalStart::Restart => match node.store().restart_journal(thread) {
            Ok(true) => {
                tracing::warn!(%thread, read = state.journal, "the thread's journal was removed: it is read again from its start");
                state.journal = 0;
                state.journal_era += 1;
                state.journal_restarting = false;
            }
            Ok(false) => {}
            Err(err) => tracing::warn!(%thread, error = %err, "the thread's journal was removed, and its list could not be told"),
        },
        JournalStart::CutShort(last) => {
            tracing::warn!(%thread, read = state.journal, last, "the thread's journal ends before what its list read (a crash cut it): read on from where the list was");
        }
        JournalStart::Unmark => match node.store().cancel_journal_restart(thread) {
            Ok(()) => state.journal_restarting = false,
            Err(err) => tracing::warn!(%thread, error = %err, "a journal removal that never happened could not be unmarked"),
        },
    }
    Ok((state, node.store().seen(thread)?))
}

/// One thread, for as long as it is live.
/// Follows `row`'s chat until its thread settles, or its foreground moves to
/// another chat ([`Note::Rechat`]): true then, for the caller to follow it
/// there. `held`: what is held for the thread, as the follower of the chat
/// before left it, and as this one does, failing included.
async fn follow(node: &Arc<Node>, row: ThreadRow, notes: &mut mpsc::UnboundedReceiver<Note>, held: &mut HeldOver) -> anyhow::Result<bool> {
    let HeldOver { holding, channel_bypass } = held;
    let thread = row.thread.clone();
    let chat = row.chat.clone();
    let who = Who { node, thread: &thread, chat: &chat };
    let (state, seen) = on_store(node, {
        let (thread, chat, merge) = (thread.clone(), chat.clone(), row.merge.clone());
        move |node| list_as_kept(node, &thread, &chat, &merge)
    })
    .await??;
    let mut merge = Merge::new(thread.clone(), row.parent.clone(), state, seen);

    let mut transcript = node.engine.watch(engine::WATCH_TRANSCRIPT, json!({ "chatId": chat })).await?;
    // The transcript is read first, so a message that started a turn is in
    // the list before anything of the turn.
    // The context figure the transcript last carried: every frame carries
    // it, and one that changes it is the agent's progress.
    let mut usage_seen: Option<Value> = None;
    // What is read and not merged yet.
    let mut unmerged = Unmerged::default();
    let mut spoken = crate::tool_keys::Spoken::default();
    // Opened before the transcript is read, and read only after it: what
    // the journal already holds unread is looked at with the list as it
    // stood before the message the transcript brings is waiting.
    let mut journal = node.engine.journal(&chat, merge.state().journal)?;
    // The bare `done{interrupted}` an engine before #42815 wrote as it
    // retired a parked process, unread when no follower ran: read after the
    // message the transcript brings, it ended that message's turn before
    // it began, as cut off. With no turn open, nothing waiting, nothing
    // gone wrong and no stop asked, such leading ends end nothing: passed
    // over, up to the first event that is anything else.
    if !merge.turn_open()
        && merge.state().waiting.is_empty()
        && merge.state().error.is_none()
        && !node.threads.stop_pending(&thread)
        && let Some(seq) = journal.pass_over_leading(ends_no_turn)
    {
        tracing::info!(%thread, through = seq, "passed over a retired process's end, which ends no turn");
        merge.pass_journal(seq);
    }
    if let Ok(Some(mut frame)) = tokio::time::timeout(Duration::from_secs(2), transcript.recv()).await {
        usage_seen = frame.get("contextUsage").cloned();
        unmerged.frame(&mut frame, journal.fresh_at());
        merge.transcript(&frame, now_ms(), &who);
    }
    on_store(node, {
        let thread = thread.clone();
        move |node| node.store().set_live(&thread, true)
    })
    .await??;
    // What the thread's runs used outside the gateway, and its sessions.
    let mut run_seen = crate::run_usage::Seen::in_era(merge.state().journal_era);

    let mut hold_until: Option<Instant> = None;
    let mut cut_at: Option<Instant> = None;
    let mut message_since_turn = false;
    let mut last_progress = Instant::now();
    let mut last_progress_ms = now_ms();
    // When the engine last wrote to the thread's journal: what background
    // agents do comes there, and nothing else (a helper's beat) counts.
    let mut last_journal = Instant::now();
    let mut quiet_told = 0u64;
    let mut helpers_running: HashSet<ThreadId> = HashSet::new();
    // Its state as the hub was last told: whether a turn runs, whether its
    // harness holds model work (the token, `holds_work`), and whether it
    // holds any background work at all (auto-settle, `holds_background`).
    let mut live: Option<(LiveState, bool, bool)> = None;
    let mut asleep_since: Option<Instant> = None;
    // Since when the engine has run no turn in the thread, as last seen.
    let mut engine_idle = EngineIdle::default();
    // `holding`: a message is held for the thread, told by a note, or to the
    // follower of the chat its foreground left. One kept from before a restart
    // of the node is given again by the node's start, not from here.
    //
    // `channel_bypass`: what is held has the member's message from a channel
    // in it ([`Note::ChannelBypass`]): it goes even while an action is in
    // progress ([`release_action_bypass`]).
    //
    // When what the thread handed back was last said again ([`resay_returned`]).
    let mut returned_said = Instant::now();
    // When to see whether the thread's token can go.
    let mut token_check: Option<Instant> = (!merge.turn_open()).then(|| Instant::now() + TOKEN_KEPT);
    let mut second = tokio::time::interval(Duration::from_secs(1));
    second.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // The engine's word that the thread's state may have changed (its run's
    // status, or the model work its harness holds): the state below is said
    // to the hub at once, not at the next second. A wake turn's first request
    // comes some 60 ms after it begins.
    let mut state_changed = node.engine.watch_state(&chat);
    let far = Duration::from_secs(3600);
    // Stopped for the thread's foreground moving to another chat.
    let mut rechat = false;
    // How the last turn read here ended: cut, where it was let go unbegun.
    let mut last_end: Option<TurnEnd> = None;
    // Steers that begin a turn, or may, whose start is not said yet; and
    // whether they are looked at again at once, a turn's end kept first.
    let mut given: Vec<TurnGiven> = Vec::new();
    let mut given_again = false;

    loop {
        let mut progressed = false;
        // The messages of a turn that never began, ended in this pass, whose
        // rows say so already.
        let mut marked = Vec::new();
        // A note told the thread is taken before anything more of its chat
        // ([`note_first`]): one waiting when its follower starts (a fresh
        // follower, or one going on in the chat rapid `A→B→C` moves left it
        // in) or told while it waits is never passed by the chat's
        // `sessionStarted` or the subagents it starts, whatever else is
        // ready in the same poll; the chat's own sources stay fair among
        // themselves. One note at a time: what is told after a `Rechat` stays
        // in `notes` for the follower of the chat it moved to (n1).
        let woken = note_first(notes, async {
            tokio::select! {
                frame = transcript.recv() => Chat::Frame(frame),
                event = journal.next() => Chat::Event(event),
                _ = tokio::time::sleep_until(hold_until.unwrap_or_else(|| Instant::now() + far)), if hold_until.is_some() => Chat::HoldOver,
                _ = tokio::time::sleep_until(cut_at.unwrap_or_else(|| Instant::now() + far)), if cut_at.is_some() => Chat::CutDue,
                Ok(()) = state_changed.changed() => Chat::StateChanged,
                _ = tokio::time::sleep(if given_again { Duration::ZERO } else { BEGUN_LOOKED_EVERY }), if given_again || given.iter().any(|given| given.looked_for(merge.turn_open())) => Chat::BegunDue,
                _ = second.tick() => Chat::Second,
            }
        })
        .await;
        match woken {
            Woken::Chat(Chat::Frame(frame)) => {
                let Some(mut frame) = frame else { break };
                // A steer the node gave, written to the transcript as it
                // was given (past a hung action, say), is nothing the agent
                // did: it never restarts the turn's quiet count (B79).
                let steer_only = merge.turn_open() && is_steer_only_transcript(node, &thread, &frame, usage_seen.as_ref());
                usage_seen = frame.get("contextUsage").cloned();
                unmerged.frame(&mut frame, journal.fresh_at());
                merge.transcript(&frame, now_ms(), &who);
                progressed = !steer_only;
            }
            Woken::Chat(Chat::Event(event)) => {
                let Some((seq, event)) = event else { break };
                progressed = true;
                last_journal = Instant::now();
                // The agent took a steer given its turn (its own word, never
                // a subagent's, which comes wrapped): the one it names, else
                // the oldest.
                if event.get("type").and_then(Value::as_str) == Some("steered") {
                    let message_id = event.get("messageId").and_then(Value::as_str);
                    untaken_confirmed(node, &thread, message_id);
                }
                let at = crate::grants::JournalAt { era: merge.state().journal_era, seq };
                let placed = journaled(&chat, thread.as_str(), at, &event, hold_until.is_some(), merge.turn_open(), message_since_turn);
                crate::run_usage::journal_event(node, &row, &mut run_seen, seq, &event);
                match placed {
                    Journaled::Held => unmerged.events.push_back((seq, event)),
                    Journaled::HeldFirst => {
                        unmerged.events.push_back((seq, event));
                        hold_until = Some(Instant::now() + MESSAGE_FIRST);
                    }
                    Journaled::Merged => unmerged.event(&mut merge, seq, &event, now_ms(), &who),
                }
            }
            Woken::Chat(Chat::HoldOver) => {
                hold_until = None;
            }
            Woken::Chat(Chat::CutDue) => {
                merge.flush_due_traces(now_ms());
                merge.flush_text();
                cut_at = None;
            }
            Woken::Note(note) => {
                match note {
                    Some(Note::Helper { helper, state }) => {
                        if state == Progress::Running {
                            helpers_running.insert(helper.clone());
                        } else {
                            helpers_running.remove(&helper);
                        }
                        merge.helper(&helper, state, now_ms());
                    }
                    Some(Note::NotStarted { text }) => merge.not_started(&text),
                    Some(Note::Held) => *holding = true,
                    Some(Note::ChannelBypass) => {
                        *holding = true;
                        *channel_bypass = true;
                    }
                    Some(Note::NeverBegan { message, why, turn_id, let_go, marked: said }) => {
                        // Not while the engine runs a turn, or events of one
                        // are still waiting to be read: that turn ends itself.
                        if hold_until.is_none() && unmerged.events.is_empty() && !node.engine.turn_running(&chat) {
                            let cut = why.is_none();
                            let ended = match why {
                                // Every message cut is answered in its row by
                                // now. One whose turn is still to end was
                                // asked for again, and a start gave it, or is
                                // on its way to, whether or not its row says
                                // so yet; or it is cut by itself still
                                // ([`crate::drive::StartsUnderway`]).
                                None => {
                                    let to_end = |asked: &str| aside(|| node.store().turn_to_end(&thread, asked)).unwrap_or(false);
                                    let starts = &node.shared.starts_underway;
                                    let coming = starts.comes_after(&thread, &message, turn_id.as_ref(), || to_end(&message));
                                    merge.cut_unbegun(&message, NEVER_BEGAN, now_ms(), &who, turn_id, |asked| if asked == message { coming } else { starts.on_its_way(&thread, asked, || to_end(asked)) })
                                }
                                Some(why) if let_go => merge.let_go_refused(&message, &why, now_ms(), &who, turn_id),
                                Some(why) => merge.never_began(&message, &why, TurnEnd::Failed, now_ms(), &who, turn_id),
                            };
                            if ended {
                                tracing::warn!(%thread, %message, cut, "a turn that was asked for never began: ended");
                                marked = said;
                            }
                        } else if why.is_some() {
                            // Let go, it is over already: the turn that
                            // runs never ends in its name. One that names
                            // none is never the named turn that waits.
                            let let_go = let_go || turn_id.is_none();
                            merge.refused_behind(&message, turn_id, let_go);
                        }
                    }
                    Some(Note::AnsweredAlready { message, turn_id }) => {
                        if hold_until.is_some() || !unmerged.events.is_empty() || node.engine.turn_running(&chat) {
                            merge.ends_for(&message, turn_id);
                        } else if merge.answered_already(&message, now_ms(), turn_id) {
                            tracing::info!(%thread, %message, "a turn asked again for a message already answered: ended, nothing run again");
                        }
                    }
                    Some(Note::TurnWaits { message, turn_id }) => merge.note_waiting_turn(&message, turn_id, &who),
                    Some(Note::TurnNow { message, was, now }) => {
                        if merge.turn_now(&message, was.as_ref(), now.clone()) {
                            // Its turn ended as the hub asked for it again. What
                            // is still to be read opens a turn that ends for it;
                            // with nothing, it is ended here, as one asked for
                            // after its end is: every end read so far is kept.
                            if hold_until.is_some() || !unmerged.events.is_empty() || node.engine.turn_running(&chat) {
                                merge.ends_for(&message, Some(now));
                            } else if aside(|| node.store().may_run_again(&thread, &message)).unwrap_or(false) {
                                merge.cut_already(&message, NEVER_BEGAN, now_ms(), Some(now));
                            } else {
                                merge.answered_already(&message, now_ms(), Some(now));
                            }
                            tracing::info!(%thread, %message, "a turn asked again for a message whose turn was just ending: nothing run again");
                        }
                    }
                    Some(Note::TurnGone { message, turn_id }) => {
                        match turn_id {
                            Some(turn_id) => merge.turn_gone(&message, &turn_id),
                            None => merge.unnamed_turn_gone(&message),
                        }
                        // Let go unbegun, by a stop say: no end of it is to be
                        // read, and what was kept for it starts nothing, as
                        // after a turn that was cut.
                        last_end = Some(TurnEnd::Cut);
                    }
                    Some(Note::Look) => {
                        if !merge.turn_open() {
                            token_check = Some(Instant::now() + TOKEN_KEPT);
                        }
                    }
                    Some(Note::External { key, open, entry }) => merge.external_entry(&key, open, *entry, now_ms()),
                    Some(Note::Steered { message }) => {
                        if hold_until.is_some() {
                            unmerged.steers.push_back(message);
                        } else {
                            // Not progress of the turn's: a steer sent during a
                            // hung command never keeps it from being said quiet.
                            merge.steered(&message, now_ms(), &who);
                        }
                    }
                    // One given in a chat the thread has left since is not
                    // this list's to say.
                    Some(Note::TurnGiven(turn)) => {
                        if turn.chat == chat {
                            note_given(&mut given, turn);
                        }
                    }
                    Some(Note::Cua { key, open, entry }) => merge.external_entry(&key, open, *entry, now_ms()),
                    Some(Note::Rechat { from, to, drains }) => {
                        // Subagents of a chat left draining work on there:
                        // the new chat's session never ends them, their
                        // drain's end does (NH-3). Marked whichever chat
                        // this list follows (one started on the new chat
                        // already too), and committed with this pass.
                        merge.rechat_returned(&from, drains, &to);
                        // Lets go only once the chat it follows is no longer
                        // the thread's: a note left from before is passed
                        // over. What it holds is flushed and committed below
                        // with this pass, before it lets go (Review 1 M5).
                        let moved = on_store(node, {
                            let (thread, chat) = (thread.clone(), chat.clone());
                            move |node| node.store().thread(&thread).ok().flatten().is_some_and(|now| now.chat != chat)
                        });
                        if moved.await? {
                            merge.flush_due_traces(now_ms());
                            merge.flush_text();
                            rechat = true;
                        }
                    }
                    Some(Note::DrainEnded { chat: drained, finished }) => {
                        let state = if finished { ActionState::Done } else { ActionState::Failed };
                        merge.settle_drained(&drained, drained == chat, state, now_ms());
                    }
                    None => break,
                }
            }
            Woken::Chat(Chat::StateChanged) => {
                state_changed.borrow_and_update();
            }
            Woken::Chat(Chat::BegunDue) => {}
            Woken::Chat(Chat::Second) => {
                merge.close_returned(now_ms(), RETURN_GRACE_MS);
                // What it handed back that the hub has not taken (it could
                // not, for a passing reason) is said again now and then.
                if returned_said.elapsed() >= RETURNED_SAID_AGAIN {
                    returned_said = Instant::now();
                    resay_returned(node, &thread).await;
                }
                // A turn the list shows as open, with no process and no turn
                // in the engine: its end was never written. Close it.
                if merge.turn_open()
                    && hold_until.is_none()
                    && last_progress.elapsed() >= LOST_TURN
                    && !node.engine.turn_running(&chat)
                    && !node.engine.has_process(&chat)
                {
                    merge.end_cut_turn(now_ms());
                    // Its process is gone: the next one is bound afresh.
                    crate::grants::forget_started(&chat);
                }
                // Its process lives on, idle, and the turn never ended in the
                // list: a warm harness's turn that ended without the end the
                // node reads. Nothing else would ever close it.
                let engine_running = node.engine.turn_running(&chat);
                let idle = engine_idle.second(engine_running, Instant::now());
                // A background agent still said working once its process is
                // gone (or holds no such work) can never say its own end.
                let lost = lost_background(
                    merge.background_running(),
                    merge.turn_open(),
                    hold_until.is_none() && unmerged.events.is_empty(),
                    engine_running,
                    node.engine.has_process(&chat),
                    node.engine.holds_model_work(&chat),
                    last_journal.elapsed(),
                );
                if let Some(state) = lost
                    && merge.close_background(state, now_ms())
                {
                    tracing::warn!(%thread, ?state, "a background agent with nothing left to end it: said ended");
                }
                let nothing_held = hold_until.is_none() && unmerged.events.is_empty() && helpers_running.is_empty() && !merge.has_open_ask();
                if lost_warm_turn(merge.turn_open(), nothing_held, node.engine.has_process(&chat), last_progress.elapsed(), idle) {
                    tracing::warn!(%thread, "a turn its warm process left open with no end: ended");
                    merge.end_lost_turn(now_ms(), node.engine.completed_turn_at(&chat));
                }
                // A thread waiting on its helper is not quiet while the helper
                // works, nor is one that waits for an answer to what it asked.
                if !helpers_running.is_empty() || merge.has_open_ask() {
                    last_progress = Instant::now();
                    last_progress_ms = now_ms();
                }
                // The turn is done and nothing is bringing it back: the
                // token is kept no longer.
                if token_check.is_some_and(|at| Instant::now() >= at) {
                    let at_rest = !*holding && !merge.turn_open() && !node.engine.turn_running(&chat);
                    let cleared = at_rest
                        && on_store(node, {
                            let (thread, chat) = (thread.clone(), chat.clone());
                            move |node| clear_token_at_rest(node, &thread, &chat)
                        })
                        .await??;
                    token_check = (!cleared).then(|| Instant::now() + TOKEN_KEPT);
                }
                let limit = node.threads.quiet_after(&thread).or(row.quiet_after_ms).or(node.shared.settings().quiet_after_ms);
                if let (true, Some(limit)) = (merge.turn_open(), limit.filter(|ms| *ms > 0)) {
                    let quiet_ms = last_progress.elapsed().as_millis() as u64;
                    let times = quiet_ms / limit;
                    if times > quiet_told {
                        quiet_told = times;
                        node.link.send(NodeFrame::Quiet(QuietFrame {
                            thread: thread.clone(),
                            since: last_progress_ms,
                            quiet_ms,
                            last_seq: merge.state().seq,
                        }));
                    }
                }
            }
        }

        // Never past events still held for their message: they open the turn.
        // Nor with a turn's end just read: that is kept and settled first, on
        // its own, and they are looked at again right after.
        given_again = !given.is_empty() && merge.end_untaken();
        if !given.is_empty() && !given_again && hold_until.is_none() && unmerged.events.is_empty() {
            progressed |= begin_given(&mut given, &mut merge, now_ms(), &who, |command| node.engine.steer_began_live(&chat, command), || node.engine.turn_running(&chat), |message| node.engine.steer_prompted(&chat, message));
        }

        if progressed {
            last_progress = Instant::now();
            last_progress_ms = now_ms();
            quiet_told = 0;
        }

        for (request, answers) in merge.take_own_answers() {
            tracing::info!(%thread, "leave to call one of the hub's tools: given by the node, the hub decides the call");
            if let Err(err) = crate::drive::respond(node, &chat, &request, &answers).await {
                tracing::warn!(%thread, error = %err, "could not give leave to call one of the hub's tools");
            }
        }

        // A message has reached the list, or the wait for one is over: the
        // events of the turn it started follow it. A steer the node put in
        // the list itself is no such message: the transcript has not shown
        // it, nor the message that started the turn.
        let mut batch = merge.take();
        // Seen to already by whoever saw it refused or cut
        // ([`Note::NeverBegan`]): asked for again since, or before, its row is
        // the newer turn's by now, and marked answered here it would never be
        // run.
        if let Some(batch) = batch.as_mut().filter(|_| !marked.is_empty()) {
            batch.answered.retain(|answered| !marked.contains(answered));
        }
        if batch.as_ref().is_some_and(|b| !b.arrived.is_empty()) {
            message_since_turn = true;
            hold_until = None;
        }
        if unmerged.settle(&mut merge, journal.caught_up(), hold_until.is_some(), now_ms(), &who) {
            // Kept as one batch with whatever came just before it.
            if let Some(more) = merge.take() {
                batch = Some(match batch {
                    Some(mut first) => {
                        first.pieces.extend(more.pieces);
                        first.seen.extend(more.seen);
                        first.arrived.extend(more.arrived);
                        first.answered.extend(more.answered);
                        first.showed.extend(more.showed);
                        first.state = more.state;
                        first.turn_started |= more.turn_started;
                        first.turn_ended = more.turn_ended.or(first.turn_ended);
                        first.turn_end = more.turn_end.or(first.turn_end);
                        if more.turn_ended.is_some() {
                            first.turn_error = more.turn_error;
                            first.turn_began = more.turn_began;
                            first.turn_stop_asked = more.turn_stop_asked;
                            first.next_asked = more.next_asked;
                        }
                        first.context = more.context.or(first.context);
                        first
                    }
                    None => more,
                });
            }
        }
        if let Some(batch) = batch {
            // Where the turn ended: its end's own piece, never a later turn's
            // that the same batch holds.
            let ended_at = batch.pieces.iter().find(|piece| matches!(piece.turn, Some(pill_proto::wire::TurnMark::Ended { .. }))).map(|piece| piece.seq).or_else(|| serde_json::from_str::<crate::entries::MergeState>(&batch.state).ok().map(|state| state.seq));
            // Never with the thread's own tools key in them.
            let scrub = node.store().tools_key_scrub(&thread);
            let mut pieces = Vec::with_capacity(batch.pieces.len());
            for piece in batch.pieces {
                let (seq, at) = (piece.seq, piece.at);
                pieces.push((seq, at, crate::tool_keys::entry_json(piece, scrub.as_deref(), &mut spoken)?));
            }
            // Waited for before anything more is read of the chat, so what the
            // thread's list holds is kept in the order it was made.
            let cut = batch.turn_end == Some(TurnEnd::Cut);
            keep_pass(node, &thread, &chat, Pass { pieces, seen: batch.seen, arrived: batch.arrived, answered: batch.answered, showed: batch.showed, state: batch.state, cut }).await?;
            node.link.wake();
            if let Some((used, limit)) = batch.context {
                node.link.context(ContextFrame { thread: thread.clone(), used, limit, at: now_ms() });
            }
            // A turn begun by the node or the harness itself is in its
            // checkout from now, for what other threads do there.
            if batch.turn_started {
                crate::checkpoints::turn_began(node, &row);
            }
            if batch.turn_started || batch.turn_ended.is_some() {
                message_since_turn = false;
                // Its idle is counted afresh: a message a short turn left
                // untaken past an action gets the whole grace before it is
                // held again (`hold_untaken`), never none.
                engine_idle.turn_edge();
            }
            if batch.turn_ended.is_some() {
                last_end = batch.turn_end;
                // What a turn that is over held for the member's message
                // from a channel is never let past a later turn's action.
                *channel_bypass = false;
                crate::helpers::turn_ended(node, &thread);
                // A credit for resets of fresh sessions told their tools'
                // note goes with the turn that held it (Wave 12A), its
                // resets now kept in the merge state above.
                node.shared.end_lazy_note_credit(&thread);
                // A Codex Security hosted scan's sealed runs, told to the hub.
                crate::codex_security_scan::turn_ended(node, &row);
                // The turn's `post` checkpoint, where its `pre` was taken. Once
                // the next turn was asked for, the one open is that turn's.
                if !batch.next_asked {
                    crate::checkpoints::post_turn(&row, ended_at.unwrap_or(0));
                }
                // A turn that ended with no action: what it freed begins the next.
                Threads::flag(&node.threads.kept_for_step, &thread, false);
            }
            // A harness that crashed (HC-R2 C4), or a turn cut under it
            // while the node runs on: what it left running is reaped, and
            // after an out-of-memory kill idle warm sessions are let go,
            // before the hub takes the thread up again.
            if batch.turn_ended.is_some() {
                after_crash(node, &row, TurnEnded { end: batch.turn_end, error: batch.turn_error.as_deref(), began: batch.turn_began, stop_asked: batch.turn_stop_asked });
            }
            if matches!(batch.turn_end, Some(TurnEnd::Stopped | TurnEnd::Cut)) {
                *holding = settle_after_stop(node, &row).await;
                // The hub started its next turn before this end was read:
                // what is kept is for that one, as it would have been.
                if batch.next_asked {
                    give_kept(node, &row).await;
                }
            } else {
                if batch.turn_end == Some(TurnEnd::Failed) {
                    // The engine gives its queue at once after a failed turn too.
                    drop_stale_hub_rows(node, &row).await;
                }
                // However else it ended, what was only for it goes now,
                // before what is held is given: never kept for a next turn.
                if batch.turn_ended.is_some() && settle_after_turn_end(node, &row, batch.turn_end).await {
                    *holding = true;
                }
            }
            if batch.turn_ended.is_some() {
                token_check = Some(Instant::now() + TOKEN_KEPT);
            }
            if let (Some(outcome), Some(parent)) = (batch.turn_ended, &row.parent) {
                let state = if outcome == TurnOutcome::Completed { Progress::Done } else { Progress::Failed };
                note(node, parent, Note::Helper { helper: thread.clone(), state });
            }
        }
        // Streaming text, or a subagent's progress, is said at the next cut;
        // a subagent's streamed words held back (carried at most once a
        // second) at the end of their second, with no event to carry them.
        let words_at = merge.next_trace_flush().map(|at| Instant::now() + Duration::from_millis(at.saturating_sub(now_ms()).max(0) as u64));
        if merge.has_text_waiting() || merge.has_progress_waiting() {
            let at = *cut_at.get_or_insert_with(|| Instant::now() + TEXT_PIECE);
            cut_at = Some(words_at.map_or(at, |words| words.min(at)));
        } else {
            cut_at = words_at;
        }

        // Work its harness holds in the background that asks models with the
        // thread's token (agents of its own, a wake turn that is due), so the
        // hub keeps that open while it lasts: said whenever it changes, read
        // again at least each second. Shells left running ask no model and
        // never count. Read before the run state: the engine shows a wake
        // turn working before it lets the wake's hold go, so read in this
        // order a hand-over never tears into one idle frame with no work.
        let model_work = node.engine.holds_model_work(&chat);
        let now_state = if merge.turn_open() || node.engine.turn_running(&chat) {
            LiveState::Running
        } else if node.engine.has_process(&chat) {
            LiveState::Warm
        } else {
            LiveState::Asleep
        };
        let holds_work = now_state != LiveState::Asleep && model_work;
        // Any background work at all (shells and commands left running too)
        // keeps a thread from being auto-settled. With no process, none runs.
        let holds_background = now_state != LiveState::Asleep && node.engine.holds_work(&chat);
        if live != Some((now_state, holds_work, holds_background)) {
            live = Some((now_state, holds_work, holds_background));
            node.link.state(StateFrame { thread: thread.clone(), state: now_state, at: now_ms(), last_seq: merge.state().seq, holds_work, holds_background });
        }
        // A held message goes when the action in progress has returned. If
        // the turn has ended instead, it starts the next one.
        Threads::flag(&node.threads.busy, &thread, merge.action_in_progress());
        // The turn that freed what was kept may be over, its end read, before
        // it was freed ([`give_kept`]: a turn that fails at once, say). No
        // step of it is to come, nor another end: it goes now, as at that
        // end, or waits on where the turn was stopped or cut. Never while a
        // turn is still to begin: the notes that say so are all read first.
        let to_begin = !merge.state().yet_to_begin.is_empty() || !merge.state().waiting.is_empty();
        if Threads::has(&node.threads.kept_for_step, &thread) && !rechat && notes.is_empty() && unmerged.events.is_empty() && !to_begin && !merge.turn_open() && !node.engine.turn_running(&chat) {
            Threads::flag(&node.threads.kept_for_step, &thread, false);
            if matches!(last_end, Some(TurnEnd::Stopped | TurnEnd::Cut)) {
                *holding = settle_after_stop(node, &row).await;
            }
        }
        // One kept from a turn that a stop of the node cut starts nothing:
        // it waits for a turn the hub starts.
        let for_next = node.threads.for_next_turn(&thread);
        // Nor while the list still shows a turn the engine has ended: how it
        // ended, read next, says whether what is held may start another.
        let end_unread = merge.turn_open() && !node.engine.turn_running(&chat);
        // What was kept goes when an action of the turn that freed it has
        // returned, or after that turn.
        if Threads::has(&node.threads.kept_for_step, &thread) && (merge.action_in_progress() || node.engine.steer_would_stop(&chat)) {
            Threads::flag(&node.threads.kept_for_step, &thread, false);
        }
        let for_next = for_next || Threads::has(&node.threads.kept_for_step, &thread);
        // The turn is over and a message given past an action is still
        // untaken: once the engine is idle (its run gone, or a while with
        // its process up), the agent will not take it, and it is held again.
        if !merge.turn_open()
            && !node.engine.turn_running(&chat)
            && node.threads.has_unconfirmed_past_action(&thread)
            && (!node.engine.has_process(&chat) || engine_idle.past_grace(Instant::now()))
            && hold_untaken(node, &row).await
        {
            *holding = true;
        }
        // Its foreground moved chat: what this pass held is committed above;
        // the task follows the new chat from here. Before anything held is
        // given, which would go into the chat it left; after what the agent
        // never took is held again, so that goes on with the rest.
        if rechat {
            break;
        }
        if *holding && !for_next && !end_unread && !node.threads.stopping(&thread) && !node.engine.steer_would_stop(&chat) {
            if !merge.action_in_progress() {
                match release(node, &row).await {
                    Ok(still_held) => {
                        *holding = still_held;
                        if !still_held {
                            *channel_bypass = false;
                            node.threads.not_stranded(&thread);
                        }
                    }
                    Err(err) => tracing::warn!(%thread, error = %err, "a held message could not be given: trying again"),
                }
            } else if *channel_bypass && node.engine.reads_between_steps(&row.harness) {
                // The member's message from a channel is not held behind
                // the action ([`must_hold`]): it, and the durable messages
                // held ahead of it, go now. One the engine refuses waits
                // behind the action, never tried again on every pass.
                let result = release_action_bypass(node, &row).await;
                if let Err(err) = &result {
                    tracing::warn!(%thread, error = %format!("{err:#}"), "a message held with the member's message from a channel could not go past the action: it waits for the action to return");
                }
                (*holding, *channel_bypass) = after_action_bypass(&result);
                // As after [`release`]: all of it given, no failure counts.
                if !*holding {
                    node.threads.not_stranded(&thread);
                }
            }
        }
        let settled = settled_to_unwatch(
            *holding || node.threads.has_unconfirmed_past_action(&thread),
            unmerged.events.is_empty(),
            merge.has_text_waiting(),
            merge.background_running(),
            merge.has_progress_waiting(),
            merge.next_trace_flush().is_some(),
        );
        if now_state == LiveState::Asleep && settled {
            if asleep_since.get_or_insert_with(Instant::now).elapsed() >= WATCH_AFTER_SLEEP {
                on_store(node, {
                    let thread = thread.clone();
                    move |node| node.store().set_live(&thread, false)
                })
                .await??;
                break;
            }
        } else {
            asleep_since = None;
        }
    }
    if rechat {
        return Ok(true);
    }
    Threads::flag(&node.threads.busy, &thread, false);
    take_unconfirmed(node, &thread);
    Ok(false)
}

#[cfg(test)]
mod stop_asked {
    use super::*;

    /// The chat a thread's turn is stopped in, and when that turn began.
    const CHAT: &str = "chat";
    const BEGAN: i64 = 100;

    fn threads() -> (Threads, ThreadId) {
        (Threads::new(), pill_proto::IdGen::new().id(1))
    }

    /// Not asked: the journal's place says whose start it is.
    fn unasked() -> Option<i64> {
        panic!("the engine is asked only where the stopped run outlasted its stop")
    }

    /// A stop is the next end's, whatever the journal says before it, until
    /// it is over: then a session that starts is a later run's, and takes the
    /// stop with it. One said before the stop was over, read late, does not,
    /// nor does the journal's word on a turn stopped since.
    #[test]
    fn a_stop_goes_with_the_first_session_to_start_once_it_is_over() {
        let (threads, thread) = threads();
        threads.stop_over(&thread, CHAT, 3);
        assert!(!threads.stop_pending(&thread), "none asked: none over");

        threads.ask_stop(&thread, CHAT, BEGAN);
        assert!(!threads.session_started(&thread, CHAT, 5, || Some(BEGAN)));
        assert!(threads.stop_pending(&thread), "the turn stopped as it started");
        threads.stop_over(&thread, CHAT, 6);
        assert!(!threads.session_started(&thread, CHAT, 6, unasked));
        assert!(threads.take_stop_asked(&thread), "its own start, read late: its end is still the stop's");
        assert!(!threads.take_stop_asked(&thread), "taken once");

        threads.ask_stop(&thread, CHAT, BEGAN);
        threads.stop_over(&thread, CHAT, 6);
        assert!(threads.session_started(&thread, CHAT, 7, unasked));
        assert!(!threads.take_stop_asked(&thread), "a later run's start: its end is its own");

        threads.ask_stop(&thread, CHAT, BEGAN);
        threads.stop_over(&thread, CHAT, 6);
        threads.ask_stop(&thread, CHAT, BEGAN + 50);
        assert!(!threads.session_started(&thread, CHAT, 7, || Some(BEGAN + 50)));
        assert!(threads.take_stop_asked(&thread), "the later run stopped too");
    }

    /// A stopped run that outlasts the wait for its end is never over by the
    /// journal's place. Its stop is still its own end's while it goes on, or
    /// while that end is unread; once another run has the chat, that run's
    /// start takes the stop with it, and its end is its own.
    #[test]
    fn a_stop_the_stopped_run_outlasts_goes_with_the_run_that_takes_its_place() {
        let (threads, thread) = threads();
        // Its own start, said late; and one whose end the journal has already.
        for running in [Some(BEGAN), None] {
            threads.ask_stop(&thread, CHAT, BEGAN);
            assert!(!threads.session_started(&thread, CHAT, 7, || running), "{running:?}");
            assert!(threads.take_stop_asked(&thread), "{running:?}: its end is the stop's");
        }

        threads.ask_stop(&thread, CHAT, BEGAN);
        assert!(threads.session_started(&thread, CHAT, 7, || Some(BEGAN + 5_000)), "another run has its place");
        assert!(!threads.stop_pending(&thread) && !threads.take_stop_asked(&thread), "its end is its own");

        threads.ask_stop(&thread, CHAT, BEGAN);
        threads.ask_stop(&thread, CHAT, BEGAN + 5_000);
        assert!(!threads.session_started(&thread, CHAT, 7, || Some(BEGAN + 5_000)));
        assert!(threads.take_stop_asked(&thread), "that one stopped as well");
    }

    /// Each chat's journal counts by itself: where a stop was over in the one
    /// the thread left says nothing of a start in the one it moved to, which
    /// is a later run's however low its number.
    #[test]
    fn a_stop_over_in_one_chat_is_not_another_chats() {
        for seq in [1, 6, 7] {
            let (threads, thread) = threads();
            threads.ask_stop(&thread, CHAT, BEGAN);
            threads.stop_over(&thread, CHAT, 6);
            assert!(threads.session_started(&thread, "moved-to", seq, unasked), "{seq}");
            assert!(!threads.take_stop_asked(&thread), "{seq}: its end is its own");
        }
        // The same chat's own, read late, leaves it; another chat's stop over
        // does not make it over.
        let (threads, thread) = threads();
        threads.ask_stop(&thread, CHAT, BEGAN);
        threads.stop_over(&thread, "moved-to", 2);
        assert!(!threads.session_started(&thread, CHAT, 5, || Some(BEGAN)));
        threads.stop_over(&thread, CHAT, 6);
        assert!(!threads.session_started(&thread, CHAT, 6, unasked));
        assert!(threads.take_stop_asked(&thread));
    }

    /// The stopped turn's end leaves what was asked for since to begin. An
    /// end that cannot be the stopped turn's takes the stop with it, and a
    /// stop of the newer turn is that turn's alone.
    #[test]
    fn what_was_asked_for_since_a_stop_is_not_ended_by_it() {
        let asked = |over: Option<u64>| {
            let (threads, thread) = threads();
            threads.asks_turn(&thread, "m1");
            threads.ask_stop(&thread, CHAT, BEGAN);
            if let Some(over) = over {
                threads.stop_over(&thread, CHAT, over);
            }
            assert!(threads.asked_since_stop(&thread, CHAT, 5, true).is_empty() && !threads.waits_behind_stop(&thread, "m1"), "none since");
            threads.asks_turn(&thread, "m2");
            threads.asks_turn(&thread, "m2");
            assert!(threads.waits_behind_stop(&thread, "m2") && !threads.waits_behind_stop(&thread, "m1"));
            (threads, thread)
        };
        for (over, seq, interrupted, stopped) in [(None, 7, true, true), (Some(6), 7, true, true), (Some(6), 6, false, true), (Some(6), 7, false, false), (None, 7, false, false)] {
            let what = format!("over: {over:?}, seq: {seq}, interrupted: {interrupted}");
            let (threads, thread) = asked(over);
            assert_eq!(threads.asked_since_stop(&thread, CHAT, seq, interrupted), if stopped { vec!["m2"] } else { vec![] }, "{what}");
            assert_eq!(threads.take_stop_asked(&thread), stopped, "{what}");
        }
        let (threads, thread) = asked(None);
        assert!(threads.asked_since_stop(&thread, "moved-to", 1, true).is_empty() && !threads.stop_pending(&thread), "another chat's end");
        // Asked again of the same turn, and then of the newer one.
        let (threads, thread) = asked(Some(6));
        threads.ask_stop(&thread, CHAT, BEGAN);
        assert_eq!(threads.asked_since_stop(&thread, CHAT, 7, true), ["m2"]);
        threads.ask_stop(&thread, CHAT, BEGAN + 5_000);
        assert!(threads.asked_since_stop(&thread, CHAT, 7, true).is_empty());
        assert!(threads.take_stop_asked(&thread), "the newer turn's own stop");
    }
}

#[cfg(test)]
mod unconfirmed {
    use super::*;

    /// Review 1 N1: the run sat idle past the grace, then a turn shorter
    /// than a second began and ended between two of the task's seconds,
    /// never seen running. Its end counts the engine's idle afresh: what it
    /// left untaken waits the whole grace from the next second, not none.
    #[test]
    fn a_short_turn_between_two_seconds_after_an_idle_while_gets_the_whole_grace() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut idle = EngineIdle::default();
        assert_eq!(idle.second(false, at(0)), Some(Duration::ZERO));
        assert_eq!(idle.second(false, at(3000)), Some(Duration::from_secs(3)));
        assert!(idle.past_grace(at(3000)), "idle past the grace before the turn");
        // The turn begins and ends at 3.2 s and 3.6 s: the batches say so.
        idle.turn_edge();
        idle.turn_edge();
        assert!(!idle.past_grace(at(3600)), "the pass that settles the turn's end: no grace passed");
        // The next second marks it afresh; the whole grace runs from there.
        assert_eq!(idle.second(false, at(4000)), Some(Duration::ZERO));
        assert!(!idle.past_grace(at(5999)));
        assert!(idle.past_grace(at(6000)));
        // A turn seen running clears it too, until idle is seen again.
        assert_eq!(idle.second(true, at(7000)), None);
        assert!(!idle.past_grace(at(9000)));
    }

    fn message(id: &str) -> MessageRow {
        MessageRow { id: id.into(), sender: "{}".into(), text: "hi".into(), prompt: "hi".into(), words: None, steer: true, model: None, mentions: "[]".into(), ephemeral: Some(false), files: "[]".into(), via: Some("imessage".into()), in_app: false, attachments: Vec::new(), via_from: None, sender_name: None, silent: false, attached: None, turn_id: None }
    }

    /// The agent's word retires the oldest steer given its turn, in the
    /// order given: its id comes back for every steer (a steer told its
    /// lazy harness's note is noted by it, Wave 14B), said given past an
    /// action only when it went so, kept in the store as untaken, so only
    /// such a one is forgotten there.
    #[test]
    fn the_agents_word_names_each_steer_and_whether_it_went_past_an_action_in_the_order_given() {
        let threads = Threads::new();
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        threads.unconfirmed_steers.lock().unwrap().insert(
            thread.clone(),
            VecDeque::from([("plain".to_owned(), None), ("past".to_owned(), Some(message("past"))), ("past2".to_owned(), Some(message("past2")))]),
        );
        assert_eq!(threads.steer_confirmed(&thread, None), Some(("plain".to_owned(), false)), "a steer given as any other: named, nothing kept of it");
        assert!(threads.has_unconfirmed_past_action(&thread));
        assert_eq!(threads.steer_confirmed(&thread, None), Some(("past".to_owned(), true)));
        assert_eq!(threads.steer_confirmed(&thread, None), Some(("past2".to_owned(), true)));
        assert!(!threads.has_unconfirmed_past_action(&thread));
        assert!(threads.unconfirmed_steers.lock().unwrap().get(&thread).is_none(), "the ledger is let go once empty");
        assert_eq!(threads.steer_confirmed(&thread, None), None, "a word with nothing given: nothing");
    }

    /// A word naming its steer (Follow-up 14B N1) retires exactly that one,
    /// out of order too: a steer given earlier the agent has not taken (the
    /// engine dropped it unanswered, say) stays owed, and a name the ledger
    /// does not hold retires nothing — never an unrelated steer.
    #[test]
    fn the_agents_word_naming_a_steer_retires_only_that_one() {
        let threads = Threads::new();
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        threads.unconfirmed_steers.lock().unwrap().insert(
            thread.clone(),
            VecDeque::from([("s1".to_owned(), None), ("s2".to_owned(), Some(message("s2"))), ("s3".to_owned(), None)]),
        );
        let left = |threads: &Threads| -> Vec<String> {
            threads.unconfirmed_steers.lock().unwrap().get(&thread).map(|q| q.iter().map(|(id, _)| id.clone()).collect()).unwrap_or_default()
        };
        assert_eq!(threads.steer_confirmed(&thread, Some("s2")), Some(("s2".to_owned(), true)));
        assert_eq!(left(&threads), ["s1", "s3"], "the earlier steer stays owed");
        assert_eq!(threads.steer_confirmed(&thread, Some("s2")), None, "named again: nothing left of it");
        assert_eq!(threads.steer_confirmed(&thread, Some("nope")), None);
        assert_eq!(left(&threads), ["s1", "s3"], "an unknown name retires nothing");
        assert_eq!(threads.steer_confirmed(&thread, None), Some(("s1".to_owned(), false)), "unnamed: the oldest");
        assert_eq!(threads.steer_confirmed(&thread, Some("s3")), Some(("s3".to_owned(), false)));
        assert!(threads.unconfirmed_steers.lock().unwrap().get(&thread).is_none(), "the ledger is let go once empty");
    }

    /// The node's shared part on a folder of its own, for these tests.
    fn shared_in(dir: &std::path::Path) -> crate::node::Shared {
        std::fs::create_dir_all(dir).unwrap();
        let store = crate::store::Store::open(&dir.join("node.sqlite3")).unwrap();
        let config = crate::node::Config {
            data: dir.to_path_buf(),
            hub: "ws://127.0.0.1:9".into(),
            key: "a-key".into(),
            node: None,
            engine_port: Some(9),
            engine_feed: "http://127.0.0.1:9".into(),
            heartbeat_ms: 15_000,
            key_file: None,
            stop_grace: Duration::from_secs(1),
            run_taken: Duration::from_secs(5),
            join: None,
        };
        crate::node::Shared::open(config, store, pill_proto::wire::Settings::default()).unwrap()
    }

    /// Follow-up 14B N1, Fix Round (Review 1 P2-1): the agent's word names
    /// a steer told the lazy note that is not in the ledger of steers given
    /// its turn (the word came between the give and its ledger entry, or
    /// the ledger holds only another steer). The note is noted by the name
    /// itself all the same, and the ledger is left as it was: an unrelated
    /// steer in it stays owed, never retired in its place.
    #[test]
    fn the_agents_word_naming_a_told_steer_not_in_the_ledger_notes_it_and_retires_nothing_else() {
        let dir = std::env::temp_dir().join(format!("pill-node-14b-n1-{}", uuid::Uuid::new_v4()));
        let shared = shared_in(&dir);
        let threads = Threads::new();
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let noted = |shared: &crate::node::Shared| shared.store.lazy_note(&thread).unwrap().map(|note| (note.message, note.owed));
        // The ledger empty: the told steer is noted.
        shared.tell_steer(&thread, crate::drive::ToldSteer::for_test("s1"));
        untaken_confirmed_in(&threads, &shared, &thread, Some("s1"));
        assert_eq!(noted(&shared), Some(("s1".to_owned(), false)), "noted by its name");
        assert!(!shared.has_told_steers(&thread), "no longer awaits the agent's word");
        assert!(threads.unconfirmed_steers.lock().unwrap().get(&thread).is_none(), "the ledger stays empty");
        // The ledger holding another steer only: that one stays owed.
        threads.unconfirmed_steers.lock().unwrap().insert(thread.clone(), VecDeque::from([("other".to_owned(), Some(message("other")))]));
        shared.tell_steer(&thread, crate::drive::ToldSteer::for_test("s2"));
        untaken_confirmed_in(&threads, &shared, &thread, Some("s2"));
        assert!(!shared.has_told_steers(&thread), "s2 no longer awaits the agent's word");
        let left: Vec<String> = threads.unconfirmed_steers.lock().unwrap().get(&thread).map(|q| q.iter().map(|(id, _)| id.clone()).collect()).unwrap_or_default();
        assert_eq!(left, ["other"], "the unrelated steer stays in the ledger");
        assert!(threads.has_unconfirmed_past_action(&thread), "still owed past the action");
        // Its own word, later, retires it (unnamed, the oldest).
        untaken_confirmed_in(&threads, &shared, &thread, None);
        assert!(threads.unconfirmed_steers.lock().unwrap().get(&thread).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod ephemeral {
    use super::*;

    fn message(sender: &MessageFrom, ephemeral: Option<bool>) -> MessageRow {
        MessageRow { id: "m".into(), sender: serde_json::to_string(sender).unwrap(), text: "hi".into(), prompt: "hi".into(), words: None, steer: true, model: None, mentions: "[]".into(), ephemeral, files: "[]".into(), via: None, in_app: false, attachments: Vec::new(), via_from: None, sender_name: None, silent: false, attached: None, turn_id: None }
    }

    /// Who of a group wrote a channel message, and the name its line
    /// showed for them, are read back as the hub sent them; what is kept
    /// of them that cannot be read is none, never the message lost.
    #[test]
    fn a_group_senders_address_and_raw_name_are_read_back_or_none() {
        let from = MessageFrom::Contact { contact: "ctc_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap() };
        let address = pill_proto::ChannelAddress { kind: "phone".into(), address: "+15550199".into() };
        let said = MessageRow { via: Some("iMessage".into()), via_from: Some(serde_json::to_string(&address).unwrap()), sender_name: Some("Maya".into()), ..message(&from, None) };
        let known = hub_message_of(said.clone()).expect("a readable sender");
        assert_eq!((known.via_from, known.sender_name.as_deref(), known.via.as_deref()), (Some(address), Some("Maya"), Some("iMessage")));
        let garbled = hub_message_of(MessageRow { via_from: Some("{not json".into()), ..said }).expect("still the message");
        assert_eq!((garbled.via_from, garbled.sender_name.as_deref()), (None, Some("Maya")));
        let plain = hub_message_of(message(&from, None)).unwrap();
        assert_eq!((plain.via_from, plain.sender_name), (None, None));
    }

    /// Only the member's message that came in on a channel skips the hold
    /// behind an action in progress: their text to a personal assistant or
    /// channel thread. Someone outside writing in on the thread's line comes
    /// from the hub as the thread's own with its `via`, and never does; nor
    /// does another thread's, anything written in the app, or a contact's
    /// (a sender the hub never sends a node).
    #[test]
    fn only_the_members_message_from_a_channel_skips_the_action_hold() {
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        let other: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap();
        let member = MessageFrom::Member { member: "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap() };
        let contact = MessageFrom::Contact { contact: "ctc_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap() };
        let outside = MessageFrom::Thread { thread };
        let peer = MessageFrom::Thread { thread: other };
        let via = |from: &MessageFrom, channel: Option<&str>| MessageRow { via: channel.map(str::to_owned), ..message(from, None) };
        assert!(member_on_channel(&via(&member, Some("imessage"))), "the member's abort text");
        assert!(!member_on_channel(&via(&member, None)), "written in the app");
        assert!(!member_on_channel(&via(&outside, Some("imessage"))), "someone outside on the thread's line, as the hub sends it");
        assert!(!member_on_channel(&via(&peer, None)), "another thread's");
        assert!(!member_on_channel(&via(&contact, Some("whatsapp"))), "a contact's");
        assert!(!member_on_channel(&MessageRow { sender: "not json".into(), ..via(&member, Some("imessage")) }));
    }

    /// A transcript frame that only adds steers the node gave is no progress
    /// of the turn's (B79's quiet count goes on); anything else the frame
    /// carries is: the turn's own message (no steer), the agent's words, a
    /// changed context figure, a reset, an entry removed, text appended.
    #[test]
    fn only_a_frame_that_adds_nothing_but_steers_is_no_progress() {
        let is_steer = |id: &str| id.starts_with("steer");
        let user = |id: &str| json!({ "after": "a1", "entry": { "id": id, "role": "user", "parts": [{ "kind": "text", "text": "STOP" }] } });
        let usage = json!({ "tokens": 42000, "window": 200000 });
        let delta = |upsert: Vec<Value>| json!({ "upsert": upsert, "append": [], "remove": [], "count": 3, "contextUsage": usage });
        assert!(steer_only_frame(&delta(vec![user("steer-1")]), Some(&usage), is_steer), "a steer given past an action");
        assert!(steer_only_frame(&delta(vec![user("steer-1"), user("steer-2")]), Some(&usage), is_steer), "two at once");
        assert!(
            steer_only_frame(&json!({ "upsert": [user("steer-1")], "count": 2, "contextUsage": null }), None, is_steer),
            "no figure yet, before or now"
        );
        assert!(!steer_only_frame(&delta(vec![user("turn-1")]), Some(&usage), is_steer), "the message that starts a turn is no steer");
        let assistant = json!({ "entry": { "id": "steer-1", "role": "assistant", "parts": [] } });
        assert!(!steer_only_frame(&delta(vec![assistant]), Some(&usage), is_steer), "the agent's words");
        assert!(!steer_only_frame(&delta(vec![user("steer-1"), user("turn-1")]), Some(&usage), is_steer), "a steer beside anything else");
        let fewer = json!({ "tokens": 1000, "window": 200000 });
        assert!(!steer_only_frame(&delta(vec![user("steer-1")]), Some(&fewer), is_steer), "a changed context figure");
        assert!(!steer_only_frame(&delta(vec![user("steer-1")]), None, is_steer), "a first context figure");
        assert!(!steer_only_frame(&json!({ "reset": [{ "id": "steer-1", "role": "user" }], "contextUsage": usage }), Some(&usage), is_steer), "a reset");
        let mut removed = delta(vec![user("steer-1")]);
        removed["remove"] = json!(["a1"]);
        assert!(!steer_only_frame(&removed, Some(&usage), is_steer), "an entry removed");
        let mut appended = delta(vec![user("steer-1")]);
        appended["append"] = json!([{ "entry": "a1", "part": "p1", "text": "more", "len": 9 }]);
        assert!(!steer_only_frame(&appended, Some(&usage), is_steer), "text appended");
        let mut patched = delta(vec![user("steer-1")]);
        patched["parts"] = json!([{ "entry": "a1" }]);
        assert!(!steer_only_frame(&patched, Some(&usage), is_steer), "a part patched");
        assert!(!steer_only_frame(&delta(Vec::new()), Some(&usage), is_steer), "nothing upserted");
    }

    /// Review 2, P1-B: the member's message from a channel the engine
    /// refuses past the action (an update of the harness pending) waits
    /// behind the action as any held message, and a refused release past
    /// the action is never tried again on every pass.
    #[test]
    fn a_refused_message_from_a_channel_waits_behind_the_action_and_is_not_retried() {
        assert!(matches!(held_note(true, false), Note::ChannelBypass), "the member's text may go past the action");
        assert!(matches!(held_note(true, true), Note::Held), "refused there: it waits behind the action");
        assert!(matches!(held_note(false, false), Note::Held));
        assert!(matches!(held_note(false, true), Note::Held));
        assert_eq!(after_action_bypass(&Ok(Bypassed::Held(true))), (true, false), "the nudge stays held, nothing tried again");
        assert_eq!(after_action_bypass(&Ok(Bypassed::Held(false))), (false, false));
        assert_eq!(after_action_bypass(&Ok(Bypassed::NotTried)), (true, true), "not tried in a chat the thread left: the new one's follower tries it");
        assert_eq!(after_action_bypass(&Err(anyhow::anyhow!("not taking mid-turn steers"))), (true, false), "refused: still held, never retried each pass");
    }

    /// The hub's own message is known by its sender: a system message,
    /// with its summary or without, or (a hub from before) one naming the
    /// thread itself. A person's, another thread's, or an unreadable sender
    /// never.
    #[test]
    fn what_the_hub_sent_of_itself_is_a_system_message_or_one_from_the_thread_itself() {
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        let other: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap();
        let system = MessageFrom::System { summary: Some("Quiet check-in sent".into()) };
        assert!(from_the_hub(&thread, &message(&system, None)));
        assert!(from_the_hub(&thread, &message(&MessageFrom::System { summary: None }, None)));
        assert!(from_the_hub(&thread, &message(&MessageFrom::Thread { thread: thread.clone() }, None)), "legacy: from the thread itself");
        assert!(!from_the_hub(&thread, &message(&MessageFrom::Thread { thread: other }, None)));
        assert!(!from_the_hub(&thread, &message(&MessageFrom::Member { member: "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap() }, None)));
        assert!(!from_the_hub(&thread, &message(&MessageFrom::Contact { contact: "ctc_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap() }, None)));
        let unreadable = MessageRow { sender: "{}".into(), ..message(&system, None) };
        assert!(!from_the_hub(&thread, &unreadable));
        // A system message the hub said nothing of is only for its turn, as
        // its own from the thread itself was; what it says wins.
        assert!(is_ephemeral(&thread, &message(&system, None)));
        assert!(!is_ephemeral(&thread, &message(&system, Some(false))), "an ask's answer lasts");
        assert!(stale_hub_row(&thread, Some(&message(&system, Some(true)))));
        assert!(!stale_hub_row(&thread, Some(&message(&system, Some(false)))));
    }

    /// What the hub says wins; a hub from before that said nothing is read
    /// as before: only its own message (from the thread itself) was only
    /// for its turn.
    #[test]
    fn a_steer_is_only_for_its_turn_as_the_hub_says_or_as_before() {
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        let other: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap();
        let hubs = MessageFrom::Thread { thread: thread.clone() };
        let peer = MessageFrom::Thread { thread: other };
        assert!(is_ephemeral(&thread, &message(&hubs, None)));
        assert!(!is_ephemeral(&thread, &message(&peer, None)));
        assert!(!is_ephemeral(&thread, &message(&hubs, Some(false))), "an ask's answer from the hub lasts");
        assert!(is_ephemeral(&thread, &message(&hubs, Some(true))));
        assert!(is_ephemeral(&thread, &message(&peer, Some(true))));
    }

    /// B75, B112: of what the engine still queues for a thread, only steers
    /// for their turn alone are taken out: the hub's own (an hourly
    /// check-in) and another thread's question for the turn it was asked in,
    /// which left there would be given into a later turn. The member's,
    /// another thread's durable steer, the hub's durable ones, and rows the
    /// node has no note of are left as they are.
    #[test]
    fn only_steers_for_their_turn_alone_are_stale_in_the_engines_queue() {
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        let other: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap();
        let hubs = MessageFrom::Thread { thread: thread.clone() };
        let peer = MessageFrom::Thread { thread: other };
        let member = MessageFrom::Member { member: "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap() };
        assert!(stale_hub_row(&thread, Some(&message(&hubs, Some(true)))), "the hub's check-in");
        assert!(stale_hub_row(&thread, Some(&message(&hubs, None))), "the hub's own from a hub from before");
        assert!(!stale_hub_row(&thread, Some(&message(&hubs, Some(false)))), "an ask's answer lasts");
        assert!(!stale_hub_row(&thread, Some(&message(&member, None))), "the member's queued message");
        assert!(!stale_hub_row(&thread, Some(&message(&member, Some(false)))), "the member's, said to last");
        // The record never marks the member's own steer as only for its turn
        // (it always sends `ephemeral: false`); one marked so all the same is
        // read as the hub says, as any other is.
        assert!(stale_hub_row(&thread, Some(&message(&member, Some(true)))), "the member's, if ever marked only for its turn");
        assert!(stale_hub_row(&thread, Some(&message(&peer, Some(true)))), "B112: another thread's question for a turn that is over");
        assert!(!stale_hub_row(&thread, Some(&message(&peer, Some(false)))), "another thread's durable steer lasts");
        assert!(!stale_hub_row(&thread, Some(&message(&peer, None))), "another thread's, from a hub from before");
        assert!(!stale_hub_row(&thread, None), "a row the node never noted (a client's own queue row)");
    }

    /// B112: what only goes into a running turn, and is dropped or handed
    /// back rather than kept when it misses it (on a stop or cut, when the
    /// turn ends before it is given, with no token to begin another, and at
    /// a restart), is the hub's own, durable or not, and any steer only for
    /// its turn, whoever sent it: another thread's question for the turn it
    /// was asked in is never carried into the next turn. The member's and
    /// another thread's durable steers are kept for the next turn.
    #[test]
    fn a_question_for_its_turn_alone_only_goes_into_a_running_turn() {
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        let other: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap();
        let hubs = MessageFrom::Thread { thread: thread.clone() };
        let peer = MessageFrom::Thread { thread: other };
        let member = MessageFrom::Member { member: "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap() };
        assert!(turn_only(&thread, &message(&peer, Some(true))), "another thread's question for the turn it was asked in");
        assert!(turn_only(&thread, &message(&hubs, Some(true))), "the hub's reminder");
        assert!(turn_only(&thread, &message(&hubs, None)), "the hub's own, from a hub from before");
        assert!(turn_only(&thread, &message(&hubs, Some(false))), "an ask's answer: handed back, never kept");
        assert!(!turn_only(&thread, &message(&peer, Some(false))), "another thread's durable steer is kept");
        assert!(!turn_only(&thread, &message(&peer, None)), "another thread's, from a hub from before");
        assert!(!turn_only(&thread, &message(&member, Some(false))), "the member's is kept");
        assert!(!turn_only(&thread, &message(&member, None)));
        // Never sent today (the record marks the member's `ephemeral:
        // false`); one marked only for its turn all the same is read as the
        // hub says.
        assert!(turn_only(&thread, &message(&member, Some(true))), "the member's, if ever marked only for its turn");
        // Of those, only one that lasts is handed back when it misses its
        // turn; the rest are dropped.
        assert!(!is_ephemeral(&thread, &message(&hubs, Some(false))));
        assert!(is_ephemeral(&thread, &message(&peer, Some(true))));
    }

    /// B112 Review 1, P2-1/P2-2: what a turn's end, a stop, a release with
    /// no turn running, and a message with no token to begin a turn
    /// ([`wait_for_next_turn`]) take out of what is held: every message only
    /// for a running turn, whatever its place behind the durable ones, in
    /// the order it came. The member's and another thread's durable messages
    /// stay, in theirs.
    #[test]
    fn a_held_queue_gives_up_what_is_only_for_its_turn_and_keeps_the_rest_in_order() {
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        let other: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap();
        let hubs = MessageFrom::Thread { thread: thread.clone() };
        let peer = MessageFrom::Thread { thread: other };
        let member = MessageFrom::Member { member: "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap() };
        let held = |id: &str, from: &MessageFrom, ephemeral: Option<bool>| MessageRow { id: id.into(), ..message(from, ephemeral) };
        let mut queue: VecDeque<MessageRow> = [
            held("durable", &peer, Some(false)),
            held("question", &peer, Some(true)),
            held("members", &member, Some(false)),
            held("reminder", &hubs, Some(true)),
            held("old-peer", &peer, None),
            held("answer", &hubs, Some(false)),
        ]
        .into();
        let taken = take_turn_only(&thread, &mut queue, |_| false);
        assert_eq!(taken.iter().map(|message| message.id.as_str()).collect::<Vec<_>>(), ["question", "reminder", "answer"], "behind a durable message or not");
        assert_eq!(queue.iter().map(|message| message.id.as_str()).collect::<Vec<_>>(), ["durable", "members", "old-peer"]);
        assert!(take_turn_only(&thread, &mut queue, |_| false).is_empty(), "nothing left to take");
        assert_eq!(queue.len(), 3);
    }

    /// B67 follow-up (Minor #4): a durable message of the hub's own held
    /// again for the next turn after a cut has no frame left to answer (its
    /// frame was answered when it was given). It never misses its turn, to
    /// be handed back to nothing and lost: it stays held, in its place, for
    /// a turn that runs. One whose frame still waits, and one only for its
    /// turn, miss theirs as before; the member's is never taken.
    #[test]
    fn a_hub_message_answered_already_stays_held_for_a_turn_that_runs() {
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        let hubs = MessageFrom::Thread { thread: thread.clone() };
        let member = MessageFrom::Member { member: "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap() };
        let held = |id: &str, from: &MessageFrom, ephemeral: Option<bool>| MessageRow { id: id.into(), ..message(from, ephemeral) };
        // Only the hub's durable own with no frame waiting is kept.
        assert!(keeps_answered(&thread, &held("answer", &hubs, Some(false)), false));
        assert!(!keeps_answered(&thread, &held("answer", &hubs, Some(false)), true), "its frame still waits: handed back on it");
        assert!(!keeps_answered(&thread, &held("nudge", &hubs, Some(true)), false), "only for its turn: dropped");
        assert!(!keeps_answered(&thread, &held("old-nudge", &hubs, None), false), "a hub from before: only for its turn");
        assert!(!keeps_answered(&thread, &held("members", &member, Some(false)), false), "never turn-only");

        let waiting = ["deferred"];
        let keep = |message: &MessageRow| keeps_answered(&thread, message, waiting.contains(&message.id.as_str()));
        let mut queue: VecDeque<MessageRow> = [
            held("answered", &hubs, Some(false)),
            held("members", &member, Some(false)),
            held("deferred", &hubs, Some(false)),
            held("nudge", &hubs, Some(true)),
        ]
        .into();
        let missed = take_turn_only(&thread, &mut queue, keep);
        assert_eq!(missed.iter().map(|message| message.id.as_str()).collect::<Vec<_>>(), ["deferred", "nudge"]);
        assert_eq!(queue.iter().map(|message| message.id.as_str()).collect::<Vec<_>>(), ["answered", "members"], "kept in its place");
        // Set aside while what is behind it goes, as a release with no turn
        // running does.
        let aside = take_turn_only(&thread, &mut queue, |message| !keep(message));
        assert_eq!(aside.iter().map(|message| message.id.as_str()).collect::<Vec<_>>(), ["answered"]);
        assert_eq!(queue.iter().map(|message| message.id.as_str()).collect::<Vec<_>>(), ["members"]);
    }

    /// B67 follow-up (Minor #4): whether a frame waits for a held message
    /// of the hub's own, as it is deferred and taken.
    #[test]
    fn a_deferred_frame_is_known_until_it_is_taken() {
        let threads = Threads::new();
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        assert!(!threads.has_deferred(&thread, "m"));
        threads.defer(&thread, "m", "frame-1");
        assert!(threads.has_deferred(&thread, "m"));
        assert!(!threads.has_deferred(&thread, "other"));
        assert_eq!(threads.take_deferred(&thread, "m").as_deref(), Some("frame-1"));
        assert!(!threads.has_deferred(&thread, "m"));
    }

    /// Review 1, P2-1: a turn's own message is never stale, whoever it is
    /// from. The hub, a routine and a contact all send as the thread itself,
    /// and the node notes a turn's message with no word on whether it lasts,
    /// so only `steer` tells one parked for the end of the engine's own turn
    /// from a check-in.
    #[test]
    fn a_turns_own_message_is_never_stale_whoever_sent_it() {
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        // The hub, a routine and a contact: all `from_of` the thread itself.
        let as_thread = MessageFrom::Thread { thread: thread.clone() };
        let turn = |ephemeral: Option<bool>| MessageRow { steer: false, ..message(&as_thread, ephemeral) };
        for (who, ephemeral) in [("the hub", None), ("a routine", None), ("a contact", None), ("marked for its turn", Some(true))] {
            assert!(!stale_hub_row(&thread, Some(&turn(ephemeral))), "{who}'s turn message is never dropped");
        }
        // The same message as a steer is the check-in it can be.
        assert!(stale_hub_row(&thread, Some(&message(&as_thread, None))));
    }

    /// #3162 R2: a turn that begins a new version of the thread takes every
    /// steer the engine still queues (for a pending update, an unsteerable
    /// turn or a turn's end) out of its queue, whoever sent it and however
    /// long it lasts. A turn's own message (one
    /// the engine parked, a turn the hub counts begun) and a row the node
    /// has no note of stay.
    #[test]
    fn a_new_version_takes_every_steer_the_engine_queues_and_nothing_else() {
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        let other: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap();
        let hubs = MessageFrom::Thread { thread: thread.clone() };
        let peer = MessageFrom::Thread { thread: other };
        let member = MessageFrom::Member { member: "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap() };
        for (who, from) in [("the member's", &member), ("another thread's", &peer), ("the hub's", &hubs)] {
            for ephemeral in [None, Some(false), Some(true)] {
                assert!(forked_away_row(Some(&message(from, ephemeral))), "{who} steer, ephemeral {ephemeral:?}");
                let turn = MessageRow { steer: false, ..message(from, ephemeral) };
                assert!(!forked_away_row(Some(&turn)), "{who} turn message, ephemeral {ephemeral:?}");
            }
        }
        assert!(!forked_away_row(None), "a row the node never noted (a client's own queue row)");
    }
}

#[cfg(test)]
mod tokenless {
    use super::*;

    /// B71 Review 1, P2-1: a message that would begin a turn without the
    /// hub's leave is handed back for the hub to carry durably, unless
    /// messages are kept already (it is kept behind them, in order) or there
    /// is no frame to answer.
    #[test]
    fn a_tokenless_message_is_handed_back_unless_others_wait_or_no_frame_does() {
        assert_eq!(tokenless_steer(false, true), Tokenless::HandBack);
        assert_eq!(tokenless_steer(true, true), Tokenless::Keep, "behind what was kept already, in order");
        assert_eq!(tokenless_steer(false, false), Tokenless::Keep, "no frame to answer: the hub could not carry it");
        assert_eq!(tokenless_steer(true, false), Tokenless::Keep);
    }

    /// A durable message the hub sent again only for a running turn: held
    /// already, its frame is answered as done; with no turn running it is
    /// handed back, whatever token the thread still holds (the frame never
    /// asks whether one is left); with one running it goes in as any other.
    #[test]
    fn a_message_sent_again_only_for_a_running_turn_never_begins_one() {
        assert_eq!(sent_again(true, false), SentAgain::HeldAlready);
        assert_eq!(sent_again(true, true), SentAgain::HeldAlready, "never held twice");
        assert_eq!(sent_again(false, false), SentAgain::HandBack);
        assert_eq!(sent_again(false, true), SentAgain::Give);
    }

    /// One handed back says so: the member's is durable, so `missed` hands
    /// it back (`Err`), never drops it; the hub folds it.
    #[test]
    fn a_members_message_that_misses_its_turn_is_durable() {
        let thread = thread();
        let member = MessageFrom::Member { member: "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap() };
        let message = |sender: &MessageFrom, ephemeral: Option<bool>| MessageRow { id: "m".into(), sender: serde_json::to_string(sender).unwrap(), text: "hi".into(), prompt: "hi".into(), words: None, steer: true, model: None, mentions: "[]".into(), ephemeral, files: "[]".into(), via: None, in_app: false, attachments: Vec::new(), via_from: None, sender_name: None, silent: false, attached: None, turn_id: None };
        assert!(!is_ephemeral(&thread, &message(&member, Some(false))));
        assert!(!turn_only(&thread, &message(&member, Some(false))), "kept for the next turn unless the frame says only_running");
        assert!(!from_the_hub(&thread, &message(&member, Some(false))));
    }

    fn thread() -> ThreadId {
        "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()
    }

    /// B71 Review 1, P2-2: the token is not taken out while a message is
    /// being given, nor for `TOKEN_KEPT` after, and is once that is over.
    #[tokio::test(start_paused = true)]
    async fn the_token_stays_while_a_message_is_given_and_a_moment_after() {
        let threads = Threads::new();
        let thread = thread();
        let cleared = std::cell::Cell::new(0);
        let count = || {
            cleared.set(cleared.get() + 1);
            Ok(())
        };
        // Nothing given: taken out.
        assert!(threads.clear_token_unless_giving(&thread, count).unwrap());
        assert_eq!(cleared.get(), 1);

        let first = threads.giving(&thread);
        let second = threads.giving(&thread);
        assert!(!threads.clear_token_unless_giving(&thread, count).unwrap(), "two gives at once");
        drop(first);
        assert!(!threads.clear_token_unless_giving(&thread, count).unwrap(), "one give still on");
        drop(second);
        assert!(!threads.clear_token_unless_giving(&thread, count).unwrap(), "just given: the turn may not show yet");
        tokio::time::advance(TOKEN_KEPT - Duration::from_millis(1)).await;
        assert!(!threads.clear_token_unless_giving(&thread, count).unwrap());
        assert_eq!(cleared.get(), 1);
        tokio::time::advance(Duration::from_millis(1)).await;
        assert!(threads.clear_token_unless_giving(&thread, count).unwrap());
        assert_eq!(cleared.get(), 2);

        // Another thread's give keeps nothing of this one's.
        let other: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap();
        let _other = threads.giving(&other);
        assert!(threads.clear_token_unless_giving(&thread, count).unwrap());

        // While its give is on, that thread keeps its own.
        assert!(!threads.clear_token_unless_giving(&other, count).unwrap());
        assert_eq!(cleared.get(), 3);
    }

    /// A give that panics still lets the token go, after the same wait.
    #[tokio::test(start_paused = true)]
    async fn a_give_that_panics_leaves_no_mark() {
        let threads = Threads::new();
        let thread = thread();
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _mark = threads.giving(&thread);
            panic!("the give fell over");
        }));
        assert!(panicked.is_err());
        tokio::time::advance(TOKEN_KEPT).await;
        assert!(threads.clear_token_unless_giving(&thread, || Ok(())).unwrap());
    }
}

#[cfg(test)]
mod lost_turns {
    use super::*;

    #[test]
    fn an_asleep_thread_is_unwatched_only_with_no_background_agent_or_trace_left() {
        assert!(settled_to_unwatch(false, true, false, false, false, false));
        // A background agent still said working: its end, or the node's word, is still to come.
        assert!(!settled_to_unwatch(false, true, false, true, false, false));
        // Steps of a trace still to carry, now or at their second.
        assert!(!settled_to_unwatch(false, true, false, false, true, false));
        assert!(!settled_to_unwatch(false, true, false, false, false, true));
        // As before: a message held, events held, text waiting.
        assert!(!settled_to_unwatch(true, true, false, false, false, false));
        assert!(!settled_to_unwatch(false, false, false, false, false, false));
        assert!(!settled_to_unwatch(false, true, true, false, false, false));
    }

    #[test]
    fn a_background_agent_is_said_ended_only_once_nothing_can_end_it() {
        let quiet = LOST_TURN;
        // Its process is gone, quiet long enough: ended, failed.
        assert_eq!(lost_background(true, false, true, false, false, false, quiet), Some(ActionState::Failed));
        assert_eq!(lost_background(true, false, true, false, false, true, quiet), Some(ActionState::Failed));
        assert_eq!(lost_background(true, false, true, false, false, false, quiet - Duration::from_millis(1)), None, "its last events may still be read");
        // Nothing running, a turn open or running, or events still held: left alone.
        assert_eq!(lost_background(false, false, true, false, false, false, quiet), None);
        assert_eq!(lost_background(true, true, true, false, false, false, quiet), None, "the turn's own end decides");
        assert_eq!(lost_background(true, false, false, false, false, false, quiet), None);
        assert_eq!(lost_background(true, false, true, true, false, false, quiet), None);
        // A warm process: only holding no background model work, and quiet a long while.
        assert_eq!(lost_background(true, false, true, false, true, true, LOST_BACKGROUND_WARM * 10), None, "it still works");
        assert_eq!(lost_background(true, false, true, false, true, false, LOST_BACKGROUND_WARM - Duration::from_secs(1)), None);
        assert_eq!(lost_background(true, false, true, false, true, false, LOST_BACKGROUND_WARM), Some(ActionState::Done));
    }

    #[test]
    fn a_warm_process_s_open_turn_is_lost_only_once_idle_and_quiet_long_enough() {
        let long = LOST_TURN_WARM;
        let short = LOST_TURN_WARM - Duration::from_secs(1);
        // Idle and quiet long enough, process alive: lost.
        assert!(lost_warm_turn(true, true, true, long, Some(long)));
        // No turn open in the list: nothing to end.
        assert!(!lost_warm_turn(false, true, true, long, Some(long)));
        // Events still held to be read, or a helper or an ask outstanding.
        assert!(!lost_warm_turn(true, false, true, long, Some(long)));
        // No process: the shorter cut check closes it, as before.
        assert!(!lost_warm_turn(true, true, false, long, Some(long)));
        // Something came of it lately, or the engine ran a turn lately.
        assert!(!lost_warm_turn(true, true, true, short, Some(long)));
        assert!(!lost_warm_turn(true, true, true, long, Some(short)));
        // The engine runs a turn now.
        assert!(!lost_warm_turn(true, true, true, long, None));
    }
}

#[cfg(test)]
mod journal_restart {
    use super::*;

    /// A journal is read again from its start only when the retention sweep
    /// removed it (marked first) or it is gone; one a crash cut short keeps
    /// the list's place.
    #[test]
    fn a_journal_is_read_again_from_its_start_only_when_removed_on_purpose_or_gone() {
        use JournalStart::*;
        // Gone altogether: read again from its start.
        assert_eq!(journal_restart(7, false, Some(None)), Restart);
        assert_eq!(journal_restart(7, true, Some(None)), Restart);
        // Removed on purpose and begun again, still short: from its start.
        assert_eq!(journal_restart(7, true, Some(Some(3))), Restart);
        // Short with no removal marked: a crash cut it; the list keeps its
        // place and nothing is read twice.
        assert_eq!(journal_restart(7, false, Some(Some(3))), CutShort(3));
        // Whole: read on; a removal marked and never done is unmarked.
        assert_eq!(journal_restart(7, false, Some(Some(7))), Read);
        assert_eq!(journal_restart(7, false, Some(Some(9))), Read);
        assert_eq!(journal_restart(7, true, Some(Some(9))), Unmark);
        // Cannot be told, or nothing read yet.
        assert_eq!(journal_restart(7, true, None), Read);
        assert_eq!(journal_restart(0, false, Some(None)), Read);
    }

    /// The tail of a journal on disk, read from its end: none for a missing
    /// file, the last event's number for one, nothing told for a name that
    /// is not one file's.
    #[test]
    fn a_journals_tail_is_read_from_its_file() {
        let dir = std::env::temp_dir().join(format!("pill-journal-tail-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(crate::engine::journal_tail_in(&dir, "chat-1"), Some(None));
        let line = |seq: u64| format!("{}\n", json!({ "seq": seq, "event": { "type": "done", "status": "completed" } }));
        std::fs::write(dir.join("chat-1.jsonl"), format!("{}{}", line(1), line(2))).unwrap();
        assert_eq!(crate::engine::journal_tail_in(&dir, "chat-1"), Some(Some(2)));
        assert_eq!(crate::engine::journal_tail_in(&dir, "../chat-1"), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod follower_start {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use crate::store::Store;

    fn thread_id() -> ThreadId {
        pill_proto::IdGen::new().id(1_700_000_000_000)
    }

    fn row_of(thread: &ThreadId) -> ThreadRow {
        ThreadRow {
            thread: thread.clone(),
            chat: uuid::Uuid::new_v4().to_string(),
            title: "A thread".into(),
            harness: "p".into(),
            model: None,
            folder: "/tmp".into(),
            parent: None,
            token: None,
            merge: "{}".into(),
            quiet_after_ms: None,
            created_at: 1,
            ask_before: pill_proto::wire::AskBefore::Nothing,
            effort: None,
            run_auth: None,
        }
    }

    fn store() -> (Arc<Store>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("pill-node-follower-start-{}", uuid::Uuid::new_v4()));
        (Arc::new(Store::open(&dir.join("node.sqlite3")).unwrap()), dir)
    }

    /// Whether the tasks hold any entry for `thread`, closed or not.
    fn has_key(threads: &Threads, thread: &ThreadId) -> bool {
        threads.tasks.lock().unwrap().contains_key(thread)
    }

    /// Nothing is marked or started for a thread that is not here, nor for
    /// one whose store cannot say; one here is marked once, and `exists` is
    /// not asked again while its task reads. A task nothing reads any more
    /// is started again.
    #[test]
    fn a_follower_is_claimed_only_for_a_thread_that_is_here_and_only_once() {
        let threads = Threads::new();
        let thread = thread_id();
        assert!(claim_follower(&threads, &thread, || Ok(false)).is_none());
        assert!(!threads.followed(&thread) && !has_key(&threads, &thread));
        assert!(claim_follower(&threads, &thread, || Err(anyhow::anyhow!("the file is busy"))).is_none());
        assert!(!threads.followed(&thread) && !has_key(&threads, &thread));

        let asked = AtomicUsize::new(0);
        let rx = claim_follower(&threads, &thread, || {
            asked.fetch_add(1, Ordering::SeqCst);
            Ok(true)
        })
        .expect("claimed");
        assert!(threads.followed(&thread));
        assert!(claim_follower(&threads, &thread, || -> anyhow::Result<bool> { panic!("asked again while followed") }).is_none());
        assert_eq!(asked.load(Ordering::SeqCst), 1);

        drop(rx);
        assert!(!threads.followed(&thread));
        let again = claim_follower(&threads, &thread, || {
            asked.fetch_add(1, Ordering::SeqCst);
            Ok(true)
        });
        assert!(again.is_some(), "a closed task is started again");
        assert_eq!(asked.load(Ordering::SeqCst), 2);
        assert!(threads.followed(&thread));
    }

    /// #9912: a follower that ended lets its thread's `live` mark go only
    /// while the node runs on and the engine holds nothing of the thread's
    /// running; never as the node stops, so the next start reads on.
    #[test]
    fn a_follower_ending_lets_its_live_mark_go_only_with_nothing_running_and_the_node_running_on() {
        assert!(releases_live_on_exit(false, false, false, false), "asleep or warm and idle, the node running on");
        assert!(!releases_live_on_exit(true, false, false, false), "the node stopping: kept for the next start");
        assert!(!releases_live_on_exit(false, true, false, false), "a turn running in the engine: kept");
        assert!(!releases_live_on_exit(false, false, true, false), "background work in the engine: kept");
        assert!(!releases_live_on_exit(false, false, false, true), "model work in the engine (a due wake turn, say): kept");
        assert!(!releases_live_on_exit(true, true, true, true));
    }

    /// #9912: the mark goes while the ended follower still holds what it is
    /// told from, so no follower is claimed in between (whose own mark the
    /// release would take); one claimed once it is let go marks the thread
    /// followed again, and an archived thread with no turn open is let go
    /// as any other, so the next start follows neither.
    #[test]
    fn an_ended_follower_lets_its_live_mark_go_before_a_new_one_can_be_claimed() {
        let (store, dir) = store();
        let threads = Threads::new();
        let thread = thread_id();
        store.add_thread(&row_of(&thread)).unwrap();
        store.mark_archived(&thread, 42).unwrap();
        let rx = claim_follower(&threads, &thread, || store.thread_exists(&thread)).expect("claimed");
        store.set_live(&thread, true).unwrap();
        assert_eq!(store.live_thread_ids().unwrap(), std::slice::from_ref(&thread));

        // The follower's loop is over; `rx` is still held as the mark goes.
        assert!(store.release_live(&thread).unwrap());
        assert!(claim_follower(&threads, &thread, || -> anyhow::Result<bool> { panic!("claimed while the ended follower still holds its notes") }).is_none());
        drop(rx);
        remove_closed_task(&threads, &thread);
        assert!(store.live_thread_ids().unwrap().is_empty(), "archived, no turn open: not followed at the next start");

        let again = claim_follower(&threads, &thread, || store.thread_exists(&thread)).expect("claimed again");
        store.set_live(&thread, true).unwrap();
        assert_eq!(store.live_thread_ids().unwrap(), std::slice::from_ref(&thread), "a new follower marks it followed again");
        drop(again);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Claiming waits for the retention sweep's gate, and goes on once the
    /// sweep lets it go.
    #[test]
    fn a_follower_is_not_claimed_while_the_sweep_holds_its_gate() {
        let threads = Arc::new(Threads::new());
        let thread = thread_id();
        let sweep = crate::retention::gate();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let claimer = {
            let (threads, thread) = (threads.clone(), thread.clone());
            std::thread::spawn(move || {
                let rx = claim_follower(&threads, &thread, || Ok(true));
                done_tx.send(rx.is_some()).unwrap();
                rx
            })
        };
        assert_eq!(done_rx.recv_timeout(Duration::from_millis(200)), Err(std::sync::mpsc::RecvTimeoutError::Timeout), "it waits for the gate");
        assert!(!threads.followed(&thread));
        drop(sweep);
        assert!(done_rx.recv_timeout(Duration::from_secs(10)).unwrap(), "claimed once the gate is let go");
        let rx = claimer.join().unwrap();
        assert!(threads.followed(&thread));
        drop(rx);
    }

    /// The caller is back, the thread marked followed, before its row is
    /// read; a second start asks nothing; what the thread is told meanwhile
    /// waits, and its task reads it once the row is in.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_follower_is_marked_before_its_row_is_read_and_what_it_is_told_meanwhile_waits() {
        let threads = Arc::new(Threads::new());
        let thread = thread_id();
        let rx = claim_follower(&threads, &thread, || Ok(true)).expect("claimed");
        assert!(threads.followed(&thread));
        assert!(claim_follower(&threads, &thread, || -> anyhow::Result<bool> { panic!("asked again while followed") }).is_none());

        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let row = row_of(&thread);
        let loader = {
            let (threads, thread, row) = (threads.clone(), thread.clone(), row.clone());
            tokio::spawn(async move {
                load_follower_row(&threads, &thread, rx, move || {
                    started_tx.send(()).unwrap();
                    go_rx.recv().unwrap();
                    Ok(Some(row))
                })
                .await
            })
        };
        tokio::task::spawn_blocking(move || started_rx.recv_timeout(Duration::from_secs(10)).unwrap()).await.unwrap();
        // Told something while the row is still being read.
        let told = threads.tasks.lock().unwrap().get(&thread).expect("its task").send(Note::Look);
        assert!(told.is_ok(), "someone reads what it is told");
        assert!(!loader.is_finished(), "the row is still being read");
        assert!(threads.followed(&thread));
        assert!(claim_follower(&threads, &thread, || -> anyhow::Result<bool> { panic!("asked again while followed") }).is_none());

        go_tx.send(()).unwrap();
        let (read, mut rx) = loader.await.unwrap().unwrap().expect("the row");
        assert_eq!(read.thread, thread);
        assert_eq!(read.chat, row.chat);
        assert!(matches!(rx.try_recv(), Ok(Note::Look)), "what it was told waited for it");
        assert!(threads.followed(&thread), "still followed while its task reads");
        drop(rx);
        remove_closed_task(&threads, &thread);
        assert!(!threads.followed(&thread) && !has_key(&threads, &thread));
    }

    /// A thread forgotten between its claim and the read of its row: the
    /// claim is let go and nothing is left of it.
    #[tokio::test]
    async fn a_follower_whose_row_is_gone_is_let_go() {
        let threads = Threads::new();
        let thread = thread_id();
        let rx = claim_follower(&threads, &thread, || Ok(true)).expect("claimed");
        assert!(threads.tasks.lock().unwrap().get(&thread).unwrap().send(Note::Held).is_ok());
        assert!(matches!(load_follower_row(&threads, &thread, rx, || Ok(None)).await, Ok(None)), "gone, whatever is held");
        assert!(!threads.followed(&thread) && !has_key(&threads, &thread));
    }

    /// A row that is here but cannot be read (its parent is no thread id):
    /// `thread_exists` says yes at once, the read fails in the task, and the
    /// claim is let go.
    #[tokio::test]
    async fn a_follower_whose_row_cannot_be_read_is_let_go() {
        let (store, dir) = store();
        let thread = thread_id();
        store.add_thread(&row_of(&thread)).unwrap();
        store.hold_db_for_test().execute("UPDATE threads SET parent = 'not-a-thread' WHERE thread = ?1", [thread.as_str()]).unwrap();
        let threads = Threads::new();
        let rx = claim_follower(&threads, &thread, || store.thread_exists(&thread)).expect("it is here");
        assert!(threads.followed(&thread));
        // What it was told is held meanwhile is handed on.
        assert!(threads.tasks.lock().unwrap().get(&thread).unwrap().send(Note::ChannelBypass).is_ok());
        let (load_store, load_thread) = (store.clone(), thread.clone());
        let read = load_follower_row(&threads, &thread, rx, move || load_store.thread_for_follow(&load_thread)).await;
        assert_eq!(read.err(), Some(HeldOver { holding: true, channel_bypass: true }), "not taken for gone");
        assert!(store.thread_for_follow(&thread).is_err(), "the row cannot be read");
        assert!(!threads.followed(&thread) && !has_key(&threads, &thread));
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A read that panics: the claim is let go all the same.
    #[tokio::test]
    async fn a_follower_whose_read_panics_is_let_go() {
        let threads = Threads::new();
        let thread = thread_id();
        let rx = claim_follower(&threads, &thread, || Ok(true)).expect("claimed");
        let read = load_follower_row(&threads, &thread, rx, || -> anyhow::Result<Option<ThreadRow>> { panic!("the read panicked") }).await;
        assert_eq!(read.err(), Some(HeldOver::default()), "not taken for gone, and told of nothing held");
        assert!(!threads.followed(&thread) && !has_key(&threads, &thread));
    }

    /// A task started again after the last one stopped reading is never
    /// forgotten for it: only a closed one is.
    #[test]
    fn a_task_started_again_is_never_forgotten_for_the_one_before() {
        let threads = Threads::new();
        let thread = thread_id();
        let first = claim_follower(&threads, &thread, || Ok(true)).expect("claimed");
        drop(first);
        let second = claim_follower(&threads, &thread, || Ok(true)).expect("claimed again");
        remove_closed_task(&threads, &thread);
        assert!(threads.followed(&thread), "the new task is kept");
        drop(second);
        remove_closed_task(&threads, &thread);
        assert!(!threads.followed(&thread) && !has_key(&threads, &thread));
        // Nothing there: nothing to do.
        remove_closed_task(&threads, &thread);
        assert!(!has_key(&threads, &thread));
    }

    /// A row as large as a busy node's (a list of ~256 KB and an effort
    /// stored after it): it is found by its key alone, and its task reads it
    /// whole.
    #[tokio::test]
    async fn a_large_row_is_found_by_its_key_and_read_whole_in_its_task() {
        let (store, dir) = store();
        let thread = thread_id();
        store.add_thread(&row_of(&thread)).unwrap();
        let tools = format!(r#"[{{"name":"big","description":"{}","input_schema":{{}}}}]"#, "d".repeat(256 * 1024));
        store
            .hold_db_for_test()
            .execute("UPDATE threads SET tools = ?2, effort = 'high' WHERE thread = ?1", rusqlite::params![thread.as_str(), tools])
            .unwrap();
        let threads = Threads::new();
        let rx = claim_follower(&threads, &thread, || store.thread_exists(&thread)).expect("it is here");
        let (load_store, load_thread) = (store.clone(), thread.clone());
        let (row, rx) = load_follower_row(&threads, &thread, rx, move || load_store.thread_for_follow(&load_thread)).await.unwrap().expect("its row");
        assert_eq!(row.thread, thread);
        assert_eq!(row.effort.as_deref(), Some("high"));
        assert!(threads.followed(&thread));
        drop(rx);
        remove_closed_task(&threads, &thread);
        assert!(!threads.followed(&thread) && !has_key(&threads, &thread));
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod settle_on_session_started {
    use super::*;
    use crate::grants::JournalAt;
    use pill_proto::wire::{GrantFile, GrantWrite, HarnessGrant, Settings, TurnAuth};

    const THREAD: &str = "thr_settle";

    /// An Antigravity lease of `account` on `token`, at `version`.
    fn lease(version: u64, account: &str, token: &str) -> HarnessGrant {
        HarnessGrant {
            harness: "antigravity".into(),
            account: account.into(),
            version,
            expires_at: None,
            files: vec![GrantFile {
                path: "{home}/.gemini/antigravity-acp/acp_token.json".into(),
                write: GrantWrite::Whole { body: format!("{}\n", json!({ "token": token, "refresh_token": "", "client_id": "", "client_secret": "" })) },
            }],
            revoked: false,
        }
    }

    /// Review #19849 m4: the `sessionStarted` the node matches as a literal
    /// (here, `begins_a_turn`, `crate::entries`, `crate::run_usage`) is the
    /// type the engine's `AgentEvent::SessionStarted` is written as, so a
    /// rename of it fails here, not silently in every follower.
    #[test]
    fn the_engines_session_started_is_written_as_the_literal_the_node_matches() {
        let event = serde_json::to_value(zeron_proto::AgentEvent::SessionStarted {
            harness: zeron_proto::HarnessId::Antigravity,
            model: "gemini-4-neon".into(),
            tools: Vec::new(),
            cwd: "/w".into(),
            session_id: "s-1".into(),
            assistant_message_id: "a-1".into(),
        })
        .unwrap();
        assert_eq!(event["type"], "sessionStarted", "{event}");
        assert!(begins_a_turn(&event));
    }

    /// Deferred M2 of Review 1 #18951 (Review #19849 N4), as the follower
    /// reads its journal: a `sessionStarted` the last process wrote, read
    /// after the next was bound (at or before where the journal stood then),
    /// settles nothing, so a lease written then still marks it not known;
    /// the new process's own settles it; and after the journal is begun
    /// again (a newer era, numbered from one), its first `sessionStarted`
    /// settles it, never leaving it starting.
    #[test]
    fn a_session_started_read_late_from_the_last_process_settles_nothing() {
        let dir = std::env::temp_dir().join(format!("pill-node-settle-late-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let paths = crate::harness_tools::Paths::with_home(&dir, std::path::PathBuf::new());
        let settings = Settings::default();
        let turn = |grant: HarnessGrant| crate::grants::take_turn(&paths, &settings, "antigravity", Some(&TurnAuth::Account { grant: Some(grant) })).unwrap();
        let started = json!({ "type": "sessionStarted" });
        let chat = format!("chat-{}", uuid::Uuid::new_v4());
        turn(lease(100, "pill-router:ag-a", "tok-a"));

        // Bound with the journal at 12; the last process's `sessionStarted`
        // (at 3) read late: still starting.
        crate::grants::bind_run_grant(&paths, &settings, &chat, "antigravity", crate::grants::RunAuth::Account, JournalAt { era: 1, seq: 12 }).expect("a lease");
        assert_eq!(journaled(&chat, THREAD, JournalAt { era: 1, seq: 3 }, &started, false, false, false), Journaled::HeldFirst);
        assert!(crate::grants::is_starting(&chat), "the last process's settles nothing");
        // Its own, after 12: settled.
        journaled(&chat, THREAD, JournalAt { era: 1, seq: 13 }, &started, true, false, false);
        assert!(!crate::grants::is_starting(&chat));
        crate::grants::forget_started(&chat);

        // Read late again, and a lease written meanwhile: not known.
        crate::grants::bind_run_grant(&paths, &settings, &chat, "antigravity", crate::grants::RunAuth::Account, JournalAt { era: 1, seq: 30 }).expect("a lease");
        journaled(&chat, THREAD, JournalAt { era: 1, seq: 30 }, &started, false, false, false);
        assert!(crate::grants::is_starting(&chat));
        turn(lease(101, "pill-router:ag-b", "tok-b"));
        assert_eq!(crate::grants::active_turn_grant(&chat), None, "it may have read A or B");
        crate::grants::forget_started(&chat);

        // The journal begun again since it was bound: its first
        // `sessionStarted`, numbered from one in era 2, settles it.
        crate::grants::bind_run_grant(&paths, &settings, &chat, "antigravity", crate::grants::RunAuth::Account, JournalAt { era: 1, seq: 30 }).expect("a lease");
        journaled(&chat, THREAD, JournalAt { era: 2, seq: 1 }, &started, false, false, false);
        assert!(!crate::grants::is_starting(&chat), "never left starting by a journal begun again");
        crate::grants::forget_started(&chat);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Residual M5 of Review 1 #18951: the follower settles a starting
    /// Antigravity process on its `sessionStarted` as the event comes, even
    /// where the event is held back ([`MESSAGE_FIRST`]) as a turn's first,
    /// so a lease written in that hold leaves what it was bound to standing.
    /// Any other event settles nothing.
    #[test]
    fn a_session_started_settles_the_sign_in_before_the_turns_first_events_are_held() {
        let dir = std::env::temp_dir().join(format!("pill-node-settle-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let paths = crate::harness_tools::Paths::with_home(&dir, std::path::PathBuf::new());
        let settings = Settings::default();
        let turn = |grant: HarnessGrant| crate::grants::take_turn(&paths, &settings, "antigravity", Some(&TurnAuth::Account { grant: Some(grant) })).unwrap();
        let chat = format!("chat-{}", uuid::Uuid::new_v4());
        turn(lease(100, "pill-router:ag-a", "tok-a"));
        let a = crate::grants::bind_run_grant(&paths, &settings, &chat, "antigravity", crate::grants::RunAuth::Account, JournalAt { era: 0, seq: 4 }).expect("a lease");
        assert!(crate::grants::is_starting(&chat));

        // What comes before its session starts settles nothing.
        assert_eq!(journaled(&chat, THREAD, JournalAt { era: 0, seq: 5 }, &json!({ "type": "textDelta", "text": "hi" }), false, true, false), Journaled::Merged);
        assert!(crate::grants::is_starting(&chat), "still starting");

        // Its session starts as the first event of a turn none is open for:
        // held for the message that started it, and settled as it comes.
        assert_eq!(journaled(&chat, THREAD, JournalAt { era: 0, seq: 6 }, &json!({ "type": "sessionStarted" }), false, false, false), Journaled::HeldFirst);
        assert!(!crate::grants::is_starting(&chat), "settled before the hold ends");
        // A lease written in the hold: what it read stands.
        turn(lease(101, "pill-router:ag-b", "tok-b"));
        assert_eq!(crate::grants::active_turn_grant(&chat), Some(a.clone()));

        // Bound again, its session starting while events are held already:
        // held behind them, and settled all the same.
        crate::grants::forget_started(&chat);
        let b = crate::grants::bind_run_grant(&paths, &settings, &chat, "antigravity", crate::grants::RunAuth::Account, JournalAt { era: 0, seq: 8 }).expect("a lease");
        assert_eq!(journaled(&chat, THREAD, JournalAt { era: 0, seq: 9 }, &json!({ "type": "sessionStarted" }), true, false, false), Journaled::Held);
        assert!(!crate::grants::is_starting(&chat));
        turn(lease(102, "pill-router:ag-c", "tok-c"));
        assert_eq!(crate::grants::active_turn_grant(&chat), Some(b));
        crate::grants::forget_started(&chat);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod release_held_queue {
    use super::*;

    /// A thread's engine as a release sees it: whether a turn runs, which
    /// gives fail once, and what was given, missed and kept. Looking at it
    /// changes nothing: only a give does.
    struct Fake {
        thread: ThreadId,
        /// Whether a turn runs now. A durable message given with none
        /// running begins one.
        running: Mutex<bool>,
        /// The running turn ends once this message's give is done.
        ends_after: Option<&'static str>,
        /// Whether the thread's turn is being stopped ([`Threads::stopping`]).
        stopping: Mutex<bool>,
        /// A stop begins once this message's give is done: the turn still
        /// shows running while it settles.
        stops_after: Option<&'static str>,
        /// Whether a turn a given message begins shows running at once.
        shows_begun: bool,
        tokenless: bool,
        /// Messages whose next give fails.
        fail_once: Mutex<Vec<String>>,
        given: Mutex<Vec<String>>,
        missed: Mutex<Vec<String>>,
        for_next_turn: Mutex<bool>,
        /// Messages the engine has not got to when given
        /// ([`HeldGiven::Later`]): their verdict is watched for.
        pending: Mutex<Vec<String>>,
        /// The messages whose frame the release answered.
        answered: Mutex<Vec<String>>,
        /// Whether the hub takes back what is handed back ([`hand_back`]).
        takes_returns: bool,
        /// What was handed back to the hub.
        returned: Mutex<Vec<String>>,
        /// The messages sent only for a running turn, their frames waiting
        /// ([`Threads::only_running`]).
        only_running: Vec<&'static str>,
    }

    impl Fake {
        fn new(running: bool) -> Self {
            Self {
                thread: "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap(),
                running: Mutex::new(running),
                ends_after: None,
                stopping: Mutex::new(false),
                stops_after: None,
                shows_begun: true,
                tokenless: false,
                fail_once: Mutex::new(Vec::new()),
                given: Mutex::new(Vec::new()),
                missed: Mutex::new(Vec::new()),
                for_next_turn: Mutex::new(false),
                pending: Mutex::new(Vec::new()),
                answered: Mutex::new(Vec::new()),
                takes_returns: false,
                returned: Mutex::new(Vec::new()),
                only_running: Vec::new(),
            }
        }

        fn returned(&self) -> Vec<String> {
            self.returned.lock().unwrap().clone()
        }

        fn given(&self) -> Vec<String> {
            self.given.lock().unwrap().clone()
        }

        fn missed_ids(&self) -> Vec<String> {
            self.missed.lock().unwrap().clone()
        }

        fn for_next_turn(&self) -> bool {
            *self.for_next_turn.lock().unwrap()
        }
    }

    #[async_trait::async_trait]
    impl Releaser for Fake {
        fn thread(&self) -> &ThreadId {
            &self.thread
        }

        fn turn_running(&self) -> bool {
            *self.running.lock().unwrap()
        }

        fn stopping(&self) -> bool {
            *self.stopping.lock().unwrap()
        }

        fn answered_already(&self, message: &MessageRow) -> bool {
            keeps_answered(&self.thread, message, false)
        }

        fn only_running(&self, message: &MessageRow) -> bool {
            self.only_running.contains(&message.id.as_str())
        }

        fn would_begin_tokenless(&self) -> bool {
            self.tokenless && !*self.running.lock().unwrap()
        }

        async fn give(&self, message: &MessageRow) -> anyhow::Result<HeldGiven> {
            let mut fail = self.fail_once.lock().unwrap();
            if let Some(at) = fail.iter().position(|id| *id == message.id) {
                fail.remove(at);
                anyhow::bail!("the engine refused {}", message.id);
            }
            let mut running = self.running.lock().unwrap();
            if !*running {
                assert!(!self.goes_only_into_a_turn(message), "{} only goes into a turn that runs, and began one", message.id);
                *running = self.shows_begun;
            }
            if self.ends_after == Some(message.id.as_str()) {
                *running = false;
            }
            if self.stops_after == Some(message.id.as_str()) {
                *self.stopping.lock().unwrap() = true;
            }
            self.given.lock().unwrap().push(message.id.clone());
            Ok(if self.pending.lock().unwrap().contains(&message.id) { HeldGiven::Later } else { HeldGiven::Now })
        }

        async fn give_past_action(&self, message: &MessageRow) -> anyhow::Result<()> {
            assert!(self.turn_running(), "{} only goes into the running turn", message.id);
            self.give(message).await.map(|_| ())
        }

        fn missed(&self, message: &MessageRow, _why: &str) -> anyhow::Result<()> {
            self.missed.lock().unwrap().push(message.id.clone());
            Ok(())
        }

        fn answer(&self, message: &MessageRow, _result: anyhow::Result<()>) {
            self.answered.lock().unwrap().push(message.id.clone());
        }

        fn say_held(&self, _queue: &VecDeque<MessageRow>) {}

        fn keep_for_next_turn(&self) {
            *self.for_next_turn.lock().unwrap() = true;
        }

        fn hand_back(&self, messages: Vec<MessageRow>) -> Vec<MessageRow> {
            if !self.takes_returns {
                return messages;
            }
            let (back, keep): (Vec<MessageRow>, Vec<MessageRow>) = messages.into_iter().partition(returnable);
            self.returned.lock().unwrap().extend(back.into_iter().map(|message| message.id));
            keep
        }
    }

    fn message(id: &str, sender: &MessageFrom, ephemeral: Option<bool>) -> MessageRow {
        MessageRow { id: id.into(), sender: serde_json::to_string(sender).unwrap(), text: "hi".into(), prompt: "hi".into(), words: None, steer: true, model: None, mentions: "[]".into(), ephemeral, files: "[]".into(), via: None, in_app: false, attachments: Vec::new(), via_from: None, sender_name: None, silent: false, attached: None, turn_id: None }
    }

    fn hubs(fake: &Fake) -> MessageFrom {
        MessageFrom::Thread { thread: fake.thread.clone() }
    }

    fn member() -> MessageFrom {
        MessageFrom::Member { member: "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap() }
    }

    /// Held `[A, D]`: `A` the hub's durable own whose frame was answered
    /// already ([`answered_already`]), `D` the member's durable message.
    fn held(fake: &Fake) -> VecDeque<MessageRow> {
        let answered = message("A", &hubs(fake), Some(false));
        assert!(fake.answered_already(&answered) && turn_only(&fake.thread, &answered));
        [answered, message("D", &member(), Some(false))].into()
    }

    /// Held `[A, D, N]`: [`held`]'s, and `N` the hub's nudge, only for the
    /// turn it was sent into.
    fn held_with_nudge(fake: &Fake) -> VecDeque<MessageRow> {
        let nudge = message("N", &hubs(fake), Some(true));
        assert!(!fake.answered_already(&nudge) && turn_only(&fake.thread, &nudge));
        let mut queue = held(fake);
        queue.push_back(nudge);
        queue
    }

    fn ids(queue: &VecDeque<MessageRow>) -> Vec<&str> {
        queue.iter().map(|message| message.id.as_str()).collect()
    }

    /// The system's own ([`MessageFrom::System`]): the only sender a held
    /// message is handed back from ([`returnable`]).
    fn system() -> MessageFrom {
        MessageFrom::System { summary: Some("Ask was answered".into()) }
    }

    /// [`held`], its `A` the system's own: one the node may hand back.
    fn held_system(fake: &Fake) -> VecDeque<MessageRow> {
        let mut queue = held(fake);
        queue[0].sender = serde_json::to_string(&system()).unwrap();
        assert!(fake.answered_already(&queue[0]) && turn_only(&fake.thread, &queue[0]));
        queue
    }

    /// B67 follow-up Review 2, P2-B (1): with no turn running, `D` behind
    /// `A` fails its first give. `A` is put back ahead of it, but nothing
    /// is kept for the hub's next turn: the follower tries again at its next
    /// pass (`D`'s frame was answered, so the hub would never send it
    /// again), `D` begins a turn, and `A` goes into it.
    #[tokio::test]
    async fn a_durable_message_whose_give_failed_behind_an_answered_hub_message_is_tried_again() {
        let fake = Fake::new(false);
        fake.fail_once.lock().unwrap().push("D".into());
        let (queue, given) = release_held(&fake, held(&fake)).await;
        assert!(given.is_err(), "the failed give is said, to be tried again");
        assert_eq!(ids(&queue), ["A", "D"], "both still held, in order");
        assert!(!fake.for_next_turn(), "never kept for the hub's next turn: the follower's retry is not skipped");
        assert!(fake.given().is_empty());

        let (queue, given) = release_held(&fake, queue).await;
        assert!(given.is_ok());
        assert_eq!(fake.given(), ["D"], "D tried again: it begins a turn");
        assert_eq!(ids(&queue), ["A"], "A put back for the turn D began");
        assert!(!fake.for_next_turn(), "a turn runs: A goes into it at the next release");

        let (queue, given) = release_held(&fake, queue).await;
        assert!(given.is_ok() && queue.is_empty());
        assert_eq!(fake.given(), ["D", "A"]);
        assert!(fake.missed_ids().is_empty(), "A never misses its turn");
    }

    /// B67 follow-up Review 2, P2-B (2): held `[X, A, D, N]` with a turn
    /// running, which ends once `X` (the member's) goes into it. `A`, met
    /// with no turn running, stops the release: all of `[A, D, N]` stays
    /// held, never kept for the hub's next turn, and neither `D` nor `N`
    /// goes (`D` would begin a turn `N` follows into, B112; and a stop
    /// settling must not see one begin). The follower's next pass, with no
    /// turn running, drops `N`, `D` begins a turn, `A` is put back in front,
    /// and goes into `D`'s turn at the pass after.
    #[tokio::test]
    async fn a_turn_that_ends_mid_release_stops_it_and_the_next_pass_settles_it() {
        let fake = Fake { ends_after: Some("X"), ..Fake::new(true) };
        let mut queue = held_with_nudge(&fake);
        queue.push_front(message("X", &member(), Some(false)));

        let (queue, given) = release_held(&fake, queue).await;
        assert!(given.is_ok());
        assert_eq!(fake.given(), ["X"], "X went into the turn, which then ended");
        assert_eq!(ids(&queue), ["A", "D", "N"], "the rest stays held, in order");
        assert!(!fake.for_next_turn(), "never kept for the hub's next turn: the follower's next pass settles it");
        assert!(fake.missed_ids().is_empty());

        let (queue, given) = release_held(&fake, queue).await;
        assert!(given.is_ok());
        assert_eq!(fake.missed_ids(), ["N"], "N only went into the turn that ended");
        assert_eq!(fake.given(), ["X", "D"], "D begins a turn");
        assert_eq!(ids(&queue), ["A"], "A put back at the front");
        assert!(!fake.for_next_turn(), "the turn D began runs: nothing waits for the hub's next turn");

        let (queue, given) = release_held(&fake, queue).await;
        assert!(given.is_ok() && queue.is_empty());
        assert_eq!(fake.given(), ["X", "D", "A"], "A goes into D's turn; N never does");
        assert_eq!(fake.missed_ids(), ["N"]);
    }

    /// B67 follow-up P2-2: a message only for the running turn that the
    /// engine has not decided on when its give returns
    /// ([`HeldGiven::Later`]) goes out of what is held, never twice, but
    /// its frame is not answered by the release, nor does it miss its turn
    /// there: the engine's verdict, watched for ([`watch_steer`]), answers
    /// it. What follows it goes on in order.
    #[tokio::test]
    async fn a_held_message_the_engine_has_not_decided_on_is_answered_by_its_verdict_not_the_release() {
        let fake = Fake::new(true);
        let nudge = message("N", &hubs(&fake), Some(true));
        let other = message("M", &hubs(&fake), Some(true));
        fake.pending.lock().unwrap().push("N".into());
        let queue: VecDeque<MessageRow> = [nudge, other, message("D", &member(), Some(false))].into();
        assert!(!fake.answered_already(&queue[1]), "M's frame waits");
        let (queue, given) = release_held(&fake, queue).await;
        assert!(given.is_ok() && queue.is_empty(), "{:?}", ids(&queue));
        assert_eq!(fake.given(), ["N", "M", "D"], "each given once, in order");
        assert_eq!(*fake.answered.lock().unwrap(), ["M"], "N's frame waits for the engine's word");
        assert!(fake.missed_ids().is_empty(), "nor did N miss its turn here");
    }

    /// Going past an action, a stop (or the thread about to leave its chat)
    /// that comes once `X` went: neither `D` nor `T` goes, both stay held in
    /// order, not refused, and go past the action once that is over.
    #[tokio::test]
    async fn a_release_past_an_action_stops_where_the_turn_begins_stopping() {
        let fake = Fake { stops_after: Some("X"), ..Fake::new(true) };
        let going: Vec<MessageRow> = ["X", "D", "T"].map(|id| message(id, &member(), Some(false))).into();
        // `N` waits behind the action, whatever comes of the rest.
        let mut queue: VecDeque<MessageRow> = going.clone().into();
        queue.push_front(message("N", &hubs(&fake), Some(true)));

        let past = release_past_action(&fake, &mut queue, going).await;
        assert_eq!(after_action_bypass(&past), (true, true), "still held, and still to go past an action");
        assert_eq!(fake.given(), ["X"]);
        assert_eq!(ids(&queue), ["N", "D", "T"]);

        *fake.stopping.lock().unwrap() = false;
        let going: Vec<MessageRow> = queue.iter().skip(1).cloned().collect();
        let past = release_past_action(&fake, &mut queue, going).await;
        assert_eq!(past.unwrap(), Bypassed::Held(true));
        assert_eq!(fake.given(), ["X", "D", "T"]);
        assert_eq!(ids(&queue), ["N"]);
    }

    /// One waits for the lock on nothing held as another lets it go: whichever
    /// is done with it last, no entry is left.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_empty_entry_goes_however_two_holders_of_its_lock_end() {
        let held = Arc::new(HeldQueues::default());
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        for round in 0..20_000 {
            let first = held.lock(&thread).await;
            let second = tokio::spawn({
                let (held, thread) = (held.clone(), thread.clone());
                async move { drop(held.lock(&thread).await) }
            });
            if round % 2 == 0 {
                tokio::task::yield_now().await;
            }
            drop(first);
            second.await.unwrap();
            assert_eq!(held.entries(), 0, "round {round}");
        }
    }

    /// One waits for the lock on nothing held as another lets it go, and puts
    /// a message in: it stays, however soon the one that waited is done.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_message_put_in_as_an_empty_queue_is_let_go_stays() {
        let held = Arc::new(HeldQueues::default());
        let thread = ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        for round in 0..20_000 {
            let first = held.lock(&thread).await;
            let second = tokio::spawn({
                let (held, thread) = (held.clone(), thread.clone());
                async move { held.lock(&thread).await.push_back(message("M", &member(), Some(false))) }
            });
            if round % 2 == 0 {
                tokio::task::yield_now().await;
            }
            drop(first);
            second.await.unwrap();
            assert_eq!(held.lock(&thread).await.drain(..).count(), 1, "round {round}");
        }
    }

    /// B67 follow-up P2-3: each thread's held messages have a lock of their
    /// own. One thread's lock held across a slow give (the engine's verdict
    /// awaited) holds up no other thread's; an emptied thread's entry goes
    /// once no one else holds or waits for its lock, and only then.
    #[tokio::test]
    async fn held_messages_lock_per_thread_and_let_go_of_empty_entries() {
        let held = HeldQueues::default();
        let a: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        let b: ThreadId = "thr_01BX5ZZKBKACTAV9WEVGEMMVRZ".parse().unwrap();
        let mut slow = held.lock(&a).await;
        slow.push_back(message("A1", &member(), Some(false)));
        let other = tokio::time::timeout(Duration::from_secs(1), held.lock(&b)).await.expect("B never waits on A's lock");
        assert!(other.is_empty());
        drop(other);
        assert_eq!(held.entries(), 1, "B's empty entry went with its lock");
        // A follower of A's own waits for A's lock, and keeps its entry.
        assert!(tokio::time::timeout(Duration::from_millis(50), held.lock(&a)).await.is_err(), "A's own wait for A's lock");
        let waiter = {
            let (held, a) = (&held, a.clone());
            async move {
                let mut queue = held.lock(&a).await;
                let ids: Vec<String> = queue.drain(..).map(|message| message.id).collect();
                ids
            }
        };
        let (_, ids) = tokio::join!(
            async {
                tokio::task::yield_now().await;
                assert_eq!(held.entries(), 1);
                drop(slow);
                // Not empty: kept, for the waiter.
                assert_eq!(held.entries(), 1);
            },
            waiter
        );
        assert_eq!(ids, ["A1"], "the waiter got what was held, in order");
        assert_eq!(held.entries(), 0, "emptied by the last holder: let go");

        // An empty entry is kept while another waits for its lock.
        let first = held.lock(&a).await;
        let second = async { held.lock(&a).await.len() };
        let (_, len) = tokio::join!(
            async {
                tokio::task::yield_now().await;
                drop(first);
                assert_eq!(held.entries(), 1, "kept for the one waiting for it");
            },
            second
        );
        assert_eq!(len, 0);
        assert_eq!(held.entries(), 0);
    }

    /// A watched steer's thread, for [`Threads::settle_watched`]'s tests.
    fn watched_thread() -> ThreadId {
        "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()
    }

    /// The member's message from a channel ([`member_on_channel`]).
    fn texted(id: &str) -> MessageRow {
        MessageRow { via: Some("imessage".into()), ..message(id, &member(), Some(false)) }
    }

    /// Given past an action, its verdict awaited: in the ledger with its
    /// message, its watch begun as `command`, its frame waiting on it.
    fn given_past_action(threads: &Threads, thread: &ThreadId, message: &MessageRow, command: &str) {
        threads.unconfirmed_steers.lock().unwrap().entry(thread.clone()).or_default().push_back((message.id.clone(), Some(message.clone())));
        threads.begin_steer_watch(thread, message, command);
        threads.defer(thread, &message.id, &format!("frame-{}", message.id));
    }

    const PAST_ACTION: SteerWatch = SteerWatch { hold_again: false, listed: true, past_action: true };

    /// B67 follow-up Review 1, P2-A (order 1): the member's message, sent
    /// again only for the running turn past an action, its verdict awaited
    /// with the thread's lock let go. The turn ends first, and its settle
    /// takes the ledger and holds the message again. The engine's refusal
    /// then finds it held by the node: it goes from there, once, never
    /// handed back too, and its frame is the verdict's to answer done. With
    /// no turn's end first, the refusal still finds it in the ledger and it
    /// misses its turn, as before.
    #[tokio::test]
    async fn a_refused_steer_the_turns_end_held_again_goes_once_from_the_node() {
        let threads = Threads::new();
        let thread = watched_thread();
        let message = texted("C");
        given_past_action(&threads, &thread, &message, "cmd-1");
        let mut queue = threads.held.lock(&thread).await;
        assert!(hold_again(&thread, &mut queue, untaken(threads.take_unconfirmed_steers(&thread)), "the turn ended of itself"), "the turn's end holds it again");
        let settled = threads.settle_watched(&thread, &mut queue, &message, "cmd-1", PAST_ACTION, Verdict::Refused("the turn ended".into()));
        assert_eq!(settled, Settled::NodeHolds, "never handed back beside the node's copy");
        assert_eq!(ids(&queue), ["C"], "held once, to go from the node");
        assert!(threads.has_deferred(&thread, "C"), "its frame waits for the verdict's answer, done");
        assert!(!threads.steer_watched(&thread, "C"), "the watch is over");
        drop(queue);

        let other = texted("D");
        given_past_action(&threads, &thread, &other, "cmd-2");
        let mut queue = threads.held.lock(&thread).await;
        let settled = threads.settle_watched(&thread, &mut queue, &other, "cmd-2", PAST_ACTION, Verdict::Refused("the turn ended".into()));
        assert_eq!(settled, Settled::Missed("the turn ended".into()), "still the ledger's: it missed its turn");
        assert_eq!(ids(&queue), ["C"], "nothing held for it");
        assert!(threads.take_unconfirmed_steers(&thread).is_empty(), "out of the ledger");
    }

    /// B67 follow-up Review 1, P2-A (order 2): the turn's end held the
    /// message again and the follower's release gives it before the
    /// engine's refusal comes. The new give takes the frame its earlier
    /// give left waiting, to answer done once; the refusal that comes after
    /// is no watch's, so the frame is never answered twice nor left
    /// unanswered. What only goes into a running turn is never held again
    /// from the ledger, so a give of it takes no frame over.
    #[tokio::test]
    async fn a_held_again_steer_the_node_gives_takes_its_frame_over_once() {
        let threads = Threads::new();
        let thread = watched_thread();
        let steer = texted("C");
        given_past_action(&threads, &thread, &steer, "cmd-1");
        threads.take_unconfirmed_steers(&thread);
        assert!(threads.takes_over_frame(&thread, &steer), "the node's give answers the frame left waiting");
        assert!(!threads.takes_over_frame(&thread, &steer), "once");
        let mut queue = threads.held.lock(&thread).await;
        let settled = threads.settle_watched(&thread, &mut queue, &steer, "cmd-1", PAST_ACTION, Verdict::Refused("the turn ended".into()));
        assert_eq!(settled, Settled::NotMine, "the late refusal settles nothing");
        assert!(queue.is_empty());
        drop(queue);

        let nudge = message("N", &MessageFrom::Thread { thread: thread.clone() }, Some(true));
        threads.begin_steer_watch(&thread, &nudge, "cmd-3");
        threads.defer(&thread, "N", "frame-N");
        assert!(!threads.takes_over_frame(&thread, &nudge), "only for the running turn: its own verdict answers it");
    }

    /// B67 follow-up Review 1, P2-B: a fork of the thread ends every watch
    /// of its steers, each with its message and the frame that waited on
    /// its verdict, so it settles them as it does what is held and answers
    /// each frame (Review 2 residual: none left waiting). A refusal coming
    /// after, even one that would hold its steer again
    /// ([`SteerWatch::hold_again`]), holds nothing in the new version.
    /// Another thread's watches, and their frames, are left as they are.
    #[tokio::test]
    async fn a_fork_ends_its_threads_steer_watches_so_a_late_refusal_holds_nothing() {
        let threads = Threads::new();
        let thread = watched_thread();
        let elsewhere: ThreadId = "thr_01BX5ZZKBKACTAV9WEVGEMMVRZ".parse().unwrap();
        let answer = message("A", &MessageFrom::Thread { thread: thread.clone() }, Some(false));
        given_past_action(&threads, &thread, &texted("C"), "cmd-c");
        threads.begin_steer_watch(&thread, &answer, "cmd-a");
        threads.begin_steer_watch(&elsewhere, &texted("E"), "cmd-e");
        threads.defer(&thread, "A", "frame-A");
        threads.defer(&elsewhere, "E", "frame-E");
        let mut taken: Vec<(String, Option<String>)> = threads.take_steer_watches(&thread).into_iter().map(|(watched, frame)| (watched.message.id, frame)).collect();
        taken.sort();
        // Each drained watch comes with the frame that waited on its
        // verdict, for the fork to answer (`answer_frame`): none is left
        // waiting on a verdict that no watch will settle now.
        assert_eq!(
            taken,
            [("A".to_owned(), Some("frame-A".to_owned())), ("C".to_owned(), Some("frame-C".to_owned()))],
            "each with its message and its frame, for the fork to settle and answer"
        );
        assert!(!threads.has_deferred(&thread, "A") && !threads.has_deferred(&thread, "C"), "no frame of a drained watch left waiting");
        assert!(threads.steer_watched(&elsewhere, "E"), "another thread's watch stays");
        assert!(threads.has_deferred(&elsewhere, "E"), "and its frame still waits on its verdict");
        let mut queue = threads.held.lock(&thread).await;
        let held_again = SteerWatch { hold_again: true, listed: false, past_action: false };
        assert_eq!(threads.settle_watched(&thread, &mut queue, &answer, "cmd-a", held_again, Verdict::Refused("the turn is gone".into())), Settled::NotMine);
        assert_eq!(threads.settle_watched(&thread, &mut queue, &texted("C"), "cmd-c", SteerWatch { hold_again: true, ..PAST_ACTION }, Verdict::Refused("the turn is gone".into())), Settled::NotMine);
        assert!(queue.is_empty(), "nothing of the replaced version held again");
        drop(queue);
        assert_eq!(threads.held.entries(), 0);
    }

    /// B67 follow-up Review 2 residual 1: a watched steer whose thread's
    /// row cannot be read is looked at again, said once and then at most
    /// every [`UNREAD_SAID_EVERY`], and given up on at the watch's
    /// deadline, never polled (nor warned of) until the node stops.
    #[test]
    fn an_unreadable_row_is_said_rarely_and_given_up_on_at_the_deadline() {
        let start = tokio::time::Instant::now();
        let by = start + crate::drive::RUN_WATCHED_FOR;
        let every = crate::drive::RUN_WATCHED_EVERY;
        let mut unread = UnreadRow::default();
        assert_eq!(unread.look(start, by), UnreadLook::Say, "said the first time");
        let quiet = (1..120).map(|look| unread.look(start + every * look, by)).filter(|look| *look == UnreadLook::Quiet).count();
        assert_eq!(quiet, 119, "quiet for every look within {UNREAD_SAID_EVERY:?} (looks every {every:?})");
        assert_eq!(unread.look(start + UNREAD_SAID_EVERY, by), UnreadLook::Say, "said again once {UNREAD_SAID_EVERY:?} has gone");
        assert_eq!(unread.look(start + UNREAD_SAID_EVERY + every, by), UnreadLook::Quiet);
        assert_eq!(unread.look(by, by), UnreadLook::GiveUp, "given up on at the deadline");
        assert_eq!(unread.look(by + every, by), UnreadLook::GiveUp);
        assert_eq!(unread.looks, 124, "each look counted");
    }

    /// B67 follow-up Review 1, Minor 4: a steer whose thread is gone is
    /// never held again, even one that would be on a refusal
    /// ([`SteerWatch::hold_again`]): out of the ledger, it missed its turn,
    /// and nothing is held (no entry left, no word of what is held).
    #[tokio::test]
    async fn a_steer_whose_thread_is_gone_is_never_held_again() {
        let threads = Threads::new();
        let thread = watched_thread();
        let message = texted("C");
        given_past_action(&threads, &thread, &message, "cmd-1");
        let mut queue = threads.held.lock(&thread).await;
        let settled = threads.settle_watched(&thread, &mut queue, &message, "cmd-1", SteerWatch { hold_again: true, ..PAST_ACTION }, Verdict::ThreadGone);
        assert_eq!(settled, Settled::Missed("the thread is gone".into()));
        assert!(queue.is_empty(), "never held again");
        drop(queue);
        assert_eq!(threads.held.entries(), 0, "no entry left for a thread that is gone");
        assert!(threads.take_unconfirmed_steers(&thread).is_empty(), "out of the ledger");
    }

    /// B112 kept with P2-B: held `[A, D, N]` and no turn running. `N` misses
    /// its turn before `D` begins another, so it never follows `D` into it;
    /// `A`, set aside, goes into `D`'s turn at the next release.
    #[tokio::test]
    async fn a_nudge_behind_a_durable_message_never_follows_it_into_the_turn_it_begins() {
        let fake = Fake::new(false);
        let (queue, given) = release_held(&fake, held_with_nudge(&fake)).await;
        assert!(given.is_ok());
        assert_eq!(fake.missed_ids(), ["N"]);
        assert_eq!(fake.given(), ["D"], "D begins a turn");
        assert_eq!(ids(&queue), ["A"], "A put back at the front");
        assert!(!fake.for_next_turn());

        let (queue, given) = release_held(&fake, queue).await;
        assert!(given.is_ok() && queue.is_empty());
        assert_eq!(fake.given(), ["D", "A"], "N is never given");
        assert_eq!(fake.missed_ids(), ["N"]);
    }

    /// Held `[X, D]`, both the member's durable messages, with a turn
    /// running and no message of the hub's own given before ahead: the turn
    /// ends while `X` goes into it. `D` is never given (after a stop, it
    /// would begin a turn right after it): it stays held, never kept for the
    /// hub's next turn, so the follower reads the turn's end and settles it
    /// before any release. After a real stop, [`settle_after_stop`] keeps
    /// `D` for the hub's next turn ([`give_kept`]). `Fake` has no settle:
    /// its second pass stands for a turn that ended of itself
    /// ([`settle_after_turn_end`]), where the next release, no turn
    /// running, gives `D`, beginning a turn.
    #[tokio::test]
    async fn a_durable_message_never_begins_a_turn_after_a_turn_end_mid_release() {
        let fake = Fake { ends_after: Some("X"), ..Fake::new(true) };
        let queue: VecDeque<_> = [message("X", &member(), Some(false)), message("D", &member(), Some(false))].into();

        let (queue, given) = release_held(&fake, queue).await;
        assert!(given.is_ok());
        assert_eq!(fake.given(), ["X"], "X went into the turn, which then ended");
        assert_eq!(ids(&queue), ["D"], "D stays held");
        assert!(!fake.for_next_turn(), "never kept for the hub's next turn: the follower settles the turn's end first");
        assert!(fake.missed_ids().is_empty());

        let (queue, given) = release_held(&fake, queue).await;
        assert!(given.is_ok() && queue.is_empty());
        assert_eq!(fake.given(), ["X", "D"], "with a turn that ended of itself settled, D begins a turn at the next release");
        assert!(fake.missed_ids().is_empty());
    }

    /// Held `[S, D]`, `S` sent only for a running turn, its frame waiting
    /// ([`Threads::only_running`]), `D` the member's as any. With a turn
    /// running, `S` goes into it, and its frame is answered then. With none,
    /// or once it ends as what is ahead goes, `S` misses it and its frame is
    /// answered, before `D` begins a turn: it never begins one itself, nor
    /// follows into `D`'s.
    #[tokio::test]
    async fn a_message_sent_only_for_a_running_turn_never_goes_from_what_is_held_into_another() {
        let held = || VecDeque::from([message("S", &member(), Some(false)), message("D", &member(), Some(false))]);
        let only = || vec!["S"];
        let answered = |fake: &Fake| fake.answered.lock().unwrap().clone();

        let fake = Fake { only_running: only(), ..Fake::new(true) };
        let (queue, given) = release_held(&fake, held()).await;
        assert!(given.is_ok() && queue.is_empty());
        assert_eq!((fake.given(), fake.missed_ids(), answered(&fake)), (vec!["S".to_owned(), "D".to_owned()], vec![], vec!["S".to_owned()]));

        let fake = Fake { only_running: only(), ..Fake::new(false) };
        let (queue, given) = release_held(&fake, held()).await;
        assert!(given.is_ok() && queue.is_empty());
        assert_eq!((fake.given(), fake.missed_ids(), answered(&fake)), (vec!["D".to_owned()], vec!["S".to_owned()], vec!["S".to_owned()]));

        let fake = Fake { only_running: only(), ends_after: Some("X"), ..Fake::new(true) };
        let mut queue = held();
        queue.push_front(message("X", &member(), Some(false)));
        let (queue, given) = release_held(&fake, queue).await;
        assert!(given.is_ok());
        assert_eq!((fake.given(), ids(&queue)), (vec!["X".to_owned()], vec!["S", "D"]), "the turn ended: the rest stays held");
        let (queue, given) = release_held(&fake, queue).await;
        assert!(given.is_ok() && queue.is_empty());
        assert_eq!((fake.given(), fake.missed_ids()), (vec!["X".to_owned(), "D".to_owned()], vec!["S".to_owned()]));

        // The engine refuses it into the turn that runs: handed back, never
        // tried again as the member's others are.
        let fake = Fake { only_running: only(), fail_once: Mutex::new(vec!["S".into()]), ..Fake::new(true) };
        let (queue, given) = release_held(&fake, held()).await;
        assert!(given.is_ok() && queue.is_empty());
        assert_eq!((fake.given(), fake.missed_ids(), answered(&fake)), (vec!["D".to_owned()], vec!["S".to_owned()], vec!["S".to_owned()]));
    }

    /// Held `[X, D]` with a turn running: a stop begins while `X` goes into
    /// it, the turn still showing running while the engine is told to stop
    /// (up to `TURN_STOP_SETTLE`). `D` is never given (it would wait in
    /// the engine's queue and begin a turn right after the stop): it stays
    /// held, never kept for the hub's next turn, for [`settle_after_stop`]
    /// to decide.
    #[tokio::test]
    async fn a_durable_message_stays_held_when_a_stop_begins_mid_release() {
        let fake = Fake { stops_after: Some("X"), ..Fake::new(true) };
        let queue: VecDeque<_> = [message("X", &member(), Some(false)), message("D", &member(), Some(false))].into();

        let (queue, given) = release_held(&fake, queue).await;
        assert!(given.is_ok());
        assert!(fake.turn_running(), "the stopping turn still shows running");
        assert_eq!(fake.given(), ["X"], "D is never given while the turn stops");
        assert_eq!(ids(&queue), ["D"], "D stays held");
        assert!(!fake.for_next_turn(), "never kept for the hub's next turn: the stop settles first");
        assert!(fake.missed_ids().is_empty());
    }

    /// A stop began between the follower's look and its lock on `held`:
    /// held `[A, D, N]` stay as they are, with or without a turn showing
    /// running. Nothing is given, missed, set aside or kept for the hub's
    /// next turn: [`settle_after_stop`] decides.
    #[tokio::test]
    async fn nothing_held_moves_while_a_stop_settles() {
        for running in [true, false] {
            let fake = Fake::new(running);
            *fake.stopping.lock().unwrap() = true;

            let (queue, given) = release_held(&fake, held_with_nudge(&fake)).await;
            assert!(given.is_ok());
            assert_eq!(ids(&queue), ["A", "D", "N"], "all of it stays held, in order (running: {running})");
            assert!(fake.given().is_empty() && fake.missed_ids().is_empty() && !fake.for_next_turn());
        }
    }

    /// Held `[X, D]` with no turn running: `X` begins one, and a stop
    /// begins once it is given. `D` stays held, never kept for the hub's
    /// next turn: the look for a stop mid-release does not hang on whether
    /// a turn ran when the release began (#24714, M1).
    #[tokio::test]
    async fn a_stop_begun_mid_release_holds_what_is_left_with_no_turn_running_at_first() {
        let fake = Fake { stops_after: Some("X"), ..Fake::new(false) };
        let queue: VecDeque<_> = [message("X", &member(), Some(false)), message("D", &member(), Some(false))].into();

        let (queue, given) = release_held(&fake, queue).await;
        assert!(given.is_ok());
        assert_eq!(fake.given(), ["X"], "X began a turn, which is now stopping");
        assert_eq!(ids(&queue), ["D"], "D stays held");
        assert!(!fake.for_next_turn(), "never kept for the hub's next turn: the stop settles first");
        assert!(fake.missed_ids().is_empty());
    }

    /// Held `[A, D]` with no turn running: `A` is set aside, `D` begins a
    /// turn the engine does not show yet, and a stop begins once it is
    /// given. `A` is put back, never kept for the hub's next turn: the stop
    /// settles first (#24714, M2).
    #[tokio::test]
    async fn an_answered_hub_message_set_aside_is_not_kept_while_a_stop_settles() {
        let fake = Fake { stops_after: Some("D"), shows_begun: false, ..Fake::new(false) };

        let (queue, given) = release_held(&fake, held(&fake)).await;
        assert!(given.is_ok());
        assert_eq!(fake.given(), ["D"]);
        assert_eq!(ids(&queue), ["A"], "A put back, still held");
        assert!(!fake.for_next_turn(), "never kept for the hub's next turn while the stop settles");
        assert!(fake.missed_ids().is_empty());
    }

    /// B112 with no message of the hub's own given before: held `[X, D, N]`
    /// with a turn running, which ends once `X` goes into it. Neither `D`
    /// nor `N` goes: `D` would begin a turn `N` follows into. The next
    /// pass, no turn running, drops `N` before `D` begins a turn; `N` is
    /// never given.
    #[tokio::test]
    async fn a_nudge_never_follows_a_durable_message_into_a_turn_begun_mid_release() {
        let fake = Fake { ends_after: Some("X"), ..Fake::new(true) };
        let nudge = message("N", &hubs(&fake), Some(true));
        assert!(!fake.answered_already(&nudge) && turn_only(&fake.thread, &nudge));
        let queue: VecDeque<_> = [message("X", &member(), Some(false)), message("D", &member(), Some(false)), nudge].into();

        let (queue, given) = release_held(&fake, queue).await;
        assert!(given.is_ok());
        assert_eq!(fake.given(), ["X"]);
        assert_eq!(ids(&queue), ["D", "N"], "the rest stays held, in order");
        assert!(!fake.for_next_turn());
        assert!(fake.missed_ids().is_empty());

        let (queue, given) = release_held(&fake, queue).await;
        assert!(given.is_ok() && queue.is_empty());
        assert_eq!(fake.missed_ids(), ["N"], "N only went into the turn that ended");
        assert_eq!(fake.given(), ["X", "D"], "D begins a turn; N never follows it");
        assert!(!fake.for_next_turn());
    }

    /// The guard holds back nothing while the turn still runs: held
    /// `[X, D, N]` all go into it, in order, in one release.
    #[tokio::test]
    async fn everything_held_goes_into_a_turn_that_keeps_running() {
        let fake = Fake::new(true);
        let queue: VecDeque<_> = [message("X", &member(), Some(false)), message("D", &member(), Some(false)), message("N", &hubs(&fake), Some(true))].into();
        let (queue, given) = release_held(&fake, queue).await;
        assert!(given.is_ok() && queue.is_empty());
        assert_eq!(fake.given(), ["X", "D", "N"]);
        assert!(fake.missed_ids().is_empty() && !fake.for_next_turn());
    }

    /// What does wait for the hub's next turn still does: with no turn
    /// running and no token, `D` cannot begin one, so `A` and `D` stay held,
    /// in order, kept for the hub's next turn; so is `A` alone, once `D`
    /// went, while the engine shows no turn.
    #[tokio::test]
    async fn what_cannot_begin_a_turn_waits_for_the_hubs_next() {
        let fake = Fake { tokenless: true, ..Fake::new(false) };
        let (queue, given) = release_held(&fake, held(&fake)).await;
        assert!(given.is_ok());
        assert_eq!(ids(&queue), ["A", "D"]);
        assert!(fake.for_next_turn(), "no token: it waits for the hub's next turn");
        assert!(fake.given().is_empty());

        // D begins a turn the engine does not show yet: A waits for the
        // hub's next turn, never tried again at once.
        let fake = Fake { shows_begun: false, ..Fake::new(false) };
        let (queue, given) = release_held(&fake, held(&fake)).await;
        assert!(given.is_ok());
        assert_eq!(fake.given(), ["D"]);
        assert_eq!(ids(&queue), ["A"]);
        assert!(fake.for_next_turn());
    }

    /// N1 (#26382): held `[A, D]` with no turn running, to a hub that takes
    /// back what was held. `D` begins a turn the engine does not show yet;
    /// `A`, with no turn to take it, is handed back to the hub, out of what
    /// is held, never kept for a next turn that may not come, and never
    /// given here.
    #[tokio::test]
    async fn an_answered_hub_message_with_no_turn_to_take_it_is_handed_back() {
        let fake = Fake { shows_begun: false, takes_returns: true, ..Fake::new(false) };
        let (queue, given) = release_held(&fake, held_system(&fake)).await;
        assert!(given.is_ok());
        assert_eq!(fake.given(), ["D"], "A is never given by the node");
        assert_eq!(fake.returned(), ["A"]);
        assert!(queue.is_empty(), "A is held no longer: {:?}", ids(&queue));
        assert!(!fake.for_next_turn(), "nothing waits for the hub's next turn");
        assert!(fake.missed_ids().is_empty() && fake.answered.lock().unwrap().is_empty(), "no frame to answer: it was answered before");

        // With no token too: A is handed back, D waits for the hub's next
        // turn as before.
        let fake = Fake { tokenless: true, takes_returns: true, ..Fake::new(false) };
        let (queue, given) = release_held(&fake, held_system(&fake)).await;
        assert!(given.is_ok());
        assert_eq!(fake.returned(), ["A"]);
        assert_eq!(ids(&queue), ["D"]);
        assert!(fake.for_next_turn(), "D, with no token, waits for the hub's next turn");
        assert!(fake.given().is_empty());
    }

    /// N1: what is handed back only when nothing else decides. A give that
    /// failed is tried again (A put back, nothing handed back); a stop
    /// begun mid-release settles first; and one with files, which its
    /// words alone would not carry, waits for the hub's next turn.
    #[tokio::test]
    async fn an_answered_hub_message_is_handed_back_only_once_nothing_else_decides() {
        let fake = Fake { takes_returns: true, ..Fake::new(false) };
        fake.fail_once.lock().unwrap().push("D".into());
        let (queue, given) = release_held(&fake, held_system(&fake)).await;
        assert!(given.is_err());
        assert_eq!(ids(&queue), ["A", "D"]);
        assert!(fake.returned().is_empty(), "a failed give is tried again first");

        let fake = Fake { stops_after: Some("D"), shows_begun: false, takes_returns: true, ..Fake::new(false) };
        let (queue, given) = release_held(&fake, held_system(&fake)).await;
        assert!(given.is_ok());
        assert_eq!(ids(&queue), ["A"]);
        assert!(fake.returned().is_empty() && !fake.for_next_turn(), "the stop settles first");

        let fake = Fake { shows_begun: false, takes_returns: true, ..Fake::new(false) };
        let mut queue = held_system(&fake);
        queue[0].files = r#"[{"id":"att_1"}]"#.into();
        let (queue, given) = release_held(&fake, queue).await;
        assert!(given.is_ok());
        assert!(fake.returned().is_empty());
        assert_eq!(ids(&queue), ["A"]);
        assert!(fake.for_next_turn(), "with files, it waits for the hub's next turn as before");
    }

    /// N1: a held frame says what is handed back among what is held, once,
    /// with its words; only a message with no files is handed back.
    #[test]
    fn a_held_frame_says_what_is_handed_back_with_its_words() {
        let fake = Fake::new(false);
        let queue = held(&fake);
        let mut back = message("B", &system(), Some(false));
        back.text = "Ask was answered".into();
        let frame = held_frame(&fake.thread, &queue, &[back.clone(), queue[0].clone()], 7);
        assert_eq!(frame.messages, ["A", "D", "B"]);
        assert_eq!(frame.returned.iter().map(|message| (message.id.as_str(), message.text.as_str())).collect::<Vec<_>>(), [("B", "Ask was answered"), ("A", "hi")]);
        assert_eq!(frame.at, 7);
        assert!(held_frame(&fake.thread, &queue, &[], 7).returned.is_empty());
        assert!(returnable(&back));
        // Review 2 P1-A: only the system's own, never what came in on a
        // line or what the thread's own sender names.
        assert!(!returnable(&queue[0]), "the thread's own sender: someone on its line");
        let mut on_a_line = back.clone();
        on_a_line.via = Some("telegram".into());
        assert!(!returnable(&on_a_line));
        back.files = String::new();
        assert!(returnable(&back), "no files said");
        back.files = r#"[{"id":"att_1"}]"#.into();
        assert!(!returnable(&back));
        back.files = "[]".into();
        back.attachments = vec!["/tmp/a.png".into()];
        assert!(!returnable(&back));
    }
}

#[cfg(test)]
mod returned_back {
    //! N1 Step 4 (P2-2): the node's own hand-back, on real [`Threads`],
    //! [`crate::link::Link`] and [`crate::store::Store`], never a fake.
    use super::*;
    use crate::link::Link;

    fn thread() -> ThreadId {
        "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()
    }

    /// The system's durable own (an ask's answer), its frame answered.
    fn hubs(id: &str) -> MessageRow {
        let sender = serde_json::to_string(&MessageFrom::System { summary: Some("Ask was answered".into()) }).unwrap();
        MessageRow { id: id.into(), sender, text: format!("words of {id}"), prompt: format!("words of {id}"), words: None, steer: true, model: None, mentions: "[]".into(), ephemeral: Some(false), files: "[]".into(), via: None, in_app: false, attachments: Vec::new(), via_from: None, sender_name: None, silent: false, attached: None, turn_id: None }
    }

    fn members(id: &str) -> MessageRow {
        MessageRow { sender: serde_json::to_string(&MessageFrom::Member { member: "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap() }).unwrap(), ..hubs(id) }
    }

    fn ids(messages: &[MessageRow]) -> Vec<&str> {
        messages.iter().map(|message| message.id.as_str()).collect()
    }

    fn link(takes: Option<bool>) -> Link {
        let link = Link::new();
        if let Some(takes) = takes {
            link.set_hub_takes_returns(takes);
        }
        link
    }

    /// To a hub that takes them, the hub's own given before go back, in
    /// order, and what has files stays; to one that does not, all stay.
    #[test]
    fn hand_back_follows_what_the_hub_said() {
        let threads = Threads::new();
        let mut with_files = hubs("F");
        with_files.files = r#"[{"id":"att_1"}]"#.into();
        let kept = hand_back_on(&threads, &link(Some(true)), &thread(), vec![hubs("A"), with_files.clone(), hubs("B")]);
        assert_eq!(ids(&kept), ["F"]);
        assert_eq!(ids(&threads.returned_of(&thread())), ["A", "B"]);

        let threads = Threads::new();
        let kept = hand_back_on(&threads, &link(Some(false)), &thread(), vec![hubs("A"), hubs("B")]);
        assert_eq!(ids(&kept), ["A", "B"]);
        assert!(threads.returned_of(&thread()).is_empty());
        let kept = hand_back_on(&threads, &link(None), &thread(), vec![hubs("A")]);
        assert_eq!(ids(&kept), ["A"], "a release hands nothing back before a hub said");
    }

    /// M2: a welcome without the feature racing releases that hand back.
    /// However they interleave, each message ends up exactly once either
    /// kept by its release or drained to be held again, and nothing is
    /// left handed back to a hub that never takes it.
    #[test]
    fn a_refusing_welcome_racing_hand_backs_strands_nothing() {
        for round in 0..50 {
            let threads = Arc::new(Threads::new());
            let link = Arc::new(link(Some(true)));
            let releases = {
                let (threads, link) = (threads.clone(), link.clone());
                std::thread::spawn(move || {
                    let mut kept = Vec::new();
                    for n in 0..200 {
                        kept.extend(hand_back_on(&threads, &link, &thread(), vec![hubs(&format!("m{n}"))]));
                    }
                    kept
                })
            };
            for _ in 0..round {
                std::thread::yield_now();
            }
            link.set_hub_takes_returns(false);
            let drained = drain_returned(&threads).remove(&thread()).unwrap_or_default();
            let kept = releases.join().unwrap();
            let left = threads.returned_of(&thread());
            assert!(left.is_empty(), "round {round}: stranded {:?}", ids(&left));
            let mut all: Vec<&str> = ids(&kept).into_iter().chain(ids(&drained)).collect();
            all.sort_unstable();
            let mut want: Vec<String> = (0..200).map(|n| format!("m{n}")).collect();
            want.sort_unstable();
            assert_eq!(all, want, "round {round}: each once");
        }
    }

    /// Review 2 P1-A: what the thread's own sender names (someone outside
    /// on its line, whether or not it says which) and what the thread sent
    /// itself (told as the system's, under [`SELF_SENT`]) are never handed
    /// back, whatever the hub says: a hub that no longer remembers sending
    /// one would tell it as the system's own, without its line. It waits for
    /// the hub's next turn, as before; so does the system's own on a line.
    #[test]
    fn only_the_systems_own_with_no_line_is_ever_handed_back() {
        let mut outside = hubs("O");
        outside.sender = serde_json::to_string(&MessageFrom::Thread { thread: thread() }).unwrap();
        outside.via = Some("telegram".into());
        let mut no_line = hubs("N");
        no_line.sender = serde_json::to_string(&MessageFrom::Thread { thread: thread() }).unwrap();
        let mut its_own = hubs("S");
        its_own.sender = serde_json::to_string(&MessageFrom::System { summary: Some(SELF_SENT.into()) }).unwrap();
        let mut systems_on_a_line = hubs("L");
        systems_on_a_line.via = Some("imessage".into());
        for message in [outside, no_line, its_own, systems_on_a_line] {
            assert!(keeps_answered(&thread(), &message, false), "{}: the hub's durable own, answered", message.id);
            let threads = Threads::new();
            let kept = hand_back_on(&threads, &link(Some(true)), &thread(), vec![message.clone()]);
            assert_eq!(ids(&kept), [message.id.as_str()], "kept for the hub's next turn");
            assert!(hand_back_cut(&threads, &link(Some(true)), &thread(), message.clone()).is_some(), "{}: held as the node starts", message.id);
            assert!(threads.returned_of(&thread()).is_empty());
        }
    }

    /// The hub's durable own put back as the node starts: handed back before
    /// any hub said and to one that takes it; held to one that does not.
    /// The member's, and one whose frame still waits, are always held.
    #[test]
    fn a_cut_turns_answered_message_is_handed_back_unless_the_hub_refuses() {
        for (takes, back) in [(None, true), (Some(true), true), (Some(false), false)] {
            let threads = Threads::new();
            let held = hand_back_cut(&threads, &link(takes), &thread(), hubs("A"));
            assert_eq!(held.is_none(), back, "{takes:?}");
            assert_eq!(threads.returned_of(&thread()).len(), usize::from(back));
        }
        let threads = Threads::new();
        assert!(hand_back_cut(&threads, &link(Some(true)), &thread(), members("D")).is_some());
        threads.defer(&thread(), "A", "frame-1");
        assert!(hand_back_cut(&threads, &link(Some(true)), &thread(), hubs("A")).is_some(), "its frame hands it back");
        assert!(threads.returned_of(&thread()).is_empty());
    }

    /// M3: a hub that takes nothing back has what was handed back held for
    /// its next turn ahead of what is held, in its own order, and said so.
    #[tokio::test]
    async fn what_a_refusing_hub_is_not_handed_is_held_again_ahead() {
        let threads = Threads::new();
        let link = link(Some(true));
        assert!(hand_back_on(&threads, &link, &thread(), vec![hubs("A"), hubs("B")]).is_empty());
        threads.held.lock(&thread()).await.push_back(members("X"));
        link.set_hub_takes_returns(false);
        for (thread, messages) in drain_returned(&threads) {
            hold_again_ahead(&threads, &link, &thread, messages).await;
        }
        let held: Vec<String> = threads.held.lock(&thread()).await.iter().map(|message| message.id.clone()).collect();
        assert_eq!(held, ["A", "B", "X"]);
        assert!(threads.for_next_turn(&thread()));
        assert!(threads.returned_of(&thread()).is_empty());
        let said = link.take_helds_for_test(false);
        assert_eq!(said.last().map(|frame| frame.messages.clone()), Some(vec!["A".into(), "B".into(), "X".into()]));
        assert!(said.last().is_some_and(|frame| frame.returned.is_empty()));
    }

    /// The hub's word: what it took is held no longer (what it did not
    /// take stays, said again), and the store notes it arrived, so a
    /// restart never puts it back.
    #[test]
    fn what_the_hub_took_is_let_go_and_noted_arrived() {
        let dir = std::env::temp_dir().join(format!("pill-node-returned-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = crate::store::Store::open(&dir.join("node.sqlite3")).unwrap();
        for id in ["A", "B"] {
            store.add_message(&thread(), &hubs(id)).unwrap();
        }
        let put_back = |store: &crate::store::Store| store.steers_to_put_back(&thread()).unwrap().into_iter().map(|(message, _)| message.id).collect::<Vec<_>>();
        assert_eq!(put_back(&store), ["A", "B"]);

        let threads = Threads::new();
        let link = link(Some(true));
        assert!(hand_back_on(&threads, &link, &thread(), vec![hubs("A"), hubs("B")]).is_empty());
        let gone = take_returned(&threads, &HeldReturned { thread: thread(), messages: vec!["A".into(), "Z".into()] });
        assert_eq!(ids(&gone), ["A"], "only what was handed back");
        assert_eq!(ids(&threads.returned_of(&thread())), ["B"]);
        note_returned_taken(&store, &thread(), &gone);
        assert_eq!(put_back(&store), ["B"], "A never put back again");

        say_held_on(&link, &threads, &thread(), &VecDeque::new());
        let frame = link.take_helds_for_test(false).pop().unwrap();
        assert_eq!((frame.messages, ids(&threads.returned_of(&thread()))), (vec!["B".to_owned()], vec!["B"]));
        assert_eq!(frame.returned.iter().map(|message| message.id.as_str()).collect::<Vec<_>>(), ["B"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod kill_relief {
    use super::kill_relief_said;
    use crate::process::kill_of;

    /// C4: a plain `SIGKILL` lets idle sessions go as an out-of-memory kill
    /// does, but never says it ran out of memory.
    #[test]
    fn a_plain_sigkill_relieves_memory_without_blaming_it() {
        for sigkill in ["Claude exited unexpectedly (killed by signal 9)", "Codex exited unexpectedly (exit code 137)", "exit status 137"] {
            let kill = kill_of(sigkill).expect("a kill lets idle sessions go");
            let said = kill_relief_said(kill);
            assert!(!said.contains("out of memory"), "{sigkill}: {said}");
            assert!(said.contains("SIGKILL"), "{said}");
        }
        for oom in ["Codex exited unexpectedly (exit code 137): out of memory", "OOM-killed", "oom-kill"] {
            let kill = kill_of(oom).expect("an out-of-memory kill lets idle sessions go");
            assert!(kill_relief_said(kill).starts_with("out of memory"), "{oom}");
        }
        assert!(kill_of("Claude exited unexpectedly (exit code 1): boom").is_none());
    }
}

/// n1 (NH-4b Review 2 residual, `#28139`; Step 4 P2-1, m-1): a follower
/// takes a note told its thread before anything of its chat, even when both
/// are ready in the same poll, one note at a time and in the order told, so
/// a `Note::Rechat` waiting (a fresh follower, or rapid `A→B→C` moves) is
/// never passed by the new chat's `sessionStarted` or the subagents it
/// starts, and what is told behind a `Rechat` stays for the follower of the
/// chat it moved to.
#[cfg(test)]
mod rechat_first {
    use tokio::sync::mpsc;

    use super::{Note, Woken, note_first};

    fn rechat(from: &str, to: &str, drains: bool) -> Note {
        Note::Rechat { from: from.into(), to: to.into(), drains }
    }

    fn named(note: &Note) -> String {
        match note {
            Note::Rechat { from, to, drains } => format!("rechat {from}>{to} {drains}"),
            Note::DrainEnded { chat, finished } => format!("drained {chat} {finished}"),
            Note::Look => "look".into(),
            _ => "other".into(),
        }
    }

    fn woken<T: std::fmt::Debug>(woken: Woken<T>) -> String {
        match woken {
            Woken::Note(Some(note)) => named(&note),
            Woken::Note(None) => "closed".into(),
            Woken::Chat(chat) => format!("chat {chat:?}"),
        }
    }

    /// Both ready in the same poll: the note goes first, every time, and the
    /// chat is taken once no note waits.
    #[tokio::test]
    async fn a_note_ready_with_the_chat_is_taken_first() {
        let (tx, mut notes) = mpsc::unbounded_channel();
        for _ in 0..64 {
            tx.send(rechat("chat-a", "chat-b", true)).ok().unwrap();
            assert_eq!(woken(note_first(&mut notes, std::future::ready("sessionStarted")).await), "rechat chat-a>chat-b true");
        }
        assert_eq!(woken(note_first(&mut notes, std::future::ready("sessionStarted")).await), "chat \"sessionStarted\"");
        drop(tx);
        assert_eq!(woken(note_first(&mut notes, std::future::pending::<()>()).await), "closed");
    }

    /// Both wake the same parked wait: nothing was waiting at the first poll
    /// (`try_recv` saw `Empty`), so the note is taken by the `biased` select
    /// itself, ahead of a chat that became ready with it, every time.
    /// Polled by hand outside a runtime, so tokio's per-task budget never
    /// makes a read look not ready.
    #[test]
    fn a_note_waking_a_parked_wait_with_the_chat_is_taken_first() {
        use std::future::Future;
        use std::task::{Context, Poll, Waker};

        let (tx, mut notes) = mpsc::unbounded_channel();
        let mut cx = Context::from_waker(Waker::noop());
        for _ in 0..64 {
            let (chat_tx, chat_rx) = tokio::sync::oneshot::channel::<&str>();
            let mut wait = std::pin::pin!(note_first(&mut notes, chat_rx));
            assert!(wait.as_mut().poll(&mut cx).is_pending(), "nothing was ready, the wait parks in the select");
            tx.send(rechat("chat-a", "chat-b", true)).ok().unwrap();
            chat_tx.send("sessionStarted").unwrap();
            let Poll::Ready(woke) = wait.as_mut().poll(&mut cx) else { panic!("both were ready, the wait stayed parked") };
            assert_eq!(woken(woke), "rechat chat-a>chat-b true");
        }
    }

    /// A task whose budget is spent (many ready reads in one poll, no
    /// yield, as on a backlog or a replay after `Lagged`): a note already
    /// waiting is still taken first, never left reading as not ready while
    /// a chat event goes ahead of it (m-a).
    #[tokio::test]
    async fn a_waiting_note_is_taken_first_on_a_spent_budget() {
        use std::future::Future;
        use std::task::Poll;

        let (busy_tx, mut busy) = mpsc::unbounded_channel::<u32>();
        for n in 0..1024 {
            busy_tx.send(n).ok().unwrap();
        }
        let (tx, mut notes) = mpsc::unbounded_channel();
        tx.send(rechat("chat-a", "chat-b", true)).ok().unwrap();
        let polled = std::future::poll_fn(|cx| {
            let mut read = 0;
            while let Poll::Ready(Some(_)) = busy.poll_recv(cx) {
                read += 1;
            }
            assert!(read < 1024, "the task's budget was spent with reads still waiting");
            let wait = std::pin::pin!(note_first(&mut notes, std::future::ready("replayed event")));
            Poll::Ready(wait.poll(cx).map(woken))
        })
        .await;
        assert_eq!(polled, Poll::Ready("rechat chat-a>chat-b true".to_string()));
        drop(tx);
    }

    /// Rapid `A→B→C` moves told before the follower reads its chat: it takes
    /// the first move alone and lets go of that chat; the drain's end and the
    /// next move stay in `notes`, in order, for the follower of the chat it
    /// moved to, each still taken before that chat's first event.
    #[tokio::test]
    async fn what_is_told_behind_a_move_stays_for_the_next_chats_follower() {
        let (tx, mut notes) = mpsc::unbounded_channel();
        for note in [rechat("chat-a", "chat-b", true), Note::DrainEnded { chat: "chat-a".into(), finished: true }, rechat("chat-b", "chat-c", false)] {
            tx.send(note).ok().unwrap();
        }
        // The follower of `A` stops at the move (`follow` → `Ok(true)`).
        assert_eq!(woken(note_first(&mut notes, std::future::ready("event of A")).await), "rechat chat-a>chat-b true");
        // The follower of the chat it moved to, the same `notes`.
        let mut taken = Vec::new();
        for _ in 0..3 {
            taken.push(woken(note_first(&mut notes, std::future::ready("sessionStarted of C")).await));
        }
        assert_eq!(taken, ["drained chat-a true", "rechat chat-b>chat-c false", "chat \"sessionStarted of C\""]);
        drop(tx);
    }
}

/// What is held for a thread whose foreground moves to another chat never goes
/// into the chat it left, and goes into the one it runs in now: on a node and
/// an engine of the test's own, its stand-in the thread's harness.
#[cfg(test)]
mod held_across_a_move {
    use super::*;
    use crate::node::test_node::{Place, chat_in_engine, run_up};

    /// The member's durable message, sent in on a channel when `via` says so.
    fn members(id: &str, via: Option<&str>) -> MessageRow {
        let sender = MessageFrom::Member { member: "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap() };
        MessageRow { id: id.into(), sender: serde_json::to_string(&sender).unwrap(), text: "hi".into(), prompt: "hi".into(), words: None, steer: true, model: None, mentions: "[]".into(), ephemeral: Some(false), files: "[]".into(), via: via.map(str::to_owned), in_app: false, attachments: Vec::new(), via_from: None, sender_name: None, silent: false, attached: None, turn_id: None }
    }

    async fn hold(node: &Arc<Node>, thread: &ThreadId, message: MessageRow) {
        node.store().add_message(thread, &message).unwrap();
        node.threads.held.lock(thread).await.push_back(message);
    }

    async fn held(node: &Arc<Node>, thread: &ThreadId) -> Vec<String> {
        node.threads.held.lock(thread).await.iter().map(|message| message.id.clone()).collect()
    }

    /// `row`'s chat, made in the engine, and the node knowing it is.
    async fn made(node: &Arc<Node>, row: &ThreadRow) {
        chat_in_engine(node, &row.chat, std::path::Path::new(&row.folder)).await;
        node.threads.note_created(&row.chat);
    }

    /// A thread of the node's in a chat of its own, in the engine, and `row`
    /// as it stands in the chat it is to move to: only a name yet, as a chat
    /// beside one left draining is until the handoff's turn makes it.
    async fn moving_on(place: &Place, node: &Arc<Node>, name: &str) -> (ThreadRow, ThreadRow) {
        let old = place.thread(node.store(), name, None);
        let new = ThreadRow { chat: format!("{}-new", old.chat), ..old.clone() };
        made(node, &old).await;
        (old, new)
    }

    /// [`moving_on`], the chat it is to move to in the engine too.
    async fn two_chats(place: &Place, node: &Arc<Node>, name: &str) -> (ThreadRow, ThreadRow) {
        let (old, new) = moving_on(place, node, name).await;
        made(node, &new).await;
        (old, new)
    }

    /// The hub's turn that moved the thread, given in the chat it runs in now,
    /// as its start goes on once it has moved: the chat made if the engine has
    /// it not, its message `m1` given, then what was kept for it.
    async fn moved_turn_starts(node: &Arc<Node>, thread: &ThreadId) {
        turn_starts(node, thread, "go on").await;
    }

    /// A turn the hub starts in `thread`, its message `m1` saying `text`.
    async fn turn_starts(node: &Arc<Node>, thread: &ThreadId, text: &str) {
        let order = json!({
            "id": uuid::Uuid::new_v4().to_string(),
            "thread": thread,
            "message": { "id": "m1", "from": { "kind": "system" }, "text": text },
            "token": "a-token",
            "ask_before": pill_proto::wire::AskBefore::Nothing,
        });
        crate::drive::start_for_test(node, serde_json::from_value(order).unwrap()).await.unwrap();
    }

    /// The ids of the messages `chat`'s transcript shows, in order.
    async fn shown(node: &Node, chat: &str) -> Vec<String> {
        let mut frames = node.engine.watch(engine::WATCH_TRANSCRIPT, json!({ "chatId": chat })).await.unwrap();
        let first = tokio::time::timeout(Duration::from_secs(5), frames.recv()).await.unwrap().unwrap();
        let entries = first["reset"].as_array().cloned().unwrap_or_default();
        entries.iter().filter(|entry| entry["entry"]["role"] == "user" || entry["role"] == "user").filter_map(|entry| entry["id"].as_str().map(str::to_owned)).collect()
    }

    /// Longer than the follower goes without a look at what is held.
    async fn looked_at() {
        tokio::time::sleep(Duration::from_millis(2500)).await;
    }

    /// `id`, held, goes into `new`'s chat behind the turn that moved the
    /// thread there, once that has started, and never into `old`'s.
    async fn goes_behind_the_moved_turn(node: &Arc<Node>, id: &str, old: &ThreadRow, new: &ThreadRow, what: &str) {
        looked_at().await;
        assert_eq!(held(node, &old.thread).await, [id], "{what}: held until that turn starts");
        assert!(untouched(node, &new.chat), "{what}: nothing begun ahead of it");
        moved_turn_starts(node, &old.thread).await;
        until(&format!("{what}: it goes from what is held"), async || held(node, &old.thread).await.is_empty()).await;
        until(&format!("{what}: both in the new chat, in order"), async || shown(node, &new.chat).await == ["m1", id]).await;
        assert!(untouched(node, &old.chat), "{what}: never the chat it left");
    }

    /// Nothing ever ran in `chat`, nor was put in its engine's hands.
    fn untouched(node: &Node, chat: &str) -> bool {
        node.engine.journal_tail(chat) == Some(None) && !node.engine.turn_running(chat) && !node.engine.has_process(chat)
    }

    async fn runs(node: &Node, chat: &str) {
        let mut journal = node.engine.journal(chat, 0).unwrap();
        tokio::time::timeout(Duration::from_secs(20), journal.next()).await.expect("a turn begins in the chat").expect("the engine is up");
    }

    async fn until(what: &str, mut so: impl AsyncFnMut() -> bool) {
        let by = Instant::now() + Duration::from_secs(20);
        while !so().await {
            assert!(Instant::now() < by, "never: {what}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// The thread's follower is up, in the chat its row names now.
    async fn followed(node: &Arc<Node>, thread: &ThreadId) {
        ensure(node, thread);
        until("the thread is followed", async || node.store().live_thread_ids().unwrap().contains(thread)).await;
    }

    /// The thread moved before its follower was told: a release by the chat it
    /// left gives nothing, and leaves what is held as it is; by the chat it
    /// runs in, it goes. A thread that is gone is given nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_release_by_a_chat_the_thread_left_gives_nothing() {
        let place = Place::new("held-stale-chat");
        let node = place.node().await;
        let (old, new) = two_chats(&place, &node, "moves").await;
        hold(&node, &old.thread, members("D", Some("imessage"))).await;
        assert!(node.store().set_thread_chat_at(&old.thread, &new.chat, 0).unwrap());

        assert!(release(&node, &old).await.unwrap(), "still held");
        let past = release_action_bypass(&node, &old).await;
        assert_eq!(past.as_ref().ok(), Some(&Bypassed::NotTried));
        assert_eq!(after_action_bypass(&past), (true, true), "still held, and still to go past an action");
        assert_eq!(held(&node, &old.thread).await, ["D"]);
        assert!(untouched(&node, &old.chat));

        assert!(!release(&node, &new).await.unwrap(), "given in the chat it runs in");
        assert!(held(&node, &old.thread).await.is_empty());
        runs(&node, &new.chat).await;
        assert!(untouched(&node, &old.chat), "never the chat it left");

        let (gone, _) = two_chats(&place, &node, "gone").await;
        hold(&node, &gone.thread, members("G", Some("imessage"))).await;
        node.store().forget_thread(&gone.thread).unwrap();
        assert!(release(&node, &gone).await.unwrap());
        assert_eq!(release_action_bypass(&node, &gone).await.unwrap(), Bypassed::NotTried);
        assert!(untouched(&node, &gone.chat));
    }

    /// The follower of the chat left has the message to give as its thread
    /// moves, whether the move is in the store before it hears of the message
    /// or only after: it lets go without giving it, and the follower of the
    /// new chat, told nothing of it since, gives it there.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_is_held_as_the_thread_moves_goes_into_the_new_chat() {
        let place = Place::new("held-rechat");
        let node = place.node().await;
        for moved_first in [true, false] {
            let (old, new) = two_chats(&place, &node, if moved_first { "moved" } else { "moving" }).await;
            let thread = &old.thread;
            followed(&node, thread).await;
            let moves = || assert!(node.store().set_thread_chat_at(thread, &new.chat, 0).unwrap());
            if moved_first {
                moves();
            } else {
                // Nothing goes until the move is told.
                node.threads.set_stopping(thread, true);
            }
            hold(&node, thread, members(&format!("D-{moved_first}"), None)).await;
            note(&node, thread, Note::Held);
            if !moved_first {
                moves();
            }
            note(&node, thread, Note::Rechat { from: old.chat.clone(), to: new.chat.clone(), drains: true });
            node.threads.set_stopping(thread, false);

            until("it goes from what is held", async || held(&node, thread).await.is_empty()).await;
            runs(&node, &new.chat).await;
            assert!(untouched(&node, &old.chat), "moved first: {moved_first}: never the chat it left");
        }
    }

    /// The member's message from a channel, held as the thread moves, is still
    /// given past the action in progress in the new chat: its follower is
    /// handed that word on too. The stand-in's run, parked on a question,
    /// takes no steer: refused, the message is held on behind the action, and
    /// kept as untaken from the give on ([`give_steer`]), which tells it was
    /// tried.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_channels_message_is_still_given_past_an_action_after_the_move() {
        let place = Place::new("held-rechat-channel");
        let node = place.node().await;
        assert!(node.engine.reads_between_steps("mock"), "the premise");
        let old = place.thread(node.store(), "texted", None);
        let new = ThreadRow { chat: format!("{}-new", old.chat), ..old.clone() };
        made(&node, &old).await;
        let thread = &old.thread;
        // A turn already runs in the chat it is to move to.
        assert!(node.store().set_thread_chat_at(thread, &new.chat, 0).unwrap());
        run_up(&node, &new).await;
        node.threads.note_created(&new.chat);
        let read = node.engine.journal_tail(&new.chat).flatten().expect("its run began");
        assert!(node.store().set_thread_chat_at(thread, &old.chat, 0).unwrap());
        // And the list has an action in progress, through the move too.
        let state = MergeState { turn_open: true, actions: [("call".to_owned(), crate::entries::OpenAction { tool: "exec".into(), ..Default::default() })].into(), ..Default::default() };
        node.store().append_following(thread, None, &[], &[], &[], &[], &serde_json::to_string(&state).unwrap()).unwrap();
        followed(&node, thread).await;
        hold(&node, thread, members("T", Some("imessage"))).await;
        note(&node, thread, Note::ChannelBypass);
        assert!(node.store().set_thread_chat_at(thread, &new.chat, read).unwrap());
        note(&node, thread, Note::Rechat { from: old.chat.clone(), to: new.chat.clone(), drains: true });

        let given_past = || node.store().steers_to_put_back(thread).unwrap().iter().any(|(message, untaken)| message.id == "T" && *untaken);
        until("it is given past the action", async || given_past()).await;
        assert_eq!(held(&node, thread).await, ["T"], "refused: held on");
        assert!(untouched(&node, &old.chat), "never the chat it left");
    }

    /// A chat the engine has not made yet, only named as the thread moved
    /// there, is given nothing: the engine would take the message and drop it.
    /// Nor does a release go past an action there. Once it is made, it goes.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_release_into_a_chat_not_made_yet_gives_nothing() {
        let place = Place::new("held-unmade-chat");
        let node = place.node().await;
        let (old, new) = moving_on(&place, &node, "moves").await;
        hold(&node, &old.thread, members("D", Some("imessage"))).await;
        assert!(node.store().set_thread_chat_at(&old.thread, &new.chat, 0).unwrap());
        assert!(release(&node, &new).await.unwrap(), "still held");
        assert_eq!(release_action_bypass(&node, &new).await.unwrap(), Bypassed::NotTried);
        assert_eq!(held(&node, &old.thread).await, ["D"]);
        assert!(untouched(&node, &new.chat));
        made(&node, &new).await;
        assert!(!release(&node, &new).await.unwrap());
        runs(&node, &new.chat).await;
    }

    /// Whether the thread still runs in the chat cannot be read: nothing goes,
    /// and the member's message from a channel, never tried, is still to go
    /// past the action.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_channels_message_is_not_taken_for_refused_when_its_chat_cannot_be_read() {
        let place = Place::new("held-unread-chat");
        let node = place.node().await;
        let row = place.thread(node.store(), "texted", None);
        made(&node, &row).await;
        hold(&node, &row.thread, members("T", Some("imessage"))).await;
        let rename = |from: &str, to: &str| node.store().hold_db_for_test().execute_batch(&format!("PRAGMA legacy_alter_table = ON; ALTER TABLE {from} RENAME TO {to};")).unwrap();
        rename("threads", "threads_away");
        let past = release_action_bypass(&node, &row).await;
        assert!(release(&node, &row).await.is_err(), "the premise");
        rename("threads_away", "threads");
        assert_eq!(after_action_bypass(&past), (true, true), "still held, and still to go past an action");
        assert_eq!(held(&node, &row.thread).await, ["T"]);
        assert!(untouched(&node, &row.chat));
    }

    /// `row`'s thread with a turn running, on a node whose follower of it is
    /// the test (`told`), and `frame` taken from the hub.
    async fn steered_as_it_runs(place: &Place, node: &Arc<Node>, name: &str, frame: &str) -> (ThreadRow, mpsc::UnboundedReceiver<Note>) {
        let row = place.thread(node.store(), name, None);
        let told = claim_follower(&node.threads, &row.thread, || Ok(true)).unwrap();
        run_up(node, &row).await;
        node.threads.note_created(&row.chat);
        assert!(node.engine.turn_running(&row.chat), "{name}: the premise");
        node.store().take(frame, "{}", 1).unwrap();
        (row, told)
    }

    /// The member's message on a line, sent only for a running turn
    /// (`only_running`), that cannot go into it at once (it is stopping, its
    /// chat is being left, another waits ahead): held with its frame
    /// unanswered, sent again too. The turn over, however, it is handed back
    /// on that frame, for the hub to answer on its line: never kept for a
    /// next turn, nor put back after a restart. One written in the app is
    /// too, though the hub sends it again unmarked while it is held (the
    /// node back, its turn known to run): still held once, its frame waiting.
    /// One the hub did not mark is answered as held, and stays.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_message_sent_only_for_a_running_turn_is_handed_back_from_what_is_held() {
        let place = Place::new("held-only-running");
        let node = place.node().await;
        for (marked, via) in [(true, Some("imessage")), (true, None), (false, Some("imessage"))] {
            for why in ["stopping", "leaving", "behind"] {
                let what = format!("{why}, marked: {marked}, via: {via:?}");
                let frame = format!("frame-{why}-{marked}-{}", via.is_some());
                let (row, mut told) = steered_as_it_runs(&place, &node, why, &frame).await;
                let thread = &row.thread;
                let ahead: &[&'static str] = if why == "behind" { &["A"] } else { &[] };
                let mut guard = None;
                match why {
                    "stopping" => node.threads.set_stopping(thread, true),
                    "leaving" => guard = Some(leaving(&node, thread).await),
                    _ => hold(&node, thread, members("A", None)).await,
                }
                let message = members("S", via);
                node.store().add_message(thread, &message).unwrap();
                let waits = if marked { Steered::Deferred } else { Steered::Done };
                assert_eq!(steer(&node, &row, message.clone(), Some(&frame), marked).await.unwrap(), waits, "{what}");
                let with = |own: &[&'static str]| [ahead, own].concat();
                assert_eq!(held(&node, thread).await, with(&["S"]), "{what}");
                let mut listed = false;
                while let Ok(note) = told.try_recv() {
                    listed |= matches!(note, Note::Steered { .. });
                }
                assert_eq!(listed, !marked, "{what}: in the thread's list only once it stays");
                if marked {
                    // A line's is marked each time it is sent; any other as
                    // the hub knows its turn then.
                    assert_eq!(steer(&node, &row, message.clone(), Some(&frame), via.is_some()).await.unwrap(), Steered::Deferred, "{what}: sent again");
                    assert_eq!(held(&node, thread).await, with(&["S"]), "{what}: held once");
                    while let Ok(note) = told.try_recv() {
                        assert!(!matches!(note, Note::Steered { .. }), "{what}: sent again, still not in the thread's list");
                    }
                }
                assert_eq!(node.store().done(&frame).unwrap(), None, "{what}: nothing said of it yet");

                node.threads.set_stopping(thread, false);
                drop(guard);
                if why == "stopping" {
                    settle_after_stop(&node, &row).await;
                } else {
                    settle_after_turn_end(&node, &row, Some(TurnEnd::Done)).await;
                }
                let put_back = || node.store().steers_to_put_back(thread).unwrap().into_iter().any(|(message, _)| message.id == "S");
                if marked {
                    assert!(matches!(node.store().done(&frame).unwrap(), Some((false, Some(_)))), "{what}: handed back");
                    assert!(!node.threads.has_deferred(thread, "S"), "{what}: no frame of it waits on");
                    assert_eq!(held(&node, thread).await, with(&[]), "{what}: what was not marked stays");
                    assert_eq!(steer(&node, &row, message, Some(&frame), false).await.unwrap(), Steered::Answered, "{what}: handed back once");
                    assert_eq!(held(&node, thread).await, with(&[]), "{what}: never held beside the hub's copy");
                } else {
                    assert_eq!(held(&node, thread).await, with(&["S"]), "{what}");
                }
                assert_eq!(put_back(), !marked, "{what}: after a restart");
            }
        }
        node.engine.shutdown().await;
    }

    /// A message sent only for a running turn, the engine's word on it still
    /// to come, sent again unmarked: given already, it is neither given again
    /// nor held, and its frame waits on that word. Refused, it is handed back.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_message_sent_only_for_a_running_turn_sent_again_unmarked_waits_on_the_engines_word() {
        let place = Place::new("watched-only-running");
        let node = place.node().await;
        let (row, _told) = steered_as_it_runs(&place, &node, "watched", "frame-w").await;
        let thread = &row.thread;
        let message = members("W", None);
        node.store().add_message(thread, &message).unwrap();
        node.threads.begin_steer_watch(thread, &message, "cmd-1");
        node.threads.defer(thread, "W", "frame-w");
        // Were it taken as any other, it would be held behind the stop.
        node.threads.set_stopping(thread, true);
        assert_eq!(steer(&node, &row, message.clone(), Some("frame-w"), false).await.unwrap(), Steered::Deferred);
        assert!(held(&node, thread).await.is_empty(), "never held beside the one given");
        assert_eq!(node.store().done("frame-w").unwrap(), None, "nothing said of it yet");
        node.threads.set_stopping(thread, false);
        let watch = SteerWatch { hold_again: false, listed: true, past_action: false };
        assert!(settle_verdict(&node, thread, &message, "cmd-1", watch, Verdict::Refused("the turn ended".into())).await.is_none(), "answered on its frame");
        assert!(matches!(node.store().done("frame-w").unwrap(), Some((false, Some(_)))), "handed back");
        assert!(held(&node, thread).await.is_empty());
        node.engine.shutdown().await;
    }

    /// The same message, released past an action and refused by the engine:
    /// held again behind the action, its frame waits on, never answered done
    /// for a message no turn took. The turn over, it is handed back, and the
    /// engine's late word on it settles nothing more.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_message_sent_only_for_a_running_turn_held_again_keeps_its_frame_waiting() {
        let place = Place::new("held-again-only-running");
        let node = place.node().await;
        let watch = SteerWatch { hold_again: true, listed: true, past_action: true };
        for (name, node_held) in [("refused", false), ("held by the node already", true)] {
            let frame = format!("frame-{node_held}");
            let (row, _told) = steered_as_it_runs(&place, &node, name, &frame).await;
            let thread = &row.thread;
            let message = members("T", Some("imessage"));
            node.store().add_message(thread, &message).unwrap();
            node.store().note_untaken(thread, "T", &message.prompt).unwrap();
            node.threads.defer(thread, "T", &frame);
            node.threads.begin_steer_watch(thread, &message, "cmd-1");
            if node_held {
                node.threads.held.lock(thread).await.push_back(message.clone());
            } else {
                node.threads.unconfirmed_steers.lock().unwrap().insert(thread.clone(), VecDeque::from([("T".to_owned(), Some(message.clone()))]));
            }
            let watch = SteerWatch { hold_again: !node_held, ..watch };
            assert!(settle_verdict(&node, thread, &message, "cmd-1", watch, Verdict::Refused("an update is pending".into())).await.is_none(), "{name}");
            assert_eq!(held(&node, thread).await, ["T"], "{name}");
            assert_eq!(node.store().done(&frame).unwrap(), None, "{name}: its frame waits on");

            // Given again, that word still to come, as the turn ends.
            node.threads.begin_steer_watch(thread, &message, "cmd-2");
            settle_after_turn_end(&node, &row, Some(TurnEnd::Done)).await;
            assert!(matches!(node.store().done(&frame).unwrap(), Some((false, Some(_)))), "{name}: handed back");
            assert!(held(&node, thread).await.is_empty() && node.store().steers_to_put_back(thread).unwrap().is_empty(), "{name}");
            assert!(settle_verdict(&node, thread, &message, "cmd-2", watch, Verdict::Refused("the turn ended".into())).await.is_none(), "{name}: settled already");
            assert!(held(&node, thread).await.is_empty(), "{name}: never held beside the hub's copy");
        }
        node.engine.shutdown().await;
    }

    /// From before the turn in the chat it leaves is stopped until the thread
    /// has moved, a release by that chat waits, and then gives nothing there.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_release_never_slips_in_as_the_thread_moves() {
        let place = Place::new("held-moving");
        let node = place.node().await;
        let (old, new) = moving_on(&place, &node, "moving").await;
        hold(&node, &old.thread, members("D", None)).await;
        let leaving = moving(&node, &old.thread).await;
        let releases = tokio::spawn({
            let (node, old) = (node.clone(), old.clone());
            async move { release(&node, &old).await }
        });
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!releases.is_finished() && untouched(&node, &old.chat), "it waits for the move");
        leaving.to(&old.chat, &new.chat, 0, true).unwrap();
        assert!(releases.await.unwrap().unwrap(), "still held");
        assert_eq!(held(&node, &old.thread).await, ["D"]);
        assert!(untouched(&node, &old.chat));
    }

    /// What is held as a handoff moves the thread waits for the handoff's own
    /// turn, whether it moves to a chat not made yet, beside one left
    /// draining, or to one taken up again: never a turn of its own first,
    /// which would be lost in the one and run ahead of what the handoff says
    /// in the other.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_is_held_goes_behind_the_turn_that_moved_the_thread() {
        let place = Place::new("held-behind-handoff");
        let node = place.node().await;
        let moves = async |drains: bool| {
            let what = if drains { "a fresh chat" } else { "a slot taken up again" };
            let (old, new) = if drains { moving_on(&place, &node, "drains").await } else { two_chats(&place, &node, "promoted").await };
            let thread = &old.thread;
            followed(&node, thread).await;
            // Nothing goes until it moves.
            node.threads.set_stopping(thread, true);
            let id = format!("D-{drains}");
            hold(&node, thread, members(&id, None)).await;
            note(&node, thread, Note::Held);
            moving(&node, thread).await.to(&old.chat, &new.chat, 0, drains).unwrap();
            node.threads.set_stopping(thread, false);
            goes_behind_the_moved_turn(&node, &id, &old, &new, what).await;
        };
        tokio::join!(moves(true), moves(false));
    }

    /// A message given past an action that the agent never took, its turn over
    /// as the thread moves to a chat not made yet: held again, and not lost
    /// there, it goes behind the turn that moved the thread.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_message_never_taken_past_an_action_goes_behind_the_turn_that_moved_the_thread() {
        let place = Place::new("untaken-behind-handoff");
        let node = place.node().await;
        let (old, new) = moving_on(&place, &node, "untaken").await;
        let thread = &old.thread;
        followed(&node, thread).await;
        let leaving = moving(&node, thread).await;
        let message = members("T", Some("imessage"));
        node.store().add_message(thread, &message).unwrap();
        node.store().note_untaken(thread, "T", &message.prompt).unwrap();
        node.threads.unconfirmed_steers.lock().unwrap().insert(thread.clone(), VecDeque::from([("T".to_owned(), Some(message))]));
        leaving.to(&old.chat, &new.chat, 0, true).unwrap();
        until("it is held again", async || held(&node, thread).await == ["T"]).await;
        goes_behind_the_moved_turn(&node, "T", &old, &new, "untaken").await;
    }

    /// The turn that moved the thread frees what was kept for it to go at its
    /// first step. With nothing kept it frees nothing, so a message held for
    /// that turn later does not wait for a step; one the agent has yet to take
    /// counts as kept.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_turn_that_moved_a_thread_with_nothing_held_keeps_nothing_for_its_step() {
        let place = Place::new("moved-nothing-held");
        let node = place.node().await;
        for (what, step) in [("nothing", false), ("held", true), ("untaken", true)] {
            let row = place.thread(node.store(), what, None);
            let thread = &row.thread;
            match what {
                "held" => hold(&node, thread, members("H", None)).await,
                "untaken" => {
                    node.threads.unconfirmed_steers.lock().unwrap().insert(thread.clone(), VecDeque::from([("U".to_owned(), Some(members("U", Some("imessage"))))]));
                }
                _ => {}
            }
            Threads::flag(&node.threads.for_next_turn, thread, true);
            // Not followed: its task would settle both.
            let mut told = claim_follower(&node.threads, thread, || Ok(true)).unwrap();
            give_kept(&node, &row).await;
            assert!(!node.threads.for_next_turn(thread), "{what}");
            assert_eq!(Threads::has(&node.threads.kept_for_step, thread), step, "{what}");
            assert_eq!(matches!(told.try_recv(), Ok(Note::Held)), step, "{what}");
        }
    }

    /// The hub's turn may be over before what was kept for it is freed (it
    /// failed at once): no step of it is to come, so it goes then, and is not
    /// left held for a later turn's end. A turn still to begin is waited for.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_was_kept_for_a_turn_already_over_goes_at_once() {
        let place = Place::new("kept-turn-over");
        let node = place.node().await;
        for (id, waits) in [("over", false), ("to-begin", true)] {
            let row = place.thread(node.store(), id, None);
            let thread = &row.thread;
            made(&node, &row).await;
            followed(&node, thread).await;
            Threads::flag(&node.threads.for_next_turn, thread, true);
            hold(&node, thread, members(id, None)).await;
            if waits {
                note(&node, thread, Note::TurnWaits { message: "m1".into(), turn_id: None });
            }
            give_kept(&node, &row).await;
            if waits {
                looked_at().await;
                assert_eq!(held(&node, thread).await, [id], "its turn is still to begin");
                assert!(untouched(&node, &row.chat));
            } else {
                until("it goes from what is held", async || held(&node, thread).await.is_empty()).await;
                runs(&node, &row.chat).await;
            }
        }
    }

    /// That turn stopped or cut before what was kept for it is freed: it
    /// starts nothing, and waits for the hub's next turn, as after any stop.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_was_kept_for_a_turn_already_stopped_starts_nothing() {
        let place = Place::new("kept-turn-stopped");
        let node = place.node().await;
        let ends = async |asked: bool| {
            let what = if asked { "stopped" } else { "cut" };
            let row = place.thread(node.store(), what, None);
            let thread = &row.thread;
            made(&node, &row).await;
            followed(&node, thread).await;
            // At work for seconds: one parked on a question would complete as
            // the stop answers it.
            turn_starts(&node, thread, "/fanout 200").await;
            runs(&node, &row.chat).await;
            // Never given into the turn that runs.
            node.threads.set_stopping(thread, true);
            hold(&node, thread, members("S", None)).await;
            note(&node, thread, Note::Held);
            if asked {
                node.threads.ask_stop(thread, &row.chat, node.engine.turn_began(&row.chat).unwrap());
            }
            assert!(node.engine.stop_turn(&row.chat).await.unwrap(), "{what}: the turn runs");
            until(&format!("{what}: its end settles"), async || node.threads.for_next_turn(thread)).await;
            node.threads.set_stopping(thread, false);
            give_kept(&node, &row).await;
            until(&format!("{what}: it waits for the hub's next turn again"), async || node.threads.for_next_turn(thread)).await;
            looked_at().await;
            assert_eq!(held(&node, thread).await, ["S"], "{what}");
            assert!(!Threads::has(&node.threads.kept_for_step, thread) && !node.engine.turn_running(&row.chat), "{what}: nothing begun after it");
        };
        tokio::join!(ends(true), ends(false));
    }

    /// That turn let go before it began, as by a stop while its harness still
    /// starts: it has no end to read, and what was kept for it starts nothing
    /// either, whether the hub named the turn or not.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_was_kept_for_a_turn_that_never_began_starts_nothing() {
        let place = Place::new("kept-turn-gone");
        let node = place.node().await;
        let gone = async |what: &str, turn_id: Option<TurnId>| {
            let row = place.thread(node.store(), what, None);
            let thread = &row.thread;
            made(&node, &row).await;
            followed(&node, thread).await;
            Threads::flag(&node.threads.for_next_turn, thread, true);
            hold(&node, thread, members(what, None)).await;
            note(&node, thread, Note::TurnWaits { message: "m1".into(), turn_id: turn_id.clone() });
            note(&node, thread, Note::TurnGone { message: "m1".into(), turn_id });
            give_kept(&node, &row).await;
            until(&format!("{what}: it waits for the hub's next turn again"), async || node.threads.for_next_turn(thread)).await;
            looked_at().await;
            assert_eq!(held(&node, thread).await, [what]);
            assert!(node.threads.for_next_turn(thread) && !Threads::has(&node.threads.kept_for_step, thread), "{what}: still for that turn");
            assert!(untouched(&node, &row.chat), "{what}: nothing begun after it");
        };
        tokio::join!(gone("named", Some(pill_proto::IdGen::new().id(now_ms()))), gone("unnamed", None));
    }

    /// The follower of the new chat fails as it starts: what was held goes on
    /// to the next one, once, a moment later. Where that fails too, no more
    /// are started, and the message stays held.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_is_held_outlives_a_follower_that_fails() {
        let place = Place::new("held-follower-fails");
        let node = place.node().await;
        let (old, new) = two_chats(&place, &node, "fails").await;
        let thread = &old.thread;
        followed(&node, thread).await;
        node.threads.set_stopping(thread, true);
        hold(&node, thread, members("D", None)).await;
        note(&node, thread, Note::Held);
        let rename = |from: &str, to: &str| node.store().hold_db_for_test().execute_batch(&format!("ALTER TABLE {from} RENAME TO {to};")).unwrap();
        // What a follower reads first.
        rename("seen", "seen_away");
        assert!(node.store().set_thread_chat_at(thread, &new.chat, 0).unwrap());
        note(&node, thread, Note::Rechat { from: old.chat.clone(), to: new.chat.clone(), drains: true });
        node.threads.set_stopping(thread, false);
        until("the new chat's follower fails", async || !node.threads.followed(thread)).await;
        assert_eq!(held(&node, thread).await, ["D"]);
        rename("seen_away", "seen");
        until("it goes from what is held", async || held(&node, thread).await.is_empty()).await;
        runs(&node, &new.chat).await;
        assert!(untouched(&node, &old.chat));
    }

    /// While what runs in the chat the thread is to leave is ended, neither a
    /// release, nor one past an action, nor a message that comes goes there,
    /// and the lock on what is held stays free. Moved, what is held waits for
    /// the turn that moved the thread, and the guard has nothing left to say.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn nothing_goes_into_the_chat_a_thread_is_about_to_leave() {
        let place = Place::new("held-leaving");
        let node = place.node().await;
        let (old, new) = two_chats(&place, &node, "leaving").await;
        let thread = &old.thread;
        // Not followed: its task would release too.
        let mut told = claim_follower(&node.threads, thread, || Ok(true)).unwrap();
        hold(&node, thread, members("T", Some("imessage"))).await;
        let guard = leaving(&node, thread).await;
        assert!(release(&node, &old).await.unwrap(), "still held");
        let past = release_action_bypass(&node, &old).await;
        assert_eq!(past.as_ref().ok(), Some(&Bypassed::NotTried));
        assert_eq!(after_action_bypass(&past), (true, true), "still held, and still to go past an action");
        let free = tokio::time::timeout(Duration::from_secs(1), node.threads.held.lock(thread)).await;
        assert!(free.is_ok(), "the lock on what is held is not kept over what is awaited");
        drop(free);
        // With nothing ahead of it, a message that comes would go at once.
        node.threads.held.lock(thread).await.clear();
        let comes = members("S", None);
        node.store().add_message(thread, &comes).unwrap();
        assert_eq!(steer(&node, &old, comes, None, false).await.unwrap(), Steered::Done);
        assert_eq!(held(&node, thread).await, ["S"], "held, not given");
        assert!(untouched(&node, &old.chat));

        while told.try_recv().is_ok() {}
        moving(&node, thread).await.to(&old.chat, &new.chat, 0, false).unwrap();
        assert!(!node.threads.leaving(thread) && node.threads.for_next_turn(thread), "it has moved");
        drop(guard);
        assert!(matches!(told.try_recv(), Ok(Note::Rechat { .. })));
        assert!(told.try_recv().is_err(), "told of the move alone");
        assert_eq!(held(&node, thread).await, ["S"]);
        assert!(untouched(&node, &old.chat) && untouched(&node, &new.chat));
    }

    /// A release under way is waited for before anything in the chat is ended;
    /// one that begins meanwhile gives nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_thread_about_to_leave_its_chat_waits_for_the_release_under_way() {
        let place = Place::new("held-leaving-waits");
        let node = place.node().await;
        let (old, _) = moving_on(&place, &node, "leaving").await;
        let under_way = node.threads.held.lock(&old.thread).await;
        let leaves = tokio::spawn({
            let (node, thread) = (node.clone(), old.thread.clone());
            async move { drop(leaving(&node, &thread).await) }
        });
        until("nothing more goes there", async || node.threads.leaving(&old.thread)).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!leaves.is_finished(), "it waits for the release");
        drop(under_way);
        tokio::time::timeout(Duration::from_secs(5), leaves).await.unwrap().unwrap();
        assert!(!node.threads.leaving(&old.thread));
        assert_eq!(node.threads.held.entries(), 0, "nothing left behind");
        assert!(!node.threads.followed(&old.thread), "with nothing held, no task is started to be told so");
    }

    /// A release under way as its thread is about to leave the chat gives
    /// nothing more there, past an action or not: what it has yet to give goes
    /// on with the thread, and none of it is set aside for the hub's next turn.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_release_under_way_gives_no_more_once_its_thread_is_about_to_leave() {
        let place = Place::new("held-leaving-under-way");
        let node = place.node().await;
        let (old, _) = two_chats(&place, &node, "under-way").await;
        let thread = &old.thread;
        for id in ["D", "T"] {
            hold(&node, thread, members(id, Some("imessage"))).await;
        }
        let mut under_way = node.threads.held.lock(thread).await;
        assert!(goes_into_its_chat(&node, &old).unwrap(), "it began before the thread was to leave");
        let leaves = tokio::spawn({
            let (node, thread) = (node.clone(), thread.clone());
            async move { drop(leaving(&node, &thread).await) }
        });
        until("the thread is about to leave", async || node.threads.leaving(thread)).await;
        let giving = NodeRelease { node: &node, row: &old };
        let going: Vec<MessageRow> = under_way.iter().cloned().collect();
        assert_eq!(release_past_action(&giving, &mut under_way, going).await.unwrap(), Bypassed::NotTried);
        // What it looked at first was before the thread was to leave.
        let mut queue = std::mem::take(&mut *under_way);
        release_queue(&giving, &mut queue, false).await.unwrap();
        assert_eq!(queue.len(), 2, "nothing more is given");
        let (queue, given) = release_held(&giving, queue).await;
        given.unwrap();
        assert_eq!(queue.iter().map(|message| message.id.as_str()).collect::<Vec<_>>(), ["D", "T"]);
        assert!(!node.threads.for_next_turn(thread) && !leaves.is_finished());
        assert!(untouched(&node, &old.chat));
        *under_way = queue;
        drop(under_way);
        tokio::time::timeout(Duration::from_secs(5), leaves).await.unwrap().unwrap();
        until("it stays, and they go there", async || held(&node, thread).await.is_empty()).await;
        runs(&node, &old.chat).await;
    }

    /// What ran in the chat could not be ended, so the thread does not move:
    /// its follower, none up by then, is told, and what is held goes there.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_is_held_goes_where_it_was_when_the_thread_does_not_leave() {
        let place = Place::new("held-not-left");
        let node = place.node().await;
        let (old, new) = two_chats(&place, &node, "stays").await;
        hold(&node, &old.thread, members("D", None)).await;
        let guard = leaving(&node, &old.thread).await;
        assert!(release(&node, &old).await.unwrap(), "still held");
        assert!(untouched(&node, &old.chat));
        drop(guard);
        assert!(!node.threads.leaving(&old.thread));
        until("it goes from what is held", async || held(&node, &old.thread).await.is_empty()).await;
        runs(&node, &old.chat).await;
        assert!(untouched(&node, &new.chat));
    }

    /// A turn that leaves its thread's harness draining, a release under way as
    /// it comes: the turn in the chat it leaves is stopped only once that is
    /// over, or what it was giving could begin another there.
    ///
    /// The engine's stand-in reads what it plays from the environment, so this
    /// runs in a process of its own.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_chat_is_left_draining_only_once_the_release_under_way_is_over() {
        const OWN: &str = "PILL_TEST_DRAINS_UNDER_A_RELEASE";
        if std::env::var_os(OWN).is_none() {
            let never = std::env::temp_dir().join(format!("pill-agent-never-done-{}", uuid::Uuid::new_v4()));
            let ran = tokio::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "threads::held_across_a_move::a_chat_is_left_draining_only_once_the_release_under_way_is_over", "--nocapture"])
                .env(OWN, "1")
                .env("ZERON_MOCK_BACKGROUND_AGENT", never)
                .env("ZERON_MOCK_DELAY_MS", "600000")
                .kill_on_drop(true)
                .output()
                .await
                .unwrap();
            let said = String::from_utf8_lossy(&ran.stdout);
            assert!(ran.status.success() && said.contains("1 passed"), "{said}\n{}", String::from_utf8_lossy(&ran.stderr));
            return;
        }
        let place = Place::new("held-left-draining");
        let node = place.node().await;
        let old = place.thread(node.store(), "drains", None);
        let thread = &old.thread;
        made(&node, &old).await;
        let request = json!({ "prompt": "hi", "harness": "mock", "model": null, "reasoning": null, "cwd": old.folder, "sandbox": "workspace-write", "autoApprove": true, "access": "full-access", "resume": null });
        node.engine.call(engine::CALL_COMMAND, json!({ "chatId": old.chat, "command": { "kind": "run", "messageId": uuid::Uuid::new_v4().to_string(), "request": request } })).await.unwrap();
        until("a turn runs, with work in the background", async || node.engine.turn_running(&old.chat) && node.engine.holds_work(&old.chat)).await;
        let _told = claim_follower(&node.threads, thread, || Ok(true)).unwrap();
        hold(&node, thread, members("D", None)).await;
        let slot = pill_proto::wire::foreground_slot("devin");
        let order: pill_proto::wire::StartTurn = serde_json::from_value(json!({
            "id": uuid::Uuid::new_v4().to_string(),
            "thread": thread,
            "message": { "id": "m1", "from": { "kind": "system" }, "text": "go on" },
            "token": "a-token",
            "ask_before": pill_proto::wire::AskBefore::Nothing,
            "harness": "devin",
            "slot_id": slot,
            "generation": 7,
            "handoff": { "generation": 7, "from_harness": "mock", "to_harness": "devin", "from_slot": pill_proto::wire::foreground_slot("mock"), "to_slot": slot, "earlier": "Member: hi", "carried_tokens": 1, "thread_version": 1, "through_seq": 3, "drains": true },
        }))
        .unwrap();
        let under_way = node.threads.held.lock(thread).await;
        let starts = tokio::spawn({
            let node = node.clone();
            async move { crate::drive::start_for_test(&node, order).await }
        });
        // Its slot is kept as left draining right before the chat is.
        let from = pill_proto::wire::foreground_slot("mock");
        until("the slot is to drain", async || node.store().harness_session(thread, &from).unwrap().is_some_and(|slot| slot.state == crate::store::HarnessSlotState::Draining) || starts.is_finished()).await;
        assert!(!starts.is_finished(), "{:?}", starts.await);
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(node.engine.turn_running(&old.chat), "its turn is not stopped under the release");
        assert_eq!(node.store().thread(thread).unwrap().unwrap().chat, old.chat);
        drop(under_way);
        until("the thread moves", async || node.store().thread(thread).unwrap().unwrap().chat != old.chat).await;
        until("the turn it leaves is stopped", async || !node.engine.turn_running(&old.chat)).await;
        assert!(node.engine.has_process(&old.chat) && node.engine.holds_work(&old.chat), "its work goes on");
        starts.abort();
        assert_eq!(held(&node, thread).await, ["D"], "held for the chat it moved to");
    }

    /// A turn that takes a draining slot up again, from a chat of another
    /// harness's: `old` as its thread stands, `new` the slot's.
    async fn switches_back(place: &Place, node: &Arc<Node>, name: &str) -> (ThreadRow, ThreadRow, pill_proto::wire::StartTurn) {
        let mut old = place.thread(node.store(), name, None);
        node.store().hold_db_for_test().execute("UPDATE threads SET harness = 'devin' WHERE thread = ?1", [old.thread.as_str()]).unwrap();
        old.harness = "devin".into();
        let new = ThreadRow { chat: format!("{}-new", old.chat), harness: "mock".into(), ..old.clone() };
        // A run starts only in the chat its thread is in.
        assert!(node.store().set_thread_chat_at(&old.thread, &new.chat, 0).unwrap());
        run_up(node, &new).await;
        node.threads.note_created(&new.chat);
        assert!(node.store().set_thread_chat_at(&old.thread, &old.chat, 0).unwrap());
        let slot = pill_proto::wire::foreground_slot("mock");
        let handoff = json!({
            "generation": 7, "from_harness": "devin", "to_harness": "mock", "from_slot": pill_proto::wire::foreground_slot("devin"), "to_slot": slot,
            "earlier": "Member: hi", "carried_tokens": 1, "thread_version": 1, "through_seq": 3,
            "delta": { "from_seq": 3, "expected_version": 1, "expected_fingerprint": "", "intervening_turns": 1, "delta_tokens": 1, "budget_tokens": 100_000, "text": "Member: hi" },
        });
        let order: pill_proto::wire::StartTurn = serde_json::from_value(json!({
            "id": uuid::Uuid::new_v4().to_string(),
            "thread": old.thread,
            "message": { "id": "m1", "from": { "kind": "system" }, "text": "go on" },
            "token": "a-token",
            "ask_before": pill_proto::wire::AskBefore::Nothing,
            "harness": "mock",
            "slot_id": slot,
            "generation": 7,
            "handoff": handoff,
        }))
        .unwrap();
        let mut left = crate::handoff::left_slot(order.handoff.as_ref().unwrap(), "mock", &new.chat, None, &new.folder, now_ms(), &Default::default(), true);
        left.state = crate::store::HarnessSlotState::Draining;
        left.generation = 5;
        assert!(node.store().set_harness_session(&old.thread, &left).unwrap());
        (old, new, order)
    }

    /// The turn itself, back in a slot still draining: a release under way as
    /// it comes is waited for before what runs in the chat it leaves is ended,
    /// one after it gives nothing there, and the thread moves with what it
    /// holds.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_switch_back_ends_nothing_under_a_release_and_lets_none_in_after_it() {
        let place = Place::new("held-switch-back");
        let node = place.node().await;
        let (old, new, order) = switches_back(&place, &node, "back").await;
        let thread = &old.thread;
        run_up(&node, &old).await;
        node.threads.note_created(&old.chat);
        let _told = claim_follower(&node.threads, thread, || Ok(true)).unwrap();
        hold(&node, thread, members("D", None)).await;
        let under_way = node.threads.held.lock(thread).await;
        let starts = tokio::spawn({
            let node = node.clone();
            async move { crate::drive::start_for_test(&node, order).await }
        });
        until("the thread is about to leave", async || node.threads.leaving(thread) || starts.is_finished()).await;
        assert!(!starts.is_finished(), "{:?}", starts.await);
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(node.engine.has_process(&old.chat), "nothing is ended under the release");
        assert_eq!(node.store().thread(thread).unwrap().unwrap().chat, old.chat);
        drop(under_way);
        until("the thread moves", async || {
            assert!(release(&node, &old).await.unwrap(), "still held");
            node.store().thread(thread).unwrap().unwrap().chat == new.chat
        })
        .await;
        assert!(!node.engine.has_process(&old.chat) && !node.engine.turn_running(&old.chat), "ended, and nothing begun there since");
        assert!(!node.threads.leaving(thread));
        starts.abort();
        assert_eq!(held(&node, thread).await, ["D"]);
    }

    /// The same turn, failing once what ran in the chat is ended and before
    /// the thread has moved: it stays, and its follower is told of what is
    /// held.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_switch_back_that_fails_on_the_way_leaves_nothing_stranded() {
        let place = Place::new("held-switch-back-fails");
        let node = place.node().await;
        let (old, _, order) = switches_back(&place, &node, "fails").await;
        let thread = &old.thread;
        made(&node, &old).await;
        let mut told = claim_follower(&node.threads, thread, || Ok(true)).unwrap();
        hold(&node, thread, members("D", None)).await;
        node.store().hold_db_for_test().execute_batch("CREATE TRIGGER kept_key BEFORE UPDATE OF tools_key ON threads BEGIN SELECT RAISE(ABORT, 'kept'); END;").unwrap();
        let failed = crate::drive::start_for_test(&node, order).await;
        assert!(failed.as_ref().is_err_and(|err| format!("{err:#}").contains("kept")), "{failed:?}");
        assert_eq!(node.store().thread(thread).unwrap().unwrap().chat, old.chat, "it stays");
        assert!(!node.threads.leaving(thread));
        let notes: Vec<Note> = std::iter::from_fn(|| told.try_recv().ok()).collect();
        assert!(notes.iter().any(|note| matches!(note, Note::Held)), "told of what is held");
        assert!(!notes.iter().any(|note| matches!(note, Note::Rechat { .. })));
        assert_eq!(held(&node, thread).await, ["D"]);
    }

    /// A chat a turn ran in to its end, the list told nothing of it yet, and
    /// what a follower reads there not to be kept while `stuck` is in place:
    /// each follower fails once it has read what it was told. None starts
    /// until what is returned beside its row is dropped.
    async fn unread_turn(place: &Place, node: &Arc<Node>, name: &str) -> (ThreadRow, mpsc::UnboundedReceiver<Note>) {
        let row = place.thread(node.store(), name, None);
        made(node, &row).await;
        let mut away = claim_follower(&node.threads, &row.thread, || Ok(true)).unwrap();
        turn_starts(node, &row.thread, "go on").await;
        runs(node, &row.chat).await;
        until("its turn is over", async || !node.engine.turn_running(&row.chat)).await;
        // The last word of the turn comes after its end: told once the thread
        // can be followed, it would start a follower of its own, which fails
        // with nothing held.
        while tokio::time::timeout(Duration::from_millis(500), away.recv()).await.is_ok() {}
        node.store().hold_db_for_test().execute_batch("CREATE TRIGGER stuck BEFORE UPDATE OF merge ON threads BEGIN SELECT RAISE(ABORT, 'stuck'); END;").unwrap();
        (row, away)
    }

    fn unstick(node: &Node) {
        node.store().hold_db_for_test().execute_batch("DROP TRIGGER stuck;").unwrap();
    }

    fn stranded(node: &Node, thread: &ThreadId) -> Option<u32> {
        node.threads.stranded.lock().unwrap().get(thread).copied()
    }

    /// A thread's followers failing one after another with something held are
    /// started again further and further apart, and once one is well what is
    /// held goes, and none of it is counted any more.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_follower_that_keeps_failing_is_started_again_less_and_less_often() {
        let place = Place::new("held-follower-keeps-failing");
        let node = place.node().await;
        let (row, away) = unread_turn(&place, &node, "stuck").await;
        let thread = &row.thread;
        hold(&node, thread, members("D", None)).await;
        drop(away);
        // Counted from before the first: a failure seen late never makes the
        // waits look shorter than they were.
        let told = Instant::now();
        note(&node, thread, Note::Held);
        for (nth, waited) in [(1, Duration::ZERO), (2, HELD_TOLD_AGAIN), (3, HELD_TOLD_AGAIN * 3)] {
            until(&format!("failure {nth}"), async || stranded(&node, thread) == Some(nth)).await;
            assert!(told.elapsed() >= waited, "failure {nth} after {:?}", told.elapsed());
        }
        assert_eq!(held(&node, thread).await, ["D"]);
        unstick(&node);
        until("it goes from what is held", async || held(&node, thread).await.is_empty()).await;
        until("nothing is counted any more", async || stranded(&node, thread).is_none()).await;
    }

    fn unreadable(node: &Node, thread: &ThreadId, on: bool) {
        node.store().hold_db_for_test().execute("UPDATE threads SET parent = ?2 WHERE thread = ?1", rusqlite::params![thread.as_str(), on.then_some("not-a-thread")]).unwrap();
    }

    /// A follower whose thread's row cannot be read has failed like any other:
    /// started again further and further apart, also where not even whether
    /// the thread is here can be read, and once it can what is held goes.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_row_that_cannot_be_read_is_tried_again_less_and_less_often() {
        let place = Place::new("held-row-unread");
        let node = place.node().await;
        let row = place.thread(node.store(), "unread", None);
        let thread = &row.thread;
        made(&node, &row).await;
        hold(&node, thread, members("D", None)).await;
        unreadable(&node, thread, true);
        assert!(node.store().thread_for_follow(thread).is_err() && node.store().thread_exists(thread).unwrap(), "the premise");
        let told = Instant::now();
        note(&node, thread, Note::Held);
        until("failure 1", async || stranded(&node, thread) == Some(1)).await;
        until("failure 2", async || stranded(&node, thread) == Some(2)).await;
        assert!(told.elapsed() >= HELD_TOLD_AGAIN);
        let rename = |from: &str, to: &str| node.store().hold_db_for_test().execute_batch(&format!("PRAGMA legacy_alter_table = ON; ALTER TABLE {from} RENAME TO {to};")).unwrap();
        rename("threads", "threads_away");
        until("failure 3", async || stranded(&node, thread) == Some(3)).await;
        assert!(told.elapsed() >= HELD_TOLD_AGAIN * 3);
        rename("threads_away", "threads");
        assert_eq!(held(&node, thread).await, ["D"]);
        unreadable(&node, thread, false);
        until("it goes from what is held", async || held(&node, thread).await.is_empty()).await;
        until("nothing is counted any more", async || stranded(&node, thread).is_none()).await;
        runs(&node, &row.chat).await;
    }

    /// A row that cannot be read the last time either is given up on, and a
    /// thread gone before its follower is started again is not tried for: of
    /// neither is anything counted. A follower told of nothing held leaves the
    /// count as it was.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_row_that_cannot_be_read_is_given_up_on_and_a_thread_gone_is_forgotten() {
        let place = Place::new("held-row-given-up");
        let node = place.node().await;
        let row = place.thread(node.store(), "given-up", None);
        let thread = &row.thread;
        made(&node, &row).await;
        hold(&node, thread, members("D", None)).await;
        unreadable(&node, thread, true);
        node.threads.stranded.lock().unwrap().insert(thread.clone(), STRANDED_RETRIES);
        ensure(&node, thread);
        until("it fails", async || !node.threads.followed(thread)).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(stranded(&node, thread), Some(STRANDED_RETRIES), "told of nothing held");
        note(&node, thread, Note::Held);
        until("it is given up on", async || stranded(&node, thread).is_none() && !node.threads.followed(thread)).await;
        tokio::time::sleep(HELD_TOLD_AGAIN * 2).await;
        assert!(stranded(&node, thread).is_none() && !node.threads.followed(thread), "started again");
        assert_eq!(held(&node, thread).await, ["D"]);

        note(&node, thread, Note::Held);
        until("it fails afresh", async || stranded(&node, thread) == Some(1)).await;
        node.store().forget_thread(thread).unwrap();
        until("nothing is counted for a thread that is gone", async || stranded(&node, thread).is_none()).await;
        tokio::time::sleep(HELD_TOLD_AGAIN * 2).await;
        assert!(stranded(&node, thread).is_none() && !node.threads.followed(thread));
    }

    /// The member's message from a channel, the only one held, is given past
    /// the action in progress and the engine takes it. Nothing is held any
    /// more: as after any other release, failures counted before are
    /// forgotten.
    ///
    /// The engine's stand-in takes a steer into a running turn only as the
    /// environment has it play, so this runs in a process of its own.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_release_past_an_action_that_leaves_nothing_held_forgets_the_failures() {
        const OWN: &str = "PILL_TEST_RELEASED_PAST_AN_ACTION";
        if std::env::var_os(OWN).is_none() {
            let never = std::env::temp_dir().join(format!("pill-agent-never-done-{}", uuid::Uuid::new_v4()));
            let ran = tokio::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "threads::held_across_a_move::a_release_past_an_action_that_leaves_nothing_held_forgets_the_failures", "--nocapture"])
                .env(OWN, "1")
                .env("ZERON_MOCK_BACKGROUND_AGENT", never)
                .env("ZERON_MOCK_DELAY_MS", "600000")
                .kill_on_drop(true)
                .output()
                .await
                .unwrap();
            let said = String::from_utf8_lossy(&ran.stdout);
            assert!(ran.status.success() && said.contains("1 passed"), "{said}\n{}", String::from_utf8_lossy(&ran.stderr));
            return;
        }
        let place = Place::new("held-past-action-count");
        let node = place.node().await;
        let old = place.thread(node.store(), "counted", None);
        let new = ThreadRow { chat: format!("{}-new", old.chat), ..old.clone() };
        let thread = &old.thread;
        // A turn runs, and the list has an action of it in progress.
        assert!(node.store().set_thread_chat_at(thread, &new.chat, 0).unwrap());
        made(&node, &new).await;
        let request = json!({ "prompt": "hi", "harness": "mock", "model": null, "reasoning": null, "cwd": new.folder, "sandbox": "workspace-write", "autoApprove": true, "access": "full-access", "resume": null });
        node.engine.call(engine::CALL_COMMAND, json!({ "chatId": new.chat, "command": { "kind": "run", "messageId": uuid::Uuid::new_v4().to_string(), "request": request } })).await.unwrap();
        // Its words are the last it says until the turn ends.
        let mut journal = node.engine.journal(&new.chat, 0).unwrap();
        tokio::time::timeout(Duration::from_secs(20), async { while journal.next().await.expect("the engine is up").1["type"] != "textDelta" {} }).await.expect("its run began");
        until("a turn runs, with work in the background", async || node.engine.turn_running(&new.chat) && node.engine.holds_work(&new.chat)).await;
        let read = node.engine.journal_tail(&new.chat).flatten().expect("its run began");
        assert!(node.store().set_thread_chat_at(thread, &old.chat, 0).unwrap());
        let state = MergeState { turn_open: true, actions: [("call".to_owned(), crate::entries::OpenAction { tool: "exec".into(), ..Default::default() })].into(), ..Default::default() };
        node.store().append_following(thread, None, &[], &[], &[], &[], &serde_json::to_string(&state).unwrap()).unwrap();
        assert!(node.store().set_thread_chat_at(thread, &new.chat, read).unwrap());
        followed(&node, thread).await;
        until("the action is in progress", async || node.threads.busy(thread)).await;
        node.threads.stranded.lock().unwrap().insert(thread.clone(), 2);
        hold(&node, thread, members("T", Some("imessage"))).await;
        note(&node, thread, Note::ChannelBypass);
        until("it goes from what is held", async || held(&node, thread).await.is_empty()).await;
        until("nothing is counted any more", async || stranded(&node, thread).is_none()).await;
        assert!(node.store().steers_to_put_back(thread).unwrap().iter().any(|(message, untaken)| message.id == "T" && *untaken), "given past the action, and the agent yet to take it");
        until("the engine took it", async || shown(&node, &new.chat).await.last().is_some_and(|id| id == "T")).await;
        assert!(node.threads.busy(thread) && node.threads.followed(thread), "past the action, by the same follower");
    }

    /// A follower told that something is held once it no longer reads what it
    /// is told, and which then fails: another is started for it all the same.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_a_failing_follower_is_told_too_late_to_read_is_not_lost() {
        let place = Place::new("held-follower-told-late");
        let node = place.node().await;
        let (row, away) = unread_turn(&place, &node, "told-late").await;
        let thread = &row.thread;
        // It fails only after a good second or more of keeping what it read.
        node.store()
            .hold_db_for_test()
            .execute_batch(
                "DROP TRIGGER stuck;
                 CREATE VIEW slow AS WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 4000000) SELECT count(*) AS n FROM n;
                 CREATE TRIGGER stuck BEFORE UPDATE OF merge ON threads WHEN (SELECT n FROM slow) > 0 BEGIN SELECT RAISE(ABORT, 'stuck'); END;",
            )
            .unwrap();
        hold(&node, thread, members("D", None)).await;
        drop(away);
        ensure(&node, thread);
        tokio::time::sleep(Duration::from_millis(400)).await;
        note(&node, thread, Note::Held);
        until("it is started again for what is held", async || stranded(&node, thread).is_some()).await;
        unstick(&node);
        until("it goes from what is held", async || held(&node, thread).await.is_empty()).await;
    }

    /// The last time it is started again fails too: no more are, nothing is
    /// left counted, and what is held stays held until a follower is told of
    /// it again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_follower_that_failed_too_often_is_not_started_again() {
        let place = Place::new("held-follower-given-up");
        let node = place.node().await;
        let (row, away) = unread_turn(&place, &node, "given-up").await;
        let thread = &row.thread;
        hold(&node, thread, members("D", None)).await;
        node.threads.stranded.lock().unwrap().insert(thread.clone(), STRANDED_RETRIES);
        drop(away);
        note(&node, thread, Note::Held);
        until("it fails, and is given up on", async || stranded(&node, thread).is_none() && !node.threads.followed(thread)).await;
        tokio::time::sleep(HELD_TOLD_AGAIN * 2).await;
        assert!(stranded(&node, thread).is_none() && !node.threads.followed(thread), "started again");
        assert_eq!(held(&node, thread).await, ["D"]);
        unstick(&node);
        note(&node, thread, Note::Held);
        until("it goes from what is held", async || held(&node, thread).await.is_empty()).await;
    }

    /// Moving a thread to another chat, and the turn that takes a slot left
    /// draining up again, ask the store on their way. With it held by another
    /// at any of it, the rest of the runtime goes on, here on its one worker.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn what_a_move_asks_of_a_held_store_stalls_nothing_else() {
        use crate::held_store::{stalled, steps, ticking};
        let place = Place::new("move-held");
        let node = place.node().await;
        let ticks = ticking();
        let asked = |looks: &[(String, bool)], expected: &[&str]| {
            for at in expected {
                assert!(looks.iter().any(|(from, _)| from.starts_with(at)), "{at}: {looks:?}");
            }
            assert!(stalled(looks).is_empty(), "{looks:?}");
        };

        let (old, new) = two_chats(&place, &node, "moves").await;
        let (on, of, to) = (node.clone(), old.clone(), new.chat.clone());
        let (moved, looks) = steps(&node, &ticks, async move { moving(&on, &of.thread).await.to(&of.chat, &to, 0, false) }).await;
        moved.unwrap();
        asked(&looks, &["store::Store::set_thread_chat_at < threads::Moving::to"]);
        assert_eq!(node.store().thread(&old.thread).unwrap().unwrap().chat, new.chat);

        let (old, new, order) = switches_back(&place, &node, "back").await;
        made(&node, &old).await;
        let on = node.clone();
        let (gave, looks) = steps(&node, &ticks, async move { crate::drive::start_for_test(&on, order).await }).await;
        gave.unwrap();
        asked(&looks, &["store::Store::promote_slot < drive::start_noting", "store::Store::set_thread_chat_at < threads::Moving::to"]);
        assert_eq!(node.store().thread(&old.thread).unwrap().unwrap().chat, new.chat);
        let _ = node.engine.end_processes(&new.chat).await;
        node.engine.shutdown().await;
    }

    /// As [`what_a_move_asks_of_a_held_store_stalls_nothing_else`], for the
    /// turn that leaves its thread's harness draining: told apart up to the
    /// move, which is refused, so the other harness is never started.
    ///
    /// In a process of its own, as
    /// [`a_chat_is_left_draining_only_once_the_release_under_way_is_over`].
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn what_leaving_a_harness_draining_asks_of_a_held_store_stalls_nothing_else() {
        use crate::held_store::{stalled, steps, ticking};
        const OWN: &str = "PILL_TEST_DRAINS_UNDER_A_HELD_STORE";
        if std::env::var_os(OWN).is_none() {
            let never = std::env::temp_dir().join(format!("pill-agent-never-done-{}", uuid::Uuid::new_v4()));
            let ran = tokio::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "threads::held_across_a_move::what_leaving_a_harness_draining_asks_of_a_held_store_stalls_nothing_else", "--nocapture"])
                .env(OWN, "1")
                .env("ZERON_MOCK_BACKGROUND_AGENT", never)
                .env("ZERON_MOCK_DELAY_MS", "600000")
                .kill_on_drop(true)
                .output()
                .await
                .unwrap();
            let said = String::from_utf8_lossy(&ran.stdout);
            assert!(ran.status.success() && said.contains("1 passed"), "{said}\n{}", String::from_utf8_lossy(&ran.stderr));
            return;
        }
        let place = Place::new("drains-held");
        let node = place.node().await;
        let old = place.thread(node.store(), "drains", None);
        made(&node, &old).await;
        let request = json!({ "prompt": "hi", "harness": "mock", "model": null, "reasoning": null, "cwd": old.folder, "sandbox": "workspace-write", "autoApprove": true, "access": "full-access", "resume": null });
        node.engine.call(engine::CALL_COMMAND, json!({ "chatId": old.chat, "command": { "kind": "run", "messageId": uuid::Uuid::new_v4().to_string(), "request": request } })).await.unwrap();
        until("a turn runs, with work in the background", async || node.engine.turn_running(&old.chat) && node.engine.holds_work(&old.chat)).await;
        let _told = claim_follower(&node.threads, &old.thread, || Ok(true)).unwrap();
        node.store().hold_db_for_test().execute_batch("CREATE TRIGGER kept_chat BEFORE UPDATE OF chat ON threads BEGIN SELECT RAISE(ABORT, 'its chat is kept'); END;").unwrap();
        let slot = pill_proto::wire::foreground_slot("devin");
        let order: pill_proto::wire::StartTurn = serde_json::from_value(json!({
            "id": uuid::Uuid::new_v4().to_string(),
            "thread": old.thread,
            "message": { "id": "m1", "from": { "kind": "system" }, "text": "go on" },
            "token": "a-token",
            "ask_before": pill_proto::wire::AskBefore::Nothing,
            "harness": "devin",
            "slot_id": slot,
            "generation": 7,
            "handoff": { "generation": 7, "from_harness": "mock", "to_harness": "devin", "from_slot": pill_proto::wire::foreground_slot("mock"), "to_slot": slot, "earlier": "Member: hi", "carried_tokens": 1, "thread_version": 1, "through_seq": 3, "drains": true },
        }))
        .unwrap();
        let ticks = ticking();
        let on = node.clone();
        let (gave, looks) = steps(&node, &ticks, async move { crate::drive::start_for_test(&on, order).await }).await;
        let refused = gave.expect_err("its chat is kept");
        for at in [
            "store::Store::harness_generation < drive::start_noting",
            "store::Store::draining_slots < drive::start_noting",
            "store::Store::harness_session < drive::start_noting",
            "store::Store::set_harness_session < drive::start_noting",
            "store::Store::retire_tools_key < drive::start_noting",
            "store::Store::set_slot_drain < drive::start_noting",
            "store::Store::set_thread_chat_at < threads::Moving::to",
        ] {
            assert!(looks.iter().any(|(from, _)| from.starts_with(at)), "{at}: {refused:#}: {looks:?}");
        }
        assert!(stalled(&looks).is_empty(), "{looks:?}");
        let _ = node.engine.end_processes(&old.chat).await;
        node.engine.shutdown().await;
    }
}

#[cfg(test)]
mod stranded_followers {
    use super::*;

    const SOON: Duration = Duration::from_millis(5);

    fn thread(n: u8) -> ThreadId {
        ThreadId::parse(&format!("thr_01ARZ3NDEKTSV4RRFFQ69G5FA{n}")).unwrap()
    }

    /// What a follower was told is held and never read, as it ended, is held
    /// still; any other word it did not read says nothing of that.
    #[test]
    fn what_a_follower_never_read_is_held_still() {
        let told = |notes: Vec<Note>| {
            let (tx, rx) = mpsc::unbounded_channel();
            notes.into_iter().for_each(|note| tx.send(note).unwrap());
            let mut held = HeldOver::default();
            let unread = held.left_unread(rx);
            assert!(tx.is_closed() && tx.send(Note::Held).is_err(), "nothing more is told it");
            (unread, held)
        };
        assert_eq!(told(vec![]), (false, HeldOver::default()));
        assert_eq!(told(vec![Note::Look]), (false, HeldOver::default()));
        assert_eq!(told(vec![Note::Look, Note::Held]), (true, HeldOver { holding: true, channel_bypass: false }));
        assert_eq!(told(vec![Note::ChannelBypass, Note::Held]), (true, HeldOver { holding: true, channel_bypass: true }));
    }

    /// The task there as a thread is told something ends before it hears of
    /// it, forgotten already or not yet: the one started next hears it. Of a
    /// thread that is not here nothing is told, nor is it asked for on and on.
    /// One started for a word has it from its start.
    #[test]
    fn what_a_follower_ends_before_it_is_told_goes_to_the_next() {
        for forgotten in [true, false] {
            let threads = Threads::new();
            let ends = std::cell::RefCell::new(Some(claim_follower(&threads, &thread(1), || Ok(true)).unwrap()));
            let next = std::cell::RefCell::new(None);
            let claim = || {
                // There as it is looked for the first time, and gone right after.
                let Some(ends) = ends.take() else { return claim_follower(&threads, &thread(1), || Ok(true)) };
                drop(ends);
                if forgotten {
                    remove_closed_task(&threads, &thread(1));
                }
                None
            };
            let told = tell(&threads, &thread(1), Note::Held, claim, |mut rx| {
                assert!(matches!(rx.try_recv(), Ok(Note::Held)), "told as it starts: {forgotten}");
                next.replace(Some(rx));
            });
            assert!(told);
            let mut next = next.take().expect("another is started");
            assert!(next.try_recv().is_err(), "told once");
        }
        let claims = std::cell::Cell::new(0);
        let gone = || {
            claims.set(claims.get() + 1);
            None
        };
        assert!(!tell(&Threads::new(), &thread(1), Note::Held, gone, |_| panic!("nothing to start")), "no task was told");
        assert_eq!(claims.get(), 2);
    }

    /// One failure is tried again after the base wait, and the next, once a
    /// follower was well, after the base wait again.
    #[test]
    fn a_single_failure_is_tried_again_at_once_each_time() {
        let threads = Threads::new();
        for _ in 0..3 {
            assert_eq!(threads.stranded_again(&thread(1), SOON), Some(HELD_TOLD_AGAIN));
            threads.not_stranded(&thread(1));
            assert!(threads.stranded.lock().unwrap().is_empty(), "nothing kept of it");
        }
    }

    /// A follower done with the thread lets go of the count it found, never of
    /// one that another, failing since, has added to.
    #[test]
    fn a_newer_followers_failure_is_not_taken_out() {
        let threads = Threads::new();
        threads.not_stranded_since(&thread(1), None);
        let none = threads.stranded_times(&thread(1));
        threads.stranded_again(&thread(1), SOON).unwrap();
        threads.not_stranded_since(&thread(1), none);
        let once = threads.stranded_times(&thread(1));
        assert_eq!((none, once), (None, Some(1)));
        assert_eq!(threads.stranded_again(&thread(1), SOON), Some(HELD_TOLD_AGAIN * 2));
        threads.not_stranded_since(&thread(1), once);
        assert_eq!(threads.stranded_times(&thread(1)), Some(2));
        threads.not_stranded_since(&thread(1), Some(2));
        assert!(threads.stranded.lock().unwrap().is_empty(), "nothing kept of it");
    }

    /// Failures in a row wait twice as long each time, to a most, and are
    /// given up on; a thread's own count, of no other's.
    #[test]
    fn failures_in_a_row_wait_longer_and_are_given_up_on() {
        let threads = Threads::new();
        let waits: Vec<u64> = std::iter::from_fn(|| threads.stranded_again(&thread(1), SOON)).map(|wait| wait.as_secs()).collect();
        assert_eq!(waits, [1, 2, 4, 8, 16, 30]);
        assert_eq!(waits.len(), STRANDED_RETRIES as usize);
        assert!(threads.stranded.lock().unwrap().is_empty(), "given up on: nothing kept of it");
        assert_eq!(threads.stranded_again(&thread(1), SOON), Some(HELD_TOLD_AGAIN), "a later failure starts afresh");
        assert_eq!(threads.stranded_again(&thread(2), SOON), Some(HELD_TOLD_AGAIN));
        assert_eq!(threads.stranded_again(&thread(1), SOON), Some(HELD_TOLD_AGAIN * 2));
    }

    /// A follower that ran a good while before it failed: the first failure.
    #[test]
    fn a_failure_long_after_the_last_is_the_first() {
        let threads = Threads::new();
        for _ in 0..STRANDED_RETRIES {
            threads.stranded_again(&thread(1), SOON).unwrap();
        }
        assert_eq!(threads.stranded_again(&thread(1), STRANDED_FORGOTTEN), Some(HELD_TOLD_AGAIN));
        assert_eq!(threads.stranded_again(&thread(1), SOON), Some(HELD_TOLD_AGAIN * 2));
        assert!(STRANDED_FORGOTTEN > HELD_TOLD_AGAIN_AT_MOST);
    }
}

#[cfg(test)]
mod server_integrations {
    use super::server_integration;
    use pill_proto::ResolvedMcpServer;

    fn given(name: &str, integration: Option<&str>) -> ResolvedMcpServer {
        ResolvedMcpServer { id: "mcp_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap(), name: name.into(), local: false, integration: integration.map(str::to_owned), safety_notes: Vec::new() }
    }

    /// A tool server's integration, by the name the harness calls it: in
    /// any case, `_` read as `-`; a server added by hand, or one no turn
    /// was given, serves none.
    #[test]
    fn a_servers_integration_is_found_by_the_name_the_harness_calls_it() {
        let servers = vec![given("better-stack", Some("better-stack")), given("desk", Some("com.example.desk")), given("docs", None)];
        assert_eq!(server_integration(&servers, "better-stack").as_deref(), Some("better-stack"));
        assert_eq!(server_integration(&servers, "Better_Stack").as_deref(), Some("better-stack"));
        assert_eq!(server_integration(&servers, "desk").as_deref(), Some("com.example.desk"));
        assert_eq!(server_integration(&servers, "docs"), None, "added by hand");
        assert_eq!(server_integration(&servers, "elsewhere"), None);
        assert_eq!(server_integration(&servers, ""), None);
        assert_eq!(server_integration(&[], "better-stack"), None);
    }
}

/// A write that holds the store (a slow commit, a checkpoint of its log)
/// holds up the thread whose list is to be kept, and nothing else on the
/// runtime. One worker each: were the wait for the store on it, no timer
/// would fire until the store is let go.
#[cfg(test)]
mod kept_off_the_workers {
    use super::*;
    use crate::held_store::{Beside, beside, goes_on, hold_store, next_at, stalled, stalls, steps, ticking, until};
    use crate::node::test_node::{Place, chat_in_engine};
    use pill_proto::transcript::EntryBody;

    /// Stalls the store's `nth` commit from now, as a slow disk does: inside
    /// the write, which holds the store meanwhile. Told as it is reached, and
    /// over once the sender is dropped.
    fn stall_commit(node: &Node, nth: usize) -> (std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
        let (reached_tx, reached) = std::sync::mpsc::channel();
        let (let_go, wait) = std::sync::mpsc::channel::<()>();
        let mut commits = 0;
        node.store().hold_db_for_test().commit_hook(Some(move || {
            commits += 1;
            if commits == nth {
                let _ = reached_tx.send(());
                let _ = wait.recv();
            }
            false
        }));
        (reached, let_go)
    }

    /// One number of the node's file as last committed, read past the store.
    fn committed(place: &Place, sql: &str) -> i64 {
        rusqlite::Connection::open(place.data().join("node.sqlite3")).unwrap().query_row(sql, [], |row| row.get(0)).unwrap()
    }

    fn message(id: &str, steer: bool) -> MessageRow {
        MessageRow { id: id.into(), sender: "{}".into(), text: id.into(), prompt: id.into(), words: None, steer, model: None, mentions: "[]".into(), ephemeral: None, files: "[]".into(), via: None, in_app: false, attachments: Vec::new(), via_from: None, sender_name: None, silent: false, attached: None, turn_id: None }
    }

    /// The follower itself: what it is told while the store is held is kept
    /// once it is let go, in the order it was told.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_followers_list_waits_for_a_held_store_off_the_runtime() {
        let place = Place::new("kept-off-workers");
        let node = place.node().await;
        let row = place.thread(node.store(), "busy", None);
        chat_in_engine(&node, &row.chat, std::path::Path::new(&row.folder)).await;
        node.threads.note_created(&row.chat);
        ensure(&node, &row.thread);
        until("the thread is followed", || node.store().live_thread_ids().unwrap().contains(&row.thread));
        let ticks = ticking();
        goes_on(&ticks);
        let (before, rev) = (node.store().kept().unwrap(), node.store().spool_rev());

        let held = hold_store(&node);
        for text in ["first", "second"] {
            note(&node, &row.thread, Note::Cua { key: text.into(), open: false, entry: Box::new(EntryBody::Text { text: text.into() }) });
        }
        goes_on(&ticks);
        assert_eq!(node.store().spool_rev(), rev, "nothing is kept while the store is held");

        drop(held);
        until("both are kept", || node.store().kept().unwrap() >= before + 2);
        let kept = node.store().kept_after(0, 100).unwrap();
        let at = |text: &str| kept.iter().position(|(_, _, frame)| frame.contains(&format!("\"{text}\""))).unwrap_or_else(|| panic!("{text} was not kept: {kept:?}"));
        assert!(at("first") < at("second"), "{kept:?}");
    }

    /// A cut turn's messages are marked to run again in the same step off the
    /// runtime, and by the time the follower goes on.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_cut_turn_is_marked_off_the_runtime_too() {
        let place = Place::new("cut-off-workers");
        let node = place.node().await;
        let row = place.thread(node.store(), "cut", None);
        for id in ["m1", "m2"] {
            node.store().add_message(&row.thread, &message(id, false)).unwrap();
        }
        let pass = |id: &str, cut| Pass { pieces: Vec::new(), seen: Vec::new(), arrived: Vec::new(), answered: vec![id.into()], showed: Vec::new(), state: "{}".into(), cut };
        let ticks = ticking();

        let held = hold_store(&node);
        let keeping = tokio::spawn({
            let (node, row, cut, ended) = (node.clone(), row.clone(), pass("m1", true), pass("m2", false));
            async move {
                keep_pass(&node, &row.thread, &row.chat, cut).await.unwrap();
                keep_pass(&node, &row.thread, &row.chat, ended).await.unwrap();
            }
        });
        goes_on(&ticks);
        assert!(!keeping.is_finished(), "it waits for the store");

        drop(held);
        keeping.await.unwrap();
        for id in ["m1", "m2"] {
            assert!(node.store().message_answered(&row.thread, id).unwrap());
        }
        assert!(node.store().may_run_again(&row.thread, "m1").unwrap(), "cut: run again when asked for");
        assert!(!node.store().may_run_again(&row.thread, "m2").unwrap(), "ended: never");
    }

    /// The mark itself ([`crate::store::Store::turn_cut`]), a write of its own
    /// after the pass is kept: it stalls with the pass kept already, and the
    /// runtime goes on all the same.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_cut_turns_mark_alone_stalls_off_the_runtime() {
        let place = Place::new("mark-off-workers");
        let node = place.node().await;
        let row = place.thread(node.store(), "cut", None);
        node.store().add_message(&row.thread, &message("m1", false)).unwrap();
        let ticks = ticking();

        let (reached, let_go) = stall_commit(&node, 2);
        let keeping = tokio::spawn({
            let (node, row) = (node.clone(), row.clone());
            let pass = Pass { pieces: Vec::new(), seen: Vec::new(), arrived: Vec::new(), answered: vec!["m1".into()], showed: Vec::new(), state: "{}".into(), cut: true };
            async move { keep_pass(&node, &row.thread, &row.chat, pass).await.unwrap() }
        });
        reached.recv_timeout(Duration::from_secs(20)).expect("the mark is written");
        assert_eq!(committed(&place, "SELECT answered * 10 + again FROM messages WHERE id = 'm1'"), 10, "the pass is kept, the mark is not: the mark is what stalls");
        goes_on(&ticks);
        assert!(!keeping.is_finished(), "it waits for the mark");

        drop(let_go);
        keeping.await.unwrap();
        assert!(node.store().may_run_again(&row.thread, "m1").unwrap());
    }

    /// What the follower asks of the store where it cannot wait for it in
    /// turn: as it merges, and as it weighs what is held.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn what_a_step_asks_of_a_held_store_stalls_nothing_else() {
        let place = Place::new("asks-off-workers");
        let node = place.node().await;
        let row = place.thread(node.store(), "asks", None);
        node.store().add_message(&row.thread, &message("m1", false)).unwrap();
        let ticks = ticking();

        type Ask = fn(&Arc<Node>, &ThreadRow);
        fn who<'a>(node: &'a Arc<Node>, row: &'a ThreadRow) -> Who<'a> {
            Who { node, thread: &row.thread, chat: &row.chat }
        }
        fn event(node: &Arc<Node>, row: &ThreadRow, event: Value) {
            crate::run_usage::journal_event(node, row, &mut crate::run_usage::Seen::in_era(0), 1, &event);
        }
        let asks: [(&str, Ask); 11] = [
            ("hub_message", |node, row| drop(who(node, row).hub_message("m1"))),
            ("thread_of", |node, row| assert_eq!(who(node, row).thread_of(&row.chat).as_ref(), Some(&row.thread))),
            ("tool_label", |node, row| assert_eq!(who(node, row).tool_label(&json!({ "kind": "mcp", "server": crate::tools::SERVER, "tool": "no_such_tool" })).as_deref(), Some("no_such_tool"))),
            ("runs_on", |node, row| assert_eq!(who(node, row).runs_on().unwrap().harness, row.harness)),
            ("has_token", |node, row| assert!(has_token(node, &row.thread))),
            ("goes_into_its_chat", |node, row| assert!(goes_into_its_chat(node, row).is_ok())),
            ("is_steer_only_transcript", |node, row| assert!(!is_steer_only_transcript(node, &row.thread, &json!({ "upsert": [{ "entry": { "id": "m1", "role": "user" } }] }), None))),
            ("forget_untaken", |node, row| forget_untaken(node, &row.thread, "m1")),
            ("missed", |node, row| drop(missed(node, row, &message("m1", true), "its turn is over"))),
            ("note_run_session", |node, row| event(node, row, json!({ "type": "sessionStarted", "sessionId": "s1" }))),
            ("run_modes", |node, row| event(node, row, json!({ "type": "usage", "inputTokens": 1 }))),
        ];
        let mut stalled = Vec::new();
        for (what, ask) in asks {
            let held = hold_store(&node);
            let asked = tokio::spawn({
                let (node, row) = (node.clone(), row.clone());
                async move { ask(&node, &row) }
            });
            if stalls(&ticks) {
                stalled.push(what);
            }
            assert!(!asked.is_finished(), "{what} asks the store");
            drop(held);
            asked.await.unwrap();
        }
        assert!(stalled.is_empty(), "these hold up the runtime: {stalled:?}");
    }

    /// The follower as it starts, as it lets a token go and as it is told
    /// what it looks in the store for: each waits off the runtime.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_followers_own_looks_at_a_held_store_stall_nothing_else() {
        let place = Place::new("looks-off-workers");
        let node = place.node().await;
        let row = place.thread(node.store(), "looks", None);
        node.store().add_message(&row.thread, &message("m1", false)).unwrap();
        chat_in_engine(&node, &row.chat, std::path::Path::new(&row.folder)).await;
        node.threads.note_created(&row.chat);
        let ticks = ticking();
        let mut stalled = Vec::new();
        let mut look = |what: &'static str| {
            if stalls(&ticks) {
                stalled.push(what);
            }
        };

        // Where its list stands is read first, once its row is; its first
        // write marks it followed.
        let (reached, let_go) = stall_commit(&node, 1);
        let seen = next_at(&node, "store::Store::seen < threads::");
        let rx = claim_follower(&node.threads, &row.thread, || Ok(true)).unwrap();
        start_follower(&node, &row.thread, rx);
        let held = seen.held(&node);
        look("seen");
        assert!(held.waits(), "seen: it waits for the store all along");
        drop(held);
        reached.recv_timeout(Duration::from_secs(20)).expect("it is marked followed");
        assert_eq!(committed(&place, "SELECT live FROM threads"), 0, "the mark is what stalls");
        look("set_live");
        drop(let_go);
        until("the thread is followed", || node.store().live_thread_ids().unwrap().contains(&row.thread));

        let notes = [
            ("thread, for a move", "store::Store::thread < threads::", Note::Rechat { from: "another".into(), to: row.chat.clone(), drains: false }),
            ("turn_to_end", "store::Store::turn_to_end < threads::", Note::NeverBegan { message: "m1".into(), why: None, turn_id: None, let_go: false, marked: Vec::new() }),
        ];
        for (what, at, told) in notes {
            let asked = next_at(&node, at);
            note(&node, &row.thread, told);
            let held = asked.held(&node);
            look(what);
            assert!(held.waits(), "{what}: it waits for the store all along");
            drop(held);
            // Told after it, so read after it.
            note(&node, &row.thread, Note::Cua { key: what.into(), open: false, entry: Box::new(EntryBody::Text { text: what.into() }) });
            until("it goes on", || node.store().kept_after(0, 100).unwrap().iter().any(|(_, _, frame)| frame.contains(&format!("\"{what}\""))));
        }

        // With nothing left to run, its token goes.
        let turn = Pass { pieces: Vec::new(), seen: Vec::new(), arrived: Vec::new(), answered: vec!["m1".into()], showed: Vec::new(), state: node.store().thread(&row.thread).unwrap().unwrap().merge, cut: false };
        let (reached, let_go) = stall_commit(&node, 2);
        keep_pass(&node, &row.thread, &row.chat, turn).await.unwrap();
        reached.recv_timeout(TOKEN_KEPT * 4).expect("its token goes");
        assert_eq!(committed(&place, "SELECT token IS NOT NULL FROM threads"), 1, "the token's going is what stalls");
        look("clear_token");
        drop(let_go);
        until("its token is gone", || node.store().thread(&row.thread).unwrap().unwrap().token.is_none());
        assert!(stalled.is_empty(), "these hold up the runtime: {stalled:?}");
    }

    /// What a message told to a thread asks of the store on its way, on the
    /// task that brings it: whether the thread is here, its frame's note and
    /// answer, and its own row. Each is found to be asked, so none goes
    /// unlooked at.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn what_a_message_asks_of_a_held_store_on_its_way_stalls_nothing_else() {
        let place = Place::new("way-off-workers");
        let node = place.node().await;
        let row = place.thread(node.store(), "way", None);
        chat_in_engine(&node, &row.chat, std::path::Path::new(&row.folder)).await;
        node.threads.note_created(&row.chat);
        let only_its_turn = |id: &str| MessageRow { ephemeral: Some(true), ..message(id, true) };
        for frame in ["f1", "f2"] {
            node.store().take(frame, "{}", now_ms()).unwrap();
        }
        let ticks = ticking();
        let mut all = Vec::new();

        let (_, taken) = steps(&node, &ticks, {
            let (node, row) = (node.clone(), row.clone());
            async move { note(&node, &row.thread, Note::Look) }
        })
        .await;
        assert!(taken.iter().any(|(from, _)| from.starts_with("store::Store::thread_exists <")), "{taken:?}");
        all.extend(taken);
        until("the thread is followed", || node.store().live_thread_ids().unwrap().contains(&row.thread));

        let (_, taken) = steps(&node, &ticks, {
            let (node, row, message) = (node.clone(), row.clone(), only_its_turn("m1"));
            node.threads.defer(&row.thread, "m1", "f1");
            async move { answer_held(&node, &row, &message, Err(anyhow::anyhow!("its turn is over"))) }
        })
        .await;
        assert!(taken.iter().any(|(from, _)| from.starts_with("store::Store::finish_with <")), "{taken:?}");
        all.extend(taken);
        assert_eq!(node.store().done("f1").unwrap(), Some((false, Some("its turn is over".into()))));

        // No turn runs: it is dropped.
        let (steered, taken) = steps(&node, &ticks, {
            let (node, row, message) = (node.clone(), row.clone(), only_its_turn("m2"));
            async move { steer(&node, &row, message, Some("f2"), false).await }
        })
        .await;
        assert!(steered.is_ok(), "{steered:?}");
        assert!(taken.iter().any(|(from, _)| from.starts_with("store::Store::done <")), "{taken:?}");
        all.extend(taken);

        let (_, taken) = steps(&node, &ticks, {
            let (node, thread, message) = (node.clone(), row.thread.clone(), only_its_turn("m3"));
            async move { hold_for_next_turn_by_id(&node, &thread, message).await }
        })
        .await;
        assert!(taken.iter().any(|(from, _)| from.starts_with("store::Store::message_arrived <")), "{taken:?}");
        all.extend(taken);

        let stalled = stalled(&all);
        assert!(stalled.is_empty(), "these hold up the runtime: {stalled:#?}");
        node.engine.shutdown().await;
    }

    /// One thread's wait for the store, as it is first told something or its
    /// token is taken out, is no other thread's: what another is told, and a
    /// message it is given, go on meanwhile.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_threads_wait_for_a_held_store_holds_up_no_other_thread() {
        let place = Place::new("waits-apart");
        let node = place.node().await;
        let [waits, other] = ["waits", "other"].map(|name| place.thread(node.store(), name, None));
        chat_in_engine(&node, &other.chat, std::path::Path::new(&other.folder)).await;
        node.threads.note_created(&other.chat);
        ensure(&node, &other.thread);
        until("the other is followed", || node.store().live_thread_ids().unwrap().contains(&other.thread));
        let ticks = ticking();
        goes_on(&ticks);

        let told = beside(
            &node,
            &ticks,
            {
                let (node, thread) = (node.clone(), waits.thread.clone());
                move || drop(claim_follower(&node.threads, &thread, || node.store().thread_exists(&thread)).expect("it is here"))
            },
            {
                let (node, thread) = (node.clone(), other.thread.clone());
                move || note(&node, &thread, Note::Look)
            },
        )
        .await;
        let given = beside(
            &node,
            &ticks,
            {
                let (node, thread) = (node.clone(), waits.thread.clone());
                move || assert!(node.threads.clear_token_unless_giving(&thread, || node.store().clear_token(&thread)).unwrap())
            },
            {
                let (node, thread) = (node.clone(), other.thread.clone());
                move || drop(node.threads.giving(&thread))
            },
        )
        .await;
        assert_eq!([("told", told), ("given", given)], [("told", Beside::FREE), ("given", Beside::FREE)]);
        node.engine.shutdown().await;
    }

    /// A message given to the thread whose token is being taken out waits for
    /// that, off the runtime, and then sees the token gone.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_give_waits_for_its_own_threads_token_to_go_off_the_runtime() {
        let place = Place::new("give-waits");
        let node = place.node().await;
        let row = place.thread(node.store(), "token", None);
        let ticks = ticking();
        let (seen_tx, seen) = std::sync::mpsc::channel();
        let given = beside(
            &node,
            &ticks,
            {
                let (node, thread) = (node.clone(), row.thread.clone());
                move || assert!(node.threads.clear_token_unless_giving(&thread, || node.store().clear_token(&thread)).unwrap())
            },
            {
                let (node, thread) = (node.clone(), row.thread.clone());
                move || {
                    let _giving = node.threads.giving(&thread);
                    seen_tx.send(aside(|| node.store().thread(&thread)).unwrap().unwrap().token).unwrap();
                }
            },
        )
        .await;
        assert_eq!(seen.recv().unwrap(), None, "the token is gone by the time the give goes on");
        assert_eq!(given, Beside { over: false, stalled: false });
        node.engine.shutdown().await;
    }

    /// A thread is claimed once the sweep's gate is let go, and waits for it
    /// off the runtime, where a folder is opened again behind the gate with
    /// the store held.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_claim_waits_for_the_sweeps_gate_off_the_runtime() {
        let place = Place::new("claim-gate");
        let node = place.node().await;
        let [opened, told] = ["opened", "told"].map(|name| place.thread(node.store(), name, None));
        let ticks = ticking();
        let claimed = beside(
            &node,
            &ticks,
            {
                let (node, data) = (node.clone(), place.data());
                move || {
                    tokio::runtime::Handle::current().block_on(crate::drive::reopen_in(node.store(), &data, &opened)).unwrap();
                }
            },
            {
                let (node, thread) = (node.clone(), told.thread.clone());
                move || drop(claim_follower(&node.threads, &thread, || Ok(true)).expect("it has no task"))
            },
        )
        .await;
        assert_eq!(claimed, Beside { over: false, stalled: false });
        node.engine.shutdown().await;
    }

    /// What a thread's follower, the watch of a steer and an edited message's
    /// fork ask of the store on their way. With it held by another at any of
    /// them, the rest of the runtime goes on, here on its one worker.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn what_a_steers_watch_and_a_fork_ask_of_a_held_store_stalls_nothing_else() {
        let place = Place::new("watch-held");
        let node = place.node().await;
        let row = place.thread(node.store(), "watched", None);
        chat_in_engine(&node, &row.chat, std::path::Path::new(&row.folder)).await;
        let ticks = ticking();

        let (on, of) = (node.clone(), row.clone());
        let ((), looks) = steps(&node, &ticks, async move { release_live_on_exit(&on, &of.thread, &of.chat) }).await;
        assert!(looks.iter().any(|(from, _)| from.starts_with("store::Store::release_live < threads::release_live_on_exit")), "{looks:?}");
        assert!(stalled(&looks).is_empty(), "{looks:?}");

        // Held for the version the edit replaces.
        let dropped = message("d1", true);
        node.store().add_message(&row.thread, &dropped).unwrap();
        node.threads.held.lock(&row.thread).await.push_back(dropped);
        let (on, of) = (node.clone(), row.clone());
        let ((), looks) = steps(&node, &ticks, async move { drop_held_for_fork(&on, &of).await }).await;
        for at in ["store::Store::forget_all_untaken < threads::drop_held_for_fork", "store::Store::message_arrived < threads::drop_held_for_fork"] {
            assert!(looks.iter().any(|(from, _)| from.starts_with(at)), "{at}: {looks:?}");
        }
        assert!(stalled(&looks).is_empty(), "{looks:?}");
        assert!(node.threads.held.lock(&row.thread).await.is_empty(), "dropped");

        // A task of its own, until the engine says what came of the steer.
        let watched = message("s1", true);
        node.store().add_message(&row.thread, &watched).unwrap();
        node.threads.begin_steer_watch(&row.thread, &watched, "c1");
        let next = next_at(&node, "store::Store::thread < threads::watch_steer");
        watch_steer(&node, &row.thread, &row.chat, &watched, "c1", SteerWatch { hold_again: false, listed: false, past_action: false });
        let look = next.held(&node);
        let stood_still = stalls(&ticks);
        assert!(look.waits(), "the watch waits for the store still");
        drop(look);
        assert!(!stood_still, "a steer's watch");
        node.engine.shutdown().await;
    }
}
