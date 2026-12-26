//! The transcripts: the durable copy of every thread's list of pieces.
//!
//! One ordered list per thread, keyed by thread and sequence number, in a
//! SQLite file of the hub's own beside the record.
//!
//! - A piece is acknowledged only after the write that holds it has been
//!   forced to disk.
//! - A repeat (a number the hub already has) is dropped.
//! - A gap (a number ahead of the next one) is never papered over: the piece
//!   is not kept and not acknowledged. See [`Taken::Gap`].
//! - Writes are grouped. Whatever arrives between two writes goes into the
//!   next one, and two writes are never closer than a set time, so a burst
//!   of streamed text from hundreds of threads is a few writes a second.
//!
//! Beside each list the store keeps what the hub knows of the thread that
//! the record has no place for yet: the node that holds it, its last piece,
//! its last line and when, whether a turn is open and how the last one
//! ended. The parts that follow from the pieces are written in the same
//! write as the pieces, so they can never disagree with them.
//!
//! The same goes for what a harness has asked and not yet been
//! answered: the asks that are open are kept by their id, from the piece
//! that opens one to the piece that closes it or the end of its turn.
//!
//! What was said is indexed for Memory in the same write as the pieces
//! that say it ([`said`]): each message, and each block of the agent's
//! streamed text gathered into one entry, in an FTS5 table beside them. So
//! a line written a second ago in one thread is found from any other the
//! moment it is on disk, ranked both by relevance and by how new it is
//! ([`Transcripts::search`]). A store from before the index is indexed
//! when it is opened.
//!
//! A thread can be listened to ([`Transcripts::listen`]): each piece is
//! handed to whoever listens the moment it is taken, before it is written,
//! so a client sees it without waiting for the disk. Nobody is waited for.
//! A listener with no room for a piece is let go, and listens again.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use pill_proto::transcript::{ActionCategory, EntryBody, MessageFile, MessageFrom, Progress};
use pill_proto::wire::{Ack, ActionDetail, AskDetail, AskState, EntryFrame, HubFrame, LiveState, SubagentTraceItem, SubagentTraceKind, TurnEnd, TurnMark, TurnOutcome};
use pill_proto::{AskId, IntegrationProfileId, Millis, NodeId, RetentionSource, RetentionThread, ThreadId, REDACTED_RECORD_TEXT};
use pill_record::Said;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot, OwnedSemaphorePermit, Semaphore};

use crate::outbox::Outbox;
use crate::runner::Msg;

/// The longest last line kept for a thread, in characters.
const LINE: usize = 200;

/// What the store keeps of retention ([`RETENTION_SCHEMA`]), as it opens.
fn load_retention(conn: &Connection) -> rusqlite::Result<RetentionState> {
    let mut state = RetentionState::default();
    let mut stmt = conn.prepare("SELECT thread, integration_id, profile_id, first_at, last_at FROM thread_retention")?;
    let rows = stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?, row.get::<_, i64>(3)?, row.get::<_, i64>(4)?)))?;
    for row in rows {
        let (thread, integration, profile, first_at, last_at) = row?;
        let Ok(thread) = ThreadId::parse(&thread) else { continue };
        state.taints.entry(thread).or_default().push(Taint { integration, profile, first_at, last_at });
    }
    let mut stmt = conn.prepare("SELECT thread, integration_id, profile_id, first_at, cleared_at FROM thread_retention_history")?;
    let rows = stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?, row.get::<_, i64>(3)?, row.get::<_, i64>(4)?)))?;
    for row in rows {
        let (thread, integration, profile, first_at, cleared_at) = row?;
        let Ok(thread) = ThreadId::parse(&thread) else { continue };
        state.history.entry(thread).or_default().push(Taint { integration, profile, first_at, last_at: cleared_at });
    }
    let mut stmt = conn.prepare("SELECT thread, since FROM thread_session_purge")?;
    for row in stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)))? {
        let (thread, since) = row?;
        if let Ok(thread) = ThreadId::parse(&thread) {
            state.pending.insert(thread, since);
        }
    }
    let mut stmt = conn.prepare("SELECT id, body FROM retention_job")?;
    for row in stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))? {
        let (id, body) = row?;
        match serde_json::from_str::<RetentionJob>(&body) {
            Ok(job) => {
                state.jobs.insert(id, job);
            }
            Err(err) => eprintln!("pill-hub: a retention purge kept on disk could not be read ({err}): it is left there"),
        }
    }
    let mut stmt = conn.prepare("SELECT integration_id, swept_to FROM retention_swept")?;
    for row in stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)))? {
        let (integration, at) = row?;
        state.swept.insert(integration, at);
    }
    Ok(state)
}

/// What the hub knows of a thread beside its row in the record.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ThreadView {
    /// The node that holds the thread.
    pub node: Option<NodeId>,
    /// The cloud sandbox link that runs the thread, when it runs in one: a
    /// link, never a node. Its pieces are taken and acknowledged as a
    /// node's are, and `node` stays empty, so no row ever names a node it
    /// does not have. In memory only: its sandbox's link names it again
    /// when it connects.
    pub link: Option<NodeId>,
    /// The node has made the thread.
    pub created: bool,
    /// The last piece safely written.
    pub last_seq: u64,
    pub last_line: String,
    pub last_at: Option<Millis>,
    /// When `last_line` was said: the time of the piece that last wrote it,
    /// at or before `last_at`, which every piece moves (a turn's end, a
    /// thought, a status) whether or not it says a line, but those of an
    /// idle thread's compaction ([`Derived::of_idle_compaction`]). What Memory's
    /// cutoff weighs (`reads::last_line_told`). None while there is no
    /// line, and for one an older store kept that its pieces no longer say.
    pub last_line_at: Option<Millis>,
    /// A turn has started on the node and has not ended.
    pub turn_open: bool,
    /// The piece that marks the start of the last turn.
    pub started_seq: u64,
    /// The piece that marks the end of the last turn that ended.
    pub ended_seq: u64,
    /// The last end the hub has accounted for, by its piece: told to the
    /// record, or an end the record had over already (a turn the hub, the
    /// engine or a hold ended, whose own end came late or ended nothing).
    /// An end at or before it is never told again: a reconcile neither ends
    /// nor holds the turn running now with it, whatever that turn waits
    /// for and after a restart too. Kept on disk.
    pub told_seq: u64,
    /// How the last turn ended.
    pub outcome: Option<TurnOutcome>,
    pub error: Option<String>,
    /// What the node last said the thread is doing.
    pub live: Option<LiveState>,
    /// The turn that was nudged, by the piece that marks its start.
    pub nudged_seq: u64,
    /// The last piece written when the turn was nudged, the block of the
    /// harness's reply to the nudge, and whether the turn has done more
    /// than reply since: an action, or pieces beyond the reply. Until it
    /// has, it is still quiet. In memory only: zero after a restart.
    pub nudge_at: u64,
    pub reply_block: u64,
    pub moved: bool,
    /// The turn that stayed quiet after its nudge.
    pub stuck_seq: u64,
    /// A turn the hub itself recorded as over while its node could not be
    /// reached, by the piece that marks its start, until the node's own end
    /// of it has come. Zero when there is none.
    pub cut_seq: u64,
    /// What the thread was last opened with, as a digest. Empty once a
    /// compaction its node reported has summarised it away.
    pub opening: String,
    /// The last compaction done of the thread's context, by its piece.
    pub compacted_seq: u64,
    /// The last piece the hub held when `opening` was sent: an opening sent
    /// before `compacted_seq` is forgotten. In memory only: after a
    /// restart, `compacted_seq` when there is an opening.
    pub opening_at: u64,
    /// The queued message last handed to the thread's node, by its id.
    pub sent: String,
    /// The start of the hub's own compaction turn of this thread while it
    /// was idle, handed as `sent` ([`Derived::of_idle_compaction`]): kept
    /// past its end and past `sent` being let go of, so what its node says
    /// late of it is still known for its. Zero when there is none. In
    /// memory only: read back from `sent` where one was under way.
    pub idle_turn: u64,
    /// The list of tools the thread's node has for it, by the list's name.
    /// Empty when it was sent none.
    pub tools: String,
    /// The number of a piece the hub is missing and the node no longer
    /// sends. Zero when the list is whole.
    pub gap_at: u64,
    /// How much of its context the thread has used, and of how much, as
    /// its node last said. Kept in memory only: the node says it again.
    pub context_used: Option<u64>,
    pub context_limit: Option<u64>,
    /// The messages its node holds for the turn that is running, by their
    /// ids: each is given to the harness when the action in progress has
    /// returned. Kept in memory only: the node says it again.
    pub held: Vec<String>,
    /// What its node ended after its last turn was stopped, and whether the
    /// node had to end the thread's processes to do it. In memory only.
    pub stopped: Vec<String>,
    pub stopped_processes: bool,
    /// How the record's running turn is held after a limit, kept on disk so
    /// that a hub restarted while it waits goes on counting its tries and
    /// its time rather than starting them again.
    pub retry: Option<KeptRetry>,
    /// How many times in a row the thread's turns were run again after a
    /// passing fault of their provider, and the end it was last run again
    /// from: kept on disk, so a hub restarted meanwhile neither gives the
    /// thread a fresh budget nor runs the same end again (B69).
    pub resumed: Option<KeptResume>,
    /// A fork (`thread.fork`) whose first turn is still owed the
    /// conversation it was copied with: set by the copy, cleared once a
    /// node takes a turn of it (`Meta::ForkCarry`). Kept on disk, so a first
    /// turn refused (its sign-in, a limit, its node) is given it again.
    pub fork_carry: bool,
    /// The record's turn a member stopped, by its id, kept on disk (HC-R2):
    /// a turn stopped is never taken up again by itself, whether its node
    /// crashed, its hub restarted or its host rebooted after the stop.
    /// Read only against the turn that runs now, so a later turn is never
    /// held by an earlier one's stop.
    /// Boxed, as `pending_recovery` is: a view is held across awaits on
    /// the way in, and its size there is kept small.
    pub user_stopped_turn: Option<Box<str>>,
    /// How the last turn its node ended ended, as the node said
    /// (`TurnMark::Ended::how`), kept on disk: both a stop and a cut are
    /// `TurnOutcome::Interrupted`, and only a cut is taken up again.
    pub ended_how: Option<TurnEnd>,
    /// A turn the hub ended while its node was away past `node_away_ms`,
    /// kept on disk (HC-R2 C6): taken up again by itself when the node is
    /// back, unless it was stopped meanwhile; or a turn the hub cut and
    /// still runs, whose carry-on it holds only in memory
    /// ([`PendingRecovery::held`]), so a hub that stops before handing it
    /// loses none of it.
    pub pending_recovery: Option<Box<PendingRecovery>>,
    /// A same-harness handoff (Tier 0) was sent and has not settled done:
    /// its harness's session started fresh, so the next turn is owed the
    /// projected history again whatever its session now says it used
    /// ([`crate::handoff::shrinks`]). Kept on disk.
    pub handoff_owed: bool,
    /// Where its last turn was handed and taken: a machine, or a cloud
    /// sandbox's link. The harness session there is the one that holds its
    /// conversation, so a turn placed anywhere else is handed it whole
    /// (Thread Mobility). Kept on disk; a row from before it reads as its
    /// node ([`ThreadView::prev_host`]).
    pub last_host: Option<Host>,
    /// The fresh session (or fresh start in place of a rotation) its last
    /// such frame was sent, as the hub kept it in memory
    /// ([`crate::session_rotation::FreshSent`]): written before the frame
    /// goes, and never cleared with [`Meta::Sent`], so a hub that restarts
    /// (or forgot what it handed) still says that frame's brief and stamp.
    /// Kept on disk; one that cannot be read is none.
    pub rotation_sent: Option<crate::session_rotation::FreshSent>,
}

/// Where a thread's turn ran: on a machine, or in a cloud sandbox of its
/// own, over that sandbox's link (a new sandbox has a new link).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum Host {
    Node(NodeId),
    Sandbox(NodeId),
}

impl Host {
    /// Where a turn placed on `node` runs: over a sandbox's link when
    /// `in_sandbox`, else on that machine.
    pub fn of(node: &NodeId, in_sandbox: bool) -> Host {
        if in_sandbox {
            Host::Sandbox(node.clone())
        } else {
            Host::Node(node.clone())
        }
    }

    /// As kept on disk: `node:<id>` or `sandbox:<id>`.
    fn to_text(&self) -> String {
        match self {
            Host::Node(node) => format!("node:{node}"),
            Host::Sandbox(link) => format!("sandbox:{link}"),
        }
    }

    /// What [`Host::to_text`] kept; none for anything else (an empty row).
    fn from_text(text: &str) -> Option<Host> {
        let (kind, id) = text.split_once(':')?;
        let id = NodeId::parse(id).ok()?;
        match kind {
            "node" => Some(Host::Node(id)),
            "sandbox" => Some(Host::Sandbox(id)),
            _ => None,
        }
    }
}

/// A thread whose turns were run again after a passing fault of their
/// provider (B69), as kept on disk: how many times in a row (`count`), and
/// the piece that marked the end it was last run again from (`seq`).
///
/// HC-R2 counts crashes beside it: how many crashes of its harness (or
/// boots of its hub or node mid-turn) in a row it was taken up again after
/// with no progress between them (`crash_count`), the last piece of
/// progress counted (`progress_seq`), when it last crashed
/// (`last_crash_at`), and how many pickups its chain of turns had in all
/// (`total_crashes`). Progress resets `crash_count`; only a member's
/// message or the chain's end resets `total_crashes`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptResume {
    pub count: u8,
    pub seq: u64,
    #[serde(default)]
    pub crash_count: u8,
    #[serde(default)]
    pub progress_seq: u64,
    #[serde(default)]
    pub last_crash_at: u64,
    #[serde(default)]
    pub total_crashes: u8,
}

/// A turn to take up again (HC-R2 C6): the record's turn (`turn`), a piece
/// that names it (`seq`), since when (`at`) and why.
///
/// Not `held`: the hub ended it while its node was away, and it is queued
/// again once the node is back. `held`: the record still runs it, cut by
/// the hub, and its carry-on (`text`, under the id `again-{seq}`) waits in
/// memory to be handed; kept until its node begins it, so a hub stopped
/// meanwhile hands it once it is back.
///
/// `parked` (HC-R2 FU R2): its carry-on waits at the head of the thread's
/// queue in the record (`queued`, its id there) for a node to run it, since
/// `at`: let go with one note past `pending_recovery_ttl_ms`, across hub
/// restarts, and a thread in a sandbox wakes it now and then (`wakes`, how
/// many times so far). `kept` (M2): what a member's stop kept of words
/// folded into the hub's carry-on waits in the queue (`queued`) and never
/// runs by itself, a restart or a node coming back among them, until
/// someone acts. `by`: the member whose words were folded into the
/// carry-on (M1), so words kept from it stay theirs after a restart.
/// `folded`: a cut's carry-on folded into the queue (`queued`) while its
/// turn waits for room, kept only for `by`. `unstarted` (HC-R2 FU-2 F3):
/// with `parked`, what waits at the head of the queue (`queued`) is no
/// carry-on but a message a cloud sandbox dropped before its turn began
/// (a member's, a job's end told): woken for as a parked carry-on is, and
/// past its time only refused, with one note, never dropped.
///
/// `parked` false, `held` false (HC-R2 FU-2 F3): a turn cut mid-flight
/// when its node went away. On a cloud sandbox, which only a dispatch
/// wakes or makes again (under a new link, maybe), it is woken for too
/// (`wakes`), not only taken up when that link is back.
///
/// `claims`: the open item claims its thread held (each with its epoch) as
/// it was kept to take up (Token Efficiency HC-R2 claim fencing): a worker
/// none of whose claims (nor any newer one) is its own by the time it would
/// be taken up, no person's words waiting on it, is never taken up beside
/// the item placed again (the runner's `pickup_fenced`). `Some` of none: it
/// held none as it was kept, and nothing fences it. `None`: kept by a hub
/// from before they were, or as its node went away holding none (a lease
/// may have lapsed in the moments before): its thread's last claim ending
/// since then fences it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingRecovery {
    #[serde(default)]
    pub turn: String,
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub at: Millis,
    #[serde(default)]
    pub why: String,
    #[serde(default)]
    pub held: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub parked: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kept: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queued: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<pill_proto::Actor>,
    #[serde(default, skip_serializing_if = "no_wakes")]
    pub wakes: u8,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub folded: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unstarted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claims: Option<Vec<(pill_proto::ItemId, u64)>>,
}

fn no_wakes(wakes: &u8) -> bool {
    *wakes == 0
}

/// A turn held after a limit, as kept on disk: the record's turn it is
/// (`turn`), the piece that marked the end it is held from (`seq`), how
/// many times it has been tried again, since when, and when it is due.
/// `unread`: the message its harness never read, which it is run again
/// with (and which goes back to its queue if it fails), with how many
/// times it was put back already (`requeues`): a hub restarted meanwhile
/// runs it with that message, never with the carry-on in its place.
/// `streak_since`: since when its runs have stopped one after another with
/// nothing written of their own; a row kept before it was said reads as
/// `since` ([`KeptRetry::streak_since`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KeptRetry {
    pub turn: String,
    pub seq: u64,
    pub attempts: u32,
    pub since: Millis,
    #[serde(default, rename = "streak_since", skip_serializing_if = "Option::is_none")]
    pub streak: Option<Millis>,
    pub until: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unread: Option<pill_proto::QueuedMessage>,
    #[serde(default)]
    pub requeues: u8,
}

impl KeptRetry {
    /// Since when its runs have stopped one after another with nothing
    /// written of their own: `since` for a row kept before it was said.
    pub fn streak_since(&self) -> Millis {
        self.streak.unwrap_or(self.since)
    }
}

/// A change to what the hub knows of a thread that does not come from a
/// piece.
#[derive(Clone, Debug)]
pub enum Meta {
    Node(NodeId),
    /// The thread runs in a cloud sandbox, over this link; `None` when it
    /// no longer does. In memory only.
    Link(Option<NodeId>),
    Created(bool),
    /// On no node and made on none: the node it was first run on never
    /// made it (a helper whose leave came too late), so the next message
    /// makes it again wherever it is placed.
    Unplaced,
    Live(LiveState),
    Nudged(u64),
    Stuck(u64),
    /// The hub recorded the turn that began at this piece as over while its
    /// node was away. What the node still sends for it is kept, and its end
    /// when it comes is that turn's and no other's.
    Cut(u64),
    /// The node has the thread's opening, by its digest, sent when the hub
    /// held the thread's pieces up to `at`. Kept only if no compaction done
    /// after `at` has been written: that compaction forgot it.
    Opening { digest: String, at: u64 },
    Sent(String),
    /// The thread's node has this list of tools for it.
    Tools(String),
    /// The hub itself says how the turn ended: its node went away, or the
    /// node refused to start it.
    Outcome { outcome: TurnOutcome, error: Option<String> },
    Gap(u64),
    Context { used: Option<u64>, limit: Option<u64> },
    /// The messages the node holds for a running turn, by their ids.
    Held(Vec<String>),
    /// What the node ended after the thread's turn was stopped.
    Stopped { what: Vec<String>, processes: bool },
    /// How its running turn is held after a limit; `None` once it is not.
    Retry(Option<Box<KeptRetry>>),
    /// Every end up to this piece is accounted for ([`ThreadView::told_seq`]).
    /// Never lowers it.
    Told(u64),
    /// How often in a row its turns were run again after a passing fault of
    /// their provider; `None` once that run is over.
    Resumed(Option<KeptResume>),
    /// Whether a fork's first turn is still owed its conversation
    /// ([`ThreadView::fork_carry`]).
    ForkCarry(bool),
    /// The record's turn a member stopped ([`ThreadView::user_stopped_turn`]).
    UserStopped(Option<String>),
    /// A turn to take up again once its node is back
    /// ([`ThreadView::pending_recovery`]); `None` once it is.
    PendingRecovery(Option<Box<PendingRecovery>>),
    /// [`ThreadView::handoff_owed`].
    HandoffOwed(bool),
    /// [`ThreadView::last_host`]: its turn was taken there.
    LastHost(Host),
    /// [`ThreadView::rotation_sent`].
    RotationSent(Option<crate::session_rotation::FreshSent>),
    /// It lives on no machine now: it moved to a cloud sandbox of its own,
    /// and no piece of it is a machine's any more.
    NoNode,
}

impl Meta {
    /// Kept in memory only: the node says it again when it is back.
    fn in_memory(&self) -> bool {
        matches!(self, Meta::Context { .. } | Meta::Held(_) | Meta::Stopped { .. } | Meta::Link(_))
    }
}

impl ThreadView {
    /// A thread's row with what `view` holds of it live laid over it (as it
    /// is, with no view of it), and when the last line it then shows was
    /// said. The record keeps no such time: a row the transcripts hold
    /// nothing of is weighed by its `last_at`.
    pub fn laid_over(view: Option<ThreadView>, mut thread: pill_proto::Thread) -> (pill_proto::Thread, Option<Millis>) {
        let Some(view) = view else {
            let said_at = thread.last_at;
            return (thread, said_at);
        };
        thread.last_seq = view.last_seq;
        thread.last_line = view.last_line;
        thread.last_at = view.last_at;
        thread.node = view.node;
        if let (Some(used), Some(limit)) = (view.context_used, view.context_limit) {
            let compacts_at = thread.context.as_ref().and_then(|context| context.compacts_at);
            thread.context = Some(pill_proto::ContextUse { used, limit, compacts_at });
        }
        (thread, view.last_line_at)
    }

    /// Where the thread's frames go: the node that holds it, else the
    /// sandbox link that runs it.
    pub fn runner(&self) -> Option<NodeId> {
        self.node.clone().or_else(|| self.link.clone())
    }

    /// Whether `id` (a node or a sandbox link) is what runs the thread.
    pub fn held_by(&self, id: &NodeId) -> bool {
        self.node.as_ref() == Some(id) || self.link.as_ref() == Some(id)
    }

    /// Where its last turn ran, as far as the hub knows: what it noted
    /// ([`ThreadView::last_host`]), else, for a thread from before it was
    /// noted, its node, else its sandbox's link.
    pub fn prev_host(&self) -> Option<Host> {
        self.last_host.clone().or_else(|| self.node.clone().map(Host::Node)).or_else(|| self.link.clone().map(Host::Sandbox))
    }

    /// Whether a thread with a conversation is not made where it runs (its
    /// node lost it, or never made it): its next turn makes it there and
    /// carries the conversation so far, whatever [`ThreadView::host_changed`]
    /// says (a row from before `last_host` reads as its node).
    pub fn owes_carryover(&self) -> bool {
        !self.created && self.last_seq > 0
    }

    /// Whether a turn placed at `now` runs anywhere but where its last turn
    /// ran (another machine, a sandbox from a machine or back, another
    /// sandbox): the session there has none of its conversation, or an
    /// older part of it. Never for a thread that has not run anywhere yet.
    pub fn host_changed(&self, now: &Host) -> bool {
        self.prev_host().is_some_and(|was| &was != now)
    }
}

/// What became of a piece that arrived.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    /// It is the next one. It will be written and then acknowledged.
    Next,
    /// The hub has taken this number before. `have` is the last piece
    /// safely written; a repeat at or below it can be acknowledged at once.
    Repeat { have: u64 },
    /// It is ahead of the next one, so a piece is missing. It is not kept
    /// and not acknowledged. `times` counts how often in a row this thread
    /// has shown a gap: the first times the caller drops the connection, so
    /// that the node sends again from what the hub holds; after that the
    /// thread is marked and its pieces are left with the node.
    Gap { have: u64, times: u32 },
    /// The thread belongs to another node.
    Foreign,
    /// The thread's transcript was dropped ([`Transcripts::forget`]).
    /// Nothing of it is kept, and the node is told it may drop the piece:
    /// a node keeps what it sent until the hub acknowledges it, and would
    /// otherwise send it again on every reconnect. A sandbox link's piece
    /// of such a thread is [`Taken::Foreign`] instead.
    Gone,
}

/// What a thread's gap count is set to once its gap is recorded
/// ([`Meta::Gap`]): past every retry, so no piece beyond the gap drops the
/// connection again or tells anyone again. Set as the store opens for a
/// thread whose recorded gap is still open, so a restarted hub does not
/// retry what it gave up on before.
pub const GAP_RECORDED: u32 = u32::MAX;

/// How long after its watchdog put it back to an earlier copy
/// ([`Transcripts::restored`]) the hub makes a thread it holds nothing of
/// its node's on any piece of it, so that node is named it at 0 in its
/// next welcome and sends again what it keeps: the threads begun after the
/// copy was made. Past it, such a piece is a gap of no node's.
pub const RESTORE_RECLAIM_MS: Millis = pill_proto::wire::HUB_RESTORE_RECENT_MS;

/// The most dropped threads kept in [`forgotten_path`]: a file with more
/// than twice as many is cut back to its newest this many as the store
/// opens. A node lets go of a dropped thread's pieces the first time it
/// sends one ([`Taken::Gone`]), so only one dropped long ago is let out.
pub const FORGOTTEN_KEPT: usize = 100_000;

#[derive(Default)]
struct Mem {
    view: ThreadView,
    /// The last number taken, written or not.
    taken: u64,
    gaps: u32,
    /// Whoever listens to the thread's pieces as they arrive.
    listeners: Vec<mpsc::Sender<Arc<EntryFrame>>>,
}

#[derive(Default)]
struct Counts {
    taken: AtomicU64,
    written: AtomicU64,
    repeats: AtomicU64,
    gaps: AtomicU64,
    foreign: AtomicU64,
    writes: AtomicU64,
    failed_writes: AtomicU64,
    last_write_us: AtomicU64,
    longest_write_us: AtomicU64,
    largest_write: AtomicU64,
    heard: AtomicU64,
    let_go: AtomicU64,
}

/// The store's counts since the hub started.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Tally {
    pub threads: u64,
    /// Pieces taken as the next of their thread.
    pub taken: u64,
    /// Pieces safely written.
    pub written: u64,
    pub repeats: u64,
    pub gaps: u64,
    pub foreign: u64,
    /// How many writes those pieces went in.
    pub writes: u64,
    pub failed_writes: u64,
    pub last_write_us: u64,
    pub longest_write_us: u64,
    pub largest_write: u64,
    /// Listeners to threads now; pieces handed to a listener as they
    /// arrived; and listeners let go because they had no room for one.
    pub listeners: u64,
    pub heard: u64,
    pub let_go: u64,
}

/// What the store holds in memory, shared with its writer.
///
/// Locks nest in one order only: `threads`, then `runs`, then `forgotten`
/// (each optional). `asks` is only ever held alone. So a thread checked
/// as not forgotten under `threads` (or `runs`) cannot be forgotten, and
/// let go, before what is done under that lock is done.
struct Shared {
    threads: Mutex<HashMap<ThreadId, Mem>>,
    /// What harnesses have asked and not been answered, by the ask.
    asks: Mutex<HashMap<AskId, OpenAsk>>,
    /// The harness and model the hub last started a turn of each thread on
    /// (`runs_on`): written into a start the node sends without them. Kept
    /// apart from `threads`, where a thread's entry means its transcript has
    /// begun.
    #[allow(clippy::type_complexity)]
    runs: Mutex<HashMap<ThreadId, (Option<String>, Option<String>)>>,
    /// Threads whose transcripts were dropped ([`Transcripts::forget`]):
    /// nothing more of them is taken, kept or written, so a piece or a
    /// change still on its way never brings one back. Kept beside the store
    /// ([`forgotten_path`]) and read again as it opens, so a node's piece of
    /// one is [`Taken::Gone`] after a restart (or a restore) too, never a
    /// gap of a thread the hub seems to have lost; a hub opened again also
    /// drops the removed hidden workers once more from the record's gone
    /// rows ([`Transcripts::forget_removed`]).
    forgotten: Mutex<HashSet<ThreadId>>,
    /// Threads whose agent's first words or action the runner waits to hear
    /// of ([`Transcripts::tell_first_output`]).
    output_awaited: Mutex<HashSet<ThreadId>>,
    /// Which threads called a retention-bound integration, and owe their
    /// sessions a purge ([`RETENTION_SCHEMA`]).
    retention: Mutex<RetentionState>,
    /// Where the hub keeps attachments ([`Transcripts::set_uploads_dir`]),
    /// and the kept reply pictures of threads dropped before it was said,
    /// let go once it is.
    uploads: Mutex<KeptUploads>,
    counts: Counts,
}

/// Whether a piece is the agent's own words or doing: its model has
/// answered, its harness long started. Never what was said to it, nor what
/// the node or the hub notes of its thread.
fn is_output(entry: &EntryBody) -> bool {
    matches!(entry, EntryBody::Text { .. } | EntryBody::Thinking { .. } | EntryBody::Action { .. } | EntryBody::Ask { .. })
}

/// The most kept pictures of dropped threads held before where they are
/// kept is known.
const KEPT_OWED_MOST: usize = 65_536;

/// [`Shared::uploads`].
#[derive(Default)]
struct KeptUploads {
    dir: Option<PathBuf>,
    owed: Vec<String>,
}

/// Lets go of the attachments a dropped thread's replies kept
/// ([`crate::attachments::forget`]: their bytes go once no other id keeps
/// them), apart from the writer: never holding up a write.
fn let_go_kept(uploads: PathBuf, atts: Vec<String>) {
    if atts.is_empty() {
        return;
    }
    let spawned = std::thread::Builder::new().name("pill-kept-pictures".into()).spawn(move || {
        for att in atts {
            if let Ok(id) = pill_proto::AttachmentId::parse(&att) {
                crate::attachments::forget(&uploads, &id);
            }
        }
    });
    if let Err(err) = spawned {
        eprintln!("pill-hub: a dropped thread's kept pictures could not be let go: {err}");
    }
}

impl Shared {
    /// Lets go of a dropped thread's kept reply pictures: now when where
    /// they are kept is known, else once it is.
    fn let_go_kept(&self, atts: Vec<String>) {
        if atts.is_empty() {
            return;
        }
        let mut uploads = self.uploads.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match uploads.dir.clone() {
            Some(dir) => {
                drop(uploads);
                let_go_kept(dir, atts);
            }
            // Held for when it is (a shadow never says it: held boundedly).
            None => {
                let room = KEPT_OWED_MOST.saturating_sub(uploads.owed.len());
                uploads.owed.extend(atts.into_iter().take(room));
            }
        }
    }

    fn retention(&self) -> std::sync::MutexGuard<'_, RetentionState> {
        self.retention.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn threads(&self) -> std::sync::MutexGuard<'_, HashMap<ThreadId, Mem>> {
        self.threads.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[allow(clippy::type_complexity)]
    fn runs(&self) -> std::sync::MutexGuard<'_, HashMap<ThreadId, (Option<String>, Option<String>)>> {
        self.runs.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn asks(&self) -> std::sync::MutexGuard<'_, HashMap<AskId, OpenAsk>> {
        self.asks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn forgotten(&self) -> std::sync::MutexGuard<'_, HashSet<ThreadId>> {
        self.forgotten.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn output_awaited(&self) -> std::sync::MutexGuard<'_, HashSet<ThreadId>> {
        self.output_awaited.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn is_forgotten(&self, thread: &ThreadId) -> bool {
        self.forgotten().contains(thread)
    }

    /// Lets go of everything held in memory of a thread whose transcript
    /// was dropped.
    fn let_go(&self, thread: &ThreadId) {
        {
            let mut retention = self.retention();
            retention.taints.remove(thread);
            retention.pending.remove(thread);
            retention.history.remove(thread);
        }
        self.threads().remove(thread);
        self.runs().remove(thread);
        self.output_awaited().remove(thread);
        self.asks().retain(|_, open| open.thread != *thread);
    }

    /// Marks `thread` forgotten and lets go of what is held of it in
    /// memory, under `threads` and `runs` both (in their order), so nothing
    /// checked as not forgotten under either brings it back. Says whether
    /// anything of it was held.
    fn mark_forgotten(&self, thread: &ThreadId) -> bool {
        let held = {
            let mut threads = self.threads();
            let mut runs = self.runs();
            self.forgotten().insert(thread.clone());
            let in_threads = threads.remove(thread).is_some();
            let in_runs = runs.remove(thread).is_some();
            in_threads || in_runs
        };
        self.asks().retain(|_, open| open.thread != *thread);
        held
    }
}

/// What a harness asked in the middle of a turn, and waits on.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenAsk {
    pub thread: ThreadId,
    /// The piece that opened it.
    pub seq: u64,
    pub detail: AskDetail,
}

/// What a write did to the asks that are open, in the order it did it.
enum AskOp {
    Open(AskId, OpenAsk),
    Close(AskId),
    /// A thread's turn ended: nothing it asked is waited on any more.
    CloseAll(ThreadId),
}

/// How many distilled briefs are kept per thread
/// ([`Transcripts::keep_projection`]): its newest.
pub const PROJECTIONS_KEPT: usize = 4;

/// What a handoff's distilled brief is kept under
/// ([`Transcripts::projection`]): the thread's version it was compiled
/// for (a `thread.edit` makes another, so a brief never outlives the
/// version it summarised), the last piece of the part it distils, the
/// budget it was fitted to (bucketed), and the compiler's own version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProjectionKey {
    pub version: u32,
    pub through_seq: u64,
    pub budget_bucket: u64,
    pub compiler_version: u32,
}

enum Write {
    /// A piece, holding its place among those that may wait.
    Piece { node: NodeId, piece: Box<EntryFrame>, _room: Option<OwnedSemaphorePermit> },
    Meta { thread: ThreadId, change: Meta, done: Option<oneshot::Sender<()>> },
    /// The harness and model the hub starts a thread's next turn on (`runs_on`).
    RunsOn { thread: ThreadId, harness: Option<String>, model: Option<String> },
    /// A handoff's distilled brief of a thread's older part, kept beside
    /// its transcript ([`Transcripts::keep_projection`]).
    Projection { thread: ThreadId, key: ProjectionKey, brief: String, brief_tokens: u64, at: Millis },
    /// Where a thread's slot was left by a handoff (NH-3), or (None) that
    /// it is weighed for a resume no longer; `slot` None: every slot of it.
    LeftSlot { thread: ThreadId, slot: Option<String>, left: Option<crate::handoff::LeftSlot> },
    /// A frame for a node, sent once everything before it is on disk: on
    /// connection `on` alone, where it names one.
    Send { node: NodeId, on: Option<u64>, frame: String },
    Flush(oneshot::Sender<()>),
    /// Drops a thread's transcript whole ([`Transcripts::forget`]).
    Forget(ThreadId),
    /// A part of a fork's copy, written as its own write so the copy of a
    /// long thread never holds the writer up for long
    /// ([`Transcripts::fork_copy`]). The last part says how the copy ends.
    ForkChunk { dest: ThreadId, rows: Vec<ForkRow>, finish: Option<Box<ForkFinish>>, upto: u64, done: Option<oneshot::Sender<Result<ForkCopyStats, String>>> },
    /// Answered once everything handed in before it is written and Memory's
    /// index has caught up with every piece on disk
    /// ([`Transcripts::index_settled`]).
    Settle(oneshot::Sender<()>),
    /// A change to which threads called a retention-bound integration, or
    /// owe their sessions a purge ([`Transcripts::taint`]).
    Retention(RetentionWrite),
    /// Redacts every action [`RetentionOrder`] matches, after every piece
    /// handed in before it, in a transaction of its own
    /// ([`Transcripts::redact_retention`]).
    RedactRetention { order: Box<RetentionOrder>, done: oneshot::Sender<Result<RetentionRedacted, String>> },
    /// Says a block of a thread's text again in place, after every piece
    /// handed in before it, in a transaction of its own
    /// ([`Transcripts::rewrite_text_block`]).
    RewriteTextBlock { rewrite: Box<TextBlockRewrite>, done: oneshot::Sender<Result<bool, String>> },
}

/// One run of a block of a thread's text as a turn wrote it
/// ([`Transcripts::turn_text_blocks`]): its streamed pieces, numbered one
/// after another with nothing between them, in order. A block of 0 is one
/// piece alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnTextBlock {
    pub block: u64,
    pub pieces: Vec<TextPiece>,
}

/// One streamed piece of text: its number and what it says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextPiece {
    pub seq: u64,
    pub text: String,
}

impl TurnTextBlock {
    /// Its pieces' text, joined as every reader joins them.
    pub fn text(&self) -> String {
        self.pieces.iter().map(|piece| piece.text.as_str()).collect()
    }
}

/// A run of text whose pieces are said again, each in place
/// ([`Transcripts::rewrite_text_block`]): `pieces` the ones that change,
/// each `(seq, old_text, new_text)`, none moving text from one piece to
/// another, so a reader holding any mix of its old and new pieces joins
/// them whole. Changed only where every one still says its `old_text`.
/// `kept` the kept pictures (`(path, attachment)`) it names, the newest
/// kept for each path; `kept_atts` every attachment kept for it, so the
/// thread's drop lets them go. Both are kept for the thread in the same
/// transaction, `kept` only when the text is as read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextBlockRewrite {
    pub thread: ThreadId,
    pub block: u64,
    pub pieces: Vec<(u64, String, String)>,
    pub kept: Vec<(String, String)>,
    pub kept_atts: Vec<String>,
    pub at: Millis,
}

/// Whether an action's call is one of a retention-bound integration's: its
/// `tool_id` (`mcp:<server>:<tool>`, `mcp__<server>__<tool>`,
/// `integration_exec`, `codemode`, a subagent's step's tool) and what it
/// was given, when kept.
pub type RetentionMatch = Arc<dyn Fn(&str, Option<&serde_json::Value>) -> bool + Send + Sync>;

/// Which integration (and profile) a redaction is for, as the store's own
/// records of it are read: the threads that called it, and the tools they
/// called it by (a harness that names a tool bare, as Antigravity does).
/// A profile's takes the calls under no profile too only with
/// `include_bare` (the integration's sole or default profile).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetentionScope {
    pub integration_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    #[serde(default)]
    pub include_bare: bool,
}

impl RetentionScope {
    /// Whether a call recorded under `profile` (`""` for none) is in it.
    pub fn takes_profile(&self, profile: &str) -> bool {
        match &self.profile_id {
            None => true,
            Some(own) => profile == own || (self.include_bare && profile.is_empty()),
        }
    }

    /// Whether a subagent's or a Code Mode call's step of `tool`, given
    /// `input`, is taken by the integration its node said it used, where
    /// what it was given can't be read (a node from before cut a large call
    /// whole to words, or kept none) or no longer says what it called
    /// ([`crate::retention::names_no_call`]): only the whole integration's,
    /// since that names no profile. A shell command that ran an
    /// integration's own program, and asking for access to one (by any
    /// spelling of it), are no call of it.
    fn takes_unread(&self, tool: &str, input: Option<&serde_json::Value>, integration: Option<&str>) -> bool {
        use pill_proto::tool_run::{normalized_name, served, untitled};
        self.profile_id.is_none()
            && input.is_none_or(|input| input.is_string() || crate::retention::names_no_call(input))
            && !matches!(normalized_name(untitled(tool), &served).as_str(), "exec" | "integration_request_access")
            && integration.is_some_and(|id| id.eq_ignore_ascii_case(&self.integration_id))
    }
}

/// One redaction ([`Transcripts::redact_retention`]): what it matches,
/// over which actions, and the purge it is the first stage of, kept with
/// what it found in its transaction.
pub struct RetentionOrder {
    pub matcher: RetentionMatch,
    pub scope: RetentionScope,
    pub span: RetentionSpan,
    /// When it was ordered: the time the purges it owes are owed from.
    pub at: Millis,
    pub job: Option<RetentionJob>,
}

/// Which stages of a purge are done ([`RetentionJob`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetentionStages {
    #[serde(default)]
    pub transcripts: bool,
    #[serde(default)]
    pub record: bool,
    #[serde(default)]
    pub documents: bool,
    #[serde(default)]
    pub sessions: bool,
}

/// A purge owed for an integration's retention policy, kept on disk
/// before any of it runs and until all of it ran (`crate::retention`):
/// replayed when the hub starts, and on its tick, from the stage it was at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetentionJob {
    pub id: String,
    pub scope: RetentionScope,
    /// What it matches, as `crate::retention::Matcher` keeps it.
    pub matcher: serde_json::Value,
    pub span: RetentionSpan,
    /// Synced documents too (a disconnect's).
    #[serde(default)]
    pub documents: bool,
    /// A `derived_max_days` sweep's (its span's `before` its cut-off), not a
    /// disconnect's (its span's `before` when it was disconnected).
    #[serde(default)]
    pub sweep: bool,
    /// The threads it reaches, each since when, found by its first stage.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub threads: Vec<RetentionThread>,
    #[serde(default)]
    pub done: RetentionStages,
    #[serde(default)]
    pub attempts: u32,
    /// A disconnect's second pass, a while after its first, for calls in
    /// flight and writes deferred: run once.
    #[serde(default)]
    pub reconciled: bool,
    /// Not run again before.
    #[serde(default)]
    pub due_at: Millis,
    pub created_at: Millis,
    /// The page contents (`sha256:…`) its record stage took, kept here
    /// before the record let go of them and until the hub has (each no page
    /// names deleted from where it keeps pages): a hub stopped between the
    /// two lets go of them when the job runs again
    /// (`crate::retention::purge_record`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub page_blobs: Vec<String>,
    /// The files the hub keeps (`att_…`) that the asks its record stage
    /// took showed, each kept by the thread that asked, kept here as
    /// [`RetentionJob::page_blobs`] is until the hub let go of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept_files: Vec<String>,
    /// How many times its record stage could not let go of all of
    /// [`RetentionJob::page_blobs`] and [`RetentionJob::kept_files`]: past
    /// `crate::retention::LET_GO_ATTEMPTS_MOST` what is left is said in the
    /// hub's log and left to the sweep of what no page names, so a lasting
    /// fault never holds the purge (and its integration's next sweep) back.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub let_go_attempts: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Which actions a redaction reads, by when they were written: after
/// `after` (an earlier sweep read those), at or before `before`. Both none:
/// every one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetentionSpan {
    pub after: Option<Millis>,
    pub before: Option<Millis>,
}

/// What an action redacted for an integration's retention policy says in
/// place of its label.
pub const REDACTED_ACTION_LABEL: &str = "Redacted per integration retention policy";

/// What [`Transcripts::redact_retention`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RetentionRedacted {
    /// Action blocks redacted.
    pub blocks: u64,
    /// Their pieces rewritten.
    pub pieces: u64,
    /// What they were given and returned, deleted.
    pub details: u64,
    /// Memory's entries of them (and of the words redacted), deleted.
    pub said_rows: u64,
    /// Entries of the agent's own words (and compaction and handoff
    /// summaries) redacted in the threads it reaches, within the window
    /// each reached it: what was said there may quote what it was given.
    pub texts: u64,
    /// Their pieces rewritten.
    pub text_pieces: u64,
    /// Every other action in those windows (none of the integration's own,
    /// redacted whole above) whose words were scrubbed: its quoted label,
    /// what it was given and returned, its subagent's task and steps. What
    /// it was (its tool, state, kind, job, exit) is kept, so it still shows
    /// as the action it was ([`scrub_action`]).
    pub actions_scrubbed: u64,
    /// The threads they were in.
    pub threads: Vec<ThreadId>,
    /// Every thread the purge reaches (those, and those that called it in
    /// their sessions), each since it first called it: owed a session
    /// purge in the same transaction.
    pub purge: Vec<RetentionThread>,
    /// The purge it was the first stage of, as kept now.
    pub job: Option<RetentionJob>,
}

/// One integration (and profile, `""` for none) a thread called that
/// bounds what Pill keeps of its data: since when, and when last.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Taint {
    integration: String,
    profile: String,
    first_at: Millis,
    last_at: Millis,
}

/// What the store keeps of retention, in memory as on disk.
#[derive(Default)]
struct RetentionState {
    taints: HashMap<ThreadId, Vec<Taint>>,
    /// Threads whose harness sessions must be purged (or a fresh session
    /// started) before anything else is sent to them, each since when.
    pending: HashMap<ThreadId, Millis>,
    /// Purges owed, by id ([`RetentionJob`]).
    jobs: BTreeMap<String, RetentionJob>,
    /// Each integration's `derived_max_days` sweep: how far it is done.
    swept: HashMap<String, Millis>,
    /// Taints cleared with their sessions, each as `first_at` to the time it
    /// was cleared (`last_at`): what the thread kept between is still of
    /// the integration (the Assistant's memory of it), though its session
    /// holds none of it now. Let go once a purge took that window.
    history: HashMap<ThreadId, Vec<Taint>>,
}

/// The threads that called `scope`'s integration in their sessions, as
/// `retention` holds them ([`Transcripts::tainted_threads`]): each still
/// tainted with no `last_at`, and each whose taint was cleared with its
/// session since with the time it was (`last_at`), so the Assistant's
/// memory it kept in between is still taken. With `before`, only those
/// that first called it at or before it.
fn tainted_in(retention: &RetentionState, scope: &RetentionScope, before: Option<Millis>) -> Vec<RetentionThread> {
    let takes = |t: &&Taint| t.integration == scope.integration_id && scope.takes_profile(&t.profile) && before.is_none_or(|before| t.first_at <= before);
    let mut out: BTreeMap<ThreadId, RetentionThread> = BTreeMap::new();
    for (thread, taints) in &retention.taints {
        if let Some(first_at) = taints.iter().filter(takes).map(|t| t.first_at).min() {
            out.insert(thread.clone(), RetentionThread { thread: thread.clone(), first_at, last_at: None });
        }
    }
    for (thread, cleared) in &retention.history {
        for t in cleared.iter().filter(takes) {
            match out.get_mut(thread) {
                Some(kept) => {
                    kept.first_at = kept.first_at.min(t.first_at);
                    kept.last_at = kept.last_at.map(|last| last.max(t.last_at));
                }
                None => {
                    out.insert(thread.clone(), RetentionThread { thread: thread.clone(), first_at: t.first_at, last_at: Some(t.last_at) });
                }
            }
        }
    }
    out.into_values().collect()
}

/// A taint held, into those of a thread: one per integration and profile,
/// from the earliest call to the latest (as `thread_retention` keeps them).
fn merge_held(taints: &mut Vec<Taint>, t: Taint) {
    match taints.iter_mut().find(|kept| kept.integration == t.integration && kept.profile == t.profile) {
        Some(kept) => {
            kept.first_at = kept.first_at.min(t.first_at);
            kept.last_at = kept.last_at.max(t.last_at);
        }
        None => taints.push(t),
    }
}

/// A taint cleared, into a thread's history: one per integration, profile
/// and time it was cleared, from the earliest call (as
/// `thread_retention_history` keeps them).
fn merge_cleared(history: &mut Vec<Taint>, t: Taint) {
    match history.iter_mut().find(|kept| kept.integration == t.integration && kept.profile == t.profile && kept.last_at == t.last_at) {
        Some(kept) => kept.first_at = kept.first_at.min(t.first_at),
        None => history.push(t),
    }
}

/// Two windows of one thread as one: the earliest start, and the latest end
/// (none, still tainted, wins).
fn widen(kept: &mut RetentionThread, more: &RetentionThread) {
    kept.first_at = kept.first_at.min(more.first_at);
    kept.last_at = match (kept.last_at, more.last_at) {
        (Some(a), Some(b)) => Some(a.max(b)),
        _ => None,
    };
}

/// The names a thread was seen calling an integration by: its tools', and
/// its servers' ([`SEEN_SERVER`]).
struct Seen {
    /// Since when it called any.
    since: Millis,
    names: HashMap<String, SeenName>,
}

/// When a thread's calls by a name it was seen calling an integration by
/// ([`Seen`]) are the integration's (for one profile's purge, that
/// profile's).
struct SeenName {
    /// When it was first seen.
    first: Millis,
    /// For a server's name a sibling of the purged profile was called by
    /// too: up to when it may be the sibling's that had it before, and from
    /// when on the one's that had it after. None: no sibling did.
    after: Option<Millis>,
    until: Option<Millis>,
}

impl Seen {
    /// What is kept of the name `tool` calls it by: its server's
    /// ([`SEEN_SERVER`]), or a bare tool's ([`bare_name`]).
    fn named(&self, tool: &str) -> Option<&SeenName> {
        match crate::retention::server_called(tool) {
            Some(server) => self.names.get(&format!("{SEEN_SERVER}{server}")),
            None => self.names.get(tool).filter(|_| bare_name(tool)),
        }
    }
}

impl SeenName {
    /// Whether an action by it at `at` is one.
    fn takes(&self, at: Millis) -> bool {
        at.saturating_add(SEEN_SKEW_MS) >= self.first && self.after.is_none_or(|after| at > after) && self.until.is_none_or(|until| at < until)
    }
}

/// Before the name of a server a thread was seen calling an integration
/// by, kept among the names of its tools (`thread_retention_tool`): never
/// a bare tool's name ([`bare_name`]).
const SEEN_SERVER: &str = "mcp:";

/// How far a node's clock may lead the hub's: an action's first piece may
/// say a time a little before the hub saw its call.
const SEEN_SKEW_MS: Millis = 2 * 60_000;

/// Whether `tool` is a bare name a harness gave a server's tool (as
/// Antigravity does), to be matched by the names a thread was seen calling:
/// never one that says what it is (`mcp:`/`mcp__` names, Pill's own
/// `integration_exec`, a Code Mode tool, `agent`, `tool_run`), which the
/// integration's matcher takes or leaves by what it was given.
fn bare_name(tool: &str) -> bool {
    !tool.is_empty() && !tool.starts_with("mcp:") && !tool.starts_with("mcp__") && !matches!(tool, "integration_exec" | "agent") && !script_tool(tool) && tool != pill_proto::tool_run::TOOL_RUN
}

/// Whether `tool` names a Code Mode tool by its name alone
/// ([`pill_proto::transcript::is_code_mode_tool`]): every one but `exec`,
/// which is also an ordinary shell command's, and is a Code Mode call only
/// where its detail shows it was given a script
/// ([`pill_proto::transcript::is_code_mode_call`]).
fn script_tool(tool: &str) -> bool {
    tool != "exec" && pill_proto::transcript::is_code_mode_tool(tool)
}

/// What one redaction did, what it did to Memory's due long entries, and
/// the threads whose last line it changed ([`Writer::redact_retention`]).
type Redacted = (RetentionRedacted, said::Flushed, Vec<(ThreadId, SaidLine)>);

enum RetentionWrite {
    /// `names`: those it was called by, its tool's and its server's
    /// ([`SEEN_SERVER`]), kept for the transcript (never cleared with the
    /// session: its actions name it until redacted).
    Taint { thread: ThreadId, integration: String, profile: String, names: Vec<String>, at: Millis },
    /// Its session was purged, or started fresh with no brief: what it
    /// called up to `as_of` is no longer in its context, and it owes no
    /// purge owed by then; with `reset_opening`, its node has no opening.
    Clear { thread: ThreadId, as_of: Millis, reset_opening: bool },
    Pending(Vec<ThreadId>, Millis),
    /// The cleared taints `scope` covers (with `cleared_before`, only those
    /// cleared by then; with `started_before`, only those begun by then)
    /// are let go: a purge took their window.
    PruneHistory { scope: RetentionScope, cleared_before: Option<Millis>, started_before: Option<Millis> },
    /// A purge kept, or (none) done.
    Job { id: String, body: Option<String> },
    Swept { integration: String, at: Millis },
}

/// What a fork's copy is of ([`Transcripts::fork_copy`]).
#[derive(Clone, Debug)]
struct ForkOrder {
    source: ThreadId,
    dest: ThreadId,
    versions: Vec<pill_proto::ThreadVersion>,
    version: u32,
    upto: Option<u64>,
}

/// What a fork's copy wrote ([`Transcripts::fork_copy`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ForkCopyStats {
    /// The pieces the new thread holds, numbered 1 to this with no gap.
    pub pieces: u64,
    /// The source's last piece the copy reached: `upto`, or its last piece
    /// written when none was named.
    pub upto: u64,
    /// The new thread's last line and when its last piece was said, as its
    /// row shows them before its first turn.
    pub last_line: String,
    pub last_at: Option<Millis>,
}

/// How much a fork's copy takes ([`Transcripts::fork_copy_within`]): a
/// source past `pieces` or `bytes` (its pieces and what is kept beside
/// them) is refused, and the copy is written `chunk` pieces at a time.
#[derive(Clone, Copy, Debug)]
pub struct ForkLimits {
    pub pieces: usize,
    pub bytes: usize,
    pub chunk: usize,
}

impl Default for ForkLimits {
    fn default() -> Self {
        ForkLimits { pieces: 100_000, bytes: 256 * 1024 * 1024, chunk: 1_000 }
    }
}

/// Why a fork is refused for its size.
pub const FORK_TOO_LONG: &str = "this thread is too long to copy into a fork";

/// A piece of a fork's copy as it is written: numbered for the new thread,
/// its block renumbered with it, its body as kept.
#[derive(Clone, Debug)]
struct ForkRow {
    seq: u64,
    at: Millis,
    block: u64,
    open: bool,
    body: String,
    entry: Option<EntryBody>,
    beside: Option<String>,
}

/// How a fork's copy ends: what its view starts from.
#[derive(Clone, Debug, Default)]
struct ForkFinish {
    pieces: u64,
    started_seq: u64,
    ended_seq: u64,
    outcome: Option<TurnOutcome>,
    error: Option<String>,
    last_at: Option<Millis>,
    /// Whose retention taint the copy carries, and how far.
    taint: Option<ForkTaint>,
}

/// What a fork's copy carries of its source's retention taint
/// ([`Writer::fork_retention`]): the source, the time of the last of its
/// pieces the copy reached (none: the copy is of all of it), and how far
/// each integration's `derived_max_days` sweep was done before the copy
/// read them (a sweep done after it is never counted).
#[derive(Clone, Debug)]
struct ForkTaint {
    source: ThreadId,
    upto: Option<Millis>,
    swept: HashMap<String, Millis>,
}

/// What a fork carries of its source's retention taint, as it is written
/// ([`Writer::fork_retention`]): taken into memory once it is on disk.
#[derive(Debug)]
struct ForkCarried {
    thread: ThreadId,
    /// The source's taints still held, each bounded by the copy's end.
    held: Vec<Taint>,
    /// The source's taints cleared with its session, each to when it was
    /// cleared (`last_at`), bounded by the copy's end.
    cleared: Vec<Taint>,
}

/// A fork's copy read and laid out, before anything is written.
struct ForkPrepared {
    /// What the new thread holds already: a fork told again.
    held: u64,
    upto: u64,
    rows: Vec<ForkRow>,
    finish: ForkFinish,
}

struct Inner {
    path: PathBuf,
    shared: Arc<Shared>,
    tx: mpsc::UnboundedSender<Write>,
    /// How many more pieces may wait to be written. Only pieces wait for
    /// room: what the hub itself has to say is never held up behind them.
    room: Arc<Semaphore>,
    readers: Readers,
    /// Until when (ms) a piece of a thread the hub holds nothing of makes
    /// it its node's even out of order ([`Transcripts::restored`]): 0, the
    /// hub was not put back to an earlier copy, and such a piece is a gap
    /// of no node's.
    reclaim_until: AtomicI64,
    /// The watchdog's last restore of the hub's databases, said in every
    /// node's welcome ([`Transcripts::restored`]).
    restore: Mutex<Option<pill_proto::wire::HubRestored>>,
}

#[derive(Clone)]
pub struct Transcripts {
    inner: Arc<Inner>,
}

/// How the store writes.
#[derive(Clone, Copy, Debug)]
pub struct Grouping {
    /// The least time between two writes.
    pub every: Duration,
    /// The most pieces in one write.
    pub most: usize,
    /// How many pieces may wait before nodes are made to wait.
    pub backlog: usize,
}

const SCHEMA: &str = "\
CREATE TABLE IF NOT EXISTS thread (\
    id INTEGER PRIMARY KEY,\
    thread TEXT NOT NULL UNIQUE,\
    node TEXT,\
    created INTEGER NOT NULL DEFAULT 0,\
    last_seq INTEGER NOT NULL DEFAULT 0,\
    last_line TEXT NOT NULL DEFAULT '',\
    last_at INTEGER,\
    turn_open INTEGER NOT NULL DEFAULT 0,\
    started_seq INTEGER NOT NULL DEFAULT 0,\
    ended_seq INTEGER NOT NULL DEFAULT 0,\
    outcome TEXT,\
    error TEXT,\
    live TEXT,\
    nudged_seq INTEGER NOT NULL DEFAULT 0,\
    stuck_seq INTEGER NOT NULL DEFAULT 0,\
    opening TEXT NOT NULL DEFAULT '',\
    gap_at INTEGER NOT NULL DEFAULT 0,\
    sent TEXT NOT NULL DEFAULT '',\
    cut_seq INTEGER NOT NULL DEFAULT 0,\
    compacted_seq INTEGER NOT NULL DEFAULT 0,\
    retry TEXT NOT NULL DEFAULT '',\
    resumed TEXT NOT NULL DEFAULT '',\
    told_seq INTEGER NOT NULL DEFAULT 0,\
    tools TEXT NOT NULL DEFAULT '',\
    user_stopped_turn TEXT NOT NULL DEFAULT '',\
    ended_how TEXT NOT NULL DEFAULT '',\
    pending_recovery TEXT NOT NULL DEFAULT '',\
    handoff_owed INTEGER NOT NULL DEFAULT 0,\
    last_host TEXT NOT NULL DEFAULT '',\
    fork_carry INTEGER NOT NULL DEFAULT 0,\
    rotation_sent TEXT NOT NULL DEFAULT '',\
    last_line_at INTEGER);\
CREATE TABLE IF NOT EXISTS piece (\
    t INTEGER NOT NULL, seq INTEGER NOT NULL, at INTEGER NOT NULL,\
    block INTEGER NOT NULL, open INTEGER NOT NULL, body TEXT NOT NULL,\
    PRIMARY KEY (t, seq)) WITHOUT ROWID;\
CREATE TABLE IF NOT EXISTS detail (\
    t INTEGER NOT NULL, seq INTEGER NOT NULL, body TEXT NOT NULL,\
    PRIMARY KEY (t, seq)) WITHOUT ROWID;\
CREATE TABLE IF NOT EXISTS ask (\
    ask TEXT PRIMARY KEY, t INTEGER NOT NULL, seq INTEGER NOT NULL) WITHOUT ROWID;\
CREATE INDEX IF NOT EXISTS ask_thread ON ask (t);\
CREATE INDEX IF NOT EXISTS piece_thread_block ON piece (t, block, seq);\
CREATE TABLE IF NOT EXISTS said2 (\
    id INTEGER PRIMARY KEY,\
    t INTEGER NOT NULL,\
    key TEXT NOT NULL,\
    seq INTEGER NOT NULL,\
    last_seq INTEGER NOT NULL,\
    block INTEGER NOT NULL,\
    first_at INTEGER NOT NULL,\
    at INTEGER NOT NULL,\
    kind TEXT NOT NULL,\
    speaker TEXT NOT NULL,\
    long INTEGER NOT NULL DEFAULT 0,\
    UNIQUE (t, key));\
CREATE INDEX IF NOT EXISTS said2_at ON said2 (at DESC);\
CREATE INDEX IF NOT EXISTS said2_thread ON said2 (t);\
CREATE VIRTUAL TABLE IF NOT EXISTS piece_fts2 USING fts5 (t_tok, text, alt, tokenize = 'unicode61 remove_diacritics 2', prefix = '1 2 3');\
CREATE VIRTUAL TABLE IF NOT EXISTS long_fts2 USING fts5 (text, content = '', contentless_delete = 1, tokenize = 'unicode61 remove_diacritics 2', prefix = '1 2 3');\
CREATE TABLE IF NOT EXISTS long_due2 (id INTEGER PRIMARY KEY, t INTEGER NOT NULL);\
CREATE INDEX IF NOT EXISTS long_due2_t ON long_due2 (t, id);\
CREATE TABLE IF NOT EXISTS said_upto2 (t INTEGER PRIMARY KEY, seq INTEGER NOT NULL) WITHOUT ROWID;\
CREATE TABLE IF NOT EXISTS runs_on (thread TEXT PRIMARY KEY, harness TEXT, model TEXT) WITHOUT ROWID;\
CREATE TABLE IF NOT EXISTS handoff_projections (\
    thread TEXT NOT NULL, version INTEGER NOT NULL, through_seq INTEGER NOT NULL,\
    budget_bucket INTEGER NOT NULL, compiler_version INTEGER NOT NULL,\
    brief TEXT NOT NULL, brief_tokens INTEGER NOT NULL, created_at INTEGER NOT NULL,\
    PRIMARY KEY (thread, version, through_seq, budget_bucket, compiler_version)) WITHOUT ROWID;\
CREATE TABLE IF NOT EXISTS handoff_left_slots (\
    thread TEXT NOT NULL, slot TEXT NOT NULL, node TEXT NOT NULL, harness TEXT NOT NULL,\
    version INTEGER NOT NULL, through_seq INTEGER NOT NULL, used_tokens INTEGER, left_at INTEGER NOT NULL,\
    PRIMARY KEY (thread, slot)) WITHOUT ROWID;";

/// Which threads called a retention-bound integration in their current
/// session (`thread_retention`: what the hub stamps on their record
/// writes, and whose sessions a purge reaches), and which owe their
/// harness sessions a purge (`thread_session_purge`). Kept across a
/// restart; made apart from [`SCHEMA`], beside it.
const RETENTION_SCHEMA: &str = "\
CREATE TABLE IF NOT EXISTS thread_retention (\
    thread TEXT NOT NULL, integration_id TEXT NOT NULL, profile_id TEXT NOT NULL DEFAULT '',\
    first_at INTEGER NOT NULL, last_at INTEGER NOT NULL,\
    PRIMARY KEY (thread, integration_id, profile_id)) WITHOUT ROWID;\
CREATE TABLE IF NOT EXISTS thread_session_purge (thread TEXT PRIMARY KEY, since INTEGER NOT NULL) WITHOUT ROWID;\
CREATE TABLE IF NOT EXISTS thread_retention_tool (\
    thread TEXT NOT NULL, integration_id TEXT NOT NULL, profile_id TEXT NOT NULL DEFAULT '',\
    tool_name TEXT NOT NULL, at INTEGER NOT NULL,\
    PRIMARY KEY (thread, integration_id, profile_id, tool_name)) WITHOUT ROWID;\
CREATE TABLE IF NOT EXISTS thread_retention_history (\
    thread TEXT NOT NULL, integration_id TEXT NOT NULL, profile_id TEXT NOT NULL DEFAULT '',\
    first_at INTEGER NOT NULL, cleared_at INTEGER NOT NULL,\
    PRIMARY KEY (thread, integration_id, profile_id, cleared_at)) WITHOUT ROWID;\
CREATE TABLE IF NOT EXISTS retention_job (id TEXT PRIMARY KEY, body TEXT NOT NULL) WITHOUT ROWID;\
CREATE TABLE IF NOT EXISTS retention_swept (integration_id TEXT PRIMARY KEY, swept_to INTEGER NOT NULL) WITHOUT ROWID;";

/// The pictures a thread's replies named by a path where it runs, each
/// kept by the hub after the turn that named it ended
/// ([`crate::reply_media`]): the newest kept file for each path, so a read
/// of that path still answers once the thread's machine or sandbox is away
/// or the file is gone ([`Transcripts::kept_image_for_thread`]). Dropped
/// with the thread's transcript ([`Transcripts::forget`]).
/// Beside it, every attachment the hub kept for a thread's replies, the
/// newest for a path and those it took the place of alike, so a thread's
/// drop lets each go ([`crate::attachments::forget`]), and a thread keeps
/// at most [`crate::reply_media::THREAD_IMAGES_MOST`].
const KEPT_IMAGE_SCHEMA: &str = "\
CREATE TABLE IF NOT EXISTS thread_kept_image (\
    thread TEXT NOT NULL, path TEXT NOT NULL, att_id TEXT NOT NULL, updated_at INTEGER NOT NULL,\
    PRIMARY KEY (thread, path)) WITHOUT ROWID;\
CREATE TABLE IF NOT EXISTS thread_kept_att (\
    thread TEXT NOT NULL, att_id TEXT NOT NULL, created_at INTEGER NOT NULL,\
    PRIMARY KEY (thread, att_id)) WITHOUT ROWID;";

/// Actions alone, by when they were written: what a retention sweep reads
/// through. Guarded by `json_valid`, so a body that is no JSON (written
/// past the hub) never keeps it from being made; made as
/// [`MEMBER_MSG_INDEX`] is all the same: best effort, never what keeps the
/// store from opening. Every query through it says its whole `WHERE`
/// ([`ACTION_WHERE`]), so SQLite takes it.
const ACTION_AT_INDEX: &str = "CREATE INDEX IF NOT EXISTS piece_action_at ON piece (at, t, seq) \
    WHERE json_valid(body) AND json_extract(body, '$.entry.kind') = 'action'";

/// [`ACTION_AT_INDEX`]'s `WHERE`, as each query through it says it.
const ACTION_WHERE: &str = "json_valid(body) AND json_extract(body, '$.entry.kind') = 'action'";

/// The agent's own words, its thinking, and the summaries a compaction or
/// a handoff carried: what a retention purge scrubs in a thread it
/// reaches, read by thread and time within the window it was reached
/// ([`Writer::redact_words`]), through [`WORDS_AT_INDEX`].
const WORDS_WHERE: &str = "json_valid(body) AND json_extract(body, '$.entry.kind') IN ('text', 'thinking', 'compaction', 'handoff')";

/// [`WORDS_WHERE`]'s pieces by thread and time: a purge reads a thread's
/// window of them, never the whole thread. Made as [`ACTION_AT_INDEX`] is:
/// best effort, never what keeps the store from opening.
const WORDS_AT_INDEX: &str = "CREATE INDEX IF NOT EXISTS piece_words_at ON piece (t, at, seq) \
    WHERE json_valid(body) AND json_extract(body, '$.entry.kind') IN ('text', 'thinking', 'compaction', 'handoff')";

/// The members' messages alone, by thread and piece: what
/// [`Transcripts::member_history`] reads through. Made apart from
/// [`SCHEMA`], after it: a store holding a piece whose body is no JSON
/// cannot build it, and still opens (the read then fails, and the app
/// steps through what it holds).
const MEMBER_MSG_INDEX: &str = "CREATE INDEX IF NOT EXISTS piece_member_msg ON piece (t, seq DESC) \
    WHERE json_extract(body, '$.entry.kind') = 'message' \
    AND json_extract(body, '$.entry.from.kind') = 'member'";

/// A member's messages in a thread, newest first, below a piece: through
/// the partial index on members' messages alone (`piece_member_msg`), named
/// so a store with no statistics never walks the whole thread instead.
/// A block's pieces before a seq, read to tell a compaction's after filled
/// in on its block from a compaction of its own
/// ([`Writer::compaction_done_before`]): through the thread's block index,
/// named so a store with no statistics never walks the thread by its key.
const BLOCK_BEFORE_SQL: &str = "SELECT body FROM piece INDEXED BY piece_thread_block WHERE t = ?1 AND block = ?2 AND seq < ?3";

/// A block's pieces before a seq, in order, read to join its text
/// ([`block_text`]): by the index [`BLOCK_BEFORE_SQL`] names, for the same
/// reason. A store that gains `last_line_at` runs it for its threads before
/// the hub is up ([`add_last_line_at`]).
const BLOCK_TEXT_SQL: &str = "SELECT body, at, seq FROM piece INDEXED BY piece_thread_block WHERE t = ?1 AND block = ?2 AND seq < ?3 ORDER BY seq";

const MEMBER_HISTORY_SQL: &str = "SELECT seq, at, body FROM piece INDEXED BY piece_member_msg \
    WHERE t = ?1 AND seq < ?2 \
    AND json_extract(body, '$.entry.kind') = 'message' \
    AND json_extract(body, '$.entry.from.kind') = 'member' \
    ORDER BY seq DESC LIMIT ?3";

/// A thread's first message from anyone between two pieces (both counted).
const FIRST_MESSAGE_SQL: &str = "SELECT seq FROM piece \
    WHERE t = ?1 AND seq >= ?2 AND seq <= ?3 AND json_extract(body, '$.entry.kind') = 'message' \
    ORDER BY seq LIMIT 1";

/// How many members' messages [`Transcripts::member_history`] reads at once.
const MEMBER_HISTORY_BATCH: i64 = 64;

/// One of a member's own past messages in a thread, as written.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MemberHistoryEntry {
    /// Its transcript piece.
    pub seq: u64,
    pub at: Millis,
    pub text: String,
    /// The channel it came in on (the member's own words on a line), as its
    /// entry keeps it: the app recalls such a message whole, never reading a
    /// brief, a `pill-attached` block or a dictation mark in it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
    /// Whether `thread.send_attached` wrote it, as its entry keeps it
    /// ([`EntryBody::Message`]'s `attached`): None for one kept before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attached: Option<bool>,
}

/// A page of a member's own past messages ([`Transcripts::member_history`]),
/// oldest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct MemberHistoryPage {
    pub messages: Vec<MemberHistoryEntry>,
    /// Older ones are there: read them with `before` [`Self::next_before`].
    pub has_more: bool,
    pub next_before: Option<u64>,
    /// The thread's first message from anyone, as the version read shows
    /// it: only on the first page (none with `before`), and none in a
    /// thread with no message. What tells the app whether the member's
    /// oldest message opened the thread (and so carries its brief) when the
    /// thread's start is not on the device.
    pub first_message_seq: Option<u64>,
}

/// What a thread's agent said last ([`Transcripts::last_reply`]).
#[derive(Clone, Debug, PartialEq)]
pub struct LastReply {
    /// Its words, whole.
    pub text: String,
    /// When its first words were said.
    pub from: Millis,
    /// When its last ones were.
    pub at: Millis,
    /// How the turn that said it ended, by its own end mark. None where it
    /// has none: it runs still, or only the record says it is over.
    pub ended: Option<TurnOutcome>,
}

/// A piece as it is kept: its entry or its turn mark, or that it takes its
/// block back ([`EntryFrame::retract`]). What an action was given and what
/// it returned is kept beside it, in its own table, and read only when
/// someone opens it.
#[derive(Serialize)]
struct BodyRef<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    entry: &'a Option<EntryBody>,
    #[serde(skip_serializing_if = "Option::is_none")]
    turn: &'a Option<TurnMark>,
    #[serde(skip_serializing_if = "is_false")]
    retract: &'a bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// How a text or thinking piece of a block taken back is kept: in its
/// place, so the thread's numbers run on with no gap, and read as one more
/// piece that takes the block back, so it is never drawn again however the
/// thread is read (its end, a page, after a restart).
const RETRACTED: &str = r#"{"retract":true}"#;

#[derive(Deserialize)]
struct Body {
    #[serde(default)]
    entry: Option<EntryBody>,
    #[serde(default)]
    turn: Option<TurnMark>,
    #[serde(default)]
    retract: bool,
}

/// What is kept beside a piece: what an action was given and returned, and
/// what a harness asked and was answered.
#[derive(Serialize)]
struct BesideRef<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: &'a Option<ActionDetail>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ask: &'a Option<AskDetail>,
}

#[derive(Default, Deserialize)]
struct Beside {
    #[serde(default)]
    detail: Option<ActionDetail>,
    #[serde(default)]
    ask: Option<AskDetail>,
}

/// The window of thread `reached` a retention purge scrubs within
/// ([`Writer::redact_words`], [`Writer::scrub_actions`]): from when it first
/// called the integration (never before), after the span's start, to when
/// its taint was cleared (`last_at`) and to the span's cut-off. None when
/// that is empty.
fn words_window(reached: &RetentionThread, span: RetentionSpan) -> Option<(Millis, Option<Millis>)> {
    let from = match span.after {
        Some(after) => reached.first_at.max(after.saturating_add(1)),
        None => reached.first_at,
    };
    let to = match (reached.last_at, span.before) {
        (Some(last), Some(before)) => Some(last.min(before)),
        (last, before) => last.or(before),
    };
    (!to.is_some_and(|to| to < from)).then_some((from, to))
}

/// An action's label as it reads without its words ([`Writer::scrub_actions`]):
/// said again from what it is alone, never from the label it had (a search's
/// pattern, a query, a command, a file's name said there unquoted all go).
/// A subagent's start says `Agent`; one of a known kind says what was done
/// (`Read a file`, `Searched the web`); any other its tool's id, where that
/// is a bare identifier ([`identifier_tool`]), else `Action`, as one whose id
/// was a title ([`scrub_tool_id`]) says too.
fn scrubbed_label(subagent: bool, category: Option<ActionCategory>, tool: &str) -> String {
    if subagent {
        return "Agent".to_owned();
    }
    let said = match category {
        Some(ActionCategory::Read) => "Read a file",
        Some(ActionCategory::Edit) => "Edited a file",
        Some(ActionCategory::Run) => "Ran a command",
        Some(ActionCategory::Search) => "Searched files",
        Some(ActionCategory::Web) => "Searched the web",
        Some(ActionCategory::Board) => "Used board",
        Some(ActionCategory::Wiki) => "Used wiki",
        Some(ActionCategory::Task) => "Updated task",
        Some(ActionCategory::Thread) => "Used thread",
        Some(ActionCategory::Message) => "Used messaging",
        Some(ActionCategory::Memory) => "Searched Memory",
        Some(ActionCategory::Media) => "Used media",
        Some(ActionCategory::Integration) => "Used integration",
        Some(ActionCategory::Browser) => "Used browser",
        Some(ActionCategory::Agent) => "Ran subagent",
        Some(ActionCategory::Other) | None => return identifier_tool(tool).filter(|id| *id != UNKNOWN_TOOL).unwrap_or("Action").to_owned(),
    };
    said.to_owned()
}

/// A tool's id where it is one ([`pill_proto::transcript::is_tool_id`]:
/// `read_file`, `mcp:gws:send`): never words, a title without a space
/// (`<word>:summarize`) or anything else a model wrote.
fn identifier_tool(tool: &str) -> Option<&str> {
    let tool = tool.trim();
    pill_proto::transcript::is_tool_id(tool).then_some(tool)
}

/// The tool id of a call its node could name no tool for.
const UNKNOWN_TOOL: &str = "unknown";

/// The id an entry keeps of the tool it called, without a title's words: a
/// node from before [`pill_proto::transcript::is_tool_id`] kept a title with
/// no space in it (`<word>:summarize`) as one, and it says `unknown` as a
/// title with spaces does. A title that names a tool the hub serves
/// (`Running tool_run`, `pill: integration_exec`) says that tool. A server's
/// tool ([`scrubbed_server_tool`]) keeps its server: another purge finds it
/// by that. Whether it changed.
fn scrub_tool_id(id: &mut String) -> bool {
    if id.is_empty() || identifier_tool(id).is_some() {
        return false;
    }
    let now = pill_proto::tool_run::served_name(id).or_else(|| scrubbed_server_tool(id)).unwrap_or_else(|| UNKNOWN_TOOL.to_owned());
    let changed = now != *id;
    *id = now;
    changed
}

/// A tool server's tool (`mcp:<server>:<tool>`, `mcp__<server>__<tool>`)
/// without a title's words: as it is where its tool is one word of at most
/// 128 bytes, however its server spells it (`mcp:aws:logs/tail`), else its
/// server's `unknown`. None where it names no server by an identifier.
fn scrubbed_server_tool(id: &str) -> Option<String> {
    let (start, between, rest) = match id.strip_prefix("mcp:") {
        Some(rest) => ("mcp:", ":", rest),
        None => ("mcp__", "__", id.strip_prefix("mcp__")?),
    };
    let (server, tool) = rest.split_once(between).unwrap_or((rest, ""));
    let server = name_id(server).filter(|name| *name == server)?;
    let one_word = !tool.is_empty() && tool.len() <= 128 && !tool.chars().any(|c| c.is_whitespace() || c.is_control());
    Some(if one_word { id.to_owned() } else { format!("{start}{server}{between}{UNKNOWN_TOOL}") })
}

/// A subagent's run without its words: its task, and its latest call's
/// label (gone: it said what that call was given), in it and every
/// subagent under it. Whether it changed.
fn scrub_run(run: &mut pill_proto::transcript::SubagentRun) -> bool {
    let mut changed = false;
    if !run.task.is_empty() && run.task != REDACTED_RECORD_TEXT {
        run.task = REDACTED_RECORD_TEXT.to_owned();
        changed = true;
    }
    changed |= run.last.take().is_some();
    for child in &mut run.children {
        changed |= scrub_run(child);
    }
    changed
}

/// The keys of what a tool was given whose words are ids, never data, kept
/// as they are where they stand at the top of its input: an
/// `integration_exec` run's integration and profile, and the tool a
/// `tool_run` ran.
const ACTION_IDS_KEPT: &[&str] = &["integration", "profile"];

/// The keys of a node's call envelope (`{kind: "mcp", server, tool,
/// input}`, `{kind: "unknown", name, input}`, `{kind: "exec", command}`)
/// that name what was called, never what it was given: kept.
const ENVELOPE_KEYS_KEPT: &[&str] = &["kind", "server", "tool"];

/// The kinds of call a node's envelope says (`action_label::narrate`): an
/// input whose `kind` is another is a call's own arguments, its `kind` and
/// all scrubbed as data.
const ENVELOPE_KINDS: &[&str] = &["mcp", "unknown", "exec", "readFile", "writeFile", "editFile", "applyPatch", "search", "glob", "webFetch", "webSearch", "todo"];

/// What an action was given and returned, without its words
/// ([`Writer::scrub_actions`]): every string in its input says
/// [`REDACTED_RECORD_TEXT`] (its keys, numbers, flags and shape kept, and
/// the ids [`scrub_input`] keeps), its output says it once, and each step
/// of its subagent's trace keeps what it was (its kind, call, tool, time,
/// how it ended) without its words, its label said again from what it is
/// ([`scrubbed_label`]). So does each step of a Code Mode call: the file it
/// was about goes, and what names an integration's run in what it was given
/// stays, so a later purge of that integration still finds it. Whether it
/// changed.
fn scrub_action(detail: &mut ActionDetail, tool: &str) -> bool {
    use pill_proto::tool_run::is_run;
    let mut changed = false;
    if let Some(input) = &mut detail.input {
        changed |= scrub_input(input, is_run(tool));
    }
    if detail.output.as_deref().is_some_and(|output| output != REDACTED_RECORD_TEXT) {
        detail.output = Some(REDACTED_RECORD_TEXT.to_owned());
        changed = true;
    }
    for item in &mut detail.subagent_trace {
        if item.text.as_deref().is_some_and(|text| text != REDACTED_RECORD_TEXT) {
            item.text = Some(REDACTED_RECORD_TEXT.to_owned());
            changed = true;
        }
        if let Some(label) = &mut item.label {
            let now = scrubbed_label(false, item.category, item.tool.as_deref().unwrap_or_default());
            if now != *label {
                *label = now;
                changed = true;
            }
        }
        if let Some(input) = &mut item.input {
            let run = item.tool.as_deref().is_some_and(is_run);
            changed |= scrub_input(input, run);
        }
    }
    for call in &mut detail.code_mode_calls {
        // Read before its id is scrubbed, which may take a title off it.
        let run = is_run(&call.tool_id);
        changed |= scrub_tool_id(&mut call.tool_id);
        changed |= scrub_step(&mut call.label, &mut call.path, call.category, &call.tool_id);
        if let Some(input) = &mut call.input {
            changed |= scrub_input(input, run);
        }
        for said in [&mut call.output, &mut call.error] {
            if said.as_deref().is_some_and(|text| text != REDACTED_RECORD_TEXT) {
                *said = Some(REDACTED_RECORD_TEXT.to_owned());
                changed = true;
            }
        }
    }
    changed
}

/// A Code Mode call's step without its words, on its entry
/// ([`EntryBody::Action::inner_calls`]) or whole beside it
/// ([`ActionDetail::code_mode_calls`]): its label said again from what it is
/// ([`scrubbed_label`]), the file it was about gone. Whether it changed.
fn scrub_step(label: &mut String, path: &mut Option<String>, category: Option<ActionCategory>, tool: &str) -> bool {
    let mut changed = path.take().is_some();
    let now = scrubbed_label(false, category, tool);
    if now != *label {
        *label = now;
        changed = true;
    }
    changed
}

/// An action's input without its words. A node's call envelope (a string
/// `kind` at its top) keeps what names the call ([`ENVELOPE_KEYS_KEPT`]
/// where each is an identifier, and of an `unknown` one the name it
/// called, [`kept_called_name`]) and what it carries (`input`) is
/// scrubbed as a call's own; any other input is a call's own: its ids at
/// its top kept ([`ACTION_IDS_KEPT`]), and through a `tool_run` (`run`, or
/// an envelope naming it: a tool server's only where that is Pill's own,
/// [`pill_proto::tool_run::PILL_SERVER`]) the tool it ran and its run's ids
/// under it. Whether it changed.
fn scrub_input(input: &mut serde_json::Value, run: bool) -> bool {
    use pill_proto::tool_run::{is_run, served_name, PILL_SERVER};
    let map = match input {
        serde_json::Value::Object(map) => map,
        other => return scrub_value(other),
    };
    let Some(kind) = map.get("kind").and_then(serde_json::Value::as_str).filter(|kind| ENVELOPE_KINDS.contains(kind)).map(str::to_owned) else { return scrub_args(map, run) };
    let unknown = kind == "unknown";
    let named = match kind.as_str() {
        "mcp" => map.get("tool"),
        "unknown" => map.get("name"),
        _ => None,
    };
    // Another server's `call_tool` is that server's: what it was given is
    // data, its `name` too.
    let pills = kind != "mcp" || map.get("server").and_then(serde_json::Value::as_str) == Some(PILL_SERVER);
    let run = pills && (run || named.and_then(serde_json::Value::as_str).is_some_and(is_run));
    let mut changed = false;
    for (key, value) in map.iter_mut() {
        if let Some(name) = value.as_str().filter(|_| unknown && key == "name") {
            let kept = kept_called_name(name);
            changed |= keep_name(value, kept);
            continue;
        }
        if ENVELOPE_KEYS_KEPT.contains(&key.as_str()) && value.is_string() {
            // `kind` is one of [`ENVELOPE_KINDS`]; a `server` or `tool`
            // that is no identifier is words, and goes, but one of Pill's
            // own tools (`pill: tool_run`, `Running integration_exec`)
            // still says so: scrubbed again, or matched by another purge,
            // it is read as it was the first time.
            if key != "kind" && value.as_str().is_some_and(|text| text != REDACTED_RECORD_TEXT && identifier_tool(text) != Some(text)) {
                let kept = value.as_str().filter(|_| key == "tool" && pills).and_then(served_name);
                changed |= keep_name(value, kept);
            }
            continue;
        }
        changed |= match value.as_object_mut().filter(|_| key == "input") {
            Some(inner) => scrub_args(inner, run),
            None => scrub_value(value),
        };
    }
    changed
}

/// A call's own arguments without their words: the ids at their top kept
/// ([`ACTION_IDS_KEPT`]); through a `tool_run` (`run`), the tool it ran
/// (`name`, [`kept_run_name`]) too, and its run's arguments (`args`,
/// `arguments`) scrubbed so in turn, a `tool_run` again where it names one.
/// Whether it changed.
fn scrub_args(map: &mut serde_json::Map<String, serde_json::Value>, run: bool) -> bool {
    let ran = map.get("name").and_then(serde_json::Value::as_str).filter(|_| run).and_then(kept_run_name);
    let inner_run = ran.as_deref() == Some(pill_proto::tool_run::TOOL_RUN);
    let mut changed = false;
    for (key, value) in map.iter_mut() {
        if run && key == "name" && value.is_string() {
            changed |= keep_name(value, ran.clone());
            continue;
        }
        if ACTION_IDS_KEPT.contains(&key.as_str()) && value.is_string() {
            continue;
        }
        let nested = run && matches!(key.as_str(), "args" | "arguments");
        changed |= match value.as_object_mut().filter(|_| nested) {
            Some(inner) => scrub_args(inner, inner_run),
            None => scrub_value(value),
        };
    }
    changed
}

/// What a harness calls its subagent's spawn by, before the task it says
/// after a colon (`Agent: <its task>`): the only words of an `unknown`
/// call's name kept from before one ([`kept_called_name`]).
const SPAWN_NAMES: &[&str] = &["Agent", "Task"];

/// `value`, a name, said as what is `kept` of it (none:
/// [`REDACTED_RECORD_TEXT`]). Whether it changed.
fn keep_name(value: &mut serde_json::Value, kept: Option<String>) -> bool {
    let now = kept.unwrap_or_else(|| REDACTED_RECORD_TEXT.to_owned());
    if value.as_str() == Some(now.as_str()) {
        return false;
    }
    *value = serde_json::Value::String(now);
    true
}

/// What is kept of the name an `unknown` call was called by: a name alone
/// ([`name_id`]); the tool the hub serves by any spelling of it
/// ([`pill_proto::tool_run::served_name`]: `pill:tool_run`, `Running
/// integration_exec`), so it is still read as one when it is scrubbed again
/// or matched by another purge; a subagent's spawn (`Agent: <its task>`), its [`SPAWN_NAMES`] word. None
/// of any other: a harness may title a call in free text, so a word before
/// a colon or a quote there (`<word>: summarize`, `<word>'s notes`) is as
/// likely its data as its name.
fn kept_called_name(text: &str) -> Option<String> {
    if pill_proto::tool_run::is_run(text) {
        return Some(pill_proto::tool_run::TOOL_RUN.to_owned());
    }
    let spawn = || text.split_once(':').map(|(head, _)| head.trim()).filter(|head| SPAWN_NAMES.contains(head));
    name_id(text).map(str::to_owned).or_else(|| pill_proto::tool_run::served_name(text)).or_else(|| spawn().map(str::to_owned))
}

/// What is kept of the `name` a `tool_run` was given: `tool_run` for any
/// spelling of it, as [`kept_called_name`]; a name alone, or under its server
/// (`mcp:<server>:<tool>`, which that server's purge finds); else a tool the
/// hub serves ([`pill_proto::tool_run::served`]), its prefix taken off
/// (`pill:item_file`), or named before the first quote where the call was
/// written into its name (`item_file", "args": {...}`), as
/// [`pill_proto::tool_run::unwrap`] reads one. None of any other.
fn kept_run_name(text: &str) -> Option<String> {
    use pill_proto::tool_run::{is_run, normalized_name, served, TOOL_RUN};
    if is_run(text) {
        return Some(TOOL_RUN.to_owned());
    }
    if let Some(name) = name_id(text).or_else(|| identifier_tool(text).filter(|id| id.starts_with("mcp:"))) {
        return Some(name.to_owned());
    }
    let head = match text.split_once(['"', '\'']) {
        Some((head, _)) => head.trim().trim_end_matches([',', ':', '{', ' ']),
        None => text,
    };
    Some(normalized_name(head, &served)).filter(|name| served(name))
}

/// A tool's name where it is one alone: letters, digits, `_`, `-` and `.`
/// (`tool_run`, `mcp__gws__search`, `pill.wiki_read`), never a space, a
/// colon or a quote, at most 128 of them.
fn name_id(text: &str) -> Option<&str> {
    let text = text.trim();
    let id = !text.is_empty() && text.len() <= 128 && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    id.then_some(text)
}

/// Every string in `value` said as [`REDACTED_RECORD_TEXT`]; its keys,
/// numbers, flags and shape kept. Whether it changed.
fn scrub_value(value: &mut serde_json::Value) -> bool {
    match value {
        serde_json::Value::String(text) if text.as_str() != REDACTED_RECORD_TEXT => {
            *text = REDACTED_RECORD_TEXT.to_owned();
            true
        }
        serde_json::Value::Array(list) => list.iter_mut().fold(false, |changed, value| scrub_value(value) | changed),
        serde_json::Value::Object(map) => map.values_mut().fold(false, |changed, value| scrub_value(value) | changed),
        _ => false,
    }
}

fn outcome_name(outcome: TurnOutcome) -> &'static str {
    match outcome {
        TurnOutcome::Completed => "completed",
        TurnOutcome::Interrupted => "interrupted",
        TurnOutcome::Failed => "failed",
    }
}

/// How a turn ended, as kept on disk ([`ThreadView::ended_how`]).
fn ended_how_name(how: Option<TurnEnd>) -> &'static str {
    match how {
        Some(TurnEnd::Done) => "done",
        Some(TurnEnd::Failed) => "failed",
        Some(TurnEnd::Stopped) => "stopped",
        Some(TurnEnd::Cut) => "cut",
        None => "",
    }
}

fn ended_how_of(name: &str) -> Option<TurnEnd> {
    match name {
        "done" => Some(TurnEnd::Done),
        "failed" => Some(TurnEnd::Failed),
        "stopped" => Some(TurnEnd::Stopped),
        "cut" => Some(TurnEnd::Cut),
        _ => None,
    }
}

fn outcome_of(name: &str) -> Option<TurnOutcome> {
    match name {
        "completed" => Some(TurnOutcome::Completed),
        "interrupted" => Some(TurnOutcome::Interrupted),
        "failed" => Some(TurnOutcome::Failed),
        _ => None,
    }
}

fn live_name(live: LiveState) -> &'static str {
    match live {
        LiveState::Running => "running",
        LiveState::Warm => "warm",
        LiveState::Asleep => "asleep",
    }
}

fn live_of(name: &str) -> Option<LiveState> {
    match name {
        "running" => Some(LiveState::Running),
        "warm" => Some(LiveState::Warm),
        "asleep" => Some(LiveState::Asleep),
        _ => None,
    }
}

fn clip(line: &str) -> String {
    let line = line.trim();
    match line.char_indices().nth(LINE) {
        Some((at, _)) => line[..at].to_owned(),
        None => line.to_owned(),
    }
}

/// The last line of `text` that has something in it.
fn last_line(text: &str) -> Option<&str> {
    text.lines().rev().find(|line| !line.trim().is_empty())
}

/// What a system message shows as its thread's last line: its summary
/// ("Ask was answered"), never the last of the hub's instructions. None for
/// anyone else's message, or a system one with no summary: its last line
/// then, as before.
fn system_line(from: &MessageFrom) -> Option<String> {
    match from {
        MessageFrom::System { summary } => summary.as_deref().map(str::trim).filter(|summary| !summary.is_empty()).map(clip),
        MessageFrom::Member { .. } | MessageFrom::Contact { .. } | MessageFrom::Thread { .. } => None,
    }
}

/// What a message says, for its thread's last line and Memory's index: its
/// words, its inline chips read as their names and titles and what it
/// carries for the agent (its `Attached:` list and `pill-attached` block),
/// a brief's unseen context (from a `CONTEXT_MARK` paragraph on) and a
/// dictated message's signature (at its end, or before a brief or an ask's
/// context) left out; else (a photo sent alone) the names of the files it
/// carried, each on one line with nothing unprintable in it; else nothing
/// (a message of comments alone). The same cut for every sender's message
/// (`member_words`: `message_words`, `without_brief_context` and
/// `strip_dictation_signature`), so no last line, Memory or Find reads a
/// brief's agent-only context.
pub(crate) fn said_of<'a>(text: &'a str, files: &[MessageFile]) -> std::borrow::Cow<'a, str> {
    // A dictated message's signature is for its agent (`DICTATION_SIGNATURE`): never its thread's last line, at
    // its end or, opened with a brief or about an ask, before that brief or context; nor a brief's unseen context.
    let words = pill_proto::attach::plain_words(&pill_proto::attach::unsigned_member_words(text));
    if !words.trim().is_empty() {
        return words.into();
    }
    if files.is_empty() {
        return "".into();
    }
    let names: Vec<String> = files
        .iter()
        .map(|f| {
            let name = f.name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>();
            let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
            if name.is_empty() { "Attachment".to_owned() } else { name }
        })
        .collect();
    names.join(", ").into()
}

/// The text of the block a thread is in the middle of, so that the last
/// line of streamed text is a line and not the few words of one piece.
#[derive(Default)]
struct Tail {
    block: u64,
    text: String,
}

impl Tail {

    /// The thread's last line after this piece, if the piece changes it.
    fn after(&mut self, piece: &EntryFrame) -> Option<String> {
        match &piece.entry {
            Some(EntryBody::Text { text }) => {
                if piece.block != 0 && self.block == piece.block {
                    self.text.push_str(text);
                } else {
                    self.block = piece.block;
                    self.text.clear();
                    self.text.push_str(text);
                }
                // Only the last line is ever wanted: drop what is before it.
                if let Some(at) = self.text.trim_end_matches('\n').rfind('\n') {
                    if self.text[at..].trim().is_empty() {
                        // The last line is blank so far; keep the one before.
                    } else {
                        self.text.drain(..=at);
                    }
                }
                last_line(&self.text).map(clip)
            }
            Some(EntryBody::Message { from, text, files, .. }) => {
                self.block = 0;
                self.text.clear();
                system_line(from).or_else(|| last_line(&said_of(text, files)).map(clip))
            }
            Some(EntryBody::Action { label, .. }) => {
                self.block = 0;
                self.text.clear();
                Some(clip(label)).filter(|label| !label.is_empty())
            }
            // A question put to another model or thread, and what came
            // back, is said again in place as it changes: the thread's last
            // line stays what its agent last said.
            Some(EntryBody::Consult { .. } | EntryBody::PeerAsk { .. } | EntryBody::PeerAnswer { .. }) => None,
            _ => None,
        }
    }
}

/// A thread's last line and when it was said ([`ThreadView::last_line_at`]).
#[derive(Debug, Default)]
struct SaidLine {
    line: String,
    at: Option<Millis>,
}

/// Thread `t`'s last line as the pieces kept below `before` say it, read
/// back from the newest: a message's last line, an action's label, or the
/// last line of a block of text (all of its pieces below `before`, joined;
/// said when the last of them with words in it was). Words taken back,
/// thinking, notes, asks, questions between threads and turn marks are
/// passed over, as [`Tail::after`] passes them. Empty, of no time, when
/// nothing below says a line.
fn last_line_before(conn: &Connection, t: i64, before: u64) -> rusqlite::Result<SaidLine> {
    let mut stmt = conn.prepare_cached("SELECT block, body, at FROM piece WHERE t = ?1 AND seq < ?2 ORDER BY seq DESC")?;
    let mut rows = stmt.query(params![t, before as i64])?;
    let mut read: HashSet<u64> = HashSet::new();
    while let Some(row) = rows.next()? {
        let (block, body, at): (i64, String, Millis) = (row.get(0)?, row.get(1)?, row.get(2)?);
        let Ok(body) = serde_json::from_str::<Body>(&body) else { continue };
        if body.retract || body.turn.is_some() {
            continue;
        }
        let said = match body.entry {
            Some(EntryBody::Message { from, text, files, .. }) => system_line(&from).or_else(|| last_line(&said_of(&text, &files)).map(clip)).map(|line| (line, Some(at))),
            Some(EntryBody::Action { label, .. }) => Some(clip(&label)).filter(|label| !label.is_empty()).map(|line| (line, Some(at))),
            Some(EntryBody::Text { text }) if block == 0 => last_line(&text).map(|line| (clip(line), Some(at))),
            // The block's text whole, read once however many pieces of it
            // come by.
            Some(EntryBody::Text { .. }) if read.insert(block as u64) => {
                let (text, at) = block_text(conn, t, block as u64, before)?;
                last_line(&text).map(|line| (clip(line), at))
            }
            _ => None,
        };
        if let Some((line, at)) = said {
            return Ok(SaidLine { line, at });
        }
    }
    Ok(SaidLine::default())
}

/// The text of `block` of thread `t` below `before`, its pieces joined in
/// order, and when the last of them with words in it was written.
fn block_text(conn: &Connection, t: i64, block: u64, before: u64) -> rusqlite::Result<(String, Option<Millis>)> {
    let mut stmt = conn.prepare_cached(BLOCK_TEXT_SQL)?;
    let mut rows = stmt.query(params![t, block as i64, before as i64])?;
    let (mut text, mut said_at) = (String::new(), None);
    while let Some(row) = rows.next()? {
        let (body, at): (String, Millis) = (row.get(0)?, row.get(1)?);
        if let Ok(Body { entry: Some(EntryBody::Text { text: more }), turn: None, retract: false }) = serde_json::from_str::<Body>(&body) {
            if !more.trim().is_empty() {
                said_at = Some(at);
            }
            text.push_str(&more);
        }
    }
    Ok((text, said_at))
}

fn open_for_writing(path: &Path) -> Result<Connection, String> {
    let conn = Connection::open(path).map_err(|err| format!("{}: {err}", path.display()))?;
    // FULL: a write has reached the disk before it returns, so a piece that
    // was acknowledged survives the machine losing power.
    // The writer's pages: 8 MB. Pieces are added at the end of each
    // thread's list, so a bigger cache only kept what was just written; at
    // 64 MB it held about 55 MB after a burst and wrote no faster.
    // The log, once folded back by the automatic checkpoint, is cut to
    // [`WAL_SIZE_LIMIT`] rather than left at the most a burst grew it to.
    conn.execute_batch(&format!(
        "PRAGMA journal_mode = WAL;\
         PRAGMA synchronous = FULL;\
         PRAGMA wal_autocheckpoint = 4000;\
         PRAGMA journal_size_limit = {WAL_SIZE_LIMIT};\
         PRAGMA temp_store = MEMORY;\
         PRAGMA cache_size = -8192;\
         PRAGMA busy_timeout = 5000;",
    ))
    .map_err(|err| format!("{}: {err}", path.display()))?;
    // What the store is made of, and what an older one gains, in one
    // transaction: one write to the disk rather than one per statement (with
    // `synchronous = FULL`, each its own wait on the disk; many hubs opening
    // at once on a slow disk waited past their start for them), and all of
    // it or none. Under the write lock throughout, so two opens of the same
    // store never both add what one of them finds missing.
    conn.execute_batch("BEGIN IMMEDIATE").map_err(|err| format!("{}: {err}", path.display()))?;
    let made = make_schema(&conn).and_then(|()| conn.execute_batch("COMMIT").map_err(|err| err.to_string()));
    if let Err(err) = made {
        let _ = conn.execute_batch("ROLLBACK");
        return Err(format!("{}: {err}", path.display()));
    }
    conn.set_prepared_statement_cache_capacity(64);
    Ok(conn)
}

/// The store's tables and indexes, made or brought up to date, inside the
/// transaction [`open_for_writing`] holds.
fn make_schema(conn: &Connection) -> Result<(), String> {
    said::migrate_in_tx(conn).map_err(|err| format!("Memory's index: {err}"))?;
    conn.execute_batch(SCHEMA).map_err(|err| err.to_string())?;
    // Built once, the first time a store opens after it was added (one pass
    // over its pieces); never what keeps the store from opening.
    if let Err(err) = best_effort(conn, MEMBER_MSG_INDEX)? {
        eprintln!("pill-hub: the index of members' messages could not be made, so the composer's history reads only what the app holds: {err}");
    }
    conn.execute_batch(RETENTION_SCHEMA).map_err(|err| err.to_string())?;
    conn.execute_batch(KEPT_IMAGE_SCHEMA).map_err(|err| err.to_string())?;
    // An index of actions made before it was guarded by `json_valid` is
    // made again.
    let unguarded: Option<String> = conn.query_row("SELECT sql FROM sqlite_master WHERE type = 'index' AND name = 'piece_action_at'", [], |row| row.get(0)).optional().ok().flatten();
    if unguarded.is_some_and(|sql| !sql.contains("json_valid")) {
        let _ = best_effort(conn, "DROP INDEX IF EXISTS piece_action_at")?;
    }
    if let Err(err) = best_effort(conn, ACTION_AT_INDEX)? {
        eprintln!("pill-hub: the index of actions could not be made, so a retention sweep reads every piece: {err}");
    }
    if let Err(err) = best_effort(conn, WORDS_AT_INDEX)? {
        eprintln!("pill-hub: the index of the agent's words could not be made, so a retention purge reads every piece of a thread it reaches: {err}");
    }
    // A store made before a column was added gains it.
    for (column, kind) in THREAD_COLUMNS_ADDED {
        let has: bool = conn
            .query_row("SELECT COUNT(*) FROM pragma_table_info('thread') WHERE name = ?", [column], |row| row.get::<_, i64>(0))
            .map(|count| count > 0)
            .map_err(|err| err.to_string())?;
        if !has {
            conn.execute_batch(&format!("ALTER TABLE thread ADD COLUMN {column} {kind}")).map_err(|err| err.to_string())?;
        }
    }
    add_told_seq(conn).map_err(|err| err.to_string())?;
    add_last_line_at(conn).map_err(|err| err.to_string())
}

/// The columns of `thread` added after it was first made, as a store made
/// before each gains it. [`SCHEMA`] makes a new store with every one, the
/// same, so a new store is made with no `ALTER TABLE`.
const THREAD_COLUMNS_ADDED: [(&str, &str); 12] = [
    ("cut_seq", "INTEGER NOT NULL DEFAULT 0"),
    ("tools", "TEXT NOT NULL DEFAULT ''"),
    ("compacted_seq", "INTEGER NOT NULL DEFAULT 0"),
    ("retry", "TEXT NOT NULL DEFAULT ''"),
    ("resumed", "TEXT NOT NULL DEFAULT ''"),
    ("user_stopped_turn", "TEXT NOT NULL DEFAULT ''"),
    ("ended_how", "TEXT NOT NULL DEFAULT ''"),
    ("pending_recovery", "TEXT NOT NULL DEFAULT ''"),
    ("handoff_owed", "INTEGER NOT NULL DEFAULT 0"),
    ("last_host", "TEXT NOT NULL DEFAULT ''"),
    ("fork_carry", "INTEGER NOT NULL DEFAULT 0"),
    ("rotation_sent", "TEXT NOT NULL DEFAULT ''"),
];

/// Runs `sql` under a savepoint of the transaction open: if it fails, what
/// it did is undone and the rest of the transaction kept, and its error is
/// the inner one. The outer error is the savepoint's own (the transaction
/// itself lost, as an error such as `SQLITE_IOERR` or `SQLITE_INTERRUPT`
/// ends it and its savepoints with it), which keeps the store from opening:
/// it says what `sql` failed with too, never the lost savepoint alone.
fn best_effort(conn: &Connection, sql: &str) -> Result<rusqlite::Result<()>, String> {
    debug_assert!(!conn.is_autocommit(), "best_effort runs inside open_for_writing's transaction");
    conn.execute_batch("SAVEPOINT best_effort").map_err(|err| err.to_string())?;
    match conn.execute_batch(sql) {
        Ok(()) => conn.execute_batch("RELEASE SAVEPOINT best_effort").map(|()| Ok(())).map_err(|err| err.to_string()),
        Err(err) => match conn.execute_batch("ROLLBACK TO SAVEPOINT best_effort; RELEASE SAVEPOINT best_effort") {
            Ok(()) => Ok(Err(err)),
            Err(undo) => Err(format!("{err}; its savepoint could not be undone: {undo}")),
        },
    }
}

/// A store made before [`ThreadView::told_seq`] gains it, with every end
/// it shows counted as accounted for: the hub that wrote it told each end
/// it held or had the record over already, and an end told again could
/// only end or hold whatever turn runs now with an earlier turn's outcome.
/// Inside [`open_for_writing`]'s transaction: the column and what it starts
/// at go together, or not at all, and no other open of the same store adds
/// it meanwhile.
fn add_told_seq(conn: &Connection) -> rusqlite::Result<()> {
    debug_assert!(!conn.is_autocommit(), "add_told_seq runs inside open_for_writing's transaction");
    let has: bool = conn.query_row("SELECT COUNT(*) FROM pragma_table_info('thread') WHERE name = 'told_seq'", [], |row| row.get::<_, i64>(0))? > 0;
    if has {
        return Ok(());
    }
    conn.execute_batch(
        "ALTER TABLE thread ADD COLUMN told_seq INTEGER NOT NULL DEFAULT 0;\
         UPDATE thread SET told_seq = ended_seq;",
    )
}

/// A store made before [`ThreadView::last_line_at`] gains it, each thread's
/// read back from its pieces ([`last_line_before`]: its newest few, by the
/// table's key). A thread whose pieces do not say the line it shows is left
/// with none: when that line was said is not known, so Memory's cutoff
/// never tells it, until the thread says another. One whose pieces cannot
/// be read is left the same, and never keeps the store from opening. Inside
/// [`open_for_writing`]'s transaction, as [`add_told_seq`] is.
fn add_last_line_at(conn: &Connection) -> rusqlite::Result<()> {
    debug_assert!(!conn.is_autocommit(), "add_last_line_at runs inside open_for_writing's transaction");
    let has: bool = conn.query_row("SELECT COUNT(*) FROM pragma_table_info('thread') WHERE name = 'last_line_at'", [], |row| row.get::<_, i64>(0))? > 0;
    if has {
        return Ok(());
    }
    conn.execute_batch("ALTER TABLE thread ADD COLUMN last_line_at INTEGER")?;
    let threads: Vec<(i64, i64, String)> = conn
        .prepare("SELECT id, last_seq, last_line FROM thread WHERE last_line <> ''")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let (mut unread, mut first_err) = (0usize, None);
    for (t, last_seq, last_line) in threads {
        let said = match last_line_before(conn, t, (last_seq as u64).saturating_add(1)) {
            Ok(said) => said,
            // The error ended the transaction itself (as `SQLITE_IOERR`
            // may), and the column went with it.
            Err(err) if conn.is_autocommit() => return Err(err),
            Err(err) => {
                unread += 1;
                first_err.get_or_insert(err);
                continue;
            }
        };
        if said.line == last_line {
            conn.prepare_cached("UPDATE thread SET last_line_at = ?1 WHERE id = ?2")?.execute(params![said.at, t])?;
        }
    }
    if let Some(err) = first_err {
        eprintln!("pill-hub: when the last line was said could not be read for {unread} threads, so Memory's cutoff leaves those lines out: {err}");
    }
    Ok(())
}

/// The most the log beside the transcript store is left at once a
/// checkpoint has folded it back: 64 MiB.
pub const WAL_SIZE_LIMIT: i64 = 64 * 1024 * 1024;

/// The most readers kept open between reads ([`Transcripts::with_reader`]).
pub const READERS_KEPT: usize = 8;

/// The most readers open at once, reading or kept: a read past them waits
/// for one to end. Each holds up to [`READER_CACHE_KIB`] and its files, so
/// a burst of reads never opens one more apiece.
pub const READERS_MAX: usize = 16;

/// The store's readers ([`Transcripts::with_reader`]).
#[derive(Default)]
struct Readers {
    pool: Mutex<ReaderPool>,
    /// Told once each time a reader is given back or closed.
    freed: Condvar,
}

#[derive(Default)]
struct ReaderPool {
    /// Open and not reading: [`READERS_KEPT`] at most.
    idle: Vec<Connection>,
    /// How many are reading (or being opened to): with `idle`,
    /// [`READERS_MAX`] at most.
    active: usize,
}

impl Readers {
    fn pool(&self) -> std::sync::MutexGuard<'_, ReaderPool> {
        self.pool.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Reads with a kept reader, else one `open` opens, waiting while
    /// [`READERS_MAX`] are open. Its place is given back however the read
    /// ends, a panic too.
    fn with<T>(&self, open: impl FnOnce() -> Result<Connection, String>, read: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String> {
        let mut reader = {
            let mut pool = self.freed.wait_while(self.pool(), |pool| pool.idle.is_empty() && pool.active >= READERS_MAX).unwrap_or_else(std::sync::PoisonError::into_inner);
            pool.active += 1;
            Reader { readers: self, conn: pool.idle.pop(), whole: false }
        };
        let conn = match reader.conn.take() {
            Some(conn) => conn,
            None => open()?,
        };
        let result = read(reader.conn.insert(conn));
        reader.whole = true;
        result
    }
}

/// A reader's place while it reads, given back when dropped.
struct Reader<'a> {
    readers: &'a Readers,
    conn: Option<Connection>,
    /// The read ended, well or not, without a panic.
    whole: bool,
}

impl Drop for Reader<'_> {
    fn drop(&mut self) {
        // One a panic went through, or left inside a transaction (it would
        // read that old snapshot on and hold the log from being folded
        // back), is closed rather than kept.
        let whole = self.whole;
        let conn = self.conn.take().filter(|conn| whole && conn.is_autocommit());
        let mut pool = self.readers.pool();
        let over = match conn {
            Some(conn) if pool.idle.len() < READERS_KEPT => {
                pool.idle.push(conn);
                None
            }
            over => over,
        };
        if over.is_some() {
            // Closed before its place is another's, and not under the lock.
            drop(pool);
            drop(over);
            pool = self.readers.pool();
        }
        pool.active -= 1;
        drop(pool);
        self.readers.freed.notify_one();
    }
}

/// Each reader's page cache, in KiB as `PRAGMA cache_size` takes it
/// negative: 4 MiB. A read walks one thread's pieces once, in order, so
/// what a reader keeps is seldom read again by it; kept readers sit idle
/// with their caches full, so at 16 MiB the pool alone grew the hub by up
/// to 128 MiB over hours of reading many threads.
pub const READER_CACHE_KIB: i64 = 4 * 1024;

/// How far each thread's transcript was written when a look began
/// ([`Transcripts::attachments_named`]): by the thread's own id (never its
/// row's number, which a thread made later may take again), its last
/// piece as its row said, and its last piece's and action detail's
/// numbers.
#[derive(Clone, Debug, Default)]
pub struct TranscriptsSeen {
    upto: HashMap<String, SeenUpto>,
}

#[derive(Clone, Copy, Debug)]
struct SeenUpto {
    last: i64,
    pieces: i64,
    details: i64,
}

/// Each thread's row number, own id and last piece, as its row says.
fn thread_rows(conn: &Connection) -> Result<Vec<(i64, String, i64)>, String> {
    let mut stmt = conn.prepare_cached("SELECT id, thread, last_seq FROM thread").map_err(|err| err.to_string())?;
    let rows = stmt.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?))).map_err(|err| err.to_string())?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|err| err.to_string())
}

fn transcripts_seen(conn: &Connection) -> Result<TranscriptsSeen, String> {
    let mut seen = TranscriptsSeen::default();
    for (t, thread, last) in thread_rows(conn)? {
        let most = |sql: &str| -> Result<i64, String> { conn.prepare_cached(sql).and_then(|mut stmt| stmt.query_row(params![t], |row| row.get::<_, i64>(0))).map_err(|err| err.to_string()) };
        let pieces = most("SELECT COALESCE(MAX(seq), 0) FROM piece WHERE t = ?1")?;
        let details = most("SELECT COALESCE(MAX(seq), 0) FROM detail WHERE t = ?1")?;
        seen.upto.insert(thread, SeenUpto { last, pieces, details });
    }
    Ok(seen)
}

/// Adds to `named` those of `among` the bodies `sql` reads name, text or
/// bytes alike.
fn names_in_bodies(conn: &Connection, sql: &str, args: &[i64], among: &[pill_proto::AttachmentId], named: &mut Vec<pill_proto::AttachmentId>) -> Result<(), String> {
    let mut stmt = conn.prepare(sql).map_err(|err| err.to_string())?;
    let mut rows = stmt.query(rusqlite::params_from_iter(args.iter())).map_err(|err| err.to_string())?;
    while let Some(row) = rows.next().map_err(|err| err.to_string())? {
        match row.get_ref(0).map_err(|err| err.to_string())? {
            rusqlite::types::ValueRef::Text(body) | rusqlite::types::ValueRef::Blob(body) => pill_record::attachments_named_in(&String::from_utf8_lossy(body), among, named),
            _ => {}
        }
    }
    Ok(())
}

fn open_for_reading(path: &Path) -> Result<Connection, String> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .map_err(|err| format!("{}: {err}", path.display()))?;
    conn.execute_batch(&format!("PRAGMA busy_timeout = 5000; PRAGMA cache_size = -{READER_CACHE_KIB};"))
        .map_err(|err| format!("{}: {err}", path.display()))?;
    conn.set_prepared_statement_cache_capacity(16);
    Ok(conn)
}

#[allow(clippy::type_complexity)]
fn load(conn: &Connection) -> Result<(HashMap<ThreadId, Mem>, HashMap<ThreadId, i64>), String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, thread, node, created, last_seq, last_line, last_at, turn_open, started_seq, ended_seq, \
             outcome, error, live, nudged_seq, stuck_seq, opening, gap_at, sent, cut_seq, tools, compacted_seq, retry, resumed, told_seq, \
             user_stopped_turn, ended_how, pending_recovery, handoff_owed, last_host, fork_carry, rotation_sent, last_line_at FROM thread",
        )
        .map_err(|err| err.to_string())?;
    let mut rows = stmt.query([]).map_err(|err| err.to_string())?;
    let mut threads = HashMap::new();
    let mut ids = HashMap::new();
    while let Some(row) = rows.next().map_err(|err| err.to_string())? {
        let read = |row: &rusqlite::Row<'_>| -> rusqlite::Result<(i64, String, ThreadView)> {
            let node: Option<String> = row.get(2)?;
            let outcome: Option<String> = row.get(10)?;
            let live: Option<String> = row.get(12)?;
            let opening: String = row.get(15)?;
            let compacted_seq = row.get::<_, i64>(20)? as u64;
            // One that cannot be read is taken as none: held from scratch.
            let retry = serde_json::from_str::<KeptRetry>(&row.get::<_, String>(21)?).ok();
            let resumed = serde_json::from_str::<KeptResume>(&row.get::<_, String>(22)?).ok();
            let user_stopped_turn = Some(row.get::<_, String>(24)?).filter(|turn| !turn.is_empty()).map(String::into_boxed_str);
            let ended_how = ended_how_of(&row.get::<_, String>(25)?);
            let pending_recovery = serde_json::from_str::<PendingRecovery>(&row.get::<_, String>(26)?).ok().map(Box::new);
            // An opening kept on disk was sent after the last compaction.
            let opening_at = if opening.is_empty() { 0 } else { compacted_seq };
            Ok((
                row.get(0)?,
                row.get(1)?,
                ThreadView {
                    node: node.and_then(|text| NodeId::parse(&text).ok()),
                    link: None,
                    created: row.get::<_, i64>(3)? != 0,
                    last_seq: row.get::<_, i64>(4)? as u64,
                    last_line: row.get(5)?,
                    last_at: row.get(6)?,
                    last_line_at: row.get(31)?,
                    turn_open: row.get::<_, i64>(7)? != 0,
                    started_seq: row.get::<_, i64>(8)? as u64,
                    ended_seq: row.get::<_, i64>(9)? as u64,
                    told_seq: row.get::<_, i64>(23)? as u64,
                    outcome: outcome.as_deref().and_then(outcome_of),
                    error: row.get(11)?,
                    live: live.as_deref().and_then(live_of),
                    nudged_seq: row.get::<_, i64>(13)? as u64,
                    stuck_seq: row.get::<_, i64>(14)? as u64,
                    opening,
                    compacted_seq,
                    opening_at,
                    gap_at: row.get::<_, i64>(16)? as u64,
                    idle_turn: if row.get::<_, i64>(7)? != 0 && crate::runner::compaction::standalone_message(&row.get::<_, String>(17)?).is_some() { row.get::<_, i64>(8)? as u64 } else { 0 },
                    sent: row.get(17)?,
                    cut_seq: row.get::<_, i64>(18)? as u64,
                    tools: row.get(19)?,
                    context_used: None,
                    context_limit: None,
                    held: Vec::new(),
                    stopped: Vec::new(),
                    stopped_processes: false,
                    retry,
                    resumed,
                    user_stopped_turn,
                    ended_how,
                    pending_recovery,
                    handoff_owed: row.get::<_, i64>(27)? != 0,
                    last_host: Host::from_text(&row.get::<_, String>(28)?),
                    fork_carry: row.get::<_, i64>(29)? != 0,
                    rotation_sent: serde_json::from_str(&row.get::<_, String>(30)?).ok(),
                    nudge_at: 0,
                    reply_block: 0,
                    moved: false,
                },
            ))
        };
        let (id, thread, view) = read(row).map_err(|err| err.to_string())?;
        let Ok(thread) = ThreadId::parse(&thread) else { continue };
        ids.insert(thread.clone(), id);
        // A gap recorded before and still open stays given up on.
        let gaps = if gap_open(&view) { GAP_RECORDED } else { 0 };
        threads.insert(thread, Mem { taken: view.last_seq, view, gaps, listeners: Vec::new() });
    }
    Ok((threads, ids))
}

/// Whether `view` holds a recorded gap that is still open: the piece the
/// thread's list stops before is the next one.
fn gap_open(view: &ThreadView) -> bool {
    view.gap_at != 0 && view.gap_at == view.last_seq.saturating_add(1)
}

/// The watchdog's last restore of the hub's databases, as it said it in
/// [`pill_watchdog::restored_path`] ([`pill_watchdog::restored_marker`],
/// read back by [`pill_watchdog::parse_restored`]): its `rollback_id`, `at`
/// and `copy_at`. None with no such file, or one that cannot be read or
/// names no rollback (said, never fatal).
pub fn read_restored(data: &Path) -> Option<pill_proto::wire::HubRestored> {
    let path = pill_watchdog::restored_path(data);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
        Err(err) => {
            eprintln!("pill-hub: {}: {err}", path.display());
            return None;
        }
    };
    let said: serde_json::Value = match serde_json::from_slice(&bytes) {
        Ok(said) => said,
        Err(err) => {
            eprintln!("pill-hub: {}: {err}", path.display());
            return None;
        }
    };
    let restore = pill_watchdog::parse_restored(&said)?;
    Some(pill_proto::wire::HubRestored { id: restore.rollback_id, at: restore.at, copy_at: restore.copy_at })
}

/// Where the threads whose transcripts were dropped are kept, one id a
/// line, beside the store (`transcripts.forgotten`): never a database file,
/// so a watchdog that puts the databases back to an earlier copy leaves it
/// as it is, and a thread dropped since stays dropped.
pub fn forgotten_path(store: &Path) -> PathBuf {
    store.with_extension("forgotten")
}

/// The dropped threads [`forgotten_path`] keeps. A line that is no thread's
/// id (one cut short by a stop) is passed over. Past twice
/// [`FORGOTTEN_KEPT`] lines, the file is written again with its newest
/// [`FORGOTTEN_KEPT`]. None kept, or none to read, is none dropped.
fn load_forgotten(path: &Path) -> HashSet<ThreadId> {
    load_forgotten_keeping(path, FORGOTTEN_KEPT)
}

/// [`load_forgotten`], cut back past twice `keep`.
fn load_forgotten_keeping(path: &Path, keep: usize) -> HashSet<ThreadId> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return HashSet::new(),
        Err(err) => {
            eprintln!("pill-hub: {}: the dropped threads could not be read: {err}", path.display());
            return HashSet::new();
        }
    };
    // Each line read alone: one torn by a stop, or holding a byte that is
    // not UTF-8, is that line's loss, never the whole file's.
    let lines: Vec<ThreadId> =
        bytes.split(|byte| *byte == b'\n').filter_map(|line| std::str::from_utf8(line).ok()).filter_map(|line| ThreadId::parse(line.trim()).ok()).collect();
    if lines.len() <= 2 * keep {
        return lines.into_iter().collect();
    }
    // The newest, each once, in the order they were dropped.
    let mut kept: Vec<ThreadId> = Vec::with_capacity(keep);
    let mut seen = HashSet::with_capacity(keep);
    for thread in lines.into_iter().rev() {
        if kept.len() == keep {
            break;
        }
        if seen.insert(thread.clone()) {
            kept.push(thread);
        }
    }
    kept.reverse();
    let mut body = String::with_capacity(kept.len() * 27);
    for thread in &kept {
        body.push_str(thread.as_str());
        body.push('\n');
    }
    let tmp = path.with_extension("forgotten.tmp");
    // Flushed through the handle it is written by: Windows flushes no other.
    // Closed by the end of its step, before the rename.
    let written = std::fs::File::create(&tmp)
        .and_then(|mut file| std::io::Write::write_all(&mut file, body.as_bytes()).and_then(|()| file.sync_all()))
        .and_then(|()| std::fs::rename(&tmp, path))
        .and_then(|()| sync_parent(path));
    if let Err(err) = written {
        eprintln!("pill-hub: {}: the dropped threads could not be cut back: {err}", path.display());
    }
    seen
}

/// Adds `threads` to [`forgotten_path`], flushed to disk. A file whose
/// last line a stop cut short is given its line end first, so the first
/// thread added is never glued onto it (and lost with it). The file made
/// here is flushed into its folder too.
fn append_forgotten(path: &Path, threads: &[&ThreadId]) -> std::io::Result<()> {
    use std::io::Write as _;
    #[cfg(unix)]
    use std::os::unix::fs::FileExt as _;
    let mut file = std::fs::OpenOptions::new().create(true).read(true).append(true).open(path)?;
    let len = file.metadata()?.len();
    let mut body = String::with_capacity(threads.len() * 27 + 1);
    if len > 0 {
        let mut last = [0u8; 1];
        #[cfg(unix)]
        file.read_exact_at(&mut last, len - 1)?;
        // Read where it names: writes still go to the end (append).
        #[cfg(windows)]
        crate::win_os::read_exact_at(&file, &mut last, len - 1)?;
        if last[0] != b'\n' {
            body.push('\n');
        }
    }
    for thread in threads {
        body.push_str(thread.as_str());
        body.push('\n');
    }
    file.write_all(body.as_bytes())?;
    file.sync_data()?;
    if len == 0 {
        sync_parent(path)?;
    }
    Ok(())
}

/// Flushes `path`'s folder, so a file made or renamed into it is there
/// after a crash. (Windows opens no folder as a file does.)
fn sync_parent(path: &Path) -> std::io::Result<()> {
    match path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        #[cfg(unix)]
        Some(dir) => std::fs::File::open(dir)?.sync_all(),
        #[cfg(windows)]
        Some(dir) => pill_platform::sealed_root::sync_dir(dir),
        None => Ok(()),
    }
}

/// The harness and model each thread's latest turn was started on.
#[allow(clippy::type_complexity)]
fn load_runs(conn: &Connection) -> Result<HashMap<ThreadId, (Option<String>, Option<String>)>, String> {
    let mut stmt = conn.prepare("SELECT thread, harness, model FROM runs_on").map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?, row.get::<_, Option<String>>(2)?)))
        .map_err(|err| err.to_string())?;
    let mut runs = HashMap::new();
    for row in rows {
        let (thread, harness, model) = row.map_err(|err| err.to_string())?;
        if let Ok(thread) = ThreadId::parse(&thread) {
            runs.insert(thread, (harness, model));
        }
    }
    Ok(runs)
}

/// The asks that were open when the store was last written.
fn load_asks(conn: &Connection) -> Result<HashMap<AskId, OpenAsk>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT a.ask, t.thread, a.seq, d.body FROM ask a JOIN thread t ON t.id = a.t \
             LEFT JOIN detail d ON d.t = a.t AND d.seq = a.seq",
        )
        .map_err(|err| err.to_string())?;
    let mut rows = stmt.query([]).map_err(|err| err.to_string())?;
    let mut asks = HashMap::new();
    while let Some(row) = rows.next().map_err(|err| err.to_string())? {
        let read = |row: &rusqlite::Row<'_>| -> rusqlite::Result<(String, String, i64, Option<String>)> {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        };
        let (ask, thread, seq, beside) = read(row).map_err(|err| err.to_string())?;
        let (Ok(ask), Ok(thread)) = (AskId::parse(&ask), ThreadId::parse(&thread)) else { continue };
        let beside: Beside = beside.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        let Some(detail) = beside.ask else { continue };
        asks.insert(ask, OpenAsk { thread, seq: seq as u64, detail });
    }
    Ok(asks)
}

impl Transcripts {
    /// Opens the store, reads what it knows of every thread, and starts the
    /// one thread that writes. Acknowledgements go out through `outbox`;
    /// turn marks and what a harness asks, once written, go to `marks`.
    pub fn open(
        path: &Path,
        grouping: Grouping,
        outbox: Outbox,
        marks: mpsc::UnboundedSender<Msg>,
    ) -> Result<Transcripts, String> {
        let conn = open_for_writing(path)?;
        // What was written before the index was, or by a hub without it (or
        // before its index changed shape): as much as a quick start allows
        // now, the rest a step at a time once the writer runs, between
        // writes, so no write waits on it.
        let mut behind = said::behind(&conn).map_err(|err| format!("{}: what Memory's index has read: {err}", path.display()))?;
        said::catch_up(&conn, &mut behind, said::OPEN_BUDGET).map_err(|err| format!("{}: indexing what was said: {err}", path.display()))?;
        let (threads, ids) = load(&conn)?;
        let asks = load_asks(&conn)?;
        let runs = load_runs(&conn)?;
        let retention = load_retention(&conn).map_err(|err| format!("{}: {err}", path.display()))?;
        // The threads dropped before, by this hub or one before it: still
        // dropped, whatever the record now says of them (a watchdog that
        // put the databases back to an earlier copy puts back neither this
        // file nor their removal). One the store holds again is dropped
        // again, from memory now and from disk by the first write.
        let forgotten = load_forgotten(&forgotten_path(path));
        let held_again: Vec<ThreadId> = forgotten.iter().filter(|thread| threads.contains_key(*thread) || runs.contains_key(*thread)).cloned().collect();
        let shared = Arc::new(Shared {
            threads: Mutex::new(threads),
            asks: Mutex::new(asks),
            runs: Mutex::new(runs),
            forgotten: Mutex::new(forgotten),
            output_awaited: Mutex::default(),
            retention: Mutex::new(retention),
            uploads: Mutex::new(KeptUploads::default()),
            counts: Counts::default(),
        });
        for thread in &held_again {
            shared.let_go(thread);
        }
        let (tx, rx) = mpsc::unbounded_channel();
        let room = Arc::new(Semaphore::new(grouping.backlog.max(1)));
        let writer = Writer {
            conn,
            rx,
            shared: shared.clone(),
            ids,
            tails: HashMap::new(),
            outbox,
            marks,
            every: grouping.every,
            most: grouping.most.max(1),
            behind,
            settles: Vec::new(),
            retry_at: None,
            backoff: CATCH_UP_BACKOFF,
            forgotten_path: forgotten_path(path),
            forgotten_kept: held_again.iter().cloned().collect(),
        };
        std::thread::Builder::new()
            .name("pill-transcripts".into())
            .spawn(move || writer.run())
            .map_err(|err| format!("the transcript writer: {err}"))?;
        if !held_again.is_empty() {
            eprintln!("pill-hub: dropping again the transcripts of {} threads dropped before", held_again.len());
            for thread in held_again {
                let _ = tx.send(Write::Forget(thread));
            }
        }
        Ok(Transcripts { inner: Arc::new(Inner { path: path.to_path_buf(), shared, tx, room, readers: Readers::default(), reclaim_until: AtomicI64::new(0), restore: Mutex::new(None) }) })
    }

    /// The hub's watchdog put its databases back to the copy made before an
    /// update that failed ([`pill_proto::wire::HubRestored`]), as it says
    /// beside them: until [`RESTORE_RECLAIM_MS`] after it, named in every
    /// welcome ([`Transcripts::recent_restore`]), and a piece of a thread
    /// the hub holds nothing of makes it its node's, whatever its number,
    /// so that node is named it at 0 ([`Transcripts::have`]) and sends
    /// again what it keeps of the threads begun after the copy.
    pub fn restored(&self, restore: pill_proto::wire::HubRestored) {
        self.inner.reclaim_until.store(restore.at.saturating_add(RESTORE_RECLAIM_MS), Ordering::Relaxed);
        *self.inner.restore.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(restore);
    }

    /// The watchdog's last restore of the hub's databases
    /// ([`Transcripts::restored`]), however long ago.
    pub fn last_restore(&self) -> Option<pill_proto::wire::HubRestored> {
        self.inner.restore.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// [`Transcripts::last_restore`] while it is recent
    /// ([`pill_proto::wire::HubRestored::recent_at`]), for a welcome: the
    /// same window in which a thread the hub holds nothing of is its
    /// node's ([`Transcripts::restored`]). None past it.
    pub fn recent_restore(&self) -> Option<pill_proto::wire::HubRestored> {
        self.last_restore().filter(|restore| restore.recent_at(crate::now_ms()).is_some())
    }

    /// Whether a thread the hub holds nothing of is taken up out of order
    /// now ([`Transcripts::restored`]).
    fn reclaims(&self) -> bool {
        crate::now_ms() < self.inner.reclaim_until.load(Ordering::Relaxed)
    }

    /// The harness and model the hub starts a turn of `thread` on, said
    /// before the node is sent the turn: the start the node writes for it
    /// carries them (`stamp`). A node names the model only when its
    /// harness's session starts, so every later turn's start came without
    /// one, and a client could only guess it from the thread's model now.
    /// Kept on disk as well, written before any piece the node sends after,
    /// so a hub that restarts before the start comes still stamps it.
    pub fn runs_on(&self, thread: &ThreadId, harness: Option<String>, model: Option<String>) {
        {
            let mut runs = self.inner.shared.runs();
            if self.inner.shared.is_forgotten(thread) {
                return;
            }
            runs.insert(thread.clone(), (harness.clone(), model.clone()));
        }
        let _ = self.inner.tx.send(Write::RunsOn { thread: thread.clone(), harness, model });
    }

    /// The harness the thread's last turn was started on (`runs_on`), as
    /// kept across a restart. None for a thread never started, or started
    /// before the hub kept it.
    pub fn runs_on_harness(&self, thread: &ThreadId) -> Option<String> {
        self.inner.shared.runs().get(thread).and_then(|(harness, _)| harness.clone())
    }

    /// The model the thread's last turn was started on (`runs_on`), when
    /// the hub named one.
    pub fn runs_on_model(&self, thread: &ThreadId) -> Option<String> {
        self.inner.shared.runs().get(thread).and_then(|(_, model)| model.clone())
    }

    /// The harness the node said the thread's last turn was started in, from
    /// the piece that marks that start (`started_seq`) as it was written:
    /// what the node said, or what the hub stamped where it said none
    /// ([`Transcripts::stamp`]). A node that held the thread in another
    /// harness than the hub started it on says so here. None for a thread
    /// never started, or whose start named none. This reads the disk: call
    /// it off the async threads.
    pub fn started_harness(&self, thread: &ThreadId) -> Option<String> {
        let started = self.view(thread)?.started_seq;
        if started == 0 {
            return None;
        }
        let pieces = self.read(thread, started - 1, 1, false).ok()?;
        pieces.into_iter().find(|piece| piece.seq == started).and_then(|piece| match piece.turn {
            Some(TurnMark::Started { harness, .. }) => harness.filter(|harness| !harness.trim().is_empty()),
            _ => None,
        })
    }

    /// Writes into a turn's start what the node left out of it: the harness
    /// and model the hub started that turn on (`runs_on`). What the node did
    /// say stays. Before `take`, so the piece is kept, written and heard as
    /// stamped.
    pub fn stamp(&self, piece: &mut EntryFrame) {
        let Some(TurnMark::Started { harness, model, .. }) = &mut piece.turn else { return };
        if harness.is_some() && model.is_some() {
            return;
        }
        let Some((ran_by, ran_on)) = self.inner.shared.runs().get(&piece.thread).cloned() else { return };
        if harness.is_none() {
            *harness = ran_by;
        }
        if model.is_none() {
            *model = ran_on;
        }
    }

    /// Looks at a piece from `node` and says what becomes of it. A piece
    /// that is [`Taken::Next`] must then be handed to [`Transcripts::write`].
    pub fn take(&self, node: &NodeId, piece: &EntryFrame) -> Taken {
        self.take_from(node, piece, false)
    }

    /// As [`Transcripts::take`], from a node, or from a cloud sandbox's
    /// link (`sandbox_link`). A link's piece is taken only for a thread it
    /// runs ([`ThreadView::link`]): it never becomes any thread's node, and
    /// a piece of a thread the hub does not know, or that the link does not
    /// run, is [`Taken::Foreign`], with nothing kept of it. A node's piece
    /// of a thread whose transcript was dropped is [`Taken::Gone`].
    pub fn take_from(&self, node: &NodeId, piece: &EntryFrame, sandbox_link: bool) -> Taken {
        let counts = &self.inner.shared.counts;
        let mut threads = self.inner.shared.threads();
        // A thread whose transcript was dropped is no node's any more.
        // Checked under `threads`: it is not forgotten before this is done.
        if self.inner.shared.is_forgotten(&piece.thread) {
            counts.foreign.fetch_add(1, Ordering::Relaxed);
            return if sandbox_link { Taken::Foreign } else { Taken::Gone };
        }
        let mem = if sandbox_link {
            match threads.get_mut(&piece.thread) {
                Some(mem) if mem.view.link.as_ref() == Some(node) => mem,
                _ => {
                    counts.foreign.fetch_add(1, Ordering::Relaxed);
                    return Taken::Foreign;
                }
            }
        } else {
            let mem = threads.entry(piece.thread.clone()).or_default();
            // The sandbox link that runs it: taken as its own, never made
            // its node.
            let by_link = mem.view.link.as_ref() == Some(node);
            match &mem.view.node {
                _ if by_link => {}
                // A thread a cloud sandbox runs is never a node's.
                None if mem.view.link.is_some() => {
                    counts.foreign.fetch_add(1, Ordering::Relaxed);
                    return Taken::Foreign;
                }
                Some(owner) if owner != node => {
                    counts.foreign.fetch_add(1, Ordering::Relaxed);
                    return Taken::Foreign;
                }
                Some(_) => {}
                // A thread the hub holds nothing of is made the node's by
                // the piece that begins it. One out of order is a gap of no
                // node's: never named to it at 0 in a welcome, as if the hub
                // had lost what it acknowledged (a dropped thread from
                // before the hub kept which, or one never kept here). Only
                // after a restore ([`Transcripts::restored`]) is it the
                // node's at once, so it sends again what it keeps.
                None if mem.view.last_seq == 0 && mem.taken == 0 && piece.seq != 1 && !self.reclaims() => {}
                None => mem.view.node = Some(node.clone()),
            }
            mem
        };
        if piece.seq <= mem.taken {
            counts.repeats.fetch_add(1, Ordering::Relaxed);
            return Taken::Repeat { have: mem.view.last_seq };
        }
        if piece.seq == mem.taken + 1 {
            mem.taken = piece.seq;
            mem.gaps = 0;
            counts.taken.fetch_add(1, Ordering::Relaxed);
            // Whoever listens to the thread hears the piece now, before it
            // is written, without what an action was given and returned.
            // Nobody is waited for: a listener with no room is let go.
            if !mem.listeners.is_empty() {
                let heard = Arc::new(EntryFrame {
                    thread: piece.thread.clone(),
                    seq: piece.seq,
                    at: piece.at,
                    block: piece.block,
                    open: piece.open,
                    entry: piece.entry.clone(),
                    detail: None,
                    turn: piece.turn.clone(),
                    ask: None,
                    retract: piece.retract,
                });
                let mut let_go = 0;
                mem.listeners.retain(|listener| match listener.try_send(heard.clone()) {
                    Ok(()) => true,
                    Err(mpsc::error::TrySendError::Full(_)) => {
                        let_go += 1;
                        false
                    }
                    // It stopped listening.
                    Err(mpsc::error::TrySendError::Closed(_)) => false,
                });
                counts.heard.fetch_add(mem.listeners.len() as u64, Ordering::Relaxed);
                counts.let_go.fetch_add(let_go, Ordering::Relaxed);
            }
            // The piece that was missing has come after all.
            let healed = mem.view.gap_at != 0;
            drop(threads);
            if healed {
                self.set(&piece.thread, Meta::Gap(0));
            }
            return Taken::Next;
        }
        mem.gaps = mem.gaps.saturating_add(1);
        counts.gaps.fetch_add(1, Ordering::Relaxed);
        Taken::Gap { have: mem.view.last_seq, times: mem.gaps }
    }

    /// Gives up on a thread's gap: piece `at` is recorded as never come
    /// ([`Meta::Gap`]), and no piece beyond it drops the connection again
    /// ([`GAP_RECORDED`]). Says whether it was not recorded at `at`
    /// already, so whoever is told of it is told once.
    /// Checked, marked and applied under one hold of `threads`, as
    /// [`Transcripts::set`] is: a thread forgotten meanwhile is left alone.
    pub fn record_gap(&self, thread: &ThreadId, at: u64) -> bool {
        let change = Meta::Gap(at);
        {
            let mut threads = self.inner.shared.threads();
            if self.inner.shared.is_forgotten(thread) {
                return false;
            }
            let Some(mem) = threads.get_mut(thread) else { return false };
            mem.gaps = GAP_RECORDED;
            if mem.view.gap_at == at {
                return false;
            }
            Self::apply(&mut mem.view, &change);
        }
        let _ = self.inner.tx.send(Write::Meta { thread: thread.clone(), change, done: None });
        true
    }

    /// Listens to a thread: every piece from now on as it is taken, before
    /// it is written, in order. Gives the number of the last piece taken
    /// so far, so every piece numbered above it follows. `room` is how many
    /// pieces may wait for the listener: one more, and it is let go, its
    /// receiver ends, and it listens again and reads what passed.
    ///
    /// A thread whose transcript was dropped has nothing to hear: its
    /// receiver ends at once, and nothing is kept of it.
    pub fn listen(&self, thread: &ThreadId, room: usize) -> (u64, mpsc::Receiver<Arc<EntryFrame>>) {
        let (tx, rx) = mpsc::channel(room.max(1));
        let mut threads = self.inner.shared.threads();
        if self.inner.shared.is_forgotten(thread) {
            drop(tx);
            return (0, rx);
        }
        let mem = threads.entry(thread.clone()).or_default();
        // Those that stopped listening while the thread was still.
        mem.listeners.retain(|listener| !listener.is_closed());
        mem.listeners.push(tx);
        (mem.taken, rx)
    }

    /// Whether pieces of a thread have been taken and are not yet written.
    pub fn unwritten(&self, thread: &ThreadId) -> bool {
        self.inner.shared.threads().get(thread).is_some_and(|mem| mem.taken > mem.view.last_seq)
    }

    /// The runner is told once ([`Msg::FirstOutput`]) as the next piece
    /// `thread`'s agent says or does something in is written, unless it is
    /// let go of first ([`Transcripts::first_output_past`]).
    pub(crate) fn tell_first_output(&self, thread: &ThreadId) {
        self.inner.shared.output_awaited().insert(thread.clone());
    }

    /// Nothing waits on `thread`'s first output any more.
    pub(crate) fn first_output_past(&self, thread: &ThreadId) {
        self.inner.shared.output_awaited().remove(thread);
    }

    /// Hands a taken piece to the writer. Waits when too many are waiting
    /// already, which makes the node wait in turn.
    pub async fn write(&self, node: &NodeId, mut piece: EntryFrame) {
        // Done already to a node's piece, before it was heard (`nodes`):
        // whatever else hands one in writes no secret an agent kept either.
        crate::sealed_args::seal_piece(&mut piece);
        let room = self.inner.room.clone().acquire_owned().await.ok();
        let _ = self.inner.tx.send(Write::Piece { node: node.clone(), piece: Box::new(piece), _room: room });
    }

    /// Sends a frame to a node once everything handed in before it is on
    /// disk. Frames sent this way reach the node in the order given.
    pub fn send_after(&self, node: &NodeId, frame: &HubFrame) {
        if let Ok(frame) = serde_json::to_string(frame) {
            let _ = self.inner.tx.send(Write::Send { node: node.clone(), on: None, frame });
        }
    }

    /// [`Transcripts::send_after`], on the node's connection `conn` alone
    /// ([`crate::outbox::Outbox::send_text_on`]): never sent on one that
    /// took its place meanwhile. For what is made again for each connection.
    pub fn send_after_on(&self, node: &NodeId, conn: u64, frame: &HubFrame) {
        if let Ok(frame) = serde_json::to_string(frame) {
            let _ = self.inner.tx.send(Write::Send { node: node.clone(), on: Some(conn), frame });
        }
    }

    fn apply(view: &mut ThreadView, change: &Meta) {
        match change {
            Meta::Node(node) => view.node = Some(node.clone()),
            Meta::Link(link) => view.link = link.clone(),
            Meta::Created(created) => view.created = *created,
            Meta::Unplaced => {
                view.node = None;
                view.created = false;
            }
            Meta::Live(live) => view.live = Some(*live),
            Meta::Nudged(seq) => {
                view.nudged_seq = *seq;
                view.nudge_at = if *seq == 0 { 0 } else { view.last_seq };
                view.reply_block = 0;
                view.moved = false;
            }
            Meta::Stuck(seq) => view.stuck_seq = *seq,
            Meta::Cut(seq) => view.cut_seq = *seq,
            // Sent before a compaction already written: forgotten.
            Meta::Opening { digest, at } => {
                if *at >= view.compacted_seq {
                    view.opening = digest.clone();
                    view.opening_at = *at;
                }
            }
            Meta::Tools(digest) => view.tools = digest.clone(),
            Meta::Sent(message) => {
                // Another message: the next start is not the last one's.
                if !message.is_empty() && *message != view.sent {
                    view.idle_turn = 0;
                }
                view.sent = message.clone();
            }
            Meta::Outcome { outcome, error } => {
                view.outcome = Some(*outcome);
                view.error = error.clone();
                view.turn_open = false;
            }
            Meta::Gap(at) => view.gap_at = *at,
            Meta::Context { used, limit } => {
                view.context_used = *used;
                view.context_limit = *limit;
            }
            Meta::Held(messages) => view.held = messages.clone(),
            Meta::Stopped { what, processes } => {
                view.stopped = what.clone();
                view.stopped_processes = *processes;
            }
            Meta::Retry(kept) => view.retry = kept.as_deref().cloned(),
            Meta::Resumed(kept) => view.resumed = *kept,
            Meta::Told(seq) => view.told_seq = view.told_seq.max(*seq),
            Meta::ForkCarry(owed) => view.fork_carry = *owed,
            Meta::UserStopped(turn) => view.user_stopped_turn = turn.as_deref().map(Into::into),
            Meta::PendingRecovery(pending) => view.pending_recovery = pending.clone(),
            Meta::HandoffOwed(owed) => view.handoff_owed = *owed,
            Meta::LastHost(host) => view.last_host = Some(host.clone()),
            Meta::RotationSent(sent) => view.rotation_sent = sent.clone(),
            Meta::NoNode => view.node = None,
        }
    }

    /// Changes what the hub knows of a thread. It holds at once for every
    /// reader in this process, and is on disk soon after.
    pub fn set(&self, thread: &ThreadId, change: Meta) {
        if !self.apply_unless_forgotten(thread, &change) {
            return;
        }
        if change.in_memory() {
            return;
        }
        let _ = self.inner.tx.send(Write::Meta { thread: thread.clone(), change, done: None });
    }

    /// As [`Transcripts::set`], and returns once the change is on disk.
    pub async fn set_durable(&self, thread: &ThreadId, change: Meta) {
        if !self.apply_unless_forgotten(thread, &change) {
            return;
        }
        let (done, wait) = oneshot::channel();
        if self.inner.tx.send(Write::Meta { thread: thread.clone(), change, done: Some(done) }).is_ok() {
            let _ = wait.await;
        }
    }

    /// Applies `change` to what is held in memory of `thread`, checked
    /// under `threads` as not forgotten; says whether it was.
    fn apply_unless_forgotten(&self, thread: &ThreadId, change: &Meta) -> bool {
        let mut threads = self.inner.shared.threads();
        if self.inner.shared.is_forgotten(thread) {
            return false;
        }
        Self::apply(&mut threads.entry(thread.clone()).or_default().view, change);
        true
    }

    /// Returns once everything handed in before it has been written.
    pub async fn flush(&self) {
        let (done, wait) = oneshot::channel();
        if self.inner.tx.send(Write::Flush(done)).is_ok() {
            let _ = wait.await;
        }
    }

    /// Copies the conversation `source` shows in `version` of `versions`
    /// into the new thread `dest` (`thread.fork`), up to its piece `upto`
    /// inclusive, or all it has written: numbered from 1 with no gap, with
    /// what its actions were given and returned, and indexed for Memory, so
    /// the new thread reads whole (and is found) the moment the copy
    /// returns, before any row names it. What a harness asked that is still
    /// open is left out, as are words taken back and the source's own
    /// helpers; a block or a turn the copy ends inside is closed, and work
    /// still under way (a subagent, a consult, a question between threads)
    /// is settled as stopped ([`fork_prepare`]). Messages keep the files
    /// they carried. Read off the writer, then written a part at a time, so
    /// a long thread never holds other threads' pieces up; a source past
    /// [`ForkLimits`] is refused. `dest`'s next piece from a node follows
    /// the last one copied, and its first turn is owed the conversation
    /// ([`ThreadView::fork_carry`]). A `dest` that holds pieces already is
    /// left as it is. Refused, with nothing kept, for `upto` past the end of
    /// `source`, or a thread whose transcript was dropped.
    pub async fn fork_copy(&self, source: &ThreadId, dest: &ThreadId, versions: &[pill_proto::ThreadVersion], version: u32, upto: Option<u64>) -> Result<ForkCopyStats, String> {
        self.fork_copy_within(source, dest, versions, version, upto, ForkLimits::default()).await
    }

    /// [`Transcripts::fork_copy`], within `limits`.
    pub async fn fork_copy_within(&self, source: &ThreadId, dest: &ThreadId, versions: &[pill_proto::ThreadVersion], version: u32, upto: Option<u64>, limits: ForkLimits) -> Result<ForkCopyStats, String> {
        if source == dest {
            return Err("a thread is never forked into itself".to_owned());
        }
        if self.inner.shared.is_forgotten(source) || self.inner.shared.is_forgotten(dest) {
            return Err("the thread is gone".to_owned());
        }
        let order = ForkOrder { source: source.clone(), dest: dest.clone(), versions: versions.to_vec(), version, upto };
        // How far each sweep was done before the copy reads the source's
        // pieces: one done after it may not have taken what the copy holds.
        let swept = self.inner.shared.retention().swept.clone();
        let this = self.clone();
        let mut prepared = tokio::task::spawn_blocking(move || this.with_reader(|conn| fork_prepare(conn, &order, &limits))).await.map_err(|err| err.to_string())??;
        if let Some(taint) = prepared.finish.taint.as_mut() {
            taint.swept = swept;
        }
        if prepared.held > 0 {
            let view = self.view(dest).unwrap_or_default();
            return Ok(ForkCopyStats { pieces: prepared.held, upto: prepared.upto, last_line: view.last_line, last_at: view.last_at });
        }
        if prepared.rows.is_empty() {
            return Ok(ForkCopyStats { pieces: 0, upto: prepared.upto, ..ForkCopyStats::default() });
        }
        let total = prepared.rows.len();
        let mut rows = prepared.rows.into_iter();
        let mut finish = Some(Box::new(prepared.finish));
        let mut sent = 0;
        loop {
            let chunk: Vec<ForkRow> = rows.by_ref().take(limits.chunk.max(1)).collect();
            sent += chunk.len();
            let last = sent >= total;
            let (done, wait) = oneshot::channel();
            let write = Write::ForkChunk { dest: dest.clone(), rows: chunk, finish: if last { finish.take() } else { None }, upto: prepared.upto, done: Some(done) };
            let written = match self.inner.tx.send(write) {
                Ok(()) => wait.await.unwrap_or_else(|_| Err("the transcript store is closed".to_owned())),
                Err(_) => Err("the transcript store is closed".to_owned()),
            };
            match written {
                Ok(stats) if last => return Ok(stats),
                Ok(_) => {}
                Err(why) => {
                    // What was written of it goes: nothing names it yet.
                    self.forget(dest);
                    return Err(why);
                }
            }
        }
    }

    /// Returns once everything handed in before it has been written and
    /// Memory's index has read every piece on disk: a store opened with
    /// more to index than a quick start allows catches up between writes.
    pub async fn index_settled(&self) {
        let (done, wait) = oneshot::channel();
        if self.inner.tx.send(Write::Settle(done)).is_ok() {
            let _ = wait.await;
        }
    }

    /// Drops a thread's transcript whole: its pieces, what its actions were
    /// given and returned, its open asks, what Memory indexed of it, and
    /// what the hub kept beside it. For a thread the record removed that
    /// nobody may read again (a hidden hub worker, `thread.removed` with
    /// `hidden`). What is read from memory ([`Transcripts::view`], the
    /// thread's open asks, listening) is gone at once. What is read from
    /// disk ([`Transcripts::read`], [`Transcripts::search`], consults) is
    /// gone once the next write commits, in order with what was handed in
    /// before it: a frame for its node sent before this still goes. (Memory
    /// reads of a removed thread's rows are refused by the record at once
    /// either way.) From now on nothing more of the thread is taken, kept or
    /// written, and a node's piece of it is acknowledged ([`Taken::Gone`]).
    /// Doing it again, or for a thread the store never had, changes nothing.
    pub fn forget(&self, thread: &ThreadId) {
        self.inner.shared.mark_forgotten(thread);
        let _ = self.inner.tx.send(Write::Forget(thread.clone()));
    }

    /// `thread` called `integration` (as `profile`, by `tool`), whose
    /// manifest bounds what Pill keeps of its data: from now on, until its
    /// session is purged (or started fresh with no brief), what it writes
    /// to the record is tagged with it ([`Self::retention_sources`]), and a
    /// purge of it reaches the thread's session. The name it was called by
    /// is kept for as long as the transcript is, so a harness that names a
    /// tool bare is redacted with it. Kept in memory at once, and on disk
    /// in order.
    pub fn taint(&self, thread: &ThreadId, integration: &str, profile: Option<&IntegrationProfileId>, tool: Option<&str>, at: Millis) {
        self.taint_by(thread, integration, profile, tool, None, at);
    }

    /// [`Self::taint`], called at `server` (its MCP server's name, as the
    /// record gives it to the thread at the call): kept as the tool's is, so
    /// a purge takes the thread's calls by it also once its profile is gone
    /// or has another slug and that name can be worked out from nothing the
    /// record holds. A turn's harness calls by the name its turn was given:
    /// where a profile was renamed, or a sibling signed in or out, since
    /// that turn began, the name kept is the new one, not the call's.
    pub fn taint_by(&self, thread: &ThreadId, integration: &str, profile: Option<&IntegrationProfileId>, tool: Option<&str>, server: Option<&str>, at: Millis) {
        if self.inner.shared.is_forgotten(thread) {
            return;
        }
        let profile = profile.map(|p| p.to_string()).unwrap_or_default();
        {
            let mut retention = self.inner.shared.retention();
            let taints = retention.taints.entry(thread.clone()).or_default();
            match taints.iter_mut().find(|t| t.integration == integration && t.profile == profile) {
                Some(kept) => {
                    kept.first_at = kept.first_at.min(at);
                    kept.last_at = kept.last_at.max(at);
                }
                None => taints.push(Taint { integration: integration.to_owned(), profile: profile.clone(), first_at: at, last_at: at }),
            }
        }
        // A tool named as a server is kept would stand for that server.
        let tool = tool.map(str::trim).filter(|tool| !tool.is_empty() && !tool.starts_with(SEEN_SERVER)).map(str::to_owned);
        let server = server.map(str::trim).filter(|server| !server.is_empty()).map(|server| format!("{SEEN_SERVER}{server}"));
        let names = tool.into_iter().chain(server).collect();
        let _ = self.inner.tx.send(Write::Retention(RetentionWrite::Taint { thread: thread.clone(), integration: integration.to_owned(), profile, names, at }));
    }

    /// Whether `thread` called any retention-bound integration in its
    /// session.
    pub fn tainted(&self, thread: &ThreadId) -> bool {
        self.inner.shared.retention().taints.get(thread).is_some_and(|taints| !taints.is_empty())
    }

    /// Whether anything `thread` said since `since` may be of a
    /// retention-bound integration: tainted now ([`Self::tainted`]), or by a
    /// taint its session was cleared of since then, which is kept as history
    /// until a purge takes its window. What a purge took already is told by
    /// its markers ([`Self::holds_redactions`]).
    pub fn tainted_since(&self, thread: &ThreadId, since: Millis) -> bool {
        let retention = self.inner.shared.retention();
        retention.taints.get(thread).is_some_and(|taints| !taints.is_empty()) || retention.history.get(thread).is_some_and(|cleared| cleared.iter().any(|t| t.last_at >= since))
    }

    /// The retention-bound integrations `thread` called in its session, as
    /// the hub stamps them on its record writes: each with the time it was
    /// first called, which a rewrite never moves on.
    pub fn retention_sources(&self, thread: &ThreadId) -> Vec<RetentionSource> {
        let retention = self.inner.shared.retention();
        let Some(taints) = retention.taints.get(thread) else { return Vec::new() };
        let sources: Vec<RetentionSource> = taints
            .iter()
            .map(|t| RetentionSource { integration_id: t.integration.clone(), profile_id: IntegrationProfileId::parse(&t.profile).ok(), at: t.first_at })
            .collect();
        pill_proto::merge_retention_sources(&[], &sources)
    }

    /// The threads that called `scope`'s integration (and profile) in their
    /// sessions, each since it first did; with `before`, only those that
    /// first did at or before it.
    pub fn tainted_threads(&self, scope: &RetentionScope, before: Option<Millis>) -> Vec<RetentionThread> {
        let retention = self.inner.shared.retention();
        tainted_in(&retention, scope, before)
    }

    /// Whether a sweep of what is at or before `before` could take anything,
    /// of any integration: an action is that old, or a thread is kept as
    /// having called one that bounds what Pill keeps (what it wrote since is
    /// found by that alone). This reads the disk: call it off the async
    /// threads, [`Transcripts::flush`] first.
    pub fn retention_could_take(&self, before: Millis) -> Result<bool, String> {
        {
            let retention = self.inner.shared.retention();
            if !retention.taints.is_empty() || !retention.history.is_empty() {
                return Ok(true);
            }
        }
        self.with_reader(|conn| {
            conn.prepare_cached(&format!("SELECT EXISTS (SELECT 1 FROM piece WHERE {ACTION_WHERE} AND at <= ?1)"))
                .and_then(|mut stmt| stmt.query_row([before], |row| row.get(0)))
                .map_err(|err| err.to_string())
        })
    }

    /// `threads` owe their harness sessions a purge from `at`: until it is
    /// done ([`Self::session_cleared`]) their next turn starts a fresh
    /// session.
    pub fn owe_session_purge(&self, threads: &[ThreadId], at: Millis) {
        let threads: Vec<ThreadId> = threads.iter().filter(|t| !self.inner.shared.is_forgotten(t)).cloned().collect();
        if threads.is_empty() {
            return;
        }
        {
            let mut retention = self.inner.shared.retention();
            for thread in &threads {
                let since = retention.pending.entry(thread.clone()).or_insert(at);
                *since = (*since).max(at);
            }
        }
        let _ = self.inner.tx.send(Write::Retention(RetentionWrite::Pending(threads, at)));
    }

    /// Whether `thread` owes its session a purge.
    pub fn session_purge_owed(&self, thread: &ThreadId) -> bool {
        self.inner.shared.retention().pending.contains_key(thread)
    }

    /// Every thread that owes its session a purge.
    pub fn session_purges_owed(&self) -> Vec<ThreadId> {
        let mut out: Vec<ThreadId> = self.inner.shared.retention().pending.keys().cloned().collect();
        out.sort();
        out
    }

    /// `thread`'s session was purged on its node, or started fresh with no
    /// brief for a purge it owed: nothing it called up to `as_of` is in its
    /// context any more, so those taints go and a purge owed by then is
    /// paid. A call made after `as_of` (a turn that started meanwhile)
    /// keeps its taint, and a purge owed after it stays owed. Only those
    /// two: a rotation, a handoff, a fork or a carry-over that carries a
    /// brief or the history carries the taint on. With `reset_opening` (a
    /// session purged on its node) the opening the hub holds for it is
    /// forgotten too, in memory and on disk, so its next turn is sent its
    /// whole opening again.
    pub fn session_cleared(&self, thread: &ThreadId, as_of: Millis, reset_opening: bool) {
        let had = {
            let mut retention = self.inner.shared.retention();
            let mut had = false;
            let mut cleared: Vec<Taint> = Vec::new();
            if let Some(taints) = retention.taints.get_mut(thread) {
                let (gone, kept): (Vec<Taint>, Vec<Taint>) = taints.drain(..).partition(|t| t.last_at <= as_of);
                *taints = kept;
                had |= !gone.is_empty();
                cleared = gone.into_iter().map(|t| Taint { last_at: as_of, ..t }).collect();
                if taints.is_empty() {
                    retention.taints.remove(thread);
                }
            }
            // Kept as history: the Assistant's memory of what the thread
            // said up to now is still of the integration.
            if !cleared.is_empty() {
                retention.history.entry(thread.clone()).or_default().extend(cleared);
            }
            if retention.pending.get(thread).is_some_and(|since| *since <= as_of) {
                retention.pending.remove(thread);
                had = true;
            }
            had
        };
        if reset_opening {
            if let Some(mem) = self.inner.shared.threads().get_mut(thread) {
                mem.view.opening.clear();
                mem.view.opening_at = 0;
            }
        }
        if had || reset_opening {
            let _ = self.inner.tx.send(Write::Retention(RetentionWrite::Clear { thread: thread.clone(), as_of, reset_opening }));
        }
    }

    /// The cleared taints `scope` covers are let go, a purge having taken
    /// the window of each: with `cleared_before`, only those cleared by then
    /// (a sweep's cut-off); with `started_before`, only those begun by then
    /// (a disconnect's time: never one begun after a reconnect since).
    pub fn prune_retention_history(&self, scope: &RetentionScope, cleared_before: Option<Millis>, started_before: Option<Millis>) {
        {
            let mut retention = self.inner.shared.retention();
            retention.history.retain(|_, cleared| {
                cleared.retain(|t| {
                    !(t.integration == scope.integration_id
                        && scope.takes_profile(&t.profile)
                        && cleared_before.is_none_or(|before| t.last_at <= before)
                        && started_before.is_none_or(|before| t.first_at <= before))
                });
                !cleared.is_empty()
            });
        }
        let _ = self.inner.tx.send(Write::Retention(RetentionWrite::PruneHistory { scope: scope.clone(), cleared_before, started_before }));
    }

    /// Redacts every action `order` matches, written within its span, after
    /// every piece handed in before it and in a transaction of its own (a
    /// node's pieces are never held up in it): what it did, once on disk.
    /// In that same transaction the threads it reaches are found (those it
    /// redacted, and those that called it in their sessions), owed their
    /// session purges, and kept on the order's job.
    pub async fn redact_retention(&self, order: RetentionOrder) -> Result<RetentionRedacted, String> {
        let (done, rx) = oneshot::channel();
        self.inner.tx.send(Write::RedactRetention { order: Box::new(order), done }).map_err(|_| "the transcript store is closed".to_owned())?;
        rx.await.map_err(|_| "the transcript store is closed".to_owned())?
    }

    /// The runs of text of the turn of thread `thread` that ended at piece
    /// `to` (its end's mark), in order: the turn's start read from the
    /// store itself, back from `to` to the turn's start mark (or the end of
    /// the turn before), so a next turn begun in the same write never hides
    /// it. Only pieces of the turn are read; a run is the text pieces of one
    /// block numbered one after another, as every reader joins them (a
    /// block of 0, one piece alone). A piece taken back is no text. This
    /// reads the disk: call it off the async threads.
    pub fn turn_text_blocks(&self, thread: &ThreadId, to: u64) -> Result<Vec<TurnTextBlock>, String> {
        self.with_reader(|conn| read_turn_text_blocks(conn, thread, to).map_err(|err| err.to_string()))
    }

    /// Where the hub keeps attachments, said once it is known: the kept
    /// reply pictures of a thread dropped from now on are let go with it,
    /// and those of threads dropped before, now.
    pub fn set_uploads_dir(&self, uploads: PathBuf) {
        let owed = {
            let mut kept = self.inner.shared.uploads.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            kept.dir = Some(uploads.clone());
            std::mem::take(&mut kept.owed)
        };
        let_go_kept(uploads, owed);
    }

    /// How many attachments the hub keeps for thread `thread`'s replies
    /// ([`crate::reply_media`]). This reads the disk: call it off the async
    /// threads.
    pub fn kept_atts(&self, thread: &ThreadId) -> Result<usize, String> {
        self.with_reader(|conn| {
            conn.prepare_cached("SELECT count(*) FROM thread_kept_att WHERE thread = ?1")
                .and_then(|mut stmt| stmt.query_row([thread.as_str()], |row| row.get::<_, i64>(0)))
                .map(|n| n.max(0) as usize)
                .map_err(|err| err.to_string())
        })
    }

    /// Every attachment the hub keeps for a thread's replies
    /// ([`crate::reply_media`]), with its thread, as `(thread, att_id)`:
    /// what the origin notes of reply media kept before notes were are
    /// written from ([`crate::attachments::backfill_made_in`]). This reads
    /// the disk: call it off the async threads.
    pub fn all_kept_atts(&self) -> Result<Vec<(String, String)>, String> {
        self.with_reader(|conn| {
            conn.prepare_cached("SELECT thread, att_id FROM thread_kept_att ORDER BY created_at, thread, att_id")
                .and_then(|mut stmt| stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>())
                .map_err(|err| err.to_string())
        })
    }

    /// Says pieces of a run of text again, each in place
    /// ([`TextBlockRewrite`]), after every piece handed in before it and in
    /// a transaction of its own: each keeps its number and its share of
    /// the text, so the thread runs on with no gap and a reader holding
    /// some of the old pieces still joins it whole; its last line, Memory's
    /// entry of it and its handoff briefs follow when any piece changed.
    /// The kept pictures it names are kept for the thread with it. `false`:
    /// nothing said again (the thread forgotten, or a piece no longer says
    /// its old text), though what was kept is still the thread's to let go.
    pub async fn rewrite_text_block(&self, rewrite: TextBlockRewrite) -> Result<bool, String> {
        if self.inner.shared.is_forgotten(&rewrite.thread) {
            // Dropped meanwhile: what was kept for it goes too.
            self.inner.shared.let_go_kept(rewrite.kept_atts);
            return Ok(false);
        }
        let (done, rx) = oneshot::channel();
        self.inner.tx.send(Write::RewriteTextBlock { rewrite: Box::new(rewrite), done }).map_err(|_| "the transcript store is closed".to_owned())?;
        rx.await.map_err(|_| "the transcript store is closed".to_owned())?
    }

    /// The attachment the hub keeps for a picture thread `thread`'s replies
    /// named by `path` ([`crate::reply_media`]), the newest kept: none when
    /// none was kept, or the thread is forgotten. This reads the disk: call
    /// it off the async threads.
    pub fn kept_image_for_thread(&self, thread: &ThreadId, path: &str) -> Result<Option<pill_proto::AttachmentId>, String> {
        if self.inner.shared.is_forgotten(thread) {
            return Ok(None);
        }
        let kept: Option<String> = self.with_reader(|conn| {
            conn.prepare_cached("SELECT att_id FROM thread_kept_image WHERE thread = ?1 AND path = ?2")
                .and_then(|mut stmt| stmt.query_row(params![thread.as_str(), path], |row| row.get(0)).optional())
                .map_err(|err| err.to_string())
        })?;
        Ok(kept.and_then(|id| pill_proto::AttachmentId::parse(&id).ok()))
    }

    /// Every purge owed for a retention policy, oldest first.
    pub fn retention_jobs(&self) -> Vec<RetentionJob> {
        let mut jobs: Vec<RetentionJob> = self.inner.shared.retention().jobs.values().cloned().collect();
        jobs.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
        jobs
    }

    /// Keeps `job` as it is now: on disk before this answers.
    pub async fn keep_retention_job(&self, job: &RetentionJob) -> Result<(), String> {
        let body = serde_json::to_string(job).map_err(|err| err.to_string())?;
        self.inner.shared.retention().jobs.insert(job.id.clone(), job.clone());
        self.inner.tx.send(Write::Retention(RetentionWrite::Job { id: job.id.clone(), body: Some(body) })).map_err(|_| "the transcript store is closed".to_owned())?;
        self.flush().await;
        Ok(())
    }

    /// A purge all done: no longer kept.
    pub async fn drop_retention_job(&self, id: &str) {
        self.inner.shared.retention().jobs.remove(id);
        let _ = self.inner.tx.send(Write::Retention(RetentionWrite::Job { id: id.to_owned(), body: None }));
        self.flush().await;
    }

    /// How far `integration`'s `derived_max_days` sweep is done.
    pub fn swept_to(&self, integration: &str) -> Option<Millis> {
        self.inner.shared.retention().swept.get(integration).copied()
    }

    /// `integration`'s sweep is done up to `at`: kept on disk before this
    /// answers. Never moved back.
    pub async fn keep_swept_to(&self, integration: &str, at: Millis) {
        {
            let mut retention = self.inner.shared.retention();
            let kept = retention.swept.entry(integration.to_owned()).or_insert(at);
            *kept = (*kept).max(at);
        }
        let _ = self.inner.tx.send(Write::Retention(RetentionWrite::Swept { integration: integration.to_owned(), at }));
        self.flush().await;
    }

    /// As the hub starts, for the threads the record removed whose
    /// transcripts must go ([`Transcripts::forget`]): every one is
    /// forgotten, so a piece a node still sends of one is acknowledged and
    /// never starts it again, and what the store holds of one is dropped
    /// from disk. Gives how many it held anything of.
    pub fn forget_removed(&self, threads: impl IntoIterator<Item = ThreadId>) -> usize {
        let mut dropped = 0;
        for thread in threads {
            if self.inner.shared.mark_forgotten(&thread) {
                let _ = self.inner.tx.send(Write::Forget(thread));
                dropped += 1;
            }
        }
        dropped
    }

    pub fn view(&self, thread: &ThreadId) -> Option<ThreadView> {
        self.inner.shared.threads().get(thread).map(|mem| mem.view.clone())
    }

    /// What a harness asked and still waits on, if it does.
    pub fn open_ask(&self, ask: &AskId) -> Option<OpenAsk> {
        self.inner.shared.asks().get(ask).cloned()
    }

    /// Every ask a harness waits on, oldest first.
    pub fn open_asks(&self) -> Vec<(AskId, OpenAsk)> {
        let mut asks: Vec<(AskId, OpenAsk)> = self.inner.shared.asks().iter().map(|(ask, open)| (ask.clone(), open.clone())).collect();
        asks.sort_by(|a, b| a.0.cmp(&b.0));
        asks
    }

    /// Whether a thread's harness waits on an answer.
    pub fn asking(&self, thread: &ThreadId) -> bool {
        self.inner.shared.asks().values().any(|open| &open.thread == thread)
    }

    /// For a node's welcome: the last piece safely written of each of its
    /// threads, 0 for one the node runs of which none is: placed on it and
    /// not yet begun, or (only after a restore, [`Transcripts::restored`])
    /// one it sent a piece of the hub holds nothing of: a node that
    /// acknowledged pieces of it before the hub was put back to an earlier
    /// copy sends them again from the first. A piece of a thread the hub
    /// holds nothing of, out of order, never makes it the node's otherwise
    /// ([`Transcripts::take_from`]), nor is a dropped thread named (kept
    /// dropped across a restart, [`forgotten_path`]), so a 0 here is never
    /// said of a thread the hub forgot. A sandbox's link is told only
    /// of the threads the hub holds pieces of: one that never ran there is
    /// for any image to take up.
    pub fn have(&self, node: &NodeId) -> Vec<Ack> {
        let threads = self.inner.shared.threads();
        let mut have: Vec<Ack> = threads
            .iter()
            .filter(|(_, mem)| mem.view.held_by(node) && (mem.view.last_seq > 0 || mem.view.node.as_ref() == Some(node)))
            .map(|(thread, mem)| Ack { thread: thread.clone(), seq: mem.view.last_seq })
            .collect();
        have.sort_by(|a, b| a.thread.cmp(&b.thread));
        have
    }

    /// The threads a node holds.
    pub fn threads_on(&self, node: &NodeId) -> Vec<(ThreadId, ThreadView)> {
        let threads = self.inner.shared.threads();
        threads
            .iter()
            .filter(|(_, mem)| mem.view.held_by(node))
            .map(|(thread, mem)| (thread.clone(), mem.view.clone()))
            .collect()
    }

    /// Every thread with a turn to take up again (HC-R2,
    /// [`ThreadView::pending_recovery`]), and that turn.
    pub fn pending_recoveries(&self) -> Vec<(ThreadId, PendingRecovery)> {
        let threads = self.inner.shared.threads();
        threads.iter().filter_map(|(thread, mem)| mem.view.pending_recovery.as_deref().map(|pending| (thread.clone(), pending.clone()))).collect()
    }

    /// The ids of the threads a node (or a sandbox's link) holds, and
    /// nothing else of them: no view is copied.
    pub fn thread_ids_on(&self, node: &NodeId) -> Vec<ThreadId> {
        let threads = self.inner.shared.threads();
        threads.iter().filter(|(_, mem)| mem.view.held_by(node)).map(|(thread, _)| thread.clone()).collect()
    }

    /// The threads whose turn is open on a node.
    pub fn open_turns(&self) -> std::collections::HashSet<ThreadId> {
        let threads = self.inner.shared.threads();
        threads.iter().filter(|(_, mem)| mem.view.turn_open).map(|(thread, _)| thread.clone()).collect()
    }

    /// The threads of a node with a turn the hub cut while the node was
    /// away, whose end the node has not sent: each with the piece that
    /// marks the turn's start.
    pub fn cut_on(&self, node: &NodeId) -> Vec<(ThreadId, u64)> {
        let threads = self.inner.shared.threads();
        threads
            .iter()
            .filter(|(_, mem)| mem.view.cut_seq != 0 && mem.view.held_by(node))
            .map(|(thread, mem)| (thread.clone(), mem.view.cut_seq))
            .collect()
    }

    /// The questions `thread` put to other models (`EntryBody::Consult`),
    /// each as it last stood in its transcript, and whether it was still
    /// open then: found through the search index, which keeps one row per
    /// consult and the last piece said of it.
    pub fn consults_of(&self, thread: &ThreadId) -> Result<Vec<(bool, EntryBody)>, String> {
        self.with_reader(|conn| said::consults_of(conn, thread).map_err(|err| err.to_string()))
    }

    /// The questions between threads on `thread`'s transcript
    /// (`EntryBody::PeerAsk`, asked by it or of it), each as it last stood
    /// there, and whether it was still open then: found through the search
    /// index, which keeps one row per question and the last piece said of
    /// it. What a hub that restarted reads to settle what the one before it
    /// left open ([`crate::peer_entries::PeerEntries::settle_orphans`]).
    pub fn peers_of(&self, thread: &ThreadId) -> Result<Vec<(bool, EntryBody)>, String> {
        self.with_reader(|conn| said::peers_of(conn, thread).map_err(|err| err.to_string()))
    }

    /// The answers from other threads on `thread`'s transcript that came
    /// when no turn waited for them (`EntryBody::PeerAnswer`), as each last
    /// stands: what an `op_wait` on a question settled before reads.
    pub fn peer_answers_of(&self, thread: &ThreadId) -> Result<Vec<EntryBody>, String> {
        self.with_reader(|conn| said::peer_answers_of(conn, thread).map(|all| all.into_iter().map(|(_, entry)| entry).collect()).map_err(|err| err.to_string()))
    }

    /// How many threads a node holds whose turn is open.
    pub fn open_turns_on(&self, node: &NodeId) -> usize {
        let threads = self.inner.shared.threads();
        threads.values().filter(|mem| mem.view.turn_open && mem.view.held_by(node)).count()
    }

    pub fn tally(&self) -> Tally {
        let counts = &self.inner.shared.counts;
        let get = |n: &AtomicU64| n.load(Ordering::Relaxed);
        let listeners = self.inner.shared.threads().values().map(|mem| mem.listeners.iter().filter(|listener| !listener.is_closed()).count() as u64).sum();
        Tally {
            threads: self.inner.shared.threads().len() as u64,
            listeners,
            heard: get(&counts.heard),
            let_go: get(&counts.let_go),
            taken: get(&counts.taken),
            written: get(&counts.written),
            repeats: get(&counts.repeats),
            gaps: get(&counts.gaps),
            foreign: get(&counts.foreign),
            writes: get(&counts.writes),
            failed_writes: get(&counts.failed_writes),
            last_write_us: get(&counts.last_write_us),
            longest_write_us: get(&counts.longest_write_us),
            largest_write: get(&counts.largest_write),
        }
    }

    /// Reads the store with one of its readers ([`Readers`]), waiting while
    /// [`READERS_MAX`] are open. `read` never calls this again, itself or
    /// through another of the store's reads: each reader held would wait
    /// for one more, and enough of them at once would wait for ever. What
    /// `read` is given is all it needs: every read inside one takes `conn`.
    fn with_reader<T>(&self, read: impl FnOnce(&Connection) -> Result<T, String>) -> Result<T, String> {
        self.inner.readers.with(|| open_for_reading(&self.inner.path), read)
    }

    /// Which of `among` any transcript names, in a piece or in what an
    /// action was given or returned ([`pill_record::attachments_named_in`]),
    /// with how far each thread had been written as the look began
    /// ([`TranscriptsSeen`]), for [`Transcripts::attachments_named_since`]
    /// to read only what came after. Reads what is on disk: call
    /// [`Transcripts::flush`] first so nothing handed in waits unwritten.
    /// Reads every piece that holds `att_`: only for the hub's rare sweep of
    /// the files an ask stopped showing. Any error fails the look, so
    /// nothing is let go on one that was not whole. This reads the disk:
    /// call it off the async threads.
    pub fn attachments_named(&self, among: &[pill_proto::AttachmentId]) -> Result<(Vec<pill_proto::AttachmentId>, TranscriptsSeen), String> {
        self.with_reader(|conn| {
            // How far each was written first: anything after is read again.
            let seen = transcripts_seen(conn)?;
            let mut named = Vec::new();
            if !among.is_empty() {
                for sql in ["SELECT body FROM piece WHERE instr(body, 'att_') > 0", "SELECT body FROM detail WHERE instr(body, 'att_') > 0"] {
                    names_in_bodies(conn, sql, &[], among, &mut named)?;
                }
            }
            Ok((named, seen))
        })
        .map_err(|why| format!("the transcripts could not be read: {why}"))
    }

    /// As [`Transcripts::attachments_named`], over only what each thread
    /// had written past `seen` (a thread made since, whole): a thread whose
    /// last piece is the one seen is not read at all, the others by their
    /// thread and number, never the whole table. This reads the disk: call
    /// it off the async threads.
    pub fn attachments_named_since(&self, among: &[pill_proto::AttachmentId], seen: &TranscriptsSeen) -> Result<Vec<pill_proto::AttachmentId>, String> {
        self.with_reader(|conn| {
            let mut named = Vec::new();
            if among.is_empty() {
                return Ok(named);
            }
            for (t, thread, last) in thread_rows(conn)? {
                // Only a thread written past what was seen (or made since).
                let Some(&(pieces, details)) = (match seen.upto.get(&thread) {
                    Some(at) if at.last == last => None,
                    Some(at) => Some(&(at.pieces, at.details)),
                    None => Some(&(0, 0)),
                }) else {
                    continue;
                };
                names_in_bodies(conn, "SELECT body FROM piece WHERE t = ?1 AND seq > ?2 AND instr(body, 'att_') > 0", &[t, pieces], among, &mut named)?;
                names_in_bodies(conn, "SELECT body FROM detail WHERE t = ?1 AND seq > ?2 AND instr(body, 'att_') > 0", &[t, details], among, &mut named)?;
            }
            Ok(named)
        })
        .map_err(|why| format!("the transcripts could not be read: {why}"))
    }

    /// A thread's pieces after `after`, in order, `limit` at most. With
    /// `detail`, each action carries what it was given and what it returned.
    /// This reads the disk: call it off the async threads.
    pub fn read(&self, thread: &ThreadId, after: u64, limit: usize, detail: bool) -> Result<Vec<EntryFrame>, String> {
        self.with_reader(|conn| read_pieces(conn, thread, after, limit, detail))
    }

    /// What the action at piece `seq` was given and what it returned,
    /// whole: an action is said again as it runs and when it returns, and
    /// only its first piece carries what it was given, its last what it
    /// returned. So what any of its pieces lacks is read from the pieces of
    /// its block before it. `None` when that piece is no action's. This
    /// reads the disk: call it off the async threads.
    pub fn action_detail(&self, thread: &ThreadId, seq: u64) -> Result<Option<ActionDetail>, String> {
        self.with_reader(|conn| read_action_detail(conn, thread, seq))
    }

    /// A thread's pieces after `after` that the node had at `since` or
    /// later, in order, `limit` at most, without what actions were given
    /// and returned: what Memory reads of a thread whose project's memory
    /// came on at `since`. The limit counts only those pieces, so older
    /// ones never fill a page. This reads the disk: call it off the async
    /// threads.
    pub fn read_since(&self, thread: &ThreadId, after: u64, since: Millis, limit: usize) -> Result<Vec<EntryFrame>, String> {
        self.with_reader(|conn| {
            let sql = "SELECT p.seq, p.at, p.block, p.open, p.body, NULL FROM piece p \
                       WHERE p.t = (SELECT id FROM thread WHERE thread = ?1) AND p.seq > ?2 AND p.at >= ?3 \
                       ORDER BY p.seq LIMIT ?4";
            let mut stmt = conn.prepare_cached(sql).map_err(|err| err.to_string())?;
            let rows = stmt.query(params![thread.as_str(), after as i64, since, limit as i64]).map_err(|err| err.to_string())?;
            pieces_of(thread, rows)
        })
    }

    /// The pieces of a thread numbered below `before`: the `limit` with
    /// the highest numbers, lowest first, without what actions were given
    /// and returned. `u64::MAX` reads from the end. This reads the disk:
    /// call it off the async threads.
    pub fn read_before(&self, thread: &ThreadId, before: u64, limit: usize) -> Result<Vec<EntryFrame>, String> {
        self.with_reader(|conn| read_last_pieces(conn, thread, before, limit))
    }

    /// Whether a handoff entry of the thread after piece `after` was ever
    /// said running: the cheap look before its pieces are read to close
    /// what an earlier run of the hub left open ([`crate::handoff::orphans`]),
    /// so a thread that never moved harness is never read whole for it.
    /// This reads the disk: call it off the async threads.
    pub fn has_open_handoff(&self, thread: &ThreadId, after: u64) -> Result<bool, String> {
        self.with_reader(|conn| {
            let sql = "SELECT EXISTS (SELECT 1 FROM piece p \
                       WHERE p.t = (SELECT id FROM thread WHERE thread = ?1) AND p.seq > ?2 \
                       AND json_extract(p.body, '$.entry.kind') = 'handoff' \
                       AND json_extract(p.body, '$.entry.state') = 'running')";
            let mut stmt = conn.prepare_cached(sql).map_err(|err| err.to_string())?;
            let after = after.min(i64::MAX as u64) as i64;
            stmt.query_row(params![thread.as_str(), after], |row| row.get::<_, bool>(0)).map_err(|err| err.to_string())
        })
    }

    /// About how many characters the thread's actions were given and
    /// returned, all told: what its harness's session held beside what the
    /// transcript's lines say ([`crate::handoff::calibration`]). One sum,
    /// read in the store. This reads the disk: call it off the async
    /// threads.
    pub fn detail_chars(&self, thread: &ThreadId) -> Result<u64, String> {
        self.with_reader(|conn| {
            let sql = "SELECT COALESCE(SUM(LENGTH(body)), 0) FROM detail WHERE t = (SELECT id FROM thread WHERE thread = ?1)";
            let mut stmt = conn.prepare_cached(sql).map_err(|err| err.to_string())?;
            stmt.query_row(params![thread.as_str()], |row| row.get::<_, i64>(0)).map(|chars| chars.max(0) as u64).map_err(|err| err.to_string())
        })
    }

    /// A handoff's distilled brief of the thread's older part kept under
    /// `key` (its budget within a bucket of it, the nearest first:
    /// [`crate::handoff::brief_fits`]), and about how many tokens it is:
    /// none for another version (a `thread.edit` since), another cut, a
    /// budget further off or another compiler. This reads the disk: call it
    /// off the async threads.
    pub fn projection(&self, thread: &ThreadId, key: &ProjectionKey) -> Result<Option<(String, u64)>, String> {
        self.with_reader(|conn| {
            let sql = "SELECT brief, brief_tokens FROM handoff_projections \
                       WHERE thread = ?1 AND version = ?2 AND through_seq = ?3 AND budget_bucket BETWEEN ?4 - 1 AND ?4 + 1 AND compiler_version = ?5 \
                       ORDER BY ABS(budget_bucket - ?4) LIMIT 1";
            let mut stmt = conn.prepare_cached(sql).map_err(|err| err.to_string())?;
            stmt.query_row(params![thread.as_str(), key.version, key.through_seq.min(i64::MAX as u64) as i64, key.budget_bucket.min(i64::MAX as u64) as i64, key.compiler_version], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?.max(0) as u64))
            })
            .optional()
            .map_err(|err| err.to_string())
        })
    }

    /// Keeps where a thread's slot was left by a handoff (NH-3, Review 1
    /// P2-5b), or forgets it (`left` None; `slot` None: every slot of the
    /// thread), so a hub started again still weighs a native resume of it.
    pub fn keep_left_slot(&self, thread: &ThreadId, slot: Option<&str>, left: Option<crate::handoff::LeftSlot>) {
        if self.inner.shared.is_forgotten(thread) {
            return;
        }
        let _ = self.inner.tx.send(Write::LeftSlot { thread: thread.clone(), slot: slot.map(str::to_owned), left });
    }

    /// Every slot left by a handoff the store keeps (NH-3), by thread and
    /// slot: read once, as the hub starts.
    pub fn left_slots(&self) -> Result<std::collections::HashMap<ThreadId, std::collections::HashMap<String, crate::handoff::LeftSlot>>, String> {
        self.with_reader(|conn| {
            let mut stmt = conn.prepare_cached("SELECT thread, slot, node, harness, version, through_seq, used_tokens, left_at FROM handoff_left_slots").map_err(|err| err.to_string())?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, i64>(5)?,
                        row.get::<_, Option<i64>>(6)?,
                        row.get::<_, i64>(7)?,
                    ))
                })
                .map_err(|err| err.to_string())?;
            let mut out: std::collections::HashMap<ThreadId, std::collections::HashMap<String, crate::handoff::LeftSlot>> = std::collections::HashMap::new();
            for row in rows {
                let (thread, slot, node, harness, version, through_seq, used_tokens, left_at) = row.map_err(|err| err.to_string())?;
                let (Ok(thread), Ok(node)) = (ThreadId::parse(&thread), node.parse::<pill_proto::NodeId>()) else { continue };
                let left = crate::handoff::LeftSlot {
                    node,
                    harness,
                    version: u32::try_from(version.max(0)).unwrap_or(u32::MAX),
                    through_seq: through_seq.max(0) as u64,
                    used_tokens: used_tokens.map(|used| used.max(0) as u64),
                    left_at,
                };
                out.entry(thread).or_default().insert(slot, left);
            }
            Ok(out)
        })
    }

    /// Keeps a handoff's distilled brief under `key`, beside the thread's
    /// transcript (which it never changes): reused by the next handoff to
    /// the same budget from the same cut of the same version, and dropped
    /// with the thread.
    pub fn keep_projection(&self, thread: &ThreadId, key: ProjectionKey, brief: String, brief_tokens: u64, at: Millis) {
        if self.inner.shared.is_forgotten(thread) {
            return;
        }
        let _ = self.inner.tx.send(Write::Projection { thread: thread.clone(), key, brief, brief_tokens, at });
    }

    /// A thread's newest `limit` messages from a member, lowest first,
    /// whatever version shows them, among its newest `scan_most` pieces:
    /// every other piece (the agent's words, its actions, a contact's or
    /// another thread's message) is passed over in the read itself, so a
    /// long turn's actions never crowd them out, and a long thread is never
    /// read whole (HM-8b `discussion_refresh`). This reads the disk: call
    /// it off the async threads.
    pub fn member_messages(&self, thread: &ThreadId, limit: usize, scan_most: u64) -> Result<Vec<EntryFrame>, String> {
        self.with_reader(|conn| {
            let sql = "SELECT p.seq, p.at, p.block, p.open, p.body, NULL FROM piece p \
                       WHERE p.t = (SELECT id FROM thread WHERE thread = ?1) \
                       AND p.seq > (SELECT COALESCE(MAX(q.seq), 0) FROM piece q WHERE q.t = (SELECT id FROM thread WHERE thread = ?1)) - ?3 \
                       AND json_extract(p.body, '$.entry.kind') = 'message' \
                       AND json_extract(p.body, '$.entry.from.kind') = 'member' \
                       ORDER BY p.seq DESC LIMIT ?2";
            let mut stmt = conn.prepare_cached(sql).map_err(|err| err.to_string())?;
            let scan = i64::try_from(scan_most).unwrap_or(i64::MAX);
            let rows = stmt.query(params![thread.as_str(), limit.min(i64::MAX as usize) as i64, scan]).map_err(|err| err.to_string())?;
            let mut out = pieces_of(thread, rows)?;
            out.reverse();
            Ok(out)
        })
    }

    /// What was said to a thread since `since`, and where each of its turns
    /// ended, lowest first (`[Assistant pulse]`, Assistant Hive Mind S3):
    /// its newest `limit` messages, turn ends and entries a retention
    /// policy redacted, among its newest `scan_most` pieces, its actions
    /// and its agent's words passed over in the read itself. With `words`,
    /// the agent's words too, within the same `limit`. Without what actions
    /// were given and returned. This reads the disk: call it off the async
    /// threads.
    pub fn said_since(&self, thread: &ThreadId, since: Millis, words: bool, limit: usize, scan_most: u64) -> Result<Vec<EntryFrame>, String> {
        self.with_reader(|conn| {
            let sql = "SELECT p.seq, p.at, p.block, p.open, p.body, NULL FROM piece p \
                       WHERE p.t = (SELECT id FROM thread WHERE thread = ?1) \
                       AND p.seq > (SELECT COALESCE(MAX(q.seq), 0) FROM piece q WHERE q.t = (SELECT id FROM thread WHERE thread = ?1)) - ?3 \
                       AND p.at >= ?4 AND json_valid(p.body) \
                       AND (json_extract(p.body, '$.entry.kind') = 'message' \
                         OR json_extract(p.body, '$.turn') IS NOT NULL \
                         OR (json_extract(p.body, '$.entry.kind') = 'text' AND (?5 OR json_extract(p.body, '$.entry.text') = ?6)) \
                         OR (json_extract(p.body, '$.entry.kind') = 'action' AND json_extract(p.body, '$.entry.label') = ?7)) \
                       ORDER BY p.seq DESC LIMIT ?2";
            let mut stmt = conn.prepare_cached(sql).map_err(|err| err.to_string())?;
            let scan = i64::try_from(scan_most).unwrap_or(i64::MAX);
            let limit = limit.min(i64::MAX as usize) as i64;
            let rows = stmt.query(params![thread.as_str(), limit, scan, since, words, REDACTED_RECORD_TEXT, REDACTED_ACTION_LABEL]).map_err(|err| err.to_string())?;
            let mut out = pieces_of(thread, rows)?;
            out.reverse();
            Ok(out)
        })
    }

    /// Whether a retention purge redacted anything the agent of `thread`
    /// said, thought or did, however long ago and in whatever version of
    /// it: the purge lets go of the thread's taint, and its marker is what
    /// is left to tell. A message that quotes one is no marker. The whole
    /// thread is read until one is found, each piece's text looked through
    /// before any of it is parsed: ask it only where the answer matters.
    /// This reads the disk: call it off the async threads.
    pub fn holds_redactions(&self, thread: &ThreadId) -> Result<bool, String> {
        self.with_reader(|conn| {
            let sql = "SELECT EXISTS (SELECT 1 FROM piece p \
                       WHERE p.t = (SELECT id FROM thread WHERE thread = ?1) \
                       AND (instr(p.body, ?2) > 0 OR instr(p.body, ?3) > 0) AND json_valid(p.body) \
                       AND CASE json_extract(p.body, '$.entry.kind') \
                         WHEN 'text' THEN json_extract(p.body, '$.entry.text') = ?2 \
                         WHEN 'thinking' THEN json_extract(p.body, '$.entry.text') = ?2 \
                         WHEN 'action' THEN json_extract(p.body, '$.entry.label') = ?3 \
                         WHEN 'compaction' THEN json_extract(p.body, '$.entry.summary') = ?2 \
                         WHEN 'handoff' THEN 1 \
                         ELSE 0 END)";
            conn.prepare_cached(sql).and_then(|mut stmt| stmt.query_row(params![thread.as_str(), REDACTED_RECORD_TEXT, REDACTED_ACTION_LABEL], |row| row.get(0))).map_err(|err| err.to_string())
        })
    }

    /// A page of `member`'s own messages in a thread, as version `version`
    /// of `versions` shows them, numbered below `before` (from the newest
    /// when none), `limit` at most, oldest first: the composer's history
    /// past the transcript window on screen. Never another member's, a
    /// contact's, another thread's or the hub's, and never one with no
    /// words. Read through the members' messages alone
    /// (`piece_member_msg`), so a long run of the agent's work between them
    /// is never read. This reads the disk: call it off the async threads.
    pub fn member_history(&self, thread: &ThreadId, member: &pill_proto::MemberId, versions: &[pill_proto::ThreadVersion], version: u32, before: Option<u64>, limit: usize) -> Result<MemberHistoryPage, String> {
        let limit = limit.max(1);
        self.with_reader(|conn| {
            let t: Option<i64> = conn
                .prepare_cached("SELECT id FROM thread WHERE thread = ?1")
                .and_then(|mut stmt| stmt.query_row(params![thread.as_str()], |row| row.get(0)).optional())
                .map_err(|err| err.to_string())?;
            let Some(t) = t else { return Ok(MemberHistoryPage::default()) };
            let mut below = before.map_or(i64::MAX, |b| i64::try_from(b).unwrap_or(i64::MAX));
            let mut found: Vec<MemberHistoryEntry> = Vec::new();
            let mut stmt = conn.prepare_cached(MEMBER_HISTORY_SQL).map_err(|err| err.to_string())?;
            'pages: loop {
                let mut rows = stmt.query(params![t, below, MEMBER_HISTORY_BATCH]).map_err(|err| err.to_string())?;
                let mut read = 0;
                while let Some(row) = rows.next().map_err(|err| err.to_string())? {
                    read += 1;
                    let (seq, at, body): (i64, i64, String) = (row.get(0).map_err(|err| err.to_string())?, row.get(1).map_err(|err| err.to_string())?, row.get(2).map_err(|err| err.to_string())?);
                    below = seq;
                    let Ok(seq) = u64::try_from(seq) else { continue };
                    if !pill_proto::ThreadVersion::shows(versions, version, seq) {
                        continue;
                    }
                    // A piece that does not read is passed over: one never
                    // keeps the rest of the history from the member.
                    let Ok(body) = serde_json::from_str::<Body>(&body) else { continue };
                    let Some(EntryBody::Message { from: MessageFrom::Member { member: by }, text, via, attached, .. }) = body.entry else { continue };
                    if &by != member || text.trim().is_empty() {
                        continue;
                    }
                    found.push(MemberHistoryEntry { seq, at, text, via, attached });
                    if found.len() > limit {
                        break 'pages;
                    }
                }
                if read < MEMBER_HISTORY_BATCH {
                    break;
                }
            }
            let has_more = found.len() > limit;
            found.truncate(limit);
            found.reverse();
            let next_before = if has_more { found.first().map(|m| m.seq) } else { None };
            let first_message_seq = if before.is_none() { first_message(conn, t, versions, version)? } else { None };
            Ok(MemberHistoryPage { messages: found, has_more, next_before, first_message_seq })
        })
    }

    /// What a thread's agent said last, whole, in its newest turn and after
    /// anything a member wrote there, as version `version` of `versions`
    /// shows it: how a discussion settled. With it, when it began being
    /// said, when it was last said on, and how that turn ended. None while a
    /// member's message is the last word, where the newest turn said nothing
    /// (an earlier one's words are not its), or where its newest `scan_most`
    /// pieces hold none of these. Words taken back are passed over, as are
    /// actions, thinking, notes and anyone else's messages. This reads the
    /// disk: call it off the async threads.
    pub fn last_reply(&self, thread: &ThreadId, versions: &[pill_proto::ThreadVersion], version: u32, scan_most: u64) -> Result<Option<LastReply>, String> {
        let shown = |seq: i64| u64::try_from(seq).is_ok_and(|seq| pill_proto::ThreadVersion::shows(versions, version, seq));
        self.with_reader(|conn| {
            let sql = "SELECT p.t, p.seq, p.at, p.block, p.body FROM piece p \
                       WHERE p.t = (SELECT id FROM thread WHERE thread = ?1) \
                       AND p.seq > (SELECT COALESCE(MAX(q.seq), 0) FROM piece q WHERE q.t = (SELECT id FROM thread WHERE thread = ?1)) - ?2 \
                       AND json_valid(p.body) \
                       AND (json_extract(p.body, '$.entry.kind') = 'text' OR json_extract(p.body, '$.retract') = 1 \
                         OR json_extract(p.body, '$.turn.mark') IN ('started', 'ended') \
                         OR (json_extract(p.body, '$.entry.kind') = 'message' AND json_extract(p.body, '$.entry.from.kind') = 'member')) \
                       ORDER BY p.seq DESC";
            let mut stmt = conn.prepare_cached(sql).map_err(|err| err.to_string())?;
            let scan = i64::try_from(scan_most).unwrap_or(i64::MAX);
            let mut rows = stmt.query(params![thread.as_str(), scan]).map_err(|err| err.to_string())?;
            let mut taken_back: HashSet<i64> = HashSet::new();
            let mut ended: Option<TurnOutcome> = None;
            while let Some(row) = rows.next().map_err(|err| err.to_string())? {
                let get = |row: &rusqlite::Row<'_>| -> rusqlite::Result<(i64, i64, Millis, i64, String)> { Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)) };
                let (t, seq, at, block, body) = get(row).map_err(|err| err.to_string())?;
                if !shown(seq) {
                    continue;
                }
                let Ok(body) = serde_json::from_str::<Body>(&body) else { continue };
                if body.retract {
                    taken_back.insert(block);
                    continue;
                }
                match body.turn {
                    // The newest turn began here and said nothing since.
                    Some(TurnMark::Started { .. }) => return Ok(None),
                    // Its first end: a turn cut short may be ended again late.
                    Some(TurnMark::Ended { outcome, .. }) => {
                        ended = Some(outcome);
                        continue;
                    }
                    None => {}
                }
                let text = match body.entry {
                    Some(EntryBody::Message { .. }) => return Ok(None),
                    Some(EntryBody::Text { text }) if !text.trim().is_empty() && !taken_back.contains(&block) => text,
                    _ => continue,
                };
                if block == 0 {
                    return Ok(Some(LastReply { text, from: at, at, ended }));
                }
                // Its block whole, up to this piece, in the order it was
                // said: only what this version shows of it.
                let mut whole = LastReply { text: String::new(), from: at, at, ended };
                let mut pieces = conn.prepare_cached(BLOCK_TEXT_SQL).map_err(|err| err.to_string())?;
                let mut pieces = pieces.query(params![t, block, seq.saturating_add(1)]).map_err(|err| err.to_string())?;
                while let Some(piece) = pieces.next().map_err(|err| err.to_string())? {
                    let get = |row: &rusqlite::Row<'_>| -> rusqlite::Result<(String, Millis, i64)> { Ok((row.get(0)?, row.get(1)?, row.get(2)?)) };
                    let (body, said, seq) = get(piece).map_err(|err| err.to_string())?;
                    if !shown(seq) {
                        continue;
                    }
                    if let Ok(Body { entry: Some(EntryBody::Text { text }), turn: None, retract: false }) = serde_json::from_str::<Body>(&body) {
                        whole.from = whole.from.min(said);
                        whole.text.push_str(&text);
                    }
                }
                return Ok(Some(whole));
            }
            Ok(None)
        })
    }

    /// When the turn whose end mark is piece `seq` of a thread ended, as its
    /// node's clock said it: that very piece, and only when it is an
    /// `ended` mark, never an earlier turn's end. Told against the hub's
    /// time of that end, how far the node's clock runs ahead of the hub's
    /// (HM-8b `discussion_refresh`). None while it is not on disk. This
    /// reads the disk: call it off the async threads.
    pub fn turn_end_at(&self, thread: &ThreadId, seq: u64) -> Result<Option<Millis>, String> {
        let Ok(seq) = i64::try_from(seq) else { return Ok(None) };
        self.with_reader(|conn| {
            let sql = "SELECT p.at FROM piece p \
                       WHERE p.t = (SELECT id FROM thread WHERE thread = ?1) AND p.seq = ?2 \
                       AND json_extract(p.body, '$.turn.mark') = 'ended'";
            conn.prepare_cached(sql)
                .and_then(|mut stmt| stmt.query_row(params![thread.as_str(), seq], |row| row.get::<_, Millis>(0)).optional())
                .map_err(|err| err.to_string())
        })
    }

    /// A row as a reader is to see it. A thread's last line, its time and
    /// number and the node that holds it are kept with the thread's pieces,
    /// not in the record, and are put on its row here.
    pub fn current(&self, row: pill_proto::AnyRow) -> pill_proto::AnyRow {
        match row {
            pill_proto::AnyRow::Thread(thread) => pill_proto::AnyRow::Thread(self.current_thread(thread).0),
            other => other,
        }
    }

    /// [`Self::current`] of a thread's row, and when the last line on it was
    /// said, for Memory's cutoff (`reads::last_line_told`): both of the one
    /// view, so a line is never weighed by the time of a newer one.
    pub fn current_thread(&self, thread: pill_proto::Thread) -> (pill_proto::Thread, Option<Millis>) {
        ThreadView::laid_over(self.view(&thread.id), thread)
    }

    /// What was said in any thread that matches `query` (an FTS5 match
    /// expression, see [`said::match_all`] and [`said::match_any`]): the
    /// `best` most relevant (BM25) and the `newest` most recent, each once,
    /// newest first. A message is one hit; a block of streamed text is one
    /// hit however many pieces it came in. Nothing here says who may read
    /// which thread: the caller holds the hits to that. This reads the
    /// disk: call it off the async threads.
    pub fn search(&self, query: &str, best: usize, newest: usize) -> Result<Vec<said::SaidHit>, String> {
        self.search_in(query, best, newest, &pill_proto::reads::TimeRange::ALWAYS)
    }

    /// [`Self::search`], held to the stretches said in `range`: from their
    /// first piece to their last.
    pub fn search_in(&self, query: &str, best: usize, newest: usize, range: &pill_proto::reads::TimeRange) -> Result<Vec<said::SaidHit>, String> {
        self.with_reader(|conn| said::search(conn, query, best, newest, range).map_err(|err| err.to_string()))
    }

    /// `threads.search`'s page: what was said matching `query` (an FTS5
    /// match expression, [`said::match_all`]) in `threads` alone, each
    /// from its floor on (what was first said before it is not found; none,
    /// from the start), newest first (`at`, then the hit's id), after
    /// `cursor` (the `at` and id of the last hit given), at most `limit`;
    /// and whether there is more. Only the threads named are read, however
    /// many matches others hold, and the floors are held in the query, so a
    /// page is never short of what it could hold. This reads the disk: call
    /// it off the async threads.
    pub fn search_threads(&self, query: &str, threads: &[(ThreadId, Option<Millis>)], cursor: Option<(Millis, i64)>, limit: usize) -> Result<(Vec<said::ThreadHit>, bool), String> {
        if threads.is_empty() || limit == 0 {
            return Ok((Vec::new(), false));
        }
        self.with_reader(|conn| said::search_threads(conn, query, threads, cursor, limit).map_err(|err| err.to_string()))
    }

    /// `thread.find`'s page ([`said::find`]): every entry of the threads
    /// asked for holding `query.needle` as an exact substring (case and
    /// accents aside, secrets redacted first), each thread read through its
    /// own token in the index. Nothing here says who may read which thread:
    /// the caller names only those. This reads the disk: call it off the
    /// async threads.
    pub fn find(&self, query: &said::FindQuery) -> Result<said::FindPage, String> {
        if query.scopes.is_empty() || query.limit == 0 {
            return Ok(said::FindPage { total_exact: true, ..said::FindPage::default() });
        }
        // One snapshot: the page and its totals read the same index.
        self.with_reader(|conn| {
            conn.execute_batch("BEGIN").map_err(|err| err.to_string())?;
            let found = said::find(conn, query).map_err(|err| err.to_string());
            let _ = conn.execute_batch(if found.is_ok() { "COMMIT" } else { "ROLLBACK" });
            found
        })
    }

    /// The asks and pages shown inline in each of `threads` (by their ids),
    /// in order: their titles are the record's, matched by the caller and
    /// handed to [`Self::find`] ([`said::FindScope::titled`]).
    pub fn shown_inline(&self, threads: &[ThreadId]) -> Result<Vec<Vec<String>>, String> {
        self.with_reader(|conn| {
            let mut out = Vec::with_capacity(threads.len());
            for thread in threads {
                let mut stmt = conn
                    .prepare_cached("SELECT key FROM said2 WHERE t = (SELECT id FROM thread WHERE thread = ?1) AND kind IN ('ask', 'page')")
                    .map_err(|err| err.to_string())?;
                let keys: Vec<String> = stmt.query_map([thread.as_str()], |row| row.get::<_, String>(0)).map_err(|err| err.to_string())?.collect::<rusqlite::Result<_>>().map_err(|err| err.to_string())?;
                out.push(keys.into_iter().filter_map(|key| key.strip_prefix('e').map(str::to_owned)).collect());
            }
            Ok(out)
        })
    }

    /// A reader for the record, so that a rule's words can be checked
    /// against what a member said.
    pub fn said(&self) -> Result<SaidReader, String> {
        Ok(SaidReader { conn: open_for_reading(&self.inner.path)? })
    }
}

/// A piece of a fork's source as the copy keeps it, before it is numbered.
struct ForkPiece {
    at: Millis,
    block: u64,
    open: bool,
    body: Body,
    beside: Option<String>,
}

/// What a fork keeps of an entry its source wrote: work still under way
/// there is settled as stopped (the fork never hears how it ended, and
/// would show it running for ever), and the source's own helper threads
/// are left out (they are the source's, never the fork's). None: left out.
fn fork_settled(entry: EntryBody) -> Option<EntryBody> {
    use pill_proto::transcript::{ActionState, ConsultState, PeerAskState, SubagentRun};
    fn stopped(run: &mut SubagentRun) {
        if run.state == Some(ActionState::Running) {
            run.state = Some(ActionState::Failed);
        }
        run.children.iter_mut().for_each(stopped);
    }
    // Only what is still under way changes, and only its state (and a
    // consult's reason it stopped): every other field is kept as written.
    let mut entry = entry;
    match &mut entry {
        EntryBody::Helper { .. } => return None,
        EntryBody::Action { state, subagent, .. } => {
            if let Some(run) = subagent.as_mut() {
                stopped(run);
            }
            if *state == ActionState::Running {
                *state = ActionState::Failed;
            }
        }
        EntryBody::Consult { state, error, .. } if matches!(state, ConsultState::Running) => {
            *state = ConsultState::Failed;
            if error.is_none() {
                *error = Some("Stopped when the thread was forked".to_owned());
            }
        }
        EntryBody::PeerAsk { state, .. } if matches!(state, PeerAskState::Waiting | PeerAskState::Sent) => *state = PeerAskState::Ended,
        EntryBody::Compaction { state, .. } | EntryBody::Handoff { state, .. } if matches!(state, Progress::Running) => *state = Progress::Failed,
        _ => {}
    }
    Some(entry)
}

/// The end of the turn running at piece `upto` of thread `t`, as the
/// version forked from shows it: the first end after `upto`, unless
/// another turn starts first. None when the source has none yet.
fn fork_turn_end_after(conn: &Connection, t: i64, upto: u64, order: &ForkOrder) -> rusqlite::Result<Option<(Millis, Body)>> {
    let mut stmt = conn.prepare_cached("SELECT seq, at, body FROM piece WHERE t = ?1 AND seq > ?2 ORDER BY seq LIMIT 10000")?;
    let mut rows = stmt.query(params![t, upto as i64])?;
    while let Some(row) = rows.next()? {
        let seq = row.get::<_, i64>(0)?.max(0) as u64;
        if !pill_proto::ThreadVersion::shows(&order.versions, order.version, seq) {
            continue;
        }
        let Ok(body) = serde_json::from_str::<Body>(&row.get::<_, String>(2)?) else { continue };
        match &body.turn {
            Some(TurnMark::Ended { .. }) => return Ok(Some((row.get(1)?, Body { entry: None, turn: body.turn.clone(), retract: false }))),
            Some(TurnMark::Started { .. }) => return Ok(None),
            None => {}
        }
    }
    Ok(None)
}

/// Which pieces of a fork's copy leave its `last_at` as it was: a turn that
/// did nothing but compact, its marks included, as the hub's own of an idle
/// thread does (`runner::idle_compaction`), and a compaction outside any
/// turn (its figures reported late). The source's `sent` names only the
/// last turn handed, so a copy goes by what each turn holds. One the hub
/// ran ahead of a turn of the record's reads the same, and that turn, after
/// it, says when the thread last did anything.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ForkIdle {
    #[default]
    NoTurn,
    /// A turn that has held nothing so far.
    Bare,
    /// One that has only compacted.
    Compacted,
    /// One that said or did something.
    Worked,
}

impl ForkIdle {
    /// Told each piece in order.
    fn holds(&mut self, body: &Body) -> bool {
        let was = *self;
        *self = match (&body.turn, &body.entry) {
            (Some(TurnMark::Started { .. }), _) => ForkIdle::Bare,
            (Some(TurnMark::Ended { .. }), _) => ForkIdle::NoTurn,
            (None, Some(EntryBody::Compaction { .. })) if was == ForkIdle::Bare => ForkIdle::Compacted,
            (None, None | Some(EntryBody::Compaction { .. })) => was,
            (None, Some(_)) if was == ForkIdle::NoTurn => was,
            (None, Some(_)) => ForkIdle::Worked,
        };
        match body.turn {
            Some(TurnMark::Started { .. }) => true,
            Some(TurnMark::Ended { .. }) => was == ForkIdle::Compacted,
            None => matches!(*self, ForkIdle::Bare | ForkIdle::Compacted) || (was == ForkIdle::NoTurn && matches!(body.entry, Some(EntryBody::Compaction { .. }))),
        }
    }
}

/// Reads and lays out a fork's copy, on a reader, so the writer only ever
/// writes it ([`Transcripts::fork_copy`]): the pieces `order.source` shows
/// in `order.version` up to `order.upto` (or its last), less words taken
/// back, open questions and the source's helpers, with work under way
/// settled ([`fork_settled`]), a block the copy ends inside closed, every
/// turn kept whole (one cut short or that said nothing yet left out, one
/// with no end closed by its own end or as stopped, an end whose start is
/// not shown left out), and all of it numbered from 1, blocks with it.
fn fork_prepare(conn: &Connection, order: &ForkOrder, limits: &ForkLimits) -> Result<ForkPrepared, String> {
    let sql_err = |err: rusqlite::Error| err.to_string();
    let held: i64 = conn
        .prepare_cached("SELECT count(*) FROM piece WHERE t = (SELECT id FROM thread WHERE thread = ?1)")
        .and_then(|mut stmt| stmt.query_row([order.dest.as_str()], |row| row.get(0)))
        .map_err(sql_err)?;
    let source: Option<i64> = conn
        .prepare_cached("SELECT id FROM thread WHERE thread = ?1")
        .and_then(|mut stmt| stmt.query_row([order.source.as_str()], |row| row.get(0)).optional())
        .map_err(sql_err)?;
    let last: i64 = match source {
        Some(t) => conn.prepare_cached("SELECT coalesce(max(seq), 0) FROM piece WHERE t = ?1").and_then(|mut stmt| stmt.query_row([t], |row| row.get(0))).map_err(sql_err)?,
        None => 0,
    };
    let last = last.max(0) as u64;
    let upto = match order.upto {
        Some(upto) if upto > last => return Err(format!("piece {upto} is past the end of the thread, at {last}")),
        Some(upto) => upto,
        None => last,
    };
    if held > 0 {
        return Ok(ForkPrepared { held: held as u64, upto, rows: Vec::new(), finish: ForkFinish::default() });
    }
    let mut kept: Vec<ForkPiece> = Vec::new();
    let mut bytes = 0usize;
    // When the last piece the copy reaches was said, whether or not the
    // copy keeps it: what the source called after it is none of the copy's.
    let mut reached_at: Option<Millis> = None;
    if let (Some(t), true) = (source, upto > 0) {
        let mut stmt = conn
            .prepare_cached(
                "SELECT p.seq, p.at, p.block, p.open, p.body, d.body FROM piece p LEFT JOIN detail d ON d.t = p.t AND d.seq = p.seq \
                 WHERE p.t = ?1 AND p.seq <= ?2 ORDER BY p.seq",
            )
            .map_err(sql_err)?;
        let mut rows = stmt.query(params![t, upto as i64]).map_err(sql_err)?;
        while let Some(row) = rows.next().map_err(sql_err)? {
            let seq = row.get::<_, i64>(0).map_err(sql_err)?.max(0) as u64;
            let at: Millis = row.get(1).map_err(sql_err)?;
            reached_at = Some(reached_at.map_or(at, |reached| reached.max(at)));
            if !pill_proto::ThreadVersion::shows(&order.versions, order.version, seq) {
                continue;
            }
            let body_text: String = row.get(4).map_err(sql_err)?;
            let Ok(mut body) = serde_json::from_str::<Body>(&body_text) else { continue };
            if body.retract {
                continue;
            }
            let beside: Option<String> = row.get(5).map_err(sql_err)?;
            let ask_open = beside
                .as_deref()
                .and_then(|text| serde_json::from_str::<Beside>(text).ok())
                .and_then(|beside| beside.ask)
                .is_some_and(|ask| ask.state == AskState::Open);
            if ask_open {
                continue;
            }
            if let Some(entry) = body.entry.take() {
                match fork_settled(entry) {
                    Some(entry) => body.entry = Some(entry),
                    None => continue,
                }
            }
            bytes += body_text.len() + beside.as_ref().map_or(0, String::len);
            if kept.len() >= limits.pieces || bytes > limits.bytes {
                return Err(FORK_TOO_LONG.to_owned());
            }
            kept.push(ForkPiece { at: row.get(1).map_err(sql_err)?, block: row.get::<_, i64>(2).map_err(sql_err)?.max(0) as u64, open: row.get::<_, i64>(3).map_err(sql_err)? != 0, body, beside });
        }
    }
    // A block still being written ends where the copy does.
    let mut seen_blocks: HashSet<u64> = HashSet::new();
    for piece in kept.iter_mut().rev() {
        if piece.block == 0 || !seen_blocks.insert(piece.block) {
            continue;
        }
        piece.open = false;
    }
    // Each turn the copy keeps is whole: one a version cut short (its start
    // kept, the rest of it after the edited message) or that had said
    // nothing yet is left out; one that said something and has no end in
    // the copy is closed as stopped before the next begins; an end whose
    // start the version does not show goes too.
    let stopped = |at: Millis| ForkPiece {
        at,
        block: 0,
        open: false,
        body: Body { entry: None, turn: Some(TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: None, how: None, grant: None, prompt_persisted: false }), retract: false },
        beside: None,
    };
    let mut whole: Vec<ForkPiece> = Vec::with_capacity(kept.len() + 1);
    let mut open_turn: Option<(usize, bool)> = None;
    for piece in kept {
        match &piece.body.turn {
            Some(TurnMark::Started { .. }) => {
                match open_turn.take() {
                    Some((at, false)) => {
                        whole.remove(at);
                    }
                    Some((_, true)) => {
                        let at = whole.last().map(|p| p.at).unwrap_or(piece.at);
                        whole.push(stopped(at));
                    }
                    None => {}
                }
                open_turn = Some((whole.len(), false));
            }
            Some(TurnMark::Ended { .. }) if open_turn.take().is_none() => continue,
            Some(TurnMark::Ended { .. }) => {}
            None => {
                if let Some((_, said)) = open_turn.as_mut() {
                    *said |= !matches!(piece.body.entry, None | Some(EntryBody::Message { .. }));
                }
            }
        }
        whole.push(piece);
    }
    let mut kept = whole;
    if let Some((start, said)) = open_turn {
        if !said {
            kept.remove(start);
        } else {
            let end = match source {
                Some(t) => fork_turn_end_after(conn, t, upto, order).map_err(sql_err)?,
                None => None,
            };
            let at = kept.last().map(|p| p.at).unwrap_or(0);
            kept.push(match end {
                Some((end_at, body)) => ForkPiece { at: end_at, block: 0, open: false, body, beside: None },
                None => stopped(at),
            });
        }
    }
    let mut blocks: HashMap<u64, u64> = HashMap::new();
    // A copy of the whole source carries all of its taint (one stamped a
    // little after its last piece among it); one cut short, what the
    // source called by the last piece it reaches.
    let taint = ForkTaint { source: order.source.clone(), upto: if upto < last { Some(reached_at.unwrap_or(0)) } else { None }, swept: HashMap::new() };
    let mut finish = ForkFinish { pieces: kept.len() as u64, taint: Some(taint), ..ForkFinish::default() };
    let mut rows = Vec::with_capacity(kept.len());
    let mut idle = ForkIdle::default();
    for (n, piece) in kept.into_iter().enumerate() {
        let seq = n as u64 + 1;
        let block = match piece.block {
            0 => 0,
            b => *blocks.entry(b).or_insert(seq),
        };
        let body = serde_json::to_string(&BodyRef { entry: &piece.body.entry, turn: &piece.body.turn, retract: &false }).map_err(|err| err.to_string())?;
        match &piece.body.turn {
            Some(TurnMark::Started { .. }) => finish.started_seq = seq,
            Some(TurnMark::Ended { outcome, error, .. }) => {
                finish.ended_seq = seq;
                finish.outcome = Some(*outcome);
                finish.error = error.clone();
            }
            None => {}
        }
        if !idle.holds(&piece.body) || finish.last_at.is_none() {
            finish.last_at = Some(piece.at);
        }
        rows.push(ForkRow { seq, at: piece.at, block, open: piece.open, body, entry: piece.body.entry, beside: piece.beside });
    }
    Ok(ForkPrepared { held: 0, upto, rows, finish })
}

fn read_pieces(conn: &Connection, thread: &ThreadId, after: u64, limit: usize, detail: bool) -> Result<Vec<EntryFrame>, String> {
    let sql = if detail {
        "SELECT p.seq, p.at, p.block, p.open, p.body, d.body FROM piece p \
         LEFT JOIN detail d ON d.t = p.t AND d.seq = p.seq \
         WHERE p.t = (SELECT id FROM thread WHERE thread = ?1) AND p.seq > ?2 ORDER BY p.seq LIMIT ?3"
    } else {
        "SELECT p.seq, p.at, p.block, p.open, p.body, NULL FROM piece p \
         WHERE p.t = (SELECT id FROM thread WHERE thread = ?1) AND p.seq > ?2 ORDER BY p.seq LIMIT ?3"
    };
    let mut stmt = conn.prepare_cached(sql).map_err(|err| err.to_string())?;
    let rows = stmt.query(params![thread.as_str(), after as i64, limit as i64]).map_err(|err| err.to_string())?;
    pieces_of(thread, rows)
}

/// How many detail rows of one action's block, newest first, are read for
/// its detail: only its own pieces are read (by `piece_thread_block`), so
/// the calls beside it and the asks between them never push its first piece
/// out of reach. A subagent's progress writes one only when it carries steps
/// of its trace, and the node keeps about 500 steps under one call (plus how
/// each run ended), carried a few to a piece: a read that stops on this
/// limit says its trace stops short.
const ACTION_LOOKBACK: i64 = 4096;

/// The most steps of a subagent's trace an action's detail gives: the oldest
/// kept, and how it ended kept in place of the newest past it. A trace cut
/// so says it stops short.
const TRACE_ITEMS: usize = 1000;

/// What is kept beside a piece, read for an action's detail alone: an ask's
/// detail beside it, of whatever shape, is not read.
#[derive(Default, Deserialize)]
struct DetailOnly {
    #[serde(default)]
    detail: Option<ActionDetail>,
}

fn read_action_detail(conn: &Connection, thread: &ThreadId, seq: u64) -> Result<Option<ActionDetail>, String> {
    let at = seq.min(i64::MAX as u64) as i64;
    // The piece asked for: an action's, and its block.
    let piece: Option<(i64, String)> = conn
        .prepare_cached("SELECT p.block, p.body FROM piece p WHERE p.t = (SELECT id FROM thread WHERE thread = ?1) AND p.seq = ?2")
        .and_then(|mut stmt| stmt.query_row(params![thread.as_str(), at], |row| Ok((row.get(0)?, row.get(1)?))).optional())
        .map_err(|err| err.to_string())?;
    let Some((block, body)) = piece else {
        return Ok(None);
    };
    let is_action = serde_json::from_str::<Body>(&body).is_ok_and(|body| matches!(body.entry, Some(EntryBody::Action { .. })));
    if !is_action {
        return Ok(None);
    }
    // The block's own pieces alone, by the (t, block, seq) index.
    let sql = "SELECT d.seq, p.block, d.body FROM piece p JOIN detail d ON d.t = p.t AND d.seq = p.seq \
               WHERE p.t = (SELECT id FROM thread WHERE thread = ?1) AND p.block = ?2 AND p.seq <= ?3 ORDER BY p.seq DESC LIMIT ?4";
    let mut stmt = conn.prepare_cached(sql).map_err(|err| err.to_string())?;
    let mut rows = stmt.query(params![thread.as_str(), block, at, ACTION_LOOKBACK]).map_err(|err| err.to_string())?;
    // Newest first: what the newest piece says stands; what it lacks is
    // read from the pieces of its block before it, to the one that says
    // what it was given. A subagent's trace comes a part on each piece: all
    // of the block's parts are read, past the one that says what it was
    // given (a call said again says it again), and put together oldest
    // first.
    let mut whole: Option<ActionDetail> = None;
    let mut parts: Vec<Vec<SubagentTraceItem>> = Vec::new();
    let mut truncated = false;
    let mut read: i64 = 0;
    while let Some(row) = rows.next().map_err(|err| err.to_string())? {
        read += 1;
        let Ok(of) = row.get::<_, i64>(1) else { continue };
        if of != block {
            continue;
        }
        let Some(mut detail) = row.get::<_, String>(2).ok().and_then(|text| serde_json::from_str::<DetailOnly>(&text).ok()).and_then(|kept| kept.detail) else {
            continue;
        };
        truncated |= detail.subagent_trace_truncated;
        if !detail.subagent_trace.is_empty() {
            parts.push(std::mem::take(&mut detail.subagent_trace));
        }
        match &mut whole {
            None => whole = Some(detail),
            Some(whole) => {
                if whole.input.is_none() {
                    whole.input = detail.input;
                }
                if whole.tool.is_empty() {
                    whole.tool = detail.tool;
                }
                if whole.output.is_none() {
                    whole.output = detail.output;
                }
                if whole.exit_code.is_none() {
                    whole.exit_code = detail.exit_code;
                }
            }
        }
        // What it was given is its first piece's, unless a subagent's trace
        // is being read: a spawn said again says it again, with steps of its
        // trace before it.
        if parts.is_empty() && whole.as_ref().is_some_and(|whole| whole.input.is_some()) {
            break;
        }
    }
    if let Some(whole) = whole.as_mut() {
        // Stopped on the limit with steps read: earlier ones may be past it.
        let stopped = read >= ACTION_LOOKBACK && !parts.is_empty();
        let (trace, cut) = trace_whole(parts);
        whole.subagent_trace = trace;
        whole.subagent_trace_truncated = truncated || cut || stopped;
    }
    Ok(whole)
}

/// A subagent's trace put together from the parts its call's pieces
/// carried, newest part first: oldest first; the words of one subagent that
/// streamed across two parts made one step again; a call or a return said
/// again with more (the same call's id, of the same subagent) put in place
/// of the one before it; a kind this hub does not know left out; and no more
/// than [`TRACE_ITEMS`] steps, how a run ended kept in place of the newest
/// step past them that is not an end (`true` when cut).
fn trace_whole(mut parts: Vec<Vec<SubagentTraceItem>>) -> (Vec<SubagentTraceItem>, bool) {
    parts.reverse();
    let mut out: Vec<SubagentTraceItem> = Vec::new();
    let mut cut = false;
    for part in parts {
        let mut here: Vec<Option<String>> = Vec::new();
        for item in part {
            if item.kind == SubagentTraceKind::Other {
                continue;
            }
            if matches!(item.kind, SubagentTraceKind::ToolCall | SubagentTraceKind::ToolResult) && item.call_id.is_some() {
                let before = out.iter_mut().find(|was| was.kind == item.kind && was.call_id == item.call_id && was.subagent_id == item.subagent_id);
                if let Some(was) = before {
                    let at = was.at;
                    *was = SubagentTraceItem { at, ..item };
                    continue;
                }
            }
            // Only a part's first step of each subagent can go on from the
            // part before: within a part the node made each one step.
            let first = !here.contains(&item.subagent_id);
            if first {
                here.push(item.subagent_id.clone());
            }
            let streams = matches!(item.kind, SubagentTraceKind::Thinking | SubagentTraceKind::Reply);
            if first && streams {
                let last = out.iter_mut().rev().find(|was| was.subagent_id == item.subagent_id).filter(|last| last.kind == item.kind);
                if let Some(last) = last {
                    let more = item.text.unwrap_or_default();
                    last.text.get_or_insert_with(String::new).push_str(&more);
                    continue;
                }
            }
            if out.len() >= TRACE_ITEMS {
                cut = true;
                if item.kind == SubagentTraceKind::Done {
                    if let Some(at) = out.iter().rposition(|was| was.kind != SubagentTraceKind::Done) {
                        out.remove(at);
                        out.push(item);
                    }
                }
                continue;
            }
            out.push(item);
        }
    }
    (out, cut)
}

/// The `limit` pieces of a thread with the highest numbers below `before`,
/// lowest first.
fn read_last_pieces(conn: &Connection, thread: &ThreadId, before: u64, limit: usize) -> Result<Vec<EntryFrame>, String> {
    let sql = "SELECT p.seq, p.at, p.block, p.open, p.body, NULL FROM piece p \
               WHERE p.t = (SELECT id FROM thread WHERE thread = ?1) AND p.seq < ?2 ORDER BY p.seq DESC LIMIT ?3";
    let mut stmt = conn.prepare_cached(sql).map_err(|err| err.to_string())?;
    let below = before.min(i64::MAX as u64) as i64;
    let rows = stmt.query(params![thread.as_str(), below, limit.min(i64::MAX as usize) as i64]).map_err(|err| err.to_string())?;
    let mut out = pieces_of(thread, rows)?;
    out.reverse();
    Ok(out)
}

/// The pieces version `n` of `versions` shows, as ranges `(first, last)`
/// in order: each version's own, from the newest up through those it
/// branched from, each held below the cut the one under it made (as
/// [`pill_proto::ThreadVersion::shows`] walks them). A thread with no
/// versions shows them all; a version whose own turn has not started
/// shows only its parents' part.
fn visible_ranges(versions: &[pill_proto::ThreadVersion], n: u32) -> Vec<(u64, u64)> {
    if versions.is_empty() {
        return vec![(0, u64::MAX)];
    }
    let mut out = Vec::new();
    let mut below = u64::MAX;
    let mut at = n;
    for _ in 0..=versions.len() {
        let Some(v) = versions.iter().find(|v| v.n == at) else { break };
        if let (Some(from), true) = (v.from, below > 0) {
            let last = v.until.unwrap_or(u64::MAX).min(below - 1);
            if from <= last {
                out.push((from, last));
            }
        }
        if v.parent == 0 {
            break;
        }
        below = below.min(v.edited.unwrap_or(0));
        at = v.parent;
    }
    out.sort_unstable();
    out
}

/// The first message from anyone in thread `t` (its store id) that version
/// `version` of `versions` shows: read only in the ranges it shows, first
/// first, so a part it hides (an edited start) is never read.
fn first_message(conn: &Connection, t: i64, versions: &[pill_proto::ThreadVersion], version: u32) -> Result<Option<u64>, String> {
    let mut stmt = conn.prepare_cached(FIRST_MESSAGE_SQL).map_err(|err| err.to_string())?;
    let at = |seq: u64| i64::try_from(seq).unwrap_or(i64::MAX);
    for (first, last) in visible_ranges(versions, version) {
        let found: Option<i64> = stmt.query_row(params![t, at(first), at(last)], |row| row.get(0)).optional().map_err(|err| err.to_string())?;
        if let Some(seq) = found.and_then(|seq| u64::try_from(seq).ok()) {
            return Ok(Some(seq));
        }
    }
    Ok(None)
}

fn pieces_of(thread: &ThreadId, mut rows: rusqlite::Rows<'_>) -> Result<Vec<EntryFrame>, String> {
    let mut out = Vec::new();
    while let Some(row) = rows.next().map_err(|err| err.to_string())? {
        let get = |row: &rusqlite::Row<'_>| -> rusqlite::Result<(i64, i64, i64, i64, String, Option<String>)> {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?))
        };
        let (seq, at, block, open, body, kept_detail) = get(row).map_err(|err| err.to_string())?;
        let body: Body = serde_json::from_str(&body).map_err(|err| format!("{thread} piece {seq}: {err}"))?;
        let beside: Beside = match kept_detail {
            Some(text) => serde_json::from_str(&text).map_err(|err| format!("{thread} piece {seq}: {err}"))?,
            None => Beside::default(),
        };
        out.push(EntryFrame {
            thread: thread.clone(),
            seq: seq as u64,
            at,
            block: block as u64,
            open: open != 0,
            entry: body.entry,
            detail: beside.detail,
            turn: body.turn,
            ask: beside.ask,
            retract: body.retract,
        });
    }
    Ok(out)
}

/// Reads one message for the record. It has a connection of its own, so the
/// record's writer never waits on the transcript's.
pub struct SaidReader {
    conn: Connection,
}

impl pill_record::Transcripts for SaidReader {
    fn message(&self, thread: &ThreadId, seq: u64) -> Option<Said> {
        let (body, at): (String, i64) = self
            .conn
            .prepare_cached("SELECT body, at FROM piece WHERE t = (SELECT id FROM thread WHERE thread = ?) AND seq = ?")
            .ok()?
            .query_row(params![thread.as_str(), seq as i64], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()
            .ok()??;
        let body: Body = serde_json::from_str(&body).ok()?;
        match body.entry {
            Some(EntryBody::Message { from: MessageFrom::Member { member }, text, .. }) => Some(Said { member, text, at: Some(at) }),
            _ => None,
        }
    }

    fn restore_point(&self, thread: &ThreadId, point: &str) -> bool {
        let Ok(mut stmt) = self.conn.prepare_cached(
            "SELECT body FROM piece WHERE t = (SELECT id FROM thread WHERE thread = ?) AND instr(body, ?) > 0",
        ) else {
            return false;
        };
        let bodies: Vec<String> = match stmt.query_map(params![thread.as_str(), point], |row| row.get::<_, String>(0)) {
            Ok(rows) => rows.flatten().collect(),
            Err(_) => return false,
        };
        bodies.iter().any(|body| {
            matches!(
                serde_json::from_str::<Body>(body).map(|b| b.entry),
                Ok(Some(EntryBody::Changes { restore_point, .. })) if restore_point == point
            )
        })
    }
}

// ------------------------------------------------------------------ writing

struct Writer {
    conn: Connection,
    rx: mpsc::UnboundedReceiver<Write>,
    shared: Arc<Shared>,
    ids: HashMap<ThreadId, i64>,
    tails: HashMap<ThreadId, Tail>,
    outbox: Outbox,
    marks: mpsc::UnboundedSender<Msg>,
    every: Duration,
    most: usize,
    /// The threads whose pieces Memory's index has not read to their end,
    /// each with the last piece it has read: caught up a step at a time
    /// while nothing waits to be written, never indexed piece by piece as
    /// they are written meanwhile (the step that reaches the end reads
    /// those too).
    behind: said::Behind,
    /// Waiting for `behind` to empty ([`Write::Settle`]).
    settles: Vec<oneshot::Sender<()>>,
    /// Catching up failed: tried again from this time on, the wait doubling
    /// with each failure (up to [`CATCH_UP_BACKOFF_MOST`]). Meanwhile the
    /// threads behind stay out of the index (it never skips what it has not
    /// read).
    retry_at: Option<Instant>,
    backoff: Duration,
    /// Where the threads dropped are kept ([`forgotten_path`]).
    forgotten_path: PathBuf,
    /// The dropped threads dropped again as the store opened: in
    /// [`forgotten_path`] already, so not written there again.
    forgotten_kept: HashSet<ThreadId>,
}

/// The first wait before catching up is tried again after a failure.
const CATCH_UP_BACKOFF: Duration = Duration::from_secs(1);
/// The longest.
const CATCH_UP_BACKOFF_MOST: Duration = Duration::from_secs(300);

/// What a write changes of a thread's view because of the pieces in it.
struct Derived {
    id: i64,
    node: Option<NodeId>,
    last_seq: u64,
    last_line: String,
    last_at: Option<Millis>,
    /// See [`ThreadView::last_line_at`].
    last_line_at: Option<Millis>,
    /// What its node was last handed is the hub's own compaction of an idle
    /// thread (`runner::compaction::standalone_message`).
    idle_sent: bool,
    /// See [`ThreadView::idle_turn`].
    idle_turn: u64,
    turn_open: bool,
    started_seq: u64,
    ended_seq: u64,
    outcome: Option<TurnOutcome>,
    error: Option<String>,
    /// See [`ThreadView::ended_how`].
    ended_how: Option<TurnEnd>,
    /// See [`ThreadView::cut_seq`].
    cut_seq: u64,
    /// This write saw the end of the turn the hub had cut.
    cut_ended: bool,
    /// See [`ThreadView::told_seq`]: a cut turn's late end, kept and told
    /// nobody, is accounted for in the same write.
    told_seq: u64,
    /// This write saw the thread's context compacted (a compaction done,
    /// new here) and no opening sent since: what the thread's node has of
    /// its opening is gone with it, so the next turn says it all again.
    compacted: bool,
    /// See [`ThreadView::compacted_seq`].
    compacted_seq: u64,
    /// See [`ThreadView::nudge_at`].
    nudge_at: u64,
    reply_block: u64,
    moved: bool,
}

impl Derived {
    /// Whether a piece is of the hub's own compaction of an idle thread
    /// (`runner::idle_compaction`), which never moves the thread's
    /// `last_at`, what its lists are ordered by. It is in no turn of the
    /// record's, but on its node, and so in the transcript, it is a turn of
    /// its own: a start, the compaction, an end. Every piece of that turn
    /// counts but someone's message, as does a compaction outside any turn.
    /// Told each piece in order, before the turn is moved on by it.
    fn of_idle_compaction(&mut self, piece: &EntryFrame) -> bool {
        if matches!(piece.entry, Some(EntryBody::Message { .. })) {
            return false;
        }
        if let Some(TurnMark::Started { member, .. }) = &piece.turn {
            // The first start since it was handed: a later one is another
            // turn's, one opening with a member's message is theirs.
            if self.idle_sent && self.idle_turn == 0 && !member {
                self.idle_turn = piece.seq;
            }
            return self.idle_turn == piece.seq;
        }
        let in_it = self.idle_turn != 0 && self.started_seq == self.idle_turn && self.ended_seq < self.idle_turn;
        in_it || (!self.turn_open && matches!(piece.entry, Some(EntryBody::Compaction { .. })))
    }

    /// Whether a piece of a nudged turn is more than its reply to the
    /// nudge. The nudge itself, and the text of the first block after it,
    /// are not.
    fn after_nudge(&mut self, piece: &EntryFrame) {
        if self.nudge_at == 0 || self.moved || piece.seq <= self.nudge_at || piece.turn.is_some() {
            return;
        }
        match &piece.entry {
            None | Some(EntryBody::Message { .. }) => {}
            Some(EntryBody::Text { .. }) => {
                if self.reply_block == 0 {
                    self.reply_block = piece.block.max(1);
                } else if piece.block != self.reply_block {
                    self.moved = true;
                }
            }
            Some(_) => self.moved = true,
        }
    }
}

struct Wrote {
    derived: HashMap<ThreadId, Derived>,
    acks: HashMap<NodeId, HashMap<ThreadId, u64>>,
    /// What the runner is told once the write is safe, in the order of the
    /// pieces: a turn's start or end, what a harness asked, how its ask
    /// closed.
    tell: Vec<Msg>,
    /// What changed of the asks that are open.
    asks: Vec<AskOp>,
    /// The threads whose transcripts this write dropped.
    forgot: Vec<ThreadId>,
    pieces: u64,
    /// What each part of a fork's copy wrote into its new thread, by that
    /// thread, or why it wrote nothing ([`Write::ForkChunk`]).
    forks: HashMap<ThreadId, Result<ForkCopyStats, String>>,
    /// The forks whose copy this write finished.
    forked: Vec<ThreadId>,
    /// The retention taint each fork finished here carries from its source
    /// ([`Writer::fork_retention`]): taken into memory once it is on disk.
    fork_taints: Vec<ForkCarried>,
    /// What it did to Memory's long entries due, and the threads it dropped
    /// (by their numbers): taken in once it is on disk.
    said: said::Flushed,
    forgot_t: Vec<i64>,
    /// The kept reply pictures of the threads it dropped.
    forgot_atts: Vec<String>,
}

/// What a run of text said again came to ([`Writer::rewrite_block`]).
#[derive(Default)]
struct Rewritten {
    /// What Memory's index owes, when it was said again.
    said: Option<said::Flushed>,
    /// The thread's last line, when it changed.
    relined: Option<SaidLine>,
    /// Its pieces were as read: changed, and its pictures kept by path.
    applied: bool,
}

/// The most threads one write drops ([`Write::Forget`]). A hub that starts
/// with many removed threads to drop (the first start after an upgrade)
/// drops them over many small writes, each soon on disk, so acknowledgements,
/// flushes and durable changes queued behind them are never held up for long
/// and the log is checkpointed between them.
const FORGETS_PER_WRITE: usize = 32;

/// One write's worth: `first`, and what else is waiting, up to `most`, and
/// no further than the [`FORGETS_PER_WRITE`]th drop of a thread.
fn gather(first: Write, rx: &mut mpsc::UnboundedReceiver<Write>, most: usize) -> Vec<Write> {
    let mut forgets = usize::from(matches!(first, Write::Forget(_)));
    let mut batch = vec![first];
    while batch.len() < most && forgets < FORGETS_PER_WRITE {
        match rx.try_recv() {
            Ok(write) => {
                forgets += usize::from(matches!(write, Write::Forget(_)));
                batch.push(write);
            }
            Err(_) => break,
        }
    }
    batch
}

impl Writer {
    fn run(mut self) {
        let mut last = Instant::now().checked_sub(self.every).unwrap_or_else(Instant::now);
        loop {
            // While Memory's index is behind, it catches up a step at a
            // time whenever nothing waits to be written.
            let first = if self.behind.is_empty() {
                match self.rx.blocking_recv() {
                    Some(first) => first,
                    None => break,
                }
            } else {
                match self.rx.try_recv() {
                    Ok(first) => first,
                    Err(mpsc::error::TryRecvError::Empty) => {
                        match self.retry_at.map(|at| at.saturating_duration_since(Instant::now())) {
                            // Waiting to try again: what is handed in
                            // meanwhile is written as it comes.
                            Some(wait) if !wait.is_zero() => std::thread::sleep(wait.min(Duration::from_millis(50))),
                            _ => self.catch_up_step(),
                        }
                        continue;
                    }
                    Err(mpsc::error::TryRecvError::Disconnected) => break,
                }
            };
            // Two writes are never closer than `every`. A lone piece after a
            // quiet spell is written at once.
            let since = last.elapsed();
            if since < self.every {
                std::thread::sleep(self.every - since);
            }
            last = Instant::now();
            let batch = gather(first, &mut self.rx, self.most);
            self.write(batch, last);
        }
    }

    /// One step of Memory's index catching up ([`said::catch_up`]); once it
    /// has, whoever waits on it ([`Write::Settle`]) is told.
    fn catch_up_step(&mut self) {
        match said::catch_up(&self.conn, &mut self.behind, said::STEP) {
            Ok(_) => (self.retry_at, self.backoff) = (None, CATCH_UP_BACKOFF),
            Err(err) => {
                eprintln!("pill-hub: Memory's index could not catch up ({err}); it tries again in {:?}", self.backoff);
                self.behind.rotate();
                self.retry_at = Some(Instant::now() + self.backoff);
                self.backoff = (self.backoff * 2).min(CATCH_UP_BACKOFF_MOST);
            }
        }
        // Whoever waits on it is told once it is caught up, or once it
        // failed (it will not be soon).
        if self.behind.is_empty() || self.retry_at.is_some() {
            for settle in self.settles.drain(..) {
                let _ = settle.send(());
            }
        }
    }

    fn id_of(&mut self, thread: &ThreadId) -> rusqlite::Result<i64> {
        if let Some(id) = self.ids.get(thread) {
            return Ok(*id);
        }
        self.conn
            .prepare_cached("INSERT INTO thread (thread) VALUES (?) ON CONFLICT(thread) DO NOTHING")?
            .execute([thread.as_str()])?;
        let id: i64 = self
            .conn
            .prepare_cached("SELECT id FROM thread WHERE thread = ?")?
            .query_row([thread.as_str()], |row| row.get(0))?;
        self.ids.insert(thread.clone(), id);
        Ok(id)
    }

    /// Keeps the threads `batch` drops in [`forgotten_path`], but for those
    /// dropped again as the store opened, kept there already. One that
    /// cannot be written is said, and stays dropped until the hub stops.
    fn keep_forgotten(&mut self, batch: &[Write]) {
        let dropped: Vec<&ThreadId> = batch
            .iter()
            .filter_map(|write| match write {
                Write::Forget(thread) => Some(thread),
                _ => None,
            })
            .filter(|thread| !self.forgotten_kept.remove(*thread))
            .collect();
        if dropped.is_empty() {
            return;
        }
        if let Err(err) = append_forgotten(&self.forgotten_path, &dropped) {
            eprintln!("pill-hub: {}: {} dropped threads could not be kept as dropped: {err}", self.forgotten_path.display(), dropped.len());
        }
    }

    /// Deletes everything the store holds of a thread, by its number here,
    /// which it gives back (none for a thread it never held).
    fn forget(&mut self, thread: &ThreadId) -> rusqlite::Result<Option<i64>> {
        self.ids.remove(thread);
        self.tails.remove(thread);
        self.conn.prepare_cached("DELETE FROM runs_on WHERE thread = ?1")?.execute([thread.as_str()])?;
        self.conn.prepare_cached("DELETE FROM handoff_projections WHERE thread = ?1")?.execute([thread.as_str()])?;
        self.conn.prepare_cached("DELETE FROM handoff_left_slots WHERE thread = ?1")?.execute([thread.as_str()])?;
        self.conn.prepare_cached("DELETE FROM thread_retention WHERE thread = ?1")?.execute([thread.as_str()])?;
        self.conn.prepare_cached("DELETE FROM thread_session_purge WHERE thread = ?1")?.execute([thread.as_str()])?;
        self.conn.prepare_cached("DELETE FROM thread_retention_tool WHERE thread = ?1")?.execute([thread.as_str()])?;
        self.conn.prepare_cached("DELETE FROM thread_retention_history WHERE thread = ?1")?.execute([thread.as_str()])?;
        self.conn.prepare_cached("DELETE FROM thread_kept_image WHERE thread = ?1")?.execute([thread.as_str()])?;
        self.conn.prepare_cached("DELETE FROM thread_kept_att WHERE thread = ?1")?.execute([thread.as_str()])?;
        let t: Option<i64> = self.conn.prepare_cached("SELECT id FROM thread WHERE thread = ?1")?.query_row([thread.as_str()], |row| row.get(0)).optional()?;
        let Some(t) = t else { return Ok(None) };
        said::forget_words(&self.conn, t)?;
        for sql in [
            "DELETE FROM said2 WHERE t = ?1",
            "DELETE FROM said_upto2 WHERE t = ?1",
            "DELETE FROM piece WHERE t = ?1",
            "DELETE FROM detail WHERE t = ?1",
            "DELETE FROM ask WHERE t = ?1",
            "DELETE FROM thread WHERE id = ?1",
        ] {
            self.conn.prepare_cached(sql)?.execute([t])?;
        }
        Ok(Some(t))
    }

    /// Keeps every text and thinking piece of `block` of thread `t` numbered
    /// below `before` as taken back ([`RETRACTED`]), in place. A piece of any
    /// other kind in the block (an action, a message, an ask, a turn's mark)
    /// is left as it is: only words a model streamed are ever taken back.
    /// Says whether any of what it took back was text (thinking is never a
    /// thread's last line).
    fn retract_block(&mut self, t: i64, block: u64, before: u64) -> rusqlite::Result<bool> {
        let (words, text): (Vec<i64>, bool) = {
            let mut stmt = self.conn.prepare_cached("SELECT seq, body FROM piece WHERE t = ?1 AND block = ?2 AND seq < ?3")?;
            let rows = stmt.query_map(params![t, block as i64, before as i64], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))?;
            let (mut words, mut text) = (Vec::new(), false);
            for row in rows {
                let (seq, body) = row?;
                match serde_json::from_str::<Body>(&body) {
                    Ok(Body { entry: Some(EntryBody::Text { .. }), turn: None, .. }) => {
                        words.push(seq);
                        text = true;
                    }
                    Ok(Body { entry: Some(EntryBody::Thinking { .. }), turn: None, .. }) => words.push(seq),
                    _ => {}
                }
            }
            (words, text)
        };
        for seq in words {
            self.conn
                .prepare_cached("UPDATE piece SET body = ?1, open = 0 WHERE t = ?2 AND seq = ?3")?
                .execute(params![RETRACTED, t, seq])?;
        }
        Ok(text)
    }

    /// Writes a part of a fork's copy into its new thread `dest`, its
    /// words indexed as they are written ([`Transcripts::fork_copy`]). The
    /// last part (`finish`) sets the thread's view from the copy: its last
    /// piece, line and turn, every end copied counted as told, and its
    /// first turn owed the conversation (`fork_carry`). The outer `Err`
    /// fails the whole write; the inner one says why nothing was written.
    fn fork_chunk(&mut self, dest: &ThreadId, rows: &[ForkRow], finish: Option<&ForkFinish>, upto: u64, index: &mut said::Indexer, wrote: &mut Wrote) -> rusqlite::Result<Result<ForkCopyStats, String>> {
        if self.shared.is_forgotten(dest) {
            return Ok(Err("the thread is gone".to_owned()));
        }
        let t = self.id_of(dest)?;
        for row in rows {
            self.conn
                .prepare_cached("INSERT OR IGNORE INTO piece (t, seq, at, block, open, body) VALUES (?, ?, ?, ?, ?, ?)")?
                .execute(params![t, row.seq as i64, row.at, row.block as i64, row.open as i64, row.body])?;
            if let Some(beside) = &row.beside {
                self.conn.prepare_cached("INSERT OR REPLACE INTO detail (t, seq, body) VALUES (?, ?, ?)")?.execute(params![t, row.seq as i64, beside])?;
            }
            // What a harness asked is kept beside its piece, and indexed with it.
            let ask = match &row.entry {
                Some(EntryBody::Ask { .. }) => row.beside.as_deref().and_then(|beside| serde_json::from_str::<Beside>(beside).ok()).and_then(|beside| beside.ask),
                _ => None,
            };
            index.add(t, row.seq, row.at, row.block, row.entry.as_ref(), ask.as_ref());
        }
        wrote.pieces += rows.len() as u64;
        let written = rows.last().map(|row| row.seq).unwrap_or(0);
        let Some(finish) = finish else {
            return Ok(Ok(ForkCopyStats { pieces: written, upto, ..ForkCopyStats::default() }));
        };
        let said = last_line_before(&self.conn, t, finish.pieces + 1)?;
        self.tails.remove(dest);
        self.conn.prepare_cached("UPDATE thread SET fork_carry = 1 WHERE id = ?1")?.execute([t])?;
        if let Some(taint) = &finish.taint {
            self.fork_retention(dest, taint, wrote)?;
        }
        wrote.derived.insert(
            dest.clone(),
            Derived {
                id: t,
                node: None,
                last_seq: finish.pieces,
                last_line: said.line.clone(),
                last_at: finish.last_at,
                last_line_at: said.at,
                idle_sent: false,
                idle_turn: 0,
                turn_open: false,
                started_seq: finish.started_seq,
                ended_seq: finish.ended_seq,
                outcome: finish.outcome,
                error: finish.error.clone(),
                cut_seq: 0,
                cut_ended: false,
                // Every end copied is the source's, told long ago: never
                // told again as the fork's.
                told_seq: finish.ended_seq,
                // How the source's turn ended is never the fork's: nothing
                // of it is taken up again.
                ended_how: None,
                compacted: false,
                compacted_seq: 0,
                nudge_at: 0,
                reply_block: 0,
                moved: false,
            },
        );
        wrote.forked.push(dest.clone());
        Ok(Ok(ForkCopyStats { pieces: finish.pieces, upto, last_line: said.line, last_at: finish.last_at }))
    }

    /// A fork's copy carries its source's retention taint into `dest`, in
    /// the same write as its last part ([`Transcripts::fork_copy`]): what
    /// the source called by the last piece the copy reaches (within the
    /// skew of a node's clock), each from when it first did to no later
    /// than that piece. A taint the source still holds is held by the fork
    /// (its writes are stamped with it, and a purge owes its session one);
    /// one the source's session was cleared of is kept as the fork's
    /// history (a purge reaches it for the Assistant's memory of that
    /// window alone), never as held. So is one the source still holds whose
    /// window (to the copy's end) the integration's sweep had taken before
    /// the copy was read: the source's session alone still owes that purge,
    /// and the copy holds nothing of it unredacted. One that reaches past
    /// the sweep (from at or before its mark to after it) stays held whole,
    /// from the source's `first_at`: never moved on to its `last_at`, which
    /// would keep what the fork writes past the days of an earlier call
    /// after the mark the copy still holds unredacted. So the next sweep
    /// reaches the fork as it does its unpaid source (its writes go, and
    /// its session is owed a purge) until the copy's earliest unredacted
    /// call can be found at the fork. The names the source was seen calling
    /// it by go with it, so a purge redacts the copy's bare-named calls and
    /// `codemode` runs as it does the source's, and owes the fork's session
    /// a purge for any it finds: those names, not a history window, are
    /// what reach such calls in a fork that holds history alone. A session
    /// purge the source owes is never the fork's: its first turn starts a
    /// session of its own, given the copy as it is then. On disk here; in
    /// memory once it is ([`Wrote::fork_taints`]).
    fn fork_retention(&mut self, dest: &ThreadId, taint: &ForkTaint, wrote: &mut Wrote) -> rusqlite::Result<()> {
        let within = |at: Millis| taint.upto.is_none_or(|upto| at <= upto.saturating_add(SEEN_SKEW_MS));
        // To no later than the copy's end, never before it began.
        let bounded = |t: &Taint| Taint { last_at: taint.upto.map_or(t.last_at, |upto| t.last_at.min(upto).max(t.first_at)), ..t.clone() };
        let (held, cleared) = {
            let retention = self.shared.retention();
            let mut held: Vec<Taint> = Vec::new();
            let mut cleared: Vec<Taint> = Vec::new();
            for t in retention.taints.get(&taint.source).into_iter().flatten().filter(|t| within(t.first_at)).map(bounded) {
                if taint.swept.get(&t.integration).is_some_and(|swept| t.last_at <= *swept) {
                    merge_cleared(&mut cleared, t);
                } else {
                    merge_held(&mut held, t);
                }
            }
            for t in retention.history.get(&taint.source).into_iter().flatten().filter(|t| within(t.first_at)).map(bounded) {
                merge_cleared(&mut cleared, t);
            }
            (held, cleared)
        };
        for t in &held {
            self.conn
                .prepare_cached(
                    "INSERT INTO thread_retention (thread, integration_id, profile_id, first_at, last_at) VALUES (?1, ?2, ?3, ?4, ?5) \
                     ON CONFLICT (thread, integration_id, profile_id) DO UPDATE SET first_at = MIN(first_at, excluded.first_at), last_at = MAX(last_at, excluded.last_at)",
                )?
                .execute(params![dest.as_str(), t.integration, t.profile, t.first_at, t.last_at])?;
        }
        for t in &cleared {
            self.conn
                .prepare_cached(
                    "INSERT INTO thread_retention_history (thread, integration_id, profile_id, first_at, cleared_at) VALUES (?1, ?2, ?3, ?4, ?5) \
                     ON CONFLICT (thread, integration_id, profile_id, cleared_at) DO UPDATE SET first_at = MIN(first_at, excluded.first_at)",
                )?
                .execute(params![dest.as_str(), t.integration, t.profile, t.first_at, t.last_at])?;
        }
        let bound = taint.upto.map(|upto| upto.saturating_add(SEEN_SKEW_MS));
        self.conn
            .prepare_cached(
                "INSERT INTO thread_retention_tool (thread, integration_id, profile_id, tool_name, at) \
                 SELECT ?1, integration_id, profile_id, tool_name, at FROM thread_retention_tool WHERE thread = ?2 AND (?3 IS NULL OR at <= ?3) \
                 ON CONFLICT (thread, integration_id, profile_id, tool_name) DO UPDATE SET at = MIN(at, excluded.at)",
            )?
            .execute(params![dest.as_str(), taint.source.as_str(), bound])?;
        if !held.is_empty() || !cleared.is_empty() {
            wrote.fork_taints.push(ForkCarried { thread: dest.clone(), held, cleared });
        }
        Ok(())
    }

    /// Whether a block already holds a compaction done before `seq`: a
    /// later one on it fills in what that one left, never a compaction of
    /// its own. One running before it (the same compaction finishing) does
    /// not count.
    fn compaction_done_before(&self, id: i64, block: u64, seq: u64) -> rusqlite::Result<bool> {
        let mut stmt = self.conn.prepare_cached(BLOCK_BEFORE_SQL)?;
        let mut rows = stmt.query(params![id, block as i64, seq as i64])?;
        while let Some(row) = rows.next()? {
            let body: String = row.get(0)?;
            if serde_json::from_str::<Body>(&body).is_ok_and(|body| matches!(body.entry, Some(EntryBody::Compaction { state: Progress::Done, .. }))) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn put(&mut self, batch: &[Write]) -> rusqlite::Result<Wrote> {
        let mut wrote = Wrote {
            derived: HashMap::new(),
            acks: HashMap::new(),
            tell: Vec::new(),
            asks: Vec::new(),
            forgot: Vec::new(),
            forgot_atts: Vec::new(),
            pieces: 0,
            said: said::Flushed::default(),
            forgot_t: Vec::new(),
            forks: HashMap::new(),
            forked: Vec::new(),
            fork_taints: Vec::new(),
        };
        // What the pieces say, indexed in this same write.
        let mut index = said::Indexer::default();
        for write in batch {
            match write {
                // Taken before its thread was dropped, and dropped with it:
                // not kept, but acknowledged, so the node lets it go too.
                Write::Piece { node, piece, .. } if self.shared.is_forgotten(&piece.thread) => {
                    wrote
                        .acks
                        .entry(node.clone())
                        .or_default()
                        .entry(piece.thread.clone())
                        .and_modify(|seq| *seq = (*seq).max(piece.seq))
                        .or_insert(piece.seq);
                }
                Write::Piece { node, piece, .. } => {
                    let id = self.id_of(&piece.thread)?;
                    let body = serde_json::to_string(&BodyRef { entry: &piece.entry, turn: &piece.turn, retract: &piece.retract })
                        .map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
                    let fresh = self
                        .conn
                        .prepare_cached("INSERT OR IGNORE INTO piece (t, seq, at, block, open, body) VALUES (?, ?, ?, ?, ?, ?)")?
                        .execute(params![id, piece.seq as i64, piece.at, piece.block as i64, piece.open as i64, body])?;
                    // A thread Memory's index is still catching up on is
                    // read in order by the step that reaches its end.
                    if fresh > 0 && !self.behind.contains(id) {
                        index.add(id, piece.seq, piece.at, piece.block, piece.entry.as_ref(), piece.ask.as_ref());
                        // A block closed, or the turn over, in this same
                        // write: what it streamed has stopped growing.
                        if !piece.open && piece.block != 0 {
                            index.closed(id, piece.block);
                        }
                        if matches!(piece.turn, Some(TurnMark::Ended { .. })) {
                            index.ended(id);
                        }
                    }
                    // The text and thinking of a block taken back are kept
                    // as taken back, never found, and never the thread's
                    // last line. Said again, it finds nothing more to take.
                    let mut retracted_text = false;
                    if fresh > 0 && piece.retract && piece.block != 0 {
                        retracted_text = self.retract_block(id, piece.block, piece.seq)?;
                        index.retract(id, piece.block);
                    }
                    if piece.detail.is_some() || piece.ask.is_some() {
                        let detail = serde_json::to_string(&BesideRef { detail: &piece.detail, ask: &piece.ask })
                            .map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
                        self.conn
                            .prepare_cached("INSERT OR REPLACE INTO detail (t, seq, body) VALUES (?, ?, ?)")?
                            .execute(params![id, piece.seq as i64, detail])?;
                    }
                    // A turn that has ended waits on nothing.
                    if matches!(piece.turn, Some(TurnMark::Ended { .. })) {
                        self.conn.prepare_cached("DELETE FROM ask WHERE t = ?")?.execute([id])?;
                        wrote.asks.push(AskOp::CloseAll(piece.thread.clone()));
                    }
                    let derived = match wrote.derived.entry(piece.thread.clone()) {
                        std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                        std::collections::hash_map::Entry::Vacant(entry) => {
                            let threads = self.shared.threads();
                            let view = threads.get(&piece.thread).map(|mem| mem.view.clone()).unwrap_or_default();
                            entry.insert(Derived {
                                id,
                                // A sandbox link's piece never makes it the thread's node.
                                node: if view.link.as_ref() == Some(node) { view.node } else { view.node.or_else(|| Some(node.clone())) },
                                last_seq: view.last_seq,
                                last_line: view.last_line,
                                last_at: view.last_at,
                                last_line_at: view.last_line_at,
                                idle_sent: crate::runner::compaction::standalone_message(&view.sent).is_some(),
                                idle_turn: view.idle_turn,
                                turn_open: view.turn_open,
                                started_seq: view.started_seq,
                                ended_seq: view.ended_seq,
                                outcome: view.outcome,
                                error: view.error,
                                ended_how: view.ended_how,
                                cut_seq: view.cut_seq,
                                cut_ended: false,
                                told_seq: view.told_seq,
                                compacted: false,
                                compacted_seq: view.compacted_seq,
                                nudge_at: if view.nudged_seq == view.started_seq { view.nudge_at } else { 0 },
                                reply_block: view.reply_block,
                                moved: view.moved,
                            })
                        }
                    };
                    derived.last_seq = derived.last_seq.max(piece.seq);
                    // One already held (a node sending it again) was
                    // counted when it first came.
                    let moves = fresh > 0 && !derived.of_idle_compaction(piece);
                    if moves || derived.last_at.is_none() {
                        derived.last_at = Some(piece.at);
                    }
                    // A compaction done, written for the first time: the
                    // opening the harness was told is summarised away. One
                    // already held (a node sending it again) changes nothing,
                    // nor does one filling in the after of a compaction its
                    // block already marked (said with no figures, its fall
                    // reported later): that compaction forgot the opening
                    // and was told already, and an opening sent since stands.
                    let backfill = fresh > 0
                        && piece.block != 0
                        && matches!(piece.entry, Some(EntryBody::Compaction { state: Progress::Done, .. }))
                        && self.compaction_done_before(id, piece.block, piece.seq)?;
                    if fresh > 0 && !backfill && matches!(piece.entry, Some(EntryBody::Compaction { state: Progress::Done, .. })) {
                        derived.compacted = true;
                        derived.compacted_seq = derived.compacted_seq.max(piece.seq);
                        // The record is told once, from this first write:
                        // the context it holds in use is the after.
                        if let Some(EntryBody::Compaction { before, after, trigger, .. }) = &piece.entry {
                            wrote.tell.push(Msg::Compacted { thread: piece.thread.clone(), seq: piece.seq, before_tokens: Some(*before).filter(|n| *n > 0), after_tokens: Some(*after).filter(|n| *n > 0), trigger: trigger.clone(), at: piece.at });
                        }
                    }
                    derived.after_nudge(piece);
                    if piece.retract {
                        if piece.block != 0 {
                            // The reply to a nudge that was taken back is no
                            // reply: the one sent again is.
                            if derived.reply_block == piece.block {
                                derived.reply_block = 0;
                            }
                            if let Some(tail) = self.tails.get_mut(&piece.thread).filter(|tail| tail.block == piece.block) {
                                tail.block = 0;
                                tail.text.clear();
                            }
                        }
                        // Words taken back are never the thread's last line:
                        // it is read again from what is kept below them, so
                        // however many blocks go, and across a restart, it
                        // is the line before them.
                        if retracted_text {
                            let said = last_line_before(&self.conn, id, piece.seq)?;
                            derived.last_line = said.line;
                            derived.last_line_at = said.at;
                        }
                    } else {
                        let tail = self.tails.entry(piece.thread.clone()).or_default();
                        let goes_on = piece.block != 0 && tail.block == piece.block;
                        if let Some(line) = tail.after(piece) {
                            // More of a block that leaves its last line as
                            // it was (a line break after it) says no line:
                            // the one there was said when it was.
                            if !goes_on || line != derived.last_line {
                                derived.last_line_at = Some(piece.at);
                            }
                            derived.last_line = line;
                        }
                    }
                    // The end of a turn the hub recorded as over while its
                    // node was away: the piece is kept, the turn stays as the
                    // hub recorded it, and nobody is told of an end again.
                    let cut_end = matches!(piece.turn, Some(TurnMark::Ended { .. })) && derived.cut_seq != 0 && piece.seq > derived.cut_seq;
                    match &piece.turn {
                        Some(TurnMark::Started { .. }) => {
                            derived.turn_open = true;
                            derived.started_seq = piece.seq;
                            // The node went on to another turn: the cut one
                            // has no end still to come.
                            if derived.cut_seq != 0 && piece.seq > derived.cut_seq {
                                derived.cut_seq = 0;
                                derived.cut_ended = true;
                            }
                        }
                        Some(TurnMark::Ended { .. }) if cut_end => {
                            derived.turn_open = false;
                            derived.ended_seq = piece.seq;
                            derived.told_seq = derived.told_seq.max(piece.seq);
                            derived.cut_seq = 0;
                            derived.cut_ended = true;
                            self.tails.remove(&piece.thread);
                        }
                        Some(TurnMark::Ended { outcome, error, how, .. }) => {
                            derived.turn_open = false;
                            derived.ended_seq = piece.seq;
                            derived.outcome = Some(*outcome);
                            derived.error = error.clone();
                            derived.ended_how = *how;
                            self.tails.remove(&piece.thread);
                        }
                        None => {}
                    }
                    // What a harness asks is open from the piece that says
                    // so to the piece that closes it, within a turn. The
                    // runner hears of it either way.
                    if let (Some(EntryBody::Ask { ask }), Some(detail)) = (&piece.entry, &piece.ask) {
                        if detail.state == AskState::Open && derived.turn_open {
                            self.conn
                                .prepare_cached("INSERT OR REPLACE INTO ask (ask, t, seq) VALUES (?, ?, ?)")?
                                .execute(params![ask.as_str(), id, piece.seq as i64])?;
                            let open = OpenAsk { thread: piece.thread.clone(), seq: piece.seq, detail: detail.clone() };
                            wrote.asks.push(AskOp::Open(ask.clone(), open));
                        } else if detail.state != AskState::Open {
                            self.conn.prepare_cached("DELETE FROM ask WHERE ask = ?")?.execute([ask.as_str()])?;
                            wrote.asks.push(AskOp::Close(ask.clone()));
                        }
                        wrote.tell.push(Msg::Asked { thread: piece.thread.clone(), ask: ask.clone(), detail: detail.clone() });
                    }
                    if fresh > 0 && piece.entry.as_ref().is_some_and(is_output) && self.shared.output_awaited().remove(&piece.thread) {
                        wrote.tell.push(Msg::FirstOutput { thread: piece.thread.clone() });
                    }
                    match (&piece.turn, cut_end) {
                        (Some(mark), false) => wrote.tell.push(Msg::Mark { thread: piece.thread.clone(), seq: piece.seq, mark: mark.clone() }),
                        // Told as no end: the runner only lets go of a
                        // refusal of the cut turn that its node's word never
                        // lifted (B50 R2).
                        (Some(_), true) => wrote.tell.push(Msg::CutEnded { thread: piece.thread.clone(), seq: piece.seq }),
                        (None, _) => {}
                    }
                    wrote.acks.entry(node.clone()).or_default().insert(piece.thread.clone(), piece.seq);
                    wrote.pieces += 1;
                }
                // In memory only.
                Write::Meta { change, .. } if change.in_memory() => {}
                Write::Meta { thread, .. } | Write::RunsOn { thread, .. } | Write::Projection { thread, .. } | Write::LeftSlot { thread, .. } if self.shared.is_forgotten(thread) => {}
                Write::Meta { thread, change, .. } => {
                    let id = self.id_of(thread)?;
                    let (sql, value): (&str, rusqlite::types::Value) = match change {
                        Meta::Node(node) => ("UPDATE thread SET node = ?1 WHERE id = ?2", node.to_string().into()),
                        Meta::Created(created) => ("UPDATE thread SET created = ?1 WHERE id = ?2", (*created as i64).into()),
                        Meta::Unplaced => {
                            self.conn.prepare_cached("UPDATE thread SET node = NULL, created = 0 WHERE id = ?1")?.execute([id])?;
                            if let Some(derived) = wrote.derived.get_mut(thread) {
                                derived.node = None;
                            }
                            continue;
                        }
                        Meta::Live(live) => ("UPDATE thread SET live = ?1 WHERE id = ?2", live_name(*live).to_owned().into()),
                        Meta::Nudged(seq) => ("UPDATE thread SET nudged_seq = ?1 WHERE id = ?2", (*seq as i64).into()),
                        Meta::Stuck(seq) => ("UPDATE thread SET stuck_seq = ?1 WHERE id = ?2", (*seq as i64).into()),
                        Meta::Cut(seq) => {
                            if let Some(derived) = wrote.derived.get_mut(thread) {
                                derived.cut_seq = *seq;
                            }
                            ("UPDATE thread SET cut_seq = ?1 WHERE id = ?2", (*seq as i64).into())
                        }
                        Meta::Opening { digest, at } => {
                            // An opening sent after a compaction in this same
                            // write is what the node has: kept, never cleared.
                            // One sent before it is forgotten, not written.
                            if let Some(derived) = wrote.derived.get_mut(thread) {
                                if *at < derived.compacted_seq {
                                    continue;
                                }
                                derived.compacted = false;
                            }
                            // Nor over a compaction an earlier write held.
                            self.conn
                                .prepare_cached("UPDATE thread SET opening = ?1 WHERE id = ?2 AND compacted_seq <= ?3")?
                                .execute(params![digest, id, *at as i64])?;
                            continue;
                        }
                        Meta::Sent(message) => ("UPDATE thread SET sent = ?1 WHERE id = ?2", message.clone().into()),
                        Meta::Tools(digest) => ("UPDATE thread SET tools = ?1 WHERE id = ?2", digest.clone().into()),
                        Meta::Gap(at) => ("UPDATE thread SET gap_at = ?1 WHERE id = ?2", (*at as i64).into()),
                        Meta::Retry(kept) => {
                            let kept = kept.as_ref().and_then(|kept| serde_json::to_string(kept).ok()).unwrap_or_default();
                            ("UPDATE thread SET retry = ?1 WHERE id = ?2", kept.into())
                        }
                        Meta::Resumed(kept) => {
                            let kept = kept.as_ref().and_then(|kept| serde_json::to_string(kept).ok()).unwrap_or_default();
                            ("UPDATE thread SET resumed = ?1 WHERE id = ?2", kept.into())
                        }
                        Meta::ForkCarry(owed) => ("UPDATE thread SET fork_carry = ?1 WHERE id = ?2", (*owed as i64).into()),
                        Meta::UserStopped(turn) => ("UPDATE thread SET user_stopped_turn = ?1 WHERE id = ?2", turn.clone().unwrap_or_default().into()),
                        Meta::PendingRecovery(pending) => {
                            let pending = pending.as_ref().and_then(|pending| serde_json::to_string(pending).ok()).unwrap_or_default();
                            ("UPDATE thread SET pending_recovery = ?1 WHERE id = ?2", pending.into())
                        }
                        Meta::HandoffOwed(owed) => ("UPDATE thread SET handoff_owed = ?1 WHERE id = ?2", i64::from(*owed).into()),
                        Meta::LastHost(host) => ("UPDATE thread SET last_host = ?1 WHERE id = ?2", host.to_text().into()),
                        Meta::RotationSent(sent) => {
                            let sent = sent.as_ref().and_then(|sent| serde_json::to_string(sent).ok()).unwrap_or_default();
                            ("UPDATE thread SET rotation_sent = ?1 WHERE id = ?2", sent.into())
                        }
                        Meta::NoNode => {
                            self.conn.prepare_cached("UPDATE thread SET node = NULL WHERE id = ?1")?.execute([id])?;
                            if let Some(derived) = wrote.derived.get_mut(thread) {
                                derived.node = None;
                            }
                            continue;
                        }
                        Meta::Told(seq) => {
                            if let Some(derived) = wrote.derived.get_mut(thread) {
                                derived.told_seq = derived.told_seq.max(*seq);
                            }
                            ("UPDATE thread SET told_seq = MAX(told_seq, ?1) WHERE id = ?2", (*seq as i64).into())
                        }
                        Meta::Context { .. } | Meta::Held(_) | Meta::Stopped { .. } | Meta::Link(_) => continue,
                        Meta::Outcome { outcome, error } => {
                            self.conn
                                .prepare_cached("UPDATE thread SET outcome = ?1, error = ?2, turn_open = 0 WHERE id = ?3")?
                                .execute(params![outcome_name(*outcome), error, id])?;
                            // The turn is over as far as the hub goes: what
                            // it asked is waited on no longer.
                            self.conn.prepare_cached("DELETE FROM ask WHERE t = ?")?.execute([id])?;
                            wrote.asks.push(AskOp::CloseAll(thread.clone()));
                            // What it streamed has stopped: its long entries
                            // are settled, unless the index is still behind.
                            if !self.behind.contains(id) {
                                index.ended(id);
                            }
                            // A later piece in this same write goes on from here.
                            if let Some(derived) = wrote.derived.get_mut(thread) {
                                derived.outcome = Some(*outcome);
                                derived.error = error.clone();
                                derived.turn_open = false;
                            }
                            continue;
                        }
                    };
                    self.conn.prepare_cached(sql)?.execute(params![value, id])?;
                    if let (Meta::Node(node), Some(derived)) = (change, wrote.derived.get_mut(thread)) {
                        derived.node = Some(node.clone());
                    }
                }
                Write::RunsOn { thread, harness, model } => {
                    self.conn
                        .prepare_cached("INSERT OR REPLACE INTO runs_on (thread, harness, model) VALUES (?, ?, ?)")?
                        .execute(params![thread.as_str(), harness, model])?;
                }
                Write::Projection { thread, key, brief, brief_tokens, at } => {
                    self.conn
                        .prepare_cached(
                            "INSERT OR REPLACE INTO handoff_projections (thread, version, through_seq, budget_bucket, compiler_version, brief, brief_tokens, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                        )?
                        .execute(params![thread.as_str(), key.version, key.through_seq as i64, key.budget_bucket as i64, key.compiler_version, brief, *brief_tokens as i64, at])?;
                    // Only its newest few are kept: each hop cuts the
                    // history somewhere else, and an older brief is rarely
                    // asked for again.
                    self.conn
                        .prepare_cached(
                            "DELETE FROM handoff_projections WHERE thread = ?1 AND (version, through_seq, budget_bucket, compiler_version) NOT IN \
                             (SELECT version, through_seq, budget_bucket, compiler_version FROM handoff_projections WHERE thread = ?1 \
                              ORDER BY created_at DESC, through_seq DESC LIMIT ?2)",
                        )?
                        .execute(params![thread.as_str(), PROJECTIONS_KEPT as i64])?;
                }
                Write::LeftSlot { thread, slot, left } => match (slot, left) {
                    (Some(slot), Some(left)) => {
                        self.conn
                            .prepare_cached("INSERT OR REPLACE INTO handoff_left_slots (thread, slot, node, harness, version, through_seq, used_tokens, left_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)")?
                            .execute(params![
                                thread.as_str(),
                                slot,
                                left.node.as_str(),
                                left.harness,
                                left.version,
                                left.through_seq.min(i64::MAX as u64) as i64,
                                left.used_tokens.map(|used| used.min(i64::MAX as u64) as i64),
                                left.left_at
                            ])?;
                    }
                    (Some(slot), None) => {
                        self.conn.prepare_cached("DELETE FROM handoff_left_slots WHERE thread = ?1 AND slot = ?2")?.execute(params![thread.as_str(), slot])?;
                    }
                    (None, _) => {
                        self.conn.prepare_cached("DELETE FROM handoff_left_slots WHERE thread = ?1")?.execute([thread.as_str()])?;
                    }
                },
                Write::Forget(thread) => {
                    // Its kept reply pictures, let go once this is on disk.
                    let kept: Vec<String> = self.conn.prepare_cached("SELECT att_id FROM thread_kept_att WHERE thread = ?1")?.query_map([thread.as_str()], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;
                    wrote.forgot_atts.extend(kept);
                    if let Some(t) = self.forget(thread)? {
                        index.forget(t);
                        self.behind.remove(t);
                        wrote.forgot_t.push(t);
                    }
                    wrote.derived.remove(thread);
                    wrote.asks.push(AskOp::CloseAll(thread.clone()));
                    wrote.forgot.push(thread.clone());
                }
                Write::ForkChunk { dest, rows, finish, upto, .. } => {
                    let copied = self.fork_chunk(dest, rows, finish.as_deref(), *upto, &mut index, &mut wrote)?;
                    wrote.forks.insert(dest.clone(), copied);
                }
                Write::Retention(change) => self.retention_write(change)?,
                Write::RedactRetention { .. } | Write::RewriteTextBlock { .. } | Write::Send { .. } | Write::Flush(_) | Write::Settle(_) => {}
            }
        }
        for derived in wrote.derived.values() {
            self.conn
                .prepare_cached(
                    "UPDATE thread SET node = ?1, last_seq = ?2, last_line = ?3, last_at = ?4, turn_open = ?5, \
                     started_seq = ?6, ended_seq = ?7, outcome = ?8, error = ?9, cut_seq = ?10, \
                     told_seq = MAX(told_seq, ?11), ended_how = ?13, last_line_at = ?14 WHERE id = ?12",
                )?
                .execute(params![
                    derived.node.as_ref().map(|node| node.to_string()),
                    derived.last_seq as i64,
                    derived.last_line,
                    derived.last_at,
                    derived.turn_open as i64,
                    derived.started_seq as i64,
                    derived.ended_seq as i64,
                    derived.outcome.map(outcome_name),
                    derived.error,
                    derived.cut_seq as i64,
                    derived.told_seq as i64,
                    derived.id,
                    ended_how_name(derived.ended_how),
                    derived.last_line_at,
                ])?;
            if derived.compacted {
                self.conn
                    .prepare_cached("UPDATE thread SET opening = '', compacted_seq = MAX(compacted_seq, ?1) WHERE id = ?2")?
                    .execute(params![derived.compacted_seq as i64, derived.id])?;
            }
        }
        wrote.said = index.flush(&self.conn, &self.behind.due)?;
        Ok(wrote)
    }

    fn retention_write(&mut self, change: &RetentionWrite) -> rusqlite::Result<()> {
        match change {
            RetentionWrite::Taint { thread, integration, profile, names, at } => {
                self.conn
                    .prepare_cached(
                        "INSERT INTO thread_retention (thread, integration_id, profile_id, first_at, last_at) VALUES (?1, ?2, ?3, ?4, ?4) \
                         ON CONFLICT (thread, integration_id, profile_id) DO UPDATE SET first_at = MIN(first_at, excluded.first_at), last_at = MAX(last_at, excluded.last_at)",
                    )?
                    .execute(params![thread.as_str(), integration, profile, at])?;
                for name in names {
                    self.conn
                        .prepare_cached(
                            "INSERT INTO thread_retention_tool (thread, integration_id, profile_id, tool_name, at) VALUES (?1, ?2, ?3, ?4, ?5) \
                             ON CONFLICT (thread, integration_id, profile_id, tool_name) DO UPDATE SET at = MIN(at, excluded.at)",
                        )?
                        .execute(params![thread.as_str(), integration, profile, name, at])?;
                }
            }
            RetentionWrite::Clear { thread, as_of, reset_opening } => {
                self.conn
                    .prepare_cached(
                        "INSERT OR IGNORE INTO thread_retention_history (thread, integration_id, profile_id, first_at, cleared_at) \
                         SELECT thread, integration_id, profile_id, first_at, ?2 FROM thread_retention WHERE thread = ?1 AND last_at <= ?2",
                    )?
                    .execute(params![thread.as_str(), as_of])?;
                self.conn.prepare_cached("DELETE FROM thread_retention WHERE thread = ?1 AND last_at <= ?2")?.execute(params![thread.as_str(), as_of])?;
                self.conn.prepare_cached("DELETE FROM thread_session_purge WHERE thread = ?1 AND since <= ?2")?.execute(params![thread.as_str(), as_of])?;
                if *reset_opening {
                    self.conn.prepare_cached("UPDATE thread SET opening = '' WHERE thread = ?1")?.execute([thread.as_str()])?;
                }
            }
            RetentionWrite::Pending(threads, at) => {
                for thread in threads {
                    self.owe_purge(thread, *at)?;
                }
            }
            RetentionWrite::PruneHistory { scope, cleared_before, started_before } => {
                let rows: Vec<(String, String, i64, i64)> = {
                    let mut stmt = self.conn.prepare_cached("SELECT thread, profile_id, cleared_at, first_at FROM thread_retention_history WHERE integration_id = ?1")?;
                    let rows = stmt.query_map([scope.integration_id.as_str()], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?;
                    rows.collect::<rusqlite::Result<_>>()?
                };
                for (thread, profile, cleared_at, first_at) in rows {
                    if scope.takes_profile(&profile) && cleared_before.is_none_or(|before| cleared_at <= before) && started_before.is_none_or(|before| first_at <= before) {
                        self.conn
                            .prepare_cached("DELETE FROM thread_retention_history WHERE thread = ?1 AND integration_id = ?2 AND profile_id = ?3 AND cleared_at = ?4")?
                            .execute(params![thread, scope.integration_id, profile, cleared_at])?;
                    }
                }
            }
            RetentionWrite::Job { id, body: Some(body) } => {
                self.conn.prepare_cached("INSERT OR REPLACE INTO retention_job (id, body) VALUES (?1, ?2)")?.execute(params![id, body])?;
            }
            RetentionWrite::Job { id, body: None } => {
                self.conn.prepare_cached("DELETE FROM retention_job WHERE id = ?1")?.execute([id])?;
            }
            RetentionWrite::Swept { integration, at } => {
                self.conn
                    .prepare_cached("INSERT INTO retention_swept (integration_id, swept_to) VALUES (?1, ?2) ON CONFLICT (integration_id) DO UPDATE SET swept_to = MAX(swept_to, excluded.swept_to)")?
                    .execute(params![integration, at])?;
            }
        }
        Ok(())
    }

    fn owe_purge(&self, thread: &ThreadId, at: Millis) -> rusqlite::Result<()> {
        self.conn
            .prepare_cached("INSERT INTO thread_session_purge (thread, since) VALUES (?1, ?2) ON CONFLICT (thread) DO UPDATE SET since = MAX(since, excluded.since)")?
            .execute(params![thread.as_str(), at])?;
        Ok(())
    }

    /// One run of text said again ([`Write::RewriteTextBlock`]), in a
    /// transaction of its own after every write handed in before it.
    fn write_rewrite(&mut self, rewrite: TextBlockRewrite) -> Result<bool, String> {
        if self.shared.is_forgotten(&rewrite.thread) {
            self.shared.let_go_kept(rewrite.kept_atts);
            return Ok(false);
        }
        let result = (|| -> rusqlite::Result<Rewritten> {
            self.conn.execute_batch("BEGIN IMMEDIATE")?;
            match self.rewrite_block(&rewrite) {
                Ok(done) => {
                    self.conn.execute_batch("COMMIT")?;
                    Ok(done)
                }
                Err(err) => {
                    let _ = self.conn.execute_batch("ROLLBACK");
                    Err(err)
                }
            }
        })();
        let done = result.map_err(|err| {
            self.shared.counts.failed_writes.fetch_add(1, Ordering::Relaxed);
            format!("the transcript store could not write: {err}")
        })?;
        let Rewritten { said, relined, applied } = done;
        if let Some(flushed) = said {
            self.behind.took(flushed);
        }
        // Its last line changed: read again from the next piece on.
        if let Some(said) = relined {
            self.tails.remove(&rewrite.thread);
            if let Some(mem) = self.shared.threads().get_mut(&rewrite.thread) {
                mem.view.last_line = said.line;
                mem.view.last_line_at = said.at;
            }
        }
        Ok(applied)
    }

    /// [`Self::write_rewrite`] inside its transaction. The attachments kept
    /// for the run are the thread's however it goes, so its drop lets them
    /// go; the rest only when every piece to change still says its old
    /// text (none taken back, said otherwise or gone).
    fn rewrite_block(&mut self, rewrite: &TextBlockRewrite) -> rusqlite::Result<Rewritten> {
        let TextBlockRewrite { thread, block, pieces, kept, kept_atts, at } = rewrite;
        let mut done = Rewritten::default();
        for att in kept_atts {
            self.conn
                .prepare_cached("INSERT INTO thread_kept_att (thread, att_id, created_at) VALUES (?1, ?2, ?3) ON CONFLICT(thread, att_id) DO NOTHING")?
                .execute(params![thread.as_str(), att, at])?;
        }
        let found: Option<(i64, i64, String)> = self
            .conn
            .prepare_cached("SELECT id, last_seq, last_line FROM thread WHERE thread = ?1")?
            .query_row([thread.as_str()], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .optional()?;
        let Some((t, thread_last, last_line)) = found else { return Ok(done) };
        // Each piece to change: still text of the run's block, as it was read.
        let mut changes: Vec<(i64, String)> = Vec::with_capacity(pieces.len());
        for (seq, old_text, new_text) in pieces {
            let Ok(seq) = i64::try_from(*seq) else { return Ok(done) };
            let row: Option<(i64, String)> = self.conn.prepare_cached("SELECT block, body FROM piece WHERE t = ?1 AND seq = ?2")?.query_row(params![t, seq], |row| Ok((row.get(0)?, row.get(1)?))).optional()?;
            let Some((of, body)) = row else { return Ok(done) };
            let Ok(body) = serde_json::from_str::<Body>(&body) else { return Ok(done) };
            let as_read = of as u64 == *block && !body.retract && body.turn.is_none() && matches!(&body.entry, Some(EntryBody::Text { text }) if text == old_text);
            if !as_read {
                return Ok(done);
            }
            let entry = Some(EntryBody::Text { text: new_text.clone() });
            let said = serde_json::to_string(&BodyRef { entry: &entry, turn: &None, retract: &false }).map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
            changes.push((seq, said));
        }
        done.applied = true;
        for (path, att) in kept {
            self.conn
                .prepare_cached(
                    "INSERT INTO thread_kept_image (thread, path, att_id, updated_at) VALUES (?1, ?2, ?3, ?4) \
                     ON CONFLICT(thread, path) DO UPDATE SET att_id = excluded.att_id, updated_at = excluded.updated_at \
                     WHERE excluded.updated_at >= thread_kept_image.updated_at",
                )?
                .execute(params![thread.as_str(), path, att, at])?;
        }
        if changes.is_empty() {
            return Ok(done);
        }
        for (seq, body) in &changes {
            self.conn.prepare_cached("UPDATE piece SET body = ?1 WHERE t = ?2 AND seq = ?3")?.execute(params![body, t, seq])?;
        }
        // Its briefs distilled what it said before: made again.
        self.conn.prepare_cached("DELETE FROM handoff_projections WHERE thread = ?1")?.execute([thread.as_str()])?;
        // Memory's entries of it, said again from its pieces as they are now
        // (a thread still being caught up on reads them so itself).
        if !self.behind.contains(t) {
            done.said = self.reindex_text(t, *block, changes.iter().map(|(seq, _)| *seq as u64))?;
        }
        let said = last_line_before(&self.conn, t, (thread_last as u64).saturating_add(1))?;
        if said.line != last_line {
            self.conn.prepare_cached("UPDATE thread SET last_line = ?1, last_line_at = ?2 WHERE id = ?3")?.execute(params![said.line, said.at, t])?;
            done.relined = Some(said);
        }
        Ok(done)
    }

    /// Memory's entries of the text pieces `seqs` of `block` of thread `t`
    /// said again: a block's one entry from all its text pieces as they are
    /// now (its first and last piece, and when each was written, as they
    /// were); a piece of block 0, its own. A block any piece of which was
    /// taken back is left as the index has it.
    fn reindex_text(&self, t: i64, block: u64, seqs: impl Iterator<Item = u64>) -> rusqlite::Result<Option<said::Flushed>> {
        let mut index = said::Indexer::default();
        let mut gone_due: Vec<i64> = Vec::new();
        let mut forget = |conn: &Connection, key: &str| -> rusqlite::Result<()> {
            if let Some(Some(due)) = said::forget_entry(conn, t, key)? {
                gone_due.push(due);
            }
            Ok(())
        };
        if block != 0 {
            let rows: Vec<(i64, Millis, String)> = {
                let mut stmt = self.conn.prepare_cached("SELECT seq, at, body FROM piece WHERE t = ?1 AND block = ?2 ORDER BY seq")?;
                let rows = stmt.query_map(params![t, block as i64], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            let mut texts: Vec<(u64, Millis, EntryBody)> = Vec::new();
            for (seq, at, body) in rows {
                let Ok(body) = serde_json::from_str::<Body>(&body) else { continue };
                if body.retract {
                    return Ok(None);
                }
                if let (Some(entry @ EntryBody::Text { .. }), None) = (body.entry, body.turn) {
                    texts.push((seq as u64, at, entry));
                }
            }
            forget(&self.conn, &format!("b{block}"))?;
            for (seq, at, entry) in &texts {
                index.add(t, *seq, *at, block, Some(entry), None);
            }
            index.closed(t, block);
        } else {
            for seq in seqs {
                let row: Option<(Millis, String)> = self.conn.prepare_cached("SELECT at, body FROM piece WHERE t = ?1 AND seq = ?2")?.query_row(params![t, seq as i64], |row| Ok((row.get(0)?, row.get(1)?))).optional()?;
                let Some((at, body)) = row else { continue };
                let Ok(body) = serde_json::from_str::<Body>(&body) else { continue };
                forget(&self.conn, &format!("s{seq}"))?;
                index.add(t, seq, at, 0, body.entry.as_ref(), None);
            }
        }
        let mut flushed = index.flush(&self.conn, &self.behind.due)?;
        for due in gone_due {
            *flushed.due.entry(due).or_default() -= 1;
        }
        Ok(Some(flushed))
    }

    /// One redaction ([`Write::RedactRetention`]), in a transaction of its
    /// own after every write handed in before it: a node's pieces never
    /// wait in a batch with it. Readers see what it changed once it is on
    /// disk.
    fn write_redaction(&mut self, order: &RetentionOrder) -> Result<RetentionRedacted, String> {
        let result = (|| -> rusqlite::Result<Redacted> {
            self.conn.execute_batch("BEGIN IMMEDIATE")?;
            match self.redact_retention(order) {
                Ok(done) => {
                    self.conn.execute_batch("COMMIT")?;
                    Ok(done)
                }
                Err(err) => {
                    let _ = self.conn.execute_batch("ROLLBACK");
                    Err(err)
                }
            }
        })();
        let (done, flushed, relined) = result.map_err(|err| {
            self.shared.counts.failed_writes.fetch_add(1, Ordering::Relaxed);
            format!("the transcript store could not write: {err}")
        })?;
        self.behind.took(flushed);
        if !relined.is_empty() {
            let mut threads = self.shared.threads();
            for (thread, said) in relined {
                if let Some(mem) = threads.get_mut(&thread) {
                    mem.view.last_line = said.line;
                    mem.view.last_line_at = said.at;
                }
            }
        }
        {
            let mut retention = self.shared.retention();
            for owed in done.purge.iter().filter(|owed| owed.last_at.is_none()) {
                let since = retention.pending.entry(owed.thread.clone()).or_insert(order.at);
                *since = (*since).max(order.at);
            }
            if let Some(job) = &done.job {
                retention.jobs.insert(job.id.clone(), job.clone());
            }
        }
        Ok(done)
    }

    /// Redacts every action `order` matches (written within its span): each
    /// piece of its block keeps its shape and says [`REDACTED_ACTION_LABEL`]
    /// with no output, what it was given and returned is deleted, and so is
    /// Memory's entry of it; each thread it was in loses its handoff briefs
    /// (made again from what is left) and has its last line read again.
    /// An action is one of the integration's by its tool (`mcp:` or
    /// `mcp__` of one of its servers, an `integration_exec` run of it, a
    /// `codemode` run naming one: [`RetentionOrder::matcher`]); by a name a
    /// thread that called it was seen to call it by (a harness that names
    /// tools bare; its server's, whatever its profile is now); a `codemode`
    /// run in such a thread since it did; or a subagent any step of which is
    /// one of those. Then every thread it reaches is owed a session purge,
    /// and the order's job is kept with them. Running it again changes
    /// nothing.
    fn redact_retention(&mut self, order: &RetentionOrder) -> rusqlite::Result<Redacted> {
        let mut done = RetentionRedacted::default();
        let mut flushed = said::Flushed::default();
        let mut relined: Vec<(ThreadId, SaidLine)> = Vec::new();
        let (scope, span) = (&order.scope, order.span);
        // The names each thread called it by, and since when.
        let mut observed: HashMap<i64, Seen> = HashMap::new();
        // For one profile's purge: the servers' names its siblings were
        // seen called by in the same thread, which sibling, since when.
        let mut siblings: Vec<(i64, String, String, String, Millis)> = Vec::new();
        {
            let mut stmt = self.conn.prepare_cached("SELECT t.id, r.thread, r.profile_id, r.tool_name, r.at FROM thread_retention_tool r JOIN thread t ON t.thread = r.thread WHERE r.integration_id = ?1")?;
            let rows = stmt.query_map([scope.integration_id.as_str()], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?, row.get::<_, String>(3)?, row.get::<_, i64>(4)?)))?;
            for row in rows {
                let (t, thread, profile, tool, at) = row?;
                if !scope.takes_profile(&profile) {
                    if tool.starts_with(SEEN_SERVER) {
                        siblings.push((t, thread, profile, tool, at));
                    }
                    continue;
                }
                let seen = observed.entry(t).or_insert_with(|| Seen { since: at, names: HashMap::new() });
                seen.since = seen.since.min(at);
                let name = seen.names.entry(tool).or_insert(SeenName { first: at, after: None, until: None });
                name.first = name.first.min(at);
            }
        }
        // A server's name a sibling was called by too (the bare name, of a
        // profile alone where the thread is, each in its turn). Seen of the
        // sibling later: the sibling's from then on. Seen of it before: this
        // profile's only once the sibling was done with it, by its last call
        // there. When each name was first seen is all that is kept of it, so
        // where the sibling called again since (or when it last did is no
        // longer kept) whose a call by that name is cannot be told: none is
        // taken by it. What is redacted never comes back, so a doubt is the
        // sibling's, the skew too.
        for (t, thread, profile, name, at) in siblings {
            let Some(names) = observed.get_mut(&t).map(|seen| &mut seen.names) else { continue };
            let Some(own) = names.get_mut(&name) else { continue };
            if at > own.first {
                let until = at.saturating_sub(SEEN_SKEW_MS);
                own.until = Some(own.until.map_or(until, |kept| kept.min(until)));
                continue;
            }
            match self.last_called(&thread, &scope.integration_id, &profile)?.map(|last| last.saturating_add(SEEN_SKEW_MS)) {
                Some(done) if done < own.first => own.after = Some(own.after.map_or(done, |kept| kept.max(done))),
                _ => {
                    names.remove(&name);
                }
            }
        }
        // The actions that could be one, through `piece_action_at`: a
        // statement for each shape of span, so the index is always taken.
        let sql = match (span.before, span.after) {
            (None, None) => format!("SELECT t, seq, block, at, body FROM piece WHERE {ACTION_WHERE}"),
            (Some(_), None) => format!("SELECT t, seq, block, at, body FROM piece WHERE {ACTION_WHERE} AND at <= ?1"),
            (None, Some(_)) => format!("SELECT t, seq, block, at, body FROM piece WHERE {ACTION_WHERE} AND at > ?1"),
            (Some(_), Some(_)) => format!("SELECT t, seq, block, at, body FROM piece WHERE {ACTION_WHERE} AND at <= ?1 AND at > ?2"),
        };
        let bounds: Vec<i64> = [span.before, span.after].into_iter().flatten().collect();
        let candidates: Vec<(i64, i64, i64, i64, String)> = {
            let mut stmt = self.conn.prepare_cached(&sql)?;
            let rows = stmt.query_map(rusqlite::params_from_iter(bounds.iter()), |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        // (t, block, seq): a block of 0 is its piece alone.
        let mut matched: Vec<(i64, i64, i64)> = Vec::new();
        // Each thread's earliest matched action.
        let mut since: BTreeMap<i64, Millis> = BTreeMap::new();
        for (t, seq, block, at, body) in candidates {
            let Ok(Body { entry: Some(EntryBody::Action { tool_id, label, output, subagent, .. }), .. }) = serde_json::from_str::<Body>(&body) else { continue };
            if matched.iter().any(|(mt, mb, ms)| *mt == t && *mb == block && (block != 0 || *ms == seq)) {
                continue;
            }
            let tool_id = tool_id.unwrap_or_default();
            // Done before: taken again only for what it left (a detail
            // written after it).
            let hit = if label == REDACTED_ACTION_LABEL && output.is_none() {
                self.has_detail(t, block, seq)? && self.retention_hit(order, &tool_id, subagent.is_some(), observed.get(&t), at, (t, block, seq))?
            } else {
                self.retention_hit(order, &tool_id, subagent.is_some(), observed.get(&t), at, (t, block, seq))?
            };
            if hit {
                matched.push((t, block, seq));
                let first = since.entry(t).or_insert(at);
                *first = (*first).min(at);
            }
        }
        let mut threads: Vec<i64> = Vec::new();
        for (t, block, seq) in matched {
            let pieces: Vec<(i64, String)> = {
                let mut stmt = if block != 0 {
                    self.conn.prepare_cached("SELECT seq, body FROM piece WHERE t = ?1 AND block = ?2")?
                } else {
                    self.conn.prepare_cached("SELECT seq, body FROM piece WHERE t = ?1 AND seq = ?2")?
                };
                let rows = stmt.query_map(params![t, if block != 0 { block } else { seq }], |row| Ok((row.get(0)?, row.get(1)?)))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            let mut changed = false;
            for (seq, body) in pieces {
                let Ok(Body { entry: Some(EntryBody::Action { label, state, output, job, subagent, category, mut tool_id, visibility, integration, mut inner_tools, inner_calls, created_entities }), turn, retract }) = serde_json::from_str::<Body>(&body) else { continue };
                let retitled = tool_id.iter_mut().chain(&mut inner_tools).fold(false, |changed, id| scrub_tool_id(id) | changed);
                // A Code Mode call's steps say what its script touched (their
                // labels and files): redacted with it. Which tools it called,
                // and what it made, stay, as its own tool's name does.
                if label != REDACTED_ACTION_LABEL || output.is_some() || !inner_calls.is_empty() || retitled {
                    let entry = Some(EntryBody::Action { label: REDACTED_ACTION_LABEL.to_owned(), state, output: None, job, subagent, category, tool_id, visibility, integration, inner_tools, inner_calls: Vec::new(), created_entities });
                    let body = serde_json::to_string(&BodyRef { entry: &entry, turn: &turn, retract: &retract }).map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
                    self.conn.prepare_cached("UPDATE piece SET body = ?1 WHERE t = ?2 AND seq = ?3")?.execute(params![body, t, seq])?;
                    done.pieces += 1;
                    changed = true;
                }
                let gone = self.conn.prepare_cached("DELETE FROM detail WHERE t = ?1 AND seq = ?2")?.execute(params![t, seq])?;
                if gone > 0 {
                    done.details += gone as u64;
                    changed = true;
                }
            }
            let key = if block != 0 { format!("x{block}") } else { format!("xs{seq}") };
            if let Some(due) = said::forget_entry(&self.conn, t, &key)? {
                done.said_rows += 1;
                changed = true;
                if let Some(due_t) = due {
                    *flushed.due.entry(due_t).or_default() -= 1;
                }
            }
            if changed {
                done.blocks += 1;
                if !threads.contains(&t) {
                    threads.push(t);
                }
            }
        }
        // Every thread it reaches, each since it first called it: those it
        // matched, and those that called it in their sessions (in a sweep,
        // those that first did by its cut-off). Owed their session purges
        // here, with the redaction, so a purge stopped after it still owes
        // them.
        // A thread whose taint was cleared with its session since (history)
        // is reached for the Assistant's memory of that window alone: its
        // session holds nothing of it, and owes nothing, unless an action of
        // it was matched there now.
        // A matched action always leaves its thread's window open (no
        // `last_at`) and its session owed, though a history window ends after
        // it: it was still unredacted until now, and a session begun since the
        // clear may have been given it again from the transcript (a fork, a
        // carry-over to another host or sandbox, a handoff to another harness,
        // a version's edit, a rotation's brief), none of which taints the
        // thread anew. The clear says what one session held, never what the
        // next was given.
        let mut reach: BTreeMap<ThreadId, RetentionThread> = BTreeMap::new();
        for (t, at) in since {
            let name: Option<String> = self.conn.prepare_cached("SELECT thread FROM thread WHERE id = ?1")?.query_row([t], |row| row.get(0)).optional()?;
            if let Some(thread) = name.and_then(|name| ThreadId::parse(&name).ok()) {
                let found = RetentionThread { thread: thread.clone(), first_at: at, last_at: None };
                match reach.get_mut(&thread) {
                    Some(kept) => widen(kept, &found),
                    None => {
                        reach.insert(thread, found);
                    }
                }
            }
        }
        for tainted in tainted_in(&self.shared.retention(), scope, span.before) {
            match reach.get_mut(&tainted.thread) {
                Some(kept) => widen(kept, &tainted),
                None => {
                    reach.insert(tainted.thread.clone(), tainted);
                }
            }
        }
        reach.retain(|thread, _| !self.shared.is_forgotten(thread));
        // The agent's own words in every thread it reaches, within the
        // window it reached it (never before it first called it): what it
        // said there may quote what it was given.
        let mut reached_at: Vec<(i64, &RetentionThread)> = Vec::with_capacity(reach.len());
        for reached in reach.values() {
            let t: Option<i64> = self.conn.prepare_cached("SELECT id FROM thread WHERE thread = ?1")?.query_row([reached.thread.as_str()], |row| row.get(0)).optional()?;
            if let Some(t) = t {
                reached_at.push((t, reached));
            }
        }
        // What the agent gave its other tools there, every thread's at once.
        let windows: HashMap<i64, (Millis, Option<Millis>)> = reached_at.iter().filter_map(|(t, reached)| Some((*t, words_window(reached, span)?))).collect();
        let (scrubbed_in, action_rows) = self.scrub_actions(&windows, &mut flushed)?;
        done.said_rows += action_rows;
        for (t, reached) in reached_at {
            let (texts, pieces, said_rows) = self.redact_words(t, reached, span, &mut flushed)?;
            let scrubbed = scrubbed_in.get(&t).copied().unwrap_or(0);
            done.actions_scrubbed += scrubbed;
            if texts > 0 || scrubbed > 0 {
                done.texts += texts;
                done.text_pieces += pieces;
                done.said_rows += said_rows;
                if !threads.contains(&t) {
                    threads.push(t);
                }
            }
        }
        for t in threads {
            let Some(thread) = self
                .conn
                .prepare_cached("SELECT thread, last_seq, last_line FROM thread WHERE id = ?1")?
                .query_row([t], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?, row.get::<_, String>(2)?)))
                .optional()?
            else {
                continue;
            };
            let (name, last_seq, last_line) = thread;
            self.conn.prepare_cached("DELETE FROM handoff_projections WHERE thread = ?1")?.execute([&name])?;
            let said = last_line_before(&self.conn, t, (last_seq as u64).saturating_add(1))?;
            let Ok(thread) = ThreadId::parse(&name) else { continue };
            if said.line != last_line {
                self.conn.prepare_cached("UPDATE thread SET last_line = ?1, last_line_at = ?2 WHERE id = ?3")?.execute(params![said.line, said.at, t])?;
                relined.push((thread.clone(), said));
            }
            done.threads.push(thread);
        }
        for reached in reach.values().filter(|reached| reached.last_at.is_none()) {
            self.owe_purge(&reached.thread, order.at)?;
        }
        done.purge = reach.into_values().collect();
        if let Some(job) = &order.job {
            let mut job = job.clone();
            for owed in &done.purge {
                match job.threads.iter_mut().find(|kept| kept.thread == owed.thread) {
                    Some(kept) => widen(kept, owed),
                    None => job.threads.push(owed.clone()),
                }
            }
            job.done.transcripts = true;
            let body = serde_json::to_string(&job).map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
            self.conn.prepare_cached("INSERT OR REPLACE INTO retention_job (id, body) VALUES (?1, ?2)")?.execute(params![job.id, body])?;
            done.job = Some(job);
        }
        Ok((done, flushed, relined))
    }

    /// Every other action of each thread in `windows` within its window
    /// ([`words_window`], [`Self::redact_words`]'s): what the agent gave a
    /// tool there (an ask's brief, a task's body, a page's words) may quote
    /// what the integration gave it, as its words may. Each keeps what it
    /// was and loses its words ([`scrub_action`]): its piece's label said
    /// again from what it is ([`scrubbed_label`]), its output, its
    /// subagent's task and latest call, its Code Mode steps' labels and
    /// files ([`scrub_step`]), and what is kept beside it.
    /// Memory's entry of one whose label changed goes. An action of the
    /// integration's own, redacted whole already (its detail deleted), is
    /// left as it is. Running it again changes nothing: how many actions it
    /// changed in each thread, and Memory's rows deleted.
    fn scrub_actions(&self, windows: &HashMap<i64, (Millis, Option<Millis>)>, flushed: &mut said::Flushed) -> rusqlite::Result<(HashMap<i64, u64>, u64)> {
        // One read of every window's actions, through `piece_action_at` (its
        // whole `WHERE` said): from the earliest window's start to the
        // latest's end (none: to now), each piece then held to its own
        // thread's window here.
        let Some(from) = windows.values().map(|(from, _)| *from).min() else { return Ok((HashMap::new(), 0)) };
        let to = windows.values().try_fold(Millis::MIN, |most, (_, to)| to.map(|to| most.max(to)));
        let rows: Vec<(i64, i64, i64, String)> = {
            let within = |t: i64, at: Millis| windows.get(&t).is_some_and(|(from, to)| at >= *from && to.is_none_or(|to| at <= to));
            let row = |row: &rusqlite::Row<'_>| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?, row.get::<_, i64>(3)?, row.get::<_, String>(4)?));
            let mut stmt = match to {
                Some(_) => self.conn.prepare_cached(&format!("SELECT t, at, seq, block, body FROM piece WHERE {ACTION_WHERE} AND at >= ?1 AND at <= ?2 ORDER BY t, seq"))?,
                None => self.conn.prepare_cached(&format!("SELECT t, at, seq, block, body FROM piece WHERE {ACTION_WHERE} AND at >= ?1 ORDER BY t, seq"))?,
            };
            let found = match to {
                Some(to) => stmt.query_map(params![from, to], row)?.collect::<rusqlite::Result<Vec<_>>>()?,
                None => stmt.query_map(params![from], row)?.collect::<rusqlite::Result<Vec<_>>>()?,
            };
            found.into_iter().filter(|(t, at, ..)| within(*t, *at)).map(|(t, _, seq, block, body)| (t, seq, block, body)).collect()
        };
        // Each action's Memory key, with whether its label changed; and
        // the actions (by key) any of whose pieces or details changed.
        let mut relabeled: HashMap<(i64, String), bool> = HashMap::new();
        let mut changed_actions: HashSet<(i64, String)> = HashSet::new();
        for (t, seq, block, body) in rows {
            let Ok(Body { mut entry, turn, retract }) = serde_json::from_str::<Body>(&body) else { continue };
            let Some(EntryBody::Action { label, output, subagent, tool_id, category, inner_tools, inner_calls, .. }) = entry.as_mut() else { continue };
            // What it was given is read by the tool it was called by.
            let called = tool_id.clone().unwrap_or_default();
            // A tool's id that is a title's words says `unknown`: first, as
            // the label is said from it.
            let retitled = tool_id.iter_mut().chain(inner_tools).fold(false, |changed, id| scrub_tool_id(id) | changed);
            // The integration's own, redacted whole: its detail is gone.
            // One redacted before its steps were still has them: they are
            // scrubbed, and it still says it was redacted.
            let whole = label.as_str() == REDACTED_ACTION_LABEL && output.is_none();
            if whole && inner_calls.is_empty() && !retitled {
                continue;
            }
            let key = if block != 0 { format!("x{block}") } else { format!("xs{seq}") };
            let tool = tool_id.clone().unwrap_or_default();
            let now = if whole { label.clone() } else { scrubbed_label(subagent.is_some(), *category, &tool) };
            // Memory's entry of it says its label and its tool's id.
            let label_changed = now != *label || retitled;
            let mut piece_changed = label_changed;
            if label_changed {
                *label = now;
            }
            if output.take().is_some() {
                piece_changed = true;
            }
            if let Some(run) = subagent.as_mut() {
                piece_changed |= scrub_run(run);
            }
            for step in inner_calls.iter_mut() {
                piece_changed |= scrub_tool_id(&mut step.tool_id);
                piece_changed |= scrub_step(&mut step.label, &mut step.path, step.category, &step.tool_id);
            }
            if piece_changed {
                let body = serde_json::to_string(&BodyRef { entry: &entry, turn: &turn, retract: &retract }).map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
                self.conn.prepare_cached("UPDATE piece SET body = ?1 WHERE t = ?2 AND seq = ?3")?.execute(params![body, t, seq])?;
                changed_actions.insert((t, key.clone()));
            }
            let beside: Option<String> = self.conn.prepare_cached("SELECT body FROM detail WHERE t = ?1 AND seq = ?2")?.query_row(params![t, seq], |row| row.get(0)).optional()?;
            if let Some(beside) = beside {
                if let Ok(Beside { detail: Some(mut detail), ask }) = serde_json::from_str::<Beside>(&beside) {
                    if scrub_action(&mut detail, &called) {
                        let detail = Some(detail);
                        let body = serde_json::to_string(&BesideRef { detail: &detail, ask: &ask }).map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
                        self.conn.prepare_cached("UPDATE detail SET body = ?1 WHERE t = ?2 AND seq = ?3")?.execute(params![body, t, seq])?;
                        changed_actions.insert((t, key.clone()));
                    }
                }
            }
            *relabeled.entry((t, key)).or_default() |= label_changed;
        }
        let mut said_rows = 0u64;
        for ((t, key), changed) in relabeled {
            if !changed {
                continue;
            }
            if let Some(due) = said::forget_entry(&self.conn, t, &key)? {
                said_rows += 1;
                if let Some(due_t) = due {
                    *flushed.due.entry(due_t).or_default() -= 1;
                }
            }
        }
        let mut scrubbed: HashMap<i64, u64> = HashMap::new();
        for (t, _) in changed_actions {
            *scrubbed.entry(t).or_default() += 1;
        }
        Ok((scrubbed, said_rows))
    }

    /// The agent's own words in thread `t` within the window `reached`
    /// reached it ([`Self::redact_retention`]): from when it first called
    /// it (never before), to when its taint was cleared (`last_at`) and to
    /// the span's cut-off, after the span's start. A block streamed in many
    /// pieces says [`REDACTED_RECORD_TEXT`] once, in its first piece there,
    /// and nothing in the rest; a piece alone says it. A compaction's
    /// summary and what a handoff carried and left out are scrubbed so too.
    /// Memory's entry of each goes. Running it again changes nothing: how
    /// many entries it changed, their pieces rewritten, and Memory's rows
    /// deleted.
    fn redact_words(&self, t: i64, reached: &RetentionThread, span: RetentionSpan, flushed: &mut said::Flushed) -> rusqlite::Result<(u64, u64, u64)> {
        let Some((from, to)) = words_window(reached, span) else { return Ok((0, 0, 0)) };
        let rows: Vec<(i64, i64, String)> = {
            // Read by thread and time through `piece_words_at` where the
            // store has it (its whole `WHERE` said, so SQLite takes it).
            let mut stmt = match to {
                Some(_) => self.conn.prepare_cached(&format!("SELECT seq, block, body FROM piece WHERE t = ?1 AND at >= ?2 AND at <= ?3 AND {WORDS_WHERE} ORDER BY seq"))?,
                None => self.conn.prepare_cached(&format!("SELECT seq, block, body FROM piece WHERE t = ?1 AND at >= ?2 AND {WORDS_WHERE} ORDER BY seq"))?,
            };
            match to {
                Some(to) => stmt.query_map(params![t, from, to], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?,
                None => stmt.query_map(params![t, from], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?,
            }
        };
        let scrub = |lines: &[String]| if lines.is_empty() { Vec::new() } else { vec![REDACTED_RECORD_TEXT.to_owned()] };
        // Each entry's key in Memory, with whether any of its pieces changed.
        let mut keys: Vec<(String, bool)> = Vec::new();
        // The blocks whose first piece in the window was read: the rest of
        // each says nothing. Thinking's blocks apart from the words': one
        // block id never stands for both.
        let mut opened: HashSet<i64> = HashSet::new();
        let mut thought: HashSet<i64> = HashSet::new();
        // Thinking has no entry in Memory: each block (or piece alone) of
        // it that changed counts once.
        let mut thoughts_changed: HashSet<(i64, i64)> = HashSet::new();
        let mut pieces = 0u64;
        // Memory keys a compaction or handoff marker by its block (or its
        // piece alone), as it does a note.
        let marker = |block: i64, seq: i64| if block != 0 { format!("m{block}") } else { format!("ms{seq}") };
        for (seq, block, body) in rows {
            let Ok(Body { mut entry, turn, retract }) = serde_json::from_str::<Body>(&body) else { continue };
            let (key, changed) = match entry.as_mut() {
                Some(EntryBody::Text { text }) => {
                    let first = block == 0 || opened.insert(block);
                    let words = if first { REDACTED_RECORD_TEXT } else { "" };
                    let key = if block != 0 { format!("b{block}") } else { format!("s{seq}") };
                    let changed = text.as_str() != words;
                    if changed {
                        *text = words.to_owned();
                    }
                    (key, changed)
                }
                Some(EntryBody::Thinking { text }) => {
                    let first = block == 0 || thought.insert(block);
                    let words = if first { REDACTED_RECORD_TEXT } else { "" };
                    if text.as_str() != words {
                        *text = words.to_owned();
                        let body = serde_json::to_string(&BodyRef { entry: &entry, turn: &turn, retract: &retract }).map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
                        self.conn.prepare_cached("UPDATE piece SET body = ?1 WHERE t = ?2 AND seq = ?3")?.execute(params![body, t, seq])?;
                        pieces += 1;
                        thoughts_changed.insert(if block != 0 { (block, 0) } else { (0, seq) });
                    }
                    continue;
                }
                Some(EntryBody::Compaction { summary, .. }) => {
                    let changed = summary.as_str() != REDACTED_RECORD_TEXT;
                    if changed {
                        *summary = REDACTED_RECORD_TEXT.to_owned();
                    }
                    (marker(block, seq), changed)
                }
                Some(EntryBody::Handoff { carried, left_out, .. }) => {
                    let (now_carried, now_left) = (scrub(carried), scrub(left_out));
                    let changed = now_carried != *carried || now_left != *left_out;
                    if changed {
                        *carried = now_carried;
                        *left_out = now_left;
                    }
                    (marker(block, seq), changed)
                }
                _ => continue,
            };
            if changed {
                let body = serde_json::to_string(&BodyRef { entry: &entry, turn: &turn, retract: &retract }).map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
                self.conn.prepare_cached("UPDATE piece SET body = ?1 WHERE t = ?2 AND seq = ?3")?.execute(params![body, t, seq])?;
                pieces += 1;
            }
            match keys.iter_mut().find(|(kept, _)| *kept == key) {
                Some((_, any)) => *any |= changed,
                None => keys.push((key, changed)),
            }
        }
        let (mut entries, mut said_rows) = (thoughts_changed.len() as u64, 0u64);
        for (key, changed) in keys {
            let mut gone = false;
            if let Some(due) = said::forget_entry(&self.conn, t, &key)? {
                said_rows += 1;
                gone = true;
                if let Some(due_t) = due {
                    *flushed.due.entry(due_t).or_default() -= 1;
                }
            }
            if changed || gone {
                entries += 1;
            }
        }
        Ok((entries, pieces, said_rows))
    }

    /// When `thread` last called `integration` as `profile`, or no earlier
    /// than that (when a session that did was cleared); none where neither
    /// is kept any more.
    fn last_called(&self, thread: &str, integration: &str, profile: &str) -> rusqlite::Result<Option<Millis>> {
        self.conn
            .prepare_cached(
                "SELECT MAX(at) FROM (SELECT last_at AS at FROM thread_retention WHERE thread = ?1 AND integration_id = ?2 AND profile_id = ?3 \
                 UNION ALL SELECT cleared_at FROM thread_retention_history WHERE thread = ?1 AND integration_id = ?2 AND profile_id = ?3)",
            )?
            .query_row([thread, integration, profile], |row| row.get(0))
    }

    /// When the action of block `block` (or, in no block, a piece at `at`)
    /// of thread `t` began: its first piece's time.
    fn action_began(&self, t: i64, block: i64, at: Millis) -> rusqlite::Result<Millis> {
        if block == 0 {
            return Ok(at);
        }
        let first: Option<Millis> = self.conn.prepare_cached("SELECT MIN(at) FROM piece WHERE t = ?1 AND block = ?2")?.query_row([t, block], |row| row.get(0))?;
        Ok(first.unwrap_or(at))
    }

    /// Whether one action is a call of `order`'s integration
    /// ([`Self::redact_retention`]): `seen`, the names its thread called it
    /// by and since when.
    fn retention_hit(&self, order: &RetentionOrder, tool_id: &str, subagent: bool, seen: Option<&Seen>, at: Millis, (t, block, seq): (i64, i64, i64)) -> rusqlite::Result<bool> {
        // A name the thread was seen calling it by, from when it was first
        // seen (a node's clock leads the hub's by a little): a tool's bare
        // name, never one that says what it is (Pill's own), which is
        // matched by what it is; or its server's (its profile gone or
        // renamed since). `began`: a subagent's step's own time. By a name a
        // sibling had before, an action is told by when it began: a long
        // call of the sibling's may end once the name is this profile's.
        let called = |tool: &str, began: Option<Millis>, at: Millis| -> rusqlite::Result<bool> {
            let Some(name) = seen.and_then(|seen| seen.named(tool)) else { return Ok(false) };
            let at = match (name.after, began) {
                (None, _) => at,
                (Some(_), Some(began)) => began,
                (Some(_), None) => self.action_began(t, block, at)?,
            };
            Ok(name.takes(at))
        };
        if called(tool_id, None, at)? {
            return Ok(true);
        }
        let given = subagent || matches!(tool_id, "integration_exec" | "agent") || script_tool(tool_id) || pill_proto::tool_run::is_run(tool_id);
        if !given {
            return Ok(!tool_id.is_empty() && (order.matcher)(tool_id, None));
        }
        let detail = self.action_detail_of(t, block, seq)?;
        let input = detail.as_ref().and_then(|detail| detail.input.as_ref());
        if !tool_id.is_empty() && (order.matcher)(tool_id, input) {
            return Ok(true);
        }
        // A Code Mode run (any harness's) in a thread that called it, since
        // it did: what its script reached is not said in its name. A run
        // begun before is taken by its closing piece, which says when it
        // ended, so no step of one needs matching by a name seen.
        if pill_proto::transcript::is_code_mode_call(tool_id, input) && seen.is_some_and(|seen| at.saturating_add(SEEN_SKEW_MS) >= seen.since) {
            return Ok(true);
        }
        // A Code Mode run any step of which called it.
        if detail.as_ref().is_some_and(|detail| detail.code_mode_calls.iter().any(|call| (order.matcher)(&call.tool_id, call.input.as_ref()) || order.scope.takes_unread(&call.tool_id, call.input.as_ref(), call.integration.as_deref()))) {
            return Ok(true);
        }
        // A subagent any step of which called it.
        for item in detail.iter().flat_map(|detail| &detail.subagent_trace) {
            let tool = item.tool.as_deref().unwrap_or_default().trim();
            if !tool.is_empty() && ((order.matcher)(tool, item.input.as_ref()) || order.scope.takes_unread(tool, item.input.as_ref(), item.integration.as_deref()) || called(tool, Some(item.at), item.at.max(at))?) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// What an action of block `block` (or, in no block, piece `seq`) of
    /// thread `t` was given and did, as the newest piece of it that says.
    /// A Code Mode call's steps come whole on its closing piece alone, never
    /// on its first (which holds what it was given): the newest piece's
    /// steps are put with what it was given.
    fn action_detail_of(&self, t: i64, block: i64, seq: i64) -> rusqlite::Result<Option<ActionDetail>> {
        let mut stmt = if block != 0 {
            self.conn.prepare_cached("SELECT d.body FROM piece p JOIN detail d ON d.t = p.t AND d.seq = p.seq WHERE p.t = ?1 AND p.block = ?2 ORDER BY p.seq DESC")?
        } else {
            self.conn.prepare_cached("SELECT body FROM detail WHERE t = ?1 AND seq = ?2")?
        };
        let mut rows = stmt.query(params![t, if block != 0 { block } else { seq }])?;
        let mut newest: Option<ActionDetail> = None;
        let mut steps: Option<Vec<pill_proto::wire::CodeModeCallDetail>> = None;
        while let Some(row) = rows.next()? {
            let body: String = row.get(0)?;
            let Some(mut detail) = serde_json::from_str::<DetailOnly>(&body).ok().and_then(|kept| kept.detail) else { continue };
            if steps.is_none() && !detail.code_mode_calls.is_empty() {
                steps = Some(detail.code_mode_calls.clone());
            }
            if detail.input.is_some() || !detail.subagent_trace.is_empty() {
                if detail.code_mode_calls.is_empty() {
                    if let Some(steps) = steps {
                        detail.code_mode_calls = steps;
                    }
                }
                return Ok(Some(detail));
            }
            newest.get_or_insert(detail);
        }
        Ok(newest)
    }

    fn has_detail(&self, t: i64, block: i64, seq: i64) -> rusqlite::Result<bool> {
        let mut stmt = if block != 0 {
            self.conn.prepare_cached("SELECT 1 FROM piece p JOIN detail d ON d.t = p.t AND d.seq = p.seq WHERE p.t = ?1 AND p.block = ?2 LIMIT 1")?
        } else {
            self.conn.prepare_cached("SELECT 1 FROM detail WHERE t = ?1 AND seq = ?2")?
        };
        Ok(stmt.query_row(params![t, if block != 0 { block } else { seq }], |_| Ok(())).optional()?.is_some())
    }

    fn write(&mut self, batch: Vec<Write>, started: Instant) {
        // A retention redaction is written apart, after the rest: in a
        // transaction of its own, never in the hot batch of pieces.
        // So is a block of text said again in place.
        let (apart, batch): (Vec<Write>, Vec<Write>) = batch.into_iter().partition(|write| matches!(write, Write::RedactRetention { .. } | Write::RewriteTextBlock { .. }));
        if !batch.is_empty() {
            self.write_batch(batch, started);
        }
        for write in apart {
            match write {
                Write::RedactRetention { order, done } => {
                    let _ = done.send(self.write_redaction(&order));
                }
                Write::RewriteTextBlock { rewrite, done } => {
                    let _ = done.send(self.write_rewrite(*rewrite));
                }
                _ => {}
            }
        }
    }

    fn write_batch(&mut self, batch: Vec<Write>, started: Instant) {
        // The threads this write drops are kept as dropped first, whether
        // or not it lands: a hub that starts again drops them once more.
        self.keep_forgotten(&batch);
        let result = (|| -> rusqlite::Result<Wrote> {
            self.conn.execute_batch("BEGIN IMMEDIATE")?;
            match self.put(&batch) {
                Ok(wrote) => {
                    self.conn.execute_batch("COMMIT")?;
                    Ok(wrote)
                }
                Err(err) => {
                    let _ = self.conn.execute_batch("ROLLBACK");
                    Err(err)
                }
            }
        })();
        let counts = &self.shared.counts;
        let mut forks: HashMap<ThreadId, Result<ForkCopyStats, String>> = HashMap::new();
        match result {
            Ok(mut wrote) => {
                forks = std::mem::take(&mut wrote.forks);
                // Memory's long entries due, as the write left them: those
                // it had no room to settle are settled between writes.
                self.behind.took(std::mem::take(&mut wrote.said));
                for t in std::mem::take(&mut wrote.forgot_t) {
                    self.behind.forget(t);
                }
                // Only now do readers see the pieces as held, nodes hear
                // that they may drop them, and the runner hear of a turn's
                // start or end.
                {
                    let mut threads = self.shared.threads();
                    for (thread, derived) in &wrote.derived {
                        // Dropped while the write was under way: its own
                        // drop takes what this wrote of it off disk.
                        if self.shared.is_forgotten(thread) {
                            continue;
                        }
                        let view = &mut threads.entry(thread.clone()).or_default().view;
                        view.last_seq = view.last_seq.max(derived.last_seq);
                        view.last_line = derived.last_line.clone();
                        view.last_at = derived.last_at;
                        view.last_line_at = derived.last_line_at;
                        view.idle_turn = derived.idle_turn;
                        view.turn_open = derived.turn_open;
                        view.started_seq = derived.started_seq;
                        view.ended_seq = derived.ended_seq;
                        view.told_seq = view.told_seq.max(derived.told_seq);
                        view.outcome = derived.outcome;
                        view.error = derived.error.clone();
                        view.ended_how = derived.ended_how;
                        view.reply_block = derived.reply_block;
                        view.moved = derived.moved;
                        if derived.cut_ended {
                            view.cut_seq = 0;
                        }
                        // Compacted: the next turn is sent the whole opening,
                        // unless the opening held was sent after it.
                        view.compacted_seq = view.compacted_seq.max(derived.compacted_seq);
                        if view.opening_at < derived.compacted_seq {
                            view.opening.clear();
                            view.opening_at = 0;
                        }
                        if view.node.is_none() {
                            view.node = derived.node.clone();
                        }
                    }
                }
                for (node, threads) in wrote.acks {
                    for (thread, seq) in threads {
                        // Beside the node's bounded queue: one commit may
                        // acknowledge more threads than it holds.
                        self.outbox.ack(&node, thread, seq);
                    }
                }
                {
                    let mut asks = self.shared.asks();
                    for op in wrote.asks {
                        match op {
                            AskOp::Open(ask, open) => {
                                asks.insert(ask, open);
                            }
                            AskOp::Close(ask) => {
                                asks.remove(&ask);
                            }
                            AskOp::CloseAll(thread) => asks.retain(|_, open| open.thread != thread),
                        }
                    }
                }
                // A fork's thread goes on from the last piece copied: the
                // first its node sends follows it, and its first turn is
                // owed the conversation.
                {
                    let mut threads = self.shared.threads();
                    for thread in &wrote.forked {
                        if let Some(mem) = threads.get_mut(thread) {
                            mem.taken = mem.taken.max(mem.view.last_seq);
                            mem.view.fork_carry = true;
                        }
                    }
                }
                // And holds, or keeps as history, the retention taint it
                // carries from its source.
                if !wrote.fork_taints.is_empty() {
                    let mut retention = self.shared.retention();
                    for carried in wrote.fork_taints {
                        if self.shared.is_forgotten(&carried.thread) {
                            continue;
                        }
                        if !carried.held.is_empty() {
                            let taints = retention.taints.entry(carried.thread.clone()).or_default();
                            for t in carried.held {
                                merge_held(taints, t);
                            }
                        }
                        if !carried.cleared.is_empty() {
                            let history = retention.history.entry(carried.thread).or_default();
                            for t in carried.cleared {
                                merge_cleared(history, t);
                            }
                        }
                    }
                }
                // Anything of a dropped thread taken back into memory while
                // the write was under way goes too.
                for thread in &wrote.forgot {
                    self.shared.let_go(thread);
                }
                self.shared.let_go_kept(std::mem::take(&mut wrote.forgot_atts));
                for msg in wrote.tell {
                    let _ = self.marks.send(msg);
                }
                // The counts are of writes that held pieces.
                if wrote.pieces > 0 {
                    let took = started.elapsed().as_micros() as u64;
                    counts.written.fetch_add(wrote.pieces, Ordering::Relaxed);
                    counts.writes.fetch_add(1, Ordering::Relaxed);
                    counts.last_write_us.store(took, Ordering::Relaxed);
                    counts.longest_write_us.fetch_max(took, Ordering::Relaxed);
                    counts.largest_write.fetch_max(wrote.pieces, Ordering::Relaxed);
                }
            }
            Err(err) => {
                // Nothing of this write is held. Forget that its pieces were
                // taken and drop the nodes that sent them, so that each
                // sends again from what the hub does hold.
                counts.failed_writes.fetch_add(1, Ordering::Relaxed);
                eprintln!("pill-hub: the transcript store could not write: {err}");
                // Dropped transcripts this write held stay on disk, out of
                // every reader's sight here (the threads stay forgotten),
                // until the hub next starts and drops them again: from
                // `transcripts.forgotten` ([`forgotten_path`], kept before
                // this write was tried) as well as the record. Not handed
                // in again: a disk that is full would only fail them over
                // and over.
                let forgets = batch.iter().filter(|write| matches!(write, Write::Forget(_))).count();
                if forgets > 0 {
                    eprintln!("pill-hub: {forgets} dropped transcripts stay on disk until the hub starts again");
                }
                self.ids.clear();
                let mut nodes = Vec::new();
                {
                    let mut threads = self.shared.threads();
                    for write in &batch {
                        if let Write::Piece { node, piece, .. } = write {
                            if let Some(mem) = threads.get_mut(&piece.thread) {
                                mem.taken = mem.view.last_seq;
                            }
                            if !nodes.contains(node) {
                                nodes.push(node.clone());
                            }
                        }
                    }
                }
                for node in nodes {
                    self.outbox.drop_node(&node, "the hub could not write what this node sent");
                }
            }
        }
        // What waited on this write: callers, and frames for nodes, which
        // go out in the order they were handed in.
        for write in batch {
            match write {
                Write::Meta { done: Some(done), .. } | Write::Flush(done) => {
                    let _ = done.send(());
                }
                Write::Send { node, on, frame } => {
                    match on {
                        Some(conn) => self.outbox.send_text_on(&node, conn, frame),
                        None => self.outbox.send_text(&node, frame),
                    };
                }
                Write::ForkChunk { dest, done: Some(done), .. } => {
                    let copied = forks.remove(&dest).unwrap_or_else(|| Err("the transcript store could not write the copy".to_owned()));
                    let _ = done.send(copied);
                }
                Write::Settle(done) if self.behind.is_empty() || self.retry_at.is_some() => {
                    let _ = done.send(());
                }
                Write::Settle(done) => self.settles.push(done),
                _ => {}
            }
        }
    }
}

/// The first piece of the turn of thread `t` that ended at piece `to`:
/// back from `to` to its start mark, or past the end of the turn before.
/// Marks alone are read (`"turn":` in a body), so a long turn costs one
/// pass of the index.
fn turn_start(conn: &Connection, t: i64, to: u64) -> rusqlite::Result<u64> {
    let mut stmt = conn.prepare_cached("SELECT seq, body FROM piece WHERE t = ?1 AND seq < ?2 AND body LIKE '%\"turn\":%' ORDER BY seq DESC")?;
    let mut rows = stmt.query(params![t, to.min(i64::MAX as u64) as i64])?;
    while let Some(row) = rows.next()? {
        let (seq, body): (i64, String) = (row.get(0)?, row.get(1)?);
        let Ok(body) = serde_json::from_str::<Body>(&body) else { continue };
        match body.turn {
            Some(TurnMark::Started { .. }) => return Ok(seq as u64),
            Some(TurnMark::Ended { .. }) => return Ok(seq as u64 + 1),
            _ => {}
        }
    }
    Ok(0)
}

/// [`Transcripts::turn_text_blocks`]: the turn's pieces alone, from its
/// start to `to`; each run of one block's text pieces numbered one after
/// another, as every reader joins them (`pill_proto::client::Piece::join`),
/// and of block 0 one piece alone.
fn read_turn_text_blocks(conn: &Connection, thread: &ThreadId, to: u64) -> rusqlite::Result<Vec<TurnTextBlock>> {
    let Some(t): Option<i64> = conn.prepare_cached("SELECT id FROM thread WHERE thread = ?1")?.query_row([thread.as_str()], |row| row.get(0)).optional()? else {
        return Ok(Vec::new());
    };
    let from = turn_start(conn, t, to)?;
    let mut runs: Vec<TurnTextBlock> = Vec::new();
    let mut last: Option<u64> = None;
    let mut stmt = conn.prepare_cached("SELECT seq, block, body FROM piece WHERE t = ?1 AND seq >= ?2 AND seq <= ?3 ORDER BY seq")?;
    let mut rows = stmt.query(params![t, from.min(i64::MAX as u64) as i64, to.min(i64::MAX as u64) as i64])?;
    while let Some(row) = rows.next()? {
        let (seq, block, body): (i64, i64, String) = (row.get(0)?, row.get(1)?, row.get(2)?);
        let (seq, block) = (seq as u64, block as u64);
        let text = match serde_json::from_str::<Body>(&body) {
            Ok(Body { entry: Some(EntryBody::Text { text }), turn: None, retract: false }) => text,
            // Anything else ends the run it follows.
            _ => {
                last = None;
                continue;
            }
        };
        let piece = TextPiece { seq, text };
        match runs.last_mut() {
            Some(run) if block != 0 && run.block == block && last.is_some_and(|before| before + 1 == seq) => run.pieces.push(piece),
            _ => runs.push(TurnTextBlock { block, pieces: vec![piece] }),
        }
        last = Some(seq);
    }
    Ok(runs)
}

/// Fills a store with threads that each ran one turn, for measuring a hub
/// that starts with a great deal on disk. Not safe against power loss, and
/// only for a store nothing else has open.
pub fn seed(path: &Path, node: &NodeId, threads: &[ThreadId], pieces_each: u64, at: Millis) -> Result<u64, String> {
    let conn = open_for_writing(path)?;
    conn.execute_batch("PRAGMA synchronous = OFF;").map_err(|err| err.to_string())?;
    let member: pill_proto::MemberId = pill_proto::IdGen::new().id(at);
    let piece_body = |entry: Option<EntryBody>, turn: Option<TurnMark>| -> String {
        serde_json::to_string(&BodyRef { entry: &entry, turn: &turn, retract: &false }).unwrap_or_default()
    };
    let message = piece_body(Some(EntryBody::Message { from: MessageFrom::Member { member }, text: "Say where things stand.".into(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None }), None);
    let started = piece_body(None, Some(TurnMark::Started { harness: None, model: None, member: false, grant: None }));
    let ended = piece_body(None, Some(TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false }));
    let text = piece_body(Some(EntryBody::Text { text: "a few words of an answer that goes on, ".into() }), None);
    let pieces_each = pieces_each.max(4);
    let mut written = 0u64;
    for chunk in threads.chunks(50) {
        conn.execute_batch("BEGIN").map_err(|err| err.to_string())?;
        for thread in chunk {
            conn.prepare_cached(
                "INSERT INTO thread (thread, node, created, last_seq, last_line, last_at, turn_open, started_seq, ended_seq, outcome, live, told_seq) \
                 VALUES (?, ?, 1, ?, 'a few words of an answer that goes on,', ?, 0, 2, ?5, 'completed', 'asleep', ?5)",
            )
            .and_then(|mut stmt| stmt.execute(params![thread.as_str(), node.as_str(), pieces_each as i64, at, pieces_each as i64]))
            .map_err(|err| err.to_string())?;
            let id = conn.last_insert_rowid();
            let mut insert = conn
                .prepare_cached("INSERT INTO piece (t, seq, at, block, open, body) VALUES (?, ?, ?, ?, ?, ?)")
                .map_err(|err| err.to_string())?;
            for seq in 1..=pieces_each {
                let (block, open, body): (i64, i64, &str) = match seq {
                    1 => (1, 0, &message),
                    2 => (0, 0, &started),
                    last if last == pieces_each => (0, 0, &ended),
                    last if last == pieces_each - 1 => (2, 0, &text),
                    _ => (2, 1, &text),
                };
                insert.execute(params![id, seq as i64, at, block, open, body]).map_err(|err| err.to_string())?;
                written += 1;
            }
        }
        conn.execute_batch("COMMIT").map_err(|err| err.to_string())?;
    }
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").map_err(|err| err.to_string())?;
    Ok(written)
}

/// Memory's index of what was said in live threads, kept in the
/// transcript store beside the pieces and written in the same transaction.
///
/// - `said`: one row per thing said. A message is keyed by its piece
///   (`s<seq>`); a block of the agent's streamed text by its block
///   (`b<block>`), so its pieces gather into one entry instead of many.
///   Find's kinds beside: an action's label (`x<block>`), a marker (a
///   compaction, a handoff, a note: `m<block>`), and an ask or a page shown
///   inline (`e<id>`), whose title the record holds.
/// - `piece_fts2`: its words (FTS5, `unicode61 remove_diacritics 2`) in
///   overlapping chunks of [`CHUNK`] bytes, each by its `said` row's id and
///   its number ([`chunk_rowid`]), with the thread's token (`t_tok`,
///   `t<thread's number>`) so one thread's words are found without reading
///   any other's, and the parts of its camelCase words (`alt`).
/// - `long_fts2`: the distinct words of each Memory entry of more than one
///   chunk, by its `said2` id ([`distinct_words`]; contentless: the words
///   alone), so words far apart in one long entry are found together by the
///   index's own AND ([`entry_cte`]), each word's list a row an entry long.
///   Written once an entry is whole, never while it streams:
///   an entry that grows is marked in `long_due2` and its row is made again
///   once it stops ([`settle_long`]); until then its chunks find it.
///   `said2.long` says the row is this hub's, made for the entry as it is.
/// - `said_upto2`: the last piece of each thread that was indexed, so a
///   store written without the index (an older hub, or one whose index
///   changed shape) is indexed once opened.
/// - `said_meta`: the index's shape (`index`): an older one is dropped and
///   read again from the pieces ([`migrate`]).
pub mod said {
    use std::collections::HashMap;

    use pill_proto::transcript::{EntryBody, MessageFrom};
    use pill_proto::wire::AskDetail;
    use pill_proto::{Millis, ThreadId, ThreadVersion};
    use rusqlite::{params, Connection, OptionalExtension};
    use serde::Serialize;

    /// The shape of the index this hub writes: 4 since chunks, thread
    /// tokens, prefix indexes and Find's kinds, in tables of their own
    /// (`said2`, `piece_fts2`, `said_upto2`) that no older hub reads or
    /// writes; 5 since long entries' words whole (`long_fts2`, `long_due2`,
    /// `said2.long`), added to a store of 4 in place ([`migrate`]).
    pub(super) const INDEX_VERSION: i64 = 5;
    /// What settling one long entry costs of a catch-up's budget of pieces,
    /// per chunk it has: its words are read whole again.
    const LONG_CHUNK_COST: u64 = 25;
    /// The most long entries one write settles beside what it writes
    /// ([`Indexer::flush`]), and the most it reads of them, as pieces
    /// ([`LONG_CHUNK_COST`] a chunk): the rest are settled between writes,
    /// as a catch-up is ([`Flushed::later`]).
    const LONG_SETTLE_MOST: usize = 8;
    const LONG_FLUSH_BUDGET: u64 = STEP;
    /// The most of one entry's text held while a write gathers it.
    const PENDING_MOST: usize = 16 * 1024 * 1024;
    /// How much of an over-long pending text is its head.
    const BLOCK_HEAD: usize = 8 * 1024 * 1024;
    /// What stands between the head and the tail of an over-long text.
    const ELIDED: &str = "\n…\n";
    /// One chunk of an entry's text, in bytes: each is indexed apart, so
    /// nothing in the middle of a long entry is out of reach.
    pub const CHUNK: usize = 32 * 1024;
    /// How much each chunk repeats of the one before, so words across a
    /// boundary are found together.
    pub const OVERLAP: usize = 256;
    /// A chunk's row in `piece_fts2` is its entry's id shifted by this, plus
    /// its number.
    const CHUNK_BITS: u32 = 12;
    /// The most chunks one entry keeps (8 MB): past it, its first chunks
    /// and a rolling tail of its newest words.
    pub const CHUNKS_MOST: usize = 256;
    /// The kinds Memory's searches (`recall.search`, `threads.search`)
    /// find: what was said, not Find's markers, actions, asks or pages.
    pub const MEMORY_KINDS: &str = "('message', 'text', 'consult', 'peer_ask', 'peer_answer')";
    /// The pieces one step of catching up reads.
    pub(super) const STEP: u64 = 500;
    /// The pieces an opening store indexes before it answers.
    pub(super) const OPEN_BUDGET: u64 = 20_000;

    /// The row of chunk `n` of entry `said` in `piece_fts2`.
    pub fn chunk_rowid(said: i64, n: usize) -> i64 {
        (said << CHUNK_BITS) | n as i64
    }

    /// The entry a `piece_fts2` row is a chunk of, and its number.
    pub fn of_rowid(rowid: i64) -> (i64, usize) {
        (rowid >> CHUNK_BITS, (rowid & ((1 << CHUNK_BITS) - 1)) as usize)
    }

    /// Every row `said`'s chunks may have.
    fn chunk_range(said: i64) -> (i64, i64) {
        (chunk_rowid(said, 0), chunk_rowid(said, (1 << CHUNK_BITS) - 1))
    }

    /// The thread's token in `piece_fts2`.
    pub fn thread_token(t: i64) -> String {
        format!("t{t}")
    }

    fn floor_boundary(text: &str, at: usize) -> usize {
        if at >= text.len() {
            return text.len();
        }
        let mut at = at;
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        at
    }

    /// Where the chunk after `chunk` starts within it: [`OVERLAP`] bytes
    /// before its end (on a character's boundary).
    fn next_start(chunk: &str) -> usize {
        floor_boundary(chunk, chunk.len().saturating_sub(OVERLAP))
    }

    /// `text` in chunks of at most [`CHUNK`] bytes, each starting
    /// [`OVERLAP`] bytes before the one before ends. Each chunk's start is
    /// found from the chunk before alone, so the chunks after one are made
    /// again from it and what follows, and the text is made again from its
    /// chunks ([`joined`]).
    pub fn chunked(text: &str) -> Vec<&str> {
        let mut out = Vec::new();
        let mut start = 0;
        loop {
            let mut end = floor_boundary(text, start + CHUNK);
            if end <= start {
                end = text[start..].chars().next().map_or(text.len(), |c| start + c.len_utf8());
            }
            out.push(&text[start..end]);
            if end >= text.len() {
                return out;
            }
            let next = start + next_start(&text[start..end]);
            start = if next > start { next } else { end };
        }
    }

    /// The text an entry's chunks were cut from, a rolling tail (past
    /// [`CHUNKS_MOST`]) after [`ELIDED`]. A last chunk is a rolling tail when
    /// it opens with the mark and not with what the chunk before ends with,
    /// as one cut whole always does (even one whose text opens as the mark).
    pub fn joined(chunks: &[String]) -> String {
        let mut out = String::new();
        for (n, chunk) in chunks.iter().enumerate() {
            if n == 0 {
                out.push_str(chunk);
                continue;
            }
            let before = &chunks[n - 1];
            let repeated = &before[next_start(before)..];
            if n == CHUNKS_MOST - 1 && chunk.starts_with(ELIDED) && !chunk.starts_with(repeated) {
                out.push_str(chunk);
                continue;
            }
            out.push_str(chunk.get(repeated.len()..).unwrap_or(""));
        }
        out
    }

    /// The parts of `text`'s camelCase words (`threadSearch`: `thread
    /// Search`; `HTTPServer`: `HTTP Server`), so a part is found as a word.
    /// Words of one part are left out.
    pub fn camel_parts(text: &str) -> String {
        let mut out = String::new();
        for (_, _, word) in crate::past::tokens(text) {
            let chars: Vec<(usize, char)> = word.char_indices().collect();
            let mut cuts = Vec::new();
            for i in 1..chars.len() {
                let (prev, c) = (chars[i - 1].1, chars[i].1);
                let next_lower = chars.get(i + 1).is_some_and(|(_, n)| n.is_lowercase());
                if (prev.is_lowercase() && c.is_uppercase()) || (prev.is_uppercase() && c.is_uppercase() && next_lower) {
                    cuts.push(chars[i].0);
                }
            }
            if cuts.is_empty() {
                continue;
            }
            let mut from = 0;
            for cut in cuts.into_iter().chain(std::iter::once(word.len())) {
                out.push_str(&word[from..cut]);
                out.push(' ');
                from = cut;
            }
        }
        out
    }

    /// Writes `text` as entry `id`'s chunks from chunk `from` on, in place
    /// of whatever it held from there: how many chunks the entry has now.
    /// Past [`CHUNKS_MOST`], the last chunk is the text's newest words after
    /// [`ELIDED`].
    pub(super) fn put_chunks(conn: &Connection, t: i64, id: i64, from: usize, text: &str) -> rusqlite::Result<usize> {
        let (_, last) = chunk_range(id);
        conn.prepare_cached("DELETE FROM piece_fts2 WHERE rowid >= ?1 AND rowid <= ?2")?.execute(params![chunk_rowid(id, from), last])?;
        let token = thread_token(t);
        let mut insert = conn.prepare_cached("INSERT INTO piece_fts2 (rowid, t_tok, text, alt) VALUES (?1, ?2, ?3, ?4)")?;
        let parts = chunked(text);
        let room = CHUNKS_MOST.saturating_sub(from).max(1);
        if parts.len() <= room {
            for (n, part) in parts.iter().enumerate() {
                insert.execute(params![chunk_rowid(id, from + n), token, part, camel_parts(part)])?;
            }
            return Ok(from + parts.len());
        }
        for (n, part) in parts.iter().take(room - 1).enumerate() {
            insert.execute(params![chunk_rowid(id, from + n), token, part, camel_parts(part)])?;
        }
        // Its newest words: never more than a chunk with the mark, starting
        // on a line of its own past any key whose header was cut away.
        let mut at = text.len().saturating_sub(CHUNK - ELIDED.len());
        while !text.is_char_boundary(at) {
            at += 1;
        }
        let tail = format!("{ELIDED}{}", &text[clean_tail_start(text, at)..]);
        insert.execute(params![chunk_rowid(id, CHUNKS_MOST - 1), token, tail, camel_parts(&tail)])?;
        Ok(CHUNKS_MOST)
    }

    /// Where a rolling tail cut from `text` at `at` starts so that nothing
    /// in it is a secret whose start was cut away (its words are only ever
    /// redacted whole, by what opens them): at the start of a line (a
    /// token is never split from its prefix), and past the lines of a
    /// private key whose header is before it (lines of base64, and the
    /// key's END line). A text with no line after `at`: past its next
    /// space, else nothing of it.
    pub(super) fn clean_tail_start(text: &str, at: usize) -> usize {
        let line_start = |from: usize| text[from..].find('\n').map(|n| from + n + 1);
        let mut at = match at {
            0 => 0,
            _ if text.as_bytes()[at - 1] == b'\n' => at,
            _ => match line_start(at) {
                Some(next) => next,
                None => return text[at..].char_indices().find(|(_, c)| c.is_whitespace()).map_or(text.len(), |(n, c)| at + n + c.len_utf8()),
            },
        };
        let is_key_line = |line: &str| {
            let line = line.trim();
            (line.len() >= 16 && line.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='))) || line.to_ascii_uppercase().starts_with("-----END")
        };
        while at < text.len() {
            let end = line_start(at).unwrap_or(text.len());
            if !is_key_line(&text[at..end]) {
                break;
            }
            at = end;
        }
        at
    }

    /// Entry `id`'s last chunk: its number and text.
    fn last_chunk(conn: &Connection, id: i64) -> rusqlite::Result<Option<(usize, String)>> {
        let (first, last) = chunk_range(id);
        conn.prepare_cached("SELECT rowid, text FROM piece_fts2 WHERE rowid >= ?1 AND rowid <= ?2 ORDER BY rowid DESC LIMIT 1")?
            .query_row(params![first, last], |row| Ok((of_rowid(row.get(0)?).1, row.get(1)?)))
            .optional()
    }

    /// Entry `id`'s text, made again from its chunks.
    pub(super) fn text_of(conn: &Connection, id: i64) -> rusqlite::Result<String> {
        let (first, last) = chunk_range(id);
        let mut stmt = conn.prepare_cached("SELECT text FROM piece_fts2 WHERE rowid >= ?1 AND rowid <= ?2 ORDER BY rowid")?;
        let chunks: Vec<String> = stmt.query_map(params![first, last], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(joined(&chunks))
    }

    /// Drops entry `id`'s words, its long entry's row with them: the thread
    /// whose due entry it was, if it was one.
    fn drop_chunks(conn: &Connection, id: i64) -> rusqlite::Result<Option<i64>> {
        let (first, last) = chunk_range(id);
        conn.prepare_cached("DELETE FROM piece_fts2 WHERE rowid >= ?1 AND rowid <= ?2")?.execute(params![first, last])?;
        conn.prepare_cached("DELETE FROM long_fts2 WHERE rowid = ?1")?.execute([id])?;
        undue(conn, id)
    }

    /// Entry `id` is no longer due: the thread it was due in, if it was.
    fn undue(conn: &Connection, id: i64) -> rusqlite::Result<Option<i64>> {
        conn.prepare_cached("DELETE FROM long_due2 WHERE id = ?1 RETURNING t")?.query_row([id], |row| row.get(0)).optional()
    }

    /// Entry `id` of thread `t` grew past one chunk, or grows on: its row in
    /// `long_fts2` is made again once it stops ([`settle_long`]). What the
    /// row holds meanwhile is what it said before, all of it still said.
    /// Whether it was not due before.
    fn long_due(conn: &Connection, t: i64, id: i64) -> rusqlite::Result<bool> {
        Ok(conn.prepare_cached("INSERT OR IGNORE INTO long_due2 (id, t) VALUES (?1, ?2)")?.execute(params![id, t])? > 0)
    }

    /// Thread `t`'s due long entries, newest first: through `long_due2_t`,
    /// never the thread's entries.
    pub(super) const DUE_OF: &str = "SELECT id FROM long_due2 WHERE t = ?1 ORDER BY id DESC";

    /// How many chunks entry `id` has, read by their rows alone.
    fn chunks_of(conn: &Connection, id: i64) -> rusqlite::Result<usize> {
        let (first, last) = chunk_range(id);
        let rowid: Option<i64> = conn.prepare_cached("SELECT rowid FROM piece_fts2 WHERE rowid >= ?1 AND rowid <= ?2 ORDER BY rowid DESC LIMIT 1")?.query_row(params![first, last], |row| row.get(0)).optional()?;
        Ok(rowid.map_or(0, |rowid| of_rowid(rowid).1 + 1))
    }

    /// The long entries due, by thread, as the writer knows them once each
    /// write is on disk ([`Due::apply`]): a write that touches a thread with
    /// none asks nothing of `long_due2` for it.
    #[derive(Clone, Debug, Default)]
    pub(super) struct Due {
        by_thread: HashMap<i64, i64>,
    }

    impl Due {
        /// As the store holds them.
        pub(super) fn load(conn: &Connection) -> rusqlite::Result<Due> {
            let by_thread = conn.prepare("SELECT t, count(*) FROM long_due2 GROUP BY t")?.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
            Ok(Due { by_thread })
        }

        pub(super) fn has(&self, t: i64) -> bool {
            self.by_thread.get(&t).is_some_and(|n| *n > 0)
        }

        /// What a write or a step of catching up did, once it is on disk.
        pub(super) fn apply(&mut self, changed: &HashMap<i64, i64>) {
            for (t, by) in changed {
                let n = self.by_thread.entry(*t).or_default();
                *n += by;
                if *n <= 0 {
                    self.by_thread.remove(t);
                }
            }
        }

        /// Thread `t`'s transcript is gone, and its due entries with it.
        pub(super) fn forget(&mut self, t: i64) {
            self.by_thread.remove(&t);
        }
    }

    /// What a write did to the long entries due, for the writer to take in
    /// once the write is on disk (never before: a write rolled back did
    /// nothing): how many each thread gained or lost, and those that
    /// stopped growing but did not fit the write ([`LONG_SETTLE_MOST`],
    /// [`LONG_FLUSH_BUDGET`]), to settle between writes.
    #[derive(Debug, Default)]
    pub(super) struct Flushed {
        pub(super) due: HashMap<i64, i64>,
        pub(super) later: Vec<i64>,
    }

    /// Makes entry `id`'s row in `long_fts2` again from its chunks, as it is
    /// now: its words whole when it is one Memory finds ([`MEMORY_KINDS`])
    /// of more than one chunk, else none. How many chunks it read (none for
    /// an entry gone), and the thread it was due in, if it was.
    pub(super) fn settle_long(conn: &Connection, id: i64) -> rusqlite::Result<(u64, Option<i64>)> {
        let was_due = undue(conn, id)?;
        conn.prepare_cached("DELETE FROM long_fts2 WHERE rowid = ?1")?.execute([id])?;
        let memory: Option<bool> = conn.prepare_cached(&format!("SELECT kind IN {MEMORY_KINDS} FROM said2 WHERE id = ?1"))?.query_row([id], |row| row.get(0)).optional()?;
        let Some(memory) = memory else { return Ok((0, was_due)) };
        let multi = memory && conn.prepare_cached("SELECT 1 FROM piece_fts2 WHERE rowid = ?1")?.query_row([chunk_rowid(id, 1)], |_| Ok(())).optional()?.is_some();
        let mut read = 0;
        if multi {
            let text = text_of(conn, id)?;
            read = (text.len() / CHUNK) as u64 + 1;
            conn.prepare_cached("INSERT INTO long_fts2 (rowid, text) VALUES (?1, ?2)")?.execute(params![id, distinct_words(&text)])?;
        }
        conn.prepare_cached("UPDATE said2 SET long = ?1 WHERE id = ?2")?.execute(params![multi, id])?;
        Ok((read, was_due))
    }

    /// The words of `text` once each, in the order first said, for
    /// `long_fts2`: each run between spaces with what is around it that is
    /// no word's (`(`, `,`, `.`) cut away, and kept whole within (so
    /// `db_password` stays `db` then `password`, as a query's word of them
    /// looks for them), the first of each run alike in case. A word is in
    /// it as often as it is said in different runs, not as often as it is
    /// said: a common word's list in the index is a row an entry long.
    pub(super) fn distinct_words(text: &str) -> String {
        let mut seen = std::collections::HashSet::new();
        let mut out = String::new();
        for run in text.split_whitespace() {
            let run = run.trim_matches(|c: char| !c.is_alphanumeric() && c != '_');
            if !run.is_empty() && seen.insert(run.to_lowercase()) {
                out.push_str(run);
                out.push('\n');
            }
        }
        out
    }

    /// Drops every word thread `t`'s entries hold (its `said` rows go apart,
    /// and its due entries: [`Due::forget`]).
    /// Memory's entry `key` of thread `t` is gone, its words with it: none
    /// when there was none, else the thread it was due in, if it was.
    pub(super) fn forget_entry(conn: &Connection, t: i64, key: &str) -> rusqlite::Result<Option<Option<i64>>> {
        let id: Option<i64> = conn.prepare_cached("SELECT id FROM said2 WHERE t = ?1 AND key = ?2")?.query_row(params![t, key], |row| row.get(0)).optional()?;
        let Some(id) = id else { return Ok(None) };
        let due = drop_chunks(conn, id)?;
        conn.prepare_cached("DELETE FROM said2 WHERE id = ?1")?.execute([id])?;
        Ok(Some(due))
    }

    pub(super) fn forget_words(conn: &Connection, t: i64) -> rusqlite::Result<()> {
        let ids: Vec<i64> = conn.prepare_cached("SELECT id FROM said2 WHERE t = ?1")?.query_map([t], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;
        for id in ids {
            drop_chunks(conn, id)?;
        }
        Ok(())
    }

    /// The longest excerpt a hit carries, in characters.
    pub(super) const EXCERPT: usize = 600;

    /// One thing said that a search found.
    #[derive(Clone, Debug, PartialEq, Serialize)]
    pub struct SaidHit {
        pub thread: ThreadId,
        /// Its first piece and its last (the same for a message).
        pub seq: u64,
        pub last_seq: u64,
        pub block: u64,
        /// `message` or `text` (the agent's words).
        pub kind: String,
        /// `member:<id>`, `contact:<id>`, `thread:<id>`, or `agent`.
        pub speaker: String,
        /// When its first piece and its latest were written by the node.
        pub first_at: Millis,
        pub at: Millis,
        /// The words searched for, in context.
        pub snippet: String,
        /// What was said, whole up to a few hundred characters.
        pub text: String,
        /// BM25's score (lower is better), where it was among the best.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub relevance: Option<f64>,
        /// `relevance`, `recency` or `both`: which ranking found it.
        pub found_by: String,
    }

    /// The text of one thing said gathered in one write.
    struct Pending {
        seq: u64,
        last_seq: u64,
        block: u64,
        first_at: Millis,
        at: Millis,
        kind: &'static str,
        speaker: String,
        text: String,
        /// Said whole each time (a consult, a question between threads):
        /// what it says now takes the place of what it said before.
        whole: bool,
        /// An ask or a page shown inline: kept with no words (its title is
        /// the record's), and its words kept when said again with none.
        entity: bool,
    }

    /// What a write (or the backfill) has to index, gathered so a block
    /// streamed in many pieces is written to the index once per write.
    #[derive(Default)]
    pub(super) struct Indexer {
        order: Vec<(i64, String)>,
        pending: HashMap<(i64, String), Pending>,
        upto: HashMap<i64, u64>,
        /// Blocks of text taken back, by thread and key: what the index
        /// holds of them goes.
        gone: Vec<(i64, String)>,
        /// The threads written to, or whose turn ended: their long entries
        /// that stopped growing are settled ([`Indexer::flush`]).
        touched: std::collections::HashSet<i64>,
        /// The threads whose turn ended in this write, and the blocks it
        /// closed: what they streamed has stopped, even where this write
        /// added to it.
        ended: std::collections::HashSet<i64>,
        closed: std::collections::HashSet<(i64, u64)>,
    }

    /// Every consult of `thread`, as the last piece said of it stands, in
    /// the order each was first said. From the index once it has read the
    /// thread to its end; else (a store whose index is being made again,
    /// [`migrate`]) from the thread's pieces, so a consult left running is
    /// settled and one asked again is answered, never run twice, before the
    /// index catches up.
    pub(super) fn consults_of(conn: &Connection, thread: &ThreadId) -> rusqlite::Result<Vec<(bool, EntryBody)>> {
        latest_of_kind(conn, thread, "consult", |entry| matches!(entry, EntryBody::Consult { .. }))
    }

    /// Every question between threads on `thread`'s transcript, as the last
    /// piece said of it stands.
    pub(super) fn peers_of(conn: &Connection, thread: &ThreadId) -> rusqlite::Result<Vec<(bool, EntryBody)>> {
        latest_of_kind(conn, thread, "peer_ask", |entry| matches!(entry, EntryBody::PeerAsk { .. }))
    }

    /// Every answer from another thread on `thread`'s transcript that came
    /// with no turn waiting for it (`EntryBody::PeerAnswer`).
    pub(super) fn peer_answers_of(conn: &Connection, thread: &ThreadId) -> rusqlite::Result<Vec<(bool, EntryBody)>> {
        latest_of_kind(conn, thread, "peer_answer", |entry| matches!(entry, EntryBody::PeerAnswer { .. }))
    }

    /// Every block of `thread` the index keeps as `kind`, as the last piece
    /// said of it stands (open, and its entry where `is` takes it), in the
    /// order each was first said. From `said2` once the index has read the
    /// thread to its end; else (a store whose index is being made again,
    /// [`migrate`]) from the thread's pieces, so open consults and peer asks
    /// are settled before the index catches up.
    fn latest_of_kind(conn: &Connection, thread: &ThreadId, kind: &str, is: impl Fn(&EntryBody) -> bool) -> rusqlite::Result<Vec<(bool, EntryBody)>> {
        let t: Option<i64> = conn.prepare_cached("SELECT id FROM thread WHERE thread = ?1")?.query_row([thread.as_str()], |row| row.get(0)).optional()?;
        let Some(t) = t else { return Ok(Vec::new()) };
        let (indexed, newest): (i64, i64) = conn
            .prepare_cached("SELECT coalesce((SELECT seq FROM said_upto2 WHERE t = ?1), 0), coalesce((SELECT max(seq) FROM piece WHERE t = ?1), 0)")?
            .query_row([t], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let parse = |body: &str| match serde_json::from_str::<super::Body>(body) {
            Ok(super::Body { entry: Some(entry), .. }) if is(&entry) => Some(entry),
            _ => None,
        };
        let mut found = Vec::new();
        if indexed >= newest {
            let mut rows = conn.prepare_cached(
                "SELECT p.open, p.body FROM said2 s JOIN piece p ON p.t = s.t AND p.seq = s.last_seq \
                 WHERE s.t = ?1 AND s.kind = ?2 ORDER BY s.seq",
            )?;
            let mut rows = rows.query(params![t, kind])?;
            while let Some(row) = rows.next()? {
                let open: bool = row.get(0)?;
                let body: String = row.get(1)?;
                if let Some(entry) = parse(&body) {
                    found.push((open, entry));
                }
            }
            return Ok(found);
        }
        // Keyed as the index keys it: by its block, else its piece.
        let like = format!("%\"kind\":\"{kind}\"%");
        let mut by_key: HashMap<i64, usize> = HashMap::new();
        let mut stmt = conn.prepare_cached("SELECT seq, block, open, body FROM piece WHERE t = ?1 AND body LIKE ?2 ORDER BY seq")?;
        let mut rows = stmt.query(params![t, like])?;
        while let Some(row) = rows.next()? {
            let (seq, block, open, body): (i64, i64, bool, String) = (row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?);
            let Some(entry) = parse(&body) else { continue };
            let key = if block != 0 { block } else { -seq };
            match by_key.get(&key) {
                Some(&at) => found[at] = (open, entry),
                None => {
                    by_key.insert(key, found.len());
                    found.push((open, entry));
                }
            }
        }
        Ok(found)
    }

    /// A question and, once there is one, its answer, as searched.
    fn said_with(question: &str, answer: Option<&str>) -> String {
        match answer.map(str::trim).filter(|answer| !answer.is_empty()) {
            Some(answer) => format!("{}\n\n{answer}", question.trim()),
            None => question.trim().to_owned(),
        }
    }

    pub(super) fn speaker_of(from: &MessageFrom) -> String {
        match from {
            MessageFrom::Member { member } => format!("member:{member}"),
            MessageFrom::Contact { contact } => format!("contact:{contact}"),
            MessageFrom::Thread { thread } => format!("thread:{thread}"),
            // What the hub or the record wrote: no one's id to name.
            MessageFrom::System { .. } => "system".to_owned(),
        }
    }

    impl Indexer {
        /// A piece of thread `t` that was just written, with what its
        /// harness asked beside it.
        pub(super) fn add(&mut self, t: i64, seq: u64, at: Millis, block: u64, entry: Option<&EntryBody>, ask: Option<&AskDetail>) {
            let upto = self.upto.entry(t).or_default();
            *upto = (*upto).max(seq);
            self.touched.insert(t);
            // An entry said again in place is keyed by its block, so each
            // time it is said takes the place of the last.
            let whole_key = || if block != 0 { format!("b{block}") } else { format!("s{seq}") };
            // Find's kinds, said again in place too, keyed apart from the
            // text of the same block.
            let keyed = |prefix: char| if block != 0 { format!("{prefix}{block}") } else { format!("{prefix}s{seq}") };
            let mut entity = false;
            let (key, kind, speaker, text, whole): (String, &'static str, String, std::borrow::Cow<'_, str>, bool) = match entry {
                Some(EntryBody::Message { from, text, files, .. }) => (format!("s{seq}"), "message", speaker_of(from), super::said_of(text, files), false),
                Some(EntryBody::Text { text }) if block != 0 => (format!("b{block}"), "text", "agent".to_owned(), text.as_str().into(), false),
                Some(EntryBody::Text { text }) => (format!("s{seq}"), "text", "agent".to_owned(), text.as_str().into(), false),
                Some(EntryBody::Consult { model, question, answer, .. }) => (whole_key(), "consult", format!("model:{model}"), said_with(question, answer.as_deref()).into(), true),
                // Asked by this thread: its own words; asked of it: the peer's.
                Some(EntryBody::PeerAsk { peer_thread, direction, question, answer, .. }) => {
                    let speaker = match direction {
                        pill_proto::transcript::PeerDirection::Outgoing => "agent".to_owned(),
                        pill_proto::transcript::PeerDirection::Incoming => format!("thread:{peer_thread}"),
                    };
                    (whole_key(), "peer_ask", speaker, said_with(question, answer.as_deref()).into(), true)
                }
                Some(EntryBody::PeerAnswer { peer_thread, answer, .. }) => (whole_key(), "peer_answer", format!("thread:{peer_thread}"), answer.as_str().into(), true),
                // What the agent did: its label, never what it returned.
                Some(EntryBody::Action { label, tool_id, .. }) => {
                    let text = match tool_id.as_deref().filter(|id| !label.contains(id)) {
                        Some(id) => format!("{label}\n{id}"),
                        None => label.clone(),
                    };
                    (keyed('x'), "action", "agent".to_owned(), text.into(), true)
                }
                Some(EntryBody::Compaction { summary, .. }) => (keyed('m'), "marker", "system".to_owned(), format!("Compaction\n{summary}").into(), true),
                Some(EntryBody::Handoff { carried, left_out, .. }) => {
                    let text = std::iter::once("Handoff").chain(carried.iter().map(String::as_str)).chain(left_out.iter().map(String::as_str)).collect::<Vec<_>>().join("\n");
                    (keyed('m'), "marker", "system".to_owned(), text.into(), true)
                }
                Some(EntryBody::Note { text, .. }) => (keyed('m'), "marker", "system".to_owned(), text.as_str().into(), true),
                // An ask shown inline: its title is the record's, found by
                // the caller; what the harness asked, here.
                Some(EntryBody::Ask { ask: id }) => {
                    entity = true;
                    (format!("e{id}"), "ask", "agent".to_owned(), ask.map(questions_of).unwrap_or_default().into(), true)
                }
                Some(EntryBody::Page { page }) => {
                    entity = true;
                    (format!("e{page}"), "page", "agent".to_owned(), "".into(), true)
                }
                _ => return,
            };
            if !entity && text.trim().is_empty() && (kind == "message" || whole) {
                return;
            }
            let slot = (t, key);
            match self.pending.get_mut(&slot) {
                Some(pending) => {
                    pending.last_seq = pending.last_seq.max(seq);
                    pending.at = pending.at.max(at);
                    if entity && text.trim().is_empty() {
                        return;
                    }
                    if whole {
                        pending.text.clear();
                    }
                    pending.text.push_str(&text);
                    head_and_tail(&mut pending.text, PENDING_MOST);
                }
                None => {
                    self.order.push(slot.clone());
                    let mut text = text.into_owned();
                    head_and_tail(&mut text, PENDING_MOST);
                    self.pending.insert(slot, Pending { seq, last_seq: seq, block, first_at: at, at, kind, speaker, text, whole, entity });
                }
            }
        }

        /// Drops what was gathered of thread `t`: its transcript is gone.
        pub(super) fn forget(&mut self, t: i64) {
            self.order.retain(|(of, _)| *of != t);
            self.pending.retain(|(of, _), _| *of != t);
            self.upto.remove(&t);
            self.gone.retain(|(thread, _)| *thread != t);
            self.touched.remove(&t);
            self.ended.remove(&t);
            self.closed.retain(|(thread, _)| *thread != t);
        }

        /// Thread `t` was written to: its long entries that stopped growing
        /// before are settled.
        #[cfg(test)]
        pub(super) fn touch(&mut self, t: i64) {
            self.touched.insert(t);
        }

        /// Thread `t`'s turn is over (its end's piece, or as the hub recorded
        /// it): nothing it streamed grows on, what this write added included.
        pub(super) fn ended(&mut self, t: i64) {
            self.touched.insert(t);
            self.ended.insert(t);
        }

        /// Block `block` of thread `t` was closed (its last piece): it grows
        /// no more, what this write added included.
        pub(super) fn closed(&mut self, t: i64, block: u64) {
            self.touched.insert(t);
            self.closed.insert((t, block));
        }

        /// The text of `block` of thread `t` was taken back: it is not
        /// what the thread said, so it is never found. Only its text: an
        /// entry said whole under the same key (a consult) stays.
        pub(super) fn retract(&mut self, t: i64, block: u64) {
            let slot = (t, format!("b{block}"));
            if self.pending.get(&slot).is_some_and(|pending| pending.kind == "text") {
                self.pending.remove(&slot);
                self.order.retain(|kept| *kept != slot);
            }
            self.gone.push(slot);
        }

        /// Writes what was gathered: a new entry, or more of one already
        /// indexed (a block that goes on streaming: only its last chunk and
        /// what follows are written again). A long entry written whole gets
        /// its words whole at once; one that grew waits until it stops
        /// (another entry of its thread is written, its turn ends), so a
        /// block streamed in many writes is read whole once, not each time.
        /// `due` is what the writer knew before the write, so a thread it
        /// knows nothing due in is never looked for; what the write did to it
        /// comes back, for the writer to take in once the write is on disk.
        pub(super) fn flush(&mut self, conn: &Connection, due: &Due) -> rusqlite::Result<Flushed> {
            let mut out = Flushed::default();
            let mut growing = std::collections::HashSet::new();
            // Threads this write marked an entry due in: not yet in `due`.
            let mut marked = std::collections::HashSet::new();
            for (t, key) in std::mem::take(&mut self.gone) {
                let had: Option<i64> = conn
                    .prepare_cached("SELECT id FROM said2 WHERE t = ?1 AND key = ?2 AND kind = 'text'")?
                    .query_row(params![t, key], |row| row.get(0))
                    .optional()?;
                if let Some(id) = had {
                    if let Some(t) = drop_chunks(conn, id)? {
                        *out.due.entry(t).or_default() -= 1;
                    }
                    conn.prepare_cached("DELETE FROM said2 WHERE id = ?1")?.execute([id])?;
                }
            }
            for slot in std::mem::take(&mut self.order) {
                let Some(pending) = self.pending.remove(&slot) else { continue };
                let (t, key) = slot;
                let had: Option<i64> = conn.prepare_cached("SELECT id FROM said2 WHERE t = ?1 AND key = ?2")?.query_row(params![t, key], |row| row.get(0)).optional()?;
                // An ask or a page shown again: found where it was last
                // shown, so a jump to it lands there.
                let shown_at = if pending.entity { pending.last_seq } else { pending.seq };
                match had {
                    Some(id) => {
                        conn.prepare_cached("UPDATE said2 SET last_seq = max(last_seq, ?1), at = max(at, ?2), seq = CASE WHEN ?4 THEN max(seq, ?1) ELSE seq END WHERE id = ?3")?
                            .execute(params![pending.last_seq as i64, pending.at, id, pending.entity])?;
                        let replaced = pending.whole && !(pending.entity && pending.text.trim().is_empty());
                        if replaced {
                            // Said whole: what it says now, never added to
                            // what it said before.
                            if put_chunks(conn, t, id, 0, &pending.text)? > 1 || conn.prepare_cached("SELECT long FROM said2 WHERE id = ?1")?.query_row([id], |row| row.get::<_, bool>(0))? {
                                if let (_, Some(t)) = settle_long(conn, id)? {
                                    *out.due.entry(t).or_default() -= 1;
                                }
                            }
                        } else if !pending.whole && !pending.text.is_empty() {
                            let chunks = match last_chunk(conn, id)? {
                                Some((n, mut text)) => {
                                    text.push_str(&pending.text);
                                    put_chunks(conn, t, id, n, &text)?
                                }
                                None => put_chunks(conn, t, id, 0, &pending.text)?,
                            };
                            if chunks > 1 {
                                if long_due(conn, t, id)? {
                                    *out.due.entry(t).or_default() += 1;
                                }
                                marked.insert(t);
                                // Closed, or its turn ended, in this write:
                                // settled with the rest, never left growing.
                                if !self.ended.contains(&t) && !self.closed.contains(&(t, pending.block)) {
                                    growing.insert(id);
                                }
                            }
                        }
                    }
                    None => {
                        conn.prepare_cached(
                            "INSERT INTO said2 (t, key, seq, last_seq, block, first_at, at, kind, speaker) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                        )?
                        .execute(params![
                            t,
                            key,
                            shown_at as i64,
                            pending.last_seq as i64,
                            pending.block as i64,
                            pending.first_at,
                            pending.at,
                            pending.kind,
                            pending.speaker
                        ])?;
                        let id = conn.last_insert_rowid();
                        if put_chunks(conn, t, id, 0, &pending.text)? > 1 {
                            // An id an older hub let go of may still be marked.
                            if let (_, Some(t)) = settle_long(conn, id)? {
                                *out.due.entry(t).or_default() -= 1;
                            }
                        }
                    }
                }
            }
            // What stopped growing in the threads written to, of those due
            // any: a few each write, the newest first, the rest later.
            let (mut room, mut budget) = (LONG_SETTLE_MOST, LONG_FLUSH_BUDGET);
            let mut touched: Vec<i64> = std::mem::take(&mut self.touched).into_iter().filter(|t| due.has(*t) || marked.contains(t)).collect();
            touched.sort_unstable();
            self.ended.clear();
            self.closed.clear();
            for t in touched {
                let ids: Vec<i64> = conn.prepare_cached(DUE_OF)?.query_map([t], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;
                for id in ids.into_iter().filter(|id| !growing.contains(id)) {
                    // Past the room or the budget: later, never priced.
                    if room == 0 || budget == 0 {
                        out.later.push(id);
                        continue;
                    }
                    let cost = chunks_of(conn, id)? as u64 * LONG_CHUNK_COST;
                    if cost > budget {
                        out.later.push(id);
                        continue;
                    }
                    if let (_, Some(t)) = settle_long(conn, id)? {
                        *out.due.entry(t).or_default() -= 1;
                    }
                    (room, budget) = (room - 1, budget - cost);
                }
            }
            for (t, seq) in self.upto.drain() {
                conn.prepare_cached("INSERT INTO said_upto2 (t, seq) VALUES (?1, ?2) ON CONFLICT(t) DO UPDATE SET seq = max(seq, excluded.seq)")?
                    .execute(params![t, seq as i64])?;
            }
            Ok(out)
        }
    }

    /// What a harness asked, as Find reads it: each question's header,
    /// words and options.
    fn questions_of(ask: &AskDetail) -> String {
        let mut out = Vec::new();
        for question in &ask.questions {
            out.extend([question.header.trim(), question.text.trim()].into_iter().filter(|words| !words.is_empty()).map(str::to_owned));
            out.extend(question.options.iter().map(|option| option.trim().to_owned()).filter(|option| !option.is_empty()));
        }
        out.join("\n")
    }

    /// Keeps at most `most` bytes of `text`: all of it, else its first
    /// [`BLOCK_HEAD`] bytes and its last ones, with [`ELIDED`] between, so
    /// the end of a long block (its conclusion) is found as its start is.
    /// The same head is kept however often more is added after it.
    pub(super) fn head_and_tail(text: &mut String, most: usize) {
        if text.len() <= most {
            return;
        }
        let mut head = BLOCK_HEAD.min(most);
        while !text.is_char_boundary(head) {
            head -= 1;
        }
        let tail_most = most.saturating_sub(head + ELIDED.len());
        let mut tail = text.len() - tail_most;
        while !text.is_char_boundary(tail) {
            tail += 1;
        }
        let kept = format!("{}{ELIDED}{}", &text[..head], &text[tail..]);
        *text = kept;
    }

    /// Brings the index to [`INDEX_VERSION`]. One of shape 4 gains what 5
    /// adds in place (`said2.long`, `long_fts2`, `long_due2`), each of its
    /// entries of more than one chunk marked due, so their words whole are
    /// read a step at a time once the store is open ([`behind`]); until
    /// then their chunks find them, as before. One of an older shape, or one
    /// beside which an older hub's own index (`said`, `piece_fts`,
    /// `said_upto`) is found, is dropped (the schema makes it again, empty)
    /// with that older index: an older hub run since (`--allow-downgrade`)
    /// wrote pieces this index never saw and may have dropped threads it
    /// holds, so every thread reads as behind and is indexed again from its
    /// pieces, which are never touched ([`behind`]). The older hub's tables
    /// are its own, so it never reads or writes this index's rows. Inside
    /// the transaction [`super::open_for_writing`] holds: all of it or none,
    /// with the rest of the store's schema.
    ///
    /// A hub of shape 4 run on a store of shape 5 (`--allow-downgrade`)
    /// keeps the shape it finds, so nothing here runs when this hub opens it
    /// again: entries it made longer than a chunk are found by their chunks
    /// alone (never marked due), and a long entry it said again whole keeps
    /// the words it had (more words than it holds, never another entry's:
    /// an id it let go of and gave again has `long` 0, and is never joined).
    pub(super) fn migrate_in_tx(conn: &Connection) -> rusqlite::Result<()> {
        debug_assert!(!conn.is_autocommit(), "said::migrate_in_tx runs inside open_for_writing's transaction");
        conn.execute_batch("CREATE TABLE IF NOT EXISTS said_meta (k TEXT PRIMARY KEY, v INTEGER NOT NULL) WITHOUT ROWID;")?;
        let shape: i64 = conn.query_row("SELECT v FROM said_meta WHERE k = 'index'", [], |row| row.get(0)).optional()?.unwrap_or(0);
        let older: i64 = conn.query_row("SELECT count(*) FROM sqlite_master WHERE name IN ('said', 'piece_fts', 'said_upto')", [], |row| row.get(0))?;
        if shape >= INDEX_VERSION && older == 0 {
            return Ok(());
        }
        let in_place = shape == 4 && older == 0 && conn.query_row("SELECT count(*) FROM sqlite_master WHERE name IN ('said2', 'piece_fts2')", [], |row| row.get::<_, i64>(0))? == 2;
        if in_place {
            let has_long: bool = conn.query_row("SELECT count(*) FROM pragma_table_info('said2') WHERE name = 'long'", [], |row| row.get::<_, i64>(0))? > 0;
            if !has_long {
                conn.execute_batch("ALTER TABLE said2 ADD COLUMN long INTEGER NOT NULL DEFAULT 0;")?;
            }
            conn.execute_batch(&format!(
                "{} DELETE FROM long_fts2; DELETE FROM long_due2; UPDATE said2 SET long = 0 WHERE long != 0; \
                 INSERT INTO long_due2 (id, t) SELECT s.id, s.t FROM said2 s WHERE s.kind IN {MEMORY_KINDS} \
                   AND EXISTS (SELECT 1 FROM piece_fts2 f WHERE f.rowid = (s.id << {CHUNK_BITS}) | 1); \
                 INSERT INTO said_meta (k, v) VALUES ('index', {INDEX_VERSION}) ON CONFLICT(k) DO UPDATE SET v = excluded.v;",
                super::SCHEMA
            ))
        } else {
            conn.execute_batch(&format!(
                "DROP TABLE IF EXISTS piece_fts; DROP TABLE IF EXISTS said; DROP TABLE IF EXISTS said_upto; \
                 DROP TABLE IF EXISTS piece_fts2; DROP TABLE IF EXISTS said2; DROP TABLE IF EXISTS said_upto2; \
                 DROP TABLE IF EXISTS long_fts2; DROP TABLE IF EXISTS long_due2; {} \
                 INSERT INTO said_meta (k, v) VALUES ('index', {INDEX_VERSION}) ON CONFLICT(k) DO UPDATE SET v = excluded.v;",
                super::SCHEMA
            ))
        }
    }

    /// The threads with pieces the index has not read, each with the last
    /// piece it has, in the order they are caught up: the most recently
    /// active first, so the threads in use are found first.
    #[derive(Clone, Debug, Default)]
    pub(super) struct Behind {
        upto: HashMap<i64, u64>,
        order: std::collections::VecDeque<i64>,
        /// The long entries whose words whole are still to read
        /// ([`settle_long`]), once every thread is caught up: newest first,
        /// and the same as a set, to ask of at once.
        long: std::collections::VecDeque<i64>,
        queued: std::collections::HashSet<i64>,
        /// Every long entry due, by thread, as the store holds them.
        pub(super) due: Due,
    }

    impl Behind {
        pub(super) fn contains(&self, t: i64) -> bool {
            self.upto.contains_key(&t)
        }

        pub(super) fn is_empty(&self) -> bool {
            self.upto.is_empty() && self.long.is_empty()
        }

        pub(super) fn remove(&mut self, t: i64) {
            if self.upto.remove(&t).is_some() {
                self.order.retain(|kept| *kept != t);
            }
        }

        /// Thread `t`'s transcript is gone: nothing of it is caught up.
        pub(super) fn forget(&mut self, t: i64) {
            self.remove(t);
            self.due.forget(t);
        }

        /// What a write or a step did, once it is on disk: the long entries
        /// due it changed, and those it left to settle between writes, first
        /// (they just stopped: newer than any left from before).
        pub(super) fn took(&mut self, flushed: Flushed) {
            self.due.apply(&flushed.due);
            for id in flushed.later.into_iter().rev() {
                self.queue_first(id);
            }
        }

        /// Long entry `id` is settled next, unless it waits already.
        fn queue_first(&mut self, id: i64) {
            if self.queued.insert(id) {
                self.long.push_front(id);
            }
        }

        /// Each thread and how far it is, in the order they are caught up.
        #[cfg(test)]
        pub(super) fn in_order(&self) -> Vec<(i64, u64)> {
            self.order.iter().map(|t| (*t, self.upto[t])).collect()
        }

        fn next(&self) -> Option<(i64, u64)> {
            self.order.front().map(|t| (*t, self.upto[t]))
        }

        /// The thread (or, past them, the long entry) caught up next goes
        /// last: one that failed never keeps the others waiting.
        pub(super) fn rotate(&mut self) {
            if let Some(t) = self.order.pop_front() {
                self.order.push_back(t);
            } else if let Some(id) = self.long.pop_front() {
                self.long.push_back(id);
            }
        }

        fn push(&mut self, t: i64, upto: u64) {
            if self.upto.insert(t, upto).is_none() {
                self.order.push_back(t);
            }
        }
    }

    /// The threads with pieces the index has not read: by each thread's
    /// newest piece, never a scan of them all; the most recently active
    /// first. And the long entries due ([`Due`]), each to settle.
    pub(super) fn behind(conn: &Connection) -> rusqlite::Result<Behind> {
        let mut stmt = conn.prepare(
            "SELECT t.id, coalesce(u.seq, 0), (SELECT max(p.seq) FROM piece p WHERE p.t = t.id) FROM thread t LEFT JOIN said_upto2 u ON u.t = t.id \
             ORDER BY coalesce(t.last_at, 0) DESC, t.id DESC",
        )?;
        let rows = stmt.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, row.get::<_, Option<i64>>(2)?)))?;
        let mut out = Behind::default();
        for row in rows {
            let (t, upto, newest) = row?;
            if newest.is_some_and(|newest| newest > upto) {
                out.push(t, upto.max(0) as u64);
            }
        }
        // Long entries left due: grown when the hub stopped, or marked by
        // the move to shape 5 ([`migrate`]).
        out.long = conn.prepare("SELECT id FROM long_due2 ORDER BY id DESC")?.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;
        out.queued = out.long.iter().copied().collect();
        out.due = Due::load(conn)?;
        Ok(out)
    }

    /// Indexes the pieces of the threads `behind` in order, a transaction of
    /// at most [`STEP`] pieces at a time, then settles its long entries
    /// ([`settle_long`], one a transaction, each costing
    /// [`LONG_CHUNK_COST`] pieces a chunk), until `budget` pieces are read
    /// or none is behind. A thread leaves `behind` once a step reads to its
    /// end (no piece is written between: the writer runs this itself), its
    /// long entries still due with the others. What each transaction did is
    /// taken in only once it is on disk.
    pub(super) fn catch_up(conn: &Connection, behind: &mut Behind, budget: u64) -> rusqlite::Result<u64> {
        let mut read = 0u64;
        while read < budget {
            let Some((t, upto)) = behind.next() else {
                let Some(&id) = behind.long.front() else { break };
                conn.execute_batch("BEGIN IMMEDIATE")?;
                let settled = (|| {
                    let due = conn.prepare_cached("SELECT 1 FROM long_due2 WHERE id = ?1")?.query_row([id], |_| Ok(())).optional()?.is_some();
                    if due { settle_long(conn, id) } else { Ok((0, None)) }
                })();
                match settled {
                    Ok((chunks, was_due)) => {
                        conn.execute_batch("COMMIT")?;
                        behind.long.pop_front();
                        behind.queued.remove(&id);
                        if let Some(t) = was_due {
                            behind.due.apply(&HashMap::from([(t, -1)]));
                        }
                        read += (chunks * LONG_CHUNK_COST).max(1);
                    }
                    Err(err) => {
                        let _ = conn.execute_batch("ROLLBACK");
                        return Err(err);
                    }
                }
                continue;
            };
            let most = STEP.min(budget - read).max(1);
            conn.execute_batch("BEGIN IMMEDIATE")?;
            let step = step(conn, t, upto, most, &behind.due);
            match step {
                Ok((got, last, flushed)) => {
                    conn.execute_batch("COMMIT")?;
                    behind.took(flushed);
                    read += got;
                    if got < most {
                        behind.remove(t);
                        // What it was streaming when its pieces ran out.
                        if behind.due.has(t) {
                            let due: Vec<i64> = conn.prepare_cached(DUE_OF)?.query_map([t], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;
                            for id in due.into_iter().rev() {
                                behind.queue_first(id);
                            }
                        }
                    } else {
                        behind.upto.insert(t, last);
                    }
                }
                Err(err) => {
                    let _ = conn.execute_batch("ROLLBACK");
                    return Err(err);
                }
            }
        }
        Ok(read)
    }

    /// Indexes at most `most` pieces of thread `t` after piece `upto`, in
    /// order: how many it read, the last, and what it did to the long
    /// entries due ([`Indexer::flush`]).
    fn step(conn: &Connection, t: i64, upto: u64, most: u64, due: &Due) -> rusqlite::Result<(u64, u64, Flushed)> {
        let mut index = Indexer::default();
        let mut stmt = conn.prepare_cached("SELECT seq, at, block, body, open FROM piece WHERE t = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3")?;
        let mut rows = stmt.query(params![t, upto as i64, most as i64])?;
        let (mut read, mut last) = (0u64, upto);
        while let Some(row) = rows.next()? {
            let (seq, at, block, body, open): (i64, i64, i64, String, bool) = (row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?);
            let (entry, ended) = match serde_json::from_str::<super::Body>(&body) {
                Ok(body) => (body.entry, matches!(body.turn, Some(pill_proto::wire::TurnMark::Ended { .. }))),
                Err(_) => (None, false),
            };
            // What a harness asked is kept beside its piece.
            let ask = match &entry {
                Some(EntryBody::Ask { .. }) => conn
                    .prepare_cached("SELECT body FROM detail WHERE t = ?1 AND seq = ?2")?
                    .query_row(params![t, seq], |row| row.get::<_, String>(0))
                    .optional()?
                    .and_then(|beside| serde_json::from_str::<super::Beside>(&beside).ok())
                    .and_then(|beside| beside.ask),
                _ => None,
            };
            index.add(t, seq as u64, at, block as u64, entry.as_ref(), ask.as_ref());
            if !open && block != 0 {
                index.closed(t, block as u64);
            }
            if ended {
                index.ended(t);
            }
            read += 1;
            last = seq as u64;
        }
        drop(rows);
        let flushed = if read > 0 { index.flush(conn, due)? } else { Flushed::default() };
        Ok((read, last, flushed))
    }

    /// A word as it is looked for: as the start of a word, and a plural's
    /// `s` let go so `dogs` finds `dog` too.
    fn term(word: &str) -> Option<String> {
        let word: String = word.chars().filter(|c| c.is_alphanumeric() || *c == '_').collect::<String>().to_lowercase();
        if word.is_empty() {
            return None;
        }
        let stem = if word.chars().count() >= 4 && word.ends_with('s') && !word.ends_with("ss") { &word[..word.len() - 1] } else { word.as_str() };
        Some(format!("\"{}\"*", stem.replace('"', "\"\"")))
    }

    /// Every word wanted.
    pub fn match_all(words: &str) -> Option<String> {
        let terms: Vec<String> = words.split(|c: char| !c.is_alphanumeric() && c != '_').filter_map(term).collect();
        (!terms.is_empty()).then(|| terms.join(" "))
    }

    /// Any of the words.
    pub fn match_any(words: &[String]) -> Option<String> {
        let terms: Vec<String> = words.iter().filter_map(|word| term(word)).collect();
        (!terms.is_empty()).then(|| terms.join(" OR "))
    }

    /// The stem a word is looked for by, for counting which words a hit holds.
    pub fn stem(word: &str) -> String {
        term(word).map(|t| t.trim_start_matches('"').trim_end_matches('*').trim_end_matches('"').replace("\"\"", "\"")).unwrap_or_default()
    }

    /// The words a match expression looks for, lower case.
    fn wanted(query: &str) -> Vec<String> {
        query
            .split_whitespace()
            .filter(|word| *word != "OR")
            .map(|word| word.trim_matches('*').trim_matches('"').replace("\"\"", "\"").to_lowercase())
            .filter(|word| !word.is_empty())
            .collect()
    }

    /// The words a match expression looks for as [`marked_window`] matches
    /// them: each as the index splits it ([`crate::past::tokens`]),
    /// [`crate::past::folded`].
    fn looked_for(query: &str) -> Vec<String> {
        use crate::past::{folded, tokens};
        wanted(query).iter().flat_map(|word| tokens(word).map(|(_, _, piece)| folded(piece)).collect::<Vec<_>>()).filter(|piece| !piece.is_empty()).collect()
    }

    /// Whether `word`, [`crate::past::folded`], starts with `want` (folded
    /// already), compared as it goes: nothing is copied.
    fn folded_starts_with(word: &str, want: &str) -> bool {
        let mut word = word.chars().filter_map(crate::past::fold);
        want.chars().all(|c| word.next() == Some(c))
    }

    /// Where, in bytes, the first word of `text` starting with one of
    /// `wanted` ([`looked_for`]) starts, as [`window_pieces`] finds it: never
    /// a word inside a redaction's mark. Read as it goes: nothing is copied.
    fn first_word_at(text: &str, wanted: &[String]) -> Option<usize> {
        use pill_record::redact::{PRIVATE_KEY, TOKEN, VALUE};
        if wanted.is_empty() {
            return None;
        }
        let mut marks: Vec<(usize, usize)> = Vec::new();
        if text.contains("[redacted") {
            marks = [PRIVATE_KEY, TOKEN, VALUE].iter().flat_map(|mark| text.match_indices(mark).map(|(at, mark)| (at, at + mark.len()))).collect();
            marks.sort_unstable();
        }
        let mut marks = marks.into_iter().peekable();
        let mut past = 0;
        for (start, _, word) in crate::past::tokens(text) {
            while let Some((from, to)) = marks.next_if(|&(from, _)| from < start) {
                if from >= past {
                    past = to;
                }
            }
            if start < past {
                continue;
            }
            if wanted.iter().any(|want| folded_starts_with(word, want)) {
                return Some(start);
            }
        }
        None
    }

    /// How much of a long text a window or an excerpt is cut from, either
    /// side of its first match, in bytes: more characters than either shows
    /// ([`EXCERPT`], at four bytes each), so neither reads the rest.
    const AROUND: usize = 4 * 1024;

    /// The part of `text` around byte `at` ([`AROUND`] either side, each end
    /// at a space where there is one, so no word is cut) that a window or an
    /// excerpt is cut from: its start and end in `text`. All of it when it
    /// is short.
    fn around(text: &str, at: usize) -> (usize, usize) {
        if text.len() <= 2 * AROUND {
            return (0, text.len());
        }
        let ceil = |mut n: usize| {
            while n < text.len() && !text.is_char_boundary(n) {
                n += 1;
            }
            n.min(text.len())
        };
        let at = ceil(at.min(text.len()));
        let mut from = ceil(at.saturating_sub(AROUND));
        if from > 0 {
            if let Some((n, c)) = text[from..at].char_indices().find(|(_, c)| c.is_whitespace()) {
                from += n + c.len_utf8();
            }
        }
        let mut to = ceil(at + AROUND);
        if to < text.len() {
            if let Some(n) = text[at..to].rfind(char::is_whitespace).filter(|n| *n > 0) {
                to = at + n;
            }
        }
        (from, to)
    }

    /// At most [`EXCERPT`] characters of what was said, around the first
    /// word looked for: a match near the end of a long message is shown,
    /// not only its start. Cut from the part around it alone ([`around`]),
    /// however long the text.
    pub(super) fn excerpt(text: &str, query: &str) -> String {
        let text = text.trim();
        let at = first_word_at(text, &looked_for(query));
        let (from, to) = around(text, at.unwrap_or(0));
        let part = &text[from..to];
        let chars: Vec<char> = part.chars().collect();
        let (cut_before, cut_after) = (from > 0, to < text.len());
        if !cut_before && !cut_after && chars.len() <= EXCERPT {
            return text.to_owned();
        }
        let first = at.map(|at| part[..at - from].chars().count());
        let start = first.map(|at| at.saturating_sub(EXCERPT / 4)).unwrap_or(0).min(chars.len().saturating_sub(EXCERPT));
        let end = (start + EXCERPT).min(chars.len());
        let mut out = String::new();
        if start > 0 || cut_before {
            out.push('…');
        }
        out.extend(&chars[start..end]);
        if end < chars.len() || cut_after {
            out.push('…');
        }
        out
    }

    /// The most characters a [`marked_window`] holds, as a curated note's
    /// or a rule's snippet does.
    const SNIPPET_MOST: usize = 240;

    /// A piece of a [`marked_window`]: a word, a redaction's mark or one
    /// character between them, as it is shown, and whether it is a word
    /// looked for.
    struct Piece {
        shown: String,
        chars: usize,
        marked: bool,
    }

    impl Piece {
        fn of(shown: String, marked: bool) -> Piece {
            Piece { chars: shown.chars().count(), shown, marked }
        }
    }

    /// `text` in [`Piece`]s: its words as the index splits them
    /// (`unicode61`), each a word looked for marked `[…]`; a redaction's
    /// mark (`[redacted token]`) whole, never a word of it marked; each
    /// character between them alone, a run of spaces, line breaks and
    /// control characters one space. Never a space first or last.
    fn window_pieces(text: &str, looked_for: impl Fn(&str) -> bool) -> Vec<Piece> {
        use pill_record::redact::{PRIVATE_KEY, TOKEN, VALUE};
        let mut marks: Vec<(usize, usize)> = [PRIVATE_KEY, TOKEN, VALUE].iter().flat_map(|mark| text.match_indices(mark).map(|(at, mark)| (at, at + mark.len()))).collect();
        marks.sort_unstable();
        let mut out: Vec<Piece> = Vec::new();
        let between = |out: &mut Vec<Piece>, gap: &str| {
            for c in gap.chars() {
                if c.is_whitespace() || c.is_control() {
                    if out.last().is_some_and(|last| last.shown != " ") {
                        out.push(Piece::of(" ".into(), false));
                    }
                } else {
                    out.push(Piece::of(c.to_string(), false));
                }
            }
        };
        let mut at = 0;
        let mut marks = marks.into_iter().peekable();
        for (start, end, _) in crate::past::tokens(text) {
            while let Some((from, to)) = marks.next_if(|&(from, _)| from < start) {
                if from >= at {
                    between(&mut out, &text[at..from]);
                    out.push(Piece::of(text[from..to].to_owned(), false));
                    at = to;
                }
            }
            if start < at {
                continue;
            }
            // A combining accent after a word is of it (`cafe\u{301}`).
            let end = end + text[end..].find(|c: char| !('\u{0300}'..='\u{036F}').contains(&c)).unwrap_or(text.len() - end);
            between(&mut out, &text[at..start]);
            let word = &text[start..end];
            out.push(if looked_for(word) { Piece::of(format!("[{word}]"), true) } else { Piece::of(word.to_owned(), false) });
            at = end;
        }
        for (from, to) in marks {
            if from >= at {
                between(&mut out, &text[at..from]);
                out.push(Piece::of(text[from..to].to_owned(), false));
                at = to;
            }
        }
        between(&mut out, &text[at..]);
        if out.last().is_some_and(|last| last.shown == " ") {
            out.pop();
        }
        out
    }

    /// A snippet of `text` (its secrets already redacted) as the index
    /// gives one: what is around the first word looked for, each word
    /// looked for marked `[…]`, `…` where it is cut, on one line and at
    /// most [`SNIPPET_MOST`] characters. Words are matched as the index
    /// matches them (`unicode61`, accents dropped: `cafe` finds `café`,
    /// `db_password` is `db` and `password`), only the word marked
    /// (`[osprey].`); a redaction's mark is never cut nor marked within.
    /// Made where the index's own would be cut from the text before its
    /// secrets went. Cut from the part around the first word looked for
    /// alone ([`around`]), however long the text.
    pub(super) fn marked_window(text: &str, query: &str) -> String {
        let wanted = looked_for(query);
        let (from, to) = around(text, first_word_at(text, &wanted).unwrap_or(0));
        let mut shown = window_of(&text[from..to], &wanted);
        if from > 0 && !shown.starts_with('…') {
            shown.insert(0, '…');
        }
        if to < text.len() && !shown.ends_with('…') {
            shown.push('…');
        }
        shown
    }

    /// [`marked_window`] cut from all of `text`, however long.
    #[cfg(test)]
    pub(super) fn whole_window(text: &str, query: &str) -> String {
        window_of(text, &looked_for(query))
    }

    /// [`marked_window`] of all of `text`, for the words `wanted`
    /// ([`looked_for`]).
    fn window_of(text: &str, wanted: &[String]) -> String {
        let pieces = window_pieces(text, |word| wanted.iter().any(|want| folded_starts_with(word, want)));
        let Some(hit) = pieces.iter().position(|piece| piece.marked).or((!pieces.is_empty()).then_some(0)) else {
            return String::new();
        };
        // Room for a `…` either side.
        let room = SNIPPET_MOST - 2;
        let lead = if hit > 0 { "…" } else { "" };
        let first = &pieces[hit];
        if first.chars > room {
            // One word longer than the room: its start, its mark closed.
            let word = if first.marked { &first.shown[1..first.shown.len() - 1] } else { first.shown.as_str() };
            let kept: String = word.chars().take(room - if first.marked { 2 } else { 0 }).collect();
            return if first.marked { format!("{lead}[{kept}]…") } else { format!("{lead}{kept}…") };
        }
        // Grown a piece at a time either side of it, while there is room.
        let (mut from, mut to, mut used) = (hit, hit + 1, first.chars);
        let (mut back, mut on) = (true, true);
        while back || on {
            if back {
                match from.checked_sub(1).map(|at| pieces[at].chars) {
                    Some(chars) if used + chars <= room => (from, used) = (from - 1, used + chars),
                    _ => back = false,
                }
            }
            if on {
                match pieces.get(to).map(|piece| piece.chars) {
                    Some(chars) if used + chars <= room => (to, used) = (to + 1, used + chars),
                    _ => on = false,
                }
            }
        }
        let shown: String = pieces[from..to].iter().map(|piece| piece.shown.as_str()).collect();
        format!("{}{}{}", if from > 0 { "…" } else { "" }, shown.trim(), if to < pieces.len() { "…" } else { "" })
    }

    /// One thing said that `threads.search` found.
    #[derive(Clone, Debug, PartialEq, Serialize)]
    pub struct ThreadHit {
        /// Its row in the index: with `at`, where the next page starts.
        pub id: i64,
        pub thread: ThreadId,
        /// Its first piece and its last (the same for a message).
        pub seq: u64,
        pub last_seq: u64,
        /// `message` (from a member, a contact, another thread or the
        /// system), `text` (the agent's words), `consult` (a second
        /// opinion asked of a model), `peer_ask` or `peer_answer` (a
        /// question between threads, and its answer).
        pub kind: String,
        /// `member:<id>`, `contact:<id>`, `thread:<id>`, `system` or `agent`.
        pub speaker: String,
        /// When its latest piece was written: it moves on while the entry
        /// grows (a block still streaming, a consult answered).
        pub at: Millis,
        /// The words searched for, in context, each `[marked]`.
        pub snippet: String,
        /// What was said, up to [`EXCERPT`] characters around the match.
        pub excerpt: String,
    }

    /// A match expression held to the words said (`text`), never a
    /// thread's token nor a camelCase part.
    fn in_text(query: &str) -> String {
        format!("text : ({query})")
    }

    /// The entries (never chunks) a Memory match expression finds, as the
    /// CTE `entry(id, r, score)`: each entry once, with its best chunk's row
    /// (`r`) and that row's BM25 (`score`, lower is better), scored row by
    /// row and grouped by entry before any limit applies, so a long entry
    /// matching in many chunks takes one place. The index matches the
    /// expression chunk by chunk, as it does any row, with its own AND (one
    /// cursor, however common the words). Words all wanted (`match_all`)
    /// that no one chunk holds together, far apart in one long entry, are
    /// found by the entry's words whole (`long_fts2`, matched the same way
    /// with the same cursor): only entries no chunk found, each scored by
    /// that row and given by its first chunk's row. An entry still growing
    /// is found by its chunks until it stops ([`settle_long`]). Its named
    /// parameters, to bind beside the query's own.
    fn entry_cte(query: &str) -> (String, Vec<(String, String)>) {
        let binds = vec![(":any".to_owned(), in_text(query))];
        let chunks = "SELECT rowid AS r, bm25(piece_fts2, 0.0, 1.0, 0.0) AS score FROM piece_fts2 WHERE piece_fts2 MATCH :any";
        // One word, or any of them: a chunk with it finds its entry already.
        if wanted(query).len() < 2 || query.contains(" OR ") {
            let cte = format!("hit AS MATERIALIZED ({chunks}), entry AS (SELECT r >> {CHUNK_BITS} AS id, r, min(score) AS score FROM hit GROUP BY r >> {CHUNK_BITS})");
            return (cte, binds);
        }
        // The long entries' rows beside the chunks', as their first chunk's
        // row and grouped with them in one pass: scored past every chunk
        // ([`LONG_SCORE`]), so an entry a chunk found keeps that chunk's row
        // and score, and one found by its words whole alone keeps theirs.
        let cte = format!(
            "hit AS MATERIALIZED ({chunks} \
               UNION ALL SELECT long_fts2.rowid << {CHUNK_BITS}, bm25(long_fts2) + {LONG_SCORE:.1} FROM long_fts2 \
               JOIN said2 ls ON ls.id = long_fts2.rowid AND ls.long = 1 WHERE long_fts2 MATCH :any), \
             grouped AS (SELECT r >> {CHUNK_BITS} AS id, r, min(score) AS score FROM hit GROUP BY r >> {CHUNK_BITS}), \
             entry AS (SELECT id, r, CASE WHEN score >= {half:.1} THEN score - {LONG_SCORE:.1} ELSE score END AS score FROM grouped)",
            half = LONG_SCORE / 2.0
        );
        (cte, binds)
    }

    /// CTE `entry(id, r)`: each entry [`entry_cte`] finds, once, with one of
    /// its rows (the lowest: a chunk's, or its first chunk's when found by
    /// its words whole), and no score: for a search held to newest first
    /// ([`search_threads`]), which never ranks, so no row is scored and no
    /// hit is kept apart before it is grouped. The same entries as
    /// [`entry_cte`] finds, matched the same way. Its named parameters, to
    /// bind beside the query's own.
    fn entry_unscored_cte(query: &str) -> (String, Vec<(String, String)>) {
        let binds = vec![(":any".to_owned(), in_text(query))];
        let chunks = "SELECT rowid FROM piece_fts2 WHERE piece_fts2 MATCH :any";
        let hit = if wanted(query).len() < 2 || query.contains(" OR ") {
            chunks.to_owned()
        } else {
            format!("{chunks} UNION ALL SELECT long_fts2.rowid << {CHUNK_BITS} FROM long_fts2 JOIN said2 ls ON ls.id = long_fts2.rowid AND ls.long = 1 WHERE long_fts2 MATCH :any")
        };
        let cte = format!("hit(r) AS ({hit}), entry AS (SELECT r >> {CHUNK_BITS} AS id, min(r) AS r FROM hit GROUP BY r >> {CHUNK_BITS})");
        (cte, binds)
    }

    /// What a long entry's row adds to its BM25 while entries are grouped
    /// ([`entry_cte`]): more than any score (they are below zero), taken
    /// off again after.
    const LONG_SCORE: f64 = 1e9;

    /// The entries a Memory match expression finds ([`entry_cte`]), each
    /// once, before any is read.
    #[cfg(test)]
    pub(super) fn entry_ids(conn: &Connection, query: &str) -> rusqlite::Result<Vec<i64>> {
        let (cte, binds) = entry_cte(query);
        let mut stmt = conn.prepare(&format!("WITH {cte} SELECT id FROM entry"))?;
        let rows = stmt.query_map(named(&binds, &[]).as_slice(), |row| row.get(0))?;
        rows.collect()
    }

    /// Runs `sql` with `binds` and `more` named parameters.
    pub(super) fn named<'a>(binds: &'a [(String, String)], more: &'a [(&'a str, &'a dyn rusqlite::ToSql)]) -> Vec<(&'a str, &'a dyn rusqlite::ToSql)> {
        binds.iter().map(|(name, value)| (name.as_str(), value as &dyn rusqlite::ToSql)).chain(more.iter().copied()).collect()
    }

    /// An entry's text as Memory shows it, from the chunk at `rowid` (its
    /// text, `chunk`): whole, made again from its chunks when it has more
    /// than one, so a secret across a chunk's edge is redacted with what
    /// is before it (a key's header) before any window of it is cut.
    fn whole_text(conn: &Connection, rowid: i64, chunk: String) -> rusqlite::Result<String> {
        let (id, n) = of_rowid(rowid);
        if n == 0 && chunk.len() + 4 < CHUNK {
            return Ok(chunk);
        }
        text_of(conn, id)
    }

    fn chunk_text(conn: &Connection, rowid: i64) -> rusqlite::Result<String> {
        conn.prepare_cached("SELECT text FROM piece_fts2 WHERE rowid = ?1")?.query_row([rowid], |row| row.get(0))
    }

    /// The threads [`search_threads`] is held to, as the JSON array of
    /// `{t, s}` its query reads: each thread once (asked for twice, from its
    /// lowest floor; none is the lowest), so no hit is given twice.
    fn allowed_json(threads: &[(ThreadId, Option<Millis>)]) -> String {
        let mut floors: HashMap<&str, Option<Millis>> = HashMap::with_capacity(threads.len());
        for (thread, since) in threads {
            floors.entry(thread.as_str()).and_modify(|floor| *floor = floor.zip(*since).map(|(a, b)| a.min(b))).or_insert(*since);
        }
        let allowed: Vec<serde_json::Value> = floors.into_iter().map(|(thread, since)| serde_json::json!({ "t": thread, "s": since })).collect();
        serde_json::to_string(&allowed).unwrap_or_else(|_| "[]".to_owned())
    }

    /// [`search_threads`]'s query. The threads allowed are read from their
    /// JSON once, before any hit, each to its row by `thread`'s own index
    /// (`MATERIALIZED`): never again for each hit, which reading thousands
    /// of threads for each of thousands of hits made too slow to answer.
    /// Each hit's thread is then found among them by its row (`a.t_id`).
    /// With the query's named parameters, to bind beside `:allowed`,
    /// `:after_at`, `:after_id` and `:most`.
    pub(super) fn threads_sql(query: &str) -> (String, Vec<(String, String)>) {
        let (cte, binds) = entry_unscored_cte(query);
        let sql = format!(
            "WITH allowed(t_id, thread, since) AS MATERIALIZED (\
               SELECT t.id, t.thread, json_extract(j.value, '$.s') FROM json_each(:allowed) j \
               JOIN thread t ON t.thread = json_extract(j.value, '$.t')), {cte} \
             SELECT s.id, a.thread, s.seq, s.last_seq, s.kind, s.speaker, s.at, e.r \
             FROM entry e JOIN said2 s ON s.id = e.id JOIN allowed a ON a.t_id = s.t \
             WHERE s.kind IN {MEMORY_KINDS} AND (a.since IS NULL OR s.first_at >= a.since) \
             AND (:after_at IS NULL OR s.at < :after_at OR (s.at = :after_at AND s.id < :after_id)) \
             ORDER BY s.at DESC, s.id DESC LIMIT :most"
        );
        (sql, binds)
    }

    /// [`super::Transcripts::search_threads`]: newest first, held to
    /// `threads` and each one's floor in the query itself (a JSON array of
    /// `{t, s}`, so any number fits), so matches in threads left out, or
    /// before a floor, never take the place of those asked for. One hit
    /// per entry, whichever of its chunks hold the words.
    pub(super) fn search_threads(conn: &Connection, query: &str, threads: &[(ThreadId, Option<Millis>)], cursor: Option<(Millis, i64)>, limit: usize) -> rusqlite::Result<(Vec<ThreadHit>, bool)> {
        if threads.is_empty() {
            return Ok((Vec::new(), false));
        }
        let (sql, binds) = threads_sql(query);
        let mut stmt = conn.prepare_cached(&sql)?;
        let allowed = allowed_json(threads);
        let (after_at, after_id) = (cursor.map(|(at, _)| at), cursor.map(|(_, id)| id));
        let most = (limit as i64).saturating_add(1);
        let more_binds: [(&str, &dyn rusqlite::ToSql); 4] = [(":allowed", &allowed), (":after_at", &after_at), (":after_id", &after_id), (":most", &most)];
        let mut rows = stmt.query(named(&binds, &more_binds).as_slice())?;
        let mut hits: Vec<ThreadHit> = Vec::new();
        let mut more = false;
        while let Some(row) = rows.next()? {
            if hits.len() == limit {
                more = true;
                break;
            }
            let thread: String = row.get(1)?;
            let Ok(thread) = ThreadId::parse(&thread) else { continue };
            let rowid: i64 = row.get(7)?;
            let text = whole_text(conn, rowid, chunk_text(conn, rowid)?)?;
            // Its secrets go before any window of it is cut.
            let safe = pill_record::redact::secrets(&text);
            hits.push(ThreadHit {
                id: row.get(0)?,
                thread,
                seq: row.get::<_, i64>(2)? as u64,
                last_seq: row.get::<_, i64>(3)? as u64,
                kind: row.get(4)?,
                speaker: row.get(5)?,
                at: row.get(6)?,
                snippet: marked_window(&safe, query),
                excerpt: excerpt(&safe, query),
            });
        }
        Ok((hits, more))
    }

    /// The kinds Find looks in by default.
    pub const FIND_KINDS: &[&str] = &["message", "text", "consult", "peer_ask", "peer_answer", "ask", "marker", "page"];
    /// The most matches Find counts for its totals (`total_matches`): past
    /// it, or [`FIND_COUNT_MOST`] entries, or [`FIND_COUNT_TIME`], the totals
    /// are what was counted (`total_exact` false).
    pub const FIND_COUNT_MATCHES: u64 = 1_000;
    pub const FIND_COUNT_MOST: usize = 5_000;
    const FIND_COUNT_TIME: std::time::Duration = std::time::Duration::from_millis(20);
    /// The most entries one page of Find's scan reads (a query the index
    /// cannot look for: [`needs_scan`], or one it found nothing for), or the
    /// longest it reads for: past either the page ends, and its cursor goes
    /// on from there.
    pub const FIND_SCAN_MOST: usize = 4_000;
    const FIND_SCAN_TIME: std::time::Duration = std::time::Duration::from_millis(40);
    /// The most of a query's words the index is asked for (the longest);
    /// what is found is checked against the whole query anyway.
    const FIND_TERMS_MOST: usize = 6;
    /// The most matches of an entry whose places are kept, for its snippet.
    const FIND_MARKS_KEPT: usize = 256;

    /// One thread Find looks in.
    #[derive(Clone, Debug, Default)]
    pub struct FindScope {
        pub thread: Option<ThreadId>,
        /// What was first said before this is not found; none, from the start.
        pub since: Option<Millis>,
        /// Its versions ([`pill_proto::Thread::versions`]): empty, one.
        pub versions: Vec<ThreadVersion>,
        /// The asks and pages shown in it whose title holds the query, by
        /// their ids, with the title: found by the caller in the record.
        pub titled: Vec<(String, String)>,
    }

    /// Where a page of Find goes on from: after entry `id` of the scope at
    /// `scope` (entries below it), read through the index or, `scan`, one
    /// by one. `unfound`: through the index with nothing found on any page
    /// before, so once it has no more, each entry is read from the start.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct FindCursor {
        pub scope: usize,
        pub id: i64,
        pub scan: bool,
        pub unfound: bool,
    }

    /// What Find is asked.
    #[derive(Clone, Debug, Default)]
    pub struct FindQuery {
        /// What to find, as written.
        pub needle: String,
        pub scopes: Vec<FindScope>,
        pub include_tools: bool,
        pub include_earlier_versions: bool,
        pub cursor: Option<FindCursor>,
        pub limit: usize,
        /// The most entries a page reads, of a scan or of the index's
        /// candidates: [`FIND_SCAN_MOST`] when left out.
        pub scan_most: Option<usize>,
    }

    /// One entry Find found.
    #[derive(Clone, Debug, PartialEq, Serialize)]
    pub struct FindHit {
        /// Its thread, by its place among [`FindQuery::scopes`].
        pub scope: usize,
        /// Its entry: with `scope`, where the next page starts.
        pub id: i64,
        pub seq: u64,
        pub last_seq: u64,
        pub block: u64,
        pub at: Millis,
        pub kind: String,
        pub speaker: String,
        pub snippet: String,
        /// Where each match marked in `snippet` is, in its characters: from
        /// the first after its `[` to the one before its `]`.
        pub snippet_matches: Vec<[u32; 2]>,
        pub match_count: u32,
        pub superseded: bool,
        pub version: Option<u32>,
    }

    /// A page of Find.
    #[derive(Clone, Debug, Default, PartialEq, Serialize)]
    pub struct FindPage {
        pub hits: Vec<FindHit>,
        pub total_matches: u64,
        pub total_exact: bool,
        pub other_versions_hits: u32,
        pub has_more: bool,
        /// Where the next page starts, when there is one.
        #[serde(skip)]
        pub next: Option<FindCursor>,
        /// Found by reading entries one by one, not through the index.
        pub scanned: bool,
    }

    /// The letters Arabic writes before a word, joined to it: `و` (and), `ف`
    /// (so), `ب` `ك` `ل` (in, as, for), `س` (will), the article `ال`, and
    /// how they go together (`وال`, `بال`, `لل` for `ل` and `ال`).
    const ARABIC_PREFIXES: &[&str] = &[
        "و", "ف", "ب", "ك", "ل", "س", "ال", "وال", "فال", "بال", "كال", "لل", "وب", "ول", "وك", "فب", "فل", "فك", "وس", "فس", "وبال", "وكال", "ولل", "فبال",
        "فكال", "فلل",
    ];
    /// The letters Hebrew writes before a word, joined to it: `ו` (and), `ה`
    /// (the), `ב` `כ` `ל` `מ` (in, as, to, from), `ש` (that), and how they go
    /// together (`וה`, `שב`, `כש`, `וכש`).
    const HEBREW_PREFIXES: &[&str] =
        &["ו", "ה", "ב", "כ", "ל", "מ", "ש", "וה", "וב", "וכ", "ול", "ומ", "וש", "שה", "שב", "שכ", "של", "שמ", "מה", "כש", "לכש", "וכש", "ומה"];

    /// The prefixes `word`'s script joins to the start of a word
    /// ([`ARABIC_PREFIXES`], [`HEBREW_PREFIXES`]), so it is a word's start in
    /// the index only after them; none for any other script.
    fn joined_prefixes(word: &str) -> &'static [&'static str] {
        match word.chars().next() {
            Some('\u{0600}'..='\u{06FF}' | '\u{0750}'..='\u{077F}' | '\u{08A0}'..='\u{08FF}' | '\u{FB50}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}') => ARABIC_PREFIXES,
            Some('\u{0590}'..='\u{05FF}' | '\u{FB1D}'..='\u{FB4F}') => HEBREW_PREFIXES,
            _ => &[],
        }
    }

    /// The index's candidates for `needle`: the start of each of its words,
    /// in the words said or their camelCase parts, and for a word of Arabic
    /// or Hebrew, its start after each prefix those scripts join to a word
    /// ([`joined_prefixes`]: `كتاب` finds `الكتاب` and `وبالكتاب`). A word
    /// followed in the needle by ASCII space or punctuation (where
    /// `unicode61` ends a word) is asked for whole, never as a longer
    /// word's start (`the` in `the store` is never `there`); the last word,
    /// or one followed by anything else, by its start. A word said twice
    /// (case and accents aside) is asked for once. A word of one or two
    /// characters is left out where there is a longer one, and at most the
    /// [`FIND_TERMS_MOST`] longest are asked for: what is found is checked
    /// against the whole needle. None when it has no word (only
    /// punctuation).
    pub fn find_terms(needle: &str) -> Option<String> {
        // Each word, first said first, and whether it may be a longer
        // word's start.
        let mut words: Vec<(&str, bool)> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        for (_, end, word) in crate::past::tokens(needle) {
            let prefix = !needle[end..].chars().next().is_some_and(|c| c.is_ascii_whitespace() || c.is_ascii_punctuation());
            let key = crate::past::folded(word);
            match seen.iter().position(|said| *said == key) {
                Some(at) => words[at].1 |= prefix,
                None => {
                    seen.push(key);
                    words.push((word, prefix));
                }
            }
        }
        if words.is_empty() {
            return None;
        }
        if words.iter().any(|(word, _)| word.chars().count() >= 3) {
            words.retain(|(word, _)| word.chars().count() >= 3);
        }
        if words.len() > FIND_TERMS_MOST {
            let mut longest: Vec<usize> = (0..words.len()).collect();
            longest.sort_by_key(|&at| std::cmp::Reverse(words[at].0.chars().count()));
            longest.truncate(FIND_TERMS_MOST);
            longest.sort_unstable();
            words = longest.into_iter().map(|at| words[at]).collect();
        }
        let quoted = |word: &str, prefix: bool| format!("\"{}\"{}", word.replace('"', "\"\""), if prefix { "*" } else { "" });
        let terms: Vec<String> = words
            .iter()
            .map(|&(word, prefix)| match joined_prefixes(word) {
                [] => quoted(word, prefix),
                joined => format!(
                    "({})",
                    std::iter::once(quoted(word, prefix)).chain(joined.iter().map(|joined| quoted(&format!("{joined}{word}"), prefix))).collect::<Vec<_>>().join(" OR ")
                ),
            })
            .collect();
        Some(format!("{{text alt}} : ({})", terms.join(" AND ")))
    }

    /// Whether a character is of a script written without spaces between
    /// words (Chinese, Japanese, Thai, Lao, Khmer, Myanmar): the index holds
    /// a run of it as one word, so a word inside one is never a word's start.
    fn unspaced(c: char) -> bool {
        matches!(c,
            '\u{0E00}'..='\u{0EFF}' | '\u{1000}'..='\u{109F}' | '\u{1780}'..='\u{17FF}' | '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{20000}'..='\u{2FFFF}')
    }

    /// Whether Find reads entries one by one for `needle` rather than ask
    /// the index: it has no word ([`find_terms`]: `=>`, `::`), or is of a
    /// script written without spaces ([`unspaced`]).
    pub fn needs_scan(needle: &str) -> bool {
        find_terms(needle).is_none() || needle.chars().any(unspaced)
    }

    /// A needle as Find compares it (case and accents aside), matched in a
    /// text in one pass (Knuth-Morris-Pratt), holding no more than itself.
    pub struct Needle {
        pat: Vec<char>,
        fail: Vec<usize>,
    }

    impl Needle {
        pub fn new(needle: &str) -> Needle {
            let pat: Vec<char> = needle.chars().filter_map(crate::past::fold).collect();
            let mut fail = vec![0usize; pat.len()];
            let mut k = 0;
            for i in 1..pat.len() {
                while k > 0 && pat[i] != pat[k] {
                    k = fail[k - 1];
                }
                if pat[i] == pat[k] {
                    k += 1;
                }
                fail[i] = k;
            }
            Needle { pat, fail }
        }

        pub fn is_empty(&self) -> bool {
            self.pat.is_empty()
        }

        /// How many times it is in `text`, apart from each other, and where
        /// the first `keep` are: each as its first character and the one
        /// after its last, in `text`'s characters.
        pub fn scan(&self, text: &str, keep: usize) -> (u32, Vec<(usize, usize)>) {
            let m = self.pat.len();
            if m == 0 {
                return (0, Vec::new());
            }
            // Where each of the last `m` characters compared is in `text`.
            let mut ring = vec![0usize; m];
            let (mut k, mut compared, mut count, mut found) = (0usize, 0usize, 0u32, Vec::new());
            for (n, c) in text.chars().enumerate() {
                let Some(c) = crate::past::fold(c) else { continue };
                ring[compared % m] = n;
                compared += 1;
                while k > 0 && c != self.pat[k] {
                    k = self.fail[k - 1];
                }
                if c == self.pat[k] {
                    k += 1;
                }
                if k == m {
                    count = count.saturating_add(1);
                    if found.len() < keep {
                        found.push((ring[(compared - m) % m], n + 1));
                    }
                    k = 0;
                }
            }
            (count, found)
        }
    }

    /// At most [`SNIPPET_MOST`] characters of `text` around its first match
    /// (`found`, in `text`'s characters), each match wholly in it
    /// `[marked]`, `…` where it is cut, on one line; and where each marked
    /// match is in it. Reads `text` once, up to the window's end.
    pub fn find_snippet(text: &str, found: &[(usize, usize)]) -> (String, Vec<[u32; 2]>) {
        let room = SNIPPET_MOST - 1;
        let Some(&(first, first_end)) = found.first() else {
            let mut shown = String::new();
            let mut cut = false;
            for (n, c) in text.chars().enumerate() {
                if n >= room {
                    cut = true;
                    break;
                }
                shown.push(c);
            }
            let shown = one_line(&shown);
            return (if cut { format!("{shown}…") } else { shown }, Vec::new());
        };
        // A third of what is left before the match, the rest after it.
        let before = (SNIPPET_MOST - 4).saturating_sub(first_end - first) / 3;
        let start = first.saturating_sub(before);
        let mut chars = text.chars().skip(start).peekable();
        let (mut out, mut used, mut marks) = (String::new(), 0usize, Vec::new());
        if start > 0 {
            out.push('…');
            used += 1;
        }
        let mut pending = found.iter().filter(|(from, _)| *from >= start).peekable();
        // A blank first is never shown.
        let mut space = true;
        let mut at = start;
        let mut whole = true;
        while let Some(&c) = chars.peek() {
            if let Some(&&(from, to)) = pending.peek() {
                if from == at {
                    let unit = to - from + 2;
                    // The first match is shown, cut if it must be.
                    if used + unit > room && at != first {
                        whole = false;
                        break;
                    }
                    out.push('[');
                    let inside = used + 1;
                    let shown_most = room.saturating_sub(used + 2);
                    let mut shown = 0;
                    while at < to {
                        let Some(c) = chars.next() else { break };
                        if shown < shown_most {
                            out.push(if c.is_whitespace() || c.is_control() { ' ' } else { c });
                            shown += 1;
                        }
                        at += 1;
                    }
                    out.push(']');
                    marks.push([inside as u32, (inside + shown) as u32]);
                    used += shown + 2;
                    pending.next();
                    space = false;
                    continue;
                }
            }
            let blank = c.is_whitespace() || c.is_control();
            if !(blank && space) {
                if used + 1 > room {
                    whole = false;
                    break;
                }
                out.push(if blank { ' ' } else { c });
                used += 1;
            }
            space = blank;
            chars.next();
            at += 1;
        }
        if out.ends_with(' ') {
            out.pop();
        }
        if !whole {
            out.push('…');
        }
        (out, marks)
    }

    fn one_line(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// The version whose own pieces hold `seq`, for a thread with versions.
    fn own_version(versions: &[ThreadVersion], seq: u64) -> Option<u32> {
        versions.iter().filter(|v| v.from.is_some_and(|from| seq >= from && seq <= v.until.unwrap_or(u64::MAX))).map(|v| v.n).max()
    }

    /// One candidate entry, newest first within a thread.
    struct Candidate {
        id: i64,
        /// Its only chunk's text, when the index gave it and it has no more.
        text: Option<String>,
        /// Its title, for an ask or a page whose title holds the query.
        title: Option<String>,
    }

    /// The titled entities of thread `t` ([`FindScope::titled`]) below
    /// entry `below`, by their entries, newest first.
    fn titled_entries(conn: &Connection, t: i64, scope: &FindScope, below: i64) -> rusqlite::Result<Vec<(i64, String)>> {
        let mut titled = Vec::new();
        for (key, title) in &scope.titled {
            let id: Option<i64> = conn.prepare_cached("SELECT id FROM said2 WHERE t = ?1 AND key = ?2")?.query_row(params![t, format!("e{key}")], |row| row.get(0)).optional()?;
            if let Some(id) = id.filter(|id| *id < below) {
                titled.push((id, title.clone()));
            }
        }
        titled.sort_by_key(|entry| std::cmp::Reverse(entry.0));
        Ok(titled)
    }

    const WALK: &str = "SELECT rowid, text FROM piece_fts2 WHERE piece_fts2 MATCH ?1 AND rowid < ?2 ORDER BY rowid DESC";

    /// The candidates of one thread, newest entry first, below an entry:
    /// the index's, read by one statement as it goes (one per entry,
    /// however many of its chunks hold the words), and the titled
    /// entities', merged.
    struct Walk<'s> {
        rows: rusqlite::Rows<'s>,
        peeked: Option<(i64, String)>,
        done: bool,
        titled: std::collections::VecDeque<(i64, String)>,
        last: Option<i64>,
    }

    impl<'s> Walk<'s> {
        fn new(stmt: &'s mut rusqlite::CachedStatement<'_>, t: i64, terms: &str, titled: Vec<(i64, String)>, below: i64) -> rusqlite::Result<Walk<'s>> {
            let bound = if below == i64::MAX { i64::MAX } else { chunk_rowid(below, 0) };
            let rows = stmt.query(params![format!("t_tok : {} AND {terms}", thread_token(t)), bound])?;
            Ok(Walk { rows, peeked: None, done: false, titled: titled.into(), last: None })
        }

        fn peek(&mut self) -> rusqlite::Result<Option<i64>> {
            if self.peeked.is_none() && !self.done {
                match self.rows.next()? {
                    Some(row) => self.peeked = Some((row.get(0)?, row.get(1)?)),
                    None => self.done = true,
                }
            }
            Ok(self.peeked.as_ref().map(|(rowid, _)| of_rowid(*rowid).0))
        }

        fn next(&mut self) -> rusqlite::Result<Option<Candidate>> {
            loop {
                let from_index = self.peek()?;
                let from_title = self.titled.front().map(|(id, _)| *id);
                let take_index = match (from_index, from_title) {
                    (None, None) => return Ok(None),
                    (Some(id), Some(title)) => id > title,
                    (index, _) => index.is_some(),
                };
                let candidate = if take_index {
                    let (rowid, text) = self.peeked.take().expect("a row");
                    let (id, n) = of_rowid(rowid);
                    // A chunk shorter than a whole one, and the first, is
                    // the entry's only chunk.
                    let only = n == 0 && text.len() + 4 < CHUNK;
                    Candidate { id, text: only.then_some(text), title: None }
                } else {
                    let (id, title) = self.titled.pop_front().expect("a title");
                    Candidate { id, text: None, title: Some(title) }
                };
                if self.last == Some(candidate.id) {
                    continue;
                }
                self.last = Some(candidate.id);
                return Ok(Some(candidate));
            }
        }
    }

    /// What a candidate is, once checked: none when it is not one Find
    /// gives (another kind, said before the floor, the needle not in it).
    /// Its snippet only when `shown` (a page, not the totals).
    fn checked(conn: &Connection, candidate: Candidate, scope: &FindScope, query: &FindQuery, needle: &Needle, n: usize, shown: bool) -> rusqlite::Result<Option<FindHit>> {
        let meta = conn
            .prepare_cached("SELECT seq, last_seq, block, first_at, at, kind, speaker FROM said2 WHERE id = ?1")?
            .query_row([candidate.id], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?, row.get::<_, i64>(3)?, row.get::<_, i64>(4)?, row.get::<_, String>(5)?, row.get::<_, String>(6)?))
            })
            .optional()?;
        let Some((seq, last_seq, block, first_at, at, kind, speaker)) = meta else { return Ok(None) };
        let wanted = FIND_KINDS.contains(&kind.as_str()) || (query.include_tools && kind == "action");
        if !wanted || scope.since.is_some_and(|since| first_at < since) {
            return Ok(None);
        }
        let words = match candidate.text {
            Some(text) => text,
            None => text_of(conn, candidate.id)?,
        };
        let text = match candidate.title {
            Some(title) if words.trim().is_empty() => title,
            Some(title) => format!("{title}\n{words}"),
            None => words,
        };
        // Its secrets go before anything is counted or shown, the whole
        // entry at once: a query never tells what a secret holds.
        let safe = pill_record::redact::secrets(&text);
        let (match_count, found) = needle.scan(&safe, if shown { FIND_MARKS_KEPT } else { 0 });
        if match_count == 0 {
            return Ok(None);
        }
        let seq = seq as u64;
        let versions = &scope.versions;
        let superseded = !versions.is_empty() && !ThreadVersion::shows(versions, ThreadVersion::current(versions), seq);
        let (snippet, snippet_matches) = if shown { find_snippet(&safe, &found) } else { (String::new(), Vec::new()) };
        Ok(Some(FindHit {
            scope: n,
            id: candidate.id,
            seq,
            last_seq: last_seq as u64,
            block: block as u64,
            at,
            kind,
            speaker,
            snippet,
            snippet_matches,
            match_count,
            superseded,
            version: if versions.is_empty() { None } else { own_version(versions, seq) },
        }))
    }

    /// Each scope's thread's number here: none for one the store never had.
    fn numbers(conn: &Connection, scopes: &[FindScope]) -> rusqlite::Result<Vec<Option<i64>>> {
        let mut out = Vec::with_capacity(scopes.len());
        for scope in scopes {
            let t = match &scope.thread {
                Some(thread) => conn.prepare_cached("SELECT id FROM thread WHERE thread = ?1")?.query_row([thread.as_str()], |row| row.get(0)).optional()?,
                None => None,
            };
            out.push(t);
        }
        Ok(out)
    }

    /// [`super::Transcripts::find`]: a page of hits from the cursor on, the
    /// origin's first then each scope's in order, newest entry first within
    /// each (an entry's id follows the order its first piece was said in),
    /// and the totals.
    ///
    /// Through the index first, each thread read by its own token (no other
    /// thread's words are read): the totals then count every scope from the
    /// start, up to [`FIND_COUNT_MATCHES`] matches, [`FIND_COUNT_MOST`]
    /// entries or [`FIND_COUNT_TIME`]. A needle the index cannot look for
    /// ([`needs_scan`]), or one it found nothing for in all its candidates
    /// (a match inside a word: `4a2f` in `0x4a2f`), is looked for in each
    /// entry one by one instead ([`FindPage::scanned`]): a page reads at most
    /// [`FIND_SCAN_MOST`] entries or for [`FIND_SCAN_TIME`], its cursor
    /// going on from where it stopped, and its totals count what it read
    /// (exact only for a first page that read every entry). Candidates the
    /// budget splits over pages with none found yet say so in their cursor
    /// (`unfound`), so the page that reads the last of them reads each entry
    /// from the start instead. Where the index finds the needle at a word's
    /// start, a match only inside a word (`test` in `pytest`) is not given.
    pub(super) fn find(conn: &Connection, query: &FindQuery) -> rusqlite::Result<FindPage> {
        let needle = Needle::new(&query.needle);
        let mut page = FindPage { total_exact: true, ..FindPage::default() };
        if needle.is_empty() {
            return Ok(page);
        }
        let numbers = numbers(conn, &query.scopes)?;
        let scanning = query.cursor.is_some_and(|cursor| cursor.scan);
        if let Some(terms) = find_terms(&query.needle).filter(|_| !scanning && !needs_scan(&query.needle)) {
            // Nothing found on any page before this one.
            let unfound = query.cursor.is_none_or(|cursor| cursor.unfound);
            let counted_all = indexed(conn, query, &needle, &numbers, &terms, &mut page)?;
            let nothing = page.hits.is_empty() && page.total_matches == 0 && page.other_versions_hits == 0;
            if !(unfound && nothing) {
                return Ok(page);
            }
            // A page the budget ended early goes on from its cursor, still
            // with nothing found, unless the totals read every candidate.
            if page.has_more && !counted_all {
                if let Some(next) = page.next.as_mut() {
                    next.unfound = true;
                }
                return Ok(page);
            }
            // The index has nothing: each entry, from the start.
            let from_start = FindQuery { cursor: None, ..query.clone() };
            page = FindPage { total_exact: true, ..FindPage::default() };
            scanned(conn, &from_start, &needle, &numbers, &mut page)?;
            page.scanned = true;
            return Ok(page);
        }
        scanned(conn, query, &needle, &numbers, &mut page)?;
        page.scanned = true;
        Ok(page)
    }

    /// A hit counted in the totals: whether it is one a page gives (an
    /// earlier version's only when asked for; counted apart either way).
    fn tally(page: &mut FindPage, hit: &FindHit, query: &FindQuery) -> bool {
        if hit.superseded {
            page.other_versions_hits = page.other_versions_hits.saturating_add(1);
            if !query.include_earlier_versions {
                return false;
            }
        }
        page.total_matches += u64::from(hit.match_count);
        true
    }

    /// Whether the totals have counted as far as is cheap: `read`
    /// candidates, or the matches counted, or since `started`.
    fn counted_enough(read: usize, query: &FindQuery, page: &FindPage, started: std::time::Instant) -> bool {
        read >= FIND_COUNT_MOST + query.limit || page.total_matches >= FIND_COUNT_MATCHES || started.elapsed() >= FIND_COUNT_TIME
    }

    /// Find through the index ([`find`]): whether its totals read every
    /// candidate.
    ///
    /// A first page's totals are counted on its own walk: once the page is
    /// full, or its budget spent, the same walk counts on (as far as is
    /// cheap), so the index is walked once and what the page holds is
    /// counted once. A later page's totals walk every scope from the start.
    /// Either clock starts at the first candidate read, never before (the
    /// index's first seek costs what it costs, and never cuts a page at one
    /// candidate), and the totals are never less than the page's own
    /// matches (nor `other_versions_hits` than its superseded hits).
    fn indexed(conn: &Connection, query: &FindQuery, needle: &Needle, numbers: &[Option<i64>], terms: &str, page: &mut FindPage) -> rusqlite::Result<bool> {
        use std::time::Instant;
        let first_page = query.cursor.is_none();
        // The page, reading at most as many candidates as a scan would.
        let (most, mut read, mut page_started) = (query.scan_most.unwrap_or(FIND_SCAN_MOST).max(1), 0usize, None::<Instant>);
        // A first page's totals, on the same walk: from the page's first
        // candidate, counting once the page is done.
        let (mut counting, mut count_read, mut count_started) = (false, 0usize, None::<Instant>);
        let mut counted_all = true;
        let first = query.cursor.map_or(0, |cursor| cursor.scope);
        'page: for (n, scope) in query.scopes.iter().enumerate().skip(first) {
            let Some(t) = numbers[n] else { continue };
            let below = match query.cursor {
                Some(cursor) if cursor.scope == n => cursor.id,
                _ => i64::MAX,
            };
            let titled = titled_entries(conn, t, scope, below)?;
            let mut stmt = conn.prepare_cached(WALK)?;
            let mut walk = Walk::new(&mut stmt, t, terms, titled, below)?;
            while let Some(candidate) = walk.next()? {
                if !counting {
                    let started = *page_started.get_or_insert_with(Instant::now);
                    // Many candidates the needle is not in (common words, a
                    // rare phrase of them): the page ends, and the next goes
                    // on from this one. At least one is read each page.
                    if read > 0 && (read >= most || started.elapsed() >= FIND_SCAN_TIME) {
                        (page.has_more, page.total_exact) = (true, false);
                        page.next = Some(FindCursor { scope: n, id: candidate.id + 1, scan: false, unfound: false });
                        if !first_page {
                            break 'page;
                        }
                        // A first page counts on from this one.
                        (counting, count_started) = (true, Some(Instant::now()));
                    } else {
                        read += 1;
                        count_read += 1;
                        let Some(hit) = checked(conn, candidate, scope, query, needle, n, true)? else { continue };
                        let given = if first_page { tally(page, &hit, query) } else { !hit.superseded || query.include_earlier_versions };
                        if !given {
                            continue;
                        }
                        if page.hits.len() < query.limit {
                            page.hits.push(hit);
                            continue;
                        }
                        // One more than the page holds: the next page starts
                        // with it, and a first page counts on from here.
                        page.has_more = true;
                        page.next = page.hits.last().map(|last| FindCursor { scope: last.scope, id: last.id, scan: false, unfound: false });
                        if !first_page {
                            break 'page;
                        }
                        (counting, count_started) = (true, Some(Instant::now()));
                        continue;
                    }
                }
                // Counting on, on a first page's walk.
                if count_started.is_some_and(|started| counted_enough(count_read, query, page, started)) {
                    page.total_exact = false;
                    counted_all = false;
                    break 'page;
                }
                count_read += 1;
                if let Some(hit) = checked(conn, candidate, scope, query, needle, n, false)? {
                    tally(page, &hit, query);
                }
            }
        }
        if !first_page {
            // The totals, from the start, as far as is cheap.
            let (mut read, mut started) = (0usize, None::<Instant>);
            'count: for (n, scope) in query.scopes.iter().enumerate() {
                let Some(t) = numbers[n] else { continue };
                let titled = titled_entries(conn, t, scope, i64::MAX)?;
                let mut stmt = conn.prepare_cached(WALK)?;
                let mut walk = Walk::new(&mut stmt, t, terms, titled, i64::MAX)?;
                while let Some(candidate) = walk.next()? {
                    let started = *started.get_or_insert_with(Instant::now);
                    if read > 0 && counted_enough(read, query, page, started) {
                        page.total_exact = false;
                        counted_all = false;
                        break 'count;
                    }
                    read += 1;
                    if let Some(hit) = checked(conn, candidate, scope, query, needle, n, false)? {
                        tally(page, &hit, query);
                    }
                }
            }
        }
        // Never fewer matches in all than on the page itself, nor fewer
        // earlier versions' hits than the page shows (a later page's count
        // walk cut short before the page's own scope).
        let on_page: u64 = page.hits.iter().map(|hit| u64::from(hit.match_count)).sum();
        if page.total_matches < on_page {
            (page.total_matches, page.total_exact) = (on_page, false);
        }
        let superseded_on_page = u32::try_from(page.hits.iter().filter(|hit| hit.superseded).count()).unwrap_or(u32::MAX);
        if page.other_versions_hits < superseded_on_page {
            (page.other_versions_hits, page.total_exact) = (superseded_on_page, false);
        }
        Ok(counted_all)
    }

    /// Find one entry at a time ([`find`]), from the cursor on.
    fn scanned(conn: &Connection, query: &FindQuery, needle: &Needle, numbers: &[Option<i64>], page: &mut FindPage) -> rusqlite::Result<()> {
        let started = std::time::Instant::now();
        // At least one entry read, and one hit given, each page: its cursor always goes on.
        let (most, limit) = (query.scan_most.unwrap_or(FIND_SCAN_MOST).max(1), query.limit.max(1));
        let mut read = 0usize;
        let mut whole = true;
        let first = query.cursor.map_or(0, |cursor| cursor.scope);
        'scan: for (n, scope) in query.scopes.iter().enumerate().skip(first) {
            let Some(t) = numbers[n] else { continue };
            let below = match query.cursor {
                Some(cursor) if cursor.scope == n => cursor.id,
                _ => i64::MAX,
            };
            let titled: HashMap<i64, String> = titled_entries(conn, t, scope, below)?.into_iter().collect();
            let mut stmt = conn.prepare_cached("SELECT id FROM said2 WHERE t = ?1 AND id < ?2 ORDER BY id DESC")?;
            let mut rows = stmt.query(params![t, below])?;
            while let Some(row) = rows.next()? {
                let id: i64 = row.get(0)?;
                if read > 0 && (read >= most || started.elapsed() >= FIND_SCAN_TIME) {
                    // The next page reads this one on.
                    (page.has_more, whole) = (true, false);
                    page.next = Some(FindCursor { scope: n, id: id + 1, scan: true, unfound: false });
                    break 'scan;
                }
                read += 1;
                let candidate = Candidate { id, text: None, title: titled.get(&id).cloned() };
                let Some(hit) = checked(conn, candidate, scope, query, needle, n, true)? else { continue };
                // One more hit than the page holds: the next page reads on
                // from it, so it is counted there, never here as well. Every
                // earlier version read before it (since the page's last hit)
                // is counted here, and never read again.
                let shown = !hit.superseded || query.include_earlier_versions;
                if shown && page.hits.len() >= limit {
                    (page.has_more, whole) = (true, false);
                    page.next = Some(FindCursor { scope: n, id: id + 1, scan: true, unfound: false });
                    break 'scan;
                }
                if tally(page, &hit, query) {
                    page.hits.push(hit);
                }
            }
        }
        page.total_exact = whole && query.cursor.is_none();
        Ok(())
    }

    /// [`super::Transcripts::search_in`]: the `best` most relevant entries
    /// and the `newest`, each entry once (scored by its best chunk, grouped
    /// before either limit), newest first. One statement: the index is
    /// matched once for both, and each snippet is cut from the entry's
    /// redacted text, never by matching it again.
    pub(super) fn search(conn: &Connection, query: &str, best: usize, newest: usize, range: &pill_proto::reads::TimeRange) -> rusqlite::Result<Vec<SaidHit>> {
        if best == 0 && newest == 0 {
            return Ok(Vec::new());
        }
        // Only the words said (never a thread's token or a camelCase part),
        // and only what Memory finds: no Find marker, action, ask or page.
        let (cte, binds) = entry_cte(query);
        let mut stmt = conn.prepare_cached(&format!(
            "WITH {cte}, \
             kept AS MATERIALIZED (SELECT e.id, e.r, e.score, s.at FROM entry e JOIN said2 s ON s.id = e.id \
               WHERE s.kind IN {MEMORY_KINDS} AND (:after IS NULL OR s.at >= :after) AND (:before IS NULL OR s.first_at < :before)), \
             best AS (SELECT id FROM kept ORDER BY score, id DESC LIMIT :best), \
             recent AS (SELECT id FROM kept ORDER BY at DESC, id DESC LIMIT :newest) \
             SELECT s.id, t.thread, s.seq, s.last_seq, s.block, s.kind, s.speaker, s.first_at, s.at, k.score, k.r, \
               k.id IN best, k.id IN recent \
             FROM kept k JOIN said2 s ON s.id = k.id JOIN thread t ON t.id = s.t \
             WHERE k.id IN best OR k.id IN recent"
        ))?;
        let (best, newest) = (best as i64, newest as i64);
        let more_binds: [(&str, &dyn rusqlite::ToSql); 4] = [(":after", &range.after), (":before", &range.before), (":best", &best), (":newest", &newest)];
        let mut rows = stmt.query(named(&binds, &more_binds).as_slice())?;
        let mut hits: Vec<SaidHit> = Vec::new();
        while let Some(row) = rows.next()? {
            let thread: String = row.get(1)?;
            let Ok(thread) = ThreadId::parse(&thread) else { continue };
            let rowid: i64 = row.get(10)?;
            let (relevant, recent): (bool, bool) = (row.get(11)?, row.get(12)?);
            let text = whole_text(conn, rowid, chunk_text(conn, rowid)?)?;
            // Its secrets go before any window of it is cut, the whole
            // entry at once: a window opening partway through a key shows
            // its lines with no header left to know them by.
            let safe = pill_record::redact::secrets(&text);
            hits.push(SaidHit {
                thread,
                seq: row.get::<_, i64>(2)? as u64,
                last_seq: row.get::<_, i64>(3)? as u64,
                block: row.get::<_, i64>(4)? as u64,
                kind: row.get(5)?,
                speaker: row.get(6)?,
                first_at: row.get(7)?,
                at: row.get(8)?,
                snippet: marked_window(&safe, query),
                text: excerpt(&safe, query),
                relevance: relevant.then(|| row.get::<_, f64>(9)).transpose()?,
                found_by: match (relevant, recent) {
                    (true, true) => "both",
                    (true, false) => "relevance",
                    _ => "recency",
                }
                .into(),
            });
        }
        hits.sort_by(|a, b| b.at.cmp(&a.at).then(b.seq.cmp(&a.seq)));
        Ok(hits)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_long_messages_excerpt_is_around_its_match_near_the_end() {
            let long = format!("{} The supplier we picked is Hayward Farms.", "filler words ".repeat(400));
            let shown = excerpt(&long, &match_all("hayward").unwrap());
            assert!(shown.contains("Hayward Farms"), "{shown}");
            assert!(shown.starts_with('…'), "{shown}");
            assert!(shown.chars().count() <= EXCERPT + 2, "{}", shown.chars().count());
            // No match: its start, as before.
            let head = excerpt(&long, &match_all("zebra").unwrap());
            assert!(head.starts_with("filler") && head.ends_with('…'), "{head}");
            // Short: whole.
            assert_eq!(excerpt("  short words  ", "\"short\"*"), "short words");
        }

        /// Each `[` of a snippet closed before the next opens.
        fn balanced(snippet: &str) -> bool {
            let mut open = false;
            for c in snippet.chars() {
                match c {
                    '[' if open => return false,
                    '[' => open = true,
                    ']' if !open => return false,
                    ']' => open = false,
                    _ => {}
                }
            }
            !open
        }

        #[test]
        fn a_marked_window_with_no_match_is_the_texts_start() {
            assert_eq!(marked_window("alpha  beta\ngamma", &match_all("zeta").unwrap()), "alpha beta gamma");
            let long = "filler words ".repeat(100);
            let shown = marked_window(&long, &match_all("zeta").unwrap());
            assert!(shown.starts_with("filler") && shown.ends_with('…') && !shown.contains('['), "{shown}");
            assert!(shown.chars().count() <= SNIPPET_MOST, "{}", shown.chars().count());
            assert_eq!(marked_window("  \n ", &match_all("zeta").unwrap()), "");
        }

        #[test]
        fn a_marked_window_is_cut_at_both_ends_around_its_match() {
            let text = format!("{} the osprey rotation runs weekly {}", "lead words ".repeat(60), "tail words ".repeat(60));
            let shown = marked_window(&text, &match_all("osprey").unwrap());
            assert!(shown.starts_with('…') && shown.ends_with('…'), "{shown}");
            assert!(shown.contains("the [osprey] rotation runs weekly"), "{shown}");
            assert!(shown.chars().count() <= SNIPPET_MOST, "{}", shown.chars().count());
            // Around it: as much before as after.
            let at = shown.find("[osprey]").unwrap();
            let (before, after) = (shown[..at].chars().count(), shown[at..].chars().count());
            assert!(before >= SNIPPET_MOST / 3 && after >= SNIPPET_MOST / 3, "{before} before, {after} after: {shown}");
        }

        #[test]
        fn a_marked_window_marks_only_the_word_in_punctuation() {
            let text = "see crates/osprey/rotation.rs, then osprey.";
            assert_eq!(marked_window(text, &match_all("rotation").unwrap()), "see crates/osprey/[rotation].rs, then osprey.");
            assert_eq!(marked_window(text, &match_all("osprey").unwrap()), "see crates/[osprey]/rotation.rs, then [osprey].");
            // Words joined by `_` are words apart, as the index has them.
            assert_eq!(marked_window("set DB_PASSWORD: [redacted] here", &match_all("db_password").unwrap()), "set [DB]_[PASSWORD]: [redacted] here");
        }

        #[test]
        fn a_marked_window_matches_with_accents_dropped() {
            assert_eq!(marked_window("Lunch at the café, Friday", &match_all("cafe").unwrap()), "Lunch at the [café], Friday");
            assert_eq!(marked_window("Lunch at the cafe, Friday", &match_all("café").unwrap()), "Lunch at the [cafe], Friday");
            assert_eq!(marked_window("Lunch at the CAFE\u{301}!", &match_all("cafe").unwrap()), "Lunch at the [CAFE\u{301}]!");
        }

        #[test]
        fn a_long_run_without_spaces_is_cut_whole_and_short() {
            let mut json = String::from("{");
            for n in 0..80 {
                json.push_str(&format!("\"field_{n}\":\"valeur_{n}_été_日本\","));
            }
            json.push_str("\"gh\":\"ghp_0123456789abcdefghijABCDEFGHIJ\",\"note\":\"osprey/rotation\",");
            for n in 80..160 {
                json.push_str(&format!("\"field_{n}\":\"valeur_{n}_été_日本\","));
            }
            json.push('}');
            assert!(json.len() > 2048 && !json.contains(char::is_whitespace));
            let safe = pill_record::redact::secrets(&json);
            assert!(matches!(safe, std::borrow::Cow::Owned(_)), "the token is redacted");
            let shown = marked_window(&safe, &match_all("osprey").unwrap());
            assert!(shown.chars().count() <= SNIPPET_MOST, "{}: {shown}", shown.chars().count());
            assert!(shown.starts_with('…') && shown.ends_with('…'), "{shown}");
            assert!(shown.contains("[osprey]/rotation") && !shown.contains("ghp_0123"), "{shown}");
            assert!(shown.contains(pill_record::redact::TOKEN) || shown.contains(pill_record::redact::VALUE), "{shown}");
            assert!(balanced(&shown), "{shown}");
            // One word longer than the room: its start, its mark closed.
            let word = format!("osprey{}", "é".repeat(400));
            let shown = marked_window(&format!("a {word} b"), &match_all("osprey").unwrap());
            assert!(shown.chars().count() <= SNIPPET_MOST && shown.starts_with("…[osprey") && shown.ends_with("]…") && balanced(&shown), "{shown}");
        }

        #[test]
        fn a_redactions_mark_is_kept_whole_and_never_marked_within() {
            use pill_record::redact::{PRIVATE_KEY, TOKEN, VALUE};
            let text = format!("my private key: {PRIVATE_KEY}, the token {TOKEN} and a redacted secret {VALUE}.");
            let shown = marked_window(&text, &match_all("private key token redacted").unwrap());
            assert_eq!(shown, format!("my [private] [key]: {PRIVATE_KEY}, the [token] {TOKEN} and a [redacted] secret {VALUE}."));
            assert!(balanced(&shown), "{shown}");
            // Only marks: shown whole, nothing marked.
            let only = format!("{PRIVATE_KEY} {TOKEN}");
            assert_eq!(marked_window(&only, &match_all("redacted").unwrap()), only);
            // Many, long: never cut inside one.
            let many = format!("{} the osprey {}", PRIVATE_KEY.repeat(30), TOKEN.repeat(30));
            let shown = marked_window(&many, &match_all("osprey").unwrap());
            assert!(shown.chars().count() <= SNIPPET_MOST && balanced(&shown) && shown.contains("[osprey]"), "{shown}");
            let inner = shown.trim_matches('…').replace(PRIVATE_KEY, "").replace(TOKEN, "");
            assert_eq!(inner.trim(), "the [osprey]", "{shown}");
        }

        #[test]
        fn an_over_long_pending_text_keeps_its_head_and_its_tail() {
            let mut text = format!("START {} THE CONCLUSION", "x".repeat(PENDING_MOST));
            head_and_tail(&mut text, PENDING_MOST);
            assert!(text.len() <= PENDING_MOST, "{}", text.len());
            assert!(text.starts_with("START") && text.ends_with("THE CONCLUSION"));
            // More streamed after it: the same head, the newest tail.
            text.push_str(" AND AFTER");
            head_and_tail(&mut text, PENDING_MOST);
            assert!(text.len() <= PENDING_MOST && text.starts_with("START") && text.ends_with("AND AFTER"));
            let mut short = "short".to_owned();
            head_and_tail(&mut short, PENDING_MOST);
            assert_eq!(short, "short");
        }

        #[test]
        fn chunks_overlap_and_join_back_into_the_text() {
            // Words of many sizes, a multi-byte character on many a
            // boundary.
            let text: String = (0..30_000).map(|n| format!("wörd{n} ")).collect();
            let chunks = chunked(&text);
            assert!(chunks.len() > 5, "{}", chunks.len());
            for pair in chunks.windows(2) {
                assert!(pair[0].len() <= CHUNK && pair[0].len() + 4 > CHUNK, "a chunk before another is whole");
                let overlap = pair[0].len() - next_start(pair[0]);
                assert!((OVERLAP..=OVERLAP + 3).contains(&overlap), "{overlap}");
                assert!(pair[1].starts_with(&pair[0][next_start(pair[0])..]), "each starts with the end of the one before");
            }
            let owned: Vec<String> = chunks.iter().map(|c| (*c).to_owned()).collect();
            assert_eq!(joined(&owned), text);
            // Made again from its last chunk and more: the same chunks.
            let (head, more) = text.split_at(floor_boundary(&text, 100_001));
            let first = chunked(head);
            let last = first.len() - 1;
            let again = format!("{}{more}", first[last]);
            let mut rebuilt: Vec<String> = first[..last].iter().map(|c| (*c).to_owned()).collect();
            rebuilt.extend(chunked(&again).into_iter().map(str::to_owned));
            assert_eq!(rebuilt, owned);
            assert_eq!(chunked(""), vec![""]);
            assert_eq!(chunked("short"), vec!["short"]);
        }

        #[test]
        fn camel_case_words_are_split_into_their_parts() {
            assert_eq!(camel_parts("see threadSearch and HTTPServer, not plain words or ALLCAPS"), "thread Search HTTP Server ");
            assert_eq!(camel_parts("none here"), "");
        }

        #[test]
        fn find_counts_and_marks_exact_substrings_case_and_accents_aside() {
            let needle = Needle::new("Thread_Search");
            let text = "fn thread_search() calls THREAD_SEARCH and thread_searcher; not thread search.";
            let (count, found) = needle.scan(text, 10);
            assert_eq!((count, found.len()), (3, 3), "{found:?}");
            let (snippet, marks) = find_snippet(text, &found);
            assert_eq!(snippet, "fn [thread_search]() calls [THREAD_SEARCH] and [thread_search]er; not thread search.");
            // Each mark's place: the words inside its brackets.
            let chars: Vec<char> = snippet.chars().collect();
            let marked: Vec<String> = marks.iter().map(|[from, to]| chars[*from as usize..*to as usize].iter().collect()).collect();
            assert_eq!(marked, ["thread_search", "THREAD_SEARCH", "thread_search"]);
            assert_eq!(Needle::new("cafe").scan("Le Café, le CAFE\u{301}", 0), (2, Vec::new()), "only counted");
            // Apart from each other: `aa` twice in `aaaa`, never three times;
            // a prefix of itself again (`aab` in `aaab`).
            assert_eq!(Needle::new("aa").scan("aaaa", 9).0, 2);
            assert_eq!(Needle::new("aab").scan("aaab aab", 9), (2, vec![(1, 4), (5, 8)]));
            // Literal brackets and a redaction's mark: told apart by places.
            let (snippet, marks) = find_snippet("see [x] and [redacted token] for x", &Needle::new("x").scan("see [x] and [redacted token] for x", 9).1);
            assert_eq!(snippet, "see [[x]] and [redacted token] for [x]");
            assert_eq!(marks, [[6, 7], [36, 37]]);
            // Around a match far into a long text, cut at both ends.
            let long = format!("{} the needle_7 here {}", "lead ".repeat(400), "tail ".repeat(400));
            let (shown, marks) = find_snippet(&long, &Needle::new("needle_7").scan(&long, 9).1);
            assert!(shown.starts_with('…') && shown.ends_with('…') && shown.contains("the [needle_7] here"), "{shown}");
            assert!(shown.chars().count() <= SNIPPET_MOST, "{}", shown.chars().count());
            assert_eq!(marks.len(), 1);
            // Terms: a word ended by ASCII space or punctuation whole, the
            // last word (or one ended otherwise) by its start; each word
            // once, case and accents aside; short words left out beside a
            // long one, at most six; none for punctuation alone.
            assert_eq!(find_terms("src/thread/Thread.tsx").unwrap(), "{text alt} : (\"src\" AND \"thread\" AND \"tsx\"*)");
            assert_eq!(
                find_terms("Targeted wiki refresh of the pill-router").unwrap(),
                "{text alt} : (\"Targeted\" AND \"wiki\" AND \"refresh\" AND \"the\" AND \"pill\" AND \"router\"*)"
            );
            assert_eq!(find_terms("foo bar ").unwrap(), "{text alt} : (\"foo\" AND \"bar\")");
            assert_eq!(find_terms("a th thread").unwrap(), "{text alt} : (\"thread\"*)");
            assert_eq!(find_terms("th").unwrap(), "{text alt} : (\"th\"*)");
            // Said whole once and as a start once: asked for by its start.
            assert_eq!(find_terms("Thread thread").unwrap(), "{text alt} : (\"Thread\"*)");
            assert_eq!(find_terms("Café cafe").unwrap(), "{text alt} : (\"Café\"*)");
            // Ended by a mark the index keeps in the word (a combining
            // accent): by its start.
            assert_eq!(find_terms("cafe\u{301} bar").unwrap(), "{text alt} : (\"cafe\"* AND \"bar\"*)");
            assert_eq!(
                find_terms("one two three four five six seven eight").unwrap(),
                "{text alt} : (\"one\" AND \"three\" AND \"four\" AND \"five\" AND \"seven\" AND \"eight\"*)"
            );
            // Arabic: the joined prefixes whole or by their start, as the
            // word is.
            let arabic = find_terms("كتاب جديد").unwrap();
            assert!(arabic.contains("(\"كتاب\" OR ") && arabic.contains(" \"الكتاب\" OR ") && !arabic.contains("كتاب\"*"), "{arabic}");
            assert!(arabic.contains("(\"جديد\"* OR ") && arabic.contains(" \"الجديد\"* OR "), "{arabic}");
            assert!(find_terms("كتاب").unwrap().contains("\"الكتاب\"*"));
            assert!(find_terms("->").is_none() && find_terms("::").is_none());
            assert!(needs_scan("=>") && needs_scan("北京") && needs_scan("ภาษา") && !needs_scan("thread_search") && !needs_scan("كتاب"));
        }

        #[test]
        fn a_rolling_tail_never_opens_inside_a_line_or_a_cut_key() {
            let key = "-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC7\nVJTUt9Us8cKjMzEfYyjiWA4R4/M2bS1GB4t7NXp98C3SC6dVMvDuictG\n-----END PRIVATE KEY-----\n";
            let text = format!("intro words\n{key}after the key\nmore");
            // Cut inside the key's body: past its lines and its END.
            let inside = text.find("VJTUt9").unwrap() + 3;
            assert!(text[clean_tail_start(&text, inside)..].starts_with("after the key"));
            // Cut inside a line of words: from the next line.
            let words = text.find("intro").unwrap() + 2;
            assert!(text[clean_tail_start(&text, words)..].starts_with("-----BEGIN PRIVATE KEY-----"), "a whole key stays, to be redacted whole");
            assert_eq!(clean_tail_start(&text, 0), 0);
            // A line with no break after it: past its next space, however
            // many bytes that space is (an ideographic one, a no-break one).
            let line = "ghp_abcdefghijklmnopqrstuvwxyz0123456789 then words";
            assert_eq!(&line[clean_tail_start(line, 5)..], "then words");
            for space in ['\u{3000}', '\u{00a0}'] {
                let line = format!("ghp_abcdefghijklmnopqrstuvwxyz0123456789{space}then words");
                assert_eq!(&line[clean_tail_start(&line, 5)..], "then words", "{space:?}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::transcript::ActionState;
    use pill_proto::IdGen;
    use pill_record::Transcripts as _;

    /// A dictated message's last line, and what Memory indexes of it, are its words: never the signature its agent
    /// reads after them, with or without what it carries after that.
    #[test]
    fn a_dictated_messages_last_line_is_its_words_not_its_signature() {
        use pill_proto::attach::{ATTACHED_FENCE, DICTATION_SIGNATURE};
        let signed = format!("can we look at the queue\nit drains slowly\n\n{DICTATION_SIGNATURE}");
        assert_eq!(said_of(&signed, &[]), "can we look at the queue\nit drains slowly");
        assert_eq!(last_line(&said_of(&signed, &[])), Some("it drains slowly"));
        let attached = format!("{signed}\n\nAttached:\n- Payments (thread)\n\n```{ATTACHED_FENCE}\n{{\"v\":1}}\n```");
        assert_eq!(last_line(&said_of(&attached, &[])), Some("it drains slowly"));
        // Typed words that quote it are the member's.
        let quoted = format!("the agent saw {DICTATION_SIGNATURE} yesterday");
        assert_eq!(said_of(&quoted, &[]), quoted);
    }

    /// A dictated message opened with a brief, or about an ask, is signed before that brief or context: its last line
    /// and what Memory indexes of it are the words and the brief or context, never the signature between them.
    #[test]
    fn a_dictated_message_with_a_brief_or_an_ask_says_its_words_without_its_signature() {
        use pill_proto::attach::{ATTACHED_FENCE, DICTATION_SIGNATURE};
        let brief = "Brief: plugin, Linear\nConnect it to the project.";
        let briefed = format!("hook up linear\n\n{DICTATION_SIGNATURE}\n\n{brief}");
        assert_eq!(said_of(&briefed, &[]), format!("hook up linear\n\n{brief}"));
        assert_eq!(last_line(&said_of(&briefed, &[])), Some("Connect it to the project."));
        let ask = "About the ask \u{201c}Ship the release?\u{201d} (ask_01JD0000000000000000000001):\n- Ship it now?";
        let about = format!("not yet, wait for QA\n\n{DICTATION_SIGNATURE}\n\n{ask}");
        assert_eq!(said_of(&about, &[]), format!("not yet, wait for QA\n\n{ask}"));
        assert!(!said_of(&about, &[]).contains("dictation"));
        // With what it carries after the brief: both read off.
        let attached = format!("{briefed}\n\nAttached:\n- Payments (thread)\n\n```{ATTACHED_FENCE}\n{{\"v\":1}}\n```");
        assert_eq!(said_of(&attached, &[]), format!("hook up linear\n\n{brief}"));
        // Typed, the same words are as they were; a signature followed by anything else is quoted words.
        let typed = format!("hook up linear\n\n{brief}");
        assert_eq!(said_of(&typed, &[]), typed);
        let other = format!("hook up linear\n\n{DICTATION_SIGNATURE}\n\nand more words");
        assert_eq!(said_of(&other, &[]), other);
    }

    /// A briefed message's unseen context (`CONTEXT_MARK` and after) is its agent's alone: its last line and what
    /// Memory indexes of it are its words and brief, with or without a signature and what it carries after that.
    #[test]
    fn a_briefed_messages_last_line_leaves_out_its_unseen_context() {
        use pill_proto::attach::{ATTACHED_FENCE, CONTEXT_MARK, DICTATION_SIGNATURE};
        let brief = "Brief: plugin, Linear\nConnect it to the project.";
        let context = "- Spec: plg_01JD0000000000000000000001 /a/b";
        let briefed = format!("hook up linear\n\n{brief}\n\n{CONTEXT_MARK}\n{context}");
        assert_eq!(said_of(&briefed, &[]), format!("hook up linear\n\n{brief}"));
        assert_eq!(last_line(&said_of(&briefed, &[])), Some("Connect it to the project."));
        let signed = format!("hook up linear\n\n{DICTATION_SIGNATURE}\n\n{brief}\n\n{CONTEXT_MARK}\n{context}");
        let attached = format!("{signed}\n\nAttached:\n- Payments (thread)\n\n```{ATTACHED_FENCE}\n{{\"v\":1}}\n```");
        for text in [&signed, &attached] {
            let said = said_of(text, &[]);
            assert_eq!(said, format!("hook up linear\n\n{brief}"));
            assert!(!said.contains(CONTEXT_MARK) && !said.contains("plg_") && !said.contains("dictation"), "{said}");
            assert_eq!(last_line(&said), Some("Connect it to the project."));
        }
        // A mark that opens no paragraph of its own is the member's words.
        let quoted = format!("it said {CONTEXT_MARK} here");
        assert_eq!(said_of(&quoted, &[]), quoted);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-hub-transcripts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Reads at once past [`READERS_MAX`] wait for one to end, and every
    /// one is had; only [`READERS_KEPT`] readers stay open after.
    #[test]
    fn readers_open_at_once_are_bounded_and_the_rest_wait() {
        use std::sync::atomic::{AtomicBool, AtomicUsize};
        let readers = Readers::default();
        let (opened, reading, most, go) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0), AtomicBool::new(false));
        let open = || {
            opened.fetch_add(1, Ordering::SeqCst);
            Connection::open_in_memory().map_err(|err| err.to_string())
        };
        let until = |what: &str, done: &dyn Fn() -> bool| {
            let end = Instant::now() + Duration::from_secs(20);
            while !done() {
                assert!(Instant::now() < end, "{what}");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        std::thread::scope(|scope| {
            let all: Vec<_> = (0..READERS_MAX * 3)
                .map(|n| {
                    let (readers, reading, most, go, open) = (&readers, &reading, &most, &go, &open);
                    scope.spawn(move || {
                        readers.with(open, |conn| {
                            most.fetch_max(reading.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                            while !go.load(Ordering::SeqCst) {
                                std::thread::sleep(Duration::from_millis(1));
                            }
                            let got = conn.query_row("SELECT ?1", [n as i64], |row| row.get::<_, i64>(0)).map_err(|err| err.to_string());
                            reading.fetch_sub(1, Ordering::SeqCst);
                            got
                        })
                    })
                })
                .collect();
            until("every place taken", &|| reading.load(Ordering::SeqCst) == READERS_MAX);
            // Time for one more to come in, were it let.
            std::thread::sleep(Duration::from_millis(50));
            assert_eq!((reading.load(Ordering::SeqCst), opened.load(Ordering::SeqCst)), (READERS_MAX, READERS_MAX), "the rest wait, and open none");
            go.store(true, Ordering::SeqCst);
            for (n, one) in all.into_iter().enumerate() {
                assert_eq!(one.join().unwrap(), Ok(n as i64));
            }
        });
        assert_eq!(most.load(Ordering::SeqCst), READERS_MAX);
        let pool = readers.pool();
        assert_eq!(pool.active, 0);
        assert!((1..=READERS_KEPT).contains(&pool.idle.len()), "{} kept", pool.idle.len());
    }

    /// A read's place is given back however it ends: an error (its reader
    /// kept), one that could not be opened, one left in a transaction and
    /// a panic (its reader closed), more times than there are places.
    #[test]
    fn a_readers_place_is_given_back_after_an_error_or_a_panic() {
        let readers = Readers::default();
        let open = || Connection::open_in_memory().map_err(|err| err.to_string());
        let state = || {
            let pool = readers.pool();
            (pool.active, pool.idle.len())
        };
        for _ in 0..READERS_MAX + 1 {
            assert_eq!(readers.with(open, |_| Err::<(), _>("no such row".to_owned())), Err("no such row".to_owned()));
            assert_eq!(state(), (0, 1), "a reader is kept after an error");
        }
        for _ in 0..READERS_MAX + 1 {
            let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| readers.with(open, |_| -> Result<(), String> { std::panic::resume_unwind(Box::new("a read's")) })));
            assert!(panicked.is_err());
            assert_eq!(state(), (0, 0), "never kept after a panic");
        }
        for _ in 0..READERS_MAX + 1 {
            assert_eq!(readers.with(|| Err("no such file".to_owned()), |_| Ok(())), Err("no such file".to_owned()));
            readers.with(open, |conn| conn.execute_batch("BEGIN").map_err(|err| err.to_string())).unwrap();
            assert_eq!(state(), (0, 0), "never kept inside a transaction");
        }

        // One that waits is let in by a panic.
        let hold = std::sync::Barrier::new(READERS_MAX + 1);
        std::thread::scope(|scope| {
            let held: Vec<_> = (0..READERS_MAX)
                .map(|_| {
                    scope.spawn(|| {
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            readers.with(open, |_| -> Result<(), String> {
                                hold.wait();
                                hold.wait();
                                std::panic::resume_unwind(Box::new("a read's"))
                            })
                        }));
                    })
                })
                .collect();
            hold.wait();
            assert_eq!(state(), (READERS_MAX, 0));
            let waiting = scope.spawn(|| readers.with(open, |conn| conn.query_row("SELECT 7", [], |row| row.get::<_, i64>(0)).map_err(|err| err.to_string())));
            std::thread::sleep(Duration::from_millis(20));
            assert!(!waiting.is_finished());
            hold.wait();
            assert_eq!(waiting.join().unwrap(), Ok(7));
            held.into_iter().for_each(|one| one.join().unwrap());
        });
        assert_eq!(state(), (0, 1));
    }

    /// The store's connections keep bounded page caches and log: the
    /// writer cuts its log to [`WAL_SIZE_LIMIT`] once folded back, and each
    /// reader the pool keeps idle holds at most [`READER_CACHE_KIB`].
    #[test]
    fn its_connections_keep_bounded_caches_and_log() {
        let dir = scratch("bounded");
        let path = dir.join("transcripts.db");
        let writer = open_for_writing(&path).unwrap();
        let pragma = |conn: &Connection, name: &str| -> i64 { conn.query_row(&format!("PRAGMA {name}"), [], |row| row.get(0)).unwrap() };
        assert_eq!(pragma(&writer, "journal_size_limit"), WAL_SIZE_LIMIT);
        assert_eq!(pragma(&writer, "cache_size"), -8192);
        let reader = open_for_reading(&path).unwrap();
        assert_eq!(pragma(&reader, "cache_size"), -READER_CACHE_KIB);
        drop((reader, writer));
        let _ = std::fs::remove_dir_all(dir);
    }

    fn text(thread: &ThreadId, seq: u64, block: u64, open: bool, words: &str) -> EntryFrame {
        EntryFrame {
            thread: thread.clone(),
            seq,
            at: 1_000 + seq as i64,
            block,
            open,
            entry: Some(EntryBody::Text { text: words.into() }),
            detail: None,
            turn: None,
            ask: None,
            retract: false,
        }
    }

    fn mark(thread: &ThreadId, seq: u64, turn: TurnMark) -> EntryFrame {
        EntryFrame { thread: thread.clone(), seq, at: 1_000 + seq as i64, block: 0, open: false, entry: None, detail: None, turn: Some(turn), ask: None, retract: false }
    }

    fn message_from(thread: &ThreadId, seq: u64, from: MessageFrom, words: &str) -> EntryFrame {
        EntryFrame { entry: Some(EntryBody::Message { from, text: words.into(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None }), ..text(thread, seq, 0, false, "") }
    }

    /// A system message's last line is its summary, not the last of its
    /// words; one with no summary, or anyone else's (the hub's own told a
    /// node from before as from the thread itself), its last line.
    #[test]
    fn a_system_message_shows_its_summary_as_the_last_line() {
        let thread: ThreadId = IdGen::new().id(1);
        let told = "What happened:\n- The member answered your ask \u{201c}Ship?\u{201d}:\n  - Yes\n  If you still need something from them, raise a new ask.";
        let last = "If you still need something from them, raise a new ask.";
        let mut tail = Tail::default();
        let system = MessageFrom::System { summary: Some("Ask was answered".into()) };
        assert_eq!(tail.after(&message_from(&thread, 1, system, told)).as_deref(), Some("Ask was answered"));
        for blank in [None, Some(String::new()), Some("  ".into())] {
            let from = MessageFrom::System { summary: blank };
            assert_eq!(tail.after(&message_from(&thread, 2, from, told)).as_deref(), Some(last));
        }
        let legacy = MessageFrom::Thread { thread: thread.clone() };
        assert_eq!(tail.after(&message_from(&thread, 3, legacy, told)).as_deref(), Some(last));
        let long = MessageFrom::System { summary: Some("x".repeat(LINE + 20)) };
        assert_eq!(tail.after(&message_from(&thread, 4, long, told)).map(|l| l.chars().count()), Some(LINE));
        // Read back from what is kept, the same.
        assert_eq!(system_line(&MessageFrom::System { summary: Some(" Quiet check-in sent ".into()) }).as_deref(), Some("Quiet check-in sent"));
        assert_eq!(system_line(&MessageFrom::Thread { thread }), None);
    }

    /// What Memory's index says spoke a system message: the system, with no
    /// id; everyone else as before.
    #[test]
    fn a_system_message_is_indexed_as_the_systems() {
        let mut ids = IdGen::new();
        let (thread, member): (ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1));
        assert_eq!(said::speaker_of(&MessageFrom::System { summary: Some("Ask was answered".into()) }), "system");
        assert_eq!(said::speaker_of(&MessageFrom::System { summary: None }), "system");
        assert_eq!(said::speaker_of(&MessageFrom::Thread { thread: thread.clone() }), format!("thread:{thread}"));
        assert_eq!(said::speaker_of(&MessageFrom::Member { member: member.clone() }), format!("member:{member}"));
    }

    fn quick() -> Grouping {
        Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 }
    }

    /// A store with a connection for one node that only collects frames.
    /// A store with a connection for one node whose acknowledgements are
    /// only collected.
    fn store(dir: &Path, node: &NodeId) -> (Transcripts, (crate::outbox::Line, mpsc::Receiver<crate::outbox::Out>), mpsc::UnboundedReceiver<Msg>) {
        let outbox = Outbox::with_bound(16);
        let (line, out_rx) = outbox.line();
        outbox.put(node, 1, line.clone());
        let (marks_tx, marks_rx) = mpsc::unbounded_channel();
        let transcripts = Transcripts::open(&dir.join("transcripts.db"), quick(), outbox, marks_tx).unwrap();
        (transcripts, (line, out_rx), marks_rx)
    }

    /// The latest piece acknowledged per thread since the last look.
    fn acks(out: &mut (crate::outbox::Line, mpsc::Receiver<crate::outbox::Out>)) -> Vec<(ThreadId, u64)> {
        out.0.acks.take().into_iter().map(|ack| (ack.thread, ack.seq)).collect()
    }

    /// Thread Mobility Slice 2: where a thread's last turn ran is kept on
    /// disk, a machine told from a sandbox's link, so a move (and a move
    /// back) is seen across a restart. A row from before it reads as its
    /// node; one moved to a sandbox lives on no machine, and no piece of
    /// its old machine's is its own any more.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn where_a_thread_last_ran_is_kept_across_a_restart() {
        let dir = scratch("last-host");
        let mut ids = IdGen::new();
        let (a, link): (NodeId, NodeId) = (ids.id(1), ids.id(1));
        let (thread, legacy): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        {
            let (store, _out, _marks) = store(&dir, &a);
            for of in [&thread, &legacy] {
                let piece = text(of, 1, 1, false, "hello");
                assert_eq!(store.take(&a, &piece), Taken::Next);
                store.write(&a, piece).await;
            }
            store.flush().await;
            let view = store.view(&legacy).unwrap();
            assert_eq!(view.last_host, None, "never noted");
            assert_eq!(view.prev_host(), Some(Host::Node(a.clone())), "a row from before reads as its node");
            assert!(!view.host_changed(&Host::Node(a.clone())));
            assert!(view.host_changed(&Host::Sandbox(link.clone())));
            // Moved to a sandbox: it lives on no machine, and ran there.
            store.set(&thread, Meta::Link(Some(link.clone())));
            store.set(&thread, Meta::NoNode);
            store.set(&thread, Meta::LastHost(Host::Sandbox(link.clone())));
            store.flush().await;
            let view = store.view(&thread).unwrap();
            assert_eq!((view.node.clone(), view.prev_host()), (None, Some(Host::Sandbox(link.clone()))));
            // A late piece of the machine it left is no longer its own.
            assert_eq!(store.take(&a, &text(&thread, 2, 2, false, "late")), Taken::Foreign);
        }
        // Restarted: the sandbox's link is in memory only, and where it ran
        // last is still known, so its move back to A is a move.
        let (store, _out, _marks) = store(&dir, &a);
        let view = store.view(&thread).unwrap();
        assert_eq!((view.node.clone(), view.link.clone()), (None, None));
        assert_eq!(view.last_host, Some(Host::Sandbox(link.clone())));
        assert!(view.host_changed(&Host::Node(a.clone())), "back to A after a restart");
        assert!(!view.host_changed(&Host::Sandbox(link)), "the same sandbox");
        store.set(&thread, Meta::Node(a.clone()));
        store.set(&thread, Meta::LastHost(Host::Node(a.clone())));
        store.flush().await;
        assert!(!store.view(&thread).unwrap().host_changed(&Host::Node(a)));
        assert_eq!(Host::from_text("nonsense"), None);
        assert_eq!(Host::from_text(""), None);
    }

    /// A handoff's distilled brief is kept beside the transcript under its
    /// version, cut, budget and compiler: found again only by the same
    /// key, never by another version's (a `thread.edit` since), kept
    /// across a restart, and dropped with the thread. The cheap look for
    /// an open handoff finds one said running and nothing in a thread
    /// that never moved.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_handoff_brief_is_kept_by_version_and_cut_and_goes_with_its_thread() {
        let dir = scratch("handoff-projections");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let thread: ThreadId = ids.id(1);
        let quiet: ThreadId = ids.id(1);
        let key = ProjectionKey { version: 1, through_seq: 40, budget_bucket: 11, compiler_version: crate::handoff::COMPILER_VERSION };
        {
            let (store, _out, _marks) = store(&dir, &node);
            for (of, seq, words) in [(&thread, 1, "hello"), (&quiet, 1, "hello")] {
                let piece = text(of, seq, seq, false, words);
                assert_eq!(store.take(&node, &piece), Taken::Next);
                store.write(&node, piece).await;
            }
            let running = EntryBody::Handoff {
                from: crate::handoff::end(Some("m-1"), Some("a-harness"), None),
                to: crate::handoff::end(Some("m-2"), Some("b-harness"), None),
                state: pill_proto::transcript::Progress::Running,
                carried: Vec::new(),
                left_out: Vec::new(),
                mode: None,
                carried_tokens: None,
                target_window: Some(128_000),
                generation: Some(9),
                from_slot: None,
                to_slot: None,
            };
            let mut piece = text(&thread, 2, 2, true, "");
            piece.entry = Some(running);
            assert_eq!(store.take(&node, &piece), Taken::Next);
            store.write(&node, piece).await;
            store.flush().await;
            assert!(store.has_open_handoff(&thread, 0).unwrap(), "one said running");
            assert!(!store.has_open_handoff(&thread, 2).unwrap(), "none after it");
            assert!(!store.has_open_handoff(&quiet, 0).unwrap(), "a thread that never moved");

            assert_eq!(store.projection(&thread, &key).unwrap(), None);
            store.keep_projection(&thread, key, "BRIEF-ONE".into(), 3, 7);
            store.flush().await;
            assert_eq!(store.projection(&thread, &key).unwrap(), Some(("BRIEF-ONE".into(), 3)));
            assert_eq!(store.projection(&thread, &ProjectionKey { budget_bucket: 12, ..key }).unwrap(), Some(("BRIEF-ONE".into(), 3)), "a bucket off still serves");
            for other in [ProjectionKey { version: 2, ..key }, ProjectionKey { through_seq: 41, ..key }, ProjectionKey { budget_bucket: 13, ..key }, ProjectionKey { compiler_version: key.compiler_version + 1, ..key }] {
                assert_eq!(store.projection(&thread, &other).unwrap(), None, "{other:?}");
            }
            assert_eq!(store.projection(&quiet, &key).unwrap(), None);
            // A same-harness handoff owed: kept on disk.
            store.set(&thread, Meta::HandoffOwed(true));
            store.flush().await;
        }
        let (store, _out, _marks) = store(&dir, &node);
        assert_eq!(store.projection(&thread, &key).unwrap(), Some(("BRIEF-ONE".into(), 3)), "kept across a restart");
        assert!(store.view(&thread).is_some_and(|view| view.handoff_owed), "owed across a restart");
        assert!(store.view(&quiet).is_some_and(|view| !view.handoff_owed));
        store.set(&thread, Meta::HandoffOwed(false));
        // Only its newest few are kept.
        for n in 0..PROJECTIONS_KEPT as u64 {
            store.keep_projection(&thread, ProjectionKey { through_seq: 50 + n, ..key }, format!("NEWER-{n}"), 1, 100 + n as i64);
        }
        store.flush().await;
        assert_eq!(store.projection(&thread, &key).unwrap(), None, "the oldest pruned");
        assert_eq!(store.projection(&thread, &ProjectionKey { through_seq: 50, ..key }).unwrap(), Some(("NEWER-0".into(), 1)));
        assert!(store.view(&thread).is_some_and(|view| !view.handoff_owed));
        assert_eq!(store.detail_chars(&thread).unwrap(), 0, "no action gave or returned anything");
        store.forget(&thread);
        store.flush().await;
        assert_eq!(store.projection(&thread, &ProjectionKey { through_seq: 50, ..key }).unwrap(), None, "dropped with its thread");
        store.keep_projection(&thread, key, "LATE".into(), 1, 8);
        store.flush().await;
        let conn = open_for_reading(&dir.join("transcripts.db")).unwrap();
        let rows: i64 = conn.query_row("SELECT count(*) FROM handoff_projections WHERE thread = ?1", [thread.as_str()], |row| row.get(0)).unwrap();
        assert_eq!(rows, 0, "never kept for a forgotten thread");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_burst_on_more_threads_than_the_queue_holds_is_acknowledged_without_a_cut() {
        let dir = scratch("ack-fan-out");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        // A queue of four, and 24 threads streaming on one node.
        let outbox = Outbox::with_bound(4);
        let (line, mut rx) = outbox.line();
        outbox.put(&node, 1, line.clone());
        let (marks_tx, _marks) = mpsc::unbounded_channel();
        let store = Transcripts::open(&dir.join("transcripts.db"), quick(), outbox.clone(), marks_tx).unwrap();
        let threads: Vec<ThreadId> = (0..24).map(|_| ids.id(1)).collect();
        for seq in 1..=3u64 {
            for thread in &threads {
                let piece = text(thread, seq, 1, seq < 3, "words\n");
                assert_eq!(store.take(&node, &piece), Taken::Next);
                store.write(&node, piece).await;
            }
        }
        store.flush().await;
        assert_eq!(outbox.overflows(), 0, "the node was cut for its acknowledgements");
        assert!(outbox.connected(&node));
        assert!(rx.try_recv().is_err(), "an acknowledgement took room in the queue");
        let mut acked: HashMap<ThreadId, u64> = HashMap::new();
        for ack in line.acks.take() {
            let have = acked.entry(ack.thread).or_default();
            *have = (*have).max(ack.seq);
        }
        assert_eq!(acked.len(), threads.len());
        assert!(threads.iter().all(|thread| acked.get(thread) == Some(&3)), "{acked:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_turns_start_says_what_the_hub_ran_it_on() {
        let dir = scratch("runs-on");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let (thread, other): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        let bare = || TurnMark::Started { harness: None, model: None, member: false, grant: None };
        let on = |h: &str, m: &str| TurnMark::Started { harness: Some(h.into()), model: Some(m.into()), member: false, grant: None };

        // Before the hub has started a turn of it, a start stays as the node sent it.
        assert_eq!(store.runs_on_harness(&thread), None, "never started: no harness to compare a turn's with");
        let mut early = mark(&thread, 1, bare());
        store.stamp(&mut early);
        assert_eq!(early.turn, Some(bare()));

        // The first turn, then a turn after the member switched model: each start says its own.
        store.runs_on(&thread, Some("claude-code".into()), Some("Opus 5.5".into()));
        let mut first = mark(&thread, 1, bare());
        store.stamp(&mut first);
        assert_eq!(first.turn, Some(on("claude-code", "Opus 5.5")));
        store.runs_on(&thread, Some("claude-code".into()), Some("Haiku 5.5".into()));
        let mut second = mark(&thread, 5, bare());
        store.stamp(&mut second);
        assert_eq!(second.turn, Some(on("claude-code", "Haiku 5.5")));
        assert_eq!(first.turn, Some(on("claude-code", "Opus 5.5")));
        // The harness the last turn was started on, for the next to compare with.
        assert_eq!(store.runs_on_harness(&thread).as_deref(), Some("claude-code"));
        assert_eq!(store.runs_on_harness(&other), None);

        // What the node did say stays: a harness's own word for its model, or only the model left out.
        let mut said = mark(&thread, 9, on("codex", "gpt-6.1-sol"));
        store.stamp(&mut said);
        assert_eq!(said.turn, Some(on("codex", "gpt-6.1-sol")));
        let mut half = mark(&thread, 10, TurnMark::Started { harness: Some("pi".into()), model: None, member: false, grant: None });
        store.stamp(&mut half);
        assert_eq!(half.turn, Some(on("pi", "Haiku 5.5")));

        // Another thread's start, an end and an entry are left alone.
        let mut elsewhere = mark(&other, 1, bare());
        store.stamp(&mut elsewhere);
        assert_eq!(elsewhere.turn, Some(bare()));
        let end = TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false };
        let mut ended = mark(&thread, 11, end.clone());
        store.stamp(&mut ended);
        assert_eq!(ended.turn, Some(end));
        let mut words = text(&thread, 12, 12, false, "hello");
        store.stamp(&mut words);
        assert_eq!(words.turn, None);

        // Stamped before it is taken: heard and kept that way.
        let (_, mut heard) = store.listen(&thread, 8);
        let mut start = mark(&thread, 1, bare());
        store.stamp(&mut start);
        assert_eq!(store.take(&node, &start), Taken::Next);
        store.write(&node, start).await;
        store.flush().await;
        assert_eq!(heard.recv().await.unwrap().turn, Some(on("claude-code", "Haiku 5.5")));

        // A hub that restarts before the start comes still stamps it, and a
        // thread started on but not yet begun is still not begun.
        let fresh: ThreadId = ids.id(1);
        store.runs_on(&fresh, Some("codex".into()), Some("gpt-6.1-sol".into()));
        store.flush().await;
        drop(store);
        let (store, _out, _marks) = super::tests::store(&dir, &node);
        assert!(store.view(&fresh).is_none(), "begun by being started on");
        let mut again = mark(&fresh, 1, bare());
        store.stamp(&mut again);
        assert_eq!(again.turn, Some(on("codex", "gpt-6.1-sol")));
        assert_eq!(store.runs_on_harness(&fresh).as_deref(), Some("codex"), "kept across a restart");
        let mut later = mark(&thread, 20, bare());
        store.stamp(&mut later);
        assert_eq!(later.turn, Some(on("claude-code", "Haiku 5.5")));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_action_that_returned_still_says_what_it_was_given() {
        let dir = scratch("action-detail");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let thread: ThreadId = ids.id(1);
        let (store, _out, _marks) = store(&dir, &node);
        let action = |seq: u64, block: u64, state: ActionState, detail: ActionDetail| EntryFrame {
            entry: Some(EntryBody::Action { label: "cargo test".into(), state, output: None, job: None, subagent: None, category: None, tool_id: None, visibility: None, integration: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new() }),
            detail: Some(detail),
            ..text(&thread, seq, block, state == ActionState::Running, "")
        };
        let given = serde_json::json!({ "kind": "exec", "command": "cargo test" });
        let pieces = [
            mark(&thread, 1, TurnMark::Started { harness: None, model: None, member: false, grant: None }),
            action(2, 2, ActionState::Running, ActionDetail { tool: "exec".into(), input: Some(given.clone()), ..ActionDetail::default() }),
            // Another call runs beside it, and returns first.
            action(3, 3, ActionState::Running, ActionDetail { tool: "readFile".into(), input: Some(serde_json::json!({ "kind": "readFile", "path": "a" })), ..ActionDetail::default() }),
            action(4, 3, ActionState::Done, ActionDetail { tool: "readFile".into(), ..ActionDetail::default() }),
            text(&thread, 5, 5, false, "between"),
            action(6, 2, ActionState::Failed, ActionDetail { tool: "exec".into(), output: Some("error: 2 tests failed".into()), exit_code: Some(101), ..ActionDetail::default() }),
        ];
        for piece in pieces {
            assert_eq!(store.take(&node, &piece), Taken::Next);
            store.write(&node, piece).await;
        }
        store.flush().await;
        let read = |seq: u64| {
            let (store, thread) = (store.clone(), thread.clone());
            tokio::task::spawn_blocking(move || store.action_detail(&thread, seq).unwrap())
        };
        let returned = read(6).await.unwrap().expect("the piece that returned is an action's");
        assert_eq!(returned.input.as_ref(), Some(&given), "what it was given, from its first piece");
        assert_eq!((returned.output.as_deref(), returned.exit_code), (Some("error: 2 tests failed"), Some(101)));
        let other = read(4).await.unwrap().unwrap();
        assert_eq!(other.input.as_ref().and_then(|input| input["path"].as_str()), Some("a"), "never another call's");
        assert_eq!(read(2).await.unwrap().unwrap().output, None);
        assert!(read(5).await.unwrap().is_none() && read(1).await.unwrap().is_none() && read(99).await.unwrap().is_none());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_long_subagent_still_says_what_it_was_asked_past_asks_of_any_shape() {
        let dir = scratch("action-detail-long");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let thread: ThreadId = ids.id(1);
        let (store, _out, _marks) = store(&dir, &node);
        let spawn = |seq: u64, detail: Option<ActionDetail>| EntryFrame {
            entry: Some(EntryBody::Action { label: "Agent: Scan".into(), state: ActionState::Running, output: None, job: None, subagent: None, category: None, tool_id: None, visibility: None, integration: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new() }),
            detail,
            ..text(&thread, seq, 2, true, "")
        };
        let asked = serde_json::json!({ "kind": "unknown", "name": "Agent: Scan", "input": { "prompt": "Scan the repo" } });
        let mut pieces = vec![
            mark(&thread, 1, TurnMark::Started { harness: None, model: None, member: false, grant: None }),
            spawn(2, Some(ActionDetail { tool: "unknown".into(), input: Some(asked.clone()), ..ActionDetail::default() })),
        ];
        // 300 steps of progress, nothing beside them, and asks between them.
        let mut seq = 3;
        for n in 0..300u64 {
            if n % 50 == 0 {
                let ask = EntryFrame {
                    entry: Some(EntryBody::Ask { ask: ids.id(1) }),
                    ask: Some(AskDetail { kind: Default::default(), state: AskState::Open, questions: Vec::new(), answers: Vec::new() }),
                    // The first in the subagent's own block, so a row there that
                    // will not read is passed over, not fatal.
                    ..text(&thread, seq, if n == 0 { 2 } else { 1_000 + n }, true, "")
                };
                pieces.push(ask);
                seq += 1;
            }
            pieces.push(spawn(seq, None));
            seq += 1;
        }
        let last = seq - 1;
        for piece in pieces {
            assert_eq!(store.take(&node, &piece), Taken::Next);
            store.write(&node, piece).await;
        }
        store.flush().await;
        // One ask row of an old shape, which no longer reads as an ask.
        {
            let raw = Connection::open(dir.join("transcripts.db")).unwrap();
            let changed = raw.execute("UPDATE detail SET body = '{\"ask\":{\"shape\":\"old\"},\"detail\":7}' WHERE seq = 3", []).unwrap();
            assert_eq!(changed, 1);
        }
        let read = |seq: u64| {
            let (store, thread) = (store.clone(), thread.clone());
            tokio::task::spawn_blocking(move || store.action_detail(&thread, seq).unwrap())
        };
        let whole = read(last).await.unwrap().expect("the newest piece of a long subagent is an action's");
        assert_eq!(whole.input.as_ref(), Some(&asked), "what it was asked, from its first piece");
        assert_eq!(whole.tool, "unknown");
        assert!(read(3).await.unwrap().is_none(), "an ask's piece is no action's");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_subagent_trace_is_put_together_oldest_first_across_its_pieces() {
        let dir = scratch("action-detail-trace");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let thread: ThreadId = ids.id(1);
        let (store, _out, _marks) = store(&dir, &node);
        let step = |kind: SubagentTraceKind, of: Option<&str>, call: Option<&str>, text: &str| SubagentTraceItem {
            subagent_id: of.map(str::to_owned),
            at: 1,
            kind,
            call_id: call.map(str::to_owned),
            label: None,
            tool: None,
            text: (!text.is_empty()).then(|| text.to_owned()),
            input: None,
            is_error: false,
            status: None,
            category: None, visibility: None,
            integration: None,
        };
        let piece = |seq: u64, block: u64, label: &str, state: ActionState, detail: Option<ActionDetail>| EntryFrame {
            entry: Some(EntryBody::Action { label: label.into(), state, output: None, job: None, subagent: None, category: None, tool_id: None, visibility: None, integration: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new() }),
            detail,
            ..text(&thread, seq, block, state == ActionState::Running, "")
        };
        let traced = |trace: Vec<SubagentTraceItem>| Some(ActionDetail { tool: "unknown".into(), subagent_trace: trace, ..ActionDetail::default() });
        let asked = serde_json::json!({ "kind": "unknown", "name": "Agent: Audit", "input": { "prompt": "Audit the sync layer" } });
        let mut pieces = vec![
            mark(&thread, 1, TurnMark::Started { harness: None, model: None, member: false, grant: None }),
            piece(2, 2, "Agent: Audit", ActionState::Running, Some(ActionDetail { tool: "unknown".into(), input: Some(asked.clone()), ..ActionDetail::default() })),
        ];
        let mut seq = 3;
        let mut expected: Vec<(SubagentTraceKind, Option<String>, Option<String>)> = Vec::new();
        for n in 0..12u64 {
            let call = format!("c{n}");
            let mut part = vec![step(SubagentTraceKind::ToolCall, None, Some(&call), ""), step(SubagentTraceKind::ToolResult, None, Some(&call), "ok")];
            expected.push((SubagentTraceKind::ToolCall, None, Some(call.clone())));
            expected.push((SubagentTraceKind::ToolResult, None, Some(call.clone())));
            if n == 4 {
                // A nested subagent's steps keep its id.
                part.push(step(SubagentTraceKind::ToolCall, Some("k1"), Some("x1"), ""));
                expected.push((SubagentTraceKind::ToolCall, Some("k1".into()), Some("x1".into())));
                // Words that stream on into the next part.
                part.push(step(SubagentTraceKind::Reply, None, None, "Hel"));
                expected.push((SubagentTraceKind::Reply, None, None));
            }
            if n == 5 {
                // The rest of the same words first, then a step.
                part.insert(0, step(SubagentTraceKind::Reply, None, None, "lo"));
            }
            // Another call beside it, with its own detail: never mixed in.
            pieces.push(piece(seq, 100 + n, "ls", ActionState::Done, Some(ActionDetail { tool: "exec".into(), input: Some(serde_json::json!({ "command": "ls" })), subagent_trace: vec![step(SubagentTraceKind::Reply, None, None, "not mine")], ..ActionDetail::default() })));
            seq += 1;
            // A spawn said again says what it was given again, beside steps
            // of its trace: the steps before it are still read.
            let mut detail = traced(part);
            if n == 6 {
                detail.as_mut().unwrap().input = Some(asked.clone());
            }
            if n == 9 {
                detail.as_mut().unwrap().subagent_trace_truncated = true;
            }
            pieces.push(piece(seq, 2, "Agent: Audit", ActionState::Running, detail));
            seq += 1;
        }
        let mid = seq - 1;
        pieces.push(piece(seq, 2, "Agent: Audit", ActionState::Done, Some(ActionDetail { tool: "unknown".into(), output: Some("Lists order by rank.".into()), exit_code: Some(0), subagent_trace: vec![step(SubagentTraceKind::Done, None, None, "Lists order by rank.")], ..ActionDetail::default() })));
        expected.push((SubagentTraceKind::Done, None, None));
        let last = seq;
        for piece in pieces {
            assert_eq!(store.take(&node, &piece), Taken::Next);
            store.write(&node, piece).await;
        }
        store.flush().await;
        let read = |seq: u64| {
            let (store, thread) = (store.clone(), thread.clone());
            tokio::task::spawn_blocking(move || store.action_detail(&thread, seq).unwrap())
        };
        let whole = read(last).await.unwrap().expect("an action's");
        let got: Vec<_> = whole.subagent_trace.iter().map(|item| (item.kind, item.subagent_id.clone(), item.call_id.clone())).collect();
        assert_eq!(got, expected, "oldest first, every part, nothing of another call");
        let reply = whole.subagent_trace.iter().find(|item| item.kind == SubagentTraceKind::Reply).unwrap();
        assert_eq!(reply.text.as_deref(), Some("Hello"), "words split across two parts are one step again");
        // What it was given, what it returned and how: as for any action.
        assert_eq!(whole.input.as_ref(), Some(&asked));
        assert_eq!((whole.output.as_deref(), whole.exit_code, whole.tool.as_str()), (Some("Lists order by rank."), Some(0), "unknown"));
        assert!(whole.subagent_trace_truncated, "a part said it stops short");
        // Read at an earlier piece: the trace so far.
        let earlier = read(mid).await.unwrap().unwrap();
        assert_eq!(earlier.subagent_trace.len(), expected.len() - 1);
        assert_eq!(earlier.output, None);
        // A plain call beside it reads as it always has, its own steps alone.
        let other = read(3).await.unwrap().unwrap();
        assert_eq!((other.tool.as_str(), other.subagent_trace.len()), ("exec", 1));
    }

    #[test]
    fn a_trace_put_together_is_cut_at_its_cap_and_keeps_how_it_ended() {
        let item = |n: usize| SubagentTraceItem {
            subagent_id: None,
            at: n as Millis,
            kind: SubagentTraceKind::ToolCall,
            call_id: Some(format!("c{n}")),
            label: None,
            tool: None,
            text: None,
            input: None,
            is_error: false,
            status: None,
            category: None, visibility: None,
            integration: None,
        };
        let done = SubagentTraceItem { kind: SubagentTraceKind::Done, call_id: None, text: Some("All done".into()), ..item(9_999) };
        // Newest part first, as read.
        let mut newest: Vec<SubagentTraceItem> = (TRACE_ITEMS..TRACE_ITEMS + 10).map(item).collect();
        newest.push(done);
        let parts = vec![newest, (0..TRACE_ITEMS).map(item).collect()];
        let (trace, cut) = trace_whole(parts);
        assert!(cut);
        assert_eq!(trace.len(), TRACE_ITEMS);
        assert_eq!(trace[0].call_id.as_deref(), Some("c0"));
        let last = trace.last().unwrap();
        assert_eq!((last.kind, last.text.as_deref()), (SubagentTraceKind::Done, Some("All done")), "how it ended, kept past the cap");
        let (all, cut) = trace_whole(vec![vec![item(1)], vec![item(0)]]);
        assert!(!cut);
        assert_eq!(all.iter().map(|i| i.at).collect::<Vec<_>>(), [0, 1]);
    }

    #[test]
    fn a_call_or_return_said_again_is_put_in_place_and_an_unknown_kind_left_out() {
        let step = |kind: SubagentTraceKind, call: &str, words: &str, at: Millis| SubagentTraceItem {
            subagent_id: Some("k1".into()),
            at,
            kind,
            call_id: Some(call.into()),
            label: (kind == SubagentTraceKind::ToolCall).then(|| words.to_owned()),
            tool: None,
            text: (kind != SubagentTraceKind::ToolCall).then(|| words.to_owned()),
            input: None,
            is_error: false,
            status: None,
            category: None, visibility: None,
            integration: None,
        };
        let other = SubagentTraceItem { kind: SubagentTraceKind::Other, ..step(SubagentTraceKind::Reply, "x", "?", 4) };
        let first = vec![step(SubagentTraceKind::ToolCall, "n1", "tool", 1), step(SubagentTraceKind::ToolResult, "n1", "run", 2)];
        // The same call of another subagent is another call.
        let elsewhere = SubagentTraceItem { subagent_id: None, ..step(SubagentTraceKind::ToolCall, "n1", "mine", 3) };
        let second = vec![step(SubagentTraceKind::ToolCall, "n1", "cargo test", 5), other, step(SubagentTraceKind::ToolResult, "n1", "run, 3 passed", 6), elsewhere];
        let (trace, cut) = trace_whole(vec![second, first]);
        assert!(!cut);
        let seen: Vec<_> = trace.iter().map(|i| (i.kind, i.subagent_id.as_deref(), i.label.as_deref().or(i.text.as_deref()), i.at)).collect();
        assert_eq!(
            seen,
            [
                (SubagentTraceKind::ToolCall, Some("k1"), Some("cargo test"), 1),
                (SubagentTraceKind::ToolResult, Some("k1"), Some("run, 3 passed"), 2),
                (SubagentTraceKind::ToolCall, None, Some("mine"), 3),
            ]
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_subagents_trace_reads_whole_past_thousands_of_other_calls_beside_it() {
        let dir = scratch("action-detail-block");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let thread: ThreadId = ids.id(1);
        let (store, _out, _marks) = store(&dir, &node);
        let step = |n: u64| SubagentTraceItem {
            subagent_id: None,
            at: n as Millis,
            kind: SubagentTraceKind::ToolCall,
            call_id: Some(format!("c{n}")),
            label: None,
            tool: None,
            text: None,
            input: None,
            is_error: false,
            status: None,
            category: None, visibility: None,
            integration: None,
        };
        let piece = |seq: u64, block: u64, state: ActionState, detail: ActionDetail| EntryFrame {
            entry: Some(EntryBody::Action { label: "a call".into(), state, output: None, job: None, subagent: None, category: None, tool_id: None, visibility: None, integration: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new() }),
            detail: Some(detail),
            ..text(&thread, seq, block, state == ActionState::Running, "")
        };
        let asked = serde_json::json!({ "kind": "unknown", "name": "Agent: Long", "input": { "prompt": "Work a long time" } });
        let mut pieces = vec![
            mark(&thread, 1, TurnMark::Started { harness: None, model: None, member: false, grant: None }),
            piece(2, 2, ActionState::Running, ActionDetail { tool: "unknown".into(), input: Some(asked.clone()), subagent_trace: vec![step(0)], ..ActionDetail::default() }),
        ];
        // More than ACTION_LOOKBACK details of other calls between its first piece and its last.
        let mut seq = 3;
        for n in 0..(ACTION_LOOKBACK as u64 + 200) {
            pieces.push(piece(seq, 10 + n, ActionState::Done, ActionDetail { tool: "exec".into(), input: Some(serde_json::json!({ "command": "ls" })), output: Some("x".into()), ..ActionDetail::default() }));
            seq += 1;
            if n % 1000 == 0 {
                pieces.push(piece(seq, 2, ActionState::Running, ActionDetail { tool: "unknown".into(), subagent_trace: vec![step(seq)], ..ActionDetail::default() }));
                seq += 1;
            }
        }
        pieces.push(piece(seq, 2, ActionState::Done, ActionDetail { tool: "unknown".into(), output: Some("Done long".into()), ..ActionDetail::default() }));
        let last = seq;
        for piece in pieces {
            assert_eq!(store.take(&node, &piece), Taken::Next);
            store.write(&node, piece).await;
        }
        store.flush().await;
        let (store2, thread2) = (store.clone(), thread.clone());
        let whole = tokio::task::spawn_blocking(move || store2.action_detail(&thread2, last).unwrap()).await.unwrap().unwrap();
        assert_eq!(whole.input.as_ref(), Some(&asked), "what it was asked, from its first piece, past every other call");
        assert_eq!(whole.output.as_deref(), Some("Done long"));
        assert_eq!(whole.subagent_trace.len(), 6, "every part of its trace: {:?}", whole.subagent_trace.iter().map(|i| i.at).collect::<Vec<_>>());
        assert_eq!(whole.subagent_trace[0].at, 0);
        assert!(!whole.subagent_trace_truncated);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn pieces_are_kept_in_order_and_acknowledged_once_written() {
        let dir = scratch("order");
        let mut ids = IdGen::new();
        let (node, other): (NodeId, NodeId) = (ids.id(1), ids.id(1));
        let thread: ThreadId = ids.id(1);
        let (store, mut out, mut marks) = store(&dir, &node);

        let member: pill_proto::MemberId = ids.id(1);
        let first = EntryFrame {
            entry: Some(EntryBody::Message { from: MessageFrom::Member { member: member.clone() }, text: "Never send on a Friday".into(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None }),
            ..text(&thread, 1, 1, false, "")
        };
        assert_eq!(store.take(&node, &first), Taken::Next);
        store.write(&node, first.clone()).await;
        let second = mark(&thread, 2, TurnMark::Started { harness: Some("p".into()), model: None, member: false, grant: None });
        assert_eq!(store.take(&node, &second), Taken::Next);
        store.write(&node, second).await;
        // Nothing is acknowledged before it is written.
        assert!(store.view(&thread).unwrap().last_seq <= 2);
        store.flush().await;
        assert_eq!(store.view(&thread).unwrap().last_seq, 2);
        assert_eq!(acks(&mut out).last(), Some(&(thread.clone(), 2)));
        assert!(matches!(marks.try_recv(), Ok(Msg::Mark { seq: 2, .. })));

        // Streamed text: the last line is a line, not the last few words.
        for (seq, words) in [(3, "The first line\nand the sec"), (4, "ond, which goes"), (5, " on.\n")] {
            let piece = text(&thread, seq, 2, seq != 5, words);
            assert_eq!(store.take(&node, &piece), Taken::Next);
            store.write(&node, piece).await;
        }
        store.flush().await;
        assert_eq!(store.view(&thread).unwrap().last_line, "and the second, which goes on.");
        // An action carries what it was given beside it.
        let action = EntryFrame {
            entry: Some(EntryBody::Action { label: "Read the contract".into(), state: ActionState::Done, output: None, job: None, subagent: None, category: None, tool_id: None, visibility: None, integration: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new() }),
            detail: Some(ActionDetail { tool: "read".into(), input: Some(serde_json::json!({"path": "contract"})), ..ActionDetail::default() }),
            ..text(&thread, 6, 3, false, "")
        };
        store.take(&node, &action);
        store.write(&node, action).await;
        store.flush().await;
        let view = store.view(&thread).unwrap();
        assert_eq!(view.last_line, "Read the contract");
        assert!(view.turn_open && view.started_seq == 2);
        assert_eq!(view.node.as_ref(), Some(&node));

        // A repeat is dropped; one that is already written can be acknowledged again.
        assert_eq!(store.take(&node, &text(&thread, 4, 2, true, "ond, which goes")), Taken::Repeat { have: 6 });
        // A gap is not papered over: nothing is kept of it, however often it comes.
        let ahead = text(&thread, 9, 4, false, "from further on");
        assert_eq!(store.take(&node, &ahead), Taken::Gap { have: 6, times: 1 });
        assert_eq!(store.take(&node, &ahead), Taken::Gap { have: 6, times: 2 });
        // Another node may not write into this thread.
        assert_eq!(store.take(&other, &text(&thread, 7, 4, false, "not mine")), Taken::Foreign);

        let end = mark(&thread, 7, TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: Some("cut".into()), how: None, grant: None, prompt_persisted: false });
        assert_eq!(store.take(&node, &end), Taken::Next);
        store.write(&node, end).await;
        store.flush().await;
        let view = store.view(&thread).unwrap();
        assert!(!view.turn_open);
        assert_eq!((view.ended_seq, view.outcome, view.error.as_deref()), (7, Some(TurnOutcome::Interrupted), Some("cut")));

        let list = tokio::task::spawn_blocking({
            let (store, thread) = (store.clone(), thread.clone());
            move || store.read(&thread, 0, 100, true).unwrap()
        })
        .await
        .unwrap();
        assert_eq!(list.iter().map(|piece| piece.seq).collect::<Vec<_>>(), (1..=7).collect::<Vec<_>>());
        assert_eq!(list[0], first);
        assert!(list[5].detail.as_ref().is_some_and(|detail| detail.tool == "read"));
        let range = store.read(&thread, 2, 3, false).unwrap();
        assert_eq!(range.iter().map(|piece| piece.seq).collect::<Vec<_>>(), [3, 4, 5]);
        assert!(store.read(&thread, 5, 10, false).unwrap()[0].detail.is_none(), "detail is read only when asked for");

        // The record can check a rule's words against what the member said.
        let said = store.said().unwrap();
        let told = said.message(&thread, 1).expect("the member's message");
        assert_eq!((told.member, told.text.as_str()), (member, "Never send on a Friday"));
        assert!(told.at.is_some(), "with when it was kept");
        assert_eq!(said.message(&thread, 3), None, "the agent's words are not a member's");
        assert_eq!(said.message(&thread, 99), None);

        let tally = store.tally();
        assert_eq!((tally.taken, tally.written, tally.repeats, tally.gaps, tally.foreign), (7, 7, 1, 2, 1));
        assert!(tally.writes <= 7);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A source to fork: the member's message carrying a file (1), a turn
    /// (2..=7) with words streamed in two pieces (3, 4), an action with what
    /// it was given (5), a question its harness asked still open (6), its
    /// end (7); the member's next message (8), and a turn still running
    /// (9), its words still streaming (10).
    async fn fork_source(store: &Transcripts, node: &NodeId, thread: &ThreadId, member: &pill_proto::MemberId) -> Vec<EntryFrame> {
        let file = MessageFile { id: "att_01ARZ3NDEKTSV4RRFFQ69G5FB1".parse().unwrap(), name: "notes.png".into(), mime: "image/png".into() };
        let said = |seq: u64, words: &str, files: Vec<MessageFile>| EntryFrame {
            entry: Some(EntryBody::Message { from: MessageFrom::Member { member: member.clone() }, text: words.into(), mentions: Vec::new(), files, via: None, in_app: true, via_from: None, sender_name: None, attached: None }),
            ..text(thread, seq, 0, false, "")
        };
        let ask: AskId = "ask_01ARZ3NDEKTSV4RRFFQ69G5FB2".parse().unwrap();
        let pieces = vec![
            said(1, "Write the release notes", vec![file]),
            mark(thread, 2, TurnMark::Started { harness: Some("p".into()), model: None, member: false, grant: None }),
            text(thread, 3, 3, true, "The release notes:\n"),
            text(thread, 4, 3, false, "- forks ship"),
            EntryFrame {
                entry: Some(EntryBody::Action { label: "Read the changelog".into(), state: ActionState::Done, output: None, job: None, subagent: None, category: None, tool_id: None, visibility: None, integration: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new() }),
                detail: Some(ActionDetail { tool: "read".into(), input: Some(serde_json::json!({"path": "CHANGELOG"})), ..ActionDetail::default() }),
                ..text(thread, 5, 5, false, "")
            },
            EntryFrame { entry: Some(EntryBody::Ask { ask }), ask: Some(AskDetail { state: AskState::Open, ..AskDetail::default() }), ..text(thread, 6, 6, false, "") },
            mark(thread, 7, TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false }),
            said(8, "Shorter please", Vec::new()),
            mark(thread, 9, TurnMark::Started { harness: Some("p".into()), model: None, member: false, grant: None }),
            text(thread, 10, 10, true, "Shorter notes"),
        ];
        for piece in &pieces {
            assert_eq!(store.take(node, piece), Taken::Next);
            store.write(node, piece.clone()).await;
        }
        store.flush().await;
        pieces
    }

    fn read_all(store: &Transcripts, thread: &ThreadId) -> Vec<EntryFrame> {
        store.read(thread, 0, 1_000, true).unwrap()
    }

    /// A fork of a whole thread holds, the moment its copy returns, every
    /// piece its source wrote, numbered from 1 with no gap and its blocks
    /// renumbered with them: messages with the files they carried, actions
    /// with what they were given, words found by Memory. What a harness
    /// asked that is still open is left out; a block still streaming and a
    /// turn still running are closed where the copy ends. Its node's next
    /// piece follows the copy; one below it is a repeat.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_fork_holds_its_sources_conversation_numbered_from_one() {
        let dir = scratch("fork-whole");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let (source, dest): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        let member: pill_proto::MemberId = ids.id(1);
        let (store, _out, _marks) = store(&dir, &node);
        let pieces = fork_source(&store, &node, &source, &member).await;

        let copied = store.fork_copy(&source, &dest, &[], 1, None).await.unwrap();
        assert_eq!((copied.pieces, copied.upto), (10, 10));
        assert_eq!(copied.last_line, "Shorter notes", "the row's line before its first turn");
        assert!(store.view(&dest).unwrap().fork_carry, "its first turn is owed the conversation");
        let list = read_all(&store, &dest);
        assert_eq!(list.iter().map(|p| p.seq).collect::<Vec<_>>(), (1..=10).collect::<Vec<_>>());
        assert!(list.iter().all(|p| p.thread == dest));
        // The message keeps its file.
        assert_eq!(list[0].entry, pieces[0].entry);
        // The streamed words, one block renumbered; the action with what it was given.
        assert_eq!((list[2].block, list[3].block), (3, 3));
        assert_eq!(list[4].detail.as_ref().map(|d| d.tool.as_str()), Some("read"));
        // The open question is left out: what came after it moved up one.
        assert!(list.iter().all(|p| !matches!(p.entry, Some(EntryBody::Ask { .. }))));
        assert!(matches!(list[5].turn, Some(TurnMark::Ended { outcome: TurnOutcome::Completed, .. })));
        // The running turn's words are closed, and the turn with them, as stopped.
        let streaming = &list[8];
        assert_eq!((streaming.block, streaming.open), (9, false));
        assert!(matches!(list[9].turn, Some(TurnMark::Ended { outcome: TurnOutcome::Interrupted, .. })), "{:?}", list[9]);
        // No question is waited on in the fork.
        assert!(!store.asking(&dest));
        assert!(store.open_asks().iter().all(|(_, open)| open.thread != dest));

        let view = store.view(&dest).unwrap();
        assert_eq!((view.last_seq, view.turn_open, view.node.clone()), (10, false, None));
        assert_eq!(view.last_line, "Shorter notes");
        assert_eq!((view.ended_seq, view.told_seq), (10, 10), "its copied ends are never told again");
        // The member's messages read as his, for an edit in the fork.
        let members = store.said().unwrap();
        assert_eq!(members.message(&dest, 7).map(|s| s.text), Some("Shorter please".to_owned()));
        // Found by Memory, as the fork's.
        let hits = store.search(&said::match_all("release notes").unwrap(), 10, 10).unwrap();
        assert!(hits.iter().any(|hit| hit.thread == dest), "{} hits, none the fork's", hits.len());

        // Its node goes on after the copy.
        assert_eq!(store.take(&node, &text(&dest, 3, 3, false, "late")), Taken::Repeat { have: 10 });
        let next = text(&dest, 11, 11, false, "Here is the outro");
        assert_eq!(store.take(&node, &next), Taken::Next);
        store.write(&node, next).await;
        store.flush().await;
        assert_eq!(store.view(&dest).unwrap().last_seq, 11);
        // The source is as it was.
        assert_eq!(read_all(&store, &source).len(), 10);
        assert_eq!(store.view(&source).unwrap().last_seq, 10);

        // Told again, the fork is left as it is.
        assert_eq!(store.fork_copy(&source, &dest, &[], 1, None).await.unwrap().pieces, 11);
        assert_eq!(read_all(&store, &dest).len(), 11);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A fork up to a piece keeps the pieces up to it alone: from a member's
    /// message after an ended turn, exactly them; from inside a turn that
    /// said something, with that turn's own end after it; from a turn that
    /// had said nothing yet, without the turn. A piece past the end is
    /// refused and nothing is kept.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_fork_up_to_a_piece_keeps_what_came_before_it() {
        let dir = scratch("fork-upto");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let source: ThreadId = ids.id(1);
        let member: pill_proto::MemberId = ids.id(1);
        let (store, _out, _marks) = store(&dir, &node);
        fork_source(&store, &node, &source, &member).await;

        // At the member's second message: the first turn whole, the open question left out.
        let at_message: ThreadId = ids.id(1);
        let copied = store.fork_copy(&source, &at_message, &[], 1, Some(8)).await.unwrap();
        assert_eq!((copied.pieces, copied.upto), (7, 8));
        let list = read_all(&store, &at_message);
        assert!(matches!(&list[6].entry, Some(EntryBody::Message { text, .. }) if text == "Shorter please"));

        // Inside the first turn, at its first streamed words: closed, and the turn closed with its own end.
        let mid_turn: ThreadId = ids.id(1);
        assert_eq!(store.fork_copy(&source, &mid_turn, &[], 1, Some(3)).await.unwrap().pieces, 4);
        let list = read_all(&store, &mid_turn);
        assert!(!list[2].open);
        assert!(matches!(list[3].turn, Some(TurnMark::Ended { outcome: TurnOutcome::Completed, .. })));

        // At a turn's start, before it said anything: the turn is left out.
        let at_start: ThreadId = ids.id(1);
        assert_eq!(store.fork_copy(&source, &at_start, &[], 1, Some(2)).await.unwrap().pieces, 1);
        assert_eq!(read_all(&store, &at_start).len(), 1);

        // Past the end: refused, nothing kept, and the id still free.
        let past: ThreadId = ids.id(1);
        let refused = store.fork_copy(&source, &past, &[], 1, Some(99)).await.unwrap_err();
        assert!(refused.contains("past the end"), "{refused}");
        assert!(read_all(&store, &past).is_empty());
        assert!(store.view(&past).is_none_or(|view| view.last_seq == 0));
        // Never into itself.
        assert!(store.fork_copy(&source, &source, &[], 1, None).await.is_err());

        // Dropped (the record refused the fork): nothing of it is kept.
        store.forget(&at_start);
        store.flush().await;
        assert!(read_all(&store, &at_start).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A fork of an edited thread keeps what the version forked from shows:
    /// the first version its own pieces, the second its parent's before the
    /// edit and then its own.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_fork_keeps_what_its_version_shows() {
        let dir = scratch("fork-versions");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let source: ThreadId = ids.id(1);
        let member: pill_proto::MemberId = ids.id(1);
        let (store, _out, _marks) = store(&dir, &node);
        fork_source(&store, &node, &source, &member).await;
        // Version 1 wrote 1..=8; the message at 8 was edited, and version 2 runs from 9.
        let v = |n: u32, parent: u32, edited: Option<u64>, from: Option<u64>, until: Option<u64>| pill_proto::ThreadVersion { n, parent, edited, from, until, message: None, text: String::new(), by: None, at: 0 };
        let versions = vec![v(1, 0, None, Some(0), Some(8)), v(2, 1, Some(8), Some(9), None)];

        let first: ThreadId = ids.id(1);
        store.fork_copy(&source, &first, &versions, 1, None).await.unwrap();
        let said: Vec<String> = read_all(&store, &first).iter().filter_map(|p| match &p.entry { Some(EntryBody::Message { text, .. }) => Some(text.clone()), _ => None }).collect();
        assert_eq!(said, ["Write the release notes", "Shorter please"]);
        assert!(read_all(&store, &first).iter().all(|p| !matches!(p.entry, Some(EntryBody::Text { ref text }) if text == "Shorter notes")));

        let second: ThreadId = ids.id(1);
        store.fork_copy(&source, &second, &versions, 2, None).await.unwrap();
        let list = read_all(&store, &second);
        let said: Vec<String> = list.iter().filter_map(|p| match &p.entry { Some(EntryBody::Message { text, .. }) => Some(text.clone()), _ => None }).collect();
        assert_eq!(said, ["Write the release notes"], "the edited message is not shown by the version after it");
        assert!(list.iter().any(|p| matches!(p.entry, Some(EntryBody::Text { ref text }) if text == "Shorter notes")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A version that branched from a message its turn opened with (the
    /// turn's start written before the message) shows that start and
    /// nothing of the turn after it: the fork leaves the empty turn out, so
    /// it never draws a turn that says nothing, and every turn it keeps is
    /// whole, one start and one end.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_fork_never_keeps_a_turn_its_version_cut_short() {
        let dir = scratch("fork-cut-turn");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let source: ThreadId = ids.id(1);
        let member: pill_proto::MemberId = ids.id(1);
        let (store, _out, _marks) = store(&dir, &node);
        let said = |seq: u64, words: &str| EntryFrame {
            entry: Some(EntryBody::Message { from: MessageFrom::Member { member: member.clone() }, text: words.into(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: true, via_from: None, sender_name: None, attached: None }),
            ..text(&source, seq, 0, false, "")
        };
        let start = |seq: u64| mark(&source, seq, TurnMark::Started { harness: Some("p".into()), model: None, member: true, grant: None });
        let end = |seq: u64| mark(&source, seq, TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false });
        // Version 1: a turn (1..=4), then a turn opened by the member's
        // message at 6, its start written first (5..=8). The message at 6
        // is edited: version 2 runs from 9.
        let pieces = vec![
            said(1, "Draft the notes"),
            start(2),
            text(&source, 3, 3, false, "The notes"),
            end(4),
            start(5),
            said(6, "Shorter"),
            text(&source, 7, 7, false, "Shorter notes"),
            end(8),
            start(9),
            said(10, "Shorter, three lines"),
            text(&source, 11, 11, false, "Three lines"),
            end(12),
        ];
        for piece in &pieces {
            assert_eq!(store.take(&node, piece), Taken::Next);
            store.write(&node, piece.clone()).await;
        }
        store.flush().await;
        let v = |n: u32, parent: u32, edited: Option<u64>, from: Option<u64>, until: Option<u64>| pill_proto::ThreadVersion { n, parent, edited, from, until, message: None, text: String::new(), by: None, at: 0 };
        let versions = vec![v(1, 0, None, Some(0), Some(8)), v(2, 1, Some(6), Some(9), None)];

        let dest: ThreadId = ids.id(1);
        assert_eq!(store.fork_copy(&source, &dest, &versions, 2, None).await.unwrap().pieces, 8);
        let list = read_all(&store, &dest);
        let starts = list.iter().filter(|p| matches!(p.turn, Some(TurnMark::Started { .. }))).count();
        let ends = list.iter().filter(|p| matches!(p.turn, Some(TurnMark::Ended { .. }))).count();
        assert_eq!((starts, ends), (2, 2), "{list:?}");
        // Each start is followed by what its turn said before its end.
        for (at, piece) in list.iter().enumerate() {
            if matches!(piece.turn, Some(TurnMark::Started { .. })) {
                assert!(!matches!(list.get(at + 1).and_then(|p| p.turn.as_ref()), Some(TurnMark::Started { .. })), "a start with nothing after it: {list:?}");
            }
        }
        let said: Vec<String> = list.iter().filter_map(|p| match &p.entry { Some(EntryBody::Message { text, .. }) => Some(text.clone()), _ => None }).collect();
        assert_eq!(said, ["Draft the notes", "Shorter, three lines"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Work still under way in the source when it is forked is settled in
    /// the copy, so the fork never shows it running for ever: a subagent
    /// (and the ones under it) and its action stopped, a consult stopped
    /// with why, a question between threads ended either way; the source's
    /// own helper threads are left out. What had ended is copied as it was.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_fork_settles_work_its_source_still_had_under_way() {
        use pill_proto::transcript::{ConsultState, PeerAskState, PeerDirection, SubagentRun};
        let dir = scratch("fork-settle");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let (source, peer, helper): (ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        let run = SubagentRun { task: "Scan the repo".into(), steps: 3, children: vec![SubagentRun { task: "Read the docs".into(), state: Some(ActionState::Running), ..SubagentRun::default() }], ..SubagentRun::default() };
        let action = |seq: u64, block: u64, state: ActionState, subagent: Option<SubagentRun>| EntryFrame {
            entry: Some(EntryBody::Action { label: "Agent: Scan the repo".into(), state, output: None, job: None, subagent, category: None, tool_id: None, visibility: None, integration: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new() }),
            ..text(&source, seq, block, false, "")
        };
        let consult = |seq: u64, state: ConsultState| EntryFrame {
            entry: Some(EntryBody::Consult { consult_id: format!("c{seq}"), model: "m".into(), harness: None, effort: None, role: None, role_name: None, question: "Is it right?".into(), read_only: false, blocking: false, started_at: Some(1), state, answer: None, error: None, duration_ms: None, turn: 1 }),
            ..text(&source, seq, seq, false, "")
        };
        let peer_ask = |seq: u64, direction: PeerDirection, state: PeerAskState| EntryFrame {
            entry: Some(EntryBody::PeerAsk { ask_id: format!("p{seq}"), direction, peer_thread: peer.clone(), peer_label: "Docs".into(), peer_role: None, question: "Which version?".into(), blocking: false, asked_at: Some(1), wait_ms: None, woke: false, state, answer: None, answered_at: None }),
            ..text(&source, seq, seq, false, "")
        };
        let pieces = vec![
            mark(&source, 1, TurnMark::Started { harness: Some("p".into()), model: None, member: false, grant: None }),
            action(2, 2, ActionState::Running, Some(run.clone())),
            action(3, 3, ActionState::Done, Some(SubagentRun { state: Some(ActionState::Running), ..run.clone() })),
            consult(4, ConsultState::Running),
            consult(5, ConsultState::Done),
            peer_ask(6, PeerDirection::Outgoing, PeerAskState::Waiting),
            peer_ask(7, PeerDirection::Incoming, PeerAskState::Sent),
            peer_ask(8, PeerDirection::Outgoing, PeerAskState::Answered),
            EntryFrame { entry: Some(EntryBody::Helper { thread: helper.clone(), state: Progress::Running }), ..text(&source, 9, 9, false, "") },
            text(&source, 10, 10, false, "Still at it"),
        ];
        for piece in &pieces {
            assert_eq!(store.take(&node, piece), Taken::Next);
            store.write(&node, piece.clone()).await;
        }
        store.flush().await;
        let dest: ThreadId = ids.id(1);
        assert_eq!(store.fork_copy(&source, &dest, &[], 1, None).await.unwrap().pieces, 10, "less the helper, plus the turn's end");
        let list = read_all(&store, &dest);
        let entries: Vec<&EntryBody> = list.iter().filter_map(|p| p.entry.as_ref()).collect();
        assert!(entries.iter().all(|e| !matches!(e, EntryBody::Helper { .. })), "the source's helper is no helper of the fork's");
        let actions: Vec<(ActionState, Option<ActionState>, Option<ActionState>)> = entries
            .iter()
            .filter_map(|e| match e {
                EntryBody::Action { state, subagent: Some(run), .. } => Some((*state, run.state, run.children[0].state)),
                _ => None,
            })
            .collect();
        assert_eq!(actions, [(ActionState::Failed, None, Some(ActionState::Failed)), (ActionState::Done, Some(ActionState::Failed), Some(ActionState::Failed))]);
        let consults: Vec<(ConsultState, bool)> = entries.iter().filter_map(|e| match e { EntryBody::Consult { state, error, .. } => Some((*state, error.is_some())), _ => None }).collect();
        assert_eq!(consults, [(ConsultState::Failed, true), (ConsultState::Done, false)]);
        let peers: Vec<PeerAskState> = entries.iter().filter_map(|e| match e { EntryBody::PeerAsk { state, .. } => Some(*state), _ => None }).collect();
        assert_eq!(peers, [PeerAskState::Ended, PeerAskState::Ended, PeerAskState::Answered]);
        // The source is as it was.
        assert!(read_all(&store, &source).iter().any(|p| matches!(p.entry, Some(EntryBody::Consult { state: ConsultState::Running, .. }))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A long thread is copied a part at a time, each its own write, and
    /// reads whole once the last is in; one past the copy's limits is
    /// refused with nothing kept. The owed carryover is kept on disk, and
    /// let go of once it is given.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_long_fork_is_copied_in_parts_within_its_limits() {
        let dir = scratch("fork-parts");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let source: ThreadId = ids.id(1);
        let dest: ThreadId = ids.id(1);
        {
            let (store, _out, _marks) = store(&dir, &node);
            let pieces: Vec<EntryFrame> = (1..=25u64).map(|seq| text(&source, seq, seq, false, &format!("line {seq} of the plan"))).collect();
            hand(&store, &node, pieces).await;
            store.flush().await;
            let small = ForkLimits { pieces: 10, bytes: usize::MAX, chunk: 4 };
            let too_long: ThreadId = ids.id(1);
            let refused = store.fork_copy_within(&source, &too_long, &[], 1, None, small).await.unwrap_err();
            assert_eq!(refused, FORK_TOO_LONG);
            assert!(read_all(&store, &too_long).is_empty(), "nothing kept");
            let tight = ForkLimits { pieces: 100, bytes: 64, chunk: 4 };
            assert_eq!(store.fork_copy_within(&source, &too_long, &[], 1, None, tight).await.unwrap_err(), FORK_TOO_LONG);

            let parts = ForkLimits { pieces: 100, bytes: usize::MAX, chunk: 4 };
            let copied = store.fork_copy_within(&source, &dest, &[], 1, None, parts).await.unwrap();
            assert_eq!((copied.pieces, copied.last_line.as_str()), (25, "line 25 of the plan"));
            let list = read_all(&store, &dest);
            assert_eq!(list.iter().map(|p| p.seq).collect::<Vec<_>>(), (1..=25).collect::<Vec<_>>());
            let view = store.view(&dest).unwrap();
            assert_eq!((view.last_seq, view.fork_carry), (25, true));
            let hits = store.search(&said::match_all("line plan").unwrap(), 50, 50).unwrap();
            assert_eq!(hits.iter().filter(|hit| hit.thread == dest).count(), 25, "every part indexed");
            assert_eq!(store.take(&node, &text(&dest, 26, 26, false, "next")), Taken::Next, "its node goes on after the copy");
        }
        // Owed across a restart, until given.
        let (store, _out, _marks) = super::tests::store(&dir, &node);
        assert!(store.view(&dest).unwrap().fork_carry, "kept on disk");
        store.set_durable(&dest, Meta::ForkCarry(false)).await;
        drop(store);
        let (store, _out, _marks) = super::tests::store(&dir, &node);
        assert!(!store.view(&dest).unwrap().fork_carry, "given once, never owed again");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn retract(thread: &ThreadId, seq: u64, block: u64) -> EntryFrame {
        EntryFrame { entry: None, retract: true, ..text(thread, seq, block, false, "") }
    }

    /// A harness's abandoned request said its thinking and part of its
    /// words before it was sent again: the pieces that take them back are
    /// heard live in order, the words are kept as taken back in their place
    /// (so every number is still there), never found and never the last
    /// line, and that holds after a restart. A piece that takes back a
    /// block of any other kind (a message, an action) takes nothing, and
    /// one said again takes nothing more.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_retract_takes_back_a_blocks_words_everywhere_and_nothing_else() {
        let dir = scratch("retract");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let (thread, other): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        let member: pill_proto::MemberId = ids.id(1);
        let (store, _out, _marks) = store(&dir, &node);
        let (_, mut heard) = store.listen(&thread, 64);
        let thinking = |seq: u64, open: bool, words: &str| EntryFrame { entry: Some(EntryBody::Thinking { text: words.into() }), ..text(&thread, seq, 4, open, "") };
        let label = "Read the contract";
        hand(
            &store,
            &node,
            vec![
                EntryFrame {
                    entry: Some(EntryBody::Message { from: MessageFrom::Member { member }, text: "Sum the invoices".into(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None }),
                    ..text(&thread, 1, 1, false, "")
                },
                mark(&thread, 2, TurnMark::Started { harness: Some("p".into()), model: None, member: true, grant: None }),
                text(&thread, 3, 2, false, "Looked at the ledger.\n"),
                EntryFrame { entry: Some(EntryBody::Action { label: label.into(), state: ActionState::Done, output: None, job: None, subagent: None, category: None, tool_id: None, visibility: None, integration: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new() }), ..text(&thread, 4, 3, false, "") },
                thinking(5, true, "hmm"),
                thinking(6, false, ""),
                text(&thread, 7, 5, true, "PARTIAL-TRUNC"),
                text(&thread, 8, 5, false, ""),
            ],
        )
        .await;
        store.flush().await;
        assert_eq!(store.view(&thread).unwrap().last_line, "PARTIAL-TRUNC");
        assert_eq!(found(&store, "PARTIAL").len(), 1);

        hand(&store, &node, vec![retract(&thread, 9, 4), retract(&thread, 10, 5), retract(&thread, 11, 3), retract(&thread, 12, 1)]).await;
        store.flush().await;
        // The line before the words taken back is the thread's last again.
        assert_eq!(store.view(&thread).unwrap().last_line, label);
        assert!(found(&store, "PARTIAL").is_empty(), "words taken back are never found");
        assert_eq!(found(&store, "ledger").len(), 1, "words that stand are still found");
        hand(&store, &node, vec![text(&thread, 13, 6, false, "1241"), retract(&thread, 14, 5), mark(&thread, 15, TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false })]).await;
        store.flush().await;
        assert_eq!(store.view(&thread).unwrap().last_line, "1241");
        // Said again: the hub has it, and takes nothing more.
        assert!(matches!(store.take(&node, &retract(&thread, 10, 5)), Taken::Repeat { .. }));

        // Live: every piece, in order, with nothing missing.
        let mut live = Vec::new();
        while let Ok(piece) = heard.try_recv() {
            live.push((piece.seq, piece.retract));
        }
        assert_eq!(live.iter().map(|(seq, _)| *seq).collect::<Vec<_>>(), (1..=15).collect::<Vec<_>>());
        assert_eq!(live.iter().filter(|(_, retract)| *retract).map(|(seq, _)| *seq).collect::<Vec<_>>(), [9, 10, 11, 12, 14]);

        let check = |store: &Transcripts| {
            for read in [store.read(&thread, 0, 100, false).unwrap(), store.read_before(&thread, u64::MAX, 100).unwrap()] {
                assert_eq!(read.iter().map(|p| p.seq).collect::<Vec<_>>(), (1..=15).collect::<Vec<_>>(), "no number is missing");
                let taken: Vec<u64> = read.iter().filter(|p| p.retract).map(|p| p.seq).collect();
                assert_eq!(taken, [5, 6, 7, 8, 9, 10, 11, 12, 14], "the words and the pieces that took them back");
                assert!(read.iter().filter(|p| p.retract).all(|p| p.entry.is_none() && p.turn.is_none() && !p.open));
                assert!(matches!(read[0].entry, Some(EntryBody::Message { .. })), "a message is never taken back");
                assert_eq!(read[2].entry, Some(EntryBody::Text { text: "Looked at the ledger.\n".into() }), "words of an earlier block stand");
                assert!(matches!(read[3].entry, Some(EntryBody::Action { .. })), "an action is never taken back");
                assert_eq!(read[12].entry, Some(EntryBody::Text { text: "1241".into() }));
                // As a client is sent it: nothing of what was taken back.
                let pieces = pill_proto::client::join(read.iter().map(pill_proto::client::Piece::of));
                let said = serde_json::to_string(&pieces).unwrap();
                assert!(!said.contains("PARTIAL") && !said.contains("hmm"), "{said}");
            }
        };
        check(&store);

        // Its words and the piece that takes them back in one write.
        hand(&store, &node, vec![text(&other, 1, 1, true, "GONE-SOON"), retract(&other, 2, 1)]).await;
        store.flush().await;
        assert!(found(&store, "GONE").is_empty());
        assert!(store.read(&other, 0, 10, false).unwrap().iter().all(|p| p.retract && p.entry.is_none()));

        // After a restart.
        drop(store);
        let (store, _out, _marks) = super::tests::store(&dir, &node);
        check(&store);
        assert_eq!(store.view(&thread).unwrap().last_line, "1241");
        assert!(found(&store, "PARTIAL").is_empty());
    }

    /// Two blocks of words of one request taken back, the older first: the
    /// thread's last line is the one before both, never the first block's.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn words_taken_back_block_by_block_leave_the_line_before_them_all() {
        let dir = scratch("retract-two");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let thread: ThreadId = ids.id(1);
        let (store, _out, _marks) = store(&dir, &node);
        hand(
            &store,
            &node,
            vec![
                mark(&thread, 1, TurnMark::Started { harness: Some("p".into()), model: None, member: false, grant: None }),
                text(&thread, 2, 1, false, "Checked the ledger.\n"),
                text(&thread, 3, 2, true, "PARTIAL-ONE\n"),
                text(&thread, 4, 2, false, ""),
                text(&thread, 5, 3, true, "PARTIAL-TWO"),
            ],
        )
        .await;
        store.flush().await;
        assert_eq!(store.view(&thread).unwrap().last_line, "PARTIAL-TWO");
        hand(&store, &node, vec![retract(&thread, 6, 2)]).await;
        store.flush().await;
        assert_eq!(store.view(&thread).unwrap().last_line, "PARTIAL-TWO", "the newer block still stands");
        hand(&store, &node, vec![retract(&thread, 7, 3)]).await;
        store.flush().await;
        assert_eq!(store.view(&thread).unwrap().last_line, "Checked the ledger.", "never the first block taken back");
    }

    /// The hub restarts between a block of words and the piece that takes
    /// it back: the thread's last line is still the one before the block.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn words_taken_back_after_a_restart_leave_the_line_before_them() {
        let dir = scratch("retract-restart");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let thread: ThreadId = ids.id(1);
        let member: pill_proto::MemberId = ids.id(1);
        {
            let (store, _out, _marks) = store(&dir, &node);
            hand(
                &store,
                &node,
                vec![
                    EntryFrame {
                        entry: Some(EntryBody::Message { from: MessageFrom::Member { member }, text: "Sum the invoices\nby month".into(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None }),
                        ..text(&thread, 1, 1, false, "")
                    },
                    mark(&thread, 2, TurnMark::Started { harness: Some("p".into()), model: None, member: true, grant: None }),
                    text(&thread, 3, 2, true, "Adding them up: PARTIAL"),
                ],
            )
            .await;
            store.flush().await;
            assert_eq!(store.view(&thread).unwrap().last_line, "Adding them up: PARTIAL");
        }
        let (store, _out, _marks) = super::tests::store(&dir, &node);
        assert_eq!(store.view(&thread).unwrap().last_line, "Adding them up: PARTIAL", "kept across the restart");
        hand(&store, &node, vec![retract(&thread, 4, 2), text(&thread, 5, 3, false, "Total: 1241")]).await;
        store.flush().await;
        assert_eq!(store.view(&thread).unwrap().last_line, "Total: 1241");
        assert_eq!(store.read(&thread, 0, 10, false).unwrap().iter().filter(|p| p.retract).map(|p| p.seq).collect::<Vec<_>>(), [3, 4]);
        // The line before it, read from what is kept, had the retry not come.
        hand(&store, &node, vec![retract(&thread, 6, 3)]).await;
        store.flush().await;
        assert_eq!(store.view(&thread).unwrap().last_line, "by month");
    }

    fn compaction(thread: &ThreadId, seq: u64, state: Progress) -> EntryFrame {
        EntryFrame {
            thread: thread.clone(),
            seq,
            at: 1_000 + seq as i64,
            block: seq,
            open: false,
            entry: Some(EntryBody::Compaction { before: 90_000, after: 12_000, state, summary: "Where the work stands".into(), trigger: None }),
            detail: None,
            turn: None,
            ask: None,
            retract: false,
        }
    }

    /// The opening a thread's node has, as a restarted hub reads it back.
    fn opening_on_disk(dir: &Path, thread: &ThreadId) -> String {
        let (marks_tx, _marks_rx) = mpsc::unbounded_channel();
        let store = Transcripts::open(&dir.join("transcripts.db"), quick(), Outbox::default(), marks_tx).unwrap();
        store.view(thread).map(|view| view.opening).unwrap_or_default()
    }

    /// A compaction done summarises away what the thread was opened with:
    /// the opening the hub holds for it is forgotten, in memory and on
    /// disk, so its next turn is sent the whole opening again. One still
    /// running, one that failed, or one sent again changes nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_compaction_done_forgets_the_opening_so_the_next_turn_is_opened_again() {
        let dir = scratch("compacted");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let thread: ThreadId = ids.id(1);
        let (store, _out, _marks) = store(&dir, &node);
        let put = |piece: EntryFrame| {
            let store = store.clone();
            let node = node.clone();
            async move {
                assert_eq!(store.take(&node, &piece), Taken::Next);
                store.write(&node, piece).await;
                store.flush().await;
            }
        };
        put(text(&thread, 1, 1, false, "working")).await;
        store.set_durable(&thread, Meta::Opening { digest: "abc/w1".into(), at: 1 }).await;
        // Still running, or failed: the harness has what it was told.
        put(compaction(&thread, 2, Progress::Running)).await;
        put(compaction(&thread, 3, Progress::Failed)).await;
        assert_eq!(store.view(&thread).unwrap().opening, "abc/w1");
        // Done: forgotten here and on disk.
        let done = compaction(&thread, 4, Progress::Done);
        put(done.clone()).await;
        assert_eq!(store.view(&thread).unwrap().opening, "", "the next turn is opened again");
        drop(store);
        assert_eq!(opening_on_disk(&dir, &thread), "");

        // Opened again since: the same compaction sent once more is held
        // already, and forgets nothing.
        let (store, _out, _marks) = self::store(&dir, &node);
        store.set_durable(&thread, Meta::Opening { digest: "def/w1".into(), at: 4 }).await;
        store.write(&node, done).await;
        store.flush().await;
        assert_eq!(store.view(&thread).unwrap().opening, "def/w1");
        drop(store);
        assert_eq!(opening_on_disk(&dir, &thread), "def/w1");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A compaction said with no figures is marked at once and its after
    /// filled in on the same block when its fall is reported. That second
    /// piece is the same compaction: it forgets no opening sent since,
    /// moves no compaction mark on, and is never told a second time. A
    /// compaction running, then done on one block, is still one done.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_compactions_after_filled_in_on_its_block_is_not_a_second_compaction() {
        let dir = scratch("compaction-backfill");
        let mut ids = IdGen::new();
        let (node, thread): (NodeId, ThreadId) = (ids.id(1), ids.id(1));
        let (store, _out, mut marks) = store(&dir, &node);
        let put = |piece: EntryFrame| {
            let store = store.clone();
            let node = node.clone();
            async move {
                assert_eq!(store.take(&node, &piece), Taken::Next);
                store.write(&node, piece).await;
                store.flush().await;
            }
        };
        let compacted = |marks: &mut mpsc::UnboundedReceiver<Msg>| -> Vec<(u64, Option<u64>)> {
            let mut told = Vec::new();
            while let Ok(msg) = marks.try_recv() {
                if let Msg::Compacted { seq, after_tokens, .. } = msg {
                    told.push((seq, after_tokens));
                }
            }
            told
        };
        put(text(&thread, 1, 1, false, "working")).await;
        store.set_durable(&thread, Meta::Opening { digest: "abc/w1".into(), at: 1 }).await;
        // Said with no figures: marked, the opening forgotten, told once.
        let mut said = compaction(&thread, 2, Progress::Done);
        said.entry = Some(EntryBody::Compaction { before: 150_000, after: 0, state: Progress::Done, summary: String::new(), trigger: None });
        put(said).await;
        assert_eq!(store.view(&thread).unwrap().opening, "");
        assert_eq!(store.view(&thread).unwrap().compacted_seq, 2);
        assert_eq!(compacted(&mut marks), [(2, None)]);
        // Opened again after it.
        store.set_durable(&thread, Meta::Opening { digest: "def/w1".into(), at: 2 }).await;
        assert_eq!(store.view(&thread).unwrap().opening, "def/w1");
        // Its fall reported: the after filled in on the same block.
        let mut filled = compaction(&thread, 3, Progress::Done);
        filled.block = 2;
        filled.entry = Some(EntryBody::Compaction { before: 150_000, after: 20_000, state: Progress::Done, summary: String::new(), trigger: None });
        put(filled).await;
        assert_eq!(store.view(&thread).unwrap().opening, "def/w1", "the opening sent since stands");
        assert_eq!(store.view(&thread).unwrap().compacted_seq, 2, "no compaction mark moved on");
        assert!(compacted(&mut marks).is_empty(), "never told twice");
        drop(store);
        assert_eq!(opening_on_disk(&dir, &thread), "def/w1");

        // Running, then done, on one block: one compaction done.
        let (store, _out, mut marks) = self::store(&dir, &node);
        let put = |piece: EntryFrame| {
            let store = store.clone();
            let node = node.clone();
            async move {
                assert_eq!(store.take(&node, &piece), Taken::Next);
                store.write(&node, piece).await;
                store.flush().await;
            }
        };
        put(compaction(&thread, 4, Progress::Running)).await;
        assert_eq!(store.view(&thread).unwrap().opening, "def/w1");
        let mut done = compaction(&thread, 5, Progress::Done);
        done.block = 4;
        put(done).await;
        assert_eq!(store.view(&thread).unwrap().opening, "", "the next turn is opened again");
        assert_eq!(store.view(&thread).unwrap().compacted_seq, 5);
        assert_eq!(compacted(&mut marks), [(5, Some(12_000))]);
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A compaction and its after filled in on the same block, handed in
    /// together, are written in one `put`: the second sees the first in
    /// that same write, so the pair is one compaction, told once, and an
    /// opening sent after them stands.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_compaction_and_its_after_filled_in_written_together_are_one_compaction() {
        let dir = scratch("compaction-backfill-one-write");
        let mut ids = IdGen::new();
        let (node, thread): (NodeId, ThreadId) = (ids.id(1), ids.id(1));
        let outbox = Outbox::with_bound(16);
        let (line, _out_rx) = outbox.line();
        outbox.put(&node, 1, line);
        let (marks_tx, mut marks) = mpsc::unbounded_channel::<Msg>();
        let grouping = Grouping { every: Duration::from_millis(400), most: 1_000, backlog: 10_000 };
        let store = Transcripts::open(&dir.join("transcripts.db"), grouping, outbox, marks_tx).unwrap();
        let first = text(&thread, 1, 1, false, "working");
        assert_eq!(store.take(&node, &first), Taken::Next);
        store.write(&node, first).await;
        store.flush().await;
        store.set_durable(&thread, Meta::Opening { digest: "abc/w1".into(), at: 1 }).await;
        let mut said = compaction(&thread, 2, Progress::Done);
        said.entry = Some(EntryBody::Compaction { before: 150_000, after: 0, state: Progress::Done, summary: String::new(), trigger: None });
        let mut filled = compaction(&thread, 3, Progress::Done);
        filled.block = 2;
        filled.entry = Some(EntryBody::Compaction { before: 150_000, after: 20_000, state: Progress::Done, summary: String::new(), trigger: None });
        // One batch: the compaction, its after, then the opening sent after them.
        hand(&store, &node, vec![said, filled]).await;
        store.set(&thread, Meta::Opening { digest: "def/w1".into(), at: 3 });
        store.flush().await;
        assert_eq!(store.view(&thread).unwrap().opening, "def/w1", "the opening sent after them stands");
        assert_eq!(store.view(&thread).unwrap().compacted_seq, 2, "the first piece's mark alone");
        let mut told = Vec::new();
        while let Ok(msg) = marks.try_recv() {
            if let Msg::Compacted { seq, .. } = msg {
                told.push(seq);
            }
        }
        assert_eq!(told, [2], "told once");
        drop(store);
        assert_eq!(opening_on_disk(&dir, &thread), "def/w1");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A store whose writes are a long while apart, so what is handed in
    /// together is written together; its first piece already written. With
    /// it, what must outlive it: the node's line and the runner's channel.
    async fn slow_store(dir: &Path, node: &NodeId, thread: &ThreadId) -> (Transcripts, Box<dyn std::any::Any + Send>) {
        let outbox = Outbox::with_bound(16);
        let (line, out_rx) = outbox.line();
        outbox.put(node, 1, line);
        let (marks_tx, marks_rx) = mpsc::unbounded_channel::<Msg>();
        let grouping = Grouping { every: Duration::from_millis(400), most: 1_000, backlog: 10_000 };
        let store = Transcripts::open(&dir.join("transcripts.db"), grouping, outbox, marks_tx).unwrap();
        let first = text(thread, 1, 1, false, "working");
        assert_eq!(store.take(node, &first), Taken::Next);
        store.write(node, first).await;
        (store, Box::new((out_rx, marks_rx)))
    }

    /// Takes and hands pieces to the writer, without waiting for the write.
    async fn hand(store: &Transcripts, node: &NodeId, pieces: Vec<EntryFrame>) {
        for piece in pieces {
            assert_eq!(store.take(node, &piece), Taken::Next);
            store.write(node, piece).await;
        }
    }

    /// An opening the node is sent after a compaction, written in the same
    /// batch as it, is what the node has: kept, in memory and on disk.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_opening_after_a_compaction_in_the_same_write_is_kept() {
        let dir = scratch("compacted-then-opened");
        let mut ids = IdGen::new();
        let (node, thread): (NodeId, ThreadId) = (ids.id(1), ids.id(1));
        let (store, _kept) = slow_store(&dir, &node, &thread).await;
        store.set_durable(&thread, Meta::Opening { digest: "abc/w1".into(), at: 1 }).await;
        // One batch: the compaction, then the opening sent after it.
        hand(&store, &node, vec![compaction(&thread, 2, Progress::Done)]).await;
        store.set(&thread, Meta::Opening { digest: "def/w1".into(), at: 2 });
        store.flush().await;
        // Written apart, the compaction's write would have forgotten the
        // newer opening already set here.
        assert_eq!(store.view(&thread).unwrap().opening, "def/w1");
        drop(store);
        assert_eq!(opening_on_disk(&dir, &thread), "def/w1");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// B85: how a turn is held after a limit is kept across a restart, so
    /// its tries and its time go on from where they were; cleared, it is
    /// gone after one too.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_held_turns_retry_state_is_kept_across_a_restart() {
        let dir = scratch("kept-retry");
        let mut ids = IdGen::new();
        let (node, thread): (NodeId, ThreadId) = (ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        hand(&store, &node, vec![text(&thread, 1, 1, false, "working")]).await;
        let unread: pill_proto::QueuedMessage = serde_json::from_value(serde_json::json!({ "id": "m1", "text": "Count the files", "by": { "kind": "hub" }, "at": 1 })).unwrap();
        let kept = KeptRetry { turn: "trn_a".into(), seq: 5, attempts: 7, since: 1_000, streak: Some(30_000), until: 61_000, unread: Some(unread), requeues: 1 };
        store.set_durable(&thread, Meta::Retry(Some(Box::new(kept.clone())))).await;
        assert_eq!(store.view(&thread).unwrap().retry, Some(kept.clone()));
        drop(store);
        let (store, _out, _marks) = self::store(&dir, &node);
        assert_eq!(store.view(&thread).unwrap().retry, Some(kept), "kept across a restart");
        store.set_durable(&thread, Meta::Retry(None)).await;
        drop(store);
        let (store, _out, _marks) = self::store(&dir, &node);
        assert_eq!(store.view(&thread).unwrap().retry, None, "cleared for good");
        // One kept before it said what was unread reads as none unread.
        let old: KeptRetry = serde_json::from_str(r#"{"turn":"trn_a","seq":5,"attempts":2,"since":1,"until":2}"#).unwrap();
        assert_eq!((old.unread.is_none(), old.requeues, old.streak_since()), (true, 0, 1), "its streak from its first hold");
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// B69: how often in a row a thread's turns were run again after a
    /// passing provider fault is kept across a restart, so a restart never
    /// hands it a fresh budget; cleared, it is gone after one too.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_threads_transient_resumes_are_kept_across_a_restart() {
        let dir = scratch("kept-resumed");
        let mut ids = IdGen::new();
        let (node, thread): (NodeId, ThreadId) = (ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        hand(&store, &node, vec![text(&thread, 1, 1, false, "working")]).await;
        assert_eq!(store.view(&thread).unwrap().resumed, None);
        let kept = KeptResume { count: 2, seq: 7, ..Default::default() };
        store.set_durable(&thread, Meta::Resumed(Some(kept))).await;
        assert_eq!(store.view(&thread).unwrap().resumed, Some(kept));
        drop(store);
        let (store, _out, _marks) = self::store(&dir, &node);
        assert_eq!(store.view(&thread).unwrap().resumed, Some(kept), "kept across a restart");
        store.set_durable(&thread, Meta::Resumed(None)).await;
        drop(store);
        let (store, _out, _marks) = self::store(&dir, &node);
        assert_eq!(store.view(&thread).unwrap().resumed, None, "cleared for good");
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn told_on_disk(dir: &Path) -> Vec<(String, i64, i64)> {
        let conn = Connection::open(dir.join("transcripts.db")).unwrap();
        let mut stmt = conn.prepare("SELECT thread, ended_seq, told_seq FROM thread ORDER BY thread").unwrap();
        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap().map(Result::unwrap).collect()
    }

    /// #4166 P2-1: the last end the hub accounted for is kept on disk, so
    /// a hub restarted meanwhile never acts on it again; an earlier one
    /// told late never lowers it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_last_end_accounted_for_is_kept_across_a_restart() {
        let dir = scratch("kept-told");
        let mut ids = IdGen::new();
        let (node, thread): (NodeId, ThreadId) = (ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        let done = TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false };
        hand(&store, &node, vec![mark(&thread, 1, started()), text(&thread, 2, 1, false, "working"), mark(&thread, 3, done.clone())]).await;
        store.flush().await;
        assert_eq!((store.view(&thread).unwrap().ended_seq, store.view(&thread).unwrap().told_seq), (3, 0), "an end, not told yet");
        store.set_durable(&thread, Meta::Told(3)).await;
        assert_eq!(store.view(&thread).unwrap().told_seq, 3);
        store.set_durable(&thread, Meta::Told(1)).await;
        assert_eq!(store.view(&thread).unwrap().told_seq, 3, "never lowered");
        // Pieces written after it keep it, in memory and on disk.
        hand(&store, &node, vec![mark(&thread, 4, started()), mark(&thread, 5, done)]).await;
        store.flush().await;
        assert_eq!((store.view(&thread).unwrap().ended_seq, store.view(&thread).unwrap().told_seq), (5, 3));
        drop(store);
        assert_eq!(told_on_disk(&dir), vec![(thread.to_string(), 5, 3)]);
        let (store, _out, _marks) = self::store(&dir, &node);
        let view = store.view(&thread).unwrap();
        assert_eq!((view.ended_seq, view.told_seq), (5, 3), "kept across a restart: the end at 5 is still untold");
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn started() -> TurnMark {
        TurnMark::Started { harness: None, model: None, member: false, grant: None }
    }

    /// HC-R2: a member's stop, how the node said the last turn ended (a cut
    /// and a stop are both `Interrupted`), a turn to take up again once its
    /// node is back and the crash count are all kept across a restart; a
    /// count kept before HC-R2 reads with no crashes.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_threads_recovery_state_is_kept_across_a_restart() {
        let dir = scratch("kept-recovery");
        let mut ids = IdGen::new();
        let (node, thread): (NodeId, ThreadId) = (ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        let cut = TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: Some("Run interrupted by engine restart".into()), how: Some(TurnEnd::Cut), grant: None, prompt_persisted: false };
        hand(&store, &node, vec![mark(&thread, 1, started()), text(&thread, 2, 1, false, "working"), mark(&thread, 3, cut)]).await;
        store.flush().await;
        let view = store.view(&thread).unwrap();
        assert_eq!((view.ended_seq, view.outcome, view.ended_how), (3, Some(TurnOutcome::Interrupted), Some(TurnEnd::Cut)));
        assert_eq!((view.user_stopped_turn.clone(), view.pending_recovery.clone()), (None, None));
        let pending = PendingRecovery { turn: "turn-1".into(), seq: 1, at: 42, why: "its node could not be reached".into(), held: true, text: Some("Continue where you left off.".into()), ..Default::default() };
        let kept = KeptResume { count: 0, seq: 3, crash_count: 2, progress_seq: 2, last_crash_at: 41, total_crashes: 5 };
        store.set_durable(&thread, Meta::UserStopped(Some("turn-0".into()))).await;
        store.set_durable(&thread, Meta::PendingRecovery(Some(Box::new(pending.clone())))).await;
        store.set_durable(&thread, Meta::Resumed(Some(kept))).await;
        drop(store);
        let (store, _out, _marks) = self::store(&dir, &node);
        let view = store.view(&thread).unwrap();
        assert_eq!(view.ended_how, Some(TurnEnd::Cut), "a cut stays a cut, never read as a stop");
        assert_eq!(view.user_stopped_turn.as_deref(), Some("turn-0"));
        assert_eq!(view.pending_recovery.as_deref(), Some(&pending));
        assert_eq!(store.pending_recoveries(), vec![(thread.clone(), pending.clone())]);
        assert_eq!(view.resumed, Some(kept));
        let stop = TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: Some("Interrupted by user".into()), how: Some(TurnEnd::Stopped), grant: None, prompt_persisted: false };
        hand(&store, &node, vec![mark(&thread, 4, started()), mark(&thread, 5, stop)]).await;
        store.flush().await;
        store.set_durable(&thread, Meta::PendingRecovery(None)).await;
        drop(store);
        let (store, _out, _marks) = self::store(&dir, &node);
        let view = store.view(&thread).unwrap();
        assert_eq!((view.ended_seq, view.ended_how), (5, Some(TurnEnd::Stopped)));
        assert_eq!(view.pending_recovery, None, "cleared for good");
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
        let old: KeptResume = serde_json::from_str(r#"{"count":2,"seq":9}"#).unwrap();
        assert_eq!(old, KeptResume { count: 2, seq: 9, ..Default::default() });
    }

    /// HM-8b follow-up: a turn's end is read by its own end mark's piece,
    /// never an earlier turn's, and none while that piece is not on disk or
    /// is no end.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_turns_end_is_read_by_its_own_end_mark_only() {
        let dir = scratch("turn-end-at");
        let mut ids = IdGen::new();
        let (node, thread, other): (NodeId, ThreadId, ThreadId) = (ids.id(1), ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        let done = TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false };
        hand(&store, &node, vec![mark(&thread, 1, started()), text(&thread, 2, 1, false, "working"), mark(&thread, 3, done.clone()), mark(&thread, 4, started())]).await;
        store.flush().await;
        assert_eq!(store.turn_end_at(&thread, 3), Ok(Some(1_003)), "its own end mark");
        // The next turn's end is not on disk yet: none, never the one before.
        assert_eq!(store.turn_end_at(&thread, 5), Ok(None));
        // A piece that is no end mark, or another thread's: none.
        assert_eq!(store.turn_end_at(&thread, 1), Ok(None), "a start");
        assert_eq!(store.turn_end_at(&thread, 2), Ok(None), "words");
        assert_eq!(store.turn_end_at(&other, 3), Ok(None), "another thread");
        assert_eq!(store.turn_end_at(&thread, u64::MAX), Ok(None));
        hand(&store, &node, vec![mark(&thread, 5, done)]).await;
        store.flush().await;
        assert_eq!(store.turn_end_at(&thread, 5), Ok(Some(1_005)));
        assert_eq!(store.turn_end_at(&thread, 3), Ok(Some(1_003)));
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #4166 P2-1: the late end of a turn the hub cut (its node away,
    /// `settle`, stuck) is kept and told nobody, and accounted for in the
    /// same write: on disk and after a restart, never told by a reconcile.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_cut_turns_late_end_is_accounted_for_as_it_is_written() {
        let dir = scratch("cut-told");
        let mut ids = IdGen::new();
        let (node, thread): (NodeId, ThreadId) = (ids.id(1), ids.id(1));
        let (store, _out, mut marks) = store(&dir, &node);
        hand(&store, &node, vec![mark(&thread, 1, started()), text(&thread, 2, 1, false, "working")]).await;
        store.flush().await;
        assert!(matches!(marks.try_recv(), Ok(Msg::Mark { seq: 1, .. })));
        // The hub cut the turn while its node was away.
        store.set_durable(&thread, Meta::Cut(1)).await;
        store.set_durable(&thread, Meta::Outcome { outcome: TurnOutcome::Interrupted, error: Some("away".into()) }).await;
        // Its own end comes late.
        let late = TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false };
        hand(&store, &node, vec![mark(&thread, 3, late)]).await;
        store.flush().await;
        // Nobody is told of the late end as an end: the runner only hears
        // it came, to let go of a refusal of the cut turn (B50 R2).
        assert!(matches!(marks.try_recv(), Ok(Msg::CutEnded { seq: 3, .. })), "the runner hears the cut turn is over");
        assert!(marks.try_recv().is_err(), "nobody is told of the late end");
        let view = store.view(&thread).unwrap();
        assert_eq!((view.ended_seq, view.told_seq, view.cut_seq, view.outcome), (3, 3, 0, Some(TurnOutcome::Interrupted)));
        drop(store);
        assert_eq!(told_on_disk(&dir), vec![(thread.to_string(), 3, 3)]);
        let (store, _out, _marks) = self::store(&dir, &node);
        assert_eq!(store.view(&thread).unwrap().told_seq, 3, "kept across a restart");
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #4166 P2-1: a store from before `told_seq` gains it on open, with
    /// every end it shows counted as accounted for, so an upgrade never
    /// tells an end its hub had told (or had over) already. Opened again,
    /// nothing is added twice and what was accounted for since is kept.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_store_from_before_told_seq_counts_every_end_it_shows_as_told() {
        let dir = scratch("told-upgrade");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let (ended, open, fresh): (ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        let done = TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some("429 Too Many Requests".into()), how: None, grant: None, prompt_persisted: false };
        hand(&store, &node, vec![mark(&ended, 1, started()), mark(&ended, 2, done.clone()), mark(&ended, 3, started()), mark(&ended, 4, done)]).await;
        hand(&store, &node, vec![mark(&open, 1, started()), text(&open, 2, 1, true, "still going")]).await;
        hand(&store, &node, vec![text(&fresh, 1, 1, false, "nothing ran")]).await;
        store.flush().await;
        drop(store);
        // As an older hub left it: no `told_seq` at all.
        {
            let conn = Connection::open(dir.join("transcripts.db")).unwrap();
            conn.execute_batch("ALTER TABLE thread DROP COLUMN told_seq").unwrap();
            let has: i64 = conn.query_row("SELECT COUNT(*) FROM pragma_table_info('thread') WHERE name = 'told_seq'", [], |row| row.get(0)).unwrap();
            assert_eq!(has, 0);
        }
        let (store, _out, _marks) = self::store(&dir, &node);
        for (thread, ended_seq) in [(&ended, 4), (&open, 0), (&fresh, 0)] {
            let view = store.view(thread).unwrap();
            assert_eq!((view.ended_seq, view.told_seq), (ended_seq, ended_seq), "{thread}");
        }
        assert!(store.view(&open).unwrap().turn_open, "the rest of the row is as it was");
        // A later end, accounted for after the upgrade, survives the next open.
        let done = TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false };
        hand(&store, &node, vec![mark(&open, 3, done.clone())]).await;
        store.set_durable(&open, Meta::Told(3)).await;
        // And one never accounted for stays so: the backfill runs once, at
        // the upgrade, and never again.
        hand(&store, &node, vec![mark(&ended, 5, started()), mark(&ended, 6, done)]).await;
        store.flush().await;
        drop(store);
        let (store, _out, _marks) = self::store(&dir, &node);
        assert_eq!(store.view(&open).unwrap().told_seq, 3, "opened again: not counted from scratch");
        let view = store.view(&ended).unwrap();
        assert_eq!((view.ended_seq, view.told_seq), (6, 4), "an end never accounted for is not backfilled on a later open");
        drop(store);
        let mut expected = vec![(ended.to_string(), 6, 4), (open.to_string(), 3, 3), (fresh.to_string(), 0, 0)];
        expected.sort();
        assert_eq!(told_on_disk(&dir), expected);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A thread's last line keeps the time it was said: a piece that says
    /// no line (a turn's end, a thought, a line break ending the line's own
    /// block) moves `last_at` alone, more of the line or another moves both,
    /// and words taken back leave the line before them at its own time. The
    /// same on disk, after a restart.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_last_line_keeps_when_it_was_said() {
        let dir = scratch("last-line-at");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let thread: ThreadId = ids.id(1);
        let (store, _out, _marks) = store(&dir, &node);
        let thought = |seq: u64, block: u64| EntryFrame { entry: Some(EntryBody::Thinking { text: "hmm".into() }), ..text(&thread, seq, block, false, "") };
        // Each piece, the line after it and the piece that said that line.
        let steps = [
            (mark(&thread, 1, started()), "", None),
            (text(&thread, 2, 1, true, "Adding"), "Adding", Some(2)),
            (text(&thread, 3, 1, true, " them up"), "Adding them up", Some(3)),
            (text(&thread, 4, 1, false, "\n"), "Adding them up", Some(3)),
            (thought(5, 2), "Adding them up", Some(3)),
            (text(&thread, 6, 3, true, "PARTIAL"), "PARTIAL", Some(6)),
            (retract(&thread, 7, 3), "Adding them up", Some(3)),
            (text(&thread, 8, 4, false, "Adding them up"), "Adding them up", Some(8)),
            (mark(&thread, 9, ended()), "Adding them up", Some(8)),
        ];
        let check = |store: &Transcripts, seq: u64, line: &str, said: Option<i64>| {
            let view = store.view(&thread).unwrap();
            assert_eq!((view.last_line.as_str(), view.last_line_at, view.last_at), (line, said.map(|seq| 1_000 + seq), Some(1_000 + seq as i64)), "after piece {seq}");
        };
        for (piece, line, said) in steps {
            let seq = piece.seq;
            hand(&store, &node, vec![piece]).await;
            store.flush().await;
            check(&store, seq, line, said);
        }
        drop(store);
        let (store, _out, _marks) = self::store(&dir, &node);
        check(&store, 9, "Adding them up", Some(8));
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The hub's own compaction of an idle thread leaves `last_at` where its
    /// last turn left it: its start, its compaction and its end, as its node
    /// sends them, whether together or apart, across a restart, lost and
    /// told late, sent again, and in a fork. A compaction within a turn of
    /// the record's moves it, as do someone's words, the next turn, and one
    /// that is all a thread holds.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_idle_threads_compaction_never_moves_last_at() {
        let dir = scratch("idle-compaction-last-at");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let compaction = |thread: &ThreadId, seq: u64, state: Progress| EntryFrame {
            entry: Some(EntryBody::Compaction { before: 90_000, after: 12_000, state, summary: "Where the work stands".into(), trigger: None }),
            ..text(thread, seq, seq, false, "")
        };
        let turn = |thread: &ThreadId, from: u64| vec![mark(thread, from, started()), compaction(thread, from + 1, Progress::Done), mark(thread, from + 2, ended())];
        let last_at = |store: &Transcripts, thread: &ThreadId| store.view(thread).unwrap().last_at;
        let idle = |n: u32| Meta::Sent(format!("compact-{n}"));
        let (store, _out, _marks) = store(&dir, &node);
        let ran = |thread: &ThreadId| vec![mark(thread, 1, started()), text(thread, 2, 1, false, "Done."), compaction(thread, 3, Progress::Done), mark(thread, 4, ended())];
        let give = async |store: &Transcripts, pieces: Vec<EntryFrame>| {
            hand(store, &node, pieces).await;
            store.flush().await;
        };
        // Held already: refused as they come, and nothing where one is
        // written even so.
        let resend = async |store: &Transcripts, pieces: Vec<EntryFrame>| {
            for piece in pieces {
                assert!(matches!(store.take(&node, &piece), Taken::Repeat { .. }));
                store.write(&node, piece).await;
            }
            store.flush().await;
        };

        // Apart, each piece in a write of its own; within a turn, moved.
        let apart: ThreadId = ids.id(1);
        give(&store, ran(&apart)).await;
        assert_eq!(last_at(&store, &apart), Some(1_004), "the compaction within its turn counted");
        store.set(&apart, idle(1));
        for piece in turn(&apart, 5) {
            let seq = piece.seq;
            give(&store, vec![piece]).await;
            assert_eq!((last_at(&store, &apart), store.view(&apart).unwrap().last_seq), (Some(1_004), seq), "after piece {seq}");
        }
        assert_eq!(store.view(&apart).unwrap().compacted_seq, 6, "still counted as a compaction");
        // Sent again by its node, and its figures told late, after `sent`
        // is let go of.
        store.set(&apart, Meta::Sent(String::new()));
        resend(&store, turn(&apart, 5)).await;
        assert_eq!(last_at(&store, &apart), Some(1_004), "held already");
        give(&store, vec![compaction(&apart, 8, Progress::Done)]).await;
        assert_eq!(last_at(&store, &apart), Some(1_004), "outside any turn");
        // The next turn moves it, then a second idle compaction does not.
        let next: pill_proto::TurnId = ids.id(1);
        store.set(&apart, Meta::Sent(format!("{next}:message")));
        give(&store, vec![mark(&apart, 9, started()), mark(&apart, 10, ended())]).await;
        assert_eq!(last_at(&store, &apart), Some(1_010));
        store.set(&apart, idle(2));
        give(&store, turn(&apart, 11)).await;
        assert_eq!(last_at(&store, &apart), Some(1_010));
        // A turn its node begins by itself after it, before the hub let go.
        give(&store, vec![mark(&apart, 14, started())]).await;
        assert_eq!(last_at(&store, &apart), Some(1_014), "the start after it is another turn's");

        // Together, in one write.
        let together: ThreadId = ids.id(1);
        give(&store, ran(&together)).await;
        store.set(&together, idle(3));
        give(&store, turn(&together, 5)).await;
        assert_eq!(last_at(&store, &together), Some(1_004));

        // Someone's words that land in it move it; so does it all once a
        // turn of the record's waits behind it.
        let words: ThreadId = ids.id(1);
        give(&store, ran(&words)).await;
        store.set(&words, idle(4));
        give(&store, vec![mark(&words, 5, started()), message_from(&words, 6, MessageFrom::Member { member: ids.id(1) }, "Wait")]).await;
        assert_eq!(last_at(&store, &words), Some(1_006));
        let behind: pill_proto::TurnId = ids.id(1);
        store.set(&words, Meta::Sent(format!("{behind}:compact-4")));
        give(&store, vec![compaction(&words, 7, Progress::Done)]).await;
        assert_eq!(last_at(&store, &words), Some(1_007), "the turn's now");

        // A turn its node opened with a member's message in its place.
        let theirs: ThreadId = ids.id(1);
        give(&store, ran(&theirs)).await;
        store.set(&theirs, idle(8));
        give(&store, vec![mark(&theirs, 5, TurnMark::Started { harness: None, model: None, member: true, grant: None })]).await;
        assert_eq!(last_at(&store, &theirs), Some(1_005));
        give(&store, vec![text(&theirs, 6, 6, false, "Right away."), mark(&theirs, 7, ended())]).await;
        assert_eq!(last_at(&store, &theirs), Some(1_007), "every piece of it");
        // An older turn's start sent again is not the compaction's.
        let again: ThreadId = ids.id(1);
        give(&store, ran(&again)).await;
        store.set(&again, idle(9));
        resend(&store, vec![mark(&again, 1, started())]).await;
        give(&store, turn(&again, 5)).await;
        assert_eq!(last_at(&store, &again), Some(1_004));

        // Lost with its node: let go of, its end told late.
        let lost: ThreadId = ids.id(1);
        give(&store, ran(&lost)).await;
        store.set(&lost, idle(5));
        give(&store, vec![mark(&lost, 5, started())]).await;
        store.set(&lost, Meta::Cut(5));
        store.set(&lost, Meta::Sent(String::new()));
        store.set(&lost, Meta::Outcome { outcome: TurnOutcome::Interrupted, error: None });
        give(&store, vec![compaction(&lost, 6, Progress::Done), mark(&lost, 7, ended())]).await;
        assert_eq!(last_at(&store, &lost), Some(1_004));

        // All a thread holds: it has to have some time.
        let bare: ThreadId = ids.id(1);
        store.set(&bare, idle(6));
        give(&store, turn(&bare, 1)).await;
        assert_eq!(last_at(&store, &bare), Some(1_001));

        // Forked: as old as its source, by what its turns hold.
        let (fork, late): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        let copied = store.fork_copy(&together, &fork, &[], 1, None).await.unwrap();
        assert_eq!((copied.pieces, copied.last_at, last_at(&store, &fork)), (7, Some(1_004), Some(1_004)));
        // Cut within it, closed as stopped: the same.
        assert_eq!(store.fork_copy(&together, &late, &[], 1, Some(6)).await.unwrap().last_at, Some(1_004));
        let bare_fork: ThreadId = ids.id(1);
        assert_eq!(store.fork_copy(&bare, &bare_fork, &[], 1, None).await.unwrap().last_at, Some(1_001));

        // The hub restarted while one ran: known by what it was handed.
        let across: ThreadId = ids.id(1);
        give(&store, ran(&across)).await;
        store.set(&across, idle(7));
        give(&store, vec![mark(&across, 5, started())]).await;
        drop(store);
        let (store, _out, _marks) = self::store(&dir, &node);
        assert_eq!((last_at(&store, &together), last_at(&store, &fork), last_at(&store, &across)), (Some(1_004), Some(1_004), Some(1_004)), "as it was kept");
        give(&store, vec![compaction(&across, 6, Progress::Done), mark(&across, 7, ended())]).await;
        assert_eq!(last_at(&store, &across), Some(1_004));
        give(&store, vec![mark(&across, 8, started())]).await;
        assert_eq!(last_at(&store, &across), Some(1_008));
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A fork's turn is held back only where it did nothing but compact: one
    /// that also said or did something moves `last_at` from there on, and so
    /// does one with nothing in it at all.
    #[test]
    fn a_forks_turn_that_only_compacted_is_told_from_one_that_worked() {
        let compaction = || Body { entry: Some(EntryBody::Compaction { before: 9, after: 1, state: Progress::Done, summary: String::new(), trigger: None }), turn: None, retract: false };
        let words = || Body { entry: Some(EntryBody::Text { text: "On it.".into() }), turn: None, retract: false };
        let marked = |turn: TurnMark| Body { entry: None, turn: Some(turn), retract: false };
        let held = |bodies: Vec<Body>| {
            let mut idle = ForkIdle::default();
            bodies.iter().map(|body| idle.holds(body)).collect::<Vec<_>>()
        };
        assert_eq!(held(vec![marked(started()), compaction(), marked(ended())]), [true, true, true]);
        assert_eq!(held(vec![marked(started()), compaction(), words(), marked(ended())]), [true, true, false, false]);
        assert_eq!(held(vec![marked(started()), words(), compaction(), marked(ended())]), [true, false, false, false]);
        assert_eq!(held(vec![marked(started()), marked(ended())]), [true, false]);
        assert_eq!(held(vec![words(), marked(started()), compaction(), marked(ended()), words()]), [false, true, true, true, false]);
        assert_eq!(held(vec![marked(started()), words(), marked(ended()), compaction(), words()]), [true, false, false, true, false], "one told after its turn");
    }

    /// A store from before `last_line_at` gains it on open, each thread's
    /// read back from its pieces: when its line was said, never when its
    /// last piece came. One whose pieces do not say the line it shows, or
    /// that shows none, has none.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_store_from_before_last_line_at_reads_it_back_from_its_pieces() {
        let dir = scratch("last-line-at-upgrade");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let (said, unsaid, silent): (ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        hand(&store, &node, vec![mark(&said, 1, started()), text(&said, 2, 1, true, "Total: "), text(&said, 3, 1, true, "1241"), text(&said, 4, 1, false, "\n\n"), mark(&said, 5, ended())]).await;
        hand(&store, &node, vec![text(&unsaid, 1, 1, false, "what it says now")]).await;
        hand(&store, &node, vec![mark(&silent, 1, started())]).await;
        store.flush().await;
        let live = store.view(&said).unwrap().last_line_at;
        drop(store);
        // As an older hub left it: no `last_line_at`, and a line that one
        // thread's pieces no longer say.
        {
            let conn = Connection::open(dir.join("transcripts.db")).unwrap();
            conn.execute_batch("ALTER TABLE thread DROP COLUMN last_line_at").unwrap();
            conn.execute("UPDATE thread SET last_line = 'said otherwise' WHERE thread = ?1", [unsaid.as_str()]).unwrap();
        }
        let (store, _out, _marks) = self::store(&dir, &node);
        let view = store.view(&said).unwrap();
        assert_eq!((view.last_line.as_str(), view.last_line_at, view.last_at), ("Total: 1241", Some(1_003), Some(1_005)));
        assert_eq!(view.last_line_at, live, "as it was kept live");
        let view = store.view(&unsaid).unwrap();
        assert_eq!((view.last_line.as_str(), view.last_line_at), ("said otherwise", None), "of no known time");
        assert_eq!(store.view(&silent).unwrap().last_line_at, None);
        // Its next line has its own time.
        hand(&store, &node, vec![text(&unsaid, 2, 2, false, "and now")]).await;
        store.flush().await;
        assert_eq!(store.view(&unsaid).unwrap().last_line_at, Some(1_002));
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A thread whose pieces cannot be read (a body that is no text, or
    /// text that is no UTF-8) has no time for its last line, and neither
    /// keeps the store from opening nor the threads after it from theirs.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_store_from_before_last_line_at_opens_past_pieces_it_cannot_read() {
        let dir = scratch("last-line-at-unreadable");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let (no_text, no_utf8, whole): (ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        for thread in [&no_text, &no_utf8, &whole] {
            hand(&store, &node, vec![text(thread, 1, 1, true, "Total: "), text(thread, 2, 1, false, "1241")]).await;
        }
        store.flush().await;
        drop(store);
        {
            let conn = Connection::open(dir.join("transcripts.db")).unwrap();
            conn.execute_batch("ALTER TABLE thread DROP COLUMN last_line_at").unwrap();
            let id = |thread: &ThreadId| -> i64 { conn.query_row("SELECT id FROM thread WHERE thread = ?1", [thread.as_str()], |row| row.get(0)).unwrap() };
            assert!(id(&whole) > id(&no_text).max(id(&no_utf8)), "read after them");
            // The newest piece, read first; and an older one of its block,
            // read only as the block's text is joined.
            assert_eq!(conn.execute("UPDATE piece SET body = X'00' WHERE t = ?1 AND seq = 2", [id(&no_text)]).unwrap(), 1);
            let body: String = conn.query_row("SELECT body FROM piece WHERE t = ?1 AND seq = 1", [id(&no_utf8)], |row| row.get(0)).unwrap();
            let body: Vec<u8> = body.replace("Total", "T#tal").bytes().map(|byte| if byte == b'#' { 0xff } else { byte }).collect();
            assert!(std::str::from_utf8(&body).is_err());
            assert_eq!(conn.execute("UPDATE piece SET body = CAST(?1 AS TEXT) WHERE t = ?2 AND seq = 1", params![body, id(&no_utf8)]).unwrap(), 1);
            assert!(last_line_before(&conn, id(&no_text), 3).is_err());
            assert!(last_line_before(&conn, id(&no_utf8), 3).is_err());
        }
        let (store, _out, _marks) = self::store(&dir, &node);
        for (thread, at) in [(&no_text, None), (&no_utf8, None), (&whole, Some(1_002))] {
            let view = store.view(thread).unwrap();
            assert_eq!((view.last_line.as_str(), view.last_line_at), ("Total: 1241", at), "{thread}");
        }
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An opening the hub records late, sent before a compaction already
    /// written (the runner hearing the node took the turn only after the
    /// turn compacted), is forgotten: in memory, on disk and after a
    /// restart, where a late one is still refused.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_opening_recorded_after_a_compaction_but_sent_before_it_is_forgotten() {
        let dir = scratch("late-opening");
        let mut ids = IdGen::new();
        let (node, thread): (NodeId, ThreadId) = (ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        hand(&store, &node, vec![text(&thread, 1, 1, false, "working"), text(&thread, 2, 2, false, "more"), compaction(&thread, 3, Progress::Done)]).await;
        store.flush().await;
        assert_eq!(store.view(&thread).unwrap().compacted_seq, 3);
        store.set_durable(&thread, Meta::Opening { digest: "abc/w1".into(), at: 2 }).await;
        assert_eq!(store.view(&thread).unwrap().opening, "", "sent before the compaction: forgotten");
        drop(store);
        assert_eq!(opening_on_disk(&dir, &thread), "");
        let (store, _out, _marks) = self::store(&dir, &node);
        assert_eq!(store.view(&thread).unwrap().compacted_seq, 3, "kept across a restart");
        store.set_durable(&thread, Meta::Opening { digest: "abc/w1".into(), at: 2 }).await;
        assert_eq!(store.view(&thread).unwrap().opening, "");
        drop(store);
        assert_eq!(opening_on_disk(&dir, &thread), "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An opening sent once the compaction was held (from its piece on) is
    /// what the node has: kept, in memory, on disk and after a restart.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_opening_sent_after_a_compaction_is_kept_across_a_restart() {
        let dir = scratch("opened-after-compaction");
        let mut ids = IdGen::new();
        let (node, thread): (NodeId, ThreadId) = (ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        hand(&store, &node, vec![text(&thread, 1, 1, false, "working"), text(&thread, 2, 2, false, "more"), compaction(&thread, 3, Progress::Done)]).await;
        store.flush().await;
        store.set_durable(&thread, Meta::Opening { digest: "def/w1".into(), at: 3 }).await;
        let view = store.view(&thread).unwrap();
        assert_eq!((view.opening.as_str(), view.opening_at), ("def/w1", 3));
        drop(store);
        let (store, _out, _marks) = self::store(&dir, &node);
        let view = store.view(&thread).unwrap();
        assert_eq!((view.opening.as_str(), view.compacted_seq, view.opening_at), ("def/w1", 3, 3));
        // A piece more, no compaction: it stays.
        hand(&store, &node, vec![text(&thread, 4, 4, false, "and on")]).await;
        store.flush().await;
        assert_eq!(store.view(&thread).unwrap().opening, "def/w1");
        drop(store);
        assert_eq!(opening_on_disk(&dir, &thread), "def/w1");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The same, written in one batch: a compaction, then an opening sent
    /// before it. The opening is set in memory before the write, and the
    /// write forgets it, in memory and on disk.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_stale_opening_in_the_same_write_as_a_compaction_is_forgotten() {
        let dir = scratch("compacted-stale-opening");
        let mut ids = IdGen::new();
        let (node, thread): (NodeId, ThreadId) = (ids.id(1), ids.id(1));
        let (store, _kept) = slow_store(&dir, &node, &thread).await;
        store.flush().await;
        hand(&store, &node, vec![text(&thread, 2, 2, false, "more"), compaction(&thread, 3, Progress::Done)]).await;
        store.set(&thread, Meta::Opening { digest: "abc/w1".into(), at: 2 });
        assert_eq!(store.view(&thread).unwrap().opening, "abc/w1", "set at once, before the write");
        store.flush().await;
        let view = store.view(&thread).unwrap();
        assert_eq!((view.opening.as_str(), view.compacted_seq), ("", 3));
        drop(store);
        assert_eq!(opening_on_disk(&dir, &thread), "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_was_written_is_there_after_a_restart_and_a_burst_is_few_writes() {
        let dir = scratch("restart");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let threads: Vec<ThreadId> = (0..30).map(|_| ids.id(1)).collect();
        {
            let outbox = Outbox::default();
            let (marks_tx, _marks_rx) = mpsc::unbounded_channel();
            let grouping = Grouping { every: Duration::from_millis(40), most: 100_000, backlog: 100_000 };
            let store = Transcripts::open(&dir.join("transcripts.db"), grouping, outbox, marks_tx).unwrap();
            for seq in 1..=40u64 {
                for thread in &threads {
                    let piece = text(thread, seq, 1, true, "word ");
                    assert_eq!(store.take(&node, &piece), Taken::Next);
                    store.write(&node, piece).await;
                }
            }
            store.set(&threads[0], Meta::Created(true));
            store.set_durable(&threads[0], Meta::Opening { digest: "abc".into(), at: 40 }).await;
            store.flush().await;
            let tally = store.tally();
            assert_eq!(tally.written, 1_200);
            assert!(tally.writes < 60, "1,200 pieces went in {} writes", tally.writes);
        }
        // A new process: everything is read back, and the next number is the
        // one after the last written.
        let outbox = Outbox::default();
        let (marks_tx, _marks_rx) = mpsc::unbounded_channel();
        let store = Transcripts::open(&dir.join("transcripts.db"), quick(), outbox, marks_tx).unwrap();
        assert_eq!(store.tally().threads, 30);
        let view = store.view(&threads[0]).unwrap();
        assert!(view.created && view.opening == "abc" && view.last_seq == 40);
        let have = store.have(&node);
        assert_eq!(have.len(), 30);
        assert!(have.iter().all(|ack| ack.seq == 40));
        assert_eq!(store.take(&node, &text(&threads[3], 40, 1, true, "word ")), Taken::Repeat { have: 40 });
        assert_eq!(store.take(&node, &text(&threads[3], 41, 1, false, "word ")), Taken::Next);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A node's welcome names every thread it runs, one of which the hub
    /// holds no piece at 0: a node that acknowledged pieces of it before
    /// the hub was put back sends them again from the first. Another
    /// node's threads are never named.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_welcome_names_each_thread_the_node_runs_even_with_no_piece_held() {
        let dir = scratch("have-0");
        let mut ids = IdGen::new();
        let (node, other): (NodeId, NodeId) = (ids.id(1), ids.id(1));
        let (written, empty, elsewhere): (ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(1), ids.id(1));
        let outbox = Outbox::default();
        let (marks_tx, _marks_rx) = mpsc::unbounded_channel();
        let store = Transcripts::open(&dir.join("transcripts.db"), quick(), outbox, marks_tx).unwrap();
        for seq in 1..=3u64 {
            let piece = text(&written, seq, 1, true, "word ");
            assert_eq!(store.take(&node, &piece), Taken::Next);
            store.write(&node, piece).await;
        }
        store.set(&empty, Meta::Node(node.clone()));
        store.set(&elsewhere, Meta::Node(other.clone()));
        let (link, in_box): (NodeId, ThreadId) = (ids.id(1), ids.id(1));
        store.set(&in_box, Meta::Link(Some(link.clone())));
        store.flush().await;
        assert_eq!(store.view(&empty).unwrap().last_seq, 0);

        let mut want = vec![Ack { thread: written.clone(), seq: 3 }, Ack { thread: empty.clone(), seq: 0 }];
        want.sort_by(|a, b| a.thread.cmp(&b.thread));
        assert_eq!(store.have(&node), want);
        assert_eq!(store.have(&other), [Ack { thread: elsewhere.clone(), seq: 0 }]);
        assert!(store.have(&link).is_empty(), "a sandbox's thread that never ran is not named to its link");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn message(thread: &ThreadId, seq: u64, at: i64, member: &pill_proto::MemberId, words: &str) -> EntryFrame {
        EntryFrame {
            thread: thread.clone(),
            seq,
            at,
            block: seq,
            open: false,
            entry: Some(EntryBody::Message { from: MessageFrom::Member { member: member.clone() }, text: words.into(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None }),
            detail: None,
            turn: None,
            ask: None,
            retract: false,
        }
    }

    fn found(store: &Transcripts, words: &str) -> Vec<said::SaidHit> {
        store.search(&said::match_all(words).unwrap(), 50, 50).unwrap()
    }

    /// A message of files alone (a line's photo) is the thread's last line
    /// and is found in Memory by its files' names, each cleaned to one line;
    /// one with words is said by its words alone.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_message_of_files_alone_is_said_by_their_names() {
        let dir = scratch("said-files");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let thread: ThreadId = ids.id(1);
        let member: pill_proto::MemberId = ids.id(1);
        let (store, _out, _marks) = store(&dir, &node);
        let file = |id: &str, name: &str| MessageFile { id: id.parse().unwrap(), name: name.into(), mime: "image/jpeg".into() };
        let with_files = |seq: u64, words: &str, files: Vec<MessageFile>| {
            let mut piece = message(&thread, seq, 1_000 + seq as i64, &member, words);
            if let Some(EntryBody::Message { files: carried, .. }) = &mut piece.entry {
                *carried = files;
            }
            piece
        };
        let first = message(&thread, 1, 1_000, &member, "Where are we on the lamp");
        store.take(&node, &first);
        store.write(&node, first).await;
        store.flush().await;
        assert_eq!(store.view(&thread).unwrap().last_line, "Where are we on the lamp");
        let photo = with_files(2, "", vec![file("att_01ARZ3NDEKTSV4RRFFQ69G5FB1", "Lampshade 4821.jpeg"), file("att_01ARZ3NDEKTSV4RRFFQ69G5FB2", "shade\nclose-up\u{7}.jpeg"), file("att_01ARZ3NDEKTSV4RRFFQ69G5FB3", " \t ")]);
        store.take(&node, &photo);
        store.write(&node, photo).await;
        store.flush().await;
        assert_eq!(store.view(&thread).unwrap().last_line, "Lampshade 4821.jpeg, shade close-up .jpeg, Attachment");
        let hits = found(&store, "lampshade");
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!((hits[0].kind.as_str(), hits[0].seq), ("message", 2));
        // Words with a file: the words, never the names.
        let said = with_files(3, "The shade is done", vec![file("att_01ARZ3NDEKTSV4RRFFQ69G5FB4", "Teapot.jpeg")]);
        store.take(&node, &said);
        store.write(&node, said).await;
        store.flush().await;
        assert_eq!(store.view(&thread).unwrap().last_line, "The shade is done");
        assert!(found(&store, "teapot").is_empty());
        // Neither words nor files: nothing changes, nothing is indexed.
        let empty = message(&thread, 4, 1_004, &member, "  ");
        store.take(&node, &empty);
        store.write(&node, empty).await;
        store.flush().await;
        assert_eq!(store.view(&thread).unwrap().last_line, "The shade is done");

        // As the app's composer sends them (`render_with`): a picture's chip
        // in the words, or on the strip alone, then the list's line and the
        // block for the agent. The line and Memory read the words, the chip
        // by its name, or else the files' names: never the list or the block.
        use pill_proto::attach::{render_with, AttachedFile, Parts};
        const SHOT: &str = "att_01ARZ3NDEKTSV4RRFFQ69G5FB5";
        let kept = |inline: bool| AttachedFile { id: SHOT.parse().unwrap(), name: "shot.png".into(), mime: "image/png".into(), class: pill_proto::AttachmentClass::Image, size: 1, width: None, height: None, inline };
        let sent = |words: &str, inline: bool| render_with(words, &[], &Parts { attachments: &[kept(inline)], ..Parts::default() }, &[]);
        let chip = format!("[[pill:att:{SHOT}:shot.png]]");
        for (seq, text, line) in [
            // A chip alone.
            (5, sent(&chip, true), "shot.png"),
            // The strip alone: no words at all.
            (6, sent("", false), "shot.png"),
            // Words and a chip.
            (7, sent(&format!("Check {chip}"), true), "Check shot.png"),
        ] {
            assert!(text.contains("Attached:") && text.ends_with("\n```"), "as the composer sends it: {text}");
            let piece = with_files(seq, &text, vec![file(SHOT, "shot.png")]);
            store.take(&node, &piece);
            store.write(&node, piece).await;
            store.flush().await;
            assert_eq!(store.view(&thread).unwrap().last_line, line, "{text}");
        }
        let shots = found(&store, "shot");
        assert_eq!(shots.iter().filter(|h| (5..=7).contains(&h.seq)).count(), 3, "{shots:?}");
        assert!(found(&store, "check").iter().any(|h| h.seq == 7));
        for hit in &shots {
            for leak in ["Attached:", "```", "pill-attached", "pill-att://", "mime", SHOT] {
                assert!(!hit.text.contains(leak), "{leak} in Memory: {hit:?}");
            }
        }
        assert!(found(&store, "mime").is_empty() && found(&store, "pill attached").is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_is_said_is_found_from_any_thread_the_moment_it_is_written() {
        let dir = scratch("said-now");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let (a, b): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        let member: pill_proto::MemberId = ids.id(1);
        let (store, _out, _marks) = store(&dir, &node);
        let first = message(&a, 1, 5_000, &member, "We renamed the dog to Milo");
        store.take(&node, &first);
        store.write(&node, first).await;
        store.flush().await;
        let hits = found(&store, "milo");
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert_eq!((&hits[0].thread, hits[0].seq, hits[0].at, hits[0].kind.as_str()), (&a, 1, 5_000, "message"));
        assert_eq!(hits[0].speaker, format!("member:{member}"));
        assert!(hits[0].snippet.contains("[Milo]"), "{}", hits[0].snippet);

        // Streamed text: three pieces of one block, in two writes, are one
        // entry that reads as the whole block.
        for (seq, words) in [(2, "The vet visit "), (3, "is on Fri")] {
            let piece = text(&b, seq - 1, 7, true, words);
            store.take(&node, &piece);
            store.write(&node, piece).await;
        }
        store.flush().await;
        let piece = text(&b, 3, 7, false, "day at noon.");
        store.take(&node, &piece);
        store.write(&node, piece).await;
        store.flush().await;
        let hits = found(&store, "vet friday");
        assert_eq!(hits.len(), 1, "one block, one hit: {hits:?}");
        assert_eq!((hits[0].seq, hits[0].last_seq, hits[0].block, hits[0].kind.as_str(), hits[0].speaker.as_str()), (1, 3, 7, "text", "agent"));
        assert_eq!(hits[0].text, "The vet visit is on Friday at noon.");
        let rows: i64 = open_for_reading(&dir.join("transcripts.db")).unwrap().query_row("SELECT count(*) FROM said2", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 2, "a message and a block");
        // Words that span two pieces are one word.
        assert_eq!(found(&store, "friday").len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Slice 1B: a consult, a question between threads and a late answer
    /// are found by what they asked and what came back. Said again in
    /// place (its block), each time takes the place of the last: one entry,
    /// never the question twice.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_consult_and_a_question_between_threads_are_found_once_as_they_last_stood() {
        let dir = scratch("said-consult");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let (a, peer): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        let consult = |answer: Option<&str>| EntryBody::Consult {
            consult_id: "cst_1".into(),
            model: "gpt-6-luna".into(),
            harness: Some("codex".into()),
            effort: None,
            role: None,
            role_name: None,
            question: "Which lock does the reaper take first?".into(),
            read_only: false,
            blocking: true,
            started_at: Some(1_000),
            state: if answer.is_some() { pill_proto::transcript::ConsultState::Done } else { pill_proto::transcript::ConsultState::Running },
            answer: answer.map(str::to_owned),
            error: None,
            duration_ms: None,
            turn: 1,
        };
        let said = |seq: u64, entry: EntryBody, open: bool| EntryFrame { thread: a.clone(), seq, at: 1_000 + seq as i64, block: 9, open, entry: Some(entry), detail: None, turn: None, ask: None, retract: false };
        // Running, in one write; then running again and done, in the next.
        let first = said(1, consult(None), true);
        store.take(&node, &first);
        store.write(&node, first).await;
        store.flush().await;
        for (seq, entry, open) in [(2, consult(None), true), (3, consult(Some("The outer mutex, always.")), false)] {
            let piece = said(seq, entry, open);
            store.take(&node, &piece);
            store.write(&node, piece).await;
        }
        store.flush().await;
        let hits = found(&store, "reaper mutex");
        assert_eq!(hits.len(), 1, "one consult, one hit: {hits:?}");
        assert_eq!((hits[0].kind.as_str(), hits[0].speaker.as_str(), hits[0].block, hits[0].last_seq), ("consult", "model:gpt-6-luna", 9, 3));
        assert_eq!(hits[0].text, "Which lock does the reaper take first?\n\nThe outer mutex, always.", "as it last stood, never added to");
        // A question between threads, and a late answer.
        let ask = EntryBody::PeerAsk {
            ask_id: "pa_1".into(),
            direction: pill_proto::transcript::PeerDirection::Outgoing,
            peer_thread: peer.clone(),
            peer_label: "Peer".into(),
            peer_role: None,
            question: "Which branch holds the fix?".into(),
            blocking: true,
            asked_at: Some(5),
            wait_ms: None,
            woke: false,
            state: pill_proto::transcript::PeerAskState::Answered,
            answer: Some("release/2.4".into()),
            answered_at: Some(6),
        };
        let late = EntryBody::PeerAnswer { ask_id: "pa_2".into(), peer_thread: peer.clone(), peer_label: "Peer".into(), arrival: pill_proto::transcript::PeerArrival::Late, answer: "The flaky test is in sync.rs".into() };
        for (seq, block, entry) in [(4, 10, ask), (5, 11, late)] {
            let piece = EntryFrame { thread: a.clone(), seq, at: 2_000, block, open: false, entry: Some(entry), detail: None, turn: None, ask: None, retract: false };
            store.take(&node, &piece);
            store.write(&node, piece).await;
        }
        store.flush().await;
        let hits = found(&store, "branch fix");
        assert_eq!((hits.len(), hits[0].kind.as_str(), hits[0].speaker.as_str()), (1, "peer_ask", "agent"), "asked by this thread: its own words");
        assert!(hits[0].text.contains("release/2.4"), "{}", hits[0].text);
        let hits = found(&store, "flaky sync");
        assert_eq!((hits.len(), hits[0].kind.as_str()), (1, "peer_answer"));
        let rows: i64 = open_for_reading(&dir.join("transcripts.db")).unwrap().query_row("SELECT count(*) FROM said2", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 3, "a consult, a question and an answer");
        // The consults of a thread, each as it last stood: closed, done.
        let consults = store.consults_of(&a).unwrap();
        assert_eq!(consults.len(), 1);
        assert!(matches!(&consults[0], (false, EntryBody::Consult { state: pill_proto::transcript::ConsultState::Done, answer: Some(_), .. })), "{consults:?}");
        assert!(store.consults_of(&peer).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Slice 5 (#4323 P2-3): the questions between threads on a thread's
    /// transcript, each as its block last stood and whether it was open
    /// then: what a hub that restarted reads to settle what the one before
    /// it left open. Consults and late answers are not among them.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_questions_of_a_thread_are_read_as_they_last_stood() {
        use pill_proto::transcript::{PeerAskState, PeerDirection};
        let dir = scratch("said-peers");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let (a, peer, other): (ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        let ask = |id: &str, direction: PeerDirection, state: PeerAskState, answer: Option<&str>| EntryBody::PeerAsk {
            ask_id: id.into(),
            direction,
            peer_thread: peer.clone(),
            peer_label: "Peer".into(),
            peer_role: None,
            question: format!("Question {id}?"),
            blocking: true,
            asked_at: Some(5),
            wait_ms: Some(60_000),
            woke: false,
            state,
            answer: answer.map(str::to_owned),
            answered_at: answer.map(|_| 9),
        };
        let consult = EntryBody::Consult {
            consult_id: "cst_1".into(),
            model: "gpt-6-luna".into(),
            harness: None,
            effort: None,
            role: None,
            role_name: None,
            question: "q".into(),
            read_only: false,
            blocking: true,
            started_at: Some(1),
            state: pill_proto::transcript::ConsultState::Running,
            answer: None,
            error: None,
            duration_ms: None,
            turn: 1,
        };
        let late = EntryBody::PeerAnswer { ask_id: "pa_1".into(), peer_thread: peer.clone(), peer_label: "Peer".into(), arrival: pill_proto::transcript::PeerArrival::Late, answer: "late".into() };
        assert!(store.peers_of(&a).unwrap().is_empty(), "nothing said yet");
        // pa_1 waits, then is answered in place (its block); pa_2, asked of
        // this thread, still waits; a consult and a late answer beside them.
        for (seq, block, entry, open) in [
            (1, 20, ask("pa_1", PeerDirection::Outgoing, PeerAskState::Waiting, None), true),
            (2, 21, ask("pa_2", PeerDirection::Incoming, PeerAskState::Waiting, None), true),
            (3, 22, consult, true),
            (4, 20, ask("pa_1", PeerDirection::Outgoing, PeerAskState::Answered, Some("release/2.4")), false),
            (5, 23, late, false),
        ] {
            let piece = EntryFrame { thread: a.clone(), seq, at: 1_000 + seq as i64, block, open, entry: Some(entry), detail: None, turn: None, ask: None, retract: false };
            store.take(&node, &piece);
            store.write(&node, piece).await;
        }
        store.flush().await;
        let peers = store.peers_of(&a).unwrap();
        assert_eq!(peers.len(), 2, "one per question, never a consult or an answer: {peers:?}");
        assert!(matches!(&peers[0], (false, EntryBody::PeerAsk { ask_id, state: PeerAskState::Answered, answer: Some(_), .. }) if ask_id == "pa_1"), "as it last stood, closed: {peers:?}");
        assert!(matches!(&peers[1], (true, EntryBody::PeerAsk { ask_id, direction: PeerDirection::Incoming, state: PeerAskState::Waiting, .. }) if ask_id == "pa_2"), "still open: {peers:?}");
        assert_eq!(store.consults_of(&a).unwrap().len(), 1, "the consult is the consults' alone");
        assert!(store.peers_of(&other).unwrap().is_empty(), "another thread's are not its own");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_newest_mention_is_found_however_many_older_ones_there_are() {
        let dir = scratch("said-newest");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let (old, chat): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        let member: pill_proto::MemberId = ids.id(1);
        let (store, _out, _marks) = store(&dir, &node);
        // Thirty dense lines about the dog Rex: each better by BM25 than
        // the one short correction.
        for seq in 1..=30u64 {
            let piece = message(&old, seq, 1_000 + seq as i64, &member, "Rex the dog, our dog Rex: the dog Rex loves the dog park, dog dog dog");
            store.take(&node, &piece);
            store.write(&node, piece).await;
        }
        let new = message(&chat, 1, 900_000, &member, "Heads up: we renamed the dog to Milo");
        store.take(&node, &new);
        store.write(&node, new).await;
        store.flush().await;
        let hits = store.search(&said::match_all("dog").unwrap(), 5, 5).unwrap();
        assert_eq!(hits[0].thread, chat, "the newest comes first: {hits:?}");
        assert_eq!(hits[0].found_by, "recency");
        assert!(hits.iter().filter(|hit| hit.thread == old).count() >= 4, "{hits:?}");
        // Any of the words: `dogs` finds `dog` too.
        let any = store.search(&said::match_any(&["dogs".into(), "names".into()]).unwrap(), 3, 3).unwrap();
        assert_eq!(any[0].thread, chat, "{any:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_store_from_before_the_index_is_indexed_when_it_is_opened() {
        let dir = scratch("said-backfill");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let threads: Vec<ThreadId> = (0..3).map(|_| ids.id(1)).collect();
        // Written with no index at all, as an older hub would.
        seed(&dir.join("transcripts.db"), &node, &threads, 8, 77).unwrap();
        {
            let conn = Connection::open(dir.join("transcripts.db")).unwrap();
            conn.execute_batch("DELETE FROM said2; DELETE FROM piece_fts2; DELETE FROM said_upto2;").unwrap();
        }
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let outbox = Outbox::default();
            let (marks_tx, _marks) = mpsc::unbounded_channel();
            let store = Transcripts::open(&dir.join("transcripts.db"), quick(), outbox, marks_tx).unwrap();
            // Each thread: its message, and its streamed block as one hit.
            let said = found(&store, "where things stand");
            assert_eq!(said.len(), 3, "{said:?}");
            let blocks = found(&store, "answer goes");
            assert_eq!(blocks.len(), 3, "{blocks:?}");
            assert!(blocks.iter().all(|hit| hit.seq == 3 && hit.last_seq == 7), "{blocks:?}");
            // Opened again: nothing is indexed twice.
            drop(store);
            let (marks_tx, _marks) = mpsc::unbounded_channel();
            let store = Transcripts::open(&dir.join("transcripts.db"), quick(), Outbox::default(), marks_tx).unwrap();
            assert_eq!(found(&store, "answer goes").len(), 3);
            let text = &found(&store, "answer goes")[0].text;
            assert_eq!(text.matches("a few words").count(), 5, "{text}");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn words_are_looked_for_safely_and_by_their_stems() {
        assert_eq!(said::match_all("dogs' names?").unwrap(), "\"dog\"* \"name\"*");
        assert_eq!(said::match_all("a \"quoted\" OR NEAR").unwrap(), "\"a\"* \"quoted\"* \"or\"* \"near\"*");
        assert_eq!(said::match_any(&["class".into(), "rules".into()]).unwrap(), "\"class\"* OR \"rule\"*");
        assert!(said::match_all("?!").is_none());
        assert_eq!(said::stem("Rules"), "rule");
    }

    #[test]
    fn a_store_can_be_filled_for_measuring() {
        let dir = scratch("seed");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let threads: Vec<ThreadId> = (0..7).map(|_| ids.id(1)).collect();
        let written = seed(&dir.join("transcripts.db"), &node, &threads, 12, 5).unwrap();
        assert_eq!(written, 84);
        let conn = open_for_reading(&dir.join("transcripts.db")).unwrap();
        let list = read_pieces(&conn, &threads[6], 0, 100, false).unwrap();
        assert_eq!(list.len(), 12);
        assert!(matches!(list[1].turn, Some(TurnMark::Started { .. })));
        assert!(matches!(list[11].turn, Some(TurnMark::Ended { outcome: TurnOutcome::Completed, .. })));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What the store holds of one thread on disk, by its number there:
    /// its row, pieces, details, open asks, Memory entries and their words,
    /// how far Memory has read it, and the harness its turns start on.
    fn on_disk(dir: &Path, t: i64, thread: &ThreadId, said_ids: &[i64]) -> [i64; 8] {
        let conn = open_for_reading(&dir.join("transcripts.db")).unwrap();
        let count = |sql: &str| -> i64 { conn.query_row(sql, [t], |row| row.get(0)).unwrap() };
        let words: i64 = said_ids
            .iter()
            .map(|id| conn.query_row("SELECT count(*) FROM piece_fts2 WHERE rowid >= ?1 AND rowid <= ?2", [said::chunk_rowid(*id, 0), said::chunk_rowid(*id + 1, 0) - 1], |row| row.get::<_, i64>(0)).unwrap())
            .sum();
        [
            count("SELECT count(*) FROM thread WHERE id = ?1"),
            count("SELECT count(*) FROM piece WHERE t = ?1"),
            count("SELECT count(*) FROM detail WHERE t = ?1"),
            count("SELECT count(*) FROM ask WHERE t = ?1"),
            count("SELECT count(*) FROM said2 WHERE t = ?1"),
            words,
            count("SELECT count(*) FROM said_upto2 WHERE t = ?1"),
            conn.query_row("SELECT count(*) FROM runs_on WHERE thread = ?1", [thread.as_str()], |row| row.get(0)).unwrap(),
        ]
    }

    /// A thread's number in the store, and its Memory entries' ids.
    fn numbered(dir: &Path, thread: &ThreadId) -> (i64, Vec<i64>) {
        let conn = open_for_reading(&dir.join("transcripts.db")).unwrap();
        let t: i64 = conn.query_row("SELECT id FROM thread WHERE thread = ?1", [thread.as_str()], |row| row.get(0)).unwrap();
        let mut stmt = conn.prepare("SELECT id FROM said2 WHERE t = ?1").unwrap();
        let said = stmt.query_map([t], |row| row.get(0)).unwrap().map(Result::unwrap).collect();
        (t, said)
    }

    /// A turn of `thread` that said `words`: its start, a member's message,
    /// the agent's text, an action with what it was given, and an ask its
    /// harness still waits on.
    fn a_turn(thread: &ThreadId, member: &pill_proto::MemberId, ask: AskId, words: &str) -> Vec<EntryFrame> {
        vec![
            mark(thread, 1, started()),
            message(thread, 2, 2_000, member, &format!("{words}: what the member said")),
            text(thread, 3, 3, false, &format!("{words}: what the agent said")),
            EntryFrame {
                entry: Some(EntryBody::Action { label: "cargo test".into(), state: ActionState::Done, output: None, job: None, subagent: None, category: None, tool_id: None, visibility: None, integration: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new() }),
                detail: Some(ActionDetail { tool: "exec".into(), input: Some(serde_json::json!({ "kind": "exec", "command": "cargo test" })), ..ActionDetail::default() }),
                ..text(thread, 4, 4, false, "")
            },
            EntryFrame {
                entry: Some(EntryBody::Ask { ask }),
                ask: Some(AskDetail { state: AskState::Open, ..AskDetail::default() }),
                ..text(thread, 5, 5, false, "")
            },
        ]
    }

    /// A hidden hub worker the record removed: its transcript goes whole,
    /// on disk, in memory and from Memory's index, and nothing still on its
    /// way brings any of it back. Another thread's stays as it was. Doing
    /// it again, or for a thread the store never had, changes nothing, and
    /// a store opened again has none of it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_forgotten_thread_leaves_nothing_behind_and_another_stays_whole() {
        let dir = scratch("forget");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let (gone, kept): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        let member: pill_proto::MemberId = ids.id(1);
        let (gone_ask, kept_ask): (AskId, AskId) = (ids.id(1), ids.id(1));
        {
            let (store, _out, _marks) = store(&dir, &node);
            for (thread, ask) in [(&gone, &gone_ask), (&kept, &kept_ask)] {
                store.runs_on(thread, Some("a-harness".into()), Some("a-model".into()));
                hand(&store, &node, a_turn(thread, &member, ask.clone(), "quetzal")).await;
            }
            store.flush().await;
            assert_eq!(found(&store, "quetzal").len(), 4, "both threads' message and text");
            let (gone_t, gone_said) = numbered(&dir, &gone);
            let (kept_t, kept_said) = numbered(&dir, &kept);
            // Memory's entries: the message, the text, and Find's action
            // and inline ask, each one chunk of words.
            let whole = [1, 5, 2, 1, 4, 4, 1, 1];
            assert_eq!(on_disk(&dir, gone_t, &gone, &gone_said), whole);
            assert_eq!(on_disk(&dir, kept_t, &kept, &kept_said), whole);
            assert!(store.open_ask(&gone_ask).is_some());

            store.forget(&gone);
            // Gone at once for every reader here.
            assert!(store.view(&gone).is_none() && store.open_ask(&gone_ask).is_none());
            store.flush().await;
            assert_eq!(on_disk(&dir, gone_t, &gone, &gone_said), [0; 8], "nothing of it on disk");
            let hits = found(&store, "quetzal");
            assert_eq!(hits.len(), 2, "{hits:?}");
            assert!(hits.iter().all(|hit| hit.thread == kept), "Memory finds only the other: {hits:?}");

            // What still comes for it is kept nowhere: a node is told it
            // may drop it, a sandbox link's is foreign, and a listener hears
            // nothing and brings nothing back.
            assert_eq!(store.take(&node, &text(&gone, 6, 6, false, "quetzal late")), Taken::Gone);
            let link: NodeId = ids.id(1);
            assert_eq!(store.take_from(&link, &text(&gone, 6, 6, false, "quetzal late"), true), Taken::Foreign);
            let (last, mut heard) = store.listen(&gone, 4);
            assert_eq!(last, 0);
            assert!(matches!(heard.try_recv(), Err(mpsc::error::TryRecvError::Disconnected)), "the listener ends at once");
            assert!(store.view(&gone).is_none(), "listening keeps nothing of it");
            store.set(&gone, Meta::Nudged(3));
            store.runs_on(&gone, Some("a-harness".into()), None);
            store.flush().await;
            assert!(store.view(&gone).is_none());
            let conn = open_for_reading(&dir.join("transcripts.db")).unwrap();
            let rows: i64 = conn.query_row("SELECT count(*) FROM thread WHERE thread = ?1", [gone.as_str()], |row| row.get(0)).unwrap();
            let runs: i64 = conn.query_row("SELECT count(*) FROM runs_on WHERE thread = ?1", [gone.as_str()], |row| row.get(0)).unwrap();
            assert_eq!((rows, runs), (0, 0), "never made again");

            // Again, and for a thread never held: nothing changes, nothing fails.
            let never: ThreadId = ids.id(1);
            store.forget(&gone);
            store.forget(&never);
            assert_eq!(store.forget_removed([gone.clone(), never.clone()]), 0, "neither is held");
            store.flush().await;
            assert_eq!(on_disk(&dir, kept_t, &kept, &kept_said), whole, "the other is whole");
            assert_eq!(read_pieces(&conn, &kept, 0, 100, false).unwrap().len(), 5);
            assert!(store.open_ask(&kept_ask).is_some());
            assert_eq!(store.view(&kept).map(|view| view.last_seq), Some(5));
        }
        // Opened again: none of it, the other whole.
        let (store, _out, _marks) = store(&dir, &node);
        assert!(store.view(&gone).is_none() && store.open_ask(&gone_ask).is_none());
        assert_eq!(store.view(&kept).map(|view| view.last_seq), Some(5));
        assert!(found(&store, "quetzal").iter().all(|hit| hit.thread == kept));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Pieces handed in before a thread is forgotten and written in the
    /// same write as the forget, or after it, are not kept: nothing of the
    /// thread is on disk or found once the write is done. `forget_removed`
    /// drops only the threads the store holds, and forgets every one.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn pieces_on_their_way_when_a_thread_is_forgotten_are_not_kept() {
        let dir = scratch("forget-in-flight");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let (gone, kept, never): (ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(1), ids.id(1));
        let (store, _keep) = slow_store(&dir, &node, &gone).await;
        store.flush().await;
        // Taken and waiting for the next write, with the forget behind them.
        hand(&store, &node, vec![text(&gone, 2, 2, true, "ocelot spotted "), text(&gone, 3, 2, false, "by the river")]).await;
        hand(&store, &node, vec![text(&kept, 1, 1, false, "ocelot tracks seen")]).await;
        assert_eq!(store.forget_removed([gone.clone(), never.clone()]), 1, "only the one it holds");
        store.flush().await;
        let conn = open_for_reading(&dir.join("transcripts.db")).unwrap();
        let count = |sql: &str| -> i64 { conn.query_row(sql, [], |row| row.get(0)).unwrap() };
        assert_eq!(count("SELECT count(*) FROM thread"), 1, "only the other's row");
        assert_eq!(count("SELECT count(*) FROM piece"), 1);
        assert_eq!(count("SELECT count(*) FROM said2"), 1);
        assert_eq!(count("SELECT count(*) FROM piece_fts2"), 1);
        assert_eq!(count("SELECT count(*) FROM said_upto2"), 1);
        let hits = found(&store, "ocelot");
        assert_eq!(hits.iter().map(|hit| &hit.thread).collect::<Vec<_>>(), vec![&kept], "{hits:?}");
        assert!(store.view(&gone).is_none() && store.view(&never).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Pieces taken before their thread was dropped, and written after, are
    /// kept nowhere, yet acknowledged: a node keeps what it sent until the
    /// hub says so, and would send them again on every reconnect.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn pieces_taken_before_a_drop_are_acknowledged_and_not_kept() {
        let dir = scratch("forget-acks");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let gone: ThreadId = ids.id(1);
        let outbox = Outbox::with_bound(16);
        let (line, out_rx) = outbox.line();
        outbox.put(&node, 1, line.clone());
        let mut out = (line, out_rx);
        let (marks_tx, _marks) = mpsc::unbounded_channel::<Msg>();
        let grouping = Grouping { every: Duration::from_millis(400), most: 1_000, backlog: 10_000 };
        let store = Transcripts::open(&dir.join("transcripts.db"), grouping, outbox, marks_tx).unwrap();
        hand(&store, &node, vec![text(&gone, 1, 1, false, "working")]).await;
        store.flush().await;
        assert_eq!(acks(&mut out), vec![(gone.clone(), 1)]);
        // Taken and waiting for the next write when the thread is dropped.
        hand(&store, &node, vec![text(&gone, 2, 2, true, "jaguar spotted "), text(&gone, 3, 2, false, "near the ford")]).await;
        store.forget(&gone);
        store.flush().await;
        assert_eq!(acks(&mut out), vec![(gone.clone(), 3)], "acknowledged, so the node drops them");
        let conn = open_for_reading(&dir.join("transcripts.db")).unwrap();
        let count = |sql: &str| -> i64 { conn.query_row(sql, [], |row| row.get(0)).unwrap() };
        assert_eq!((count("SELECT count(*) FROM thread"), count("SELECT count(*) FROM piece"), count("SELECT count(*) FROM said2")), (0, 0, 0));
        assert!(found(&store, "jaguar").is_empty());
        assert!(store.view(&gone).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// As the hub starts, every removed thread is forgotten, the ones the
    /// store holds nothing of too: a node that sends one of their pieces
    /// again, long after the store dropped the thread, is told it may drop
    /// it, never that a piece is missing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_removed_thread_the_store_no_longer_holds_is_gone_not_a_gap() {
        let dir = scratch("forget-removed");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let (pruned, kept): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        hand(&store, &node, vec![text(&kept, 1, 1, false, "fine")]).await;
        store.flush().await;
        assert_eq!(store.forget_removed([pruned.clone()]), 0, "nothing of it held");
        assert_eq!(store.take(&node, &text(&pruned, 5, 5, false, "sent again")), Taken::Gone);
        assert_eq!(store.take(&node, &text(&pruned, 6, 6, false, "sent again")), Taken::Gone);
        store.set(&pruned, Meta::Gap(1));
        store.flush().await;
        assert!(store.view(&pruned).is_none(), "no stub of it");
        let conn = open_for_reading(&dir.join("transcripts.db")).unwrap();
        let rows: i64 = conn.query_row("SELECT count(*) FROM thread WHERE thread = ?1", [pruned.as_str()], |row| row.get(0)).unwrap();
        assert_eq!(rows, 0);
        assert_eq!(store.take(&node, &text(&kept, 2, 2, false, "still")), Taken::Next, "another thread is taken as ever");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A dropped thread stays dropped when the hub starts again, even on
    /// databases a watchdog put back to a copy from before it was dropped:
    /// it is kept beside the store, which a restore never touches. Its
    /// transcript is dropped again, a node's piece of it is acknowledged
    /// (never a gap), no welcome names it, and it is kept there once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_dropped_thread_stays_dropped_across_a_restart_and_a_restore() {
        let dir = scratch("forgotten-restore");
        // The folder the databases are put back in: the copy made before
        // the update, beside what the watchdog never touches.
        let back = scratch("forgotten-restore-back");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let (gone, kept): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        {
            let (store, _out, _marks) = store(&dir, &node);
            hand(&store, &node, vec![text(&gone, 1, 1, true, "One, "), text(&gone, 2, 1, true, "two, "), text(&gone, 3, 1, false, "three.")]).await;
            hand(&store, &node, vec![text(&kept, 1, 1, false, "fine")]).await;
            store.flush().await;
            // The copy a watchdog makes before an update, whole.
            let conn = open_for_reading(&dir.join("transcripts.db")).unwrap();
            conn.execute("VACUUM INTO ?1", [back.join("transcripts.db").to_string_lossy().into_owned()]).unwrap();
            drop(conn);
            store.forget(&gone);
            store.flush().await;
            assert_eq!(store.take(&node, &text(&gone, 4, 2, false, "more")), Taken::Gone);
        }
        let kept_as_dropped = std::fs::read_to_string(forgotten_path(&dir.join("transcripts.db"))).unwrap();
        assert_eq!(kept_as_dropped.lines().collect::<Vec<_>>(), [gone.as_str()]);

        // The update failed: the databases are put back to the copy, which
        // holds the thread whole; the dropped threads beside them stay.
        std::fs::copy(forgotten_path(&dir.join("transcripts.db")), forgotten_path(&back.join("transcripts.db"))).unwrap();
        {
            let held = open_for_reading(&back.join("transcripts.db")).unwrap();
            let rows: i64 = held.query_row("SELECT count(*) FROM thread WHERE thread = ?1", [gone.as_str()], |row| row.get(0)).unwrap();
            assert_eq!(rows, 1, "the copy holds it");
        }
        let (store, mut out, _marks) = store(&back, &node);
        assert!(store.view(&gone).is_none(), "not held again");
        assert_eq!(store.have(&node), [Ack { thread: kept.clone(), seq: 1 }], "never named to the node");
        assert_eq!(store.take(&node, &text(&gone, 4, 2, false, "more")), Taken::Gone, "acknowledged, never a gap");
        assert_eq!(store.take(&node, &text(&gone, 1, 1, true, "One, ")), Taken::Gone);
        store.flush().await;
        let _ = acks(&mut out);
        let conn = open_for_reading(&back.join("transcripts.db")).unwrap();
        let rows: i64 = conn.query_row("SELECT count(*) FROM thread WHERE thread = ?1", [gone.as_str()], |row| row.get(0)).unwrap();
        assert_eq!(rows, 0, "dropped from disk again");
        let pieces: i64 = conn.query_row("SELECT count(*) FROM piece", [], |row| row.get(0)).unwrap();
        assert_eq!(pieces, 1, "the other thread's piece stays");
        let kept_as_dropped = std::fs::read_to_string(forgotten_path(&back.join("transcripts.db"))).unwrap();
        assert_eq!(kept_as_dropped.lines().count(), 1, "kept once");
        assert_eq!(store.take(&node, &text(&kept, 2, 2, false, "still")), Taken::Next);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&back);
    }

    /// The dropped threads kept beside the store are cut back to the newest
    /// once they pass twice what is kept, and a line cut short is passed
    /// over.
    #[test]
    fn the_dropped_threads_kept_are_cut_back_to_the_newest() {
        let dir = scratch("forgotten-cut");
        std::fs::create_dir_all(&dir).unwrap();
        let path = forgotten_path(&dir.join("transcripts.db"));
        assert!(load_forgotten_keeping(&path, 3).is_empty(), "none kept: none dropped");
        let mut ids = IdGen::new();
        let threads: Vec<ThreadId> = (0..7).map(|_| ids.id(1)).collect();
        let mut body: String = threads.iter().map(|t| format!("{t}\n")).collect();
        body.push_str("thr_cut-sho");
        std::fs::write(&path, &body).unwrap();
        let loaded = load_forgotten_keeping(&path, 3);
        assert_eq!(loaded, threads[4..].iter().cloned().collect::<HashSet<_>>(), "the newest three");
        assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 3, "written again cut back");
        assert!(!path.with_extension("forgotten.tmp").exists(), "renamed into place, nothing left beside it");
        assert_eq!(load_forgotten_keeping(&path, 3), loaded, "read back the same");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A line holding a byte that is not UTF-8 is that line's loss alone:
    /// every whole line around it is still read as dropped.
    #[test]
    fn a_line_that_is_not_utf8_loses_only_itself() {
        let dir = scratch("forgotten-utf8");
        std::fs::create_dir_all(&dir).unwrap();
        let path = forgotten_path(&dir.join("transcripts.db"));
        let mut ids = IdGen::new();
        let (a, b): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        let mut body = format!("{a}\n").into_bytes();
        body.extend_from_slice(b"thr_\xff\xfe torn\n");
        body.extend_from_slice(format!("{b}\n").as_bytes());
        std::fs::write(&path, &body).unwrap();
        assert_eq!(load_forgotten_keeping(&path, 3), [a, b].into_iter().collect::<HashSet<_>>());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file whose last line a stop cut short is given its line end before
    /// more are added: the first added is its own line, read back whole.
    #[test]
    fn an_append_after_a_torn_tail_is_its_own_line() {
        let dir = scratch("forgotten-torn");
        std::fs::create_dir_all(&dir).unwrap();
        let path = forgotten_path(&dir.join("transcripts.db"));
        let mut ids = IdGen::new();
        let (a, b, c): (ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(1), ids.id(1));
        append_forgotten(&path, &[&a]).unwrap();
        // Cut short by a stop, mid-line.
        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        std::io::Write::write_all(&mut file, &b.as_str().as_bytes()[..10]).unwrap();
        drop(file);
        append_forgotten(&path, &[&c, &b]).unwrap();
        assert_eq!(load_forgotten_keeping(&path, 3), [a.clone(), b.clone(), c.clone()].into_iter().collect::<HashSet<_>>(), "none glued to the torn line");
        // A file that ends whole is added to as ever: no blank line.
        append_forgotten(&path, &[&a]).unwrap();
        let text = std::fs::read(&path).unwrap();
        assert!(!text.windows(2).any(|w| w == b"\n\n"), "no empty line where the file ended whole");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A piece of a thread the hub holds nothing of, out of order, is a gap
    /// of no node's: no welcome names the thread at 0 to it (as if the hub
    /// had lost what it acknowledged). The piece that begins a thread makes
    /// it the node's as ever. After a recent restore, any piece of such a
    /// thread makes it the node's, so the node is named it at 0 and sends
    /// again what it keeps; a restore long past does not.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_out_of_order_piece_of_a_thread_held_nothing_of_is_no_nodes_but_after_a_restore() {
        let dir = scratch("gap-unknown");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let (unknown, fresh, lost, old): (ThreadId, ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(1), ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        assert_eq!(store.take(&node, &text(&unknown, 5, 1, false, "five")), Taken::Gap { have: 0, times: 1 });
        assert_eq!(store.take(&node, &text(&unknown, 5, 1, false, "five")), Taken::Gap { have: 0, times: 2 }, "counted as ever");
        assert_eq!(store.view(&unknown).unwrap().node, None, "no node's");
        assert!(store.have(&node).is_empty(), "never named at 0");
        assert_eq!(store.last_restore(), None);

        assert_eq!(store.take(&node, &text(&fresh, 1, 1, false, "one")), Taken::Next, "the piece that begins it");
        assert_eq!(store.view(&fresh).unwrap().node, Some(node.clone()));

        // Put back by the watchdog a minute ago.
        let restore = pill_proto::wire::HubRestored { id: "r1".into(), at: crate::now_ms() - 60_000, copy_at: crate::now_ms() - 120_000 };
        store.restored(restore.clone());
        assert_eq!(store.last_restore(), Some(restore));
        assert_eq!(store.take(&node, &text(&lost, 7, 1, false, "seven")), Taken::Gap { have: 0, times: 1 });
        assert_eq!(store.view(&lost).unwrap().node, Some(node.clone()), "the node's, after a restore");
        assert!(store.have(&node).contains(&Ack { thread: lost.clone(), seq: 0 }), "named at 0: it sends again what it keeps");

        // A restore long past.
        store.restored(pill_proto::wire::HubRestored { id: "r0".into(), at: crate::now_ms() - RESTORE_RECLAIM_MS - 1, copy_at: 0 });
        assert_eq!(store.take(&node, &text(&old, 7, 1, false, "seven")), Taken::Gap { have: 0, times: 1 });
        assert_eq!(store.view(&old).unwrap().node, None, "no node's long after a restore");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The watchdog's restore, as it says it beside the databases: read
    /// whole, none without the file, and none from one that names no
    /// rollback.
    #[test]
    fn a_restore_is_read_as_the_watchdog_says_it() {
        let dir = scratch("restored-json");
        assert_eq!(read_restored(&dir), None);
        std::fs::create_dir_all(dir.join("upgrade")).unwrap();
        let said = serde_json::json!({ "rollback_id": "abc", "from": "0.1.0", "to": "0.2.0", "at": 2_000, "copy_at": 1_000 });
        std::fs::write(dir.join("upgrade/restored.json"), said.to_string()).unwrap();
        assert_eq!(read_restored(&dir), Some(pill_proto::wire::HubRestored { id: "abc".into(), at: 2_000, copy_at: 1_000 }));
        std::fs::write(dir.join("upgrade/restored.json"), serde_json::json!({ "rollback_id": " ", "at": 2_000 }).to_string()).unwrap();
        assert_eq!(read_restored(&dir), None, "no rollback named");
        std::fs::write(dir.join("upgrade/restored.json"), "{cut").unwrap();
        assert_eq!(read_restored(&dir), None, "unreadable");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A gap given up on stays given up on when the hub starts again: no
    /// piece past it asks for the connection to be dropped, nor for anyone
    /// to be told again. The missing piece still heals it, and a gap after
    /// that is counted afresh. A recorded gap the list has moved past since
    /// is not taken for an open one.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_recorded_gap_stays_given_up_on_across_a_restart() {
        let dir = scratch("gap-restart");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let (thread, stale): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        {
            let (store, _out, _marks) = store(&dir, &node);
            hand(&store, &node, vec![text(&thread, 1, 1, true, "One, "), text(&thread, 2, 1, true, "two, ")]).await;
            hand(&store, &node, vec![text(&stale, 1, 1, false, "fine")]).await;
            store.flush().await;
            let ahead = text(&thread, 4, 1, false, "four.");
            assert_eq!(store.take(&node, &ahead), Taken::Gap { have: 2, times: 1 });
            assert!(store.record_gap(&thread, 3), "recorded the first time");
            assert!(!store.record_gap(&thread, 3), "and only once");
            assert_eq!(store.take(&node, &ahead), Taken::Gap { have: 2, times: GAP_RECORDED }, "given up on");
            // A gap recorded at a piece the list is not waiting for.
            store.set(&stale, Meta::Gap(9));
            store.flush().await;
            assert_eq!(store.view(&thread).unwrap().gap_at, 3);
        }

        let (store, _out, _marks) = store(&dir, &node);
        assert_eq!(store.view(&thread).unwrap().gap_at, 3, "the mark was kept");
        assert_eq!(store.view(&stale).unwrap().gap_at, 9, "the stale mark was kept");
        let ahead = text(&thread, 4, 1, false, "four.");
        for _ in 0..3 {
            assert_eq!(store.take(&node, &ahead), Taken::Gap { have: 2, times: GAP_RECORDED }, "no retry after a restart");
        }
        assert!(!store.record_gap(&thread, 3), "nobody is told again");
        assert_eq!(store.take(&node, &text(&stale, 3, 2, false, "ahead")), Taken::Gap { have: 1, times: 1 }, "a stale mark is no open gap");

        // The missing piece comes after all: the mark goes, and a later gap
        // is retried as any new one.
        hand(&store, &node, vec![text(&thread, 3, 1, true, "three, "), ahead]).await;
        store.flush().await;
        let view = store.view(&thread).unwrap();
        assert_eq!((view.last_seq, view.gap_at), (4, 0));
        assert_eq!(store.take(&node, &text(&thread, 6, 2, false, "six")), Taken::Gap { have: 4, times: 1 });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One write drops at most `FORGETS_PER_WRITE` threads; what else waits
    /// goes in the next.
    #[test]
    fn a_write_drops_at_most_so_many_threads() {
        let mut ids = IdGen::new();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let (flushed, _) = oneshot::channel();
        tx.send(Write::Flush(flushed)).unwrap();
        for _ in 0..40 {
            tx.send(Write::Forget(ids.id(1))).unwrap();
        }
        let forgets = |batch: &[Write]| batch.iter().filter(|write| matches!(write, Write::Forget(_))).count();
        let first = rx.try_recv().unwrap();
        let batch = gather(first, &mut rx, 1_000);
        assert_eq!((batch.len(), forgets(&batch)), (FORGETS_PER_WRITE + 1, FORGETS_PER_WRITE));
        let first = rx.try_recv().unwrap();
        let batch = gather(first, &mut rx, 1_000);
        assert_eq!((batch.len(), forgets(&batch)), (40 - FORGETS_PER_WRITE, 40 - FORGETS_PER_WRITE));
        assert!(rx.try_recv().is_err());
        // `most` still bounds a write.
        for _ in 0..5 {
            tx.send(Write::Forget(ids.id(1))).unwrap();
        }
        let first = rx.try_recv().unwrap();
        assert_eq!(gather(first, &mut rx, 3).len(), 3);
    }

    /// More removed threads than one write drops are all dropped, over
    /// several writes, and another thread stays whole.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn more_threads_than_one_write_drops_all_go() {
        let dir = scratch("forget-many");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let kept: ThreadId = ids.id(1);
        let gone: Vec<ThreadId> = (0..40).map(|_| ids.id(1)).collect();
        let (store, _out, _marks) = store(&dir, &node);
        for thread in gone.iter().chain([&kept]) {
            hand(&store, &node, vec![text(thread, 1, 1, false, "capybara census")]).await;
        }
        store.flush().await;
        let conn = open_for_reading(&dir.join("transcripts.db")).unwrap();
        let count = |sql: &str| -> i64 { conn.query_row(sql, [], |row| row.get(0)).unwrap() };
        assert_eq!((count("SELECT count(*) FROM thread"), count("SELECT count(*) FROM said2")), (41, 41));
        assert!(gone.len() > FORGETS_PER_WRITE);
        assert_eq!(store.forget_removed(gone.clone()), 40);
        store.flush().await;
        assert_eq!((count("SELECT count(*) FROM thread"), count("SELECT count(*) FROM piece"), count("SELECT count(*) FROM said2")), (1, 1, 1));
        let hits = found(&store, "capybara");
        assert_eq!(hits.iter().map(|hit| &hit.thread).collect::<Vec<_>>(), vec![&kept]);
        assert!(gone.iter().all(|thread| store.view(thread).is_none()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A block's earlier pieces (the compaction backfill check, and a
    /// block's text joined for a thread's last line) are read through the
    /// thread's block index, never by walking the thread by its key: named
    /// in the query, and what SQLite plans on a store as the hub opens it,
    /// before any statistics.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_blocks_earlier_pieces_are_read_through_the_block_index() {
        let dir = scratch("block-before-plan");
        let mut ids = IdGen::new();
        let (node, thread): (NodeId, ThreadId) = (ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        hand(&store, &node, vec![compaction(&thread, 1, Progress::Done)]).await;
        store.flush().await;
        let conn = open_for_reading(&dir.join("transcripts.db")).unwrap();
        for sql in [BLOCK_BEFORE_SQL, BLOCK_TEXT_SQL] {
            let plan: Vec<String> = conn
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap()
                .query_map(params![1i64, 1i64, i64::MAX], |row| row.get::<_, String>(3))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            assert!(plan.iter().any(|step| step.contains("USING INDEX piece_thread_block (t=? AND block=? AND seq<?)")), "{sql}: {plan:?}");
            assert!(!plan.iter().any(|step| step.contains("PRIMARY KEY")), "never by the key: {sql}: {plan:?}");
            assert!(!plan.iter().any(|step| step.contains("TEMP B-TREE")), "already in order: {sql}: {plan:?}");
        }
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ─────────────────────────────────────────── the composer's history

    fn seqs(page: &MemberHistoryPage) -> Vec<u64> {
        page.messages.iter().map(|m| m.seq).collect()
    }

    /// The members' messages are read through their own partial index,
    /// never by walking the thread's pieces: named in the query, and what
    /// SQLite plans on a store as the hub opens it, before any statistics.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn member_history_reads_through_the_members_messages_index() {
        let dir = scratch("member-history-plan");
        let mut ids = IdGen::new();
        let (node, thread, member): (NodeId, ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        hand(&store, &node, vec![message(&thread, 1, 1_001, &member, "hello")]).await;
        store.flush().await;
        let conn = open_for_reading(&dir.join("transcripts.db")).unwrap();
        let has: i64 = conn.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'piece_member_msg'", [], |row| row.get(0)).unwrap();
        assert_eq!(has, 1, "made with the store");
        let plan: Vec<String> = conn
            .prepare(&format!("EXPLAIN QUERY PLAN {MEMBER_HISTORY_SQL}"))
            .unwrap()
            .query_map(params![1i64, i64::MAX, MEMBER_HISTORY_BATCH], |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(plan.iter().any(|step| step.contains("USING INDEX piece_member_msg")), "{plan:?}");
        assert!(!plan.iter().any(|step| step.contains("SCAN")), "never a scan: {plan:?}");
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A long thread whose newest hundreds of pieces are the agent's work:
    /// the member's own messages are read past them, paged back by
    /// `before`, oldest first. Never another member's, a contact's, another
    /// thread's, the hub's, or one with no words; and the thread's first
    /// message is told on the first page alone.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn member_history_pages_back_through_a_long_thread_and_keeps_to_the_members_own() {
        let dir = scratch("member-history-long");
        let mut ids = IdGen::new();
        let (node, thread, member, other_member, other_thread): (NodeId, ThreadId, pill_proto::MemberId, pill_proto::MemberId, ThreadId) = (ids.id(1), ids.id(1), ids.id(1), ids.id(1), ids.id(1));
        let contact: pill_proto::ContactId = ids.id(1);
        let (store, _out, _marks) = store(&dir, &node);
        let mut pieces = vec![
            message(&thread, 1, 1_001, &member, "first"),
            message(&thread, 2, 1_002, &member, "second"),
            message(&thread, 3, 1_003, &other_member, "someone else's"),
            message_from(&thread, 4, MessageFrom::Contact { contact }, "a contact's"),
            message_from(&thread, 5, MessageFrom::Thread { thread: other_thread }, "another thread's"),
            message_from(&thread, 6, MessageFrom::System { summary: Some("Ask was answered".into()) }, "the hub's"),
            message(&thread, 7, 1_007, &member, "  \n\t "),
            message(&thread, 8, 1_008, &member, "third"),
        ];
        for seq in 9..=608u64 {
            pieces.push(text(&thread, seq, seq, false, "the agent works"));
        }
        pieces.push(message(&thread, 609, 1_609, &member, "fourth"));
        for seq in 610..=1_210u64 {
            pieces.push(text(&thread, seq, seq, false, "and works on"));
        }
        hand(&store, &node, pieces).await;
        store.flush().await;

        let all = store.member_history(&thread, &member, &[], 1, None, 50).unwrap();
        assert_eq!(seqs(&all), vec![1, 2, 8, 609]);
        assert_eq!(all.messages.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["first", "second", "third", "fourth"]);
        assert_eq!((all.messages[3].at, all.has_more, all.next_before, all.first_message_seq), (1_609, false, None, Some(1)));

        let newest = store.member_history(&thread, &member, &[], 1, None, 2).unwrap();
        assert_eq!((seqs(&newest), newest.has_more, newest.next_before, newest.first_message_seq), (vec![8, 609], true, Some(8), Some(1)));
        let older = store.member_history(&thread, &member, &[], 1, newest.next_before, 2).unwrap();
        assert_eq!((seqs(&older), older.has_more, older.next_before, older.first_message_seq), (vec![1, 2], false, None, None), "the first message is told on the first page alone");
        let one = store.member_history(&thread, &member, &[], 1, Some(2), 1).unwrap();
        assert_eq!((seqs(&one), one.has_more), (vec![1], false));
        assert!(store.member_history(&thread, &member, &[], 1, Some(1), 50).unwrap().messages.is_empty());

        // Another member reads their own alone; a thread with no transcript, nothing.
        assert_eq!(seqs(&store.member_history(&thread, &other_member, &[], 1, None, 50).unwrap()), vec![3]);
        let none: ThreadId = ids.id(1);
        assert_eq!(store.member_history(&none, &member, &[], 1, None, 50).unwrap(), MemberHistoryPage::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// More of the member's messages than one batch of the index holds,
    /// some of them empty: every page is whole and in order.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn member_history_reads_on_past_a_batch_of_empty_messages() {
        let dir = scratch("member-history-batches");
        let mut ids = IdGen::new();
        let (node, thread, member): (NodeId, ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        let mut pieces = vec![message(&thread, 1, 1_001, &member, "kept")];
        for seq in 2..=(2 + 3 * MEMBER_HISTORY_BATCH as u64) {
            pieces.push(message(&thread, seq, 1_000 + seq as i64, &member, " "));
        }
        hand(&store, &node, pieces).await;
        store.flush().await;
        let page = store.member_history(&thread, &member, &[], 1, None, 5).unwrap();
        assert_eq!((seqs(&page), page.has_more, page.next_before), (vec![1], false, None));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Each of the member's messages comes back with the channel it came in
    /// on and whether `thread.send_attached` wrote it, as its entry keeps
    /// them: the app recalls a line's message whole, and reads a block only
    /// in one the hub marked its own. One kept before says neither.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn member_history_says_each_messages_channel_and_whether_it_was_sent_attached() {
        let dir = scratch("member-history-via-attached");
        let mut ids = IdGen::new();
        let (node, thread, member): (NodeId, ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        let with = |seq: u64, via: Option<&str>, attached: Option<bool>| {
            let mut frame = message(&thread, seq, 1_000 + seq as i64, &member, "words");
            if let Some(EntryBody::Message { via: v, attached: a, .. }) = frame.entry.as_mut() {
                *v = via.map(str::to_owned);
                *a = attached;
            }
            frame
        };
        hand(&store, &node, vec![with(1, None, None), with(2, Some("iMessage"), Some(false)), with(3, None, Some(true)), with(4, None, Some(false))]).await;
        store.flush().await;
        let page = store.member_history(&thread, &member, &[], 1, None, 10).unwrap();
        let got: Vec<(u64, Option<&str>, Option<bool>)> = page.messages.iter().map(|m| (m.seq, m.via.as_deref(), m.attached)).collect();
        assert_eq!(got, vec![(1, None, None), (2, Some("iMessage"), Some(false)), (3, None, Some(true)), (4, None, Some(false))]);
        // Said on the wire only when known: an older entry's reads as before.
        let json = serde_json::to_value(&page.messages[0]).unwrap();
        assert!(json.get("via").is_none() && json.get("attached").is_none(), "{json}");
        let json = serde_json::to_value(&page.messages[1]).unwrap();
        assert_eq!((json["via"].as_str(), json["attached"].as_bool()), (Some("iMessage"), Some(false)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What an agent said last is its newest turn's alone, with how that
    /// turn ended: none once a later one began and said nothing, however it
    /// ended, nor once a member wrote after it. A turn that never began here
    /// is told apart by the end mark before it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_last_reply_is_the_newest_turns_own() {
        let dir = scratch("last-reply-turns");
        let mut ids = IdGen::new();
        let (node, member): (NodeId, pill_proto::MemberId) = (ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        let start = || TurnMark::Started { harness: None, model: None, member: false, grant: None };
        let end = |outcome: TurnOutcome| TurnMark::Ended { outcome, error: None, how: None, grant: None, prompt_persisted: false };
        for later in [TurnOutcome::Failed, TurnOutcome::Interrupted, TurnOutcome::Completed] {
            let thread: ThreadId = ids.id(1);
            let last = |store: &Transcripts| store.last_reply(&thread, &[], 1, 2_000).unwrap();
            hand(&store, &node, vec![message(&thread, 1, 1_001, &member, "Test it"), mark(&thread, 2, start()), text(&thread, 3, 3, true, "All tests"), text(&thread, 4, 3, false, " green")]).await;
            store.flush().await;
            let reply = LastReply { text: "All tests green".into(), from: 1_003, at: 1_004, ended: None };
            assert_eq!(last(&store), Some(reply.clone()), "its turn runs still");
            hand(&store, &node, vec![mark(&thread, 5, end(TurnOutcome::Completed))]).await;
            store.flush().await;
            let done = LastReply { ended: Some(TurnOutcome::Completed), ..reply };
            assert_eq!(last(&store), Some(done.clone()));
            // Ended with no start: the reply is still the first turn's, and
            // says how that one ended.
            hand(&store, &node, vec![mark(&thread, 6, end(later))]).await;
            store.flush().await;
            assert_eq!(last(&store), Some(done), "{later:?}");
            hand(&store, &node, vec![mark(&thread, 7, start()), mark(&thread, 8, end(later))]).await;
            store.flush().await;
            assert_eq!(last(&store), None, "{later:?}: a later turn that said nothing");
            hand(&store, &node, vec![mark(&thread, 9, start()), text(&thread, 10, 10, false, "Red after all"), mark(&thread, 11, end(later))]).await;
            store.flush().await;
            assert_eq!(last(&store), Some(LastReply { text: "Red after all".into(), from: 1_010, at: 1_010, ended: Some(later) }));
            hand(&store, &node, vec![message(&thread, 12, 1_012, &member, "Fix it")]).await;
            store.flush().await;
            assert_eq!(last(&store), None, "the member's is the last word");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A version's cut inside a block of several pieces: only the pieces
    /// that version shows are its last reply, and it began with the first
    /// of those.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_last_reply_holds_no_piece_its_version_hides() {
        let dir = scratch("last-reply-version");
        let mut ids = IdGen::new();
        let (node, thread): (NodeId, ThreadId) = (ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        hand(&store, &node, vec![text(&thread, 1, 1, true, "hidden "), text(&thread, 2, 1, true, "shown "), text(&thread, 3, 1, false, "whole")]).await;
        store.flush().await;
        let version = |n: u32, parent: u32, edited: Option<u64>, from: u64, until: Option<u64>| pill_proto::ThreadVersion { n, parent, edited, from: Some(from), until, message: None, text: String::new(), by: None, at: 0 };
        // The second replaces the first from its first piece on.
        let versions = [version(1, 0, None, 1, Some(1)), version(2, 1, Some(1), 2, None)];
        let last = |n: u32| store.last_reply(&thread, &versions, n, 2_000).unwrap();
        assert_eq!(last(2), Some(LastReply { text: "shown whole".into(), from: 1_002, at: 1_003, ended: None }));
        assert_eq!(last(1), Some(LastReply { text: "hidden ".into(), from: 1_001, at: 1_001, ended: None }));
        assert_eq!(store.last_reply(&thread, &[], 1, 2_000).unwrap().map(|reply| reply.text), Some("hidden shown whole".into()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The kept files a transcript names, in a piece or an action's
    /// detail; then only what was written after a look, a thread made
    /// since included.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_kept_files_a_transcript_names_are_found_and_then_only_what_came_after() {
        let dir = scratch("attachments-named");
        let mut ids = IdGen::new();
        let (node, thread, later): (NodeId, ThreadId, ThreadId) = (ids.id(1), ids.id(1), ids.id(1));
        let (a, b, c, d): (pill_proto::AttachmentId, pill_proto::AttachmentId, pill_proto::AttachmentId, pill_proto::AttachmentId) = (ids.id(1), ids.id(1), ids.id(1), ids.id(1));
        let among = [a.clone(), b.clone(), c.clone(), d.clone()];
        let (store, _out, _marks) = store(&dir, &node);
        hand(&store, &node, vec![text(&thread, 1, 1, false, &format!("drawn: ![x](pill-att://{a})"))]).await;
        store.flush().await;
        // What an action returned names the second.
        let conn = Connection::open(dir.join("transcripts.db")).unwrap();
        conn.execute("INSERT OR REPLACE INTO detail (t, seq, body) VALUES ((SELECT id FROM thread WHERE thread = ?1), 1, ?2)", params![thread.as_str(), format!("{{\"output\":\"kept as {b}\"}}")]).unwrap();
        let (mut named, seen) = store.attachments_named(&among).unwrap();
        named.sort();
        let mut want = vec![a.clone(), b.clone()];
        want.sort();
        assert_eq!(named, want, "a piece's and a detail's");
        assert!(store.attachments_named_since(&among, &seen).unwrap().is_empty(), "nothing written since");
        // Written after: only that is read.
        hand(&store, &node, vec![text(&thread, 2, 2, false, &format!("and pill-att://{c}")), text(&later, 1, 1, false, &format!("{d} too"))]).await;
        store.flush().await;
        let mut since = store.attachments_named_since(&among, &seen).unwrap();
        since.sort();
        let mut want = vec![c.clone(), d.clone()];
        want.sort();
        assert_eq!(since, want, "what came after, a new thread's whole");
        assert!(store.attachments_named(&[]).unwrap().0.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A thread run again from an edited message: each version reads the
    /// member's messages it shows, the edited one in its own version only;
    /// and a thread the hub opened tells its own first message.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn member_history_keeps_to_the_version_read() {
        let dir = scratch("member-history-versions");
        let mut ids = IdGen::new();
        let (node, thread, member): (NodeId, ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        hand(
            &store,
            &node,
            vec![
                message_from(&thread, 1, MessageFrom::System { summary: None }, "Brief: what the hub opened it with"),
                message(&thread, 2, 1_002, &member, "kept in both"),
                text(&thread, 3, 3, false, "a reply"),
                message(&thread, 4, 1_004, &member, "as first written"),
                text(&thread, 5, 5, false, "the first version's reply"),
                message(&thread, 6, 1_006, &member, "as edited"),
                text(&thread, 7, 7, false, "the second version's reply"),
            ],
        )
        .await;
        store.flush().await;
        let v = |n: u32, parent: u32, edited: Option<u64>, from: u64, until: Option<u64>| pill_proto::ThreadVersion { n, parent, edited, from: Some(from), until, message: None, text: String::new(), by: None, at: 0 };
        let versions = vec![v(1, 0, None, 0, Some(5)), v(2, 1, Some(4), 6, None)];
        let second = store.member_history(&thread, &member, &versions, 2, None, 50).unwrap();
        assert_eq!((seqs(&second), second.first_message_seq), (vec![2, 6], Some(1)));
        let first = store.member_history(&thread, &member, &versions, 1, None, 50).unwrap();
        assert_eq!((seqs(&first), first.first_message_seq), (vec![2, 4], Some(1)));
        // A version that shows none of the thread's start tells no first message there.
        let start_hidden = vec![v(1, 0, None, 3, None)];
        let page = store.member_history(&thread, &member, &start_hidden, 1, None, 50).unwrap();
        assert_eq!((seqs(&page), page.first_message_seq), (vec![4, 6], Some(4)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn has_member_index(path: &Path) -> bool {
        let conn = Connection::open(path).unwrap();
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'piece_member_msg'", [], |row| row.get(0)).unwrap();
        n == 1
    }

    /// A store made before the members' messages had an index gains it the
    /// next time it opens, and the messages it already held are read
    /// through it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_store_from_before_the_index_gains_it_and_reads_its_old_messages_through_it() {
        let dir = scratch("member-index-upgrade");
        let path = dir.join("transcripts.db");
        let mut ids = IdGen::new();
        let (node, thread, member): (NodeId, ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1), ids.id(1));
        {
            let (store, _out, _marks) = store(&dir, &node);
            hand(&store, &node, vec![message(&thread, 1, 1_001, &member, "kept from before"), text(&thread, 2, 2, false, "a reply"), message(&thread, 3, 1_003, &member, "and this")]).await;
            store.flush().await;
        }
        // As a store from before it was added: no index.
        Connection::open(&path).unwrap().execute_batch("DROP INDEX piece_member_msg").unwrap();
        assert!(!has_member_index(&path));
        let (store, _out, _marks) = store(&dir, &node);
        assert!(has_member_index(&path), "made as the store opened");
        let page = store.member_history(&thread, &member, &[], 1, None, 50).unwrap();
        assert_eq!(page.messages.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["kept from before", "and this"]);
        assert_eq!(page.first_message_seq, Some(1));
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A piece whose body is no JSON never keeps the store from opening: the
    /// index it cannot build is left out, and the history read fails
    /// cleanly (the app then steps through what it holds).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_store_with_a_body_that_is_no_json_still_opens() {
        let dir = scratch("member-index-bad-body");
        let path = dir.join("transcripts.db");
        let mut ids = IdGen::new();
        let (node, thread, member): (NodeId, ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1), ids.id(1));
        {
            let (store, _out, _marks) = store(&dir, &node);
            hand(&store, &node, vec![message(&thread, 1, 1_001, &member, "fine")]).await;
            store.flush().await;
        }
        {
            let conn = Connection::open(&path).unwrap();
            // The members' index reads every body: it is not there when a
            // body that is no JSON is written past the hub. The index of
            // actions is guarded by `json_valid`: made all the same.
            conn.execute_batch("DROP INDEX piece_member_msg; DROP INDEX piece_action_at").unwrap();
            let t: i64 = conn.query_row("SELECT id FROM thread WHERE thread = ?1", params![thread.as_str()], |row| row.get(0)).unwrap();
            conn.execute("INSERT INTO piece (t, seq, at, block, open, body) VALUES (?1, 2, 1002, 2, 0, 'not json')", params![t]).unwrap();
        }
        let (store, _out, _marks) = store(&dir, &node);
        assert!(!has_member_index(&path), "it cannot be built over a body that is no JSON");
        let actions: String = Connection::open(&path).unwrap().query_row("SELECT sql FROM sqlite_master WHERE name = 'piece_action_at'", [], |row| row.get(0)).unwrap();
        assert!(actions.contains("json_valid"), "the index of actions is made over it, guarded: {actions}");
        let refused = store.member_history(&thread, &member, &[], 1, None, 50);
        assert!(refused.is_err(), "{refused:?}");
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The names of a store's tables or indexes, its own (none of SQLite's).
    fn schema_names(conn: &Connection, kind: &str) -> Vec<String> {
        let mut stmt = conn.prepare("SELECT name FROM sqlite_master WHERE type = ?1 AND name NOT LIKE 'sqlite_%' ORDER BY name").unwrap();
        stmt.query_map([kind], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
    }

    fn thread_columns(conn: &Connection) -> Vec<String> {
        let mut stmt = conn.prepare("SELECT name FROM pragma_table_info('thread') ORDER BY cid").unwrap();
        stmt.query_map([], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
    }

    /// [`SCHEMA`] alone makes `thread` with every column added since, each
    /// of the same type and default as an older store gains it: a new store
    /// is made with no `ALTER TABLE`.
    #[test]
    fn the_schema_makes_every_column_an_older_store_gains() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        let mut stmt = conn.prepare("SELECT type, \"notnull\", dflt_value FROM pragma_table_info('thread') WHERE name = ?1").unwrap();
        for (column, kind) in THREAD_COLUMNS_ADDED.into_iter().chain([("told_seq", "INTEGER NOT NULL DEFAULT 0")]) {
            let (ty, not_null, default): (String, i64, String) = stmt.query_row([column], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap_or_else(|err| panic!("{column}: {err}"));
            assert_eq!(format!("{ty} NOT NULL DEFAULT {default}"), kind, "{column}");
            assert_eq!(not_null, 1, "{column}");
        }
        // [`add_last_line_at`]'s, which may be of no time.
        let found: (String, i64, Option<String>) = stmt.query_row(["last_line_at"], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap();
        assert_eq!(found, ("INTEGER".into(), 0, None));
    }

    fn ended() -> TurnMark {
        TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false }
    }

    fn run_seqs(runs: &[TurnTextBlock]) -> Vec<(u64, Vec<u64>)> {
        runs.iter().map(|run| (run.block, run.pieces.iter().map(|piece| piece.seq).collect())).collect()
    }

    /// A turn's text is read from its own start mark to its end, even when
    /// the next turn began in the same write as it ended (so the thread's
    /// view already says the next one started): never a piece of the turn
    /// before, though its block's id is said again, nor of the next. Its
    /// runs are a block's text pieces numbered one after another; a block
    /// of 0 is one piece alone; anything between ends a run.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_turns_text_is_read_from_its_own_marks_in_runs() {
        let dir = scratch("turn-text-runs");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let (thread, unmarked): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        let action = |seq: u64, block: u64| EntryFrame {
            entry: Some(EntryBody::Action { label: "Ran".into(), state: ActionState::Done, output: None, job: None, subagent: None, category: None, tool_id: None, visibility: None, integration: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new() }),
            ..text(&thread, seq, block, false, "")
        };
        hand(
            &store,
            &node,
            vec![
                mark(&thread, 1, started()),
                text(&thread, 2, 7, false, "the turn before ![a](old.png)"),
                mark(&thread, 3, ended()),
                mark(&thread, 4, started()),
                text(&thread, 5, 7, true, "Here ![s](sh"),
                text(&thread, 6, 7, true, "ot.png) and"),
                action(7, 8),
                text(&thread, 8, 7, false, " more"),
                text(&thread, 9, 0, false, "one"),
                text(&thread, 10, 0, false, " two"),
                // The end of this turn and the start of the next, written
                // together.
                mark(&thread, 11, ended()),
                mark(&thread, 12, started()),
                text(&thread, 13, 7, false, "the next turn"),
            ],
        )
        .await;
        hand(&store, &node, vec![text(&unmarked, 1, 2, true, "no marks "), text(&unmarked, 2, 2, false, "at all"), mark(&unmarked, 3, ended())]).await;
        store.flush().await;
        assert_eq!(store.view(&thread).unwrap().started_seq, 12, "the view already says the next turn began");
        let runs = store.turn_text_blocks(&thread, 11).unwrap();
        assert_eq!(run_seqs(&runs), [(7, vec![5, 6]), (7, vec![8]), (0, vec![9]), (0, vec![10])]);
        assert_eq!(runs[0].text(), "Here ![s](shot.png) and");
        assert_eq!(run_seqs(&store.turn_text_blocks(&thread, 3).unwrap()), [(7, vec![2])]);
        assert_eq!(run_seqs(&store.turn_text_blocks(&unmarked, 3).unwrap()), [(2, vec![1, 2])], "no start mark: from the first piece");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `text` with each kept file it names (`pill-att://<id>`) named by its
    /// path again.
    fn unkept(text: &str, kept: &[(String, String)]) -> String {
        kept.iter().fold(text.to_owned(), |text, (path, att)| text.replace(&format!("pill-att://{att}"), path))
    }

    /// A reply's pictures said again piece by piece, each in place: a
    /// destination whole in one piece names its kept file, one cut across
    /// two keeps its path, and no text moves between pieces. So a reader
    /// holding the first pieces as they were and fetching the rest (`have =
    /// K`), or the sync tail's old pieces joined behind a page of new ones,
    /// joins the reply whole: never cut short, never said twice. Its
    /// Memory entry keeps its first and last piece and their times; a
    /// piece no longer as read changes nothing, though what was kept is
    /// still the thread's; an older keep never takes a path's newest's
    /// place.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_reply_said_again_piece_by_piece_joins_whole_from_any_mix_of_old_and_new() {
        let dir = scratch("rewrite-pieces");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let thread: ThreadId = ids.id(1);
        let (store, _out, _marks) = store(&dir, &node);
        let said = ["Shots: ![A](a.png) and ![B](sh", "ots/b.png) then ![C](c.p", "ng) and ![D](./d.png \"Dee\")\n", " end ![E](e.svg)"];
        let original: String = said.concat();
        let mut pieces = vec![mark(&thread, 1, started())];
        pieces.extend(said.iter().enumerate().map(|(n, words)| text(&thread, 2 + n as u64, 3, n + 1 < said.len(), words)));
        pieces.push(mark(&thread, 6, ended()));
        hand(&store, &node, pieces).await;
        store.flush().await;
        let runs = store.turn_text_blocks(&thread, 6).unwrap();
        assert_eq!(run_seqs(&runs), [(3, vec![2, 3, 4, 5])]);
        let run = &runs[0];
        let images = crate::reply_media::local_images(&run.text());
        let paths: Vec<&str> = images.iter().map(|image| image.path.as_str()).collect();
        assert_eq!(paths, ["a.png", "shots/b.png", "c.png", "d.png", "e.svg"]);
        let kept: Vec<(String, String)> = paths.iter().map(|path| (path.to_string(), ids.id::<pill_proto::AttachmentId>(1).to_string())).collect();
        let att = |path: &str| kept.iter().find(|(p, _)| p == path).map(|(_, att)| att.clone());
        // An SVG keeps its path; the rest name their kept files.
        let changes = crate::reply_media::piece_rewrites(run, &images, |path| (!path.ends_with(".svg")).then(|| format!("pill-att://{}", att(path).unwrap())));
        assert_eq!(changes.iter().map(|(seq, _, _)| *seq).collect::<Vec<_>>(), [2, 4], "only the pieces a whole destination lies in");
        let kept_atts: Vec<String> = kept.iter().map(|(_, att)| att.clone()).collect();
        let rewrite = TextBlockRewrite { thread: thread.clone(), block: 3, pieces: changes.clone(), kept: kept.clone(), kept_atts: kept_atts.clone(), at: 5_000 };
        assert!(store.rewrite_text_block(rewrite.clone()).await.unwrap());
        store.flush().await;
        let read = read_all(&store, &thread);
        let text_of = |frames: &[EntryFrame], seq: u64| match &frames.iter().find(|f| f.seq == seq).unwrap().entry {
            Some(EntryBody::Text { text }) => text.clone(),
            other => panic!("{other:?}"),
        };
        let old: Vec<String> = said.iter().map(|s| s.to_string()).collect();
        let new: Vec<String> = (2..=5).map(|seq| text_of(&read[..], seq)).collect();
        assert_eq!((1..=6).collect::<Vec<u64>>(), read.iter().map(|f| f.seq).collect::<Vec<_>>(), "every piece keeps its number");
        assert_eq!(
            new.concat(),
            format!("Shots: ![A](pill-att://{}) and ![B](shots/b.png) then ![C](c.png) and ![D](pill-att://{} \"Dee\")\n end ![E](e.svg)", att("a.png").unwrap(), att("d.png").unwrap())
        );
        for k in 0..=old.len() {
            // Held up to K, the rest fetched said again.
            let have: String = old[..k].iter().chain(&new[k..]).map(String::as_str).collect();
            // A page said again, the tail's old pieces behind it.
            let tail: String = new[..k].iter().chain(&old[k..]).map(String::as_str).collect();
            for joined in [have, tail] {
                assert_eq!(unkept(&joined, &kept).replace("](d.png", "](./d.png"), original, "k = {k}");
            }
        }
        // Memory's entry: the whole block, its first and last piece.
        let hit = found(&store, "Shots").into_iter().next().expect("found");
        assert_eq!((hit.seq, hit.last_seq, hit.first_at, hit.at), (2, 5, 1_002, 1_005));
        assert!(hit.text.contains("pill-att://"), "{}", hit.text);
        let kept_image = |path: &str| store.kept_image_for_thread(&thread, path).unwrap().map(|id| id.to_string());
        assert_eq!(kept_image("shots/b.png"), att("shots/b.png"), "cut across pieces: kept still");
        assert_eq!(store.kept_atts(&thread).unwrap(), 5);
        // Said again from what it said before: nothing changes, and an
        // attachment kept for it is the thread's still.
        let late: pill_proto::AttachmentId = ids.id(1);
        let stale = TextBlockRewrite { kept: vec![("a.png".into(), late.to_string())], kept_atts: vec![late.to_string()], at: 9_000, ..rewrite.clone() };
        assert!(!store.rewrite_text_block(stale).await.unwrap());
        let again = read_all(&store, &thread);
        assert_eq!((2..=5).map(|seq| text_of(&again[..], seq)).collect::<Vec<_>>(), new);
        assert_eq!(kept_image("a.png"), att("a.png"));
        assert_eq!(store.kept_atts(&thread).unwrap(), 6);
        // An older keep of a path never takes its newest's place.
        let older = TextBlockRewrite { pieces: Vec::new(), kept: vec![("a.png".into(), late.to_string())], kept_atts: Vec::new(), at: 1, ..rewrite };
        assert!(store.rewrite_text_block(older).await.unwrap());
        assert_eq!(kept_image("a.png"), att("a.png"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The smallest PNG there is: one transparent pixel.
    const PIXEL: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89,
    ];

    /// A forgotten thread's kept reply pictures go with it: its rows, and
    /// the files in the uploads folder, those of a thread dropped before
    /// the store knew where they are kept too, once it does. Another
    /// thread's stay.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_forgotten_thread_lets_its_kept_pictures_go() {
        let dir = scratch("forget-kept");
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let (early, late, other): (ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        let stores = crate::attachments::Stores::under(&dir.join("data"));
        std::fs::create_dir_all(&stores.uploads).unwrap();
        std::fs::create_dir_all(&stores.quarantine).unwrap();
        let mut kept = HashMap::new();
        for (n, thread) in [&early, &late, &other].into_iter().enumerate() {
            hand(&store, &node, vec![text(thread, 1, 1, false, "![s](s.png)")]).await;
            let mut bytes = PIXEL.to_vec();
            bytes.extend_from_slice(format!("take {n}").as_bytes());
            let meta = crate::attachments::keep_ask_bytes(&stores, &bytes, Some("s.png"), Some("image/png"), &crate::attachments::Sender::Work(None), None, 1_000, 1 << 20).unwrap();
            store.flush().await;
            let rewrite = TextBlockRewrite { thread: thread.clone(), block: 1, pieces: Vec::new(), kept: vec![("s.png".into(), meta.id.to_string())], kept_atts: vec![meta.id.to_string()], at: 1_000 };
            assert!(store.rewrite_text_block(rewrite).await.unwrap());
            kept.insert(thread.clone(), meta);
        }
        let rows = |thread: &ThreadId| -> (i64, i64) {
            let conn = Connection::open(dir.join("transcripts.db")).unwrap();
            let count = |table: &str| conn.query_row(&format!("SELECT count(*) FROM {table} WHERE thread = ?1"), [thread.as_str()], |row| row.get(0)).unwrap();
            (count("thread_kept_image"), count("thread_kept_att"))
        };
        let there = |thread: &ThreadId| {
            let meta = &kept[thread];
            crate::attachments::recall(&stores.uploads, &meta.id).is_some() && Path::new(&meta.path).exists()
        };
        let until_gone = |thread: &ThreadId| {
            for _ in 0..200 {
                if !there(thread) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("{thread}'s kept picture is still there");
        };
        assert!([&early, &late, &other].iter().all(|thread| rows(thread) == (1, 1) && there(thread)));
        // Dropped before where kept files are is known: let go once it is.
        store.forget(&early);
        store.flush().await;
        assert_eq!(rows(&early), (0, 0));
        assert!(there(&early), "held until the store knows where it is");
        store.set_uploads_dir(stores.uploads.clone());
        until_gone(&early);
        store.forget(&late);
        store.flush().await;
        assert_eq!(rows(&late), (0, 0));
        until_gone(&late);
        assert_eq!(rows(&other), (1, 1));
        assert!(there(&other), "another thread's kept picture stays");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A new store is made whole in one transaction, left closed: every
    /// table, every column of `thread`, Memory's index at its shape, and
    /// both partial indexes; opened again, nothing changes.
    #[test]
    fn a_new_store_is_made_whole_in_one_transaction() {
        let dir = scratch("schema-new");
        let path = dir.join("transcripts.db");
        let conn = open_for_writing(&path).unwrap();
        assert!(conn.is_autocommit(), "no transaction left open");
        let journal: String = conn.query_row("PRAGMA journal_mode", [], |row| row.get(0)).unwrap();
        let synchronous: i64 = conn.query_row("PRAGMA synchronous", [], |row| row.get(0)).unwrap();
        assert_eq!((journal.as_str(), synchronous), ("wal", 2), "WAL, FULL");
        let tables = schema_names(&conn, "table");
        for table in [
            "thread", "piece", "detail", "ask", "said2", "piece_fts2", "long_fts2", "long_due2", "said_upto2", "runs_on", "handoff_projections", "handoff_left_slots", "said_meta",
            "thread_retention", "thread_session_purge", "thread_retention_tool", "thread_retention_history", "retention_job", "retention_swept", "thread_kept_image",
            "thread_kept_att",
        ] {
            assert!(tables.iter().any(|name| name == table), "{table} in {tables:?}");
        }
        let indexes = schema_names(&conn, "index");
        for index in ["ask_thread", "piece_thread_block", "said2_at", "said2_thread", "long_due2_t", "piece_member_msg", "piece_action_at"] {
            assert!(indexes.iter().any(|name| name == index), "{index} in {indexes:?}");
        }
        let columns = thread_columns(&conn);
        for column in THREAD_COLUMNS_ADDED.iter().map(|(column, _)| *column).chain(["told_seq", "last_line_at"]) {
            assert!(columns.iter().any(|name| name == column), "{column} in {columns:?}");
        }
        let shape: i64 = conn.query_row("SELECT v FROM said_meta WHERE k = 'index'", [], |row| row.get(0)).unwrap();
        assert_eq!(shape, said::INDEX_VERSION);
        let actions: String = conn.query_row("SELECT sql FROM sqlite_master WHERE name = 'piece_action_at'", [], |row| row.get(0)).unwrap();
        assert!(actions.contains("json_valid"), "{actions}");
        assert!(load(&conn).is_ok(), "every column the store reads is there");
        drop(conn);
        let again = open_for_writing(&path).unwrap();
        assert!(again.is_autocommit());
        assert_eq!((schema_names(&again, "table"), schema_names(&again, "index"), thread_columns(&again)), (tables, indexes, columns));
        drop(again);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A statement that ends the transaction itself (as `SQLITE_IOERR` or
    /// `SQLITE_INTERRUPT` would, here a trigger's `RAISE(ROLLBACK)`) takes
    /// its savepoint with it: `best_effort` refuses, and says what the
    /// statement failed with, not only that the savepoint is gone. One that
    /// fails alone is undone alone, the transaction kept.
    #[test]
    fn a_lost_transaction_in_best_effort_keeps_its_cause() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE kept (x INTEGER); CREATE TABLE lost (x INTEGER);\
             CREATE TRIGGER lost_all BEFORE INSERT ON lost BEGIN SELECT RAISE(ROLLBACK, 'the whole transaction lost'); END;",
        )
        .unwrap();
        conn.execute_batch("BEGIN IMMEDIATE; INSERT INTO kept VALUES (1);").unwrap();
        let alone = best_effort(&conn, "INSERT INTO kept VALUES (2); CREATE INDEX nowhere ON missing (x)").unwrap();
        assert!(alone.is_err_and(|err| err.to_string().contains("missing")), "failed alone");
        assert!(!conn.is_autocommit(), "the transaction kept");
        let rows: i64 = conn.query_row("SELECT count(*) FROM kept", [], |row| row.get(0)).unwrap();
        assert_eq!(rows, 1, "what it did undone, what came before kept");
        let refused = best_effort(&conn, "INSERT INTO lost VALUES (1)");
        let err = refused.expect_err("the transaction is gone");
        assert!(err.contains("the whole transaction lost"), "the cause kept: {err}");
        assert!(err.contains("best_effort"), "and the savepoint's own: {err}");
        assert!(conn.is_autocommit(), "ended");
    }

    /// An older store: `thread` from before `told_seq` and eight more
    /// columns, and a piece whose body is no JSON.
    const OLDER_STORE: &str = "\
        CREATE TABLE thread (id INTEGER PRIMARY KEY, thread TEXT NOT NULL UNIQUE, node TEXT, created INTEGER NOT NULL DEFAULT 0,\
            last_seq INTEGER NOT NULL DEFAULT 0, last_line TEXT NOT NULL DEFAULT '', last_at INTEGER, turn_open INTEGER NOT NULL DEFAULT 0,\
            started_seq INTEGER NOT NULL DEFAULT 0, ended_seq INTEGER NOT NULL DEFAULT 0, outcome TEXT, error TEXT, live TEXT,\
            nudged_seq INTEGER NOT NULL DEFAULT 0, stuck_seq INTEGER NOT NULL DEFAULT 0, opening TEXT NOT NULL DEFAULT '',\
            gap_at INTEGER NOT NULL DEFAULT 0, sent TEXT NOT NULL DEFAULT '', cut_seq INTEGER NOT NULL DEFAULT 0,\
            compacted_seq INTEGER NOT NULL DEFAULT 0, retry TEXT NOT NULL DEFAULT '', resumed TEXT NOT NULL DEFAULT '');\
        CREATE TABLE piece (t INTEGER NOT NULL, seq INTEGER NOT NULL, at INTEGER NOT NULL,\
            block INTEGER NOT NULL, open INTEGER NOT NULL, body TEXT NOT NULL, PRIMARY KEY (t, seq)) WITHOUT ROWID;\
        INSERT INTO thread (thread, last_seq, ended_seq) VALUES ('thr_01JD0000000000000000000001', 9, 7), ('thr_01JD0000000000000000000002', 3, 0);\
        INSERT INTO piece (t, seq, at, block, open, body) VALUES (1, 1, 1001, 1, 0, 'not json');";

    /// A piece whose body is no JSON keeps the members' index from being
    /// made: only that is undone (its savepoint), and the rest of the store
    /// is made and brought up to date, in the same transaction.
    #[test]
    fn a_body_that_is_no_json_undoes_the_members_index_alone() {
        let dir = scratch("schema-no-json");
        let path = dir.join("transcripts.db");
        Connection::open(&path).unwrap().execute_batch(OLDER_STORE).unwrap();
        let conn = open_for_writing(&path).unwrap();
        assert!(conn.is_autocommit(), "committed");
        let indexes = schema_names(&conn, "index");
        assert!(!indexes.iter().any(|name| name == "piece_member_msg"), "it cannot be built over a body that is no JSON: {indexes:?}");
        assert!(indexes.iter().any(|name| name == "piece_action_at"), "the index of actions, guarded, is made over it: {indexes:?}");
        let tables = schema_names(&conn, "table");
        for table in ["said_meta", "said2", "piece_fts2", "detail", "thread_retention", "retention_swept"] {
            assert!(tables.iter().any(|name| name == table), "{table} in {tables:?}");
        }
        let columns = thread_columns(&conn);
        for column in THREAD_COLUMNS_ADDED.iter().map(|(column, _)| *column).chain(["told_seq", "last_line_at"]) {
            assert!(columns.iter().any(|name| name == column), "{column} in {columns:?}");
        }
        let body: String = conn.query_row("SELECT body FROM piece WHERE t = 1 AND seq = 1", [], |row| row.get(0)).unwrap();
        assert_eq!(body, "not json", "the piece is never touched");
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An older store gains `told_seq` (at each thread's last end) and the
    /// columns added since all at once, or not at all: a store that cannot
    /// take the last of it is left as it was, every table and column, and
    /// opens whole once it can.
    #[test]
    fn an_older_store_is_brought_up_in_one_transaction_or_not_at_all() {
        let dir = scratch("schema-older");
        let path = dir.join("transcripts.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(OLDER_STORE).unwrap();
            // Holds `thread` from being written: `told_seq` is added, near
            // the last of it, and cannot be set.
            conn.execute_batch("CREATE TRIGGER held BEFORE UPDATE ON thread BEGIN SELECT RAISE(ABORT, 'held'); END;").unwrap();
        }
        let before = {
            let conn = Connection::open(&path).unwrap();
            (schema_names(&conn, "table"), schema_names(&conn, "index"), thread_columns(&conn))
        };
        let refused = open_for_writing(&path).map(|_| ());
        assert!(refused.as_ref().is_err_and(|err| err.contains("held")), "{refused:?}");
        let conn = Connection::open(&path).unwrap();
        assert_eq!((schema_names(&conn, "table"), schema_names(&conn, "index"), thread_columns(&conn)), before, "nothing of it kept");
        assert_eq!(before.0, ["piece", "thread"]);
        conn.execute_batch("DROP TRIGGER held").unwrap();
        drop(conn);
        let conn = open_for_writing(&path).unwrap();
        assert!(conn.is_autocommit());
        let columns = thread_columns(&conn);
        for column in THREAD_COLUMNS_ADDED.iter().map(|(column, _)| *column).chain(["told_seq", "last_line_at"]) {
            assert!(columns.iter().any(|name| name == column), "{column} in {columns:?}");
        }
        let told: Vec<(i64, i64)> = conn
            .prepare("SELECT ended_seq, told_seq FROM thread ORDER BY id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(told, vec![(7, 7), (0, 0)], "every end it shows counted as told");
        // The same columns as a new store, both ways: a column [`SCHEMA`]
        // gains is one [`THREAD_COLUMNS_ADDED`] gains too.
        let fresh = dir.join("fresh.db");
        let mut new_columns = thread_columns(&open_for_writing(&fresh).unwrap());
        let mut brought_up = columns;
        new_columns.sort();
        brought_up.sort();
        assert_eq!(brought_up, new_columns, "an older store brought up has the columns of a new one");
        let shape: i64 = conn.query_row("SELECT v FROM said_meta WHERE k = 'index'", [], |row| row.get(0)).unwrap();
        assert_eq!(shape, said::INDEX_VERSION);
        assert!(load(&conn).is_ok(), "read whole");
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The ranges a version shows are the ones `ThreadVersion::shows` says
    /// yes to, in order: every piece of each range shown, none between.
    #[test]
    fn a_versions_visible_ranges_are_what_it_shows() {
        let v = |n: u32, parent: u32, edited: Option<u64>, from: Option<u64>, until: Option<u64>| pill_proto::ThreadVersion { n, parent, edited, from, until, message: None, text: String::new(), by: None, at: 0 };
        assert_eq!(visible_ranges(&[], 1), vec![(0, u64::MAX)]);
        let versions = vec![v(1, 0, None, Some(0), Some(9)), v(2, 1, Some(4), Some(10), Some(19)), v(3, 2, Some(12), Some(20), None), v(4, 1, Some(1), None, None)];
        assert_eq!(visible_ranges(&versions, 1), vec![(0, 9)]);
        assert_eq!(visible_ranges(&versions, 2), vec![(0, 3), (10, 19)]);
        assert_eq!(visible_ranges(&versions, 3), vec![(0, 3), (10, 11), (20, u64::MAX - 1)]);
        assert_eq!(visible_ranges(&versions, 4), vec![(0, 0)], "its turn not started: its parent's part below the edit alone");
        assert!(visible_ranges(&versions, 9).is_empty(), "no such version");
        for n in 1..=4 {
            let ranges = visible_ranges(&versions, n);
            for seq in 0..40u64 {
                let inside = ranges.iter().any(|(a, b)| (*a..=*b).contains(&seq));
                assert_eq!(inside, pill_proto::ThreadVersion::shows(&versions, n, seq), "version {n}, piece {seq}");
            }
        }
    }

    /// The first message of a version whose start was edited is its own
    /// edited one, read without the part it hides; a version whose turn has
    /// not started, below its edit, has none.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_first_message_of_a_version_skips_what_it_hides() {
        let dir = scratch("member-history-first-edited");
        let mut ids = IdGen::new();
        let (node, thread, member): (NodeId, ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1), ids.id(1));
        let (store, _out, _marks) = store(&dir, &node);
        hand(&store, &node, vec![message(&thread, 1, 1_001, &member, "as first written"), text(&thread, 2, 2, false, "a reply"), message(&thread, 3, 1_003, &member, "as edited"), text(&thread, 4, 4, false, "the new reply")]).await;
        store.flush().await;
        let v = |n: u32, parent: u32, edited: Option<u64>, from: Option<u64>, until: Option<u64>| pill_proto::ThreadVersion { n, parent, edited, from, until, message: None, text: String::new(), by: None, at: 0 };
        let versions = vec![v(1, 0, None, Some(0), Some(2)), v(2, 1, Some(1), Some(3), None)];
        let second = store.member_history(&thread, &member, &versions, 2, None, 50).unwrap();
        assert_eq!((seqs(&second), second.first_message_seq), (vec![3], Some(3)));
        let first = store.member_history(&thread, &member, &versions, 1, None, 50).unwrap();
        assert_eq!((seqs(&first), first.first_message_seq), (vec![1], Some(1)));
        let waiting = vec![v(1, 0, None, Some(0), Some(2)), v(2, 1, Some(1), None, None)];
        let page = store.member_history(&thread, &member, &waiting, 2, None, 50).unwrap();
        assert_eq!((seqs(&page), page.first_message_seq), (vec![], None));
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// `thread.find`'s engine: exact substrings anywhere in a long entry,
    /// one thread read through its own token, versions, markers kept
    /// across compactions, an index of an older shape read again.
    mod find {
        use super::*;
        use pill_proto::ThreadVersion;
        use said::{FindQuery, FindScope};

        fn query(needle: &str, threads: &[&ThreadId]) -> FindQuery {
            FindQuery { needle: needle.into(), scopes: threads.iter().map(|t| FindScope { thread: Some((*t).clone()), ..FindScope::default() }).collect(), limit: 50, ..FindQuery::default() }
        }

        /// A long message, its words in the middle; a block streamed in
        /// many pieces past several chunks: each found once, where it is.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_match_in_the_middle_of_a_long_entry_is_found_once() {
            let dir = scratch("find-long");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (thread, member): (ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1));
            let (store, _out, _marks) = store(&dir, &node);
            let filler = "lorem ipsum dolor sit amet ".repeat(2_500);
            assert!(filler.len() > 60 * 1024);
            let long = format!("{filler} the zebra_crossing_42 is here {filler}");
            assert!(long.len() > 100 * 1024);
            hand(&store, &node, vec![message(&thread, 1, 2_000, &member, &long)]).await;
            // The agent's answer, streamed in 40 pieces of ~6 KB: past six
            // chunks, its marker in the 21st.
            let mut pieces = Vec::new();
            for n in 0..40u64 {
                let words = if n == 20 { format!("{} the HeronPatrol report {}", "word ".repeat(600), "word ".repeat(600)) } else { "word ".repeat(1_200) };
                pieces.push(text(&thread, 2 + n, 9, n < 39, &words));
            }
            hand(&store, &node, pieces).await;
            store.flush().await;

            let page = store.find(&query("ZEBRA_crossing_42", &[&thread])).unwrap();
            assert_eq!(page.hits.len(), 1, "{page:?}");
            let hit = &page.hits[0];
            assert_eq!((hit.seq, hit.kind.as_str(), hit.match_count), (1, "message", 1));
            assert!(hit.snippet.contains("the [zebra_crossing_42] is here") && hit.snippet.starts_with('…') && hit.snippet.ends_with('…'), "{}", hit.snippet);
            assert!(page.total_exact && page.total_matches == 1);
            // Memory finds it too: the middle is no longer cut out.
            assert_eq!(found(&store, "zebra_crossing_42").len(), 1);
            // Found by a camelCase part, once, however many chunks.
            let page = store.find(&query("patrol report", &[&thread])).unwrap();
            assert_eq!(page.hits.len(), 1, "{page:?}");
            assert_eq!((page.hits[0].seq, page.hits[0].last_seq, page.hits[0].block, page.hits[0].kind.as_str()), (2, 41, 9, "text"));
            assert!(page.hits[0].snippet.contains("Heron[Patrol report]"), "{}", page.hits[0].snippet);
            // The block whole, joined back from its chunks.
            let conn = open_for_reading(&dir.join("transcripts.db")).unwrap();
            let id: i64 = conn.query_row("SELECT id FROM said2 WHERE key = 'b9'", [], |row| row.get(0)).unwrap();
            let chunks: i64 = conn.query_row("SELECT count(*) FROM piece_fts2 WHERE rowid >= ?1 AND rowid < ?2", [said::chunk_rowid(id, 0), said::chunk_rowid(id + 1, 0)], |row| row.get(0)).unwrap();
            assert!(chunks >= 7, "{chunks} chunks");
            let whole = said::text_of(&conn, id).unwrap();
            assert_eq!(whole.matches("HeronPatrol").count(), 1);
            assert_eq!(whole.len(), 39 * "word ".repeat(1_200).len() + format!("{} the HeronPatrol report {}", "word ".repeat(600), "word ".repeat(600)).len());
            // A word nowhere, or only punctuation: nothing.
            assert!(store.find(&query("quagga", &[&thread])).unwrap().hits.is_empty());
            assert!(store.find(&query("->", &[&thread])).unwrap().hits.is_empty());
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// This thread's CPU time so far: a query's own cost, with none of
        /// the time a loaded machine kept it waiting for a CPU.
        #[cfg(unix)]
        fn cpu_time() -> Duration {
            let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
            // SAFETY: a valid timespec for the call to fill.
            let ok = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) };
            assert_eq!(ok, 0, "the thread's CPU clock");
            Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
        }

        /// No thread CPU clock here: the time since the first ask of it.
        #[cfg(not(unix))]
        fn cpu_time() -> Duration {
            static FIRST: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
            FIRST.get_or_init(Instant::now).elapsed()
        }

        /// Memory's entries for `words` ([`said::entry_ids`]), timed against
        /// the same query by the chunks alone (the shape before long
        /// entries' words were kept whole), in turn, by the CPU each took:
        /// never more than half as slow again.
        fn shapes(conn: &Connection, words: &str) -> Vec<i64> {
            shapes_timed(conn, words).0
        }

        /// [`shapes`], and how long the chunks alone took by the clock (the
        /// best of its rounds).
        ///
        /// The best of five rounds each; where a loaded machine (its caches
        /// and cores shared) slowed all five of one shape, rounds are added,
        /// up to `MOST_ROUNDS`, until the best of each keep the bound. Load
        /// only ever adds to a round, so a shape clearly slower by itself
        /// stays over the bound in all of them. One only just over it can
        /// still pass, where load slowed every round of the chunks alone.
        fn shapes_timed(conn: &Connection, words: &str) -> (Vec<i64>, Duration) {
            const ROUNDS: usize = 5;
            const MOST_ROUNDS: usize = 60;
            let query = said::match_all(words).unwrap();
            let in_text = format!("text : ({query})");
            let (mut chunks_only, mut with_long, mut chunks_wall, mut ids) = (Duration::MAX, Duration::MAX, Duration::MAX, Vec::new());
            let mut alone = conn
                .prepare(
                    "WITH hit AS MATERIALIZED (SELECT rowid AS r, bm25(piece_fts2, 0.0, 1.0, 0.0) AS score FROM piece_fts2 WHERE piece_fts2 MATCH ?1), \
                     entry AS (SELECT r >> 12 AS id, r, min(score) AS score FROM hit GROUP BY r >> 12) SELECT count(*) FROM entry",
                )
                .unwrap();
            let holds = |with_long: Duration, chunks_only: Duration| with_long <= chunks_only * 3 / 2 + Duration::from_millis(5);
            let mut rounds = 0;
            while rounds < ROUNDS || (rounds < MOST_ROUNDS && !holds(with_long, chunks_only)) {
                rounds += 1;
                let (began, started) = (cpu_time(), Instant::now());
                let _: i64 = alone.query_row([&in_text], |row| row.get(0)).unwrap();
                chunks_only = chunks_only.min(cpu_time() - began);
                chunks_wall = chunks_wall.min(started.elapsed());
                let began = cpu_time();
                ids = said::entry_ids(conn, &query).unwrap();
                with_long = with_long.min(cpu_time() - began);
            }
            eprintln!("Memory's entries for `{words}`: {with_long:?} of CPU, {} of them; by the chunks alone: {chunks_only:?} ({rounds} rounds)", ids.len());
            assert!(holds(with_long, chunks_only), "`{words}`: {with_long:?} of CPU with long entries' words whole, {chunks_only:?} by the chunks alone, the best of {rounds} rounds");
            (ids, chunks_wall)
        }

        /// Words of one to three characters, over 600 long entries of 1,500
        /// words of their own each beside 20,000 short ones: the long
        /// entries' prefix index answers them as the chunks' does, never by
        /// merging every word's list that starts so.
        #[test]
        fn memory_short_prefixes_over_long_entries_cost_what_the_chunks_do() {
            let dir = scratch("find-short-prefixes");
            let mut ids = IdGen::new();
            let conn = open_for_writing(&dir.join("transcripts.db")).unwrap();
            conn.execute_batch("PRAGMA synchronous = OFF;").unwrap();
            fill(&conn, &ids.id(1), 20_000, 1_000, "kingfisher_7f");
            fill_long(&conn, &ids.id(1), 600, true);
            for words in ["s osprey", "a b", "pr kestrel", "it s", "th ki", "e kestrel osprey"] {
                shapes(&conn, words);
            }
            assert_eq!(shapes(&conn, "kestrel osprey").len(), 600, "every long entry, once");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Fills a thread straight on disk, indexed as a write would: one
        /// message a piece, `needle` in every `every`-th.
        fn fill(conn: &Connection, thread: &ThreadId, pieces: u64, every: u64, needle: &str) {
            let member: pill_proto::MemberId = IdGen::new().id(5);
            conn.execute("INSERT INTO thread (thread, last_seq) VALUES (?1, ?2)", params![thread.as_str(), pieces as i64]).unwrap();
            let t = conn.last_insert_rowid();
            conn.execute_batch("BEGIN").unwrap();
            let mut index = said::Indexer::default();
            for seq in 1..=pieces {
                let words = if seq % every == 0 { format!("message {seq} mentions {needle} in passing") } else { format!("message {seq} about routine work on the store and its pages") };
                let entry = Some(EntryBody::Message { from: MessageFrom::Member { member: member.clone() }, text: words, mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None });
                let body = serde_json::to_string(&BodyRef { entry: &entry, turn: &None, retract: &false }).unwrap();
                conn.prepare_cached("INSERT INTO piece (t, seq, at, block, open, body) VALUES (?, ?, ?, ?, 0, ?)").unwrap().execute(params![t, seq as i64, seq as i64, seq as i64, body]).unwrap();
                index.add(t, seq, seq as i64, seq, entry.as_ref(), None);
                if seq % 10_000 == 0 {
                    index.flush(conn, &said::Due::default()).unwrap();
                }
            }
            index.flush(conn, &said::Due::default()).unwrap();
            conn.execute_batch("COMMIT").unwrap();
        }

        /// Fills a thread straight on disk with `entries` messages of about
        /// 40 KB each (two chunks), of common words and no digit, `kestrel`
        /// at the start of each and `osprey` at its end (never in one chunk),
        /// and with `vocabulary` 1,500 words of its own (four or five
        /// letters, every start).
        fn fill_long(conn: &Connection, thread: &ThreadId, entries: u64, vocabulary: bool) {
            let member: pill_proto::MemberId = IdGen::new().id(6);
            conn.execute("INSERT INTO thread (thread) VALUES (?1)", [thread.as_str()]).unwrap();
            let t = conn.last_insert_rowid();
            conn.execute_batch("BEGIN").unwrap();
            let mut index = said::Indexer::default();
            let common = "a long message about routine work on the store and its pages ".repeat(650);
            let word = |mut n: u64| {
                let mut word = String::new();
                loop {
                    word.push((b'a' + (n % 26) as u8) as char);
                    n /= 26;
                    if n == 0 {
                        return word;
                    }
                }
            };
            for seq in 1..=entries {
                let own: Vec<String> = if vocabulary { (0..1_500).map(|k| word(17_576 + seq * 1_500 + k)).collect() } else { Vec::new() };
                let words = format!("kestrel {common} {} osprey", own.join(" "));
                let entry = Some(EntryBody::Message { from: MessageFrom::Member { member: member.clone() }, text: words, mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None });
                index.add(t, seq, seq as i64, seq, entry.as_ref(), None);
                if seq % 50 == 0 {
                    index.flush(conn, &said::Due::default()).unwrap();
                }
            }
            index.flush(conn, &said::Due::default()).unwrap();
            conn.execute_batch("COMMIT").unwrap();
            let later: i64 = conn.query_row("SELECT count(*) FROM piece_fts2 WHERE (rowid & 4095) >= 1", [], |row| row.get(0)).unwrap();
            assert!(later >= entries as i64, "each of more than one chunk: {later}");
            let long: i64 = conn.query_row("SELECT count(*) FROM said2 WHERE t = ?1 AND long = 1", [t], |row| row.get(0)).unwrap();
            assert_eq!(long, entries as i64, "each read whole");
        }

        /// A six-month thread of 250,000 pieces beside a busy one: a page
        /// of it, with its totals, in under 50 ms, never reading the other.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_page_of_a_quarter_million_piece_thread_takes_under_50_ms() {
            let dir = scratch("find-250k");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (origin, other): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
            {
                let conn = open_for_writing(&dir.join("transcripts.db")).unwrap();
                conn.execute_batch("PRAGMA synchronous = OFF;").unwrap();
                fill(&conn, &origin, 250_000, 1_000, "kingfisher_7f");
                // The other: the same words far more often.
                fill(&conn, &other, 60_000, 3, "kingfisher_7f");
                // And 500 entries of more than one chunk, of the same
                // common words.
                fill_long(&conn, &ids.id(1), 500, false);
                // A write that touches the 250,000-entry thread with nothing
                // due there asks nothing of the long entries due.
                let due = said::Due::load(&conn).unwrap();
                let t: i64 = conn.query_row("SELECT id FROM thread WHERE thread = ?1", [origin.as_str()], |row| row.get(0)).unwrap();
                assert!(!due.has(t));
                let mut best = Duration::MAX;
                for _ in 0..5 {
                    let mut index = said::Indexer::default();
                    index.touch(t);
                    let started = Instant::now();
                    let flushed = index.flush(&conn, &due).unwrap();
                    best = best.min(started.elapsed());
                    assert!(flushed.due.is_empty() && flushed.later.is_empty());
                }
                eprintln!("a write touching the 250,000-entry thread, nothing due: {best:?}");
                assert!(best < Duration::from_millis(1), "{best:?}");
                conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
            }
            let (store, _out, _marks) = store(&dir, &node);
            let ask = query("kingfisher_7f", &[&origin]);
            // The totals stop counting at `FIND_COUNT_TIME`, which a busy
            // machine can pass: then they are short, never more, and say so.
            let totals = |page: &said::FindPage| {
                if page.total_exact {
                    assert_eq!(page.total_matches, 250);
                } else {
                    assert!(page.total_matches <= 250, "{}", page.total_matches);
                }
                page.total_exact
            };
            let first = store.find(&ask).unwrap();
            assert_eq!(first.hits.len(), 50);
            assert!(first.has_more && !first.scanned && first.other_versions_hits == 0, "{:?}", (first.has_more, first.scanned, first.other_versions_hits));
            let mut saw_exact = totals(&first);
            assert!(first.hits.iter().all(|hit| hit.scope == 0 && hit.seq % 1_000 == 0));
            assert_eq!(first.hits[0].seq, 250_000, "newest first");
            assert!(first.hits.windows(2).all(|pair| pair[0].seq > pair[1].seq));
            let mut best = Duration::MAX;
            for _ in 0..5 {
                let started = Instant::now();
                let page = store.find(&ask).unwrap();
                best = best.min(started.elapsed());
                assert_eq!((&page.hits, page.has_more, page.next, page.scanned, page.other_versions_hits), (&first.hits, first.has_more, first.next, first.scanned, first.other_versions_hits));
                saw_exact |= totals(&page);
            }
            assert!(saw_exact, "at least one page counted all 250 matches");
            eprintln!("thread.find over 250,000 pieces: {best:?}");
            assert!(best < Duration::from_millis(50), "a page took {best:?}");
            // Paged on: the next 50, after the last.
            let next = store.find(&FindQuery { cursor: first.next, ..ask.clone() }).unwrap();
            assert_eq!(first.next.map(|next| (next.scope, next.id, next.scan)), Some((0, first.hits[49].id, false)));
            assert_eq!(next.hits[0].seq, first.hits[49].seq - 1_000);
            totals(&next);
            // Short and common: every entry of both threads holds them.
            for common in ["a", "th"] {
                let ask = query(common, &[&origin]);
                let mut best = Duration::MAX;
                let mut page = None;
                for _ in 0..3 {
                    let started = Instant::now();
                    page = Some(store.find(&ask).unwrap());
                    best = best.min(started.elapsed());
                }
                let page = page.unwrap();
                eprintln!("thread.find `{common}` over 250,000 pieces: {best:?}");
                assert!(page.hits.len() == 50 && page.has_more && !page.scanned && !page.total_exact, "{common}");
                // The newest entry with a word starting so (the one before
                // the last, whose words do not).
                assert!(page.hits.iter().all(|hit| hit.scope == 0) && page.hits[0].seq == 249_999, "{common}: {}", page.hits[0].seq);
                assert!(best < Duration::from_millis(100), "`{common}` took {best:?}");
            }
            // Memory's words all wanted: matched by the index itself, chunk by
            // chunk, and in the long entries' words whole, each by one cursor
            // (the index's own AND), so a common word beside a rare one
            // costs what the rare one does.
            let timed = |words: &str| {
                let mut best = Duration::MAX;
                let mut found = 0;
                for _ in 0..3 {
                    let started = Instant::now();
                    found = store.search(&said::match_all(words).unwrap(), 20, 20).unwrap().len();
                    best = best.min(started.elapsed());
                }
                eprintln!("recall.search `{words}` over 310,000 entries: {best:?}, {found} hits");
                (best, found)
            };
            // Memory's search and the index's own AND of the same words, on
            // its own (the cost of the words themselves: long common
            // prefixes merge long lists), which Memory must stay close to:
            // taken in turn, the best of five each, so a loaded moment
            // slows both rather than one.
            let conn = open_for_reading(&dir.join("transcripts.db")).unwrap();
            let all = said::match_all("message routine 123457").unwrap();
            let words = format!("text : ({all})");
            let mut index_and = conn.prepare("SELECT count(*) FROM piece_fts2 WHERE piece_fts2 MATCH ?1").unwrap();
            let (mut rare, mut native) = (Duration::MAX, Duration::MAX);
            for _ in 0..5 {
                let started = Instant::now();
                let found = store.search(&all, 20, 20).unwrap().len();
                rare = rare.min(started.elapsed());
                assert_eq!(found, 1);
                let started = Instant::now();
                let rows: i64 = index_and.query_row([&words], |row| row.get(0)).unwrap();
                native = native.min(started.elapsed());
                assert_eq!(rows, 1);
            }
            drop(index_and);
            eprintln!("recall.search `message routine 123457` over 310,000 entries: {rare:?}, 1 hit");
            eprintln!("the index's own AND of `message routine 123457`: {native:?}");
            // Memory's entries with long entries' words whole, as fast as by
            // the chunks alone: for a rare word beside common ones, and for
            // common words of four characters or more far apart in each of
            // the 500 long entries (no chunk holds both), every one found,
            // once.
            let (found, alone) = shapes_timed(&conn, "message routine 123457");
            assert_eq!(found.len(), 1);
            for words in ["kestrel osprey", "routine kestrel osprey", "message pages osprey"] {
                let ids = shapes(&conn, words);
                let once: std::collections::BTreeSet<i64> = ids.iter().copied().collect();
                assert!(ids.len() >= 500 && once.len() == ids.len(), "`{words}`: {} entries, {} apart", ids.len(), once.len());
            }
            assert_eq!(shapes(&conn, "kestrel osprey").len(), 500, "the long entries alone");
            // Close to the index's own AND (within three times it); where the
            // machine makes Memory's grouping of the entries itself slower
            // than that (a loaded sandbox), within twice that grouping as it
            // was before long entries' words whole.
            assert!(rare <= (native * 3).max(alone * 2) + Duration::from_millis(25), "Memory took {rare:?}, the index alone {native:?}, the chunks alone {alone:?}");
            let (far, found) = timed("kestrel osprey");
            assert!((20..=40).contains(&found), "the 20 best and the 20 newest: {found}");
            assert!(far < Duration::from_millis(1_000), "{far:?}");
            // Every one of 20,250 entries holds all three: each is scored.
            let (_, found) = timed("mentions kingfisher passing");
            assert!(found >= 20, "{found}");
            // A rare word: read through the thread's token alone.
            let rare = store.find(&query("message 123457", &[&origin])).unwrap();
            assert_eq!(rare.hits.iter().map(|hit| hit.seq).collect::<Vec<_>>(), vec![123_457]);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// An edited thread: its active version's hits, the others counted,
        /// and given marked when asked for.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn hits_in_a_superseded_version_are_counted_and_given_only_when_asked() {
            let dir = scratch("find-versions");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (thread, member): (ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1));
            let (store, _out, _marks) = store(&dir, &node);
            hand(
                &store,
                &node,
                vec![
                    message(&thread, 1, 2_000, &member, "alpha one"),
                    text(&thread, 2, 2, false, "noted"),
                    message(&thread, 3, 4_000, &member, "alpha edited away"),
                    text(&thread, 4, 4, false, "alpha reply to what was edited"),
                    mark(&thread, 5, started()),
                    message(&thread, 6, 6_000, &member, "alpha as edited"),
                    text(&thread, 7, 7, false, "alpha reply now"),
                ],
            )
            .await;
            store.flush().await;
            let versions = vec![
                ThreadVersion { n: 1, parent: 0, edited: None, from: Some(0), until: Some(5), message: None, text: String::new(), by: None, at: 0 },
                ThreadVersion { n: 2, parent: 1, edited: Some(3), from: Some(6), until: None, message: None, text: "alpha as edited".into(), by: None, at: 0 },
            ];
            let mut ask = query("alpha", &[&thread]);
            ask.scopes[0].versions = versions;
            let page = store.find(&ask).unwrap();
            let seqs: Vec<(u64, bool, Option<u32>)> = page.hits.iter().map(|hit| (hit.seq, hit.superseded, hit.version)).collect();
            assert_eq!(seqs, vec![(7, false, Some(2)), (6, false, Some(2)), (1, false, Some(1))]);
            assert_eq!((page.other_versions_hits, page.total_matches), (2, 3));
            ask.include_earlier_versions = true;
            let page = store.find(&ask).unwrap();
            let seqs: Vec<(u64, bool, Option<u32>)> = page.hits.iter().map(|hit| (hit.seq, hit.superseded, hit.version)).collect();
            assert_eq!(seqs, vec![(7, false, Some(2)), (6, false, Some(2)), (4, true, Some(1)), (3, true, Some(1)), (1, false, Some(1))]);
            assert_eq!((page.other_versions_hits, page.total_matches), (2, 5));
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A phrase of several words over an edited thread: a first page's
        /// totals are counted on its own walk, exact, every match once,
        /// whether the page holds every hit or is full (the full one pinned
        /// on its own, over repeated reads, never by a later page); a later
        /// page's totals the same where counted, never more.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_first_pages_totals_are_exact_on_its_own_walk() {
            let dir = scratch("find-one-walk");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (thread, member): (ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1));
            let (store, _out, _marks) = store(&dir, &node);
            let phrase = "Targeted wiki refresh of the pill-router";
            hand(
                &store,
                &node,
                vec![
                    message(&thread, 1, 2_000, &member, &format!("{phrase} one")),
                    text(&thread, 2, 2, false, "noted"),
                    message(&thread, 3, 4_000, &member, &format!("{phrase} and again {phrase}")),
                    text(&thread, 4, 4, false, &format!("{phrase} reply")),
                    mark(&thread, 5, started()),
                    message(&thread, 6, 6_000, &member, &format!("{phrase} as edited")),
                    text(&thread, 7, 7, false, &format!("twice: {phrase}; {phrase}")),
                    // Every word, never the phrase: a candidate, no hit.
                    message(&thread, 8, 8_000, &member, "the pill router: a targeted refresh of the wiki"),
                ],
            )
            .await;
            store.flush().await;
            let versions = vec![
                ThreadVersion { n: 1, parent: 0, edited: None, from: Some(0), until: Some(5), message: None, text: String::new(), by: None, at: 0 },
                ThreadVersion { n: 2, parent: 1, edited: Some(3), from: Some(6), until: None, message: None, text: "as edited".into(), by: None, at: 0 },
            ];
            let seqs = |page: &said::FindPage| page.hits.iter().map(|hit| hit.seq).collect::<Vec<_>>();
            let on_page = |page: &said::FindPage| page.hits.iter().map(|hit| u64::from(hit.match_count)).sum::<u64>();
            for (earlier, all, total) in [(false, vec![7, 6, 1], 4), (true, vec![7, 6, 4, 3, 1], 7)] {
                let mut ask = query(phrase, &[&thread]);
                ask.scopes[0].versions = versions.clone();
                ask.include_earlier_versions = earlier;
                // Every hit on one page.
                let page = store.find(&ask).unwrap();
                assert!(!page.scanned && !page.has_more && page.next.is_none() && page.total_exact, "earlier={earlier}: {page:?}");
                assert_eq!((seqs(&page), page.total_matches, page.other_versions_hits), (all.clone(), total, 2), "earlier={earlier}");
                assert_eq!(page.total_matches, on_page(&page), "earlier={earlier}");
                // The totals stop counting at `FIND_COUNT_TIME`, which a
                // busy machine can pass: then they are short (never fewer
                // than the page's own), never more, and say so.
                let totals = |page: &said::FindPage| {
                    if page.total_exact {
                        assert_eq!((page.total_matches, page.other_versions_hits), (total, 2), "earlier={earlier}: {page:?}");
                    } else {
                        let superseded = page.hits.iter().filter(|hit| hit.superseded).count() as u32;
                        assert!((on_page(page)..=total).contains(&page.total_matches), "earlier={earlier}: {page:?}");
                        assert!((superseded..=2).contains(&page.other_versions_hits), "earlier={earlier}: {page:?}");
                    }
                    page.total_exact
                };
                // Two a page: the first full, its totals still exact. A busy
                // machine may cut one read's count short, so the first page
                // is read again (the same page each time) until one counts
                // every match: only the first page's own reads pin it, so a
                // full first page marked inexact never passes on a later
                // page's count.
                ask.limit = 2;
                let first = store.find(&ask).unwrap();
                assert_eq!(seqs(&first), all[..2].to_vec(), "earlier={earlier}");
                assert!(first.has_more, "earlier={earlier}: {first:?}");
                assert_eq!(first.next.map(|next| (next.scope, next.id, next.scan, next.unfound)), Some((0, first.hits[1].id, false, false)), "earlier={earlier}");
                let mut first_exact = totals(&first);
                for _ in 0..5 {
                    if first_exact {
                        break;
                    }
                    let again = store.find(&ask).unwrap();
                    assert_eq!((&again.hits, again.has_more, again.next), (&first.hits, first.has_more, first.next), "earlier={earlier}");
                    first_exact = totals(&again);
                }
                assert!(first_exact, "earlier={earlier}: a full first page counted every match on its own walk");
                // On from there, to the last: the same totals where counted.
                let (mut seen, mut cursor) = (seqs(&first), first.next);
                while let Some(next) = cursor {
                    let page = store.find(&FindQuery { cursor: Some(next), ..ask.clone() }).unwrap();
                    totals(&page);
                    seen.extend(seqs(&page));
                    cursor = page.next.filter(|_| page.has_more);
                }
                assert_eq!(seen, all, "earlier={earlier}");
            }
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A scanned needle over an edited thread and a second scope, paged
        /// a few hits at a time: earlier versions' hits read between a full
        /// page's last hit and the next one are counted once, on the page
        /// that read them (only the hit past a full page is left to the page
        /// that goes on from it), so every page's totals sum to the whole
        /// page's and each hit is given once.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn scanned_pages_count_each_hit_once_across_pages() {
            let dir = scratch("find-scanned-pages");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (thread, other, member): (ThreadId, ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1), ids.id(1));
            let (store, _out, _marks) = store(&dir, &node);
            hand(
                &store,
                &node,
                vec![
                    message(&thread, 1, 2_000, &member, "検索 one"),
                    text(&thread, 2, 2, false, "検索 noted, 検索 twice"),
                    message(&thread, 3, 4_000, &member, "検索 edited away"),
                    text(&thread, 4, 4, false, "検索 reply to what was edited"),
                    text(&thread, 5, 5, false, "検索 and 検索 and 検索, still the first version"),
                    mark(&thread, 6, started()),
                    message(&thread, 7, 6_000, &member, "検索 as edited"),
                    text(&thread, 8, 8, false, "検索 reply now"),
                    message(&other, 1, 2_000, &member, "検索 elsewhere"),
                    text(&other, 2, 2, false, "nothing here"),
                    text(&other, 3, 3, false, "検索 again elsewhere"),
                ],
            )
            .await;
            store.flush().await;
            let versions = vec![
                ThreadVersion { n: 1, parent: 0, edited: None, from: Some(0), until: Some(6), message: None, text: String::new(), by: None, at: 0 },
                ThreadVersion { n: 2, parent: 1, edited: Some(3), from: Some(7), until: None, message: None, text: "検索 as edited".into(), by: None, at: 0 },
            ];
            let keys = |page: &said::FindPage| page.hits.iter().map(|hit| (hit.scope, hit.id)).collect::<Vec<_>>();
            for earlier in [false, true] {
                let mut ask = query("検索", &[&thread, &other]);
                ask.scopes[0].versions = versions.clone();
                ask.include_earlier_versions = earlier;
                let whole = store.find(&ask).unwrap();
                assert!(whole.scanned && !whole.has_more && whole.total_exact, "earlier={earlier}: {whole:?}");
                assert_eq!(whole.other_versions_hits, 3, "earlier={earlier}: {whole:?}");
                // Every earlier version's hit sits between the edited
                // thread's newest hits and its first ones.
                assert_eq!(whole.hits.iter().filter(|hit| hit.superseded).count(), if earlier { 3 } else { 0 }, "earlier={earlier}: {whole:?}");
                assert_eq!(whole.hits.iter().filter(|hit| hit.scope == 1).count(), 2, "earlier={earlier}: {whole:?}");
                for limit in 1..=whole.hits.len() + 1 {
                    ask.limit = limit;
                    let (mut seen, mut totals, mut cursor, mut pages) = (Vec::new(), (0u64, 0u32), None, 0);
                    loop {
                        let page = store.find(&FindQuery { cursor, ..ask.clone() }).unwrap();
                        assert!(page.scanned && page.hits.len() <= limit, "earlier={earlier} limit={limit}: {page:?}");
                        totals = (totals.0 + page.total_matches, totals.1 + page.other_versions_hits);
                        seen.extend(keys(&page));
                        pages += 1;
                        assert!(pages <= whole.hits.len() + 1, "earlier={earlier} limit={limit}: never ends");
                        match page.next.filter(|_| page.has_more) {
                            Some(next) => cursor = Some(next),
                            None => break,
                        }
                    }
                    let mut unique = seen.clone();
                    unique.sort();
                    unique.dedup();
                    assert_eq!(unique.len(), seen.len(), "earlier={earlier} limit={limit}: a hit given twice: {seen:?}");
                    assert_eq!(seen, keys(&whole), "earlier={earlier} limit={limit}");
                    assert_eq!(totals, (whole.total_matches, whole.other_versions_hits), "earlier={earlier} limit={limit}");
                }
            }
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A scanned page asked for no hits (or to read none) still reads one
        /// entry and gives one hit: each page's cursor goes on, the pages end,
        /// and every hit is given once (itm_01MACJ800R94CDE1BWEP7G51NC). The
        /// store answers a zero limit with nothing before it reads, so the
        /// pages are read from the index itself.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn scanned_pages_with_no_room_still_go_on() {
            let dir = scratch("find-scanned-no-room");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (thread, member): (ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1));
            let (store, _out, _marks) = store(&dir, &node);
            hand(
                &store,
                &node,
                vec![
                    message(&thread, 1, 2_000, &member, "検索 one"),
                    text(&thread, 2, 2, false, "nothing here"),
                    message(&thread, 3, 3_000, &member, "検索 two"),
                    text(&thread, 4, 4, false, "検索 three"),
                ],
            )
            .await;
            store.flush().await;
            let whole = store.find(&query("検索", &[&thread])).unwrap();
            assert!(whole.scanned && !whole.has_more && whole.hits.len() == 3, "{whole:?}");
            let all: Vec<u64> = whole.hits.iter().map(|hit| hit.seq).collect();
            let conn = open_for_reading(&dir.join("transcripts.db")).unwrap();
            for scan_most in [None, Some(0)] {
                let mut ask = query("検索", &[&thread]);
                (ask.limit, ask.scan_most) = (0, scan_most);
                let (mut seen, mut cursor, mut pages) = (Vec::new(), None, 0);
                loop {
                    let page = said::find(&conn, &FindQuery { cursor, ..ask.clone() }).unwrap();
                    assert!(page.scanned && page.hits.len() <= 1, "{scan_most:?}: {page:?}");
                    seen.extend(page.hits.iter().map(|hit| hit.seq));
                    pages += 1;
                    assert!(pages <= 10, "{scan_most:?}: never ends");
                    match page.next.filter(|_| page.has_more) {
                        Some(next) => {
                            assert!(cursor.is_none_or(|was: said::FindCursor| next.id < was.id || next.scope > was.scope), "{scan_most:?}: the cursor goes on: {next:?}");
                            cursor = Some(next);
                        }
                        None => break,
                    }
                }
                assert_eq!(seen, all, "{scan_most:?}");
            }
            drop(conn);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Totals cut short (past `FIND_COUNT_MOST` candidates) are never
        /// fewer than the page's own matches, and say they are cut: on a
        /// first page whose budget ended it, and on a later page whose
        /// totals never reached its scope (nor fewer earlier versions' hits
        /// than the page shows, with earlier versions asked for).
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn cut_totals_are_never_fewer_than_the_pages_own_matches() {
            let dir = scratch("find-cut-totals");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (few, many, member): (ThreadId, ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1), ids.id(1));
            {
                // 6,000 candidates, none with the phrase: more than the
                // totals read.
                let conn = open_for_writing(&dir.join("transcripts.db")).unwrap();
                fill(&conn, &many, 6_000, 6_000, "plover");
            }
            let (store, _out, _marks) = store(&dir, &node);
            let pieces: Vec<EntryFrame> = (1..=3).map(|seq| message(&few, seq, 2_000 + seq as i64, &member, "check the store routine, then the store routine again")).collect();
            hand(&store, &node, pieces).await;
            store.flush().await;
            let on_page = |page: &said::FindPage| page.hits.iter().map(|hit| u64::from(hit.match_count)).sum::<u64>();
            // A first page: its hits, then its budget spent on candidates.
            let mut ask = query("the store routine", &[&few, &many]);
            ask.scan_most = Some(100);
            let page = store.find(&ask).unwrap();
            assert_eq!(page.hits.iter().map(|hit| hit.seq).collect::<Vec<_>>(), vec![3, 2, 1], "{page:?}");
            assert!(!page.scanned && page.has_more && !page.total_exact && page.next.is_some_and(|next| next.scope == 1 && !next.scan), "{page:?}");
            assert!(page.total_matches >= on_page(&page) && on_page(&page) == 6, "{page:?}");
            // A later page in the second scope: its totals stop in the first.
            let mut ask = query("the store routine", &[&many, &few]);
            ask.cursor = Some(said::FindCursor { scope: 1, id: i64::MAX, scan: false, unfound: false });
            for (scan_most, hits, more) in [(None, vec![3, 2, 1], false), (Some(2), vec![3, 2], true)] {
                ask.scan_most = scan_most;
                let page = store.find(&ask).unwrap();
                assert_eq!(page.hits.iter().map(|hit| hit.seq).collect::<Vec<_>>(), hits, "{scan_most:?}: {page:?}");
                assert!(!page.scanned && page.has_more == more && !page.total_exact, "{scan_most:?}: {page:?}");
                assert_eq!(page.total_matches, on_page(&page), "{scan_most:?}: {page:?}");
            }
            // A later page over an edited thread, earlier versions asked
            // for: its totals stop in the first scope, yet never say fewer
            // earlier versions' hits than the page itself shows.
            let edited: ThreadId = ids.id(1);
            let routine = "check the store routine, then the store routine again";
            hand(
                &store,
                &node,
                vec![
                    message(&edited, 1, 3_001, &member, routine),
                    message(&edited, 2, 3_002, &member, routine),
                    text(&edited, 3, 3, false, routine),
                    mark(&edited, 4, started()),
                    message(&edited, 5, 5_000, &member, routine),
                ],
            )
            .await;
            store.flush().await;
            let mut ask = query("the store routine", &[&many, &edited]);
            ask.scopes[1].versions = vec![
                ThreadVersion { n: 1, parent: 0, edited: None, from: Some(0), until: Some(4), message: None, text: String::new(), by: None, at: 0 },
                ThreadVersion { n: 2, parent: 1, edited: Some(2), from: Some(5), until: None, message: None, text: routine.into(), by: None, at: 0 },
            ];
            ask.include_earlier_versions = true;
            ask.cursor = Some(said::FindCursor { scope: 1, id: i64::MAX, scan: false, unfound: false });
            let page = store.find(&ask).unwrap();
            assert_eq!(page.hits.iter().map(|hit| (hit.seq, hit.superseded)).collect::<Vec<_>>(), vec![(5, false), (3, true), (2, true), (1, false)], "{page:?}");
            assert!(!page.scanned && !page.total_exact && page.total_matches == on_page(&page), "{page:?}");
            assert_eq!(page.other_versions_hits, 2, "{page:?}");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A thread compacted and reset in place keeps every epoch: what was
        /// said before, the markers, what was said after, all found; actions
        /// only when asked for, by their label alone.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn every_epoch_of_a_compacted_thread_is_found_and_actions_only_when_asked() {
            let dir = scratch("find-epochs");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (thread, member): (ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1));
            let (store, _out, _marks) = store(&dir, &node);
            let compaction = EntryFrame {
                entry: Some(EntryBody::Compaction { before: 9_000, after: 900, state: Progress::Done, summary: "The kestrel survey is half done.".into(), trigger: None }),
                ..text(&thread, 3, 3, false, "")
            };
            let note = EntryFrame { entry: Some(EntryBody::Note { text: "A new session: the kestrel thread goes on.".into(), divider: None }), ..text(&thread, 4, 4, false, "") };
            let action = EntryFrame {
                entry: Some(EntryBody::Action { label: "grep kestrel src/".into(), state: ActionState::Done, output: Some("kestrel kestrel kestrel".into()), job: None, subagent: None, category: None, tool_id: Some("exec".into()), visibility: None, integration: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new() }),
                detail: Some(ActionDetail { tool: "exec".into(), input: Some(serde_json::json!({ "command": "grep kestrel src/" })), ..ActionDetail::default() }),
                ..text(&thread, 6, 6, false, "")
            };
            hand(
                &store,
                &node,
                vec![message(&thread, 1, 2_000, &member, "Count the kestrel nests"), text(&thread, 2, 2, false, "Kestrel count: 4"), compaction, note, message(&thread, 5, 5_000, &member, "kestrel again"), action],
            )
            .await;
            store.flush().await;
            let page = store.find(&query("kestrel", &[&thread])).unwrap();
            let kinds: Vec<(u64, &str)> = page.hits.iter().map(|hit| (hit.seq, hit.kind.as_str())).collect();
            assert_eq!(kinds, vec![(5, "message"), (4, "marker"), (3, "marker"), (2, "text"), (1, "message")]);
            assert!(page.hits.iter().find(|hit| hit.seq == 3).unwrap().snippet.starts_with("Compaction The [kestrel] survey"));
            let mut tools = query("kestrel", &[&thread]);
            tools.include_tools = true;
            let page = store.find(&tools).unwrap();
            let action = &page.hits[0];
            assert_eq!((action.seq, action.kind.as_str(), action.match_count), (6, "action", 1), "its label, never what it returned");
            // Memory's own searches stay as they were: no marker, no action.
            assert!(found(&store, "kestrel").iter().all(|hit| hit.kind == "message" || hit.kind == "text"));
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// An action, its block and its tool, with what it was given.
        fn called(thread: &ThreadId, seq: u64, tool_id: &str, label: &str, input: serde_json::Value, output: &str) -> EntryFrame {
            EntryFrame {
                entry: Some(EntryBody::Action { label: label.into(), state: ActionState::Done, output: Some(output.into()), job: None, subagent: None, category: None, tool_id: Some(tool_id.into()), visibility: None, integration: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new() }),
                detail: Some(ActionDetail { tool: "mcp".into(), input: Some(input), output: Some(output.into()), ..ActionDetail::default() }),
                ..text(thread, seq, seq, false, "")
            }
        }

        /// A redaction of `gws` (the whole integration) by `matcher`.
        fn order(matcher: RetentionMatch, span: RetentionSpan) -> RetentionOrder {
            RetentionOrder { matcher, scope: RetentionScope { integration_id: "gws".into(), profile_id: None, include_bare: true }, span, at: 50_000, job: None }
        }

        /// What the redaction tests match: one integration's servers, and
        /// its `integration_exec` runs.
        fn gws() -> RetentionMatch {
            Arc::new(|tool_id: &str, input: Option<&serde_json::Value>| {
                tool_id.strip_prefix("mcp:").is_some_and(|rest| rest.starts_with("gws:") || rest.starts_with("gws_"))
                    || (tool_id == "integration_exec" && input.and_then(|i| i.get("integration")).and_then(|v| v.as_str()) == Some("gws"))
            })
        }

        /// A retention-bound integration's actions are redacted in place:
        /// their pieces keep their shape with no words of it, what they were
        /// given and returned is gone, Memory and `thread.find` find nothing
        /// of them, the thread's handoff briefs go and its last line is read
        /// again; another integration's action stays whole. Again, nothing.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_retention_redaction_takes_an_integrations_actions_and_nothing_else() {
            let dir = scratch("retention-redact");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (thread, member): (ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1));
            let (store, _out, _marks) = store(&dir, &node);
            hand(
                &store,
                &node,
                vec![
                    message(&thread, 1, 1_000, &member, "Read my mail"),
                    called(&thread, 2, "mcp:github:search", "Searched pulls for zephyrine", serde_json::json!({ "q": "zephyrine" }), "zephyrine pr 12"),
                    called(&thread, 3, "integration_exec", "Listed zephyrine files", serde_json::json!({ "integration": "gws", "args": ["files", "zephyrine"] }), "zephyrine.xlsx"),
                    called(&thread, 4, "mcp:gws_gmail:search", "Searched mail for zephyrine", serde_json::json!({ "query": "zephyrine invoice" }), "zephyrine invoice body"),
                ],
            )
            .await;
            store.flush().await;
            let key = ProjectionKey { version: 1, through_seq: 4, budget_bucket: 1, compiler_version: 1 };
            store.keep_projection(&thread, key, "brief quoting zephyrine".into(), 3, 1);
            store.flush().await;
            assert!(store.projection(&thread, &key).unwrap().is_some());
            assert_eq!(store.view(&thread).unwrap().last_line, "Searched mail for zephyrine");
            let mut tools = query("zephyrine", &[&thread]);
            tools.include_tools = true;
            assert_eq!(store.find(&tools).unwrap().hits.len(), 3);

            let done = store.redact_retention(order(gws(), RetentionSpan::default())).await.unwrap();
            assert_eq!((done.blocks, done.pieces, done.details, done.said_rows), (2, 2, 2, 2), "{done:?}");
            assert_eq!(done.threads, vec![thread.clone()]);
            let hits: Vec<u64> = store.find(&tools).unwrap().hits.iter().map(|hit| hit.seq).collect();
            assert_eq!(hits, vec![2], "only another integration's action is found");
            assert!(store.action_detail(&thread, 3).unwrap().is_none() && store.action_detail(&thread, 4).unwrap().is_none());
            assert!(store.action_detail(&thread, 2).unwrap().is_some(), "another's detail stays");
            let read = store.read(&thread, 0, 50, true).unwrap();
            for seq in [3, 4] {
                let piece = read.iter().find(|p| p.seq == seq).unwrap();
                match &piece.entry {
                    Some(EntryBody::Action { label, output, tool_id, state, .. }) => {
                        assert_eq!((label.as_str(), output.as_deref(), *state), (REDACTED_ACTION_LABEL, None, ActionState::Done));
                        assert!(tool_id.is_some(), "its shape stays");
                    }
                    other => panic!("{other:?}"),
                }
                assert!(piece.detail.is_none());
            }
            assert!(store.projection(&thread, &key).unwrap().is_none(), "its handoff briefs go");
            assert_ne!(store.view(&thread).unwrap().last_line, "Searched mail for zephyrine");
            assert!(found(&store, "invoice").is_empty());
            let again = store.redact_retention(order(gws(), RetentionSpan::default())).await.unwrap();
            assert_eq!((again.blocks, again.pieces, again.details, again.said_rows), (0, 0, 0, 0), "again: nothing");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// The agent's own words in a thread that called it, from when it
        /// first did (never before) to when its taint was cleared, are
        /// redacted: a block streamed in many pieces says the marker once
        /// and nothing more, a piece alone says it, a compaction's summary
        /// and what a handoff carried and left out are scrubbed; Memory and
        /// its searches (long entries too) find none of it; the thread's
        /// last line is read again. What it said before, and after its
        /// taint was cleared, stays. Again, nothing.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_retention_redaction_takes_the_agents_words_in_a_thread_that_called_it() {
            let dir = scratch("retention-words");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (thread, cleared): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
            let (store, _out, _marks) = store(&dir, &node);
            store.taint(&thread, "gws", None, None, 2_000);
            store.taint(&cleared, "gws", None, None, 2_000);
            store.session_cleared(&cleared, 3_000, false);
            let at = |mut frame: EntryFrame, at: Millis| {
                frame.at = at;
                frame
            };
            let long = "zephyrine osprey ".repeat(2_500);
            let compaction = EntryFrame { entry: Some(EntryBody::Compaction { before: 9_000, after: 900, state: Progress::Done, summary: "The zephyrine ledger was read.".into(), trigger: None }), ..text(&thread, 6, 6, false, "") };
            let handoff = EntryFrame {
                entry: Some(EntryBody::Handoff {
                    from: crate::handoff::end(Some("m-1"), Some("a-harness"), None),
                    to: crate::handoff::end(Some("m-2"), Some("b-harness"), None),
                    state: Progress::Done,
                    carried: vec!["zephyrine carried".into()],
                    left_out: vec!["zephyrine left out".into()],
                    mode: None,
                    carried_tokens: None,
                    target_window: None,
                    generation: None,
                    from_slot: None,
                    to_slot: None,
                }),
                ..text(&thread, 7, 7, false, "")
            };
            hand(
                &store,
                &node,
                vec![
                    at(text(&thread, 1, 0, false, "plover before it"), 1_001),
                    at(text(&thread, 2, 2, false, "plover streamed before"), 1_500),
                    at(text(&thread, 3, 3, true, &long), 2_100),
                    at(text(&thread, 4, 3, false, "zephyrine part two"), 2_200),
                    at(text(&thread, 5, 0, false, "zephyrine alone"), 2_300),
                    at(compaction, 2_400),
                    at(handoff, 2_500),
                    at(text(&thread, 8, 8, false, "final zephyrine line"), 2_600),
                    at(text(&cleared, 1, 1, false, "zephyrine while tainted"), 2_500),
                    at(text(&cleared, 2, 2, false, "plover after it was cleared"), 3_500),
                ],
            )
            .await;
            store.flush().await;
            let key = ProjectionKey { version: 1, through_seq: 8, budget_bucket: 1, compiler_version: 1 };
            store.keep_projection(&thread, key, "brief quoting zephyrine".into(), 3, 1);
            store.flush().await;
            assert_eq!(store.view(&thread).unwrap().last_line, "final zephyrine line");
            assert!(!found(&store, "zephyrine").is_empty());

            let done = store.redact_retention(order(gws(), RetentionSpan::default())).await.unwrap();
            assert_eq!((done.blocks, done.texts, done.text_pieces), (0, 6, 7), "{done:?}");
            assert!(done.said_rows >= 5, "{done:?}");
            let mut threads = done.threads.clone();
            threads.sort();
            let mut both = vec![thread.clone(), cleared.clone()];
            both.sort();
            assert_eq!(threads, both);
            let read = store.read(&thread, 0, 50, false).unwrap();
            let words = |seq: u64| match &read.iter().find(|p| p.seq == seq).unwrap().entry {
                Some(EntryBody::Text { text }) => text.clone(),
                other => panic!("{other:?}"),
            };
            assert_eq!(words(1), "plover before it", "said before it first called it: kept");
            assert_eq!(words(2), "plover streamed before");
            assert_eq!(words(3), REDACTED_RECORD_TEXT, "a streamed block says the marker once");
            assert_eq!(words(4), "", "and nothing more");
            assert_eq!(words(5), REDACTED_RECORD_TEXT);
            assert_eq!(words(8), REDACTED_RECORD_TEXT);
            match &read.iter().find(|p| p.seq == 6).unwrap().entry {
                Some(EntryBody::Compaction { summary, before, .. }) => assert_eq!((summary.as_str(), *before), (REDACTED_RECORD_TEXT, 9_000)),
                other => panic!("{other:?}"),
            }
            match &read.iter().find(|p| p.seq == 7).unwrap().entry {
                Some(EntryBody::Handoff { carried, left_out, state, .. }) => {
                    assert_eq!((carried.as_slice(), left_out.as_slice(), *state), ([REDACTED_RECORD_TEXT.to_owned()].as_slice(), [REDACTED_RECORD_TEXT.to_owned()].as_slice(), Progress::Done));
                }
                other => panic!("{other:?}"),
            }
            let other = store.read(&cleared, 0, 50, false).unwrap();
            assert!(matches!(&other[0].entry, Some(EntryBody::Text { text }) if text == REDACTED_RECORD_TEXT), "within its cleared window: taken");
            assert!(matches!(&other[1].entry, Some(EntryBody::Text { text }) if text == "plover after it was cleared"), "after it was cleared: kept");
            let view = store.view(&thread).unwrap();
            assert_eq!(view.last_line, REDACTED_RECORD_TEXT, "its last line is read again");
            assert!(view.last_line_at.is_some() && view.last_line_at <= view.last_at, "with when it was said: {view:?}");
            assert!(store.projection(&thread, &key).unwrap().is_none(), "its handoff briefs go");
            store.flush().await;
            assert!(found(&store, "zephyrine").is_empty(), "Memory finds none of it");
            assert_eq!(found(&store, "plover").len(), 3, "what was said outside it is still found");
            let conn = open_for_reading(&dir.join("transcripts.db")).unwrap();
            let fts: i64 = conn.query_row("SELECT count(*) FROM piece_fts2 WHERE piece_fts2 MATCH 'zephyrine'", [], |row| row.get(0)).unwrap();
            let long_fts: i64 = conn.query_row("SELECT count(*) FROM long_fts2 WHERE long_fts2 MATCH 'zephyrine'", [], |row| row.get(0)).unwrap();
            let said: i64 = conn
                .query_row("SELECT count(*) FROM said2 WHERE t = (SELECT id FROM thread WHERE thread = ?1) AND key IN ('b3', 's5', 'm6', 'm7', 'b8')", [thread.as_str()], |row| row.get(0))
                .unwrap();
            assert_eq!((fts, long_fts, said), (0, 0, 0));
            let again = store.redact_retention(order(gws(), RetentionSpan::default())).await.unwrap();
            assert_eq!((again.texts, again.text_pieces, again.said_rows), (0, 0, 0), "again: nothing");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Its thinking goes as its words do: a streamed block says the
        /// marker once, a piece alone says it; what it thought before the
        /// taint, or after the sweep's cut-off, stays. Again, nothing.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_retention_redaction_takes_the_agents_thinking_in_its_window() {
            let dir = scratch("retention-thinking");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let thread: ThreadId = ids.id(1);
            let (store, _out, _marks) = store(&dir, &node);
            store.taint(&thread, "gws", None, None, 2_000);
            let thinking = |seq: u64, block: u64, more: bool, words: &str, at: Millis| {
                let mut frame = EntryFrame { entry: Some(EntryBody::Thinking { text: words.into() }), ..text(&thread, seq, block, more, "") };
                frame.at = at;
                frame
            };
            let mut said = text(&thread, 5, 5, false, "zephyrine said");
            said.at = 2_400;
            hand(
                &store,
                &node,
                vec![
                    thinking(1, 1, false, "zephyrine thought before", 1_500),
                    thinking(2, 2, true, "zephyrine thought a", 2_100),
                    thinking(3, 2, false, "zephyrine thought b", 2_200),
                    thinking(4, 0, false, "zephyrine thought alone", 2_300),
                    said,
                    thinking(6, 6, false, "zephyrine thought late", 6_000),
                ],
            )
            .await;
            store.flush().await;
            let done = store.redact_retention(order(gws(), RetentionSpan { after: None, before: Some(5_000) })).await.unwrap();
            assert_eq!((done.texts, done.text_pieces), (3, 4), "two thoughts and one line: {done:?}");
            let read = store.read(&thread, 0, 50, false).unwrap();
            let thought = |seq: u64| match &read.iter().find(|p| p.seq == seq).unwrap().entry {
                Some(EntryBody::Thinking { text }) => text.clone(),
                other => panic!("{other:?}"),
            };
            assert_eq!(thought(1), "zephyrine thought before", "before the taint: kept");
            assert_eq!(thought(2), REDACTED_RECORD_TEXT, "a streamed block says the marker once");
            assert_eq!(thought(3), "", "and nothing more");
            assert_eq!(thought(4), REDACTED_RECORD_TEXT);
            assert_eq!(thought(6), "zephyrine thought late", "after the cut-off: kept");
            let again = store.redact_retention(order(gws(), RetentionSpan { after: None, before: Some(5_000) })).await.unwrap();
            assert_eq!((again.texts, again.text_pieces), (0, 0), "again: nothing");
            let conn = open_for_reading(&dir.join("transcripts.db")).unwrap();
            let indexed: i64 = conn.query_row("SELECT count(*) FROM sqlite_master WHERE type = 'index' AND name = 'piece_words_at'", [], |row| row.get(0)).unwrap();
            assert_eq!(indexed, 1, "the words' index is made");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Every other action in a tainted window loses its words and keeps
        /// what it was (`itm_01MACXARGXH7THYBHXBFM2J4QQ`): a task filed, a
        /// run of another integration, a `tool_run`, a subagent. Its label
        /// is said again from what it is (no category known: its tool's id;
        /// a subagent's: `Agent`), its subagent's latest call goes, its
        /// output on the piece goes; what it was given says the marker in
        /// every string (keys, numbers, an `integration_exec`'s integration
        /// and profile and a `tool_run`'s tool kept), what it returned says
        /// it once, a subagent's steps keep their kind and tool. One before
        /// the taint stays; the integration's own is redacted whole as
        /// before. Memory forgets a label that changed. Again, nothing.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_retention_redaction_scrubs_every_other_actions_words_in_its_window() {
            let dir = scratch("retention-other-actions");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let thread: ThreadId = ids.id(1);
            let (store, _out, _marks) = store(&dir, &node);
            store.taint(&thread, "gws", None, None, 2_000);
            let at = |mut frame: EntryFrame, at: Millis| {
                frame.at = at;
                frame
            };
            let mut agent = called(&thread, 5, "agent", "Agent: find the zephyrine figures", serde_json::json!({ "prompt": "find zephyrine" }), "found zephyrine");
            if let Some(EntryBody::Action { subagent, .. }) = agent.entry.as_mut() {
                *subagent = Some(pill_proto::transcript::SubagentRun {
                    task: "find the zephyrine figures".into(),
                    steps: 1,
                    last: Some("Read \"zephyrine.md\"".into()),
                    children: vec![pill_proto::transcript::SubagentRun { task: "zephyrine child".into(), ..Default::default() }],
                    ..Default::default()
                });
            }
            if let Some(detail) = agent.detail.as_mut() {
                detail.subagent_trace = vec![SubagentTraceItem {
                    subagent_id: None,
                    at: 2_401,
                    kind: SubagentTraceKind::ToolCall,
                    call_id: Some("c1".into()),
                    label: Some("Read \"zephyrine.md\"".into()),
                    tool: Some("Read".into()),
                    text: Some("zephyrine rows".into()),
                    input: Some(serde_json::json!({ "path": "zephyrine.md", "limit": 40 })),
                    is_error: false,
                    status: None,
                    category: None,
                    visibility: None,
                    integration: None,
                }];
            }
            hand(
                &store,
                &node,
                vec![
                    at(called(&thread, 1, "item_file", "Filed task \"plover\"", serde_json::json!({ "title": "plover" }), "itm plover"), 1_500),
                    at(called(&thread, 2, "item_file", "Filed task \"zephyrine budget\"", serde_json::json!({ "title": "zephyrine budget", "body": "zephyrine figures", "priority": 2, "urgent": true }), "filed zephyrine"), 2_100),
                    at(called(&thread, 3, "integration_exec", "Listed buckets", serde_json::json!({ "integration": "aws", "profile": "work", "args": ["s3", "zephyrine"] }), "zephyrine bucket"), 2_200),
                    at(called(&thread, 4, pill_proto::tool_run::TOOL_RUN, "Raised Inbox ask", serde_json::json!({ "name": "ask_raise", "args": { "title": "zephyrine?" } }), "raised"), 2_300),
                    at(agent, 2_400),
                    at(called(&thread, 6, "mcp:gws:search", "Searched zephyrine", serde_json::json!({ "q": "zephyrine" }), "zephyrine body"), 2_500),
                ],
            )
            .await;
            store.flush().await;

            let done = store.redact_retention(order(gws(), RetentionSpan::default())).await.unwrap();
            assert_eq!((done.blocks, done.actions_scrubbed), (1, 4), "its own redacted whole, four others scrubbed: {done:?}");
            let read = store.read(&thread, 0, 50, false).unwrap();
            let action = |seq: u64| match &read.iter().find(|p| p.seq == seq).unwrap().entry {
                Some(EntryBody::Action { label, output, subagent, tool_id, state, .. }) => (label.clone(), output.clone(), subagent.clone(), tool_id.clone(), *state),
                other => panic!("{other:?}"),
            };
            assert_eq!(action(1).0, "Filed task \"plover\"", "before the taint: kept");
            assert_eq!(action(1).1.as_deref(), Some("itm plover"));
            assert_eq!(store.action_detail(&thread, 1).unwrap().unwrap().input, Some(serde_json::json!({ "title": "plover" })));
            let (label, output, _, tool_id, state) = action(2);
            assert_eq!((label.as_str(), output, tool_id.as_deref(), state), ("item_file", None, Some("item_file"), ActionState::Done), "said by its tool alone; its tool and state kept");
            let filed = store.action_detail(&thread, 2).unwrap().unwrap();
            assert_eq!(filed.input, Some(serde_json::json!({ "title": REDACTED_RECORD_TEXT, "body": REDACTED_RECORD_TEXT, "priority": 2, "urgent": true })));
            assert_eq!((filed.output.as_deref(), filed.tool.as_str()), (Some(REDACTED_RECORD_TEXT), "mcp"));
            assert_eq!(action(3).0, "integration_exec", "a label quoting nothing is said again too");
            assert_eq!(store.action_detail(&thread, 3).unwrap().unwrap().input, Some(serde_json::json!({ "integration": "aws", "profile": "work", "args": [REDACTED_RECORD_TEXT, REDACTED_RECORD_TEXT] })), "another integration's run still names it");
            assert_eq!(store.action_detail(&thread, 4).unwrap().unwrap().input, Some(serde_json::json!({ "name": "ask_raise", "args": { "title": REDACTED_RECORD_TEXT } })), "a tool_run still names its tool");
            let (label, _, run, _, _) = action(5);
            let run = run.expect("its subagent's run");
            assert_eq!((label.as_str(), run.task.as_str(), run.last.as_deref(), run.steps), ("Agent", REDACTED_RECORD_TEXT, None, 1));
            assert_eq!(run.children[0].task, REDACTED_RECORD_TEXT);
            let helper = store.action_detail(&thread, 5).unwrap().unwrap();
            let step = &helper.subagent_trace[0];
            assert_eq!((step.label.as_deref(), step.text.as_deref(), step.tool.as_deref(), step.kind, step.call_id.as_deref()), (Some("Read"), Some(REDACTED_RECORD_TEXT), Some("Read"), SubagentTraceKind::ToolCall, Some("c1")));
            assert_eq!(step.input, Some(serde_json::json!({ "path": REDACTED_RECORD_TEXT, "limit": 40 })));
            assert_eq!(action(6).0, REDACTED_ACTION_LABEL, "its own: redacted whole");
            assert!(store.action_detail(&thread, 6).unwrap().is_none());
            store.flush().await;
            let conn = open_for_reading(&dir.join("transcripts.db")).unwrap();
            let said: i64 = conn.query_row("SELECT count(*) FROM said2 WHERE t = (SELECT id FROM thread WHERE thread = ?1) AND key IN ('x2', 'x5')", [thread.as_str()], |row| row.get(0)).unwrap();
            assert_eq!(said, 0, "Memory forgets a label that changed");
            let again = store.redact_retention(order(gws(), RetentionSpan::default())).await.unwrap();
            assert_eq!((again.blocks, again.actions_scrubbed), (0, 0), "again: nothing");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A label that quoted nothing still said what the agent gave
        /// (`itm_01MACXARGXH7THYBHXBFM2J4QQ` P2-1): an unquoted search
        /// pattern, a web query, a model's words for a shell command, a
        /// file's name. Each is said again from its kind alone, never from
        /// what it said; a subagent's latest call goes. Memory had each and
        /// forgets it. Again, nothing changes and nothing more is forgotten.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_retention_redaction_says_each_label_again_from_its_kind_alone() {
            let dir = scratch("retention-structural-labels");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let thread: ThreadId = ids.id(1);
            let (store, _out, _marks) = store(&dir, &node);
            store.taint(&thread, "gws", None, None, 2_000);
            let of = |seq: u64, tool: &str, label: &str, category: Option<ActionCategory>, at: Millis| {
                let mut frame = called(&thread, seq, tool, label, serde_json::json!({ "q": "zephyrine" }), "zephyrine out");
                if let Some(EntryBody::Action { category: kept, .. }) = frame.entry.as_mut() {
                    *kept = category;
                }
                frame.at = at;
                frame
            };
            let mut agent = of(6, "agent", "Agent: zephyrine audit", Some(ActionCategory::Agent), 2_600);
            if let Some(EntryBody::Action { subagent, .. }) = agent.entry.as_mut() {
                *subagent = Some(pill_proto::transcript::SubagentRun { task: "zephyrine audit".into(), last: Some("Searched for zephyrine".into()), ..Default::default() });
            }
            hand(
                &store,
                &node,
                vec![
                    of(1, "search", "Searched for zephyrine", Some(ActionCategory::Search), 2_100),
                    of(2, "web_search", "Searched the web for zephyrine budget", Some(ActionCategory::Web), 2_200),
                    of(3, "exec", "Ran zephyrine report script", Some(ActionCategory::Run), 2_300),
                    of(4, "read_file", "Read zephyrine.md", Some(ActionCategory::Read), 2_400),
                    of(5, "codex weird tool", "Did zephyrine things", None, 2_500),
                    agent,
                    of(7, "board_search", "Searched board for zephyrine", Some(ActionCategory::Board), 2_700),
                    of(8, "recall_search", "Searched Memory for zephyrine", Some(ActionCategory::Memory), 2_800),
                ],
            )
            .await;
            store.flush().await;
            let remembered = || {
                let conn = open_for_reading(&dir.join("transcripts.db")).unwrap();
                conn.query_row("SELECT count(*) FROM said2 WHERE t = (SELECT id FROM thread WHERE thread = ?1) AND kind = 'action'", [thread.as_str()], |row| row.get::<_, i64>(0)).unwrap()
            };
            assert_eq!(remembered(), 8, "Memory had each action");

            let done = store.redact_retention(order(gws(), RetentionSpan::default())).await.unwrap();
            assert_eq!((done.blocks, done.actions_scrubbed), (0, 8), "{done:?}");
            let read = store.read(&thread, 0, 50, false).unwrap();
            let action = |seq: u64| match &read.iter().find(|p| p.seq == seq).unwrap().entry {
                Some(EntryBody::Action { label, subagent, .. }) => (label.clone(), subagent.clone()),
                other => panic!("{other:?}"),
            };
            let said: Vec<String> = (1..=8).map(|seq| action(seq).0).collect();
            assert_eq!(said, ["Searched files", "Searched the web", "Ran a command", "Read a file", "Action", "Agent", "Used board", "Searched Memory"]);
            assert!(said.iter().all(|label| !label.contains("zephyrine")), "{said:?}");
            let run = action(6).1.expect("its run");
            assert_eq!((run.task.as_str(), run.last), (REDACTED_RECORD_TEXT, None));
            store.flush().await;
            assert_eq!(remembered(), 0, "Memory forgets every label said again");
            let again = store.redact_retention(order(gws(), RetentionSpan::default())).await.unwrap();
            assert_eq!((again.actions_scrubbed, again.said_rows), (0, 0), "again: nothing");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// An action's label is said again from what it is alone, never
        /// from what it said: a subagent's `Agent`, a known kind its verb
        /// phrase, any other its tool's id where that is an identifier.
        #[test]
        fn an_actions_label_is_said_from_its_kind_alone() {
            use ActionCategory as C;
            let cases = [
                (Some(C::Read), "Read a file"),
                (Some(C::Edit), "Edited a file"),
                (Some(C::Run), "Ran a command"),
                (Some(C::Search), "Searched files"),
                (Some(C::Web), "Searched the web"),
                (Some(C::Board), "Used board"),
                (Some(C::Wiki), "Used wiki"),
                (Some(C::Task), "Updated task"),
                (Some(C::Thread), "Used thread"),
                (Some(C::Message), "Used messaging"),
                (Some(C::Memory), "Searched Memory"),
                (Some(C::Media), "Used media"),
                (Some(C::Integration), "Used integration"),
                (Some(C::Browser), "Used browser"),
                (Some(C::Agent), "Ran subagent"),
            ];
            for (category, said) in cases {
                assert_eq!(scrubbed_label(false, category, "anything at all"), said, "{category:?}");
            }
            assert_eq!(scrubbed_label(true, Some(C::Read), "agent"), "Agent", "a subagent's start");
            assert_eq!(scrubbed_label(false, None, "item_file"), "item_file");
            assert_eq!(scrubbed_label(false, Some(C::Other), "mcp:gws:search"), "mcp:gws:search");
            assert_eq!(scrubbed_label(false, None, "  "), "Action");
            assert_eq!(scrubbed_label(false, None, "pill: tool_run"), "Action", "a name with a space is no identifier");
            assert_eq!(scrubbed_label(false, Some(C::Other), "Ran zephyrine"), "Action");
            assert_eq!(scrubbed_label(false, None, &"x".repeat(200)), "Action", "too long to be an id");
        }

        /// A node keeps what a call was given as its engine's envelope
        /// (`itm_01MACXARGXH7THYBHXBFM2J4QQ` P2-2): what names the call is
        /// kept, what it carries is scrubbed as the call's own (an
        /// `integration_exec` run's ids, a `tool_run`'s tool, kept), and so
        /// in each step of a subagent's trace; a flat input is as before.
        #[test]
        fn a_nodes_call_envelope_keeps_what_names_the_call_and_loses_what_it_was_given() {
            let r = REDACTED_RECORD_TEXT;
            use serde_json::json as j;
            let scrubbed = |input: serde_json::Value, tool: &str| {
                let mut detail = ActionDetail { input: Some(input), ..ActionDetail::default() };
                scrub_action(&mut detail, tool);
                detail.input.unwrap()
            };
            // An MCP call, direct.
            assert_eq!(
                scrubbed(j!({ "kind": "mcp", "server": "pill", "tool": "item_file", "input": { "title": "zephyrine", "priority": 2 } }), "item_file"),
                j!({ "kind": "mcp", "server": "pill", "tool": "item_file", "input": { "title": r, "priority": 2 } })
            );
            assert_eq!(
                scrubbed(j!({ "kind": "mcp", "server": "pill", "tool": "integration_exec", "input": { "integration": "aws", "profile": "work", "args": ["s3", "zephyrine"] } }), "integration_exec"),
                j!({ "kind": "mcp", "server": "pill", "tool": "integration_exec", "input": { "integration": "aws", "profile": "work", "args": [r, r] } })
            );
            // Through `tool_run` (the node names the action by the tool it ran).
            assert_eq!(
                scrubbed(j!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "item_file", "args": { "title": "zephyrine", "name": "zephyrine" } } }), "item_file"),
                j!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "item_file", "args": { "title": r, "name": r } } })
            );
            assert_eq!(
                scrubbed(j!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "integration_exec", "args": { "integration": "aws", "profile": "work", "args": ["zephyrine"] } } }), "integration_exec"),
                j!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "integration_exec", "args": { "integration": "aws", "profile": "work", "args": [r] } } })
            );
            assert_eq!(
                scrubbed(j!({ "kind": "unknown", "name": "tool_run", "input": { "name": "ask_raise", "arguments": { "title": "zephyrine?" } } }), "ask_raise"),
                j!({ "kind": "unknown", "name": "tool_run", "input": { "name": "ask_raise", "arguments": { "title": r } } })
            );
            // An `unknown` call of another tool: its name kept, its input not.
            assert_eq!(
                scrubbed(j!({ "kind": "unknown", "name": "Agent", "input": { "name": "zephyrine", "prompt": "zephyrine" } }), "agent"),
                j!({ "kind": "unknown", "name": "Agent", "input": { "name": r, "prompt": r } })
            );
            // A command, a file read.
            assert_eq!(scrubbed(j!({ "kind": "exec", "command": "cat zephyrine", "cwd": "/zephyrine" }), "exec"), j!({ "kind": "exec", "command": r, "cwd": r }));
            assert_eq!(scrubbed(j!({ "kind": "readFile", "path": "zephyrine.md" }), "read_file"), j!({ "kind": "readFile", "path": r }));
            // A flat input: as before, its own `kind` data.
            assert_eq!(scrubbed(j!({ "kind": "zephyrine", "integration": "aws", "q": "zephyrine" }), "integration_exec"), j!({ "kind": r, "integration": "aws", "q": r }));
            assert_eq!(
                scrubbed(j!({ "name": "integration_exec", "args": { "integration": "aws", "args": ["zephyrine"] } }), pill_proto::tool_run::TOOL_RUN),
                j!({ "name": "integration_exec", "args": { "integration": "aws", "args": [r] } })
            );
            // A subagent's steps: envelopes too, their labels said again.
            let step = |tool: &str, category: Option<ActionCategory>, input: serde_json::Value| SubagentTraceItem {
                subagent_id: None,
                at: 1,
                kind: SubagentTraceKind::ToolCall,
                call_id: Some("c".into()),
                label: Some("Searched for zephyrine".into()),
                tool: Some(tool.into()),
                text: None,
                input: Some(input),
                is_error: false,
                status: None,
                category,
                visibility: None,
                integration: None,
            };
            let mut detail = ActionDetail {
                subagent_trace: vec![
                    step("pill: tool_run", Some(ActionCategory::Task), j!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "integration_exec", "args": { "integration": "aws", "args": ["zephyrine"] } } })),
                    step("search", Some(ActionCategory::Search), j!({ "kind": "search", "pattern": "zephyrine" })),
                    step("unknown", None, j!({ "kind": "unknown", "name": "tool_run", "input": { "name": "item_file", "args": { "title": "zephyrine" } } })),
                ],
                ..ActionDetail::default()
            };
            assert!(scrub_action(&mut detail, "agent"));
            let trace = &detail.subagent_trace;
            assert_eq!(trace.iter().map(|item| item.label.clone().unwrap()).collect::<Vec<_>>(), ["Updated task", "Searched files", "Action"]);
            assert_eq!(trace[0].input, Some(j!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "integration_exec", "args": { "integration": "aws", "args": [r] } } })));
            assert_eq!(trace[1].input, Some(j!({ "kind": "search", "pattern": r })));
            assert_eq!(trace[2].input, Some(j!({ "kind": "unknown", "name": "tool_run", "input": { "name": "item_file", "args": { "title": r } } })));
            assert!(!scrub_action(&mut detail, "agent"), "again: nothing");
        }

        /// A name kept as what was called is kept only where it is a name
        /// alone (`itm_01MACXARGXH7THYBHXBFM2J4QQ` P2-A): Claude's subagent
        /// spawn (`Agent: <its task>`) keeps `Agent`, a harness's title
        /// (`Running the … tests`) goes, a `tool_run` name with its
        /// arguments written in keeps the tool's name alone, a `server` or
        /// `tool` that is words goes; so in what an action was given and in
        /// each step of a subagent's trace. Again, nothing changes.
        #[test]
        fn a_kept_name_that_is_words_loses_them() {
            use serde_json::json as j;
            let r = REDACTED_RECORD_TEXT;
            let spawn = j!({ "kind": "unknown", "name": "Agent: zephyrine audit", "input": { "description": "zephyrine audit", "prompt": "find zephyrine", "subagent_type": "general-purpose" } });
            let spawned = j!({ "kind": "unknown", "name": "Agent", "input": { "description": r, "prompt": r, "subagent_type": r } });
            let titled = j!({ "kind": "unknown", "name": "Running the zephyrine tests", "input": { "command": "cargo test zephyrine" } });
            let untitled = j!({ "kind": "unknown", "name": r, "input": { "command": r } });
            let written = j!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "item_file\", \"args\": {\"title\": \"zephyrine\"}" } });
            let unwritten = j!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "item_file" } });
            let flat_written = j!({ "name": "item_file\" {\"title\": \"zephyrine\"}", "args": {} });
            let flat_unwritten = j!({ "name": "item_file", "args": {} });
            let wordy = j!({ "kind": "mcp", "server": "zephyrine mail", "tool": "find zephyrine", "input": {} });
            let unwordy = j!({ "kind": "mcp", "server": r, "tool": r, "input": {} });
            let task = j!({ "kind": "unknown", "name": "Task:zephyrine", "input": {} });
            let tasked = j!({ "kind": "unknown", "name": "Task", "input": {} });
            let cases = [(spawn, spawned, "agent"), (titled, untitled, "unknown"), (written, unwritten, "item_file"), (flat_written, flat_unwritten, pill_proto::tool_run::TOOL_RUN), (wordy, unwordy, "mcp:x:y"), (task, tasked, "agent")];
            for (given, kept, tool) in cases {
                let mut detail = ActionDetail { input: Some(given.clone()), ..ActionDetail::default() };
                assert!(scrub_action(&mut detail, tool), "{given}");
                assert_eq!(detail.input.as_ref(), Some(&kept), "{given}");
                assert!(!scrub_action(&mut detail, tool), "again: nothing: {given}");
                assert_eq!(detail.input.as_ref(), Some(&kept));
                let trace_tool = if tool == pill_proto::tool_run::TOOL_RUN { "pill: tool_run" } else { "unknown" };
                let mut traced = ActionDetail {
                    subagent_trace: vec![SubagentTraceItem {
                        subagent_id: None,
                        at: 1,
                        kind: SubagentTraceKind::ToolCall,
                        call_id: Some("c".into()),
                        label: None,
                        tool: Some(trace_tool.into()),
                        text: None,
                        input: Some(given.clone()),
                        is_error: false,
                        status: None,
                        category: None,
                        visibility: None,
                        integration: None,
                    }],
                    ..ActionDetail::default()
                };
                assert!(scrub_action(&mut traced, "agent"), "a step: {given}");
                assert_eq!(traced.subagent_trace[0].input.as_ref(), Some(&kept), "a step: {given}");
                assert!(!scrub_action(&mut traced, "agent"), "a step again: nothing: {given}");
                assert!(!kept.to_string().contains("zephyrine"), "{kept}");
            }
        }

        /// Only what names a call is kept of its name
        /// (`itm_01MAEZQKJWM04HRSFKSART036F`): an `unknown` call's title
        /// that opens with a word, a colon or a quote after it, goes whole; a
        /// `tool_run`'s name written with more in it keeps a tool the hub
        /// serves, never another word; `tool_run` by any spelling still says
        /// so, and what it ran is kept under it. Again, nothing changes.
        #[test]
        fn a_kept_name_is_never_a_word_from_a_title() {
            use serde_json::json as j;
            let r = REDACTED_RECORD_TEXT;
            let unknown = |name: &str| j!({ "kind": "unknown", "name": name, "input": {} });
            let run = |name: &str| j!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": name, "args": {} } });
            let ran = |args: serde_json::Value| j!({ "name": "integration_exec", "args": { "integration": "aws", "profile": "work", "args": args } });
            let mut cases = vec![
                // A harness's title of a call: its first word may be data.
                (unknown("zephyrine_q3: summarize"), unknown(r)),
                (unknown("zephyrine_q3 \"audit\""), unknown(r)),
                (unknown("zephyrine_q3's notes"), unknown(r)),
                (unknown("zephyrine_q3\", \"args\": {}"), unknown(r)),
                (unknown("Agents: zephyrine_q3"), unknown(r)),
                (unknown("Agent: zephyrine_q3"), unknown("Agent")),
                (unknown("Task:zephyrine_q3"), unknown("Task")),
                // A tool_run's name with its arguments written in.
                (run("item_file\", \"args\": {\"title\": \"zephyrine_q3\"}"), run("item_file")),
                (run("record_rows','arguments':{'q':'zephyrine_q3'}"), run("record_rows")),
                (run("pill:item_file\", \"args\": {\"title\": \"zephyrine_q3\"}"), run("item_file")),
                (run("pill:item_file"), run("item_file")),
                (run("zephyrine_q3\" secret"), run(r)),
                (run("zephyrine_q3: secret"), run(r)),
                (run("item_file: zephyrine_q3"), run(r)),
                (run("pill:zephyrine_q3"), run(r)),
            ];
            // Words that end as `tool_run` does are no call of it: what is
            // under them is data, its `name` too.
            let given = |word: &str| j!({ "name": word, "args": { "name": word } });
            let gone = given(r);
            for (title, kept) in [("zephyrine_q3: tool_run", r), ("Agent: tool_run", "Agent"), ("Run tool_run", r), ("Running zephyrine_q3: tool_run", r), ("zephyrine_q3: pill: tool_run", r)] {
                cases.push((j!({ "kind": "unknown", "name": title, "input": given("zephyrine_secret") }), j!({ "kind": "unknown", "name": kept, "input": gone })));
            }
            cases.push((
                j!({ "kind": "mcp", "server": "slack", "tool": "zephyrine: tool_run", "input": given("zephyrine_channel") }),
                j!({ "kind": "mcp", "server": "slack", "tool": r, "input": gone }),
            ));
            // Another server's `call_tool` is no `tool_run`: a one-word `name`
            // it was given is data.
            for tool in ["call_tool", "tool_run"] {
                cases.push((
                    j!({ "kind": "mcp", "server": "slack", "tool": tool, "input": given("zephyrine_token") }),
                    j!({ "kind": "mcp", "server": "slack", "tool": tool, "input": gone }),
                ));
            }
            cases.push((
                j!({ "kind": "unknown", "name": "tool_run", "input": { "name": "zephyrine_q3: tool_run", "args": { "name": "zephyrine_arg" } } }),
                j!({ "kind": "unknown", "name": "tool_run", "input": gone }),
            ));
            for spelled in ["pill:tool_run", "pill:call_tool", "mcp__pill__tool_run", "pill.tool_run", "pill: tool_run", "Running tool_run", "Calling mcp_pill_tool_run", "Run pill_tool_run"] {
                cases.push((
                    j!({ "kind": "unknown", "name": spelled, "input": ran(j!(["zephyrine_q3"])) }),
                    j!({ "kind": "unknown", "name": "tool_run", "input": ran(j!([r])) }),
                ));
                cases.push((
                    j!({ "kind": "unknown", "name": "tool_run", "input": { "name": spelled, "args": ran(j!(["zephyrine_q3"])) } }),
                    j!({ "kind": "unknown", "name": "tool_run", "input": { "name": "tool_run", "args": ran(j!([r])) } }),
                ));
            }
            // An MCP call's tool so named: a word with a space is no id.
            cases.push((
                j!({ "kind": "mcp", "server": "pill", "tool": "pill: tool_run", "input": ran(j!(["zephyrine_q3"])) }),
                j!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": ran(j!([r])) }),
            ));
            // `tool_run` written into its own name still runs what is under it.
            cases.push((
                j!({ "kind": "unknown", "name": "tool_run", "input": { "name": "tool_run\", \"zephyrine_q3\"", "args": ran(j!(["zephyrine_q3"])) } }),
                j!({ "kind": "unknown", "name": "tool_run", "input": { "name": "tool_run", "args": ran(j!([r])) } }),
            ));
            for (given, kept) in cases {
                let mut input = given.clone();
                assert!(scrub_input(&mut input, false), "{given}");
                assert_eq!(input, kept, "{given}");
                assert!(!scrub_input(&mut input, false), "again: nothing: {given}");
                assert!(!input.to_string().contains("zephyrine"), "{input}");
            }
            for bare in ["Read", "mcp__gws__search", "tool_run"] {
                let mut input = unknown(bare);
                assert!(!scrub_input(&mut input, false), "a name alone stays: {bare}");
            }
        }

        /// Another integration's run through `pill:tool_run`, scrubbed in a
        /// tainted window, still names it: a second pass (a purge's
        /// reconcile) changes nothing, and that one's own purge finds it.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_prefixed_tool_run_scrubbed_twice_is_still_found_by_its_own_purge() {
            let dir = scratch("retention-prefixed-run");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let thread: ThreadId = ids.id(1);
            let (store, _out, _marks) = store(&dir, &node);
            store.taint(&thread, "gws", None, None, 1_000);
            let given = |name: &str, word: &str| serde_json::json!({ "kind": "unknown", "name": name, "input": { "name": "integration_exec", "args": { "integration": "aws", "profile": "work", "args": [word] } } });
            hand(&store, &node, vec![EntryFrame { at: 2_000, ..called(&thread, 1, pill_proto::tool_run::TOOL_RUN, "Ran zephyrine", given("pill:tool_run", "zephyrine"), "zephyrine") }]).await;
            store.flush().await;
            let done = store.redact_retention(order(gws(), RetentionSpan::default())).await.unwrap();
            assert_eq!((done.blocks, done.actions_scrubbed), (0, 1), "{done:?}");
            for pass in ["scrubbed", "reconciled"] {
                assert_eq!(store.action_detail(&thread, 1).unwrap().unwrap().input, Some(given("tool_run", REDACTED_RECORD_TEXT)), "{pass}");
                let again = store.redact_retention(order(gws(), RetentionSpan::default())).await.unwrap();
                assert_eq!((again.blocks, again.actions_scrubbed), (0, 0), "{pass}, again: nothing");
            }
            let done = store.redact_retention(whole("aws")).await.unwrap();
            assert_eq!(done.blocks, 1, "its own purge finds it: {done:?}");
            assert_eq!(settled_labels(&store, &thread), [REDACTED_ACTION_LABEL]);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A title with no space in it, kept as an action's tool id by a node
        /// from before, goes with its words: from its id, its label, its Code
        /// Mode steps and Memory. So it does from an action redacted whole. A
        /// server's tool keeps its id, however it is spelled. Again, nothing.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_title_kept_as_a_tools_id_goes_with_its_words() {
            use pill_proto::transcript::CodeModeStepSummary;
            use pill_proto::wire::CodeModeCallDetail;
            let dir = scratch("retention-title-id");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let thread: ThreadId = ids.id(1);
            let (store, _out, _marks) = store(&dir, &node);
            store.taint(&thread, "gws", None, None, 1_000);
            let title = "zephyrine_q3:summarize";
            let mut code = EntryFrame { at: 2_200, ..called(&thread, 3, "codemode", "Ran code", serde_json::json!({ "kind": "unknown", "name": "codemode", "input": { "code": "x()" } }), "ok") };
            if let Some(EntryBody::Action { inner_tools, inner_calls, .. }) = code.entry.as_mut() {
                *inner_tools = vec![title.into(), "read".into()];
                *inner_calls = vec![CodeModeStepSummary { id: "s1".into(), tool_id: title.into(), label: title.into(), ..Default::default() }];
            }
            code.detail = Some(ActionDetail { code_mode_calls: vec![CodeModeCallDetail { id: "s1".into(), tool_id: title.into(), label: title.into(), ..Default::default() }], ..code.detail.take().unwrap_or_default() });
            let mut redacted = EntryFrame { at: 2_300, ..called(&thread, 4, title, REDACTED_ACTION_LABEL, serde_json::json!({}), "") };
            if let Some(EntryBody::Action { output, .. }) = redacted.entry.as_mut() {
                *output = None;
            }
            hand(
                &store,
                &node,
                vec![
                    EntryFrame { at: 2_000, ..called(&thread, 1, title, title, serde_json::json!({ "kind": "unknown", "name": title, "input": {} }), "zephyrine") },
                    EntryFrame { at: 2_100, ..called(&thread, 2, "mcp:aws:logs/zephyr", "Used logs", serde_json::json!({}), "ok") },
                    code,
                    redacted,
                ],
            )
            .await;
            store.flush().await;
            let remembered = || {
                let conn = open_for_reading(&dir.join("transcripts.db")).unwrap();
                conn.query_row("SELECT count(*) FROM said2 WHERE t = (SELECT id FROM thread WHERE thread = ?1) AND kind = 'action'", [thread.as_str()], |row| row.get::<_, i64>(0)).unwrap()
            };
            assert!(remembered() > 0, "Memory had them");
            store.redact_retention(order(gws(), RetentionSpan::default())).await.unwrap();
            store.flush().await;
            assert_eq!(remembered(), 0, "Memory forgets each");
            let entries = || -> Vec<EntryBody> { store.read(&thread, 0, 50, false).unwrap().iter().filter_map(|p| p.entry.clone()).collect() };
            assert!(!serde_json::to_string(&entries()).unwrap().contains("zephyrine"), "{:?}", entries());
            let kept: Vec<Option<String>> = entries().iter().map(|entry| if let EntryBody::Action { tool_id, .. } = entry { tool_id.clone() } else { None }).collect();
            assert_eq!(kept, [Some("unknown".into()), Some("mcp:aws:logs/zephyr".into()), Some("codemode".into()), Some("unknown".into())]);
            assert_eq!(settled_labels(&store, &thread), ["Action", "Action", "codemode", REDACTED_ACTION_LABEL], "a title's says no more than that");
            assert!(!serde_json::to_string(&store.action_detail(&thread, 3).unwrap()).unwrap().contains("zephyrine"));
            let again = store.redact_retention(order(gws(), RetentionSpan::default())).await.unwrap();
            assert_eq!((again.blocks, again.actions_scrubbed), (0, 0), "again: nothing");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A tool's id keeps what another purge reads of it and none of a
        /// title's words: a tool the hub serves by its own name, a server's
        /// tool by one word however spelled, else its server alone.
        #[test]
        fn a_scrubbed_tools_id_keeps_its_server_and_no_words() {
            let long = format!("mcp:gws:{}", "z".repeat(129));
            for (id, kept) in [
                ("read_file", "read_file"),
                ("mcp:aws:logs/zephyr", "mcp:aws:logs/zephyr"),
                ("mcp__aws__logs/zephyr", "mcp__aws__logs/zephyr"),
                ("pill:tool_run", "pill:tool_run"),
                ("pill: tool_run", "tool_run"),
                ("pill:call_tool", "tool_run"),
                ("Running tool_run", "tool_run"),
                ("Running integration_exec", "integration_exec"),
                ("mcp:gws:Read Q3 Payroll.pdf", "mcp:gws:unknown"),
                ("mcp__gws__Read Q3 Payroll.pdf", "mcp__gws__unknown"),
                ("mcp:gws:Q3\tPayroll", "mcp:gws:unknown"),
                (long.as_str(), "mcp:gws:unknown"),
                ("mcp:gws:", "mcp:gws:unknown"),
                ("mcp:zephyrine secrets", "unknown"),
                ("mcp:zephyrine secrets:read", "unknown"),
                ("mcp__zephyrine secrets__read", "unknown"),
                ("mcp:", "unknown"),
                ("zephyrine:notes", "unknown"),
            ] {
                let mut now = id.to_owned();
                assert_eq!((scrub_tool_id(&mut now), now.as_str()), (id != kept, kept), "{id}");
                assert!(!scrub_tool_id(&mut now), "again: nothing: {id}");
            }
        }

        /// What names a call of another integration's is still read after a
        /// scrub, by whatever spelling a harness or a node from before gave
        /// it: a Code Mode step's raw `tool_run` arguments, an `unknown`
        /// step's title, an MCP call's prefixed tool, a server's tool run
        /// through `tool_run`.
        #[test]
        fn a_scrubbed_call_is_still_found_by_its_own_integrations_purge() {
            use pill_proto::wire::CodeModeCallDetail;
            use serde_json::json as j;
            let matcher = whole("aws").matcher;
            let exec = || j!({ "integration": "aws", "profile": "work", "args": ["zephyrine"] });
            let ran = || j!({ "name": "integration_exec", "args": exec() });
            let mut calls = Vec::new();
            for id in ["tool_run", "pill:tool_run", "pill: tool_run", "pill:call_tool", "Running tool_run", "Run pill: tool_run"] {
                calls.push((id, ran()));
            }
            for id in ["integration_exec", "Running integration_exec", "pill: integration_exec"] {
                calls.push((id, exec()));
            }
            for name in ["Running integration_exec", "pill: integration_exec", "pill:integration_exec", "Run mcp_pill_integration_exec", "Running pill: integration_exec"] {
                calls.push(("unknown", j!({ "kind": "unknown", "name": name, "input": exec() })));
                calls.push(("unknown", j!({ "kind": "mcp", "server": "pill", "tool": name, "input": exec() })));
            }
            calls.push(("unknown", j!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "mcp:aws:logs", "args": { "q": "zephyrine" } } })));
            for (id, input) in calls {
                assert!(matcher(id, Some(&input)), "before: {id}: {input}");
                let call = CodeModeCallDetail { id: "s1".into(), tool_id: id.into(), label: "zephyrine".into(), input: Some(input.clone()), ..Default::default() };
                let mut detail = ActionDetail { code_mode_calls: vec![call], ..ActionDetail::default() };
                assert!(scrub_action(&mut detail, "codemode"));
                assert!(!scrub_action(&mut detail, "codemode"), "again: nothing: {id}: {input}");
                let now = &detail.code_mode_calls[0];
                assert!(matcher(&now.tool_id, now.input.as_ref()), "after: {id}: {now:?}");
                assert!(!serde_json::to_string(&detail).unwrap().contains("zephyrine"), "{detail:?}");
                // An action's own, whose tool is read as it was called.
                let mut own = ActionDetail { input: Some(input), ..ActionDetail::default() };
                assert!(scrub_action(&mut own, id));
                assert!(matcher(&now.tool_id, own.input.as_ref()), "an action's: {id}: {own:?}");
            }
        }

        /// A step a node from before cut whole to words, or kept nothing of,
        /// is found by the integration kept beside it when the whole
        /// integration is let go of; never by another's, nor by one
        /// profile's (it names none), nor where what it was given can still
        /// be read, nor a shell command that ran its program.
        #[test]
        fn a_step_with_nothing_to_read_is_taken_by_the_integration_beside_it() {
            let whole = RetentionScope { integration_id: "gws".into(), profile_id: None, include_bare: true };
            let one = RetentionScope { profile_id: Some("ipr_work".into()), ..whole.clone() };
            let words = serde_json::json!("{\"kind\":\"mcp\",\"server\":\"pill\"\u{2026}");
            let scrubbed = serde_json::json!(REDACTED_RECORD_TEXT);
            for input in [None, Some(&words), Some(&scrubbed)] {
                for tool in ["integration_exec", "pill: tool_run", "unknown"] {
                    assert!(whole.takes_unread(tool, input, Some("gws")), "{tool}: {input:?}");
                    assert!(!whole.takes_unread(tool, input, Some("github")) && !whole.takes_unread(tool, input, None), "{tool}: {input:?}");
                    assert!(!one.takes_unread(tool, input, Some("gws")), "{tool}: {input:?}");
                }
                for tool in ["exec", "integration_request_access", "pill: integration_request_access", "pill:integration_request_access", "mcp__pill__integration_request_access", "Running integration_request_access"] {
                    assert!(!whole.takes_unread(tool, input, Some("gws")), "{tool}: {input:?}");
                }
            }
            // An envelope that no longer says what it called.
            let run = |given: serde_json::Value| serde_json::json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": given });
            let cut = run(serde_json::json!({ "name": "integration_exec\", \"args\": {\"integration\": \"g\u{2026}" }));
            let nameless = serde_json::json!({ "kind": "unknown", "name": REDACTED_RECORD_TEXT, "input": {} });
            for input in [&cut, &nameless] {
                assert!(whole.takes_unread("pill: tool_run", Some(input), Some("gws")), "{input}");
                assert!(!whole.takes_unread("pill: tool_run", Some(input), Some("github")) && !one.takes_unread("pill: tool_run", Some(input), Some("gws")), "{input}");
            }
            let read = run(serde_json::json!({ "name": "integration_request_access", "args": { "integration": "gws" } }));
            let theirs = serde_json::json!({ "kind": "mcp", "server": "slack", "tool": "call_tool", "input": {} });
            assert!(!whole.takes_unread("pill: tool_run", Some(&read), Some("gws")) && !whole.takes_unread("slack: call_tool", Some(&theirs), Some("gws")));
            assert!(!whole.takes_unread("pill: tool_run", Some(&serde_json::json!({ "kind": "mcp" })), Some("gws")), "read, it says for itself");
        }

        /// So a purge redacts whole a subagent's and a Code Mode call so kept.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_purge_takes_a_call_whose_cut_step_names_its_integration() {
            use pill_proto::wire::CodeModeCallDetail;
            let dir = scratch("retention-cut-steps");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let thread: ThreadId = ids.id(1);
            let (store, _out, _marks) = store(&dir, &node);
            let cut = || Some(serde_json::json!("{\"kind\":\"mcp\",\"server\":\"pill\",\"tool\":\"tool_run\"\u{2026}"));
            let traced = |integration: &str| SubagentTraceItem {
                subagent_id: None,
                at: 2_000,
                kind: SubagentTraceKind::ToolCall,
                call_id: Some("c".into()),
                label: Some("Listed files".into()),
                tool: Some("pill: tool_run".into()),
                text: None,
                input: cut(),
                is_error: false,
                status: None,
                category: None,
                visibility: None,
                integration: Some(integration.into()),
            };
            let agent = |seq: u64, integration: &str| {
                let mut frame = EntryFrame { at: 2_000, ..called(&thread, seq, "agent", "Agent: look", serde_json::json!({ "kind": "unknown", "name": "Agent: look", "input": {} }), "found") };
                if let Some(EntryBody::Action { subagent, .. }) = frame.entry.as_mut() {
                    *subagent = Some(pill_proto::transcript::SubagentRun { task: "look".into(), ..Default::default() });
                }
                frame.detail = Some(ActionDetail { subagent_trace: vec![traced(integration)], ..frame.detail.take().unwrap_or_default() });
                frame
            };
            let mut code = EntryFrame { at: 2_000, ..called(&thread, 3, "codemode", "Ran code", serde_json::json!({ "kind": "unknown", "name": "codemode", "input": { "code": "x()" } }), "ok") };
            code.detail = Some(ActionDetail {
                code_mode_calls: vec![CodeModeCallDetail { id: "s1".into(), tool_id: "integration_exec".into(), label: "Listed files".into(), input: cut(), integration: Some("gws".into()), ..Default::default() }],
                ..code.detail.take().unwrap_or_default()
            });
            hand(&store, &node, vec![agent(1, "gws"), agent(2, "github"), code]).await;
            store.flush().await;
            let done = store.redact_retention(whole("gws")).await.unwrap();
            assert_eq!(done.blocks, 2, "{done:?}");
            assert!(store.action_detail(&thread, 1).unwrap().is_none() && store.action_detail(&thread, 3).unwrap().is_none());
            assert!(store.action_detail(&thread, 2).unwrap().is_some(), "another integration's stays");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Whether a sweep could take anything is told by an action old
        /// enough, or by any thread kept as having called an integration, its
        /// session cleared since or not; never by words, or a younger action.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_sweep_could_take_something_only_of_an_old_action_or_a_thread_that_called_one() {
            let dir = scratch("retention-could-take");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let thread: ThreadId = ids.id(1);
            let (store, _out, _marks) = store(&dir, &node);
            assert_eq!(store.retention_could_take(i64::MAX), Ok(false), "nothing kept");
            let action = EntryFrame { at: 2_000, ..called(&thread, 1, "board_read", "Read the board", serde_json::json!({}), "ok") };
            hand(&store, &node, vec![action]).await;
            store.flush().await;
            assert_eq!((store.retention_could_take(1_999), store.retention_could_take(2_000)), (Ok(false), Ok(true)), "at the cut-off, as the sweep reads it");
            store.taint(&thread, "gws", None, None, 3_000);
            assert_eq!(store.retention_could_take(0), Ok(true), "called one: whenever");
            store.session_cleared(&thread, 4_000, false);
            assert!(!store.tainted(&thread));
            assert_eq!(store.retention_could_take(0), Ok(true), "its history too");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A purge of the whole integration `id`, by its own matcher.
        fn whole(id: &str) -> RetentionOrder {
            let mut entry = crate::integrations::catalog().iter().next().expect("a built-in").clone();
            entry.id = id.into();
            let matcher = crate::retention::Matcher::new(&entry, None, true, &crate::integrations::Catalog::of([entry.clone()])).into_match();
            RetentionOrder { scope: RetentionScope { integration_id: id.into(), profile_id: None, include_bare: true }, ..order(matcher, RetentionSpan::default()) }
        }

        /// A Code Mode call in a tainted window loses its steps' words, on
        /// its entry and whole beside it (`itm_01MAKQFJR3E9Q4YDY7YKQHZ6EW`):
        /// each label said again from what it is, its file gone, what it was
        /// given, returned and failed with scrubbed. What it was (its tool,
        /// kind, how it went, how long) stays, so another integration's
        /// purge still finds a step of it. One redacted whole before its
        /// steps were loses theirs and still says so. Again, nothing.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_retention_redaction_scrubs_a_code_mode_calls_steps_in_its_window() {
            use pill_proto::transcript::CodeModeStepSummary;
            use pill_proto::wire::CodeModeCallDetail;
            let dir = scratch("retention-code-mode-steps");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let thread: ThreadId = ids.id(1);
            let (store, _out, _marks) = store(&dir, &node);
            store.taint(&thread, "gws", None, None, 1_000);
            let step = |id: &str, tool: &str, category: Option<ActionCategory>, path: Option<&str>| CodeModeStepSummary {
                id: id.into(),
                tool_id: tool.into(),
                label: "Did zephyrine things".into(),
                category,
                ok: Some(true),
                duration_ms: Some(12),
                path: path.map(str::to_owned),
                visibility: None,
                integration: None,
                created_entities: vec!["itm_made".into()],
                started_at: Some(2_001),
            };
            let steps = vec![step("s1", "read", Some(ActionCategory::Read), Some("zephyrine.md")), step("s2", "integration_exec", None, None)];
            let whole_step = |summary: &CodeModeStepSummary, input: serde_json::Value, output: Option<&str>, error: Option<&str>| CodeModeCallDetail {
                id: summary.id.clone(),
                tool_id: summary.tool_id.clone(),
                label: summary.label.clone(),
                category: summary.category,
                ok: summary.ok,
                duration_ms: summary.duration_ms,
                path: summary.path.clone(),
                integration: None,
                input: Some(input),
                output: output.map(str::to_owned),
                error: error.map(str::to_owned),
            };
            let calls = vec![
                whole_step(&steps[0], serde_json::json!({ "kind": "readFile", "path": "zephyrine.md" }), Some("zephyrine rows"), None),
                whole_step(&steps[1], serde_json::json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "integration_exec", "args": { "integration": "aws", "args": ["zephyrine"] } } }), None, Some("no zephyrine")),
            ];
            let with_steps = |seq: u64, label: &str, detail: Option<Vec<CodeModeCallDetail>>| {
                let mut frame = EntryFrame { at: 2_000, ..called(&thread, seq, "codemode", label, serde_json::json!({ "kind": "unknown", "name": "codemode", "input": { "code": "zephyrine()" } }), "zephyrine") };
                if let Some(EntryBody::Action { output, inner_calls, .. }) = frame.entry.as_mut() {
                    (*output, *inner_calls) = (None, steps.clone());
                }
                frame.detail = detail.map(|calls| ActionDetail { code_mode_calls: calls, ..frame.detail.take().unwrap_or_default() });
                frame
            };
            hand(&store, &node, vec![with_steps(1, "Ran zephyrine code", Some(calls)), with_steps(2, REDACTED_ACTION_LABEL, None)]).await;
            store.flush().await;

            let done = store.redact_retention(order(gws(), RetentionSpan::default())).await.unwrap();
            assert_eq!((done.blocks, done.actions_scrubbed), (0, 2), "{done:?}");
            let entries = || -> Vec<EntryBody> { store.read(&thread, 0, 50, false).unwrap().iter().filter_map(|p| p.entry.clone()).collect() };
            assert!(!serde_json::to_string(&entries()).unwrap().contains("zephyrine"), "{:?}", entries());
            let detail = store.action_detail(&thread, 1).unwrap().unwrap();
            assert!(!serde_json::to_string(&detail).unwrap().contains("zephyrine"), "{detail:?}");
            for (entry, said) in entries().iter().zip(["codemode", REDACTED_ACTION_LABEL]) {
                let EntryBody::Action { label, inner_calls, .. } = entry else { panic!("{entry:?}") };
                assert_eq!(label, said);
                let kept: Vec<CodeModeStepSummary> = steps.iter().zip(["Read a file", "integration_exec"]).map(|(step, label)| CodeModeStepSummary { label: label.into(), path: None, ..step.clone() }).collect();
                assert_eq!(inner_calls, &kept, "each step keeps what it was");
            }
            let r = REDACTED_RECORD_TEXT;
            let [read, exec] = detail.code_mode_calls.as_slice() else { panic!("{detail:?}") };
            assert_eq!((read.label.as_str(), read.path.as_deref(), read.output.as_deref(), read.error.as_deref()), ("Read a file", None, Some(r), None));
            assert_eq!(read.input, Some(serde_json::json!({ "kind": "readFile", "path": r })));
            assert_eq!((exec.label.as_str(), exec.output.as_deref(), exec.error.as_deref(), exec.ok, exec.duration_ms), ("integration_exec", None, Some(r), Some(true), Some(12)));
            assert_eq!(exec.input, Some(serde_json::json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "integration_exec", "args": { "integration": "aws", "args": [r] } } })));
            let again = store.redact_retention(order(gws(), RetentionSpan::default())).await.unwrap();
            assert_eq!((again.blocks, again.actions_scrubbed), (0, 0), "again: nothing");

            let done = store.redact_retention(whole("aws")).await.unwrap();
            assert_eq!(done.blocks, 1, "a step of it is still another's: {done:?}");
            assert_eq!(settled_labels(&store, &thread), [REDACTED_ACTION_LABEL; 2]);
            assert!(store.action_detail(&thread, 1).unwrap().is_none());
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A matched call leaves its thread's window open and its session
        /// owed, though its taint was cleared after it and that history is
        /// not pruned: a fork holds its source's history though its own
        /// session was never cleared and was given the copied call, and a
        /// thread's next session may be given it again from the transcript.
        /// So what came after the clear is scrubbed in both. Again, nothing
        /// more, and both are still owed.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_matched_call_before_a_clear_still_owes_its_thread_and_its_fork_a_purge() {
            let dir = scratch("retention-cleared-fork");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (source, fork): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
            let (store, _out, _marks) = store(&dir, &node);
            store.taint(&source, "gws", None, None, 2_000);
            hand(
                &store,
                &node,
                vec![
                    EntryFrame { at: 1_000, ..text(&source, 1, 1, false, "plover before") },
                    EntryFrame { at: 2_000, ..called(&source, 2, "mcp:gws:search", "Searched zephyrine", serde_json::json!({ "q": "zephyrine" }), "zephyrine body") },
                    EntryFrame { at: 2_100, ..text(&source, 3, 3, false, "zephyrine said") },
                ],
            )
            .await;
            store.session_cleared(&source, 3_000, false);
            store.flush().await;
            assert_eq!(store.fork_copy(&source, &fork, &[], 1, None).await.unwrap().pieces, 3);
            for thread in [&source, &fork] {
                hand(
                    &store,
                    &node,
                    vec![
                        EntryFrame { at: 3_500, ..text(thread, 4, 4, false, "zephyrine said again") },
                        EntryFrame { at: 3_600, ..called(thread, 5, "item_file", "Filed zephyrine", serde_json::json!({ "title": "zephyrine" }), "zephyrine") },
                    ],
                )
                .await;
            }
            store.flush().await;
            let scope = RetentionScope { integration_id: "gws".into(), profile_id: None, include_bare: true };
            for thread in [&source, &fork] {
                assert!(!store.tainted(thread) && !store.session_purge_owed(thread), "the premise: history alone");
                let window = store.tainted_threads(&scope, None).into_iter().find(|t| &t.thread == thread).map(|t| (t.first_at, t.last_at));
                assert_eq!(window, Some((2_000, Some(3_000))), "the premise: not pruned");
            }

            let done = store.redact_retention(order(gws(), RetentionSpan::default())).await.unwrap();
            assert_eq!((done.blocks, done.actions_scrubbed), (2, 2), "{done:?}");
            for thread in [&source, &fork] {
                assert_eq!(done.purge.iter().find(|t| &t.thread == thread).map(|t| (t.first_at, t.last_at)), Some((2_000, None)), "{done:?}");
                assert!(store.session_purge_owed(thread), "its session may have been given the call");
                let read = store.read(thread, 0, 50, false).unwrap();
                let words: Vec<&str> = read
                    .iter()
                    .filter_map(|p| match &p.entry {
                        Some(EntryBody::Text { text }) => Some(text.as_str()),
                        Some(EntryBody::Action { label, .. }) => Some(label.as_str()),
                        _ => None,
                    })
                    .collect();
                assert_eq!(words, ["plover before", REDACTED_ACTION_LABEL, REDACTED_RECORD_TEXT, REDACTED_RECORD_TEXT, "item_file"]);
                assert_eq!(store.action_detail(thread, 5).unwrap().unwrap().input, Some(serde_json::json!({ "title": REDACTED_RECORD_TEXT })));
            }
            let again = store.redact_retention(order(gws(), RetentionSpan::default())).await.unwrap();
            assert_eq!((again.blocks, again.actions_scrubbed, again.texts), (0, 0, 0), "again: nothing");
            assert!(store.session_purge_owed(&source) && store.session_purge_owed(&fork), "still owed until each is cleared");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A sweep takes the words said by its cut-off alone.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_retention_sweep_takes_the_words_said_by_its_cut_off() {
            let dir = scratch("retention-words-span");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let thread: ThreadId = ids.id(1);
            let (store, _out, _marks) = store(&dir, &node);
            store.taint(&thread, "gws", None, None, 2_000);
            let at = |mut frame: EntryFrame, at: Millis| {
                frame.at = at;
                frame
            };
            hand(&store, &node, vec![at(text(&thread, 1, 1, false, "zephyrine early"), 2_100), at(text(&thread, 2, 2, false, "zephyrine late"), 9_000)]).await;
            store.flush().await;
            let done = store.redact_retention(order(gws(), RetentionSpan { after: None, before: Some(5_000) })).await.unwrap();
            assert_eq!(done.texts, 1, "{done:?}");
            let read = store.read(&thread, 0, 50, false).unwrap();
            assert!(matches!(&read[0].entry, Some(EntryBody::Text { text }) if text == REDACTED_RECORD_TEXT));
            assert!(matches!(&read[1].entry, Some(EntryBody::Text { text }) if text == "zephyrine late"), "not due yet");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A sweep's span reads only the actions written within it.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_retention_redaction_holds_to_its_span() {
            let dir = scratch("retention-span");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let thread: ThreadId = ids.id(1);
            let (store, _out, _marks) = store(&dir, &node);
            let mut early = called(&thread, 1, "mcp:gws:search", "Searched early", serde_json::json!({}), "early");
            early.at = 1_000;
            let mut late = called(&thread, 2, "mcp:gws:search", "Searched late", serde_json::json!({}), "late");
            late.at = 9_000;
            hand(&store, &node, vec![early, late]).await;
            store.flush().await;
            let first = store.redact_retention(order(gws(), RetentionSpan { after: None, before: Some(5_000) })).await.unwrap();
            assert_eq!(first.blocks, 1);
            let read = store.read(&thread, 0, 50, false).unwrap();
            assert!(matches!(&read[1].entry, Some(EntryBody::Action { label, .. }) if label == "Searched late"), "not due yet");
            let none = store.redact_retention(order(gws(), RetentionSpan { after: Some(9_000), before: Some(20_000) })).await.unwrap();
            assert_eq!(none.blocks, 0, "read already");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// P2-3: purging one integration takes its own `integration_exec`
        /// runs (by what each was given) and leaves every other
        /// integration's runs in the same thread, before and after; a bare
        /// name it was seen called by is taken only from when it was first
        /// seen (a node's clock leading by a little), never an older call
        /// of a tool of the same name.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_retention_redaction_leaves_other_integrations_runs_and_older_same_named_calls() {
            let dir = scratch("retention-exec");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let thread: ThreadId = ids.id(1);
            let (store, _out, _marks) = store(&dir, &node);
            let seen_at = 1_000_000;
            store.taint(&thread, "gws", None, Some("search"), seen_at);
            let at = |mut frame: EntryFrame, at: Millis| {
                frame.at = at;
                frame
            };
            hand(
                &store,
                &node,
                vec![
                    at(called(&thread, 1, "integration_exec", "Listed buckets", serde_json::json!({ "integration": "aws", "args": ["s3", "ls"] }), "buckets"), 1_001),
                    at(called(&thread, 2, "search", "Searched the web", serde_json::json!({ "q": "plover" }), "plover"), 1_002),
                    at(called(&thread, 3, "integration_exec", "Listed drive files", serde_json::json!({ "integration": "gws", "args": ["files"] }), "zephyrine.xlsx"), seen_at),
                    at(called(&thread, 4, "search", "Searched mail", serde_json::json!({ "q": "zephyrine" }), "zephyrine mail"), seen_at - 1_000),
                    at(called(&thread, 5, "integration_exec", "Listed pulls", serde_json::json!({ "integration": "github", "args": ["pr", "list"] }), "pulls"), seen_at + 1),
                ],
            )
            .await;
            store.flush().await;
            let done = store.redact_retention(order(gws(), RetentionSpan::default())).await.unwrap();
            assert_eq!(done.blocks, 2, "{done:?}");
            let read = store.read(&thread, 0, 50, false).unwrap();
            let redacted = |seq: u64| matches!(&read.iter().find(|p| p.seq == seq).unwrap().entry, Some(EntryBody::Action { label, .. }) if label == REDACTED_ACTION_LABEL);
            assert!(redacted(3) && redacted(4), "its own run, and its bare name since it was seen (within the skew)");
            assert!(!redacted(1) && !redacted(5), "another integration's runs stay, before and after");
            assert!(!redacted(2), "a call of the same name long before it was seen stays");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// P2-4: a taint cleared with its session is kept as history: a
        /// purge still reaches the thread for the Assistant's memory of that
        /// window (`last_at`), owing its session nothing; across a restart;
        /// pruned once a purge took it.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_cleared_taint_is_kept_as_history_until_a_purge_takes_its_window() {
            let dir = scratch("retention-history");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let thread: ThreadId = ids.id(1);
            let scope = RetentionScope { integration_id: "gws".into(), profile_id: None, include_bare: true };
            {
                let (store, _out, _marks) = store(&dir, &node);
                store.taint(&thread, "gws", None, None, 1_000);
                store.session_cleared(&thread, 5_000, false);
                assert!(store.retention_sources(&thread).is_empty(), "no longer tainted");
                assert_eq!(store.tainted_threads(&scope, None), vec![RetentionThread { thread: thread.clone(), first_at: 1_000, last_at: Some(5_000) }]);
                let done = store.redact_retention(order(gws(), RetentionSpan::default())).await.unwrap();
                assert_eq!(done.purge, vec![RetentionThread { thread: thread.clone(), first_at: 1_000, last_at: Some(5_000) }], "reached for its memory");
                assert!(!store.session_purge_owed(&thread), "its session owes nothing");
                store.flush().await;
            }
            let (again, _out, _marks) = super::store(&dir, &node);
            assert_eq!(again.tainted_threads(&scope, None).len(), 1, "kept across a restart");
            assert!(again.tainted_threads(&scope, Some(500)).is_empty(), "first called after a sweep's cut-off");
            again.prune_retention_history(&scope, Some(4_000), None);
            assert_eq!(again.tainted_threads(&scope, None).len(), 1, "cleared after the cut-off: kept");
            again.prune_retention_history(&scope, None, Some(500));
            assert_eq!(again.tainted_threads(&scope, None).len(), 1, "begun after a disconnect's time: kept");
            again.prune_retention_history(&scope, None, Some(1_000));
            assert!(again.tainted_threads(&scope, None).is_empty());
            again.flush().await;
            drop(again);
            let (last, _out, _marks) = super::store(&dir, &node);
            assert!(last.tainted_threads(&scope, None).is_empty(), "pruned on disk too");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A thread's taint is kept on disk and in memory: its sources (the
        /// first time each), the threads a purge reaches, a purge owed; its
        /// session's rotation clears it; a store opened again has it.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_threads_retention_taint_survives_a_restart_and_clears_with_its_session() {
            let dir = scratch("retention-taint");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (thread, other): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
            let work: IntegrationProfileId = ids.id(1);
            {
                let (store, _out, _marks) = store(&dir, &node);
                store.taint(&thread, "gws", Some(&work), Some("search"), 5_000);
                store.taint(&thread, "gws", Some(&work), None, 2_000);
                store.taint(&other, "gws", None, None, 3_000);
                assert_eq!(store.retention_sources(&thread), vec![RetentionSource { integration_id: "gws".into(), profile_id: Some(work.clone()), at: 2_000 }]);
                let scope = |include_bare| RetentionScope { integration_id: "gws".into(), profile_id: Some(work.to_string()), include_bare };
                let threads = |found: Vec<RetentionThread>| found.into_iter().map(|t| t.thread).collect::<Vec<_>>();
                assert_eq!(threads(store.tainted_threads(&scope(true), None)), { let mut both = vec![thread.clone(), other.clone()]; both.sort(); both }, "the unnamed one may be the sole profile");
                assert_eq!(threads(store.tainted_threads(&scope(false), None)), vec![thread.clone()], "a secondary profile's leaves the unnamed one");
                assert_eq!(store.tainted_threads(&scope(false), None)[0].first_at, 2_000);
                assert!(store.tainted_threads(&scope(false), Some(1_000)).is_empty(), "first called after the cut-off");
                assert!(store.tainted_threads(&RetentionScope { integration_id: "other".into(), ..RetentionScope::default() }, None).is_empty());
                store.owe_session_purge(std::slice::from_ref(&thread), 6_000);
                assert!(store.session_purge_owed(&thread));
                store.flush().await;
            }
            let (store, _out, _marks) = store(&dir, &node);
            assert_eq!(store.retention_sources(&thread).len(), 1, "kept across a restart");
            assert_eq!(store.session_purges_owed(), vec![thread.clone()]);
            // Cleared as of before its last call and its debt: both stay.
            store.session_cleared(&thread, 4_000, false);
            assert!(!store.retention_sources(&thread).is_empty() && store.session_purge_owed(&thread), "a call after `as_of` keeps its taint");
            store.session_cleared(&thread, 6_000, false);
            assert!(store.retention_sources(&thread).is_empty() && !store.session_purge_owed(&thread));
            assert_eq!(store.retention_sources(&other).len(), 1);
            store.flush().await;
            drop(store);
            let (again, _out, _marks) = super::store(&dir, &node);
            assert!(again.retention_sources(&thread).is_empty() && !again.session_purge_owed(&thread), "cleared on disk too");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A Code Mode call any step of which called it is redacted with it,
        /// though its thread was never seen calling it: its steps are read
        /// from its closing piece and what it was given from its first, as a
        /// node writes them. One whose steps called nothing of it stays.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_retention_redaction_takes_a_code_mode_call_by_its_steps() {
            let dir = scratch("retention-code-mode");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let thread: ThreadId = ids.id(1);
            let (store, _out, _marks) = store(&dir, &node);
            let piece = |seq: u64, block: u64, open: bool, steps: Vec<pill_proto::wire::CodeModeCallDetail>| {
                let state = if open { ActionState::Running } else { ActionState::Done };
                // As a node keeps the call: its kind and name around what
                // the harness gave it, on the first piece alone.
                let input = open.then(|| serde_json::json!({ "kind": "unknown", "name": "codemode", "input": { "code": "await tools.pill.integration_exec({})" } }));
                EntryFrame {
                    entry: Some(EntryBody::Action { label: "Ran code".into(), state, output: None, job: None, subagent: None, category: None, tool_id: Some("codemode".into()), visibility: None, integration: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new() }),
                    detail: Some(ActionDetail { tool: "unknown".into(), input, code_mode_calls: steps, ..ActionDetail::default() }),
                    ..text(&thread, seq, block, open, "")
                }
            };
            // Each step's call as a node keeps it: through Pill's own server
            // (`mcp`) or by a name the harness gave it bare (`unknown`).
            let step = |tool_id: &str, input: serde_json::Value| pill_proto::wire::CodeModeCallDetail { id: "s1".into(), tool_id: tool_id.into(), label: "A step".into(), ok: Some(true), input: Some(input), ..Default::default() };
            let exec_mcp = serde_json::json!({ "kind": "mcp", "server": "pill", "tool": "integration_exec", "input": { "integration": "gws", "args": ["files"] } });
            let exec_unknown = serde_json::json!({ "kind": "unknown", "name": "pill_integration_exec", "input": { "integration": "gws" } });
            let read = serde_json::json!({ "kind": "unknown", "name": "read", "input": { "path": "notes.md" } });
            let other = serde_json::json!({ "kind": "mcp", "server": "pill", "tool": "integration_exec", "input": { "integration": "github" } });
            hand(
                &store,
                &node,
                vec![
                    piece(1, 10, true, Vec::new()),
                    piece(2, 10, false, vec![step("integration_exec", exec_mcp)]),
                    piece(3, 20, true, Vec::new()),
                    piece(4, 20, false, vec![step("read", read), step("integration_exec", other)]),
                    piece(5, 30, true, Vec::new()),
                    piece(6, 30, false, vec![step("integration_exec", exec_unknown)]),
                ],
            )
            .await;
            store.flush().await;
            // The integration's own matcher, as a purge builds it.
            let mut gws = crate::integrations::catalog().iter().next().expect("a built-in").clone();
            gws.id = "gws".into();
            let matcher = crate::retention::Matcher::new(&gws, None, true, &crate::integrations::Catalog::of([gws.clone()])).into_match();
            let done = store.redact_retention(order(matcher, RetentionSpan::default())).await.unwrap();
            assert_eq!(done.blocks, 2, "{done:?}");
            let read = store.read(&thread, 0, 50, false).unwrap();
            let label = |seq: u64| match &read.iter().find(|p| p.seq == seq).unwrap().entry {
                Some(EntryBody::Action { label, .. }) => label.clone(),
                other => panic!("{other:?}"),
            };
            assert_eq!(label(2), REDACTED_ACTION_LABEL, "a step ran it, through Pill's own server");
            assert_eq!(label(6), REDACTED_ACTION_LABEL, "a step ran it, named bare");
            assert_eq!(label(4), "codemode", "its steps ran another's and read a file: not redacted whole, its words go, its tool says it");
            store.flush().await;
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A harness that names a tool bare (Antigravity), a `codemode` run
        /// and a subagent that called it, in a thread seen calling it, are
        /// redacted with it; the same bare name in a thread never seen
        /// calling it, and a `codemode` run there, stay. The threads it
        /// reaches are owed their session purges in the same write, each
        /// since it first called it, and the job it is the first stage of is
        /// kept with them, across a restart.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_retention_redaction_takes_bare_names_codemode_and_subagents_of_a_thread_that_called_it() {
            let dir = scratch("retention-bare");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (thread, clean): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
            let job_id = "rtn_test".to_owned();
            {
                let (store, _out, _marks) = store(&dir, &node);
                store.taint(&thread, "gws", None, Some("gmail_search"), 1_001);
                let mut subagent = called(&thread, 3, "agent", "Asked a helper", serde_json::json!({ "prompt": "find zephyrine" }), "found zephyrine");
                if let Some(detail) = subagent.detail.as_mut() {
                    detail.subagent_trace = vec![SubagentTraceItem { subagent_id: None, at: 1_004, kind: SubagentTraceKind::ToolCall, call_id: Some("c1".into()), label: None, tool: Some("gmail_search".into()), text: None, input: None, is_error: false, status: None, category: None, visibility: None, integration: None }];
                }
                hand(
                    &store,
                    &node,
                    vec![
                        called(&thread, 1, "gmail_search", "Searched zephyrine mail", serde_json::json!({ "q": "zephyrine" }), "zephyrine body"),
                        called(&thread, 2, "codemode", "Ran code", serde_json::json!({ "code": "await tools.x()" }), "zephyrine rows"),
                        subagent,
                        called(&thread, 4, "Read", "Read notes", serde_json::json!({ "path": "notes.md" }), "plain notes"),
                        called(&clean, 1, "gmail_search", "Searched another mail", serde_json::json!({ "q": "plover" }), "plover body"),
                        called(&clean, 2, "codemode", "Ran other code", serde_json::json!({ "code": "await tools.x()" }), "plover rows"),
                    ],
                )
                .await;
                store.flush().await;
                let job = RetentionJob {
                    id: job_id.clone(),
                    scope: RetentionScope { integration_id: "gws".into(), profile_id: None, include_bare: true },
                    matcher: serde_json::Value::Null,
                    span: RetentionSpan::default(),
                    documents: true,
                    sweep: false,
                    threads: Vec::new(),
                    done: RetentionStages::default(),
                    attempts: 0,
                    reconciled: false,
                    due_at: 0,
                    created_at: 1,
                    page_blobs: Vec::new(),
                    kept_files: Vec::new(),
                    let_go_attempts: 0,
                };
                store.keep_retention_job(&job).await.unwrap();
                let mut asked = order(gws(), RetentionSpan::default());
                asked.job = Some(job);
                let done = store.redact_retention(asked).await.unwrap();
                assert_eq!(done.blocks, 3, "{done:?}");
                assert_eq!(done.threads, vec![thread.clone()]);
                assert_eq!(done.purge, vec![RetentionThread { thread: thread.clone(), first_at: 1_001, last_at: None }]);
                assert!(store.session_purge_owed(&thread) && !store.session_purge_owed(&clean));
                let kept = done.job.expect("its job");
                assert!(kept.done.transcripts && kept.threads == done.purge);
                let read = store.read(&thread, 0, 50, false).unwrap();
                let label = |seq: u64| match &read.iter().find(|p| p.seq == seq).unwrap().entry {
                    Some(EntryBody::Action { label, .. }) => label.clone(),
                    other => panic!("{other:?}"),
                };
                for seq in [1, 2, 3] {
                    assert_eq!(label(seq), REDACTED_ACTION_LABEL, "{seq}");
                }
                assert_eq!(label(4), "Read", "a call of nothing bound is not redacted whole: its words go, its tool says it");
                let other = store.read(&clean, 0, 50, false).unwrap();
                assert!(other.iter().all(|p| !matches!(&p.entry, Some(EntryBody::Action { label, .. }) if label == REDACTED_ACTION_LABEL)), "a thread never seen calling it keeps its own");
                store.flush().await;
            }
            let (store, _out, _marks) = store(&dir, &node);
            let jobs = store.retention_jobs();
            assert_eq!(jobs.len(), 1);
            assert!(jobs[0].done.transcripts && jobs[0].threads.len() == 1, "kept with its stage across a restart");
            assert!(store.session_purge_owed(&thread));
            store.drop_retention_job(&job_id).await;
            store.keep_swept_to("gws", 9_000).await;
            store.keep_swept_to("gws", 4_000).await;
            drop(store);
            let (again, _out, _marks) = super::store(&dir, &node);
            assert!(again.retention_jobs().is_empty());
            assert_eq!(again.swept_to("gws"), Some(9_000), "never moved back");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A call is taken by its server's name as its thread was seen
        /// calling it by ([`Transcripts::taint_by`]), whatever the matcher
        /// knows of it (nothing here: its profile was removed or renamed
        /// since): in either form, and in a subagent; never another server's
        /// call, nor a call of that name in a thread never seen making one.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_retention_redaction_takes_a_call_by_the_server_name_its_thread_was_seen_calling() {
            let dir = scratch("retention-server-name");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (thread, clean): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
            let work: IntegrationProfileId = ids.id(1);
            let server = "dev-acme-a-long-catalog-id-cut-to-a4f09c";
            let (store, _out, _marks) = store(&dir, &node);
            // A tool that names itself as a server is kept stands for none.
            store.taint_by(&thread, "gws", Some(&work), Some("mcp:github"), Some(server), 1);
            let mut subagent = called(&thread, 3, "agent", "Asked a helper", serde_json::json!({ "prompt": "find zephyrine" }), "found zephyrine");
            if let Some(detail) = subagent.detail.as_mut() {
                detail.subagent_trace = vec![SubagentTraceItem { subagent_id: None, at: 1_004, kind: SubagentTraceKind::ToolCall, call_id: Some("c1".into()), label: None, tool: Some(format!("mcp__{server}__search")), text: None, input: None, is_error: false, status: None, category: None, visibility: None, integration: None }];
            }
            hand(
                &store,
                &node,
                vec![
                    called(&thread, 1, &format!("mcp__{server}__search"), "Searched zephyrine", serde_json::json!({ "q": "zephyrine" }), "zephyrine body"),
                    called(&thread, 2, &format!("mcp:{server}:read"), "Read zephyrine", serde_json::json!({ "id": "1" }), "zephyrine rows"),
                    subagent,
                    called(&thread, 4, "mcp__github__search", "Searched plover", serde_json::json!({ "q": "plover" }), "plover body"),
                    called(&clean, 1, &format!("mcp__{server}__search"), "Searched osprey", serde_json::json!({ "q": "osprey" }), "osprey body"),
                ],
            )
            .await;
            store.flush().await;
            let none: RetentionMatch = Arc::new(|_: &str, _: Option<&serde_json::Value>| false);
            let done = store.redact_retention(order(none, RetentionSpan::default())).await.unwrap();
            assert_eq!((done.blocks, done.threads.clone()), (3, vec![thread.clone()]), "{done:?}");
            let labels = |of: &ThreadId| -> Vec<String> {
                let read = store.read(of, 0, 50, false).unwrap();
                read.iter().filter_map(|p| match &p.entry { Some(EntryBody::Action { label, .. }) => Some(label.clone()), _ => None }).collect()
            };
            // Another server's call there is not redacted whole: its words
            // go, its tool says it.
            assert_eq!(labels(&thread), [REDACTED_ACTION_LABEL, REDACTED_ACTION_LABEL, REDACTED_ACTION_LABEL, "mcp__github__search"]);
            assert_eq!(labels(&clean), ["Searched osprey"]);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// One profile's purge takes its thread's calls by a server's name
        /// only until a sibling was seen called by that same name there (the
        /// bare name, each the lone profile there in its turn): from then on
        /// they are the sibling's and not redacted whole, though within this
        /// profile's window their words go, as any other call's do.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_profiles_redaction_leaves_a_siblings_later_calls_under_the_same_server_name() {
            let dir = scratch("retention-server-name-siblings");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let thread: ThreadId = ids.id(1);
            let (work, home): (IntegrationProfileId, IntegrationProfileId) = (ids.id(1), ids.id(1));
            let (store, _out, _marks) = store(&dir, &node);
            let later = 10 * SEEN_SKEW_MS;
            store.taint_by(&thread, "gws", Some(&work), None, Some("gws"), 1_000);
            store.taint_by(&thread, "gws", Some(&home), None, Some("gws"), later);
            let at = |seq: u64, label: &str, at: Millis| EntryFrame { at, ..called(&thread, seq, "mcp__gws__search", label, serde_json::json!({ "q": label }), label) };
            hand(&store, &node, vec![at(1, "Work's", 1_000), at(2, "Home's", later), at(3, "Home's again", later + 5_000)]).await;
            store.flush().await;
            let none = || -> RetentionMatch { Arc::new(|_: &str, _: Option<&serde_json::Value>| false) };
            let scoped = |profile: &IntegrationProfileId| RetentionOrder { scope: RetentionScope { integration_id: "gws".into(), profile_id: Some(profile.to_string()), include_bare: false }, ..order(none(), RetentionSpan::default()) };
            let labels = || -> Vec<String> {
                let read = store.read(&thread, 0, 50, false).unwrap();
                read.iter().filter_map(|p| match &p.entry { Some(EntryBody::Action { label, .. }) => Some(label.clone()), _ => None }).collect()
            };
            assert_eq!(store.redact_retention(scoped(&work)).await.unwrap().blocks, 1);
            // The sibling's are not redacted whole: within Work's window
            // their words go, as any other call's do, and their tool says them.
            assert_eq!(labels(), [REDACTED_ACTION_LABEL, "mcp__gws__search", "mcp__gws__search"]);
            assert_eq!(store.redact_retention(scoped(&home)).await.unwrap().blocks, 2);
            assert_eq!(labels(), [REDACTED_ACTION_LABEL; 3]);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A profile's redaction of `gws` that knows no name of its own (its
        /// profile gone since) and leaves the bare one to its siblings.
        fn of_profile(profile: &IntegrationProfileId) -> RetentionOrder {
            let none: RetentionMatch = Arc::new(|_: &str, _: Option<&serde_json::Value>| false);
            RetentionOrder { scope: RetentionScope { integration_id: "gws".into(), profile_id: Some(profile.to_string()), include_bare: false }, ..order(none, RetentionSpan::default()) }
        }

        /// The labels of `thread`'s settled actions, in order.
        fn settled_labels(store: &Transcripts, thread: &ThreadId) -> Vec<String> {
            let read = store.read(thread, 0, 50, false).unwrap();
            read.iter()
                .filter(|p| !p.open)
                .filter_map(|p| match &p.entry {
                    Some(EntryBody::Action { label, .. }) => Some(label.clone()),
                    _ => None,
                })
                .collect()
        }

        /// A call of `gws` by its bare server's name, at `at`.
        fn bare_call(thread: &ThreadId, seq: u64, label: &str, at: Millis) -> EntryFrame {
            EntryFrame { at, ..called(thread, seq, "mcp__gws__search", label, serde_json::json!({ "q": label }), label) }
        }

        /// One profile's purge takes no call by a server's name a sibling
        /// had before it and called by again since: whose each is cannot be
        /// told, and what is redacted never comes back. Its own call by that
        /// name is not redacted whole either, for the matcher alone to take.
        /// So it is where the sibling's last call is known only by when its
        /// session was cleared (no earlier than that), or, that let go, not
        /// at all. Each call's words within this profile's window still go.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_profiles_redaction_takes_nothing_by_a_server_name_a_sibling_had_before_and_since() {
            let dir = scratch("retention-server-name-shared");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let threads: [ThreadId; 4] = [ids.id(1), ids.id(1), ids.id(1), ids.id(1)];
            let (work, home): (IntegrationProfileId, IntegrationProfileId) = (ids.id(1), ids.id(1));
            let (store, _out, _marks) = store(&dir, &node);
            let (t1, t2, t3) = (1_000, 10 * SEEN_SKEW_MS, 20 * SEEN_SKEW_MS);
            let [again, cleared, pruned, close] = &threads;
            for thread in [again, cleared, pruned] {
                store.taint_by(thread, "gws", Some(&home), None, Some("gws"), t1);
                store.taint_by(thread, "gws", Some(&work), None, Some("gws"), t2);
                store.taint_by(thread, "gws", Some(&home), None, Some("gws"), t3);
                hand(&store, &node, vec![bare_call(thread, 1, "Home's", t1), bare_call(thread, 2, "Work's", t2), bare_call(thread, 3, "Home's again", t3)]).await;
            }
            store.session_cleared(cleared, t3 + 1, false);
            store.session_cleared(pruned, t3 + 1, false);
            // The sibling's last call within the skew of this one's first.
            store.taint_by(close, "gws", Some(&home), None, Some("gws"), t2 - SEEN_SKEW_MS);
            store.taint_by(close, "gws", Some(&work), None, Some("gws"), t2);
            hand(&store, &node, vec![bare_call(close, 1, "Home's", t2 - SEEN_SKEW_MS), bare_call(close, 2, "Work's", t2)]).await;
            store.flush().await;
            let done = store.redact_retention(of_profile(&work)).await.unwrap();
            assert_eq!(done.blocks, 0, "{done:?}");
            // None is redacted whole. From Work's first call on, each loses
            // its words, as any other call's do, and its tool says it; what
            // came before keeps its own.
            for thread in [again, cleared, pruned] {
                assert_eq!(settled_labels(&store, thread), ["Home's", "mcp__gws__search", "mcp__gws__search"]);
            }
            assert_eq!(settled_labels(&store, close), ["Home's", "mcp__gws__search"]);
            // Every window of `pruned` let go: when Home last called is kept
            // nowhere any more.
            store.prune_retention_history(&RetentionScope { integration_id: "gws".into(), profile_id: None, include_bare: true }, None, None);
            store.flush().await;
            assert_eq!(store.redact_retention(of_profile(&work)).await.unwrap().blocks, 0);
            assert_eq!(settled_labels(&store, pruned), ["Home's", "mcp__gws__search", "mcp__gws__search"]);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Where the sibling was done with a server's name before this
        /// profile was first called by it, this profile's calls by it are
        /// taken and none of the sibling's is redacted whole: not one that
        /// began while the name was the sibling's and ended since, nor such a
        /// step of a subagent still at work. Those that ended within this
        /// profile's window lose their words there.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_profiles_redaction_leaves_a_siblings_long_call_begun_before_it_had_the_server_name() {
            let dir = scratch("retention-server-name-long");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (thread, cleared): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
            let (work, home): (IntegrationProfileId, IntegrationProfileId) = (ids.id(1), ids.id(1));
            let (store, _out, _marks) = store(&dir, &node);
            let (t1, t2) = (1_000, 10 * SEEN_SKEW_MS);
            for thread in [&thread, &cleared] {
                store.taint_by(thread, "gws", Some(&home), None, Some("gws"), t1);
            }
            // Its session cleared before Work was called: done by then.
            store.session_cleared(&cleared, t1 + 1, false);
            for thread in [&thread, &cleared] {
                store.taint_by(thread, "gws", Some(&work), None, Some("gws"), t2);
            }
            let opening = |frame: &EntryFrame, seq: u64, at: Millis| {
                let mut open = EntryFrame { seq, at, open: true, ..frame.clone() };
                if let Some(EntryBody::Action { state, output, .. }) = open.entry.as_mut() {
                    (*state, *output) = (ActionState::Running, None);
                }
                open
            };
            let long = EntryFrame { block: 1, ..bare_call(&thread, 3, "Home's long", t2 + 1_000) };
            let mut helper = EntryFrame { block: 2, at: t2 + 1_000, ..called(&thread, 4, "agent", "Home's helper", serde_json::json!({ "prompt": "find it" }), "found") };
            if let Some(detail) = helper.detail.as_mut() {
                detail.subagent_trace = vec![SubagentTraceItem { subagent_id: None, at: t1, kind: SubagentTraceKind::ToolCall, call_id: Some("c1".into()), label: None, tool: Some("mcp__gws__search".into()), text: None, input: None, is_error: false, status: None, category: None, visibility: None, integration: None }];
            }
            hand(&store, &node, vec![opening(&long, 1, t1), opening(&helper, 2, t1), long, helper, bare_call(&thread, 5, "Work's", t2)]).await;
            hand(&store, &node, vec![bare_call(&cleared, 1, "Home's", t1), bare_call(&cleared, 2, "Work's", t2)]).await;
            store.flush().await;
            assert_eq!(store.redact_retention(of_profile(&work)).await.unwrap().blocks, 2);
            // The sibling's, ended within Work's window, are not redacted
            // whole: their words go, their tool says them.
            assert_eq!(settled_labels(&store, &thread), ["mcp__gws__search", "agent", REDACTED_ACTION_LABEL]);
            assert_eq!(settled_labels(&store, &cleared), ["Home's", REDACTED_ACTION_LABEL]);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A sibling's first call by a server's name this profile had is not
        /// redacted whole, though its node says it began a little before the
        /// hub saw it: within this profile's window its words alone go.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_profiles_redaction_leaves_a_siblings_first_call_said_a_little_early() {
            let dir = scratch("retention-server-name-early");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let thread: ThreadId = ids.id(1);
            let (work, home): (IntegrationProfileId, IntegrationProfileId) = (ids.id(1), ids.id(1));
            let (store, _out, _marks) = store(&dir, &node);
            let later = 10 * SEEN_SKEW_MS;
            store.taint_by(&thread, "gws", Some(&work), None, Some("gws"), 1_000);
            store.taint_by(&thread, "gws", Some(&home), None, Some("gws"), later);
            hand(&store, &node, vec![bare_call(&thread, 1, "Work's", 1_000), bare_call(&thread, 2, "Home's", later - 50)]).await;
            store.flush().await;
            assert_eq!(store.redact_retention(of_profile(&work)).await.unwrap().blocks, 1);
            // Not redacted whole: its words go, its tool says it.
            assert_eq!(settled_labels(&store, &thread), [REDACTED_ACTION_LABEL, "mcp__gws__search"]);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A Code Mode run begun long before its thread was first seen
        /// calling it, a step of which made that first call by a server's
        /// name nothing else knows, is taken: its closing piece says when it
        /// ended. One that ended long before stays.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_retention_redaction_takes_a_code_mode_run_begun_long_before_its_first_call() {
            let dir = scratch("retention-code-mode-long");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let thread: ThreadId = ids.id(1);
            let work: IntegrationProfileId = ids.id(1);
            let (store, _out, _marks) = store(&dir, &node);
            let seen_at = 10 * SEEN_SKEW_MS;
            store.taint_by(&thread, "gws", Some(&work), Some("search"), Some("gws-long-a4f09c"), seen_at);
            let piece = |seq: u64, block: u64, open: bool, at: Millis| {
                let state = if open { ActionState::Running } else { ActionState::Done };
                let input = open.then(|| serde_json::json!({ "kind": "unknown", "name": "codemode", "input": { "code": "await tools.x()" } }));
                let steps = if open { Vec::new() } else { vec![pill_proto::wire::CodeModeCallDetail { id: "s1".into(), tool_id: "mcp__gws-long-a4f09c__search".into(), label: "A step".into(), ok: Some(true), ..Default::default() }] };
                EntryFrame {
                    at,
                    entry: Some(EntryBody::Action { label: "Ran code".into(), state, output: None, job: None, subagent: None, category: None, tool_id: Some("codemode".into()), visibility: None, integration: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new() }),
                    detail: Some(ActionDetail { tool: "unknown".into(), input, code_mode_calls: steps, ..ActionDetail::default() }),
                    ..text(&thread, seq, block, open, "")
                }
            };
            hand(&store, &node, vec![piece(1, 10, true, 1_000), piece(2, 10, false, 2_000), piece(3, 20, true, 3_000), piece(4, 20, false, seen_at + 1_000)]).await;
            store.flush().await;
            assert_eq!(store.redact_retention(of_profile(&work)).await.unwrap().blocks, 1);
            assert_eq!(settled_labels(&store, &thread), ["Ran code", REDACTED_ACTION_LABEL]);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A fork's copy carries its source's retention taint: a whole copy
        /// is tainted as its source is (the names it was seen calling it
        /// by with it), so a purge redacts the copy's bare-named calls and
        /// `codemode` runs as it does the source's, and owes the fork's
        /// session a purge; a copy cut short before the source first called
        /// it carries nothing, and one cut after carries it to that point.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_fork_carries_its_sources_retention_taint_into_its_copy() {
            let dir = scratch("retention-fork");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (source, whole, early, cut): (ThreadId, ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(1), ids.id(1), ids.id(1));
            let scope = RetentionScope { integration_id: "gws".into(), profile_id: None, include_bare: true };
            let (store, _out, _marks) = store(&dir, &node);
            let at = |mut frame: EntryFrame, at: Millis| {
                frame.at = at;
                frame
            };
            let seen_at = 500_000;
            hand(
                &store,
                &node,
                vec![
                    at(text(&source, 1, 1, false, "Plover plans"), 1_000),
                    at(called(&source, 2, "gmail_search", "Searched zephyrine mail", serde_json::json!({ "q": "zephyrine" }), "zephyrine body"), seen_at),
                    at(called(&source, 3, "codemode", "Ran code", serde_json::json!({ "code": "await tools.x()" }), "zephyrine rows"), seen_at + 1),
                ],
            )
            .await;
            store.taint(&source, "gws", None, Some("gmail_search"), seen_at);
            store.flush().await;

            assert_eq!(store.fork_copy(&source, &whole, &[], 1, None).await.unwrap().pieces, 3);
            assert_eq!(store.retention_sources(&whole), store.retention_sources(&source), "a whole copy is tainted as its source is");
            assert_eq!(store.fork_copy(&source, &early, &[], 1, Some(1)).await.unwrap().pieces, 1);
            assert!(!store.tainted(&early), "cut short before the source called it: nothing carried");
            assert_eq!(store.fork_copy(&source, &cut, &[], 1, Some(2)).await.unwrap().pieces, 2);
            let reached: Vec<RetentionThread> = store.tainted_threads(&scope, None);
            let of = |thread: &ThreadId| reached.iter().find(|t| &t.thread == thread).cloned();
            assert_eq!(of(&whole), Some(RetentionThread { thread: whole.clone(), first_at: seen_at, last_at: None }));
            assert_eq!(of(&cut), Some(RetentionThread { thread: cut.clone(), first_at: seen_at, last_at: None }));
            assert!(of(&early).is_none());
            store.flush().await;

            let done = store.redact_retention(order(gws(), RetentionSpan::default())).await.unwrap();
            let mut expected = vec![source.clone(), whole.clone(), cut.clone()];
            expected.sort();
            let mut threads = done.threads.clone();
            threads.sort();
            assert_eq!(threads, expected, "{done:?}");
            assert!(done.purge.iter().all(|owed| owed.thread != early), "{done:?}");
            for thread in [&source, &whole, &cut] {
                assert!(store.session_purge_owed(thread), "{thread}");
            }
            assert!(!store.session_purge_owed(&early));
            let label = |thread: &ThreadId, seq: u64| match &store.read(thread, 0, 50, false).unwrap().iter().find(|p| p.seq == seq).unwrap().entry {
                Some(EntryBody::Action { label, .. }) => label.clone(),
                other => panic!("{other:?}"),
            };
            for seq in [2, 3] {
                assert_eq!(label(&whole, seq), REDACTED_ACTION_LABEL, "the copy's bare-named call and codemode run ({seq})");
            }
            assert_eq!(label(&cut, 2), REDACTED_ACTION_LABEL, "a copy cut after the call");
            assert!(store.action_detail(&whole, 2).unwrap().is_none(), "what it was given and returned is gone from the copy");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A fork holds what its source still holds, and keeps what its
        /// source's session was cleared of as its own history, never as
        /// held: across a restart, with the names it was seen calling it
        /// by (so a purge still redacts the copy's bare-named call, and owes
        /// the fork's session for it). A source that holds a newer taint of
        /// an integration it was cleared of before gives the fork the newer
        /// one held, from when it began, and the older as history. A
        /// session purge the source owes is never the fork's. A fork of a
        /// thread that never called anything bound carries nothing.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_fork_holds_what_its_source_holds_and_keeps_what_it_was_cleared_of_as_history() {
            let dir = scratch("retention-fork-kept");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (cleared, owing, both, clean): (ThreadId, ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(1), ids.id(1), ids.id(1));
            let (of_cleared, of_owing, of_both, of_clean): (ThreadId, ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(1), ids.id(1), ids.id(1));
            let work: IntegrationProfileId = ids.id(1);
            let scope = RetentionScope { integration_id: "gws".into(), profile_id: None, include_bare: true };
            let of = |found: &[RetentionThread], thread: &ThreadId| found.iter().find(|t| &t.thread == thread).cloned();
            {
                let (store, _out, _marks) = store(&dir, &node);
                hand(
                    &store,
                    &node,
                    vec![
                        called(&cleared, 1, "gmail_search", "Searched zephyrine", serde_json::json!({}), "zephyrine"),
                        called(&owing, 1, "mcp:gws:search", "Searched zephyrine", serde_json::json!({}), "zephyrine"),
                        text(&both, 1, 1, false, "Plover plans"),
                        text(&clean, 1, 1, false, "Plover plans"),
                    ],
                )
                .await;
                store.taint(&cleared, "gws", Some(&work), Some("gmail_search"), 1_000);
                store.session_cleared(&cleared, 2_000, false);
                assert!(!store.tainted(&cleared));
                store.taint(&owing, "gws", None, None, 1_000);
                store.owe_session_purge(std::slice::from_ref(&owing), 3_000);
                store.taint(&both, "gws", None, None, 1_000);
                store.session_cleared(&both, 2_000, false);
                store.taint(&both, "gws", None, None, 50_000);
                store.flush().await;

                for (source, fork) in [(&cleared, &of_cleared), (&owing, &of_owing), (&both, &of_both), (&clean, &of_clean)] {
                    store.fork_copy(source, fork, &[], 1, None).await.unwrap();
                }
                assert!(!store.tainted(&of_cleared) && store.retention_sources(&of_cleared).is_empty(), "cleared: never held by the fork");
                assert!(!store.session_purge_owed(&of_cleared));
                assert!(store.tainted(&of_owing) && !store.session_purge_owed(&of_owing), "held, owing nothing its source owes");
                assert_eq!(store.session_purges_owed(), vec![owing.clone()]);
                assert_eq!(store.retention_sources(&of_both), vec![RetentionSource { integration_id: "gws".into(), profile_id: None, at: 50_000 }], "held from the newer call");
                let found = store.tainted_threads(&scope, None);
                assert_eq!(of(&found, &of_both).map(|t| (t.first_at, t.last_at)), of(&found, &both).map(|t| (t.first_at, t.last_at)), "reached as its source is");
                assert_eq!(store.inner.shared.retention().history.get(&of_both).map(Vec::len), Some(1), "the older kept as history");
                assert!(!store.tainted(&of_clean) && of(&found, &of_clean).is_none());
                store.flush().await;
            }
            let (store, _out, _marks) = store(&dir, &node);
            let found = store.tainted_threads(&scope, None);
            assert_eq!(of(&found, &of_cleared), Some(RetentionThread { thread: of_cleared.clone(), first_at: 1_000, last_at: Some(2_000) }), "kept across a restart: {found:?}");
            assert!(store.tainted(&of_owing) && !store.session_purge_owed(&of_owing));
            assert_eq!(store.retention_sources(&of_both).len(), 1);
            store.prune_retention_history(&scope, None, Some(1_000));
            assert!(of(&store.tainted_threads(&scope, None), &of_cleared).is_none(), "pruned with its source's window");
            // The name its source was seen calling it by, kept on disk with
            // it: the copy's bare-named call is redacted, and the fork's
            // session owes a purge for it.
            let done = store.redact_retention(order(gws(), RetentionSpan::default())).await.unwrap();
            assert!(done.threads.contains(&of_cleared), "{done:?}");
            assert!(store.session_purge_owed(&of_cleared));
            let read = store.read(&of_cleared, 0, 50, false).unwrap();
            assert!(matches!(&read[0].entry, Some(EntryBody::Action { label, .. }) if label == REDACTED_ACTION_LABEL), "{read:?}");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A copy cut short carries what its source called by the skew of a
        /// node's clock past its last piece and no later (held, history and
        /// names alike), each window clamped to that piece and never ending
        /// before it began.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_cut_fork_carries_taint_to_the_skew_of_its_end_clamped_to_it() {
            let dir = scratch("retention-fork-skew");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (source, cut): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
            let (store, _out, _marks) = store(&dir, &node);
            let at = |mut frame: EntryFrame, at: Millis| {
                frame.at = at;
                frame
            };
            let end = 10_000;
            hand(
                &store,
                &node,
                vec![
                    at(text(&source, 1, 1, false, "Plover plans"), 1_000),
                    at(text(&source, 2, 2, false, "More plover plans"), end),
                    at(called(&source, 3, "gmail_search", "Searched zephyrine", serde_json::json!({}), "zephyrine"), 400_000),
                ],
            )
            .await;
            store.taint(&source, "drive", None, None, 5_000);
            store.session_cleared(&source, 300_000, false);
            store.taint(&source, "gws", None, Some("gmail_search"), end + SEEN_SKEW_MS);
            store.taint(&source, "gws", None, None, 400_000);
            store.taint(&source, "other", None, Some("other_search"), end + SEEN_SKEW_MS + 1);
            store.flush().await;

            assert_eq!(store.fork_copy(&source, &cut, &[], 1, Some(2)).await.unwrap().pieces, 2);
            {
                let retention = store.inner.shared.retention();
                let held = retention.taints.get(&cut).cloned().unwrap_or_default();
                assert_eq!(held, vec![Taint { integration: "gws".into(), profile: String::new(), first_at: end + SEEN_SKEW_MS, last_at: end + SEEN_SKEW_MS }], "at the skew: carried, never ending before it began; past it: not");
                let cleared = retention.history.get(&cut).cloned().unwrap_or_default();
                assert_eq!(cleared, vec![Taint { integration: "drive".into(), profile: String::new(), first_at: 5_000, last_at: end }], "cleared to the copy's end");
            }
            store.flush().await;
            let tools: Vec<String> = store
                .with_reader(|conn| {
                    let mut stmt = conn.prepare("SELECT tool_name FROM thread_retention_tool WHERE thread = ?1 ORDER BY tool_name").map_err(|err| err.to_string())?;
                    let rows = stmt.query_map([cut.as_str()], |row| row.get(0)).map_err(|err| err.to_string())?;
                    rows.collect::<rusqlite::Result<Vec<String>>>().map_err(|err| err.to_string())
                })
                .unwrap();
            assert_eq!(tools, vec!["gmail_search".to_owned()], "a name first seen past the skew stays the source's");
            drop(store);
            let (again, _out, _marks) = super::store(&dir, &node);
            {
                let retention = again.inner.shared.retention();
                assert_eq!(retention.taints.get(&cut).map(|t| (t[0].first_at, t[0].last_at)), Some((end + SEEN_SKEW_MS, end + SEEN_SKEW_MS)), "on disk as in memory");
                assert_eq!(retention.history.get(&cut).map(|t| (t[0].first_at, t[0].last_at)), Some((5_000, end)));
            }
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A taint its source still holds (its session yet to be purged)
        /// whose window, to the copy's end, the integration's sweep had
        /// taken before the copy was read is carried as history, never as
        /// held: at the sweep's mark it is, a millisecond past it it is
        /// not. One that began before the mark and reaches past it is held
        /// whole; a copy of it cut before the mark carries it as history.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_fork_keeps_a_taint_its_sources_sweep_took_as_history() {
            let dir = scratch("retention-fork-swept");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (at_mark, past, mixed): (ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(1), ids.id(1));
            let (of_at_mark, of_past, of_mixed, cut_mixed): (ThreadId, ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(1), ids.id(1), ids.id(1));
            let (store, _out, _marks) = store(&dir, &node);
            let at = |mut frame: EntryFrame, at: Millis| {
                frame.at = at;
                frame
            };
            let swept: Millis = 100_000;
            hand(
                &store,
                &node,
                vec![
                    at(text(&at_mark, 1, 1, false, "Plover plans"), swept),
                    at(text(&past, 1, 1, false, "Plover plans"), swept + 1),
                    at(text(&mixed, 1, 1, false, "Plover plans"), swept - 50),
                    at(text(&mixed, 2, 2, false, "More plover plans"), swept + 100),
                ],
            )
            .await;
            store.taint(&at_mark, "gws", None, None, swept);
            store.taint(&past, "gws", None, None, swept + 1);
            store.taint(&mixed, "gws", None, None, swept - 100);
            store.taint(&mixed, "gws", None, None, swept + 100);
            store.keep_swept_to("gws", swept).await;
            store.flush().await;

            for (source, fork) in [(&at_mark, &of_at_mark), (&past, &of_past), (&mixed, &of_mixed)] {
                store.fork_copy(source, fork, &[], 1, None).await.unwrap();
            }
            assert_eq!(store.fork_copy(&mixed, &cut_mixed, &[], 1, Some(1)).await.unwrap().pieces, 1);
            let gws = |first_at: Millis, last_at: Millis| vec![Taint { integration: "gws".into(), profile: String::new(), first_at, last_at }];
            {
                let retention = store.inner.shared.retention();
                let held = |thread: &ThreadId| retention.taints.get(thread).cloned().unwrap_or_default();
                let history = |thread: &ThreadId| retention.history.get(thread).cloned().unwrap_or_default();
                assert!(held(&of_at_mark).is_empty(), "at the sweep's mark: never held");
                assert_eq!(history(&of_at_mark), gws(swept, swept), "kept as history to its last call");
                assert_eq!(held(&of_past), gws(swept + 1, swept + 1), "a millisecond past the mark: held");
                assert!(history(&of_past).is_empty());
                assert_eq!(held(&of_mixed), gws(swept - 100, swept + 100), "reaching past the mark: held whole");
                assert!(history(&of_mixed).is_empty());
                assert!(held(&cut_mixed).is_empty(), "cut before the mark: never held");
                assert_eq!(history(&cut_mixed), gws(swept - 100, swept - 50), "kept as history to the copy's end");
            }
            for fork in [&of_at_mark, &cut_mixed] {
                assert!(!store.tainted(fork) && store.retention_sources(fork).is_empty(), "{fork}");
            }
            assert!(store.tainted(&of_past) && store.tainted(&of_mixed));
            for fork in [&of_at_mark, &of_past, &of_mixed, &cut_mixed] {
                assert!(!store.session_purge_owed(fork), "{fork}");
            }
            for source in [&at_mark, &past, &mixed] {
                assert!(store.tainted(source), "the source holds its own: {source}");
            }
            store.flush().await;
            drop(store);
            let (again, _out, _marks) = super::store(&dir, &node);
            {
                let retention = again.inner.shared.retention();
                assert!(!retention.taints.contains_key(&of_at_mark) && !retention.taints.contains_key(&cut_mixed), "on disk as in memory");
                assert_eq!(retention.history.get(&of_at_mark).map(|t| (t[0].first_at, t[0].last_at)), Some((swept, swept)));
                assert_eq!(retention.history.get(&cut_mixed).map(|t| (t[0].first_at, t[0].last_at)), Some((swept - 100, swept - 50)));
                assert_eq!(retention.taints.get(&of_mixed).map(|t| (t[0].first_at, t[0].last_at)), Some((swept - 100, swept + 100)));
            }
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A fork of a fork carries its taint and the names it was seen
        /// calling it by on again: a purge redacts the second copy's
        /// bare-named call and owes its session a purge.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_fork_of_a_fork_carries_its_taint_on() {
            let dir = scratch("retention-fork-chain");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (source, first, second): (ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(1), ids.id(1));
            let (store, _out, _marks) = store(&dir, &node);
            hand(&store, &node, vec![text(&source, 1, 1, false, "Plover plans"), called(&source, 2, "gmail_search", "Searched zephyrine", serde_json::json!({}), "zephyrine")]).await;
            store.taint(&source, "gws", None, Some("gmail_search"), 1_000);
            store.flush().await;
            store.fork_copy(&source, &first, &[], 1, None).await.unwrap();
            store.fork_copy(&first, &second, &[], 1, None).await.unwrap();
            assert_eq!(store.retention_sources(&second), store.retention_sources(&source));
            store.flush().await;
            let done = store.redact_retention(order(gws(), RetentionSpan::default())).await.unwrap();
            assert!(done.threads.contains(&second), "{done:?}");
            assert!(store.session_purge_owed(&second));
            let read = store.read(&second, 0, 50, false).unwrap();
            assert!(matches!(&read[1].entry, Some(EntryBody::Action { label, .. }) if label == REDACTED_ACTION_LABEL), "{read:?}");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A session purged on its node forgets the opening the hub held for
        /// it, in memory and on disk, so its next turn is opened whole; one
        /// cleared for a fresh session keeps it (that turn was opened whole).
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_session_purged_on_its_node_is_opened_again() {
            let dir = scratch("retention-opening");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let thread: ThreadId = ids.id(1);
            let (store, _out, _marks) = store(&dir, &node);
            hand(&store, &node, vec![text(&thread, 1, 1, false, "working")]).await;
            store.flush().await;
            store.set_durable(&thread, Meta::Opening { digest: "abc/w1".into(), at: 1 }).await;
            store.taint(&thread, "gws", None, None, 2_000);
            store.session_cleared(&thread, 3_000, false);
            assert_eq!(store.view(&thread).unwrap().opening, "abc/w1");
            store.session_cleared(&thread, 3_000, true);
            assert_eq!(store.view(&thread).unwrap().opening, "");
            store.flush().await;
            drop(store);
            assert_eq!(opening_on_disk(&dir, &thread), "");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// The tables an older hub keeps its index in (index v1): made
        /// beside the store's, stale, as a hub of before (or one run since,
        /// `--allow-downgrade`) leaves them.
        fn as_index_v1(dir: &Path) {
            let conn = Connection::open(dir.join("transcripts.db")).unwrap();
            conn.execute_batch(
                "CREATE TABLE said (id INTEGER PRIMARY KEY, t INTEGER NOT NULL, key TEXT NOT NULL, seq INTEGER NOT NULL, last_seq INTEGER NOT NULL, \
                 block INTEGER NOT NULL, first_at INTEGER NOT NULL, at INTEGER NOT NULL, kind TEXT NOT NULL, speaker TEXT NOT NULL, UNIQUE (t, key)); \
                 CREATE VIRTUAL TABLE piece_fts USING fts5 (text, tokenize = 'unicode61 remove_diacritics 2'); \
                 CREATE TABLE said_upto (t INTEGER PRIMARY KEY, seq INTEGER NOT NULL) WITHOUT ROWID; \
                 INSERT INTO said SELECT id, t, key, seq, last_seq, block, first_at, at, kind, speaker FROM said2; \
                 INSERT INTO piece_fts (rowid, text) SELECT id, 'stale words' FROM said; \
                 INSERT INTO said_upto SELECT t, seq FROM said_upto2; \
                 DELETE FROM said_meta;",
            )
            .unwrap();
        }

        /// A store of index v1 (one column, no chunk, no token) is read
        /// again from its pieces when opened, into tables of its own, and
        /// found; the older tables go.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_store_from_index_v1_is_read_again_from_the_pieces() {
            let dir = scratch("find-migrate");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (thread, member): (ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1));
            {
                let (store, _out, _marks) = store(&dir, &node);
                hand(&store, &node, vec![message(&thread, 1, 2_000, &member, "the plover_map is ready"), text(&thread, 2, 2, false, "plover map seen")]).await;
                store.flush().await;
            }
            as_index_v1(&dir);
            let (store, _out, _marks) = store(&dir, &node);
            store.index_settled().await;
            let page = store.find(&query("plover_map", &[&thread])).unwrap();
            assert_eq!(page.hits.iter().map(|hit| hit.seq).collect::<Vec<_>>(), vec![1]);
            assert_eq!(found(&store, "plover").len(), 2);
            assert!(found(&store, "stale").is_empty());
            let conn = open_for_reading(&dir.join("transcripts.db")).unwrap();
            let shape: i64 = conn.query_row("SELECT v FROM said_meta WHERE k = 'index'", [], |row| row.get(0)).unwrap();
            let columns: i64 = conn.query_row("SELECT count(*) FROM pragma_table_info('piece_fts2')", [], |row| row.get(0)).unwrap();
            let older: i64 = conn.query_row("SELECT count(*) FROM sqlite_master WHERE name IN ('said', 'piece_fts', 'said_upto')", [], |row| row.get(0)).unwrap();
            assert_eq!((shape, columns, older), (said::INDEX_VERSION, 3, 0));
            // An older hub run since (its tables back): read again once more.
            drop(store);
            as_index_v1(&dir);
            let conn = open_for_writing(&dir.join("transcripts.db")).unwrap();
            let entries: i64 = conn.query_row("SELECT count(*) FROM said2", [], |row| row.get(0)).unwrap();
            assert_eq!(entries, 0, "made again from the pieces");
            assert_eq!(said::behind(&conn).unwrap().in_order().len(), 1);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Catching up a step at a time, the most recently active thread
        /// first: a thread behind is read in order to its end, then leaves;
        /// nothing is indexed twice.
        #[test]
        fn a_store_from_index_v1_is_caught_up_newest_first_a_step_at_a_time() {
            let dir = scratch("find-catch-up");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let threads: Vec<ThreadId> = (0..3).map(|_| ids.id(1)).collect();
            seed(&dir.join("transcripts.db"), &node, &threads, 10, 77).unwrap();
            let conn = open_for_writing(&dir.join("transcripts.db")).unwrap();
            conn.execute_batch("DELETE FROM said2; DELETE FROM piece_fts2; DELETE FROM said_upto2; UPDATE thread SET last_at = 900 WHERE id = 2;").unwrap();
            let mut behind = said::behind(&conn).unwrap();
            assert_eq!(behind.in_order(), vec![(2, 0), (3, 0), (1, 0)], "the latest active first, then the newest");
            assert_eq!(said::catch_up(&conn, &mut behind, 4).unwrap(), 4);
            assert_eq!(behind.in_order(), vec![(2, 4), (3, 0), (1, 0)], "the first, a step in");
            assert_eq!(said::catch_up(&conn, &mut behind, 1_000).unwrap(), 26);
            assert!(behind.is_empty());
            assert!(said::behind(&conn).unwrap().is_empty(), "read to the end");
            let entries: i64 = conn.query_row("SELECT count(*) FROM said2", [], |row| row.get(0)).unwrap();
            assert_eq!(entries, 6, "each thread's message and its one streamed block");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A store of index v1 opened with a consult still running: before
        /// its index has caught up, the thread's consults are read from its
        /// pieces, so an orphan is settled and a replay answered at once;
        /// after, from the index, the same.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_store_from_index_v1_consult_recovery() {
            let dir = scratch("find-consults");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (thread, member): (ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1));
            let consult = |seq: u64, state: pill_proto::transcript::ConsultState, answer: Option<&str>| EntryFrame {
                entry: Some(EntryBody::Consult {
                    consult_id: "cns_1".into(),
                    model: "a-model".into(),
                    harness: None,
                    effort: None,
                    role: None,
                    role_name: None,
                    question: "Is the plan sound?".into(),
                    read_only: false,
                    blocking: true,
                    started_at: Some(2_500),
                    state,
                    answer: answer.map(str::to_owned),
                    error: None,
                    duration_ms: None,
                    turn: 1,
                }),
                ..text(&thread, seq, 7, matches!(state, pill_proto::transcript::ConsultState::Running), "")
            };
            {
                let (store, _out, _marks) = store(&dir, &node);
                hand(&store, &node, vec![message(&thread, 1, 2_000, &member, "ask a model"), consult(2, pill_proto::transcript::ConsultState::Running, None)]).await;
                // A second consult, done.
                let done = EntryFrame { block: 9, ..consult(3, pill_proto::transcript::ConsultState::Done, Some("Yes.")) };
                hand(&store, &node, vec![done]).await;
                store.flush().await;
            }
            as_index_v1(&dir);
            let conn = open_for_writing(&dir.join("transcripts.db")).unwrap();
            assert_eq!(said::behind(&conn).unwrap().in_order().len(), 1, "the index is made again");
            let before = said::consults_of(&conn, &thread).unwrap();
            assert_eq!(before.iter().map(|(open, _)| *open).collect::<Vec<_>>(), vec![true, false], "the running one open, from the pieces");
            assert!(matches!(&before[0].1, EntryBody::Consult { state: pill_proto::transcript::ConsultState::Running, .. }));
            assert!(matches!(&before[1].1, EntryBody::Consult { answer: Some(answer), .. } if answer == "Yes."));
            let mut behind = said::behind(&conn).unwrap();
            said::catch_up(&conn, &mut behind, 1_000).unwrap();
            assert_eq!(said::consults_of(&conn, &thread).unwrap(), before, "the index says the same");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A private key across the edge of two chunks: Memory's searches
        /// and Find each redact the whole entry, so no line of it is shown.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_key_across_a_chunks_edge_is_never_shown() {
            let dir = scratch("find-key-edge");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (thread, member): (ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1));
            let (store, _out, _marks) = store(&dir, &node);
            let body: String = (0..40).map(|n| format!("MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC{n:04}abcdef\n")).collect();
            let key = format!("-----BEGIN PRIVATE KEY-----\n{body}-----END PRIVATE KEY-----\n");
            let lead = "filler words go here ".repeat(1_500);
            let text = format!("{lead}\n{key}the deployed release is live\n{}", "tail words ".repeat(200));
            let begins = text.find("-----BEGIN").unwrap();
            assert!(begins < said::CHUNK && begins + key.len() > said::CHUNK, "across the first chunk's edge");
            hand(&store, &node, vec![message(&thread, 1, 2_000, &member, &text)]).await;
            store.flush().await;
            let leaks = |shown: &str| shown.contains("MIIEvQ") || shown.contains("END PRIVATE");
            let (memory, _) = store.search_threads(&said::match_all("deployed release").unwrap(), &[(thread.clone(), None)], None, 5).unwrap();
            assert_eq!(memory.len(), 1);
            assert!(!leaks(&memory[0].snippet) && !leaks(&memory[0].excerpt), "{memory:?}");
            assert!(memory[0].excerpt.contains(pill_record::redact::PRIVATE_KEY), "{}", memory[0].excerpt);
            let recall = found(&store, "deployed release");
            assert_eq!(recall.len(), 1);
            assert!(!leaks(&recall[0].snippet) && !leaks(&recall[0].text), "{recall:?}");
            let page = store.find(&query("deployed release", &[&thread])).unwrap();
            assert_eq!(page.hits.len(), 1);
            assert!(!leaks(&page.hits[0].snippet), "{}", page.hits[0].snippet);
            assert!(store.find(&query("MIIEvQ", &[&thread])).unwrap().hits.is_empty(), "a secret's words are never found");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Memory's searches give each long entry once, however many of its
        /// chunks hold the words, before their limit; words all wanted are
        /// found together in one chunk, or across two chunks' edge within
        /// what each repeats of the one before, never far apart in one entry.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn memory_finds_a_long_entry_once_and_by_words_in_a_chunk() {
            let dir = scratch("find-memory-chunks");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (thread, member): (ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1));
            let (store, _out, _marks) = store(&dir, &node);
            // A long entry with `zebra` in every chunk, `alpha` only at its
            // start and `omega` only at its end.
            let long = format!("alpha {} omega", "zebra crossing ahead ".repeat(8_000));
            assert!(long.len() > 4 * said::CHUNK);
            // `kestrel` before the first chunk's end, `osprey` after it:
            // both in the second chunk, which repeats the first's end.
            let lead = "filler ".repeat((said::CHUNK - 40) / 7);
            let edge = format!("{lead}{}kestrel {}osprey {}", " ".repeat(said::CHUNK - 40 - lead.len()), "pad ".repeat(15), "tail ".repeat(100));
            let kestrel = edge.find("kestrel").unwrap();
            let osprey = edge.find("osprey").unwrap();
            assert!(kestrel < said::CHUNK && osprey > said::CHUNK && osprey + 6 - kestrel < said::OVERLAP, "across the first chunk's edge, within its overlap");
            hand(
                &store,
                &node,
                vec![message(&thread, 1, 2_000, &member, &long), message(&thread, 2, 3_000, &member, "a zebra here"), message(&thread, 3, 4_000, &member, "another zebra"), message(&thread, 4, 5_000, &member, &edge)],
            )
            .await;
            store.flush().await;
            let newest = store.search(&said::match_all("zebra").unwrap(), 0, 3).unwrap();
            assert_eq!(newest.iter().map(|hit| hit.seq).collect::<Vec<_>>(), vec![3, 2, 1], "each entry once, never its chunks: {newest:?}");
            let best = store.search(&said::match_all("zebra").unwrap(), 3, 0).unwrap();
            assert_eq!(best.iter().map(|hit| hit.seq).collect::<std::collections::BTreeSet<_>>().len(), 3, "{best:?}");
            let (threads, more) = store.search_threads(&said::match_all("zebra").unwrap(), &[(thread.clone(), None)], None, 3).unwrap();
            assert_eq!((threads.iter().map(|hit| hit.seq).collect::<Vec<_>>(), more), (vec![3, 2, 1], false));
            // Within one chunk, and across an edge within its overlap.
            assert_eq!(store.search(&said::match_all("zebra crossing").unwrap(), 5, 5).unwrap().len(), 1);
            let across = store.search(&said::match_all("kestrel osprey").unwrap(), 5, 5).unwrap();
            assert_eq!(across.iter().map(|hit| hit.seq).collect::<Vec<_>>(), vec![4], "{across:?}");
            let (threads, _) = store.search_threads(&said::match_all("kestrel osprey").unwrap(), &[(thread.clone(), None)], None, 5).unwrap();
            assert_eq!(threads.len(), 1);
            // Far apart in one long entry, in no chunk together: found by
            // its words whole, once, its snippet where the first one is.
            let far = store.search(&said::match_all("alpha omega").unwrap(), 5, 5).unwrap();
            assert_eq!(far.iter().map(|hit| hit.seq).collect::<Vec<_>>(), vec![1], "{far:?}");
            assert!(far[0].snippet.starts_with("[alpha]") && far[0].found_by == "both", "{:?}", far[0]);
            let (threads, _) = store.search_threads(&said::match_all("alpha omega").unwrap(), &[(thread.clone(), None)], None, 5).unwrap();
            assert_eq!(threads.iter().map(|hit| hit.seq).collect::<Vec<_>>(), vec![1]);
            // Found in a chunk too: given once, by the chunk.
            let both = store.search(&said::match_all("zebra omega").unwrap(), 5, 5).unwrap();
            assert_eq!(both.iter().map(|hit| hit.seq).collect::<Vec<_>>(), vec![1], "{both:?}");
            assert!(store.search(&said::match_all("alpha zebrafish").unwrap(), 5, 5).unwrap().is_empty());
            // Any of the words: the chunks alone.
            let any = store.search(&said::match_any(&["alpha".into(), "kestrel".into()]).unwrap(), 5, 5).unwrap();
            assert_eq!(any.iter().map(|hit| hit.seq).collect::<Vec<_>>(), vec![4, 1]);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// `threads.search`'s query reads the threads allowed from their
        /// JSON once (`MATERIALIZE allowed`), each to its row by `thread`'s
        /// index, and finds each hit's thread among them by an index (`SEARCH
        /// a USING AUTOMATIC ...`): never `json_each` again for each hit, nor
        /// every allowed thread scanned for each, nor a hit scored. Each hit
        /// is read from `entry` by its row (`SEARCH s USING INTEGER PRIMARY
        /// KEY`), never `said2` walked by its time instead.
        #[test]
        fn threads_search_reads_the_threads_allowed_once() {
            let dir = scratch("threads-search-plan");
            let conn = open_for_writing(&dir.join("transcripts.db")).unwrap();
            for words in ["web", "web.run", "kestrel OR osprey"] {
                let query = if words.contains(" OR ") { said::match_any(&["kestrel".into(), "osprey".into()]).unwrap() } else { said::match_all(words).unwrap() };
                let (sql, query_binds) = said::threads_sql(&query);
                assert!(!sql.contains("bm25"), "{words}: never scored: {sql}");
                let (none, empty, most): (Option<i64>, &str, i64) = (None, "[]", 6);
                let more: [(&str, &dyn rusqlite::ToSql); 4] = [(":allowed", &empty), (":after_at", &none), (":after_id", &none), (":most", &most)];
                let plan: Vec<(i64, i64, String)> = conn
                    .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                    .unwrap()
                    .query_map(said::named(&query_binds, &more).as_slice(), |row| Ok((row.get(0)?, row.get(1)?, row.get(3)?)))
                    .unwrap()
                    .map(Result::unwrap)
                    .collect();
                eprintln!("{words}: {plan:?}");
                let root = plan.iter().find(|(_, _, step)| step == "MATERIALIZE allowed").unwrap_or_else(|| panic!("{words}: allowed materialized: {plan:#?}")).0;
                let mut within = std::collections::HashSet::from([root]);
                for (id, parent, _) in &plan {
                    if within.contains(parent) {
                        within.insert(*id);
                    }
                }
                let json_each: Vec<_> = plan.iter().filter(|(_, _, step)| step.starts_with("SCAN j ") || step.contains("json_each")).collect();
                assert!(!json_each.is_empty() && json_each.iter().all(|(id, _, _)| within.contains(id)), "{words}: json_each read inside MATERIALIZE allowed alone: {plan:#?}");
                assert!(plan.iter().any(|(id, _, step)| !within.contains(id) && step.starts_with("SEARCH a USING AUTOMATIC")), "{words}: each hit's thread found by an index: {plan:#?}");
                assert!(plan.iter().any(|(id, _, step)| !within.contains(id) && step.starts_with("SEARCH s USING INTEGER PRIMARY KEY")), "{words}: each hit read from `entry` by its row: {plan:#?}");
                assert!(!plan.iter().any(|(_, _, step)| step.starts_with("SCAN a")), "{words}: the threads allowed never scanned for each hit: {plan:#?}");
                assert!(plan.iter().any(|(id, _, step)| within.contains(id) && step.contains("sqlite_autoindex_thread_1")), "{words}: each allowed thread found by `thread`'s own index: {plan:#?}");
            }
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// `threads.search` over thousands of threads allowed and thousands
        /// of hits (the 27 s timeout's shape: `web.run` in a project of
        /// thousands of threads): the same page by page as every entry the
        /// scored index finds ([`said::entry_ids`]) held to the threads, their
        /// floors and Memory's kinds, newest first, long entries found by
        /// their words whole too; each page answered fast.
        #[test]
        fn threads_search_over_thousands_of_threads_and_hits_is_exact_and_fast() {
            const THREADS: usize = 2_000;
            const ENTRIES: usize = 6_000;
            const LONG: usize = 12;
            let dir = scratch("threads-search-scale");
            let conn = open_for_writing(&dir.join("transcripts.db")).unwrap();
            let mut ids = IdGen::new();
            let member: pill_proto::MemberId = ids.id(5);
            let mut threads: Vec<(i64, ThreadId)> = Vec::with_capacity(THREADS);
            for _ in 0..THREADS {
                let thread: ThreadId = ids.id(1);
                conn.execute("INSERT INTO thread (thread) VALUES (?1)", [thread.as_str()]).unwrap();
                threads.push((conn.last_insert_rowid(), thread));
            }
            let spoken = |text: String| Some(EntryBody::Message { from: MessageFrom::Member { member: member.clone() }, text, mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None });
            conn.execute_batch("BEGIN").unwrap();
            let mut index = said::Indexer::default();
            for n in 0..ENTRIES {
                let (t, _) = &threads[n % THREADS];
                // Two entries to each `at`, so the cursor's id decides.
                let at = 10_000 + (n / 2) as i64;
                let entry = match n % 10 {
                    // Not Memory's: never found.
                    9 => Some(EntryBody::Action { label: format!("web.run call {n}"), state: ActionState::Done, output: None, job: None, subagent: None, category: None, tool_id: None, visibility: None, integration: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new() }),
                    8 => Some(EntryBody::Text { text: format!("the agent ran web.run again {n}") }),
                    _ => spoken(format!("checked the web.run result {n}")),
                };
                index.add(*t, 1 + (n / THREADS) as u64, at, 0, entry.as_ref(), None);
            }
            // Long entries, `web` in their first chunk alone and `run` in their
            // last: found by `web.run` through their words whole.
            let filler = "lorem ipsum dolor sit amet ".repeat(said::CHUNK * 2 / 27);
            for n in 0..LONG {
                let (t, _) = &threads[n * 7];
                index.add(*t, 100 + n as u64, 20_000 + n as i64, 0, spoken(format!("web {filler} run")).as_ref(), None);
            }
            index.flush(&conn, &said::Due::default()).unwrap();
            conn.execute_batch("COMMIT").unwrap();
            let mut behind = said::behind(&conn).unwrap();
            while !behind.is_empty() {
                said::catch_up(&conn, &mut behind, said::STEP).unwrap();
            }
            let longs: i64 = conn.query_row("SELECT count(*) FROM said2 WHERE long = 1", [], |row| row.get(0)).unwrap();
            assert_eq!(longs, LONG as i64, "each long entry kept by its words whole too");

            // Three in four threads allowed, every other one from a floor; a
            // thread asked for twice, from its lowest floor; one unknown.
            let floor = 11_000;
            let mut allowed: Vec<(ThreadId, Option<Millis>)> = threads.iter().take(THREADS * 3 / 4).enumerate().map(|(n, (_, thread))| (thread.clone(), (n % 2 == 1).then_some(floor))).collect();
            allowed.push((threads[1].1.clone(), Some(floor + 2_000)));
            allowed.push((threads[3].1.clone(), None));
            allowed.push((ids.id(1), None));
            let mut floors: HashMap<ThreadId, Option<Millis>> = HashMap::new();
            for (thread, since) in &allowed {
                floors.entry(thread.clone()).and_modify(|f| *f = f.zip(*since).map(|(a, b)| a.min(b))).or_insert(*since);
            }

            for words in ["web.run", "web"] {
                let query = said::match_all(words).unwrap();
                // What it should give: every entry the scored index finds, held
                // to the threads asked for and their floors, Memory's kinds,
                // newest first.
                let found: std::collections::HashSet<i64> = said::entry_ids(&conn, &query).unwrap().into_iter().collect();
                let mut want: Vec<(Millis, i64, String, u64)> = Vec::new();
                let mut rows = conn.prepare("SELECT s.id, t.thread, s.seq, s.first_at, s.at, s.kind FROM said2 s JOIN thread t ON t.id = s.t").unwrap();
                for row in rows.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?, row.get::<_, i64>(3)?, row.get::<_, i64>(4)?, row.get::<_, String>(5)?))).unwrap() {
                    let (id, thread, seq, first_at, at, kind) = row.unwrap();
                    let Some(since) = floors.get(&ThreadId::parse(&thread).unwrap()) else { continue };
                    if found.contains(&id) && said::MEMORY_KINDS.contains(&format!("'{kind}'")) && since.is_none_or(|since| first_at >= since) {
                        want.push((at, id, thread, seq as u64));
                    }
                }
                want.sort_by_key(|a| std::cmp::Reverse((a.0, a.1)));
                assert!(want.len() > 2_000, "{words}: thousands of hits: {}", want.len());
                assert!(want.iter().filter(|(at, ..)| *at >= 20_000).count() >= LONG / 2, "{words}: long entries among them");

                let (mut got, mut cursor, mut pages) = (Vec::new(), None, 0);
                let mut slowest = std::time::Duration::ZERO;
                loop {
                    let started = std::time::Instant::now();
                    let (hits, more) = said::search_threads(&conn, &query, &allowed, cursor, 500).unwrap();
                    slowest = slowest.max(started.elapsed());
                    pages += 1;
                    assert!(hits.iter().all(|hit| hit.snippet.contains("[web]")), "{words}: marked");
                    got.extend(hits.iter().map(|hit| (hit.at, hit.id, hit.thread.to_string(), hit.seq)));
                    if !more {
                        break;
                    }
                    let last = hits.last().unwrap();
                    cursor = Some((last.at, last.id));
                }
                assert_eq!(got.len(), want.len(), "{words}");
                assert!(got == want, "{words}: the same hits, in the same order, over {pages} pages");
                eprintln!("{words}: {} hits over {pages} pages, slowest page {slowest:?}", got.len());
                assert!(slowest < std::time::Duration::from_secs(2), "{words}: a page in {slowest:?}");
            }
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A long entry's words whole are its runs once each, punctuation
        /// around them cut away and kept within, so a query's word of
        /// `_`-joined parts still finds them together.
        #[test]
        fn a_long_entrys_words_are_kept_once_each() {
            assert_eq!(said::distinct_words("The db_password, the DB_PASSWORD (again) and x.\n-- x --"), "The\ndb_password\nagain\nand\nx\n");
            assert_eq!(said::distinct_words(" \n,;: "), "");
        }

        /// How many entries are due a row of their words whole, and how
        /// many have one.
        fn long_rows(dir: &Path) -> (i64, i64) {
            let conn = open_for_reading(&dir.join("transcripts.db")).unwrap();
            let due: i64 = conn.query_row("SELECT count(*) FROM long_due2", [], |row| row.get(0)).unwrap();
            let long: i64 = conn.query_row("SELECT count(*) FROM said2 WHERE long = 1", [], |row| row.get(0)).unwrap();
            (due, long)
        }

        /// A block streamed past one chunk is read whole once it stops (its
        /// turn ends), never on each write while it grows: until then its
        /// chunks alone find it. One the hub stopped with is read whole as
        /// the store opens again. Taken back, its words whole go with it.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_streamed_long_block_is_found_across_its_chunks_once_it_stops() {
            let dir = scratch("find-long-stream");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (ended, cut): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
            let head = format!("heron {}", "reed water ".repeat(4_000));
            let more = format!("{} egret", "mud bank ".repeat(4_000));
            let far = || said::match_all("heron egret").unwrap();
            let end = TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false };
            {
                let (store, _out, _marks) = store(&dir, &node);
                for thread in [&ended, &cut] {
                    hand(&store, &node, vec![text(thread, 1, 7, true, &head)]).await;
                    store.flush().await;
                    hand(&store, &node, vec![text(thread, 2, 7, true, &more)]).await;
                    store.flush().await;
                }
                // Growing: its chunks alone, and its words whole as they
                // were (the head), find it.
                assert!(store.search(&far(), 5, 5).unwrap().is_empty());
                assert!(store.search(&said::match_all("heron reed").unwrap(), 5, 5).unwrap().len() == 2);
                assert_eq!(long_rows(&dir).0, 2, "both due");
                hand(&store, &node, vec![mark(&ended, 3, end.clone())]).await;
                store.flush().await;
                let hits = store.search(&far(), 5, 5).unwrap();
                assert_eq!(hits.iter().map(|hit| (hit.thread.clone(), hit.seq, hit.kind.as_str())).collect::<Vec<_>>(), vec![(ended.clone(), 1, "text")]);
                assert_eq!(long_rows(&dir), (1, 2), "the ended one settled; the other still due");
            }
            // The hub stopped while the other grew: read whole on opening.
            let (store, _out, _marks) = store(&dir, &node);
            store.index_settled().await;
            let found: std::collections::BTreeSet<String> = store.search(&far(), 5, 5).unwrap().into_iter().map(|hit| hit.thread.to_string()).collect();
            assert_eq!(found, [ended.to_string(), cut.to_string()].into_iter().collect());
            assert_eq!(long_rows(&dir), (0, 2));
            // Taken back: gone, its words whole too.
            hand(&store, &node, vec![retract(&ended, 4, 7)]).await;
            store.flush().await;
            assert_eq!(store.search(&far(), 5, 5).unwrap().iter().map(|hit| hit.thread.clone()).collect::<Vec<_>>(), vec![cut.clone()]);
            assert_eq!(long_rows(&dir), (0, 1));
            let conn = open_for_reading(&dir.join("transcripts.db")).unwrap();
            let rows: i64 = conn.query_row("SELECT count(*) FROM long_fts2 WHERE long_fts2 MATCH 'heron'", [], |row| row.get(0)).unwrap();
            assert_eq!(rows, 1);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Long entries due that do not fit a write (more than it settles, or
        /// reads) are left to settle between writes, never dropped; a thread
        /// is asked for its due entries through `long_due2`'s own index.
        #[test]
        fn long_entries_that_do_not_fit_a_write_are_settled_between_writes() {
            let dir = scratch("find-long-later");
            let conn = open_for_writing(&dir.join("transcripts.db")).unwrap();
            let plan: Vec<String> = conn.prepare(&format!("EXPLAIN QUERY PLAN {}", said::DUE_OF)).unwrap().query_map([1], |row| row.get(3)).unwrap().map(Result::unwrap).collect();
            assert!(plan.iter().any(|step| step.contains("long_due2_t")) && !plan.iter().any(|step| step.contains("TEMP B-TREE")), "{plan:?}");
            let member: pill_proto::MemberId = IdGen::new().id(5);
            let long = format!("heron {} egret", "reed water ".repeat(4_000));
            let mut index = said::Indexer::default();
            let mut threads = Vec::new();
            for n in 0..10 {
                conn.execute("INSERT INTO thread (thread) VALUES (?1)", [format!("thr_01JD00000000000000000000{n:02}")]).unwrap();
                let t = conn.last_insert_rowid();
                threads.push(t);
                let entry = Some(EntryBody::Message { from: MessageFrom::Member { member: member.clone() }, text: long.clone(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None });
                index.add(t, 1, 1, 0, entry.as_ref(), None);
            }
            index.flush(&conn, &said::Due::default()).unwrap();
            let mut behind = said::behind(&conn).unwrap();
            assert!(behind.is_empty());
            // As if each had grown since, and stopped in one write.
            conn.execute_batch("INSERT INTO long_due2 (id, t) SELECT id, t FROM said2; UPDATE said2 SET long = 0;").unwrap();
            behind.due = said::Due::load(&conn).unwrap();
            let mut index = said::Indexer::default();
            for t in &threads {
                index.touch(*t);
            }
            conn.execute_batch("BEGIN").unwrap();
            let flushed = index.flush(&conn, &behind.due).unwrap();
            conn.execute_batch("COMMIT").unwrap();
            let due = |conn: &Connection| -> i64 { conn.query_row("SELECT count(*) FROM long_due2", [], |row| row.get(0)).unwrap() };
            assert_eq!((flushed.later.len(), due(&conn)), (2, 2), "eight settled in the write, two left: {flushed:?}");
            assert_eq!(flushed.due.values().sum::<i64>(), -8);
            behind.took(flushed);
            assert!(!behind.is_empty() && threads.iter().filter(|t| behind.due.has(**t)).count() == 2);
            // Between writes: the rest.
            said::catch_up(&conn, &mut behind, said::STEP).unwrap();
            assert!(behind.is_empty() && due(&conn) == 0 && threads.iter().all(|t| !behind.due.has(*t)));
            assert_eq!(said::entry_ids(&conn, &said::match_all("heron egret").unwrap()).unwrap().len(), 10);
            // A thread with nothing due: a write touching it asks nothing.
            let mut index = said::Indexer::default();
            index.touch(threads[0]);
            let flushed = index.flush(&conn, &behind.due).unwrap();
            assert!(flushed.due.is_empty() && flushed.later.is_empty());
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A long block whose last words come in the write that ends its turn,
        /// or closes it, is settled then (or left for between writes), never
        /// kept as still growing.
        #[test]
        fn a_long_block_stopped_in_the_write_that_grows_it_is_settled() {
            let dir = scratch("find-long-stopped");
            let conn = open_for_writing(&dir.join("transcripts.db")).unwrap();
            let head = EntryBody::Text { text: format!("heron {}", "reed water ".repeat(4_000)) };
            let more = EntryBody::Text { text: format!("{} egret", "mud bank ".repeat(4_000)) };
            for (n, how) in ["ended", "closed", "neither"].into_iter().enumerate() {
                conn.execute("INSERT INTO thread (thread) VALUES (?1)", [format!("thr_01JD00000000000000000000{n:02}")]).unwrap();
                let t = conn.last_insert_rowid();
                let mut index = said::Indexer::default();
                index.add(t, 1, 1, 7, Some(&head), None);
                index.flush(&conn, &said::Due::default()).unwrap();
                // Its last words, and its end, in one write.
                let mut index = said::Indexer::default();
                index.add(t, 2, 2, 7, Some(&more), None);
                match how {
                    "ended" => index.ended(t),
                    "closed" => index.closed(t, 7),
                    _ => {}
                }
                conn.execute_batch("BEGIN").unwrap();
                let flushed = index.flush(&conn, &said::Due::default()).unwrap();
                conn.execute_batch("COMMIT").unwrap();
                let due: i64 = conn.query_row("SELECT count(*) FROM long_due2 d JOIN said2 s ON s.id = d.id WHERE s.t = ?1", [t], |row| row.get(0)).unwrap();
                let found = said::entry_ids(&conn, &said::match_all("heron egret").unwrap()).unwrap().len();
                if how == "neither" {
                    assert_eq!((due, flushed.due.values().sum::<i64>()), (1, 1), "still growing: due, and found by its chunks alone");
                } else {
                    assert!(flushed.later.is_empty() && flushed.due.values().sum::<i64>() == 0 && due == 0, "{how}: {flushed:?}");
                    assert_eq!(found, n + 1, "{how}: found by its words whole");
                }
            }
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// The last words of a long block sent with its turn's end: settled
        /// with no later write, and found across its chunks.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_long_blocks_last_words_sent_with_its_end_are_settled() {
            let dir = scratch("find-long-last");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let thread: ThreadId = ids.id(1);
            let end = TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false };
            let (store, _out, _marks) = store(&dir, &node);
            hand(&store, &node, vec![text(&thread, 1, 7, true, &format!("heron {}", "reed water ".repeat(4_000)))]).await;
            store.flush().await;
            hand(&store, &node, vec![text(&thread, 2, 7, false, &format!("{} egret", "mud bank ".repeat(4_000))), mark(&thread, 3, end)]).await;
            store.flush().await;
            store.index_settled().await;
            assert_eq!(long_rows(&dir), (0, 1));
            assert_eq!(store.search(&said::match_all("heron egret").unwrap(), 5, 5).unwrap().len(), 1);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Ten threads whose long blocks stop in one write all settle, with
        /// no restart: what does not fit the write settles between writes.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn ten_threads_ending_long_blocks_at_once_all_settle() {
            let dir = scratch("find-long-ten");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let threads: Vec<ThreadId> = (0..10).map(|_| ids.id(1)).collect();
            let head = format!("heron {}", "reed water ".repeat(4_000));
            let more = format!("{} egret", "mud bank ".repeat(4_000));
            let end = TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false };
            let (store, _out, _marks) = store(&dir, &node);
            for thread in &threads {
                hand(&store, &node, vec![text(thread, 1, 7, true, &head)]).await;
                store.flush().await;
                hand(&store, &node, vec![text(thread, 2, 7, true, &more)]).await;
                store.flush().await;
            }
            assert_eq!(long_rows(&dir).0, 10, "all due");
            hand(&store, &node, threads.iter().map(|thread| mark(thread, 3, end.clone())).collect()).await;
            store.flush().await;
            store.index_settled().await;
            assert_eq!(long_rows(&dir), (0, 10));
            assert_eq!(store.search(&said::match_all("heron egret").unwrap(), 20, 20).unwrap().len(), 10);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A store of index v4 (chunks, no words whole) gains what v5 adds in
        /// place: nothing is read again from the pieces, and its long
        /// entries are read whole as it opens.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_store_from_index_v4_gains_long_entries_in_place() {
            let dir = scratch("find-migrate-v4");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (thread, member): (ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1));
            let long = format!("alpha {} omega", "zebra crossing ahead ".repeat(4_000));
            {
                let (store, _out, _marks) = store(&dir, &node);
                hand(&store, &node, vec![message(&thread, 1, 2_000, &member, &long), message(&thread, 2, 3_000, &member, "alpha and omega, short")]).await;
                store.flush().await;
            }
            let entries = |conn: &Connection| -> Vec<(i64, String)> { conn.prepare("SELECT id, key FROM said2 ORDER BY id").unwrap().query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().map(Result::unwrap).collect() };
            let before = {
                // As a hub of index v4 left it.
                let conn = Connection::open(dir.join("transcripts.db")).unwrap();
                conn.execute_batch("DROP TABLE long_fts2; DROP TABLE long_due2; ALTER TABLE said2 DROP COLUMN long; UPDATE said_meta SET v = 4 WHERE k = 'index';").unwrap();
                entries(&conn)
            };
            let (store, _out, _marks) = store(&dir, &node);
            store.index_settled().await;
            let conn = open_for_reading(&dir.join("transcripts.db")).unwrap();
            let shape: i64 = conn.query_row("SELECT v FROM said_meta WHERE k = 'index'", [], |row| row.get(0)).unwrap();
            assert_eq!(shape, said::INDEX_VERSION);
            assert_eq!(entries(&conn), before, "kept, never made again");
            assert_eq!(long_rows(&dir), (0, 1));
            let far = store.search(&said::match_all("alpha omega").unwrap(), 5, 5).unwrap();
            assert_eq!(far.iter().map(|hit| hit.seq).collect::<Vec<_>>(), vec![2, 1], "{far:?}");
            // Opened again: nothing more to do.
            drop(store);
            let conn = open_for_writing(&dir.join("transcripts.db")).unwrap();
            assert!(said::behind(&conn).unwrap().is_empty());
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// An ask or a page shown again is found where it was last shown.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_page_shown_again_is_found_where_it_was_last_shown() {
            let dir = scratch("find-reshown");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (thread, member, page): (ThreadId, pill_proto::MemberId, pill_proto::PageId) = (ids.id(1), ids.id(1), ids.id(1));
            let (store, _out, _marks) = store(&dir, &node);
            let shown = |seq: u64| EntryFrame { entry: Some(EntryBody::Page { page: page.clone() }), ..text(&thread, seq, 0, false, "") };
            hand(&store, &node, vec![shown(1), message(&thread, 2, 2_000, &member, "see the plan above")]).await;
            store.flush().await;
            hand(&store, &node, vec![shown(3)]).await;
            store.flush().await;
            let ask = FindQuery { scopes: vec![FindScope { thread: Some(thread.clone()), titled: vec![(page.to_string(), "Quarterly plan".into())], ..FindScope::default() }], ..query("quarterly", &[]) };
            let found = store.find(&ask).unwrap();
            assert_eq!(found.hits.iter().map(|hit| (hit.seq, hit.last_seq, hit.kind.as_str())).collect::<Vec<_>>(), vec![(3, 3, "page")]);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Accents are dropped as the index drops them: Vietnamese and
        /// Romanian ones too; a letter of its own (`ł`) is kept, as the index
        /// keeps it.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn find_drops_the_accents_the_index_drops() {
            assert_eq!(crate::past::folded("Việt Ștefan ȚARĂ Łódź µs"), "viet stefan tara łodz μs");
            let dir = scratch("find-accents");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (thread, member): (ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1));
            let (store, _out, _marks) = store(&dir, &node);
            hand(&store, &node, vec![message(&thread, 1, 2_000, &member, "Đã xong việc ở Hà Nội với Ștefan, then Łódź")]).await;
            store.flush().await;
            for (needle, seqs) in [("viec", vec![1]), ("VIỆC", vec![1]), ("stefan", vec![1]), ("Łódź", vec![1]), ("lodz", vec![])] {
                let page = store.find(&query(needle, &[&thread])).unwrap();
                assert_eq!(page.hits.iter().map(|hit| hit.seq).collect::<Vec<_>>(), seqs, "{needle}");
            }
            let hits = store.search(&said::match_all("viec stefan").unwrap(), 5, 5).unwrap();
            assert!(hits.len() == 1 && hits[0].snippet.contains("[việc]") && hits[0].snippet.contains("[Ștefan]"), "{hits:?}");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// An Arabic or Hebrew word is found after the letters joined before
        /// it (`الكتاب`, `וּבַבית`), even where it is found as a word too.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn find_finds_arabic_and_hebrew_words_after_their_prefixes() {
            let dir = scratch("find-clitics");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (thread, member): (ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1));
            let (store, _out, _marks) = store(&dir, &node);
            hand(
                &store,
                &node,
                vec![
                    message(&thread, 1, 1_000, &member, "قرأت كتاب جديد"),
                    message(&thread, 2, 2_000, &member, "أين الكتاب؟"),
                    message(&thread, 3, 3_000, &member, "وبالكتاب صور"),
                    message(&thread, 4, 4_000, &member, "הלכתי הביתה"),
                    message(&thread, 5, 5_000, &member, "ובבית שלי"),
                    message(&thread, 6, 6_000, &member, "בית חדש"),
                ],
            )
            .await;
            store.flush().await;
            for (needle, seqs) in [("كتاب", vec![3, 2, 1]), ("בית", vec![6, 5, 4])] {
                let page = store.find(&query(needle, &[&thread])).unwrap();
                assert!(!page.scanned, "{needle}: through the index");
                assert_eq!(page.hits.iter().map(|hit| hit.seq).collect::<Vec<_>>(), seqs, "{needle}");
            }
            assert!(said::find_terms("كتاب").unwrap().contains("\"الكتاب\"*"));
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// The window and the excerpt of a long entry are cut from the part
        /// around its first match alone, and are what the whole would give.
        #[test]
        fn a_long_entrys_window_and_excerpt_are_cut_around_its_match() {
            let text = format!("{} the osprey rotation runs weekly {}", "lead words ".repeat(5_000), "tail words ".repeat(5_000));
            let query = said::match_all("osprey").unwrap();
            let shown = said::marked_window(&text, &query);
            assert_eq!(shown, said::whole_window(&text, &query));
            assert!(shown.starts_with('…') && shown.ends_with('…') && shown.contains("the [osprey] rotation"), "{shown}");
            let excerpt = said::excerpt(&text, &query);
            assert!(excerpt.starts_with('…') && excerpt.ends_with('…') && excerpt.contains("the osprey rotation runs weekly"), "{excerpt}");
            assert_eq!(excerpt.chars().count(), said::EXCERPT + 2);
            // Near the end: as much as fits, before it.
            let late = format!("{} the osprey", "lead words ".repeat(5_000));
            let excerpt = said::excerpt(&late, &query);
            assert!(excerpt.ends_with("the osprey") && excerpt.chars().count() == said::EXCERPT + 1, "{excerpt}");
            assert_eq!(said::marked_window(&late, &query), said::whole_window(&late, &query));
            // None: its start.
            let none = said::marked_window(&text, &said::match_all("zebra").unwrap());
            assert!(none.starts_with("lead words") && none.ends_with('…'), "{none}");
            assert_eq!(none, said::whole_window(&text, &said::match_all("zebra").unwrap()));
        }

        /// An entry whose 256th chunk, cut whole, opens as a rolling tail
        /// does: read back as it was, never with that chunk's overlap twice.
        #[test]
        fn a_last_chunk_that_opens_as_a_rolling_tail_is_rolled() {
            let dir = scratch("find-tail-mark");
            let conn = open_for_writing(&dir.join("transcripts.db")).unwrap();
            conn.execute("INSERT INTO thread (thread) VALUES ('thr_01JD0000000000000000000001')", []).unwrap();
            conn.execute("INSERT INTO said2 (t, key, seq, last_seq, block, first_at, at, kind, speaker) VALUES (1, 'b1', 1, 1, 1, 0, 0, 'text', 'agent')", []).unwrap();
            let mut text = "word ".repeat(said::CHUNKS_MOST * (said::CHUNK - said::OVERLAP) / 5);
            let starts: Vec<usize> = said::chunked(&text).iter().map(|chunk| chunk.as_ptr() as usize - text.as_ptr() as usize).collect();
            assert!(starts.len() >= said::CHUNKS_MOST, "{}", starts.len());
            text.truncate(starts[said::CHUNKS_MOST - 1] + said::CHUNK / 2);
            text.replace_range(starts[said::CHUNKS_MOST - 1]..starts[said::CHUNKS_MOST - 1] + 5, "\n…\n");
            let chunks = said::chunked(&text);
            assert!(chunks.len() == said::CHUNKS_MOST && chunks[said::CHUNKS_MOST - 1].starts_with("\n…\n"));
            assert_eq!(said::put_chunks(&conn, 1, 1, 0, &text).unwrap(), said::CHUNKS_MOST);
            assert!(said::text_of(&conn, 1).unwrap() == text, "read back as it was");
            // A rolling tail still reads as one.
            text.push_str(&"more ".repeat(said::CHUNK / 5));
            assert_eq!(said::put_chunks(&conn, 1, 1, 0, &text).unwrap(), said::CHUNKS_MOST);
            let back = said::text_of(&conn, 1).unwrap();
            assert!(back.ends_with("more ") && back.matches("\n…\n").count() == 2, "the mark written, and the one the text had");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// An entry past 8 MB on one line, its words parted by spaces of
        /// more than one byte: its rolling tail is cut on a character's
        /// boundary, never inside one.
        #[test]
        fn a_rolling_tail_of_one_long_line_is_cut_between_characters() {
            let dir = scratch("find-tail-line");
            let conn = open_for_writing(&dir.join("transcripts.db")).unwrap();
            conn.execute("INSERT INTO thread (thread) VALUES ('thr_01JD0000000000000000000001')", []).unwrap();
            conn.execute("INSERT INTO said2 (t, key, seq, last_seq, block, first_at, at, kind, speaker) VALUES (1, 'b1', 1, 1, 1, 0, 0, 'text', 'agent')", []).unwrap();
            for space in ['\u{3000}', '\u{00a0}'] {
                let text: String = (0..2_300_000).map(|n| format!("w{}{space}", n % 10)).collect();
                assert!(text.len() > said::CHUNKS_MOST * said::CHUNK && !text.contains('\n'));
                said::put_chunks(&conn, 1, 1, 0, &text).unwrap();
                let whole = said::text_of(&conn, 1).unwrap();
                assert!(whole.contains("\n…\n") && whole.ends_with(space), "a rolling tail");
            }
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A rare phrase of common words: the index gives many candidates
        /// the phrase is not in; a page reads only so many, and its cursor
        /// goes on from there to the hit.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_page_of_candidates_without_the_phrase_ends_and_goes_on() {
            let dir = scratch("find-page-budget");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (thread, member): (ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1));
            let (store, _out, _marks) = store(&dir, &node);
            let mut pieces = vec![message(&thread, 1, 2_000, &member, "keep the store routine tidy")];
            pieces.extend((2..=301).map(|seq| message(&thread, seq, 2_000 + seq as i64, &member, "a routine visit to the store")));
            hand(&store, &node, pieces).await;
            store.flush().await;
            let mut ask = query("store routine", &[&thread]);
            ask.scan_most = Some(100);
            let (mut seen, mut pages) = (Vec::new(), 0);
            loop {
                let page = store.find(&ask).unwrap();
                pages += 1;
                assert!(!page.scanned, "the index's candidates, never a scan: {page:?}");
                seen.extend(page.hits.iter().map(|hit| hit.seq));
                if !page.has_more {
                    break;
                }
                assert!(!page.total_exact && page.next.is_some_and(|next| !next.scan), "{page:?}");
                ask.cursor = page.next;
                assert!(pages < 10, "it goes on");
            }
            assert_eq!(seen, vec![1]);
            assert!(pages >= 4, "300 candidates without it, at most 100 a page, then the hit: {pages}");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// What the index cannot look for by a word's start is found by
        /// reading each entry: a script written without spaces, a word
        /// inside a word, punctuation alone; a page reads only so many
        /// entries, and its cursor goes on from there.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn find_reads_each_entry_for_what_no_words_start_finds() {
            let dir = scratch("find-scan");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (thread, member): (ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1));
            let (store, _out, _marks) = store(&dir, &node);
            let said = ["我爱北京天安门", "الكتاب على الطاولة", "the address is 0x4a2f here", "match x => y :: z", "nothing to see"];
            let pieces: Vec<EntryFrame> = said.iter().enumerate().map(|(n, words)| message(&thread, n as u64 + 1, 2_000 + n as i64, &member, words)).collect();
            hand(&store, &node, pieces).await;
            store.flush().await;
            for (needle, seq) in [("北京", 1), ("4a2f", 3), ("=>", 4), ("::", 4)] {
                let page = store.find(&query(needle, &[&thread])).unwrap();
                assert_eq!(page.hits.iter().map(|hit| hit.seq).collect::<Vec<_>>(), vec![seq], "{needle}: {page:?}");
                assert!(page.scanned && page.total_exact && page.total_matches == 1, "{needle}: {page:?}");
                assert!(page.hits[0].snippet.contains(&format!("[{needle}]")), "{needle}: {}", page.hits[0].snippet);
            }
            // A word's start: the index, never a scan; an Arabic word after
            // its article too.
            let page = store.find(&query("addr", &[&thread])).unwrap();
            assert!(!page.scanned && page.hits.len() == 1);
            let page = store.find(&query("كتاب", &[&thread])).unwrap();
            assert!(!page.scanned && page.hits.iter().map(|hit| hit.seq).collect::<Vec<_>>() == vec![2], "{page:?}");
            // Two entries a page: on from where it stopped.
            let mut spaced = query(" ", &[&thread]);
            spaced.scan_most = Some(2);
            let mut seen = Vec::new();
            let mut pages = 0;
            loop {
                let page = store.find(&spaced).unwrap();
                pages += 1;
                assert!(page.scanned && !page.total_exact, "{page:?}");
                seen.extend(page.hits.iter().map(|hit| hit.seq));
                if !page.has_more {
                    break;
                }
                assert_eq!(page.next.map(|next| next.scan), Some(true));
                spaced.cursor = page.next;
            }
            assert_eq!((seen, pages), (vec![5, 4, 3, 2], 3), "each entry with a space once, newest first");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Candidates without the needle and a match only inside a word:
        /// where the totals read every candidate, the first page reads each
        /// entry instead; where there are more than they read, the pages of
        /// candidates say nothing was found yet, and the one that reads the
        /// last of them reads each entry from the start.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn find_reads_each_entry_once_no_candidate_holds_the_needle() {
            let dir = scratch("find-unfound");
            let mut ids = IdGen::new();
            let node: NodeId = ids.id(1);
            let (few, many, member): (ThreadId, ThreadId, pill_proto::MemberId) = (ids.id(1), ids.id(1), ids.id(1));
            {
                let conn = open_for_writing(&dir.join("transcripts.db")).unwrap();
                fill(&conn, &many, 6_000, 6_000, "plover");
            }
            let (store, _out, _marks) = store(&dir, &node);
            let mut pieces: Vec<EntryFrame> = (1..=100).map(|seq| message(&few, seq, 2_000 + seq as i64, &member, "a routine visit to the store")).collect();
            pieces.push(message(&few, 101, 3_000, &member, "the restore routine ran"));
            hand(&store, &node, pieces).await;
            hand(&store, &node, vec![message(&many, 6_001, 9_000, &member, "the restore routine ran")]).await;
            store.flush().await;
            // 100 candidates, all counted: the first page reads each entry.
            // The totals stop counting at `FIND_COUNT_TIME` (20 ms), which a
            // busy machine can pass: then the page says it goes on, nothing
            // found yet, and is asked again until one counts them all. Only
            // a page that took that long may stop short.
            let mut ask = query("store routine", &[&few]);
            ask.scan_most = Some(30);
            let began = Instant::now();
            let page = loop {
                let asked = Instant::now();
                let page = store.find(&ask).unwrap();
                let took = asked.elapsed();
                if page.scanned {
                    break page;
                }
                assert!(took >= Duration::from_millis(20), "100 candidates not all counted, after only {took:?}: {page:?}");
                assert!(page.hits.is_empty() && page.has_more && !page.total_exact && page.next.is_some_and(|next| next.unfound && !next.scan), "{page:?}");
                assert!(began.elapsed() < Duration::from_secs(60), "no first page counted all 100 candidates: {page:?}");
            };
            assert_eq!(page.hits.iter().map(|hit| hit.seq).collect::<Vec<_>>(), vec![101], "{page:?}");
            // 6,000, more than the totals read: on through the candidates,
            // nothing found yet, then each entry from the start.
            let mut ask = query("store routine", &[&many]);
            ask.scan_most = Some(1_000);
            let (mut seen, mut carried) = (Vec::new(), 0);
            loop {
                let page = store.find(&ask).unwrap();
                seen.extend(page.hits.iter().map(|hit| hit.seq));
                if !page.scanned {
                    assert!(page.hits.is_empty() && page.has_more && page.next.is_some_and(|next| next.unfound && !next.scan), "{page:?}");
                    // Below the page before, so the pages end, however many
                    // a busy machine's time splits them into.
                    assert!(ask.cursor.is_none_or(|before| page.next.is_some_and(|next| next.id < before.id)), "it goes on: {page:?}");
                    carried += 1;
                }
                if !page.has_more || !seen.is_empty() {
                    assert!(page.scanned, "{page:?}");
                    break;
                }
                ask.cursor = page.next;
            }
            assert_eq!(seen, vec![6_001]);
            assert!(carried >= 5, "6,000 candidates, at most 1,000 a page: {carried}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
