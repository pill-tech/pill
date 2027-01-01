//! What a thread's transcript holds: an append-only list of entries.
//!
//! Types only, and [`system_summary`]. The transcript is stored apart from
//! the record.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::*;

mod summary;
pub use summary::system_summary;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MessageFrom {
    Member { member: MemberId },
    Contact { contact: ContactId },
    Thread { thread: ThreadId },
    /// The hub or the record wrote it: a check-in, an answer to an ask, a
    /// wake, a turn taken up again, a routine's run. Sent only to a node
    /// that has the `system_message` wire feature
    /// ([`crate::wire::SYSTEM_MESSAGE_FEATURE`]); an older one is told it as
    /// from the thread itself ([`MessageFrom::Thread`] naming its own
    /// thread), as before.
    System {
        /// A short plain-English summary a thread's list may show while the
        /// message is collapsed ("Ask was answered", "Thread was resumed
        /// after restart"): one of fixed phrases ([`system_summary`]), never
        /// an id or a title. Not written when there is none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        summary: Option<String>,
    },
}

/// The summary of what a thread sends itself (`thread_send`,
/// `thread_send_attached`, `thread_steer` or a `continue_with`): its own
/// words, never shown as the member's. A [`MessageFrom::System`] with it is
/// not the hub's own words.
pub const SELF_SENT: &str = "Sent by this thread";

impl MessageFrom {
    /// Whether the hub sent it of itself to `thread`: a system message, or
    /// (from a hub, or to a node, from before `system_message`) one that
    /// names `thread` itself as who it is from.
    pub fn is_hubs_own(&self, thread: &ThreadId) -> bool {
        match self {
            MessageFrom::System { .. } => true,
            MessageFrom::Thread { thread: from } => from == thread,
            MessageFrom::Member { .. } | MessageFrom::Contact { .. } => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ActionState {
    Running,
    Done,
    Failed,
}

/// What kind of thing an action did, so a client can give it an icon and
/// sum a run of actions up in words ("Read 4 files, ran tests"). The node
/// says it; an older node leaves it out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ActionCategory {
    /// Read a file or a folder.
    Read,
    /// Wrote, edited, moved or deleted a file.
    Edit,
    /// Ran a command, a script or a job.
    Run,
    /// Searched files or code.
    Search,
    /// Fetched a page or searched the web.
    Web,
    /// Read or wrote the project's board.
    Board,
    /// Read or wrote the project's wiki.
    Wiki,
    /// Filed, claimed or moved an item, or kept a to-do list.
    Task,
    /// Started, asked or told another thread.
    Thread,
    /// Sent or read a message on a channel.
    Message,
    /// Asked or searched Memory.
    Memory,
    /// Made or read an image, a sound or a video.
    Media,
    /// Called an integration: an MCP server's tool or a connected service.
    Integration,
    /// Drove a browser or the desktop.
    Browser,
    /// Started or steered a harness subagent.
    Agent,
    /// Anything else, and a kind a newer node says that this one does not
    /// know (read as this, so a newer node never breaks an older reader).
    #[serde(other)]
    Other,
}

/// Whether an action is one a member reads, or harness plumbing a client
/// tucks away (a spilled output read back, a tool looked up, a lease
/// renewed). The node says it; an older node leaves it out, and a client
/// takes that as [`ActionVisibility::Normal`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ActionVisibility {
    /// Plumbing: left out of previews and step counts, shown folded.
    Internal,
    /// Shown as it is. Also a kind a newer node says that this one does
    /// not know, so nothing is ever hidden by mistake (serde reads an
    /// unknown name as the last variant, so this one stays last).
    #[serde(other)]
    Normal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Progress {
    Running,
    Done,
    Failed,
}

/// A subagent the harness itself started from one of the agent's calls
/// (not a Pill thread): what it was asked to do and how far it has got.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SubagentRun {
    /// The harness's id for the call that started it, when known. A nested
    /// subagent is found again by it when its own events arrive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// What it was asked to do, in the harness's words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub task: String,
    /// The model it was started on, when the call named one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The calls it has made so far, its own subagents' calls among them:
    /// a run's figures always cover everything under it.
    #[serde(default)]
    pub steps: u32,
    /// Of those, the ones that failed.
    #[serde(default)]
    pub failed: u32,
    /// What it is doing now (or did last): its own latest call. The one at
    /// the top says the latest call made anywhere under it, as it always has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<String>,
    /// How it stands, for a subagent under another subagent. The one at
    /// the top stands as the action that carries it does, and leaves it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<ActionState>,
    /// The subagents it started itself, each with its own figures, in the
    /// order they started.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<SubagentRun>,
}

/// Which way a question between two threads went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PeerDirection {
    /// This thread asked another.
    Outgoing,
    /// Another thread asked this one.
    Incoming,
}

/// How a question one thread asked another stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PeerAskState {
    /// The asker waits for the answer.
    Waiting,
    Answered,
    /// The asker stopped waiting; an answer may still come later.
    TimedOut,
    /// Sent without waiting for an answer.
    Sent,
    /// The asked thread ended without answering.
    Ended,
}

/// How an answer from another thread reached this one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PeerArrival {
    /// After the asker had stopped waiting for it.
    Late,
    /// For a question that was sent without waiting.
    Async,
    /// It woke the thread, which was not running.
    Woke,
}

/// How a question put to another model stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConsultState {
    Running,
    Done,
    Failed,
    TimedOut,
    /// Stopped where it stood at the asking agent's word, its session kept
    /// for a follow-up (Detachable Ops Phase 2); its answer is what it had
    /// said so far. Said only to a node that says
    /// [`crate::wire::CONSULT_WARM_SESSION_FEATURE`]: an older one is told
    /// [`ConsultState::Done`].
    Paused,
}

fn default_turn() -> u32 {
    1
}

fn is_turn_one(turn: &u32) -> bool {
    *turn <= 1
}

fn default_true() -> bool {
    true
}

/// One end of a handoff: a model (in a harness, at an effort), a place or
/// an account.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HandoffEnd {
    Model {
        model: String,
        /// The harness it runs in. Left out by an older hub.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        harness: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
    },
    Place { place: PlaceId },
    Account { account: String },
}

/// How a handoff's history was carried to the harness that takes the
/// thread ([`HandoffPayload::mode`], `EntryBody::Handoff`'s `mode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HandoffMode {
    /// The same harness on another model or effort: its live session goes
    /// on, nothing carried.
    InPlace,
    /// A native session of the target resumed, given only what came since
    /// it last ran (NH-3).
    ResumedDelta,
    /// The whole eligible conversation, as it was said.
    #[default]
    Verbatim,
    /// Older bulky tool output collapsed, the recent tail verbatim (NH-2).
    Pruned,
    /// A structured brief of the older part, the recent tail verbatim (NH-2).
    Compacted,
    /// A minimal recovery packet after the target refused the larger one.
    Recovery,
}


#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ThreadStatus {
    Queued,
    WaitingForModel,
    Nudged,
}

/// One file a message carried, kept by the hub under its id: drawn as a
/// chip beside the words, and opened from the hub's copy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MessageFile {
    pub id: AttachmentId,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mime: String,
}

/// The one small thing an action's folded line says beside its words
/// ([`EntryBody::Action::row_hint`]): what it was about, how much came back,
/// or a change's lines. Data, never words of a sentence: a client says it in
/// the member's language, and the label never says it.
///
/// Every field is optional, and a client draws only what it knows. A node
/// puts no bare phone number, address of a person, id, hash or ARN in
/// `target`: a folded line is read over a shoulder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ActionRowHint {
    /// Where or whom it was about, by name: a repository, a zone, a
    /// profile, a person's display name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// How many of `unit` came back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u64>,
    /// What `count` counts, as one of it, in the command's own word
    /// (`record`, `instance`) or one a client has words for (`pr`, `issue`,
    /// `result`, `match`, `row`). Three say what the number is instead:
    /// `exit` (a command's exit code), `post` (a board post's number), and,
    /// with no count, `sandbox` (`target` is its size).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// The lines a change put in and took out; said together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<u64>,
}

impl ActionRowHint {
    /// Whether it says nothing, and so is left out.
    pub fn is_empty(&self) -> bool {
        *self == ActionRowHint::default()
    }
}

/// One step of a Code Mode call: a tool its script called, as compact as
/// the timeline shows it ([`EntryBody::Action::inner_calls`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CodeModeStepSummary {
    /// The harness's id for the step's call.
    #[serde(default)]
    pub id: String,
    /// The tool called, by its canonical name ([`normalize_inner_tool_id`]).
    #[serde(default)]
    pub tool_id: String,
    /// The step as a member reads it.
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<ActionCategory>,
    /// Whether it went well; None while it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// The file it was about, when it was about one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Whether it is plumbing to tuck away ([`ActionVisibility::Internal`]:
    /// a lookup, a lease kept), as a direct call of its tool is. Left out
    /// when it is not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<ActionVisibility>,
    /// The integration it used, by its catalog id (`cloudflare`, `github`)
    /// or a custom plugin's, for its icon, as a direct call of it says it
    /// ([`EntryBody::Action::integration`]). Left out when it used none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integration: Option<String>,
    /// What its folded line says beside its words, as a direct call of it
    /// does ([`EntryBody::Action::row_hint`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_hint: Option<ActionRowHint>,
    /// The ids of what this step made (`itm_…`, `ask_…`), at most four,
    /// never the thread the call is of: its own chips, as a direct call of
    /// it shows them. The call's whole list is the action's
    /// ([`EntryBody::Action::created_entities`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub created_entities: Vec<String>,
    /// When it started, said again unchanged while it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Millis>,
    /// The pictures it returned (a screenshot), as
    /// [`EntryBody::Action::images`] names the call's own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
}

/// The most steps of one Code Mode call an entry keeps
/// ([`EntryBody::Action::inner_calls`]); the detail keeps as many. Its
/// first; those after them are counted ([`EntryBody::Action::inner_past`]).
pub const CODE_MODE_STEPS_KEPT: usize = 32;

/// The most tools one Code Mode call's entry names
/// ([`EntryBody::Action::inner_tools`]): with this many, one a step past
/// those kept first called may be missing. A retention purge reads entries
/// kept by it, so a higher one must still tell those kept at this.
pub const CODE_MODE_TOOLS_KEPT: usize = 32;

fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

/// The most pictures one Code Mode call's entry names, its steps' and its
/// own together ([`EntryBody::Action::images`]).
pub const CODE_MODE_IMAGES_KEPT: usize = 12;

/// The tools through which a harness runs a script that calls its other
/// tools (Code Mode): Pi's `codemode`, OpenCode's `execute`, Claude Code's
/// `REPL` and `Poll`, Codex's `exec` and `code_mode`.
pub const CODE_MODE_TOOLS: &[&str] = &["codemode", "execute", "REPL", "repl", "Poll", "exec", "code_mode"];

/// Whether `name` is a Code Mode tool ([`CODE_MODE_TOOLS`]).
pub fn is_code_mode_tool(name: &str) -> bool {
    CODE_MODE_TOOLS.contains(&name.trim())
}

/// Whether a call of `name`, given `input`, is a Code Mode call. `exec` is
/// also the canonical name of an ordinary shell command, so a call of it is
/// one only where it was given a script ([`code_mode_source`]); every other
/// Code Mode tool is one by its name alone.
pub fn is_code_mode_call(name: &str, input: Option<&serde_json::Value>) -> bool {
    let name = name.trim();
    is_code_mode_tool(name) && (name != "exec" || input.and_then(code_mode_source).is_some())
}

/// The script a Code Mode call was given: its `code`, `script` or `source`,
/// in what the harness gave it or, as a node keeps a call
/// (`{"kind": "unknown", "name": …, "input": {…}}`), in that call's own
/// `input`.
pub fn code_mode_source(input: &serde_json::Value) -> Option<&str> {
    fn script(at: &serde_json::Value) -> Option<&str> {
        ["code", "script", "source"].iter().find_map(|key| at.get(*key).and_then(serde_json::Value::as_str))
    }
    script(input).or_else(|| input.get("input").filter(|inner| inner.is_object()).and_then(script))
}

/// A tool a Code Mode script called, by its canonical name: the prefixes
/// harnesses put on Pill's own tools (`mcp__pill__`, `mcp:pill:`,
/// `tools.pill.`, `pill__`, `pill.`, `pill:`) taken off, so
/// `mcp__pill__item_file` and `tools.pill.item_file` are both `item_file`.
pub fn normalize_inner_tool_id(name: &str) -> String {
    let name = name.trim();
    for prefix in ["mcp__pill__", "mcp:pill:", "tools.pill.", "pill__", "pill.", "pill:"] {
        if let Some(rest) = name.strip_prefix(prefix).map(str::trim_start).filter(|rest| !rest.is_empty()) {
            return rest.to_owned();
        }
    }
    name.to_owned()
}

/// Whether `id` is a tool's id, never words a model or harness wrote for a
/// title: a name alone (letters, digits, `_`, `-`, `.`, at most 128 of them),
/// one under its server (`mcp:<server>:<tool>`), or a tool the hub serves by
/// its server's name (`pill:item_file`). A title with no space in it
/// (`<word>:summarize`, `<word>'s`) is none.
pub fn is_tool_id(id: &str) -> bool {
    let name = |id: &str| !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    if id.len() > 128 {
        return false;
    }
    if let Some(rest) = id.strip_prefix("mcp:") {
        return rest.split_once(':').is_some_and(|(server, tool)| name(server) && name(tool));
    }
    name(id) || id.strip_prefix("pill:").is_some_and(crate::tool_run::served)
}

/// The kinds of transcript entry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EntryBody {
    /// From a member, a contact, or another thread.
    Message {
        from: MessageFrom,
        text: String,
        /// The roles, models or projects it tags, drawn with it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        mentions: Vec<crate::mention::TurnMention>,
        /// The files it carried that the hub keeps (an upload, a line's
        /// photo), drawn as chips beside its words. Empty from an older
        /// node, which wrote them into its words as descriptors instead.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<MessageFile>,
        /// The channel it came in on, by the channel's name: none for a
        /// message from the app, another thread, or from before it was kept.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        via: Option<String>,
        /// Written by the member in the app (a thread's composer), not on a
        /// channel. False for anything else, and for a message kept before
        /// it was said.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        in_app: bool,
        /// Who sent it on that channel: one of a group's people, or the
        /// contact. Kept on every channel message (1:1 too; the app labels
        /// senders in groups alone). None from the app, or from an older
        /// node.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        via_from: Option<crate::rows::ChannelAddress>,
        /// The name the line showed for them, as the provider gave it (made
        /// safe, `untrusted`): theirs to choose, never a name the record
        /// resolved (the owner's for them, a contact's, `You`). Who they
        /// are is resolved live by the app, so a name the owner gives them
        /// later, or clears, relabels this message too. None where the line
        /// showed none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sender_name: Option<String>,
        /// Whether `thread.send_attached` wrote it (`Some(true)`), so a
        /// `pill-attached` block at its end is the hub's own; `Some(false)`
        /// for any other send (plain `thread.send`/`steer`, a channel, the
        /// hub's own), whose such block is its sender's words. None from
        /// before it was kept: the app falls back to who sent it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attached: Option<bool>,
    },
    /// The agent's reply.
    Text {
        text: String,
    },
    /// Streamed, then kept folded.
    Thinking {
        text: String,
    },
    /// One thing the agent did.
    Action {
        /// A plain label.
        label: String,
        state: ActionState,
        /// Where its output is kept.
        #[serde(default)]
        output: Option<String>,
        /// The job, if it started one.
        #[serde(default)]
        job: Option<JobId>,
        /// The harness's own subagent this call started, and how far it
        /// has got. Said again as the subagent works, so it shows live.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subagent: Option<SubagentRun>,
        /// What kind of thing it did, when the node said. Left out when
        /// not, as by an older node.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        category: Option<ActionCategory>,
        /// The tool it called, by its canonical name (`read_file`, `exec`,
        /// `board_read`, `mcp:<server>:<tool>`), for a client to match on
        /// rather than the label. Left out when not known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool_id: Option<String>,
        /// Whether it is plumbing to tuck away. Left out when the node did
        /// not say, read as [`ActionVisibility::Normal`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        visibility: Option<ActionVisibility>,
        /// The integration it used, by its catalog id (`cloudflare`,
        /// `github`) or a custom plugin's (`com.example.desk`), for a
        /// client to show its icon. Left out when it used none, when the
        /// node could not tell, and by an older node.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        integration: Option<String>,
        /// What its folded line says beside its words ([`ActionRowHint`]),
        /// so a client draws it without reading the detail. Left out when
        /// there is nothing to say, on a call that failed, and by an older
        /// node.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        row_hint: Option<ActionRowHint>,
        /// A Code Mode call's ([`is_code_mode_tool`]) tools its script called,
        /// each once, by its canonical name ([`normalize_inner_tool_id`]), in
        /// the order first called, at most [`CODE_MODE_TOOLS_KEPT`]. Left out
        /// for any other action.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        inner_tools: Vec<String>,
        /// A Code Mode call's steps, as compact as a timeline shows them, at
        /// most [`CODE_MODE_STEPS_KEPT`]; the whole of each is the action's
        /// detail's ([`crate::wire::ActionDetail::code_mode_calls`]).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        inner_calls: Vec<CodeModeStepSummary>,
        /// The ids of what a Code Mode call's steps made (`itm_…`, `out_…`,
        /// `thr_…`, `pag_…`, `ask_…`), each once, so their chips show at
        /// once without reading the detail.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        created_entities: Vec<String>,
        /// How many steps a Code Mode call's script took after the last of
        /// `inner_calls` ([`CODE_MODE_STEPS_KEPT`]): counted, so a long
        /// script never looks shorter than it was. Left out when none.
        #[serde(default, skip_serializing_if = "is_zero_u32")]
        inner_past: u32,
        /// The pictures a Code Mode call's script itself returned (Pi's
        /// `image()`), and those of steps past the ones kept: each the path
        /// of the copy its machine keeps, read as any file of the thread's
        /// is. One a step returned is that step's
        /// ([`CodeModeStepSummary::images`]), never said twice.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        images: Vec<String>,
    },
    /// What a turn changed, and a point the thread can be restored to.
    Changes {
        summary: String,
        restore_point: String,
        /// Each file it changed, so the entry shows as a tree or as diffs.
        /// One file's before and after is read through the node.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<TurnFile>,
    },
    /// A page shown inline.
    Page {
        page: PageId,
    },
    /// A helper thread and its state.
    Helper {
        thread: ThreadId,
        state: Progress,
    },
    Ask {
        ask: AskId,
    },
    Notice {
        notice: NoticeId,
    },
    Compaction {
        before: u64,
        after: u64,
        state: Progress,
        /// The summary the thread continued from.
        summary: String,
        /// What set it off, as the harness said (`auto`, `manual`). Left
        /// out where the harness said nothing, or it was read from a drop
        /// in the context used.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        trigger: Option<String>,
    },
    Handoff {
        from: HandoffEnd,
        to: HandoffEnd,
        state: Progress,
        #[serde(default)]
        carried: Vec<String>,
        #[serde(default)]
        left_out: Vec<String>,
        /// How the conversation was carried to the new harness. Left out
        /// by an older hub, and for a move of place or account.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<HandoffMode>,
        /// About how many tokens of it were carried.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        carried_tokens: Option<u64>,
        /// The context window it was fitted to, in tokens.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target_window: Option<u64>,
        /// The thread's handoff generation it began (`StartTurn::generation`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        generation: Option<u64>,
        /// The execution slots it left and took (`wire::foreground_slot`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from_slot: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to_slot: Option<String>,
    },
    Status {
        status: ThreadStatus,
    },
    /// A word from pill.dev, not the agent, at the start of a turn: the
    /// agent's earlier session was lost or retired, and this turn starts a
    /// new one. Never part of the reply.
    Note {
        text: String,
        /// The note marks a session rotated or its context cleared in place
        /// (`StartTurn::rotation_kind`): drawn as a divider in the thread's
        /// timeline, `text` its fallback. Left out on any other note, and by
        /// an older node.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        divider: Option<crate::rotation::RotationKind>,
    },
    /// A question one thread put to another, seen from either end. Said
    /// again in place as it is answered, times out or ends.
    PeerAsk {
        ask_id: String,
        direction: PeerDirection,
        /// The other thread: the one asked, or the one asking.
        peer_thread: ThreadId,
        /// A name for the other thread when its live title is not at hand.
        peer_label: String,
        /// The other thread's role, when it has one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        peer_role: Option<String>,
        question: String,
        /// The asker waits for the answer. Always said, unlike a consult's,
        /// which waits unless it says otherwise.
        blocking: bool,
        /// When it was asked: set once, then said again unchanged. The entry
        /// is said again as it changes, each time at the time it changed, so
        /// its start is kept here.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        asked_at: Option<Millis>,
        /// How long the asker waits, in milliseconds.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wait_ms: Option<u64>,
        /// The ask woke the asked thread to answer.
        #[serde(default)]
        woke: bool,
        state: PeerAskState,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answer: Option<String>,
        /// When it was answered; for [`PeerAskState::TimedOut`], when the
        /// asker stopped waiting (its wait ran out, its turn ended, it was
        /// archived, or the hub that held the wait restarted); for
        /// [`PeerAskState::Ended`], when the question came back unanswered
        /// or the session it was asked of ended.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answered_at: Option<Millis>,
    },
    /// An answer from another thread that came when nobody was waiting
    /// for it in the turn that asked.
    PeerAnswer {
        ask_id: String,
        peer_thread: ThreadId,
        peer_label: String,
        arrival: PeerArrival,
        answer: String,
    },
    /// Integrations the agent suggested to the owner
    /// (`integration_suggest`), said by the hub as the call is answered,
    /// so its card shows with what it named whether the tool was called
    /// directly or from inside a Code Mode script.
    IntegrationSuggest {
        /// The integrations suggested, by id, best first.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        integrations: Vec<String>,
        /// Those of them already connected.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        connected: Vec<String>,
        /// What the agent wants them for, as it said.
        #[serde(default)]
        reason: String,
        /// How it stands (`open`), when said.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<String>,
    },
    /// A question the agent put to another model, and its answer.
    Consult {
        consult_id: String,
        model: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        harness: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
        /// The role it was asked as, when one was named.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role: Option<RoleId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role_name: Option<String>,
        question: String,
        /// The model asked may only read.
        #[serde(default)]
        read_only: bool,
        /// The agent waits for the answer; it does unless it says otherwise.
        #[serde(default = "default_true")]
        blocking: bool,
        /// When it started: set once, then said again unchanged. The entry
        /// is said again as it changes, each time at the time it changed, so
        /// its start is kept here.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        started_at: Option<Millis>,
        state: ConsultState,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answer: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration_ms: Option<u64>,
        /// Which turn of the consult this is (Detachable Ops Phase 2): 1 for
        /// its first, N for its (N-1)th follow-up in its warm session. Each
        /// turn is an entry of its own (`consult:<id>` for the first,
        /// `consult:<id>:t<N>` after), so a follow-up never overwrites an
        /// earlier turn. Left out when 1 (an older side reads it so).
        #[serde(default = "default_turn", skip_serializing_if = "is_turn_one")]
        turn: u32,
    },
    /// One computer-use action of the agent's, on the desktop of the
    /// thread's node. Said when it starts and again, in place, when it ends.
    /// Only this thread's own: never another thread's.
    CuaAction {
        action: crate::cua::CuaActionEvent,
    },
    /// How the thread's hold on its node's desktop changed: it waits for
    /// another thread, drives it, or let it go.
    CuaLease {
        lease: crate::cua::CuaLeaseEvent,
    },
}

/// One entry of a thread's transcript.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Entry {
    pub thread: ThreadId,
    /// The entry's number within its thread, given by the node.
    pub seq: u64,
    pub at: Millis,
    #[serde(flatten)]
    pub body: EntryBody,
}

/// One file a turn changed, as its changes entry lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TurnFile {
    /// Relative to the repository, with `/`.
    pub path: String,
    /// `M` changed, `A` added, `D` deleted, `R` renamed.
    pub status: FileStatus,
    /// Its path before, for a rename.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    #[serde(default)]
    pub added: u32,
    #[serde(default)]
    pub removed: u32,
}

/// How a turn changed a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum FileStatus {
    #[serde(rename = "M")]
    Modified,
    #[serde(rename = "A")]
    Added,
    #[serde(rename = "D")]
    Deleted,
    #[serde(rename = "R")]
    Renamed,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every harness's Code Mode tool reads as one, and nothing else does.
    #[test]
    fn code_mode_tools_are_known_by_every_harnesss_name() {
        for name in ["codemode", "execute", "REPL", "repl", "Poll", "exec", "code_mode", " codemode "] {
            assert!(is_code_mode_tool(name), "{name}");
        }
        for name in ["read", "bash", "exec_command", "mcp__pill__exec", "", "Codemode"] {
            assert!(!is_code_mode_tool(name), "{name}");
        }
        assert_eq!(code_mode_source(&serde_json::json!({ "code": "a()" })), Some("a()"));
        assert_eq!(code_mode_source(&serde_json::json!({ "script": "b()" })), Some("b()"));
        assert_eq!(code_mode_source(&serde_json::json!({ "source": "c()" })), Some("c()"));
        assert_eq!(code_mode_source(&serde_json::json!({ "command": "ls" })), None);
        let kept = serde_json::json!({ "kind": "unknown", "name": "codemode", "input": { "code": "await tools.pill.read()" } });
        assert_eq!(code_mode_source(&kept), Some("await tools.pill.read()"), "a call as a node keeps it");
        assert!(is_code_mode_call("exec", Some(&serde_json::json!({ "kind": "unknown", "name": "exec", "input": { "script": "x" } }))));
        assert_eq!(code_mode_source(&serde_json::json!({ "input": "code" })), None);
        let shell = serde_json::json!({ "command": "ls" });
        assert!(!is_code_mode_call("exec", Some(&shell)), "a shell command is never Code Mode");
        assert!(!is_code_mode_call("exec", None));
        assert!(is_code_mode_call("exec", Some(&serde_json::json!({ "code": "await tools.pill.read()" }))));
        assert!(is_code_mode_call("codemode", None), "by name alone");
        assert!(is_code_mode_call("code_mode", Some(&shell)));
        assert!(!is_code_mode_call("bash", Some(&serde_json::json!({ "code": "x" }))));
    }

    /// Pill's own tools read by one name however a harness prefixed them.
    #[test]
    fn an_inner_tools_prefixes_are_taken_off() {
        for name in ["item_file", "pill.item_file", "pill__item_file", "mcp__pill__item_file", "mcp:pill:item_file", "tools.pill.item_file", "pill:item_file", "pill: item_file", " item_file "] {
            assert_eq!(normalize_inner_tool_id(name), "item_file", "{name}");
        }
        assert_eq!(normalize_inner_tool_id("mcp__github__search"), "mcp__github__search", "another server's stays its own");
        assert_eq!(normalize_inner_tool_id("pill."), "pill.", "nothing after the prefix: as it is");
        assert_eq!(normalize_inner_tool_id("notes:item_file"), "notes:item_file");
    }

    /// A tool's id is a name, alone or under its server; a title is none,
    /// whether or not it has a space.
    #[test]
    fn a_title_is_no_tool_id() {
        for id in ["read_file", "web.run", "mcp__github__search", "mcp:github:search", "mcp:gws-work:files.list", "pill:item_file"] {
            assert!(is_tool_id(id), "{id}");
        }
        let long = "a".repeat(129);
        for id in ["", "zephyrine_q3:summarize", "zephyrine's", "zephyrine/q3", "pill:zephyrine_q3", "mcp:zephyrine", "mcp::search", "mcp:a:b:c", "two words", long.as_str()] {
            assert!(!is_tool_id(id), "{id}");
        }
    }

    /// The new fields of an action are additive: an older entry reads with
    /// none, and none are written when there are none.
    #[test]
    fn an_actions_code_mode_fields_are_additive() {
        let old: EntryBody = serde_json::from_value(serde_json::json!({ "kind": "action", "label": "Ran a script", "state": "done" })).unwrap();
        let EntryBody::Action { inner_tools, inner_calls, created_entities, inner_past, images, .. } = &old else { panic!("{old:?}") };
        assert!(inner_tools.is_empty() && inner_calls.is_empty() && created_entities.is_empty() && *inner_past == 0 && images.is_empty());
        let written = serde_json::to_value(&old).unwrap();
        for key in ["inner_tools", "inner_calls", "created_entities", "inner_past", "images"] {
            assert!(written.get(key).is_none(), "{key}: {written}");
        }
        let step = CodeModeStepSummary { id: "c1".into(), tool_id: "read".into(), label: "Read a.rs".into(), category: Some(ActionCategory::Read), ok: Some(true), duration_ms: Some(3), path: Some("a.rs".into()), ..CodeModeStepSummary::default() };
        let new = EntryBody::Action {
            label: "Read a.rs".into(),
            state: ActionState::Done,
            output: None,
            job: None,
            subagent: None,
            category: Some(ActionCategory::Read),
            tool_id: Some("codemode".into()),
            visibility: None,
            integration: None,
            row_hint: None,
            inner_tools: vec!["read".into()],
            inner_calls: vec![step],
            created_entities: vec!["itm_1".into()],
            inner_past: 8,
            images: vec!["/n/uploads/a.png".into()],
        };
        let value = serde_json::to_value(&new).unwrap();
        assert_eq!(value["inner_calls"][0]["toolId"], "read");
        assert_eq!(value["inner_calls"][0]["durationMs"], 3);
        assert_eq!(value["created_entities"][0], "itm_1");
        assert_eq!((&value["inner_past"], &value["images"][0]), (&serde_json::json!(8), &serde_json::json!("/n/uploads/a.png")));
        assert_eq!(serde_json::from_value::<EntryBody>(value).unwrap(), new);
    }

    /// A folded line's hint is additive both ways: an entry and a step from
    /// before it read with none, none is written where there is none, a hint
    /// writes only what it says, and what a newer node adds to one is passed
    /// over.
    #[test]
    fn a_row_hint_is_additive() {
        let old: EntryBody = serde_json::from_value(serde_json::json!({ "kind": "action", "label": "Checked pull requests", "state": "done", "integration": "github" })).unwrap();
        assert!(matches!(&old, EntryBody::Action { row_hint: None, .. }), "{old:?}");
        assert!(serde_json::to_value(&old).unwrap().get("row_hint").is_none());
        let hint = ActionRowHint { target: Some("trading-core".into()), count: Some(14), unit: Some("pr".into()), ..ActionRowHint::default() };
        let said = serde_json::json!({ "target": "trading-core", "count": 14, "unit": "pr" });
        assert_eq!(serde_json::to_value(&hint).unwrap(), said);
        assert!(!hint.is_empty() && ActionRowHint::default().is_empty());
        let mut newer = said.clone();
        newer["tone"] = "calm".into();
        let entry: EntryBody = serde_json::from_value(serde_json::json!({ "kind": "action", "label": "Checked pull requests", "state": "done", "row_hint": newer })).unwrap();
        let EntryBody::Action { row_hint, .. } = &entry else { panic!("{entry:?}") };
        assert_eq!(row_hint.as_ref(), Some(&hint));
        assert_eq!(serde_json::to_value(&entry).unwrap()["row_hint"], said);

        let step: CodeModeStepSummary = serde_json::from_value(serde_json::json!({ "id": "c1", "toolId": "read", "label": "Read a.rs" })).unwrap();
        assert!(step.row_hint.is_none() && serde_json::to_value(&step).unwrap().get("rowHint").is_none());
        let step = CodeModeStepSummary { row_hint: Some(hint), ..step };
        let value = serde_json::to_value(&step).unwrap();
        assert_eq!(value["rowHint"], said, "in camelCase, as a step's other fields are");
        assert_eq!(serde_json::from_value::<CodeModeStepSummary>(value).unwrap(), step);
    }

    /// A step's parity fields (as a direct call of its tool says them) ride
    /// in camelCase, are left out when empty, and a step from before them
    /// reads with none.
    #[test]
    fn a_code_mode_steps_parity_fields_are_additive() {
        let old: CodeModeStepSummary = serde_json::from_value(serde_json::json!({ "id": "c1", "toolId": "read", "label": "Read a.rs", "ok": true })).unwrap();
        assert_eq!((old.visibility, old.integration.as_deref(), old.created_entities.len(), old.started_at), (None, None, 0, None));
        let bare = serde_json::to_value(&old).unwrap();
        for key in ["visibility", "integration", "createdEntities", "startedAt", "images"] {
            assert!(bare.get(key).is_none(), "{key} left out: {bare}");
        }
        let step = CodeModeStepSummary {
            id: "c2".into(),
            tool_id: "integration_exec".into(),
            label: "Listed Cloudflare zones".into(),
            visibility: Some(ActionVisibility::Internal),
            integration: Some("cloudflare".into()),
            created_entities: vec!["itm_1".into()],
            started_at: Some(42),
            images: vec!["/n/uploads/a.png".into()],
            ..CodeModeStepSummary::default()
        };
        let value = serde_json::to_value(&step).unwrap();
        assert_eq!(value["visibility"], "internal");
        assert_eq!(value["integration"], "cloudflare");
        assert_eq!(value["createdEntities"][0], "itm_1");
        assert_eq!(value["startedAt"], 42);
        assert_eq!(value["images"][0], "/n/uploads/a.png");
        assert_eq!(serde_json::from_value::<CodeModeStepSummary>(value).unwrap(), step);
    }

    /// An integration suggestion the hub says reads as the card reads it.
    #[test]
    fn an_integration_suggestion_is_its_own_kind_of_entry() {
        let entry = EntryBody::IntegrationSuggest { integrations: vec!["github".into(), "linear".into()], connected: vec!["github".into()], reason: "track issues".into(), state: Some("open".into()) };
        let value = serde_json::to_value(&entry).unwrap();
        assert_eq!(value, serde_json::json!({ "kind": "integration_suggest", "integrations": ["github", "linear"], "connected": ["github"], "reason": "track issues", "state": "open" }));
        assert_eq!(serde_json::from_value::<EntryBody>(value).unwrap(), entry);
        let odd: EntryBody = serde_json::from_value(serde_json::json!({ "kind": "action", "label": "Ran a script", "state": "done", "inner_calls": [{ "ok": true }] })).unwrap();
        let EntryBody::Action { inner_calls, .. } = odd else { panic!() };
        assert_eq!(inner_calls, vec![CodeModeStepSummary { ok: Some(true), ..CodeModeStepSummary::default() }], "a step missing its names still reads: the entry is never lost to it");
        let bare: EntryBody = serde_json::from_value(serde_json::json!({ "kind": "integration_suggest" })).unwrap();
        assert_eq!(bare, EntryBody::IntegrationSuggest { integrations: vec![], connected: vec![], reason: String::new(), state: None });
    }

    #[test]
    fn a_changes_entry_lists_its_files_and_reads_without_them() {
        let old: EntryBody = serde_json::from_value(serde_json::json!({
            "kind": "changes", "summary": "Changed 2 files", "restore_point": "rp_1"
        }))
        .unwrap();
        assert!(matches!(&old, EntryBody::Changes { files, .. } if files.is_empty()));
        let new = EntryBody::Changes {
            summary: "Changed 2 files".into(),
            restore_point: "rp_2".into(),
            files: vec![
                TurnFile {
                    path: "src/page.rs".into(),
                    status: FileStatus::Modified,
                    old_path: None,
                    added: 12,
                    removed: 3,
                },
                TurnFile {
                    path: "src/home.rs".into(),
                    status: FileStatus::Renamed,
                    old_path: Some("src/index.rs".into()),
                    added: 0,
                    removed: 0,
                },
            ],
        };
        let json = serde_json::to_value(&new).unwrap();
        assert_eq!(json["files"][0]["status"], "M");
        assert_eq!(json["files"][1]["status"], "R");
        assert_eq!(json["files"][1]["old_path"], "src/index.rs");
        assert_eq!(serde_json::from_value::<EntryBody>(json).unwrap(), new);
    }

    #[test]
    fn an_action_says_its_subagent_and_reads_without_one() {
        let old: EntryBody = serde_json::from_value(serde_json::json!({
            "kind": "action", "label": "ls", "state": "done"
        }))
        .unwrap();
        assert!(matches!(&old, EntryBody::Action { subagent: None, .. }));
        assert!(serde_json::to_value(&old).unwrap().get("subagent").is_none(), "no subagent, no field");
        let run = SubagentRun { task: "Scan the repo".into(), steps: 3, failed: 1, last: Some("Read src/lib.rs".into()), ..SubagentRun::default() };
        let new = EntryBody::Action { label: "Agent: Scan the repo".into(), state: ActionState::Running, output: None, job: None, subagent: Some(run), category: None, tool_id: None, visibility: None, integration: None, row_hint: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new(), inner_past: 0, images: Vec::new() };
        let json = serde_json::to_value(&new).unwrap();
        assert_eq!(json["subagent"]["task"], "Scan the repo");
        assert_eq!(json["subagent"]["steps"], 3);
        assert_eq!(json["subagent"]["last"], "Read src/lib.rs");
        assert_eq!(serde_json::from_value::<EntryBody>(json).unwrap(), new);
    }

    #[test]
    fn an_action_reads_without_its_category_tool_and_visibility_and_leaves_them_out() {
        let old: EntryBody = serde_json::from_value(serde_json::json!({
            "kind": "action", "label": "Read blocks.ts", "state": "done", "output": null, "job": null
        }))
        .unwrap();
        assert!(matches!(&old, EntryBody::Action { category: None, tool_id: None, visibility: None, .. }));
        let flat = serde_json::to_value(&old).unwrap();
        for absent in ["category", "tool_id", "visibility"] {
            assert!(flat.get(absent).is_none(), "{absent} is left out when it says nothing");
        }

        let new = EntryBody::Action {
            label: "Reading blocks.ts".into(),
            state: ActionState::Running,
            output: None,
            job: None,
            subagent: None,
            category: Some(ActionCategory::Read),
            tool_id: Some("read_file".into()),
            visibility: Some(ActionVisibility::Internal),
            integration: None,
            row_hint: None,
            inner_tools: Vec::new(),
            inner_calls: Vec::new(),
            created_entities: Vec::new(), inner_past: 0, images: Vec::new(),
        };
        let json = serde_json::to_value(&new).unwrap();
        assert_eq!(json["category"], "read");
        assert_eq!(json["tool_id"], "read_file");
        assert_eq!(json["visibility"], "internal");
        assert_eq!(serde_json::from_value::<EntryBody>(json).unwrap(), new);

        let mcp = EntryBody::Action {
            label: "Listed incidents".into(),
            state: ActionState::Done,
            output: None,
            job: None,
            subagent: None,
            category: Some(ActionCategory::Integration),
            tool_id: Some("mcp:betterstack:incidents".into()),
            visibility: Some(ActionVisibility::Normal),
            integration: None,
            row_hint: None,
            inner_tools: Vec::new(),
            inner_calls: Vec::new(),
            created_entities: Vec::new(), inner_past: 0, images: Vec::new(),
        };
        let json = serde_json::to_value(&mcp).unwrap();
        assert_eq!((json["category"].as_str(), json["visibility"].as_str()), (Some("integration"), Some("normal")));
        assert!(json.get("integration").is_none(), "none known, none said");
        assert_eq!(serde_json::from_value::<EntryBody>(json).unwrap(), mcp);
        // The integration it used, said and read back.
        let EntryBody::Action { label, state, output, job, subagent, category, tool_id, visibility, .. } = mcp else { unreachable!() };
        let with = EntryBody::Action { label, state, output, job, subagent, category, tool_id, visibility, integration: Some("better-stack".into()), row_hint: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new(), inner_past: 0, images: Vec::new() };
        let json = serde_json::to_value(&with).unwrap();
        assert_eq!(json["integration"], "better-stack");
        assert_eq!(serde_json::from_value::<EntryBody>(json).unwrap(), with);
    }

    #[test]
    fn action_categories_and_visibilities_say_their_snake_case_names_and_read_unknown_ones_safely() {
        let all = [
            (ActionCategory::Read, "read"),
            (ActionCategory::Edit, "edit"),
            (ActionCategory::Run, "run"),
            (ActionCategory::Search, "search"),
            (ActionCategory::Web, "web"),
            (ActionCategory::Board, "board"),
            (ActionCategory::Wiki, "wiki"),
            (ActionCategory::Task, "task"),
            (ActionCategory::Thread, "thread"),
            (ActionCategory::Message, "message"),
            (ActionCategory::Memory, "memory"),
            (ActionCategory::Media, "media"),
            (ActionCategory::Integration, "integration"),
            (ActionCategory::Browser, "browser"),
            (ActionCategory::Agent, "agent"),
            (ActionCategory::Other, "other"),
        ];
        for (category, name) in all {
            assert_eq!(serde_json::to_value(category).unwrap(), name);
            assert_eq!(serde_json::from_value::<ActionCategory>(serde_json::json!(name)).unwrap(), category);
        }
        for (visibility, name) in [(ActionVisibility::Normal, "normal"), (ActionVisibility::Internal, "internal")] {
            assert_eq!(serde_json::to_value(visibility).unwrap(), name);
            assert_eq!(serde_json::from_value::<ActionVisibility>(serde_json::json!(name)).unwrap(), visibility);
        }
        // A newer node's kind this one does not know never breaks the entry.
        assert_eq!(serde_json::from_value::<ActionCategory>(serde_json::json!("hologram")).unwrap(), ActionCategory::Other);
        assert_eq!(serde_json::from_value::<ActionVisibility>(serde_json::json!("whisper")).unwrap(), ActionVisibility::Normal);
    }

    #[test]
    fn a_subagent_run_nests_its_own_subagents_and_reads_as_before_without_them() {
        let old: SubagentRun = serde_json::from_value(serde_json::json!({ "task": "Scan", "steps": 2, "failed": 0 })).unwrap();
        assert_eq!((old.id.as_deref(), old.state, old.children.len()), (None, None, 0));
        let flat = serde_json::to_value(&old).unwrap();
        for absent in ["id", "state", "children"] {
            assert!(flat.get(absent).is_none(), "{absent} is left out when it says nothing");
        }
        let grandchild = SubagentRun { id: Some("n3".into()), task: "Run the tests".into(), steps: 1, state: Some(ActionState::Failed), ..SubagentRun::default() };
        let child = SubagentRun { id: Some("n2".into()), task: "Fix it".into(), steps: 3, failed: 1, state: Some(ActionState::Running), children: vec![grandchild], ..SubagentRun::default() };
        let run = SubagentRun { id: Some("a1".into()), task: "Plan".into(), steps: 5, failed: 1, children: vec![child], ..SubagentRun::default() };
        let json = serde_json::to_value(&run).unwrap();
        assert_eq!(json["id"], "a1");
        assert!(json.get("state").is_none());
        assert_eq!(json["children"][0]["state"], "running");
        assert_eq!(json["children"][0]["children"][0]["id"], "n3");
        assert_eq!(json["children"][0]["children"][0]["state"], "failed");
        assert_eq!(serde_json::from_value::<SubagentRun>(json).unwrap(), run);
    }

    #[test]
    fn a_question_between_threads_and_its_late_answer_read_and_write_their_wire_shape() {
        let peer: ThreadId = "thr_01M9DF61SEJ6NGZB3DED75JFQ3".parse().unwrap();
        let ask = EntryBody::PeerAsk {
            ask_id: "pa_1".into(),
            direction: PeerDirection::Incoming,
            peer_thread: peer.clone(),
            peer_label: "Workhorse".into(),
            peer_role: Some("Workhorse".into()),
            question: "Which branch?".into(),
            blocking: true,
            asked_at: Some(1_000),
            wait_ms: Some(120_000),
            woke: false,
            state: PeerAskState::TimedOut,
            answer: None,
            answered_at: None,
        };
        let json = serde_json::to_value(&ask).unwrap();
        assert_eq!(json["kind"], "peer_ask");
        assert_eq!(json["direction"], "incoming");
        assert_eq!(json["state"], "timed_out");
        assert_eq!(json["peer_thread"], peer.as_str());
        assert_eq!(json["asked_at"], 1_000);
        assert!(json.get("answer").is_none() && json.get("answered_at").is_none());
        assert_eq!(serde_json::from_value::<EntryBody>(json).unwrap(), ask);
        // The least a writer may send: what is optional is read as nothing.
        let least: EntryBody = serde_json::from_value(serde_json::json!({
            "kind": "peer_ask", "ask_id": "pa_2", "direction": "outgoing", "peer_thread": peer.as_str(),
            "peer_label": "Reviewer", "question": "Ready?", "blocking": false, "state": "sent"
        }))
        .unwrap();
        assert!(matches!(least, EntryBody::PeerAsk { woke: false, wait_ms: None, peer_role: None, asked_at: None, state: PeerAskState::Sent, .. }));
        assert!(serde_json::to_value(&least).unwrap().get("asked_at").is_none(), "no start, no field");
        for (state, said) in [
            (PeerAskState::Waiting, "waiting"),
            (PeerAskState::Answered, "answered"),
            (PeerAskState::Sent, "sent"),
            (PeerAskState::Ended, "ended"),
        ] {
            assert_eq!(serde_json::to_value(state).unwrap(), said);
        }

        let late = EntryBody::PeerAnswer { ask_id: "pa_1".into(), peer_thread: peer, peer_label: "Workhorse".into(), arrival: PeerArrival::Woke, answer: "main".into() };
        let json = serde_json::to_value(&late).unwrap();
        assert_eq!((json["kind"].as_str(), json["arrival"].as_str()), (Some("peer_answer"), Some("woke")));
        assert_eq!(serde_json::from_value::<EntryBody>(json).unwrap(), late);
        assert_eq!(serde_json::to_value(PeerArrival::Late).unwrap(), "late");
        assert_eq!(serde_json::to_value(PeerArrival::Async).unwrap(), "async");
    }

    #[test]
    fn a_consult_waits_by_default_and_keeps_what_it_was_given() {
        let least: EntryBody = serde_json::from_value(serde_json::json!({
            "kind": "consult", "consult_id": "cs_1", "model": "gpt-6.1", "question": "Is this sound?", "state": "running"
        }))
        .unwrap();
        let EntryBody::Consult { blocking, read_only, harness, role, answer, started_at, .. } = &least else { panic!("a consult: {least:?}") };
        assert!(*blocking, "a consult waits unless it says otherwise");
        assert!(!*read_only && harness.is_none() && role.is_none() && answer.is_none() && started_at.is_none());
        assert!(serde_json::to_value(&least).unwrap().get("started_at").is_none());

        let role: RoleId = "rol_01M97F0HQDXDRZVGH1J6FCRH5N".parse().unwrap();
        let done = EntryBody::Consult {
            consult_id: "cs_1".into(),
            model: "claude-opus-5-5".into(),
            harness: Some("claude-code".into()),
            effort: Some("high".into()),
            role: Some(role.clone()),
            role_name: Some("reviewer".into()),
            question: "Is this sound?".into(),
            read_only: true,
            blocking: false,
            started_at: Some(5_000),
            state: ConsultState::TimedOut,
            answer: None,
            error: Some("no answer in 10 minutes".into()),
            duration_ms: Some(600_000),
            turn: 1,
        };
        let json = serde_json::to_value(&done).unwrap();
        assert_eq!((json["kind"].as_str(), json["state"].as_str()), (Some("consult"), Some("timed_out")));
        assert_eq!(json["role"], role.as_str());
        assert_eq!(json["blocking"], false);
        assert_eq!(json["started_at"], 5_000);
        assert!(json.get("answer").is_none());
        assert_eq!(serde_json::from_value::<EntryBody>(json).unwrap(), done);
        for (state, said) in [(ConsultState::Running, "running"), (ConsultState::Done, "done"), (ConsultState::Failed, "failed")] {
            assert_eq!(serde_json::to_value(state).unwrap(), said);
        }
    }

    #[test]
    fn every_kind_of_entry_in_the_record_has_a_type() {
        let schema = serde_json::to_value(schemars::schema_for!(EntryBody)).unwrap();
        let text = schema.to_string();
        for kind in [
            "message",
            "text",
            "thinking",
            "action",
            "changes",
            "page",
            "helper",
            "ask",
            "notice",
            "compaction",
            "handoff",
            "status",
            "note",
            "peer_ask",
            "peer_answer",
            "consult",
        ] {
            assert!(
                text.contains(&format!("\"{kind}\"")),
                "no entry of kind {kind}"
            );
        }
        // The fields a re-said entry keeps its start in, and a run its own runs.
        for field in ["asked_at", "started_at", "answered_at", "children"] {
            assert!(text.contains(&format!("\"{field}\"")), "no field {field}");
        }
    }

    #[test]
    fn a_system_message_round_trips_with_and_without_its_summary() {
        let with = MessageFrom::System { summary: Some("Ask was answered".into()) };
        let json = serde_json::to_value(&with).unwrap();
        assert_eq!(json, serde_json::json!({ "kind": "system", "summary": "Ask was answered" }));
        assert_eq!(serde_json::from_value::<MessageFrom>(json).unwrap(), with);
        let without = MessageFrom::System { summary: None };
        let json = serde_json::to_value(&without).unwrap();
        assert_eq!(json, serde_json::json!({ "kind": "system" }), "no summary, no field");
        assert_eq!(serde_json::from_value::<MessageFrom>(json).unwrap(), without);
        assert_eq!(serde_json::from_str::<MessageFrom>(r#"{"kind":"system"}"#).unwrap(), without);
        // Inside a message entry, as the transcript keeps it.
        let entry = EntryBody::Message { from: with, text: "What happened:\n- x".into(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None };
        let json = serde_json::to_string(&entry).unwrap();
        assert_eq!(serde_json::from_str::<EntryBody>(&json).unwrap(), entry);
        // The senders there were before still read as they did.
        let thread = serde_json::json!({ "kind": "thread", "thread": "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV" });
        assert!(matches!(serde_json::from_value::<MessageFrom>(thread).unwrap(), MessageFrom::Thread { .. }));
        let member = serde_json::json!({ "kind": "member", "member": "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV" });
        assert!(matches!(serde_json::from_value::<MessageFrom>(member).unwrap(), MessageFrom::Member { .. }));
        // The schema names the new sender.
        let schema = serde_json::to_string(&schemars::schema_for!(MessageFrom)).unwrap();
        assert!(schema.contains("\"system\""), "{schema}");
    }

    #[test]
    fn the_hubs_own_message_is_a_system_one_or_one_from_the_thread_itself() {
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        let other: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap();
        assert!(MessageFrom::System { summary: None }.is_hubs_own(&thread));
        assert!(MessageFrom::System { summary: Some("Quiet check-in sent".into()) }.is_hubs_own(&thread));
        assert!(MessageFrom::Thread { thread: thread.clone() }.is_hubs_own(&thread));
        assert!(!MessageFrom::Thread { thread: other }.is_hubs_own(&thread));
        assert!(!MessageFrom::Member { member: "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap() }.is_hubs_own(&thread));
        assert!(!MessageFrom::Contact { contact: "ctc_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap() }.is_hubs_own(&thread));
    }

    /// A message kept before where it came from was said reads as from no
    /// channel and not from the app; one from a channel or the app says so,
    /// and neither field is written when it says nothing.
    #[test]
    fn where_a_message_came_from_is_read_back_and_an_old_one_says_nothing() {
        let old: EntryBody = serde_json::from_value(serde_json::json!({
            "kind": "message", "from": { "kind": "member", "member": "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV" }, "text": "Hi"
        }))
        .unwrap();
        let EntryBody::Message { via, in_app, .. } = &old else { panic!("a message") };
        assert_eq!((via, in_app), (&None, &false));
        let plain = serde_json::to_value(&old).unwrap();
        assert!(plain.get("via").is_none() && plain.get("in_app").is_none(), "{plain}");
        let texted = EntryBody::Message {
            from: MessageFrom::Member { member: "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap() },
            text: "On my way".into(),
            mentions: Vec::new(),
            files: Vec::new(),
            via: Some("iMessage".into()),
            in_app: false,
            via_from: None,
            sender_name: None,
            attached: None,
        };
        let value = serde_json::to_value(&texted).unwrap();
        assert_eq!(value["via"], "iMessage");
        assert!(value.get("in_app").is_none());
        assert_eq!(serde_json::from_value::<EntryBody>(value).unwrap(), texted);
        let typed = EntryBody::Message {
            from: MessageFrom::Member { member: "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap() },
            text: "On my way".into(),
            mentions: Vec::new(),
            files: Vec::new(),
            via: None,
            in_app: true,
            via_from: None,
            sender_name: None,
            attached: None,
        };
        let value = serde_json::to_value(&typed).unwrap();
        assert_eq!(value["in_app"], true);
        assert_eq!(serde_json::from_value::<EntryBody>(value).unwrap(), typed);
    }

    /// Whether `thread.send_attached` wrote a message is three ways: an
    /// older entry says nothing (`None`, never `false`: the app then reads
    /// it by its sender), and a known `true` or `false` is kept as said.
    #[test]
    fn whether_a_message_was_sent_attached_is_kept_three_ways_and_an_old_one_says_nothing() {
        let old: EntryBody = serde_json::from_value(serde_json::json!({
            "kind": "message", "from": { "kind": "member", "member": "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV" }, "text": "Hi"
        }))
        .unwrap();
        let EntryBody::Message { attached, .. } = &old else { panic!("a message") };
        assert_eq!(attached, &None);
        assert!(serde_json::to_value(&old).unwrap().get("attached").is_none());
        for said in [Some(true), Some(false)] {
            let entry = EntryBody::Message {
                from: MessageFrom::Thread { thread: "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap() },
                text: "Look\n\nAttached:\n```pill-attached\n{\"v\":1}\n```".into(),
                mentions: Vec::new(),
                files: Vec::new(),
                via: None,
                in_app: false,
                via_from: None,
                sender_name: None,
                attached: said,
            };
            let value = serde_json::to_value(&entry).unwrap();
            assert_eq!(value["attached"].as_bool(), said, "{value}");
            assert_eq!(serde_json::from_value::<EntryBody>(value).unwrap(), entry);
        }
    }

    /// One of a group's people: who sent it and what they were called are
    /// kept and read back; an older entry has neither and writes neither.
    #[test]
    fn a_group_message_keeps_who_sent_it_and_an_old_one_says_nothing() {
        let old: EntryBody = serde_json::from_value(serde_json::json!({
            "kind": "message", "from": { "kind": "contact", "contact": "ctc_01ARZ3NDEKTSV4RRFFQ69G5FAV" }, "text": "Hi", "via": "iMessage"
        }))
        .unwrap();
        let EntryBody::Message { via_from, sender_name, .. } = &old else { panic!("a message") };
        assert_eq!((via_from, sender_name), (&None, &None));
        let plain = serde_json::to_value(&old).unwrap();
        assert!(plain.get("via_from").is_none() && plain.get("sender_name").is_none(), "{plain}");
        let said = EntryBody::Message {
            from: MessageFrom::Contact { contact: "ctc_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap() },
            text: "Dinner at 8".into(),
            mentions: Vec::new(),
            files: Vec::new(),
            via: Some("iMessage".into()),
            in_app: false,
            via_from: Some(crate::rows::ChannelAddress { kind: "phone".into(), address: "+15550100".into() }),
            sender_name: Some("Maya".into()),
            attached: None,
        };
        let value = serde_json::to_value(&said).unwrap();
        assert_eq!(value["via_from"]["address"], "+15550100");
        assert_eq!(value["sender_name"], "Maya");
        assert_eq!(serde_json::from_value::<EntryBody>(value).unwrap(), said);
    }
}
