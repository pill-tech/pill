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
//!   backing off and parking. A store that cannot be opened is tried again
//!   for as long as its trigger runs ([`opened`]).
//! - **One server never holds up the rest.** At most [`POLLS_AT_ONCE`] polls
//!   are made at once, and [`POLLS_AT_ONCE_PER_SERVER`] of one server's,
//!   whichever profile's: one that hangs keeps only its own waiting.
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
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pill_proto::integrations_exec::{check_polled_tool, McpPollRun, EXEC_OUTPUT_MOST};
use pill_proto::wire::{IntegrationTriggerRun, RoutineWatchEventFrame, RoutineWatchSpec, RoutineWatchStateFrame};
use pill_proto::{debounce_or_default, truncate_utf8, Millis, RoutineId, RoutineWatchReport, ROUTINE_ERROR_MAX, TRIGGER_POLL_LEAST_SECS, TRIGGER_POLL_TIMEOUT_MS};
use pill_trigger_engine::{adopt, begin, check_run, poll_until, poll_wait, take_tool_result, tool_args_of, Batch, Pace, PollMiss, PollRefusal, Poller, PollerState, TriggerKey, TriggerStore, SHARED_GATHER};
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot, Semaphore};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::clock::Clock;
use crate::integrations::hub_trigger_host;
use crate::mcp_proxy::{remote_policy, take_page, McpHub, RemotePlan, Renewal, HYDRATE_PAGES_MOST, SIGNED_OUT};
use crate::remote_mcp::{failure, McpEra, McpMessage, McpPosted, PostFailure, RemoteMcpTokens, SharedTransport, VersionsNamed};
use crate::routines::Msg;

/// How long one session with a hosted server is kept between a trigger's
/// polls before it is opened anew.
const SESSION_MOST: Duration = Duration::from_secs(10 * 60);
/// The most polls of hosted servers made at once, over every trigger.
const POLLS_AT_ONCE: usize = 16;
/// The most of them made of one server at once, over every profile.
const POLLS_AT_ONCE_PER_SERVER: usize = 4;

/// What a trigger's poll is given up on for: the server asked the person.
const ASKED_THE_PERSON: &str = "its server asked for the person's answer, and a trigger's poll has nobody to give it";

/// The same where its server's list is not read to its end.
const TOO_MANY_TOOLS: &str = "its server lists more tools than a trigger's poll reads, so its tool cannot be checked";

/// The hub's own triggers, as they run.
pub(crate) struct McpTriggers {
    kept: Arc<Kept>,
    mcp: Arc<McpHub>,
    clock: Arc<dyn Clock>,
    tx: mpsc::UnboundedSender<Msg>,
    running: HashMap<RoutineId, Running>,
    at_once: Arc<Semaphore>,
    /// Each polled server's own share of them ([`server_of`]).
    per_server: HashMap<(String, String), Arc<Semaphore>>,
    /// The last instance given out: larger each time, over restarts too.
    last_instance: u64,
    /// The least a poll waits between two ([`TRIGGER_POLL_LEAST_SECS`];
    /// shorter in tests).
    poll_least: Duration,
}

/// What the hub's triggers keep, and where.
struct Kept {
    data: PathBuf,
    clock: Arc<dyn Clock>,
    held: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    /// Opened when a trigger first runs; tried again after a failure.
    store: Option<Arc<TriggerStore>>,
    /// The triggers that go on from another's ([`adopt`]), for as long as no
    /// store opened: taken over as it does, before anything reads it.
    owed: Vec<(RoutineId, IntegrationTriggerRun)>,
}

impl Kept {
    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn store(&self) -> Result<Arc<TriggerStore>, String> {
        self.store_in(&mut self.held())
    }

    fn store_in(&self, held: &mut Held) -> Result<Arc<TriggerStore>, String> {
        let store = match &held.store {
            Some(store) => store.clone(),
            None => {
                let store = Arc::new(TriggerStore::open(&self.data)?);
                if let Err(why) = store.prune_unused(self.clock.now()) {
                    eprintln!("pill-hub: triggers' state unused for long was not forgotten: {why}");
                }
                held.store = Some(store.clone());
                store
            }
        };
        for (routine, run) in held.owed.drain(..) {
            if let Err(why) = adopt(&store, routine.as_str(), &run, self.clock.now()) {
                eprintln!("pill-hub: what a trigger kept could not be taken over; it starts afresh: {why}");
            }
        }
        Ok(store)
    }

    /// What the triggers about to start (`starting`) go on from is taken
    /// over, now or as the store opens; one owed since before only where it
    /// still `runs`.
    fn take_over(&self, starting: Vec<(RoutineId, IntegrationTriggerRun)>, runs: impl Fn(&RoutineId) -> bool) {
        let mut held = self.held();
        held.owed.retain(|(routine, _)| runs(routine));
        if starting.is_empty() {
            return;
        }
        held.owed.extend(starting);
        if let Err(why) = self.store_in(&mut held) {
            eprintln!("pill-hub: what a trigger kept is taken over once its store opens: {why}");
        }
    }
}

/// The store, once it opens: tried again as a poll that fails is, saying so
/// each time, but never parked. It is this machine's own (a full disk, a file
/// held elsewhere), and nobody else is asked anything. None once `stopped`.
async fn opened(kept: &Arc<Kept>, says: &Says, interval: Duration, backoff: &(dyn Fn(u32) -> Duration + Send + Sync), stopped: &mut (impl Future<Output = ()> + Unpin)) -> Option<Arc<TriggerStore>> {
    let mut attempt = 0;
    loop {
        let opening = kept.clone();
        let why = match tokio::task::spawn_blocking(move || opening.store()).await {
            Ok(Ok(store)) => return Some(store),
            Ok(Err(why)) => why,
            Err(_) => "the trigger's state could not be opened".to_owned(),
        };
        attempt += 1;
        says.state(RoutineWatchReport::Failed { node: hub_trigger_host(), error: error_text(&why), parked: false }, false);
        tokio::select! {
            biased;
            () = &mut *stopped => return None,
            () = tokio::time::sleep(poll_wait(backoff, attempt, interval, "")) => {}
        }
    }
}

/// The server a trigger polls: its integration and which of its servers, so
/// that every profile of one is held to one share.
fn server_of(run: &IntegrationTriggerRun) -> (String, String) {
    (run.integration_id.clone(), run.mcp.as_ref().and_then(|call| call.server_id.clone()).unwrap_or_else(|| "default".to_owned()))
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
        let kept = Arc::new(Kept { data: data.to_path_buf(), clock: clock.clone(), held: Mutex::default() });
        McpTriggers { kept, mcp, clock, tx, running: HashMap::new(), at_once: Arc::new(Semaphore::new(POLLS_AT_ONCE)), per_server: HashMap::new(), last_instance: 0, poll_least: Duration::from_secs(TRIGGER_POLL_LEAST_SECS) }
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
        let adopting = starting.iter().filter_map(|(_, spec)| spec.integration.as_ref().filter(|run| !run.adopt.is_empty()).map(|run| (spec.routine.clone(), run.clone()))).collect();
        self.kept.take_over(adopting, |routine| self.running.contains_key(routine));
        // A server nobody polls now has no share to keep.
        self.per_server.retain(|_, share| Arc::strong_count(share) > 1);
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

    fn start(&mut self, spec: RoutineWatchSpec, says: Says) -> Result<(oneshot::Sender<()>, JoinHandle<()>), String> {
        let run = spec.integration.ok_or("no integration trigger to run")?;
        if run.mcp.is_none() {
            return Err("only a trigger that polls an MCP server's tool runs in the hub".into());
        }
        check_run(&run)?;
        let kept = self.kept.clone();
        let its_server = self.per_server.entry(server_of(&run)).or_insert_with(|| Arc::new(Semaphore::new(POLLS_AT_ONCE_PER_SERVER))).clone();
        let interval = Duration::from_secs(run.poll_interval_secs).max(self.poll_least);
        let batch = if run.shared { Batch::whole(SHARED_GATHER) } else { Batch::new(Duration::from_millis(debounce_or_default(Some(spec.debounce_ms))), spec.coalesce) };
        let key = TriggerKey::of(spec.routine.as_str(), &run);
        let (mcp, clock, at_once) = (self.mcp.clone(), self.clock.clone(), self.at_once.clone());
        let (stop, stopped) = oneshot::channel::<()>();
        let task = tokio::spawn(async move {
            // Let go with no word, it is aborted ([`Running`]).
            let mut stopped = Box::pin(async move {
                if stopped.await.is_err() {
                    std::future::pending::<()>().await;
                }
            });
            let backoff = |attempt: u32| Duration::from_millis(u64::try_from(pill_proto::watch_backoff(attempt)).unwrap_or_default());
            if let Some(store) = opened(&kept, &says, interval, &backoff, &mut stopped).await {
                let mut poller = HubPoller { mcp, clock, its_server, at_once, store, key, run, says: says.clone(), seq: 0, session: None };
                poll_until(&mut poller, Pace { interval, every: interval, backoff: &backoff }, batch, stopped).await;
            }
            says.state(RoutineWatchReport::Stopped { reason: None }, false);
        });
        Ok((stop, task))
    }

    /// Forgets what was kept for a routine that is gone.
    pub(crate) fn forget(&self, routine: &RoutineId) {
        if let Err(why) = self.kept.store().and_then(|store| store.clear_routine(routine.as_str())) {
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
    its_server: Arc<Semaphore>,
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
        // Its server's share first: one waiting on a server that hangs holds
        // nothing another's needs.
        let _its = self.its_server.clone().acquire_owned().await.map_err(|_| PollMiss::Failed("the hub is stopping".into()))?;
        let _one = self.at_once.clone().acquire_owned().await.map_err(|_| PollMiss::Failed("the hub is stopping".into()))?;
        let deadline = Instant::now() + Duration::from_millis(TRIGGER_POLL_TIMEOUT_MS);
        let answered = call_tool(&self.mcp, &self.run, &args, &mut self.session, deadline).await;
        let (result, secrets) = match answered {
            Ok(answered) => answered,
            Err(why) => {
                let miss = why.miss(&self.run);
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
async fn call_tool(mcp: &Arc<McpHub>, run: &IntegrationTriggerRun, args: &serde_json::Map<String, Value>, kept: &mut Option<HostedSession>, deadline: Instant) -> Result<(Value, Vec<String>), PollRefusal> {
    let call = run.mcp.as_ref().ok_or_else(|| PollRefusal::ours("the trigger names no tool to call"))?;
    let plan = mcp.poll_plan(run).await.map_err(PollRefusal::ours)?;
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
            Err(Asked::Gone) => return Err(PollRefusal::ours("its server ended the session before it answered")),
            Err(Asked::Renewed) => return Err(PollRefusal::ours(SIGNED_OUT)),
            Err(Asked::OtherEra { why, .. }) => return Err(PollRefusal::ours(why)),
            Err(Asked::Refused(why)) => return Err(why),
            Ok(result) => return Ok((result, session.secrets.clone())),
        }
    }
    Err(PollRefusal::ours("its server ended the session before it answered"))
}

fn renewal_miss(why: Renewal) -> PollRefusal {
    const AWAY: &str = "its sign-in could not be renewed just now";
    match why {
        Renewal::SignedOut(_) => PollRefusal::ours(SIGNED_OUT),
        Renewal::Away(why) | Renewal::Waiting { why, .. } => PollRefusal::theirs(format!("{AWAY}: {why}"), AWAY),
    }
}

/// How a message in a session went unanswered.
enum Asked {
    /// The session is no longer its server's (`404`), or no longer in a
    /// revision it speaks.
    Gone,
    /// A call was refused its token (`401`), which was renewed: not sent
    /// again before the tool is held to the new sign-in.
    Renewed,
    /// An `initialize` refused for its version by a server that may speak
    /// 2026-07-28: `named`, it says it does.
    OtherEra { why: String, named: bool },
    Refused(PollRefusal),
}

fn failed(why: impl Into<String>) -> Asked {
    Asked::Refused(PollRefusal::ours(why))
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
    era: McpEra,
    opened: Instant,
    /// The tool was held to what the server lists, under this sign-in.
    checked: bool,
    /// It, as listed then.
    tool: Vec<Value>,
    asked: u64,
    unattended: Unattended,
}

impl HostedSession {
    async fn open(mcp: &Arc<McpHub>, plan: RemotePlan, tokens: Option<RemoteMcpTokens>, deadline: Instant) -> Result<HostedSession, PollRefusal> {
        let transport = mcp.transport().ok_or_else(|| PollRefusal::ours("the hub has no HTTPS client for hosted servers"))?;
        let secrets = tokens.as_ref().map(RemoteMcpTokens::secrets).unwrap_or_default();
        let mut session = HostedSession { mcp: mcp.clone(), plan, transport, tokens, secrets, id: None, protocol: None, era: McpEra::Legacy, opened: Instant::now(), checked: false, tool: Vec::new(), asked: 0, unattended: Unattended::default() };
        let hello = json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "pill-hub-trigger", "version": env!("CARGO_PKG_VERSION") } });
        let missed = |asked: Asked| match asked {
            Asked::Gone => PollRefusal::ours("its server is not at its address"),
            Asked::Renewed => PollRefusal::ours(SIGNED_OUT),
            Asked::OtherEra { why, .. } => PollRefusal::ours(why),
            Asked::Refused(why) => why,
        };
        let opened = match session.ask("initialize", hello, deadline).await {
            // It speaks 2026-07-28: nothing to open, or end.
            Err(Asked::OtherEra { why, named }) => {
                session.era = McpEra::Stateless2026;
                if !named {
                    match session.ask(crate::remote_mcp::DISCOVER, json!({}), deadline).await {
                        Ok(said) if crate::remote_mcp::names_stateless_in(&said) => {}
                        // It is there, and speaks neither: why it refused to
                        // be opened says more.
                        Ok(_) | Err(Asked::Gone) => return Err(PollRefusal::ours(why)),
                        Err(asked) => return Err(missed(asked)),
                    }
                }
                return Ok(session);
            }
            opened => opened.map_err(missed)?,
        };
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
    /// under this sign-in, and only reading. A server that lists more than
    /// [`HYDRATE_PAGES_MOST`] pages, or as many tools or bytes of them as
    /// [`take_page`] keeps, has none polled.
    async fn check(&mut self, call: &McpPollRun, deadline: Instant) -> Result<(), Asked> {
        let mut given: Vec<Value> = Vec::new();
        let (mut full, mut bytes) = (false, 0usize);
        let mut cursor: Option<Value> = None;
        for _ in 0..HYDRATE_PAGES_MOST {
            let params = cursor.as_ref().map_or_else(|| json!({}), |cursor| json!({ "cursor": cursor }));
            let listed = self.ask("tools/list", params, deadline).await?;
            full = take_page(&mut given, &mut bytes, &listed);
            cursor = crate::remote_mcp::next_cursor(&listed);
            if cursor.is_none() || full {
                break;
            }
        }
        // Read in part, it says nothing of what is past the end: the same
        // tool listed again, as something else.
        if cursor.is_some() || full {
            return Err(failed(TOO_MANY_TOOLS));
        }
        let tools = given;
        crate::remote_mcp::authorize_tool_call(&call.tool_name, &tools, &remote_policy(&self.plan, self.tokens.as_ref()).speaking(self.era)).map_err(failed)?;
        check_polled_tool(call, &tools).map_err(failed)?;
        self.tool = tools.iter().filter(|tool| tool.get("name").and_then(Value::as_str) == Some(call.tool_name.as_str())).cloned().collect();
        self.checked = true;
        Ok(())
    }

    /// One request, and its result.
    async fn ask(&mut self, method: &str, params: Value, deadline: Instant) -> Result<Value, Asked> {
        self.asked += 1;
        let id = format!("pill-trigger-{}", self.asked);
        let posted = self.post(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }), deadline).await?;
        match posted.refused_code() {
            // It no longer speaks 2026-07-28: opened again, as a session it
            // let go of is.
            Some(crate::remote_mcp::UNSUPPORTED_VERSION) => return Err(Asked::Gone),
            // Its tool asks for other headers than as listed.
            Some(crate::remote_mcp::HEADER_MISMATCH) => self.checked = false,
            _ => {}
        }
        if method == "initialize" {
            self.id = posted.session_id.clone();
        }
        let eliciting = |m: &Value| m.get("method").and_then(Value::as_str) == Some("elicitation/create");
        if self.unattended.asked.swap(false, Ordering::SeqCst) || posted.notices.iter().chain(&posted.answers).any(eliciting) {
            return Err(failed(ASKED_THE_PERSON));
        }
        let answer = posted.answers.into_iter().find(|answer| answer.get("id").and_then(Value::as_str) == Some(id.as_str()));
        let Some(mut answer) = answer else { return Err(failed(format!("its server gave no answer to `{method}`"))) };
        if !self.era.settles(&answer) {
            return Err(failed(ASKED_THE_PERSON));
        }
        crate::remote_mcp::scrub_secrets(&mut answer, &self.secrets);
        if let Some(error) = answer.get("error") {
            let said = error.get("message").and_then(Value::as_str).unwrap_or("no reason given");
            let said = format!("`{method}` failed: {} ({})", truncate_utf8(said, ROUTINE_ERROR_MAX / 2).0, error.get("code").and_then(Value::as_i64).unwrap_or_default());
            return Err(Asked::Refused(PollRefusal::theirs(said, &format!("`{method}` failed"))));
        }
        answer.get_mut("result").map(Value::take).filter(Value::is_object).ok_or_else(|| failed(format!("its server gave no result to `{method}`")))
    }

    /// One message under the sign-in now, by `deadline`; refused its token
    /// (`401`), renewed once and sent once more, but for a call of a tool
    /// ([`Asked::Renewed`]).
    async fn post(&mut self, message: &Value, deadline: Instant) -> Result<McpPosted, Asked> {
        let mut renewed = false;
        let mirrored = self.era.mirrored(&self.tool, message).map_err(failed)?;
        let wired = self.era.dressed(message, &crate::remote_mcp::client_info("pill-hub-trigger"), false);
        loop {
            let bearer = self.tokens.as_ref().map(|tokens| tokens.access_token.clone());
            let wired = McpMessage::mirroring(&wired, &mirrored);
            let sent = tokio::time::timeout_at(deadline, crate::remote_mcp::mcp_post_answering(&self.transport, &self.plan.url, self.plan.auth.credential(bearer.as_deref()), &self.plan.headers, self.id.as_deref(), self.protocol.as_deref(), wired, EXEC_OUTPUT_MOST, &self.unattended)).await;
            let posted = match sent {
                Err(_) => return Err(failed("its server took too long to answer")),
                Ok(Err(why)) if message.get("id").is_some() && matches!(failure::versions_named(&why), Some(VersionsNamed::Stateless | VersionsNamed::Unsaid)) => {
                    // Come to speak it alone since the session was opened.
                    if message.get("method").and_then(Value::as_str) != Some("initialize") {
                        return Err(Asked::Gone);
                    }
                    let named = failure::versions_named(&why) == Some(VersionsNamed::Stateless);
                    return Err(Asked::OtherEra { why, named });
                }
                Ok(Err(why)) => return Err(Asked::Refused(self.unanswered(&why))),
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
            let fresh = self.mcp.renew_detached(&self.plan, Some(bearer.unwrap_or_default()), deadline).await.map_err(|why| Asked::Refused(renewal_miss(why)))?;
            self.signed_in_as(Some(fresh));
            if message.get("method").and_then(Value::as_str) == Some("tools/call") {
                self.checked = false;
                return Err(Asked::Renewed);
            }
        }
    }

    /// Why a message got no answer: too busy now (`429`, or a `503` that says
    /// how long to wait) is told to wait.
    fn unanswered(&self, why: &str) -> PollRefusal {
        let wait = self.unattended.retry_after.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take().filter(|secs| !secs.is_empty() && secs.bytes().all(|b| b.is_ascii_digit()));
        match (PostFailure::of(why), wait) {
            (PostFailure::Status(status @ (429 | 503)), Some(secs)) => PollRefusal::ours(format!("its server answered {status}, Retry-After: {secs}")).waits(),
            (PostFailure::Status(429), None) => PollRefusal::ours("its server answered 429").waits(),
            // Not one of the ways a message is known to fail: whose words it
            // is in is not known.
            (PostFailure::Refused, _) => PollRefusal::theirs(why, "its server could not be asked"),
            _ => PollRefusal::ours(why),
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
    /// Another hosted integration's server (Linear's).
    const ELSEWHERE: &str = "https://mcp.linear.app/mcp";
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
        /// Never answers a call at [`URL`]; [`ELSEWHERE`] does.
        hangs: AtomicBool,
        /// The `nextCursor` its list of tools ends with.
        next: Mutex<Value>,
        /// How many pages its list has: `tools`, then the rest with nothing
        /// new, each described in `wordy` bytes.
        pages: std::sync::atomic::AtomicU64,
        wordy: std::sync::atomic::AtomicUsize,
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
            Arc::new(Server { tools: Mutex::new(tools), next: Mutex::default(), tool: Mutex::new(Box::new(tool)), calls: Default::default(), seen: Mutex::default(), takes: Mutex::default(), hangs: AtomicBool::new(false), pages: std::sync::atomic::AtomicU64::new(1), wordy: Default::default() })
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
            assert!([URL, ELSEWHERE].contains(&request.url.as_str()), "only ever its own server: {}", request.url);
            if self.takes.lock().unwrap().as_ref().is_some_and(|token| request.header("authorization") != Some(format!("Bearer {token}").as_str())) {
                return Ok(answer(401, &[], Value::Null));
            }
            let Ok(body) = serde_json::from_slice::<Value>(&request.body) else { return Ok(answer(200, &[], Value::Null)) };
            if self.hangs.load(Ordering::SeqCst) && request.url == URL && body["method"] == "tools/call" {
                std::future::pending::<()>().await;
            }
            let mut response = match body["method"].as_str().unwrap_or_default() {
                "initialize" => answer(200, &[("mcp-session-id", "s-1")], json!({ "jsonrpc": "2.0", "id": null, "result": { "protocolVersion": "2025-06-18", "capabilities": {} } })),
                "tools/list" => {
                    let page = body["params"]["cursor"].as_u64().unwrap_or(0);
                    let tools = if page == 0 { self.tools.lock().unwrap().clone() } else { json!([{ "name": format!("t{page}"), "description": "x".repeat(self.wordy.load(Ordering::SeqCst)) }]) };
                    let next = if page + 1 < self.pages.load(Ordering::SeqCst) { json!(page + 1) } else { self.next.lock().unwrap().clone() };
                    ok(json!({ "tools": tools, "nextCursor": next }))
                }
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

    async fn bench<T: Transport + Send + Sync + 'static>(name: &str, server: &Arc<T>) -> Bench {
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
            how: Default::default(),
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
        assert_eq!(b.triggers.kept.store().unwrap().kept_epoch(&key).unwrap(), None);
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// A server that ends its list with an empty `nextCursor` is asked for no
    /// further: the same page again would list the tool twice, and a tool
    /// listed twice is never called.
    #[tokio::test]
    async fn a_list_ended_with_an_empty_cursor_is_read_once() {
        let server = Server::new(|_| ok(record("up")));
        *server.next.lock().unwrap() = json!("");
        let mut b = bench("empty-cursor", &server).await;
        b.triggers.sync(vec![spec(RTN)]).await;
        b.report("it runs", running).await;
        eventually("it polls", || server.count("tools/call") > 2).await;
        assert_eq!(server.count("tools/list"), 1);
        b.triggers.sync(Vec::new()).await;
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// A server that speaks 2026-07-28 alone is polled as any other, its
    /// tool listed once, with no session opened or ended; one that asks the
    /// person something is given up on, never answered.
    #[tokio::test]
    async fn a_stateless_server_is_polled() {
        use crate::remote_mcp::strict::Strict;
        let monitor = || vec![vec![json!({ "name": "other" })], vec![json!({ "name": "monitor", "annotations": { "readOnlyHint": true }, "inputSchema": { "type": "object", "properties": { "id": { "type": "string", "x-mcp-header": "Monitor" } } } })]];
        for names in [true, false] {
            let mut server = Strict::new(monitor(), |_, n| record(if n < 3 { "up" } else { "down" }));
            server.names = names;
            let server = Arc::new(server);
            let mut b = bench(&format!("stateless-{names}"), &server).await;
            b.triggers.sync(vec![spec(RTN)]).await;
            b.report("it runs", running).await;
            assert_eq!(b.events().await[0].payload["current"], json!({ "status": "down" }));
            b.triggers.sync(Vec::new()).await;
            b.report("it stopped", |r| matches!(r, RoutineWatchReport::Stopped { .. })).await;
            tokio::time::sleep(Duration::from_millis(50)).await;
            assert_eq!((server.bodies("initialize").len(), server.bodies("server/discover").len(), server.bodies("tools/list").len()), (1, usize::from(!names), 2));
            server.assert_stateless(|_| false);
            let _ = std::fs::remove_dir_all(&b.dir);
        }
        for asks in [json!({ "resultType": "input_required", "requestState": "s" }), json!({ "resultType": "input_required", "inputRequests": { "a": { "method": "elicitation/create", "params": { "message": "?" } } } })] {
            let server = Arc::new(Strict::new(monitor(), move |_, _| asks.clone()));
            let mut b = bench("stateless-asks", &server).await;
            b.triggers.sync(vec![spec(RTN)]).await;
            let failed = b.report("it fails", |r| matches!(r, RoutineWatchReport::Failed { .. })).await;
            assert!(matches!(&failed, RoutineWatchReport::Failed { error, .. } if error.contains(ASKED_THE_PERSON)), "{failed:?}");
            let _ = std::fs::remove_dir_all(&b.dir);
        }
    }

    /// A server that stops speaking the revision its session is in is opened
    /// again within the same poll, either way round; one whose tool asks for
    /// other headers than as listed has it listed again.
    #[tokio::test]
    async fn a_session_whose_server_moved_on_is_opened_again() {
        use crate::remote_mcp::strict::Strict;
        let monitor = |marked: bool| {
            let zone = if marked { json!({ "type": "string", "x-mcp-header": "Zone" }) } else { json!({ "type": "string" }) };
            vec![vec![json!({ "name": "monitor", "annotations": { "readOnlyHint": true }, "inputSchema": { "type": "object", "properties": { "zone": zone } } })]]
        };
        let server = Arc::new(Strict::new(monitor(false), |_, _| record("up")));
        let b = bench("stateless-moved", &server).await;
        let run = spec(RTN).integration.unwrap();
        let args = json!({ "zone": "a" }).as_object().unwrap().clone();
        let mut kept: Option<HostedSession> = None;
        let poll = async |kept: &mut Option<HostedSession>| call_tool(&b.triggers.mcp, &run, &args, kept, Instant::now() + SOON).await;
        assert!(poll(&mut kept).await.is_ok());

        *server.pages.lock().unwrap() = monitor(true);
        assert!(matches!(poll(&mut kept).await.map_err(|why| why.miss(&run)), Err(PollMiss::Failed(why)) if why.contains("-32020")));
        assert!(!kept.as_ref().unwrap().checked);
        assert!(poll(&mut kept).await.is_ok(), "listed again");
        assert_eq!((server.bodies("initialize").len(), server.bodies("tools/list").len()), (1, 2));

        server.turns.lock().unwrap().push_back(Some(Strict::unspoken()));
        assert!(poll(&mut kept).await.is_ok(), "opened again");
        assert_eq!(server.bodies("initialize").len(), 2);

        // One opened the older way, before its server moved on.
        let session = kept.as_mut().unwrap();
        (session.era, session.protocol) = (McpEra::Legacy, Some("2025-06-18".into()));
        assert!(poll(&mut kept).await.is_ok(), "opened again");
        assert!(kept.as_ref().unwrap().era.stateless());
        assert_eq!(server.bodies("initialize").len(), 3);
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// A server that refuses every version, naming none it speaks, is said to
    /// have, by that refusal's code: it is at its address.
    #[tokio::test]
    async fn a_server_that_speaks_no_revision_is_said_to_refuse_it() {
        use crate::remote_mcp::strict::{Strict, ECHOED};
        let mut server = Strict::new(vec![vec![json!({ "name": "monitor", "annotations": { "readOnlyHint": true } })]], |_, _| record("up"));
        server.names = false;
        server.reverted.store(true, Ordering::SeqCst);
        let server = Arc::new(server);
        let b = bench("stateless-neither", &server).await;
        let run = spec(RTN).integration.unwrap();
        let Err(why) = call_tool(&b.triggers.mcp, &run, &serde_json::Map::new(), &mut None, Instant::now() + SOON).await else { panic!("called") };
        assert!(matches!(why.miss(&run), PollMiss::Failed(why) if why.contains("-32022") && !why.contains("not at its address") && !why.contains(ECHOED)));
        assert_eq!(server.methods(), ["initialize", "server/discover"]);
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

    /// `78847` M2: a list not read to its end (its pages, its tools or their
    /// bytes past what is read) may list the tool again as something else past
    /// that, so nothing on it is called. One read whole is, however many pages.
    #[tokio::test]
    async fn a_list_cut_short_lets_no_tool_be_called() {
        let monitor = json!({ "name": "monitor", "annotations": { "readOnlyHint": true } });
        let most = HYDRATE_PAGES_MOST as u64;
        let many: Vec<Value> = std::iter::once(monitor.clone()).chain((0..crate::mcp_proxy::TOOLS_KEPT_MOST).map(|n| json!({ "name": format!("u{n}") }))).collect();
        // Each page is within what a poll reads of one answer: two are within
        // the bytes kept, three past them.
        const WORDY: usize = 3 * 1024 * 1024;
        const { assert!(WORDY < EXEC_OUTPUT_MOST - 1024 && 2 * WORDY < crate::mcp_proxy::TOOLS_CACHE_BYTES_MOST - 1024 && 3 * WORDY > crate::mcp_proxy::TOOLS_CACHE_BYTES_MOST) };
        let long = vec![monitor.clone(), json!({ "name": "long", "description": "x".repeat(WORDY) })];
        for (what, pages, wordy, tools, polled) in [("pages", most + 1, 0, vec![monitor.clone()], false), ("tools", 1, 0, many, false), ("bytes", 3, WORDY, long.clone(), false), ("long", 2, WORDY, long, true), ("whole", most, 0, vec![monitor], true)] {
            let server = Server::new(|_| ok(record("up")));
            server.pages.store(pages, Ordering::SeqCst);
            server.wordy.store(wordy, Ordering::SeqCst);
            *server.tools.lock().unwrap() = json!(tools);
            let mut b = bench(&format!("cut-{what}"), &server).await;
            b.triggers.sync(vec![spec(RTN)]).await;
            let report = b.report("how it goes", |r| !matches!(r, RoutineWatchReport::Starting { .. })).await;
            match &report {
                RoutineWatchReport::Failed { error, .. } => assert!(!polled && error.contains("more tools than a trigger's poll reads"), "{what}: {report:?}"),
                _ => assert!(polled && running(&report), "{what}: {report:?}"),
            }
            assert_eq!(server.count("tools/call") > 0, polled, "{what}");
            let _ = std::fs::remove_dir_all(&b.dir);
        }
    }

    /// What a server says of a failure is told apart from what the hub says of
    /// it by who made it: with only some fields to be read, never said again.
    #[tokio::test]
    async fn a_servers_own_words_are_withheld_where_only_some_fields_may_be_read() {
        const ITS: &str = "no such env=tok_live_1 ` failed: (stderr: x)";
        for (n, (bound, says)) in [(true, "`tools/call` failed: what it said is not kept"), (false, ITS)].into_iter().enumerate() {
            let server = Server::new(|_| answer(200, &[], json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32000, "message": ITS } })));
            let mut b = bench(&format!("withheld-{n}"), &server).await;
            let mut one = spec(RTN);
            if bound {
                one.integration.as_mut().unwrap().how.field_allowlist = vec!["status".into()];
            }
            b.triggers.sync(vec![one]).await;
            let report = b.report("it fails", |r| matches!(r, RoutineWatchReport::Failed { .. })).await;
            assert!(matches!(&report, RoutineWatchReport::Failed { error, .. } if error.contains(says) && error.contains("tok_live") != bound), "{report:?}");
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
        assert!(!format!("{:?}", b.triggers.kept.store().unwrap().snapshots(&key).unwrap()).contains(TOKEN));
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

    /// A hosted server that hangs keeps its own triggers waiting, whichever
    /// profile's they are, and nobody else's: those past its share hold none
    /// of the hub's.
    #[tokio::test]
    async fn a_server_that_hangs_holds_up_no_other() {
        let server = Server::new(|_| ok(record("up")));
        server.hangs.store(true, Ordering::SeqCst);
        let mut b = bench("hung", &server).await;
        let profile = applied(&b.record, &b.owner, "profile", json!({ "integration_id": "better-stack", "name": "default", "slug": "default" })).await;
        applied(&b.record, &b.owner, "connect", json!({ "integration_id": "linear" })).await;
        let tokens = RemoteMcpTokenStore::new(b.keys.clone());
        tokens.save(&token_key("better-stack", Some(&profile)), &signed_in("at-profile-0123456789"), 1).unwrap();
        let mut its_own = signed_in("at-linear-0123456789");
        its_own.resource = ELSEWHERE.into();
        tokens.save(&token_key("linear", None), &its_own, 1).unwrap();
        // More than the hub polls at once, on two profiles of it by turns.
        let mut watches: Vec<RoutineWatchSpec> = (0..POLLS_AT_ONCE + 4)
            .map(|n| {
                let mut one = spec(&format!("rtn_01ARZ3NDEKTSV4RRFFQ69G5G{n:02}"));
                one.integration.as_mut().unwrap().mcp.as_mut().unwrap().profile = (n % 2 == 1).then(|| profile.parse().unwrap());
                one
            })
            .collect();
        b.triggers.sync(watches.clone()).await;
        eventually("its share of them hangs", || server.count("tools/call") == POLLS_AT_ONCE_PER_SERVER).await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!((server.count("tools/call"), b.triggers.at_once.available_permits()), (POLLS_AT_ONCE_PER_SERVER, POLLS_AT_ONCE - POLLS_AT_ONCE_PER_SERVER), "the rest wait, holding none of the hub's");

        let mut other = spec(RTN);
        let run = other.integration.as_mut().unwrap();
        (run.run.integration_id, run.integration_id) = ("linear".into(), "linear".into());
        watches.push(other);
        b.triggers.sync(watches).await;
        b.until("the other server's runs", |msg| matches!(msg, Msg::WatchState(_, frame) if frame.routine.as_str() == RTN && running(&frame.report)).then_some(())).await;
        // None of it polled, no share of it is kept.
        b.triggers.sync(Vec::new()).await;
        b.triggers.sync(Vec::new()).await;
        assert!(b.triggers.per_server.is_empty() && b.triggers.at_once.available_permits() == POLLS_AT_ONCE);
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    /// A store that cannot be opened is tried again though nothing about its
    /// trigger changes, and what the trigger goes on from is taken over once
    /// it opens. Stopped meanwhile, it says so.
    #[tokio::test]
    async fn a_store_that_does_not_open_is_tried_again() {
        const WAS: &str = "rtn_01ARZ3NDEKTSV4RRFFQ69G5F02";
        let server = Server::new(|_| ok(record("down")));
        let mut b = bench("store", &server).await;
        // Kept under another routine: it was up.
        let was = spec(WAS).integration.unwrap();
        let key = TriggerKey::of(WAS, &was);
        let store = TriggerStore::open(&b.dir).unwrap();
        let now = b.triggers.clock.now();
        let began = begin(&store, &key, &was, 0, now).unwrap();
        take_tool_result(&store, &key, &was, &began, &record("up"), &|_| {}, now).unwrap();
        drop(store);
        let (at, aside) = (TriggerStore::path(&b.dir), b.dir.join("aside.db"));
        std::fs::rename(&at, &aside).unwrap();
        std::fs::create_dir(&at).unwrap();

        let mut goes_on = spec(RTN);
        goes_on.integration.as_mut().unwrap().adopt = vec![serde_json::from_value(json!({ "routine": WAS, "profile_id": "default", "cursor_epoch": "" })).unwrap()];
        b.triggers.sync(vec![goes_on.clone()]).await;
        b.report("it fails", |r| matches!(r, RoutineWatchReport::Failed { parked: false, .. })).await;
        b.triggers.sync(Vec::new()).await;
        b.report("it stopped", |r| matches!(r, RoutineWatchReport::Stopped { .. })).await;
        b.triggers.sync(vec![goes_on]).await;
        b.report("it fails again", |r| matches!(r, RoutineWatchReport::Failed { parked: false, .. })).await;
        assert_eq!(server.count("tools/call"), 0, "nothing is asked with nowhere to keep it");

        std::fs::remove_dir(&at).unwrap();
        std::fs::rename(&aside, &at).unwrap();
        b.report("it runs, told nothing more", running).await;
        let events = b.events().await;
        assert_eq!(events[0].payload["previous"], json!({ "status": "up" }), "from where the other left off");
        let _ = std::fs::remove_dir_all(&b.dir);
    }

    #[test]
    fn the_hubs_own_host_is_an_id_no_node_is_given() {
        let host = hub_trigger_host();
        assert!(crate::integrations::runs_in_hub(&host) && host.as_str().starts_with("nod_00000000000000000"));
    }
}
