//! Metered integration sessions (NI-P4): kept as the hub sees them start,
//! touched as they are used, stopped by the member or the hub step by step,
//! and a vault's connection locked with its session. Never a secret.
//!
//! Run with `cargo test -p pill-record integration_session`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore;

const SIM: &str = "ise_01JD0000000000000000000101";
const VAULT: &str = "ise_01JD0000000000000000000102";

fn sid(id: &str) -> IntegrationSessionId {
    id.parse().unwrap()
}

fn session(w: &World, id: &str) -> IntegrationSessionRow {
    w.store.find::<IntegrationSessionRow>(id).unwrap().unwrap()
}

fn upsert(id: &str, kind: IntegrationSessionKind, integration: &str, thread: Option<&ThreadId>) -> IntegrationSessionUpsert {
    IntegrationSessionUpsert {
        session_id: sid(id),
        kind,
        integration_id: integration.into(),
        profile_id: None,
        thread_id: thread.cloned(),
        project_id: None,
        node_id: None,
        provider_session_id: "sim_42".into(),
        label: "iPhone 16 Pro".into(),
        live_url: Some("https://live.run.cloud/v/sim_42?token=secret".into()),
        idle_ttl_ms: None,
        expires_at: None,
        sandbox_os: None,
        live_stream_mode: None,
        width: None,
        height: None,
        controller: None,
        agent_paused: None,
        sandbox_provider: None,
        sandbox_made: None,
    }
}

fn end(id: &str, state: IntegrationSessionState, reason: Option<IntegrationSessionStopReason>, error: Option<&str>) -> Command {
    Command::HubIntegrationSessionStop(IntegrationSessionEnd { session_id: sid(id), state, reason, error: error.map(str::to_owned) })
}

fn in_open(w: &World, id: &str) -> bool {
    let (_, open) = w.store.rows_in(SyncCollection::Open).unwrap();
    open.iter().any(|row| matches!(row, AnyRow::IntegrationSession(s) if s.id.as_str() == id))
}

#[test]
fn integration_session_is_kept_active_with_its_hard_limit_and_no_secret() {
    let mut w = World::new();
    let thread = w.thread(None, "QA the app");
    let mut asked = upsert(SIM, IntegrationSessionKind::RunCloudIos, "run-cloud", Some(&thread));
    asked.expires_at = Some(w.now + 5 * HOUR);
    asked.provider_session_id = "wss://connect.example/devtools/browser/1".into();
    let applied = w.ok(Actor::Hub, Command::HubIntegrationSessionUpsert(asked));
    assert_eq!(made::<IntegrationSessionId>(&applied), sid(SIM));
    assert_eq!(events_of(&applied.events, EventKind::IntegrationSessionStarted).len(), 1);
    let row = session(&w, SIM);
    assert_eq!(row.state, IntegrationSessionState::Active);
    assert_eq!(row.expires_at, Some(w.now + INTEGRATION_SESSION_HARD_TTL_MS as i64), "a metered session never runs past an hour");
    assert_eq!(row.idle_ttl_ms, INTEGRATION_SESSION_IDLE_TTL_MS);
    assert_eq!(row.live_url.as_deref(), Some("https://live.run.cloud/v/sim_42"), "no query kept");
    assert_eq!(row.provider_session_id, "", "an address is never kept as an id");
    assert_eq!((row.started_at, row.last_activity_at), (w.now, w.now));
    assert!(in_open(&w, SIM), "a running session is every screen's");

    // Seen again later: its activity and its id move; nothing else.
    w.pass(MINUTE);
    let mut again = upsert(SIM, IntegrationSessionKind::RunCloudIos, "run-cloud", Some(&thread));
    again.live_url = Some("javascript:alert(1)".into());
    w.ok(Actor::Hub, Command::HubIntegrationSessionUpsert(again));
    let row = session(&w, SIM);
    assert_eq!((row.provider_session_id.as_str(), row.last_activity_at), ("sim_42", w.now));
    assert_eq!(row.live_url.as_deref(), Some("https://live.run.cloud/v/sim_42"), "a bad address never replaces a good one");

    // Only the hub keeps one.
    let refused = w.refused(w.member(), Command::HubIntegrationSessionUpsert(upsert("ise_01JD0000000000000000000199", IntegrationSessionKind::RunCloudIos, "run-cloud", None)));
    assert!(matches!(refused, Rejected::HubOnly { .. }), "{refused:?}");
}

#[test]
fn integration_session_heartbeat_moves_its_idle_time_and_counts_frames() {
    let mut w = World::new();
    w.ok(Actor::Hub, Command::HubIntegrationSessionUpsert(upsert(SIM, IntegrationSessionKind::BrowserUseCloud, "agent-browser", None)));
    w.pass(5 * MINUTE);
    w.ok(Actor::Hub, Command::HubIntegrationSessionHeartbeat(IntegrationSessionHeartbeat { session_id: sid(SIM), frames: 3, live_url: None }));
    let row = session(&w, SIM);
    assert_eq!((row.last_activity_at, row.frame_count), (w.now, 3));
    assert_eq!(row.due_at(), Some(w.now + INTEGRATION_SESSION_IDLE_TTL_MS as i64));
    let same = w.ok(Actor::Hub, Command::HubIntegrationSessionHeartbeat(IntegrationSessionHeartbeat { session_id: sid(SIM), frames: 0, live_url: None }));
    assert!(matches!(same.output, Output::Skipped { .. }));
}

#[test]
fn integration_session_stop_is_the_members_and_steps_to_reaped_or_failed() {
    let mut w = World::new();
    let thread = w.thread(None, "QA");
    w.ok(Actor::Hub, Command::HubIntegrationSessionUpsert(upsert(SIM, IntegrationSessionKind::RunCloudIos, "run-cloud", Some(&thread))));
    // A thread may not press the member's Stop.
    let refused = w.refused(World::agent(&thread), Command::IntegrationSessionStop(IntegrationSessionStop { session_id: sid(SIM) }));
    assert!(matches!(refused, Rejected::MembersOnly { .. }), "{refused:?}");

    let stopped = w.ok(w.member(), Command::IntegrationSessionStop(IntegrationSessionStop { session_id: sid(SIM) }));
    assert_eq!(events_of(&stopped.events, EventKind::IntegrationSessionStopAsked).len(), 1);
    let row = session(&w, SIM);
    assert_eq!((row.state, row.stop_reason), (IntegrationSessionState::Stopping, Some(IntegrationSessionStopReason::Manual)));
    assert!(matches!(w.ok(w.member(), Command::IntegrationSessionStop(IntegrationSessionStop { session_id: sid(SIM) })).output, Output::Skipped { .. }), "once");

    // The provider did not take it: kept failed, said scrubbed.
    w.ok(Actor::Hub, end(SIM, IntegrationSessionState::TeardownFailed, None, Some("500 from api: BROWSER_USE_API_KEY=bu_abcdefghijklmnopqrstu wss://x/devtools/browser/1")));
    let row = session(&w, SIM);
    assert_eq!(row.state, IntegrationSessionState::TeardownFailed);
    let error = row.error.clone().unwrap();
    assert!(!error.contains("bu_abcdefghij") && !error.contains("wss://"), "{error}");
    assert!(error.chars().count() <= INTEGRATION_SESSION_ERROR_MOST);
    assert!(in_open(&w, SIM), "one that may still run stays on screen");

    // Stopped again by the member, then by the hub for good.
    w.ok(w.member(), Command::IntegrationSessionStop(IntegrationSessionStop { session_id: sid(SIM) }));
    assert_eq!(session(&w, SIM).state, IntegrationSessionState::Stopping);
    assert!(session(&w, SIM).error.is_some(), "a stop after a failed one keeps what it said until it ends");
    w.pass(MINUTE);
    let ended = w.ok(Actor::Hub, end(SIM, IntegrationSessionState::Stopped, None, None));
    assert_eq!(session(&w, SIM).error, None, "ended cleanly: nothing kept");
    assert_eq!(events_of(&ended.events, EventKind::IntegrationSessionEnded).len(), 1);
    let row = session(&w, SIM);
    assert_eq!((row.state, row.stop_reason, row.stopped_at), (IntegrationSessionState::Stopped, Some(IntegrationSessionStopReason::Manual), Some(w.now)));
    assert!(!in_open(&w, SIM), "an ended session leaves the screens");
    assert!(matches!(w.ok(Actor::Hub, end(SIM, IntegrationSessionState::Reaped, Some(IntegrationSessionStopReason::IdleTtl), None)).output, Output::Skipped { .. }));
    assert!(matches!(w.ok(w.member(), Command::IntegrationSessionStop(IntegrationSessionStop { session_id: sid(SIM) })).output, Output::Skipped { .. }));

    // The hub's own reap: stopping, then reaped, with its reason.
    let other = "ise_01JD0000000000000000000103";
    w.ok(Actor::Hub, Command::HubIntegrationSessionUpsert(upsert(other, IntegrationSessionKind::RunCloudAndroid, "run-cloud", Some(&thread))));
    let refused = w.refused(Actor::Hub, end(other, IntegrationSessionState::Active, None, None));
    assert!(refused.to_string().contains("never makes a session active"), "{refused}");
    w.ok(Actor::Hub, end(other, IntegrationSessionState::Stopping, Some(IntegrationSessionStopReason::IdleTtl), None));
    assert_eq!(session(&w, other).state, IntegrationSessionState::Stopping);
    w.ok(Actor::Hub, end(other, IntegrationSessionState::Reaped, None, None));
    assert_eq!((session(&w, other).state, session(&w, other).stop_reason), (IntegrationSessionState::Reaped, Some(IntegrationSessionStopReason::IdleTtl)));
}

#[test]
fn integration_session_vault_needs_its_time_and_locks_its_connection() {
    let mut w = World::new();
    w.ok(
        w.member(),
        Command::IntegrationConnect(IntegrationConnect {
            integration_id: "bitwarden".into(),
            tier: IntegrationTier::OpenSourceCli,
            default_node: None,
            way: None,
            vault: Some(VaultState::Unlocked { until_ms: Some(w.now + HOUR) }),
            enabled: None,
            capability_tiers: Vec::new(),
        }),
    );
    let connection = || -> IntegrationConnectionRow {
        let rows: Vec<IntegrationConnectionRow> = w.store.all().unwrap();
        rows.into_iter().find(|c| c.integration_id == "bitwarden").unwrap()
    };
    assert!(connection().vault_state.unwrap().open_at(w.now));

    // A vault is opened until a time.
    let mut open = upsert(VAULT, IntegrationSessionKind::VaultUnlock, "bitwarden", None);
    open.provider_session_id = String::new();
    let refused = w.refused(Actor::Hub, Command::HubIntegrationSessionUpsert(open.clone()));
    assert!(refused.to_string().contains("expires_at"), "{refused}");
    open.expires_at = Some(w.now + 42 * MINUTE);
    w.ok(Actor::Hub, Command::HubIntegrationSessionUpsert(open));
    let row = session(&w, VAULT);
    assert_eq!(row.expires_at, Some(w.now + 42 * MINUTE), "its own time, exactly");
    assert_eq!(row.due_at(), Some(w.now + 42 * MINUTE));

    // The member's Lock locks the connection in the same step.
    let locked = w.ok(w.member(), Command::IntegrationSessionStop(IntegrationSessionStop { session_id: sid(VAULT) }));
    assert_eq!(events_of(&locked.events, EventKind::IntegrationVaultLocked).len(), 1);
    let connection_now: IntegrationConnectionRow = {
        let rows: Vec<IntegrationConnectionRow> = w.store.all().unwrap();
        rows.into_iter().find(|c| c.integration_id == "bitwarden").unwrap()
    };
    assert_eq!(connection_now.vault_state, Some(VaultState::Locked));
    assert_eq!(session(&w, VAULT).state, IntegrationSessionState::Stopping);
    // The hub finishes it: the session ends; the connection is locked already.
    w.ok(Actor::Hub, Command::HubIntegrationVaultLock(IntegrationVaultLock { integration_id: "bitwarden".into(), session_id: Some(sid(VAULT)), reason: None }));
    let row = session(&w, VAULT);
    assert_eq!((row.state, row.stop_reason), (IntegrationSessionState::Stopped, Some(IntegrationSessionStopReason::Manual)));
    assert!(matches!(w.ok(Actor::Hub, Command::HubIntegrationVaultLock(IntegrationVaultLock { integration_id: "bitwarden".into(), session_id: Some(sid(VAULT)), reason: None })).output, Output::Skipped { .. }));
}

#[test]
fn integration_session_vault_lock_by_the_hub_reaps_at_its_time() {
    let mut w = World::new();
    w.ok(
        w.member(),
        Command::IntegrationConnect(IntegrationConnect {
            integration_id: "openbao".into(),
            tier: IntegrationTier::OpenSourceCli,
            default_node: None,
            way: None,
            vault: Some(VaultState::Unlocked { until_ms: None }),
            enabled: None,
            capability_tiers: Vec::new(),
        }),
    );
    let mut open = upsert(VAULT, IntegrationSessionKind::VaultUnlock, "openbao", None);
    open.expires_at = Some(w.now + 10 * MINUTE);
    w.ok(Actor::Hub, Command::HubIntegrationSessionUpsert(open));
    w.pass(10 * MINUTE);
    let locked = w.ok(Actor::Hub, Command::HubIntegrationVaultLock(IntegrationVaultLock { integration_id: "openbao".into(), session_id: Some(sid(VAULT)), reason: Some(IntegrationSessionStopReason::HardTtl) }));
    assert_eq!(events_of(&locked.events, EventKind::IntegrationVaultLocked).len(), 1);
    let rows: Vec<IntegrationConnectionRow> = w.store.all().unwrap();
    assert_eq!(rows.into_iter().find(|c| c.integration_id == "openbao").unwrap().vault_state, Some(VaultState::Locked));
    let row = session(&w, VAULT);
    assert_eq!((row.state, row.stop_reason), (IntegrationSessionState::Reaped, Some(IntegrationSessionStopReason::HardTtl)));
    // A session of another vault is refused.
    let refused = w.refused(Actor::Hub, Command::HubIntegrationVaultLock(IntegrationVaultLock { integration_id: "bitwarden".into(), session_id: Some(sid(VAULT)), reason: None }));
    assert!(refused.to_string().contains("not this vault's"), "{refused}");
}

/// A sandbox's screen has one live session: who drives it is one row's word.
#[test]
fn a_sandbox_has_one_screen_at_a_time() {
    let mut w = World::new();
    let ids = ["ise_01JD0000000000000000000021", "ise_01JD0000000000000000000022", "ise_01JD0000000000000000000023"];
    let on = |id: &str, provider: &str, sandbox: &str| IntegrationSessionUpsert {
        live_url: None,
        provider_session_id: sandbox.into(),
        sandbox_provider: Some(provider.parse().unwrap()),
        ..upsert(id, IntegrationSessionKind::SandboxDesktop, "sandbox-screens", None)
    };
    let (one, other) = ("sbx_01JD0000000000000000000001", "sbx_01JD0000000000000000000002");
    w.ok(Actor::Hub, Command::HubIntegrationSessionUpsert(on(ids[0], one, "m_1")));
    let refused = w.refused(Actor::Hub, Command::HubIntegrationSessionUpsert(on(ids[1], one, "m_1")));
    assert!(matches!(&refused, Rejected::Conflict { reason } if reason.contains("has a screen already")), "{refused:?}");
    // The same one again, another sandbox, and one of its name elsewhere.
    w.ok(Actor::Hub, Command::HubIntegrationSessionUpsert(on(ids[0], one, "m_1")));
    w.ok(Actor::Hub, Command::HubIntegrationSessionUpsert(on(ids[1], one, "m_2")));
    w.ok(Actor::Hub, Command::HubIntegrationSessionUpsert(on(ids[2], other, "m_1")));
    // Nor does one become another's.
    let refused = w.refused(Actor::Hub, Command::HubIntegrationSessionUpsert(on(ids[1], one, "m_1")));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    // Owing its stop it is there still; stopped, it is not.
    let end = |state| Command::HubIntegrationSessionStop(IntegrationSessionEnd { session_id: ids[0].parse().unwrap(), state, reason: Some(IntegrationSessionStopReason::Manual), error: None });
    w.ok(Actor::Hub, end(IntegrationSessionState::Stopping));
    w.refused(Actor::Hub, Command::HubIntegrationSessionUpsert(on(ids[1], one, "m_1")));
    w.ok(Actor::Hub, end(IntegrationSessionState::Stopped));
    w.ok(Actor::Hub, Command::HubIntegrationSessionUpsert(on(ids[1], one, "m_1")));
}

/// A cloud sandbox's screen keeps what it runs, how it is shown and who
/// drives it; seen again, each given is taken and each left out is kept.
#[test]
fn a_sandbox_screens_fields_are_kept_and_changed_one_by_one() {
    let mut w = World::new();
    let mut screen = IntegrationSessionUpsert {
        label: String::new(),
        live_url: None,
        sandbox_os: Some(SandboxOs::Windows),
        live_stream_mode: Some(LiveStreamMode::Vnc),
        width: Some(1280),
        height: Some(800),
        controller: Some(ScreenController::Agent),
        ..upsert(SIM, IntegrationSessionKind::SandboxDesktop, "instabox", None)
    };
    w.ok(Actor::Hub, Command::HubIntegrationSessionUpsert(screen.clone()));
    let kept = session(&w, SIM);
    assert_eq!((kept.label.as_str(), kept.sandbox_os, kept.width.zip(kept.height), kept.agent_paused), ("Cloud Desktop", Some(SandboxOs::Windows), Some((1280, 800)), None));
    assert!(kept.kind.metered() && kept.expires_at.is_some(), "billed while it runs, so it always ends");
    // A person takes over: the two that say so, and nothing else.
    (screen.sandbox_os, screen.live_stream_mode, screen.width, screen.height) = (None, None, None, None);
    (screen.controller, screen.agent_paused) = (Some(ScreenController::Human), Some(true));
    w.ok(Actor::Hub, Command::HubIntegrationSessionUpsert(screen.clone()));
    let taken = session(&w, SIM);
    assert_eq!((taken.controller, taken.agent_paused), (Some(ScreenController::Human), Some(true)));
    assert_eq!((taken.sandbox_os, taken.live_stream_mode, taken.width), (kept.sandbox_os, kept.live_stream_mode, kept.width), "left out, kept");
    assert!(matches!(w.ok(Actor::Hub, Command::HubIntegrationSessionUpsert(screen.clone())).output, Output::Skipped { .. }), "the same again changes nothing");
    // Something else of it seen meanwhile: still the person's, still paused.
    let seen = IntegrationSessionUpsert { controller: None, agent_paused: None, width: Some(1440), ..screen.clone() };
    w.ok(Actor::Hub, Command::HubIntegrationSessionUpsert(seen));
    assert_eq!(session(&w, SIM).agent_paused, Some(true));
    // Handed back: the agent goes on, though only who drives it is said.
    let back = IntegrationSessionUpsert { controller: Some(ScreenController::Agent), agent_paused: None, ..screen.clone() };
    w.ok(Actor::Hub, Command::HubIntegrationSessionUpsert(back.clone()));
    let handed = session(&w, SIM);
    assert_eq!((handed.controller, handed.agent_paused), (Some(ScreenController::Agent), Some(false)));
    assert!(matches!(w.ok(Actor::Hub, Command::HubIntegrationSessionUpsert(back.clone())).output, Output::Skipped { .. }), "once");
    // What is said of it is kept as it is said.
    w.ok(Actor::Hub, Command::HubIntegrationSessionUpsert(IntegrationSessionUpsert { agent_paused: Some(true), ..back }));
    assert_eq!(session(&w, SIM).agent_paused, Some(true));
}

/// Applies a command that moves [`SIM`]'s row, and holds it to what a screen
/// already open needs to hear of it: one `integration.session_updated`, the
/// record's revision moved on to the row's own, and the row as it is now among
/// the changes since. Without the event the row is written and never sent.
fn told_to_screens(w: &mut World, command: Command) -> (IntegrationSessionRow, serde_json::Value) {
    let before = w.store.revision();
    let applied = w.ok(Actor::Hub, command);
    assert!(matches!(applied.output, Output::Done), "{:?}", applied.output);
    let row = session(w, SIM);
    assert!(applied.revision > before, "{:?} after {before:?}", applied.revision);
    assert_eq!((row.rev, w.store.revision()), (applied.revision, applied.revision));
    let [event] = applied.events.as_slice() else { panic!("{:?}", applied.events) };
    assert_eq!((event.kind, event.row.id.as_str(), event.rev), (EventKind::IntegrationSessionUpdated, SIM, applied.revision));
    let changes = w.store.changes_since(SyncCollection::Open, before).unwrap();
    assert_eq!(changes, [Change::Put { row: AnyRow::IntegrationSession(row.clone()) }]);
    (row, event.detail.clone())
}

/// Applies a command that changes nothing: no event, the revision as it was.
fn told_to_no_one(w: &mut World, command: Command) {
    let before = w.store.revision();
    let applied = w.ok(Actor::Hub, command);
    assert!(matches!(applied.output, Output::Skipped { .. }), "{:?}", applied.output);
    assert!(applied.events.is_empty(), "{:?}", applied.events);
    assert_eq!((applied.revision, w.store.revision()), (before, before));
    assert!(w.store.changes_since(SyncCollection::Open, before).unwrap().is_empty());
}

/// A screen's stream, size and driver reach the browsers already open as
/// they change, each on its own; the same said again reaches no one.
#[test]
fn integration_session_changes_are_sent_to_screens_already_open() {
    let mut w = World::new();
    let said = IntegrationSessionUpsert { label: String::new(), live_url: None, ..upsert(SIM, IntegrationSessionKind::SandboxDesktop, "sandbox-screens", None) };
    let opened = IntegrationSessionUpsert { live_stream_mode: Some(LiveStreamMode::Frames), controller: Some(ScreenController::Agent), agent_paused: Some(false), ..said.clone() };
    w.ok(Actor::Hub, Command::HubIntegrationSessionUpsert(opened));

    let vnc = IntegrationSessionUpsert { live_stream_mode: Some(LiveStreamMode::Vnc), width: Some(1280), height: Some(800), ..said.clone() };
    let (row, detail) = told_to_screens(&mut w, Command::HubIntegrationSessionUpsert(vnc.clone()));
    assert_eq!((row.live_stream_mode, row.width.zip(row.height)), (Some(LiveStreamMode::Vnc), Some((1280, 800))));
    assert_eq!(detail, serde_json::json!({ "session": SIM, "kind": "sandbox_desktop", "live_stream_mode": "vnc", "controller": "agent", "agent_paused": false }));
    told_to_no_one(&mut w, Command::HubIntegrationSessionUpsert(vnc));

    let taken = IntegrationSessionUpsert { controller: Some(ScreenController::Human), agent_paused: Some(true), ..said.clone() };
    let (row, detail) = told_to_screens(&mut w, Command::HubIntegrationSessionUpsert(taken.clone()));
    assert_eq!((row.controller, row.agent_paused), (Some(ScreenController::Human), Some(true)));
    assert_eq!((&detail["controller"], &detail["agent_paused"]), (&"human".into(), &true.into()));
    told_to_no_one(&mut w, Command::HubIntegrationSessionUpsert(taken));

    let back = IntegrationSessionUpsert { controller: Some(ScreenController::Agent), ..said };
    let (row, detail) = told_to_screens(&mut w, Command::HubIntegrationSessionUpsert(back.clone()));
    assert_eq!((row.controller, row.agent_paused), (Some(ScreenController::Agent), Some(false)));
    assert_eq!((&detail["controller"], &detail["agent_paused"]), (&"agent".into(), &false.into()));
    told_to_no_one(&mut w, Command::HubIntegrationSessionUpsert(back));
}

/// So do its frames, its live address and its last use; its address is
/// never in the event.
#[test]
fn integration_session_heartbeats_are_sent_to_screens_already_open() {
    let mut w = World::new();
    w.ok(Actor::Hub, Command::HubIntegrationSessionUpsert(upsert(SIM, IntegrationSessionKind::BrowserUseCloud, "agent-browser", None)));
    let beat = |frames: u32, live_url: Option<&str>| Command::HubIntegrationSessionHeartbeat(IntegrationSessionHeartbeat { session_id: sid(SIM), frames, live_url: live_url.map(str::to_owned) });
    told_to_no_one(&mut w, beat(0, None));

    let (row, detail) = told_to_screens(&mut w, beat(3, None));
    assert_eq!((row.frame_count, detail), (3, serde_json::json!({ "session": SIM, "frame_count": 3 })));

    let (row, detail) = told_to_screens(&mut w, beat(0, Some("https://live.example.com/v/2?token=secret")));
    assert_eq!(row.live_url.as_deref(), Some("https://live.example.com/v/2"));
    assert!(!detail.to_string().contains("live.example.com"), "{detail}");

    w.pass(MINUTE);
    let (row, _) = told_to_screens(&mut w, beat(0, None));
    assert_eq!(row.last_activity_at, w.now);
    told_to_no_one(&mut w, beat(0, None));
}

/// Not now on a Connect card (`integration.suggest_dismiss`): the member's
/// alone, kept on its thread by the catalog's ids, once each, and nothing
/// else: no message, nothing queued, no turn.
#[test]
fn integration_suggest_dismiss_is_kept_on_its_thread_and_says_nothing() {
    let mut w = World::new();
    let thread = w.thread(None, "QA the app");
    let other = w.thread(None, "Something else");
    let not_now = |thread: &ThreadId, ids: &[&str]| Command::IntegrationSuggestDismiss(IntegrationSuggestDismiss { thread: thread.clone(), integrations: ids.iter().map(|id| (*id).to_owned()).collect() });
    let row = |w: &World, thread: &ThreadId| w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    let was = serde_json::to_value(row(&w, &thread)).unwrap();
    assert!(was.get("suggestions_dismissed").is_none(), "left out where there is none: {was}");

    // An agent never says it for its member.
    let refused = w.refused(World::agent(&thread), not_now(&thread, &["telegram"]));
    assert!(matches!(refused, Rejected::MembersOnly { .. }), "{refused:?}");

    let applied = w.ok(w.member(), not_now(&thread, &[" dev.pill.Telegram ", "telegram", "hospitable"]));
    assert_eq!(applied.events.iter().map(|event| event.kind).collect::<Vec<_>>(), [EventKind::ThreadSuggestionsDismissed], "nothing said, nothing started");
    assert_eq!(applied.events[0].detail["integrations"], serde_json::json!(["telegram", "hospitable"]));
    assert_eq!(row(&w, &thread).suggestions_dismissed, ["telegram", "hospitable"]);
    assert!(row(&w, &other).suggestions_dismissed.is_empty(), "its own thread alone");
    let is = serde_json::to_value(row(&w, &thread)).unwrap();
    let changed: Vec<&String> = is.as_object().unwrap().iter().filter(|(field, now)| was.get(*field) != Some(now)).map(|(field, _)| field).filter(|field| !matches!(field.as_str(), "rev" | "updated_at")).collect();
    assert_eq!(changed, ["suggestions_dismissed"]);

    // Said again, from another screen: once.
    assert!(matches!(w.ok(w.member(), not_now(&thread, &["telegram"])).output, Output::Skipped { .. }));
    // Of no integration, of no id, of no thread.
    assert!(matches!(w.refused(w.member(), not_now(&thread, &[])), Rejected::Invalid { .. }));
    assert!(matches!(w.refused(w.member(), not_now(&thread, &["not an id"])), Rejected::Invalid { .. }));
    assert!(matches!(w.refused(w.member(), not_now(&"thr_01JD0000000000000000000000".parse().unwrap(), &["notion"])), Rejected::NotFound { .. }));
    // The latest are kept, up to its bound.
    let many: Vec<String> = (0..SUGGESTIONS_DISMISSED_MOST).map(|n| format!("made-up-{n}")).collect();
    w.ok(w.member(), not_now(&thread, &many.iter().map(String::as_str).collect::<Vec<_>>()));
    assert_eq!(row(&w, &thread).suggestions_dismissed, many);
}
