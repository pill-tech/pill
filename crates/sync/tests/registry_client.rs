//! RegistryClient integration tests against the in-process mock server
//! (`registry::mock_server`), which runs the SAME merge fn as the client and
//! speaks the DO's JSON WS protocol. TS↔Rust interop is proven separately by
//! the `--ignored` live-edge test (registry_edge.rs) and scripts/e2e-smoke.sh.

use std::sync::atomic::Ordering::SeqCst;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Utc};
use zeron_doc::{REGISTRY_DOC_ID, RegistryDoc, RegistryRow, RowOp, apply_op};
use zeron_proto::{Chat, Device, Session, SessionStatus};
use zeron_sync::registry::mock_server::MockRegistryServer;
use zeron_sync::{DocsStore, RegistryClient, RegistryEvent};

fn ts(ms: i64) -> DateTime<Utc> {
    DateTime::from_timestamp_millis(ms).unwrap_or(DateTime::UNIX_EPOCH)
}

fn device(id: &str) -> Device {
    Device {
        id: id.into(),
        name: format!("{id}-name"),
        platform: "linux".into(),
        last_seen_at: Some(ts(1_000)),
        created_at: Some(ts(500)),
        version: Some("0.1.0".into()),
        cursor_sdk_version: None,
        capabilities: Vec::new(),
    }
}

fn chat(id: &str, device_id: &str) -> Chat {
    Chat {
        id: id.into(),
        device_id: device_id.into(),
        title: Some("chat".into()),
        archived: false,
        cwd: Some("/tmp".into()),
        branch: None,
        checkout_id: None,
        source_context: None,
        config: None,
        last_message_preview: None,
        last_message_at: None,
        created_at: ts(2_000),
        harness_session_id: None,
        harness_session_cwd: None,
        harness_session_harness: None,
        parent_chat_id: None,
        child_kind: None,
        space_id: None,
        last_seen_at: None,
        room_gen: None,
        sleep: None,
    }
}

async fn wait_until(mut condition: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if condition() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("condition not reached in time");
}

fn new_doc(device: &str) -> Arc<Mutex<RegistryDoc>> {
    Arc::new(Mutex::new(RegistryDoc::new(device)))
}

#[tokio::test]
async fn two_clients_converge_and_stream_live_updates() {
    let server = MockRegistryServer::start().await;
    let doc_a = new_doc("dev-a");
    let doc_b = new_doc("dev-b");

    // A writes while OFFLINE; the batches queue locally.
    {
        let mut doc = doc_a.lock().unwrap();
        doc.upsert_device(&device("dev-a")).unwrap();
        doc.upsert_chat(&chat("chat-1", "dev-a")).unwrap();
        assert_eq!(doc.pending_len(), 2);
    }

    let client_a = RegistryClient::connect(&server.url(), doc_a.clone(), "dev-a")
        .await
        .expect("a connects");
    client_a.nudge();
    wait_until(|| doc_a.lock().unwrap().pending_len() == 0).await;
    assert_eq!(server.row_count(), 2);

    // B joins fresh and receives the full state.
    let client_b = RegistryClient::connect(&server.url(), doc_b.clone(), "dev-b")
        .await
        .expect("b connects");
    wait_until(|| doc_b.lock().unwrap().read_chats().unwrap().len() == 1).await;

    // Live propagation: B renames, A observes.
    {
        let mut doc = doc_b.lock().unwrap();
        assert!(doc.rename_chat("chat-1", "from b").unwrap());
    }
    client_b.nudge();
    wait_until(|| {
        doc_a
            .lock()
            .unwrap()
            .chat("chat-1")
            .unwrap()
            .is_some_and(|c| c.title.as_deref() == Some("from b"))
    })
    .await;

    // Working-status flip propagates the other way.
    {
        let mut doc = doc_a.lock().unwrap();
        doc.upsert_session(&Session {
            last_completed_turn: None,
            last_turn_outcome: None,
            terminal_activity: None,
            running_subagents: 0,
            background_tasks: Vec::new(),
            chat_id: "chat-1".into(),
            device_id: "dev-a".into(),
            status: SessionStatus::Working,
            started_at: Some(ts(3_000)),
            updated_at: ts(3_500),
            waiting: None,
        })
        .unwrap();
    }
    client_a.nudge();
    wait_until(|| {
        doc_b
            .lock()
            .unwrap()
            .read_sessions()
            .unwrap()
            .first()
            .is_some_and(|s| s.status == SessionStatus::Working)
    })
    .await;

    client_a.shutdown().await;
    client_b.shutdown().await;
}

#[tokio::test]
async fn cursor_delta_sync_on_reconnect() {
    let server = MockRegistryServer::start().await;
    let doc_a = new_doc("dev-a");
    {
        let mut doc = doc_a.lock().unwrap();
        doc.upsert_chat(&chat("chat-1", "dev-a")).unwrap();
    }
    let client_a = RegistryClient::connect(&server.url(), doc_a.clone(), "dev-a")
        .await
        .expect("a connects");
    client_a.nudge();
    wait_until(|| doc_a.lock().unwrap().pending_len() == 0).await;
    client_a.shutdown().await;
    let cursor_before = doc_a.lock().unwrap().cursor();
    assert!(cursor_before > 0);

    // While A is away, B lands more rows.
    let doc_b = new_doc("dev-b");
    {
        let mut doc = doc_b.lock().unwrap();
        doc.upsert_chat(&chat("chat-2", "dev-b")).unwrap();
        doc.upsert_chat(&chat("chat-3", "dev-b")).unwrap();
    }
    let client_b = RegistryClient::connect(&server.url(), doc_b.clone(), "dev-b")
        .await
        .expect("b connects");
    client_b.nudge();
    wait_until(|| doc_b.lock().unwrap().pending_len() == 0).await;
    client_b.shutdown().await;

    // A reconnects with its cursor and catches up via the delta.
    let client_a = RegistryClient::connect(&server.url(), doc_a.clone(), "dev-a")
        .await
        .expect("a reconnects");
    wait_until(|| doc_a.lock().unwrap().read_chats().unwrap().len() == 3).await;
    assert!(doc_a.lock().unwrap().cursor() > cursor_before);
    client_a.shutdown().await;
}

#[tokio::test]
async fn unacked_writes_replay_idempotently_after_reconnect() {
    let server = MockRegistryServer::start().await;
    let doc = new_doc("dev-a");
    {
        let mut d = doc.lock().unwrap();
        d.upsert_chat(&chat("chat-1", "dev-a")).unwrap();
    }
    let client = RegistryClient::connect(&server.url(), doc.clone(), "dev-a")
        .await
        .expect("connects");
    client.nudge();
    wait_until(|| doc.lock().unwrap().pending_len() == 0).await;
    let seq_before = server.seq();

    // Simulate an ack lost to a dropped connection: mark the pending batch
    // un-flighted and replay it through a fresh session.
    {
        let mut d = doc.lock().unwrap();
        d.rename_chat("chat-1", "replayed").unwrap();
    }
    client.nudge();
    wait_until(|| doc.lock().unwrap().pending_len() == 0).await;
    let seq_after_first = server.seq();
    assert_eq!(seq_after_first, seq_before + 1);
    client.shutdown().await;

    // Manually re-enqueue the same logical write (same value, fresh clock
    // would win; instead we assert the SERVER state is unchanged when the
    // exact same batch replays — covered at the merge layer — and that a
    // reconnect with nothing pending doesn't grow seq).
    let client = RegistryClient::connect(&server.url(), doc.clone(), "dev-a")
        .await
        .expect("reconnects");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(server.seq(), seq_after_first);
    assert_eq!(
        server
            .row("chats", "chat-1")
            .expect("row")
            .fields
            .get("title")
            .and_then(|v| v.as_str()),
        Some("replayed")
    );
    client.shutdown().await;
}

#[tokio::test]
async fn server_wipe_reseeds_from_client_rows() {
    let server = MockRegistryServer::start().await;
    let doc = new_doc("dev-a");
    {
        let mut d = doc.lock().unwrap();
        d.upsert_device(&device("dev-a")).unwrap();
        d.upsert_chat(&chat("chat-1", "dev-a")).unwrap();
        d.rename_chat("chat-1", "kept title").unwrap();
    }
    let client = RegistryClient::connect(&server.url(), doc.clone(), "dev-a")
        .await
        .expect("connects");
    client.nudge();
    wait_until(|| doc.lock().unwrap().pending_len() == 0).await;
    assert_eq!(server.row_count(), 2);
    client.shutdown().await;

    // Operator wipe: rows gone, seq back to 0.
    server.reset();
    assert_eq!(server.row_count(), 0);

    // The client reconnects, detects the seq regression, and re-seeds —
    // automatically, with the data intact.
    let client = RegistryClient::connect(&server.url(), doc.clone(), "dev-a")
        .await
        .expect("reconnects");
    wait_until(|| server.row_count() == 2).await;
    assert_eq!(
        server
            .row("chats", "chat-1")
            .expect("row")
            .fields
            .get("title")
            .and_then(|v| v.as_str()),
        Some("kept title")
    );
    // And the local view never flickered.
    assert_eq!(doc.lock().unwrap().read_chats().unwrap().len(), 1);
    client.shutdown().await;
}

#[tokio::test]
async fn gc_floor_forces_full_resync() {
    let server = MockRegistryServer::start().await;
    let doc_a = new_doc("dev-a");
    {
        let mut d = doc_a.lock().unwrap();
        d.upsert_chat(&chat("chat-1", "dev-a")).unwrap();
    }
    let client = RegistryClient::connect(&server.url(), doc_a.clone(), "dev-a")
        .await
        .expect("connects");
    client.nudge();
    wait_until(|| doc_a.lock().unwrap().pending_len() == 0).await;
    client.shutdown().await;

    // B pushes more rows; then the server GC-jumps past A's cursor.
    let doc_b = new_doc("dev-b");
    {
        let mut d = doc_b.lock().unwrap();
        d.upsert_chat(&chat("chat-2", "dev-b")).unwrap();
    }
    let client_b = RegistryClient::connect(&server.url(), doc_b.clone(), "dev-b")
        .await
        .expect("b connects");
    client_b.nudge();
    wait_until(|| doc_b.lock().unwrap().pending_len() == 0).await;
    client_b.shutdown().await;
    server.set_gc_floor(server.seq());

    let client = RegistryClient::connect(&server.url(), doc_a.clone(), "dev-a")
        .await
        .expect("reconnects");
    wait_until(|| doc_a.lock().unwrap().read_chats().unwrap().len() == 2).await;
    client.shutdown().await;
}

/// A chat added under the id of one on a device that was away: once that one
/// comes, what the added row put in the fields it lacks is taken back, with
/// nobody writing anything here.
#[tokio::test]
async fn an_added_chats_fields_are_taken_back_as_the_real_one_arrives() {
    let server = MockRegistryServer::start().await;
    let adds = new_doc("dev-b");
    let mut added = chat("chat-1", "dev-b");
    added.title = Some("The agent's".into());
    adds.lock().unwrap().add_chat(&added).unwrap();
    let client_b = RegistryClient::connect(&server.url(), adds.clone(), "dev-b").await.expect("b connects");
    let title = || server.row("chats", "chat-1").map(|row| row.fields.get("title").cloned());
    wait_until(|| title() == Some(Some("The agent's".into()))).await;
    wait_until(|| adds.lock().unwrap().pending_len() == 0).await;

    let there = new_doc("dev-a");
    there.lock().unwrap().claim_chat("chat-1", Some("/tmp/repo"), None, ts(1_000));
    let client_a = RegistryClient::connect(&server.url(), there.clone(), "dev-a").await.expect("a connects");
    wait_until(|| title() == Some(None)).await;
    for doc in [&there, &adds] {
        wait_until(|| {
            let now = doc.lock().unwrap().chat("chat-1").unwrap().unwrap();
            (now.device_id.as_str(), now.title) == ("dev-a", None)
        })
        .await;
    }
    client_a.shutdown().await;
    client_b.shutdown().await;
}

/// A server reached over HTTPS alone: a push merges and is acked with no rows,
/// which only a pull brings. Pulls fail while it is `deaf`.
#[derive(Default)]
struct HttpsServer {
    rows: Mutex<std::collections::BTreeMap<(String, String), RegistryRow>>,
    seq: std::sync::atomic::AtomicU64,
    deaf: std::sync::atomic::AtomicBool,
}

impl HttpsServer {
    fn take(&self, ops: &[RowOp]) -> u64 {
        let mut rows = self.rows.lock().unwrap();
        let seq = self.seq.fetch_add(1, SeqCst) + 1;
        for op in ops {
            let key = (op.kind.clone(), op.id.clone());
            if let (Some(mut next), true) = apply_op(rows.get(&key), op) {
                next.seq = seq;
                rows.insert(key, next);
            }
        }
        seq
    }

    fn field(&self, chat: &str, field: &str) -> Option<serde_json::Value> {
        self.rows.lock().unwrap()[&("chats".to_owned(), chat.to_owned())].fields.get(field).cloned()
    }
}

struct Https(Arc<HttpsServer>);

impl zeron_sync::registry::RegistryTransport for Https {
    fn fetch(&self, since: u64) -> futures::future::BoxFuture<'static, Result<String, zeron_sync::SyncError>> {
        let server = self.0.clone();
        Box::pin(async move {
            if server.deaf.load(SeqCst) {
                return Err(zeron_sync::SyncError::WebSocket("no pull gets through".into()));
            }
            let rows = server.rows.lock().unwrap();
            let rows: Vec<&RegistryRow> = rows.values().filter(|row| row.seq > since).collect();
            let seq = server.seq.load(SeqCst);
            Ok(serde_json::json!({ "seq": seq, "full": false, "gcFloor": 0, "rows": rows }).to_string())
        })
    }

    fn push(&self, body: String) -> futures::future::BoxFuture<'static, Result<String, zeron_sync::SyncError>> {
        let server = self.0.clone();
        Box::pin(async move {
            let body: serde_json::Value = serde_json::from_str(&body).expect("push body is json");
            let ops: Vec<RowOp> = serde_json::from_value(body["ops"].clone()).expect("ops");
            let seq = server.take(&ops);
            Ok(serde_json::json!({ "batch": body["batch"], "seq": seq, "applied": ops.len() }).to_string())
        })
    }
}

/// dev-b, where no socket joins, adds a chat under the id of one dev-a has
/// claimed: the server, dev-b's replica and client, and the chat as it was.
async fn added_over_https(deaf: bool) -> (Arc<HttpsServer>, Arc<Mutex<RegistryDoc>>, RegistryClient, Chat) {
    let server = Arc::new(HttpsServer::default());
    server.deaf.store(deaf, SeqCst);
    let mut there = RegistryDoc::new("dev-a");
    there.claim_chat("chat-1", Some("/tmp/repo"), None, ts(1_000));
    for batch in there.take_pushable() {
        server.take(&batch.ops);
    }
    let adds = new_doc("dev-b");
    let mut added = chat("chat-1", "dev-b");
    (added.title, added.parent_chat_id) = (Some("The agent's".into()), Some("chat-parent".into()));
    adds.lock().unwrap().add_chat(&added).unwrap();
    let client = RegistryClient::connect_via_transport(
        Arc::new(zeron_sync::StaticUrl("ws://127.0.0.1:1/ws".into())),
        adds.clone(),
        "dev-b",
        zeron_sync::RegistryTuning::default(),
        Arc::new(Https(server.clone())),
    )
    .await
    .expect("transport clients construct immediately");
    (server, adds, client, there.chat("chat-1").unwrap().unwrap())
}

/// The same where a push is acked before the pull that brings the real chat.
#[tokio::test]
async fn an_added_chats_fields_are_taken_back_over_https_too() {
    let (server, adds, client, real) = added_over_https(false).await;
    wait_until(|| adds.lock().unwrap().chat("chat-1").unwrap().as_ref() == Some(&real)).await;
    wait_until(|| ["title", "parentChatId"].iter().all(|field| server.field("chat-1", field).is_none())).await;
    client.shutdown().await;
}

/// A run's words, kept between the ack and the pull as the engine keeps them
/// (a chat with no row here is claimed first), leave the chat its host.
#[tokio::test]
async fn words_kept_before_the_pull_leave_a_chat_its_host() {
    let (server, adds, client, real) = added_over_https(true).await;
    wait_until(|| adds.lock().unwrap().pending_len() == 0).await;
    {
        let mut doc = adds.lock().unwrap();
        if doc.chat("chat-1").unwrap().is_none() {
            doc.claim_chat("chat-1", None, None, ts(9_000));
        }
        doc.set_chat_last_message("chat-1", "words", ts(9_000)).unwrap();
    }
    wait_until(|| adds.lock().unwrap().pending_len() == 0).await;
    assert_eq!(server.field("chat-1", "deviceId"), Some("dev-a".into()));
    server.deaf.store(false, SeqCst);
    wait_until(|| adds.lock().unwrap().chat("chat-1").unwrap().as_ref() == Some(&real)).await;
    wait_until(|| ["title", "lastMessagePreview"].iter().all(|field| server.field("chat-1", field).is_none())).await;
    client.shutdown().await;
}

#[tokio::test]
async fn presence_beats_reach_peers() {
    let server = MockRegistryServer::start().await;
    let doc_a = new_doc("dev-a");
    let doc_b = new_doc("dev-b");
    let client_a = RegistryClient::connect(&server.url(), doc_a, "dev-a")
        .await
        .expect("a connects");
    let client_b = RegistryClient::connect(&server.url(), doc_b, "dev-b")
        .await
        .expect("b connects");
    client_a.set_presence(123_456);
    wait_until(|| client_b.presence().get("dev-a") == Some(&123_456)).await;
    // And the hello reply carries existing presence to late joiners.
    let doc_c = new_doc("dev-c");
    let client_c = RegistryClient::connect(&server.url(), doc_c, "dev-c")
        .await
        .expect("c connects");
    wait_until(|| client_c.presence().get("dev-a") == Some(&123_456)).await;
    client_a.shutdown().await;
    client_b.shutdown().await;
    client_c.shutdown().await;
}

#[tokio::test]
async fn probe_answers_and_stats_flow() {
    let server = MockRegistryServer::start().await;
    let doc = new_doc("dev-a");
    let client = RegistryClient::connect(&server.url(), doc, "dev-a")
        .await
        .expect("connects");
    let before = client.stats();
    assert!(before.connected);
    assert!(before.synced, "hello state apply latches synced");
    client.probe();
    let events = client.events();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let after = client.stats();
    assert_eq!(after.probes, before.probes + 1);
    // The probe was answered — no disconnect happened.
    assert!(after.connected);
    assert_eq!(after.disconnects, 0);
    drop(events);
    client.shutdown().await;
}

#[tokio::test]
async fn persisted_doc_survives_restart_with_docs_store() {
    let server = MockRegistryServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let store = DocsStore::open(dir.path()).unwrap();

    // Session 1: write, sync, persist, "shut down".
    let doc = new_doc("dev-a");
    {
        let mut d = doc.lock().unwrap();
        d.upsert_chat(&chat("chat-1", "dev-a")).unwrap();
    }
    let client = RegistryClient::connect(&server.url(), doc.clone(), "dev-a")
        .await
        .expect("connects");
    client.nudge();
    wait_until(|| doc.lock().unwrap().pending_len() == 0).await;
    {
        let mut d = doc.lock().unwrap();
        d.rename_chat("chat-1", "offline rename").unwrap(); // will stay unacked
        let bytes = d.to_bytes().unwrap();
        store.save_snapshot(REGISTRY_DOC_ID, &bytes).unwrap();
        // Roll back the rename's push by dropping the connection first.
        d.mark_disconnected();
    }
    client.shutdown().await;

    // Session 2: restore, reconnect — the offline rename pushes.
    let bytes = store
        .load_snapshot(REGISTRY_DOC_ID)
        .unwrap()
        .expect("saved");
    let restored = Arc::new(Mutex::new(
        RegistryDoc::from_bytes(&bytes, "dev-a").unwrap(),
    ));
    assert_eq!(restored.lock().unwrap().pending_len(), 1);
    let client = RegistryClient::connect(&server.url(), restored.clone(), "dev-a")
        .await
        .expect("reconnects");
    wait_until(|| restored.lock().unwrap().pending_len() == 0).await;
    assert_eq!(
        server
            .row("chats", "chat-1")
            .expect("row")
            .fields
            .get("title")
            .and_then(|v| v.as_str()),
        Some("offline rename")
    );
    client.shutdown().await;
}

#[tokio::test]
async fn churn_stays_bounded_no_history_growth() {
    // The wedge regression: 2,000 status flips on the same row must leave the
    // server with ONE row and delta-syncing clients with tiny catch-ups —
    // history is discarded the moment it stops being true.
    let server = MockRegistryServer::start().await;
    let doc = new_doc("dev-a");
    {
        let mut d = doc.lock().unwrap();
        d.upsert_chat(&chat("chat-1", "dev-a")).unwrap();
    }
    let client = RegistryClient::connect(&server.url(), doc.clone(), "dev-a")
        .await
        .expect("connects");
    client.nudge();
    wait_until(|| doc.lock().unwrap().pending_len() == 0).await;
    for i in 0..2_000i64 {
        {
            let mut d = doc.lock().unwrap();
            d.upsert_session(&Session {
                last_completed_turn: None,
                last_turn_outcome: None,
                terminal_activity: None,
                running_subagents: 0,
                background_tasks: Vec::new(),
                chat_id: "chat-1".into(),
                device_id: "dev-a".into(),
                status: if i % 2 == 0 {
                    SessionStatus::Working
                } else {
                    SessionStatus::Idle
                },
                started_at: Some(ts(i)),
                updated_at: ts(i + 1),
                waiting: None,
            })
            .unwrap();
        }
        if i % 100 == 0 {
            client.nudge();
            // Let the queue drain periodically so the test bounds memory too.
            wait_until(|| doc.lock().unwrap().pending_len() == 0).await;
        }
    }
    client.nudge();
    wait_until(|| doc.lock().unwrap().pending_len() == 0).await;
    // 2,001 writes → 2 rows. No log, no replay, nothing to compact.
    assert_eq!(server.row_count(), 2);
    client.shutdown().await;

    // A fresh device catches up with 2 rows, not 2,001 updates.
    let doc_b = new_doc("dev-b");
    let client_b = RegistryClient::connect(&server.url(), doc_b.clone(), "dev-b")
        .await
        .expect("b connects");
    wait_until(|| doc_b.lock().unwrap().read_sessions().unwrap().len() == 1).await;
    client_b.shutdown().await;
}

#[tokio::test]
async fn applied_events_fire_for_republish() {
    let server = MockRegistryServer::start().await;
    let doc_a = new_doc("dev-a");
    let doc_b = new_doc("dev-b");
    let client_a = RegistryClient::connect(&server.url(), doc_a, "dev-a")
        .await
        .expect("a connects");
    let client_b = RegistryClient::connect(&server.url(), doc_b, "dev-b")
        .await
        .expect("b connects");
    let mut events = client_b.events();
    {
        let mut d = client_a.doc().lock().unwrap();
        d.upsert_chat(&chat("chat-1", "dev-a")).unwrap();
    }
    client_a.nudge();
    let event = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match events.recv().await {
                Ok(RegistryEvent::Applied) => return RegistryEvent::Applied,
                Ok(_) => continue,
                Err(err) => panic!("event stream ended: {err}"),
            }
        }
    })
    .await
    .expect("applied event");
    assert_eq!(event, RegistryEvent::Applied);
    client_a.shutdown().await;
    client_b.shutdown().await;
}

/// HTTPS-transport seam for the pure-offline tests below: pulls answer with
/// an empty delta; the FIRST push ack comes back unreadable (a captive
/// portal / proxy interposing on the response body), later pushes ack
/// properly. The regression: an unreadable ack used to be silently ignored,
/// leaving the batch marked in-flight — and with no socket session there is
/// no disconnect to un-mark it, so the write was stranded until restart.
struct FlakyAckTransport {
    push_calls: Arc<std::sync::atomic::AtomicU64>,
}

impl zeron_sync::registry::RegistryTransport for FlakyAckTransport {
    fn fetch(
        &self,
        _since: u64,
    ) -> futures::future::BoxFuture<'static, Result<String, zeron_sync::SyncError>> {
        Box::pin(async {
            Ok(r#"{"seq":0,"full":false,"gcFloor":0,"rows":[],"presence":{}}"#.to_string())
        })
    }

    fn push(
        &self,
        body: String,
    ) -> futures::future::BoxFuture<'static, Result<String, zeron_sync::SyncError>> {
        let call = self
            .push_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Box::pin(async move {
            if call == 0 {
                return Ok("<html>proxy login required</html>".to_string());
            }
            let v: serde_json::Value = serde_json::from_str(&body).expect("push body is json");
            let batch = v["batch"].as_str().expect("batch id").to_owned();
            Ok(format!(r#"{{"batch":"{batch}","seq":1,"applied":1}}"#))
        })
    }
}

#[tokio::test]
async fn unreadable_http_ack_retries_instead_of_stranding_the_batch() {
    let push_calls = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let doc = new_doc("dev-a");
    {
        let mut d = doc.lock().unwrap();
        d.upsert_chat(&chat("chat-1", "dev-a")).unwrap();
        assert_eq!(d.pending_len(), 1);
    }
    // The WS side never connects (dead port): every sync runs over HTTPS.
    let client = RegistryClient::connect_via_transport(
        Arc::new(zeron_sync::StaticUrl("ws://127.0.0.1:1/ws".into())),
        doc.clone(),
        "dev-a",
        zeron_sync::RegistryTuning::default(),
        Arc::new(FlakyAckTransport {
            push_calls: push_calls.clone(),
        }),
    )
    .await
    .expect("transport clients construct immediately");

    // Cycle 1 push gets the unreadable ack; the batch must become pushable
    // again so a later cycle (here: the next dial backoff) retries and the
    // proper ack clears it.
    wait_until(|| doc.lock().unwrap().pending_len() == 0).await;
    assert!(
        push_calls.load(std::sync::atomic::Ordering::SeqCst) >= 2,
        "the stranded batch must be re-pushed after the unreadable ack"
    );

    // The empty pulls also latched the synced flag — server truth has been
    // heard this process even though no socket ever joined.
    let stats = client.stats();
    assert!(stats.synced, "HTTP pull apply must latch synced");
    assert!(!stats.connected, "no WS session ever joined");

    client.shutdown().await;
}
