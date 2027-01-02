//! The rows of threads, wakes, routines and runs, and what is recalled.

use super::*;

// ------------------------------------------------------------------- thread

/// The account a thread's model requests go through.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoundAccount {
    /// The account, by name.
    pub name: String,
    pub since: Millis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ThreadState {
    Running,
    Warm,
    Asleep,
    Queued,
    Parked,
    Archived,
}

impl ThreadState {
    pub fn as_str(&self) -> &'static str {
        match self {
            ThreadState::Running => "running",
            ThreadState::Warm => "warm",
            ThreadState::Asleep => "asleep",
            ThreadState::Queued => "queued",
            ThreadState::Parked => "parked",
            ThreadState::Archived => "archived",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ThreadOrigin {
    Member {
        member: MemberId,
    },
    /// A discussion the hub opened for Hive, named by what happened, when
    /// the work had no discussion to come from.
    Hub {
        why: String,
        /// A one-shot thread the hub opened for itself (a Hive check-in to
        /// place ready work): never listed with the project's discussions,
        /// never an outcome's keeper, archived once its turn ends cleanly.
        /// A board watch for good (no `once`, no `until_closed`), a board
        /// schedule repeating for good (`every`, no `until`, no
        /// `times_left`) or a live routine turning in it that keeps it past
        /// a completed or failed turn shows it (false, `scope` cleared): a
        /// discussion with Hive from then on.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[schemars(skip)]
        hidden: bool,
        /// What a hidden worker reacts to: one item, one outcome, or the
        /// project as a whole (its periodic check-in). At most one live
        /// hidden worker per scope; distinct scopes run side by side. None
        /// on a thread opened before scopes, read as the project's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(skip)]
        scope: Option<ReactionScope>,
    },
    Channel {
        channel: String,
        contact: ContactId,
    },
    Routine {
        routine: RoutineId,
        /// The member talks in it: a routine's one kept thread, or a project's discussion with
        /// Hive. A routine's thread is still never listed with the member's.
        ///
        /// The member talks in it (it takes messages): the one thread a
        /// routine keeps, or a project's discussion with Hive. A fresh Home
        /// thread each run does not. Whatever it says, a routine's thread
        /// is never listed with the member's threads or a project's
        /// discussions: it is read from the routine (Latest and History).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        listed: bool,
    },
    Thread {
        thread: ThreadId,
    },
    Import {
        from: String,
    },
    /// Started by a Sidebar Page (a View) while a member viewed it ("via
    /// view"): no member's own, and no member it speaks for (schema 11).
    Page {
        page: SidebarPageId,
    },
}

/// The title and `why` of a check-in the hub opens with a project's Hive.
pub const HIVE_CHECK_IN: &str = "Hive check-in";

impl ThreadOrigin {
    /// A one-shot thread the hub opened for itself, hidden from the member.
    pub fn is_hidden_hub(&self) -> bool {
        matches!(self, ThreadOrigin::Hub { hidden: true, .. })
    }

    /// A worker the hub started on one item itself (hub-direct dispatch):
    /// shown, in that item's role, and never a discussion nor a Hive worker.
    pub fn is_dispatched_worker(&self) -> bool {
        matches!(self, ThreadOrigin::Hub { hidden: false, scope: Some(ReactionScope::Item { .. }), .. })
    }

    /// The scope a hub-opened thread reacts to, as recorded: `None` for
    /// any other origin, and for a hub thread opened before scopes.
    pub fn hub_scope(&self) -> Option<&ReactionScope> {
        match self {
            ThreadOrigin::Hub { scope, .. } => scope.as_ref(),
            _ => None,
        }
    }
}

/// What a hidden Hive worker the hub opens reacts to. Events on one item
/// or one outcome fold into that scope's worker; events on distinct items
/// and outcomes get workers of their own, side by side. The project's
/// periodic check-in (and work no single item or outcome names) is the
/// project's scope.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReactionScope {
    Item { item: ItemId },
    Outcome { outcome: OutcomeId },
    Project { project: ProjectId },
}

/// Who gave a thread its title.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NamedBy {
    /// From its first message, or not yet.
    #[default]
    Auto,
    Member,
    Hive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ParentAs {
    /// Works for its parent.
    Helper,
    /// Takes over from its parent.
    Handoff,
    /// A member forked this thread from its parent (`thread.fork`): a
    /// thread of its own that began with a copy of the parent's
    /// conversation. Never a helper ([`helper_parent`] is None for it: it is
    /// listed and walked for read-only roles as any thread of its own is),
    /// and never a handoff. Its source never waits on it, and its end is
    /// told to nobody ([`waited_parent_of`] is None for it). Only
    /// `thread.fork` makes one: no caller names it in `thread.create`, so
    /// no tool's schema offers it.
    #[schemars(skip)]
    Fork,
}

/// How a parent is woken by its helpers.
///
/// As `thread.wait_helpers` and `hub.helper_wanted`'s `wait_mode` set it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HelperWaitMode {
    /// Wake the parent incrementally as each waited helper finishes or fails (default).
    #[default]
    Each,
    /// Wait until every helper in `waits_on_helpers` has finished or been cancelled.
    All,
    /// Wake on the first to settle; the rest are let go.
    Any,
}

impl HelperWaitMode {
    pub fn is_default(&self) -> bool {
        matches!(self, Self::Each)
    }
}

/// The most turns a parent keeps of those it was told ended
/// ([`Thread::helper_turns_told`]).
pub const HELPER_TURNS_TOLD_MOST: usize = 64;

/// The most blocks a parent keeps of those it was told
/// ([`Thread::helper_blocks_told`]).
pub const HELPER_BLOCKS_TOLD_MOST: usize = 64;

impl Thread {
    /// At rest with nothing of its own row that will run it: no turn,
    /// nothing queued, not archived, not snoozed, not waiting on helpers or a
    /// peer, and no background work of its harness. What other rows may
    /// still wake it (an ask, a wake, a job, a board watch or schedule) is
    /// the record's to read. The hub's orphaned-claim watchdog's rule: a
    /// snoozed thread's claim is left be.
    pub fn rests(&self, now: Millis) -> bool {
        self.rests_for_join() && self.snoozed_until.is_none_or(|until| until <= now)
    }

    /// At rest as [`Thread::rests`] says, a snooze aside: the record's join
    /// on a thread its parent waits on. A snooze only keeps a thread out of
    /// sight and from being nudged; it never runs it again, so a finished
    /// thread that is snoozed is settled, and its parent is told.
    pub fn rests_for_join(&self) -> bool {
        matches!(self.state, ThreadState::Warm | ThreadState::Asleep)
            && self.turn.is_none()
            && self.queued.is_empty()
            && self.waits_on_helpers.is_empty()
            && !self.helper_wait_indefinite
            && self.waiting_on.is_none()
            && !self.holds_work
    }
}

/// The most changed files a settlement report keeps ([`SettlementFacts`]).
pub const SETTLEMENT_FILES_MOST: usize = 20;
/// The most closed items and deliverables a settlement report keeps.
pub const SETTLEMENT_ROWS_MOST: usize = 20;

/// What a delegated thread's turn verifiably left behind, observed at run
/// time rather than said by the thread: the files its turn changed (from
/// its transcript), the items it closed and the deliverables it made, for
/// any project (writing, research, ops or code). `git` is additive: only
/// when its working folder is a local Git repository, and never an error
/// when it is not.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SettlementFacts {
    /// The turn the facts are of. A report only uses facts of the last turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<TurnId>,
    /// Files its turn changed, at most [`SETTLEMENT_FILES_MOST`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed_files: Vec<String>,
    /// Changed files past the cap, counted.
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub more_files: usize,
    /// Items it closed, at most [`SETTLEMENT_ROWS_MOST`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub closed_items: Vec<ItemId>,
    /// Deliverables made in or for it, by name, at most [`SETTLEMENT_ROWS_MOST`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deliverables: Vec<String>,
    /// Its working folder's Git state, when it is a local Git repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git: Option<GitSettlementFacts>,
}

fn is_zero_usize(n: &usize) -> bool {
    *n == 0
}

/// A working folder's Git state as observed when a turn settled.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GitSettlementFacts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_sha: Option<String>,
    /// Tracked files with uncommitted changes, or untracked files, exist.
    #[serde(default)]
    pub dirty: bool,
    #[serde(default)]
    pub untracked_count: usize,
}

impl SettlementFacts {
    /// Whether it says nothing.
    pub fn is_empty(&self) -> bool {
        self.changed_files.is_empty() && self.more_files == 0 && self.closed_items.is_empty() && self.deliverables.is_empty() && self.git.is_none()
    }

    /// The compact lines a parent is told, none when there is nothing:
    /// what changed, closed and was made, the Git state, and a warning
    /// when uncommitted edits are there.
    pub fn summary(&self) -> Option<String> {
        if self.is_empty() {
            return None;
        }
        let mut parts: Vec<String> = Vec::new();
        if !self.changed_files.is_empty() || self.more_files > 0 {
            let mut files = self.changed_files.join(", ");
            if self.more_files > 0 {
                files.push_str(&format!(" (+{} more)", self.more_files));
            }
            parts.push(format!("changed_files=[{files}]"));
        }
        if !self.closed_items.is_empty() {
            let items: Vec<&str> = self.closed_items.iter().map(|id| id.as_str()).collect();
            parts.push(format!("closed_items=[{}]", items.join(", ")));
        }
        if !self.deliverables.is_empty() {
            parts.push(format!("deliverables=[{}]", self.deliverables.join(", ")));
        }
        if let Some(git) = &self.git {
            parts.push(format!(
                "git: branch={}, head={}, dirty={}, untracked={}",
                git.branch.as_deref().unwrap_or("?"),
                git.head_sha.as_deref().unwrap_or("?"),
                git.dirty,
                git.untracked_count
            ));
        }
        let mut out = format!("Verified settlement: {}.", parts.join("; "));
        if let Some(git) = self.git.as_ref().filter(|git| git.dirty) {
            out.push_str(&format!(
                " Warning: working folder has uncommitted changes (branch={}, dirty=true, untracked={}).",
                git.branch.as_deref().unwrap_or("?"),
                git.untracked_count
            ));
        }
        Some(out)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadParent {
    pub thread: ThreadId,
    #[serde(rename = "as")]
    pub parent_as: ParentAs,
}

/// How far up its helper parents a thread's read-only role is looked for
/// ([`reads_only_through_helpers`]).
pub const HELPER_WALK_LIMIT: usize = 16;

/// Whether a thread only reads: its role does, or it helps (as
/// [`ParentAs::Helper`]) a thread that does, up to [`HELPER_WALK_LIMIT`]
/// threads up. A chain that still goes on past that reads as read-only
/// (fail closed), so a reader's helper is never let edit for nesting deep.
/// `look` gives a thread's role (whether it only reads) and its helper
/// parent, if it has one; None for a thread not found, which ends the walk.
/// The hub's (`runner::reads_only_of`) and the record's
/// (`reduce::ask::reads_only`) one rule.
pub fn reads_only_through_helpers<E>(thread: &ThreadId, mut look: impl FnMut(&ThreadId) -> Result<Option<(bool, Option<ThreadId>)>, E>) -> Result<bool, E> {
    let mut at = Some(thread.clone());
    for _ in 0..HELPER_WALK_LIMIT {
        let Some(id) = at.take() else { return Ok(false) };
        let Some((role_reads_only, helps)) = look(&id)? else { return Ok(false) };
        if role_reads_only {
            return Ok(true);
        }
        at = helps;
    }
    Ok(at.is_some())
}

/// The thread a helper helps: its parent when it is one's helper, never a
/// thread it was handed off from.
pub fn helper_parent(parent: Option<&ThreadParent>) -> Option<ThreadId> {
    parent.filter(|parent| parent.parent_as == ParentAs::Helper).map(|parent| parent.thread.clone())
}

/// The thread a thread's end is told to, and whether it is that thread's
/// helper: its parent (a helper's, or the thread it was handed off from),
/// else the thread that started it (`ThreadOrigin::Thread`, a thread
/// delegated with `thread.create`). None for a fork (`thread.fork`), a
/// thread of its own whose source never waits on it, and for a thread
/// nothing started. The one rule the record's joins and the hub's
/// delegation share.
pub fn waited_parent_of(thread: &Thread) -> Option<(&ThreadId, bool)> {
    if let Some(under) = &thread.parent {
        if under.parent_as == ParentAs::Fork {
            return None;
        }
        return Some((&under.thread, under.parent_as == ParentAs::Helper));
    }
    match &thread.origin {
        ThreadOrigin::Thread { thread } => Some((thread, false)),
        _ => None,
    }
}

/// A message waiting to be sent to a thread.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct QueuedMessage {
    /// Unique within the thread.
    pub id: String,
    pub text: String,
    pub by: Actor,
    pub at: Millis,
    /// The channel it came in on, by the channel's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
    /// The provider's id for it on that channel, where the line gave one:
    /// what a read receipt or a reaction is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_id: Option<String>,
    /// Who sent it on that channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_from: Option<ChannelAddress>,
    /// The name the line showed for who sent it, as the provider gave it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_from_name: Option<String>,
    /// It came in a group by SMS, where anyone can write in someone's name:
    /// `via_from` is what it said, never proof of who sent it, so it is
    /// never told or kept as the owner's or a contact's.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub via_unproven: bool,
    /// The group it came in on there, by the provider's key: none for a
    /// 1:1 message. What is said back about it goes to the group, never
    /// to its sender alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_group: Option<String>,
    /// What came in on that channel: a message, or a reaction or an edit
    /// (which wakes a turn but is never read or answered with typing).
    #[serde(default, skip_serializing_if = "crate::assistant::InboundEvent::is_message")]
    pub via_event: crate::assistant::InboundEvent,
    /// Files it came with, stored on the thread's place. Each turn routes
    /// them by what its model takes (`route_attachment`): natively, or as
    /// a descriptor with a path and no bytes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<crate::assistant::AttachmentMeta>,
    /// The roles, models or projects it tags, as the record checked them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<crate::mention::TurnMention>,
    /// The provider's id of the message it answers on that channel (a
    /// swipe-reply, or a tap on a button under it), for a single message.
    /// None once `via_parts` holds it: each part says its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_reply_to: Option<String>,
    /// A bounded preview of what `via_reply_to` said ([`preview_of`]), as
    /// the record remembered it or the line quoted it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_reply_to_text: Option<String>,
    /// Two or more messages from one sender on one line joined into this
    /// one, each with its own id, what it answers and a short preview of
    /// its words, oldest first: `text` stays their words whole, and the
    /// turn is told each one apart. Empty for a single message. The newest
    /// [`VIA_PARTS_MOST`] at most.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub via_parts: Vec<ChannelMessagePart>,
    /// The routine whose run it came from: sent as the routine, by an agent
    /// in a thread a routine opened or on a turn one started, or by the hub
    /// on such an agent's doing (a board watch's wake, a told line). A turn
    /// that takes it is that routine's run's doing (invariant 9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_routine: Option<RoutineId>,
    /// The workspace routine that held the thread that wrote it off every
    /// channel as it was sent ([`Thread::routine_hold`], its own or that of
    /// one above it), or that held one whose words were folded or combined
    /// into it. The turn that takes it is held for that routine, whatever a
    /// member let go of meanwhile, unless a member reworded it. Never on an
    /// answer to a question, which its asker asked for. None on one from a
    /// record that kept none: its sender is then read as its turn starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender_hold: Option<RoutineId>,
    /// The member's direct instruction it carries: his own message, or a
    /// same-request continuation of one (his job's end to the thread that
    /// started it, a helper's settling, a peer's answer to its asker, his
    /// answer to its ask). The turn that takes it carries it
    /// ([`Thread::directed_by`]); never one a routine's run sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directed_by: Option<DirectAuth>,
    /// Sent with the hub's local key alone while a device was paired
    /// ([`Thread::local_key`]): it carries no [`QueuedMessage::directed_by`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local_key: bool,
    /// The jobs whose end a hub's `job-ended:` message tells, one entry
    /// each: its `text` is rendered from them. Empty for any other.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub job_ended: Vec<JobEndedEntry>,
    /// The harness, model and effort the turn that takes it runs on, as the
    /// sender named them and the record checked them when it was queued
    /// (`thread.send` with `execution_target`). The thread switches to it
    /// between turns, as it starts the turn that takes this message: never
    /// steered into a turn running on another harness, and never joined
    /// with a message queued for another target (a target change is a hard
    /// batch boundary). None: the thread's own, as it is when its turn
    /// starts. Left out by an older record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution_target: Option<ExecutionTarget>,
    /// Whether `thread.send_attached` queued it (`Some(true)`): its
    /// `pill-attached` block is the hub's own. `Some(false)` for every other
    /// send; None from an older record (the app falls back to the sender).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attached: Option<bool>,
    /// The hub's word that a file of a released message has been opened
    /// (`hub.assistant_attached`), posted as that message's sender's, who
    /// said nothing by it. Set there alone and kept wherever the message
    /// goes (steered, put back, carried on), until the member it is posted
    /// as words it anew, or words of his join it. Left out by an older
    /// record ([`QueuedMessage::tells_opened_file`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub opened_file: bool,
    /// The messages of other threads a turn took with this one as it
    /// started, by id, oldest first: each was queued on its own until then,
    /// and its words are in `text` under its sender and when it was sent.
    /// Empty for a message on its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub coalesced_ids: Vec<String>,
    /// Who sent the messages it holds, each once, the first to write first:
    /// two or more say it is no one sender's (`by` is the first's alone).
    /// Empty for a message on its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub coalesced_from: Vec<Actor>,
    /// The thread's transcript shows it already, in these very words: a turn
    /// that took it wrote it there and failed before its harness answered,
    /// so it was put back. The turn that takes it again is handed it whole
    /// and shows it no second time ([`crate::wire::TurnMessage::silent`]),
    /// and no screen draws it as still to come. Never for words the
    /// transcript does not show: reworded, joined by others, or its thread
    /// gone on in a version that leaves it out, it is shown anew. Left out
    /// by an older record.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_transcript: bool,
}

/// How the id of the word that a released message's file has been opened
/// starts, while it waits where it was first queued.
pub const OPENED_FILE: &str = "opened:";

/// Whether messages joined into one were all written by
/// `thread.send_attached` ([`QueuedMessage::attached`]): only when each was
/// (`Some(true)`); anything else, an older one's `None` too, fails closed.
pub fn joined_attached(first: Option<bool>, then: Option<bool>) -> Option<bool> {
    Some(first == Some(true) && then == Some(true))
}

/// Each is optional.
///
/// Where a queued message runs ([`QueuedMessage::execution_target`]): a
/// harness, a model and an effort, each optional. A half left out is the
/// thread's own as its turn starts (a harness alone runs the thread's model
/// there; a model alone runs in the thread's harness, or the one the
/// record pairs it with). An empty effort clears the thread's own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct ExecutionTarget {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The speed (service tier) the thread goes on at; empty clears its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
}

impl ExecutionTarget {
    /// Whether it names nothing at all: the same as no target.
    pub fn is_empty(&self) -> bool {
        self.harness.as_deref().is_none_or(|h| h.trim().is_empty()) && self.model.as_deref().is_none_or(|m| m.trim().is_empty()) && self.effort.is_none() && self.speed.is_none()
    }

    /// Whether a turn running in `harness` is this target's harness (by
    /// harness id), or the target names none: only then may a message with
    /// it be steered into that turn.
    pub fn runs_in(&self, harness: Option<&str>) -> bool {
        match (self.harness.as_deref(), harness) {
            (None, _) => true,
            (Some(want), Some(running)) => crate::api::harness_id(want) == crate::api::harness_id(running),
            (Some(_), None) => false,
        }
    }

    /// Whether a turn running in `harness` on `model` at `effort` and
    /// `speed` already is this target: each half it names is the running
    /// one (a harness by id; a speed by its canonical name, none and
    /// `standard` alike). Only then may a message with it join that turn.
    pub fn met_by(&self, harness: Option<&str>, model: Option<&str>, effort: Option<&str>, speed: Option<&str>) -> bool {
        let canonical = |s: Option<&str>| s.and_then(crate::catalog::normalize_speed).unwrap_or(crate::catalog::STANDARD_SPEED);
        self.runs_in(harness)
            && self.model.as_deref().is_none_or(|want| Some(want) == model)
            && self.effort.as_deref().is_none_or(|want| want.trim().eq_ignore_ascii_case(effort.unwrap_or_default().trim()))
            && self.speed.as_deref().is_none_or(|want| canonical(Some(want)) == canonical(speed))
    }

    /// Whether two queued messages' targets put them in one batch: the
    /// same target, or neither names one. A change is a hard boundary.
    pub fn same_batch(a: Option<&ExecutionTarget>, b: Option<&ExecutionTarget>) -> bool {
        let norm = |t: Option<&ExecutionTarget>| t.filter(|t| !t.is_empty()).cloned();
        norm(a) == norm(b)
    }
}

/// The most parts a joined channel message keeps apart
/// ([`QueuedMessage::via_parts`]): past it, only the newest are kept (the
/// likeliest to be answered); every message's words stay in its `text`.
pub const VIA_PARTS_MOST: usize = 64;

/// One message of several from a line joined into one queued message
/// ([`QueuedMessage::via_parts`]): a short preview of its words (never
/// them whole: those are the message's `text`), its provider id, and what
/// it answers there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelMessagePart {
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to_text: Option<String>,
    #[serde(default, skip_serializing_if = "crate::assistant::InboundEvent::is_message")]
    pub event: crate::assistant::InboundEvent,
    #[serde(default)]
    pub at: Millis,
}

impl ChannelMessagePart {
    /// One message of a line as a part, cleaned ([`ChannelMessagePart::cleaned`]).
    pub fn of(text: &str, id: Option<&str>, reply_to: Option<&str>, reply_to_text: Option<&str>, event: crate::assistant::InboundEvent, at: Millis) -> ChannelMessagePart {
        ChannelMessagePart { text: text.to_owned(), id: id.map(str::to_owned), reply_to: reply_to.map(str::to_owned), reply_to_text: reply_to_text.map(str::to_owned), event, at }.cleaned()
    }

    /// The part as it is kept, whoever wrote it: its words a preview
    /// ([`preview_of`], empty for none), ids trimmed and none when blank,
    /// and what it answers said only beside an id it answers.
    pub fn cleaned(self) -> ChannelMessagePart {
        let id_of = |id: Option<String>| id.map(|id| id.trim().to_owned()).filter(|id| !id.is_empty());
        let reply_to = id_of(self.reply_to);
        ChannelMessagePart {
            text: preview_of(&self.text).unwrap_or_default(),
            id: id_of(self.id),
            reply_to_text: reply_to.as_ref().and(self.reply_to_text.as_deref()).and_then(preview_of),
            reply_to,
            event: self.event,
            at: self.at,
        }
    }
}

/// Parts as they came from outside the record's own joining (a fold, a
/// steer's event): each cleaned, the newest [`VIA_PARTS_MOST`] kept.
pub fn cleaned_parts(parts: Vec<ChannelMessagePart>) -> Vec<ChannelMessagePart> {
    joined_parts(Vec::new(), parts.into_iter().map(ChannelMessagePart::cleaned).collect())
}

impl QueuedMessage {
    /// Whether it only tells that a released message's file has been opened
    /// ([`QueuedMessage::opened_file`]): the hub's word, whoever it is
    /// posted as. One queued by a record from before it was marked is known
    /// by its id, while nobody has worded it anew.
    pub fn tells_opened_file(&self) -> bool {
        self.opened_file || (self.id.starts_with(OPENED_FILE) && self.directed_by.is_none() && !self.local_key)
    }

    /// As it leaves the queue, marked by itself and no more by its id
    /// ([`QueuedMessage::tells_opened_file`]): whatever joins it from here,
    /// `opened_file` alone says what it is.
    pub fn taken(mut self) -> QueuedMessage {
        self.opened_file = self.tells_opened_file();
        self
    }

    /// Whose word it is to the turn that takes it: its sender's, or the
    /// hub's where it only tells that the member's file was opened. A
    /// contact's stays theirs: what is in their file is theirs to answer for.
    pub fn word(&self) -> &crate::Actor {
        match &self.by {
            crate::Actor::Member { .. } if self.tells_opened_file() => &crate::Actor::Hub,
            by => by,
        }
    }

    /// The messages it is, apart, oldest first: its parts when it joins
    /// several, else itself as one, its words a preview.
    pub fn channel_parts(&self) -> Vec<ChannelMessagePart> {
        if !self.via_parts.is_empty() {
            return self.via_parts.clone();
        }
        vec![ChannelMessagePart::of(&self.text, self.via_id.as_deref(), self.via_reply_to.as_deref(), self.via_reply_to_text.as_deref(), self.via_event, self.at)]
    }

    /// Its parts set to `parts` (as [`joined_parts`] made them): a single
    /// message's id and what it answers stay on the message itself, and
    /// once there are several each part says its own, and the message
    /// none ([`QueuedMessage::via_reply_to`]).
    pub fn set_channel_parts(&mut self, parts: Vec<ChannelMessagePart>) {
        if parts.len() < 2 {
            self.via_parts = Vec::new();
            if let Some(one) = parts.into_iter().next() {
                self.via_reply_to = one.reply_to;
                self.via_reply_to_text = one.reply_to_text;
            }
            return;
        }
        self.via_parts = parts;
        self.via_reply_to = None;
        self.via_reply_to_text = None;
    }

    /// Forgets the messages it joined apart, and what it answers: for a
    /// message whose words were added to by something else (the hub's
    /// carry-on), which its parts no longer tell whole.
    pub fn forget_channel_parts(&mut self) {
        self.via_parts = Vec::new();
        self.via_reply_to = None;
        self.via_reply_to_text = None;
    }
}

/// Two runs of parts as one, `earlier` first, held to the newest
/// [`VIA_PARTS_MOST`]: the oldest past it are let go (their words stay in
/// the message's `text`), so a row never grows without bound and the
/// newest, likeliest to be answered, keep their ids.
pub fn joined_parts(earlier: Vec<ChannelMessagePart>, later: Vec<ChannelMessagePart>) -> Vec<ChannelMessagePart> {
    let mut all = earlier;
    all.extend(later);
    let over = all.len().saturating_sub(VIA_PARTS_MOST);
    all.drain(..over);
    all
}

/// The most characters a message's preview runs to ([`preview_of`]).
pub const PREVIEW_CHARS: usize = 120;

/// A message's words as a short preview a turn's note may quote, or none
/// for words with nothing in them: one line (every run of whitespace one
/// space), with no control or invisible direction character, brackets
/// made parentheses and double quotes single ones (so a preview never
/// ends the note it is quoted in, nor reads as a note of its own), at
/// most [`PREVIEW_CHARS`] characters, cut with `…`.
pub fn preview_of(text: &str) -> Option<String> {
    let cleaned: String = text
        .chars()
        .filter_map(|c| match c {
            '[' => Some('('),
            ']' => Some(')'),
            '"' => Some('\''),
            c if c.is_whitespace() => Some(' '),
            c if c.is_control() || crate::invisible::hidden(c, crate::invisible::Joiners::Allowed) => None,
            c => Some(c),
        })
        .collect();
    let one_line = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.is_empty() {
        return None;
    }
    if one_line.chars().count() <= PREVIEW_CHARS {
        return Some(one_line);
    }
    let mut cut: String = one_line.chars().take(PREVIEW_CHARS - 1).collect();
    cut.truncate(cut.trim_end().len());
    cut.push('…');
    Some(cut)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ContextUse {
    pub used: u64,
    pub limit: u64,
    /// The use at which it compacts.
    #[serde(default)]
    pub compacts_at: Option<u64>,
}

/// The machine of the Isolated VM a helper runs in, where its row's `node` is
/// another ([`Thread::turn_vm_host`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlacedVmHost {
    /// This one.
    On(NodeId),
    /// Not known: never taken for the one its row or its target names.
    Unknown,
}

/// The index row of a thread. Its transcript is stored separately.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Thread {
    pub id: ThreadId,
    /// Empty for a thread outside any project.
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// Its short name on the board: `role-xy` (`workhorse-4f`). Given once
    /// when the thread is made, unique in the workspace, never recomputed:
    /// renaming or moving its role leaves it as it is.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub handle: String,
    /// Its username colour on the board: an index into ten hues.
    #[serde(default, skip_serializing_if = "is_zero_hue")]
    pub hue: u8,
    #[serde(default)]
    pub title: String,
    /// Who gave it its title. Hive does not rename over a member's name.
    #[serde(default)]
    pub named_by: NamedBy,
    /// True when the hub itself (the Naming model or first-turn fallback)
    /// gave `title`, while `named_by` remains `NamedBy::Hive` for
    /// rollback compatibility. Cleared whenever a member or agent gives
    /// the thread a title.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub title_by_hub: bool,
    /// The ask this thread was opened to discuss, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<AskId>,
    #[serde(default)]
    pub role: Option<RoleId>,
    /// The model it runs on now. The hub writes it when the thread is
    /// made and whenever a turn starts on another, so a client never
    /// works it out.
    #[serde(default)]
    pub model: Option<String>,
    /// The harness it runs in now, written with the model.
    #[serde(default)]
    pub harness: Option<String>,
    /// The source a multi-source harness (OpenCode, Pi) runs its model on:
    /// `account`, `pill_router` or `api:<provider>`, where the same model
    /// is on several of them ([`crate::api::resolve_turn_auth`]). None: the
    /// first of its sources that serves the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The effort its turns ask of its model (`low`, `high`, ...): its
    /// own, chosen by the member (`thread.create`, `thread.handoff`) or by
    /// the thread that started it (`thread.create`). None: it inherits,
    /// each turn, its role's, the
    /// Assistant's or the workspace default model's, else the model's own
    /// default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The speed (service tier) its turns ask, its own pick (`standard` too),
    /// on whichever model a turn runs, its fallbacks' included: one its
    /// model offers. None: `standard` where it chose its model (`chosen`);
    /// else whoever owns the model the turn runs on (its role's fallback,
    /// its role on the role's model, the Assistant, the default), whose
    /// None is `standard`. Clamped down to what the model offers as each
    /// turn starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
    /// Its model and harness were chosen for this thread, by the member
    /// or by the thread that started it, so its role's do not apply.
    #[serde(default)]
    pub chosen: bool,
    /// One of the Assistant's threads (its own, or a contact's
    /// conversation outside any project) that goes on with the Assistant's
    /// model (`workspace.set_assistant_model`, else the default model):
    /// each turn starts on it, and moving that model moves the thread's row
    /// between its turns. `Some(false)`: the member chose it another
    /// (`thread.handoff`), and it stays. None: a thread made before this was
    /// kept, decided by the first move.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows_assistant: Option<bool>,
    #[serde(default)]
    pub place: Option<PlaceId>,
    /// The files and folders its task needs, as Hive said when it started
    /// it, or the member let it read (`thread.allow_paths`): what it may
    /// read on any connected node through the hub. Absolute or under the
    /// home folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// Paths the member let it read on one node alone: a read past its
    /// task's paths asks for that node only (`thread.allow_paths` with
    /// `node`). Never passed on to the threads or items it makes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub node_paths: Vec<crate::node_files::NodePath>,
    /// Those of `paths` the member let it read himself (`thread.allow_paths`
    /// with no `node`, or named as he started it), and those its starter had
    /// so: what counts under [`FolderAccessMode::FineGrained`]. The rest of
    /// `paths` may be what a thread named for itself (an item it filed, then
    /// claimed), which grants nothing there. A thread from before has none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted_paths: Vec<String>,
    #[serde(default)]
    pub node: Option<NodeId>,
    /// The cloud sandbox provider it lives in, when it lives on no machine
    /// (`node`, never both): the provider of the last turn it ran in a cloud
    /// sandbox of its own (`hub.turn_started` naming no node). Unlike
    /// `turn_sandbox_provider`, kept between turns, so a role's, a
    /// project's or the workspace's target moved to a machine never pulls
    /// it out of its sandbox (`targets::effective_for_bound`); gone once a
    /// turn runs on a machine or at a place. Only its own target moves it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_provider: Option<SandboxProviderId>,
    /// The template (or base) a cloud sandbox made for it starts from, as
    /// it was started with (`thread.create`). None: its provider's default
    /// ([`crate::places::SandboxProvider::default_image`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_image: Option<String>,
    pub state: ThreadState,
    /// The account it is bound to, and since when.
    #[serde(default)]
    pub account: Option<BoundAccount>,
    pub origin: ThreadOrigin,
    #[serde(default)]
    pub parent: Option<ThreadParent>,
    /// Linked outcomes.
    #[serde(default)]
    pub outcomes: Vec<OutcomeId>,
    /// Messages waiting to be sent, in order.
    #[serde(default)]
    pub queued: Vec<QueuedMessage>,
    /// The command each of `queued` a member sent (`thread.send`) came
    /// with, by the message's id: what tells a device the copy of its own
    /// send from the same words sent from another device, or put back by
    /// the hub. Names only messages still waiting.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sent_with: BTreeMap<String, crate::CommandId>,
    #[serde(default)]
    pub context: Option<ContextUse>,
    #[serde(default)]
    pub pinned: bool,
    /// Kept out of auto-settle by the member's `Don't auto settle`
    /// (`thread.set_auto_settle`): the sweep passes it by while set; it is
    /// still settled by hand, and kept when it is brought back. Left out
    /// of its JSON when false, so older rows read as before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_auto_settle: bool,
    /// Its own prompt cache lifetime on Claude Code
    /// (`thread.set_prompt_cache_ttl`), over its role's. None: its role's,
    /// else the CLI's own choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_cache_ttl: Option<PromptCacheTtl>,
    /// Where the member put it among its list: its project's discussions,
    /// or with no project the Home threads (`thread.reorder`). None: not
    /// placed, so it shows above the placed ones, the last one bumped
    /// first ([`Thread::bumped_rev`]). Cleared when it moves to another
    /// project or to Home, and when a member writes in it unpinned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<Rank>,
    /// The revision that last put it on top of its list's unplaced threads:
    /// its making, a move to another list, or a member's new message in it
    /// while unpinned. Nothing an agent or the hub does moves it. None: a
    /// row from before this, which sorts below those that have one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bumped_rev: Option<Revision>,
    #[serde(default)]
    pub snoozed_until: Option<Millis>,
    #[serde(default)]
    pub last_seq: u64,
    #[serde(default)]
    pub last_line: String,
    #[serde(default)]
    pub last_at: Option<Millis>,
    /// Whether its harness holds live background work now (commands or tool
    /// calls left running, or agents of its own), as its node last said
    /// (`hub.thread_holds_work`). Such a thread is never auto-settled.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub holds_work: bool,
    /// What it holds its node can leave draining while it goes on in another
    /// harness (NH-3, [`crate::command::ThreadHoldsWork::drains`]): a move
    /// of its queue's head to another harness goes on over it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub holds_work_drains: bool,
    /// Where its harness session stands: when it began, whether a
    /// rotation is asked for, how many times it rotated
    /// ([`crate::rotation`]). Flattened, every field defaulting: a row from
    /// before reads as a first session.
    #[serde(default, flatten)]
    pub rotation: crate::rotation::SessionRotation,
    /// The floor of its inactivity for auto-settle, set when it is brought
    /// back (`thread.unarchive`) or its background work ends: either gives it
    /// a fresh window without moving `last_at`, which lists show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settle_after_at: Option<Millis>,
    /// The place it is pinned to, if any.
    #[serde(default)]
    pub pinned_place: Option<PlaceId>,
    /// The turn it wants, waits for or runs now. Empty between turns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<TurnId>,
    /// When it started running the turn it runs now: set by the record
    /// whenever the thread is written running without it, and gone once it
    /// is written in any other state. A client says how long a turn has run
    /// from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running_since: Option<Millis>,
    /// The message the turn running now took, as the hub says it handed
    /// the node (`hub.turn_started`, a carry-on included), while that is
    /// still known: until the hub says the node has it (`hub.queued_sent`)
    /// or the thread leaves running. Never guessed: a turn the hub has not
    /// said of yet ([`Thread::turn_unsaid`]) took none that is known.
    /// Anything else in its queue waits for a later turn, except what lines
    /// brought, which the hub steers into the turn once its node has it
    /// (`hub.steer_queued_channels`). What comes for the thread meanwhile
    /// is steered into the turn unless something of the same sender's
    /// still waits there: then it waits behind that, never ahead of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_message: Option<String>,
    /// The turn running now was let in and the hub has not said yet what
    /// it takes (`hub.turn_started`): from the thread's being written
    /// running until then, until its node has a message of it
    /// (`hub.queued_sent`), or until it leaves running. The
    /// head of its queue may be what the hub is handing it meanwhile
    /// ([`Thread::may_take`]), so nothing joins onto it or is told into
    /// it; but nothing is steered past it either, for the hub may run
    /// something else (a cut turn's carry-on) and the head waits.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub turn_unsaid: bool,
    /// Who sent the message that turn took: a member's own message lets the
    /// turn change that member's settings in the thread's scope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_by: Option<Actor>,
    /// When a person first wrote in it (a message, a steer, an edit, or a
    /// member's message on a channel): set once and never cleared, so an
    /// agent's or the hub's discussion a member wrote in stays theirs
    /// ([`Thread::members_discussion`]) after its turn ends, whatever turns
    /// it takes later. A list reads it from the row cut to what it draws
    /// (`client::SLIM_THREAD`), where `turn_by` is gone at rest. None: no
    /// person wrote in it, or nobody has since this was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joined_at: Option<Millis>,
    /// Its project's "Project setup" discussion, made with the project
    /// (`project.create`): the member's from the start, whoever made the
    /// project ([`Thread::members_discussion`]). Never its origin: that
    /// stays whoever made it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub project_setup: bool,
    /// When a person last wrote in it (a message, a steer, an edit, or a
    /// member's message on a channel): the periodic check-in names the
    /// discussions a member wrote in since the last one. Kept by the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_member_at: Option<Millis>,
    /// The models a member tagged in the message that turn took, or in a
    /// steer into it: his choice for the parts it names. Only a member's
    /// own tags are kept, never another thread's; gone when the turn ends.
    /// They gate nothing: a thread chooses the model of a thread it starts
    /// itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted_models: Vec<crate::mention::TurnMention>,
    /// A member's turn cut short while the thread waited in the queue for a
    /// resource (`hub.turn_cut`): whom it was for and the models his tags
    /// chose. The turn that takes the cut turn's carry-on (`message`) is his
    /// again; gone once that turn is wanted, or once no carry-on waits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut_for: Option<CutFor>,
    /// How its last turn ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_turn: Option<TurnOver>,
    /// When its wait for a turn was last taken out of the queue
    /// (`queue.cancel`), or its turn stopped as it waited there with a
    /// notice of the hub's to take, which is kept (`thread.interrupt`),
    /// while a message queued by then still waits and no turn has run since:
    /// what is left in `queued` from before it rests there until someone
    /// acts, so a device draws it as queued rather than as about to start,
    /// and the hub counts no turn of it as coming.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_cancelled_at: Option<Millis>,
    /// The turn running now went quiet: when it was nudged, and when it was
    /// called stuck.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet: Option<Quiet>,
    /// Questions other threads of the project asked it directly, not yet
    /// answered (`thread.ask_peer`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub peer_questions: Vec<PeerQuestion>,
    /// The running turn waits for the answer to a blocking question it
    /// asked another thread, until a time or with no end of its own
    /// ([`PeerWait::NO_END`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_on: Option<PeerWait>,
    /// The helpers it handed work to and waits on: one the hub started for
    /// it once its turn ended, one it started itself with a message
    /// (`thread.create` with `first_message`, or its own `thread.send`),
    /// waited on at once, and those it named (`thread.wait_helpers`); each
    /// one's answer wakes it, or only the last one's when it waits for all
    /// ([`HelperWaitMode`]). One archived, removed or stopped before its
    /// turn starts is waited on no more.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waits_on_helpers: Vec<ThreadId>,
    /// How its helpers wake it: as each one ends (the default), or only
    /// once all it waits on have (`thread.wait_helpers`).
    #[serde(default, skip_serializing_if = "HelperWaitMode::is_default")]
    pub helper_wait_mode: HelperWaitMode,
    /// It waits on its helpers with no end (`thread.wait_helpers` with
    /// `indefinite`): parked, it is never auto-settled nor archived as an
    /// idle check-in, and any helper of its own that ends wakes it, listed
    /// in `waits_on_helpers` or not. Cleared by `thread.wait_helpers`
    /// (`clear`, or `indefinite: false`) or when it is archived.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub helper_wait_indefinite: bool,
    /// It awaits word of its helpers across its turns: set while it waits
    /// on any (or waits indefinitely) once it parked, was woken by one,
    /// started a helper itself with a message (at once, its turn still
    /// running), or said so (`thread.wait_helpers`). A helper that ends
    /// while it runs is then told to its next turn, never dropped; one the
    /// hub started and ended within a turn it never parked in (a
    /// synchronous subagent) tells it nothing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub helper_wait_armed: bool,
    /// Helpers that ended while it waits for all ([`HelperWaitMode::All`])
    /// and others still ran, oldest first: it is told of them, with the
    /// one that ends last, whatever turns it runs in between; or at once
    /// when it switches to `each`, or when the last one it waits on is
    /// cancelled. Cleared by `thread.wait_helpers` `clear` and archiving.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub helper_answers_pending: Vec<ThreadId>,
    /// The member's word each of [`Thread::helper_answers_pending`] carried
    /// up when it ended, one entry per helper that carried one: the
    /// answers told together carry it only when every one did
    /// (`direct::joined`), so a pending helper with no entry here carries
    /// none (fail closed). Cleared with the answers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub helper_answers_pending_directed: Vec<HelperDirected>,
    /// Woken at once when a thread it waits on is blocked: held up by an ask
    /// (a blocking one, or its harness's own), says its item is stuck, or
    /// fails (`thread.wait_helpers` `wake_on_blocked`), even when it waits
    /// for all.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub helper_wake_on_blocked: bool,
    /// When its wait on threads times out (`thread.wait_helpers`
    /// `timeout_ms`): the hub wakes it then with where each still stands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub helper_wait_until: Option<Millis>,
    /// What its last turn verifiably left behind, as the hub observed it
    /// when the turn settled ([`SettlementFacts`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settlement: Option<SettlementFacts>,
    /// The turns of threads it waits on that it was already told ended,
    /// newest last, at most [`HELPER_TURNS_TOLD_MOST`]: naming one of those
    /// threads again never tells it of the same turn twice.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub helper_turns_told: Vec<TurnId>,
    /// The blocks of threads it waits on that it was already told of
    /// (`wake_on_blocked`), newest last, at most
    /// [`HELPER_BLOCKS_TOLD_MOST`]: `ask:<ask>` for an ask one raised,
    /// `stuck:<item>:<at>` for an item one said is stuck. Waiting again, or
    /// a turn that ends still blocked on the same ask or stuck item, never
    /// tells it twice; a new ask or a new word that an item is stuck does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub helper_blocks_told: Vec<String>,
    /// On a helper: the parent's turn it was asked for in
    /// (`hub.helper_wanted` while the parent ran), until its own turn ends.
    /// Ending within that same parent turn it tells its parent nothing:
    /// the parent's harness had it as a synchronous subagent. Cleared when
    /// the parent names it in `thread.wait_helpers` `helpers`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub helper_of_turn: Option<TurnId>,
    /// Where its next reply goes out: the channel and the address the last
    /// message from a channel came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_on: Option<ReplyOn>,
    /// The channel conversation the turn running now answers, when it is a
    /// channel turn ([`Thread::channel_turn_of`]). Its asks still reach
    /// Needs you: the thread tells the owner of them on that channel itself
    /// (`channel_send`), never the hub. None for a turn the member
    /// started in the app, whatever `reply_on` still says, and when no turn
    /// runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_reply_on: Option<ReplyOn>,
    /// Whether the turn is one a peer's question started on a contact's
    /// conversation (Assistant Hive Mind S2): bound to no line, it sends on
    /// none and takes no line's message into it, through a carry-on of it
    /// too. Said again as each other turn is derived from its queue.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(skip)]
    pub peer_turn: bool,
    /// The provider's ids of the last messages heard on channels, each with
    /// the conversation it came in on (the sender 1:1, the group in a
    /// group) and a short preview of its words, newest last, at most
    /// [`HEARD_MOST`]: the only messages it may react to, and, with those
    /// it sent there ([`Thread::sent`]), thread a reply onto.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub heard: Vec<HeardMessage>,
    /// The messages it sent on channels that went out, by the provider's
    /// id, with the line, the address each went to and a short preview of
    /// its words, newest last, at most [`SENT_MOST`]: the only messages it
    /// may edit or take back, and a reply may thread onto.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sent: Vec<SentMessage>,
    /// Kept for records that hold it: the last turn an older hub sent the
    /// answer of by itself (`hub.reply_sent`). Nothing writes it now; a
    /// thread sends on a channel only with `channel.send`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_sent: Option<TurnId>,
    /// The contacts it wrote to on a channel (`channel.send`): whether it
    /// waits for their answer, and how much it wrote to them, for the
    /// record's limits on agents writing to each other.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wrote_to: Vec<WroteTo>,
    /// Which of several integrations of one kind it uses, as the member
    /// answered: kept here so the choice moves with the record.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub integration_choices: Vec<IntegrationChoice>,
    /// The integrations the member said Not now to on a Connect card here
    /// (`integration.suggest_dismiss`), by the catalog's ids, the latest
    /// last: none is offered as a card in this thread again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suggestions_dismissed: Vec<String>,
    /// Where it runs, as a member or its starter chose: a sandbox provider,
    /// a node's Isolated VM or a node. None: its role's, else its
    /// project's, else the workspace's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<crate::targets::ExecTarget>,
    /// Whose word last settled where it runs, when that is not its
    /// `origin`'s: the thread that moved it, the member who did, or the
    /// thread a worker of the hub's was started for ([`Item::placed_by`]).
    /// A machine that takes no work from other places is weighed for that
    /// caller. Kept by the record, told to no thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub placed_by: Option<Actor>,
    /// How its Isolated VM reaches the network (`thread.set_vm_network`):
    /// it only narrows the node's default. None: its project's, else the
    /// node's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vm_network: Option<crate::vm::VmNetwork>,
    /// A message-assistant session: its contact, tier and line, so Memory
    /// filters and attributes it (`context: "message_assistant"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assistant: Option<crate::assistant::AssistantSession>,
    /// Where it must run: a hard pin from its contact. It runs there or
    /// waits; it never falls back to another place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runs_at: Option<crate::assistant::RunsAt>,
    /// The structured handoff packet it was started with (`thread.create`'s
    /// `handoff` or `handoff_post`, or its claimed item's): told in its
    /// opening, a board message read again then. None: started with none.
    /// Not the `thread.handoff` command (a thread's move to another model),
    /// a child's `ParentAs::Handoff`, nor a git branch handoff.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<crate::handoff::StoredHandoff>,
    /// Its versions, once a member edited a message he sent: each a branch
    /// from one of his messages, the newest the one that runs. Empty: one
    /// version, never edited.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub versions: Vec<ThreadVersion>,
    /// A thread forked from another (`parent` as [`ParentAs::Fork`]): the
    /// last transcript piece of its parent it was forked at, when the
    /// member forked from a message or a turn. None for a whole thread
    /// forked, and for every thread not a fork.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forked_from_seq: Option<u64>,
    /// The folder it works in on its node: chosen when it was started, or a
    /// worktree of its own made from that folder for a thread whose role
    /// edits. None: the node gives it a folder of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// It works in `folder` itself though its role edits: whoever started it
    /// named that folder as one already its own (`thread.create`'s
    /// `worktree: false`), so its node makes it no worktree. Set as it is
    /// created and never after; no fork of it nor thread it starts takes it.
    /// While its role edits it never runs in an Isolated VM
    /// ([`crate::targets::SHARED_FOLDER_NO_VM`]); in a cloud sandbox it works
    /// in the sandbox's workspace.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shares_folder: bool,
    /// Its cloud sandbox is being made (`starting`), woken (`waking`) or
    /// given a newer `pill-node` (`updating`) for the turn running now,
    /// before that turn reaches it: said by the hub (`hub.sandbox_status`),
    /// gone once the turn reaches it, a new turn starts, or the thread
    /// leaves running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_status: Option<SandboxReadying>,
    /// The turn running now waits for its harness's account to be leased
    /// (a pooled account at its quota, the broker unreachable, or none free
    /// now): said by the hub (`hub.lease_wait`) each time it asks again,
    /// gone once the turn is handed on, a new turn starts, or the thread
    /// leaves running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease_wait: Option<LeaseWait>,
    /// The turn running now was placed in a cloud sandbox of its own: said
    /// by the hub as that turn starts (`hub.turn_started` naming no node,
    /// for a thread at no place that runs in one), gone once a turn names
    /// a node, a new turn starts, or the thread leaves running. Kept past
    /// the turn, and until the next is placed, only while its harness holds
    /// background work there (`holds_work`) and the thread is neither asleep
    /// nor archived. Unlike asking where the thread would run now, it is
    /// fixed for the turn: a target changed after it was placed changes
    /// nothing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub turn_in_sandbox: bool,
    /// The provider whose sandbox the turn running now was placed in, when
    /// `turn_in_sandbox`: said by the hub as that turn starts, kept only
    /// when the thread's target (or a contact's pin) allows it, and gone
    /// with `turn_in_sandbox`. Where a `sandbox:auto` or chained thread
    /// runs, for what may reach it (integrations, MCP servers).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_sandbox_provider: Option<SandboxProviderId>,
    /// The folder the turn running now works in inside its cloud sandbox,
    /// when `turn_sandbox_provider`: the workspace the hub recorded for that
    /// sandbox, said as the turn starts and gone with
    /// `turn_sandbox_provider`. A thread at no folder may have a job pull
    /// into it unasked; it never widens a folder the thread was given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_sandbox_workspace: Option<String>,
    /// The turn running now was placed in its node's Isolated VM: said by the
    /// hub as that turn starts (`hub.turn_started`, `hub.turn_begun`), and
    /// gone and kept exactly as `turn_in_sandbox` is. Fixed for the turn: a
    /// target changed while it runs takes it out of no VM, so what holds a
    /// thread in one holds this turn to its end.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub turn_in_vm: bool,
    /// The turn the hub said it placed on no machine and at no place
    /// (`hub.turn_started`, `hub.turn_begun`), by its id: it runs in a cloud
    /// sandbox even where the thread's target, changed as it was placed,
    /// allows none, so nothing else on the row says one (`turn_in_sandbox`
    /// stays false). Read against the turn it names, running or, while
    /// `holds_work`, just over, for where the thread runs. Kept past that turn
    /// until the next is placed, for what may be left of it there, or until
    /// its parent on a machine gives it, idle, a task there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_off_machines: Option<TurnId>,
    /// The turn the hub said it placed in its node's Isolated VM
    /// (`hub.turn_started`, `hub.turn_begun`), by its id. What
    /// `turn_off_machines` is to a cloud sandbox: kept past that turn, though
    /// `turn_in_vm` goes with it, until the next is placed, for what may be
    /// left of it in the VM, or until its parent on a machine gives it, idle,
    /// a task there. A row written before it was kept says none, but for a
    /// turn still in the VM then: named as it ends. On a helper started, or
    /// given a task, by a parent held to an Isolated VM too, whose harness runs
    /// it there, and the hub places it nowhere: its own turn, once it is given
    /// one by a later task or its harness begins one, for what it starts in
    /// that turn, and any other as it ends; its parent's (or none known, all
    /// zeros) as it is made, until its first run is over, and while it has none
    /// of its own. And on one the hub placed on that VM's host, as the parent's
    /// turn that held it there says so no more: its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_placed_in_vm: Option<TurnId>,
    /// The machine whose Isolated VM `turn_placed_in_vm` says it is in, where
    /// `node` does not say it: a helper its parent's harness runs in that
    /// parent's VM, on another machine than the one its own row names, or on
    /// none known. None where `node` is that machine, and on a row written before
    /// it was kept. Read before `node`, whatever `turn_in_vm` says: one in a VM by
    /// a turn before, by the turn it runs yet, or by work it holds there yet
    /// (`holds_work`), that is given a task from another machine's may be in
    /// either, so on none known, until the hub places its next turn. Gone with that
    /// mark ([`Thread::placed_vm_host`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_vm_host: Option<PlacedVmHost>,
    /// Whether `turn_placed_in_vm` was written of a helper known to run in an
    /// Isolated VM, as the thread it helps stopped saying so for it: a word of
    /// the hub's that it placed that very turn on a machine, come only since,
    /// does not take it out. Or of one a turn before left in one, given a task by
    /// a parent in one; or of one started, or given a task, by a parent the hub
    /// said is in one ([`crate::command::HelperWanted::caller_in_vm`]). Never of
    /// one marked as it was given its task alone, whose parent may only be set to
    /// run in a VM next. Gone with that mark.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub turn_vm_marked: bool,
    /// The node the hub said it placed the turn running now, or the last
    /// one, on (`hub.turn_started` naming it, of a turn it sent). None for a
    /// turn it placed on none, or has not said of yet, and for one its
    /// harness or its parent's began by itself, though the hub names the node
    /// it found it on (`hub.turn_begun`, or `hub.turn_started` with
    /// `node_begun`): such a turn runs wherever that harness does, whatever
    /// `node` says. Unlike `helper_of_turn`, nothing its parent
    /// asks for but a new task changes it. What says a helper runs on its
    /// own node, never in the sandbox or Isolated VM of the thread it helps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_node: Option<NodeId>,
    /// Where the turn running now may be tried: where its thread was to run as
    /// the turn started, kept before the hub says where it placed it
    /// (`hub.turn_started`), which it never does of one whose sandbox did not
    /// start. The first word of that says it anew: where the turn was placed,
    /// and nowhere it was only wanted at. Each place found after is added, and
    /// none let go of: where it is placed again, a sandbox its thread may run
    /// in no more, one its harness began it over the link of, and the machine
    /// whose Isolated VM it turns out to be in. A target moved, or a provider
    /// removed, while the turn runs changes nothing of it. As the turn ends, it
    /// is kept with where the thread runs then ([`TurnOver::tried`]), as it is
    /// beside why a claim is taken back while the turn runs
    /// ([`Fenced::tried`]); gone once no turn runs. It says nothing of the turn
    /// before, whose own is in `last_turn`. Told to the member alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub turn_tried: Vec<crate::targets::ExecTarget>,
    /// The turn running now was launched isolated from any machine: in its
    /// node's Isolated VM (`TurnStart::in_vm`), or in a sandbox its provider
    /// keeps isolated. Where it really runs, whatever the thread's target or
    /// a contact's pin says since. False until the hub says where it placed
    /// it, for a turn from before it was kept, and once the thread leaves
    /// running.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub turn_isolated: bool,
    /// The thread's harness session was last launched isolated: as
    /// `turn_isolated`, kept past the turn's end. A harness stays up between
    /// turns, and wakes itself, where it was launched. True only once what
    /// the turn was sent to began it (`hub.turn_taken`, which the hub says of
    /// a contact's conversation), and only of where the thread runs now: a
    /// start that fails on the way leaves the harness from before up. False:
    /// on a machine, or not known.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub session_isolated: bool,
    /// The routine whose run the turn it runs now (or ran last) is: the
    /// message that turn took came from it, or a steer of it did
    /// ([`QueuedMessage::from_routine`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_routine: Option<RoutineId>,
    /// The routine's run whose turn it runs now (or ran last), when that
    /// turn is the routine's own: it took a message that run sent
    /// ([`Thread::routine_runs`]). How the turn ends is that run's: a
    /// failed one fails the run and counts against the routine, once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_routine_run: Option<RunId>,
    /// The messages waiting in its queue that a routine's run sent, by
    /// message id, each with that run: what [`Thread::turn_routine_run`]
    /// is read from when a turn takes one. Only ids still queued are kept.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub routine_runs: BTreeMap<String, RunId>,
    /// The routine whose run started it: a helper or handoff begun by a
    /// thread a routine opened, or on a turn a routine's run started, as of
    /// when it began. What it does is that run's doing, whatever its parent
    /// does later (invariant 9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_routine_turn: Option<RoutineId>,
    /// The workspace routine whose turn of it holds it off every channel:
    /// set when such a routine's turn takes it (or it steers one), taken
    /// by a thread begun while one is held, or by one that works for the
    /// owner's assistant as it reads what a held thread wrote it, kept
    /// through the turns that follow (a wake, its own or a peer's message,
    /// a job's end), and gone only once a member's turn takes it. Unlike
    /// [`Thread::turn_by`], which says only whose the turn now is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routine_hold: Option<RoutineId>,
    /// The member whose direct instruction the turn now running carries,
    /// when it is not his own message ([`Thread::turn_by`] says that): a
    /// same-request continuation (his job's end, his helper's or child's
    /// work, a peer's answer to what he asked, his answer to its ask, a cut
    /// turn's carry-on). Set as a turn starts from what it takes, and gone
    /// with any turn a routine, a timer, a watch, a contact or an
    /// unsolicited peer starts. Read only through `effective_direct_auth`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directed_by: Option<DirectAuth>,
    /// The turn, running or waiting to, that let go of the member's word ([`Thread::turn`]):
    /// the thread was moved, or set to run, where that word would do more
    /// than it did. The rest of that turn changes no setting as him, though
    /// [`Thread::turn_by`] still says it is his, and cut short it goes on as
    /// the hub's; so does the message it took, put back unread, and the turn
    /// that goes on from it let go too. His own word to it since
    /// ([`Thread::directed_by`]) counts again. Any other turn is another, so
    /// this says nothing of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub let_go_turn: Option<TurnId>,
    /// The last the member said here was sent with the hub's local key
    /// alone while a device was paired, or came through a thread of which
    /// that is so. Any program of the same user can read that key, so it is
    /// not taken for the owner's say: no turn applies a setting as him, and
    /// his assistant neither answers an ask nor lets a device in. Kept
    /// through the turns that follow (a timer's, a job's end), so none of
    /// them does it for that message later, until a message of the
    /// member's that a device or his own line sent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local_key: bool,
    /// The assistant's conversations the member let this thread read by
    /// attaching them to a message of his (`thread.send_attached`), in the
    /// order given: only for a thread of work outside any project and any
    /// sealed compartment (`assistant::is_open_home_thread`). A read grant
    /// alone: it never lets the thread write to, steer, wake or change
    /// them, nor read what they own. Cleared when the thread moves into a
    /// project.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted_threads: Vec<ThreadId>,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// How a thread's cloud sandbox is being made ready for its turn: made
/// fresh, woken from sleep, or its `pill-node` brought to the release its
/// sandboxes are given.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SandboxReadying {
    Starting,
    Waking,
    /// Its `pill-node` is replaced by a newer release's before the turn
    /// reaches it.
    ///
    /// Rollback: `SandboxReadying` has no `#[serde(other)]` fallback, so a
    /// build from before this variant cannot read a thread whose turn waits
    /// so (its row fails to parse, and a list of threads with it). The
    /// watchdog's own rollback puts back the databases from before the
    /// update, so holds none. Rolling a hub back past it by hand needs those
    /// turns to have reached their sandboxes, or ended, first.
    Updating,
}

/// Why a running turn waits for its harness's account lease.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LeaseWaitKind {
    /// Every account it could lease is at a rate or quota limit.
    Quota,
    /// The broker could not answer for its accounts: unreachable, failed,
    /// or holding the hub's key to its rate limit.
    Broker,
    /// No account can be leased now, for any other reason worth waiting on.
    Unavailable,
}

/// A running turn held by the hub until its harness's account is leased:
/// what its screen shows instead of a silent spinner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LeaseWait {
    /// The harness whose account it waits for (`antigravity`, `codex`).
    pub harness: String,
    pub kind: LeaseWaitKind,
    /// What the broker said, cut to one short line safe to show.
    #[serde(default)]
    pub reason: String,
    /// When it began to wait for this turn.
    pub since: Millis,
    /// When the hub asks again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_at: Option<Millis>,
    /// When the broker said its accounts are free again, where that is
    /// later than the hub asks again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_at: Option<Millis>,
    /// How many times it has been refused for this turn, from 1.
    #[serde(default)]
    pub attempt: u32,
}

/// One version of a thread: what it shows of the transcript, which the hub
/// keeps whole and never rewrites. A version shows its parent's pieces up to
/// (not including) the edited message, then its own, which begin where its
/// first turn began. Version 1 is the thread as it was first written.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadVersion {
    /// Its number, from 1.
    pub n: u32,
    /// The version it branched from; 0 for version 1.
    #[serde(default)]
    pub parent: u32,
    /// The transcript piece of the member's message it replaced; none for
    /// version 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited: Option<u64>,
    /// The first piece of its own: set when its first turn starts (0 for
    /// version 1). None while that turn waits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<u64>,
    /// The last piece of its own: set once a newer version starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
    /// The queued message that starts it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The edited words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Actor>,
    #[serde(default)]
    pub at: Millis,
}

impl ThreadVersion {
    /// Whether version `n` of `versions` shows transcript piece `seq`.
    /// A thread with no versions shows every piece.
    pub fn shows(versions: &[ThreadVersion], n: u32, seq: u64) -> bool {
        if versions.is_empty() {
            return true;
        }
        let mut below = u64::MAX;
        let mut at = n;
        // Walk up: each step shows its own pieces below the cut made by the
        // version under it, then hands a lower cut to its parent.
        for _ in 0..=versions.len() {
            let Some(v) = versions.iter().find(|v| v.n == at) else { return false };
            if let Some(from) = v.from {
                let until = v.until.unwrap_or(u64::MAX);
                if seq >= from && seq <= until && seq < below {
                    return true;
                }
            }
            if v.parent == 0 {
                return false;
            }
            below = below.min(v.edited.unwrap_or(0));
            at = v.parent;
        }
        false
    }

    /// The newest version: the one that runs.
    pub fn current(versions: &[ThreadVersion]) -> u32 {
        versions.iter().map(|v| v.n).max().unwrap_or(1)
    }
}

impl Thread {
    /// The machine of the Isolated VM it is in, of one whose running turn, or
    /// its last, was placed in one (`turn_in_vm`, `turn_placed_in_vm`): what
    /// `turn_vm_host` says, none where that is not known; else the one it is on,
    /// or `set`, the one it is set to run in. Each turn the hub places writes
    /// `turn_vm_host` anew, so one said beside `turn_in_vm` is of what came since,
    /// or of a VM it may be in besides.
    pub fn placed_vm_host(&self, set: Option<NodeId>) -> Option<NodeId> {
        match &self.turn_vm_host {
            Some(PlacedVmHost::On(host)) => Some(host.clone()),
            Some(PlacedVmHost::Unknown) => None,
            None => self.node.clone().or(set),
        }
    }

    /// The providers whose cloud sandboxes its turns are in: the one it lives
    /// in, and the one its turn now is in.
    pub fn sandbox_providers(&self) -> impl Iterator<Item = &SandboxProviderId> {
        self.sandbox_provider.iter().chain(&self.turn_sandbox_provider)
    }

    /// A contact's own conversation: the Assistant talking with someone not
    /// of the owner's tier. The owner's own assistant thread is tagged too,
    /// with the owner's tier, and is not one.
    pub fn contact_conversation(&self) -> bool {
        self.assistant.as_ref().is_some_and(|tag| tag.contact_tier != crate::Tier::Owner)
    }

    /// Whether its harness is known to run isolated from any machine now:
    /// the turn that runs, else the session it left up.
    pub fn runs_isolated(&self) -> bool {
        match self.state {
            ThreadState::Running => self.turn_isolated,
            _ => self.session_isolated,
        }
    }

    /// How its harness's session is kept warm on its node between turns
    /// (`StartTurn::keep_warm`): [`KeepWarm::Primary`] for the owner's own
    /// assistant thread (`owners_assistant`, as `Workspace::assistant_thread`
    /// names it), [`KeepWarm::Pinned`] for a message-assistant session or a
    /// thread a channel opened, else [`KeepWarm::Off`]. A resume of a pinned
    /// one must not wait for a cold start because project threads churned
    /// the node's idle sessions, and the owner's assistant outlasts any
    /// number of pinned conversations.
    pub fn keep_warm(&self, owners_assistant: bool) -> crate::wire::KeepWarm {
        use crate::wire::KeepWarm;
        if owners_assistant {
            KeepWarm::Primary
        } else if self.assistant.is_some() || matches!(self.origin, ThreadOrigin::Channel { .. }) {
            KeepWarm::Pinned
        } else {
            KeepWarm::Off
        }
    }

    /// Whether a project's Hive thread is the member's own, as the app's
    /// `membersDiscussion` (`thread/messageable.ts`) reads it: any but one
    /// an agent opened (`ThreadOrigin::Thread`) or the hub opened
    /// (`ThreadOrigin::Hub`), unless the member took that one as theirs
    /// (the app's `promoted`): pinned it (a reply pins it), a person wrote
    /// in it ([`Thread::joined_at`]), or the turn it took last was theirs
    /// (`turn_by` a member, for a row from before `joined_at` was kept). A
    /// project's Project setup discussion ([`Thread::project_setup`]) is
    /// the member's from the start, whoever made the project.
    /// Until then the app reads it under the project's Agent discussions,
    /// never its Discussions. The one rule the record's Discussion listing,
    /// the hub's project pulse and search, and [`Thread::idle_priority`]
    /// all read.
    pub fn members_discussion(&self) -> bool {
        !matches!(self.origin, ThreadOrigin::Thread { .. } | ThreadOrigin::Hub { .. })
            || self.project_setup
            || self.pinned
            || self.joined_at.is_some()
            || matches!(self.turn_by, Some(Actor::Member { .. }))
    }

    /// A person wrote in it now: [`Thread::joined_at`] is set, unless it
    /// was already. True when it was not.
    pub fn note_joined(&mut self, at: Millis) -> bool {
        if self.joined_at.is_some() {
            return false;
        }
        self.joined_at = Some(at);
        true
    }

    /// A person wrote in it now: [`Thread::last_member_at`] moves on to
    /// `at` (never back), and [`Thread::joined_at`] is set unless it was
    /// already. True when either changed.
    pub fn note_member_message(&mut self, at: Millis) -> bool {
        let last = Some(self.last_member_at.map_or(at, |prev| prev.max(at)));
        let moved = self.last_member_at != last;
        self.last_member_at = last;
        self.note_joined(at) | moved
    }

    /// How its regular parked session ranks on its node when the idle cap
    /// or memory pressure trims (`StartTurn::idle_priority`). Every
    /// [`IdlePriority::Low`] session goes before any open Discussion, so
    /// bouncing across Discussions keeps them warm.
    ///
    /// [`IdlePriority::Low`], whatever else holds: an archived thread, a
    /// helper (only `ParentAs::Helper`: a handoff is a Discussion of its
    /// own), a hidden hub thread (a check-in), a worker the hub dispatched
    /// on an item. Else [`IdlePriority::Normal`] for a conversation someone
    /// is in: an assistant session, a channel's thread, an import, a listed
    /// routine thread, or the member's own Discussion as the app lists it
    /// ([`Thread::members_discussion`]: an agent- or hub-opened one once
    /// pinned or replied in). Everything else (an unlisted routine run, an
    /// agent discussion the member has not taken up) is
    /// [`IdlePriority::Low`].
    pub fn idle_priority(&self) -> crate::wire::IdlePriority {
        use crate::wire::IdlePriority;
        let background = self.state == ThreadState::Archived
            || self.parent.as_ref().is_some_and(|parent| parent.parent_as == ParentAs::Helper)
            || self.origin.is_hidden_hub()
            || self.origin.is_dispatched_worker();
        if background {
            return IdlePriority::Low;
        }
        let interactive = self.assistant.is_some()
            || matches!(
                self.origin,
                ThreadOrigin::Channel { .. } | ThreadOrigin::Import { .. } | ThreadOrigin::Routine { listed: true, .. }
            )
            || (!matches!(self.origin, ThreadOrigin::Routine { .. }) && self.members_discussion());
        if interactive {
            IdlePriority::Normal
        } else {
            IdlePriority::Low
        }
    }

    /// The channel conversation this thread answers on whatever turn
    /// carries it (a wake, a routine's run, an answer told it, another
    /// agent's message): where it replies, for a contact's own
    /// conversation, a thread a channel opened, the owner's own assistant
    /// thread, and a routine's thread bound to the owner's line. None for
    /// any other.
    pub fn standing_channel(&self) -> Option<ReplyOn> {
        let bound = self.assistant.is_some()
            || matches!(self.origin, ThreadOrigin::Channel { .. })
            || matches!(self.origin, ThreadOrigin::Routine { .. });
        self.reply_on.clone().filter(|_| bound)
    }

    /// The queued message the running turn takes, or may be taking: the
    /// one the hub said it handed (`turn_message`), or, while the hub has
    /// not said yet ([`Thread::turn_unsaid`]), the head of the queue, which
    /// it may be handing now. None out of running, or once the node has it.
    /// For what must never touch that message (join onto it, tell into it,
    /// take it off the queue); never for what may go past it.
    pub fn may_take(&self) -> Option<&str> {
        if self.state != ThreadState::Running {
            return None;
        }
        match &self.turn_message {
            Some(message) => Some(message.as_str()),
            None if self.turn_unsaid => self.queued.first().map(|m| m.id.as_str()),
            None => None,
        }
    }

    /// The channel conversation a turn answers, as it starts taking
    /// `message` (none: a turn of the hub's own). A message on a channel:
    /// that conversation (`Thread::channel_turn_of`). The member writing in
    /// the app: none, the app answers, except on a thread that is always a
    /// channel's (a contact's conversation, one a channel opened). Anything
    /// else (the hub, a wake, another agent): what the thread answered on
    /// last, else its standing channel (`Thread::standing_channel`), so a
    /// turn nobody started in the app never asks in Needs you.
    pub fn turn_binding(&self, message: Option<&QueuedMessage>) -> Option<ReplyOn> {
        let always = self.contact_conversation() || matches!(self.origin, ThreadOrigin::Channel { .. });
        match message {
            // A peer's question to a contact's conversation (Assistant Hive
            // Mind S2): answered to the thread that asked, never on the
            // contact's line.
            Some(message) if self.contact_conversation() && self.peer_questions.iter().any(|q| q.id == message.id) => None,
            Some(message) if message.via.is_some() => self.channel_turn_of(message).or_else(|| self.standing_channel().filter(|_| always)),
            Some(message) if matches!(message.by, crate::Actor::Member { .. }) => self.standing_channel().filter(|_| always),
            // A peer-asked turn, carried on or not, binds no line.
            _ if self.peer_turn && self.contact_conversation() => None,
            _ => self.turn_reply_on.clone().or_else(|| self.standing_channel()),
        }
    }

    /// The channel conversation a turn that takes `message` answers, if it
    /// is a channel turn: the member (or the hub carrying on after an
    /// answer given there) writing on a channel, in the group it came in or
    /// to its sender; a contact in their own conversation. A contact's
    /// message on the owner's assistant thread never makes it the
    /// contact's: the owner's channel, if he wrote on one. A message in
    /// the app is no channel turn.
    pub fn channel_turn_of(&self, message: &QueuedMessage) -> Option<ReplyOn> {
        let channel = message.via.as_ref()?;
        let to = match (&message.via_group, &message.via_from) {
            (Some(group), _) => ChannelAddress { kind: "group_id".into(), address: group.clone() },
            (None, Some(from)) => from.clone(),
            (None, None) => return self.reply_on.clone().filter(|on| &on.channel == channel),
        };
        let here = ReplyOn { channel: channel.clone(), to, last_id: message.via_id.clone() };
        match &message.by {
            crate::Actor::Member { .. } | crate::Actor::Hub => Some(here),
            crate::Actor::Outside { .. } if self.contact_conversation() => Some(here),
            crate::Actor::Outside { .. } if self.assistant.is_some() => self.reply_on.clone(),
            _ => None,
        }
    }

    /// What kind of work this thread's sessions are, for Memory.
    pub fn session_context(&self) -> crate::assistant::SessionContext {
        use crate::assistant::SessionContext;
        if self.assistant.is_some() || matches!(self.origin, ThreadOrigin::Channel { .. }) {
            return SessionContext::MessageAssistant;
        }
        // The Hive is told apart by its role, which the record knows: a
        // caller that has it upgrades `project` to `hive`.
        match &self.project {
            Some(_) => SessionContext::Project,
            None => SessionContext::Direct,
        }
    }
}

/// Several integrations of one kind could serve a thread, none scoped
/// closer: all are offered until the member says which it uses
/// (`thread.integration_choose`), unasked. An earlier hub asked him itself
/// (`hub.integration_ask`); those asks still open are withdrawn at start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationChoice {
    /// The kind, as the hub names it in its offers (`Offer.kind`).
    pub kind: String,
    /// The integrations it was among when it was made, less any removed
    /// since, sorted. The choice holds while the one chosen is still level
    /// for the thread, a new one of the kind or not; removed, the choice
    /// goes.
    pub among: Vec<Integration>,
    /// The ask an earlier hub raised on the thread about it, if one was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<AskId>,
    /// The one the member chose; empty until he says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chosen: Option<Integration>,
}

impl Thread {
    /// The integration the member chose for this thread among these of
    /// one kind, if he chose among exactly these.
    pub fn integration_chosen(&self, kind: &str, among: &[Integration]) -> Option<&Integration> {
        let mut among = among.to_vec();
        among.sort();
        among.dedup();
        self.integration_choices
            .iter()
            .find(|choice| choice.kind == kind && choice.among == among)
            .and_then(|choice| choice.chosen.as_ref())
    }

    /// Where a turn's answer went out under older hubs, which sent it by
    /// themselves. Nothing sends a turn's answer now.
    #[deprecated(note = "a thread sends on a channel only with `channel.send`; nothing sends a turn's answer by itself")]
    pub fn reply_due(&self, turn: &TurnId) -> Option<&ReplyOn> {
        let last = self.last_turn.as_ref().map(|over| &over.turn);
        if last != Some(turn) || self.reply_sent.as_ref() == Some(turn) {
            return None;
        }
        self.reply_on.as_ref()
    }
}

/// How long a thread that wrote to a contact waits for their answer: what
/// they send on that channel within it comes to the thread, once.
pub const REPLY_WINDOW: Millis = 24 * 60 * 60 * 1000;
/// The most times a thread names one contact in a send on a channel
/// before the member writes in it again: two agents never write to each
/// other without end. Replies in the contact's own conversation are held
/// only by [`MOST_SENDS_AN_HOUR`].
pub const MOST_SENDS_SINCE_MEMBER: u32 = 8;
/// The most messages sent to one contact on a channel in an hour, by every
/// thread together.
pub const MOST_SENDS_AN_HOUR: usize = 30;

/// A contact a thread wrote to on a channel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WroteTo {
    pub channel: String,
    pub contact: ContactId,
    /// When it last wrote to them.
    pub at: Millis,
    /// Since when it waits for their answer, after a send that named them;
    /// none once it came. What they send on the channel within
    /// [`REPLY_WINDOW`] of it comes to this thread, the first time only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub awaiting: Option<Millis>,
    /// How many times it named them in a send since the member last wrote
    /// in this thread. A reply in their own conversation does not count.
    #[serde(default)]
    pub since_member: u32,
    /// When it wrote to them in the last hour, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent: Vec<Millis>,
    /// How this was before the last send, so a send of which nothing went
    /// out is undone (`hub.channel_send_failed`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<WroteBefore>,
}

/// A contact's row in `wrote_to` before a send: none of it when the send
/// made the row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WroteBefore {
    /// The `channel.send` command.
    pub send: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub awaiting: Option<Millis>,
    #[serde(default)]
    pub since_member: u32,
}

/// How many messages heard on channels a thread keeps the ids of.
pub const HEARD_MOST: usize = 128;

/// A message a thread heard on a channel, by the provider's id, and the
/// conversation it came in on: the sender's address 1:1, the group's
/// (`group_id`) in a group. With a short preview of its words, where it
/// had any ([`preview_of`]): what a reply to it is told it answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HeardMessage {
    pub channel: String,
    pub to: ChannelAddress,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

/// The most messages a thread keeps as sent (`Thread::sent`).
pub const SENT_MOST: usize = 128;

/// A message a thread sent on a channel that went out, by the provider's
/// id, and the address it went to (a group's `group_id` in a group). With
/// a short preview of its words, where the hub gave one, and when it went
/// out (none on a row noted before that was kept). Every thread's, routine
/// runs' included, is what a reply on the line is matched against across
/// threads, as the reader may see them (the hub's `sent_across`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SentMessage {
    pub id: String,
    pub channel: String,
    pub to: ChannelAddress,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Millis>,
}

/// Whether a message noted on `channel` in conversation `at` is the one
/// `to` names: the same line, the same kind of conversation and the same
/// person or group (`same_handle`).
fn same_conversation(channel: &str, at: &ChannelAddress, on: &str, to: &ChannelAddress) -> bool {
    let group = |at: &ChannelAddress| at.kind == "group_id";
    channel == on && group(at) == group(to) && crate::assistant::same_handle(at, to)
}

impl SentMessage {
    /// Whether it went into this conversation: the same line, the same
    /// kind of conversation and the same person or group (`same_handle`).
    pub fn went_to(&self, channel: &str, to: &ChannelAddress) -> bool {
        same_conversation(&self.channel, &self.to, channel, to)
    }
}

impl Thread {
    /// A message it sent, by the provider's id: where it went.
    pub fn sent_message(&self, id: &str) -> Option<&SentMessage> {
        self.sent.iter().rev().find(|sent| sent.id == id)
    }

    /// Notes a message it sent that went out, keeping the newest
    /// [`SENT_MOST`], with a preview of its words if the hub gave one and
    /// when it went out.
    pub fn note_sent(&mut self, channel: &str, to: &ChannelAddress, id: &str, preview: Option<String>, at: Option<Millis>) {
        self.sent.retain(|sent| !(sent.channel == channel && sent.id == id));
        self.sent.push(SentMessage { id: id.to_owned(), channel: channel.to_owned(), to: to.clone(), preview, at });
        let over = self.sent.len().saturating_sub(SENT_MOST);
        self.sent.drain(..over);
    }

    /// Whether it heard a message of this id in this conversation: the
    /// same line, the same kind of conversation and the same person or
    /// group (`same_handle`).
    pub fn heard_from(&self, channel: &str, to: &ChannelAddress, id: &str) -> bool {
        self.heard.iter().any(|heard| heard.id == id && same_conversation(&heard.channel, &heard.to, channel, to))
    }

    /// Whether it sent a message of this id into this conversation that
    /// went out, as [`Thread::heard_from`] matches one.
    pub fn sent_in(&self, channel: &str, to: &ChannelAddress, id: &str) -> bool {
        self.sent_message_in(channel, to, id).is_some()
    }

    /// The message of this id it sent into this conversation that went
    /// out, as [`Thread::sent_in`] finds it: the newest noted.
    pub fn sent_message_in(&self, channel: &str, to: &ChannelAddress, id: &str) -> Option<&SentMessage> {
        self.sent.iter().rev().find(|sent| sent.id == id && sent.went_to(channel, to))
    }

    /// The preview of a message heard or sent in this conversation, by the
    /// provider's id: none for one it does not keep, or kept with none.
    pub fn message_preview(&self, channel: &str, to: &ChannelAddress, id: &str) -> Option<&str> {
        let heard = self.heard.iter().rev().filter(|heard| heard.id == id && same_conversation(&heard.channel, &heard.to, channel, to)).find_map(|heard| heard.preview.as_deref());
        heard.or_else(|| self.sent.iter().rev().filter(|sent| sent.id == id && same_conversation(&sent.channel, &sent.to, channel, to)).find_map(|sent| sent.preview.as_deref()))
    }

    /// Notes a message heard on a channel, keeping the newest
    /// [`HEARD_MOST`], with a preview of its words where it had any. The
    /// same id heard in another conversation there is kept beside it: a
    /// line may count its ids per chat, and each is its own message.
    pub fn hear(&mut self, channel: &str, to: &ChannelAddress, id: &str, preview: Option<String>) {
        self.heard.retain(|heard| !(heard.id == id && same_conversation(&heard.channel, &heard.to, channel, to)));
        self.heard.push(HeardMessage { channel: channel.to_owned(), to: to.clone(), id: id.to_owned(), preview });
        let over = self.heard.len().saturating_sub(HEARD_MOST);
        self.heard.drain(..over);
    }
}

/// A channel and an address on it, where a thread's reply goes out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReplyOn {
    pub channel: String,
    pub to: ChannelAddress,
    /// The provider's id of the last message that came in from there: what
    /// a reaction with no message named is about. Never a reaction's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_id: Option<String>,
}

/// How far a member's direct instruction is carried down (and back up)
/// a lineage of helpers and children: past it, none is carried.
pub const LINEAGE_DEPTH_MOST: u8 = 4;

/// A member's direct, unambiguous instruction a thread's turn acts on:
/// what lets it apply a setting he could apply himself without asking him
/// again. Carried only on the same request (his message, its job's end,
/// its helpers, a peer's answer, his answer to its ask), never by a
/// routine, a timer, a watch, a contact or an unsolicited peer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DirectAuth {
    pub member: MemberId,
    /// 0 on the thread the member messaged; one more on each helper or
    /// child it is carried to, at most [`LINEAGE_DEPTH_MOST`].
    #[serde(default)]
    pub depth: u8,
    /// The thread the member gave the instruction in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_thread: Option<ThreadId>,
}

impl DirectAuth {
    /// The member's own word, on `thread`.
    pub fn of(member: MemberId, thread: &ThreadId) -> DirectAuth {
        DirectAuth { member, depth: 0, root_thread: Some(thread.clone()) }
    }

    /// Carried one deeper (a helper or a child of `from`), if within
    /// [`LINEAGE_DEPTH_MOST`].
    pub fn down(&self, from: &ThreadId) -> Option<DirectAuth> {
        (self.depth < LINEAGE_DEPTH_MOST).then(|| DirectAuth {
            member: self.member.clone(),
            depth: self.depth + 1,
            root_thread: self.root_thread.clone().or_else(|| Some(from.clone())),
        })
    }

    /// Carried back up to the parent: None from the thread the member
    /// messaged himself (depth 0), whose parent he never told.
    pub fn up(&self) -> Option<DirectAuth> {
        Some(DirectAuth { member: self.member.clone(), depth: self.depth.checked_sub(1)?, root_thread: self.root_thread.clone() })
    }
}

/// The member's word a helper whose answer waits for the last of all
/// carried up when it ended ([`Thread::helper_answers_pending_directed`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HelperDirected {
    pub helper: ThreadId,
    pub directed_by: DirectAuth,
}

/// A question one thread asked another directly. Hive is not told.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PeerQuestion {
    /// Unique within the workspace.
    pub id: String,
    pub from: ThreadId,
    /// The asker's turn the answer goes back into.
    #[serde(default)]
    pub turn: Option<TurnId>,
    pub text: String,
    pub at: Millis,
    /// The asker's turn waits for it.
    #[serde(default)]
    pub blocking: bool,
    /// The member's direct instruction the asker's turn carried: given
    /// back only to the asker with the answer, never to the thread asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asker_directed_by: Option<DirectAuth>,
}

/// What a waiting turn waits on: the question, the thread asked, and until
/// when; then it goes on told there is no answer yet. A wait asked with no
/// time of its own has [`PeerWait::NO_END`]: it ends only with the answer,
/// the question coming back, or the turn's end.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PeerWait {
    pub question: String,
    pub thread: ThreadId,
    pub until: Millis,
}

impl PeerWait {
    /// The `until` of a wait with no end of its own: never due. A time, not
    /// a missing one, so a row written with it reads in every version.
    pub const NO_END: Millis = Millis::MAX;

    /// When the wait runs out, if ever.
    pub fn ends(&self) -> Option<Millis> {
        (self.until != Self::NO_END).then_some(self.until)
    }
}

/// The longest one blocking `thread_ask_peer` call is held, whatever the
/// wait it asked for: under every harness's own ceiling for a tool call.
/// A longer wait (or one with no end) goes on in the record past it: the
/// call answers that the turn still waits, and asking the same again waits
/// on the same question.
pub const PEER_CALL_MOST: Millis = 20 * 60_000;

/// How a turn ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HowEnded {
    Completed,
    Interrupted,
    Failed,
}

impl HowEnded {
    pub fn as_str(self) -> &'static str {
        match self {
            HowEnded::Completed => "completed",
            HowEnded::Interrupted => "interrupted",
            HowEnded::Failed => "failed",
        }
    }
}

/// Whom a turn cut short while its thread waited for a resource was for,
/// kept until the turn that carries it on is wanted ([`Thread::cut_for`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CutFor {
    pub by: Actor,
    /// The models the member tagged that the cut turn was granted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted_models: Vec<crate::mention::TurnMention>,
    /// The id of the cut turn's carry-on in the thread's queue: the hub's,
    /// put back first (`hub.steer_folded` with `front`), or the member's
    /// message put back before the cut (`failed-`). None until it is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The member's direct instruction the cut turn carried, for its
    /// carry-on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directed_by: Option<DirectAuth>,
}

/// A turn that has ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TurnOver {
    pub turn: TurnId,
    pub how: HowEnded,
    /// Why, for a turn that was interrupted or failed.
    #[serde(default)]
    pub reason: Option<String>,
    pub at: Millis,
    /// Where it ran, or may have been tried, as it started
    /// ([`Thread::turn_tried`]) and as it ended: what who is told `reason` is
    /// weighed by, beside where its thread runs now, which may have been moved
    /// since, or a provider of it removed. Kept for a turn that did not
    /// complete or says why; empty on one from before it was kept. Told to the
    /// member alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tried: Vec<crate::targets::ExecTarget>,
}

/// The two steps of a turn that went quiet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Quiet {
    pub turn: TurnId,
    pub nudged_at: Millis,
    #[serde(default)]
    pub stuck_at: Option<Millis>,
}

/// A member and a row, with the revision they last saw and when.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Seen {
    pub member: MemberId,
    /// The row seen. For a list, the workspace's list by its name
    /// ([`SeenList::row`]).
    pub row: RowRef,
    pub seen_rev: Revision,
    /// When they last saw it, so a client can say what was opened lately.
    #[serde(default)]
    pub at: Millis,
    /// A list the member has seen up to `seen_rev`: what is newer is unread
    /// on every device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<SeenList>,
    pub rev: Revision,
    pub created_rev: Revision,
}

// --------------------------------------------------------------------- wake

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WakeTarget {
    Item { item: ItemId },
    Thread { thread: ThreadId },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WakeState {
    Pending,
    Fired,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Wake {
    pub id: WakeId,
    pub target: WakeTarget,
    #[serde(default)]
    pub due_at: Option<Millis>,
    /// The name of an event that fires it.
    #[serde(default)]
    pub event: Option<String>,
    pub state: WakeState,
    #[serde(default)]
    pub fired_at: Option<Millis>,
    /// The routine whose run set it: what it wakes is that run's doing too
    /// (invariant 9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_routine: Option<RoutineId>,
    /// Made with the hub's local key alone while a device was paired, or by
    /// a thread whose turns go back to it ([`Thread::local_key`]): the
    /// thread it wakes is one too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local_key: bool,
    pub rev: Revision,
    pub created_rev: Revision,
}

// ---------------------------------------------------------- routine and run

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RoutineState {
    Proposed,
    On,
    Off,
    Test,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Reads {
    pub connection: ConnectionId,
    /// What in it, as the connection understands it.
    #[serde(default)]
    pub what: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AtTimes {
    /// Min past 00:00 (540=09:00).
    pub times: Vec<u32>,
    /// Empty means every day.
    #[serde(default)]
    pub days: Vec<Weekday>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RoutineWhen {
    /// An interval, in milliseconds.
    Every {
        interval: Millis,
    },
    At {
        at: AtTimes,
    },
    /// A record event by name (`item.closed`).
    // Never `run.*` or `routine.*`, nor an event a routine's run made
    // (invariant 9). Events debounce (`debounce_ms`, 5 s when left out) and,
    // with `coalesce`, fold into one run; else extra ones are dropped.
    On {
        event: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        filter: Option<crate::routine_script::RoutineEventFilter>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        debounce_ms: Option<u64>,
        #[serde(default = "yes")]
        coalesce: bool,
    },
    Manual,
    // A supervised program on a node: each line it prints is an event that
    // sets the routine off. Nothing calls in: the node runs it and reports.
    Watch(crate::routine_script::RoutineWatch),
    // One of an integration's `triggers[]` (an outbound `stream` or a cursor
    // `poll`, never a webhook), run on the node that keeps its profile, or
    // by the hub for a hosted server's (`remote_mcp`): each event sets the
    // routine off as a watcher's line does. In the
    // routine tools' schemas; each field's default and rules are documented
    // in `docs/plugins/integration.md` ("Routines: the trigger and gate JSON
    // shapes").
    IntegrationTrigger(crate::routine_script::IntegrationTriggerWatch),
}

impl RoutineWhen {
    /// An `on` routine with nothing but its event's name.
    pub fn on(event: impl Into<String>) -> RoutineWhen {
        RoutineWhen::On { event: event.into(), filter: None, debounce_ms: None, coalesce: true }
    }

    /// Whether events set it off (`on` or `watch`), rather than a clock or
    /// a hand.
    pub fn by_event(&self) -> bool {
        matches!(self, RoutineWhen::On { .. } | RoutineWhen::Watch(_) | RoutineWhen::IntegrationTrigger(_))
    }

    /// Whether a node supervises what sets it off: a watcher, or an
    /// integration's trigger. Either says how it stands (`watch`).
    pub fn supervised(&self) -> bool {
        matches!(self, RoutineWhen::Watch(_) | RoutineWhen::IntegrationTrigger(_))
    }

    /// The integration trigger it waits on, when it is one.
    pub fn integration_trigger(&self) -> Option<&crate::routine_script::IntegrationTriggerWatch> {
        match self {
            RoutineWhen::IntegrationTrigger(trigger) => Some(trigger),
            _ => None,
        }
    }

    /// The least time between two starts: its debounce for one set off by
    /// events, else a minute.
    pub fn start_floor(&self) -> Millis {
        match self {
            RoutineWhen::On { debounce_ms, .. } => crate::routine_script::debounce_or_default(*debounce_ms) as Millis,
            RoutineWhen::Watch(watch) => crate::routine_script::debounce_or_default(watch.debounce_ms) as Millis,
            RoutineWhen::IntegrationTrigger(trigger) => crate::routine_script::debounce_or_default(trigger.debounce_ms) as Millis,
            _ => ROUTINE_ONCE_A_MINUTE,
        }
    }

    /// Whether events that come in its wait fold into one run.
    pub fn coalesces(&self) -> bool {
        match self {
            RoutineWhen::On { coalesce, .. } => *coalesce,
            RoutineWhen::Watch(watch) => watch.coalesce,
            RoutineWhen::IntegrationTrigger(trigger) => trigger.coalesce,
            _ => false,
        }
    }
}

/// The least time between two starts of a routine on a clock, or run by
/// hand.
pub const ROUTINE_ONCE_A_MINUTE: Millis = 60_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RoutineDoes {
    /// What it reads becomes items, under a named outcome or as Hive
    /// decides.
    File {
        #[serde(default)]
        outcome: Option<OutcomeId>,
    },
    /// Starts a turn with a text, in a named thread or a fresh one, as a role.
    Turn {
        text: String,
        /// Older form of `to: {kind: "thread"}`.
        #[serde(default)]
        thread: Option<ThreadId>,
        #[serde(default)]
        role: Option<RoleId>,
        /// Where each run goes: a new, the same or a named thread or task.
        #[serde(default, skip_serializing_if = "RoutineTarget::is_default")]
        to: RoutineTarget,
        /// The member's model for a thread it starts. Outside a project only:
        /// a project's runs as its Hive.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        /// The harness that runs `model`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        harness: Option<String>,
        /// The effort it asks of the model, said in each run's message.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
        /// The speed (service tier) a thread it starts asks. None: `standard`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        speed: Option<String>,
    },
    /// Its result is an event that items wait on or close on.
    Check { name: String },
    /// Runs a program on a node; wakes `on_error` only if it fails.
    // Its timeout left out is a minute. `env_secrets` gives a kept secret
    // under a variable of another name (`GH_TOKEN` -> `github-token`).
    Script {
        script: crate::routine_script::RoutineScript,
        #[serde(default, skip_serializing_if = "crate::routine_script::RoutineRunsOn::is_default")]
        runs_on: crate::routine_script::RoutineRunsOn,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        env_keys: Vec<String>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        env_secrets: BTreeMap<String, String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on_error: Option<crate::routine_script::ScriptErrorWake>,
    },
}

impl RoutineDoes {
    /// A turn with a text and nothing else: a fresh thread each run.
    pub fn turn(text: impl Into<String>) -> RoutineDoes {
        RoutineDoes::Turn { text: text.into(), thread: None, role: None, to: RoutineTarget::NewThread, model: None, harness: None, effort: None, speed: None }
    }

    /// Where a turning routine's runs go: `to`, or the thread it names
    /// the older way. None for a routine that does not turn.
    /// A script's routine goes where its `on_error` wakes: the thread it
    /// names, else a new one; None when it wakes nobody.
    pub fn target(&self) -> Option<RoutineTarget> {
        match self {
            RoutineDoes::Turn { thread: Some(thread), to: RoutineTarget::NewThread, .. } => Some(RoutineTarget::Thread { thread: thread.clone() }),
            RoutineDoes::Turn { to, .. } => Some(to.clone()),
            RoutineDoes::Script { on_error: Some(wake), .. } => Some(match &wake.thread {
                Some(thread) => RoutineTarget::Thread { thread: thread.clone() },
                None => RoutineTarget::NewThread,
            }),
            _ => None,
        }
    }

    /// Whether the record runs it itself, on its schedule or when set
    /// off: a turn, or a script the hub runs on a node. One that reads
    /// through a connection or reports a check is run by the hub's reader.
    pub fn runs_here(&self) -> bool {
        matches!(self, RoutineDoes::Turn { .. } | RoutineDoes::Script { .. })
    }

    /// Whether it runs a program.
    pub fn is_script(&self) -> bool {
        matches!(self, RoutineDoes::Script { .. })
    }

    /// The one thread it always turns in, when it names one.
    pub fn named_thread(&self) -> Option<ThreadId> {
        match self.target() {
            Some(RoutineTarget::Thread { thread }) => Some(thread),
            _ => None,
        }
    }
}

// Where a turning routine's runs go. Not in the schema: `to` says it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RoutineTarget {
    /// A fresh thread each run; in a project, a new discussion with Hive.
    #[default]
    NewThread,
    /// The thread its last run went to while it is there, else a new one.
    SameThread,
    /// One named thread, or a discussion with the project's Hive.
    Thread { thread: ThreadId },
    /// A new task each run, under an outcome or unfiled in the project.
    NewTask {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outcome: Option<OutcomeId>,
    },
    /// The same task each run, reopened when done; the first run files it.
    SameTask {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outcome: Option<OutcomeId>,
    },
    /// One named task, reopened when it is done.
    Task { item: ItemId },
}

impl RoutineTarget {
    pub fn is_default(&self) -> bool {
        *self == RoutineTarget::NewThread
    }

    /// Whether runs go to a task rather than a thread.
    pub fn is_task(&self) -> bool {
        matches!(self, RoutineTarget::NewTask { .. } | RoutineTarget::SameTask { .. } | RoutineTarget::Task { .. })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RoutineEnds {
    Never,
    On { date: Millis },
    After { runs: u32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct QuietHours {
    /// Minutes after midnight.
    pub from: u32,
    pub to: u32,
}

impl QuietHours {
    /// Whether a minute after midnight is inside: `from` up to `to`, across
    /// midnight when `to` comes first.
    pub fn holds(&self, minute: u32) -> bool {
        if self.from <= self.to {
            minute >= self.from && minute < self.to
        } else {
            minute >= self.from || minute < self.to
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RoutineSettings {
    /// Re-read this far back (ms), for tools that show things late.
    #[serde(default)]
    pub look_back: Option<Millis>,
    /// Start from now and file nothing on the first run.
    #[serde(default)]
    pub first_run: bool,
    /// Do nothing while last time's task or turn is open.
    #[serde(default)]
    pub skip_if_open: bool,
    #[serde(default)]
    pub quiet: Option<QuietHours>,
    pub ends: RoutineEnds,
    #[serde(default)]
    pub place: Option<PlaceId>,
    /// Where its threads run: `sandbox:<provider>`, `vm:<node>` or
    /// `node:<node>`. Left out: as new threads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<crate::targets::ExecTarget>,
    // Set when it is proposed, and shown in the proposal. (Said in a `//`
    // comment, not a doc comment: its type says what a model needs, and
    // every routine tool's budget is tight, `hub/tests/tool_budgets.rs`.)
    #[serde(default, skip_serializing_if = "RoutineLimits::is_empty")]
    pub limits: RoutineLimits,
    /// Tokens to clear context at
    ///
    /// The context a routine's thread may reach before its next run clears
    /// it in place. Left out: [`ROUTINE_SAME_THREAD_MAX_CONTEXT_DEFAULT`], or 80% of the
    /// model's long-context price cliff when that is lower
    /// ([`crate::usage::routine_same_thread_max_context_default`]), for a
    /// `same_thread` routine; none for a named thread. At least
    /// [`ROUTINE_MAX_CONTEXT_MIN`].
    // Said to a model as a plain integer (not "integer or null") and in a
    // few words: every routine tool is near its ceiling
    // (`hub/tests/tool_budgets.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "u64")]
    pub max_context_tokens: Option<u64>,
}

/// The context a `same_thread` routine's thread may reach before its next
/// run clears it in place, when the routine sets none and the model has
/// no lower long-context price cliff.
pub const ROUTINE_SAME_THREAD_MAX_CONTEXT_DEFAULT: u64 = 120_000;
/// The least `max_context_tokens` a routine may set.
pub const ROUTINE_MAX_CONTEXT_MIN: u64 = 1_000;

impl Default for RoutineSettings {
    fn default() -> Self {
        Self {
            look_back: None,
            first_run: false,
            skip_if_open: false,
            quiet: None,
            ends: RoutineEnds::Never,
            place: None,
            target: None,
            limits: RoutineLimits::default(),
            max_context_tokens: None,
        }
    }
}

/// How far it goes on its own. A limit reached stops it quietly; only failed
/// runs in a row ask.
///
/// How far a routine goes on its own. Reaching a limit stops it quietly:
/// its run log says which, and nobody is asked. Only failed runs, one after
/// another, ask (see `ROUTINE_FAILURES_ASK`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RoutineLimits {
    /// Most wakes in any 24 hours; reached, it waits. `routine.run_now` is not
    /// a wake.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_day: Option<u32>,
    /// After this many runs since last turned on, it turns off until turned on
    /// again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint: Option<u32>,
    /// Runs in all. Reached, it turns off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cap: Option<u32>,
}

/// The wakes a day a proposed routine is given when its proposal sets none.
pub const ROUTINE_WAKES_A_DAY: u32 = 24;
/// Failed runs in a row after which a routine turns off and asks: its
/// project's Hive, or outside a project the thread that proposed it.
pub const ROUTINE_FAILURES_ASK: u32 = 3;
/// How long a routine's runs may keep failing for its machine's sake alone
/// ([`RoutineInfraFailing`]) before the member is told, once. It stays on.
pub const ROUTINE_INFRA_NOTICE_AFTER: Millis = 24 * 60 * 60 * 1000;

/// Ongoing infrastructure failures on a routine (node offline, updating,
/// disconnected, or unresponsive). Tracked apart from `failures` so
/// transient faults never auto-disable the routine, while prolonged outages
/// (>= 24h) still alert the member once without turning it off.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RoutineInfraFailing {
    /// When the first of these failed runs in a row ended.
    pub since: Millis,
    /// Failed runs in a row, its machine's fault alone.
    #[serde(default, deserialize_with = "crate::command::null_as_default")]
    pub count: u32,
    /// When the member was told, once for this stretch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noticed_at: Option<Millis>,
}

impl RoutineLimits {
    pub fn is_empty(&self) -> bool {
        self.per_day.is_none() && self.checkpoint.is_none() && self.cap.is_none()
    }

    /// The limits in words, for the proposal: "Wakes 24 times a day at
    /// most, a checkpoint every 50 runs, 500 runs in all".
    pub fn words(&self) -> String {
        let times = |n: u32| if n == 1 { "once".to_owned() } else { format!("{n} times") };
        let runs = |n: u32| if n == 1 { "1 run".to_owned() } else { format!("{n} runs") };
        let mut out = Vec::new();
        if let Some(n) = self.per_day {
            out.push(format!("wakes {} a day at most", times(n)));
        }
        if let Some(n) = self.checkpoint {
            out.push(format!("a checkpoint every {}", runs(n)));
        }
        if let Some(n) = self.cap {
            out.push(format!("{} in all", runs(n)));
        }
        let mut line = out.join(", ");
        if let Some(first) = line.get(..1) {
            line = first.to_uppercase() + &line[1..];
        }
        line
    }
}

/// Anything that starts work without someone typing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Routine {
    pub id: RoutineId,
    /// The workspace or a project.
    pub scope: Scope,
    pub name: String,
    pub state: RoutineState,
    /// Why it exists, and when it is off, what would turn it on.
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub reads: Option<Reads>,
    pub when: RoutineWhen,
    pub does: RoutineDoes,
    #[serde(default)]
    pub settings: RoutineSettings,
    /// Where it stopped reading. Private to the routine. For an
    /// integration trigger, whose cursor its node keeps, the mark of its
    /// last reset (`routine.reset_position`): a node that kept another
    /// starts that trigger's cursor and seen items afresh.
    #[serde(default)]
    pub position: Option<String>,
    /// The run going now, if one is. A routine runs once at a time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running: Option<OpenRun>,
    /// When its last run started.
    #[serde(default)]
    pub last_started: Option<Millis>,
    /// How many runs it has made, missed and test runs aside.
    #[serde(default)]
    pub runs: u32,
    /// Failed runs in a row.
    #[serde(default)]
    pub failures: u32,
    /// Runs failing in a row for its machine's sake alone, never counted in
    /// `failures`: kept so a day of them tells the member once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub infra_failing: Option<RoutineInfraFailing>,
    /// Live runs ended since it was last turned on or put in test (either
    /// starts it over; a test run never counts): for its checkpoint, and,
    /// once it is turned off, for whether placing what its run lets go of
    /// may still be left to the project's own check-in.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub since_on: u32,
    /// When it last reached its wakes for the day, so the run log says so
    /// once a day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limited: Option<Millis>,
    /// The thread its proposal was accepted in, which hears when it keeps
    /// failing outside a project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposed_in: Option<ThreadId>,
    /// What it needs to run: a place, a connection or an account (and an
    /// item, for a one-off routine).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waits_on: Vec<Wait>,
    /// A run that fell due while a wait was open: it runs once when the
    /// waits clear.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<RunHeld>,
    /// An Assistant routine: its one owner (`You` or one contact) and the
    /// line it writes on. No one else runs it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assistant: Option<crate::assistant::RoutineOwner>,
    /// The thread its last run went to, for `same_thread`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_thread: Option<ThreadId>,
    /// The task its last run filed or reopened, for `same_task`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_item: Option<ItemId>,
    /// When the hub runs it next, by its schedule. None for one that runs
    /// only when asked, or is off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_at: Option<Millis>,
    /// A check run before each run, whatever sets it off: it says whether
    /// the run goes ahead, and what it is given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate: Option<crate::routine_script::RoutineGate>,
    /// Made with the hub's local key alone while a device was paired, or by
    /// a thread whose turns go back to it ([`Thread::local_key`]): what
    /// it says is no more than that key's word. Cleared once what it does is
    /// said anew by a way that proves the member.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local_key: bool,
    /// How its watcher stands, for a routine that watches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watch: Option<crate::routine_script::RoutineWatchHealth>,
    /// Runs its gate skipped today (the workspace's day), apart from its
    /// runs: a skip wakes nobody and uses no wake.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub skips_today: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_skip_at: Option<Millis>,
    /// When it last did something real: a run that started past its gate
    /// (or with none, or in test, gate or not), a gate that let a run
    /// through, a run that ended, failed, was missed or abandoned, or a
    /// run's turn that failed or recovered. A clean gate skip, a gate still
    /// checking, or a run that failed only for its node's or the hub's sake
    /// (`Run::infra`) leaves it be, so none of them wakes a check-in. Kept by
    /// the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_active_at: Option<Millis>,
    /// Events that came while it waited out its debounce or a run, folded
    /// into one run that starts at `next_at`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<crate::routine_script::RunTrigger>,
    pub rev: Revision,
    pub created_rev: Revision,
}

impl Routine {
    pub fn open_waits(&self) -> impl Iterator<Item = &Wait> {
        self.waits_on.iter().filter(|w| w.open())
    }

    /// Whether it runs a program anywhere: a watcher, a gate or a script.
    pub fn runs_scripts(&self) -> bool {
        self.when.supervised() || self.gate.is_some() || self.does.is_script()
    }
}

/// A run held back by an open wait. The ticks missed while held make one
/// run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RunHeld {
    /// When the first run fell due.
    pub since: Millis,
    /// What it waited on.
    pub on: Vec<WaitOn>,
    /// The runs that fell due while held, the first among them.
    #[serde(default)]
    pub ticks: u32,
    /// When its waits cleared: the run is due now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub released: Option<Millis>,
    /// The ask the member was sent once the hold outlasted the project's
    /// silence timeout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<AskId>,
}

/// A routine's run while it goes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OpenRun {
    pub run: RunId,
    pub started: Millis,
    /// A test run records what it would do and changes nothing.
    #[serde(default)]
    pub test: bool,
    /// What it waits on the hub for: its gate, or its script. None: it is
    /// sent and ends in the same step, or the hub's reader runs it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<crate::routine_script::RunStage>,
    /// When it began waiting at `stage`: a gate or a script is cut by how
    /// long it has waited there, not by how long the whole run has gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage_since: Option<Millis>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RunResult {
    Ok,
    Failed,
    Missed,
    Test,
    /// Its gate said there was nothing to do: nobody was woken, and it is
    /// not one of its wakes.
    Skipped,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RunCounts {
    pub looked_at: u32,
    pub filed: u32,
    pub joined: u32,
    pub skipped: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Run {
    pub id: RunId,
    pub routine: RoutineId,
    pub started: Millis,
    #[serde(default)]
    pub ended: Option<Millis>,
    #[serde(default)]
    pub result: Option<RunResult>,
    #[serde(default)]
    pub counts: RunCounts,
    /// One line.
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub error: Option<String>,
    /// The items it touched.
    #[serde(default)]
    pub items: Vec<ItemId>,
    /// For a run that was held: on what, from when, and how many runs it
    /// stands for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<RunHeld>,
    /// Asked for with `routine.run_now`: not one of its wakes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asked: bool,
    /// What it came to: gone ahead, skipped by its gate, its script's
    /// ending, or where it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<crate::routine_script::RoutineRunOutcome>,
    /// The event that set it off, for a routine set off by events.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<crate::routine_script::RunTrigger>,
    /// What its gate printed, given to what it does (cut to 64 KiB).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate_output: Option<String>,
    /// It ended because its node or the hub could not run it (asleep,
    /// offline, disconnected, updating, a hub restart, or unresponsive), not
    /// for a fault of its own check or script: it counts against neither its
    /// failures nor a check-in's or a review's inactivity, the client reads
    /// it as interrupted, and a day of them in a row tells the member once
    /// ([`Routine::infra_failing`]). Kept by the hub; a missing or null
    /// value reads as false.
    #[serde(default, deserialize_with = "crate::command::null_as_default", skip_serializing_if = "std::ops::Not::not")]
    #[schemars(skip)]
    pub infra: bool,
    /// Where the turn of a run that failed ran, or may have been tried, as it
    /// failed: what who is told its `error` is weighed by, wherever its
    /// routine or its thread is set to run since, and wherever a later run
    /// did. Empty on a run that has not failed, or went well after all, on one
    /// that sends no turn, and on one from before it was kept: weighed then by
    /// where its routine runs now. Told to the member alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tried: Vec<crate::targets::ExecTarget>,
    pub rev: Revision,
    pub created_rev: Revision,
}

// ------------------------------------------------------------------- recall

/// A question asked of Memory, by the member or by a thread, and what it
/// answered, with what the answer came from. Listed newest first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Recall {
    pub id: RecallId,
    pub question: String,
    /// The member, or a thread.
    pub by: Actor,
    pub at: Millis,
    pub answer: String,
    /// What the answer came from.
    #[serde(default)]
    pub from: Vec<RecalledFrom>,
    /// Whose each source is, in the order of `from`: every item Memory
    /// serves is attributed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attributions: Vec<crate::assistant::Attribution>,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// One thing an answer of Memory came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RecalledFrom {
    /// A thread's transcript, from one piece to another.
    Thread {
        thread: ThreadId,
        #[serde(default)]
        from_seq: Option<u64>,
        #[serde(default)]
        to_seq: Option<u64>,
    },
    /// A past session in a source, which has no thread.
    Session {
        node: NodeId,
        path: String,
        session: String,
    },
    Page {
        page: PageId,
    },
    Rule {
        rule: RuleId,
    },
}

/// Who a channel answers and where their messages go. Keyed by channel and
/// who it matches.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelRule {
    pub channel: String,
    /// Who it matches, as the channel understands it.
    pub matches: String,
    /// Where their messages go. Who answers is that project's Hive, or
    /// with none the channel's assistant.
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default)]
    pub place: Option<PlaceId>,
    pub on: bool,
    /// Reply policy, as a free string.
    #[serde(default)]
    pub reply: String,
    pub rev: Revision,
    pub created_rev: Revision,
}
