//! The rows of resources, places, the queue, jobs, pages and notes.

use super::*;

// ------------------------------------------------- resource, place, queue

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Stock {
    pub amount: i64,
    pub unit: String,
    /// The line below which it is low.
    #[serde(default)]
    pub low: Option<i64>,
}

/// What can wait in the queue, or hold a resource: a thread or a job.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Runner {
    Thread { thread: ThreadId },
    Job { job: JobId },
}

impl Runner {
    /// A stable text form, used as a key.
    pub fn key(&self) -> String {
        match self {
            Runner::Thread { thread } => format!("thread:{thread}"),
            Runner::Job { job } => format!("job:{job}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ResourceHolder {
    pub by: Runner,
    pub since: Millis,
    #[serde(default)]
    pub lease_until: Option<Millis>,
}

/// Something only so many threads may hold at once.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Resource {
    pub id: ResourceId,
    pub name: String,
    pub at_once: u32,
    #[serde(default)]
    pub stock: Option<Stock>,
    #[serde(default)]
    pub holders: Vec<ResourceHolder>,
    /// Who may take it or wait on it. A resource from before reaches had
    /// none and reads as everywhere: every open project and every thread
    /// outside projects, never a sealed compartment's work.
    #[serde(default)]
    pub reach: Reach,
    pub rev: Revision,
    pub created_rev: Revision,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Where {
    Here,
    Vm,
    Away,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "then", rename_all = "snake_case")]
pub enum WhenFull {
    /// Work for a full place waits in the queue for it.
    Queue,
    /// It goes to the next place that has room.
    Next,
    /// It waits in the queue this long, then goes to the next.
    QueueThenNext { minutes: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlaceState {
    On,
    Off,
}

/// What a place is for: the hub runs the system; nodes run threads and their jobs (or an
/// enabled cloud sandbox does). There is no separate job server.
///
/// What a place is for: the hub runs the system, nodes run threads and
/// their jobs. There is no separate job server: jobs run on the node that
/// runs the work, or on an enabled cloud sandbox (built in or a custom
/// sandbox plugin).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlaceKind {
    /// The workspace's own server, where the hub runs. There is one at
    /// most, and it never runs a thread: the machine it is on runs them as
    /// a node of its own.
    Hub,
    /// A computer or a sandbox that runs threads, and jobs too.
    // An older record's retired kind reads as a node (see `Deserialize`
    // below); kept out of the doc so no schema names it.
    #[default]
    Node,
}

// Read by hand rather than with a serde alias, so an older record's
// `job_server` reads as a node while the schema (and so every command and
// tool made from it) names only `hub` and `node`.
impl<'de> Deserialize<'de> for PlaceKind {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<PlaceKind, D::Error> {
        let kind = String::deserialize(deserializer)?;
        match kind.as_str() {
            "hub" => Ok(PlaceKind::Hub),
            "node" | "job_server" => Ok(PlaceKind::Node),
            other => Err(serde::de::Error::unknown_variant(other, &["hub", "node"])),
        }
    }
}

impl PlaceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PlaceKind::Hub => "hub",
            PlaceKind::Node => "node",
        }
    }

    /// Whether a thread may run there: only at a node. The hub runs the
    /// system and never a thread.
    pub fn takes_threads(self) -> bool {
        self == PlaceKind::Node
    }

    /// Why a thread may not run at a place of this kind, in words.
    pub fn takes_no_threads(self) -> &'static str {
        match self {
            PlaceKind::Hub => "is the hub: it runs the system, never a thread; run threads on a node",
            PlaceKind::Node => "is a node: it takes threads",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Place {
    pub id: PlaceId,
    /// The provider's name. Empty for a machine that needs none.
    #[serde(default)]
    pub provider: String,
    pub name: String,
    /// Hub or node. Left out, a node.
    #[serde(default)]
    pub kind: PlaceKind,
    #[serde(rename = "where")]
    pub location: Where,
    pub at_once: u32,
    pub when_full: WhenFull,
    pub state: PlaceState,
    /// How long an idle thread is kept warm there before it is put to
    /// sleep. Empty: the place's own way.
    #[serde(default)]
    pub keeps_idle: Option<Millis>,
    /// How a harness there is updated.
    #[serde(default)]
    pub updates: Updates,
    /// The skills every harness at this node is given.
    #[serde(default)]
    pub skills: Vec<NodeSkill>,
    /// The MCP servers every harness at this node is given.
    #[serde(default)]
    pub mcp_servers: Vec<McpServer>,
    /// The paired node that runs this place's threads, where there is one:
    /// the hub's own machine names its node here, so the machine is one
    /// place and not a place and a node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
    /// The provider's region it runs in (`fra1`), where it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// Whose threads it runs. New: everywhere.
    #[serde(default)]
    pub reach: Reach,
    /// Made by the hub for a paired machine, not by a member: only such a
    /// place is dropped when its machine turns out to be no machine of its
    /// own, is revoked, or is the hub's own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto_node: bool,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// How a harness at a place is updated to the version the
/// workspace wants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Updates {
    /// It updates by itself.
    Itself,
    /// A member is asked first.
    #[default]
    AskFirst,
    /// It is never updated from here.
    Never,
}

/// An installed provider plugin, keyed by its name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Provider {
    pub name: String,
    /// A plugin installed, or a decisions provider added by its address.
    #[serde(default)]
    pub kind: ProviderKind,
    #[serde(default)]
    pub settings: Value,
    /// For a decisions provider: where it is reached (`{base_url}/decisions`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub base_url: String,
    /// For a decisions provider: the name of its key in the hub's store,
    /// from the secret form. Never the value.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key_ref: String,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// What a provider is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    /// A provider plugin.
    #[default]
    Plugin,
    /// Speaks OpenRouter's decisions standard: `POST {base_url}/decisions` with `{model, state,
    /// questions}`, answered with probabilities per question or choice.
    ///
    /// Speaks OpenRouter's decisions standard: `POST {base_url}/decisions`
    /// with `{model, state, questions}`, answered with a probability per
    /// yes/no question or a choice with its probabilities.
    Decisions,
}

/// Something waiting for room. Its position is derived, never stored.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct QueueEntry {
    pub who: Runner,
    pub waits_for: Capacity,
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// The rank of its outcome: set when it entered, and kept up to date
    /// when its project's outcomes are put in another order.
    #[serde(default)]
    pub outcome_rank: Option<Rank>,
    /// For a Hive thread: what woke it. `1` for project maintenance (what
    /// the hub told it of its plan: work filed, closed, stuck, reopened,
    /// leases that lapsed), `2` for another agent calling on it (a
    /// question, a message from a thread). Within a project, `1` goes
    /// before `2`; anything else counts as `1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<u8>,
    pub entered_at: Millis,
    /// A person is waiting on it, so it goes first.
    #[serde(default)]
    pub person_waiting: bool,
    /// Set when someone said to run it next.
    #[serde(default)]
    pub run_next: Option<Millis>,
    /// For a resource: how long the lease is once it gets room.
    #[serde(default)]
    pub lease: Option<Millis>,
    /// For a thread: the turn that waits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<TurnId>,
    /// A parent coming back from its helper: started work goes ahead of
    /// new work.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resuming: bool,
    /// Why it waits, in words, as the hub last weighed it: what has no
    /// room, or what holds it back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// What holds it back while there may be room: its project, paused or
    /// stopped with it not kept, or the hub, paused or off. None while it
    /// waits only for room.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<QueueHold>,
    /// Someone moved it to wait for just this (`queue.move`): a place it
    /// waits for keeps it, even one whose work goes to the next when full.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub moved: bool,
    /// For a turn let in already whose machine is away, with every other it
    /// may run at full (`hub.turn_stranded`): those places, each on a
    /// machine that is up. Its thread is running, not queued: the entry
    /// keeps its order in the queue, and the first of them with room takes
    /// it. Empty for anything else that waits.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stranded: Vec<PlaceId>,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// What holds a queued turn back, whatever it waits for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum QueueHold {
    /// Its project is paused or stopped, and it is not kept.
    Project { project: ProjectId, state: ProjectState },
    /// The hub is paused or off: nothing runs.
    Hub { state: crate::places::HubState },
}

// ----------------------------------------------------- job, page and note

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Running,
    Done,
    Failed,
    Stopped,
}

impl JobState {
    /// Done, failed or stopped: nothing more happens to it.
    pub fn ended(&self) -> bool {
        matches!(self, JobState::Done | JobState::Failed | JobState::Stopped)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Produced {
    pub path: String,
    /// So the thing tested can be shown to be the thing delivered.
    pub hash: String,
}

/// Whose word lets a sandbox job take its folder off a machine
/// ([`Job::folder_out`]), settled as the job is started: the hub weighs the
/// folders those threads are allowed again right before it is packed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FolderOut {
    /// The folder as it was then: the one the job names, else the one its
    /// thread worked in.
    pub folder: String,
    /// The thread that asked for the job, whose allowed folders count beside
    /// those of the job's own thread. None: a member let the folder out
    /// himself, starting the job or saying yes to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asker: Option<ThreadId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Job {
    pub id: JobId,
    pub thread: ThreadId,
    pub command: String,
    #[serde(default)]
    pub place: Option<PlaceId>,
    /// It runs in a sandbox provider's sandbox, not on the thread's
    /// machine, as it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<crate::sandbox_jobs::JobSandbox>,
    /// A remote command: the machine it runs on, another than its
    /// thread's own (`job.start` with `node`; a `place` never moves a job,
    /// #38916). None: on its thread's own machine, as it always did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
    /// The folder it runs in, as asked (absolute or under `~`). None: its
    /// thread's own folder, or for a remote command its machine's home.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Whose word lets a sandbox job take its folder off a machine. None:
    /// it sends none, or an older hub wrote the row. Never told a thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_out: Option<FolderOut>,
    /// The folder a sandbox job's `pull` lands in, as the job was started
    /// (the one it names, else the one its thread worked in), where a member
    /// himself let it land there, starting the job or saying yes to it: the
    /// hub weighs it right before anything is written there. None: it brings
    /// nothing back, only the folders its thread is allowed count, or an
    /// older hub wrote the row. Never told a thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_in: Option<String>,
    /// The provider a sandbox job runs on and why it went there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<crate::sandbox_jobs::JobPlacement>,
    /// When a sandbox job not started yet was last said to run next
    /// (`queue.run_next`), as [`QueueEntry::run_next`] says it of a queue
    /// entry: the hub's scheduler, which has its line, serves it first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_next: Option<Millis>,
    /// The kept secrets the hub gives it as environment variables: each
    /// variable's name to the secret's name, never a value.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub secrets: BTreeMap<String, String>,
    /// The approved ask its vaulted logins are given on, as its caller named
    /// it. None: a blanket grant, or it is given none. Never told a thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_ask: Option<AskId>,
    pub state: JobState,
    #[serde(default)]
    pub exit_code: Option<i32>,
    /// Why it failed or stopped, in words.
    #[serde(default)]
    pub log: Option<String>,
    #[serde(default)]
    pub produced: Vec<Produced>,
    /// Who started it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Actor>,
    /// Made with the hub's local key alone while a device was paired, or by
    /// a thread whose turns go back to it ([`Thread::local_key`]): the
    /// thread told of its end is one too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local_key: bool,
    /// When it was asked for, started and ended.
    #[serde(default)]
    pub at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<Millis>,
    /// The routine whose run it is (invariant 9): started on a routine's
    /// run's doing, or on a yes to an ask such a run raised (or that Hive
    /// gave on a routine's turn). Kept on the row, so the job stays that
    /// run's whoever started it and once its `job.asked` is pruned. None
    /// for a person's job, and on a row an older hub wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_routine: Option<RoutineId>,
    /// The member's direct instruction the turn that started it carried:
    /// told back, with its end, to the thread that end wakes alone
    /// ([`Job::notify_thread`]), so to none where it wakes nobody. Kept all
    /// the same then: it is what lets the job go with high priority.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directed_by: Option<DirectAuth>,
    /// Its thread is woken once when it ends (`job.start`'s
    /// `notify_on_end`): on by default for a thread's job and one started
    /// on a yes. False on a row an older hub wrote.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notify_on_end: bool,
    /// The thread its end wakes: the one that asked for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notify_thread: Option<ThreadId>,
    /// How many bytes it printed in all, once it ended.
    #[serde(default, skip_serializing_if = "is_zero_bytes")]
    pub output_bytes: u64,
    /// On a failure: the last of what it printed, redacted, at most
    /// [`JOB_ENDED_TAIL_BYTES`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tail: Option<String>,
    /// The threads told of its end already (woken, or that read its output
    /// once it ended): each is told once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notified_threads: Vec<ThreadId>,
    /// The thread its end would wake (`notify_thread`) stopped it itself
    /// while it ran. An end that is that stop (`Stopped`) never wakes it on
    /// its own and does not count it told: a wake it set on the job itself
    /// (`job.ended:<job>`, or a bare `job.ended`) still tells it. An end
    /// that came first (`Done`, `Failed`) wakes it as any end does. A flag,
    /// not the thread: only that thread is ever marked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub self_stopped: bool,
    /// Who stopped it (`job_stop` or `queue_cancel`): recorded as the stop is
    /// asked of a queued job (its end) or a running one (the first stopper
    /// stays, so it shows while the job still runs), and kept when it ends
    /// `Stopped`, beside the hub's own reason when that says more than
    /// "Stopped". Cleared if `Done` or `Failed` arrived before the stop
    /// reached the job. None when no stop was asked, or on a row an older
    /// hub wrote. Told a reader only when it sees that thread or routine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_by: Option<Actor>,
    /// The routine whose run the stop was (invariant 9), settled as the
    /// stop is asked, beside `stopped_by`: the record's `routine_mark` of
    /// the stopper then (a routine itself, or an agent on a routine's turn
    /// or in a thread a routine opened). So its `Stopped` end, which the
    /// hub writes later, never sets off a routine, whatever turn the
    /// stopper is on by then. Cleared with `stopped_by`. None for a
    /// person's stop, when no stop was asked, and on a row an older hub
    /// wrote (whose stop goes by the stopper's lasting lineage instead).
    /// Told a reader only when it sees that routine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_by_routine: Option<RoutineId>,
    /// The sandbox it made and kept (`sandbox.keep`), once made: the job's
    /// thread, its project's Hive, or the thread that took over the item
    /// the job's thread held when it started it (`pill_record::keeper_reached`)
    /// previews it, runs in it again and destroys it. None for any other job, and on a row an older hub wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_id: Option<String>,
    /// The sandbox it kept is destroyed (`sandbox_destroy`, or the hub's
    /// clean-up when it restarted while the job ran): never run in or
    /// previewed again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sandbox_destroyed: bool,
    /// Since when the hub is destroying the sandbox it kept
    /// (`hub.sandbox_destroying`), set before the provider is asked and
    /// cleared once the sandbox is said destroyed or the provider refused:
    /// while it holds ([`Job::sandbox_destroying_at`]), no job is started
    /// in that sandbox, nor is it previewed. One a hub that stopped
    /// mid-destroy left lapses after [`SANDBOX_DESTROYING_HOLD_MS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_destroying: Option<Millis>,
    /// The hub itself started it, to make the sandbox of a screen
    /// (`sandbox_screen_start`, [`crate::Shown::ForScreen`]): the member was
    /// not asked before it was kept, as the hub destroys it with its screen.
    /// So it is never kept past that screen, and one no screen has is
    /// destroyed. The hub's own word: no command says it, and a job of the
    /// same words is not one.
    #[serde(default, skip_serializing_if = "is_false")]
    pub for_screen: bool,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// How long a mark that the hub is destroying a job's kept sandbox
/// ([`Job::sandbox_destroying`]) holds: well past any provider's destroy
/// call, so one a hub that stopped mid-destroy left never holds the
/// sandbox from its owner for long.
pub const SANDBOX_DESTROYING_HOLD_MS: Millis = 10 * 60 * 1_000;

impl Job {
    /// Whether this job made and kept the sandbox `sandbox` on `provider`,
    /// destroyed since or not: its owner's to destroy (again, harmlessly).
    pub fn kept_sandbox(&self, provider: &crate::ids::SandboxProviderId, sandbox: &str) -> bool {
        self.sandbox_id.as_deref() == Some(sandbox) && self.sandbox.as_ref().is_some_and(|s| s.keep && s.sandbox.is_none()) && self.placement.as_ref().is_some_and(|p| &p.provider == provider)
    }

    /// As [`Job::kept_sandbox`], and not destroyed: the sandbox its owner
    /// may preview or run a job in again (`sandbox: <id>`).
    pub fn keeps_sandbox(&self, provider: &crate::ids::SandboxProviderId, sandbox: &str) -> bool {
        !self.sandbox_destroyed && self.kept_sandbox(provider, sandbox)
    }

    /// When the provider ends the sandbox this job keeps, by the time to
    /// live it asked for (`ttl_s`), counted from when the job started (the
    /// sandbox is made then), else from when it was asked. None: it keeps
    /// none, or keeps one with no time to live.
    pub fn sandbox_expires_at(&self) -> Option<Millis> {
        let sandbox = self.sandbox.as_ref().filter(|s| s.keep && s.sandbox.is_none())?;
        let ttl = sandbox.ttl_s?;
        Some(self.started.unwrap_or(self.at).saturating_add(Millis::from(ttl).saturating_mul(1_000)))
    }

    /// The milliseconds left, at `now`, before the provider ends the
    /// sandbox this job keeps (0 once it has); None where it has no time to
    /// live.
    pub fn sandbox_remaining_ms(&self, now: Millis) -> Option<Millis> {
        self.sandbox_expires_at().map(|at| at.saturating_sub(now).max(0))
    }

    /// As [`Job::sandbox_remaining_ms`], in whole seconds (rounded down: 0
    /// in its last second as well as once it has run out; ask
    /// [`Job::sandbox_lapsed`] which).
    pub fn sandbox_remaining_ttl_s(&self, now: Millis) -> Option<u32> {
        self.sandbox_remaining_ms(now).map(|ms| u32::try_from(ms / 1_000).unwrap_or(u32::MAX))
    }

    /// Whether the time to live of the sandbox this job keeps ran out by
    /// `now`: its provider ended it, whatever the record was told.
    pub fn sandbox_lapsed(&self, now: Millis) -> bool {
        self.sandbox_expires_at().is_some_and(|at| now >= at)
    }

    /// Whether the hub is destroying the sandbox this job keeps at `now`:
    /// marked so ([`Job::sandbox_destroying`]) under
    /// [`SANDBOX_DESTROYING_HOLD_MS`] from `now` (either way, so a clock
    /// set back holds it no longer than that), and not said destroyed yet.
    pub fn sandbox_destroying_at(&self, now: Millis) -> bool {
        !self.sandbox_destroyed && self.sandbox_destroying.is_some_and(|since| now.abs_diff(since) < SANDBOX_DESTROYING_HOLD_MS.unsigned_abs())
    }

    /// As [`Job::keeps_sandbox`], at `now`: and its time to live not run
    /// out, so the sandbox is still there to preview or run a job in.
    pub fn keeps_sandbox_at(&self, provider: &crate::ids::SandboxProviderId, sandbox: &str, now: Millis) -> bool {
        self.keeps_sandbox(provider, sandbox) && !self.sandbox_lapsed(now)
    }
}

/// The most bytes of a failed job's last output its end wake carries.
pub const JOB_ENDED_TAIL_BYTES: usize = 6 * 1024;

fn is_zero_bytes(n: &u64) -> bool {
    *n == 0
}

/// The last `most` bytes of `text`, starting on a character boundary.
pub fn tail_on_char(text: &str, most: usize) -> &str {
    if text.len() <= most {
        return text;
    }
    let mut at = text.len() - most;
    while !text.is_char_boundary(at) {
        at += 1;
    }
    &text[at..]
}

/// One job's end, as a thread's `job-ended:` message carries it: jobs
/// that end close together fold into one message, one entry each. A
/// failure's tail is not kept here: the message shows its job's own
/// (`Job::output_tail`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct JobEndedEntry {
    pub job: JobId,
    pub state: JobState,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub output_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default)]
    pub command: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PageVersion {
    pub number: u32,
    pub blob: String,
    pub by: Actor,
    pub at: Millis,
    /// Integrations whose data its words came from (hub-stamped, never a
    /// caller's): purged with them, by `hub.retention_purge`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SignOff {
    pub by: MemberId,
    pub at: Millis,
    pub version: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Page {
    pub id: PageId,
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default)]
    pub thread: Option<ThreadId>,
    pub title: String,
    /// A free string.
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub versions: Vec<PageVersion>,
    #[serde(default)]
    pub sign_off: Option<SignOff>,
    /// Whether it is shown inline in its thread.
    #[serde(default)]
    pub inline: bool,
    /// Integrations whose data its words came from (hub-stamped, never a
    /// caller's): purged with them, by `hub.retention_purge`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
    pub rev: Revision,
    pub created_rev: Revision,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NoteKind {
    Text,
    Highlight,
    Draw,
    Voice,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NoteState {
    Open,
    /// A version of its page addressed it.
    Addressed,
    /// Set aside without a change to the page.
    Dismissed,
}

/// A note on a version of a page (`note.add`): open until a version of the
/// page addresses it or it is dismissed (`note.address`), and read with its
/// page (`page.read`). It is seen, added and addressed where its page is:
/// by the member, or by a thread that sees the page (never across a sealed
/// compartment) and may write it; never on an archived project's page. A
/// page holds at most 200 open notes (1000 in total). No item is filed for a note (`item` stays
/// empty for now): an open note is answered in the page's revision loop.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Note {
    pub id: NoteId,
    pub page: PageId,
    pub version: u32,
    #[serde(default)]
    pub anchor: String,
    pub kind: NoteKind,
    #[serde(default)]
    pub body: String,
    pub state: NoteState,
    #[serde(default)]
    pub item: Option<ItemId>,
    /// Who added it, and when. Left out by a note from before they were
    /// kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Actor>,
    #[serde(default)]
    pub at: Millis,
    /// Its page's project and thread, as they were when it was added: a
    /// note is seen where its page is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// How it was addressed or dismissed, once it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub addressed: Option<NoteAddressing>,
    /// Integrations whose data its words came from (hub-stamped, never a
    /// caller's): purged with them, by `hub.retention_purge`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// Who addressed or dismissed a note, when, as of which version of its
/// page, and how. Its note's state says which it was.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoteAddressing {
    pub by: Actor,
    pub at: Millis,
    /// The version of the page that addresses it, or that was the newest
    /// when it was dismissed.
    pub version: u32,
    /// What was done about it, in words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub how: String,
}
