//! Running turns.
//!
//! One task. It hears everything that bears on a turn, one thing at a time:
//! the events the record appends, the turn marks the transcript store has
//! written, what nodes say, and nodes coming and going. It decides nothing
//! about who may run: the record does. When the record says a turn has
//! started, the runner picks the node, sends `CreateThread` the first time
//! and `StartTurn` with the message; when the turn's end mark is safely
//! written, it tells the record, which frees the room and admits the next.
//!
//! Every frame it sends and every command it gives the record carries an id
//! made from what it is for. So after the hub is killed and started again,
//! doing the same thing a second time changes nothing: the node does a frame
//! once, and the record a command once.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use pill_proto::command::{
    AnswerUse, AskWithdraw, ItemRelease, NoticePost, OnQueued, OnThread, OnTurn, QueuedOne, SteerFolded, SteerQueuedChannels, ThreadRename, TurnCut, TurnEnd, TurnProgress,
    SourceRead, TurnBegun, TurnStart, TurnWanted,
};
use pill_proto::transcript::{system_summary, MessageFrom};
use pill_proto::wire::{
    self, AnswerOrder, AskBefore, AskDetail, CreateThread, HelperFrame, HubFrame, Opening, QuietFrame, StartTurn, StateFrame, Steer,
    ThreadOrder, TurnMark, TurnMessage, TurnOutcome,
};
use pill_proto::QueuedMessage;
use pill_proto::{
    Actor, Ask, AskId, AskState, AsksFirst, Cause, Command, ContextUse, Event, EventKind, HowEnded, Item, ItemState, Millis, NodeId,
    Output, Place, PlaceId,
    Harness, Project, Rejected, Role, RowKind, Rule, RuleKind, RuleState, Scope, SessionSource, SourceFormat, SourceState, Thread,
    ThreadId, ThreadState, Workspace,
    WORKSPACE_KEY,
};
use pill_record::{SqliteStore, StoreError};
use sha2::{Digest, Sha256};
use tokio::sync::{mpsc, oneshot};

use crate::clock::Clock;
use crate::config::Config;
use crate::harness_route::{api_models_for, model_named_for, validate_antigravity_model};
#[cfg(test)]
use crate::harness_route::antigravity_slug;
use crate::helper::{self, ByRecord, HelperAnswer, HelperAsk};
use crate::keys::Keys;
use crate::limit_watch::BackScope;
use crate::outbox::{Link, Outbox, Speaks};
use crate::reads::built_on_heap;
use crate::record::Record;
use crate::settings::NodeSettings;
use crate::tokens::Tokens;
use crate::transcripts::{KeptResume, KeptRetry, Meta, ThreadView, Transcripts};

// The built-in system prompt, held to the tools each thread is offered. A
// module of the runner's, kept in a file of its own beside it.
#[path = "../prompt.rs"]
pub(crate) mod prompt;
use prompt::*;
pub use prompt::{
    RECALL_INSTRUCTION,
    REPLY_FORMATS_RULE,
};

// The dead-coordinator watchdog (B96 follow-up 5): a module of the
// runner's, kept in a file of its own beside it.
#[path = "../dead_turns.rs"]
pub(crate) mod dead_turns;

// The runner's parts, each a module of its own beside this one.
mod context;
pub mod delegation;
pub mod health;
mod dispatch;
pub mod inline;
mod lifecycle;
mod retry;
mod limits;
mod asks;
mod steer;
mod returned;
pub(crate) use returned::MOST_RETURNED_PER_FRAME;
mod recovery;
pub(crate) mod compaction;
pub(crate) mod idle_compaction;
#[cfg(test)]
mod tests;

use context::*;
use dispatch::*;
use lifecycle::*;
use retry::*;
use limits::*;
use steer::*;
use recovery::*;

/// Whether `node` is what runs `thread`: its own sandbox's link, or the
/// node or link its transcript says runs it.
fn runs_thread(transcripts: &Transcripts, links: Option<&crate::sandbox_links::SandboxLinks>, thread: &ThreadId, node: &NodeId) -> bool {
    links.and_then(|l| l.binding(thread)).is_some_and(|b| &b.link == node) || transcripts.view(thread).and_then(|view| view.runner()).as_ref() == Some(node)
}

/// Whether `node` is an Agent-Managed server that refuses `row`'s work
/// (`reaching`): one of another project's, or any to a contact's
/// conversation ([`pill_proto::AgentManagedNode::admits`]). Any other
/// machine is none.
fn server_turns_away(node: &pill_proto::Node, row: &Thread, reaching: &pill_proto::Reaching) -> bool {
    node.agent_managed.as_ref().is_some_and(|managed| row.contact_conversation() || managed.admits(Some(reaching), &node.name).is_err())
}

/// [`server_turns_away`] as the record stands now, connected or not. What
/// the hub last noted runs a thread ([`ThreadView::runner`]) may still name
/// the server of a project it has left, so whoever sends there for the
/// thread asks this first, and says of one that refuses it what it says of
/// a thread on no machine: never the server's name, nor that it is away. A
/// sandbox's link has no row, and is none; a thread no longer there is
/// refused by every server.
pub(crate) fn server_refuses_in(store: &SqliteStore, thread: &ThreadId, node: &NodeId) -> Result<bool, StoreError> {
    let Some(node) = store.find::<pill_proto::Node>(node.as_str())?.filter(|node| node.agent_managed.is_some()) else { return Ok(false) };
    let Some(row) = store.find::<Thread>(thread.as_str())? else { return Ok(true) };
    Ok(server_turns_away(&node, &row, &crate::reach::reaching(store, &row)?))
}

/// [`server_refuses_in`], read now. Fails closed: a record that cannot be
/// read refuses.
pub(crate) async fn server_refuses(record: &Record, thread: &ThreadId, node: &NodeId) -> bool {
    let (of, on) = (thread.clone(), node.clone());
    record.read_fast(move |store| server_refuses_in(store, &of, &on)).await.unwrap_or(true)
}

/// [`server_refuses`] for what says an entry of the hub's own into a
/// thread's transcript, in order and under a lock, and so cannot wait for it
/// as a task does ([`Record::read_now`]). Only of a node `nodes` has as
/// Agent-Managed is the record asked at all: any other refuses nothing.
/// Fails closed too, a record not read in time included.
pub(crate) fn server_refuses_now(nodes: &crate::nodes::Nodes, record: &Record, thread: &ThreadId, node: &NodeId) -> bool {
    if !nodes.is_agent_managed(node) {
        return false;
    }
    let (of, on) = (thread.clone(), node.clone());
    record.read_now(move |store| server_refuses_in(store, &of, &on)).unwrap_or(true)
}

/// As the hub starts, before any token left behind is looked for and any
/// node is back: every thread an Agent-Managed server refuses lets go of it
/// in the record (`hub.servers_let_go`, one whose turn runs there left
/// alone), then in what the hub noted of it. The second looks at each thread
/// noted on such a server whose row names it no more, however that came to
/// be: a hub stopped between a move and its word of it left those too. A
/// record that fails leaves all as it was, said: each is asked of again
/// before anything is sent there ([`server_refuses`]), and at the next start.
///
/// The token of each goes with its note, as where one is let go of as the hub
/// runs: the server has a copy of it. Here, by what is noted of the server, as
/// what is left once that is cleared says too little to go by: a thread last
/// in a sandbox before, or whose row names another machine by now, keeps a
/// token that is not left behind ([`Tokens::drop_left_behind`]). One `keys.db`
/// will not drop keeps its note, so that the next start finds it again.
///
/// No last order goes to a server here: what a thread left running there is
/// not ended.
///
/// Never on a copy a move left, nor a shadow: neither runs a turn.
pub(crate) async fn servers_let_go_at_start(record: &Record, transcripts: &Transcripts, tokens: &Tokens) {
    let id = format!("servers-let-go:{}:{}", record.now(), record.revision());
    if let Err(err) = record.hub(id, Command::HubServersLetGo(pill_proto::command::NoArgs {})).await {
        eprintln!("pill-hub: the threads Agent-Managed servers refuse were not let go of (again at the next start): {err}");
    }
    let noted = transcripts.noted_on_nodes();
    if noted.is_empty() {
        return;
    }
    let left = record
        .read(move |store| {
            let servers: std::collections::HashSet<NodeId> = store.all::<pill_proto::Node>()?.into_iter().filter(|node| node.agent_managed.is_some()).map(|node| node.id).collect();
            let mut left = Vec::new();
            for (thread, server) in noted.into_iter().filter(|(_, node)| servers.contains(node)) {
                if store.find::<Thread>(thread.as_str())?.is_none_or(|row| row.node.as_ref() != Some(&server)) && server_refuses_in(store, &thread, &server)? {
                    left.push((thread, server));
                }
            }
            Ok(left)
        })
        .await;
    let left = match left {
        Ok(left) => left,
        Err(err) => {
            eprintln!("pill-hub: the threads noted on Agent-Managed servers that refuse them could not be read (again at the next start): {err}");
            return;
        }
    };
    for (thread, server) in &left {
        let Some(view) = transcripts.view(thread) else { continue };
        // First, while the note of where it was handed still stands: a hub
        // stopped in between finds it again. (One refused is said there.)
        if tokens.forget(thread).is_err() {
            continue;
        }
        forget_compaction_sent(transcripts, thread);
        if view.last_host.is_none() {
            transcripts.set(thread, Meta::LastHost(crate::transcripts::Host::Node(server.clone())));
        }
        transcripts.set(thread, Meta::NoNode);
        if view.turn_open {
            transcripts.set(thread, left_turn());
        }
    }
    if !left.is_empty() {
        eprintln!("pill-hub: {} threads let go of Agent-Managed servers that refuse them", left.len());
    }
}
use compaction::*;
pub use lifecycle::{PreparedChange, PreparedStaleWork, StaleBatch, StaleFlight, StaleWorkPause};
pub use context::{
    join_context,
    PULSE_BYTES,
    PROJECT_PULSE_DELTA_BYTES,
    PROJECT_PULSE_COOLDOWN_MS,
    ProjectPulseSent,
    CROSS_PROJECT_PULSE_BYTES,
    CROSS_PROJECT_PULSE_COOLDOWN_MS,
    CrossPulseSent,
    PathShare,
};
#[cfg(test)]
pub(crate) use context::{from_of, project_turn_context_in};
pub(crate) use compaction::Compactings;
pub use dispatch::{LeaseHold, RunsRefusalKind, RunsRefused, WantHold};
pub(crate) use recovery::says_transient as sandbox_says_transient;
pub(crate) use recovery::sandbox_start_reasons;
#[cfg(test)]
pub(crate) use recovery::sandbox_words;
pub(crate) use recovery::words_say_transient as sandbox_words_say_transient;
#[cfg(test)]
pub(crate) use recovery::is_unplanned_crash;
pub use lifecycle::{
    stuck_reason,
    HeldNudge,
};
pub use retry::{HoldFor, MAX_TRANSIENT_RESUMES};
pub use steer::{
    Order,
    SentSteer,
    ChannelSteer,
    STEERS_AT_START_PAUSE,
};
pub(crate) use context::{
    reads_only_of,
    peer_questions_note,
    queued_helpers_note,
    peer_answer_text,
    another_sender_queued,
    reply_on_elsewhere,
    group_note,
    turn_sender,
    SenderNames,
    needs_sender_names,
    sender_names,
    sender_message_context,
    message_context,
    with_turn_channel,
    turn_channel,
    signal_once,
    read_once,
    heavy_jobs_rules_of,
    READ_ON_HUB,
    path_share,
    with_attachments_now,
    message_files,
    notes_for,
    withheld_nodes,
};
#[cfg(test)]
pub(crate) use context::{with_attachments, with_attachments_spent};
#[cfg(test)]
pub(crate) use retry::{gateway_auth_resume_wait, resume_wait};
pub(crate) use dispatch::kept_through_pause;
pub(crate) use lifecycle::{harness_output_read, how_of, turn_has_harness_output};
pub(crate) use retry::{
    SignInAgain,
    Retrying,
    InFlight,
    retryable,
    spread,
    signin_refused,
    uses_gateway_auth,
    gateway_transient_auth_refusal,
    ResumeKind,
    resume_wait_of,
    transient_resume,
    transient_resume_kind,
    stream_chunk_headline,
    poisoned_history,
    mcp_init_failure,
    ContextRejections,
    status_code,
    MAX_PARSED_RETRY_AFTER,
    retry_after,
    retry_after_at,
    wait_until,
    time_said,
    limit_of_account,
    limit_stop,
    outage_stop,
    stop_kind_of,
};
pub(crate) use steer::{
    Late,
    Folded,
    Steered,
    SteeredIds,
};

/// What the runner is told.
pub enum Msg {
    /// The record appended these, in this order.
    Events(Vec<Event>),
    /// The seat of every live thread a batch may have moved, read off the
    /// loop after `generation` was taken ([`Runner::seat_moved`]), to be seated here.
    Reseated { generation: u64, every: Vec<(Thread, crate::reach::SeatReach)> },
    /// A turn's start or end is safely written.
    Mark { thread: ThreadId, seq: u64, mark: TurnMark },
    /// The first words or action of a thread's agent since it was asked to
    /// be told of are safely written ([`crate::transcripts::Transcripts::tell_first_output`]):
    /// the better name its first turn held back is asked for.
    FirstOutput { thread: ThreadId },
    /// The first turn of `thread`, on `message`, has held its better name
    /// back as long as it may ([`Runner::hold_naming`]).
    NamingDue { thread: ThreadId, message: String },
    /// A compaction a node wrote is safely written, for the first time
    /// (`hub.thread_compacted`).
    Compacted { thread: ThreadId, seq: u64, before_tokens: Option<u64>, after_tokens: Option<u64>, trigger: Option<String>, at: Millis },
    /// A compaction turn's time is up ([`compaction::COMPACT_DEADLINE`]).
    CompactDue { thread: ThreadId, message: String },
    /// An idle thread's prompt cache is about to expire: compacted first,
    /// where the workspace asks ([`idle_compaction`]). For the turn that
    /// ended at `after_turn_at`; a later one's look supersedes it.
    PreExpiryCompactDue { thread: ThreadId, after_turn_at: Millis },
    /// Every idle thread looked at once for pre-expiry compaction: the
    /// hub's start, or the setting or a cache lifetime changed
    /// ([`idle_compaction`]).
    PreExpiryCompactSweep,
    /// A standalone compaction scheduled by a caller of its own
    /// ([`Runner::schedule_standalone_compaction`]): run for the turn that
    /// ended at `after_turn_at` whatever the workspace's idle compaction
    /// says, telling `/compact` `instructions` (none: the checkpoint).
    /// `wiki`: a wiki review's, weighed again as it is due.
    StandaloneCompactDue { thread: ThreadId, after_turn_at: Millis, instructions: Option<String>, wiki: bool },
    /// A thread's Claude Code requests were seen writing its prompt cache for
    /// `ttl`, the newest that did at `at`, read off its node's usage: what
    /// its pre-expiry compaction is timed against first
    /// ([`idle_compaction`]). Only the node its session runs on (`node`) is
    /// heard for it.
    CacheTtlObserved { node: NodeId, thread: ThreadId, ttl: pill_proto::PromptCacheTtl, at: Millis },
    /// A standalone compaction (`message`) `node` came back without, with no
    /// turn of its thread open: let go a little after, once what the node
    /// still had to say of it is in ([`Runner::on_standalone_lost_due`]).
    StandaloneLostDue { node: NodeId, thread: ThreadId, message: String },
    /// The late end, at `seq`, of a turn the hub cut (its node away,
    /// `settle`, stuck) is safely written. Nobody is told of it as an end
    /// ([`Msg::Mark`] is never sent for it); only a refusal of that turn its
    /// node's word never lifted is let go of (B50 R2). `turn_id`: the turn
    /// that end names, if it names one.
    CutEnded { thread: ThreadId, seq: u64, turn_id: Option<pill_proto::TurnId> },
    /// What a harness asked, or how its ask closed, is safely written.
    Asked { thread: ThreadId, ask: AskId, detail: AskDetail },
    /// A node said hello. `live`: the threads whose turns it says are live,
    /// or None from a node that does not say.
    /// `speaks`: what it reads and does, as its line keeps it too
    /// ([`crate::outbox::Line::speaks`]). What a frame to it may hold is
    /// read there ([`Outbox::link`]), never from this message: its line
    /// takes frames before this is handled.
    /// `await_word_conn`: the connection it came back on, when the threads
    /// whose tokens its last word kept served wait on it to say again what
    /// they hold ([`crate::tokens::Tokens::await_word`], marked as it was
    /// welcomed, before any frame of it was read): settled a little after
    /// (`Msg::WordDue`).
    /// `conn`: the connection it was welcomed on, what it says is live is
    /// kept against ([`Runner::back_live`]), never whichever it has by the
    /// time this is read.
    /// `open`: the turns the hub had open there as it was welcomed
    /// ([`Transcripts::may_be_open_on`]), before any frame of `conn` was read:
    /// what it says is live says nothing of one begun since.
    NodeUp { node: NodeId, conn: u64, live: Option<Vec<ThreadId>>, open: HashMap<ThreadId, u64>, speaks: Speaks, await_word_conn: Option<u64> },
    NodeDown { node: NodeId, at: Millis },
    /// A thread's draining slot on `node` is done, lost, or kept as the
    /// foreground after a handoff it refused (NH-3).
    SlotDrained { node: NodeId, frame: wire::SlotDrained },
    /// What `node` made of the files a frame let it make a smaller copy of.
    PreviewsMade { node: NodeId, frame: wire::PreviewsMade },
    /// The slots `node` says it still has draining, after its welcome
    /// (NH-3, Review 1 P2-5a).
    DrainingSlots { node: NodeId, frame: wire::DrainingSlots },
    /// A draining lease of `thread` may have lapsed (Review 1 P2-4).
    LeasesLapse { thread: ThreadId },
    /// What slots of `node`'s threads drained when it went for good is said
    /// lost now, past the slots it said it still has (NH-3, Review 2 P2-8b).
    LostDrainsDue { node: NodeId },
    /// This hub is about to stop `node` itself (its own machine's node, the
    /// hub stopping): nothing more is handed to it until it is back, or
    /// for [`CLOSING_TTL`] at most (Track C). Said before the stop goes
    /// out, so read before any turn the stop cuts ends.
    NodeStopping { node: NodeId },
    /// A node held as closing since `since` ([`Msg::NodeStopping`]) has
    /// been held as long as it may be: let go, and its threads looked at.
    ClosingDue { node: NodeId, since: tokio::time::Instant },
    /// A node has been away since `since` for as long as it may be.
    AwayCheck { node: NodeId, since: Millis },
    /// A node that came back on connection `connection` has had time to
    /// say again what its threads hold: what it said nothing of is let go.
    WordDue { node: NodeId, connection: u64 },
    /// A turn has waited since `since` for a node to run it.
    NoNodeCheck { thread: ThreadId, since: Millis },
    /// A turn that found no room was moved in the record since it was
    /// prepared: it is placed again, as the record has it now.
    PlaceAgain { thread: ThreadId },
    /// A turn that could not be made ready, however often it was looked at,
    /// has rested: it is looked at afresh ([`Runner::look_again`]).
    LookAgain { thread: ThreadId },
    Applied { node: NodeId, applied: wire::Applied },
    /// A thread's state, as its node said it on its connection `conn`, where
    /// that is known.
    State { node: NodeId, conn: Option<u64>, frame: StateFrame },
    Quiet { node: NodeId, frame: QuietFrame },
    /// The stuck-or-slow check's verdict: stuck, with why; or `None`, slow
    /// or not decided, and nothing is handed on.
    QuietDecided { thread: ThreadId, turn: u64, stuck: Option<String>, decided: bool },
    /// Whether a harness's ask for leave needs the owner, as the decision
    /// model judged it from the project's Rules page or Memory: the
    /// probability it does and who judged, or none where none could judge.
    ActionJudged { thread: ThreadId, ask: AskId, detail: AskDetail, judged: Option<(f64, String)> },
    /// A node, or a cloud sandbox's link (`of_link`, as the connection it was
    /// asked on was: that link may be gone by the time this is taken), asks to
    /// start a helper.
    Helper { node: NodeId, of_link: bool, frame: HelperFrame },
    /// A node asks whether a thread may still ask for runs from it.
    AskerCheck { node: NodeId, frame: wire::AskerCheck },
    /// A node no longer waits to hear whether a helper may start.
    HelperWithdrawn { node: NodeId, frame: wire::HelperWithdrawn },
    /// Durable messages of the hub's own a node held for a thread, its
    /// frames answered already, handed back with no turn to take them
    /// ([`wire::HeldFrame::returned`]), at most
    /// [`returned::MOST_RETURNED_PER_FRAME`] of them. `host`: the node holds
    /// the thread, or ran its last turn ([`Runner::on_held_returned`]
    /// takes from any other only what the hub sent it).
    HeldReturned { node: NodeId, thread: ThreadId, messages: Vec<wire::ReturnedMessage>, host: bool },
    /// A piece of a thread is missing and the node no longer sends it.
    Gap { node: NodeId, thread: ThreadId, at: u64 },
    /// Something asked of a running turn from the command socket.
    /// An order has waited for its node as long as it may.
    /// Answers once everything before it has been dealt with.
    Settle(oneshot::Sender<()>),
    /// For tests alone ([`crate::Hub::pause_runner`]): says it is reached
    /// (`entered`), then takes nothing more until `release` is sent or
    /// dropped, so what arrives meanwhile waits in order behind it.
    #[doc(hidden)]
    Pause { entered: oneshot::Sender<()>, release: oneshot::Receiver<()> },
    /// Time to bring the rows of running turns up to date.
    Progress,
    /// What came back for a peer question, taken by an `op_wait` that was
    /// dropped before it answered it: steered into the asking turn as it
    /// would have been ([`crate::peer_waits::PeerWaits::set_fallback`]).
    PeerFallback(crate::peer_waits::PeerFallback),
    /// What a thread was told has gathered long enough: its turn may start,
    /// if `message` still heads its queue's gathering.
    Gathered { thread: ThreadId, message: String },
    /// A turn held after a limit is due to be run again.
    Retry { thread: ThreadId, seq: u64 },
    /// A held turn waiting on its model's limit looks again, the model's
    /// state having changed: its own wait is still on its way.
    Wake { thread: ThreadId, seq: u64 },
    /// How a folder of past sessions stands on a node, said on its
    /// connection `conn`. It waits behind the sessions said before it, so it
    /// may come once that connection has ended: it is then passed over.
    SourceState { node: NodeId, conn: u64, frame: wire::SourceStateFrame },
    /// Sessions of a folder came in whole, or changed: how many the hub
    /// holds whole goes into the record's row of it.
    SourceIngested { node: NodeId, source: String },
    /// Time to bring those folders' rows up to date.
    IngestedDue,
    /// The grant broker answered a lease asked for a node's Antigravity
    /// turns, off the runner's loop.
    Leased { node: NodeId, request: crate::grant_broker::LeaseRequest, result: Result<crate::grant_broker::Lease, crate::grant_broker::LeaseError> },
    /// Time to ask again for a lease a thread's turn waits on.
    LeaseRetry { thread: ThreadId, message: String },
    /// Time to read again what a thread's turn starts from, which the
    /// record could not answer ([`Runner::hold_signin`]).
    SigninRetry { thread: ThreadId, message: String },
    /// Time to ask the record again for a thread's turn, which it could
    /// not read for ([`Runner::hold_want`]): `message`, the head of the
    /// queue it was asked for, where it was read; `generation`, the wait it
    /// ends ([`WantHold::generation`]).
    WantRetry { thread: ThreadId, message: Option<String>, generation: u64 },
    /// A handoff's distilled brief was written (or could not be): its
    /// turn, held for it, goes on ([`crate::handoff::BriefState`]).
    HandoffBrief { thread: ThreadId, key: crate::transcripts::ProjectionKey, brief: Option<String> },
    /// A turn whose message its node took at `since` is looked at again:
    /// one that never began is ended.
    GhostCheck { thread: ThreadId, since: Millis },
    /// The threads the record holds running are looked over for one its
    /// node, connected, shows no turn of (`stale_running`).
    StaleSweep,
    /// Nodes may dial in now: the hub is ready, its node socket listening
    /// and its machine's node started. A node or sandbox link gone across a
    /// restart is set away from here ([`Runner::away_at_start`]), so its
    /// whole away wait is one it could have come back in.
    NodesListening,
    /// A stop of `turn` was carried out by its node: if no turn is open
    /// there and none began since `started_seq`, the turn is ended.
    StopCheck { thread: ThreadId, turn: String, started_seq: u64 },
    /// A turn of its node's the hub refused, begun at `started`, showed over
    /// (its end taken at `seq`, or its node at rest with no end) while
    /// pieces its node gave were missing: looked at again, and the queue
    /// weighed for the thread once none is ([`Runner::refused_begun`]).
    /// `token`: which look it is, the only one that refusal waits for.
    RefusedTurnCheck { thread: ThreadId, started: u64, seq: Option<u64>, token: u64 },
    /// A rewind let go of the thread ([`crate::rewinds::RewindHold`]): a
    /// turn that waited for it is asked for again.
    RewindEnded { thread: ThreadId, applied: bool },
    /// A thread's deferred word that its background work is done waited
    /// out its grace ([`HOLD_CLEAR_GRACE`]) as its node went to rest: told
    /// now unless `token` is no longer the grace armed for it.
    HoldsWorkClearDue { thread: ThreadId, token: u64 },
    /// A turn run again after a passing provider fault has waited its
    /// spread wait (or a crash's backoff, a reboot's stagger): it is handed
    /// to its node now (B69), unless `epoch` (a run again after a passing
    /// fault's, bound to its end and claims) no longer holds; one with no
    /// epoch is stale while one is kept ([`Runner::on_resume_due`]).
    ResumeDue { thread: ThreadId, epoch: Option<crate::limit_watch::ResumeEpoch> },
    /// A pickup parked for want of its sandbox is tried again, after
    /// `wakes` tries ([`Runner::wake_parked`], HC-R2 FU R2).
    ParkedWake { thread: ThreadId, wakes: u8 },
    /// The thread's cloud sandbox is made, woken or reached again: its turn
    /// is sent there.
    SandboxReady { thread: ThreadId },
    /// How the thread's cloud sandbox is being made ready changed on the
    /// way (its `pill-node` is being updated, say): told of a turn that
    /// waits for it alone ([`Runner::on_sandbox_status`]).
    SandboxStatus { thread: ThreadId, status: pill_proto::SandboxReadying },
    /// The thread's cloud sandbox could not be made ready by `wake`
    /// ([`crate::sandbox_links::SandboxLinks::wake`]): the turn that waits
    /// for that one fails with why, its message still queued.
    SandboxFailed { thread: ThreadId, wake: u64, why: String },
    /// The workspace's limits let no more cloud sandboxes be awake, and the
    /// thread's needs to be: the turn that waits for `wake` waits in the
    /// queue for `provider`'s room (None: any's), in line under each of
    /// `limits`, those found full.
    SandboxFull { thread: ThreadId, wake: u64, provider: Option<pill_proto::SandboxProviderId>, limits: Vec<Option<pill_proto::SandboxProviderId>>, why: String },
    /// The thread's cloud sandbox is destroyed with a turn open in it (a
    /// member killed it, or removed its provider): the turn ends, failed.
    /// Only `turn`, the one running when it went: never a newer one.
    SandboxGone { thread: ThreadId, turn: Option<pill_proto::TurnId>, link: NodeId, why: String },
    /// The cloud sandbox link the thread ran over is let go for good, a turn
    /// open there or none. The thread is mostly on it no longer, so no away
    /// wait of the link's finds it ([`Runner::on_away`]), and where one would
    /// there is nothing to wait for: what its calls made between turns took
    /// is given back now ([`crate::ops::HubOps::node_gone`]).
    LinkGone { thread: ThreadId },
    /// A harness's usage-limit watch looks again ([`crate::limit_watch`]):
    /// on its cadence (`periodic`, which arms the next look), or at once
    /// after a change in the record (`back`: an account or model said to
    /// serve again).
    LimitWatch { harness: String, generation: u64, periodic: bool, back: bool },
    /// The grant broker answered the lease a harness's watch asked for, to
    /// see whether the harness has capacity again.
    LimitProbe { harness: String, generation: u64, node: NodeId, model: Option<String>, request: crate::grant_broker::LeaseRequest, result: Result<crate::grant_broker::Lease, crate::grant_broker::LeaseError> },
    /// A thread stopped at a limit is resumed now, its harness having
    /// capacity again: from the end and claims of `epoch`, checked again.
    LimitResume { thread: ThreadId, epoch: crate::limit_watch::ResumeEpoch },
    /// The delegation watch is due ([`delegation`]): its sweep of orphaned
    /// claims, or a wait that may have timed out.
    Delegation(delegation::Due),
    /// A burst of changes stale work reacts to, read, ranked and checked
    /// against their walls off the loop by the runner's one stale-work
    /// task ([`Runner::enqueue_stale_work`]): planned and carried out here
    /// ([`Runner::apply_stale_work`]).
    StaleWorkPrepared(Box<PreparedStaleWork>),
    /// The runner's watch asks whether its loop still takes messages
    /// ([`health::RunnerWatch`]): taken up, the canary `seq` is said seen.
    Canary(u64),
    /// The next slice of the reconcile under way ([`Runner::request_reconcile`]),
    /// if it is still `generation`'s: queued behind what waits, so the
    /// loop takes its other messages between slices.
    ReconcileStep { generation: u64 },
    /// The next slice of the stale sweep under way ([`Runner::start_stale_sweep`]),
    /// if it is still `generation`'s.
    StaleSweepStep { generation: u64 },
    /// Some of `node`'s idle threads were read, off the loop, for handoff
    /// entries an earlier run of the hub left running
    /// ([`Runner::sweep_idle_orphan_handoffs`]), by the sweep `generation`
    /// of its connection `conn`. `last`: that sweep has read them all.
    OrphanHandoffsSwept { node: NodeId, conn: u64, generation: u64, looked: Vec<crate::transcripts::HandoffLooked>, last: bool },
    /// The wait before that sweep looks again at some of them is over
    /// ([`Runner::look_again_for_orphans`]).
    OrphanSweepDue { node: NodeId, conn: u64, generation: u64 },
    /// For tests alone: a reconcile asked as a batch of events (`node`
    /// none) or a node back on `conn` asks it.
    #[cfg(test)]
    #[doc(hidden)]
    Reconcile { node: Option<NodeId>, conn: Option<u64> },
    /// For tests alone: what the loop has under way a slice at a time.
    #[cfg(test)]
    #[doc(hidden)]
    ChunkedProbe(oneshot::Sender<ChunkedProbe>),
    /// For tests alone: the stale sweep's second part for one thread, as
    /// its snapshot read it (`row`, which may have moved since), answered
    /// with the head the sweep counts as asked for after (`swept_idle`).
    #[cfg(test)]
    #[doc(hidden)]
    SweepIdle { row: Box<Thread>, answer: oneshot::Sender<Option<String>> },
    /// For tests alone: `thread` looked at for handoffs left running, as at
    /// its turn's end, or as a turn of it is `handing` to its node.
    #[cfg(test)]
    #[doc(hidden)]
    SweepOrphans { thread: ThreadId, handing: Option<NodeId>, answer: oneshot::Sender<()> },
    /// For tests alone: a turn of `thread` is about to be handed in
    /// `harness` ([`Runner::put_back_before_dispatch`]): whether it is held.
    #[cfg(test)]
    #[doc(hidden)]
    PutBackBeforeDispatch { thread: ThreadId, harness: String, answer: oneshot::Sender<bool> },
    /// For tests alone: how many turns were prepared off the loop so far,
    /// and which are now.
    #[cfg(test)]
    #[doc(hidden)]
    PrepProbe(oneshot::Sender<(u64, Vec<ThreadId>)>),
    /// For tests alone: the turn `thread`'s node was last noted to have
    /// begun, and the piece that began it ([`Runner::started_turn`]).
    #[cfg(test)]
    #[doc(hidden)]
    StartedProbe { thread: ThreadId, answer: oneshot::Sender<Option<(pill_proto::TurnId, u64)>> },
    /// For tests alone: how many times `thread`'s turn was held rather than
    /// started ([`Runner::hold_start`]), 0 when it is not held.
    #[cfg(test)]
    #[doc(hidden)]
    HeldProbe { thread: ThreadId, answer: oneshot::Sender<u32> },
    /// For tests alone: `threads` wait on a lease asked for `node`, as
    /// [`Runner::ask_lease`] keeps them, for a [`Msg::Leased`] to answer.
    #[cfg(test)]
    #[doc(hidden)]
    LeaseWaits { node: NodeId, threads: Vec<(ThreadId, String)> },
}

impl Msg {
    /// The stage handling this message is held as ([`health::RunnerHealth::enter`]):
    /// a fixed name per kind of message, never anything it carries.
    pub(crate) fn stage(&self) -> &'static str {
        match self {
            Msg::Events(_) => "msg:events",
            Msg::Reseated { .. } => "msg:reseated",
            Msg::Mark { .. } => "msg:mark",
            Msg::FirstOutput { .. } => "msg:first_output",
            Msg::NamingDue { .. } => "msg:naming_due",
            Msg::Compacted { .. } => "msg:compacted",
            Msg::CompactDue { .. } => "msg:compact_due",
            Msg::PreExpiryCompactDue { .. } => "msg:pre_expiry_compact_due",
            Msg::PreExpiryCompactSweep => "msg:pre_expiry_compact_sweep",
            Msg::StandaloneCompactDue { .. } => "msg:standalone_compact_due",
            Msg::CacheTtlObserved { .. } => "msg:cache_ttl_observed",
            Msg::StandaloneLostDue { .. } => "msg:standalone_lost_due",
            Msg::CutEnded { .. } => "msg:cut_ended",
            Msg::Asked { .. } => "msg:asked",
            Msg::NodeUp { .. } => "msg:node_up",
            Msg::NodeDown { .. } => "msg:node_down",
            Msg::SlotDrained { .. } => "msg:slot_drained",
            Msg::PreviewsMade { .. } => "msg:previews_made",
            Msg::DrainingSlots { .. } => "msg:draining_slots",
            Msg::LeasesLapse { .. } => "msg:leases_lapse",
            Msg::LostDrainsDue { .. } => "msg:lost_drains_due",
            Msg::NodeStopping { .. } => "msg:node_stopping",
            Msg::ClosingDue { .. } => "msg:closing_due",
            Msg::AwayCheck { .. } => "msg:away_check",
            Msg::WordDue { .. } => "msg:word_due",
            Msg::NoNodeCheck { .. } => "msg:no_node_check",
            Msg::PlaceAgain { .. } => "msg:place_again",
            Msg::LookAgain { .. } => "msg:look_again",
            Msg::Applied { .. } => "msg:applied",
            Msg::State { .. } => "msg:state",
            Msg::Quiet { .. } => "msg:quiet",
            Msg::QuietDecided { .. } => "msg:quiet_decided",
            Msg::ActionJudged { .. } => "msg:action_judged",
            Msg::Helper { .. } => "msg:helper",
            Msg::AskerCheck { .. } => "msg:asker_check",
            Msg::HelperWithdrawn { .. } => "msg:helper_withdrawn",
            Msg::HeldReturned { .. } => "msg:held_returned",
            Msg::Gap { .. } => "msg:gap",
            Msg::Settle(_) => "msg:settle",
            Msg::Pause { .. } => "msg:pause",
            Msg::Progress => "msg:progress",
            Msg::PeerFallback(_) => "msg:peer_fallback",
            Msg::Gathered { .. } => "msg:gathered",
            Msg::Retry { .. } => "msg:retry",
            Msg::Wake { .. } => "msg:wake",
            Msg::SourceState { .. } => "msg:source_state",
            Msg::SourceIngested { .. } => "msg:source_ingested",
            Msg::IngestedDue => "msg:ingested_due",
            Msg::Leased { .. } => "msg:leased",
            Msg::LeaseRetry { .. } => "msg:lease_retry",
            Msg::SigninRetry { .. } => "msg:signin_retry",
            Msg::WantRetry { .. } => "msg:want_retry",
            Msg::HandoffBrief { .. } => "msg:handoff_brief",
            Msg::GhostCheck { .. } => "msg:ghost_check",
            Msg::StaleSweep => "msg:stale_sweep",
            Msg::NodesListening => "msg:nodes_listening",
            Msg::StopCheck { .. } => "msg:stop_check",
            Msg::RefusedTurnCheck { .. } => "msg:refused_turn_check",
            Msg::RewindEnded { .. } => "msg:rewind_ended",
            Msg::HoldsWorkClearDue { .. } => "msg:holds_work_clear_due",
            Msg::ResumeDue { .. } => "msg:resume_due",
            Msg::ParkedWake { .. } => "msg:parked_wake",
            Msg::SandboxReady { .. } => "msg:sandbox_ready",
            Msg::SandboxStatus { .. } => "msg:sandbox_status",
            Msg::SandboxFailed { .. } => "msg:sandbox_failed",
            Msg::SandboxFull { .. } => "msg:sandbox_full",
            Msg::SandboxGone { .. } => "msg:sandbox_gone",
            Msg::LinkGone { .. } => "msg:link_gone",
            Msg::LimitWatch { .. } => "msg:limit_watch",
            Msg::LimitProbe { .. } => "msg:limit_probe",
            Msg::LimitResume { .. } => "msg:limit_resume",
            Msg::Delegation(_) => "msg:delegation",
            Msg::StaleWorkPrepared(_) => "msg:stale_work_prepared",
            Msg::Canary(_) => "msg:canary",
            Msg::ReconcileStep { .. } => "msg:reconcile_step",
            Msg::StaleSweepStep { .. } => "msg:stale_sweep_step",
            Msg::OrphanHandoffsSwept { .. } => "msg:orphan_handoffs_swept",
            Msg::OrphanSweepDue { .. } => "msg:orphan_sweep_due",
            #[cfg(test)]
            Msg::Reconcile { .. } => "msg:reconcile",
            #[cfg(test)]
            Msg::ChunkedProbe(_) => "msg:chunked_probe",
            #[cfg(test)]
            Msg::SweepIdle { .. } => "msg:sweep_idle",
            #[cfg(test)]
            Msg::SweepOrphans { .. } => "msg:sweep_orphans",
            #[cfg(test)]
            Msg::PutBackBeforeDispatch { .. } => "msg:put_back_before_dispatch",
            #[cfg(test)]
            Msg::PrepProbe(_) => "msg:prep_probe",
            #[cfg(test)]
            Msg::StartedProbe { .. } => "msg:started_probe",
            #[cfg(test)]
            Msg::HeldProbe { .. } => "msg:held_probe",
            #[cfg(test)]
            Msg::LeaseWaits { .. } => "msg:lease_waits",
        }
    }

    /// What the log says beside the stage, for the messages a stall is
    /// likeliest in: a range of revisions, a node's or a thread's id.
    /// Never what a message says.
    pub(crate) fn stage_detail(&self) -> Option<String> {
        match self {
            Msg::Events(events) => {
                let low = events.iter().map(|event| event.rev).min()?;
                let high = events.iter().map(|event| event.rev).max()?;
                Some(format!("revs {low}..{high} n={}", events.len()))
            }
            Msg::NodeUp { node, .. } | Msg::NodeDown { node, .. } | Msg::Quiet { node, .. } | Msg::SlotDrained { node, .. } | Msg::PreviewsMade { node, .. } | Msg::AwayCheck { node, .. } | Msg::OrphanHandoffsSwept { node, .. } | Msg::OrphanSweepDue { node, .. } => Some(format!("node {node}")),
            Msg::ReconcileStep { generation } | Msg::StaleSweepStep { generation } => Some(format!("generation {generation}")),
            Msg::State { frame, .. } => Some(format!("thread {}", frame.thread)),
            Msg::Mark { thread, .. } | Msg::Asked { thread, .. } | Msg::Compacted { thread, .. } | Msg::GhostCheck { thread, .. } | Msg::StopCheck { thread, .. } | Msg::RefusedTurnCheck { thread, .. } | Msg::NoNodeCheck { thread, .. } | Msg::PlaceAgain { thread } | Msg::LookAgain { thread } => Some(format!("thread {thread}")),
            _ => None,
        }
    }
}

/// How often the rows of folders whose sessions came in are brought up to
/// date, at most.
const INGESTED_EVERY: Duration = Duration::from_secs(1);

/// How long a turn the record started may wait for the runner to take it
/// up, or the hub's seating of every thread run, before the hub says so.
const SLOW_DISPATCH_MS: Millis = 200;

/// How long the seating task waits to read again after a read that failed:
/// twice as long after each more in a row, up to [`RESEAT_AGAIN_MAX`]. What
/// a batch moves meanwhile is read for at once.
const RESEAT_AGAIN_FIRST: Duration = Duration::from_millis(100);
const RESEAT_AGAIN_MAX: Duration = Duration::from_secs(30);

/// What the seating task does ([`Runner::seat_moved`]): reads the seats of
/// what batches moved, all that waits in `woken` by one `read`, and hands
/// them to the runner's loop. Until a read succeeds what it was for is
/// kept, and read again with all that moved since: a seat left as it was
/// would hold its thread, or let it work, against what the record says.
/// Ends with the runner.
async fn seat_as_moved<Reading>(
    mut woken: mpsc::UnboundedReceiver<crate::reach::Moved>,
    runner: mpsc::UnboundedSender<Msg>,
    generation: impl Fn() -> u64,
    read: impl Fn(crate::reach::Moved) -> Reading,
) where
    Reading: std::future::Future<Output = Result<Vec<(Thread, crate::reach::SeatReach)>, crate::record::RecordError>>,
{
    while let Some(mut moved) = woken.recv().await {
        let mut again = RESEAT_AGAIN_FIRST;
        loop {
            while let Ok(more) = woken.try_recv() {
                moved = moved.with(more);
            }
            // Taken before each read: a seat the runner makes of a thread
            // after this read the record later, and stands.
            let generation = generation();
            let began = std::time::Instant::now();
            match read(moved.clone()).await {
                Ok(every) => {
                    let ms = began.elapsed().as_millis();
                    if ms >= SLOW_DISPATCH_MS as u128 {
                        eprintln!("pill-hub: slow reseat: threads={} run_ms={ms}", every.len());
                    }
                    if runner.send(Msg::Reseated { generation, every }).is_err() {
                        return;
                    }
                    break;
                }
                Err(err) => eprintln!("pill-hub: the seats a batch moved were not read, and are read again in {} ms at most: {err}", again.as_millis()),
            }
            tokio::select! {
                more = woken.recv() => match more {
                    Some(more) => moved = moved.with(more),
                    None => return,
                },
                () = tokio::time::sleep(again) => {}
            }
            again = (again * 2).min(RESEAT_AGAIN_MAX);
        }
    }
}

/// Whether a turn is a member's, for the late-dispatch line: what its
/// start says (`detail["member_origin"]`, from [`Thread::turn_by`]),
/// whoever's command let it in. Only an event that does not say (written by
/// an older hub) goes by its actor.
fn member_started(event: &Event) -> bool {
    event.kind == EventKind::TurnStarted && event.detail["member_origin"].as_bool().unwrap_or(matches!(event.actor, Actor::Member { .. }))
}

/// A line for a turn the runner took up late ([`SLOW_DISPATCH_MS`]): its
/// thread, whether it is a member's, and how late. Nothing it says.
fn slow_dispatch(thread: &ThreadId, event: &Event, now: Millis) -> Option<String> {
    let lag = now.saturating_sub(event.at);
    (lag >= SLOW_DISPATCH_MS).then(|| format!("pill-hub: slow dispatch: thread={thread} member_origin={} lag_ms={lag}", member_started(event)))
}

/// Whether `event` may change what a node is sent of its tools
/// ([`Runner::send_tools`]): a node's skills or MCP servers, which place is
/// the hub's machine, or, while `project_folders` are sent (to a Mac that
/// keeps them out of Spotlight), a project's: its own changed, or it was
/// archived. Never a machine only seen: that comes every few minutes from
/// each one connected, and moves nothing but when it was.
fn tools_may_change(event: &Event, project_folders: bool) -> bool {
    match event.kind {
        EventKind::NodeSeen => false,
        EventKind::NodeToolsSet | EventKind::HubLocalNodeSet => true,
        _ => matches!(event.row.kind, RowKind::Place | RowKind::Node) || (project_folders && event.row.kind == RowKind::Project),
    }
}

/// Whether `event` may say pill-router serves a held turn's model again:
/// a sync of it, a model of it set, pill-router or the routing set.
fn pill_router_may_serve_again(event: &Event) -> bool {
    matches!(event.kind, EventKind::PillRouterSynced | EventKind::PillRouterModelSet | EventKind::PillRouterSet | EventKind::WorkspaceRoutingSet)
}

/// Of the models held turns wait on (`gated`), those `events` have look
/// again ([`Runner::wake_gated`]): every one where the routing or
/// pill-router changed, or pill-router answers ok again (`recovered`);
/// else those pill-router serves again (`available_again`) or a model of
/// it turned on, by its id or an alias of it. One still not served is
/// gated again when it looks ([`Runner::retry_waits`]). A sync that found
/// nothing new wakes none: no loop of wakes and syncs.
fn pill_router_gated_models_to_wake(events: &[Event], gated: &[String], pill_router: Option<&pill_proto::api::PillRouter>) -> Vec<String> {
    if events.iter().any(|event| routing_changed(event) || pill_router_recovered(event)) {
        return gated.to_vec();
    }
    let named = |id: &str, model: &str| model == id || pill_router.and_then(|pr| pill_router_model(pr, model)).is_some_and(|m| m.id == id);
    let mut ids: Vec<&str> = Vec::new();
    for event in events {
        match event.kind {
            EventKind::PillRouterSynced => ids.extend(event.detail["available_again"].as_array().into_iter().flatten().filter_map(serde_json::Value::as_str)),
            EventKind::PillRouterModelSet if event.detail["enabled"] == true => ids.extend(event.detail["model"].as_str()),
            _ => {}
        }
    }
    gated.iter().filter(|model| ids.iter().any(|id| named(id, model))).cloned().collect()
}

/// When a node said how a folder of past sessions stands
/// ([`Runner::on_source_state`]): its index's version, the node's time, and
/// whether the reading was over by then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SourceMark {
    version: u64,
    at: Millis,
    /// Not `indexing`: of two words of one millisecond (a node from before
    /// told them apart by nothing else), the one that ends a reading is the
    /// later.
    settled: bool,
}

impl SourceMark {
    pub(crate) fn of(frame: &wire::SourceStateFrame) -> SourceMark {
        SourceMark { version: frame.version, at: frame.at, settled: frame.state != wire::SourceState::Indexing }
    }

    /// Whether this was said before `last`: neither its version nor its time
    /// is newer, and one of the three is older. A later word of a lower
    /// version (the index made anew) is no old one, and the very same word
    /// said again is not either. Version 0 is none known (the index could
    /// not be read): the time alone tells then.
    pub(crate) fn before(&self, last: &SourceMark) -> bool {
        if self.version == 0 || last.version == 0 {
            return (self.at, self.settled) < (last.at, last.settled);
        }
        self.version <= last.version && self.at <= last.at && (self.at, self.version, self.settled) < (last.at, last.version, last.settled)
    }

    /// The mark kept once this word is taken after `last`: at the highest
    /// version said, so one that says none (0) hides no newer one.
    pub(crate) fn taken_after(self, last: Option<&SourceMark>) -> SourceMark {
        SourceMark { version: last.map_or(self.version, |last| last.version.max(self.version)), ..self }
    }
}

pub(crate) struct Runner {
    /// Wakes the look at the workspace's pill-router
    /// ([`crate::pill_router::Syncer`]): a sync asked for.
    pub(crate) pill_router_sync: Arc<tokio::sync::Notify>,
    /// When the runner last woke that look ([`Runner::ask_pill_router`]),
    /// by its clock; in memory only. A held turn's retry asks again only
    /// once the watches' period has passed since the later of this and the
    /// last look kept ([`pill_router_nudge_due`]): while pill-router
    /// stays unreachable for the same cause no look is kept, so the look's
    /// own time alone would let every timed retry ask (Review 2 m1).
    pub(crate) last_pill_router_nudge_at: Option<Millis>,
    /// The files each turn's message named, granted to the node it was
    /// sent to (`crate::attachments::Granted`).
    pub staged_grants: crate::attachments::Granted,
    /// The hub's skills each thread's last turn was given, by the node or
    /// link it was sent to (`crate::hub_skills::SkillGrants`).
    pub(crate) skill_grants: Arc<crate::hub_skills::SkillGrants>,
    /// The hub's MCP servers: what each thread's last turn may use, noted
    /// by the node or link it was sent to (`crate::mcp_proxy::McpHub`).
    pub(crate) mcp_hub: Arc<crate::mcp_proxy::McpHub>,
    pub config: Arc<Config>,
    pub clock: Arc<dyn Clock>,
    pub record: Record,
    /// Whether this loop still moves: each message, start step and inner
    /// step held as a stage, canaries taken up, revisions taken in
    /// ([`health::RunnerHealth`]).
    pub(crate) health: Arc<health::RunnerHealth>,
    pub transcripts: Transcripts,
    pub outbox: Outbox,
    pub keys: Arc<Keys>,
    pub tokens: Arc<Tokens>,
    pub tx: mpsc::UnboundedSender<Msg>,
    /// Threads whose turn waits on an ask of their own.
    pub blocked: HashMap<AskId, Vec<ThreadId>>,
    /// What harnesses have asked that the record holds for a person,
    /// and the thread that asked. Each is withdrawn when its turn ends.
    pub asks: HashMap<AskId, ThreadId>,
    /// The answers a node has been sent, and on which of its connections.
    /// One is sent again only on another.
    pub told: HashMap<AskId, (ThreadId, u64)>,
    /// The message a thread's turn could not be started with. It is not
    /// tried again until something changes.
    pub refused: HashMap<ThreadId, String>,
    /// The new projects' setup discussions whose opening waits for something
    /// to run on ([`Runner::wake_setups_held`]), with that opening. Never
    /// among `refused`: no turn of theirs was tried.
    pub setups_held: HashMap<ThreadId, String>,
    /// Of `refused`, the messages refused for where their thread's target
    /// says it runs, in a way that lasts ([`crate::targets::Unplaced`]):
    /// held through a change of a model, an account, the routing or a
    /// node coming back, and let go only by a change of where it may run
    /// ([`limits::placement_lift`]). Honoured only while `refused` names
    /// the same message.
    pub placement_refused: HashMap<ThreadId, String>,
    /// Of `refused`, the messages parked for their thread's cloud sandbox
    /// with a wake of it armed ([`Runner::park_unstarted`],
    /// [`Runner::park_pickup`]), or waiting behind a turn cut in it that is
    /// woken for ([`Runner::on_away`], [`Runner::wake_sandboxes_at_start`]):
    /// woken for on their own backoff
    /// ([`Msg::ParkedWake`]), so held through a change of a model, an
    /// account or the routing, a hub's own line, and another node or
    /// sandbox link coming back; let go by their own link (or runner)
    /// coming back, a change of where they may run, someone's message or
    /// their wake (#48008). A machine's parked pickup, with no wake armed,
    /// is never one. Honoured only while `refused` names the same message.
    pub sandbox_parked: HashMap<ThreadId, String>,
    /// Of `refused`, the failed messages a fence left queued: their
    /// thread's claims all settled or were taken back since its turn
    /// stopped, so the work is another's or done
    /// ([`Runner::settle_fenced_head`]). Held through a node coming back, a
    /// change of a model, an account or the routing, and a hub's own line;
    /// let go by someone's message or an answer to its ask, a change to
    /// the thread itself, or a claim it is given again. Honoured only while
    /// `refused` names the same message.
    pub fenced_refused: HashMap<ThreadId, String>,
    /// Of `refused`, the messages refused as their thread's cloud sandbox
    /// could not be started ([`WaitWhy::start_failed`]), for a reason not
    /// known to pass ([`Runner::on_no_node`]; a key refused, a sandbox
    /// server that stops as it starts, a repository's clone too slow too
    /// often, say), with no wake of it armed. Never
    /// one that only waited for a machine or a provider's pool to connect,
    /// which that one coming up lets go. Held through a hub's own
    /// line and another node or sandbox link coming back, which would only
    /// start it to fail again, each time; let go by its own link (or
    /// runner) coming back, someone's message, or a change that may repair
    /// it: of the routing, an account or a model, of a provider or of where
    /// it may run. Honoured only while `refused` names the same message.
    pub sandbox_start_refused: HashMap<ThreadId, String>,
    /// Of `refused`, the messages refused for what their thread runs on
    /// ([`Runner::refuse_runs`]): no harness named for it, a model
    /// Antigravity cannot run (B129), or one Codex Security may not. Held
    /// through a node or a sandbox link coming back (each would only fail it
    /// again, without end), a hub's own line and a limit that ended; let go
    /// by someone's message, an edit of it, a change to the thread itself,
    /// or one of what it runs on: the routing, an account set up otherwise
    /// ([`account_config_changed`]), or its own role, model or harness
    /// ([`runs_on_lifts_refusal`]). pill-router answering again, serving a
    /// model again or having one turned on lets go only of one that may have
    /// been judged by it ([`RunsRefusalKind::PolicyOrRouter`]); routing one
    /// otherwise, of one no harness was named for too. Never a provider that
    /// gave no answer, which is held instead
    /// ([`Runner::hold_provider_answer`]). Honoured only while `refused`
    /// names the same message.
    pub runs_refused: HashMap<ThreadId, RunsRefused>,
    /// What a turn that was cut under its harness was told, read from its
    /// transcript, to be run again ahead of the thread's queue.
    pub again: HashMap<ThreadId, QueuedMessage>,
    /// Every steer and stop the record accepted that its node has not
    /// answered, per thread in order, each with the turn it was for and
    /// whether it went out: those not sent yet (the node was away) go
    /// first when the node is back, and those sent and unanswered go again
    /// (the node does a frame id once).
    pub kept: HashMap<ThreadId, Vec<crate::orders::KeptOrder>>,
    /// The same orders on disk: what a hub that restarts loads into `kept`
    /// (see [`crate::orders`]).
    pub orders: Arc<crate::orders::PendingOrders>,
    /// How far the record's steers were taken, kept on disk beside the
    /// orders: what a hub that starts again takes of what the one before
    /// never got to ([`Runner::steers_at_start`]).
    pub steer_cursor: SteerCursor,
    /// Steers sent to a node and not yet taken, by the frame's id: one the
    /// node could not take goes into the thread's next message, unless it
    /// was only for its turn.
    pub steers: HashMap<String, SentSteer>,
    /// Durable steers of the hub's own a node said it took, kept past that
    /// word, a bounded number of the latest: what a node may hand back when
    /// no turn takes one ([`returned::ReturnLedger`]).
    pub(crate) returnable: returned::ReturnLedger,
    /// Messages handed back that the hub would not take: from a node that
    /// neither holds the thread, last ran it, nor was sent them.
    pub(crate) returns_refused: u64,
    /// What the running turn of each thread was given to tag: its message's
    /// tags and its steers'. A turn taken up again (cut, or retried after a
    /// limit) is told them again, since the directive is never in history.
    pub turn_tags: HashMap<ThreadId, Vec<pill_proto::TurnMention>>,
    /// What each new thread's first turn holds back of its name until the
    /// turn is on its way ([`Runner::hold_naming`]), until that turn ends.
    pub(crate) naming: HashMap<ThreadId, HeldNaming>,
    /// The channel the running turn's message came in on (its `via`), kept
    /// as its tags are: a turn taken up again is told it again.
    pub turn_via: HashMap<ThreadId, String>,
    /// What the running turn's latest line message (its opening message or
    /// a live steer) told the agent a send with no `to` answers, kept as
    /// `turn_via` is: a later steer that moves the thread's `reply_on` to
    /// someone else says it no longer does ([`TurnReplyDefault`]).
    pub(crate) turn_default_reply: HashMap<ThreadId, TurnReplyDefault>,
    /// What the running turn's model takes beside text, as its start was
    /// worked out, and how files past what it copies reach it: a file
    /// steered into the turn is routed by them.
    pub turn_input: HashMap<ThreadId, (pill_proto::ModelInput, PathShare)>,
    /// Turns the record started that no node could take yet, and since when.
    pub waiting: HashMap<ThreadId, Millis>,
    /// Why such a turn waits, when its target says: its node is offline,
    /// its Isolated VM is off... Said if it fails for waiting too long.
    pub wait_why: HashMap<ThreadId, WaitWhy>,
    /// Those of `waiting` whose machine is away while the others they may
    /// run at are up but full: in the record's queue for their room
    /// (`hub.turn_stranded`), placed once it gives them some
    /// ([`limits::room_given`]), never failed for want of a node.
    pub waits_for_room: std::collections::HashSet<ThreadId>,
    /// Why its node could not make a thread, until it does: a turn sent
    /// right behind the making that fails for want of the thread fails with
    /// this instead ([`Runner::turn_failure`]).
    pub unmade: HashMap<ThreadId, String>,
    /// What the record was last told of a waiting turn's cloud sandbox
    /// being made, woken or updated (`hub.sandbox_status`), by thread and
    /// turn: told once for each, and told it is over once the turn reaches
    /// its sandbox or is placed at none (moved to a machine, say). A waiting
    /// turn with one is not placed again as where turns may run changes
    /// ([`Runner::waiters`]).
    pub sandbox_said: HashMap<ThreadId, (pill_proto::TurnId, pill_proto::SandboxReadying)>,
    /// What the record was last told of a running turn waiting for its
    /// harness's account lease (`hub.lease_wait`), by thread and turn: told
    /// each time it is asked again, and told it is over once it is leased.
    pub lease_wait_said: HashMap<ThreadId, (pill_proto::TurnId, pill_proto::LeaseWait)>,
    /// What a turn's thread is being opened with, until the node has it:
    /// the opening's digest, and the last piece the hub held of the thread
    /// when it was sent (a compaction after that piece forgets it).
    pub openings: HashMap<String, (String, u64)>,
    /// The nodes that are away, and since when.
    pub away: HashMap<NodeId, Millis>,
    /// Of a node in `away` whose threads could not all be read as its wait
    /// ended ([`Runner::on_away`]), until it is looked at again: the threads
    /// whose turn waited behind a compaction lost there. Dispatched already,
    /// and never that node's to end.
    pub away_behind: HashMap<NodeId, std::collections::BTreeSet<ThreadId>>,
    /// The nodes that speak computer use, as of the last `NodeUp` taken:
    /// what [`Runner::cua_pending`] kept is given to them from then on.
    pub computer_use: std::collections::HashSet<NodeId>,
    /// The member's stops, releases and restarts of computer use for a
    /// node that was away, given to it when it is back: never dropped.
    pub cua_pending: HashMap<NodeId, Vec<pill_proto::cua::CuaControl>>,
    /// The ends of harnesses threads left up on machines, until each machine
    /// says it carried its own out ([`Runner::host_end_answered`]): sent again
    /// as it is back, wherever the thread runs by then
    /// ([`Runner::settle_host_ends`]). Kept on disk too
    /// ([`crate::orders::PendingOrders::owe_host_end`]).
    pub host_ends_owed: crate::orders::HostEnds,
    /// The node and connection each steer kept in `kept` last went out on,
    /// by frame id: one sent on a connection that is not its node's
    /// present one (or before the hub started) may come back when it is
    /// sent again, so what was kept unsent behind it waits for it
    /// ([`Runner::kept_steers`]); one sent to a node the thread no longer
    /// runs on holds nothing back.
    pub sent_on: HashMap<String, (NodeId, u64)>,
    /// What each thread's harness session holds natively since it last
    /// started afresh or was compacted ([`inline::SessionInline`], MM-2
    /// P2-4), so a turn's files are judged against what its request carries
    /// with its history.
    pub inline_spent: HashMap<ThreadId, inline::SessionInline>,
    /// Handoffs sent with a turn and not yet settled, by thread: the
    /// transcript's `handoff` entry, open until the turn ends (done) or
    /// fails (failed) ([`crate::handoff::Pending`]).
    pub handoffs: HashMap<ThreadId, crate::handoff::Pending>,
    /// Threads whose last handoff try was refused before it ran (its sign-in,
    /// its node's checks): the next try does not say the harness it leaves
    /// failed its last turn.
    pub handoff_refused: std::collections::HashSet<ThreadId>,
    /// Threads whose transcript was swept for handoff entries left running
    /// by an earlier run of the hub ([`Runner::handoff_turn_ended`]). Not
    /// one a node's sweep found with none open before that node said, on the
    /// connection it was swept on, how far it wrote it
    /// ([`Runner::first_word_of`]).
    pub handoffs_swept: std::collections::HashSet<ThreadId>,
    /// Compaction turns handed and not yet ended, by thread
    /// ([`compaction`]): the thread's message waits behind each.
    pub compacting: Compactings,
    /// Compaction turns taken for dead and let go, by thread, until the
    /// message each held back is handed or the record's turn ends: they hold
    /// nothing, and only a mark of one that comes after all holds it again
    /// ([`Runner::adopt_compaction_for_mark`]).
    pub compacting_let_go: HashMap<ThreadId, Compacting>,
    /// What a thread asked to compact (`thread.compact`) is told to keep,
    /// until its next turn is compacted first.
    pub compact_asked: HashMap<ThreadId, String>,
    /// The record's turn each thread was last compacted in by the hub
    /// (tried, whether or not it compacted): never twice in one.
    pub compacted_in: HashMap<ThreadId, Option<pill_proto::TurnId>>,
    /// Pre-expiry idle compaction as the workspace sets it
    /// (`workspace.set_idle_compact`, [`idle_compaction`]): read as the hub
    /// starts, kept by its event.
    pub idle_compact: pill_proto::IdleCompact,
    /// The last turn's end (`last_turn.at`) each thread was sent a
    /// pre-expiry compaction after, however it then went (completed,
    /// refused, failed, past its deadline, its node lost, parked): never
    /// tried twice for one turn, but for one a passing fault failed
    /// ([`Runner::pre_expiry_again`]).
    pub pre_expiry_tried_at: HashMap<ThreadId, Millis>,
    /// The last turn's end each thread's pre-expiry compaction is run once
    /// more after, or was: never a third time for one turn.
    pub pre_expiry_again_at: HashMap<ThreadId, Millis>,
    /// The last turn's end each wiki review's discussion was asked to be
    /// compacted after ([`Runner::wiki_compact_after_turn`]): once a turn.
    pub wiki_compact_asked: HashMap<ThreadId, Millis>,
    /// The last turn's end each thread's pending pre-expiry look is for:
    /// one look a thread, the latest asked.
    pub pre_expiry_due: HashMap<ThreadId, Millis>,
    /// The last turn's end each thread's standalone compaction completed
    /// after (`Some(None)`: it had run none), recorded only on its
    /// `Completed` end: its next turn of the record's is never compacted at
    /// a cold boundary again for that idle spell. One refused, failed,
    /// stopped or lost is never recorded, so a role's cold compaction
    /// still runs.
    pub standalone_compacted: HashMap<ThreadId, Option<Millis>>,
    /// What each thread's requests were last seen writing its prompt cache
    /// for ([`Msg::CacheTtlObserved`]): kept in memory only.
    pub observed_cache_ttl: HashMap<ThreadId, idle_compaction::ObservedTtls>,
    /// What each thread's last turn was handed with, as far as its prompt
    /// cache goes: kept in memory only.
    pub cache_ran: HashMap<ThreadId, idle_compaction::CacheRun>,
    /// The member's `thread.compact` a standalone compaction carried
    /// ([`Compacting::carried_ask`]), by its message, while its node is away:
    /// held again with it ([`Runner::adopt_compaction`]).
    pub carried_away: HashMap<ThreadId, (String, String)>,
    /// Where each compaction lost with its node began ([`Runner::compaction_lost`]),
    /// until its end comes or a newer turn begins: the next end after it is
    /// that compaction's, whatever runs by then
    /// ([`Runner::lost_compaction_mark`]).
    pub lost_compactions: HashMap<ThreadId, u64>,
    /// The number of the next compaction turn the hub hands: part of its
    /// message's id, so no two are ever the same, sent at one revision of
    /// the record or across a restart (it goes on from the hub's start).
    pub next_compact_seq: u64,
    /// A handoff's distilled brief, by thread: being written off the
    /// runner's loop (its turn held until it is), or written (none: it
    /// could not be, and the handoff steps down to a recovery packet),
    /// by what it is kept under. Taken by the handoff it was for.
    pub handoff_briefs: HashMap<ThreadId, crate::handoff::BriefState>,
    /// The floor a handoff's target set by refusing one as too long, by
    /// thread: kept for every try to that target until a turn there
    /// completes, or the thread is retargeted ([`crate::handoff::Overflow`]).
    pub handoff_overflow: HashMap<ThreadId, crate::handoff::Overflow>,
    /// The message whose handoff was run once more after its target
    /// refused it as too long, by thread: never run once more again.
    /// Forgotten once a turn completes or is stopped, or that message is
    /// cancelled.
    pub handoff_retried: HashMap<ThreadId, String>,
    /// The nodes that said, as of the last `NodeUp` taken, they keep slots
    /// draining (`draining_slots`, NH-3): what a node's own word of its
    /// threads is read by, in the order it came. What a turn sent to one may
    /// hold is its connection's to say ([`Outbox::link`]). Their turns run on slot leases, a handoff
    /// there may leave its slot draining, and a slot it left may be resumed
    /// natively ([`pill_proto::wire::HandoffPayload::delta`]).
    pub draining_nodes: std::collections::HashSet<NodeId>,
    /// Where each thread's slots were left by a handoff, by slot (NH-3):
    /// what a native resume of one is weighed against. In memory alone.
    pub left_slots: HashMap<ThreadId, HashMap<String, crate::handoff::LeftSlot>>,
    /// A thread's slot whose native resume its harness refused on a first
    /// turn (NH-3): never offered again; the whole conversation instead.
    pub resume_refused: std::collections::HashSet<(ThreadId, String)>,
    /// What a slot of each thread still drained where it ran before it was
    /// placed somewhere new or its node went for good (NH-3, Review 2
    /// P2-8b): its leases revoked already, said lost in its transcript once
    /// its node can hear it (after the thread is made there, or once its
    /// node is back). Forgotten with the thread.
    pub pending_lost_drains: HashMap<ThreadId, Vec<LostDrain>>,
    /// The threads whose message the node refused for the drain cap
    /// ([`pill_proto::wire::DRAIN_CAP_REFUSED`], Review 2 P2-9): tried again
    /// once one of their slots is done draining, and only then. Forgotten
    /// as a turn of theirs is sent, stopped, archived or removed.
    pub drain_cap_refused: std::collections::HashSet<ThreadId>,
    /// The threads whose turn their node began by itself the record kept
    /// out, with the piece that turn began at (#48821 M1): the hub's own
    /// word of it, never the token's latch (which a node's word that it is
    /// at rest lets go of off the wire, before the runner reads the end).
    /// Once that turn is over on its node, the queue is weighed again for
    /// the thread ([`Runner::reweigh_after_refusal`]), and it is forgotten;
    /// forgotten too as the record lets a turn of it in, and as the thread
    /// is parked, archived or removed.
    pub refused_begun: HashMap<ThreadId, lifecycle::RefusedBegun>,
    /// Where each thread's turn was last handed, by its message: noted as
    /// where it last ran ([`crate::transcripts::Meta::LastHost`]) once its
    /// node takes it, never before, so a turn refused where it moved is
    /// carried there again on the next try (Thread Mobility).
    pub host_sent: HashMap<ThreadId, (String, crate::transcripts::Host)>,
    /// The threads whose turn the record refused in a cloud sandbox as they
    /// were set to run elsewhere ([`pill_record::MOVED_OFF_SANDBOX`]), and the
    /// message it was to take: placed again by itself, once for that message
    /// ([`Runner::place_moved_off`]). Forgotten as a turn of theirs is
    /// placed, and as the thread is parked, archived or removed.
    pub moved_off_retried: HashMap<ThreadId, String>,
    /// The messages whose turn was refused because its node had lost the
    /// thread, and was made there again ([`Runner::remake_lost_thread`]):
    /// once each, never again for the same message.
    pub remade: std::collections::HashSet<(ThreadId, String)>,
    /// The messages of the hub's own, by thread and by id, that hold the
    /// words of someone other than the hub (a member's late steer, a
    /// routine's, a thread's) folded into them: a carry-on (`again`), or
    /// one the record queued for it. Each says what its summary is instead
    /// of only what the hub said ([`RESUMED_WITH_QUEUED`],
    /// [`QUEUED_MIXED`]). Kept for an id until it is taken (its turn
    /// accepted, or ended) or put back under another; a hub restarted
    /// since sums the words up as they read.
    pub again_steered: SteeredIds,
    /// The turns handed to a node that have not ended, by thread.
    pub busy: HashMap<ThreadId, NodeId>,
    /// Turns whose end the record was told of before their marks reached
    /// this task, by the piece that marks the end. A start mark that comes
    /// after is of a turn that is over.
    pub settled: HashMap<ThreadId, u64>,
    /// Runs a node asked for that wait in the queue for room, by the thread
    /// that is to run, until the node withdraws them. The node is given
    /// leave if the record starts one first.
    pub held: HashMap<ThreadId, HelperAsk>,
    /// What every node is sent for each harness.
    pub settings: NodeSettings,
    /// The gateway for model requests, where the hub keeps one.
    pub gateway: Option<Arc<crate::gateway::Kept>>,
    /// Wakes the task that seats again, off the loop, the threads told
    /// ([`Runner::seat_moved`]), started with the first batch that needs
    /// it; it ends with the runner.
    pub seater: Option<mpsc::UnboundedSender<crate::reach::Moved>>,
    /// The runner's stale work off its loop ([`Runner::enqueue_stale_work`]):
    /// its one task, started with the first batch that has any and ending
    /// with the runner, and the batches out to it ([`StaleFlight`]).
    pub stale: StaleFlight,
    /// The grants of harnesses' own accounts out on nodes.
    pub grants: Arc<crate::grants::Grants>,
    /// The hub's commands, as the tools a thread is offered.
    pub tools: Arc<crate::tools::Tools>,
    /// The message each thread's node was last sent, on which of its
    /// connections, and for which of the record's turns. It is sent again
    /// only on another connection; the end of an earlier turn, read after
    /// it was sent, takes nothing of it.
    pub handed: HashMap<ThreadId, (NodeId, u64, String, Option<String>)>,
    /// What each node said is live as it was welcomed, on which of its
    /// connections (Track C, HC-R2 C6): a thread its node came back without,
    /// handed nothing on that connection since, never begins what it was
    /// handed before ([`Runner::back_without`]). None kept for a node that
    /// says nothing of what is live.
    pub back_live: HashMap<NodeId, (u64, std::collections::HashSet<ThreadId>)>,
    /// The connection of each node whose `NodeUp` was last taken: while its
    /// present one is another, that one's is still to come, and settles
    /// what the one before held.
    pub up_on: HashMap<NodeId, u64>,
    /// Nodes this hub process is stopping itself ([`Msg::NodeStopping`]),
    /// and since when: nothing is handed to one ([`Runner::dispatch`]), so
    /// a carry-on is never kept as handed to a node closing under it. Each
    /// is let go as it is welcomed again, as it goes away, or after
    /// [`CLOSING_TTL`], whichever is first: never held longer. The flag is
    /// whether a withheld hand-over was said in the log yet (once each).
    pub closing_nodes: HashMap<NodeId, (tokio::time::Instant, bool)>,
    /// Of each node back on a connection, its threads with a call made
    /// between turns that it may have lost ([`crate::ops::HubOps::resting`]),
    /// until it says there that one runs a turn or holds work, or its time
    /// to say so is over ([`Runner::on_word_due`]).
    pub resting_unsaid: HashMap<NodeId, (u64, std::collections::HashSet<ThreadId>)>,
    /// The cross-project pulse each of the owner's own threads outside
    /// projects was last handed, and when ([`cross_pulse_due`]). In memory
    /// only: a hub started again tells each one again on its next turn.
    pub cross_pulse_sent: HashMap<ThreadId, CrossPulseSent>,
    /// The project pulse or delta each Discussion was last handed, when,
    /// and the revision it was read at ([`project_pulse_for_turn`]). In
    /// memory only: a hub started again tells each one its full pulse
    /// again on its next turn.
    pub project_pulse_sent: HashMap<ThreadId, ProjectPulseSent>,
    /// The project pulse or delta each turn's message was handed, noted in
    /// [`Runner::project_pulse_sent`] only once its node takes the turn
    /// (as [`Runner::openings`]); by message id.
    pub project_pulses_pending: HashMap<String, ProjectPulseSent>,
    /// What each thread had noted before the turn its node took last, and
    /// that turn's message: put back when that message is put back
    /// unanswered (its harness wrote nothing), so it is told again.
    pub project_pulse_before: HashMap<ThreadId, (String, Option<ProjectPulseSent>)>,
    /// What each running turn's row was last brought up to.
    pub progressed: HashMap<ThreadId, Progressed>,
    /// The threads whose harness held background work as the record was last
    /// told (`hub.thread_holds_work`), each with whether that work drains
    /// (NH-3): told again only when either changes. A thread not here is
    /// told on its node's next state, whatever it says.
    pub holds_work: HashMap<ThreadId, bool>,
    /// Threads whose node said their background work is done while a turn
    /// that work woke may still be on its way here: as it runs, holding
    /// none, or at rest while its last turn's end is probed or its pieces
    /// are behind (`!holds_all`: fewer here than it said it wrote; or
    /// `unwritten`: taken, not yet written), or while a turn the hub refused
    /// there is not known over ([`Runner::refused_begun`]: told of the work
    /// done, the record weighs the queue, and would let the thread in beside
    /// that turn). The record is told only once
    /// a turn starts there (its node's start mark, [`TurnMark::Started`],
    /// or the record's own [`EventKind::TurnStarted`], whichever the runner
    /// handles first), or a short grace after the node says it is at rest
    /// ([`ClearDefer::Grace`]). Told at once, the record would read the
    /// thread as settled between its turns and report the last one to a
    /// parent waiting on it, dropping the answer of the turn the work woke.
    pub holds_work_clear_deferred: HashMap<ThreadId, ClearDefer>,
    /// The last token a [`ClearDefer::Grace`] was armed with: each grace
    /// its own, so a stale [`Msg::HoldsWorkClearDue`] tells nothing.
    pub holds_work_clear_seq: u64,
    /// The nodes that say, as of the last `NodeUp` taken, whether a thread
    /// holds background work of any kind (the `holds_background` wire
    /// feature): what a node's states are read by, in the order they came,
    /// one read after its connection ended too. One that does not is taken to hold
    /// it for every thread with a process there.
    pub holds_background_nodes: std::collections::HashSet<NodeId>,
    /// The last word taken of each folder of past sessions, by its node and
    /// path, on the node's present connection: an older one that comes after
    /// it changes nothing ([`SourceMark::before`]).
    pub source_marks: HashMap<(NodeId, String), SourceMark>,
    /// Threads whose next message is what the record told them, gathering
    /// more for a moment before a turn is asked for: the head message it
    /// gathers behind, and true once gathered.
    pub gathering: HashMap<ThreadId, (String, bool)>,
    /// Threads put to rest with messages still queued on purpose (taken out
    /// of the queue, brought back from the archive): the stale sweep never
    /// asks for their turn ([`Runner::sweep_idle_thread`]). Until something
    /// new is queued for them, or a turn of theirs starts. True for one
    /// whose turn, let in already, was taken out as it waited for room at
    /// another machine: that turn ends with its wait, and asks for no other
    /// ([`Runner::after_turn`]). False for any other, such as a running
    /// turn's wait for a resource, which goes on without it. A hub that
    /// starts again reads the cancelled waits back from the record
    /// ([`Runner::rebuild_rests`], and [`Runner::rebuild_limit_watch`] for
    /// one that left nothing queued).
    pub sweep_rested: HashMap<ThreadId, bool>,
    /// The head message the stale sweep last asked a turn for, by thread:
    /// each head is asked for once, so one that cannot be let in (waiting
    /// for a resource, say) is not asked again every sweep.
    pub swept_idle: HashMap<ThreadId, String>,
    /// The newest revision whose events this runner has taken in. A row
    /// written after it holds a change the runner has not heard of yet (a
    /// `queue.cancel`, a restore, a stop committed while the runner is
    /// behind): the stale sweep leaves it to its own events.
    pub seen_rev: pill_proto::Revision,
    /// The past sessions nodes have found.
    pub past: Arc<crate::past::Past>,
    /// Folders whose sessions came in since their row was last brought up
    /// to date, and whether that is due already: brought up to date at most
    /// once a second.
    pub ingest_due: (std::collections::BTreeSet<(NodeId, String)>, bool),
    /// What asks the questions that only need deciding.
    pub decider: Arc<crate::decisions::Decider>,
    /// The quiet turns whose stuck-or-slow question is out, by thread.
    pub deciding: HashMap<ThreadId, u64>,
    /// Quiet turns whose nudge their node still holds, never given, behind
    /// an action in progress, by thread: how many quiet times in a row it has
    /// been held with nothing new ([`HELD_NUDGE_QUIETS`]). In memory only.
    pub held_nudges: HashMap<ThreadId, HeldNudge>,
    /// Asks for leave whose judgement is out: asked of nobody meanwhile.
    pub judging: std::collections::HashSet<AskId>,
    /// Turns that stopped at a usage or rate limit and are held, still
    /// running in the record and keeping their room, until they are run
    /// again: by thread.
    pub retrying: HashMap<ThreadId, Retrying>,
    /// Threads whose turn was refused a sign-in and is being run once more
    /// on a fresh process, and which turn of theirs that run is
    /// ([`SignInAgain`]): refused again before its harness wrote anything,
    /// that turn fails with why; after progress, it runs once more again up
    /// to the hub's most, counted in `signin_runs` (B110). Any other
    /// turn of the thread (one begun after the record ended or dropped the
    /// run once more: a queue cancel, a project stop) is a run of its own.
    /// In memory: a hub restarted meanwhile reads it from the record's last
    /// end ([`signed_in_again_runs`]).
    pub signed_in_again: HashMap<ThreadId, SignInAgain>,
    /// How many times the run once more in `signed_in_again` has been run
    /// once more in all, by thread (B110): a run that made progress before
    /// it was refused again runs once more again, up to the hub's most
    /// ([`signin_runs_once_more`]). Read only while `signed_in_again` says
    /// the turn is a run once more; a hub restarted meanwhile reads it
    /// from the record's last end ([`signin_runs_of`]).
    pub signin_runs: HashMap<ThreadId, u32>,
    /// Turns in a row each thread's provider rejected its context in
    /// ([`ContextRejections`]): their errors say how to get past it.
    pub context_rejections: ContextRejections,
    /// The node's end each thread's turn was cut at to run again on a
    /// fresh process ([`Runner::cut_as`], [`Runner::cut_requeued`]): until
    /// its node shows anything newer, that end is not the running turn's,
    /// so a reconcile ends nothing with it (as `retrying` keeps a held
    /// turn's), and the run again is sent. In memory only, like
    /// `signed_in_again`: a hub restarted meanwhile has none of it.
    pub cut_from: HashMap<ThreadId, u64>,
    /// Threads run again after a passing provider fault that wait a
    /// moment before their turn is handed to their node, and until when
    /// (B69): those after the first in a row. Cut already, the
    /// record's turn keeps the thread's room meanwhile. In memory only: a
    /// hub restarted meanwhile hands it over at once. On the monotonic
    /// clock the wait is slept on, never the hub's: a wall clock stepped
    /// back (or one a test holds still) never leaves the turn waiting,
    /// holding the room, past its wait.
    pub resume_after: HashMap<ThreadId, tokio::time::Instant>,
    /// The epoch of a run again after a passing fault waiting in
    /// `resume_after` (its end and the claims its thread held then): what
    /// it is checked against when it is handed, however it comes to be
    /// ([`Runner::on_resume_due`], [`Runner::dispatch`]). Set and cleared
    /// with `resume_after` alone ([`Runner::set_resume_wait`],
    /// [`Runner::clear_resume_wait`]); none for a crash's backoff.
    pub resume_epochs: HashMap<ThreadId, crate::limit_watch::ResumeEpoch>,
    /// Each Hive thread's (outcome keepers among them) current run of
    /// turns that ended alike without calling a tool, told once per run
    /// ([`dead_turns`], B96 follow-up 5). It only watches: B69's runs again
    /// go on as they would. In memory only.
    pub(crate) dead_turns: dead_turns::DeadTurns,
    /// The turn a stop was asked for, by thread: a turn stopped is never
    /// run again, for a refused sign-in, a passing fault or a cut under it
    /// (its node gone meanwhile). Cleared when the hub ends a turn of the
    /// thread or the thread is removed; an end only its node tells, never
    /// handled here, leaves it, which is harmless: it is matched by the
    /// turn's id, so it never stops a later turn. A hub that starts again
    /// takes it from the stops kept on disk for a node away
    /// ([`crate::orders::kept_stops`]).
    pub stop_asked: HashMap<ThreadId, String>,
    /// What the turn each of those stops was for was to run, as the stop was
    /// told ([`Runner::note_stopped_take`]). Kept past that turn's end, for a
    /// start its node refuses late ([`Runner::refused_as_stopped`]), until a
    /// later turn is stopped or the thread is removed: matched by the turn's
    /// id, it says nothing of any other. In memory only: a hub that starts
    /// again reads it from the record's row.
    pub(crate) stopped_takes: HashMap<ThreadId, steer::StoppedTake>,
    /// The message each running turn was last prepared to be sent with
    /// ([`Runner::prepare_dispatch`]): what a stop takes out with the turn,
    /// never guessed from what heads the queue by then. In memory only.
    pub(crate) prepared_takes: HashMap<ThreadId, steer::PreparedTake>,
    /// The message from its queue each thread's running turn was handed,
    /// until that turn's end says whether its harness took it: one that
    /// fails before its harness wrote anything puts it back at the head of
    /// the queue rather than losing it ([`Runner::unanswered`]). Kept on
    /// disk too, so a hub restarted meanwhile does the same
    /// ([`Runner::keep_in_flight`], and with its hold once it is held,
    /// [`Runner::keep_unread`]).
    pub in_flight: HashMap<ThreadId, InFlight>,
    /// The hub's own carry-on (an `AGAIN` id) each thread's turn was last
    /// handed with no in-flight entry kept for it, and the last piece its
    /// transcript held then (HM-15b): one that fails or is cut before its
    /// harness writes anything takes back what it was handed (its project pulse or
    /// delta, its relevance told-set, its stale-work advisories), as a
    /// queued message put back does ([`Runner::carry_on_unwritten`]). Gone
    /// at its turn's end (its node's, or one the hub ends itself), or once
    /// another message is handed.
    pub carry_on_flight: HashMap<ThreadId, (String, u64)>,
    /// The threads the record let in from its queue in the batch of events
    /// being taken (`queue.cancelled`, `queue.admitted`), each with what
    /// caused it: a turn that starts by that same cause is the record's
    /// own doing, no one acting on the thread ([`Runner::someone_acted`]).
    pub let_in: Vec<(ThreadId, Cause)>,
    /// How many times a message waiting in a queue was put back after its
    /// turn failed before the harness could answer it, by the id it waits
    /// under, with its thread: carried into [`InFlight::requeues`] when a
    /// turn takes it, so it is put back at most [`MAX_FAILED_REQUEUES`] times.
    pub requeue_tries: HashMap<String, (ThreadId, u8)>,
    /// Leases asked of the grant broker and not yet answered, by node, with
    /// the threads (with the message each is to run, and the harness it is
    /// leased for) that wait on them.
    pub leasing: HashMap<NodeId, Vec<(ThreadId, String, String)>>,
    /// Turns waiting to ask again for a lease the broker could not give
    /// yet: by thread.
    pub lease_held: HashMap<ThreadId, LeaseHold>,
    /// Turns that could not start yet, each for what its
    /// [`LeaseHold::hold`] says: the record did not answer what they start
    /// from (their sign-in, where heavy jobs run; [`Runner::hold_signin`]),
    /// Pill's gateway is not connected to the hub
    /// ([`Runner::hold_gateway_link`]), the API provider of a turn of
    /// Codex Security is being asked whether it is a pill-router, or did not
    /// answer ([`Runner::hold_provider_answer`]), or its node has still to
    /// send what may say its last handoff got somewhere
    /// ([`Runner::hold_for_pieces`]). Each waits and is
    /// dispatched again ([`Msg::SigninRetry`]), within the time any held
    /// turn is given (and, for the record, its tries). Apart from B69's
    /// `resume_after`: nothing ran, and nothing is run again.
    pub signin_held: HashMap<ThreadId, LeaseHold>,
    /// Threads whose message the record could not be asked to run, because
    /// the store failed to read (their row, or what admitting the turn
    /// reads): each asks again ([`Runner::hold_want`], [`Msg::WantRetry`])
    /// within the tries and time any held turn is given.
    pub want_held: HashMap<ThreadId, WantHold>,
    /// The last generation given a held admission's wait
    /// ([`WantHold::generation`]): rising for as long as the hub runs, so a
    /// superseded timer never matches a newer wait.
    pub want_gen: u64,
    /// The threads that run in a cloud sandbox of their own, where the hub
    /// runs any.
    pub sandbox_links: Option<Arc<crate::sandbox_links::SandboxLinks>>,
    /// Turns whose message a node took and has shown no start for yet, by
    /// thread: looked at again after `ghost_turn_ms`. A node that took a
    /// message and never begins a turn for it would otherwise leave its
    /// thread running for good.
    pub handed_over: HashMap<ThreadId, HandedOver>,
    /// The start the hub saw of each thread's running turn, by thread: the
    /// turn the record ran when its node said it began, and the piece that
    /// marks that start (#26999). A turn begun and gone with no end after
    /// that start is a stale turn, never a message its node never began, so
    /// it is never said to have "never started". Let go once the turn ends.
    /// The message last handed for it then ([`ThreadView::sent`]) goes with
    /// it: one handed again under the same turn since is not the one that
    /// began.
    pub started_turn: HashMap<ThreadId, (pill_proto::TurnId, u64, String)>,
    /// Ends its node wrote that the record has not been told of, by thread:
    /// the piece that marks the end, as the stale sweep first saw it
    /// (#26999). Settled on the next sweep if still untold at that piece, so
    /// a mark on its way to the runner (a settlement probe's included) is
    /// handled first, and a turn that ran to its end is never watched as a
    /// message its node never began.
    pub untold_seen: HashMap<ThreadId, u64>,
    /// The untold end, by thread, already said to be one the record could
    /// not be told yet ([`Runner::untold_not_told`]): said once per end,
    /// never on every sweep that tries it again (#26999).
    pub untold_logged: HashMap<ThreadId, u64>,
    /// The fresh session each thread's turn was sent and its node has not
    /// yet answered: the same frame sent again is told the same brief
    /// ([`crate::session_rotation::fresh_or_resent`]), and the answer says
    /// which session it ended. Let go once answered, or the turn ends.
    pub fresh_sent: HashMap<ThreadId, crate::session_rotation::FreshSent>,
    /// The turn (by its message) each thread was sent a fresh session for
    /// a retention purge it owed, told no brief, and when: once its node
    /// says it rotated, the taint as of then is cleared.
    pub purge_fresh: HashMap<ThreadId, (String, Millis)>,
    /// The last piece each thread's node said it had written
    /// (`StateFrame::last_seq`): the hub ends a turn its node never began
    /// only once it holds every piece up to there.
    pub node_seq: HashMap<ThreadId, u64>,
    /// The threads each node said that of, at rest, on its present
    /// connection: what `node_seq` has of any other may be from before it, and
    /// the node have written more since ([`Runner::first_word_of`]).
    pub spoken_on: HashMap<NodeId, (u64, std::collections::HashSet<ThreadId>)>,
    /// Where a turn's signals go: a read receipt for the message it starts
    /// with, and typing, on the channel it came in on.
    pub signals: Arc<dyn crate::channels::ChannelSignals>,
    /// The message each thread's turn last signalled for: a frame sent
    /// again for the same message signals nothing more.
    pub signalled: HashMap<ThreadId, String>,
    /// The line's ids of the messages each thread showed read, the newest
    /// few ([`context::READ_SHOWN_KEPT`]): a steer that was read and then
    /// folded into a turn of its own shows only typing as that turn starts,
    /// never a second read receipt, whichever sender's comes first.
    pub signalled_read: context::ReadShown,
    /// One usage-limit watch per harness: the held turns and the threads
    /// stopped at a limit that wait on it, looked at once per harness on
    /// the hub's cadence ([`crate::limit_watch`]).
    pub limit_watch: crate::limit_watch::LimitWatch,
    /// Each project check-in turn under way, as it began: what its
    /// scorecard is counted from as it ends (`hub.check_in_scored`). In
    /// memory only: a turn a restarted hub did not see begin is not scored.
    pub check_in_turns: HashMap<ThreadId, CheckInStart>,
    /// Stale work reacting to the project's changes (Wave HM-9b): the
    /// planner's guard, advisories waiting for threads' next turns, and the
    /// turns a reaction started, whose changes react no further
    /// ([`crate::stale_work::ReactiveStaleWork`]). In memory only.
    pub stale_work: crate::stale_work::ReactiveStaleWork,
    /// What the loop has under way between its messages: a reconcile after
    /// the hub started and the stale sweep, a slice at a time, and the
    /// turns being prepared off it ([`UnderWay`]).
    pub(crate) chunked: UnderWay,
}

/// What the runner's loop has under way between its messages.
#[derive(Default)]
pub(crate) struct UnderWay {
    /// Taken a slice at a time ([`lifecycle::Chunked`]).
    slices: Chunked,
    /// Turns being prepared off the loop ([`Runner::prepare_dispatch`]).
    pub(crate) preps: DispatchPreps,
}

impl std::ops::Deref for UnderWay {
    type Target = Chunked;

    fn deref(&self) -> &Chunked {
        &self.slices
    }
}

impl std::ops::DerefMut for UnderWay {
    fn deref_mut(&mut self) -> &mut Chunked {
        &mut self.slices
    }
}

/// A project check-in turn as it began ([`Runner::check_in_turns`]).
#[derive(Clone, Debug)]
pub struct CheckInStart {
    pub turn: pill_proto::TurnId,
    pub project: pill_proto::ProjectId,
    pub started_at: Millis,
    pub start_rev: u64,
    pub free_slots_before: u32,
}

/// How a check-in turn ended, as its scorecard says it, from its
/// `TurnEnded`'s `how`: completed or failed as said, anything else (an
/// interrupt, a cut, none said) interrupted.
pub(crate) fn check_in_outcome(how: Option<&str>) -> &'static str {
    match how {
        Some("completed") => "completed",
        Some("failed") => "failed",
        _ => "interrupted",
    }
}

/// Whether a thread is a project's check-in: hidden, opened by the hub for
/// the whole project (never for one item or outcome).
pub(crate) fn is_project_check_in(row: &Thread) -> bool {
    row.project.is_some() && row.origin.is_hidden_hub() && matches!(row.origin.hub_scope(), None | Some(pill_proto::ReactionScope::Project { .. }))
}

/// The threads of a node back on a hub that holds no lease of its whose
/// Antigravity work a lease is leased for ([`Runner::rehydrate_lease`]): those
/// its welcome says are live (`live`), then those it holds (`held`, newest
/// first) with a turn open or one that ran within
/// [`crate::grants::KEEP_AFTER_TURN_MS`] of `now`, the upkeep's own idle
/// bound. Each once, with when it last ran a turn as the lease's upkeep
/// counts it (`now` for one live or with a turn open, else its last turn's,
/// never later than `now`), so a reconnect never starts that idle bound
/// afresh. Which run on Antigravity is read from the record.
///
/// A cloud sandbox's link (`is_sandbox`) only for what is live or open now:
/// an idle sandbox woken (its lease taken back before it slept) is woken by
/// the very turn, file transfer or consult that leases for it, and a lease
/// leased here too would race that one.
pub(super) fn lease_rehydration_candidates(live: Option<&[ThreadId]>, held: &[(ThreadId, ThreadView)], is_sandbox: bool, now: Millis) -> Vec<(ThreadId, Millis)> {
    let mut lately: Vec<&(ThreadId, ThreadView)> = held
        .iter()
        .filter(|(_, view)| view.turn_open || (!is_sandbox && view.last_at.is_some_and(|at| now - at <= crate::grants::KEEP_AFTER_TURN_MS)))
        .collect();
    lately.sort_by_key(|(_, view)| std::cmp::Reverse((view.turn_open, view.last_at)));
    let mut out: Vec<(ThreadId, Millis)> = Vec::new();
    let live = live.unwrap_or_default().iter().map(|id| (id, now));
    let lately = lately.into_iter().map(|(id, view)| (id, if view.turn_open { now } else { view.last_at.map_or(now, |at| at.min(now)) }));
    for (id, last_turn) in live.chain(lately) {
        if !out.iter().any(|(seen, _)| seen == id) {
            out.push((id.clone(), last_turn));
        }
    }
    out
}

/// The model a lease leased for `row` (on Antigravity) is asked with, named
/// as its turn's lease would be (`Runner::lease_context`): its model at the
/// effort its turn would run at ([`turn_effort`]: its own, else its role's,
/// the Assistant's for one that follows it, or the workspace default's, as
/// the model offers them), never its own bare effort alone.
pub(super) fn rehydration_model(row: &Thread, role: Option<&Role>, workspace: Option<&Workspace>, model_row: Option<&pill_proto::Model>, on_account: Option<&pill_proto::Account>) -> Option<String> {
    let efforts = model_row.map(|m| m.efforts.as_slice()).unwrap_or_default();
    let assistant = workspace.and_then(|w| w.assistant_model.as_ref()).filter(|_| row.follows_assistant == Some(true));
    let default = workspace.and_then(|w| w.default_model.as_ref());
    let effort = turn_effort(row.effort.as_deref(), role, assistant, default, row.model.as_deref(), efforts);
    model_named_for(row.model.as_deref(), effort.as_deref(), "antigravity", &wire::TurnAuth::Account { grant: None }, model_row, on_account)
}

/// Whether `row` runs on Antigravity (its own harness, else the hub's
/// `default_harness`) and is not archived.
pub(super) fn runs_antigravity(row: &Thread, default_harness: Option<&str>) -> bool {
    row.state != ThreadState::Archived && row.harness.as_deref().or(default_harness).is_some_and(|harness| pill_proto::api::harness_id(harness) == "antigravity")
}

/// What a hidden thread of the hub's works on: its project, and the item,
/// the outcome or the project as a whole there. One opened before scopes is
/// the project's check-in, as the record reads it. None for any other
/// thread, or one in no project.
type WorkerScope = (pill_proto::ProjectId, pill_proto::ReactionScope);

fn worker_scope(row: &Thread) -> Option<WorkerScope> {
    let project = row.project.clone().filter(|_| row.origin.is_hidden_hub())?;
    let scope = match row.origin.hub_scope() {
        Some(scope @ (pill_proto::ReactionScope::Item { .. } | pill_proto::ReactionScope::Outcome { .. })) => scope.clone(),
        None | Some(pill_proto::ReactionScope::Project { .. }) => pill_proto::ReactionScope::Project { project: project.clone() },
    };
    Some((project, scope))
}

/// Each scope's newest hidden thread of `rows` ([`worker_scope`]: a
/// project's check-in, an item's or an outcome's worker), archived or not:
/// a newer one that ran and was archived stands in for an older one all the
/// same.
fn newest_check_ins(rows: &[Thread]) -> HashMap<WorkerScope, ThreadId> {
    let mut newest: HashMap<WorkerScope, ThreadId> = HashMap::new();
    for row in rows {
        let Some(scope) = worker_scope(row) else { continue };
        let entry = newest.entry(scope).or_insert_with(|| row.id.clone());
        if row.id.as_str() > entry.as_str() {
            *entry = row.id.clone();
        }
    }
    newest
}

/// Whether `row` is a hidden thread of the hub's that a newer one of its
/// scope stands in for (`newest`, of [`newest_check_ins`]): it is never
/// resumed nor watched again, so the two never work side by side. Only by
/// one opened since its last turn ended (both by the hub's clock), a
/// project's check-in as an item's or an outcome's worker: one opened while
/// it was blocked on an ask took up what came meanwhile, never the answer
/// it ran on since. Nor is it with a message waiting that the hub did not
/// write: the record keeps it for that message, taking only the hub's own
/// off it as the newer one opens (`check_ins::retire_failed`).
fn superseded_check_in(row: &Thread, newest: &HashMap<WorkerScope, ThreadId>) -> bool {
    let Some(newer) = worker_scope(row).and_then(|scope| newest.get(&scope)).filter(|newer| newer.as_str() > row.id.as_str()) else { return false };
    row.last_turn.as_ref().is_some_and(|last| newer.made_at() >= last.at) && row.queued.iter().all(|queued| matches!(queued.by, Actor::Hub) && queued.attachments.is_empty())
}

/// Whether a hidden thread's refused head (a failed check-in, say) is to
/// be lifted: a newer message waits behind it and no watch (`parked`) waits
/// to resume it, so the refusal never wedges it.
fn wedged_check_in(row: &Thread, parked: bool) -> bool {
    row.origin.is_hidden_hub() && row.queued.len() > 1 && !parked
}

/// Whether a hidden thread's refused head is lifted as wedging it
/// ([`wedged_check_in`]): never one refused for where its target says it
/// runs (`lasting`), as every message of it places the same way, and
/// lifting it would only fail the next at once, in a loop (Review 1 P1-1).
fn wedged_lift(row: &Thread, parked: bool, lasting: bool) -> bool {
    !lasting && wedged_check_in(row, parked)
}

/// Why a turn waits for somewhere to run ([`Runner::wait_why`]).
#[derive(Clone, Debug)]
pub struct WaitWhy {
    pub why: String,
    /// Its cloud sandbox was made, woken or reached for it, and that failed
    /// ([`Msg::SandboxFailed`]): never a wait for a machine, or a sandbox of
    /// a provider's pool, to connect.
    pub start_failed: bool,
    /// The wake of its cloud sandbox it waits for
    /// ([`crate::sandbox_links::SandboxLinks::wake`]), whose failure alone
    /// is its own. None: it waits for no sandbox to be made ready.
    pub wake: Option<u64>,
}

/// Says that a notice could not be posted, and why. Not one whose key was
/// posted already in other words (`IdReused`: the same message failed again,
/// for another reason): that is one notice told once, as it is meant to be.
fn notice_not_posted(err: &pill_proto::Rejected) {
    if !matches!(err, pill_proto::Rejected::IdReused { .. }) {
        eprintln!("pill-hub: a notice could not be posted: {err}");
    }
}

/// Whether a queued message is a line of the hub's own (a pulse, a job's
/// end, a stale-work wake), never someone's: queued by the hub for no one,
/// and not come in on a channel (Review 2 P2-A). One not found is someone's.
fn hub_line(queued: Option<&QueuedMessage>) -> bool {
    queued.is_some_and(|queued| matches!(queued.by, Actor::Hub) && queued.via.is_none())
}

/// The id of `row`'s queued head, where it is a message a failed turn put
/// back (`failed-`).
fn failed_head(row: &Thread) -> Option<String> {
    row.queued.first().filter(|head| head.id.starts_with(pill_record::FAILED)).map(|head| head.id.clone())
}

/// A turn's message its node took: the turn (when the record names it),
/// the message, the pieces the hub had of the thread when it was taken,
/// and since when it has been waited on.
#[derive(Clone, Debug)]
pub struct HandedOver {
    pub turn: Option<String>,
    pub message: String,
    pub started_seq: u64,
    pub last_seq: u64,
    pub since: Millis,
}

/// How long after a stop its node carried out, with no turn shown open,
/// the turn it was for is ended by the hub: long enough for a turn the
/// stop did end to show its own end first (the node answers the stop once
/// the engine has settled it, so that end is already on its way).
const STOP_SETTLE: Duration = Duration::from_secs(1);

/// How long a thread's word that its background work is done waits, once
/// its node is at rest after running holding none ([`ClearDefer::Running`]),
/// while its last turn's end is probed, or with its pieces behind
/// (`!holds_all` or `unwritten`), or with a turn the hub refused there not
/// known over, for the start of the turn that work woke to come: above the node's hold of a turn's first piece
/// (`MESSAGE_FIRST`, 300ms) and the link's lag, so a short woken turn's
/// pieces, sent after the node is at rest again, are never overtaken. One
/// that runs out with pieces still behind waits on for them, never past
/// [`HOLD_CLEAR_BEHIND_MAX`], and with that refused turn's end still out for
/// it, never past [`HOLD_CLEAR_REFUSED_MAX`].
pub const HOLD_CLEAR_GRACE: Duration = Duration::from_millis(600);

/// How often a grace that ran out while its thread's last end is still
/// probed, or its pieces still being written or still behind what its node
/// said, looks again ([`Msg::HoldsWorkClearDue`]), and how long after a
/// look that found nothing left to wait for the one that confirms it comes
/// ([`next_clear_check`]). The probe itself ends within
/// [`delegation::PROBE_DEADLINE`]; pieces its node said it wrote and the
/// hub has not received (`!holds_all`: a backlog still on its way, or a
/// piece lost) are waited for up to [`HOLD_CLEAR_BEHIND_MAX`].
const HOLD_CLEAR_PROBED_AGAIN: Duration = Duration::from_millis(100);

/// How often a grace that waits only for the end of a turn the hub refused
/// looks again: that end may be long in coming, and the turn let in once it
/// is tells the work done itself.
const HOLD_CLEAR_REFUSED_AGAIN: Duration = STOP_SETTLE;

/// The longest a grace waits, from when it was armed, for the pieces its
/// node said it wrote and the hub does not hold (`!holds_all`): a node that
/// came back may send a long backlog behind its word ([`WORD_SETTLE`]), but
/// a piece that never comes must not hold the thread for good.
const HOLD_CLEAR_BEHIND_MAX: Duration = WORD_SETTLE;

/// The longest a grace waits for the end of a turn of its node's the hub
/// refused ([`Runner::refused_begun`]), from when it was armed or, its node
/// away since, from when that node was last seen away: as long as that turn
/// is itself looked at with nothing new heard of it
/// ([`lifecycle::RefusedBegun::look_in`]). An end that never comes (its node
/// restarted and says nothing of the thread, say) must not hold it for good.
const HOLD_CLEAR_REFUSED_MAX: Duration = Duration::from_secs(64);

/// Why a thread's word that its background work is done waits
/// ([`Runner::holds_work_clear_deferred`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClearDefer {
    /// Its node said it runs, holding none: told once the turn it runs
    /// starts in the record (its start mark, or the record's own start),
    /// or a grace after its node is at rest again.
    Running,
    /// Its node went to rest from [`ClearDefer::Running`], while its last
    /// end is probed, with its pieces behind (`!holds_all` or `unwritten`),
    /// or with a turn the hub refused there not known over
    /// ([`Runner::refused_begun`]): told after [`HOLD_CLEAR_GRACE`] unless the turn that
    /// work woke starts first. The `token` tells this grace from one armed
    /// later; `behind_until` is when it stops waiting for pieces its node
    /// said it wrote and the hub does not hold ([`HOLD_CLEAR_BEHIND_MAX`]
    /// from when it was armed), and `refused_until` when it stops waiting
    /// for the end of a turn the hub refused there
    /// ([`HOLD_CLEAR_REFUSED_MAX`]; put off while its node is away);
    /// `settled_at` is the last piece the hub held as its last look found
    /// nothing left to wait for, none until one did ([`next_clear_check`]).
    /// None of them moves as its node says again that it is at rest.
    Grace { token: u64, behind_until: tokio::time::Instant, refused_until: tokio::time::Instant, settled_at: Option<u64> },
}

/// Whether a grace that ran out ([`Runner::on_holds_work_clear_due`]) waits
/// on: while its thread's last end is `probing` or pieces it was sent are
/// `unwritten`, each of which ends by itself, or, only before
/// `behind_until`, while its node wrote pieces the hub does not hold
/// (`seq_behind`), which may never come.
fn should_wait_holds_work_clear(probing: bool, unwritten: bool, seq_behind: bool, now: tokio::time::Instant, behind_until: tokio::time::Instant) -> bool {
    probing || unwritten || (seq_behind && now < behind_until)
}

/// What a look at a grace that ran out comes to ([`next_clear_check`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClearCheck {
    /// Looked at again after [`HOLD_CLEAR_PROBED_AGAIN`], the grace's
    /// `settled_at` now this.
    Again { settled_at: Option<u64> },
    /// The work done is told now.
    Tell,
}

/// What a look at a grace that ran out comes to, where it is to `wait` on
/// ([`should_wait_holds_work_clear`]) or not, `last_seq` being the last
/// piece the hub holds: told only once two looks in a row found nothing
/// left to wait for and the same last piece.
///
/// One look is never enough: the hub's list shows a piece before the
/// runner is sent the mark it carries, and a look queued before that mark
/// is handled before it. Those marks are sent right after their pieces are
/// shown, so by a second look, [`HOLD_CLEAR_PROBED_AGAIN`] later, that saw
/// no other piece, a woken turn's start was handled first (and dropped the
/// grace). A piece come in between has its own mark on its way: looked at
/// once more.
fn next_clear_check(wait: bool, settled_at: Option<u64>, last_seq: u64) -> ClearCheck {
    match (wait, settled_at) {
        (true, _) => ClearCheck::Again { settled_at: None },
        (false, Some(seen)) if seen == last_seq => ClearCheck::Tell,
        (false, _) => ClearCheck::Again { settled_at: Some(last_seq) },
    }
}

/// How long a node that came back is given to say again what its threads
/// hold before what it said nothing of is let go (never longer than a node
/// may be away). It says it with its welcome, so this is ample.
const WORD_SETTLE: Duration = Duration::from_secs(5);

/// The longest a node this hub is stopping is held as closing
/// ([`Msg::NodeStopping`]): the node's own stop wait (8 s) and the hub's
/// signals after it, with room to spare. Never latched past it.
pub(crate) const CLOSING_TTL: Duration = Duration::from_secs(20);

/// The id of the frame that hands a node a turn's message, named for the
/// turn as well: a node does a frame id once, so a message seen again in
/// another turn must never come under an id it has done.
pub(crate) fn turn_frame_id(thread: &ThreadId, turn: Option<&str>, message: &str) -> String {
    match turn {
        Some(turn) => format!("turn:{thread}:{turn}:{message}"),
        None => format!("turn:{thread}:{message}"),
    }
}

/// The id of the frame that makes a thread on its node for a turn's
/// message, named for the turn as well, as [`turn_frame_id`] is: a node
/// does a frame id once and answers it again as it did, so a thread whose
/// making failed in one turn (a repository with no commit yet, a folder not
/// mounted, git out of time) must be made afresh under a new id in the
/// next, never handed that turn's failure again. Its thread stays second,
/// as [`Runner::on_applied`] reads it.
pub(crate) fn create_frame_id(thread: &ThreadId, turn: Option<&str>, message: &str) -> String {
    match turn {
        Some(turn) => format!("create:{thread}:{turn}:{message}"),
        None => format!("create:{thread}:{message}"),
    }
}

/// The record's id for taking a message out of a thread's queue once its
/// node has it: named for the turn too, so the same message id taken in
/// another turn is never mistaken for one the record has done.
fn queued_sent_id(thread: &ThreadId, turn: Option<&str>, message: &str) -> String {
    match turn {
        Some(turn) => format!("queued-sent:{thread}:{turn}:{message}"),
        None => format!("queued-sent:{thread}:{message}"),
    }
}

/// Why a turn someone stopped while it waited to run again after a passing
/// fault ([`Runner::resume_after`]) is ended.
pub(super) const RESUME_STOPPED: &str = "it was stopped while it waited to run again after a passing fault";

/// The record's id for the end of a turn stopped while it waited to run
/// again ([`Runner::resume_after`]): named for that turn, so it never takes
/// the id an end its node wrote is told under (`turn-ended:{thread}:{seq}`,
/// an earlier turn's where the cut left no end of its own). A row from
/// before turns had ids is named for the stop.
pub(crate) fn resume_stop_id(thread: &ThreadId, turn: Option<&pill_proto::TurnId>, stop_seq: u64) -> String {
    match turn {
        Some(turn) => format!("turn-ended:{thread}:{turn}:resume-stop"),
        None => format!("turn-ended:{thread}:resume-stop:{stop_seq}"),
    }
}

/// What a turn frame's id names past `turn:<thread>:`: its turn, when it
/// names one, and its message.
pub(crate) fn turn_frame_parts(rest: &str) -> (Option<&str>, &str) {
    match rest.split_once(':') {
        Some((turn, message)) if pill_proto::TurnId::parse(turn).is_ok() => (Some(turn), message),
        _ => (None, rest),
    }
}

/// What is kept of the message a thread's node was last handed: the
/// message, named for the turn it was handed for, so a restarted hub knows
/// whether it is the running turn's own. Read back with [`sent_parts`].
fn sent_value(turn: Option<&pill_proto::TurnId>, message: &str) -> String {
    match turn {
        Some(turn) => format!("{turn}:{message}"),
        None => message.to_owned(),
    }
}

/// The message its node took for `turn`, by what was kept of the last one
/// handed (`sent`): one kept for this very turn, no longer first in the
/// queue (`head`). One kept for an earlier turn, or before turns were kept
/// with it, says nothing of this turn.
fn taken_for<'a>(sent: &'a str, turn: Option<&str>, head: Option<&str>) -> Option<&'a str> {
    let (sent_turn, message) = sent_parts(sent);
    (!message.is_empty() && sent_turn.is_some() && sent_turn == turn && head != Some(message)).then_some(message)
}

/// Whether what was kept of the message last handed (`sent`) may be
/// `turn`'s own: one kept for this very turn, or one kept before turns
/// were kept with it (said nothing of, so taken as maybe this turn's).
/// Nothing kept, or one kept for another turn (the turn cut since), is
/// none of this turn's: nothing was handed for it yet.
fn sent_for_turn(sent: &str, turn: Option<&pill_proto::TurnId>) -> bool {
    let (sent_turn, message) = sent_parts(sent);
    !message.is_empty() && sent_turn.is_none_or(|sent_turn| turn.is_some_and(|turn| turn.as_str() == sent_turn))
}

/// The turn (when kept) and the message of what [`sent_value`] kept. One
/// kept before turns were kept with it is the message alone.
fn sent_parts(sent: &str) -> (Option<&str>, &str) {
    turn_frame_parts(sent)
}

/// A slot of a thread's that drained where the thread no longer runs, to be
/// said lost in its transcript ([`Runner::say_lost_drains`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LostDrain {
    pub slot: String,
    pub harness: String,
    /// When it was lost: with its slot, what its note is keyed by.
    pub at: Millis,
    /// The connection it was said on with a turn handed there, until the
    /// node takes that turn.
    pub said_on: Option<u64>,
}

/// The most computer-use orders kept for a node that is away.
const CUA_PENDING_MOST: usize = 64;

/// Keeps `control` for a node that is away, once: a second restart,
/// release, refresh, or stop of the same thread adds nothing.
fn keep_pending(pending: &mut Vec<pill_proto::cua::CuaControl>, control: pill_proto::cua::CuaControl) {
    // A fresh look, or a pane or question raised hours later on a machine
    // nobody may be at, means nothing: only a restart, a release and a stop
    // wait for the node.
    if !control.kept_while_away() || pending.contains(&control) || pending.len() >= CUA_PENDING_MOST {
        return;
    }
    pending.push(control);
}

/// What a runner whose hub a move demoted does of a message: says it was
/// heard, where somebody waits to know that (its watch, a settle, a test's
/// pause), and lets everything else go. A question it does not answer is
/// told so by its answer's sender being dropped.
async fn stood_down(health: &health::RunnerHealth, msg: Msg) {
    match msg {
        Msg::Canary(seq) => health.canary_acked(seq),
        Msg::Events(events) => {
            if let Some(rev) = events.iter().map(|event| event.rev).max() {
                health.events_seen(rev);
            }
        }
        Msg::Settle(done) => {
            let _ = done.send(());
        }
        Msg::Pause { entered, release } => {
            let _ = entered.send(());
            let _ = release.await;
        }
        _ => {}
    }
}

/// The runner's place on a hub that runs no turn (a shadow, or a copy a hub
/// move left): what the record and the transcripts tell it is heard and let
/// go, so no queue of it grows.
pub(crate) async fn runs_nothing(health: Arc<health::RunnerHealth>, mut rx: mpsc::UnboundedReceiver<Msg>) {
    while let Some(msg) = rx.recv().await {
        stood_down(&health, msg).await;
    }
}

impl Runner {
    /// Reads every node's skills and MCP servers from the record; each
    /// connected node whose tools changed is sent its settings again.
    async fn send_tools(&self) {
        let Ok((places, nodes, projects)) = self.record.read(crate::settings::tool_rows).await else { return };
        let changed = self.settings.tools(crate::settings::tools_of(&places, &nodes, &projects));
        let connected = self.outbox.nodes();
        for node in changed.iter().filter(|node| connected.contains(node)) {
            self.settings.send(&self.outbox, node);
        }
    }

    /// [`Runner::reconcile`], on the heap, made here rather than in the
    /// frame that awaits it: an unoptimised build gives every frame that
    /// builds a future room for all of it, and the loop's frame is under
    /// every batch's (#25070).
    fn reconcile_on_heap(&mut self, node: Option<NodeId>) -> OnHeap<'_, ()> {
        Box::pin(self.reconcile(node))
    }

    /// The loop: one message at a time, each done before the next is taken.
    /// Its frame is under everything the runner does, and an unoptimised
    /// build gives it room for each future it builds, `Box::pin`ned or not.
    /// The biggest are made with [`built_on_heap`], outside this frame.
    pub(crate) async fn run(mut self, mut rx: mpsc::UnboundedReceiver<Msg>) {
        // Each step of the start, then each message, is held as a stage:
        // one held too long is a stall the watch says, with its name.
        let health = self.health.clone();
        health.set_seen(self.seen_rev);
        // Before the start's own reconcile sends the first turns.
        let mut prepared = self.chunked.preps.open(self.record.fast_readers());
        let mut step = health.enter("startup:seats", None);
        // What was left half done when the hub last stopped is put right
        // before anything new is taken.
        self.seats().await;
        // What was left at rest as its wait was cancelled rests on: known
        // before anything is watched, resumed or reconciled.
        step.switch("startup:rebuild_rests");
        Box::pin(self.rebuild_rests()).await;
        // Threads stopped at a limit or by a provider outage before the
        // restart are watched again, their failed messages refused again,
        // before anything is reconciled: never all sent off at once.
        step.switch("startup:rebuild_limit_watch");
        Box::pin(self.rebuild_limit_watch()).await;
        // So is what waits behind a turn cut before the restart, still to be
        // taken up: never sent off ahead of its carry-on.
        step.switch("startup:wake_sandboxes");
        Box::pin(self.wake_sandboxes_at_start()).await;
        // What the record accepted into a running turn that the hub before
        // never got to (it stopped first): taken now, before anything is
        // reconciled, as it would have been then.
        step.switch("startup:steers_at_start");
        Box::pin(self.steers_at_start()).await;
        step.switch("startup:reconcile");
        self.reconcile_on_heap(None).await;
        step.switch("startup:asks_at_start");
        Box::pin(self.asks_at_start()).await;
        // A machine that ran a compaction of the hub's own and is not back is
        // given its away wait from here, as if it had just gone.
        step.switch("startup:compactions_away");
        self.compactions_away_at_start();
        step.switch("startup:seed_holds_work");
        Box::pin(self.seed_holds_work()).await;
        step.switch("startup:seed_idle_compact");
        Box::pin(self.seed_idle_compact()).await;
        drop(step);
        health.started();
        let progress_every = Duration::from_millis(self.config.progress_ms);
        if !progress_every.is_zero() {
            self.later(progress_every, Msg::Progress);
        }
        // A turn running in the record that its node, still connected,
        // shows nothing of is found while the hub runs, not only when it
        // starts or a node comes back.
        self.later(self.sweep_every(), Msg::StaleSweep);
        // Delegated work is watched too: orphaned claims, timed-out waits.
        self.arm_delegation();
        // A turn prepared off this loop (`prepared`) goes ahead of what waits:
        // it was asked for from here, in its order, and the wait of the
        // messages behind it was paid once already. It is judged by the
        // record as it is, which is never behind a message that waits;
        // nothing else is ever taken out of its order, and a few in a row
        // let a message by ([`next_up`]).
        let mut in_a_row = 0;
        while let Some(next) = next_up(&mut prepared, &mut rx, &mut in_a_row).await {
            // Demoted by a move: the hub it moved to has these threads, their
            // turns and their transcripts as they stood. Nothing is run,
            // ended or written for one here from now on, whatever is heard.
            if self.record.is_demoted() {
                if let NextUp::Message(msg) = next {
                    Box::pin(stood_down(&health, msg)).await;
                }
                continue;
            }
            let msg = match next {
                NextUp::Message(msg) => msg,
                NextUp::Prepared(done) => {
                    let _stage = health.enter("turn:prepared", Some(format!("thread {}", done.thread)));
                    Box::pin(self.on_prepared(done)).await;
                    continue;
                }
            };
            let _stage = health.enter(msg.stage(), msg.stage_detail());
            match msg {
                Msg::Canary(seq) => health.canary_acked(seq),
                Msg::Reseated { generation, every } => self.reseated(generation, every),
                Msg::StaleWorkPrepared(prepared) => Box::pin(self.apply_stale_work(*prepared)).await,
                Msg::Events(events) => {
                    let last = events.last().map(|event| event.seq);
                    let mut sub = health.enter("msg:events:delegation", None);
                    Box::pin(self.delegation_events(&events)).await;
                    // A release of refusals the batch lifted looks at every
                    // thread once the batch is done, from here: never from
                    // inside `on_events`, whose poll frame (with this loop's
                    // under it) leaves a worker's stack no room for the
                    // reconcile's and a dispatch's under them (#25070). A
                    // debug build marks the batch, and a reconcile polled
                    // inside it fails at once ([`in_event_batch`]).
                    let batch_rev = events.iter().map(|event| event.rev).max();
                    // Read before the batch is handed over; asked for after
                    // it, outside it, as what a batch lifts is.
                    let setups_may_run = !self.setups_held.is_empty() && events.iter().any(limits::may_end_a_setups_wait);
                    sub.switch("msg:events:on_events");
                    let batch = Box::pin(self.on_events(events));
                    #[cfg(debug_assertions)]
                    let batch = IN_EVENT_BATCH.scope((), batch);
                    match batch.await {
                        AfterBatch::Reconcile => {
                            // Asked of the loop and taken a slice at a time
                            // ([`Runner::request_reconcile`]): what waits
                            // behind this batch is taken between its slices.
                            sub.switch("msg:events:reconcile");
                            self.request_reconcile(ReconcileScope::of(None, None), None).await;
                            // Admissions held for the record, which the
                            // reconcile leaves to their timers, are asked
                            // for now: what lifted the refusals may have
                            // repaired what they read too (R4).
                            sub.switch("msg:events:want_holds");
                            Box::pin(self.wake_want_holds(None)).await;
                        }
                        AfterBatch::WakeWants => {
                            sub.switch("msg:events:want_holds");
                            Box::pin(self.wake_want_holds(None)).await;
                        }
                        AfterBatch::Nothing => {}
                    }
                    if setups_may_run {
                        sub.switch("msg:events:setups_held");
                        Box::pin(self.wake_setups_held()).await;
                    }
                    drop(sub);
                    self.events_taken(last);
                    // Taken in: the stale sweep may act on rows up to here.
                    if let Some(rev) = batch_rev {
                        self.seen_rev = self.seen_rev.max(rev);
                        health.events_seen(rev);
                    }
                }
                // What a delegated thread's turn left behind is probed off
                // the loop and kept before its end is told
                // ([`delegation`]); every other mark is handled at once.
                Msg::Mark { thread, seq, mark } => Box::pin(self.delegation_mark(thread, seq, mark)).await,
                Msg::FirstOutput { thread } => self.name_now(&thread, None),
                Msg::NamingDue { thread, message } => self.name_now(&thread, Some(&message)),
                Msg::CutEnded { thread, seq, turn_id } => {
                    // A compaction lost with its node is cut as a turn is,
                    // and may name the turn it was handed ahead of.
                    let compaction = self.lost_compactions.get(&thread).is_some_and(|began| *began < seq);
                    self.lost_compactions.retain(|of, began| *of != thread || *began >= seq);
                    Box::pin(self.lift_late_ends_refusal(&thread, seq, turn_id.as_ref(), compaction)).await;
                    // A cut turn's end is an end of its node's all the same:
                    // the turn the hub refused there, if it is that one, is
                    // over (#48821 M1).
                    Box::pin(self.refused_turn_ended(&thread, seq)).await;
                }
                Msg::Compacted { thread, seq, before_tokens, after_tokens, trigger, at } => Box::pin(self.on_compacted(thread, seq, before_tokens, after_tokens, trigger, at)).await,
                Msg::CompactDue { thread, message } => Box::pin(self.on_compact_due(&thread, &message)).await,
                Msg::PreExpiryCompactDue { thread, after_turn_at } => Box::pin(self.on_pre_expiry_due(&thread, after_turn_at)).await,
                Msg::PreExpiryCompactSweep => Box::pin(self.on_pre_expiry_sweep()).await,
                Msg::StandaloneCompactDue { thread, after_turn_at, instructions, wiki } => Box::pin(self.on_standalone_compact_due(&thread, after_turn_at, instructions, wiki)).await,
                Msg::CacheTtlObserved { node, thread, ttl, at } => self.on_cache_ttl_observed(&node, thread, ttl, at),
                Msg::StandaloneLostDue { node, thread, message } => self.on_standalone_lost_due(&node, &thread, &message),
                Msg::Delegation(due) => Box::pin(self.on_delegation(due)).await,
                Msg::Asked { thread, ask, detail } => Box::pin(self.on_asked(thread, ask, detail)).await,
                // A connection already replaced by a newer one says nothing
                // of the node now: that one's own `NodeUp` is queued behind
                // it, and settling against this one's `live` would cut a
                // turn handed on the newer. One with no connection now
                // (gone as soon as it came) is still taken: its `NodeUp` and
                // `NodeAway` settle what it held.
                Msg::NodeUp { node, conn, .. } if superseded_node_up(self.outbox.connection(&node), conn) => {
                    eprintln!("pill-hub: node {node}'s connection {conn} was replaced before it was taken up: its NodeUp is passed over");
                }
                Msg::NodeUp { node, conn, live, open, speaks, await_word_conn } => {
                    self.up_on.insert(node.clone(), conn);
                    // What an earlier connection's sweep still reads is
                    // this one's to look at, once its threads are.
                    self.chunked.orphan_sweeps.remove(&node);
                    // It says again how each folder stands. Its index or
                    // clock may have begun anew: nothing it said on an
                    // earlier connection makes that old.
                    self.source_marks.retain(|(on, _), _| on != &node);
                    self.draining_node_up(&node, speaks.draining_slots);
                    self.away.remove(&node);
                    self.away_behind.remove(&node);
                    // Back: it closes no longer. What it says is live, on
                    // this connection, before anything of its threads is
                    // looked at (Track C): a carry-on handed before it went
                    // is handed again at once, never after a whole wait.
                    // Cleared even mid-stop: a node started elsewhere that
                    // dials again while `stop_over_its_line` tells it to
                    // stop may be handed a carry-on as it closes. Benign:
                    // that carry-on never begins, and is handed again
                    // after the short grace of a node back without it
                    // (`taken_wait_of`, kept on disk across a restart, by
                    // its one id). Holding the mark over a welcome would
                    // need the stop's own end, never a time guessed here,
                    // or a node that outlived its stop would be handed
                    // nothing for a while (Track C R2 Minor 1b).
                    self.closing_nodes.remove(&node);
                    match &live {
                        Some(live) => {
                            self.back_live.insert(node.clone(), (conn, live.iter().cloned().collect()));
                        }
                        None => {
                            self.back_live.remove(&node);
                        }
                    }
                    // What its threads held when it went is still served:
                    // it says again what they hold with its welcome, and
                    // what it says nothing of is let go a little after. They
                    // were set waiting as it was welcomed, before any frame
                    // of it was read, so a word it said before this was
                    // taken is never waited on again.
                    // So are the calls its threads made between turns: a
                    // node started again has nobody waiting for them, and
                    // has nothing to say of those threads either.
                    let resting: std::collections::HashSet<ThreadId> = self.tools.ops().resting().into_iter().filter(|thread| self.transcripts.view(thread).is_some_and(|view| view.held_by(&node))).collect();
                    let word_conn = await_word_conn.or((!resting.is_empty()).then_some(conn));
                    if resting.is_empty() {
                        self.resting_unsaid.remove(&node);
                    } else {
                        self.resting_unsaid.insert(node.clone(), (conn, resting));
                    }
                    if let Some(connection) = word_conn {
                        if self.outbox.connection(&node) == Some(connection) {
                            let wait = WORD_SETTLE.min(Duration::from_millis(self.config.node_away_ms));
                            self.later(wait, Msg::WordDue { node: node.clone(), connection });
                        }
                    }
                    // Its Antigravity's lease as the hub has it out is sent
                    // again (one leased again while it went may never have
                    // reached it); one that lapsed, or soon will, while it
                    // was away is leased again now, not at the next minute,
                    // so its threads never start on a lapsed token.
                    let back = self.grants.node_up(&node, self.clock.now());
                    let lease_back = back.grant.is_some();
                    if let Some(grant) = back.grant {
                        self.transcripts.send_after(&node, &HubFrame::Grant(grant));
                    }
                    if back.renew_due {
                        self.grants.sweep_now();
                    }
                    // Back to a hub that holds no lease of its (the hub
                    // restarted: what is out is held in memory only) with an
                    // Antigravity thread on it running or run lately: a
                    // lease is leased for it off this loop, so the upkeep
                    // keeps it up and the node's harness never meets a
                    // lapsed token before its next turn.
                    if !lease_back && !back.renew_due && self.grants.leases_antigravity() && !self.grants.lease_out(&node) {
                        let is_sandbox = self.outbox.is_sandbox_link(&node);
                        let candidates = lease_rehydration_candidates(live.as_deref(), &self.transcripts.threads_on(&node), is_sandbox, self.clock.now());
                        if !candidates.is_empty() {
                            self.rehydrate_lease(&node, candidates.into_iter().map(|(thread, last_turn)| (thread, Some(last_turn))).collect());
                        }
                    }
                    if speaks.holds_background {
                        self.holds_background_nodes.insert(node.clone());
                    } else {
                        self.holds_background_nodes.remove(&node);
                    }
                    if speaks.computer_use {
                        self.computer_use.insert(node.clone());
                        // What the member asked while it was away, now, on
                        // this very connection: from the first it does not
                        // take (gone or replaced since), kept on, in order,
                        // for the next.
                        let mut left = Vec::new();
                        for (n, control) in self.cua_pending.remove(&node).unwrap_or_default().into_iter().enumerate() {
                            let order = pill_proto::wire::CuaOrder { id: format!("cua:{node}:back:{}:{n}", crate::now_ms()), control: control.clone() };
                            if !left.is_empty() || !self.outbox.send_on(&node, conn, &HubFrame::Cua(order)) {
                                left.push(control);
                            }
                        }
                        if !left.is_empty() {
                            self.cua_pending.insert(node.clone(), left);
                        }
                    } else {
                        self.computer_use.remove(&node);
                    }
                    // Back, it may still run what a contact may run on no
                    // machine any more: kept up while it, or this hub, was
                    // away, or begun before the hub held them to it.
                    self.settle_host_ends(&node).await;
                    self.end_exposed_sessions(Some(&node)).await;
                    // A turn recorded as over while this node was away is
                    // stopped there, if it is still going: before anything
                    // new is sent to it.
                    for (thread, turn) in self.transcripts.cut_on(&node) {
                        let id = format!("interrupt:{thread}:away:{turn}");
                        self.transcripts.send_after(&node, &HubFrame::Interrupt(ThreadOrder { id, thread }));
                    }
                    // Every turn it held is settled against what it says
                    // is live: one it no longer has was cut. One handed on
                    // this very connection (after it was put in the outbox,
                    // before this was taken) is not among what it said, and
                    // is never cut for it; nor is one it ran while it was
                    // away and has said the start of since.
                    let mut sub = health.enter("msg:node_up:settle", None);
                    if let Some(live) = &live {
                        built_on_heap(|| self.settle(&node, conn, live, &open)).await;
                    } else {
                        built_on_heap(|| self.recover_pending(&node, 0)).await;
                    }
                    // What could not be said of its threads' consults while
                    // it was away is said now; one nobody runs any longer is
                    // settled a little after.
                    self.tools.consults().node_up(&node);
                    // And of its threads' questions to each other.
                    self.tools.peer_entries().node_up(&node);
                    // What the record accepted for its turns while it was
                    // away, in order, before anything new. A node that does
                    // not say what is live is taken to have no live turn.
                    sub.switch("msg:node_up:send_kept");
                    Box::pin(self.send_kept(&node, conn, live.as_deref().unwrap_or_default(), &open)).await;
                    // What its threads' slots drained when it went for good
                    // is said lost there (Review 2 P2-8b): once it has said
                    // which it still has, where it keeps slots draining.
                    self.lost_drains_node_up(&node);
                    // Whatever could not start for want of a node may try
                    // again; never a thread its harness's watch waits to
                    // resume (a node back mid-outage sends nothing into it).
                    // Nor one refused for where its target says it runs,
                    // in a way no node coming back changes.
                    // Nor one parked for its sandbox (its provider paused,
                    // full or down), unless what came back is that very
                    // sandbox's link or what runs it: another thread's
                    // sandbox connecting never cuts its backoff short
                    // (#48008).
                    // Nor one behind a cut turn still to be taken up, in a
                    // sandbox or on a machine, unless what came back is what
                    // ran it: that turn's carry-on was queued ahead of it
                    // just above, and goes first.
                    // Nor one whose sandbox could not be started, for a
                    // reason not known to pass, unless what came back is
                    // that sandbox's link or what runs it: tried again at
                    // each node of the workspace coming up, it would fail
                    // each time, without end.
                    // Nor one refused for what its thread runs on: no node
                    // coming back names it a harness, or a model it may run.
                    let cut = Box::pin(self.refused_for_cut_recovery()).await;
                    let watch = &self.limit_watch;
                    let placed = &self.placement_refused;
                    let parked = &self.sandbox_parked;
                    // Nor one its worker's fence left queued: no node coming
                    // back gives it its claim again.
                    let fenced = &self.fenced_refused;
                    let unstarted = &self.sandbox_start_refused;
                    let runs = &self.runs_refused;
                    let (transcripts, links) = (&self.transcripts, self.sandbox_links.as_deref());
                    self.refused.retain(|thread, head| {
                        watch.is_watching(thread)
                            || placed.get(thread) == Some(head)
                            || fenced.get(thread) == Some(head)
                            || runs.get(thread).is_some_and(|runs| runs.head == *head)
                            || ((parked.get(thread) == Some(head) || unstarted.get(thread) == Some(head) || cut.contains(thread)) && !runs_thread(transcripts, links, thread, &node))
                    });
                    let refused = &self.refused;
                    self.placement_refused.retain(|thread, head| refused.get(thread) == Some(head));
                    self.sandbox_parked.retain(|thread, head| refused.get(thread) == Some(head));
                    self.fenced_refused.retain(|thread, head| refused.get(thread) == Some(head));
                    self.sandbox_start_refused.retain(|thread, head| refused.get(thread) == Some(head));
                    self.runs_refused.retain(|thread, runs| refused.get(thread) == Some(&runs.head));
                    // Its threads are looked at now, settled and sent what
                    // was kept above first (Track C), a slice at a time
                    // ([`Runner::request_reconcile`]): only those still on
                    // this connection, its own look. What it does after
                    // (admissions held for the record asked for, asks
                    // answered meanwhile told, its folders of past
                    // sessions, an earlier hub's handoff entries closed) is
                    // done once that reconcile is, in that order
                    // ([`NodeUpTail`]).
                    sub.switch("msg:node_up:reconcile");
                    let tail = NodeUpTail { node: node.clone(), conn, cross_harness: speaks.cross_harness };
                    self.request_reconcile(ReconcileScope::of(Some(node), Some(conn)), Some(tail)).await;
                }
                Msg::SlotDrained { node, frame } => Box::pin(self.on_slot_drained(&node, frame)).await,
                Msg::DrainingSlots { node, frame } => self.on_draining_slots(&node, frame),
                // Of a thread that node holds alone.
                Msg::PreviewsMade { node, frame } => {
                    if self.transcripts.view(&frame.thread).is_some_and(|view| view.held_by(&node)) {
                        if let Some(held) = self.inline_spent.get_mut(&frame.thread) {
                            held.made(&frame.id, &frame.made);
                        }
                    }
                }
                Msg::LeasesLapse { thread } => self.on_leases_lapse(&thread),
                Msg::LostDrainsDue { node } => {
                    if self.outbox.connected(&node) {
                        self.say_lost_drains_on(&node);
                    }
                }
                Msg::NodeDown { node, at } => {
                    // Gone: no longer held as closing (whatever it is handed
                    // waits for it to be back), and what it said is live on
                    // the connection that ended says nothing more (Track C).
                    // Not for a stale connection's end while a newer one is
                    // up: that one's hold and word stand.
                    if !self.outbox.connected(&node) {
                        self.closing_nodes.remove(&node);
                        self.back_live.remove(&node);
                        self.resting_unsaid.remove(&node);
                        self.up_on.remove(&node);
                        self.spoken_on.remove(&node);
                        self.chunked.orphan_sweeps.remove(&node);
                        // What it said its threads run or hold is kept
                        // served for now: a link that drops for a moment
                        // leaves their harness working there, asking the
                        // model with their tokens. It is let go when the
                        // node has been away as long as it may
                        // ([`Runner::on_away`]), or, back, when it says
                        // again what it holds (`Msg::WordDue`).
                        // Its lease is not leased again while it is away.
                        self.grants.node_down(&node);
                        self.draining_nodes.remove(&node);
                        self.compactions_lost_on(&node);
                        self.computer_use.remove(&node);
                        self.holds_background_nodes.remove(&node);
                        self.sources_offline(&node, at).await;
                        self.away.insert(node.clone(), at);
                        let wait = Duration::from_millis(self.config.node_away_ms);
                        self.later(wait, Msg::AwayCheck { node, since: at });
                        Box::pin(self.look_again_for_room()).await;
                    }
                }
                Msg::NodeStopping { node } => {
                    let since = tokio::time::Instant::now();
                    self.closing_nodes.insert(node.clone(), (since, false));
                    self.later(CLOSING_TTL, Msg::ClosingDue { node, since });
                }
                Msg::ClosingDue { node, since } => {
                    // Still the same closing, held its whole time: let go,
                    // and what waited on it handed now (a node still
                    // connected never went; one gone waits to be back).
                    if self.closing_nodes.get(&node).is_some_and(|(at, _)| *at == since) {
                        self.closing_nodes.remove(&node);
                        eprintln!("pill-hub: node {node} the hub was stopping is held as closing no longer ({}s passed); its threads are looked at again", CLOSING_TTL.as_secs());
                        // Its own look only while it stays on the connection
                        // it has now: one newer by the time a slice reaches
                        // its threads is that one's own `NodeUp`'s.
                        let conn = self.outbox.connection(&node);
                        self.request_reconcile(ReconcileScope::of(Some(node), conn), None).await;
                    }
                }
                Msg::AwayCheck { node, since } => built_on_heap(|| self.on_away(node, since)).await,
                Msg::WordDue { node, connection } => self.on_word_due(&node, connection),
                Msg::NoNodeCheck { thread, since } => built_on_heap(|| self.on_no_node(thread, since)).await,
                Msg::PlaceAgain { thread } => Box::pin(self.place_again(vec![thread])).await,
                Msg::LookAgain { thread } => Box::pin(self.dispatch(&thread, None, false)).await,
                Msg::Applied { node, applied } => Box::pin(self.on_applied(&node, applied)).await,
                Msg::State { node, conn, frame } => {
                    let known = self.transcripts.view(&frame.thread);
                    let holder = known.as_ref().is_some_and(|view| view.held_by(&node));
                    let first_word = conn.filter(|conn| holder && frame.state != wire::LiveState::Running && self.note_spoken(&node, *conn, &frame.thread));
                    if holder {
                        let seq = self.node_seq.entry(frame.thread.clone()).or_default();
                        *seq = (*seq).max(frame.last_seq);
                    }
                    if holder && known.as_ref().is_some_and(|view| view.live != Some(frame.state)) {
                        self.transcripts.set(&frame.thread, Meta::Live(frame.state));
                    }
                    if let Some(conn) = first_word {
                        self.first_word_of(&node, conn, &frame.thread);
                    }
                    // A turn its node runs, or work its harness holds in the
                    // background (subagents, commands that wake it), asks
                    // models with the thread's token, whether or not the
                    // record has a turn open: kept served while it lasts.
                    // That was taken as the frame was read
                    // ([`crate::tokens::Tokens::note_node_state`]), never
                    // waiting here behind the record: nothing of the token is
                    // set again from this frame, which a newer one may have
                    // overtaken already.
                    if holder {
                        // Background work that drained without closing what
                        // it asked leaves nobody to hear an answer: what it
                        // asked is withdrawn, unless the thread is still live
                        // (a turn the record runs).
                        if !self.tokens.holds_work(&frame.thread) && self.asks.values().any(|asker| asker == &frame.thread) && self.live_for_ask(&frame.thread).await.is_none() {
                            self.asks_of_ended_turn(&frame.thread).await;
                        }
                        // Model work its harness holds with no turn running,
                        // on a node the hub holds no Antigravity lease of
                        // (the hub restarted, and the node, a cloud
                        // sandbox's link above all, came back with no turn
                        // live or open to lease for:
                        // [`lease_rehydration_candidates`]): a lease is
                        // leased for it now, as for a turn open, so that
                        // work never meets a lapsed token. Nothing where one
                        // is out, was taken back since the node was welcomed
                        // (idle, a refused turn), is being leased already, or
                        // the broker's last failure to lease one asked a wait
                        // not over yet ([`crate::grants::Grants::may_rehydrate`],
                        // looked at before anything is read of the record);
                        // nor where a turn is handed the node, or leased for
                        // it, or the thread's turn waits for its sandbox to
                        // be made ready (`waiting` with `sandbox_said`,
                        // until `Msg::SandboxReady`: the woken sandbox's word
                        // can come first), each of which leases for itself. A
                        // wait stopped or over holds nothing back, whatever
                        // was last said of its sandbox. Its idle bound counts
                        // from the thread's last turn, never from this frame:
                        // a thread idle past it stays unleased until a turn
                        // runs ([`Runner::rehydrate_lease`]). Which threads run
                        // on Antigravity is read from the record, past those
                        // known to run another harness.
                        if frame.holds_work
                            && self.grants.leases_antigravity()
                            && self.grants.may_rehydrate(&node, self.clock.now())
                            && !self.node_has_turn(&node)
                            && !(self.waiting.contains_key(&frame.thread) && self.sandbox_said.contains_key(&frame.thread))
                            && !self.transcripts.runs_on_harness(&frame.thread).is_some_and(|harness| pill_proto::api::harness_id(&harness) != "antigravity")
                        {
                            self.rehydrate_lease(&node, vec![(frame.thread.clone(), None)]);
                        }
                        // Auto-settle's own word: any background work (shells
                        // and commands left running too, which the token above
                        // never counts). A node from before `holds_background`
                        // never says it: a thread with a process there may hold
                        // some, so it is held until that node is updated.
                        let holds_background = if self.holds_background_nodes.contains(&node) { frame.holds_background } else { frame.state != wire::LiveState::Asleep };
                        // Whoever made its calls between turns may still
                        // wait there: they are not let go of for its node
                        // having come back.
                        if frame.state == wire::LiveState::Running || frame.holds_work || holds_background {
                            if let Some((_, resting)) = self.resting_unsaid.get_mut(&node) {
                                resting.remove(&frame.thread);
                            }
                        }
                        // Work a node that keeps slots draining can leave
                        // draining (NH-3): a move over it is never held. Save
                        // in the node's Isolated VM, where one harness runs at
                        // a time and the node refuses to leave one draining:
                        // that move waits for the work.
                        let drains = self.draining_nodes.contains(&node) && !self.sent_to_vm_of(&frame.thread, &node) && self.transcripts.runs_on_harness(&frame.thread).is_some_and(|harness| pill_proto::wire::drain_caps(&harness).can_drain());
                        // Its work done as the node runs a turn the record
                        // has not started yet (a wake of its own work): told
                        // once that turn starts, or a grace after its node
                        // is at rest again ([`Runner::holds_work_clear_deferred`]).
                        //
                        // Running, holding none: always deferred. What the
                        // hub's list shows of the thread may lag what its
                        // node said (a piece is written after the frame
                        // that follows it is read; a node says its states
                        // before its pieces), so whether the turn it runs
                        // is the record's is never read from it: the turn's
                        // start, or a grace once its node is at rest, tells.
                        let clearing = !holds_background && self.holds_work.contains_key(&frame.thread);
                        // At rest with pieces it said not yet written here
                        // (its list behind its word, or written pieces not
                        // yet read): a woken turn's may be among them.
                        let behind = !known.as_ref().is_some_and(|view| self.holds_all(&frame.thread, view)) || self.transcripts.unwritten(&frame.thread);
                        if clearing && frame.state == wire::LiveState::Running {
                            self.holds_work_clear_deferred.insert(frame.thread.clone(), ClearDefer::Running);
                        } else if clearing && matches!(self.holds_work_clear_deferred.get(&frame.thread), Some(ClearDefer::Grace { .. })) {
                            // At rest again, said again: the grace armed
                            // already runs on; neither it, its wait for
                            // pieces behind nor what its last look found
                            // is ever changed by each word.
                        } else if clearing && (self.holds_work_clear_deferred.contains_key(&frame.thread) || self.delegation_probing(&frame.thread) || behind || self.refused_begun.contains_key(&frame.thread)) {
                            // At rest after running a turn the record has
                            // not started, while its last end is probed, or
                            // with its pieces behind: that turn's start may
                            // still be on its way. Or with a turn the hub
                            // refused there not known over: told now, the
                            // record would let the thread in before its end
                            // is in (#48821 M1).
                            self.holds_work_clear_seq += 1;
                            let token = self.holds_work_clear_seq;
                            let now = tokio::time::Instant::now();
                            let grace = ClearDefer::Grace { token, behind_until: now + HOLD_CLEAR_BEHIND_MAX, refused_until: now + HOLD_CLEAR_REFUSED_MAX, settled_at: None };
                            self.holds_work_clear_deferred.insert(frame.thread.clone(), grace);
                            self.later(HOLD_CLEAR_GRACE, Msg::HoldsWorkClearDue { thread: frame.thread.clone(), token });
                        } else {
                            self.holds_work_clear_deferred.remove(&frame.thread);
                            self.tell_holds_work(&frame.thread, holds_background, drains, &format!("{}", frame.at)).await;
                        }
                        // At rest: a turn the hub refused it, left with no end
                        // with all it gave written, is over with no end to come
                        // (#48821 M1); one shown ended waits for its end mark,
                        // and one whose end was taken, for all it gave.
                        if frame.state != wire::LiveState::Running && self.refused_begun.contains_key(&frame.thread) {
                            Box::pin(self.refused_turn_rests(&frame.thread)).await;
                        }
                    }
                }
                Msg::Quiet { node, frame } => Box::pin(self.on_quiet(node, frame)).await,
                Msg::QuietDecided { thread, turn, stuck, decided } => Box::pin(self.on_quiet_decided(thread, turn, stuck, decided)).await,
                Msg::ActionJudged { thread, ask, detail, judged } => Box::pin(self.on_action_judged(thread, ask, detail, judged)).await,
                Msg::Helper { node, of_link, frame } => Box::pin(self.on_helper(node, of_link, frame)).await,
                Msg::AskerCheck { node, frame } => built_on_heap(|| self.on_asker_check(node, frame)).await,
                Msg::HelperWithdrawn { node, frame } => built_on_heap(|| self.on_helper_withdrawn(node, frame)).await,
                Msg::HeldReturned { node, thread, messages, host } => built_on_heap(|| self.on_held_returned(node, thread, messages, host)).await,
                Msg::Gap { node: _, thread, at } => {
                    let text = format!(
                        "Piece {at} of thread {thread} never reached the hub and its node no longer holds it. The thread's list stops before it."
                    );
                    self.notice(text, format!("gap:{thread}:{at}"), Some(&thread)).await;
                }
                Msg::Pause { entered, release } => {
                    let _ = entered.send(());
                    let _ = release.await;
                }
                Msg::Settle(done) => {
                    // A turn-end probe still running, a turn being prepared,
                    // or a reconcile, a stale sweep or a connected node's
                    // sweep of handoffs left running under way a slice at a
                    // time: what was told before this is handled once it is
                    // done.
                    self.stop_orphan_sweeps_cut_off();
                    if self.delegation_busy() || self.reconcile_in_flight() || self.stale_sweep_in_flight() || self.orphan_sweep_in_flight() || !self.chunked.preps.flight.is_empty() {
                        self.later(Duration::from_millis(5), Msg::Settle(done));
                    } else {
                        let _ = done.send(());
                    }
                }
                Msg::SourceState { node, conn, frame } => Box::pin(self.on_source_state(node, conn, frame)).await,
                Msg::SourceIngested { node, source } => {
                    self.ingest_due.0.insert((node, source));
                    if !self.ingest_due.1 {
                        self.ingest_due.1 = true;
                        self.later(INGESTED_EVERY, Msg::IngestedDue);
                    }
                }
                Msg::IngestedDue => {
                    self.ingest_due.1 = false;
                    for (node, source) in std::mem::take(&mut self.ingest_due.0) {
                        Box::pin(self.on_source_ingested(node, source)).await;
                    }
                }
                Msg::PeerFallback(fallback) => Box::pin(self.peer_fallback(fallback)).await,
                Msg::Progress => {
                    Box::pin(self.wake_gateway_holds()).await;
                    Box::pin(self.progress()).await;
                    self.later(progress_every, Msg::Progress);
                }
                // Taken a slice at a time; the next is armed once it is done.
                Msg::StaleSweep => Box::pin(self.start_stale_sweep()).await,
                Msg::StaleSweepStep { generation } => Box::pin(self.stale_sweep_step(generation)).await,
                // A node already gone as the hub started, and never back, is
                // let go as any node that goes is: its turns never hold their
                // rooms for good. Only once nodes may dial in, never while
                // the hub's start still kept them out.
                Msg::NodesListening => Box::pin(self.away_at_start()).await,
                Msg::ReconcileStep { generation } => Box::pin(self.reconcile_step(generation)).await,
                Msg::OrphanHandoffsSwept { node, conn, generation, looked, last } => self.on_orphan_handoffs_swept(&node, conn, generation, looked, last),
                Msg::OrphanSweepDue { node, conn, generation } => self.on_orphan_sweep_due(&node, conn, generation),
                #[cfg(test)]
                Msg::Reconcile { node, conn } => self.request_reconcile(ReconcileScope::of(node, conn), None).await,
                #[cfg(test)]
                Msg::ChunkedProbe(answer) => {
                    let _ = answer.send(self.chunked_probe());
                }
                #[cfg(test)]
                Msg::SweepIdle { row, answer } => {
                    let id = row.id.clone();
                    Box::pin(self.sweep_idle_thread(*row)).await;
                    let _ = answer.send(self.swept_idle.get(&id).cloned());
                }
                #[cfg(test)]
                Msg::SweepOrphans { thread, handing, answer } => {
                    let link = handing.as_ref().and_then(|node| self.outbox.link(node));
                    Box::pin(self.sweep_orphan_handoffs(&thread, handing.as_ref().zip(link))).await;
                    let _ = answer.send(());
                }
                #[cfg(test)]
                Msg::PutBackBeforeDispatch { thread, harness, answer } => {
                    let held = Box::pin(self.put_back_before_dispatch(&thread, "m-1", &harness)).await;
                    let _ = answer.send(held);
                }
                #[cfg(test)]
                Msg::PrepProbe(answer) => {
                    let _ = answer.send(self.chunked.preps.probe());
                }
                #[cfg(test)]
                Msg::StartedProbe { thread, answer } => {
                    let _ = answer.send(self.started_turn.get(&thread).map(|(turn, seq, _)| (turn.clone(), *seq)));
                }
                #[cfg(test)]
                Msg::HeldProbe { thread, answer } => {
                    let _ = answer.send(self.signin_held.get(&thread).map_or(0, |held| held.attempts));
                }
                #[cfg(test)]
                Msg::LeaseWaits { node, threads } => {
                    self.leasing.insert(node, threads.into_iter().map(|(thread, message)| (thread, message, "antigravity".to_owned())).collect());
                }
                Msg::Gathered { thread, message } => {
                    // A timer armed for a head no longer gathering (started,
                    // cancelled, or asked for at once since) does nothing.
                    let current = match self.gathering.get_mut(&thread) {
                        Some((head, ready)) if *head == message => {
                            *ready = true;
                            true
                        }
                        _ => false,
                    };
                    if current {
                        built_on_heap(|| self.want(&thread)).await;
                    }
                }
                Msg::Retry { thread, seq } => built_on_heap(|| self.on_retry(thread, seq, false)).await,
                Msg::Wake { thread, seq } => built_on_heap(|| self.on_retry(thread, seq, true)).await,
                Msg::Leased { node, request, result } => Box::pin(self.on_leased(node, request, result)).await,
                Msg::LeaseRetry { thread, message } => Box::pin(self.on_lease_retry(thread, message)).await,
                Msg::SigninRetry { thread, message } => Box::pin(self.on_signin_retry(thread, message)).await,
                Msg::WantRetry { thread, message, generation } => Box::pin(self.on_want_retry(thread, message, generation)).await,
                Msg::HandoffBrief { thread, key, brief } => Box::pin(self.on_handoff_brief(thread, key, brief)).await,
                Msg::GhostCheck { thread, since } => built_on_heap(|| self.on_ghost_check(thread, since)).await,
                Msg::StopCheck { thread, turn, started_seq } => Box::pin(self.on_stop_check(thread, turn, started_seq)).await,
                Msg::RefusedTurnCheck { thread, started, seq, token } => Box::pin(self.on_refused_turn_check(thread, started, seq, token)).await,
                Msg::RewindEnded { thread, applied } => built_on_heap(|| self.on_rewind_ended(thread, applied)).await,
                Msg::HoldsWorkClearDue { thread, token } => Box::pin(self.on_holds_work_clear_due(thread, token)).await,
                Msg::LimitWatch { harness, generation, periodic, back } => built_on_heap(|| self.on_limit_watch(harness, generation, periodic, back)).await,
                Msg::LimitProbe { harness, generation, node, model, request, result } => built_on_heap(|| self.on_limit_probe(harness, generation, node, model, request, result)).await,
                Msg::LimitResume { thread, epoch } => built_on_heap(|| self.on_limit_resume(thread, epoch)).await,
                Msg::ResumeDue { thread, epoch } => built_on_heap(|| self.on_resume_due(thread, epoch)).await,
                Msg::ParkedWake { thread, wakes } => built_on_heap(|| self.wake_parked(&thread, wakes)).await,
                Msg::SandboxReady { thread } => Box::pin(self.dispatch(&thread, None, false)).await,
                Msg::SandboxStatus { thread, status } => self.on_sandbox_status(&thread, status).await,
                Msg::SandboxFailed { thread, wake, why } => built_on_heap(|| self.on_sandbox_failed(thread, wake, why)).await,
                Msg::SandboxFull { thread, wake, provider, limits, why } => Box::pin(self.on_sandbox_full(thread, wake, provider, limits, why)).await,
                Msg::LinkGone { thread } => self.tools.ops().node_gone(&thread),
                // As a node that stays away: the turn's end, should its
                // sandbox still send one, is this turn's alone, and the
                // thread takes its next message in a fresh sandbox.
                Msg::SandboxGone { thread, turn, link, why } => {
                    let mut view = self.transcripts.view(&thread).unwrap_or_default();
                    // What the hub holds of the thread's turn is the gone
                    // link's while no other link has taken the thread since:
                    // a turn open on a newer one is never settled here.
                    let views_link = view.link.as_ref().is_none_or(|on| on == &link);
                    // A compaction of the hub's own open there is gone with
                    // it, and is no failed turn of the thread's.
                    if views_link && view.turn_open && Box::pin(self.compaction_lost_or_unread(&link, &thread, &view)).await != LostCompaction::Not {
                        view = self.transcripts.view(&thread).unwrap_or_default();
                    }
                    let row = self.thread(&thread).await;
                    // A newer turn took over in the record since: it is not
                    // this one's to end. A turn still held open on the gone
                    // link is settled all the same, so the thread is never
                    // left busy with no link to end it.
                    if turn.is_some() && row.as_ref().and_then(|row| row.turn.as_ref()) != turn.as_ref() {
                        if views_link && view.turn_open {
                            self.transcripts.set(&thread, Meta::Cut(view.started_seq));
                            self.busy.remove(&thread);
                            self.handed.remove(&thread);
                            self.transcripts.set(&thread, Meta::Outcome { outcome: TurnOutcome::Failed, error: Some(why.clone()) });
                        }
                        continue;
                    }
                    // Stopped by a member, and never begun there: over as
                    // any such stop, its message never run after it.
                    if let Some(row) = row.as_ref().filter(|row| views_link && !view.turn_open && self.is_user_stopped(&thread, row.turn.as_ref())) {
                        if Box::pin(self.settle_stop_unbegun(row)).await {
                            continue;
                        }
                    }
                    let running = row.is_some_and(|row| row.state == ThreadState::Running);
                    if views_link && (view.turn_open || running) {
                        if view.turn_open {
                            self.transcripts.set(&thread, Meta::Cut(view.started_seq));
                        } else {
                            self.transcripts.set(&thread, Meta::Sent(String::new()));
                        }
                        self.busy.remove(&thread);
                        self.handed.remove(&thread);
                        self.transcripts.set(&thread, Meta::Outcome { outcome: TurnOutcome::Failed, error: Some(why.clone()) });
                    }
                    if running {
                        let id = format!("turn-ended:{thread}:sandbox-gone:{}", self.record.revision());
                        Box::pin(self.end_turn_of(&thread, turn, id, HowEnded::Failed, Some(why))).await;
                    }
                }
            }
        }
    }

    /// Leases `node` an Antigravity lease, off this loop, where one of
    /// `candidates` runs on Antigravity, as the record says, with the model
    /// its turn would lease with ([`rehydration_model`]) and its last turn
    /// as the upkeep's idle bound counts it; the node is sent the grant
    /// ([`crate::grants::Grants::rehydrate_node_lease`]). Each candidate's
    /// last turn is as [`lease_rehydration_candidates`] gives it, or, where
    /// none is given (a node saying it holds work, [`Msg::State`]), when
    /// the thread last ran as the hub has it, never later than now
    /// (#44174 Review 1 P2-2): one that ran nothing within
    /// [`crate::grants::KEEP_AFTER_TURN_MS`] (its lease idle past the
    /// upkeep's bound, taken back or never leased) is left out, so neither
    /// a reconnect nor a restart leases it again until a turn runs.
    fn rehydrate_lease(&self, node: &NodeId, candidates: Vec<(ThreadId, Option<Millis>)>) {
        let now = self.clock.now();
        let candidates: Vec<(ThreadId, Millis)> = candidates
            .into_iter()
            .filter_map(|(thread, last_turn)| {
                let last_turn = match last_turn {
                    Some(at) => at,
                    None => self.transcripts.view(&thread)?.last_at?.min(now),
                };
                (now - last_turn <= crate::grants::KEEP_AFTER_TURN_MS).then_some((thread, last_turn))
            })
            .collect();
        if candidates.is_empty() {
            return;
        }
        let (grants, record, transcripts, clock) = (self.grants.clone(), self.record.clone(), self.transcripts.clone(), self.clock.clone());
        let default_harness = self.config.harness.clone();
        let node = node.clone();
        tokio::spawn(async move {
            let read = record
                .read_fast(move |store| {
                    let workspace = store.find::<Workspace>(WORKSPACE_KEY)?;
                    let routing = workspace.as_ref().map(|w| w.routing.clone()).unwrap_or_default();
                    let accounts = store.all::<pill_proto::Account>()?;
                    let mut found = None;
                    for (id, last_turn) in &candidates {
                        let Some(row) = store.find::<Thread>(id.as_str())? else { continue };
                        if !runs_antigravity(&row, default_harness.as_deref()) {
                            continue;
                        }
                        let role = match &row.role {
                            Some(role) => store.find::<Role>(role.as_str())?,
                            None => None,
                        };
                        let model_row = match &row.model {
                            Some(name) => store.find::<pill_proto::Model>(name)?,
                            None => None,
                        };
                        let on_account = pill_proto::api::harness_auth("antigravity", &routing, &accounts).account().and_then(|name| accounts.iter().find(|a| a.name == name));
                        found = Some((rehydration_model(&row, role.as_ref(), workspace.as_ref(), model_row.as_ref(), on_account), *last_turn));
                        break;
                    }
                    Ok(found.map(|(model, last_turn)| (model, last_turn, routing, accounts)))
                })
                .await;
            let Ok(Some((model, last_turn, routing, accounts))) = read else { return };
            if let Some(grant) = grants.rehydrate_node_lease(&node, &routing, &accounts, model.as_deref(), last_turn, clock.now()).await {
                transcripts.send_after(&node, &HubFrame::Grant(grant));
            }
        });
    }

    /// Whether a turn is handed `node` and not ended, or waits on a lease
    /// asked for it: that turn leases the node's lease itself.
    fn node_has_turn(&self, node: &NodeId) -> bool {
        self.busy.values().any(|on| on == node) || self.handed.values().any(|(on, ..)| on == node) || self.leasing.get(node).is_some_and(|waiting| !waiting.is_empty())
    }

    fn later(&self, after: Duration, msg: Msg) {
        let tx = self.tx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(after).await;
            let _ = tx.send(msg);
        });
    }

    /// A deferred word that `thread`'s background work is done waited out
    /// its grace ([`HOLD_CLEAR_GRACE`]) with no woken turn started: told
    /// once nothing is left to wait for, unless a newer word or a start
    /// came first (`token` stale).
    ///
    /// Looked at again every [`HOLD_CLEAR_PROBED_AGAIN`] while its last end
    /// is still probed or pieces its node sent are still being written here
    /// (both end soon by themselves), or while the hub does not hold every
    /// piece its node said it wrote (`!holds_all`, as a backlog sent again
    /// after a reconnect), that one only until the grace's `behind_until`
    /// ([`HOLD_CLEAR_BEHIND_MAX`]), so a piece that never comes does not
    /// hold the thread for good.
    ///
    /// And looked at again, less often, while the thread waits in the queue
    /// for the end of a turn the hub refused its node
    /// ([`Runner::clear_waits_for_refused_turn`]): the word that the work is
    /// done has the record weigh the queue, which would let the thread in
    /// before that end is in. Once it is, [`Runner::reweigh_after_refusal`]
    /// has the queue weighed, and a turn let in tells this word as it starts.
    ///
    /// A look that finds nothing left to wait for may itself have been
    /// queued ahead of the mark of a piece it sees written, so it tells
    /// nothing yet: one more look, [`HOLD_CLEAR_PROBED_AGAIN`] later and so
    /// behind that mark, confirms it ([`next_clear_check`]).
    ///
    /// Its command's id names the time it is told as well as its token,
    /// which starts again with each run of the hub: an id repeated from an
    /// earlier run would be answered as that run's, and clear nothing.
    async fn on_holds_work_clear_due(&mut self, thread: ThreadId, token: u64) {
        let (behind_until, mut refused_until, settled_at) = match self.holds_work_clear_deferred.get(&thread) {
            Some(&ClearDefer::Grace { token: active, behind_until, refused_until, settled_at }) if active == token => (behind_until, refused_until, settled_at),
            _ => return,
        };
        // Whether pieces are still being written is read before the list is:
        // one written in between is then seen in it, never missed by both.
        let unwritten = self.transcripts.unwritten(&thread);
        let view = self.transcripts.view(&thread);
        let seq_behind = view.as_ref().is_some_and(|view| !self.holds_all(&thread, view));
        let now = tokio::time::Instant::now();
        // Its node away, that turn's end comes only once it is back: the
        // wait for it counts from then.
        if view.as_ref().and_then(|view| view.runner()).is_some_and(|node| self.away.contains_key(&node)) {
            refused_until = now + HOLD_CLEAR_REFUSED_MAX;
        }
        let settling = should_wait_holds_work_clear(self.delegation_probing(&thread), unwritten, seq_behind, now, behind_until);
        let refused = !settling && now < refused_until && self.clear_waits_for_refused_turn(&thread, view.as_ref()).await;
        if let ClearCheck::Again { settled_at } = next_clear_check(settling || refused, settled_at, view.map_or(0, |view| view.last_seq)) {
            self.holds_work_clear_deferred.insert(thread.clone(), ClearDefer::Grace { token, behind_until, refused_until, settled_at });
            let again = if refused { HOLD_CLEAR_REFUSED_AGAIN } else { HOLD_CLEAR_PROBED_AGAIN };
            self.later(again, Msg::HoldsWorkClearDue { thread, token });
            return;
        }
        self.holds_work_clear_deferred.remove(&thread);
        self.tell_holds_work(&thread, false, false, &format!("clear-grace:{}:{token}", self.clock.now())).await;
    }

    /// Whether the word that `thread`'s background work is done waits for
    /// the end of a turn the hub refused its node
    /// ([`Runner::refused_begun`]): only while the thread waits in the queue,
    /// which that word has weighed (one whose wait was cancelled is let in
    /// nowhere by it), and never where its list stops at a gap, past which
    /// that turn is never known over.
    async fn clear_waits_for_refused_turn(&self, thread: &ThreadId, view: Option<&ThreadView>) -> bool {
        self.refused_begun.contains_key(thread) && !view.is_some_and(lifecycle::stops_at_a_gap) && self.thread(thread).await.is_some_and(|row| row.state == ThreadState::Queued)
    }

    /// Whether a message a line brought waits in `thread`'s queue that its
    /// running turn takes now, steered in (`hub.steer_queued_channels`):
    /// only on a node that keeps a steer whose turn ended before it came
    /// (`durable_steer`), so none is lost.
    async fn steers_waiting_channel_messages(&self, thread: &ThreadId) -> bool {
        let durable = self.transcripts.view(thread).and_then(|view| view.runner()).is_some_and(|node| self.outbox.speaks(&node).durable_steer);
        durable && self.thread(thread).await.is_some_and(|row| pill_record::steers_waiting_channel_messages(&row))
    }

    async fn thread(&self, thread: &ThreadId) -> Option<Thread> {
        self.read_thread(thread).await.ok().flatten()
    }

    /// `thread`'s row, a record that does not answer told apart from a
    /// thread it does not have.
    async fn read_thread(&self, thread: &ThreadId) -> Result<Option<Thread>, crate::record::RecordError> {
        let id = thread.clone();
        self.record.read_fast(move |store| store.find::<Thread>(id.as_str())).await
    }

    /// Whether `thread` runs no turn again: it is archived, or its project
    /// is. None for one that is gone, or whose read failed.
    async fn thread_let_go(&self, thread: &ThreadId) -> Option<bool> {
        let id = thread.clone();
        let read = self.record.read_fast(move |store| match store.find::<Thread>(id.as_str())? {
            Some(row) => Ok::<_, StoreError>(Some(row.state == ThreadState::Archived || store.project_archived(&row)?)),
            None => Ok(None),
        });
        read.await.ok().flatten()
    }

    /// [`queued_helpers_note`] for `thread` as the record stands now: None
    /// when none of its helpers waits in the queue, or the read fails.
    async fn queued_helpers_note(&self, thread: &ThreadId) -> Option<String> {
        let id = thread.clone();
        let helpers = self.record.read_fast(move |store| store.queued_helpers(&id)).await.ok()?;
        queued_helpers_note(&helpers, self.clock.now())
    }

    async fn notice(&self, text: String, key: String, thread: Option<&ThreadId>) {
        let post = Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text, key: Some(key.clone()), project: None, thread: thread.cloned(), supersedes: Vec::new() });
        if let Err(err) = self.record.hub(format!("notice:{key}"), post).await {
            notice_not_posted(&err);
        }
    }

    /// The live threads a batch may have moved seated again
    /// ([`crate::reach::seats_moved`]): every one where it moved what
    /// reaches others, a project's own where only that project's state
    /// did. A task of its own reads them, so the read never holds up this
    /// loop nor the turns it starts; what batches move while it reads is
    /// seated by one more read after, of all they moved together. What it
    /// read comes back to this loop ([`Msg::Reseated`],
    /// [`Runner::reseated`]), so every seat and what the gateway is told of
    /// it happen here, one after another. A read that fails is made again
    /// ([`seat_as_moved`]): what moved is never forgotten. A task that has
    /// gone (it panicked) is started again.
    fn seat_moved(&mut self, moved: crate::reach::Moved) {
        let moved = match &self.seater {
            None => moved,
            Some(seater) => match seater.send(moved) {
                Ok(()) => return,
                Err(mpsc::error::SendError(moved)) => {
                    eprintln!("pill-hub: the task that seats threads again had stopped: started again");
                    moved
                }
            },
        };
        let seater = self.spawn_seater();
        let _ = seater.send(moved);
        self.seater = Some(seater);
    }

    fn spawn_seater(&self) -> mpsc::UnboundedSender<crate::reach::Moved> {
        let (wake, woken) = mpsc::unbounded_channel::<crate::reach::Moved>();
        let (record, tokens) = (self.record.clone(), self.tokens.clone());
        let read = move |moved: crate::reach::Moved| {
            let record = record.clone();
            async move { record.read(move |store| crate::reach::seats_moved(store, &moved)).await }
        };
        tokio::spawn(seat_as_moved(woken, self.tx.clone(), move || tokens.seat_generation(), read));
        wake
    }

    /// Each thread's seat as the seating task read it, kept where no newer
    /// seat was made since, and the gateway told of each one that changed:
    /// on this loop, so it never crosses a seat the loop makes.
    pub(crate) fn reseated(&self, generation: u64, every: Vec<(Thread, crate::reach::SeatReach)>) {
        for row in crate::reach::seat_unless_newer(&self.tokens, every, generation) {
            if let Some(gateway) = &self.gateway {
                gateway.thread_changed(&row, true);
            }
        }
    }

    /// What the gateway is told of every thread, read once at start.
    async fn seats(&self) {
        if let Ok(rows) = self.record.read(crate::reach::seats).await {
            for (row, reach) in rows {
                self.tokens.seat(&row, reach);
            }
        }
    }

    /// A thread's row with what reaches it, as the record stands now.
    async fn thread_reach(&self, thread: &ThreadId) -> Option<(Thread, crate::reach::SeatReach)> {
        let id = thread.clone();
        self.record
            .read_fast(move |store| match store.find::<Thread>(id.as_str())? {
                Some(row) => {
                    let reach = crate::reach::seat_reach(store, &row)?;
                    Ok(Some((row, reach)))
                }
                None => Ok(None),
            })
            .await
            .ok()
            .flatten()
    }

    // ------------------------------------------------------------- the record

    /// Takes up the workspace's pill-router as the record has it now
    /// ([`crate::grants::Grants::reconfigure_pill_router`]).
    async fn pill_router_changed(&self) {
        match self.record.read_fast(|store| Ok(store.find::<Workspace>(WORKSPACE_KEY)?.and_then(|ws| ws.pill_router))).await {
            Ok(pill_router) => self.grants.reconfigure_pill_router(pill_router.as_ref(), Some(self.keys.clone())),
            Err(err) => eprintln!("pill-hub: pill-router's change was not taken up: {err}"),
        }
    }

    /// What the record told: each change taken up. [`AfterBatch::Reconcile`]
    /// when the batch let refusals go and every thread is to be looked at
    /// again, which the caller does once this is done ([`Runner::run`]).
    /// Never return early past the release below: refusals let go with no
    /// reconcile after them leave their threads unlooked at till the next.
    async fn on_events(&mut self, events: Vec<Event>) -> AfterBatch {
        let health = self.health.clone();
        let mut step = health.enter("msg:events:on_events:reseat", None);
        let mut after = AfterBatch::Nothing;
        // The gateway's view of a thread follows its row, and what reaches
        // it: an account added or removed, a reach, a project's compartment,
        // a compartment's seal or a thread's project that changed is worked
        // out again for every live thread, and a project's state for its own
        // threads alone; the gateway is told only of those whose answer
        // changed. Each thread whose row the batch
        // changed is seated on its own as well, so one archived in it is
        // ended though the full reseat leaves archived threads out.
        //
        // A batch that seats nothing (board posts, items, wiki pages) reads
        // nothing. One that moved other threads' seats reads those threads
        // ([`crate::reach::seats_moved`]) on the shared readers; one that
        // only changed some threads' or asks' rows reads those rows by
        // their keys, on the point look-up readers, so it never queues
        // behind the shared queue's long reads.
        //
        // The read of the threads moved is done off this loop
        // ([`Runner::seat_moved`]): a turn the batch started is never
        // held up behind it. The threads the batch named are seated here, on
        // the point look-up readers, as for any batch.
        if crate::reach::needs_reseat(&events) {
            match crate::reach::Moved::of(&events) {
                crate::reach::Moved::Nothing => {}
                moved => self.seat_moved(moved),
            }
            let batch = events.clone();
            let read = self.record.read_fast(move |store| crate::reach::reseat_named(store, &batch)).await;
            if let Ok(reseat) = read {
                for (row, asks) in crate::reach::seat(&self.tokens, reseat) {
                    if let Some(gateway) = &self.gateway {
                        gateway.thread_changed(&row, asks);
                    }
                }
            }
        }
        // A revision a member committed, or notes sent from a Pending Tray,
        // wake the deliverable's thread once, on a task of their own
        // (`crate::deliverables::wake_on_events`).
        crate::deliverables::wake_on_events(&self.record, self.tools.deliverables(), &events);
        step.switch("msg:events:on_events:auth_settings");
        // A saved reset was spent: it is claimed at its provider, once for
        // each spend (the event's number names it).
        // Where no gateway runs, or the handoff is lost, the upkeep finds the
        // spend in the record and claims it all the same.
        for event in events.iter().filter(|e| e.kind == EventKind::AccountResetSpent && e.row.kind == RowKind::Account) {
            let reset_id = event.detail["reset_id"].as_str().unwrap_or_default();
            let left = event.detail["left"].as_u64().map(|n| n as u32);
            match &self.gateway {
                Some(gateway) => gateway.feed().claim_reset(&event.row.id, reset_id, &crate::quota::spend_of(event.seq), left),
                None => eprintln!("pill-hub: the saved reset `{reset_id}` of `{}` was spent while no gateway runs: it is claimed once one does", event.row.id),
            }
        }
        // pill-router connected, changed or disconnected: taken up now, with
        // no restart. Its broker is made again (or let go) where its address,
        // key or on/off changed, and the leases of the one before are taken
        // back at once.
        if events.iter().any(|event| event.kind == pill_proto::EventKind::PillRouterSet) {
            self.pill_router_changed().await;
        }
        // A look at pill-router asked for (a connection, a change, or the
        // member's `pill_router.sync`): the syncer is woken, once however
        // many asked, and keeps what it finds (`hub.pill_router_synced`).
        if events.iter().any(|event| event.kind == pill_proto::EventKind::PillRouterSyncWanted) {
            self.ask_pill_router();
        }
        // pill-router connected, changed, synced, or a model of it turned on
        // or off: the gateway's views of it, and the format each model it
        // routes is served in, follow.
        let pill_router_moved = events.iter().any(|event| matches!(event.kind, pill_proto::EventKind::PillRouterSet | pill_proto::EventKind::PillRouterSynced | pill_proto::EventKind::PillRouterModelSet));
        // An account's row changed: the gateway is sent the accounts as
        // they are now. So it is when a model's or a harness's row changed:
        // what each harness on a provider may run (`withheld`, a model's
        // names win) and which harnesses a provider serves are worked out
        // from them. The gateway sends nothing when the views are the same.
        // The grants out are looked at again at once: a harness moved off its
        // account, or the account removed or signed out, has its grant
        // taken back now rather than at the next minute.
        let auth_changed = events.iter().any(|event| event.row.kind == RowKind::Account || event.kind == pill_proto::EventKind::WorkspaceRoutingSet);
        if auth_changed || pill_router_moved || events.iter().any(gateway_views_changed) {
            if let Some(gateway) = &self.gateway {
                gateway.accounts_changed(&self.record).await;
            }
        }
        if auth_changed {
            self.grants.sweep_now();
        }
        // A harness's auth changed: a turn refused for how its harness was
        // signed in (Antigravity left on API, or its sign-in or API provider
        // switched off and now on again, or one added) may run now, its
        // message still queued. Not on every change of an account's row
        // (limits, a model locked on it, catalogs, a key tried, what is only
        // read of it): only one that can lift a refusal.
        // What a thread runs on changed: a turn refused for having no
        // harness or model to start in (its role named none, nor did it)
        // may start now that its role, the workspace's default model, a
        // model or a harness says one, its message still queued.
        // pill-router answering as it should again after it did not
        // (`recovered`) may lift a refusal too; an answer like the last one,
        // every five minutes, lifts nothing and retries nothing.
        let pill_router_ok = events.iter().any(pill_router_recovered);
        // A thread its harness's watch waits on for an outage to end is
        // never sent into it by an account or pill-router answering again
        // (both hold all through an outage), nor by the routing or
        // pill-router changing (the watch looks again at once for those,
        // sending one first): only a change of what it runs on itself (its
        // role, its model, its harness) lifts it.
        let routing_moved = events.iter().any(|event| matches!(event.kind, pill_proto::EventKind::WorkspaceRoutingSet | pill_proto::EventKind::PillRouterSet));
        let runs_on: Vec<&Event> = events.iter().filter(|event| runs_on_changed(event)).collect();
        // A model up again repairs only a refusal on what its role fell back
        // on (`runs_refused`), never one of another kind: a limit's end says
        // so too, over and over.
        let repaired = routing_moved || runs_on.iter().any(|event| event.kind != EventKind::ModelStateSet) || pill_router_ok || events.iter().any(account_usable_again);
        // One refused for what its thread runs on (`runs_refused`) is let go
        // only by a change that may repair that: the routing, an account set
        // up otherwise (never a limit that ended), what that thread itself
        // runs on, or, where pill-router's word may have refused it,
        // pill-router serving again or otherwise. Tried again at any of the
        // rest, it would only fail again, each time.
        let runs_config_moved = !self.runs_refused.is_empty() && (routing_moved || events.iter().any(account_config_changed));
        let runs_lifted = match runs_config_moved || self.runs_refused.is_empty() {
            true => Default::default(),
            false => self.runs_refused_lifted_by(&runs_on, &events).await,
        };
        if (repaired || runs_config_moved || !runs_lifted.is_empty()) && !self.refused.is_empty() {
            let parked: Vec<ThreadId> = self.refused.keys().filter(|thread| self.limit_watch.is_outage_parked(thread)).cloned().collect();
            let mut lifted = Vec::new();
            if !runs_on.is_empty() {
                for thread in parked {
                    let Some(row) = self.thread(&thread).await else { continue };
                    if runs_on.iter().any(|event| runs_on_touches(event, &row, self.config.harness.as_deref())) {
                        lifted.push(thread);
                    }
                }
            }
            // A refusal for where its target says it runs stays: none of
            // these changes where it may run, and trying it again would
            // only fail it again, each time (itm_01M9XBNJKDJERC7D0XDQNBXXND).
            // Nor one parked for its sandbox: no routing or account change
            // unpauses a provider, and a change of where it runs is lifted
            // just below ([`Runner::lift_placements`]) (#48008).
            // Nor one behind a cut turn still to be taken up: its carry-on
            // goes first, once its node or sandbox is back.
            // Nor one its worker's fence left queued: its work is another's
            // or done, whatever it could run on now.
            // One whose sandbox could not be started goes with the rest
            // (`sandbox_start_refused`): what changed may be what it lacked.
            let cut = Box::pin(self.refused_for_cut_recovery()).await;
            let watch = &self.limit_watch;
            let placed = &self.placement_refused;
            let parked = &self.sandbox_parked;
            let fenced = &self.fenced_refused;
            let runs = &self.runs_refused;
            self.refused.retain(|thread, head| {
                let stays = match runs.get(thread).is_some_and(|runs| runs.head == *head) {
                    true => !runs_config_moved && !runs_lifted.contains(thread),
                    // Of another kind: only what may repair those lets it go.
                    false => !repaired,
                };
                stays || (watch.is_outage_parked(thread) && !lifted.contains(thread)) || placed.get(thread) == Some(head) || parked.get(thread) == Some(head) || fenced.get(thread) == Some(head) || cut.contains(thread)
            });
            let refused = &self.refused;
            self.placement_refused.retain(|thread, head| refused.get(thread) == Some(head));
            self.sandbox_parked.retain(|thread, head| refused.get(thread) == Some(head));
            self.fenced_refused.retain(|thread, head| refused.get(thread) == Some(head));
            self.sandbox_start_refused.retain(|thread, head| refused.get(thread) == Some(head));
            self.runs_refused.retain(|thread, runs| refused.get(thread) == Some(&runs.head));
            // Every thread is looked at again, once the rest of the batch
            // is taken up: by the caller, at the depth a node coming back
            // looks at its own (#25070). The refusals go now, so what the
            // rest of the batch asks for sees none this release lifted.
            after = AfterBatch::Reconcile;
        } else if repaired && !self.want_held.is_empty() {
            // Nothing refused, but admissions held for the record: the
            // same change may have repaired what they read, so they are
            // asked for once the batch is done, not at the end of their
            // waits (R4).
            after = AfterBatch::WakeWants;
        }
        // Where a thread may run changed (its own target, its project's,
        // the workspace's, its role's, a node, a place, a sandbox provider
        // or a reach), or its queued message was edited in place: what was
        // refused for it, or waits for somewhere to run, is tried again now
        // (itm_01M9XBNJKDJERC7D0XDQNBXXND).
        let mut placed_again = self.lift_placements(&events).await;
        // Given room at another machine while its own is away: a turn is
        // placed again too, there. So is every turn that waits for a machine
        // as where it may run changes (one resumed, a place switched on): one that
        // waits for room, to wait for those it may run at now, and one that
        // found none to wait for, which may have one again. A machine paused
        // or turned off gives none of those anywhere to run: only a turn
        // that waits for room looks again, which may be that machine's.
        placed_again.extend(events.iter().filter_map(room_given));
        placed_again.extend(match placements_changed(&events) {
            PlacementsChanged::Not => Vec::new(),
            PlacementsChanged::Fewer => self.room_waiters(),
            PlacementsChanged::Other => self.waiters(),
        });
        let mut seen = std::collections::HashSet::new();
        placed_again.retain(|thread| seen.insert(thread.clone()));
        // Each node whose tools changed is sent its settings again. One that
        // is away is sent them when it is welcomed.
        let project_folders = self.settings.sends_project_folders();
        if events.iter().any(|event| tools_may_change(event, project_folders)) {
            self.send_tools().await;
        }
        // A member asked a node to stop one of its VMs: the node is told.
        for event in events.iter().filter(|e| e.kind == pill_proto::EventKind::NodeVmStopAsked && e.row.kind == RowKind::Node) {
            if let (Ok(node), Some(vm)) = (NodeId::parse(&event.row.id), event.detail["vm"].as_str()) {
                let order = pill_proto::wire::VmStopOrder { id: format!("vm-stop:{node}:{}", event.seq), vm: vm.to_owned() };
                self.outbox.send(&node, &HubFrame::VmStop(order));
            }
        }
        // A member asked a node's computer use to restart, to let its
        // desktop go, or to stop a thread's use of it: the node is told, if
        // it is here and speaks computer use.
        for event in events.iter().filter(|e| e.kind == pill_proto::EventKind::NodeCuaAsked && e.row.kind == RowKind::Node) {
            let (Ok(node), Ok(control)) = (NodeId::parse(&event.row.id), serde_json::from_value::<pill_proto::cua::CuaControl>(event.detail["control"].clone())) else { continue };
            if !self.computer_use.contains(&node) || !self.outbox.speaks(&node).computer_use || self.cua_pending.contains_key(&node) {
                // Away, or not yet back (its `NodeUp` not taken, whatever a
                // connection before it said): kept, and given to it when it
                // is, behind what was asked before it.
                // A stop is the member's brake: it is never dropped.
                if control.kept_while_away() {
                    eprintln!("pill-hub: node {node} is away: {control:?} is given to it when it is back");
                }
                let mut pending = self.cua_pending.remove(&node).unwrap_or_default();
                keep_pending(&mut pending, control);
                if !pending.is_empty() {
                    self.cua_pending.insert(node, pending);
                }
                continue;
            }
            let order = pill_proto::wire::CuaOrder { id: format!("cua:{node}:{}", event.seq), control };
            self.outbox.send(&node, &HubFrame::Cua(order));
        }
        // An account's or a model's row changed, or pill-router: the format
        // each model is served in may have, and the nodes are sent it.
        // So it may when a harness is put on pill-router or taken off it:
        // its models' formats are told only while one is on it.
        if pill_router_moved || events.iter().any(|event| matches!(event.row.kind, RowKind::Account | RowKind::Model) || event.kind == pill_proto::EventKind::WorkspaceRoutingSet) {
            let read = self
                .record
                .read(|store| Ok::<_, StoreError>((store.all::<pill_proto::Account>()?, store.all::<pill_proto::Model>()?, store.find::<Workspace>(WORKSPACE_KEY)?)))
                .await;
            if let Ok((accounts, models, workspace)) = read {
                let (pill_router, routing) = workspace.map(|ws| (ws.pill_router, ws.routing)).unwrap_or_default();
                if self.settings.formats(crate::settings::formats_of(&accounts, &models, pill_router.as_ref(), &routing)).is_some() {
                    for node in self.outbox.nodes() {
                        self.settings.send(&self.outbox, &node);
                    }
                }
            }
        }
        // A harness's row changed: every node is sent the settings again.
        if events.iter().any(|event| event.row.kind == RowKind::Harness) {
            if let Ok(harnesses) = self.record.read(|store| store.all::<Harness>()).await {
                if self.settings.harnesses(harnesses).is_some() {
                    for node in self.outbox.nodes() {
                        self.settings.send(&self.outbox, &node);
                    }
                }
                // A harness a node knows and has not installed is ordered.
                for node in self.outbox.nodes() {
                    self.settings.send_orders(&self.outbox, &node, None);
                }
            }
        }

        // A model held turns wait on changed (its state, or its accounts):
        // they look again now.
        let mut models: Vec<String> = events
            .iter()
            .filter(|event| matches!(event.kind, EventKind::ModelStateSet | EventKind::ModelUpdated) && event.row.kind == RowKind::Model)
            .map(|event| event.row.id.clone())
            .collect();
        // So do those waiting on pill-router once it serves their model
        // again, or the routing or pill-router changed: a model's row says
        // nothing of pill-router's capacity (B133).
        if events.iter().any(pill_router_may_serve_again) {
            let mut gated: Vec<String> = self.retrying.values().filter(|held| held.held).filter_map(|held| held.gated.clone()).collect();
            gated.sort();
            gated.dedup();
            if !gated.is_empty() {
                let pill_router = self.record.read_fast(|store| Ok::<_, StoreError>(store.find::<Workspace>(WORKSPACE_KEY)?.and_then(|ws| ws.pill_router))).await.ok().flatten();
                for model in pill_router_gated_models_to_wake(&events, &gated, pill_router.as_ref()) {
                    if !models.contains(&model) {
                        models.push(model);
                    }
                }
            }
        }
        if !models.is_empty() {
            self.wake_gated(&models).await;
        }

        self.watch_events(&events).await;

        // The project's changes stale work reacts to, each with how deep
        // the work that made it runs, read before this batch moves any
        // mark (and what reacted work starts, marked); acted on once the
        // batch is (HM-9b).
        let stale_changes = self.stale_changes_of(&events);
        // Threads whose completed turn leaves a high change held back by its
        // steer cooldown or burst cap waiting (HM-15b): each woken once,
        // after the batch.
        let mut turn_end_wakes: Vec<ThreadId> = Vec::new();

        self.let_in = events
            .iter()
            .filter(|event| matches!(event.kind, EventKind::QueueCancelled | EventKind::QueueAdmitted) && event.row.kind == RowKind::QueueEntry && event.detail["stranded"] != true)
            .filter_map(|event| event.row.id.strip_prefix("thread:").and_then(|id| ThreadId::parse(id).ok()).map(|thread| (thread, event.cause.clone())))
            .collect();

        step.switch("msg:events:on_events:loop");
        for event in events {
            let thread = match event.row.kind {
                RowKind::Thread => ThreadId::parse(&event.row.id).ok(),
                _ => None,
            };
            let event = if let Some(thread) = &thread {
                Box::pin(self.recovery_event(thread, &event)).await;
                // A stop that finds the turn on its node (handed after all):
                // nothing is put off for it any more, so no sending put off
                // earlier is ever made of it once a rewind lets go.
                if event.kind == EventKind::ThreadInterruptAsked && self.turn_handed(thread) {
                    let _ = crate::rewinds::take_deferred(thread);
                }
                if event.kind == EventKind::TurnEnded {
                    crate::rewinds::turn_ended(thread);
                    self.chunked.preps.rested_turn_ended(thread);
                }
                // The turn it was being prepared for is over, or the thread
                // put away: nothing of it is sent.
                match event.kind {
                    EventKind::TurnEnded if self.chunked.preps.is_of(thread, event.detail["turn"].as_str()) => {
                        Box::pin(self.prep_turn_ended(thread, event.detail["turn"].as_str())).await;
                    }
                    EventKind::ThreadArchived | EventKind::ThreadParked => Box::pin(self.let_go_of_prep(thread)).await,
                    _ => {}
                }
                // A steer the hub took already as it started
                // ([`Runner::steers_at_start`]) is not taken twice.
                let steered = (event.kind == EventKind::ThreadSteered).then_some(event.seq);
                if steered.is_some_and(|seq| seq <= self.steer_cursor.replayed) {
                    continue;
                }
                // What comes for a turn being prepared goes behind it, in
                // its order: told before, it would find no turn on a node
                // and wait for the next.
                match told_to_running(&event) {
                    true => match self.chunked.preps.hold(thread, event) {
                        Some(event) => event,
                        None => {
                            // On disk before it is written down as taken: a
                            // hub that stops meanwhile still has it.
                            Box::pin(self.keep_on_disk(thread)).await;
                            if let Some(seq) = steered {
                                self.steer_taken(seq);
                            }
                            continue;
                        }
                    },
                    false => event,
                }
            } else {
                event
            };
            match (event.kind, thread) {
                (EventKind::ThreadMessageQueued, Some(thread)) => {
                    // A message the hub put back itself after its turn
                    // failed is no reason to try it again; anything else
                    // queued is.
                    if matches!(&event.cause, Cause::Command { id } if id.starts_with(REQUEUE_FAILED)) {
                        continue;
                    }
                    // A line the hub itself queues (a pulse, a job's end, a
                    // stale-work wake) behind a head refused for where its
                    // target says it runs changes nothing of where it may
                    // run: the refusal stands, rather than one failed turn
                    // for each line (Review 1 P1-1). A person's, a contact's
                    // (come in on a channel, which the hub queues too) or
                    // another thread's message tries it again: judged by
                    // whose the message is, never by who queued it (Review 2
                    // P2-A). So too a head parked for its sandbox: a
                    // hub's line never cuts its backoff short (#48008), nor
                    // starts again a sandbox that could not be started. And
                    // a head behind a cut turn still to be taken up: its
                    // carry-on goes first. And one its worker's fence left
                    // queued: an answer to its own ask lets go of that, by
                    // the ask ([`Runner::answer_lifts_fence`]).
                    let lasting = self.fence_holds(&thread) || self.refused.get(&thread).is_some_and(|head| self.refusal_lasts(&thread, head));
                    let cut = self.refused.contains_key(&thread) && has_unparked_cut_recovery(&self.transcripts, &thread);
                    let keeps = (lasting || cut) && {
                        let message = event.detail["message"].as_str().unwrap_or_default().to_owned();
                        let row = self.thread(&thread).await;
                        (lasting || row.as_ref().is_some_and(|row| self.awaits_cut_recovery(row))) && hub_line(row.as_ref().and_then(|row| row.queued.iter().find(|queued| queued.id == message)))
                    };
                    if !keeps {
                        self.unrefuse(&thread);
                    }
                    // Something new for it: no longer at rest on purpose,
                    // and the sweep may ask for it again.
                    self.sweep_rested.remove(&thread);
                    self.swept_idle.remove(&thread);
                    // A member's message asks at once for an admission held
                    // for the record, rather than at the end of its wait;
                    // what else is queued waits for its timer.
                    if matches!(event.actor, Actor::Member { .. }) {
                        if let Some(held) = self.want_held.get_mut(&thread) {
                            held.until = 0;
                        }
                    }
                    self.want(&thread).await;
                }
                // Its harness's background work is done: a turn held for it
                // (a handoff its node refused while that work ran) is tried
                // again, never one its worker's fence left queued, nor one
                // refused for what the thread runs on: neither is for that.
                // And nobody is left to wait for an answer to a call it made
                // between turns: what one its node never spoke of took is
                // told to the thread after all.
                (EventKind::ThreadHoldsWorkSet, Some(thread)) if event.detail["holds_work"] == false => {
                    self.tools.ops().work_done(&thread);
                    if !self.fence_holds(&thread) && !self.runs_refusal_holds(&thread) && self.unrefuse(&thread).is_some() {
                        self.want(&thread).await;
                    }
                }
                // Handed on, as someone picks a model or a harness for a
                // thread refused for having none it can run on: its refused
                // message is tried on what it runs on now. The event is said
                // too for another effort, speed or place alone, and by the
                // record itself as a turn starts on what its message names:
                // the first costs at most one more try, the second comes
                // before that turn is refused, so neither goes round. Never
                // any other refusal: this says nothing of those.
                (EventKind::ThreadHandedOff, Some(thread)) if self.runs_refusal_holds(&thread) => {
                    self.unrefuse(&thread);
                    self.want(&thread).await;
                }
                // The message refused, cancelled: what waits behind it runs.
                (EventKind::ThreadQueuedCancelled, Some(thread)) => {
                    let message = event.detail["message"].as_str().unwrap_or_default();
                    // A handoff it was run once more for after an overflow
                    // is over with it (never another message's).
                    if self.handoff_retried.get(&thread).is_some_and(|retried| retried == message) {
                        self.handoff_retried.remove(&thread);
                    }
                    // Its turn waits for somewhere to run: with nothing left
                    // for it to take, it ends now ([`Runner::dispatch_due`]).
                    if self.waiting.contains_key(&thread) && !placed_again.contains(&thread) {
                        placed_again.push(thread.clone());
                    }
                    // A stale-work wake waiting for it waits no more.
                    self.stale_work.message_cancelled(&thread, message, event.at);
                    self.requeue_tries.remove(message);
                    // A head gathering for its turn, cancelled: what waits
                    // behind it is asked for now, not left to a timer that
                    // names a message gone.
                    let was_gathering = self.gathering.get(&thread).is_some_and(|(head, _)| head == message);
                    // The head the sweep asked for is gone. (A rest stays:
                    // taking back drafts after Cancel wait leaves the rest
                    // of the queue at rest.)
                    if self.swept_idle.get(&thread).is_some_and(|head| head == message) {
                        self.swept_idle.remove(&thread);
                    }
                    if was_gathering {
                        self.gathering.remove(&thread);
                    }
                    // A setup's opening held for a model waits no more.
                    if self.setups_held.get(&thread).map(String::as_str) == Some(message) {
                        self.setups_held.remove(&thread);
                    }
                    if self.refused.get(&thread).map(String::as_str) == Some(message) {
                        // Behind a cut turn still to be taken up, the
                        // refusal is kept: asked for, what waits next is
                        // held in its place, for the same wake
                        // ([`Runner::moved_head_waits_behind_cut`]).
                        let cut = has_unparked_cut_recovery(&self.transcripts, &thread) && self.thread(&thread).await.is_some_and(|row| self.awaits_cut_recovery(&row));
                        if !cut {
                            self.unrefuse(&thread);
                        }
                        self.want(&thread).await;
                    } else if self.want_held.get(&thread).and_then(|held| held.message.as_deref()) == Some(message) {
                        // Its admission waited on the record to read again:
                        // what waits behind it is asked for now.
                        self.want_held.remove(&thread);
                        self.want(&thread).await;
                    } else if was_gathering {
                        self.want(&thread).await;
                    }
                }
                (EventKind::TurnStarted, Some(thread)) => {
                    // Its admission is done with: nothing is asked again,
                    // and nothing gathers for it any more.
                    self.want_held.remove(&thread);
                    self.gathering.remove(&thread);
                    self.sweep_rested.remove(&thread);
                    self.swept_idle.remove(&thread);
                    // Its background work, done as its node began this
                    // turn, is told now that the record runs it.
                    if self.holds_work_clear_deferred.remove(&thread).is_some() {
                        self.tell_holds_work(&thread, false, false, &format!("turn-started:{}", event.seq)).await;
                    }
                    self.chunked.preps.turn_started(&thread, event.detail["turn"].as_str(), self.clock.now().saturating_sub(event.at));
                    // How long the turn waited for the runner, said when long.
                    if let Some(line) = slow_dispatch(&thread, &event, self.clock.now()) {
                        eprintln!("{line}");
                    }
                    // A wake a stale-work reaction queued is under way.
                    self.stale_work.turn_started(&thread, event.at);
                    // A turn-end wake held for its last turn is past.
                    self.stale.unhold(&thread);
                    // The record runs a turn of the thread now: what its
                    // node runs is that turn.
                    self.tokens.clear_refused_running(&thread);
                    // Let in: no turn the hub refused its node is waited on.
                    self.refused_begun.remove(&thread);
                    // A turn the node begins itself has no frame to wait for.
                    if begun_by_node(&event.cause, &thread) {
                        if event.detail["over_room"].as_bool() == Some(true) {
                            let at = event.detail["place"].as_str().unwrap_or("no place");
                            eprintln!("pill-hub: thread {thread}'s turn its node began is let in over room ({at}): counted as running until it ends");
                        }
                        continue;
                    }
                    // A run that waited in the queue for this: its node is
                    // given leave now.
                    if let Some(ask) = self.held.remove(&thread) {
                        self.let_go(&thread, ask).await;
                        continue;
                    }
                    let runs = Runs {
                        model: event.detail["model"].as_str().map(str::to_owned),
                        harness: event.detail["harness"].as_str().map(str::to_owned),
                        effort: None,
                        speed: None,
                        source: None,
                    };
                    self.dispatch(&thread, Some(runs), true).await;
                }
                (EventKind::TurnEnded, Some(thread)) => {
                    // A turn a stale-work reaction started is over: its
                    // thread's changes react again once its grace is past.
                    self.stale_work.turn_ended(&thread, event.at);
                    // A high change held back by its steer cooldown or
                    // burst cap still waits (HM-15b, `S04`): a turn that
                    // completed wakes the thread once for it, after this
                    // batch; any other end leaves it for the next turn,
                    // waking nothing.
                    if self.stale_work.wakes_on_turn_end(&thread) {
                        if event.detail["how"].as_str() == Some(HowEnded::Completed.as_str()) {
                            if !turn_end_wakes.contains(&thread) {
                                turn_end_wakes.push(thread.clone());
                            }
                        } else {
                            self.stale_work.clear_turn_end_wake(&thread);
                            self.stale.unhold(&thread);
                        }
                    }
                    // A project's check-in turn: its scorecard is kept.
                    self.score_check_in(&thread, &event);
                    // A Discussion's turn that completed: its registry
                    // summary kept current, in the background (HM-8b), read
                    // against that turn's own end mark. One that ran
                    // nothing (`:empty:`) has none: no refresh.
                    if event.detail["how"].as_str() == Some(HowEnded::Completed.as_str()) {
                        if let Some(end_seq) = crate::discussion_refresh::ended_seq(&event.cause, &thread) {
                            crate::discussion_refresh::spawn(self.record.clone(), self.transcripts.clone(), thread.clone(), event.at, end_seq);
                        }
                    }
                    // A blocking peer question of the ended turn's waits no
                    // longer: the record ended its wait with the turn.
                    self.tools.peer_waits().turn_ended(&thread, event.detail["turn"].as_str());
                    // A blocking consult of the ended turn is stopped, and
                    // said as cancelled; one asked between turns (a
                    // background sub-agent's) outlives a turn it was not
                    // asked in (N3). A member's stop of the thread stops it
                    // too, even with no node there to give up its call:
                    // their stop was marked before this ([`Runner::recovery_event`]).
                    let ended_turn = event.detail["turn"].as_str();
                    let stopped_by_member = event.detail["how"].as_str() == Some(HowEnded::Interrupted.as_str())
                        && ended_turn.and_then(|turn| pill_proto::TurnId::parse(turn).ok()).is_some_and(|turn| self.is_user_stopped(&thread, Some(&turn)));
                    let ended_for = if stopped_by_member { None } else { ended_turn };
                    // So does a `job_start` waiting on its job, or an
                    // `op_cancel`, made in that turn: its node takes no
                    // answer from it now. One made between turns, or in a
                    // turn after (a late end of the turn before), goes on.
                    self.tools.ops().turn_ended(&thread, ended_for);
                    self.tools.peer_entries().asker_stopped(&thread, event.at);
                    self.tools.consults().turn_ended(&thread, ended_for);
                    // Stopped (a queued one by the member): a message refused
                    // for the drain cap is not tried again as its slots end
                    // (Review 2 P2-9).
                    if event.detail["how"].as_str() == Some(HowEnded::Interrupted.as_str()) {
                        self.drain_cap_refused.remove(&thread);
                    }
                    // However it ended, a turn held after a limit is not
                    // run again; and what was kept for it unsent (during
                    // the hold, or with no node to send it to) goes into
                    // the thread's next message, never left to hold up
                    // what is sent after it.
                    let held = self.retrying.remove(&thread).is_some_and(|r| r.held);
                    // What was kept on disk of how it was held goes too,
                    // unless it is of the turn the thread runs now (one
                    // that began before this end was read). So does the
                    // message it was handed, kept there while it ran.
                    let (held_for, handed_for) = self.transcripts.view(&thread).map_or((None, None), |view| (view.retry.map(|kept| kept.turn), view.in_flight.map(|kept| kept.turn.clone())));
                    if held_for.is_some() || handed_for.is_some() {
                        let current = self.thread(&thread).await.filter(|row| row.state == ThreadState::Running).and_then(|row| row.turn).map(|turn| turn.to_string());
                        if held_for.is_some() && held_for != current {
                            self.transcripts.set(&thread, Meta::Retry(None));
                        }
                        if handed_for.is_some() && handed_for != current {
                            self.transcripts.set(&thread, Meta::InFlight(None));
                        }
                    }
                    // The end of a turn read after the next was handed to
                    // its node (a cut turn ends and its carry-on starts in
                    // one command, and the carry-on can go out before this
                    // end is read): what was handed, kept or watched is the
                    // next turn's, and stays.
                    let ended = event.detail["turn"].as_str();
                    if self.handed_later(&thread, ended) {
                        self.asks_of_ended_turn(&thread).await;
                        continue;
                    }
                    let reachable = self.transcripts.view(&thread).and_then(|view| view.runner()).is_none_or(|node| self.outbox.connected(&node));
                    if held || reachable {
                        self.drain_kept(&thread).await;
                    }
                    self.handed_over.remove(&thread);
                    self.asks_of_ended_turn(&thread).await;
                    self.after_turn(&thread).await;
                    // Idle now: compacted before its prompt cache expires,
                    // where the workspace asks ([`idle_compaction`]).
                    if event.detail["how"].as_str() == Some(HowEnded::Completed.as_str()) {
                        Box::pin(self.pre_expiry_after_turn(&thread)).await;
                        Box::pin(self.wiki_compact_after_turn(&thread)).await;
                    }
                }
                // Its place in the queue is gone (Cancel wait, its project
                // stopped, its message edited): a run again whose cut
                // waited for room, its wait over and kept for the room
                // ([`Runner::on_resume_due`]), waits no more: no stale epoch
                // outlives its place to fence a later turn.
                (EventKind::QueueCancelled, None) if event.row.kind == RowKind::QueueEntry => {
                    if let Some(thread) = event.row.id.strip_prefix("thread:").and_then(|id| ThreadId::parse(id).ok()) {
                        // Taken out of the queue by someone (`queue.cancel`:
                        // "Take out of the queue", "Cancel wait"), not by the
                        // record for a reason of its own: what it leaves
                        // queued rests until something new comes.
                        if event.detail.get("why").is_none() {
                            self.sweep_rested.insert(thread.clone(), event.detail["stranded"] == true);
                        }
                        if self.resume_after.contains_key(&thread) && !self.thread(&thread).await.is_some_and(|row| row.state == ThreadState::Running) {
                            self.clear_resume_wait(&thread);
                        }
                    }
                }
                // A blocking peer question of the thread's waits no longer:
                // the record ended its wait with it.
                (EventKind::ThreadArchived, Some(thread)) => {
                    // Nothing of stale work is kept for it, nor told it
                    // from changes still read off the loop, nor any
                    // gathering.
                    self.stale_work.forget(&thread);
                    self.stale.forget(&thread);
                    self.gathering.remove(&thread);
                    // A check-in archived with its turn's end unseen is
                    // counted no more.
                    self.forget_check_in(&thread);
                    self.tools.peer_waits().turn_ended(&thread, None);
                    self.tools.ops().turn_ended(&thread, None);
                    // The record cleared what it held of its background work.
                    self.holds_work.remove(&thread);
                    self.holds_work_clear_deferred.remove(&thread);
                    // Brought back, it is told its whole project pulse again.
                    self.project_pulse_sent.remove(&thread);
                    self.project_pulse_before.remove(&thread);
                    self.carry_on_flight.remove(&thread);
                    // What it asked will not come back to it: both ends
                    // are settled.
                    self.tools.peer_entries().asker_gone(&thread, event.at);
                    self.tools.consults().thread_gone(&thread);
                    self.again_steered.remove(&thread);
                    self.fresh_sent.remove(&thread);
                    // What was kept for it and never sent reaches no turn
                    // now: dropped, the member told of any words in it.
                    self.discard_kept_archived(&thread).await;
                    self.end_thread(&thread, false).await;
                    self.sandbox_gone(&thread);
                }
                // Moved to another project: its next turn is told the new
                // project's whole pulse, and no decision of that one
                // reverses what it was told in the old.
                (EventKind::ThreadMoved, Some(thread)) => {
                    self.stale_work.moved(&thread);
                    self.project_pulse_sent.remove(&thread);
                    self.project_pulse_before.remove(&thread);
                    Box::pin(self.servers_let_go(&event.detail)).await;
                }
                // Let go of its server with a thread above it that moved, or
                // as its turn there ended.
                (EventKind::ThreadReachMoved, Some(thread)) if event.detail["server"] == true => {
                    Box::pin(self.server_let_go(&thread)).await;
                }
                // Archived, its threads run no turn again.
                (EventKind::ProjectArchived, None) => {
                    if let Ok(project) = pill_proto::ProjectId::parse(&event.row.id) {
                        Box::pin(self.forget_archived_project(&project, event.at)).await;
                    }
                }
                // Brought back, it holds no background work in the record.
                (EventKind::ThreadUnarchived, Some(thread)) => {
                    self.holds_work.remove(&thread);
                    self.holds_work_clear_deferred.remove(&thread);
                    self.unrefuse(&thread);
                    // Brought back at rest: what it held queued from before
                    // waits for something new, never the stale sweep.
                    self.sweep_rested.insert(thread, false);
                }
                // In the queue for room: at rest no more.
                (EventKind::ThreadQueued, Some(thread)) => {
                    self.sweep_rested.remove(&thread);
                }
                (EventKind::ThreadRemoved, Some(thread)) => {
                    self.stale_work.forget(&thread);
                    self.stale.forget(&thread);
                    self.tools.peer_waits().turn_ended(&thread, None);
                    self.tools.ops().turn_ended(&thread, None);
                    self.holds_work.remove(&thread);
                    self.holds_work_clear_deferred.remove(&thread);
                    self.project_pulse_sent.remove(&thread);
                    self.project_pulse_before.remove(&thread);
                    self.carry_on_flight.remove(&thread);
                    self.tools.peer_entries().asker_gone(&thread, event.at);
                    self.tools.peer_entries().thread_removed(&thread);
                    self.tools.consults().thread_gone(&thread);
                    self.again_steered.remove(&thread);
                    self.fresh_sent.remove(&thread);
                    self.remove_thread(&thread).await;
                    self.sandbox_gone(&thread);
                    // A hidden hub worker's transcript and what Memory
                    // indexed of it go too, after what its node is sent.
                    if event.detail["hidden"].as_bool() == Some(true) {
                        self.transcripts.forget(&thread);
                    }
                }
                // A message into the running turn: the record accepted it,
                // and the turn's node is told. Another thread asked this one
                // a question: a thread at rest was given it as a message, and
                // wakes; a running turn is told it now. What came back for a
                // question this thread asked: into the call that waits for
                // it, into its running turn, or as a message that wakes it.
                (EventKind::ThreadSteered | EventKind::ThreadPeerAsked | EventKind::ThreadPeerAnswered | EventKind::ThreadPeerUnanswered, Some(thread)) => {
                    Box::pin(self.told_running(&thread, &event)).await;
                    // Taken: a hub that starts again never takes it twice.
                    if event.kind == EventKind::ThreadSteered {
                        self.steer_taken(event.seq);
                    }
                }
                // A job ended (any way it can): those waiting on it
                // (`op_wait`, a `job_start` with `wait_ms`) wake.
                (EventKind::JobEnded, _) => {
                    if let (Some(jobs), Ok(job)) = (self.tools.jobs(), pill_proto::JobId::parse(&event.row.id)) {
                        jobs.notify_ended(&job);
                    }
                }
                // A blocking question's time ran out: the call waiting on it
                // goes on, told there is no answer yet.
                (EventKind::ThreadPeerWaited, Some(thread)) => {
                    let question = event.detail["question"].as_str().unwrap_or_default();
                    let why = event.detail["why"].as_str().unwrap_or("no answer yet").to_owned();
                    let _ = self.tools.peer_waits().settle(&thread, question, crate::peer_waits::PeerOutcome::Waited { why });
                    self.tools.peer_entries().waited(&thread, question, event.at);
                }
                (EventKind::ThreadInterruptAsked, Some(thread)) if self.retrying.get(&thread).is_some_and(|r| r.held) => {
                    // Nothing runs on a node while it waits out a limit:
                    // the stop ends the held turn here, and the message it
                    // would have been run again with goes too, so it does
                    // not become the next turn.
                    self.retrying.remove(&thread);
                    if self.again.get(&thread).is_some_and(|m| m.id.starts_with(&format!("{AGAIN}retry-"))) {
                        if let Some(gone) = self.again.remove(&thread) {
                            self.clear_steered(&thread, &gone.id);
                        }
                    }
                    // What was kept for the run it never had goes into the
                    // thread's next message.
                    self.drain_kept(&thread).await;
                    let why = "it was stopped while it waited for capacity after a limit";
                    self.transcripts.set(&thread, Meta::Outcome { outcome: TurnOutcome::Interrupted, error: Some(why.into()) });
                    self.end_turn(&thread, format!("turn-ended:{thread}:held-stop:{}", event.seq), HowEnded::Interrupted, Some(why.into())).await;
                }
                // Only while nothing of it is on a node: an entry left over
                // never takes a stop meant for a turn its node runs.
                (EventKind::ThreadInterruptAsked, Some(thread))
                    if self.signin_held.contains_key(&thread) && !self.handed.contains_key(&thread) && !self.transcripts.view(&thread).is_some_and(|view| view.turn_open) =>
                {
                    // Held until the record says how its turn starts, Pill's
                    // gateway connects, its provider answers or its node has
                    // sent what it wrote: nothing was
                    // sent to its node, so the stop ends the turn here, and
                    // its message leaves the queue for good, as a stop
                    // before a turn began takes it: never run once what it
                    // waited for is there.
                    let Some(held) = self.signin_held.remove(&thread) else { continue };
                    if held.message.starts_with(AGAIN) {
                        if self.again.get(&thread).is_some_and(|m| m.id == held.message) {
                            if let Some(gone) = self.again.remove(&thread) {
                                self.clear_steered(&thread, &gone.id);
                            }
                        }
                    } else {
                        if let Some(row) = self.thread(&thread).await {
                            let turn = row.turn.as_ref().map(ToString::to_string);
                            // Never an edit the turn was stopped for.
                            if let Some(message) = self.waiting_take(&row) {
                                Box::pin(self.drop_stopped_take(&row, turn.as_deref(), &message, false)).await;
                            }
                        }
                    }
                    self.drain_kept(&thread).await;
                    let why = match held.hold {
                        HoldFor::Record => "it was stopped while it waited for the record to say how it starts",
                        HoldFor::GatewayLink => "it was stopped while it waited for Pill's gateway to connect",
                        HoldFor::ProviderAnswer => "it was stopped while it waited for its provider to answer",
                        HoldFor::Pieces => "it was stopped while it waited for the rest of the conversation from its machine",
                    };
                    self.transcripts.set(&thread, Meta::Outcome { outcome: TurnOutcome::Interrupted, error: Some(why.into()) });
                    self.end_turn(&thread, format!("turn-ended:{thread}:signin-stop:{}", event.seq), HowEnded::Interrupted, Some(why.into())).await;
                }
                // Its sending put off while a rewind held it, and the
                // rewind stops it: nothing ran on its node, so it ends here.
                // A standalone compaction there is no part of it, and goes on
                // to its own end, never closed under this one's.
                (EventKind::ThreadInterruptAsked, Some(thread)) if crate::rewinds::deferred(&thread) && !self.turn_handed(&thread) => {
                    let _ = crate::rewinds::take_deferred(&thread);
                    self.drain_kept(&thread).await;
                    let why = "it was stopped by a rewind before it reached its machine";
                    if !(self.compacting.contains_key(&thread) && self.transcripts.view(&thread).is_some_and(|view| view.turn_open)) {
                        self.transcripts.set(&thread, Meta::Outcome { outcome: TurnOutcome::Interrupted, error: Some(why.into()) });
                    }
                    self.end_turn(&thread, format!("turn-ended:{thread}:rewind-stop:{}", event.seq), HowEnded::Interrupted, Some(why.into())).await;
                }
                (EventKind::ThreadInterruptAsked, Some(thread)) if self.resume_after.contains_key(&thread) => {
                    // Run again after a passing fault and waiting
                    // to be handed to its node (B69): nothing runs there,
                    // so the stop ends the turn here, and what it would
                    // have been run again with goes too, so it does not
                    // become the next turn.
                    self.clear_resume_wait(&thread);
                    if self.again.get(&thread).is_some_and(|m| m.id.starts_with(AGAIN)) {
                        if let Some(gone) = self.again.remove(&thread) {
                            self.clear_steered(&thread, &gone.id);
                        }
                    }
                    // Its message, put back at the head when its harness
                    // never read it, leaves the queue for good, as a stop
                    // before a turn began takes it
                    // ([`Runner::stopped_before_it_began`]): a refusal held
                    // in memory would let it run again by itself (a node
                    // welcomed, routing changed, a new message, a restart).
                    // A carry-on still holding someone's words stays
                    // ([`Runner::stop_drops_put_back`]).
                    if let Some(head) = self.in_flight.remove(&thread).and_then(|flight| flight.requeued) {
                        let turn = self.thread(&thread).await.and_then(|row| row.turn).map(|turn| turn.to_string());
                        self.stop_drops_put_back(&thread, head, turn).await;
                    }
                    self.drain_kept(&thread).await;
                    let why = RESUME_STOPPED;
                    // Ended under an id of this turn's own, never the one
                    // its node's last end is told under
                    // (`turn-ended:{thread}:{seq}`): a cut that left no end
                    // of its own (a recovery's stagger) shows the end of
                    // the thread's last turn, told already under that id,
                    // and the record would refuse this end as reused,
                    // leaving the turn running with its wait gone. What its
                    // node shows ended is accounted for as the end is told
                    // ([`Runner::account_ends_upto`]), so a reconcile after
                    // it never ends the member's next turn for it.
                    let turn = self.thread(&thread).await.and_then(|row| row.turn);
                    let id = resume_stop_id(&thread, turn.as_ref(), event.seq);
                    self.transcripts.set(&thread, Meta::Outcome { outcome: TurnOutcome::Interrupted, error: Some(why.into()) });
                    self.end_turn_of(&thread, turn, id, HowEnded::Interrupted, Some(why.into())).await;
                }
                // A contact's access, or how a provider keeps its sandboxes,
                // changed: what they may run nowhere like it now is ended,
                // behind the stop of its turn.
                (EventKind::AssistantContactChanged | EventKind::AssistantUndone | EventKind::ContactRemoved | EventKind::SandboxProviderUpdated, _) => {
                    self.end_exposed_sessions(None).await;
                }
                // The same, by a rewind: its queue stays as that left it. Not
                // one a compaction came to go ahead of, as below.
                (EventKind::ThreadInterruptAsked, Some(thread)) if event.detail["why"] == "rewound" && self.chunked.preps.unsent(&thread, event.detail["turn"].as_str()) && !self.compacting.contains_key(&thread) && !self.transcripts.view(&thread).is_some_and(|view| view.turn_open) => {
                    Box::pin(self.stop_rewound(&thread, event.seq)).await;
                }
                // Stopped as it was being prepared, nothing of it on a node:
                // it ends here, and is never sent. Not one a compaction of
                // the hub's own came to go ahead of meanwhile (held again as
                // its node came back): that is on a node, and is stopped
                // there ([`Runner::compaction_stopped`]).
                (EventKind::ThreadInterruptAsked, Some(thread))
                    if self.chunked.preps.unsent(&thread, event.detail["turn"].as_str()) && !self.compacting.contains_key(&thread) && !self.transcripts.view(&thread).is_some_and(|view| view.turn_open) =>
                {
                    Box::pin(self.stop_prepared(&thread)).await;
                }
                // Its next turn is compacted first, keeping the handoff
                // it was asked with ([`compaction`]).
                (EventKind::ThreadCompactAsked, Some(thread)) => self.on_compact_asked(thread, &event.detail),
                // Pre-expiry idle compaction set: kept, and changed, every
                // idle thread looked at again ([`idle_compaction`]).
                (EventKind::WorkspaceIdleCompactSet, _) => self.on_idle_compact_set(&event.detail),
                (EventKind::ThreadInterruptAsked, Some(thread)) => {
                    if let Some(turn) = event.detail["turn"].as_str() {
                        self.stop_asked.insert(thread.clone(), turn.to_owned());
                    }
                    // A turn its node may have already, being sent there
                    // again (its connection dropped): the stop goes behind
                    // it, never ahead of a start it would miss.
                    if let Some(event) = self.chunked.preps.hold(&thread, event) {
                        Box::pin(self.told_running(&thread, &event)).await;
                    }
                }
                (EventKind::SourceAdded, None) => {
                    if let Some(row) = self.source(&event.row.id).await {
                        self.source_marks.remove(&(row.node.clone(), row.path.clone()));
                        self.outbox.send(&row.node, &source_order(&row));
                    }
                }
                (EventKind::SourceRescanned, None) => {
                    if let Some(row) = self.source(&event.row.id).await {
                        let full = event.detail["full"].as_bool().unwrap_or(false);
                        self.outbox.send(&row.node, &source_again(&row, event.seq, full));
                    }
                }
                (EventKind::SourceRemoved, None) => {
                    if let Some((node, path)) = event.row.id.split_once(':').and_then(|(node, path)| Some((NodeId::parse(node).ok()?, path))) {
                        self.source_marks.remove(&(node.clone(), path.to_owned()));
                        self.forget_source(&node, path, event.rev.to_string()).await;
                    }
                }
                (EventKind::ThreadParked, Some(thread)) => {
                    self.tools.peer_waits().turn_ended(&thread, None);
                    self.tools.ops().turn_ended(&thread, None);
                    self.tools.peer_entries().asker_stopped(&thread, event.at);
                    self.tools.consults().turn_ended(&thread, None);
                    // A held turn's unread message, and what was folded
                    // into its run again, go back to its queue.
                    Box::pin(self.park_thread(&thread, event.seq, &event.detail)).await
                }
                // A decisions provider, or the decision model, is tried with
                // one test question.
                (EventKind::ProviderAdded, None) if event.row.kind == RowKind::Provider => self.check_decisions(event.row.id.clone(), None, event.seq),
                (EventKind::WorkspaceDecisionModelSet, None) => {
                    if let Ok(Some(chosen)) = serde_json::from_value::<Option<pill_proto::DecisionModel>>(event.detail["decision_model"].clone()) {
                        self.check_decisions(chosen.provider, Some(chosen.model), event.seq);
                    }
                }
                // An answer lets go of what its asker's fence left queued.
                (EventKind::AskPartAnswered, None) if event.row.kind == RowKind::Ask => {
                    if let Ok(ask) = AskId::parse(&event.row.id) {
                        Box::pin(self.answer_lifts_fence(&ask)).await;
                    }
                }
                // A sign-in a node's harness does itself: that node is ordered.
                (EventKind::AskAnswered | EventKind::AskWithdrawn, None) if event.row.kind == RowKind::Ask => {
                    if let Ok(ask) = AskId::parse(&event.row.id) {
                        if event.kind == EventKind::AskAnswered {
                            Box::pin(self.answer_lifts_fence(&ask)).await;
                        }
                        for thread in self.blocked.remove(&ask).unwrap_or_default() {
                            self.swept_idle.remove(&thread);
                            self.want(&thread).await;
                        }
                        // A harness that waits on it is told.
                        self.ask_settled(&ask).await;
                    }
                }
                _ => {}
            }
        }
        step.switch("msg:events:on_events:stale_work");
        // Read, ranked and checked against walls off the loop, by one task
        // (itm_01MA8M4JMC4979MS45F7F0WWBG): never awaited here.
        if !stale_changes.is_empty() {
            self.enqueue_stale_work(stale_changes);
        }
        // Each turn-end wake after the changes handed off before it (as
        // after this batch's reactions when they ran here): held while any
        // is out, woken once they are planned ([`Runner::apply_stale_work`]).
        let turn_end_wakes = self.stale.hold_turn_end_wakes(turn_end_wakes);
        if !turn_end_wakes.is_empty() {
            Box::pin(self.turn_end_stale_wakes(turn_end_wakes)).await;
        }
        // Turns waiting for somewhere to run that this batch let go of are
        // placed again, once the rest of it is taken up (Review 1 M1).
        if !placed_again.is_empty() {
            Box::pin(self.place_again(placed_again)).await;
        }
        after
    }

    /// The steer an event says the record accepted for `thread`, and the turn
    /// it is for.
    pub(super) async fn steer_of(&mut self, thread: &ThreadId, event: &Event) -> (Option<String>, Order) {
        let message = event.detail["message"].as_str().unwrap_or_default().to_owned();
        let by = serde_json::from_value::<Actor>(event.detail["by"].clone()).unwrap_or(Actor::Hub);
        let text = event.detail["text"].as_str().unwrap_or_default().to_owned();
        let turn = event.detail["turn"].as_str().map(str::to_owned);
        let ephemeral = ephemeral_of(&event.detail);
        let mentions: Vec<pill_proto::TurnMention> = serde_json::from_value(event.detail["mentions"].clone()).unwrap_or_default();
        // The directive, and the tags fit to go to the node: a
        // project the thread no longer sees goes no further.
        let (tagged, mentions) = if mentions.is_empty() {
            (None, mentions)
        } else {
            let (tags, at, from) = (mentions.clone(), thread.clone(), by.clone());
            match self.record.read(move |store| crate::mentions::told(store, &at, &from, &tags)).await.ok() {
                Some(told) => (told.context, told.mentions),
                None => (None, crate::mentions::for_node(&mentions, false)),
            }
        };
        // One a line brought in, whichever line and whoever sent
        // it, is told as a turn's message from there is: where it
        // came from and how to answer, and its id where it may be
        // reacted to; and its channel is shown it was read once
        // its turn has it.
        let mut channel = ChannelSteer::of_detail(&event.detail);
        channel.sent_at = channel.sent_at.or(Some(event.at).filter(|at| *at > 0));
        let (said, signal, on_assistant) = match channel.via.is_some() {
            true => {
                let steered = channel.message(&message, &text, &by, self.clock.now(), Vec::new());
                self.steer_note(thread, turn.as_deref(), &steered).await
            }
            false => (None, None, false),
        };
        // A contact's message on the owner's own assistant
        // leaves the thread answering him, as the record keeps
        // its reply his: the turn is not said to answer their
        // line. Nor does the word that a file of the member's was
        // opened move it to that file's line: he wrote nothing there.
        channel.keeps_reply = match &by {
            Actor::Outside { .. } => on_assistant,
            Actor::Member { .. } => channel.opened_file,
            _ => false,
        };
        let context = join_context(said.as_deref(), tagged);
        // A person steering in (in the app, or on a line, a
        // promoted channel steer included) is told of the
        // thread's helpers that wait in the queue, should they
        // ask after one.
        let context = match matches!(by, Actor::Member { .. }) || channel.via.is_some() {
            true => join_context(context.as_deref(), self.queued_helpers_note(thread).await),
            false => context,
        };
        // A steer is a message into the running turn: Memory's
        // standing instruction rides in the thread's opening
        // (`with_static_rules`), and is never repeated in a
        // message's own context.
        // A member steering the turn is a person back at it: a
        // passing provider fault after this has the whole
        // budget again (B69). The end it was last run again
        // from is kept: a reconcile never ends the run again
        // for it. The word that a file of his was opened is the
        // hub's, posted as his: nobody is back.
        if matches!(by, Actor::Member { .. }) && !channel.opened_file {
            self.restart_resumes(thread);
        }
        (turn, Order::Steer { id: message, thread: thread.clone(), by, text, mentions, context, ephemeral, channel, signal })
    }

    /// Tells `thread`'s running turn what an event brought for it
    /// ([`told_to_running`]): as the event is taken, or, where the turn was
    /// being prepared then, once it is handed.
    async fn told_running(&mut self, thread: &ThreadId, event: &Event) {
        match event.kind {
            EventKind::ThreadSteered => {
                let (turn, order) = self.steer_of(thread, event).await;
                self.on_order(turn, order).await;
            }
            EventKind::ThreadPeerAsked => self.peer_asked(thread.clone(), event.at, &event.detail).await,
            EventKind::ThreadPeerAnswered | EventKind::ThreadPeerUnanswered => {
                let answered = event.kind == EventKind::ThreadPeerAnswered;
                self.peer_came_back(thread.clone(), answered, event.seq, event.at, &event.detail).await;
            }
            EventKind::ThreadInterruptAsked => {
                // The member stopped it: what its node still runs opens
                // nothing more.
                self.refuse_node_turn(thread, None);
                let turn = event.detail["turn"].as_str().map(str::to_owned);
                self.on_order(turn, Order::Interrupt { id: event.seq.to_string(), thread: thread.clone() }).await;
            }
            _ => {}
        }
    }
}

/// Whether `event` brings its thread's running turn something: a steer, or
/// a peer's question or answer the record did not queue.
fn told_to_running(event: &Event) -> bool {
    match event.kind {
        EventKind::ThreadSteered => true,
        EventKind::ThreadPeerAsked | EventKind::ThreadPeerAnswered | EventKind::ThreadPeerUnanswered => event.detail["queued"] == false,
        _ => false,
    }
}

/// What [`Runner::on_events`] leaves its caller to do once a batch is taken
/// up.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AfterBatch {
    /// Nothing more.
    Nothing,
    /// Refusals were let go (the routing, an account, pill-router or what
    /// a thread runs on changed): every thread is looked at again
    /// ([`Runner::reconcile`]). Never run from inside `on_events`: a debug
    /// build's poll frames of the runner's loop, `on_events`, `reconcile`
    /// and `dispatch` (about 746, 738, 386 and 404 KiB, some 2.22 MiB)
    /// stacked together pass a worker's 2 MiB stack, and the hub aborts
    /// (#25070). Admissions held for the record are asked for after it
    /// ([`Runner::wake_want_holds`]).
    Reconcile,
    /// Nothing was refused, but the batch may have repaired what an
    /// admission held for the record reads (the same changes that let
    /// refusals go): each held admission is asked for now
    /// ([`Runner::wake_want_holds`]), outside the batch, as a reconcile is.
    WakeWants,
}

/// A future on the heap, made by the function that returns it, so the frame
/// that awaits it holds a pointer rather than the future (as `way_in`'s).
type OnHeap<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

#[cfg(debug_assertions)]
tokio::task_local! {
    /// Set while the runner's loop polls a batch of events
    /// ([`Runner::on_events`]), in a debug build.
    static IN_EVENT_BATCH: ();
}

/// Whether this task is polling a batch of events now: a debug build's
/// check that nothing reconciles from inside one (#25070).
#[cfg(debug_assertions)]
fn in_event_batch() -> bool {
    IN_EVENT_BATCH.try_with(|_| ()).is_ok()
}

/// Never, in an optimised build: nothing marks a batch there.
#[cfg(not(debug_assertions))]
fn in_event_batch() -> bool {
    false
}

/// Whether a node's `NodeUp` for connection `conn` is of one already
/// replaced: the node's present connection (`present`, the outbox's) is
/// another. None present (it went as soon as it came) is never so: its
/// `NodeUp` is still taken, and its `NodeAway` settles after it.
pub(super) fn superseded_node_up(present: Option<u64>, conn: u64) -> bool {
    present.is_some_and(|cur| cur != conn)
}

#[cfg(test)]
mod after_batch {
    use super::*;

    /// One argument's future, read off its function's type.
    fn one<'a, A: 'a, F, Fut>(_: F) -> usize
    where
        F: FnOnce(&'a mut Runner, A) -> Fut,
    {
        std::mem::size_of::<Fut>()
    }

    /// #25070: what a batch of events and a reconcile cost the frames that
    /// poll them stays bounded. An unoptimised build (every test run) gives
    /// each frame that polls a future room for the futures it awaits: the
    /// loop's, `on_events`'s, `reconcile`'s and a `dispatch`'s frames stacked
    /// together passed a worker's 2 MiB stack, and the hub aborted on a
    /// routing change after a member's stop kept their words. The loop holds
    /// a reconcile on the heap (`reconcile_on_heap`), never inline.
    #[test]
    fn a_batch_and_a_reconcile_stay_small() {
        let (on_events, reconcile) = (one::<Vec<Event>, _, _>(Runner::on_events), one::<Option<NodeId>, _, _>(Runner::reconcile));
        let on_heap = one::<Option<NodeId>, _, _>(Runner::reconcile_on_heap);
        eprintln!("futures: on_events {on_events} B, reconcile {reconcile} B, reconcile_on_heap {on_heap} B");
        assert!(on_events <= 32 * 1024, "on_events's future is {on_events} bytes: keep what it awaits on the heap, and never a reconcile (reconcile is {reconcile} bytes)");
        assert!(reconcile <= 48 * 1024, "reconcile's future is {reconcile} bytes: keep what it awaits on the heap");
        assert_eq!(on_heap, std::mem::size_of::<OnHeap<'static, ()>>(), "the loop awaits a reconcile through a pointer");
    }

    /// Two arguments' future, read off its function's type.
    fn two<'a, A: 'a, B: 'a, F, Fut>(_: F) -> usize
    where
        F: FnOnce(&'a mut Runner, A, B) -> Fut,
    {
        std::mem::size_of::<Fut>()
    }

    /// #25070: the reconcile and the stale sweep taken a slice at a time
    /// are awaited through pointers made where they are made, and what each
    /// step's future holds stays bounded.
    #[test]
    fn the_chunked_reconcile_and_sweep_stay_small() {
        let pointer = std::mem::size_of::<OnHeap<'static, ()>>();
        let request = two::<ReconcileScope, Option<NodeUpTail>, _, _>(Runner::request_reconcile);
        let (slice, sweep) = (one::<u64, _, _>(Runner::reconcile_slice), one::<u64, _, _>(Runner::stale_sweep_slice));
        assert_eq!((request, slice, sweep), (pointer, pointer, pointer), "awaited through a pointer");
        let request_now = two::<ReconcileScope, Option<NodeUpTail>, _, _>(Runner::request_reconcile_now);
        let (slice_now, sweep_now) = (one::<u64, _, _>(Runner::reconcile_slice_now), one::<u64, _, _>(Runner::stale_sweep_slice_now));
        let (step, sweep_step) = (one::<u64, _, _>(Runner::reconcile_step), one::<u64, _, _>(Runner::stale_sweep_step));
        eprintln!("futures: request_reconcile_now {request_now} B, reconcile_slice_now {slice_now} B, stale_sweep_slice_now {sweep_now} B, reconcile_step {step} B, stale_sweep_step {sweep_step} B");
        for (name, size) in [("request_reconcile_now", request_now), ("reconcile_slice_now", slice_now), ("stale_sweep_slice_now", sweep_now), ("reconcile_step", step), ("stale_sweep_step", sweep_step)] {
            assert!(size <= 16 * 1024, "{name}'s future is {size} bytes: keep what it awaits on the heap");
        }
    }

    /// #25070: a batch of events is marked while the loop polls it, and
    /// only then: [`Runner::reconcile`] asserts it is never inside one.
    #[tokio::test]
    async fn a_batch_is_marked_only_while_it_is_polled() {
        assert!(!in_event_batch(), "no batch outside one");
        #[cfg(debug_assertions)]
        {
            assert!(IN_EVENT_BATCH.scope((), async { in_event_batch() }).await, "marked inside a batch");
            let spawned = IN_EVENT_BATCH.scope((), async { tokio::spawn(async { in_event_batch() }).await.unwrap() }).await;
            assert!(!spawned, "a task of its own is never inside the batch");
        }
        assert!(!in_event_batch(), "nor after it");
    }
}

#[cfg(test)]
mod seating {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Mutex;

    use pill_proto::ProjectId;

    use super::*;
    use crate::reach::Moved;
    use crate::record::RecordError;

    fn project(n: u8) -> ProjectId {
        format!("prj_01JD00000000000000000000{n:02}").parse().unwrap()
    }

    /// The seating task over reads that fail while `fails` says so: what
    /// wakes it, what it tells the runner, and what each read was for.
    #[allow(clippy::type_complexity)]
    fn seating(fails: impl Fn(usize) -> bool + Send + Sync + 'static) -> (mpsc::UnboundedSender<Moved>, mpsc::UnboundedReceiver<Msg>, Arc<Mutex<Vec<Moved>>>, tokio::task::JoinHandle<()>) {
        let (wake, woken) = mpsc::unbounded_channel();
        let (tx, told) = mpsc::unbounded_channel();
        let reads = Arc::new(Mutex::new(Vec::new()));
        let (taken, seen) = (AtomicU64::new(0), reads.clone());
        let read = move |moved: Moved| {
            let mut seen = seen.lock().unwrap();
            seen.push(moved);
            let failed = fails(seen.len());
            async move { if failed { Err(RecordError::Store("disk I/O error".into())) } else { Ok(Vec::new()) } }
        };
        let task = tokio::spawn(seat_as_moved(woken, tx, move || taken.fetch_add(1, Ordering::Relaxed) + 1, read));
        (wake, told, reads, task)
    }

    fn generation(msg: Option<Msg>) -> u64 {
        match msg {
            Some(Msg::Reseated { generation, .. }) => generation,
            _ => panic!("no seats were handed to the runner"),
        }
    }

    /// A read that failed is made again with nothing more to wake it, for
    /// the same projects and by a generation of its own; once it is done,
    /// nothing is read until something moves.
    #[tokio::test(start_paused = true)]
    async fn a_read_that_failed_is_made_again_by_itself() {
        let (wake, mut told, reads, _task) = seating(|n| n <= 2);
        wake.send(Moved::Projects(vec![project(1)])).unwrap();
        assert_eq!(generation(told.recv().await), 3, "each read takes its own, before it");
        assert_eq!(*reads.lock().unwrap(), vec![Moved::Projects(vec![project(1)]); 3]);
        tokio::time::sleep(RESEAT_AGAIN_MAX * 2).await;
        assert_eq!(reads.lock().unwrap().len(), 3);
        // What was read is not read for again with what moves next.
        wake.send(Moved::Projects(vec![project(2)])).unwrap();
        assert_eq!(generation(told.recv().await), 4);
        assert_eq!(reads.lock().unwrap().last(), Some(&Moved::Projects(vec![project(2)])));
    }

    /// What moves while a failed read waits to be made again is read for
    /// at once, with what the failed one was for.
    #[tokio::test(start_paused = true)]
    async fn what_moves_after_a_failed_read_is_read_with_what_it_was_for() {
        let (wake, mut told, reads, _task) = seating(|n| n == 1);
        wake.send(Moved::Projects(vec![project(1)])).unwrap();
        while reads.lock().unwrap().is_empty() {
            tokio::task::yield_now().await;
        }
        let failed_at = tokio::time::Instant::now();
        wake.send(Moved::Projects(vec![project(2)])).unwrap();
        wake.send(Moved::Projects(vec![project(1), project(3)])).unwrap();
        assert_eq!(generation(told.recv().await), 2);
        assert!(failed_at.elapsed() < RESEAT_AGAIN_FIRST, "not held to the wait");
        assert_eq!(*reads.lock().unwrap(), vec![Moved::Projects(vec![project(1)]), Moved::Projects(vec![project(1), project(2), project(3)])]);
    }

    /// Reads that go on failing are made ever further apart, never in a
    /// spin, and end with the runner.
    #[tokio::test(start_paused = true)]
    async fn reads_that_go_on_failing_are_spaced_and_end_with_the_runner() {
        let (wake, _told, reads, task) = seating(|_| true);
        wake.send(Moved::Everyone).unwrap();
        tokio::time::sleep(Duration::from_secs(600)).await;
        let made = reads.lock().unwrap().len();
        assert!((20..=40).contains(&made), "{made} reads in ten minutes");
        drop(wake);
        tokio::time::timeout(Duration::from_secs(1), task).await.expect("it ends with the runner").unwrap();
    }
}

#[cfg(test)]
mod hold_clear {
    use super::*;

    /// A grace that ran out waits on for pieces its node wrote and the hub
    /// does not hold only before its deadline: at it, and after, the work
    /// done is told, whatever is still missing.
    #[test]
    fn pieces_behind_are_waited_for_only_until_the_deadline() {
        let until = tokio::time::Instant::now() + HOLD_CLEAR_BEHIND_MAX;
        let tick = Duration::from_millis(1);
        assert!(should_wait_holds_work_clear(false, false, true, until - HOLD_CLEAR_BEHIND_MAX, until), "as it is armed");
        assert!(should_wait_holds_work_clear(false, false, true, until - tick, until), "just before");
        assert!(!should_wait_holds_work_clear(false, false, true, until, until), "at it");
        assert!(!should_wait_holds_work_clear(false, false, true, until + tick, until), "after it");
    }

    /// A probe under way and pieces being written end by themselves: both
    /// are waited for on either side of that deadline, pieces behind or not.
    #[test]
    fn a_probe_and_unwritten_pieces_are_waited_for_past_the_deadline() {
        let until = tokio::time::Instant::now() + HOLD_CLEAR_BEHIND_MAX;
        let tick = Duration::from_millis(1);
        for now in [until - tick, until, until + tick] {
            for seq_behind in [false, true] {
                assert!(should_wait_holds_work_clear(true, false, seq_behind, now, until), "probing");
                assert!(should_wait_holds_work_clear(false, true, seq_behind, now, until), "unwritten");
                assert!(should_wait_holds_work_clear(true, true, seq_behind, now, until), "both");
            }
        }
    }

    /// With nothing left to wait for, the work done is told at once, never
    /// held to the deadline.
    #[test]
    fn nothing_behind_is_told_before_the_deadline() {
        let now = tokio::time::Instant::now();
        assert!(!should_wait_holds_work_clear(false, false, false, now, now + HOLD_CLEAR_BEHIND_MAX));
        assert!(!should_wait_holds_work_clear(false, false, false, now + HOLD_CLEAR_BEHIND_MAX, now));
    }

    /// What the looks at one grace come to, in order: each the wait it
    /// found and the last piece held then.
    fn looks(seen: &[(bool, u64)]) -> Vec<ClearCheck> {
        let mut settled_at = None;
        let mut came_to = Vec::new();
        for &(wait, last_seq) in seen {
            let check = next_clear_check(wait, settled_at, last_seq);
            if let ClearCheck::Again { settled_at: now } = check {
                settled_at = now;
            }
            came_to.push(check);
        }
        came_to
    }

    /// The work done is told by the second of two looks that found nothing
    /// left to wait for, never the first.
    #[test]
    fn a_look_that_finds_nothing_is_confirmed_before_it_is_told() {
        assert_eq!(looks(&[(false, 3), (false, 3)]), [ClearCheck::Again { settled_at: Some(3) }, ClearCheck::Tell]);
        assert_eq!(looks(&[(false, 0), (false, 0)]), [ClearCheck::Again { settled_at: Some(0) }, ClearCheck::Tell], "no piece held");
        assert_eq!(looks(&[(true, 3), (false, 6), (false, 6)]), [ClearCheck::Again { settled_at: None }, ClearCheck::Again { settled_at: Some(6) }, ClearCheck::Tell], "after a wait");
    }

    /// A look that waits again takes back the one before it: two in a row
    /// are needed afresh.
    #[test]
    fn a_look_that_waits_again_is_confirmed_afresh() {
        let want = [ClearCheck::Again { settled_at: Some(3) }, ClearCheck::Again { settled_at: None }, ClearCheck::Again { settled_at: Some(3) }, ClearCheck::Tell];
        assert_eq!(looks(&[(false, 3), (true, 3), (false, 3), (false, 3)]), want);
    }

    /// Pieces written between two looks may carry a mark still queued
    /// behind the second: it confirms nothing, a third does.
    #[test]
    fn pieces_come_between_two_looks_are_confirmed_afresh() {
        let want = [ClearCheck::Again { settled_at: Some(3) }, ClearCheck::Again { settled_at: Some(6) }, ClearCheck::Tell];
        assert_eq!(looks(&[(false, 3), (false, 6), (false, 6)]), want);
    }
}
