//! The rows of projects, outcomes, items, playbooks, holds, things, notices, rules, roles and models.

use super::*;

// ------------------------------------------------------------------ project

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProjectState {
    Active,
    Paused,
    Stopped,
    Archived,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Icon {
    /// A picture uploaded with `picture.upload`, by where the hub keeps it
    /// (`sha256:` and its hash).
    Picture { at: String },
    /// One of the built-in glyphs ([`GLYPHS`]), by its name.
    Glyph {
        #[schemars(schema_with = "glyph_schema")]
        glyph: String,
    },
}

/// The built-in glyphs a project's icon can be, by the name the record
/// keeps: the ones every client draws (board 9a's icon picker).
pub const GLYPHS: [&str; 22] = [
    "anchor",
    "arrows",
    "shield",
    "house",
    "folder",
    "server",
    "laptop",
    "page",
    "gear",
    "star",
    "heart",
    "bolt",
    "flag",
    "book",
    "box",
    "chart",
    "code",
    "bag",
    "leaf",
    "mountain",
    "briefcase",
    "calendar",
];

/// The capsules an icon can be too, each by what it is made of: kept as a
/// glyph is. No schema names them: an app that draws them offers them itself,
/// where the hub says `feat:capsules`, and an agent leaves the icon out (a
/// project proposed with none is given one). A client that cannot draw one
/// shows the name's first letter.
pub const CAPSULES: [&str; 8] = [
    "capsule_moss",
    "capsule_porcelain",
    "capsule_cobalt",
    "capsule_butter",
    "capsule_ink",
    "capsule_lilac",
    "capsule_plum",
    "capsule_celadon",
];

fn glyph_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": "string", "enum": GLYPHS })
}

/// The kinds of picture the hub keeps, by media type: pictures only, and
/// none that can carry a script.
pub const PICTURE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/// The most a picture may hold.
pub const PICTURE_MOST: u64 = 1024 * 1024;

/// Whether `at` is where the hub would keep a picture: `sha256:` and 64
/// lowercase hex digits, nothing else.
pub fn is_picture_at(at: &str) -> bool {
    at.strip_prefix("sha256:").is_some_and(|hex| hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// The outcomes, items and routines that keep going while a project is
/// paused or stopped.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Keep {
    #[serde(default)]
    pub outcomes: Vec<OutcomeId>,
    #[serde(default)]
    pub items: Vec<ItemId>,
    #[serde(default)]
    pub routines: Vec<RoutineId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Pause {
    pub reason: String,
    pub by: Actor,
    pub at: Millis,
    #[serde(default)]
    pub keep: Keep,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlaceSwitch {
    pub place: PlaceId,
    pub on: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JobBox {
    /// A job gets a box of its own.
    #[default]
    Own,
    /// A job runs in its thread's box.
    Thread,
}

/// What is sent with the work to wherever it runs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Sent {
    #[serde(default)]
    pub folders: Vec<SentFolder>,
    /// Kept secrets' names.
    #[serde(default)]
    pub credentials: Vec<String>,
    #[serde(default)]
    pub connections: Vec<ConnectionId>,
}

/// What threads' file tools (`files_*_on_node` and the rest) reach on the
/// workspace's machines.
///
/// Never the member's own reads and writes, nor the hub's: those are held
/// to no mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FolderAccessMode {
    /// Every folder the machine's user may read and write, within the walls
    /// that always hold (sealed compartments, keys and logins, Pill's own
    /// state).
    #[default]
    AllFolders,
    /// Only the project's folders, the paths the member let the thread use,
    /// and the folder it works in.
    ///
    /// Folders alone are listed anywhere, so a thread finds the one to ask
    /// for.
    FineGrained,
}

impl FolderAccessMode {
    pub fn is_default(&self) -> bool {
        *self == FolderAccessMode::default()
    }

    /// As a member reads it.
    pub fn words(self) -> &'static str {
        match self {
            FolderAccessMode::AllFolders => "All folders",
            FolderAccessMode::FineGrained => "Fine-grained",
        }
    }
}

/// One machine a project's folder access is told apart on
/// ([`ProjectSettings::folder_access_machines`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectMachineFolderAccess {
    pub node: NodeId,
    pub mode: FolderAccessMode,
}

/// What a thread's file tools reach on `node`: the one reading of the three
/// settings, for the hub, the record and the app alike.
///
/// 1. The project's own word for that machine wins.
/// 2. Else the project's and the machine's: the one set, or both when they
///    agree. Set against each other, the narrower
///    ([`FolderAccessMode::FineGrained`]): only the project's word for that
///    very machine opens it.
/// 3. Else the workspace's.
///
/// `project`: none for a thread outside every project.
pub fn effective_folder_access(workspace: FolderAccessMode, node: &Node, project: Option<&ProjectSettings>) -> FolderAccessMode {
    if let Some(own) = project.and_then(|project| project.folder_access_on(&node.id)) {
        return own;
    }
    match (project.and_then(|project| project.folder_access), node.folder_access) {
        (Some(project), Some(node)) if project == node => project,
        (Some(_), Some(_)) => FolderAccessMode::FineGrained,
        (Some(one), None) | (None, Some(one)) => one,
        (None, None) => workspace,
    }
}

/// A folder sent with a project's work: its `path` and the machine it is
/// on (`node`), or any machine when `None`. Said as a bare path when it is
/// on any machine, so a record written before folders named their machine
/// reads the same and one that names none is written as it was; as
/// `{ "path", "node" }` when it names one.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SentFolder {
    pub path: String,
    pub node: Option<NodeId>,
}

impl SentFolder {
    /// A folder read on any machine.
    pub fn unbound(path: impl Into<String>) -> Self {
        Self { path: path.into(), node: None }
    }

    /// A folder read on `node` alone.
    pub fn on_node(path: impl Into<String>, node: NodeId) -> Self {
        Self { path: path.into(), node: Some(node) }
    }

    /// Whether a thread on `node` reads it: one on any machine everywhere,
    /// one bound only on its own.
    pub fn read_on(&self, node: &NodeId) -> bool {
        self.node.as_ref().is_none_or(|bound| bound == node)
    }
}

impl From<String> for SentFolder {
    fn from(path: String) -> Self {
        Self::unbound(path)
    }
}

impl From<&str> for SentFolder {
    fn from(path: &str) -> Self {
        Self::unbound(path)
    }
}

impl Serialize for SentFolder {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Bound<'a> {
            path: &'a str,
            node: &'a NodeId,
        }
        match &self.node {
            None => s.serialize_str(&self.path),
            Some(node) => Bound { path: &self.path, node }.serialize(s),
        }
    }
}

impl<'de> Deserialize<'de> for SentFolder {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Bound {
            path: String,
            #[serde(default)]
            node: Option<NodeId>,
        }
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Said {
            Path(String),
            Bound(Bound),
        }
        Ok(match Said::deserialize(d).map_err(|_| serde::de::Error::custom("a folder is a path, or `{ \"path\", \"node\" }` on one machine"))? {
            Said::Path(path) => Self::unbound(path),
            Said::Bound(Bound { path, node }) => Self { path, node },
        })
    }
}

// Said in a line: a path, or one with its machine, as the record reads it
// (`Deserialize` above). Small enough that every tool sending folders, and
// every tier's whole list, stays within its budget (`tool_budgets`).
impl JsonSchema for SentFolder {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("SentFolder")
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": ["string", "object"],
            "description": "A path, or {path, node} on one machine.",
        })
    }
}

/// Who decides when an action of a gated kind is about to be taken.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum Decides {
    /// A member is asked. With no member named, any member may answer.
    Ask {
        #[serde(default)]
        member: Option<MemberId>,
    },
    /// The project's Hive decides.
    Hive,
    /// A standing approval covers it.
    Standing,
    /// A stronger check by a named role.
    Role { role: RoleId },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Gate {
    pub name: String,
    pub decides: Decides,
}

/// The four gates every project has.
pub const BUILT_IN_GATES: [&str; 4] = ["outside", "spends", "irreversible", "rules"];

pub fn default_gates() -> Vec<Gate> {
    BUILT_IN_GATES
        .iter()
        .map(|name| Gate {
            name: (*name).to_owned(),
            decides: Decides::Ask { member: None },
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSettings {
    /// For tasks, the threads that do the project's work: the ordered list
    /// of places, with a switch each. A discussion with no place of its
    /// own is placed by it too. Was `thread_places`, read still.
    #[serde(default, alias = "thread_places")]
    pub task_places: Vec<PlaceSwitch>,
    /// For jobs: the ordered list of places, with a switch each.
    #[serde(default)]
    pub job_places: Vec<PlaceSwitch>,
    /// The owner's placement rule, as text. Empty: the default rule
    /// (`DEFAULT_TASK_RULE`, `DEFAULT_JOB_RULE`) applies.
    #[serde(default)]
    pub placement_rule: String,
    #[serde(default)]
    pub job_box: JobBox,
    #[serde(default)]
    pub sent: Sent,
    /// Update preferences. Their shape is not designed yet.
    #[serde(default)]
    pub updates: Value,
    #[serde(default = "default_gates")]
    pub gates: Vec<Gate>,
    /// Stuck if silent for: minutes a running thread may make no progress
    /// before it is nudged, and if still quiet, called stuck. A role may
    /// set its own. Empty: the hub's own. Was `quiet_after`, read still.
    #[serde(default, alias = "quiet_after")]
    pub stuck_if_silent: Option<u32>,
    /// Hive check-in: every this many minutes the hub wakes the project's
    /// Hive, to place ready items and look over running work (an inactive
    /// project is passed over unless `hive_check_in_skip_when_inactive` is
    /// off). Empty: every [`DEFAULT_HIVE_HEARTBEAT_MINS`]; `0`: never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hive_heartbeat_mins: Option<u32>,
    /// Hive check-in skips a project that is inactive: no open work, and
    /// no routine run, discussion or newly ready outcome since the last
    /// one. A daily Horizon check, or an open ask 12 hours unrefreshed,
    /// still wakes it. On unless turned off.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub hive_check_in_skip_when_inactive: bool,
    /// Whether what the project's threads do is remembered across them.
    #[serde(default)]
    pub memory: Memory,
    /// The repositories its work is in, each with the Git account that
    /// reaches it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repos: Vec<RepoLink>,
    /// Whether the project notifies the member (*Can notify you*) and
    /// whether its agents may ping him (`project.set_notifications`).
    /// None: both on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notifications: Option<crate::notifications::ProjectNotificationPolicy>,
    /// Blanket approval for public `pill.link` card shares: the project's
    /// threads make a card a public link without asking each time
    /// (`card.set_public_links`). Off unless the member turns it on.
    #[serde(default, skip_serializing_if = "is_false")]
    pub allow_public_pill_links: bool,
    /// What the project's threads' file tools reach on the workspace's
    /// machines (`project.set_folder_access`, [`effective_folder_access`]).
    /// None: as each machine and the workspace say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_access: Option<FolderAccessMode>,
    /// The machines this project is told apart on, each with its own mode,
    /// which wins over every other word: by machine, each once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folder_access_machines: Vec<ProjectMachineFolderAccess>,
}

/// The placement rule for tasks while the owner has written none.
pub const DEFAULT_TASK_RULE: &str = "Run each task where the files, tools, and access it needs live. When more than one enabled place fits, prefer a sandbox; otherwise pick the place with lighter load and available resources.";

/// The placement rule for jobs while the owner has written none.
pub const DEFAULT_JOB_RULE: &str = "Run heavy jobs on an enabled cloud sandbox when configured; otherwise run on the node running the work.";

impl ProjectSettings {
    /// The project's own folder access on `node`, when it is told apart
    /// there. One an older or hand-changed record names twice: the narrower.
    pub fn folder_access_on(&self, node: &NodeId) -> Option<FolderAccessMode> {
        let mut said = self.folder_access_machines.iter().filter(|own| &own.node == node).map(|own| own.mode);
        let first = said.next()?;
        Some(if said.any(|other| other != first) { FolderAccessMode::FineGrained } else { first })
    }

    /// The placement rule in force: the owner's, else the default for
    /// tasks and for jobs. Never empty.
    pub fn placement_rule_or_default(&self) -> String {
        let own = self.placement_rule.trim();
        if own.is_empty() {
            format!("Tasks: {DEFAULT_TASK_RULE}\nJobs: {DEFAULT_JOB_RULE}")
        } else {
            own.to_owned()
        }
    }

    /// The places for tasks, under the name they had before tasks and
    /// discussions were placed apart.
    pub fn thread_places(&self) -> &[PlaceSwitch] {
        &self.task_places
    }
}

/// The minutes a thread may stay silent before it is nudged: its role's
/// own, else its project's. Empty: the hub's own.
pub fn stuck_if_silent(project: Option<&Project>, role: Option<&Role>) -> Option<u32> {
    role.and_then(|role| role.stuck_if_silent)
        .or_else(|| project.and_then(|project| project.settings.stuck_if_silent))
}

/// The minutes a running turn may stay silent before the hub nudges it,
/// when neither its role nor its project sets one: the hub's own default
/// (`quiet_after_ms`), the same the client shows as the default.
pub const DEFAULT_STUCK_IF_SILENT_MINS: u32 = 30;

/// How often the hub checks in with a project's Hive, in minutes, when the
/// project sets none.
pub const DEFAULT_HIVE_HEARTBEAT_MINS: u32 = 10;

/// The shortest a Hive check-in may be set to, when it is on, in minutes.
pub const MIN_HIVE_HEARTBEAT_MINS: u32 = 5;

/// The longest a Hive check-in may be set to: a week, in minutes.
pub const MAX_HIVE_HEARTBEAT_MINS: u32 = 7 * 24 * 60;

/// How often the hub checks in with a project's Hive, in milliseconds: its
/// own setting, else every [`DEFAULT_HIVE_HEARTBEAT_MINS`]. None: off.
pub fn hive_heartbeat_ms(project: &Project) -> Option<Millis> {
    match project.settings.hive_heartbeat_mins.unwrap_or(DEFAULT_HIVE_HEARTBEAT_MINS) {
        0 => None,
        minutes => Some(Millis::from(minutes) * 60_000),
    }
}

/// A repository and its forge profile or Git account.
// A forge profile is `github`, `gitlab` or `forgejo`'s; a Git account is
// from before them, and once moved reaches it through its profile. A link
// kept before profiles names its account alone and reads as it was. Its
// words are short: every worker's tool list carries them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RepoLink {
    /// `owner/name` on the forge, or its address.
    pub repo: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_account: Option<GitAccountId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<IntegrationProfileId>,
    /// Refuse a `branch_push` to this repository (any branch) when a commit
    /// of its own carries an AI trailer, author or committer. Off by default.
    ///
    /// A trailer is a `Co-authored-by:` (or similar) line naming an AI tool,
    /// or a "Generated with <tool>" footer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_ai_attribution: bool,
}

/// A project's memory. Off, its transcripts are not indexed for recall, a
/// question to memory does not find its sessions, and its own threads get
/// no memory: the hub enforces all three, not the agent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Memory {
    #[serde(default = "memory_on")]
    pub on: bool,
    /// On: indexed from this time; none, from the project's start. Off:
    /// none.
    #[serde(default)]
    pub since: Option<Millis>,
    /// Filtered out by default: a search of memory that names no project
    /// leaves this project's sessions out, everywhere but in the project
    /// itself. Naming it (or `all`) finds them. They are still indexed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub default_excluded: bool,
    /// What a search of memory from this project's threads looks in when
    /// it names no project. A default only, never a limit: a project named
    /// finds what the caller may reach.
    #[serde(default, skip_serializing_if = "MemoryInterests::is_all")]
    pub interests: MemoryInterests,
}

/// What a project's threads look in by default when they search memory.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MemoryInterests {
    /// `all` (the default), `only` the targets, or everything `except`
    /// them. The project itself is always looked in.
    #[serde(default)]
    pub mode: InterestMode,
    /// The projects named.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<ProjectId>,
    /// Threads outside any project are one of the targets.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub projectless: bool,
}

impl Memory {
    /// From when the project's work is remembered: None while its memory
    /// is off, else the time it came on (0: from the start).
    pub fn remembered_from(&self) -> Option<Millis> {
        self.on.then(|| self.since.unwrap_or(0))
    }
}

impl MemoryInterests {
    pub fn is_all(&self) -> bool {
        self.mode == InterestMode::All
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InterestMode {
    #[default]
    All,
    Only,
    Except,
}

fn memory_on() -> bool {
    true
}

impl Default for Memory {
    fn default() -> Self {
        Memory {
            on: true,
            since: None,
            default_excluded: false,
            interests: MemoryInterests::default(),
        }
    }
}

impl Default for ProjectSettings {
    fn default() -> Self {
        Self {
            task_places: Vec::new(),
            job_places: Vec::new(),
            placement_rule: String::new(),
            job_box: JobBox::default(),
            sent: Sent::default(),
            updates: Value::Null,
            gates: default_gates(),
            stuck_if_silent: None,
            hive_heartbeat_mins: None,
            hive_check_in_skip_when_inactive: true,
            memory: Memory::default(),
            repos: Vec::new(),
            notifications: None,
            allow_public_pill_links: false,
            folder_access: None,
            folder_access_machines: Vec::new(),
        }
    }
}

/// The most characters a project's description holds.
pub const PROJECT_DESCRIPTION_MAX: usize = 300;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    #[serde(default)]
    pub icon: Option<Icon>,
    /// What the project is for, in one line of at most
    /// [`PROJECT_DESCRIPTION_MAX`] characters (`project.set_description`):
    /// what the workspace's other threads are told of it. None: not said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub rank: Rank,
    pub state: ProjectState,
    /// Set while the project is paused or stopped.
    #[serde(default)]
    pub pause: Option<Pause>,
    #[serde(default)]
    pub settings: ProjectSettings,
    /// The compartment it belongs to, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compartment: Option<CompartmentId>,
    /// Where its threads run, unless a thread names its own. None: where
    /// the workspace's new runs start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<crate::targets::ExecTarget>,
    /// Where a member's new discussion with Hive starts unless its starter
    /// names another target (or asks for its tasks' with `anywhere`).
    /// None: where its tasks run (`target`, else the workspace's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discussion_target: Option<crate::targets::ExecTarget>,
    /// How its threads' Isolated VMs reach the network, unless a thread
    /// names its own (`project.set_vm_network`). It only narrows a node's
    /// default. None: the node's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vm_network: Option<crate::vm::VmNetwork>,
    /// When the hub last checked in with its Hive (`project.hive_checked_in`),
    /// or began counting for it. Kept by the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hive_beat_at: Option<Millis>,
    /// The hidden check-in the hub last opened with its Hive, so the one
    /// under way is found without reading the project's other threads.
    /// Kept by the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub check_in: Option<ThreadId>,
    /// Ready work came while a check-in ran, or too soon after one, and no
    /// check-in was opened for it: the hub opens one as soon as it may.
    /// Kept by the hub.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(skip)]
    pub dispatch_pending: bool,
    /// The ready items the hub told the check-in it last opened
    /// (`check_in`) of (up to 256; the first 24 by name): none for one told
    /// no ready work. As that check-in's turn completes, only those still
    /// ready with room then are kept, and none after one that failed, was
    /// cut short or was shown as it ended; a role's `at_once` raised, or
    /// any other check-in opened, clears them. A slot freed
    /// with nothing ready but these wakes nobody: Hive saw them and left
    /// them. Kept by the hub.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub check_in_shown: Vec<ItemId>,
    /// What Hive carries from one check-in to the next: ready items it
    /// holds back (each with why and until what, for at most two periodic
    /// check-ins), what it committed to, and asks it waits on
    /// (`project.set_check_in_ledger`). Pruned by the hub as each periodic
    /// check-in opens.
    #[serde(default, skip_serializing_if = "CheckInLedger::is_empty")]
    #[schemars(skip)]
    pub check_in_ledger: CheckInLedger,
    /// How the last check-ins went, oldest first, at most
    /// [`CHECK_IN_SCORECARDS_KEPT`]. Kept by the hub.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub check_in_scorecards: Vec<CheckInScorecard>,
    /// The record's revision when the last periodic check-in opened: what
    /// changed since is the next one's delta. Kept by the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub last_check_in_rev: Option<Revision>,
    /// When the last periodic check-in opened: routine and discussion
    /// activity since then wakes the next one, even past a beat that only
    /// coalesced into a check-in still under way. Kept by the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub last_check_in_at: Option<Millis>,
    /// When a periodic check-in last opened with a Horizon check (or the
    /// first one opened, seeding it): the next is due 4 hours on in an
    /// active project, and a quiet one with open outcomes or commitments is
    /// woken for one a day on. Kept by the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub last_horizon_check_at: Option<Millis>,
    /// The last periodic check-in the hub opened that has not completed a
    /// turn yet, and the delta baseline it opened with: while its turn
    /// failed, the next periodic check-in retries it (holds and stalled
    /// claims are not counted down again, the delta still runs from that
    /// baseline). Cleared once a periodic check-in completes. Kept by the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub periodic_pending: Option<PendingPeriodic>,
    /// The discussions the last periodic check-in named while work of
    /// theirs was still under way (a lead waiting on its helpers), so it was
    /// told not to read them yet, or had no room to name: the next one names
    /// them again, however long ago a member wrote there, until one names
    /// each settled. Kept by the hub, never told to a thread.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub check_in_at_work: Vec<ThreadId>,
    /// When a periodic check-in last named each open ask to refresh (over
    /// 12 hours old: still true, or withdrawn or changed): none is named
    /// again until 12 hours on. Only asks still open, the member's and not
    /// held, pruned as each periodic check-in opens. Kept by the hub, never
    /// told to a thread.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[schemars(skip)]
    pub check_in_ask_refreshed_at: BTreeMap<AskId, Millis>,
    /// When a periodic check-in last named every ask then due a refresh: a
    /// quiet project is not woken for one due since until 12 hours on, so
    /// asks raised apart wake it once. None while some due had no room to
    /// be named: the next beat names them. A failed check-in's asks wake it
    /// whatever this says. Kept by the hub, never told to a thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub check_in_ask_refresh_at: Option<Millis>,
    /// How the hub runs the project's check-ins and dispatch: lane WIP
    /// limits, the most it starts at once, the idle-claim nudge and
    /// reclaim, stale items and micro check-ins
    /// (`project.set_check_in_policy`). Left out: every default.
    #[serde(default, skip_serializing_if = "CheckInPolicy::is_default")]
    pub check_in_policy: CheckInPolicy,
    /// When the project's last sandbox jobs failed, oldest first, at most
    /// [`SANDBOX_FAILURES_KEPT`]: repeated failures open a micro check-in.
    /// Kept by the hub.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub recent_sandbox_failures: Vec<Millis>,
    /// What the hub's event-triggered micro check-ins have seen and when
    /// each last fired. Kept by the hub.
    #[serde(default, skip_serializing_if = "MicroCheckInMarks::is_empty")]
    #[schemars(skip)]
    pub micro_check_in_marks: MicroCheckInMarks,
    /// Its "Project setup" discussion, made with it (`project.create`):
    /// where Hive asks what it needs to set the project up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_thread: Option<ThreadId>,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// The most lanes a project's policy limits.
pub const LANE_LIMITS_MOST: usize = 32;
/// The most lanes an item is in.
pub const ITEM_LANES_MOST: usize = 8;
/// The longest a lane's name may be, in characters.
pub const LANE_CHARS_MOST: usize = 48;
/// The most scope tags (`touches`) an item names.
pub const ITEM_TOUCHES_MOST: usize = 32;
/// The longest a scope tag may be, in characters.
pub const TOUCH_CHARS_MOST: usize = 160;
/// How many sandbox job failures a project keeps.
pub const SANDBOX_FAILURES_KEPT: usize = 10;
/// How many recent closes a project's micro check-in marks keep.
pub const MICRO_CLOSES_KEPT: usize = 16;
/// An idle claim is nudged after this long when the policy names nothing.
pub const DEFAULT_NUDGE_IDLE_MINS: u32 = 240;
/// An idle claim is reclaimed after this long when the policy names nothing.
pub const DEFAULT_RECLAIM_IDLE_MINS: u32 = 1440;
/// An idle claim is reclaimed after this many periodic check-ins stalled,
/// when the policy names nothing.
pub const DEFAULT_RECLAIM_AFTER_CHECK_INS: u32 = 2;
/// A claim whose thread's last turn failed (and that runs nothing now) is
/// reclaimed this long after that failure, when the policy names nothing.
pub const DEFAULT_FAILED_RECLAIM_MINS: u32 = 30;
/// An open, unclaimed item untouched this many days is stale, when the
/// policy names nothing.
pub const DEFAULT_STALE_ITEM_DAYS: u32 = 30;
/// How long after a check-in an event may open another, in seconds, when
/// the policy names nothing: a burst within it drains in one check-in.
pub const DEFAULT_EVENT_COALESCE_SECS: u32 = 180;
/// The least that window may be, and what `0` leaves of it.
pub const EVENT_COALESCE_SECS_LEAST: u32 = 30;
/// The most that window may be.
pub const EVENT_COALESCE_SECS_MOST: u32 = 600;
/// After [`EMPTY_MICRO_CHECK_INS_MOST`] event check-ins in a row that
/// placed nothing, none opens for this many minutes, when the policy names
/// nothing.
pub const DEFAULT_EMPTY_MICRO_BACKOFF_MINS: u32 = 15;
/// The least minutes that backoff may be, `0` (off) aside.
pub const EMPTY_MICRO_BACKOFF_MINS_LEAST: u32 = 5;
/// The most minutes that backoff may be.
pub const EMPTY_MICRO_BACKOFF_MINS_MOST: u32 = 60;
/// How many event check-ins in a row that placed nothing start the backoff.
pub const EMPTY_MICRO_CHECK_INS_MOST: u32 = 2;
/// The most items each list of a project's micro check-in marks keeps: the
/// ready ones left by event check-ins that placed nothing, among others.
pub const MICRO_LEFT_KEPT: usize = 256;

pub(super) fn is_false(b: &bool) -> bool {
    !*b
}

fn is_true(b: &bool) -> bool {
    *b
}

/// Which changes wake an idle thread as stale work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum StaleIdleWakeMode {
    // Only one that overlaps its work: the same deliverable, a file it works
    // on or an item it holds. One on the same topic is told next turn.
    #[default]
    OverlapOnly,
    // One on the same topic too.
    All,
}

impl StaleIdleWakeMode {
    fn is_default(&self) -> bool {
        *self == StaleIdleWakeMode::default()
    }
}

/// How the hub runs a project's check-ins and dispatch. Every field left
/// out is its default; `0` turns a timer off. Fields it no longer knows are
/// read and dropped (never `deny_unknown_fields`), so older rows still load.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CheckInPolicy {
    /// Lane -> the most claimed items in it at once (at least 1).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lane_limits: BTreeMap<String, u32>,
    /// Minutes idle before a claim's thread is nudged once: default 240.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nudge_idle_mins: Option<u32>,
    /// Minutes idle before a claim is reclaimed: default 1440.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reclaim_idle_mins: Option<u32>,
    /// Periodic check-ins a claim may stay stalled through before it is
    /// reclaimed: default 2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reclaim_after_check_ins: Option<u32>,
    /// Days untouched before an open, unclaimed item is stale: default 30.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale_item_days: Option<u32>,
    /// Whether events (a burst of closes, freed capacity, failing sandbox
    /// jobs, a new ask for Hive) open a focused micro check-in: default on.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub micro_check_ins: bool,
    /// Minutes after its thread's last turn failed before a claim whose
    /// thread runs nothing is reclaimed, past the idle timers: default 30.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_reclaim_mins: Option<u32>,
    /// Whether a shared change (a rule, a decision, a wiki page or
    /// deliverable) that bears on this project's open threads steers,
    /// wakes or tells them of it as stale work: default on.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub reactive_stale_work: bool,
    /// Roles whose threads and items never hold other work back by paths:
    /// a thread in one of them (its own role; a helper it starts never
    /// takes this from it, as it may write) has its focus paths left out of
    /// path overlaps, and its claimed items' paths and touches too, while
    /// no helper that writes (not archived, not exempt itself) is at work
    /// under it; nor is an item about to start in one held back by paths.
    /// A claimed item is weighed by the thread holding it, never by the
    /// role it is held for. A helper is at work while running or queued,
    /// or while `warm` or `asleep` with background work held, a wait on a
    /// peer or on its own helpers, a queued turn (not one put back after a
    /// failed turn), a job queued or running, a pending wake, a blocking ask
    /// of its own open, a question of its own still open at a peer, a live
    /// board schedule of its own, or a board watch of its own (each brings
    /// it back to write again); an idle, `parked` or archived helper holds
    /// nothing, though helpers under an idle or exempt one (not archived)
    /// are still looked at. Only one the project's work sees counts (never
    /// across a sealed wall). Named overlaps and lane limits still apply. A
    /// read-only role is always so, listed or not, and so are the helpers
    /// under its threads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path_conflict_exempt_roles: Vec<RoleId>,
    /// Seconds after a check-in before an event may open another, so a
    /// burst drains in one: default 180; `0` leaves the least, 30.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_coalesce_secs: Option<u32>,
    /// Whether an item's event goes to the live Hive thread that owns the
    /// item (holding its claim, or the last to claim or file it) rather
    /// than opening a fresh check-in: default on. Never to a member's own
    /// discussion.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub route_item_events_to_owner: bool,
    /// Which changes wake an idle thread as stale work: default
    /// `overlap_only`.
    #[serde(default, skip_serializing_if = "StaleIdleWakeMode::is_default")]
    pub stale_work_idle_wakes: StaleIdleWakeMode,
    /// Minutes no event check-in opens after two in a row placed nothing:
    /// default 15; `0`, never held back. Asks for Hive always come through,
    /// and new ready work ends it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_micro_backoff_mins: Option<u32>,
}

impl Default for CheckInPolicy {
    fn default() -> Self {
        CheckInPolicy {
            lane_limits: BTreeMap::new(),
            nudge_idle_mins: None,
            reclaim_idle_mins: None,
            reclaim_after_check_ins: None,
            stale_item_days: None,
            micro_check_ins: true,
            failed_reclaim_mins: None,
            reactive_stale_work: true,
            path_conflict_exempt_roles: Vec::new(),
            event_coalesce_secs: None,
            route_item_events_to_owner: true,
            stale_work_idle_wakes: StaleIdleWakeMode::default(),
            empty_micro_backoff_mins: None,
        }
    }
}

impl CheckInPolicy {
    /// Every field its default.
    pub fn is_default(&self) -> bool {
        *self == CheckInPolicy::default()
    }
    /// Minutes idle before a nudge; 0: never.
    pub fn nudge_mins(&self) -> u32 {
        self.nudge_idle_mins.unwrap_or(DEFAULT_NUDGE_IDLE_MINS)
    }
    /// Minutes idle before a reclaim; 0: never by time.
    pub fn reclaim_mins(&self) -> u32 {
        self.reclaim_idle_mins.unwrap_or(DEFAULT_RECLAIM_IDLE_MINS)
    }
    /// Stalled periodic check-ins before a reclaim; 0: never by count.
    pub fn reclaim_check_ins(&self) -> u32 {
        self.reclaim_after_check_ins.unwrap_or(DEFAULT_RECLAIM_AFTER_CHECK_INS)
    }
    /// Days before an item is stale; 0: never.
    pub fn stale_days(&self) -> u32 {
        self.stale_item_days.unwrap_or(DEFAULT_STALE_ITEM_DAYS)
    }
    /// Minutes after a claim's thread failed before it is reclaimed; 0:
    /// never by failure (the idle timers still apply).
    pub fn failed_reclaim_mins(&self) -> u32 {
        self.failed_reclaim_mins.unwrap_or(DEFAULT_FAILED_RECLAIM_MINS)
    }
    /// How long after a check-in an event may open another, never under
    /// [`EVENT_COALESCE_SECS_LEAST`].
    pub fn event_coalesce_ms(&self) -> Millis {
        let secs = self.event_coalesce_secs.unwrap_or(DEFAULT_EVENT_COALESCE_SECS);
        Millis::from(secs.clamp(EVENT_COALESCE_SECS_LEAST, EVENT_COALESCE_SECS_MOST)) * 1_000
    }
    /// How long event check-ins are held back once enough in a row placed
    /// nothing; none: never.
    pub fn empty_micro_backoff_ms(&self) -> Option<Millis> {
        match self.empty_micro_backoff_mins.unwrap_or(DEFAULT_EMPTY_MICRO_BACKOFF_MINS) {
            0 => None,
            mins => Some(Millis::from(mins) * 60_000),
        }
    }
}

/// A periodic check-in opened and not yet completed ([`Project::periodic_pending`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PendingPeriodic {
    /// The check-in's thread.
    pub thread: ThreadId,
    /// The revision its digest's delta ran from (none: it had no delta).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Revision>,
    /// The timestamp its digest's delta ran from (none: it had no prior periodic check-in).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since_at: Option<Millis>,
    /// Its turn failed: the next periodic check-in retries it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
    /// It opened with a Horizon check: a retry says it again, without
    /// stamping the project's `last_horizon_check_at` twice.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub horizon_due: bool,
    /// What that Horizon check counted from (the previous one, else the
    /// last check-in or beat).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub horizon_since: Option<Millis>,
    /// The project's [`Project::check_in_at_work`] it opened with: a retry
    /// names those again too, as Hive never saw them settled.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub at_work: Vec<ThreadId>,
    /// The asks it named to refresh ([`Project::check_in_ask_refreshed_at`]):
    /// a retry names those again, as Hive never took them in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asks_to_refresh: Vec<AskId>,
}

/// What the hub's micro check-ins remember of a project.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MicroCheckInMarks {
    /// Items closed lately, oldest first, at most [`MICRO_CLOSES_KEPT`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_closes: Vec<ClosedLately>,
    /// Each trigger's (and key's) last micro check-in.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub last_fired: BTreeMap<String, Millis>,
    /// The check-in an event last opened or was told to, until its turn is
    /// scored: whether it placed anything counts below.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opened: Option<ThreadId>,
    /// How many event check-ins in a row completed placing nothing.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub empty_in_a_row: u32,
    /// When the last of them ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_at: Option<Millis>,
    /// The ready items those were shown and left, none held in the ledger,
    /// at most [`MICRO_LEFT_KEPT`]: one ready that is not among them is new,
    /// and ends the backoff.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<ItemId>,
    /// The ready items a micro digest told `opened` names, where it was not
    /// shown all that is ready (`Project::check_in_shown`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub named: Vec<ItemId>,
    /// Items the ledger holds whose wait came since the last check-in, at
    /// most [`MICRO_LEFT_KEPT`]: the next opens for them all the same, once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub readied: Vec<ItemId>,
}

impl MicroCheckInMarks {
    /// Nothing remembered.
    pub fn is_empty(&self) -> bool {
        *self == MicroCheckInMarks::default()
    }

    /// Hive placed work, or new work came: the empty check-ins counted so
    /// far count no more. Whether that changed anything.
    pub fn placed(&mut self) -> bool {
        if self.empty_in_a_row == 0 && self.empty_at.is_none() && self.left.is_empty() {
            return false;
        }
        (self.empty_in_a_row, self.empty_at) = (0, None);
        self.left.clear();
        true
    }
}

/// An item closed lately, for the burst a micro check-in watches for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ClosedLately {
    pub item: ItemId,
    pub at: Millis,
}

/// The most holds a project's check-in ledger keeps.
pub const CHECK_IN_HOLDS_MOST: usize = 32;
/// The most commitments a project's check-in ledger keeps.
pub const CHECK_IN_COMMITMENTS_MOST: usize = 16;
/// The most tracked asks a project's check-in ledger keeps.
pub const CHECK_IN_PENDING_ASKS_MOST: usize = 16;
/// The longest a hold's reason or recheck condition may be, in characters.
pub const CHECK_IN_HOLD_WORDS_MOST: usize = 240;
/// The longest a commitment may be, in characters.
pub const CHECK_IN_COMMITMENT_MOST: usize = 200;
/// The longest a tracked ask's note may be, in characters.
pub const CHECK_IN_ASK_NOTE_MOST: usize = 160;
/// How many periodic check-ins a hold lasts unless renewed with new words.
pub const CHECK_IN_HOLD_CHECK_INS: u8 = 2;
/// How many check-in scorecards a project keeps.
pub const CHECK_IN_SCORECARDS_KEPT: usize = 10;
/// The most active efficiency marks (investigating, proposed or applied)
/// a project's check-in ledger keeps.
pub const CHECK_IN_EFFICIENCY_MARKS_MOST: usize = 16;
/// The most declined efficiency marks it keeps, apart from the active
/// ones: past this, the one declined longest ago goes.
pub const CHECK_IN_DECLINED_MARKS_MOST: usize = 32;
/// The longest an efficiency mark's key may be, in characters.
pub const CHECK_IN_EFFICIENCY_KEY_MOST: usize = 48;
/// The longest an efficiency mark's note may be, in characters.
pub const CHECK_IN_EFFICIENCY_NOTE_MOST: usize = 120;

/// What Hive carries between a project's check-ins.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CheckInLedger {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holds: Vec<CheckInHold>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commitments: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_asks: Vec<CheckInPendingAsk>,
    /// The speed, throughput or token bottlenecks Hive is diagnosing, has
    /// proposed, applied, or had declined: so a fresh check-in never
    /// diagnoses one twice nor raises a declined idea again. At most
    /// [`CHECK_IN_EFFICIENCY_MARKS_MOST`] active and
    /// [`CHECK_IN_DECLINED_MARKS_MOST`] declined.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub efficiency_marks: Vec<CheckInEfficiencyMark>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<Millis>,
}

impl CheckInLedger {
    /// Nothing held, committed, tracked or marked, and never written.
    pub fn is_empty(&self) -> bool {
        self.holds.is_empty() && self.commitments.is_empty() && self.pending_asks.is_empty() && self.efficiency_marks.is_empty() && self.updated_at.is_none()
    }
}

// Where an efficiency mark stands. Neither it nor its variants carry doc
// comments: a plain `enum` in `project.set_check_in_ledger`'s schema,
// never a described one or a `oneOf` of described constants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum CheckInEfficiencyStatus {
    Investigating,
    Proposed,
    Declined,
    Applied,
}

impl CheckInEfficiencyStatus {
    /// How long a mark in this status lasts once set, in ms: a day while
    /// investigated, three once proposed, a week once applied; none (it
    /// never expires) for a declined idea.
    pub fn lasts_ms(self) -> Option<Millis> {
        const HOUR: Millis = 60 * 60 * 1000;
        match self {
            CheckInEfficiencyStatus::Investigating => Some(24 * HOUR),
            CheckInEfficiencyStatus::Proposed => Some(72 * HOUR),
            CheckInEfficiencyStatus::Applied => Some(7 * 24 * HOUR),
            CheckInEfficiencyStatus::Declined => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            CheckInEfficiencyStatus::Investigating => "investigating",
            CheckInEfficiencyStatus::Proposed => "proposed",
            CheckInEfficiencyStatus::Declined => "declined",
            CheckInEfficiencyStatus::Applied => "applied",
        }
    }
}

/// A bottleneck Hive marked in its ledger, by a key of its own choosing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CheckInEfficiencyMark {
    /// `[a-z0-9._/-]`, at most [`CHECK_IN_EFFICIENCY_KEY_MOST`] characters.
    pub key: String,
    pub status: CheckInEfficiencyStatus,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// When it expires; none: never (a declined idea, kept until cleared
    /// or pushed out by newer declined ones).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<Millis>,
    pub updated_at: Millis,
}

/// A ready item Hive holds back: why, and what would release it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CheckInHold {
    pub item: ItemId,
    pub reason: String,
    pub recheck_condition: String,
    /// Periodic check-ins it still lasts: 2, then 1, then it expires. With
    /// the periodic check-in off, each counts [`DEFAULT_HIVE_HEARTBEAT_MINS`]
    /// from `updated_at` instead.
    pub remaining_check_ins: u8,
    pub updated_at: Millis,
    /// An item of the project whose close ends the hold at once: the item
    /// is shown again (or started by the hub) without waiting for a
    /// check-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_item: Option<ItemId>,
}

/// An ask Hive waits on across check-ins.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CheckInPendingAsk {
    pub ask: AskId,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    pub recorded_at: Millis,
}

/// How one check-in turn went, recorded by the hub as it ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CheckInScorecard {
    pub thread: ThreadId,
    /// When the turn ended.
    pub at: Millis,
    pub duration_ms: u64,
    pub tool_calls: u32,
    pub read_calls: u32,
    /// Free slots across the project's bounded roles, Hive aside.
    pub free_slots_before: u32,
    pub free_slots_after: u32,
    pub dispatches: u32,
    pub reclaims: u32,
    pub closes: u32,
    pub asks_raised: u32,
    /// `completed`, `failed` or `interrupted`.
    pub outcome: String,
    /// Ready unclaimed items left waiting on a conflict or an active ledger
    /// hold when the check-in ended. None on a card scored before it was
    /// counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready_waiting_after: Option<u32>,
    /// Actionable (placeable) ready unclaimed items left unplaced when the
    /// check-in ended. None on a card scored before it was counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready_actionable_after: Option<u32>,
}

// ------------------------------------------------------------------ outcome

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeState {
    Open,
    Later,
    Done,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Statement {
    pub text: String,
    pub by: Actor,
    pub at: Millis,
}

/// An outcome. One with a parent is a part.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Outcome {
    pub id: OutcomeId,
    pub project: ProjectId,
    #[serde(default)]
    pub parent: Option<OutcomeId>,
    pub title: String,
    pub rank: Rank,
    pub state: OutcomeState,
    /// When a `later` outcome comes back.
    #[serde(default)]
    pub wake: Option<Millis>,
    #[serde(default)]
    pub statement: Option<Statement>,
    /// True once the last open item under it has closed and nobody has
    /// closed the outcome yet.
    #[serde(default)]
    pub offered: bool,
    /// The Hive thread recorded as keeping it: metadata since HM-1, which
    /// routes nothing. No outcome is given one any more (what happens
    /// under it is told to a hidden check-in of its project's Hive); one
    /// recorded before still reads, is handed over by `outcome.hand_over`,
    /// and is forgotten when its thread is archived or removed. A part has
    /// none of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keeper: Option<ThreadId>,
    /// The playbook it started from, if any. Each change made to its plan
    /// after is an `outcome.plan_changed` event on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playbook: Option<PlaybookId>,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// An outcome's counts. Derived by the hub; a caller never stores them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Counts {
    pub open: u32,
    pub you: u32,
    pub moving: u32,
    pub waiting: u32,
    pub stuck: u32,
    pub closed: u32,
    pub later: u32,
    pub dropped: u32,
}

// --------------------------------------------------------------------- item

/// Who holds an item.
//
// Exactly one at any revision.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Holder {
    /// On you, never notified: `ask_raise` instead.
    Member {
        member: MemberId,
    },
    /// A person or body outside Pill.
    Outside {
        who: String,
    },
    /// An agent: its role (none: any).
    //
    // The thread that takes it is in the item's `claim`.
    Agent {
        #[serde(default)]
        role: Option<RoleId>,
    },
    /// A system that will report by itself.
    System {
        name: String,
    },
    /// Nobody until a time.
    Time {
        until: Millis,
    },
    None,
}

/// How a [`Holder`] is said in words, for an error.
pub const HOLDER_WORDS: &str = "`agent` (any role), `rol_...` (an agent of that role), `mem_...`, `none`, `outside:<who>`, `system:<name>` or `time:<ms>`";

/// A holder said in words ([`HOLDER_WORDS`]), as `item_file` and `item_hold`
/// take it beside the object it is stored and answered as.
impl std::str::FromStr for Holder {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let named = |rest: &str| match rest.trim() {
            "" => Err(format!("`{}` names nobody: a holder is {HOLDER_WORDS}", clipped_echo(text))),
            name => Ok(name.to_owned()),
        };
        match text.split_once(':') {
            Some(("outside", who)) => return Ok(Holder::Outside { who: named(who)? }),
            Some(("system", name)) => return Ok(Holder::System { name: named(name)? }),
            Some(("time", until)) => return until.trim().parse::<Millis>().map(|until| Holder::Time { until }).map_err(|_| format!("`{}` is no time: say `time:<ms>`, in ms since 1970", clipped_echo(text))),
            _ => {}
        }
        match text {
            "agent" => Ok(Holder::Agent { role: None }),
            "none" => Ok(Holder::None),
            _ if text.starts_with(RoleId::PREFIX) => RoleId::parse(text).map(|role| Holder::Agent { role: Some(role) }).map_err(|e| e.to_string()),
            _ if text.starts_with(MemberId::PREFIX) => MemberId::parse(text).map(|member| Holder::Member { member }).map_err(|e| e.to_string()),
            _ => Err(format!("`{}` is no holder: say {HOLDER_WORDS}", clipped_echo(text))),
        }
    }
}

impl Holder {
    pub fn kind(&self) -> &'static str {
        match self {
            Holder::Member { .. } => "member",
            Holder::Outside { .. } => "outside",
            Holder::Agent { .. } => "agent",
            Holder::System { .. } => "system",
            Holder::Time { .. } => "time",
            Holder::None => "none",
        }
    }
}

/// What proves an item done.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ClosesOn {
    /// An ask is answered. With no ask named, any ask raised on the item.
    Answer {
        #[serde(default)]
        ask: Option<AskId>,
    },
    /// An event with this name is reported for a thing the item is about.
    Event { pattern: String },
    /// A named check is reported as passed, optionally for one version.
    Check {
        name: String,
        #[serde(default)]
        version: Option<String>,
    },
    /// The holder says so, with a note.
    Manual,
}

/// How a [`ClosesOn`] is said in words, for an error.
pub const CLOSES_ON_WORDS: &str = "`manual`, `answer`, `ask_...` (that ask's answer), `event:<pattern>` or `check:<name>`";

/// What proves an item done said in words ([`CLOSES_ON_WORDS`]), as
/// `item_file` takes it beside the object it is stored and answered as.
impl std::str::FromStr for ClosesOn {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let text = text.trim();
        match text.split_once(':') {
            Some(("event", pattern)) if !pattern.trim().is_empty() => return Ok(ClosesOn::Event { pattern: pattern.trim().to_owned() }),
            Some(("check", name)) if !name.trim().is_empty() => return Ok(ClosesOn::Check { name: name.trim().to_owned(), version: None }),
            _ => {}
        }
        match text {
            "manual" => Ok(ClosesOn::Manual),
            "answer" => Ok(ClosesOn::Answer { ask: None }),
            _ if text.starts_with(AskId::PREFIX) => AskId::parse(text).map(|ask| ClosesOn::Answer { ask: Some(ask) }).map_err(|e| e.to_string()),
            _ => Err(format!("`{}` proves nothing done: say {CLOSES_ON_WORDS}", clipped_echo(text))),
        }
    }
}

/// The kinds of proof an item can close on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClosesOnKind {
    Answer,
    Event,
    Check,
    Manual,
}

impl ClosesOnKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ClosesOnKind::Answer => "answer",
            ClosesOnKind::Event => "event",
            ClosesOnKind::Check => "check",
            ClosesOnKind::Manual => "manual",
        }
    }
}

impl ClosesOn {
    pub fn kind(&self) -> ClosesOnKind {
        match self {
            ClosesOn::Answer { .. } => ClosesOnKind::Answer,
            ClosesOn::Event { .. } => ClosesOnKind::Event,
            ClosesOn::Check { .. } => ClosesOnKind::Check,
            ClosesOn::Manual => ClosesOnKind::Manual,
        }
    }
}

/// Something with a limit on how much may run or be held at once.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Capacity {
    Place {
        place: PlaceId,
    },
    /// A role's `at_once`.
    Role {
        role: RoleId,
    },
    /// A model that is not up.
    Model {
        model: String,
    },
    Resource {
        resource: ResourceId,
    },
    /// Cloud sandboxes awake at once: a provider's limit (`provider`), or
    /// the limit across them all (none). The hub's alone to wait on, so no
    /// tool is offered it.
    ///
    /// Rollback: `Capacity` has no `#[serde(other)]` fallback, so a build
    /// from before this variant cannot read a queue entry that waits on it
    /// (its row fails to parse, and the queue's list with it). Rolling a hub
    /// back past it needs those waits drained first: clear the limits, and
    /// each is let in, or take them out of the queue.
    #[schemars(skip)]
    Sandbox {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        provider: Option<SandboxProviderId>,
    },
    /// An account that serves only a member's own turns is the only one
    /// for the model, and this turn is not one of them.
    Account {
        account: String,
    },
    /// No place, or no account of its model, covers the work's project or
    /// compartment.
    Reach {
        needs: ReachNeeds,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<ProjectId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        compartment: Option<CompartmentId>,
    },
}

/// What a thread waits to be reached by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReachNeeds {
    Place,
    Account,
}

impl ReachNeeds {
    pub fn as_str(self) -> &'static str {
        match self {
            ReachNeeds::Place => "place",
            ReachNeeds::Account => "account",
        }
    }
}

impl Capacity {
    /// A stable text form, used as a key.
    pub fn key(&self) -> String {
        match self {
            Capacity::Place { place } => format!("place:{place}"),
            Capacity::Role { role } => format!("role:{role}"),
            Capacity::Model { model } => format!("model:{model}"),
            Capacity::Resource { resource } => format!("resource:{resource}"),
            Capacity::Sandbox { provider: Some(provider) } => format!("sandbox:{provider}"),
            Capacity::Sandbox { provider: None } => "sandbox".to_owned(),
            Capacity::Account { account } => format!("account:{account}"),
            Capacity::Reach {
                needs,
                project,
                compartment,
            } => match (compartment, project) {
                (Some(c), _) => format!("reach:{}:compartment:{c}", needs.as_str()),
                (None, Some(p)) => format!("reach:{}:project:{p}", needs.as_str()),
                (None, None) => format!("reach:{}:outside", needs.as_str()),
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WaitOn {
    Time {
        at: Millis,
    },
    // An event by its exact name, such as `ask.answered` and
    // `ask.answered:<ask>`: see `docs/record.md`, "An ask is answered". A
    // plain comment, not a doc comment: a doc becomes the tools' schema text.
    Event {
        pattern: String,
    },
    Item {
        item: ItemId,
    },
    Capacity {
        of: Capacity,
    },
    Hold {
        hold: HoldId,
    },
    /// A place, connection or account the work needs. It stands: open whenever
    /// that is down.
    Needs {
        of: Needs,
    },
}

/// How a [`WaitOn`] is said in words, for an error.
pub const WAIT_ON_WORDS: &str = "`itm_...` (that item's close), `hld_...`, `event:<pattern>` or `time:<ms>`";

/// What a wait is on said in words ([`WAIT_ON_WORDS`]), as `item_file`'s
/// `waits_on` takes one beside the object; capacity and health are said as
/// objects alone.
impl std::str::FromStr for WaitOn {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let text = text.trim();
        match text.split_once(':') {
            Some(("event", pattern)) if !pattern.trim().is_empty() => return Ok(WaitOn::Event { pattern: pattern.trim().to_owned() }),
            Some(("time", at)) => return at.trim().parse::<Millis>().map(|at| WaitOn::Time { at }).map_err(|_| format!("`{}` is no time: say `time:<ms>`, in ms since 1970", clipped_echo(text))),
            _ => {}
        }
        match text {
            _ if text.starts_with(ItemId::PREFIX) => ItemId::parse(text).map(|item| WaitOn::Item { item }).map_err(|e| e.to_string()),
            _ if text.starts_with(HoldId::PREFIX) => HoldId::parse(text).map(|hold| WaitOn::Hold { hold }).map_err(|e| e.to_string()),
            _ => Err(format!("`{}` is nothing to wait on: say {WAIT_ON_WORDS}, or `{{\"on\": ...}}` as `item_wait` takes it", clipped_echo(text))),
        }
    }
}

/// A place, an account or a connection of any kind; the hub checks its health.
#[derive(
    Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Needs {
    /// Up when it is reachable.
    Place {
        place: PlaceId,
    },
    /// Up when it is signed in and usable.
    Account {
        account: String,
    },
    /// Up when its health is good or degraded.
    Connection {
        connection: ConnectionId,
    },
    GitAccount {
        git_account: GitAccountId,
    },
    Channel {
        channel: String,
    },
    Provider {
        provider: String,
    },
}

impl Needs {
    /// A stable text form, used as a key and as a health row's id.
    pub fn key(&self) -> String {
        match self {
            Needs::Place { place } => format!("place:{place}"),
            Needs::Account { account } => format!("account:{account}"),
            Needs::Connection { connection } => format!("connection:{connection}"),
            Needs::GitAccount { git_account } => format!("git_account:{git_account}"),
            Needs::Channel { channel } => format!("channel:{channel}"),
            Needs::Provider { provider } => format!("provider:{provider}"),
        }
    }
    /// How a screen groups the work waiting on it: `place`, `account` or
    /// `connection`.
    pub fn group(&self) -> &'static str {
        match self {
            Needs::Place { .. } => "place",
            Needs::Account { .. } => "account",
            _ => "connection",
        }
    }
    /// The row it names.
    pub fn row(&self) -> RowRef {
        let (kind, id) = match self {
            Needs::Place { place } => (RowKind::Place, place.to_string()),
            Needs::Account { account } => (RowKind::Account, account.clone()),
            Needs::Connection { connection } => (RowKind::Connection, connection.to_string()),
            Needs::GitAccount { git_account } => (RowKind::GitAccount, git_account.to_string()),
            Needs::Channel { channel } => (RowKind::Channel, channel.clone()),
            Needs::Provider { provider } => (RowKind::Provider, provider.clone()),
        };
        RowRef { kind, id }
    }
}

/// How something work can need is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HealthState {
    #[default]
    Good,
    /// It works, slowly or in part. It blocks nothing, but shows.
    Degraded,
    Down,
    SignedOut,
}

impl HealthState {
    pub fn as_str(self) -> &'static str {
        match self {
            HealthState::Good => "good",
            HealthState::Degraded => "degraded",
            HealthState::Down => "down",
            HealthState::SignedOut => "signed_out",
        }
    }
    /// Whether work that needs it waits.
    pub fn blocks(self) -> bool {
        matches!(self, HealthState::Down | HealthState::SignedOut)
    }
}

/// The health of a place, an account or a connection, as the hub last
/// found it. Keyed by what it is the health of. With no row, it is good.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Health {
    pub of: Needs,
    pub state: HealthState,
    #[serde(default)]
    pub reason: String,
    /// Since when it is in this state.
    pub since: Millis,
    /// Good checks in a row while it still blocks: it recovers on the
    /// second, so a flapping connection does not release and block work
    /// every minute.
    #[serde(default)]
    pub good_in_a_row: u8,
    /// When it was last checked: every check moves it, an unchanged one
    /// too (which writes the row and no event).
    pub checked_at: Millis,
    /// When the hub means to check it next, if it said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_check_at: Option<Millis>,
    /// Its changes of state, oldest first: those of the last day, and the
    /// one before them, so each hour's worst state can be told
    /// ([`Health::hours`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<HealthChange>,
    /// A plugin's plan with its provider and what it allows, as its last
    /// `health` said (`PluginTier`). Kept when a later check says none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<crate::tier::PluginTier>,
    /// What kind of trouble its last check named, where a channel's plugin
    /// said (`auth_failed`, `rate_limited`, ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_kind: Option<String>,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// A state a thing's health took, and when.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HealthChange {
    pub at: Millis,
    pub state: HealthState,
}

/// A day of health, in hours.
pub const HEALTH_DAY: Millis = 24 * HEALTH_HOUR;
/// One cell of the day.
pub const HEALTH_HOUR: Millis = 60 * 60_000;

impl HealthState {
    /// How bad it is: good, then degraded, signed out, down.
    pub fn severity(self) -> u8 {
        match self {
            HealthState::Good => 0,
            HealthState::Degraded => 1,
            HealthState::SignedOut => 2,
            HealthState::Down => 3,
        }
    }
}

impl Health {
    /// A change of state, kept, and those older than a day let go but the
    /// last of them, which says how it was when the day began.
    pub fn record_change(&mut self, at: Millis, state: HealthState) {
        self.changes.push(HealthChange { at, state });
        let from = at - HEALTH_DAY;
        let old = self.changes.iter().filter(|c| c.at <= from).count();
        if old > 1 {
            self.changes.drain(..old - 1);
        }
    }

    /// The last day as 24 hourly cells, oldest first, the hour ending at
    /// `now` last: each the worst state it was in during that hour; none
    /// before anything was known of it.
    pub fn hours(&self, now: Millis) -> Vec<Option<HealthState>> {
        (0..24)
            .map(|n| {
                let start = now - HEALTH_DAY + n * HEALTH_HOUR;
                let end = start + HEALTH_HOUR;
                let before = self
                    .changes
                    .iter()
                    .rev()
                    .find(|c| c.at <= start)
                    .map(|c| c.state);
                self.changes
                    .iter()
                    .filter(|c| c.at > start && c.at < end)
                    .map(|c| c.state)
                    .chain(before)
                    .max_by_key(|state| state.severity())
            })
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Resolved {
    pub at: Millis,
    /// In a word: `closed`, `dropped`, `due`, `arrived`, `released`, `room`,
    /// `cleared`.
    pub how: String,
    /// The record's revision it was resolved at: what a check-in's delta
    /// counts it unblocked since, by revision rather than by time, so one
    /// resolved in the same millisecond as a check-in opened is never
    /// counted twice. None for one resolved before it was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<Revision>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Wait {
    pub on: WaitOn,
    /// Why it waits, in words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// Since when it is open: when it was set, or when what it needs went
    /// down. Stuck if silent counts from here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Millis>,
    /// The time after which still waiting means stuck.
    #[serde(default)]
    pub stuck_after: Option<Millis>,
    /// When the hub last looked. The hub records it.
    #[serde(default)]
    pub last_looked: Option<Millis>,
    /// How many looks in a row failed. The hub records it.
    #[serde(default)]
    pub failed_looks: u32,
    #[serde(default)]
    pub resolved: Option<Resolved>,
    /// On an item only: what its close must carry for this wait to count
    /// as met. Closed without it, the waiting item is skipped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<WaitCondition>,
    /// On an item only: what a skip of that item means here.
    #[serde(default, skip_serializing_if = "OnSkip::is_default")]
    pub on_skip: OnSkip,
}

impl Wait {
    pub fn open(&self) -> bool {
        self.resolved.is_none()
    }
}

/// The most tokens a close's `tags`, or each list of a condition, holds.
pub const RESULT_TOKENS_MOST: usize = 16;
/// The longest a result or tag token may be, in characters.
pub const RESULT_TOKEN_MOST: usize = 32;

// What an item's close must carry (`result`, `tags`) for a wait on it to
// be met: every list given must hold. Tokens: `a-z`, `0-9`, `_`, `-`, and
// `.` between two of `a-z`/`0-9`.
// Plain comments here and on its fields: a type's doc is said after each
// field's that names it, and the field says it already (`NewWait::when`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WaitCondition {
    // Its result is one of these.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "crate::command::null_as_default")]
    pub result_in: Vec<String>,
    // Its result is none of these (or none).
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "crate::command::null_as_default")]
    pub result_not_in: Vec<String>,
    // It has every one of these tags.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "crate::command::null_as_default")]
    pub has_tags: Vec<String>,
    // It has none of these tags.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "crate::command::null_as_default")]
    pub lacks_tags: Vec<String>,
}

impl WaitCondition {
    /// Nothing asked of the close.
    pub fn is_empty(&self) -> bool {
        self.result_in.is_empty() && self.result_not_in.is_empty() && self.has_tags.is_empty() && self.lacks_tags.is_empty()
    }

    /// Whether a close with this `result` and these `tags` meets it.
    pub fn matches(&self, result: Option<&str>, tags: &[String]) -> bool {
        (self.result_in.is_empty() || result.is_some_and(|r| self.result_in.iter().any(|t| t == r)))
            && !result.is_some_and(|r| self.result_not_in.iter().any(|t| t == r))
            && self.has_tags.iter().all(|t| tags.contains(t))
            && !self.lacks_tags.iter().any(|t| tags.contains(t))
    }
}

// What a skip of the item waited on means: `satisfy` meets the wait,
// `cascade_skip` skips the waiter too. A plain comment: the fields that
// name it say so.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OnSkip {
    // The skipped item counts as done: the wait is met (a join, or an
    // optional branch). Plain comments: a variant's doc becomes schema.
    #[default]
    Satisfy,
    // The waiting item is skipped too (a chained optional branch).
    CascadeSkip,
}

impl OnSkip {
    pub fn is_default(&self) -> bool {
        *self == OnSkip::Satisfy
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ItemState {
    Open,
    Later,
    Closed,
    Dropped,
}

impl ItemState {
    pub fn as_str(&self) -> &'static str {
        match self {
            ItemState::Open => "open",
            ItemState::Later => "later",
            ItemState::Closed => "closed",
            ItemState::Dropped => "dropped",
        }
    }
    /// Still owed: open, or put off until later.
    pub fn owed(&self) -> bool {
        matches!(self, ItemState::Open | ItemState::Later)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Claim {
    pub thread: ThreadId,
    pub lease_until: Millis,
    /// Which claim of the item it is: the record's revision when it was
    /// made, so a later claim always has a higher one. A close or a drop
    /// that names another epoch is from an earlier run and changes nothing.
    #[serde(default, skip_serializing_if = "is_zero_epoch")]
    pub epoch: u64,
    /// When it was claimed. Left out (a claim from before this was kept):
    /// the time of its epoch, else its thread's last doing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claimed_at: Option<Millis>,
    /// When the hub nudged its idle thread. Only the claim's own word on
    /// its item (a renewal, its scope set by its holder) clears it: a turn
    /// of its thread, the nudge's own among them, does not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nudged_at: Option<Millis>,
    /// Periodic check-ins it stayed stalled through; reset to 0 on the
    /// thread's next turn before a nudge, on the claim's own word on its
    /// item, and as the last wait of its item resolves (with `active_at`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub idle_check_ins: u32,
    /// When the claim was last active: its turn's ends before a nudge, its
    /// own word on its item at any time. Frozen at the last activity
    /// before a nudge, so the nudge's own turn never restarts the idle
    /// clock. Set by the hub too, to when the last wait of its item
    /// resolved: the time it waited on purpose never counts as idle. Not
    /// after a nudge, nor where its thread's last turn failed or that thread
    /// resolved the wait itself. Left out (a claim from before this was kept): its claim's
    /// time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_at: Option<Millis>,
}

impl Claim {
    /// A claim made now: active now, nothing nudged or counted yet.
    pub fn new(thread: ThreadId, lease_until: Millis, epoch: u64, now: Millis) -> Claim {
        Claim { thread, lease_until, epoch, claimed_at: Some(now), nudged_at: None, idle_check_ins: 0, active_at: Some(now) }
    }

    /// The claim's holder spoke for it on its item now (a renewal, its
    /// scope set): active from now, its nudge and stalled count cleared.
    pub fn touched(&mut self, now: Millis) {
        self.nudged_at = None;
        self.idle_check_ins = 0;
        self.active_at = Some(now);
    }
}

fn is_zero_epoch(n: &u64) -> bool {
    *n == 0
}

/// A run that no longer holds an item: its claim was handed on (a stuck
/// verdict with its reason, or a lapsed lease another thread took). Its
/// Done, Failed or Dropped is refused until it claims the item again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Fenced {
    pub thread: ThreadId,
    pub epoch: u64,
    pub why: String,
    /// Where that thread ran, or may have been tried, as its claim was taken
    /// back: what who is told `why` is weighed by, wherever it is set to run
    /// since. Kept where `why` may say more than the hub's own fixed words;
    /// empty otherwise, and on one from before it was kept: weighed then by
    /// where that thread runs now. Told to the member alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tried: Vec<crate::targets::ExecTarget>,
}

/// Who or what reported an item.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SourceOf {
    Thread {
        thread: ThreadId,
    },
    /// A message in a channel.
    Message {
        channel: String,
        message: String,
    },
    Run {
        run: RunId,
    },
    Note {
        note: NoteId,
    },
    /// An item, usually in another project.
    Item {
        item: ItemId,
    },
    Member {
        member: MemberId,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Source {
    pub from: SourceOf,
    pub at: Millis,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProofOf {
    Manual {
        note: String,
    },
    Answer {
        ask: AskId,
    },
    Event {
        name: String,
        #[serde(default)]
        thing: Option<ThingId>,
    },
    Check {
        name: String,
        #[serde(default)]
        thing: Option<ThingId>,
    },
}

/// What closed an item, when, by whom, and the version it was made for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Proof {
    pub what: ProofOf,
    pub at: Millis,
    pub by: Actor,
    #[serde(default)]
    pub version: Option<String>,
    /// The close's result, one token (`approve`, `changes_requested`):
    /// what conditional waits on the item read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    /// The close's tags, tokens conditional waits on the item read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    /// The same ask: the new report becomes a source of the existing item.
    Merge,
    /// The new item waits on the existing one.
    Queue,
    /// The new item is dropped, with a note why.
    Yield,
    /// Nothing covers it; Hive decides.
    Undecided,
    /// Both are about the same thing, and may run side by side
    /// (`item.decide_overlap`).
    ///
    /// Rollback: `Decision` has no `#[serde(other)]` fallback, so a build
    /// from before this variant cannot read an item holding an overlap
    /// decided `parallel`, closed ones included (its row fails to parse).
    /// Rolling a hub back past it needs those decisions rewritten first.
    Parallel,
}

/// Two items about the same thing, and what was decided about them.
/// Recorded, when filed, on each of the two whose own place sees the other:
/// on both, but for an item one of the assistant's conversations files
/// beside work, which names the work item alone (work never sees what the
/// conversation owes).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Overlap {
    pub other: ItemId,
    pub thing: ThingId,
    pub decision: Decision,
    /// The rule that decided, if one did.
    #[serde(default)]
    pub rule: Option<RuleId>,
    #[serde(default)]
    pub note: Option<String>,
    pub at: Millis,
}

/// One thing still owed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Item {
    pub id: ItemId,
    /// The project it is in. Empty when it belongs to a thread outside any.
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// Its outcome. Empty means it is owed by `thread`, or else unfiled in
    /// the project.
    #[serde(default)]
    pub outcome: Option<OutcomeId>,
    /// The thread that owes it, when it belongs to no outcome: a thread
    /// outside any project, or a discussion whose work has no outcome.
    #[serde(default)]
    pub thread: Option<ThreadId>,
    pub title: String,
    /// The brief, as text.
    #[serde(default)]
    pub body: String,
    pub rank: Rank,
    pub holder: Holder,
    pub closes_on: ClosesOn,
    #[serde(default)]
    pub waits_on: Vec<Wait>,
    pub state: ItemState,
    /// The earliest time one of its wakes is due. The hub keeps it.
    #[serde(default)]
    pub wake_due: Option<Millis>,
    /// How many times it came back.
    #[serde(default)]
    pub round: u32,
    /// The most times it may run: its rounds, and apart its helper runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_runs: Option<u32>,
    /// Helper runs on it so far, which count against `max_runs` too.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub helper_runs: u32,
    /// The member's ask, once it reached its limit and was sent back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_ask: Option<AskId>,
    /// It goes round until its proof arrives (a loop from a playbook):
    /// shown as one item with its round count.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub loops: bool,
    /// The kinds of action it will take, from the project's gates.
    #[serde(default)]
    pub gate: Vec<String>,
    /// The gates that came off it, in any of its rounds, each once: what
    /// tells one it carried from one an ask only named. The hub keeps it
    /// ([`Item::lift_gates`]); an item whose gates came off before this was
    /// kept has none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lifted: Vec<String>,
    #[serde(default)]
    pub claim: Option<Claim>,
    /// The run whose claim was last handed on: refused if it reports late.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fenced: Option<Fenced>,
    /// The repository its work is in, one of its project's. An outcome
    /// across several repositories shows each item's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(default)]
    pub sources: Vec<Source>,
    #[serde(default)]
    pub proof: Option<Proof>,
    #[serde(default)]
    pub overlaps: Vec<Overlap>,
    /// Why it was dropped, when it was.
    #[serde(default)]
    pub drop_note: Option<String>,
    /// Said to be stuck, with the reason in words. Cleared when the item
    /// next moves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stuck: Option<StuckSaid>,
    /// How many open items wait on it, directly or through others (an
    /// item or a hold it releases). The hub keeps it; left out at zero.
    #[serde(default, skip_serializing_if = "item_is_zero")]
    pub behind: u32,
    /// Where the task must run, as Hive said: the thread that claims it is
    /// started there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PlaceId>,
    /// The files and folders the task needs: the thread that claims it may
    /// read them on any connected node through the hub.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// The lanes it is in (lower case `[a-z0-9._/-]`, at most 8): a lane
    /// the project's policy limits (`lane_limits`) holds at most that many
    /// claimed items at once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lanes: Vec<String>,
    /// What its work touches (files or leaf folders; at most 32): never
    /// started beside claimed work or a busy thread whose paths or touches
    /// meet these. Unlike `paths`, reads nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub touches: Vec<String>,
    /// Where the thread that takes it runs, for this task alone: named on
    /// `item.file`, `item.hold` or an `item.batch` dispatch. Ahead of its
    /// role's, its project's and the workspace's target; a dispatch's own
    /// target is ahead of it. A role's own target is never changed by it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<crate::targets::ExecTarget>,
    /// The hub claims it and starts a worker in its role itself once it is
    /// ready, ungated, no open blocking ask its project's work sees is
    /// about it and the role has room; off, Hive places it. On for an item
    /// filed now unless filed off; turned off when a worker lets it go, its
    /// lease lapses, its claim is refused, it is handed back, or a blocking
    /// ask about it that its project's work sees is answered with no yes or
    /// withdrawn. Left out (a row from before hub-direct dispatch): off, so
    /// an upgrade never starts the backlog. Written either way, so a row
    /// read back says off rather than leaving it to be guessed.
    #[serde(default)]
    pub auto_dispatch: bool,
    /// How many workers the hub started on it ([`MAX_AUTO_DISPATCHES`] at
    /// most), counted against `max_runs` too.
    #[serde(default, skip_serializing_if = "item_is_zero")]
    pub auto_dispatches: u32,
    /// The note it was last handed on with (`item.hold`, trimmed; none when
    /// that hold gave none): what the next run is told, and what the
    /// check-in says of an item held back from the hub. Cleared once it is
    /// claimed, released, closed or dropped, and, where it says the item
    /// was placed (Hive's or the member's word on one that is Hive's to
    /// place), once the last thing it waits on, or its hold until a time,
    /// is over. Left out (a row from before it was kept, or none): the hub
    /// reads the newest hold's event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_note: Option<String>,
    /// The routine whose run filed it or handed it on last (invariant 9):
    /// a worker the hub starts on it is that run's doing too, as a helper
    /// begun on a routine's turn is ([`Thread::from_routine_turn`]). None
    /// for a person's or another agent's, and on a row an older hub wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_routine: Option<RoutineId>,
    /// Its words, or what it was handed on with, came by the hub's local key
    /// alone while a device was paired, or from a thread whose turns go back
    /// to it ([`Thread::local_key`]): so do the turns of a worker the hub
    /// starts on it. Kept once set, as its words are.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local_key: bool,
    /// The structured handoff packet it was last handed on with
    /// (`item.hold`'s `handoff` or `handoff_post`): told to the worker
    /// started on it, and taken by a thread made to claim it that names
    /// none. Each hand-on (an `item.batch` hold too) sets it again, or
    /// clears it. Not a git branch handoff (`gho_`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<crate::handoff::StoredHandoff>,
    /// The Hive thread placing it now: one that filed, handed on or readied
    /// it mid-turn. While that thread runs, the hub never starts it; cleared
    /// on a claim, by anyone else's hand, and as that thread's turn ends.
    /// One a wait readied that the hub may not start itself is the
    /// check-in's told of it instead (none when no check-in is told of it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placing: Option<ThreadId>,
    /// Held by [`Item::placing`] because a blocking ask about it was
    /// withdrawn as that Hive thread's turn was cut short: a hold that ends
    /// any way but that thread's carry-on finishing (failed, stopped,
    /// parked, archived, dropped from the queue) turns `auto_dispatch` off,
    /// as a withdrawn blocking ask does. Cleared with `placing`, by a
    /// blocking ask raised about it again, and once the carry-on completes.
    /// Kept by the hub.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(skip)]
    pub cut_hold: bool,
    /// Whose word last settled the work a worker started on it does and
    /// where: whoever filed it, handed it on, or named a place it needs. A
    /// worker the hub starts on it runs where that caller may put work
    /// ([`Thread::placed_by`]). Left out on a row from before it was kept:
    /// read from its first source. Kept by the record, told to no thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub placed_by: Option<Actor>,
    /// The threads that had it and let it go, oldest first: one entry each
    /// time a claim on it ends, written by the hub. Only the newest
    /// [`PAST_CLAIMS_KEPT`] are kept; `past_count` counts them all. Left
    /// out (a row from before it was kept): none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub past_claims: Vec<PastClaim>,
    /// How many claims on it have ended, those cut from `past_claims`
    /// included: what a list row shows ("3 past threads") without reading
    /// the history. The hub keeps it; left out at zero.
    #[serde(default, skip_serializing_if = "item_is_zero")]
    pub past_count: u32,
    /// The revision of its own last write, kept while the record has only
    /// recounted what waits behind it since (`behind`): a thread is told
    /// this as the row's revision (and the project's check-in reads it as
    /// when the row was last touched, [`Self::own_revision`]), so another
    /// wall's waiters coming and going never move it. Internal: stripped
    /// from `record.rows`, `items.closed` and command answers; carried only
    /// in the stored body and the member's own sync feed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub own_rev: Option<Revision>,
    /// Integrations whose data its words came from (hub-stamped, never a
    /// caller's): purged with them, by `hub.retention_purge`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
    pub rev: Revision,
    pub created_rev: Revision,
}

fn item_is_zero(n: &u32) -> bool {
    *n == 0
}

/// How a thread's claim on an item ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClaimEndReason {
    /// The item was closed while claimed.
    Finished,
    /// The claim was taken from it: its thread was archived, removed or
    /// said stuck, its project stopped, or the claim reclaimed by hand.
    Stopped,
    /// Its lease lapsed (taken over by another thread or not), or the hub
    /// took back a claim that stayed idle past the project's policy.
    TimedOut,
    /// It was let go without closing it, by whoever: released, handed on,
    /// parked or dropped.
    HandedBack,
}

/// A thread that had an item and let it go.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PastClaim {
    pub thread: ThreadId,
    /// Its thread's role, by name as it was when the claim ended; empty
    /// when the thread or its role is gone, or it has none.
    #[serde(default)]
    pub role: String,
    pub ended_how: ClaimEndReason,
    pub ended_at: Millis,
    /// The item's round when it ended, from 0: "Round 1" is `round + 1`.
    #[serde(default)]
    pub round: u32,
    /// When the claim began (its `Claim::claimed_at`). Left out for a claim
    /// that did not say, and on rows from before this was kept: read as
    /// unknown, never as from the start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claimed_at: Option<Millis>,
}

/// The most ended claims an item keeps in `past_claims`: the oldest go
/// first, and `past_count` still counts them.
pub const PAST_CLAIMS_KEPT: usize = 200;

/// The most workers the hub starts on one item by itself (hub-direct
/// dispatch); past it, Hive places it.
pub const MAX_AUTO_DISPATCHES: u32 = 3;

/// Who said an item is stuck, and why.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StuckSaid {
    /// The reason, in words. A screen shows it as the cause.
    pub reason: String,
    /// Its holder, the project's Hive, or the hub when a thread stayed
    /// quiet after its nudge.
    pub by: Actor,
    pub at: Millis,
}

pub(super) fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl Item {
    /// The revision of its own last write: its `rev`, or the one it had
    /// before the record only recounted what waits behind it (`own_rev`).
    /// What a thread is told as its revision, and what "untouched since"
    /// reads by: a waiter across a wall coming or going never moves it.
    pub fn own_revision(&self) -> Revision {
        self.own_rev.unwrap_or(self.rev)
    }

    /// How many rounds it has run: the first and each time it came back.
    /// Helper runs on it are counted apart, in `helper_runs`, against the
    /// same limit.
    pub fn runs(&self) -> u32 {
        self.round + 1
    }
    pub fn open_waits(&self) -> impl Iterator<Item = &Wait> {
        self.waits_on.iter().filter(|w| w.open())
    }
    /// Takes off it every gate that `off` picks, and keeps in `lifted` that
    /// it came off. The one way a gate comes off an item.
    pub fn lift_gates(&mut self, off: impl Fn(&str) -> bool) {
        for gate in std::mem::take(&mut self.gate) {
            if !off(&gate) {
                self.gate.push(gate);
            } else if !self.lifted.contains(&gate) {
                self.lifted.push(gate);
            }
        }
    }
    /// Notes a claim that ended: kept in `past_claims` (the newest
    /// [`PAST_CLAIMS_KEPT`]) and counted in `past_count`.
    pub fn push_past_claim(&mut self, past: PastClaim) {
        self.past_count = self.past_count.saturating_add(1);
        self.past_claims.push(past);
        if self.past_claims.len() > PAST_CLAIMS_KEPT {
            let cut = self.past_claims.len() - PAST_CLAIMS_KEPT;
            self.past_claims.drain(..cut);
        }
    }
}

/// An item's status. Derived by the hub; a caller never stores it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    You,
    Moving,
    Waiting,
    Stuck,
}

/// Why an item is stuck.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StuckFor {
    NoHolder,
    /// It is for an agent, waits on nothing, and no thread has claimed it.
    Unclaimed,
    LapsedLease,
    OverdueWake,
    WaitTooLong,
    /// Its holder or the project's Hive said so; the reason is on the
    /// item, in `stuck`.
    Said,
    /// The thread that held it stayed quiet after its nudge.
    Quiet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ItemStatus {
    pub status: Status,
    #[serde(default)]
    pub stuck_for: Option<StuckFor>,
    /// A wait could not be checked three times in a row.
    #[serde(default)]
    pub cannot_check: bool,
}

// ------------------------------------------------------------ playbook, hold

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Scope {
    Workspace,
    Project { project: ProjectId },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlaybookStep {
    pub title: String,
    /// The role that holds it.
    #[serde(default)]
    pub role: Option<RoleId>,
    pub closes_on: ClosesOn,
    #[serde(default)]
    pub gate: Vec<String>,
    /// The step goes round until its proof arrives: each return is a new
    /// round of the same item.
    #[serde(default, rename = "loop")]
    pub loops: bool,
    /// The earlier steps it waits on, by their place in the list (from
    /// 0). Left out, it waits on the step before it.
    #[serde(default)]
    pub waits_on: Option<Vec<usize>>,
    /// The most times its item may run (each round, and each helper run
    /// on it), however Hive drifts. Past it, the member is asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_runs: Option<u32>,
    /// Runs the step once per role, side by side; then a Keep step waits on all of them and
    /// Hive asks the member which to keep. With these, `role` is not set.
    ///
    /// The step runs once for each of these roles, side by side (say
    /// implementer A, B and C), and then a Keep step waits on all of them:
    /// Hive compares what each made and asks the member which to keep. The
    /// steps after it wait on the Keep step. With these, `role` is not set.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub side_by_side: Vec<RoleId>,
    /// False: Hive places its item.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub auto_dispatch: bool,
    /// Conditions on its waits, by the earlier step waited on.
    ///
    /// Each adds its wait if `waits_on` leaves it out; with no `waits_on`,
    /// the step waits only on these.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wait_rules: Vec<PlaybookWaitRule>,
}

// A condition on a step's wait on an earlier step. A plain comment: the
// field that names it says so (`PlaybookStep::wait_rules`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlaybookWaitRule {
    /// The earlier step, by its place in the list (from 0).
    pub step: usize,
    /// As an item wait's `when`: missed, this step is skipped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<WaitCondition>,
    /// As an item wait's `on_skip`.
    #[serde(default, skip_serializing_if = "OnSkip::is_default")]
    pub on_skip: OnSkip,
}

/// How this workspace handles one kind of work: written guidance and its
/// usual steps. Hive starts an outcome from it and adapts it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Playbook {
    pub id: PlaybookId,
    pub scope: Scope,
    pub name: String,
    #[serde(default)]
    pub guidance: String,
    #[serde(default)]
    pub steps: Vec<PlaybookStep>,
    /// Who made it (a member, a thread, the hub). Absent on playbooks made
    /// before it was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_by: Option<Actor>,
    /// Who last changed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_by: Option<Actor>,
    /// Its version: 1 when made or copied, one more on each change. Every
    /// earlier version is kept whole in its `playbook.updated` event.
    #[serde(default)]
    pub version: u64,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// What releases a hold.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Releases {
    /// An item closing.
    Item {
        item: ItemId,
    },
    Time {
        at: Millis,
    },
    /// A member's go. With no member named, any member's.
    Go {
        #[serde(default)]
        member: Option<MemberId>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HoldState {
    Active,
    Released,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Stamp {
    pub by: Actor,
    pub at: Millis,
}

/// One hold parks any selection of items and releases them together.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Hold {
    pub id: HoldId,
    pub reason: String,
    pub releases: Releases,
    pub set: Stamp,
    pub state: HoldState,
    #[serde(default)]
    pub released: Option<Stamp>,
    /// Integrations whose data its reason's words came from (hub-stamped,
    /// never a caller's): purged with them, by `hub.retention_purge`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
    pub rev: Revision,
    pub created_rev: Revision,
}

// -------------------------------------------------------------------- thing

/// Something outside the record that work is about.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Thing {
    pub id: ThingId,
    /// A free string a connection reports. No kinds are built in.
    pub kind: String,
    /// A free string: where the report came from.
    pub source: String,
    /// Normalized, so the same thing from two tools matches.
    pub key: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: Option<String>,
    /// What was last reported.
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub reported_at: Option<Millis>,
    /// The sealed compartment whose work alone this row is for. None: work
    /// outside every sealed compartment. One key has a row per wall, so
    /// nothing of a thing crosses a compartment's wall
    /// (`registry::Wall`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall: Option<CompartmentId>,
    pub rev: Revision,
    pub created_rev: Revision,
}

impl Thing {
    /// The wall this row is for.
    pub fn on_wall(&self) -> crate::registry::Wall {
        crate::registry::Wall::kept(self.wall.as_ref())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ItemThing {
    pub item: ItemId,
    pub thing: ThingId,
    /// How the item relates to the thing, as a free string.
    #[serde(default)]
    pub relation: String,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// The form of a key that two reports of one thing share: no surrounding
/// space, lower case, single spaces, no scheme, no trailing slash.
pub fn normalize_key(key: &str) -> String {
    let lowered = key.trim().to_lowercase();
    let mut text = lowered.split_whitespace().collect::<Vec<_>>().join(" ");
    for scheme in ["https://", "http://"] {
        if let Some(rest) = text.strip_prefix(scheme) {
            text = rest.to_owned();
            break;
        }
    }
    while text.ends_with('/') {
        text.pop();
    }
    text
}

// ------------------------------------------------------------------- notice

/// Something a person should know that needs no answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Notice {
    pub id: NoticeId,
    pub from: Actor,
    pub text: String,
    /// A repeat with the same key is dropped.
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default)]
    pub thread: Option<ThreadId>,
    pub at: Millis,
    /// One of the hub's own notices that is for the member, not an
    /// operational alert: a standing approval used where the member asked
    /// to hear of each use (`rule-use:`), a routine turned off that could
    /// not be asked about (`routine-failing:`), a yes to a setting the hub
    /// could not finish (`setting-lost:`), a routine its machine kept from
    /// running for a day, still on (`routine-infra:`), the Vault password
    /// changed (`vault-password:`), a payment the member denied that its
    /// provider did not cancel (`spend-not-cancelled:`), or is not known to
    /// have (`spend-cancel-unconfirmed:`), a new device signed in
    /// (`new-device:`), the key a device signs in with replaced
    /// (`device-key:`). Set by the record alone, from the hub's key. It
    /// stays the hub's, so no thread but the owner's assistant withdraws or
    /// supersedes it (not even that one, one of the Vault password, of a new
    /// device, of a device's key replaced or of a payment not cancelled, or
    /// not known to be:
    /// [`notice_members_alone`]) and *Can notify you* off never
    /// skips it; but it is listed in the Inbox and never ages, as an
    /// agent's notice. False on every other notice, and on a row written
    /// before it was kept.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub for_member: bool,
    /// No longer active: dismissed, withdrawn, superseded or (the hub's
    /// operational alerts alone, never one `for_member`) older than seven
    /// days. A client holds only the notices that are not.
    #[serde(default)]
    pub past: bool,
    /// Web pages it points at (`NoticePost::links`), as posted. None on a
    /// row written before they were kept.
    #[serde(default, deserialize_with = "crate::command::null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<crate::blocks::ReviewLink>,
    /// How many deliverables the notice pins (posted with it, or
    /// `deliverable.pin`), as the
    /// record last wrote them: an open client draws their place at once
    /// while it reads them. Always written, zero too: a row an older hub
    /// wrote has none, and a client reads that as unknown.
    #[serde(default)]
    pub pinned_deliverables_count: u32,
    /// The revision of the notice's last pin (`deliverable.pin`),
    /// unpinning included: a client reads the pins again when it moves.
    /// Zero (and omitted) until the notice is first pinned.
    #[serde(default, skip_serializing_if = "Revision::is_zero")]
    pub pins_rev: Revision,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// The keys of the hub's own notices that are for the member
/// ([`Notice::for_member`]), by how they start: a standing approval used
/// (`rule-use:{rule}:{seq}`), a routine turned off that could not be asked
/// about (`routine-failing:{routine}:{at}`), a yes to a setting the hub
/// could not finish (`setting-lost:{ask}:{part}`), a routine whose machine
/// has kept it from running for a day, still on
/// (`routine-infra:{routine}:{since}`), a pinned or rules wiki page an
/// integration's retention purge took back or archived
/// (`retention-revert:{page}:{version}:{integration}`), the Vault password
/// turned on, changed or turned off (`vault-password:{how}:{lock}:{at}`), a
/// payment the member denied that its provider let through and did not cancel
/// (`spend-not-cancelled:{ask}`), one it had let through and has not said was
/// cancelled (`spend-cancel-unconfirmed:{ask}`), a new device signed in
/// (`new-device:{device}`), the key a device signs in with replaced
/// (`device-key:{device}:{name}:{at}:{once}`). Every other notice of
/// the hub's is an operational alert.
pub const MEMBER_NOTICE_KEYS: [&str; 10] = ["rule-use:", "routine-failing:", "setting-lost:", "routine-infra:", "retention-revert:", VAULT_PASSWORD_NOTICE, SPEND_NOT_CANCELLED_NOTICE, SPEND_CANCEL_UNCONFIRMED_NOTICE, NEW_DEVICE_NOTICE, DEVICE_KEY_NOTICE];

/// Whether a notice posted by `from` under `key` (as kept) is one of the
/// hub's own for the member ([`MEMBER_NOTICE_KEYS`]). Never one anyone
/// else posts: a caller's key is kept under its own name, and only the
/// hub's notice is the hub's.
pub fn notice_for_member(from: &Actor, key: Option<&str>) -> bool {
    matches!(from, Actor::Hub) && key.is_some_and(|key| MEMBER_NOTICE_KEYS.iter().any(|start| key.starts_with(start)))
}

/// How the key of the notice of a denied payment its provider did not cancel
/// starts (`spend-not-cancelled:{ask}`).
pub const SPEND_NOT_CANCELLED_NOTICE: &str = "spend-not-cancelled:";

/// The same, of one its provider had let through before the member's no, and
/// has not said was cancelled (`spend-cancel-unconfirmed:{ask}`).
pub const SPEND_CANCEL_UNCONFIRMED_NOTICE: &str = "spend-cancel-unconfirmed:";

/// How the key of the hub's notice of a change to the Vault password starts.
pub const VAULT_PASSWORD_NOTICE: &str = "vault-password:";

/// How the key of the hub's notice of a new device starts.
pub const NEW_DEVICE_NOTICE: &str = "new-device:";

/// How the key of the hub's notice that the key a device signs in with was
/// replaced starts.
pub const DEVICE_KEY_NOTICE: &str = "device-key:";

/// Whether a notice is the member's alone to dismiss or withdraw, never the
/// owner's assistant's: one of the hub's that says the Vault password was
/// changed ([`VAULT_PASSWORD_NOTICE`]), that a device signed in
/// ([`NEW_DEVICE_NOTICE`]), that the key one signs in with was replaced
/// ([`DEVICE_KEY_NOTICE`]), or that a payment the member denied
/// was not cancelled, or not confirmed to be ([`SPEND_NOT_CANCELLED_NOTICE`],
/// [`SPEND_CANCEL_UNCONFIRMED_NOTICE`], each said once and never again), so no
/// thread hides one from them.
pub fn notice_members_alone(from: &Actor, key: Option<&str>) -> bool {
    matches!(from, Actor::Hub) && key.is_some_and(|key| [VAULT_PASSWORD_NOTICE, NEW_DEVICE_NOTICE, DEVICE_KEY_NOTICE, SPEND_NOT_CANCELLED_NOTICE, SPEND_CANCEL_UNCONFIRMED_NOTICE].iter().any(|start| key.starts_with(start)))
}

/// How long one of the hub's operational alerts (`Actor::Hub`, not
/// `for_member`) stays in what a client holds: seven days. Anyone else's,
/// and the hub's own for the member, stays until it is dismissed,
/// withdrawn or superseded.
pub const NOTICES_KEPT: Millis = 7 * 24 * 60 * 60 * 1000;

// --------------------------------------------------------------------- rule

/// Where a member said the words a rule rests on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SaidIn {
    /// A message in a thread, by its number in the thread's transcript.
    Message { thread: ThreadId, seq: u64 },
    /// An ask the member accepted.
    Ask { ask: AskId },
}

/// Where a rule comes from: a member, their exact words, when they said
/// them and where. A rule exists only because a member said it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Origin {
    pub member: MemberId,
    pub words: String,
    pub at: Millis,
    /// The message they said it in, or the ask they accepted. Empty when
    /// the member wrote the rule down themselves.
    #[serde(default)]
    pub said_in: Option<SaidIn>,
    /// The thread that wrote down a way of working it learned (never a standing approval);
    /// `words` are the rule's own. None: a member said it.
    ///
    /// The thread that learned a way of working and wrote the rule down on
    /// its own (never a standing approval): `member` is then the member it
    /// works for and `words` the rule's own text, not his. None: a member
    /// said it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RuleState {
    Active,
    Removed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Weekday {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

impl Weekday {
    /// The day of the week of a time, read in UTC. A workspace reads its
    /// days in its own time zone; the record does that.
    pub fn of(at: Millis) -> Weekday {
        // 1 Jan 1970 was a Thursday.
        let days = at.div_euclid(86_400_000);
        match (days + 3).rem_euclid(7) {
            0 => Weekday::Mon,
            1 => Weekday::Tue,
            2 => Weekday::Wed,
            3 => Weekday::Thu,
            4 => Weekday::Fri,
            5 => Weekday::Sat,
            _ => Weekday::Sun,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AtMost {
    pub count: u32,
    /// The length of the period, in milliseconds.
    pub period: Millis,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Limits {
    /// The minimum gap between two uses, in milliseconds.
    #[serde(default)]
    pub min_gap: Option<Millis>,
    #[serde(default)]
    pub at_most: Option<AtMost>,
    /// The days it may be used on. Empty means any day.
    #[serde(default)]
    pub days: Vec<Weekday>,
    #[serde(default)]
    pub ends_at: Option<Millis>,
}

/// A standing approval: a member's go for a kind of action, with limits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Standing {
    /// The gate it covers.
    pub gate: String,
    #[serde(default)]
    pub limits: Limits,
    /// Count uses per thing acted on, so that two projects acting on one
    /// shared thing share one limit.
    #[serde(default)]
    pub per_thing: bool,
    /// Things it never covers.
    #[serde(default)]
    pub never: Vec<ThingId>,
    #[serde(default)]
    pub notice_after_use: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RuleKind {
    /// How to work.
    Way,
    /// A standing approval.
    Standing { standing: Standing },
}

/// Something a member said should hold.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Rule {
    pub id: RuleId,
    /// The workspace or a project.
    pub scope: Scope,
    /// One role within the scope, if it holds for that role only.
    #[serde(default)]
    pub role: Option<RoleId>,
    pub text: String,
    pub origin: Origin,
    pub state: RuleState,
    pub kind: RuleKind,
    /// Used inside the workspace; never appears in anything that goes out.
    #[serde(default)]
    pub private: bool,
    /// The asks this rule answers. They are withdrawn when it is added.
    #[serde(default)]
    pub answers: Vec<AskId>,
    /// How many uses are in its log.
    #[serde(default)]
    pub uses: u32,
    #[serde(default)]
    pub last_used: Option<Millis>,
    #[serde(default)]
    pub removed: Option<Stamp>,
    /// The newer rule that contradicted this one and took its place.
    #[serde(default)]
    pub replaced_by: Option<RuleId>,
    pub rev: Revision,
    pub created_rev: Revision,
}

impl Rule {
    pub fn standing(&self) -> Option<&Standing> {
        match &self.kind {
            RuleKind::Standing { standing } => Some(standing),
            RuleKind::Way => None,
        }
    }
}

/// One line of a rule's log of uses.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RuleUse {
    pub rule: RuleId,
    pub seq: u32,
    #[serde(default)]
    pub item: Option<ItemId>,
    /// The item's round when it was used on it (`Item::round`). None: used on
    /// no item, or logged before uses kept it, which reads as round 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_round: Option<u32>,
    #[serde(default)]
    pub thing: Option<ThingId>,
    pub at: Millis,
    pub by: Actor,
    /// Written when the use fell inside the minimum gap.
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub inside_gap: bool,
    /// A member marked this use as wrong.
    #[serde(default)]
    pub wrong: bool,
    pub rev: Revision,
    pub created_rev: Revision,
}

// -------------------------------------------------------------- role, model

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Compact {
    #[default]
    Auto,
    Ask,
    Never,
}

// How much context a role's threads run with, where the harness offers a
// choice (Claude Code's 1M window): `default`, the model's own, or `200k`,
// capped (`modelOptions.contextWindow`). An opt-in cap only, never another
// model. Said in plain comments: a role tool's schema carries no more.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub enum ContextWindow {
    #[default]
    #[serde(rename = "default")]
    Default,
    #[serde(rename = "200k")]
    Cap200k,
}

impl ContextWindow {
    pub fn as_str(self) -> &'static str {
        match self {
            ContextWindow::Default => "default",
            ContextWindow::Cap200k => "200k",
        }
    }
}

/// Claude Code's prompt cache lifetime.
///
/// `promptCacheTtl`: a thread's own over its role's; other harnesses
/// ignore it.
/// None: the CLI picks (an hour on a Claude subscription within its
/// limits, five minutes on an API key, pill-router, Bedrock, Vertex or
/// Foundry).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub enum PromptCacheTtl {
    #[serde(rename = "5m")]
    Short5m,
    #[serde(rename = "1h")]
    Long1h,
}

impl PromptCacheTtl {
    pub fn as_str(self) -> &'static str {
        match self {
            PromptCacheTtl::Short5m => "5m",
            PromptCacheTtl::Long1h => "1h",
        }
    }

    /// How long the cache lives, in milliseconds.
    pub fn ttl_ms(self) -> Millis {
        match self {
            PromptCacheTtl::Short5m => 5 * 60 * 1000,
            PromptCacheTtl::Long1h => 60 * 60 * 1000,
        }
    }
}

/// The fewest context tokens `auto_compact_cold_over` may name: under it a
/// thread would compact on nearly every cold resume.
pub const AUTO_COMPACT_COLD_OVER_MIN: u64 = 10_000;

/// The fewest context tokens `auto_rotate_over` may name: under it a
/// thread would start a fresh session after nearly every turn.
pub const AUTO_ROTATE_OVER_MIN: u64 = 30_000;

/// The system's own work. Each is done by a role that is built in at
/// workspace scope and is the same for every project.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SystemJob {
    /// Judging actions.
    Judge,
    Recall,
    /// Writing down speech.
    Transcription,
    /// Naming threads.
    Titles,
    Cleanup,
}

impl SystemJob {
    pub const ALL: [SystemJob; 5] = [
        SystemJob::Judge,
        SystemJob::Recall,
        SystemJob::Transcription,
        SystemJob::Titles,
        SystemJob::Cleanup,
    ];

    /// Retired: judging actions and cleaning up are not shown and do
    /// nothing. Kept so records that name them still load.
    pub const RETIRED: [SystemJob; 2] = [SystemJob::Judge, SystemJob::Cleanup];
    /// The jobs System settings show a model for: naming threads, and Memory
    /// (under Memory). Writing down speech is Dictation's.
    pub const SHOWN: [SystemJob; 2] = [SystemJob::Titles, SystemJob::Recall];

    pub fn retired(&self) -> bool {
        Self::RETIRED.contains(self)
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            SystemJob::Judge => "judge",
            SystemJob::Recall => "recall",
            SystemJob::Transcription => "transcription",
            SystemJob::Titles => "titles",
            SystemJob::Cleanup => "cleanup",
        }
    }
}

/// The two roles every project starts with, and no others. Every other
/// role is made in the project as it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProjectRole {
    /// The thread the member talks to. It manages the project and starts
    /// and coordinates every other thread.
    Hive,
    /// Does the work.
    Workhorse,
}

impl ProjectRole {
    pub const BOTH: [ProjectRole; 2] = [ProjectRole::Hive, ProjectRole::Workhorse];

    pub fn as_str(&self) -> &'static str {
        match self {
            ProjectRole::Hive => "hive",
            ProjectRole::Workhorse => "workhorse",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Role {
    pub id: RoleId,
    /// The workspace or a project.
    pub scope: Scope,
    pub name: String,
    /// Set on the five roles that do the system's own work. Such a role
    /// takes a model, an effort and fallbacks; its other fields are not
    /// used. For Naming (`titles`) and Memory (`recall`) a model left unset,
    /// empty or `auto` means the hub picks one
    /// (`settings::system_job_model`); for the other jobs none turns the
    /// job off.
    #[serde(default)]
    pub built_in: Option<SystemJob>,
    /// Set on the two roles a project starts with. They keep their names
    /// and stay as long as the project does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_role: Option<ProjectRole>,
    /// The model its threads run on. On a built-in role: for Naming
    /// (`titles`) and Memory (`recall`), unset, empty or `auto` auto-selects
    /// (the harness's small model, else the workspace default:
    /// `settings::system_job_model`); for the other system jobs, none turns
    /// the job off.
    #[serde(default)]
    pub model: Option<String>,
    /// The harness its threads run in. A model is run by a harness
    /// that has a name for it. Where only one does, this may be empty and
    /// is that one; where more than one does, the role names one.
    #[serde(default)]
    pub harness: Option<String>,
    /// The source a multi-source harness (OpenCode, Pi) runs its model on:
    /// `account`, `pill_router` or `api:<provider>`, where the same model
    /// is on several of them ([`crate::api::resolve_turn_auth`]). None: the
    /// first of its sources that serves the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    /// The speed (service tier) its threads ask on its model, one it offers.
    /// It owns its model's speed: None is `standard` there (never the
    /// default's). A role with no model owns none. A member's alone to set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
    /// Ordered models, each with its harness, used when the model refuses
    /// or is not up. None means wait.
    #[serde(default)]
    pub fallbacks: Vec<Fallback>,
    /// Which items it may claim. A thread claims an item when the item
    /// is held for its role or for no role, and is within this.
    #[serde(default)]
    pub picks_up: PicksUp,
    /// The gates it may decide alone.
    #[serde(default)]
    pub may_decide: Vec<String>,
    /// Connections and places it may use.
    #[serde(default)]
    pub may_use: MayUse,
    /// Whether it may write text that goes outside.
    #[serde(default)]
    pub drafts_outward: bool,
    /// Its threads only read and share the folder they work in. Otherwise
    /// each of its threads gets a git worktree of its own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reads_only: bool,
    /// Whether the hub starts ready items held for it by itself (hub-direct
    /// dispatch). Off, Hive places them. Left out: on.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub auto_dispatch: bool,
    /// How much its harness must ask before it acts. None: the
    /// workspace's (`Workspace::asks_first`, everything accepted unless a
    /// member changed it in System).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asks_first: Option<AsksFirst>,
    /// How many threads in this role run at once, within its scope. Empty
    /// means no limit.
    #[serde(default)]
    pub at_once: Option<u32>,
    #[serde(default)]
    pub compact: Compact,
    /// The context window its threads run with. None: the harness's own.
    /// A member's alone to set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<ContextWindow>,
    /// Context tokens in use over which a thread of it, idle more than
    /// five minutes (its prompt cache cold) and compacting `auto`, is
    /// compacted before its next turn. None: never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_compact_cold_over: Option<u64>,
    /// Context tokens in use at which a project thread of it, idle and
    /// quiet, starts its next turn on a fresh session told a continuity
    /// brief. Never nudged, nor cut mid-turn. None: never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_rotate_over: Option<u64>,
    /// Its Claude Code threads' prompt cache lifetime ([`PromptCacheTtl`]),
    /// unless a thread names its own. None: the CLI's own choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_cache_ttl: Option<PromptCacheTtl>,
    /// When to use it: when other agents should hand work to this role,
    /// written for them (not what it does). Read from `when_to_use` too.
    #[serde(default, alias = "when_to_use")]
    pub text: String,
    /// Stuck if silent for, for this role's threads: minutes, in place of
    /// the project's. Empty: the project's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stuck_if_silent: Option<u32>,
    /// Where its threads run: a sandbox provider (or several, in order), a
    /// machine's Isolated VM, or a machine. Between a thread's own target
    /// and its project's (`targets::effective_for_role`). None: the
    /// project's, else the workspace's. A member's alone to set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<crate::targets::ExecTarget>,
    pub rev: Revision,
    pub created_rev: Revision,
}

impl Role {
    /// How much its harness asks before it acts: its own setting, else the
    /// workspace's.
    pub fn effective_asks_first(&self, workspace: AsksFirst) -> AsksFirst {
        self.asks_first.unwrap_or(workspace)
    }

    /// When other agents should hand work to it, as the role says.
    pub fn when_to_use(&self) -> &str {
        self.text.trim()
    }

    /// A role an agent may hand work to: a project's, not one of the five
    /// that do the system's own work.
    pub fn takes_handovers(&self) -> bool {
        self.built_in.is_none() && matches!(self.scope, Scope::Project { .. })
    }
}

/// Which items a role may claim. An empty list means the role does not
/// say, and anything in its scope will do.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PicksUp {
    /// The outcomes it works in: an item under one of them, or under a
    /// part of one.
    #[serde(default)]
    pub outcomes: Vec<OutcomeId>,
    /// What an item must close on.
    #[serde(default)]
    pub closes_on: Vec<ClosesOnKind>,
}

impl PicksUp {
    /// The role does not say which items it picks up.
    pub fn is_empty(&self) -> bool {
        self.outcomes.is_empty() && self.closes_on.is_empty()
    }
}

/// A model a role falls back on, with the harness that runs it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Fallback {
    pub model: String,
    /// Empty where only one harness has a name for the model.
    #[serde(default)]
    pub harness: Option<String>,
    /// The effort a turn asks of this model when the role falls back on
    /// it: one the model offers. Empty: chosen as for any other turn.
    ///
    /// Set or empty, a thread's turn effort is settled by
    /// `runner::turn_effort`, whose doc gives the order: named and clamped
    /// efforts interleave there, so no flat list holds it. The workspace
    /// default's counts on the default's model alone, the Assistant's only
    /// for a thread that follows it, and the model's default is asked only
    /// where none can be. A system job runs a set effort as given or is
    /// refused (`settings::system_job_fallbacks`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The speed (service tier) asked on this model, one it offers. None:
    /// `standard`. Never set for a system job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
}

impl From<&str> for Fallback {
    fn from(model: &str) -> Fallback {
        Fallback {
            model: model.to_owned(),
            harness: None,
            effort: None,
            speed: None,
        }
    }
}

impl From<String> for Fallback {
    fn from(model: String) -> Fallback {
        Fallback {
            model,
            harness: None,
            effort: None,
            speed: None,
        }
    }
}

/// How much of what its harness does is asked first. The hub's own commands
/// are held to the project's gates regardless.
///
/// How much of what a thread's harness does comes up for the judge before
/// it happens. What a value confines beside that is the harness's own. What
/// a thread does through the hub's own commands is checked against its
/// project's gates whatever this says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AsksFirst {
    /// It never asks: the harness accepts everything. The default.
    #[default]
    Nothing,
    /// Only what the harness would not do unasked, such as leaving its
    /// sandbox.
    Escalated,
    /// Every command it does not know to be harmless.
    Commands,
    /// Every command and every change to a file.
    Everything,
}

impl AsksFirst {
    /// How much it asks before, from nothing (0) to everything (3).
    pub fn level(self) -> u8 {
        match self {
            AsksFirst::Nothing => 0,
            AsksFirst::Escalated => 1,
            AsksFirst::Commands => 2,
            AsksFirst::Everything => 3,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MayUse {
    #[serde(default)]
    pub connections: Vec<ConnectionId>,
    #[serde(default)]
    pub places: Vec<PlaceId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ModelState {
    Up,
    /// The provider does not answer. The hub probes it.
    Down {
        since: Millis,
    },
    /// Every account that serves it is at a limit. `until` is empty where
    /// no end is known.
    Limited {
        #[serde(default)]
        until: Option<Millis>,
    },
    /// Every account that serves it needs signing in again.
    SignIn,
    /// No account serves it, or all are switched off.
    Off,
}

// What one provider calls a model. Not in the schema: `providers` says it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProviderName {
    pub provider: String,
    pub name: String,
}

// What one harness calls a model. Not in the schema: `harnesses` says it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HarnessName {
    pub harness: String,
    pub name: String,
}

/// The names a model goes by.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ModelNames {
    /// What each harness calls it. A harness that has a name for a
    /// model can run it.
    #[serde(default)]
    pub harnesses: Vec<HarnessName>,
    /// What each provider calls it.
    #[serde(default)]
    pub providers: Vec<ProviderName>,
}

/// Whose word a model row's efforts, or its speeds, are
/// ([`Model::efforts_by`], [`Model::speeds_by`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModelLevelsBy {
    /// A member's, who named them (`model.add`, `model.update` with
    /// `efforts`): never changed by anything else. Beside none (a model a
    /// member added naming none, or whose efforts one cleared), an account
    /// that serves the model or a harness that lists it may fill them in, and
    /// they are that source's from then; pill-router never does while they
    /// are the member's. A member's change of a model that names no efforts
    /// leaves them whose they were, and following it.
    Member,
    /// An account's that serves it, or did: as its provider listed them, or
    /// none where it said the model takes none.
    Account,
    /// Its family's, no account serving it having said.
    Family,
    /// pill-router's: as it names them, else the family's where it routes
    /// the model.
    PillRouter,
    /// A harness's own list, from a node's machine.
    Harness,
}

/// A model, keyed by its name. It has no limit of its own and no settings
/// beyond its names: how much runs at once is set by roles and places, and
/// what happens when it refuses or is not up is the role's `fallbacks`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Model {
    pub name: String,
    #[serde(default)]
    pub names: ModelNames,
    /// The efforts it offers.
    #[serde(default)]
    pub efforts: Vec<String>,
    /// Whose word its efforts are. None in rows from before it was kept, and
    /// where nothing has said any yet: what they hold is then told apart
    /// only by what each source offers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub efforts_by: Option<ModelLevelsBy>,
    /// The speeds (service tiers) it offers, canonical and slowest first
    /// ([`crate::catalog::SPEED_ORDER`]), its source's word as its efforts
    /// are: `["standard"]` known to run at `standard` alone; empty, not
    /// known, so a turn asks it nothing faster than `standard`
    /// ([`crate::api::clamp_speed`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speeds: Vec<String>,
    /// Whose word its speeds are, as `efforts_by`. Never a member's: no
    /// command sets a model's speeds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speeds_by: Option<ModelLevelsBy>,
    /// The accounts that serve it, by name.
    #[serde(default)]
    pub accounts: Vec<String>,
    pub state: ModelState,
    /// What it takes beside text. Empty: text only (deny by default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<crate::assistant::ModelInput>,
    /// Added by the hub because the workspace's pill-router routes it (no
    /// member or account made it): the only rows pill-router ever removes
    /// as it stops routing them. Any other row it turns back up from off,
    /// where a harness on it runs the model there and no member turned it
    /// off (`member_off`), and gives its efforts and speeds by whose word
    /// those are (`efforts_by`, `speeds_by`), never over a member's.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub from_pill_router: bool,
    /// Turned off by a member: its accounts emptied by hand (`model.update`
    /// with `accounts: []`). pill-router never turns such a row back up; it
    /// is cleared once the row has an account again (`model.update` naming
    /// one, or an account coming to serve it).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub member_off: bool,
    /// When this model last went from `Up` to `Off` by a hub or gateway
    /// state report (`hub.model_state`), used to debounce brief off/on
    /// blips before queued turns move onto a fallback in another harness.
    /// Cleared by any state other than `Off`, or by the hub's tick once the
    /// debounce is over. Empty for any other `Off`: turned off by a member,
    /// no account serves it, off from `Limited`, `Down` or `SignIn`, or an
    /// older row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off_since: Option<Millis>,
    /// Added by the hub because a harness signed in on a node's own machine
    /// lists it (`hub.harness_models_discovered`; no member, account or
    /// pill-router made it), by that harness's id: the only rows such a
    /// list ever removes as the harness stops listing them. A member's edit
    /// (`model.update`) takes the row over and clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_harness: Option<String>,
    /// The harnesses, by id, whose own list from a node's machine names it
    /// now (`hub.harness_models_discovered`), whoever made the row: what an
    /// AI lab's harness runs off its own account
    /// ([`crate::api::harness_native_models`]). Empty in rows from before,
    /// and for one no harness lists.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub listed_by: Vec<String>,
    /// Its context window, in tokens, as the harness that lists it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    /// The most it writes in one answer, in tokens, as the harness that
    /// lists it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u64>,
    pub rev: Revision,
    pub created_rev: Revision,
}

impl Model {
    /// The harnesses that have a name for it, each once, in the order given.
    pub fn harnesses(&self) -> Vec<String> {
        let mut harnesses: Vec<String> = Vec::new();
        for name in &self.names.harnesses {
            if !harnesses.contains(&name.harness) {
                harnesses.push(name.harness.clone());
            }
        }
        harnesses
    }

    /// Its maker's family ([`crate::catalog::model_family`]), by its name,
    /// else by a name a provider gives it.
    pub fn family(&self) -> Option<&'static str> {
        crate::catalog::model_family(&self.name).or_else(|| self.names.providers.iter().find_map(|p| crate::catalog::model_family(&p.name)))
    }

    /// Whether `harness` may run it by what it is alone, its own names and
    /// no account's id for it read ([`crate::api::model_runs_in`]): where
    /// harnesses have names for it, only those; else any but another
    /// maker's harness.
    pub fn fits_harness(&self, harness: &str) -> bool {
        crate::api::model_runs_in(self, harness, &[])
    }
}
