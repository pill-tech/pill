//! The reads offered beside the commands: queries that change nothing.
//!
//! Most of the record a thread needs reaches it with its work. A message
//! board does not: nothing on it is pushed to anyone, so a thread that
//! wants it reads it. Each read here is offered to threads as a tool (its
//! name with the dot made an underscore, like a command's), answered on the
//! hub's socket (`pill-hub read <name>`), and asked by a client through the
//! feed's `get`. One list, so none of the three can have a read the others
//! lack.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::rows::Revision;
use crate::ids::{Millis, NodeId, OutcomeId, PageId, ProjectId, RecallId, RoleId, ThreadId};
use crate::registry::{RegReason, ThreadLineage, TimestampArg};

/// One read, described as a command is.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ReadSpec {
    /// For example `board.read`.
    pub name: &'static str,
    pub description: &'static str,
    /// A JSON schema of its arguments.
    pub args: Value,
}

impl ReadSpec {
    /// The lowest tier whose core list advertises it under the tiered tool
    /// surface ([`READ_CORE`]), as `CommandSpec::core` says of a command's.
    pub fn core(&self) -> Option<crate::command::Core> {
        read_core(self.name)
    }
    /// A read is never flat only: one changes nothing outside, so it may be
    /// run through `tool_run` like any other tool a caller is allowed.
    pub fn flat_only(&self) -> bool {
        false
    }
}

/// Each read in a core list, with the lowest tier it is core for (the same
/// tiers and quotas as `command::COMMAND_CORE`).
pub const READ_CORE: &[(&str, crate::command::Core)] = &[
    ("board.read", crate::command::Core::Worker),
    ("wiki.read", crate::command::Core::Worker),
    // The record's rows: a worker reads the full body of the item it
    // claimed (`id` + `view: "full"`), its outcome, asks, jobs, wakes and
    // the connections it may use directly (third in its first reached, as
    // `command::FIRST_REACHED` ranks it); the Hive's first read before it
    // proposes or registers anything.
    ("record.rows", crate::command::Core::Worker),
    ("channel.sent", crate::command::Core::Home),
];

/// A read's core tier ([`READ_CORE`]).
pub fn read_core(name: &str) -> Option<crate::command::Core> {
    READ_CORE.iter().find(|(read, _)| *read == name).map(|(_, core)| *core)
}

pub use crate::wiki::{WikiAssetListArgs, WikiAssetReadArgs, WikiHistoryArgs, WikiIndexArgs, WikiReadArgs, WikiSearchArgs};
pub use crate::board::{BoardGrantsExplain, BoardListChannels, BoardOnProject, BoardReadArgs, BoardSearchArgs, BoardStatsArgs, BoardTasksArgs};

// How much of each entry a list read gives: `brief` (an agent's default
// for lists: the fields that tell entries apart, long text cut short) or
// `full` (every field). Said with no doc comment: a field naming it says
// what it is for, and a type's words after its field's would be cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReadView {
    Brief,
    Full,
}

/// Which threads of the registry, by what they are doing now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IndexStatusFilter {
    /// Running a turn, or waiting for room to run one.
    Working,
    /// Between turns: warm, asleep, or parked with its project.
    Idle,
    /// Archived or removed.
    Finished,
    All,
}

/// Threads related to the one asking.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LineageRelation {
    /// Started by the same thread as the caller.
    Siblings,
    /// Started by the caller.
    Children,
    /// The threads the caller descends from.
    Ancestors,
    /// Every thread with the caller's root.
    Tree,
}

fn default_history_limit() -> u32 {
    10
}
fn default_index_limit() -> u32 {
    THREADS_INDEX_DEFAULT
}

/// The threads one `threads.index` page gives when it names no `limit`:
/// few, so a read stays small; `next_cursor` reads on.
pub const THREADS_INDEX_DEFAULT: u32 = 20;
/// The transcript pieces (or a past session's entries) one `recall.read`
/// gives when it names no `limit`; `next_from_seq` (or `next`) reads on.
pub const RECALL_READ_DEFAULT: u32 = 15;

/// The arguments of `threads.index`. Every filter given must hold.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsIndexArgs {
    /// Every project you may see.
    ///
    /// Never past sealed compartments.
    #[serde(default)]
    pub all_projects: bool,
    /// Default: `all`.
    #[serde(default)]
    pub status: Option<IndexStatusFilter>,
    /// Finished at or after this time: epoch milliseconds or ISO-8601.
    #[serde(default)]
    pub finished_after: Option<TimestampArg>,
    /// Finished before this time.
    #[serde(default)]
    pub finished_before: Option<TimestampArg>,
    /// Registration changed or confirmed at or after this.
    #[serde(default)]
    pub updated_after: Option<TimestampArg>,
    #[serde(default)]
    pub updated_before: Option<TimestampArg>,
    /// Registered at or after this time.
    #[serde(default)]
    pub started_after: Option<TimestampArg>,
    #[serde(default)]
    pub started_before: Option<TimestampArg>,
    /// Threads whose root is this thread (the root itself included).
    #[serde(default)]
    pub root_thread: Option<ThreadId>,
    /// Started by this thread.
    #[serde(default)]
    pub parent_thread: Option<ThreadId>,
    /// Threads under this one, at any depth.
    #[serde(default)]
    pub descendant_of: Option<ThreadId>,
    /// The threads this one descends from.
    #[serde(default)]
    pub ancestor_of: Option<ThreadId>,
    /// Relative to the calling thread.
    #[serde(default)]
    pub relation: Option<LineageRelation>,
    /// Id or name.
    #[serde(default)]
    pub role: Option<String>,
    /// Linked to this outcome.
    #[serde(default)]
    pub outcome: Option<OutcomeId>,
    /// Overlapping focus paths, now or before.
    #[serde(default)]
    pub paths: Vec<String>,
    /// Words in any title, description or focus path it has had.
    #[serde(default)]
    pub query: Option<String>,
    /// Only threads overdue for their hourly refresh.
    #[serde(default)]
    pub stale_only: bool,
    /// Include the calling thread itself.
    #[serde(default)]
    pub include_self: bool,
    /// Earlier revisions too, newest first.
    #[serde(default)]
    pub include_history: bool,
    /// Earlier revisions per thread: 10 by default, at most 50.
    #[serde(default = "default_history_limit")]
    pub history_limit: u32,
    /// At most 200.
    #[serde(default = "default_index_limit")]
    pub limit: u32,
    /// `next_cursor` of the last page.
    #[serde(default)]
    pub cursor: Option<String>,
    // `brief` (a thread's default) or `full`: no doc comment, the words
    // say it and the schemas have no room for one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "ReadView")]
    pub view: Option<ReadView>,
    // The keys to keep of each entry (no doc comment, as `view`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
    /// By contact, context, line and project. `project` here is the
    /// scope: one project's threads, several, `projectless` or `all`. Left
    /// out by a thread in a project with no lineage filter, and without
    /// `all_projects`: its own project's. A project's memory filters never
    /// apply to the index.
    #[serde(flatten)]
    pub assistant: crate::assistant::RecallFilter,
}

impl Default for ThreadsIndexArgs {
    fn default() -> ThreadsIndexArgs {
        serde_json::from_value(serde_json::json!({})).expect("every field has a default")
    }
}

/// A role as the index names it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RoleRef {
    pub id: RoleId,
    pub name: String,
}

/// A revision as a read gives it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IndexRevision {
    pub seq: u32,
    pub at: Millis,
    pub title: String,
    pub short_desc: String,
    #[serde(default)]
    pub focus_paths: Vec<String>,
    pub reason: RegReason,
}

/// One thread of the index.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IndexEntry {
    pub thread: ThreadId,
    /// None: a thread outside any project.
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_name: Option<String>,
    #[serde(default)]
    pub role: Option<RoleRef>,
    /// `working`, `idle` or `finished`.
    pub status: IndexStatusFilter,
    /// The thread's state: `running`, `warm`, `archived`...
    pub state: String,
    /// One of the hub's own hidden check-ins, which keeps no outcome
    /// (`outcome_hand_over` to it is refused). Left out when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden_check_in: bool,
    /// Whether the caller may ask it a question with `thread_ask_peer`
    /// now: it is not the caller and not archived.
    pub can_ask_peer: bool,
    /// Overdue for its hourly refresh.
    pub stale: bool,
    pub registered_at: Millis,
    pub updated_at: Millis,
    pub verified_at: Millis,
    #[serde(default)]
    pub finished_at: Option<Millis>,
    /// The thread it was told to stand down for, as duplicate work of that
    /// thread's (HM-14): the reader itself when it stood down for the
    /// reader, else one the reader sees on the same page. None for a thread
    /// that stood down for no one (left out of a brief entry).
    #[serde(default)]
    pub stood_down_for: Option<ThreadId>,
    pub lineage: ThreadLineage,
    pub current: IndexRevision,
    /// Earlier revisions, newest first.
    #[serde(default)]
    pub history: Vec<IndexRevision>,
    /// How many revisions it has, the current one included.
    pub history_total: u32,
    /// Whose it is: context and contact.
    pub source: crate::assistant::Attribution,
}

/// What `threads.index` answers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsIndex {
    pub threads: Vec<IndexEntry>,
    /// Give this as `cursor` for the next page; none, there is no more.
    #[serde(default)]
    pub next_cursor: Option<String>,
}

/// The hits one `threads.search` page gives when it names no `limit`.
pub const THREADS_SEARCH_DEFAULT_LIMIT: u32 = 20;
/// The most hits one `threads.search` page gives.
pub const THREADS_SEARCH_MAX_LIMIT: u32 = 50;
/// The longest query `threads.search` takes, in characters.
pub const THREADS_SEARCH_QUERY_MAX: usize = 500;

/// Which threads `threads.search` looks in: a project's discussions as the
/// app lists them, or every other thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ThreadSearchKind {
    Discussions,
    Threads,
}

/// The arguments of `threads.search`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsSearchArgs {
    /// The words to find in what was said (at most 500 characters).
    pub query: String,
    /// Only this project's threads (Home's left out). Left out, every
    /// project the caller may see and Home.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// `discussions` or `threads`. Left out, both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<ThreadSearchKind>,
    /// Hits per page: 20 when left out, at most 50.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// The `next_cursor` of the page before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}

/// One thing said that `threads.search` found.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadSearchHit {
    pub thread_id: ThreadId,
    pub title: String,
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default)]
    pub project_name: Option<String>,
    pub kind: ThreadSearchKind,
    /// Its first piece and its last (the same for a message).
    pub seq: u64,
    pub last_seq: u64,
    /// When its latest piece was written.
    pub at: Millis,
    /// The words found in context, each `[marked]`.
    pub snippet: String,
    /// What was said, up to a few hundred characters.
    pub excerpt: String,
    /// Who said it, as the member reads it.
    pub speaker: String,
    /// `message` (from a member, a contact, another thread or the system),
    /// `text` (the agent's words), `consult` (a second opinion asked of a
    /// model), `peer_ask` or `peer_answer` (a question between threads and
    /// its answer).
    pub message_kind: String,
}

/// What `threads.search` answers: hits newest first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsSearchResult {
    pub query: String,
    pub hits: Vec<ThreadSearchHit>,
    pub has_more: bool,
    /// Give this as `cursor` for the next page; none, there is no more.
    #[serde(default)]
    pub next_cursor: Option<String>,
}

/// A `threads.search` cursor read: the `at` and the id of the last hit
/// given. Anything else is refused.
pub fn parse_threads_search_cursor(cursor: &str) -> Result<(Millis, i64), String> {
    let bad = || format!("`cursor` {cursor:?} is not one `threads.search` gave: pass its `next_cursor` as it was");
    let (at, id) = cursor.split_once(':').ok_or_else(bad)?;
    let at: Millis = at.parse().map_err(|_| bad())?;
    let id: i64 = id.parse().map_err(|_| bad())?;
    Ok((at, id))
}

/// The hits one `thread.find` page gives when it names no `limit`.
pub const THREAD_FIND_DEFAULT_LIMIT: u32 = 50;
/// The most hits one `thread.find` page gives.
pub const THREAD_FIND_MAX_LIMIT: u32 = 200;
/// The longest query `thread.find` takes, in characters.
pub const THREAD_FIND_QUERY_MAX: usize = 500;
/// The most threads `thread.find` takes in `extra_threads`.
pub const THREAD_FIND_EXTRA_MOST: usize = 50;

/// The arguments of `thread.find`: Find (`Cmd+F`) in one thread, and on
/// request the threads linked to it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadFindArgs {
    /// The thread searched: the origin every other thread is linked to.
    pub thread: ThreadId,
    /// What to find, as written: an exact substring, case and accents aside
    /// (at most 500 characters).
    ///
    /// Looked up by its words' starts in the index; a query of no word
    /// (`=>`), of a script written without spaces (`北京`), or one the index
    /// finds nothing for (inside a word: `4a2f` in `0x4a2f`) is looked for
    /// in each entry instead (`scanned`).
    pub query: String,
    /// More threads searched beside it (a task's past claims, a contact's
    /// stitched threads): at most 50, each one the caller may see.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_threads: Vec<ThreadId>,
    /// The threads linked to it too: its parents, children, handoffs,
    /// siblings, a task's past claims and a contact's other threads.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_linked: bool,
    /// What the agent did (its actions' labels) too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_tools: bool,
    /// Hits in versions an edit superseded too, each marked `superseded`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_earlier_versions: bool,
    /// Hits per page: 50 when left out, at most 200.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// The `next_cursor` of the page before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}

/// How a thread `thread.find` searched is linked to the origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ThreadFindRelation {
    /// The thread asked for.
    Origin,
    /// A thread it helps, or one above that.
    Parent,
    /// One of its helpers, or theirs.
    Child,
    /// Handed off to it, or from it.
    Handoff,
    /// Another thread that claimed the same task.
    PastClaim,
    /// Another conversation with the same contact, or a thread named in
    /// `extra_threads`.
    Stitched,
    /// Another helper of its parent.
    Sibling,
}

/// One thing said that `thread.find` found.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadFindHit {
    pub thread_id: ThreadId,
    pub thread_title: String,
    pub relation: ThreadFindRelation,
    /// Its first piece and its last (the same for a message).
    pub seq: u64,
    pub last_seq: u64,
    /// The block its pieces share (0: none).
    pub block: u64,
    /// When its latest piece was written.
    pub at: Millis,
    /// Who said it, as the member reads it.
    pub speaker: String,
    /// `message`, `text`, `consult`, `peer_ask`, `peer_answer`, `ask`,
    /// `marker` (a compaction, a handoff, a note), `page` or `action`.
    pub message_kind: String,
    /// The text around the first match, each match `[marked]`.
    pub snippet: String,
    /// Where each marked match is in `snippet`: `[from, to)`, half-open, in
    /// Unicode scalar values (Rust `char`s, not UTF-16 units or bytes), from
    /// the first inside its `[` to its `]`, so a match is told from brackets
    /// the text holds itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub snippet_matches: Vec<[u32; 2]>,
    /// How many times the query is in it.
    pub match_count: u32,
    /// In a version an edit superseded (`include_earlier_versions`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub superseded: bool,
    /// The version it was said in, for a thread with versions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
}

/// What `thread.find` answers: the origin's hits first, then each linked
/// thread's, newest first within a thread.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadFindResult {
    pub query: String,
    pub origin: ThreadId,
    pub hits: Vec<ThreadFindHit>,
    /// Every match in every thread searched (a hit can hold several).
    pub total_matches: u64,
    /// Whether `total_matches` (and `other_versions_hits`) counted every
    /// candidate: false when there were too many to count at once, and
    /// the totals are what was counted.
    #[serde(default = "default_true")]
    pub total_exact: bool,
    /// Hits in versions an edit superseded, left out unless
    /// `include_earlier_versions`.
    pub other_versions_hits: u32,
    /// The threads searched beside the origin.
    pub linked_thread_count: u32,
    /// More threads are linked than were searched (at most 64, each kind of
    /// link given room, the newest first).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub linked_truncated: bool,
    /// Found by reading each entry, not by the index (see `query`): a page
    /// reads at most a few thousand entries (`has_more` and `next_cursor`
    /// go on from there, even with fewer hits than `limit`), and the totals
    /// count only what this page read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub scanned: bool,
    pub has_more: bool,
    /// Give this as `cursor` for the next page; none, there is no more.
    #[serde(default)]
    pub next_cursor: Option<String>,
}

fn default_true() -> bool {
    true
}

/// A `thread.find` cursor, read ([`parse_thread_find_cursor`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadFindCursor {
    /// The thread it goes on in.
    pub thread: ThreadId,
    /// The index entry it goes on below.
    pub id: i64,
    /// It reads each entry (a `:scan` after them).
    pub scan: bool,
    /// Through the index, nothing found yet on any page before (an
    /// `:unfound` after them): once the index has no more, each entry is
    /// read from the start for what no word's start holds.
    pub unfound: bool,
}

/// A `thread.find` cursor read: the thread, the index entry it goes on
/// below, and how it reads on (`:scan` or `:unfound` after them). Anything
/// else is refused.
pub fn parse_thread_find_cursor(cursor: &str) -> Result<ThreadFindCursor, String> {
    let bad = || format!("`cursor` {cursor:?} is not one `thread.find` gave: pass its `next_cursor` as it was");
    let (cursor, scan, unfound) = match (cursor.strip_suffix(":scan"), cursor.strip_suffix(":unfound")) {
        (Some(rest), _) => (rest, true, false),
        (_, Some(rest)) => (rest, false, true),
        _ => (cursor, false, false),
    };
    let (thread, id) = cursor.split_once(':').ok_or_else(bad)?;
    let thread = ThreadId::parse(thread).map_err(|_| bad())?;
    let id: i64 = id.parse().map_err(|_| bad())?;
    Ok(ThreadFindCursor { thread, id, scan, unfound })
}

/// The arguments of `recall.search`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RecallSearchArgs {
    /// Words to find in what threads said they were doing, at any time,
    /// and for the member in past sessions too.
    pub query: String,
    /// The most hits of each kind: 20 when left out, never more than 100.
    #[serde(default)]
    pub limit: Option<u32>,
    /// By contact, context, line and project.
    #[serde(flatten)]
    pub filter: crate::assistant::RecallFilter,
    /// By when: `after` and `before`.
    #[serde(flatten)]
    pub when: RecallWhen,
}

/// The arguments of `recall.ask`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RecallAskArgs {
    pub question: String,
    /// The most hits used: 10 when left out, never more than 50.
    #[serde(default)]
    pub limit: Option<u32>,
    #[serde(flatten)]
    pub filter: crate::assistant::RecallFilter,
    /// By when: `after` and `before`.
    #[serde(flatten)]
    pub when: RecallWhen,
    /// Include raw evidence and hit arrays on synthesized answers (default: false for threads, true for members).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_raw: Option<bool>,
}

/// When what Memory finds happened: `after` and `before`, each epoch
/// milliseconds or ISO-8601, as `threads.index` takes them. A hit is in
/// the range when it went on at some time inside it: a past session from
/// its start to its last change, a stretch of a live transcript from its
/// first piece to its last, a registration from when it was written to
/// when the next took its place (the last, to when it was last confirmed),
/// a stored memory at its time. Left out, any time.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RecallWhen {
    /// Only what went on at or after this time: epoch milliseconds or
    /// ISO-8601 (`2026-11-27` is that day's start, UTC).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<TimestampArg>,
    /// Only what went on before this time (not at it): epoch milliseconds
    /// or ISO-8601.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<TimestampArg>,
}

impl RecallWhen {
    /// The range in UTC milliseconds; refused when a time is not one, or
    /// `after` is not before `before`.
    pub fn range(&self) -> Result<TimeRange, String> {
        let after = self.after.as_ref().map(TimestampArg::millis).transpose().map_err(|why| format!("`after`: {why}"))?;
        let before = self.before.as_ref().map(TimestampArg::millis).transpose().map_err(|why| format!("`before`: {why}"))?;
        if let (Some(after), Some(before)) = (after, before) {
            if after >= before {
                return Err("`after` must be earlier than `before`".into());
            }
        }
        Ok(TimeRange { after, before })
    }
}

/// A range of time in UTC milliseconds: from `after` (at it or later) to
/// `before` (earlier than it). Either end left out is open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TimeRange {
    pub after: Option<Millis>,
    pub before: Option<Millis>,
}

impl TimeRange {
    /// Any time at all.
    pub const ALWAYS: TimeRange = TimeRange { after: None, before: None };

    /// Whether it is open at both ends.
    pub fn is_always(&self) -> bool {
        self.after.is_none() && self.before.is_none()
    }

    /// Whether a moment is in it.
    pub fn holds(&self, at: Millis) -> bool {
        self.overlaps(at, at)
    }

    /// Whether something that went on from `from` to `to` (both included)
    /// went on at some time in it. A span given backwards is taken as
    /// written the right way round.
    pub fn overlaps(&self, from: Millis, to: Millis) -> bool {
        let (from, to) = if from <= to { (from, to) } else { (to, from) };
        self.after.is_none_or(|after| to >= after) && self.before.is_none_or(|before| from < before)
    }
}

/// The arguments of `recall.read`: a thread, a question Memory answered,
/// or both.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RecallReadArgs {
    /// A thread to read: its work history first, then its transcript.
    #[serde(default)]
    pub thread: Option<ThreadId>,
    /// A question Memory answered: each thread it came from, history
    /// first, then the part it came from.
    #[serde(default)]
    pub recall: Option<RecallId>,
    /// The transcript from this piece on.
    #[serde(default)]
    pub from_seq: Option<u64>,
    /// The transcript up to this piece.
    #[serde(default)]
    pub to_seq: Option<u64>,
    /// Pieces per thread (15 by default, at most 200); a past session's
    /// entries (15, at most 500).
    #[serde(default)]
    pub limit: Option<u32>,
    /// A past session: its `node`, `source` and `id` as a search gave it.
    ///
    /// An imported past session to read (`sessions.db`), as `recall.search`
    /// and `recall.ask` give it: its `node`, `source` and `id`. Read from the
    /// hub's own copy, or from its node when the hub does not hold it whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionRef>,
    /// For a past session: its entries from this one on (0 when left out).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<u64>,
    // `brief` (a thread's default) or `full`: no doc comment, the words
    // say it and the schemas have no room for one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "ReadView")]
    pub view: Option<ReadView>,
    // The keys to keep of each entry (no doc comment, as `view`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
    /// By contact, context, line and project: a thread outside them is not
    /// read. A project's memory filters never keep out a thread named.
    #[serde(flatten)]
    pub filter: crate::assistant::RecallFilter,
}

/// An imported past session, by where it is kept: the node it came from
/// (or the source it was uploaded under), its source folder and its id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionRef {
    pub node: NodeId,
    pub source: String,
    pub id: String,
}

/// A thread's work history as Memory gives it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WorkHistory {
    pub current: WorkNow,
    pub lineage: ThreadLineage,
    /// Every revision, oldest first.
    pub history: Vec<IndexRevision>,
}

/// A registration as it stands, for Memory.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WorkNow {
    pub title: String,
    pub short_desc: String,
    #[serde(default)]
    pub focus_paths: Vec<String>,
    pub updated_at: Millis,
    #[serde(default)]
    pub finished_at: Option<Millis>,
}

/// A thread Memory found by what it said it was doing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RegistryHit {
    pub thread: ThreadId,
    /// None: a thread outside any project.
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_name: Option<String>,
    /// Where the words are, marked `[` `]`.
    pub snippet: String,
    /// The revision the words were found in: an earlier one when the
    /// thread has moved on since.
    pub matched: IndexRevision,
    /// Its `(title, short_desc)` over time, oldest first.
    pub timeline: Vec<IndexRevision>,
    pub registration: WorkHistory,
    /// Whose it is: context and contact, with the visible prefix the
    /// snippet starts with.
    pub source: crate::assistant::Attribution,
}

/// A past session Memory found, with the thread that went on from it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SessionThread {
    pub thread: ThreadId,
    pub work_history: WorkHistory,
}

/// Where a past session is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionPlace {
    pub node: NodeId,
    pub source: String,
    pub session: String,
}

/// The hub's plan for the saved resets.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ResetPlanArgs {
    /// Only this provider's accounts (`claude`, `codex`, `google-antigravity`). Left out: all.
    #[serde(default)]
    pub provider: Option<String>,
}

/// The whole integrations catalog, as Settings reads it.
pub const INTEGRATION_CATALOG_READ: &str = "integration.catalog";
/// Which of a profile's secrets its machine keeps, never a value.
pub const INTEGRATION_SECRETS_STATUS_READ: &str = "integration.profile_secrets_status";

/// `integration.profile_secrets_status`: the profile whose kept secrets are
/// read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct IntegrationSecretsStatusArgs {
    /// Its catalog id, e.g. `github`.
    pub integration_id: String,
    /// A profile's id or slug.
    pub profile_id: String,
    /// A machine's node id; left out, the profile's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
}

/// Reads that take nothing: the workspace's whole list of a kind.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ReadAll {}

/// What `reply.formats` is asked for (`attach::reply_formats_asked`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReplyFormatsArgs {
    /// One section the index names.
    pub section: Option<String>,
    // Said in the tool's own description, once.
    pub kind: Option<String>,
}

/// Which list of a sandbox provider.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SandboxList {
    /// The sandboxes active now.
    #[default]
    Live,
    /// Its warm bases: workspace-wide, listed by the member alone.
    Warm,
}

/// `thread.member_messages`: a page of the calling member's own messages in
/// a thread, as the version on screen shows them, oldest first. Paged back
/// with `before` the `next_before` the last page gave.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadMemberMessagesArgs {
    pub thread: ThreadId,
    /// Only messages numbered below this transcript piece. Left out: from
    /// the newest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<u64>,
    /// The version of the thread read (an edited message's branches). Left
    /// out: the one that runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    /// How many messages at most: 50 left out, held to 1..=200.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

impl ThreadMemberMessagesArgs {
    /// The most messages one page holds.
    pub const MOST: u32 = 200;
    /// A page's size when none is asked for.
    pub const DEFAULT: u32 = 50;

    /// The page's size asked for, held to `1..=MOST`.
    pub fn limit(&self) -> usize {
        self.limit.unwrap_or(Self::DEFAULT).clamp(1, Self::MOST) as usize
    }
}

/// A private address of a port in a thread's cloud sandbox, or in a
/// sandbox a job kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxPreview {
    pub port: u16,
    /// Left out by a thread: itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<crate::ids::ThreadId>,
    /// A sandbox a job kept (`keep: true`), by its id: one of the thread's
    /// own jobs', or as its project's Hive one of the project's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<String>,
    /// That sandbox's provider id (`sbx_…`) or name. Left out: the one its job ran on.
    // A name too, made the id by `hub::tools::sandbox_provider_named`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub provider: Option<crate::ids::SandboxProviderId>,
}

/// `sandbox.preview_revoke`: ends the private links into one port of a
/// sandbox ([`SandboxPreview`]) before they run out, where the provider can.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxPreviewRevoke {
    pub port: u16,
    /// Left out by a thread: itself. Its project's Hive may name another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<crate::ids::ThreadId>,
    /// A sandbox a job kept (`keep: true`), by its id: one of the thread's
    /// own jobs', or as its project's Hive one of the project's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<String>,
    /// That sandbox's provider id (`sbx_…`) or name. Left out: the one its job ran on.
    // A name too, made the id by `hub::tools::sandbox_provider_named`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub provider: Option<crate::ids::SandboxProviderId>,
}

/// `files.download_link`: a temporary link to one file, through the hub's
/// pill.link relay (`https://<relay>/d/<hub_id>/<token>/<name>`), that a
/// program with no Pill and no cookies fetches (`curl -O`, a cloud
/// simulator). Either a `path` (on the calling thread's own machine or
/// cloud sandbox, or on `node`/`place`) or a kept `attachment`, never both.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DownloadLinkArgs {
    /// Absolute, under ~, or relative to this thread's folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// A kept file (`att_...`), instead of `path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachment: Option<crate::AttachmentId>,
    /// Id or name; left out: where this thread runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// Instead of `node`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<crate::PlaceId>,
    /// Saved as; left out: the file's own name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
    /// Seconds: 30-1800 (300).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl_seconds: Option<u32>,
    /// GETs allowed: 1-5 (1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_downloads: Option<u32>,
}

/// A download link's life when none is asked, and its bounds, in seconds.
pub const DOWNLOAD_LINK_TTL_DEFAULT: u32 = 300;
pub const DOWNLOAD_LINK_TTL_LEAST: u32 = 30;
pub const DOWNLOAD_LINK_TTL_MOST: u32 = 1_800;
/// How many downloads a link allows when none is asked, and at most.
pub const DOWNLOAD_LINK_USES_DEFAULT: u32 = 1;
pub const DOWNLOAD_LINK_USES_MOST: u32 = 5;

impl DownloadLinkArgs {
    /// Its life in seconds, checked: the default when left out.
    pub fn ttl(&self) -> Result<u32, String> {
        let ttl = self.ttl_seconds.unwrap_or(DOWNLOAD_LINK_TTL_DEFAULT);
        if (DOWNLOAD_LINK_TTL_LEAST..=DOWNLOAD_LINK_TTL_MOST).contains(&ttl) {
            Ok(ttl)
        } else {
            Err(format!("`ttl_seconds` is {DOWNLOAD_LINK_TTL_LEAST} to {DOWNLOAD_LINK_TTL_MOST}"))
        }
    }

    /// How many downloads it allows, checked: one when left out.
    pub fn uses(&self) -> Result<u32, String> {
        let uses = self.max_downloads.unwrap_or(DOWNLOAD_LINK_USES_DEFAULT);
        if (1..=DOWNLOAD_LINK_USES_MOST).contains(&uses) {
            Ok(uses)
        } else {
            Err(format!("`max_downloads` is 1 to {DOWNLOAD_LINK_USES_MOST}"))
        }
    }
}

/// A sandbox a job kept, or one a job left that no job says it kept, destroyed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxDestroy {
    /// Its id: as its job said (`kept <id>`), or as `sandboxes.list` shows one a job left.
    pub sandbox: String,
    /// Its provider id (`sbx_…`) or name. Left out: the one its job ran on; for one a job left, the default (name any other).
    // A name too, made the id by `hub::tools::sandbox_provider_named`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub provider: Option<crate::ids::SandboxProviderId>,
}

/// One page of a sandbox provider's sandboxes or warm bases. A key it does
/// not take (`query`, `id`) is refused, naming the ones it does, rather
/// than dropped for an unfiltered page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SandboxesList {
    /// Its `sbx_` id or name (`places_targets` shows `sandbox:<id>`). Left
    /// out: `live` asks all; `warm` the default (the only, else heavy
    /// jobs', else the target's).
    // A name too, made the id by `hub::tools::sandbox_provider_named`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub provider: Option<crate::ids::SandboxProviderId>,
    #[serde(default)]
    pub list: SandboxList,
    /// Words that an id, thread, project or base holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub q: Option<String>,
    /// Only this project's, where the provider says whose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub project: Option<String>,
    // Only this thread's sandboxes (its own and its jobs'). No doc comment,
    // and in the schema a plain string: it, `q`, `project` and `per_page`
    // say no `null` (one sent still reads as left out), as the tools' lists
    // have no room for more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub thread: Option<ThreadId>,
    /// From 1; 0 is read as 1.
    #[serde(default)]
    pub page: u32,
    /// 10 when left out, at most 50.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "u32")]
    pub per_page: Option<u32>,
}

/// Where runs can start, seen from some work.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlacesTargetsArgs {
    /// Only what reaches this project's work. A thread is always shown
    /// what reaches itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<crate::ids::ProjectId>,
    /// Only what reaches this thread, as itself and as its root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<crate::ids::ThreadId>,
}

/// What a move of the hub would do, checked before it starts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MovePreflight {
    pub dest: crate::places::MoveDest,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_node: Option<crate::places::OldNode>,
}

/// The usage dashboard for a window, as the usage screen reads it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct UsageDashboardArgs {
    /// `24h`, `7d`, `30d` (the default), `90d`, `all`, or
    /// `{custom: {from, to}}` in epoch milliseconds.
    #[serde(default)]
    pub range: crate::usage::UsageRange,
    /// IANA; left out, the hub's usage time zone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tz: Option<String>,
    /// Splits the series: `model` (the default), `provider`, `harness`,
    /// `role`, `project`, `thread` or `outcome`.
    #[serde(default)]
    pub group_by: crate::usage::UsageGroup,
    /// Only what `include` names, and none of `exclude`.
    #[serde(default)]
    pub filter: crate::usage::UsageFilter,
}

/// The most threads one `usage.thread` read names.
pub const USAGE_THREAD_MAX: usize = 100;

fn default_usage_all() -> crate::usage::UsageRange {
    crate::usage::UsageRange::All
}

/// What threads spent: `thread`, `threads` or both (at most 100).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct UsageThreadArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub threads: Vec<ThreadId>,
    /// `all` (the default: every event kept), `24h`, `7d`, `30d`, `90d` or
    /// `{custom: {from, to}}` in epoch milliseconds.
    #[serde(default = "default_usage_all")]
    pub range: crate::usage::UsageRange,
    /// IANA; left out, the hub's usage time zone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tz: Option<String>,
}

impl Default for UsageThreadArgs {
    fn default() -> Self {
        UsageThreadArgs { thread: None, threads: Vec::new(), range: default_usage_all(), tz: None }
    }
}

impl UsageThreadArgs {
    /// The threads asked for, `thread` first, each once in the order asked:
    /// refused when there are none or more than [`USAGE_THREAD_MAX`].
    /// Each id is checked once against those already met, and the read is
    /// refused at the first one past the most, never after all are read.
    pub fn asked(&self) -> Result<Vec<ThreadId>, String> {
        let mut seen: std::collections::HashSet<&ThreadId> = std::collections::HashSet::new();
        let mut out: Vec<ThreadId> = Vec::new();
        for id in self.thread.iter().chain(&self.threads) {
            if seen.insert(id) {
                if out.len() == USAGE_THREAD_MAX {
                    return Err(format!("at most {USAGE_THREAD_MAX} threads a read"));
                }
                out.push(id.clone());
            }
        }
        if out.is_empty() {
            return Err("name a thread: `thread` or `threads`".into());
        }
        Ok(out)
    }
}

// A kind of row of the record, for `record.rows`: no doc comment, so the
// schema says none (`record_rows` has no room for it beside its 41 names).
//
// `remote = "Self"` makes the derives inherent functions, so the trait
// impls below can refuse `items_closed` (a tool, not a collection) with a
// hint; `rename` keeps the schema's name.
#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", remote = "Self")]
#[schemars(rename = "RowCollection")]
pub enum RowCollection {
    Projects,
    Outcomes,
    /// Open items only; closed items use the separate `items_closed` tool (not `record_rows`).
    Items,
    Asks,
    Roles,
    Playbooks,
    Rules,
    Routines,
    Channels,
    Contacts,
    Devices,
    Members,
    Places,
    Pages,
    Notices,
    Nodes,
    Models,
    Harnesses,
    Connections,
    Resources,
    Holds,
    Compartments,
    GitAccounts,
    Wakes,
    Threads,
    Skills,
    McpServers,
    Decisions,
    // Integrations (`architecture/mcp-tool-parity` Wave 1): connections,
    // named profiles (never a secret's value), each place's access, Allow
    // once grants and threads' requests. Said with no doc comment, so the
    // `record_rows` schema grows by their names alone.
    IntegrationConnections,
    IntegrationProfiles,
    IntegrationAccess,
    IntegrationThreadGrants,
    IntegrationAccessRequests,
    // Wave TP-2 (MCP tool parity): the record's other row kinds, each held
    // to the reader's sight by the hub (`reads::Seer::see`). Plain comments
    // here: a doc comment would be said in every `record_rows` schema.
    Workspace,
    Health,
    Sources,
    Plugins,
    ChannelRules,
    PrLinks,
    Jobs,
    Runs,
    QueueEntries,
    SignIns,
    Things,
    ItemThings,
    RuleUses,
    // The composer's prompt snippets (C12).
    Snippets,
}

/// What a caller is told when it names the `items_closed` tool as a
/// `record_rows` collection.
pub const ITEMS_CLOSED_IS_A_TOOL: &str = "`items_closed` is a separate tool, not a `record_rows` collection: call `items_closed` to read closed items (`collection: items` reads open ones)";

impl Serialize for RowCollection {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        RowCollection::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for RowCollection {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::{Error, IntoDeserializer};
        let name = String::deserialize(deserializer)?;
        if name == "items_closed" {
            return Err(D::Error::custom(ITEMS_CLOSED_IS_A_TOOL));
        }
        RowCollection::deserialize(name.as_str().into_deserializer())
    }
}

/// The top-level keys a value of `T` serializes, as its schema says them
/// (renames and flattened structs followed), and whether it may hold more
/// than those (a flattened map: `additionalProperties`, or
/// `unevaluatedProperties` beside a flattened enum). What a list read's
/// `fields` is checked against, so the keys stay the type's own. Worked
/// out once per type and kept: a read never builds the schema again.
pub fn schema_keys<T: JsonSchema + 'static>() -> (Vec<String>, bool) {
    use std::any::TypeId;
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    /// Each type's keys, and whether it may hold more.
    type Kept = Mutex<HashMap<TypeId, (Vec<String>, bool)>>;
    static KEPT: OnceLock<Kept> = OnceLock::new();
    let kept = KEPT.get_or_init(Default::default);
    if let Some(found) = kept.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(&TypeId::of::<T>()) {
        return found.clone();
    }
    let schema = serde_json::to_value(schemars::schema_for!(T)).unwrap_or(Value::Null);
    let mut keys = Vec::new();
    let mut open = false;
    collect_schema_keys(&schema, &schema, &mut keys, &mut open, 0);
    kept.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(TypeId::of::<T>(), (keys.clone(), open));
    (keys, open)
}

fn collect_schema_keys(root: &Value, schema: &Value, keys: &mut Vec<String>, open: &mut bool, depth: usize) {
    if depth > 8 {
        return;
    }
    if let Some(Value::Object(properties)) = schema.get("properties") {
        for key in properties.keys() {
            if !keys.contains(key) {
                keys.push(key.clone());
            }
        }
    }
    // A flattened map leaves `additionalProperties`; beside a flattened
    // enum (`allOf`, `oneOf`, `$ref`) schemars says it as
    // `unevaluatedProperties` instead.
    for more in ["additionalProperties", "unevaluatedProperties"] {
        if let Some(Value::Bool(true)) | Some(Value::Object(_)) = schema.get(more) {
            *open = true;
        }
    }
    for combined in ["allOf", "anyOf", "oneOf"] {
        if let Some(Value::Array(parts)) = schema.get(combined) {
            for part in parts {
                collect_schema_keys(root, part, keys, open, depth + 1);
            }
        }
    }
    if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
        if let Some(name) = reference.strip_prefix("#/$defs/") {
            if let Some(def) = root.get("$defs").and_then(|defs| defs.get(name)) {
                collect_schema_keys(root, def, keys, open, depth + 1);
            }
        }
    }
}

impl RowCollection {
    /// The collection whose rows carry ids with `id`'s prefix (`itm_…`
    /// items, `thr_…` threads): what `record_rows` reads when it is given
    /// an `id` and no `collection`. None for an id of no collection (a
    /// board post, a wiki page) or one with no known prefix; a collection
    /// whose rows have no prefixed id (channels, models, harnesses) is
    /// never inferred.
    pub fn of_id(id: &str) -> Option<RowCollection> {
        use crate::ids::*;
        use RowCollection as C;
        let id = id.trim();
        let (prefix, rest) = id.split_once('_')?;
        if rest.is_empty() {
            return None;
        }
        let prefix = format!("{}_", prefix.to_ascii_lowercase());
        let table: &[(&str, RowCollection)] = &[
            (ProjectId::PREFIX, C::Projects),
            (OutcomeId::PREFIX, C::Outcomes),
            (ItemId::PREFIX, C::Items),
            (AskId::PREFIX, C::Asks),
            (RoleId::PREFIX, C::Roles),
            (PlaybookId::PREFIX, C::Playbooks),
            (RuleId::PREFIX, C::Rules),
            (RoutineId::PREFIX, C::Routines),
            (ContactId::PREFIX, C::Contacts),
            (DeviceId::PREFIX, C::Devices),
            (MemberId::PREFIX, C::Members),
            (PlaceId::PREFIX, C::Places),
            (PageId::PREFIX, C::Pages),
            (NoticeId::PREFIX, C::Notices),
            (NodeId::PREFIX, C::Nodes),
            (ConnectionId::PREFIX, C::Connections),
            (ResourceId::PREFIX, C::Resources),
            (HoldId::PREFIX, C::Holds),
            (CompartmentId::PREFIX, C::Compartments),
            (GitAccountId::PREFIX, C::GitAccounts),
            (WakeId::PREFIX, C::Wakes),
            (ThreadId::PREFIX, C::Threads),
            (SkillId::PREFIX, C::Skills),
            (McpServerId::PREFIX, C::McpServers),
            (DecisionId::PREFIX, C::Decisions),
            (IntegrationConnectionId::PREFIX, C::IntegrationConnections),
            (IntegrationProfileId::PREFIX, C::IntegrationProfiles),
            (IntegrationGrantId::PREFIX, C::IntegrationThreadGrants),
            (IntegrationRequestId::PREFIX, C::IntegrationAccessRequests),
            (PrLinkId::PREFIX, C::PrLinks),
            (JobId::PREFIX, C::Jobs),
            (RunId::PREFIX, C::Runs),
            (ThingId::PREFIX, C::Things),
            (SnippetId::PREFIX, C::Snippets),
        ];
        table.iter().find(|(p, _)| *p == prefix).map(|(_, c)| *c)
    }

    /// The tool that reads a row whose id has `id`'s prefix when it is no
    /// `record_rows` collection: a board post, a wiki page. A job is one
    /// (`jobs`) since TP-2; what it printed is still `job_output`'s.
    pub fn read_elsewhere(id: &str) -> Option<&'static str> {
        use crate::ids::*;
        let (prefix, _) = id.trim().split_once('_')?;
        let prefix = format!("{}_", prefix.to_ascii_lowercase());
        [(BoardPostId::PREFIX, "board_read"), (WikiPageId::PREFIX, "wiki_read")]
            .into_iter()
            .find(|(p, _)| *p == prefix)
            .map(|(_, tool)| tool)
    }

    /// A row's own top-level keys (its type's, by [`schema_keys`]), and
    /// whether it may hold more (a flattened map).
    pub fn row_keys(self) -> (Vec<String>, bool) {
        use crate::*;
        use RowCollection as C;
        match self {
            C::Projects => schema_keys::<Project>(),
            C::Outcomes => schema_keys::<Outcome>(),
            C::Items => schema_keys::<Item>(),
            C::Asks => schema_keys::<Ask>(),
            C::Roles => schema_keys::<Role>(),
            C::Playbooks => schema_keys::<Playbook>(),
            C::Rules => schema_keys::<Rule>(),
            C::Routines => schema_keys::<Routine>(),
            C::Channels => schema_keys::<Channel>(),
            C::Contacts => schema_keys::<Contact>(),
            C::Devices => schema_keys::<Device>(),
            C::Members => schema_keys::<Member>(),
            C::Places => schema_keys::<Place>(),
            C::Pages => schema_keys::<Page>(),
            C::Notices => schema_keys::<Notice>(),
            C::Nodes => schema_keys::<Node>(),
            C::Models => schema_keys::<Model>(),
            C::Harnesses => schema_keys::<Harness>(),
            C::Connections => schema_keys::<Connection>(),
            C::Resources => schema_keys::<Resource>(),
            C::Holds => schema_keys::<Hold>(),
            C::Compartments => schema_keys::<Compartment>(),
            C::GitAccounts => schema_keys::<GitAccount>(),
            C::Wakes => schema_keys::<Wake>(),
            C::Threads => schema_keys::<Thread>(),
            C::Skills => schema_keys::<SkillRow>(),
            C::McpServers => schema_keys::<McpServerRow>(),
            C::Decisions => schema_keys::<crate::decision::DecisionRow>(),
            C::IntegrationConnections => schema_keys::<IntegrationConnectionRow>(),
            C::IntegrationProfiles => schema_keys::<IntegrationProfileRow>(),
            C::IntegrationAccess => schema_keys::<IntegrationAccessPolicy>(),
            C::IntegrationThreadGrants => schema_keys::<IntegrationThreadGrant>(),
            C::IntegrationAccessRequests => schema_keys::<IntegrationAccessRequestRow>(),
            C::Workspace => schema_keys::<Workspace>(),
            C::Health => schema_keys::<Health>(),
            C::Sources => schema_keys::<SessionSource>(),
            C::Plugins => schema_keys::<Plugin>(),
            C::ChannelRules => schema_keys::<ChannelRule>(),
            C::PrLinks => schema_keys::<PrLink>(),
            C::Jobs => schema_keys::<Job>(),
            C::Runs => schema_keys::<Run>(),
            C::QueueEntries => schema_keys::<QueueEntry>(),
            C::SignIns => schema_keys::<SignIn>(),
            C::Things => schema_keys::<Thing>(),
            C::ItemThings => schema_keys::<ItemThing>(),
            C::RuleUses => schema_keys::<RuleUse>(),
            C::Snippets => schema_keys::<crate::composer::SnippetRow>(),
        }
    }
}

#[cfg(test)]
mod row_collection_tests {
    use super::*;
    use serde_json::json;

    const NAMES: [&str; 47] = [
        "projects", "outcomes", "items", "asks", "roles", "playbooks", "rules", "routines", "channels", "contacts", "devices", "members", "places", "pages", "notices",
        "nodes", "models", "harnesses", "connections", "resources", "holds", "compartments", "git_accounts", "wakes", "threads", "skills", "mcp_servers", "decisions",
        "integration_connections", "integration_profiles", "integration_access", "integration_thread_grants", "integration_access_requests",
        "workspace", "health", "sources", "plugins", "channel_rules", "pr_links", "jobs", "runs", "queue_entries", "sign_ins", "things", "item_things", "rule_uses", "snippets",
    ];

    /// The key a row of a collection whose rows have neither an `id` nor a
    /// `name` is told apart by (its stored key's own field).
    fn keyed_by(name: &str) -> &'static str {
        match name {
            "health" => "of",
            "channel_rules" => "channel",
            "queue_entries" => "who",
            "sign_ins" => "account",
            "item_things" => "item",
            "rule_uses" => "rule",
            _ => "id",
        }
    }

    /// Every string the schema holds, wherever it sits.
    fn strings(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::String(text) => out.push(text.clone()),
            Value::Array(values) => values.iter().for_each(|value| strings(value, out)),
            Value::Object(map) => map.values().for_each(|value| strings(value, out)),
            _ => {}
        }
    }

    /// B108: the schema says `items_closed` is its own tool, keeps the
    /// enum's name and offers exactly the collections there are.
    #[test]
    fn the_record_rows_schema_says_closed_items_are_another_tool() {
        let spec = reads().into_iter().find(|spec| spec.name == "record.rows").expect("record.rows");
        let defs = spec.args["$defs"].as_object().expect("$defs");
        assert!(defs.contains_key("RowCollection") && !defs.contains_key("Self"), "{defs:?}");
        let mut said = Vec::new();
        strings(&defs["RowCollection"], &mut said);
        assert!(said.iter().any(|text| text == "Open items only; closed items use the separate `items_closed` tool (not `record_rows`)."), "{said:?}");
        for name in NAMES {
            assert!(said.iter().any(|text| text == name), "{name} is offered");
        }
        assert!(!said.iter().any(|text| text == "items_closed"), "`items_closed` is never offered as a collection");
    }

    /// MCP Surface follow-up: every collection's row keys come from its
    /// type's schema (never empty, the key a row is told apart by among
    /// them); a thread's row holds no more than those.
    #[test]
    fn every_collection_says_its_row_keys() {
        for name in NAMES {
            let collection: RowCollection = serde_json::from_value(json!(name)).unwrap();
            let (keys, _) = collection.row_keys();
            // A place's access is told apart by its place and integration.
            let keyed = keyed_by(name);
            assert!(keys.iter().any(|key| key == "id" || key == "name" || key == keyed || (name == "integration_access" && key == "integration_id")), "{name}: {keys:?}");
        }
        let (keys, open) = RowCollection::Threads.row_keys();
        assert!(!open && ["id", "project", "state", "rev"].iter().all(|key| keys.iter().any(|k| k == key)), "{keys:?}");
        let (keys, open) = RowCollection::Items.row_keys();
        assert!(!open && keys.iter().any(|k| k == "waits_on") && !keys.iter().any(|k| k == "body_preview"), "{keys:?}");
        // One the hub keeps that a reader may name: known whether or not a routine on the page holds it.
        let (keys, _) = RowCollection::Routines.row_keys();
        assert!(keys.iter().any(|k| k == "last_active_at"), "{keys:?}");
    }

    /// A flattened map beside a flattened enum is said open as well
    /// (`unevaluatedProperties`), and a type's keys read twice are the same.
    #[test]
    fn a_flattened_map_beside_a_flattened_enum_is_open() {
        #[derive(Serialize, JsonSchema)]
        #[allow(dead_code)]
        #[serde(tag = "kind", rename_all = "snake_case")]
        enum Shape {
            Round { radius: u32 },
            Square { side: u32 },
        }
        #[derive(Serialize, JsonSchema)]
        #[allow(dead_code)]
        struct Both {
            name: String,
            #[serde(flatten)]
            shape: Shape,
            #[serde(flatten)]
            rest: serde_json::Map<String, Value>,
        }
        #[derive(Serialize, JsonSchema)]
        #[allow(dead_code)]
        struct Closed {
            name: String,
        }
        let (keys, open) = schema_keys::<Both>();
        assert!(open && keys.iter().any(|k| k == "name"), "{keys:?}");
        assert_eq!(schema_keys::<Closed>(), (vec!["name".to_owned()], false));
        assert_eq!(schema_keys::<Closed>(), schema_keys::<Closed>(), "kept, and the same");
        // As schemars 1 says a flattened map next to `allOf`: open.
        let schema = json!({ "properties": { "a": {} }, "allOf": [{ "$ref": "#/$defs/X" }], "unevaluatedProperties": true, "$defs": { "X": { "properties": { "b": {} } } } });
        let (mut keys, mut open) = (Vec::new(), false);
        collect_schema_keys(&schema, &schema, &mut keys, &mut open, 0);
        assert!(open && keys == ["a", "b"], "{keys:?}");
        let closed = json!({ "properties": { "a": {} }, "unevaluatedProperties": false });
        let (mut keys, mut open) = (Vec::new(), false);
        collect_schema_keys(&closed, &closed, &mut keys, &mut open, 0);
        assert!(!open && keys == ["a"], "{keys:?}");
    }

    /// B108: naming the `items_closed` tool as a collection is refused with
    /// a pointer to the tool, alone and inside `record_rows`' arguments.
    #[test]
    fn items_closed_as_a_collection_points_at_the_items_closed_tool() {
        let alone = serde_json::from_value::<RowCollection>(json!("items_closed")).unwrap_err().to_string();
        assert_eq!(alone, ITEMS_CLOSED_IS_A_TOOL);
        let asked = serde_json::from_value::<RecordRowsArgs>(json!({ "collection": "items_closed", "project": "prj_01M97EWDP5QCEZDEZM20FGYDE0" })).unwrap_err().to_string();
        assert!(asked.contains("`items_closed` is a separate tool, not a `record_rows` collection"), "{asked}");
        assert!(!asked.contains("unknown variant"), "{asked}");
    }

    /// Every collection reads and writes back as it always did; any other
    /// name or shape is refused as serde refuses it.
    #[test]
    fn the_collections_read_as_before_and_others_are_refused_plainly() {
        for name in NAMES {
            let collection: RowCollection = serde_json::from_value(json!(name)).expect(name);
            assert_eq!(serde_json::to_value(collection).unwrap(), json!(name));
            let asked: RecordRowsArgs = serde_json::from_value(json!({ "collection": name })).expect(name);
            assert_eq!(asked.collection, collection);
            assert_eq!(serde_json::to_value(&asked).unwrap(), json!({ "collection": name }));
        }
        assert_eq!(serde_json::from_value::<RowCollection>(json!("items")).unwrap(), RowCollection::Items);
        assert_eq!(serde_json::from_value::<RowCollection>(json!("git_accounts")).unwrap(), RowCollection::GitAccounts);
        let unknown = serde_json::from_value::<RowCollection>(json!("bogus")).unwrap_err().to_string();
        assert!(unknown.starts_with("unknown variant `bogus`, expected one of `projects`, `outcomes`, `items`"), "{unknown}");
        assert!(!unknown.contains("separate tool"), "{unknown}");
        for name in ["Items", "items ", "closed_items", "ItemsClosed"] {
            let refused = serde_json::from_value::<RowCollection>(json!(name)).unwrap_err().to_string();
            assert!(refused.starts_with("unknown variant"), "{name}: {refused}");
        }
        assert!(serde_json::from_value::<RowCollection>(json!(5)).is_err());
        assert!(serde_json::from_value::<RowCollection>(json!(null)).is_err());
        assert!(serde_json::from_value::<RecordRowsArgs>(json!({})).is_err(), "`collection` is still required");
        // The schema says no `null` for these; one sent still reads as left out.
        let nulls: RecordRowsArgs = serde_json::from_value(json!({ "collection": "jobs", "project": null, "thread": null, "id": null, "limit": null, "view": null, "cursor": null, "state": null })).expect("nulls");
        assert_eq!(serde_json::to_value(&nulls).unwrap(), json!({ "collection": "jobs" }));
    }

    /// An id's prefix names the one collection its rows are in, in any
    /// case; an id of no collection, or no id, names none. Every prefix
    /// named is a known id prefix, each named once.
    #[test]
    fn an_ids_prefix_names_its_collection() {
        for (id, collection) in [
            ("itm_01M9GPZBWX6NV6QXY0TV476KHK", RowCollection::Items),
            ("thr_01M9MYSZ810B9B9QGWMNZF7PY7", RowCollection::Threads),
            ("out_01M98DX0HGN0AV0XEK2F3ZFVWH", RowCollection::Outcomes),
            ("ask_01M98DX0HGN0AV0XEK2F3ZFVWH", RowCollection::Asks),
            ("rol_01M97EWDP5QCEZDEZM20FGYDE2", RowCollection::Roles),
            ("plc_01M97EWDP5QCEZDEZM20FGYDE2", RowCollection::Places),
            ("con_01M9BG30V382NBGP9GDCBV7SQW", RowCollection::Connections),
            ("rtn_01M97EWDP5QCEZDEZM20FGYDE2", RowCollection::Routines),
            ("hld_01M97EWDP5QCEZDEZM20FGYDE2", RowCollection::Holds),
            ("prj_01M97EWDP5QCEZDEZM20FGYDE0", RowCollection::Projects),
            ("ITM_01M9GPZBWX6NV6QXY0TV476KHK", RowCollection::Items),
            (" gac_01M97EWDP5QCEZDEZM20FGYDE2 ", RowCollection::GitAccounts),
            ("skl_01M97EWDP5QCEZDEZM20FGYDE2", RowCollection::Skills),
            ("mcp_01M97EWDP5QCEZDEZM20FGYDE2", RowCollection::McpServers),
            ("dec_01M97EWDP5QCEZDEZM20FGYDE2", RowCollection::Decisions),
            ("prl_01M97EWDP5QCEZDEZM20FGYDE2", RowCollection::PrLinks),
            ("job_01M97EWDP5QCEZDEZM20FGYDE3", RowCollection::Jobs),
            ("run_01M97EWDP5QCEZDEZM20FGYDE2", RowCollection::Runs),
            ("thg_01M97EWDP5QCEZDEZM20FGYDE2", RowCollection::Things),
            ("snp_01M97EWDP5QCEZDEZM20FGYDE2", RowCollection::Snippets),
        ] {
            assert_eq!(RowCollection::of_id(id), Some(collection), "{id}");
        }
        for none in ["bpo_01M9GPZZVMGV473Y9R2037WQEK", "wk_01M97EWDP5QCEZDEZM20FGYDE3", "itm_", "itm", "", "Claude Opus", "zzz_01M97EWDP5QCEZDEZM20FGYDE3"] {
            assert_eq!(RowCollection::of_id(none), None, "{none}");
        }
        assert_eq!(RowCollection::read_elsewhere("bpo_01M9GPZZVMGV473Y9R2037WQEK"), Some("board_read"));
        assert_eq!(RowCollection::read_elsewhere("wk_01M97EWDP5QCEZDEZM20FGYDE3"), Some("wiki_read"));
        assert_eq!(RowCollection::read_elsewhere("itm_01M9GPZBWX6NV6QXY0TV476KHK"), None);
        assert_eq!(RowCollection::read_elsewhere("job_01M97EWDP5QCEZDEZM20FGYDE3"), None, "a job is a `record_rows` row now");
        // Each collection inferred is named by one known prefix only.
        let known: Vec<&str> = crate::ids::ID_PREFIXES.iter().map(|(p, _)| *p).collect();
        let mut seen: Vec<RowCollection> = Vec::new();
        for prefix in &known {
            if let Some(collection) = RowCollection::of_id(&format!("{prefix}01M97EWDP5QCEZDEZM20FGYDE3")) {
                assert!(!seen.contains(&collection), "{collection:?} is named twice");
                seen.push(collection);
            }
        }
        assert_eq!(seen.len(), 34, "{seen:?}");
        // Every collection is either inferred from one prefix or is one of
        // the few whose rows carry no prefixed id: a collection added
        // without its prefix here fails. A place's access to an integration
        // is keyed by its place and integration, not an id.
        let unprefixed = [
            RowCollection::Channels,
            RowCollection::Models,
            RowCollection::Harnesses,
            RowCollection::IntegrationAccess,
            RowCollection::Workspace,
            RowCollection::Health,
            RowCollection::Sources,
            RowCollection::Plugins,
            RowCollection::ChannelRules,
            RowCollection::QueueEntries,
            RowCollection::SignIns,
            RowCollection::ItemThings,
            RowCollection::RuleUses,
        ];
        let every = every_collection();
        assert_eq!(every.len(), seen.len() + unprefixed.len(), "{every:?}");
        for collection in every {
            assert!(
                seen.contains(&collection) != unprefixed.contains(&collection),
                "{collection:?} is neither inferred from an id prefix nor listed as unprefixed"
            );
        }
    }

    /// Every `RowCollection`, read from its schema so none is left out.
    fn every_collection() -> Vec<RowCollection> {
        fn names(schema: &Value, into: &mut Vec<String>) {
            match schema {
                Value::Object(map) => {
                    for (key, value) in map {
                        match (key.as_str(), value) {
                            ("enum", Value::Array(values)) => into.extend(values.iter().filter_map(Value::as_str).map(str::to_owned)),
                            ("const", Value::String(name)) => into.push(name.clone()),
                            _ => names(value, into),
                        }
                    }
                }
                Value::Array(values) => values.iter().for_each(|value| names(value, into)),
                _ => {}
            }
        }
        let mut found = Vec::new();
        names(&serde_json::to_value(schemars::schema_for!(RowCollection)).unwrap(), &mut found);
        found.sort();
        found.dedup();
        let every: Vec<RowCollection> = found.iter().map(|name| serde_json::from_value(json!(name)).unwrap()).collect();
        // A guard on the schema read: a new variant breaks this match too.
        for collection in &every {
            match collection {
                RowCollection::Projects
                | RowCollection::Outcomes
                | RowCollection::Items
                | RowCollection::Asks
                | RowCollection::Roles
                | RowCollection::Playbooks
                | RowCollection::Rules
                | RowCollection::Routines
                | RowCollection::Channels
                | RowCollection::Contacts
                | RowCollection::Devices
                | RowCollection::Members
                | RowCollection::Places
                | RowCollection::Pages
                | RowCollection::Notices
                | RowCollection::Nodes
                | RowCollection::Models
                | RowCollection::Harnesses
                | RowCollection::Connections
                | RowCollection::Resources
                | RowCollection::Holds
                | RowCollection::Compartments
                | RowCollection::GitAccounts
                | RowCollection::Wakes
                | RowCollection::Threads
                | RowCollection::Skills
                | RowCollection::McpServers
                | RowCollection::Decisions
                | RowCollection::IntegrationConnections
                | RowCollection::IntegrationProfiles
                | RowCollection::IntegrationAccess
                | RowCollection::IntegrationThreadGrants
                | RowCollection::IntegrationAccessRequests
                | RowCollection::Workspace
                | RowCollection::Health
                | RowCollection::Sources
                | RowCollection::Plugins
                | RowCollection::ChannelRules
                | RowCollection::PrLinks
                | RowCollection::Jobs
                | RowCollection::Runs
                | RowCollection::QueueEntries
                | RowCollection::SignIns
                | RowCollection::Things
                | RowCollection::ItemThings
                | RowCollection::RuleUses
                | RowCollection::Snippets => {}
            }
        }
        every
    }
}

/// The rows of one kind, kept to what the caller may see.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RecordRowsArgs {
    pub collection: RowCollection,
    // Only this project's rows; a thread reads its own and the workspace's.
    // No doc comment, as `view`: the description says `project` and `id`,
    // and the Hive's lazy opening has no room for them beside the names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    // Only this thread's rows (no doc comment, as `project`; in the schema a
    // plain string, for the same want of room: a `null` still reads as none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub thread: Option<ThreadId>,
    // Only this id's row (no doc comment, as `project`; `id`, `limit`,
    // `cursor` and `state` say no `null` in the schema, as `thread`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub id: Option<String>,
    /// Default 20 for threads, latest first; at most 1000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "u32")]
    pub limit: Option<u32>,
    // `brief` (a thread's default) or `full`: no doc comment, the words
    // say it and the schemas have no room for one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "ReadView")]
    pub view: Option<ReadView>,
    // The keys to keep of each entry (no doc comment, as `view`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
    // The last page's `next_cursor` (no doc comment, as `view`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub cursor: Option<String>,
    /// One state, no list (`all`: any); asks, notices: default `open`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub state: Option<String>,
}

/// The settings registry with the values set now.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SettingsListArgs {
    /// The project whose settings are read beside the workspace's. A
    /// thread in a project reads its own when left out, and no other.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
}

/// The arguments of `secrets.list`. Both left out: every name it may be
/// told of. A member names an ask's `secret` part (`ask` and `part`
/// together) to be told, of each, whether it may be picked for that part
/// (`reachable`), and where a secret answered to it goes (`target`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SecretsListArgs {
    /// An ask with a `secret` part (with `part`; a member's alone).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<crate::AskId>,
    /// That part's id (with `ask`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// Only names, labels or usernames holding this, case aside.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    /// Only logins for this domain (its registrable domain).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    /// Only items one password manager source synced (`vs_…`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    /// Only secrets of this kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<crate::vault::SecretKind>,
    /// At most this many (1 to 500); left out: every one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// After this name (a page's `next_cursor`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    /// Settings' unlock (`vault.settings_unlock`): the owner's own screen
    /// alone, never a thread's.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub settings_token: Option<crate::dictation::PastedKey>,
}

/// What a thread's turn, branch or working tree changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadChangesArgs {
    /// Left out by a thread: its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// `turn` (the default), `branch` or `working`.
    #[serde(default)]
    pub scope: crate::wire::ChangesScope,
    /// For `branch`: the ref it is compared with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// For `turn`: any transcript seq of the turn whose changes are read, from
    /// its git checkpoints, later turns aside. Left out: the last turn.
    ///
    /// That turn's changes, read from the checkpoints its
    /// folder's git checkout kept as it began and ended, whatever later
    /// turns did to the same files. Any transcript seq of the turn names it
    /// (its message's, say). Left out: the last turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_seq: Option<u64>,
}

/// What rewinding a thread to a message would do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadRewindPreviewArgs {
    /// Left out by a thread: its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// The transcript piece of the member's message it would rewind to.
    pub message_seq: u64,
}

/// A project's items that are no longer owed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ItemsClosedArgs {
    /// Left out by a thread in a project: its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// Only those that changed after this revision. Left out: all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Revision>,
    /// Only the closed item of this id, whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// 20 for threads (latest closed first); at most 200.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    // `brief` (a thread's default) or `full`, the last page's
    // `next_cursor`, and the keys to keep of each item: no doc comments, as
    // `RecordRowsArgs`'s (the words say them; the schemas have no room).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "ReadView")]
    pub view: Option<ReadView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
}

/// A page's content.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PageReadArgs {
    // B95: also read as `id`, the key `page_create` answers with. Not in the schema.
    #[serde(alias = "id")]
    pub page: PageId,
    /// Left out: the newest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    // Hill-Climb Wave 22B: a thread's window on the content, from this line
    // (1-based), this many lines. No doc comments: the tool's description
    // says them, and the schema has no room. A member's read ignores both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_line: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_lines: Option<u32>,
}

/// One thread, for the reads about a thread.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnThreadRead {
    /// Left out by a thread: its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
}

/// The most messages `channel.sent` lists across threads.
pub const CHANNEL_SENT_MOST: u32 = 200;
/// The messages `channel.sent` lists across threads when none is said.
pub const CHANNEL_SENT_DEFAULT: u32 = 50;

/// `channel.sent`: one thread's sends, or what went out from every thread
/// the caller may see, by a message's provider id or newest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelSentArgs {
    /// Left out by a thread: its own (unless `message_id` or `across`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// Only this channel's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// A provider id (as in `[replying to <id>]`): which visible thread or routine sent it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    /// Every visible thread's, newest first.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub across: bool,
    /// Most `across` lists (50; at most 200).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// The most messages `channel.in_app_feed` gives, newest kept.
pub const IN_APP_FEED_MOST: usize = 500;

/// `channel.in_app_feed`: the member's In-app conversation with his
/// assistant, as the chat draws it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelInAppFeedArgs {
    /// The In-app channel, by its name. Left out: the caller's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// Only messages sent after this time (milliseconds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<i64>,
    /// The newest this many (500 at most and by default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// `channel.location`: the latest location someone shares with a line,
/// 1:1 only.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChannelLocationArgs {
    /// The channel, by its name. Left out: the line the thread answers on, else the one line that reads locations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// Whose: a contact (id or name) or `member`. Left out: whoever the thread answers, else the member.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// One project, for the reads about a project.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnProjectRead {
    /// Left out by a thread in a project: its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
}

// One part of a check-in state, read alone and whole: no page cap and no
// `digest_markdown`. `ledger`: the holds, commitments, asks waited on and
// efficiency marks. `needs_recovery`: items whose claim lapsed or was taken
// back. `stalled`: stalled and failed claims, and stuck items. `ready`: the
// ready items, paged. `roles`: each role's room, and the lanes. Said with no
// doc comment, as [`ReadView`]: the words say it and the tool's description
// says the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CheckInStateSection {
    Ledger,
    NeedsRecovery,
    Stalled,
    Ready,
    Roles,
}

// Its digest's delta ("since the last check-in") runs from the revision
// the project's last periodic check-in opened at
// (`Project::last_check_in_rev`). Read mid-check-in, that is the one now
// under way: the delta then says what changed since this check-in opened
// (its own placements and closes among them), never since the one before,
// whose delta that check-in's opening digest already told. A last check-in
// older than `pill_record::DELTA_LOOKBACK_MS` (a day) is read from no
// further back than that, and the delta says it is capped. (A plain
// comment: the doc comment below is the args schema's description, which
// a thread's tool list carries.)
/// `project.check_in_state`: a project, which of its ready items to page,
/// and the one section to read alone, if any.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CheckInStateArgs {
    /// Left out by a thread in a project: its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    // Left out: the whole state, held to a page for a thread. No doc
    // comment here or on `ready_offset`: a check-in's opening is given this
    // schema whole, and has no room for one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "CheckInStateSection")]
    pub section: Option<CheckInStateSection>,
    /// Ready items of this role (id or name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// Ready items nothing holds back, not even a note.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub actionable_only: bool,
    /// At most 50; default 24.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready_limit: Option<u32>,
    // Ready items to skip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready_offset: Option<u32>,
}

/// The reads this sweep added so that what the screens and the hub's
/// socket read, an agent reads too. Each keeps a thread to the projects
/// and threads it may see (never past a sealed compartment, either way)
/// and gives no secret's value.
pub const PARITY_READS: &[&str] = &[
    "usage.dashboard",
    "usage.thread",
    "usage.settings",
    "record.rows",
    "settings.list",
    "secrets.list",
    "hub.status",
    // TP-3: the screens waiting to pair, for the owner's assistant alone
    // (`pill_hub::tools::OWNER_ONLY_TOOLS`); never a key or a digest.
    "device.pairing_requests",
    "thread.changes",
    "items.closed",
    "page.read",
    "channel.sent",
    "project.since_seen",
    "job.output",
    "reply.formats",
    "lifecycle.preflight",
    "plugin.validate",
    "channels.catalog",
    "harness.versions",
    "node.capacity",
    NODE_DIAGNOSTICS_READ,
    "settings.defaults",
    "plugins.available",
    "entities.resolve",
    "thread.find",
    "job.find_verified",
    "channel.in_app_feed",
    // The Inbox's past (`inbox.history`): what the History page lists, a
    // lazy tool held to what the thread sees.
    INBOX_HISTORY_READ,
    "thread.rewind_preview",
    "thread.queued_list",
];

/// The Inbox's past: the asks, notices and integration access requests
/// the member's Inbox lists or listed, answered, withdrawn and dismissed
/// ones too, newest first ([`InboxHistoryArgs`]).
pub const INBOX_HISTORY_READ: &str = "inbox.history";
/// The entries one `inbox.history` page gives when it names no `limit`.
pub const INBOX_HISTORY_DEFAULT: u32 = 40;
/// The most entries one `inbox.history` page gives.
pub const INBOX_HISTORY_MOST: u32 = 100;
/// The most characters an entry's `preview` holds.
pub const INBOX_HISTORY_PREVIEW_MOST: usize = 240;

/// Which of the Inbox's kinds `inbox.history` lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InboxHistoryKind {
    #[default]
    All,
    /// Asks and integration access requests.
    Asks,
    Notices,
}

/// How an entry of `inbox.history` stands, as a filter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InboxHistoryStatus {
    #[default]
    All,
    /// Asks and requests still open, notices still active.
    Open,
    Answered,
    Withdrawn,
    /// Notices no longer active.
    Dismissed,
}

/// `inbox.history`: a page of the Inbox's past, newest first. Every filter
/// given must hold.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct InboxHistoryArgs {
    /// `all` (default), `asks` (access requests too) or `notices`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<InboxHistoryKind>,
    /// `all` (default), `open`, `answered`, `withdrawn` or `dismissed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<InboxHistoryStatus>,
    /// Only this project's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// Only Home's: in no project. Never with `project`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub home_only: bool,
    /// Words each entry holds, case aside.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    /// At or after this time (epoch ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Millis>,
    /// At or before this time (epoch ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Millis>,
    /// 40 when left out, at most 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// A page's `next_cursor`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}

impl InboxHistoryArgs {
    /// The page's size: 40 when left out, held to 1 through 100.
    pub fn limit(&self) -> u32 {
        self.limit.unwrap_or(INBOX_HISTORY_DEFAULT).clamp(1, INBOX_HISTORY_MOST)
    }
}

/// What an `inbox.history` entry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InboxHistoryEntryKind {
    Ask,
    Notice,
    AccessRequest,
}

/// How an `inbox.history` entry stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InboxHistoryEntryStatus {
    Open,
    Answered,
    Withdrawn,
    Active,
    Dismissed,
}

/// How one part of an ask was answered, in an `inbox.history` entry: plain
/// words, never a secret's value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct InboxHistoryAnswer {
    pub text: String,
    /// Whether the words are a person's or an agent's own (typed, an
    /// option's, a model's name), to be shown as written. Left out where
    /// Pill worded the answer, which an app may say in its own language.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own: bool,
}

/// One entry of `inbox.history`, in plain words: never a secret's value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct InboxHistoryEntry {
    pub kind: InboxHistoryEntryKind,
    /// `ask_`, `ntc_` or `irq_`.
    pub id: String,
    pub status: InboxHistoryEntryStatus,
    /// When it last moved: answered, withdrawn, surfaced or posted.
    pub at: Millis,
    pub raised_at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_title: Option<String>,
    /// Who asked or posted it.
    pub who: String,
    /// Whether `who` is a role's or a person's own name, to be shown as
    /// written. Left out where it is Pill's own word for one with no name,
    /// which an app may say in its own language, and by a hub that does not
    /// say which.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub who_own: bool,
    pub title: String,
    /// The answer, the outcome or the words after the title, plain and short.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub preview: String,
    /// An answered ask's answers, one a part that has one to say, in order:
    /// what `preview` joins with `; `, and as short in all. Empty where
    /// `preview` is an answer's note. None for any other entry, and from a
    /// hub that does not say them apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers: Option<Vec<InboxHistoryAnswer>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub blocking: bool,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub parts_count: u32,
    /// The deliverable a notice delivers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deliverable_name: Option<String>,
    /// An access request's integration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integration: Option<String>,
}

fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

/// A page of `inbox.history`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct InboxHistoryOut {
    pub rev: Revision,
    /// How many entries every filter matches, across every page.
    pub total: u32,
    pub has_more: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
    pub entries: Vec<InboxHistoryEntry>,
}

/// The cursor that reads on after an entry: `<at>:<rev>:<id>`.
pub fn inbox_history_cursor(at: Millis, rev: Revision, id: &str) -> String {
    format!("{at}:{}:{id}", rev.0)
}

/// A cursor read back: its `(at, rev, id)`, or why it is not one.
pub fn parse_inbox_history_cursor(cursor: &str) -> Result<(Millis, Revision, String), String> {
    let bad = || format!("`{cursor}` is not a cursor `inbox.history` gave");
    let mut parts = cursor.trim().splitn(3, ':');
    let at = parts.next().and_then(|at| at.parse::<Millis>().ok()).ok_or_else(bad)?;
    let rev = parts.next().and_then(|rev| rev.parse::<u64>().ok()).ok_or_else(bad)?;
    let id = parts.next().filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).ok_or_else(bad)?;
    Ok((at, Revision(rev), id.to_owned()))
}

/// The most ids one `entities.resolve` takes.
pub const ENTITIES_RESOLVE_MOST: usize = 50;

/// `entities.resolve`: rows of the workspace by their ids, whatever their
/// kind (a pasted id, a chip in a message), each as a chip shows it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EntitiesResolveArgs {
    /// At most 50 ids.
    ///
    /// Each of a project (`prj_`), an outcome (`out_`), a task (`itm_`), a
    /// thread (`thr_`), an ask (`ask_`), a notice (`ntc_`), a page (`pag_`),
    /// a routine (`rtn_`), a wiki page (`wk_`), a board message (`bpo_`) or
    /// a View (`spg_`).
    pub ids: Vec<String>,
}

/// `plugin.validate`: a plugin a member built, checked as `plugin.attach`
/// checks it, and nothing attached.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PluginValidateArgs {
    pub kind: crate::places::PluginAttachKind,
    /// Its folder, or a sandbox plugin's program, by its full path on the
    /// hub's machine.
    pub path: String,
    /// For a sandbox plugin: the kept secret its probe is given, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
}

/// `plugins.available`: the plugins found in the hub's plugin folders, of
/// one kind or of every kind.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PluginsAvailableArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<crate::places::PluginAttachKind>,
}

/// `harness.versions`: one harness, or every one the record has.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessVersionsArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
}

/// `node.capacity`: one node, or every paired one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeCapacityArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
}

/// The read of each node's own look at its disk, logs and stores
/// ([`crate::node_diag`]) with how its link stands: read only, from what
/// the hub already holds, never asked of the node. The last look is kept
/// in the hub's memory while the node is away, and gone when the hub
/// restarts. The workspace machines the reader's work reaches (the member
/// every one) and the Agent-Managed servers the reader sees; never a
/// sandbox.
pub const NODE_DIAGNOSTICS_READ: &str = "node.diagnostics";

/// `node.diagnostics`: one node, or every paired one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeDiagnosticsArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
}

/// What a pause, a stop, an archive or a removal would stop, before it is
/// done: the confirm lists it. Settling a thread (`thread.archive`) ends
/// only its board schedules and watches; snoozing it or an outcome is not
/// pausing, and stops none of this.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LifecyclePreflight {
    pub action: LifecycleAction,
    pub target: LifecycleTarget,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LifecycleAction {
    /// A project: nothing new starts; open asks are held until it resumes.
    Pause,
    /// A project: its threads are parked and their claims released; open
    /// asks are held until it starts again.
    Stop,
    /// A project: everything it owns stops and open asks are withdrawn. A thread: its board schedules and watches end.
    ///
    /// Settling a thread (`thread.archive`) cancels its board schedules and ends its watches, leaving everything else it holds intact.
    Archive,
    /// A thread: all it owns stops for good, open asks withdrawn. A connection: routines
    /// reading through it stop (`purge` removes them, `keep` keeps them off).
    ///
    /// A thread (`thread.remove`): everything it owns stops for good, and
    /// its open asks are withdrawn. A connection: the routines that read
    /// through it stop; `purge` removes them, `keep` keeps them off.
    Remove,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LifecycleTarget {
    Project { project: ProjectId },
    Thread { thread: ThreadId },
    Connection { connection: crate::ids::ConnectionId },
}

/// One thing that stops, by its id and its name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Stopping {
    pub id: String,
    pub name: String,
}

/// What would stop, and what becomes of the open asks.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WhatStops {
    /// Threads whose turns stop or that are parked or archived.
    pub threads: Vec<Stopping>,
    /// Routines that stop running (held while paused, off for good once
    /// what they run for is gone).
    pub routines: Vec<Stopping>,
    /// Board schedules that stop sending.
    pub schedules: Vec<Stopping>,
    /// Board watches that stop waking.
    pub watches: Vec<Stopping>,
    /// Wakes that will not fire.
    pub wakes: u32,
    /// Open asks: held until it resumes (`asks_held`), or withdrawn.
    pub asks: Vec<Stopping>,
    #[serde(default)]
    pub asks_held: bool,
}
/// One held attachment the owner chose to see, by where it was held.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RequestAttachmentArgs {
    pub request: crate::ids::RequestId,
    /// The held message's id.
    pub message: String,
    /// Which of its parts, from 0.
    pub part: usize,
}

/// Reads that also write: `render.image` keeps the picture it draws in the
/// hub's uploads; `fleet.check` keeps the release it finds (its manifest,
/// the trust state and when it looked) and tells the record, which may move
/// the workspace's `update_available`; `sandbox.destroy` destroys a kept
/// sandbox and tells the record so; `sandbox.preview_revoke` ends the links
/// into a port at the provider. Their tools are not marked read-only,
/// and a call of one is never stopped where it stands.
/// `memory.import_sessions` takes past sessions into Memory.
/// `sidebar_page.call` may send a command through a View's bridge, and
/// `sidebar_page.action_run` runs a script on a machine and fills a shared
/// dataset: a retry is never safe, nor a call dropped midway.
/// `sidebar_page.contract_store_upsert` writes a project's Kept-in-Pill
/// row (by compare-and-set). `files.download_link` mints a live public
/// capability (a one-shot link anyone holding it may fetch).
pub const READS_THAT_WRITE: &[&str] = &["render.image", "fleet.check", "sandbox.destroy", "sandbox.preview_revoke", DOWNLOAD_LINK_READ, "memory.import_sessions", "sidebar_page.call", "sidebar_page.action_run", CONTRACT_STORE_UPSERT_READ];

/// The hub's own tools that only read, by the names they are offered under:
/// none but `integration_catalog` is in the list of reads ([`reads`]), so a
/// node told of one its thread's list leaves out (the tiered surface) knows
/// by this that a retry is safe. `integration_suggest` writes one thing all
/// the same: its suggestion's card in the thread's transcript, under a new
/// key each call, so a retry after an answer that came late can show a
/// second card. `git_fetch` is not among them: offered to a thread that only
/// reads, yet it moves refs.
pub const HUB_TOOL_READS: &[&str] = &[
    "op_wait",
    "integration_catalog",
    "integration_suggest",
    "integration_plugin_check",
    "integration_owner_step_poll",
    "integration_subscriptions",
    "integration_appdrop_drops",
    "integration_appdrop_crashes",
    "media_render_estimate",
    "media_render_status",
    "deliverable_inspect",
    "deliverable_diff",
    "deliverable_provider_status",
    "card_list",
    "branch_list",
    "git_remote_refs",
    "workflow_guide",
    "workflow_match",
];

/// Reads the member's app makes over its line, outside the list of reads
/// ([`reads`]): never a tool, never in a thread's list, refused to a
/// thread. `files.stream_ticket` makes a short-lived ticket for
/// `GET /files/stream/<ticket>`, a file's raw bytes over HTTP for an app
/// that reaches the hub directly; `files.upload_ticket` one for
/// `PUT /files/upload/<ticket>`, a file sent up whole the same way (never
/// base64 over the line). `deliverables.provider_link`,
/// `deliverables.provider_sync`, `deliverables.provider_status` and
/// `deliverables.provider_purge` are a cloud provider's documents' (DL-4):
/// a Google Doc linked, pulled into Pill and pushed back by the member's
/// own press, its sync state, and its synced copies let go of on
/// disconnect (threads call the same as tools, `deliverable_provider_*`).
/// `release.whats_new`, `pill_router.probe` and `thread.member_messages`
/// were here until 100% MCP tool parity (TP-2): each is now one of the
/// reads, a lazy tool ([`ONCE_MEMBER_ONLY_READS`]).
///
/// `view_contract.*` are a mounted View's typed data (Foundations F2),
/// made by the host chrome alone for the member viewing it: a lease for
/// the version the host mounted, a slot's rows read and written under it,
/// and the Data sources sheet's bindings ([`VIEW_CONTRACT_READS`]); a
/// write prepared and committed only once the host confirmed it (F3:
/// `view_contract.write` itself answers `confirmation_required`). Never
/// a tool and never carried by a View's generic bridge
/// (`sidebar_page.call`).
///
/// `view_offer.*` are a View offer's (Foundations F4-A,
/// [`VIEW_OFFER_READS`]): evaluated, shown, answered and previewed by the
/// host chrome alone for the member it runs for; and a built-in View's
/// newer version, listed (`view_offer.updates`), looked at
/// (`view_offer.update_check`) and taken by the member's own press
/// (`view_offer.update`, which publishes it), or one put back as shipped
/// (`view_offer.reset`, which does too).
pub const APP_ONLY_READS: &[&str] = &[
    "files.stream_ticket",
    "files.upload_ticket",
    "deliverables.provider_link",
    "deliverables.provider_sync",
    "deliverables.provider_status",
    "deliverables.provider_purge",
    "cards.get",
    "cards.list",
    "cards.share",
    "cards.revoke",
    "cards.action",
    "cards.approval",
    "cards.approve",
    "view_contract.open",
    "view_contract.read",
    "view_contract.write",
    "view_contract.close",
    "view_contract.bindings_list",
    "view_contract.bind",
    "view_contract.unbind",
    "view_contract.prepare",
    "view_contract.commit",
    "view_offer.evaluate",
    "view_offer.current",
    "view_offer.respond",
    "view_offer.preview_bundle",
    "view_offer.updates",
    "view_offer.update",
    "view_offer.update_check",
    "view_offer.reset",
    // Metered media renders (NI-W7): the thread card and the Tray read
    // them; a thread reads its own with `media_render_status`.
    "media_renders.list",
    "media_renders.get",
    SIGNATURE_STATUS_READ,
    SECRET_HISTORY_READ,
    WALLET_LIST_READ,
    // A cloud sandbox screen's VNC, opened by the owner's app: a thread sees
    // its screen through `sandbox_screen_action`.
    SESSION_VNC_TICKET_READ,
];

/// Each connected Stripe Link account's cards, bank accounts and balance,
/// never a card's number: among [`APP_ONLY_READS`], for the owner's Settings
/// alone. A thread reads its own account's with `integration_exec`.
pub const WALLET_LIST_READ: &str = "integration.wallet_list";

/// A ticket to a cloud sandbox screen's VNC, among [`APP_ONLY_READS`]: it
/// opens one WebSocket the hub carries to the provider's. The owner's app's
/// alone, as a running session's live frames are.
pub const SESSION_VNC_TICKET_READ: &str = crate::integration_sessions::SESSION_VNC_TICKET_READ;

/// The earlier versions kept of an agent-made secret, by their metadata
/// ([`crate::vault::SecretHistoryArgs`]): among [`APP_ONLY_READS`], for
/// Settings' Vault. Never a value, never a thread's.
pub const SECRET_HISTORY_READ: &str = "secret.history";

/// A View offer's reads (Foundations F4-A), among [`APP_ONLY_READS`]: the
/// member's app asks whether a reviewed stock View was earned for a scope,
/// shows its one card and answers it, its state kept in the hub's private
/// `view_offers.db` ([`crate::view_offers`]); and reads which built-in
/// Views have a newer version, takes one, and puts one back as shipped. Never a tool, never in a
/// thread's list, never carried by a View's generic bridge.
pub const VIEW_OFFER_READS: &[&str] = &["view_offer.evaluate", "view_offer.current", "view_offer.respond", "view_offer.preview_bundle", "view_offer.updates", "view_offer.update", "view_offer.update_check", "view_offer.reset"];
/// pill.link cards' reads, among [`APP_ONLY_READS`] (PC-3): a card as the
/// In-app chat draws it (`cards.get`), a project's or the Assistant's
/// shared links (`cards.list`), and the member's own *Share as pill.link*,
/// *Revoke*, an interactive card's action from the chat's frame, and a
/// share's terms and its approval with the password its link gets
/// (`cards.approval`, `cards.approve`).
pub const CARD_READS: &[&str] = &["cards.get", "cards.list", "cards.share", "cards.revoke", "cards.action", "cards.approval", "cards.approve"];

/// Where a Deliverable's signature stands (NI-W6): the DocuSign envelopes
/// the hub follows that pin it, newest first, held to the Deliverables the
/// caller sees. `{ deliverable, refresh? }` (a refresh reads DocuSign now,
/// never within 16 minutes of the envelope's last read) or
/// `{ deliverables: [..] }` (at most 50). The member's app's alone, among
/// [`APP_ONLY_READS`].
pub const SIGNATURE_STATUS_READ: &str = "deliverables.signature_status";

/// A mounted View's typed data reads, among [`APP_ONLY_READS`].
pub const VIEW_CONTRACT_READS: &[&str] = &[
    "view_contract.open",
    "view_contract.read",
    "view_contract.write",
    "view_contract.close",
    "view_contract.bindings_list",
    "view_contract.bind",
    "view_contract.unbind",
    "view_contract.prepare",
    "view_contract.commit",
];

/// A project's Kept-in-Pill contract rows, as its agents keep them current
/// (Foundations F2): lazy tools of the View family, never core.
pub const CONTRACT_STORE_LIST_READ: &str = "sidebar_page.contract_store_list";
pub const CONTRACT_STORE_UPSERT_READ: &str = "sidebar_page.contract_store_upsert";

/// The member's own past messages in a thread, newest page first
/// ([`ThreadMemberMessagesArgs`]): what the composer's Up steps back
/// through when the transcript window on screen holds none of them (a long
/// thread opened at its tail). A thread reads, of a thread it sees, the
/// messages of the member its turn runs for (else the workspace's owner).
pub const THREAD_MEMBER_MESSAGES_READ: &str = "thread.member_messages";

/// A temporary download link to one file through the hub's pill.link
/// relay ([`DownloadLinkArgs`]).
pub const DOWNLOAD_LINK_READ: &str = "files.download_link";

/// A cloud provider's documents' reads, among [`APP_ONLY_READS`].
pub const PROVIDER_READS: &[&str] = &["deliverables.provider_link", "deliverables.provider_sync", "deliverables.provider_status", "deliverables.provider_purge"];

/// Reads of sandboxes offered as tools to every thread but a contact's
/// conversation, beside its tier's own: never in a tier's list. A preview
/// of the thread's own cloud sandbox, or of one its job kept, and its links
/// revoked; and a kept one destroyed. Who may reach which sandbox the hub checks on each call.
pub const SANDBOX_ONLY_READS: &[&str] = &["sandbox.preview", "sandbox.preview_revoke", "sandbox.destroy"];

/// Reads a member alone makes: never offered to a thread as a tool. None
/// since 100% MCP tool parity (TP-2): a read is a tool, held by its own
/// handler to what the calling thread may see ([`ONCE_MEMBER_ONLY_READS`]).
/// A read added here again needs an entry in the audited physical and
/// security kernel (`wiki: architecture/mcp-tool-parity` §2).
pub const MEMBER_ONLY_READS: &[&str] = &[];

/// The reads that were the member's alone ([`MEMBER_ONLY_READS`]) or the
/// member's app's ([`APP_ONLY_READS`]) until 100% MCP tool parity (TP-2):
/// each now a lazy tool (found with `tool_find`, in no tier's core list),
/// held by its own handler. Refused to a contact's conversation; those that
/// reach the workspace's own (its machines, its Git accounts, its Memory,
/// a move of the hub) to a thread with a side of its work in a sealed
/// compartment too; the rest held to what the thread sees (a View, a
/// thread, a wiki, a kept file it may send, a held file revealed to the
/// owner's assistant alone). None takes or gives a secret's value:
/// `pill_router.probe` takes no key, and `git.verify` refuses a pasted
/// token from a thread.
pub const ONCE_MEMBER_ONLY_READS: &[&str] = &[
    "sidebar_page.dataset_get",
    "sidebar_page.call",
    "sidebar_page.action_run",
    "assistant.request.attachment",
    "attachment.picture",
    "attachment.file",
    "wiki.asset_read",
    "skill.get_file",
    "node.detect_local_skills",
    "git.detect",
    "git.verify",
    "hub.move_preflight",
    "memory.detect",
    "memory.import_sessions",
    "release.whats_new",
    "pill_router.probe",
    THREAD_MEMBER_MESSAGES_READ,
];

/// `pill_router.probe`: a look at a pill-router, connected or not. A
/// thread gives no key: one is sent only to the pill-router the workspace
/// connected, at its own address, and the key the hub keeps for it is
/// never said back. The member's app also sends the key the member typed
/// (`api_key`, no field of this schema).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PillRouterProbeArgs {
    /// Its address (`http(s)://host:port`). Left out: the connected
    /// pill-router's, else pill-router on the hub's machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// `models.search`: models.dev's public catalog, searched in the copy the
/// hub keeps, so nothing typed leaves it. Answered, and offered to agents,
/// only by a hub that says [`MODELS_SEARCH_FEATURE`].
pub const MODELS_SEARCH_READ: &str = "models.search";
/// The product feature `models.search` waits for.
pub const MODELS_SEARCH_FEATURE: &str = "provider_model_picker";
/// The most models one search answers.
pub const MODELS_SEARCH_MOST: usize = 50;
/// The longest a search is, in characters.
pub const MODELS_SEARCH_Q_MOST: usize = 120;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ModelsSearchArgs {
    /// Words of a model's id or name, at least 2 characters.
    pub q: String,
    /// The most to answer, 1 to 50 (left out: 50).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}

impl ModelsSearchArgs {
    pub fn limit(&self) -> usize {
        self.limit.unwrap_or(MODELS_SEARCH_MOST).clamp(1, MODELS_SEARCH_MOST)
    }
}

/// The whole schema of `T`, the types it names among them.
pub fn schema_of<T: JsonSchema>() -> Value {
    serde_json::to_value(schemars::schema_for!(T)).unwrap_or(Value::Null)
}

/// Every read, in order.
pub fn reads() -> Vec<ReadSpec> {
    vec![
        ReadSpec {
            name: "board.list_channels",
            description: "List the channels of a project's agent board as a tree of slash paths, each with its topic, thread and message counts, its newest seq, what the caller has not read yet, and whether the caller pinned or muted it. A thread lists its own project's.",
            args: schema_of::<BoardListChannels>(),
        },
        ReadSpec {
            name: "board.read",
            description: "Read a project's agent board: a channel (`dev/hub`): a summary per thread; `thread`: one; `threads`: up to 12; a subtree (`dev/`) or `all`: every message. `latest_only` (with `thread`/`threads`): newest reply. Find words: `board_search`; counts: `board_stats`.\n\nRead a project's agent board. A channel (`dev/hub`) gives one summary per thread (its root, reply count and last reply); `thread` gives one whole thread with its lease and schedules; `threads` (up to 12 seqs, any in each thread; not with `thread`, `channel`, `all` or `wait`) gives a summary of each in the order asked, `missing` the seqs that name no thread you may read and, on `after`, `unchanged` those with nothing new; `latest_only` gives one thread's newest matching reply alone, or each of `threads` with its root as a header beside its last reply; a subtree (`dev/`) or `all` gives every message in seq order (the firehose). Filters combine: `by` handle, `labels` (`key`, `key=value`, `key=a|b`; matched on the message or its thread's root), `text`, `re` (a thread), `mentions`, `after`/`before` a seq (both: a range, only the seqs strictly between, `after` below `before`), `limit` (15; at most 500; `more` says there are others). With `wait` (seconds, at most 300; not with `before`) it returns as soon as something newer than `after` matches. Every answer ends with `next`: the command to run to keep reading.",
            args: schema_of::<BoardReadArgs>(),
        },
        ReadSpec {
            name: "board.search",
            description: "Search a project's whole agent board for words, in message bodies and labels (`crates/hub/src/board.rs` and `task=ready` are one word each), newest match first, optionally in one channel or a subtree (`in`). Page with `before` the last seq a page gave.",
            args: schema_of::<BoardSearchArgs>(),
        },
        ReadSpec {
            name: "board.tasks",
            description: "List a project's board tasks: their seq, brief, state (waiting, ready, claimed, blocked, completed, failed, canceled), labels, routing, dependencies and live lease. Filter by channel or subtree, `state` (`open` is every unfinished one, `all` every one), labels and author.",
            args: schema_of::<BoardTasksArgs>(),
        },
        ReadSpec {
            name: "board.leases",
            description: "List who holds which of a project's board tasks right now: the task, its holder's handle, when the lease ends, how often it was renewed. `mine`: only the caller's. All tasks, held or not: `board_tasks`.",
            args: schema_of::<BoardOnProject>(),
        },
        ReadSpec {
            name: "board.schedules",
            description: "List a project's board schedules: what each posts and where, its creator's handle, when it next sends, how it repeats and how many times it has sent. `mine` lists only the caller's.",
            args: schema_of::<BoardOnProject>(),
        },
        ReadSpec {
            name: "board.watches",
            description: "List the watches on a project's board: which thread is woken, on what (posts, replies, labels, tasks, acks) in which channels and with which filters, and whether a wake is waiting for its next turn. `mine` lists only the caller's.",
            args: schema_of::<BoardOnProject>(),
        },
        ReadSpec {
            name: "board.stats",
            description: "Count a board's activity over a time back (an hour when left out), in a channel, a subtree or all of it: messages a minute, the agents that posted, open tasks and live leases.",
            args: schema_of::<BoardStatsArgs>(),
        },
        ReadSpec {
            name: "board.grants_explain",
            description: "Say what a caller (a handle, a thread id, or `outside:<name>`) may do on one channel of a project's board, and which grant decided each permission: the most specific channel pattern wins, then the closest principal.",
            args: schema_of::<BoardGrantsExplain>(),
        },
        ReadSpec {
            name: "files.list_on_node",
            description: "List a folder on any connected machine, or the hub's kept files, through the hub: name `node` (id/name; hub for kept files) or `place`, and `path` (absolute or ~). Paged by `after`; `depth` (to 5) lists a tree; `glob` filters. Use `files_find` to locate unknown project folders/paths. No ask.",
            args: schema_of::<crate::node_files::NodeListArgs>(),
        },
        ReadSpec {
            name: "files.read_from_node",
            description: "Read a file on any connected machine or hub kept files: name `node` (id/name; hub for attachments) or `place`, and `path` (absolute or ~). By bytes (`offset`, <=256 KiB `length`, text/base64) or numbered lines (`start_line`/`end_line`/`tail_lines`). If a listing doesn't show the file, locate it with `files_find` instead of guessing. No ask; to keep one, `files_save_from_node`.",
            args: schema_of::<crate::node_files::NodeReadArgs>(),
        },
        ReadSpec {
            name: "files.grep",
            description: "Search a folder on any connected machine as ripgrep does (`.gitignore`d and hidden files left out): `query` in file contents, or names with `what`. Name the `node` or a `place` and the folder `path` (absolute, or under ~). `regex` for a pattern; case counts only for a capital unless `case_sensitive`. `glob` filters files; `context_lines` (0-5); `limit` (50, at most 200). With no ask.",
            args: schema_of::<crate::node_files::NodeGrepArgs>(),
        },
        ReadSpec {
            name: "files.volumes",
            description: "List a connected machine's volumes: Home, the startup disk, external, USB and network drives, each with its status (ready, needs_permission, unreadable), the permission to grant and a hint, its space, and how far Quick Go-To has indexed it, and whether the machine can show a file in its file manager (`can_reveal`, for `files_reveal`). `fresh` looks again now.",
            args: schema_of::<crate::node_files::NodeVolumesArgs>(),
        },
        ReadSpec {
            name: "files.find",
            description: "Quick Go-To: find files and folders by fuzzy name or path on a connected machine, across Home, project folders, ready volumes and threads' own folders, in milliseconds. A query that is a path (`/..`, `~/..`) is looked up as well (`path_jump`). Filter by `volume`, `root` or `kind`. Hits carry UTF-16 match indices and a 0..10000 score.",
            args: schema_of::<crate::node_files::NodeFindArgs>(),
        },
        ReadSpec {
            name: "files.recent",
            description: "What changed lately on a connected machine, in one call: each thread's own folder you may see (newest entries, files first, with its title and project) and the newest files across Home and volumes. `scope` is threads, volumes or all.",
            args: schema_of::<crate::node_files::NodeRecentArgs>(),
        },
        ReadSpec {
            name: "files.reveal",
            description: "Show a file or folder in the desktop's file manager on a connected machine (Finder, Explorer, the Linux desktop's), selected in its folder. Name the `node`, a `place` or a `thread`, and the `path` (absolute, or under the home folder). Only on a machine whose `files_volumes` says `can_reveal`; use it when the member asks to see a file there.",
            args: schema_of::<crate::node_files::NodeRevealArgs>(),
        },
        ReadSpec {
            name: "render.image",
            description: "Draw a PNG the hub keeps from your data, no SVG or script of your own: a `table`, decision `cards` (2 to 4), a `brief` (`metrics`, then `sections`) or a `chart` (bar, hbar, line, progress), light or dark, readable on a phone. On a channel pass its `attachment_id` in `channel_send` `attachments`; in the app show it as `![title](pill-att://att_...)`. Latin, Greek and Cyrillic only (no emoji or CJK).\n\nDraw a crisp PNG the hub keeps as an attachment, laid out by the hub from your data: a `table` (`columns`, `rows`), decision `cards` (2 to 4 side by side), a `brief` (`metrics` across the top, then `sections` of fields and bullets) or a `chart` (`chart_type` bar, hbar, line or progress, with `labels` and `series`), light or dark, wrapped to fit and readable on a phone. Use it for comparisons, options, metrics, long multi-part answers and charts, above all on channels. On a channel, send it by passing `attachment_id` in `channel_send` `attachments` (never as markdown there); in the app, show it in a reply as `![title](pill-att://att_...)` with `inline_ref`. Its font covers Latin, Greek and Cyrillic letters, digits and common punctuation: no emoji, CJK, Arabic, Hebrew or Thai, which are refused (write them out in words).",
            args: schema_of::<crate::visual::RenderImageArgs>(),
        },
        ReadSpec {
            name: "attachment.picture",
            description: "A picture the hub keeps, by its attachment id (`att_...`), as base64 with its type (as an image, where your tools show one); with `max_px`, a PNG larger than that as a thumbnail. To keep it: `attachment_save`. A thread reads only one it may send (the owner's assistant any, other work the member's own); never a contact's conversation or a sealed compartment's.\n\nA picture the hub keeps, by its attachment id (`att_...`, from `render.image` or a channel), as base64 with its type, for the app to show a `pill-att://` link; with `thread`, only one that thread may send; with `max_px`, a PNG larger than that as a thumbnail (`fit: cover`, a square cut from its middle). PNG, JPEG, GIF or WebP alone. A thread reads only one it may send (the owner's assistant any, other work the member's own); never a contact's conversation or a sealed compartment's.",
            args: schema_of::<crate::visual::AttachmentPictureArgs>(),
        },
        ReadSpec {
            name: "attachment.file",
            description: "Any file the hub keeps, by its attachment id (`att_...`), as base64 with its name and type: whole up to 25 MiB, or in pieces (`offset`, `length`, at most 4 MiB). To keep it in your folder: `attachment_save`. A thread reads only one it may send (the owner's assistant any, other work the member's own); never a contact's conversation or a sealed compartment's.\n\nAny file the hub keeps, whole, by its attachment id (`att_...`), as base64 with its name and the type its bytes say it is, for the app to open or save a file a message carried; with `thread`, only one that thread may send. Whole at most 25 MiB; any size in pieces of at most 4 MiB (`offset`, `length`), each answered with the file's `size` and whether it reached the end (`eof`). A thread reads only one it may send (the owner's assistant any, other work the member's own); never a contact's conversation or a sealed compartment's.",
            args: schema_of::<crate::visual::AttachmentFileArgs>(),
        },
        ReadSpec {
            name: "git.detect",
            description: "What the connected machines are signed in to on Git forges: on each, the forges' own CLIs (`gh`, `glab`, `fj`), whether each is there, the host and login it is signed in to, whether that account is added, and the `git_account.add` that adds it where it is not. `fresh` looks again. Never a contact's conversation or a sealed compartment's.",
            args: serde_json::json!({ "type": "object", "properties": { "fresh": { "type": "boolean", "description": "Look again on every connected machine." } } }),
        },
        ReadSpec {
            name: "git.verify",
            description: "Check a Git account as `git_account.add` takes it, without adding it: `ok`, or why not. A thread names a kept secret (`secret_ref`) or a CLI on a node, never a token.\n\nCheck a Git account as `git_account.add` would take it, without adding it: its forge (`github`, `gitlab`, `forgejo` or `other`), `host` or `base_url`, `login`, and `sign_in`: a CLI signed in on a node (`{kind: cli, node, program}`), or a secret kept for it (`{kind: app, secret_ref, how}`, `how` one of `token`, `oauth`, `sso`). Answers `ok`, or why not in words. A thread never sends a token: name a kept secret. Never a contact's conversation or a sealed compartment's.",
            // As `git_account.add` takes it, but for the id it would choose:
            // a check makes no account, so names none.
            args: {
                let mut args = schema_of::<crate::command::GitAccountAdd>();
                if let Some(Value::Object(properties)) = args.get_mut("properties") {
                    properties.remove("id");
                }
                // And the definitions only the id named (its pattern would
                // say the schema names a Git account where it names none).
                while let Some(Value::Object(defs)) = args.get("$defs") {
                    let mut rest = args.clone();
                    if let Some(map) = rest.as_object_mut() {
                        map.remove("$defs");
                    }
                    let used = |name: &str, defs: &serde_json::Map<String, Value>| {
                        let reference = format!("\"#/$defs/{name}\"");
                        rest.to_string().contains(&reference) || defs.iter().any(|(other, def)| other != name && def.to_string().contains(&reference))
                    };
                    let unused: Vec<String> = defs.keys().filter(|name| !used(name, defs)).cloned().collect();
                    if unused.is_empty() {
                        break;
                    }
                    if let Some(Value::Object(defs)) = args.get_mut("$defs") {
                        for name in unused {
                            defs.remove(&name);
                        }
                    }
                }
                args
            },
        },
        ReadSpec {
            name: "memory.detect",
            description: "What there is to bring into Memory: on each connected machine, the harnesses it has, whether each is signed in, and the past sessions each keeps (where, how many, how big, how new), with the open session format's version, schema and an example for sessions from anywhere else. `fresh` looks again rather than give the last look. Never a contact's conversation or a sealed compartment's.",
            args: schema_of::<crate::session_format::MemoryDetectArgs>(),
        },
        ReadSpec {
            name: "memory.import_sessions",
            description: "Bring past sessions into Memory: files in the open session format (`<id>.session.jsonl`), each taken whole or refused with what is wrong on which line; at most 100 files and 12 MiB. It writes Memory: never a contact's conversation's, a sealed compartment's or a thread's that only reads.\n\nBring past sessions into Memory: files in the open session format (`<id>.session.jsonl`, the first line the session, every later line one entry), each checked line by line and taken whole or refused with what is wrong on which line. At most 100 files and 12 MiB together, 8 MiB a file. Taken again, a session with the same id replaces the one before. It writes Memory: never a contact's conversation's, a sealed compartment's or a thread's that only reads.",
            args: schema_of::<crate::session_format::MemoryImportArgs>(),
        },
        ReadSpec {
            name: "wiki.index",
            description: "List a project's wiki pages: each one's slug, title, one-line summary, version, freshness (fresh, aging, stale, needs review), whether it is pinned, why it was flagged and what touched it, with the Hive Review schedule and each folder summed up with its `index` overview (`folders`). A thread lists its own project's. `archived` lists archived pages too; `prefix` one subwiki alone.",
            args: schema_of::<WikiIndexArgs>(),
        },
        ReadSpec {
            name: "wiki.read",
            description: "Read a wiki page. Omit `view`: long pages return headings, then read by `section`; `\"full\"` forces all. `version`: older one; pass it to `wiki_write` as `expected_version`.",
            args: schema_of::<WikiReadArgs>(),
        },
        ReadSpec {
            name: "wiki.search",
            description: "Search a project's wiki for words in any page's slug, title, summary or body, best match first, with a snippet of each. A thread searches its own project's. `prefix`: one subwiki alone.",
            args: schema_of::<WikiSearchArgs>(),
        },
        ReadSpec {
            name: "wiki.history",
            description: "Read a wiki page's revisions, newest first: who, when, `change_summary`, what each replaced (`superseded`). `before`: older than that version.",
            args: schema_of::<WikiHistoryArgs>(),
        },
        ReadSpec {
            name: "outward.list",
            description: "List outward actions you may see (charges, emails, bookings, tickets), newest first: filter by `project`, `status` or `query` (ids, words).",
            args: schema_of::<crate::outward::OutwardListArgs>(),
        },
        ReadSpec {
            name: "sidebar_page.guide",
            description: "Read before you publish a persistent sidebar View (`sidebar_page_upsert`): when to suggest one at all, the kit (`pill-kit.css`), colorless `pill.charts`, the `window.pill` SDK, the lint rules a publish is refused on, and the icons.",
            args: schema_of::<crate::sidebar_page::SidebarPageGuideArgs>(),
        },
        ReadSpec {
            name: "sidebar_page.list",
            description: "List Views and pinned deliverables you may see: your project's (or `project`, `home`, or `all`), in sidebar order, with each one's live version and status.",
            args: schema_of::<crate::sidebar_page::SidebarPageListArgs>(),
        },
        ReadSpec {
            name: "sidebar_page.read",
            description: "Read a View or pinned deliverable by `page` or `slug`: its manifest, versions, actions and datasets; with `html`, the version's `index.html` to edit.",
            args: schema_of::<crate::sidebar_page::SidebarPageReadArgs>(),
        },
        ReadSpec {
            name: "sidebar_page.diagnostics",
            description: "Read what went wrong when a View ran: its recent runtime errors with stack and console tail, failed actions, and its last good version.",
            args: schema_of::<crate::sidebar_page::SidebarPageOnRead>(),
        },
        ReadSpec {
            name: "sidebar_page.store_get",
            description: "Read a View's store: one `key` with its value and revision (its `expected_rev` to set it), or every key.",
            args: schema_of::<crate::sidebar_page::SidebarPageStoreGetArgs>(),
        },
        ReadSpec {
            name: "sidebar_page.dataset_get",
            description: "A View's named dataset with its content and freshness, of a View the caller sees.",
            args: schema_of::<crate::sidebar_page::SidebarPageDatasetGetArgs>(),
        },
        ReadSpec {
            name: "sidebar_page.call",
            description: "One tool call a View makes through its bridge, as the member viewing it, or as the calling thread itself (never with more than it may do alone): any read or command the View's bridge carries, never a secret, noted as made through the View.",
            args: schema_of::<crate::sidebar_page::SidebarPageCallArgs>(),
        },
        ReadSpec {
            name: "sidebar_page.action_preflight",
            description: "Check a View's actions can run on their nodes before you publish or after a failure: the node there and answering, the interpreter and `uv` on its own `PATH`, the PEP 723 dependencies resolved, each named secret kept, and whether the node's owner approved the closure. Runs no action.",
            args: schema_of::<crate::sidebar_page::SidebarPageActionPreflightArgs>(),
        },
        ReadSpec {
            name: "sidebar_page.action_run",
            description: "Run one of a View's actions now, as the member viewing it, or for a thread that sees the View: its arguments go on stdin as JSON, its stdout JSON fills its dataset. Only an action its node's owner approved; one given a member's sign-in runs for that member alone, never a thread. Queued while its node is away.",
            args: schema_of::<crate::sidebar_page::SidebarPageActionRunArgs>(),
        },
        ReadSpec {
            name: CONTRACT_STORE_LIST_READ,
            description: "List the rows a project keeps in Pill for one Data Contract (e.g. `work.items@1`), which its Views show when they are kept in Pill: stable by `id`, each with its `rev`.",
            args: schema_of::<crate::view_contracts::ContractStoreListArgs>(),
        },
        ReadSpec {
            name: CONTRACT_STORE_UPSERT_READ,
            description: "Add, change or `remove` one row a project keeps in Pill for a Data Contract, by compare-and-set: its whole `data` as the contract says, `expected_rev` from the list (left out with `id` for a new row). Views reading it are told.",
            args: schema_of::<crate::view_contracts::ContractStoreUpsertArgs>(),
        },
        ReadSpec {
            name: "deliverables.list",
            description: "List deliverables you may see, newest change first: filter by `project`, `thread` or `outcome`, or a machine's file by `node` and `path`; archived ones with `include_archived`.",
            args: schema_of::<crate::deliverable::DeliverablesListArgs>(),
        },
        ReadSpec {
            name: "deliverables.get",
            description: "Read a deliverable's metadata without reading file bytes: head revision, proposals, open notes and drafts (head only — call `deliverables_revisions` for full revision history/lineage). Prefer over `deliverable_inspect` when file read is restricted. To keep its file in your folder: `deliverable_save`.",
            args: schema_of::<crate::deliverable::DeliverableGetArgs>(),
        },
        ReadSpec {
            name: "deliverables.revisions",
            description: "Read a deliverable's revisions in lineage order (oldest first, the newest `limit`): each one's state, parents, summary and change set.",
            args: schema_of::<crate::deliverable::DeliverableRevisionsArgs>(),
        },
        ReadSpec {
            name: "deliverables.notes",
            description: "Read a deliverable's notes, oldest first, a batch at a time: filter by `revision`, `status` or `batch_state`; `more` says there are others, read on with `after` set to `next_after`. Drafts are their author's alone.",
            args: schema_of::<crate::deliverable::DeliverableNotesArgs>(),
        },
        ReadSpec {
            name: "deliverables.pins",
            description: "List pinned deliverables on notices or asks (requires at least one of `notice`, `notices`, `ask`, or `asks`; empty `{}` is refused): pinned revision, current head, staleness, and answer.",
            args: schema_of::<crate::deliverable::DeliverablePinsArgs>(),
        },
        ReadSpec {
            name: "wiki.asset_list",
            description: "List your project's wiki pictures, newest first, with each `uri` and `markdown`, to reuse rather than upload again.",
            args: schema_of::<WikiAssetListArgs>(),
        },
        ReadSpec {
            name: "wiki.asset_read",
            description: "See a picture your project's wiki keeps, by its id (`was_...`) or `pill-wiki-asset://` link: as an image where your tools show one, else base64 with its type (an SVG or AVIF always). With `max_px`, a PNG larger than that as a thumbnail. To keep the file: `wiki_asset_save`. A thread reads only a wiki it may read.",
            args: schema_of::<WikiAssetReadArgs>(),
        },
        ReadSpec {
            name: "skill.get_file",
            description: "Read one file of a skill the hub keeps, whole: pass `id` (`skl_...`, never its name: `record_rows` `skills`) and `path`; requires the skill's current audience to reach this thread. Returns its hash, size, executable bit and bytes (as `utf8` when text, else `base64`).",
            args: schema_of::<crate::skills_mcp::SkillGetFileArgs>(),
        },
        ReadSpec {
            name: "node.detect_local_skills",
            description: "List the skill folders a node still holds on its own disk (never changed): each one's slug, path, file count, size, whether it has a `SKILL.md`, and whether the hub keeps a skill of that slug already, so it can be made again on the hub.",
            args: schema_of::<crate::skills_mcp::DetectLocalSkillsArgs>(),
        },
        ReadSpec {
            name: "node.telemetry",
            description: "Read a connected machine's live usage: CPU, memory, GPU, disk, network and battery, and its top apps by memory and by power (names only).\n\nRead a connected machine's live telemetry from its own OS: CPU (busy, user, system, cores, 1-minute load), memory (used, total, pressure, by type), GPU, startup disk, network rates and battery, each with a minute of history, and the top apps by memory and by power (helpers folded into their app, `process_count`; names only, never command lines). A part the machine cannot say is left out. `available: false` with `why` (`offline`, `update_needed`) when it cannot answer now. Sampled only while read.",
            args: schema_of::<crate::telemetry::NodeTelemetryArgs>(),
        },
        ReadSpec {
            name: "accounts.list",
            description: "List the model accounts (subscriptions signed in, API providers by key): each one's plan, address, format, models, usage windows (share used, when each resets), saved resets, the member's caps, and how routing picks among them. Change them with the `account_*` and `workspace_set_routing` tools.\n\nList the model accounts: subscriptions signed in and API providers by key, each with its plan, address, format, the models it serves, its usage windows (share used and when each resets), its saved resets (banked, with what each clears, the models it covers, when it expires and whether it is spent when best), the member's caps, and how routing picks among them (quota-aware, expiry-aware, combined or separate limits, saved resets spent by themselves). Change them with the `account_*` and `workspace_set_routing` tools.",
            args: schema_of::<ReadAll>(),
        },
        ReadSpec {
            name: "hub.reset_plan",
            description: "Read the hub's plan for the saved (banked) resets of the accounts you can see: a verdict, which resets to spend and when (and what each gives back), those held, those lapsing soon, those more use would unlock, and whether each will be needed before it lapses. Spend one with `account_spend_reset`, arm one with `account_spend_when_best`.\n\nRead the hub's plan for the saved (banked) resets of the accounts you can see: a one-line verdict, the resets to spend and when (with the share each gives back, the hours of use that is, and when the window would have reset by itself or whether the week starts again), those held, those that lapse soon and when best to spend them, those below their claim threshold that more use would unlock, and per account and scope whether every reset will be needed before it lapses. Spend one with `account_spend_reset`, arm one with `account_spend_when_best`.",
            args: schema_of::<ResetPlanArgs>(),
        },
        ReadSpec {
            name: "places.list",
            description: "List where work runs: hub, nodes (state, system, connected, skills/MCP, Isolated VM), sandbox providers, hub move. Change via `place_*`, `node_set_skills`/`node_set_mcp_servers`, `node_vm_configure`. Project-managed servers: `agent_node_list`. Member-only changes.\n\nList where work runs: the hub (its machine's name and system, whether it is running or paused, and how screens reach it), the node on the hub's own machine, every other node (running, paused or off, its system, and whether it is connected), each node's own skills and MCP servers (shared by every harness on that node, never by another node; one with `projects` only by those projects' threads), the sandbox providers with what each reports, and a move of the hub under way. Change a place with `place_add`, `place_update` and `place_remove`, a node's skills and MCP servers with `node_set_skills` and `node_set_mcp_servers`, the node on the hub's machine with `workspace_set_hub_node`, and a node's Isolated VM (`microvm`: whether its machine can run one and why not, what runs it, on or off, idle sleep, memory cap, `network` (its VMs' default: `on`, `lan`, `tailnet`) and the VMs it has now) with `node_vm_configure` and `node_vm_stop`; a project or a thread narrows a VM's network with `project_set_vm_network` or `thread_set_vm_network`; and a node's computer use (`computer_use`: its `settings`, on by default, and the `status` it said: whether its driver runs, its OS permissions, who holds the desktop) with `node_cua_configure`, `node_cua_restart`, `node_cua_release_lease` and `thread_cua_stop`. Nodes, sandbox providers and pausing or moving the hub are the member's to change.",
            args: schema_of::<ReadAll>(),
        },
        ReadSpec {
            name: "places.targets",
            description: "List runnable targets: `sandbox:<provider>`, `vm:<node>`, `node:<node>`, with readiness/reason, `default` and `safest`. Scoped to what reaches caller or `project`. Inside an Isolated VM, only VMs show. Project-managed servers: `agent_node_list`.\n\nA thread runs at its own target, else its role's (`role_update` with `target`, the member's alone; `clear: [\"target\"]` empties it), else its project's, else the workspace's `default`. List where a run can start, read from Places in three groups: sandbox providers (`sandbox:<provider>`), each node's Isolated VM (`vm:<node>`: the run's commands run in a microVM on that node, which sleeps when idle) and the nodes themselves (`node:<node>`). Each target has its name, whether a run can start there now and, if not, why. Also where new runs start (`default`, set with `workspace_set_target`) and the safest target there is now (`safest`: a sandbox provider with a sandbox ready, else an Isolated VM, else a node). A thread, or `thread` or `project` given, sees only the nodes whose place reaches that work. Set a thread's or a project's with `thread_set_target` or `project_set_target`, and where a project's new discussions with Hive run with `project_set_discussion_target`.",
            args: schema_of::<PlacesTargetsArgs>(),
        },
        ReadSpec {
            name: "agent_node.list",
            description: "List your project's Agent-Managed nodes (servers attached with `agent_node_attach`): each with its integration, label, server id, address, whether it is up and its threads; attaches over SSH under way; and your project's SSH public key to let in on a server attached over SSH. Run a thread there with `thread_create` and `target: \"node:<id>\"`.\n\nList the Agent-Managed nodes of the calling thread's project (every one, to the member). Each says its integration and profile, label, the server's id at its provider, its address, how it is reached (`ssh_tunnel` or `outbound_join`), whether it is kept when its thread is archived, whether it is up and how many threads run there, and the target to name (`node:<id>`). Also the attaches over SSH under way (or failed, and why), and the calling project's SSH public key (`hub_ssh_public_key`; none for the member), which a server attached over SSH must let in. Only threads of the project run there, each naming its target; detach one with `agent_node_detach`.",
            args: schema_of::<ReadAll>(),
        },
        ReadSpec {
            name: "sandboxes.list",
            description: "One page of a sandbox provider's active sandboxes (`list: live`) or warm bases (`list: warm`), searched with `q`: the total, the page and each item's fields. With no `provider`, `live` lists every provider's, and `providers` gives the `error` of any that failed. A thread lists only its project's `live` ones, where the provider reports owning threads; `warm`, and stopping one, are the member's.",
            args: schema_of::<SandboxesList>(),
        },
        ReadSpec {
            name: "sandbox.preview",
            description: "Private, key-gated link to a port in this thread's cloud sandbox, or a `sandbox` its job kept. Send its `headers` on every request; with none, it signs in by cookie. Says `expires_at` (ms), `lifetime`, `revocable`. Revoke early with `sandbox_preview_revoke`. Serve HTTP/1.1 keep-alive (`python3 -m http.server -p HTTP/1.1`). Server on another address: ask again. For curl: `files_download_link`.",
            args: schema_of::<SandboxPreview>(),
        },
        ReadSpec {
            name: "sandbox.preview_revoke",
            description: "Revoke every `sandbox_preview` link to a port, as when one leaked: this thread's cloud sandbox's, or a `sandbox` its job kept; a project's Hive may name a `thread` of its project. Only where the preview said `revocable: true`; else stop or destroy the sandbox. `was_open: false`: none was open. `sandbox_preview` makes a new link.",
            args: schema_of::<SandboxPreviewRevoke>(),
        },
        ReadSpec {
            name: "sandbox.destroy",
            description: "Destroy a sandbox a job kept (`keep: true`): the thread's own job's, or as its project's Hive one of the project's. Never a thread's own cloud sandbox. Refused while a job is queued, running or stopping in it (`job_stop` it, then destroy once it has ended), and, for another thread's, while the thread that keeps it is working.",
            args: schema_of::<SandboxDestroy>(),
        },
        ReadSpec {
            name: "files.download_link",
            description: "A temporary public link to one file (to 2 GiB) for curl, Run Cloud or CI: a `path` (here or on `node`) or a kept `attachment`. One download in 5 minutes by default; `max_downloads` 2-5 lets a large one resume (HTTP `Range`, `curl -C -`) within `ttl_seconds`. Needs pill.link on.",
            args: schema_of::<DownloadLinkArgs>(),
        },
        ReadSpec {
            name: "hub.move_preflight",
            description: "Check a move of the hub before it starts, changing nothing: each check (version, reachable, disk, keys.db, running threads) and the steps the move takes. Only the member starts a move. Never a contact's conversation or a sealed compartment's.\n\nCheck a move of the hub before it starts: to a node's machine (its node keeps running) or a new machine (standalone, or with a new node), and what becomes of the node the hub leaves (keep, pause or off; none when the hub is standalone). Answers each check (version, reachable, disk, keys.db, running threads) and the steps the move takes. A node never moves. It changes nothing, and only the member starts a move; never a contact's conversation or a sealed compartment's.",
            args: schema_of::<MovePreflight>(),
        },
        ReadSpec {
            name: "fleet.status",
            description: "Read fleet status and updates across machines/nodes (OS and software versions, state, errors), the hub's version, any update offered (`available`), the release channel, and the current or last rollout (`hub.detail`: why the hub was rolled back, or what an earlier rollback left). Steer it with `fleet_update_start`, `fleet_update_pause`, `fleet_update_resume` and `fleet_update_cancel`.\n\nRead how updates stand: the version the hub runs, the update it offers (`available`), the release channel, the rollout under way or the last one (its target version, wave, rolling, paused, halted by the circuit breaker and why, or done) and every machine in it: its version (`version`, always what its binary says), the release it is shown as running (`display_version`, when the hub's release certifies the build it runs), its state (current, waiting, queued while away, staging, swapping, done, failed, rolled back, or skipped as a sandbox's machine), its error, and `update_available` when a catch-up offered reaches it; the hub's own part in the rollout (`hub`: its state, its failure code and `hub.detail`, in a line: why its update was rolled back, when the reason is one that can be shown, or, in any state until an update goes through, what an earlier rollback left); plus how many times the hub fetched each release file. `available` is a verified release newer than the hub (`updates_hub` true), or, with `updates_hub` false, the release the hub runs already, offered to the machines still behind the node build it names: its `version` is the hub's own release, never that build, and it is started with `fleet_update_start` and `include_hub` false; the machines are sent the build. Start or steer a rollout with `fleet_update_start`, `fleet_update_pause`, `fleet_update_resume` and `fleet_update_cancel`.",
            args: schema_of::<crate::fleet::FleetStatusArgs>(),
        },
        ReadSpec {
            name: "fleet.check",
            description: "Look for a release now on the channel followed, not at the next check. Answers `running`, `channel`, `available`, `checked_at`, `check_code` and `looked`; calls close together share one look.\n\nLook for a release now, on the release channel the workspace follows, instead of waiting for the hub's next check (every 10 minutes on redpill, every 6 hours on stable). One call at a time looks: a call while a look is under way, or within 15 seconds of the last look on the same channel, answers that look and fetches nothing. Answers the version the hub runs (`running`), the channel, the update offered if any (`available`: a verified newer release with `updates_hub` true, or, with `updates_hub` false, the release the hub runs offered to the machines still behind the node build it names, started with `include_hub` false), when the hub last looked (`checked_at`), `check_code` when that look failed, and `looked`: whether this call fetched. Roll the release out with `fleet_update_start`; read the rollout with `fleet_status`.",
            args: schema_of::<crate::fleet::FleetCheckArgs>(),
        },
        ReadSpec {
            name: "threads.index",
            description: "List threads in the work registry (title, description, focus paths, lineage, status; `include_history` + `view: \"full\"` for revisions). Check before overlapping work to know whom to ask (`thread_ask_peer`). Paged by `cursor`. To search what was said inside threads, use `threads_search` (not `threads_index`).\n\nList the threads registered in the work registry: what each says it is doing now (title, short description, focus paths), how many revisions it has (with `include_history`, the earlier ones newest first), its lineage (root, parent, ancestors, depth, role, outcomes), whether it is working, idle or finished, and whether it is overdue for its hourly refresh. Read it before starting work that may overlap another thread's, to know who to ask (`thread_ask_peer`), read, or leave alone. Filters combine: project or every project, status, finished/updated/started between times (epoch ms or ISO-8601), lineage (root, parent, descendants, ancestors, or relative to you: siblings, children, ancestors, tree), role, outcome, overlapping paths (now or before), words in any title or description it ever had, stale only. By `project` too: one or several by id or name, `projectless` (threads outside any project) or `all`, and `exclude_projects`; each thread says its `project` and `project_name` (none: projectless). Paged newest first with `cursor`. Threads in a sealed compartment see only their own compartment's, and are seen by nobody outside it.",
            args: schema_of::<ThreadsIndexArgs>(),
        },
        ReadSpec {
            name: "threads.search",
            description: "Find words in what was said, across every thread (in one: `thread_find`; what threads work on: `threads_index`). Newest first, paged by `cursor`; `project` holds it to one project, `kind` to `discussions` or `threads`. Each hit names its thread, title, project, `seq`, `at`, speaker and a snippet with the words `[marked]`. Only threads the caller may see; secrets redacted.",
            args: schema_of::<ThreadsSearchArgs>(),
        },
        ReadSpec {
            name: "recall.search",
            description: "Search Memory for words (for an answer: `recall_ask`): titles and descriptions threads ever had, live transcripts (open with `recall_read` `thread`), rules, roles, asks, outcomes, pages, board posts, wiki pages and imported past sessions (open with `recall_read` `session`). Filter by `project` (ids, names, `projectless`, `all`), `exclude_projects`, `contact`, `context`, `line`, `after`/`before`.\n\nSearch Memory for threads by anything they said they were doing, at any time: a title or short description a thread had before and later replaced still finds it. Each hit has the words in context, the revision they are from, and the thread's whole (title, short description) timeline, oldest first, with its lineage. It also finds what was said in live threads (`transcripts`: messages and the agent's replies, indexed the moment they are written, so a message seconds ago in another chat is found), newest matches beside the best ones, each with its `thread`, `seq`, `at`, speaker and source label; open one with `recall.read` `thread`. For the member and for threads that are not a contact's conversation, imported past sessions too (Memory only: searched and read, never continued), within each project's memory and the caller's compartment; open one with `recall.read` `session`. Project boards and wikis too, for the member and a thread of work (a thread reads its own project's, as its board grants allow; never a contact's conversation): `board` posts, each with its `channel`, `seq` and a `[Board: <channel> #<seq> | Project: <name>]` label, and `wiki` pages, most relevant first, each with its `slug` and a `[Wiki: <slug> | Project: <name>]` label. From what the owner and projects set down (the curated tier) too: the standing `rules` and `roles` that bear most on the words, answered `asks` (each says who answered: an ask Hive alone answered is Hive's, never the owner's), `outcomes`, and `pages`, the start of an ask's or a page's words. Secrets (keys, tokens, passwords, card numbers) are redacted from every hit. Every hit says its `project` and `project_name` (none: projectless). Filter with `project` (one or several by id or name, `projectless`, or `all`) and `exclude_projects`, beside `contact`, `exclude_contacts`, `context` and `line`, and by when with `after` and `before` (epoch ms or ISO-8601; a hit counts when it went on at some time between them). Without `project`, it looks where your project's memory interests say and leaves out projects filtered out by default, never your own; name a project (or `all`) to reach any you may. Projects whose memory is off are not searched, and sealed compartments stay apart.",
            args: schema_of::<RecallSearchArgs>(),
        },
        ReadSpec {
            name: "recall.read",
            description: "Read a thread as Memory does: its (title, short description) timeline and lineage, then its transcript (`from_seq` to `to_seq`, or the part an answer came from), with its project. Pass `session: {node, source, id}` (with `from` and `limit`) to open an imported past session a search found.\n\nRead a thread as Memory does, or each thread a question Memory answered came from: first its (title, short description) timeline and lineage, then its transcript (from `from_seq` to `to_seq`, or the part the answer came from), with its `project` and `project_name` (none: projectless). A thread named is read whatever the memory filters of its project or yours; `project` and `exclude_projects` given hold it to them. Projects whose memory is off are not read, and sealed compartments stay apart. To open an imported past session a search or answer found, pass `session: {node, source, id}` (with `from` and `limit` to page): its entries come back attributed `[Past session (<source>)]`. Past sessions are never a contact conversation's to read.",
            args: schema_of::<RecallReadArgs>(),
        },
        ReadSpec {
            name: "assistant.lines.list",
            description: "List the assistant's lines: each one's kind, whether it is paused, its traffic in and out, its debounce, its own unknown-sender policy, the handle kind it takes, and the owner's handles on it. The owner or their assistant.",
            args: schema_of::<ReadAll>(),
        },
        ReadSpec {
            name: "assistant.policy.get",
            description: "Read the default for unknown senders (hold them and text the owner a notice, hold in Requests, or ignore), the owner's chosen line, quiet hours, bundling and the daily digest, with each line's override. The owner or their assistant.",
            args: schema_of::<ReadAll>(),
        },
        ReadSpec {
            name: "assistant.contacts.list",
            description: "List the assistant's people by group: owner (You, every line), trusted, read_only, custom, blocked, pending or preapproved. Each with lines, where they run, memory, A2A, linked agent; groups say `is_group` and `members`. Open one contact's full card with `assistant_contact_get`. Owner or owner's assistant.",
            args: schema_of::<crate::assistant::ContactsListArgs>(),
        },
        ReadSpec {
            name: "assistant.contact.get",
            description: "Read one contact: tier, capabilities, where it runs, linked agent, lines and handles, a group's `members` (each by the name it is told apart by), their routines, and their recent changes. The owner or their assistant.",
            args: schema_of::<crate::assistant::ContactGetArgs>(),
        },
        ReadSpec {
            name: "assistant.contact.thread",
            description: "Read the message threads with an approved contact (`messages` or `agent`), newest last. Threads come newest first with `current` (where it goes on, one per line; none once all are settled or where that one is sealed), `origin` (`member`, `channel`, or `thread` for a helper; never `routine`), `more`, and `oldest_seq` (page back via `before`). The owner or their assistant.\n\nRead the full message thread with an approved contact, newest last: `messages` (with the person) or `agent` (with their linked agent). Each of their threads comes newest first (for the owner, his own assistant thread among them) with its title, state, whether it runs, `current` (the one the conversation goes on in, one per line; none once all are settled, or where that one is sealed from the caller), its line, `origin` (`member`, `channel`, or `thread` for a helper; a routine's runs are never listed), the `project` a rule routed it into and when it last moved; then its pieces, `more` when older ones are left, `oldest_seq` (the oldest piece read) and, in `messages`, what it sent on a channel (`sent`), from `sent_from` on (a time in ms by the hub's clock, a little before the oldest piece read; left out when every send is there). Page back with `before`, each thread's id to its `oldest_seq`: only the threads named are read, and one thread's numbers never stand for another's. `before_seq` reads every thread below one number. A thread sealed from the caller is left out. The owner or their assistant.",
            args: schema_of::<crate::assistant::ContactThreadArgs>(),
        },
        ReadSpec {
            name: "assistant.requests.list",
            description: "List requests from unknown senders and groups: who, line, held messages, attachments named, never fetched (and if revealed), any pre-approval they may match (and if its place is gone). A thread gets their words only with `include_text`: ask only if the owner wants to know what they said; `request`: one sender's. The owner or their assistant.",
            args: schema_of::<crate::assistant::RequestsListArgs>(),
        },
        ReadSpec {
            name: "assistant.request.attachment",
            description: "Read one held attachment the owner chose to see (revealed), from quarantine: its picture's type (PNG, JPEG, GIF or WebP, found by its bytes) and its bytes in base64. Anything not revealed, not yet fetched or not a picture is not given. The member and the owner's own assistant alone.",
            args: schema_of::<RequestAttachmentArgs>(),
        },
        ReadSpec {
            name: "assistant.routines.list",
            description: "List Assistant routines, each with its one owner (You or a contact), line, schedule, whether it is on and its last run. The owner or their assistant.",
            args: schema_of::<crate::assistant::RoutinesListArgs>(),
        },
        ReadSpec {
            name: "assistant.a2a.capabilities",
            description: "What the owner's agent can do that you may not (read his messages and email, act on his Mac, spend on his card, run owner-scoped tools), and what always routes to it over agent-to-agent (spends, approvals, cross-boundary requests). Ask it with `assistant_a2a_send` instead of failing. Any thread whose reach may; a contact's agent only with agent-to-agent on.",
            args: schema_of::<ReadAll>(),
        },
        ReadSpec {
            name: "assistant.a2a.list",
            description: "List agent-to-agent messages to and from the owner's assistant, newest first, with what it made of each (new, handled, replied, escalated). The owner or their assistant.",
            args: schema_of::<crate::assistant::A2aListArgs>(),
        },
        ReadSpec {
            name: "assistant.subscriptions.list",
            description: "List what the owner's assistant watches: tasks, projects, threads, discussions, jobs and the Inbox, with what to watch for. The owner or their assistant.",
            args: schema_of::<ReadAll>(),
        },
        ReadSpec {
            name: "assistant.audit.list",
            description: "List changes to the assistant's people, lines and rules, newest first, in plain words, each with whether it can be undone (`assistant_audit_undo`). The owner or their assistant.",
            args: schema_of::<crate::assistant::AuditListArgs>(),
        },
        ReadSpec {
            name: "assistant.note.list",
            description: "List the shared assistant notes you may read, newest first (active ones unless `status` says otherwise): by `scope`, `contact_id` and `limit`. Each says who wrote it and from which line. The owner or their assistant.",
            args: schema_of::<crate::assistant::AssistantNoteListArgs>(),
        },
        ReadSpec {
            name: "recall.ask",
            description: "Ask Memory a question: an answer built only from cited hits (rules, asks, outcomes, pages, wiki, board, threads, transcripts, memories, past sessions), latest first, standing rules called out. Ask it before anything outward-facing, permanent or non-routine. Filter by `project` (ids, names, `projectless`, `all`), `exclude_projects`, `contact`, `context`, `line`, `after`/`before`.\n\nAsk Memory a question: the hits it finds in what threads said they were doing and in their transcripts, each attributed with its context (`message_assistant`, `project`, `hive`, `direct`) and contact (`{id, name, line}`) and a visible source prefix such as `[Message assistant — Contact: Maya (iMessage)]`, and an answer built only from them: written by a fast model when one is configured (`synthesized_by` says which, or `snippets` for the newest-first attributed lines used otherwise), latest update first when newer evidence overrides older, standing rules (\"don't say X\") called out, every claim cited with its source and time. A thread is given a synthesized answer as `question`, `answer`, `synthesized_by` and `sources` alone unless it sets `include_raw`; a `snippets` answer always has its hits. Live thread transcripts (`transcripts`), assistant memories, thread registrations, project board posts (`board`), project wiki pages (`wiki`) and imported past sessions are all searched, by relevance and by recency; board and wiki evidence has `kind` `board` or `wiki` and names its project. Each piece of evidence says its `tier`: `curated` (standing rules, answered asks, wiki pages, pages, outcomes, roles and board posts: what the owner and projects set down), `live` (transcripts, memories, registrations) or `archive` (imported past sessions). Standing rules that bear on the question come whole, beside the rest; curated pieces have places kept for them; and when live hits can fill the rest, past sessions take at most three tenths. An ask Hive alone answered is labelled as Hive's, never the owner's. `as_of` says whether the question asks about now (`current`) or another time (`historical`: it names a past month with its year, a past year or date, a month with a past-tense verb, a `before` that has passed, or asks how things were): then half the places go to past sessions and the newest gets no precedence. Secrets (keys, tokens, passwords, card numbers) are redacted from the evidence and every hit. A broad question about what went on lately is also given the newest work: always when it has one topic word or none besides the projects it names (`what happened today?`, `what's new in Pill?`), and otherwise when its words find little live work. The newest work is recent thread registrations and board thread heads, held to the reachable projects the question names. Ask it before anything outward-facing, permanent or non-routine. Filter with `contact`, `exclude_contacts`, `context`, `line`, `project` (one or several by id or name, `projectless`, or `all`) and `exclude_projects`, and by when with `after` and `before` (epoch ms or ISO-8601; a hit counts when it went on at some time between them). Without `project`, it looks where your project's memory interests say and leaves out projects filtered out by default, never your own; name a project (or `all`) to reach any you may. Never mix one contact's memories into another's.",
            args: schema_of::<RecallAskArgs>(),
        },
        ReadSpec {
            name: "providers.list",
            description: "List model and subscription providers the hub can sign in to: each one's id, name, request format, address, how it signs in (`oauth` or `paste`), plans, default models and any risk notice. Add an account with `account_add` (kind `sign_in`, its id as the provider) and sign it in with `account_sign_in`.\n\nList the subscription providers the hub knows how to sign in and reach: each one's id, name, request format, address, how it is signed in (`oauth` through the hub, or `paste`), its plans, the models a new account of it serves by default, and whether its terms carry a risk notice. Add an account of one with `account_add` (kind `sign_in`, its id as the provider) and sign it in with `account_sign_in`.",
            args: schema_of::<ReadAll>(),
        },
        ReadSpec {
            name: MODELS_SEARCH_READ,
            description: "Search models.dev's public catalog by a model's id or name, in the hub's own copy: each match's `id`, name, context window and whether it calls tools, reasons and sees, what is not known left out. To name a model an API provider serves but does not list (`account_set_model`).",
            args: schema_of::<ModelsSearchArgs>(),
        },
        ReadSpec {
            name: "dictation.status",
            description: "Read how the hub writes speech down: whether dictation is set up, the transcription model (local or cloud, its key's name and whether the hub keeps it, never its value), the cleanup model and its prompt, the vocabulary size, the cloud presets, and each local model's size and install state. Change it with the `dictation_*` tools.\n\nRead how the hub writes speech down: whether dictation is set up, the transcription model (local or cloud, with the name of its key and whether the hub keeps it, never its value), the cleanup model with the prompt it is given, how many vocabulary terms there are, the cloud presets, and each verified local model with its size and whether it is installed, downloading (bytes so far) or failed. Change it with the `dictation_*` tools.",
            args: schema_of::<crate::dictation::StatusRead>(),
        },
        ReadSpec {
            name: "dictation.vocab",
            description: "Read the dictation vocabulary: each term as it is written, how it may sound and its note, filtered by words in any of them (`query`), with the total.",
            args: schema_of::<crate::dictation::VocabRead>(),
        },
        ReadSpec {
            name: "tts.status",
            description: "Read how replies are read aloud: on the device, by a voice model on the hub, or by a cloud provider (its key's name and whether the hub keeps it, never its value), the presets, and each local model's voices, size, license and install state, with why the hub cannot run it. Change it with the `tts_*` tools.",
            args: schema_of::<crate::tts::StatusRead>(),
        },
        ReadSpec {
            name: "project.check_in_state",
            description: "Read a project's check-in state as its Hive's next check-in sees it: the digest (role room, stalled claims, items to recover, ready items, asks), the ledger, scorecards and sandbox queue, cut to fit a page. `section` reads one part alone, whole. Its own project's when none is named.",
            args: schema_of::<CheckInStateArgs>(),
        },
        ReadSpec {
            name: "channel.location",
            description: "Read the latest location someone shares with a channel's line (1:1 only, never a group), where its plugin reads locations: `state` (`not_shared`, `shared_no_fix_yet`, `shared_with_fix`) and `location` (`latitude`, `longitude`, `accuracy` in meters, `at`). `to` as `channel_send`'s; left out, whoever the thread answers, else the member. A contact's conversation reads only that contact's.",
            args: schema_of::<ChannelLocationArgs>(),
        },
        // Integrations' setup reads (`architecture/mcp-tool-parity` Wave 1).
        // The catalog's tool is the hub's own `integration_catalog`
        // (`setup: true`), never a second tool of this read's name.
        ReadSpec {
            name: INTEGRATION_CATALOG_READ,
            description: "Read the whole integrations catalog as Settings reads it: every built-in manifest, the owner's approved plugins and what each machine can do with one. Never a secret. A thread reads its index, or what a `query` matches, through `integration_catalog` with `setup`.",
            args: schema_of::<ReadAll>(),
        },
        ReadSpec {
            name: INTEGRATION_SECRETS_STATUS_READ,
            description: "Read which of an integration profile's secrets its machine keeps, by the manifest's names: `keys` of each to whether it is kept, never a value. Its ids are in `integration_catalog`. For a thread that sets integrations up for the owner (outside any sealed compartment, never a contact's).",
            args: schema_of::<IntegrationSecretsStatusArgs>(),
        },
        ReadSpec {
            name: "release.whats_new",
            description: "Read What's New: the release channel the hub follows, the version it runs and each release's notes (`{ schema, channel, current_version, releases }`), as `GET /whats-new.json` answers. Never a contact's conversation.",
            args: schema_of::<ReadAll>(),
        },
        ReadSpec {
            name: "pill_router.probe",
            description: "Look at a pill-router, connected or not: whether it answers at `url` (left out: the connected one's, else pill-router on the hub's machine), its version and the models it serves. Takes no key: the key the hub keeps goes only to the connected pill-router at its own address, and is never said back. Never a contact's conversation or a sealed compartment's.",
            args: schema_of::<PillRouterProbeArgs>(),
        },
        ReadSpec {
            name: THREAD_MEMBER_MESSAGES_READ,
            description: "Read a page of the member's own past messages in a thread you see, newest page first, each oldest first: `{ messages: [{ seq, at, text }], has_more, next_before, first_message_seq }`; page back with `before` set to `next_before`. The newest page also says how the thread settled: `last_turn` and `last_reply`. The member is the one whose turn you run for, else the workspace's owner.",
            args: schema_of::<ThreadMemberMessagesArgs>(),
        },
        ReadSpec {
            name: "usage.dashboard",
            description: "Read the usage dashboard for a window: totals (tokens, requests, dollars at list prices, what caching saved), the series split by `group_by`, breakdowns by model, provider, harness, role and project, the hourly rhythm and the price rows. Filter or split by thread or outcome too. A thread sees only the usage of the projects and threads it may see.\n\nRead the usage dashboard for a window: totals (tokens, requests, dollars at list prices, what caching saved), the series over time split by `group_by`, the breakdowns by model, provider, harness, role and project, the hourly rhythm and the price rows, the same view the usage screen shows. Filtered or split by thread or outcome (an outcome with its sub-outcomes, through the threads it holds or that claimed its items), it is read from the kept events. A thread sees only the usage of the projects and threads it may see (in a sealed compartment, only that compartment's; outside every sealed compartment, none of a sealed one's).",
            args: schema_of::<UsageDashboardArgs>(),
        },
        ReadSpec {
            name: "usage.thread",
            description: "Read what threads spent: pass `thread` or `threads`. Returns per thread its tokens, dollars at list prices, first and last request and a split by model, from the kept events, priced as `usage_dashboard` prices them. A thread reads only threads it may see.",
            args: schema_of::<UsageThreadArgs>(),
        },
        ReadSpec {
            name: "usage.settings",
            description: "Read the usage settings: the time zone usage days are read in, the prices of the owner's own, the monthly plans, the models with usage and no price, and the bundled price book.",
            args: schema_of::<ReadAll>(),
        },
        ReadSpec {
            name: "record.rows",
            description: "Read record rows by `collection` (`items`, full item body with `id` + `view: \"full\"`; `asks`, `outcomes`, `notices`, `wakes`, `jobs`, `threads`, `projects`, `roles`, `rules`, `routines`, `channels`, ...) or `project`. For specific ids (`prj_`, `out_`, `itm_`, ...), managed servers (`agent_node_list`), versions or channel plugins, `tool_find` the tool. Sealed rows only from inside; no secrets.\n\nRead rows of the record by kind (`projects`, `outcomes`, open `items`, `asks`, `roles`, `playbooks`, `rules`, `routines`, `channels`, `contacts`, `devices`, `members`, `places`, `pages`, `notices`, `nodes`, `models`, `harnesses`, `connections`, `resources`, `holds`, `compartments`, `git_accounts`, `wakes`, `threads`, `skills`, `mcp_servers`, `decisions`, `workspace`, `health`, `sources`, `plugins`, `channel_rules`, `pr_links`, `jobs`, `runs`, `queue_entries`, `sign_ins`, `things`, `item_things`, `rule_uses`), optionally of one `project`, one `thread` or one `id`. A thread reads only the rows of the projects it may see (in a sealed compartment, only that compartment's; outside every sealed compartment, none of a sealed one's) and of the threads it may see, the workspace's own (those of no project) only outside every sealed compartment, only what reaches it of channels, places, connections and Git accounts, and of a contact or a resource only the projects and holders it may see. No row holds a secret's value.",
            args: schema_of::<RecordRowsArgs>(),
        },
        ReadSpec {
            name: "settings.list",
            description: "Read every setting of the workspace and of a project (a thread: its own, or another it may see), each with its value now and the tools that change it, with their arguments. Join and pairing tokens are listed by id, kind and expiry, to name to `token_revoke`; never their digest.\n\nRead every setting of the workspace and of a project, each with the commands (tools) that change it and their arguments, beside the values set now: the workspace's (time zone, rules budget, default and decision models, drafts window, routing, how screens reach the hub, the hub's state, sandbox providers) and the project's (gates, places, repositories, memory, compartment, what is sent with its work). A thread reads its own project's when it names none, or another of the projects it may see (in a sealed compartment, only that compartment's; outside every sealed compartment, none of a sealed one's). Join and pairing tokens are listed by id, kind and when they lapse, so one can be named to `token_revoke`; never their digest.",
            args: schema_of::<SettingsListArgs>(),
        },
        ReadSpec {
            name: "secrets.list",
            description: "List the names of the secrets the hub keeps, never their values: the names to give as `credential` to `account_add`, `sandbox_provider_add`, `channel_add` and the like. A thread is told only of those named by an account, connection or Git account that reaches it (and, outside sealed compartments, unnamed ones). A value is the member's alone to give.\n\nList the names of the secrets the hub keeps, never their values: the names to give as `credential` to `account_add`, `sandbox_provider_add`, `channel_add` and the like. A thread is told only of the secrets named by an account, connection or Git account that reaches it, and, outside every sealed compartment, of those no such row names. A secret's value is given by the member alone, through his own form. A member naming an ask's `secret` part (`ask` with `part`) is also told, of each, whether it may be picked for it (`reachable`), and where an answer goes (`target`).",
            args: schema_of::<SecretsListArgs>(),
        },
        ReadSpec {
            name: "hub.status",
            description: "Read the hub's status and workspace health: its version, running/paused/off state, machine, screen reach (Tailscale, owner address), any move, paired/online nodes, paired devices, connected screens, and health of places, accounts and connections; a thread hears only of those that reach it.",
            args: schema_of::<ReadAll>(),
        },
        ReadSpec {
            name: "device.pairing_requests",
            description: "List the screens waiting at the pairing handshake to be let in as the owner's device: each one's id (for `device_approve_pairing` or `device_deny_pairing`), its name, system and client as the screen gave them (`untrusted`), when it asked and when it lapses. Never a screen's key or its link's digest. The member's, or the owner's own assistant thread's.",
            args: schema_of::<ReadAll>(),
        },
        ReadSpec {
            name: "thread.changes",
            description: "Read what a thread changed in its repository: its last turn (`turn`), its branch against `base` (`branch`) or its working tree (`working`): each file's status and patch, additions and deletions, and the failing checks and review comments of its pull requests. A thread reads its own, or those of threads it may see. `base` is a ref name or commit, never an option.\n\nRead what a thread changed in its repository: its last turn's changes (`turn`), its branch against a base (`branch`) or its working tree (`working`), each file with its git status and patch, the additions and deletions, and the failing checks and review comments of the pull requests tied to it. A thread reads its own, or those of the threads it may see: the threads of the projects it may see (in a sealed compartment, only that compartment's; outside every sealed compartment, none of a sealed one's). `base` is a ref name or commit, never an option.",
            args: schema_of::<ThreadChangesArgs>(),
        },
        ReadSpec {
            name: "items.closed",
            description: "Read a project's closed or dropped items, with their proof, optionally only those changed after a revision. A thread's list is brief and paged, latest first (`next_cursor` reads on; `id` gives one whole). A thread reads its own project's when it names none, or another it may see (in a sealed compartment, only that compartment's; outside every sealed compartment, none of a sealed one's).",
            args: schema_of::<ItemsClosedArgs>(),
        },
        ReadSpec {
            name: "page.read",
            description: "Read a page: its row, a version's content and its notes. A thread's long page is cut at a line: `from_line` reads on from `next_line`, `max_lines` gives that many whole. A thread reads the pages of projects and threads it may see, never across a sealed compartment.",
            args: schema_of::<PageReadArgs>(),
        },
        ReadSpec {
            name: "channel.sent",
            description: "Read what a thread sent on channels (`channel_send`), oldest first: the channel, contact, messages and provider `message_ids` of each send. `message_id` finds which thread or routine sent one; `across` lists every thread's, newest first. A thread reads its own, or those of the threads it may see (never a sealed compartment's from outside it, nor another contact's conversation).",
            args: schema_of::<ChannelSentArgs>(),
        },
        ReadSpec {
            name: "project.since_seen",
            description: "Catch up on a project: Hive's few lines on what moved, closed or got stuck since the member last looked (the agents' own posts: `board_read`), and the revision they are from. A thread reads its own project's when it names none, or another of the projects it may see (in a sealed compartment, only that compartment's; outside every sealed compartment, none of a sealed one's).",
            args: schema_of::<OnProjectRead>(),
        },
        ReadSpec {
            name: "job.output",
            description: "Read what a job printed (`job_start`, a Play or the terminal), stdout and stderr in order, from byte `after` or the `tail`, up to `max_bytes`, or only lines matching `grep`; with state, exit code and `next`. A thread gets the newest 6 KB without `after`. Non-blocking: never sleep-poll; its end wakes its thread. Awaiting the member: `awaiting_approval`. Newest 8 MB kept.\n\nRead what a job printed (`job.start`, a Play or the terminal), its stdout and stderr in order, from byte `after` on: up to `max_bytes` (1 to 256 KB; more is read as 256 KB) at a time, cut on character boundaries, with how it stands, its exit code, and `next` to read on from. `from: \"tail\"` reads the newest `max_bytes` instead (`dropped` says part of them is no longer kept), and is refused with an `after` past 0. `grep` keeps only the lines (contiguous same-stream chunks joined) that hold its text, or match it with `regex`; case is matched as `case_sensitive` says, or else only when `grep` holds an uppercase letter. From the head, `truncated` says the lines did not all fit and `next` is where to read on from; from the tail, the newest matching lines that fit are given and `truncated` says older ones were left out. A thread reads at most 6 KB at a time (less where escapes would swell it as JSON, cut between lines where one ends in reach) unless it names `max_bytes` (1 to 64 KB; more is read as 64 KB): naming neither `after` nor `from`, its newest bytes, saying `start`, `truncated`, `more_earlier` and a `note` on reading earlier ones; from the head, `more`, `remaining_bytes` and `truncated` besides `next`. A thread reads its own jobs, those of a thread under it, and those of its project's threads; one still asked of the member reads as `awaiting_approval` with its `ask`. What a job printed is kept by the hub while it runs and for a while after, up to the newest 8 MB of each on disk (compacted to 16 KB once older ended jobs age out). A sandbox job whose folder was packed from a Git working tree also says `git_head` and `git_tree` (its `HEAD` commit and that commit's root tree, each left out on an unborn `HEAD`) and `git_dirty` (the folder held changes Git does not keep yet; `git_dirty_paths` lists why, up to 8 `git status --porcelain` lines such as `?? verify-src/`, then `…`; left out where it read dirty only because `HEAD` moved while it was packed), from its receipt once its output is let go; its command is given them as `PILL_JOB_GIT_HEAD`, `PILL_JOB_GIT_TREE` and `PILL_JOB_GIT_DIRTY` (`1` or `0`), never over a variable the sandbox has already.",
            args: schema_of::<JobOutputArgs>(),
        },
        ReadSpec {
            name: "reply.formats",
            description: "Formats for reply blocks and asks. No `section` gives an index; `kind` narrows `ask_parts` or `ask_blocks`.",
            args: schema_of::<ReplyFormatsArgs>(),
        },
        ReadSpec {
            name: "lifecycle.preflight",
            description: "Before pausing, stopping or archiving a project, removing a thread or removing a connection, read what would stop: its threads, routines, board schedules and watches, wakes, and open asks, which a pause or stop holds until it resumes and an archive or removal withdraws. Settling a thread ends its schedules and watches and withdraws most open asks. A thread reads only what it may see.",
            args: schema_of::<LifecyclePreflight>(),
        },
        ReadSpec {
            name: "plugin.validate",
            description: "Check a plugin the member built before attaching it, attaching nothing: a sandbox's program or folder, or a channel's folder, with its `pill-plugin.json`. Answers every check passed or failed with what was found (path, manifest fields, program, a probe within a deadline, a channel's own debounce). Attach it with `plugin_attach`. The member's alone.\n\nCheck a plugin the member built before attaching it, and attach nothing: a cloud sandbox's (its program, or its folder with a `pill-plugin.json` of kind `sandbox`) or a channel's (its folder with a `pill-plugin.json` of kind `channel`). Answers every check, each passed or failed with what was found: where it is (a full path, no `..`), its manifest's fields (id, name, version, kind, its program, the secrets it declares), its program (inside its folder, a file that can be run), and a probe within a deadline (a sandbox plugin describes itself and answers a command it does not know with a JSON error; a channel plugin runs the conformance test against a stand-in hub). A channel plugin's own debounce is said too. Attach it with `plugin_attach`. The member's alone.",
            args: schema_of::<PluginValidateArgs>(),
        },
        ReadSpec {
            name: "channels.catalog",
            description: "List the channel plugins a channel can be added with, one entry per name and provider (`via`): iMessage through Sendblue, Linq and Photon are three. Each with its version, whether pill.dev ships it, what it asks to sign in and set, how it holds a burst (`debounce`), the channels using it, and `folded_plugins` (the duplicates attached by hand folded into it); and each channel's declared debounce.\n\nList the channel plugins a channel can be added with: one entry per channel name and provider (`via`), so `iMessage` by Sendblue, by Linq and by Photon are three entries, each pill.dev ships. A plugin installed by hand that duplicates one pill.dev ships (the same name and provider, or the same name and none) is folded into it, unless a channel runs on it: then it is listed too, with that channel. Each with its version, whether pill.dev ships it, what it asks to sign in and to set, how it holds a burst of messages before answering (its own `debounce`, read only and what the hub runs: a fixed wait, or waiting while the sender types), the channels using it, and `folded_plugins`: each duplicate installed by hand folded into it (id, name, version, the channels running on it), one no channel runs removable with `plugin_remove`; and each channel's declared debounce.",
            args: schema_of::<ReadAll>(),
        },
        ReadSpec {
            name: "harness.versions",
            description: "List the versions each harness can be set to: `latest` and the versions its nodes have installed or its row names, newest first, each with the nodes that have it, which one the harness is set to, and whether a version can be pinned at all (its installer takes one). Set one with `harness_set`.",
            args: schema_of::<HarnessVersionsArgs>(),
        },
        ReadSpec {
            name: "node.capacity",
            description: "Read each node's machine as it said it (its memory and CPUs), how its Isolated VM is capped (on or off, VMs at once, memory and CPUs each), and the most its caps may be: the memory and CPUs VMs may take together with room left for the machine, and the most VMs at the current caps. Caps past these are refused by `node_vm_configure` with the reason.",
            args: schema_of::<NodeCapacityArgs>(),
        },
        ReadSpec {
            name: NODE_DIAGNOSTICS_READ,
            description: "Read each node's health without touching it: its link to the hub, and its last look at itself (free disk, log and store sizes with free pages, the last retention sweep's `over_cap`) with triage `flags`. The look stays in hub memory while the node is away, gone on hub restart. Sizes and counts only: no contents, no paths outside its folder, no secrets. Nothing is asked of the node.",
            args: schema_of::<NodeDiagnosticsArgs>(),
        },
        ReadSpec {
            name: "settings.defaults",
            description: "Read what the workspace falls back to where nothing is set: the assistant's name, the time zone, and the small models that name threads (Naming, the `titles` role) and run Memory (the `recall` role) for each harness, with their efforts; also what each of those roles is set to and runs on now.\n\nRead what a workspace falls back to where nothing was set: the assistant's name (`Pill-E`), the time zone (`auto`: this hub's machine's), and the models that name threads (Naming, the `titles` role) and run Memory (the `recall` role) when their model is unset or `auto`. Both take the small model of the harness the default model runs in, else of the earliest added harness that has one, from an explicit map: `claude-code` runs `claude-haiku-5-5`, `codex` runs `gpt-6-luna`, `antigravity` runs `gemini-4-hydrogen` (in its effort slug where the catalog sells it so); any other harness uses the workspace's Default model. Naming runs at `low` effort, Memory at the highest effort the model offers, unless the member set an effort on the role. Also the map itself, what each role is set to and runs on now, and the system jobs that are retired and only kept for older records.",
            args: schema_of::<ReadAll>(),
        },
        ReadSpec {
            name: "plugins.available",
            description: "List the plugins in the hub's plugin folders that can be attached, of one kind (`sandbox` or `channel`) or of every kind: each with its id, name, version, kind, its folder on the hub's machine, whether pill.dev ships it, whether it is installed (a channel plugin) and whether a cloud sandbox uses it (a sandbox plugin). Attach one with `plugin_attach` and its folder. The member's alone.",
            args: schema_of::<PluginsAvailableArgs>(),
        },
        ReadSpec {
            name: "entities.resolve",
            description: "Resolve up to 50 ids of any kind (`prj_`, `out_`, `itm_`, `thr_`, `ask_`, `ntc_`, `pag_`, `rtn_`, `wk_`, `bpo_`, `spg_`), closed ones too: each as `{kind, id, title, project, project_name, state}` under `entities`, plus a hover card's facts (a task's `task_status`, `holder`, `wait_summary`; a thread's `last_line`; `counts`). An id not there, or not the caller's to see, is left out alike.\n\nResolve up to 50 ids of any kind at once (projects `prj_`, outcomes `out_`, tasks `itm_`, threads `thr_`, asks `ask_`, notices `ntc_`, pages `pag_`, routines `rtn_`, wiki pages `wk_`, board messages `bpo_`, Views `spg_`), archived or closed ones too: each as `{kind, id, title, project, project_name, state}` under `entities`, by its id, with these besides, each left out when there is nothing to say. A task: `task_status` (`closed`, `dropped`, `later`, `stuck`, `waiting`, `in_progress`, `you` (only for the member who holds it; a task a member holds is `queued` to another member and `waiting` to anyone else (an agent, a routine, the hub)), `queued`), `holder`, `harness` and `claim_state` of the thread that claims it, `wait_summary`, `wait_at`, `outcome_id`, `outcome_title`, `behind`, `repo`, `closed_at`, `proof_summary`. A thread: `thread_kind` (`discussion`, `worker` or `thread`), `role_name`, `harness`, `model`, `last_at`, `running_since`, `last_line`, `needs_you`. An outcome: `counts` of its tasks and its parts' (`in_progress`, `queued`, `waiting`, `stuck`, `closed`, `dropped`), `parts`, `statement`. A project: `counts` (`outcomes_open`, `threads_running`, `asks_open`). An ask: `summary`, `created_at`, `answered_at`. A notice (its `title` its first line, its `state` `active` or `dismissed`): `author`, `thread_title`, `summary`, `created_at`, `deliverables_count`. A wiki page: `slug`, `summary`, `version`, `pinned`, `stale`, `needs_review`, `updated_at`. A page: `version`, `updated_at`. A routine: `schedule_summary`, `last_run_at`, `next_at`, `running`. A board message: `channel`, `seq`, `author`, `created_at`, `summary`, `replies`. A View (its `state` `pinned`, `draft` or `archived`): `slug`, `icon`, `version`, `actions_count`, `datasets_count`, `updated_at`, and a pin's `deliverable` or `wiki_page`. An id that is not there, or that the caller may not see, is left out, the same either way: a thread sees only the rows of the projects and threads it may see (in a sealed compartment, only that compartment's; outside every sealed compartment, none of a sealed one's), and of a board only what its grants let it read; nothing past its sight is named in these fields either (a task it cannot see that another waits on is `Another task`).",
            args: schema_of::<EntitiesResolveArgs>(),
        },
        ReadSpec {
            name: "thread.find",
            description: "Find text in one thread (in all: `threads_search`): entries holding `query` as an exact substring, case and accents aside, newest first, each with `seq`, speaker, kind, a `[marked]` snippet and `match_count`. `include_linked` adds its parents, helpers, handoffs, siblings, past claims and a contact's other threads; `extra_threads` names more. Paged by `cursor`.\n\nFind text in one thread, as the app's Find does: every entry (a message, the agent's words, a consult, a question between threads, an inline ask or page, a compaction or note) holding `query` as an exact substring, case and accents aside, newest first, each with its `seq`, `last_seq`, `block`, speaker, kind, a `[marked]` snippet (`snippet_matches` places each mark) and `match_count`, and the totals (`total_matches`, `total_exact`). Looked up by its words' starts (`search` finds `thread_search`, a path or a camelCase part finds itself); a query of no word, of a script written without spaces, or found nowhere so is looked for in each entry (`scanned`: pages of a few thousand entries). `include_linked` adds the threads linked to it, each hit with its `relation` (`linked_truncated` past 64); `extra_threads` names more. Only the active version of an edited thread unless `include_earlier_versions` (`other_versions_hits` counts the rest); actions' labels with `include_tools`. Only threads the caller may see; secrets redacted.",
            args: schema_of::<ThreadFindArgs>(),
        },
        ReadSpec {
            name: "job.find_verified",
            description: "Find sandbox job receipts by `job` or `tree`: exit code, `fresh` (its key's newest run, green, under a day: `job_start` reuses it), output tail. Own project only.\n\nFind the receipts sandbox jobs left: a run that sent its folder to a new sandbox, had no secrets and whose command exited or timed out (red, `-1`) leaves one, keyed by its project, `tree` (the fingerprint of the exact tree sent: paths, modes, contents, never times), command, provider, base and size. By `job`: where its output may be read. By `tree`: its project's newest 10. `status`: `verified`, `failed` or `reused_verified` (ran nothing, reused `reused_job_id`). Each says where in Git its own job's folder was packed from where known (`git_head`, `git_tree`, `git_dirty`, and where dirty `git_dirty_paths`: up to 8 `git status --porcelain` lines saying why, such as `?? verify-src/` for an untracked export folder, then `…`; left out where it read dirty only because `HEAD` moved while it was packed): never part of its key, so another commit of the same tree reuses it, its own receipt naming its own commit. A clean folder sends what `git_tree` keeps of that folder, without `.git` and less secret-named paths such as `.npmrc`; ignored build output (`target/`, `node_modules/`, `dist/`) is neither sent nor makes it dirty, so build in place rather than in an export copy.",
            args: schema_of::<JobFindVerifiedArgs>(),
        },
        ReadSpec {
            name: "channel.in_app_feed",
            description: "Read the member's In-app conversation with his assistant, oldest first: each message with its id, side (`out` the member's, `in` the assistant's), words, files, the message it answers, when it was sent, edited, taken back or read; the tapbacks on each; and whether the assistant is writing now. The member's own; a thread reads it only from his assistant thread.",
            args: schema_of::<ChannelInAppFeedArgs>(),
        },
        ReadSpec {
            name: INBOX_HISTORY_READ,
            description: "List the Inbox's past and present, newest first: asks (answered, withdrawn, open), integration access requests and notices (dismissed or active), each with its status, project, thread, who, title and a short plain preview. Filter by `kind`, `status`, `project` or `home_only`, words (`query`) and time (`since`, `until`); `next_cursor` reads on. A thread reads only what it may see.",
            args: schema_of::<InboxHistoryArgs>(),
        },
        ReadSpec {
            name: "thread.rewind_preview",
            description: "Preview rewinding a thread to a member's message, changing nothing: the turns set aside, whether its folder kept git checkpoints, each file its turns touched since (what putting it back does, `external_conflict` if someone else changed it), untracked files too large to keep, and how its harness is rewound. With no checkpoints, its conversation alone. A thread reads its own, or those it may see.\n\nPreview rewinding a thread to a member's message, changing nothing: how many turns it sets aside, whether its folder kept git checkpoints, each file its turns touched since with what putting it back does (status, additions, deletions) and whether someone else changed it since (`external_conflict`), untracked files too large to keep, and how its harness is rewound. A folder in no git checkout, or a thread with none, rewinds its conversation alone. A thread reads its own, or those of threads it may see.",
            args: schema_of::<ThreadRewindPreviewArgs>(),
        },
        ReadSpec {
            name: "thread.queued_list",
            description: "Read the messages waiting in a thread's queue, oldest first, a page (a thread's: 4 KiB) at a time: each one's id, sender, time sent (UTC) and a preview of its words. `next_offset` reads on; for the rest of one `truncated`, pass its id as `message` and its `next_text_offset` as `text_offset`. A thread reads its own when it names none, or those it may see. Cancel several with `thread_queued_clear`.",
            args: schema_of::<ThreadQueuedListArgs>(),
        },
    ]
}

/// The messages one `thread.queued_list` page gives when it names no `limit`.
pub const QUEUED_LIST_DEFAULT: u32 = 20;
/// The most messages one `thread.queued_list` page gives.
pub const QUEUED_LIST_MOST: u32 = 100;
/// The characters of each message's words shown when no `preview_chars` is
/// named, nor a `message` or a `text_offset` to read on from.
pub const QUEUED_PREVIEW_DEFAULT: u32 = 240;
/// The most characters of each message's words `preview_chars` shows; 0
/// shows them whole, or as much as a thread's page holds.
pub const QUEUED_PREVIEW_MOST: u32 = 4_000;

/// `thread.queued_list`: a page of what waits in a thread's queue.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadQueuedListArgs {
    /// Left out by a thread: its own.
    #[serde(default, alias = "id", skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// Only those queued at or after this time (epoch ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since_at: Option<Millis>,
    /// Only those queued at or before this time (epoch ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_at: Option<Millis>,
    /// Default 20, at most 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// How many matches to pass over (`next_offset`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<u32>,
    /// Characters of each message shown, at most 4000; 0: all the page holds. Default 240, or 0 with `message` or `text_offset`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_chars: Option<u32>,
    /// Only the message with this id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Characters of its text to pass over (`next_text_offset`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_offset: Option<u32>,
}

/// `job.find_verified`: receipts by job, or by tree and command.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct JobFindVerifiedArgs {
    /// A job's id.
    #[serde(default, alias = "id", skip_serializing_if = "Option::is_none")]
    pub job: Option<crate::ids::JobId>,
    /// A receipt's `tree`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree: Option<String>,
    /// With `tree`: this command's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// The member's: the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<crate::ids::ProjectId>,
}

// Where `job.output` reads from: `head` (from `after` on) or `tail` (the
// newest `max_bytes`). No doc comment, as `ReadView`: its field says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JobOutputFrom {
    #[default]
    Head,
    Tail,
}

/// One job's output, for `job.output`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
// Unknown keys are refused, not dropped: a guessed `offset` or `tail_bytes`
// read as nothing would answer from byte 0 as if it had been honoured.
#[serde(deny_unknown_fields)]
pub struct JobOutputArgs {
    // B95: also read as `id`, the key `job_start` answers with. Not in the schema.
    #[serde(alias = "id")]
    pub job: crate::ids::JobId,
    /// The byte to read from (`next`, 0 for the start). Not with `from: "tail"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
    /// Max bytes: 1 to 262144 (default); a thread's default 6144, most 65536.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bytes: Option<u32>,
    /// `head` (from `after`) or `tail` (newest `max_bytes`); a thread without `after` gets `tail`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "JobOutputFrom")]
    pub from: Option<JobOutputFrom>,
    /// Keep only lines matching this text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grep: Option<String>,
    /// `grep` is a regular expression.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub regex: bool,
    /// `grep` matches case. Left out: only if it holds an uppercase letter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub case_sensitive: Option<bool>,
}

/// Whether `base`, the ref `thread.changes` compares a branch with, is a
/// ref a node may hand to git as one: not empty, no option (a leading
/// `-`), no range (`..`), and no whitespace, NUL or other control
/// character.
pub fn check_base_ref(base: &str) -> Result<(), String> {
    let bad = |why: &str| Err(format!("`base` {why}: give a branch, tag or commit, such as `main` or `origin/main`"));
    if base.is_empty() {
        return bad("is empty");
    }
    if base.starts_with('-') {
        return bad("starts with `-`");
    }
    if base.contains("..") {
        return bad("names a range (`..`)");
    }
    if base.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return bad("holds a space or a control character");
    }
    Ok(())
}

/// The names of every read.
pub fn read_names() -> Vec<&'static str> {
    reads().into_iter().map(|spec| spec.name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `files.download_link` says how a large file's download is resumed (a
    /// link of 2 to 5 takes `Range`, until its time is over), beside its
    /// default of one.
    #[test]
    fn a_download_links_description_says_how_a_large_file_resumes() {
        let specs = reads();
        let spec = specs.iter().find(|spec| spec.name == DOWNLOAD_LINK_READ).expect("listed");
        for said in ["public link", "One download in 5 minutes by default", "`max_downloads` 2-5 lets a large one resume", "HTTP `Range`", "`curl -C -`", "within `ttl_seconds`"] {
            assert!(spec.description.contains(said), "{said}: {}", spec.description);
        }
        // The hub's cap (`tools::TOOL_DESCRIPTION_CHARS`): all of it listed.
        assert!(spec.description.chars().count() <= 400, "{}", spec.description.len());
        assert_eq!(DownloadLinkArgs::default().uses(), Ok(1), "one-shot unless asked");
        assert_eq!(DOWNLOAD_LINK_USES_MOST, 5);
    }

    /// `sandboxes_list` takes its own keys alone: a guessed filter
    /// (`query`, `id`) is refused, naming it and the keys it takes, and so is
    /// a `thread` that is no thread's id, instead of being dropped for the
    /// whole unfiltered page.
    #[test]
    fn sandboxes_list_refuses_a_key_it_does_not_take() {
        let bare: SandboxesList = serde_json::from_value(serde_json::json!({})).expect("no keys");
        // The schema says no `null` for most of these; one sent still reads as left out.
        let nulls: SandboxesList = serde_json::from_value(serde_json::json!({ "provider": null, "q": null, "project": null, "thread": null, "per_page": null })).expect("nulls");
        assert_eq!(nulls, bare);
        assert_eq!((bare.list, bare.q, bare.project, bare.page, bare.per_page), (SandboxList::Live, None, None, 0, None));
        let full: SandboxesList = serde_json::from_value(serde_json::json!({
            "provider": "sbx_01JD0000000000000000000000", "list": "live", "q": "thr_123", "project": "pill", "thread": "thr_01JD0000000000000000000001", "page": 2, "per_page": 25
        }))
        .expect("every key it takes");
        assert_eq!((full.q.as_deref(), full.project.as_deref(), full.page, full.per_page), (Some("thr_123"), Some("pill"), 2, Some(25)));
        assert!(full.provider.is_some());
        assert_eq!(full.thread.as_ref().map(ThreadId::as_str), Some("thr_01JD0000000000000000000001"));
        assert!(serde_json::from_value::<SandboxesList>(serde_json::json!({ "thread": "thr_123" })).is_err(), "no thread's id: refused, never dropped");
        let warm: SandboxesList = serde_json::from_value(serde_json::json!({ "list": "warm" })).expect("warm");
        assert_eq!(warm.list, SandboxList::Warm);
        for (args, key) in [
            (serde_json::json!({ "list": "live", "query": "bx_1" }), "query"),
            (serde_json::json!({ "id": "bx_1" }), "id"),
        ] {
            let err = serde_json::from_value::<SandboxesList>(args.clone()).expect_err(key).to_string();
            assert!(err.contains(&format!("unknown field `{key}`")), "{args}: {err}");
            for valid in ["provider", "list", "q", "project", "thread", "page", "per_page"] {
                assert!(err.contains(&format!("`{valid}`")), "{args}: names `{valid}`: {err}");
            }
        }
    }

    /// B95: `job.output` and `page.read` take the `id` that `job_start` and
    /// `page_create` answer with, as well as `job` / `page`; the schema the
    /// tools show keeps naming only `job` / `page`, and both are written back
    /// under those names.
    #[test]
    fn job_output_and_page_read_take_id_as_well_as_their_own_key() {
        let job = "job_01M9D1C1B0AAH8K71QE6PTNPP8";
        let canonical: JobOutputArgs = serde_json::from_value(serde_json::json!({ "job": job, "after": 7 })).expect("job");
        let aliased: JobOutputArgs = serde_json::from_value(serde_json::json!({ "id": job, "after": 7 })).expect("id");
        assert_eq!(canonical, aliased);
        assert_eq!(aliased.job.as_str(), job);
        assert_eq!(serde_json::to_value(&aliased).unwrap(), serde_json::json!({ "job": job, "after": 7 }));
        let bare: JobOutputArgs = serde_json::from_value(serde_json::json!({ "id": job })).expect("id alone");
        assert_eq!((bare.after, bare.max_bytes, bare.from), (None, None, None), "left out is not `after: 0`");
        assert_eq!(serde_json::to_value(&bare).unwrap(), serde_json::json!({ "job": job }));
        let zero: JobOutputArgs = serde_json::from_value(serde_json::json!({ "job": job, "after": 0, "max_bytes": 512, "from": "head" })).expect("all");
        assert_eq!((zero.after, zero.max_bytes, zero.from), (Some(0), Some(512), Some(JobOutputFrom::Head)), "an explicit 0 is kept");
        assert_eq!(serde_json::to_value(&zero).unwrap(), serde_json::json!({ "job": job, "after": 0, "max_bytes": 512, "from": "head" }));
        assert!(serde_json::from_value::<JobOutputArgs>(serde_json::json!({ "job": job, "id": job })).is_err(), "both keys at once are refused");
        assert!(serde_json::from_value::<JobOutputArgs>(serde_json::json!({ "after": 0 })).is_err(), "neither key is still refused");
        for key in ["offset", "tail_bytes", "lines"] {
            for named in ["job", "id"] {
                let err = serde_json::from_value::<JobOutputArgs>(serde_json::json!({ named: job, key: 5000 })).expect_err("an unknown key is refused").to_string();
                assert!(err.contains(&format!("unknown field `{key}`")), "{named} + {key}: {err}");
                assert!(err.contains("`job`") && err.contains("`after`"), "{named} + {key} names what it takes: {err}");
            }
        }

        let page = "pag_01M9D1C1B0AAH8K71QE6PTNPP8";
        let canonical: PageReadArgs = serde_json::from_value(serde_json::json!({ "page": page, "version": 2 })).expect("page");
        let aliased: PageReadArgs = serde_json::from_value(serde_json::json!({ "id": page, "version": 2 })).expect("id");
        assert_eq!(canonical, aliased);
        assert_eq!(aliased.page.as_str(), page);
        assert_eq!(serde_json::to_value(&aliased).unwrap(), serde_json::json!({ "page": page, "version": 2 }));
        let window: PageReadArgs = serde_json::from_value(serde_json::json!({ "page": page, "from_line": 40, "max_lines": 20 })).expect("a window");
        assert_eq!((aliased.from_line, aliased.max_lines, window.from_line, window.max_lines), (None, None, Some(40), Some(20)));
        assert!(serde_json::from_value::<PageReadArgs>(serde_json::json!({ "page": page, "id": page })).is_err(), "both keys at once are refused");

        for (name, key) in [("job.output", "job"), ("page.read", "page")] {
            let spec = reads().into_iter().find(|spec| spec.name == name).expect(name);
            let properties = spec.args["properties"].as_object().expect("properties");
            assert!(properties.contains_key(key), "{name}: {key} stays in the schema");
            assert!(!properties.contains_key("id"), "{name}: the alias is not in the schema");
            assert_eq!(spec.args["required"], serde_json::json!([key]), "{name}");
        }
    }

    /// `job.output`'s `max_bytes`, `from`, `grep`, `regex` and
    /// `case_sensitive` are optional and written back only when given, so
    /// a read that names none of them says what it always said.
    #[test]
    fn job_output_options_are_optional_and_round_trip() {
        let job = "job_01M9D1C1B0AAH8K71QE6PTNPP8";
        let plain: JobOutputArgs = serde_json::from_value(serde_json::json!({ "id": job, "after": 3 })).expect("plain");
        assert_eq!((plain.max_bytes, plain.from, plain.grep.as_deref(), plain.regex, plain.case_sensitive), (None, None, None, false, None));
        assert_eq!(serde_json::to_value(&plain).unwrap(), serde_json::json!({ "job": job, "after": 3 }));

        let full = serde_json::json!({ "job": job, "after": 0, "max_bytes": 4096, "from": "tail", "grep": "error|FAIL", "regex": true, "case_sensitive": false });
        let asked: JobOutputArgs = serde_json::from_value(full.clone()).expect("every option");
        assert_eq!(asked.max_bytes, Some(4096));
        assert_eq!(asked.from, Some(JobOutputFrom::Tail));
        assert_eq!(asked.grep.as_deref(), Some("error|FAIL"));
        assert!(asked.regex);
        assert_eq!(asked.case_sensitive, Some(false));
        assert_eq!(serde_json::to_value(&asked).unwrap(), full);
        let aliased: JobOutputArgs = serde_json::from_value(serde_json::json!({ "id": job, "from": "head" })).expect("head");
        assert_eq!(aliased.from, Some(JobOutputFrom::Head));
        assert_eq!(serde_json::to_value(&aliased).unwrap(), serde_json::json!({ "job": job, "from": "head" }));
        assert!(serde_json::from_value::<JobOutputArgs>(serde_json::json!({ "job": job, "from": "middle" })).is_err(), "only head or tail");
        assert!(serde_json::from_value::<JobOutputArgs>(serde_json::json!({ "job": job, "max_bytes": -1 })).is_err(), "no negative cap");
        assert_eq!(JobOutputFrom::default(), JobOutputFrom::Head);

        let spec = reads().into_iter().find(|spec| spec.name == "job.output").expect("job.output");
        let first = spec.description.split("\n\n").next().unwrap_or_default();
        // The hub's caps (`tools::TOOL_DESCRIPTION_CHARS`, `FIELD_DESCRIPTION_CHARS`).
        assert!(first.chars().count() <= 400, "{} characters: {first}", first.chars().count());
        for word in ["`max_bytes`", "`tail`", "`grep`", "never sleep-poll", "`awaiting_approval`", "8 MB"] {
            assert!(first.contains(word), "{word}: {first}");
        }
        let properties = spec.args["properties"].as_object().expect("properties");
        for key in ["job", "after", "max_bytes", "from", "grep", "regex", "case_sensitive"] {
            assert!(properties.contains_key(key), "{key}");
        }
        assert_eq!(spec.args["required"], serde_json::json!(["job"]));
        for (key, field) in properties {
            let said = field["description"].as_str().unwrap_or_default();
            assert!(said.chars().count() <= 160, "{key}: {said}");
        }
        assert!(spec.args.to_string().contains("\"tail\""), "the schema names `tail`");
    }

    /// A preview link signs in by the `headers` it gives, or by a cookie
    /// when it gives none, and a provider's relay can cut short a reply
    /// whose server closes after it: the listed paragraph says all of it,
    /// and to ask again once the server restarts on another address.
    #[test]
    fn sandbox_preview_says_headers_cookie_keep_alive_and_ask_again() {
        let spec = reads().into_iter().find(|spec| spec.name == "sandbox.preview").expect("sandbox.preview");
        let first = spec.description.split("\n\n").next().unwrap_or_default();
        // The hub's cap (`tools::TOOL_DESCRIPTION_CHARS`): all of it listed.
        assert!(first.chars().count() <= 400, "{} characters: {first}", first.chars().count());
        for word in ["key-gated", "`sandbox`", "Send its `headers` on every request", "with none, it signs in by cookie", "HTTP/1.1 keep-alive", "`python3 -m http.server -p HTTP/1.1`", "another address: ask again", "`files_download_link`", "`expires_at`", "`lifetime`", "`revocable`", "Revoke early with `sandbox_preview_revoke`."] {
            assert!(first.contains(word), "{word}: {first}");
        }
    }

    /// Revoking a preview is a sandbox's own read that writes, targeted as
    /// the preview is, and listed whole.
    #[test]
    fn a_previews_revoke_is_a_sandbox_read_that_writes() {
        let find = |name: &str| reads().into_iter().find(|spec| spec.name == name).expect("a read");
        let spec = find("sandbox.preview_revoke");
        assert!(spec.description.chars().count() <= 400, "{}: {}", spec.description.chars().count(), spec.description);
        assert!(SANDBOX_ONLY_READS.contains(&spec.name) && READS_THAT_WRITE.contains(&spec.name) && read_core(spec.name).is_none());
        let fields = |spec: &ReadSpec| spec.args["properties"].as_object().expect("properties").keys().cloned().collect::<Vec<_>>();
        assert_eq!(fields(&spec), fields(&find("sandbox.preview")));
        let asked: SandboxPreviewRevoke = serde_json::from_value(serde_json::json!({ "port": 3000 })).unwrap();
        assert_eq!(asked, SandboxPreviewRevoke { port: 3000, thread: None, sandbox: None, provider: None });
        assert!(serde_json::from_value::<SandboxPreviewRevoke>(serde_json::json!({ "sandbox": "sb-1" })).is_err(), "a port is always named");
    }

    /// A download link is a read that writes (it mints a live public
    /// capability), within the hub's description and field caps, its
    /// schema naming each argument, and its life and uses checked.
    #[test]
    fn a_download_link_is_a_read_that_writes_with_checked_bounds() {
        let spec = reads().into_iter().find(|spec| spec.name == DOWNLOAD_LINK_READ).expect("files.download_link");
        assert!(spec.description.chars().count() <= 400, "{}", spec.description);
        assert!(READS_THAT_WRITE.contains(&DOWNLOAD_LINK_READ));
        assert!(!SANDBOX_ONLY_READS.contains(&DOWNLOAD_LINK_READ) && !APP_ONLY_READS.contains(&DOWNLOAD_LINK_READ) && read_core(DOWNLOAD_LINK_READ).is_none());
        let properties = spec.args["properties"].as_object().expect("properties");
        for key in ["path", "attachment", "node", "place", "filename", "ttl_seconds", "max_downloads"] {
            assert!(properties.contains_key(key), "{key}");
            let said = properties[key]["description"].as_str().unwrap_or_default();
            assert!(said.chars().count() <= 160, "{key}: {said}");
        }
        let none: DownloadLinkArgs = serde_json::from_value(serde_json::json!({ "path": "build/app.zip" })).unwrap();
        assert_eq!((none.ttl(), none.uses()), (Ok(300), Ok(1)));
        for (ttl, ok) in [(29, false), (30, true), (1_800, true), (1_801, false)] {
            let args = DownloadLinkArgs { ttl_seconds: Some(ttl), ..DownloadLinkArgs::default() };
            assert_eq!(args.ttl().is_ok(), ok, "{ttl}");
        }
        for (uses, ok) in [(0, false), (1, true), (5, true), (6, false)] {
            let args = DownloadLinkArgs { max_downloads: Some(uses), ..DownloadLinkArgs::default() };
            assert_eq!(args.uses().is_ok(), ok, "{uses}");
        }
        assert!(serde_json::from_value::<DownloadLinkArgs>(serde_json::json!({ "path": "a", "token": "x" })).is_err(), "no unknown field");
    }

    /// B62: `after` and `before` together are a range, and both say so.
    #[test]
    fn board_read_says_after_and_before_together_are_a_range() {
        let read = reads().into_iter().find(|spec| spec.name == "board.read").expect("board.read");
        assert!(read.description.contains("(both: a range, only the seqs strictly between, `after` below `before`)"), "{}", read.description);
        // A doc comment's lines are kept apart by newlines: read as one.
        let said = |key: &str| read.args["properties"][key]["description"].as_str().unwrap_or_default().replace('\n', " ");
        for key in ["after", "before"] {
            assert!(said(key).contains("strictly between"), "{key}: {}", said(key));
        }
        assert!(said("after").contains("`after` must be below `before`"), "{}", said("after"));
        assert!(said("before").contains("Not with `wait`"), "{}", said("before"));
        // A `before` page comes oldest first, as every shape answers it.
        assert!(said("before").contains("oldest first, newest last") && !said("before").contains("newest first"), "{}", said("before"));
        assert!(said("wait").contains("not with `before`"), "{}", said("wait"));
        // Hill-Climb Wave 17: `latest_only` reads one `thread`, or `threads`.
        assert!(read.description.contains("`latest_only` (with `thread`/`threads`): newest reply."), "{}", read.description);
    }

    #[test]
    fn memory_is_searched_by_when_as_the_index_takes_times() {
        let asked: RecallSearchArgs = serde_json::from_value(serde_json::json!({
            "query": "parser", "after": "2026-11-27", "before": 1_796_000_000_000_i64, "project": "all"
        }))
        .unwrap();
        assert_eq!(asked.when.after, Some(TimestampArg::Text("2026-11-27".into())));
        let window = asked.when.range().unwrap();
        assert_eq!(window, TimeRange { after: Some(1_795_737_600_000), before: Some(1_796_000_000_000) });
        assert!(asked.filter.project.is_some(), "the other filters still read");
        // Left out: any time, and the arguments read as they always did.
        let plain: RecallAskArgs = serde_json::from_value(serde_json::json!({ "question": "what changed?" })).unwrap();
        assert_eq!(plain.when, RecallWhen::default());
        assert!(plain.when.range().unwrap().is_always());
        let back = serde_json::to_value(&plain).unwrap();
        assert!(back.get("after").is_none() && back.get("before").is_none());
    }

    #[test]
    fn a_range_backwards_or_not_a_time_is_refused() {
        let when = |after: &str, before: &str| RecallWhen { after: Some(TimestampArg::Text(after.into())), before: Some(TimestampArg::Text(before.into())) };
        assert!(when("2026-12-02", "2026-12-01").range().unwrap_err().contains("earlier"));
        assert!(when("2026-12-01", "2026-12-01").range().is_err(), "an empty range");
        assert!(when("last week", "2026-12-01").range().unwrap_err().starts_with("`after`"));
        assert!(RecallWhen { after: None, before: Some(TimestampArg::Text("soon".into())) }.range().unwrap_err().starts_with("`before`"));
    }

    #[test]
    fn a_span_is_in_the_range_when_it_went_on_at_some_time_inside_it() {
        let w = TimeRange { after: Some(100), before: Some(200) };
        assert!(w.overlaps(50, 100), "ends as the range starts");
        assert!(!w.overlaps(50, 99));
        assert!(w.overlaps(199, 500), "starts just inside");
        assert!(!w.overlaps(200, 500), "`before` is not in it");
        assert!(w.overlaps(0, 1_000), "spans the whole range");
        assert!(w.overlaps(150, 120), "written backwards");
        assert!(w.holds(100) && w.holds(199) && !w.holds(200) && !w.holds(99));
        assert!(TimeRange::ALWAYS.overlaps(Millis::MIN, Millis::MIN) && TimeRange::ALWAYS.holds(0));
        let open = TimeRange { after: Some(100), before: None };
        assert!(open.holds(Millis::MAX) && !open.holds(99));
    }

    #[test]
    fn a_base_ref_is_one_ref_and_never_an_option() {
        for good in ["main", "origin/main", "v1.2.3", "a1b2c3d", "feature/x-y", "HEAD~2"] {
            assert!(check_base_ref(good).is_ok(), "{good}");
        }
        for bad in ["", "-", "--output=/tmp/x", "main..dev", "a...b", "main dev", "main\0", "main\n", "\tmain", "ma\u{7f}in"] {
            assert!(check_base_ref(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn every_read_has_a_name_no_command_has_a_description_and_a_schema() {
        let commands = crate::COMMAND_NAMES;
        for spec in reads() {
            let parts = if spec.name.starts_with("assistant.") { 3 } else { 2 };
            assert_eq!(spec.name.split('.').count(), parts, "{}", spec.name);
            assert!(!commands.contains(&spec.name), "{} is a command's name too", spec.name);
            assert!(spec.description.ends_with('.'), "{}", spec.name);
            assert_eq!(spec.args["type"], "object", "{}", spec.name);
        }
        let mut expected = vec!["board.list_channels", "board.read", "board.search", "board.tasks", "board.leases", "board.schedules", "board.watches", "board.stats", "board.grants_explain", "files.list_on_node", "files.read_from_node", "files.grep", "files.volumes", "files.find", "files.recent", "files.reveal", "render.image", "attachment.picture", "attachment.file", "git.detect", "git.verify", "memory.detect", "memory.import_sessions", "wiki.index", "wiki.read", "wiki.search", "wiki.history", "outward.list", "sidebar_page.guide", "sidebar_page.list", "sidebar_page.read", "sidebar_page.diagnostics", "sidebar_page.store_get", "sidebar_page.dataset_get", "sidebar_page.call", "sidebar_page.action_preflight", "sidebar_page.action_run", "sidebar_page.contract_store_list", "sidebar_page.contract_store_upsert", "deliverables.list", "deliverables.get", "deliverables.revisions", "deliverables.notes", "deliverables.pins", "wiki.asset_list", "wiki.asset_read", "skill.get_file", "node.detect_local_skills", "node.telemetry", "accounts.list", "hub.reset_plan", "places.list", "places.targets", "agent_node.list", "sandboxes.list", "sandbox.preview", "sandbox.preview_revoke", "sandbox.destroy", "files.download_link", "hub.move_preflight", "fleet.status", "fleet.check", "threads.index", "threads.search", "recall.search", "recall.read", "assistant.lines.list", "assistant.policy.get", "assistant.contacts.list", "assistant.contact.get", "assistant.contact.thread", "assistant.requests.list", "assistant.request.attachment", "assistant.routines.list", "assistant.a2a.capabilities", "assistant.a2a.list", "assistant.subscriptions.list", "assistant.audit.list", "assistant.note.list", "recall.ask", "providers.list", "models.search", "dictation.status", "dictation.vocab", "tts.status", "project.check_in_state", "channel.location", "integration.catalog", "integration.profile_secrets_status", "release.whats_new", "pill_router.probe", "thread.member_messages"];
        expected.extend(PARITY_READS);
        assert_eq!(read_names(), expected);
    }

    /// A check-in state's `section` is optional: arguments written before
    /// there was one read as they did and are written back the same, and a
    /// word that names none is refused.
    #[test]
    fn a_check_in_states_section_is_optional_and_one_of_five_words() {
        use serde_json::{from_value, json, to_value};
        let plain: CheckInStateArgs = from_value(json!({})).unwrap();
        assert_eq!(plain, CheckInStateArgs::default());
        assert_eq!(plain.section, None);
        let before = json!({ "role": "workhorse", "actionable_only": true, "ready_limit": 50, "ready_offset": 3 });
        let read: CheckInStateArgs = from_value(before.clone()).unwrap();
        assert_eq!(read.section, None);
        assert_eq!(to_value(&read).unwrap(), before, "written back with no `section`");
        for (word, section) in [
            ("ledger", CheckInStateSection::Ledger),
            ("needs_recovery", CheckInStateSection::NeedsRecovery),
            ("stalled", CheckInStateSection::Stalled),
            ("ready", CheckInStateSection::Ready),
            ("roles", CheckInStateSection::Roles),
        ] {
            let asked = json!({ "section": word });
            let read: CheckInStateArgs = from_value(asked.clone()).unwrap();
            assert_eq!(read.section, Some(section), "{word}");
            assert_eq!(to_value(&read).unwrap(), asked, "{word}");
        }
        assert_eq!(from_value::<CheckInStateArgs>(json!({ "section": null })).unwrap().section, None);
        assert!(from_value::<CheckInStateArgs>(json!({ "section": "scorecards" })).is_err());
        let schema = schema_of::<CheckInStateArgs>();
        assert!(schema.get("required").is_none(), "nothing is required: {schema}");
        assert!(schema["properties"]["section"].is_object(), "{schema}");
    }

    /// The composer's past messages are a read since TP-2: a lazy tool that
    /// changes nothing, in no other list of reads.
    #[test]
    fn the_member_messages_read_is_a_lazy_read() {
        let names = read_names();
        assert!(names.contains(&THREAD_MEMBER_MESSAGES_READ) && ONCE_MEMBER_ONLY_READS.contains(&THREAD_MEMBER_MESSAGES_READ));
        assert!(!APP_ONLY_READS.contains(&THREAD_MEMBER_MESSAGES_READ));
        assert!(!PARITY_READS.contains(&THREAD_MEMBER_MESSAGES_READ) && !MEMBER_ONLY_READS.contains(&THREAD_MEMBER_MESSAGES_READ) && !SANDBOX_ONLY_READS.contains(&THREAD_MEMBER_MESSAGES_READ));
        assert!(!READS_THAT_WRITE.contains(&THREAD_MEMBER_MESSAGES_READ));
        assert_eq!(read_core(THREAD_MEMBER_MESSAGES_READ), None);
        let args: ThreadMemberMessagesArgs = serde_json::from_value(serde_json::json!({ "thread": "thr_01M9XHG3RHWWYJYD7ST07SN32V" })).unwrap();
        assert_eq!((args.before, args.version, args.limit()), (None, None, 50));
        for (asked, held) in [(0, 1), (1, 1), (75, 75), (200, 200), (5_000, 200)] {
            let args: ThreadMemberMessagesArgs = serde_json::from_value(serde_json::json!({ "thread": "thr_01M9XHG3RHWWYJYD7ST07SN32V", "limit": asked, "before": 9, "version": 2 })).unwrap();
            assert_eq!((args.limit(), args.before, args.version), (held, Some(9), Some(2)));
        }
    }

    /// 100% MCP tool parity (TP-2): every read once the member's or his
    /// app's alone is one of the reads, a lazy tool (in no tier's core
    /// list), and no read is the member's alone any more. Of them only
    /// `memory.import_sessions` and a View's call and action run write. What stays the app's is the audited kernel alone.
    #[test]
    fn every_once_member_only_read_is_a_lazy_read() {
        let names = read_names();
        assert!(MEMBER_ONLY_READS.is_empty(), "{MEMBER_ONLY_READS:?}");
        assert_eq!(ONCE_MEMBER_ONLY_READS.len(), 17);
        for read in ONCE_MEMBER_ONLY_READS {
            assert!(names.contains(read), "{read} is not one of the reads");
            assert!(!APP_ONLY_READS.contains(read) && !SANDBOX_ONLY_READS.contains(read) && !PARITY_READS.contains(read), "{read}");
            assert_eq!(read_core(read), None, "{read} is in a core list");
            assert_eq!(READS_THAT_WRITE.contains(read), matches!(*read, "memory.import_sessions" | "sidebar_page.call" | "sidebar_page.action_run"), "{read}");
        }
        assert_eq!(&APP_ONLY_READS[..6], ["files.stream_ticket", "files.upload_ticket", "deliverables.provider_link", "deliverables.provider_sync", "deliverables.provider_status", "deliverables.provider_purge"]);
        let cards_end = 6 + CARD_READS.len();
        let view_contract_end = cards_end + VIEW_CONTRACT_READS.len();
        let view_offer_end = view_contract_end + VIEW_OFFER_READS.len();
        assert_eq!(&APP_ONLY_READS[6..cards_end], CARD_READS, "pill.link cards in the In-app chat and the shared links ledger: the member's app's alone");
        assert_eq!(&APP_ONLY_READS[cards_end..view_contract_end], VIEW_CONTRACT_READS, "a mounted View's typed data: the host's alone");
        assert_eq!(&APP_ONLY_READS[view_contract_end..view_offer_end], VIEW_OFFER_READS, "a View offer's: the host's alone");
        assert_eq!(&APP_ONLY_READS[view_offer_end..], ["media_renders.list", "media_renders.get", SIGNATURE_STATUS_READ, SECRET_HISTORY_READ, WALLET_LIST_READ, SESSION_VNC_TICKET_READ], "metered renders, a Deliverable's signature, a secret's earlier versions, the owner's wallet, then a sandbox screen's VNC ticket: the app's alone");
        // The probe's schema takes no key.
        let probe = reads().into_iter().find(|spec| spec.name == "pill_router.probe").unwrap();
        assert!(probe.args["properties"].get("api_key").is_none() && probe.args["properties"].get("url").is_some(), "{}", probe.args);
        // Nor does `git.verify`'s take a token.
        let verify = reads().into_iter().find(|spec| spec.name == "git.verify").unwrap();
        assert!(!verify.args.to_string().contains("\"token\":"), "{}", verify.args);
    }

    /// `usage.thread`: a parity read naming 1 to 100 threads, each once in
    /// the order asked, over every event kept unless a range is named.
    #[test]
    fn a_usage_thread_read_names_its_threads_once_each_in_order() {
        assert!(PARITY_READS.contains(&"usage.thread") && !MEMBER_ONLY_READS.contains(&"usage.thread") && !READS_THAT_WRITE.contains(&"usage.thread"));
        assert!(!APP_ONLY_READS.contains(&"usage.thread") && !SANDBOX_ONLY_READS.contains(&"usage.thread"));
        let id = |n: u32| ThreadId::parse(&format!("thr_01M9XHG3RHWWYJYD7ST07SN{n:03}")).unwrap();
        let args: UsageThreadArgs = serde_json::from_value(serde_json::json!({ "thread": id(1).to_string() })).unwrap();
        assert_eq!((args.range, args.tz.as_deref()), (crate::usage::UsageRange::All, None));
        assert_eq!(args.asked().unwrap(), vec![id(1)]);
        let args: UsageThreadArgs = serde_json::from_value(serde_json::json!({ "thread": id(2).to_string(), "threads": [id(3).to_string(), id(2).to_string(), id(1).to_string(), id(3).to_string()], "range": "7d" })).unwrap();
        assert_eq!(args.range, crate::usage::UsageRange::D7);
        assert_eq!(args.asked().unwrap(), vec![id(2), id(3), id(1)]);
        assert!(UsageThreadArgs::default().asked().unwrap_err().contains("name a thread"));
        let many = UsageThreadArgs { threads: (0..=USAGE_THREAD_MAX as u32).map(id).collect(), ..UsageThreadArgs::default() };
        assert!(many.asked().unwrap_err().contains("at most 100"));
        let most = UsageThreadArgs { threads: (0..USAGE_THREAD_MAX as u32).chain(0..5).map(id).collect(), ..UsageThreadArgs::default() };
        assert_eq!(most.asked().unwrap().len(), USAGE_THREAD_MAX);
        // Refused at the 101st distinct id, however many repeats came first.
        let late = UsageThreadArgs { thread: Some(id(0)), threads: (0..USAGE_THREAD_MAX as u32).chain(0..USAGE_THREAD_MAX as u32).chain([USAGE_THREAD_MAX as u32]).map(id).collect(), ..UsageThreadArgs::default() };
        assert!(late.asked().unwrap_err().contains("at most 100"));
        let spec = reads().into_iter().find(|spec| spec.name == "usage.thread").unwrap();
        for field in ["thread", "threads", "range", "tz"] {
            assert!(spec.args["properties"].get(field).is_some(), "{field}: {}", spec.args);
        }
        assert!(spec.args.get("required").is_none_or(|r| r.as_array().is_some_and(Vec::is_empty)), "{}", spec.args);
    }

    #[test]
    fn an_apps_own_read_is_never_in_the_list_of_reads() {
        let names = read_names();
        for read in APP_ONLY_READS {
            assert!(!names.contains(read), "{read} is in the list of reads");
            assert!(!PARITY_READS.contains(read) && !MEMBER_ONLY_READS.contains(read), "{read}");
        }
    }

    #[test]
    fn a_read_takes_its_arguments_flat() {
        let read: BoardReadArgs = serde_json::from_value(serde_json::json!({
            "channel": "dev/hub", "limit": 5, "labels": ["kind=bug"], "by": ["workhorse-4f"]
        }))
        .unwrap();
        assert_eq!(read.limit, Some(5));
        assert_eq!(read.filter.labels, ["kind=bug"]);
        assert_eq!(read.filter.by, ["workhorse-4f"]);
        assert!(read.thread.is_none() && read.before.is_none() && read.after.is_none());
        let list: BoardListChannels = serde_json::from_value(serde_json::json!({})).unwrap();
        assert!(list.project.is_none());
        let index = ThreadsIndexArgs::default();
        assert!(!index.include_history && !index.include_self && !index.all_projects);
        assert_eq!((index.history_limit, index.limit), (10, THREADS_INDEX_DEFAULT));
        assert_eq!(THREADS_INDEX_DEFAULT, 20);
        let asked: ThreadsIndexArgs = serde_json::from_value(serde_json::json!({ "include_history": true, "limit": 150 })).unwrap();
        assert!(asked.include_history);
        assert_eq!(asked.limit, 150);
        let recall: RecallReadArgs = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!((recall.limit, RECALL_READ_DEFAULT), (None, 15));
        let index: ThreadsIndexArgs = serde_json::from_value(serde_json::json!({
            "status": "working", "finished_after": "2026-11-27", "finished_before": 1_900_000_000_000_i64, "relation": "siblings"
        }))
        .unwrap();
        assert_eq!(index.status, Some(IndexStatusFilter::Working));
        assert_eq!(index.relation, Some(LineageRelation::Siblings));
        assert_eq!(index.finished_before, Some(TimestampArg::Millis(1_900_000_000_000)));
    }

    #[test]
    fn threads_search_takes_a_query_and_optional_filters() {
        let bare: ThreadsSearchArgs = serde_json::from_value(serde_json::json!({ "query": "osprey" })).unwrap();
        assert_eq!(bare, ThreadsSearchArgs { query: "osprey".into(), ..ThreadsSearchArgs::default() });
        assert_eq!(serde_json::to_value(&bare).unwrap(), serde_json::json!({ "query": "osprey" }));
        let full: ThreadsSearchArgs = serde_json::from_value(serde_json::json!({
            "query": "osprey", "project": "prj_01M97EWDP5QCEZDEZM20FGYDE0", "kind": "discussions", "limit": 5, "cursor": "17:4"
        }))
        .unwrap();
        assert_eq!((full.kind, full.limit, full.cursor.as_deref()), (Some(ThreadSearchKind::Discussions), Some(5), Some("17:4")));
        assert!(serde_json::from_value::<ThreadsSearchArgs>(serde_json::json!({ "query": "x", "kind": "tasks" })).is_err());
        assert!(serde_json::from_value::<ThreadsSearchArgs>(serde_json::json!({})).is_err(), "`query` is required");
        let spec = reads().into_iter().find(|spec| spec.name == "threads.search").expect("threads.search");
        assert_eq!(spec.args["required"], serde_json::json!(["query"]), "{}", spec.args);
        assert!(!APP_ONLY_READS.contains(&"threads.search") && !MEMBER_ONLY_READS.contains(&"threads.search") && !READS_THAT_WRITE.contains(&"threads.search"));
        assert_eq!((THREADS_SEARCH_DEFAULT_LIMIT, THREADS_SEARCH_MAX_LIMIT, THREADS_SEARCH_QUERY_MAX), (20, 50, 500));
    }

    #[test]
    fn an_inbox_history_entry_says_its_answers_apart_only_where_it_has_them() {
        let bare = serde_json::json!({ "kind": "ask", "id": "ask_1", "status": "answered", "at": 2, "raised_at": 1, "who": "Hive", "title": "Ship it?", "preview": "Approved" });
        let older: InboxHistoryEntry = serde_json::from_value(bare.clone()).unwrap();
        assert_eq!(older.answers, None, "a hub that does not say them");
        assert_eq!(serde_json::to_value(&older).unwrap(), bare, "left out, never null");
        let of = |answers| serde_json::to_value(InboxHistoryEntry { answers: Some(answers), ..older.clone() }).unwrap()["answers"].clone();
        assert_eq!(of(Vec::new()), serde_json::json!([]), "a note's line says it has none");
        let two = vec![InboxHistoryAnswer { text: "Approved".into(), own: false }, InboxHistoryAnswer { text: "No; later".into(), own: true }];
        let said = serde_json::json!([{ "text": "Approved" }, { "text": "No; later", "own": true }]);
        assert_eq!(of(two.clone()), said);
        assert_eq!(serde_json::from_value::<Vec<InboxHistoryAnswer>>(said).unwrap(), two);
    }

    #[test]
    fn an_inbox_history_entry_says_a_name_is_its_own_only_where_it_is() {
        let bare = serde_json::json!({ "kind": "notice", "id": "ntc_1", "status": "active", "at": 1, "raised_at": 1, "who": "Member", "title": "Shipped" });
        let older: InboxHistoryEntry = serde_json::from_value(bare.clone()).unwrap();
        assert!(!older.who_own, "a hub that does not say it");
        assert_eq!(serde_json::to_value(&older).unwrap(), bare, "left out where it is Pill's word");
        let named = InboxHistoryEntry { who_own: true, ..older };
        let said = serde_json::to_value(&named).unwrap();
        assert_eq!(said["who_own"], true);
        assert_eq!(serde_json::from_value::<InboxHistoryEntry>(said).unwrap(), named);
    }

    #[test]
    fn a_threads_search_cursor_is_its_at_and_id_or_refused() {
        assert_eq!(parse_threads_search_cursor("1900000000000:42"), Ok((1_900_000_000_000, 42)));
        assert_eq!(parse_threads_search_cursor("-5:-1"), Ok((-5, -1)));
        for bad in ["", "17", "17:", ":4", "a:4", "17:b", "17:4:2", "1.5:3", " 17:4"] {
            assert!(parse_threads_search_cursor(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn thread_find_takes_a_thread_a_query_and_optional_switches() {
        let thread = "thr_01JD0000000000000000000001";
        let bare: ThreadFindArgs = serde_json::from_value(serde_json::json!({ "thread": thread, "query": "thread_search" })).unwrap();
        assert_eq!((bare.include_linked, bare.include_tools, bare.include_earlier_versions, bare.limit, bare.cursor.as_deref()), (false, false, false, None, None));
        assert!(bare.extra_threads.is_empty());
        assert_eq!(serde_json::to_value(&bare).unwrap(), serde_json::json!({ "thread": thread, "query": "thread_search" }), "defaults are left out");
        let full: ThreadFindArgs = serde_json::from_value(serde_json::json!({
            "thread": thread, "query": "x", "extra_threads": [thread], "include_linked": true, "include_tools": true,
            "include_earlier_versions": true, "limit": 200, "cursor": format!("{thread}:7")
        }))
        .unwrap();
        assert!(full.include_linked && full.include_tools && full.include_earlier_versions && full.extra_threads.len() == 1);
        assert!(serde_json::from_value::<ThreadFindArgs>(serde_json::json!({ "query": "x" })).is_err(), "`thread` is required");
        assert!(serde_json::from_value::<ThreadFindArgs>(serde_json::json!({ "thread": thread })).is_err(), "`query` is required");
        assert_eq!(serde_json::to_value(ThreadFindRelation::PastClaim).unwrap(), "past_claim");
        let spec = reads().into_iter().find(|spec| spec.name == "thread.find").expect("thread.find");
        assert!(spec.description.len() < 1_800 && spec.description.split("\n\n").next().unwrap().len() <= 400, "{}", spec.description.len());
        assert!(PARITY_READS.contains(&"thread.find") && !MEMBER_ONLY_READS.contains(&"thread.find") && !READS_THAT_WRITE.contains(&"thread.find") && !APP_ONLY_READS.contains(&"thread.find"));
        assert_eq!((THREAD_FIND_DEFAULT_LIMIT, THREAD_FIND_MAX_LIMIT, THREAD_FIND_QUERY_MAX, THREAD_FIND_EXTRA_MOST), (50, 200, 500, 50));
        // Totals said exact unless an older answer left it out.
        let result: ThreadFindResult = serde_json::from_value(serde_json::json!({
            "query": "x", "origin": thread, "hits": [], "total_matches": 0, "other_versions_hits": 0, "linked_thread_count": 0, "has_more": false
        }))
        .unwrap();
        assert!(result.total_exact);
    }

    #[test]
    fn a_thread_find_cursor_is_its_thread_and_entry_or_refused() {
        let thread = "thr_01JD0000000000000000000001";
        let read = |id, scan, unfound| Ok(ThreadFindCursor { thread: ThreadId::parse(thread).unwrap(), id, scan, unfound });
        assert_eq!(parse_thread_find_cursor(&format!("{thread}:42")), read(42, false, false));
        assert_eq!(parse_thread_find_cursor(&format!("{thread}:42:scan")), read(42, true, false));
        assert_eq!(parse_thread_find_cursor(&format!("{thread}:42:unfound")), read(42, false, true));
        for bad in [
            "".to_owned(),
            "17:4".to_owned(),
            thread.to_owned(),
            format!("{thread}:"),
            format!("{thread}:x"),
            format!(" {thread}:4"),
            format!("{thread}:4:scan:scan"),
            format!("{thread}:scan"),
            format!("{thread}:4:unfound:scan"),
            format!("{thread}:4:scan:unfound"),
            format!("{thread}:unfound"),
        ] {
            assert!(parse_thread_find_cursor(&bad).is_err(), "{bad:?}");
        }
    }
}
