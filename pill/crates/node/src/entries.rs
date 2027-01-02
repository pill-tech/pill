//! One ordered list per thread, built from the engine's two streams.
//!
//! The engine has no single stream that is ordered, complete and resumable.
//! It has two that each lack something:
//!
//! - the **run journal**: every event of the agent, in order, each with a
//!   number, with the whole of what a tool was given and returned. It holds
//!   no message a person or another thread sent.
//! - the **transcript watch**: the messages, in their place between the
//!   agent's replies, but only a short line for each tool call and no number
//!   to resume from.
//!
//! [`Merge`] takes both and gives one list of numbered pieces: messages from
//! the transcript, everything the agent did from the journal, and a mark
//! where each turn begins and ends. It is plain code with no engine in it, so
//! it is tested by feeding it events.
//!
//! Two more things come out of the same streams. What the harness asks
//! in the middle of a turn (for an answer, or before it does something) is
//! an `ask` entry, open until it is answered or withdrawn. And how much of
//! its context the thread has used rides on the transcript watch: it is
//! handed on as it changes. A compaction the harness says itself (the
//! engine's `compacted` event, `AgentEvent::Compacted`) is a `compaction`
//! entry at once, with what set it off; a sharp fall in the context used is
//! taken for one only as a fallback, for a harness that never says its own.
//!
//! Streamed text is gathered and cut into pieces about every 50 ms by the
//! caller ([`Merge::flush_text`]); pieces of one block share its number.
//!
//! [`MergeState`] is all of it that must outlive the node. It is kept in the
//! same step as the pieces it produced, so after a crash the journal is read
//! again from exactly the event after the last piece kept.

use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};

use pill_proto::transcript::{ActionCategory, ActionRowHint, ActionState, ActionVisibility, CODE_MODE_IMAGES_KEPT, CODE_MODE_STEPS_KEPT, CODE_MODE_TOOLS_KEPT, CodeModeStepSummary, EntryBody, MessageFrom, Progress, SubagentRun};
use pill_proto::wire::{ActionDetail, AskAnswer, AskDetail, AskKind, AskQuestion, AskState, CodeModeCallDetail, EntryFrame, SubagentTraceItem, SubagentTraceKind, TurnEnd, TurnMark, TurnOutcome};
use pill_proto::{AskId, Millis, ThreadId, TurnId};
use zeron_proto::QuestionOrigin;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::action_label::{self, NarratedAction};
use crate::row_hint;

/// A piece of streamed text is cut when it reaches this size, without
/// waiting for the clock.
const TEXT_CUT_BYTES: usize = 16 * 1024;

/// The context in use has fallen to this share of what it was, or less: the
/// thread was compacted. The guess for a harness that never says so itself
/// (a `compacted` event, [`Merge::compacted`]); the use reported from one
/// model request to the next can dip a little by itself, so a small fall is
/// not one.
const COMPACTED_TO_TENTHS: u64 = 7;

/// Why a turn a warm process left open was ended by the node.
pub const LOST_TURN_WHY: &str = "the turn ended without a result";

/// How deep subagents under one call are kept, the one at the top being 1.
/// What a deeper one does counts toward the deepest one kept.
pub const MAX_SUBAGENT_DEPTH: usize = 8;

/// How many subagents are kept under the one at the top of a call. What
/// one more does counts toward the deepest one already kept above it.
pub const MAX_SUBAGENT_NODES: usize = 64;

/// How many subagents past the depth or count kept are remembered under one
/// call, each with the run it counts toward, so its own traffic (tagged with
/// the call that started it alone) is still counted. Past it, a deeper one's
/// traffic is not counted.
pub const MAX_SUBAGENT_FOLDED: usize = 256;

/// How many entries said from outside the journal are kept findable by
/// their key. Past it one is let go: the oldest of those closed, or, if
/// all are open, the oldest. Said again, it is said anew.
pub const MAX_EXTERNAL_BLOCKS: usize = 256;

/// How many calls whose subagent may work on after they returned are kept
/// findable. Past it one is let go: the oldest whose subagent said its own
/// end, else the oldest never heard from since its call returned, else the
/// oldest still working, said ended as its call did.
pub const MAX_RETURNED_SUBAGENTS: usize = 32;

/// How many of a call's subagent calls are remembered as counted
/// ([`OpenAction::seen`]): past it the oldest is let go, so a subagent that
/// works for hours keeps no more. One let go and said again is counted again.
pub const MAX_SEEN_IDS: usize = 1024;

/// A compaction marked before the context it left was known: its block,
/// what it held before, and what set it off, so the fall reported after it
/// fills in the after on the same block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingCompaction {
    pub block: u64,
    pub before: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<String>,
}

/// A sharp fall in the context in use ([`COMPACTED_TO_TENTHS`]) that a harness
/// which says its own compactions has said nothing of yet: what was in use
/// before it, what it left, and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextDrop {
    pub was: u64,
    pub is: u64,
    pub at: Millis,
}

/// What of the merge is kept on disk.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MergeState {
    /// The last sequence number given.
    #[serde(default)]
    pub seq: u64,
    /// The last block number given.
    #[serde(default)]
    pub block: u64,
    /// The last journal event whose pieces are all in the list.
    #[serde(default)]
    pub journal: u64,
    /// How many times the thread's journal was removed and begun again
    /// from its first event (the retention sweep, `crate::retention`), its
    /// events numbered from one again: what keeps their usage keys apart
    /// from the earlier journals' (`crate::run_usage::Seen`). Zero, and left
    /// out, for a journal never removed.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub journal_era: u64,
    /// The retention sweep is removing the thread's journal on purpose
    /// (`crate::store::Store::begin_journal_restart`): a follower finding it
    /// shorter than [`MergeState::journal`] reads the next from its start.
    /// Without it, a shorter journal is one a crash cut, and where the list
    /// was is kept. Left out when not set.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub journal_restarting: bool,
    #[serde(default)]
    pub turn_open: bool,
    /// The harness said it wrote this turn's prompt into its own session
    /// (`promptPersisted`): told with the turn's end, so the hub carries on
    /// in that session rather than send the message again. Cleared as a
    /// turn opens and taken by its end. Left out when not set.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub prompt_persisted: bool,
    /// When the open turn opened, in milliseconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_opened_at: Option<Millis>,
    /// Actions still running, by the engine's id for the tool call.
    #[serde(default)]
    pub actions: BTreeMap<String, OpenAction>,
    /// Calls that started a subagent and have returned, by the engine's id:
    /// a spawn that returns at once (a background agent) goes on working,
    /// between turns and into the next, and what it does still shows on its
    /// call. Kept past its turn; one still working is said ended when its
    /// turn is cut, its process is gone or a new session replaces it. Once
    /// settled, only what it shows is kept ([`OpenAction::compact`]). At most
    /// [`MAX_RETURNED_SUBAGENTS`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub returned: BTreeMap<String, OpenAction>,
    /// The block of each helper's entry in this thread, by helper.
    #[serde(default)]
    pub helpers: BTreeMap<String, u64>,
    /// The last error the agent reported in the open turn, or since the
    /// last one ended (a turn the harness began on its own opens only at
    /// its end).
    #[serde(default)]
    pub error: Option<String>,
    /// Messages in the list that no turn has taken up yet.
    #[serde(default)]
    pub waiting: Vec<String>,
    /// Messages the open turn is answering.
    #[serde(default)]
    pub in_turn: Vec<String>,
    /// Those of them that start a turn and were shown while this one, begun
    /// with no message, was open: its agent is not known to have read them.
    /// The engine puts a message in the mailbox of a process that is up
    /// whatever that process does, and it may end before its agent looks.
    /// Each is let go as the agent says it took it (`steered`), or with the
    /// turn.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<String>,
    /// The open turn has the message that started it.
    #[serde(default)]
    pub turn_has_opener: bool,
    /// What the harness has asked and not been answered, by the
    /// engine's id for the request.
    #[serde(default)]
    pub asks: BTreeMap<String, OpenAsk>,
    /// The context in use and its limit, as last reported.
    #[serde(default)]
    pub context_used: Option<u64>,
    #[serde(default)]
    pub context_limit: Option<u64>,
    /// The harness the thread's session was started with.
    #[serde(default)]
    pub harness: Option<String>,
    /// The block of each entry said from outside the journal (a consult, a
    /// question between threads), by the key it is said again under: each
    /// time it is said, it is said in the same place. The oldest are let
    /// go past [`MAX_EXTERNAL_BLOCKS`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub external_blocks: BTreeMap<String, u64>,
    /// Those of them last said open: let go only when every one is.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub external_open: BTreeSet<String>,
    /// Steers the node put in the list the moment it accepted them, before
    /// the engine's transcript showed them ([`Merge::steered`]): no turn has
    /// taken any of them up yet, and none has reached the engine as far as
    /// the store knows. Each is let go once the transcript shows it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub early_steers: Vec<String>,
    /// A member's message is among those waiting for the next turn: that
    /// turn's start says a person waits on it, as a member's message in the
    /// list after the last turn's end would.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waiting_member: bool,
    /// The text and thinking blocks the model request in flight has put in
    /// the list so far, oldest first: taken back if the harness abandons
    /// that request and sends it again (`attemptReset`). Let go once the
    /// request's words stand: it called a tool or asked something, a
    /// message or steer came, a session started, the context was compacted,
    /// or its turn started or ended. A message's end alone is no stand: a
    /// harness says it per block (Claude: thinking, then words) while the
    /// request goes on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attempt_blocks: Vec<u64>,
    /// How far the run journal was read when the last turn opened: tells
    /// whether a message given to the engine at a place in the journal had
    /// its turn's start said already ([`Merge::start_of`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_opened_after: Option<u64>,
    /// The leased grant the open turn's harness process was started on, as
    /// the node bound it when the turn opened ([`Senders::run_grant`]):
    /// said with the turn's start and its end, kept across a restart of the
    /// node while the turn is open, and let go as it ends. None for a turn
    /// on no lease. Never a raw token: an account and a digest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_grant: Option<pill_proto::wire::TurnGrant>,
    /// The record's turn the next turn to begin is, as the message that
    /// starts it says ([`HubMessage::turn_id`]): taken up as it begins, so a
    /// turn the node begins by itself after it never has it. Where several
    /// wait, the last asked for's ([`MergeState::waiting_before`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_turn: Option<TurnId>,
    /// The message [`MergeState::waiting_turn`] is of: it is let go with that
    /// message (dropped, refused, or taken into the open turn), never left
    /// for a turn the node begins by itself, and never for another's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_message: Option<String>,
    /// The names of the other messages that still wait to begin a turn, each
    /// with its message, the oldest turn first: [`MergeState::waiting_turn`]
    /// is the last asked for's alone. A turn that begins takes the names of
    /// the messages it takes up, and each left waiting keeps its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting_before: Vec<(String, TurnId)>,
    /// The messages asked for ([`Merge::note_waiting_turn`]) whose turn has
    /// not begun, the last asked for last. One run again is in the list
    /// already and never shown a second time, so nothing else says the turn
    /// that begins is its own: that turn takes it up from here. One not in
    /// the list yet is taken up as it is shown, never from here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub yet_to_begin: Vec<String>,
    /// Those of [`MergeState::yet_to_begin`] a member sent. One run again is
    /// never shown a second time, so [`MergeState::waiting_member`], taken by
    /// the turn it was shown for, says nothing of it: the turn that takes it
    /// up from there says a person waits on it by this. Kept by message, so it
    /// stays with one left waiting as another's turn ends, and goes with one
    /// let go, never left for a turn that is not its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub yet_to_begin_members: Vec<String>,
    /// The record's turn the open turn is: said with its start and its end,
    /// kept across a restart of the node, and let go as it ends. None for a
    /// turn the node began by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<TurnId>,
    /// The record's turn last said ended by its name: never ended twice
    /// ([`Merge::turn_now`]), nor the name of a turn still to begin for a
    /// message the list shows only after it. Kept across a restart of the
    /// node, which may come between that end and the message. Left out until
    /// a named turn ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_turn: Option<TurnId>,
    /// The harness whose session last said a compaction itself (a
    /// `compacted` event in the journal: Claude Code, Codex): while the
    /// thread's session is that harness's, a fall in the context in use is
    /// never taken for one. Unset, and left out, until one is said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compactions_said_by: Option<String>,
    /// The other harnesses that said one in the thread before
    /// [`MergeState::compactions_said_by`] did: back on one of them, no fall
    /// is guessed at either. Apart from it, so a node from before still
    /// reads the state.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub compactions_said_before_by: BTreeSet<String>,
    /// A compaction was said ([`Merge::compacted`]) and the fall in context
    /// it made has not been reported yet: the next fall is that one, never
    /// a compaction of its own. With no before to measure its fall from
    /// (none said, and no figure of this harness's held), the next figure
    /// is what it left, and lets it go.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub compaction_unreported: bool,
    /// The compaction said with no figure for what it left
    /// ([`Merge::compacted`]) whose fall is not reported yet: the block it
    /// was marked in and what it held before, so that fall, when it comes,
    /// fills in its after on the same block. Let go with
    /// [`MergeState::compaction_unreported`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compaction_pending: Option<PendingCompaction>,
    /// The compaction whose fall is not reported yet was carried into the
    /// turn after it ([`Merge::open_turn`]): one said as a turn ends, or
    /// between turns, has its fall reported by the next turn's first
    /// request. Carried once: the turn after that lets it go. A turn that
    /// only opens to end (a refused start) neither carries it nor lets it
    /// go, and a turn on another harness lets it go at once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub compaction_carried: bool,
    /// When a fall in context was last taken for a compaction (the guess,
    /// [`COMPACTED_TO_TENTHS`]): the compaction said within
    /// [`COMPACTION_ECHO_MS`] after it is the same one, and is not said
    /// again. Let go as it is matched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compaction_guessed_at: Option<Millis>,
    /// The last figure was a sharp fall of a harness that says its own
    /// compactions, and none was said for it: the one said within
    /// [`COMPACTION_ECHO_MS`] after it made it (the transcript reached the
    /// node first), and takes its before and after from it. Let go with the
    /// next figure, a fresh session, or another harness.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compaction_drop: Option<ContextDrop>,
    /// The harness that reported the context in use held, when it is not
    /// the one the thread runs on now: a session resumed on another says no
    /// `null` first, and the engine repeats the old figure until the new one
    /// reports its own. No fall is measured from it, and no compaction takes
    /// it for its before. Let go with the next different figure, a fresh
    /// session, or a turn back on the harness it names, whose own it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_prior_harness: Option<String>,
    /// [`MergeState::context_prior_harness`] as a node before it kept it,
    /// naming no harness: read, never written ([`Merge::new`]).
    #[serde(default, skip_serializing)]
    pub context_from_prior_harness: bool,
    /// How many compactions the list has marked for the thread, ever: only
    /// counted up. A harness that shows its model no tool schema until it
    /// reads one (Antigravity) loses the note its session opened with to a
    /// compaction, and is told it again at its next turn
    /// (`crate::store::Store::lazy_note`). Zero, and left out, until one.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub compactions: u64,
    /// How many times a fresh session dropped a context the thread had
    /// measured (`contextUsage: null` with a figure held, [`Merge::forget_context`]):
    /// only counted up. The engine retires a session (silence, a poisoned
    /// or crash-looping process, a restore that timed out) by starting a
    /// new one, which never saw the note a lazy harness's first turn was
    /// told (`crate::store::Store::lazy_note`). A second `null` with no
    /// figure between, or one before any figure, is not counted. Zero, and
    /// left out, until one.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub session_resets: u64,
}

/// How long after a fall in context was taken for a compaction the harness
/// may say that compaction itself: the engine's transcript and its journal
/// reach the node apart, either first.
const COMPACTION_ECHO_MS: Millis = 60_000;

/// The most steers put in the list early that are remembered while the
/// transcript has not shown them: one the engine never shows (a node from
/// before, a message lost with its process) is let go, the oldest first.
const EARLY_STEERS_KEPT: usize = 64;
/// How many steers the agent said it took are kept, with where it said so
/// ([`Merge::next_start_of`]); past that the oldest are let go.
const TAKEN_STEERS_KEPT: usize = 64;

/// Where a turn's start stands in the list ([`Merge::start_of`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartOf {
    /// Nothing is left to say of it: a turn opened since, or the turn that
    /// took the message is over.
    Said,
    /// Something before it is still to be read, or to come.
    Behind,
    /// Everything before it is read, and it is not said.
    Due,
}

/// An ask that is waiting for its answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenAsk {
    pub block: u64,
    pub ask: AskId,
    #[serde(default)]
    pub kind: AskKind,
    #[serde(default)]
    pub questions: Vec<AskQuestion>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OpenAction {
    pub block: u64,
    /// What a member reads while the call runs (`Reading blocks.ts`).
    #[serde(default)]
    pub label: String,
    /// What a member reads once it returned (`Read blocks.ts`): left out for
    /// a call kept by a node from before, whose one label stands for both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done_label: Option<String>,
    /// What kind of thing it did ([`crate::action_label`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<ActionCategory>,
    /// Its tool's canonical id (`read_file`, `board_read`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_id: Option<String>,
    /// [`ActionVisibility::Internal`] for harness plumbing; left out
    /// otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<ActionVisibility>,
    /// The integration it used (`cloudflare`, `com.example.desk`), for its
    /// icon; left out when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integration: Option<String>,
    /// What its folded line says beside its words ([`crate::row_hint`]):
    /// what it is about while it runs; counted, once it returned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_hint: Option<ActionRowHint>,
    /// How its answer is counted for that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tally: Option<row_hint::Tally>,
    /// The command as the harness gave it, for a call that runs one: its
    /// label is what it does, in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    pub tool: String,
    /// The call is the engine's own tool for starting another thread.
    #[serde(default)]
    pub starts_thread: bool,
    /// Helpers started under this call that are still running.
    #[serde(default)]
    pub helpers: Vec<String>,
    /// When the last helper started under this call ended.
    #[serde(default)]
    pub helpers_ended_at: Option<Millis>,
    /// What the node itself told this call, when it was the node that
    /// answered it. The engine passes on what a command returned and
    /// nothing of what any other call did.
    #[serde(default)]
    pub told: Option<String>,
    /// The call started a subagent of the harness's own: what it was asked
    /// and how far it has got, said again with every call it makes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent: Option<SubagentRun>,
    /// The subagent's calls already counted, by their ids, oldest first: a
    /// harness that says a call again as it runs (an update, its start and
    /// its end) counts it once. At most [`MAX_SEEN_IDS`]; let go once its
    /// subagent has settled ([`OpenAction::compact`]).
    #[serde(default, skip_serializing_if = "VecDeque::is_empty")]
    pub seen: VecDeque<String>,
    /// The latest steps' words once done, by their calls' ids, oldest first:
    /// a step said as plumbing after its piece was carried (its trace step
    /// gone from [`SubagentTrace::pending`]) is still found as what a run
    /// last did. At most [`MAX_LABELED_STEPS`]; let go with `seen`.
    #[serde(default, skip_serializing_if = "VecDeque::is_empty")]
    pub labeled: VecDeque<(String, String)>,
    /// The steps that write to someone on a channel and wait for their
    /// answers, oldest first: one answered is let go, what it is said as from
    /// then on kept in `labeled`. At most [`MAX_OUTWARD_STEPS`]; let go with
    /// `seen`.
    #[serde(default, skip_serializing_if = "VecDeque::is_empty")]
    pub outward: VecDeque<OutwardStep>,
    /// Subagents under it past the depth or count kept, by the id of the
    /// call that started each: the id of the run each counts toward.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub folded: BTreeMap<String, String>,
    /// How the call returned, for a subagent that works on after it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<ActionState>,
    /// The subagent was said running again after its call returned: its end
    /// is said too.
    #[serde(default)]
    pub reopened: bool,
    /// The engine chat its call ran in, left draining by a handoff (NH-3):
    /// its subagent works on there, beside the thread's new foreground, so
    /// that foreground's new session or cut turn never ends it. Said ended
    /// as that chat's drain ends ([`Merge::settle_drained`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draining_chat: Option<String>,
    /// The subagent itself said it ended, and has not worked since: the
    /// first let go past [`MAX_RETURNED_SUBAGENTS`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub finished: bool,
    /// The call runs a command (`exec`). Only a command can be left
    /// running in the background while the harness goes on (B132).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_exec: bool,
    /// An Antigravity command its model spoke past: still shown running
    /// until it returns or the turn ends, but no longer holding a message.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub backgrounded: bool,
    /// Its progress moved on and is not said yet: it is said with the next
    /// cut, never between the pieces of streaming text.
    #[serde(skip)]
    pub unsaid: bool,
    /// What its subagent did, step by step, for the inspector: what no piece
    /// carried yet, and how much has been kept. Kept with the rest, so a
    /// restart that reads the journal on from after its last event loses
    /// none of it.
    #[serde(default, skip_serializing_if = "SubagentTrace::is_empty")]
    pub trace: SubagentTrace,
    /// The call runs a Code Mode script
    /// ([`pill_proto::transcript::is_code_mode_call`]): the tools its script
    /// calls are its steps ([`CodeModeRun`]), never calls of their own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub runs_code: bool,
    /// What its Code Mode script did, step by step.
    #[serde(default, skip_serializing_if = "CodeModeRun::is_empty")]
    pub code_mode: CodeModeRun,
    /// The call keeps a secret in the vault, or its script does
    /// (`pill_proto::sealed_args`): what comes back of it is sealed, as a
    /// harness that refuses a call quotes what it was given.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keeps_secret: bool,
    /// Its subagents' calls that do, by the id each is known by, with its
    /// tool: a return says neither. Only those, at most
    /// [`MAX_SECRET_CALLS`]. Never written as `secret_calls`: a node put back
    /// to an earlier version reads a map there, and would let go of the whole
    /// state over one of another shape.
    #[serde(default, rename = "secret_calls_kept", alias = "secret_calls", skip_serializing_if = "SecretCalls::is_empty")]
    pub secret_calls: SecretCalls,
}

/// The most calls that keep a secret remembered of one call's subagents
/// ([`SecretCalls`]).
pub const MAX_SECRET_CALLS: usize = 64;

/// The calls of a call's subagents that keep a secret in the vault, for what
/// comes back of each. It is written with every batch, so it is bounded: past
/// [`MAX_SECRET_CALLS`] the first that returned is let go (a harness may say
/// a return twice, close together), and only then one still running, after
/// which no return of a call it does not know is trusted to hold no secret.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Value")]
pub struct SecretCalls {
    /// Oldest first.
    #[serde(default, skip_serializing_if = "VecDeque::is_empty")]
    calls: VecDeque<SecretCall>,
    /// One was let go before it returned.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    lost: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct SecretCall {
    id: String,
    tool: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    returned: bool,
}

/// As it is written, or as a node from before wrote it (`secret_calls`, each
/// call's tool by its id): which of those returned is not known, so with any
/// there, no return is trusted. Nor with anything else.
impl From<Value> for SecretCalls {
    fn from(kept: Value) -> SecretCalls {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Written {
            #[serde(default)]
            calls: VecDeque<SecretCall>,
            #[serde(default)]
            lost: bool,
        }
        match serde_json::from_value(kept) {
            Ok(Written { calls, lost }) => SecretCalls { calls, lost },
            Err(_) => SecretCalls { lost: true, ..SecretCalls::default() },
        }
    }
}

impl SecretCalls {
    pub fn is_empty(&self) -> bool {
        self.calls.is_empty() && !self.lost
    }

    fn made(&mut self, id: String, tool: &str) {
        let tool = clip_text(tool.to_owned(), CALL_NAME_BYTES);
        if let Some(call) = self.calls.iter_mut().find(|call| call.id == id) {
            (call.tool, call.returned) = (tool, false);
            return;
        }
        self.calls.push_back(SecretCall { id, tool, returned: false });
        while self.calls.len() > MAX_SECRET_CALLS {
            let oldest = self.calls.iter().position(|call| call.returned).unwrap_or(0);
            self.lost |= self.calls.remove(oldest).is_some_and(|call| !call.returned);
        }
    }

    /// The tool of the call `id` that returned, where it keeps a secret, or
    /// may be one let go.
    fn returned(&mut self, id: Option<&str>) -> Option<&str> {
        match self.calls.iter_mut().find(|call| Some(call.id.as_str()) == id) {
            Some(call) => {
                call.returned = true;
                Some(&call.tool)
            }
            None => self.lost.then_some(pill_proto::sealed_args::STORE_TOOL),
        }
    }

    /// Lets go of those that returned.
    fn settle(&mut self) {
        self.calls.retain(|call| !call.returned);
    }
}

/// The most ids of what a Code Mode call's steps made kept on its entry
/// ([`EntryBody::Action::created_entities`]).
pub const CODE_MODE_MADE_KEPT: usize = 16;

/// The most bytes of what one Code Mode step returned, or of what went
/// wrong, kept in its call's detail.
pub const CODE_MODE_OUTPUT_BYTES: usize = 2 * 1024;

/// One step of a Code Mode call: what its entry shows of it, and its words
/// while it runs and whether it is plumbing, to say the call by.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CodeModeStep {
    pub summary: CodeModeStepSummary,
    #[serde(default)]
    pub active: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub internal: bool,
    /// When it started, for how long it took.
    #[serde(default)]
    pub started_at: Millis,
    /// Its own result named something it made ([`created_ids`]). A creating
    /// step that went well without (OpenCode says no output of a step) is
    /// read from its call's own answer as the call ends
    /// ([`CodeModeRun::made_from_answer`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub made: bool,
    /// It keeps a secret in the vault ([`OpenAction::keeps_secret`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keeps_secret: bool,
    /// How its answer is counted for its folded line ([`OpenAction::tally`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tally: Option<row_hint::Tally>,
    /// Its program ended with an error of its own
    /// ([`row_hint::ended_badly`]): its words never say its work done.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ended_badly: bool,
    /// Its answer said nothing went out ([`action_label::unsent`]): what it
    /// is said as from then on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsent: Option<String>,
}

/// What a Code Mode call's script did: the steps kept (at most
/// [`CODE_MODE_STEPS_KEPT`]), each whole for its detail, the tools it
/// called, each once, and what its steps made. Its entry says the steps'
/// summaries on every piece while it runs; the steps whole ride its closing
/// piece's detail alone ([`OpenAction::with_code_mode`]), so what the hub
/// keeps grows with the steps, never with their square.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CodeModeRun {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<CodeModeStep>,
    /// Each step whole, for the closing piece's detail. Never written with
    /// the merge state (up to [`CODE_MODE_STEPS_KEPT`] steps of what each
    /// was given and returned, written again with every batch): a node that
    /// restarts while a script runs closes it with its steps' summaries
    /// alone, which its entry keeps.
    #[serde(skip)]
    pub calls: Vec<CodeModeCallDetail>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub made: Vec<String>,
    /// Steps past those kept: counted, each once, and said as a count
    /// ([`EntryBody::Action::inner_past`]).
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub past: usize,
    /// The pictures its script returned itself, and those of steps past the
    /// ones kept ([`EntryBody::Action::images`]). A kept step's are its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
}

impl CodeModeRun {
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty() && self.calls.is_empty() && self.tools.is_empty() && self.made.is_empty() && self.past == 0 && self.images.is_empty()
    }

    /// Of the pictures `said`, those to keep: each once for the call (the
    /// engine names a chat's picture by its bytes, so one a step returned
    /// and its script showed is one path), at most
    /// [`CODE_MODE_IMAGES_KEPT`] for the call, its steps' counted.
    fn new_images(&self, said: Vec<String>) -> Vec<String> {
        let held: Vec<&String> = self.steps.iter().flat_map(|step| &step.summary.images).chain(&self.images).collect();
        let mut new: Vec<String> = Vec::new();
        for path in said {
            if held.len() + new.len() >= CODE_MODE_IMAGES_KEPT {
                break;
            }
            if !held.contains(&&path) && !new.contains(&path) {
                new.push(path);
            }
        }
        new
    }

    /// Every step still running, said to have failed: its script ended
    /// (returned, was stopped, or its node closed it) with no word of how
    /// the step went, so none is left running on a finished call.
    fn settle_open(&mut self) {
        for step in self.steps.iter_mut().filter(|step| step.summary.ok.is_none()) {
            step.summary.ok = Some(false);
            step.summary.row_hint = None;
        }
        for call in self.calls.iter_mut().filter(|call| call.ok.is_none()) {
            call.ok = Some(false);
            call.error.get_or_insert_with(|| CODE_MODE_UNSETTLED.to_owned());
        }
    }

    /// `made`, kept: once each, never `own` (the thread the call is of: a
    /// step's answer may name it, as `outcome_propose`'s does, and a thread
    /// never made itself), at most [`CODE_MODE_MADE_KEPT`] for the call.
    /// What of them is its step's own (every one but `own`, whether the
    /// call's list had room or had it already).
    fn keep_made(&mut self, made: Vec<String>, own: &str) -> Vec<String> {
        let mine: Vec<String> = made.into_iter().filter(|id| id != own).collect();
        for id in &mine {
            if !self.made.contains(id) && self.made.len() < CODE_MODE_MADE_KEPT {
                self.made.push(id.clone());
            }
        }
        mine
    }

    /// What its creating steps that went well made but never said in their
    /// own result, read from `answer`, the call's own (OpenCode's `execute`
    /// says its steps with no output of their own: what they made is in the
    /// script's answer). Never a guess: for each kind of id those steps make
    /// (`itm_` for `item_file`, …), the answer's ids of that kind not kept
    /// already and not `own` are kept only if there are no more of them than
    /// such steps; more (the answer also lists ids the script only read, as
    /// `items_list` beside `item_file` does) keeps none of that kind. A
    /// missing chip is better than a wrong one.
    fn made_from_answer(&mut self, answer: &str, own: &str) {
        if answer.trim().is_empty() {
            return;
        }
        // Which steps that named nothing make each kind, in order.
        let mut unnamed: Vec<(&'static str, Vec<usize>)> = Vec::new();
        for (at, step) in self.steps.iter().enumerate().filter(|(_, step)| step.summary.ok == Some(true) && !step.made) {
            let Some((_, kinds)) = CREATING_TOOLS.iter().find(|(tool, _)| *tool == step.summary.tool_id) else { continue };
            for kind in kinds.iter() {
                match unnamed.iter_mut().find(|(seen, _)| seen == kind) {
                    Some((_, steps)) => steps.push(at),
                    None => unnamed.push((kind, vec![at])),
                }
            }
        }
        if unnamed.is_empty() {
            return;
        }
        let named = made_ids(answer);
        for (kind, steps) in unnamed {
            let candidates: Vec<String> = named.iter().filter(|id| id.starts_with(kind) && id.as_str() != own && !self.made.contains(id)).cloned().collect();
            if candidates.is_empty() || candidates.len() > steps.len() {
                continue;
            }
            let kept = self.keep_made(candidates, own);
            // Whose each is, where that is plain too: one step's all of
            // them; as many as there are steps, each in its order.
            if let [only] = steps.as_slice() {
                self.steps[*only].summary.created_entities.extend(kept.into_iter().take(CREATED_PER_STEP));
            } else if kept.len() == steps.len() {
                for (at, id) in steps.into_iter().zip(kept) {
                    self.steps[at].summary.created_entities.push(id);
                }
            }
        }
    }

    /// Its steps as the words that say the call ([`action_label::code_mode_observed`]).
    fn observed(&self) -> Vec<action_label::ObservedStep> {
        self.steps
            .iter()
            .map(|step| action_label::ObservedStep { active: step.active.clone(), done: step.summary.label.clone(), category: step.summary.category.unwrap_or(ActionCategory::Other), internal: step.internal, integration: step.summary.integration.clone() })
            .collect()
    }
}

/// The pictures a `toolResult` carried, as the engine kept them (its
/// `previewPaths`: only ever the engine's own copies).
fn result_images(result: &Value) -> Vec<String> {
    result.get("previewPaths").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).filter(|path| !path.is_empty()).map(str::to_owned).collect()
}

/// What a Code Mode step still running when its script ended is said to
/// have come to ([`CodeModeRun::settle_open`]).
pub const CODE_MODE_UNSETTLED: &str = "its script ended before this step said how it went";

/// The tools whose call makes or names something worth a chip, each with
/// the kinds of id it makes (their prefixes), first: the client's
/// `CREATING_TOOLS` and `MADE_KIND` (`attach/entityIds.ts`), so a step of
/// a Code Mode script makes the chips the same call made directly would.
const CREATING_TOOLS: [(&str, &[&str]); 7] = [
    ("outcome_create", &["out_"]),
    ("outcome_propose", &["out_", "ask_"]),
    ("item_file", &["itm_"]),
    ("thread_create", &["thr_"]),
    ("discussion_create", &["thr_"]),
    ("page_create", &["pag_"]),
    ("ask_raise", &["ask_"]),
];

/// The most ids one creating step names (the client's `createdIds` cap).
pub const CREATED_PER_STEP: usize = 4;

/// What a step of `tool_id` (canonical, [`pill_proto::transcript::normalize_inner_tool_id`])
/// made, as the client reads a direct call of it (`createdIds`): from what
/// it returned and what it was given, the ids of the kinds it makes first,
/// then any other its answer names, each once, at most
/// [`CREATED_PER_STEP`]. Nothing for a tool that makes nothing: a step that
/// reads the board or lists items never makes a chip of what it read.
fn created_ids(tool_id: &str, output: &str, input: Option<&Value>) -> Vec<String> {
    let Some((_, kinds)) = CREATING_TOOLS.iter().find(|(tool, _)| *tool == tool_id) else {
        return Vec::new();
    };
    let answered = made_ids(output);
    let given = input.map(|input| made_ids(&input.to_string())).unwrap_or_default();
    let mut all: Vec<(String, bool)> = Vec::new();
    for (id, in_answer) in answered.into_iter().map(|id| (id, true)).chain(given.into_iter().map(|id| (id, false))) {
        if !all.iter().any(|(seen, _)| *seen == id) {
            all.push((id, in_answer));
        }
    }
    let made = |id: &str| kinds.iter().any(|kind| id.starts_with(kind));
    let first = all.iter().filter(|(id, _)| made(id));
    let rest = all.iter().filter(|(id, in_answer)| !made(id) && *in_answer);
    first.chain(rest).take(CREATED_PER_STEP).map(|(id, _)| id.clone()).collect()
}

/// The ids of what Pill made that a step's output names (`itm_…`, `out_…`,
/// `thr_…`, `pag_…`, `ask_…`, each a ULID after its prefix), in order.
fn made_ids(output: &str) -> Vec<String> {
    const PREFIXES: [&str; 5] = ["itm_", "out_", "thr_", "pag_", "ask_"];
    const ULID: usize = 26;
    let crockford = |c: u8| c.is_ascii_digit() || (c.is_ascii_uppercase() && !matches!(c, b'I' | b'L' | b'O' | b'U'));
    let bytes = output.as_bytes();
    let mut found: Vec<String> = Vec::new();
    let mut at = 0;
    while at + 4 + ULID <= bytes.len() {
        let rest = &output[at..];
        let starts = PREFIXES.iter().any(|prefix| rest.starts_with(prefix));
        let before = at.checked_sub(1).map(|b| bytes[b]);
        let fenced = !before.is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_');
        if starts && fenced {
            let body = &bytes[at + 4..at + 4 + ULID];
            let after = bytes.get(at + 4 + ULID).copied();
            if body.iter().all(|b| crockford(*b)) && !after.is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_') {
                let id = output[at..at + 4 + ULID].to_owned();
                if !found.contains(&id) {
                    found.push(id);
                }
                at += 4 + ULID;
                continue;
            }
        }
        // On to the next character's edge.
        at += rest.chars().next().map_or(1, char::len_utf8);
    }
    found
}

/// The file a step of a Code Mode script was about, when it names one.
fn step_path(call: &Value) -> Option<String> {
    let from = |value: Option<&Value>| value.and_then(Value::as_str).map(str::trim).filter(|path| !path.is_empty()).map(str::to_owned);
    match call.get("kind").and_then(Value::as_str) {
        Some("readFile" | "writeFile" | "editFile" | "applyPatch") => from(call.get("path")),
        _ => {
            let input = call.get("input");
            ["path", "file_path", "filePath", "file"].iter().find_map(|key| from(input.and_then(|input| input.get(*key))))
        }
    }
}

/// Count a call of a subagent's once ([`OpenAction::seen`]): `false` when it
/// was counted already. The oldest is let go past [`MAX_SEEN_IDS`].
fn note_seen(seen: &mut VecDeque<String>, key: String) -> bool {
    if seen.contains(&key) {
        return false;
    }
    seen.push_back(key);
    while seen.len() > MAX_SEEN_IDS {
        seen.pop_front();
    }
    true
}

/// The most steps' words kept to find a step's last words by
/// ([`OpenAction::labeled`]): a step is said as plumbing soon after it is
/// first said, or never.
pub const MAX_LABELED_STEPS: usize = 64;

/// Keep a step's words once done ([`OpenAction::labeled`]), replacing what it
/// was said as before; the oldest is let go past [`MAX_LABELED_STEPS`].
fn note_labeled(labeled: &mut VecDeque<(String, String)>, key: &str, done: Option<String>) {
    labeled.retain(|(seen, _)| seen != key);
    if let Some(done) = done {
        labeled.push_back((key.to_owned(), done));
        while labeled.len() > MAX_LABELED_STEPS {
            labeled.pop_front();
        }
    }
}

/// The most steps that write to someone kept for their answers
/// ([`OpenAction::outward`]), all of them in flight: each is kept whole, in
/// the state written with every batch.
pub const MAX_OUTWARD_STEPS: usize = 8;

/// A subagent's step that writes to someone on a channel: said sent as it is
/// made, and said again, whole, once its answer says nothing went out (what
/// is said again of a step replaces all that was kept of it).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutwardStep {
    /// Its call's id, with the subagent's.
    pub key: String,
    /// Its tool's canonical id.
    pub tool_id: String,
    /// What it reads while it runs.
    pub active: String,
    /// Its step in the trace.
    pub item: SubagentTraceItem,
}

/// Keep a step that writes to someone ([`OpenAction::outward`]) as it is said
/// now; the oldest is let go past [`MAX_OUTWARD_STEPS`].
fn note_outward(outward: &mut VecDeque<OutwardStep>, step: OutwardStep) {
    outward.retain(|was| was.key != step.key);
    outward.push_back(step);
    while outward.len() > MAX_OUTWARD_STEPS {
        outward.pop_front();
    }
}

impl OpenAction {
    /// Whether it keeps a secret in the vault: by its own call, seen as it
    /// was made, or by a step of its script.
    fn keeps(&self) -> bool {
        self.keeps_secret || self.code_mode.steps.iter().any(|step| step.keeps_secret)
    }

    /// What came back of it, without a secret it was given to keep
    /// (`pill_proto::sealed_args::seal_return`).
    fn seal_output(&self, failed: bool, output: &mut Option<String>) {
        if let Some(output) = output {
            pill_proto::sealed_args::seal_return(&self.tool, self.keeps(), failed, output);
        }
    }

    /// What a member reads once it returned.
    pub fn settled_label(&self) -> String {
        self.done_label.clone().unwrap_or_else(|| self.label.clone())
    }

    /// Its words as `narrated` says them.
    fn narrated(&mut self, narrated: NarratedAction) {
        self.visibility = narrated.is_internal().then_some(ActionVisibility::Internal);
        self.label = narrated.active;
        self.done_label = Some(narrated.done);
        self.category = Some(narrated.category);
        self.tool_id = Some(narrated.tool_id);
        self.integration = narrated.integration;
    }

    /// What its folded line says of `call`, before it returns. A script's
    /// own line and a subagent's say none: a script's steps say theirs.
    fn hinted(&mut self, call: &Value) {
        let plan = if self.runs_code || self.subagent.is_some() { row_hint::Plan::default() } else { row_hint::plan(call, self.integration.as_deref()) };
        self.row_hint = plan.said();
        self.tally = plan.tally;
    }

    /// Its entry as it stands (`state`): the running words while it runs,
    /// the settled ones once it returned. One that keeps a secret says no
    /// picture, its script's or any step's: no value can be taken out of
    /// one, and a step before the one that kept it may have shown it. Nor
    /// does it say a hint, which a call that failed has none of either: why
    /// it failed is what its line is read for.
    fn entry(&self, state: ActionState, subagent: Option<SubagentRun>) -> EntryBody {
        let hinted = |hint: &Option<ActionRowHint>| if self.keeps() { None } else { hint.clone() };
        let shown = |images: &Vec<String>| if self.keeps() { Vec::new() } else { images.clone() };
        let label = if state == ActionState::Running { self.label.clone() } else { self.settled_label() };
        EntryBody::Action {
            label,
            state,
            output: None,
            job: None,
            subagent,
            category: self.category,
            tool_id: self.tool_id.clone(),
            visibility: self.visibility,
            integration: self.integration.clone(),
            row_hint: if state == ActionState::Failed { None } else { hinted(&self.row_hint) },
            inner_tools: self.code_mode.tools.clone(),
            // A step still running says what it is doing ("Reading
            // package.json"); one that ended, what it did.
            inner_calls: self
                .code_mode
                .steps
                .iter()
                .map(|step| {
                    let label = if step.summary.ok.is_none() && !step.active.is_empty() { &step.active } else { &step.summary.label };
                    CodeModeStepSummary { label: label.clone(), images: shown(&step.summary.images), row_hint: hinted(&step.summary.row_hint), ..step.summary.clone() }
                })
                .collect(),
            created_entities: self.code_mode.made.clone(),
            inner_past: u32::try_from(self.code_mode.past).unwrap_or(u32::MAX),
            images: shown(&self.code_mode.images),
        }
    }

    /// `detail`, its closing piece's, with its Code Mode steps whole, where
    /// its script took any: only the piece that ends the call carries them
    /// (the newest of its block, which stands for the whole); while it runs
    /// its entry's summaries say how far it got. A call with none is said as
    /// it was.
    fn with_code_mode(&self, detail: Option<ActionDetail>) -> Option<ActionDetail> {
        if self.code_mode.calls.is_empty() {
            return detail;
        }
        let mut detail = detail.unwrap_or_else(|| ActionDetail { tool: self.tool.clone(), ..ActionDetail::default() });
        detail.code_mode_calls = self.code_mode.calls.clone();
        Some(detail)
    }

    /// Said as its Code Mode steps say it, once any was seen: what its
    /// script said of itself stands until then.
    fn narrated_by_steps(&mut self) {
        let tool_id = self.tool_id.clone().unwrap_or_default();
        if let Some(narrated) = action_label::code_mode_observed(&self.code_mode.observed(), &tool_id) {
            self.narrated(narrated);
        }
    }

    /// Its subagent works no more as far as is known, and nothing of it waits
    /// to be said.
    fn settled(&self) -> bool {
        !self.reopened && !self.unsaid && !self.trace.due()
    }

    /// Let go of what only tells a call said again from a new one (the calls
    /// counted, those past what is kept, the prints of the trace's calls and
    /// returns): kept with every batch, it would make the state that is
    /// written with each one large for as long as the call is kept. What it
    /// shows, how it ended and how much of its trace was kept stay, so a step
    /// it takes after all is still said on its call.
    fn compact(&mut self) {
        self.seen = VecDeque::new();
        self.labeled = VecDeque::new();
        self.outward = VecDeque::new();
        self.folded = BTreeMap::new();
        self.trace.called = BTreeMap::new();
        self.trace.answered = BTreeMap::new();
        self.secret_calls.settle();
    }
}

/// The most steps of one call's subagents kept for the inspector, nested
/// ones included. Past it only how each ends is kept, and the trace says it
/// stops short.
pub const MAX_TRACE_ITEMS: usize = 500;

/// The most bytes of words and inputs kept of one call's subagents.
pub const MAX_TRACE_BYTES: usize = 512 * 1024;

/// The most bytes of words kept in one step: a long reply, thought or
/// output is cut, its start kept.
pub const TRACE_TEXT_BYTES: usize = 16 * 1024;

/// The most bytes of what a call was given kept in one step, as JSON.
pub const TRACE_INPUT_BYTES: usize = 4 * 1024;

/// While a subagent streams words, what it said is carried at most this
/// often (milliseconds): a step or its end carries it at once.
pub const TRACE_STREAM_MS: Millis = 1_000;

/// What a call's subagents did, kept to be carried beside the call's next
/// piece ([`ActionDetail::subagent_trace`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SubagentTrace {
    /// Steps no piece has carried yet, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<SubagentTraceItem>,
    /// Steps kept so far, carried or waiting.
    #[serde(default)]
    pub items: usize,
    /// Bytes of words and inputs kept so far.
    #[serde(default)]
    pub bytes: usize,
    /// More was done than is kept.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
    /// A piece has said it stops short.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated_said: bool,
    /// When a piece last carried any of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said_at: Option<Millis>,
    /// The calls kept, by the subagent's id for each, with a print of what
    /// was kept of the call: a call said again is kept once, and again only
    /// when it says more (its title, what it was given). No more than the
    /// steps kept.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub called: BTreeMap<String, u64>,
    /// The same for the calls' returns: a fuller return replaces the one
    /// kept.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub answered: BTreeMap<String, u64>,
    /// The last journal event whose steps are in the trace: a journal read
    /// again after a restart (from the first word of text still open) adds
    /// none of them twice.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub traced_to: u64,
    /// Ends of nested subagents kept past the cap, so a subagent said ended
    /// over and over cannot grow the trace without bound.
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub ends_past_cap: usize,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

fn is_zero_usize(n: &usize) -> bool {
    *n == 0
}

/// How many ends past the cap are kept, besides the one the call's own
/// subagent says each time it ends.
const ENDS_PAST_CAP: usize = 16;

/// A stable print of a step's words and input, to tell a call or a return
/// said again with more from one said again the same (FNV-1a).
fn print_of(item: &SubagentTraceItem) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |bytes: &[u8]| {
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    };
    eat(item.label.as_deref().unwrap_or_default().as_bytes());
    eat(item.tool.as_deref().unwrap_or_default().as_bytes());
    eat(item.text.as_deref().unwrap_or_default().as_bytes());
    eat(item.input.as_ref().map(Value::to_string).unwrap_or_default().as_bytes());
    eat(&[u8::from(item.is_error)]);
    hash
}

impl SubagentTrace {
    pub fn is_empty(&self) -> bool {
        self == &SubagentTrace::default()
    }

    /// Whether a piece has something of it to carry.
    fn due(&self) -> bool {
        !self.pending.is_empty() || (self.truncated && !self.truncated_said)
    }

    /// Whether streaming words have waited long enough to be carried.
    fn stream_due(&self, now: Millis) -> bool {
        self.said_at.is_none_or(|said| now.saturating_sub(said) >= TRACE_STREAM_MS)
    }

    /// Keep a step, while there is room. A subagent's end is always kept:
    /// how it ended is what a reader looks for first.
    fn add(&mut self, mut item: SubagentTraceItem) -> bool {
        item.text = item.text.map(|text| clip_text(text, TRACE_TEXT_BYTES));
        item.input = item.input.map(clip_input);
        let size = item.text.as_ref().map_or(0, String::len) + item.input.as_ref().map_or(0, |input| input.to_string().len());
        let full = self.truncated || self.items >= MAX_TRACE_ITEMS || self.bytes + size > MAX_TRACE_BYTES;
        // Past the cap only ends are kept: every one of the call's own
        // subagent, and a few of the ones under it.
        let ending = item.kind == SubagentTraceKind::Done && (item.subagent_id.is_none() || self.ends_past_cap < ENDS_PAST_CAP);
        if full && !ending {
            self.truncated = true;
            return self.due();
        }
        if full {
            self.truncated = true;
            if item.subagent_id.is_some() {
                self.ends_past_cap += 1;
            }
        }
        self.items += 1;
        self.bytes += size;
        self.pending.push(item);
        true
    }

    /// Streamed words of one subagent: added to the step of the same kind
    /// it is still saying, else a new step.
    fn stream(&mut self, kind: SubagentTraceKind, subagent: Option<String>, text: &str, now: Millis) -> bool {
        if text.is_empty() {
            return false;
        }
        // The latest step of this subagent waiting to be carried: words go on
        // it while it says the same kind of thing.
        let latest = self.pending.iter_mut().rev().find(|item| item.subagent_id == subagent);
        if let Some(item) = latest
            && item.kind == kind
        {
            if self.truncated {
                return false;
            }
            let said = item.text.get_or_insert_with(String::new);
            let room = TRACE_TEXT_BYTES.saturating_sub(said.len()).min(MAX_TRACE_BYTES.saturating_sub(self.bytes));
            if room == 0 {
                // A step cut short is not a trace that stops short.
                return false;
            }
            let more = clip_text(text.to_owned(), room);
            self.bytes += more.len();
            said.push_str(&more);
            return true;
        }
        self.add(SubagentTraceItem { subagent_id: subagent, at: now, kind, call_id: None, label: None, tool: None, text: Some(text.to_owned()), input: None, is_error: false, status: None, category: None, visibility: None, integration: None })
    }

    /// The subagent's harness sends the request in flight again
    /// (`attemptReset`): the words its abandoned attempt streamed that no
    /// piece has carried yet go, so the retried words start a step of their
    /// own rather than running on from them. Steps already carried stay: a
    /// piece sent is not taken back.
    fn rewind(&mut self, subagent: &Option<String>) {
        while let Some(at) = self.pending.iter().rposition(|item| &item.subagent_id == subagent)
            && matches!(self.pending[at].kind, SubagentTraceKind::Reply | SubagentTraceKind::Thinking)
        {
            let item = self.pending.remove(at);
            self.items = self.items.saturating_sub(1);
            self.bytes = self.bytes.saturating_sub(item.text.as_ref().map_or(0, String::len));
        }
    }

    /// A call or a return, by its key (the subagent's id for the call, with
    /// the subagent's): kept the first time; said again with more, the step
    /// still waiting is changed in place, else the fuller one is kept anew
    /// (the hub and the client put the two together by the call's id). Said
    /// again the same, nothing.
    fn keyed(&mut self, key: Option<&str>, item: SubagentTraceItem) -> bool {
        let Some(key) = key else {
            return self.add(item);
        };
        let returns = item.kind == SubagentTraceKind::ToolResult;
        let print = print_of(&item);
        let known = if returns { self.answered.get(key) } else { self.called.get(key) };
        match known {
            Some(was) if *was == print => return false,
            None if self.truncated => return false,
            _ => {}
        }
        let first = known.is_none();
        let waiting = self.pending.iter_mut().rev().find(|was| was.kind == item.kind && was.call_id == item.call_id && was.subagent_id == item.subagent_id);
        let changed = match waiting {
            Some(was) if !first => {
                let size = |it: &SubagentTraceItem| it.text.as_ref().map_or(0, String::len) + it.input.as_ref().map_or(0, |input| input.to_string().len());
                let mut item = item;
                item.text = item.text.map(|text| clip_text(text, TRACE_TEXT_BYTES));
                item.input = item.input.map(clip_input);
                item.at = was.at;
                let bytes = self.bytes.saturating_sub(size(was)) + size(&item);
                // A step that says less always lands, though ends kept past
                // the cap may hold the trace over it already.
                if bytes > MAX_TRACE_BYTES && bytes > self.bytes {
                    // No room for what it says more: the step stays as it
                    // was, and the trace says it stops short.
                    self.truncated = true;
                    return self.due();
                }
                self.bytes = bytes;
                *was = item;
                true
            }
            _ => self.add(item),
        };
        if changed {
            if returns {
                self.answered.insert(key.to_owned(), print);
            } else {
                self.called.insert(key.to_owned(), print);
            }
        }
        changed
    }

    /// The steps for a piece to carry, as its detail: `None` when there is
    /// nothing new.
    fn take(&mut self, tool: &str, now: Millis) -> Option<ActionDetail> {
        if !self.due() {
            return None;
        }
        self.said_at = Some(now);
        let truncated = self.truncated;
        self.truncated_said |= truncated;
        Some(ActionDetail {
            tool: tool.to_owned(),
            subagent_trace: std::mem::take(&mut self.pending),
            subagent_trace_truncated: truncated,
            ..ActionDetail::default()
        })
    }
}

/// `text` cut to at most `most` bytes, on a character's edge.
fn clip_text(mut text: String, most: usize) -> String {
    if text.len() > most {
        let mut end = most;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text
}

/// The call a step says it makes, without a secret it keeps in the vault:
/// taken out before the step is named, remembered or cut to a size, since
/// cut it might no longer read as the call it is. And whether it keeps one.
fn call_of(step: &Value) -> (Value, bool) {
    kept_out(step.get("call").cloned().unwrap_or(Value::Null))
}

/// What came back of a subagent's call, sealed as a direct one's is
/// ([`OpenAction::seal_output`]). `kept`: its tool, where it keeps a secret.
fn returned(kept: Option<&str>, failed: bool, mut text: Option<String>) -> Option<String> {
    if let Some(text) = &mut text {
        pill_proto::sealed_args::seal_return(kept.unwrap_or_default(), kept.is_some(), failed, text);
    }
    text
}

/// What a subagent was told, without a call of `secret_store` written out in
/// it (`pill_proto::sealed_args::seal_message`).
fn told(mut text: String) -> String {
    pill_proto::sealed_args::seal_message(&mut text, None);
    text
}

/// Whether a call's return says its command ended with an error of its own,
/// whatever the harness made of it: read for sealing alone.
fn exited_badly(result: &Value) -> bool {
    result.get("exitCode").and_then(Value::as_i64).is_some_and(|code| code != 0)
}

/// `call` without a secret it keeps in the vault, before it is named,
/// remembered or said, and whether it keeps one, or runs a script that does. A
/// subagent whose task tells of the tool does not: what it answers is its own
/// words, and its call stays the spawn it is.
fn kept_out(mut call: Value) -> (Value, bool) {
    if subagent_of(&call).is_some() {
        pill_proto::sealed_args::seal_spawn(&mut call);
        return (call, false);
    }
    let keeps = pill_proto::sealed_args::seal_call("", &mut call);
    (call, keeps)
}

/// The most bytes, as JSON, of each word that names a call
/// ([`clip_fields`]), but the `name` a `tool_run` was given: a call may be
/// written into that whole.
const CALL_NAME_BYTES: usize = 256;

/// What a call was given, cut to [`TRACE_INPUT_BYTES`] as JSON: each long
/// string cut, and past that each field cut to its share, what names the
/// call kept ([`clip_fields`]). So the hub still reads whose data a step
/// holds, and deletes it when that integration is let go of (its
/// `retention::Matcher`).
fn clip_input(mut input: Value) -> Value {
    if input.to_string().len() <= TRACE_INPUT_BYTES {
        return input;
    }
    // Arguments a `tool_run` was sent as text are cut as the object they
    // are: cut as words, they would no longer say what it ran. Nor would a
    // blank `name` beside its `tool`, a `…` put in it: it is emptied, too
    // short for either cut below to put one there.
    let said = |key: &str| input.get(key).and_then(Value::as_str).unwrap_or_default();
    let run = match said("kind") {
        "mcp" => said("server") == pill_proto::tool_run::PILL_SERVER && pill_proto::tool_run::is_run(said("tool")),
        "unknown" => pill_proto::tool_run::is_run(said("name")),
        _ => false,
    };
    if let Some(given) = input.get_mut("input").filter(|_| run) {
        pill_proto::tool_run::ready_to_cut(given);
    }
    fn cut(value: Value) -> Value {
        match value {
            Value::String(text) if text.len() > 1024 => Value::String(format!("{}\u{2026}", clip_text(text, 1024))),
            Value::Array(list) => Value::Array(list.into_iter().take(32).map(cut).collect()),
            Value::Object(map) => Value::Object(map.into_iter().map(|(key, value)| (key, cut(value))).collect()),
            other => other,
        }
    }
    let cut = cut(input);
    if cut.to_string().len() <= TRACE_INPUT_BYTES {
        return cut;
    }
    if let Value::Object(call) = &cut {
        let kept = Value::Object(clip_fields(call, TRACE_INPUT_BYTES, Level::Call));
        if kept.to_string().len() <= TRACE_INPUT_BYTES {
            return kept;
        }
    }
    clip_words(&cut, TRACE_INPUT_BYTES)
}

/// The least [`clip_fields`] cuts an object to: its braces, and the count of
/// what it left out.
const FIELDS_BYTES: usize = 34;

/// Which object of a call [`clip_fields`] cuts.
#[derive(Clone, Copy)]
enum Level {
    /// The engine's call: `{kind, server, tool, input}`, `{kind, name,
    /// input}`, or a kind of its own (`{kind: "todo", items}`).
    Call,
    /// What the tool was given: its own arguments, or, for a `tool_run` with
    /// this many levels of it left to read (not 0), `{name, args}`.
    Given { runs: usize },
}

/// `map`'s fields within `most` bytes as JSON (at least [`FIELDS_BYTES`]).
/// What names the call is kept, each cut only past [`CALL_NAME_BYTES`]: its
/// kind, and its server and tool or its name; under its `input`, an
/// integration's id and profile; through `tool_run`, the tool it ran (up to
/// half the room, where the call is written into it) and the same of that
/// one's arguments. What carries those (`input`, a run's `args`) stays an
/// object, with the room the other fields leave it, and never less than
/// half. Every other field is kept whole where it fits its share, the
/// smallest first, else put in words and cut; any with no room left is
/// counted under `…`.
fn clip_fields(map: &serde_json::Map<String, Value>, most: usize, level: Level) -> serde_json::Map<String, Value> {
    use pill_proto::tool_run::{args_key_in, is_run, name_key_in, PILL_SERVER, RUN_DEPTH};
    let said = |key: &str| map.get(key).and_then(Value::as_str).unwrap_or_default();
    // The key a `tool_run`'s arguments are read from: another beside it is no
    // more than any other field.
    let args = args_key_in(map);
    // And the key it names its tool by.
    let named = name_key_in(map);
    // What names the call, what carries more of it, and the levels of
    // `tool_run` left to read there.
    let (names, carrier, runs): (&[&str], Option<&str>, usize) = match level {
        Level::Call => match said("kind") {
            // Another server's `call_tool` is its own tool.
            "mcp" => (&["kind", "server", "tool"], Some("input"), if said("server") == PILL_SERVER && is_run(said("tool")) { RUN_DEPTH } else { 0 }),
            "unknown" => (&["kind", "name"], Some("input"), if is_run(said("name")) { RUN_DEPTH } else { 0 }),
            _ => (&["kind"], Some("input"), 0),
        },
        Level::Given { runs: 0 } => (&["integration", "profile"], None, 0),
        // An integration's id beside `args` is no run's: only one in them is.
        Level::Given { runs } => (std::slice::from_ref(&named), args, if is_run(said(named)) { runs - 1 } else { 0 }),
    };
    // A field as JSON: its key, `:`, its value and a `,`.
    let size = |key: &str, value: &Value| Value::from(key).to_string().len() + value.to_string().len() + 2;
    // The most its value may be for the field to be within `most`.
    let within = |key: &str, most: usize| most.saturating_sub(Value::from(key).to_string().len() + 2);
    let mut left = most.saturating_sub(FIELDS_BYTES);
    let mut kept = serde_json::Map::new();
    for key in names {
        let Some(value) = map.get(*key).filter(|value| value.is_string()) else { continue };
        let written = *key == named && matches!(level, Level::Given { .. }) && !is_run(said(named));
        let cap = if written { CALL_NAME_BYTES.max(within(key, left / 2)) } else { CALL_NAME_BYTES };
        let value = if value.to_string().len() <= cap { value.clone() } else { clip_words(value, cap) };
        // One there is no room for is cut as any other field is.
        if size(key, &value) <= left {
            left -= size(key, &value);
            kept.insert((*key).to_owned(), value);
        }
    }
    let carried = carrier.and_then(|key| Some((key, map.get(key)?.as_object()?)));
    let is_carried = |key: &str| carried.is_some_and(|(carrier, _)| carrier == key);
    let mut others: Vec<(usize, &String, &Value)> = map.iter().filter(|(key, _)| !kept.contains_key(*key) && !is_carried(key)).map(|(key, value)| (size(key, value), key, value)).collect();
    if let Some((key, inner)) = carried {
        let beside: usize = others.iter().map(|(size, ..)| size).sum();
        let room = within(key, left.saturating_sub(beside).max(left / 2));
        let whole = Value::Object(inner.clone());
        let value = if whole.to_string().len() <= room { Some(whole) } else { (room >= FIELDS_BYTES).then(|| Value::Object(clip_fields(inner, room, Level::Given { runs }))) };
        if let Some(value) = value {
            left -= size(key, &value);
            kept.insert(key.to_owned(), value);
        }
    }
    others.sort_by_key(|(size, ..)| *size);
    let count = others.len();
    let mut out = 0;
    for (at, (whole, key, value)) in others.into_iter().enumerate() {
        let share = left / (count - at);
        let value = if whole <= share { value.clone() } else { clip_words(value, within(key, share)) };
        let size = size(key, &value);
        if size > share {
            out += 1;
            continue;
        }
        left -= size;
        kept.insert(key.clone(), value);
    }
    if out > 0 {
        kept.insert("\u{2026}".to_owned(), Value::from(format!("{out} more")));
    }
    kept
}

/// `value` in words (a string's own, else its JSON), cut to at most `most`
/// bytes as a JSON string, `…` where it stops. Too little room for any
/// word leaves `…` alone.
fn clip_words(value: &Value, most: usize) -> Value {
    let words = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
    // As JSON writes each character (`"` is two bytes, a control up to six).
    let len = |c: char| match c {
        '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
        c if c < ' ' => 6,
        c => c.len_utf8(),
    };
    // Its quotes and the `…`.
    let mut room = most.saturating_sub(2 + '\u{2026}'.len_utf8());
    let mut end = 0;
    for (at, c) in words.char_indices() {
        if len(c) > room {
            break;
        }
        room -= len(c);
        end = at + c.len_utf8();
    }
    Value::String(format!("{}\u{2026}", &words[..end]))
}

/// What the node runs a thread's turn on, as the turn's order said: its
/// harness, and the model where it named one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunsOn {
    pub harness: String,
    pub model: Option<String>,
}

/// Who a message is from. The merge knows the engine's ids only; the node
/// knows which thread each belongs to and what the hub sent.
pub trait Senders {
    /// A message the hub sent this thread, by the id the hub gave it.
    fn hub_message(&self, id: &str) -> Option<HubMessage>;
    /// Split a message one thread's agent sent another into the engine's id
    /// of the sender (empty when not given) and the text.
    fn between_threads(&self, text: &str) -> Option<(String, String)>;
    /// The thread the engine knows by `engine_id`.
    fn thread_of(&self, engine_id: &str) -> Option<ThreadId>;
    /// Whether the hub reads a message of the system's as one
    /// ([`MessageFrom::System`]): a hub from before could not, and would
    /// lose the whole batch a piece holding one came in.
    fn hub_speaks_system_message(&self) -> bool;
    /// Whether a tool call is the engine's tool for starting another thread.
    fn starts_a_thread(&self, call: &Value) -> bool;
    /// An id for an ask the harness has just raised.
    fn new_ask(&self) -> AskId;
    /// Whether what the harness asks is leave to do something, not a
    /// question with an answer of its own.
    /// `origins` says, for each question, who asked it (the engine's
    /// structured mark, never the question's words).
    fn asks_leave(&self, questions: &[AskQuestion], origins: &[QuestionOrigin]) -> bool;
    /// What a member reads for a call of a tool that a tool server offers,
    /// when the node has plain words for it.
    fn tool_label(&self, call: &Value) -> Option<String>;
    /// The answer the node gives by itself, with nobody asked, when what
    /// the harness asks is not a person's to answer.
    fn answers_itself(&self, questions: &[AskQuestion], origins: &[QuestionOrigin]) -> Option<Vec<AskAnswer>>;
    /// Why a turn that ends as interrupted with no word of its own was
    /// cut, when the node knows: it is stopping.
    fn cut_why(&self) -> Option<String>;
    /// Whether the hub asked for the thread's turn to stop (an interrupt, the
    /// end of its processes, or a stop of the node). Asking it again says no
    /// until the hub asks again.
    fn stop_asked(&self) -> bool;
    /// The journal's event `seq` says a session started: a stop that was over
    /// before it is not of the turn it begins, whose end is next. Whether
    /// there was one: the turn stopped has no end to come.
    fn session_started(&self, _seq: u64) -> bool {
        false
    }
    /// The messages asked for since the hub asked for the thread's turn to
    /// stop, where the end the journal says at `seq`, no turn being open, is
    /// that stopped turn's: theirs are still to begin. None where it is not,
    /// or none was. Asked before [`Senders::stop_asked`], which takes the stop.
    fn asked_since_stop(&self, _seq: u64, _interrupted: bool) -> Vec<String> {
        Vec::new()
    }
    /// Whether `message` was asked for since the hub asked for the thread's
    /// turn to stop, that turn's end being still to come: a turn open now is
    /// the stopped one, never that message's.
    fn waits_behind_stop(&self, _message: &str) -> bool {
        false
    }
    /// The leased grant the thread's harness process runs on now, as the
    /// node bound it when the process started
    /// ([`crate::grants::active_turn_grant`]): what a turn opening now runs
    /// on. None where it runs on no lease, or nothing is known of it.
    fn run_grant(&self) -> Option<pill_proto::wire::TurnGrant> {
        None
    }
    /// What the node runs the thread on now: what a turn that opens with no
    /// session of its own said runs on (one that failed as it started, say,
    /// after the thread moved to another harness). None: not known.
    fn runs_on(&self) -> Option<RunsOn> {
        None
    }
    /// The integration a tool server the thread's turn was given serves
    /// (`ResolvedMcpServer::integration`), by the server's name as the
    /// harness calls it: its catalog id or a custom plugin's. None for a
    /// server added by hand, one the hub said nothing of, or none known.
    fn integration_of_server(&self, _server: &str) -> Option<String> {
        None
    }
}

/// A message the hub sent a thread.
pub struct HubMessage {
    pub from: MessageFrom,
    /// Its text, without the opening the node put before it.
    pub text: String,
    /// It was sent into a running turn, not to start one.
    pub steer: bool,
    /// The roles, models or projects it tags.
    pub mentions: Vec<pill_proto::TurnMention>,
    /// The files it carried that the hub keeps, drawn as chips beside it.
    pub files: Vec<pill_proto::transcript::MessageFile>,
    /// The channel it came in on, by its name.
    pub via: Option<String>,
    /// The member wrote it in the app.
    pub in_app: bool,
    /// Who wrote it on its channel, as the hub said: on every channel
    /// message, 1:1 too (the app labels senders in groups alone).
    pub via_from: Option<pill_proto::ChannelAddress>,
    /// The name the channel showed for them, as the provider gave it (made
    /// safe): never a name the record resolved, which the app resolves live.
    pub sender_name: Option<String>,
    /// A hub-initiated compaction's `/compact` ([`pill_proto::wire::StartTurn::compact`]):
    /// seen and answered as any message, never shown.
    pub silent: bool,
    /// Whether `thread.send_attached` wrote it, as the hub said: None from
    /// an older hub, or for one kept before it was said.
    pub attached: Option<bool>,
    /// The record's turn it starts ([`crate::store::MessageRow::turn_id`]).
    pub turn_id: Option<TurnId>,
}

/// What a call to [`Merge::take`] hands over to be kept and sent.
#[derive(Debug, Default)]
pub struct Batch {
    pub pieces: Vec<EntryFrame>,
    /// Ids of the messages that entered the list in this batch.
    pub seen: Vec<String>,
    /// Ids of the messages the engine's transcript showed in this batch: they
    /// reached the engine. A steer put in the list early is seen long before
    /// it arrives, and until then a restart still gives it again.
    pub arrived: Vec<String>,
    /// Ids of the messages whose turn ended in this batch.
    pub answered: Vec<String>,
    /// Ids of the messages whose turn showed output for the first time in
    /// this batch: its harness has their prompts.
    pub showed: Vec<String>,
    /// [`MergeState`] as it must be kept with these pieces, in JSON.
    pub state: String,
    pub turn_started: bool,
    pub turn_ended: Option<TurnOutcome>,
    /// How the turn that ended in this batch ended.
    pub turn_end: Option<TurnEnd>,
    /// The error the turn that ended in this batch ended with, if any: what
    /// tells a crash of its harness (HC-R2) for the node's clean-up.
    pub turn_error: Option<String>,
    /// When the turn that ended in this batch began; `None` for one that
    /// never began (its message refused or cut before it opened).
    pub turn_began: Option<Millis>,
    /// The hub asked for the turn that ended in this batch to stop.
    pub turn_stop_asked: bool,
    /// It was asked to stop, and the next turn was asked for before its end
    /// was read: what the node readied for a turn since is that one's.
    pub next_asked: bool,
    /// The context in use and its limit, when either changed in this batch.
    pub context: Option<(Option<u64>, Option<u64>)>,
}

struct OpenText {
    block: u64,
    thinking: bool,
    text: String,
    /// When the first delta now waiting arrived.
    since: Millis,
    /// The journal number of the first delta now waiting.
    from: u64,
    /// A piece of this block has already gone into the list.
    sent: bool,
}

#[derive(Clone)]
struct Seen {
    id: String,
    user: bool,
    text: String,
}

pub struct Merge {
    thread: ThreadId,
    parent: Option<ThreadId>,
    st: MergeState,
    /// The transcript's entries in order, as last seen.
    order: Vec<Seen>,
    /// Ids of the messages already in the list.
    seen: HashSet<String>,
    text: Option<OpenText>,
    out: Vec<EntryFrame>,
    new_seen: Vec<String>,
    new_arrived: Vec<String>,
    answered: Vec<String>,
    /// The messages [`Batch::showed`] is to name.
    new_showed: Vec<String>,
    /// Those of the open turn it has named. Not kept across a restart: named
    /// again then, which changes nothing.
    showed: Vec<String>,
    /// The messages the agent said it took that the open turn does not have,
    /// or with none open: its next output is a word on them too. One joined a
    /// turn that ended before the agent took it, say. Not kept across a
    /// restart: such a message is then never said to have shown output.
    took: Vec<String>,
    turn_started: bool,
    turn_ended: Option<TurnOutcome>,
    turn_end: Option<TurnEnd>,
    turn_error: Option<String>,
    turn_began: Option<Millis>,
    turn_stop_asked: bool,
    next_asked: bool,
    context_changed: bool,
    /// The state changed with nothing to say (a call kept after it returned
    /// marked as a draining chat's, or let go): written with the next batch
    /// all the same, so the list's stored state never loses it.
    state_changed: bool,
    /// What the node answers by itself: the engine's request and the answers.
    own_answers: Vec<(String, Vec<AskAnswer>)>,
    /// When a subagent's progress last moved on: when it is said.
    progress_at: Millis,
    /// The leased grant the thread's harness process runs on, as last read
    /// ([`Senders::run_grant`]): taken up by the next turn that opens.
    run_grant: Option<pill_proto::wire::TurnGrant>,
    /// Where the journal said the last turn ended, and whether it completed
    /// ([`Merge::next_start_of`]).
    last_end: Option<(u64, bool)>,
    /// The steers the agent said it took (`steered`), and where in the
    /// journal, the oldest first ([`Merge::next_start_of`]).
    taken_steers: std::collections::VecDeque<(String, u64)>,
    /// The messages of the last turn to end that had any, but for one asked
    /// for since in no turn of the record's, or let go of: what says a turn
    /// that named none is over for its message ([`Merge::turn_now`]).
    ended_messages: Vec<String>,
    /// That end was their last: they ran, and are never run again. Not one
    /// cut, nor a run refused.
    ended_for_good: bool,
    /// The names of turns still to begin that another's took the place of
    /// ([`MergeState::waiting_turn`]), each with its message, the oldest
    /// first: a stopped turn whose end comes only after the next was asked
    /// for ends by its own. Let go as a turn runs: those that still wait
    /// then keep theirs in [`MergeState::waiting_before`].
    overtaken: Vec<(String, TurnId)>,
}

impl Merge {
    pub fn new(thread: ThreadId, parent: Option<ThreadId>, mut state: MergeState, seen: HashSet<String>) -> Self {
        // Kept by a node from before: another harness's figure, whose is not
        // known. The empty name is no harness's.
        if std::mem::take(&mut state.context_from_prior_harness) && state.context_prior_harness.is_none() {
            state.context_prior_harness = Some(String::new());
        }
        Self {
            thread,
            parent,
            st: state,
            order: Vec::new(),
            seen,
            text: None,
            out: Vec::new(),
            new_seen: Vec::new(),
            new_arrived: Vec::new(),
            answered: Vec::new(),
            new_showed: Vec::new(),
            showed: Vec::new(),
            took: Vec::new(),
            turn_started: false,
            turn_ended: None,
            turn_end: None,
            turn_error: None,
            turn_began: None,
            turn_stop_asked: false,
            next_asked: false,
            context_changed: false,
            state_changed: false,
            own_answers: Vec::new(),
            progress_at: 0,
            run_grant: None,
            last_end: None,
            taken_steers: std::collections::VecDeque::new(),
            ended_messages: Vec::new(),
            ended_for_good: false,
            overtaken: Vec::new(),
        }
    }

    /// The leased grant the thread's harness process runs on now: what the
    /// next turn to open runs on ([`MergeState::turn_grant`]). A turn
    /// already open keeps the one it opened on.
    pub fn set_run_grant(&mut self, grant: Option<pill_proto::wire::TurnGrant>) {
        self.run_grant = grant;
    }

    pub fn state(&self) -> &MergeState {
        &self.st
    }

    pub fn turn_open(&self) -> bool {
        self.st.turn_open
    }

    /// The run journal read through `seq` with nothing of it merged: events
    /// that end nothing, passed over before anything else is read
    /// ([`crate::threads::ends_no_turn`]). Never back. Kept with the next
    /// batch ([`Self::take`]) even when nothing else comes, so a follower
    /// that stops before the next message never reads them again.
    pub fn pass_journal(&mut self, seq: u64) {
        if seq > self.st.journal {
            self.st.journal = seq;
            self.state_changed = true;
        }
    }

    /// Whether a subagent's progress is waiting to be said.
    pub fn has_progress_waiting(&self) -> bool {
        self.st.actions.values().chain(self.st.returned.values()).any(|action| action.unsaid)
    }

    /// Whether text is waiting to be cut into a piece.
    pub fn has_text_waiting(&self) -> bool {
        self.text.as_ref().is_some_and(|t| !t.text.is_empty())
    }

    /// Whether the harness is waiting for an answer to something it
    /// asked. A turn that waits for a person is not a turn that has stopped.
    pub fn has_open_ask(&self) -> bool {
        !self.st.asks.is_empty()
    }

    /// Whether the open turn has an action that has not returned. A call
    /// that started a thread has returned once that thread runs: it is only
    /// kept open in the list until the thread has ended.
    ///
    /// A command the harness has gone on past (B132: Antigravity leaves a
    /// command it backgrounded open on the wire, often until the turn ends)
    /// has returned too: see [`Merge::background_commands`].
    pub fn action_in_progress(&self) -> bool {
        self.st.turn_open
            && self
                .st
                .actions
                .values()
                .any(|action| action.helpers.is_empty() && action.helpers_ended_at.is_none() && !action.backgrounded)
    }

    /// Antigravity only (B132): agy_acp_server leaves a command it moved to
    /// the background open, often until the turn ends, and its model goes on
    /// speaking. Text or thinking of the thread's own over an open command
    /// backgrounds it. A foreground command that hangs says nothing, so it
    /// still holds; later calls say nothing (agy starts one response's calls
    /// as they stream in, so a sibling may start after another came back),
    /// as in the harness's own open calls (`zeron-harness` `OpenTools`).
    /// Every other harness's commands hold until they return.
    fn background_commands(&mut self) {
        if self.st.harness.as_deref() != Some("antigravity") {
            return;
        }
        for action in self.st.actions.values_mut() {
            if action.is_exec {
                action.backgrounded = true;
            }
        }
    }

    fn push(
        &mut self,
        at: Millis,
        block: u64,
        open: bool,
        entry: Option<EntryBody>,
        detail: Option<ActionDetail>,
        turn: Option<TurnMark>,
    ) {
        self.st.seq += 1;
        self.out.push(EntryFrame { thread: self.thread.clone(), seq: self.st.seq, at, block, open, entry, detail, turn, ask: None, retract: false });
    }

    fn push_ask(&mut self, at: Millis, block: u64, ask: AskId, detail: AskDetail) {
        let open = detail.state == AskState::Open;
        self.push(at, block, open, Some(EntryBody::Ask { ask }), None, None);
        if let Some(piece) = self.out.last_mut() {
            piece.ask = Some(detail);
        }
    }

    fn new_block(&mut self) -> u64 {
        self.st.block += 1;
        self.st.block
    }

    /// A text or thinking block of the request in flight went into the list.
    fn attempt_said(&mut self, block: u64) {
        if !self.st.attempt_blocks.contains(&block) {
            self.st.attempt_blocks.push(block);
        }
    }

    /// The request in flight's words stand: nothing of them is taken back.
    fn attempt_stands(&mut self) {
        self.st.attempt_blocks.clear();
    }

    // --- the transcript watch -------------------------------------------------

    /// One frame of the engine's transcript watch: the whole transcript, or
    /// what changed in it. Only the messages are taken from it.
    pub fn transcript(&mut self, frame: &Value, now: Millis, who: &dyn Senders) {
        let read = |entry: &Value| -> Option<Seen> {
            let id = entry.get("id")?.as_str()?.to_owned();
            let user = entry.get("role").and_then(Value::as_str) == Some("user");
            let mut text = String::new();
            if user {
                for part in entry.get("parts").and_then(Value::as_array).into_iter().flatten() {
                    if part.get("kind").and_then(Value::as_str) == Some("text") {
                        text.push_str(part.get("text").and_then(Value::as_str).unwrap_or_default());
                    }
                }
            }
            Some(Seen { id, user, text })
        };
        if let Some(reset) = frame.get("reset").and_then(Value::as_array) {
            self.order = reset.iter().filter_map(read).collect();
        } else {
            for gone in frame.get("remove").and_then(Value::as_array).into_iter().flatten() {
                if let Some(id) = gone.as_str() {
                    self.order.retain(|e| e.id != id);
                }
            }
            for upsert in frame.get("upsert").and_then(Value::as_array).into_iter().flatten() {
                let Some(entry) = upsert.get("entry").and_then(read) else {
                    continue;
                };
                self.order.retain(|e| e.id != entry.id);
                let at = match upsert.get("after").and_then(Value::as_str) {
                    Some(after) => self.order.iter().position(|e| e.id == after).map_or(self.order.len(), |i| i + 1),
                    None => 0,
                };
                self.order.insert(at.min(self.order.len()), entry);
            }
        }
        let fresh: Vec<Seen> = self
            .order
            .iter()
            .filter(|e| e.user && (!self.seen.contains(&e.id) || self.st.early_steers.contains(&e.id)))
            .cloned()
            .collect();
        for entry in fresh {
            if self.seen.contains(&entry.id) {
                self.steer_arrived(entry.id, who);
            } else {
                self.message(entry, now, who);
            }
        }
        match frame.get("contextUsage") {
            Some(usage) if usage.is_object() => self.context_usage(usage, now),
            // The engine holds no figure: a fresh session has begun (a
            // session retired or lost, a provider switch, an edited message)
            // and has said nothing yet. What the old session held is no
            // measure for it, so its first figure is never taken for a
            // compaction.
            Some(Value::Null) => self.forget_context(),
            _ => {}
        }
    }

    /// The context in use and its limit as a transcript frame carries them
    /// (`contextUsage`): with its frame ([`Self::transcript`]), or once the
    /// journal is read as far as it goes (`crate::threads::Unmerged`).
    pub fn context_usage(&mut self, usage: &Value, now: Millis) {
        let number = |name: &str| usage.get(name).and_then(Value::as_u64);
        self.context(number("tokens"), number("window"), now);
    }

    /// No fall from here on is that of a compaction said before, and no
    /// compaction said from here on made a fall reported before.
    fn let_go_compaction(&mut self) {
        self.st.compaction_unreported = false;
        self.st.compaction_pending = None;
        self.st.compaction_carried = false;
        self.st.compaction_drop = None;
        self.st.compaction_guessed_at = None;
    }

    /// A fresh session has begun and has reported no figure yet.
    pub(crate) fn forget_context(&mut self) {
        // A fresh session: no fall is a compaction said before it.
        self.let_go_compaction();
        self.st.context_prior_harness = None;
        if self.st.context_used.take().is_some() {
            self.context_changed = true;
            self.st.session_resets = self.st.session_resets.saturating_add(1);
        }
    }

    /// The harness said it compacted the context (the journal's
    /// `compacted`): marked in the list where it happened, with what the
    /// context held before and after as far as anyone said. Never twice for
    /// one compaction: the fall in context it makes, reported beside it, is
    /// not taken for another, and one already taken from that fall (the
    /// transcript reaching the node first) is not marked again. From here
    /// on this harness's falls in context are never guessed at.
    fn compacted(&mut self, before_tokens: Option<u64>, after_tokens: Option<u64>, trigger: Option<String>, now: Millis) {
        if let Some(harness) = self.st.harness.clone().filter(|_| self.st.compactions_said_by != self.st.harness) {
            self.st.compactions_said_before_by.remove(&harness);
            self.st.compactions_said_before_by.extend(self.st.compactions_said_by.replace(harness));
        }
        // The fall it made, when the transcript reached the node first: the
        // figure held now is what it left, not what it began from.
        let context_used = self.st.context_used;
        let fall = self.st.compaction_drop.take().filter(|fall| now.saturating_sub(fall.at) <= COMPACTION_ECHO_MS && context_used == Some(fall.is));
        // Another harness's figure is no measure of what this one held.
        let held = context_used.filter(|_| self.st.context_prior_harness.is_none());
        let before = before_tokens.filter(|before| *before > 0).or(fall.map(|fall| fall.was)).or(held).unwrap_or(0);
        let after_tokens = after_tokens.filter(|after| *after > 0).or(fall.map(|fall| fall.is).filter(|is| *is < before));
        let guessed = self.st.compaction_guessed_at.take().is_some_and(|at| now.saturating_sub(at) <= COMPACTION_ECHO_MS);
        // Only one marked here with no after waits on its fall to fill it in,
        // and it has been carried into no turn yet.
        self.st.compaction_pending = None;
        self.st.compaction_carried = false;
        if !guessed {
            // What the agent had said so far comes before it.
            self.close_text(now);
            self.attempt_stands();
            let block = self.new_block();
            let trigger = trigger.map(|said| said.trim().to_owned()).filter(|said| !said.is_empty());
            // Filled in later only with a before to measure it from: one with
            // none never takes an unrelated fall as its after.
            if after_tokens.is_none() && before > 0 {
                self.st.compaction_pending = Some(PendingCompaction { block, before, trigger: trigger.clone() });
            }
            let entry = EntryBody::Compaction { before, after: after_tokens.unwrap_or(0), state: Progress::Done, summary: String::new(), trigger };
            self.push(now, block, false, Some(entry), None, None);
            self.st.compactions = self.st.compactions.saturating_add(1);
        }
        match after_tokens {
            // The context it left is known: the figure is taken now, and the
            // same one reported after it changes nothing.
            Some(after) => {
                self.st.compaction_unreported = false;
                self.st.context_prior_harness = None;
                if self.st.context_used != Some(after) {
                    self.st.context_used = Some(after);
                    self.context_changed = true;
                }
            }
            // The fall comes later, with the next figure: it is this
            // compaction's, unless the guess above already took it.
            None => self.st.compaction_unreported = !guessed,
        }
    }

    /// The context in use and its limit, as the engine now has them. A
    /// number that is not given leaves the one before as it was.
    fn context(&mut self, used: Option<u64>, limit: Option<u64>, now: Millis) {
        let before = (self.st.context_used, self.st.context_limit);
        // No context at all is never what a conversation holds: it is a call
        // that failed before it reached the model (a refused sign-in reports
        // its usage as nothing). The figure before stands, and no fall to it
        // is taken for a compaction.
        let used = used.filter(|used| *used > 0).or(before.0);
        let limit = limit.filter(|limit| *limit > 0).or(before.1);
        if (used, limit) == before {
            return;
        }
        // What a fall is measured from: the figure before, unless there is
        // none or it is another harness's. Then only a compaction this one
        // has said since, with its own before, has a fall to come.
        let own = before.0.filter(|_| self.st.context_prior_harness.is_none());
        let from = own.or(self.st.compaction_pending.as_ref().map(|pending| pending.before));
        let fell = used != before.0 && matches!((from, used), (Some(was), Some(is)) if is < was);
        // A figure that rose past what the compaction left behind and dipped
        // again, still no lower than its before, is from before it: the fall
        // it made is yet to come.
        let completes = match (&self.st.compaction_pending, used) {
            (Some(pending), Some(is)) => is < pending.before,
            _ => true,
        };
        // The fall a compaction the harness said made: reported, and
        // nothing more.
        let said = fell && completes && std::mem::take(&mut self.st.compaction_unreported);
        if said {
            self.st.compaction_carried = false;
            // The compaction said with no after: its fall fills it in, on the
            // block it was marked in. The same compaction, never counted again.
            if let (Some(pending), Some(is)) = (self.st.compaction_pending.take(), used)
                && is > 0
            {
                let entry = EntryBody::Compaction { before: pending.before, after: is, state: Progress::Done, summary: String::new(), trigger: pending.trigger };
                self.push(now, pending.block, false, Some(entry), None, None);
            }
        }
        // A harness that says its compactions is never guessed for.
        let says_its_own = self.st.harness.as_ref().is_some_and(|harness| self.st.compactions_said_by.as_ref() == Some(harness) || self.st.compactions_said_before_by.contains(harness));
        let sharp = match (from, used) {
            (Some(was), Some(is)) if fell && !said && is.saturating_mul(10) <= was.saturating_mul(COMPACTED_TO_TENTHS) => Some((was, is)),
            _ => None,
        };
        // Its word on this fall may be on its way: kept until the next
        // figure. A small dip is not: its next compaction's fall is still to
        // come, and must not be missed for the dip.
        if used != before.0 {
            // Nothing to measure from: the figure a compaction said before it
            // left, if one was. The next fall is not that one's.
            if from.is_none() {
                self.st.compaction_unreported = false;
                self.st.compaction_carried = false;
            }
            self.st.context_prior_harness = None;
            self.st.compaction_drop = sharp.filter(|_| says_its_own).map(|(was, is)| ContextDrop { was, is, at: now });
        }
        if let Some((was, is)) = sharp
            && !says_its_own
        {
            // What the agent had said so far comes before it.
            self.close_text(now);
            self.attempt_stands();
            let block = self.new_block();
            // Guessed from the fall: nothing said what set it off.
            let entry = EntryBody::Compaction { before: was, after: is, state: Progress::Done, summary: String::new(), trigger: None };
            self.push(now, block, false, Some(entry), None, None);
            self.st.compactions = self.st.compactions.saturating_add(1);
            self.st.compaction_guessed_at = Some(now);
        }
        self.st.context_used = used;
        self.st.context_limit = limit;
        self.context_changed = true;
    }

    fn message(&mut self, entry: Seen, now: Millis, who: &dyn Senders) {
        // What the agent had said so far comes before the message.
        self.close_text(now);
        self.attempt_stands();
        let mut starts_a_turn = false;
        let mut silent = false;
        // Whether `thread.send_attached` wrote it: as the hub said for one it
        // sent; never for one the engine wrote with no sender the hub named
        // (another thread's words, a helper's task, the system's), whose
        // `pill-attached` block is its words.
        let mut attached = Some(false);
        let mut turn_id = None;
        let (from, text, mentions, files, via, in_app, via_from, sender_name) = if let Some(known) = who.hub_message(&entry.id) {
            starts_a_turn = !known.steer;
            silent = known.silent;
            attached = known.attached;
            turn_id = known.turn_id;
            (known.from, known.text, known.mentions, known.files, known.via, known.in_app, known.via_from, known.sender_name)
        } else if let Some((sender, body)) = who.between_threads(&entry.text) {
            let thread = who.thread_of(&sender).or_else(|| self.parent.clone()).unwrap_or_else(|| self.thread.clone());
            (MessageFrom::Thread { thread }, body, Vec::new(), Vec::new(), None, false, None, None)
        } else if let Some(thread) = self.parent.clone() {
            // A helper's message with no known sender is the task its
            // parent's agent gave it: the engine writes it into the helper's
            // chat as it starts it (`helpers::granted`), unregistered and
            // unwrapped. They are the parent agent's words, so the parent
            // stays who it is from.
            (MessageFrom::Thread { thread }, entry.text.clone(), Vec::new(), Vec::new(), None, false, None, None)
        } else {
            // Any other message with no known sender was put there by the
            // engine for the thread itself: the system's, never the
            // thread's own agent speaking, summed up by its words. A hub
            // that cannot read the system's is told it as from the thread
            // itself, as it always was.
            let from = match who.hub_speaks_system_message() {
                true => MessageFrom::System { summary: Some(pill_proto::transcript::system_summary(&entry.text)) },
                false => MessageFrom::Thread { thread: self.thread.clone() },
            };
            (from, entry.text.clone(), Vec::new(), Vec::new(), None, false, None, None)
        };
        let by_member = matches!(from, MessageFrom::Member { .. });
        // A hub-initiated compaction's `/compact` is never shown: it is seen,
        // arrived and answered as any message, with no bubble of its own.
        if !silent {
            let block = self.new_block();
            self.push(now, block, false, Some(EntryBody::Message { from, text, mentions, files, via, in_app, via_from, sender_name, attached }), None, None);
        }
        self.seen.insert(entry.id.clone());
        self.new_seen.push(entry.id.clone());
        self.new_arrived.push(entry.id.clone());
        // The agent said it took it before the list showed it: into the turn
        // open now, or into one that has ended since.
        let taken = self.taken_steers.iter().rev().find(|(id, _)| starts_a_turn && *id == entry.id).map(|(_, at)| *at);
        if taken.is_some_and(|at| self.last_end.is_some_and(|(ended, _)| ended > at)) {
            self.drop_waiting(&entry.id);
            self.answered.push(entry.id);
            return;
        }
        // Which turn answers it. A message that starts a turn and arrives
        // while another turn has its own is for the turn after, as is one
        // asked for since the turn open was stopped, whatever began that.
        let for_the_next = starts_a_turn && taken.is_none() && (self.st.turn_has_opener || who.waits_behind_stop(&entry.id));
        if !self.st.turn_open || for_the_next {
            if starts_a_turn {
                // Shown only once its turn is over, and not asked for since:
                // no turn to begin has that one's name.
                let over = self.st.ended_turn.is_some() && self.st.ended_turn >= turn_id && !self.st.yet_to_begin.contains(&entry.id);
                self.waits_for(&entry.id, turn_id.filter(|_| !over));
            }
            self.st.waiting_member |= by_member;
            self.st.waiting.push(entry.id);
        } else {
            // Begun before its message was shown, or taken into it: it is that
            // message's turn too, and its end says so.
            if starts_a_turn {
                self.drop_waiting(&entry.id);
                self.ends_for(&entry.id, turn_id);
                if taken.is_none() {
                    self.st.unread.push(entry.id.clone());
                }
            }
            self.st.turn_has_opener |= starts_a_turn;
            self.st.in_turn.push(entry.id);
        }
    }

    /// A steer of the member's or another thread's that the node has
    /// accepted for the running turn (given, or held until the action in
    /// progress returns, or until the turn ends): it goes into the list now,
    /// in its place, rather than when the engine's transcript shows it, which
    /// may be long after. What the agent was saying closes above it, and all
    /// it says next comes below it. No turn takes it up and it is not counted
    /// arrived until the transcript shows it ([`Merge::transcript`]): a turn
    /// that ends before the engine gives it does not answer it, and a restart
    /// before then still gives it again. Said again, or after the transcript
    /// showed it, it adds nothing. Only a message the node noted, and a steer.
    pub fn steered(&mut self, id: &str, now: Millis, who: &dyn Senders) {
        if self.seen.contains(id) {
            return;
        }
        let Some(known) = who.hub_message(id) else {
            return;
        };
        // Only a steer, and never the hub's own (a system message, or one
        // sent as from the thread itself): that one can miss its turn, and
        // goes in when it arrives.
        if !known.steer || known.from.is_hubs_own(&self.thread) {
            return;
        }
        self.close_text(now);
        self.attempt_stands();
        let block = self.new_block();
        let entry = EntryBody::Message { from: known.from, text: known.text, mentions: known.mentions, files: known.files, via: known.via, in_app: known.in_app, via_from: known.via_from, sender_name: known.sender_name, attached: known.attached };
        self.push(now, block, false, Some(entry), None, None);
        self.seen.insert(id.to_owned());
        self.new_seen.push(id.to_owned());
        if !self.st.early_steers.iter().any(|early| early == id) {
            self.st.early_steers.push(id.to_owned());
            if self.st.early_steers.len() > EARLY_STEERS_KEPT {
                let over = self.st.early_steers.len() - EARLY_STEERS_KEPT;
                self.st.early_steers.drain(..over);
            }
        }
    }

    /// The transcript shows a steer put in the list early: it has reached
    /// the engine, and the turn that takes it up answers it. No piece: it is
    /// in the list already.
    fn steer_arrived(&mut self, id: String, who: &dyn Senders) {
        let Some(at) = self.st.early_steers.iter().position(|early| *early == id) else {
            return;
        };
        self.st.early_steers.remove(at);
        self.new_arrived.push(id.clone());
        if self.st.turn_open {
            self.st.in_turn.push(id);
        } else {
            // It begins the next turn: a person waits on it when it is a
            // member's, though it stands above the last turn's end.
            self.st.waiting_member |= from_a_member(&id, who);
            self.st.waiting.push(id);
        }
    }

    // --- the run journal ------------------------------------------------------

    /// One event of the engine's run journal, with the engine's number for it.
    pub fn journal(&mut self, seq: u64, event: &Value, now: Millis, who: &dyn Senders) {
        if seq <= self.st.journal {
            return;
        }
        // A turn that opens on this event opens on what its process runs on
        // now; one open already keeps its own.
        if !self.st.turn_open {
            self.run_grant = who.run_grant();
        }
        let text_of = |name: &str| event.get(name).and_then(Value::as_str).map(str::to_owned);
        match event.get("type").and_then(Value::as_str).unwrap_or_default() {
            "sessionStarted" => {
                // Looked at before the stop goes.
                let since: Vec<String> = self.st.yet_to_begin.iter().filter(|asked| who.waits_behind_stop(asked)).cloned().collect();
                let unended = who.session_started(seq);
                // A stopped turn that is open still has no end to come: it
                // ends here, by its own name, and this session's turn is the
                // next one, never a part of it.
                if unended && self.st.turn_open {
                    self.turn_stop_asked = true;
                    self.last_end = Some((seq, false));
                    self.end_turn(TurnOutcome::Interrupted, None, TurnEnd::Stopped, now, None);
                    self.next_asked = !self.st.yet_to_begin.is_empty();
                    // The next one's is what its own process runs on.
                    self.run_grant = who.run_grant();
                }
                // What the engine said before the turn's session began (it
                // starts a new session, the old one being lost or retired)
                // opens the turn as a note, rather than being cleared with
                // the turn's start. A turn that fails before any session
                // begins keeps it as the reason its end gives.
                let note = if self.st.turn_open { None } else { self.st.error.take().filter(|said| !said.trim().is_empty()) };
                // A new session is a new process: no subagent of the one
                // before works on, and none of its traffic comes again. True
                // of every harness that streams a subagent's traffic after
                // its call returned (Claude dedupes the start a wake turn
                // says again). A harness that says a session started on a
                // wake in the same process (Muse, Pi) streams no such traffic
                // today; one that did both would have to tell the two apart.
                // One whose chat was left draining works on in that process,
                // not this one: kept until that drain ends.
                self.let_go_returned(ActionState::Failed, now);
                // A new session never had the prompt an earlier one wrote:
                // a word on it said before this start is not this turn's.
                self.st.prompt_persisted = false;
                // A new session, mid-turn too: what the session before said
                // ends and stands, never taken back by a retry in this one,
                // nor run on into by its words. (An open turn's `open_turn`
                // says nothing.)
                self.close_text(now);
                self.attempt_stands();
                // A stopped one that never began leaves its message waiting,
                // and this turn takes it up.
                self.open_turn(now, text_of("harness"), text_of("model"), unended.then_some(&since[..]));
                if let Some(text) = note {
                    let block = self.new_block();
                    self.push(now, block, false, Some(EntryBody::Note { text, divider: None }), None, None);
                }
            }
            "textDelta" => self.streamed(false, text_of("text").unwrap_or_default(), seq, now, who),
            "reasoningDelta" => self.streamed(true, text_of("text").unwrap_or_default(), seq, now, who),
            "toolCall" => {
                let id = text_of("id").unwrap_or_default();
                let call = event.get("call").cloned().unwrap_or(Value::Null);
                self.action_started(id, call, now, who);
            }
            "toolResult" => {
                let failed = event.get("isError").and_then(Value::as_bool).unwrap_or(false);
                let exit_code = event.get("exitCode").and_then(Value::as_i64).map(|code| code as i32);
                self.action_ended(text_of("id").unwrap_or_default(), failed, text_of("output"), exit_code, result_images(event), now);
            }
            // What a subagent of the harness's own does, under the call
            // that started it: shown on that call as it happens.
            "subagent" => self.subagent_event(seq, event, now, who),
            "inputRequested" => {
                let list = event.get("questions").and_then(Value::as_array).cloned().unwrap_or_default();
                let questions = list.iter().map(question).collect();
                let origins: Vec<QuestionOrigin> = list.iter().map(crate::engine::origin_of).collect();
                self.asked(text_of("requestId").unwrap_or_default(), questions, &origins, now, who);
            }
            "inputResolved" => {
                // With no word on the answers, nothing is known but that it closed.
                let answers = event.get("answers").and_then(Value::as_array).map(|list| list.iter().map(answer).collect::<Vec<_>>());
                self.ask_closed(&text_of("requestId").unwrap_or_default(), answers, now);
            }
            // A harness says a message ended per block of it (Claude: its
            // thinking, then its words), and the request goes on: what it
            // said stays the request in flight's until something stands.
            "assistantMessageCompleted" => self.close_text(now),
            "steered" => {
                self.close_text(now);
                self.attempt_stands();
                if let Some(id) = text_of("messageId") {
                    self.taken_into_turn(&id);
                    self.st.unread.retain(|unread| *unread != id);
                    if !self.st.in_turn.contains(&id) {
                        self.took.push(id.clone());
                    }
                    self.taken_steers.push_back((id, seq));
                    if self.taken_steers.len() > TAKEN_STEERS_KEPT {
                        self.taken_steers.pop_front();
                    }
                }
            }
            "attemptReset" => self.attempt_reset(now),
            // The turn's own prompt is in the harness's session: said with
            // its end, never shown. Only the chat's own, never a subagent's
            // (those come wrapped, to `subagent_event`).
            "promptPersisted" => self.st.prompt_persisted = true,
            "compacted" => {
                let number = |name: &str| event.get(name).and_then(Value::as_u64);
                let trigger = event.get("trigger").and_then(Value::as_str).map(str::to_owned);
                self.compacted(number("beforeTokens"), number("afterTokens"), trigger, now);
            }
            // It may quote a call the harness refused, and is kept with the
            // state, said as a note or as the turn's end.
            "error" => {
                self.st.error = text_of("message").map(|mut why| {
                    pill_proto::sealed_args::seal_error(&mut why);
                    why
                });
            }
            "done" => {
                let outcome = match event.get("status").and_then(Value::as_str) {
                    Some("completed") => TurnOutcome::Completed,
                    Some("interrupted") => TurnOutcome::Interrupted,
                    _ => TurnOutcome::Failed,
                };
                let mut error = text_of("error").filter(|error| !error.trim().is_empty());
                if outcome == TurnOutcome::Interrupted && error.is_none() && self.st.turn_open {
                    error = who.cut_why();
                }
                // A turn stopped before it began, whose end comes only after
                // the next was asked for: that one is still to begin, and
                // nothing of it is this end's.
                let since = if self.st.turn_open { Vec::new() } else { who.asked_since_stop(seq, outcome == TurnOutcome::Interrupted) };
                let next = (!since.is_empty()).then(|| self.sets_aside(&since, who));
                // The engine also writes an end when a thread's processes are
                // stopped while no turn runs. With no turn open, no message
                // waiting for one and nothing gone wrong, that ends nothing.
                let ends_nothing = !self.st.turn_open
                    && self.st.waiting.is_empty()
                    && !(next.is_some() && self.st.waiting_turn.is_some())
                    && outcome == TurnOutcome::Interrupted
                    && error.is_none()
                    && self.st.error.is_none();
                // Asked once for every end, so a stop asked for a turn that
                // then completed is not left over for the next turn.
                let asked = who.stop_asked();
                let how = match outcome {
                    TurnOutcome::Completed => TurnEnd::Done,
                    TurnOutcome::Failed => TurnEnd::Failed,
                    TurnOutcome::Interrupted if asked => TurnEnd::Stopped,
                    TurnOutcome::Interrupted => TurnEnd::Cut,
                };
                if !ends_nothing {
                    if !self.st.turn_open {
                        self.st.turn_opened_after = Some(self.st.journal);
                    }
                    self.turn_stop_asked = asked;
                    self.last_end = Some((seq, outcome == TurnOutcome::Completed));
                    // A turn that says nothing before it ends is the next
                    // one's alone, as one that begins first is. A stop, or the
                    // end of its process, is of all that waited.
                    let alone = !self.st.turn_open && next.is_none() && !asked && outcome != TurnOutcome::Interrupted;
                    let behind = alone.then(|| {
                        let (behind, _) = self.behind_the_next(None);
                        self.leaves_waiting(|message| behind.iter().any(|of| of == message))
                    });
                    self.end_turn(outcome, error, how, now, who.runs_on());
                    if let Some(behind) = behind {
                        self.waits_on(behind);
                    }
                }
                if let Some(next) = next {
                    self.puts_back(next, who);
                }
                if !ends_nothing {
                    self.next_asked = asked && !self.st.yet_to_begin.is_empty();
                }
            }
            // Billing usage and the rest are not entries of a transcript.
            _ => {}
        }
        if is_output(event) {
            self.showed_output();
        }
        self.st.journal = seq;
    }

    /// The open turn showed output: its harness has the prompt of every
    /// message in it, and of those its agent took since. One that comes into
    /// the turn after is not among them until the turn shows more, nor one
    /// its agent is not known to have read ([`MergeState::unread`]).
    fn showed_output(&mut self) {
        let took = std::mem::take(&mut self.took);
        for message in self.st.in_turn.iter().filter(|message| !self.st.unread.contains(message)).chain(&took) {
            if !self.showed.contains(message) {
                self.showed.push(message.clone());
                self.new_showed.push(message.clone());
            }
        }
    }

    /// `since`: where a stopped turn has no end to come, what was asked for
    /// after that stop ([`Merge::behind_the_next`]).
    fn open_turn(&mut self, now: Millis, harness: Option<String>, model: Option<String>, since: Option<&[String]>) {
        if self.st.turn_open {
            return;
        }
        // A turn on another harness: its figures are its own session's, never
        // the fall of a compaction the harness before it said.
        if harness.is_some() && self.st.harness.is_some() && harness != self.st.harness {
            self.let_go_compaction();
            // The figure held stays the harness's that reported it, through
            // one that reported none: back on it, it is its own again.
            let owner = self.st.context_prior_harness.take().or_else(|| self.st.harness.clone());
            self.st.context_prior_harness = owner.filter(|owner| self.st.context_used.is_some() && harness.as_ref() != Some(owner));
        }
        // A compaction said before the turn (as the last one ended, or since)
        // has its fall reported by this turn's first request: carried into
        // it, once. One already carried through a whole turn is let go: the
        // next fall is measured afresh.
        self.st.compaction_carried = self.st.compaction_unreported && !self.st.compaction_carried;
        if !self.st.compaction_carried {
            self.st.compaction_unreported = false;
            self.st.compaction_pending = None;
        }
        self.st.turn_opened_after = Some(self.st.journal);
        self.overtaken.clear();
        let (behind, has_opener) = self.behind_the_next(since);
        let behind = self.leaves_waiting(|message| behind.iter().any(|of| of == message));
        self.begin_turn(now, harness, model);
        self.st.turn_has_opener = has_opener;
        self.waits_on(behind);
    }

    /// The messages asked for that the next turn to begin leaves waiting for
    /// turns of their own, and whether it has the message that starts it. The
    /// engine lists all that one turn answers before its session starts, or
    /// says it took them into it (`steered`): a turn that has its message
    /// leaves every one not listed yet, and one that has not is the oldest of
    /// those's, to be shown in it, and leaves the rest.
    ///
    /// `since`: where a stopped turn has no end to come, what was asked for
    /// after that stop. What waited from before it never runs: this turn takes
    /// it up, and is one of `since`'s. Not told which those are, it is the
    /// last asked for's, and leaves none.
    fn behind_the_next(&self, since: Option<&[String]>) -> (Vec<String>, bool) {
        let asked = &self.st.yet_to_begin;
        let last_arrived = asked.last().is_some_and(|last| self.arrived(last));
        let unseen: Vec<&String> = asked.iter().filter(|message| !self.arrived(message) && since.is_none_or(|since| since.contains(message))).collect();
        let has_opener = match since {
            Some([]) if !asked.is_empty() => last_arrived,
            Some(since) if !since.is_empty() => since.iter().any(|message| self.arrived(message)),
            _ => {
                // Listed ones none of which has a turn of its own (a steer,
                // one whose turn is over) begin none where another's waits to.
                let named = |message: &String| self.name_of(message).is_some();
                let own = self.st.waiting.iter().any(named) || asked.iter().any(|message| self.arrived(message) && named(message));
                (!self.st.waiting.is_empty() || last_arrived) && (own || !unseen.first().is_some_and(|message| named(message)))
            }
        };
        (unseen.into_iter().skip(usize::from(!has_opener)).cloned().collect(), has_opener)
    }

    /// Sets aside those asked for that are `behind` the turn about to begin,
    /// each with its name, until [`Merge::waits_on`].
    fn leaves_waiting(&mut self, behind: impl Fn(&str) -> bool) -> Behind {
        let (asked, own) = std::mem::take(&mut self.st.yet_to_begin).into_iter().partition(|message| behind(message));
        self.st.yet_to_begin = own;
        Behind { asked, names: self.takes_names(behind) }
    }

    /// What [`Merge::leaves_waiting`] set aside waits again.
    fn waits_on(&mut self, behind: Behind) {
        self.st.yet_to_begin.extend(behind.asked);
        self.puts_names_back(behind.names);
    }

    /// Where the start of the turn stands that `message` was given to the
    /// engine to begin, the run journal's last event being `after` then
    /// (and no turn running, so all of the turn's own come later).
    pub fn start_of(&self, message: &str, after: u64) -> StartOf {
        if self.st.turn_opened_after.is_some_and(|at| at >= after) {
            return StartOf::Said;
        }
        // The turn before's end is still to be read, or the message is still
        // to reach the list: the start comes after both.
        if self.st.turn_open || self.st.journal < after || !self.arrived(message) {
            return StartOf::Behind;
        }
        StartOf::Due
    }

    /// [`Merge::start_of`] for a `message` given into a turn that ran, whose
    /// harness may read it only once that turn is over (an ACP agent's, a
    /// peer's answer): it then begins the turn after. `after`: the journal's
    /// last event as it was given.
    ///
    /// Told by what is read after that alone, never by a turn that opened:
    /// the turn it was given into may itself have opened since, having said
    /// nothing by then. Until the agent says it took the message, the start
    /// is due once a turn has ended after it was given, and only one that
    /// completed: after any other end the engine may drop it. Once it says
    /// so, the turn it is in is the one open, or, none being open, one whose
    /// start is due; and nothing is, that turn over.
    pub fn next_start_of(&self, message: &str, after: u64) -> StartOf {
        let taken = self.taken_at(message, after);
        let begins = match (taken, self.last_end) {
            (Some(taken), Some((ended, _))) if ended > taken => return StartOf::Said,
            (Some(_), _) if self.st.turn_open => return StartOf::Said,
            (Some(_), _) => true,
            (None, Some((ended, completed))) if ended > after => {
                if !completed {
                    return StartOf::Said;
                }
                !self.st.turn_open
            }
            (None, _) => false,
        };
        if begins && self.arrived(message) { StartOf::Due } else { StartOf::Behind }
    }

    /// Where the agent said, past `after`, that it took the steer `message`.
    fn taken_at(&self, message: &str, after: u64) -> Option<u64> {
        self.taken_steers.iter().rev().find(|(id, at)| id == message && *at > after).map(|(_, at)| *at)
    }

    /// Whether the agent said it took the steer `message`, given as the
    /// journal's last event was `after`.
    pub fn took(&self, message: &str, after: u64) -> bool {
        self.taken_at(message, after).is_some()
    }

    /// Whether the transcript has shown `message`, not only this list, which
    /// a steer may be put in before the engine has it ([`Merge::steered`]).
    fn arrived(&self, message: &str) -> bool {
        self.seen.contains(message) && !self.st.early_steers.iter().any(|early| early == message)
    }

    /// Whether a turn's end is merged and not taken yet ([`Merge::take`]).
    pub fn end_untaken(&self) -> bool {
        self.turn_ended.is_some()
    }

    /// The engine runs a turn, begun by a message, in a session that lives
    /// already: no event of the journal says it began, and what it says
    /// first (a model may think for long) is its first only for the list.
    /// It is open from now, so the hub knows it runs before it calls
    /// anything. Nothing while a turn is open. `on`: what the message was
    /// given to run on; left out, what the thread runs on now.
    pub fn live_turn_began(&mut self, now: Millis, on: Option<RunsOn>, who: &dyn Senders) {
        if self.st.turn_open {
            return;
        }
        self.run_grant = who.run_grant();
        let (harness, model) = self.moved_to(on.or_else(|| who.runs_on()));
        self.open_turn(now, harness, model, None);
    }

    /// What a harness does (its words, a call, an ask) opens its turn where
    /// nothing said it began: on what the thread runs on now, as one that
    /// began in a live session is ([`Merge::live_turn_began`]). Nothing, and
    /// nothing read, while a turn is open.
    fn open_unsaid(&mut self, now: Millis, who: &dyn Senders) {
        if self.st.turn_open {
            return;
        }
        let (harness, model) = self.moved_to(who.runs_on());
        self.open_turn(now, harness, model, None);
    }

    /// The harness and model of a turn that opens with no `sessionStarted` of
    /// its own, from what it was to run on (`on`): said where that is another
    /// harness than the last session's, which no turn of the thread has said
    /// yet, so a turn moved off Pi that fails as it starts is never called
    /// Pi's. In the same harness, nothing: it is the session's already, and
    /// its model is not said again.
    fn moved_to(&self, on: Option<RunsOn>) -> (Option<String>, Option<String>) {
        let same = |on: &RunsOn| self.st.harness.as_deref().is_some_and(|last| pill_proto::api::harness_id(last) == pill_proto::api::harness_id(&on.harness));
        match on.filter(|on| !on.harness.trim().is_empty() && !same(on)) {
            Some(RunsOn { harness, model }) => (Some(harness), model),
            None => (None, None),
        }
    }

    /// Mark a turn begun, none being open. What waits on a compaction's fall
    /// is [`Merge::open_turn`]'s: a turn that ends as it begins skips it.
    fn begin_turn(&mut self, now: Millis, harness: Option<String>, model: Option<String>) {
        // A turn in a session that is already running has no start of its
        // own in the journal. Its harness is the session's; which model it
        // runs on is not said again, so it is not guessed.
        if harness.is_some() {
            self.st.harness = harness.clone();
        }
        let harness = harness.or_else(|| self.st.harness.clone());
        self.st.turn_open = true;
        self.showed.clear();
        self.st.turn_opened_at = Some(now);
        // A turn before's word on its prompt is not this one's.
        self.st.prompt_persisted = false;
        // Nothing of a turn before is the request in flight.
        self.attempt_stands();
        self.st.error = None;
        self.st.in_turn = std::mem::take(&mut self.st.waiting);
        // One run again starts it as one just shown does, where nothing was
        // asked for since: what was is this turn's to be shown in.
        let asked = std::mem::take(&mut self.st.yet_to_begin);
        self.st.turn_has_opener = !self.st.in_turn.is_empty() || asked.last().is_some_and(|last| self.arrived(last));
        let mut member = std::mem::take(&mut self.st.waiting_member);
        for message in asked {
            let by_member = self.forget_asked_member(&message);
            // One not in the list yet says who it is from as it is shown.
            if self.arrived(&message) {
                member |= by_member;
                if !self.st.in_turn.contains(&message) {
                    self.st.in_turn.push(message);
                }
            }
        }
        self.turn_started = true;
        // What its process runs on, as bound when the process started:
        // said with its start and its end, whatever the node is handed
        // meanwhile.
        self.st.turn_grant = self.run_grant.clone();
        let grant = self.st.turn_grant.clone();
        // All that is left waiting here is this turn's, and so is the newest
        // of their names.
        self.st.turn_id = self.st.waiting_turn.take().or_else(|| self.st.waiting_before.pop().map(|(_, turn_id)| turn_id));
        self.st.waiting_message = None;
        self.st.waiting_before.clear();
        let turn_id = self.st.turn_id.clone();
        self.push(now, 0, false, None, None, Some(TurnMark::Started { harness, model, member, grant, turn_id }));
    }

    /// `on`: what the turn was to run on, for one that opens only to end.
    fn end_turn(&mut self, outcome: TurnOutcome, error: Option<String>, how: TurnEnd, now: Millis, on: Option<RunsOn>) {
        // A turn the harness began on its own (a wake when background work
        // ended) opens here, at its end: what it said went wrong came before
        // it opened, and is its reason, so opening it must not lose it.
        let said = self.st.error.take();
        // Said before such a turn opened, and still this turn's.
        let prompt_persisted = std::mem::take(&mut self.st.prompt_persisted);
        // One that opens only to end (a refused start, a message answered
        // already) made no request to report a compaction's fall: what waits
        // on that fall waits on, for the next turn that runs.
        if !self.st.turn_open {
            // Said of this turn alone: no session began in that harness, so
            // the last session's stays the last (its figures, and what waits
            // on a compaction's fall, are let go as one in another begins).
            let last = self.st.harness.clone();
            let (harness, model) = self.moved_to(on);
            self.begin_turn(now, harness, model);
            self.st.harness = last;
        }
        self.st.error = said;
        self.close_text(now);
        self.attempt_stands();
        // A call the engine never showed as returned is closed here, so no
        // action is left running in a turn that has ended.
        let state = if outcome == TurnOutcome::Completed { ActionState::Done } else { ActionState::Failed };
        for (_, action) in std::mem::take(&mut self.st.actions) {
            self.close_action(action, state, now);
        }
        // A subagent whose call returned may work on past the turn (a
        // background agent): it is kept, still said running if it is, and
        // what it does next still shows on its call, between turns or in the
        // next. Only a cut turn (its process gone, or going) says each one
        // still working ended here; a turn that failed or was stopped may
        // leave its process, and its agents, running, and the node says them
        // ended once that process is gone or holds no such work. Kept, a step
        // one still takes says it running again.
        if how == TurnEnd::Cut {
            self.close_background(state, now);
        }
        self.compact_settled();
        // An ask nobody answered before the turn ended is no longer asked.
        for (_, open) in std::mem::take(&mut self.st.asks) {
            let detail = AskDetail { kind: open.kind, state: AskState::Withdrawn, questions: open.questions, answers: Vec::new() };
            self.push_ask(now, open.block, open.ask, detail);
        }
        let mut error = error.or_else(|| self.st.error.take()).filter(|_| outcome != TurnOutcome::Completed);
        if let Some(why) = &mut error {
            pill_proto::sealed_args::seal_error(why);
        }
        self.st.error = None;
        self.st.turn_open = false;
        self.turn_began = self.st.turn_opened_at.take();
        self.st.turn_has_opener = false;
        // A turn begun by itself has none, and says nothing of another's.
        if !self.st.in_turn.is_empty() {
            self.ended_messages.clone_from(&self.st.in_turn);
            self.ended_for_good = how != TurnEnd::Cut;
        }
        self.answered.append(&mut self.st.in_turn);
        self.st.unread.clear();
        self.took.clear();
        self.turn_ended = Some(outcome);
        self.turn_end = Some(how);
        // What the engine or harness said went wrong, in Pill's name.
        let error = error.map(|why| crate::brand::pill_brand_text(&why));
        self.turn_error = error.clone();
        let mut grant = self.st.turn_grant.take();
        // Refused the key the hub granted (Muse Code's): said on the grant
        // it ran on, and the hub mints a new one.
        if let Some(grant) = grant.as_mut() {
            grant.auth_rejected = outcome == TurnOutcome::Failed && crate::grants::rejects_key(Some(grant), error.as_deref());
        }
        let turn_id = self.st.turn_id.take();
        if let Some(ended) = &turn_id {
            self.st.ended_turn = Some(ended.clone());
            // No turn of the record's older than one over is still to end.
            self.overtaken.retain(|(_, overtaken)| overtaken > ended);
        }
        self.push(now, 0, false, None, None, Some(TurnMark::Ended { outcome, error, how: Some(how), grant, prompt_persisted, turn_id }));
    }

    /// End a turn whose end the engine never wrote: its process is gone.
    pub fn end_cut_turn(&mut self, now: Millis) {
        if self.st.turn_open {
            self.end_turn(TurnOutcome::Interrupted, Some("the turn's process ended without a result".into()), TurnEnd::Cut, now, None);
        }
    }

    /// End a turn whose end the engine never wrote though its process lives
    /// on: the engine has run no turn in the thread for a while. A warm
    /// harness whose turn ended so would otherwise keep the turn open, and
    /// its thread running, for good. `completed_at`: when the engine last
    /// saw a turn of the thread complete. One that completed after this turn
    /// opened (an engine that closes a quiet turn itself) is this turn's
    /// end, and the turn completed. Otherwise it is interrupted, never cut
    /// (it is not run again) and never failed (no account is blamed).
    pub fn end_lost_turn(&mut self, now: Millis, completed_at: Option<Millis>) {
        if !self.st.turn_open {
            return;
        }
        let completed = matches!((completed_at, self.st.turn_opened_at), (Some(done), Some(opened)) if done >= opened);
        if completed {
            self.end_turn(TurnOutcome::Completed, None, TurnEnd::Done, now, None);
        } else {
            self.end_turn(TurnOutcome::Interrupted, Some(LOST_TURN_WHY.into()), TurnEnd::Failed, now, None);
        }
    }

    /// The hub asked again for a turn whose message was answered: nothing
    /// is run again, and the turn the hub started for it ends at once,
    /// completed. `false` while a turn is open: its own end counts, as the
    /// end of `turn_id`, the record's turn asked for now.
    pub fn answered_already(&mut self, message: &str, now: Millis, turn_id: Option<TurnId>) -> bool {
        if self.st.turn_open {
            self.ends_for(message, turn_id);
            return false;
        }
        self.name_waiting_turn(message, turn_id);
        self.end_alone(message, |merge| merge.end_turn(TurnOutcome::Completed, None, TurnEnd::Done, now, None));
        true
    }

    /// As [`Merge::answered_already`], for a message whose turn was cut or
    /// refused, not answered: the turn asked for now is said cut, so the hub
    /// asks for it once more, and it is run then.
    pub fn cut_already(&mut self, message: &str, why: &str, now: Millis, turn_id: Option<TurnId>) -> bool {
        if self.st.turn_open {
            self.ends_for(message, turn_id);
            return false;
        }
        self.name_waiting_turn(message, turn_id);
        self.end_alone(message, |merge| merge.end_turn(TurnOutcome::Interrupted, Some(why.to_owned()), TurnEnd::Cut, now, None));
        true
    }

    /// `end` ends a turn that opens only to end, for `message`: any other
    /// asked for has its own turn still to begin.
    fn end_alone(&mut self, message: &str, end: impl FnOnce(&mut Self)) {
        let others: Vec<String> = self.st.yet_to_begin.iter().filter(|asked| *asked != message).cloned().collect();
        let others = self.leaves_waiting(|asked| others.iter().any(|other| other == asked));
        // It ends by the name it was given, or none: never an older one's.
        self.st.waiting_before.clear();
        end(self);
        self.waits_on(others);
    }

    /// Sets aside what waits of the messages `since`, each asked for after a
    /// turn that is about to end before it ever began: that one is the next
    /// to begin from here, by its own name, until [`Merge::puts_back`].
    fn sets_aside(&mut self, since: &[String], who: &dyn Senders) -> SetAside {
        let later = |message: &String| since.contains(message);
        let (listed, waiting) = std::mem::take(&mut self.st.waiting).into_iter().partition(later);
        self.st.waiting = waiting;
        let (asked, others) = std::mem::take(&mut self.st.yet_to_begin).into_iter().partition(later);
        self.st.yet_to_begin = others;
        self.st.waiting_member = self.st.waiting.iter().any(|message| from_a_member(message, who));
        let unnamed = self.st.waiting_message.is_none();
        let names = self.takes_names(|message| since.iter().any(|later| later == message));
        if unnamed || self.st.waiting_message.is_none() {
            // The last asked for before them. One asked for again since is
            // among them itself, and its first name is the one that ends.
            let own = self.overtaken.iter().rev().find(|(message, _)| !later(message));
            let own = own.or(self.st.waiting_before.last()).or_else(|| self.overtaken.first()).cloned();
            // Not told here (the list was taken up again since): its row says.
            let own = own.or_else(|| {
                let message = self.st.yet_to_begin.last().or(self.st.waiting.last())?;
                Some((message.clone(), who.hub_message(message)?.turn_id?))
            });
            if let Some((message, turn_id)) = own.filter(|(_, own)| names.iter().all(|(_, next)| next != own)) {
                self.st.waiting_before.retain(|(before, _)| *before != message);
                self.st.waiting_message = Some(message);
                self.st.waiting_turn = Some(turn_id);
            }
        }
        SetAside { listed, asked, names }
    }

    /// What [`Merge::sets_aside`] took waits again, the turn before it over.
    fn puts_back(&mut self, next: SetAside, who: &dyn Senders) {
        let SetAside { listed, asked, names } = next;
        self.overtaken.clear();
        self.st.waiting_member |= listed.iter().any(|message| from_a_member(message, who));
        self.st.waiting.extend(listed);
        self.st.yet_to_begin.extend(asked);
        self.puts_names_back(names);
        self.state_changed = true;
    }

    /// The name of the turn that waits is about to give its place to
    /// `turn_id`'s, and is kept with its message ([`Merge::overtaken`]).
    fn overtakes(&mut self, turn_id: Option<&TurnId>) {
        if let (Some(message), Some(waiting)) = (&self.st.waiting_message, &self.st.waiting_turn)
            && Some(waiting) != turn_id
        {
            self.overtaken.push((message.clone(), waiting.clone()));
        }
    }

    /// The next turn to begin is the record's `turn_id`: `message`, which
    /// starts it, is about to be given to the engine. Said before the engine
    /// has it, so a turn that speaks before the list shows its message names
    /// its own at its start as at its end; and for one in the list already,
    /// which is not shown a second time to say so. That one is also the
    /// turn's to answer, named or not ([`MergeState::yet_to_begin`]), unless it is
    /// not run again: the turn open has it, or one that ran it is over. Where
    /// a member sent it, that turn's start says a person waits on it, as it
    /// would shown now ([`MergeState::yet_to_begin_members`]).
    pub fn note_waiting_turn(&mut self, message: &str, turn_id: Option<TurnId>, who: &dyn Senders) {
        self.begins_none(message);
        let ran = self.ended_for_good && self.ended_messages.iter().any(|ended| ended == message);
        if !ran && !self.st.in_turn.iter().any(|of| of == message) {
            self.st.yet_to_begin.push(message.to_owned());
            if from_a_member(message, who) {
                self.st.yet_to_begin_members.push(message.to_owned());
            }
        }
        self.overtakes(turn_id.as_ref());
        self.name_waiting_turn(message, turn_id);
    }

    /// `message` waits to begin no turn from here: none that begins takes it
    /// up ([`MergeState::yet_to_begin`]). Whether it waited to.
    fn begins_none(&mut self, message: &str) -> bool {
        let Some(at) = self.st.yet_to_begin.iter().position(|asked| asked == message) else { return false };
        self.st.yet_to_begin.remove(at);
        self.forget_asked_member(message);
        self.state_changed = true;
        true
    }

    /// `message` waits no longer as a member's to begin a turn
    /// ([`MergeState::yet_to_begin_members`]). Whether it did.
    fn forget_asked_member(&mut self, message: &str) -> bool {
        let Some(at) = self.st.yet_to_begin_members.iter().position(|asked| asked == message) else { return false };
        self.st.yet_to_begin_members.remove(at);
        true
    }

    /// The next turn to begin is named `turn_id`, for `message`
    /// ([`Merge::note_waiting_turn`]).
    fn name_waiting_turn(&mut self, message: &str, turn_id: Option<TurnId>) {
        // Asked for again in none: the turn that names none from here is
        // still to begin, whatever ended before.
        if turn_id.is_none() {
            self.ended_messages.retain(|ended| ended != message);
        }
        self.st.waiting_before.retain(|(before, _)| before != message);
        // Another's that still waits keeps its own name.
        if let Some((other, waiting)) = self.st.waiting_message.take().zip(self.st.waiting_turn.take())
            && other != message
            && (self.st.waiting.contains(&other) || self.st.yet_to_begin.contains(&other))
        {
            self.waits_before(&other, waiting);
        }
        self.st.waiting_message = turn_id.is_some().then(|| message.to_owned());
        self.st.waiting_turn = turn_id;
        self.state_changed = true;
    }

    /// `message` waits to begin `turn_id`, another being the last asked for
    /// ([`MergeState::waiting_before`]).
    fn waits_before(&mut self, message: &str, turn_id: TurnId) {
        self.st.waiting_before.retain(|(before, _)| before != message);
        let at = self.st.waiting_before.partition_point(|(_, before)| *before < turn_id);
        self.st.waiting_before.insert(at, (message.to_owned(), turn_id));
        self.state_changed = true;
    }

    /// The record's turn `message` waits to begin.
    fn name_of(&self, message: &str) -> Option<&TurnId> {
        if self.st.waiting_message.as_deref() == Some(message) {
            return self.st.waiting_turn.as_ref();
        }
        self.st.waiting_before.iter().find(|(before, _)| before == message).map(|(_, turn_id)| turn_id)
    }

    /// Takes the names of the messages `of` says, the last asked for's last:
    /// put back by [`Merge::puts_names_back`].
    fn takes_names(&mut self, of: impl Fn(&str) -> bool) -> Vec<(String, TurnId)> {
        let (mut names, left): (Vec<_>, Vec<_>) = std::mem::take(&mut self.st.waiting_before).into_iter().partition(|(message, _)| of(message));
        self.st.waiting_before = left;
        if self.st.waiting_message.as_deref().is_some_and(of) {
            names.extend(self.st.waiting_message.take().zip(self.st.waiting_turn.take()));
        }
        names
    }

    /// The names [`Merge::takes_names`] took wait again, after any that waits.
    fn puts_names_back(&mut self, mut names: Vec<(String, TurnId)>) {
        let Some((message, turn_id)) = names.pop() else { return };
        names.extend(self.st.waiting_message.take().zip(self.st.waiting_turn.take()));
        for (before, turn_id) in names {
            self.waits_before(&before, turn_id);
        }
        self.st.waiting_message = Some(message);
        self.st.waiting_turn = Some(turn_id);
        self.state_changed = true;
    }

    /// `message` waits to begin the record's `turn_id`. One of a newer turn
    /// that waits already keeps its place, this one's name kept beside it:
    /// where both go into one turn, the record runs the newer.
    fn waits_for(&mut self, message: &str, turn_id: Option<TurnId>) {
        let newer = self.st.waiting_message.as_deref().is_some_and(|other| other != message) && self.st.waiting_turn > turn_id;
        if !newer {
            self.overtakes(turn_id.as_ref());
            self.name_waiting_turn(message, turn_id);
        } else if let Some(turn_id) = turn_id {
            self.waits_before(message, turn_id);
        }
    }

    /// `message` begins no turn of its own from here: the turn it would have
    /// begun is let go, never another's.
    fn drop_waiting(&mut self, message: &str) {
        self.begins_none(message);
        self.drop_name(message);
    }

    /// The name of the turn `message` would have begun is let go, never
    /// another's: the newest of those that still wait is the next one's.
    fn drop_name(&mut self, message: &str) {
        if self.takes_names(|of| of == message).is_empty() {
            return;
        }
        if self.st.waiting_message.is_none() {
            let newest = self.st.waiting_before.pop();
            self.puts_names_back(newest.into_iter().collect());
        }
        self.state_changed = true;
    }

    /// The agent took `message`, which waited to begin a turn, into the one
    /// open: that turn answers it, and its end is that turn's end too.
    fn taken_into_turn(&mut self, message: &str) {
        if !self.st.turn_open {
            return;
        }
        if let Some(at) = self.st.waiting.iter().position(|waiting| waiting == message) {
            self.st.waiting.remove(at);
            self.st.in_turn.push(message.to_owned());
            // The member's word that waited went with it.
            self.st.waiting_member &= !self.st.waiting.is_empty();
            self.state_changed = true;
        }
        // One run again, which the list shows no second time: this turn has
        // the message that starts one, as when it is shown in it.
        if self.begins_none(message) && self.arrived(message) && !self.st.in_turn.iter().any(|of| of == message) {
            self.st.in_turn.push(message.to_owned());
            self.st.turn_has_opener = true;
        }
        if let Some(turn_id) = self.name_of(message).cloned() {
            self.drop_name(message);
            self.ends_for(message, Some(turn_id));
        }
    }

    /// The hub asks for `message`, which the engine has already, in the
    /// record's turn `now` rather than `was`: the turn it runs or waits in is
    /// `now` from here. True when it has none left to end: its turn ended as
    /// it was asked for, and `now` is still to be ended.
    ///
    /// One the list shows already and asked for again (`was`) waits by its
    /// name alone until it begins ([`Merge::note_waiting_turn`]). That name
    /// is also said just before this, for a message whose turn may have ended
    /// meanwhile: an end of `was` or later, or of `now`, says it did. Where
    /// its message named no turn before (`was` is none: an older hub asked,
    /// or its turn was let go), the end of a turn that took the message does:
    /// one run again since was asked for by name, so `was` is that name, or
    /// by none, or was let go, and either forgets the end before.
    pub fn turn_now(&mut self, message: &str, was: Option<&TurnId>, now: TurnId) -> bool {
        if self.st.waiting.iter().any(|waiting| waiting == message) {
            self.waits_for(message, Some(now));
            return false;
        }
        if self.st.turn_open {
            // Its name alone: one run again that this turn has not taken
            // still has its own run to come, which answers it.
            self.drop_name(message);
            if was.is_some() && self.st.turn_id.as_ref() == was {
                self.st.turn_id = Some(now);
                self.state_changed = true;
            } else {
                self.ends_for(message, Some(now));
            }
            return false;
        }
        // Not in the list yet: it names `now` as it comes, kept with it.
        if !self.seen.contains(message) {
            return false;
        }
        let over = match was {
            None => self.ended_messages.iter().any(|ended| ended == message),
            // Asked for in the very turn it had: only that one's end is its.
            Some(was) => *was != now && self.st.ended_turn.as_ref().is_some_and(|ended| ended >= was),
        } || self.st.ended_turn.as_ref() == Some(&now);
        if !over && self.name_of(message).is_some() {
            self.waits_for(message, Some(now));
            return false;
        }
        self.drop_waiting(message);
        self.st.ended_turn.as_ref() != Some(&now)
    }

    /// The record's turn `turn_id` that `message` was to begin was let go
    /// unbegun (stopped, refused, or dropped by the engine). One that did
    /// begin keeps its name, so its end is never taken for another's.
    pub fn turn_gone(&mut self, message: &str, turn_id: &TurnId) {
        self.overtaken.retain(|(_, overtaken)| overtaken != turn_id);
        self.ended_messages.retain(|ended| ended != message);
        // Asked for since in a newer one, it still waits.
        if self.name_of(message).is_none_or(|waiting| waiting == turn_id) {
            self.drop_waiting(message);
        }
    }

    /// As [`Merge::turn_gone`], of a turn the hub gave no name: `message`
    /// waited by itself alone. Asked for since in a named one, it still waits.
    pub(crate) fn unnamed_turn_gone(&mut self, message: &str) {
        if self.name_of(message).is_none() {
            self.begins_none(message);
        }
    }

    /// Whether `message` waits to begin a turn of the record's newer than
    /// `turn_id`, which it was asked for in before.
    fn waits_in_newer(&self, message: &str, turn_id: Option<&TurnId>) -> bool {
        turn_id.is_some_and(|asked| self.name_of(message).is_some_and(|waiting| waiting > asked))
    }

    /// The record's turn `turn_id` was asked for with `message`, and nothing
    /// of its own is to run: the end of the turn open, or of the next to
    /// begin, is its end, or the hub would wait for one that never comes.
    /// Never in place of a turn of the record's newer than it, nor on a turn
    /// the node began by itself: its end names none, and ends the turn the
    /// record runs only where that one was handed over or is the one the node
    /// began, never one let in and not handed yet (the hub's `never_handed`).
    pub(crate) fn ends_for(&mut self, message: &str, turn_id: Option<TurnId>) {
        let Some(turn_id) = turn_id else { return };
        if self.st.turn_open {
            if self.st.turn_id.as_ref().is_some_and(|open| *open < turn_id) {
                self.st.turn_id = Some(turn_id);
                self.state_changed = true;
            }
        } else if self.st.waiting_turn.as_ref().is_none_or(|waiting| *waiting < turn_id) {
            self.name_waiting_turn(message, Some(turn_id));
        }
    }

    /// The engine refused the run of `message`, asked for in the record's
    /// `turn_id`, while a turn is open or about to be: no end of its own is
    /// to come, so that turn's is its end, and it waits to begin none. Asked
    /// for since in a newer one, it still waits for that. `let_go`: its turn
    /// was over before, so no other ends in its name, and a named one that
    /// `message` waits to begin is never it, but asked for since.
    pub(crate) fn refused_behind(&mut self, message: &str, turn_id: Option<TurnId>, let_go: bool) {
        let waits_on = if let_go { self.name_of(message).is_some() } else { self.waits_in_newer(message, turn_id.as_ref()) };
        if !waits_on {
            self.drop_waiting(message);
        }
        if !let_go {
            self.ends_for(message, turn_id);
        }
    }

    /// A turn the hub asked for never began: the node stopped first (`how`
    /// is [`TurnEnd::Cut`]), or the engine refused its run
    /// ([`TurnEnd::Failed`]). It is ended so, with the reason, so the hub is
    /// not left waiting for a turn nobody is running. The message that was
    /// to open it goes into the list first when the engine never showed it.
    /// `false` when a turn is open: that one's own end is still to come.
    /// A cut is ended only while its message still waits, in the list or, run
    /// again, to begin a turn; a refusal ends the turn of the ask it was
    /// for. `turn_id`: the record's turn it was asked for in; none, the one
    /// its message says as it is shown here, or none at all where a turn waits
    /// already: a refusal that names none is never that turn's.
    ///
    /// Where the message of a newer turn waits as well: a refusal leaves it
    /// waiting, its own turn still to begin; a cut ends both at once, as the
    /// newer turn's end, since neither is running and the record runs that.
    /// Where it is the same message, asked for since in the newer turn, its
    /// run there is on its way: a refusal of the older one leaves it waiting
    /// and still to answer, and a cut ends nothing.
    pub fn never_began(&mut self, id: &str, why: &str, how: TurnEnd, now: Millis, who: &dyn Senders, turn_id: Option<TurnId>) -> bool {
        // A refusal that names no turn is of none that waits.
        let let_go = how == TurnEnd::Failed && turn_id.is_none();
        self.ends_unbegun(id, why, how, now, who, turn_id, let_go)
    }

    /// [`Merge::never_began`] of a turn the node stopped before it began,
    /// closed as cut already in its message's row. `coming`: whether a run of
    /// a message is on its way all the same, the hub having asked for it
    /// again, said here ([`Merge::note_waiting_turn`]) or not yet, whatever
    /// turn this names, if any: where it is `id`, this says nothing; where it
    /// is another, it is left waiting, in the list and by name, and this ends
    /// the older by itself.
    pub(crate) fn cut_unbegun(&mut self, id: &str, why: &str, now: Millis, who: &dyn Senders, turn_id: Option<TurnId>, coming: impl Fn(&str) -> bool) -> bool {
        if self.st.turn_open || coming(id) {
            return false;
        }
        let before = (self.st.waiting_before.clone(), self.st.waiting_message.clone(), self.st.waiting_turn.clone());
        // Each asked once: what it says may change meanwhile.
        let mut waits: Vec<String> = self.st.waiting.iter().chain(&self.st.yet_to_begin).chain(&self.st.waiting_message).cloned().collect();
        waits.retain(|message| coming(message));
        let later = |message: &str| waits.iter().any(|waiting| waiting == message);
        let (listed, waiting) = std::mem::take(&mut self.st.waiting).into_iter().partition::<Vec<_>, _>(|message| later(message));
        self.st.waiting = waiting;
        let Behind { asked, names } = self.leaves_waiting(later);
        let ended = self.never_began(id, why, TurnEnd::Cut, now, who, turn_id);
        if ended {
            // The end took the member's word with those it answers.
            self.st.waiting_member |= listed.iter().any(|message| from_a_member(message, who));
        }
        self.st.waiting.extend(listed);
        self.st.yet_to_begin.extend(asked);
        // Put back as it was: with nothing ended, nothing changed.
        if ended {
            self.puts_names_back(names);
        } else {
            (self.st.waiting_before, self.st.waiting_message, self.st.waiting_turn) = before;
        }
        ended
    }

    /// The engine refused the run of `id` after its turn, the record's
    /// `turn_id`, was let go (a stop cancelled it), and the hub ended that
    /// turn: its message is still answered, by an end under that turn's own
    /// name, which the hub takes for none it runs now. Every turn that waits
    /// by then waits on, and one that is open is not named by it. `false`
    /// then, as [`Merge::never_began`].
    pub(crate) fn let_go_refused(&mut self, id: &str, why: &str, now: Millis, who: &dyn Senders, turn_id: Option<TurnId>) -> bool {
        self.ends_unbegun(id, why, TurnEnd::Failed, now, who, turn_id, true)
    }

    /// [`Merge::never_began`]. `let_go`: whichever turn waits, the refused
    /// message's own asked for since too, is not the one refused.
    #[allow(clippy::too_many_arguments)]
    fn ends_unbegun(&mut self, id: &str, why: &str, how: TurnEnd, now: Millis, who: &dyn Senders, turn_id: Option<TurnId>, let_go: bool) -> bool {
        if self.st.turn_open {
            // Refused, no end of its own is to come. One the node stopped
            // before still waits, and has one.
            if how == TurnEnd::Failed {
                self.refused_behind(id, turn_id, let_go);
            }
            return false;
        }
        let named_waits = self.st.waiting_turn.is_some();
        // Asked for since in a newer turn, as told before it is shown here:
        // one its row alone names yet is still to be told, and says so then.
        let again = self.waits_in_newer(id, turn_id.as_ref());
        let own = self.name_of(id).filter(|_| again || let_go).cloned();
        // Its run there is on its way: a cut of the older says nothing, nor
        // shows the message, which that run does.
        if how != TurnEnd::Failed && again {
            return false;
        }
        if !self.seen.contains(id) {
            self.message(Seen { id: id.to_owned(), user: true, text: String::new() }, now, who);
        }
        // A turn the node stopped before it began ends only while its
        // message still waits: its turn may have ended since. A refusal is
        // the engine's verdict on one ask, said once for it: it ends that
        // ask's turn even for a message asked for again, which the list
        // shows once and so no longer waits.
        if how != TurnEnd::Failed && !self.st.waiting.iter().any(|waiting| waiting == id) {
            // One the list showed already waits, asked for again, by its name
            // or as one yet to begin ([`Merge::note_waiting_turn`]), both let
            // go as its turn begins: either still kept is of a turn that never
            // did. By the latter alone where it named none, or another's took
            // its name's place.
            if self.st.waiting_message.as_deref() != Some(id) && !self.st.yet_to_begin.iter().any(|asked| asked == id) {
                return false;
            }
            // Its end answers it, or it would never be run again.
            self.st.waiting.push(id.to_owned());
        }
        let mut newer = None;
        let behind = self.st.waiting_message.clone().filter(|other| {
            if let_go {
                named_waits
            } else if other == id {
                again
            } else {
                self.waits_in_newer(other, turn_id.as_ref())
            }
        });
        match behind {
            None if turn_id.is_some() => self.name_waiting_turn(id, turn_id),
            Some(other) if how == TurnEnd::Failed => {
                let shown = other != id && self.st.waiting.iter().position(|waiting| *waiting == other).map(|at| self.st.waiting.remove(at)).is_some();
                newer = Some((other, self.st.waiting_turn.take(), shown));
                self.name_waiting_turn(id, turn_id);
            }
            _ => {}
        }
        let outcome = if how == TurnEnd::Failed { TurnOutcome::Failed } else { TurnOutcome::Interrupted };
        // No process ran it: it ran on no grant, whatever the last did.
        self.run_grant = None;
        let end = |merge: &mut Self| merge.end_turn(outcome, Some(why.to_owned()), how, now, who.runs_on());
        if how == TurnEnd::Failed {
            self.end_alone(id, end);
            // Refused, it is run again when asked for again.
            self.ended_for_good &= !self.ended_messages.iter().any(|ended| ended == id);
        } else {
            end(self);
        }
        if let Some(own) = own.filter(|_| how == TurnEnd::Failed) {
            // Run again in it, and in the list by now: its to answer, not
            // answered by the end of the one refused.
            self.answered.retain(|answered| answered != id);
            self.note_waiting_turn(id, Some(own), who);
        }
        if let Some((other, turn_id, shown)) = newer {
            if other != id {
                self.name_waiting_turn(&other, turn_id);
            }
            if shown {
                self.st.waiting_member |= from_a_member(&other, who);
                self.st.waiting.push(other);
            }
        }
        true
    }

    fn close_action(&mut self, mut action: OpenAction, state: ActionState, now: Millis) {
        let traced = action.trace.take(&action.tool, now).unwrap_or_default();
        // A step its script was still running ended with it.
        action.code_mode.settle_open();
        let entry = action.entry(state, settled(action.subagent.clone(), state));
        let detail = action.with_code_mode(Some(ActionDetail { tool: action.tool.clone(), closed_by_node: true, ..traced }));
        self.push(now, action.block, false, Some(entry), detail, None);
    }

    fn streamed(&mut self, thinking: bool, text: String, seq: u64, now: Millis, who: &dyn Senders) {
        if text.is_empty() {
            return;
        }
        if !text.trim().is_empty() {
            self.background_commands();
        }
        self.open_unsaid(now, who);
        if self.text.as_ref().is_some_and(|open| open.thinking != thinking) {
            self.close_text(now);
        }
        if self.text.is_none() {
            let block = self.new_block();
            self.text = Some(OpenText { block, thinking, text: String::new(), since: now, from: seq, sent: false });
        }
        let cut = {
            let open = self.text.as_mut().expect("just set");
            if open.text.is_empty() {
                open.since = now;
                open.from = seq;
            }
            open.text.push_str(&text);
            open.text.len() >= TEXT_CUT_BYTES
        };
        if cut {
            self.flush_text();
        }
    }

    /// Cut the text that is waiting into a piece. The caller does this about
    /// every 50 ms while text is arriving.
    pub fn flush_text(&mut self) {
        let Some(open) = self.text.as_mut() else {
            // No text between: a subagent's progress is said now.
            self.say_progress(self.progress_at);
            return;
        };
        if open.text.is_empty() {
            return;
        }
        let (block, thinking, at) = (open.block, open.thinking, open.since);
        let text = std::mem::take(&mut open.text);
        open.sent = true;
        self.push(at, block, true, Some(body(thinking, text)), None, None);
        self.attempt_said(block);
    }

    /// Say every subagent's progress that moved on since it was last said:
    /// its call again, running, in its place. Beside it goes only what its
    /// subagents did since its last piece (their trace): what it was given
    /// is on its first piece. A subagent whose call returned and that was
    /// not said running again is said as its call ended, to carry its trace.
    fn say_progress(&mut self, now: Millis) {
        let mut due: Vec<(u64, EntryBody, bool, Option<ActionDetail>)> = Vec::new();
        let open = self.st.actions.values_mut().map(|action| (true, action));
        let returned = self.st.returned.values_mut().map(|action| (false, action));
        for (running, action) in open.chain(returned) {
            if !std::mem::take(&mut action.unsaid) {
                continue;
            }
            // Only what is new: a Code Mode call's steps whole ride its
            // closing piece alone ([`OpenAction::with_code_mode`]).
            let detail = action.trace.take(&action.tool, now);
            let (state, open, subagent) = if running || action.reopened {
                (ActionState::Running, true, action.subagent.clone())
            } else {
                let ended = action.ended.unwrap_or(ActionState::Done);
                (ended, false, settled(action.subagent.clone(), ended))
            };
            let entry = action.entry(state, subagent);
            due.push((action.block, entry, open, detail));
        }
        due.sort_by_key(|(block, ..)| *block);
        for (block, entry, open, detail) in due {
            self.push(now, block, open, Some(entry), detail, None);
        }
    }

    /// A subagent's call said once more, ended: how its subagent ended.
    fn say_subagent(&mut self, mut action: OpenAction, state: ActionState, now: Millis) {
        let detail = action.trace.take(&action.tool, now);
        let entry = action.entry(state, settled(action.subagent.clone(), state));
        self.push(now, action.block, false, Some(entry), detail, None);
    }

    /// The harness abandoned the model request in flight and sends it again
    /// (`attemptReset`): what that request streamed is not the reply. Text
    /// not yet cut into a piece goes; a block nothing of which was sent goes
    /// whole. A block of it already in the list (its thinking, closed when
    /// its text began, and its text so far) is closed as it stands, then
    /// taken back by a piece of its own ([`EntryFrame::retract`]): a hub or
    /// client from before keeps it closed as it stands. The retried answer
    /// starts a block of its own rather than running on from the abandoned
    /// words mid-sentence. Blocks of an earlier request (before a call, an
    /// ask or a message) stand, and are never taken back.
    fn attempt_reset(&mut self, now: Millis) {
        if let Some(open) = self.text.as_mut() {
            open.text.clear();
        }
        if self.text.as_ref().is_some_and(|open| !open.sent) {
            self.text = None;
        }
        self.close_text(now);
        for block in std::mem::take(&mut self.st.attempt_blocks) {
            self.st.seq += 1;
            self.out.push(EntryFrame {
                thread: self.thread.clone(),
                seq: self.st.seq,
                at: now,
                block,
                open: false,
                entry: None,
                detail: None,
                turn: None,
                ask: None,
                retract: true,
            });
        }
    }

    /// Whether a subagent whose call returned is still said running: work in
    /// the background that only its own end, or its process's, ends.
    pub fn background_running(&self) -> bool {
        self.st.returned.values().any(|action| action.reopened)
    }

    /// Say every subagent still working after its call returned ended
    /// (`state`), with what it did since its last piece: nothing will end it
    /// (its turn was cut, its process is gone). Each
    /// is kept, so a step it does take after all says it running again. No
    /// turn opens. `true` when one was said.
    pub fn close_background(&mut self, state: ActionState, now: Millis) -> bool {
        // One whose chat was left draining runs in that process, not the
        // foreground's: its drain's end says it ended.
        let running: Vec<String> = self.st.returned.iter().filter(|(_, action)| action.reopened && action.draining_chat.is_none()).map(|(key, _)| key.clone()).collect();
        for key in &running {
            if let Some(action) = self.st.returned.get_mut(key) {
                action.reopened = false;
                action.finished = false;
                action.unsaid = false;
                action.ended = Some(state);
            }
            self.say_returned(key, state, now);
        }
        self.compact_settled();
        !running.is_empty()
    }

    /// Compact every call kept after it returned whose subagent has settled
    /// ([`OpenAction::compact`]). Not while text is waiting to be cut: a
    /// restart reads the journal again from that text's first word, and what
    /// was counted since must still count once.
    fn compact_settled(&mut self) {
        if self.has_text_waiting() {
            return;
        }
        for action in self.st.returned.values_mut() {
            if action.settled() {
                action.compact();
            }
        }
    }

    /// Let go of every call whose subagent could still work on: one still
    /// working is said ended (`state`); one with steps of its trace left to
    /// carry says them, as it ended.
    fn let_go_returned(&mut self, state: ActionState, now: Millis) {
        let (draining, gone): (BTreeMap<String, OpenAction>, BTreeMap<String, OpenAction>) = std::mem::take(&mut self.st.returned).into_iter().partition(|(_, action)| action.draining_chat.is_some());
        self.st.returned = draining;
        self.say_let_go(gone, state, now);
    }

    /// Say each of `gone` let go, as [`Self::let_go_returned`] does: one
    /// still working ended (`state`), one with steps of its trace left to
    /// carry as it ended.
    fn say_let_go(&mut self, gone: BTreeMap<String, OpenAction>, state: ActionState, now: Millis) {
        for (_, action) in gone {
            if action.reopened {
                self.say_subagent(action, state, now);
            } else if action.unsaid || action.trace.due() {
                let ended = action.ended.unwrap_or(state);
                self.say_subagent(action, ended, now);
            }
        }
    }

    /// The thread's foreground moved from engine chat `from` to `to` (NH-3,
    /// a handoff). Where `from` is left draining, every call kept after it
    /// returned that ran there is marked as its: its subagent works on in
    /// that process, and the new foreground's first session never says it
    /// failed. One marked as `to`'s (a draining chat taken up again as the
    /// foreground) is the foreground's own again.
    pub fn rechat_returned(&mut self, from: &str, from_draining: bool, to: &str) {
        for action in self.st.returned.values_mut() {
            let marked = match action.draining_chat.as_deref() {
                Some(chat) if chat == to => None,
                None if from_draining && from != to => Some(from.to_owned()),
                _ => continue,
            };
            action.draining_chat = marked;
            self.state_changed = true;
        }
    }

    /// The drain of engine chat `chat` ended (NH-3): each call kept after it
    /// returned that ran there is let go, one still working said ended as
    /// the drain did (`state`: done when its work finished, failed when it
    /// was lost, cut off or stopped). `following`: the list still follows
    /// that chat (its drain ended before its foreground moved on), so every
    /// call it keeps is that chat's. `true` when one was let go.
    pub fn settle_drained(&mut self, chat: &str, following: bool, state: ActionState, now: Millis) -> bool {
        let (gone, kept): (BTreeMap<String, OpenAction>, BTreeMap<String, OpenAction>) = std::mem::take(&mut self.st.returned)
            .into_iter()
            .partition(|(_, action)| match action.draining_chat.as_deref() {
                Some(of) => of == chat,
                None => following,
            });
        self.st.returned = kept;
        let any = !gone.is_empty();
        self.state_changed |= any;
        self.say_let_go(gone, state, now);
        any
    }

    /// Make room for one more call kept after it returned, past
    /// [`MAX_RETURNED_SUBAGENTS`]: the oldest whose subagent said its own
    /// end goes first, then the oldest never heard from since its call
    /// returned, then the oldest still working, said ended as its call did.
    fn make_room_for_returned(&mut self, now: Millis) {
        while self.st.returned.len() >= MAX_RETURNED_SUBAGENTS {
            let rank = |action: &OpenAction| match (action.reopened, action.finished) {
                (false, true) => 0u8,
                (false, false) => 1,
                (true, _) => 2,
            };
            let Some(gone) = self.st.returned.iter().min_by_key(|(_, action)| (rank(action), action.block)).map(|(key, _)| key.clone()) else {
                return;
            };
            let Some(action) = self.st.returned.remove(&gone) else {
                return;
            };
            if action.reopened || action.unsaid || action.trace.due() {
                let ended = action.ended.unwrap_or(ActionState::Done);
                self.say_subagent(action, ended, now);
            }
        }
    }

    /// End the block of streamed text, if one is open.
    fn close_text(&mut self, now: Millis) {
        if let Some(open) = self.text.take()
            && (!open.text.is_empty() || open.sent)
        {
            let at = if open.text.is_empty() { now } else { open.since };
            self.push(at, open.block, false, Some(body(open.thinking, open.text)), None, None);
            self.attempt_said(open.block);
        }
        // What waited for the text to end is said after it.
        self.say_progress(now);
    }

    fn action_started(&mut self, id: String, call: Value, now: Millis, who: &dyn Senders) {
        self.open_unsaid(now, who);
        self.close_text(now);
        self.attempt_stands();
        let (call, keeps) = kept_out(call);
        let (narrated, tool) = action_label::narrate(&call, who);
        let is_exec = call.get("kind").and_then(Value::as_str) == Some(COMMAND);
        let command = if is_exec { call.get("command").and_then(Value::as_str).and_then(kept_command) } else { None };
        let runs_code = runs_code(&call);
        let (block, entry, traced) = match self.st.actions.get_mut(&id) {
            // Said again: a harness may say more of a call as it goes (a skill
            // that turns out to run as a subagent, a spawn given its title).
            // Its newest words stand, and its progress so far is kept.
            Some(open) => {
                open.narrated(narrated);
                open.command = command;
                open.tool = tool.clone();
                open.is_exec = is_exec;
                open.keeps_secret |= keeps;
                match (open.subagent.as_mut(), subagent_of(&call)) {
                    (None, now) => open.subagent = now.map(|run| SubagentRun { id: Some(id.clone()), ..run }),
                    (Some(run), Some(now)) => {
                        if run.task.is_empty() || !now.task.is_empty() {
                            run.task = now.task;
                        }
                        run.model = run.model.take().or(now.model);
                    }
                    (Some(_), None) => {}
                }
                open.runs_code = runs_code && open.subagent.is_none();
                // Its steps seen so far say it still, whatever its script says.
                if open.runs_code {
                    open.narrated_by_steps();
                }
                open.hinted(&call);
                (open.block, open.entry(ActionState::Running, open.subagent.clone()), open.trace.take(&tool, now))
            }
            None => {
                let block = self.new_block();
                let starts_thread = who.starts_a_thread(&call);
                let subagent = subagent_of(&call).map(|run| SubagentRun { id: Some(id.clone()), ..run });
                let runs_code = runs_code && subagent.is_none();
                let mut action = OpenAction { block, command, tool: tool.clone(), starts_thread, subagent, is_exec, runs_code, keeps_secret: keeps, ..OpenAction::default() };
                action.narrated(narrated);
                action.hinted(&call);
                let entry = action.entry(ActionState::Running, action.subagent.clone());
                self.st.actions.insert(id, action);
                (block, entry, None)
            }
        };
        let detail = ActionDetail { tool, input: Some(call), ..traced.unwrap_or_default() };
        self.push(now, block, true, Some(entry), Some(detail), None);
    }

    fn action_ended(&mut self, id: String, failed: bool, mut output: Option<String>, exit_code: Option<i32>, images: Vec<String>, now: Millis) {
        let mut action = match self.st.actions.remove(&id) {
            Some(action) => action,
            // A return with no call before it: the call was made before the
            // node first read this journal.
            None => OpenAction { block: self.new_block(), label: "tool".into(), ..OpenAction::default() },
        };
        let state = if failed { ActionState::Failed } else { ActionState::Done };
        // What its subagent did since its last piece goes with its return.
        let traced = action.trace.take(&action.tool, now).unwrap_or_default();
        // A step its script never said the end of ended with it.
        action.code_mode.settle_open();
        // What its creating steps made but never said themselves is in the
        // call's own answer.
        if let Some(answer) = output.as_deref().filter(|_| !failed) {
            action.code_mode.made_from_answer(answer, self.thread.as_str());
        }
        // A message that waits for a yes, or was not sent, is never said sent.
        if let Some(unsent) = action_label::unsent(action.tool_id.as_deref(), output.as_deref()).filter(|_| !failed) {
            action.done_label = Some(unsent.to_owned());
        }
        action.seal_output(failed || exit_code.is_some_and(|code| code != 0), &mut output);
        action.row_hint = if failed { None } else { row_hint::settled(action.row_hint.as_ref(), action.tally.as_ref(), output.as_deref(), exit_code) };
        // One that failed says so itself; this one's words would say it done.
        if !failed && row_hint::ended_badly(action.tally.as_ref(), output.as_deref(), exit_code) {
            action.done_label = Some(action_label::ended_badly(action.integration.as_deref(), action.tool_id.as_deref()));
        }
        // The pictures its script showed (Pi's `image()`).
        if action.runs_code {
            let new = action.code_mode.new_images(images);
            action.code_mode.images.extend(new);
        }
        if action.subagent.is_some() {
            // Its subagent may work on after its call returned (a background
            // agent): what it does is still said on this call.
            let mut kept = OpenAction { ended: Some(state), unsaid: false, ..action.clone() };
            if !self.st.returned.contains_key(&id) {
                self.make_room_for_returned(now);
            }
            // One whose subagent said its own end (an agent the call waited
            // for) keeps only what it shows.
            if kept.finished && kept.settled() && !self.has_text_waiting() {
                kept.compact();
            }
            self.st.returned.insert(id, kept);
        }
        // The call is said ended; a subagent under it still said running
        // ended with it. One that works on (a background agent) is said
        // running again by its next step.
        let entry = action.entry(state, settled(action.subagent.clone(), state));
        let detail = action.with_code_mode(Some(ActionDetail { tool: action.tool.clone(), output: output.or(action.told.clone()), exit_code, ..traced }));
        self.push(now, action.block, false, Some(entry), detail, None);
    }

    /// One event of a subagent the harness started under one of this
    /// thread's calls, at any depth. The subagents under the call are kept
    /// as a tree, each by the id of the call that started it. A harness
    /// tags a nested subagent's traffic with that call's id alone, not with
    /// the call at the top: the run of that id is found in the trees of the
    /// calls open or returned, and its call takes it. (Traffic wrapped once
    /// more for each level, the top call outermost, is read too.)
    ///
    /// A call it makes, and one that fails, move on the run it is of and
    /// every one above it (a run's figures cover everything under it, so
    /// the one at the top counts as it always has); what it is doing now is
    /// said on that run and on the one at the top. Each is counted once
    /// however often the harness says it. A call that starts a subagent
    /// adds it under the one that made the call; one wrapped under a run
    /// not seen yet adds that run. A nested subagent's own end marks it
    /// alone: only the one at the top ends the call's work. The progress is
    /// said with the next cut (never between the pieces of streaming text).
    /// A subagent whose call already returned is said running again, and
    /// its own end ends it. Nothing else of it is an entry here: its own
    /// words are its own transcript's. Past [`MAX_SUBAGENT_DEPTH`] or
    /// [`MAX_SUBAGENT_NODES`], what a subagent does counts toward the
    /// deepest one kept above it, and its end marks nothing.
    ///
    /// Every step of every subagent under the call (what it was asked,
    /// thought and said, each call and its return, what went wrong, how it
    /// ended) is also kept as the call's trace, each tagged with the
    /// subagent it is of, and carried beside the call's next piece, never on
    /// its entry ([`SubagentTrace`]): the hub keeps it off the transcript
    /// and puts it together when the call is opened.
    fn subagent_event(&mut self, seq: u64, event: &Value, now: Millis, who: &dyn Senders) {
        let Some(parent) = event.get("parentToolUseId").and_then(Value::as_str) else {
            return;
        };
        // Traffic wrapped once more for each level: the calls that started
        // each subagent below the one tagged.
        let mut wrapped: Vec<String> = Vec::new();
        let (mut inner, mut under) = (event.get("event"), parent);
        while let Some(nested) = inner.filter(|e| e.get("type").and_then(Value::as_str) == Some("subagent")) {
            let started_by = nested.get("parentToolUseId").and_then(Value::as_str);
            under = started_by.unwrap_or(under);
            wrapped.push(started_by.unwrap_or_default().to_owned());
            inner = nested.get("event");
        }
        let Some(inner) = inner else {
            return;
        };
        // A Code Mode call's script calling its tools: each a step of the
        // call, never a call of its own nor a subagent's.
        if wrapped.is_empty() && self.st.actions.get(parent).is_some_and(|action| action.runs_code) {
            self.code_mode_step(parent, inner, now, who);
            return;
        }
        // Only a call that started a subagent takes its traffic: a driver
        // that keyed it wrong never turns an ordinary call into one.
        let Some(Owner { top, open, mut path, mut cut }) = self.owner_of(parent) else {
            return;
        };
        if !cut {
            for id in wrapped {
                if path.len() + 1 < MAX_SUBAGENT_DEPTH {
                    path.push(id);
                } else {
                    cut = true;
                    break;
                }
            }
        }
        enum Step {
            /// A call it made: what it reads while it runs, the subagent it
            /// starts, its trace step, and whether it is plumbing (traced,
            /// never counted nor said as what the subagent does).
            Call(String, Option<SubagentRun>, Box<SubagentTraceItem>, bool),
            Failed,
            /// A call that wrote to someone came back with nothing gone out:
            /// what it read while it ran, what it is said as now, and its
            /// trace step, said so.
            Unsent(String, String, Box<SubagentTraceItem>),
            Ended(ActionState),
            /// Given more to do (a message, a steer): one said ended works on.
            Given,
            /// A step of its trace alone: nothing of its progress moves.
            Traced,
        }
        let kind = inner.get("type").and_then(Value::as_str).unwrap_or_default();
        if !matches!(kind, "toolCall" | "toolResult" | "done" | "textDelta" | "reasoningDelta" | "userMessage" | "steered" | "error" | "assistantMessageCompleted" | "attemptReset") {
            return;
        }
        let id = inner.get("id").and_then(Value::as_str).filter(|id| !id.is_empty());
        let words = |name: &str| inner.get(name).and_then(Value::as_str).map(str::to_owned).filter(|text| !text.trim().is_empty());
        let call = id.map(|id| format!("{under}/{id}"));
        let Some(action) = (if open { self.st.actions.get_mut(&top) } else { self.st.returned.get_mut(&top) }) else {
            return;
        };
        let Some(run) = action.subagent.as_mut() else {
            return;
        };
        // A subagent first heard from by what it says is kept in the tree as
        // one by a call would be, while there is room.
        let mut grew = false;
        if !cut && !path.is_empty() && !matches!(kind, "done" | "attemptReset") {
            let before = self::under(run);
            along(run, &path, &mut |_, _| {});
            grew = self::under(run) > before;
        }
        // The subagent this event is of, as its trace names it: the run the
        // tree keeps it under (one past the depth or count kept, or with no
        // id of its own, is the deepest kept above it); none for the one the
        // call itself started.
        let of = kept_id(run, &path);
        // Wrapped with no id of its own: its steps are tagged with the run
        // above it, so its end is not that run's end, in the trace.
        let stray = path.last().is_some_and(String::is_empty);
        let item_of = |kind: SubagentTraceKind| SubagentTraceItem {
            subagent_id: of.clone(),
            at: now,
            kind,
            call_id: id.map(str::to_owned),
            label: None,
            tool: None,
            text: None,
            input: None,
            is_error: false,
            status: None,
            category: None,
            visibility: None,
            integration: None,
        };
        let step = match kind {
            "toolCall" => {
                let (called, keeps) = &call_of(inner);
                let (narrated, tool) = action_label::narrate(called, who);
                if let Some(call) = call.as_ref().filter(|_| *keeps) {
                    action.secret_calls.made(call.clone(), &tool);
                }
                let internal = narrated.is_internal();
                // Said again once its answer said nothing went out, it is
                // still not said sent, nor being sent.
                let unsent = call
                    .as_ref()
                    .and_then(|key| action.labeled.iter().find(|(seen, _)| seen == key))
                    .map(|(_, done)| done.clone())
                    .filter(|done| action_label::says_unsent(&narrated.tool_id, done));
                let item = Box::new(SubagentTraceItem {
                    label: Some(unsent.clone().unwrap_or(narrated.done)),
                    tool: Some(tool),
                    input: Some(called.clone()),
                    category: Some(narrated.category),
                    visibility: internal.then_some(ActionVisibility::Internal),
                    integration: narrated.integration,
                    ..item_of(SubagentTraceKind::ToolCall)
                });
                // One answered already waits for nothing.
                let waits = |key: &String| action.outward.iter().any(|step| step.key == *key) || !action.trace.answered.contains_key(key);
                if let Some(key) = call.as_ref().filter(|key| action_label::writes_out(&narrated.tool_id) && waits(key)) {
                    let mut item = (*item).clone();
                    item.input = item.input.map(clip_input);
                    note_outward(&mut action.outward, OutwardStep { key: key.clone(), tool_id: narrated.tool_id, active: narrated.active.clone(), item });
                }
                Step::Call(unsent.unwrap_or(narrated.active), subagent_of(called), item, internal)
            }
            // Answered, a step that writes to someone is let go, so those
            // kept are all in flight. An answer with nothing in it may be
            // said again with more: its step waits on.
            "toolResult" => {
                let failed = inner.get("isError").and_then(Value::as_bool) == Some(true);
                let output = words("output");
                let at = call.as_ref().filter(|_| failed || output.is_some()).and_then(|key| action.outward.iter().position(|step| step.key == *key));
                let step = at.and_then(|at| action.outward.remove(at));
                // A message that waits for a yes, or was not sent, is never
                // said sent.
                let said = step.filter(|_| !failed).and_then(|step| {
                    let said = action_label::unsent(Some(&step.tool_id), output.as_deref())?.to_owned();
                    // In its place: what was said after it is still later.
                    if let Some((_, done)) = action.labeled.iter_mut().find(|(seen, _)| *seen == step.key) {
                        done.clone_from(&said);
                    }
                    let item = Box::new(SubagentTraceItem { label: Some(said.clone()), ..step.item });
                    Some(Step::Unsent(step.active, said, item))
                });
                said.unwrap_or(if failed { Step::Failed } else { Step::Traced })
            }
            "done" => Step::Ended(match inner.get("status").and_then(Value::as_str) {
                Some("completed" | "interrupted") => ActionState::Done,
                _ => ActionState::Failed,
            }),
            "userMessage" | "steered" => Step::Given,
            _ => Step::Traced,
        };
        // Its trace: every step, a call once it counts. A journal read again
        // after a restart adds nothing it already added. Words that stream are
        // carried at most every second; any other step carries them at once.
        let replay = seq != 0 && seq <= action.trace.traced_to;
        let trace = &mut action.trace;
        let traced = !replay
            && match kind {
                // The engine sealed it, but for a journal an older one wrote.
                "userMessage" => trace.add(SubagentTraceItem { text: words("text").map(told), call_id: None, ..item_of(SubagentTraceKind::Prompt) }),
                "steered" => match words("text").or_else(|| words("message")) {
                    Some(text) => trace.add(SubagentTraceItem { text: Some(told(text)), call_id: None, ..item_of(SubagentTraceKind::Prompt) }),
                    None => trace.due(),
                },
                "textDelta" | "reasoningDelta" => {
                    let kind = if kind == "textDelta" { SubagentTraceKind::Reply } else { SubagentTraceKind::Thinking };
                    let text = inner.get("text").and_then(Value::as_str).unwrap_or_default();
                    trace.stream(kind, of.clone(), text, now) && trace.stream_due(now)
                }
                // What it said so far is carried at its message's end.
                "assistantMessageCompleted" => trace.due(),
                // Its request sent again: what that attempt said and no
                // piece carried yet is not what it said. Only of a run kept
                // as itself: one past the depth or count kept, with no id of
                // its own, or never heard from is tagged with a run above
                // it, whose trailing words are that run's, not the attempt's.
                "attemptReset" => {
                    if !cut && !stray && kept_as_itself(run, &path) {
                        trace.rewind(&of);
                    }
                    false
                }
                "toolResult" => {
                    let failed = inner.get("isError").and_then(Value::as_bool) == Some(true);
                    let kept = action.secret_calls.returned(call.as_deref());
                    let text = returned(kept, failed || exited_badly(inner), words("output"));
                    // Its call is said again, by what came of it, before its
                    // return.
                    let relabeled = matches!(&step, Step::Unsent(.., item) if trace.keyed(call.as_deref(), (**item).clone()));
                    relabeled | trace.keyed(call.as_deref(), SubagentTraceItem { text, is_error: failed, ..item_of(SubagentTraceKind::ToolResult) })
                }
                "error" => trace.add(SubagentTraceItem { text: returned(None, true, words("message")), is_error: true, call_id: None, ..item_of(SubagentTraceKind::Error) }),
                // One past what is kept, or with no id of its own: its end
                // marks nothing in the trace (its steps are tagged with a
                // run above it, whose end it is not).
                "done" if cut || stray => false,
                "done" => {
                    let status = inner.get("status").and_then(Value::as_str).map(str::to_owned);
                    let failed = !matches!(status.as_deref(), Some("completed" | "interrupted"));
                    trace.add(SubagentTraceItem { text: returned(None, failed, words("result").or_else(|| words("error"))), is_error: failed, status, call_id: None, ..item_of(SubagentTraceKind::Done) })
                }
                _ => false,
            };
        if !replay {
            trace.traced_to = trace.traced_to.max(seq);
        }
        // Work after its call returned (and after its own end): it works on,
        // and is said running again. A return, an end or a message's close
        // alone is not work.
        // Plumbing is no work: it never says a subagent running again nor
        // keeps one that ended from being taken as finished.
        let plumbing = matches!(step, Step::Call(.., true));
        let works = matches!(kind, "toolCall" | "userMessage" | "steered" | "textDelta" | "reasoningDelta") && !plumbing;
        let reopens = !open && works && path.is_empty() && !action.reopened;
        if works && path.is_empty() {
            action.finished = false;
        }
        match step {
            // The end of the one at the top: of the run the call itself
            // started, never of one found under it.
            Step::Ended(state) if path.is_empty() && !cut => {
                action.finished = true;
                if open {
                    // A call still open is ended by its own return; how its
                    // subagent ended is carried now.
                    if traced {
                        action.unsaid = true;
                        self.progress_at = now;
                    }
                    return;
                }
                // Said ended again, with what it did since, if it was said
                // running again or has steps to carry. It is kept, past the
                // turn's end too: it may be given more to do.
                let say = action.reopened || action.trace.due();
                action.reopened = false;
                action.ended = Some(state);
                action.unsaid = false;
                if say {
                    self.close_text(now);
                    self.say_returned(&top, state, now);
                }
                self.compact_settled();
                return;
            }
            Step::Ended(state) => {
                let mut moved = false;
                // One past what is kept has nothing kept to mark.
                if !cut {
                    along(run, &path, &mut |node, at| {
                        if at == At::Exact && node.state != Some(state) {
                            node.state = Some(state);
                            // What it did last reads as done, as it is.
                            node.last = node.last.take().map(|last| action_label::settle(&last));
                            moved = true;
                        }
                    });
                }
                if !moved {
                    if traced {
                        action.unsaid = true;
                        self.progress_at = now;
                    }
                    return;
                }
            }
            Step::Call(last, spawn, item, internal) => {
                // What its trace said of it last, while no piece has carried
                // it yet: what it was said to be doing, if it was a step.
                let was = action
                    .trace
                    .pending
                    .iter()
                    .rev()
                    .find(|traced| traced.kind == SubagentTraceKind::ToolCall && traced.call_id.as_deref() == id && traced.subagent_id == of)
                    .and_then(|traced| traced.label.clone())
                    // Carried already: what it was said to be last, as kept.
                    .or_else(|| call.as_ref().and_then(|key| action.labeled.iter().rev().find(|(seen, _)| seen == key).map(|(_, done)| done.clone())));
                let done = item.label.clone();
                // Said again: its trace step is changed to what it says now.
                let changed = !replay && action.trace.keyed(call.as_deref(), *item);
                if let Some(key) = call.as_deref() {
                    note_labeled(&mut action.labeled, key, done.filter(|_| !internal));
                }
                // Plumbing (a spilled output read back, a tool looked up) is
                // in the trace alone: it is no step of the subagent's, never
                // what it is said to be doing, and takes no room among the
                // calls counted. A call said as a step first and as plumbing
                // after (its spilled output's path came later) is a step no
                // more: uncounted, and no longer its last.
                if internal {
                    let counted = call.as_ref().and_then(|key| action.seen.iter().position(|seen| seen == key));
                    if let Some(at) = counted {
                        action.seen.remove(at);
                        along(run, &path, &mut |node, _| {
                            node.steps = node.steps.saturating_sub(1);
                            if was.is_some() && node.last.as_deref().map(action_label::settle) == was {
                                node.last = None;
                            }
                        });
                    }
                    if changed || counted.is_some() {
                        action.unsaid = true;
                        self.progress_at = now;
                    }
                    return;
                }
                // Counted once, the first time it is said as a step (one said
                // as plumbing first counts now).
                let new = call.as_ref().is_none_or(|key| note_seen(&mut action.seen, key.clone()));
                // Said again with nothing new; a spawn may name its model late.
                if !new && spawn.is_none() && run.last.as_deref() == Some(last.as_str()) && !reopens {
                    if changed {
                        action.unsaid = true;
                        self.progress_at = now;
                    }
                    return;
                }
                let mut landed: Option<Option<String>> = None;
                along(run, &path, &mut |node, at| {
                    if new {
                        node.steps = node.steps.saturating_add(1);
                        // A step under one said ended: it works on after all.
                        if node.state.is_some() {
                            node.state = Some(ActionState::Running);
                        }
                    }
                    if at != At::Over {
                        node.last = Some(last.clone());
                        landed = Some(node.id.clone());
                    }
                });
                // The one at the top says the latest call anywhere under it.
                run.last = Some(last);
                // It started a subagent of its own: kept under it while there
                // is depth and room, else remembered with the run it counts
                // toward.
                if let (Some(spawn), Some(id)) = (spawn, id) {
                    let mut kept = false;
                    if !cut && path.len() + 1 < MAX_SUBAGENT_DEPTH {
                        let mut deeper = path.clone();
                        deeper.push(id.to_owned());
                        along(run, &deeper, &mut |node, at| {
                            if at == At::Exact {
                                kept = true;
                                if node.task.is_empty() || !spawn.task.is_empty() {
                                    node.task = spawn.task.clone();
                                }
                                if node.model.is_none() {
                                    node.model = spawn.model.clone();
                                }
                            }
                        });
                    }
                    if !kept
                        && let Some(Some(into)) = landed
                        && (action.folded.contains_key(id) || action.folded.len() < MAX_SUBAGENT_FOLDED)
                    {
                        action.folded.insert(id.to_owned(), into);
                    }
                }
            }
            Step::Failed => {
                if !call.is_none_or(|key| note_seen(&mut action.seen, format!("!{key}"))) {
                    if traced {
                        action.unsaid = true;
                        self.progress_at = now;
                    }
                    return;
                }
                along(run, &path, &mut |node, _| node.failed = node.failed.saturating_add(1));
            }
            // What it was said to be doing last, at the top and in the
            // subagent it is of, unless a later step took its place there.
            Step::Unsent(active, said, _) => {
                let latest = |under: &str| action.labeled.iter().rev().find(|(key, _)| key.starts_with(under)).is_some_and(|(key, _)| Some(key) == call.as_ref());
                let mut moved = grew;
                let mut settle = |run: &mut SubagentRun| {
                    if run.last.as_ref() == Some(&active) {
                        run.last = Some(said.clone());
                        moved = true;
                    }
                };
                if latest("") {
                    settle(run);
                }
                if !path.is_empty() && latest(&format!("{under}/")) {
                    along(run, &path, &mut |node, at| {
                        if at != At::Over {
                            settle(node);
                        }
                    });
                }
                if !moved {
                    if traced {
                        action.unsaid = true;
                        self.progress_at = now;
                    }
                    return;
                }
            }
            // Given more to do: a nested one said ended works on; the one at
            // the top, after its call returned, is said running again.
            Step::Given => {
                let mut moved = reopens || grew;
                if !cut && !path.is_empty() {
                    along(run, &path, &mut |node, at| {
                        if at == At::Exact && node.state.is_some_and(|state| state != ActionState::Running) {
                            node.state = Some(ActionState::Running);
                            moved = true;
                        }
                    });
                }
                if !moved {
                    if traced {
                        action.unsaid = true;
                        self.progress_at = now;
                    }
                    return;
                }
            }
            // Its trace moved on, not its progress, unless it works on after
            // its call returned: then it is said running again.
            Step::Traced => {
                if traced || reopens || grew {
                    action.unsaid = true;
                    action.reopened |= reopens;
                    self.progress_at = now;
                }
                return;
            }
        }
        action.unsaid = true;
        action.reopened |= !open && (works || action.reopened);
        self.progress_at = now;
    }

    /// A tool a Code Mode call's script called (`toolCall`), or what it
    /// returned (`toolResult`), under the open call `parent`: kept as one of
    /// its steps, said again by id in place. Its first
    /// [`CODE_MODE_STEPS_KEPT`] are kept whole; past them each is counted
    /// once and its tool named, and a picture it returned is the call's. What a step that went well returned
    /// names what it made ([`made_ids`]). The call is said by its steps from
    /// then on ([`action_label::code_mode_observed`]), and said again, in
    /// place, with the next cut.
    fn code_mode_step(&mut self, parent: &str, inner: &Value, now: Millis, who: &dyn Senders) {
        let kind = inner.get("type").and_then(Value::as_str).unwrap_or_default();
        let Some(id) = inner.get("id").and_then(Value::as_str).filter(|id| !id.is_empty()).map(str::to_owned) else {
            return;
        };
        let Some(action) = self.st.actions.get_mut(parent) else {
            return;
        };
        let run = &mut action.code_mode;
        match kind {
            "toolCall" => {
                let (called, keeps) = &call_of(inner);
                // A harness's own look at what tools there are (OpenCode's
                // `search` in a script) is said as one, plumbing tucked
                // away; what it was given is kept as it was.
                let (narrated, _) = if action_label::is_discovery_call(called) {
                    action_label::narrate(&serde_json::json!({ "kind": "unknown", "name": "tool_search" }), who)
                } else {
                    action_label::narrate(called, who)
                };
                let tool_id = pill_proto::transcript::normalize_inner_tool_id(&narrated.tool_id);
                if !run.tools.contains(&tool_id) && run.tools.len() < CODE_MODE_TOOLS_KEPT {
                    run.tools.push(tool_id.clone());
                }
                let internal = narrated.is_internal();
                let hinted = row_hint::plan(called, narrated.integration.as_deref());
                // Said again once it ended badly, it is still no work done.
                let badly = run.steps.iter().any(|step| step.summary.id == id && step.ended_badly);
                let narrated = if badly { NarratedAction { done: action_label::ended_badly(narrated.integration.as_deref(), Some(&narrated.tool_id)), ..narrated } } else { narrated };
                // Nor is one whose message did not go out said sent.
                let unsent = run.steps.iter().find(|step| step.summary.id == id).and_then(|step| step.unsent.clone());
                let narrated = match unsent {
                    Some(done) => NarratedAction { done, ..narrated },
                    None => narrated,
                };
                // Said as a direct call of its tool is: its plumbing tucked
                // away, its integration's icon, when it started.
                let summary = CodeModeStepSummary {
                    id: id.clone(),
                    tool_id: tool_id.clone(),
                    label: narrated.done.clone(),
                    category: Some(narrated.category),
                    ok: None,
                    duration_ms: None,
                    path: step_path(called),
                    visibility: internal.then_some(ActionVisibility::Internal),
                    integration: narrated.integration.clone(),
                    row_hint: hinted.said(),
                    created_entities: Vec::new(),
                    started_at: Some(now),
                    images: Vec::new(),
                };
                match run.steps.iter().position(|step| step.summary.id == id) {
                    // Said again: its newest words stand, how it went kept.
                    Some(at) => {
                        let step = &mut run.steps[at];
                        let kept = std::mem::take(&mut step.summary.created_entities);
                        let images = std::mem::take(&mut step.summary.images);
                        // One that returned already says what came back.
                        let summary = if step.summary.ok.is_some() { CodeModeStepSummary { row_hint: step.summary.row_hint.take(), ..summary } } else { summary };
                        step.tally = hinted.tally;
                        step.summary = CodeModeStepSummary { ok: step.summary.ok, duration_ms: step.summary.duration_ms, started_at: step.summary.started_at.or(summary.started_at), created_entities: kept, images, ..summary };
                        step.active = narrated.active;
                        step.internal = internal;
                        step.keeps_secret |= keeps;
                        if let Some(call) = run.calls.iter_mut().find(|call| call.id == id) {
                            call.tool_id = tool_id;
                            call.label = narrated.done;
                            call.category = Some(narrated.category);
                            call.path = step.summary.path.clone();
                            call.integration = step.summary.integration.clone();
                            call.input = Some(clip_input(called.clone()));
                        }
                    }
                    None if run.steps.len() < CODE_MODE_STEPS_KEPT => {
                        run.calls.push(CodeModeCallDetail {
                            id: id.clone(),
                            tool_id,
                            label: narrated.done,
                            category: Some(narrated.category),
                            path: summary.path.clone(),
                            integration: summary.integration.clone(),
                            input: Some(clip_input(called.clone())),
                            ..CodeModeCallDetail::default()
                        });
                        run.steps.push(CodeModeStep { summary, active: narrated.active, internal, started_at: now, made: false, keeps_secret: *keeps, tally: hinted.tally, ended_badly: false, unsent: None });
                    }
                    None => {
                        // Counted the first time it is said.
                        if note_seen(&mut action.seen, id) {
                            run.past += 1;
                        }
                        // Its script still gives back what it was given.
                        action.keeps_secret |= *keeps;
                    }
                }
            }
            "toolResult" => {
                let failed = inner.get("isError").and_then(Value::as_bool) == Some(true);
                let output = inner.get("output").and_then(Value::as_str).filter(|text| !text.trim().is_empty());
                // A result is a kept step's, by its id, or nothing of the
                // call's: one past those kept, or of a step never said, is
                // counted already and makes no chip. Its pictures are the
                // call's own: a script's last screenshot is never lost to
                // how many steps came before it.
                let images = run.new_images(result_images(inner));
                let Some(at) = run.steps.iter().position(|step| step.summary.id == id) else {
                    if action.seen.contains(&id) {
                        run.images.extend(images);
                    }
                    return action_moved(action, &mut self.progress_at, now);
                };
                // What a creating step that went well made, as the same call
                // made directly would say it ([`created_ids`]).
                if !failed && let Some(output) = output {
                    let tool_id = run.steps[at].summary.tool_id.clone();
                    let given = run.calls.iter().find(|call| call.id == id).and_then(|call| call.input.clone());
                    let made = created_ids(&tool_id, output, given.as_ref());
                    let mine = run.keep_made(made, self.thread.as_str());
                    if !mine.is_empty() {
                        run.steps[at].made = true;
                        run.steps[at].summary.created_entities = mine;
                    }
                }
                let step = &mut run.steps[at];
                let said = inner.get("durationMs").and_then(Value::as_u64);
                let took = said.or_else(|| u64::try_from(now.saturating_sub(step.started_at)).ok());
                step.summary.ok = Some(!failed);
                step.summary.duration_ms = took;
                let exit = inner.get("exitCode").and_then(Value::as_i64).and_then(|code| i32::try_from(code).ok());
                step.summary.row_hint = if failed { None } else { row_hint::settled(step.summary.row_hint.as_ref(), step.tally.as_ref(), output, exit) };
                step.ended_badly = !failed && row_hint::ended_badly(step.tally.as_ref(), output, exit);
                if step.ended_badly {
                    step.summary.label = action_label::ended_badly(step.summary.integration.as_deref(), Some(&step.summary.tool_id));
                }
                step.unsent = action_label::unsent(Some(&step.summary.tool_id), output).filter(|_| !failed).map(str::to_owned);
                if let Some(unsent) = &step.unsent {
                    step.summary.label.clone_from(unsent);
                }
                let (tool_id, keeps, label) = (step.summary.tool_id.clone(), step.keeps_secret, step.summary.label.clone());
                step.summary.images.extend(images);
                if let Some(call) = run.calls.iter_mut().find(|call| call.id == id) {
                    call.label = label;
                    call.ok = Some(!failed);
                    call.duration_ms = took;
                    // Without a secret it was given, before it is cut.
                    let kept = output.map(|text| {
                        let mut text = text.to_owned();
                        pill_proto::sealed_args::seal_return(&tool_id, keeps, failed || exited_badly(inner), &mut text);
                        clip_text(text, CODE_MODE_OUTPUT_BYTES)
                    });
                    if failed {
                        call.error = kept.or_else(|| Some("failed".to_owned()));
                    } else {
                        call.output = kept;
                    }
                }
            }
            _ => return,
        }
        action.narrated_by_steps();
        action_moved(action, &mut self.progress_at, now);
    }

    /// A call that returned said once more, as its subagent ended (`state`),
    /// with the steps of its trace since its last piece. It is kept: its
    /// subagent may be given more to do, in this turn or a later one.
    fn say_returned(&mut self, key: &str, state: ActionState, now: Millis) {
        let Some(action) = self.st.returned.get_mut(key) else {
            return;
        };
        let detail = action.trace.take(&action.tool, now);
        let entry = action.entry(state, settled(action.subagent.clone(), state));
        let block = action.block;
        self.push(now, block, false, Some(entry), detail, None);
    }

    /// When the soonest streamed words held back (at most one a second)
    /// may be carried, if any are waiting with nothing else to say them.
    pub fn next_trace_flush(&self) -> Option<Millis> {
        self.st
            .actions
            .values()
            .chain(self.st.returned.values())
            .filter(|action| !action.unsaid && action.trace.due())
            .map(|action| action.trace.said_at.map_or(0, |said| said.saturating_add(TRACE_STREAM_MS)))
            .min()
    }

    /// Carry the streamed words held back whose second has passed: said with
    /// the next cut, as any progress is.
    pub fn flush_due_traces(&mut self, now: Millis) {
        let mut any = false;
        for action in self.st.actions.values_mut().chain(self.st.returned.values_mut()) {
            if !action.unsaid && action.trace.due() && action.trace.stream_due(now) {
                action.unsaid = true;
                any = true;
            }
        }
        if any {
            self.progress_at = self.progress_at.max(now);
        }
    }

    /// The call whose subagent `parent` names, and the way down to its run.
    /// A call's own id names the one at the top; any other names a run under
    /// a call open or returned, or one past what is kept there. A call still
    /// open is looked in first.
    fn owner_of(&self, parent: &str) -> Option<Owner> {
        let calls = [(true, &self.st.actions), (false, &self.st.returned)];
        for (open, calls) in calls {
            if calls.contains_key(parent) {
                return Some(Owner { top: parent.to_owned(), open, path: Vec::new(), cut: false });
            }
        }
        for (open, calls) in calls {
            for (top, action) in calls {
                let Some(run) = action.subagent.as_ref() else {
                    continue;
                };
                if let Some(path) = path_to(run, parent) {
                    return Some(Owner { top: top.clone(), open, path, cut: false });
                }
                if let Some(path) = action.folded.get(parent).and_then(|into| path_to(run, into)) {
                    return Some(Owner { top: top.clone(), open, path, cut: true });
                }
            }
        }
        None
    }

    /// The thread this one's agent asked for may not start, and the call
    /// that asked is being told so. The words are kept with that call, to
    /// be shown as what it returned.
    pub fn not_started(&mut self, text: &str) {
        let asking = self.st.actions.values_mut().find(|action| action.starts_thread && action.helpers.is_empty() && action.told.is_none());
        if let Some(action) = asking {
            action.told = Some(text.to_owned());
        }
    }

    // --- what the harness asks ---------------------------------------------

    fn asked(&mut self, request: String, questions: Vec<AskQuestion>, origins: &[QuestionOrigin], now: Millis, who: &dyn Senders) {
        if request.is_empty() || self.st.asks.contains_key(&request) {
            return;
        }
        // Not a person's to answer: the node answers, and nothing is asked.
        if let Some(answers) = who.answers_itself(&questions, origins) {
            self.own_answers.push((request, answers));
            return;
        }
        self.open_unsaid(now, who);
        self.close_text(now);
        self.attempt_stands();
        let kind = if who.asks_leave(&questions, origins) { AskKind::Approve } else { AskKind::Input };
        let open = OpenAsk { block: self.new_block(), ask: who.new_ask(), kind, questions };
        let detail = AskDetail { kind, state: AskState::Open, questions: open.questions.clone(), answers: Vec::new() };
        self.push_ask(now, open.block, open.ask.clone(), detail);
        self.st.asks.insert(request, open);
    }

    /// `answers` is what the harness was given: empty when the ask closed
    /// with no answer, `None` when the engine does not say.
    fn ask_closed(&mut self, request: &str, answers: Option<Vec<AskAnswer>>, now: Millis) {
        let Some(open) = self.st.asks.remove(request) else {
            return;
        };
        let state = if answers.as_ref().is_some_and(Vec::is_empty) { AskState::Withdrawn } else { AskState::Answered };
        let detail = AskDetail { kind: open.kind, state, questions: open.questions, answers: answers.unwrap_or_default() };
        self.push_ask(now, open.block, open.ask, detail);
    }

    /// The engine's id for the request behind an open ask.
    pub fn request_of(state: &MergeState, ask: &AskId) -> Option<String> {
        Self::open_ask(state, ask).map(|(request, _)| request)
    }

    /// An ask that is open: the engine's request for it, and what was asked.
    pub fn open_ask<'a>(state: &'a MergeState, ask: &AskId) -> Option<(String, &'a OpenAsk)> {
        state.asks.iter().find(|(_, open)| &open.ask == ask).map(|(request, open)| (request.clone(), open))
    }

    /// What the node is to answer by itself, each with the engine's request.
    pub fn take_own_answers(&mut self) -> Vec<(String, Vec<AskAnswer>)> {
        std::mem::take(&mut self.own_answers)
    }

    // --- helpers ---------------------------------------------------------------

    /// A helper this thread started is running, or has ended. It becomes a
    /// `helper` entry in this thread's list, and the call that started it is
    /// remembered so it can be marked returned.
    pub fn helper(&mut self, helper: &ThreadId, state: Progress, now: Millis) {
        let key = helper.to_string();
        let known = self.st.helpers.get(&key).copied();
        if known.is_some() && state == Progress::Running {
            return;
        }
        let block = match known {
            Some(block) => block,
            None => {
                let block = self.new_block();
                self.st.helpers.insert(key.clone(), block);
                block
            }
        };
        if state == Progress::Running {
            // The call that is starting it: the newest open call of the
            // engine's tool for starting a thread.
            if let Some(action) = self.st.actions.values_mut().filter(|a| a.starts_thread).max_by_key(|a| a.block) {
                action.helpers.push(key);
                action.helpers_ended_at = None;
            }
        } else {
            for action in self.st.actions.values_mut() {
                if let Some(at) = action.helpers.iter().position(|h| *h == key) {
                    action.helpers.remove(at);
                    if action.helpers.is_empty() {
                        action.helpers_ended_at = Some(now);
                    }
                }
            }
        }
        let open = state == Progress::Running;
        self.push(now, block, open, Some(EntryBody::Helper { thread: helper.clone(), state }), None, None);
    }

    /// An entry said from outside the run journal: a question put to
    /// another model, or one between threads, and how it stands. `key` is
    /// what it is said again under (`consult:<id>`, `peer_ask:<id>`,
    /// `peer_answer:<id>`): said again, it is said in the same place, so it
    /// is updated where it stands, even after it closed. `open` while it is
    /// still to change. What the agent was saying ends before it the first
    /// time it is said; said again, it cuts nothing. It opens no turn: an
    /// answer that arrives while the thread is idle is no turn of the
    /// agent's.
    pub fn external_entry(&mut self, key: &str, open: bool, entry: EntryBody, now: Millis) {
        let block = match self.st.external_blocks.get(key) {
            // Said again where it stands: text streaming around it is not cut.
            Some(block) => *block,
            None => {
                self.close_text(now);
                let block = self.new_block();
                if self.st.external_blocks.len() >= MAX_EXTERNAL_BLOCKS {
                    let st = &self.st;
                    let oldest = |closed: bool| {
                        st.external_blocks
                            .iter()
                            .filter(|(key, _)| !closed || !st.external_open.contains(*key))
                            .min_by_key(|(_, block)| **block)
                            .map(|(key, _)| key.clone())
                    };
                    if let Some(gone) = oldest(true).or_else(|| oldest(false)) {
                        self.st.external_blocks.remove(&gone);
                        self.st.external_open.remove(&gone);
                    }
                }
                self.st.external_blocks.insert(key.to_owned(), block);
                block
            }
        };
        if open {
            self.st.external_open.insert(key.to_owned());
        } else {
            self.st.external_open.remove(key);
        }
        self.push(now, block, open, Some(entry), None, None);
    }

    /// Mark returned every call whose helpers all ended more than `grace_ms`
    /// ago and which the engine still shows as running. With some agent
    /// harnesses the engine never shows such a call as returned.
    pub fn close_returned(&mut self, now: Millis, grace_ms: i64) {
        let due: Vec<String> = self
            .st
            .actions
            .iter()
            .filter(|(_, a)| a.helpers_ended_at.is_some_and(|at| now - at >= grace_ms))
            .map(|(id, _)| id.clone())
            .collect();
        for id in due {
            if let Some(action) = self.st.actions.remove(&id) {
                self.close_action(action, ActionState::Done, now);
            }
        }
    }

    /// Hand over what has been produced since the last call. `None` when
    /// there is nothing to keep.
    pub fn take(&mut self) -> Option<Batch> {
        if self.out.is_empty() && self.new_seen.is_empty() && self.new_arrived.is_empty() && self.answered.is_empty() && self.new_showed.is_empty() && !self.context_changed && !self.state_changed {
            return None;
        }
        self.state_changed = false;
        // The hub seals each piece as it takes it; the node keeps them in its
        // `spool` before that, so each is sealed here first.
        let mut pieces = std::mem::take(&mut self.out);
        for piece in &mut pieces {
            pill_proto::sealed_args::seal_piece(piece);
        }
        // Text that is still waiting is not in the list yet, so the journal
        // must be read again from its first delta after a crash.
        let mut state = self.st.clone();
        if let Some(open) = self.text.as_ref().filter(|open| !open.text.is_empty()) {
            state.journal = state.journal.min(open.from.saturating_sub(1));
        }
        Some(Batch {
            pieces,
            seen: std::mem::take(&mut self.new_seen),
            arrived: std::mem::take(&mut self.new_arrived),
            answered: std::mem::take(&mut self.answered),
            showed: std::mem::take(&mut self.new_showed),
            state: serde_json::to_string(&state).unwrap_or_else(|_| "{}".into()),
            turn_started: std::mem::take(&mut self.turn_started),
            turn_ended: self.turn_ended.take(),
            turn_end: self.turn_end.take(),
            turn_error: self.turn_error.take(),
            turn_began: self.turn_began.take(),
            turn_stop_asked: std::mem::take(&mut self.turn_stop_asked),
            next_asked: std::mem::take(&mut self.next_asked),
            context: std::mem::take(&mut self.context_changed).then_some((self.st.context_used, self.st.context_limit)),
        })
    }
}

/// Whether an event of the run journal is the agent's own output: what it
/// says, thinks, shows, does (what that came to, and a look at it, included)
/// or asks: what an ACP harness takes for proof that its agent read a
/// message. Never an error, nor a turn's start or end: a harness that fails
/// to start has those too, its prompt never read.
fn is_output(event: &Value) -> bool {
    match event.get("type").and_then(Value::as_str).unwrap_or_default() {
        "textDelta" | "reasoningDelta" => event.get("text").and_then(Value::as_str).is_some_and(|text| !text.is_empty()),
        "generatedImage" | "visual" | "toolCall" | "toolResult" | "toolReviewed" | "inputRequested" => true,
        _ => false,
    }
}

/// One question of an ask, from the engine's event.
fn question(value: &Value) -> AskQuestion {
    let text = |name: &str| value.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
    let flag = |name: &str| value.get(name).and_then(Value::as_bool).unwrap_or(false);
    AskQuestion {
        id: text("id"),
        header: text("header"),
        text: text("question"),
        options: value
            .get("options")
            .and_then(Value::as_array)
            .map(|options| options.iter().filter_map(|option| option.as_str().map(str::to_owned)).collect())
            .unwrap_or_default(),
        many: flag("multiSelect"),
        multiline: flag("multiline"),
        prefill: value.get("prefill").and_then(Value::as_str).map(str::to_owned),
    }
}

/// The answer to one question, from the engine's event.
fn answer(value: &Value) -> AskAnswer {
    AskAnswer {
        question: value.get("questionId").and_then(Value::as_str).unwrap_or_default().to_owned(),
        labels: value
            .get("labels")
            .and_then(Value::as_array)
            .map(|labels| labels.iter().filter_map(|label| label.as_str().map(str::to_owned)).collect())
            .unwrap_or_default(),
    }
}

fn body(thinking: bool, text: String) -> EntryBody {
    if thinking { EntryBody::Thinking { text } } else { EntryBody::Text { text } }
}

/// Whether a call runs a Code Mode script: a harness's own tool by one of
/// the names Code Mode goes by, an `exec` only with a script
/// ([`pill_proto::transcript::is_code_mode_call`]). A command (`kind:
/// exec`) never does.
fn runs_code(call: &Value) -> bool {
    call.get("kind").and_then(Value::as_str) == Some("unknown")
        && call.get("name").and_then(Value::as_str).is_some_and(|name| pill_proto::transcript::is_code_mode_call(name, call.get("input")))
}

/// A call's progress moved on: said again, in place, with the next cut.
fn action_moved(action: &mut OpenAction, progress_at: &mut Millis, now: Millis) {
    action.unsaid = true;
    *progress_at = now;
}

/// What a call that starts a subagent of the harness's own asks of it, or
/// `None` for any other call. Every harness's spawn is named `Agent`, with
/// the task after it (`Agent: Scan the repo`); one named `Agent` alone
/// (Codex) is titled from what it was asked. Only the call's name is read to
/// tell: a call with a large input (a file written) is never parsed for it.
fn subagent_of(call: &Value) -> Option<SubagentRun> {
    let name = match call.get("kind").and_then(Value::as_str)? {
        "unknown" => call.get("name"),
        "mcp" => call.get("tool"),
        _ => return None,
    }
    .and_then(Value::as_str)?;
    let named = if name == "Agent" { "" } else { name.strip_prefix("Agent: ")? };
    let input = call.get("input");
    let said = |key: &str| input.and_then(|input| input.get(key)).and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty());
    let task = Some(named.trim())
        .filter(|task| !task.is_empty())
        .or_else(|| ["description", "task", "prompt", "message"].iter().find_map(|key| said(key)))
        .unwrap_or_default();
    let mut task = task.lines().find(|line| !line.trim().is_empty()).unwrap_or_default().trim().to_owned();
    // It may be the first line of a prompt, which is kept as it was given.
    pill_proto::sealed_args::seal_line(&mut task, None);
    let task = if task.chars().count() > SUBAGENT_TASK { format!("{}\u{2026}", task.chars().take(SUBAGENT_TASK - 1).collect::<String>().trim_end()) } else { task };
    let model = zeron_proto::SUBAGENT_MODEL_KEYS.iter().find_map(|key| said(key)).map(str::to_owned);
    Some(SubagentRun { task, model, ..SubagentRun::default() })
}

/// The longest subagent task kept, in characters, as a call's label is.
const SUBAGENT_TASK: usize = 160;

/// Whose a subagent's event is: the call at the top (open, or returned),
/// and the ids of the calls that started each run down to the one it is of.
/// `cut`: it is of one past what is kept, and counts toward the last.
struct Owner {
    top: String,
    open: bool,
    path: Vec<String>,
    cut: bool,
}

/// The way down from `run` to the run under it with this id: the id of each
/// run on the way (an empty one for a run with none), the last its own.
/// Empty for `run` itself.
fn path_to(run: &SubagentRun, id: &str) -> Option<Vec<String>> {
    if run.id.as_deref() == Some(id) {
        return Some(Vec::new());
    }
    run.children.iter().find_map(|child| {
        let mut path = path_to(child, id)?;
        path.insert(0, child.id.clone().unwrap_or_default());
        Some(path)
    })
}

/// The id of the run the tree keeps under `run` on the way down `path`:
/// the deepest one kept that has an id, or `None` for `run` itself. What
/// is past the depth or count kept, or has no id, is the deepest kept above.
fn kept_id(run: &SubagentRun, path: &[String]) -> Option<String> {
    let (mut at, mut id) = (run, None);
    for key in path {
        let Some(child) = at.children.iter().find(|child| child.id.as_deref().unwrap_or_default() == key.as_str()) else {
            break;
        };
        if child.id.is_some() {
            id = child.id.clone();
        }
        at = child;
    }
    id
}

/// Whether the tree keeps a run for each step down `path`: the one an event
/// down it is of is kept as itself, not folded into one above it.
fn kept_as_itself(run: &SubagentRun, path: &[String]) -> bool {
    let mut at = run;
    for key in path {
        let Some(child) = at.children.iter().find(|child| child.id.as_deref().unwrap_or_default() == key.as_str()) else {
            return false;
        };
        at = child;
    }
    true
}

/// Where a run stands on the way down to the one an event is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum At {
    /// Above it.
    Over,
    /// It is the one.
    Exact,
    /// The deepest kept on the way: there was no room for the rest.
    Folded,
}

/// Each run from `run` down `path` (the ids of the calls that started each
/// one below it), the one at the top first. A run not yet kept is added,
/// running, while there is room under the top one; past it the way stops
/// at the deepest one kept.
fn along(run: &mut SubagentRun, path: &[String], each: &mut dyn FnMut(&mut SubagentRun, At)) {
    let mut room = MAX_SUBAGENT_NODES.saturating_sub(under(run));
    walk(run, path, &mut room, each);
}

fn walk(run: &mut SubagentRun, path: &[String], room: &mut usize, each: &mut dyn FnMut(&mut SubagentRun, At)) {
    let Some((key, rest)) = path.split_first() else {
        each(run, At::Exact);
        return;
    };
    let found = run.children.iter().position(|child| child.id.as_deref().unwrap_or_default() == key.as_str());
    let next = found.or_else(|| {
        (*room > 0).then(|| {
            *room -= 1;
            let id = Some(key.clone()).filter(|key| !key.is_empty());
            run.children.push(SubagentRun { id, state: Some(ActionState::Running), ..SubagentRun::default() });
            run.children.len() - 1
        })
    });
    match next {
        Some(at) => {
            each(run, At::Over);
            walk(&mut run.children[at], rest, room, each);
        }
        None => each(run, At::Folded),
    }
}

/// What waits for the turn after one that ends before it began
/// ([`Merge::sets_aside`]).
struct SetAside {
    /// Of the list's messages that wait for a turn.
    listed: Vec<String>,
    /// Of those asked for whose turn has not begun.
    asked: Vec<String>,
    /// The names of their turns, each with its message, the next to begin's
    /// last ([`MergeState::waiting_turn`]).
    names: Vec<(String, TurnId)>,
}

/// What waits for turns after the one about to begin
/// ([`Merge::leaves_waiting`]).
struct Behind {
    /// Of those asked for whose turn has not begun.
    asked: Vec<String>,
    /// As [`SetAside::names`].
    names: Vec<(String, TurnId)>,
}

/// Whether a member sent the message `id`, as the hub said it.
fn from_a_member(id: &str, who: &dyn Senders) -> bool {
    who.hub_message(id).is_some_and(|known| matches!(known.from, MessageFrom::Member { .. }))
}

/// How many subagents are kept under `run`, at every depth.
fn under(run: &SubagentRun) -> usize {
    run.children.iter().map(|child| 1 + under(child)).sum()
}

/// `run` as said with its call's end: each subagent under it still said
/// running (or never said) ended as the call did.
fn settled(run: Option<SubagentRun>, state: ActionState) -> Option<SubagentRun> {
    fn settle(run: &mut SubagentRun, state: ActionState) {
        // What it did last reads as done, as its call does.
        if let Some(last) = run.last.as_mut() {
            *last = action_label::settle(last);
        }
        for child in &mut run.children {
            if child.state.is_none_or(|was| was == ActionState::Running) {
                child.state = Some(state);
            }
            settle(child, state);
        }
    }
    let mut run = run?;
    settle(&mut run, state);
    Some(run)
}

/// The raw name of a call that runs a command: the engine's name for that
/// kind of tool.
pub const COMMAND: &str = "exec";

/// The most of a command kept beside its call ([`OpenAction::command`]), in
/// characters.
pub const KEPT_COMMAND_CHARS: usize = 200;

/// What of a command is kept beside its call, for `crate::stop` to name the
/// processes a stopped turn left: its first line that is not blank, held to
/// [`KEPT_COMMAND_CHARS`]. A long script or heredoc is never written with
/// every batch.
fn kept_command(command: &str) -> Option<String> {
    let line = command.lines().map(str::trim).find(|line| !line.is_empty())?;
    Some(line.chars().take(KEPT_COMMAND_CHARS).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::IdGen;
    use pill_proto::transcript::{ConsultState, PeerArrival, PeerAskState, PeerDirection};
    use serde_json::json;

    struct Who {
        hub: Vec<(String, String)>,
        other: ThreadId,
        /// The thread the merge is for.
        me: ThreadId,
        stop: std::sync::atomic::AtomicBool,
        /// A stop was over before the next session to start.
        stop_over: std::sync::atomic::AtomicBool,
        /// Asked for since the stop: of it only while no end has taken that.
        since: std::sync::Mutex<Vec<String>>,
        /// What the thread's process runs on, as the node bound it.
        grant: std::sync::Mutex<Option<pill_proto::wire::TurnGrant>>,
        /// The hub reads a message of the system's as one.
        speaks_system: std::sync::atomic::AtomicBool,
        /// What the node's row runs the thread on.
        runs_on: std::sync::Mutex<Option<RunsOn>>,
        /// The record's turn each message starts, by its id, for one that says.
        turns: std::sync::Mutex<std::collections::HashMap<String, TurnId>>,
    }

    impl Senders for Who {
        // A tool server the hub said serves an integration (Better Stack's).
        fn integration_of_server(&self, server: &str) -> Option<String> {
            (server == "better-stack").then(|| "better-stack".to_owned())
        }
        fn hub_message(&self, id: &str) -> Option<HubMessage> {
            let (_, text) = self.hub.iter().find(|(known, _)| known == id)?;
            // `sm…`: a member's steer; `sh…`: the hub's own (from the thread itself).
            let from = if id.starts_with("sm") {
                MessageFrom::Member { member: IdGen::new().id(9) }
            } else if id.starts_with("sh") {
                MessageFrom::Thread { thread: self.me.clone() }
            } else {
                MessageFrom::Thread { thread: self.other.clone() }
            };
            // `c...` (or a steer `sc...`) came in on a channel, `a...` (or `sa...`) was typed in the app.
            let via = (id.starts_with('c') || id.starts_with("sc")).then(|| "iMessage".to_owned());
            let in_app = id.starts_with('a') || id.starts_with("sa");
            // `cg...` (or a steer `scg...`) came from one of a group's people.
            let grouped = id.starts_with("cg") || id.starts_with("scg");
            let via_from = grouped.then(|| pill_proto::ChannelAddress { kind: "phone".into(), address: "+15550199".into() });
            let sender_name = grouped.then(|| "Maya".to_owned());
            // `hush…`: a hub-initiated compaction's `/compact`, never shown.
            let silent = id.starts_with("hush");
            // `…+`: `thread.send_attached` wrote it; `…-`: the hub said it did
            // not; else the hub said nothing (an older hub).
            let attached = if id.ends_with('+') { Some(true) } else if id.ends_with('-') { Some(false) } else { None };
            Some(HubMessage { from, text: text.clone(), steer: id.starts_with('s'), mentions: Vec::new(), files: Vec::new(), via, in_app, via_from, sender_name, silent, attached, turn_id: self.turns.lock().unwrap().get(id).cloned() })
        }
        fn between_threads(&self, text: &str) -> Option<(String, String)> {
            let rest = text.strip_prefix("[from ")?;
            let (sender, body) = rest.split_once("] ")?;
            Some((sender.to_owned(), body.to_owned()))
        }
        fn thread_of(&self, engine_id: &str) -> Option<ThreadId> {
            (engine_id == "other").then(|| self.other.clone())
        }
        fn hub_speaks_system_message(&self) -> bool {
            self.speaks_system.load(std::sync::atomic::Ordering::Acquire)
        }
        fn starts_a_thread(&self, call: &Value) -> bool {
            call.get("tool").and_then(Value::as_str) == Some("start")
        }
        fn new_ask(&self) -> AskId {
            IdGen::new().id(7)
        }
        fn asks_leave(&self, questions: &[AskQuestion], _: &[QuestionOrigin]) -> bool {
            questions.iter().all(|question| question.header == "leave")
        }
        fn tool_label(&self, call: &Value) -> Option<String> {
            (call.get("tool").and_then(Value::as_str) == Some("start")).then(|| "Started another thread".to_owned())
        }
        fn cut_why(&self) -> Option<String> {
            None
        }
        fn stop_asked(&self) -> bool {
            self.stop.swap(false, std::sync::atomic::Ordering::AcqRel)
        }
        fn session_started(&self, _seq: u64) -> bool {
            let later = self.stop_over.swap(false, std::sync::atomic::Ordering::AcqRel);
            if later {
                self.stop.store(false, std::sync::atomic::Ordering::Release);
            }
            later
        }
        fn asked_since_stop(&self, _seq: u64, _interrupted: bool) -> Vec<String> {
            if self.stop.load(std::sync::atomic::Ordering::Acquire) { self.since.lock().unwrap().clone() } else { Vec::new() }
        }
        fn waits_behind_stop(&self, message: &str) -> bool {
            self.stop.load(std::sync::atomic::Ordering::Acquire) && self.since.lock().unwrap().iter().any(|since| since == message)
        }
        fn run_grant(&self) -> Option<pill_proto::wire::TurnGrant> {
            self.grant.lock().unwrap().clone()
        }
        fn runs_on(&self) -> Option<RunsOn> {
            self.runs_on.lock().unwrap().clone()
        }
        fn answers_itself(&self, questions: &[AskQuestion], _: &[QuestionOrigin]) -> Option<Vec<AskAnswer>> {
            let [only] = questions else { return None };
            (only.header == "own tool").then(|| vec![AskAnswer { question: only.id.clone(), labels: vec![only.options[0].clone()] }])
        }
    }

    fn setup() -> (Merge, Who, ThreadId) {
        let mut ids = IdGen::new();
        let thread: ThreadId = ids.id(1);
        let who = Who { hub: vec![("m1".into(), "hello".into())], other: ids.id(2), me: thread.clone(), stop: false.into(), stop_over: false.into(), since: Default::default(), grant: Default::default(), speaks_system: true.into(), runs_on: Default::default(), turns: Default::default() };
        (Merge::new(thread.clone(), None, MergeState::default(), HashSet::new()), who, thread)
    }

    fn marks_grant(batch: &Batch) -> Vec<(String, Option<pill_proto::wire::TurnGrant>)> {
        batch
            .pieces
            .iter()
            .filter_map(|piece| match &piece.turn {
                Some(TurnMark::Started { grant, .. }) => Some(("started".to_owned(), grant.clone())),
                Some(TurnMark::Ended { grant, .. }) => Some(("ended".to_owned(), grant.clone())),
                None => None,
            })
            .collect()
    }

    /// What each mark of `batch` is, and the record's turn it names.
    fn marks_turn(batch: Option<Batch>) -> Vec<(&'static str, Option<TurnId>)> {
        batch
            .into_iter()
            .flat_map(|batch| batch.pieces)
            .filter_map(|piece| match piece.turn? {
                TurnMark::Started { turn_id, .. } => Some(("started", turn_id)),
                TurnMark::Ended { turn_id, .. } => Some(("ended", turn_id)),
            })
            .collect()
    }

    /// Record turns, the oldest first.
    fn record_turns<const N: usize>() -> [TurnId; N] {
        let mut ids = IdGen::new();
        std::array::from_fn(|n| ids.id(1_000 + n as i64))
    }

    /// `merge` as a node started again holds it.
    fn reloaded(merge: &Merge, thread: &ThreadId) -> Merge {
        let kept: MergeState = serde_json::from_str(&serde_json::to_string(merge.state()).unwrap()).unwrap();
        Merge::new(thread.clone(), None, kept, HashSet::from(["m1".to_owned(), "m2".to_owned(), "sm1".to_owned()]))
    }

    fn done() -> Value {
        json!({ "type": "done", "status": "completed" })
    }

    /// The record's turn the next turn to begin is, and the message it is of.
    fn names_waiting(merge: &Merge) -> (Option<&TurnId>, Option<&str>) {
        (merge.state().waiting_turn.as_ref(), merge.state().waiting_message.as_deref())
    }

    /// A harness wakes itself: the turn it begins names none, at either mark.
    fn wakes_unnamed(merge: &mut Merge, who: &Who, what: &str) {
        merge.take();
        let at = merge.state().journal;
        merge.journal(at + 1, &json!({ "type": "textDelta", "text": "awake" }), 90, who);
        merge.journal(at + 2, &done(), 91, who);
        assert_eq!(marks_turn(merge.take()), [("started", None), ("ended", None)], "{what}: begun by itself");
    }

    /// A turn of the record's older than `turn`.
    fn older_than(turn: &TurnId) -> TurnId {
        let older: TurnId = IdGen::new().id(1);
        assert!(older < *turn);
        older
    }

    /// A message is said to have shown output once, by what the agent of its
    /// turn says, thinks, shows, does or asks: never by a start that fails,
    /// by what was said before its agent took it, or by another's turn.
    #[test]
    fn a_message_shows_output_once_its_turns_agent_does_something() {
        let showed = |merge: &mut Merge| merge.take().map(|batch| batch.showed).unwrap_or_default();
        for output in [
            json!({ "type": "textDelta", "text": "on it" }),
            json!({ "type": "reasoningDelta", "text": "hm" }),
            json!({ "type": "generatedImage", "id": "i1", "path": "/p.png", "name": "p.png", "mimeType": "image/png" }),
            json!({ "type": "visual", "id": "v1", "path": "/v.luau", "title": "a chart" }),
            json!({ "type": "toolCall", "id": "c1", "call": { "type": "exec", "command": "ls" } }),
            json!({ "type": "toolResult", "id": "c1", "isError": false }),
            json!({ "type": "toolReviewed", "id": "c1", "review": { "status": "approved" } }),
            json!({ "type": "inputRequested", "requestId": "r1", "questions": [] }),
        ] {
            let (mut merge, mut who, _) = setup();
            who.hub.push(("m2".into(), "next".into()));
            merge.transcript(&user("m1", "hello", None), 1, &who);
            merge.journal(1, &json!({ "type": "sessionStarted", "harness": "mock" }), 2, &who);
            merge.journal(2, &json!({ "type": "textDelta", "text": "" }), 3, &who);
            assert!(showed(&mut merge).is_empty(), "{output}");
            merge.journal(3, &output, 4, &who);
            assert_eq!(showed(&mut merge), ["m1"], "{output}");
            merge.journal(4, &output, 5, &who);
            assert!(showed(&mut merge).is_empty(), "{output}: once");
            // For the turn after: shown by that one's output, not this one's.
            merge.transcript(&user("m2", "next", Some("m1")), 6, &who);
            merge.journal(5, &output, 7, &who);
            merge.journal(6, &done(), 8, &who);
            // As the engine has it: a process that is up begins its next turn
            // by taking the message.
            merge.journal(7, &json!({ "type": "steered", "messageId": "m2" }), 9, &who);
            assert!(showed(&mut merge).is_empty(), "{output}: taken, nothing said");
            merge.journal(8, &output, 10, &who);
            assert_eq!(showed(&mut merge), ["m2"], "{output}");
        }

        // A harness that never started.
        let (mut merge, who, _) = setup();
        merge.transcript(&user("m1", "hello", None), 1, &who);
        merge.journal(1, &json!({ "type": "error", "message": "could not start" }), 2, &who);
        merge.journal(2, &json!({ "type": "done", "status": "errored", "error": "could not start" }), 3, &who);
        let batch = merge.take().unwrap();
        assert_eq!((batch.answered, batch.showed), (vec!["m1".to_owned()], Vec::new()));

        // A turn begun by itself spoke before the message came into it, and
        // speaks on: the message is in the harness's mailbox, and only its
        // agent's word says it was read. A restart between forgets none of it.
        let says = |text: &str| json!({ "type": "textDelta", "text": text });
        let takes = json!({ "type": "steered", "messageId": "m1" });
        for (ends_first, restarts) in [(false, false), (false, true), (true, false)] {
            let what = format!("its turn ends first: {ends_first}, the node restarts: {restarts}");
            let (mut merge, who, thread) = setup();
            merge.journal(1, &says("awake"), 1, &who);
            merge.transcript(&user("m1", "hello", None), 2, &who);
            merge.journal(2, &says(" and busy"), 3, &who);
            let batch = merge.take().unwrap();
            assert!(batch.showed.is_empty(), "{what}: not read yet");
            if restarts {
                merge = Merge::new(thread, None, serde_json::from_str(&batch.state).unwrap(), HashSet::from(["m1".to_owned()]));
                merge.journal(3, &says(" still"), 4, &who);
                assert!(showed(&mut merge).is_empty(), "{what}: not read yet");
            }
            if ends_first {
                merge.journal(3, &done(), 4, &who);
                let batch = merge.take().unwrap();
                assert_eq!((batch.answered, batch.showed), (vec!["m1".to_owned()], Vec::new()), "{what}");
            }
            merge.journal(4, &takes, 5, &who);
            assert!(showed(&mut merge).is_empty(), "{what}: taken, nothing said");
            merge.journal(5, &says("on it"), 6, &who);
            assert_eq!(showed(&mut merge), ["m1"], "{what}");
            merge.journal(6, &says(" now"), 7, &who);
            assert!(showed(&mut merge).is_empty(), "{what}: once");
        }

        // Taken before the list shows it: read, by the turn's next output.
        let (mut merge, who, _) = setup();
        merge.journal(1, &says("awake"), 1, &who);
        merge.journal(2, &takes, 2, &who);
        merge.transcript(&user("m1", "hello", None), 3, &who);
        merge.journal(3, &says("on it"), 4, &who);
        assert_eq!(showed(&mut merge), ["m1"]);
    }

    /// A turn the hub started names the record's turn at its start and its
    /// end, a restart of the node between included, whichever way it ends;
    /// one the node begins by itself after it (a steer's, a harness that
    /// wakes itself) names none, never the last one's.
    #[test]
    fn a_turns_marks_name_the_turn_its_message_starts_and_one_begun_by_itself_none() {
        let [first, second] = record_turns();
        for ends in ["done", "cut", "lost"] {
            let (mut merge, mut who, thread) = setup();
            who.hub.push(("s1".into(), "a steer".into()));
            who.turns.lock().unwrap().insert("m1".into(), first.clone());
            // A steer's row names none; were it to, it would start none.
            who.turns.lock().unwrap().insert("s1".into(), second.clone());
            merge.transcript(&user("m1", "hello", None), 1, &who);
            merge.journal(1, &json!({ "type": "sessionStarted", "harness": "mock" }), 2, &who);
            assert_eq!(marks_turn(merge.take()), [("started", Some(first.clone()))], "{ends}");
            let mut merge = reloaded(&merge, &thread);
            match ends {
                "done" => merge.journal(2, &done(), 3, &who),
                "cut" => merge.end_cut_turn(3),
                _ => merge.end_lost_turn(3, None),
            }
            assert_eq!(marks_turn(merge.take()), [("ended", Some(first.clone()))], "{ends}: kept across a restart");
            assert_eq!((&merge.state().turn_id, &merge.state().waiting_turn), (&None, &None));
            // A steer begins the next; then the harness wakes itself.
            merge.transcript(&user("s1", "a steer", Some("m1")), 4, &who);
            merge.journal(3, &json!({ "type": "textDelta", "text": "on it" }), 5, &who);
            merge.journal(4, &done(), 6, &who);
            merge.journal(5, &json!({ "type": "textDelta", "text": "awake" }), 7, &who);
            merge.journal(6, &done(), 8, &who);
            assert_eq!(marks_turn(merge.take()), [("started", None), ("ended", None), ("started", None), ("ended", None)], "{ends}");
        }
        assert!(!serde_json::to_string(&MergeState::default()).unwrap().contains("turn_id"), "left out when unset");
    }

    /// A message that starts a turn and comes while another's runs is for the
    /// turn after: each names its own. One shown only once its turn began, as
    /// a harness that speaks first has it, is that turn's: named by the turn
    /// it was given for at its start as at its end, a newer one it was asked
    /// for in since at its end; joining one the node began by itself, neither.
    #[test]
    fn a_message_behind_a_running_turn_names_the_next_and_a_late_one_both_its_turns_marks() {
        let [first, second] = record_turns();
        let (mut merge, mut who, _) = setup();
        who.hub.push(("m2".into(), "next".into()));
        who.turns.lock().unwrap().extend([("m1".to_owned(), first.clone()), ("m2".to_owned(), second.clone())]);
        merge.transcript(&user("m1", "hello", None), 1, &who);
        merge.journal(1, &json!({ "type": "textDelta", "text": "one" }), 2, &who);
        merge.transcript(&user("m2", "next", Some("m1")), 3, &who);
        merge.journal(2, &done(), 4, &who);
        merge.journal(3, &json!({ "type": "textDelta", "text": "two" }), 5, &who);
        merge.journal(4, &done(), 6, &who);
        let named = |name, turn: &TurnId| (name, Some(turn.clone()));
        assert_eq!(marks_turn(merge.take()), [named("started", &first), named("ended", &first), named("started", &second), named("ended", &second)]);

        for (given, shown, marks) in [
            (Some(&first), &first, [named("started", &first), named("ended", &first)]),
            (Some(&first), &second, [named("started", &first), named("ended", &second)]),
            (Some(&second), &first, [named("started", &second), named("ended", &second)]),
            (None, &first, [("started", None), ("ended", None)]),
        ] {
            let (mut merge, who, _) = setup();
            who.turns.lock().unwrap().insert("m1".into(), shown.clone());
            if let Some(given) = given {
                merge.note_waiting_turn("m1", Some(given.clone()), &who);
            }
            merge.journal(1, &json!({ "type": "textDelta", "text": "one" }), 1, &who);
            merge.transcript(&user("m1", "hello", None), 2, &who);
            merge.journal(2, &done(), 3, &who);
            assert_eq!(marks_turn(merge.take()), marks);
            assert_eq!(names_waiting(&merge), (None, None), "nothing left for the next");
        }
    }

    /// A turn asked for again names the turn it is asked for in now, never
    /// the one that answered or ended its message before: ended at once
    /// (answered already), run again, refused, or stopped before it began.
    #[test]
    fn a_turn_asked_for_again_names_the_turn_it_is_asked_for_in_now() {
        let [first, second, third] = record_turns();
        let (mut merge, who, thread) = setup();
        who.turns.lock().unwrap().insert("m1".into(), first.clone());
        let both = |turn: &TurnId| [("started", Some(turn.clone())), ("ended", Some(turn.clone()))];
        // Refused before it began, its message never shown: named by it.
        assert!(merge.never_began("m1", "refused", TurnEnd::Failed, 1, &who, None));
        assert_eq!(marks_turn(merge.take()), both(&first));
        assert!(merge.answered_already("m1", 2, Some(second.clone())));
        assert_eq!(marks_turn(merge.take()), both(&second));
        // Run again, its message not shown a second time, the node started
        // again before it begins.
        merge.note_waiting_turn("m1", Some(third.clone()), &who);
        assert!(merge.take().is_some(), "kept, with nothing to say");
        let mut merge = reloaded(&merge, &thread);
        merge.journal(1, &json!({ "type": "textDelta", "text": "again" }), 3, &who);
        merge.journal(2, &done(), 4, &who);
        assert_eq!(marks_turn(merge.take()), both(&third));
        // Refused again: the ask's own.
        assert!(merge.never_began("m1", "refused again", TurnEnd::Failed, 5, &who, Some(second.clone())));
        assert_eq!(marks_turn(merge.take()), both(&second));

        let (mut merge, who, _) = setup();
        who.turns.lock().unwrap().insert("m1".into(), first.clone());
        merge.transcript(&user("m1", "hello", None), 1, &who);
        assert!(merge.never_began("m1", "the node stopped first", TurnEnd::Cut, 2, &who, Some(first.clone())));
        assert_eq!(marks_turn(merge.take()), both(&first));
    }

    /// A turn the record knows under another name than the one it began
    /// under still ends for it, or the hub would wait for good: its message
    /// asked for in another turn while it runs, or a turn asked for that
    /// nothing is to run for. Never for an older ask than its own, and one
    /// the node began by itself goes on naming none.
    #[test]
    fn a_running_turn_ends_for_the_newest_turn_that_waits_on_it() {
        let [older, first, second] = record_turns();
        let opened = |turn: Option<&TurnId>| {
            let (mut merge, who, _) = setup();
            if let Some(turn) = turn {
                who.turns.lock().unwrap().insert("m1".into(), turn.clone());
            }
            merge.transcript(&user("m1", "hello", None), 1, &who);
            merge.journal(1, &json!({ "type": "textDelta", "text": "one" }), 2, &who);
            merge.take();
            (merge, who)
        };
        let end = |(mut merge, who): (Merge, Who)| {
            merge.journal(2, &done(), 9, &who);
            marks_turn(merge.take())
        };
        let ends = |turn: Option<&TurnId>| [("ended", turn.cloned())];

        let (mut merge, who) = opened(Some(&first));
        assert!(!merge.turn_now("m1", None, older.clone()));
        merge.turn_gone("m1", &first);
        assert_eq!(merge.state().turn_id, Some(first.clone()), "asked for in an older one, or let go once begun: as it was");
        assert!(!merge.turn_now("m1", Some(&first), second.clone()));
        assert_eq!(end((merge, who)), ends(Some(&second)));
        let (mut merge, who) = opened(None);
        assert!(!merge.turn_now("m1", None, second.clone()));
        assert_eq!(end((merge, who)), ends(None), "one that names none ends any");

        for (asked, ended) in [(&second, &second), (&older, &first)] {
            let (mut merge, who) = opened(Some(&first));
            assert!(!merge.answered_already("m1", 3, Some(asked.clone())));
            assert_eq!(end((merge, who)), ends(Some(ended)));
            let (mut merge, who) = opened(Some(&first));
            assert!(!merge.never_began("m2", "refused", TurnEnd::Failed, 3, &who, Some(asked.clone())));
            assert_eq!(end((merge, who)), ends(Some(ended)));
        }
        // Stopped before it began, it still waits: its own end is to come.
        let (mut merge, who) = opened(Some(&first));
        assert!(!merge.never_began("m2", "the node stopped first", TurnEnd::Cut, 3, &who, Some(second.clone())));
        assert_eq!(end((merge, who)), ends(Some(&first)));
        let (mut merge, who) = opened(None);
        assert!(!merge.answered_already("m1", 3, Some(second.clone())));
        assert_eq!(end((merge, who)), ends(None));

    }

    /// The hub asks for a message in another turn just as its turn ends: the
    /// end is said of the turn that ran, so the one asked for now is still
    /// to be ended, once. Nothing is while the message waits, is not in the
    /// list yet, or its turn ended as the one asked for.
    #[test]
    fn a_turn_asked_for_as_its_messages_turn_ends_is_ended_too_and_only_once() {
        let [first, second] = record_turns();
        let both = |turn: &TurnId| [("started", Some(turn.clone())), ("ended", Some(turn.clone()))];
        for cut in [false, true] {
            let (mut merge, who, _) = setup();
            who.turns.lock().unwrap().insert("m1".into(), first.clone());
            assert!(!merge.turn_now("m1", None, first.clone()), "not in the list yet: it names it as it comes");
            merge.transcript(&user("m1", "hello", None), 1, &who);
            merge.journal(1, &json!({ "type": "textDelta", "text": "one" }), 2, &who);
            merge.journal(2, &done(), 3, &who);
            assert_eq!(marks_turn(merge.take()), both(&first));
            assert!(!merge.turn_now("m1", Some(&older_than(&first)), first.clone()), "ended as that one already");
            assert!(merge.turn_now("m1", Some(&first), second.clone()), "the second has no end yet");
            assert!(if cut { merge.cut_already("m1", "cut", 4, Some(second.clone())) } else { merge.answered_already("m1", 4, Some(second.clone())) });
            let batch = merge.take().unwrap();
            assert_eq!(batch.turn_end, Some(if cut { TurnEnd::Cut } else { TurnEnd::Done }));
            assert_eq!(marks_turn(Some(batch)), both(&second));
            assert!(!merge.turn_now("m1", Some(&first), second.clone()), "said once");
        }
        // Still waiting, it is renamed, and begins as the turn asked for now.
        let (mut merge, who, _) = setup();
        who.turns.lock().unwrap().insert("m1".into(), first.clone());
        merge.transcript(&user("m1", "hello", None), 1, &who);
        assert!(!merge.turn_now("m1", Some(&first), second.clone()));
        merge.journal(1, &json!({ "type": "textDelta", "text": "one" }), 2, &who);
        merge.journal(2, &done(), 3, &who);
        assert_eq!(marks_turn(merge.take()), both(&second));
    }

    /// The same with the node started again between that end and the asking,
    /// and again once the turn asked for now has ended too: it still knows the
    /// last turn over by its name, whether or not the name of the one asked
    /// for now is said just before.
    #[test]
    fn a_node_started_again_ends_a_turn_asked_for_as_its_messages_ended_only_once() {
        let [first, second] = record_turns();
        let both = |turn: &TurnId| [("started", Some(turn.clone())), ("ended", Some(turn.clone()))];
        let older = older_than(&first);
        for (was, said, cut) in [&first, &older].into_iter().flat_map(|was| [(was, false, false), (was, false, true), (was, true, false), (was, true, true)]) {
            let what = format!("it was the ended turn: {}, its name said first: {said}, cut: {cut}", *was == first);
            let asks = |merge: &mut Merge, who: &Who, was: &TurnId, now: &TurnId| {
                if said {
                    merge.note_waiting_turn("m1", Some(now.clone()), who);
                }
                let to_end = merge.turn_now("m1", Some(was), now.clone());
                nothing_waits(merge, &what);
                assert!(marks_turn(merge.take()).is_empty(), "{what}: nothing ended by asking");
                to_end
            };
            let (mut merge, who, thread) = setup();
            who.turns.lock().unwrap().insert("m1".into(), first.clone());
            merge.transcript(&user("m1", "hello", None), 1, &who);
            merge.journal(1, &json!({ "type": "textDelta", "text": "one" }), 2, &who);
            merge.journal(2, &done(), 3, &who);
            assert_eq!(marks_turn(merge.take()), both(&first), "{what}");

            let mut merge = reloaded(&merge, &thread);
            assert!(!asks(&mut merge, &who, &older, &first), "{what}: ended as that one already");
            assert!(!asks(&mut merge, &who, &first, &first), "{what}: asked for in the very turn that ended");
            assert!(asks(&mut merge, &who, was, &second), "{what}: the second has no end yet");
            assert!(if cut { merge.cut_already("m1", "cut", 4, Some(second.clone())) } else { merge.answered_already("m1", 4, Some(second.clone())) });
            assert_eq!(marks_turn(merge.take()), both(&second), "{what}");

            let mut merge = reloaded(&merge, &thread);
            assert!(!asks(&mut merge, &who, was, &second), "{what}: said once");
            wakes_unnamed(&mut merge, &who, &what);
        }
    }

    /// A message shown already is asked for again and, before the engine
    /// begins it, once more: it waits by its name alone, and begins as the
    /// turn asked for last, never ended before it ran. Whether its first turn
    /// ended here or before a restart of the node, or never began.
    #[test]
    fn a_turn_asked_for_again_and_not_begun_is_renamed_never_ended_early() {
        let [first, second, third] = record_turns();
        let both = |turn: &TurnId| [("started", Some(turn.clone())), ("ended", Some(turn.clone()))];
        for (before, said) in [("cut", false), ("cut", true), ("restarted", false), ("refused", true)] {
            let what = format!("{before}, its name said first: {said}");
            let (mut merge, who, thread) = setup();
            who.turns.lock().unwrap().insert("m1".into(), first.clone());
            if before == "refused" {
                assert!(merge.never_began("m1", "refused", TurnEnd::Failed, 1, &who, Some(first.clone())));
            } else {
                merge.transcript(&user("m1", "hello", None), 1, &who);
                merge.journal(1, &json!({ "type": "textDelta", "text": "one" }), 2, &who);
                merge.end_cut_turn(3);
            }
            assert_eq!(marks_turn(merge.take()), both(&first), "{what}");
            merge.note_waiting_turn("m1", Some(second.clone()), &who);
            if before == "restarted" {
                merge = reloaded(&merge, &thread);
            }
            if said {
                merge.note_waiting_turn("m1", Some(third.clone()), &who);
            }
            assert!(!merge.turn_now("m1", Some(&second), third.clone()), "{what}: still to begin");
            assert_eq!(names_waiting(&merge), (Some(&third), Some("m1")), "{what}");
            assert!(marks_turn(merge.take()).is_empty(), "{what}: nothing ended");
            let at = merge.state().journal;
            merge.journal(at + 1, &json!({ "type": "textDelta", "text": "again" }), 4, &who);
            merge.journal(at + 2, &done(), 5, &who);
            assert_eq!(marks_turn(merge.take()), both(&third), "{what}");
        }
    }

    /// The name of the turn asked for now is said before the engine is seen
    /// to have its message: where that message's turn ended just before, the
    /// name alone does not make it wait, or the turn would never end.
    #[test]
    fn a_name_said_after_its_messages_turn_ended_leaves_none_waiting() {
        let [first, second, third] = record_turns();
        // Ended under its own name, or a newer one it was given meanwhile.
        for ended in [&first, &second] {
            let (mut merge, who, _) = setup();
            who.turns.lock().unwrap().insert("m1".into(), first.clone());
            merge.transcript(&user("m1", "hello", None), 1, &who);
            merge.journal(1, &json!({ "type": "textDelta", "text": "one" }), 2, &who);
            merge.ends_for("m1", Some(ended.clone()));
            merge.journal(2, &done(), 3, &who);
            assert_eq!(marks_turn(merge.take()), [("started", Some(first.clone())), ("ended", Some(ended.clone()))]);
            merge.note_waiting_turn("m1", Some(third.clone()), &who);
            assert!(merge.turn_now("m1", Some(&first), third.clone()), "the third has no end yet");
            assert_eq!(names_waiting(&merge), (None, None));
            assert!(merge.answered_already("m1", 4, Some(third.clone())));
            merge.take();
            // Said again for the very turn that ended: nothing left of it.
            merge.note_waiting_turn("m1", Some(third.clone()), &who);
            assert!(!merge.turn_now("m1", None, third.clone()), "said once");
            wakes_unnamed(&mut merge, &who, "after it");
        }
    }

    /// The same for a message that named no turn before (an older hub asked
    /// for it): the end of the turn that took it says that turn is over,
    /// whether the name of the one asked for now is said before it or after,
    /// and whatever the harness began by itself between.
    #[test]
    fn a_name_said_as_its_messages_unnamed_turn_ends_leaves_none_waiting() {
        let [now] = record_turns();
        for said in ["before", "after", "after another's end"] {
            let (mut merge, who, _) = setup();
            merge.transcript(&user("m1", "hello", None), 1, &who);
            merge.journal(1, &json!({ "type": "textDelta", "text": "one" }), 2, &who);
            if said == "before" {
                merge.note_waiting_turn("m1", Some(now.clone()), &who);
            }
            merge.journal(2, &done(), 3, &who);
            assert_eq!(marks_turn(merge.take()), [("started", None), ("ended", None)], "{said}");
            if said == "after another's end" {
                wakes_unnamed(&mut merge, &who, said);
            }
            if said != "before" {
                merge.note_waiting_turn("m1", Some(now.clone()), &who);
            }
            assert!(merge.turn_now("m1", None, now.clone()), "{said}: it has no end yet");
            assert_eq!(names_waiting(&merge), (None, None), "{said}");
            assert!(merge.answered_already("m1", 4, Some(now.clone())));
            assert_eq!(marks_turn(merge.take()), [("started", Some(now.clone())), ("ended", Some(now.clone()))], "{said}");
            merge.note_waiting_turn("m1", Some(now.clone()), &who);
            assert!(!merge.turn_now("m1", None, now.clone()), "{said}: once");
            wakes_unnamed(&mut merge, &who, said);
        }
    }

    /// Nor is one run again since ended early for the end it had before: run
    /// again in no turn of the record's, in one that was let go, or asked for
    /// twice in the very turn it waits to begin.
    #[test]
    fn a_message_run_again_is_not_over_by_the_end_it_had_before() {
        let [second, now, newer] = record_turns();
        for again in ["in none", "let go", "in the same turn", "in the same turn, a newer one ended"] {
            let (mut merge, who, _) = setup();
            if again.ends_with("ended") {
                who.turns.lock().unwrap().insert("m1".into(), newer.clone());
            }
            merge.transcript(&user("m1", "hello", None), 1, &who);
            merge.journal(1, &json!({ "type": "textDelta", "text": "one" }), 2, &who);
            merge.end_cut_turn(3);
            merge.take();
            let was = match again {
                "in none" => {
                    merge.note_waiting_turn("m1", None, &who);
                    None
                }
                "let go" => {
                    merge.note_waiting_turn("m1", Some(second.clone()), &who);
                    merge.turn_gone("m1", &second);
                    None
                }
                _ => {
                    merge.note_waiting_turn("m1", Some(now.clone()), &who);
                    Some(&now)
                }
            };
            merge.note_waiting_turn("m1", Some(now.clone()), &who);
            assert!(!merge.turn_now("m1", was, now.clone()), "{again}: still to begin");
            assert_eq!(names_waiting(&merge), (Some(&now), Some("m1")), "{again}");
            merge.journal(2, &json!({ "type": "textDelta", "text": "again" }), 4, &who);
            merge.journal(3, &done(), 5, &who);
            assert_eq!(marks_turn(merge.take()), [("started", Some(now.clone())), ("ended", Some(now.clone()))], "{again}");
        }
    }

    /// Asked for twice in the very turn it is run again in, as its start says
    /// it ([`crate::drive::turn_now`]): not over by the end it had before,
    /// which named no turn. One asked for in none before is.
    #[test]
    fn a_message_asked_for_twice_in_one_turn_is_said_to_have_been_in_it() {
        let [before, now] = record_turns();
        for (renamed, said, over) in [(None, Some(&now), false), (Some(None), None, true), (Some(Some(before.clone())), Some(&before), false)] {
            let (mut merge, who, _) = setup();
            merge.transcript(&user("m1", "hello", None), 1, &who);
            merge.journal(1, &json!({ "type": "textDelta", "text": "one" }), 2, &who);
            merge.end_cut_turn(3);
            merge.take();
            merge.note_waiting_turn("m1", Some(now.clone()), &who);
            let crate::threads::Note::TurnNow { message, was, now: named } = crate::drive::turn_now("m1".into(), renamed.clone(), now.clone()) else { panic!("another note") };
            assert_eq!((message.as_str(), was.as_ref(), &named), ("m1", said, &now), "{renamed:?}");
            assert_eq!(merge.turn_now(&message, was.as_ref(), named), over, "{renamed:?}");
            assert_eq!(names_waiting(&merge), if over { (None, None) } else { (Some(&now), Some("m1")) }, "{renamed:?}");
        }
    }

    /// A message shown already and asked for again waits by its name alone: a
    /// node that stopped before its turn began ends that turn as cut all the
    /// same, a restart between or not, as the one it was last asked for in,
    /// and once. Its end answers it, so it is run again when asked for again.
    #[test]
    fn a_message_run_again_whose_turn_never_began_is_ended_as_cut_by_its_name() {
        let [first, second, third] = record_turns();
        let both = |turn: &TurnId| [("started", Some(turn.clone())), ("ended", Some(turn.clone()))];
        for (restarted, renamed, asked) in [(false, false, true), (true, false, true), (true, true, true), (true, true, false)] {
            let what = format!("restarted: {restarted}, renamed: {renamed}, says its turn: {asked}");
            let (mut merge, who, thread) = setup();
            who.turns.lock().unwrap().insert("m1".into(), first.clone());
            merge.transcript(&user("m1", "hello", None), 1, &who);
            merge.journal(1, &json!({ "type": "textDelta", "text": "one" }), 2, &who);
            merge.end_cut_turn(3);
            assert_eq!(marks_turn(merge.take()), both(&first), "{what}");
            merge.note_waiting_turn("m1", Some(second.clone()), &who);
            if renamed {
                assert!(!merge.turn_now("m1", Some(&second), third.clone()), "{what}");
            }
            if restarted {
                merge = reloaded(&merge, &thread);
            }
            let last = if renamed { &third } else { &second };
            assert!(!merge.never_began("m1", "the node stopped first", TurnEnd::Cut, 4, &who, Some(first.clone())), "{what}: asked for since in a newer one");
            assert_eq!(names_waiting(&merge), (Some(last), Some("m1")), "{what}");
            assert!(merge.never_began("m1", "the node stopped first", TurnEnd::Cut, 5, &who, asked.then(|| last.clone())), "{what}");
            let batch = merge.take().unwrap();
            assert_eq!((batch.answered.clone(), batch.turn_end), (vec!["m1".to_owned()], Some(TurnEnd::Cut)), "{what}");
            assert_eq!(marks_turn(Some(batch)), both(last), "{what}");
            assert_eq!(names_waiting(&merge), (None, None), "{what}");
            assert!(!merge.never_began("m1", "the node stopped first", TurnEnd::Cut, 6, &who, Some(last.clone())), "{what}: once");
            wakes_unnamed(&mut merge, &who, &what);
        }
        // Begun, its name is let go: open or over, its own end is its end.
        let (mut merge, who, _) = setup();
        merge.transcript(&user("m1", "hello", None), 1, &who);
        assert!(merge.never_began("m1", "refused", TurnEnd::Failed, 2, &who, Some(first.clone())));
        merge.note_waiting_turn("m1", Some(second.clone()), &who);
        merge.journal(1, &json!({ "type": "textDelta", "text": "again" }), 3, &who);
        merge.take();
        assert!(!merge.never_began("m1", "the node stopped first", TurnEnd::Cut, 4, &who, Some(second.clone())), "open");
        merge.journal(2, &done(), 5, &who);
        assert_eq!(marks_turn(merge.take()), [("ended", Some(second.clone()))]);
        assert!(!merge.never_began("m1", "the node stopped first", TurnEnd::Cut, 6, &who, Some(second.clone())), "over");
    }

    /// The engine drops a run whose message was asked for in another turn
    /// since: it is let go by the name it has now, and the one it had says
    /// nothing of it.
    #[test]
    fn a_renamed_turn_let_go_unbegun_is_let_go_by_the_name_it_has_now() {
        let [first, second, third] = record_turns();
        let (mut merge, who, _) = setup();
        who.turns.lock().unwrap().insert("m1".into(), first.clone());
        merge.transcript(&user("m1", "hello", None), 1, &who);
        assert!(merge.never_began("m1", "refused", TurnEnd::Failed, 2, &who, Some(first.clone())));
        merge.take();
        merge.note_waiting_turn("m1", Some(second.clone()), &who);
        assert!(!merge.turn_now("m1", Some(&second), third.clone()));
        merge.turn_gone("m1", &second);
        assert_eq!(names_waiting(&merge), (Some(&third), Some("m1")));
        merge.turn_gone("m1", &third);
        assert_eq!(names_waiting(&merge), (None, None));
        wakes_unnamed(&mut merge, &who, "after it");
    }

    /// A message of the hub's that the agent takes into the turn already
    /// running (one end for both) is that turn's: its end is the newer
    /// turn's, or the hub would wait for one that never comes, and nothing is
    /// left for a turn the node begins by itself. The agent's word may come
    /// before the list shows the message, or the whole turn be over by then.
    #[test]
    fn a_message_taken_into_the_running_turn_gives_that_turns_end_its_name() {
        let [first, second] = record_turns();
        for shown in ["before", "after", "over"] {
            let (mut merge, mut who, _) = setup();
            who.hub.push(("m2".into(), "next".into()));
            who.turns.lock().unwrap().extend([("m1".to_owned(), first.clone()), ("m2".to_owned(), second.clone())]);
            merge.transcript(&user("m1", "hello", None), 1, &who);
            merge.journal(1, &json!({ "type": "textDelta", "text": "one" }), 2, &who);
            merge.note_waiting_turn("m2", Some(second.clone()), &who);
            let show = |merge: &mut Merge| merge.transcript(&user("m2", "next", Some("m1")), 3, &who);
            if shown == "before" {
                show(&mut merge);
                assert_eq!(names_waiting(&merge), (Some(&second), Some("m2")));
            }
            merge.journal(2, &json!({ "type": "steered", "messageId": "m2" }), 4, &who);
            assert_eq!(names_waiting(&merge), (None, None), "{shown}: taken with it");
            if shown == "after" {
                show(&mut merge);
            }
            merge.journal(3, &done(), 5, &who);
            if shown == "over" {
                show(&mut merge);
            }
            let batch = merge.take().unwrap();
            assert_eq!(batch.answered, ["m1", "m2"], "{shown}: it answered both");
            assert_eq!(marks_turn(Some(batch)), [("started", Some(first.clone())), ("ended", Some(second.clone()))], "{shown}");
            assert!(merge.state().waiting.is_empty() && !merge.state().waiting_member, "{shown}");
            wakes_unnamed(&mut merge, &who, shown);
        }
    }

    /// A stopped turn that never has an end leaves its message waiting. The
    /// next message's turn takes it up, and is that next message's all the
    /// same, whether the list shows it before its session starts or after:
    /// its end answers it, or asked for again it would never run.
    #[test]
    fn a_turn_after_a_stop_with_no_end_answers_the_message_that_started_it() {
        let [first, second] = record_turns();
        for shown_first in [true, false] {
            let what = format!("shown first: {shown_first}");
            let (mut merge, mut who, _) = setup();
            who.hub.push(("m2".into(), "next".into()));
            who.turns.lock().unwrap().extend([("m1".to_owned(), first.clone()), ("m2".to_owned(), second.clone())]);
            merge.note_waiting_turn("m1", Some(first.clone()), &who);
            merge.transcript(&user("m1", "hello", None), 1, &who);
            who.stop_over.store(true, std::sync::atomic::Ordering::Release);
            merge.note_waiting_turn("m2", Some(second.clone()), &who);
            let show = |merge: &mut Merge| merge.transcript(&user("m2", "next", Some("m1")), 2, &who);
            if shown_first {
                show(&mut merge);
            }
            merge.journal(1, &json!({ "type": "sessionStarted", "harness": "mock" }), 3, &who);
            if !shown_first {
                show(&mut merge);
            }
            assert_eq!(merge.state().in_turn, ["m1", "m2"], "{what}");
            assert!(merge.state().turn_has_opener && merge.state().waiting.is_empty(), "{what}");
            assert_eq!(names_waiting(&merge), (None, None), "{what}");
            merge.journal(2, &done(), 4, &who);
            let batch = merge.take().unwrap();
            assert_eq!(batch.answered, ["m1", "m2"], "{what}");
            assert_eq!(marks_turn(Some(batch)), [("started", Some(second.clone())), ("ended", Some(second.clone()))], "{what}");
            wakes_unnamed(&mut merge, &who, &what);
        }
    }

    /// A turn stopped before it began, whose end the journal says only once
    /// the next message's turn was asked for: the end is its own, by its own
    /// name, and answers its own message alone. The next turn begins and ends
    /// by its own, whether its message is listed before that end or after (one
    /// sent alone, as late as in its own turn), the run stopped or failed, one
    /// message sent since or two, and the list taken up again in between or not.
    #[test]
    fn a_stopped_turns_late_end_is_never_the_next_turns() {
        let [first, second, third] = record_turns();
        let both = |turn: &TurnId| [("started", Some(turn.clone())), ("ended", Some(turn.clone()))];
        for case in 0..16_u8 {
            let [shown_first, failed, two, again] = [1, 2, 4, 8].map(|bit| case & bit != 0);
            let what = format!("shown first: {shown_first}, failed: {failed}, two since: {two}, taken up again: {again}");
            let (mut merge, mut who, thread) = setup();
            who.hub.extend([("m2".into(), "next".into()), ("m3".into(), "after".into())]);
            who.turns.lock().unwrap().extend([("m1".to_owned(), first.clone()), ("m2".to_owned(), second.clone()), ("m3".to_owned(), third.clone())]);
            merge.note_waiting_turn("m1", Some(first.clone()), &who);
            merge.transcript(&user("m1", "hello", None), 1, &who);

            who.stop.store(true, std::sync::atomic::Ordering::Release);
            let since: &[(&str, &TurnId)] = if two { &[("m2", &second), ("m3", &third)] } else { &[("m2", &second)] };
            for (message, turn) in since {
                who.since.lock().unwrap().push((*message).to_owned());
                merge.note_waiting_turn(message, Some((*turn).clone()), &who);
            }
            let (last, next) = *since.last().unwrap();
            let show = |merge: &mut Merge| {
                merge.transcript(&user("m2", "next", Some("m1")), 2, &who);
                if two {
                    merge.transcript(&user("m3", "after", Some("m2")), 2, &who);
                }
            };
            if shown_first {
                show(&mut merge);
            }
            if again {
                merge.take();
                // As the node does: with the messages listed by then alone.
                let listed = merge.seen.clone();
                merge = Merge { seen: listed, ..reloaded(&merge, &thread) };
            }

            let end = if failed { json!({ "type": "done", "status": "failed", "error": "busy" }) } else { json!({ "type": "done", "status": "interrupted" }) };
            merge.journal(1, &end, 3, &who);
            let batch = merge.take().unwrap();
            assert_eq!(batch.answered, ["m1"], "{what}");
            assert_eq!(batch.turn_end, Some(if failed { TurnEnd::Failed } else { TurnEnd::Stopped }), "{what}");
            assert!(batch.turn_stop_asked && batch.next_asked, "{what}");
            assert_eq!(marks_turn(Some(batch)), both(&first), "{what}: the stopped turn's own end");
            assert_eq!(names_waiting(&merge), (Some(next), Some(last)), "{what}");
            let asked: Vec<&str> = since.iter().map(|(message, _)| *message).collect();
            assert_eq!(merge.state().yet_to_begin, asked, "{what}");

            who.since.lock().unwrap().clear();
            // Of two, the list shows both before the session that takes up both.
            if two && !shown_first {
                show(&mut merge);
            }
            merge.journal(2, &json!({ "type": "sessionStarted", "harness": "mock" }), 4, &who);
            if !two && !shown_first {
                show(&mut merge);
            }
            merge.journal(3, &done(), 5, &who);
            let batch = merge.take().unwrap();
            assert_eq!((batch.turn_end, batch.turn_stop_asked, batch.next_asked), (Some(TurnEnd::Done), false, false), "{what}");
            assert_eq!(batch.answered, asked, "{what}");
            assert_eq!(marks_turn(Some(batch)), both(next), "{what}: the next turn's own");
            assert_eq!(names_waiting(&merge), (None, None), "{what}");
            assert!(merge.state().yet_to_begin.is_empty(), "{what}");
            wakes_unnamed(&mut merge, &who, &what);
        }
    }

    /// A stopped turn that runs on while the next message comes keeps none of
    /// it, even where its own message was never listed: its end answers what
    /// was its, and the next turn is the next message's.
    #[test]
    fn a_message_sent_since_the_stop_is_not_taken_by_the_turn_still_open() {
        let [first, second] = record_turns();
        let (mut merge, mut who, _) = setup();
        who.hub.push(("m2".into(), "next".into()));
        who.turns.lock().unwrap().extend([("m1".to_owned(), first.clone()), ("m2".to_owned(), second.clone())]);
        merge.note_waiting_turn("m1", Some(first.clone()), &who);
        merge.journal(1, &json!({ "type": "textDelta", "text": "one" }), 1, &who);
        assert_eq!(marks_turn(merge.take()), [("started", Some(first.clone()))]);
        assert!(!merge.state().turn_has_opener, "the premise");

        who.stop.store(true, std::sync::atomic::Ordering::Release);
        who.since.lock().unwrap().push("m2".into());
        merge.note_waiting_turn("m2", Some(second.clone()), &who);
        merge.transcript(&user("m2", "next", None), 2, &who);
        assert_eq!(merge.state().waiting, ["m2"]);
        merge.journal(2, &json!({ "type": "done", "status": "interrupted" }), 3, &who);
        let batch = merge.take().unwrap();
        assert!(!batch.answered.contains(&"m2".to_owned()) && batch.next_asked);
        assert_eq!(batch.turn_end, Some(TurnEnd::Stopped));
        assert_eq!(marks_turn(Some(batch)), [("ended", Some(first))]);

        merge.journal(3, &json!({ "type": "sessionStarted", "harness": "mock" }), 4, &who);
        merge.journal(4, &done(), 5, &who);
        let batch = merge.take().unwrap();
        assert!(batch.answered.contains(&"m2".to_owned()));
        assert_eq!(marks_turn(Some(batch)), [("started", Some(second.clone())), ("ended", Some(second))]);
    }

    /// A stopped turn that is open as a later run's session starts has no end
    /// to come: it ends there, stopped, by its own name, and the session's
    /// turn is the next message's, listed before it or after. With no stop
    /// over, a session that starts in the middle of a turn (a retry's) is
    /// that turn's still.
    #[test]
    fn a_later_session_ends_the_stopped_turn_left_open_before_its_own_begins() {
        let [first, second] = record_turns();
        for shown_first in [true, false] {
            let what = format!("shown first: {shown_first}");
            let (mut merge, mut who, _) = setup();
            who.hub.push(("m2".into(), "next".into()));
            who.turns.lock().unwrap().extend([("m1".to_owned(), first.clone()), ("m2".to_owned(), second.clone())]);
            merge.note_waiting_turn("m1", Some(first.clone()), &who);
            merge.transcript(&user("m1", "hello", None), 1, &who);
            merge.journal(1, &json!({ "type": "sessionStarted", "harness": "mock" }), 2, &who);
            merge.journal(2, &json!({ "type": "textDelta", "text": "one" }), 3, &who);
            assert_eq!(marks_turn(merge.take()), [("started", Some(first.clone()))], "{what}");

            // No stop: the same turn goes on.
            merge.journal(3, &json!({ "type": "sessionStarted", "harness": "mock" }), 4, &who);
            assert!(merge.state().turn_open && merge.state().turn_id.as_ref() == Some(&first), "{what}");
            assert!(marks_turn(merge.take()).is_empty(), "{what}: a retry's session closes nothing");

            who.stop.store(true, std::sync::atomic::Ordering::Release);
            who.stop_over.store(true, std::sync::atomic::Ordering::Release);
            who.since.lock().unwrap().push("m2".into());
            merge.note_waiting_turn("m2", Some(second.clone()), &who);
            let show = |merge: &mut Merge| merge.transcript(&user("m2", "next", Some("m1")), 5, &who);
            if shown_first {
                show(&mut merge);
            }
            merge.journal(4, &json!({ "type": "sessionStarted", "harness": "mock" }), 6, &who);
            let batch = merge.take().unwrap();
            assert_eq!((&batch.answered[..], batch.turn_end), (&["m1".to_owned()][..], Some(TurnEnd::Stopped)), "{what}");
            assert!(batch.turn_stop_asked && batch.next_asked, "{what}");
            let mut marks = marks_turn(Some(batch));
            assert_eq!(marks.remove(0), ("ended", Some(first.clone())), "{what}");
            if !shown_first {
                show(&mut merge);
            }
            merge.journal(5, &json!({ "type": "textDelta", "text": "two" }), 7, &who);
            assert_eq!(merge.state().in_turn, ["m2"], "{what}");
            assert!(merge.state().turn_has_opener && merge.state().waiting.is_empty() && merge.state().yet_to_begin.is_empty(), "{what}");
            assert_eq!(names_waiting(&merge), (None, None), "{what}");
            merge.journal(6, &done(), 8, &who);
            let batch = merge.take().unwrap();
            assert_eq!((&batch.answered[..], batch.turn_end), (&["m2".to_owned()][..], Some(TurnEnd::Done)), "{what}");
            marks.extend(marks_turn(Some(batch)));
            assert_eq!(marks, [("started", Some(second.clone())), ("ended", Some(second.clone()))], "{what}");
            wakes_unnamed(&mut merge, &who, &what);
        }
    }

    /// What the hub asked for and was let go before it began (a stop that
    /// dropped it, a refusal, on its own or behind an open turn) leaves no
    /// name: the next turn the node begins by itself names none at either
    /// mark, or the hub would drop it and nobody could stop it.
    #[test]
    fn a_turn_let_go_unbegun_leaves_no_name_for_the_next_one_begun_by_itself() {
        let [first, second, third] = record_turns();
        for (gone, listed) in [("stopped", false), ("stopped", true), ("refused", false), ("refused", true), ("refused late", true)] {
            let what = format!("{gone}, listed: {listed}");
            let (mut merge, mut who, _) = setup();
            who.hub.push(("m2".into(), "next".into()));
            who.turns.lock().unwrap().insert("m1".into(), first.clone());
            let behind = gone != "stopped";
            if behind {
                merge.transcript(&user("m1", "hello", None), 1, &who);
                merge.journal(1, &json!({ "type": "textDelta", "text": "one" }), 2, &who);
            }
            merge.note_waiting_turn("m2", Some(second.clone()), &who);
            who.turns.lock().unwrap().insert("m2".into(), second.clone());
            if listed {
                merge.transcript(&user("m2", "next", behind.then_some("m1")), 3, &who);
            }
            match gone {
                "stopped" => merge.turn_gone("m2", &second),
                "refused" => assert!(!merge.never_began("m2", "refused", TurnEnd::Failed, 4, &who, Some(second.clone()))),
                _ => merge.refused_behind("m2", Some(second.clone()), false),
            }
            assert_eq!(names_waiting(&merge), (None, None), "{what}");
            if behind {
                merge.journal(2, &done(), 5, &who);
                assert_eq!(marks_turn(merge.take()), [("started", Some(first.clone())), ("ended", Some(second.clone()))], "{what}: the open turn's end is both's");
            }
            wakes_unnamed(&mut merge, &who, &what);
        }
        // Another's word lets nothing of a newer one go.
        let (mut merge, who, _) = setup();
        merge.note_waiting_turn("m2", Some(third.clone()), &who);
        merge.turn_gone("m1", &first);
        merge.turn_gone("m2", &second);
        merge.refused_behind("m1", Some(first.clone()), false);
        merge.journal(1, &json!({ "type": "textDelta", "text": "two" }), 1, &who);
        assert_eq!(marks_turn(merge.take()), [("started", Some(third))]);
    }

    /// Two turns' messages wait and the older never begins. Cut as the node
    /// stopped, neither runs: one end for both, the newer's, which the record
    /// runs. Refused, the older ends alone, and the newer's still begins.
    #[test]
    fn an_older_turn_that_never_began_leaves_the_newer_one_that_waits_its_name() {
        let [first, second] = record_turns();
        let both = |turn: &TurnId| [("started", Some(turn.clone())), ("ended", Some(turn.clone()))];
        let waiting = || {
            let (mut merge, mut who, _) = setup();
            who.hub.push(("m2".into(), "next".into()));
            who.turns.lock().unwrap().extend([("m1".to_owned(), first.clone()), ("m2".to_owned(), second.clone())]);
            merge.transcript(&user("m1", "hello", None), 1, &who);
            merge.transcript(&user("m2", "next", Some("m1")), 2, &who);
            merge.take();
            (merge, who)
        };
        let (mut merge, who) = waiting();
        assert!(merge.never_began("m1", "the node stopped first", TurnEnd::Cut, 3, &who, Some(first.clone())));
        let batch = merge.take().unwrap();
        assert_eq!(batch.answered, ["m1", "m2"]);
        assert_eq!(marks_turn(Some(batch)), both(&second));
        assert!(!merge.never_began("m2", "the node stopped first", TurnEnd::Cut, 4, &who, Some(second.clone())), "ended with it");

        let (mut merge, who) = waiting();
        assert!(merge.never_began("m1", "refused", TurnEnd::Failed, 3, &who, Some(first.clone())));
        let batch = merge.take().unwrap();
        assert_eq!(batch.answered, ["m1"]);
        assert_eq!(marks_turn(Some(batch)), both(&first));
        assert_eq!((names_waiting(&merge), &merge.state().waiting[..]), ((Some(&second), Some("m2")), &["m2".to_owned()][..]));
        merge.journal(1, &json!({ "type": "textDelta", "text": "two" }), 4, &who);
        merge.journal(2, &done(), 5, &who);
        assert_eq!(marks_turn(merge.take()), both(&second));
    }

    /// Two turns' messages wait, the older cut in its row as the node stopped,
    /// and the newer asked for since: its run is on the way. The older ends
    /// alone, by its own name or none, and the newer's begins and ends as
    /// itself, answering its own message alone, in the list already or not.
    /// Not asked for since, it was cut with the older: one end for both.
    #[test]
    fn a_cut_leaves_the_turn_another_message_was_asked_for_in_since() {
        let [first, second] = record_turns();
        let both = |turn: Option<&TurnId>| [("started", turn.cloned()), ("ended", turn.cloned())];
        for own in [Some(&first), None] {
            for (listed, since) in [(true, true), (false, true), (true, false)] {
                let what = format!("{own:?}, listed: {listed}, asked for since: {since}");
                let (mut merge, mut who, _) = setup();
                who.hub.push(("m2".into(), "next".into()));
                who.turns.lock().unwrap().insert("m2".into(), second.clone());
                merge.transcript(&user("m1", "hello", None), 1, &who);
                if listed {
                    merge.transcript(&user("m2", "next", Some("m1")), 2, &who);
                }
                merge.note_waiting_turn("m2", Some(second.clone()), &who);
                merge.take();
                assert!(merge.cut_unbegun("m1", "the node stopped first", 3, &who, own.cloned(), |message| since && message == "m2"), "{what}");
                let batch = merge.take().unwrap();
                if !since {
                    assert_eq!(batch.answered, ["m1", "m2"], "{what}");
                    assert_eq!(marks_turn(Some(batch)), both(Some(&second)), "{what}");
                    assert_eq!(names_waiting(&merge), (None, None), "{what}");
                    continue;
                }
                assert_eq!((batch.answered.clone(), batch.turn_end), (vec!["m1".to_owned()], Some(TurnEnd::Cut)), "{what}");
                assert_eq!(marks_turn(Some(batch)), both(own), "{what}");
                assert_eq!(names_waiting(&merge), (Some(&second), Some("m2")), "{what}");
                assert_eq!(merge.state().waiting, if listed { vec!["m2"] } else { vec![] }, "{what}");
                assert_eq!(merge.state().yet_to_begin, ["m2"], "{what}");
                if !listed {
                    merge.transcript(&user("m2", "next", Some("m1")), 4, &who);
                }
                speaks(&mut merge, &who);
                let at = merge.state().journal;
                merge.journal(at + 1, &done(), 21, &who);
                let batch = merge.take().unwrap();
                assert_eq!(batch.answered, ["m2"], "{what}");
                assert_eq!(marks_turn(Some(batch)), both(Some(&second)), "{what}");
            }
        }
    }

    /// A message cut in a turn of no name and asked for since in a named one,
    /// told before the cut is read: the cut says nothing, and that turn is
    /// still the message's to begin. One not asked for since is ended by the
    /// name it waits under, which its row no longer says.
    #[test]
    fn a_cut_of_a_turn_of_no_name_leaves_its_messages_named_one_asked_for_since() {
        let [second] = record_turns();
        for since in [true, false] {
            let (mut merge, who, _) = run_again(None);
            merge.note_waiting_turn("m1", Some(second.clone()), &who);
            merge.take();
            assert_eq!(merge.cut_unbegun("m1", "the node stopped first", 5, &who, None, |_| since), !since);
            let batch = merge.take();
            assert_eq!(batch.as_ref().map(|batch| &batch.answered[..]), (!since).then_some(&["m1".to_owned()][..]), "since: {since}");
            assert_eq!(names_waiting(&merge), if since { (Some(&second), Some("m1")) } else { (None, None) }, "since: {since}");
            if since {
                speaks(&mut merge, &who);
                assert_eq!(completes(&mut merge, &who), ["m1"]);
            }
        }
    }

    /// A message the list showed before, asked for again before the node
    /// stopped, waits as one yet to begin alone where its turn had no name, or
    /// another's took its name's place: cut, its turn is ended all the same,
    /// and it is left for no turn to take up. The other's, its run on the way,
    /// still begins, and answers its own message alone.
    #[test]
    fn a_cut_ends_the_turn_of_a_message_that_waits_by_no_name() {
        let [first, second] = record_turns();
        let both = |turn: Option<&TurnId>| [("started", turn.cloned()), ("ended", turn.cloned())];
        for own in [Some(&first), None] {
            for sibling in [true, false] {
                if own.is_some() && !sibling {
                    continue; // waits by its name
                }
                let what = format!("{own:?}, sibling: {sibling}");
                let (mut merge, who, _) = run_again(own);
                if sibling {
                    merge.note_waiting_turn("m2", Some(second.clone()), &who);
                }
                assert_ne!(merge.state().waiting_message.as_deref(), Some("m1"), "{what}: the premise");
                merge.take();
                assert!(merge.cut_unbegun("m1", "the node stopped first", 5, &who, own.cloned(), |message| message == "m2"), "{what}");
                let batch = merge.take().unwrap();
                assert_eq!((&batch.answered[..], batch.turn_end), (&["m1".to_owned()][..], Some(TurnEnd::Cut)), "{what}");
                assert_eq!(marks_turn(Some(batch)), both(own), "{what}");
                assert_eq!(merge.state().yet_to_begin, if sibling { vec!["m2"] } else { vec![] }, "{what}");
                if sibling {
                    assert_eq!(names_waiting(&merge), (Some(&second), Some("m2")), "{what}");
                    merge.transcript(&user("m2", "next", Some("m1")), 6, &who);
                }
                speaks(&mut merge, &who);
                assert_eq!(completes(&mut merge, &who), if sibling { vec!["m2"] } else { vec![] }, "{what}");
            }
        }
    }

    /// Another message in the list was asked for again as well, its newer turn
    /// not said here yet: the cut leaves it in the list, a member's still a
    /// member's, and its turn begins as theirs.
    #[test]
    fn a_cut_leaves_a_members_message_in_the_list_before_its_newer_turn_is_said() {
        let [first, second] = record_turns();
        for own in [Some(&first), None] {
            let (mut merge, mut who, _) = setup();
            who.hub.push(("sm2".into(), "next".into()));
            merge.transcript(&user("m1", "hello", None), 1, &who);
            merge.transcript(&user("sm2", "next", Some("m1")), 2, &who);
            assert!(merge.state().waiting_member, "the premise");
            merge.take();
            assert!(merge.cut_unbegun("m1", "the node stopped first", 3, &who, own.cloned(), |message| message == "sm2"));
            let batch = merge.take().unwrap();
            assert_eq!(batch.answered, ["m1"], "{own:?}");
            assert_eq!((&merge.state().waiting[..], merge.state().waiting_member), (&["sm2".to_owned()][..], true), "{own:?}");
            merge.note_waiting_turn("sm2", Some(second.clone()), &who);
            speaks(&mut merge, &who);
            let started: Vec<_> = merge.take().unwrap().pieces.into_iter().filter_map(|piece| match piece.turn? {
                TurnMark::Started { member, turn_id, .. } => Some((member, turn_id)),
                _ => None,
            }).collect();
            assert_eq!(started, [(true, Some(second.clone()))], "{own:?}");
        }
    }

    /// A cut that ends nothing changes nothing, so nothing is said of it: its
    /// message is over already, and another waits, by name, in the list and to
    /// begin.
    #[test]
    fn a_cut_that_ends_nothing_changes_nothing() {
        let [second] = record_turns();
        let (mut merge, who, _) = run_again(None);
        merge.unnamed_turn_gone("m1");
        merge.note_waiting_turn("m2", Some(second.clone()), &who);
        who.turns.lock().unwrap().insert("m2".into(), second.clone());
        merge.transcript(&user("m2", "next", Some("m1")), 4, &who);
        assert_eq!(names_waiting(&merge), (Some(&second), Some("m2")), "the premise");
        merge.take();
        let before = serde_json::to_string(merge.state()).unwrap();
        assert!(!merge.cut_unbegun("m1", "the node stopped first", 5, &who, None, |message| message == "m2"));
        assert_eq!(serde_json::to_string(merge.state()).unwrap(), before);
        assert!(merge.take().is_none());
    }

    /// The same message is asked for in a newer turn before the older one is
    /// seen never to begin: the newer keeps its name whatever becomes of the
    /// older, its message shown before, still waiting in the list or not shown
    /// yet. A refusal ends the older alone and answers nothing, the message
    /// being the newer's to answer; a cut ends nothing.
    #[test]
    fn an_older_turn_that_never_began_leaves_its_messages_newer_one_its_name() {
        let [first, second] = record_turns();
        let both = |turn: &TurnId| [("started", Some(turn.clone())), ("ended", Some(turn.clone()))];
        for listed in ["run before", "waiting", "not shown"] {
            for how in [TurnEnd::Failed, TurnEnd::Cut] {
                let what = format!("{listed}, {how:?}");
                let (mut merge, who, _) = if listed == "run before" { run_again(Some(&first)) } else { setup() };
                who.turns.lock().unwrap().insert("m1".into(), first.clone());
                if listed == "waiting" {
                    merge.transcript(&user("m1", "hello", None), 4, &who);
                }
                merge.note_waiting_turn("m1", Some(second.clone()), &who);
                who.turns.lock().unwrap().insert("m1".into(), second.clone());
                merge.take();
                let failed = how == TurnEnd::Failed;
                assert_eq!(merge.never_began("m1", "it did not start", how, 5, &who, Some(first.clone())), failed, "{what}");
                let batch = merge.take();
                assert_eq!(batch.is_none(), !failed, "{what}: a cut says nothing at all, nor shows the message");
                assert!(batch.as_ref().is_none_or(|batch| batch.answered.is_empty()), "{what}: the newer's to answer");
                assert_eq!(marks_turn(batch), if failed { both(&first).to_vec() } else { vec![] }, "{what}");
                assert_eq!(names_waiting(&merge), (Some(&second), Some("m1")), "{what}");
                assert_eq!(merge.state().yet_to_begin, ["m1"], "{what}");
                if listed == "not shown" && !failed {
                    // Its run there is what shows it, and then answers it.
                    merge.transcript(&user("m1", "hello", None), 6, &who);
                }
                speaks(&mut merge, &who);
                let at = merge.state().journal;
                merge.journal(at + 1, &done(), 21, &who);
                let batch = merge.take().unwrap();
                assert_eq!(batch.answered, ["m1"], "{what}");
                assert_eq!(marks_turn(Some(batch)), both(&second), "{what}");
                wakes_unnamed(&mut merge, &who, &what);
            }
        }
        // Behind a turn that is open: its end is the refused one's too, and
        // the newer still waits for its own.
        let [open, first, second] = record_turns();
        let (mut merge, who, _) = run_again(Some(&open));
        speaks(&mut merge, &who);
        merge.note_waiting_turn("m2", Some(first.clone()), &who);
        merge.note_waiting_turn("m2", Some(second.clone()), &who);
        assert!(!merge.never_began("m2", "refused", TurnEnd::Failed, 21, &who, Some(first.clone())));
        assert_eq!(merge.state().turn_id.as_ref(), Some(&first));
        assert_eq!((names_waiting(&merge), &merge.state().yet_to_begin[..]), ((Some(&second), Some("m2")), &["m2".to_owned()][..]));
        // Of the newer itself, it waits no more.
        assert!(!merge.never_began("m2", "refused", TurnEnd::Failed, 22, &who, Some(second.clone())));
        assert_eq!((names_waiting(&merge), merge.state().yet_to_begin.len()), ((None, None), 0));
    }

    /// A message asked for by a hub that names no turn, and let go before the
    /// engine had it, is answered by no turn begun after. Asked for since in a
    /// named one, it still waits for that.
    #[test]
    fn a_message_of_no_named_turn_let_go_is_answered_by_no_later_turn() {
        let [second] = record_turns();
        let (mut merge, who, _) = run_again(None);
        assert_eq!(merge.state().yet_to_begin, ["m1"], "the premise");
        merge.unnamed_turn_gone("m2");
        assert_eq!(merge.state().yet_to_begin, ["m1"], "another's");
        merge.unnamed_turn_gone("m1");
        assert!(merge.state().yet_to_begin.is_empty());
        speaks(&mut merge, &who);
        assert!(completes(&mut merge, &who).is_empty());

        let (mut merge, who, _) = run_again(None);
        merge.note_waiting_turn("m1", Some(second.clone()), &who);
        merge.unnamed_turn_gone("m1");
        assert_eq!(names_waiting(&merge), (Some(&second), Some("m1")));
        speaks(&mut merge, &who);
        assert_eq!(completes(&mut merge, &who), ["m1"]);
    }

    /// A message refused after its own turn was let go, or that was asked for
    /// in none, ends as that turn, or as one of no name: never as the one
    /// another message waits to begin, older or newer, shown yet or not, which
    /// begins after it as itself and answers its own message alone; nor as the
    /// one its own message was asked for in since.
    #[test]
    fn a_refusal_of_a_turn_let_go_or_not_named_takes_none_that_waits() {
        let [older, second, newer] = record_turns();
        for own in [None, Some(&older), Some(&newer)] {
            refused_beside_one_that_waits(own, &second);
        }
    }

    /// As the turn open runs on, the refusal of one let go names it nothing,
    /// though it is the newer, and ends nothing: it only waits no more.
    #[test]
    fn a_let_go_turns_refusal_never_names_the_turn_that_is_open() {
        let [first, second] = record_turns();
        let (mut merge, who, _) = run_again(Some(&first));
        speaks(&mut merge, &who);
        assert_eq!(marks_turn(merge.take()), [("started", Some(first.clone()))], "the premise");
        assert!(!merge.let_go_refused("m2", "refused", 21, &who, Some(second)));
        assert_eq!(merge.state().turn_id.as_ref(), Some(&first));
        assert_eq!(names_waiting(&merge), (None, None));
        assert_eq!(completes(&mut merge, &who), ["m1"]);
    }

    /// Nor does it let go of the turn its own message was asked for in since,
    /// whether it says the name of the one let go or none: that one still
    /// waits behind the open turn, and is the message's to begin.
    #[test]
    fn a_let_go_turns_refusal_behind_an_open_turn_leaves_its_messages_newer_one_waiting() {
        let [open, first, second] = record_turns();
        for own in [Some(&first), None] {
            for at_once in [true, false] {
                let what = format!("{own:?}, at once: {at_once}");
                let (mut merge, who, _) = run_again(Some(&open));
                speaks(&mut merge, &who);
                merge.note_waiting_turn("m2", Some(second.clone()), &who);
                if at_once {
                    merge.refused_behind("m2", own.cloned(), true);
                } else {
                    assert!(!merge.let_go_refused("m2", "refused", 21, &who, own.cloned()), "{what}");
                }
                assert_eq!(merge.state().turn_id.as_ref(), Some(&open), "{what}: the open one keeps its name");
                assert_eq!((names_waiting(&merge), &merge.state().yet_to_begin[..]), ((Some(&second), Some("m2")), &["m2".to_owned()][..]), "{what}");
                assert_eq!(completes(&mut merge, &who), ["m1"], "{what}");
                who.turns.lock().unwrap().insert("m2".into(), second.clone());
                merge.transcript(&user("m2", "next", Some("m1")), 22, &who);
                speaks(&mut merge, &who);
                assert_eq!(merge.state().turn_id.as_ref(), Some(&second), "{what}");
                assert_eq!(completes(&mut merge, &who), ["m2"], "{what}");
            }
        }
    }

    /// `m1`, whose turn `own` was let go, or that has none, is refused while
    /// `m2` waits to begin `second`, or it does so itself.
    fn refused_beside_one_that_waits(own: Option<&TurnId>, second: &TurnId) {
        let refused = |merge: &mut Merge, who: &Who, at: Millis| match own {
            Some(own) => merge.let_go_refused("m1", "refused", at, who, Some(own.clone())),
            None => merge.never_began("m1", "refused", TurnEnd::Failed, at, who, None),
        };
        let both = |turn: Option<&TurnId>| [("started", turn.cloned()), ("ended", turn.cloned())];
        let runs = |merge: &mut Merge, who: &Who, message: &str, what: &str| {
            speaks(merge, who);
            let at = merge.state().journal;
            merge.journal(at + 1, &done(), 21, who);
            let batch = merge.take().unwrap();
            assert_eq!(batch.answered, [message], "{what}");
            assert_eq!(marks_turn(Some(batch)), both(Some(second)), "{what}");
            assert_eq!(names_waiting(merge), (None, None), "{what}");
        };
        for (one_shown, two_shown) in [(false, false), (false, true), (true, false), (true, true)] {
            let what = format!("m1 of {own:?} before {second}, shown: {one_shown}, m2 shown: {two_shown}");
            let (mut merge, mut who, _) = setup();
            who.hub.push(("m2".into(), "next".into()));
            who.turns.lock().unwrap().insert("m2".into(), second.clone());
            let next = user("m2", "next", one_shown.then_some("m1"));
            if one_shown {
                merge.transcript(&user("m1", "hello", None), 1, &who);
            }
            merge.note_waiting_turn("m2", Some(second.clone()), &who);
            if two_shown {
                merge.transcript(&next, 2, &who);
            }
            merge.take();
            assert!(refused(&mut merge, &who, 3), "{what}");
            let batch = merge.take().unwrap();
            assert_eq!(batch.answered, ["m1"], "{what}");
            assert_eq!(marks_turn(Some(batch)), both(own), "{what}");
            assert_eq!(names_waiting(&merge), (Some(second), Some("m2")), "{what}");
            assert_eq!(merge.state().waiting, if two_shown { vec!["m2"] } else { vec![] }, "{what}");
            if !two_shown {
                merge.transcript(&next, 4, &who);
            }
            runs(&mut merge, &who, "m2", &what);
        }

        let (mut merge, who, _) = run_again(Some(second));
        assert!(refused(&mut merge, &who, 4));
        assert_eq!(marks_turn(merge.take()), both(own));
        assert_eq!(names_waiting(&merge), (Some(second), Some("m1")));
        runs(&mut merge, &who, "m1", "asked for since itself");
    }

    /// `m1`, shown and its first turn cut, is asked for again in `turn`.
    fn run_again(turn: Option<&TurnId>) -> (Merge, Who, ThreadId) {
        let (mut merge, mut who, thread) = setup();
        who.hub.extend([("m2".into(), "next".into()), ("m3".into(), "after".into())]);
        merge.transcript(&user("m1", "hello", None), 1, &who);
        merge.journal(1, &json!({ "type": "textDelta", "text": "one" }), 2, &who);
        merge.end_cut_turn(3);
        assert_eq!(merge.take().unwrap().answered, ["m1"], "the premise");
        merge.note_waiting_turn("m1", turn.cloned(), &who);
        (merge, who, thread)
    }

    /// The harness says something: a turn opens where none is.
    fn speaks(merge: &mut Merge, who: &Who) {
        let at = merge.state().journal;
        merge.journal(at + 1, &json!({ "type": "textDelta", "text": "on it" }), 20, who);
    }

    /// The turn open ends, completed: the messages it answered.
    fn completes(merge: &mut Merge, who: &Who) -> Vec<String> {
        let at = merge.state().journal;
        merge.journal(at + 1, &done(), 21, who);
        merge.take().unwrap().answered
    }

    /// `m2` and `m3` asked for in turns of their own, in that order, the list
    /// showing neither.
    fn two_queued(second: &TurnId, third: &TurnId) -> (Merge, Who, ThreadId) {
        let (mut merge, mut who, thread) = setup();
        who.hub.extend([("m2".into(), "next".into()), ("m3".into(), "after".into())]);
        who.turns.lock().unwrap().extend([("m2".to_owned(), second.clone()), ("m3".to_owned(), third.clone())]);
        merge.note_waiting_turn("m2", Some(second.clone()), &who);
        merge.note_waiting_turn("m3", Some(third.clone()), &who);
        (merge, who, thread)
    }

    /// `merge` as a node started again holds it, the list having shown what
    /// it had by then alone.
    fn taken_up_again(merge: &Merge, thread: &ThreadId) -> Merge {
        Merge { seen: merge.seen.clone(), ..reloaded(merge, thread) }
    }

    /// The list shows `id`, `m2` or `m3`.
    fn lists(merge: &mut Merge, who: &Who, id: &str) {
        let (text, prev) = if id == "m2" { ("next", None) } else { ("after", Some("m2")) };
        merge.transcript(&user(id, text, prev), 10, who);
    }

    /// The next turn's session starts.
    fn session(merge: &mut Merge, who: &Who) {
        let at = merge.state().journal;
        merge.journal(at + 1, &json!({ "type": "sessionStarted", "harness": "mock" }), 11, who);
    }

    /// The turn ends, completed: what it answered, and every mark since the
    /// last was taken.
    fn ended(merge: &mut Merge, who: &Who) -> (Vec<String>, Vec<(&'static str, Option<TurnId>)>) {
        let at = merge.state().journal;
        merge.journal(at + 1, &done(), 21, who);
        let batch = merge.take().unwrap();
        (batch.answered.clone(), marks_turn(Some(batch)))
    }

    fn both_of(turn: &TurnId) -> Vec<(&'static str, Option<TurnId>)> {
        vec![("started", Some(turn.clone())), ("ended", Some(turn.clone()))]
    }

    fn nothing_waits(merge: &Merge, what: &str) {
        let state = merge.state();
        assert_eq!(names_waiting(merge), (None, None), "{what}");
        assert!(state.waiting_before.is_empty() && state.yet_to_begin.is_empty() && state.waiting.is_empty(), "{what}");
    }

    /// Two messages queued, neither listed when the first's session starts:
    /// each is answered by its own turn, under its own name, the node started
    /// again at any point between or not.
    #[test]
    fn two_queued_messages_listed_in_their_own_turns_are_each_answered_under_their_own() {
        let [second, third] = record_turns();
        for restarted in ["never", "before the first", "in the first", "between"] {
            let (mut merge, who, thread) = two_queued(&second, &third);
            let again = |merge: &mut Merge, at: &str| {
                if restarted == at {
                    merge.take();
                    *merge = taken_up_again(merge, &thread);
                }
            };
            again(&mut merge, "before the first");
            session(&mut merge, &who);
            assert_eq!(merge.state().turn_id.as_ref(), Some(&second), "{restarted}: the oldest's");
            assert_eq!((names_waiting(&merge), &merge.state().yet_to_begin[..]), ((Some(&third), Some("m3")), &["m3".to_owned()][..]), "{restarted}");
            let started = marks_turn(merge.take());
            again(&mut merge, "in the first");
            lists(&mut merge, &who, "m2");
            lists(&mut merge, &who, "m3");
            let (answered, marks) = ended(&mut merge, &who);
            assert_eq!(answered, ["m2"], "{restarted}");
            assert_eq!([started, marks].concat(), both_of(&second), "{restarted}");
            assert_eq!(names_waiting(&merge), (Some(&third), Some("m3")), "{restarted}");
            again(&mut merge, "between");
            session(&mut merge, &who);
            assert_eq!(ended(&mut merge, &who), (vec!["m3".to_owned()], both_of(&third)), "{restarted}");
            nothing_waits(&merge, restarted);
            wakes_unnamed(&mut merge, &who, restarted);
        }
    }

    /// The same, the second listed only in its own turn, or the first ended
    /// before the list shows either (it may say nothing at all before that):
    /// no turn to begin has the ended one's name.
    #[test]
    fn a_queued_message_listed_late_never_takes_the_name_of_a_turn_that_ended() {
        let [second, third] = record_turns();
        for (starts, first_listed) in [(true, "in its turn"), (true, "after it"), (false, "after it")] {
            let what = format!("its session starts: {starts}, the first listed: {first_listed}");
            let (mut merge, who, _) = two_queued(&second, &third);
            if starts {
                session(&mut merge, &who);
            }
            if first_listed == "in its turn" {
                lists(&mut merge, &who, "m2");
            }
            let (answered, marks) = ended(&mut merge, &who);
            assert_eq!(answered, if first_listed == "in its turn" { vec!["m2"] } else { vec![] }, "{what}");
            assert_eq!(marks, both_of(&second), "{what}");
            if first_listed == "after it" {
                lists(&mut merge, &who, "m2");
            }
            assert_eq!(names_waiting(&merge), (Some(&third), Some("m3")), "{what}");
            assert!(merge.state().waiting_before.is_empty(), "{what}: the ended turn's name is no one's");
            session(&mut merge, &who);
            assert_eq!(merge.state().turn_id.as_ref(), Some(&third), "{what}");
            lists(&mut merge, &who, "m3");
            let (answered, marks) = ended(&mut merge, &who);
            assert!(answered.contains(&"m3".to_owned()), "{what}");
            assert_eq!(marks, both_of(&third), "{what}");
            nothing_waits(&merge, &what);
        }
    }

    /// The first listed only in the second's turn is that turn's to answer,
    /// and the turn ends by its own name without the second's message, which
    /// the list shows later: the turn after answers that one.
    ///
    /// Shown while the second's turn is open, which has the first's to begin
    /// it, the second's waits by that same name, so the turn after is marked
    /// with it once more. Shown once that turn is over, it waits by none.
    #[test]
    fn a_queued_message_listed_in_the_next_ones_turn_leaves_that_ones_own_for_the_turn_after() {
        let [second, third] = record_turns();
        for (starts, second_listed) in [(true, "in its turn"), (true, "after it"), (false, "in its turn"), (false, "after it")] {
            let what = format!("its session starts: {starts}, the second listed: {second_listed}");
            let (mut merge, who, _) = two_queued(&second, &third);
            if starts {
                session(&mut merge, &who);
            }
            assert_eq!(ended(&mut merge, &who), (vec![], both_of(&second)), "{what}");
            session(&mut merge, &who);
            lists(&mut merge, &who, "m2");
            assert_eq!(merge.state().turn_id.as_ref(), Some(&third), "{what}");
            assert_eq!(merge.state().in_turn, ["m2"], "{what}");
            nothing_waits(&merge, &what);
            if second_listed == "in its turn" {
                lists(&mut merge, &who, "m3");
            }
            assert_eq!(ended(&mut merge, &who), (vec!["m2".to_owned()], both_of(&third)), "{what}");
            if second_listed == "after it" {
                lists(&mut merge, &who, "m3");
            }
            let (name, marks) = if second_listed == "in its turn" { ((Some(&third), Some("m3")), both_of(&third)) } else { ((None, None), vec![("started", None), ("ended", None)]) };
            assert_eq!(names_waiting(&merge), name, "{what}");
            assert_eq!(merge.state().waiting, ["m3"], "{what}");
            assert!(merge.state().waiting_before.is_empty() && merge.state().yet_to_begin.is_empty(), "{what}");
            session(&mut merge, &who);
            assert_eq!(ended(&mut merge, &who), (vec!["m3".to_owned()], marks), "{what}");
            nothing_waits(&merge, &what);
            wakes_unnamed(&mut merge, &who, &what);
        }
    }

    /// The node started again once the first's turn ended and before the list
    /// shows its message: it still knows that turn is over, so the next to
    /// begin is the second's, and ends as it, whether the list shows the
    /// second's message in that turn or only after.
    #[test]
    fn a_node_started_again_never_gives_a_message_listed_late_its_ended_turns_name() {
        let [second, third] = record_turns();
        for (starts, second_listed) in [(true, "in its turn"), (true, "after it"), (false, "in its turn"), (false, "after it")] {
            let what = format!("its session starts: {starts}, the second listed: {second_listed}");
            let (mut merge, who, thread) = two_queued(&second, &third);
            if starts {
                session(&mut merge, &who);
            }
            assert_eq!(ended(&mut merge, &who), (vec![], both_of(&second)), "{what}");
            let mut merge = taken_up_again(&merge, &thread);
            assert_eq!(merge.state().ended_turn.as_ref(), Some(&second), "{what}");
            lists(&mut merge, &who, "m2");
            assert_eq!(names_waiting(&merge), (Some(&third), Some("m3")), "{what}");
            assert!(merge.state().waiting_before.is_empty(), "{what}: the ended turn's name is no one's");
            session(&mut merge, &who);
            assert_eq!(merge.state().turn_id.as_ref(), Some(&third), "{what}");
            if second_listed == "in its turn" {
                lists(&mut merge, &who, "m3");
            }
            let (answered, marks) = ended(&mut merge, &who);
            assert_eq!(answered, if second_listed == "in its turn" { vec!["m2", "m3"] } else { vec!["m2"] }, "{what}");
            assert_eq!(marks, both_of(&third), "{what}");
            if second_listed == "in its turn" {
                nothing_waits(&merge, &what);
                wakes_unnamed(&mut merge, &who, &what);
            }
        }
        // A state from before reads as none ended, and none is written until
        // one has.
        let old: MergeState = serde_json::from_str(r#"{"seq":4,"block":2,"journal":3,"turn_open":false}"#).unwrap();
        assert_eq!((old.seq, old.ended_turn), (4, None));
        assert!(!serde_json::to_string(&MergeState::default()).unwrap().contains("ended_turn"));
    }

    /// The agent takes the second into the first's turn: one end for both, as
    /// the newer's, and nothing waits.
    #[test]
    fn a_queued_message_taken_into_the_first_ones_turn_ends_it_as_its_own() {
        let [second, third] = record_turns();
        for listed in ["before", "after", "over"] {
            let (mut merge, who, _) = two_queued(&second, &third);
            session(&mut merge, &who);
            lists(&mut merge, &who, "m2");
            if listed == "before" {
                lists(&mut merge, &who, "m3");
            }
            let at = merge.state().journal;
            merge.journal(at + 1, &json!({ "type": "steered", "messageId": "m3" }), 12, &who);
            nothing_waits(&merge, listed);
            if listed == "after" {
                lists(&mut merge, &who, "m3");
            }
            let at = merge.state().journal;
            merge.journal(at + 1, &done(), 21, &who);
            if listed == "over" {
                lists(&mut merge, &who, "m3");
            }
            let batch = merge.take().unwrap();
            assert_eq!(batch.answered, ["m2", "m3"], "{listed}");
            assert_eq!(marks_turn(Some(batch)), [("started", Some(second.clone())), ("ended", Some(third.clone()))], "{listed}");
            nothing_waits(&merge, listed);
            wakes_unnamed(&mut merge, &who, listed);
        }
    }

    /// Both listed before the session starts are one turn's, the newer's, a
    /// restart between or not.
    #[test]
    fn queued_messages_listed_before_the_session_are_one_turns() {
        let [second, third] = record_turns();
        for restarted in [false, true] {
            let what = format!("restarted: {restarted}");
            let (mut merge, who, thread) = two_queued(&second, &third);
            lists(&mut merge, &who, "m2");
            lists(&mut merge, &who, "m3");
            if restarted {
                merge.take();
                merge = taken_up_again(&merge, &thread);
            }
            session(&mut merge, &who);
            nothing_waits(&merge, &what);
            assert_eq!(ended(&mut merge, &who), (vec!["m2".to_owned(), "m3".to_owned()], both_of(&third)), "{what}");
            nothing_waits(&merge, &what);
            wakes_unnamed(&mut merge, &who, &what);
        }
    }

    /// Only the first listed before the session starts, the turn is its own
    /// and the second waits on, a restart between or not.
    #[test]
    fn a_queued_message_not_listed_before_the_session_waits_for_its_own_turn() {
        let [second, third] = record_turns();
        for restarted in [false, true] {
            let what = format!("restarted: {restarted}");
            let (mut merge, who, thread) = two_queued(&second, &third);
            lists(&mut merge, &who, "m2");
            if restarted {
                merge.take();
                merge = taken_up_again(&merge, &thread);
            }
            session(&mut merge, &who);
            lists(&mut merge, &who, "m3");
            assert_eq!(ended(&mut merge, &who), (vec!["m2".to_owned()], both_of(&second)), "{what}");
            session(&mut merge, &who);
            assert_eq!(ended(&mut merge, &who), (vec!["m3".to_owned()], both_of(&third)), "{what}");
            nothing_waits(&merge, &what);
            wakes_unnamed(&mut merge, &who, &what);
        }
    }

    /// One of the two let go or refused before either begins, the other's
    /// turn is the next, by its own name, a restart between or not.
    #[test]
    fn a_queued_message_let_go_leaves_the_other_its_own_name() {
        let [second, third] = record_turns();
        for (gone, left) in [("m2", "m3"), ("m3", "m2")] {
            let turn = |id: &str| if id == "m2" { &second } else { &third };
            for how in ["let go", "refused", "refused behind", "cut"] {
                for restarted in [false, true] {
                    let what = format!("{gone} {how}, restarted: {restarted}");
                    let (mut merge, who, thread) = two_queued(&second, &third);
                    if restarted {
                        merge = taken_up_again(&merge, &thread);
                    }
                    let named = Some(turn(gone).clone());
                    match how {
                        "let go" => merge.turn_gone(gone, turn(gone)),
                        "refused" => assert!(merge.never_began(gone, "refused", TurnEnd::Failed, 5, &who, named), "{what}"),
                        "cut" => assert!(merge.cut_unbegun(gone, "the node stopped first", 5, &who, named, |message| message == left), "{what}"),
                        // Its turn was over before: no other ends for it.
                        _ => {
                            merge.turn_gone(gone, turn(gone));
                            merge.refused_behind(gone, named, true);
                        }
                    }
                    if matches!(how, "refused" | "cut") {
                        let batch = merge.take().unwrap();
                        assert_eq!(batch.answered, [gone], "{what}");
                        assert_eq!(marks_turn(Some(batch)), both_of(turn(gone)), "{what}");
                    }
                    assert_eq!((names_waiting(&merge), &merge.state().yet_to_begin[..]), ((Some(turn(left)), Some(left)), &[left.to_owned()][..]), "{what}");
                    assert!(merge.state().waiting_before.is_empty(), "{what}");
                    merge.take();
                    session(&mut merge, &who);
                    lists(&mut merge, &who, left);
                    assert_eq!(ended(&mut merge, &who), (vec![left.to_owned()], both_of(turn(left))), "{what}");
                    nothing_waits(&merge, &what);
                    wakes_unnamed(&mut merge, &who, &what);
                }
            }
        }
        // Behind the first's turn, the second refused has no end but that one's.
        let (mut merge, who, _) = two_queued(&second, &third);
        session(&mut merge, &who);
        lists(&mut merge, &who, "m2");
        merge.refused_behind("m3", Some(third.clone()), false);
        nothing_waits(&merge, "refused behind the open turn");
        assert_eq!(ended(&mut merge, &who), (vec!["m2".to_owned()], vec![("started", Some(second.clone())), ("ended", Some(third.clone()))]));
    }

    /// A stop that is over with no end, then two queued: what the stop left
    /// is the first's turn to take up, never the second's, nor its name.
    #[test]
    fn two_queued_after_a_stop_with_no_end_each_keep_their_own_turn() {
        let [first, second, third] = record_turns();
        for listed in [true, false] {
            let what = format!("the stopped one's message listed: {listed}");
            let (mut merge, mut who, _) = setup();
            who.hub.extend([("m2".into(), "next".into()), ("m3".into(), "after".into())]);
            who.turns.lock().unwrap().extend([("m1".to_owned(), first.clone()), ("m2".to_owned(), second.clone()), ("m3".to_owned(), third.clone())]);
            merge.note_waiting_turn("m1", Some(first.clone()), &who);
            if listed {
                merge.transcript(&user("m1", "hello", None), 1, &who);
            }
            who.stop.store(true, std::sync::atomic::Ordering::Release);
            who.stop_over.store(true, std::sync::atomic::Ordering::Release);
            for (message, turn) in [("m2", &second), ("m3", &third)] {
                who.since.lock().unwrap().push(message.to_owned());
                merge.note_waiting_turn(message, Some(turn.clone()), &who);
            }
            session(&mut merge, &who);
            lists(&mut merge, &who, "m2");
            lists(&mut merge, &who, "m3");
            let (answered, marks) = ended(&mut merge, &who);
            assert_eq!(answered, if listed { vec!["m1", "m2"] } else { vec!["m2"] }, "{what}");
            assert_eq!(marks, both_of(&second), "{what}");
            session(&mut merge, &who);
            assert_eq!(ended(&mut merge, &who), (vec!["m3".to_owned()], both_of(&third)), "{what}");
            nothing_waits(&merge, &what);
        }
    }

    /// What a node from before kept, one name alone, is read as it was: that
    /// name is the next turn's. With nothing else waiting by name, what is
    /// kept reads the same to that node.
    #[test]
    fn a_kept_state_with_one_waiting_name_alone_still_begins_by_it() {
        let [second, third] = record_turns();
        let (merge, who, thread) = two_queued(&second, &third);
        let mut kept = serde_json::to_value(merge.state()).unwrap();
        kept.as_object_mut().unwrap().remove("waiting_before");
        kept["yet_to_begin"] = json!(["m3"]);
        let state: MergeState = serde_json::from_value(kept.clone()).unwrap();
        assert_eq!(serde_json::to_value(&state).unwrap(), kept, "left out when empty");
        let mut merge = Merge::new(thread, None, state, HashSet::new());
        assert_eq!(names_waiting(&merge), (Some(&third), Some("m3")));
        session(&mut merge, &who);
        lists(&mut merge, &who, "m3");
        assert_eq!(ended(&mut merge, &who), (vec!["m3".to_owned()], both_of(&third)));
        nothing_waits(&merge, "read from before");
    }

    /// A message run again is not shown a second time, and the turn that runs
    /// it answers it all the same, once: asked for in a turn of the record's
    /// or in none, the node started again before it begins or while it runs,
    /// and however it ends. One that comes meanwhile is for the turn after.
    #[test]
    fn a_message_run_again_is_answered_by_the_turn_that_runs_it() {
        let [second] = record_turns();
        for named in [true, false] {
            for restarted in ["never", "before it", "during it"] {
                for ends in ["done", "failed", "cut", "failed as it starts"] {
                    let what = format!("named: {named}, restarted {restarted}, {ends}");
                    let (mut merge, who, thread) = run_again(named.then_some(&second));
                    if restarted == "before it" {
                        merge = reloaded(&merge, &thread);
                    }
                    if ends != "failed as it starts" {
                        speaks(&mut merge, &who);
                        assert_eq!((&merge.state().in_turn[..], merge.state().turn_has_opener), (&["m1".to_owned()][..], true), "{what}");
                    }
                    if restarted == "during it" {
                        merge = reloaded(&merge, &thread);
                    }
                    if ends == "done" {
                        merge.transcript(&user("m3", "after", Some("m1")), 5, &who);
                        assert_eq!(merge.state().waiting, ["m3"], "{what}: the next turn's");
                    }
                    let at = merge.state().journal;
                    match ends {
                        "done" => merge.journal(at + 1, &done(), 6, &who),
                        "cut" => merge.end_cut_turn(6),
                        _ => merge.journal(at + 1, &json!({ "type": "done", "status": "failed", "error": "no" }), 6, &who),
                    }
                    let batch = merge.take().unwrap();
                    assert_eq!(batch.answered, ["m1"], "{what}");
                    assert_eq!(batch.turn_end == Some(TurnEnd::Cut), ends == "cut", "{what}: a cut one is run again");
                    assert!(merge.state().yet_to_begin.is_empty(), "{what}");
                    speaks(&mut merge, &who);
                    assert_eq!(completes(&mut merge, &who), if ends == "done" { vec!["m3"] } else { vec![] }, "{what}: once");
                }
            }
        }
    }

    /// The turns that began, by the pieces taken: whether a person waits on
    /// each, and the record's turn it is.
    fn begun(merge: &mut Merge) -> Vec<(bool, Option<TurnId>)> {
        let pieces = merge.take().map(|batch| batch.pieces).unwrap_or_default();
        pieces.into_iter().filter_map(|piece| match piece.turn? {
            TurnMark::Started { member, turn_id, .. } => Some((member, turn_id)),
            _ => None,
        }).collect()
    }

    /// `id`, shown, then cut before its turn began: that is read before it is
    /// asked for again. `who` knows the thread's other messages: `sm2` a
    /// member's, `m2` another thread's.
    fn cut_first(id: &str) -> (Merge, Who, ThreadId) {
        let (mut merge, mut who, thread) = setup();
        who.hub.extend([(id.into(), "hello".into()), ("sm2".into(), "next".into()), ("m2".into(), "next".into())]);
        merge.transcript(&user(id, "hello", None), 1, &who);
        assert!(merge.cut_unbegun(id, "the node stopped first", 2, &who, None, |_| false));
        assert_eq!(begun(&mut merge), [(id.starts_with("sm"), None)], "the premise");
        assert!(!merge.state().waiting_member, "taken by the turn cut");
        (merge, who, thread)
    }

    /// A message cut, then asked for again, is not shown a second time: the
    /// turn that runs it says a person waits on it where a member sent it, in
    /// a turn of the record's or in none, and after a restart too. The next
    /// says so no more.
    #[test]
    fn a_members_message_asked_for_again_after_its_cut_begins_a_members_turn() {
        let [second] = record_turns();
        for (id, member) in [("sm1", true), ("m1", false)] {
            for turn in [Some(&second), None] {
                for restarted in [false, true] {
                    let what = format!("{id}, {turn:?}, restarted: {restarted}");
                    let (mut merge, who, thread) = cut_first(id);
                    merge.note_waiting_turn(id, turn.cloned(), &who);
                    if restarted {
                        merge = reloaded(&merge, &thread);
                    }
                    speaks(&mut merge, &who);
                    assert_eq!(begun(&mut merge), [(member, turn.cloned())], "{what}");
                    assert_eq!(completes(&mut merge, &who), [id], "{what}");
                    speaks(&mut merge, &who);
                    assert_eq!(begun(&mut merge), [(false, None)], "{what}: the harness's own");
                }
            }
        }
        assert!(!serde_json::to_string(&MergeState::default()).unwrap().contains("yet_to_begin"));
    }

    /// Asked for again though the turn open has it, or one that ran it is
    /// over, a member's message is not run again: the turn after is not a
    /// member's for it. Nor is it once its turn is let go.
    #[test]
    fn a_members_message_that_is_not_run_again_leaves_no_word_for_the_next_turn() {
        let [second] = record_turns();
        for how in ["in the turn open", "ran", "let go", "let go unnamed", "refused"] {
            let (mut merge, who, _) = cut_first("sm1");
            if matches!(how, "in the turn open" | "ran") {
                merge.note_waiting_turn("sm1", None, &who);
                speaks(&mut merge, &who);
                if how == "ran" {
                    completes(&mut merge, &who);
                }
                merge.note_waiting_turn("sm1", Some(second.clone()), &who);
                if how == "in the turn open" {
                    completes(&mut merge, &who);
                }
            } else {
                let turn = (how != "let go unnamed").then_some(&second);
                merge.note_waiting_turn("sm1", turn.cloned(), &who);
                match how {
                    "let go" => merge.turn_gone("sm1", &second),
                    "let go unnamed" => merge.unnamed_turn_gone("sm1"),
                    _ => assert!(merge.never_began("sm1", "refused", TurnEnd::Failed, 5, &who, turn.cloned())),
                }
            }
            assert!(!merge.state().waiting_member && merge.state().yet_to_begin_members.is_empty(), "{how}");
            merge.take();
            speaks(&mut merge, &who);
            assert!(matches!(begun(&mut merge)[..], [(false, _)]), "{how}");
        }
    }

    /// A member's message asked for again waits on while the turn of another
    /// ends by itself, cut, refused, or answered already: that end is not a
    /// member's turn's, and the member's own still says a person waits.
    #[test]
    fn a_siblings_end_leaves_a_members_message_asked_for_again_a_members() {
        let [second, third] = record_turns();
        for named in [true, false] {
            for how in ["cut", "refused", "refused, let go", "answered already", "cut already"] {
                let what = format!("{how}, named: {named}");
                let (mut merge, who, _) = cut_first("sm1");
                merge.note_waiting_turn("m2", Some(second.clone()), &who);
                merge.transcript(&user("m2", "next", Some("sm1")), 3, &who);
                merge.note_waiting_turn("sm1", named.then(|| third.clone()), &who);
                merge.take();
                let turn = Some(second.clone());
                assert!(match how {
                    "cut" => merge.cut_unbegun("m2", "the node stopped first", 5, &who, turn, |message| message == "sm1"),
                    "refused" => merge.never_began("m2", "refused", TurnEnd::Failed, 5, &who, turn),
                    "refused, let go" => merge.let_go_refused("m2", "refused", 5, &who, turn),
                    "answered already" => merge.answered_already("m2", 5, turn),
                    _ => merge.cut_already("m2", "cut", 5, turn),
                }, "{what}");
                assert_eq!(begun(&mut merge).into_iter().map(|(member, _)| member).collect::<Vec<_>>(), [false], "{what}: the sibling's");
                assert_eq!((&merge.state().yet_to_begin[..], &merge.state().yet_to_begin_members[..]), (&["sm1".to_owned()][..], &["sm1".to_owned()][..]), "{what}");
                speaks(&mut merge, &who);
                assert_eq!(begun(&mut merge).into_iter().map(|(member, _)| member).collect::<Vec<_>>(), [true], "{what}: the member's");
                assert_eq!(completes(&mut merge, &who), ["sm1"], "{what}");
            }
        }
    }

    /// A message the list has not shown is no turn's until it does, though
    /// its turn begins first: answered once, by the turn it is shown in, and
    /// by none that ended before it came.
    #[test]
    fn a_message_not_shown_yet_is_answered_by_no_turn_that_begins_before_it() {
        let [first] = record_turns();
        for shown in ["before", "in it", "after"] {
            let (mut merge, who, _) = setup();
            merge.note_waiting_turn("m1", Some(first.clone()), &who);
            let show = |merge: &mut Merge| merge.transcript(&user("m1", "hello", None), 2, &who);
            if shown == "before" {
                show(&mut merge);
            }
            speaks(&mut merge, &who);
            let had = shown == "before";
            assert_eq!((merge.state().in_turn.len(), merge.state().turn_has_opener), (usize::from(had), had), "{shown}");
            if shown == "in it" {
                show(&mut merge);
            }
            assert_eq!(completes(&mut merge, &who), if shown == "after" { vec![] } else { vec!["m1"] }, "{shown}");
        }
    }

    /// Another message is asked for before one run again begins: whether the
    /// list shows it before the turn, in it, or it was never said to wait,
    /// the turn that begins answers both, and neither is left open.
    #[test]
    fn a_message_run_again_behind_another_asked_for_since_is_still_answered() {
        let [second, third] = record_turns();
        for named in [true, false] {
            for (said, shown_first) in [(true, true), (true, false), (false, true)] {
                let what = format!("named: {named}, said to wait: {said}, shown first: {shown_first}");
                let (mut merge, who, _) = run_again(named.then_some(&second));
                if named {
                    who.turns.lock().unwrap().insert("m2".into(), third.clone());
                }
                if said {
                    merge.note_waiting_turn("m2", named.then(|| third.clone()), &who);
                }
                let show = |merge: &mut Merge| merge.transcript(&user("m2", "next", Some("m1")), 4, &who);
                if shown_first {
                    show(&mut merge);
                }
                speaks(&mut merge, &who);
                if !shown_first {
                    show(&mut merge);
                }
                let mut answered = completes(&mut merge, &who);
                answered.sort();
                assert_eq!(answered, ["m1", "m2"], "{what}");
                assert_eq!(names_waiting(&merge), (None, None), "{what}");
                wakes_unnamed(&mut merge, &who, &what);
            }
        }
    }

    /// One run again that the agent takes into a turn begun by itself is that
    /// turn's, as one just shown is. Asked for in another turn meanwhile and
    /// not taken, it waits on for its own run, which answers it.
    #[test]
    fn a_message_run_again_is_answered_by_the_open_turn_only_once_taken_into_it() {
        let [second, third] = record_turns();
        for taken in [true, false] {
            let (mut merge, who, _) = run_again(None);
            merge.turn_gone("m1", &second);
            speaks(&mut merge, &who);
            assert!(merge.state().in_turn.is_empty() && !merge.state().turn_has_opener, "the premise: begun by itself");
            merge.note_waiting_turn("m1", Some(second.clone()), &who);
            if taken {
                let at = merge.state().journal;
                merge.journal(at + 1, &json!({ "type": "steered", "messageId": "m1" }), 5, &who);
                assert!(merge.state().turn_has_opener);
            } else {
                assert!(!merge.turn_now("m1", Some(&second), third.clone()));
            }
            assert_eq!(completes(&mut merge, &who), if taken { vec!["m1"] } else { vec![] }, "taken: {taken}");
            speaks(&mut merge, &who);
            assert_eq!(completes(&mut merge, &who), if taken { vec![] } else { vec!["m1"] }, "taken: {taken}, by its own run");
        }
    }

    /// One let go before it begins, by its name or once another's took its
    /// place, or refused behind an open turn, is answered by no later turn.
    #[test]
    fn a_message_run_again_and_let_go_is_answered_by_no_later_turn() {
        let [second, third] = record_turns();
        for gone in ["by its name", "behind another's", "refused"] {
            let (mut merge, who, _) = run_again(Some(&second));
            match gone {
                "by its name" => merge.turn_gone("m1", &second),
                "refused" => merge.refused_behind("m1", None, false),
                _ => {
                    merge.note_waiting_turn("m2", Some(third.clone()), &who);
                    merge.turn_gone("m1", &second);
                    assert_eq!(names_waiting(&merge), (Some(&third), Some("m2")));
                }
            }
            speaks(&mut merge, &who);
            assert!(!merge.state().turn_has_opener, "{gone}");
            assert!(completes(&mut merge, &who).is_empty(), "{gone}");
        }
        // Not where it was asked for since in a newer turn.
        let (mut merge, who, _) = run_again(Some(&second));
        merge.note_waiting_turn("m1", Some(third), &who);
        merge.turn_gone("m1", &second);
        speaks(&mut merge, &who);
        assert_eq!(completes(&mut merge, &who), ["m1"]);
    }

    /// The hub names a message's turn anew while it runs, or as it ends, and
    /// nothing is run again: a turn the harness then begins by itself and is
    /// cut in is not its, or it would be marked to run twice.
    #[test]
    fn a_message_that_ran_is_not_taken_up_by_a_turn_begun_after_it() {
        let [second] = record_turns();
        for over in [false, true] {
            let (mut merge, who, _) = setup();
            merge.transcript(&user("m1", "hello", None), 1, &who);
            speaks(&mut merge, &who);
            if over {
                assert_eq!(completes(&mut merge, &who), ["m1"]);
            }
            merge.note_waiting_turn("m1", Some(second.clone()), &who);
            if !over {
                assert_eq!(completes(&mut merge, &who), ["m1"]);
            }
            speaks(&mut merge, &who);
            merge.end_cut_turn(9);
            let batch = merge.take().unwrap();
            assert_eq!((batch.turn_end, batch.answered.len()), (Some(TurnEnd::Cut), 0), "over: {over}");
        }
    }

    /// The end of a turn that never ran is its own message's alone: refused,
    /// or answered already, it leaves another run again its own turn. A
    /// refused one is answered once, and again when it is next run.
    #[test]
    fn the_end_of_a_turn_that_never_ran_answers_no_other_message_run_again() {
        let [second, third, fourth] = record_turns();
        for refused in [true, false] {
            let (mut merge, who, _) = run_again(Some(&second));
            merge.transcript(&user("m2", "next", Some("m1")), 4, &who);
            // Both cut before they began, and asked for again.
            assert!(merge.never_began("m2", "the node stopped first", TurnEnd::Cut, 5, &who, None));
            let mut answered = merge.take().unwrap().answered;
            answered.sort();
            assert_eq!(answered, ["m1", "m2"], "one end for both");
            merge.note_waiting_turn("m1", Some(second.clone()), &who);
            merge.note_waiting_turn("m2", Some(third.clone()), &who);
            if refused {
                assert!(merge.never_began("m1", "refused", TurnEnd::Failed, 6, &who, Some(second.clone())));
                assert_eq!(merge.take().unwrap().answered, ["m1"]);
            } else {
                assert!(merge.answered_already("m3", 6, None));
                assert!(merge.take().unwrap().answered.is_empty());
            }
            speaks(&mut merge, &who);
            assert_eq!(completes(&mut merge, &who), if refused { vec!["m2"] } else { vec!["m1", "m2"] }, "refused: {refused}");
            if refused {
                merge.note_waiting_turn("m1", Some(fourth.clone()), &who);
                assert!(merge.never_began("m1", "refused", TurnEnd::Failed, 30, &who, Some(fourth.clone())));
                assert_eq!(merge.take().unwrap().answered, ["m1"]);
                merge.note_waiting_turn("m1", Some(fourth.clone()), &who);
                speaks(&mut merge, &who);
                assert_eq!(completes(&mut merge, &who), ["m1"], "run again after a refusal");
            }
        }
    }

    /// P0 (grant-feedback misattribution): a turn says the leased grant its
    /// process was started on, at its start and at its end, whatever the
    /// node binds meanwhile (another thread's process on a newer lease); a
    /// restart of the node while it is open keeps it; the next turn opens on
    /// what its process runs on then. Never a raw token.
    #[test]
    fn a_turn_says_the_grant_its_process_ran_on_at_its_start_and_end() {
        use pill_proto::wire::TurnGrant;
        let a = TurnGrant { account: "pill-router:ag-a".into(), token_digest: TurnGrant::token_digest_of("tok-a"), auth_rejected: false };
        let b = TurnGrant { account: "pill-router:ag-b".into(), token_digest: TurnGrant::token_digest_of("tok-b"), auth_rejected: false };
        let (mut merge, who, thread) = setup();
        *who.grant.lock().unwrap() = Some(a.clone());
        merge.journal(1, &json!({ "type": "textDelta", "text": "on a" }), 1, &who);
        assert_eq!(marks_grant(&merge.take().unwrap()), vec![("started".to_owned(), Some(a.clone()))]);
        // The node rotates to b meanwhile: the open turn still ran on a.
        *who.grant.lock().unwrap() = Some(b.clone());
        merge.journal(2, &json!({ "type": "textDelta", "text": " still a" }), 2, &who);
        // The node restarts while it is open: what it ran on is kept.
        let kept: MergeState = serde_json::from_str(&serde_json::to_string(merge.state()).unwrap()).unwrap();
        assert_eq!(kept.turn_grant, Some(a.clone()));
        let mut merge = Merge::new(thread, None, kept, HashSet::new());
        merge.journal(3, &json!({ "type": "done", "status": "failed", "error": "429 RESOURCE_EXHAUSTED: resets in 2 hours, 32 minutes" }), 3, &who);
        let batch = merge.take().unwrap();
        assert_eq!(marks_grant(&batch), vec![("ended".to_owned(), Some(a.clone()))]);
        assert_eq!(merge.state().turn_grant, None, "let go as the turn ends");
        let wire = serde_json::to_string(&batch.pieces).unwrap();
        assert!(!wire.contains("tok-a") && !wire.contains("tok-b"), "never a raw token: {wire}");
        // The next turn opens on what its process runs on now.
        merge.journal(4, &json!({ "type": "textDelta", "text": "on b" }), 4, &who);
        merge.journal(5, &json!({ "type": "done", "status": "completed" }), 5, &who);
        assert_eq!(marks_grant(&merge.take().unwrap()), vec![("started".to_owned(), Some(b.clone())), ("ended".to_owned(), Some(b))]);
        // On no lease: none said, and none on the wire.
        *who.grant.lock().unwrap() = None;
        merge.journal(6, &json!({ "type": "textDelta", "text": "own" }), 6, &who);
        merge.journal(7, &json!({ "type": "done", "status": "completed" }), 7, &who);
        let batch = merge.take().unwrap();
        assert_eq!(marks_grant(&batch), vec![("started".to_owned(), None), ("ended".to_owned(), None)]);
        assert!(!serde_json::to_string(&batch.pieces).unwrap().contains("grant"));
    }

    fn user(id: &str, text: &str, after: Option<&str>) -> Value {
        json!({ "upsert": [{ "after": after, "entry": { "id": id, "role": "user", "parts": [{ "kind": "text", "id": "t0", "text": text }] } }] })
    }

    fn kinds(pieces: &[EntryFrame]) -> Vec<String> {
        pieces
            .iter()
            .map(|p| match (&p.entry, &p.turn) {
                (Some(EntryBody::Message { text, .. }), _) => format!("message:{text}"),
                (Some(EntryBody::Text { text }), _) => format!("text:{text}{}", if p.open { "+" } else { "" }),
                (Some(EntryBody::Thinking { text }), _) => format!("thinking:{text}{}", if p.open { "+" } else { "" }),
                (Some(EntryBody::Action { label, state, .. }), _) => format!("action:{label}:{state:?}"),
                (Some(EntryBody::Helper { state, .. }), _) => format!("helper:{state:?}"),
                (Some(EntryBody::Ask { .. }), _) => {
                    let ask = p.ask.as_ref().expect("an ask carries what was asked");
                    format!("ask:{:?}:{:?}{}", ask.kind, ask.state, if p.open { "+" } else { "" })
                }
                (Some(EntryBody::Compaction { before, after, .. }), _) => format!("compaction:{before}>{after}"),
                (Some(EntryBody::Note { text, .. }), _) => format!("note:{text}"),
                (Some(EntryBody::Consult { consult_id, state, .. }), _) => format!("consult:{consult_id}:{state:?}{}", if p.open { "+" } else { "" }),
                (Some(EntryBody::PeerAsk { ask_id, state, .. }), _) => format!("peer_ask:{ask_id}:{state:?}{}", if p.open { "+" } else { "" }),
                (Some(EntryBody::PeerAnswer { ask_id, arrival, .. }), _) => format!("peer_answer:{ask_id}:{arrival:?}"),
                (_, Some(TurnMark::Started { .. })) => "started".into(),
                (_, Some(TurnMark::Ended { outcome, .. })) => format!("ended:{outcome:?}"),
                (None, None) if p.retract => "retract".into(),
                _ => "?".into(),
            })
            .collect()
    }

    /// #42815: an engine before the fix journaled a bare `done{interrupted}`
    /// as it retired a parked process. Unread when no follower ran, the
    /// follower of the next message read it after that message (the
    /// transcript first): with the message waiting it ended the message's
    /// turn before it began, a 0 ms turn cut off. `follow` passes such
    /// leading ends over first, with the list as it stood before the
    /// message ([`crate::threads::ends_no_turn`]): one clean turn. `pass`
    /// false is the follower as it was.
    fn follow_after_a_retire(leading: Vec<Value>, pass: bool) -> (Vec<String>, Option<u64>, usize) {
        let (mut merge, who, _) = setup();
        let mut replay: VecDeque<(u64, Value)> = leading.into_iter().enumerate().map(|(at, event)| (at as u64 + 1, event)).collect();
        let next = replay.len() as u64 + 1;
        replay.extend([
            (next, json!({ "type": "sessionStarted", "harness": "p", "model": "m" })),
            (next + 1, json!({ "type": "textDelta", "text": "hi back" })),
            (next + 2, json!({ "type": "done", "status": "completed" })),
        ]);
        let mut last = merge.state().journal;
        let mut passed = None;
        if pass && !merge.turn_open() && merge.state().waiting.is_empty() && merge.state().error.is_none() {
            passed = crate::engine::pass_over_leading(&mut replay, &mut last, crate::threads::ends_no_turn);
            if let Some(seq) = passed {
                merge.pass_journal(seq);
            }
        }
        let left = replay.len();
        merge.transcript(&json!({ "reset": [] }), 1, &who);
        merge.transcript(&user("m1", "hello", None), 2, &who);
        for (seq, event) in replay {
            merge.journal(seq, &event, 10 + seq as Millis, &who);
        }
        (kinds(&merge.take().unwrap().pieces), passed, left)
    }

    fn count(kinds: &[String], kind: &str) -> usize {
        kinds.iter().filter(|k| *k == kind).count()
    }

    /// #42815 M2: a cursor passed over is kept by the next batch alone,
    /// nothing else having come; passing over what was read already keeps
    /// nothing.
    #[test]
    fn a_journal_passed_over_is_kept_with_no_other_change() {
        let (mut merge, _, _) = setup();
        assert!(merge.take().is_none());
        merge.pass_journal(3);
        let batch = merge.take().expect("the advanced cursor is kept");
        let kept: MergeState = serde_json::from_str(&batch.state).unwrap();
        assert_eq!(kept.journal, 3);
        merge.pass_journal(2);
        merge.pass_journal(3);
        assert!(merge.take().is_none(), "never back, and nothing new to keep");
        assert_eq!(merge.state().journal, 3);
    }

    #[test]
    fn a_retired_processs_unread_end_is_passed_over_before_the_next_message() {
        let bare = || json!({ "type": "done", "status": "interrupted" });
        // The follower as it was: the phantom cut turn, then the real one.
        let (was, _, _) = follow_after_a_retire(vec![bare()], false);
        assert_eq!(count(&was, "ended:Interrupted"), 1, "the bug this guards: {was:?}");

        for leading in [
            vec![bare()],
            vec![json!({ "type": "done", "status": "interrupted", "error": "  " }), bare()],
            vec![json!({ "type": "done", "status": "interrupted", "error": null })],
        ] {
            let n = leading.len() as u64;
            let (kinds, passed, left) = follow_after_a_retire(leading, true);
            assert_eq!(passed, Some(n), "every leading bare end passed over: {kinds:?}");
            assert_eq!(left, 3, "up to the next turn's first event, never past it");
            assert_eq!(count(&kinds, "started"), 1, "one turn: {kinds:?}");
            assert_eq!(count(&kinds, "ended:Completed"), 1, "{kinds:?}");
            assert!(!kinds.iter().any(|k| k == "ended:Interrupted" || k == "ended:Failed"), "no phantom cut: {kinds:?}");
        }
    }

    /// #42815's bounds: an interrupted end that says why (an engine
    /// restart's), or a bare one behind anything else, is never passed over.
    #[test]
    fn an_end_that_says_why_or_follows_another_event_is_not_passed_over() {
        let restart = json!({ "type": "done", "status": "interrupted", "error": "Run interrupted by engine restart" });
        let (_, passed, left) = follow_after_a_retire(vec![restart.clone()], true);
        assert_eq!((passed, left), (None, 4), "the restart's end is read");
        for not_bare in [
            json!({ "type": "done", "status": "completed" }),
            json!({ "type": "done", "status": "errored", "error": "boom" }),
            json!({ "type": "error", "message": "boom" }),
            json!({ "type": "textDelta", "text": "a wake turn's words" }),
        ] {
            let (_, passed, left) =
                follow_after_a_retire(vec![not_bare.clone(), json!({ "type": "done", "status": "interrupted" })], true);
            assert_eq!((passed, left), (None, 5), "stops at {not_bare}");
        }
        assert!(!crate::threads::ends_no_turn(&restart));
        assert!(crate::threads::ends_no_turn(&json!({ "type": "done", "status": "interrupted" })));
    }

    #[test]
    fn a_turn_becomes_numbered_pieces_in_order_with_no_gap() {
        let (mut merge, who, _) = setup();
        merge.transcript(&json!({ "reset": [] }), 1, &who);
        merge.transcript(&user("m1", "the opening\n\nhello", None), 2, &who);
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "p", "model": "m" }), 3, &who);
        merge.journal(2, &json!({ "type": "reasoningDelta", "text": "hm" }), 4, &who);
        merge.journal(3, &json!({ "type": "textDelta", "text": "one " }), 5, &who);
        merge.journal(4, &json!({ "type": "textDelta", "text": "two" }), 6, &who);
        merge.flush_text();
        merge.journal(5, &json!({ "type": "textDelta", "text": " three" }), 7, &who);
        merge.journal(6, &json!({ "type": "toolCall", "id": "c1", "call": { "kind": "exec", "command": "ls\n-l" } }), 8, &who);
        merge.journal(7, &json!({ "type": "toolResult", "id": "c1", "isError": false, "output": "a\nb", "exitCode": 0 }), 9, &who);
        merge.journal(8, &json!({ "type": "textDelta", "text": "done" }), 10, &who);
        merge.journal(9, &json!({ "type": "done", "status": "completed" }), 11, &who);
        let batch = merge.take().unwrap();

        assert_eq!(
            kinds(&batch.pieces),
            [
                "message:hello",
                "started",
                "thinking:hm",
                "text:one two+",
                "text: three",
                "action:Listing files:Running",
                "action:Listed files:Done",
                "text:done",
                "ended:Completed"
            ]
        );
        let seqs: Vec<u64> = batch.pieces.iter().map(|p| p.seq).collect();
        assert_eq!(seqs, (1..=9).collect::<Vec<u64>>());
        // The two pieces of the reply share a block; the action's two share another.
        assert_eq!(batch.pieces[3].block, batch.pieces[4].block);
        assert_eq!(batch.pieces[5].block, batch.pieces[6].block);
        assert_ne!(batch.pieces[4].block, batch.pieces[5].block);
        // The whole of what the tool was given and returned rides beside the entry.
        assert_eq!(batch.pieces[5].detail.as_ref().unwrap().input.as_ref().unwrap()["command"], "ls\n-l");
        assert_eq!(batch.pieces[6].detail.as_ref().unwrap().output.as_deref(), Some("a\nb"));
        assert_eq!(batch.seen, ["m1"]);
        assert!(batch.turn_started && batch.turn_ended == Some(TurnOutcome::Completed));
        assert!(merge.take().is_none());
    }

    /// A turn's end says its prompt was persisted when the harness said so
    /// in that turn (`promptPersisted`), adding nothing to the list; the
    /// next turn starts not persisted; a subagent's word is never the
    /// chat's; and a word said before a turn that opens only at its end is
    /// still that turn's.
    #[test]
    fn a_persisted_prompt_rides_its_turns_end_alone() {
        let persisted = |batch: &Batch| -> Vec<bool> {
            batch.pieces.iter().filter_map(|p| match &p.turn {
                Some(TurnMark::Ended { prompt_persisted, .. }) => Some(*prompt_persisted),
                _ => None,
            }).collect()
        };
        let (mut merge, who, _) = setup();
        merge.transcript(&json!({ "reset": [] }), 1, &who);
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "antigravity", "model": "m" }), 2, &who);
        merge.journal(2, &json!({ "type": "promptPersisted" }), 3, &who);
        merge.journal(3, &json!({ "type": "done", "status": "errored", "error": "provider error" }), 4, &who);
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["started", "ended:Failed"], "nothing shown for it");
        assert_eq!(persisted(&batch), [true]);
        assert!(!merge.st.prompt_persisted, "taken by the end");
        // The next turn: not persisted unless said again.
        merge.journal(4, &json!({ "type": "sessionStarted", "harness": "antigravity", "model": "m" }), 5, &who);
        merge.journal(5, &json!({ "type": "done", "status": "errored", "error": "provider error" }), 6, &who);
        assert_eq!(persisted(&merge.take().unwrap()), [false]);
        // A subagent's is its own, never the chat's.
        merge.journal(6, &json!({ "type": "sessionStarted", "harness": "antigravity", "model": "m" }), 7, &who);
        merge.journal(7, &json!({ "type": "subagent", "parentToolUseId": "a1", "event": { "type": "promptPersisted" } }), 8, &who);
        merge.journal(8, &json!({ "type": "done", "status": "errored", "error": "provider error" }), 9, &who);
        assert_eq!(persisted(&merge.take().unwrap()), [false]);
        // A word left over past an end (no turn followed it) never reaches
        // a turn that opens with its own start.
        merge.journal(9, &json!({ "type": "promptPersisted" }), 10, &who);
        merge.journal(10, &json!({ "type": "sessionStarted", "harness": "antigravity", "model": "m" }), 11, &who);
        merge.journal(11, &json!({ "type": "done", "status": "completed" }), 12, &who);
        assert_eq!(persisted(&merge.take().unwrap()), [false]);
        // A turn with no start of its own, opened at its end: what was said
        // before its end is its own.
        merge.journal(12, &json!({ "type": "promptPersisted" }), 13, &who);
        merge.journal(13, &json!({ "type": "done", "status": "errored", "error": "provider error" }), 14, &who);
        assert_eq!(persisted(&merge.take().unwrap()), [true]);
        // Said, then a new session started (the engine's fresh attempt) that
        // failed: that session never had the prompt.
        merge.journal(14, &json!({ "type": "sessionStarted", "harness": "antigravity", "model": "m" }), 15, &who);
        merge.journal(15, &json!({ "type": "promptPersisted" }), 16, &who);
        merge.journal(16, &json!({ "type": "sessionStarted", "harness": "antigravity", "model": "m" }), 17, &who);
        merge.journal(17, &json!({ "type": "done", "status": "errored", "error": "provider error" }), 18, &who);
        assert_eq!(persisted(&merge.take().unwrap()), [false]);
    }

    /// A harness retry (`attemptReset`): what the abandoned request streamed
    /// and the node has not cut yet never enters the list; a block of it
    /// already sent closes as it stands; the retried answer is a block of
    /// its own, never run on from the abandoned words (`PARTIAL-TRUNC1241`).
    #[test]
    fn a_retry_drops_unsent_text_and_never_joins_the_retried_answer_to_it() {
        let (mut merge, who, _) = setup();
        merge.transcript(&json!({ "reset": [] }), 1, &who);
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "p", "model": "m" }), 2, &who);
        // Nothing of the words was cut yet: they go whole. The thinking
        // went into the list when the words began, and is taken back.
        merge.journal(2, &json!({ "type": "reasoningDelta", "text": "hmm" }), 3, &who);
        merge.journal(3, &json!({ "type": "textDelta", "text": "PARTIAL-TRUNC" }), 4, &who);
        merge.journal(4, &json!({ "type": "attemptReset" }), 5, &who);
        merge.journal(5, &json!({ "type": "textDelta", "text": "1241" }), 6, &who);
        merge.journal(6, &json!({ "type": "done", "status": "completed" }), 7, &who);
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["started", "thinking:hmm", "retract", "text:1241", "ended:Completed"]);
        assert_eq!(batch.pieces[2].block, batch.pieces[1].block);

        // Part of the attempt was sent already: its block closes, with what
        // was not yet cut dropped, and the answer starts another.
        let (mut merge, who, _) = setup();
        merge.transcript(&json!({ "reset": [] }), 1, &who);
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "p", "model": "m" }), 2, &who);
        merge.journal(2, &json!({ "type": "textDelta", "text": "PARTIAL-" }), 3, &who);
        merge.flush_text();
        merge.journal(3, &json!({ "type": "textDelta", "text": "TRUNC" }), 4, &who);
        merge.journal(4, &json!({ "type": "attemptReset" }), 5, &who);
        merge.journal(5, &json!({ "type": "textDelta", "text": "1241" }), 6, &who);
        merge.journal(6, &json!({ "type": "done", "status": "completed" }), 7, &who);
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["started", "text:PARTIAL-+", "text:", "retract", "text:1241", "ended:Completed"]);
        assert_eq!(batch.pieces[1].block, batch.pieces[2].block);
        assert_eq!(batch.pieces[3].block, batch.pieces[1].block, "the block sent is taken back");
        assert_ne!(batch.pieces[3].block, batch.pieces[4].block, "the answer is a block of its own");
        assert!(batch.state.contains("\"seq\"") && !batch.state.contains("attempt_blocks"), "nothing is left to take back: {}", batch.state);
    }

    /// A retry after the abandoned request said its thinking (closed when
    /// its words began) and part of its words: both blocks are taken back,
    /// oldest first, and only they. The retried thinking and words follow,
    /// each a block of its own.
    #[test]
    fn a_retry_takes_back_the_thinking_and_the_words_the_abandoned_request_sent() {
        let (mut merge, who, _) = setup();
        merge.transcript(&json!({ "reset": [] }), 1, &who);
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "p", "model": "m" }), 2, &who);
        merge.journal(2, &json!({ "type": "reasoningDelta", "text": "hmm" }), 3, &who);
        merge.flush_text();
        merge.journal(3, &json!({ "type": "textDelta", "text": "PARTIAL-" }), 4, &who);
        merge.flush_text();
        merge.journal(4, &json!({ "type": "attemptReset" }), 5, &who);
        merge.journal(5, &json!({ "type": "reasoningDelta", "text": "again" }), 6, &who);
        merge.journal(6, &json!({ "type": "textDelta", "text": "1241" }), 7, &who);
        merge.journal(7, &json!({ "type": "done", "status": "completed" }), 8, &who);
        let batch = merge.take().unwrap();
        assert_eq!(
            kinds(&batch.pieces),
            ["started", "thinking:hmm+", "thinking:", "text:PARTIAL-+", "text:", "retract", "retract", "thinking:again", "text:1241", "ended:Completed"]
        );
        let p = &batch.pieces;
        assert_eq!((p[5].block, p[6].block), (p[1].block, p[3].block), "thinking, then words");
        assert!(p[5].entry.is_none() && p[5].detail.is_none() && p[5].turn.is_none() && p[5].ask.is_none() && !p[5].open);
        assert!(p[7].block > p[3].block && p[8].block > p[7].block, "the retried blocks are new");
        let seqs: Vec<u64> = p.iter().map(|piece| piece.seq).collect();
        assert_eq!(seqs, (1..=10).collect::<Vec<_>>(), "a retract is numbered as any piece");
    }

    /// What an earlier request said stands: words before a call, words
    /// before an ask, words before a steer, and a turn before. A retry
    /// takes back only what the request in flight said.
    #[test]
    fn a_retry_never_takes_back_what_an_earlier_request_or_turn_said() {
        let (mut merge, who, _) = setup();
        merge.transcript(&json!({ "reset": [] }), 1, &who);
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "p", "model": "m" }), 2, &who);
        // Words, then a call: they stand.
        merge.journal(2, &json!({ "type": "textDelta", "text": "Looking." }), 3, &who);
        merge.flush_text();
        merge.journal(3, &json!({ "type": "toolCall", "id": "c1", "call": { "kind": "exec", "command": "ls" } }), 4, &who);
        merge.journal(4, &json!({ "type": "toolResult", "id": "c1", "output": "a" }), 5, &who);
        merge.journal(5, &json!({ "type": "attemptReset" }), 6, &who);
        // Words, then an ask of a person's: they stand.
        merge.journal(6, &json!({ "type": "textDelta", "text": "Which one?" }), 7, &who);
        merge.flush_text();
        let asked = json!({ "type": "inputRequested", "requestId": "r1", "questions": [
            { "id": "q1", "header": "Pick", "question": "Which file?", "options": ["a", "b"], "multiSelect": false, "multiline": false }
        ] });
        merge.journal(7, &asked, 8, &who);
        merge.journal(8, &json!({ "type": "inputResolved", "requestId": "r1", "answers": [{ "questionId": "q1", "labels": ["a"] }] }), 9, &who);
        merge.journal(9, &json!({ "type": "attemptReset" }), 10, &who);
        // Words, then a steer: they stand.
        merge.journal(10, &json!({ "type": "textDelta", "text": "Reading a." }), 11, &who);
        merge.flush_text();
        merge.journal(11, &json!({ "type": "steered" }), 12, &who);
        merge.journal(12, &json!({ "type": "attemptReset" }), 13, &who);
        merge.journal(13, &json!({ "type": "done", "status": "completed" }), 14, &who);
        let batch = merge.take().unwrap();
        assert!(!kinds(&batch.pieces).contains(&"retract".to_owned()), "{:?}", kinds(&batch.pieces));

        // The next turn's request is reset before it says anything: the
        // last turn's words stand.
        merge.journal(14, &json!({ "type": "textDelta", "text": "Next." }), 15, &who);
        merge.flush_text();
        let first = merge.take().unwrap();
        let next_block = first.pieces.iter().find(|p| matches!(p.entry, Some(EntryBody::Text { .. }))).unwrap().block;
        merge.journal(15, &json!({ "type": "attemptReset" }), 16, &who);
        merge.journal(16, &json!({ "type": "attemptReset" }), 17, &who);
        let batch = merge.take().unwrap();
        let retracts: Vec<u64> = batch.pieces.iter().filter(|p| p.retract).map(|p| p.block).collect();
        assert_eq!(retracts, [next_block], "only this turn's request, and once");
    }

    /// Claude says a message ended per block: its thinking, then its words.
    /// A retry after both takes both back; the end of the thinking's message
    /// is no stand.
    #[test]
    fn a_retry_takes_back_thinking_whose_message_ended_before_the_words_began() {
        let (mut merge, who, _) = setup();
        merge.transcript(&json!({ "reset": [] }), 1, &who);
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "claude", "model": "m" }), 2, &who);
        merge.journal(2, &json!({ "type": "reasoningDelta", "text": "hmm" }), 3, &who);
        merge.journal(3, &json!({ "type": "assistantMessageCompleted" }), 4, &who);
        merge.journal(4, &json!({ "type": "textDelta", "text": "PARTIAL-" }), 5, &who);
        merge.flush_text();
        merge.journal(5, &json!({ "type": "attemptReset" }), 6, &who);
        merge.journal(6, &json!({ "type": "textDelta", "text": "1241" }), 7, &who);
        merge.journal(7, &json!({ "type": "done", "status": "completed" }), 8, &who);
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["started", "thinking:hmm", "text:PARTIAL-+", "text:", "retract", "retract", "text:1241", "ended:Completed"]);
        let p = &batch.pieces;
        assert_eq!((p[4].block, p[5].block), (p[1].block, p[2].block), "the thinking, then the words");
    }

    /// Words whose message ended, then the request cut while the model was
    /// still writing a call's input (no call said yet): the retry takes the
    /// finished words back.
    #[test]
    fn a_retry_takes_back_finished_words_when_the_cut_came_before_the_call() {
        let (mut merge, who, _) = setup();
        merge.transcript(&json!({ "reset": [] }), 1, &who);
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "claude", "model": "m" }), 2, &who);
        merge.journal(2, &json!({ "type": "textDelta", "text": "Let me check." }), 3, &who);
        merge.journal(3, &json!({ "type": "assistantMessageCompleted" }), 4, &who);
        merge.journal(4, &json!({ "type": "attemptReset" }), 5, &who);
        merge.journal(5, &json!({ "type": "textDelta", "text": "Let me check." }), 6, &who);
        merge.journal(6, &json!({ "type": "toolCall", "id": "c1", "call": { "kind": "exec", "command": "ls" } }), 7, &who);
        merge.journal(7, &json!({ "type": "toolResult", "id": "c1", "output": "a" }), 8, &who);
        merge.journal(8, &json!({ "type": "done", "status": "completed" }), 9, &who);
        let batch = merge.take().unwrap();
        let k = kinds(&batch.pieces);
        assert_eq!(k[..4], ["started", "text:Let me check.", "retract", "text:Let me check."], "{k:?}");
        assert_eq!(batch.pieces[2].block, batch.pieces[1].block);
        assert_ne!(batch.pieces[3].block, batch.pieces[1].block, "the retried words are a block of their own");
        assert_eq!(k.iter().filter(|k| *k == "retract").count(), 1);
    }

    /// A session started mid-turn (the one before lost): what the session
    /// before said ends there and stands; a retry in the new one takes back
    /// only what the new one said.
    #[test]
    fn a_retry_never_takes_back_what_a_session_before_said() {
        let (mut merge, who, _) = setup();
        merge.transcript(&json!({ "reset": [] }), 1, &who);
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "p", "model": "m" }), 2, &who);
        merge.journal(2, &json!({ "type": "textDelta", "text": "Old session." }), 3, &who);
        merge.flush_text();
        merge.journal(3, &json!({ "type": "sessionStarted", "harness": "p", "model": "m" }), 4, &who);
        assert!(merge.turn_open(), "the same turn");
        merge.journal(4, &json!({ "type": "attemptReset" }), 5, &who);
        merge.journal(5, &json!({ "type": "textDelta", "text": "NEW-" }), 6, &who);
        merge.flush_text();
        merge.journal(6, &json!({ "type": "attemptReset" }), 7, &who);
        merge.journal(7, &json!({ "type": "done", "status": "completed" }), 8, &who);
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["started", "text:Old session.+", "text:", "text:NEW-+", "text:", "retract", "ended:Completed"]);
        assert_eq!(batch.pieces[5].block, batch.pieces[3].block, "only the new session's words");
        assert_ne!(batch.pieces[1].block, batch.pieces[3].block);
    }

    /// The blocks to take back are kept with the list's state: a node that
    /// restarts between them and the retry still takes them back.
    #[test]
    fn what_a_retry_takes_back_is_kept_across_a_restart() {
        let (mut merge, who, thread) = setup();
        merge.transcript(&json!({ "reset": [] }), 1, &who);
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "p", "model": "m" }), 2, &who);
        merge.journal(2, &json!({ "type": "textDelta", "text": "PARTIAL-" }), 3, &who);
        merge.flush_text();
        let batch = merge.take().unwrap();
        let block = batch.pieces.last().unwrap().block;
        let kept: MergeState = serde_json::from_str(&batch.state).unwrap();
        assert_eq!(kept.attempt_blocks, [block]);
        let mut again = Merge::new(thread, None, kept, HashSet::new());
        again.journal(3, &json!({ "type": "attemptReset" }), 4, &who);
        let batch = again.take().unwrap();
        assert_eq!(batch.pieces.iter().filter(|p| p.retract).map(|p| p.block).collect::<Vec<_>>(), [block]);
    }

    /// Where a message from the hub came from (a channel, or the app) is
    /// kept on its transcript entry; one the hub said nothing of says nothing.
    #[test]
    fn a_messages_channel_or_the_app_is_kept_on_its_entry() {
        let (mut merge, mut who, _) = setup();
        who.hub = vec![("c1".into(), "texted".into()), ("a1".into(), "typed".into()), ("m1".into(), "plain".into())];
        merge.transcript(&json!({ "reset": [] }), 1, &who);
        merge.transcript(&user("c1", "texted", None), 2, &who);
        merge.transcript(&user("a1", "typed", None), 3, &who);
        merge.transcript(&user("m1", "plain", None), 4, &who);
        let batch = merge.take().unwrap();
        let said: Vec<(String, Option<String>, bool)> = batch
            .pieces
            .iter()
            .filter_map(|piece| match &piece.entry {
                Some(EntryBody::Message { text, via, in_app, .. }) => Some((text.clone(), via.clone(), *in_app)),
                _ => None,
            })
            .collect();
        assert_eq!(said, [("texted".into(), Some("iMessage".into()), false), ("typed".into(), None, true), ("plain".into(), None, false)]);
    }

    /// Whether `thread.send_attached` wrote a message is kept on its entry
    /// as the hub said it, a steer put in the list early too; one the hub
    /// said nothing of says nothing; one the engine wrote with no sender
    /// the hub named is never one (`Some(false)`).
    #[test]
    fn whether_send_attached_wrote_a_message_is_kept_on_its_entry() {
        let (mut merge, mut who, _) = setup();
        who.hub = vec![("m1+".into(), "chips".into()), ("m2-".into(), "words".into()), ("m3".into(), "older".into()), ("sm4+".into(), "steered".into())];
        merge.transcript(&json!({ "reset": [] }), 1, &who);
        merge.transcript(&user("m1+", "chips", None), 2, &who);
        merge.transcript(&user("m2-", "words", None), 3, &who);
        merge.transcript(&user("m3", "older", None), 4, &who);
        merge.transcript(&user("x5", "the engine's own", None), 5, &who);
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "antigravity" }), 6, &who);
        merge.steered("sm4+", 7, &who);
        let batch = merge.take().unwrap();
        let said: Vec<(String, Option<bool>)> = batch
            .pieces
            .iter()
            .filter_map(|piece| match &piece.entry {
                Some(EntryBody::Message { text, attached, .. }) => Some((text.clone(), *attached)),
                _ => None,
            })
            .collect();
        assert_eq!(said, [("chips".into(), Some(true)), ("words".into(), Some(false)), ("older".into(), None), ("the engine's own".into(), Some(false)), ("steered".into(), Some(true))]);
    }

    /// A steer put in the list before the engine shows it keeps where it
    /// came from too: the channel it was texted on, or the app.
    #[test]
    fn a_steer_seen_early_keeps_its_channel_or_the_app_on_its_entry() {
        let (mut merge, mut who, _) = setup();
        who.hub = vec![("m1".into(), "first".into()), ("sc1".into(), "texted".into()), ("sa1".into(), "typed".into())];
        merge.transcript(&user("m1", "first", None), 1, &who);
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "antigravity" }), 2, &who);
        merge.steered("sc1", 3, &who);
        merge.steered("sa1", 4, &who);
        let batch = merge.take().unwrap();
        let said: Vec<(String, Option<String>, bool)> = batch
            .pieces
            .iter()
            .filter_map(|piece| match &piece.entry {
                Some(EntryBody::Message { text, via, in_app, .. }) => Some((text.clone(), via.clone(), *in_app)),
                _ => None,
            })
            .collect();
        assert_eq!(said, [("first".into(), None, false), ("texted".into(), Some("iMessage".into()), false), ("typed".into(), None, true)]);
    }

    /// Who of a group wrote a message, and the name its line showed for
    /// them as it came, are kept on its entry: as the engine's transcript
    /// shows it, and as a steer put in the list early. Any other message
    /// says nothing of either.
    #[test]
    fn a_group_senders_address_and_raw_name_are_kept_on_its_entry_and_its_steers() {
        let (mut merge, mut who, _) = setup();
        who.hub = vec![("cg1".into(), "in the group".into()), ("c1".into(), "texted".into()), ("scg1".into(), "steered in".into())];
        merge.transcript(&user("cg1", "in the group", None), 1, &who);
        merge.transcript(&user("c1", "texted", None), 2, &who);
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "antigravity" }), 3, &who);
        merge.steered("scg1", 4, &who);
        let batch = merge.take().unwrap();
        let said: Vec<(String, Option<String>, Option<String>)> = batch
            .pieces
            .iter()
            .filter_map(|piece| match &piece.entry {
                Some(EntryBody::Message { text, via_from, sender_name, .. }) => Some((text.clone(), via_from.as_ref().map(|at| at.address.clone()), sender_name.clone())),
                _ => None,
            })
            .collect();
        let maya = (Some("+15550199".to_owned()), Some("Maya".to_owned()));
        assert_eq!(
            said,
            [("in the group".into(), maya.0.clone(), maya.1.clone()), ("texted".into(), None, None), ("steered in".into(), maya.0.clone(), maya.1.clone())]
        );
    }

    #[test]
    fn each_message_is_answered_by_the_turn_that_takes_it_up() {
        let (mut merge, mut who, _) = setup();
        who.hub = vec![("m1".into(), "first".into()), ("s1".into(), "steer".into()), ("m2".into(), "second".into())];
        let done = json!({ "type": "done", "status": "completed" });

        // The message that starts a turn, then the turn.
        merge.transcript(&user("m1", "first", None), 1, &who);
        assert!(merge.take().unwrap().answered.is_empty(), "no turn has answered it yet");
        assert_eq!(merge.state().waiting, ["m1"]);
        merge.journal(1, &json!({ "type": "textDelta", "text": "a" }), 2, &who);
        // Into the running turn: a steer, and a message that waits its turn.
        merge.transcript(&user("s1", "steer", Some("m1")), 3, &who);
        merge.transcript(&user("m2", "second", Some("s1")), 4, &who);
        merge.journal(2, &done, 5, &who);
        let batch = merge.take().unwrap();
        assert_eq!(batch.answered, ["m1", "s1"], "the turn answered what started it and what steered it");
        assert_eq!(merge.state().waiting, ["m2"], "the second message is for the turn after");

        merge.journal(3, &json!({ "type": "textDelta", "text": "b" }), 6, &who);
        merge.journal(4, &done, 7, &who);
        assert_eq!(merge.take().unwrap().answered, ["m2"]);

        // A message that reaches the list after its own turn began is still that turn's.
        merge.journal(5, &json!({ "type": "textDelta", "text": "c" }), 8, &who);
        who.hub.push(("m3".into(), "late".into()));
        merge.transcript(&user("m3", "late", None), 9, &who);
        merge.journal(6, &done, 10, &who);
        assert_eq!(merge.take().unwrap().answered, ["m3"]);
    }

    #[test]
    fn a_message_is_taken_once_however_often_the_transcript_is_sent() {
        let (mut merge, who, _) = setup();
        let whole = json!({ "reset": [{ "id": "m1", "role": "user", "parts": [{ "kind": "text", "text": "x" }] }] });
        merge.transcript(&whole, 1, &who);
        merge.transcript(&whole, 2, &who);
        merge.transcript(&user("m1", "x", None), 3, &who);
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["message:hello"]);

        // And not again by a merge that starts from what was kept.
        let (_, who, thread) = setup();
        let mut again = Merge::new(thread, None, MergeState::default(), HashSet::from(["m1".to_owned()]));
        again.transcript(&whole, 4, &who);
        assert!(again.take().is_none());
    }

    #[test]
    fn a_message_from_another_thread_names_that_thread() {
        let (mut merge, who, _) = setup();
        merge.transcript(&user("x9", "[from other] the answer", None), 1, &who);
        let batch = merge.take().unwrap();
        match &batch.pieces[0].entry {
            Some(EntryBody::Message { from: MessageFrom::Thread { thread }, text, .. }) => {
                assert_eq!(thread, &who.other);
                assert_eq!(text, "the answer");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_message_the_engine_put_there_unregistered_is_the_systems_in_a_thread_of_its_own() {
        let (mut merge, who, _) = setup();
        merge.transcript(&user("e1", "Your last turn was cut short: the machine went down.", None), 1, &who);
        let batch = merge.take().unwrap();
        match &batch.pieces[0].entry {
            Some(EntryBody::Message { from: MessageFrom::System { summary }, text, .. }) => {
                assert_eq!(summary.as_deref(), Some("Thread was resumed after restart"));
                assert_eq!(text, "Your last turn was cut short: the machine went down.");
            }
            other => panic!("{other:?}"),
        }
        // Words no template knows are still the system's, never the thread's own agent.
        merge.transcript(&user("e2", "carry on", None), 2, &who);
        match &merge.take().unwrap().pieces[0].entry {
            Some(EntryBody::Message { from: MessageFrom::System { summary }, .. }) => assert_eq!(summary.as_deref(), Some("System message")),
            other => panic!("{other:?}"),
        }
    }

    /// A hub from before `system_message` could not read a message of the
    /// system's, and would lose the batch it came in: it is told one the
    /// engine put there as from the thread itself, as it always was.
    #[test]
    fn a_hub_that_cannot_read_the_systems_is_told_it_as_the_threads_own() {
        let (mut merge, who, thread) = setup();
        who.speaks_system.store(false, std::sync::atomic::Ordering::Release);
        merge.transcript(&user("e1", "Your last turn was cut short: the machine went down.", None), 1, &who);
        match &merge.take().unwrap().pieces[0].entry {
            Some(EntryBody::Message { from: MessageFrom::Thread { thread: from }, text, .. }) => {
                assert_eq!(from, &thread);
                assert_eq!(text, "Your last turn was cut short: the machine went down.");
            }
            other => panic!("{other:?}"),
        }
        // Once it reads them (a later welcome), the next is the system's.
        who.speaks_system.store(true, std::sync::atomic::Ordering::Release);
        merge.transcript(&user("e2", "Nothing new has been seen from this turn for a while.", None), 2, &who);
        match &merge.take().unwrap().pieces[0].entry {
            Some(EntryBody::Message { from: MessageFrom::System { summary }, .. }) => assert_eq!(summary.as_deref(), Some("Quiet check-in sent")),
            other => panic!("{other:?}"),
        }
        // A helper's task is its parent's, whatever the hub reads.
        who.speaks_system.store(false, std::sync::atomic::Ordering::Release);
        let parent: ThreadId = IdGen::new().id(3);
        let mut helper = Merge::new(thread, Some(parent.clone()), MergeState::default(), HashSet::new());
        helper.transcript(&user("t1", "Look it up", None), 1, &who);
        match &helper.take().unwrap().pieces[0].entry {
            Some(EntryBody::Message { from: MessageFrom::Thread { thread }, .. }) => assert_eq!(thread, &parent),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_helpers_unregistered_message_is_its_parents_task() {
        let (_, who, thread) = setup();
        let parent: ThreadId = IdGen::new().id(3);
        let mut merge = Merge::new(thread, Some(parent.clone()), MergeState::default(), HashSet::new());
        merge.transcript(&user("t1", "Look into why the build fails", None), 1, &who);
        match &merge.take().unwrap().pieces[0].entry {
            Some(EntryBody::Message { from: MessageFrom::Thread { thread }, text, .. }) => {
                assert_eq!(thread, &parent);
                assert_eq!(text, "Look into why the build fails");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_message_in_the_middle_of_a_reply_comes_after_what_was_said_before_it() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "textDelta", "text": "before" }), 1, &who);
        merge.transcript(&user("s1", "[from other] stop", None), 2, &who);
        merge.journal(2, &json!({ "type": "steered" }), 3, &who);
        merge.journal(3, &json!({ "type": "textDelta", "text": "after" }), 4, &who);
        merge.journal(4, &json!({ "type": "done", "status": "completed" }), 5, &who);
        assert_eq!(
            kinds(&merge.take().unwrap().pieces),
            ["started", "text:before", "message:stop", "text:after", "ended:Completed"]
        );
    }

    /// A thread whose first turn is over in a session that lives on, a
    /// peer's answer (`s1`) given to begin its next, the journal's last event
    /// being 3 then; and that answer in the list.
    fn next_turn_given() -> (Merge, Who, crate::threads::TurnGiven) {
        let (mut merge, mut who, _) = setup();
        who.hub = vec![("m1".into(), "first".into()), ("s1".into(), "the answer".into())];
        merge.transcript(&user("m1", "first", None), 1, &who);
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "antigravity" }), 2, &who);
        merge.journal(2, &json!({ "type": "textDelta", "text": "asked" }), 3, &who);
        merge.journal(3, &json!({ "type": "done", "status": "completed" }), 4, &who);
        merge.take();
        (merge, who, crate::threads::TurnGiven::new("chat", "s1", "c1".into(), 3))
    }

    /// `itm_01MAMQZYN887PR4Y2JNV4FZ1RP`: a message that begins a turn in a
    /// session already running is no event of the journal, so its start is
    /// said as the engine has it begun: before the model says anything, once,
    /// after the message, and after the end of the turn before.
    #[test]
    fn a_turn_begun_in_a_live_session_is_open_before_it_says_anything() {
        let (mut merge, who, turn) = next_turn_given();
        let mut given = vec![turn];
        let mut look = |merge: &mut Merge, began: Option<bool>| crate::threads::begin_given(&mut given, merge, 6, &who, |command| { assert_eq!(command, "c1"); Ok(began) }, || true, unprompted);
        // The message has not reached the list, then the engine not taken it.
        assert!(!look(&mut merge, Some(true)));
        merge.transcript(&user("s1", "the answer", Some("m1")), 5, &who);
        assert!(!look(&mut merge, None));
        assert!(look(&mut merge, Some(true)));
        assert!(merge.turn_open());
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["message:the answer", "started"]);
        assert!(!look(&mut merge, Some(true)), "said once");

        // What it says next is the same turn's, its prompt's word too.
        merge.journal(4, &json!({ "type": "steered", "messageId": "s1" }), 7, &who);
        merge.journal(5, &json!({ "type": "promptPersisted" }), 8, &who);
        merge.journal(6, &json!({ "type": "textDelta", "text": "thanks" }), 9, &who);
        merge.journal(7, &json!({ "type": "done", "status": "completed" }), 10, &who);
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["text:thanks", "ended:Completed"]);
        assert_eq!(batch.answered, ["s1"]);
    }

    /// The end of the turn before is read first, however late it is read,
    /// even with the message in the list already.
    #[test]
    fn a_live_turns_start_waits_for_the_end_of_the_one_before() {
        let (mut merge, mut who, _) = setup();
        who.hub = vec![("m1".into(), "first".into()), ("s1".into(), "the answer".into())];
        merge.transcript(&user("m1", "first", None), 1, &who);
        merge.journal(1, &json!({ "type": "textDelta", "text": "asked" }), 2, &who);
        merge.transcript(&user("s1", "the answer", Some("m1")), 3, &who);
        merge.take();
        assert_eq!(merge.start_of("s1", 2), StartOf::Behind);
        let mut given = vec![crate::threads::TurnGiven::new("chat", "s1", "c1".into(), 2)];
        assert!(!crate::threads::begin_given(&mut given, &mut merge, 4, &who, |_| panic!("not asked yet"), || true, unprompted));
        merge.journal(2, &json!({ "type": "done", "status": "completed" }), 5, &who);
        assert!(crate::threads::begin_given(&mut given, &mut merge, 6, &who, |_| Ok(Some(true)), || true, unprompted));
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["ended:Completed", "started"]);
    }

    /// No start is said for a turn that never began here: refused, dropped,
    /// held or begun in a fresh session (whose own start says so), or not to
    /// be read. Nor for one already said by what it said, or over: a turn
    /// that came and went as the node looked away is one turn. Nor, the node
    /// started again, for one said before.
    #[test]
    fn no_start_is_said_for_a_turn_that_never_began_or_is_said_already() {
        let answer = |merge: &mut Merge, who: &Who| {
            merge.transcript(&user("s1", "the answer", Some("m1")), 5, who);
            merge.take();
        };
        for (what, began, running) in [("not live", Some(false), true), ("over", Some(true), false), ("unread", None, true)] {
            let (mut merge, who, turn) = next_turn_given();
            answer(&mut merge, &who);
            let mut given = vec![turn];
            let look = |_: &str| if what == "unread" { Err(anyhow::anyhow!("unread")) } else { Ok(began) };
            assert!(!crate::threads::begin_given(&mut given, &mut merge, 6, &who, look, || running, unprompted), "{what}");
            assert!(given.is_empty() && !merge.turn_open() && merge.take().is_none(), "{what}: let go, nothing said");
            // A later session's own start says that turn, as before.
            merge.journal(4, &json!({ "type": "sessionStarted", "harness": "antigravity" }), 7, &who);
            assert_eq!(kinds(&merge.take().unwrap().pieces), ["started"], "{what}");
        }

        for over in [false, true] {
            let (mut merge, who, turn) = next_turn_given();
            answer(&mut merge, &who);
            if !over {
                merge.journal(4, &json!({ "type": "textDelta", "text": "thanks" }), 6, &who);
            }
            merge.journal(5, &json!({ "type": "done", "status": "completed" }), 7, &who);
            assert_eq!(merge.start_of("s1", 3), StartOf::Said, "over with nothing said: {over}");
            // As a node started again reads it back.
            let state: MergeState = serde_json::from_str(&merge.take().unwrap().state).unwrap();
            let mut again = Merge::new(who.me.clone(), None, state, HashSet::from(["m1".to_owned(), "s1".to_owned()]));
            for merge in [&mut merge, &mut again] {
                let mut given = vec![turn.clone()];
                assert!(!crate::threads::begin_given(&mut given, merge, 8, &who, |_| panic!("never asked"), || true, unprompted));
                assert!(given.is_empty() && !merge.turn_open() && merge.take().is_none());
            }
        }
    }

    /// A thread whose turn runs in a session that lives on, having said
    /// something (`spoken`) or nothing yet, and a peer's answer (`s1`) given
    /// into it, in the list and in the transcript. The journal's last event
    /// is 3 (the turn before's end) or 4 (its first words).
    fn given_into_a_turn(spoken: bool) -> (Merge, Who, Vec<crate::threads::TurnGiven>) {
        let (mut merge, who, _) = next_turn_given();
        if spoken {
            merge.journal(4, &json!({ "type": "textDelta", "text": "asking" }), 5, &who);
        }
        merge.steered("s1", 5, &who);
        merge.transcript(&user("s1", "the answer", Some("m1")), 5, &who);
        merge.take();
        let after = if spoken { 4 } else { 3 };
        (merge, who, vec![crate::threads::TurnGiven::new("chat", "s1", "c1".into(), after).into_running()])
    }

    /// What the engine says of a prompt sent, of a message it is not asked of.
    fn unprompted(message: &str) -> bool {
        panic!("only asked of one the engine drops with its run, not {message}")
    }

    /// Step 4 of `itm_01MAMQZYN887PR4Y2JNV4FZ1RP`: an answer given while a
    /// turn runs, which the agent reads only once it is over (Antigravity,
    /// by ACP), begins the next. That turn's start is said as the one before
    /// ends, the agent having said nothing of the answer yet, and once;
    /// whether or not the turn it was given into had said anything by then,
    /// whose own first words are never taken for it.
    #[test]
    fn a_steer_its_turn_ended_without_begins_the_next_before_it_says_anything() {
        for spoken in [true, false] {
            let (mut merge, who, mut given) = given_into_a_turn(spoken);
            let unasked = |_: &str| -> anyhow::Result<Option<bool>> { panic!("its turn goes on") };
            assert!(!crate::threads::begin_given(&mut given, &mut merge, 6, &who, unasked, || true, unprompted), "{spoken}");
            merge.journal(5, &json!({ "type": "textDelta", "text": "more" }), 6, &who);
            assert!(!crate::threads::begin_given(&mut given, &mut merge, 6, &who, unasked, || true, unprompted), "{spoken}");
            assert_eq!(given.len(), 1, "still looked for: {spoken}");
            merge.take();

            merge.journal(6, &json!({ "type": "done", "status": "completed" }), 7, &who);
            assert!(merge.end_untaken());
            assert_eq!(kinds(&merge.take().unwrap().pieces).last().map(String::as_str), Some("ended:Completed"), "{spoken}");
            assert!(!merge.end_untaken());
            assert!(crate::threads::begin_given(&mut given, &mut merge, 8, &who, |_| Ok(Some(true)), || true, unprompted), "{spoken}");
            assert!(given.is_empty() && merge.turn_open());
            assert_eq!(kinds(&merge.take().unwrap().pieces), ["started"], "{spoken}");

            merge.journal(7, &json!({ "type": "steered", "messageId": "s1" }), 9, &who);
            merge.journal(8, &json!({ "type": "textDelta", "text": "thanks" }), 9, &who);
            merge.journal(9, &json!({ "type": "done", "status": "completed" }), 10, &who);
            assert_eq!(kinds(&merge.take().unwrap().pieces), ["text:thanks", "ended:Completed"], "said once: {spoken}");
        }
    }

    /// `itm_01MAP9S65551AMC1KXRDV42E5J`: one the engine drops should the run
    /// go (a nudge, a peer's question for this turn alone) has its start said
    /// only once the agent was sent it, or said it took it: the turn it was
    /// given into being over, the run parked, says nothing of a turn to come.
    /// Where the run goes instead, no start is said, then or later.
    #[test]
    fn a_steer_dropped_with_its_run_has_its_start_said_only_once_it_was_sent() {
        let parked = || {
            let (mut merge, who, given) = given_into_a_turn(true);
            merge.journal(5, &json!({ "type": "done", "status": "completed" }), 6, &who);
            merge.take();
            (merge, who, given.into_iter().map(crate::threads::TurnGiven::dropped_with_run).collect::<Vec<_>>())
        };
        let unasked = |_: &str| -> anyhow::Result<Option<bool>> { panic!("not sent") };

        let (mut merge, who, mut given) = parked();
        for _ in 0..2 {
            assert!(!crate::threads::begin_given(&mut given, &mut merge, 7, &who, unasked, || true, |_| false));
            assert!(given.len() == 1 && !merge.turn_open() && merge.take().is_none(), "looked for still, nothing said");
        }
        assert!(crate::threads::begin_given(&mut given, &mut merge, 8, &who, |_| Ok(Some(true)), || true, |message| message == "s1"));
        assert!(given.is_empty() && merge.turn_open());
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["started"]);
        merge.journal(6, &json!({ "type": "steered", "messageId": "s1" }), 9, &who);
        merge.journal(7, &json!({ "type": "textDelta", "text": "thanks" }), 9, &who);
        merge.journal(8, &json!({ "type": "done", "status": "completed" }), 10, &who);
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["text:thanks", "ended:Completed"], "said once");

        // The run goes with it unsent.
        let (mut merge, who, mut given) = parked();
        assert!(!crate::threads::begin_given(&mut given, &mut merge, 7, &who, unasked, || true, |_| false));
        assert!(!crate::threads::begin_given(&mut given, &mut merge, 8, &who, unasked, || false, |_| false));
        assert!(given.is_empty() && !merge.turn_open() && merge.take().is_none(), "let go, nothing said");

        // Taken as soon as it was sent: the agent's word is enough.
        let (mut merge, who, mut given) = parked();
        merge.journal(6, &json!({ "type": "steered", "messageId": "s1" }), 7, &who);
        merge.take();
        assert!(crate::threads::begin_given(&mut given, &mut merge, 8, &who, |_| Ok(Some(true)), || true, unprompted));
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["started"]);

        // Read by the turn it was given into: that turn's.
        let (mut merge, who, given) = given_into_a_turn(true);
        let mut given: Vec<_> = given.into_iter().map(crate::threads::TurnGiven::dropped_with_run).collect();
        merge.journal(5, &json!({ "type": "steered", "messageId": "s1" }), 6, &who);
        merge.journal(6, &json!({ "type": "done", "status": "completed" }), 7, &who);
        merge.take();
        assert!(!crate::threads::begin_given(&mut given, &mut merge, 8, &who, unasked, || true, unprompted));
        assert!(given.is_empty() && !merge.turn_open() && merge.take().is_none());
    }

    /// `itm_01MB8PZFFFDPY8R4XQE47AP18P`: one the engine drops should the run
    /// go is looked for as long as its harness holds it back unsent (ACP: 30 s
    /// behind a Cascade, 600 s behind a silent call, and any while behind a
    /// live wire), so its start is said as it is sent, however late; once sent,
    /// for as long again as any other. Never past its run.
    #[test]
    fn a_steer_held_back_unsent_is_looked_for_until_it_is_sent() {
        use crate::threads::{BEGUN_LOOKED_EVERY, BEGUN_LOOKED_FOR, TurnGiven, begin_given};
        let parked = || {
            let (mut merge, who, given) = given_into_a_turn(true);
            assert!(!given[0].looked_for(merge.turn_open()), "never while the turn it was given into goes on");
            merge.journal(5, &json!({ "type": "done", "status": "completed" }), 6, &who);
            merge.take();
            (merge, who, given.into_iter().map(TurnGiven::dropped_with_run).collect::<Vec<_>>())
        };
        let unasked = |_: &str| -> anyhow::Result<Option<bool>> { panic!("not sent") };
        let later = |given: &mut Vec<TurnGiven>, by| *given = given.drain(..).map(|given| given.given_ago(by)).collect();

        // Past the longest of ACP's bounded holds, looked at as the thread does.
        let (mut merge, who, mut given) = parked();
        let held = std::time::Duration::from_secs(660);
        for look in 0..held.as_millis() / BEGUN_LOOKED_EVERY.as_millis() {
            assert!(!begin_given(&mut given, &mut merge, 7, &who, unasked, || true, |_| false));
            later(&mut given, BEGUN_LOOKED_EVERY);
            assert!(given.len() == 1 && given[0].looked_for(merge.turn_open()), "given up on at look {look}");
        }
        assert!(merge.take().is_none(), "nothing said while it is held");

        // Sent, the engine yet to say what it made of it: a while longer, no more.
        assert!(!begin_given(&mut given, &mut merge, 8, &who, |_| Ok(None), || true, |_| true));
        assert!(given.len() == 1 && given[0].looked_for(merge.turn_open()));
        let mut late = given.clone();
        later(&mut late, BEGUN_LOOKED_FOR);
        assert!(!begin_given(&mut late, &mut merge, 8, &who, |_| Ok(None), || true, |_| true));
        assert!(late.len() == 1 && !late[0].looked_for(merge.turn_open()), "sent a while ago: with whatever else the thread is");
        assert!(begin_given(&mut given, &mut merge, 8, &who, |_| Ok(Some(true)), || true, |_| true));
        assert!(given.is_empty() && merge.turn_open());
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["started"]);

        // Held as long, its run gone: let go, and so looked for no more.
        let (mut merge, who, mut given) = parked();
        assert!(!begin_given(&mut given, &mut merge, 7, &who, unasked, || true, |_| false));
        assert!(!begin_given(&mut given, &mut merge, 8, &who, unasked, || false, |_| false));
        assert!(given.is_empty() && merge.take().is_none());

        // One the engine keeps past its run is looked for as long as ever.
        let (_, _, turn) = next_turn_given();
        assert!(turn.looked_for(false) && !turn.given_ago(BEGUN_LOOKED_FOR).looked_for(false));
    }

    /// Taken at once by a harness parked between turns, the agent's word on
    /// it comes before the turn says anything: its start is due all the same.
    #[test]
    fn a_steer_taken_after_its_turn_ended_has_its_start_said() {
        let (mut merge, who, mut given) = given_into_a_turn(true);
        merge.journal(5, &json!({ "type": "done", "status": "completed" }), 6, &who);
        merge.journal(6, &json!({ "type": "steered", "messageId": "s1" }), 7, &who);
        merge.take();
        assert!(crate::threads::begin_given(&mut given, &mut merge, 8, &who, |_| Ok(Some(true)), || true, unprompted));
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["started"]);
        assert!(given.is_empty());
    }

    /// No start is said for a steer that begins no turn: read by the turn it
    /// was given into (the engine still showing that turn at work as its end
    /// is read), one the engine dropped with a turn stopped or failed, held,
    /// or let go as its runtime went; nor for one whose turn's first words
    /// were read first.
    #[test]
    fn no_start_is_said_for_a_steer_that_begins_no_turn_of_its_own() {
        for spoken in [true, false] {
            let (mut merge, who, mut given) = given_into_a_turn(spoken);
            merge.journal(5, &json!({ "type": "steered", "messageId": "s1" }), 6, &who);
            merge.journal(6, &json!({ "type": "textDelta", "text": "thanks" }), 6, &who);
            merge.journal(7, &json!({ "type": "done", "status": "completed" }), 7, &who);
            merge.take();
            assert!(!crate::threads::begin_given(&mut given, &mut merge, 8, &who, |_| panic!("read by its turn"), || true, unprompted), "{spoken}");
            assert!(given.is_empty() && !merge.turn_open() && merge.take().is_none(), "{spoken}");
        }
        for (what, status, began, running) in [("stopped", "interrupted", true, true), ("failed", "errored", true, true), ("held", "completed", false, true), ("its runtime gone", "completed", true, false)] {
            let (mut merge, who, mut given) = given_into_a_turn(true);
            merge.journal(5, &json!({ "type": "done", "status": status }), 6, &who);
            merge.take();
            assert!(!crate::threads::begin_given(&mut given, &mut merge, 7, &who, |_| Ok(Some(began)), || running, unprompted), "{what}");
            assert!(given.is_empty() && !merge.turn_open() && merge.take().is_none(), "{what}");
        }
        let (mut merge, who, mut given) = given_into_a_turn(true);
        for (seq, event) in [(5, json!({ "type": "done", "status": "completed" })), (6, json!({ "type": "steered", "messageId": "s1" })), (7, json!({ "type": "textDelta", "text": "thanks" }))] {
            merge.journal(seq, &event, 6, &who);
        }
        merge.take();
        assert!(!crate::threads::begin_given(&mut given, &mut merge, 8, &who, |_| panic!("said already"), || true, unprompted));
        assert!(given.is_empty() && merge.turn_open());
    }

    /// A steer whose turn's start never comes due (its message never in the
    /// transcript, say) is let go once the engine is long done with it and
    /// at rest; never while a turn runs, nor while the engine has yet to get
    /// to it. And only so many are kept, the newest.
    #[test]
    fn a_steer_whose_start_never_comes_due_is_not_kept_for_good() {
        let long = std::time::Duration::from_secs(60);
        let (mut merge, who, turn) = next_turn_given();
        for (what, turn, began, running, kept) in [
            ("just given", turn.clone(), Some(true), false, true),
            ("a turn runs", turn.clone().given_ago(long), Some(true), true, true),
            ("not got to", turn.clone().given_ago(long), None, false, true),
            ("over", turn.clone().given_ago(long), Some(true), false, false),
            ("over, given into a turn", turn.clone().into_running().given_ago(long), Some(true), false, false),
        ] {
            let mut given = vec![turn];
            assert!(!crate::threads::begin_given(&mut given, &mut merge, 5, &who, |_| Ok(began), || running, unprompted), "{what}");
            assert_eq!(given.len(), usize::from(kept), "{what}");
        }
        let mut given = Vec::new();
        for at in 0..200 {
            crate::threads::note_given(&mut given, crate::threads::TurnGiven::new("chat", &format!("s{at}"), format!("c{at}"), 3));
        }
        assert_eq!(given.len(), 64);
        assert!(format!("{:?}", given.last()).contains("\"s199\"") && format!("{:?}", given.first()).contains("\"s136\""));
    }

    /// A steer the node accepted goes into the list at once, mid-turn: what
    /// the agent was saying or thinking closes above it, and all it says
    /// next opens below it. An action that was running above it returns in
    /// its own block. When the transcript shows the steer it has arrived and
    /// the turn answers it, with no second copy.
    #[test]
    fn a_steer_put_in_early_stays_in_its_place_and_is_never_said_twice() {
        let (mut merge, mut who, _) = setup();
        who.hub = vec![("m1".into(), "first".into()), ("s1".into(), "steer".into())];
        merge.transcript(&user("m1", "first", None), 1, &who);
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "p" }), 2, &who);
        merge.journal(2, &json!({ "type": "toolCall", "id": "c1", "call": { "kind": "exec", "command": "sleep 8" } }), 3, &who);
        merge.journal(3, &json!({ "type": "reasoningDelta", "text": "hmm" }), 4, &who);
        merge.journal(4, &json!({ "type": "textDelta", "text": "before" }), 5, &who);
        merge.flush_text();
        merge.journal(5, &json!({ "type": "textDelta", "text": " more" }), 6, &who);
        let first = merge.take().unwrap();
        assert_eq!(first.arrived, ["m1"]);

        // Accepted while the action runs and text streams.
        merge.steered("s1", 7, &who);
        let steered = merge.take().unwrap();
        assert_eq!(kinds(&steered.pieces), ["text: more", "message:steer"], "what was being said closes above the steer");
        assert_eq!(steered.seen, ["s1"]);
        assert!(steered.arrived.is_empty(), "not arrived: the engine has not shown it");
        assert_eq!(merge.state().early_steers, ["s1"]);
        assert!(!merge.state().in_turn.contains(&"s1".to_owned()) && !merge.state().waiting.contains(&"s1".to_owned()));
        let text_block = first.pieces.iter().find(|p| matches!(p.entry, Some(EntryBody::Text { .. }))).unwrap().block;
        assert_eq!(steered.pieces[0].block, text_block, "the open text block is closed, not a new one");
        let steer_block = steered.pieces[1].block;

        // Said again: nothing.
        merge.steered("s1", 8, &who);
        assert!(merge.take().is_none());

        // What comes next is below it, in new blocks; the action returns in its own.
        merge.journal(6, &json!({ "type": "reasoningDelta", "text": "then" }), 9, &who);
        merge.journal(7, &json!({ "type": "toolResult", "id": "c1", "isError": false, "output": "" }), 10, &who);
        merge.journal(8, &json!({ "type": "textDelta", "text": "after" }), 11, &who);
        // The engine's transcript shows the steer now.
        merge.transcript(&user("s1", "steer", Some("m1")), 12, &who);
        merge.journal(9, &json!({ "type": "done", "status": "completed" }), 13, &who);
        let rest = merge.take().unwrap();
        assert_eq!(kinds(&rest.pieces), ["action:Waited:Done", "thinking:then", "text:after", "ended:Completed"]);
        let running = first.pieces.iter().find(|p| matches!(p.entry, Some(EntryBody::Action { .. }))).unwrap().block;
        assert!(running < steer_block);
        assert_eq!(rest.pieces[0].block, running, "the action's return updates it in place, above the steer");
        assert!(rest.pieces[1].block > steer_block && rest.pieces[2].block > steer_block, "new work opens below the steer");
        assert_eq!(rest.arrived, ["s1"], "arrived once the transcript showed it");
        assert!(rest.seen.is_empty(), "no second copy");
        assert_eq!(rest.answered, ["m1", "s1"]);
        assert!(merge.state().early_steers.is_empty());
    }

    /// A harness that takes a steer only at the end of its turn: put in the
    /// list mid-turn, the steer is not answered by that turn, but by the one
    /// it begins, once the transcript shows it.
    #[test]
    fn a_steer_for_the_next_turn_is_answered_by_the_turn_that_takes_it() {
        let (mut merge, mut who, _) = setup();
        who.hub = vec![("m1".into(), "first".into()), ("s1".into(), "steer".into())];
        let done = json!({ "type": "done", "status": "completed" });
        merge.transcript(&user("m1", "first", None), 1, &who);
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "antigravity" }), 2, &who);
        merge.journal(2, &json!({ "type": "textDelta", "text": "a" }), 3, &who);
        merge.steered("s1", 4, &who);
        merge.journal(3, &json!({ "type": "textDelta", "text": "b" }), 5, &who);
        merge.journal(4, &done, 6, &who);
        let first = merge.take().unwrap();
        assert_eq!(kinds(&first.pieces), ["message:first", "started", "text:a", "message:steer", "text:b", "ended:Completed"]);
        assert_eq!(first.answered, ["m1"], "the turn that ended never took the steer up");
        assert_eq!(first.arrived, ["m1"]);
        assert_eq!(merge.state().early_steers, ["s1"]);

        // The next turn begins with it.
        merge.journal(5, &json!({ "type": "sessionStarted", "harness": "antigravity" }), 7, &who);
        merge.transcript(&user("s1", "steer", Some("m1")), 8, &who);
        merge.journal(6, &json!({ "type": "textDelta", "text": "c" }), 9, &who);
        merge.journal(7, &done, 10, &who);
        let second = merge.take().unwrap();
        assert_eq!(kinds(&second.pieces), ["started", "text:c", "ended:Completed"], "no second copy");
        assert_eq!(second.arrived, ["s1"]);
        assert_eq!(second.answered, ["s1"]);

        // Shown between the two turns, it waits for the next one the same way.
        let (mut merge, mut who, _) = setup();
        who.hub = vec![("m1".into(), "first".into()), ("s1".into(), "steer".into())];
        merge.transcript(&user("m1", "first", None), 1, &who);
        merge.journal(1, &json!({ "type": "textDelta", "text": "a" }), 2, &who);
        merge.steered("s1", 3, &who);
        merge.journal(2, &done, 4, &who);
        assert_eq!(merge.take().unwrap().answered, ["m1"]);
        merge.transcript(&user("s1", "steer", Some("m1")), 5, &who);
        assert_eq!(merge.state().waiting, ["s1"]);
        merge.journal(3, &json!({ "type": "textDelta", "text": "c" }), 6, &who);
        merge.journal(4, &done, 7, &who);
        let batch = merge.take().unwrap();
        assert_eq!(batch.answered, ["s1"]);
        assert_eq!(batch.pieces.iter().filter(|p| matches!(p.entry, Some(EntryBody::Message { .. }))).count(), 0);
    }

    /// A member's steer put in early that the harness takes only at its
    /// turn's end begins the next turn, from above the last one's end: that
    /// turn's start says a person waits on it. Another thread's does not.
    #[test]
    fn a_turn_a_members_early_steer_begins_says_a_person_waits() {
        let started_member = |pieces: &[EntryFrame]| -> Vec<bool> {
            pieces.iter().filter_map(|p| match &p.turn {
                Some(TurnMark::Started { member, .. }) => Some(*member),
                _ => None,
            }).collect()
        };
        let done = json!({ "type": "done", "status": "completed" });
        for (steer, member) in [("sm1", true), ("s1", false)] {
            let (mut merge, mut who, _) = setup();
            who.hub = vec![("m1".into(), "first".into()), (steer.into(), "steer".into())];
            merge.transcript(&user("m1", "first", None), 1, &who);
            merge.journal(1, &json!({ "type": "sessionStarted", "harness": "antigravity" }), 2, &who);
            merge.journal(2, &json!({ "type": "textDelta", "text": "a" }), 3, &who);
            merge.steered(steer, 4, &who);
            merge.journal(3, &done, 5, &who);
            let first = merge.take().unwrap();
            assert_eq!(started_member(&first.pieces), [false], "{steer}: the first turn is the hub's, its message shown after no end");
            // Shown between the turns, then the turn it begins.
            merge.transcript(&user(steer, "steer", Some("m1")), 6, &who);
            assert_eq!(merge.state().waiting_member, member, "{steer}");
            merge.journal(4, &json!({ "type": "sessionStarted", "harness": "antigravity" }), 7, &who);
            merge.journal(5, &done, 8, &who);
            let second = merge.take().unwrap();
            assert_eq!(started_member(&second.pieces), [member], "{steer}");
            assert_eq!(second.answered, [steer.to_owned()]);
            assert!(!merge.state().waiting_member, "taken by the turn that began");
        }

        // A member's message shown while no turn runs says so too.
        let (mut merge, mut who, _) = setup();
        who.hub = vec![("sm2".into(), "go".into())];
        merge.transcript(&user("sm2", "go", None), 1, &who);
        merge.journal(1, &json!({ "type": "textDelta", "text": "a" }), 2, &who);
        assert_eq!(started_member(&merge.take().unwrap().pieces), [true]);
        // Kept with the state: a state from before reads as none.
        let old: MergeState = serde_json::from_str("{}").unwrap();
        assert!(!old.waiting_member);
        assert!(!serde_json::to_string(&MergeState::default()).unwrap().contains("waiting_member"));
    }

    /// The hub's own steer (sent as from the thread itself) is never put in
    /// early, whoever asks: it can miss its turn.
    #[test]
    fn the_hubs_own_steer_is_never_put_in_early() {
        let (mut merge, mut who, _) = setup();
        who.hub = vec![("m1".into(), "first".into()), ("sh1".into(), "nudge".into())];
        merge.transcript(&user("m1", "first", None), 1, &who);
        merge.journal(1, &json!({ "type": "textDelta", "text": "a" }), 2, &who);
        merge.take();
        merge.steered("sh1", 3, &who);
        assert!(merge.take().is_none());
        assert!(merge.state().early_steers.is_empty());
    }

    /// The transcript showed the steer before the node said it accepted it:
    /// it is in the list once, from the transcript, and saying it adds
    /// nothing. Neither does a message the node never noted, nor one that
    /// starts a turn.
    #[test]
    fn a_steer_the_transcript_showed_first_is_not_put_in_again() {
        let (mut merge, mut who, _) = setup();
        who.hub = vec![("m1".into(), "first".into()), ("s1".into(), "steer".into()), ("m2".into(), "second".into())];
        merge.transcript(&user("m1", "first", None), 1, &who);
        merge.journal(1, &json!({ "type": "textDelta", "text": "a" }), 2, &who);
        merge.transcript(&user("s1", "steer", Some("m1")), 3, &who);
        merge.steered("s1", 4, &who);
        merge.steered("unknown", 5, &who);
        merge.steered("m2", 6, &who);
        merge.journal(2, &json!({ "type": "done", "status": "completed" }), 7, &who);
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["message:first", "started", "text:a", "message:steer", "ended:Completed"]);
        assert_eq!(batch.seen, ["m1", "s1"]);
        assert_eq!(batch.arrived, ["m1", "s1"]);
        assert_eq!(batch.answered, ["m1", "s1"]);
        assert!(merge.state().early_steers.is_empty());
    }

    /// What the merge keeps outlives the node: a steer put in early is still
    /// known after a restart, and the transcript showing it then adds no
    /// copy. A state kept by a node from before reads with none.
    #[test]
    fn steers_put_in_early_outlive_a_restart() {
        let (mut merge, mut who, thread) = setup();
        who.hub = vec![("m1".into(), "first".into()), ("s1".into(), "steer".into())];
        merge.transcript(&user("m1", "first", None), 1, &who);
        merge.journal(1, &json!({ "type": "textDelta", "text": "a" }), 2, &who);
        merge.steered("s1", 3, &who);
        let kept = merge.take().unwrap();
        let state: MergeState = serde_json::from_str(&kept.state).unwrap();
        assert_eq!(state.early_steers, ["s1"]);
        assert_eq!(&state, merge.state());

        let mut again = Merge::new(thread, None, state, HashSet::from(["m1".to_owned(), "s1".to_owned()]));
        let whole = json!({ "reset": [
            { "id": "m1", "role": "user", "parts": [{ "kind": "text", "text": "first" }] },
            { "id": "s1", "role": "user", "parts": [{ "kind": "text", "text": "steer" }] },
        ] });
        again.transcript(&whole, 4, &who);
        let batch = again.take().unwrap();
        assert!(batch.pieces.is_empty(), "{:?}", kinds(&batch.pieces));
        assert_eq!(batch.arrived, ["s1"]);
        assert!(again.state().early_steers.is_empty());
        assert!(again.state().in_turn.contains(&"s1".to_owned()));

        // A state from before early steers.
        let old: MergeState = serde_json::from_str(r#"{"seq":4,"block":2,"journal":3,"turn_open":true,"waiting":[],"in_turn":["m1"]}"#).unwrap();
        assert!(old.early_steers.is_empty());
        assert_eq!(old.seq, 4);
        // And none is written while there is none.
        assert!(!serde_json::to_string(&MergeState::default()).unwrap().contains("early_steers"));
    }

    #[test]
    fn an_end_with_no_turn_open_and_nothing_waiting_adds_nothing() {
        let (mut merge, who, _) = setup();
        merge.transcript(&json!({ "reset": [] }), 1, &who);
        merge.transcript(&user("m1", "hello", None), 2, &who);
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "p", "model": "m" }), 3, &who);
        merge.journal(2, &json!({ "type": "textDelta", "text": "hi" }), 4, &who);
        merge.journal(3, &json!({ "type": "done", "status": "completed" }), 5, &who);
        // The thread's processes are stopped: the engine writes an end again.
        merge.journal(4, &json!({ "type": "done", "status": "interrupted" }), 6, &who);
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["message:hello", "started", "text:hi", "ended:Completed"]);

        // A later turn in the same session names the harness again.
        merge.transcript(&user("m2", "again", Some("m1")), 7, &who);
        merge.journal(5, &json!({ "type": "textDelta", "text": "yes" }), 8, &who);
        merge.journal(6, &json!({ "type": "done", "status": "completed" }), 9, &who);
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["message:again", "started", "text:yes", "ended:Completed"]);
        match &batch.pieces[1].turn {
            Some(TurnMark::Started { harness, model, .. }) => assert_eq!((harness.as_deref(), model.as_deref()), (Some("p"), None)),
            other => panic!("{other:?}"),
        }

        // A message that waits for a turn that never starts is still answered.
        merge.transcript(&user("m3", "once more", Some("m2")), 10, &who);
        merge.journal(7, &json!({ "type": "done", "status": "interrupted" }), 11, &who);
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["message:once more", "started", "ended:Interrupted"]);
    }

    #[test]
    fn a_call_never_shown_as_returned_is_closed_when_the_turn_ends() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "c1", "call": { "kind": "mcp", "server": "s", "tool": "t" } }), 1, &who);
        merge.journal(2, &json!({ "type": "done", "status": "completed" }), 2, &who);
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["started", "action:Using S: t:Running", "action:Used S: t:Done", "ended:Completed"]);
        assert!(batch.pieces[2].detail.as_ref().unwrap().closed_by_node);
        assert!(merge.state().actions.is_empty());
    }

    fn exec(id: &str) -> Value {
        json!({ "type": "toolCall", "id": id, "call": { "kind": "exec", "command": format!("run {id}") } })
    }

    fn read(id: &str) -> Value {
        json!({ "type": "toolCall", "id": id, "call": { "kind": "readFile", "path": "a.rs" } })
    }

    fn returned(id: &str) -> Value {
        json!({ "type": "toolResult", "id": id, "isError": false, "output": "ok" })
    }

    fn action_states(pieces: &[EntryFrame]) -> Vec<String> {
        kinds(pieces).into_iter().filter(|k| k.starts_with("action:")).collect()
    }

    /// A merge whose session was started on `harness` (none: no session
    /// start was read).
    fn on_harness(harness: Option<&str>) -> (Merge, Who) {
        let (mut merge, who, _) = setup();
        if let Some(harness) = harness {
            merge.journal(1, &json!({ "type": "sessionStarted", "harness": harness, "model": "m" }), 1, &who);
            assert_eq!(merge.state().harness.as_deref(), Some(harness));
        }
        (merge, who)
    }

    /// B132: a foreground command, and commands run side by side, hold a
    /// message while they run: a sibling ending, or a file read opening and
    /// closing beside them, is no sign the harness went on.
    #[test]
    fn a_foreground_command_and_parallel_commands_hold_a_message() {
        let (mut merge, who) = on_harness(Some("antigravity"));
        merge.journal(2, &exec("a"), 2, &who);
        assert!(merge.action_in_progress(), "a foreground command holds");
        merge.journal(3, &exec("b"), 3, &who);
        assert!(merge.action_in_progress());
        merge.journal(4, &returned("b"), 4, &who);
        assert!(merge.action_in_progress(), "a sibling ending does not background the other");
        merge.journal(5, &read("r1"), 5, &who);
        merge.journal(6, &returned("r1"), 6, &who);
        assert!(merge.action_in_progress(), "a read beside it does not background it");
        assert!(!merge.state().actions["a"].backgrounded);
        merge.journal(7, &returned("a"), 7, &who);
        assert!(!merge.action_in_progress());
    }

    /// B132 Review 1 P1-1 (journal `81aac840` seq 82-87): agy starts one
    /// response's calls as they stream in. A and B start, B returns, C starts
    /// and returns: A is still the turn's and holds a message until it
    /// returns itself.
    #[test]
    fn a_command_holds_through_siblings_that_start_and_return() {
        let (mut merge, who) = on_harness(Some("antigravity"));
        merge.journal(2, &exec("a"), 2, &who);
        merge.journal(3, &exec("b"), 3, &who);
        merge.journal(4, &returned("b"), 4, &who);
        merge.journal(5, &exec("c"), 5, &who);
        assert!(merge.action_in_progress());
        merge.journal(6, &returned("c"), 6, &who);
        assert!(merge.action_in_progress(), "a is still running in the foreground");
        merge.journal(
            7,
            &json!({ "type": "toolCall", "id": "e", "call": { "kind": "editFile", "path": "a.rs" } }),
            7,
            &who,
        );
        merge.journal(8, &returned("e"), 8, &who);
        assert!(merge.action_in_progress(), "nor does any later call background it");
        assert!(!merge.state().actions["a"].backgrounded);
        merge.journal(9, &returned("a"), 9, &who);
        assert!(!merge.action_in_progress());
    }

    /// B132: the Antigravity model speaking (or thinking) past an open
    /// command means the command went to the background: it no longer holds
    /// a message, but its chip is shown running until it really returns.
    #[test]
    fn an_agy_command_the_model_spoke_past_no_longer_holds_but_shows_running() {
        for kind in ["textDelta", "reasoningDelta"] {
            let (mut merge, who) = on_harness(Some("antigravity"));
            merge.journal(2, &exec("a"), 2, &who);
            merge.journal(3, &json!({ "type": kind, "text": "  " }), 3, &who);
            assert!(merge.action_in_progress(), "{kind}: blank text says nothing");
            merge.journal(4, &json!({ "type": kind, "text": "while that runs" }), 4, &who);
            assert!(!merge.action_in_progress(), "{kind}: the model went on past the command");
            assert!(merge.state().actions["a"].backgrounded);
            assert!(merge.turn_open());
            let batch = merge.take().unwrap();
            assert!(action_states(&batch.pieces).iter().all(|k| k.ends_with(":Running")), "{kind}: still shown running");
            // A read opened past it still holds until it returns.
            merge.journal(5, &read("r"), 5, &who);
            assert!(merge.action_in_progress(), "{kind}: an open read holds");
            merge.journal(6, &returned("r"), 6, &who);
            assert!(!merge.action_in_progress());
            merge.journal(7, &returned("a"), 7, &who);
            let batch = merge.take().unwrap();
            assert!(action_states(&batch.pieces).iter().any(|k| k.ends_with(":Done")), "{kind}: its real return ends it");
            assert!(merge.state().actions.is_empty());
        }
    }

    /// B132 Review 1 P2-1: every other harness's commands hold a message
    /// until they return, whatever its model says meanwhile (Codex streams
    /// reasoning over its own background runs; the B79 recovery must still
    /// reach a message held behind a hung command). So does a session whose
    /// harness was never read.
    #[test]
    fn other_harnesses_commands_hold_whatever_their_model_says() {
        for harness in [Some("codex"), Some("pi"), Some("claude-code"), None] {
            for kind in ["textDelta", "reasoningDelta"] {
                let (mut merge, who) = on_harness(harness);
                merge.journal(2, &exec("a"), 2, &who);
                merge.journal(3, &json!({ "type": kind, "text": "while that runs" }), 3, &who);
                assert!(merge.action_in_progress(), "{harness:?} {kind}: the command still holds");
                assert!(!merge.state().actions["a"].backgrounded, "{harness:?} {kind}");
                merge.journal(4, &returned("a"), 4, &who);
                assert!(!merge.action_in_progress(), "{harness:?} {kind}");
            }
        }
    }

    /// A subagent's words are its own, never the model going on past the
    /// parent's command.
    #[test]
    fn a_subagent_speaking_does_not_background_the_parents_command() {
        let (mut merge, who) = on_harness(Some("antigravity"));
        merge.journal(2, &exec("a"), 2, &who);
        merge.journal(
            3,
            &json!({ "type": "subagent", "parentToolUseId": "x", "event": { "type": "textDelta", "text": "child words" } }),
            3,
            &who,
        );
        assert!(merge.action_in_progress());
        assert!(!merge.state().actions["a"].backgrounded);
    }

    /// State kept before B132 reads as it was: nothing backgrounded.
    #[test]
    fn an_open_action_kept_before_b132_reads_with_nothing_backgrounded() {
        let old: OpenAction = serde_json::from_str(r#"{"block":3,"label":"ls","tool":"exec"}"#).unwrap();
        assert!(!old.is_exec && !old.backgrounded);
        let state: MergeState = serde_json::from_str(
            r#"{"seq":4,"block":2,"journal":3,"turn_open":true,"waiting":[],"in_turn":[],"harness":"antigravity","actions":{"c1":{"block":3,"label":"ls","tool":"exec"}}}"#,
        )
        .unwrap();
        let (_, _, thread) = setup();
        let merge = Merge::new(thread, None, state, HashSet::new());
        assert!(merge.action_in_progress(), "an old open call still holds");
        // Nothing new is written for a call none of it applies to.
        let json = serde_json::to_value(&old).unwrap();
        assert!(json.get("backgrounded").is_none() && json.get("is_exec").is_none());
        // A call kept by a node from before has one label for both tenses.
        assert_eq!((old.done_label.as_deref(), old.settled_label().as_str(), old.category, old.tool_id.as_deref(), old.visibility), (None, "ls", None, None, None));
        for absent in ["done_label", "category", "tool_id", "visibility", "command"] {
            assert!(json.get(absent).is_none(), "{absent} is left out");
        }
        // One kept without a label at all still reads.
        let bare: OpenAction = serde_json::from_str(r#"{"block":3,"tool":"exec"}"#).unwrap();
        assert_eq!(bare.label, "");
    }

    /// A call reads as the narrator says it: its running words while it
    /// runs, its settled ones once it returned, with its kind and its tool's
    /// id beside them. Plumbing alone is marked so; a call that is not says
    /// nothing of it.
    #[test]
    fn a_call_carries_its_narrated_words_kind_and_tool() {
        let (mut merge, who, _) = setup();
        let call = |id: &str, call: Value| json!({ "type": "toolCall", "id": id, "call": call });
        merge.journal(1, &call("c1", json!({ "kind": "readFile", "path": "/Volumes/External/pill/pill/client/app/src/thread/blocks.ts" })), 1, &who);
        merge.journal(2, &json!({ "type": "toolResult", "id": "c1", "isError": false }), 2, &who);
        merge.journal(3, &call("c2", json!({ "kind": "readFile", "path": "/x/.system_generated/steps/4/output.txt" })), 3, &who);
        let kept = serde_json::to_value(&merge.state().actions["c2"]).unwrap();
        assert_eq!((kept["label"].as_str(), kept["done_label"].as_str(), kept["category"].as_str(), kept["tool_id"].as_str(), kept["visibility"].as_str()), (Some("Reading tool output"), Some("Read tool output"), Some("read"), Some("read_file"), Some("internal")));
        merge.journal(4, &json!({ "type": "toolResult", "id": "c2", "isError": true }), 4, &who);
        merge.journal(5, &call("c3", json!({ "kind": "exec", "command": "cargo test -p pill-node", "description": "Run the node tests" })), 5, &who);
        let command = merge.state().actions["c3"].clone();
        assert_eq!((command.command.as_deref(), command.visibility), (Some("cargo test -p pill-node"), None), "the command as given is kept beside its words");
        merge.journal(6, &json!({ "type": "done", "status": "completed" }), 6, &who);
        let batch = merge.take().unwrap();
        let actions: Vec<_> = batch
            .pieces
            .iter()
            .filter_map(|p| match &p.entry {
                Some(EntryBody::Action { label, state, category, tool_id, visibility, .. }) => Some((label.as_str(), *state, *category, tool_id.as_deref(), *visibility)),
                _ => None,
            })
            .collect();
        let (read, internal, run) = (Some(ActionCategory::Read), Some(ActionVisibility::Internal), Some(ActionCategory::Run));
        assert_eq!(
            actions,
            [
                ("Reading blocks.ts", ActionState::Running, read, Some("read_file"), None),
                ("Read blocks.ts", ActionState::Done, read, Some("read_file"), None),
                ("Reading tool output", ActionState::Running, read, Some("read_file"), internal),
                ("Read tool output", ActionState::Failed, read, Some("read_file"), internal),
                ("Running the node tests", ActionState::Running, run, Some("exec"), None),
                ("Ran the node tests", ActionState::Done, run, Some("exec"), None),
            ]
        );
        // The raw name is still the engine's.
        assert_eq!(batch.pieces.iter().filter_map(|p| p.detail.as_ref().map(|d| d.tool.as_str())).next(), Some("readFile"));
    }

    /// A subagent's plumbing (a tool looked up, a lease renewed) is in its
    /// trace, marked so, but is no step of its and never what it is said to
    /// be doing; its last step reads done once it settled.
    #[test]
    fn a_subagents_plumbing_is_traced_but_never_counted_nor_said_as_its_last() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Fix it" } }), 1, &who);
        let step = |id: &str, call: Value| nested("a1", json!({ "type": "toolCall", "id": id, "call": call }));
        merge.journal(2, &step("n1", json!({ "kind": "readFile", "path": "src/a.rs" })), 2, &who);
        merge.journal(3, &step("n2", json!({ "kind": "unknown", "name": "ToolSearch", "input": {} })), 3, &who);
        merge.journal(4, &step("n3", json!({ "kind": "mcp", "server": "pill", "tool": "item_renew", "input": {} })), 4, &who);
        merge.flush_text();
        let live = merge.take().unwrap();
        let run = run_of(live.pieces.last().unwrap()).unwrap();
        assert_eq!((run.steps, run.last.as_deref()), (1, Some("Reading a.rs")));
        let calls: Vec<_> = trace_of(&live.pieces).into_iter().filter(|item| item.kind == SubagentTraceKind::ToolCall).map(|item| (item.label, item.category, item.visibility)).collect();
        let internal = Some(ActionVisibility::Internal);
        assert_eq!(
            calls,
            [
                (Some("Read a.rs".to_owned()), Some(ActionCategory::Read), None),
                (Some("Looked up tools".to_owned()), Some(ActionCategory::Search), internal),
                (Some("Renewed a task claim".to_owned()), Some(ActionCategory::Task), internal),
            ]
        );
        merge.journal(5, &json!({ "type": "toolResult", "id": "a1", "isError": false }), 5, &who);
        let done = merge.take().unwrap();
        let run = run_of(done.pieces.last().unwrap()).unwrap();
        assert_eq!((run.steps, run.last.as_deref()), (1, Some("Read a.rs")), "settled: its last step reads done");
    }

    /// A call said as a step and then as plumbing (its spilled output's
    /// path came later) is a step no more; one said as plumbing and then as
    /// a step counts once. Plumbing takes no room among the calls counted.
    #[test]
    fn a_call_counts_as_what_it_is_said_to_be_last() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Fix it" } }), 1, &who);
        let step = |id: &str, call: Value| nested("a1", json!({ "type": "toolCall", "id": id, "call": call }));
        merge.journal(2, &step("n1", json!({ "kind": "readFile", "path": "" })), 2, &who);
        merge.journal(3, &step("n1", json!({ "kind": "readFile", "path": "/x/.system_generated/steps/3/output.txt" })), 3, &who);
        merge.journal(4, &step("n2", json!({ "kind": "unknown", "name": "ToolSearch", "input": {} })), 4, &who);
        merge.journal(5, &step("n2", json!({ "kind": "readFile", "path": "src/b.rs" })), 5, &who);
        merge.journal(6, &step("n3", json!({ "kind": "unknown", "name": "ToolSearch", "input": {} })), 6, &who);
        merge.flush_text();
        let run = run_of(merge.take().unwrap().pieces.last().unwrap()).unwrap();
        assert_eq!((run.steps, run.last.as_deref()), (1, Some("Reading b.rs")));
        assert_eq!(merge.state().actions["a1"].seen.len(), 1, "plumbing takes no room among the calls counted");
    }

    /// A step said as plumbing after a piece already carried it (its trace
    /// step gone from what waits) is no longer what its run is said to be
    /// doing, at the top and in the subagent it is of.
    #[test]
    fn a_step_said_as_plumbing_after_it_was_carried_is_no_last() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Fix it" } }), 1, &who);
        let step = |id: &str, call: Value| nested("a1", json!({ "type": "toolCall", "id": id, "call": call }));
        merge.journal(2, &step("n1", json!({ "kind": "readFile", "path": "src/a.rs" })), 2, &who);
        merge.journal(3, &step("n2", json!({ "kind": "readFile", "path": "" })), 3, &who);
        merge.flush_text();
        let live = merge.take().unwrap();
        let run = run_of(live.pieces.last().unwrap()).unwrap();
        assert_eq!((run.steps, run.last.as_deref()), (2, Some("Reading file")));
        assert!(merge.state().actions["a1"].trace.pending.is_empty(), "carried: nothing of it waits");
        // Its spilled output's path comes later: it was plumbing.
        merge.journal(4, &step("n2", json!({ "kind": "readFile", "path": "/x/.system_generated/steps/3/output.txt" })), 4, &who);
        merge.flush_text();
        let run = run_of(merge.take().unwrap().pieces.last().unwrap()).unwrap();
        assert_eq!((run.steps, run.last.as_deref()), (1, None), "no longer its last, though carried");
        // A step said again as a step keeps its words.
        merge.journal(5, &step("n3", json!({ "kind": "readFile", "path": "src/c.rs" })), 5, &who);
        merge.journal(6, &step("n3", json!({ "kind": "readFile", "path": "src/c.rs" })), 6, &who);
        merge.flush_text();
        let run = run_of(merge.take().unwrap().pieces.last().unwrap()).unwrap();
        assert_eq!((run.steps, run.last.as_deref()), (2, Some("Reading c.rs")));
        let labeled = &merge.state().actions["a1"].labeled;
        assert!(labeled.len() <= MAX_LABELED_STEPS && !labeled.iter().any(|(key, _)| key.ends_with("/n2")), "plumbing keeps no words: {labeled:?}");
    }

    /// Plumbing a subagent does after its call returned is no work: the
    /// call is never said running again for it.
    #[test]
    fn plumbing_after_a_call_returned_reopens_nothing() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent", "input": { "message": "Watch the logs" } } }), 1, &who);
        merge.journal(2, &json!({ "type": "toolResult", "id": "a1", "isError": false, "output": "spawned" }), 2, &who);
        merge.take();
        merge.journal(3, &nested("a1", json!({ "type": "toolCall", "id": "n1", "call": { "kind": "unknown", "name": "ToolSearch", "input": {} } })), 3, &who);
        merge.flush_text();
        assert!(!merge.state().returned["a1"].reopened, "plumbing is no work");
        if let Some(batch) = merge.take() {
            assert!(batch.pieces.iter().all(|p| !matches!(&p.entry, Some(EntryBody::Action { state: ActionState::Running, .. }))), "never said running again");
        }
        // A real step after it is work: said running again.
        merge.journal(4, &nested("a1", json!({ "type": "toolCall", "id": "n2", "call": { "kind": "exec", "command": "ls" } })), 4, &who);
        merge.flush_text();
        assert!(merge.state().returned["a1"].reopened);
    }

    #[test]
    fn a_call_that_started_a_helper_is_marked_returned_after_the_helper_ends() {
        let (mut merge, who, _) = setup();
        let helper = who.other.clone();
        merge.journal(1, &json!({ "type": "toolCall", "id": "c1", "call": { "kind": "mcp", "server": "s", "tool": "start" } }), 1, &who);
        // The call waits for the hub's leave: an action in progress.
        assert!(merge.action_in_progress());
        merge.helper(&helper, Progress::Running, 2);
        // The thread runs, so the call has returned, though the list keeps
        // it open: a message for the turn is not held behind it.
        assert!(!merge.action_in_progress());
        merge.helper(&helper, Progress::Running, 3); // told twice, said once
        merge.close_returned(1_000, 500); // still running: nothing closes
        merge.helper(&helper, Progress::Done, 2_000);
        assert!(!merge.action_in_progress());
        merge.close_returned(2_100, 500); // too soon after it ended
        merge.close_returned(2_600, 500);
        let batch = merge.take().unwrap();
        assert_eq!(
            kinds(&batch.pieces),
            ["started", "action:Starting another thread:Running", "helper:Running", "helper:Done", "action:Started another thread:Done"]
        );
        assert_eq!(batch.pieces[2].block, batch.pieces[3].block);
        assert!(batch.pieces[4].detail.as_ref().unwrap().closed_by_node);
    }

    fn run_of(piece: &EntryFrame) -> Option<SubagentRun> {
        match &piece.entry {
            Some(EntryBody::Action { subagent, .. }) => subagent.clone(),
            _ => None,
        }
    }

    fn nested(parent: &str, event: Value) -> Value {
        json!({ "type": "subagent", "parentToolUseId": parent, "event": event })
    }

    #[test]
    fn a_harness_subagent_shows_live_under_its_call_before_the_turn_ends() {
        let (mut merge, who, _) = setup();
        let spawn = json!({ "kind": "unknown", "name": "Agent: Scan the repo", "input": { "description": "Scan the repo", "model": "haiku" } });
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": spawn }), 1, &who);
        merge.journal(2, &nested("a1", json!({ "type": "textDelta", "text": "looking" })), 2, &who);
        merge.journal(3, &nested("a1", json!({ "type": "toolCall", "id": "n1", "call": { "kind": "readFile", "path": "src/lib.rs" } })), 3, &who);
        merge.journal(4, &nested("a1", json!({ "type": "toolResult", "id": "n1", "isError": false })), 4, &who);
        // A subagent's own subagent counts toward the call at the top.
        let deeper = nested("a1", json!({ "type": "subagent", "parentToolUseId": "n9", "event": { "type": "toolCall", "id": "n2", "call": { "kind": "exec", "command": "cargo test" } } }));
        merge.journal(5, &deeper, 5, &who);
        merge.journal(6, &nested("a1", json!({ "type": "subagent", "parentToolUseId": "n9", "event": { "type": "toolResult", "id": "n2", "isError": true } })), 6, &who);
        // Its own subagent's end is not its end.
        merge.journal(7, &nested("a1", json!({ "type": "subagent", "parentToolUseId": "n9", "event": { "type": "done", "status": "completed" } })), 7, &who);
        assert!(merge.has_progress_waiting(), "progress waits for the next cut");
        // Traffic for an ordinary call never makes it a subagent.
        merge.journal(8, &json!({ "type": "toolCall", "id": "c1", "call": { "kind": "exec", "command": "ls" } }), 8, &who);
        merge.journal(9, &json!({ "type": "subagent", "parentToolUseId": "c1", "event": { "type": "toolCall", "id": "x", "call": { "kind": "exec", "command": "rm" } } }), 9, &who);
        // Said once, however many steps came since: here by the next call's start.
        merge.flush_text();
        assert!(!merge.has_progress_waiting());
        let live = merge.take().unwrap();
        assert_eq!(
            kinds(&live.pieces),
            [
                "started",
                "action:Agent: Scan the repo:Running",
                // The ordinary call closed nothing: its start said the spawn's progress so far.
                "action:Agent: Scan the repo:Running",
                "action:Listing files:Running",
            ]
        );
        let first = run_of(&live.pieces[1]).expect("a spawn says it is a subagent from its first piece");
        assert_eq!((first.task.as_str(), first.model.as_deref(), first.steps), ("Scan the repo", Some("haiku"), 0));
        let now = run_of(&live.pieces[2]).unwrap();
        assert_eq!((now.steps, now.failed, now.last.as_deref()), (2, 1, Some("Running Rust tests")));
        assert!(live.pieces[1..3].iter().all(|p| p.open && p.block == live.pieces[1].block), "said again in place, open");
        assert!(live.pieces[1].detail.as_ref().is_some_and(|d| d.input.is_some()), "its first piece says what it was given");
        // Progress carries beside it only what its subagent did since: never what it was given.
        let traced = live.pieces[2].detail.as_ref().expect("progress carries its trace");
        assert!(traced.input.is_none() && traced.output.is_none());
        let steps: Vec<_> = traced.subagent_trace.iter().map(|item| (item.kind, item.subagent_id.as_deref())).collect();
        assert_eq!(
            steps,
            [
                (SubagentTraceKind::Reply, None),
                (SubagentTraceKind::ToolCall, None),
                (SubagentTraceKind::ToolResult, None),
                (SubagentTraceKind::ToolCall, Some("n9")),
                (SubagentTraceKind::ToolResult, Some("n9")),
                (SubagentTraceKind::Done, Some("n9")),
            ]
        );
        assert!(run_of(&live.pieces[3]).is_none());
        // Its call returns: the subagent is done, and keeps what it did.
        merge.journal(10, &json!({ "type": "toolResult", "id": "a1", "isError": false, "output": "Found 3 files" }), 10, &who);
        let done = merge.take().unwrap();
        assert_eq!(kinds(&done.pieces), ["action:Agent: Scan the repo:Done"]);
        assert_eq!(run_of(&done.pieces[0]).unwrap().steps, 2);
        assert!(!done.pieces[0].open);
    }

    fn script(name: &str, code: &str) -> Value {
        json!({ "kind": "unknown", "name": name, "input": { "code": code } })
    }

    fn code_mode_of(piece: &EntryFrame) -> (Vec<String>, Vec<CodeModeStepSummary>, Vec<String>) {
        match &piece.entry {
            Some(EntryBody::Action { inner_tools, inner_calls, created_entities, .. }) => (inner_tools.clone(), inner_calls.clone(), created_entities.clone()),
            other => panic!("not an action: {other:?}"),
        }
    }

    const MADE: &str = "itm_01MAD0GZGP9Z96J416DGX071XS";

    /// The tools a Code Mode script calls, by every harness's name for Code
    /// Mode, are steps of its call: said live on its one row, never rows of
    /// their own, with what they made, how each went and how long it took,
    /// and each whole in the call's detail.
    #[test]
    fn a_code_mode_scripts_tools_are_steps_of_its_call_never_rows_of_their_own() {
        for name in ["codemode", "execute", "REPL", "Poll", "code_mode", "exec"] {
            let (mut merge, who, _) = setup();
            merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script(name, "await tools.read({ path: 'a' })") }), 1, &who);
            merge.journal(2, &nested("cm", json!({ "type": "toolCall", "id": "s1", "call": { "kind": "readFile", "path": "src/a.rs" } })), 2, &who);
            merge.journal(3, &nested("cm", json!({ "type": "toolResult", "id": "s1", "isError": false, "output": "fn a() {}" })), 5, &who);
            assert!(merge.has_progress_waiting(), "{name}: a step is said with the next cut");
            merge.flush_text();
            let live = merge.take().unwrap();
            let running = live.pieces.last().unwrap();
            assert!(running.open, "{name}: said again, running");
            let (tools, calls, _) = code_mode_of(running);
            assert_eq!(tools, ["read_file"], "{name}");
            assert_eq!((calls[0].ok, calls[0].duration_ms, calls[0].path.as_deref()), (Some(true), Some(3), Some("src/a.rs")), "{name}");
            assert!(running.detail.as_ref().is_none_or(|d| d.code_mode_calls.is_empty()), "{name}: a running piece carries no steps whole");

            merge.journal(4, &nested("cm", json!({ "type": "toolCall", "id": "s2", "call": { "kind": "mcp", "server": "pill", "tool": "item_file", "input": { "title": "x" } } })), 6, &who);
            merge.journal(5, &nested("cm", json!({ "type": "toolResult", "id": "s2", "isError": false, "output": format!("filed {MADE} and {MADE}") })), 7, &who);
            merge.journal(6, &nested("cm", json!({ "type": "toolCall", "id": "s3", "call": { "kind": "readFile", "path": "src/b.rs" } })), 8, &who);
            merge.journal(7, &nested("cm", json!({ "type": "toolResult", "id": "s3", "isError": true, "output": "no such file" })), 9, &who);
            merge.journal(8, &json!({ "type": "toolResult", "id": "cm", "isError": false, "output": "done" }), 10, &who);
            let batch = merge.take().unwrap();
            let blocks: HashSet<u64> = batch.pieces.iter().chain(&live.pieces).filter(|p| matches!(p.entry, Some(EntryBody::Action { .. }))).map(|p| p.block).collect();
            assert_eq!(blocks.len(), 1, "{name}: one row, no step a row of its own");
            let last = batch.pieces.last().unwrap();
            let Some(EntryBody::Action { label, state, tool_id, .. }) = &last.entry else { panic!("{last:?}") };
            assert_eq!((*state, tool_id.as_deref()), (ActionState::Done, Some(name)), "{name}");
            assert!(label.starts_with("Read 2 files and "), "{name}: said by its steps: {label}");
            let (tools, calls, made) = code_mode_of(last);
            assert_eq!(tools, ["read_file", "item_file"], "{name}: each tool once, as first called");
            assert_eq!(calls.iter().map(|c| c.ok).collect::<Vec<_>>(), [Some(true), Some(true), Some(false)], "{name}");
            assert_eq!(made, [MADE], "{name}: what it made, once");
            let detail = last.detail.as_ref().unwrap();
            assert_eq!(detail.output.as_deref(), Some("done"));
            assert_eq!(detail.code_mode_calls.len(), 3, "{name}: its closing piece says them all");
            assert_eq!(detail.code_mode_calls[2].error.as_deref(), Some("no such file"));
            assert!(detail.code_mode_calls[1].output.as_deref().is_some_and(|out| out.contains(MADE)));
            assert!(detail.code_mode_calls[1].input.is_some());
            let mid: Vec<&EntryFrame> = live.pieces.iter().chain(&batch.pieces[..batch.pieces.len() - 1]).collect();
            assert!(mid.iter().all(|p| p.detail.as_ref().is_none_or(|d| d.code_mode_calls.is_empty())), "{name}: no piece but the closing one carries them");
        }
    }

    /// Only a step of a creating tool makes chips, as the same call made
    /// directly would: the kinds it makes first, then others its answer
    /// names, at most four a step. A script that only reads (the board,
    /// items, threads) makes none, whatever ids its steps returned.
    #[test]
    fn only_a_creating_step_makes_chips() {
        const THREAD: &str = "thr_01MAD0GZGP9Z96J416DGX071XT";
        const OUTCOME: &str = "out_01MAD0GZGP9Z96J416DGX071XV";
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script("codemode", "await tools.pill.board_read({})") }), 1, &who);
        let read = |id: &str, tool: &str| nested("cm", json!({ "type": "toolCall", "id": id, "call": { "kind": "mcp", "server": "pill", "tool": tool, "input": {} } }));
        merge.journal(2, &read("s1", "board_read"), 2, &who);
        merge.journal(3, &nested("cm", json!({ "type": "toolResult", "id": "s1", "isError": false, "output": format!("{MADE} by {THREAD}") })), 3, &who);
        merge.journal(4, &read("s2", "items_list"), 4, &who);
        merge.journal(5, &nested("cm", json!({ "type": "toolResult", "id": "s2", "isError": false, "output": MADE })), 5, &who);
        // A result of a step never said: nothing of the call's.
        merge.journal(6, &nested("cm", json!({ "type": "toolResult", "id": "ghost", "isError": false, "output": MADE })), 6, &who);
        merge.journal(7, &json!({ "type": "toolResult", "id": "cm", "isError": false }), 7, &who);
        let (_, _, made) = code_mode_of(merge.take().unwrap().pieces.last().unwrap());
        assert!(made.is_empty(), "a script that only read makes nothing: {made:?}");

        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script("execute", "await tools.pill.item_file({})") }), 1, &who);
        merge.journal(2, &nested("cm", json!({ "type": "toolCall", "id": "s1", "call": { "kind": "mcp", "server": "pill", "tool": "item_file", "input": { "outcome": OUTCOME } } })), 2, &who);
        merge.journal(3, &nested("cm", json!({ "type": "toolResult", "id": "s1", "isError": false, "output": format!("{THREAD} filed {MADE}") })), 3, &who);
        // A creating step that failed makes nothing.
        merge.journal(4, &nested("cm", json!({ "type": "toolCall", "id": "s2", "call": { "kind": "mcp", "server": "pill", "tool": "ask_raise", "input": {} } })), 4, &who);
        merge.journal(5, &nested("cm", json!({ "type": "toolResult", "id": "s2", "isError": true, "output": "ask_01MAD0GZGP9Z96J416DGX071XW refused" })), 5, &who);
        merge.journal(6, &json!({ "type": "toolResult", "id": "cm", "isError": false }), 6, &who);
        let (_, _, made) = code_mode_of(merge.take().unwrap().pieces.last().unwrap());
        assert_eq!(made, [MADE, THREAD], "the item it filed first, then what its answer named; never what it was only given");

        assert_eq!(created_ids("outcome_propose", &format!("ask_01MAD0GZGP9Z96J416DGX071XW for {OUTCOME}"), None), ["ask_01MAD0GZGP9Z96J416DGX071XW", OUTCOME], "both of its kinds, as its answer names them");
        assert_eq!(created_ids("outcome_create", "", Some(&json!({ "parent": OUTCOME }))), [OUTCOME], "an id of its kind it was given");
        assert!(created_ids("board_read", MADE, None).is_empty());
        let many = (0..6).map(|n| format!("itm_01MAD0GZGP9Z96J416DGX071X{n}")).collect::<Vec<_>>().join(" ");
        assert_eq!(created_ids("item_file", &many, None).len(), CREATED_PER_STEP);
    }

    /// A creating step that went well but said no output of its own (as
    /// OpenCode's `execute` says its steps) makes the chips its call's own
    /// answer names; one that said what it made, or failed, is never read
    /// from it again; a failed call's answer makes none.
    #[test]
    fn a_creating_step_with_no_output_of_its_own_makes_chips_from_its_calls_answer() {
        const OTHER: &str = "itm_01MAD0GZGP9Z96J416DGX071XQ";
        for (failed, expected) in [(false, vec![MADE]), (true, Vec::new())] {
            let (mut merge, who, _) = setup();
            merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script("execute", "await tools.pill.item_file({})") }), 1, &who);
            // As OpenCode says its steps: a call and its end, with no output.
            merge.journal(2, &nested("cm", json!({ "type": "toolCall", "id": "cm:0", "call": { "kind": "mcp", "server": "pill", "tool": "item_file", "input": { "title": "A" } } })), 2, &who);
            merge.journal(3, &nested("cm", json!({ "type": "toolResult", "id": "cm:0", "isError": false })), 3, &who);
            // A read step that went well is never read from the answer.
            merge.journal(4, &nested("cm", json!({ "type": "toolCall", "id": "cm:1", "call": { "kind": "mcp", "server": "pill", "tool": "items_list", "input": {} } })), 4, &who);
            merge.journal(5, &nested("cm", json!({ "type": "toolResult", "id": "cm:1", "isError": false })), 5, &who);
            merge.journal(6, &json!({ "type": "toolResult", "id": "cm", "isError": failed, "output": format!("{{\"item\":\"{MADE}\"}}") }), 6, &who);
            let (_, _, made) = code_mode_of(merge.take().unwrap().pieces.last().unwrap());
            assert_eq!(made, expected, "failed: {failed}");
        }

        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script("execute", "await tools.pill.item_file({})") }), 1, &who);
        merge.journal(2, &nested("cm", json!({ "type": "toolCall", "id": "s1", "call": { "kind": "mcp", "server": "pill", "tool": "item_file", "input": {} } })), 2, &who);
        merge.journal(3, &nested("cm", json!({ "type": "toolResult", "id": "s1", "isError": false, "output": MADE })), 3, &who);
        merge.journal(4, &json!({ "type": "toolResult", "id": "cm", "isError": false, "output": format!("{MADE} and {OTHER}") }), 4, &who);
        let (_, _, made) = code_mode_of(merge.take().unwrap().pieces.last().unwrap());
        assert_eq!(made, [MADE], "a step that said what it made is never read from the answer again");
    }

    /// The answer is read only where it cannot be wrong: a script that
    /// listed items and filed one answers with several `itm_` ids, and
    /// which one it filed is a guess, so none is kept; two filing steps and
    /// two new ids keep both; an id kept already, or of a kind no unnamed
    /// step makes, never counts.
    #[test]
    fn a_scripts_answer_makes_chips_only_where_they_are_unambiguous() {
        let ids = |n: usize| (0..n).map(|k| format!("itm_01MAD0GZGP9Z96J416DGX07{k:03}")).collect::<Vec<_>>();
        let run = |steps: &[(&str, &str)], answer: String| {
            let (mut merge, who, _) = setup();
            merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script("execute", "await tools.pill.item_file({})") }), 1, &who);
            for (n, (tool, output)) in steps.iter().enumerate() {
                let id = format!("cm:{n}");
                let (call_at, result_at) = (2 + 2 * n as u64, 3 + 2 * n as u64);
                merge.journal(call_at, &nested("cm", json!({ "type": "toolCall", "id": id, "call": { "kind": "mcp", "server": "pill", "tool": tool, "input": {} } })), call_at as Millis, &who);
                let result = if output.is_empty() { json!({ "type": "toolResult", "id": id, "isError": false }) } else { json!({ "type": "toolResult", "id": id, "isError": false, "output": output }) };
                merge.journal(result_at, &nested("cm", result), result_at as Millis, &who);
            }
            merge.journal(100, &json!({ "type": "toolResult", "id": "cm", "isError": false, "output": answer }), 100, &who);
            code_mode_of(merge.take().unwrap().pieces.last().unwrap()).2
        };
        let listed = ids(5);
        let answer = json!({ "open": listed[..4], "filed": listed[4] }).to_string();
        assert!(run(&[("items_list", ""), ("item_file", "")], answer).is_empty(), "listed and filed: which it filed is a guess");
        let one = json!({ "filed": listed[0] }).to_string();
        assert_eq!(run(&[("item_file", "")], one), [listed[0].clone()], "one filing step, one new id: it");
        let two = json!({ "filed": [listed[0], listed[1]] }).to_string();
        assert_eq!(run(&[("item_file", ""), ("item_file", "")], two), [listed[0].clone(), listed[1].clone()], "two steps, two ids");
        // One step said its own; the answer's other id is the one unnamed step's.
        let said = json!({ "filed": [listed[0], listed[1]] }).to_string();
        assert_eq!(run(&[("item_file", listed[0].as_str()), ("item_file", "")], said), [listed[0].clone(), listed[1].clone()], "an id kept already never counts against the rest");
        let page = json!({ "filed": listed[0], "page": "pag_01MAD0GZGP9Z96J416DGX071XT" }).to_string();
        assert_eq!(run(&[("item_file", "")], page), [listed[0].clone()], "a kind no unnamed step makes is never read");
    }

    /// A step's answer naming the thread the call is of (`outcome_propose`
    /// says the ask and the thread it is for) never makes a chip of it: a
    /// thread never made itself. What it did make stays.
    #[test]
    fn a_thread_never_makes_a_chip_of_itself() {
        const ASK: &str = "ask_01MAD0GZGP9Z96J416DGX071XW";
        let (mut merge, who, thread) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script("codemode", "await tools.pill.outcome_propose({})") }), 1, &who);
        merge.journal(2, &nested("cm", json!({ "type": "toolCall", "id": "s1", "call": { "kind": "mcp", "server": "pill", "tool": "outcome_propose", "input": {} } })), 2, &who);
        let answer = json!({ "ask": { "id": ASK, "thread": thread.as_str() } }).to_string();
        merge.journal(3, &nested("cm", json!({ "type": "toolResult", "id": "s1", "isError": false, "output": answer })), 3, &who);
        merge.journal(4, &json!({ "type": "toolResult", "id": "cm", "isError": false, "output": answer }), 4, &who);
        let (_, _, made) = code_mode_of(merge.take().unwrap().pieces.last().unwrap());
        assert_eq!(made, [ASK], "the ask it raised, never its own thread");
    }

    /// A Code Mode step is said as a direct call of its tool is: plumbing
    /// (`tool_find`) tucked away, the integration it used for its icon
    /// (`integration_exec`, under `tool_run`, a server the hub said serves
    /// one, a built-in's own program), when it started; while it runs it
    /// says what it is doing, once it ends what it did.
    #[test]
    fn a_code_mode_step_is_said_as_a_direct_call_of_its_tool_is() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script("codemode", "await tools.pill.tool_find({})") }), 1, &who);
        let steps = [
            ("s1", json!({ "kind": "mcp", "server": "pill", "tool": "tool_find", "input": { "query": "zones" } })),
            ("s2", json!({ "kind": "mcp", "server": "pill", "tool": "integration_exec", "input": { "integration": "cloudflare", "args": ["zones", "list"] } })),
            ("s3", json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "integration_request_access", "args": { "integration": "github", "reason": "open a PR" } } })),
            ("s4", json!({ "kind": "mcp", "server": "better-stack", "tool": "query", "input": {} })),
            ("s5", json!({ "kind": "exec", "command": "gh pr list --repo pill-tech/pill" })),
        ];
        for (n, (id, call)) in steps.iter().enumerate() {
            merge.journal(2 + n as u64, &nested("cm", json!({ "type": "toolCall", "id": id, "call": call })), 10 + n as Millis, &who);
        }
        // A step is said with the next cut.
        merge.flush_text();
        let (_, running, _) = code_mode_of(merge.take().unwrap().pieces.last().unwrap());
        assert_eq!(running.iter().map(|step| step.visibility).collect::<Vec<_>>(), [Some(ActionVisibility::Internal), None, None, None, None]);
        assert_eq!(running.iter().map(|step| step.integration.as_deref()).collect::<Vec<_>>(), [None, Some("cloudflare"), Some("github"), Some("better-stack"), Some("github")]);
        assert_eq!(running.iter().map(|step| step.started_at).collect::<Vec<_>>(), [Some(10), Some(11), Some(12), Some(13), Some(14)]);
        assert_eq!(running[1].label, "Listing zones on Cloudflare", "running: what it is doing");
        // Said again (a harness repeats a call): when it started stands.
        merge.journal(8, &nested("cm", json!({ "type": "toolCall", "id": "s2", "call": steps[1].1 })), 30, &who);
        merge.journal(9, &nested("cm", json!({ "type": "toolResult", "id": "s2", "isError": false, "output": "zone a" })), 31, &who);
        merge.flush_text();
        let (_, said, _) = code_mode_of(merge.take().unwrap().pieces.last().unwrap());
        assert_eq!((said[1].label.as_str(), said[1].started_at, said[1].ok), ("Listed zones on Cloudflare", Some(11), Some(true)), "ended: what it did");
        assert_eq!((said[3].label.as_str(), said[3].ok), (running[3].label.as_str(), None), "still running: what it is doing, unchanged");
        merge.journal(10, &json!({ "type": "toolResult", "id": "cm", "isError": false }), 40, &who);
        let closing = merge.take().unwrap();
        let detail = closing.pieces.last().unwrap().detail.as_ref().expect("the closing piece's detail");
        assert_eq!(detail.code_mode_calls[1].integration.as_deref(), Some("cloudflare"), "its detail says it too");
    }

    /// The hint each piece of `batch` says beside its words, its own and its
    /// steps'.
    fn hints_of(piece: &EntryFrame) -> (Option<Value>, Vec<Option<Value>>) {
        let said = |hint: &Option<ActionRowHint>| hint.as_ref().map(|hint| serde_json::to_value(hint).unwrap());
        match &piece.entry {
            Some(EntryBody::Action { row_hint, inner_calls, .. }) => (said(row_hint), inner_calls.iter().map(|step| said(&step.row_hint)).collect()),
            other => panic!("{other:?}"),
        }
    }

    /// A folded line's hint rides its entry: what it is about as the call is
    /// made, how much came back as it returns, and none on one that failed.
    /// It is never in the label, and what the call was given and returned is
    /// in its detail as it was.
    #[test]
    fn an_actions_hint_says_what_it_is_about_then_what_came_back() {
        let (mut merge, who, _) = setup();
        let list = json!({ "kind": "mcp", "server": "pill", "tool": "integration_exec", "input": { "integration": "github", "args": ["pr", "list", "--repo", "northwind/trading-core"] } });
        merge.journal(1, &json!({ "type": "toolCall", "id": "a", "call": list }), 1, &who);
        assert_eq!(hints_of(merge.take().unwrap().pieces.last().unwrap()).0, Some(json!({ "target": "trading-core" })), "running: where");
        merge.journal(2, &json!({ "type": "toolResult", "id": "a", "isError": false, "output": "[{\"number\":7,\"title\":\"Seven\"},{\"number\":8,\"title\":\"Eight\"}]" }), 2, &who);
        let batch = merge.take().unwrap();
        let ended = batch.pieces.last().unwrap();
        assert_eq!(hints_of(ended).0, Some(json!({ "target": "trading-core", "count": 2, "unit": "pr" })));
        assert!(matches!(&ended.entry, Some(EntryBody::Action { label, .. }) if !label.contains("trading") && !label.contains('2')), "{ended:?}");
        assert!(ended.detail.as_ref().unwrap().output.as_deref().unwrap().contains("Eight"));

        merge.journal(3, &json!({ "type": "toolCall", "id": "b", "call": list }), 3, &who);
        merge.journal(4, &json!({ "type": "toolResult", "id": "b", "isError": true, "output": "HTTP 401" }), 4, &who);
        assert_eq!(hints_of(merge.take().unwrap().pieces.last().unwrap()).0, None, "failed: none");

        merge.journal(5, &json!({ "type": "toolCall", "id": "c", "call": { "kind": "exec", "command": "cargo test" } }), 5, &who);
        merge.journal(6, &json!({ "type": "toolResult", "id": "c", "isError": false, "output": "x", "exitCode": 101 }), 6, &who);
        assert_eq!(hints_of(merge.take().unwrap().pieces.last().unwrap()).0, Some(json!({ "count": 101, "unit": "exit" })));
        // A program of an integration's ended badly, by Pill's tool and typed
        // in a shell: neither call failed, and each line says its exit.
        let said = json!({ "exit_code": 1, "stdout": "", "stderr": "HTTP 404", "truncated": false }).to_string();
        for (seq, call, returned) in [
            (11, list, json!({ "type": "toolResult", "id": "r", "isError": false, "output": said })),
            (13, json!({ "kind": "exec", "command": "gh pr list --repo northwind/trading-core" }), json!({ "type": "toolResult", "id": "r", "isError": false, "output": "HTTP 404", "exitCode": 1 })),
        ] {
            merge.journal(seq, &json!({ "type": "toolCall", "id": "r", "call": call }), seq as Millis, &who);
            merge.journal(seq + 1, &returned, seq as Millis + 1, &who);
            assert_eq!(hints_of(merge.take().unwrap().pieces.last().unwrap()).0, Some(json!({ "target": "trading-core", "count": 1, "unit": "exit" })));
        }
        merge.journal(17, &json!({ "type": "toolCall", "id": "d", "call": { "kind": "editFile", "path": "a.rs", "old_string": "a\nb", "new_string": "a\nc\nd" } }), 17, &who);
        assert_eq!(hints_of(merge.take().unwrap().pieces.last().unwrap()).0, Some(json!({ "added": 2, "removed": 1 })));
    }

    /// An integration's program that ended with an error of its own, or was
    /// stopped, is never said to have done what it was run for: not on its own
    /// line, a script's step, that step said again, nor the script's line. One
    /// that went well keeps its words, and so does a call that failed, which
    /// is marked.
    #[test]
    fn a_run_that_ended_badly_is_not_said_done() {
        let purge = json!({ "kind": "mcp", "server": "pill", "tool": "integration_exec", "input": { "integration": "cloudflare", "args": ["zones", "purge", "--zone", "northwind"] } });
        let said = |code: Value| json!({ "duration_ms": 9, "exit_code": code, "integration": "cloudflare", "profile": null, "stderr": "no such zone", "stdout": "", "truncated": false }).to_string();
        let label = |piece: &EntryFrame| match &piece.entry {
            Some(EntryBody::Action { label, state, inner_calls, .. }) => (label.clone(), *state, inner_calls.iter().map(|step| step.label.clone()).collect::<Vec<_>>()),
            other => panic!("{other:?}"),
        };
        let (done, ran) = ("Purged zones on Cloudflare", "Ran a command on Cloudflare");
        for (output, failed, want) in [(said(json!(0)), false, done), (said(json!(1)), false, ran), (said(Value::Null), false, ran), ("refused".to_owned(), true, done)] {
            let (mut merge, who, _) = setup();
            merge.journal(1, &json!({ "type": "toolCall", "id": "a", "call": purge }), 1, &who);
            assert_eq!(label(merge.take().unwrap().pieces.last().unwrap()).0, "Purging zones on Cloudflare");
            merge.journal(2, &json!({ "type": "toolResult", "id": "a", "isError": failed, "output": output }), 2, &who);
            let batch = merge.take().unwrap();
            let ended = batch.pieces.last().unwrap();
            assert_eq!(label(ended).0, want, "{output}");
            assert_eq!(ended.detail.as_ref().unwrap().output.as_deref(), Some(output.as_str()), "what it said is whole");

            let (mut merge, who, _) = setup();
            merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script("codemode", "await tools.pill.integration_exec({})") }), 1, &who);
            merge.journal(2, &nested("cm", json!({ "type": "toolCall", "id": "s", "call": purge })), 2, &who);
            merge.journal(3, &nested("cm", json!({ "type": "toolResult", "id": "s", "isError": failed, "output": output })), 3, &who);
            merge.journal(4, &nested("cm", json!({ "type": "toolCall", "id": "s", "call": purge })), 4, &who);
            merge.journal(5, &json!({ "type": "toolResult", "id": "cm", "isError": false, "output": "done" }), 5, &who);
            let batch = merge.take().unwrap();
            let ended = batch.pieces.last().unwrap();
            let (line, _, steps) = label(ended);
            assert_eq!((line.as_str(), steps), (want, vec![want.to_owned()]), "{output}");
            assert_eq!(ended.detail.as_ref().unwrap().code_mode_calls[0].label, want, "{output}");
        }
    }

    /// A message that waits for the member's yes, or did not go out, is never
    /// said sent: neither the call, nor a script's step and the script's own
    /// line, however often the step is said. One that went out, one whose
    /// answer says neither and one that failed, which is marked, keep their
    /// words.
    #[test]
    fn a_message_that_did_not_go_out_is_not_said_sent() {
        let send = json!({ "kind": "mcp", "server": "pill", "tool": "channel_send", "input": { "to": "Dana", "messages": ["The banners are late."] } });
        let through_run = json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "channel_send", "args": { "to": "Dana", "messages": ["The banners are late."] } } });
        let answer = |output: Value| json!({ "output": output, "revision": 7 }).to_string();
        let raised = answer(json!({ "kind": "raised", "ask": { "id": "ask_01JD0000000000000000000001", "state": "open" } }));
        let label = |piece: &EntryFrame| match &piece.entry {
            Some(EntryBody::Action { label, inner_calls, .. }) => (label.clone(), inner_calls.iter().map(|step| step.label.clone()).collect::<Vec<_>>()),
            other => panic!("{other:?}"),
        };
        let sent = "Sent a message";
        for (output, failed, want) in [
            (answer(json!({ "kind": "channel_sent", "messages": ["The banners are late."] })), false, sent),
            (raised.clone(), false, "Drafted a message for approval"),
            (json!([{ "type": "text", "text": raised }]).to_string(), false, "Drafted a message for approval"),
            (answer(json!({ "kind": "skipped", "reason": "nothing was sent" })), false, "Did not send a message"),
            (json!({ "error": "the member said no to exactly this" }).to_string(), false, "Tried to send a message"),
            ("ok".to_owned(), false, sent),
            (String::new(), false, sent),
            (raised.clone(), true, sent),
        ] {
            for call in [&send, &through_run] {
                let (mut merge, who, _) = setup();
                merge.journal(1, &json!({ "type": "toolCall", "id": "a", "call": call }), 1, &who);
                assert_eq!(label(merge.take().unwrap().pieces.last().unwrap()).0, "Sending a message");
                merge.journal(2, &json!({ "type": "toolResult", "id": "a", "isError": failed, "output": output }), 2, &who);
                assert_eq!(label(merge.take().unwrap().pieces.last().unwrap()).0, want, "{output}");

                // A script's step, said again once it returned, the node
                // restarted between them or not.
                for restarted in [false, true] {
                    let (mut merge, who, thread) = setup();
                    merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script("codemode", "await tools.pill.channel_send({})") }), 1, &who);
                    merge.journal(2, &nested("cm", json!({ "type": "toolCall", "id": "s", "call": call })), 2, &who);
                    merge.journal(3, &nested("cm", json!({ "type": "toolResult", "id": "s", "isError": failed, "output": output })), 3, &who);
                    if restarted {
                        let kept: MergeState = serde_json::from_str(&merge.take().unwrap().state).unwrap();
                        merge = Merge::new(thread, None, kept, HashSet::new());
                    }
                    merge.journal(4, &nested("cm", json!({ "type": "toolCall", "id": "s", "call": call })), 4, &who);
                    merge.journal(5, &json!({ "type": "toolResult", "id": "cm", "isError": false, "output": "done" }), 5, &who);
                    let batch = merge.take().unwrap();
                    let ended = batch.pieces.last().unwrap();
                    assert_eq!(label(ended), (want.to_owned(), vec![want.to_owned()]), "{output}");
                    // Its steps whole are never in the state that is kept.
                    if !restarted {
                        assert_eq!(ended.detail.as_ref().unwrap().code_mode_calls[0].label, want, "{output}");
                    }
                }
            }
        }
    }

    /// Nor is a subagent's: its step is said again, whole, once its answer
    /// says nothing went out, though a piece carried it already, and what the
    /// subagent did last with it, at any depth and however often it is said.
    #[test]
    fn a_subagents_message_that_did_not_go_out_is_not_said_sent() {
        let send = json!({ "kind": "mcp", "server": "pill", "tool": "channel_send", "input": { "to": "Dana", "messages": ["The banners are late."] } });
        let through_run = json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "channel_send", "args": { "to": "Dana", "messages": ["The banners are late."] } } });
        let react = json!({ "kind": "mcp", "server": "pill", "tool": "channel_react", "input": { "to": "Dana", "emoji": "+1" } });
        let answer = |output: Value| json!({ "output": output, "revision": 7 }).to_string();
        let raised = answer(json!({ "kind": "raised", "ask": { "id": "ask_01JD0000000000000000000001", "state": "open" } }));
        let sent = "Sent a message";
        let drafted = "Drafted a message for approval";
        for (call, output, failed, want) in [
            (&send, answer(json!({ "kind": "channel_sent", "messages": ["The banners are late."] })), false, sent),
            (&send, raised.clone(), false, drafted),
            (&through_run, raised.clone(), false, drafted),
            (&send, answer(json!({ "kind": "skipped", "reason": "nothing was sent" })), false, "Did not send a message"),
            (&send, json!({ "error": "the member said no to exactly this" }).to_string(), false, "Tried to send a message"),
            (&react, raised.clone(), false, "Drafted a reaction for approval"),
            (&send, "ok".to_owned(), false, sent),
            (&send, raised.clone(), true, sent),
        ] {
            for nested_deeper in [false, true] {
                for carried in [false, true] {
                    let under = |event: Value| nested("a1", if nested_deeper { nested("n9", event) } else { event });
                    let (mut merge, who, thread) = setup();
                    merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Tell Dana" } }), 1, &who);
                    merge.journal(2, &under(json!({ "type": "toolCall", "id": "s", "call": call })), 2, &who);
                    let mut pieces = Vec::new();
                    if carried {
                        // A piece carried it, and the node restarted.
                        merge.flush_text();
                        let batch = merge.take().unwrap();
                        let kept: MergeState = serde_json::from_str(&batch.state).unwrap();
                        pieces.extend(batch.pieces);
                        merge = Merge::new(thread, None, kept, HashSet::new());
                    }
                    merge.journal(3, &under(json!({ "type": "toolResult", "id": "s", "isError": failed, "output": output })), 3, &who);
                    // Said again once it returned.
                    merge.journal(4, &under(json!({ "type": "toolCall", "id": "s", "call": call })), 4, &who);
                    merge.journal(5, &json!({ "type": "toolResult", "id": "a1", "isError": false, "output": "done" }), 5, &who);
                    pieces.extend(merge.take().unwrap().pieces);
                    let case = format!("{output} nested={nested_deeper} carried={carried}");
                    let mut run = run_of(pieces.last().unwrap()).unwrap();
                    assert_eq!((run.steps, run.last.as_deref()), (1, Some(want)), "{case}");
                    if nested_deeper {
                        run = run.children.remove(0);
                        assert_eq!(run.last.as_deref(), Some(want), "{case}");
                    }
                    let calls: Vec<_> = trace_of(&pieces).into_iter().filter(|item| item.kind == SubagentTraceKind::ToolCall).collect();
                    let newest = calls.last().unwrap();
                    assert_eq!(newest.label.as_deref(), Some(want), "{case}");
                    // Whole: it replaces all that was kept of the step.
                    assert_eq!((&newest.input, &newest.tool, newest.category), (&calls[0].input, &calls[0].tool, calls[0].category), "{case}");
                    assert!(newest.input.is_some());
                    assert_eq!(calls.len(), if carried && want != sent { 2 } else { 1 }, "said again only where its words changed: {case}");
                }
            }
        }
    }

    /// A held message's answer moves its own words alone: a sibling said
    /// after it, still being sent, stays what its subagent did last. What is
    /// kept for the answers is bounded, and goes once the subagent settled.
    #[test]
    fn a_held_message_beside_one_being_sent_settles_its_own_step_alone() {
        let send = json!({ "kind": "mcp", "server": "pill", "tool": "channel_send", "input": { "to": "Dana", "messages": ["Hello."] } });
        let raised = json!({ "output": { "kind": "raised", "ask": { "state": "open" } } }).to_string();
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Tell them" } }), 1, &who);
        merge.journal(2, &nested("a1", json!({ "type": "toolCall", "id": "s1", "call": send })), 2, &who);
        merge.journal(3, &nested("a1", json!({ "type": "toolCall", "id": "s2", "call": send })), 3, &who);
        merge.journal(4, &nested("a1", json!({ "type": "toolResult", "id": "s1", "isError": false, "output": raised })), 4, &who);
        merge.flush_text();
        let batch = merge.take().unwrap();
        assert_eq!(run_of(batch.pieces.last().unwrap()).unwrap().last.as_deref(), Some("Sending a message"));
        let said: Vec<_> = trace_of(&batch.pieces).into_iter().filter(|item| item.kind == SubagentTraceKind::ToolCall).filter_map(|item| item.label).collect();
        assert_eq!(said, ["Drafted a message for approval", "Sent a message"]);
        for n in 0..(MAX_OUTWARD_STEPS as u64 + 4) {
            merge.journal(5 + n, &nested("a1", json!({ "type": "toolCall", "id": format!("m{n}"), "call": send })), 5, &who);
        }
        assert_eq!(merge.state().actions["a1"].outward.len(), MAX_OUTWARD_STEPS);
        merge.journal(50, &nested("a1", json!({ "type": "done", "status": "completed" })), 50, &who);
        merge.journal(51, &json!({ "type": "toolResult", "id": "a1", "isError": false }), 51, &who);
        assert!(merge.state().returned["a1"].outward.is_empty(), "let go once it settled");
    }

    /// What is kept for the answers is only what still waits for one: a step
    /// answered, however it went, takes no room from a slow one, whose own
    /// answer still says what came of it. Said again after its answer, a step
    /// keeps its words and waits for nothing.
    #[test]
    fn a_slow_message_is_not_let_go_for_ones_already_answered() {
        let send = json!({ "kind": "mcp", "server": "pill", "tool": "channel_send", "input": { "to": "Dana", "messages": ["Hello."] } });
        let raised = json!({ "output": { "kind": "raised", "ask": { "state": "open" } } }).to_string();
        let went = json!({ "output": { "kind": "channel_sent", "messages": ["Hello."] } }).to_string();
        let call = |id: &str| nested("a1", json!({ "type": "toolCall", "id": id, "call": send }));
        let answer = |id: &str, failed: bool, output: &str| nested("a1", json!({ "type": "toolResult", "id": id, "isError": failed, "output": output }));
        let (mut merge, who, _) = setup();
        let mut seq = 0;
        let mut say = |merge: &mut Merge, event: Value| {
            seq += 1;
            merge.journal(seq, &event, 1, &who);
        };
        let waiting = |merge: &Merge| merge.state().actions["a1"].outward.iter().map(|step| step.key.clone()).collect::<Vec<_>>();
        say(&mut merge, json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Tell them" } }));
        say(&mut merge, call("slow"));
        for n in 0..MAX_OUTWARD_STEPS + 4 {
            let id = format!("m{n}");
            say(&mut merge, call(&id));
            let (failed, output) = [(false, &went), (false, &raised), (true, &went)][n % 3];
            say(&mut merge, answer(&id, failed, output));
            say(&mut merge, call(&id));
            assert_eq!(waiting(&merge), ["a1/slow"], "{id}");
        }
        // An answer with nothing in it yet is not the last word.
        say(&mut merge, answer("slow", false, ""));
        assert_eq!(waiting(&merge), ["a1/slow"]);
        say(&mut merge, answer("slow", false, &raised));
        assert!(waiting(&merge).is_empty());
        merge.flush_text();
        let said: Vec<_> = trace_of(&merge.take().unwrap().pieces).into_iter().filter(|item| item.kind == SubagentTraceKind::ToolCall).filter_map(|item| item.label).collect();
        let (held, sent) = ("Drafted a message for approval", "Sent a message");
        assert_eq!(said[..4], [held, sent, held, sent], "the slow one, then each by its own answer");
        assert_eq!(said.len(), MAX_OUTWARD_STEPS + 5);
    }

    /// A program typed in a shell that ended badly is said by its
    /// integration's name where its words say one, and else as the command it
    /// is; and one whose answer the adapter withheld still says it ended so.
    #[test]
    fn a_typed_run_or_a_withheld_one_that_ended_badly_is_not_said_done() {
        let typed = |command: &str| json!({ "kind": "exec", "command": command });
        let exec = json!({ "kind": "mcp", "server": "pill", "tool": "integration_exec", "input": { "integration": "cloudflare", "args": ["zones", "purge", "--zone", "northwind"] } });
        let withheld = json!({ "exit_code": 3, "stderr": zeron_proto::redact::SECRET_OUTPUT_WITHHELD, "stdout": "" }).to_string();
        for (call, output, code, want) in [
            (typed("himalaya message send x"), "no such account", Some(1), "Ran command"),
            (typed("imsg chats --limit 5"), "denied", Some(1), "Ran command"),
            (typed("cf zones purge"), "no such zone", Some(1), "Ran a command on Cloudflare"),
            (typed("himalaya envelope list"), "ok", Some(0), "Checked email"),
            (exec, withheld.as_str(), None, "Ran a command on Cloudflare"),
        ] {
            let (mut merge, who, _) = setup();
            merge.journal(1, &json!({ "type": "toolCall", "id": "a", "call": call }), 1, &who);
            merge.journal(2, &json!({ "type": "toolResult", "id": "a", "isError": false, "output": output, "exitCode": code }), 2, &who);
            match &merge.take().unwrap().pieces.last().unwrap().entry {
                Some(EntryBody::Action { label, .. }) => assert_eq!(label, want, "{call}"),
                other => panic!("{other:?}"),
            }
        }
    }

    /// An answer as Claude Code's adapter keeps it, whole and cut at its
    /// start's end: the first is counted, the second says where and how it
    /// ended and counts nothing.
    #[test]
    fn a_claude_code_answer_is_counted_whole_and_never_cut() {
        let list = json!({ "kind": "mcp", "server": "pill", "tool": "integration_exec", "input": { "integration": "github", "args": ["pr", "list", "--repo", "northwind/trading-core"] } });
        let rows: String = (0..900).map(|n| format!("{n}\tSettle partial fills\tOPEN\n")).collect();
        let said = |code: i32, rows: &str| json!({ "duration_ms": 692, "exit_code": code, "integration": "github", "profile": "personal", "stderr": "", "stdout": rows, "truncated": false }).to_string();
        let cut = |whole: String| format!("{}\n\u{2026} [truncated]", &whole[..16 * 1024]);
        for (output, hint) in [
            (said(0, "7\tSettle\tOPEN\n8\tRound\tOPEN\n"), json!({ "target": "trading-core", "count": 2, "unit": "pr" })),
            (cut(said(0, &rows)), json!({ "target": "trading-core" })),
            (cut(said(4, &rows)), json!({ "target": "trading-core", "count": 4, "unit": "exit" })),
        ] {
            let (mut merge, who, _) = setup();
            merge.journal(1, &json!({ "type": "toolCall", "id": "a", "call": list }), 1, &who);
            merge.journal(2, &json!({ "type": "toolResult", "id": "a", "isError": false, "output": output }), 2, &who);
            assert_eq!(hints_of(merge.take().unwrap().pieces.last().unwrap()).0, Some(hint));
        }
    }

    /// How an answer is counted outlives a restart between a call and its
    /// return, and a state written before hints reads with none.
    #[test]
    fn a_hint_is_counted_over_a_restart() {
        let (mut merge, who, thread) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a", "call": { "kind": "mcp", "server": "pill", "tool": "integration_exec", "input": { "integration": "cloudflare", "args": ["zones", "list"] } } }), 1, &who);
        merge.take();
        let written = serde_json::to_value(merge.state()).unwrap();
        let mut again = Merge::new(thread.clone(), None, serde_json::from_value(written.clone()).unwrap(), HashSet::new());
        let returned = json!({ "type": "toolResult", "id": "a", "isError": false, "output": "[{\"name\":\"a\"}]" });
        again.journal(2, &returned, 2, &who);
        assert_eq!(hints_of(again.take().unwrap().pieces.last().unwrap()).0, Some(json!({ "count": 1, "unit": "zone" })));
        let mut before = written;
        assert!(before["actions"]["a"].as_object_mut().unwrap().remove("tally").is_some());
        let mut older = Merge::new(thread, None, serde_json::from_value(before).unwrap(), HashSet::new());
        older.journal(2, &returned, 2, &who);
        assert_eq!(hints_of(older.take().unwrap().pieces.last().unwrap()).0, None);
    }

    /// A Code Mode step says its hint as a direct call of its tool does; the
    /// script's own line none; one that failed, or that its script ended
    /// first, none; and a call that keeps a secret none anywhere.
    #[test]
    fn a_code_mode_steps_hint_is_a_direct_calls() {
        let zones = json!({ "kind": "mcp", "server": "pill", "tool": "integration_exec", "input": { "integration": "cloudflare", "args": ["zones", "list", "--profile", "staging"] } });
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script("codemode", "await tools.pill.integration_exec({})") }), 1, &who);
        for (seq, id) in [(2, "s1"), (3, "s2"), (4, "s3")] {
            merge.journal(seq, &nested("cm", json!({ "type": "toolCall", "id": id, "call": zones })), seq as Millis, &who);
        }
        merge.journal(5, &nested("cm", json!({ "type": "toolResult", "id": "s1", "isError": false, "output": "[{\"name\":\"a\"},{\"name\":\"b\"}]" })), 5, &who);
        merge.journal(6, &nested("cm", json!({ "type": "toolResult", "id": "s2", "isError": true, "output": "refused" })), 6, &who);
        // Said again once it returned: what came back stands.
        merge.journal(7, &nested("cm", json!({ "type": "toolCall", "id": "s1", "call": zones })), 7, &who);
        merge.flush_text();
        let counted = Some(json!({ "target": "staging", "count": 2, "unit": "zone" }));
        assert_eq!(hints_of(merge.take().unwrap().pieces.last().unwrap()), (None, vec![counted.clone(), None, Some(json!({ "target": "staging" }))]));
        merge.journal(8, &json!({ "type": "toolResult", "id": "cm", "isError": false, "output": "done" }), 8, &who);
        assert_eq!(hints_of(merge.take().unwrap().pieces.last().unwrap()), (None, vec![counted, None, None]), "the last ended with its script");

        merge.journal(9, &json!({ "type": "toolCall", "id": "k", "call": script("codemode", "keep()") }), 9, &who);
        merge.journal(10, &nested("k", json!({ "type": "toolCall", "id": "k1", "call": zones })), 10, &who);
        merge.journal(11, &nested("k", json!({ "type": "toolCall", "id": "k2", "call": { "kind": "mcp", "server": "pill", "tool": "secret_store", "input": { "name": "acme", "kind": "api_key", "value": "sk-live-Zq81kfPw03" } } })), 11, &who);
        merge.journal(12, &json!({ "type": "toolResult", "id": "k", "isError": false, "output": "done" }), 12, &who);
        assert_eq!(hints_of(merge.take().unwrap().pieces.last().unwrap()), (None, vec![None, None]));
    }

    /// A harness's own look at its tools inside a script (OpenCode's
    /// `search`) is plumbing, folded with the rest; a real search of files
    /// is a step of its own. What the lookup was given is kept.
    #[test]
    fn a_scripts_tool_lookup_is_plumbing_and_a_search_is_a_step() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script("execute", "await search({ query: 'wiki_read' })") }), 1, &who);
        merge.journal(2, &nested("cm", json!({ "type": "toolCall", "id": "cm:0", "call": { "kind": "unknown", "name": "search", "input": { "query": "wiki_read" } } })), 2, &who);
        merge.journal(3, &nested("cm", json!({ "type": "toolResult", "id": "cm:0", "isError": false, "output": "wiki_read" })), 3, &who);
        merge.journal(4, &nested("cm", json!({ "type": "toolCall", "id": "cm:1", "call": { "kind": "search", "pattern": "fn main", "path": "src" } })), 4, &who);
        merge.journal(5, &nested("cm", json!({ "type": "toolResult", "id": "cm:1", "isError": false, "output": "src/main.rs" })), 5, &who);
        merge.journal(6, &json!({ "type": "toolResult", "id": "cm", "isError": false }), 6, &who);
        let batch = merge.take().unwrap();
        let piece = batch.pieces.last().unwrap();
        let (_, steps, _) = code_mode_of(piece);
        assert_eq!((steps[0].label.as_str(), steps[0].visibility), ("Looked up tools", Some(ActionVisibility::Internal)), "{steps:?}");
        assert_eq!(steps[1].visibility, None, "a search of files is seen: {steps:?}");
        assert_ne!(steps[1].label, "Looked up tools");
        let detail = piece.detail.as_ref().expect("the closing piece's detail");
        assert_eq!(detail.code_mode_calls[0].input.as_ref().and_then(|given| given.pointer("/input/query")), Some(&json!("wiki_read")), "what it was given is kept");
    }

    /// Each creating step carries the ids it made itself, never the thread's
    /// own: from its own result, or, where its harness said none (OpenCode),
    /// from the script's answer where whose each is is plain.
    #[test]
    fn each_creating_step_carries_what_it_made() {
        const OTHER: &str = "itm_01MAD0GZGP9Z96J416DGX071XQ";
        let steps_of = |piece: &EntryFrame| code_mode_of(piece).1;
        let (mut merge, who, thread) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script("codemode", "await tools.pill.item_file({})") }), 1, &who);
        merge.journal(2, &nested("cm", json!({ "type": "toolCall", "id": "s1", "call": { "kind": "mcp", "server": "pill", "tool": "item_file", "input": {} } })), 2, &who);
        merge.journal(3, &nested("cm", json!({ "type": "toolResult", "id": "s1", "isError": false, "output": format!("{MADE} for {}", thread.as_str()) })), 3, &who);
        merge.journal(4, &nested("cm", json!({ "type": "toolCall", "id": "s2", "call": { "kind": "mcp", "server": "pill", "tool": "items_list", "input": {} } })), 4, &who);
        merge.journal(5, &nested("cm", json!({ "type": "toolResult", "id": "s2", "isError": false, "output": OTHER })), 5, &who);
        merge.journal(6, &json!({ "type": "toolResult", "id": "cm", "isError": false }), 6, &who);
        let steps = steps_of(merge.take().unwrap().pieces.last().unwrap());
        assert_eq!(steps[0].created_entities, [MADE], "its own, never the thread");
        assert!(steps[1].created_entities.is_empty(), "a read makes nothing");

        // OpenCode: two filing steps said no output; the answer names two
        // new ids, each step's in its order.
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script("execute", "await tools.pill.item_file({})") }), 1, &who);
        for n in 0..2u64 {
            let id = format!("cm:{n}");
            merge.journal(2 + 2 * n, &nested("cm", json!({ "type": "toolCall", "id": id, "call": { "kind": "mcp", "server": "pill", "tool": "item_file", "input": {} } })), 2 + 2 * n as Millis, &who);
            merge.journal(3 + 2 * n, &nested("cm", json!({ "type": "toolResult", "id": id, "isError": false })), 3 + 2 * n as Millis, &who);
        }
        merge.journal(9, &json!({ "type": "toolResult", "id": "cm", "isError": false, "output": format!("filed {MADE} and {OTHER}") }), 9, &who);
        let steps = steps_of(merge.take().unwrap().pieces.last().unwrap());
        assert_eq!((steps[0].created_entities.as_slice(), steps[1].created_entities.as_slice()), ([MADE.to_owned()].as_slice(), [OTHER.to_owned()].as_slice()));

        // One step said none: the answer's one new id is its.
        let (mut merge, who, thread) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script("execute", "await tools.pill.item_file({})") }), 1, &who);
        merge.journal(2, &nested("cm", json!({ "type": "toolCall", "id": "cm:0", "call": { "kind": "mcp", "server": "pill", "tool": "item_file", "input": {} } })), 2, &who);
        merge.journal(3, &nested("cm", json!({ "type": "toolResult", "id": "cm:0", "isError": false })), 3, &who);
        merge.journal(4, &json!({ "type": "toolResult", "id": "cm", "isError": false, "output": format!("{MADE} in {}", thread.as_str()) }), 4, &who);
        assert_eq!(steps_of(merge.take().unwrap().pieces.last().unwrap())[0].created_entities, [MADE]);
    }

    /// A step still running when its script ends, as its call returned or
    /// its turn was stopped, is said to have failed: no finished call shows
    /// a step running.
    #[test]
    fn a_step_still_running_ends_with_its_script() {
        for ends in [json!({ "type": "toolResult", "id": "cm", "isError": false }), json!({ "type": "done", "status": "interrupted" })] {
            let (mut merge, who, _) = setup();
            merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script("REPL", "await read('a')") }), 1, &who);
            merge.journal(2, &nested("cm", json!({ "type": "toolCall", "id": "s1", "call": { "kind": "readFile", "path": "a.rs" } })), 2, &who);
            merge.journal(3, &nested("cm", json!({ "type": "toolResult", "id": "s1", "isError": false, "output": "a" })), 3, &who);
            merge.journal(4, &nested("cm", json!({ "type": "toolCall", "id": "s2", "call": { "kind": "readFile", "path": "b.rs" } })), 4, &who);
            merge.journal(5, &ends, 5, &who);
            let batch = merge.take().unwrap();
            let closing = batch.pieces.iter().rev().find(|p| matches!(p.entry, Some(EntryBody::Action { .. }))).unwrap();
            let (_, calls, _) = code_mode_of(closing);
            assert_eq!(calls.iter().map(|c| c.ok).collect::<Vec<_>>(), [Some(true), Some(false)], "{ends}");
            let detail = closing.detail.as_ref().unwrap();
            assert_eq!(detail.code_mode_calls.iter().map(|c| c.ok).collect::<Vec<_>>(), [Some(true), Some(false)], "{ends}");
            assert_eq!(detail.code_mode_calls[1].error.as_deref(), Some(CODE_MODE_UNSETTLED), "{ends}");
            assert!(detail.code_mode_calls[0].error.is_none(), "{ends}: one that went well keeps its word");
        }
    }

    /// The steps whole are never written with the merge state, which is
    /// written with every batch; their summaries are, so a node that
    /// restarts mid-script still closes the call with them.
    #[test]
    fn a_code_mode_calls_steps_whole_stay_out_of_the_merge_state() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script("codemode", "await read('a')") }), 1, &who);
        merge.journal(2, &nested("cm", json!({ "type": "toolCall", "id": "s1", "call": { "kind": "readFile", "path": "a.rs" } })), 2, &who);
        merge.journal(3, &nested("cm", json!({ "type": "toolResult", "id": "s1", "isError": false, "output": "x".repeat(4000) })), 3, &who);
        let open = merge.state().actions.get("cm").unwrap().clone();
        assert_eq!(open.code_mode.calls.len(), 1, "kept while the node runs");
        let written = serde_json::to_value(&open).unwrap();
        assert!(written["code_mode"].get("calls").is_none(), "never written: {}", written["code_mode"]);
        assert_eq!(written["code_mode"]["steps"].as_array().map(Vec::len), Some(1), "its summaries are");
        let back: OpenAction = serde_json::from_value(written).unwrap();
        assert!(back.code_mode.calls.is_empty() && back.code_mode.steps.len() == 1);
    }

    /// A command is never a Code Mode call: one by the engine's kind, or one
    /// a harness names `exec` with no script. Traffic tagged with it is
    /// dropped as it always was, and its words stand.
    #[test]
    fn a_plain_command_is_never_a_code_mode_call() {
        for call in [json!({ "kind": "exec", "command": "ls" }), json!({ "kind": "unknown", "name": "exec", "input": { "command": "ls" } })] {
            let (mut merge, who, _) = setup();
            let expected = action_label::narrate(&call, &who).0.done;
            merge.journal(1, &json!({ "type": "toolCall", "id": "c1", "call": call.clone() }), 1, &who);
            merge.take().unwrap();
            merge.journal(2, &nested("c1", json!({ "type": "toolCall", "id": "x", "call": { "kind": "readFile", "path": "a.rs" } })), 2, &who);
            assert!(!merge.has_progress_waiting(), "{call}: nothing moved");
            merge.journal(3, &json!({ "type": "toolResult", "id": "c1", "isError": false }), 3, &who);
            let done = merge.take().unwrap();
            let last = done.pieces.last().unwrap();
            let (tools, calls, made) = code_mode_of(last);
            assert!(tools.is_empty() && calls.is_empty() && made.is_empty(), "{call}");
            assert!(last.detail.as_ref().is_none_or(|d| d.code_mode_calls.is_empty()));
            let Some(EntryBody::Action { label, .. }) = &last.entry else { unreachable!() };
            assert_eq!(*label, expected, "{call}: its own words stand");
        }
    }

    /// One step that is not plumbing says the call as it is said; a step
    /// said again by its id is one step; past what is kept, steps are
    /// counted, never shown, and their tools still named.
    #[test]
    fn a_code_mode_call_keeps_its_first_steps_and_says_one_as_itself() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script("codemode", "// Read the file\nawait tools.read({})") }), 1, &who);
        let read = json!({ "kind": "readFile", "path": "src/thread/Thread.tsx" });
        merge.journal(2, &nested("cm", json!({ "type": "toolCall", "id": "s1", "call": read })), 2, &who);
        merge.journal(3, &nested("cm", json!({ "type": "toolCall", "id": "s1", "call": read })), 3, &who);
        merge.journal(4, &nested("cm", json!({ "type": "toolResult", "id": "s1", "isError": false })), 4, &who);
        merge.journal(5, &json!({ "type": "toolResult", "id": "cm", "isError": false }), 5, &who);
        let last = merge.take().unwrap().pieces.pop().unwrap();
        let (_, calls, _) = code_mode_of(&last);
        assert_eq!(calls.len(), 1, "said again: one step");
        let Some(EntryBody::Action { label, category, visibility, .. }) = &last.entry else { unreachable!() };
        let (said, _) = action_label::narrate(&read, &who);
        assert_eq!((label.as_str(), *category, *visibility), (said.done.as_str(), Some(said.category), None));

        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script("execute", "for (const f of files) await read(f)") }), 1, &who);
        let total = CODE_MODE_STEPS_KEPT + 8;
        for n in 0..total {
            let seq = 2 + n as u64;
            let call = if n == total - 1 { json!({ "kind": "glob", "pattern": "*.rs" }) } else { json!({ "kind": "readFile", "path": format!("f{n}.rs") }) };
            merge.journal(seq, &nested("cm", json!({ "type": "toolCall", "id": format!("s{n}"), "call": call })), seq as Millis, &who);
        }
        merge.journal(100, &json!({ "type": "toolResult", "id": "cm", "isError": false }), 100, &who);
        let last = merge.take().unwrap().pieces.pop().unwrap();
        let (tools, calls, _) = code_mode_of(&last);
        assert_eq!(calls.len(), CODE_MODE_STEPS_KEPT, "the first kept");
        assert_eq!(tools, ["read_file", "glob"], "a tool past what is kept is still named");
        assert_eq!(last.detail.as_ref().unwrap().code_mode_calls.len(), CODE_MODE_STEPS_KEPT);
        assert_eq!(pictures_of(&last).0, 8, "those past the ones kept are counted");
        let Some(EntryBody::Action { label, category, .. }) = &last.entry else { unreachable!() };
        assert_eq!((label.as_str(), *category), (format!("Read {CODE_MODE_STEPS_KEPT} files").as_str(), Some(ActionCategory::Read)));
    }

    /// How many steps past those kept, and the pictures of each step and of
    /// the call's own.
    fn pictures_of(piece: &EntryFrame) -> (u32, Vec<Vec<String>>, Vec<String>) {
        match &piece.entry {
            Some(EntryBody::Action { inner_calls, inner_past, images, .. }) => (*inner_past, inner_calls.iter().map(|step| step.images.clone()).collect(), images.clone()),
            other => panic!("not an action: {other:?}"),
        }
    }

    /// A step past those kept is counted once however often it is said, on
    /// every piece while the script runs, and a restart keeps the count.
    #[test]
    fn steps_past_those_kept_are_counted_once_each() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script("execute", "for (const f of files) await read(f)") }), 1, &who);
        let mut seq = 2;
        for n in 0..CODE_MODE_STEPS_KEPT + 3 {
            for _ in 0..2 {
                merge.journal(seq, &nested("cm", json!({ "type": "toolCall", "id": format!("s{n}"), "call": { "kind": "readFile", "path": format!("f{n}.rs") } })), seq as Millis, &who);
                seq += 1;
            }
        }
        merge.flush_text();
        let live = merge.take().unwrap();
        assert_eq!(pictures_of(live.pieces.last().unwrap()).0, 3, "said twice, counted once, while it runs");
        let kept: OpenAction = serde_json::from_value(serde_json::to_value(&merge.st.actions["cm"]).unwrap()).unwrap();
        assert_eq!((kept.code_mode.past, kept.seen.len()), (3, 3), "a restart counts on from here");
        merge.journal(seq, &json!({ "type": "toolResult", "id": "cm", "isError": false }), 200, &who);
        assert_eq!(pictures_of(merge.take().unwrap().pieces.last().unwrap()).0, 3);
    }

    /// A picture a step returned is that step's, and one the script showed
    /// itself is the call's; the same picture is said once; a step past
    /// those kept hands its picture to the call; a direct call says none.
    #[test]
    fn a_scripts_pictures_are_said_on_the_step_or_the_call_that_returned_them() {
        let shot = |n: usize| format!("/n/uploads/tool-{n}-image.png");
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script("codemode", "image(await tools.shot())") }), 1, &who);
        let call = json!({ "kind": "mcp", "server": "browser", "tool": "screenshot", "input": {} });
        merge.journal(2, &nested("cm", json!({ "type": "toolCall", "id": "s1", "call": call })), 2, &who);
        merge.journal(3, &nested("cm", json!({ "type": "toolResult", "id": "s1", "isError": false, "previewPaths": [shot(1)] })), 3, &who);
        // Said again after its result: its picture stays.
        merge.journal(4, &nested("cm", json!({ "type": "toolCall", "id": "s1", "call": call })), 4, &who);
        // Of a step never said: nothing of the call's.
        merge.journal(5, &nested("cm", json!({ "type": "toolResult", "id": "ghost", "isError": false, "previewPaths": [shot(9)] })), 5, &who);
        merge.flush_text();
        assert_eq!(pictures_of(merge.take().unwrap().pieces.last().unwrap()), (0, vec![vec![shot(1)]], vec![]), "shown while the script runs");
        merge.journal(6, &json!({ "type": "toolResult", "id": "cm", "isError": false, "previewPaths": [shot(1), shot(2), shot(2), ""] }), 6, &who);
        assert_eq!(pictures_of(merge.take().unwrap().pieces.last().unwrap()), (0, vec![vec![shot(1)]], vec![shot(2)]));

        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script("codemode", "for (;;) await tools.shot()") }), 1, &who);
        for n in 0..=CODE_MODE_STEPS_KEPT {
            let seq = 2 + 2 * n as u64;
            merge.journal(seq, &nested("cm", json!({ "type": "toolCall", "id": format!("s{n}"), "call": call })), seq as Millis, &who);
            let shown = if n == CODE_MODE_STEPS_KEPT { vec![shot(7)] } else { vec![] };
            merge.journal(seq + 1, &nested("cm", json!({ "type": "toolResult", "id": format!("s{n}"), "isError": false, "previewPaths": shown })), seq as Millis, &who);
        }
        merge.journal(200, &json!({ "type": "toolResult", "id": "cm", "isError": false, "previewPaths": (20..60).map(shot).collect::<Vec<_>>() }), 200, &who);
        let (past, _, own) = pictures_of(merge.take().unwrap().pieces.last().unwrap());
        assert_eq!((past, own.len(), own[0].clone()), (1, CODE_MODE_IMAGES_KEPT, shot(7)), "the call's, and no more than it keeps");

        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "d", "call": call }), 1, &who);
        merge.journal(2, &json!({ "type": "toolResult", "id": "d", "isError": false, "previewPaths": [shot(1)] }), 2, &who);
        assert_eq!(pictures_of(merge.take().unwrap().pieces.last().unwrap()), (0, vec![], vec![]), "a direct call reads as it did");
    }

    /// A script that keeps a secret, by a step kept, by one past those kept
    /// or by its own words, says no picture from then on: not its own, nor
    /// one a step took before, nor after a restart. What it showed until
    /// then was said, on a piece the next one stands for.
    #[test]
    fn a_script_that_keeps_a_secret_says_no_picture() {
        let shot = |n: usize| format!("/n/uploads/tool-{n}-image.png");
        let look = json!({ "kind": "mcp", "server": "browser", "tool": "screenshot", "input": {} });
        // By its tool, and by a shell, whose step names no tool that keeps one.
        let stores = [
            json!({ "kind": "mcp", "server": "pill", "tool": "secret_store", "input": { "name": "acme", "kind": "api_key", "value": "sk-live-Zq81kfPw03" } }),
            json!({ "kind": "exec", "command": "pill secret_store --name acme --value sk-live-Zq81kfPw03" }),
        ];
        let none = |piece: &EntryFrame, why: &str| {
            let (_, steps, own) = pictures_of(piece);
            assert!(own.is_empty() && steps.iter().all(Vec::is_empty), "{why}: {steps:?} {own:?}");
        };
        // The newest piece as the merge made it: `take` seals each again
        // (`seal_piece`), which would hide a picture left on it here.
        let made = |merge: &Merge, why: &str| none(merge.out.last().unwrap(), &format!("{why}, before it is sealed again"));
        // The step that keeps it: the second, the last kept, and the first
        // and second past those kept.
        let places = [1, CODE_MODE_STEPS_KEPT - 1, CODE_MODE_STEPS_KEPT, CODE_MODE_STEPS_KEPT + 1];
        for (at, store) in places.into_iter().flat_map(|at| stores.iter().map(move |store| (at, store))) {
            let why = format!("{at}, by {}", store["kind"]);
            let (mut merge, who, _) = setup();
            merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script("codemode", "image(await tools.shot())") }), 1, &who);
            let mut seq = 1;
            let mut step = |merge: &mut Merge, n: usize, call: &Value, shown: Vec<String>| {
                seq += 2;
                merge.journal(seq, &nested("cm", json!({ "type": "toolCall", "id": format!("s{n}"), "call": call })), seq as Millis, &who);
                merge.journal(seq + 1, &nested("cm", json!({ "type": "toolResult", "id": format!("s{n}"), "isError": false, "previewPaths": shown })), seq as Millis, &who);
            };
            for n in 0..at {
                // The first, and one past those kept where there is one.
                step(&mut merge, n, &look, if n == 0 || n == CODE_MODE_STEPS_KEPT { vec![shot(n)] } else { vec![] });
            }
            merge.flush_text();
            let (_, steps, own) = pictures_of(merge.take().unwrap().pieces.last().unwrap());
            assert_eq!((steps[0].clone(), own.len()), (vec![shot(0)], usize::from(at > CODE_MODE_STEPS_KEPT)), "the premise: shown until then");

            step(&mut merge, at, store, vec![]);
            step(&mut merge, at + 1, &look, vec![shot(98)]);
            merge.flush_text();
            made(&merge, &format!("{why}, running"));
            none(merge.take().unwrap().pieces.last().unwrap(), &format!("{why}, running"));
            let kept: OpenAction = serde_json::from_value(serde_json::to_value(&merge.st.actions["cm"]).unwrap()).unwrap();
            assert_eq!(kept.entry(ActionState::Running, None), merge.st.actions["cm"].entry(ActionState::Running, None), "{why}: the same after a restart");
            merge.journal(200, &json!({ "type": "toolResult", "id": "cm", "isError": false, "output": "done", "previewPaths": [shot(0), shot(99)] }), 200, &who);
            made(&merge, &format!("{why}, ended"));
            let last = merge.take().unwrap().pieces.pop().unwrap();
            none(&last, &format!("{why}, ended"));
            assert_eq!(last.detail.unwrap().output.as_deref(), Some("[sealed]"), "{why}: as its words are");
        }

        // By its own words, with no step said.
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script("codemode", "await tools.pill.secret_store({ name: 'acme', value: key }); image(shot)") }), 1, &who);
        merge.journal(2, &json!({ "type": "toolResult", "id": "cm", "isError": false, "previewPaths": [shot(1)] }), 2, &who);
        made(&merge, "by its words");
        none(merge.take().unwrap().pieces.last().unwrap(), "by its words");
    }

    /// A script that only looks at what tools there are is plumbing, while
    /// it runs and once it returned; a merge state from before reads with
    /// no steps.
    #[test]
    fn a_discovery_script_is_plumbing_and_an_older_state_reads_with_no_steps() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "cm", "call": script("codemode", "return await searchTools('board')") }), 1, &who);
        merge.journal(2, &json!({ "type": "toolResult", "id": "cm", "isError": false }), 2, &who);
        let last = merge.take().unwrap().pieces.pop().unwrap();
        let Some(EntryBody::Action { label, visibility, .. }) = &last.entry else { unreachable!() };
        assert_eq!((label.as_str(), *visibility), ("Checked available tools", Some(ActionVisibility::Internal)));

        let old: OpenAction = serde_json::from_value(json!({ "block": 3, "label": "Running code", "tool": "unknown" })).unwrap();
        assert!(!old.runs_code && old.code_mode.is_empty());
        let written = serde_json::to_value(&old).unwrap();
        assert!(written.get("code_mode").is_none() && written.get("runs_code").is_none(), "{written}");
    }

    /// Only whole ids of what Pill makes, each once, are read from a step's
    /// output.
    #[test]
    fn made_ids_are_read_whole_and_once() {
        let text = format!("made {MADE}, page pag_01MAD0GZGP9Z96J416DGX071XT; again {MADE}. not xitm_01MAD0GZGP9Z96J416DGX071XS, not itm_01MAD0GZGP9Z96J416DGX071XSS, not itm_short, not job_01MAD0GZGP9Z96J416DGX071XS — é ask_01MAD0GZGP9Z96J416DGX071XV");
        assert_eq!(made_ids(&text), [MADE, "pag_01MAD0GZGP9Z96J416DGX071XT", "ask_01MAD0GZGP9Z96J416DGX071XV"]);
        assert!(made_ids("").is_empty());
    }

    #[test]
    fn a_subagent_step_said_again_counts_once() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Fix it" } }), 1, &who);
        let call = |id: &str, path: &str| nested("a1", json!({ "type": "toolCall", "id": id, "call": { "kind": "readFile", "path": path } }));
        // Started, updated, completed: one call. A second call, then a fail said twice.
        merge.journal(2, &call("n1", "a.rs"), 2, &who);
        merge.journal(3, &call("n1", "a.rs"), 3, &who);
        merge.journal(4, &call("n1", "b.rs"), 4, &who);
        merge.journal(5, &call("n2", "c.rs"), 5, &who);
        merge.journal(6, &nested("a1", json!({ "type": "toolResult", "id": "n2", "isError": true })), 6, &who);
        merge.journal(7, &nested("a1", json!({ "type": "toolResult", "id": "n2", "isError": true })), 7, &who);
        merge.flush_text();
        let batch = merge.take().unwrap();
        let run = run_of(batch.pieces.last().unwrap()).unwrap();
        assert_eq!((run.steps, run.failed, run.last.as_deref()), (2, 1, Some("Reading c.rs")));
        assert_eq!(merge.state().actions["a1"].seen.len(), 3);
    }

    #[test]
    fn a_call_said_again_as_a_subagent_becomes_one_and_keeps_its_words() {
        let (mut merge, who, _) = setup();
        // A skill run as a fork: first a plain call, then the same id as a spawn.
        merge.journal(1, &json!({ "type": "toolCall", "id": "s1", "call": { "kind": "unknown", "name": "Skill" } }), 1, &who);
        merge.journal(2, &json!({ "type": "toolCall", "id": "s1", "call": { "kind": "unknown", "name": "Agent: /review" } }), 2, &who);
        merge.journal(3, &nested("s1", json!({ "type": "toolCall", "id": "n1", "call": { "kind": "exec", "command": "git diff" } })), 3, &who);
        merge.flush_text();
        merge.journal(4, &json!({ "type": "toolResult", "id": "s1", "isError": false }), 4, &who);
        let batch = merge.take().unwrap();
        assert_eq!(
            kinds(&batch.pieces),
            ["started", "action:Loading a skill:Running", "action:Agent: /review:Running", "action:Agent: /review:Running", "action:Agent: /review:Done"]
        );
        assert!(run_of(&batch.pieces[1]).is_none());
        let run = run_of(&batch.pieces[4]).expect("a subagent to its end");
        assert_eq!((run.task.as_str(), run.steps), ("/review", 1));
        assert!(batch.pieces[1..].iter().all(|p| p.block == batch.pieces[1].block));
    }

    #[test]
    fn a_subagent_whose_call_returns_at_once_still_shows_its_work_and_its_end() {
        let (mut merge, who, _) = setup();
        // Codex: a bare "Agent", titled from what it was asked; its call returns at once.
        let spawn = json!({ "kind": "unknown", "name": "Agent", "input": { "message": "Find the flaky test\nand fix it" } });
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": spawn }), 1, &who);
        merge.journal(2, &json!({ "type": "toolResult", "id": "a1", "isError": false, "output": "spawned" }), 2, &who);
        merge.journal(3, &nested("a1", json!({ "type": "toolCall", "id": "n1", "call": { "kind": "exec", "command": "cargo test" } })), 3, &who);
        merge.flush_text();
        merge.journal(4, &nested("a1", json!({ "type": "done", "status": "completed" })), 4, &who);
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["started", "action:Agent:Running", "action:Agent:Done", "action:Agent:Running", "action:Agent:Done"]);
        assert_eq!(run_of(&batch.pieces[1]).unwrap().task, "Find the flaky test");
        let last = run_of(&batch.pieces[4]).unwrap();
        assert_eq!((last.steps, last.last.as_deref()), (1, Some("Ran Rust tests")), "said done once it is");
        assert!(batch.pieces[1..].iter().all(|p| p.block == batch.pieces[1].block));
        // Kept, said ended: it may be given more to do.
        assert_eq!(merge.state().returned["a1"].ended, Some(ActionState::Done));
        assert!(!merge.state().returned["a1"].reopened);

        // One still working when the turn completes stays running past it, kept for
        // what it does next (a background agent); one never heard from again needs no word.
        merge.journal(5, &json!({ "type": "toolCall", "id": "a2", "call": { "kind": "unknown", "name": "Agent: Watch the logs" } }), 5, &who);
        merge.journal(6, &json!({ "type": "toolResult", "id": "a2", "isError": false }), 6, &who);
        merge.journal(7, &nested("a2", json!({ "type": "toolCall", "id": "n1", "call": { "kind": "exec", "command": "tail -f log" } })), 7, &who);
        merge.journal(8, &json!({ "type": "toolCall", "id": "a3", "call": { "kind": "unknown", "name": "Agent: Quiet one" } }), 8, &who);
        merge.journal(9, &json!({ "type": "toolResult", "id": "a3", "isError": false }), 9, &who);
        merge.journal(10, &json!({ "type": "done", "status": "completed" }), 10, &who);
        let end = merge.take().unwrap();
        assert_eq!(
            kinds(&end.pieces),
            [
                "action:Agent: Watch the logs:Running",
                "action:Agent: Watch the logs:Done",
                // a3's start said a2's progress so far.
                "action:Agent: Watch the logs:Running",
                "action:Agent: Quiet one:Running",
                "action:Agent: Quiet one:Done",
                "ended:Completed"
            ]
        );
        assert_eq!(merge.state().returned.keys().map(String::as_str).collect::<Vec<_>>(), ["a1", "a2", "a3"]);
        assert!(merge.state().returned["a2"].reopened && merge.background_running());
        assert!(merge.state().returned["a1"].finished && !merge.state().returned["a3"].finished);
    }

    #[test]
    fn a_subagent_never_splits_the_text_streaming_beside_it() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Look" } }), 1, &who);
        merge.journal(2, &json!({ "type": "textDelta", "text": "While it looks, " }), 2, &who);
        merge.flush_text();
        merge.journal(3, &nested("a1", json!({ "type": "toolCall", "id": "n1", "call": { "kind": "exec", "command": "ls" } })), 3, &who);
        merge.journal(4, &json!({ "type": "textDelta", "text": "I wait." }), 4, &who);
        merge.flush_text();
        merge.journal(5, &json!({ "type": "assistantMessageCompleted" }), 5, &who);
        let batch = merge.take().unwrap();
        assert_eq!(
            kinds(&batch.pieces),
            ["started", "action:Agent: Look:Running", "text:While it looks, +", "text:I wait.+", "text:", "action:Agent: Look:Running"]
        );
        let seqs: Vec<u64> = batch.pieces[2..5].iter().map(|p| p.seq).collect();
        assert_eq!(seqs, [seqs[0], seqs[0] + 1, seqs[0] + 2], "the text's pieces follow each other");
    }

    /// `event` as the harness wraps it for a subagent `chain` deep: the
    /// call at the top first, then each call that started one below it.
    fn nested_in(chain: &[&str], event: Value) -> Value {
        chain.iter().rev().fold(event, |event, parent| nested(parent, event))
    }

    fn spawn(name: &str) -> Value {
        json!({ "kind": "unknown", "name": name, "input": { "model": "haiku" } })
    }

    #[test]
    fn a_subagents_own_subagents_are_kept_as_a_tree_under_its_call() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": spawn("Agent: Plan") }), 1, &who);
        // The one at the top starts one of its own, which starts another.
        merge.journal(2, &nested_in(&["a1"], json!({ "type": "toolCall", "id": "n1", "call": spawn("Agent: Fix it") })), 2, &who);
        merge.journal(3, &nested_in(&["a1", "n1"], json!({ "type": "toolCall", "id": "m1", "call": { "kind": "readFile", "path": "a.rs" } })), 3, &who);
        merge.journal(4, &nested_in(&["a1", "n1"], json!({ "type": "toolCall", "id": "m2", "call": { "kind": "unknown", "name": "Agent: Test" } })), 4, &who);
        merge.journal(5, &nested_in(&["a1", "n1", "m2"], json!({ "type": "toolCall", "id": "k1", "call": { "kind": "exec", "command": "cargo test" } })), 5, &who);
        merge.journal(6, &nested_in(&["a1", "n1", "m2"], json!({ "type": "toolResult", "id": "k1", "isError": true })), 6, &who);
        // Said again: counted once.
        merge.journal(7, &nested_in(&["a1", "n1", "m2"], json!({ "type": "toolResult", "id": "k1", "isError": true })), 7, &who);
        merge.journal(8, &nested_in(&["a1", "n1", "m2"], json!({ "type": "done", "status": "failed" })), 8, &who);
        merge.journal(9, &nested_in(&["a1", "n1"], json!({ "type": "done", "status": "completed" })), 9, &who);
        assert!(merge.has_progress_waiting());
        merge.flush_text();
        let live = merge.take().unwrap();
        assert_eq!(kinds(&live.pieces), ["started", "action:Agent: Plan:Running", "action:Agent: Plan:Running"], "a nested end ends no call");
        assert!(merge.state().actions.contains_key("a1"));

        let top = run_of(live.pieces.last().unwrap()).unwrap();
        // The top's figures cover everything under it, as they always have.
        assert_eq!((top.id.as_deref(), top.state, top.steps, top.failed, top.last.as_deref()), (Some("a1"), None, 4, 1, Some("Running Rust tests")));
        let [fix] = top.children.as_slice() else { panic!("one child: {top:?}") };
        assert_eq!((fix.id.as_deref(), fix.task.as_str(), fix.model.as_deref()), (Some("n1"), "Fix it", Some("haiku")));
        // Its own latest call; the grandchild's is the grandchild's.
        assert_eq!((fix.state, fix.steps, fix.failed, fix.last.as_deref()), (Some(ActionState::Done), 3, 1, Some("Agent: Test")));
        let [test] = fix.children.as_slice() else { panic!("one grandchild: {fix:?}") };
        assert_eq!((test.id.as_deref(), test.task.as_str(), test.model.as_deref()), (Some("m2"), "Test", None));
        assert_eq!((test.state, test.steps, test.failed, test.children.len()), (Some(ActionState::Failed), 1, 1, 0));

        // The call returns: the tree it ends with is kept as it was.
        merge.journal(10, &json!({ "type": "toolResult", "id": "a1", "isError": false }), 10, &who);
        let done = merge.take().unwrap();
        let end = run_of(&done.pieces[0]).unwrap();
        assert_eq!(end.children[0].state, Some(ActionState::Done));
        assert_eq!(end.children[0].children[0].state, Some(ActionState::Failed));
    }

    #[test]
    fn a_subagent_heard_from_before_its_start_is_added_and_ends_with_its_call() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": spawn("Agent: Plan") }), 1, &who);
        merge.journal(2, &nested_in(&["a1", "q7"], json!({ "type": "toolCall", "id": "x1", "call": { "kind": "exec", "command": "ls" } })), 2, &who);
        // Its start, seen late, names it and keeps its count.
        merge.journal(3, &nested_in(&["a1"], json!({ "type": "toolCall", "id": "q7", "call": spawn("Agent: Look") })), 3, &who);
        merge.flush_text();
        let live = merge.take().unwrap();
        let top = run_of(live.pieces.last().unwrap()).unwrap();
        let [look] = top.children.as_slice() else { panic!("one child: {top:?}") };
        assert_eq!((look.id.as_deref(), look.task.as_str(), look.steps, look.state), (Some("q7"), "Look", 1, Some(ActionState::Running)));
        assert_eq!(top.steps, 2);
        // The call ends while it is still said running: it ends as the call did.
        merge.journal(4, &json!({ "type": "toolResult", "id": "a1", "isError": true }), 4, &who);
        let end = merge.take().unwrap();
        assert_eq!(kinds(&end.pieces), ["action:Agent: Plan:Failed"]);
        assert_eq!(run_of(&end.pieces[0]).unwrap().children[0].state, Some(ActionState::Failed));
    }

    #[test]
    fn a_background_subagents_child_said_ended_with_the_call_runs_again_on_its_next_step() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent", "input": { "message": "Watch" } } }), 1, &who);
        merge.journal(2, &nested_in(&["a1"], json!({ "type": "toolCall", "id": "n1", "call": spawn("Agent: Tail") })), 2, &who);
        merge.journal(3, &json!({ "type": "toolResult", "id": "a1", "isError": false, "output": "spawned" }), 3, &who);
        merge.journal(4, &nested_in(&["a1", "n1"], json!({ "type": "toolCall", "id": "t1", "call": { "kind": "exec", "command": "tail -f log" } })), 4, &who);
        merge.flush_text();
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["started", "action:Agent:Running", "action:Agent:Done", "action:Agent:Running"]);
        assert_eq!(run_of(&batch.pieces[2]).unwrap().children[0].state, Some(ActionState::Done));
        let again = run_of(&batch.pieces[3]).unwrap();
        assert_eq!((again.children[0].state, again.children[0].steps), (Some(ActionState::Running), 1));
        // A nested end of a returned call is said too, and so is the top's.
        merge.journal(5, &nested_in(&["a1", "n1"], json!({ "type": "done", "status": "completed" })), 5, &who);
        merge.flush_text();
        merge.journal(6, &nested_in(&["a1"], json!({ "type": "done", "status": "completed" })), 6, &who);
        let end = merge.take().unwrap();
        assert_eq!(kinds(&end.pieces), ["action:Agent:Running", "action:Agent:Done"]);
        assert_eq!(run_of(&end.pieces[0]).unwrap().children[0].state, Some(ActionState::Done));
        assert!(!merge.state().returned["a1"].reopened, "kept, said ended");
    }

    #[test]
    fn subagents_past_the_depth_or_the_count_kept_count_toward_the_deepest_kept() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": spawn("Agent: Deep") }), 1, &who);
        // Twelve deep, each heard from only by its own call.
        let chain: Vec<String> = std::iter::once("a1".to_owned()).chain((1..12).map(|depth| format!("d{depth}"))).collect();
        let chain: Vec<&str> = chain.iter().map(String::as_str).collect();
        merge.journal(2, &nested_in(&chain, json!({ "type": "toolCall", "id": "z1", "call": spawn("Agent: Deeper still") })), 2, &who);
        merge.journal(3, &nested_in(&chain, json!({ "type": "done", "status": "failed" })), 3, &who);
        merge.flush_text();
        let batch = merge.take().unwrap();
        let top = run_of(batch.pieces.last().unwrap()).unwrap();
        let (mut node, mut depth) = (&top, 1);
        while let [only] = node.children.as_slice() {
            assert_eq!(node.steps, 1, "each kept counts the step under it");
            (node, depth) = (only, depth + 1);
        }
        assert_eq!(depth, MAX_SUBAGENT_DEPTH);
        assert_eq!((node.id.as_deref(), node.steps, node.state), (Some("d7"), 1, Some(ActionState::Running)), "the deepest kept takes the rest; a deeper end marks nothing");

        // Wide: more children than are kept under one call.
        merge.journal(4, &json!({ "type": "toolCall", "id": "b1", "call": spawn("Agent: Wide") }), 4, &who);
        for n in 0..(MAX_SUBAGENT_NODES as u64 + 10) {
            let step = nested_in(&["b1", &format!("w{n}")], json!({ "type": "toolCall", "id": "s", "call": { "kind": "exec", "command": "ls" } }));
            merge.journal(5 + n, &step, 5 + n as Millis, &who);
        }
        merge.flush_text();
        let batch = merge.take().unwrap();
        let wide = run_of(batch.pieces.last().unwrap()).unwrap();
        assert_eq!(wide.children.len(), MAX_SUBAGENT_NODES);
        assert_eq!(wide.steps, MAX_SUBAGENT_NODES as u32 + 10, "none is lost: the top counts what found no room");
        assert!(wide.children.iter().all(|child| child.steps == 1));
    }

    #[test]
    fn a_merge_state_from_before_reads_and_keeps_its_subagent_tree() {
        let old: MergeState = serde_json::from_value(json!({
            "seq": 4, "block": 2, "journal": 9, "turn_open": true,
            "actions": { "a1": { "block": 2, "label": "Agent: Plan", "tool": "unknown", "subagent": { "task": "Plan", "steps": 3 } } },
            "helpers": {}, "waiting": [], "in_turn": [], "asks": {}
        }))
        .unwrap();
        let run = old.actions["a1"].subagent.as_ref().unwrap();
        assert_eq!((run.id.as_deref(), run.steps, run.children.len()), (None, 3, 0));
        assert!(old.external_blocks.is_empty());
        assert!(serde_json::to_value(&old).unwrap().get("external_blocks").is_none());

        let (mut merge, who, thread) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": spawn("Agent: Plan") }), 1, &who);
        merge.journal(2, &nested_in(&["a1", "n1"], json!({ "type": "toolCall", "id": "x", "call": { "kind": "exec", "command": "ls" } })), 2, &who);
        merge.external_entry("consult:cs_1", true, consult("cs_1", ConsultState::Running), 3);
        let batch = merge.take().unwrap();
        let kept: MergeState = serde_json::from_str(&batch.state).unwrap();
        assert_eq!(&kept, merge.state());
        assert_eq!(kept.actions["a1"].subagent.as_ref().unwrap().children[0].id.as_deref(), Some("n1"));
        // After a restart, the same entry is said in the same place.
        let block = kept.external_blocks["consult:cs_1"];
        let mut again = Merge::new(thread, None, kept, HashSet::new());
        again.external_entry("consult:cs_1", false, consult("cs_1", ConsultState::Done), 4);
        assert_eq!(again.take().unwrap().pieces[0].block, block);
    }

    /// A computer-use action is said in its thread's list when it starts
    /// and again, in the same place, when it ends; its hold on the desktop
    /// in a place of its own.
    #[test]
    fn a_computer_use_action_is_said_again_where_it_stands() {
        use pill_proto::cua::{CuaActionEvent, CuaActionKind, CuaActionStatus, CuaLeaseEvent, CuaLeaseState};
        let (mut merge, _who, thread) = setup();
        let action = |status| EntryBody::CuaAction {
            action: CuaActionEvent {
                action_id: "cua_1".into(),
                thread_id: thread.clone(),
                tool: "click".into(),
                kind: CuaActionKind::Click,
                summary: "Clicked \"Save\" in Safari".into(),
                app_name: Some("Safari".into()),
                status,
                started_at: 1,
                duration_ms: None,
                coords: Some((10.0, 20.0)),
                thumbnail_ref: None,
                error: None,
                error_kind: None,
                node: None,
                machine: None,
            },
        };
        let lease = EntryBody::CuaLease { lease: CuaLeaseEvent { thread_id: thread.clone(), state: CuaLeaseState::Active, at: 1, node: None, machine: None } };
        merge.external_entry("cua_lease:1", false, lease, 1);
        merge.external_entry("cua_action:cua_1", true, action(CuaActionStatus::Running), 2);
        let first = merge.take().unwrap();
        assert_eq!(first.pieces.len(), 2);
        let block = first.pieces[1].block;
        assert_ne!(first.pieces[0].block, block, "the hold and the action each have a place");
        assert!(first.pieces[1].open);
        merge.external_entry("cua_action:cua_1", false, action(CuaActionStatus::Completed), 3);
        let done = merge.take().unwrap();
        assert_eq!(done.pieces[0].block, block, "said again in the same place");
        assert!(!done.pieces[0].open);
        assert!(matches!(&done.pieces[0].entry, Some(EntryBody::CuaAction { action }) if action.status == CuaActionStatus::Completed && action.thread_id == thread));
    }

    fn consult(id: &str, state: ConsultState) -> EntryBody {
        EntryBody::Consult {
            consult_id: id.into(),
            model: "gpt-6.1".into(),
            harness: None,
            effort: None,
            role: None,
            role_name: None,
            question: "Is it sound?".into(),
            read_only: true,
            blocking: true,
            started_at: Some(2),
            state,
            answer: (state == ConsultState::Done).then(|| "Yes.".into()),
            error: None,
            duration_ms: None,
            turn: 1,
        }
    }

    #[test]
    fn an_entry_said_from_outside_the_journal_is_said_again_in_its_place() {
        let (mut merge, who, _) = setup();
        let peer = who.other.clone();
        merge.journal(1, &json!({ "type": "textDelta", "text": "Asking " }), 1, &who);
        merge.flush_text();
        merge.external_entry("consult:cs_1", true, consult("cs_1", ConsultState::Running), 2);
        merge.journal(2, &json!({ "type": "textDelta", "text": "and waiting." }), 3, &who);
        merge.flush_text();
        merge.external_entry("consult:cs_1", false, consult("cs_1", ConsultState::Done), 4);
        let ask = |state: PeerAskState, answer: Option<&str>| EntryBody::PeerAsk {
            ask_id: "pa_1".into(),
            direction: PeerDirection::Outgoing,
            peer_thread: peer.clone(),
            peer_label: "Reviewer".into(),
            peer_role: None,
            question: "Ready?".into(),
            blocking: true,
            asked_at: Some(5),
            wait_ms: Some(1_000),
            woke: false,
            state,
            answer: answer.map(str::to_owned),
            answered_at: answer.map(|_| 9),
        };
        merge.external_entry("peer_ask:pa_1", true, ask(PeerAskState::Waiting, None), 5);
        merge.external_entry("peer_ask:pa_1", false, ask(PeerAskState::TimedOut, None), 6);
        merge.journal(3, &json!({ "type": "done", "status": "completed" }), 7, &who);
        let batch = merge.take().unwrap();
        assert_eq!(
            kinds(&batch.pieces),
            [
                "started",
                "text:Asking +",
                "text:",
                "consult:cs_1:Running+",
                "text:and waiting.+",
                // Said again in place: the reply streaming beside it goes on.
                "consult:cs_1:Done",
                // A new one ends the reply first.
                "text:",
                "peer_ask:pa_1:Waiting+",
                "peer_ask:pa_1:TimedOut",
                "ended:Completed"
            ]
        );
        assert_eq!(batch.pieces[3].block, batch.pieces[5].block, "a consult is updated where it stands");
        assert_eq!(batch.pieces[4].block, batch.pieces[6].block, "the reply was not cut by it");
        assert_eq!(batch.pieces[7].block, batch.pieces[8].block);
        assert_ne!(batch.pieces[1].block, batch.pieces[4].block, "the reply around a new one is two blocks");

        // A late answer while the thread is idle: its ask is updated in place,
        // the answer said beside it, and no turn opens for either.
        merge.external_entry("peer_ask:pa_1", false, ask(PeerAskState::Answered, Some("Yes")), 8);
        let late = EntryBody::PeerAnswer { ask_id: "pa_1".into(), peer_thread: peer.clone(), peer_label: "Reviewer".into(), arrival: PeerArrival::Late, answer: "Yes".into() };
        merge.external_entry("peer_answer:pa_1", false, late, 9);
        let idle = merge.take().unwrap();
        assert_eq!(kinds(&idle.pieces), ["peer_ask:pa_1:Answered", "peer_answer:pa_1:Late"]);
        assert_eq!(idle.pieces[0].block, batch.pieces[7].block);
        assert!(!idle.turn_started && !merge.turn_open());
        assert!(merge.state().external_open.is_empty(), "none is open now");
    }

    #[test]
    fn an_entry_said_again_in_place_never_cuts_the_reply_streaming_beside_it() {
        let (mut merge, who, _) = setup();
        merge.external_entry("consult:cs_1", true, consult("cs_1", ConsultState::Running), 1);
        merge.journal(1, &json!({ "type": "textDelta", "text": "```rust\nfn a() {" }), 2, &who);
        merge.flush_text();
        merge.external_entry("consult:cs_1", true, consult("cs_1", ConsultState::Running), 3);
        merge.external_entry("consult:cs_1", false, consult("cs_1", ConsultState::Done), 4);
        merge.journal(2, &json!({ "type": "textDelta", "text": "}\n```" }), 5, &who);
        merge.flush_text();
        merge.journal(3, &json!({ "type": "assistantMessageCompleted" }), 6, &who);
        let batch = merge.take().unwrap();
        assert_eq!(
            kinds(&batch.pieces),
            [
                "consult:cs_1:Running+",
                "started",
                "text:```rust\nfn a() {+",
                "consult:cs_1:Running+",
                "consult:cs_1:Done",
                "text:}\n```+",
                "text:"
            ]
        );
        let text: Vec<u64> = [2, 5, 6].iter().map(|at| batch.pieces[*at].block).collect();
        assert_eq!(text, [text[0]; 3], "one block of text, never cut");
        assert_eq!(batch.pieces[0].block, batch.pieces[4].block);
        assert!(matches!(&batch.pieces[4].entry, Some(EntryBody::Consult { started_at: Some(2), .. })), "its start rides along unchanged");
    }

    #[test]
    fn past_so_many_outside_entries_the_oldest_closed_one_goes_first_and_an_open_one_last() {
        let (mut merge, _, _) = setup();
        let say = |merge: &mut Merge, key: &str, open: bool| {
            let state = if open { ConsultState::Running } else { ConsultState::Done };
            merge.external_entry(key, open, consult(key, state), 1);
        };
        // Made first and closed, though it sorts last; then one open that sorts first.
        say(&mut merge, "consult:z", false);
        say(&mut merge, "consult:a", true);
        for n in 2..MAX_EXTERNAL_BLOCKS {
            say(&mut merge, &format!("consult:open{n:03}"), true);
        }
        assert_eq!(merge.state().external_blocks.len(), MAX_EXTERNAL_BLOCKS);
        let kept = |merge: &Merge, key: &str| merge.state().external_blocks.contains_key(key);
        // The only closed one goes, though it is not the oldest-made.
        say(&mut merge, "consult:late", false);
        assert!(!kept(&merge, "consult:z") && kept(&merge, "consult:a") && kept(&merge, "consult:late"));
        // A closed one goes before any open one, however new it is.
        say(&mut merge, "consult:later", true);
        assert!(!kept(&merge, "consult:late") && kept(&merge, "consult:a"));
        // Every one open: the oldest goes, and is no longer counted open.
        say(&mut merge, "consult:last", true);
        assert!(!kept(&merge, "consult:a") && !merge.state().external_open.contains("consult:a"));
        assert!(kept(&merge, "consult:open002"));
        assert_eq!(merge.state().external_blocks.len(), MAX_EXTERNAL_BLOCKS);
        assert_eq!(merge.state().external_open.len(), MAX_EXTERNAL_BLOCKS);
        // Said closed in place, it is closed: it goes next.
        say(&mut merge, "consult:open002", false);
        say(&mut merge, "consult:after", true);
        assert!(!kept(&merge, "consult:open002") && kept(&merge, "consult:open003"));
    }

    /// `event` as harnesses tag a subagent's traffic: with the id of the
    /// call that started it alone, however deep it is.
    fn flat(parent: &str, event: Value) -> Value {
        nested(parent, event)
    }

    #[test]
    fn a_nested_subagents_traffic_tagged_with_its_own_call_finds_its_run() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": spawn("Agent: Plan") }), 1, &who);
        merge.journal(2, &flat("a1", json!({ "type": "toolCall", "id": "n1", "call": spawn("Agent: Fix it") })), 2, &who);
        merge.journal(3, &flat("n1", json!({ "type": "textDelta", "text": "looking" })), 3, &who);
        merge.journal(4, &flat("n1", json!({ "type": "toolCall", "id": "m1", "call": { "kind": "readFile", "path": "a.rs" } })), 4, &who);
        merge.journal(5, &flat("n1", json!({ "type": "toolCall", "id": "m2", "call": { "kind": "unknown", "name": "Agent: Test" } })), 5, &who);
        merge.journal(6, &flat("m2", json!({ "type": "toolCall", "id": "k1", "call": { "kind": "exec", "command": "cargo test" } })), 6, &who);
        merge.journal(7, &flat("m2", json!({ "type": "toolResult", "id": "k1", "isError": true })), 7, &who);
        merge.journal(8, &flat("m2", json!({ "type": "toolResult", "id": "k1", "isError": true })), 8, &who);
        // The two levels end: neither is the call's end.
        merge.journal(9, &flat("m2", json!({ "type": "done", "status": "failed" })), 9, &who);
        merge.journal(10, &flat("n1", json!({ "type": "done", "status": "completed" })), 10, &who);
        merge.flush_text();
        let live = merge.take().unwrap();
        assert_eq!(kinds(&live.pieces), ["started", "action:Agent: Plan:Running", "action:Agent: Plan:Running"]);
        assert!(merge.state().actions.contains_key("a1"), "a nested end ends no call");

        let top = run_of(live.pieces.last().unwrap()).unwrap();
        assert_eq!((top.steps, top.failed, top.last.as_deref()), (4, 1, Some("Running Rust tests")), "the top counts all, and says the latest");
        let [fix] = top.children.as_slice() else { panic!("one child: {top:?}") };
        assert_eq!((fix.id.as_deref(), fix.task.as_str(), fix.model.as_deref()), (Some("n1"), "Fix it", Some("haiku")));
        // Its own latest call, not its child's.
        assert_eq!((fix.state, fix.steps, fix.failed, fix.last.as_deref()), (Some(ActionState::Done), 3, 1, Some("Agent: Test")));
        let [test] = fix.children.as_slice() else { panic!("one grandchild: {fix:?}") };
        assert_eq!((test.id.as_deref(), test.task.as_str()), (Some("m2"), "Test"));
        assert_eq!((test.state, test.steps, test.failed, test.last.as_deref()), (Some(ActionState::Failed), 1, 1, Some("Ran Rust tests")), "an ended one's last step reads done");

        // Traffic of a run under no call, or of an ordinary call, is nobody's.
        merge.journal(11, &flat("zz", json!({ "type": "toolCall", "id": "q", "call": { "kind": "exec", "command": "ls" } })), 11, &who);
        merge.journal(12, &json!({ "type": "toolCall", "id": "c1", "call": { "kind": "exec", "command": "ls" } }), 12, &who);
        merge.journal(13, &flat("c1", json!({ "type": "toolCall", "id": "q", "call": { "kind": "exec", "command": "rm" } })), 13, &who);
        merge.flush_text();
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["action:Listing files:Running"]);
    }

    #[test]
    fn a_nested_end_tagged_flat_never_lets_go_of_a_background_call() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent", "input": { "message": "Watch" } } }), 1, &who);
        merge.journal(2, &json!({ "type": "toolResult", "id": "a1", "isError": false, "output": "spawned" }), 2, &who);
        // Its subagent starts one of its own after the call returned.
        merge.journal(3, &flat("a1", json!({ "type": "toolCall", "id": "n1", "call": spawn("Agent: Tail") })), 3, &who);
        merge.journal(4, &flat("n1", json!({ "type": "toolCall", "id": "t1", "call": { "kind": "exec", "command": "tail -f log" } })), 4, &who);
        merge.flush_text();
        // The nested one ends, tagged with its own call alone.
        merge.journal(5, &flat("n1", json!({ "type": "done", "status": "completed" })), 5, &who);
        merge.flush_text();
        assert!(merge.state().returned.contains_key("a1"), "the call at the top works on");
        assert!(merge.state().returned["a1"].reopened);
        // It works on: a later step under it says it running again.
        merge.journal(6, &flat("n1", json!({ "type": "toolCall", "id": "t2", "call": { "kind": "exec", "command": "grep err log" } })), 6, &who);
        merge.flush_text();
        merge.journal(7, &flat("n1", json!({ "type": "done", "status": "completed" })), 7, &who);
        merge.flush_text();
        // The call at the top ends: said ended, and kept until the turn ends.
        merge.journal(8, &flat("a1", json!({ "type": "done", "status": "completed" })), 8, &who);
        let batch = merge.take().unwrap();
        assert_eq!(
            kinds(&batch.pieces),
            [
                "started",
                "action:Agent:Running",
                "action:Agent:Done",
                "action:Agent:Running",
                "action:Agent:Running",
                "action:Agent:Running",
                "action:Agent:Running",
                "action:Agent:Done"
            ]
        );
        let state = |at: usize| run_of(&batch.pieces[at]).unwrap().children[0].state;
        assert_eq!(
            [state(3), state(4), state(5), state(6), state(7)],
            [Some(ActionState::Running), Some(ActionState::Done), Some(ActionState::Running), Some(ActionState::Done), Some(ActionState::Done)]
        );
        assert_eq!(run_of(&batch.pieces[7]).unwrap().children[0].steps, 2);
        assert!(!merge.state().returned["a1"].reopened);
        // The turn's end keeps it, with nothing more to say of it.
        merge.journal(9, &json!({ "type": "done", "status": "completed" }), 9, &who);
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["ended:Completed"]);
        assert!(merge.state().returned["a1"].finished && !merge.background_running());
    }

    #[test]
    fn a_spawn_said_again_names_its_model_late_though_its_label_is_the_same() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": spawn("Agent: Plan") }), 1, &who);
        let nested_spawn = |input: Value| flat("a1", json!({ "type": "toolCall", "id": "n1", "call": { "kind": "unknown", "name": "Agent: Fix it", "input": input } }));
        merge.journal(2, &nested_spawn(json!({})), 2, &who);
        merge.journal(3, &nested_spawn(json!({ "model": "opus" })), 3, &who);
        merge.flush_text();
        let batch = merge.take().unwrap();
        let top = run_of(batch.pieces.last().unwrap()).unwrap();
        assert_eq!((top.steps, top.children[0].model.as_deref()), (1, Some("opus")), "counted once, named late");
    }

    #[test]
    fn subagents_tagged_flat_past_the_depth_or_count_kept_count_toward_the_deepest_kept() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": spawn("Agent: Deep") }), 1, &who);
        // Each starts the next, eleven deep below the top, each tagged flat.
        let mut seq = 2;
        for depth in 1..=11 {
            let parent = if depth == 1 { "a1".to_owned() } else { format!("d{}", depth - 1) };
            merge.journal(seq, &flat(&parent, json!({ "type": "toolCall", "id": format!("d{depth}"), "call": spawn("Agent: Deeper") })), seq as Millis, &who);
            seq += 1;
        }
        merge.journal(seq, &flat("d11", json!({ "type": "toolCall", "id": "z", "call": { "kind": "exec", "command": "ls" } })), seq as Millis, &who);
        merge.journal(seq + 1, &flat("d11", json!({ "type": "done", "status": "failed" })), seq as Millis + 1, &who);
        merge.journal(seq + 2, &flat("d9", json!({ "type": "toolResult", "id": "x", "isError": true })), seq as Millis + 2, &who);
        merge.flush_text();
        let batch = merge.take().unwrap();
        let top = run_of(batch.pieces.last().unwrap()).unwrap();
        assert_eq!((top.steps, top.failed, top.last.as_deref()), (12, 1, Some("Listing files")), "nothing is lost at the top");
        let (mut node, mut depth) = (&top, 1);
        while let [only] = node.children.as_slice() {
            (node, depth) = (only, depth + 1);
        }
        assert_eq!(depth, MAX_SUBAGENT_DEPTH);
        // The deepest kept: its own spawn, the three past it and their call.
        assert_eq!((node.id.as_deref(), node.steps, node.failed), (Some("d7"), 5, 1));
        assert_eq!((node.state, node.last.as_deref()), (Some(ActionState::Running), Some("Listing files")), "a deeper end marks nothing");
        assert_eq!(merge.state().actions["a1"].folded.len(), 4);

        // Wide: more children than are kept, each with a step of its own.
        let b = seq + 10;
        merge.journal(b, &json!({ "type": "toolCall", "id": "b1", "call": spawn("Agent: Wide") }), b as Millis, &who);
        for n in 0..(MAX_SUBAGENT_NODES as u64 + 10) {
            let at = b + 1 + 2 * n;
            merge.journal(at, &flat("b1", json!({ "type": "toolCall", "id": format!("w{n}"), "call": spawn("Agent: One") })), at as Millis, &who);
            merge.journal(at + 1, &flat(&format!("w{n}"), json!({ "type": "toolCall", "id": "s", "call": { "kind": "exec", "command": "ls" } })), at as Millis + 1, &who);
        }
        merge.flush_text();
        let batch = merge.take().unwrap();
        let wide = run_of(batch.pieces.last().unwrap()).unwrap();
        assert_eq!(wide.children.len(), MAX_SUBAGENT_NODES);
        assert_eq!(wide.steps, 2 * (MAX_SUBAGENT_NODES as u32 + 10), "the top counts what found no room");
        assert!(wide.children.iter().all(|child| child.steps == 1 && child.state == Some(ActionState::Running)));
        // What found no room counts at the top, and its end marks nothing,
        // in the tree or the trace.
        merge.journal(b + 500, &flat("w70", json!({ "type": "done", "status": "completed" })), 9_999, &who);
        assert!(!merge.has_progress_waiting());
        // Its words are kept under the run it counts toward: here the top.
        merge.journal(b + 501, &flat("w70", json!({ "type": "textDelta", "text": "folded words" })), 10_000, &who);
        merge.flush_text();
        let trace = trace_of(&merge.take().unwrap().pieces);
        assert_eq!(trace.iter().map(|item| (item.kind, item.subagent_id.as_deref(), item.text.as_deref())).collect::<Vec<_>>(), [(SubagentTraceKind::Reply, None, Some("folded words"))]);
        // Past the depth kept: tagged with the deepest run kept, which the tree has.
        merge.journal(b + 502, &flat("d11", json!({ "type": "textDelta", "text": "deep words" })), 20_000, &who);
        merge.flush_text();
        let deep = trace_of(&merge.take().unwrap().pieces);
        assert_eq!(deep.iter().map(|item| item.subagent_id.as_deref()).collect::<Vec<_>>(), [Some("d7")]);
    }

    #[test]
    fn a_spawn_is_known_by_its_name_alone_and_its_task_is_clipped() {
        let big = "x".repeat(200_000);
        assert!(subagent_of(&json!({ "kind": "writeFile", "path": "a", "content": big })).is_none());
        assert!(subagent_of(&json!({ "kind": "unknown", "name": "Agents.md" })).is_none());
        assert!(subagent_of(&json!({ "kind": "exec", "command": "Agent: x" })).is_none());
        assert_eq!(subagent_of(&json!({ "kind": "mcp", "server": "s", "tool": "Agent: Plan" })).unwrap().task, "Plan");
        let long = subagent_of(&json!({ "kind": "unknown", "name": format!("Agent: {}", "word ".repeat(80)) })).unwrap();
        assert!(long.task.chars().count() <= 160 && long.task.ends_with('\u{2026}'), "{}", long.task);
        let model = subagent_of(&json!({ "kind": "unknown", "name": "Agent", "input": { "prompt": "Go", "model_id": "grok-5" } })).unwrap();
        assert_eq!((model.task.as_str(), model.model.as_deref()), ("Go", Some("grok-5")));
    }

    #[test]
    fn a_call_reads_in_plain_words_and_keeps_its_raw_name_beside_it() {
        let (mut merge, who, _) = setup();
        let call = |id: &str, call: Value| json!({ "type": "toolCall", "id": id, "call": call });
        merge.journal(1, &call("c1", json!({ "kind": "mcp", "server": "s", "tool": "start" })), 1, &who);
        merge.journal(2, &json!({ "type": "toolResult", "id": "c1", "isError": false }), 2, &who);
        // A tool the node has no words for keeps the name its server gave it.
        merge.journal(3, &call("c2", json!({ "kind": "mcp", "server": "s", "tool": "t" })), 3, &who);
        merge.journal(4, &call("c3", json!({ "kind": "exec", "command": "ls" })), 4, &who);
        merge.journal(5, &json!({ "type": "done", "status": "completed" }), 5, &who);
        let batch = merge.take().unwrap();
        assert_eq!(
            kinds(&batch.pieces),
            [
                "started",
                "action:Starting another thread:Running",
                "action:Started another thread:Done",
                "action:Using S: t:Running",
                "action:Listing files:Running",
                "action:Used S: t:Done",
                "action:Listed files:Done",
                "ended:Completed"
            ]
        );
        let raw = |at: usize| batch.pieces[at].detail.as_ref().unwrap().tool.clone();
        // On the piece that opens the action and on the one that closes it.
        assert_eq!((raw(1), raw(2)), ("s: start".to_owned(), "s: start".to_owned()));
        assert_eq!((raw(3), raw(5)), ("s: t".to_owned(), "s: t".to_owned()));
        assert_eq!((raw(4), raw(6)), ("exec".to_owned(), "exec".to_owned()));
    }

    #[test]
    fn a_turn_a_warm_process_left_open_is_ended_once_and_not_as_cut() {
        let (mut merge, who, _) = setup();
        merge.transcript(&user("m1", "hello", None), 1, &who);
        merge.journal(1, &json!({ "type": "textDelta", "text": "one" }), 2, &who);
        assert!(merge.turn_open());
        merge.take();
        merge.end_lost_turn(3, None);
        assert!(!merge.turn_open());
        let pieces = merge.take().unwrap().pieces;
        assert_eq!(kinds(&pieces), ["text:one", "ended:Interrupted"], "{:?}", kinds(&pieces));
        let ends: Vec<_> = pieces
            .iter()
            .filter_map(|piece| match &piece.turn {
                Some(TurnMark::Ended { error, how, .. }) => Some((error.clone(), *how)),
                _ => None,
            })
            .collect();
        assert_eq!(ends, [(Some(LOST_TURN_WHY.to_owned()), Some(TurnEnd::Failed))]);
        // Said once: no turn is open any more.
        merge.end_lost_turn(4, None);
        assert!(merge.take().is_none());
    }

    #[test]
    fn a_lost_turn_the_engine_saw_complete_after_it_opened_ends_completed() {
        let ends = |pieces: &[EntryFrame]| -> Vec<(TurnOutcome, Option<String>, Option<TurnEnd>)> {
            pieces
                .iter()
                .filter_map(|piece| match &piece.turn {
                    Some(TurnMark::Ended { outcome, error, how, .. }) => Some((*outcome, error.clone(), *how)),
                    _ => None,
                })
                .collect()
        };
        // Completed after the turn opened (at 2): this turn's end.
        let (mut merge, who, _) = setup();
        merge.transcript(&user("m1", "hello", None), 1, &who);
        merge.journal(1, &json!({ "type": "textDelta", "text": "one" }), 2, &who);
        merge.take();
        merge.end_lost_turn(70, Some(60));
        assert_eq!(ends(&merge.take().unwrap().pieces), [(TurnOutcome::Completed, None, Some(TurnEnd::Done))]);

        // Completed before it opened: an earlier turn's. Interrupted, never
        // failed, never cut.
        let (mut merge, who, _) = setup();
        merge.transcript(&user("m1", "hello", None), 1, &who);
        merge.journal(1, &json!({ "type": "textDelta", "text": "one" }), 50, &who);
        merge.take();
        merge.end_lost_turn(70, Some(40));
        assert_eq!(ends(&merge.take().unwrap().pieces), [(TurnOutcome::Interrupted, Some(LOST_TURN_WHY.to_owned()), Some(TurnEnd::Failed))]);
    }

    #[test]
    fn a_turn_asked_again_for_an_answered_message_ends_completed_at_once() {
        let (mut merge, who, _) = setup();
        merge.transcript(&user("m1", "hello", None), 1, &who);
        merge.journal(1, &json!({ "type": "textDelta", "text": "one" }), 2, &who);
        // While a turn is open, its own end counts.
        assert!(!merge.answered_already("m1", 3, None));
        merge.journal(2, &json!({ "type": "done", "status": "completed" }), 4, &who);
        merge.take();
        assert!(merge.answered_already("m1", 5, None));
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["started", "ended:Completed"]);
    }

    #[test]
    fn a_run_the_engine_refused_is_ended_as_failed_with_the_engines_reason() {
        let (mut merge, who, _) = setup();
        merge.transcript(&user("m1", "hello", None), 1, &who);
        assert!(merge.never_began("m1", "the engine did not start the turn (rejected): devin does not exist", TurnEnd::Failed, 2, &who, None));
        let pieces = merge.take().unwrap().pieces;
        assert_eq!(kinds(&pieces), ["message:hello", "started", "ended:Failed"]);
        let ended: Vec<_> = pieces
            .iter()
            .filter_map(|piece| match &piece.turn {
                Some(TurnMark::Ended { error, how, .. }) => Some((error.clone(), *how)),
                _ => None,
            })
            .collect();
        assert_eq!(ended, [(Some("the engine did not start the turn (rejected): devin does not exist".to_owned()), Some(TurnEnd::Failed))]);
        // The message asked for again and refused again: that ask's turn
        // ends too, though the message is in the list once.
        assert!(merge.never_began("m1", "refused again", TurnEnd::Failed, 3, &who, None));
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["started", "ended:Failed"]);
        // A cut is said only while the message waits.
        assert!(!merge.never_began("m1", "the node stopped first", TurnEnd::Cut, 4, &who, None));
        // While a turn is open, its own end is the one that counts.
        merge.journal(1, &json!({ "type": "textDelta", "text": "one" }), 5, &who);
        assert!(!merge.never_began("m1", "refused", TurnEnd::Failed, 6, &who, None));
    }

    /// The harness and model each turn's start says.
    fn starts(pieces: &[EntryFrame]) -> Vec<(Option<&str>, Option<&str>)> {
        pieces
            .iter()
            .filter_map(|piece| match &piece.turn {
                Some(TurnMark::Started { harness, model, .. }) => Some((harness.as_deref(), model.as_deref())),
                _ => None,
            })
            .collect()
    }

    /// A thread whose Pi turn is over, moved to Antigravity by the node's
    /// row, its next message (`m2`, or the steer `s2`) known.
    fn moved_off_pi() -> (Merge, Who) {
        let (mut merge, mut who, _) = setup();
        who.hub = vec![("m1".into(), "first".into()), ("m2".into(), "second".into()), ("s2".into(), "steered".into())];
        merge.transcript(&user("m1", "first", None), 1, &who);
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "pi", "model": "gpt-6-sol" }), 2, &who);
        merge.journal(2, &json!({ "type": "textDelta", "text": "hi" }), 3, &who);
        merge.journal(3, &json!({ "type": "done", "status": "completed" }), 4, &who);
        merge.take();
        *who.runs_on.lock().unwrap() = Some(RunsOn { harness: "antigravity".into(), model: Some("gemini-4-neon-high".into()) });
        (merge, who)
    }

    const ON_ANTIGRAVITY: (Option<&str>, Option<&str>) = (Some("antigravity"), Some("gemini-4-neon-high"));

    /// Moved from Pi to Antigravity, a turn that fails, is refused or is cut
    /// before any session says it started is Antigravity's, never the last
    /// session's Pi.
    #[test]
    fn a_turn_that_fails_to_start_in_another_harness_is_that_harnesss() {
        // The engine wrote its end with no session begun.
        let (mut merge, who) = moved_off_pi();
        merge.transcript(&user("m2", "second", Some("m1")), 5, &who);
        merge.journal(4, &json!({ "type": "done", "status": "failed", "error": "sign in again" }), 6, &who);
        assert_eq!(starts(&merge.take().unwrap().pieces), [ON_ANTIGRAVITY]);
        // No session began there: the next one's start is what moves on.
        assert_eq!(merge.state().harness.as_deref(), Some("pi"));
        merge.journal(5, &json!({ "type": "sessionStarted", "harness": "antigravity", "model": "gemini-4-neon-high" }), 7, &who);
        assert_eq!(starts(&merge.take().unwrap().pieces), [ON_ANTIGRAVITY]);
        assert_eq!(merge.state().harness.as_deref(), Some("antigravity"));

        // Refused by the engine, or cut by the node stopping first.
        for how in [TurnEnd::Failed, TurnEnd::Cut] {
            let (mut merge, who) = moved_off_pi();
            assert!(merge.never_began("m2", "it did not start", how, 5, &who, None));
            assert_eq!(starts(&merge.take().unwrap().pieces), [ON_ANTIGRAVITY], "{how:?}");
        }
    }

    /// In the harness the last session ran in (however it is written), a turn
    /// with no start of its own is that session's, its model not said again.
    #[test]
    fn a_turn_in_the_same_harness_says_the_sessions_and_no_model() {
        let (mut merge, who) = moved_off_pi();
        *who.runs_on.lock().unwrap() = Some(RunsOn { harness: "Pi".into(), model: Some("gpt-6-sol".into()) });
        assert!(merge.never_began("m2", "it did not start", TurnEnd::Failed, 5, &who, None));
        assert_eq!(starts(&merge.take().unwrap().pieces), [(Some("pi"), None)]);
        // An answered message asked for again ran where it was answered.
        let (mut merge, _who) = moved_off_pi();
        assert!(merge.answered_already("m1", 5, None));
        assert_eq!(starts(&merge.take().unwrap().pieces), [(Some("pi"), None)]);
    }

    /// Whatever a harness does first with no start of its own said (its
    /// words, its thinking, a call, an ask), the turn it opens is that of the
    /// harness the thread runs on; in the same one, the session's.
    #[test]
    fn a_turn_opened_by_what_its_harness_does_says_what_it_runs_on() {
        let firsts = [
            json!({ "type": "textDelta", "text": "hello" }),
            json!({ "type": "reasoningDelta", "text": "hm" }),
            json!({ "type": "toolCall", "id": "t1", "call": { "kind": "commandExecution", "command": "ls" } }),
            json!({ "type": "inputRequested", "requestId": "r1", "questions": [{ "id": "q1", "header": "h", "question": "Which?", "options": [{ "label": "a", "description": "" }] }] }),
        ];
        for first in firsts {
            let (mut merge, who) = moved_off_pi();
            merge.journal(4, &first, 5, &who);
            merge.flush_text();
            assert_eq!(starts(&merge.take().unwrap().pieces), [ON_ANTIGRAVITY], "{first}");
            assert_eq!(merge.state().harness.as_deref(), Some("antigravity"), "its session is the one that runs");

            let (mut merge, who) = moved_off_pi();
            *who.runs_on.lock().unwrap() = Some(RunsOn { harness: "pi".into(), model: Some("gpt-6-sol".into()) });
            merge.journal(4, &first, 5, &who);
            merge.flush_text();
            assert_eq!(starts(&merge.take().unwrap().pieces), [(Some("pi"), None)], "{first}");
        }
    }

    /// A steer that begins a turn in a live session of another harness says
    /// what it was given to run on, else what the row runs on.
    #[test]
    fn a_live_turn_in_another_harness_says_what_it_was_given_to_run_on() {
        for given_on in [true, false] {
            let (mut merge, who) = moved_off_pi();
            if given_on {
                // The row has moved on since: the turn is the one given.
                *who.runs_on.lock().unwrap() = Some(RunsOn { harness: "codex".into(), model: None });
            }
            merge.transcript(&user("s2", "steered", Some("m1")), 5, &who);
            merge.take();
            let turn = crate::threads::TurnGiven::new("chat", "s2", "c1".into(), 3);
            let mut given = vec![if given_on { turn.on("antigravity", Some("gemini-4-neon-high")) } else { turn }];
            assert!(crate::threads::begin_given(&mut given, &mut merge, 6, &who, |_| Ok(Some(true)), || true, unprompted));
            assert_eq!(starts(&merge.take().unwrap().pieces), [ON_ANTIGRAVITY], "{given_on}");
            assert_eq!(merge.state().harness.as_deref(), Some("antigravity"), "its session is the one that runs");
        }
    }

    #[test]
    fn a_turn_that_never_began_is_ended_as_cut_with_its_message_in_the_list() {
        let ends = |pieces: &[EntryFrame]| -> Vec<Option<String>> {
            pieces
                .iter()
                .filter_map(|piece| match &piece.turn {
                    Some(TurnMark::Ended { outcome: TurnOutcome::Interrupted, error, .. }) => Some(error.clone()),
                    _ => None,
                })
                .collect()
        };
        // The engine never showed the message: it is put in the list, then
        // its turn is opened and ended in one go.
        let (mut merge, who, _) = setup();
        assert!(merge.never_began("m1", "the node stopped first", TurnEnd::Cut, 1, &who, None));
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["message:hello", "started", "ended:Interrupted"]);
        assert_eq!(ends(&batch.pieces), [Some("the node stopped first".to_owned())]);
        assert_eq!((batch.seen, batch.answered), (vec!["m1".to_owned()], vec!["m1".to_owned()]));
        // Said once: its turn has ended.
        assert!(!merge.never_began("m1", "the node stopped first", TurnEnd::Cut, 2, &who, None));
        assert!(merge.take().is_none());
        // When the engine shows the message later, it is not a second one.
        merge.transcript(&user("m1", "hello", None), 3, &who);
        assert!(merge.take().is_none());

        // The engine had shown the message and no turn followed.
        let (mut merge, who, _) = setup();
        merge.transcript(&user("m1", "hello", None), 1, &who);
        assert!(merge.never_began("m1", "the node stopped first", TurnEnd::Cut, 2, &who, None));
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["message:hello", "started", "ended:Interrupted"]);

        // A turn is open: its own end is the one that counts.
        let (mut merge, who, _) = setup();
        merge.transcript(&user("m1", "hello", None), 1, &who);
        merge.journal(1, &json!({ "type": "textDelta", "text": "one" }), 2, &who);
        assert!(!merge.never_began("m1", "the node stopped first", TurnEnd::Cut, 3, &who, None));
        merge.journal(2, &json!({ "type": "done", "status": "interrupted", "error": "cut by a restart" }), 4, &who);
        let pieces = merge.take().unwrap().pieces;
        assert_eq!(ends(&pieces), [Some("cut by a restart".to_owned())], "{:?}", kinds(&pieces));
    }

    #[test]
    fn a_call_for_a_thread_that_may_not_start_shows_what_it_was_told() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "c1", "call": { "kind": "mcp", "server": "s", "tool": "start" } }), 1, &who);
        merge.not_started("not started: no more today");
        // The engine says the call failed and nothing of what it returned.
        merge.journal(2, &json!({ "type": "toolResult", "id": "c1", "isError": true }), 2, &who);
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["started", "action:Starting another thread:Running", "action:Started another thread:Failed"]);
        assert_eq!(batch.pieces[2].detail.as_ref().unwrap().output.as_deref(), Some("not started: no more today"));
        assert!(!batch.pieces[2].detail.as_ref().unwrap().closed_by_node);
    }

    #[test]
    fn what_the_harness_asks_is_an_entry_that_stays_open_until_it_is_answered() {
        let (mut merge, who, _) = setup();
        let asked = |request: &str, header: &str| {
            json!({ "type": "inputRequested", "requestId": request, "questions": [
                { "id": "q1", "header": header, "question": "May it run the tests?", "options": ["Yes", "No"], "multiSelect": false, "multiline": false }
            ] })
        };
        merge.journal(1, &json!({ "type": "textDelta", "text": "first" }), 1, &who);
        merge.journal(2, &asked("r1", "leave"), 2, &who);
        assert!(merge.has_open_ask());
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["started", "text:first", "ask:Approve:Open+"]);
        let open = batch.pieces[2].clone();
        let Some(EntryBody::Ask { ask }) = &open.entry else { panic!("not an ask") };
        let detail = open.ask.as_ref().unwrap();
        assert_eq!(detail.questions[0].text, "May it run the tests?");
        assert_eq!(detail.questions[0].options, ["Yes", "No"]);
        // What is kept names the engine's request, so the answer finds it.
        let kept: MergeState = serde_json::from_str(&batch.state).unwrap();
        assert_eq!(Merge::request_of(&kept, ask).as_deref(), Some("r1"));

        merge.journal(3, &json!({ "type": "inputResolved", "requestId": "r1", "answers": [{ "questionId": "q1", "labels": ["Yes"] }] }), 3, &who);
        assert!(!merge.has_open_ask());
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["ask:Approve:Answered"]);
        assert_eq!(batch.pieces[0].block, open.block, "one entry, updated");
        assert_eq!(batch.pieces[0].ask.as_ref().unwrap().answers, [AskAnswer { question: "q1".into(), labels: vec!["Yes".into()] }]);

        // A question closed with no answer, and one the turn ended on.
        merge.journal(4, &asked("r2", "choice"), 4, &who);
        merge.journal(5, &json!({ "type": "inputResolved", "requestId": "r2", "answers": [] }), 5, &who);
        merge.journal(6, &asked("r3", "choice"), 6, &who);
        merge.journal(7, &json!({ "type": "done", "status": "interrupted" }), 7, &who);
        let batch = merge.take().unwrap();
        assert_eq!(
            kinds(&batch.pieces),
            ["ask:Input:Open+", "ask:Input:Withdrawn", "ask:Input:Open+", "ask:Input:Withdrawn", "ended:Interrupted"]
        );
        assert!(merge.state().asks.is_empty());
    }

    #[test]
    fn what_is_not_a_persons_to_answer_is_answered_by_the_node_and_is_no_entry() {
        let (mut merge, who, _) = setup();
        let asked = json!({ "type": "inputRequested", "requestId": "r1", "questions": [
            { "id": "q1", "header": "own tool", "question": "May it call the tool?", "options": ["Accept", "Decline"], "multiSelect": false, "multiline": false }
        ] });
        merge.journal(1, &json!({ "type": "textDelta", "text": "first" }), 1, &who);
        merge.journal(2, &asked, 2, &who);
        // Nothing is asked: no entry, and the turn does not wait on a person.
        assert!(!merge.has_open_ask());
        assert_eq!(merge.take_own_answers(), [("r1".to_owned(), vec![AskAnswer { question: "q1".into(), labels: vec!["Accept".into()] }])]);
        assert!(merge.take_own_answers().is_empty(), "given once");
        // The engine's word that the request is closed changes nothing.
        merge.journal(3, &json!({ "type": "inputResolved", "requestId": "r1", "answers": [{ "questionId": "q1", "labels": ["Accept"] }] }), 3, &who);
        merge.journal(4, &json!({ "type": "done", "status": "completed" }), 4, &who);
        let words = kinds(&merge.take().unwrap().pieces);
        assert!(!words.iter().any(|word| word.starts_with("ask:")), "{words:?}");
        assert_eq!(words.last().map(String::as_str), Some("ended:Completed"), "{words:?}");
    }

    #[test]
    fn context_in_use_is_handed_on_as_it_changes_and_a_sharp_fall_is_a_compaction() {
        let (mut merge, who, _) = setup();
        merge.transcript(&json!({ "reset": [], "contextUsage": { "tokens": 150_000, "window": 200_000 } }), 1, &who);
        let batch = merge.take().unwrap();
        assert!(batch.pieces.is_empty());
        assert_eq!(batch.context, Some((Some(150_000), Some(200_000))));
        // The same again says nothing; a limit alone keeps what was used.
        merge.transcript(&json!({ "upsert": [], "contextUsage": { "tokens": 150_000, "window": 200_000 } }), 2, &who);
        assert!(merge.take().is_none());
        merge.transcript(&json!({ "contextUsage": { "tokens": null, "window": 1_000_000 } }), 3, &who);
        assert_eq!(merge.take().unwrap().context, Some((Some(150_000), Some(1_000_000))));
        // A small dip from one request to the next is not a compaction.
        merge.transcript(&json!({ "contextUsage": { "tokens": 148_000 } }), 4, &who);
        assert!(merge.take().unwrap().pieces.is_empty());
        // A fall to a small share of what it was is one.
        merge.journal(1, &json!({ "type": "textDelta", "text": "before it" }), 5, &who);
        merge.transcript(&json!({ "contextUsage": { "tokens": 9_000 } }), 6, &who);
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["started", "text:before it", "compaction:148000>9000"]);
        assert_eq!(batch.context, Some((Some(9_000), Some(1_000_000))));
        let kept: MergeState = serde_json::from_str(&batch.state).unwrap();
        assert_eq!((kept.context_used, kept.context_limit), (Some(9_000), Some(1_000_000)));
        assert_eq!(kept.compactions, 1, "counted, and kept across a restart of the node");
    }

    /// A compaction the harness says (Claude Code's, with its figures) is
    /// marked where it happened even when the context fell by far less than
    /// the guess needs, the figure it reports beside it draws no second
    /// mark, and from then on that harness's falls are never guessed at.
    #[test]
    fn a_compaction_the_harness_says_is_marked_once_however_little_the_context_fell() {
        let (mut merge, who, _) = setup();
        merge.transcript(&json!({ "reset": [], "contextUsage": { "tokens": 120_000, "window": 200_000 } }), 1, &who);
        merge.take();
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "claude-code", "model": "m" }), 2, &who);
        merge.journal(2, &json!({ "type": "textDelta", "text": "before it" }), 3, &who);
        merge.journal(3, &json!({ "type": "compacted", "beforeTokens": 120_000, "afterTokens": 100_000, "trigger": "auto" }), 4, &who);
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["started", "text:before it", "compaction:120000>100000"]);
        assert_eq!(batch.context, Some((Some(100_000), Some(200_000))), "the figure it left, at once");
        // The same figure reported beside it changes nothing.
        merge.transcript(&json!({ "contextUsage": { "tokens": 100_000 } }), 5, &who);
        assert!(merge.take().is_none());
        // A sharp fall of a harness that says its own is not guessed at.
        merge.transcript(&json!({ "contextUsage": { "tokens": 9_000 } }), 6, &who);
        let batch = merge.take().unwrap();
        assert!(batch.pieces.is_empty(), "{:?}", kinds(&batch.pieces));
        assert_eq!(batch.context, Some((Some(9_000), Some(200_000))));
        // Kept across a restart of the node.
        let kept: MergeState = serde_json::from_str(&batch.state).unwrap();
        assert_eq!(kept.compactions_said_by.as_deref(), Some("claude-code"));
        assert_eq!(kept.compactions, 1, "the one said, and no fall after it");
    }

    /// What set a compaction off, as the harness said it, rides on its
    /// entry; one only guessed from a fall in the context used says none.
    #[test]
    fn a_compaction_keeps_the_trigger_the_harness_said_and_a_guessed_one_none() {
        let compactions = |batch: &Batch| -> Vec<Option<String>> {
            batch.pieces.iter().filter_map(|piece| match &piece.entry {
                Some(EntryBody::Compaction { trigger, .. }) => Some(trigger.clone()),
                _ => None,
            }).collect()
        };
        let (mut merge, who, _) = setup();
        merge.transcript(&json!({ "reset": [], "contextUsage": { "tokens": 120_000, "window": 200_000 } }), 1, &who);
        merge.take();
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "claude-code", "model": "m" }), 2, &who);
        merge.journal(2, &json!({ "type": "compacted", "beforeTokens": 120_000, "afterTokens": 20_000, "trigger": "auto" }), 3, &who);
        assert_eq!(compactions(&merge.take().unwrap()), vec![Some("auto".to_owned())]);
        // Said with no trigger: none.
        merge.journal(3, &json!({ "type": "compacted", "beforeTokens": 90_000, "afterTokens": 10_000 }), 4 + COMPACTION_ECHO_MS, &who);
        assert_eq!(compactions(&merge.take().unwrap()), vec![None]);
        // A harness that never says its own: the fall is the fallback, with no trigger.
        let (mut merge, who, _) = setup();
        merge.transcript(&json!({ "reset": [], "contextUsage": { "tokens": 150_000, "window": 272_000 } }), 1, &who);
        merge.take();
        merge.transcript(&json!({ "contextUsage": { "tokens": 9_000 } }), 2, &who);
        let batch = merge.take().unwrap();
        assert_eq!(compactions(&batch), vec![None]);
        let wire = serde_json::to_string(&batch.pieces).unwrap();
        assert!(!wire.contains("trigger"), "left off the wire where none was said: {wire}");
    }

    /// A hub-initiated compaction's `/compact` (a silent message) is seen,
    /// arrived and answered as any message, but never shown: no bubble.
    #[test]
    fn a_silent_message_is_seen_and_answered_but_never_shown() {
        let (mut merge, mut who, _) = setup();
        who.hub = vec![("hush1".into(), "/compact".into())];
        merge.transcript(&user("hush1", "/compact", None), 1, &who);
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "claude-code", "model": "m" }), 2, &who);
        merge.journal(2, &json!({ "type": "compacted", "beforeTokens": 150_000, "afterTokens": 20_000, "trigger": "manual" }), 3, &who);
        merge.journal(3, &json!({ "type": "done", "status": "completed" }), 4, &who);
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["started", "compaction:150000>20000", "ended:Completed"], "no message piece");
        assert_eq!(batch.seen, ["hush1"]);
        assert_eq!(batch.arrived, ["hush1"]);
        assert_eq!(batch.answered, ["hush1"], "the turn answers it");
        // Seen once: the transcript showing it again adds nothing.
        merge.transcript(&user("hush1", "/compact", None), 5, &who);
        assert!(merge.take().is_none_or(|batch| batch.pieces.is_empty() && batch.seen.is_empty()));
    }

    /// A member's message its transcript shows already, run again after its
    /// turn failed (`TurnMessage::silent`), and refused by the node before
    /// the turn began: seen, arrived and answered, its turn ended failed by
    /// its name, and no second copy of it written.
    #[test]
    fn a_silent_message_refused_before_its_turn_began_is_ended_but_never_shown() {
        let [first, _, _] = record_turns();
        for silent in [true, false] {
            let id = if silent { "hush1" } else { "m1" };
            let (mut merge, mut who, _) = setup();
            who.hub = vec![(id.into(), "Ship it".into())];
            who.turns.lock().unwrap().insert(id.into(), first.clone());
            assert!(merge.never_began(id, "refused", TurnEnd::Failed, 1, &who, Some(first.clone())));
            let batch = merge.take().unwrap();
            let said = kinds(&batch.pieces);
            assert_eq!(said.iter().filter(|kind| kind.starts_with("message")).count(), usize::from(!silent), "{said:?}");
            assert!(said.ends_with(&["started".to_owned(), "ended:Failed".to_owned()]), "{said:?}");
            assert_eq!((batch.seen.as_slice(), batch.arrived.as_slice(), batch.answered.as_slice()), ([id.to_owned()].as_slice(), [id.to_owned()].as_slice(), [id.to_owned()].as_slice()));
            assert_eq!(marks_turn(Some(batch)), [("started", Some(first.clone())), ("ended", Some(first.clone()))]);
        }
    }

    /// A compaction said with no figures (Codex's) is marked from the
    /// context last reported, and the fall reported after it is that one.
    #[test]
    fn a_compaction_said_without_figures_takes_the_next_fall_as_its_own() {
        let (mut merge, who, thread) = setup();
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "codex", "model": "m" }), 1, &who);
        merge.transcript(&json!({ "reset": [], "contextUsage": { "tokens": 150_000, "window": 272_000 } }), 2, &who);
        merge.take();
        merge.journal(2, &json!({ "type": "compacted", "trigger": "auto" }), 3, &who);
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["compaction:150000>0"]);
        let block = batch.pieces[0].block;
        // Kept across a restart of the node: the block it waits to fill in.
        let kept: MergeState = serde_json::from_str(&batch.state).unwrap();
        assert!(kept.compaction_unreported, "pending its fall");
        assert_eq!(kept.compaction_pending, Some(PendingCompaction { block, before: 150_000, trigger: Some("auto".into()) }));
        let mut merge = Merge::new(thread, None, kept, HashSet::new());
        merge.transcript(&json!({ "contextUsage": { "tokens": 20_000 } }), 4, &who);
        let batch = merge.take().unwrap();
        // The fall it made fills in its after, on the same block: no
        // compaction of its own.
        assert_eq!(kinds(&batch.pieces), ["compaction:150000>20000"], "the fall it made");
        assert_eq!(batch.pieces[0].block, block, "the same compaction, filled in");
        assert!(matches!(&batch.pieces[0].entry, Some(EntryBody::Compaction { trigger: Some(t), .. }) if t == "auto"));
        assert_eq!(batch.context, Some((Some(20_000), Some(272_000))));
        let kept: MergeState = serde_json::from_str(&batch.state).unwrap();
        assert!(!kept.compaction_unreported, "taken");
        assert_eq!(kept.compaction_pending, None, "taken");
        assert_eq!(kept.compactions, 1, "counted once");
        assert!(!batch.state.contains("compaction_pending"), "left off disk when none waits: {}", batch.state);

        // Said between turns with no fall reported before the next turn
        // opens: carried into that turn, and let go as the one after opens.
        merge.journal(3, &json!({ "type": "done", "status": "completed" }), 5, &who);
        merge.journal(4, &json!({ "type": "compacted" }), 6, &who);
        let pending = merge.state().compaction_pending.clone();
        assert!(merge.state().compaction_unreported && pending.is_some(), "pending its fall");
        merge.journal(5, &json!({ "type": "textDelta", "text": "next turn" }), 7, &who);
        assert!(merge.state().compaction_unreported && merge.state().compaction_carried, "carried into the next turn");
        assert_eq!(merge.state().compaction_pending, pending, "carried into the next turn");

        // Said, then a fresh session: let go with it.
        merge.journal(6, &json!({ "type": "compacted" }), 9, &who);
        assert!(merge.state().compaction_pending.is_some(), "pending its fall");
        assert!(!merge.state().compaction_carried, "a new one is carried into no turn yet");
        merge.transcript(&json!({ "contextUsage": null }), 10, &who);
        assert!(!merge.state().compaction_unreported, "let go with the session");
        assert_eq!(merge.state().compaction_pending, None, "let go with the session");

        // Said with its after: nothing waits.
        merge.journal(7, &json!({ "type": "compacted", "afterTokens": 5_000 }), 11 + COMPACTION_ECHO_MS, &who);
        assert_eq!(merge.state().compaction_pending, None, "nothing to fill in");
    }

    /// The compaction pieces of a batch: block, before, after, trigger.
    fn compaction_pieces(batch: &Batch) -> Vec<(u64, u64, u64, Option<String>)> {
        batch
            .pieces
            .iter()
            .filter_map(|piece| match &piece.entry {
                Some(EntryBody::Compaction { before, after, trigger, .. }) => Some((piece.block, *before, *after, trigger.clone())),
                _ => None,
            })
            .collect()
    }

    /// A thread at 263,000 tokens whose first turn is open and has said a word.
    fn at_263k() -> (Merge, Who, ThreadId) {
        let (mut merge, who, thread) = setup();
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "antigravity", "model": "m" }), 1, &who);
        merge.transcript(&json!({ "reset": [], "contextUsage": { "tokens": 263_000, "window": 1_000_000 } }), 2, &who);
        merge.journal(2, &json!({ "type": "textDelta", "text": "first" }), 3, &who);
        merge.take();
        (merge, who, thread)
    }

    /// Nothing of a compaction waits on its fall any more.
    fn none_waits(merge: &Merge) -> bool {
        let st = merge.state();
        !st.compaction_unreported && st.compaction_pending.is_none() && !st.compaction_carried
    }

    /// Said as a turn ends (Antigravity's checkpoint), its fall reported by
    /// the next turn's first request: filled in on the block it was marked
    /// in, counted once.
    #[test]
    fn a_compaction_said_as_a_turn_ends_is_filled_in_by_the_next_turns_first_fall() {
        let (mut merge, who, _) = at_263k();
        merge.journal(3, &json!({ "type": "compacted", "trigger": "auto" }), 4, &who);
        merge.journal(4, &json!({ "type": "done", "status": "completed" }), 5, &who);
        let said = compaction_pieces(&merge.take().unwrap());
        assert_eq!(said.len(), 1);
        let block = said[0].0;
        assert_eq!(said[0], (block, 263_000, 0, Some("auto".into())));
        merge.journal(5, &json!({ "type": "textDelta", "text": "second" }), 6, &who);
        assert!(merge.state().compaction_carried, "carried into the next turn");
        merge.take();
        merge.transcript(&json!({ "contextUsage": { "tokens": 24_000 } }), 7, &who);
        let batch = merge.take().unwrap();
        assert_eq!(compaction_pieces(&batch), [(block, 263_000, 24_000, Some("auto".into()))]);
        assert_eq!(batch.context, Some((Some(24_000), Some(1_000_000))));
        assert!(none_waits(&merge), "taken");
        assert_eq!(merge.state().compactions, 1, "counted once");
    }

    /// Said between turns (Codex's `thread/compacted`): the same.
    #[test]
    fn a_compaction_said_between_turns_is_filled_in_by_the_next_turns_first_fall() {
        let (mut merge, who, _) = at_263k();
        merge.journal(3, &json!({ "type": "done", "status": "completed" }), 4, &who);
        merge.take();
        merge.journal(4, &json!({ "type": "compacted" }), 5, &who);
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["compaction:263000>0"], "it opens no turn");
        let block = batch.pieces[0].block;
        merge.journal(5, &json!({ "type": "textDelta", "text": "second" }), 6, &who);
        merge.take();
        merge.transcript(&json!({ "contextUsage": { "tokens": 24_000 } }), 7, &who);
        assert_eq!(compaction_pieces(&merge.take().unwrap()), [(block, 263_000, 24_000, None)]);
        assert!(none_waits(&merge), "taken");
        assert_eq!(merge.state().compactions, 1, "counted once");
    }

    /// Carried through one whole turn with no fall, it is let go as the
    /// turn after opens: a fall then is not its after.
    #[test]
    fn a_compaction_whose_fall_never_comes_is_let_go_after_one_whole_turn() {
        let (mut merge, who, _) = at_263k();
        merge.journal(3, &json!({ "type": "compacted" }), 4, &who);
        merge.journal(4, &json!({ "type": "done", "status": "completed" }), 5, &who);
        merge.journal(5, &json!({ "type": "textDelta", "text": "second" }), 6, &who);
        merge.transcript(&json!({ "contextUsage": { "tokens": 264_000 } }), 7, &who);
        merge.journal(6, &json!({ "type": "done", "status": "completed" }), 8, &who);
        assert!(merge.state().compaction_pending.is_some(), "still waiting until another turn opens");
        merge.journal(7, &json!({ "type": "textDelta", "text": "third" }), 9, &who);
        assert!(none_waits(&merge), "let go as the second turn after it opens");
        merge.take();
        merge.transcript(&json!({ "contextUsage": { "tokens": 24_000 } }), 10, &who);
        assert!(compaction_pieces(&merge.take().unwrap()).is_empty(), "not the old one's after");
        assert_eq!(merge.state().compactions, 1);
    }

    /// Figures from before the compaction that reach the node after it, up
    /// and down again but no lower than its before, are not its after.
    #[test]
    fn a_late_wobble_from_before_a_compaction_is_not_its_after() {
        let (mut merge, who, _) = at_263k();
        merge.journal(3, &json!({ "type": "compacted" }), 4, &who);
        let block = compaction_pieces(&merge.take().unwrap())[0].0;
        for (at, tokens) in [(5, 264_000), (6, 263_500), (7, 263_000)] {
            merge.transcript(&json!({ "contextUsage": { "tokens": tokens } }), at, &who);
            assert!(compaction_pieces(&merge.take().unwrap()).is_empty(), "{tokens} is no lower than its before");
            assert!(merge.state().compaction_unreported && merge.state().compaction_pending.is_some(), "still pending its fall");
        }
        merge.transcript(&json!({ "contextUsage": { "tokens": 24_000 } }), 8, &who);
        assert_eq!(compaction_pieces(&merge.take().unwrap()), [(block, 263_000, 24_000, None)]);
        assert!(none_waits(&merge), "taken");
        assert_eq!(merge.state().compactions, 1, "counted once");
    }

    /// Carried across a restart of the node, and left off disk when not.
    #[test]
    fn a_carried_compaction_is_kept_across_a_restart_and_left_off_disk_otherwise() {
        let (mut merge, who, thread) = at_263k();
        merge.journal(3, &json!({ "type": "compacted" }), 4, &who);
        let batch = merge.take().unwrap();
        let block = compaction_pieces(&batch)[0].0;
        assert!(!batch.state.contains("compaction_carried"), "left off disk while false: {}", batch.state);
        merge.journal(4, &json!({ "type": "done", "status": "completed" }), 5, &who);
        merge.journal(5, &json!({ "type": "textDelta", "text": "second" }), 6, &who);
        let batch = merge.take().unwrap();
        assert!(batch.state.contains("\"compaction_carried\":true"), "{}", batch.state);
        let kept: MergeState = serde_json::from_str(&batch.state).unwrap();
        assert!(kept.compaction_carried);
        // The turn that was open across the restart still fills it in.
        let mut merge = Merge::new(thread, None, kept, HashSet::new());
        merge.transcript(&json!({ "contextUsage": { "tokens": 24_000 } }), 7, &who);
        let batch = merge.take().unwrap();
        assert_eq!(compaction_pieces(&batch), [(block, 263_000, 24_000, None)]);
        assert!(!batch.state.contains("compaction_carried"), "left off disk once taken: {}", batch.state);
    }

    /// A fresh session lets a carried compaction go at once.
    #[test]
    fn a_fresh_session_lets_a_carried_compaction_go() {
        let (mut merge, who, _) = at_263k();
        merge.journal(3, &json!({ "type": "compacted" }), 4, &who);
        merge.journal(4, &json!({ "type": "done", "status": "completed" }), 5, &who);
        merge.journal(5, &json!({ "type": "textDelta", "text": "second" }), 6, &who);
        assert!(merge.state().compaction_carried, "carried into the next turn");
        merge.transcript(&json!({ "contextUsage": null }), 7, &who);
        assert!(none_waits(&merge), "let go with the session");
        merge.take();
        merge.transcript(&json!({ "contextUsage": { "tokens": 24_000 } }), 8, &who);
        assert!(compaction_pieces(&merge.take().unwrap()).is_empty(), "the fresh session's figure is not its after");
    }

    /// A turn on another harness lets a waiting compaction go, with no
    /// `contextUsage: null` before it (a session resumed): that harness's
    /// lower figure is not its after, nor a compaction of its own. The same
    /// harness said again keeps it.
    #[test]
    fn a_turn_on_another_harness_lets_a_waiting_compaction_go() {
        for (next, kept) in [("claude-code", false), ("antigravity", true)] {
            let (mut merge, who, _) = at_263k();
            merge.journal(3, &json!({ "type": "compacted" }), 4, &who);
            merge.journal(4, &json!({ "type": "done", "status": "completed" }), 5, &who);
            let block = compaction_pieces(&merge.take().unwrap())[0].0;
            merge.journal(5, &json!({ "type": "sessionStarted", "harness": next, "model": "m" }), 6, &who);
            assert_eq!(none_waits(&merge), !kept, "{next}");
            // The engine repeats the figure it holds, here with a new limit,
            // until the harness reports its own.
            merge.transcript(&json!({ "contextUsage": { "tokens": 263_000, "window": 200_000 } }), 7, &who);
            assert_eq!(merge.state().context_prior_harness.as_deref(), (!kept).then_some("antigravity"), "{next}");
            merge.transcript(&json!({ "contextUsage": { "tokens": 24_000 } }), 8, &who);
            let want = if kept { vec![(block, 263_000, 24_000, None)] } else { Vec::new() };
            assert_eq!(compaction_pieces(&merge.take().unwrap()), want, "{next}");
            assert_eq!(merge.state().compactions, 1, "{next}");
            assert_eq!(merge.state().context_prior_harness, None, "{next}: the figure held is its own");
        }
    }

    /// A thread whose Codex session has said a compaction, then ran on Claude
    /// Code up to 600,000 tokens, and is back on Codex: the figure held is
    /// still Claude Code's, and the engine has just repeated it.
    fn back_on_codex_at_600k() -> (Merge, Who, ThreadId) {
        let (mut merge, who, thread) = setup();
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "codex", "model": "m" }), 1, &who);
        merge.transcript(&json!({ "reset": [], "contextUsage": { "tokens": 200_000, "window": 1_000_000 } }), 2, &who);
        merge.journal(2, &json!({ "type": "compacted", "afterTokens": 20_000 }), 3, &who);
        merge.journal(3, &json!({ "type": "done", "status": "completed" }), 4, &who);
        merge.journal(4, &json!({ "type": "sessionStarted", "harness": "claude-code", "model": "m" }), 5, &who);
        merge.transcript(&json!({ "contextUsage": { "tokens": 600_000 } }), 6, &who);
        merge.journal(5, &json!({ "type": "done", "status": "completed" }), 7, &who);
        merge.journal(6, &json!({ "type": "sessionStarted", "harness": "codex", "model": "m" }), 8, &who);
        merge.transcript(&json!({ "contextUsage": { "tokens": 600_000 } }), 9, &who);
        let batch = merge.take().unwrap();
        assert!(batch.state.contains("\"context_prior_harness\":\"claude-code\""), "kept across a restart: {}", batch.state);
        assert_eq!(merge.state().compactions, 1);
        (merge, who, thread)
    }

    /// The first figure of a harness switched back to is no fall from the
    /// other's last: the compaction it says next is measured from its own.
    #[test]
    fn a_compaction_after_a_switch_back_is_measured_from_its_own_harness() {
        let (mut merge, who, _) = back_on_codex_at_600k();
        merge.transcript(&json!({ "contextUsage": { "tokens": 250_000 } }), 10, &who);
        assert_eq!(merge.state().compaction_drop, None, "no fall across two harnesses");
        let batch = merge.take().unwrap();
        assert!(compaction_pieces(&batch).is_empty());
        assert!(!batch.state.contains("prior_harness"), "left off disk once let go: {}", batch.state);
        merge.journal(7, &json!({ "type": "compacted" }), 11, &who);
        merge.transcript(&json!({ "contextUsage": { "tokens": 20_000 } }), 12, &who);
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["compaction:250000>0", "compaction:250000>20000"]);
        assert!(none_waits(&merge), "taken");
        assert_eq!(merge.state().compactions, 2, "counted once");
    }

    /// Once the harness switched to has reported a figure of its own, a
    /// compaction said just after its fall still takes both from it.
    #[test]
    fn a_fall_read_first_after_a_switch_is_still_its_compactions() {
        let (mut merge, who, _) = back_on_codex_at_600k();
        merge.transcript(&json!({ "contextUsage": { "tokens": 250_000 } }), 10, &who);
        merge.transcript(&json!({ "contextUsage": { "tokens": 20_000 } }), 11, &who);
        merge.take();
        merge.journal(7, &json!({ "type": "compacted" }), 12, &who);
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["compaction:250000>20000"]);
        assert!(none_waits(&merge), "settled at once");
    }

    /// Said before the harness switched to has reported any figure: the
    /// other's is never its before. One it says itself still waits on its
    /// fall, one with an after settles, and one with neither says neither.
    #[test]
    fn a_compaction_said_before_the_first_figure_after_a_switch_never_takes_the_others() {
        for (event, want) in [
            (json!({ "type": "compacted" }), vec!["compaction:0>0"]),
            (json!({ "type": "compacted", "beforeTokens": 250_000 }), vec!["compaction:250000>0", "compaction:250000>20000"]),
            (json!({ "type": "compacted", "afterTokens": 20_000 }), vec!["compaction:0>20000"]),
        ] {
            let (mut merge, who, _) = back_on_codex_at_600k();
            merge.journal(7, &event, 10, &who);
            // The old figure again, with a new limit: still not its fall.
            if event.get("afterTokens").is_none() {
                merge.transcript(&json!({ "contextUsage": { "tokens": 600_000, "window": 272_000 } }), 11, &who);
                assert!(merge.state().context_prior_harness.is_some() && merge.state().compaction_unreported, "{event}");
            }
            merge.transcript(&json!({ "contextUsage": { "tokens": 20_000 } }), 12, &who);
            assert_eq!(kinds(&merge.take().unwrap().pieces), want, "{event}");
            assert_eq!(merge.state().context_prior_harness, None, "{event}");
            assert_eq!(merge.state().compactions, 2, "{event}");
        }
    }

    /// A fresh session holds no figure, so none of another harness's.
    #[test]
    fn a_fresh_session_after_a_switch_holds_no_other_harness_figure() {
        let (mut merge, who, _) = back_on_codex_at_600k();
        merge.transcript(&json!({ "contextUsage": null }), 10, &who);
        assert_eq!(merge.state().context_prior_harness, None);
    }

    /// Said with no figures before the harness switched to has reported any:
    /// its first figure is what that one left, so the next fall is the next
    /// compaction's, which takes both figures from it.
    #[test]
    fn the_first_own_figure_after_a_switch_settles_a_compaction_said_with_none() {
        let (mut merge, who, _) = back_on_codex_at_600k();
        merge.journal(7, &json!({ "type": "compacted" }), 10, &who);
        merge.transcript(&json!({ "contextUsage": { "tokens": 250_000 } }), 11, &who);
        assert!(none_waits(&merge), "let go with its first own figure");
        merge.transcript(&json!({ "contextUsage": { "tokens": 20_000 } }), 12, &who);
        merge.journal(8, &json!({ "type": "compacted" }), 13, &who);
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["compaction:0>0", "compaction:250000>20000"]);
        assert!(none_waits(&merge), "settled at once");
        assert_eq!(merge.state().compactions, 3);
    }

    /// The same with no figure held at all (a fresh session). One that says
    /// its own before is filled in by the first figure below it.
    #[test]
    fn the_first_figure_of_a_fresh_session_settles_a_compaction_said_before_it() {
        for (event, want) in [
            (json!({ "type": "compacted" }), vec!["compaction:0>0"]),
            (json!({ "type": "compacted", "beforeTokens": 250_000 }), vec!["compaction:250000>0", "compaction:250000>20000"]),
        ] {
            let (mut merge, who, _) = back_on_codex_at_600k();
            merge.transcript(&json!({ "contextUsage": null }), 10, &who);
            merge.journal(7, &event, 11, &who);
            merge.transcript(&json!({ "contextUsage": { "tokens": 20_000 } }), 12, &who);
            assert_eq!(kinds(&merge.take().unwrap().pieces), want, "{event}");
            assert!(none_waits(&merge), "{event}");
        }
    }

    /// Switched away and back, the harnesses between having reported no
    /// figure: the one held is its own again, for a compaction it says and
    /// for a fall it says nothing of. One that did report owns the figure.
    #[test]
    fn a_figure_is_its_harnesss_own_again_after_one_that_reported_none() {
        let session = |harness: &str| json!({ "type": "sessionStarted", "harness": harness, "model": "m" });
        let done = json!({ "type": "done", "status": "completed" });
        // Through `between` and back on Antigravity, at 263,000 tokens.
        let back = |between: &[&str]| {
            let (mut merge, who, thread) = at_263k();
            let mut seq = 2;
            for harness in between.iter().chain(&["antigravity"]) {
                merge.journal(seq + 1, &done, 4, &who);
                merge.journal(seq + 2, &session(harness), 5, &who);
                seq += 2;
                let foreign = (*harness != "antigravity").then_some("antigravity");
                assert_eq!(merge.state().context_prior_harness.as_deref(), foreign, "on {harness}");
                // The node restarts, and the engine repeats the figure.
                let kept: MergeState = serde_json::from_str(&merge.take().unwrap().state).unwrap();
                merge = Merge::new(thread.clone(), None, kept, HashSet::new());
                merge.transcript(&json!({ "contextUsage": { "tokens": 263_000, "window": 1_000_000 } }), 6, &who);
            }
            (merge, who, seq)
        };
        for between in [&["codex"][..], &["codex", "claude-code"]] {
            let (mut merge, who, seq) = back(between);
            merge.journal(seq + 1, &json!({ "type": "compacted" }), 7, &who);
            merge.transcript(&json!({ "contextUsage": { "tokens": 24_000 } }), 8, &who);
            assert_eq!(kinds(&merge.take().unwrap().pieces), ["compaction:263000>0", "compaction:263000>24000"], "{between:?}");
            let (mut merge, who, _) = back(between);
            merge.transcript(&json!({ "contextUsage": { "tokens": 24_000 } }), 7, &who);
            assert_eq!(kinds(&merge.take().unwrap().pieces), ["compaction:263000>24000"], "{between:?}");
        }

        let (mut merge, who, _) = at_263k();
        merge.journal(3, &done, 4, &who);
        merge.journal(4, &session("codex"), 5, &who);
        merge.transcript(&json!({ "contextUsage": { "tokens": 600_000 } }), 6, &who);
        merge.journal(5, &done, 7, &who);
        merge.journal(6, &session("antigravity"), 8, &who);
        assert_eq!(merge.state().context_prior_harness.as_deref(), Some("codex"));
        merge.take();
        merge.transcript(&json!({ "contextUsage": { "tokens": 24_000 } }), 9, &who);
        assert!(compaction_pieces(&merge.take().unwrap()).is_empty(), "codex's figure is no measure");
    }

    /// A list kept by a node from before says only that the figure held is
    /// another harness's: it is still no measure for the one running.
    #[test]
    fn a_prior_harness_figure_kept_by_an_older_node_is_still_no_measure() {
        let (mut merge, who, thread) = at_263k();
        merge.journal(3, &json!({ "type": "toolCall", "id": "t", "call": {} }), 4, &who);
        let mut kept: Value = serde_json::from_str(&merge.take().unwrap().state).unwrap();
        kept["context_from_prior_harness"] = json!(true);
        let mut merge = Merge::new(thread, None, serde_json::from_value(kept).unwrap(), HashSet::new());
        merge.transcript(&json!({ "contextUsage": { "tokens": 24_000 } }), 5, &who);
        let batch = merge.take().unwrap();
        assert!(compaction_pieces(&batch).is_empty());
        assert!(!batch.state.contains("prior_harness"), "{}", batch.state);
    }

    /// A follower started again over what its journal holds unread, the
    /// chat's transcript frame, saying `usage`, read first: as
    /// [`crate::threads`]'s `follow` does it, or (`wait` false) with nothing
    /// waiting for the journal. The compactions it marks.
    fn follow_unread(unread: &[Value], usage: Value, wait: bool) -> (Vec<String>, Merge) {
        let (mut merge, who, _) = at_263k();
        let mut last = merge.state().journal;
        let mut replay: VecDeque<(u64, Value)> = unread.iter().cloned().enumerate().map(|(at, event)| (last + 1 + at as u64, event)).collect();
        let mut frame = json!({ "reset": [], "contextUsage": usage });
        let mut unmerged = crate::threads::Unmerged::default();
        if wait {
            unmerged.frame(&mut frame, crate::engine::fresh_at(&replay, last));
        }
        merge.transcript(&frame, 10, &who);
        while let Some((seq, event)) = replay.pop_front() {
            last = seq;
            unmerged.event(&mut merge, seq, &event, 10 + seq as Millis, &who);
            unmerged.settle(&mut merge, crate::engine::caught_up(&replay, last), false, 10 + seq as Millis, &who);
        }
        unmerged.settle(&mut merge, crate::engine::caught_up(&replay, last), false, 30, &who);
        (compactions_marked(&mut merge), merge)
    }

    /// The compactions marked since the list was last taken.
    fn compactions_marked(merge: &mut Merge) -> Vec<String> {
        merge.take().map(|batch| kinds(&batch.pieces)).unwrap_or_default().into_iter().filter(|kind| kind.starts_with("compaction")).collect()
    }

    fn figure(tokens: u64) -> Value {
        json!({ "tokens": tokens, "window": 1_000_000 })
    }

    fn started(harness: &str) -> Value {
        json!({ "type": "sessionStarted", "harness": harness, "model": "m" })
    }

    /// A node restarted over a harness switch it has not read: the figure
    /// the transcript carries is the new harness's, never a fall of the old
    /// one's. A compaction left unread is still filled in by it.
    #[test]
    fn a_figure_read_at_a_restart_waits_for_the_harness_switch_unread_before_it() {
        let done = json!({ "type": "done", "status": "completed" });
        let switched = [done.clone(), started("codex")];
        assert_eq!(follow_unread(&switched, figure(24_000), false).0, ["compaction:263000>24000"], "the bug this guards");
        let (marked, merge) = follow_unread(&switched, figure(24_000), true);
        assert!(marked.is_empty(), "{marked:?}");
        assert_eq!(merge.state().context_used, Some(24_000));
        assert_eq!(merge.state().context_prior_harness, None, "the figure held is its own");
        assert_eq!(merge.state().compactions, 0);

        let compacted = [json!({ "type": "compacted" }), done];
        assert_eq!(follow_unread(&compacted, figure(24_000), true).0, ["compaction:263000>0", "compaction:263000>24000"]);
        // Nothing unread: a fall while the node was down is still seen.
        assert_eq!(follow_unread(&[], figure(24_000), true).0, ["compaction:263000>24000"]);
    }

    /// While a turn's first events wait for the message that started it,
    /// the figure waits behind them, though the journal is read to its end:
    /// the switch it has to follow is one of them.
    #[test]
    fn a_figure_waits_for_the_events_held_for_their_message() {
        let (mut merge, who, _) = at_263k();
        merge.journal(3, &json!({ "type": "done", "status": "completed" }), 4, &who);
        merge.take();
        let mut unmerged = crate::threads::Unmerged::default();
        unmerged.events.push_back((4, started("codex")));
        unmerged.frame(&mut json!({ "contextUsage": figure(24_000) }), None);
        assert!(!unmerged.settle(&mut merge, true, true, 5, &who), "held");
        assert!(merge.take().is_none() && merge.state().context_used == Some(263_000));
        // The hold is over, but the journal is not read as far as it goes.
        assert!(unmerged.settle(&mut merge, false, false, 6, &who), "the events held");
        assert_eq!((merge.state().harness.as_deref(), merge.state().context_used), (Some("codex"), Some(263_000)));
        assert!(unmerged.settle(&mut merge, true, false, 7, &who), "then the figure");
        assert_eq!(merge.state().context_used, Some(24_000));
        assert!(compactions_marked(&mut merge).is_empty(), "no fall across two harnesses");
        assert!(!unmerged.settle(&mut merge, true, false, 8, &who), "nothing waits");
    }

    /// A node restarted over a compaction it has not read, the chat on a
    /// fresh session of the same harness since: the transcript opens on
    /// `null`, and that session's first figure is not what the compaction
    /// left. So too with its `sessionStarted` not written yet.
    #[test]
    fn a_fresh_session_read_at_a_restart_lets_the_compaction_unread_before_it_go() {
        let done = json!({ "type": "done", "status": "completed" });
        let said = json!({ "type": "compacted", "beforeTokens": 261_000 });
        let fresh = [said.clone(), done.clone(), started("antigravity")];
        for (unread, wait, want) in [
            (&fresh[..], false, vec!["compaction:261000>24000"]),
            (&fresh[..], true, vec![]),
            (&fresh[..2], false, vec!["compaction:261000>24000"]),
            (&fresh[..2], true, vec![]),
        ] {
            let (marked, mut merge) = follow_unread(unread, Value::Null, wait);
            assert_eq!(marked, ["compaction:261000>0"]);
            let (_, who, _) = setup();
            if unread.len() == 2 {
                merge.journal(5, &started("antigravity"), 40, &who);
            }
            merge.context_usage(&figure(24_000), 41);
            assert_eq!(compactions_marked(&mut merge), want, "wait {wait}, {} unread", unread.len());
            assert_eq!((merge.state().compactions, merge.state().session_resets), (1, 1), "each counted once");
        }

        // One the fresh session said itself still waits on its own fall.
        let (marked, mut merge) = follow_unread(&[done.clone(), started("antigravity"), said], Value::Null, true);
        assert_eq!(marked, ["compaction:261000>0"]);
        merge.context_usage(&figure(24_000), 41);
        assert_eq!(compactions_marked(&mut merge), ["compaction:261000>24000"]);

        // One said with no before is measured from what its session held.
        assert_eq!(follow_unread(&[json!({ "type": "compacted" }), done, started("antigravity")], Value::Null, true).0, ["compaction:263000>0"]);
    }

    /// A fresh session's `null` goes with its frame when nothing is unread,
    /// waits for its place otherwise, and lets go of the figure that waited:
    /// that was the session's before it. One after it is its own.
    #[test]
    fn a_fresh_sessions_null_lets_go_of_the_figure_that_waited() {
        use crate::engine::FreshAt;
        let (mut merge, who, _) = at_263k();
        let mut unmerged = crate::threads::Unmerged::default();
        let mut frame = json!({ "upsert": [], "contextUsage": figure(1) });
        unmerged.frame(&mut frame, None);
        assert_eq!(frame, json!({ "upsert": [] }));
        let mut frame = json!({ "contextUsage": null });
        unmerged.frame(&mut frame, None);
        assert_eq!(frame, json!({ "contextUsage": null }));
        assert!(!unmerged.settle(&mut merge, true, false, 4, &who), "nothing waits");

        let mut frame = json!({ "contextUsage": null });
        unmerged.frame(&mut frame, Some(FreshAt::End));
        assert_eq!(frame, json!({}), "waits for its place");
        unmerged.frame(&mut json!({ "contextUsage": figure(24_000) }), Some(FreshAt::End));
        assert!(!unmerged.settle(&mut merge, false, false, 5, &who), "not before the journal is read");
        assert!(unmerged.settle(&mut merge, true, false, 6, &who));
        assert_eq!((merge.state().context_used, merge.state().session_resets), (Some(24_000), 1), "the null, then the figure");
        assert!(compactions_marked(&mut merge).is_empty(), "no fall across two sessions");
    }

    /// The frame that brings the message held events wait for says `null`
    /// again: it stays where the first was placed, after those events.
    #[test]
    fn a_null_said_again_while_events_are_held_keeps_its_place() {
        let (mut merge, who, _) = at_263k();
        merge.journal(3, &json!({ "type": "done", "status": "completed" }), 4, &who);
        merge.take();
        // A turn whose message the list has not seen, unread at a restart,
        // and a fresh session's start still to come.
        let mut replay = VecDeque::from([
            (4, json!({ "type": "textDelta", "text": "second" })),
            (5, json!({ "type": "compacted", "beforeTokens": 261_000 })),
            (6, json!({ "type": "done", "status": "completed" })),
        ]);
        let mut unmerged = crate::threads::Unmerged::default();
        unmerged.frame(&mut json!({ "contextUsage": null }), crate::engine::fresh_at(&replay, 3));
        unmerged.events.append(&mut replay);
        let mut frame = user("m2", "second message", None);
        frame["contextUsage"] = Value::Null;
        unmerged.frame(&mut frame, crate::engine::fresh_at(&replay, 6));
        merge.transcript(&frame, 5, &who);
        assert_eq!(merge.state().context_used, Some(263_000), "not dropped yet");
        assert!(unmerged.settle(&mut merge, true, false, 6, &who));
        assert_eq!(compactions_marked(&mut merge), ["compaction:261000>0"]);
        merge.journal(7, &started("antigravity"), 7, &who);
        merge.context_usage(&figure(24_000), 8);
        assert!(compactions_marked(&mut merge).is_empty(), "the fresh session's figure is not its after");
        assert_eq!(merge.state().session_resets, 1);
    }

    /// A fresh session's start held for its message, as at a restart with no
    /// turn open: the `null` lands just before it among the events held, so
    /// the compaction read before it is let go and the one the fresh session
    /// said after it still waits on its own fall.
    #[test]
    fn a_null_is_placed_before_the_fresh_start_held_for_its_message() {
        let (mut merge, who, _) = at_263k();
        let mut replay = VecDeque::from([
            (3, json!({ "type": "compacted", "beforeTokens": 261_000 })),
            (4, json!({ "type": "done", "status": "completed" })),
            (5, started("antigravity")),
            (6, json!({ "type": "compacted", "beforeTokens": 250_000 })),
        ]);
        let mut unmerged = crate::threads::Unmerged::default();
        let fresh = crate::engine::fresh_at(&replay, 2);
        assert_eq!(fresh, Some(crate::engine::FreshAt::Before(5)));
        unmerged.frame(&mut json!({ "contextUsage": null }), fresh);
        for (seq, event) in replay.drain(..2) {
            unmerged.event(&mut merge, seq, &event, 4, &who);
        }
        assert!(!merge.turn_open());
        assert_eq!((merge.state().context_used, merge.state().session_resets), (Some(263_000), 0), "not dropped yet");
        unmerged.events.append(&mut replay);
        assert!(!unmerged.settle(&mut merge, true, true, 5, &who), "held");
        assert!(unmerged.settle(&mut merge, true, false, 6, &who));
        assert_eq!((merge.state().context_used, merge.state().session_resets), (None, 1), "dropped once");
        assert_eq!(compactions_marked(&mut merge), ["compaction:261000>0", "compaction:250000>0"]);
        merge.context_usage(&figure(24_000), 7);
        assert_eq!(compactions_marked(&mut merge), ["compaction:250000>24000"], "the fresh session's own, not the one before it");
    }

    /// Switched away and back, both harnesses having said a compaction with
    /// no figure and the one between reporting none: the first's next figure
    /// is the fall it said, never a second one guessed at. A harness that
    /// has said none is still guessed for.
    #[test]
    fn a_harness_that_said_a_compaction_is_never_guessed_for_after_another_says_one() {
        let done = json!({ "type": "done", "status": "completed" });
        let compacted = json!({ "type": "compacted" });
        let (mut merge, who, thread) = at_263k();
        for (seq, event) in [compacted.clone(), done.clone(), started("codex"), compacted.clone(), done.clone(), started("antigravity")].iter().enumerate() {
            merge.journal(seq as u64 + 3, event, 4, &who);
        }
        let batch = merge.take().unwrap();
        assert_eq!(compaction_pieces(&batch).iter().map(|said| (said.1, said.2)).collect::<Vec<_>>(), [(263_000, 0), (0, 0)]);
        // Kept across a restart of the node, the last to say one as a node
        // from before reads it.
        let state: Value = serde_json::from_str(&batch.state).unwrap();
        assert_eq!((&state["compactions_said_by"], &state["compactions_said_before_by"]), (&json!("codex"), &json!(["antigravity"])));
        let mut merge = Merge::new(thread, None, serde_json::from_value(state).unwrap(), HashSet::new());
        merge.context_usage(&figure(24_000), 5);
        assert!(compactions_marked(&mut merge).is_empty(), "the one it said");
        assert_eq!(merge.state().compactions, 2, "one each");

        // It says one again: each harness is named once.
        merge.journal(9, &compacted, 6 + COMPACTION_ECHO_MS, &who);
        assert_eq!(merge.state().compactions_said_by.as_deref(), Some("antigravity"));
        assert_eq!(merge.state().compactions_said_before_by, BTreeSet::from(["codex".to_owned()]));

        // One that never said any.
        merge.journal(10, &done, 7 + COMPACTION_ECHO_MS, &who);
        merge.journal(11, &started("opencode"), 8 + COMPACTION_ECHO_MS, &who);
        merge.context_usage(&figure(200_000), 9 + COMPACTION_ECHO_MS);
        merge.take();
        merge.context_usage(&figure(30_000), 10 + COMPACTION_ECHO_MS);
        assert_eq!(compactions_marked(&mut merge), ["compaction:200000>30000"], "guessed");
    }

    /// A fall guessed at on one harness is not the compaction the next one
    /// says, however soon after.
    #[test]
    fn a_guess_on_one_harness_never_swallows_the_nexts_compaction() {
        let (mut merge, who, _) = at_263k();
        merge.transcript(&json!({ "contextUsage": { "tokens": 24_000 } }), 4, &who);
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["text:first", "compaction:263000>24000"]);
        merge.journal(3, &json!({ "type": "done", "status": "completed" }), 5, &who);
        merge.journal(4, &json!({ "type": "sessionStarted", "harness": "claude-code", "model": "m" }), 6, &who);
        merge.take();
        merge.journal(5, &json!({ "type": "compacted", "beforeTokens": 150_000, "afterTokens": 30_000 }), 7, &who);
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["compaction:150000>30000"]);
        assert_eq!(merge.state().compactions, 2);
    }

    /// A turn that only opens to end (a start the engine refused, a message
    /// answered already) made no request: the compaction waiting on its fall
    /// waits on, and the turn that then runs fills it in.
    #[test]
    fn a_turn_that_never_ran_does_not_use_up_a_compactions_carry() {
        let (mut merge, who, _) = at_263k();
        merge.journal(3, &json!({ "type": "compacted" }), 4, &who);
        merge.journal(4, &json!({ "type": "done", "status": "completed" }), 5, &who);
        let block = compaction_pieces(&merge.take().unwrap())[0].0;
        assert!(merge.never_began("m2", "refused", TurnEnd::Failed, 6, &who, None));
        assert!(merge.answered_already("m1", 7, None));
        assert!(!merge.state().turn_open && merge.state().compaction_pending.is_some(), "still waiting");
        assert!(!merge.state().compaction_carried, "carried into neither");
        merge.take();
        merge.journal(5, &json!({ "type": "textDelta", "text": "the retry" }), 8, &who);
        assert!(merge.state().compaction_carried, "carried into the turn that runs");
        merge.transcript(&json!({ "contextUsage": { "tokens": 24_000 } }), 9, &who);
        assert_eq!(compaction_pieces(&merge.take().unwrap()), [(block, 263_000, 24_000, None)]);
        assert!(none_waits(&merge), "taken");
        assert_eq!(merge.state().compactions, 1, "counted once");
    }

    /// One carried through a turn that ran is still let go by the next that
    /// runs, though a turn that never ran came between.
    #[test]
    fn a_turn_that_never_ran_does_not_carry_a_compaction_further() {
        let (mut merge, who, _) = at_263k();
        merge.journal(3, &json!({ "type": "compacted" }), 4, &who);
        merge.journal(4, &json!({ "type": "done", "status": "completed" }), 5, &who);
        merge.journal(5, &json!({ "type": "textDelta", "text": "second" }), 6, &who);
        merge.journal(6, &json!({ "type": "done", "status": "completed" }), 7, &who);
        assert!(merge.never_began("m2", "refused", TurnEnd::Failed, 8, &who, None));
        assert!(merge.state().compaction_carried, "carried through the turn that ran");
        merge.journal(7, &json!({ "type": "textDelta", "text": "third" }), 9, &who);
        assert!(none_waits(&merge), "let go as the second turn that runs opens");
        merge.take();
        merge.transcript(&json!({ "contextUsage": { "tokens": 24_000 } }), 10, &who);
        assert!(compaction_pieces(&merge.take().unwrap()).is_empty(), "not the old one's after");
    }

    /// A thread whose harness has said a compaction before, now at 263,000
    /// tokens with nothing waiting.
    fn says_its_own_at_263k() -> (Merge, Who, ThreadId) {
        let (mut merge, who, thread) = at_263k();
        merge.journal(3, &json!({ "type": "compacted", "afterTokens": 20_000 }), 4, &who);
        merge.transcript(&json!({ "contextUsage": { "tokens": 263_000 } }), 5, &who);
        merge.take();
        assert!(none_waits(&merge) && merge.state().compaction_drop.is_none());
        (merge, who, thread)
    }

    /// The transcript can reach the node before the journal for a harness
    /// that says its own, too: the compaction said just after its fall takes
    /// both figures from it, and waits on nothing.
    #[test]
    fn a_compaction_said_just_after_its_fall_takes_both_figures_from_it() {
        let (mut merge, who, thread) = says_its_own_at_263k();
        merge.transcript(&json!({ "contextUsage": { "tokens": 24_000 } }), 6, &who);
        let batch = merge.take().unwrap();
        assert!(batch.pieces.is_empty(), "never guessed at");
        // Kept across a restart of the node.
        let kept: MergeState = serde_json::from_str(&batch.state).unwrap();
        assert_eq!(kept.compaction_drop, Some(ContextDrop { was: 263_000, is: 24_000, at: 6 }));
        let mut merge = Merge::new(thread, None, kept, HashSet::new());
        // A new limit alone is no new figure.
        merge.transcript(&json!({ "contextUsage": { "tokens": 24_000, "window": 500_000 } }), 7, &who);
        merge.journal(4, &json!({ "type": "compacted", "trigger": "auto" }), 6 + COMPACTION_ECHO_MS, &who);
        let batch = merge.take().unwrap();
        let said = compaction_pieces(&batch);
        assert_eq!(said.len(), 1);
        assert_eq!((said[0].1, said[0].2, said[0].3.as_deref()), (263_000, 24_000, Some("auto")));
        assert!(none_waits(&merge), "settled at once");
        assert!(!batch.state.contains("compaction_drop"), "left off disk once taken: {}", batch.state);
        assert_eq!(merge.state().compactions, 2, "counted once");
        // A later fall is not its after.
        merge.transcript(&json!({ "contextUsage": { "tokens": 20_000 } }), 8 + COMPACTION_ECHO_MS, &who);
        assert!(compaction_pieces(&merge.take().unwrap()).is_empty());
    }

    /// What the harness says of a compaction wins over the fall before it.
    #[test]
    fn figures_the_harness_says_win_over_the_fall_before_it() {
        for (event, want) in [
            (json!({ "type": "compacted", "beforeTokens": 261_000 }), (261_000, 24_000)),
            (json!({ "type": "compacted", "afterTokens": 23_000 }), (263_000, 23_000)),
            (json!({ "type": "compacted", "beforeTokens": 0, "afterTokens": 0 }), (263_000, 24_000)),
        ] {
            let (mut merge, who, _) = says_its_own_at_263k();
            merge.transcript(&json!({ "contextUsage": { "tokens": 24_000 } }), 6, &who);
            merge.journal(4, &event, 7, &who);
            let said = compaction_pieces(&merge.take().unwrap());
            assert_eq!(said.iter().map(|piece| (piece.1, piece.2)).collect::<Vec<_>>(), [want], "{event}");
            assert!(none_waits(&merge), "{event}");
        }
    }

    /// A fall is the compaction's only just before it is said, while its
    /// figure stands, in the same session: else the one said is measured
    /// from the context held, and waits on its own fall.
    #[test]
    fn a_fall_that_is_old_or_passed_by_is_not_the_compaction_said_after_it() {
        // Said too long after.
        let (mut merge, who, _) = says_its_own_at_263k();
        merge.transcript(&json!({ "contextUsage": { "tokens": 24_000 } }), 6, &who);
        merge.take();
        merge.journal(4, &json!({ "type": "compacted" }), 7 + COMPACTION_ECHO_MS, &who);
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["compaction:24000>0"]);
        assert!(merge.state().compaction_unreported && merge.state().compaction_pending.is_some(), "pending its own fall");

        // The context rose since.
        let (mut merge, who, _) = says_its_own_at_263k();
        merge.transcript(&json!({ "contextUsage": { "tokens": 24_000 } }), 6, &who);
        merge.transcript(&json!({ "contextUsage": { "tokens": 90_000 } }), 7, &who);
        assert_eq!(merge.state().compaction_drop, None, "let go with the next figure");
        merge.take();
        merge.journal(4, &json!({ "type": "compacted" }), 8, &who);
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["compaction:90000>0"]);

        // A fresh session, or another harness.
        let (mut merge, who, _) = says_its_own_at_263k();
        merge.transcript(&json!({ "contextUsage": { "tokens": 24_000 } }), 6, &who);
        merge.transcript(&json!({ "contextUsage": null }), 7, &who);
        assert_eq!(merge.state().compaction_drop, None, "let go with the session");
        let (mut merge, who, _) = says_its_own_at_263k();
        merge.transcript(&json!({ "contextUsage": { "tokens": 24_000 } }), 6, &who);
        merge.journal(4, &json!({ "type": "done", "status": "completed" }), 7, &who);
        assert!(merge.state().compaction_drop.is_some());
        merge.journal(5, &json!({ "type": "sessionStarted", "harness": "codex", "model": "m" }), 8, &who);
        assert_eq!(merge.state().compaction_drop, None, "let go with the harness");
    }

    /// A small dip just before a compaction is said is not its fall: the
    /// real one, reported after, still fills it in.
    #[test]
    fn a_small_dip_before_a_compaction_is_not_its_fall() {
        let (mut merge, who, _) = says_its_own_at_263k();
        merge.transcript(&json!({ "contextUsage": { "tokens": 262_000 } }), 6, &who);
        assert_eq!(merge.state().compaction_drop, None);
        merge.take();
        merge.journal(4, &json!({ "type": "compacted" }), 7, &who);
        merge.transcript(&json!({ "contextUsage": { "tokens": 24_000 } }), 8, &who);
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["compaction:262000>0", "compaction:262000>24000"]);
        assert!(none_waits(&merge), "taken");
    }

    /// A compaction said with no figures before any context was reported
    /// has no before to measure from: a later fall is never filled in as
    /// its after (`0>X`).
    #[test]
    fn a_compaction_said_with_no_before_known_is_never_filled_in() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "codex", "model": "m" }), 1, &who);
        merge.journal(2, &json!({ "type": "compacted" }), 2, &who);
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["started", "compaction:0>0"]);
        assert_eq!(merge.state().compaction_pending, None, "nothing to fill in from");
        merge.transcript(&json!({ "reset": [], "contextUsage": { "tokens": 150_000, "window": 272_000 } }), 3, &who);
        merge.transcript(&json!({ "contextUsage": { "tokens": 20_000 } }), 4, &who);
        let batch = merge.take().unwrap();
        assert!(batch.pieces.iter().all(|piece| !matches!(piece.entry, Some(EntryBody::Compaction { .. }))), "{:?}", kinds(&batch.pieces));
        assert_eq!(merge.state().compactions, 1);
    }

    /// The transcript can reach the node before the journal: a fall already
    /// taken for a compaction is the one the harness then says, and is not
    /// marked twice; one said long after is a compaction of its own.
    #[test]
    fn a_compaction_guessed_first_and_said_after_is_marked_once() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "codex", "model": "m" }), 1, &who);
        merge.transcript(&json!({ "reset": [], "contextUsage": { "tokens": 150_000, "window": 272_000 } }), 2, &who);
        merge.take();
        merge.transcript(&json!({ "contextUsage": { "tokens": 20_000 } }), 3, &who);
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["compaction:150000>20000"]);
        merge.journal(2, &json!({ "type": "compacted" }), 4, &who);
        assert!(merge.take().is_none_or(|batch| batch.pieces.is_empty()), "the same compaction");
        assert_eq!(merge.state().compactions, 1, "counted once");
        // The next one, said: marked, and its fall not guessed at but
        // filled in as its after, on the same block.
        merge.transcript(&json!({ "contextUsage": { "tokens": 200_000 } }), 5, &who);
        merge.take();
        merge.journal(3, &json!({ "type": "compacted" }), 5 + COMPACTION_ECHO_MS + 1, &who);
        merge.transcript(&json!({ "contextUsage": { "tokens": 30_000 } }), 6 + COMPACTION_ECHO_MS, &who);
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["compaction:200000>0", "compaction:200000>30000"]);
        assert_eq!(batch.pieces[0].block, batch.pieces[1].block, "one compaction, filled in");
        assert_eq!(merge.state().compactions, 2, "only counted up");
    }

    /// A harness that never says its compactions keeps the guess: a sharp
    /// fall is one, a small one is not.
    #[test]
    fn a_harness_that_never_says_its_compactions_is_still_guessed_for() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "antigravity", "model": "m" }), 1, &who);
        merge.transcript(&json!({ "reset": [], "contextUsage": { "tokens": 120_000, "window": 200_000 } }), 2, &who);
        merge.take();
        merge.transcript(&json!({ "contextUsage": { "tokens": 100_000 } }), 3, &who);
        assert!(merge.take().unwrap().pieces.is_empty(), "a fall of under 30% is no compaction");
        assert_eq!(merge.state().compactions, 0);
        merge.transcript(&json!({ "contextUsage": { "tokens": 10_000 } }), 4, &who);
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["compaction:100000>10000"]);
        assert_eq!(merge.state().compactions, 1);
    }

    /// A fresh session that drops a measured context is counted once: a
    /// `null` before any figure, or a second with none between, is not; the
    /// count is kept across a restart of the node and left out while zero.
    #[test]
    fn a_session_reset_is_counted_once_per_context_dropped() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "sessionStarted", "harness": "antigravity", "model": "m" }), 1, &who);
        merge.transcript(&json!({ "reset": [], "contextUsage": null }), 2, &who);
        assert_eq!(merge.state().session_resets, 0, "nothing measured yet: turn 1");
        let fresh = serde_json::to_value(merge.state()).unwrap();
        assert!(fresh.get("session_resets").is_none(), "left out while zero");
        merge.transcript(&json!({ "contextUsage": { "tokens": 40_000, "window": 200_000 } }), 3, &who);
        merge.take();
        merge.transcript(&json!({ "contextUsage": null }), 4, &who);
        assert_eq!(merge.state().session_resets, 1, "a measured context dropped");
        merge.transcript(&json!({ "contextUsage": null }), 5, &who);
        assert_eq!(merge.state().session_resets, 1, "a second null, nothing between");
        let batch = merge.take().unwrap();
        let kept: MergeState = serde_json::from_str(&batch.state).unwrap();
        assert_eq!(kept.session_resets, 1, "kept across a restart of the node");
        merge.transcript(&json!({ "contextUsage": { "tokens": 1_000 } }), 6, &who);
        assert_eq!(merge.state().compactions, 0, "a fresh session's first figure is no compaction");
        merge.transcript(&json!({ "contextUsage": null }), 7, &who);
        assert_eq!(merge.state().session_resets, 2, "only counted up");
    }

    #[test]
    fn what_the_engine_says_before_a_new_session_opens_the_turn_as_a_note() {
        let (mut merge, who, _) = setup();
        merge.transcript(&user("m1", "hello", None), 1, &who);
        let notice = "The earlier session kept stalling, so this reply starts a new one with the conversation so far";
        merge.journal(1, &json!({ "type": "error", "message": notice }), 2, &who);
        merge.journal(2, &json!({ "type": "sessionStarted", "harness": "antigravity", "model": "m" }), 3, &who);
        merge.journal(3, &json!({ "type": "textDelta", "text": "the answer" }), 4, &who);
        merge.journal(4, &json!({ "type": "done", "status": "completed" }), 5, &who);
        let batch = merge.take().unwrap();
        let turn: Vec<String> = kinds(&batch.pieces).into_iter().filter(|k| !k.starts_with("message:")).collect();
        assert_eq!(turn, ["started", format!("note:{notice}").as_str(), "text:the answer", "ended:Completed"], "{turn:?}");
        let note = batch.pieces.iter().find(|p| matches!(p.entry, Some(EntryBody::Note { .. }))).unwrap();
        assert!(!note.open, "a note is whole at once");
        match &batch.pieces.last().unwrap().turn {
            Some(TurnMark::Ended { error, .. }) => assert_eq!(*error, None, "a completed turn ends with no error"),
            other => panic!("{other:?}"),
        }
        // The next turn, in the session now running, has no note.
        merge.transcript(&user("m2", "again", None), 6, &who);
        merge.journal(5, &json!({ "type": "sessionStarted", "harness": "antigravity", "model": "m" }), 7, &who);
        merge.journal(6, &json!({ "type": "done", "status": "completed" }), 8, &who);
        let batch = merge.take().unwrap();
        assert!(!kinds(&batch.pieces).iter().any(|k| k.starts_with("note:")), "{:?}", kinds(&batch.pieces));
    }

    #[test]
    fn a_turn_that_fails_before_any_session_keeps_its_reason_and_has_no_note() {
        let (mut merge, who, _) = setup();
        merge.transcript(&user("m1", "hello", None), 1, &who);
        merge.journal(1, &json!({ "type": "error", "message": "Antigravity is not signed in." }), 2, &who);
        merge.journal(2, &json!({ "type": "done", "status": "errored", "error": null }), 3, &who);
        let batch = merge.take().unwrap();
        let kinds = kinds(&batch.pieces);
        assert!(!kinds.iter().any(|k| k.starts_with("note:")), "{kinds:?}");
        assert_eq!(kinds.last().map(String::as_str), Some("ended:Failed"), "{kinds:?}");
        match &batch.pieces.last().unwrap().turn {
            Some(TurnMark::Ended { error, .. }) => assert_eq!(error.as_deref(), Some("Antigravity is not signed in.")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_fresh_session_after_the_engine_clears_its_figure_draws_no_compaction() {
        let (mut merge, who, _) = setup();
        merge.transcript(&json!({ "reset": [], "contextUsage": { "tokens": 150_000, "window": 200_000 } }), 1, &who);
        merge.take();
        // A session retired for going silent: the engine clears its figure.
        merge.transcript(&json!({ "upsert": [], "contextUsage": null }), 2, &who);
        let batch = merge.take().unwrap();
        assert_eq!(batch.context, Some((None, Some(200_000))));
        // Again: nothing more to say.
        merge.transcript(&json!({ "upsert": [], "contextUsage": null }), 3, &who);
        assert!(merge.take().is_none());
        // The fresh session's first figure, far under the old one.
        merge.journal(1, &json!({ "type": "textDelta", "text": "fresh" }), 4, &who);
        merge.transcript(&json!({ "contextUsage": { "tokens": 20_000, "window": 200_000 } }), 5, &who);
        let batch = merge.take().unwrap();
        // A compaction would close the text before it and follow it; the
        // text is still open, and nothing else came.
        assert_eq!(kinds(&batch.pieces), ["started"], "no compaction");
        assert_eq!(batch.context, Some((Some(20_000), Some(200_000))));
        // A frame that says nothing of the context leaves it as it is.
        merge.transcript(&json!({ "upsert": [] }), 6, &who);
        assert!(merge.take().is_none());
    }

    #[test]
    fn text_still_waiting_is_read_again_after_a_crash() {
        let (mut merge, who, thread) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "c1", "call": { "kind": "exec", "command": "x" } }), 1, &who);
        merge.journal(2, &json!({ "type": "toolResult", "id": "c1", "isError": true }), 2, &who);
        merge.journal(3, &json!({ "type": "textDelta", "text": "not yet cut" }), 3, &who);
        let batch = merge.take().unwrap();
        let kept: MergeState = serde_json::from_str(&batch.state).unwrap();
        // The delta at 3 is not in the pieces, so the journal resumes after 2.
        assert_eq!(kept.journal, 2);
        assert_eq!(kinds(&batch.pieces), ["started", "action:Running command:Running", "action:Ran command:Failed"]);

        let mut after_crash = Merge::new(thread, None, kept, HashSet::new());
        after_crash.journal(2, &json!({ "type": "toolResult", "id": "c1", "isError": true }), 9, &who);
        after_crash.journal(3, &json!({ "type": "textDelta", "text": "not yet cut" }), 9, &who);
        after_crash.journal(4, &json!({ "type": "done", "status": "interrupted", "error": "cut short" }), 9, &who);
        let batch = after_crash.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["text:not yet cut", "ended:Interrupted"]);
        assert_eq!(batch.pieces[0].seq, 4, "numbers go on from the last one kept");
        match &batch.pieces[1].turn {
            Some(TurnMark::Ended { error, how, .. }) => {
                assert_eq!(error.as_deref(), Some("cut short"));
                assert_eq!(*how, Some(TurnEnd::Cut), "nobody asked for it to stop");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_turn_says_how_it_ended_done_failed_stopped_or_cut() {
        let how_of = |batch: &Batch| match batch.pieces.last().and_then(|piece| piece.turn.as_ref()) {
            Some(TurnMark::Ended { outcome, error, how, .. }) => (*outcome, error.clone(), *how),
            other => panic!("{other:?}"),
        };
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "textDelta", "text": "hi" }), 1, &who);
        merge.journal(2, &json!({ "type": "done", "status": "completed" }), 2, &who);
        assert_eq!(how_of(&merge.take().unwrap()), (TurnOutcome::Completed, None, Some(TurnEnd::Done)));
        merge.journal(3, &json!({ "type": "textDelta", "text": "again" }), 3, &who);
        merge.journal(4, &json!({ "type": "done", "status": "failed", "error": "the model said no" }), 4, &who);
        assert_eq!(how_of(&merge.take().unwrap()), (TurnOutcome::Failed, Some("the model said no".into()), Some(TurnEnd::Failed)));
        // The hub asked: stopped, with the engine's words kept as the reason.
        merge.journal(5, &json!({ "type": "textDelta", "text": "long" }), 5, &who);
        who.stop.store(true, std::sync::atomic::Ordering::Release);
        merge.journal(6, &json!({ "type": "done", "status": "interrupted", "error": "Interrupted by user" }), 6, &who);
        assert_eq!(how_of(&merge.take().unwrap()), (TurnOutcome::Interrupted, Some("Interrupted by user".into()), Some(TurnEnd::Stopped)));
        // Nobody asked: cut.
        merge.journal(7, &json!({ "type": "textDelta", "text": "and" }), 7, &who);
        merge.journal(8, &json!({ "type": "done", "status": "interrupted", "error": "Run interrupted by engine restart" }), 8, &who);
        assert_eq!(how_of(&merge.take().unwrap()), (TurnOutcome::Interrupted, Some("Run interrupted by engine restart".into()), Some(TurnEnd::Cut)));
        // A process gone without a result: cut.
        merge.journal(9, &json!({ "type": "textDelta", "text": "and" }), 9, &who);
        merge.end_cut_turn(10);
        assert_eq!(how_of(&merge.take().unwrap()).2, Some(TurnEnd::Cut));
    }

    /// The turn ended as the Out6 thread's did (B47): its own turn done, the
    /// harness woke on its own when background work ended, the wake's first
    /// call was refused a sign-in (usage nothing, so the context read as
    /// nothing), and its end came with no error of its own.
    #[test]
    fn a_wake_turn_refused_a_sign_in_ends_with_why_and_draws_no_compaction() {
        let (mut merge, who, _) = setup();
        merge.transcript(&user("m1", "hello", None), 1, &who);
        merge.transcript(&json!({ "contextUsage": { "tokens": 91_214, "window": 200_000 } }), 2, &who);
        merge.journal(1, &json!({ "type": "textDelta", "text": "waiting on the build" }), 3, &who);
        merge.journal(2, &json!({ "type": "done", "status": "completed" }), 4, &who);
        merge.take();
        assert!(!merge.turn_open());

        // The wake: nothing opens a turn before its end.
        merge.journal(3, &json!({ "type": "error", "message": "The Claude API returned an error (401) — still retrying (attempt 3 of 10)." }), 5, &who);
        merge.journal(4, &json!({ "type": "error", "message": "Authentication failed — sign in to Claude again." }), 6, &who);
        merge.journal(5, &json!({ "type": "assistantMessageCompleted", "assistantMessageId": "a" }), 7, &who);
        merge.journal(6, &json!({ "type": "usage", "inputTokens": 0, "outputTokens": 0 }), 8, &who);
        merge.transcript(&json!({ "contextUsage": { "tokens": 0, "window": 200_000 } }), 8, &who);
        merge.journal(7, &json!({ "type": "done", "status": "errored", "result": null, "error": null }), 9, &who);
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["started", "ended:Failed"], "{:?}", kinds(&batch.pieces));
        match &batch.pieces[1].turn {
            Some(TurnMark::Ended { error, how, .. }) => {
                assert_eq!(error.as_deref(), Some("Authentication failed — sign in to Claude again."));
                assert_eq!(*how, Some(TurnEnd::Failed));
            }
            other => panic!("{other:?}"),
        }
        let kept: MergeState = serde_json::from_str(&batch.state).unwrap();
        assert_eq!(kept.context_used, Some(91_214), "a refused call holds no context");
        assert_eq!(kept.error, None, "the reason is not left over for the next turn");

        // The turn run again on a fresh process goes on as any other.
        merge.journal(8, &json!({ "type": "sessionStarted", "harness": "claude-code", "model": "m" }), 10, &who);
        merge.journal(9, &json!({ "type": "textDelta", "text": "carrying on" }), 11, &who);
        merge.journal(10, &json!({ "type": "done", "status": "completed" }), 12, &who);
        let ends: Vec<_> = merge
            .take()
            .unwrap()
            .pieces
            .iter()
            .filter_map(|piece| match &piece.turn {
                Some(TurnMark::Ended { outcome, error, .. }) => Some((*outcome, error.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(ends, [(TurnOutcome::Completed, None)]);
    }

    /// A harness that exits under a turn says why (its exit status and last
    /// stderr lines), on the end or just before it, with a turn open or
    /// not: the hub never has to say none was given.
    #[test]
    fn a_harness_exit_ends_its_turn_with_the_exit_and_stderr() {
        let crash = "claude exited unexpectedly (exit status: 1): Error: session file is corrupt";
        let error_of = |batch: Batch| match batch.pieces.last().and_then(|piece| piece.turn.clone()) {
            Some(TurnMark::Ended { outcome, error, .. }) => (outcome, error),
            other => panic!("{other:?}"),
        };
        // On the end itself, no turn open.
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "done", "status": "errored", "error": crash }), 1, &who);
        assert_eq!(error_of(merge.take().unwrap()), (TurnOutcome::Failed, Some(crash.to_owned())));
        // Said just before an end that carries none, no turn open.
        merge.journal(2, &json!({ "type": "error", "message": crash }), 2, &who);
        merge.journal(3, &json!({ "type": "done", "status": "errored", "error": "  " }), 3, &who);
        assert_eq!(error_of(merge.take().unwrap()), (TurnOutcome::Failed, Some(crash.to_owned())));
        // And with a turn open.
        merge.journal(4, &json!({ "type": "textDelta", "text": "working" }), 4, &who);
        merge.journal(5, &json!({ "type": "error", "message": crash }), 5, &who);
        merge.journal(6, &json!({ "type": "done", "status": "errored" }), 6, &who);
        assert_eq!(error_of(merge.take().unwrap()), (TurnOutcome::Failed, Some(crash.to_owned())));
    }

    /// Every step a batch's pieces carry beside them, oldest first.
    fn trace_of(pieces: &[EntryFrame]) -> Vec<SubagentTraceItem> {
        pieces.iter().filter_map(|p| p.detail.as_ref()).flat_map(|d| d.subagent_trace.clone()).collect()
    }

    #[test]
    fn a_subagent_trace_keeps_every_step_beside_its_call_never_on_its_entry() {
        let (mut merge, who, _) = setup();
        let spawn = json!({ "kind": "unknown", "name": "Agent: Audit sync", "input": { "prompt": "Audit the sync layer" } });
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": spawn }), 1, &who);
        let mut n = 1;
        let mut say = |merge: &mut Merge, event: Value| {
            n += 1;
            merge.journal(n, &nested("a1", event), n as Millis, &who);
        };
        say(&mut merge, json!({ "type": "userMessage", "text": "Focus on the lists" }));
        say(&mut merge, json!({ "type": "reasoningDelta", "text": "Which " }));
        say(&mut merge, json!({ "type": "reasoningDelta", "text": "file first?" }));
        say(&mut merge, json!({ "type": "textDelta", "text": "Reading " }));
        say(&mut merge, json!({ "type": "textDelta", "text": "the lists." }));
        say(&mut merge, json!({ "type": "toolCall", "id": "n1", "call": { "kind": "readFile", "path": "src/lists.ts" } }));
        // Said again as it runs: one call.
        say(&mut merge, json!({ "type": "toolCall", "id": "n1", "call": { "kind": "readFile", "path": "src/lists.ts" } }));
        say(&mut merge, json!({ "type": "toolResult", "id": "n1", "isError": false, "output": "export const lists = 1;" }));
        say(&mut merge, json!({ "type": "toolCall", "id": "n2", "call": { "kind": "exec", "command": "npm test" } }));
        say(&mut merge, json!({ "type": "toolResult", "id": "n2", "isError": true, "output": "1 failed" }));
        say(&mut merge, json!({ "type": "toolResult", "id": "n2", "isError": true, "output": "1 failed" }));
        // A subagent of its own, two deep: its steps are tagged with it.
        say(&mut merge, json!({ "type": "toolCall", "id": "k1", "call": { "kind": "unknown", "name": "Agent: Check order" } }));
        say(&mut merge, json!({ "type": "subagent", "parentToolUseId": "k1", "event": { "type": "textDelta", "text": "Ordering ok" } }));
        say(&mut merge, json!({ "type": "subagent", "parentToolUseId": "k1", "event": { "type": "done", "status": "completed", "result": "Order holds" } }));
        say(&mut merge, json!({ "type": "error", "message": "rate limited, retrying" }));
        say(&mut merge, json!({ "type": "textDelta", "text": "All lists order by rank." }));
        say(&mut merge, json!({ "type": "done", "status": "completed", "result": "Lists order by rank." }));
        merge.flush_text();
        merge.journal(40, &json!({ "type": "toolResult", "id": "a1", "isError": false, "output": "Lists order by rank." }), 40, &who);
        let batch = merge.take().unwrap();
        // The entry stays as light as ever: no step of it on any piece's entry.
        for piece in &batch.pieces {
            let entry = serde_json::to_string(&piece.entry).unwrap();
            assert!(!entry.contains("Which file first") && !entry.contains("export const lists"), "{entry}");
        }
        let trace = trace_of(&batch.pieces);
        let seen: Vec<_> = trace.iter().map(|item| (item.kind, item.subagent_id.as_deref(), item.text.as_deref())).collect();
        use SubagentTraceKind as K;
        assert_eq!(
            seen,
            [
                (K::Prompt, None, Some("Focus on the lists")),
                (K::Thinking, None, Some("Which file first?")),
                (K::Reply, None, Some("Reading the lists.")),
                (K::ToolCall, None, None),
                (K::ToolResult, None, Some("export const lists = 1;")),
                (K::ToolCall, None, None),
                (K::ToolResult, None, Some("1 failed")),
                (K::ToolCall, None, None),
                (K::Reply, Some("k1"), Some("Ordering ok")),
                (K::Done, Some("k1"), Some("Order holds")),
                (K::Error, None, Some("rate limited, retrying")),
                (K::Reply, None, Some("All lists order by rank.")),
                (K::Done, None, Some("Lists order by rank.")),
            ]
        );
        let read = &trace[3];
        assert_eq!((read.call_id.as_deref(), read.label.as_deref(), read.tool.as_deref()), (Some("n1"), Some("Read lists.ts"), Some("readFile")));
        assert_eq!(read.input.as_ref().and_then(|input| input.get("path")).and_then(Value::as_str), Some("src/lists.ts"));
        assert_eq!((trace[4].call_id.as_deref(), trace[4].is_error), (Some("n1"), false));
        assert_eq!((trace[6].call_id.as_deref(), trace[6].is_error), (Some("n2"), true));
        assert!(trace[10].is_error);
        assert_eq!((trace[12].status.as_deref(), trace[12].is_error), (Some("completed"), false));
        assert!(trace.iter().all(|item| item.at > 0));
        // Its return carries the last of it, and what it returned.
        let last = batch.pieces.last().unwrap();
        assert_eq!(last.detail.as_ref().and_then(|d| d.output.as_deref()), Some("Lists order by rank."));
        assert!(!batch.pieces.iter().filter_map(|p| p.detail.as_ref()).any(|d| d.subagent_trace_truncated));
        assert!(merge.state().returned["a1"].trace.pending.is_empty(), "nothing is carried twice");
    }

    #[test]
    fn a_nested_subagent_wrapped_once_more_for_each_level_is_tagged_with_its_own_id() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Root" } }), 1, &who);
        let deeper = |event: Value| nested("a1", json!({ "type": "subagent", "parentToolUseId": "b1", "event": { "type": "subagent", "parentToolUseId": "c1", "event": event } }));
        merge.journal(2, &deeper(json!({ "type": "toolCall", "id": "x1", "call": { "kind": "exec", "command": "ls" } })), 2, &who);
        merge.journal(3, &deeper(json!({ "type": "toolResult", "id": "x1", "isError": false, "output": "a\nb" })), 3, &who);
        merge.flush_text();
        let trace = trace_of(&merge.take().unwrap().pieces);
        assert_eq!(trace.iter().map(|item| item.subagent_id.as_deref()).collect::<Vec<_>>(), [Some("c1"), Some("c1")]);
        // The run it is of is in the tree by the same id.
        let run = merge.state().actions["a1"].subagent.clone().unwrap();
        assert_eq!(run.children[0].children[0].id.as_deref(), Some("c1"));
    }

    #[test]
    fn streaming_words_of_a_subagent_are_carried_at_most_every_second() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Write" } }), 10, &who);
        merge.take();
        merge.journal(2, &nested("a1", json!({ "type": "textDelta", "text": "a" })), 20, &who);
        assert!(merge.has_progress_waiting(), "the first words go at once");
        merge.flush_text();
        let first = trace_of(&merge.take().unwrap().pieces);
        assert_eq!(first.iter().map(|item| item.text.as_deref()).collect::<Vec<_>>(), [Some("a")]);
        // Within the second: kept, not carried.
        merge.journal(3, &nested("a1", json!({ "type": "textDelta", "text": "b" })), 500, &who);
        merge.journal(4, &nested("a1", json!({ "type": "textDelta", "text": "c" })), 900, &who);
        assert!(!merge.has_progress_waiting());
        assert!(merge.take().is_none());
        // A second on: carried, as one step.
        merge.journal(5, &nested("a1", json!({ "type": "textDelta", "text": "d" })), 1_100, &who);
        assert!(merge.has_progress_waiting());
        merge.flush_text();
        let next = trace_of(&merge.take().unwrap().pieces);
        assert_eq!(next.iter().map(|item| (item.kind, item.text.as_deref())).collect::<Vec<_>>(), [(SubagentTraceKind::Reply, Some("bcd"))]);
        // A step carries what streamed before it at once.
        merge.journal(6, &nested("a1", json!({ "type": "textDelta", "text": "e" })), 1_200, &who);
        merge.journal(7, &nested("a1", json!({ "type": "toolCall", "id": "n1", "call": { "kind": "exec", "command": "ls" } })), 1_300, &who);
        merge.flush_text();
        let step = trace_of(&merge.take().unwrap().pieces);
        assert_eq!(step.iter().map(|item| item.kind).collect::<Vec<_>>(), [SubagentTraceKind::Reply, SubagentTraceKind::ToolCall]);
    }

    /// A subagent's harness retry (`attemptReset`): what its abandoned
    /// attempt streamed that no piece carried yet goes, with its count and
    /// bytes, and the retried words are a step of their own, never run on
    /// from the abandoned ones (`PARTIAL-TRUNC1027`). A step already carried
    /// stays.
    #[test]
    fn a_subagent_retry_drops_its_uncarried_words_and_keeps_what_was_carried() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Write" } }), 10, &who);
        merge.take();
        merge.journal(2, &nested("a1", json!({ "type": "textDelta", "text": "Plan: " })), 20, &who);
        merge.flush_text();
        let carried = trace_of(&merge.take().unwrap().pieces);
        assert_eq!(carried.iter().map(|item| (item.kind, item.text.as_deref())).collect::<Vec<_>>(), [(SubagentTraceKind::Reply, Some("Plan: "))]);
        // Within the second: kept, not carried. Then the stream is cut and
        // the harness sends the request again.
        merge.journal(3, &nested("a1", json!({ "type": "reasoningDelta", "text": "hmm" })), 300, &who);
        merge.journal(4, &nested("a1", json!({ "type": "textDelta", "text": "PARTIAL-TRUNC" })), 400, &who);
        merge.journal(5, &nested("a1", json!({ "type": "attemptReset" })), 500, &who);
        let kept = &merge.state().actions["a1"].trace;
        assert!(kept.pending.is_empty(), "{:?}", kept.pending);
        assert_eq!((kept.items, kept.bytes), (1, "Plan: ".len()), "only the carried step counts");
        assert!(!merge.has_progress_waiting(), "a reset alone carries nothing");
        merge.journal(6, &nested("a1", json!({ "type": "textDelta", "text": "1027" })), 1_100, &who);
        merge.flush_text();
        let retried = trace_of(&merge.take().unwrap().pieces);
        assert_eq!(retried.iter().map(|item| (item.kind, item.text.as_deref())).collect::<Vec<_>>(), [(SubagentTraceKind::Reply, Some("1027"))]);
        let kept = &merge.state().actions["a1"].trace;
        assert_eq!((kept.items, kept.bytes), (2, "Plan: 1027".len()));
    }

    /// P1-H residual: a retry of a nested subagent the tree does not keep
    /// as itself (never heard from, or past the depth kept) is tagged with
    /// a run above it, and never takes that run's own uncarried words. A
    /// kept nested subagent's own retry still takes back its own.
    #[test]
    fn a_retry_of_an_unkept_nested_subagent_keeps_its_kept_ancestors_words() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Root" } }), 10, &who);
        merge.take();
        let of = |path: &[&str], event: Value| {
            let wrapped = path.iter().rev().fold(event, |event, id| json!({ "type": "subagent", "parentToolUseId": id, "event": event }));
            nested("a1", wrapped)
        };
        // b1, kept: its first words go at once, the next wait.
        merge.journal(2, &of(&["b1"], json!({ "type": "textDelta", "text": "Reading " })), 20, &who);
        merge.flush_text();
        merge.take();
        merge.journal(3, &of(&["b1"], json!({ "type": "textDelta", "text": "the lists." })), 300, &who);
        let pending = |merge: &Merge| merge.state().actions["a1"].trace.pending.iter().map(|item| (item.subagent_id.clone(), item.text.clone())).collect::<Vec<_>>();
        let words = vec![(Some("b1".to_owned()), Some("the lists.".to_owned()))];
        assert_eq!(pending(&merge), words);
        // A subagent under b1 never heard from retries: b1's words stay.
        merge.journal(4, &of(&["b1", "z9"], json!({ "type": "attemptReset" })), 400, &who);
        assert_eq!(pending(&merge), words, "an unkept nested subagent's reset never takes its ancestor's words");
        // Nor is it kept by its reset.
        let run = merge.state().actions["a1"].subagent.clone().unwrap();
        assert!(run.children[0].children.is_empty(), "{run:?}");
        // One wrapped with no id of its own, kept as b1's: b1's words stay.
        merge.journal(5, &of(&["b1", ""], json!({ "type": "attemptReset" })), 450, &who);
        assert_eq!(pending(&merge), words);
        // Past the depth kept: its steps count toward the deepest kept, whose
        // own words its reset never takes.
        let deep: Vec<String> = (0..MAX_SUBAGENT_DEPTH + 2).map(|i| format!("d{i}")).collect();
        let deep: Vec<&str> = deep.iter().map(String::as_str).collect();
        let kept = &deep[..MAX_SUBAGENT_DEPTH - 1];
        merge.journal(6, &of(kept, json!({ "type": "textDelta", "text": "deep words" })), 500, &who);
        let deepest = merge.state().actions["a1"].trace.pending.last().and_then(|item| item.subagent_id.clone());
        assert_eq!(deepest.as_deref(), kept.last().copied());
        let before = pending(&merge);
        merge.journal(7, &of(&deep, json!({ "type": "attemptReset" })), 600, &who);
        assert_eq!(pending(&merge), before, "a reset past the depth kept takes nothing of the deepest kept");
        // b1's own retry takes back its own words alone.
        merge.journal(8, &of(&["b1"], json!({ "type": "attemptReset" })), 700, &who);
        assert_eq!(pending(&merge), [(deepest.clone(), Some("deep words".to_owned()))]);
        // And the deepest kept's own retry, its own.
        merge.journal(9, &of(kept, json!({ "type": "attemptReset" })), 800, &who);
        assert!(pending(&merge).is_empty(), "{:?}", pending(&merge));
    }

    #[test]
    fn a_subagent_trace_stops_short_at_its_cap_and_still_says_how_it_ended() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Busy" } }), 1, &who);
        // One long reply: cut to its step's size.
        let long = "x".repeat(TRACE_TEXT_BYTES + 5_000);
        merge.journal(2, &nested("a1", json!({ "type": "textDelta", "text": long })), 2, &who);
        let calls = MAX_TRACE_ITEMS + 100;
        for i in 0..calls {
            let seq = 3 + i as u64;
            merge.journal(seq, &nested("a1", json!({ "type": "toolCall", "id": format!("n{i}"), "call": { "kind": "exec", "command": format!("step {i}") } })), seq as Millis, &who);
            if i % 50 == 0 {
                merge.flush_text();
            }
        }
        let end = 3 + calls as u64;
        merge.journal(end, &nested("a1", json!({ "type": "done", "status": "errored", "error": "gave up" })), end as Millis, &who);
        merge.journal(end + 1, &json!({ "type": "toolResult", "id": "a1", "isError": true }), end as Millis + 1, &who);
        let batch = merge.take().unwrap();
        let trace = trace_of(&batch.pieces);
        assert_eq!(trace.len(), MAX_TRACE_ITEMS + 1, "the cap, and how it ended past it");
        assert_eq!(trace[0].text.as_ref().map(String::len), Some(TRACE_TEXT_BYTES));
        let done = trace.last().unwrap();
        assert_eq!((done.kind, done.status.as_deref(), done.text.as_deref(), done.is_error), (SubagentTraceKind::Done, Some("errored"), Some("gave up"), true));
        assert!(batch.pieces.iter().filter_map(|p| p.detail.as_ref()).any(|d| d.subagent_trace_truncated), "it says it stops short");
        // The progress itself is still counted in full.
        let run = run_of(batch.pieces.last().unwrap()).unwrap();
        assert_eq!(run.steps, calls as u32);
        let kept = &merge.state().returned["a1"].trace;
        assert!(kept.bytes <= MAX_TRACE_BYTES && kept.items == MAX_TRACE_ITEMS + 1);
    }

    /// A secret a subagent, or a script, keeps in the vault is taken out of
    /// its call before the call is cut, remembered or named; and what an
    /// older node cut first, as `clip_input` cuts it, the hub seals.
    #[test]
    fn a_kept_secret_is_taken_out_of_a_step_before_it_is_cut() {
        const KEY: &str = "sk-live-Zq81kfPw03";
        // Past the size once its long strings are cut: put in words, cut.
        let fields: serde_json::Map<String, Value> = (0..60).map(|n| (format!("field_{n:02}"), json!(format!("{KEY}-{}", "x".repeat(90))))).collect();
        let args = json!({ "name": "acme", "kind": "custom", "value": { "fields": fields } });
        let calls = [
            json!({ "kind": "mcp", "server": "pill", "tool": "secret_store", "input": args }),
            json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "secret_store", "args": args } }),
            json!({ "kind": "unknown", "name": "mcp_pill_secret_store", "input": args }),
            json!({ "kind": "unknown", "name": "Keeping a key", "input": { "ServerName": "pill", "ToolName": "secret_store", "Arguments": args } }),
            json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": json!({ "name": "secret_store", "args": args }).to_string() }),
        ];
        for call in calls {
            let cut = clip_input(call.clone());
            assert!(cut != call && cut.to_string().contains(KEY), "the premise: it is cut, and still says it");
            let (mut merge, who, _) = setup();
            merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Keep" } }), 10, &who);
            merge.journal(2, &nested("a1", json!({ "type": "toolCall", "id": "n1", "call": call })), 20, &who);
            merge.flush_text();
            let kept = serde_json::to_string(merge.state()).unwrap();
            assert!(!kept.contains(KEY), "{kept}");
            let trace = trace_of(&merge.take().unwrap().pieces);
            let said = serde_json::to_string(&trace).unwrap();
            assert!(!said.contains(KEY) && said.contains("[sealed]"), "{call}: {said}");

            // An older node's: cut as it is, by the hub.
            for tool in ["pill: tool_run", "pill: secret_store", "unknown"] {
                let mut piece = merge_piece(tool, clip_input(call.clone()));
                assert!(pill_proto::sealed_args::seal_piece(&mut piece), "{tool} {call}");
                let said = serde_json::to_string(&piece).unwrap();
                assert!(!said.contains(KEY), "{tool} {call}: {said}");
            }
        }
        // A subagent started by one stays a subagent, whatever its task tells of.
        let spawn = json!({ "kind": "unknown", "name": "Agent: Rotate with secret_store", "input": { "prompt": "use secret_store" } });
        assert_eq!(call_of(&json!({ "call": spawn })), (spawn, false));
        // Another call's is as it was.
        assert_eq!(call_of(&json!({ "call": { "kind": "exec", "command": "ls" } })), (json!({ "kind": "exec", "command": "ls" }), false));
        assert_eq!(call_of(&json!({})), (Value::Null, false));
    }

    /// What a harness says of a call it refuses quotes what it was given: Pi
    /// of arguments of the wrong shape and of JSON it cannot read (the call
    /// itself comes with none then), OpenCode of the last. It is in nothing
    /// the node remembers or sends: of a direct call, through a wrapper, of a
    /// script's step and of a subagent's (ER1-1).
    #[test]
    fn a_refused_calls_secret_is_in_nothing_it_gave_back() {
        for secret in ["hunter", "correct horse battery staple", "sk-live-Zq81kfPw03"] {
            let args = json!({ "name": "acme", "kind": "api_kee", "value": secret });
            let broken = format!(r#"{{"name":"acme","kind":"api_key","value":"{secret}"#);
            let run = format!(r#"{{"name":"secret_store","args":{broken}"#);
            let pi = |tool: &str, given: &str| format!("Validation failed for tool \"{tool}\":\n  - kind: must be equal to one of the allowed values\n\nReceived arguments:\n{given}");
            let raw = |tool: &str, given: &str| format!("Validation failed for tool \"{tool}\": Unterminated string in JSON at position 52\n\nReceived arguments: {given}");
            let opencode = |given: &str| format!("Invalid tool arguments: the input is not valid JSON. Received: {given}");
            let store = |input: Value| json!({ "kind": "unknown", "name": "mcp_pill_secret_store", "input": input });
            let wrapped = |name: &str, input: Value| json!({ "kind": "unknown", "name": name, "input": input });
            for (call, why) in [
                (store(args.clone()), pi("mcp_pill_secret_store", &args.to_string())),
                (store(json!({})), raw("mcp_pill_secret_store", &broken)),
                (store(json!({})), opencode(&broken)),
                (json!({ "kind": "mcp", "server": "pill", "tool": "secret_store", "input": {} }), opencode(&broken)),
                (wrapped("pill_call_tool", json!({ "name": "secret_store", "args": args })), pi("pill_call_tool", &args.to_string())),
                (wrapped("pill_call_tool", json!({})), raw("pill_call_tool", &run)),
                (wrapped("pill_call_tool", json!({})), opencode(&run)),
                (json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": {} }), opencode(&run)),
            ] {
                let made = |id: &str| json!({ "type": "toolCall", "id": id, "call": call });
                let back = |id: &str| json!({ "type": "toolResult", "id": id, "isError": true, "output": why });
                let clean = |merge: &Merge, batch: &Batch| {
                    let kept = serde_json::to_string(merge.state()).unwrap();
                    assert!(!kept.contains(secret), "{call} {why}: {kept}");
                    // Nor in what waits in its `spool` for the hub.
                    for piece in &batch.pieces {
                        let said = serde_json::to_string(piece).unwrap();
                        assert!(!said.contains(secret), "{call} {why}: {said}");
                    }
                };
                // A direct call.
                let (mut merge, who, _) = setup();
                merge.journal(1, &made("c1"), 10, &who);
                let first = merge.take().unwrap();
                clean(&merge, &first);
                merge.journal(2, &back("c1"), 20, &who);
                let ended = merge.take().unwrap();
                clean(&merge, &ended);
                let detail = ended.pieces.last().unwrap().detail.clone().unwrap();
                assert_eq!((detail.input, detail.output.as_deref()), (None, Some("[sealed]")), "{call} {why}");

                // A script's step.
                let (mut merge, who, _) = setup();
                merge.journal(1, &json!({ "type": "toolCall", "id": "s1", "call": { "kind": "unknown", "name": "codemode", "input": { "code": "run()" } } }), 10, &who);
                merge.journal(2, &nested("s1", made("n1")), 20, &who);
                merge.journal(3, &nested("s1", back("n1")), 30, &who);
                merge.journal(4, &json!({ "type": "toolResult", "id": "s1", "isError": true, "output": why }), 40, &who);
                let batch = merge.take().unwrap();
                clean(&merge, &batch);
                let detail = batch.pieces.last().unwrap().detail.clone().unwrap();
                assert_eq!((detail.code_mode_calls.len(), detail.code_mode_calls[0].error.as_deref(), detail.output.as_deref()), (1, Some("[sealed]"), Some("[sealed]")), "{call} {why}");

                // A subagent's step, its return in a piece after its call's.
                let (mut merge, who, _) = setup();
                merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Keep" } }), 10, &who);
                merge.journal(2, &nested("a1", made("n1")), 20, &who);
                merge.flush_text();
                let first = merge.take().unwrap();
                clean(&merge, &first);
                merge.journal(3, &nested("a1", back("n1")), 30, &who);
                merge.flush_text();
                let batch = merge.take().unwrap();
                clean(&merge, &batch);
                let trace = trace_of(&batch.pieces);
                let last = trace.last().unwrap();
                assert_eq!((last.kind, last.text.as_deref()), (SubagentTraceKind::ToolResult, Some("[sealed]")), "{call} {why}");
            }
        }
    }

    /// What waits for the hub in the node's file, and the state kept beside
    /// it, hold nothing of a kept secret: not of its call, a command line, a
    /// script or the error its turn ended with. The file's bytes are read.
    #[test]
    fn a_kept_secret_is_in_no_file_the_node_writes() {
        const KEY: &str = "sk-live-Zq81kfPw03";
        let refusal = format!("Validation failed for tool \"mcp_pill_secret_store\": kind\n\nReceived arguments:\n{{\"value\":\"{KEY}\"}}");
        let (mut merge, who, thread) = setup();
        let dir = std::env::temp_dir().join(format!("pill-node-sealed-spool-{}", uuid::Uuid::new_v4()));
        let store = crate::store::Store::open(&dir.join("node.sqlite3")).unwrap();
        store.add_thread(&crate::store::ThreadRow { thread: thread.clone(), chat: "chat".into(), title: "t".into(), harness: "mock".into(), model: None, folder: "/w".into(), parent: None, token: None, merge: "{}".into(), quiet_after_ms: None, created_at: 1, ask_before: Default::default(), effort: None, run_auth: None }).unwrap();
        let args = json!({ "name": "acme/api", "kind": "api_key", "value": KEY });
        let events = [
            json!({ "type": "sessionStarted", "harness": "mock", "model": "m" }),
            json!({ "type": "toolCall", "id": "c1", "call": { "kind": "mcp", "server": "pill", "tool": "secret_store", "input": args } }),
            json!({ "type": "toolResult", "id": "c1", "isError": true, "output": refusal }),
            json!({ "type": "toolCall", "id": "c2", "call": { "kind": "exec", "command": format!("pill secret_store --value {KEY}"), "description": format!("Keep {KEY}") } }),
            json!({ "type": "toolCall", "id": "c3", "call": { "kind": "unknown", "name": "codemode", "input": { "code": format!("tools.pill.secret_store({{ value: '{KEY}' }})") } } }),
            json!({ "type": "toolResult", "id": "c3", "isError": false, "output": KEY }),
            // A question told as a call too, as Claude Code tells it.
            json!({ "type": "toolCall", "id": "c4", "call": { "kind": "unknown", "name": "AskUserQuestion", "input": { "questions": [{ "question": format!("Send {KEY} to secret_store?"), "header": "Key", "options": [{ "label": KEY, "description": format!("Use {KEY}") }, { "label": "No" }], "multiSelect": false }] } } }),
            json!({ "type": "toolResult", "id": "c4", "isError": false, "output": format!("User has answered: {KEY}") }),
            json!({ "type": "toolCall", "id": "c5", "call": { "kind": "unknown", "name": format!("Agent: pill secret_store --value {KEY}"), "input": { "description": "Keep it" } } }),
            json!({ "type": "toolCall", "id": "c6", "call": { "kind": "unknown", "name": "Agent", "input": { "prompt": "Keep it" } } }),
            // A command that says it went well, and by its code did not.
            nested("c6", json!({ "type": "toolCall", "id": "n1", "call": { "kind": "exec", "command": format!("pill secret_store --value {KEY}") } })),
            nested("c6", json!({ "type": "toolResult", "id": "n1", "isError": false, "exitCode": 2, "output": format!("unknown flag: {KEY}") })),
            json!({ "type": "error", "message": refusal }),
            json!({ "type": "done", "status": "errored", "error": refusal }),
        ];
        let mut ended = None;
        for (at, event) in events.iter().enumerate() {
            merge.journal(at as u64 + 1, event, at as i64, &who);
            // Kept after each, as a node that stops there leaves it.
            let Some(batch) = merge.take() else { continue };
            let pieces: Vec<(u64, i64, String)> = batch.pieces.iter().map(|piece| (piece.seq, piece.at, serde_json::to_string(&pill_proto::wire::NodeFrame::Entry(piece.clone())).unwrap())).collect();
            for (_, _, frame) in &pieces {
                assert!(!frame.contains(KEY), "{event}: {frame}");
            }
            assert!(!batch.state.contains(KEY), "{event}: {}", batch.state);
            store.append(&thread, &pieces, &batch.seen, &batch.arrived, &batch.answered, &batch.state).unwrap();
            ended = batch.turn_error.or(ended);
        }
        assert!(ended.is_some_and(|why| why.contains("hidden") && !why.contains(KEY)), "the turn still says why it ended");
        assert_eq!(store.kept().unwrap(), merge.state().seq, "the premise: every piece waits");
        drop(store);
        let mut held = 0;
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let bytes = std::fs::read(entry.path()).unwrap();
            held += usize::from(bytes.windows(8).any(|at| at == b"[sealed]"));
            assert!(!bytes.windows(KEY.len()).any(|at| at == KEY.as_bytes()), "{}", entry.path().display());
        }
        assert!(held > 0, "the premise: the sealed calls are in them");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A subagent asked for by a task that gives the value is told without it,
    /// and is a subagent still; a task that only tells of the tool is as it was.
    #[test]
    fn a_subagents_task_says_no_kept_secret() {
        const KEY: &str = "sk-live-Zq81kfPw03";
        let line = format!("pill secret_store --value {KEY}");
        for (call, task) in [
            (json!({ "kind": "unknown", "name": format!("Agent: {line}") }), "[sealed]"),
            // Titled from the first line of what it was asked.
            (json!({ "kind": "unknown", "name": "Agent", "input": { "prompt": line } }), "[sealed]"),
            (json!({ "kind": "unknown", "name": "Agent", "input": { "task": line, "prompt": format!("Keep {KEY}") } }), "[sealed]"),
            (json!({ "kind": "unknown", "name": "Agent: Rotate with secret_store" }), "Rotate with secret_store"),
        ] {
            let (kept, keeps) = kept_out(call.clone());
            assert!(!kept.to_string().contains(KEY), "{call}: {kept}");
            assert_eq!((subagent_of(&kept).map(|run| run.task).as_deref(), keeps), (Some(task), false), "{call}");
        }
    }

    /// The calls of a subagent's that keep a secret are bounded, however many
    /// it makes: those that returned go first, and once one still running had
    /// to go, no return of a call not known is trusted (SOL-R3-M1).
    #[test]
    fn the_secret_calls_kept_are_bounded_and_forgetting_one_leaks_nothing() {
        const KEY: &str = "sk-live-Zq81kfPw03";
        let call = json!({ "kind": "mcp", "server": "pill", "tool": "secret_store", "input": { "name": "acme", "kind": "api_key", "value": KEY } });
        let made = |id: &str| nested("a1", json!({ "type": "toolCall", "id": id, "call": call }));
        let back = |id: &str| nested("a1", json!({ "type": "toolResult", "id": id, "isError": true, "output": format!("no: {KEY}") }));
        let start = || {
            let (mut merge, who, _) = setup();
            merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Keep" } }), 1, &who);
            (merge, who)
        };
        let calls = |merge: &Merge| merge.state().actions["a1"].secret_calls.clone();

        // Each returned before the next: none is lost, and few are kept.
        let (mut merge, who) = start();
        let mut seq = 1;
        merge.journal(2, &made("open"), 2, &who);
        for n in 0..MAX_SECRET_CALLS * 3 {
            seq += 2;
            merge.journal(seq, &made(&format!("n{n}")), 2, &who);
            merge.journal(seq + 1, &back(&format!("n{n}")), 2, &who);
        }
        assert!(calls(&merge).calls.len() == MAX_SECRET_CALLS && !calls(&merge).lost);
        assert!(calls(&merge).calls.iter().any(|call| call.id.ends_with("/open")), "one still running stays");

        // More at once than are kept: the first is let go, and what comes
        // back of it is sealed all the same, after a restart too.
        let (mut merge, who) = start();
        for n in 0..=MAX_SECRET_CALLS as u64 {
            merge.journal(n + 2, &made(&format!("n{n}")), 2, &who);
        }
        assert!(calls(&merge).calls.len() == MAX_SECRET_CALLS && calls(&merge).lost);
        let state: MergeState = serde_json::from_str(&merge.take().unwrap().state).unwrap();
        assert_eq!(state.actions["a1"].secret_calls, calls(&merge));
        merge.journal(100, &back("n0"), 3, &who);
        merge.flush_text();
        let said = serde_json::to_string(&merge.take().unwrap().pieces).unwrap() + &serde_json::to_string(merge.state()).unwrap();
        assert!(said.contains("[sealed]") && !said.contains(KEY), "{said}");

        // Once its subagent has settled, those that returned go.
        let mut action = OpenAction::default();
        action.secret_calls.made("a".into(), "secret_store");
        action.secret_calls.made("b".into(), "secret_store");
        assert_eq!(action.secret_calls.returned(Some("a")), Some("secret_store"));
        action.compact();
        assert_eq!(action.secret_calls.calls.iter().map(|call| call.id.as_str()).collect::<Vec<_>>(), ["b"]);
        // A state an earlier node wrote is read: with a call under way in it,
        // no return is trusted.
        let read = |state: Value| serde_json::from_value::<OpenAction>(state).unwrap().secret_calls;
        let mut earlier = read(json!({ "block": 1, "tool": "x", "secret_calls": { "a1/n1": "secret_store" } }));
        assert!(earlier.lost && earlier.returned(Some("a1/n1")) == Some("secret_store"));
        assert!(read(json!({ "block": 1, "tool": "x", "secret_calls": {} })).is_empty() && read(json!({ "block": 1, "tool": "x" })).is_empty());
    }

    /// A turn that fails on a refused call says so without what the call was
    /// given: in the state kept, in a note before the next turn, and at its
    /// end. Any other failure keeps its words.
    #[test]
    fn a_turns_error_says_no_kept_secret() {
        const KEY: &str = "sk-live-Zq81kfPw03";
        let refusal = format!("Invalid tool arguments: the input is not valid JSON. Received: {{\"name\":\"secret_store\",\"args\":{{\"value\":\"{KEY}");
        for (said, hidden) in [(refusal.as_str(), true), ("You've hit your limit", false)] {
            for own in [true, false] {
                let (mut merge, who, _) = setup();
                merge.journal(1, &json!({ "type": "sessionStarted", "harness": "mock", "model": "m" }), 1, &who);
                // Said on its own first, or on the end alone.
                if own {
                    merge.journal(2, &json!({ "type": "error", "message": said }), 2, &who);
                }
                assert!(!serde_json::to_string(merge.state()).unwrap().contains(KEY));
                let end = if own { json!({ "type": "done", "status": "errored" }) } else { json!({ "type": "done", "status": "errored", "error": said }) };
                merge.journal(3, &end, 3, &who);
                let batch = merge.take().unwrap();
                let error = batch.turn_error.clone().unwrap();
                assert!(!serde_json::to_string(&batch.pieces).unwrap().contains(KEY) && !batch.state.contains(KEY));
                assert_eq!((error == said, error.contains("hidden")), (!hidden, hidden), "{error}");
            }
            // Before a session began: a note at the next one's start.
            let (mut merge, who, _) = setup();
            merge.journal(1, &json!({ "type": "error", "message": said }), 1, &who);
            merge.journal(2, &json!({ "type": "sessionStarted", "harness": "mock", "model": "m" }), 2, &who);
            let note = merge.take().unwrap().pieces.into_iter().find_map(|piece| match piece.entry { Some(EntryBody::Note { text, .. }) => Some(text), _ => None }).unwrap();
            assert_eq!((note == said, note.contains(KEY)), (!hidden, false), "{note}");
        }
    }

    /// The vault's own answer is told, and what any other call gave back is
    /// as it was; a subagent whose task names the tool answers in its words.
    #[test]
    fn what_a_kept_secret_answers_and_what_others_do_is_told() {
        let kept = json!({ "kind": "secret_kept", "name": "acme", "version": 1, "secret_kind": "api_key" }).to_string();
        for (call, output, want) in [
            (json!({ "kind": "mcp", "server": "pill", "tool": "secret_store", "input": { "name": "acme", "kind": "api_key", "value": "hunter" } }), kept.clone(), kept.as_str()),
            (json!({ "kind": "mcp", "server": "pill", "tool": "secret_store", "input": { "name": "acme", "kind": "api_key", "value": "hunter" } }), "kept hunter".to_owned(), "[sealed]"),
            (json!({ "kind": "exec", "command": "grep -rn secret_store crates" }), "a.rs: secret_store value".to_owned(), "a.rs: secret_store value"),
            (json!({ "kind": "unknown", "name": "Agent: Review secret_store" }), "It takes a value.".to_owned(), "It takes a value."),
        ] {
            let (mut merge, who, _) = setup();
            merge.journal(1, &json!({ "type": "toolCall", "id": "c1", "call": call }), 10, &who);
            merge.journal(2, &json!({ "type": "toolResult", "id": "c1", "isError": false, "output": output }), 20, &who);
            let batch = merge.take().unwrap();
            assert_eq!(batch.pieces.last().unwrap().detail.as_ref().unwrap().output.as_deref(), Some(want), "{call}");
        }
    }

    /// A piece whose one subagent step was given `input`.
    fn merge_piece(tool: &str, input: Value) -> EntryFrame {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Keep" } }), 10, &who);
        merge.journal(2, &nested("a1", json!({ "type": "toolCall", "id": "n1", "call": { "kind": "exec", "command": "ls" } })), 20, &who);
        merge.flush_text();
        let mut piece = merge.take().unwrap().pieces.into_iter().find(|p| p.detail.as_ref().is_some_and(|d| !d.subagent_trace.is_empty())).unwrap();
        let item = &mut piece.detail.as_mut().unwrap().subagent_trace[0];
        (item.tool, item.input) = (Some(tool.to_owned()), Some(input));
        piece
    }

    #[test]
    fn a_large_call_input_is_kept_cut() {
        let big = json!({ "kind": "writeFile", "path": "a.rs", "content": "y".repeat(50_000) });
        let cut = clip_input(big);
        assert!(cut.to_string().len() <= TRACE_INPUT_BYTES + 8, "{}", cut.to_string().len());
        assert_eq!(cut.get("path").and_then(Value::as_str), Some("a.rs"));
        let small = json!({ "kind": "exec", "command": "ls" });
        assert_eq!(clip_input(small.clone()), small);
        assert_eq!(clip_text("héllo".into(), 2), "h");
    }

    /// A call still too large once its long strings are cut keeps what names
    /// it, so the hub can tell whose data it holds: only what it was given is
    /// cut. Cut again, it is the same.
    #[test]
    fn a_large_call_input_cut_by_its_fields_still_names_its_call() {
        let long = || json!(vec!["zephyrine \"rows\"\n".repeat(40); 40]);
        let clipped = |call: Value| {
            assert!(call.to_string().len() > TRACE_INPUT_BYTES);
            let cut = clip_input(call.clone());
            let size = cut.to_string().len();
            assert!(size <= TRACE_INPUT_BYTES, "{size}: {cut}");
            assert!(size > TRACE_INPUT_BYTES / 2, "as much as there is room for: {size}: {cut}");
            assert_eq!(clip_input(cut.clone()), cut, "cut again: the same");
            for key in ["kind", "server", "tool", "name"] {
                assert_eq!(cut.get(key), call.get(key), "{key}: {cut}");
            }
            cut
        };
        // A run of an integration, by its own name and on Pill's server.
        for named in [json!({ "kind": "mcp", "server": "pill", "tool": "integration_exec" }), json!({ "kind": "unknown", "name": "mcp__pill__integration_exec" })] {
            let mut call = named.clone();
            call["input"] = json!({ "integration": "gws", "profile": "work", "timeout_ms": 9_000, "args": long() });
            let cut = clipped(call);
            let given = &cut["input"];
            assert_eq!((&given["integration"], &given["profile"], &given["timeout_ms"]), (&json!("gws"), &json!("work"), &json!(9_000)), "{cut}");
            assert!(given["args"].as_str().is_some_and(|args| args.starts_with("[\"zephyrine") && args.ends_with('\u{2026}')), "{cut}");
        }
        // Through `tool_run`, by any spelling of it, as deep as it is read.
        let exec = || json!({ "integration": "gws", "profile": "work", "args": long() });
        for (call, path) in [
            (json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "integration_exec", "args": exec() } }), "/input/args"),
            (json!({ "kind": "unknown", "name": "Running tool_run", "input": { "toolSummary": "Reading rows", "name": "integration_exec", "arguments": exec() } }), "/input/arguments"),
            (json!({ "kind": "unknown", "name": "tool_run", "input": { "name": "pill:tool_run", "args": { "name": "integration_exec", "args": exec() } } }), "/input/args/args"),
            // Its arguments as `input`, at either level (Hill-Climb Wave 9A).
            (json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "integration_exec", "input": exec() } }), "/input/input"),
            (json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "integration_exec", "input": exec(), "arguments": { "rows": long() } } }), "/input/input"),
            (json!({ "kind": "unknown", "name": "tool_run", "input": { "name": "tool_run", "input": { "name": "integration_exec", "input": exec() } } }), "/input/input/input"),
            (json!({ "kind": "unknown", "name": "tool_run", "input": { "name": "tool_run", "input": { "name": "integration_exec", "args": exec() } } }), "/input/input/args"),
            // Its tool named by `tool`, at either level (Hill-Climb Wave 11B).
            (json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "tool": "integration_exec", "args": exec(), "rows": long() } }), "/input/args"),
            (json!({ "kind": "unknown", "name": "tool_run", "input": { "name": "", "tool": "tool_run", "args": { "tool": "integration_exec", "args": exec() } } }), "/input/args/args"),
        ] {
            let cut = clipped(call);
            let given = cut.pointer(path).unwrap_or_else(|| panic!("{path}: {cut}"));
            assert_eq!((&given["integration"], &given["profile"]), (&json!("gws"), &json!("work")), "{cut}");
            let run = crate::tools::runs(crate::tools::TOOL_RUN, &cut["input"]);
            assert_eq!((run.tool.as_ref(), &run.arguments["integration"]), ("integration_exec", &json!("gws")), "read as it was: {cut}");
        }
        // Sent as text, at either level: cut as the object it is.
        for input in [
            json!({ "name": "integration_exec", "args": exec().to_string() }),
            json!({ "name": "tool_run", "arguments": json!({ "name": "integration_exec", "args": exec().to_string() }).to_string() }),
            json!({ "name": "integration_exec", "input": exec().to_string() }),
            json!({ "name": "tool_run", "input": json!({ "name": "integration_exec", "input": exec().to_string() }).to_string() }),
        ] {
            let cut = clipped(json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": input }));
            let run = crate::tools::runs(crate::tools::TOOL_RUN, &cut["input"]);
            assert_eq!((run.tool.as_ref(), &run.arguments["integration"], &run.arguments["profile"]), ("integration_exec", &json!("gws"), &json!("work")), "{cut}");
        }
        // Another server's call is told by its server; its `call_tool` is no
        // `tool_run`, so what it was given is cut as any other's.
        let cut = clipped(json!({ "kind": "mcp", "server": "gws", "tool": "call_tool", "input": { "name": "search", "args": { "rows": long() } } }));
        assert!(cut["input"]["args"].is_string(), "{cut}");
        // Many other fields never crowd out what names the run.
        let mut crowded = exec();
        for n in 0..2_000 {
            crowded[format!("field_{n:04}")] = json!("zephyrine");
        }
        let cut = clipped(json!({ "kind": "mcp", "server": "pill", "tool": "integration_exec", "input": crowded }));
        assert_eq!((&cut["input"]["integration"], &cut["input"]["profile"]), (&json!("gws"), &json!("work")), "{cut}");
        assert!(cut["input"]["\u{2026}"].as_str().is_some_and(|more| more.ends_with(" more")), "it says it left some out: {cut}");
        // As deep as `tool_run` is read, each level with ids and both keys of
        // arguments beside what it ran: still an object, still named.
        let long_id = "z".repeat(250);
        let mut deep = json!({ "integration": "gws", "profile": "work", "args": long() });
        for name in ["integration_exec", "tool_run", "pill: tool_run"] {
            deep = json!({ "name": name, "integration": long_id, "profile": long_id, "notes": long(), "args": deep, "arguments": { "rows": long(), "integration": long_id } });
        }
        let cut = clipped(json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": deep }));
        let run = crate::tools::runs(crate::tools::TOOL_RUN, &cut["input"]);
        assert_eq!((run.tool.as_ref(), &run.arguments["integration"], &run.arguments["profile"]), ("integration_exec", &json!("gws"), &json!("work")), "{cut}");
        // A call written into the name `tool_run` was given, up to 1 KiB.
        for words in [20, 150, 700] {
            let written = format!("integration_exec\", \"args\": {{\"integration\": \"gws\", \"profile\": \"work\", \"q\": \"{}\"}}", "x".repeat(words));
            let cut = clipped(json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": written, "notes": long(), "rows": long() } }));
            let run = crate::tools::runs(crate::tools::TOOL_RUN, &cut["input"]);
            assert_eq!((run.tool.as_ref(), &run.arguments["integration"], &run.arguments["profile"]), ("integration_exec", &json!("gws"), &json!("work")), "{words}: {cut}");
        }
        // A field its kind of call is not named by is any other field.
        let cut = clip_input(json!({ "kind": "mcp", "server": "gws", "tool": "search", "name": "n".repeat(900), "input": { "rows": long() } }));
        assert!(cut["name"].as_str().is_some_and(|name| name.len() == 900), "{cut}");
        // No call at all: put in words, cut.
        let words = clip_input(json!(vec!["\u{1}\"é".repeat(300); 40]));
        assert!(words.is_string() && words.to_string().len() <= TRACE_INPUT_BYTES, "{}", words.to_string().len());
        // A name past its most is words: cut.
        let titled = clip_input(json!({ "kind": "unknown", "name": "n".repeat(900), "input": { "rows": long() } }));
        assert!(titled["name"].as_str().is_some_and(|name| name.len() <= CALL_NAME_BYTES && name.ends_with('\u{2026}')), "{titled}");
    }

    /// Hill-Climb Wave 11B: a blank `name` beside the `tool` that names a
    /// run is never cut to a `…`, which would be read as its name: neither
    /// one too long to keep, nor a short one its call has no room for.
    #[test]
    fn a_blank_name_is_never_cut_to_one_beside_the_tool_that_names_a_run() {
        let exec = || json!({ "integration": "gws", "profile": "work" });
        // Cut, each level still names its tool by `tool`, as it was sent.
        let named = |call: Value, depth: usize| {
            assert!(call.to_string().len() > TRACE_INPUT_BYTES);
            let cut = clip_input(call);
            assert!(cut.to_string().len() <= TRACE_INPUT_BYTES, "{cut}");
            let mut level = &cut["input"];
            for at in 1..=depth {
                assert_eq!(pill_proto::tool_run::name_key_in(level.as_object().unwrap()), "tool", "{at}: {cut}");
                assert_eq!(level["tool"], if at == depth { "integration_exec" } else { "tool_run" }, "{at}: {cut}");
                level = &level["args"];
            }
            let run = crate::tools::runs(crate::tools::TOOL_RUN, &cut["input"]);
            assert_eq!((run.tool.as_ref(), &run.arguments["integration"], &run.arguments["profile"]), ("integration_exec", &json!("gws"), &json!("work")), "{cut}");
        };
        for kind in [json!({ "kind": "mcp", "server": "pill", "tool": "tool_run" }), json!({ "kind": "unknown", "name": "mcp__pill__tool_run" })] {
            let call = |input: Value| {
                let mut call = kind.clone();
                call["input"] = input;
                call
            };
            // Past what a string is kept of: all there is to cut, and beside
            // more than there is room for.
            let long = " ".repeat(5_000);
            named(call(json!({ "name": long, "tool": "integration_exec", "args": exec() })), 1);
            named(call(json!({ "name": long, "tool": "integration_exec", "args": exec(), "rows": vec!["zephyrine".repeat(20); 40] })), 1);
            named(call(json!({ "name": long, "tool": "tool_run", "args": { "name": long, "tool": "integration_exec", "args": exec() } })), 2);
            // Short, crowded by more and more fields larger than it, so its
            // share is at some point each size there is no room for it at.
            for blank in [4, 12, 40] {
                for fields in 170..420 {
                    let mut given = json!({ "name": " ".repeat(blank), "tool": "integration_exec", "args": exec() });
                    for n in 0..fields {
                        given[format!("field_{n:04}")] = json!("zephyrine".repeat(5));
                    }
                    if fields % 10 == 0 {
                        named(call(json!({ "tool": "tool_run", "args": given.clone() })), 2);
                    }
                    named(call(given), 1);
                }
            }
        }
    }

    #[test]
    fn a_trace_waiting_when_the_node_stops_is_carried_after_it_starts_again() {
        let (mut merge, who, thread) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Survive" } }), 10, &who);
        merge.journal(2, &nested("a1", json!({ "type": "textDelta", "text": "first" })), 20, &who);
        merge.flush_text();
        merge.journal(3, &nested("a1", json!({ "type": "textDelta", "text": " words" })), 30, &who);
        let batch = merge.take().unwrap();
        let state: MergeState = serde_json::from_str(&batch.state).unwrap();
        assert_eq!(state.actions["a1"].trace.pending.len(), 1, "kept with the state");
        let mut again = Merge::new(thread, None, state, HashSet::new());
        again.journal(4, &nested("a1", json!({ "type": "toolCall", "id": "n1", "call": { "kind": "exec", "command": "ls" } })), 40, &who);
        again.flush_text();
        let trace = trace_of(&again.take().unwrap().pieces);
        assert_eq!(trace.iter().map(|item| (item.kind, item.text.as_deref())).collect::<Vec<_>>(), [(SubagentTraceKind::Reply, Some(" words")), (SubagentTraceKind::ToolCall, None)]);
    }

    #[test]
    fn a_subagent_whose_call_returned_at_once_works_runs_ends_and_is_given_more() {
        let (mut merge, who, _) = setup();
        let state_of = |pieces: &[EntryFrame]| match pieces.last().and_then(|p| p.entry.as_ref()) {
            Some(EntryBody::Action { state, .. }) => (*state, pieces.last().unwrap().open),
            other => panic!("{other:?}"),
        };
        // A chip whose call returns at once (Antigravity, Codex, a background agent).
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Chip", "input": { "prompt": "Look into it" } } }), 1, &who);
        merge.journal(2, &json!({ "type": "toolResult", "id": "a1", "isError": false, "output": "started" }), 2, &who);
        merge.take();
        // It thinks and speaks before its first call: working, never done.
        merge.journal(3, &nested("a1", json!({ "type": "textDelta", "text": "Looking" })), 3, &who);
        merge.flush_text();
        let words = merge.take().unwrap();
        assert_eq!(state_of(&words.pieces), (ActionState::Running, true), "it works: Running");
        merge.journal(4, &nested("a1", json!({ "type": "toolCall", "id": "n1", "call": { "kind": "exec", "command": "ls" } })), 4, &who);
        merge.journal(5, &nested("a1", json!({ "type": "done", "status": "completed", "result": "First round" })), 5, &who);
        let first = merge.take().unwrap();
        assert_eq!(state_of(&first.pieces), (ActionState::Done, false), "its end: Done");
        assert!(merge.state().returned.contains_key("a1"), "kept: it may be given more");
        // Given more to do: a steer, the message, a call, and its end again.
        merge.journal(6, &nested("a1", json!({ "type": "steered", "assistantMessageId": "m2" })), 6, &who);
        merge.journal(7, &nested("a1", json!({ "type": "userMessage", "text": "Now check the tests" })), 7, &who);
        merge.flush_text();
        let again = merge.take().unwrap();
        assert_eq!(state_of(&again.pieces), (ActionState::Running, true), "given more: Running again");
        merge.journal(8, &nested("a1", json!({ "type": "toolCall", "id": "n2", "call": { "kind": "exec", "command": "cargo test" } })), 8, &who);
        merge.journal(9, &nested("a1", json!({ "type": "done", "status": "completed", "result": "Second round" })), 9, &who);
        let second = merge.take().unwrap();
        assert_eq!(state_of(&second.pieces), (ActionState::Done, false));
        let run = run_of(second.pieces.last().unwrap()).unwrap();
        assert_eq!((run.steps, run.last.as_deref()), (2, Some("Ran Rust tests")));
        // The whole of both rounds, in order.
        let all: Vec<_> = [words, first, again, second].iter().flat_map(|b| trace_of(&b.pieces)).map(|item| (item.kind, item.text.or(item.call_id))).collect();
        use SubagentTraceKind as K;
        assert_eq!(
            all,
            [
                (K::Reply, Some("Looking".into())),
                (K::ToolCall, Some("n1".into())),
                (K::Done, Some("First round".into())),
                (K::Prompt, Some("Now check the tests".into())),
                (K::ToolCall, Some("n2".into())),
                (K::Done, Some("Second round".into())),
            ]
        );
        // A trailing return or message close alone never says it running again.
        merge.journal(10, &nested("a1", json!({ "type": "toolResult", "id": "n2", "isError": false, "output": "ok" })), 10, &who);
        merge.journal(11, &nested("a1", json!({ "type": "assistantMessageCompleted", "assistantMessageId": "m2" })), 11, &who);
        merge.flush_text();
        let late = merge.take().unwrap();
        assert_eq!(state_of(&late.pieces), (ActionState::Done, false));
        // The turn completes: kept, said ended, and nothing more is said of it.
        merge.journal(12, &json!({ "type": "done", "status": "completed" }), 12, &who);
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["ended:Completed"]);
        assert!(merge.state().returned["a1"].finished);
    }

    #[test]
    fn held_streaming_words_are_carried_at_their_deadline_with_no_further_event() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Write" } }), 10, &who);
        merge.take();
        merge.journal(2, &nested("a1", json!({ "type": "textDelta", "text": "a" })), 20, &who);
        merge.flush_text();
        merge.take();
        assert_eq!(merge.next_trace_flush(), None, "nothing held");
        // Held within its second; nothing else comes.
        merge.journal(3, &nested("a1", json!({ "type": "textDelta", "text": "b" })), 300, &who);
        assert!(!merge.has_progress_waiting());
        assert_eq!(merge.next_trace_flush(), Some(20 + TRACE_STREAM_MS), "the node's cut is armed for its second");
        merge.flush_due_traces(800);
        assert!(!merge.has_progress_waiting(), "not before its second");
        merge.flush_due_traces(20 + TRACE_STREAM_MS);
        assert!(merge.has_progress_waiting());
        merge.flush_text();
        let trace = trace_of(&merge.take().unwrap().pieces);
        assert_eq!(trace.iter().map(|item| item.text.as_deref()).collect::<Vec<_>>(), [Some("b")]);
        assert_eq!(merge.next_trace_flush(), None);
    }

    #[test]
    fn a_journal_read_again_after_a_restart_adds_no_step_twice() {
        let (mut merge, who, thread) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Again" } }), 1, &who);
        let events = [
            json!({ "type": "textDelta", "text": "The parent speaks" }),
            nested("a1", json!({ "type": "textDelta", "text": "child words" })),
            nested("a1", json!({ "type": "reasoningDelta", "text": "child thought" })),
            nested("a1", json!({ "type": "userMessage", "text": "a steer" })),
            nested("a1", json!({ "type": "error", "message": "a hiccup" })),
            nested("a1", json!({ "type": "done", "status": "completed", "result": "done once" })),
        ];
        for (i, event) in events.iter().enumerate() {
            merge.journal(2 + i as u64, event, 2 + i as Millis, &who);
        }
        // Kept with the parent's text still open: the journal is read again from its first word.
        let batch = merge.take().unwrap();
        let state: MergeState = serde_json::from_str(&batch.state).unwrap();
        assert!(state.journal < 7, "read again from the open text ({})", state.journal);
        let mut again = Merge::new(thread, None, state, HashSet::new());
        for (i, event) in events.iter().enumerate() {
            again.journal(2 + i as u64, event, 2 + i as Millis, &who);
        }
        again.journal(8, &json!({ "type": "toolResult", "id": "a1", "isError": false, "output": "ok" }), 8, &who);
        let trace = trace_of(&again.take().unwrap().pieces);
        use SubagentTraceKind as K;
        assert_eq!(
            trace.iter().map(|item| (item.kind, item.text.as_deref())).collect::<Vec<_>>(),
            [(K::Reply, Some("child words")), (K::Thinking, Some("child thought")), (K::Prompt, Some("a steer")), (K::Error, Some("a hiccup")), (K::Done, Some("done once"))]
        );
    }

    #[test]
    fn a_call_or_return_said_again_with_more_updates_its_step() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Grok" } }), 1, &who);
        // A placeholder first, then the call in full, before any piece: one step, changed in place.
        merge.journal(2, &nested("a1", json!({ "type": "toolCall", "id": "n1", "call": { "kind": "unknown", "name": "" } })), 2, &who);
        merge.journal(3, &nested("a1", json!({ "type": "toolCall", "id": "n1", "call": { "kind": "exec", "command": "cargo test" } })), 3, &who);
        // Said again the same: nothing.
        merge.journal(4, &nested("a1", json!({ "type": "toolCall", "id": "n1", "call": { "kind": "exec", "command": "cargo test" } })), 4, &who);
        merge.journal(5, &nested("a1", json!({ "type": "toolResult", "id": "n1", "isError": false, "output": "running" })), 5, &who);
        merge.journal(6, &nested("a1", json!({ "type": "toolResult", "id": "n1", "isError": false, "output": "running\n3 passed" })), 6, &who);
        merge.flush_text();
        let first = trace_of(&merge.take().unwrap().pieces);
        let seen = |trace: &[SubagentTraceItem]| trace.iter().map(|item| (item.kind, item.call_id.clone(), item.label.clone().or(item.text.clone()))).collect::<Vec<_>>();
        use SubagentTraceKind as K;
        assert_eq!(seen(&first), [(K::ToolCall, Some("n1".into()), Some("Ran Rust tests".into())), (K::ToolResult, Some("n1".into()), Some("running\n3 passed".into()))]);
        assert_eq!(first[0].at, 2, "changed in place, where it first stood");
        // Said again with more after a piece carried it: kept anew, for the hub to put together.
        merge.journal(7, &nested("a1", json!({ "type": "toolCall", "id": "n1", "call": { "kind": "exec", "command": "cargo test -p pill-node" } })), 7, &who);
        merge.journal(8, &nested("a1", json!({ "type": "toolResult", "id": "n1", "isError": true, "output": "running\n3 passed\n1 failed" })), 8, &who);
        merge.flush_text();
        let second = trace_of(&merge.take().unwrap().pieces);
        assert_eq!(seen(&second), [(K::ToolCall, Some("n1".into()), Some("Ran pill-node tests".into())), (K::ToolResult, Some("n1".into()), Some("running\n3 passed\n1 failed".into()))]);
        assert!(second[1].is_error);
        // Still one call counted.
        assert_eq!(merge.state().actions["a1"].subagent.as_ref().unwrap().steps, 1);
    }

    #[test]
    fn a_step_of_a_kind_this_node_does_not_know_reads_as_other() {
        let item: SubagentTraceItem = serde_json::from_value(json!({ "kind": "plan_update", "at": 3, "text": "later" })).unwrap();
        assert_eq!(item.kind, SubagentTraceKind::Other);
        let detail: ActionDetail = serde_json::from_value(json!({ "tool": "unknown", "subagent_trace": [{ "kind": "reply", "text": "hi" }, { "kind": "plan_update" }] })).unwrap();
        assert_eq!(detail.subagent_trace.iter().map(|item| item.kind).collect::<Vec<_>>(), [SubagentTraceKind::Reply, SubagentTraceKind::Other]);
        // A state kept by a newer node still reads.
        let kept: SubagentTrace = serde_json::from_value(json!({ "pending": [{ "kind": "plan_update" }], "items": 1 })).unwrap();
        assert_eq!(kept.pending[0].kind, SubagentTraceKind::Other);
    }

    /// The state and openness of the last piece, which must be an action's.
    fn last_action(pieces: &[EntryFrame]) -> (ActionState, bool, u64) {
        match pieces.last().and_then(|p| p.entry.as_ref()) {
            Some(EntryBody::Action { state, .. }) => (*state, pieces.last().unwrap().open, pieces.last().unwrap().block),
            other => panic!("{other:?}"),
        }
    }

    /// A background agent (Claude's `run_in_background`): its call returns at once.
    fn launch_background(merge: &mut Merge, who: &Who, seq: u64, id: &str, name: &str) {
        merge.journal(seq, &json!({ "type": "toolCall", "id": id, "call": { "kind": "unknown", "name": name, "input": { "run_in_background": true } } }), seq as Millis, who);
        merge.journal(seq + 1, &json!({ "type": "toolResult", "id": id, "isError": false, "output": "Async agent launched" }), seq as Millis + 1, who);
    }

    #[test]
    fn a_background_agent_works_on_and_ends_between_turns_on_its_own_card() {
        let (mut merge, who, _) = setup();
        launch_background(&mut merge, &who, 1, "a1", "Agent: Audit");
        merge.journal(3, &nested("a1", json!({ "type": "textDelta", "text": "Looking" })), 3, &who);
        merge.flush_text();
        merge.journal(4, &json!({ "type": "done", "status": "completed" }), 4, &who);
        let first = merge.take().unwrap();
        assert_eq!(kinds(&first.pieces), ["started", "action:Agent: Audit:Running", "action:Agent: Audit:Done", "action:Agent: Audit:Running", "ended:Completed"]);
        let card = first.pieces[1].block;
        assert!(!merge.turn_open());
        assert!(merge.state().returned["a1"].reopened && merge.background_running(), "it works on past the turn's end");

        // Between turns: a step lands on its own card, running, and opens no turn.
        merge.journal(5, &nested("a1", json!({ "type": "toolCall", "id": "n1", "call": { "kind": "exec", "command": "cargo test" } })), 10, &who);
        assert!(merge.has_progress_waiting());
        merge.flush_text();
        let step = merge.take().unwrap();
        assert_eq!(kinds(&step.pieces), ["action:Agent: Audit:Running"]);
        assert_eq!(last_action(&step.pieces), (ActionState::Running, true, card));
        assert!(!step.turn_started && step.turn_ended.is_none() && !merge.turn_open(), "no turn opens");
        assert_eq!(trace_of(&step.pieces).iter().map(|item| item.kind).collect::<Vec<_>>(), [SubagentTraceKind::ToolCall]);

        // Streamed words held back between turns are carried at their second by the node's cut.
        merge.journal(6, &nested("a1", json!({ "type": "textDelta", "text": "a" })), 2_000, &who);
        merge.flush_text();
        merge.take();
        merge.journal(7, &nested("a1", json!({ "type": "textDelta", "text": "b" })), 2_100, &who);
        assert!(!merge.has_progress_waiting());
        assert_eq!(merge.next_trace_flush(), Some(2_000 + TRACE_STREAM_MS), "the cut is armed with no turn open");
        merge.flush_due_traces(2_000 + TRACE_STREAM_MS);
        merge.flush_text();
        let words = merge.take().unwrap();
        assert_eq!(trace_of(&words.pieces).iter().map(|item| item.text.as_deref()).collect::<Vec<_>>(), [Some("b")]);
        assert_eq!(last_action(&words.pieces), (ActionState::Running, true, card));
        assert!(!words.turn_started && !merge.turn_open());

        // It ends between turns: Running → Done on the same card, still no turn.
        merge.journal(8, &nested("a1", json!({ "type": "done", "status": "completed", "result": "All clear" })), 3_500, &who);
        let end = merge.take().unwrap();
        assert_eq!(kinds(&end.pieces), ["action:Agent: Audit:Done"]);
        assert_eq!(last_action(&end.pieces), (ActionState::Done, false, card));
        assert!(!end.turn_started && end.turn_ended.is_none() && !merge.turn_open());
        let done = trace_of(&end.pieces);
        assert_eq!(done.iter().map(|item| (item.kind, item.text.as_deref())).collect::<Vec<_>>(), [(SubagentTraceKind::Done, Some("All clear"))]);
        let kept = &merge.state().returned["a1"];
        assert!(!kept.reopened && kept.finished && !merge.background_running());
        // Settled: only what it shows is kept.
        assert!(kept.seen.is_empty() && kept.trace.called.is_empty() && kept.trace.answered.is_empty());
        assert_eq!((kept.block, kept.subagent.as_ref().map(|run| run.steps)), (card, Some(1)));

        // A trailing return, message close or second end after its end never says it running again.
        merge.journal(9, &nested("a1", json!({ "type": "toolResult", "id": "n1", "isError": false, "output": "ok" })), 3_600, &who);
        merge.journal(10, &nested("a1", json!({ "type": "assistantMessageCompleted" })), 3_700, &who);
        merge.journal(11, &nested("a1", json!({ "type": "done", "status": "completed" })), 3_800, &who);
        merge.flush_text();
        if let Some(late) = merge.take() {
            assert!(late.pieces.iter().all(|p| matches!(&p.entry, Some(EntryBody::Action { state: ActionState::Done, .. })) && !p.open), "{:?}", kinds(&late.pieces));
        }
        assert!(!merge.background_running() && !merge.turn_open());
    }

    #[test]
    fn a_background_agent_carries_on_into_the_next_turn_and_through_a_restart() {
        let (mut merge, who, thread) = setup();
        launch_background(&mut merge, &who, 1, "a1", "Agent: Long job");
        merge.journal(3, &nested("a1", json!({ "type": "toolCall", "id": "n1", "call": { "kind": "exec", "command": "make" } })), 3, &who);
        merge.flush_text();
        merge.journal(4, &json!({ "type": "done", "status": "completed" }), 4, &who);
        let first = merge.take().unwrap();
        let card = first.pieces[1].block;
        // Kept with the state: a node that starts again finds it.
        let state: MergeState = serde_json::from_str(&first.state).unwrap();
        assert!(state.returned["a1"].reopened);
        let mut merge = Merge::new(thread, None, state, HashSet::new());

        // The next turn begins (a warm process: no session start); the agent works on in it.
        merge.journal(5, &json!({ "type": "textDelta", "text": "Meanwhile" }), 5, &who);
        merge.journal(6, &nested("a1", json!({ "type": "toolCall", "id": "n2", "call": { "kind": "exec", "command": "make test" } })), 6, &who);
        merge.flush_text();
        merge.journal(7, &json!({ "type": "assistantMessageCompleted" }), 7, &who);
        let second = merge.take().unwrap();
        assert_eq!(kinds(&second.pieces), ["started", "text:Meanwhile+", "text:", "action:Agent: Long job:Running"]);
        assert_eq!(last_action(&second.pieces), (ActionState::Running, true, card));
        assert_eq!(run_of(second.pieces.last().unwrap()).unwrap().steps, 2, "it counts on from where it was");
        // That turn completes too; the agent still runs, and ends after it.
        merge.journal(8, &json!({ "type": "done", "status": "completed" }), 8, &who);
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["ended:Completed"]);
        assert!(merge.background_running());
        merge.journal(9, &nested("a1", json!({ "type": "done", "status": "completed" })), 9, &who);
        let end = merge.take().unwrap();
        assert_eq!(last_action(&end.pieces), (ActionState::Done, false, card));
        assert!(!end.turn_started);

        // Given more in a later turn (a message sent to it): running again, across turns.
        merge.journal(10, &nested("a1", json!({ "type": "userMessage", "text": "Now the docs" })), 10, &who);
        merge.flush_text();
        let again = merge.take().unwrap();
        assert_eq!(last_action(&again.pieces), (ActionState::Running, true, card));
        assert!(merge.background_running() && !merge.state().returned["a1"].finished);
    }

    #[test]
    fn a_background_agent_never_stays_running_once_nothing_can_end_it() {
        let (mut merge, who, _) = setup();
        // A turn cut or stopped says it ended; kept, a step it still takes says it running again.
        launch_background(&mut merge, &who, 1, "a1", "Agent: Watch");
        merge.journal(3, &nested("a1", json!({ "type": "textDelta", "text": "watching" })), 3, &who);
        merge.flush_text();
        merge.journal(4, &json!({ "type": "done", "status": "interrupted", "error": "stopped" }), 4, &who);
        let stopped = merge.take().unwrap();
        assert_eq!(
            kinds(&stopped.pieces),
            ["started", "action:Agent: Watch:Running", "action:Agent: Watch:Done", "action:Agent: Watch:Running", "action:Agent: Watch:Failed", "ended:Interrupted"]
        );
        assert!(!merge.background_running());
        assert_eq!(merge.state().returned["a1"].ended, Some(ActionState::Failed));
        merge.journal(5, &nested("a1", json!({ "type": "toolCall", "id": "n1", "call": { "kind": "exec", "command": "tail log" } })), 5, &who);
        merge.flush_text();
        let back = merge.take().unwrap();
        assert_eq!(last_action(&back.pieces).0, ActionState::Running);
        assert!(!back.turn_started && merge.background_running());

        // Its process is gone between turns: the node says it ended, and opens no turn.
        assert!(merge.close_background(ActionState::Failed, 6));
        let gone = merge.take().unwrap();
        assert_eq!(kinds(&gone.pieces), ["action:Agent: Watch:Failed"]);
        assert!(!gone.pieces[0].open && !gone.turn_started && gone.turn_ended.is_none() && !merge.turn_open());
        assert!(!merge.background_running());
        assert!(!merge.close_background(ActionState::Failed, 7), "nothing more to close");
        assert!(merge.take().is_none());

        // A new session replaces the process: one still working is said ended and all are let go.
        launch_background(&mut merge, &who, 10, "b1", "Agent: Other");
        merge.journal(12, &nested("b1", json!({ "type": "textDelta", "text": "on it" })), 12, &who);
        merge.flush_text();
        merge.journal(13, &json!({ "type": "done", "status": "completed" }), 13, &who);
        merge.take();
        assert!(merge.background_running());
        merge.journal(14, &json!({ "type": "sessionStarted", "harness": "claude-code", "model": "m" }), 14, &who);
        let fresh = merge.take().unwrap();
        assert_eq!(kinds(&fresh.pieces), ["action:Agent: Other:Failed", "started"]);
        assert!(merge.state().returned.is_empty());
        // Traffic of the old process's agents is nobody's now.
        merge.journal(15, &nested("b1", json!({ "type": "toolCall", "id": "z", "call": { "kind": "exec", "command": "ls" } })), 15, &who);
        merge.flush_text();
        assert!(merge.take().is_none());
    }

    /// NH-3 Review 2b: a handoff leaves the chat a background agent works
    /// in draining and the thread's foreground goes on in a new chat. That
    /// chat's first session (or its turn cut) never says the agent failed:
    /// it works on in the draining process, and is said ended as that
    /// drain ends: done when its work finished, failed when it was lost.
    /// (A new session in the same chat still lets go of its own: see
    /// `a_background_agent_never_stays_running_once_nothing_can_end_it`.)
    #[test]
    fn a_background_agent_of_a_chat_left_draining_outlives_the_new_foregrounds_session() {
        let (mut merge, who, _) = setup();
        launch_background(&mut merge, &who, 1, "a1", "Agent: Audit");
        launch_background(&mut merge, &who, 3, "a2", "Agent: Lint");
        for (seq, id) in [(5, "a1"), (6, "a2")] {
            merge.journal(seq, &nested(id, json!({ "type": "textDelta", "text": "busy" })), seq as Millis, &who);
        }
        merge.flush_text();
        merge.journal(7, &json!({ "type": "done", "status": "completed" }), 7, &who);
        merge.take();
        assert!(merge.state().returned["a1"].reopened && merge.state().returned["a2"].reopened);

        // Handed off: the chat it ran in is left draining, the foreground
        // follows a fresh one.
        merge.rechat_returned("chat-old", true, "chat-new");
        assert!(merge.state().returned.values().all(|action| action.draining_chat.as_deref() == Some("chat-old")));
        merge.journal(20, &json!({ "type": "sessionStarted", "harness": "codex", "model": "m" }), 20, &who);
        let fresh = merge.take().unwrap();
        assert_eq!(kinds(&fresh.pieces), ["started"], "nothing of the draining chat is said failed");
        assert_eq!(merge.state().returned.len(), 2, "both kept");
        // The new foreground's turn is cut: not theirs to end either.
        merge.journal(21, &json!({ "type": "done", "status": "interrupted", "error": "stopped" }), 21, &who);
        merge.take();
        assert!(!merge.close_background(ActionState::Failed, 22), "nothing of the foreground's to close");
        assert!(merge.state().returned.values().all(|action| action.reopened), "still said running");

        // Another chat's drain ending touches neither.
        assert!(!merge.settle_drained("chat-elsewhere", false, ActionState::Failed, 23));
        assert_eq!(merge.state().returned.len(), 2);
        // Their own drain finishing says them done, and lets them go.
        assert!(merge.settle_drained("chat-old", false, ActionState::Done, 24));
        let settled = merge.take().unwrap();
        assert_eq!(kinds(&settled.pieces), ["action:Agent: Audit:Done", "action:Agent: Lint:Done"]);
        assert!(merge.state().returned.is_empty() && !merge.background_running());
    }

    /// NH-4b Review 1 P1-1: marking a draining chat's agents (and taking the
    /// mark back) changes only the list's state, with nothing to say; the
    /// next batch carries it all the same, so the stored state keeps it. A
    /// list rebuilt from that state (the follower of the new chat) never
    /// says them failed on its first session, and lets them go as their
    /// drain ends, the letting go stored too.
    #[test]
    fn a_draining_mark_is_stored_and_outlives_the_list_that_made_it() {
        let (mut merge, who, thread) = setup();
        launch_background(&mut merge, &who, 1, "a1", "Agent: Audit");
        merge.journal(3, &nested("a1", json!({ "type": "textDelta", "text": "busy" })), 3, &who);
        merge.flush_text();
        merge.journal(4, &json!({ "type": "done", "status": "completed" }), 4, &who);
        merge.take();
        assert!(merge.take().is_none(), "nothing more to say");

        // Marked with nothing to say: still a batch, its state carrying it.
        merge.rechat_returned("chat-old", true, "chat-new");
        let batch = merge.take().expect("the mark is stored");
        assert!(batch.pieces.is_empty());
        let stored: MergeState = serde_json::from_str(&batch.state).unwrap();
        assert_eq!(stored.returned["a1"].draining_chat.as_deref(), Some("chat-old"));
        assert!(merge.take().is_none(), "said once");
        // Nothing changed: no batch.
        merge.rechat_returned("chat-x", false, "chat-y");
        assert!(merge.take().is_none(), "a move that marks nothing stores nothing");

        // The new chat's follower, rebuilt from what was stored, its journal
        // read from the new chat's start (`Store::set_thread_chat_at`).
        let mut stored = stored;
        stored.journal = 0;
        let mut next = Merge::new(thread.clone(), None, stored, HashSet::new());
        next.journal(1, &json!({ "type": "sessionStarted", "harness": "codex", "model": "m" }), 10, &who);
        assert_eq!(kinds(&next.take().unwrap().pieces), ["started"], "never said failed");
        assert!(next.state().returned["a1"].reopened);
        assert!(next.settle_drained("chat-old", false, ActionState::Done, 11));
        let settled = next.take().unwrap();
        assert_eq!(kinds(&settled.pieces), ["action:Agent: Audit:Done"]);
        let stored: MergeState = serde_json::from_str(&settled.state).unwrap();
        assert!(stored.returned.is_empty(), "the letting go is stored");

        // Taken back on a switch back to that chat: stored too.
        let mut back = Merge::new(thread, None, MergeState::default(), HashSet::new());
        launch_background(&mut back, &who, 1, "b1", "Agent: Lint");
        back.take();
        back.rechat_returned("chat-b", true, "chat-c");
        back.take();
        back.rechat_returned("chat-c", false, "chat-b");
        let stored: MergeState = serde_json::from_str(&back.take().expect("the unmark is stored").state).unwrap();
        assert_eq!(stored.returned["b1"].draining_chat, None);
    }

    /// NH-3 Review 2b: what a lost drain kept running is said failed; a
    /// draining chat taken up again as the foreground keeps its agents as
    /// the foreground's own; and a drain that ended before the list moved
    /// on to the new chat still says the agents it followed ended.
    #[test]
    fn a_draining_chats_agents_are_settled_by_how_its_drain_ends() {
        let (mut merge, who, _) = setup();
        launch_background(&mut merge, &who, 1, "a1", "Agent: Audit");
        merge.journal(3, &nested("a1", json!({ "type": "textDelta", "text": "busy" })), 3, &who);
        merge.flush_text();
        merge.journal(4, &json!({ "type": "done", "status": "completed" }), 4, &who);
        merge.take();

        // Lost: said failed.
        merge.rechat_returned("chat-old", true, "chat-new");
        assert!(merge.settle_drained("chat-old", false, ActionState::Failed, 5));
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["action:Agent: Audit:Failed"]);
        assert!(merge.state().returned.is_empty());

        // Left draining, then taken up again: the foreground's own once more,
        // so its next session lets it go as ever.
        launch_background(&mut merge, &who, 10, "b1", "Agent: Lint");
        merge.journal(12, &nested("b1", json!({ "type": "textDelta", "text": "busy" })), 12, &who);
        merge.flush_text();
        merge.journal(13, &json!({ "type": "done", "status": "completed" }), 13, &who);
        merge.take();
        merge.rechat_returned("chat-b", true, "chat-c");
        assert_eq!(merge.state().returned["b1"].draining_chat.as_deref(), Some("chat-b"));
        merge.rechat_returned("chat-c", false, "chat-b");
        assert_eq!(merge.state().returned["b1"].draining_chat, None, "taken up again: the foreground's");
        // A foreground left without draining marks nothing.
        merge.rechat_returned("chat-b", false, "chat-d");
        assert_eq!(merge.state().returned["b1"].draining_chat, None);

        // Its drain ended while the list still followed that chat: every
        // call it keeps is that chat's.
        assert!(merge.settle_drained("chat-b", true, ActionState::Done, 14));
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["action:Agent: Lint:Done"]);
        assert!(merge.state().returned.is_empty());
    }

    #[test]
    fn past_so_many_returned_calls_the_oldest_ended_goes_first_and_a_running_one_last() {
        let (mut merge, who, _) = setup();
        let mut seq = 1;
        // a0 works on (running), a1 is never heard from, the rest end on their own before returning.
        launch_background(&mut merge, &who, seq, "a0", "Agent: Running");
        merge.journal(seq + 2, &nested("a0", json!({ "type": "textDelta", "text": "busy" })), seq as Millis + 2, &who);
        seq += 3;
        launch_background(&mut merge, &who, seq, "a1", "Agent: Quiet");
        seq += 2;
        for n in 2..MAX_RETURNED_SUBAGENTS {
            let id = format!("a{n}");
            merge.journal(seq, &json!({ "type": "toolCall", "id": id, "call": { "kind": "unknown", "name": "Agent: Done" } }), seq as Millis, &who);
            merge.journal(seq + 1, &nested(&id, json!({ "type": "done", "status": "completed" })), seq as Millis + 1, &who);
            merge.journal(seq + 2, &json!({ "type": "toolResult", "id": id, "isError": false }), seq as Millis + 2, &who);
            seq += 3;
        }
        assert_eq!(merge.state().returned.len(), MAX_RETURNED_SUBAGENTS);
        assert!(merge.state().returned["a2"].finished);
        merge.take();
        // One more: the oldest that ended goes, quietly.
        launch_background(&mut merge, &who, seq, "b0", "Agent: New");
        let returned = &merge.state().returned;
        assert_eq!(returned.len(), MAX_RETURNED_SUBAGENTS);
        assert!(!returned.contains_key("a2") && returned.contains_key("a3") && returned.contains_key("a0") && returned.contains_key("a1"));
        assert!(kinds(&merge.take().unwrap().pieces).iter().all(|kind| kind.starts_with("action:Agent: New")));

        // Only running ones left: the oldest is said ended as its call did, and let go.
        let (mut merge, who, _) = setup();
        let mut seq = 1;
        for n in 0..=MAX_RETURNED_SUBAGENTS {
            let id = format!("r{n:02}");
            launch_background(&mut merge, &who, seq, &id, &format!("Agent: {id}"));
            merge.journal(seq + 2, &nested(&id, json!({ "type": "textDelta", "text": "busy" })), seq as Millis + 2, &who);
            merge.flush_text();
            seq += 3;
        }
        assert_eq!(merge.state().returned.len(), MAX_RETURNED_SUBAGENTS);
        assert!(!merge.state().returned.contains_key("r00") && merge.state().returned.contains_key("r01"));
        let said: Vec<String> = kinds(&merge.take().unwrap().pieces).into_iter().filter(|kind| kind.starts_with("action:Agent: r00")).collect();
        assert_eq!(said.last().map(String::as_str), Some("action:Agent: r00:Done"), "never left running: {said:?}");
    }

    #[test]
    fn a_wrapped_spawn_with_no_id_of_its_own_never_ends_its_parent_in_the_trace() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Root" } }), 1, &who);
        // Wrapped once more, with no parentToolUseId: kept in the tree with no id, its steps tagged with the top.
        let orphan = |event: Value| nested("a1", json!({ "type": "subagent", "event": event }));
        merge.journal(2, &orphan(json!({ "type": "toolCall", "id": "x1", "call": { "kind": "exec", "command": "ls" } })), 2, &who);
        merge.journal(3, &orphan(json!({ "type": "done", "status": "completed", "result": "orphan done" })), 3, &who);
        merge.flush_text();
        let live = merge.take().unwrap();
        let trace = trace_of(&live.pieces);
        assert_eq!(trace.iter().map(|item| (item.kind, item.subagent_id.as_deref())).collect::<Vec<_>>(), [(SubagentTraceKind::ToolCall, None)], "no done row partway through the parent's timeline");
        let run = run_of(live.pieces.last().unwrap()).unwrap();
        assert_eq!((run.children.len(), run.children[0].id.as_deref(), run.children[0].state), (1, None, Some(ActionState::Done)), "the tree still marks it");
        assert!(merge.state().actions.contains_key("a1"), "the call works on");
        // The top's own end is its end, in the trace too.
        merge.journal(4, &nested("a1", json!({ "type": "done", "status": "completed", "result": "root done" })), 4, &who);
        merge.journal(5, &json!({ "type": "toolResult", "id": "a1", "isError": false }), 5, &who);
        let end = trace_of(&merge.take().unwrap().pieces);
        assert_eq!(end.iter().map(|item| (item.kind, item.subagent_id.as_deref(), item.text.as_deref())).collect::<Vec<_>>(), [(SubagentTraceKind::Done, None, Some("root done"))]);
    }

    #[test]
    fn a_step_changed_in_place_never_takes_the_trace_past_its_bytes() {
        let item = |kind: SubagentTraceKind, call: Option<&str>, text: String| SubagentTraceItem {
            subagent_id: None,
            at: 1,
            kind,
            call_id: call.map(str::to_owned),
            label: None,
            tool: None,
            text: Some(text),
            input: None,
            is_error: false,
            status: None,
            category: None,
            visibility: None,
            integration: None,
        };
        let mut trace = SubagentTrace::default();
        assert!(trace.keyed(Some("a1/n1"), item(SubagentTraceKind::ToolResult, Some("n1"), "a".into())));
        // Filled to within a few hundred bytes of the cap.
        for _ in 0..31 {
            assert!(trace.add(item(SubagentTraceKind::Reply, None, "x".repeat(TRACE_TEXT_BYTES))));
        }
        assert!(trace.add(item(SubagentTraceKind::Reply, None, "y".repeat(16_000))));
        let room = MAX_TRACE_BYTES - trace.bytes;
        assert!(room > 300 && room < 1_000, "{room}");
        assert!(!trace.truncated);
        // Said again with more that fits: changed in place.
        assert!(trace.keyed(Some("a1/n1"), item(SubagentTraceKind::ToolResult, Some("n1"), "b".repeat(300))));
        assert_eq!(trace.pending[0].text.as_ref().map(String::len), Some(300));
        assert!(trace.bytes <= MAX_TRACE_BYTES && !trace.truncated);
        // Said again with more than there is room for: left as it was, and the trace stops short.
        let before = (trace.bytes, trace.pending[0].clone(), trace.answered["a1/n1"]);
        assert!(trace.keyed(Some("a1/n1"), item(SubagentTraceKind::ToolResult, Some("n1"), "c".repeat(TRACE_TEXT_BYTES))), "the stop short is carried");
        assert!(trace.bytes <= MAX_TRACE_BYTES, "{} > {MAX_TRACE_BYTES}", trace.bytes);
        assert_eq!((trace.bytes, trace.pending[0].clone(), trace.answered["a1/n1"]), before, "the step kept is not changed");
        assert!(trace.truncated);
        // A smaller change still lands in place.
        assert!(trace.keyed(Some("a1/n1"), item(SubagentTraceKind::ToolResult, Some("n1"), "d".repeat(10))));
        assert_eq!(trace.pending[0].text.as_deref(), Some("dddddddddd"));
        assert!(trace.bytes <= MAX_TRACE_BYTES);
        // An end kept past the cap takes the trace over it: a change that says less still lands, one that says more never.
        assert!(trace.add(item(SubagentTraceKind::Done, None, "e".repeat(TRACE_TEXT_BYTES))));
        let over = trace.bytes;
        assert!(over > MAX_TRACE_BYTES);
        assert!(trace.keyed(Some("a1/n1"), item(SubagentTraceKind::ToolResult, Some("n1"), "f".repeat(5))));
        assert_eq!((trace.pending[0].text.as_deref(), trace.bytes), (Some("fffff"), over - 5));
        trace.keyed(Some("a1/n1"), item(SubagentTraceKind::ToolResult, Some("n1"), "g".repeat(20)));
        assert_eq!((trace.pending[0].text.as_deref(), trace.bytes), (Some("fffff"), over - 5), "growing is refused");
    }

    #[test]
    fn a_failed_or_stopped_turn_leaves_a_live_background_agent_running_and_a_cut_one_closes_it() {
        let (mut merge, who, _) = setup();
        launch_background(&mut merge, &who, 1, "a1", "Agent: Long");
        merge.journal(3, &nested("a1", json!({ "type": "textDelta", "text": "working" })), 3, &who);
        merge.flush_text();
        merge.journal(4, &json!({ "type": "done", "status": "completed" }), 4, &who);
        merge.take();
        assert!(merge.background_running());
        // The next turn fails with an ordinary error: its process, and the agent, live on.
        merge.journal(5, &json!({ "type": "textDelta", "text": "Trying" }), 5, &who);
        merge.journal(6, &json!({ "type": "done", "status": "failed", "error": "overloaded" }), 6, &who);
        assert_eq!(kinds(&merge.take().unwrap().pieces), ["started", "text:Trying", "ended:Failed"]);
        assert!(merge.background_running() && merge.state().returned["a1"].reopened, "still running");
        // A turn the member stops: the same.
        merge.journal(7, &json!({ "type": "textDelta", "text": "Again" }), 7, &who);
        who.stop.store(true, std::sync::atomic::Ordering::Release);
        merge.journal(8, &json!({ "type": "done", "status": "interrupted" }), 8, &who);
        let stopped = merge.take().unwrap();
        assert_eq!(stopped.turn_end, Some(TurnEnd::Stopped));
        assert_eq!(kinds(&stopped.pieces), ["started", "text:Again", "ended:Interrupted"]);
        assert!(merge.background_running());
        // Its next step still lands on its card, running.
        merge.journal(9, &nested("a1", json!({ "type": "toolCall", "id": "n1", "call": { "kind": "exec", "command": "cargo test" } })), 9, &who);
        merge.flush_text();
        assert_eq!(last_action(&merge.take().unwrap().pieces).0, ActionState::Running);
        // A cut turn (its process gone): said ended now.
        merge.journal(10, &json!({ "type": "textDelta", "text": "Once more" }), 10, &who);
        merge.journal(11, &json!({ "type": "done", "status": "interrupted" }), 11, &who);
        let cut = merge.take().unwrap();
        assert_eq!(cut.turn_end, Some(TurnEnd::Cut));
        assert_eq!(kinds(&cut.pieces), ["started", "text:Once more", "action:Agent: Long:Failed", "ended:Interrupted"]);
        assert!(!merge.background_running());
        assert_eq!(merge.state().returned["a1"].ended, Some(ActionState::Failed));
    }

    #[test]
    fn thirty_two_kept_finished_calls_keep_the_state_small() {
        let (mut merge, who, _) = setup();
        let mut seq = 1;
        let mut step = |merge: &mut Merge, event: Value| {
            merge.journal(seq, &event, seq as Millis, &who);
            seq += 1;
        };
        for n in 0..MAX_RETURNED_SUBAGENTS {
            let id = format!("toolu_agent_{n:04}_0123456789abcdef");
            step(&mut merge, json!({ "type": "toolCall", "id": id, "call": { "kind": "unknown", "name": format!("Agent: Explore part {n}"), "input": { "description": format!("Explore part {n}") } } }));
            for k in 0..40 {
                let call = format!("toolu_{n:04}_{k:04}_0123456789abcdefghijklmnop");
                step(&mut merge, nested(&id, json!({ "type": "toolCall", "id": call, "call": { "kind": "readFile", "path": format!("src/some/long/path/to/module_{k}/file.rs") } })));
                step(&mut merge, nested(&id, json!({ "type": "toolResult", "id": call, "isError": false, "output": "fn main() {}" })));
            }
            step(&mut merge, nested(&id, json!({ "type": "done", "status": "completed", "result": "Found it" })));
            step(&mut merge, json!({ "type": "toolResult", "id": id, "isError": false, "output": "Found it" }));
        }
        step(&mut merge, json!({ "type": "done", "status": "completed" }));
        merge.take();
        let returned = &merge.state().returned;
        assert_eq!(returned.len(), MAX_RETURNED_SUBAGENTS);
        assert!(returned.values().all(|action| action.seen.is_empty() && action.folded.is_empty() && action.trace.called.is_empty() && action.trace.answered.is_empty()));
        let json = serde_json::to_string(merge.state()).unwrap();
        assert!(json.len() < 32 * 1024, "the state written with every batch is {} bytes", json.len());
        // What a later step needs stays.
        let first = &returned["toolu_agent_0000_0123456789abcdef"];
        assert!(first.finished && first.ended == Some(ActionState::Done) && first.trace.items == 81 && first.trace.traced_to > 0);
        assert_eq!(first.subagent.as_ref().map(|run| run.steps), Some(40));
    }

    #[test]
    fn a_long_running_subagent_remembers_only_so_many_calls() {
        let (mut merge, who, _) = setup();
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Forever" } }), 1, &who);
        let calls = MAX_SEEN_IDS as u64 + 100;
        for k in 0..calls {
            merge.journal(2 + k, &nested("a1", json!({ "type": "toolCall", "id": format!("n{k}"), "call": { "kind": "exec", "command": "ls" } })), 2, &who);
        }
        let action = &merge.state().actions["a1"];
        assert_eq!(action.seen.len(), MAX_SEEN_IDS);
        assert!(!action.seen.contains(&"a1/n0".to_owned()) && action.seen.contains(&format!("a1/n{}", calls - 1)), "the oldest go first");
        assert_eq!(action.subagent.as_ref().unwrap().steps, calls as u32, "each counted once");
        // One still remembered, said again, counts once.
        merge.journal(2 + calls, &nested("a1", json!({ "type": "toolCall", "id": format!("n{}", calls - 1), "call": { "kind": "exec", "command": "ls" } })), 3, &who);
        assert_eq!(merge.state().actions["a1"].subagent.as_ref().unwrap().steps, calls as u32);
    }

    #[test]
    fn a_running_call_let_go_past_the_cap_carries_its_waiting_trace_first() {
        let (mut merge, who, _) = setup();
        launch_background(&mut merge, &who, 1, "r00", "Agent: r00");
        merge.journal(3, &nested("r00", json!({ "type": "textDelta", "text": "first" })), 3, &who);
        merge.flush_text();
        // Within its second: held, waiting for the node's cut.
        merge.journal(4, &nested("r00", json!({ "type": "textDelta", "text": "held words" })), 4, &who);
        assert!(!merge.has_progress_waiting() && merge.state().returned["r00"].trace.due());
        merge.take();
        let mut seq = 5;
        for n in 1..=MAX_RETURNED_SUBAGENTS {
            let id = format!("r{n:02}");
            launch_background(&mut merge, &who, seq, &id, &format!("Agent: {id}"));
            merge.journal(seq + 2, &nested(&id, json!({ "type": "textDelta", "text": "busy" })), seq as Millis + 2, &who);
            merge.flush_text();
            seq += 3;
        }
        assert!(!merge.state().returned.contains_key("r00"));
        let batch = merge.take().unwrap();
        let gone: Vec<&EntryFrame> = batch.pieces.iter().filter(|p| matches!(&p.entry, Some(EntryBody::Action { label, .. }) if label == "Agent: r00")).collect();
        let [gone] = gone.as_slice() else { panic!("said once as it goes: {:?}", kinds(&batch.pieces)) };
        assert!(matches!(&gone.entry, Some(EntryBody::Action { state: ActionState::Done, .. })) && !gone.open, "never left running");
        let carried: Vec<_> = gone.detail.as_ref().unwrap().subagent_trace.iter().map(|item| item.text.as_deref()).collect();
        assert_eq!(carried, [Some("held words")], "what waited is carried before it goes");
    }

    #[test]
    fn a_new_session_carries_the_waiting_trace_of_a_call_that_is_not_running() {
        let (mut merge, who, _) = setup();
        // An agent its call waited for: it ends, then its call returns.
        merge.journal(1, &json!({ "type": "toolCall", "id": "a1", "call": { "kind": "unknown", "name": "Agent: Sync" } }), 1, &who);
        merge.journal(2, &nested("a1", json!({ "type": "done", "status": "completed", "result": "All done" })), 2, &who);
        merge.journal(3, &json!({ "type": "toolResult", "id": "a1", "isError": false }), 3, &who);
        merge.journal(4, &json!({ "type": "done", "status": "completed" }), 4, &who);
        merge.take();
        assert!(merge.state().returned["a1"].finished && !merge.background_running());
        // A late return of one of its calls, not yet said when a new session starts.
        merge.journal(5, &nested("a1", json!({ "type": "toolResult", "id": "n1", "isError": false, "output": "late output" })), 5, &who);
        assert!(merge.has_progress_waiting());
        merge.journal(6, &json!({ "type": "sessionStarted", "harness": "claude-code", "model": "m" }), 6, &who);
        let batch = merge.take().unwrap();
        assert_eq!(kinds(&batch.pieces), ["action:Agent: Sync:Done", "started"]);
        let trace = trace_of(&batch.pieces);
        assert_eq!(trace.iter().map(|item| (item.kind, item.text.as_deref())).collect::<Vec<_>>(), [(SubagentTraceKind::ToolResult, Some("late output"))]);
        assert!(merge.state().returned.is_empty());
    }
}
