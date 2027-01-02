//! The wire of metered integration sessions (NI-P4): the row, the member's
//! Stop (never a thread's tool), the hub's commands, the live frame and the
//! strip's read, and Run Cloud's manifest with no AppDrop in it.
//!
//! Run with `cargo test -p pill-proto integration_session`.

use pill_proto::client::{ClientFrame, FeedFrame, GetRequest, Wanted};
use pill_proto::*;
use serde_json::json;

#[test]
fn integration_session_row_reads_and_writes_its_locked_fields() {
    let row = json!({
        "id": "ise_01JD0000000000000000000001", "kind": "run_cloud_android", "integration_id": "run-cloud",
        "thread_id": "thr_01JD0000000000000000000002", "provider_session_id": "sim_42", "label": "Pixel 9",
        "live_url": "https://live.run.cloud/v/sim_42", "state": "teardown_failed", "stop_reason": "thread_crashed",
        "error": "rate limited", "started_at": 1, "last_activity_at": 2, "idle_ttl_ms": 900000, "expires_at": 3600001,
        "frame_count": 4, "created_rev": 7, "rev": 9
    });
    let read: IntegrationSessionRow = serde_json::from_value(row.clone()).unwrap();
    assert_eq!((read.kind, read.state, read.stop_reason), (IntegrationSessionKind::RunCloudAndroid, IntegrationSessionState::TeardownFailed, Some(IntegrationSessionStopReason::ThreadCrashed)));
    assert_eq!(serde_json::to_value(&read).unwrap(), row, "written back the same");
    // A cloud sandbox's screen says more; any other row is written without it, as before.
    let mut screen = row.clone();
    for (field, value) in [("kind", json!("sandbox_desktop")), ("sandbox_os", json!("windows")), ("live_stream_mode", json!("vnc")), ("width", json!(1280)), ("height", json!(800)), ("controller", json!("human")), ("agent_paused", json!(true))] {
        screen[field] = value;
    }
    let shown: IntegrationSessionRow = serde_json::from_value(screen.clone()).unwrap();
    assert_eq!((shown.sandbox_os, shown.live_stream_mode, shown.controller), (Some(SandboxOs::Windows), Some(LiveStreamMode::Vnc), Some(ScreenController::Human)));
    assert_eq!(serde_json::to_value(&shown).unwrap(), screen);
    let any = AnyRow::IntegrationSession(read);
    assert_eq!(any.kind(), RowKind::IntegrationSession);
    assert_eq!(RowKind::IntegrationSession.as_str(), "integration_session");
    assert!(SyncCollection::Open.kinds().contains(&RowKind::IntegrationSession), "every screen holds the running ones");
    assert!(IntegrationSessionId::parse("ise_01JD0000000000000000000001").is_ok());
}

#[test]
fn integration_session_stop_is_the_members_and_no_threads_tool() {
    let spec = registry().into_iter().find(|spec| spec.name == "integration.session_stop").expect("integration.session_stop");
    assert_eq!(spec.caller, Caller::Member);
    assert!(human_only("integration.session_stop"));
    assert!(!offered_to_threads("integration.session_stop", Caller::Member), "zero cost to any tier's tool list");
    for name in ["hub.integration_session_upsert", "hub.integration_session_heartbeat", "hub.integration_session_stop", "hub.integration_vault_lock"] {
        let spec = registry().into_iter().find(|spec| spec.name == name).unwrap_or_else(|| panic!("{name}"));
        assert_eq!(spec.caller, Caller::Hub, "{name}");
        assert!(!offered_to_threads(name, Caller::Hub), "{name}");
    }
    let stop: Command = serde_json::from_value(json!({ "name": "integration.session_stop", "args": { "session_id": "ise_01JD0000000000000000000001" } })).unwrap();
    assert!(matches!(stop, Command::IntegrationSessionStop(_)));
    let end: Command = serde_json::from_value(json!({ "name": "hub.integration_session_stop", "args": { "session_id": "ise_01JD0000000000000000000001", "state": "reaped", "reason": "idle_ttl" } })).unwrap();
    let Command::HubIntegrationSessionStop(end) = end else { panic!() };
    assert_eq!((end.state, end.reason), (IntegrationSessionState::Reaped, Some(IntegrationSessionStopReason::IdleTtl)));
}

/// Not now on a Connect card is the member's alone, as Stop is, and what it
/// keeps is on its thread's row, left out where there is none.
#[test]
fn integration_suggest_dismiss_is_the_members_and_no_threads_tool() {
    let spec = registry().into_iter().find(|spec| spec.name == "integration.suggest_dismiss").expect("integration.suggest_dismiss");
    assert_eq!(spec.caller, Caller::Member);
    assert!(human_only("integration.suggest_dismiss"));
    assert!(!offered_to_threads("integration.suggest_dismiss", Caller::Member), "an agent never says Not now for its member");
    let said: Command = serde_json::from_value(json!({ "name": "integration.suggest_dismiss", "args": { "thread": "thr_01JD0000000000000000000002", "integrations": ["telegram"] } })).unwrap();
    let Command::IntegrationSuggestDismiss(said) = said else { panic!("{said:?}") };
    assert_eq!((said.thread.as_str(), said.integrations), ("thr_01JD0000000000000000000002", vec!["telegram".to_owned()]));
    assert_eq!(serde_json::to_value(EventKind::ThreadSuggestionsDismissed).unwrap(), json!("thread.suggestions_dismissed"));
}

#[test]
fn integration_session_frames_are_read_and_pushed_as_the_client_reads_them() {
    let get: ClientFrame = serde_json::from_str(r#"{"t":"get","req":41,"what":"integration_session_frames","session_id":"ise_01JD0000000000000000000001","limit":12}"#).unwrap();
    let ClientFrame::Get(GetRequest { req: 41, what: Wanted::IntegrationSessionFrames { session_id, limit: Some(12), refresh_live_url: false } }) = &get else { panic!("{get:?}") };
    assert_eq!(session_id.as_str(), "ise_01JD0000000000000000000001");
    let bare: ClientFrame = serde_json::from_str(r#"{"t":"get","req":1,"what":"integration_session_frames","session_id":"ise_01JD0000000000000000000001"}"#).unwrap();
    assert!(matches!(bare, ClientFrame::Get(GetRequest { what: Wanted::IntegrationSessionFrames { limit: None, .. }, .. })));
    // A screen whose Run Cloud viewer's token ran out asks for a fresh one; an older one never says it, and it is left
    // out when false.
    let refresh: ClientFrame = serde_json::from_str(r#"{"t":"get","req":2,"what":"integration_session_frames","session_id":"ise_01JD0000000000000000000001","limit":1,"refresh_live_url":true}"#).unwrap();
    assert!(matches!(refresh, ClientFrame::Get(GetRequest { what: Wanted::IntegrationSessionFrames { limit: Some(1), refresh_live_url: true, .. }, .. })));
    let written = serde_json::to_value(&bare).unwrap();
    assert!(written.get("refresh_live_url").is_none(), "{written}");

    let frame = IntegrationPipFrameEvent {
        session_id: "ise_01JD0000000000000000000001".parse().unwrap(),
        thread_id: Some("thr_01JD0000000000000000000002".parse().unwrap()),
        kind: IntegrationSessionKind::RunCloudIos,
        seq: 3,
        timestamp_ms: 1794873600000,
        mime_type: "image/png".into(),
        width: 390,
        height: 844,
        data_base64: "iVBORw0KGgo=".into(),
        last_action_label: Some("Tapped \"Sign in\"".into()),
        url: Some("https://app.example.com/login".into()),
    };
    let pushed = serde_json::to_string(&FeedFrame::IntegrationPip(frame.clone())).unwrap();
    assert_eq!(
        pushed,
        r#"{"t":"integration_pip","session_id":"ise_01JD0000000000000000000001","thread_id":"thr_01JD0000000000000000000002","kind":"run_cloud_ios","seq":3,"timestamp_ms":1794873600000,"mime_type":"image/png","width":390,"height":844,"data_base64":"iVBORw0KGgo=","last_action_label":"Tapped \"Sign in\"","url":"https://app.example.com/login"}"#
    );
    let got = serde_json::to_value(FeedFrame::IntegrationSessionFrames(IntegrationSessionFramesGot { req: 41, session_id: frame.session_id.clone(), frames: vec![frame.clone()], live_url: None, live_url_seq: None })).unwrap();
    assert_eq!((got["t"].as_str(), got["req"].as_u64(), got["frames"].as_array().map(Vec::len)), (Some("integration_session_frames"), Some(41), Some(1)));
    assert!(got.get("live_url").is_none() && got.get("live_url_seq").is_none(), "left out when none: {got}");
    // A cloud browser's whole live view, held in memory alone: its query kept.
    let live = "https://live.browser-use.com/?wss=wss%3A%2F%2Fx";
    let got = serde_json::to_value(FeedFrame::IntegrationSessionFrames(IntegrationSessionFramesGot { req: 42, session_id: frame.session_id.clone(), frames: vec![], live_url: Some(live.into()), live_url_seq: Some(2) })).unwrap();
    assert_eq!((got["live_url"].as_str(), got["live_url_seq"].as_u64()), (Some(live), Some(2)));
    let event = pill_proto::IntegrationSessionLiveUrlEvent { session_id: frame.session_id.clone(), thread_id: frame.thread_id.clone(), seq: 2, live_url: live.into() };
    let pushed = serde_json::to_string(&FeedFrame::IntegrationSessionLiveUrl(event.clone())).unwrap();
    assert_eq!(pushed, format!(r#"{{"t":"integration_session_live_url","session_id":"ise_01JD0000000000000000000001","thread_id":"thr_01JD0000000000000000000002","seq":2,"live_url":"{live}"}}"#));
    assert_eq!(serde_json::from_str::<FeedFrame>(&pushed).unwrap(), FeedFrame::IntegrationSessionLiveUrl(event));
    assert!(pip_mime_ok("image/webp") && !pip_mime_ok("image/svg+xml") && !pip_mime_ok("text/html"));
}

#[test]
fn integration_session_events_are_named_and_read_back() {
    for (kind, name) in [
        (EventKind::IntegrationSessionStarted, "integration.session_started"),
        (EventKind::IntegrationSessionUpdated, "integration.session_updated"),
        (EventKind::IntegrationSessionStopAsked, "integration.session_stop_asked"),
        (EventKind::IntegrationSessionStopping, "integration.session_stopping"),
        (EventKind::IntegrationSessionEnded, "integration.session_ended"),
        (EventKind::IntegrationVaultLocked, "integration.vault_locked"),
    ] {
        assert_eq!(kind.as_str(), name);
        assert_eq!(EventKind::parse(name), Some(kind));
    }
}

/// Run Cloud's plugin, and everything shipped beside it, names no AppDrop
/// (NI-P4's strict non-goal).
#[test]
fn integration_session_run_cloud_plugin_has_zero_appdrop() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/run-cloud");
    let mut read = 0;
    for entry in std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let path = entry.unwrap().path();
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        read += 1;
        let lower = text.to_ascii_lowercase();
        for word in ["appdrop", "app drop", "app-drop"] {
            assert!(!lower.contains(word), "{} names {word}", path.display());
        }
    }
    assert!(read >= 2, "the manifest and its audit were read");
}
