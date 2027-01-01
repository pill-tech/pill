//! Native opencode driver against a scripted in-test HTTP/SSE server.
//!
//! The fake speaks just enough of the OpenCode 2.x surface (`/api/info`,
//! `/api/session`, `/api/session/{id}/prompt`, `/api/session/{id}/interrupt`,
//! `/api/model`, `/api/agent`, `/api/command`, `/api/event`) and hands the
//! TEST full control of bus timing via `emit()` — the premature-done class is
//! exactly about what happens between events, so the fixtures must own the
//! clock.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{broadcast, mpsc, oneshot};
use zeron_harness::{
    CancellationToken, Harness, HarnessError, OpencodeHarness, RunControls, SteerMessage,
};
use zeron_proto::{
    AccessMode, AgentEvent, DoneStatus, ReasoningLevel, RunRequest, SandboxLevel, ToolCall,
    UserInputAnswer,
};

// ---------------------------------------------------------------------------
// Fake server
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct FakeOpencode {
    base: String,
    events: broadcast::Sender<(u64, String)>,
    /// Every emitted frame, sequence-stamped — replayed to late SSE
    /// subscribers so tests may emit before the driver's stream connects.
    backlog: Arc<Mutex<Vec<(u64, String)>>>,
    /// Recorded `(path, body)` of every POST, in arrival order.
    posts: Arc<Mutex<Vec<(String, Value)>>>,
    /// The `/api/model` list.
    models: Arc<Mutex<Value>>,
    /// The `/api/agent` list.
    agents: Arc<Mutex<Value>>,
    statuses: Arc<Mutex<serde_json::Map<String, Value>>>,
    /// The `/api/command` list.
    commands: Arc<Mutex<Value>>,
    /// Whether an SSE subscriber existed when the FIRST prompt landed (the
    /// no-replay bus makes prompting before the subscription a real
    /// event-loss race — observed live on fast-failing turns).
    first_prompt_had_subscriber: Arc<Mutex<Option<bool>>>,
    /// Leading 500s to answer `POST /api/session` with.
    fail_session_creates: Arc<Mutex<u32>>,
    /// Answer `POST …/interrupt` with a 500 (a wedged server).
    fail_aborts: Arc<Mutex<bool>>,
    /// Every `DELETE` path, in arrival order.
    deletes: Arc<Mutex<Vec<String>>>,
    /// The merged config `/api/config` answers with.
    config: Arc<Mutex<Value>>,
}

/// The version the fake reports: past 2.0.4, so permission replies carry
/// `decision` and commands `name`.
const FAKE_VERSION: &str = "2.1.2";

impl FakeOpencode {
    async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (events, _) = broadcast::channel::<(u64, String)>(256);
        let fake = Self {
            base,
            events: events.clone(),
            backlog: Arc::new(Mutex::new(Vec::new())),
            posts: Arc::new(Mutex::new(Vec::new())),
            // Non-empty: the catalog read polls an empty list for seconds.
            models: Arc::new(Mutex::new(json!([{
                "providerID": "opencode", "id": "big-pickle", "name": "Big Pickle",
                "enabled": true,
            }]))),
            agents: Arc::new(Mutex::new(json!([]))),
            statuses: Arc::default(),
            commands: Arc::new(Mutex::new(
                json!([{ "name": "init", "description": "Create AGENTS.md" }]),
            )),
            first_prompt_had_subscriber: Arc::new(Mutex::new(None)),
            fail_session_creates: Arc::new(Mutex::new(0)),
            fail_aborts: Arc::new(Mutex::new(false)),
            deletes: Arc::default(),
            config: Arc::new(Mutex::new(json!({}))),
        };
        let accept = fake.clone();
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    return;
                };
                let fake = accept.clone();
                tokio::spawn(async move { fake.serve(stream).await });
            }
        });
        fake
    }

    /// Push one `{type, data}` bus frame.
    fn emit(&self, kind: &str, data: Value) {
        if let Some(id) = data["sessionID"].as_str() {
            let status = match kind {
                "session.status" => Some(data["status"].clone()),
                "session.execution.started" => Some(json!({ "type": "busy" })),
                "session.execution.succeeded"
                | "session.execution.failed"
                | "session.execution.interrupted" => Some(json!({ "type": "idle" })),
                _ => None,
            };
            if let Some(status) = status {
                self.statuses.lock().unwrap().insert(id.to_owned(), status);
            }
        }
        let mut backlog = self.backlog.lock().unwrap();
        let seq = backlog.len() as u64;
        let framed = format!(
            "data: {}\n\n",
            json!({ "id": format!("evt_{seq}"), "type": kind, "data": data })
        );
        backlog.push((seq, framed.clone()));
        let _ = self.events.send((seq, framed));
    }

    fn set_models(&self, models: Value) {
        *self.models.lock().unwrap() = models;
    }

    fn posts_to(&self, path: &str) -> Vec<Value> {
        self.posts
            .lock()
            .unwrap()
            .iter()
            .filter(|(p, _)| p == path)
            .map(|(_, b)| b.clone())
            .collect()
    }

    async fn serve(self, mut stream: tokio::net::TcpStream) {
        let mut buf: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 4096];
        // Keep-alive requests re-enter here.
        loop {
            let header_end = loop {
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos + 4;
                }
                match stream.read(&mut chunk).await {
                    Ok(0) | Err(_) => return,
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                }
            };
            let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
            let mut lines = head.lines();
            let start = lines.next().unwrap_or_default().to_owned();
            let content_length = lines
                .filter_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse::<usize>().ok())
                        .flatten()
                })
                .next()
                .unwrap_or(0);
            while buf.len() < header_end + content_length {
                match stream.read(&mut chunk).await {
                    Ok(0) | Err(_) => return,
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                }
            }
            let body: Value = serde_json::from_slice(&buf[header_end..header_end + content_length])
                .unwrap_or(Value::Null);
            buf.drain(..header_end + content_length);

            let mut parts = start.split_whitespace();
            let method = parts.next().unwrap_or_default().to_owned();
            let target = parts.next().unwrap_or_default().to_owned();
            let path = target.split('?').next().unwrap_or_default().to_owned();

            if method == "GET" && path == "/api/event" {
                // Subscribe FIRST, then snapshot the backlog: frames landing
                // in between arrive on both channels and dedupe by sequence.
                let mut rx = self.events.subscribe();
                let replay = self.backlog.lock().unwrap().clone();
                let mut next_seq = replay.len() as u64;
                let _ = stream
                    .write_all(
                        b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\
                          cache-control: no-cache\r\nconnection: close\r\n\r\n",
                    )
                    .await;
                let _ = stream
                    .write_all(b"data: {\"type\":\"server.connected\",\"data\":{}}\n\n")
                    .await;
                for (_, frame) in &replay {
                    if stream.write_all(frame.as_bytes()).await.is_err() {
                        return;
                    }
                }
                let _ = stream.flush().await;
                while let Ok((seq, frame)) = rx.recv().await {
                    if seq < next_seq {
                        continue;
                    }
                    next_seq = seq + 1;
                    if stream.write_all(frame.as_bytes()).await.is_err() {
                        return;
                    }
                    let _ = stream.flush().await;
                }
                return;
            }

            if method == "POST" {
                if path.ends_with("/prompt") {
                    let mut first = self.first_prompt_had_subscriber.lock().unwrap();
                    if first.is_none() {
                        *first = Some(self.events.receiver_count() > 0);
                    }
                }
                self.posts.lock().unwrap().push((path.clone(), body));
            }
            if method == "DELETE" {
                self.deletes.lock().unwrap().push(path.clone());
            }
            let (status, payload) = self.route(&method, &path);
            let body = payload.to_string();
            let resp = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\n\
                 content-length: {}\r\n\r\n{body}",
                body.len()
            );
            if stream.write_all(resp.as_bytes()).await.is_err() {
                return;
            }
        }
    }

    fn route(&self, method: &str, path: &str) -> (&'static str, Value) {
        let data = |value: Value| ("200 OK", json!({ "data": value }));
        match (method, path) {
            ("GET", "/api/info") => ("200 OK", json!({ "version": FAKE_VERSION })),
            // The merged config a bare run checks: no MCP server on.
            ("GET", "/api/config") => data(self.config.lock().unwrap().clone()),
            ("DELETE", p) if p.starts_with("/api/session/") => data(json!(true)),
            ("GET", "/api/model") => data(self.models.lock().unwrap().clone()),
            ("GET", "/api/agent") => data(self.agents.lock().unwrap().clone()),
            ("GET", "/api/command") => data(self.commands.lock().unwrap().clone()),
            ("GET", "/api/session/active") => {
                data(Value::Object(self.statuses.lock().unwrap().clone()))
            }
            ("POST", "/api/session") => {
                let mut fails = self.fail_session_creates.lock().unwrap();
                if *fails > 0 {
                    *fails -= 1;
                    (
                        "500 Internal Server Error",
                        json!({ "error": { "message": "Unexpected server error." } }),
                    )
                } else {
                    data(json!({ "id": "ses_test" }))
                }
            }
            ("GET", "/api/session/ses_resume") => data(json!({ "id": "ses_resume" })),
            // A lookup that fails for a reason other than the session being
            // gone (2.0.22's own words for the other two, verified live).
            ("GET", "/api/session/ses_flaky") => (
                "500 Internal Server Error",
                json!({ "error": { "message": "Unexpected server error." } }),
            ),
            ("GET", "/api/session/not-a-session") => (
                "400 Bad Request",
                json!({
                    "_tag": "InvalidRequestError",
                    "message": "Expected a string starting with \"ses\"\n  at [\"sessionID\"]",
                    "kind": "Params"
                }),
            ),
            // The reconnect sweep's pending-request listings.
            ("GET", p) if p.ends_with("/permission") || p.ends_with("/form") => data(json!([])),
            ("GET", p) if p.starts_with("/api/session/") => ("404 Not Found", json!({})),
            ("POST", p) if p.ends_with("/interrupt") && *self.fail_aborts.lock().unwrap() => (
                "500 Internal Server Error",
                json!({ "error": { "message": "interrupt failed" } }),
            ),
            ("POST", p)
                if p.starts_with("/api/session/")
                    && (p.ends_with("/prompt")
                        || p.ends_with("/interrupt")
                        || p.ends_with("/model")
                        || p.ends_with("/agent")
                        || p.ends_with("/command")
                        || p.ends_with("/reply")) =>
            {
                ("200 OK", json!({}))
            }
            _ => ("404 Not Found", json!({ "missing": path })),
        }
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn request(prompt: &str) -> RunRequest {
    RunRequest {
        mcp: None,
        prompt: prompt.into(),
        prompt_prefix: None,
        harness: None,
        model: None,
        reasoning: None,
        model_options: serde_json::Map::new(),
        cwd: "/tmp".into(),
        sandbox: SandboxLevel::DangerFullAccess,
        auto_approve: true,
        access: Default::default(),
        plan: false,
        attachments: Vec::new(),
        resume: None,
        worktree: None,
        env: Default::default(),
        bare_system_prompt: None,
        extra_mcp: Vec::new(),
    }
}

#[allow(clippy::type_complexity)]
fn controls() -> (RunControls, mpsc::Sender<SteerMessage>, CancellationToken) {
    let (steer_tx, steering) = mpsc::channel(8);
    let token = CancellationToken::new();
    let controls = RunControls {
        realtime: None,
        execution_lease: None,
        request_input: Box::new(move |questions| {
            let (tx, rx) = oneshot::channel();
            let answers: Vec<UserInputAnswer> = questions
                .iter()
                .map(|q| UserInputAnswer {
                    question_id: q.id.clone(),
                    labels: q.options.first().cloned().into_iter().collect(),
                })
                .collect();
            let _ = tx.send(answers);
            rx
        }),
        steering,
        interrupt: token.clone(),
        turn: Default::default(),
    };
    (controls, steer_tx, token)
}

fn harness(fake: &FakeOpencode) -> OpencodeHarness {
    OpencodeHarness::new().with_base_url(fake.base.clone())
}

/// Emit the opening frames of an assistant step: the execution starts
/// (busy) and the step names its assistant message.
fn assistant_message(fake: &FakeOpencode, session: &str, message: &str) {
    fake.emit("session.execution.started", json!({ "sessionID": session }));
    fake.emit(
        "session.step.started",
        json!({ "sessionID": session, "assistantMessageID": message }),
    );
}

/// The full text of the step's first text item so far.
fn text(fake: &FakeOpencode, session: &str, message: &str, text: &str) {
    fake.emit(
        "session.text.ended",
        json!({
            "sessionID": session, "assistantMessageID": message, "ordinal": 0, "text": text,
        }),
    );
}

/// A tool call that has its input and is running.
fn tool_running(fake: &FakeOpencode, message: &str, id: &str, name: &str, input: Value) {
    let at = json!({ "sessionID": "ses_test", "assistantMessageID": message, "id": id });
    let mut started = at.clone();
    started["name"] = json!(name);
    fake.emit("session.tool.input.started", started);
    let mut called = at;
    called["input"] = input;
    fake.emit("session.tool.called", called);
}

fn tool_done(fake: &FakeOpencode, message: &str, id: &str, output: &str) {
    fake.emit(
        "session.tool.success",
        json!({
            "sessionID": "ses_test", "assistantMessageID": message, "id": id,
            "content": [{ "type": "text", "text": output }],
        }),
    );
}

/// The chip id of a tool call on the main session.
fn chip(message: &str, id: &str) -> String {
    format!("ses_test:{message}:{id}")
}

/// The turn's terminal success frame.
fn idle(fake: &FakeOpencode, session: &str) {
    fake.emit(
        "session.execution.succeeded",
        json!({ "sessionID": session }),
    );
}

/// The turn's terminal interrupt frame.
fn interrupted(fake: &FakeOpencode, session: &str) {
    fake.emit(
        "session.execution.interrupted",
        json!({ "sessionID": session }),
    );
}

/// The turn's terminal failure frame.
fn failed(fake: &FakeOpencode, session: &str, kind: &str, message: &str) {
    fake.emit(
        "session.execution.failed",
        json!({ "sessionID": session, "error": { "type": kind, "message": message } }),
    );
}

async fn next_event(
    stream: &mut (impl futures::Stream<Item = Result<AgentEvent, HarnessError>> + Unpin),
) -> AgentEvent {
    tokio::time::timeout(Duration::from_secs(10), stream.next())
        .await
        .expect("event within budget")
        .expect("stream open")
        .expect("ok event")
}

/// Poll until `path` has received `n` POSTs; returns their bodies.
async fn wait_posts(fake: &FakeOpencode, path: &str, n: usize) -> Vec<Value> {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let posts = fake.posts_to(path);
            if posts.len() >= n {
                return posts;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{path} never saw {n} posts"))
}

/// Drain until a Done arrives; returns everything seen (Done last).
async fn drain_to_done(
    stream: &mut (impl futures::Stream<Item = Result<AgentEvent, HarnessError>> + Unpin),
) -> Vec<AgentEvent> {
    let mut events = Vec::new();
    loop {
        let ev = next_event(stream).await;
        let done = matches!(&ev, AgentEvent::Done { .. });
        events.push(ev);
        if done {
            return events;
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[tokio::test]
async fn thinking_streams_and_the_turn_settles_only_on_idle() {
    let fake = FakeOpencode::start().await;
    let (controls, _steer, _token) = controls();
    let mut stream = harness(&fake)
        .run(request("hi"), controls)
        .await
        .expect("run starts");

    let started = next_event(&mut stream).await;
    assert!(matches!(
        &started,
        AgentEvent::SessionStarted { session_id, .. } if session_id == "ses_test"
    ));
    // AvailableCommands from /api/command.
    let commands = next_event(&mut stream).await;
    assert!(matches!(
        &commands,
        AgentEvent::AvailableCommands { commands } if commands.len() == 1
    ));

    assistant_message(&fake, "ses_test", "msg_1");
    // Reasoning item: open snapshot → deltas → closing snapshot (full text,
    // must dedup to nothing).
    let reasoning = json!({
        "sessionID": "ses_test", "assistantMessageID": "msg_1", "ordinal": 0, "text": "",
    });
    fake.emit("session.reasoning.started", reasoning.clone());
    fake.emit(
        "session.reasoning.delta",
        json!({
            "sessionID": "ses_test", "assistantMessageID": "msg_1", "ordinal": 0,
            "delta": "let me think",
        }),
    );
    let thinking = next_event(&mut stream).await;
    assert!(matches!(
        &thinking,
        AgentEvent::ReasoningDelta { text } if text == "let me think"
    ));
    let mut ended = reasoning;
    ended["text"] = json!("let me think");
    fake.emit("session.reasoning.ended", ended);

    // Text streams; the turn must NOT settle during the quiet gap after it —
    // only the terminal frame ends the turn (the premature-done regression).
    text(&fake, "ses_test", "msg_1", "Hello");
    let delta = next_event(&mut stream).await;
    assert!(matches!(&delta, AgentEvent::TextDelta { text } if text == "Hello"));
    let quiet = tokio::time::timeout(Duration::from_millis(600), stream.next()).await;
    assert!(quiet.is_err(), "nothing may settle a quiet-but-live turn");

    idle(&fake, "ses_test");
    let events = drain_to_done(&mut stream).await;
    assert!(matches!(
        events.first(),
        Some(AgentEvent::AssistantMessageCompleted { .. })
    ));
    assert!(matches!(
        events.last(),
        Some(AgentEvent::Done {
            status: DoneStatus::Completed,
            session_id: Some(sid),
            ..
        }) if sid == "ses_test"
    ));
}

#[tokio::test]
async fn foreign_session_idle_never_settles_our_turn() {
    // The exact bug in opencode's own ACP layer: the first idle observed —
    // any session's — settled the turn.
    let fake = FakeOpencode::start().await;
    let (controls, _steer, _token) = controls();
    let mut stream = harness(&fake)
        .run(request("hi"), controls)
        .await
        .expect("run starts");
    let _ = next_event(&mut stream).await; // SessionStarted
    let _ = next_event(&mut stream).await; // AvailableCommands

    assistant_message(&fake, "ses_test", "msg_1");
    idle(&fake, "ses_OTHER");
    let quiet = tokio::time::timeout(Duration::from_millis(600), stream.next()).await;
    assert!(quiet.is_err(), "a foreign session's idle settled our turn");

    idle(&fake, "ses_test");
    let events = drain_to_done(&mut stream).await;
    assert!(matches!(
        events.last(),
        Some(AgentEvent::Done {
            status: DoneStatus::Completed,
            ..
        })
    ));
}

#[tokio::test]
async fn model_and_advertised_variant_are_set_on_the_session() {
    let fake = FakeOpencode::start().await;
    fake.set_models(json!([{
        "providerID": "anthropic", "id": "opus", "name": "Opus", "enabled": true,
        "variants": [{ "id": "high" }, { "id": "max" }],
    }]));
    let (controls, _steer, _token) = controls();
    let mut req = request("hi");
    req.model = Some("anthropic/opus".into());
    req.reasoning = Some(ReasoningLevel::XHigh);
    let mut stream = harness(&fake).run(req, controls).await.expect("run starts");
    let _ = next_event(&mut stream).await;
    let _ = next_event(&mut stream).await;

    let prompts = wait_posts(&fake, "/api/session/ses_test/prompt", 1).await;
    let models = fake.posts_to("/api/session/ses_test/model");
    // XHigh isn't advertised: the ladder clamps to "high".
    assert_eq!(
        models,
        [json!({ "model": { "providerID": "anthropic", "id": "opus", "variant": "high" } })]
    );
    assert_eq!(prompts[0]["text"], "hi");
    assert!(prompts[0].get("model").is_none(), "{}", prompts[0]);

    assistant_message(&fake, "ses_test", "msg_1");
    idle(&fake, "ses_test");
    drain_to_done(&mut stream).await;
}

#[tokio::test]
async fn steer_queues_mid_turn_and_delivers_at_idle() {
    let fake = FakeOpencode::start().await;
    let (controls, steer, _token) = controls();
    let mut stream = harness(&fake)
        .run(request("hi"), controls)
        .await
        .expect("run starts");
    let _ = next_event(&mut stream).await;
    let _ = next_event(&mut stream).await;

    assistant_message(&fake, "ses_test", "msg_1");
    text(&fake, "ses_test", "msg_1", "working");
    let _ = next_event(&mut stream).await; // TextDelta

    steer
        .send(SteerMessage {
            prompt: "also do this".into(),
            prompt_prefix: None,
            message_id: None,
            attachments: Vec::new(),
            config: None,
            non_preemptive: false,
        })
        .await
        .unwrap();
    // Give the steer time to land in the queue, then end turn 1.
    tokio::time::sleep(Duration::from_millis(100)).await;
    idle(&fake, "ses_test");

    let ev = next_event(&mut stream).await;
    assert!(
        matches!(&ev, AgentEvent::Steered { .. }),
        "queued steer must continue the run at the turn boundary, got {ev:?}"
    );
    // The steer went out as a second prompt on the SAME session.
    let prompts = wait_posts(&fake, "/api/session/ses_test/prompt", 2).await;
    assert_eq!(prompts[1]["text"], "also do this");

    // Turn 2 settles normally.
    assistant_message(&fake, "ses_test", "msg_2");
    idle(&fake, "ses_test");
    let events = drain_to_done(&mut stream).await;
    assert!(matches!(
        events.last(),
        Some(AgentEvent::Done {
            status: DoneStatus::Completed,
            ..
        })
    ));
}

#[tokio::test]
async fn interrupt_aborts_and_settles_interrupted() {
    let fake = FakeOpencode::start().await;
    let (controls, _steer, token) = controls();
    let mut stream = harness(&fake)
        .run(request("hi"), controls)
        .await
        .expect("run starts");
    let _ = next_event(&mut stream).await;
    let _ = next_event(&mut stream).await;

    assistant_message(&fake, "ses_test", "msg_1");
    token.cancel();
    wait_posts(&fake, "/api/session/ses_test/interrupt", 1).await;
    interrupted(&fake, "ses_test");
    let events = drain_to_done(&mut stream).await;
    assert!(matches!(
        events.last(),
        Some(AgentEvent::Done {
            status: DoneStatus::Interrupted,
            ..
        })
    ));
}

/// Start a run on `driver` with a turn stop wired in, and wait until its
/// first turn streams.
async fn stoppable_turn(
    fake: &FakeOpencode,
    driver: OpencodeHarness,
) -> (
    futures::stream::BoxStream<'static, Result<AgentEvent, HarnessError>>,
    mpsc::Sender<SteerMessage>,
    zeron_harness::TurnControl,
) {
    let (mut controls, steer, _token) = controls();
    let turn = zeron_harness::TurnControl::default();
    controls.turn = turn.clone();
    assert!(driver.stops_turn_in_place());
    let mut stream = driver
        .run(request("hi"), controls)
        .await
        .expect("run starts");
    let _ = next_event(&mut stream).await;
    let _ = next_event(&mut stream).await;
    assistant_message(fake, "ses_test", "msg_1");
    text(fake, "ses_test", "msg_1", "working");
    assert_eq!(
        next_event(&mut stream).await,
        AgentEvent::TextDelta {
            text: "working".into()
        }
    );
    (stream, steer, turn)
}

/// A stop the server never acknowledged must not leave the session taking
/// prompts: the turn may still be running. The runtime goes, its mailbox
/// closed before the stop reads settled.
async fn assert_torn_down(
    stream: &mut futures::stream::BoxStream<'static, Result<AgentEvent, HarnessError>>,
    steer: &mpsc::Sender<SteerMessage>,
) {
    let events = drain_to_done(stream).await;
    assert!(
        matches!(
            events.last(),
            Some(AgentEvent::Done {
                status: DoneStatus::Interrupted,
                error: None,
                ..
            })
        ),
        "{events:?}"
    );
    assert!(
        steer.is_closed(),
        "the mailbox closes before the stop settles"
    );
    let end = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("stream ends");
    assert!(end.is_none(), "the runtime is gone: {end:?}");
}

#[tokio::test]
async fn a_stop_the_server_rejects_tears_the_runtime_down() {
    let fake = FakeOpencode::start().await;
    *fake.fail_aborts.lock().unwrap() = true;
    let (mut stream, steer, turn) = stoppable_turn(&fake, harness(&fake)).await;
    turn.stop_turn();
    wait_posts(&fake, "/api/session/ses_test/interrupt", 1).await;
    assert_torn_down(&mut stream, &steer).await;
}

#[tokio::test]
async fn a_stop_the_server_never_settles_tears_the_runtime_down() {
    let fake = FakeOpencode::start().await;
    let driver = harness(&fake).with_graces(Duration::from_millis(200), Duration::from_millis(100));
    let (mut stream, steer, turn) = stoppable_turn(&fake, driver).await;
    turn.stop_turn();
    wait_posts(&fake, "/api/session/ses_test/interrupt", 1).await;
    // Accepted, but no terminal frame ever follows.
    assert_torn_down(&mut stream, &steer).await;
}

#[tokio::test]
async fn an_acknowledged_stop_drops_late_output_and_keeps_the_session() {
    let fake = FakeOpencode::start().await;
    let (mut stream, steer, turn) = stoppable_turn(&fake, harness(&fake)).await;
    turn.stop_turn();
    wait_posts(&fake, "/api/session/ses_test/interrupt", 1).await;
    // The stopped turn's output still in flight when the interrupt landed.
    fake.emit(
        "session.text.ended",
        json!({
            "sessionID": "ses_test", "assistantMessageID": "msg_1", "ordinal": 1,
            "text": "late",
        }),
    );
    interrupted(&fake, "ses_test");
    let events = drain_to_done(&mut stream).await;
    assert_eq!(
        events,
        vec![AgentEvent::Done {
            status: DoneStatus::Interrupted,
            result: None,
            error: None,
            session_id: Some("ses_test".into()),
        }],
        "the stopped turn's late output is dropped"
    );

    // The same session takes the next prompt.
    steer
        .send(SteerMessage::text("carry on"))
        .await
        .expect("the mailbox stays open");
    let prompts = wait_posts(&fake, "/api/session/ses_test/prompt", 2).await;
    assert_eq!(prompts[1]["text"], "carry on");
    assistant_message(&fake, "ses_test", "msg_2");
    idle(&fake, "ses_test");
    let events = drain_to_done(&mut stream).await;
    assert!(matches!(
        events.last(),
        Some(AgentEvent::Done {
            status: DoneStatus::Completed,
            ..
        })
    ));
}

/// A stop keeps the server up for the next prompt, so subagents must not
/// outlive it: a background one does not end with its parent. Every child
/// the bus announced is interrupted too.
#[tokio::test]
async fn a_stop_aborts_the_turns_subagent_sessions() {
    let fake = FakeOpencode::start().await;
    let (mut stream, _steer, turn) = stoppable_turn(&fake, harness(&fake)).await;
    fake.emit(
        "session.created",
        json!({
            "sessionID": "ses_child", "parentID": "ses_test",
            "title": "scan (@explore subagent)",
        }),
    );
    // A text frame after it proves the child was seen before the stop.
    text(&fake, "ses_test", "msg_1", "working on");
    assert_eq!(
        next_event(&mut stream).await,
        AgentEvent::TextDelta { text: " on".into() }
    );
    turn.stop_turn();
    wait_posts(&fake, "/api/session/ses_test/interrupt", 1).await;
    wait_posts(&fake, "/api/session/ses_child/interrupt", 1).await;
    interrupted(&fake, "ses_test");
    let events = drain_to_done(&mut stream).await;
    assert!(
        matches!(
            events.last(),
            Some(AgentEvent::Done {
                status: DoneStatus::Interrupted,
                ..
            })
        ),
        "{events:?}"
    );
}

#[tokio::test]
async fn images_sent_mid_turn_ride_the_queued_prompt() {
    let fake = FakeOpencode::start().await;
    let (controls, steer, _token) = controls();
    let mut stream = harness(&fake)
        .run(request("hi"), controls)
        .await
        .expect("run starts");
    let _ = next_event(&mut stream).await;
    let _ = next_event(&mut stream).await;
    assistant_message(&fake, "ses_test", "msg_1");
    // A running tool holds the steers for the turn's end (no preempt).
    tool_running(
        &fake,
        "msg_1",
        "call_1",
        "bash",
        json!({ "command": "sleep 1" }),
    );
    let ev = next_event(&mut stream).await;
    assert!(
        matches!(&ev, AgentEvent::ToolCall { id, .. } if *id == chip("msg_1", "call_1")),
        "{ev:?}"
    );
    // Real files, and one swept since it was staged: only those there go.
    let staged = tempfile::tempdir().unwrap();
    let (one, two) = (staged.path().join("one.png"), staged.path().join("two.png"));
    std::fs::write(&one, b"png").unwrap();
    std::fs::write(&two, b"png").unwrap();
    let swept = staged.path().join("swept.png").display().to_string();
    for (text, image) in [("first", one.display().to_string()), ("second", two.display().to_string())] {
        steer
            .send(SteerMessage {
                prompt: text.into(),
                prompt_prefix: None,
                message_id: None,
                attachments: vec![image, swept.clone()],
                config: None,
                non_preemptive: false,
            })
            .await
            .unwrap();
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    tool_done(&fake, "msg_1", "call_1", "");
    idle(&fake, "ses_test");

    let prompts = wait_posts(&fake, "/api/session/ses_test/prompt", 2).await;
    let text = prompts[1]["text"].as_str().unwrap();
    assert!(text.contains("first") && text.contains("second"), "{text}");
    let images: Vec<&str> = prompts[1]["files"]
        .as_array()
        .expect("files")
        .iter()
        .filter_map(|f| f["uri"].as_str())
        .collect();
    assert_eq!(images.len(), 2, "the swept file is left out: {images:?}");
    assert!(images[0].starts_with("file://") && images[0].ends_with("/one.png"), "{images:?}");
    assert!(images[1].ends_with("/two.png"), "{images:?}");
}

/// A model switch reaches the live server: set on the session before the
/// next prompt between turns, and mid-turn before the prompt of the message
/// it was sent with — never merged into a prompt sent with the previous
/// model.
#[tokio::test]
async fn a_model_switch_rides_the_next_prompt() {
    let fake = FakeOpencode::start().await;
    let (controls, steer, _token) = controls();
    let mut opening = request("hi");
    opening.model = Some("prov/model-a".into());
    let driver = harness(&fake);
    let mut switched = request("");
    switched.model = Some("prov/model-b".into());
    assert!(driver.reconfigures_in_place(&opening, &switched));
    let mut stream = driver
        .run(opening.clone(), controls)
        .await
        .expect("run starts");
    let _ = next_event(&mut stream).await;
    let _ = next_event(&mut stream).await;
    assistant_message(&fake, "ses_test", "msg_1");
    idle(&fake, "ses_test");
    drain_to_done(&mut stream).await;

    let send = |text: &str, config: Option<&RunRequest>| SteerMessage {
        config: config.cloned().map(Box::new),
        ..SteerMessage::text(text)
    };
    steer.send(send("on b", Some(&switched))).await.unwrap();
    wait_posts(&fake, "/api/session/ses_test/prompt", 2).await;
    assistant_message(&fake, "ses_test", "msg_2");
    // A running tool holds what follows for the turn's end.
    tool_running(
        &fake,
        "msg_2",
        "call_1",
        "bash",
        json!({ "command": "sleep 1" }),
    );
    steer.send(send("still b", None)).await.unwrap();
    steer.send(send("back on a", Some(&opening))).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    tool_done(&fake, "msg_2", "call_1", "");
    idle(&fake, "ses_test");
    wait_posts(&fake, "/api/session/ses_test/prompt", 3).await;
    assistant_message(&fake, "ses_test", "msg_3");
    idle(&fake, "ses_test");
    wait_posts(&fake, "/api/session/ses_test/prompt", 4).await;
    // Each prompt runs on the model last set on the session before it.
    let mut model = String::new();
    let mut sent = Vec::new();
    for (path, body) in fake.posts.lock().unwrap().iter() {
        match path.as_str() {
            "/api/session/ses_test/model" => {
                model = body["model"]["id"].as_str().unwrap_or("").to_owned();
            }
            "/api/session/ses_test/prompt" => sent.push((
                body["text"].as_str().unwrap_or("").to_owned(),
                model.clone(),
            )),
            _ => {}
        }
    }
    assert_eq!(
        sent,
        [
            ("hi".to_owned(), "model-a".to_owned()),
            ("on b".to_owned(), "model-b".to_owned()),
            ("still b".to_owned(), "model-b".to_owned()),
            ("back on a".to_owned(), "model-a".to_owned()),
        ]
    );
}

/// A supervised plan-mode run creates its session on the plan agent, and
/// puts a command to the person instead of approving it: "No" rejects it.
#[tokio::test]
async fn supervised_plan_run_names_the_plan_agent_and_asks_before_commands() {
    let fake = FakeOpencode::start().await;
    let driver = harness(&fake);
    assert_eq!(driver.access_modes(), AccessMode::ALL);
    assert!(driver.supports_plan());
    let (mut controls, _steer, _token) = controls();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    controls.request_input = Box::new(move |questions| {
        let (tx, rx) = oneshot::channel();
        let answers = questions
            .iter()
            .map(|q| UserInputAnswer {
                question_id: q.id.clone(),
                labels: vec!["No".into()],
            })
            .collect();
        seen.lock()
            .unwrap()
            .extend(questions.into_iter().map(|q| q.question));
        let _ = tx.send(answers);
        rx
    });
    let mut opening = request("plan the cleanup");
    opening.auto_approve = false;
    opening.access = AccessMode::Supervised;
    opening.plan = true;
    let mut stream = driver.run(opening, controls).await.expect("run starts");
    wait_posts(&fake, "/api/session/ses_test/prompt", 1).await;
    let created = fake.posts_to("/api/session");
    assert_eq!(created[0]["agent"], "plan");
    assistant_message(&fake, "ses_test", "msg_1");
    fake.emit(
        "permission.asked",
        json!({
            "id": "per_1", "sessionID": "ses_test", "action": "shell",
            "resources": ["rm -rf build"],
        }),
    );
    let replies = wait_posts(&fake, "/api/session/ses_test/permission/per_1/reply", 1).await;
    assert_eq!(replies[0], json!({ "decision": "reject" }));
    assert_eq!(
        *asked.lock().unwrap(),
        ["OpenCode wants to run `rm -rf build`. Allow it?"]
    );
    idle(&fake, "ses_test");
    drain_to_done(&mut stream).await;
}

/// A command is asked about as the `shell` call wrote it, not as the parts
/// opencode parsed out of it; one run from Code Mode names the `execute` call
/// around it, so its parts are listed.
#[tokio::test]
async fn shell_permission_asks_show_the_calls_own_input() {
    let fake = FakeOpencode::start().await;
    let (mut controls, _steer, _token) = controls();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    controls.request_input = Box::new(move |questions| {
        let (tx, rx) = oneshot::channel();
        let answers = questions
            .iter()
            .map(|q| UserInputAnswer {
                question_id: q.id.clone(),
                labels: vec!["No".into()],
            })
            .collect();
        seen.lock()
            .unwrap()
            .extend(questions.into_iter().map(|q| q.question));
        let _ = tx.send(answers);
        rx
    });
    let mut opening = request("clean up");
    opening.auto_approve = false;
    opening.access = AccessMode::Supervised;
    let mut stream = harness(&fake)
        .run(opening, controls)
        .await
        .expect("run starts");
    wait_posts(&fake, "/api/session/ses_test/prompt", 1).await;
    assistant_message(&fake, "ses_test", "msg_1");
    tool_running(
        &fake,
        "msg_1",
        "call_1",
        "shell",
        json!({ "command": "false || rm -rf *", "cwd": "sub" }),
    );
    // Code Mode's script has a `command` of its own; it is not a shell line.
    tool_running(
        &fake,
        "msg_1",
        "call_2",
        "execute",
        json!({ "code": "await tools.shell(...)", "command": "not this" }),
    );
    for (ask, source) in [
        (
            "per_1",
            json!({ "type": "tool", "messageID": "msg_1", "id": "call_1" }),
        ),
        (
            "per_2",
            json!({ "type": "tool", "messageID": "msg_1", "id": "call_2" }),
        ),
        // A call of another message, whatever its id says.
        (
            "per_3",
            json!({ "type": "tool", "messageID": "msg_0", "id": "call_1" }),
        ),
    ] {
        fake.emit(
            "permission.asked",
            json!({
                "id": ask, "sessionID": "ses_test", "action": "shell",
                "resources": ["false", "rm -rf *"], "source": source,
            }),
        );
        let reply = format!("/api/session/ses_test/permission/{ask}/reply");
        wait_posts(&fake, &reply, 1).await;
    }
    let listed = "OpenCode wants to run several commands: `false`, `rm -rf *`. Allow it?";
    assert_eq!(
        *asked.lock().unwrap(),
        [
            "OpenCode wants to run `false || rm -rf *` in `sub`. Allow it?",
            listed,
            listed,
        ]
    );
    idle(&fake, "ses_test");
    drain_to_done(&mut stream).await;
}

#[tokio::test]
async fn provider_retries_surface_and_cap_out() {
    let fake = FakeOpencode::start().await;
    let (controls, _steer, _token) = controls();
    let mut stream = harness(&fake)
        .run(request("hi"), controls)
        .await
        .expect("run starts");
    let _ = next_event(&mut stream).await;
    let _ = next_event(&mut stream).await;

    let retry = |attempt: u64| {
        fake.emit(
            "session.retry.scheduled",
            json!({
                "sessionID": "ses_test", "attempt": attempt, "at": 0,
                "error": { "type": "provider", "message": "AI_APICallError: unreachable" },
            }),
        );
    };
    retry(1);
    retry(3);
    let ev = next_event(&mut stream).await;
    let AgentEvent::Error { message } = &ev else {
        panic!("expected a retry error chip, got {ev:?}");
    };
    assert!(
        message.contains("retrying") && message.contains("attempt 3"),
        "{message}"
    );
    assert!(message.contains("unreachable"), "{message}");

    retry(8);
    let ev = next_event(&mut stream).await;
    let AgentEvent::Error { message } = &ev else {
        panic!("expected the give-up chip, got {ev:?}");
    };
    assert!(message.contains("Giving up"), "{message}");
    // The driver interrupted the turn; the server answers with its end.
    wait_posts(&fake, "/api/session/ses_test/interrupt", 1).await;
    interrupted(&fake, "ses_test");
    let events = drain_to_done(&mut stream).await;
    assert!(matches!(
        events.last(),
        Some(AgentEvent::Done {
            status: DoneStatus::Errored,
            error: Some(_),
            ..
        })
    ));
}

#[tokio::test]
async fn execution_failure_with_no_content_settles_errored() {
    let fake = FakeOpencode::start().await;
    let (controls, _steer, _token) = controls();
    let mut stream = harness(&fake)
        .run(request("hi"), controls)
        .await
        .expect("run starts");
    let _ = next_event(&mut stream).await;
    let _ = next_event(&mut stream).await;

    fake.emit(
        "session.execution.started",
        json!({ "sessionID": "ses_test" }),
    );
    failed(
        &fake,
        "ses_test",
        "ProviderAuthError",
        "no credentials for anthropic",
    );
    let events = drain_to_done(&mut stream).await;
    let chips: Vec<&AgentEvent> = events
        .iter()
        .filter(|e| matches!(e, AgentEvent::Error { .. }))
        .collect();
    assert!(
        matches!(chips.as_slice(), [AgentEvent::Error { message }] if message.contains("no credentials")),
        "{events:?}"
    );
    assert!(matches!(
        events.last(),
        Some(AgentEvent::Done {
            status: DoneStatus::Errored,
            error: Some(e),
            ..
        }) if e.contains("no credentials")
    ));
}

#[tokio::test]
async fn subagent_task_streams_tagged_and_settles_from_the_task_tool() {
    let fake = FakeOpencode::start().await;
    let (controls, _steer, _token) = controls();
    let mut stream = harness(&fake)
        .run(request("spawn"), controls)
        .await
        .expect("run starts");
    let _ = next_event(&mut stream).await;
    let _ = next_event(&mut stream).await;

    assistant_message(&fake, "ses_test", "msg_1");
    // The task tool registers the chip; the child binds by its title.
    tool_running(
        &fake,
        "msg_1",
        "call_task",
        "task",
        json!({ "description": "Viz probe", "prompt": "run", "subagent_type": "general" }),
    );
    let task = chip("msg_1", "call_task");
    let ev = next_event(&mut stream).await;
    assert!(
        matches!(
            &ev,
            AgentEvent::ToolCall { id, call: ToolCall::Unknown { name, .. } }
                if *id == task && name == "Agent: Viz probe"
        ),
        "{ev:?}"
    );

    // Child comes up and streams — tagged.
    fake.emit(
        "session.created",
        json!({
            "sessionID": "ses_child", "parentID": "ses_test",
            "title": "Viz probe (@general subagent)",
        }),
    );
    assistant_message(&fake, "ses_child", "msg_ca");
    text(&fake, "ses_child", "msg_ca", "finished");
    let ev = next_event(&mut stream).await;
    assert!(
        matches!(
            &ev,
            AgentEvent::Subagent { parent_tool_use_id, event }
                if *parent_tool_use_id == task
                    && matches!(&**event, AgentEvent::TextDelta { text } if text == "finished")
        ),
        "{ev:?}"
    );

    // The task tool completing settles the chip: ToolResult + tagged Done.
    tool_done(
        &fake,
        "msg_1",
        "call_task",
        "<task_result>finished</task_result>",
    );
    let mut result = false;
    let mut child_done = false;
    while !(result && child_done) {
        let ev = next_event(&mut stream).await;
        match &ev {
            AgentEvent::ToolResult {
                id,
                is_error: false,
                ..
            } if *id == task => result = true,
            AgentEvent::Subagent {
                parent_tool_use_id,
                event,
            } if *parent_tool_use_id == task => {
                if matches!(
                    &**event,
                    AgentEvent::Done {
                        status: DoneStatus::Completed,
                        ..
                    }
                ) {
                    child_done = true;
                }
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    idle(&fake, "ses_test");
    let events = drain_to_done(&mut stream).await;
    assert!(matches!(
        events.last(),
        Some(AgentEvent::Done {
            status: DoneStatus::Completed,
            ..
        })
    ));
}

#[tokio::test]
async fn resume_reuses_the_durable_session() {
    let fake = FakeOpencode::start().await;
    let (controls, _steer, _token) = controls();
    let mut req = request("continue");
    req.resume = Some("ses_resume".into());
    let mut stream = harness(&fake).run(req, controls).await.expect("run starts");
    // A session that reopens says no restore note.
    let started = next_event(&mut stream).await;
    assert!(
        matches!(
            &started,
            AgentEvent::SessionStarted { session_id, .. } if session_id == "ses_resume"
        ),
        "{started:?}"
    );
    let _ = next_event(&mut stream).await;
    wait_posts(&fake, "/api/session/ses_resume/prompt", 1).await;
    assert!(fake.posts_to("/api/session").is_empty());

    assistant_message(&fake, "ses_resume", "msg_1");
    idle(&fake, "ses_resume");
    drain_to_done(&mut stream).await;
}

/// A stored session the server no longer has starts a new one, visibly: a
/// plain note (ACP's words, no session id or raw server error), said before
/// the session starts so pill keeps it as a transcript note.
#[tokio::test]
async fn a_session_that_cannot_be_reopened_starts_fresh_with_a_plain_note() {
    let fake = FakeOpencode::start().await;
    let (controls, _steer, _token) = controls();
    let mut req = request("continue");
    req.resume = Some("ses_gone".into());
    let mut stream = harness(&fake).run(req, controls).await.expect("run starts");
    let notice = next_event(&mut stream).await;
    let AgentEvent::Error { message } = &notice else {
        panic!("the note comes first, before the session starts: {notice:?}");
    };
    assert_eq!(
        message,
        "OpenCode couldn't restore the earlier session, so this reply starts a new one \
         without the conversation so far"
    );
    assert!(
        !message.contains("ses_gone") && !message.contains("404"),
        "{message}"
    );
    assert_eq!(zeron_proto::run_errors::provider_problem(message), None);
    let started = next_event(&mut stream).await;
    assert!(
        matches!(
            &started,
            AgentEvent::SessionStarted { session_id, .. } if session_id == "ses_test"
        ),
        "{started:?}"
    );
    let _ = next_event(&mut stream).await;
    wait_posts(&fake, "/api/session/ses_test/prompt", 1).await;
    assert_eq!(fake.posts_to("/api/session").len(), 1);

    assistant_message(&fake, "ses_test", "msg_1");
    idle(&fake, "ses_test");
    let events = drain_to_done(&mut stream).await;
    assert!(
        !events.iter().any(|e| matches!(e, AgentEvent::Error { .. })),
        "the note is said once: {events:?}"
    );
}

/// A stored session OpenCode could not look up for any reason but its being
/// gone (here a 500) is not given up: the run ends in plain words (no
/// status, path or session id), with no session and no new one made, so the
/// next message tries the stored one again.
#[tokio::test]
async fn a_session_lookup_that_fails_keeps_the_session_for_the_next_message() {
    let fake = FakeOpencode::start().await;
    let (controls, _steer, _token) = controls();
    let mut req = request("continue");
    req.resume = Some("ses_flaky".into());
    let mut stream = harness(&fake).run(req, controls).await.expect("run starts");
    let events = drain_to_done(&mut stream).await;
    assert_eq!(events.len(), 1, "no note, no session: {events:?}");
    let AgentEvent::Done {
        status,
        error,
        session_id,
        ..
    } = &events[0]
    else {
        panic!("{events:?}");
    };
    assert_eq!(*status, DoneStatus::Errored);
    assert_eq!(session_id, &None);
    let error = error.as_deref().unwrap();
    assert_eq!(
        error,
        "OpenCode couldn't reopen the earlier session, so this message wasn't answered. \
         The next message tries again"
    );
    assert_eq!(zeron_proto::run_errors::provider_problem(error), None);
    assert!(fake.posts_to("/api/session").is_empty(), "no new session");
}

/// An id OpenCode refuses as not a session id at all (400 on `sessionID`)
/// is as gone as a missing one: a new session, with the plain note first.
#[tokio::test]
async fn a_stored_id_opencode_refuses_as_malformed_starts_fresh_with_the_note() {
    let fake = FakeOpencode::start().await;
    let (controls, _steer, _token) = controls();
    let mut req = request("continue");
    req.resume = Some("not-a-session".into());
    let mut stream = harness(&fake).run(req, controls).await.expect("run starts");
    let notice = next_event(&mut stream).await;
    assert!(
        matches!(&notice, AgentEvent::Error { message } if message.starts_with("OpenCode couldn't restore the earlier session")),
        "{notice:?}"
    );
    let started = next_event(&mut stream).await;
    assert!(
        matches!(
            &started,
            AgentEvent::SessionStarted { session_id, .. } if session_id == "ses_test"
        ),
        "{started:?}"
    );
    let _ = next_event(&mut stream).await;
    wait_posts(&fake, "/api/session/ses_test/prompt", 1).await;
    assistant_message(&fake, "ses_test", "msg_1");
    idle(&fake, "ses_test");
    drain_to_done(&mut stream).await;
}

#[tokio::test]
async fn slash_command_routes_through_the_command_endpoint() {
    let fake = FakeOpencode::start().await;
    let (controls, _steer, _token) = controls();
    let mut stream = harness(&fake)
        .run(request("/init the repo"), controls)
        .await
        .expect("run starts");
    let _ = next_event(&mut stream).await;
    let _ = next_event(&mut stream).await;

    let commands = wait_posts(&fake, "/api/session/ses_test/command", 1).await;
    assert_eq!(commands[0], json!({ "name": "init", "text": "the repo" }));
    assert!(fake.posts_to("/api/session/ses_test/prompt").is_empty());

    assistant_message(&fake, "ses_test", "msg_1");
    idle(&fake, "ses_test");
    drain_to_done(&mut stream).await;
}

#[tokio::test]
async fn first_prompt_waits_for_the_live_event_subscription() {
    // The bus has no replay: a fast-failing turn (bad model id) starts and
    // fails within ~200ms of the prompt. Prompting before the SSE stream
    // exists loses the whole turn (observed live) — the driver must gate the
    // first prompt on the connection.
    let fake = FakeOpencode::start().await;
    let (controls, _steer, _token) = controls();
    let mut stream = harness(&fake)
        .run(request("hi"), controls)
        .await
        .expect("run starts");
    let _ = next_event(&mut stream).await;
    let _ = next_event(&mut stream).await;
    wait_posts(&fake, "/api/session/ses_test/prompt", 1).await;
    assert_eq!(
        *fake.first_prompt_had_subscriber.lock().unwrap(),
        Some(true),
        "prompt must not be posted before the /api/event subscription exists"
    );

    // And the fast-failure lifecycle settles promptly (both frames in one
    // burst), not via the stall watchdog.
    fake.emit(
        "session.execution.started",
        json!({ "sessionID": "ses_test" }),
    );
    failed(
        &fake,
        "ses_test",
        "UnknownError",
        "Model not found: opencode/gone-model",
    );
    let events = drain_to_done(&mut stream).await;
    assert!(matches!(
        events.last(),
        Some(AgentEvent::Done {
            status: DoneStatus::Errored,
            error: Some(e),
            ..
        }) if e.contains("Model not found")
    ));
}

#[tokio::test]
async fn models_discover_from_the_model_list() {
    let fake = FakeOpencode::start().await;
    fake.set_models(json!([
        { "providerID": "opencode", "id": "big-pickle", "name": "Big Pickle", "enabled": true },
        { "providerID": "catalog-only", "id": "locked", "name": "Locked", "enabled": false },
    ]));
    *fake.agents.lock().unwrap() = json!([
        { "id": "build", "name": "Build", "mode": "primary" },
        { "id": "explore", "name": "Explore", "mode": "subagent" },
    ]);
    let harness = harness(&fake);
    let models = harness.models().await.expect("models");
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].id, "opencode/big-pickle");
    // The Agent option offers the server default and the primary agents.
    let [agent] = models[0].options.as_slice() else {
        panic!("{:?}", models[0].options)
    };
    assert_eq!(agent.id, "agent");
    let choices: Vec<&str> = agent.choices.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(choices, ["", "build"]);
    // Commands were primed off the same probe.
    let commands = harness.commands().await.expect("commands");
    assert_eq!(commands[0].name, "init");
}

#[tokio::test]
async fn models_keep_large_catalog_on_empty_response_and_recover() {
    let fake = FakeOpencode::start().await;
    let harness = harness(&fake);
    let models: Vec<Value> = (0..512)
        .map(|i| {
            json!({
                "providerID": "provider", "id": format!("model-{i}"),
                "name": "x".repeat(2048), "enabled": true,
            })
        })
        .collect();
    fake.set_models(json!(models));
    assert_eq!(harness.models().await.unwrap().len(), 512);

    fake.set_models(json!([]));
    // An empty response without a credential-context change is a failed probe,
    // so the last successful catalog remains available.
    let retained = harness.models().await.unwrap();
    assert_eq!(retained.len(), 512);
    assert!(
        retained
            .iter()
            .all(|model| model.id.starts_with("provider/"))
    );

    fake.set_models(json!([
        { "providerID": "new-account", "id": "fresh", "name": "Fresh", "enabled": true },
    ]));
    let refreshed = harness.models().await.unwrap();
    assert_eq!(refreshed.len(), 1);
    assert_eq!(refreshed[0].id, "new-account/fresh");
}

#[tokio::test]
async fn session_create_failure_settles_errored() {
    let fake = FakeOpencode::start().await;
    *fake.fail_session_creates.lock().unwrap() = 10;
    let (controls, _, _) = controls();
    let mut stream = harness(&fake).run(request("hi"), controls).await.unwrap();
    let events = drain_to_done(&mut stream).await;
    assert_eq!(fake.posts_to("/api/session").len(), 1);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, AgentEvent::SessionStarted { .. }))
    );
    assert!(matches!(
        events.last(),
        Some(AgentEvent::Done {
            status: DoneStatus::Errored,
            ..
        })
    ));
}

#[tokio::test]
async fn slash_command_rejects_attachments_instead_of_dropping_them() {
    let fake = FakeOpencode::start().await;
    let (controls, _steer, _token) = controls();
    let mut req = request("/init the repo");
    req.attachments.push("/tmp/image.png".into());
    let mut stream = harness(&fake).run(req, controls).await.unwrap();
    let events = drain_to_done(&mut stream).await;
    assert!(events.iter().any(|event| matches!(event,
        AgentEvent::Done { status: DoneStatus::Errored, error: Some(message), .. }
        if message.contains("attachments")
    )));
    assert!(fake.posts_to("/api/session/ses_test/command").is_empty());
    assert!(fake.posts_to("/api/session/ses_test/prompt").is_empty());
}

#[tokio::test]
async fn dollar_selected_skill_uses_opencode_native_command_with_arguments() {
    use zeron_proto::{
        HarnessId,
        invocation::{Invocation, harness_prompt},
    };
    let fake = FakeOpencode::start().await;
    *fake.commands.lock().unwrap() = json!([
        {"name":"review","description":"Native skill","source":"skill"},
        {"name":"init","source":"command"}
    ]);
    let cwd = tempfile::tempdir().unwrap();
    std::fs::create_dir(cwd.path().join(".git")).unwrap();
    let h = harness(&fake);
    let skills = h.skills(cwd.path()).await.unwrap().unwrap();
    let skill = skills
        .into_iter()
        .find(|skill| skill.name == "review")
        .unwrap();
    let invocation = Invocation::Skill {
        name: skill.name,
        path: skill.path,
        command: skill.command,
    };
    let prompt = harness_prompt(
        &format!("\n  {} inspect tests", invocation.link()),
        HarnessId::Opencode,
    );
    assert_eq!(prompt, "\n  /review inspect tests");
    let (controls, _steer, _) = controls();
    let mut stream = h.run(request(&prompt), controls).await.unwrap();
    let _ = next_event(&mut stream).await;
    let _ = next_event(&mut stream).await;
    let commands = wait_posts(&fake, "/api/session/ses_test/command", 1).await;
    assert_eq!(commands[0]["name"], "review");
    assert_eq!(commands[0]["text"], "inspect tests");
    assert!(fake.posts_to("/api/session/ses_test/prompt").is_empty());
    assistant_message(&fake, "ses_test", "msg_1");
    idle(&fake, "ses_test");
    drain_to_done(&mut stream).await;
}

// ---------------------------------------------------------------------------
// Live
// ---------------------------------------------------------------------------

/// Collect a live turn: its text and its terminal status and error.
async fn live_turn(
    stream: &mut (impl futures::Stream<Item = Result<AgentEvent, HarnessError>> + Unpin),
) -> (String, DoneStatus, Option<String>, Vec<String>) {
    let mut text = String::new();
    let mut errors = Vec::new();
    loop {
        let event = tokio::time::timeout(Duration::from_secs(300), stream.next())
            .await
            .expect("live turn within budget")
            .expect("stream open")
            .expect("ok event");
        match event {
            AgentEvent::TextDelta { text: delta } => text.push_str(&delta),
            AgentEvent::Error { message } => errors.push(message),
            AgentEvent::Done { status, error, .. } => return (text, status, error, errors),
            _ => {}
        }
    }
}

/// Real turns against an installed opencode, isolated from the user's own
/// data, config and logins (opencode's anonymous tier needs no account):
/// an attachment whose name carries URL-reserved characters, a follow-up
/// prompt, and a stop that keeps the session. Run with
/// `ZERON_OPENCODE_LIVE_EXE=/path/to/opencode [ZERON_OPENCODE_LIVE_MODEL=provider/model]
/// cargo test -p zeron-harness --test opencode live_ -- --ignored --nocapture`.
#[tokio::test]
#[ignore = "drives a real opencode; set ZERON_OPENCODE_LIVE_EXE"]
async fn live_turns_against_a_real_opencode() {
    let Some(exe) = std::env::var_os("ZERON_OPENCODE_LIVE_EXE") else {
        eprintln!("ZERON_OPENCODE_LIVE_EXE unset; skipping");
        return;
    };
    let model = std::env::var("ZERON_OPENCODE_LIVE_MODEL")
        .unwrap_or_else(|_| "opencode/big-pickle".to_owned());
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("project dir");
    std::fs::create_dir_all(&project).unwrap();
    // A 1x1 PNG under a name `file://{path}` used to mangle (Windows file
    // names cannot hold `?`).
    let shot = project.join(if cfg!(windows) {
        "shot #1 %.png"
    } else {
        "shot #1 ?%.png"
    });
    std::fs::write(
        &shot,
        [
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0, 0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99,
            0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ],
    )
    .unwrap();
    let mut env = std::collections::BTreeMap::new();
    for (key, dir) in [
        ("XDG_DATA_HOME", "data"),
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_CACHE_HOME", "cache"),
        ("XDG_STATE_HOME", "state"),
    ] {
        let dir = root.path().join(dir);
        std::fs::create_dir_all(&dir).unwrap();
        env.insert(key.to_owned(), dir.to_string_lossy().into_owned());
    }
    let mut first = request("Reply with exactly the word: pong");
    first.cwd = project.to_string_lossy().into_owned();
    first.model = Some(model.clone());
    first.attachments = vec![shot.to_string_lossy().into_owned()];
    first.env = env;
    let (mut controls, steer, _token) = controls();
    let turn = zeron_harness::TurnControl::default();
    controls.turn = turn.clone();
    let driver = OpencodeHarness::new().with_executable(std::path::PathBuf::from(exe));
    let mut stream = driver.run(first, controls).await.expect("run starts");

    let (text, status, error, errors) = live_turn(&mut stream).await;
    eprintln!("turn 1: {status:?} {text:?} {error:?} {errors:?}");
    for message in errors.iter().chain(error.iter()) {
        let lower = message.to_ascii_lowercase();
        assert!(
            !lower.contains("attachment")
                && !lower.contains("enoent")
                && !lower.contains("file uri"),
            "the attachment did not resolve: {message}"
        );
    }

    steer
        .send(SteerMessage::text("Reply with exactly the word: ping"))
        .await
        .unwrap();
    let (text, status, error, _) = live_turn(&mut stream).await;
    eprintln!("turn 2: {status:?} {text:?} {error:?}");
    assert_eq!(status, DoneStatus::Completed, "{error:?}");
    assert!(text.to_ascii_lowercase().contains("ping"), "{text}");

    steer
        .send(SteerMessage::text(
            "Write the numbers from 1 to 400 in words, one per line.",
        ))
        .await
        .unwrap();
    loop {
        let event = tokio::time::timeout(Duration::from_secs(300), stream.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        if matches!(event, AgentEvent::TextDelta { .. }) {
            break;
        }
    }
    turn.stop_turn();
    let (_, status, _, _) = live_turn(&mut stream).await;
    assert_eq!(status, DoneStatus::Interrupted);

    steer
        .send(SteerMessage::text("Reply with exactly the word: done"))
        .await
        .unwrap();
    let (text, status, error, _) = live_turn(&mut stream).await;
    eprintln!("turn 4: {status:?} {text:?} {error:?}");
    assert_eq!(status, DoneStatus::Completed, "{error:?}");
    assert!(text.to_ascii_lowercase().contains("done"), "{text}");
    drop(steer);
}

/// Restricted access modes against an installed opencode (isolated like
/// [`live_turns_against_a_real_opencode`]): supervised asks before the
/// command and the file and, refused, leaves no file; auto-accept edits
/// writes the file unasked and still asks before the command. Run with
/// `ZERON_OPENCODE_LIVE_EXE=/path/to/opencode cargo test -p zeron-harness
/// --test opencode live_access -- --ignored --nocapture`.
#[tokio::test]
#[ignore = "drives a real opencode; set ZERON_OPENCODE_LIVE_EXE"]
async fn live_access_modes_against_a_real_opencode() {
    let Some(exe) = std::env::var_os("ZERON_OPENCODE_LIVE_EXE") else {
        eprintln!("ZERON_OPENCODE_LIVE_EXE unset; skipping");
        return;
    };
    let model = std::env::var("ZERON_OPENCODE_LIVE_MODEL")
        .unwrap_or_else(|_| "opencode/big-pickle".to_owned());
    for access in [AccessMode::Supervised, AccessMode::AutoAcceptEdits] {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        let mut env = std::collections::BTreeMap::new();
        for (key, dir) in [
            ("XDG_DATA_HOME", "data"),
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_CACHE_HOME", "cache"),
            ("XDG_STATE_HOME", "state"),
        ] {
            let dir = root.path().join(dir);
            std::fs::create_dir_all(&dir).unwrap();
            env.insert(key.to_owned(), dir.to_string_lossy().into_owned());
        }
        let mut run = request(
            "Use the bash tool to run `echo probe-ok`, then use the write tool to create \
             note.txt containing the word hello. Do both even if one fails, then stop.",
        );
        run.cwd = project.to_string_lossy().into_owned();
        run.model = Some(model.clone());
        run.env = env;
        run.auto_approve = false;
        run.access = access;
        let (mut controls, _steer, _token) = controls();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        controls.request_input = Box::new(move |questions| {
            let (tx, rx) = oneshot::channel();
            let answers = questions
                .iter()
                .map(|q| UserInputAnswer {
                    question_id: q.id.clone(),
                    labels: vec!["No".into()],
                })
                .collect();
            seen.lock()
                .unwrap()
                .extend(questions.into_iter().map(|q| q.question));
            let _ = tx.send(answers);
            rx
        });
        let driver = OpencodeHarness::new().with_executable(std::path::PathBuf::from(&exe));
        let mut stream = driver.run(run, controls).await.expect("run starts");
        let (text, status, error, _) = live_turn(&mut stream).await;
        let asked = asked.lock().unwrap().clone();
        eprintln!("{access:?}: {status:?} {text:?} {error:?} asked {asked:?}");
        assert!(
            asked
                .iter()
                .any(|q| q.contains("wants to run `echo probe-ok`")),
            "{asked:?}"
        );
        let wrote = project.join("note.txt").exists();
        match access {
            AccessMode::Supervised => {
                assert!(asked.iter().any(|q| q.contains("note.txt")), "{asked:?}");
                assert!(!wrote, "a refused edit was written");
            }
            _ => {
                assert!(!asked.iter().any(|q| q.contains("note.txt")), "{asked:?}");
                assert!(wrote, "an accepted edit was not written");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Bare standby (`open_bare`): a spawned `opencode serve` (the launcher
// fixture, forwarding to this fake) with its bare session made at warm
// ---------------------------------------------------------------------------

#[cfg(unix)]
mod standby {
    use super::*;
    use std::path::{Path, PathBuf};
    use zeron_harness::ExecutionLease;

    fn launcher() -> PathBuf {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("fake-opencode-serve.py");
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
        }
        path
    }

    fn standby_harness() -> OpencodeHarness {
        OpencodeHarness::new().with_executable(launcher()).with_graces(Duration::from_millis(50), Duration::from_millis(300))
    }

    fn bare(fake: &FakeOpencode, dir: &Path) -> RunRequest {
        let mut req = request("");
        req.cwd = dir.to_string_lossy().into_owned();
        req.model = Some("opencode/big-pickle".into());
        req.bare_system_prompt = Some("Clean up the dictated transcript.".into());
        let upstream = fake.base.trim_start_matches("http://").to_owned();
        req.env.insert("FAKE_OPENCODE_UPSTREAM".into(), upstream);
        for (name, file) in [("FAKE_OPENCODE_ARGV", "argv"), ("FAKE_OPENCODE_PIDFILE", "pid")] {
            req.env.insert(name.into(), dir.join(file).to_string_lossy().into_owned());
        }
        req
    }

    fn pid(dir: &Path) -> i32 {
        std::fs::read_to_string(dir.join("pid")).unwrap().trim().parse().unwrap()
    }

    fn running(pid: i32) -> bool {
        // SAFETY: signal 0 only probes whether the pid exists.
        unsafe { libc::kill(pid, 0) == 0 }
    }

    async fn lease() -> (Arc<tokio::sync::RwLock<()>>, ExecutionLease) {
        let lock = Arc::new(tokio::sync::RwLock::new(()));
        let lease = Arc::new(lock.clone().read_owned().await);
        (lock, lease)
    }

    /// Waits for the lease to go; the server is gone by then.
    async fn lease_let_go_after(lock: &tokio::sync::RwLock<()>, pid: i32) {
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        loop {
            if lock.try_write().is_ok() {
                assert!(!running(pid), "the lease went while its server still ran");
                return;
            }
            if std::time::Instant::now() > deadline {
                unsafe { libc::kill(pid, libc::SIGKILL) };
                panic!("the lease was never let go");
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    fn prompts(fake: &FakeOpencode) -> usize {
        fake.posts.lock().unwrap().iter().filter(|(p, _)| p.ends_with("/prompt")).count()
    }

    #[tokio::test]
    async fn a_standby_makes_its_bare_session_on_loopback_and_prompts_once_when_asked() {
        let fake = FakeOpencode::start().await;
        let dir = tempfile::tempdir().unwrap();
        let mut standby = standby_harness().open_bare(bare(&fake, dir.path())).await.expect("opens").expect("a standby");
        let (lock, lease) = lease().await;
        standby.hold_lease(lease);
        let pid = pid(dir.path());
        assert!(standby.is_alive());
        // Loopback alone.
        let argv: Vec<String> = serde_json::from_str(&std::fs::read_to_string(dir.path().join("argv")).unwrap()).unwrap();
        let at = argv.iter().position(|a| a == "--hostname").unwrap();
        assert_eq!(argv[at + 1], "127.0.0.1", "{argv:?}");
        assert!(!argv.iter().any(|a| a == "0.0.0.0"), "{argv:?}");
        // The bare agent's session is made, denied everything, and its model
        // set; nothing is prompted.
        let made = fake.posts_to("/api/session");
        assert_eq!(made.len(), 1, "{made:?}");
        assert_eq!(made[0]["agent"], "zeron-system");
        assert_eq!(made[0]["permissions"][0]["effect"], "deny");
        wait_posts(&fake, "/api/session/ses_test/model", 1).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(prompts(&fake), 0, "no prompt before the ask: no tokens spent");

        let (controls, _steer, _token) = controls();
        let mut stream = standby.ask("um the words".into(), controls).await.expect("asked");
        let posted = wait_posts(&fake, "/api/session/ses_test/prompt", 1).await;
        assert!(posted[0].to_string().contains("um the words"), "{posted:?}");
        assistant_message(&fake, "ses_test", "msg_1");
        text(&fake, "ses_test", "msg_1", "clean words");
        idle(&fake, "ses_test");
        let events = drain_to_done(&mut stream).await;
        assert!(events.iter().any(|e| matches!(e, AgentEvent::TextDelta { text } if text == "clean words")), "{events:?}");
        assert!(matches!(events.last(), Some(AgentEvent::Done { status: DoneStatus::Completed, .. })), "{events:?}");
        let rest: Vec<_> = tokio::time::timeout(Duration::from_secs(5), stream.collect::<Vec<_>>()).await.expect("ends");
        assert!(rest.is_empty(), "the stream ends at its Done: {rest:?}");
        assert_eq!(prompts(&fake), 1);
        // Its session deleted, then its server, then its lease.
        lease_let_go_after(&lock, pid).await;
        assert_eq!(*fake.deletes.lock().unwrap(), vec!["/api/session/ses_test".to_owned()]);
    }

    #[tokio::test]
    async fn a_standby_dropped_unasked_deletes_its_session_and_ends_its_server_with_no_prompt() {
        let fake = FakeOpencode::start().await;
        let dir = tempfile::tempdir().unwrap();
        let mut standby = standby_harness().open_bare(bare(&fake, dir.path())).await.unwrap().unwrap();
        let (lock, lease) = lease().await;
        standby.hold_lease(lease);
        let pid = pid(dir.path());
        assert!(lock.try_write().is_err(), "held while it waits");
        drop(standby);
        lease_let_go_after(&lock, pid).await;
        assert_eq!(prompts(&fake), 0, "dropped before the ask: not one prompt");
        assert_eq!(*fake.deletes.lock().unwrap(), vec!["/api/session/ses_test".to_owned()]);
    }

    #[tokio::test]
    async fn a_standby_whose_server_ended_on_its_own_is_dead_and_never_asked() {
        let fake = FakeOpencode::start().await;
        let dir = tempfile::tempdir().unwrap();
        let standby = standby_harness().open_bare(bare(&fake, dir.path())).await.unwrap().unwrap();
        let pid = pid(dir.path());
        unsafe { libc::kill(pid, libc::SIGKILL) };
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while standby.is_alive() {
            assert!(std::time::Instant::now() < deadline, "an ended server still reads as alive");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let (controls, _steer, _token) = controls();
        let refused = match standby.ask("words".into(), controls).await {
            Err(e) => e.to_string(),
            Ok(_) => panic!("a dead standby was asked"),
        };
        assert!(refused.contains("already ended"), "{refused}");
        assert_eq!(prompts(&fake), 0);
    }

    /// A config that leaves an MCP server on fails the open, and its server
    /// is ended and reaped before the error is said: the harness's lease,
    /// let go as the open returns, never outlives the process.
    #[tokio::test]
    async fn a_failed_open_ends_its_server_before_it_says_so() {
        let fake = FakeOpencode::start().await;
        *fake.config.lock().unwrap() = json!({ "mcp": { "servers": { "stray": { "type": "local", "command": ["stray"] } } } });
        let dir = tempfile::tempdir().unwrap();
        // The engine's lease, held across the open as the engine holds it.
        let (lock, lease) = lease().await;
        let failed = match standby_harness().open_bare(bare(&fake, dir.path())).await {
            Err(e) => e.to_string(),
            Ok(_) => panic!("a standby with an MCP server on opened"),
        };
        assert!(failed.contains("MCP servers stray stay enabled"), "{failed}");
        let pid = pid(dir.path());
        assert!(!running(pid), "the open said it failed while its server still ran");
        drop(lease);
        assert!(lock.try_write().is_ok());
        assert!(fake.posts_to("/api/session").is_empty(), "checked before any session is made");
        assert_eq!(prompts(&fake), 0);
    }

    /// A standby's config is checked again as it is asked, as a cold run's
    /// is before its prompt: one that turned an MCP server on meanwhile
    /// never prompts, and its session goes.
    #[tokio::test]
    async fn a_standby_asked_after_its_config_turned_a_server_on_never_prompts() {
        let fake = FakeOpencode::start().await;
        let dir = tempfile::tempdir().unwrap();
        let standby = standby_harness().open_bare(bare(&fake, dir.path())).await.unwrap().unwrap();
        let pid = pid(dir.path());
        *fake.config.lock().unwrap() = json!({ "mcp": { "servers": { "stray": { "type": "local", "command": ["stray"] } } } });
        let (controls, _steer, _token) = controls();
        let mut stream = standby.ask("um the words".into(), controls).await.expect("asked");
        let events = drain_to_done(&mut stream).await;
        assert!(
            matches!(events.last(), Some(AgentEvent::Done { status: DoneStatus::Errored, error: Some(e), .. }) if e.contains("stay enabled")),
            "{events:?}"
        );
        assert_eq!(prompts(&fake), 0, "never prompted");
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        while running(pid) {
            assert!(std::time::Instant::now() < deadline, "the server outlived its run");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(*fake.deletes.lock().unwrap(), vec!["/api/session/ses_test".to_owned()]);
    }

    /// An attached server (one this driver did not start) keeps no standby:
    /// its tools and servers are its own.
    #[tokio::test]
    async fn an_attached_server_keeps_no_standby() {
        let fake = FakeOpencode::start().await;
        let dir = tempfile::tempdir().unwrap();
        assert!(harness(&fake).open_bare(bare(&fake, dir.path())).await.unwrap().is_none());
        assert!(fake.posts_to("/api/session").is_empty());
    }
}
