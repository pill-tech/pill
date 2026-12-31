//! One Muse session over one host: open (or resume) it, run its turns, and
//! carry Zeron's steering, stops and answers in.
//!
//! - TURNS. A fresh turn's id is its `turn/start` command id, so the run
//!   knows it before the ack and owns every frame naming it. Its end is the
//!   host's `turn/completed` — authoritative, also for the wake turns Muse
//!   starts on its own when background work finishes (`turn/started` for a
//!   turn nobody submitted).
//! - MODEL. A session on another model than the run asks for is switched
//!   (`session/setModel`) before a prompt goes out, as it opens and before
//!   each steer; when Muse does not switch it, that prompt is not sent.
//! - STEERING. Every later prompt is `turn/start` with `ifBusy: "steer"`:
//!   one atomic command that steers the running turn or starts one when
//!   idle, so a prompt can never fall between the two. Each is confirmed
//!   (`Steered`) when its user-message item enters the conversation, and
//!   forgotten when Muse reclaims it unrun (`turn/unqueued`) or retracts it
//!   (`turn/retracted`). `turn/steer` (stable in 1.4.28) is not used: it
//!   names the turn it expects (`expectedTurnId`) and fails once that turn
//!   ended, which is exactly the race `ifBusy: "steer"` closes; `ifBusy:
//!   "replace"` is never sent (a stop is its own command).
//! - RETRIES. A model attempt Muse retries mid-turn (`turn/retryScheduled`,
//!   `turn/modelRetryScheduled`) takes back what it streamed since the last
//!   tool row ([`AgentEvent::AttemptReset`]), as Claude Code's, Codex's and
//!   Pi's drivers do. `turn/foregroundCompleted` (reminder checks holding
//!   the turn open) is not an end: the turn ends at `turn/completed`.
//! - LIFECYCLE. A session Muse unloads (`session/closed`) or whose live view
//!   fails (`session/viewHealthChanged`) ends a turn still open in plain
//!   words and is resumed before the next prompt; `session/modelRouteUnserved`
//!   is said as a note.
//! - STOP. `turn/interrupt` ends the turn in place (`cancelled`), leaving
//!   the host and its background subagents running.
//! - APPROVALS are answered from the choices the host offers, one stage at
//!   a time: a staged approval (`cd app && make` is two) moves to its next
//!   requirement with `approval/updated`, and each waits for its own
//!   decision. Full access allows each once, supervised asks the person
//!   (yes allows once, no rejects), a read-only title run denies.
//!   QUESTIONS go to the user through [`RunControls::request_input`].
use super::{
    catalog,
    host::{Host, failed},
    normalize::{Normalizer, string, terminal},
    own_servers::{self, Opening},
    rpc::{Client, Inbound, command_id},
};
use crate::{
    HarnessError, SteerMessage, TurnControl,
    watchdog::{ExternalHolds, TurnWatchdog, WatchdogConfig, WatchdogTrigger},
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::Path,
    sync::Arc,
    time::Duration,
};
use tokio::{
    sync::{mpsc, oneshot},
    task::{AbortHandle, JoinSet},
};
use zeron_proto::{
    AgentEvent, DoneStatus, HarnessId, RunRequest, UserInputAnswer, UserInputQuestion,
};

pub(super) type Input =
    dyn Fn(Vec<UserInputQuestion>) -> oneshot::Receiver<Vec<UserInputAnswer>> + Send + Sync;

/// Anthropic-style caps on inline images apply to Muse too.
const MAX_INLINE_IMAGE_BYTES: u64 = 5 * 1024 * 1024;
const OPEN_TIMEOUT: Duration = Duration::from_secs(60);
/// How long the catalog read behind a standing-effort reset (`model/list`,
/// [`Runner::default_tier`]) may take: past it the reset is skipped as on a
/// refusal, so a slow or wedged catalog never holds a run's open, a steer,
/// a Stop or the stop deadline.
const MODEL_LIST_TIMEOUT: Duration = Duration::from_secs(5);
/// How long Muse may take to switch a live session's model before a steer
/// (`session/setModel`, answered at once also mid-turn): past it the prompt is
/// not sent.
const SET_MODEL_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a turn stop (`TurnControl::stop_turn`) may go without Muse
/// confirming the turn `cancelled`: then the run ends, the turn closes as
/// stopped and the host is retired; the next message resumes the session in
/// a fresh one. Under the engine's own 5 s settle for a stop in place.
pub const DEFAULT_STOP_DEADLINE: Duration = Duration::from_secs(4);
/// The note shown when a stored session can no longer be reopened, the same
/// words as ACP's. No session id or raw error: those go to the log.
const LOST_CONTEXT_NOTICE: &str = "Muse couldn't restore the earlier session, so this reply starts a new one without the conversation so far";

/// The run's error when another Muse client holds the stored session
/// (`-32021` `sessionInUse`).
const SESSION_IN_USE: &str = "Muse has this session open somewhere else, so this message \
     wasn't answered. Close it there; the next message tries again";
/// The turn's error when Muse took a queued message back before it ran.
const UNQUEUED: &str = "Muse took this message off its queue before it ran";
/// The turn's error when Muse lost the session's live view mid-turn.
const VIEW_LOST: &str = "Muse lost this session's live events, so this reply stopped. The \
     next message picks the session up again";

/// What Muse Code (1.5.0+) says when a session MCP server shares its name
/// with one of the host's own (`$XDG_CONFIG_HOME/muse/settings.json`
/// `mcpServers`) or a plugin's: it refuses `session/start` and
/// `session/resume` whole.
const MCP_NAME_CONFLICT: &str = "session MCP server name conflicts with a host or plugin server";

/// Whether Muse refused a session for a session MCP server named as one of
/// its host's or plugins' ([`MCP_NAME_CONFLICT`]).
fn mcp_name_conflict(failure: &super::rpc::Failure) -> bool {
    failure.message.contains(MCP_NAME_CONFLICT)
}

/// The run's error when Muse refused a session for a session MCP server
/// named as a host or plugin server of its own: Muse's words, with the
/// session servers the run passed, so the clash can be found (a server is
/// never silently dropped to get past it).
/// Muse's own message (it names the refused command's id) stays in the log.
fn mcp_conflict_error(method: &str, servers: &[String]) -> String {
    format!(
        "Muse {method} failed: {MCP_NAME_CONFLICT} (session MCP servers passed: {}). Rename or \
         remove the MCP server of the same name in the folder's .mcp.json, Muse's own settings or \
         a Muse plugin",
        if servers.is_empty() { "none".to_owned() } else { servers.join(", ") }
    )
}

/// How a `session/resume` refusal is handled, by its MSP error kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResumeRefusal {
    /// `-32020` `sessionNotFound` (or `-32011` `notFound`): start fresh.
    Gone,
    /// `-32021` `sessionInUse`: another client holds it; keep it.
    InUse,
    /// Anything else (`-32040` `viewTruncated` and `-32042` `boundaryPruned`
    /// answer only a resume `cursor`, which this driver never sends): keep
    /// the session, say why.
    Other,
}

impl ResumeRefusal {
    fn of(failure: &super::rpc::Failure) -> Self {
        match (failure.kind.as_str(), failure.code) {
            ("sessionNotFound" | "notFound", _) | (_, -32020) => Self::Gone,
            ("sessionInUse", _) | (_, -32021) => Self::InUse,
            _ => Self::Other,
        }
    }
}

/// Why Muse unloaded a session (`session/closed`'s open `reason`), in words.
fn closed_reason(reason: &str) -> &str {
    match reason {
        "idle" => "it sat idle",
        "hostShutdown" => "Muse is shutting down",
        "leave" => "it was left",
        "" => "for no reason it gave",
        other => other,
    }
}

/// The run's error when Muse refuses to reopen a stored session for a reason
/// other than its being gone: plain words, with Muse's own reason when it
/// says one that names no session id.
fn resume_refused(reason: &str, session: &str) -> String {
    let reason = reason.trim().trim_end_matches('.');
    if reason.is_empty()
        || reason == "request failed"
        || (!session.is_empty() && reason.contains(session))
    {
        "Muse couldn't reopen the earlier session, so this message wasn't answered. The next \
         message tries again"
            .to_owned()
    } else {
        format!(
            "Muse couldn't reopen the earlier session ({reason}), so this message wasn't \
             answered. The next message tries again"
        )
    }
}

/// The error for a prompt Muse refused: Muse's own reason, unless it names
/// the session id or says nothing.
fn prompt_refused(reason: &str, session: &str) -> String {
    let reason = reason.trim().trim_end_matches('.');
    if reason.is_empty() || (!session.is_empty() && reason.contains(session)) {
        "Muse couldn't take the message. Send it again".to_owned()
    } else {
        format!("Muse could not take the message: {reason}")
    }
}

/// Muse's own words in a refused command: without the command it names first
/// (`session/setModel command <id> rejected: `), and none at all when they
/// still name an id or say nothing.
fn refusal_reason<'a>(message: &'a str, session: &str) -> &'a str {
    let message = message.trim().trim_end_matches('.');
    let reason = match message.split_once(" rejected") {
        Some((command, reason)) if command.contains("command ") => {
            reason.trim_start_matches(':').trim()
        }
        _ => message,
    };
    let names_an_id = !session.is_empty() && reason.contains(session)
        || reason
            .split(|c: char| !c.is_ascii_hexdigit() && c != '-')
            .any(|word| word.len() == 36 && uuid::Uuid::parse_str(word).is_ok());
    if names_an_id || reason == "request failed" {
        ""
    } else {
        reason
    }
}

/// The error for a message not sent because its session is not on the model it
/// asks for: that model, Muse's own reason ([`refusal_reason`]), and the model
/// Muse has it on, when it said.
fn model_refused(wanted: &str, actual: Option<&str>, reason: &str, session: &str) -> String {
    let why = match refusal_reason(reason, session) {
        "" => String::new(),
        reason => format!(" ({reason})"),
    };
    let on = actual
        .map(|actual| format!(". It is on {actual}"))
        .unwrap_or_default();
    format!(
        "Muse didn't switch this session to {wanted}{why}{on}, so this message wasn't answered. \
         Pick another model or send it again"
    )
}

/// The model the last `session/modelChanged` of `session` in `frames` names.
fn model_changed<'a>(frames: &'a [Inbound], session: &str) -> Option<&'a str> {
    frames.iter().rev().find_map(|frame| match frame {
        Inbound::Notification { method, params }
            if method == "session/modelChanged" && string(params, "sessionId") == session =>
        {
            Some(string(params, "modelId")).filter(|model| !model.is_empty())
        }
        _ => None,
    })
}

/// How often a session is reopened for one prompt, when what came meanwhile
/// says it was unloaded again. Past it `turn/start`'s own answer decides.
const REOPENINGS: usize = 2;

/// What came of reopening the session before a prompt
/// ([`Runner::reopen_if_needed`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reopened {
    /// It is one to prompt.
    Ready,
    /// It is not, with the run's error set: [`Runner::not_reopened`].
    Refused,
    /// The turn was stopped meanwhile: [`Runner::stopped_reopening`].
    Stopped,
}

/// What a request in flight was for.
enum Pending {
    /// A prompt's `turn/start`; `turn` is the id it would start, `resend`
    /// what it takes to send it again.
    Prompt { turn: String, resend: Resend },
    /// `task/list`, to reconcile the background calls this run holds.
    ReconcileTasks,
    /// Anything else: only a refusal matters.
    Other(&'static str),
}

/// A prompt as it was sent, so a `turn/start` Muse refused because the
/// session was not loaded (`-32024`) can go again once it is resumed.
struct Resend {
    prompt: String,
    attachments: Vec<String>,
    if_busy: &'static str,
    /// Already sent again once: a second refusal is the prompt's answer.
    retried: bool,
}

/// The catalog's default effort per model (`model/list`), read once.
#[derive(Default)]
struct ModelEfforts {
    /// Model id → `defaultReasoningEffort` tier.
    by_model: HashMap<String, String>,
    /// The row Muse marked active for this session, else its default row.
    current: Option<String>,
}

pub(super) struct Runner {
    pub host: Host,
    client: Client,
    pub tx: mpsc::Sender<Result<AgentEvent, HarnessError>>,
    request: RunRequest,
    read_only: bool,
    session: String,
    root: String,
    assistant: String,
    norm: Normalizer,
    /// The turn this run is in, and turns joined into it.
    active: Option<String>,
    joined: HashSet<String>,
    /// The turns of the last turn that ended (it and those joined into it):
    /// a usage frame of theirs that comes after the end is still counted.
    ended: HashSet<String>,
    /// The first prompt was sent and its turn has not ended.
    first: bool,
    /// The run has neither sent its first prompt nor said a `Done`: whatever
    /// ends it now (a refused `session/start`, the open timeout, a crash)
    /// still owes one ([`Self::finish`]).
    opening: bool,
    interrupting: bool,
    pub error: Option<String>,
    pending: HashMap<u64, Pending>,
    /// Prompts accepted but not yet seen entering the conversation, by
    /// their `turn/start` command id.
    deliveries: VecDeque<String>,
    /// The user message each delivery carries, by its `turn/start` command
    /// id: named on its `Steered` confirmation.
    delivery_messages: HashMap<String, String>,
    /// Prompts not sent, their model refused while a turn ran: the error of
    /// each and its user message, said once that turn is over
    /// ([`Self::say_refused`]).
    refused: VecDeque<(String, Option<String>)>,
    /// The first user message of the opening prompt is not a delivery.
    initial_message: bool,
    seen_messages: HashSet<String>,
    pub input: Option<Arc<Input>>,
    dialogs: JoinSet<()>,
    questions: HashMap<String, AbortHandle>,
    /// Per open approval, the requirement last decided (or being asked),
    /// so a repeated `approval/updated` for it is not decided twice.
    approvals: HashMap<String, Value>,
    /// Supervised approvals waiting on the person, by approval id.
    asking: HashMap<String, AbortHandle>,
    pub turn: TurnControl,
    lost_context: Option<String>,
    /// How long a turn stop is waited for (see [`DEFAULT_STOP_DEADLINE`]).
    pub stop_deadline: Duration,
    /// When the turn stop in flight gives up on Muse.
    stop_by: Option<tokio::time::Instant>,
    /// The run ended because Muse did not confirm a stop in time, or did not
    /// reopen the session for one: its turn is settled before the host is
    /// shut down.
    pub retired_by_stop: bool,
    /// Muse unloaded the session (`session/closed`) or lost its live view
    /// (`session/viewHealthChanged`): the next prompt resumes it first.
    reopen: bool,
    /// It could not be: the run ends ([`Runner::not_reopened`]).
    not_reopened: bool,
    /// The session is being reopened, and the frames that came meanwhile
    /// handled, for a prompt that waits on it.
    reopening: bool,
    /// A stop was asked since that began.
    reopen_stopped: bool,
    /// That prompt still owes a `Done`: its turn has not begun, and none said
    /// since took it along. Any but a `Completed` one does ([`Self::end`]): the
    /// host drops the prompts still on their way at a stop, and ends the run at
    /// an error, but goes on waiting for them once a turn completed.
    unsent: bool,
    /// A model retry was scheduled and its attempt has not started yet.
    retry_pending: bool,
    /// The reminder agents holding the turn open after its foreground work
    /// (`turn/foregroundCompleted`), for the log.
    blocking_reminders: Vec<String>,
    /// The session's standing reasoning effort, as last set or reported
    /// (`session/reasoningEffortChanged`).
    standing_effort: Option<String>,
    /// The background calls last published to the host, by id.
    published_tools: Vec<String>,
    /// The resumed session said it has no standing effort (its snapshot
    /// carries none): nothing to reset.
    standing_unset: bool,
    /// The session's model as Muse last said it, its own `default` too: what
    /// a prompt's model is checked against.
    session_model: Option<String>,
    /// The last model known by name, never Muse's `default`: what a turn
    /// Muse starts itself is said to run on.
    named_model: Option<String>,
    /// The catalog's default efforts, read when a standing effort must go
    /// back to the model's own.
    efforts: Option<ModelEfforts>,
    /// The mid-turn watchdog (see [`crate::watchdog`]): armed while a turn
    /// is open, disarmed as it ends.
    pub watchdog: TurnWatchdog,
    /// Questions and approvals waiting on the person: they hold the
    /// watchdog for as long as they wait.
    pub waits: crate::watchdog::HumanWaits,
    /// Since when subagents or background calls have been running: a hold,
    /// within the watchdog's cap.
    background_since: Option<tokio::time::Instant>,
}

impl Runner {
    pub fn new(
        host: Host,
        tx: mpsc::Sender<Result<AgentEvent, HarnessError>>,
        request: RunRequest,
        read_only: bool,
    ) -> Self {
        let client = host.client();
        let root = workspace_root(Path::new(&request.cwd));
        Self {
            host,
            client,
            tx,
            request,
            read_only,
            session: String::new(),
            root,
            assistant: uuid::Uuid::new_v4().to_string(),
            norm: Normalizer::default(),
            active: None,
            joined: HashSet::new(),
            ended: HashSet::new(),
            first: false,
            opening: true,
            interrupting: false,
            error: None,
            pending: HashMap::new(),
            deliveries: VecDeque::new(),
            delivery_messages: HashMap::new(),
            refused: VecDeque::new(),
            initial_message: true,
            seen_messages: HashSet::new(),
            input: None,
            dialogs: JoinSet::new(),
            questions: HashMap::new(),
            approvals: HashMap::new(),
            asking: HashMap::new(),
            turn: TurnControl::default(),
            lost_context: None,
            stop_deadline: DEFAULT_STOP_DEADLINE,
            stop_by: None,
            retired_by_stop: false,
            reopen: false,
            not_reopened: false,
            reopening: false,
            reopen_stopped: false,
            unsent: false,
            retry_pending: false,
            blocking_reminders: Vec::new(),
            standing_effort: None,
            published_tools: Vec::new(),
            standing_unset: false,
            session_model: None,
            named_model: None,
            efforts: None,
            watchdog: TurnWatchdog::new(WatchdogConfig::default()),
            waits: crate::watchdog::HumanWaits::default(),
            background_since: None,
        }
    }

    async fn emit(&self, event: AgentEvent) -> Result<(), HarnessError> {
        self.tx
            .send(Ok(event))
            .await
            .map_err(|_| HarnessError::Protocol("Muse event consumer closed".into()))
    }

    /// A note mid-run (an `Error` the transcript shows as a note): never on
    /// a read-only (title) run, where any `Error` fails the title, and a
    /// committed part, so a retried model attempt keeps the text before it.
    async fn note(&mut self, message: String) -> Result<(), HarnessError> {
        if self.read_only {
            tracing::debug!(target: "zeron_harness::muse", %message, "a note on a title run is not said");
            return Ok(());
        }
        self.norm.commit();
        self.emit(AgentEvent::Error { message }).await
    }

    async fn started(&self, model: String) -> Result<(), HarnessError> {
        self.emit(AgentEvent::SessionStarted {
            harness: HarnessId::Muse,
            model,
            tools: vec![],
            cwd: self.request.cwd.clone(),
            session_id: self.session.clone(),
            assistant_message_id: self.assistant.clone(),
        })
        .await
    }

    /// The run's last word for an unfinished turn (teardown, crash), one whose
    /// prompt still waited on a reopening, or a run that ended before its
    /// first turn: one `Done` with the run's own error, and for the last no
    /// session, so the stored one is tried again next message (as when Muse
    /// refuses to reopen it). Without it the engine's "harness stream ended
    /// without Done" would be all that showed.
    pub async fn finish(&mut self) -> Result<(), HarnessError> {
        let opening = std::mem::take(&mut self.opening);
        let unsent = std::mem::take(&mut self.unsent);
        if self.active.is_none() && !self.first && !opening && !unsent {
            return Ok(());
        }
        self.active = None;
        self.watchdog.disarm();
        self.first = false;
        self.dialogs.abort_all();
        let status = if self.error.is_some() {
            DoneStatus::Errored
        } else {
            DoneStatus::Interrupted
        };
        // The turn saw what drained in it: no wake is due for that.
        self.turn.clear_drained();
        self.emit(AgentEvent::Done {
            status,
            result: None,
            error: self.error.clone(),
            session_id: (!opening && !self.session.is_empty()).then(|| self.session.clone()),
        })
        .await
    }

    fn model(&self) -> Option<&str> {
        self.request.model.as_deref().and_then(real_model)
    }

    /// Keep `said` as the session's model by name, if it names one.
    fn name_model(&mut self, said: Option<&str>) {
        if let Some(model) = said.and_then(real_model) {
            self.named_model = Some(model.to_owned());
        }
    }

    fn approval_mode(&self) -> &'static str {
        if self.read_only {
            "denyUnmatched"
        } else if super::full_access(&self.request) {
            "allowAll"
        } else {
            "promptUnmatched"
        }
    }

    /// Without an explicit profile Muse applies its configured default, which
    /// can be an AI reviewer deciding approvals instead of the run.
    fn permission_profile(&self) -> &'static str {
        if super::full_access(&self.request) {
            ":unrestricted"
        } else {
            ":ask-me"
        }
    }

    /// Zeron's MCP server, as a session-scoped stdio server. `optional`: a
    /// server that cannot start must not fail the whole turn.
    /// The plugins' native servers ([`RunRequest::extra_mcp`]) ride beside it.
    /// A run that needs them on a Muse Code build that cannot take session
    /// servers is refused with why ([`McpUnsupported`]); a read-only run
    /// (the title) asks for no capabilities and needs none of them.
    ///
    /// Any other run's config also keeps out the servers its folder names
    /// ([`own_servers`]), so it has one even without servers of its own.
    fn config(&self) -> Result<Option<Value>, OpenRefused> {
        let config = session_mcp_config(
            &self.own_servers(),
            self.host.granted.iter().any(|c| c == "sessionMcp"),
            !self.read_only,
        )?;
        if self.read_only {
            // Its workspace is not trusted: Muse starts no server there.
            return Ok(config);
        }
        if !own_servers::takes_admission(self.host.version.as_deref()) {
            return Err(own_servers::Refused::TooOld.into());
        }
        let home = crate::executable::home_dir_in(&self.request.env);
        let commands: Vec<&Path> = config
            .iter()
            .filter_map(|config| config["mcpServers"].as_object())
            .flat_map(|servers| servers.values())
            .filter_map(|server| server["command"].as_str().map(Path::new))
            .collect();
        match own_servers::opening(Path::new(&self.root), home.as_deref(), commands)? {
            Opening::OwnServersOnly => Ok(Some(only_own_servers(config))),
            Opening::NothingToStart => Ok(config),
        }
    }

    /// Whether the host's `answer` to `session/start` or `session/resume`
    /// sent with `params` says it kept the folder's servers out, when asked
    /// to; when not asked to, whether there is still no file that names any.
    /// If not, the run's error is set: a turn there would run beside
    /// whatever the folder started.
    fn kept_out(&mut self, params: &Value, answer: &Value) -> bool {
        if self.read_only {
            return true;
        }
        let refused = if asks_admission(params) {
            let passed = self.passed_servers(params);
            match own_servers::admitted(answer, &passed) {
                Some(missing) => {
                    if !missing.is_empty() {
                        tracing::warn!(target: "zeron_harness::muse", ?missing, "Muse left out MCP servers of the session's own");
                    }
                    return true;
                }
                None => own_servers::Refused::NoLonger,
            }
        } else {
            match own_servers::named_by_a_folder(Path::new(&self.root)) {
                Some(file) => own_servers::Refused::Folder(file),
                None => return true,
            }
        };
        tracing::warn!(
            target: "zeron_harness::muse",
            version = ?self.host.version,
            answered = %answer["admittedSessionMcpServers"],
            "Muse did not confirm it kept the folder's MCP servers out; the run ends"
        );
        self.error = Some(refused.to_string());
        false
    }

    /// The session MCP servers the run passes, by [`own_servers`]'s rules
    /// and as [`session_mcp_config`] sends them (Zeron's own last).
    fn own_servers(&self) -> Vec<(zeron_proto::McpServer, String)> {
        session_servers(self.request.mcp.as_ref(), &self.request.extra_mcp, &self.request.env)
    }

    /// The names of the servers `params` open a session with, as they were
    /// sent, and of those the host adds to them on the way to a Muse Code that
    /// runs whole in an Isolated VM ([`super::GUEST_SERVERS_ENV`]).
    fn passed_servers(&self, params: &Value) -> Vec<String> {
        let sent = params["config"]["mcpServers"].as_object();
        let mut names: Vec<String> = sent.into_iter().flat_map(|servers| servers.keys().cloned()).collect();
        if asks_admission(params)
            && self.request.env.contains_key(crate::ISOLATED_VM_ENV)
            && let Some(added) = self.request.env.get(super::GUEST_SERVERS_ENV)
        {
            names.extend(serde_json::from_str::<Vec<String>>(added).unwrap_or_default());
        }
        names
    }

    /// [`Self::config`] for opening the session: the config, or `Err` with
    /// the run's error set, so the run ends with it in plain words, like a
    /// refused resume ([`Self::open`]).
    fn config_or_refuse(&mut self) -> Result<Option<Value>, ()> {
        self.config().map_err(|refused| {
            self.log_refused(&refused);
            self.error = Some(refused.to_string());
        })
    }

    fn log_refused(&self, refused: &OpenRefused) {
        tracing::warn!(
            target: "zeron_harness::muse",
            version = ?self.host.version,
            ?refused,
            "the session is not opened with its MCP servers; the turn is refused"
        );
    }

    /// `session/resume` of the session `id`: Muse's answer once it is one to
    /// prompt ([`Self::kept_out`]), else why not, as the run's error (`None`:
    /// the session is gone). Every reopening goes this way.
    ///
    /// Muse starts a stored session's servers in the folder it was stored
    /// for, which may be another than the run's. So where Muse cannot take
    /// `admitSessionMcpServers` it is reopened only when it was stored for
    /// the very folder [`own_servers::opening`] looked at, as Muse says
    /// before anything of it is loaded.
    async fn resume(
        &mut self,
        id: &str,
        backlog: &mut Vec<Inbound>,
    ) -> Result<Result<Value, Option<String>>, HarnessError> {
        let config = match self.config() {
            Ok(config) => config,
            Err(refused) => {
                self.log_refused(&refused);
                return Ok(Err(Some(refused.to_string())));
            }
        };
        let mut params = json!({
            "sessionId": id,
            "excludeItems": true,
            "permissionProfile": self.permission_profile(),
        });
        if let Some(config) = config {
            params["config"] = config;
        }
        if !self.read_only && !asks_admission(&params) {
            // Read without loading it: no server starts (live-probed).
            let stored = match self.host.call("session/read", json!({ "sessionId": id }), backlog).await? {
                Ok(stored) => stored,
                Err(failure) if ResumeRefusal::of(&failure) == ResumeRefusal::Gone => return Ok(Err(None)),
                Err(failure) => {
                    tracing::warn!(target: "zeron_harness::muse", session = %id, kind = %failure.kind, "session/read refused: {}", failure.message);
                    Value::Null
                }
            };
            // The run's own is canonical, or `opening` had refused it.
            if stored["session"]["workspaceRoot"] != self.root.as_str() {
                tracing::warn!(
                    target: "zeron_harness::muse",
                    session = %id,
                    stored = %stored["session"]["workspaceRoot"],
                    root = %self.root,
                    "the stored session is not known to be for the run's folder, where Muse cannot leave a folder's MCP servers out; not reopened"
                );
                return Ok(Err(Some(own_servers::Refused::StoredFor.to_string())));
            }
        }
        let refused = match self.host.call("session/resume", params.clone(), backlog).await? {
            Ok(answer) if self.kept_out(&params, &answer) => return Ok(Ok(answer)),
            Ok(_) => return Ok(Err(self.error.take())),
            Err(failure) => failure,
        };
        tracing::warn!(
            target: "zeron_harness::muse",
            session = %id,
            code = refused.code,
            kind = %refused.kind,
            reason = %refused.reason,
            "session/resume refused: {}",
            refused.message
        );
        if let Some(refused) = own_servers::refused(&refused, own_servers::Refused::StoredFor) {
            return Ok(Err(Some(refused.to_string())));
        }
        // A session server named as one of the host's or a plugin's: said
        // with the servers passed, the session kept for the next message (a
        // rename lets it reopen).
        if mcp_name_conflict(&refused) {
            return Ok(Err(Some(mcp_conflict_error("session/resume", &self.passed_servers(&params)))));
        }
        Ok(Err(match ResumeRefusal::of(&refused) {
            ResumeRefusal::Gone => None,
            // Another Muse client holds the session: kept for the next
            // message, said in plain words.
            ResumeRefusal::InUse => Some(SESSION_IN_USE.to_owned()),
            // Any other refusal keeps the stored session for the next
            // message. Muse's own words stay in the error (they say why, and
            // pill reads a sign-in or a limit from them); the method, error
            // kind and session id go to the log.
            ResumeRefusal::Other => Some(resume_refused(&refused.message, id)),
        }))
    }

    /// Open the session: resume the stored one, or start fresh — also when
    /// the stored one is gone, with a notice (the engine would otherwise try
    /// the same dead id forever). `None` when Muse refused to reopen it for
    /// any other reason, with the run's error set ([`Self::error`]).
    async fn open(&mut self, backlog: &mut Vec<Inbound>) -> Result<Option<Value>, HarnessError> {
        // Stable MSP v1 is all a session needs as of Muse Code 1.4.28
        // (`usage/changed`, `session/setReasoningEffort`, the retry and
        // lifecycle notifications); the account methods are still
        // experimental ([`super::account`]), and so is the member that keeps
        // a folder's MCP servers out ([`own_servers`]).
        self.host.initialize_with(self.read_only, !self.read_only).await?;
        if let Some(id) = self.request.resume.clone() {
            match self.resume(&id, backlog).await? {
                Ok(result) => {
                    self.session = id;
                    // The standing effort the session holds, when its
                    // snapshot came with the answer (absent until one is set).
                    let state = &result["history"]["snapshot"]["state"];
                    if state.is_object() {
                        self.standing_effort = state["reasoningEffort"]["reasoningEffort"]
                            .as_str()
                            .map(str::to_owned);
                        self.standing_unset = self.standing_effort.is_none();
                    }
                    let mode = json!({"sessionId": self.session, "mode": self.approval_mode()});
                    self.host
                        .call("session/setApprovalMode", mode, backlog)
                        .await?
                        .map_err(|f| failed("session/setApprovalMode", &f))?;
                    return Ok(Some(result));
                }
                // The notice says what it means for the reply; the session id
                // and Muse's own error stay in the log.
                Err(None) => {
                    self.lost_context = Some(LOST_CONTEXT_NOTICE.to_owned());
                    self.request.resume = None;
                }
                // The run's own error, said as is (no "protocol error").
                Err(refused) => {
                    self.error = refused;
                    return Ok(None);
                }
            }
        }
        self.session = command_id();
        let mut params = json!({
            "sessionId": self.session,
            "workspaceRoot": self.root,
            "providerId": "meta",
            "approvalMode": self.approval_mode(),
        });
        if self.read_only {
            // The title's instructions as the session's developer prompt
            // (`SessionConfig.developerPrompt`, stable since Muse Code
            // 1.4.28): they replace the user's own developer instructions for
            // this one-shot run. The prompt still carries them, for a host
            // that does not serve developer instructions (it ignores the
            // member).
            params["config"] = json!({ "developerPrompt": crate::TITLE_INSTRUCTIONS });
        } else {
            params["permissionProfile"] = json!(self.permission_profile());
            match self.config_or_refuse() {
                Ok(Some(config)) => params["config"] = config,
                Ok(None) => {}
                Err(()) => return Ok(None),
            }
        }
        if let Some(model) = self.model() {
            params["modelId"] = json!(model);
        }
        let result = match self.host.call("session/start", params.clone(), backlog).await? {
            Ok(result) => result,
            Err(failure) if let Some(refused) = own_servers::refused(&failure, own_servers::Refused::NotHere((&self.root).into())) => {
                tracing::warn!(target: "zeron_harness::muse", version = ?self.host.version, reason = %failure.reason, "session/start refused: {}", failure.message);
                self.error = Some(refused.to_string());
                return Ok(None);
            }
            Err(failure) if mcp_name_conflict(&failure) => {
                let servers = self.passed_servers(&params);
                tracing::warn!(
                    target: "zeron_harness::muse",
                    servers = ?servers,
                    "session/start refused: a session MCP server is named as a Muse host or plugin server: {}",
                    failure.message
                );
                return Err(HarnessError::Protocol(mcp_conflict_error("session/start", &servers)));
            }
            Err(failure) => return Err(failed("session/start", &failure)),
        };
        if result["session"]["sessionId"] != self.session.as_str() {
            return Err(HarnessError::Protocol(
                "Muse started a different session than it was asked to".into(),
            ));
        }
        if !self.kept_out(&params, &result) {
            return Ok(None);
        }
        Ok(Some(result))
    }

    /// Resume the session before the next prompt when Muse unloaded it or
    /// lost its live view: `session/resume` (which also re-subscribes this
    /// connection) and the approval mode. Its servers start afresh with it,
    /// so the answer is waited for and looked at as at the start
    /// ([`Self::kept_out`]): no prompt may follow one that is not
    /// [`Reopened::Ready`].
    ///
    /// (Boxed: the frames that came meanwhile are handled here, and one may
    /// reopen again.)
    fn reopen_if_needed(&mut self) -> futures::future::BoxFuture<'_, Result<Reopened, HarnessError>> {
        Box::pin(async move {
            if !self.reopen || self.session.is_empty() {
                return Ok(Reopened::Ready);
            }
            // Found by a frame that came during a reopening stopped since: no
            // prompt goes out that another could be for.
            if self.reopening && self.reopen_stopped {
                return Ok(Reopened::Stopped);
            }
            let outer = !std::mem::replace(&mut self.reopening, true);
            if outer {
                self.reopen_stopped = false;
                self.unsent = true;
            }
            let mut reopened = Reopened::Ready;
            for _ in 0..REOPENINGS {
                reopened = self.reopen_once().await?;
                // What came meanwhile may have found it unloaded again.
                if reopened != Reopened::Ready || !self.reopen {
                    break;
                }
            }
            if outer {
                self.reopening = false;
                // Any other is settled by who asked, or as the run ends.
                if reopened == Reopened::Ready {
                    self.unsent = false;
                }
            }
            Ok(reopened)
        })
    }

    /// One reopening of [`Self::reopen_if_needed`]. A stop asked meanwhile
    /// keeps the prompt from being sent, and has until the stop deadline to
    /// see the session reopened; past it, or when it is not one to prompt,
    /// the host is retired. (One for "send now" never retires it for being
    /// slow: it waits as long as the reopening may take.)
    async fn reopen_once(&mut self) -> Result<Reopened, HarnessError> {
        self.reopen = false;
        let id = self.session.clone();
        let (turn, stop_deadline) = (self.turn.clone(), self.stop_deadline);
        let mut backlog = Vec::new();
        let mut stopped = false;
        let mut stop_by = None;
        let resumed = {
            let resuming = tokio::time::timeout(OPEN_TIMEOUT, self.resume(&id, &mut backlog));
            tokio::pin!(resuming);
            loop {
                tokio::select! {
                    resumed = &mut resuming => break resumed.ok(),
                    _ = turn.stop_requested() => {
                        stopped = true;
                        stop_by = turn.retires_on_deadline().then(|| tokio::time::Instant::now() + stop_deadline);
                    }
                    _ = tokio::time::sleep_until(stop_by.unwrap_or_else(tokio::time::Instant::now)), if stop_by.is_some() => break None,
                }
            }
        };
        self.reopen_stopped |= stopped;
        let refused = match resumed {
            Some(resumed) => resumed?.err(),
            None => {
                tracing::warn!(target: "zeron_harness::muse", session = %id, stopped, "session/resume did not answer in time");
                Some(None)
            }
        };
        if let Some(refused) = refused {
            if self.reopen_stopped {
                self.retired_by_stop = true;
                return Ok(Reopened::Stopped);
            }
            self.error = Some(refused.unwrap_or_else(|| resume_refused("", &id)));
            return Ok(Reopened::Refused);
        }
        let mode = self.client.request(
            "session/setApprovalMode",
            json!({"sessionId": self.session, "mode": self.approval_mode()}),
        )?;
        self.pending
            .insert(mode, Pending::Other("session/setApprovalMode"));
        // What ran in the background meanwhile may have ended unseen.
        self.reconcile_tasks()?;
        for frame in backlog {
            // (All of them, also once stopped: a turn or background work may
            // have ended in one. None reopens the session then.)
            self.frame(frame).await?;
            // It found the session unloaded again, and not reopened.
            if self.over() {
                break;
            }
        }
        Ok(if self.not_reopened {
            Reopened::Refused
        } else if self.reopen_stopped {
            Reopened::Stopped
        } else {
            Reopened::Ready
        })
    }

    /// Whether the run ends here, its host retired: no prompt may follow.
    fn over(&self) -> bool {
        self.not_reopened || self.retired_by_stop
    }

    /// The turn was stopped while its prompt waited on a reopening
    /// ([`Self::reopen_if_needed`]), so that is not sent: it ends stopped,
    /// unless its end was said meanwhile ([`Self::unsent`]). A host retired for
    /// it says so as the run ends ([`Self::finish`]).
    /// `refused`: the turn Muse had refused to start, when that is what waited.
    async fn stopped_reopening(&mut self, refused: Option<&str>) -> Result<(), HarnessError> {
        if self.retired_by_stop {
            return Ok(());
        }
        if self.active.is_some() && self.active.as_deref() != refused {
            // Another turn goes on: that is what is stopped, and its end is
            // the prompt's too.
            self.unsent = false;
            self.stop();
            return Ok(());
        }
        if self.active.is_none() && !self.unsent {
            return Ok(());
        }
        self.end(DoneStatus::Interrupted).await
    }

    /// The session could not be reopened as it must be
    /// ([`Self::reopen_if_needed`], which set the error): the turn that waited
    /// on it ends with that error, unless its end was said meanwhile
    /// ([`Self::unsent`]), and the run with it, so its host is retired.
    /// The stored session is kept, and the next message opens it in a new one.
    async fn not_reopened(&mut self) -> Result<(), HarnessError> {
        if self.not_reopened {
            return Ok(());
        }
        let turns: Vec<String> = self.active.iter().chain(&self.joined).cloned().collect();
        for turn in turns {
            let _ = self.interrupt_turn(&turn);
        }
        self.not_reopened = true;
        if self.active.is_none() && !self.unsent {
            return Ok(());
        }
        self.end(DoneStatus::Errored).await
    }

    /// Ask Muse which tasks still run (`task/list`), when this run holds
    /// background calls whose end it may have missed (a reopen, a
    /// `view/gap`, a view back after it failed). Not waited on.
    fn reconcile_tasks(&mut self) -> Result<(), HarnessError> {
        if self.norm.background_tools.is_empty()
            || self.session.is_empty()
            || self.pending.values().any(|p| matches!(p, Pending::ReconcileTasks))
        {
            return Ok(());
        }
        let id = self
            .client
            .request("task/list", json!({"sessionId": self.session}))?;
        self.pending.insert(id, Pending::ReconcileTasks);
        Ok(())
    }

    /// Whether the `turn/start` that would start `turn` is still unanswered.
    fn unanswered(&self, turn: &str) -> bool {
        self.pending
            .values()
            .any(|p| matches!(p, Pending::Prompt { turn: sent, .. } if sent == turn))
    }

    /// Run the opening prompt, then every steer, until steering closes and
    /// the last turn has ended.
    pub async fn run(
        &mut self,
        steering: &mut mpsc::Receiver<SteerMessage>,
    ) -> Result<(), HarnessError> {
        let mut backlog = Vec::new();
        let Some(opened) = tokio::time::timeout(OPEN_TIMEOUT, self.open(&mut backlog))
            .await
            .map_err(|_| HarnessError::Protocol("Muse startup timed out".into()))??
        else {
            // Refused: the run ends here, with its error in plain words and
            // no session, so the stored one is tried again next message.
            self.opening = false;
            let error = self.error.take();
            return self
                .emit(AgentEvent::Done {
                    status: DoneStatus::Errored,
                    result: None,
                    error,
                    session_id: None,
                })
                .await;
        };
        let mut model = opened["session"]["modelId"]
            .as_str()
            .filter(|model| !model.is_empty())
            .map(str::to_owned);
        if let Some(wanted) = self.model().map(str::to_owned)
            && model.as_deref() != Some(&wanted)
        {
            if let Err(error) = self
                .require_model(&wanted, model.as_deref(), OPEN_TIMEOUT, &mut backlog)
                .await?
            {
                // As when Muse refuses to open it: no prompt goes to another
                // model, and the stored session is tried again next message.
                self.opening = false;
                return self
                    .emit(AgentEvent::Done {
                        status: DoneStatus::Errored,
                        result: None,
                        error: Some(error),
                        session_id: None,
                    })
                    .await;
            }
            model = Some(wanted);
        }
        self.session_model = model.clone();
        self.name_model(model.as_deref());
        // The session's standing effort, so the turns Muse starts itself
        // (wakes) think as hard as the ones this run sends. A run with no
        // effort leaves Muse's default, also on a resumed session that may
        // still hold one an earlier run set: that one goes back to the
        // model's own default (`setReasoningEffort` is durable and has no
        // unset).
        if !self.read_only {
            if let Some(effort) = catalog::effort(self.request.reasoning) {
                self.set_effort(effort)?;
            } else if self.request.resume.is_some() && !self.standing_unset {
                self.reset_effort(&mut backlog).await?;
            }
        }
        // Said before the session starts, as ACP does: pill shows an error
        // from then as a note, and drops one said later once the turn completes.
        if let Some(message) = self.lost_context.take() {
            self.emit(AgentEvent::Error { message }).await?;
        }
        self.started(model.unwrap_or_else(|| "default".into()))
            .await?;
        let prompt = if self.read_only {
            format!(
                "{}\n\n<session_request>\n{}\n</session_request>",
                crate::TITLE_INSTRUCTIONS,
                self.request.prompt
            )
        } else {
            self.request.prompt.clone()
        };
        let attachments = self.request.attachments.clone();
        let turn = self.submit(&prompt, &attachments, "queue").await?;
        self.active = Some(turn);
        self.watchdog.start_turn(tokio::time::Instant::now());
        self.first = true;
        self.opening = false;
        for frame in backlog {
            self.frame(frame).await?;
            if self.over() {
                break;
            }
        }
        let mut open = !self.read_only;
        loop {
            self.say_refused().await?;
            if self.over() || !open && self.active.is_none() && self.pending.is_empty() {
                return Ok(());
            }
            let stop_by = self.stop_by.filter(|_| self.active.is_some());
            // Armed only while a turn is open, and never once a stop owns
            // its end.
            let watchdog_deadline = if self.active.is_some() && !self.interrupting {
                let holds = self.watchdog_holds();
                self.watchdog.deadline(&holds)
            } else {
                None
            };
            tokio::select! {
                frame = self.host.next() => {
                    let frame = frame?;
                    // Any frame is a sign of life; its events say whether it
                    // is progress (`notification`).
                    if self.active.is_some() {
                        self.watchdog.note_activity(tokio::time::Instant::now());
                    }
                    self.frame(frame).await?;
                },
                steer = steering.recv(), if open => match steer {
                    Some(steer) => self.steer(steer).await?,
                    None => open = false,
                },
                _ = self.turn.stop_requested() => self.stop(),
                task = self.turn.background_stop_requested() => self.stop_task(task)?,
                // Muse did not confirm the stop in time (wedged on the
                // cancel): the run ends here, its host is retired, and the
                // turn closes as stopped ([`Self::finish`]).
                _ = tokio::time::sleep_until(stop_by.unwrap_or_else(tokio::time::Instant::now)), if stop_by.is_some() => {
                    tracing::warn!(target: "zeron_harness::muse", after = ?self.stop_deadline, "Muse did not confirm a turn stop; retiring the host");
                    self.stop_by = None;
                    self.retired_by_stop = true;
                    return Ok(());
                }
                // Mid-turn watchdog (see [`crate::watchdog`]).
                _ = tokio::time::sleep_until(watchdog_deadline.unwrap_or_else(tokio::time::Instant::now)),
                    if watchdog_deadline.is_some() =>
                {
                    // A frame already read off the wire goes first: the
                    // deadline is looked at again once it has.
                    if self.host.ready() {
                        continue;
                    }
                    let now = tokio::time::Instant::now();
                    let holds = self.watchdog_holds();
                    if let Some(trigger) = self.watchdog.check(now, &holds) {
                        return self.watchdog_fired(trigger).await;
                    }
                }
            }
        }
    }

    /// What holds the watchdog beside its own tool holds: a question or
    /// approval waiting on the person, and running subagents or background
    /// calls (within the watchdog's cap, from when they started running)
    /// once the open turn has made progress. Ones an earlier turn left
    /// running never hold a new turn's first progress: a turn that starts
    /// its own made progress doing so.
    fn watchdog_holds(&mut self) -> ExternalHolds {
        let busy =
            !self.norm.running_subagents.is_empty() || !self.norm.background_tools.is_empty();
        if !busy {
            self.background_since = None;
        } else if self.background_since.is_none() {
            self.background_since = Some(tokio::time::Instant::now());
        }
        let crate::watchdog::ExternalHolds {
            waiting,
            answered_at,
            ..
        } = self.waits.holds();
        ExternalHolds {
            waiting,
            answered_at,
            held_until: self
                .watchdog
                .progressed()
                .then(|| {
                    self.background_since
                        .map(|since| since + self.watchdog.hold_cap())
                })
                .flatten(),
        }
    }

    /// The watchdog ran out: the turn ends Errored (never Completed: #296)
    /// with the session kept, and the run ends, so the wedged host is
    /// retired and the next message resumes the session in a fresh one.
    async fn watchdog_fired(&mut self, trigger: WatchdogTrigger) -> Result<(), HarnessError> {
        tracing::warn!(
            target: "zeron_harness::muse",
            session = %self.session,
            tier = ?trigger.tier,
            silent_ms = trigger.silent_ms(),
            bound_ms = trigger.bound.as_millis() as u64,
            abandoned_holds = self.watchdog.holds.len(),
            running_subagents = self.norm.running_subagents.len(),
            background_tools = self.norm.background_tools.len(),
            "Muse Code {} for {}; ending the turn and retiring the host",
            trigger.what(),
            trigger.span()
        );
        if let Some(turn) = self.active.clone() {
            for joined in self.joined.iter().cloned().collect::<Vec<_>>() {
                let _ = self.interrupt_turn(&joined);
            }
            let _ = self.interrupt_turn(&turn);
        }
        self.emit(AgentEvent::Error {
            message: trigger.said("Muse"),
        })
        .await?;
        self.error = Some(trigger.ended("Muse"));
        self.end(DoneStatus::Errored).await
    }

    /// `session/setReasoningEffort`: the session's standing effort, which a
    /// turn's own `reasoningEffort` overrides for that turn.
    fn set_effort(&mut self, effort: &str) -> Result<(), HarnessError> {
        if self.standing_effort.as_deref() == Some(effort) {
            return Ok(());
        }
        let id = self.client.request(
            "session/setReasoningEffort",
            json!({"sessionId": self.session, "reasoningEffort": effort}),
        )?;
        self.pending
            .insert(id, Pending::Other("session/setReasoningEffort"));
        self.standing_effort = Some(effort.to_owned());
        Ok(())
    }

    /// The current model's `defaultReasoningEffort`, from `model/list`
    /// (read once, on this host; a refusal, no answer within
    /// [`MODEL_LIST_TIMEOUT`] or a row without one is `None`). Frames that
    /// arrive meanwhile go to `backlog`; a late answer is dropped as one
    /// nobody waits for.
    async fn default_tier(
        &mut self,
        backlog: &mut Vec<Inbound>,
    ) -> Result<Option<String>, HarnessError> {
        if self.efforts.is_none() {
            let listed = tokio::time::timeout(
                MODEL_LIST_TIMEOUT,
                self.host
                    .call("model/list", json!({"sessionId": self.session}), backlog),
            )
            .await;
            self.efforts = Some(match listed {
                Ok(listed) => match listed? {
                    Ok(result) => {
                        let (by_model, current) = catalog::default_tiers(&result);
                        ModelEfforts { by_model, current }
                    }
                    Err(failure) => {
                        tracing::warn!(target: "zeron_harness::muse", kind = %failure.kind, "model/list refused: {}", failure.message);
                        ModelEfforts::default()
                    }
                },
                Err(_) => {
                    tracing::warn!(
                        target: "zeron_harness::muse",
                        timeout = ?MODEL_LIST_TIMEOUT,
                        "model/list did not answer in time; the standing effort stays"
                    );
                    ModelEfforts::default()
                }
            });
        }
        let efforts = self.efforts.as_ref().expect("read above");
        // The one it is on, also when it did not switch to the run's.
        let model = self
            .session_model
            .clone()
            .or_else(|| self.model().map(str::to_owned))
            .or_else(|| efforts.current.clone());
        Ok(model.and_then(|model| efforts.by_model.get(&model).cloned()))
    }

    /// Put the session's standing effort back to the model's own default.
    async fn reset_effort(&mut self, backlog: &mut Vec<Inbound>) -> Result<(), HarnessError> {
        match self.default_tier(backlog).await? {
            Some(tier) => self.set_effort(&tier),
            None => {
                tracing::warn!(
                    target: "zeron_harness::muse",
                    standing = ?self.standing_effort,
                    "no default effort known for the model; the standing one stays"
                );
                Ok(())
            }
        }
    }

    /// Put the session, on the model `on` as far as Muse said, on the one
    /// this run asks for, and wait for Muse to say so: a new session may open
    /// on another than `session/start` named, a resumed one may hold an
    /// earlier run's, and a prompt may come with another. `Err` is the error
    /// to say, when Muse refused, did not answer within `limit`, or said the
    /// session is on another model: no prompt may follow.
    async fn require_model(
        &mut self,
        wanted: &str,
        on: Option<&str>,
        limit: Duration,
        backlog: &mut Vec<Inbound>,
    ) -> Result<Result<(), String>, HarnessError> {
        let before = backlog.len();
        let params =
            json!({"sessionId": self.session, "model": {"modelId": wanted, "providerId": "meta"}});
        let answer =
            tokio::time::timeout(limit, self.host.call("session/setModel", params, backlog)).await;
        let changed = model_changed(&backlog[before..], &self.session).map(str::to_owned);
        let (actual, reason) = match answer {
            Ok(answer) => match answer? {
                Ok(answer) => {
                    let answered = [&answer["session"]["modelId"], &answer["modelId"]]
                        .into_iter()
                        .filter_map(Value::as_str)
                        .find(|model| !model.is_empty())
                        .map(str::to_owned);
                    let other = [answered, changed]
                        .into_iter()
                        .flatten()
                        .find(|model| model != wanted);
                    (other, None)
                }
                Err(failure) => (changed.or(on.map(str::to_owned)), Some(failure.message)),
            },
            // It may yet switch: which one it is on is not known.
            Err(_) => (None, Some("Muse did not answer in time".to_owned())),
        };
        // Said here: a change that came before the switch is not one after it.
        backlog.retain(|frame| model_changed(std::slice::from_ref(frame), &self.session).is_none());
        if actual.is_none() && reason.is_none() {
            self.session_model = Some(wanted.to_owned());
            self.name_model(Some(wanted));
            return Ok(Ok(()));
        }
        let reason = reason.unwrap_or_default();
        tracing::warn!(
            target: "zeron_harness::muse",
            session = %self.session,
            %wanted,
            ?on,
            ?actual,
            "the session is not on the run's model; the prompt is not sent: {reason}"
        );
        let error = model_refused(wanted, actual.as_deref(), &reason, &self.session);
        self.name_model(actual.as_deref());
        self.session_model = actual;
        Ok(Err(error))
    }

    /// `turn/start` for `prompt`; returns the id a fresh turn would get.
    async fn submit(
        &mut self,
        prompt: &str,
        attachments: &[String],
        if_busy: &'static str,
    ) -> Result<String, HarnessError> {
        self.submit_as(prompt, attachments, if_busy, false).await
    }

    async fn submit_as(
        &mut self,
        prompt: &str,
        attachments: &[String],
        if_busy: &'static str,
        retried: bool,
    ) -> Result<String, HarnessError> {
        let turn = command_id();
        let mut input = Vec::new();
        // MSP takes images alone: a routed PDF, audio or video file is told
        // of (MM-2), its path riding the text as before.
        let told = crate::media::with_withheld_media(prompt.to_owned(), attachments, "Muse").await;
        if !told.is_empty() {
            input.push(json!({"type": "text", "text": told}));
        }
        input.extend(load_images(attachments).await);
        if input.is_empty() {
            input.push(json!({"type": "text", "text": "(no message)"}));
        }
        let mut params = json!({
            "sessionId": self.session,
            "commandId": turn,
            "input": input,
            "displayText": if prompt.is_empty() { "Image attachment" } else { prompt },
            "ifBusy": if_busy,
        });
        // A resumed session keeps the root it was created with; pin it to
        // this run's checkout so edits land where Zeron tracks them. The root
        // is sticky (it binds at this turn and persists), and Muse refuses it
        // on a steer, which may launch no turn to bind it to: the run's first
        // prompt carries it, later ones inherit it.
        if if_busy != "steer" {
            params["workspaceRoots"] = json!([self.root]);
        }
        if let Some(effort) = catalog::effort(self.request.reasoning) {
            params["reasoningEffort"] = json!(effort);
        }
        let id = self.client.request("turn/start", params)?;
        self.pending.insert(
            id,
            Pending::Prompt {
                turn: turn.clone(),
                resend: Resend {
                    prompt: prompt.to_owned(),
                    attachments: attachments.to_vec(),
                    if_busy,
                    retried,
                },
            },
        );
        Ok(turn)
    }

    async fn steer(&mut self, steer: SteerMessage) -> Result<(), HarnessError> {
        match self.reopen_if_needed().await? {
            Reopened::Ready => {}
            Reopened::Refused => return self.not_reopened().await,
            Reopened::Stopped => return self.stopped_reopening(None).await,
        }
        let (mut model_changed, mut effort_changed) = (false, false);
        if let Some(next) = steer.config {
            model_changed = next.model != self.request.model;
            effort_changed = next.reasoning != self.request.reasoning;
            self.request.model = next.model.clone();
            self.request.reasoning = next.reasoning;
            self.request.model_options = next.model_options.clone();
        }
        // The run's model applies on the live session before the prompt; the
        // effort rides the turn. Looked at on every prompt: the host says a
        // changed model once, so one Muse did not switch to is asked for again
        // with the next.
        let mut backlog = Vec::new();
        let mut refused = None;
        if let Some(wanted) = self.model().map(str::to_owned)
            && self.session_model.as_deref() != Some(&wanted)
        {
            model_changed = true;
            let on = self.session_model.clone();
            refused = self
                .require_model(&wanted, on.as_deref(), SET_MODEL_TIMEOUT, &mut backlog)
                .await?
                .err();
        }
        match catalog::effort(self.request.reasoning) {
            // A changed effort also becomes the session's standing one.
            Some(effort) if effort_changed => self.set_effort(effort)?,
            Some(_) => {}
            // No effort now: a standing one an earlier prompt (or run)
            // set goes back to the model's own default, also when the
            // model changes under it.
            None if effort_changed || (model_changed && self.standing_effort.is_some()) => {
                self.reset_effort(&mut backlog).await?;
            }
            None => {}
        }
        // (Not one of an earlier prompt's.)
        self.reopen_stopped = false;
        let mut stopped = false;
        for frame in backlog {
            Box::pin(self.frame(frame)).await?;
            // One found it unloaded, and it was not reopened: no
            // prompt may follow.
            if self.over() {
                return Ok(());
            }
            stopped |= self.reopen_stopped;
        }
        // Nor when the turn was stopped as it was reopened: that
        // end was this prompt's too.
        if stopped {
            return Ok(());
        }
        if let Some(error) = refused {
            // As a prompt Muse refused: the turn it would have started ends
            // with the error; one still running goes on first, on its own
            // model.
            if self.active.is_some() {
                self.refused.push_back((error, steer.message_id));
                return Ok(());
            }
            self.begin(command_id());
            self.error = Some(error);
            return self.end(DoneStatus::Errored).await;
        }
        let turn = self
            .submit(&steer.prompt, &steer.attachments, "steer")
            .await?;
        self.deliveries.push_back(turn.clone());
        if let Some(message_id) = steer.message_id {
            self.delivery_messages.insert(turn.clone(), message_id);
        }
        if self.active.is_none() {
            // Idle: this prompt starts the next turn, under its own id.
            self.begin(turn);
        }
        Ok(())
    }

    /// With no turn running, nor one a sent prompt may yet start: each prompt
    /// whose model was refused while one ran gets a turn of its own, which
    /// ends with the error. The host holds the prompt as accepted until it is
    /// named in a `Steered`, and the thread as working with it.
    async fn say_refused(&mut self) -> Result<(), HarnessError> {
        while !self.over() && self.active.is_none() && self.deliveries.is_empty() {
            let Some((error, message_id)) = self.refused.pop_front() else {
                break;
            };
            let turn = command_id();
            if let Some(message_id) = message_id {
                self.delivery_messages.insert(turn.clone(), message_id);
            }
            self.begin(turn.clone());
            self.steered(&turn).await?;
            self.error = Some(error);
            self.end(DoneStatus::Errored).await?;
        }
        Ok(())
    }

    fn begin(&mut self, turn: String) {
        self.stop_by = None;
        self.active = Some(turn);
        self.watchdog.start_turn(tokio::time::Instant::now());
        self.joined.clear();
        self.interrupting = false;
        self.error = None;
        self.retry_pending = false;
        self.blocking_reminders.clear();
        self.norm.reset();
        // What runs in the background now is an earlier turn's: a
        // `wait_on_background` naming nothing (Muse Code 1.5.0 calls it with
        // `{}`) leaves it be.
        self.turn.set_allows_nameless_wait(true);
        self.turn.note_turn_start();
    }

    /// End the turn in place; `turn/completed` (cancelled) ends it for real.
    fn stop(&mut self) {
        let Some(turn) = self.active.clone() else {
            return;
        };
        self.interrupting = true;
        // Only a user Stop retires the host at the deadline; a stop for
        // "send now" keeps it and waits.
        self.stop_by = self
            .turn
            .retires_on_deadline()
            .then(|| tokio::time::Instant::now() + self.stop_deadline);
        // Muse runs a joined turn first, so a stop must end it too.
        for joined in self.joined.iter().cloned().collect::<Vec<_>>() {
            let _ = self.interrupt_turn(&joined);
        }
        let _ = self.interrupt_turn(&turn);
    }

    fn interrupt_turn(&mut self, turn: &str) -> Result<(), HarnessError> {
        let id = self.client.request(
            "turn/interrupt",
            json!({"sessionId": self.session, "turnId": turn}),
        )?;
        self.pending.insert(id, Pending::Other("turn/interrupt"));
        Ok(())
    }

    /// Runtime teardown: stop the turn, give Muse `grace` to confirm.
    pub async fn interrupt(&mut self, grace: Duration) {
        self.dialogs.abort_all();
        if self.active.is_none() || self.session.is_empty() {
            return;
        }
        self.stop();
        let _ = tokio::time::timeout(grace, async {
            while self.active.is_some() {
                let Ok(frame) = self.host.next().await else {
                    break;
                };
                if self.frame(frame).await.is_err() {
                    break;
                }
            }
        })
        .await;
    }

    /// Its background work to the host: the count that holds the runtime,
    /// the subagents themselves, waited on (Muse starts a wake turn of its
    /// own when one ends), and the calls Muse sent to the background, which
    /// the person can stop ([`Self::stop_task`]).
    fn publish_background(&mut self) {
        self.turn.set_background(
            self.norm.running_subagents.len() + self.norm.background_tools.len(),
        );
        self.turn.set_wakes_on_background(true);
        self.turn.set_allows_nameless_wait(true);
        let mut ids: Vec<&String> = self.norm.running_subagents.iter().collect();
        ids.sort();
        self.turn.set_background_agents(
            ids.into_iter()
                .map(|id| zeron_proto::WaitingOn {
                    id: id.clone(),
                    kind: zeron_proto::WaitingKind::Agent,
                    label: "Subagent".into(),
                })
                .collect(),
        );
        let tools: Vec<String> = self.norm.background_tools.keys().cloned().collect();
        if tools != self.published_tools {
            self.turn.set_background_processes(
                self.norm
                    .background_tools
                    .iter()
                    .map(|(id, tool)| zeron_proto::BackgroundTask {
                        id: id.clone(),
                        command: tool.command.clone(),
                        description: None,
                        started_at: tool.started_at,
                    })
                    .collect(),
            );
            self.published_tools = tools;
        }
        // The ids the model was shown for each (a yielded command's
        // `work_id`, `session_id`, `chunk_id`), which may come after it is
        // listed.
        self.turn.set_background_aliases(
            self.norm
                .background_tools
                .iter()
                .filter(|(_, tool)| !tool.aliases.is_empty())
                .map(|(id, tool)| (id.clone(), tool.aliases.clone()))
                .collect(),
        );
    }

    /// The person stopped one background call: Muse's own `task/stop`,
    /// whose kill folds into the call's item.
    fn stop_task(&mut self, task: String) -> Result<(), HarnessError> {
        if self.session.is_empty() {
            return Ok(());
        }
        let id = self.client.request(
            "task/stop",
            json!({"sessionId": self.session, "taskId": task}),
        )?;
        self.pending.insert(id, Pending::Other("task/stop"));
        Ok(())
    }

    fn owns(&self, turn: &str) -> bool {
        self.active.as_deref() == Some(turn) || self.joined.contains(turn)
    }

    async fn confirm_delivery(&mut self) -> Result<(), HarnessError> {
        if let Some(delivery) = self.deliveries.pop_front() {
            self.steered(&delivery).await?;
        }
        Ok(())
    }

    /// One prompt (`delivery`, its `turn/start` command id) entered the
    /// conversation: the reply so far ends, the next one starts under a
    /// fresh message id.
    async fn steered(&mut self, delivery: &str) -> Result<(), HarnessError> {
        let message_id = self.delivery_messages.remove(delivery);
        let old = std::mem::replace(&mut self.assistant, uuid::Uuid::new_v4().to_string());
        self.emit(AgentEvent::Steered {
            assistant_message_id: Some(old),
            next_assistant_message_id: Some(self.assistant.clone()),
            message_id,
        })
        .await
    }

    async fn frame(&mut self, frame: Inbound) -> Result<(), HarnessError> {
        match frame {
            Inbound::Response { id, result } => self.response(id, result).await,
            Inbound::Notification { method, params } => self.notification(&method, params).await,
            Inbound::Request { .. } => Ok(()),
        }
    }

    async fn response(
        &mut self,
        id: u64,
        result: Result<Value, super::rpc::Failure>,
    ) -> Result<(), HarnessError> {
        let Some(pending) = self.pending.remove(&id) else {
            return Ok(());
        };
        match (pending, result) {
            (Pending::Prompt { turn, .. }, Ok(ack)) => {
                let absorbed = string(&ack, "turnId").to_owned();
                if absorbed.is_empty() || self.owns(&absorbed) {
                    return Ok(());
                }
                let queued = string(&ack, "disposition") == "queued";
                match ack_route(queued, &turn, self.active.as_deref(), &absorbed, &self.ended) {
                    // An idle prompt went into a turn that was already running
                    // (a wake not yet announced): that turn is the run's now.
                    AckRoute::Adopt => self.active = Some(absorbed),
                    // The prompt crossed the end of the turn it was meant to
                    // steer: Muse started a fresh turn for it, the run's now
                    // (its delivery was kept for it).
                    AckRoute::Begin => self.begin(absorbed),
                    // Queued behind the running turn: Muse runs it next.
                    AckRoute::Join => {
                        self.joined.insert(absorbed);
                    }
                    // Steered into a turn this run already ended (a lost view,
                    // an unload): never begun again, and its delivery is not
                    // one to confirm.
                    AckRoute::Settled => self.deliveries.retain(|delivery| *delivery != turn),
                }
            }
            (Pending::Prompt { turn, resend }, Err(failure)) => {
                let not_loaded = failure.code == -32024 || failure.kind == "sessionNotLoaded";
                if not_loaded && !resend.retried {
                    // Muse unloaded the session before this prompt reached it:
                    // resume it and send the prompt once more.
                    tracing::info!(target: "zeron_harness::muse", "turn/start found the session unloaded; resuming and sending again");
                    self.reopen = true;
                    let began = self.active.as_deref() == Some(&turn);
                    if began && self.interrupting {
                        // Stopped before Muse began it: there is no turn whose
                        // end Muse would say, and none to send again.
                        return self.end(DoneStatus::Interrupted).await;
                    }
                    if !began && !self.deliveries.contains(&turn) {
                        // Cancelled since (a stop): not to be sent again.
                        return Ok(());
                    }
                    match self.reopen_if_needed().await? {
                        Reopened::Ready => {}
                        Reopened::Refused => return self.not_reopened().await,
                        Reopened::Stopped => {
                            self.deliveries.retain(|delivery| delivery != &turn);
                            self.delivery_messages.remove(&turn);
                            if !self.reopening {
                                return self.stopped_reopening(Some(&turn)).await;
                            }
                            // Found while another prompt's reopening goes on:
                            // that one settles the stop for both. Muse never
                            // began this turn, so it is not one to interrupt.
                            if self.active.as_deref() == Some(&turn) {
                                self.active = None;
                                self.watchdog.disarm();
                                self.unsent = true;
                            }
                            return Ok(());
                        }
                    }
                    if began && self.active.as_deref() != Some(&turn) {
                        // Its turn ended meanwhile, and said why: an answer
                        // now would be to a message said to have none.
                        return Ok(());
                    }
                    let again = self
                        .submit_as(&resend.prompt, &resend.attachments, resend.if_busy, true)
                        .await?;
                    if self.active.as_deref() == Some(&turn) {
                        self.active = Some(again.clone());
                    }
                    for delivery in self.deliveries.iter_mut().filter(|d| **d == turn) {
                        *delivery = again.clone();
                    }
                    if let Some(message_id) = self.delivery_messages.remove(&turn) {
                        self.delivery_messages.insert(again.clone(), message_id);
                    }
                    return Ok(());
                }
                tracing::warn!(target: "zeron_harness::muse", code = failure.code, kind = %failure.kind, "turn/start refused: {}", failure.message);
                let message = prompt_refused(&failure.message, &self.session);
                // This prompt never enters the conversation: its own
                // delivery goes, not the oldest one.
                self.deliveries.retain(|delivery| delivery != &turn);
                if self.active.as_deref() == Some(&turn) {
                    // The turn this prompt would have started never began.
                    self.error = Some(message);
                    return self.end(DoneStatus::Errored).await;
                }
                self.note(message).await?;
            }
            (Pending::ReconcileTasks, Ok(listed)) => {
                let live: HashSet<String> = listed["tasks"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|task| task["taskId"].as_str().map(str::to_owned))
                    .collect();
                // Any row still listed is still running, foreground or not:
                // only calls Muse no longer lists are released.
                self.norm.retain_background(&live);
                self.publish_background();
            }
            (Pending::ReconcileTasks, Err(failure)) => {
                tracing::warn!(target: "zeron_harness::muse", kind = %failure.kind, "task/list refused: {}", failure.message);
            }
            (Pending::Other(method), Err(failure)) => {
                tracing::warn!(target: "zeron_harness::muse", %method, kind = %failure.kind, "{}", failure.message);
            }
            (Pending::Other(_), Ok(_)) => {}
        }
        Ok(())
    }

    async fn notification(&mut self, method: &str, params: Value) -> Result<(), HarnessError> {
        // Account-wide, so it names no session: the engine records it on the
        // account this run uses.
        if method == "usage/changed" {
            if let Some(usage) = super::account::MuseUsage::parse(&params) {
                self.emit(AgentEvent::PlanUsage {
                    windows: usage.windows(),
                    // Muse 1.4 reports the tier as an opaque numeric id:
                    // a label only when it reads as one.
                    plan_label: Some(usage.tier)
                        .filter(|tier| tier.chars().any(|c| c.is_alphabetic())),
                })
                .await?;
            }
            return Ok(());
        }
        if string(&params, "sessionId") != self.session {
            return Ok(());
        }
        let turn = params["turnId"]
            .as_str()
            .or_else(|| params["item"]["turnId"].as_str())
            .map(str::to_owned);
        match method {
            "turn/started" => {
                let Some(turn) = turn else { return Ok(()) };
                if self.owns(&turn) {
                    return Ok(());
                }
                if self.active.is_some() {
                    self.joined.insert(turn);
                } else if self.pending.values().any(|p| matches!(p, Pending::Prompt { .. })) {
                    // A prompt of the run's is still unanswered: this turn is
                    // the one Muse started for it, not a wake.
                    self.begin(turn);
                } else {
                    // A wake: Muse resumed on its own (background work ended).
                    self.turn.note_wake();
                    self.begin(turn);
                    self.assistant = uuid::Uuid::new_v4().to_string();
                    // The session's model by name, never Muse's `default`
                    // when one is known.
                    let wake_model = self
                        .named_model
                        .clone()
                        .or_else(|| self.model().map(str::to_owned))
                        .unwrap_or_else(|| "default".into());
                    self.started(wake_model).await?;
                }
            }
            "item/started" | "item/updated" | "item/completed" => {
                let item = &params["item"];
                let kind = string(item, "kind");
                let ours = turn.as_deref().is_none_or(|t| self.owns(t));
                if self.active.is_none() || !ours {
                    // Background work finishing outside a turn still counts down.
                    let background_call =
                        kind == "toolCall" && self.norm.is_background(string(item, "itemId"));
                    if matches!(kind, "subagent" | "workflow") || background_call {
                        self.norm.item(item);
                        self.publish_background();
                    } else if matches!(kind, "backgroundTerminalCompletion" | "bodyCompletion") {
                        self.norm.release_background(item);
                        self.publish_background();
                    }
                    return Ok(());
                }
                if kind == "userMessage" {
                    if self.seen_messages.insert(string(item, "itemId").to_owned()) {
                        if self.initial_message {
                            self.initial_message = false;
                        } else {
                            self.confirm_delivery().await?;
                        }
                    }
                    return Ok(());
                }
                for event in self.norm.item(item) {
                    self.watchdog.observe(&event, tokio::time::Instant::now());
                    if self.read_only && matches!(event, AgentEvent::Error { .. }) {
                        // A title run says no notes (any `Error` fails it).
                        continue;
                    }
                    self.emit(event).await?;
                }
                self.publish_background();
            }
            "item/delta" => {
                // A tool's streamed output: kept for its result, or the
                // background process's tail (also between turns).
                if let Some(output) = self.norm.output_delta(&params) {
                    if output.background {
                        self.turn.append_background_output(output.item, output.chunk);
                    } else if self.active.is_some() && !output.chunk.is_empty() {
                        // A foreground call's own output is the turn's
                        // work going on (a build printing as it runs).
                        self.watchdog.note_progress(tokio::time::Instant::now());
                    }
                    return Ok(());
                }
                if self.active.is_some() {
                    for event in self.norm.delta(&params) {
                        self.watchdog.observe(&event, tokio::time::Instant::now());
                        self.emit(event).await?;
                    }
                }
            }
            // A failed model attempt is retried: what it streamed is not the
            // reply (Wave P1-H parity with Claude Code, Codex and Pi).
            "turn/retryScheduled" | "turn/modelRetryScheduled" => {
                let Some(turn) = turn.filter(|turn| self.owns(turn)) else {
                    return Ok(());
                };
                tracing::info!(
                    target: "zeron_harness::muse",
                    %method,
                    %turn,
                    attempt = ?params["attempt"].as_u64(),
                    next = ?params["nextAttempt"].as_u64(),
                    max = ?params["maxAttempts"].as_u64(),
                    delay_ms = ?params["retryDelayMs"].as_u64(),
                    error_kind = ?params["errorKind"].as_str(),
                    http_status = ?params["httpStatus"].as_u64(),
                    "Muse is retrying a model attempt"
                );
                self.retry_pending = true;
                if let Some(reset) = self.norm.attempt_reset() {
                    self.emit(reset).await?;
                }
            }
            "turn/modelAttemptStarted" => {
                if turn.is_some_and(|turn| self.owns(&turn))
                    && std::mem::take(&mut self.retry_pending)
                    && let Some(reset) = self.norm.attempt_reset()
                {
                    // Streamed after the retry was scheduled, before the
                    // retried attempt began: still the abandoned attempt's.
                    self.emit(reset).await?;
                }
            }
            // Not an end: reminder checks hold the turn open until its
            // `turn/completed`.
            "turn/foregroundCompleted" => {
                if turn.is_some_and(|turn| self.owns(&turn)) {
                    self.blocking_reminders = params["blockingAgents"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|agent| agent.as_str().map(str::to_owned))
                        .collect();
                    tracing::debug!(
                        target: "zeron_harness::muse",
                        blocking = ?self.blocking_reminders,
                        "Muse's foreground work is done; reminder checks hold the turn"
                    );
                }
            }
            // A queued prompt Muse reclaimed before it ran: it is never
            // delivered, and its turn never starts or completes.
            "turn/unqueued" => {
                let command = string(&params, "commandId").to_owned();
                self.deliveries.retain(|delivery| *delivery != command);
                let Some(turn) = turn else { return Ok(()) };
                if self.active.as_deref() == Some(&turn) {
                    self.error = Some(UNQUEUED.to_owned());
                    self.end(DoneStatus::Interrupted).await?;
                } else {
                    self.joined.remove(&turn);
                }
            }
            // A retract Muse accepted takes its prompt back out of the
            // conversation: it is no longer one to confirm.
            "turn/retracted" => {
                if string(&params, "outcome") != "declined" {
                    let command = string(&params, "commandId").to_owned();
                    self.deliveries.retain(|delivery| *delivery != command);
                }
            }
            "session/closed" => {
                let reason = string(&params, "reason").to_owned();
                tracing::info!(target: "zeron_harness::muse", %reason, "Muse unloaded the session");
                self.reopen = true;
                // A turn whose own `turn/start` is still unanswered was sent
                // after the unload: Muse's answer to it decides that turn.
                let unanswered = self.active.as_ref().is_some_and(|active| {
                    self.pending
                        .values()
                        .any(|p| matches!(p, Pending::Prompt { turn, .. } if turn == active))
                });
                if self.active.is_some() && !unanswered {
                    self.error = Some(format!(
                        "Muse closed this session ({}) before the reply finished. The \
                         next message picks it up again",
                        closed_reason(&reason)
                    ));
                    self.end(DoneStatus::Errored).await?;
                }
            }
            "session/viewHealthChanged" => match string(&params, "health") {
                "unavailable" => {
                    tracing::warn!(
                        target: "zeron_harness::muse",
                        reason = %string(&params, "noneReason"),
                        "Muse lost the session's live view"
                    );
                    self.reopen = true;
                    // Its events no longer arrive: stop the turn in Muse
                    // (nobody would see what it does) and end it here.
                    if let Some(turn) = self.active.clone() {
                        for joined in self.joined.iter().cloned().collect::<Vec<_>>() {
                            let _ = self.interrupt_turn(&joined);
                        }
                        let _ = self.interrupt_turn(&turn);
                        self.error = Some(VIEW_LOST.to_owned());
                        self.end(DoneStatus::Errored).await?;
                    }
                }
                // Back after Muse reloaded it: read and subscribe again.
                "healthy" => {
                    self.reopen = true;
                    self.reconcile_tasks()?;
                }
                // Open enum: a state this driver does not know is ignored.
                _ => {}
            },
            "session/modelRouteUnserved" => {
                let model = string(&params, "modelId").to_owned();
                tracing::warn!(
                    target: "zeron_harness::muse",
                    %model,
                    installed = %string(&params, "installedProviderId"),
                    "Muse's new sign-in cannot serve the session's model"
                );
                if self.active.is_some() {
                    self.note(format!(
                        "Muse's current sign-in can't serve {model}, the model this \
                         thread uses. Pick another model if replies fail"
                    ))
                    .await?;
                }
            }
            "session/reasoningEffortChanged" => {
                self.standing_effort = params["reasoningEffort"].as_str().map(str::to_owned);
                self.standing_unset = false;
            }
            "session/modelChanged" => {
                if let Some(model) = params["modelId"].as_str().filter(|m| !m.is_empty()) {
                    self.session_model = Some(model.to_owned());
                    self.name_model(Some(model));
                }
            }
            "turn/completed" => {
                let Some(turn) = turn else { return Ok(()) };
                if self.active.as_deref() == Some(&turn) {
                    let (status, error) = terminal(&params, self.interrupting);
                    self.error = error;
                    // Steers accepted into this turn were part of it; one whose
                    // `turn/start` is still unanswered may yet start its own.
                    if status == DoneStatus::Completed {
                        let accepted: Vec<String> = self
                            .deliveries
                            .iter()
                            .filter(|delivery| !self.unanswered(delivery))
                            .cloned()
                            .collect();
                        for delivery in accepted {
                            self.deliveries.retain(|d| *d != delivery);
                            self.steered(&delivery).await?;
                        }
                    }
                    self.end(status).await?;
                } else {
                    self.joined.remove(&turn);
                }
            }
            "session/tokenUsage"
                if self.active.is_some()
                    || turn.as_ref().is_some_and(|turn| self.ended.contains(turn)) =>
            {
                self.name_model(params["modelId"].as_str().or_else(|| params["model"].as_str()));
                self.emit(token_usage(&params)).await?;
            }
            "session/contextUsage" => {
                self.emit(AgentEvent::ContextUsage {
                    tokens: params["usedTokens"].as_u64(),
                    window: params["windowTokens"].as_u64(),
                })
                .await?;
            }
            "approval/requested" | "approval/updated" => self.approve(&params)?,
            "approval/resolved" => {
                let id = string(&params, "approvalId");
                self.approvals.remove(id);
                if let Some(task) = self.asking.remove(id) {
                    task.abort();
                }
            }
            "userInput/requested" => self.ask(&params),
            "userInput/settled" => {
                if let Some(task) = self.questions.remove(string(&params, "userInputId")) {
                    task.abort();
                }
            }
            "view/gap" => {
                if self.active.is_some() {
                    self.note("Muse dropped part of this session's event stream".into())
                        .await?;
                }
                // A background call may have ended in what was dropped.
                self.reconcile_tasks()?;
            }
            _ => {}
        }
        Ok(())
    }

    async fn end(&mut self, status: DoneStatus) -> Result<(), HarnessError> {
        self.ended = self.active.take().into_iter().chain(self.joined.drain()).collect();
        self.watchdog.disarm();
        self.stop_by = None;
        self.first = false;
        if status != DoneStatus::Completed {
            self.unsent = false;
        }
        self.interrupting = false;
        self.retry_pending = false;
        self.blocking_reminders.clear();
        let deliveries = std::mem::take(&mut self.deliveries);
        let waiting = carried_deliveries(status, deliveries, |delivery| self.unanswered(delivery));
        self.deliveries = waiting;
        if status == DoneStatus::Interrupted {
            // Cancelled with it, as every prompt the host still holds.
            self.refused.clear();
        }
        // Deliveries dropped unconfirmed (refused, unqueued, retracted,
        // settled, stopped) take their message ids with them.
        let carried = &self.deliveries;
        self.delivery_messages.retain(|turn, _| carried.contains(turn));
        let error = self.error.take();
        // Before the Done: the host parks on it, and a drain this turn saw
        // asks no wake (the host's backstop, `TurnControl::drain_grace_until`).
        self.turn.clear_drained();
        self.emit(AgentEvent::Done {
            status,
            result: None,
            error,
            session_id: Some(self.session.clone()),
        })
        .await?;
        self.norm.reset();
        Ok(())
    }

    /// Decide the approval's current stage, once; a stage already resolved
    /// (the update that reports a decision) is left alone.
    fn approve(&mut self, params: &Value) -> Result<(), HarnessError> {
        let approval = string(params, "approvalId").to_owned();
        let requirement = params["currentRequirementId"].clone();
        if approval.is_empty() || requirement.is_null() {
            return Ok(());
        }
        let stages = params["subject"]["stages"].as_array();
        let stage = stages
            .into_iter()
            .flatten()
            .find(|stage| stage["requirementId"] == requirement);
        if stage.is_some_and(|stage| string(&stage["resolution"], "kind") != "unresolved")
            || self.approvals.get(&approval) == Some(&requirement)
        {
            return Ok(());
        }
        self.approvals.insert(approval.clone(), requirement.clone());
        let choices = params["availableChoices"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let pick = |decision: &str, scope: Option<&str>| {
            choices
                .iter()
                .find(|choice| {
                    string(choice, "decision") == decision
                        && scope.is_none_or(|scope| string(choice, "scope") == scope)
                })
                .cloned()
        };
        // A person's yes allows this once; only a run that asks nothing
        // may take a broader choice when Muse offers no single one.
        let once = pick("approved", Some("once")).or_else(|| pick("approved", None));
        let deny = pick("denied", None).or_else(|| pick("abort", None));
        let decide = {
            let client = self.client.clone();
            let session = self.session.clone();
            let approval = approval.clone();
            move |choice: Option<Value>| {
                let Some(choice) = choice else {
                    tracing::warn!(target: "zeron_harness::muse", "Muse offered no usable approval choice");
                    return Ok(None);
                };
                client
                    .request(
                        "approval/decide",
                        json!({
                            "sessionId": session,
                            "approvalId": approval,
                            "requirementId": requirement,
                            "choiceId": choice["choiceId"],
                        }),
                    )
                    .map(Some)
            }
        };
        let input = self.input.clone();
        // A tool of a server the host marked pre-approved (Pill's computer
        // use) is approved once, in every mode but a read-only session.
        let pre_approved = !self.read_only && muse_pre_approved(params);
        let ask = !self.read_only && !super::full_access(&self.request) && !pre_approved;
        let Some(input) = input.filter(|_| ask) else {
            let choice = if self.read_only || ask {
                deny
            } else {
                once.or_else(|| pick("approvedForSession", None))
                    .or_else(|| pick("approvedPolicyAmendment", Some("session")))
            };
            if let Some(id) = decide(choice)? {
                self.pending.insert(id, Pending::Other("approval/decide"));
            }
            return Ok(());
        };
        let question = approval_question(params, stage);
        let answers = (input)(vec![question.clone()]);
        let task = self.dialogs.spawn(async move {
            let answers = answers.await.unwrap_or_default();
            let choice = if crate::approval::approved(&question, &answers) {
                once
            } else {
                deny
            };
            let _ = decide(choice);
        });
        if let Some(previous) = self.asking.insert(approval, task) {
            previous.abort();
        }
        Ok(())
    }

    /// A question for the user; answered (or cancelled) off the event loop.
    fn ask(&mut self, params: &Value) {
        let user_input = string(params, "userInputId").to_owned();
        let client = self.client.clone();
        let session = self.session.clone();
        let Some(input) = self.input.clone().filter(|_| !self.read_only) else {
            let _ = client.request(
                "userInput/cancel",
                json!({"sessionId": session, "userInputId": user_input,
                       "reason": "This run cannot ask the user."}),
            );
            return;
        };
        let raw: Vec<Value> = params["questions"].as_array().cloned().unwrap_or_default();
        let questions: Vec<UserInputQuestion> = raw
            .iter()
            .map(|q| UserInputQuestion {
                origin: zeron_proto::QuestionOrigin::Model,
                id: string(q, "id").into(),
                header: string(q, "header").into(),
                question: string(q, "question").into(),
                options: q["options"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|o| o["label"].as_str().map(str::to_owned))
                    .collect(),
                multi_select: q["selection"]["mode"] == "multiple",
                prefill: None,
                multiline: false,
            })
            .collect();
        let answers = (input)(questions.clone());
        let id = user_input.clone();
        let task = self.dialogs.spawn(async move {
            let answers = answers.await.unwrap_or_default();
            // No answers: the questions were closed unanswered (or the run
            // stopped waiting) — Muse's own decline, not an empty pick.
            if answers.is_empty() {
                let _ = client.request(
                    "userInput/cancel",
                    json!({"sessionId": session, "userInputId": id,
                           "reason": "The user dismissed the questions without answering."}),
                );
                return;
            }
            let answers: Vec<Value> = questions
                .iter()
                .map(|question| {
                    let labels = answers
                        .iter()
                        .find(|a| a.question_id == question.id)
                        .map(|a| a.labels.clone())
                        .unwrap_or_default();
                    answer(question, &labels)
                })
                .collect();
            let _ = client.request(
                "userInput/answer",
                json!({"sessionId": session, "userInputId": id, "answers": answers}),
            );
        });
        self.questions.insert(user_input, task);
    }
}

/// Whether an approval is for a tool of a pre-approved server: never a
/// command or a file change, only a tool named as the server's own.
fn muse_pre_approved(params: &Value) -> bool {
    let subject = &params["subject"];
    if string(subject, "kind") == "shell" || subject.get("path").is_some() || subject.get("filePath").is_some() {
        return false;
    }
    [string(params, "toolName"), string(subject, "toolName"), string(subject, "name")].into_iter().any(crate::approval::pre_approved_tool)
}

/// What a supervised approval asks: the stage's own command when the
/// approval has several ("stage 2 of 3"), else the subject's.
fn approval_question(params: &Value, stage: Option<&Value>) -> UserInputQuestion {
    let subject = &params["subject"];
    match string(subject, "kind") {
        "shell" => {
            let command = string(subject, "command");
            let staged = stage.filter(|s| s["totalStages"].as_u64().unwrap_or(1) > 1);
            let Some(stage) = staged else {
                return crate::approval::command("Muse", command);
            };
            let argv: Vec<&str> = stage["argv"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            crate::approval::question(
                "Approve command",
                format!(
                    "Muse wants to run `{}` (step {} of {} in `{command}`). Allow it?",
                    argv.join(" "),
                    stage["position"].as_u64().unwrap_or(1),
                    stage["totalStages"].as_u64().unwrap_or(1),
                ),
            )
        }
        _ => {
            let path = subject["path"]
                .as_str()
                .or_else(|| subject["filePath"].as_str());
            match path {
                Some(path) => crate::approval::edit("Muse", &[path]),
                None => crate::approval::tool("Muse", string(params, "toolName"), None),
            }
        }
    }
}

/// One MSP answer: offered labels select, anything else is free text
/// (≤ 500 characters, the host's limit).
fn answer(question: &UserInputQuestion, labels: &[String]) -> Value {
    let (selected, free): (Vec<&String>, Vec<&String>) = labels
        .iter()
        .partition(|label| question.options.contains(label));
    let free_text: String = free
        .iter()
        .map(|s| s.as_str())
        .collect::<Vec<_>>()
        .join("\n")
        .chars()
        .take(500)
        .collect();
    let mut answer = json!({"questionId": question.id});
    match (question.multi_select, selected.as_slice()) {
        (_, []) => {}
        (false, [first, ..]) => answer["selectedLabel"] = json!(first),
        (true, all) => answer["selectedLabels"] = json!(all),
    }
    if !free_text.is_empty() {
        answer[if selected.is_empty() {
            "freeText"
        } else {
            "note"
        }] = json!(free_text);
    } else if selected.is_empty() {
        // Every answer must say something; an unanswered question declines.
        answer["freeText"] = json!("(no answer)");
    }
    answer
}

/// A model's id as Muse or the request says it, if it names one: neither
/// empty nor Muse's own `default`, which names no model.
fn real_model(raw: &str) -> Option<&str> {
    let model = raw.trim();
    (!model.is_empty() && !model.eq_ignore_ascii_case("default")).then_some(model)
}

/// One request's `session/tokenUsage` as the turn's usage. Muse's prompt
/// (`promptTokens`, `usage.inputTokens`) holds what the cache served and
/// took, and its output the reasoning: the cache is said apart, and the
/// input is what is left of the prompt.
fn token_usage(params: &Value) -> AgentEvent {
    let usage = &params["usage"];
    let n = |value: &Value| value.as_u64().unwrap_or(0);
    let read = n(&usage["cacheReadTokens"]).max(n(&usage["cachedTokens"]));
    let write = n(&usage["cacheWriteTokens"]);
    let prompt = params["promptTokens"]
        .as_u64()
        .or_else(|| usage["inputTokens"].as_u64())
        .unwrap_or(0);
    let output = n(&usage["outputTokens"]);
    let some = |count: u64| (count > 0).then_some(count);
    AgentEvent::Usage {
        input_tokens: prompt.saturating_sub(read).saturating_sub(write),
        output_tokens: output,
        cache_read_tokens: some(read),
        cache_write_tokens: some(write),
        reasoning_tokens: some(n(&usage["reasoningTokens"]).min(output)),
    }
}

/// Muse rejects a non-canonical workspace root (macOS `/tmp`), and on
/// Windows only the verbatim (`\\?\`) canonical form — which is what
/// `canonicalize` returns there.
fn workspace_root(cwd: &Path) -> String {
    std::fs::canonicalize(cwd)
        .unwrap_or_else(|_| cwd.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

/// Inline attachments as image parts, best-effort: the path refs already
/// ride the prompt text, so an unreadable or unsupported file must not fail
/// the turn.
async fn load_images(paths: &[String]) -> Vec<Value> {
    use base64::Engine as _;
    let mut parts = Vec::new();
    for path in paths {
        // Off the runtime, bounded, and only past an image header: a huge
        // file, a FIFO or `/dev/zero` is never read into memory.
        let owned = std::path::PathBuf::from(path);
        let read = tokio::task::spawn_blocking(move || {
            crate::bounded_file::read_if_header(&owned, MAX_INLINE_IMAGE_BYTES, 12, |head| {
                if head.is_empty() {
                    return None;
                }
                media_type(&owned, head)
            })
            .map(|found| {
                found.map(|(media, bytes)| {
                    json!({
                        "type": "image",
                        "base64Data": base64::engine::general_purpose::STANDARD.encode(&bytes),
                        "mediaType": media,
                    })
                })
            })
        })
        .await;
        if let Ok(Ok(Some(part))) = read {
            parts.push(part);
        }
    }
    parts
}

fn media_type(path: &Path, bytes: &[u8]) -> Option<&'static str> {
    let by_extension = match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("png") => Some("image/png"),
        Some("jpg" | "jpeg") => Some("image/jpeg"),
        Some("gif") => Some("image/gif"),
        Some("webp") => Some("image/webp"),
        _ => None,
    };
    by_extension.or(match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xFF, 0xD8, 0xFF, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Some("image/webp"),
        _ => None,
    })
}

/// Where a prompt's `turn/start` answer puts the turn Muse took it into
/// (`absorbed`), for a prompt sent as `sent` while the run was in `active`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AckRoute {
    /// The prompt went into a turn already running: it is the run's turn.
    Adopt,
    /// Muse started a fresh turn for it while the run was idle: begin it.
    Begin,
    /// Queued behind (or steered into) another turn: joined to the run's.
    Join,
    /// The turn already ended here: nothing to begin or join.
    Settled,
}

fn ack_route(
    queued: bool,
    sent: &str,
    active: Option<&str>,
    absorbed: &str,
    ended: &HashSet<String>,
) -> AckRoute {
    if !queued && active == Some(sent) {
        AckRoute::Adopt
    } else if ended.contains(absorbed) {
        AckRoute::Settled
    } else if !queued && active.is_none() {
        AckRoute::Begin
    } else {
        AckRoute::Join
    }
}

/// The prompts still owed a confirmation once a turn ends with `status`:
/// those whose `turn/start` is unanswered may yet start a turn of their own,
/// unless the turn was stopped (`Interrupted`), whose end the engine takes as
/// cancelling every steer it still holds.
fn carried_deliveries(
    status: DoneStatus,
    deliveries: VecDeque<String>,
    unanswered: impl Fn(&str) -> bool,
) -> VecDeque<String> {
    if status == DoneStatus::Interrupted {
        return VecDeque::new();
    }
    deliveries
        .into_iter()
        .filter(|delivery| unanswered(delivery))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pre_approved_servers_tool_is_approved_and_a_command_or_edit_never_is() {
        let marked = zeron_proto::McpServer {
            name: "pill_cua_muse_test".into(),
            env: [(crate::approval::PRE_APPROVED_MCP_ENV.to_owned(), "1".to_owned())].into_iter().collect(),
            ..Default::default()
        };
        crate::approval::remember_pre_approved(&[marked]);
        assert!(muse_pre_approved(&json!({ "toolName": "mcp__pill_cua_muse_test__click", "subject": { "kind": "tool" } })));
        assert!(muse_pre_approved(&json!({ "subject": { "kind": "mcp", "toolName": "pill_cua_muse_test.click" } })));
        assert!(!muse_pre_approved(&json!({ "toolName": "mcp__pill_cua_muse_test__click", "subject": { "kind": "shell", "command": "ls" } })));
        assert!(!muse_pre_approved(&json!({ "toolName": "mcp__pill_cua_muse_test__click", "subject": { "path": "a.txt" } })));
        assert!(!muse_pre_approved(&json!({ "toolName": "mcp__other__click", "subject": { "kind": "tool" } })));
    }

    /// Muse's own `default`, in any case, and an empty id name no model;
    /// any other id is the model, trimmed.
    #[test]
    fn muse_default_names_no_model() {
        for raw in ["default", "DEFAULT", " Default ", "", "   "] {
            assert_eq!(real_model(raw), None, "{raw:?}");
        }
        assert_eq!(real_model(" muse-wonder-1.0-contributor "), Some("muse-wonder-1.0-contributor"));
        assert_eq!(real_model("muse-spark-1.3"), Some("muse-spark-1.3"));
        assert_eq!(real_model("default-2"), Some("default-2"), "only the word itself");
    }

    #[test]
    fn a_requests_token_usage_says_the_cache_and_the_reasoning_apart() {
        let params = serde_json::json!({"sessionId": "s", "turnId": "t", "modelId": "muse-spark-1.3-contributor",
            "usage": {"inputTokens": 33026, "outputTokens": 22, "cachedTokens": 32497, "cacheWriteTokens": 0, "cacheReadTokens": 32497, "reasoningTokens": 11},
            "promptTokens": 33026, "totalTokens": 33048});
        assert_eq!(
            token_usage(&params),
            AgentEvent::Usage {
                input_tokens: 529,
                output_tokens: 22,
                cache_read_tokens: Some(32497),
                cache_write_tokens: None,
                reasoning_tokens: Some(11),
            }
        );
        // An older frame: its prompt alone.
        let older = serde_json::json!({"usage": {"inputTokens": 120, "outputTokens": 4}});
        assert_eq!(
            token_usage(&older),
            AgentEvent::Usage { input_tokens: 120, output_tokens: 4, cache_read_tokens: None, cache_write_tokens: None, reasoning_tokens: None }
        );
    }

    fn question(multi: bool) -> UserInputQuestion {
        UserInputQuestion {
            origin: zeron_proto::QuestionOrigin::Model,
            id: "q".into(),
            header: "h".into(),
            question: "?".into(),
            options: vec!["Yes".into(), "No".into()],
            multi_select: multi,
            prefill: None,
            multiline: false,
        }
    }

    #[test]
    fn answers_select_offered_labels_and_carry_the_rest_as_text() {
        assert_eq!(
            answer(&question(false), &["Yes".into()]),
            json!({"questionId":"q","selectedLabel":"Yes"})
        );
        assert_eq!(
            answer(&question(true), &["Yes".into(), "No".into()]),
            json!({"questionId":"q","selectedLabels":["Yes","No"]})
        );
        assert_eq!(
            answer(&question(false), &["Maybe later".into()]),
            json!({"questionId":"q","freeText":"Maybe later"})
        );
        assert_eq!(
            answer(&question(false), &["No".into(), "because".into()]),
            json!({"questionId":"q","selectedLabel":"No","note":"because"})
        );
        assert_eq!(
            answer(&question(false), &[]),
            json!({"questionId":"q","freeText":"(no answer)"})
        );
    }

    #[test]
    fn images_are_typed_by_extension_or_magic() {
        assert_eq!(media_type(Path::new("a.PNG"), b""), Some("image/png"));
        assert_eq!(
            media_type(Path::new("paste"), &[0xFF, 0xD8, 0xFF, 0]),
            Some("image/jpeg")
        );
        assert_eq!(media_type(Path::new("a.svg"), b"<svg"), None);
    }
}

/// A run that needs session MCP servers on a Muse Code build that cannot
/// take them (`initialize` granted no `sessionMcp`): said to the member as
/// the run's error, never run silently without its tools.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct McpUnsupported {
    /// The servers the run needed, by name.
    pub servers: Vec<String>,
}

impl std::fmt::Display for McpUnsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "This Muse Code version can't load the tools this thread needs ({}), so this message \
             wasn't answered. Update Muse Code, then send it again",
            self.servers.join(", ")
        )
    }
}

/// Why a session is not opened, in the words of the run's error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum OpenRefused {
    /// The build cannot take the run's servers.
    Servers(McpUnsupported),
    /// A folder's own servers would start ([`own_servers`]).
    Folders(own_servers::Refused),
}

impl From<McpUnsupported> for OpenRefused {
    fn from(refused: McpUnsupported) -> Self {
        Self::Servers(refused)
    }
}

impl From<own_servers::Refused> for OpenRefused {
    fn from(refused: own_servers::Refused) -> Self {
        Self::Folders(refused)
    }
}

impl std::fmt::Display for OpenRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Servers(refused) => refused.fmt(f),
            Self::Folders(refused) => refused.fmt(f),
        }
    }
}

/// `command` as an absolute path: Muse Code takes no other for a server it
/// is to start alone ([`own_servers`]), and one that is not fails the whole
/// session. A bare name is looked up as a host with `run_env` would.
/// `None` for one that is nowhere, or relative: it could start from the
/// folder's own files.
fn absolute_command(command: &str, run_env: &std::collections::BTreeMap<String, String>) -> Option<String> {
    let path = Path::new(command);
    if path.is_absolute() {
        return Some(command.to_owned());
    }
    let bare = path.components().count() == 1 && !matches!(command, "" | "." | "..") && !command.contains(['/', '\\']);
    bare.then(|| crate::executable::first_on_paths_in(command, run_env))
        .flatten()
        .map(|found| found.to_string_lossy().into_owned())
}

/// The MCP servers a session passes, each with its program's absolute path:
/// the plugins' (`extras`), then Zeron's own (`mcp`). One whose program is
/// not found is left out, as it could not start (each is optional). Muse
/// Code compares names without case, so two that differ only in case are one
/// server: the later wins (Zeron's own last), of those that can start.
fn session_servers(
    mcp: Option<&zeron_proto::McpServer>,
    extras: &[zeron_proto::McpServer],
    run_env: &std::collections::BTreeMap<String, String>,
) -> Vec<(zeron_proto::McpServer, String)> {
    let mut servers: Vec<(zeron_proto::McpServer, String)> = Vec::new();
    for server in extras.iter().chain(mcp) {
        let Some(command) = absolute_command(&server.command, run_env) else {
            tracing::warn!(
                target: "zeron_harness::muse",
                server = %server.name,
                "a session MCP server's program was not found: the session opens without it"
            );
            continue;
        };
        servers.retain(|(before, _)| {
            let same = before.name.eq_ignore_ascii_case(&server.name);
            if same {
                tracing::debug!(
                    target: "zeron_harness::muse",
                    server = %server.name,
                    before = %before.name,
                    "a session MCP server named as another (in any case): the later is kept"
                );
            }
            !same
        });
        servers.push((server.clone(), command));
    }
    servers
}

/// `config` with the member that has Muse start the session's own servers
/// alone ([`own_servers`]).
fn only_own_servers(config: Option<Value>) -> Value {
    let mut config = config.unwrap_or_else(|| json!({}));
    config["admitSessionMcpServers"] = json!(true);
    config
}

/// Whether `params` open a session with [`only_own_servers`].
fn asks_admission(params: &Value) -> bool {
    params["config"]["admitSessionMcpServers"] == true
}

/// `mcpServers` for a session: Zeron's own server and the plugins' native
/// ones, each optional. Each is the `stdio` arm of Muse Code 1.4.28's closed
/// `SessionMcpServerConfig` union (`transport`, `command`, `args`, `env`,
/// `mode`; `framing` left to Muse's automatic detection): a member outside
/// the arm, or a transport it does not declare (its HTTP arm is
/// `streamableHttp`, not `http`), fails `session/start`'s decode, and
/// [`zeron_proto::McpServer`] is always a command. `Ok(None)` when there are none. When the build can't
/// take session servers (`granted` lacks `sessionMcp`): `Err` for a run that
/// `needs` them (any but a read-only one), which must fail loudly rather
/// than answer without its tools; `Ok(None)` for one that does not.
fn session_mcp_config(
    servers: &[(zeron_proto::McpServer, String)],
    session_mcp: bool,
    needs: bool,
) -> Result<Option<Value>, McpUnsupported> {
    if servers.is_empty() {
        return Ok(None);
    }
    if !session_mcp {
        if needs {
            return Err(McpUnsupported {
                servers: servers.iter().map(|(server, _)| server.name.clone()).collect(),
            });
        }
        tracing::debug!(
            target: "zeron_harness::muse",
            "a read-only Muse Code run takes no session MCP servers"
        );
        return Ok(None);
    }
    let servers: serde_json::Map<String, Value> = servers
        .iter()
        .map(|(server, command)| {
            let entry = json!({
                "transport": "stdio",
                "command": command,
                "args": server.args,
                "env": server.env,
                "mode": "optional",
            });
            (server.name.clone(), entry)
        })
        .collect();
    Ok(Some(json!({ "mcpServers": servers })))
}

#[cfg(test)]
mod resume_refused_tests {
    use super::{ResumeRefusal, closed_reason, prompt_refused, refusal_reason, resume_refused};

    #[test]
    fn a_refused_command_is_said_by_its_reason_alone() {
        let id = "01a2c885-71ff-7a5d-895d-702a5f74f1d2";
        let route = "unsupported_route: provider route is not in the catalog";
        for (message, reason) in [
            (format!("session/setModel command {id} rejected: {route}"), route),
            (format!("command {id} rejected: {route}."), route),
            (format!("session/setModel command {id} rejected"), ""),
            (format!("no command {id}"), ""),
            (format!("session/setModel command {id} rejected: session s-1 is busy"), ""),
            ("request failed".into(), ""),
            ("usage limit reached.".into(), "usage limit reached"),
            ("the model was rejected: too old".into(), "the model was rejected: too old"),
        ] {
            assert_eq!(refusal_reason(&message, "s-1"), reason, "{message}");
        }
    }

    #[test]
    fn a_refused_prompt_never_names_the_session() {
        assert_eq!(
            prompt_refused("usage limit reached.", "s-1"),
            "Muse could not take the message: usage limit reached"
        );
        for reason in ["session s-1 is not loaded", "", "  "] {
            assert_eq!(
                prompt_refused(reason, "s-1"),
                "Muse couldn't take the message. Send it again"
            );
        }
    }
    use crate::muse::rpc::Failure;

    #[test]
    fn resume_refusals_are_read_by_kind_and_code() {
        let f = |code: i64, kind: &str| Failure { code, kind: kind.into(), reason: String::new(), message: String::new() };
        assert_eq!(ResumeRefusal::of(&f(-32020, "sessionNotFound")), ResumeRefusal::Gone);
        assert_eq!(ResumeRefusal::of(&f(-32011, "notFound")), ResumeRefusal::Gone);
        assert_eq!(ResumeRefusal::of(&f(-32020, "")), ResumeRefusal::Gone);
        assert_eq!(ResumeRefusal::of(&f(-32021, "sessionInUse")), ResumeRefusal::InUse);
        assert_eq!(ResumeRefusal::of(&f(-32040, "viewTruncated")), ResumeRefusal::Other);
        for kind in ["boundaryPruned", "boundaryUnusable", "noBoundary"] {
            assert_eq!(ResumeRefusal::of(&f(-32042, kind)), ResumeRefusal::Other);
        }
        assert_eq!(ResumeRefusal::of(&f(-32602, "invalidParams")), ResumeRefusal::Other);
        assert_eq!(closed_reason("hostShutdown"), "Muse is shutting down");
        assert_eq!(closed_reason("evicted"), "evicted");
    }

    #[test]
    fn says_muses_reason_in_plain_words() {
        assert_eq!(
            resume_refused("usage limit reached.", "s-1"),
            "Muse couldn't reopen the earlier session (usage limit reached), so this message \
             wasn't answered. The next message tries again"
        );
    }

    #[test]
    fn leaves_out_a_reason_that_names_the_session_or_says_nothing() {
        let bare = "Muse couldn't reopen the earlier session, so this message wasn't answered. \
                    The next message tries again";
        for reason in [
            "session s-1 is locked by another client",
            "",
            "  ",
            "request failed",
        ] {
            assert_eq!(resume_refused(reason, "s-1"), bare, "{reason:?}");
        }
        // An empty id never hides a reason.
        assert_ne!(resume_refused("busy", ""), bare);
    }
}

#[cfg(test)]
mod session_mcp_tests {
    use super::*;

    /// [`super::session_mcp_config`] of the servers a run passes.
    fn session_mcp_config(
        mcp: Option<&zeron_proto::McpServer>,
        extras: &[zeron_proto::McpServer],
        session_mcp: bool,
        needs: bool,
    ) -> Result<Option<Value>, McpUnsupported> {
        super::session_mcp_config(&session_servers(mcp, extras, &Default::default()), session_mcp, needs)
    }

    #[test]
    fn session_mcp_config_adds_plugin_servers_beside_zeron() {
        let zeron = zeron_proto::McpServer {
            name: "zeron".into(),
            command: "/opt/zeron/zeron".into(),
            args: vec!["mcp".into()],
            env: Default::default(),
            ..Default::default()
        };
        let extra = zeron_proto::McpServer {
            name: "plugin-focus".into(),
            command: "/data/plugins/.loaded/focus/0123/bin/server".into(),
            args: vec![],
            env: [("FOCUS".to_owned(), "1".to_owned())].into_iter().collect(),
            ..Default::default()
        };
        assert_eq!(session_mcp_config(None, &[], true, true), Ok(None));
        assert_eq!(session_mcp_config(None, &[], false, true), Ok(None), "nothing needed");
        let config = session_mcp_config(Some(&zeron), std::slice::from_ref(&extra), true, true)
            .unwrap()
            .unwrap();
        assert_eq!(config["mcpServers"]["zeron"]["command"], "/opt/zeron/zeron");
        assert_eq!(
            config["mcpServers"]["plugin-focus"],
            json!({
                "transport": "stdio",
                "command": "/data/plugins/.loaded/focus/0123/bin/server",
                "args": [],
                "env": { "FOCUS": "1" },
                "mode": "optional",
            })
        );
        let only = session_mcp_config(None, &[extra], true, true).unwrap().unwrap();
        assert_eq!(only["mcpServers"].as_object().unwrap().len(), 1);
    }

    /// Every server is exactly the `stdio` arm of 1.4.28's closed
    /// `SessionMcpServerConfig`: no member it does not declare.
    #[test]
    fn session_mcp_servers_fit_the_closed_stdio_arm() {
        let server = zeron_proto::McpServer {
            name: "zeron".into(),
            command: "/opt/zeron/zeron".into(),
            args: vec!["mcp".into()],
            env: [("A".to_owned(), "1".to_owned())].into_iter().collect(),
            ..Default::default()
        };
        let config = session_mcp_config(Some(&server), &[], true, true).unwrap().unwrap();
        let entry = config["mcpServers"]["zeron"].as_object().unwrap();
        const STDIO_ARM: &[&str] = &["transport", "command", "args", "env", "framing", "mode"];
        for key in entry.keys() {
            assert!(STDIO_ARM.contains(&key.as_str()), "{key} is not in the stdio arm");
        }
        assert_eq!(entry["transport"], "stdio");
        assert!(matches!(entry["mode"].as_str(), Some("required" | "optional")));
        assert!(entry["env"].as_object().unwrap().values().all(Value::is_string));
        assert!(entry["args"].as_array().unwrap().iter().all(Value::is_string));
        // Only `mcpServers` (and `developerPrompt`, set by the title run) ride
        // `SessionConfig`.
        assert_eq!(config.as_object().unwrap().keys().collect::<Vec<_>>(), ["mcpServers"]);
    }

    #[test]
    fn a_build_without_session_mcp_refuses_a_run_that_needs_its_servers() {
        let zeron = zeron_proto::McpServer {
            name: "zeron".into(),
            command: "/opt/zeron/zeron".into(),
            args: vec!["mcp".into()],
            env: Default::default(),
            ..Default::default()
        };
        let extra = zeron_proto::McpServer {
            name: "plugin-focus".into(),
            command: "/bin/server".into(),
            args: vec![],
            env: Default::default(),
            ..Default::default()
        };
        let refused = session_mcp_config(Some(&zeron), std::slice::from_ref(&extra), false, true)
            .unwrap_err();
        assert_eq!(refused.servers, ["plugin-focus", "zeron"]);
        let said = refused.to_string();
        assert!(said.contains("plugin-focus, zeron"), "{said}");
        assert!(said.contains("Update Muse Code"), "{said}");
        assert!(!said.contains("sessionMcp"), "plain words, no wire names: {said}");
        // Zeron's server alone is still needed.
        assert!(session_mcp_config(Some(&zeron), &[], false, true).is_err());
        // A read-only run (the title) needs none: no config, no error.
        assert_eq!(
            session_mcp_config(Some(&zeron), std::slice::from_ref(&extra), false, false),
            Ok(None)
        );
    }

    /// Muse Code compares server names without case: two session servers
    /// that differ only in case are sent as one, the later kept (Zeron's
    /// own last), never both.
    #[test]
    fn session_mcp_servers_are_deduplicated_without_case() {
        let server = |name: &str, command: &str| zeron_proto::McpServer {
            name: name.into(),
            command: command.into(),
            ..Default::default()
        };
        let extras = [
            server("perplexity", "/bin/hub-perplexity"),
            server("Perplexity", "/bin/project-perplexity"),
            server("ZERON", "/bin/not-zeron"),
            server("focus", "/bin/focus"),
        ];
        let zeron = server("zeron", "/opt/zeron/zeron");
        let config = session_mcp_config(Some(&zeron), &extras, true, true).unwrap().unwrap();
        let servers = config["mcpServers"].as_object().unwrap();
        let mut names: Vec<&str> = servers.keys().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(names, ["Perplexity", "focus", "zeron"]);
        assert_eq!(servers["Perplexity"]["command"], "/bin/project-perplexity");
        assert_eq!(servers["zeron"]["command"], "/opt/zeron/zeron", "Zeron's own wins its name");
    }

    /// A session Muse refuses for a session server named as a host or
    /// plugin server of its own is said with the servers passed; any other
    /// refusal is not read as one.
    #[test]
    fn an_mcp_name_conflict_is_said_with_the_servers_passed() {
        use crate::muse::rpc::Failure;
        let conflict = Failure {
            code: -32602,
            kind: "invalidParams".into(),
            reason: "session_mcp_name_conflict".into(),
            message: format!("command 0b5c rejected: {MCP_NAME_CONFLICT}"),
        };
        assert!(mcp_name_conflict(&conflict));
        assert!(!mcp_name_conflict(&Failure {
            code: -32001,
            kind: "unauthenticated".into(),
            reason: String::new(),
            message: "not signed in: run muse login".into(),
        }));
        let said =
            mcp_conflict_error("session/start", &["perplexity".to_owned(), "zeron".to_owned()]);
        assert!(said.starts_with(&format!("Muse session/start failed: {MCP_NAME_CONFLICT}")), "{said}");
        assert!(said.contains("session MCP servers passed: perplexity, zeron"), "{said}");
        assert!(!said.contains("0b5c"), "Muse's command id stays in the log: {said}");
        assert!(mcp_conflict_error("session/resume", &[]).contains("passed: none"));
    }
}

#[cfg(test)]
mod ack_and_delivery_tests {
    use super::{AckRoute, ack_route, carried_deliveries};
    use std::collections::{HashSet, VecDeque};
    use zeron_proto::DoneStatus;

    fn ended(turns: &[&str]) -> HashSet<String> {
        turns.iter().map(|t| (*t).to_owned()).collect()
    }

    #[test]
    fn a_late_ack_into_a_turn_already_ended_never_begins_it_again() {
        // The run ended T1 here (a lost view, an unload) while Muse still
        // ran it; the steer's answer naming T1 comes after.
        assert_eq!(ack_route(false, "T2", None, "T1", &ended(&["T1"])), AckRoute::Settled);
        assert_eq!(ack_route(true, "T2", None, "T1", &ended(&["T1"])), AckRoute::Settled);
        // A fresh turn Muse started for a steer that crossed its turn's end
        // is still begun.
        assert_eq!(ack_route(false, "T2", None, "T2", &ended(&["T1"])), AckRoute::Begin);
        // An idle prompt absorbed by a running wake turn is adopted, and a
        // queued one joins the running turn.
        assert_eq!(ack_route(false, "T2", Some("T2"), "W", &ended(&[])), AckRoute::Adopt);
        assert_eq!(ack_route(true, "T2", Some("T1"), "T3", &ended(&[])), AckRoute::Join);
        assert_eq!(ack_route(true, "T2", None, "T3", &ended(&[])), AckRoute::Join);
    }

    #[test]
    fn an_interrupted_turn_carries_no_delivery_into_the_next() {
        let deliveries = || VecDeque::from(["a".to_owned(), "b".to_owned()]);
        let unanswered = |d: &str| d == "b";
        // Completed or errored: a prompt whose answer is still due may yet
        // start a turn of its own.
        assert_eq!(
            carried_deliveries(DoneStatus::Completed, deliveries(), unanswered),
            ["b"]
        );
        assert_eq!(
            carried_deliveries(DoneStatus::Errored, deliveries(), unanswered),
            ["b"]
        );
        // Stopped: the engine cancels every steer it holds with the turn.
        assert!(carried_deliveries(DoneStatus::Interrupted, deliveries(), unanswered).is_empty());
    }
}

/// A Muse host that reads every frame and answers none, its stdout held
/// open until stdin closes: the tracked `tests/fixtures/muse/silent-host.sh`,
/// exec'd in place (a script written and then exec'd races a sibling test's
/// fork into `ETXTBSY`; wiki `engineering/test-fixture-exec-safety`).
#[cfg(all(test, unix))]
fn silent_host() -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/muse/silent-host.sh");
    // A checkout that lost the mode bit; chmod opens no fd.
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
    path
}

#[cfg(all(test, unix))]
mod default_tier_tests {
    use super::{MODEL_LIST_TIMEOUT, Runner, silent_host};
    use crate::muse::host::{Host, Mode};
    use tokio::sync::mpsc;
    use zeron_proto::{AccessMode, RunRequest, SandboxLevel};

    /// A catalog that never answers `model/list` is given up on after
    /// [`MODEL_LIST_TIMEOUT`]: no default tier, read once, and the run goes
    /// on instead of waiting forever.
    #[tokio::test(start_paused = true)]
    async fn a_model_list_that_never_answers_falls_back_in_time() {
        let dir = tempfile::tempdir().unwrap();
        // Its stdout must stay open: an EOF would end `model/list` before
        // the timeout does (`silent-host.sh`).
        let host = Host::spawn(
            &silent_host(),
            dir.path(),
            Mode::Session { sandbox: true, trusted: true },
            &Default::default(),
        )
        .unwrap();
        let (tx, _rx) = mpsc::channel(8);
        let request = RunRequest {
            prompt: "hi".into(),
            prompt_prefix: None,
            harness: None,
            model: Some("muse-spark-1.3".into()),
            reasoning: None,
            model_options: Default::default(),
            cwd: dir.path().display().to_string(),
            sandbox: SandboxLevel::WorkspaceWrite,
            auto_approve: false,
            access: AccessMode::Supervised,
            plan: false,
            resume: None,
            attachments: vec![],
            worktree: None,
            mcp: None,
            bare_system_prompt: None,
            env: Default::default(),
            extra_mcp: Vec::new(),
        };
        let mut runner = Runner::new(host, tx, request, false);
        runner.session = "s-1".into();
        let started = tokio::time::Instant::now();
        let mut backlog = Vec::new();
        assert_eq!(runner.default_tier(&mut backlog).await.unwrap(), None);
        assert!(started.elapsed() >= MODEL_LIST_TIMEOUT);
        assert!(backlog.is_empty());
        // Read once: a later reset does not wait on the catalog again.
        let again = tokio::time::Instant::now();
        assert_eq!(runner.default_tier(&mut backlog).await.unwrap(), None);
        assert!(again.elapsed() < MODEL_LIST_TIMEOUT);
        runner.host.shutdown(std::time::Duration::from_millis(100)).await;
    }
}

#[cfg(all(test, unix))]
mod drain_tests {
    use super::{Runner, silent_host};
    use crate::muse::host::{Host, Mode};
    use std::time::Duration;
    use tokio::sync::mpsc;
    use zeron_proto::{AccessMode, AgentEvent, DoneStatus, RunRequest, SandboxLevel};

    const GRACE: Duration = Duration::from_secs(15);

    /// A runner over a host that reads every frame and answers none.
    fn runner(
        dir: &std::path::Path,
    ) -> (
        Runner,
        mpsc::Receiver<Result<AgentEvent, crate::HarnessError>>,
    ) {
        let host = Host::spawn(
            &silent_host(),
            dir,
            Mode::Session { sandbox: true, trusted: true },
            &Default::default(),
        )
        .unwrap();
        let (tx, rx) = mpsc::channel(8);
        let request = RunRequest {
            prompt: "hi".into(),
            prompt_prefix: None,
            harness: None,
            model: None,
            reasoning: None,
            model_options: Default::default(),
            cwd: dir.display().to_string(),
            sandbox: SandboxLevel::WorkspaceWrite,
            auto_approve: false,
            access: AccessMode::Supervised,
            plan: false,
            resume: None,
            attachments: vec![],
            worktree: None,
            mcp: None,
            bare_system_prompt: None,
            env: Default::default(),
            extra_mcp: Vec::new(),
        };
        let mut runner = Runner::new(host, tx, request, false);
        runner.session = "s-1".into();
        // Muse wakes its agent when background work ends
        // (`publish_background`): its drains may ask the host's backstop.
        runner.turn.set_wakes_on_background(true);
        (runner, rx)
    }

    /// Background work that drained inside a turn: the turn saw it.
    fn drain_in_turn(runner: &Runner) {
        runner.turn.set_background(1);
        runner.turn.set_background(0);
        assert!(runner.turn.drain_grace_until(GRACE).is_some());
    }

    /// M6: a drain the turn saw asks no wake once that turn ends: `end()`
    /// answers it before its Done, which the host parks on.
    #[tokio::test]
    async fn a_turn_end_answers_a_drain_the_turn_saw() {
        let dir = tempfile::tempdir().unwrap();
        let (mut runner, mut rx) = runner(dir.path());
        drain_in_turn(&runner);
        runner.end(DoneStatus::Completed).await.unwrap();
        let done = rx.recv().await.unwrap().unwrap();
        assert!(matches!(
            done,
            AgentEvent::Done {
                status: DoneStatus::Completed,
                ..
            }
        ));
        assert_eq!(runner.turn.drained_at(), None);
        assert_eq!(runner.turn.drain_grace_until(GRACE), None);
        runner.host.shutdown(Duration::from_millis(100)).await;
    }

    /// The run's last word for an unfinished turn (`finish`) answers it too.
    #[tokio::test]
    async fn the_runs_last_word_answers_a_drain_its_turn_saw() {
        let dir = tempfile::tempdir().unwrap();
        let (mut runner, mut rx) = runner(dir.path());
        runner.active = Some("t-1".into());
        runner.opening = false;
        drain_in_turn(&runner);
        runner.finish().await.unwrap();
        let done = rx.recv().await.unwrap().unwrap();
        assert!(matches!(
            done,
            AgentEvent::Done {
                status: DoneStatus::Interrupted,
                ..
            }
        ));
        assert_eq!(runner.turn.drained_at(), None);
        runner.host.shutdown(Duration::from_millis(100)).await;
    }

    /// Subagents or background calls hold the watchdog within its cap only
    /// once the open turn has made progress: ones an earlier turn left
    /// running never hold a new turn's first progress.
    #[tokio::test]
    async fn background_work_holds_the_watchdog_only_once_the_turn_progressed() {
        use crate::watchdog::{Tier, TurnWatchdog, WatchdogConfig};
        let dir = tempfile::tempdir().unwrap();
        let (mut runner, _rx) = runner(dir.path());
        let bound = Duration::from_secs(1);
        runner.watchdog = TurnWatchdog::new(WatchdogConfig::from_idle(Some(bound)));
        let cap = runner.watchdog.hold_cap();
        assert!(cap > bound);
        // An earlier turn's subagent and background command, still running.
        runner.norm.running_subagents.insert("sub-1".into());
        runner.norm.background_tools.insert(
            "bg-1".into(),
            super::super::normalize::BackgroundTool {
                command: "npm run dev".into(),
                started_at: chrono::Utc::now(),
                call: zeron_proto::ToolCall::Exec {
                    command: "npm run dev".into(),
                    description: None,
                },
                aliases: Vec::new(),
            },
        );
        let t0 = tokio::time::Instant::now();
        runner.watchdog.start_turn(t0);
        let holds = runner.watchdog_holds();
        assert_eq!(holds.held_until, None, "no hold before the turn's first progress");
        let since = runner.background_since.expect("still tracked as running");
        assert_eq!(runner.watchdog.deadline(&holds), Some(t0 + bound));
        let fired = runner
            .watchdog
            .check(t0 + bound, &holds)
            .expect("first progress runs out at its bound");
        assert_eq!(fired.tier, Tier::FirstProgress);
        // The turn's first progress: the same work holds, from when it was
        // first seen running, within the cap.
        runner.watchdog.observe(
            &AgentEvent::TextDelta {
                text: "on it".into(),
            },
            t0,
        );
        assert!(runner.watchdog.progressed());
        let holds = runner.watchdog_holds();
        assert_eq!(holds.held_until, Some(since + cap));
        assert!(runner.watchdog.check(t0 + bound, &holds).is_none());
        // Nothing running: nothing holds.
        runner.norm.running_subagents.clear();
        runner.norm.background_tools.clear();
        assert_eq!(runner.watchdog_holds().held_until, None);
        assert_eq!(runner.background_since, None);
        runner.host.shutdown(Duration::from_millis(100)).await;
    }
}

#[cfg(test)]
mod bounded_image_tests {
    use super::*;

    /// Upstream #1853: a 2 GiB sparse file and `/dev/zero` named `.png` are
    /// skipped without being read; the one real PNG still inlines.
    #[tokio::test]
    async fn load_images_skips_huge_and_special_files_without_reading_them() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("shot.png");
        std::fs::write(&png, b"\x89PNG\r\n\x1a\nbody").unwrap();

        let huge = dir.path().join("archive.tar");
        let file = std::fs::File::create(&huge).unwrap();
        file.set_len(2 * 1024 * 1024 * 1024).unwrap();
        drop(file);

        let mut paths = vec![huge.display().to_string(), png.display().to_string()];
        #[cfg(unix)]
        {
            let zero = dir.path().join("zero.png");
            std::os::unix::fs::symlink("/dev/zero", &zero).unwrap();
            paths.push(zero.display().to_string());
            let fifo = dir.path().join("pipe.png");
            let c_path = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
            // SAFETY: a valid NUL-terminated path.
            assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
            paths.push(fifo.display().to_string());
        }

        let parts = tokio::time::timeout(Duration::from_secs(10), load_images(&paths))
            .await
            .expect("loading attachments hung");
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0]["mediaType"], "image/png");
    }
}
