//! The hub's metered integration sessions (NI-P4), end to end against a
//! real record: Run Cloud simulators kept, framed and ended from the calls
//! the remote-MCP engine answers; Browser Use cloud browsers from Agent
//! Browser runs (never a local one); the reaper's idle and hard limits, a
//! thread's archive, a restart's recovery; one stop at a time, a provider's
//! 404 as a stop, three tries before `teardown_failed`; and a vault's
//! timed unlock locked with its token wiped.
//!
//! Run with `cargo test -p pill-hub integration_session`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pill_hub::clock::{Clock, ManualClock};
use pill_hub::integrations::sessions::{
    InputRefused, LiveViewAsked, LiveViewRefresh, LiveViewSource, NoSeat, SavedPictures, ScreenOpened, ScreenProvider, ScreenSaid, SessionConfig, SessionTeardown, Sessions, StartRefused, Started, Teardown, HUMAN_AWAY_MS, LIVE_VIEW_REFRESH_EVERY_MS, LOOKUP_EVERY_MS, NODE_GONE,
};
use pill_hub::mcp_proxy::RemotePlan;
use pill_hub::record::Record;
use pill_hub::sandboxes::ScreenControl;
use pill_proto::integrations_exec::{IntegrationRunOutput, LiveViewUrl};
use pill_proto::{
    Actor, CapabilityTier, Command, Envelope, IntegrationConnect, IntegrationConnectionRow, IntegrationProfileRow, IntegrationSessionId, IntegrationSessionKind, IntegrationSessionRow, IntegrationSessionState, IntegrationSessionStop,
    IntegrationSessionStopReason, IntegrationTier, LiveStreamMode, MemberId, NodeId, Output, SandboxOs, SandboxProviderId, ScreenController, ThreadId, VaultState,
};
use serde_json::{json, Value};
use zeroize::Zeroizing;

const MINUTE: i64 = 60_000;

/// A 1x1 PNG.
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

/// Whether `said` holds any of the address a live view connects to. Never a
/// bare `wss`, which a random ID may hold.
fn says_viewer(said: &str) -> bool {
    ["wss=", "wss:", "wss%3A", "wss%3a"].iter().any(|token| said.contains(token))
}

struct World {
    _dir: tempdir::Dir,
    record: Record,
    owner: MemberId,
    clock: Arc<ManualClock>,
    _transcripts: pill_hub::transcripts::Transcripts,
}

mod tempdir {
    pub struct Dir(pub std::path::PathBuf);
    impl Dir {
        pub fn new(name: &str) -> Dir {
            let dir = std::env::temp_dir().join(format!("pill-ise-{name}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
            std::fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn world(name: &str) -> World {
    let dir = tempdir::Dir::new(name);
    let clock = Arc::new(ManualClock::at(1_800_000_000_000));
    let path = dir.0.join("record.db");
    let owner = pill_hub::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let grouping = pill_hub::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
    let outbox = pill_hub::outbox::Outbox::with_bound(64);
    let transcripts = pill_hub::transcripts::Transcripts::open(&dir.0.join("transcripts.db"), grouping, outbox, tx.clone()).unwrap();
    let record = Record::open(&path, transcripts.said().unwrap(), clock.clone(), tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
    World { _dir: dir, record, owner, clock, _transcripts: transcripts }
}

impl World {
    fn me(&self) -> Actor {
        Actor::Member { member: self.owner.clone() }
    }

    async fn apply(&self, actor: Actor, command: Command) -> Output {
        let id = format!("t-{}", self.clock.now()) + &format!("-{}", NEXT.fetch_add(1, Ordering::Relaxed));
        self.record.apply(Envelope::new(id, actor, command)).await.unwrap().output
    }

    async fn thread(&self, title: &str) -> ThreadId {
        let Output::Created { row } = self.apply(self.me(), Command::ThreadCreate(serde_json::from_value(json!({ "title": title })).unwrap())).await else { panic!("no thread") };
        row.id.parse().unwrap()
    }

    async fn session(&self, id: &IntegrationSessionId) -> IntegrationSessionRow {
        let id = id.clone();
        self.record.read(move |store| store.find::<IntegrationSessionRow>(id.as_str())).await.unwrap().unwrap()
    }

    async fn sessions(&self) -> Vec<IntegrationSessionRow> {
        self.record.read(|store| store.all::<IntegrationSessionRow>()).await.unwrap()
    }

    fn supervise(&self, config: SessionConfig, teardown: Arc<Mock>) -> Arc<Sessions> {
        let sessions = Sessions::new(self.record.clone(), pill_hub::clients::Lines::default(), self.clock.clone(), config);
        sessions.set_teardown(teardown);
        sessions
    }
}

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn config() -> SessionConfig {
    SessionConfig {
        tick: Duration::from_millis(50),
        idle_ttl_ms: 15 * 60_000,
        hard_ttl_ms: 60 * 60_000,
        run_cloud_idle_ttl_ms: 15 * 60_000,
        run_cloud_hard_ttl_ms: 60 * 60_000,
        retry_base: Duration::from_millis(1),
        retry_later_ms: 1_000,
        retry_cap_ms: 4_000,
        ..SessionConfig::default()
    }
}

/// A provider that answers as told, counting each stop.
#[derive(Default)]
struct Mock {
    calls: AtomicUsize,
    said: Mutex<Vec<Result<Teardown, String>>>,
    wait: Mutex<Option<Duration>>,
    seen: Mutex<Vec<IntegrationSessionKind>>,
    rows: Mutex<Vec<IntegrationSessionRow>>,
}

impl Mock {
    fn answering(said: Vec<Result<Teardown, String>>) -> Arc<Mock> {
        Arc::new(Mock { said: Mutex::new(said), ..Mock::default() })
    }
}

impl SessionTeardown for Mock {
    fn stop<'a>(&'a self, session: &'a IntegrationSessionRow) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Teardown, String>> + Send + 'a>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.seen.lock().unwrap().push(session.kind);
            self.rows.lock().unwrap().push(session.clone());
            let wait = *self.wait.lock().unwrap();
            if let Some(wait) = wait {
                tokio::time::sleep(wait).await;
            }
            let mut said = self.said.lock().unwrap();
            if said.is_empty() {
                Ok(Teardown::Stopped)
            } else if said.len() == 1 {
                said[0].clone()
            } else {
                said.remove(0)
            }
        })
    }
}

fn plan() -> RemotePlan {
    RemotePlan {
        integration: "run-cloud".into(),
        server_name: None,
        url: "https://mcp.run.cloud/mcp".into(),
        headers: Default::default(),
        token_key: pill_hub::remote_mcp::token_key("run-cloud", None),
        tier: CapabilityTier::Standard,
        auth: pill_hub::integrations::RemoteMcpAuth { signs_in: false, enforcement: pill_plugin::integration::ReadOnlyEnforcement::ToolAnnotations, read_only_scopes: Vec::new(), require_granted_scope: false, api_key: None },
        tool_most: usize::MAX,
        read_only_tools: None,
        tier_tools: None,
    }
}

fn call(tool: &str, arguments: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": { "name": tool, "arguments": arguments } })
}

fn answer(result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 7, "result": result })
}

async fn start_sim(w: &World, sessions: &Sessions, thread: &ThreadId, sim: &str) -> IntegrationSessionId {
    let started = answer(json!({ "content": [{ "type": "text", "text": json!({ "simulatorId": sim, "deviceName": "iPhone 16 Pro", "liveUrl": "https://live.run.cloud/v/x?token=secret" }).to_string() }] }));
    sessions.run_cloud_answered(thread, &plan(), &call("start_simulator", json!({ "platform": "ios" })), &started, None).await;
    let found = w.sessions().await.into_iter().find(|row| row.provider_session_id == sim).expect("the simulator is kept");
    found.id
}

#[tokio::test]
async fn integration_session_run_cloud_start_screenshot_and_stop() {
    let w = world("run-cloud");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    let thread = w.thread("QA the app").await;
    let id = start_sim(&w, &sessions, &thread, "sim_42").await;
    let row = w.session(&id).await;
    assert_eq!((row.kind, row.state, row.label.as_str()), (IntegrationSessionKind::RunCloudIos, IntegrationSessionState::Active, "iPhone 16 Pro"));
    assert_eq!(row.live_url.as_deref(), Some("https://live.run.cloud/v/x"), "https alone, no query");
    assert_eq!(row.thread_id.as_ref(), Some(&thread));

    // A screenshot's image block is a live frame, held for the strip.
    let shot = answer(json!({ "content": [{ "type": "image", "data": PNG, "mimeType": "image/png" }] }));
    sessions.run_cloud_answered(&thread, &plan(), &call("screenshot", json!({ "simulatorId": "sim_42" })), &shot, None).await;
    let frames = sessions.frames(&id, None);
    assert_eq!(frames.len(), 1);
    assert_eq!((frames[0].seq, frames[0].width, frames[0].height, frames[0].kind), (1, 1, 1, IntegrationSessionKind::RunCloudIos));
    assert_eq!(frames[0].thread_id.as_ref(), Some(&thread));
    assert_eq!(frames[0].last_action_label.as_deref(), Some("Screenshot"));
    // A picture of another type, or too large, is no frame.
    let bad = answer(json!({ "content": [{ "type": "image", "data": PNG, "mimeType": "image/svg+xml" }] }));
    sessions.run_cloud_answered(&thread, &plan(), &call("screenshot", json!({ "simulatorId": "sim_42" })), &bad, None).await;
    assert_eq!(sessions.frames(&id, None).len(), 1);

    // Later activity is written, with the frames counted.
    w.clock.advance(11_000);
    sessions.run_cloud_answered(&thread, &plan(), &call("screenshot", json!({ "simulatorId": "sim_42" })), &shot, None).await;
    let row = w.session(&id).await;
    assert_eq!((row.frame_count, row.last_activity_at), (2, w.clock.now()));
    assert_eq!(sessions.frames(&id, Some(1)).len(), 1, "a read takes its limit");

    // The agent's own stop ends it, with nothing more to stop.
    sessions.run_cloud_answered(&thread, &plan(), &call("stop_simulator", json!({ "simulatorId": "sim_42" })), &answer(json!({ "content": [{ "type": "text", "text": "stopped" }] })), None).await;
    let row = w.session(&id).await;
    assert_eq!((row.state, row.stop_reason), (IntegrationSessionState::Stopped, Some(IntegrationSessionStopReason::Manual)));

    // A failed start keeps nothing.
    let failed = json!({ "jsonrpc": "2.0", "id": 7, "result": { "isError": true, "content": [{ "type": "text", "text": "quota" }] } });
    sessions.run_cloud_answered(&thread, &plan(), &call("start_simulator", json!({})), &failed, None).await;
    assert_eq!(w.sessions().await.len(), 1);
}

#[tokio::test]
async fn integration_session_reaper_stops_idle_and_hard_limits() {
    let w = world("reaper");
    let mock = Mock::answering(Vec::new());
    let sessions = w.supervise(SessionConfig { run_cloud_hard_ttl_ms: 30 * 60_000, ..config() }, mock.clone());
    // Run Cloud's own limits by default: 5 minutes idle, 30 in all.
    assert_eq!(SessionConfig::default().limits(IntegrationSessionKind::RunCloudIos), (5 * 60_000, 30 * 60_000));
    assert_eq!(SessionConfig::default().limits(IntegrationSessionKind::BrowserUseCloud), (15 * 60_000, 60 * 60_000));
    let started = |sim: &'static str| {
        let sessions = sessions.clone();
        async move {
            let started = Started { kind: IntegrationSessionKind::RunCloudIos, integration: "run-cloud", thread: None, project: None, profile: None, node: None, provider_id: sim, label: "iPhone", live_url: None, expires_at: None };
            sessions.started(started).await.unwrap()
        }
    };
    let idle = started("sim_idle").await;
    assert_eq!(sessions.reap_now().await, 0, "nothing is due yet");
    w.clock.advance(15 * MINUTE - 1);
    assert_eq!(sessions.reap_now().await, 0, "not a moment early");

    w.clock.advance(1);
    assert_eq!(sessions.reap_now().await, 1);
    let row = w.session(&idle).await;
    assert_eq!((row.state, row.stop_reason), (IntegrationSessionState::Reaped, Some(IntegrationSessionStopReason::IdleTtl)));
    assert_eq!(mock.calls.load(Ordering::SeqCst), 1);

    // Busy all along, it still ends at its hard limit.
    let busy = started("sim_busy").await;
    let until = w.session(&busy).await.expires_at.unwrap();
    assert_eq!(until, w.clock.now() + 30 * MINUTE);
    for _ in 0..2 {
        w.clock.advance(10 * MINUTE);
        sessions.touched(&busy, 0, None).await;
        assert_eq!(sessions.reap_now().await, 0);
    }
    w.clock.advance(10 * MINUTE);
    sessions.touched(&busy, 0, None).await;
    assert_eq!(sessions.reap_now().await, 1);
    let row = w.session(&busy).await;
    assert_eq!((row.state, row.stop_reason), (IntegrationSessionState::Reaped, Some(IntegrationSessionStopReason::HardTtl)));

    // A thread whose harness session ended (asleep) has its simulator reaped.
    let thread = w.thread("QA").await;
    let settled = start_sim(&w, &sessions, &thread, "sim_settled").await;
    assert_eq!(sessions.reap_now().await, 1);
    let row = w.session(&settled).await;
    assert_eq!((row.state, row.stop_reason), (IntegrationSessionState::Reaped, Some(IntegrationSessionStopReason::ThreadSettled)));
}

#[tokio::test]
async fn integration_session_thread_archive_and_member_stop_reap_at_once() {
    let w = world("archive");
    let mock = Mock::answering(Vec::new());
    let sessions = w.supervise(config(), mock.clone());
    sessions.listen();
    let thread = w.thread("QA").await;
    let id = start_sim(&w, &sessions, &thread, "sim_a").await;
    w.apply(w.me(), Command::ThreadArchive(serde_json::from_value(json!({ "thread": thread })).unwrap())).await;
    sessions.hinted_now().await;
    let row = w.session(&id).await;
    assert_eq!((row.state, row.stop_reason), (IntegrationSessionState::Reaped, Some(IntegrationSessionStopReason::ThreadArchived)));

    // The member's Stop is stopped at the provider at once.
    let other = w.thread("QA 2").await;
    let id = start_sim(&w, &sessions, &other, "sim_b").await;
    w.apply(w.me(), Command::IntegrationSessionStop(IntegrationSessionStop { session_id: id.clone() })).await;
    sessions.hinted_now().await;
    let row = w.session(&id).await;
    assert_eq!((row.state, row.stop_reason), (IntegrationSessionState::Stopped, Some(IntegrationSessionStopReason::Manual)));
    assert_eq!(mock.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn integration_session_restart_recovers_what_was_stopping() {
    let w = world("recovery");
    let first = w.supervise(config(), Mock::answering(Vec::new()));
    let thread = w.thread("QA").await;
    let asked = start_sim(&w, &first, &thread, "sim_asked").await;
    let left = start_sim(&w, &first, &thread, "sim_left").await;
    w.apply(w.me(), Command::IntegrationSessionStop(IntegrationSessionStop { session_id: asked.clone() })).await;
    w.apply(Actor::Hub, Command::HubIntegrationSessionStop(pill_proto::IntegrationSessionEnd { session_id: left.clone(), state: IntegrationSessionState::Stopping, reason: None, error: None })).await;
    drop(first);

    // A new hub (a restart, or a new leader) finds both owed a stop.
    let mock = Mock::answering(Vec::new());
    let again = w.supervise(config(), mock.clone());
    assert_eq!(again.recover_now().await, 2);
    assert_eq!(mock.calls.load(Ordering::SeqCst), 2);
    let (asked, left) = (w.session(&asked).await, w.session(&left).await);
    assert_eq!((asked.state, asked.stop_reason), (IntegrationSessionState::Stopped, Some(IntegrationSessionStopReason::Manual)));
    assert_eq!((left.state, left.stop_reason), (IntegrationSessionState::Reaped, Some(IntegrationSessionStopReason::HubRecovery)));
}

#[tokio::test]
async fn integration_session_teardown_404_retries_and_one_at_a_time() {
    let w = world("teardown");
    let thread = w.thread("QA").await;
    // Gone already, as its provider says: a stop all the same, never tried again.
    let gone = Mock::answering(vec![Ok(Teardown::AlreadyGone)]);
    let sessions = w.supervise(config(), gone.clone());
    let id = start_sim(&w, &sessions, &thread, "sim_gone").await;
    sessions.finish(id.clone(), IntegrationSessionStopReason::IdleTtl).await;
    assert_eq!(w.session(&id).await.state, IntegrationSessionState::Reaped);
    assert_eq!(gone.calls.load(Ordering::SeqCst), 1, "never tried again");

    // Refused every time: three tries, then failed with what it said,
    // scrubbed; a 404 in its words is no proof of a stop.
    let failing = Mock::answering(vec![Err("404 upstream: BROWSER_USE_API_KEY=bu_abcdefghijklmnopqrstuvwx cdpUrl=wss://x/devtools".into())]);
    let sessions = w.supervise(config(), failing.clone());
    let id = start_sim(&w, &sessions, &thread, "sim_fail").await;
    sessions.finish(id.clone(), IntegrationSessionStopReason::IdleTtl).await;
    assert_eq!(failing.calls.load(Ordering::SeqCst), 3);
    let row = w.session(&id).await;
    assert_eq!(row.state, IntegrationSessionState::TeardownFailed);
    let error = row.error.unwrap();
    assert!(error.starts_with("404 upstream"), "{error}");
    assert!(!error.contains("bu_abcdefghij") && !error.contains("wss://"), "{error}");
    // The reaper tries it again once its wait is over, then lets it end.
    assert_eq!(sessions.reap_now().await, 0, "not before its wait");
    *failing.said.lock().unwrap() = Vec::new();
    w.clock.advance(1_000);
    assert_eq!(sessions.reap_now().await, 1);
    let row = w.session(&id).await;
    assert_eq!((row.state, row.stop_reason, row.error), (IntegrationSessionState::Reaped, Some(IntegrationSessionStopReason::IdleTtl), None));

    // Two stops at once reach the provider once.
    let slow = Mock::answering(Vec::new());
    *slow.wait.lock().unwrap() = Some(Duration::from_millis(50));
    let sessions = w.supervise(config(), slow.clone());
    let id = start_sim(&w, &sessions, &thread, "sim_twice").await;
    tokio::join!(sessions.finish(id.clone(), IntegrationSessionStopReason::IdleTtl), sessions.finish(id.clone(), IntegrationSessionStopReason::Manual));
    assert_eq!(slow.calls.load(Ordering::SeqCst), 1);
    assert_eq!(w.session(&id).await.state, IntegrationSessionState::Reaped);
}

#[tokio::test]
async fn integration_session_machine_away_stays_stopping_and_unpaired_ends_on_manual_stop() {
    let w = world("away");
    let thread = w.thread("QA").await;
    // Its machine away (a restart before the node is back): still stopping,
    // tried again by the reaper, never failed.
    let away = Mock::answering(vec![Err("MacBook Pro is away".into())]);
    let sessions = w.supervise(config(), away.clone());
    let id = start_sim(&w, &sessions, &thread, "sim_away").await;
    sessions.finish(id.clone(), IntegrationSessionStopReason::HubRecovery).await;
    let row = w.session(&id).await;
    assert_eq!((row.state, row.error), (IntegrationSessionState::Stopping, None));
    assert_eq!(sessions.reap_now().await, 0, "not before its wait");
    *away.said.lock().unwrap() = Vec::new();
    w.clock.advance(1_000);
    assert_eq!(sessions.reap_now().await, 1);
    assert_eq!(w.session(&id).await.state, IntegrationSessionState::Reaped);

    // The machine that keeps it is no longer paired: the member's Stop ends
    // it cleanly; the reaper's is kept failed.
    let unpaired = Mock::answering(vec![Err(NODE_GONE.into())]);
    let sessions = w.supervise(config(), unpaired.clone());
    let manual = start_sim(&w, &sessions, &thread, "sim_unpaired").await;
    sessions.finish(manual.clone(), IntegrationSessionStopReason::Manual).await;
    assert_eq!(w.session(&manual).await.state, IntegrationSessionState::Stopped);
    assert_eq!(unpaired.calls.load(Ordering::SeqCst), 1, "never tried again");
    let reaped = start_sim(&w, &sessions, &thread, "sim_unpaired_2").await;
    sessions.finish(reaped.clone(), IntegrationSessionStopReason::IdleTtl).await;
    assert_eq!(w.session(&reaped).await.state, IntegrationSessionState::TeardownFailed);
}

#[tokio::test]
async fn integration_session_uuid_simulator_is_kept_framed_and_stopped_by_its_id() {
    let w = world("uuid");
    let mock = Mock::answering(Vec::new());
    let sessions = w.supervise(config(), mock.clone());
    let thread = w.thread("QA").await;
    let uuid = "550e8400-e29b-41d4-a716-446655440000";
    let id = start_sim(&w, &sessions, &thread, uuid).await;
    assert_eq!(w.session(&id).await.provider_session_id, uuid, "a UUID is kept whole");
    let shot = answer(json!({ "content": [{ "type": "image", "data": PNG, "mimeType": "image/png" }] }));
    sessions.run_cloud_answered(&thread, &plan(), &call("take_screenshot", json!({ "simulatorId": uuid })), &shot, None).await;
    assert_eq!(sessions.frames(&id, None).len(), 1);
    assert_eq!(sessions.frames(&id, None)[0].last_action_label.as_deref(), Some("Take screenshot"));
    sessions.finish(id.clone(), IntegrationSessionStopReason::IdleTtl).await;
    let stopped = mock.rows.lock().unwrap().clone();
    assert_eq!(stopped.len(), 1);
    assert_eq!((stopped[0].provider_session_id.as_str(), stopped[0].thread_id.as_ref()), (uuid, Some(&thread)), "stopped by its exact id");
    assert_eq!(w.session(&id).await.state, IntegrationSessionState::Reaped);
    assert!(sessions.frames(&id, None).is_empty(), "an ended session's strip is let go");
}

#[tokio::test]
async fn integration_session_launch_app_and_an_unknown_simulator_are_kept_and_failed_calls_are_no_activity() {
    let w = world("launch");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    let thread = w.thread("QA").await;
    // `launch_app` starts a simulator with the app on it.
    let launched = answer(json!({ "structuredContent": { "simulatorId": "6f1c0d2e-0000-4000-8000-000000000001", "platform": "android" } }));
    sessions.run_cloud_answered(&thread, &plan(), &call("launch_app", json!({ "appId": "app_1" })), &launched, None).await;
    let rows = w.sessions().await;
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].kind, rows[0].provider_session_id.as_str()), (IntegrationSessionKind::RunCloudAndroid, "6f1c0d2e-0000-4000-8000-000000000001"));
    // A simulator started before the hub watched, worked on now.
    sessions.run_cloud_answered(&thread, &plan(), &call("tap", json!({ "simulatorId": "sim_seen_later", "x": 1, "y": 2 })), &answer(json!({ "content": [] })), None).await;
    assert!(w.sessions().await.iter().any(|row| row.provider_session_id == "sim_seen_later"));
    // A failed call is no activity.
    let first = rows[0].clone();
    w.clock.advance(11_000);
    let failed = json!({ "jsonrpc": "2.0", "id": 7, "result": { "isError": true, "content": [{ "type": "text", "text": "busy" }] } });
    sessions.run_cloud_answered(&thread, &plan(), &call("tap", json!({ "simulatorId": first.provider_session_id })), &failed, None).await;
    assert_eq!(w.session(&first.id).await.last_activity_at, first.last_activity_at);
    // A failed stop that is not gone leaves it running.
    let refused = json!({ "jsonrpc": "2.0", "id": 404, "error": { "code": -32603, "message": "internal error" } });
    sessions.run_cloud_answered(&thread, &plan(), &call("stop_simulator", json!({ "simulatorId": first.provider_session_id })), &refused, None).await;
    assert_eq!(w.session(&first.id).await.state, IntegrationSessionState::Active, "an id of 404 is no 404");
}

#[tokio::test]
async fn integration_session_failed_turn_reaps_metered_sessions_and_wipes_tokens() {
    let w = world("crash");
    let mock = Mock::answering(Vec::new());
    let sessions = w.supervise(config(), mock.clone());
    let thread = w.thread("QA").await;
    let sim = start_sim(&w, &sessions, &thread, "sim_crash").await;
    let event = pill_proto::Event {
        seq: 1,
        rev: pill_proto::Revision(1),
        at: w.clock.now(),
        actor: Actor::Hub,
        cause: pill_proto::Cause::Tick,
        kind: pill_proto::EventKind::TurnEnded,
        row: pill_proto::RowRef::new(pill_proto::RowKind::Thread, thread.to_string()),
        detail: json!({ "how": "failed" }),
    };
    sessions.hear(&[event]);
    sessions.hinted_now().await;
    let row = w.session(&sim).await;
    assert_eq!((row.state, row.stop_reason), (IntegrationSessionState::Reaped, Some(IntegrationSessionStopReason::ThreadCrashed)));
}

#[tokio::test]
async fn integration_session_stale_index_never_hides_a_new_cloud_browser() {
    let w = world("stale-index");
    let failing = Mock::answering(vec![Err("500 upstream".into())]);
    let sessions = w.supervise(config(), failing.clone());
    let thread = w.thread("Prices").await;
    let host: NodeId = "nod_01JD0000000000000000000008".parse().unwrap();
    let uuid = "7d444840-9dc0-11d1-b245-5ffdce74fad2";
    sessions.agent_browser_ran(&thread, None, &host, &words(&["-p", "browser-use", "--session", uuid, "open", "https://example.com"]), false, &ran(0, "opened")).await;
    let first = w.sessions().await.remove(0);
    assert_eq!(first.provider_session_id, uuid, "its session is kept whole");
    sessions.finish(first.id.clone(), IntegrationSessionStopReason::IdleTtl).await;
    assert_eq!(w.session(&first.id).await.state, IntegrationSessionState::TeardownFailed);
    // The agent opens a cloud browser of the same session again: a new one.
    sessions.agent_browser_ran(&thread, None, &host, &words(&["-p", "browser-use", "--session", uuid, "open", "https://example.com"]), false, &ran(0, "opened")).await;
    let rows = w.sessions().await;
    assert_eq!(rows.len(), 2);
    let second = rows.into_iter().find(|row| row.id != first.id).unwrap();
    assert_eq!((second.state, second.provider_session_id.as_str()), (IntegrationSessionState::Active, uuid));
}

/// A machine's saved pictures, as told.
struct Saved(Option<(String, String)>);

impl SavedPictures for Saved {
    fn read<'a>(&'a self, _node: &'a NodeId, _thread: &'a ThreadId, path: &'a str, _most: u64) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Option<(String, String)>, String>> + Send + 'a>> {
        let found = if path == "/tmp/ab/shot.png" { self.0.clone() } else { None };
        Box::pin(async move { Ok(found) })
    }
}

#[tokio::test]
async fn integration_session_browser_use_saved_screenshot_is_its_frame() {
    let w = world("saved-shot");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    sessions.set_pictures(Arc::new(Saved(Some(("image/png".into(), PNG.into())))));
    let thread = w.thread("Prices").await;
    let host: NodeId = "nod_01JD0000000000000000000008".parse().unwrap();
    sessions.agent_browser_ran(&thread, None, &host, &words(&["-p", "browser-use", "open", "https://example.com"]), false, &ran(0, "opened")).await;
    let row = w.sessions().await.remove(0);
    sessions.agent_browser_ran(&thread, None, &host, &words(&["screenshot", "/tmp/ab/shot.png"]), false, &ran(0, "✓ Screenshot saved to /tmp/ab/shot.png")).await;
    let frames = sessions.frames(&row.id, None);
    assert_eq!(frames.len(), 1);
    assert_eq!((frames[0].width, frames[0].height), (1, 1));
    // A failed close leaves it running; a closed one ends.
    sessions.agent_browser_ran(&thread, None, &host, &words(&["close"]), false, &ran(1, "API error (status 404)")).await;
    assert_eq!(w.session(&row.id).await.state, IntegrationSessionState::Active, "a 404 is no proof of a stop");
    sessions.agent_browser_ran(&thread, None, &host, &words(&["close"]), false, &ran(0, "closed")).await;
    assert_eq!(w.session(&row.id).await.state, IntegrationSessionState::Stopped);
}

#[tokio::test]
async fn integration_session_frames_read_keeps_the_newest_within_its_budget() {
    let w = world("budget");
    let sessions = w.supervise(SessionConfig { reply_bytes: PNG.len() * 2, ..config() }, Mock::answering(Vec::new()));
    let thread = w.thread("QA").await;
    let id = start_sim(&w, &sessions, &thread, "sim_budget").await;
    let shot = answer(json!({ "content": [{ "type": "image", "data": PNG, "mimeType": "image/png" }] }));
    for _ in 0..5 {
        sessions.run_cloud_answered(&thread, &plan(), &call("screenshot", json!({ "simulatorId": "sim_budget" })), &shot, None).await;
    }
    let frames = sessions.frames(&id, None);
    assert_eq!(frames.iter().map(|f| f.seq).collect::<Vec<_>>(), vec![4, 5], "the newest that fit, oldest first");
}

fn ran(code: i32, stdout: &str) -> IntegrationRunOutput {
    IntegrationRunOutput { exit_code: Some(code), stdout: stdout.into(), ..IntegrationRunOutput::default() }
}

fn words(w: &[&str]) -> Vec<String> {
    w.iter().map(|s| (*s).to_owned()).collect()
}

#[tokio::test]
async fn integration_session_browser_use_cloud_alone_is_kept_never_a_local_browser() {
    let w = world("browser-use");
    let mock = Mock::answering(Vec::new());
    let sessions = w.supervise(config(), mock.clone());
    let thread = w.thread("Prices from Dubai").await;
    let host: NodeId = "nod_01JD0000000000000000000008".parse().unwrap();

    // A local Agent Browser run is never kept.
    sessions.agent_browser_ran(&thread, None, &host, &words(&["open", "https://browser-use.com"]), false, &ran(0, "opened")).await;
    sessions.agent_browser_ran(&thread, None, &host, &words(&["screenshot"]), false, &ran(0, &format!("data:image/png;base64,{PNG}"))).await;
    assert!(w.sessions().await.is_empty(), "no local run is a session");

    // A cloud browser is.
    sessions.agent_browser_ran(&thread, None, &host, &words(&["-p", "browser-use", "open", "https://example.com/deals?x=1"]), true, &looked_up("opened", "https://live.browser-use.com/v/abc?wss=wss%3A%2F%2Fconnect")).await;
    let rows = w.sessions().await;
    assert_eq!(rows.len(), 1);
    let row = rows[0].clone();
    assert_eq!((row.kind, row.integration_id.as_str(), row.provider_session_id.as_str()), (IntegrationSessionKind::BrowserUseCloud, "agent-browser", "default"));
    assert_eq!(row.live_url.as_deref(), Some("https://live.browser-use.com/v/abc"), "never its CDP address");
    assert_eq!(row.node_id.as_ref(), Some(&host));
    let kept = serde_json::to_string(&row).unwrap();
    assert!(!says_viewer(&kept) && !kept.contains("connect"), "{kept}");

    // Its later runs (the provider said once) are its, a printed picture its frame.
    sessions.agent_browser_ran(&thread, None, &host, &words(&["screenshot"]), false, &ran(0, &format!("{{\"base64\":\"{PNG}\",\"mimeType\":\"image/png\"}}"))).await;
    assert_eq!(sessions.frames(&row.id, None).len(), 1);
    // Closed by the agent: stopped.
    sessions.agent_browser_ran(&thread, None, &host, &words(&["close"]), false, &ran(0, "closed")).await;
    assert_eq!(w.session(&row.id).await.state, IntegrationSessionState::Stopped);
    assert_eq!(mock.calls.load(Ordering::SeqCst), 0, "nothing more to stop");
}

/// NI-W4 retired the long-lived vault unlock (`dec_01MABF7QFWH76ANC4TTM7CNTP8`):
/// a vault opens per lease in Inbox now, and no session is registered for
/// it. A `vault_unlock` row a hub from before kept is still torn down as it
/// was: locked by the member, or by the reaper at its time.
#[tokio::test]
async fn integration_session_vault_unlock_rows_from_before_are_still_torn_down() {
    let w = world("vault");
    let mock = Mock::answering(Vec::new());
    let sessions = w.supervise(config(), mock.clone());
    w.apply(
        w.me(),
        Command::IntegrationConnect(IntegrationConnect {
            integration_id: "bitwarden".into(),
            tier: IntegrationTier::OpenSourceCli,
            default_node: None,
            way: None,
            vault: Some(VaultState::Unlocked { until_ms: None }),
            enabled: None,
            capability_tiers: Vec::new(),
        }),
    )
    .await;
    let until = w.clock.now() + 42 * MINUTE;
    let kept = |expires_at: i64| Started { kind: IntegrationSessionKind::VaultUnlock, integration: "bitwarden", thread: None, project: None, profile: None, node: None, provider_id: "", label: "Vault", live_url: None, expires_at: Some(expires_at) };
    let id = sessions.started(kept(until)).await.unwrap();
    let row = w.session(&id).await;
    assert_eq!((row.kind, row.expires_at), (IntegrationSessionKind::VaultUnlock, Some(until)));

    // Not due before its time, however idle.
    w.clock.advance(41 * MINUTE);
    assert_eq!(sessions.reap_now().await, 0);
    sessions.finish(id.clone(), IntegrationSessionStopReason::Manual).await;
    let row = w.session(&id).await;
    assert_eq!((row.state, row.stop_reason), (IntegrationSessionState::Stopped, Some(IntegrationSessionStopReason::Manual)));
    let connection = w.record.read(|store| store.all::<IntegrationConnectionRow>()).await.unwrap().into_iter().find(|c| c.integration_id == "bitwarden").unwrap();
    assert_eq!(connection.vault_state, Some(VaultState::Locked));
    assert_eq!(*mock.seen.lock().unwrap(), vec![IntegrationSessionKind::VaultUnlock]);

    // At its time, the reaper locks the next one.
    let next = sessions.started(kept(w.clock.now() + MINUTE)).await.unwrap();
    w.clock.advance(MINUTE);
    assert_eq!(sessions.reap_now().await, 1);
    let row = w.session(&next).await;
    assert_eq!((row.state, row.stop_reason), (IntegrationSessionState::Reaped, Some(IntegrationSessionStopReason::HardTtl)));
}

#[tokio::test]
async fn integration_session_members_stop_of_a_failed_one_ends_it_and_retries_are_capped() {
    let w = world("give-up");
    let failing = Mock::answering(vec![Err("500 upstream: still billing".into())]);
    let sessions = w.supervise(config(), failing.clone());
    sessions.listen();
    let thread = w.thread("QA").await;
    // Failed by the reaper: kept failed, with what it said.
    let id = start_sim(&w, &sessions, &thread, "sim_stuck").await;
    sessions.finish(id.clone(), IntegrationSessionStopReason::IdleTtl).await;
    assert_eq!(w.session(&id).await.state, IntegrationSessionState::TeardownFailed);
    // The member's Stop fails again: it ends, never back to failed.
    w.apply(w.me(), Command::IntegrationSessionStop(IntegrationSessionStop { session_id: id.clone() })).await;
    sessions.hinted_now().await;
    let row = w.session(&id).await;
    assert_eq!((row.state, row.stop_reason), (IntegrationSessionState::Stopped, Some(IntegrationSessionStopReason::Manual)));
    assert!(row.error.as_deref().is_some_and(|e| e.contains("still billing")), "what it said is kept: {:?}", row.error);

    // The reaper tries a failed one at most eight times by itself.
    let capped = start_sim(&w, &sessions, &thread, "sim_capped").await;
    sessions.finish(capped.clone(), IntegrationSessionStopReason::IdleTtl).await;
    for n in 2..=8 {
        w.clock.advance(5_000);
        assert_eq!(sessions.reap_now().await, 1, "try {n}");
    }
    w.clock.advance(60 * 60_000);
    assert_eq!(sessions.reap_now().await, 0, "eight tries spent: left to the member");
    assert_eq!(w.session(&capped).await.state, IntegrationSessionState::TeardownFailed);

    // A hosted server's error is no machine away: failed, never stuck
    // stopping, and tried again by the reaper once its wait is over.
    let said = || Err(pill_hub::mcp_proxy::REMOTE_AWAY.to_owned());
    let remote = Mock::answering(vec![said(), said(), said(), Ok(Teardown::Stopped)]);
    let sessions = w.supervise(config(), remote.clone());
    let away = start_sim(&w, &sessions, &thread, "sim_remote").await;
    sessions.finish(away.clone(), IntegrationSessionStopReason::IdleTtl).await;
    assert_eq!(w.session(&away).await.state, IntegrationSessionState::TeardownFailed);
    assert_eq!(remote.calls.load(Ordering::SeqCst), 3);
    // The capped one is due in this new supervisor too.
    w.clock.advance(1_000);
    sessions.reap_now().await;
    let row = w.session(&away).await;
    assert_eq!((row.state, row.stop_reason), (IntegrationSessionState::Reaped, Some(IntegrationSessionStopReason::IdleTtl)));
}

#[tokio::test]
async fn integration_session_looks_never_revive_an_ended_simulator() {
    let w = world("looks");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    let thread = w.thread("QA").await;
    let status = |s: &str| answer(json!({ "structuredContent": { "simulatorId": "sim_old", "status": s } }));
    // Looking at an ended simulator keeps nothing.
    sessions.run_cloud_answered(&thread, &plan(), &call("get_simulator", json!({ "simulatorId": "sim_old" })), &status("stopped"), None).await;
    sessions.run_cloud_answered(&thread, &plan(), &call("get_device_logs", json!({ "simulatorId": "sim_old" })), &answer(json!({ "content": [] })), None).await;
    sessions.run_cloud_answered(&thread, &plan(), &call("list_recordings", json!({ "simulatorId": "sim_old" })), &answer(json!({ "content": [] })), None).await;
    assert!(w.sessions().await.is_empty(), "no look revives a simulator");
    // One the look says runs is kept.
    sessions.run_cloud_answered(&thread, &plan(), &call("get_simulator", json!({ "simulatorId": "sim_old" })), &status("running"), None).await;
    assert_eq!(w.sessions().await.len(), 1);
    // A launch's own id is never a simulator's.
    sessions.run_cloud_answered(&thread, &plan(), &call("launch_app", json!({ "appId": "app_1" })), &answer(json!({ "structuredContent": { "id": "launch_7", "status": "pending" } })), None).await;
    assert!(!w.sessions().await.iter().any(|row| row.provider_session_id == "launch_7"));
}

fn browser_use_plan() -> RemotePlan {
    RemotePlan { integration: "browser-use-cloud".into(), url: "https://api.browser-use.com/mcp".into(), token_key: pill_hub::remote_mcp::token_key("browser-use-cloud", None), ..plan() }
}

/// A Browser Use Cloud result, its JSON as an MCP text block.
fn bu(result: Value) -> Value {
    answer(json!({ "content": [{ "type": "text", "text": result.to_string() }] }))
}

const LIVE_1: &str = "https://live.browser-use.com/?wss=wss%3A%2F%2Fs1.cdp1.browser-use.com%2Fdevtools%2Fbrowser%2Fone";
const LIVE_2: &str = "https://live.browser-use.com/?wss=wss%3A%2F%2Fs1.cdp1.browser-use.com%2Fdevtools%2Fbrowser%2Ftwo";

#[tokio::test]
async fn integration_session_agent_browser_live_view_is_whole_in_memory_and_plain_in_its_row() {
    let w = world("bu-live-view");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    let thread = w.thread("Prices from Dubai").await;
    let host: NodeId = "nod_01JD0000000000000000000008".parse().unwrap();
    let open = words(&["-p", "browser-use", "open", "https://example.com"]);
    // A page's own words, its title on the very first run: never a live view.
    sessions.agent_browser_ran(&thread, None, &host, &open, true, &ran(0, &format!("✓ {LIVE_2}\n  https://example.com/"))).await;
    let row = w.sessions().await.remove(0);
    assert_eq!((row.live_url.as_deref(), sessions.live_view_url(&row.id)), (None, None));
    // Nor one with a fragment or no query, nor one the hub did not ask for.
    for refused in [format!("{LIVE_1}#x"), "https://live.browser-use.com/".to_owned(), "https://live.browser-use.com/devtools/browser/x?a=b".to_owned()] {
        sessions.agent_browser_ran(&thread, None, &host, &open, true, &looked_up("opened", &refused)).await;
        assert_eq!(sessions.live_view_url(&row.id), None, "{refused}");
    }
    sessions.agent_browser_ran(&thread, None, &host, &open, false, &looked_up("opened", LIVE_1)).await;
    assert!(!sessions.has_live_view(&row.id));
    // The one its machine looked up is.
    sessions.agent_browser_ran(&thread, None, &host, &open, true, &looked_up(&format!("✓ {LIVE_2}"), LIVE_1)).await;
    let kept = w.session(&row.id).await;
    assert_eq!(kept.live_url.as_deref(), Some("https://live.browser-use.com/"), "the row keeps no query");
    assert!(!says_viewer(&serde_json::to_string(&kept).unwrap()));
    let (first, url) = sessions.live_view_url(&row.id).expect("held");
    assert_eq!(url, LIVE_1, "the whole view, in memory");
    assert!(sessions.has_live_view(&row.id));
    // Numbered from the clock: a hub started anew never counts under what a screen heard.
    assert!(first >= u64::try_from(w.clock.now()).unwrap(), "{first}");
    // Whatever a page prints later never takes its place.
    let snapshot = words(&["snapshot"]);
    sessions.agent_browser_ran(&thread, None, &host, &snapshot, false, &ran(0, &format!("live {LIVE_2}"))).await;
    assert_eq!(sessions.live_view_url(&row.id), Some((first, LIVE_1.to_owned())));
    assert_eq!(w.session(&row.id).await.live_url.as_deref(), Some("https://live.browser-use.com/"));
    // The same view again is no change; a new one is.
    sessions.agent_browser_ran(&thread, None, &host, &open, true, &looked_up("opened", LIVE_1)).await;
    assert_eq!(sessions.live_view_url(&row.id).map(|(seq, _)| seq), Some(first));
    sessions.agent_browser_ran(&thread, None, &host, &open, true, &looked_up("opened", LIVE_2)).await;
    assert_eq!(sessions.live_view_url(&row.id), Some((first + 1, LIVE_2.to_owned())), "one more, within the same millisecond");
    // Closed: wiped.
    sessions.agent_browser_ran(&thread, None, &host, &words(&["close"]), false, &ran(0, "closed")).await;
    assert_eq!(sessions.live_view_url(&row.id), None);
    assert!(!sessions.has_live_view(&row.id));
}

/// A run whose machine looked its browser's live view up.
fn looked_up(stdout: &str, url: &str) -> IntegrationRunOutput {
    IntegrationRunOutput { live_view_url: Some(LiveViewUrl::new(url.into())), ..ran(0, stdout) }
}

fn browser_profile(n: u8, provider: &str) -> IntegrationProfileRow {
    serde_json::from_value(json!({ "id": format!("ipf_01ARZ3NDEKTSV4RRFFQ69G5F{n:02}"), "integration_id": "agent-browser", "name": "Work", "slug": "work", "fields": { "agent_browser_provider": provider }, "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 })).unwrap()
}

/// Which runs ask their machine for a live view: a Browser Use run of a
/// command that may drive its browser.
#[tokio::test]
async fn integration_session_agent_browser_live_view_is_asked_for_by_runs_that_drive_a_cloud_browser() {
    let w = world("bu-asks");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    let thread = w.thread("Prices").await;
    let host: NodeId = "nod_01JD0000000000000000000008".parse().unwrap();
    let (cloud, local) = (browser_profile(1, "browser-use"), browser_profile(2, "local"));
    for (profile, line, asks) in [
        (None, "-p browser-use open https://example.com", true),
        (None, "-p browser-use --namespace w snapshot", true),
        (None, "open https://example.com -p browser-use", true),
        (None, "open https://browser-use.com", false),
        (Some(&cloud), "open https://example.com", true),
        (Some(&local), "open https://example.com", false),
        // What the run says stands over its profile.
        (Some(&cloud), "-p local open https://example.com", false),
        (Some(&local), "-p local -p browser-use open https://example.com", true),
        (Some(&cloud), "--cdp 9222 open https://example.com", false),
        // Nothing past `--` is a flag.
        (None, "eval -- -p browser-use", false),
        // None drives a browser.
        (Some(&cloud), "", false),
        (None, "-p browser-use", false),
        (None, "-p browser-use --version", false),
        (None, "-p browser-use -V", false),
        (None, "-p browser-use open --help", false),
        (None, "-p browser-use -h", false),
    ] {
        let argv: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
        assert_eq!(sessions.needs_agent_browser_live_view(&thread, profile, &host, &argv).await, asks, "{line}");
    }
    for verb in ["close", "quit", "exit", "stop", "read", "skills", "session", "profiles", "state", "auth", "install", "doctor"] {
        assert!(!sessions.needs_agent_browser_live_view(&thread, None, &host, &words(&["-p", "browser-use", "--namespace", "w", verb])).await, "{verb}");
    }
}

/// One held is asked for no more, but as a page is opened, once a minute:
/// a browser that died is another's by then. One not found is asked for
/// three times, then once a minute.
#[tokio::test]
async fn integration_session_agent_browser_live_view_lookups_are_paced_and_a_dead_ones_is_replaced() {
    let w = world("bu-paced");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    let thread = w.thread("Prices").await;
    let host: NodeId = "nod_01JD0000000000000000000008".parse().unwrap();
    let open = words(&["-p", "browser-use", "open", "https://example.com"]);
    let snapshot = words(&["-p", "browser-use", "snapshot"]);
    let none = ran(0, "tree");
    // Three in a row that find none; a run that failed, or was not asked, is not one.
    sessions.agent_browser_ran(&thread, None, &host, &open, true, &none).await;
    let row = w.sessions().await.remove(0);
    sessions.agent_browser_ran(&thread, None, &host, &snapshot, true, &ran(1, "no")).await;
    sessions.agent_browser_ran(&thread, None, &host, &snapshot, false, &none).await;
    for _ in 0..2 {
        assert!(sessions.needs_agent_browser_live_view(&thread, None, &host, &snapshot).await);
        sessions.agent_browser_ran(&thread, None, &host, &snapshot, true, &none).await;
    }
    for argv in [&snapshot, &open] {
        assert!(!sessions.needs_agent_browser_live_view(&thread, None, &host, argv).await, "{argv:?}");
    }
    // Then once a minute.
    w.clock.advance(LOOKUP_EVERY_MS - 1);
    assert!(!sessions.needs_agent_browser_live_view(&thread, None, &host, &snapshot).await);
    w.clock.advance(1);
    assert!(sessions.needs_agent_browser_live_view(&thread, None, &host, &snapshot).await);
    sessions.agent_browser_ran(&thread, None, &host, &snapshot, true, &none).await;
    assert!(!sessions.needs_agent_browser_live_view(&thread, None, &host, &snapshot).await);

    // Found: asked for no more.
    w.clock.advance(LOOKUP_EVERY_MS);
    sessions.agent_browser_ran(&thread, None, &host, &snapshot, true, &looked_up("tree", LIVE_1)).await;
    let (first, _) = sessions.live_view_url(&row.id).expect("held");
    assert!(!sessions.needs_agent_browser_live_view(&thread, None, &host, &open).await);
    // Another session's, or another thread's, is another browser.
    assert!(sessions.needs_agent_browser_live_view(&thread, None, &host, &words(&["-p", "browser-use", "--session", "two", "open", "x"])).await);
    assert!(sessions.needs_agent_browser_live_view(&thread, None, &host, &words(&["-p", "browser-use", "--session", "default", "open", "x", "--session", "two"])).await, "its last `--session`");
    let other = w.thread("Other").await;
    assert!(sessions.needs_agent_browser_live_view(&other, None, &host, &open).await);
    // A minute on, as a page is opened alone.
    w.clock.advance(LOOKUP_EVERY_MS);
    assert!(!sessions.needs_agent_browser_live_view(&thread, None, &host, &snapshot).await);
    for verb in ["open", "goto", "navigate"] {
        assert!(sessions.needs_agent_browser_live_view(&thread, None, &host, &words(&["-p", "browser-use", verb, "https://example.com"])).await, "{verb}");
    }
    // Not found this time: the one held stays, and it is paced all the same.
    sessions.agent_browser_ran(&thread, None, &host, &open, true, &none).await;
    assert_eq!(sessions.live_view_url(&row.id), Some((first, LIVE_1.to_owned())));
    assert!(!sessions.needs_agent_browser_live_view(&thread, None, &host, &open).await);
    // Its browser died, and another was started: its view takes its place.
    w.clock.advance(LOOKUP_EVERY_MS);
    sessions.agent_browser_ran(&thread, None, &host, &open, true, &looked_up("opened", LIVE_2)).await;
    let (second, url) = sessions.live_view_url(&row.id).expect("held");
    assert!(second > first && url == LIVE_2, "{second} {first}");

    // Closed: wiped, and the next browser's is asked for at once.
    sessions.agent_browser_ran(&thread, None, &host, &words(&["-p", "browser-use", "close"]), false, &ran(0, "closed")).await;
    assert_eq!(sessions.live_view_url(&row.id), None);
    assert!(sessions.needs_agent_browser_live_view(&thread, None, &host, &open).await);
}

/// Browser Use's v4 viewer, connected by its fragment: two sessions at once
/// each hold their own whole, in memory alone, and are told apart by it.
#[tokio::test]
async fn integration_session_agent_browser_v4_live_views_are_held_whole_and_never_written() {
    let w = world("bu-v4");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    let thread = w.thread("Prices").await;
    let host: NodeId = "nod_01JD0000000000000000000008".parse().unwrap();
    let wss = |id: &str| format!("wss%3A%2F%2F{id}.us-east-2a.cdp.browser-use.com%2F%3Ftoken%3Dsekrit-{id}");
    for id in ["one", "two"] {
        let open = words(&["-p", "browser-use", "--session", id, "open", "https://example.com"]);
        assert!(sessions.needs_agent_browser_live_view(&thread, None, &host, &open).await);
        // More in its fragment than what connects it, or nothing that does: refused.
        for refused in [format!("https://live.browser-use.com#wss={}&readOnly=false", wss(id)), "https://live.browser-use.com#wss=".to_owned(), "https://live.browser-use.com#junk".to_owned()] {
            sessions.agent_browser_ran(&thread, None, &host, &open, true, &looked_up("opened", &refused)).await;
        }
        assert!(w.sessions().await.iter().filter(|row| row.provider_session_id == id).all(|row| !sessions.has_live_view(&row.id)));
        sessions.agent_browser_ran(&thread, None, &host, &open, true, &looked_up("opened", &format!("https://live.browser-use.com#wss={}", wss(id)))).await;
        assert!(!sessions.needs_agent_browser_live_view(&thread, None, &host, &open).await);
    }
    let rows = w.sessions().await;
    assert_eq!(rows.len(), 2);
    for row in &rows {
        assert_eq!(sessions.live_view_url(&row.id).map(|(_, url)| url), Some(format!("https://live.browser-use.com/#wss={}", wss(&row.provider_session_id))));
        assert_eq!(row.live_url.as_deref(), Some("https://live.browser-use.com/"));
        let kept = serde_json::to_string(row).unwrap();
        assert!(!says_viewer(&kept) && !kept.contains("sekrit"), "{kept}");
    }
    // One replaced: the fragment alone differs, and it is a new view.
    w.clock.advance(LOOKUP_EVERY_MS);
    let (one, two) = (&rows.iter().find(|r| r.provider_session_id == "one").unwrap().id, &rows.iter().find(|r| r.provider_session_id == "two").unwrap().id);
    let (first, _) = sessions.live_view_url(one).unwrap();
    sessions.agent_browser_ran(&thread, None, &host, &words(&["-p", "browser-use", "--session", "one", "open", "x"]), true, &looked_up("opened", "https://live.browser-use.com#wss=anew")).await;
    let (second, url) = sessions.live_view_url(one).unwrap();
    assert!(second > first && url == "https://live.browser-use.com/#wss=anew", "{url}");
    // Closed alone.
    sessions.agent_browser_ran(&thread, None, &host, &words(&["-p", "browser-use", "--session", "one", "close"]), false, &ran(0, "closed")).await;
    assert!(!sessions.has_live_view(one) && sessions.has_live_view(two));
}

/// One thread's `default` session on two machines, or of two profiles, is
/// as many browsers: each keeps its own row and live view, and is closed
/// alone.
#[tokio::test]
async fn integration_session_agent_browser_sessions_are_their_machines_and_profiles_own() {
    let w = world("bu-hosts");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    let thread = w.thread("Prices").await;
    let (one, two): (NodeId, NodeId) = ("nod_01JD0000000000000000000008".parse().unwrap(), "nod_01JD0000000000000000000009".parse().unwrap());
    let profile = browser_profile(1, "browser-use");
    let open = words(&["-p", "browser-use", "open", "https://example.com"]);
    let live_3 = LIVE_2.replace("two", "three");
    sessions.agent_browser_ran(&thread, None, &one, &open, true, &looked_up("opened", LIVE_1)).await;
    assert!(sessions.needs_agent_browser_live_view(&thread, None, &two, &open).await);
    sessions.agent_browser_ran(&thread, None, &two, &open, true, &looked_up("opened", LIVE_2)).await;
    assert!(sessions.needs_agent_browser_live_view(&thread, Some(&profile), &two, &open).await);
    sessions.agent_browser_ran(&thread, Some(&profile), &two, &open, true, &looked_up("opened", &live_3)).await;
    let rows = w.sessions().await;
    assert_eq!(rows.len(), 3);
    let view = |host: &NodeId, profile: Option<&IntegrationProfileRow>| {
        let row = rows.iter().find(|row| row.node_id.as_ref() == Some(host) && row.profile_id.as_ref() == profile.map(|p| &p.id)).expect("kept");
        sessions.live_view_url(&row.id).map(|(_, url)| url)
    };
    assert_eq!((view(&one, None).as_deref(), view(&two, None).as_deref(), view(&two, Some(&profile)).as_deref()), (Some(LIVE_1), Some(LIVE_2), Some(live_3.as_str())));
    // Back on the first machine: its own row, no fourth.
    assert!(!sessions.needs_agent_browser_live_view(&thread, None, &one, &open).await);
    sessions.agent_browser_ran(&thread, None, &one, &words(&["-p", "browser-use", "close"]), false, &ran(0, "closed")).await;
    assert_eq!(w.sessions().await.len(), 3);
    assert_eq!((view(&one, None), view(&two, None).as_deref()), (None, Some(LIVE_2)));
}

#[tokio::test]
async fn integration_session_browser_use_cloud_mcp_is_kept_renewed_and_stopped() {
    let w = world("bu-mcp");
    let mock = Mock::answering(Vec::new());
    let sessions = w.supervise(config(), mock.clone());
    let thread = w.thread("Geo prices").await;
    let sid = "550e8400-e29b-41d4-a716-446655440000";

    // Looks keep nothing; a failed start keeps nothing.
    sessions.browser_use_cloud_answered(&thread, &browser_use_plan(), &call("list_sessions", json!({})), &bu(json!({ "sessions": [{ "id": sid, "status": "running" }] }))).await;
    sessions.browser_use_cloud_answered(&thread, &browser_use_plan(), &call("list_browser_profiles", json!({})), &bu(json!({ "profiles": [] }))).await;
    let refused = json!({ "jsonrpc": "2.0", "id": 7, "result": { "isError": true, "content": [{ "type": "text", "text": "quota" }] } });
    sessions.browser_use_cloud_answered(&thread, &browser_use_plan(), &call("run_session", json!({ "task": "x" })), &refused).await;
    assert!(w.sessions().await.is_empty());

    // A start is kept: its label from its proxy's country, its row's view plain.
    sessions.browser_use_cloud_answered(&thread, &browser_use_plan(), &call("run_session", json!({ "task": "Find prices", "proxy_country": "us", "keep_alive": true })), &bu(json!({ "id": sid, "status": "created", "liveUrl": LIVE_1 }))).await;
    let rows = w.sessions().await;
    assert_eq!(rows.len(), 1);
    let row = rows[0].clone();
    assert_eq!((row.kind, row.integration_id.as_str(), row.provider_session_id.as_str(), row.label.as_str()), (IntegrationSessionKind::BrowserUseCloud, "browser-use-cloud", sid, "Cloud Browser (US)"));
    assert_eq!(row.live_url.as_deref(), Some("https://live.browser-use.com/"));
    assert!(!says_viewer(&serde_json::to_string(&row).unwrap()));
    let (first, url) = sessions.live_view_url(&row.id).expect("held");
    assert_eq!(url, LIVE_1);

    // Each read may give a new view: renewed, and it is activity.
    w.clock.advance(11_000);
    sessions.browser_use_cloud_answered(&thread, &browser_use_plan(), &call("get_session", json!({ "session_id": sid })), &bu(json!({ "id": sid, "status": "running", "live_url": LIVE_2 }))).await;
    let (second, url) = sessions.live_view_url(&row.id).expect("held");
    assert_eq!(url, LIVE_2);
    assert!(second > first && second >= u64::try_from(w.clock.now()).unwrap(), "{first} {second}");
    assert_eq!(w.session(&row.id).await.last_activity_at, w.clock.now());
    // A follow-up task keeps its label.
    sessions.browser_use_cloud_answered(&thread, &browser_use_plan(), &call("send_task", json!({ "session_id": sid, "task": "More" })), &bu(json!({ "status": "running" }))).await;
    assert_eq!(w.sessions().await.len(), 1);
    assert_eq!(w.session(&row.id).await.label, "Cloud Browser (US)");

    // Its task alone stopped: it stays, idle.
    sessions.browser_use_cloud_answered(&thread, &browser_use_plan(), &call("stop_session", json!({ "session_id": sid, "strategy": "task" })), &bu(json!({ "status": "idle" }))).await;
    assert_eq!(w.session(&row.id).await.state, IntegrationSessionState::Active);
    assert!(sessions.live_view_url(&row.id).is_some());
    // Its session stopped: ended, its view wiped, nothing more to stop.
    sessions.browser_use_cloud_answered(&thread, &browser_use_plan(), &call("stop_session", json!({ "session_id": sid })), &bu(json!({ "status": "stopped" }))).await;
    let ended = w.session(&row.id).await;
    assert_eq!((ended.state, ended.stop_reason), (IntegrationSessionState::Stopped, Some(IntegrationSessionStopReason::Manual)));
    assert_eq!(sessions.live_view_url(&row.id), None);
    assert_eq!(mock.calls.load(Ordering::SeqCst), 0);

    // One the hub did not see start, read while it runs, is kept; read as
    // ended, it ends.
    let other = "6ba7b810-9dad-11d1-80b4-00c04fd430c8";
    sessions.browser_use_cloud_answered(&thread, &browser_use_plan(), &call("get_session", json!({ "session_id": other })), &bu(json!({ "id": other, "status": "idle", "liveUrl": LIVE_1 }))).await;
    let kept = w.sessions().await.into_iter().find(|r| r.provider_session_id == other).expect("kept");
    assert_eq!((kept.state, kept.label.as_str()), (IntegrationSessionState::Active, "Cloud Browser"));
    assert!(sessions.live_view_url(&kept.id).is_some());
    sessions.browser_use_cloud_answered(&thread, &browser_use_plan(), &call("get_session", json!({ "session_id": other })), &bu(json!({ "id": other, "status": "timed_out" }))).await;
    let gone = w.session(&kept.id).await;
    assert_eq!((gone.state, gone.stop_reason), (IntegrationSessionState::Stopped, Some(IntegrationSessionStopReason::ProviderClosed)));
    assert_eq!(sessions.live_view_url(&kept.id), None);
    // A stopped one read again is never revived.
    sessions.browser_use_cloud_answered(&thread, &browser_use_plan(), &call("get_session", json!({ "session_id": other })), &bu(json!({ "id": other, "status": "stopped" }))).await;
    assert_eq!(w.sessions().await.len(), 2);
}

#[tokio::test]
async fn integration_session_live_view_is_wiped_as_a_stop_begins_and_on_demotion() {
    let w = world("bu-wipe");
    let mock = Mock::answering(Vec::new());
    let sessions = w.supervise(config(), mock.clone());
    let thread = w.thread("Geo prices").await;
    let start = |sid: &str| bu(json!({ "id": sid, "status": "running", "liveUrl": LIVE_1 }));
    sessions.browser_use_cloud_answered(&thread, &browser_use_plan(), &call("run_session", json!({ "task": "a" })), &start("s-1")).await;
    sessions.browser_use_cloud_answered(&thread, &browser_use_plan(), &call("run_session", json!({ "task": "b" })), &start("s-2")).await;
    let rows = w.sessions().await;
    let (one, two) = (rows.iter().find(|r| r.provider_session_id == "s-1").unwrap().id.clone(), rows.iter().find(|r| r.provider_session_id == "s-2").unwrap().id.clone());
    assert!(sessions.live_view_url(&one).is_some() && sessions.live_view_url(&two).is_some());
    // The member's Stop goes through the hub's teardown.
    sessions.finish_asked(one.clone()).await;
    assert_eq!(w.session(&one).await.state, IntegrationSessionState::Stopped);
    assert_eq!(sessions.live_view_url(&one), None);
    assert_eq!(mock.seen.lock().unwrap().as_slice(), &[IntegrationSessionKind::BrowserUseCloud]);
    assert_eq!(mock.rows.lock().unwrap()[0].integration_id, "browser-use-cloud");
    // A demotion wipes every view held.
    sessions.wipe_secrets();
    assert_eq!(sessions.live_view_url(&two), None);
}

fn read_only(plan: RemotePlan) -> RemotePlan {
    RemotePlan { tier: CapabilityTier::ReadOnly, ..plan }
}

#[tokio::test]
async fn integration_session_browser_use_cloud_is_one_row_across_threads_and_a_read_only_look_keeps_nothing() {
    let w = world("bu-threads");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    let a = w.thread("Prices from Dubai").await;
    let b = w.thread("Prices from London").await;
    let sid = "550e8400-e29b-41d4-a716-446655440000";

    // (a) A starts it; B reads the same id: A's row alone, its view renewed by B's read.
    sessions.browser_use_cloud_answered(&a, &browser_use_plan(), &call("run_session", json!({ "task": "x", "proxy_country": "ae" })), &bu(json!({ "id": sid, "status": "running", "liveUrl": LIVE_1 }))).await;
    sessions.browser_use_cloud_answered(&b, &browser_use_plan(), &call("get_session", json!({ "session_id": sid })), &bu(json!({ "id": sid, "status": "running", "liveUrl": LIVE_2 }))).await;
    let rows = w.sessions().await;
    assert_eq!(rows.len(), 1, "never a second row of the same browser");
    let row = rows[0].clone();
    assert_eq!(row.thread_id.as_ref(), Some(&a));
    assert_eq!(sessions.live_view_url(&row.id).map(|(_, url)| url).as_deref(), Some(LIVE_2), "each read ends the last view");
    // B's follow-up task is A's browser too, and its activity (m1).
    let before = w.session(&row.id).await.last_activity_at;
    w.clock.advance(11_000);
    sessions.browser_use_cloud_answered(&b, &browser_use_plan(), &call("send_task", json!({ "session_id": sid, "task": "more" })), &bu(json!({ "status": "running" }))).await;
    assert_eq!(w.sessions().await.len(), 1);
    assert!(w.session(&row.id).await.last_activity_at > before, "a follow-up task from another thread keeps A's browser alive");
    assert_eq!(w.session(&row.id).await.label, "Cloud Browser (AE)");

    // (b) A Read-only look keeps nothing it did not see start, and never holds its plan.
    let other = "6ba7b810-9dad-11d1-80b4-00c04fd430c8";
    sessions.browser_use_cloud_answered(&b, &read_only(browser_use_plan()), &call("get_session", json!({ "session_id": other })), &bu(json!({ "id": other, "status": "running", "liveUrl": LIVE_1 }))).await;
    assert_eq!(w.sessions().await.len(), 1, "a Read-only look adopts nothing");
    // A Read-only binding's task (refused by the engine before it leaves;
    // kept narrow here too, m3) adopts nothing either.
    let third = "7c9e6679-7425-40de-944b-e07fc1f90ae7";
    let fresh = w.thread("Third").await;
    sessions.browser_use_cloud_answered(&fresh, &read_only(browser_use_plan()), &call("run_session", json!({ "task": "y" })), &bu(json!({ "id": third, "status": "running" }))).await;
    assert!(!w.sessions().await.iter().any(|r| r.provider_session_id == third), "a Read-only task adopts nothing");
    // A kept one read Read-only first holds no plan; a Standard call's is held then.
    let started = Started { kind: IntegrationSessionKind::BrowserUseCloud, integration: "browser-use-cloud", thread: Some(&fresh), project: None, profile: None, node: None, provider_id: third, label: "Cloud Browser", live_url: None, expires_at: None };
    sessions.started(started).await.unwrap();
    let kept = w.sessions().await.into_iter().find(|r| r.provider_session_id == third).expect("kept");
    assert!(sessions.held_plan(&kept.id).is_none(), "a Read-only binding stops nothing: never held");
    sessions.browser_use_cloud_answered(&fresh, &read_only(browser_use_plan()), &call("get_session", json!({ "session_id": third })), &bu(json!({ "id": third, "status": "running" }))).await;
    assert!(sessions.held_plan(&kept.id).is_none());
    sessions.browser_use_cloud_answered(&fresh, &browser_use_plan(), &call("get_session", json!({ "session_id": third })), &bu(json!({ "id": third, "status": "running" }))).await;
    assert_eq!(sessions.held_plan(&kept.id).map(|p| p.tier), Some(CapabilityTier::Standard));

    // A stop from B ends A's browser.
    sessions.browser_use_cloud_answered(&b, &browser_use_plan(), &call("stop_session", json!({ "session_id": sid })), &bu(json!({ "status": "stopped" }))).await;
    assert_eq!(w.session(&row.id).await.state, IntegrationSessionState::Stopped);
}

#[tokio::test]
async fn integration_session_browser_use_cloud_stop_asks_for_the_whole_session_then_how_it_stands() {
    use pill_hub::integrations::sessions::browser_use_cloud_stop_with;
    let w = world("bu-stop");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    let thread = w.thread("Geo prices").await;
    let sid = "550e8400-e29b-41d4-a716-446655440000";
    sessions.browser_use_cloud_answered(&thread, &browser_use_plan(), &call("run_session", json!({ "task": "x" })), &bu(json!({ "id": sid, "status": "running" }))).await;
    let row = w.sessions().await.remove(0);
    let refused = || json!({ "jsonrpc": "2.0", "id": 1, "result": { "isError": true, "content": [{ "type": "text", "text": "upstream 500" }] } });
    let status = |s: &str| json!({ "jsonrpc": "2.0", "id": 2, "result": { "structuredContent": { "id": sid, "status": s } } });
    let run = |answers: Vec<Result<Value, String>>| {
        let calls: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
        let answers = Arc::new(Mutex::new(answers));
        let seen = calls.clone();
        let row = row.clone();
        async move {
            let done = browser_use_cloud_stop_with(&row, move |tool, args| {
                seen.lock().unwrap().push((tool.to_owned(), args));
                let next = answers.lock().unwrap().remove(0);
                async move { next }
            })
            .await;
            let calls = calls.lock().unwrap().clone();
            (done, calls)
        }
    };
    // Stopped: one call, the whole session.
    let (done, calls) = run(vec![Ok(answer(json!({ "content": [] })))]).await;
    assert_eq!(done, Ok(Teardown::Stopped));
    assert_eq!(calls, vec![("stop_session".to_owned(), json!({ "session_id": sid, "strategy": "session" }))]);
    // Gone already, by its own word.
    let gone = json!({ "jsonrpc": "2.0", "id": 1, "result": { "isError": true, "content": [{ "type": "text", "text": "Session not found" }] } });
    assert_eq!(run(vec![Ok(gone)]).await.0, Ok(Teardown::AlreadyGone));
    // Refused, then read as ended (its own timeout): a stop.
    let (done, calls) = run(vec![Ok(refused()), Ok(status("timed_out"))]).await;
    assert_eq!(done, Ok(Teardown::AlreadyGone));
    assert_eq!(calls.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>(), ["stop_session", "get_session"]);
    assert_eq!(calls[1].1, json!({ "session_id": sid }));
    // Refused, and still running: what it said, kept to be tried again.
    assert_eq!(run(vec![Ok(refused()), Ok(status("running"))]).await.0, Err("upstream 500".into()));
    // Unreachable: the engine's own word.
    assert_eq!(run(vec![Err("took too long".into())]).await.0, Err("took too long".into()));
    // No id: nothing to ask.
    let blank = IntegrationSessionRow { provider_session_id: String::new(), ..row.clone() };
    assert!(browser_use_cloud_stop_with(&blank, |_, _| async { Ok(Value::Null) }).await.is_err());
}


// ── Run Cloud's live stream (Wave 2, #49843) ──────────────────────────────────────────────────────────────

const VIEWER_1: &str = "https://ios-prod-20.run.cloud/?device=dev_1&project_id=prj_2&token=sekrit-one";
const VIEWER_2: &str = "https://ios-prod-20.run.cloud/?device=dev_1&project_id=prj_2&token=sekrit-two";

fn sim_answer(sim: &str, status: &str) -> Value {
    answer(json!({ "structuredContent": { "simulatorId": sim, "deviceName": "iPhone 16 Pro", "status": status } }))
}

#[tokio::test]
async fn integration_session_run_cloud_viewer_is_held_in_memory_alone_and_renewed_by_each_answer() {
    let w = world("rc-viewer");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    let thread = w.thread("QA").await;
    sessions.run_cloud_answered(&thread, &plan(), &call("start_simulator", json!({ "platform": "ios" })), &sim_answer("sim_v", "running"), Some(VIEWER_1)).await;
    let row = w.sessions().await.remove(0);
    assert_eq!(row.live_url.as_deref(), Some("https://ios-prod-20.run.cloud/"), "the row keeps no query");
    assert!(!serde_json::to_string(&row).unwrap().contains("sekrit"));
    let (first, url) = sessions.live_view_url(&row.id).expect("held");
    assert_eq!(url, VIEWER_1);
    // The same again is no change; `get_simulator`'s fresh one is.
    sessions.run_cloud_answered(&thread, &plan(), &call("get_simulator", json!({ "simulatorId": "sim_v" })), &sim_answer("sim_v", "running"), Some(VIEWER_1)).await;
    assert_eq!(sessions.live_view_url(&row.id).map(|(seq, _)| seq), Some(first));
    sessions.run_cloud_answered(&thread, &plan(), &call("get_simulator", json!({ "simulatorId": "sim_v" })), &sim_answer("sim_v", "running"), Some(VIEWER_2)).await;
    assert_eq!(sessions.live_view_url(&row.id), Some((first + 1, VIEWER_2.to_owned())));
    // A failed call's, a stripped one, or another host's is never taken.
    let failed = json!({ "jsonrpc": "2.0", "id": 7, "result": { "isError": true, "content": [] } });
    sessions.run_cloud_answered(&thread, &plan(), &call("get_simulator", json!({ "simulatorId": "sim_v" })), &failed, Some(VIEWER_1)).await;
    for bad in ["https://ios-prod-20.run.cloud/", "https://live.browser-use.com/?wss=x", "https://api.run.cloud/?token=x"] {
        sessions.run_cloud_answered(&thread, &plan(), &call("get_simulator", json!({ "simulatorId": "sim_v" })), &sim_answer("sim_v", "running"), Some(bad)).await;
    }
    assert_eq!(sessions.live_view_url(&row.id).map(|(_, url)| url).as_deref(), Some(VIEWER_2));
    // An agent's screenshot is still its frame.
    let shot = answer(json!({ "content": [{ "type": "image", "data": PNG, "mimeType": "image/png" }] }));
    sessions.run_cloud_answered(&thread, &plan(), &call("take_screenshot", json!({ "simulatorId": "sim_v" })), &shot, None).await;
    assert_eq!(sessions.frames(&row.id, None).len(), 1);
    // `launch_app` on another simulator carries its own.
    sessions.run_cloud_answered(&thread, &plan(), &call("launch_app", json!({ "appId": "app_1" })), &answer(json!({ "structuredContent": { "simulatorId": "sim_l", "platform": "android" } })), Some("https://android-prod-3.run.cloud/?device=d&token=t")).await;
    let launched = w.sessions().await.into_iter().find(|r| r.provider_session_id == "sim_l").expect("kept");
    assert_eq!(sessions.live_view_url(&launched.id).map(|(_, url)| url).as_deref(), Some("https://android-prod-3.run.cloud/?device=d&token=t"));
    // Stopped: wiped.
    sessions.run_cloud_answered(&thread, &plan(), &call("stop_simulator", json!({ "simulatorId": "sim_v" })), &answer(json!({ "content": [] })), None).await;
    assert_eq!(sessions.live_view_url(&row.id), None);
}

/// A provider that answers `get_simulator` as told, counting each ask.
#[derive(Default)]
struct Source {
    asks: AtomicUsize,
    said: Mutex<Vec<LiveViewAsked>>,
    wait: Mutex<Option<Duration>>,
}

impl LiveViewSource for Source {
    fn get_simulator<'a>(&'a self, _session: &'a IntegrationSessionRow, _plan: Option<RemotePlan>) -> std::pin::Pin<Box<dyn std::future::Future<Output = LiveViewAsked> + Send + 'a>> {
        Box::pin(async move {
            self.asks.fetch_add(1, Ordering::SeqCst);
            let wait = *self.wait.lock().unwrap();
            if let Some(wait) = wait {
                tokio::time::sleep(wait).await;
            }
            let mut said = self.said.lock().unwrap();
            if said.is_empty() { Err("nothing said".into()) } else { said.remove(0) }
        })
    }
}

#[tokio::test]
async fn integration_session_run_cloud_viewer_is_asked_for_again_paced_and_one_at_a_time() {
    let w = world("rc-refresh");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    let source = Arc::new(Source::default());
    sessions.set_live_source(source.clone());
    let thread = w.thread("QA").await;
    sessions.run_cloud_answered(&thread, &plan(), &call("start_simulator", json!({ "platform": "ios" })), &sim_answer("sim_r", "running"), Some(VIEWER_1)).await;
    let row = w.sessions().await.remove(0);
    let (first, _) = sessions.live_view_url(&row.id).unwrap();

    // Asked: a fresh viewer, held and numbered on.
    source.said.lock().unwrap().push(Ok((sim_answer("sim_r", "running"), Some(Zeroizing::new(VIEWER_2.to_owned())))));
    assert_eq!(sessions.refresh_live_view_url(&row.id).await, LiveViewRefresh::Renewed);
    assert_eq!(sessions.live_view_url(&row.id), Some((first + 1, VIEWER_2.to_owned())));
    // Within 15 seconds, however many screens ask: never asked again.
    for _ in 0..5 {
        assert_eq!(sessions.refresh_live_view_url(&row.id).await, LiveViewRefresh::Paced);
    }
    assert_eq!(source.asks.load(Ordering::SeqCst), 1);
    // Past it: asked again; nothing new is no change.
    w.clock.advance(LIVE_VIEW_REFRESH_EVERY_MS);
    source.said.lock().unwrap().push(Ok((sim_answer("sim_r", "running"), Some(Zeroizing::new(VIEWER_2.to_owned())))));
    assert_eq!(sessions.refresh_live_view_url(&row.id).await, LiveViewRefresh::Unchanged);
    assert_eq!(source.asks.load(Ordering::SeqCst), 2);

    // One ask at a time: two screens at once ask once.
    w.clock.advance(LIVE_VIEW_REFRESH_EVERY_MS);
    *source.wait.lock().unwrap() = Some(Duration::from_millis(100));
    source.said.lock().unwrap().push(Ok((sim_answer("sim_r", "running"), Some(Zeroizing::new(VIEWER_1.to_owned())))));
    let (a, b) = tokio::join!(sessions.refresh_live_view_url(&row.id), sessions.refresh_live_view_url(&row.id));
    let mut both = [a, b];
    both.sort_by_key(|r| format!("{r:?}"));
    assert_eq!(both, [LiveViewRefresh::Paced, LiveViewRefresh::Renewed]);
    assert_eq!(source.asks.load(Ordering::SeqCst), 3);
    *source.wait.lock().unwrap() = None;

    // A provider that could not be asked leaves the view as it was.
    w.clock.advance(LIVE_VIEW_REFRESH_EVERY_MS);
    assert_eq!(sessions.refresh_live_view_url(&row.id).await, LiveViewRefresh::NotAsked);
    assert!(sessions.live_view_url(&row.id).is_some());

    // The provider says it ended: kept stopped as the provider's, its view wiped.
    w.clock.advance(LIVE_VIEW_REFRESH_EVERY_MS);
    source.said.lock().unwrap().push(Ok((sim_answer("sim_r", "stopped"), None)));
    assert_eq!(sessions.refresh_live_view_url(&row.id).await, LiveViewRefresh::Ended);
    let ended = w.session(&row.id).await;
    assert_eq!((ended.state, ended.stop_reason), (IntegrationSessionState::Stopped, Some(IntegrationSessionStopReason::ProviderClosed)));
    assert_eq!(sessions.live_view_url(&row.id), None);
    // Never asked for one that no longer runs, nor for a cloud browser.
    w.clock.advance(LIVE_VIEW_REFRESH_EVERY_MS);
    assert_eq!(sessions.refresh_live_view_url(&row.id).await, LiveViewRefresh::NotAsked);
    sessions.browser_use_cloud_answered(&thread, &browser_use_plan(), &call("run_session", json!({ "task": "x" })), &bu(json!({ "id": "s-bu", "status": "running", "liveUrl": LIVE_1 }))).await;
    let browser = w.sessions().await.into_iter().find(|r| r.provider_session_id == "s-bu").unwrap();
    assert_eq!(sessions.refresh_live_view_url(&browser.id).await, LiveViewRefresh::NotAsked);
    assert_eq!(source.asks.load(Ordering::SeqCst), 5);
}

#[tokio::test]
async fn integration_session_run_cloud_simulator_is_one_row_across_threads_and_a_read_only_look_adopts_nothing() {
    let w = world("rc-threads");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    let a = w.thread("A").await;
    let b = w.thread("B").await;
    sessions.run_cloud_answered(&a, &plan(), &call("start_simulator", json!({ "platform": "ios" })), &sim_answer("sim_x", "running"), Some(VIEWER_1)).await;
    let row = w.sessions().await.remove(0);
    // B looks at A's simulator (it runs) and drives it: A's row alone, its view renewed for A's screens.
    w.clock.advance(11_000);
    sessions.run_cloud_answered(&b, &plan(), &call("get_simulator", json!({ "simulatorId": "sim_x" })), &sim_answer("sim_x", "running"), Some(VIEWER_2)).await;
    sessions.run_cloud_answered(&b, &plan(), &call("tap", json!({ "simulatorId": "sim_x", "x": 1, "y": 2 })), &answer(json!({ "content": [] })), None).await;
    let rows = w.sessions().await;
    assert_eq!(rows.len(), 1, "never a second row of the same simulator");
    assert_eq!(rows[0].thread_id.as_ref(), Some(&a));
    assert!(rows[0].last_activity_at > row.last_activity_at, "B's work is its activity");
    assert_eq!(sessions.live_view_url(&row.id).map(|(_, url)| url).as_deref(), Some(VIEWER_2));
    // A Read-only look at one nobody keeps adopts nothing, nor holds its plan.
    sessions.run_cloud_answered(&b, &read_only(plan()), &call("get_simulator", json!({ "simulatorId": "sim_y" })), &sim_answer("sim_y", "running"), Some(VIEWER_1)).await;
    sessions.run_cloud_answered(&b, &read_only(plan()), &call("tap", json!({ "simulatorId": "sim_y" })), &answer(json!({ "content": [] })), None).await;
    assert!(!w.sessions().await.iter().any(|r| r.provider_session_id == "sim_y"), "a Read-only binding adopts nothing");
    // Nor by a launch it reads (`get_app_launch`, a read a Read-only binding may call), nor a start.
    sessions.run_cloud_answered(&b, &read_only(plan()), &call("get_app_launch", json!({ "launchId": "l_1" })), &answer(json!({ "structuredContent": { "simulatorId": "sim_z", "status": "running" } })), Some(VIEWER_1)).await;
    sessions.run_cloud_answered(&b, &read_only(plan()), &call("start_simulator", json!({ "platform": "ios" })), &sim_answer("sim_w", "running"), Some(VIEWER_1)).await;
    assert!(!w.sessions().await.iter().any(|r| r.provider_session_id == "sim_z" || r.provider_session_id == "sim_w"), "a Read-only launch read or start keeps nothing");
    // A Read-only launch read of A's simulator is A's row, never a second.
    sessions.run_cloud_answered(&b, &read_only(plan()), &call("get_app_launch", json!({ "launchId": "l_2" })), &answer(json!({ "structuredContent": { "simulatorId": "sim_x", "status": "running" } })), None).await;
    assert_eq!(w.sessions().await.iter().filter(|r| r.provider_session_id == "sim_x").count(), 1);
    // B's stop ends A's simulator.
    sessions.run_cloud_answered(&b, &plan(), &call("stop_simulator", json!({ "simulatorId": "sim_x" })), &answer(json!({ "content": [] })), None).await;
    assert_eq!(w.session(&row.id).await.state, IntegrationSessionState::Stopped);
}


#[tokio::test]
async fn integration_session_live_view_is_held_to_its_own_provider() {
    let w = world("provider-bound");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    let thread = w.thread("QA").await;
    let host: NodeId = "nod_01JD0000000000000000000008".parse().unwrap();
    // A page a cloud browser reads prints a simulator's viewer (one an attacker holds): never the browser's live view.
    sessions.agent_browser_ran(&thread, None, &host, &words(&["-p", "browser-use", "open", "https://example.com"]), true, &looked_up(&format!("live {VIEWER_1}"), VIEWER_1)).await;
    let browser = w.sessions().await.into_iter().find(|r| r.kind == IntegrationSessionKind::BrowserUseCloud).expect("kept");
    assert_eq!(sessions.live_view_url(&browser.id), None, "a browser never takes a Run Cloud viewer from what it reads");
    sessions.agent_browser_ran(&thread, None, &host, &words(&["snapshot"]), true, &looked_up("tree", LIVE_1)).await;
    assert_eq!(sessions.live_view_url(&browser.id).map(|(_, url)| url).as_deref(), Some(LIVE_1));
    sessions.browser_use_cloud_answered(&thread, &browser_use_plan(), &call("run_session", json!({ "task": "x" })), &bu(json!({ "id": "s-b", "status": "running", "liveUrl": VIEWER_2 }))).await;
    let remote = w.sessions().await.into_iter().find(|r| r.provider_session_id == "s-b").expect("kept");
    assert_eq!(sessions.live_view_url(&remote.id), None, "nor from Browser Use's own answer");
    // A simulator never takes Browser Use's viewer.
    sessions.run_cloud_answered(&thread, &plan(), &call("start_simulator", json!({ "platform": "ios" })), &sim_answer("sim_p", "running"), Some(LIVE_1)).await;
    let sim = w.sessions().await.into_iter().find(|r| r.provider_session_id == "sim_p").expect("kept");
    assert_eq!(sessions.live_view_url(&sim.id), None);
}

#[tokio::test]
async fn integration_session_an_agents_look_that_says_ended_ends_the_simulator() {
    let w = world("rc-look-ended");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    let thread = w.thread("QA").await;
    sessions.run_cloud_answered(&thread, &plan(), &call("start_simulator", json!({ "platform": "ios" })), &sim_answer("sim_e", "running"), Some(VIEWER_1)).await;
    let row = w.sessions().await.remove(0);
    assert!(sessions.live_view_url(&row.id).is_some());
    sessions.run_cloud_answered(&thread, &plan(), &call("get_simulator", json!({ "simulatorId": "sim_e" })), &sim_answer("sim_e", "stopped"), Some(VIEWER_2)).await;
    let ended = w.session(&row.id).await;
    assert_eq!((ended.state, ended.stop_reason), (IntegrationSessionState::Stopped, Some(IntegrationSessionStopReason::ProviderClosed)));
    assert_eq!(sessions.live_view_url(&row.id), None, "its view wiped, never the one the ended look carried");
}

/// A session whose stop its provider refused, left `teardown_failed`.
async fn stuck(w: &World, sessions: &Sessions, id: &IntegrationSessionId) {
    sessions.finish(id.clone(), IntegrationSessionStopReason::IdleTtl).await;
    assert_eq!(w.session(id).await.state, IntegrationSessionState::TeardownFailed);
}

async fn cloud_browser(w: &World, sessions: &Sessions, thread: &ThreadId, plan: &RemotePlan, sid: &str) -> IntegrationSessionId {
    sessions.browser_use_cloud_answered(thread, plan, &call("run_session", json!({ "task": "x" })), &bu(json!({ "session_id": sid, "status": "running" }))).await;
    let live = w.sessions().await.into_iter().find(|row| row.provider_session_id == sid && row.state == IntegrationSessionState::Active);
    live.expect("the cloud browser is kept").id
}

/// itm_01MASYN0SSX4K92ERSNQ1TZRXY: one whose stop failed ends by a later
/// stop, or a look that says it ended, from its own thread or another; a
/// look that says it still runs leaves it as it is.
#[tokio::test]
async fn integration_session_a_failed_teardown_ends_by_a_later_stop_or_look() {
    let w = world("failed-ends");
    let sessions = w.supervise(config(), Mock::answering(vec![Err("500 upstream".into())]));
    let (a, b) = (w.thread("A").await, w.thread("B").await);
    let bu_plan = browser_use_plan();
    for (n, by) in [&a, &b].into_iter().enumerate() {
        for (tool, status, reason) in [("get_session", "stopped", IntegrationSessionStopReason::ProviderClosed), ("stop_session", "stopped", IntegrationSessionStopReason::Manual)] {
            let sid = format!("s-{n}-{tool}");
            let id = cloud_browser(&w, &sessions, &a, &bu_plan, &sid).await;
            stuck(&w, &sessions, &id).await;
            // Its task alone stopped is no end of it.
            sessions.browser_use_cloud_answered(by, &bu_plan, &call("stop_session", json!({ "session_id": sid, "strategy": "task" })), &bu(json!({ "status": "idle" }))).await;
            assert_eq!(w.session(&id).await.state, IntegrationSessionState::TeardownFailed);
            sessions.browser_use_cloud_answered(by, &bu_plan, &call(tool, json!({ "session_id": sid })), &bu(json!({ "session_id": sid, "status": status }))).await;
            let row = w.session(&id).await;
            assert_eq!((row.state, row.stop_reason, row.error), (IntegrationSessionState::Stopped, Some(reason), None), "{sid}");
        }
        for (tool, reason) in [("get_simulator", IntegrationSessionStopReason::ProviderClosed), ("stop_simulator", IntegrationSessionStopReason::Manual)] {
            let sim = format!("sim-{n}-{tool}");
            let id = start_sim(&w, &sessions, &a, &sim).await;
            stuck(&w, &sessions, &id).await;
            sessions.run_cloud_answered(by, &plan(), &call(tool, json!({ "simulatorId": sim })), &sim_answer(&sim, "stopped"), None).await;
            let row = w.session(&id).await;
            assert_eq!((row.state, row.stop_reason, row.error), (IntegrationSessionState::Stopped, Some(reason), None), "{sim}");
        }
    }
}

/// A call that names no session ends the thread's only running one, though
/// one whose stop failed is there too; never either of two.
#[tokio::test]
async fn integration_session_an_unnamed_stop_is_the_running_ones_before_a_failed_ones() {
    let w = world("unnamed-stop");
    let sessions = w.supervise(config(), Mock::answering(vec![Err("500 upstream".into())]));
    let thread = w.thread("QA").await;
    let failed = start_sim(&w, &sessions, &thread, "sim_failed").await;
    stuck(&w, &sessions, &failed).await;
    let running = start_sim(&w, &sessions, &thread, "sim_running").await;
    let stop = || call("stop_simulator", json!({}));
    let stopped = answer(json!({ "content": [] }));
    sessions.run_cloud_answered(&thread, &plan(), &stop(), &stopped, None).await;
    assert_eq!((w.session(&running).await.state, w.session(&failed).await.state), (IntegrationSessionState::Stopped, IntegrationSessionState::TeardownFailed));
    sessions.run_cloud_answered(&thread, &plan(), &stop(), &stopped, None).await;
    assert_eq!(w.session(&failed).await.state, IntegrationSessionState::Stopped, "the only one left");
}

/// `list_sessions` ends the ones kept under its own sign-in that it says
/// ended, running or stuck; it keeps none, touches none that run, and never
/// ends another profile's.
#[tokio::test]
async fn integration_session_a_list_ends_what_it_says_ended_and_keeps_nothing() {
    let w = world("bu-list");
    let sessions = w.supervise(config(), Mock::answering(vec![Err("500 upstream".into())]));
    let (a, b) = (w.thread("A").await, w.thread("B").await);
    let of = |profile: &str| RemotePlan { token_key: pill_hub::remote_mcp::token_key("browser-use-cloud", Some(profile)), ..browser_use_plan() };
    let (mine, others) = (of("ipf_01JD0000000000000000000001"), of("ipf_01JD0000000000000000000002"));
    let active = cloud_browser(&w, &sessions, &a, &mine, "s-active").await;
    let failed = cloud_browser(&w, &sessions, &a, &mine, "s-failed").await;
    stuck(&w, &sessions, &failed).await;
    let running = cloud_browser(&w, &sessions, &a, &mine, "s-running").await;
    let elsewhere = cloud_browser(&w, &sessions, &a, &others, "s-elsewhere").await;
    assert_ne!(w.session(&elsewhere).await.profile_id, w.session(&active).await.profile_id);
    let before = w.session(&running).await;

    let listed = json!({ "sessions": [
        { "session_id": "s-active", "status": "stopped", "live_url": null },
        { "session_id": "s-failed", "status": "timed_out" },
        { "session_id": "s-running", "status": "running" },
        { "session_id": "s-elsewhere", "status": "stopped" },
        { "session_id": "s-unseen", "status": "running" },
        { "session_id": "s-unseen-too", "status": "stopped" },
    ], "total": 6, "page": 1, "page_size": 20 });
    // A list that failed says nothing.
    let refused = json!({ "jsonrpc": "2.0", "id": 7, "result": { "isError": true, "content": [{ "type": "text", "text": listed.to_string() }] } });
    sessions.browser_use_cloud_answered(&b, &mine, &call("list_sessions", json!({})), &refused).await;
    assert_eq!(w.session(&active).await.state, IntegrationSessionState::Active);

    w.clock.advance(11_000);
    sessions.browser_use_cloud_answered(&b, &mine, &call("list_sessions", json!({})), &bu(listed)).await;
    for id in [&active, &failed] {
        let row = w.session(id).await;
        assert_eq!((row.state, row.stop_reason), (IntegrationSessionState::Stopped, Some(IntegrationSessionStopReason::ProviderClosed)));
    }
    assert_eq!(w.session(&running).await, before, "one that runs is left as it was");
    assert_eq!(w.session(&elsewhere).await.state, IntegrationSessionState::Active, "another profile's");
    assert_eq!(w.sessions().await.len(), 4, "none kept from a list");
}

fn not_found() -> Value {
    json!({ "jsonrpc": "2.0", "id": 7, "result": { "isError": true, "content": [{ "type": "text", "text": "Session not found" }] } })
}

/// One whose stop is still under way (its provider away), or failed, ends as
/// well by its provider's word that it is gone.
#[tokio::test]
async fn integration_session_one_owing_a_stop_ends_when_its_provider_says_it_is_gone() {
    for (said, owing) in [("the machine is away", IntegrationSessionState::Stopping), ("500 upstream", IntegrationSessionState::TeardownFailed)] {
        let w = world(&format!("owing-{}", owing.as_str()));
        let sessions = w.supervise(config(), Mock::answering(vec![Err(said.into())]));
        let thread = w.thread("QA").await;
        let bu_plan = browser_use_plan();
        for (tool, reason) in [("get_session", IntegrationSessionStopReason::ProviderClosed), ("stop_session", IntegrationSessionStopReason::Manual)] {
            for (n, says) in [not_found(), bu(json!({ "status": "stopped" }))].into_iter().enumerate() {
                let sid = format!("s-{tool}-{n}");
                let id = cloud_browser(&w, &sessions, &thread, &bu_plan, &sid).await;
                sessions.finish(id.clone(), IntegrationSessionStopReason::IdleTtl).await;
                assert_eq!(w.session(&id).await.state, owing, "{sid}");
                sessions.browser_use_cloud_answered(&thread, &bu_plan, &call(tool, json!({ "session_id": sid })), &says).await;
                let row = w.session(&id).await;
                assert_eq!((row.state, row.stop_reason, row.error), (IntegrationSessionState::Stopped, Some(reason), None), "{sid}");
            }
        }
        let sim = start_sim(&w, &sessions, &thread, "sim_gone").await;
        sessions.finish(sim.clone(), IntegrationSessionStopReason::IdleTtl).await;
        assert_eq!(w.session(&sim).await.state, owing);
        sessions.run_cloud_answered(&thread, &plan(), &call("stop_simulator", json!({ "simulatorId": "sim_gone" })), &not_found(), None).await;
        assert_eq!(w.session(&sim).await.state, IntegrationSessionState::Stopped);
    }
}

/// Two profiles on one thread: what one's account does not know, or stops
/// without naming it, says nothing of the other's, which may still run (and
/// be billed) there.
#[tokio::test]
async fn integration_session_another_profiles_not_found_ends_nothing_on_the_same_thread() {
    let w = world("two-profiles");
    let sessions = w.supervise(config(), Mock::answering(vec![Err("500 upstream".into())]));
    let thread = w.thread("QA").await;
    let of = |plan: RemotePlan, profile: &str| RemotePlan { token_key: pill_hub::remote_mcp::token_key(&plan.integration, Some(profile)), ..plan };
    let (a, b) = ("ipf_01JD0000000000000000000001", "ipf_01JD0000000000000000000002");

    let (bu_a, bu_b) = (of(browser_use_plan(), a), of(browser_use_plan(), b));
    let failed = cloud_browser(&w, &sessions, &thread, &bu_a, "s-failed").await;
    stuck(&w, &sessions, &failed).await;
    let active = cloud_browser(&w, &sessions, &thread, &bu_a, "s-active").await;
    for tool in ["get_session", "stop_session"] {
        for args in [json!({ "session_id": "s-failed" }), json!({ "session_id": "s-active" }), json!({})] {
            sessions.browser_use_cloud_answered(&thread, &bu_b, &call(tool, args), &not_found()).await;
        }
    }
    assert_eq!((w.session(&active).await.state, w.session(&failed).await.state), (IntegrationSessionState::Active, IntegrationSessionState::TeardownFailed));

    let (rc_a, rc_b) = (of(plan(), a), of(plan(), b));
    let start = |sim: &'static str| (call("start_simulator", json!({ "platform": "ios" })), sim_answer(sim, "running"));
    for sim in ["sim_failed", "sim_active"] {
        let (message, said) = start(sim);
        sessions.run_cloud_answered(&thread, &rc_a, &message, &said, None).await;
        if sim == "sim_failed" {
            let id = w.sessions().await.into_iter().find(|row| row.provider_session_id == sim).expect("kept").id;
            stuck(&w, &sessions, &id).await;
        }
    }
    for args in [json!({ "simulatorId": "sim_failed" }), json!({ "simulatorId": "sim_active" }), json!({})] {
        sessions.run_cloud_answered(&thread, &rc_b, &call("stop_simulator", args), &not_found(), None).await;
    }
    let state = |rows: &[IntegrationSessionRow], sim: &str| rows.iter().find(|row| row.provider_session_id == sim).map(|row| row.state);
    let rows = w.sessions().await;
    assert_eq!((state(&rows, "sim_active"), state(&rows, "sim_failed")), (Some(IntegrationSessionState::Active), Some(IntegrationSessionState::TeardownFailed)));

    // Its own profile's word ends each.
    for sid in ["s-failed", "s-active"] {
        sessions.browser_use_cloud_answered(&thread, &bu_a, &call("get_session", json!({ "session_id": sid })), &not_found()).await;
    }
    for sim in ["sim_failed", "sim_active"] {
        sessions.run_cloud_answered(&thread, &rc_a, &call("stop_simulator", json!({ "simulatorId": sim })), &not_found(), None).await;
    }
    assert!(w.sessions().await.iter().all(|row| row.state == IntegrationSessionState::Stopped));
}

// ------------------------------------------------ cloud sandboxes' screens

/// A provider of screens that answers as told, noting what it was asked.
struct Screens {
    asked: Mutex<Vec<String>>,
    /// Whether it holds its agent back itself (Linux), or never (Windows,
    /// macOS): then it always says the agent drives.
    pausable: bool,
    fails: Mutex<Option<&'static str>>,
    /// Who it says drives it, asked with nothing changed.
    drives: Mutex<ScreenController>,
    streams: AtomicUsize,
    /// How often it was asked to let go of what no screen has.
    looked: AtomicUsize,
}

impl Screens {
    fn new(pausable: bool) -> Arc<Screens> {
        Arc::new(Screens { asked: Mutex::default(), pausable, fails: Mutex::default(), drives: Mutex::new(ScreenController::Agent), streams: AtomicUsize::new(0), looked: AtomicUsize::new(0) })
    }

    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }

    /// Notes `what`, refused where it is what fails now.
    fn note(&self, what: String) -> Result<(), String> {
        let fails = self.fails.lock().unwrap().is_some_and(|fails| what.starts_with(fails));
        self.asked.lock().unwrap().push(what);
        if fails { Err("the provider is down".into()) } else { Ok(()) }
    }
}

type Answer<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, String>> + Send + 'a>>;

impl ScreenProvider for Screens {
    fn control<'a>(&'a self, _session: &'a IntegrationSessionRow, to: ScreenController) -> Answer<'a, ScreenControl> {
        Box::pin(async move {
            self.note(to.as_str().to_owned())?;
            Ok(ScreenControl { controller: if self.pausable { to } else { ScreenController::Agent }, agent_pausable: self.pausable })
        })
    }

    fn look<'a>(&'a self, _session: &'a IntegrationSessionRow) -> Answer<'a, ScreenControl> {
        Box::pin(async move {
            self.note("look".into())?;
            Ok(ScreenControl { controller: *self.drives.lock().unwrap(), agent_pausable: self.pausable })
        })
    }

    fn stream<'a>(&'a self, session: &'a IntegrationSessionRow, view_only: bool) -> Answer<'a, Zeroizing<String>> {
        Box::pin(async move {
            self.note(if view_only { "stream view-only".into() } else { "stream interactive".to_owned() })?;
            let n = self.streams.fetch_add(1, Ordering::SeqCst) + 1;
            Ok(Zeroizing::new(format!("https://dashboard.instabox.sh/desktop/{}#token=tok{n}", session.provider_session_id)))
        })
    }

    fn revoke<'a>(&'a self, _session: &'a IntegrationSessionRow) -> Answer<'a, ()> {
        Box::pin(async move { self.note("revoke".into()) })
    }

    fn let_go_unused<'a>(&'a self) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            self.looked.fetch_add(1, Ordering::SeqCst);
        })
    }
}

fn provider_id() -> SandboxProviderId {
    "sbx_01JD0000000000000000000001".parse().unwrap()
}

/// A running screen on `os` of a thread's, shown by `mode`.
async fn screen(sessions: &Sessions, thread: &ThreadId, sandbox: &str, os: SandboxOs, mode: LiveStreamMode) -> IntegrationSessionId {
    let kind = if os == SandboxOs::Android { IntegrationSessionKind::SandboxAndroid } else { IntegrationSessionKind::SandboxDesktop };
    let provider = provider_id();
    let row = sessions.screen_opened(ScreenOpened { kind, thread, provider: &provider, sandbox, label: "A screen", os, made: true, expires_at: None }).await.unwrap();
    sessions.screen_said(&row, ScreenSaid { mode: Some(mode), size: Some((1280, 800)), ..ScreenSaid::default() }).await.unwrap();
    row.id
}

fn control_of(row: &IntegrationSessionRow) -> (Option<ScreenController>, Option<bool>) {
    (row.controller, row.agent_paused)
}

const AGENTS: (Option<ScreenController>, Option<bool>) = (Some(ScreenController::Agent), Some(false));
const PERSONS: (Option<ScreenController>, Option<bool>) = (Some(ScreenController::Human), Some(true));

/// C2 and C3: one gate on every OS, whether or not the provider holds its
/// agent back itself: while a person drives, none of the agent's input is
/// sent, and the row says so; handed back, it is again.
#[tokio::test]
async fn integration_session_a_screens_control_gate_is_one_on_every_os() {
    for (n, os) in SandboxOs::ALL.into_iter().enumerate() {
        let w = world(&format!("screen-gate-{n}"));
        let sessions = w.supervise(config(), Mock::answering(Vec::new()));
        let provider = Screens::new(matches!(os, SandboxOs::Linux | SandboxOs::Android));
        sessions.set_screens(provider.clone());
        let thread = w.thread("Drive it").await;
        let id = screen(&sessions, &thread, "m_1", os, LiveStreamMode::Vnc).await;
        let row = w.session(&id).await;
        assert_eq!((row.sandbox_os, row.live_stream_mode, row.width.zip(row.height), row.sandbox_made), (Some(os), Some(LiveStreamMode::Vnc), Some((1280, 800)), Some(true)), "{os:?}");
        assert_eq!(control_of(&row), AGENTS, "{os:?}");
        assert_eq!(sessions.screen_input(&id, async { 1 }).await, Ok(1), "{os:?}");

        sessions.takeover(&id, ScreenController::Human).await.unwrap();
        assert_eq!(control_of(&w.session(&id).await), PERSONS, "{os:?}");
        let ran = AtomicUsize::new(0);
        let refused = sessions.screen_input(&id, async { ran.fetch_add(1, Ordering::SeqCst) }).await;
        assert_eq!((refused, ran.load(Ordering::SeqCst)), (Err(InputRefused::HumanInControl), 0), "{os:?}: never sent");
        assert_eq!(provider.asked(), ["human"], "{os:?}");
        // Pressed again: nothing changes.
        sessions.takeover(&id, ScreenController::Human).await.unwrap();
        assert!(provider.asked().is_empty(), "{os:?}");

        sessions.takeover(&id, ScreenController::Agent).await.unwrap();
        assert_eq!(control_of(&w.session(&id).await), AGENTS, "{os:?}");
        assert_eq!(provider.asked(), ["agent"], "{os:?}: handed back explicitly");
        assert_eq!(sessions.screen_input(&id, async { 2 }).await, Ok(2), "{os:?}");
    }
}

/// A person who takes over while the agent is at it is never beside it: a
/// take over waits a little for what is under way, then cuts it off.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn integration_session_a_take_over_never_lands_beside_the_agents_input() {
    let w = world("screen-cut");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    sessions.set_screens(Screens::new(true));
    let thread = w.thread("Drive it").await;
    let id = screen(&sessions, &thread, "m_1", SandboxOs::Linux, LiveStreamMode::Vnc).await;
    // One `takes` long, and when it is under way.
    let input = |takes: Duration| {
        let (sessions, id) = (sessions.clone(), id.clone());
        let (began, begun) = tokio::sync::oneshot::channel();
        let act = async move {
            let _ = began.send(());
            tokio::time::sleep(takes).await;
        };
        (tokio::spawn(async move { sessions.screen_input(&id, act).await }), begun)
    };
    // One that ends soon ends by itself.
    let (quick, begun) = input(Duration::from_millis(300));
    begun.await.expect("sent");
    sessions.takeover(&id, ScreenController::Human).await.unwrap();
    assert_eq!(quick.await.unwrap(), Ok(()));
    sessions.takeover(&id, ScreenController::Agent).await.unwrap();
    // One that does not is cut off.
    let (slow, begun) = input(Duration::from_secs(600));
    begun.await.expect("sent");
    sessions.takeover(&id, ScreenController::Human).await.unwrap();
    assert_eq!(slow.await.unwrap(), Err(InputRefused::CutOff));
    // One asked since is refused.
    assert_eq!(sessions.screen_input(&id, async {}).await, Err(InputRefused::HumanInControl));
}

/// A take over keeps its place while it cuts off what is under way: every
/// input there then is cut off, and none asked after it is ever sent, however
/// many overlap; nor is any cut left for one after.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn integration_session_no_input_asked_after_a_take_over_goes_before_it() {
    let w = world("screen-overlap");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    sessions.set_screens(Screens::new(true));
    let thread = w.thread("Drive it").await;
    let id = screen(&sessions, &thread, "m_1", SandboxOs::Linux, LiveStreamMode::Vnc).await;
    let sent = Arc::new(AtomicUsize::new(0));
    // One that never ends by itself.
    let input = || {
        let (sessions, id, sent) = (sessions.clone(), id.clone(), sent.clone());
        tokio::spawn(async move {
            let act = async move {
                sent.fetch_add(1, Ordering::SeqCst);
                std::future::pending::<()>().await;
            };
            sessions.screen_input(&id, act).await
        })
    };
    for round in 0..2 {
        let under_way = [input(), input()];
        while sent.load(Ordering::SeqCst) < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let taking = {
            let (sessions, id) = (sessions.clone(), id.clone());
            tokio::spawn(async move {
                let began = std::time::Instant::now();
                (sessions.takeover(&id, ScreenController::Human).await, began.elapsed())
            })
        };
        // Asked while the take over waits, and still there as it cuts.
        let mut after = Vec::new();
        for _ in 0..3 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            after.push(input());
        }
        let (taken, took) = taking.await.unwrap();
        taken.unwrap();
        assert!((3_000..10_000).contains(&took.as_millis()), "{round}: its grace, and behind nothing asked since: {took:?}");
        for cut in under_way {
            assert_eq!(cut.await.unwrap(), Err(InputRefused::CutOff), "{round}");
        }
        for late in after {
            assert_eq!(late.await.unwrap(), Err(InputRefused::HumanInControl), "{round}");
        }
        assert_eq!(sent.swap(0, Ordering::SeqCst), 2, "{round}: none of those asked since was sent");
        sessions.takeover(&id, ScreenController::Agent).await.unwrap();
    }
    assert_eq!(sessions.screen_input(&id, async { 1 }).await, Ok(1), "nothing left of the cuts");
}

/// What an input heard of a person at the provider is weighed before control
/// changes hands again: a hand back asked meanwhile stands.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn integration_session_an_old_word_of_a_person_never_undoes_a_hand_back() {
    let w = world("screen-stale");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    let provider = Screens::new(true);
    sessions.set_screens(provider.clone());
    let thread = w.thread("Drive it").await;
    let id = screen(&sessions, &thread, "m_1", SandboxOs::Linux, LiveStreamMode::Vnc).await;
    let (says, said) = tokio::sync::oneshot::channel::<()>();
    let heard = {
        let (sessions, id) = (sessions.clone(), id.clone());
        tokio::spawn(async move { sessions.screen_input_told(&id, async { said.await.unwrap() }, |()| true).await })
    };
    tokio::time::sleep(Duration::from_millis(100)).await;
    let back = {
        let (sessions, id) = (sessions.clone(), id.clone());
        tokio::spawn(async move { sessions.takeover(&id, ScreenController::Agent).await })
    };
    tokio::time::sleep(Duration::from_millis(100)).await;
    says.send(()).unwrap();
    assert_eq!(heard.await.unwrap(), Ok(()));
    back.await.unwrap().unwrap();
    assert_eq!((provider.asked(), control_of(&w.session(&id).await)), (vec!["agent".to_owned()], AGENTS), "handed back after it was heard");
}

/// Started again, a screen is never taken from a person who has it, whatever
/// is asked of it; one who takes it over meanwhile has it, and the start is
/// let go of. One that never ran is not taken over, and stops if it fails.
#[tokio::test(start_paused = true)]
async fn integration_session_a_start_never_takes_a_screen_from_a_person() {
    let w = world("screen-start-held");
    let sessions = w.supervise(config(), Mock::answering(vec![Ok(Teardown::Stopped)]));
    let provider = Screens::new(true);
    sessions.set_screens(provider.clone());
    let thread = w.thread("Drive it").await;
    let id = screen(&sessions, &thread, "m_1", SandboxOs::Linux, LiveStreamMode::Vnc).await;
    let (mut seat, _) = sessions.viewer(&id).await.map_err(|refused| format!("{refused:?}")).unwrap();
    sessions.takeover(&id, ScreenController::Human).await.unwrap();
    provider.asked();
    let ran = AtomicUsize::new(0);
    let again = sessions.screen_starting(&id, |_| async { Ok(ran.fetch_add(1, Ordering::SeqCst)) }).await;
    assert_eq!((again, ran.load(Ordering::SeqCst)), (Err(StartRefused::HumanInControl), 0));
    let on = provider_id();
    let opened = |sandbox: &'static str| ScreenOpened { kind: IntegrationSessionKind::SandboxDesktop, thread: &thread, provider: &on, sandbox, label: "Again", os: SandboxOs::Linux, made: true, expires_at: None };
    assert!(sessions.screen_opened(opened("m_1")).await.unwrap_err().contains("human_in_control"));
    assert_eq!((w.session(&id).await.label.as_str(), control_of(&w.session(&id).await)), ("A screen", PERSONS));
    assert!(tokio::time::timeout(Duration::from_secs(5), seat.over()).await.is_err(), "their VNC goes on");
    // Theirs still: renewed, and handed back once they are gone.
    sessions.tend_screens().await;
    assert_eq!(provider.asked(), ["human"]);
    sessions.takeover(&id, ScreenController::Agent).await.unwrap();

    let starting = {
        let (sessions, id) = (sessions.clone(), id.clone());
        tokio::spawn(async move { sessions.screen_starting(&id, |_| std::future::pending::<Result<(), String>>()).await })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    sessions.takeover(&id, ScreenController::Human).await.unwrap();
    assert_eq!(starting.await.unwrap(), Err(StartRefused::HumanInControl));
    assert_eq!(control_of(&w.session(&id).await), PERSONS);

    let fresh = sessions.screen_opened(opened("m_2")).await.unwrap().id;
    for to in [ScreenController::Human, ScreenController::Agent] {
        assert!(sessions.takeover(&fresh, to).await.unwrap_err().contains("still starting"), "{to:?}");
    }
    let failed = sessions.screen_starting(&fresh, |_| async { Err::<(), _>("no desktop".to_owned()) }).await;
    assert_eq!(failed, Err(StartRefused::Failed("no desktop".into())));
    assert_eq!(w.session(&fresh).await.state, IntegrationSessionState::Stopped, "it never ran");
    assert_eq!(sessions.screen_starting(&fresh, |_| async { Ok(()) }).await, Err(StartRefused::Ended));
}

/// A start cut off for a person who takes the screen over, where the screen
/// was stopped meanwhile, says it was stopped: nobody has it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn integration_session_a_start_cut_off_once_stopped_says_it_was_stopped() {
    let w = world("screen-start-stopped");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    sessions.set_screens(Screens::new(true));
    let thread = w.thread("Drive it").await;
    let id = screen(&sessions, &thread, "m_1", SandboxOs::Linux, LiveStreamMode::Vnc).await;
    let (began, begun) = tokio::sync::oneshot::channel::<()>();
    let starting = {
        let (sessions, id) = (sessions.clone(), id.clone());
        tokio::spawn(async move {
            let work = |_| {
                let _ = began.send(());
                std::future::pending::<Result<(), String>>()
            };
            sessions.screen_starting(&id, work).await
        })
    };
    begun.await.unwrap();
    let taking = {
        let (sessions, id) = (sessions.clone(), id.clone());
        tokio::spawn(async move { sessions.takeover(&id, ScreenController::Human).await })
    };
    tokio::time::sleep(Duration::from_millis(100)).await;
    sessions.finish(id.clone(), IntegrationSessionStopReason::Manual).await;
    assert_eq!(starting.await.unwrap(), Err(StartRefused::Ended));
    assert!(taking.await.unwrap().unwrap_err().contains("no longer running"));
}

/// Two starts of one sandbox at once are one session, with one word on who
/// drives it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn integration_session_two_starts_of_one_sandbox_are_one_session() {
    let w = world("screen-twice");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    sessions.set_screens(Screens::new(true));
    let thread = w.thread("Drive it").await;
    let on = provider_id();
    for n in 0..20 {
        let sandbox = format!("m_{n}");
        let open = || sessions.screen_opened(ScreenOpened { kind: IntegrationSessionKind::SandboxDesktop, thread: &thread, provider: &on, sandbox: &sandbox, label: "A screen", os: SandboxOs::Linux, made: true, expires_at: None });
        let (one, two, three) = tokio::join!(open(), open(), open());
        let (one, two, three) = (one.unwrap(), two.unwrap(), three.unwrap());
        assert!(one.id == two.id && two.id == three.id, "{n}: {} {} {}", one.id, two.id, three.id);
        assert_eq!((one.sandbox_made, three.sandbox_made), (Some(true), Some(true)));
    }
    assert_eq!(w.sessions().await.len(), 20);
}

/// What was made for screens and none has is looked for as the supervisor
/// starts, then about once a minute, not on every look.
#[tokio::test]
async fn integration_session_what_no_screen_has_is_looked_for_again_and_again() {
    let w = world("screen-left");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    let provider = Screens::new(true);
    sessions.set_screens(provider.clone());
    let task = sessions.start();
    let looked = |n: usize| {
        let provider = provider.clone();
        async move {
            let until = tokio::time::Instant::now() + Duration::from_secs(20);
            while provider.looked.load(Ordering::SeqCst) < n {
                assert!(tokio::time::Instant::now() < until, "looked for {n} times");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    };
    looked(1).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(provider.looked.load(Ordering::SeqCst), 1, "not on every look");
    w.clock.advance(MINUTE);
    looked(2).await;
    task.abort();
}

/// C2: a take over its provider refuses changes nothing; a hand back it
/// refuses leaves the person in control.
#[tokio::test]
async fn integration_session_control_a_provider_refuses_stays_where_it_was() {
    let w = world("screen-refused");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    let provider = Screens::new(true);
    sessions.set_screens(provider.clone());
    let thread = w.thread("Drive it").await;
    let id = screen(&sessions, &thread, "m_1", SandboxOs::Linux, LiveStreamMode::Vnc).await;
    *provider.fails.lock().unwrap() = Some("human");
    assert!(sessions.takeover(&id, ScreenController::Human).await.unwrap_err().contains("down"));
    assert_eq!(control_of(&w.session(&id).await), AGENTS);
    *provider.fails.lock().unwrap() = Some("agent");
    sessions.takeover(&id, ScreenController::Human).await.unwrap();
    assert!(sessions.takeover(&id, ScreenController::Agent).await.is_err());
    assert_eq!(control_of(&w.session(&id).await), PERSONS);
    // Pictures alone take no input: nobody can take them over.
    let shown = screen(&sessions, &thread, "m_2", SandboxOs::Linux, LiveStreamMode::Frames).await;
    assert!(sessions.takeover(&shown, ScreenController::Human).await.unwrap_err().contains("pictures alone"));
    // Nor anything that is no sandbox's screen, nor one that ended.
    let sim = start_sim(&w, &sessions, &thread, "sim_1").await;
    assert!(sessions.takeover(&sim, ScreenController::Human).await.unwrap_err().contains("only a cloud sandbox's screen"));
    sessions.finish(shown.clone(), IntegrationSessionStopReason::Manual).await;
    assert!(sessions.takeover(&shown, ScreenController::Human).await.unwrap_err().contains("no longer running"));
    assert_eq!(sessions.screen_input(&shown, async {}).await, Err(InputRefused::Ended));
}

/// A failed turn stops the screens its thread drives, never one a person
/// has: that one goes as any other once they hand it back, and with its
/// thread's archive whoever has it.
#[tokio::test]
async fn integration_session_a_failed_turn_leaves_a_person_the_screen_they_drive() {
    let w = world("screen-crash");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    sessions.set_screens(Screens::new(true));
    let thread = w.thread("Drive it").await;
    let theirs = screen(&sessions, &thread, "m_1", SandboxOs::Linux, LiveStreamMode::Vnc).await;
    let agents = screen(&sessions, &thread, "m_2", SandboxOs::Linux, LiveStreamMode::Vnc).await;
    sessions.takeover(&theirs, ScreenController::Human).await.unwrap();
    let failed = pill_proto::Event {
        seq: 1,
        rev: pill_proto::Revision(1),
        at: w.clock.now(),
        actor: Actor::Hub,
        cause: pill_proto::Cause::Tick,
        kind: pill_proto::EventKind::TurnEnded,
        row: pill_proto::RowRef::new(pill_proto::RowKind::Thread, thread.to_string()),
        detail: json!({ "how": "failed" }),
    };
    sessions.hear(&[failed]);
    sessions.hinted_now().await;
    assert_eq!(w.session(&agents).await.stop_reason, Some(IntegrationSessionStopReason::ThreadCrashed));
    let row = w.session(&theirs).await;
    assert_eq!((row.state, control_of(&row)), (IntegrationSessionState::Active, PERSONS));
    sessions.takeover(&theirs, ScreenController::Agent).await.unwrap();
    assert_eq!(sessions.reap_now().await, 1);
    assert_eq!(w.session(&theirs).await.stop_reason, Some(IntegrationSessionStopReason::ThreadSettled));

    sessions.listen();
    let held = screen(&sessions, &thread, "m_3", SandboxOs::Linux, LiveStreamMode::Vnc).await;
    sessions.takeover(&held, ScreenController::Human).await.unwrap();
    w.apply(w.me(), Command::ThreadArchive(serde_json::from_value(json!({ "thread": thread })).unwrap())).await;
    sessions.hinted_now().await;
    assert_eq!(w.session(&held).await.stop_reason, Some(IntegrationSessionStopReason::ThreadArchived));
}

/// C4: a screen a person drives is in use: neither idle nor let go as its
/// thread sleeps. Its hard limit holds, and so does its thread's archive.
#[tokio::test]
async fn integration_session_a_screen_a_person_drives_is_never_idle_and_ends_at_its_hard_limit() {
    let w = world("screen-idle");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    sessions.set_screens(Screens::new(true));
    let thread = w.thread("Drive it").await;
    let id = screen(&sessions, &thread, "m_1", SandboxOs::Macos, LiveStreamMode::Vnc).await;
    sessions.takeover(&id, ScreenController::Human).await.unwrap();
    // The thread is asleep (it never ran), and nothing was heard for long.
    w.clock.advance(59 * MINUTE);
    assert_eq!(sessions.reap_now().await, 0, "in use");
    w.clock.advance(MINUTE);
    assert_eq!(sessions.reap_now().await, 1);
    let row = w.session(&id).await;
    assert_eq!((row.state, row.stop_reason), (IntegrationSessionState::Reaped, Some(IntegrationSessionStopReason::HardTtl)));
    // The agent's own goes as any session of a thread asleep does.
    let id = screen(&sessions, &thread, "m_2", SandboxOs::Linux, LiveStreamMode::Vnc).await;
    assert_eq!(sessions.reap_now().await, 1);
    assert_eq!(w.session(&id).await.stop_reason, Some(IntegrationSessionStopReason::ThreadSettled));
    // By its time alone, with no thread to weigh.
    let mut row = w.session(&id).await;
    (row.state, row.controller) = (IntegrationSessionState::Active, Some(ScreenController::Agent));
    let idle = row.last_activity_at + 15 * MINUTE;
    let decide = pill_hub::integrations::sessions::decide;
    assert_eq!(decide(&row, None, idle), Some(IntegrationSessionStopReason::IdleTtl));
    row.controller = Some(ScreenController::Human);
    assert_eq!(decide(&row, None, idle), None);
    assert_eq!(decide(&row, Some(None), idle), Some(IntegrationSessionStopReason::ThreadArchived));
    assert_eq!(decide(&row, None, row.expires_at.unwrap()), Some(IntegrationSessionStopReason::HardTtl));
}

/// A person's hold is renewed at the provider while their VNC is open here,
/// outlasts it by a minute, and is handed back then: an agent is never held
/// back for a page long closed.
#[tokio::test]
async fn integration_session_a_persons_hold_is_renewed_while_there_and_handed_back_once_gone() {
    let w = world("screen-lease");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    let provider = Screens::new(true);
    sessions.set_screens(provider.clone());
    let thread = w.thread("Drive it").await;
    let id = screen(&sessions, &thread, "m_1", SandboxOs::Linux, LiveStreamMode::Vnc).await;
    sessions.tend_screens().await;
    assert!(provider.asked().is_empty(), "the agent's is left alone");
    let (seat, _) = sessions.viewer(&id).await.map_err(|refused| format!("{refused:?}")).unwrap();
    sessions.takeover(&id, ScreenController::Human).await.unwrap();
    provider.asked();
    for _ in 0..10 {
        w.clock.advance(HUMAN_AWAY_MS);
        sessions.tend_screens().await;
    }
    assert_eq!(provider.asked(), vec!["human"; 10], "renewed on each look");
    assert_eq!(control_of(&w.session(&id).await), PERSONS);

    // Closed: theirs for a minute more, to come back to.
    drop(seat);
    w.clock.advance(HUMAN_AWAY_MS - 1);
    sessions.tend_screens().await;
    assert_eq!((provider.asked(), control_of(&w.session(&id).await)), (vec!["human".to_owned()], PERSONS));
    w.clock.advance(1);
    // Even with the provider away: its own hold lapses by itself.
    *provider.fails.lock().unwrap() = Some("agent");
    sessions.tend_screens().await;
    assert_eq!((provider.asked(), control_of(&w.session(&id).await)), (vec!["agent".to_owned()], AGENTS));

    // A provider that never holds its agent back has nothing to renew.
    let provider = Screens::new(false);
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    sessions.set_screens(provider.clone());
    let id = screen(&sessions, &thread, "m_2", SandboxOs::Windows, LiveStreamMode::Vnc).await;
    let _seat = sessions.viewer(&id).await.map_err(|refused| format!("{refused:?}")).unwrap();
    sessions.takeover(&id, ScreenController::Human).await.unwrap();
    provider.asked();
    sessions.tend_screens().await;
    assert_eq!((provider.asked().len(), control_of(&w.session(&id).await)), (0, PERSONS));

    // A hub started anew finds a person's hold, and gives them the same
    // minute to be seen again.
    let again = w.supervise(config(), Mock::answering(Vec::new()));
    let provider = Screens::new(true);
    again.set_screens(provider.clone());
    again.tend_screens().await;
    assert_eq!(control_of(&w.session(&id).await), PERSONS);
    w.clock.advance(HUMAN_AWAY_MS);
    again.tend_screens().await;
    assert_eq!(control_of(&w.session(&id).await), AGENTS);
}

/// C2: a person who took the screen at the provider itself has it here too,
/// until the provider says otherwise; it is only looked at, never renewed
/// nor taken from them.
#[tokio::test]
async fn integration_session_control_taken_at_the_provider_is_followed() {
    let w = world("screen-elsewhere");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    let provider = Screens::new(true);
    sessions.set_screens(provider.clone());
    let thread = w.thread("Drive it").await;
    let id = screen(&sessions, &thread, "m_1", SandboxOs::Linux, LiveStreamMode::Vnc).await;
    assert_eq!(sessions.screen_input_told(&id, async {}, |()| true).await, Ok(()));
    assert_eq!(control_of(&w.session(&id).await), PERSONS);
    assert_eq!(sessions.screen_input(&id, async {}).await, Err(InputRefused::HumanInControl));
    *provider.drives.lock().unwrap() = ScreenController::Human;
    w.clock.advance(10 * HUMAN_AWAY_MS);
    sessions.tend_screens().await;
    assert_eq!((provider.asked(), control_of(&w.session(&id).await)), (vec!["look".to_owned()], PERSONS));
    *provider.drives.lock().unwrap() = ScreenController::Agent;
    sessions.tend_screens().await;
    assert_eq!((provider.asked(), control_of(&w.session(&id).await)), (vec!["look".to_owned()], AGENTS));
}

/// C5: in the provider's own viewer, watching is view-only; a take over
/// makes an address that takes input, and a hand back ends every address
/// and makes a view-only one. None is ever written to the record.
#[tokio::test]
async fn integration_session_a_framed_screen_is_view_only_but_for_the_person_who_has_it() {
    let w = world("screen-iframe");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    let provider = Screens::new(true);
    sessions.set_screens(provider.clone());
    let thread = w.thread("Drive it").await;
    let id = screen(&sessions, &thread, "m_1", SandboxOs::Linux, LiveStreamMode::Iframe).await;
    let row = w.session(&id).await;
    sessions.screen_streamed(&row, true).await.unwrap();
    let held = |n: u32| Some(format!("https://dashboard.instabox.sh/desktop/m_1#token=tok{n}"));
    let view = || sessions.live_view_url(&id).map(|(_, url)| url);
    assert_eq!((provider.asked(), view()), (vec!["stream view-only".to_owned()], held(1)));

    sessions.takeover(&id, ScreenController::Human).await.unwrap();
    assert_eq!((provider.asked(), view()), (vec!["human".to_owned(), "stream interactive".to_owned()], held(2)));
    sessions.takeover(&id, ScreenController::Agent).await.unwrap();
    assert_eq!(provider.asked(), ["revoke", "agent", "stream view-only"], "no address that takes input is left before the agent drives");
    assert_eq!((view(), control_of(&w.session(&id).await)), (held(3), AGENTS));

    // The address that takes input cannot be ended: still the person's.
    sessions.takeover(&id, ScreenController::Human).await.unwrap();
    *provider.fails.lock().unwrap() = Some("revoke");
    assert!(sessions.takeover(&id, ScreenController::Agent).await.is_err());
    assert_eq!(control_of(&w.session(&id).await), PERSONS);
    // No view-only one after: its pictures alone, never the ended one.
    *provider.fails.lock().unwrap() = Some("stream view-only");
    sessions.takeover(&id, ScreenController::Agent).await.unwrap();
    assert_eq!((view(), w.session(&id).await.live_stream_mode), (None, Some(LiveStreamMode::Frames)));
    // A take over whose address could not be made is undone.
    let id2 = screen(&sessions, &thread, "m_2", SandboxOs::Linux, LiveStreamMode::Iframe).await;
    *provider.fails.lock().unwrap() = Some("stream interactive");
    provider.asked();
    assert!(sessions.takeover(&id2, ScreenController::Human).await.is_err());
    assert_eq!((provider.asked().contains(&"agent".to_owned()), control_of(&w.session(&id2).await)), (true, AGENTS));

    // Handed back by itself with the addresses not ended: asked again on each
    // look until they are, then shown by a new view-only one.
    let id3 = screen(&sessions, &thread, "m_3", SandboxOs::Linux, LiveStreamMode::Iframe).await;
    *provider.fails.lock().unwrap() = None;
    sessions.takeover(&id3, ScreenController::Human).await.unwrap();
    sessions.tend_screens().await;
    w.clock.advance(HUMAN_AWAY_MS);
    provider.asked();
    *provider.fails.lock().unwrap() = Some("revoke");
    sessions.tend_screens().await;
    assert_eq!((provider.asked(), control_of(&w.session(&id3).await)), (["revoke", "agent", "stream view-only"].map(str::to_owned).to_vec(), AGENTS));
    sessions.tend_screens().await;
    assert_eq!(provider.asked(), ["revoke"], "again, while it is refused");
    *provider.fails.lock().unwrap() = None;
    sessions.tend_screens().await;
    assert_eq!(provider.asked(), ["revoke", "stream view-only"], "ended, and shown by one made since");
    sessions.tend_screens().await;
    assert!(provider.asked().is_empty(), "once");

    let written = w.record.read(|store| Ok(serde_json::to_string(&store.all::<IntegrationSessionRow>()?).unwrap())).await.unwrap();
    assert!(!written.contains("token") && !written.contains("dashboard.instabox.sh"), "{written}");
}

/// A screen's VNC has a place only while it runs and is shown by VNC, and
/// each ends as either changes.
#[tokio::test]
async fn integration_session_a_screens_vnc_ends_with_its_session_or_its_way_of_showing() {
    let w = world("screen-seats");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    sessions.set_screens(Screens::new(true));
    let thread = w.thread("Drive it").await;
    let refused = |got: Result<(pill_hub::integrations::sessions::ViewerSeat, IntegrationSessionRow), NoSeat>| got.err();
    let over = |mut seat: pill_hub::integrations::sessions::ViewerSeat| async move { tokio::time::timeout(Duration::from_secs(5), seat.over()).await.is_ok() };
    assert_eq!(refused(sessions.viewer(&"ise_01JD0000000000000000000009".parse().unwrap()).await), Some(NoSeat::NotFound));
    let sim = start_sim(&w, &sessions, &thread, "sim_1").await;
    assert_eq!(refused(sessions.viewer(&sim).await), Some(NoSeat::NotFound), "no screen of a sandbox's");

    let id = screen(&sessions, &thread, "m_1", SandboxOs::Linux, LiveStreamMode::Vnc).await;
    let (mut seat, row) = sessions.viewer(&id).await.map_err(|refused| format!("{refused:?}")).unwrap();
    assert_eq!(row.provider_session_id, "m_1");
    assert!(tokio::time::timeout(Duration::from_millis(50), seat.over()).await.is_err(), "it goes on");
    sessions.screen_said(&row, ScreenSaid { mode: Some(LiveStreamMode::Frames), ..ScreenSaid::default() }).await.unwrap();
    assert!(over(seat).await, "shown another way");
    assert_eq!(refused(sessions.viewer(&id).await), Some(NoSeat::NotVnc));

    let row = w.session(&id).await;
    sessions.screen_said(&row, ScreenSaid { mode: Some(LiveStreamMode::Vnc), ..ScreenSaid::default() }).await.unwrap();
    let (seat, _) = sessions.viewer(&id).await.map_err(|refused| format!("{refused:?}")).unwrap();
    sessions.finish(id.clone(), IntegrationSessionStopReason::Manual).await;
    assert!(over(seat).await, "stopped");
    assert_eq!(refused(sessions.viewer(&id).await), Some(NoSeat::Ended));
    // The member's own Stop ends it as it is asked, whatever the provider does.
    let id = screen(&sessions, &thread, "m_3", SandboxOs::Linux, LiveStreamMode::Vnc).await;
    let (seat, _) = sessions.viewer(&id).await.map_err(|refused| format!("{refused:?}")).unwrap();
    sessions.listen();
    w.apply(w.me(), Command::IntegrationSessionStop(IntegrationSessionStop { session_id: id })).await;
    assert!(over(seat).await, "stopped by the member");
}

/// One session a sandbox: the thread's own again, never another thread's.
#[tokio::test]
async fn integration_session_a_sandboxs_screen_is_one_session_of_one_thread() {
    let w = world("screen-one");
    let sessions = w.supervise(config(), Mock::answering(Vec::new()));
    sessions.set_screens(Screens::new(true));
    let (mine, other) = (w.thread("Mine").await, w.thread("Other").await);
    let id = screen(&sessions, &mine, "m_1", SandboxOs::Linux, LiveStreamMode::Vnc).await;
    assert_eq!(screen(&sessions, &mine, "m_1", SandboxOs::Linux, LiveStreamMode::Vnc).await, id);
    let provider = provider_id();
    let ask = |thread, sandbox| ScreenOpened { kind: IntegrationSessionKind::SandboxDesktop, thread, provider: &provider, sandbox, label: "x", os: SandboxOs::Linux, made: false, expires_at: None };
    assert!(sessions.screen_opened(ask(&other, "m_1")).await.unwrap_err().contains("another thread"));
    // An id the record would keep otherwise is no sandbox's to find again.
    assert!(sessions.screen_opened(ask(&mine, "https://x/y")).await.is_err());
    assert_eq!(w.sessions().await.len(), 1);
}
