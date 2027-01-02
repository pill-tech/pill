//! Commands on resources, places, providers, the queue, jobs, pages, notes and nodes, and on where runs start.

use super::*;

// ----------------------------------------------- resource, place, provider

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ResourceAdd {
    #[serde(default)]
    pub id: Option<ResourceId>,
    pub name: String,
    pub at_once: u32,
    #[serde(default)]
    pub stock: Option<Stock>,
    /// Who may take it or wait on it. Left out: a project's thread's
    /// resource reaches only that project; anyone else's, everywhere.
    #[serde(default)]
    pub reach: Option<Reach>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ResourceUpdate {
    pub resource: ResourceId,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub at_once: Option<u32>,
    #[serde(default)]
    pub stock: Option<Stock>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnResource {
    pub resource: ResourceId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ResourceTake {
    pub resource: ResourceId,
    /// Who takes it. Left out, it is the calling thread.
    #[serde(default)]
    pub by: Option<Runner>,
    /// How long the hold lasts, in milliseconds. Left out, until given back.
    #[serde(default)]
    pub lease: Option<Millis>,
    /// How much of its stock is used up.
    #[serde(default)]
    pub amount: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ResourceGiveBack {
    pub resource: ResourceId,
    #[serde(default)]
    pub by: Option<Runner>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlaceAdd {
    #[serde(default)]
    pub id: Option<PlaceId>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub provider: String,
    pub name: String,
    /// Hub or node. Left out, a node.
    #[serde(default, deserialize_with = "null_as_default")]
    pub kind: PlaceKind,
    #[serde(rename = "where")]
    pub location: Where,
    pub at_once: u32,
    pub when_full: WhenFull,
    /// How long an idle thread is kept there. Left out, the place's own way.
    #[serde(default)]
    pub keeps_idle: Option<Millis>,
    /// How a harness there is updated. Left out, a member is asked
    /// first.
    #[serde(default)]
    pub updates: Option<Updates>,
    /// The provider's region it runs in (`fra1`), where it has one.
    #[serde(default)]
    pub region: Option<String>,
    /// Whose threads it runs. Left out, everywhere.
    #[serde(default)]
    pub reach: Option<Reach>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlaceUpdate {
    pub place: PlaceId,
    #[serde(default)]
    pub name: Option<String>,
    /// Hub or node.
    #[serde(default)]
    pub kind: Option<PlaceKind>,
    #[serde(default)]
    pub at_once: Option<u32>,
    #[serde(default)]
    pub when_full: Option<WhenFull>,
    #[serde(default)]
    pub state: Option<PlaceState>,
    #[serde(default)]
    pub keeps_idle: Option<Millis>,
    #[serde(default)]
    pub updates: Option<Updates>,
    /// Set to empty `keeps_idle`, so the place's own way holds again.
    #[serde(default, deserialize_with = "null_as_default")]
    pub clear_keeps_idle: bool,
    /// Its provider's region. Empty text clears it.
    #[serde(default)]
    pub region: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnPlace {
    pub place: PlaceId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProviderInstall {
    pub name: String,
    #[serde(default)]
    pub settings: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnProvider {
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProviderAdd {
    /// `decisions`: a provider of decision models.
    pub kind: crate::rows::ProviderKind,
    pub name: String,
    /// Where it is reached, `https://`; its decisions are at
    /// `{base_url}/decisions`.
    pub base_url: String,
    /// The name its key is kept under, from the secret form. Never the
    /// key itself.
    pub key_ref: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetDecisionModel {
    /// The decision model, by its name at the provider. Empty clears it.
    pub model: String,
    /// The decisions provider it is reached through, by its name: one added
    /// already (`provider_add`).
    #[serde(default, deserialize_with = "null_as_default")]
    pub provider: String,
}

// -------------------------------------------------------------------- queue

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnQueued {
    /// The thread or job that waits.
    pub who: Runner,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct QueueMove {
    pub who: Runner,
    /// What it now waits for.
    pub to: Capacity,
}

// ---------------------------------------------------------- job, page, note

/// The most characters of a job's command: the record refuses a longer
/// one, and `job_start`'s schema says so (`maxLength`).
pub const JOB_COMMAND_MOST: usize = 8_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(transform = thread_left_out)]
pub struct JobStart {
    #[serde(default)]
    pub id: Option<JobId>,
    pub thread: ThreadId,
    /// Runs under /bin/sh: wrap bashisms in bash -lc '…'. Over 8,000 characters: a file.
    #[schemars(length(max = JOB_COMMAND_MOST))]
    pub command: String,
    /// The thread's own only. Not with `sandbox`.
    #[serde(default)]
    pub place: Option<PlaceId>,
    // Run it in a sandbox, not on the thread's machine (`JobSandbox` says
    // so itself, all a model reads of it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<crate::sandbox_jobs::JobSandbox>,
    /// Env var to a kept secret's name (`{"KEY": "name"}`).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "BTreeMap::is_empty")]
    pub secrets: BTreeMap<String, String>,
    /// Approved ask giving a login in `secrets` its password.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_ask: Option<AskId>,
    /// Wake the thread once it ends (default).
    // The default is a thread's own: a job the member starts himself wakes
    // nobody unless this says so (`reduce::job::start`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notify_on_end: Option<bool>,
    /// Another machine (id/name, `places_list`) taking commands. Not with `sandbox`.
    // A name too (`hub::tools::job_node_named` makes it the id before the
    // record reads it): the schema says a string, never the id's pattern,
    // so a harness that checks its input sends a name as given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub node: Option<NodeId>,
    /// To run in (absolute or `~/...`); remote default: home. Not with `sandbox`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Only if already allowed: never asks.
    // Left out of what is sent and kept while false, so a job asked before
    // it was and one that says `false` read as the same (`said_himself`).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "is_false")]
    pub if_allowed: bool,
}

/// `job_start`'s schema says no `thread` as required (Hill-Climb Wave
/// 5C): a thread that leaves it out runs the job as its own, the hub
/// filling it in before the record reads the call (`hub::tools`,
/// `job_start_filled`), so a strict client (Pi's Ajv) never refuses one
/// without it. What the record takes is unchanged.
fn thread_left_out(schema: &mut schemars::Schema) {
    if let Some(serde_json::Value::Array(required)) = schema.get_mut("required") {
        required.retain(|name| name.as_str() != Some("thread"));
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnJob {
    // B95: also read as `id`, the key `job_start` answers with. Not in the schema.
    #[serde(alias = "id")]
    pub job: JobId,
}

/// `consult.cancel`: an in-flight `consult_model` stopped, by its id, or
/// every one running for a thread. Done by the hub, never the record.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConsultCancel {
    /// The consult to cancel (`cst_…`), as `consult_model` returns it.
    ///
    /// Also read as `id` or `consult`.
    #[serde(default, alias = "id", alias = "consult", skip_serializing_if = "Option::is_none")]
    pub consult_id: Option<String>,
    /// Cancel every consult running for this thread (with `consult_id`:
    /// only that one, and only if it is this thread's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
}

/// `consult.pause`: a running `consult_model` paused by its id, as a
/// client's Pause on its card asks: its node stops its turn where it stands
/// and keeps its session for a follow-up. Done by the hub, never the
/// record; never a cancel (`consult.cancel`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConsultPause {
    /// The consult to pause (`cst_…`), as `consult_model` returns it.
    ///
    /// Also read as `id` or `consult`.
    #[serde(alias = "id", alias = "consult")]
    pub consult_id: String,
    /// Only this turn of it (1 for its first): refused, nothing paused,
    /// where another turn of it runs now, so a press on Turn 1's card sent
    /// late never pauses Turn 2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<u32>,
}

/// What the hub saw of a job on its node: it started, or it ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct JobStateSet {
    pub job: JobId,
    pub state: JobState,
    #[serde(default)]
    pub exit_code: Option<i32>,
    /// Why it failed or stopped, in words.
    #[serde(default)]
    pub reason: Option<String>,
    /// Where a sandbox job runs and why, once it has a provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<crate::sandbox_jobs::JobPlacement>,
    /// On its end: how many bytes it printed in all.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "is_zero_u64")]
    pub output_bytes: u64,
    /// On a failure: the last of what it printed, already redacted, at
    /// most [`crate::JOB_ENDED_TAIL_BYTES`] bytes on a character boundary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tail: Option<String>,
    /// The sandbox a job made and keeps (`sandbox.keep`), once made. Said of
    /// an ended job too, with where it is (`placement`), where its row names
    /// none: it ended before the record was told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_id: Option<String>,
    /// The sandbox it kept is destroyed. Said of an ended job too, in its
    /// own end state again, when its sandbox is destroyed after it ended.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub sandbox_destroyed: bool,
}

fn is_zero_u64(n: &u64) -> bool {
    *n == 0
}

/// `hub.sandbox_destroying`: the hub is about to ask a provider to destroy
/// the sandbox `job` kept (`destroying`), or that ask failed and the
/// sandbox is still there (`!destroying`). Marked, no job is started in it
/// nor is it previewed until it is said destroyed or the mark is cleared;
/// refused while a job is queued or running in it, so a job is never
/// started in a sandbox being destroyed, nor one destroyed under a job.
/// Refused too while another destroy's mark holds (`being destroyed
/// already`). A mark never cleared (a hub that stopped mid-destroy) lapses
/// after [`crate::SANDBOX_DESTROYING_HOLD_MS`] (10 minutes).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxDestroying {
    pub job: JobId,
    pub destroying: bool,
}

/// `hub.job_observed`: a thread read the output of a job that has ended
/// (`job_output`), so what would still wake it for that end is let go.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct JobObserved {
    pub job: JobId,
    pub thread: ThreadId,
    /// The turn whose call answered it (an `op_wait`, `op_cancel` or
    /// `job_start` that waited), when one did: skipped once that turn no
    /// longer runs, so a wait its node let go never takes the end from a
    /// later turn. Left out (`job_output`, or an older hub): unchecked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<TurnId>,
}

/// `hub.peer_observed`: a thread's `op_wait` (or `op_cancel`) answered it
/// what came back for a question it asked a peer, whose answer the record
/// had queued as a message for it (its asking turn was over). That message
/// leaves its queue if no turn has taken it yet, so the thread is told it
/// once: `Done` when one was let go, `Skipped` when none waits.
///
/// Also what `hub.peer_reading` is given, before such a call answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PeerObserved {
    pub asker: ThreadId,
    /// The question's bare id, as the record keeps it.
    pub question: String,
    /// The turn whose call answered it, when one did: skipped once that
    /// turn no longer runs (it ended, held work between turns, or a later
    /// turn took its place), so the message stays to wake the thread. Left
    /// out (an older hub, or a call made between turns): the asker need
    /// only run or hold work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<TurnId>,
}

/// `hub.cancel_peer`: the thread that asked a peer a question withdrew it
/// (`op_cancel` of its `pa_` handle). The question leaves the peer's open
/// questions (and its queue, where it still waits there for a turn of its
/// own), the asker's wait on it ends, and it comes back unanswered marked
/// `self_cancelled`, so the asker is never told what it did itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CancelPeer {
    pub asker: ThreadId,
    /// The question's bare id, as the record keeps it.
    pub question: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// `hub.card_action`: what a card's viewers sent, on its way to the card's
/// thread as a message of the hub's own, queued for a turn as `thread.send`
/// queues one. A thread the hub auto-settled is brought back for it first,
/// in the same write; one settled by hand, or in an archived project,
/// refuses it. No other word of the hub's brings a settled thread back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CardActionTold {
    pub thread: ThreadId,
    /// The whole message, its viewers' words already fenced as untrusted.
    pub text: String,
}

/// How replies and asks are read aloud when Play is pressed: a voice by
/// its name (as the device's speech lists it; none, the device's own) and
/// a speed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetReadAloud {
    #[serde(default)]
    pub voice: Option<String>,
    /// From 0.5 to 2; 1 is the voice's own.
    #[serde(default)]
    pub rate: Option<f32>,
    /// After reading, listen for a spoken answer. On unless set off.
    #[serde(default)]
    pub listen_after: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PageCreate {
    #[serde(default)]
    pub id: Option<PageId>,
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default)]
    pub thread: Option<ThreadId>,
    pub title: String,
    /// A free string: `markdown`, `html`, `text`...
    #[serde(default, deserialize_with = "null_as_default")]
    pub kind: String,
    /// The first version's content. The hub keeps it and gives the record
    /// only where it is kept (`blob`); the record never holds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// Where the first version's content is kept, as the hub names it.
    /// Left out when `content` is given.
    #[serde(default, deserialize_with = "null_as_default")]
    pub blob: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub inline: bool,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PageAddVersion {
    // B95: also read as `id`, the key `page_create` answers with. Not in the schema.
    #[serde(alias = "id")]
    pub page: PageId,
    /// The new version's content; the hub keeps it, as for `page.create`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub blob: String,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PageSignOff {
    pub page: PageId,
    pub version: u32,
}

// The message board's arguments are in `crate::board`.

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoteAdd {
    #[serde(default)]
    pub id: Option<NoteId>,
    pub page: PageId,
    // Left out or 0: the newest. (Plain comments here: a doc comment is
    // sent to every worker with the tool's schema.)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    // Needed by a highlight and a drawing.
    #[serde(default, deserialize_with = "null_as_default")]
    pub anchor: String,
    pub kind: NoteKind,
    // A drawing may say nothing.
    #[serde(default, deserialize_with = "null_as_default")]
    pub body: String,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoteAddress {
    pub note: NoteId,
    // Left out or 0: the newest; never older than the note's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub how: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub outcome: NoteAddressOutcome,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NoteAddressOutcome {
    #[default]
    Addressed,
    Dismissed,
}

// ------------------------------------------------- places: nodes and the hub

/// Makes the node on the hub's machine run threads: a standalone hub
/// becomes a hub with a node.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeEnableOnHub {
    /// The node's name, when this makes it. Left out: the hub's machine's.
    #[serde(default)]
    pub name: Option<String>,
}

/// How the node on the hub's machine stops taking work.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NodeStop {
    Pause,
    Off,
}

/// A hub with a node becomes a standalone hub.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeDisableOnHub {
    pub mode: NodeStop,
}

/// A token a machine joins as a node with.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeJoinToken {
    /// Lets in any machine that runs it, until it expires, reaches
    /// `max_uses` or is revoked. Off: one machine.
    #[serde(default, deserialize_with = "null_as_default")]
    pub multi: bool,
    /// How long it lasts: 15 minutes for one machine; 1 hour (when left
    /// out) or 24 hours for several.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<Expiry>,
    /// For several machines: at most this many.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_uses: Option<u32>,
    /// `sha256:` and the digest of the token. Filled by the hub.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub digest: String,
}

/// A server attached as an Agent-Managed node of the calling thread's project.
///
/// `agent_node.attach`: a server an agent made through a Cloud/VPS
/// integration (`architecture/agent-managed-cloud-nodes`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AgentNodeAttach {
    /// Its connected integration (`hetzner-cloud`).
    pub integration_id: String,
    /// The integration's profile, by slug.
    pub profile: String,
    /// Its name (`Staging web`).
    pub label: String,
    /// Why, in a sentence, for the member.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub purpose: String,
    /// Its id at the provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_id: Option<String>,
    /// `ssh_tunnel` (default) or `outbound_join`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub transport: crate::rows::AgentManagedTransport,
    /// Kept when this thread is archived.
    #[serde(default, deserialize_with = "null_as_default")]
    pub persistent: bool,
    /// For `ssh_tunnel`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh: Option<AgentNodeSsh>,
    /// For `outbound_join`: its address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_display: Option<String>,
    /// The thread it is attached for. Filled by the record: a thread's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// The integration's name. Filled by the hub, from its catalog.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub integration_name: String,
    /// `sha256:` and the digest of its join token. Filled by the hub.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub digest: String,
}

/// Where the hub dials over SSH, with your project's key from `agent_node_list`.
///
/// A key is never sent, nor named: the server lets in the key the hub keeps
/// for the calling thread's project alone (`agent_node_list` says its
/// public half). Nothing of the hub user's own SSH setup is ever used.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AgentNodeSsh {
    /// Address (bare IPv6) or host name.
    pub host: String,
    /// Default 22.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Default `root`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// Its host key (`ssh-ed25519 AAAA…`), held to when given; else the first seen is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_key: Option<String>,
}

/// `agent_node.detach` and `node.detach_agent_managed`: an Agent-Managed
/// node let go and revoked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AgentNodeDetach {
    pub node: NodeId,
}

/// A link another screen pairs with, once.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DevicePairLink {
    /// The address it names. Left out: the tailnet when it is on, else the
    /// owner's address, else this machine. `lan` is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<Via>,
    /// The link this one takes the place of: revoked, unless it was used or
    /// a screen waits on it. Only the member's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<EnrollmentId>,
    /// `sha256:` and the digest of the token. Filled by the hub.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub digest: String,
}

/// A join or pairing token, by its id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnEnrollment {
    pub enrollment: EnrollmentId,
}

/// How screens reach the hub. What is left out stays as it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetConnection {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tailscale: Option<bool>,
    /// Offer the hub's local network address to screens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lan: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefer_tailnet: Option<bool>,
    /// An https address for the hub. Empty clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<String>,
    /// The pill.link relay, on or off. Off (the default), the hub makes
    /// no connection to any relay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay: Option<bool>,
    /// The relay's origin, for one the owner runs: `https://` and a host (and port), nothing
    /// after it; `http://` only on this machine. Empty: `https://pill.link`.
    ///
    /// The relay's origin, for one the owner runs: `https://` and a host
    /// (and a port), nothing after it; plain `http://` only on this
    /// machine. Empty: back to `https://pill.link`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_url: Option<String>,
}

/// A change to the usage settings (what `usage_settings` reads): the time
/// zone usage days are read in, a price of the member's own, or a monthly
/// plan. The same store the usage screen changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct UsageSetSettings {
    /// One change by `op`: `tz` (IANA; empty: the hub's own), `price` (USD per M tokens from a
    /// day), `drop_price`, `plan` (`usd_month`) or `drop_plan`.
    ///
    /// One change, by its `op`: `{op: "tz", tz}` (IANA; empty: the hub
    /// machine's own), `{op: "price", model, tier, from, usd_in, usd_out, ...}`
    /// (USD per million tokens from a day `YYYY-MM-DD` on),
    /// `{op: "drop_price", model, tier, from}`, `{op: "plan", id?, name,
    /// provider?, usd_month}` or `{op: "drop_plan", id}`.
    pub change: crate::usage::UsageChange,
}

/// No arguments.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoArgs {}

/// The threads whose last line the hub read again from their transcripts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadsRelined {
    pub threads: Vec<ThreadId>,
}

/// Adds a sandbox provider: an integrated one by its id, or a CLI plugin by
/// its path.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxProviderAdd {
    pub kind: SandboxKind,
    /// The integrated provider's id (`boat.dev`), or the plugin's path.
    pub plugin: String,
    /// Its name in the list. Left out: the integrated provider's own, or
    /// the plugin's from `describe`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The name of the kept secret it is given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
    /// What the plugin said it reports. Filled by the hub from `describe`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<SandboxFields>,
    /// What the plugin said its sandboxes can do (`capabilities`, and
    /// `isolated` in `create`). Filled by the hub from `describe`, never
    /// by a caller: not offered to one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub capabilities: Option<crate::places::SandboxCapabilities>,
    /// Where the provider is set up. Filled by the hub from `describe`; an
    /// integrated provider's is its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_url: Option<String>,
    /// The plan the provider's account is on. Filled by the hub from
    /// `describe`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<crate::tier::PluginTier>,
    /// The provider's key, as the member pasted it in Settings. The hub
    /// takes it out before the command is applied and keeps it under a name
    /// it picks (`credential`): it is never written (not serialized), not in
    /// the schema (no tool sends it) and not shown by `Debug`.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub key: Option<crate::dictation::PastedKey>,
    /// Every heavy job (builds, test suites, installs, containers) runs on it, not on a
    /// thread's machine; each thread is told so every turn.
    ///
    /// Every heavy job (builds, test suites, dependency installs,
    /// containers) runs on it rather than on the machine a thread runs on:
    /// each thread is told so, every turn.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub use_for_heavy_jobs: bool,
}

/// Changes a sandbox provider in place: its name, its key (a pasted one
/// replaces the one the hub kept, under the same name where only it used
/// that name; the old one is dropped otherwise), or whether heavy jobs go
/// to it. What is left out stays as it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxProviderUpdate {
    pub provider: SandboxProviderId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The name of the kept secret it is given instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
    /// A new key, as the member pasted it. Taken out by the hub before the
    /// command is applied, as for `sandbox_provider.add`.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub key: Option<crate::dictation::PastedKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_for_heavy_jobs: Option<bool>,
    /// Jobs' and threads' sandboxes at once (default: no limit).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_sandboxes: Option<crate::places::JobCap>,
    /// Threads' sandboxes at once (default: `max_sandboxes`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_threads: Option<crate::places::JobCap>,
    /// Jobs at once (default: `max_sandboxes`, else 8).
    ///
    /// Unlimited, the provider says when it is out of capacity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_jobs: Option<crate::places::JobCap>,
    // Said by its type (`OverflowPolicy`), once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overflow: Option<crate::places::OverflowPolicy>,
    /// For `after_wait`, in seconds (default 90).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overflow_wait_s: Option<u32>,
    /// Sandbox minutes a day; 0 clears.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily_minutes: Option<u32>,
    /// Sandbox minutes a month; 0 clears.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monthly_minutes: Option<u32>,
    // Said by its type (`ProviderJobRouting`), once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routing: Option<crate::places::ProviderJobRouting>,
    /// Seconds until `pinned_only` ends (most 604800); 0: never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_for_s: Option<u32>,
    // The member's ceiling on one heavy job here (Settings, Places). A
    // thread may propose the three Linux ones: always asked of the member,
    // his alone to answer (`settings::hard_floor_always_asked`).
    /// A size name; "": default.
    ///
    /// The largest heavy job it takes, by one of its size names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_size: Option<String>,
    /// 0: default.
    ///
    /// The most vCPUs a heavy job may ask for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_vcpu: Option<u32>,
    /// 0: default.
    ///
    /// The most GiB of RAM a heavy job may ask for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_ram_gb: Option<u32>,
    // Whether GPUs are allowed, the most a GPU may be ("" clears), and
    // whether macOS and Windows sandboxes are allowed: not offered to a
    // tool, and refused from a thread at the hub's door.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub allow_gpu: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub max_gpu: Option<String>,
    /// Whether heavy jobs may ask for a macOS sandbox here; the member's
    /// alone, as GPUs are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub allow_macos: Option<bool>,
    /// Whether heavy jobs may ask for a Windows sandbox here; the member's
    /// alone, as macOS is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub allow_windows: Option<bool>,
    /// A template it offers; "": its own.
    ///
    /// What its Linux sandboxes, a thread's or a heavy job's, start from
    /// when none is asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_image: Option<String>,
}

impl SandboxProviderUpdate {
    /// Whether it sets, or clears, a Linux ceiling on one heavy job here:
    /// its max size, vCPUs or RAM.
    pub fn sets_linux_sizing(&self) -> bool {
        self.max_size.is_some() || self.max_vcpu.is_some() || self.max_ram_gb.is_some()
    }
}

/// Puts the workspace's sandbox providers in a new order: every provider,
/// once each. A heavy job with no provider named goes to the first that
/// takes heavy jobs, and fails over to the next, in this order, when one
/// cannot take it. With limits alone (any of the three), the order stays.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxProviderReorder {
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub providers: Vec<SandboxProviderId>,
    /// Sandboxes at once across all providers, jobs' and threads' together (default: no limit).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandboxes_at_once: Option<crate::places::JobCap>,
    /// Threads' sandboxes awake at once across all providers (default: `sandboxes_at_once`).
    ///
    /// With neither set, unlimited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threads_at_once: Option<crate::places::JobCap>,
    /// Sandbox jobs at once across all providers (default: `sandboxes_at_once`, else the hub's).
    ///
    /// The hub's is unlimited while a heavy-job provider is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jobs_at_once: Option<crate::places::JobCap>,
}


/// Attaches a plugin a member built: a cloud sandbox's or a channel's, by
/// the folder it is in (or, for a sandbox, its program). The hub checks it
/// whole first (`plugin.validate`): its manifest, its program and a short
/// probe of it. Refused with every check that failed; attached, it is a
/// sandbox provider or an installed channel plugin like any.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PluginAttach {
    pub kind: crate::places::PluginAttachKind,
    /// The plugin's folder, or a sandbox plugin's program, by its full
    /// path on the hub's machine.
    pub path: String,
    /// Its name in the list. Left out: the plugin's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// For a sandbox plugin: the name of the kept secret it is given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
    /// For a sandbox plugin: its key, as the member pasted it. Taken out by
    /// the hub before the command is applied.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub key: Option<crate::dictation::PastedKey>,
    /// For a sandbox plugin: heavy jobs go to it.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub use_for_heavy_jobs: bool,
    /// What the hub found when it checked it. Filled by the hub; a command
    /// that reaches the record without it is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<crate::places::PluginChecked>,
}


#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnSandboxProvider {
    pub provider: SandboxProviderId,
}

/// Stops one sandbox of a provider that offers it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxStop {
    pub provider: SandboxProviderId,
    pub sandbox: String,
    /// Destroy it now, losing unsynced work: a job in it ends. Off: a
    /// thread's sandbox checkpoints first, and a job's stops at the provider
    /// without syncing.
    #[serde(default, deserialize_with = "null_as_default")]
    pub kill: bool,
    /// What became of it, as the provider said. Filled by the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
}

/// Wakes one sleeping sandbox of a provider that can wake a stopped one
/// (`resume`): a thread's sandbox is reached again, ready for its next
/// turn. Never a thread's: its own next turn wakes its sandbox.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxWake {
    pub provider: SandboxProviderId,
    pub sandbox: String,
    /// What became of it, as the provider said. Filled by the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
}

/// How a thread's cloud sandbox is being made ready for the turn running
/// now, or that it no longer is (`status` left out).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxStatusSet {
    pub thread: ThreadId,
    pub turn: TurnId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<SandboxReadying>,
}

/// A running turn that nothing took yet waits in the queue instead, for
/// cloud sandboxes to have room: no more of them may be awake now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TurnSandboxWait {
    pub thread: ThreadId,
    pub turn: TurnId,
    /// The provider whose limit it waits on. None: the limit across them
    /// all, or several of its providers' at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<SandboxProviderId>,
}

/// That a thread's running turn waits for its harness's account lease, and
/// why, or no longer does (`wait` left out).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LeaseWaitSet {
    pub thread: ThreadId,
    pub turn: TurnId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<LeaseWait>,
}

/// That a thread's running turn was let in at `place`, whose machine is
/// away, while every other place it may run at is full.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TurnStranded {
    pub thread: ThreadId,
    pub turn: TurnId,
    /// Where the record had it as the hub looked.
    pub place: PlaceId,
    /// Where it may run once there is room, each on a connected machine.
    pub places: Vec<PlaceId>,
}

/// A machine joined with a token: the hub checked the token's digest and
/// the record pairs it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeJoined {
    /// The digest of the token it showed.
    pub digest: String,
    #[serde(default)]
    pub id: Option<NodeId>,
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub os: String,
    /// `sha256:` and the digest of the key the node made.
    pub public_key: String,
}

/// A screen paired with a link: the record pairs it as the device of the
/// member who made the link.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceJoined {
    pub digest: String,
    #[serde(default)]
    pub id: Option<DeviceId>,
    pub name: String,
    /// `sha256:` and the digest of the device's token.
    pub public_key: String,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub os: String,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub client: String,
}

/// A screen showed a pairing link the hub checked: it waits for a member
/// to approve it, and the link is held for it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PairingRequested {
    /// The request's id, made by the hub.
    pub request: PairingId,
    /// `sha256:` and the digest of the link's token.
    pub digest: String,
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub os: String,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub client: String,
    /// `sha256:` and the digest of the token the hub made for the device.
    pub public_key: String,
    /// Said only by a hub started in review mode (`PILL_HUB_REVIEW_MODE`):
    /// a reviewer link's screen is let in at once. Left out (every other
    /// hub), a reviewer link is refused.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub review: bool,
}

/// The reviewer pairing link of a hub started in review mode
/// (`PILL_HUB_REVIEW_MODE`), said by the hub at each start; or, with no
/// `digest`, every reviewer link revoked (a hub not in review mode, at
/// start, while any is left).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ReviewPairing {
    /// `sha256:` and the digest of the link's token. None: revoke them all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
    /// The member its screens are paired as: one of that name who is no
    /// owner, made if there is none.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub member: String,
    /// How many days it lasts, 1 to 90.
    #[serde(default, deserialize_with = "null_as_default")]
    pub days: u32,
    /// How many screens it lets in, 1 to 500.
    #[serde(default, deserialize_with = "null_as_default")]
    pub max_uses: u32,
}

/// A pairing request, by its id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnPairing {
    pub request: PairingId,
}

/// A pairing request nobody answered in time, or whose screen went away.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PairingEnded {
    pub request: PairingId,
    /// Why, in a few words.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// The screen never took its token: one approved just before is not left
    /// paired, unless its device has connected since.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub gone: bool,
}

/// `hub.device_seen`: a paired device was connected to the hub at `at`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceSeen {
    pub device: DeviceId,
    pub at: Millis,
    /// It connected or left just now: its row is written even where its time
    /// does not move, so every screen is told how it stands.
    #[serde(default, deserialize_with = "null_as_default")]
    pub force: bool,
}

/// `hub.node_seen`: a paired machine was connected to the hub at `at`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodeSeen {
    pub node: NodeId,
    pub at: Millis,
    /// It connected or left just now: its row, and that of every device
    /// linked to it, is written even where its time does not move, so every
    /// screen is told how they stand.
    #[serde(default, deserialize_with = "null_as_default")]
    pub force: bool,
}

/// What the hub found of its machine and how screens reach it, at start or
/// when it was asked to look again.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ConnectionFound {
    #[serde(default)]
    pub host: Option<HubHost>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub local: String,
    /// The hub's https address on the tailnet, while `tailscale serve`
    /// proxies it to the hub: screens on the tailnet reach it. None
    /// otherwise.
    #[serde(default)]
    pub tailscale: Option<String>,
    /// Tailscale runs but serves nothing to the hub: the line that makes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tailscale_setup: Option<String>,
    /// The hub's address on the local network (`http://<address>:<port>`),
    /// while its clients' address listens beyond this machine. None
    /// otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lan: Option<String>,
    /// The clients' address listens on this machine alone: what makes it
    /// listen on the network too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lan_setup: Option<String>,
    /// The hub can use a relay. Left out by a hub from before relays:
    /// what is kept stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_available: Option<bool>,
    /// The hub's id at the relay (32 characters of `a-z2-7`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_hub_id: Option<String>,
    /// The hub's Ed25519 public key (43 characters of base64url).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_hub_key: Option<String>,
    /// Looked for again while the hub runs, not as it starts: what a start
    /// puts right in the record is left to the next one, and a hub turned
    /// off stays off.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub refresh: bool,
}

/// What a node said of its machine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeReported {
    pub node: NodeId,
    #[serde(default, deserialize_with = "null_as_default")]
    pub os: String,
    /// Its machine's memory and CPUs, when it said them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity: Option<crate::vm::HostCapacity>,
    /// The sandbox provider whose sandbox it runs in, if it said so: it
    /// takes that provider's runs and is no machine of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<SandboxProviderId>,
    /// The folder it keeps its threads' own folders in, if it said one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threads_dir: Option<String>,
    /// The person's home folder on its machine, if it said one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<String>,
}

// ------------------------------------------------- a node's Isolated VM

/// Changes how a node's Isolated VM is set. What is left out stays as it
/// is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeVmConfigure {
    pub node: NodeId,
    /// On or off. Off stops the VMs it runs now; targets naming it are kept
    /// and refuse runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// How long a VM with nothing to do waits before it sleeps: 1 to 60
    /// minutes, in milliseconds (screens offer 2, 5, 15 and 30 minutes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_sleep_ms: Option<u64>,
    /// The memory one VM may grow to, in MB: 512 to 65536, a multiple of
    /// 256 (screens offer 1, 2, 4 and 8 GB). What it does not use goes back
    /// to the machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<u32>,
    /// How many VMs it runs at once (1 to 64). Together, at their memory and CPU caps, they
    /// must fit the machine with room left, else refused.
    ///
    /// How many VMs it runs at once, at most (1 to 64). Together, at their
    /// memory and CPU caps, they must fit the node's machine with room
    /// left for it: on a 64 GB machine, 10 VMs of 8 GB (80 GB) are refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_vms: Option<u32>,
    /// The CPUs one VM may use (1 to 64), held to the node's machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpus: Option<u32>,
    /// How its VMs reach the network unless a project or thread narrows it: `on`, `lan`,
    /// `tailnet`. Host loopback and cloud metadata never.
    ///
    /// How its VMs reach the network unless a project or a thread narrows
    /// it: `on` (a network device at all), `lan`, `tailnet`. Host loopback
    /// and cloud metadata are never reachable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<crate::vm::VmNetwork>,
}

impl NodeVmConfigure {
    /// The settings a node would have after this: what is left out stays.
    pub fn applied_to(&self, had: crate::vm::VmSettings) -> crate::vm::VmSettings {
        crate::vm::VmSettings {
            enabled: self.enabled.unwrap_or(had.enabled),
            idle_sleep_ms: self.idle_sleep_ms.unwrap_or(had.idle_sleep_ms),
            memory_mb: self.memory_mb.unwrap_or(had.memory_mb),
            max_vms: self.max_vms.unwrap_or(had.max_vms),
            cpus: self.cpus.unwrap_or(had.cpus),
            network: self.network.unwrap_or(had.network),
        }
    }
}

/// Stops one VM a node runs: its thread's next command starts it again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeVmStop {
    pub node: NodeId,
    /// The VM, by the id the node gave it (`active_vms[].id`).
    pub vm: String,
}

/// What a node said of its Isolated VM.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeVmReported {
    pub node: NodeId,
    pub report: crate::vm::VmReport,
}

// ------------------------------------------------- a node's computer use

/// Changes how a node's computer use is set (`crate::cua`). What is left
/// out stays as it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeCuaConfigure {
    pub node: NodeId,
    /// On or off. Off: no harness on the node is given the `pill_cua`
    /// tools, and its driver stops.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Live frames of the desktop to the screens that have the driving
    /// thread open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pip_enabled: Option<bool>,
    /// Live frames a second at most, 1 to 5.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pip_fps: Option<u8>,
    /// The agent's cursor is shown where it acts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor_highlight: Option<bool>,
    /// Screens fold the live frame away while the driving thread is idle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_minimize_pip_on_idle: Option<bool>,
    /// Threads at other places (a cloud sandbox, another machine) may drive
    /// this machine's desktop through the hub, while computer use is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_enabled: Option<bool>,
}

impl NodeCuaConfigure {
    /// The settings a node would have after this: what is left out stays.
    pub fn applied_to(&self, had: crate::cua::ComputerUseSettings) -> crate::cua::ComputerUseSettings {
        crate::cua::ComputerUseSettings {
            enabled: self.enabled.unwrap_or(had.enabled),
            pip_enabled: self.pip_enabled.unwrap_or(had.pip_enabled),
            pip_fps: self.pip_fps.unwrap_or(had.pip_fps),
            cursor_highlight: self.cursor_highlight.unwrap_or(had.cursor_highlight),
            auto_minimize_pip_on_idle: self.auto_minimize_pip_on_idle.unwrap_or(had.auto_minimize_pip_on_idle),
            remote_enabled: self.remote_enabled.unwrap_or(had.remote_enabled),
        }
    }
}

/// Turns a machine's remote commands on or off: whether threads at other
/// places (a cloud sandbox, another machine) may work on it, by running
/// commands there (`job.start` with `node`, each still asked of the member
/// unless a standing approval covers it), starting threads there or moving
/// threads onto it. On for a paired machine until the member turns it off.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodeRemoteCommandsConfigure {
    pub node: NodeId,
    pub enabled: bool,
}

/// What threads' file tools reach on a machine, whatever the project,
/// unless the project says otherwise there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodeSetFolderAccess {
    pub node: NodeId,
    /// Left out: cleared, as the workspace says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<FolderAccessMode>,
}

/// One OS permission of a node's computer use, by its name
/// (`crate::cua::permission`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeCuaPermission {
    pub node: NodeId,
    /// `accessibility`, `screen_recording`, `automation`,
    /// `full_disk_access`, `desktop_session`, `admin_apps` or
    /// `screen_and_input`.
    pub permission: String,
}

/// Stops a thread's computer use now, on the machine it drives: its own,
/// or another it drives from elsewhere (`crate::remote_cua`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadCuaStop {
    pub thread: ThreadId,
    /// The machine whose desktop it drives. Left out: every one it drives
    /// now (this turn's, those whose desktop it holds or waits for, its own).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
    /// The machines the hub passed the thread's calls to this turn, filled
    /// by the hub when no `node` is named: a caller's own is never taken.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub resolved_nodes: Vec<NodeId>,
}

/// What a node said of its computer use.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeCuaReported {
    pub node: NodeId,
    pub report: crate::cua::ComputerUseStatus,
}

// ------------------------------------------------- a node's disk

/// Changes how a node's retention sweep is set (`crate::storage`): what is
/// left out stays as it is. `reset` first clears every setting back to the
/// node's own (its environment's), `clear` then the ones it names; the
/// fields given are set last.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodeRetentionConfigure {
    pub node: NodeId,
    /// Every setting back to the node's own first.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub reset: bool,
    /// These settings back to the node's own, by name
    /// (`crate::storage::RETENTION_FIELDS`).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub clear: Vec<String>,
    /// The sweep on its schedule, on or off. A cleanup asked for runs
    /// either way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// A harness's sessions' cap, in MiB: 0 (no cap) or 128 to 1048576.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness_max_mb: Option<u64>,
    /// An open, idle thread's worktree, in hours: 0 (never) or 24 to 8760.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_worktree_keep_hours: Option<u64>,
    /// An open, idle thread's folder of only what the node makes again, in
    /// hours: 0 (never) or 24 to 8760.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_empty_dir_keep_hours: Option<u64>,
    /// An open, idle thread's sessions kept for it, in hours: 0 (always)
    /// or 24 to 8760.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_session_keep_hours: Option<u64>,
    /// An archived thread's sessions kept for it, in hours: 0 (always) or
    /// 1 to 8760.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_session_keep_hours: Option<u64>,
    /// An archived thread's own folder, in hours: 0 (never) or 1 to 8760.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_dir_keep_hours: Option<u64>,
}

impl NodeRetentionConfigure {
    /// The settings a node would have after this, or why it cannot.
    pub fn applied_to(&self, had: &crate::storage::NodeRetentionSettings) -> Result<crate::storage::NodeRetentionSettings, String> {
        let mut want = if self.reset { crate::storage::NodeRetentionSettings::default() } else { had.clone() };
        for field in &self.clear {
            want.clear(field)?;
        }
        if let Some(enabled) = self.enabled {
            want.enabled = Some(enabled);
        }
        let set = |into: &mut Option<u64>, value: Option<u64>| {
            if let Some(value) = value {
                *into = Some(value);
            }
        };
        set(&mut want.harness_max_mb, self.harness_max_mb);
        set(&mut want.open_worktree_keep_hours, self.open_worktree_keep_hours);
        set(&mut want.open_empty_dir_keep_hours, self.open_empty_dir_keep_hours);
        set(&mut want.open_session_keep_hours, self.open_session_keep_hours);
        set(&mut want.archived_session_keep_hours, self.archived_session_keep_hours);
        set(&mut want.thread_dir_keep_hours, self.thread_dir_keep_hours);
        want.validate()?;
        Ok(want)
    }
}

/// Runs a node's retention sweep now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodeGcRun {
    pub node: NodeId,
    /// Only say what it would take: nothing goes.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub dry_run: bool,
}

/// What a node said its folder holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodeStorageReported {
    pub node: NodeId,
    pub report: crate::storage::NodeStorageReport,
}

// ------------------------------------------------- a Mac's Spotlight

/// Changes which of a Mac's folders are kept out of Spotlight
/// (`crate::spotlight`): what is left out stays as it is. `reset` first puts
/// all back to never set (off, no folder named); then folders are taken
/// from the lists, then added. A folder is in one list at most: added to
/// one, it leaves the other.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodeSpotlightConfigure {
    pub node: NodeId,
    /// Off, and no folder named, first.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub reset: bool,
    /// Keep code and AI folders out of Spotlight. Off, all Pill excluded is
    /// given back; what was excluded in macOS by hand stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Folders to exclude besides those the machine finds: `/...` or
    /// `~/...`, at most 64.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub add_extra_paths: Vec<String>,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub remove_extra_paths: Vec<String>,
    /// Folders the machine finds to leave in Spotlight, at most 64.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub add_keep_indexed: Vec<String>,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub remove_keep_indexed: Vec<String>,
}

impl NodeSpotlightConfigure {
    /// The settings a Mac would have after this, their `rev` raised if they
    /// changed, or why it cannot. `status`: how it last said it stands: its
    /// user's home, so a path in full is the `~/...` one it is, and which
    /// kept folders are gone, let go of where there would be too many.
    pub fn applied_to(&self, had: &crate::spotlight::NodeSpotlightSettings, status: Option<&crate::spotlight::NodeSpotlightReport>) -> Result<crate::spotlight::NodeSpotlightSettings, String> {
        use crate::spotlight::{excludable, path_ok, under_home, NodeSpotlightSettings, MAX_EXTRA_PATHS, MAX_KEEP_INDEXED_PATHS};
        let home = status.and_then(|status| status.home.as_deref());
        let mut want = if self.reset { NodeSpotlightSettings { rev: had.rev, ..Default::default() } } else { had.clone() };
        if let Some(enabled) = self.enabled {
            want.enabled = enabled;
        }
        let take = |from: &mut Vec<String>, path: &str| from.retain(|kept| under_home(kept, home) != path);
        for path in &self.remove_extra_paths {
            take(&mut want.extra_paths, &under_home(&path_ok(path)?, home));
        }
        for path in &self.remove_keep_indexed {
            take(&mut want.keep_indexed_paths, &under_home(&path_ok(path)?, home));
        }
        let put = |into: &mut Vec<String>, path: String| {
            if !into.iter().any(|kept| under_home(kept, home) == path) {
                into.push(path);
            }
        };
        for path in &self.add_extra_paths {
            let path = excludable(path, home)?;
            take(&mut want.keep_indexed_paths, &path);
            put(&mut want.extra_paths, path);
        }
        for path in &self.add_keep_indexed {
            let path = under_home(&path_ok(path)?, home);
            take(&mut want.extra_paths, &path);
            put(&mut want.keep_indexed_paths, path);
        }
        if want.extra_paths.len() > MAX_EXTRA_PATHS {
            return Err(format!("At most {MAX_EXTRA_PATHS} folders."));
        }
        // One that is gone from the Mac is in no list of its, so nobody
        // could take it away: it is let go of before anything is refused.
        if let Some(status) = status.filter(|_| want.keep_indexed_paths.len() > MAX_KEEP_INDEXED_PATHS) {
            want.keep_indexed_paths.retain(|kept| !had.keep_indexed_paths.contains(kept) || !status.gone(&under_home(kept, home), had.rev));
        }
        if want.keep_indexed_paths.len() > MAX_KEEP_INDEXED_PATHS {
            return Err(format!("At most {MAX_KEEP_INDEXED_PATHS} folders are kept indexed."));
        }
        if want != *had {
            want.rev = had.rev.saturating_add(1);
        }
        Ok(want)
    }
}

/// How a Mac said its Spotlight exclusions stand.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodeSpotlightReported {
    pub node: NodeId,
    pub report: crate::spotlight::NodeSpotlightReport,
}

// ------------------------------------------------- where runs start

/// Where new runs start. None: wherever the places and the queue send
/// them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SetTarget {
    /// As `places.targets` lists them.
    #[serde(default)]
    pub target: Option<crate::targets::ExecTarget>,
}

/// Where a project's threads run, unless a thread names its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSetTarget {
    pub project: ProjectId,
    /// None: where the workspace's new runs start.
    #[serde(default)]
    pub target: Option<crate::targets::ExecTarget>,
}

/// Where one thread runs from its next turn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadSetTarget {
    pub thread: ThreadId,
    /// None: its role's, else its project's, else the workspace's.
    #[serde(default)]
    pub target: Option<crate::targets::ExecTarget>,
    /// A thread moving itself: what it is sent to go on with there.
    ///
    /// Queued on the thread once its target is set, so its next turn runs
    /// where it moved, with the conversation so far and these words. Only
    /// for the thread itself; never queued when the move is refused. At most
    /// [`crate::targets::CONTINUE_WITH_MOST`] characters (`maxLength`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = crate::targets::CONTINUE_WITH_MOST))]
    pub continue_with: Option<String>,
}

/// How a project's threads' Isolated VMs reach the network, unless a
/// thread names its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSetVmNetwork {
    pub project: ProjectId,
    /// None: the node's default.
    #[serde(default)]
    pub network: Option<crate::vm::VmNetwork>,
}

/// How one thread's Isolated VM reaches the network, from its next turn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadSetVmNetwork {
    pub thread: ThreadId,
    /// The whole of it: `on` and `lan` default true, `tailnet` false.
    /// None: its project's, else the node's default.
    #[serde(default)]
    pub network: Option<crate::vm::VmNetwork>,
}

/// How many sandboxes a provider has active, as the hub last read it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxCounted {
    pub provider: SandboxProviderId,
    pub count: u32,
}

/// What a provider's plugin says of itself now (`describe`), as the hub
/// last read it: the fields it reports and what its sandboxes can do. A
/// plugin upgraded after its provider was added is followed without the
/// provider being added again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxDescribed {
    pub provider: SandboxProviderId,
    pub fields: crate::places::SandboxFields,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "crate::places::SandboxCapabilities::is_empty")]
    pub capabilities: crate::places::SandboxCapabilities,
    /// Its sizes and GPUs (v1.2 `describe.resources`).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "crate::places::SandboxResources::is_empty")]
    pub resources: crate::places::SandboxResources,
}

/// Every provider the hub takes as paused by its operator now: the whole
/// set each time, so one said late or twice is never wrong.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxPaused {
    pub providers: Vec<SandboxProviderId>,
}

/// A pinned-only provider's time is up: it takes every job again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxRoutingExpire {
    pub provider: SandboxProviderId,
}

/// Whether the hub is told of pill-router's grant broker, said at each
/// start: with one, Antigravity's account is leased from it (one account
/// row, `leased`, serving `models`); without, that row goes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AntigravityBroker {
    pub on: bool,
    /// The models Antigravity's account serves, each with its name there:
    /// its provider's own list.
    #[serde(default, deserialize_with = "null_as_default")]
    pub models: std::collections::BTreeMap<String, String>,
    /// The efforts each model offers, where it offers more than one: the
    /// harness's model is its name there with the effort after a dash
    /// (`gemini-4-neon` at `high` runs as `gemini-4-neon-high`).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub efforts: std::collections::BTreeMap<String, Vec<String>>,
}

/// The hub moved: this copy of the record takes no more commands. Taken
/// only once the snapshot of it was made, which `export_id` names.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HubDemoted {
    pub to: String,
    /// The snapshot the hub moved with (its manifest's `export_id`).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "String::is_empty")]
    pub export_id: String,
}

/// Each `retention_sources` of a command, by reference (`iter`) or to be
/// written (`iter_mut, mut`): the one list of the commands that have any. The
/// hub stamps these (`pill_hub::retention::stamp`) and [`Command::as_sent`]
/// leaves them out, so a command added here is both.
macro_rules! retention_sources_of {
    ($command:expr, $iter:ident $(, $mut:tt)?) => {
        match $command {
            Command::BoardPostMany(a) => a.posts.$iter().map(|post| &$($mut)? post.retention_sources).collect(),
            Command::WikiWrite(a) => vec![&$($mut)? a.retention_sources],
            Command::WikiSplit(a) => vec![&$($mut)? a.retention_sources],
            Command::BoardPost(a) | Command::BoardReply(a) => vec![&$($mut)? a.retention_sources],
            Command::BoardEdit(a) => vec![&$($mut)? a.retention_sources],
            Command::BoardTaskCreate(a) => vec![&$($mut)? a.retention_sources],
            Command::BoardTaskPlan(a) => vec![&$($mut)? a.retention_sources],
            Command::BoardTaskRenew(a) | Command::BoardTaskComplete(a) | Command::BoardTaskFail(a) | Command::BoardTaskBlock(a) | Command::BoardTaskRelease(a) => vec![&$($mut)? a.retention_sources],
            Command::BoardTaskMove(a) => vec![&$($mut)? a.retention_sources],
            Command::BoardTaskUnblock(a) | Command::BoardTaskCancel(a) | Command::BoardTaskReopen(a) => vec![&$($mut)? a.retention_sources],
            Command::BoardSchedule(a) => vec![&$($mut)? a.retention_sources],
            Command::DecisionRecord(a) => vec![&$($mut)? a.retention_sources],
            Command::AskRaise(a) => vec![&$($mut)? a.retention_sources],
            Command::AskEdit(a) => vec![&$($mut)? a.retention_sources],
            Command::AskAnswer(a) => vec![&$($mut)? a.retention_sources],
            Command::AskAnswerMany(a) => vec![&$($mut)? a.retention_sources],
            Command::AskWithdraw(a) => vec![&$($mut)? a.retention_sources],
            Command::AskUpdate(a) => vec![&$($mut)? a.retention_sources],
            Command::AskCombine(a) => vec![&$($mut)? a.retention_sources],
            Command::AskEscalate(a) => vec![&$($mut)? a.retention_sources],
            Command::ItemFile(a) => vec![&$($mut)? a.retention_sources],
            Command::ItemHold(a) => vec![&$($mut)? a.retention_sources],
            Command::ItemStuck(a) => vec![&$($mut)? a.retention_sources],
            Command::ItemUpdate(a) => vec![&$($mut)? a.retention_sources],
            Command::ItemClose(a) => vec![&$($mut)? a.retention_sources],
            Command::ItemReopen(a) | Command::ItemDrop(a) => vec![&$($mut)? a.retention_sources],
            Command::ItemBatch(a) => vec![&$($mut)? a.retention_sources],
            Command::WaitAdd(a) => vec![&$($mut)? a.retention_sources],
            Command::HoldSet(a) => vec![&$($mut)? a.retention_sources],
            Command::PageCreate(a) => vec![&$($mut)? a.retention_sources],
            Command::PageAddVersion(a) => vec![&$($mut)? a.retention_sources],
            Command::NoteAdd(a) => vec![&$($mut)? a.retention_sources],
            Command::NoteAddress(a) => vec![&$($mut)? a.retention_sources],
            Command::AssistantNoteWrite(a) => vec![&$($mut)? a.retention_sources],
            Command::SnippetSave(a) => vec![&$($mut)? a.retention_sources],
            _ => Vec::new(),
        }
    };
}

impl Command {
    /// Where the hub says its words may have come from (`retention_sources`),
    /// each place it says so (every post of a `board.post_many`); none for a
    /// command that never says.
    pub fn retention_sources(&self) -> Vec<&Vec<crate::integrations::RetentionSource>> {
        retention_sources_of!(self, iter)
    }

    /// [`Command::retention_sources`], to be written.
    pub fn retention_sources_mut(&mut self) -> Vec<&mut Vec<crate::integrations::RetentionSource>> {
        retention_sources_of!(self, iter_mut, mut)
    }

    /// [`Command::as_sent`] with its `retention_sources` still in, as a record
    /// from before they were left out hashed it; None when it has none (it is
    /// then the same either way).
    pub fn as_sent_with_retention_sources(&self) -> Option<Command> {
        let had = self.retention_sources();
        if had.iter().all(|sources| sources.is_empty()) {
            return None;
        }
        let mut sent = self.as_sent().into_owned();
        for (sources, had) in sent.retention_sources_mut().into_iter().zip(had) {
            sources.clone_from(had);
        }
        Some(sent)
    }

    /// The command as its caller sent it: what the hub fills in before the
    /// record sees it (a token's digest, a plugin's fields and name, what a
    /// plugin said, where its words may have come from) left out. A command
    /// told again is the same command whether or not the hub filled it in
    /// again.
    pub fn as_sent(&self) -> std::borrow::Cow<'_, Command> {
        use std::borrow::Cow;
        let mut sent = match self {
            Command::NodeJoinToken(_) | Command::DevicePairLink(_) | Command::WorkspaceMoveHub(_) | Command::SandboxStop(_) | Command::SandboxWake(_) => self.clone(),
            Command::SandboxProviderAdd(a) if a.kind == SandboxKind::Custom => self.clone(),
            Command::PluginAttach(_) => self.clone(),
            // What the hub kept of an upload (a fresh `att_` each time),
            // and what it keeps of a message's files: its own, never the
            // caller's. Its bytes are taken out before the record too.
            Command::AttachmentUpload(_) => self.clone(),
            Command::ThreadSendAttached(a) if !a.stored.is_empty() || !a.promoted_files.is_empty() => self.clone(),
            Command::ChannelInAppSend(a) if !a.stored.is_empty() => self.clone(),
            // The files an answer uploads, as the hub keeps them, and the
            // name it kept a secret under: its own.
            Command::AskAnswer(a) if a.value.hub_filled() || !a.kept_files.is_empty() || !a.note_stored.is_empty() => self.clone(),
            Command::AskAnswerMany(a) if a.answers.iter().any(|one| one.value.hub_filled() || !one.note_stored.is_empty()) || !a.kept_files.is_empty() => self.clone(),
            Command::ThreadRespond(a) if !a.kept_files.is_empty() => self.clone(),
            Command::AskWithdraw(a) if !a.kept_files.is_empty() || !a.note_stored.is_empty() => self.clone(),
            // The files an ask names by their paths, as the hub kept them:
            // its own, kept afresh (another `att_`) each time it is tried.
            // And the kind of the item a part unlocks, as the vault has it
            // then: an older hub said none, and the item may be saved again
            // as another.
            Command::AskRaise(a) if !a.kept_media.is_empty() || a.parts.iter().any(|part| part.spec.hub_filled()) => self.clone(),
            Command::AskUpdate(a) if !a.kept_media.is_empty() || a.add_parts.iter().chain(&a.replace_parts).any(|part| part.spec.hub_filled()) => self.clone(),
            // What the hub kept of the files a deliverable's note or reply
            // carries: its own.
            Command::DeliverableNoteAdd(a) if !a.stored.is_empty() => self.clone(),
            Command::DeliverableNoteUpdate(a) if !a.stored.is_empty() => self.clone(),
            Command::DeliverableNoteSendBatch(a) if a.replies.iter().any(|reply| !reply.stored.is_empty()) => self.clone(),
            Command::DeliverableAnswerReview(a) if a.replies.iter().any(|reply| !reply.stored.is_empty()) => self.clone(),
            // Whether the hub holds pill-router's key: filled from how
            // things stand when it is applied, which a replay need not match.
            Command::PillRouterConnect(_) | Command::PillRouterUpdate(_) => self.clone(),
            // The machines a stop goes to, as the hub found them then.
            Command::ThreadCuaStop(a) if !a.resolved_nodes.is_empty() => self.clone(),
            // The fork's id and what was copied into it: the hub's, chosen
            // afresh for each try.
            Command::ThreadFork(a) if a.id.is_some() || a.copied.is_some() => self.clone(),
            // What the hub found trying an MCP server on its host: its own,
            // and another each time it is tried.
            Command::McpServerTest(a) if a.result.is_some() => self.clone(),
            // The connections the move to on-by-default opens, as the hub
            // read them at that start: another start may read others.
            Command::HubIntegrationMigrateProxyDefault(a) if !a.turned_on.is_empty() => self.clone(),
            // The plugin's hash, where it is and what it runs, as the hub
            // read them when it was asked: its own, and others once the
            // plugin changes. The hash a caller checked before an add stays.
            Command::IntegrationPluginApprove(a) if a.manifest_sha256.is_some() || a.node.is_some() || a.file.is_some() || a.preview.is_some() => self.clone(),
            Command::IntegrationPluginAdd(a) if a.canonical_file.is_some() || a.pinned_sha256.is_some() || a.preview.is_some() => self.clone(),
            // Where a profile's secrets were as the hub weighed a thread's
            // step: its own, and another once the profile has moved.
            Command::IntegrationProfileSecretSet(a) if a.node_id.is_some() || a.hub_keyed => self.clone(),
            Command::IntegrationProfileSecretClear(a) if a.node_id.is_some() || a.hub_keyed => self.clone(),
            // The kit a View's bundle needs, as the hub read it: with no
            // bundle sent, the one the View had then, which a replay may
            // find another of.
            Command::SidebarPageUpsert(a) if a.kit.is_some() => self.clone(),
            // Where the thread that asks is, as the hub weighed it then: asked
            // again after a reconnect, or of an upgraded hub, it may be weighed
            // otherwise. Never one in an Isolated VM: what was let start outside
            // one is not the answer to it.
            Command::HubHelperWanted(a) if a.caller_in_vm != Some(true) && (a.caller_in_vm.is_some() || a.caller_node.is_some()) => self.clone(),
            // Where the hub says its words may have come from: its own, and
            // another once the thread has called a retention-bound
            // integration, or its session was cleared, since.
            _ if self.retention_sources().iter().any(|sources| !sources.is_empty()) => self.clone(),
            _ => return Cow::Borrowed(self),
        };
        sent.retention_sources_mut().into_iter().for_each(Vec::clear);
        match &mut sent {
            Command::NodeJoinToken(a) => a.digest.clear(),
            Command::DevicePairLink(a) => a.digest.clear(),
            Command::WorkspaceMoveHub(a) => a.digest.clear(),
            Command::SandboxStop(a) => a.said = None,
            Command::SandboxWake(a) => a.said = None,
            Command::SandboxProviderAdd(a) => {
                a.fields = None;
                a.capabilities = None;
                a.name = None;
            }
            Command::PluginAttach(a) => a.checked = None,
            // Its `digest` stays: a reused id with other bytes is reused.
            Command::AttachmentUpload(a) => {
                a.data = None;
                a.kept = None;
            }
            Command::ThreadSendAttached(a) => {
                a.stored.clear();
                a.promoted_files.clear();
            }
            Command::ThreadFork(a) => {
                a.id = None;
                a.copied = None;
            }
            Command::SidebarPageUpsert(a) => a.kit = None,
            Command::HubHelperWanted(a) => {
                a.caller_in_vm = None;
                a.caller_node = None;
            }
            Command::ChannelInAppSend(a) => a.stored.clear(),
            Command::AskAnswer(a) => {
                a.value.clear_hub_filled();
                a.note_stored.clear();
                a.kept_files.clear();
            }
            Command::AskAnswerMany(a) => {
                a.answers.iter_mut().for_each(|one| {
                    one.value.clear_hub_filled();
                    one.note_stored.clear();
                });
                a.kept_files.clear();
            }
            Command::ThreadRespond(a) => a.kept_files.clear(),
            Command::AskWithdraw(a) => {
                a.note_stored.clear();
                a.kept_files.clear();
            }
            Command::AskRaise(a) => {
                a.kept_media.clear();
                a.parts.iter_mut().for_each(|part| part.spec.clear_hub_filled());
            }
            Command::AskUpdate(a) => {
                a.kept_media.clear();
                a.add_parts.iter_mut().chain(&mut a.replace_parts).for_each(|part| part.spec.clear_hub_filled());
            }
            Command::DeliverableNoteAdd(a) => a.stored.clear(),
            Command::DeliverableNoteUpdate(a) => a.stored.clear(),
            Command::DeliverableNoteSendBatch(a) => a.replies.iter_mut().for_each(|reply| reply.stored.clear()),
            Command::DeliverableAnswerReview(a) => a.replies.iter_mut().for_each(|reply| reply.stored.clear()),
            Command::PillRouterConnect(a) => a.has_key = false,
            Command::PillRouterUpdate(a) => a.has_key = None,
            Command::ThreadCuaStop(a) => a.resolved_nodes.clear(),
            Command::McpServerTest(a) => a.result = None,
            Command::HubIntegrationMigrateProxyDefault(a) => a.turned_on.clear(),
            Command::IntegrationPluginApprove(a) => {
                a.manifest_sha256 = None;
                a.node = None;
                a.file = None;
                a.preview = None;
            }
            Command::IntegrationPluginAdd(a) => {
                a.canonical_file = None;
                a.pinned_sha256 = None;
                a.preview = None;
            }
            Command::IntegrationProfileSecretSet(a) => {
                a.node_id = None;
                a.hub_keyed = false;
            }
            Command::IntegrationProfileSecretClear(a) => {
                a.node_id = None;
                a.hub_keyed = false;
            }
            _ => {}
        }
        Cow::Owned(sent)
    }

    /// A command of the hub's own that lets a machine or a screen in or
    /// starts work: a copy of the record that moved away takes none.
    pub fn joins_or_runs(&self) -> bool {
        matches!(
            self,
            Command::HubNodeJoined(_)
                | Command::HubDeviceJoined(_)
                | Command::HubPairingRequested(_)
                | Command::HubReviewPairing(_)
                | Command::HubTurnWanted(_)
                | Command::HubTurnBegun(_)
                | Command::HubTurnStarted(_)
                | Command::HubTurnTaken(_)
                | Command::HubTurnStranded(_)
                | Command::HubSandboxAdmit(_)
                | Command::HubHelperWanted(_)
                | Command::HubLocalNode(_)
                | Command::HubMoved(_)
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TurnWanted {
    pub thread: ThreadId,
    /// A person is waiting on it, so it goes first in the queue.
    #[serde(default, deserialize_with = "null_as_default")]
    pub person_waiting: bool,
    /// Only moves a thread that waits in the queue up: one that runs is
    /// left so, and one that no longer waits (its wait was cancelled
    /// since the hub looked) is refused, never started or queued again.
    /// Left out when false, so a command asked before it existed is the
    /// same command still.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub move_up_only_if_queued: bool,
}

/// A turn a thread's node began by itself, which the record did not start:
/// a message given as the last turn ended begins the next, a harness wakes
/// when its own background work is done, an engine runs a cut turn again
/// after a crash. It is asked for as [`TurnWanted`] is, except that when
/// room is all it lacks (its role, or the place it runs at, has as many
/// running as `at_once` lets it), it is let in over that room: stopping it
/// frees nothing and loses what it was for. Counted as running from then,
/// it holds back what waits behind it until the count is under the limit
/// again. Anything else that keeps a turn out still does, and the hub stops
/// the turn: a paused hub or project, a place or node that is off or
/// paused (the node running it among them), a model that is not up, or
/// work out of reach leave the thread waiting in the queue; an ask of its
/// own that blocks it is answered `Blocked`, the thread queued nowhere.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TurnBegun {
    pub thread: ThreadId,
    /// A person is waiting on it: should it wait in the queue, it goes
    /// first there.
    #[serde(default, deserialize_with = "null_as_default")]
    pub person_waiting: bool,
    /// The node running the turn. One revoked, or taking no work, keeps it
    /// out, whatever place has room; a thread with no node yet takes it.
    /// Left out when unknown, so a command asked before it existed is the
    /// same command still.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
    /// The provider of the sandbox whose link the turn began on, when it
    /// began in a cloud sandbox of the thread's own: judged and kept as
    /// [`TurnStart::sandbox_provider`] is, in the same write that lets the
    /// turn in, so where it runs is known from its first moment. Passed over
    /// for a turn on a node the record knows, or at a place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_provider: Option<SandboxProviderId>,
    /// The workspace recorded for that sandbox, as
    /// [`TurnStart::sandbox_workspace`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_workspace: Option<String>,
    /// It began in its node's Isolated VM, as [`TurnStart::in_vm`]: the last
    /// turn the hub sent there runs in one, and what its node begins by
    /// itself runs beside it, whatever the thread's target became since.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub in_vm: bool,
}

/// Where a turn the record let in runs: the thread's row takes its node,
/// its harness, its model and its place. What is left out stays as it was.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TurnStart {
    pub thread: ThreadId,
    pub turn: TurnId,
    #[serde(default)]
    pub node: Option<NodeId>,
    #[serde(default)]
    pub harness: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    /// The last transcript piece stored before the turn began: what it adds
    /// comes after. A version waiting for its first turn begins there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
    /// The place it runs at, when the hub ran it at another than the
    /// record put it at: its machine was away, and this one may take it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PlaceId>,
    /// The message the hub hands the turn: its queue's head, or a carry-on
    /// of the hub's own (a cut or retried turn's) that is in no queue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The sandbox provider the turn runs in, when the hub placed it in a
    /// cloud sandbox of the thread's own (naming no node): what a
    /// `sandbox:auto` or chained target chose. The record keeps it only for
    /// a turn it judges in a sandbox, and only a provider the thread's
    /// target (or a contact's pin) allows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_provider: Option<SandboxProviderId>,
    /// The folder the turn works in inside that sandbox, as the hub
    /// recorded it when it readied the sandbox (its provider's workspace):
    /// never one the hub assumes. The record keeps it only with
    /// `sandbox_provider` and only a folder a task may name
    /// ([`crate::sandbox_workspace_ok`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_workspace: Option<String>,
    /// The hub placed it in its node's Isolated VM: kept for the turn
    /// ([`crate::Thread::turn_in_vm`]), so a target changed while it runs
    /// never has it taken for one on the machine itself. Left out when
    /// false, so a command asked before it existed is the same command still.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub in_vm: bool,
    /// Its node began it by itself (a helper's run, a harness waking itself):
    /// the hub says only where it found it running, and placed nothing, so
    /// `node` is never [`crate::Thread::turn_node`]. Never told by `message`,
    /// which a carry-on the hub does place may leave out too. Left out when
    /// false, as `in_vm` is.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub node_begun: bool,
}

/// A turn ended, and how.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TurnEnd {
    pub thread: ThreadId,
    /// The turn. Left out only while the hub does not yet name its turns:
    /// then the turn that runs now ends.
    #[serde(default)]
    pub turn: Option<TurnId>,
    #[serde(default = "completed", deserialize_with = "null_as_completed")]
    pub how: HowEnded,
    /// Why, for a turn that was interrupted or failed.
    #[serde(default)]
    pub reason: Option<String>,
}

pub(super) fn completed() -> HowEnded {
    HowEnded::Completed
}

/// A turn cut short by a crash where it ran.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TurnCut {
    pub thread: ThreadId,
    pub turn: TurnId,
    pub reason: String,
}

/// One turn of a thread.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnTurn {
    pub thread: ThreadId,
    pub turn: TurnId,
    /// For `hub.stuck`: why the turn is judged stuck, from the stuck-or-slow
    /// check. Silence alone is never a verdict: a stuck with no reason
    /// hands nothing on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Whether a thread's harness holds background work now, as its node said.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadHoldsWork {
    pub thread: ThreadId,
    #[serde(default, deserialize_with = "null_as_default")]
    pub holds_work: bool,
    /// The work is its harness's alone and its node can leave it draining
    /// while the thread goes on in another (NH-3): a move to another
    /// harness is never held for it. Left out by an older hub: held.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub drains: bool,
    /// The provider of the cloud sandbox the work runs in, when it holds
    /// work over a sandbox's link: judged as [`TurnStart::sandbox_provider`]
    /// is, and kept only where the record does not know where the thread
    /// runs (its turn's end came before this word did).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_provider: Option<SandboxProviderId>,
    /// The workspace recorded for that sandbox, as
    /// [`TurnStart::sandbox_workspace`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_workspace: Option<String>,
}

/// What a running turn last did. Left out, a value stays as it was.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TurnProgress {
    pub thread: ThreadId,
    pub turn: TurnId,
    /// The number of its last piece in the transcript.
    pub last_seq: u64,
    #[serde(default)]
    pub last_line: Option<String>,
    /// When its last piece came.
    #[serde(default)]
    pub last_at: Option<Millis>,
    #[serde(default)]
    pub context: Option<ContextUse>,
}

/// A helper a harness wants to start from a thread, or a later task
/// it gives to a helper it started before. The node holds the helper's run
/// and asks the hub, which sends this.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HelperWanted {
    /// The helper. Before its first run, the id the node proposed for it:
    /// left out, one is made. For a later task, the helper it is given to.
    #[serde(default)]
    pub id: Option<ThreadId>,
    /// The thread that starts it.
    pub parent: ThreadId,
    #[serde(default, deserialize_with = "null_as_default")]
    pub title: String,
    /// The role asked for. With neither this nor `role_name`, the helper
    /// is in its parent's role. A later task names no role, or the
    /// helper's own.
    #[serde(default)]
    pub role: Option<RoleId>,
    /// The role asked for, by the name the tool that started the helper
    /// gave: a role of the parent's project, or else of the workspace.
    #[serde(default)]
    pub role_name: Option<String>,
    /// The harness the helper was started in.
    #[serde(default)]
    pub harness: Option<String>,
    /// The model the helper was started on.
    #[serde(default)]
    pub model: Option<String>,
    /// The item it works on, whose step limit counts its runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<ItemId>,
    /// A new helper with no room is refused, leaving no row, instead of
    /// written queued. Set for a run a node holds at its engine's door:
    /// the thread that asked holds room of its own while it waits, so it
    /// must never wait for room. A later task for a helper there is already
    /// is asked for as any turn is, and is not refused.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "std::ops::Not::not")]
    pub no_queue: bool,
    /// How the parent is woken by its helpers from now (`each`: as each
    /// ends; `all`: once all it waits on have). Left out: as it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_mode: Option<HelperWaitMode>,
    /// Whether the thread that starts it is in an Isolated VM of the machine
    /// that asks: true, as the hub sent it there or that machine says so;
    /// false, only where that machine says it is not and the hub sent it to
    /// none. Left out: not known, and the record goes by its own rows. False
    /// never takes out of a VM one the record has in one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caller_in_vm: Option<bool>,
    /// The paired machine that asks, by the connection it asked on, never by
    /// its own word. Left out for a cloud sandbox's link, which is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caller_node: Option<NodeId>,
}

/// The draft as it is about to be sent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DraftSent {
    pub recipient: String,
    pub text: String,
}

/// The spend as it is about to be made.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SpendMade {
    pub vendor: String,
    pub item: String,
    pub amount: i64,
    pub currency: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AnswerUse {
    pub ask: AskId,
    pub part: String,
    /// For a draft: what is about to be sent, to whom.
    #[serde(default)]
    pub draft: Option<DraftSent>,
    /// For a spend: what is about to be paid.
    #[serde(default)]
    pub spend: Option<SpendMade>,
    /// The last message from the recipient as it is now.
    #[serde(default)]
    pub last_message: Option<String>,
    /// Marked used without being done: why (a token lost as the hub
    /// stopped, a refusal at a restart, a picture no longer held, the hub
    /// not turned off as it starts). Then nothing is written as changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unapplied: Option<String>,
}
