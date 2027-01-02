//! Commands on threads, wakes and routines.

use super::*;

// ------------------------------------------------------------------- thread

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadCreate {
    #[serde(default)]
    pub id: Option<ThreadId>,
    /// Default: the calling thread's (its only choice), else none (Home).
    ///
    /// Left out by a thread in a project: that project, the only one it
    /// starts threads in. Left out by the member, or by a thread outside
    /// any project: the thread is outside any project (Home).
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub title: String,
    #[serde(default)]
    pub ask: Option<AskId>,
    #[serde(default)]
    pub role: Option<RoleId>,
    /// In place of its role's model, harness and fallbacks.
    ///
    /// The model for this thread, the member's or its starting thread's
    /// choice. Its role's model, harness and fallbacks then do not apply.
    /// Left out, the thread runs on what its role names.
    #[serde(default)]
    pub model: Option<String>,
    /// Needed if several harnesses have `model`.
    ///
    /// The harness for this thread, chosen as its model is. Needed with a
    /// model that more than one harness has a name for.
    #[serde(default)]
    pub harness: Option<String>,
    // OpenCode or Pi's source: `account`, `pill_router` or `api:<provider>` (kept out of the schema: tool budgets).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// One its model offers. Default: its role's, Assistant's, workspace's or
    /// model's own.
    ///
    /// The effort its turns ask of its model: one of the model's efforts,
    /// the thread's own. Left out, it has none of its own and each turn
    /// asks its role's, else the Assistant's (a thread that follows the
    /// Assistant), else the workspace default model's (on that model), else
    /// the model's own default, as they are at that turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The speed (service tier) its turns ask, one the model offers.
    ///
    /// Left out, on a model the thread chose itself: `standard`; else whoever
    /// owns the model it runs on: its role's fallback, its role (on the
    /// role's model), the Assistant or the workspace default. Never faster
    /// than picked ([`crate::api::clamp_speed`]). Refused where the harness
    /// named cannot send it ([`crate::api::harness_takes_speed`]). A member's
    /// alone to pick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
    #[serde(default)]
    pub place: Option<PlaceId>,
    /// An explicit default: a new Hive discussion runs where the project's
    /// tasks do, past its discussion target. Not with `place` or `target`.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub anywhere: bool,
    /// Left out, it is the caller.
    #[serde(default)]
    pub origin: Option<ThreadOrigin>,
    // Kept out of the tool's schema (only the `///` line below is sent):
    // a helper (`as: "helper"`) its parent starts with a message
    // (`first_message`, or the parent's own `thread_send`, a later task
    // too) is waited on at once: the parent is woken when the helper's
    // turn ends with nothing left out, or told of it in its next turn if
    // its own still runs. `thread_wait_helpers` sets how it waits
    // (`mode`, `wake_on_blocked`, `timeout_ms`) or ends the wait
    // (`clear`). One made with no message is waited on once its parent
    // sends it one; a handoff never is automatically.
    /// A helper wakes it when done.
    #[serde(default)]
    pub parent: Option<ThreadParent>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub outcomes: Vec<OutcomeId>,
    /// What it does, in a line (max 180 chars): registers it at once, by
    /// `title` (then max 80).
    ///
    /// Registers the new thread in the work registry at once, under its
    /// `title` (then 1..=80 characters): what it does, in 1..=180
    /// characters on one line. Checked as `thread.register` checks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_desc: Option<String>,
    /// With `short_desc`: files or folders 4+ levels deep (max 12, 120
    /// chars).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub focus_paths: Vec<String>,
    /// Where it runs: `sandbox:<id>`, `vm:<node>` or `node:<node>`. Default:
    /// its role's, else its project's, else the workspace's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<crate::targets::ExecTarget>,
    /// Sandbox template (`t3os`).
    ///
    /// What the cloud sandbox made for it starts from. With several
    /// providers to choose from, one that offers it is chosen. Left out (or
    /// `default`): its provider's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_image: Option<String>,
    /// Files or folders it may read on any node (absolute or `~/...`, max
    /// 32). Default: its starter's.
    ///
    /// The files and folders its task needs (absolute, or under the home
    /// folder; at most 32): it may read them on any connected node through
    /// the hub. Left out, a thread a thread starts takes its starter's.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// Never a branch; within `paths`' bounds. Left out: its starter's on its starter's machine, else the sandbox's workspace or its own.
    ///
    /// Left out, a thread takes the folder its starter was given, if any,
    /// when it runs on its starter's machine (directly or in that machine's
    /// VM); in a cloud sandbox, on another machine, or started from a
    /// sandbox it takes none, and works in the sandbox's workspace or a
    /// folder of its own. A thread names one within the bounds of `paths`
    /// (no whole volume, home or system folder, none holding keys or
    /// logins); a thread that runs isolated (an Isolated VM, a sandbox)
    /// names only its own, and only for a thread that runs where it does;
    /// a contact's conversation names none. A folder named must be on the
    /// machine or sandbox the thread runs in, or its turn fails saying so.
    /// One that edits gets its own git worktree of it, unless `worktree` is
    /// false; one whose role only reads shares it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// `false`: edits `folder` itself.
    ///
    /// For a folder set apart for the thread already (a worktree made for
    /// it), or one it was sent only to look at. Needs `folder`, and one
    /// other than where its starter works (the folder it was given, by any
    /// name, one that holds it, or its own in Pill's state, its worktree
    /// there too): a folder inherited is shared, and a thread that edits
    /// there gets its own worktree always. A folder inside its starter's is
    /// taken at the starter's word, as a worktree may be nested there. It
    /// goes to no fork of the thread and no thread it starts. Such a thread
    /// never runs in an Isolated VM, and is refused one; in a cloud sandbox
    /// it works in the sandbox's workspace. Leave to run a command or change
    /// a file there is the member's to give, never the Hive's. Left out, or
    /// `true`: as `folder` says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<bool>,
    /// Claims it, or refuses the create; its task: `first_message`.
    ///
    /// One whose `gate` is not empty is refused until its gate ask is
    /// approved or active standing approvals cover every gate on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claim_item: Option<ItemId>,
    /// For `claim_item`, in ms (default 30 min).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claim_lease_ms: Option<Millis>,
    /// Require the item held for this role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_holder_role: Option<RoleId>,
    /// Its task, queued and run at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_message: Option<String>,
    // An inline `handoff@1` (<=6 KiB) told in its opening as data. Said in
    // the tool's own words: the field is shown bare, so the Hive's lazy
    // opening keeps room for its board tools (`tool_budgets`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "crate::handoff::bare_object_schema")]
    pub handoff: Option<serde_json::Value>,
    // Or a board post's seq (not with `handoff`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "crate::handoff::bare_seq_schema")]
    pub handoff_post: Option<u64>,
}

/// What a thread says it is doing, for the work registry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadRegister {
    /// Left out: itself. Or one it started; a Hive: its project's.
    ///
    /// Left out by a thread: itself. It may register a thread it started
    /// (any depth); a project's Hive, any of its project's; the member, any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// One line, ≤80; needed the first time.
    ///
    /// Left out (or blank) after, the registered title stays.
    #[serde(default, deserialize_with = "null_as_default")]
    pub title: String,
    /// What it is doing: one line, ≤180; needed the first time.
    ///
    /// Longer is cut at a word, and the answer says so. Left out (or blank)
    /// after, the registered one stays.
    // Its most is said in its words alone, never as `maxLength`: a harness
    // that checks a call against the schema first (Pi's) would refuse what
    // the record cuts.
    #[serde(default, deserialize_with = "null_as_default")]
    pub short_desc: String,
    /// Files or folders 4+ levels deep (≤12, ≤120 characters each). Left
    /// out, kept; `[]` clears (read-only work); a list replaces.
    ///
    /// A file (`src/main.rs`, `Cargo.toml`) or a relative folder at least 4
    /// levels deep (`crates/hub/src/runner`). Never a repo, crate or app
    /// root (`crates/hub`, `crates/hub/src`), an absolute folder
    /// (`/srv/repo`), `..` or a wildcard: those are refused, saying why.
    /// A read-only or coordinating thread sends `[]`, so it never holds
    /// other work back: left out, the paths its task gave it would stay.
    // Left out (or `null`): `None`, the paths registered stay as they are (a
    // first registration has none) and are never checked again, so one kept
    // from before paths were checked never refuses an update of the words
    // alone (`registry::register`). `Some([])` clears them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_paths: Option<Vec<String>>,
    /// Why it was started, in a few words (at most 120 characters). The
    /// lineage itself is the record's: worked out from the threads' rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lineage_note: Option<String>,
    /// `finish`: its work is done; `hourly_refresh`: still current.
    ///
    /// Left out, it is `initial` for a first registration, else `update`.
    // `finish` persists (R1.2): the first `finish` over a registration
    // whose latest revision says otherwise is a revision of its own, even
    // with the same fields; said again, it only confirms. What moves the
    // latest reason (`SqliteStore::registration_summary`) on from it is a
    // later revision under another reason, by any who may register the
    // thread (itself, one that started it, its project's Hive, the member):
    // changed fields, or (but for `hourly_refresh`) `focus_paths` given,
    // even with every field the same. The same title and description with
    // `focus_paths` left out only confirm it, whatever the reason; where
    // giving them would reopen it, the answer's `note` says so. A
    // `lineage_note` changed alone writes no revision either. The hub's own
    // summary of a Discussion (`discussion_refresh`) is a revision that
    // keeps `finish`.
    //
    // What it does: the thread keeps its `focus_paths` (`threads_index`
    // still finds it by them; `[]` clears them), but auto-dispatch
    // (`Busy::of`) holds nothing back by them until it registers again as
    // under way, even woken again or claiming. The hub's stale-work guard
    // holds a finished thread at rest to a medium match, told of a change
    // on its next turn and never woken for it. One still running is steered
    // as any other. Duplicate detection (`ActiveWork`) never reads the
    // reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<crate::registry::RegReason>,
    /// The hub's compare-and-set: the registration's revision count as it
    /// was read. Refused when it has moved since (someone registered the
    /// thread in between), so a hub update never writes over a newer one.
    /// Left out of the tool's JSON schema (`#[schemars(skip)]`): it is for
    /// the hub's own writes. A tool call's arguments that carry it anyway
    /// are still read, harmlessly: it can only refuse that call's own
    /// write when it is stale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub expect_revision: Option<u32>,
}

/// How the hub reminded a thread that its registration is stale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NudgeDelivery {
    /// Steered into the turn running.
    Steer,
    /// Put before the message of the turn that starts.
    Preamble,
}

/// The hub reminded a thread of its registration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RegistryNudged {
    pub thread: ThreadId,
    pub delivery: NudgeDelivery,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnThread {
    pub thread: ThreadId,
}

/// `threads.settle_idle`: every idle, listed thread in one place settled
/// now, at the member's word, as auto-settle would once quiet long enough,
/// whatever the workspace's auto-settle says.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsSettleIdle {
    /// The project whose discussions are settled; left out or null: Home.
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// Threads never settled by it: the one open and those with a draft
    /// not sent yet.
    #[serde(default, deserialize_with = "null_as_default")]
    pub exclude: Vec<ThreadId>,
}

/// `thread.remove`: `{ "thread" }` as before, and whether it goes only while
/// it holds nothing (`only_if_empty`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadRemove {
    pub thread: ThreadId,
    /// Only while it holds nothing (no transcript, queue or turn, asleep),
    /// else refused.
    #[serde(default, skip_serializing_if = "std::ops::Not::not", deserialize_with = "null_as_default")]
    pub only_if_empty: bool,
}

/// A removal whatever the thread holds, as `thread.remove` always was.
impl From<OnThread> for ThreadRemove {
    fn from(on: OnThread) -> Self {
        ThreadRemove {
            thread: on.thread,
            only_if_empty: false,
        }
    }
}

/// `thread.compact`: `{ "thread" }` as before, and what the compaction
/// must keep.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadCompact {
    pub thread: ThreadId,
    /// What to keep: decisions, branch, changed files, open jobs, next step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<String>,
}

/// A thread's context was compacted, as its node wrote it
/// (`hub.thread_compacted`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HubThreadCompacted {
    pub thread: ThreadId,
    /// The transcript piece that says so.
    pub seq: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_tokens: Option<u64>,
    /// What set it off, as the harness said (`auto`, `manual`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<String>,
    pub at: Millis,
}

/// A turn that ended for now (interrupted), its message never begun and
/// parked for its cloud sandbox, given up for good: its sandbox stayed away
/// past its time to live (`hub.turn_abandoned`). The thread's last turn is
/// told again as failed, `reason` its why.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TurnAbandoned {
    pub thread: ThreadId,
    /// The turn given up: the thread's last, ended interrupted.
    pub turn: TurnId,
    pub reason: String,
}

/// A turn whose node has just taken it (`hub.steer_queued_channels`): what
/// lines brought that waits in the thread's queue is steered into it. Its
/// turn and message, when given, are checked against the thread's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SteerQueuedChannels {
    pub thread: ThreadId,
    /// The turn the node took: nothing is steered into another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<TurnId>,
    /// The message that turn took: nothing is steered into a turn that tries
    /// again a message put back after its turn failed (`failed-`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// A thread's harness session rotated in place (`thread.rotate`): the
/// thread keeps its id, and its next turn starts a fresh session.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadRotate {
    /// Left out by a thread: itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// A short note for the next session: what is in flight and what was
    /// about to happen (at most 2000 characters).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<String>,
    /// Carry the last messages over (true) or clear context, replaying
    /// none (false). Left out: true, or a pending rotation's own mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_recent: Option<bool>,
}

/// How long channel and assistant threads' sessions live before they
/// rotate, and how often a busy one past that is nudged.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetSessionRotation {
    /// A channel's own, by its name; left out, the workspace's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// Session length in ms: 0 off, else a minute to 30 days; null the
    /// default (4 hours, or the workspace's for a channel).
    #[serde(default)]
    pub after_ms: Option<Millis>,
    /// How often a busy thread past it is nudged, in ms: 0 once only, else
    /// a minute to 30 days; null the default (hourly).
    #[serde(default)]
    pub nudge_ms: Option<Millis>,
}

/// A step of a thread's session rotation the hub took.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SessionRotationStep {
    pub thread: ThreadId,
    pub step: RotationStep,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum RotationStep {
    /// A busy thread past its time was nudged to wrap up and rotate.
    Nudged,
    /// An idle thread past its time (or one nudged that drained idle):
    /// its next turn starts a fresh session.
    Due,
    /// Its turn was handed a fresh session: the session numbered
    /// `generation` ended, and the next one begins now. `stamp`: the
    /// pending rotation's stamp (`PendingSessionRotation::rev`) as its
    /// brief told it, 0 when it told none; left out when the hub cannot say
    /// (it restarted). A rotation asked or changed after it stays pending.
    /// `frame`: the turn frame (`{turn}:{message}`) the node answered, so
    /// its answer said again starts nothing more.
    Started {
        generation: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stamp: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadText {
    pub thread: ThreadId,
    pub text: String,
    /// At most 16 tags.
    ///
    /// The roles, models or projects the message tags, beside its words
    /// (`@Review` in the text, and here the role it names). In a project's
    /// thread, a role of that project or of the workspace: `{"kind": "role",
    /// "role": "rol_…"}`. Anywhere, a model the workspace has, optionally
    /// with its harness and an effort it offers: `{"kind": "model", "model":
    /// "<name>", "harness": "<harness>", "effort": "high"}`; or a project
    /// the thread can see: `{"kind": "project", "project": "prj_…"}`. Each is checked
    /// when the message is sent; the turn's agent is told what was tagged,
    /// and the transcript draws the message with its tags. At most 16.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<crate::mention::TurnMention>,
    /// Harness, model, effort; switched between turns.
    ///
    /// For example `{"harness": "pi", "model": "<name>", "effort":
    /// "high"}`, each half optional. Checked as
    /// `thread.handoff` checks them when the message is queued (a contact's
    /// conversation's are the member's alone); the thread goes on there
    /// from the turn that takes it, its earlier conversation carried over
    /// by the hub. Messages run strictly in order: one with another target
    /// than the turn running is never steered into it, nor joined with one
    /// queued for another target. With `thread.steer`, it may name only the
    /// running turn's harness: any other harness, model or effort is
    /// refused (send it with `thread.send` instead).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution_target: Option<crate::rows::ExecutionTarget>,
    /// The draft this message was written in, on a member's composer.
    ///
    /// Let go in the same write, unless it was changed since. A member's
    /// screens' alone: left out, no draft is touched, and one from anyone
    /// else is dropped by the hub and ignored by the record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub draft: Option<crate::composer::ClearComposerDraft>,
}

/// A new discussion with Hive in a project, started from a thread of any
/// project of the workspace, or by the member.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DiscussionCreate {
    pub project: ProjectId,
    pub title: String,
    /// What the discussion opens with: queued for its Hive.
    pub first_message: String,
    /// Roles, models or projects tagged (at most 16).
    ///
    /// As `thread.send` takes them: a role of the project or of the workspace,
    /// `{"kind": "role", "role": "rol_…"}`, a model, or a project it can see,
    /// `{"kind": "project", "project": "prj_…"}`.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<crate::mention::TurnMention>,
    /// The thread it is started from: the thread sending it, when a thread
    /// sends it.
    #[serde(default)]
    pub from_thread: Option<ThreadId>,
}

/// A question for another thread of the workspace, from the thread asking.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadAskPeer {
    /// The thread asked.
    pub thread: ThreadId,
    pub text: String,
    /// The asking turn waits for the answer, up to `wait` ms.
    #[serde(default, deserialize_with = "null_as_default")]
    pub blocking: bool,
    /// Milliseconds a blocking question waits; left out, until it is
    /// answered, comes back, or the turn ends.
    #[serde(default)]
    pub wait: Option<Millis>,
}

/// The asked thread's answer to a peer question.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadAnswerPeer {
    /// ID of the peer question you were asked (copy the bare ULID from the
    /// ask; not a thread ID or the question text).
    pub question: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadRespond {
    pub thread: ThreadId,
    /// The request from the agent that is being answered.
    pub request: String,
    #[serde(default)]
    pub response: Value,
    /// The hub's whole record of each file the asker is handed with this
    /// answer: those parts of its ask answered before uploaded. Filled by
    /// the hub, never by its caller (whatever a caller sends is dropped);
    /// the ask keeps only what shows each file ([`crate::StoredFile`]), so
    /// this is how the asker gets where each is kept.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub kept_files: Vec<crate::assistant::AttachmentMeta>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadRename {
    pub thread: ThreadId,
    pub title: String,
}

pub(super) fn on() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadLink {
    pub thread: ThreadId,
    pub outcome: OutcomeId,
    /// False removes the link.
    #[serde(default = "on", deserialize_with = "null_as_on")]
    pub on: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadMove {
    pub thread: ThreadId,
    /// Left out, the thread moves outside any project.
    #[serde(default)]
    pub project: Option<ProjectId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadHandoff {
    pub thread: ThreadId,
    #[serde(default)]
    pub model: Option<String>,
    /// Named alone, the thread's model goes on in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
    // OpenCode or Pi's source: `account`, `pill_router` or `api:<provider>` (kept out of the schema: tool budgets).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Effort from now (empty: inherit). Left out with a new model: kept where
    /// that model offers it, else cleared.
    ///
    /// The effort its turns ask from now: one of its model's efforts, or
    /// empty to clear the thread's own, so it goes back to inheriting (its
    /// role's, the Assistant's or the workspace default model's, else the
    /// model's own default). Left out with a new model: its own kept where
    /// that model offers it, else cleared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The speed (service tier) it goes on at; empty clears it.
    ///
    /// Cleared: `standard` on a model it chose, else the speed whoever owns
    /// its model set. Left out with a new model: cleared, as a speed goes
    /// with the model it was picked for; with another harness for the same
    /// model: kept only where that harness can send it
    /// ([`crate::api::harness_takes_speed`]). Named, refused where its harness
    /// cannot. A member's alone to pick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
    #[serde(default)]
    pub place: Option<PlaceId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadRestore {
    pub thread: ThreadId,
    /// A point a turn's changes can be restored to.
    pub point: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadPinPlace {
    pub thread: ThreadId,
    /// Left out, the pin is removed.
    #[serde(default)]
    pub place: Option<PlaceId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadPin {
    pub thread: ThreadId,
    #[serde(default = "on", deserialize_with = "null_as_on")]
    pub on: bool,
}

/// `thread.set_auto_settle`: whether the workspace's auto-settle may settle
/// this thread when it goes quiet. `false` is the member's `Don't auto
/// settle`; `true` lets it settle again, from a fresh window.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadSetAutoSettle {
    pub thread: ThreadId,
    pub auto_settle: bool,
}

/// `thread.set_prompt_cache_ttl`: a thread's own prompt cache lifetime on
/// Claude Code, over its role's. Null: back to its role's, else the CLI's
/// own choice.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadSetPromptCacheTtl {
    pub thread: ThreadId,
    /// `5m` or `1h`; null clears it. Always said: left out is refused.
    #[serde(deserialize_with = "explicit_ttl")]
    #[schemars(required)]
    pub prompt_cache_ttl: Option<crate::rows::PromptCacheTtl>,
}

fn explicit_ttl<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Option<crate::rows::PromptCacheTtl>, D::Error> {
    Option::<crate::rows::PromptCacheTtl>::deserialize(de)
}

/// Threads in a new order, first first: a project's discussions, or with
/// no project the member's own Home threads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadReorder {
    /// The project whose discussions these are. Left out: Home threads,
    /// ones in no project.
    #[serde(default)]
    pub project: Option<ProjectId>,
    pub order: Vec<ThreadId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadSnooze {
    pub thread: ThreadId,
    /// Left out, the snooze ends.
    #[serde(default)]
    pub until: Option<Millis>,
}

/// How a thread waits on its helpers: woken as each ends or once all have,
/// parked with no end, and which helpers it waits on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadWaitHelpers {
    /// Left out by a thread: itself.
    #[serde(default)]
    pub thread: Option<ThreadId>,
    /// Left out: `each`.
    #[serde(default)]
    pub mode: Option<HelperWaitMode>,
    /// Parked, never settled or archived as idle, woken as any helper of its
    /// own ends, until `clear: true` or `indefinite: false`.
    #[serde(default)]
    pub indefinite: Option<bool>,
    /// Its helpers or the threads it started to wait on; one already done is reported at once.
    #[serde(default, deserialize_with = "null_as_default")]
    pub helpers: Vec<ThreadId>,
    /// Clear the indefinite wait (and the mode, back to `each`, unless
    /// `mode` is given); running helpers are not stopped.
    #[serde(default, deserialize_with = "null_as_default")]
    pub clear: bool,
    /// Also wake at once when an ask holds one up, or one is stuck or fails.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub wake_on_blocked: bool,
    /// Wake after this many ms with where each stands, if not all settled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<Millis>,
}

/// The longest `thread.wait_helpers` `timeout_ms`: seven days.
pub const HELPER_WAIT_TIMEOUT_MOST_MS: Millis = 7 * 24 * 3_600_000;

/// What the hub observed of delegated work (`hub.delegation`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Delegation {
    pub note: DelegationNote,
}

/// One thing the hub observed of delegated work ([`Delegation`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DelegationNote {
    /// A thread's turn settled: what it verifiably left behind, kept on
    /// its row for the report its waiting parent is told.
    Settled { thread: ThreadId, turn: TurnId, facts: crate::rows::SettlementFacts },
    /// A thread a parent waits on is blocked (an ask it raised): a parent
    /// that asked to be woken so (`wake_on_blocked`) is woken now.
    Blocked { thread: ThreadId, why: String },
    /// A parent's wait on its threads ran past its `timeout_ms`: it is
    /// woken with where each still stands.
    WaitTimedOut { thread: ThreadId },
}

/// A member edits a message he sent. The thread runs again from it as a new
/// version: the old version's transcript stays, under that version.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadEdit {
    pub thread: ThreadId,
    /// The transcript piece of the member's message.
    pub message: u64,
    /// The new words.
    pub text: String,
    /// The version the message is in, the one shown when it was edited.
    /// Left out: the newest.
    #[serde(default)]
    pub version: Option<u32>,
}

/// A thread rewound to a message: the conversation from that message on is
/// set aside (kept whole, under the version it was in) and the thread goes
/// on from just before it, as a new version whose first turn starts its
/// harness afresh with only what came before. With `restore_files`, the
/// files its turns touched since go back as they were just before that
/// message, from the checkpoints its folder's git checkout kept; refused
/// where someone else changed one since, unless `confirm_conflicts`. A
/// folder in no git checkout, or a thread with none, rewinds the
/// conversation alone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadRewind {
    pub thread: ThreadId,
    /// The transcript piece of the member's message rewound to: it and all
    /// after it are set aside, and its words are given back to say again.
    pub message_seq: u64,
    /// Put back the files the thread's turns touched from that message on.
    #[serde(default, deserialize_with = "null_as_default")]
    pub restore_files: bool,
    /// Put them back even where someone else changed them since.
    #[serde(default, deserialize_with = "null_as_default")]
    pub confirm_conflicts: bool,
    /// The version the message is in, the one shown. Left out: the newest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    /// What the node did to the files, before the record was told: the
    /// hub's, never a caller's (the hub writes over one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub files: Option<RewoundFiles>,
    /// The files the message carried, given back with its words: the
    /// hub's, read from the transcript, never a caller's.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub message_files: Vec<crate::transcript::MessageFile>,
    /// When the hub began holding the thread for the rewind: what was
    /// queued before it is the conversation set aside, what came after is
    /// kept. The hub's, never a caller's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub held_at: Option<Millis>,
}

/// What a rewind did to a thread's files, as its node said.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RewoundFiles {
    /// The folder is a git checkout with checkpoints of that turn.
    #[serde(default, deserialize_with = "null_as_default")]
    pub has_git_checkpoints: bool,
    /// The paths put back.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub restored: Vec<String>,
    /// How many of the turns set aside had checkpoints, and how many had
    /// none (their files are not put back): what a client warns of.
    #[serde(default, deserialize_with = "null_as_default")]
    pub checkpoint_turns: u32,
    #[serde(default, deserialize_with = "null_as_default")]
    pub turns_without_checkpoints: u32,
    /// The ref of the snapshot taken before anything was put back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub safety_ref: Option<String>,
}

/// A member forks a thread: a new thread of its own, in the same project
/// (or outside any) with the same role, model and place, that begins with a
/// copy of the conversation the source shows, up to a piece or whole. The
/// source is left as it is; a settled one may be forked too. Nothing the
/// source holds or waits on (its claims, asks, queued messages, pins, rank,
/// outcomes, versions) comes with it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadFork {
    /// The thread forked from.
    pub thread: ThreadId,
    /// The last transcript piece the fork keeps, inclusive: a member's
    /// message or the end of an agent's turn. Left out: everything the
    /// source shows that is written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upto: Option<u64>,
    /// The version of an edited thread forked from, the one shown. Left
    /// out: the newest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    /// The fork's title. Left out: the source's, marked as a fork.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The new thread's id: the hub's, chosen before it copies the
    /// conversation into it, never a caller's (the hub writes over one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<ThreadId>,
    /// What the hub copied into it, as its row shows it before its first
    /// turn: the hub's, never a caller's (the hub writes over one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub copied: Option<ForkCopied>,
}

/// What the hub copied into a fork: the source's version, and the end of
/// the conversation as its thread's row shows it (`Thread::last_seq`,
/// `last_line`, `last_at`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ForkCopied {
    /// The version of the source copied: the one `version` named, or the
    /// newest when the copy was made.
    pub version: u32,
    /// The last piece copied.
    pub last_seq: u64,
    /// The words the copy ends on, as a thread's last line reads.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub last_line: String,
    /// When the copy's last turn was written, in ms since the epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_at: Option<Millis>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct QueuedEdit {
    pub thread: ThreadId,
    pub message: String,
    pub text: String,
    /// The tags it carries from now, as `thread.send` takes them. Left
    /// out, it keeps those it had.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mentions: Option<Vec<crate::mention::TurnMention>>,
    /// Target harness, model and effort for this queued turn: set, `null` or `{}` to clear (only by a caller that may choose one), or omit to keep.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::routine_script::set_or_clear")]
    pub execution_target: Option<Option<crate::rows::ExecutionTarget>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct QueuedMove {
    pub thread: ThreadId,
    pub message: String,
    /// The place in line it moves to, counted from zero.
    pub to: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct QueuedOne {
    pub thread: ThreadId,
    pub message: String,
}

/// Several queued messages cancelled at once: those `messages` names, those
/// queued by `before_at`, or, given both, those that are both. One of the two
/// is needed, so a queue is never emptied by a call that names nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct QueuedClear {
    pub thread: ThreadId,
    /// Their ids (`thread_queued_list`). One no longer queued is passed over.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub messages: Vec<String>,
    /// Those queued at or before this time (epoch ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_at: Option<Millis>,
    /// Why, in a line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// A thread's integration setup step the hub ran at once, as the member,
/// on his direct instruction its turn carried (`way_in`): the record keeps
/// its `setting.changed` line, as for any setting applied so.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DirectedStep {
    pub thread: ThreadId,
    /// The step's command, by its name.
    pub command: String,
    /// The member's direct instruction it ran on.
    pub directed: DirectAuth,
}

/// Messages sent into a thread's turn that did not reach it, kept in its
/// queue as one message so they are never lost: a hub that restarts finds
/// them there, and the thread's next turn takes them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SteerFolded {
    pub thread: ThreadId,
    pub text: String,
    /// Who sent them: a member (the turn then waits for a person), or the
    /// hub for what it, a routine or another thread sent.
    pub by: Actor,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<crate::mention::TurnMention>,
    /// The message the thread's running turn took, when it is still first
    /// in the queue: what is folded goes behind it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// The channel they came in on, by the channel's name, when a line
    /// brought them in: the folded message is told and answered as one
    /// from there ([`QueuedMessage::via`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
    /// The provider's id of the newest of them on that channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_id: Option<String>,
    /// Who sent them on that channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_from: Option<ChannelAddress>,
    /// The group they came in on there, by the provider's key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_group: Option<String>,
    /// What came in on that channel: a message, or a reaction or an edit.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "crate::assistant::InboundEvent::is_message")]
    pub via_event: crate::assistant::InboundEvent,
    /// The files they came with, as stored: routed by the model of the
    /// turn that takes them, never baked into `text`.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<crate::assistant::AttachmentMeta>,
    /// A message the hub puts back that was at the head of the queue when
    /// its turn took it: it goes first, ahead of everything that waits
    /// (everything came after it), whatever `after` says.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub front: bool,
    /// It failed before the harness could answer it: it waits under an id
    /// of its own (`failed-`), and nothing that comes later joins it.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
    /// The provider's id of the message it answers there, for a single
    /// message ([`crate::QueuedMessage::via_reply_to`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_reply_to: Option<String>,
    /// A preview of what that message said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_reply_to_text: Option<String>,
    /// Each message of several folded into it apart, oldest first
    /// ([`crate::QueuedMessage::via_parts`]).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub via_parts: Vec<crate::ChannelMessagePart>,
    /// The name the line showed for who sent them
    /// ([`crate::QueuedMessage::via_from_name`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_from_name: Option<String>,
    /// Whether nothing proves who sent them
    /// ([`crate::QueuedMessage::via_unproven`]).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub via_unproven: bool,
    /// The routine whose run they are, as the hub kept it from when they
    /// were steered or queued (invariant 9): the folded message keeps that
    /// mark ([`crate::QueuedMessage::from_routine`]) whoever is said to
    /// have sent them, and whatever turn the thread runs by now. Left out,
    /// the record works it out as before (the sender's, or for the hub's,
    /// the turn's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_routine: Option<crate::RoutineId>,
    /// The workspace routine that held the sender of any of them as it was
    /// sent ([`crate::QueuedMessage::sender_hold`]), kept whoever is said to
    /// have sent them all. None from an older hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender_hold: Option<crate::RoutineId>,
    /// Whether any of them was sent with the hub's local key alone while a
    /// device was paired ([`crate::QueuedMessage::local_key`]).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub local_key: bool,
    /// Whether `thread.send_attached` wrote them all
    /// ([`crate::QueuedMessage::attached`]): `Some(true)` only when every
    /// steer folded was; None from an older hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attached: Option<bool>,
    /// It only tells that a released message's file has been opened
    /// ([`crate::QueuedMessage::opened_file`]): put back, it still does.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub opened_file: bool,
    /// The messages a turn took with it as it started
    /// ([`crate::QueuedMessage::coalesced_ids`]), for one put back.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub coalesced_ids: Vec<String>,
    /// Who sent those it holds ([`crate::QueuedMessage::coalesced_from`]),
    /// for one put back: several senders' words stay said as several's.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub coalesced_from: Vec<Actor>,
    /// When another thread sent it (the first of several), which its turn is
    /// told whenever it is taken. None from an older hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_at: Option<Millis>,
    /// The transcript shows it already, written by the turn it is put back
    /// from ([`crate::QueuedMessage::in_transcript`]). False from an older
    /// hub.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub in_transcript: bool,
}

impl SteerFolded {
    /// Steers folded with no channel of their own: what the hub, a routine,
    /// another thread or the member in the app sent.
    pub fn plain(thread: ThreadId, text: String, by: Actor, mentions: Vec<crate::mention::TurnMention>, after: Option<String>) -> SteerFolded {
        SteerFolded {
            thread,
            text,
            by,
            mentions,
            after,
            via: None,
            via_id: None,
            via_from: None,
            via_group: None,
            via_event: Default::default(),
            attachments: Vec::new(),
            front: false,
            failed: false,
            via_reply_to: None,
            via_reply_to_text: None,
            via_parts: Vec::new(),
            via_unproven: false,
            via_from_name: None,
            from_routine: None,
            local_key: false,
            attached: None,
            opened_file: false,
            coalesced_ids: Vec::new(),
            coalesced_from: Vec::new(),
            sent_at: None,
            sender_hold: None,
            in_transcript: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadSeen {
    pub thread: ThreadId,
    /// The revision the member has seen the thread at.
    pub rev: Revision,
}

// --------------------------------------------------------------------- wake

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WakeSet {
    #[serde(default)]
    pub id: Option<WakeId>,
    pub target: WakeTarget,
    /// When it fires, in epoch milliseconds.
    #[serde(default)]
    pub due_at: Option<Millis>,
    /// The name of an event that fires it.
    #[serde(default)]
    pub event: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnWake {
    pub wake: WakeId,
}

// ------------------------------------------------------------------ routine

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RoutineCreate {
    #[serde(default)]
    pub id: Option<RoutineId>,
    pub scope: Scope,
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub note: String,
    #[serde(default)]
    pub reads: Option<Reads>,
    pub when: RoutineWhen,
    pub does: RoutineDoes,
    #[serde(default, deserialize_with = "null_as_default")]
    pub settings: RoutineSettings,
    // Gate-first: a routine that polls or watches on a schedule puts its
    // check in a zero-LLM `gate`, so a poll that finds nothing wakes no one
    // and spends no tokens. The gate exits non-zero on any API, auth or
    // runtime error (a loud, failed run; never an empty stdout), prints
    // nothing (or `{"skip": true}`; exit 1 in `exit_code` mode) only when
    // there is genuinely nothing new, and never advances a cursor itself:
    // the run that handles the work does. (`routine_script::RoutineGate`;
    // its doc comment's first paragraph is what a model reads, held short
    // for `hub/tests/tool_budgets.rs`.)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate: Option<crate::routine_script::RoutineGate>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RoutineUpdate {
    pub routine: RoutineId,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub reads: Option<Reads>,
    #[serde(default)]
    pub when: Option<RoutineWhen>,
    #[serde(default)]
    pub does: Option<RoutineDoes>,
    #[serde(default)]
    pub settings: Option<RoutineSettings>,
    /// Set, `null` to clear, or left out.
    // A change to any program it runs (watcher, gate or script) a thread
    // applies only on the member's direct word (`setting::by_thread`): else
    // the member is asked.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::routine_script::set_or_clear")]
    pub gate: Option<Option<crate::routine_script::RoutineGate>>,
}

/// The hub says something sets off a routine that runs on events: a record
/// event an `on` routine names, or a line its watcher printed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RoutineTriggerEvent {
    pub routine: RoutineId,
    /// The event's name; for a watcher, `watch`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub event: String,
    /// What it carries, cut to 64 KiB at a character boundary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<String>,
    /// The record event, by its place in the history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<u64>,
    /// The event came from a routine's run: it never sets off a routine
    /// (invariant 9).
    #[serde(default, deserialize_with = "null_as_default")]
    pub origin_is_routine: bool,
    /// The event's parts an `on` routine's filter matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_kind: Option<String>,
}

/// A run's gate ended, read by `evaluate_gate_result` where it ran.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RoutineGateFinished {
    pub run: RunId,
    pub evaluation: crate::routine_script::GateEvaluation,
    /// How long it ran.
    #[serde(default, deserialize_with = "null_as_default")]
    pub gate_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
    /// True when the stage could not complete because of node/hub infrastructure
    /// (updating, offline, disconnected, restarted, or unresponsive node) rather
    /// than a routine script/config fault: the run still records `failed` with its
    /// diagnostic error, but does not increment `row.failures`, consume `runs`/
    /// `since_on`, wake `on_error`, or auto-disable the routine.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub infra: bool,
}

/// A run's script ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RoutineScriptFinished {
    pub run: RunId,
    /// None: a signal ended it.
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub timed_out: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub duration_ms: u64,
    /// One line it said of itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// What it said when it failed (its stderr's tail).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
    /// As [`RoutineGateFinished::infra`].
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub infra: bool,
}

/// How a routine's watcher stands, as the node supervising it says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RoutineWatchStateChanged {
    pub routine: RoutineId,
    pub report: crate::routine_script::RoutineWatchReport,
}

/// A connection removed, and what becomes of the routines that read
/// through it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ConnectionRemove {
    pub connection: ConnectionId,
    /// Needed while routines read through it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub then: Option<RemoveThen>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RemoveThen {
    /// Remove the routines that read through it.
    Purge,
    /// Keep them, off.
    Keep,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnRoutine {
    pub routine: RoutineId,
}

/// The hub starts a routine's run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RunStart {
    #[serde(default)]
    pub id: Option<RunId>,
    pub routine: RoutineId,
    /// Asked for by `routine.run_now`, not due.
    #[serde(default, deserialize_with = "null_as_default")]
    pub asked: bool,
    /// The event that set it off, for a routine `on` an event: its place in
    /// the history.
    #[serde(default)]
    pub cause: Option<u64>,
}

/// A run ended: `ok` or `failed`. A test run's result is `test` whatever is
/// given.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RunEnd {
    pub run: RunId,
    pub result: RunResult,
    #[serde(default, deserialize_with = "null_as_default")]
    pub counts: RunCounts,
    /// One line.
    #[serde(default, deserialize_with = "null_as_default")]
    pub summary: String,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub items: Vec<ItemId>,
    /// Where it stopped reading. Kept only from a run that is not a test.
    #[serde(default)]
    pub position: Option<String>,
}

/// A slot a routine could not run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RunMissed {
    pub routine: RoutineId,
    pub why: String,
}

/// What the hub found of a connection (its reader, CLI or MCP server), at a
/// version. The record keeps when it was checked and, unless `ok`, why.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ConnectionChecked {
    pub connection: ConnectionId,
    pub version: u32,
    pub state: ConnectionState,
    #[serde(default)]
    pub reason: Option<String>,
}

/// How a Git account was found: its CLI signed in on its node, or its
/// secret good.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GitAccountChecked {
    pub git_account: GitAccountId,
    pub state: GitAccountState,
    #[serde(default)]
    pub reason: Option<String>,
}

/// A pull request as the forge has it now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PrChecked {
    pub pr_link: PrLinkId,
    pub state: PrState,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    /// Whether its head branch is in another repository than the one it
    /// merges into (a fork's pull request); none when the forge did not say.
    #[serde(default)]
    pub fork: Option<bool>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub checks: Vec<PrCheck>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub reviews: Vec<PrReview>,
}
