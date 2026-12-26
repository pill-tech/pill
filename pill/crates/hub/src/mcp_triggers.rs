//! Hosted (`remote_mcp`) integrations' triggers, polled by the hub itself.
//!
//! A hosted server's sign-in is the hub's, so nothing on a machine could call
//! it: its `mcp_poll` triggers run here, as a node runs its own. The hub's
//! routines ([`crate::routines`]) hand this what to run in the same words
//! they send a node (a [`RoutineWatchSpec`]) under an id no machine has
//! ([`crate::integrations::HUB_TRIGGER_HOST`]), and are told what comes of it
//! in a node's words too, so routines, Views and threads' subscriptions share
//! one poll whichever side makes it.
//!
//! - **The node's own engine** (`pill_trigger_engine`): the same store of
//!   cursors, seen items and last states (`<data>/integration_triggers.db`,
//!   `0600`, never through a link), the same reading of an answer, the same
//!   backing off and parking.
//! - **Called as a thread's call is** ([`crate::mcp_proxy`]): the profile's
//!   server and sign-in read afresh at every poll ([`McpHub::poll_plan`]),
//!   the sign-in renewed through the same one-at-a-time lock and only ever
//!   sent where it was made for, over the same HTTPS client. The tool is held
//!   to its place's level as the server lists it, and to only reading
//!   whatever that level is ([`check_polled_tool`]), again whenever its
//!   sign-in is another.
//! - **One session a trigger**, kept between its polls for at most
//!   [`SESSION_MOST`], ended on its server when it is let go. The server may
//!   ask the person nothing in it: an elicitation is declined and fails the
//!   poll.
//! - **Nothing of the sign-in leaves**: what the server says is scrubbed of
//!   it before it is read, and again once read out of a text.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pill_proto::integrations_exec::{check_polled_tool, McpPollRun, EXEC_OUTPUT_MOST};
use pill_proto::wire::{IntegrationTriggerRun, RoutineWatchEventFrame, RoutineWatchSpec, RoutineWatchStateFrame};
use pill_proto::{debounce_or_default, truncate_utf8, Millis, RoutineId, RoutineWatchReport, ROUTINE_ERROR_MAX, TRIGGER_POLL_LEAST_SECS, TRIGGER_POLL_TIMEOUT_MS};
use pill_trigger_engine::{adopt, begin, check_run, poll_until, take_tool_result, tool_args_of, Batch, Pace, PollMiss, Poller, PollerState, TriggerKey, TriggerStore, SHARED_GATHER};
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot, Semaphore};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::clock::Clock;
use crate::integrations::hub_trigger_host;
use crate::mcp_proxy::{kept_tools, remote_policy, take_page, McpHub, RemotePlan, Renewal, HYDRATE_PAGES_MOST, SIGNED_OUT};
use crate::remote_mcp::{McpPosted, PostFailure, RemoteMcpTokens, SharedTransport};
use crate::routines::Msg;

/// How long one session with a hosted server is kept between a trigger's
/// polls before it is opened anew.
const SESSION_MOST: Duration = Duration::from_secs(10 * 60);
/// The most polls of hosted servers made at once, over every trigger.
const POLLS_AT_ONCE: usize = 16;

/// What a trigger's poll is given up on for: the server asked the person.
const ASKED_THE_PERSON: &str = "its server asked for the person's answer, and a trigger's poll has nobody to give it";

/// The hub's own triggers, as they run.
pub(crate) struct McpTriggers {
    data: PathBuf,
    /// Opened when a trigger first runs; tried again after a failure.
    store: Mutex<Option<Arc<TriggerStore>>>,
    mcp: Arc<McpHub>,
    clock: Arc<dyn Clock>,
    tx: mpsc::UnboundedSender<Msg>,
    running: HashMap<RoutineId, Running>,
    at_once: Arc<Semaphore>,
    /// The last instance given out: larger each time, over restarts too.
    last_instance: u64,
    /// The least a poll waits between two ([`TRIGGER_POLL_LEAST_SECS`];
    /// shorter in tests).
    poll_least: Duration,
}

/// One trigger as it runs, or as it was refused.
struct Running {
    /// What it was started with: started again only when that changes.
    key: String,
    stop: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<()>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        // Let go with no word (the hub stopped, or was demoted): it ends now.
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

/// What a trigger that runs here says, as a node says it.
#[derive(Clone)]
struct Says {
    tx: mpsc::UnboundedSender<Msg>,
    clock: Arc<dyn Clock>,
    routine: RoutineId,
    fingerprint: String,
    instance: u64,
}

impl Says {
    fn state(&self, report: RoutineWatchReport, parked: bool) {
        let frame = RoutineWatchStateFrame { routine: self.routine.clone(), fingerprint: self.fingerprint.clone(), instance: self.instance, report, parked, capacity_limit: false, pid: None, at: self.clock.now() };
        let _ = self.tx.send(Msg::WatchState(hub_trigger_host(), frame));
    }

    fn event(&self, seq: u64, payloads: Vec<String>, dropped: u32) {
        let frame = RoutineWatchEventFrame { routine: self.routine.clone(), fingerprint: self.fingerprint.clone(), instance: self.instance, seq, at: self.clock.now(), payloads, dropped };
        let _ = self.tx.send(Msg::WatchEvent(hub_trigger_host(), frame));
    }
}

fn error_text(text: &str) -> String {
    truncate_utf8(text, ROUTINE_ERROR_MAX).0.to_owned()
}

impl McpTriggers {
    pub(crate) fn new(data: &Path, mcp: Arc<McpHub>, clock: Arc<dyn Clock>, tx: mpsc::UnboundedSender<Msg>) -> McpTriggers {
        McpTriggers { data: data.to_path_buf(), store: Mutex::default(), mcp, clock, tx, running: HashMap::new(), at_once: Arc::new(Semaphore::new(POLLS_AT_ONCE)), last_instance: 0, poll_least: Duration::from_secs(TRIGGER_POLL_LEAST_SECS) }
    }

    fn store(&self) -> Result<Arc<TriggerStore>, String> {
        let mut held = self.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(store) = held.as_ref() {
            return Ok(store.clone());
        }
        let store = Arc::new(TriggerStore::open(&self.data)?);
        if let Err(why) = store.prune_unused(self.clock.now()) {
            eprintln!("pill-hub: triggers' state unused for long was not forgotten: {why}");
        }
        *held = Some(store.clone());
        Ok(store)
    }

    /// By the machine's own clock, whatever the hub's: a line is taken once
    /// by its instance, so none may repeat one from before a restart.
    fn next_instance(&mut self) -> u64 {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX - 1));
        self.last_instance = self.last_instance.max(now).saturating_add(1);
        self.last_instance
    }

    /// Runs exactly these from now on: one no longer among them, or that
    /// changed, is stopped, and has ended before anything starts in its
    /// place; one unchanged goes on.
    pub(crate) async fn sync(&mut self, watches: Vec<RoutineWatchSpec>) {
        let wanted: BTreeMap<RoutineId, (String, RoutineWatchSpec)> = watches.into_iter().map(|spec| (spec.routine.clone(), (restart_key(&spec), spec))).collect();
        let going: Vec<RoutineId> = self.running.iter().filter(|(id, now)| wanted.get(*id).is_none_or(|(key, _)| *key != now.key)).map(|(id, _)| id.clone()).collect();
        for id in going {
            let Some(mut gone) = self.running.remove(&id) else { continue };
            if let Some(stop) = gone.stop.take() {
                let _ = stop.send(());
            }
            if let Some(task) = gone.task.take() {
                let _ = task.await;
            }
        }
        let starting: Vec<(String, RoutineWatchSpec)> = wanted.into_iter().filter(|(id, _)| !self.running.contains_key(id)).map(|(_, one)| one).collect();
        // What a trigger goes on from is taken over before any starts: the
        // one it was kept for may start again on another trigger.
        for run in starting.iter().filter_map(|(_, spec)| spec.integration.as_ref().filter(|run| !run.adopt.is_empty()).map(|run| (&spec.routine, run))) {
            if let Err(why) = self.store().and_then(|store| adopt(&store, run.0.as_str(), run.1, self.clock.now())) {
                eprintln!("pill-hub: what a trigger kept could not be taken over; it starts afresh: {why}");
            }
        }
        for (key, spec) in starting {
            let says = Says { tx: self.tx.clone(), clock: self.clock.clone(), routine: spec.routine.clone(), fingerprint: spec.fingerprint.clone(), instance: self.next_instance() };
            let id = spec.routine.clone();
            let running = match self.start(spec, says.clone()) {
                Ok((stop, task)) => Running { key, stop: Some(stop), task: Some(task) },
                Err(why) => {
                    says.state(RoutineWatchReport::Failed { node: hub_trigger_host(), error: error_text(&why), parked: false }, false);
                    Running { key, stop: None, task: None }
                }
            };
            self.running.insert(id, running);
        }
    }

    fn start(&self, spec: RoutineWatchSpec, says: Says) -> Result<(oneshot::Sender<()>, JoinHandle<()>), String> {
        let run = spec.integration.ok_or("no integration trigger to run")?;
        if run.mcp.is_none() {
            return Err("only a trigger that polls an MCP server's tool runs in the hub".into());
        }
        check_run(&run)?;
        let store = self.store()?;
        let interval = Duration::from_secs(run.poll_interval_secs).max(self.poll_least);
        let batch = if run.shared { Batch::whole(SHARED_GATHER) } else { Batch::new(Duration::from_millis(debounce_or_default(Some(spec.debounce_ms))), spec.coalesce) };
        let key = TriggerKey::of(spec.routine.as_str(), &run);
        let mut poller = HubPoller { mcp: self.mcp.clone(), clock: self.clock.clone(), at_once: self.at_once.clone(), store, key, run, says: says.clone(), seq: 0, session: None };
        let (stop, stopped) = oneshot::channel::<()>();
        let task = tokio::spawn(async move {
            // Let go with no word, it is aborted ([`Running`]).
            let stopped = Box::pin(async move {
                if stopped.await.is_err() {
                    std::future::pending::<()>().await;
                }
            });
            let backoff = |attempt: u32| Duration::from_millis(u64::try_from(pill_proto::watch_backoff(attempt)).unwrap_or_default());
            poll_until(&mut poller, Pace { interval, every: interval, backoff: &backoff }, batch, stopped).await;
            says.state(RoutineWatchReport::Stopped { reason: None }, false);
        });
        Ok((stop, task))
    }

    /// Forgets what was kept for a routine that is gone.
    pub(crate) fn forget(&self, routine: &RoutineId) {
        if let Err(why) = self.store().and_then(|store| store.clear_routine(routine.as_str())) {
            eprintln!("pill-hub: what a removed routine's trigger kept was not forgotten: {why}");
        }
    }
}

/// Changes when anything a trigger runs with does.
fn restart_key(spec: &RoutineWatchSpec) -> String {
    let run = spec.integration.as_ref().map(|run| serde_json::to_string(run).unwrap_or_default()).unwrap_or_default();
    json!([spec.fingerprint, spec.debounce_ms, spec.coalesce, spec.restart_nonce, run]).to_string()
}

// ------------------------------------------------------------------- a poll

/// One hosted trigger's polls.
struct HubPoller {
    mcp: Arc<McpHub>,
    clock: Arc<dyn Clock>,
    at_once: Arc<Semaphore>,
    store: Arc<TriggerStore>,
    key: TriggerKey,
    run: IntegrationTriggerRun,
    says: Says,
    seq: u64,
    session: Option<HostedSession>,
}

impl Poller for HubPoller {
    async fn poll(&mut self, primed_polls: u32) -> Result<(Vec<String>, bool), PollMiss> {
        let now: Millis = self.clock.now();
        let began = begin(&self.store, &self.key, &self.run, primed_polls, now)?;
        let args = tool_args_of(&self.run, began.cursor()).map_err(PollMiss::Failed)?;
        let _one = self.at_once.clone().acquire_owned().await.map_err(|_| PollMiss::Failed("the hub is stopping".into()))?;
        let deadline = Instant::now() + Duration::from_millis(TRIGGER_POLL_TIMEOUT_MS);
        let answered = call_tool(&self.mcp, &self.run, &args, &mut self.session, deadline).await;
        let (result, secrets) = match answered {
            Ok(answered) => answered,
            Err(miss) => {
                // What failed under it may be the session itself. One told to
                // wait is kept: opening another would only ask for more.
                if !matches!(miss, PollMiss::RateLimited(_)) {
                    self.session = None;
                }
                return Err(miss);
            }
        };
        take_tool_result(&self.store, &self.key, &self.run, &began, &result, &|value| crate::remote_mcp::scrub_secrets(value, &secrets), now)
    }

    fn stands(&mut self, state: PollerState) {
        let node = hub_trigger_host();
        let (report, parked) = match state {
            PollerState::Starting => (RoutineWatchReport::Starting { node }, false),
            PollerState::Running => (RoutineWatchReport::Running { node, started_at: self.clock.now() }, false),
            PollerState::Waiting(reason) => (RoutineWatchReport::Waiting { node: Some(node), reason: error_text(&reason) }, false),
            PollerState::Failed { error, parked } => (RoutineWatchReport::Failed { node, error: error_text(&error), parked }, parked),
        };
        self.says.state(report, parked);
    }

    fn passes_on(&mut self, lines: Vec<String>, dropped: u32) {
        self.seq += 1;
        self.says.event(self.seq, lines, dropped);
    }
}

/// `tools/call` of the run's tool with `args`, on `kept` where it still
/// serves: its result, and the sign-in's secrets to scrub from what is read
/// out of it. A session its server let go (`404`) is opened anew, once.
async fn call_tool(mcp: &Arc<McpHub>, run: &IntegrationTriggerRun, args: &serde_json::Map<String, Value>, kept: &mut Option<HostedSession>, deadline: Instant) -> Result<(Value, Vec<String>), PollMiss> {
    let call = run.mcp.as_ref().ok_or_else(|| PollMiss::Failed("the trigger names no tool to call".into()))?;
    let plan = mcp.poll_plan(run).await.map_err(PollMiss::Failed)?;
    if kept.as_ref().is_some_and(|session| session.plan != plan || session.opened.elapsed() >= SESSION_MOST) {
        *kept = None;
    }
    // Read at every poll: signed out since, nothing more is sent.
    let tokens = if plan.auth.signs_in { Some(mcp.renew_detached(&plan, None, deadline).await.map_err(renewal_miss)?) } else { None };
    for again in [true, false] {
        let session = match kept.as_mut() {
            Some(session) => {
                session.signed_in_as(tokens.clone());
                session
            }
            None => kept.insert(HostedSession::open(mcp, plan.clone(), tokens.clone(), deadline).await?),
        };
        match session.call(call, args, deadline).await {
            Err(Asked::Gone) if again => *kept = None,
            Err(Asked::Gone) => return Err(PollMiss::Failed("its server ended the session before it answered".into())),
            Err(Asked::Renewed) => return Err(PollMiss::Failed(SIGNED_OUT.to_owned())),
            Err(Asked::Miss(miss)) => return Err(miss),
            Ok(result) => return Ok((result, session.secrets.clone())),
        }
    }
    Err(PollMiss::Failed("its server ended the session before it answered".into()))
}

fn renewal_miss(why: Renewal) -> PollMiss {
    PollMiss::Failed(match why {
        Renewal::SignedOut(_) => SIGNED_OUT.to_owned(),
        Renewal::Away(why) => format!("its sign-in could not be renewed just now: {why}"),
    })
}

/// How a message in a session went unanswered.
enum Asked {
    /// The session is no longer its server's (`404`).
    Gone,
    /// A call was refused its token (`401`), which was renewed: not sent
    /// again before the tool is held to the new sign-in.
    Renewed,
    Miss(PollMiss),
}

fn failed(why: impl Into<String>) -> Asked {
    Asked::Miss(PollMiss::Failed(why.into()))
}

/// Declines whatever a server asks of the person, and keeps what a refusal
/// said of how long to wait.
#[derive(Default)]
struct Unattended {
    asked: AtomicBool,
    retry_after: Mutex<Option<String>>,
}

impl crate::remote_mcp::ServerRequests for Unattended {
    fn answers(&self, request: &Value) -> bool {
        request.get("method").and_then(Value::as_str) == Some("elicitation/create")
    }

    fn answer<'b>(&'b self, request: &'b Value) -> std::pin::Pin<Box<dyn std::future::Future<Output = Value> + Send + 'b>> {
        self.asked.store(true, Ordering::SeqCst);
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        Box::pin(std::future::ready(crate::remote_mcp_elicit::response(&id, &crate::remote_mcp_elicit::Reply::Decline)))
    }

    fn refused(&self, _status: u16, retry_after: Option<&str>) {
        *self.retry_after.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = retry_after.map(str::to_owned);
    }
}

/// A trigger's session with a hosted server.
struct HostedSession {
    mcp: Arc<McpHub>,
    plan: RemotePlan,
    transport: SharedTransport,
    tokens: Option<RemoteMcpTokens>,
    /// Every secret of the sign-ins it went under.
    secrets: Vec<String>,
    /// The session's id, where the server gave one.
    id: Option<String>,
    protocol: Option<String>,
    opened: Instant,
    /// The tool was held to what the server lists, under this sign-in.
    checked: bool,
    asked: u64,
    unattended: Unattended,
}

impl HostedSession {
    async fn open(mcp: &Arc<McpHub>, plan: RemotePlan, tokens: Option<RemoteMcpTokens>, deadline: Instant) -> Result<HostedSession, PollMiss> {
        let transport = mcp.transport().ok_or_else(|| PollMiss::Failed("the hub has no HTTPS client for hosted servers".into()))?;
        let secrets = tokens.as_ref().map(RemoteMcpTokens::secrets).unwrap_or_default();
        let mut session = HostedSession { mcp: mcp.clone(), plan, transport, tokens, secrets, id: None, protocol: None, opened: Instant::now(), checked: false, asked: 0, unattended: Unattended::default() };
        let hello = json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "pill-hub-trigger", "version": env!("CARGO_PKG_VERSION") } });
        let opened = session.ask("initialize", hello, deadline).await.map_err(|asked| match asked {
            Asked::Gone => PollMiss::Failed("its server is not at its address".into()),
            Asked::Renewed => PollMiss::Failed(SIGNED_OUT.to_owned()),
            Asked::Miss(miss) => miss,
        })?;
        session.protocol = opened.get("protocolVersion").and_then(Value::as_str).filter(|v| v.len() <= 32 && v.bytes().all(|b| b.is_ascii_graphic())).map(str::to_owned);
        // A notification: whatever comes of it, the next message says more.
        let _ = session.post(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }), deadline).await;
        Ok(session)
    }

    /// Goes on under the sign-in as it is now: another one is held to the
    /// tool's listing again.
    fn signed_in_as(&mut self, tokens: Option<RemoteMcpTokens>) {
        if self.tokens.as_ref().map(|t| &t.access_token) != tokens.as_ref().map(|t| &t.access_token) {
            self.checked = false;
        }
        self.secrets.extend(tokens.as_ref().map(RemoteMcpTokens::secrets).unwrap_or_default());
        self.secrets.sort_unstable();
        self.secrets.dedup();
        self.tokens = tokens;
    }

    async fn call(&mut self, call: &McpPollRun, args: &serde_json::Map<String, Value>, deadline: Instant) -> Result<Value, Asked> {
        for _ in 0..2 {
            if !self.checked {
                self.check(call, deadline).await?;
            }
            match self.ask("tools/call", json!({ "name": call.tool_name, "arguments": args }), deadline).await {
                Err(Asked::Renewed) => {}
                Err(why) => return Err(why),
                Ok(mut result) => {
                    crate::remote_mcp::sanitize_tool_call_result(&mut result);
                    return Ok(result);
                }
            }
        }
        Err(failed(SIGNED_OUT))
    }

    /// The tool as the server lists it now: allowed at the place's level
    /// under this sign-in, and only reading.
    async fn check(&mut self, call: &McpPollRun, deadline: Instant) -> Result<(), Asked> {
        let mut given: Vec<Value> = Vec::new();
        let mut bytes = 0usize;
        let mut cursor: Option<Value> = None;
        for _ in 0..HYDRATE_PAGES_MOST {
            let params = cursor.as_ref().map_or_else(|| json!({}), |cursor| json!({ "cursor": cursor }));
            let listed = self.ask("tools/list", params, deadline).await?;
            let full = take_page(&mut given, &mut bytes, &listed);
            cursor = listed.get("nextCursor").filter(|cursor| !cursor.is_null()).cloned();
            if cursor.is_none() || full {
                break;
            }
        }
        let tools = kept_tools(None, given);
        crate::remote_mcp::authorize_tool_call(&call.tool_name, &tools, &remote_policy(&self.plan, self.tokens.as_ref())).map_err(failed)?;
        check_polled_tool(call, &tools).map_err(failed)?;
        self.checked = true;
        Ok(())
    }

    /// One request, and its result.
    async fn ask(&mut self, method: &str, params: Value, deadline: Instant) -> Result<Value, Asked> {
        self.asked += 1;
        let id = format!("pill-trigger-{}", self.asked);
        let posted = self.post(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }), deadline).await?;
        if method == "initialize" {
            self.id = posted.session_id.clone();
        }
        let eliciting = |m: &Value| m.get("method").and_then(Value::as_str) == Some("elicitation/create");
        if self.unattended.asked.swap(false, Ordering::SeqCst) || posted.notices.iter().chain(&posted.answers).any(eliciting) {
            return Err(failed(ASKED_THE_PERSON));
        }
        let answer = posted.answers.into_iter().find(|answer| answer.get("id").and_then(Value::as_str) == Some(id.as_str()));
        let Some(mut answer) = answer else { return Err(failed(format!("its server gave no answer to `{method}`"))) };
        crate::remote_mcp::scrub_secrets(&mut answer, &self.secrets);
        if let Some(error) = answer.get("error") {
            let said = error.get("message").and_then(Value::as_str).unwrap_or("no reason given");
            let said = format!("`{method}` failed: {} ({})", truncate_utf8(said, ROUTINE_ERROR_MAX / 2).0, error.get("code").and_then(Value::as_i64).unwrap_or_default());
            return Err(Asked::Miss(if pill_proto::says_rate_limited(&said) { PollMiss::RateLimited(said) } else { PollMiss::Failed(said) }));
        }
        answer.get_mut("result").map(Value::take).filter(Value::is_object).ok_or_else(|| failed(format!("its server gave no result to `{method}`")))
    }

    /// One message under the sign-in now, by `deadline`; refused its token
    /// (`401`), renewed once and sent once more, but for a call of a tool
    /// ([`Asked::Renewed`]).
    async fn post(&mut self, message: &Value, deadline: Instant) -> Result<McpPosted, Asked> {
        let mut renewed = false;
        loop {
            let bearer = self.tokens.as_ref().map(|tokens| tokens.access_token.clone());
            let sent = tokio::time::timeout_at(deadline, crate::remote_mcp::mcp_post_answering(&self.transport, &self.plan.url, self.plan.auth.credential(bearer.as_deref()), &self.plan.headers, self.id.as_deref(), self.protocol.as_deref(), message, EXEC_OUTPUT_MOST, &self.unattended)).await;
            let posted = match sent {
                Err(_) => return Err(failed("its server took too long to answer")),
                Ok(Err(why)) => return Err(Asked::Miss(self.unanswered(&why))),
                Ok(Ok(posted)) => posted,
            };
            if posted.session_gone() {
                return Err(Asked::Gone);
            }
            if !posted.unauthorized() {
                return Ok(posted);
            }
            if renewed || !self.plan.auth.signs_in {
                return Err(failed(SIGNED_OUT));
            }
            renewed = true;
            let fresh = self.mcp.renew_detached(&self.plan, Some(bearer.unwrap_or_default()), deadline).await.map_err(|why| Asked::Miss(renewal_miss(why)))?;
            self.signed_in_as(Some(fresh));
            if message.get("method").and_then(Value::as_str) == Some("tools/call") {
                self.checked = false;
                return Err(Asked::Renewed);
            }
        }
    }

    /// Why a message got no answer: too busy now (`429`, or a `503` that says
    /// how long to wait) is told to wait.
    fn unanswered(&self, why: &str) -> PollMiss {
        let wait = self.unattended.retry_after.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take().filter(|secs| !secs.is_empty() && secs.bytes().all(|b| b.is_ascii_digit()));
        match (PostFailure::of(why), wait) {
            (PostFailure::Status(status @ (429 | 503)), Some(secs)) => PollMiss::RateLimited(format!("its server answered {status}, Retry-After: {secs}")),
            (PostFailure::Status(429), None) => PollMiss::RateLimited("its server answered 429".into()),
            _ => PollMiss::Failed(why.to_owned()),
        }
    }
}

impl Drop for HostedSession {
    fn drop(&mut self) {
        // Under the sign-in as it is kept now: signed out since, its server
        // is sent nothing, and lets the session go itself.
        if let Some(id) = self.id.take() {
            self.mcp.end_remote_session(self.plan.clone(), id);
        }
    }
}

#[cfg(test)]
mod tests {
    //! A hosted trigger's polls against a server that answers by method, as
    //! the shipped Better Stack manifest makes them. Its routines, Views and
    //! subscriptions are `tests/integration_mcp_triggers.rs`.

    use super::*;
    use crate::keys::Keys;
    use crate::outbox::Outbox;
    use crate::remote_mcp::{token_key, HttpRequest, HttpResponse, KeptGrant, RemoteMcpTokenStore, Transport};
    use pill_proto::integrations_exec::{IntegrationRunSpec, TriggerOrder, TriggerParamKind, TriggerParamSpec};
    use pill_proto::NormalizedTriggerEvent;

    const URL: &str = "https://mcp.betterstack.com";
    const TOKENS_AT: &str = "https://auth.example.com/token";
    const TOKEN: &str = "at-live-0123456789abcdef";
    const SOON: Duration = Duration::from_secs(20);

    type Tool = Box<dyn Fn(u32) -> HttpResponse + Send + Sync>;

    /// A hosted server: `tools/call` answered by `tool` with how many came
    /// before it, the rest as a server does.
    struct Server {
        tools: Mutex<Value>,
        tool: Mutex<Tool>,
        calls: std::sync::atomic::AtomicU32,
        seen: Mutex<Vec<HttpRequest>>,
        /// Tokens it takes; none: any.
        takes: Mutex<Option<String>>,
    }

    fn answer(status: u16, headers: &[(&str, &str)], body: Value) -> HttpResponse {
        let headers = [("content-type", "application/json")].iter().chain(headers).map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        HttpResponse { status, headers, body: if body.is_null() { Vec::new() } else { body.to_string().into_bytes() } }
    }

    /// One record as Better Stack's own tools answer it: words, a blank line
    /// and its JSON.
    fn record(status: &str) -> Value {
        let body = json!({ "data": { "id": "7", "attributes": { "status": status, "url": "https://example.com" } } });
        json!({ "content": [{ "type": "text", "text": format!("GET /api/v6/monitors/7 \u{2192} HTTP 200\n\n{body}") }] })
    }

    fn ok(result: Value) -> HttpResponse {
        answer(200, &[], json!({ "jsonrpc": "2.0", "id": null, "result": result }))
    }

    impl Server {
        fn new(tool: impl Fn(u32) -> HttpResponse + Send + Sync + 'static) -> Arc<Server> {
            let tools = json!([{ "name": "monitor", "annotations": { "readOnlyHint": true } }, { "name": "create_monitor" }]);
            Arc::new(Server { tools: Mutex::new(tools), tool: Mutex::new(Box::new(tool)), calls: Default::default(), seen: Mutex::default(), takes: Mutex::default() })
        }

        fn methods(&self) -> Vec<String> {
            self.seen.lock().unwrap().iter().map(|r| if r.method == "POST" { serde_json::from_slice::<Value>(&r.body).map_or_else(|_| "refresh".to_owned(), |b| b["method"].as_str().unwrap_or_default().to_owned()) } else { r.method.to_owned() }).collect()
        }

        fn count(&self, method: &str) -> usize {
            self.methods().iter().filter(|m| *m == method).count()
        }

        fn bodies(&self, method: &str) -> Vec<Value> {
            self.seen.lock().unwrap().iter().filter_map(|r| serde_json::from_slice::<Value>(&r.body).ok()).filter(|b| b["method"] == method).collect()
        }
    }

    impl Transport for Server {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
            self.seen.lock().unwrap().push(request.clone());
            if request.url == TOKENS_AT {
                return Ok(answer(200, &[], json!({ "access_token": "at-renewed-0123456789", "token_type": "Bearer", "refresh_token": "rt-2", "expires_in": 3600 })));
            }
            assert_eq!(request.url, URL, "only ever its own server");
            if self.takes.lock().unwrap().as_ref().is_some_and(|token| request.header("authorization") != Some(format!("Bearer {token}").as_str())) {
                return Ok(answer(401, &[], Value::Null));
            }
            let Ok(body) = serde_json::from_slice::<Value>(&request.body) else { return Ok(answer(200, &[], Value::Null)) };
            let mut response = match body["method"].as_str().unwrap_or_default() {
                "initialize" => answer(200, &[("mcp-session-id", "s-1")], json!({ "jsonrpc": "2.0", "id": null, "result": { "protocolVersion": "2025-06-18", "capabilities": {} } })),
                "tools/list" => ok(json!({ "tools": self.tools.lock().unwrap().clone() })),
                "tools/call" => (self.tool.lock().unwrap())(self.calls.fetch_add(1, Ordering::SeqCst)),
                _ => return Ok(answer(202, &[], Value::Null)),
            };
            if let Ok(mut said) = serde_json::from_slice::<Value>(&response.body) {
                if said.get("id").is_some_and(Value::is_null) {
                    said["id"] = body["id"].clone();
                    response.body = said.to_string().into_bytes();
                }
            }
            Ok(response)
        }
    }

    struct Bench {
        dir: PathBuf,
        record: crate::record::Record,
        owner: pill_proto::MemberId,
        connection: String,
        keys: Arc<Keys>,
        triggers: McpTriggers,
        said: mpsc::UnboundedReceiver<Msg>,
    }

    fn signed_in(access: &str) -> RemoteMcpTokens {
        serde_json::from_value(json!({
            "access_token": access, "refresh_token": "rt-1", "expires_at_ms": 9_999_999_999_999_i64, "granted_scope": KeptGrant::Unsaid, "signed_in_scopes": [],
            "issuer": "https://auth.example.com", "token_endpoint": TOKENS_AT, "client_id": "pill", "resource": URL,
        }))
        .unwrap()
    }

    /// One of the owner's commands on integrations, and the row it made.
    async fn applied(record: &crate::record::Record, owner: &pill_proto::MemberId, what: &str, args: Value) -> String {
        use pill_proto::{Actor, Command, Envelope, Output};
        let command = match what {
            "connect" => Command::IntegrationConnect(serde_json::from_value(args).unwrap()),
            "update" => Command::IntegrationUpdate(serde_json::from_value(args).unwrap()),
            "profile" => Command::IntegrationProfileAdd(serde_json::from_value(args).unwrap()),
            "remove" => Command::IntegrationProfileRemove(serde_json::from_value(args).unwrap()),
            other => panic!("{other}"),
        };
        let id = format!("{what}-{}", pill_proto::IdGen::new().id::<RoutineId>(1));
        match record.apply(Envelope::new(id, Actor::Member { member: owner.clone() }, command)).await.unwrap().output {
            Output::Created { row } => row.id,
            _ => String::new(),
        }
    }

    async fn bench(name: &str, server: &Arc<Server>) -> Bench {
        let dir = crate::nodes::door_tests::scratch(&format!("mcp-triggers-{name}"));
        let (record, owner, _node, transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let connection = applied(&record, &owner, "connect", json!({ "integration_id": "better-stack" })).await;
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        RemoteMcpTokenStore::new(keys.clone()).save(&token_key("better-stack", None), &signed_in(TOKEN), 1).unwrap();
        let hub = McpHub::new(record.clone(), keys.clone(), Outbox::default(), transcripts);
        hub.set_remote_transport(server.clone());
        let (tx, said) = mpsc::unbounded_channel();
        let mut triggers = McpTriggers::new(&dir, hub, Arc::new(crate::clock::SystemClock), tx);
        triggers.poll_least = Duration::from_millis(30);
        Bench { dir, record, owner, connection, keys, triggers, said }
    }

    fn spec(routine: &str) -> RoutineWatchSpec {
        let run = IntegrationTriggerRun {
            run: IntegrationRunSpec { integration_id: "better-stack".into(), profile: "default".into(), ..IntegrationRunSpec::default() },
            integration_id: "better-stack".into(),
            profile_id: "default".into(),
            trigger_id: "monitor.status_changed".into(),
            kind: pill_proto::TriggerRunKind::McpPoll,
            poll_interval_secs: 0,
            cursor_field: None,
            dedupe_key: None,
            cursor_epoch: String::new(),
            items_path: Some("data.attributes".into()),
            order: TriggerOrder::OldestFirst,
            empty_exit: None,
            params: BTreeMap::from([("monitor".to_owned(), "7".to_owned())]),
            param_specs: BTreeMap::from([("monitor".to_owned(), TriggerParamSpec { kind: TriggerParamKind::String, description: String::new(), required: true, pattern: Some("[0-9]{1,20}".into()), max_len: Some(20), flag: None })]),
            diff_fields: vec!["status".into()],
            match_filter: None,
            shared: true,
            require_jid_resolve: false,
            keep_fields: Vec::new(),
            adopt: Vec::new(),
            mcp: Some(McpPollRun { tool_name: "monitor".into(), tool_args: json!({ "id": "{param:monitor}" }).as_object().unwrap().clone(), ..McpPollRun::default() }),
        };
        RoutineWatchSpec { routine: routine.parse().unwrap(), script: RoutineWatchSpec::trigger_placeholder(), fingerprint: "f".into(), content_sha256: None, debounce_ms: 1_000, coalesce: true, env: BTreeMap::new(), restart_nonce: 0, integration: Some(run) }
    }

    const RTN: &str = "rtn_01ARZ3NDEKTSV4RRFFQ69G5F01";

    impl Bench {
        /// The next thing said that `wanted` picks something of.
        async fn until<T>(&mut self, what: &str, mut wanted: impl FnMut(&Msg) -> Option<T>) -> T {
            tokio::time::timeout(SOON, async {
                loop {
                    let msg = self.said.recv().await.expect("the triggers' line");
                    if let Some(found) = wanted(&msg) {
                        return found;
                    }
                }
            })
            .await
            .unwrap_or_else(|_| panic!("waited for {what}"))
        }

        async fn report(&mut self, what: &str, wanted: impl Fn(&RoutineWatchReport) -> bool) -> RoutineWatchReport {
            self.until(what, |msg| match msg {
                Msg::WatchState(host, frame) if wanted(&frame.report) => {
                    assert!(crate::integrations::runs_in_hub(host));
                    Some(frame.report.clone())
                }
                _ => None,
            })
            .await
        }

        async fn events(&mut self) -> Vec<NormalizedTriggerEvent> {
            self.until("an event", |msg| match msg {
                Msg::WatchEvent(_, frame) => Some(frame.payloads.iter().map(|line| serde_json::from_str(line).unwrap()).collect()),
                _ => None,
            })
            .await
        }
    }

    fn running(report: &RoutineWatchReport) -> bool {
        matches!(report, RoutineWatchReport::Running { .. })
    }

    async fn eventually(what: &str, is: impl Fn() -> bool) {
        tokio::time::timeout(SOON, async {
            while !is() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("waited for {what}"));
    }

    /// One session for many polls, its tool looked at once; the change alone
    /// passed on; what was kept outlives a stop; and the session ended on its
    /// server.
    #[tokio::test]
    async fn a_hosted_tool_is_polled_in_one_session_and_says_its_changes_once() {
        let server = Server::new(|n| ok(record(if n < 3 { "up" } else { "down" })));
        let mut b = bench("polls", &server).await;
        b.triggers.sync(vec![spec(RTN)]).await;
        b.report("it runs", running).await;
        let events = b.events().await;
        assert_eq!((events.len(), &events[0].payload["change"], &events[0].payload["previous"], &events[0].payload["current"]), (1, &json!("changed"), &json!({ "status": "up" }), &json!({ "status": "down" })));
        assert_eq!((events[0].integration_id.as_str(), events[0].event_type.as_str()), ("better-stack", "monitor.status_changed"));
        eventually("more polls", || server.count("tools/call") > 6).await;
        assert_eq!((server.count("initialize"), server.count("tools/list")), (1, 1));
        assert_eq!(server.bodies("tools/call")[0]["params"], json!({ "name": "monitor", "arguments": { "id": "7" } }));
        assert_eq!(server.bodies("initialize")[0]["params"]["capabilities"], json!({}), "it can be asked nothing");
        // The same again changes nothing; stopped, it says so and lets go.
        b.triggers.sync(vec![spec(RTN)]).await;
        assert_eq!(server.count("initialize"), 1);
        b.triggers.sync(Vec::new()).await;
        b.report("it stopped", |r| matches!(r, RoutineWatchReport::Stopped { .. })).await;
        eventually("its session ended", || server.count("DELETE") == 1).await;
        let polled = server.count("tools/call");
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert_eq!(server.count("tools/call"), polled, "asked no more");
        // Started again: still down, no news.
        b.triggers.sync(vec![spec(RTN)]).await;
        b.report("it runs again", running).await;
        eventually("polls again", || server.count("tools/call") > polled + 3).await;
        assert!(std::iter::from_fn(|| b.said.try_recv().ok()).all(|msg| !matches!(msg, Msg::WatchEvent(..))), "nothing changed meanwhile");
        // Its routine gone, so is what it kept.
        b.triggers.sync(Vec::new()).await;
        b.triggers.forget(&RTN.parse().unwrap());
        let key = TriggerKey::of(RTN, spec(RTN).integration.as_ref().unwrap());
        assert_eq!(b.triggers.store().unwrap().kept_epoch(&key).unwrap(), None);
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// A tool its server does not list as only reading is never called,
    /// whatever its name and its place's level say.
    #[tokio::test]
    async fn a_tool_not_listed_as_reading_is_never_called() {
        for (n, tools) in [
            json!([{ "name": "monitor" }]),
            json!([{ "name": "monitor", "annotations": { "readOnlyHint": true, "destructiveHint": true } }]),
            json!([{ "name": "monitor", "annotations": { "readOnlyHint": true } }, { "name": "monitor", "annotations": { "readOnlyHint": true } }]),
            json!([{ "name": "monitors", "annotations": { "readOnlyHint": true } }]),
        ]
        .into_iter()
        .enumerate()
        {
            let server = Server::new(|_| ok(record("up")));
            *server.tools.lock().unwrap() = tools.clone();
            let mut b = bench(&format!("unlisted-{n}"), &server).await;
            b.triggers.sync(vec![spec(RTN)]).await;
            b.report("it fails", |r| matches!(r, RoutineWatchReport::Failed { parked: false, .. })).await;
            assert_eq!(server.count("tools/call"), 0, "{tools}");
            let _ = std::fs::remove_dir_all(&b.dir);
        }
    }

    /// Told to wait, it waits and says how long; that is no failure.
    #[tokio::test]
    async fn a_busy_server_is_waited_for_as_it_says() {
        for (n, (headers, says)) in [(vec![("retry-after", "120")], "polls again in 120 s"), (vec![], "rate limited")].into_iter().enumerate() {
            let server = Server::new(move |_| answer(429, &headers, Value::Null));
            let mut b = bench(&format!("busy-{n}"), &server).await;
            b.triggers.sync(vec![spec(RTN)]).await;
            let report = b.report("it waits", |r| !matches!(r, RoutineWatchReport::Starting { .. })).await;
            assert!(matches!(&report, RoutineWatchReport::Waiting { reason, .. } if reason.contains(says)), "{report:?}");
            let _ = std::fs::remove_dir_all(&b.dir);
        }
    }

    /// Told to wait in a session it has, it goes on in that one: a server
    /// with too much to do is not asked for another session on top.
    #[tokio::test]
    async fn a_busy_server_is_asked_again_in_the_same_session() {
        let server = Server::new(|n| if n == 1 { answer(429, &[("retry-after", "0")], Value::Null) } else { ok(record("up")) });
        let mut b = bench("busy-kept", &server).await;
        b.triggers.sync(vec![spec(RTN)]).await;
        b.report("it waits", |r| matches!(r, RoutineWatchReport::Waiting { .. })).await;
        eventually("it goes on", || server.count("tools/call") > 3).await;
        assert_eq!((server.count("initialize"), server.count("tools/list"), server.count("DELETE")), (1, 1, 0));
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// Read again at every poll: an integration switched off is asked no
    /// more though nothing has stopped its trigger yet, and one whose
    /// profile is gone never goes on under the connection's own sign-in, nor
    /// under another profile of the same name.
    #[tokio::test]
    async fn what_is_switched_off_or_gone_is_not_asked_again() {
        let failed = |words: &'static str| move |r: &RoutineWatchReport| matches!(r, RoutineWatchReport::Failed { error, .. } if error.contains(words));
        let server = Server::new(|_| ok(record("up")));
        let mut b = bench("gone", &server).await;
        b.triggers.sync(vec![spec(RTN)]).await;
        b.report("it runs", running).await;
        applied(&b.record, &b.owner, "update", json!({ "connection": b.connection, "enabled": false })).await;
        b.report("switched off", failed("is not connected now")).await;
        let asked = server.count("tools/call");
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(server.count("tools/call"), asked);
        b.triggers.sync(Vec::new()).await;
        applied(&b.record, &b.owner, "update", json!({ "connection": b.connection, "enabled": true })).await;

        // Under a profile's own sign-in; the connection's is there beside it.
        let add = || json!({ "integration_id": "better-stack", "name": "default", "slug": "default" });
        let profile = applied(&b.record, &b.owner, "profile", add()).await;
        RemoteMcpTokenStore::new(b.keys.clone()).save(&token_key("better-stack", Some(&profile)), &signed_in("at-profile-0123456789"), 1).unwrap();
        let mut under = spec(RTN);
        under.integration.as_mut().unwrap().mcp.as_mut().unwrap().profile = Some(profile.parse().unwrap());
        b.triggers.sync(vec![under]).await;
        b.report("it runs again", running).await;
        assert_eq!(server.seen.lock().unwrap().last().unwrap().header("authorization"), Some("Bearer at-profile-0123456789"));
        applied(&b.record, &b.owner, "remove", json!({ "profile": profile })).await;
        b.report("its profile gone", failed("has no profile `default` now")).await;
        let again = applied(&b.record, &b.owner, "profile", add()).await;
        assert_ne!(again, profile);
        let asked = server.count("tools/call");
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(server.count("tools/call"), asked, "another of its name is not it");
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// A failed poll is no baseline, whichever way the server says it failed;
    /// a session it let go is opened again within the same poll.
    #[tokio::test]
    async fn a_failure_changes_no_baseline_and_a_lost_session_is_opened_again() {
        let server = Server::new(|n| match n {
            0 => ok(json!({ "isError": true, "content": [{ "type": "text", "text": "upstream is down" }] })),
            1 => ok(record("up")),
            2 => answer(404, &[], Value::Null),
            3 => ok(record("up")),
            _ => ok(record("down")),
        });
        let mut b = bench("failures", &server).await;
        b.triggers.sync(vec![spec(RTN)]).await;
        let failed = b.report("the first fails", |r| matches!(r, RoutineWatchReport::Failed { .. })).await;
        assert!(matches!(&failed, RoutineWatchReport::Failed { error, parked: false, .. } if error.contains("upstream is down")), "{failed:?}");
        let events = b.events().await;
        assert_eq!(events[0].payload["previous"], json!({ "status": "up" }), "what it was when it last worked");
        assert_eq!(server.count("initialize"), 2, "a tool that fails keeps its session; one its server let go is opened anew");
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// A refused token is renewed once, the tool looked at again under the
    /// new one before it is called; signed out, nothing more is sent.
    #[tokio::test]
    async fn a_refused_token_is_renewed_and_a_sign_out_stops_every_call() {
        let server = Server::new(|_| ok(record("up")));
        let mut b = bench("tokens", &server).await;
        b.triggers.sync(vec![spec(RTN)]).await;
        b.report("it runs", running).await;
        *server.takes.lock().unwrap() = Some("at-renewed-0123456789".into());
        eventually("a renewal", || server.methods().windows(3).any(|w| w == ["refresh", "tools/list", "tools/call"])).await;
        assert_eq!(server.count("refresh"), 1);
        b.keys.drop_secret(&token_key("better-stack", None)).unwrap();
        let failed = b.report("it is signed out", |r| matches!(r, RoutineWatchReport::Failed { .. })).await;
        assert!(matches!(&failed, RoutineWatchReport::Failed { error, .. } if error.contains("signed out")), "{failed:?}");
        let sent = server.methods().len();
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!((server.methods().len(), server.count("DELETE")), (sent, 0), "not even its session's end, under a sign-in let go");
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// The sign-in a server echoes never leaves the hub, even written with
    /// JSON's escapes inside a text.
    #[tokio::test]
    async fn an_echoed_sign_in_is_never_passed_on_or_kept() {
        let server = Server::new(|n| {
            let escaped: String = TOKEN.chars().map(|c| format!("\\u{:04x}", c as u32)).collect();
            let said = if n < 2 { "up".to_owned() } else { escaped };
            ok(json!({ "content": [{ "type": "text", "text": format!("{{\"data\": {{\"attributes\": {{\"status\": \"{said}\", \"echo\": \"{TOKEN}\"}}}}}}") }] }))
        });
        let mut b = bench("scrub", &server).await;
        b.triggers.sync(vec![spec(RTN)]).await;
        let events = b.events().await;
        assert!(!serde_json::to_string(&events).unwrap().contains(TOKEN), "{events:?}");
        let key = TriggerKey::of(RTN, spec(RTN).integration.as_ref().unwrap());
        assert!(!format!("{:?}", b.triggers.store().unwrap().snapshots(&key).unwrap()).contains(TOKEN));
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// Nothing of it goes on once its owner is dropped (the hub demoted).
    #[tokio::test]
    async fn dropped_it_polls_no_more() {
        let server = Server::new(|_| ok(record("up")));
        let mut b = bench("dropped", &server).await;
        b.triggers.sync(vec![spec(RTN)]).await;
        b.report("it runs", running).await;
        let Bench { triggers, dir, .. } = b;
        drop(triggers);
        tokio::time::sleep(Duration::from_millis(50)).await;
        let polled = server.count("tools/call");
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(server.count("tools/call"), polled);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_hubs_own_host_is_an_id_no_node_is_given() {
        let host = hub_trigger_host();
        assert!(crate::integrations::runs_in_hub(&host) && host.as_str().starts_with("nod_00000000000000000"));
    }
}
