//! `pill-node sandbox-server` as a process, dialled by a stand-in hub.
//!
//! Each test starts the sandbox server in a folder of its own, on a port of
//! its own, with a secret, and plays the hub: it dials `/ws` with (or
//! without) the secret, reads the node's hello, welcomes it, and answers
//! the gateway tunnel's requests itself, as the hub's forwarder would.
//!
//! Run with `cargo test -p pill-node --test sandbox_server`.

mod common;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::{Scratch, free_port, now_ms};
use futures::{SinkExt, StreamExt};
use pill_proto::sandbox_tunnel::{GatewayHttpChunk, GatewayHttpEnd, GatewayHttpHead, GatewayHttpReq, b64_decode, b64_encode};
use pill_proto::wire::{
    Ack, Applied, AskBefore, AttachmentPiece, CreateThread, EntryFrame, GrantFile, GrantWrite, HarnessGrant, HarnessSettings, Hello, HubFrame, JobOutKind, NodeFrame, RunJob, Settings, SettingsFile, StagedAttachment, ThreadOrder, TurnAuth, TurnMark, TurnOutcome, WIRE_VERSION, Welcome,
};
use pill_proto::{IdGen, JobId, ThreadId};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

const SECRET: &str = "s3cr3t-for-the-sandbox-test-0123456789abcdef";
const SOON: Duration = Duration::from_secs(60);
const STAND_IN: &str = "mock";

// --- the sandbox server, as a process ----------------------------------------

struct Sandbox {
    child: Option<Child>,
    port: u16,
    data: PathBuf,
    log: PathBuf,
}

impl Sandbox {
    /// Start it with the secret in `PILL_SANDBOX_SECRET` and wait until it
    /// answers `/healthz`.
    async fn start(scratch: &Scratch, env: &[(&str, &str)]) -> Sandbox {
        let mut sandbox = Self::spawn(scratch, &[], &[&[("PILL_SANDBOX_SECRET", SECRET)], env].concat());
        sandbox.wait_up().await;
        sandbox
    }

    fn spawn(scratch: &Scratch, args: &[&str], env: &[(&str, &str)]) -> Sandbox {
        let port = free_port();
        let data = scratch.dir.join("node");
        let home = scratch.dir.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let log = scratch.dir.join("node.log");
        let out = std::fs::OpenOptions::new().create(true).append(true).open(&log).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_pill-node"));
        for (name, _) in std::env::vars() {
            if name.starts_with("ZERON_") || name.starts_with("PILL_") {
                command.env_remove(name);
            }
        }
        command
            .arg("sandbox-server")
            .arg("--listen")
            .arg(format!("127.0.0.1:{port}"))
            .args(args)
            .env("PILL_NODE_DATA", &data)
            .env("HOME", &home)
            .env("PILL_ENGINE_PORT", free_port().to_string())
            .env("PILL_HEARTBEAT_MS", "500")
            .envs(env.iter().copied())
            .stdin(Stdio::null())
            .stdout(out.try_clone().unwrap())
            .stderr(out);
        let child = command.spawn().expect("the sandbox server starts");
        Sandbox { child: Some(child), port, data, log }
    }

    async fn wait_up(&mut self) {
        let deadline = Instant::now() + SOON;
        while Instant::now() < deadline {
            if let Ok(Some(status)) = self.child.as_mut().unwrap().try_wait() {
                panic!("the sandbox server exited with {status}:\n{}", self.log());
            }
            if get(self.port, "/healthz").await.is_some() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("the sandbox server never answered /healthz:\n{}", self.log());
    }

    fn pid(&self) -> u32 {
        self.child.as_ref().map(Child::id).unwrap_or(0)
    }

    fn log(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// Wait for it to exit by itself: its exit code, or `None`.
    fn exited(&mut self, limit: Duration) -> Option<i32> {
        let deadline = Instant::now() + limit;
        loop {
            match self.child.as_mut()?.try_wait() {
                Ok(Some(status)) => {
                    self.child = None;
                    return Some(status.code().unwrap_or(-1));
                }
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
                _ => return None,
            }
        }
    }

    /// The loopback gateway address it gives every run.
    fn gateway(&self) -> String {
        let db = rusqlite::Connection::open(self.data.join("node.sqlite3")).unwrap();
        db.query_row("SELECT value FROM meta WHERE key = 'gateway_tunnel_at'", [], |row| row.get(0)).expect("the sandbox server notes its gateway tunnel")
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if std::thread::panicking() {
            eprintln!("--- the sandbox server's log ---\n{}", self.log());
        }
    }
}

fn http() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

/// `GET` a path of the sandbox server: its status and body.
async fn get(port: u16, path: &str) -> Option<(u16, String)> {
    let response = http().get(format!("http://127.0.0.1:{port}{path}")).timeout(Duration::from_secs(2)).send().await.ok()?;
    let status = response.status().as_u16();
    Some((status, response.text().await.ok()?))
}

// --- the stand-in hub ----------------------------------------------------------

/// How the stand-in hub proves it holds the secret.
enum Auth<'a> {
    None,
    Bearer(&'a str),
    Header(&'a str),
}

/// One hub connection: what the node sends arrives in `frames`, in order;
/// what the test sends goes out through `out`.
struct HubConn {
    out: mpsc::UnboundedSender<Message>,
    frames: mpsc::UnboundedReceiver<NodeFrame>,
    /// Said once the node closed the connection or it dropped.
    closed: tokio::sync::watch::Receiver<Option<String>>,
}

#[allow(clippy::result_large_err)] // tungstenite's own error, matched on to see a refusal's status.
async fn dial(port: u16, auth: Auth<'_>) -> Result<HubConn, tokio_tungstenite::tungstenite::Error> {
    let mut request = format!("ws://127.0.0.1:{port}/ws").into_client_request()?;
    match auth {
        Auth::None => {}
        Auth::Bearer(secret) => {
            request.headers_mut().insert("authorization", format!("Bearer {secret}").parse().unwrap());
        }
        Auth::Header(secret) => {
            request.headers_mut().insert("x-pill-sandbox-secret", secret.parse().unwrap());
        }
    }
    let (socket, _) = tokio_tungstenite::connect_async(request).await?;
    let (mut sink, mut stream) = socket.split();
    let (out, mut out_rx) = mpsc::unbounded_channel::<Message>();
    let (frames_tx, frames) = mpsc::unbounded_channel();
    let (closed_tx, closed) = tokio::sync::watch::channel(None);
    tokio::spawn(async move {
        loop {
            tokio::select! {
                Some(message) = out_rx.recv() => {
                    if sink.send(message).await.is_err() {
                        let _ = closed_tx.send(Some("the send failed".into()));
                        return;
                    }
                }
                message = stream.next() => match message {
                    Some(Ok(Message::Text(text))) => {
                        let frame: NodeFrame = serde_json::from_str(&text).expect("a frame the hub reads");
                        let _ = frames_tx.send(frame);
                    }
                    Some(Ok(Message::Close(frame))) => {
                        let _ = closed_tx.send(Some(frame.map(|f| f.reason.into_owned()).unwrap_or_default()));
                        return;
                    }
                    Some(Ok(_)) => {}
                    Some(Err(err)) => {
                        let _ = closed_tx.send(Some(format!("dropped: {err}")));
                        return;
                    }
                    None => {
                        let _ = closed_tx.send(Some("dropped".into()));
                        return;
                    }
                },
            }
        }
    });
    Ok(HubConn { out, frames, closed })
}

impl HubConn {
    fn send(&self, frame: &HubFrame) {
        self.out.send(Message::Text(serde_json::to_string(frame).unwrap())).expect("the connection is up");
    }

    /// The next frame `pick` takes, skipping the rest.
    async fn wait_for<T>(&mut self, what: &str, mut pick: impl FnMut(&NodeFrame) -> Option<T>) -> T {
        let deadline = tokio::time::Instant::now() + SOON;
        loop {
            match tokio::time::timeout_at(deadline, self.frames.recv()).await {
                Ok(Some(frame)) => {
                    if let Some(found) = pick(&frame) {
                        return found;
                    }
                }
                Ok(None) => panic!("the connection ended while waiting for {what}"),
                Err(_) => panic!("no {what} in time"),
            }
        }
    }

    async fn hello(&mut self) -> Hello {
        self.wait_for("hello", |frame| if let NodeFrame::Hello(hello) = frame { Some(hello.clone()) } else { None }).await
    }

    /// Welcome the node as a hub that carries the gateway tunnel and holds
    /// `have` of each thread.
    fn welcome(&self, have: Vec<Ack>) {
        self.welcome_with(vec!["gateway_tunnel".into()], have);
    }

    /// Welcome the node as a hub that carries `features` (and so, without
    /// `gateway_tunnel`, not the tunnel) and holds `have` of each thread.
    fn welcome_with(&self, features: Vec<String>, have: Vec<Ack>) {
        let welcome = Welcome { wire: WIRE_VERSION, features, have, sources: Vec::new(), retry: Vec::new(), usage: 0, usage_epoch: String::new(), restored: None };
        self.send(&HubFrame::Welcome(welcome));
    }

    async fn connected(port: u16) -> HubConn {
        let mut hub = dial(port, Auth::Bearer(SECRET)).await.expect("the hub's connection is taken");
        hub.hello().await;
        hub.welcome(Vec::new());
        hub
    }

    async fn applied(&mut self, id: &str) {
        let applied = self.wait_for(&format!("the answer to {id}"), |frame| match frame {
            NodeFrame::Applied(applied) if applied.id == id => Some(applied.clone()),
            _ => None,
        })
        .await;
        assert!(applied.ok, "{id} failed: {:?}", applied.error);
    }

    async fn create_thread(&mut self) -> ThreadId {
        let thread: ThreadId = IdGen::new().id(now_ms());
        let frame = HubFrame::CreateThread(CreateThread {
            id: "create-1".into(),
            thread: thread.clone(),
            title: "In a sandbox".into(),
            harness: STAND_IN.into(),
            model: None,
            folder: None,
            ask_before: AskBefore::Nothing,
            worktree: false,
            reads_only: false,
            moved: false,
            base: 0,
            folder_threads: Vec::new(),
        });
        self.send(&frame);
        self.applied("create-1").await;
        thread
    }

    /// Run `command` as a job of `thread` and wait for its end: what it
    /// printed. It must exit 0.
    async fn run_job(&mut self, thread: &ThreadId, command: &str) -> String {
        let job: JobId = IdGen::new().id(now_ms());
        self.send(&HubFrame::RunJob(RunJob { job: job.clone(), thread: thread.clone(), command: command.into(), isolated: false, env: Default::default(), folder: None, remote: false }));
        let mut printed = String::new();
        loop {
            let out = self
                .wait_for("the job's output", |frame| match frame {
                    NodeFrame::JobOut(out) if out.job == job => Some(out.out.clone()),
                    _ => None,
                })
                .await;
            match out {
                JobOutKind::Printed { text, .. } => printed.push_str(&text),
                JobOutKind::Ended { exit_code, .. } => {
                    assert_eq!(exit_code, Some(0), "{printed}");
                    return printed;
                }
                JobOutKind::Failed { reason } => panic!("the job failed: {reason}"),
                _ => {}
            }
        }
    }

    /// Wait until the node closes this connection: the reason it gave.
    async fn wait_closed(&mut self) -> String {
        let reason = tokio::time::timeout(SOON, self.closed.wait_for(Option::is_some)).await.expect("the connection closed in time").expect("the watch is there").clone();
        reason.unwrap_or_default()
    }
}

/// A turn of the stand-in agent, made the way the common stand-in hub
/// makes one (so its fields stay those of `StartTurn`).
async fn turn(thread: &ThreadId, text: &str) -> (String, HubFrame) {
    let maker = common::Hub::start().await;
    maker.turn_frame(thread, text, None)
}

// --- the tests -----------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn healthz_answers_without_the_secret_and_says_nothing_of_it() {
    let scratch = Scratch::new("sandbox-healthz");
    let sandbox = Sandbox::start(&scratch, &[]).await;
    let (status, body) = get(sandbox.port, "/healthz").await.unwrap();
    assert_eq!(status, 200);
    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(json["ok"], true);
    assert_eq!(json["mode"], "sandbox-server");
    assert!(json["version"].as_str().is_some_and(|v| !v.is_empty()));
    assert!(!body.contains(SECRET));
    assert_eq!(get(sandbox.port, "/elsewhere").await.unwrap().0, 404);
    // A plain GET of the WebSocket's path, even with the secret, is no upgrade.
    let response = http().get(format!("http://127.0.0.1:{}/ws", sandbox.port)).bearer_auth(SECRET).send().await.unwrap();
    assert_eq!(response.status().as_u16(), 400);
    assert!(!sandbox.log().contains(SECRET), "the secret is never logged");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hub_without_the_secret_is_refused_before_any_upgrade() {
    let scratch = Scratch::new("sandbox-auth");
    let sandbox = Sandbox::start(&scratch, &[]).await;
    for auth in [Auth::None, Auth::Bearer("not-the-secret-at-all-0123456789"), Auth::Header("wrong-wrong-wrong-wrong"), Auth::Bearer(&SECRET[..SECRET.len() - 1])] {
        match dial(sandbox.port, auth).await {
            Err(tokio_tungstenite::tungstenite::Error::Http(response)) => assert_eq!(response.status().as_u16(), 401),
            Err(other) => panic!("refused, but not with 401: {other}"),
            Ok(_) => panic!("a hub without the secret was let in"),
        }
    }
    // The secret in its own header is taken too.
    let mut hub = dial(sandbox.port, Auth::Header(SECRET)).await.expect("the secret in X-Pill-Sandbox-Secret is taken");
    hub.hello().await;
    assert!(!sandbox.log().contains(SECRET), "the secret is never logged");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_authenticated_hub_is_greeted_and_kept() {
    let scratch = Scratch::new("sandbox-hello");
    let sandbox = Sandbox::start(&scratch, &[]).await;
    let mut hub = dial(sandbox.port, Auth::Bearer(SECRET)).await.unwrap();
    let hello = hub.hello().await;
    assert_eq!(hello.wire, WIRE_VERSION);
    assert!(hello.features.iter().any(|f| f == "gateway_tunnel"), "{:?}", hello.features);
    assert!(!hello.capabilities.iter().any(|c| c == pill_proto::fleet::CAP_SELF_UPDATE), "a sandbox never updates itself: {:?}", hello.capabilities);
    assert!(hello.carries.harnesses.iter().any(|h| h.name == STAND_IN));
    hub.welcome(Vec::new());
    // The session stands: heartbeats come.
    hub.wait_for("a heartbeat", |frame| matches!(frame, NodeFrame::Heartbeat(_)).then_some(())).await;
    hub.wait_for("another heartbeat", |frame| matches!(frame, NodeFrame::Heartbeat(_)).then_some(())).await;
    assert!(hub.closed.borrow().is_none());
    drop(sandbox);
}

/// A hub that gives up while it is held for a node still starting is gone:
/// the next one is greeted, and nothing of the first comes back to take its
/// place once the node is ready.
///
/// The start is held where it reads what an earlier run's system jobs left,
/// behind a named pipe nobody has written yet, so the node is never ready
/// before the first hub has gone, however fast or slow the machine.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hub_that_gives_up_while_held_does_not_come_back_once_the_node_is_ready() {
    use std::os::unix::ffi::OsStrExt as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let scratch = Scratch::new("sandbox-held-gone");
    let left = scratch.dir.join("node").join(pill_node::ask::EPHEMERAL_DIR).join("held");
    std::fs::create_dir_all(&left).unwrap();
    let pipe = left.join(pill_node::ask::CHAT_FILE);
    let path = std::ffi::CString::new(pipe.as_os_str().as_bytes()).unwrap();
    // SAFETY: `path` is a C string that outlives the call, which keeps nothing of it.
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0, "{}", std::io::Error::last_os_error());

    let mut sandbox = Sandbox::spawn(&scratch, &[], &[("PILL_SANDBOX_SECRET", SECRET)]);
    let deadline = Instant::now() + SOON;
    let mut gone = loop {
        match tokio::net::TcpStream::connect(("127.0.0.1", sandbox.port)).await {
            Ok(stream) => break stream,
            Err(err) => assert!(Instant::now() < deadline, "it never listened: {err}"),
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    };
    let asked = format!("GET /ws HTTP/1.1\r\nhost: x\r\nauthorization: Bearer {SECRET}\r\nconnection: upgrade\r\nupgrade: websocket\r\nsec-websocket-version: 13\r\nsec-websocket-key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n");
    gone.write_all(asked.as_bytes()).await.unwrap();
    // A pipe opens so only once its reader waits: the start has come to it.
    let start = loop {
        match std::fs::OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open(&pipe) {
            Ok(start) => break start,
            Err(err) => assert!(Instant::now() < deadline, "the start never came to the pipe: {err}"),
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    };
    // The server answers, and not the hub it holds.
    sandbox.wait_up().await;
    assert!(tokio::time::timeout(Duration::from_millis(100), gone.read(&mut [0; 1])).await.is_err(), "held while the node starts");
    // It goes, and the server lets go of its connection, all before the
    // start goes on.
    gone.shutdown().await.unwrap();
    let last = tokio::time::timeout(SOON, gone.read(&mut [0; 1])).await.expect("the server lets go of it");
    assert!(!last.is_ok_and(|read| read > 0), "it was answered");
    drop(start);

    let mut hub = HubConn::connected(sandbox.port).await;
    for _ in 0..3 {
        hub.wait_for("a heartbeat", |frame| matches!(frame, NodeFrame::Heartbeat(_)).then_some(())).await;
    }
    assert!(hub.closed.borrow().is_none(), "no newer session took its place: {:?}", *hub.closed.borrow());
    assert!(!sandbox.log().contains("the hub's upgrade did not complete"), "the one gone was never answered");
}

/// Computer use the member turned off is off in the first hello of the
/// sandbox's next start, before its hub sends any settings.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn computer_use_turned_off_is_off_in_the_next_starts_first_hello() {
    let scratch = Scratch::new("sandbox-cua-kept");
    let first = Sandbox::start(&scratch, &[]).await;
    let mut hub = HubConn::connected(first.port).await;
    let off = pill_proto::cua::ComputerUseSettings { enabled: false, cursor_highlight: false, ..Default::default() };
    hub.send(&HubFrame::Settings(Settings { id: "settings-cua".into(), address: Some("https://hub.example.test".into()), computer_use: Some(off), ..Settings::default() }));
    hub.applied("settings-cua").await;
    drop(hub);
    drop(first);

    let again = Sandbox::start(&scratch, &[]).await;
    let hello = dial(again.port, Auth::Bearer(SECRET)).await.unwrap().hello().await;
    assert_eq!(hello.computer_use.expect("a node says how its computer use stands").settings, off);
}

/// A hub with nothing to say is still heard: the pong to each heartbeat's
/// ping goes out by itself, past the 8 s (three beats and 2 s) after which
/// the node gives up a silent line. The beat is slower than the other tests',
/// so a busy disk's stall is not taken for that silence.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hub_with_nothing_to_say_is_kept_by_its_pongs_alone() {
    let scratch = Scratch::new("sandbox-idle");
    let sandbox = Sandbox::start(&scratch, &[("PILL_HEARTBEAT_MS", "2000")]).await;
    let mut hub = HubConn::connected(sandbox.port).await;
    let idle = Instant::now();
    let mut beats = 0;
    while beats < 5 || idle.elapsed() < Duration::from_secs(11) {
        hub.wait_for("a heartbeat", |frame| matches!(frame, NodeFrame::Heartbeat(_)).then_some(())).await;
        beats += 1;
    }
    assert!(hub.closed.borrow().is_none(), "{:?}", *hub.closed.borrow());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_harness_request_crosses_the_tunnel_and_its_event_stream_comes_back_unbuffered() {
    let scratch = Scratch::new("sandbox-tunnel");
    let sandbox = Sandbox::start(&scratch, &[]).await;
    let gateway = sandbox.gateway();
    assert!(gateway.starts_with("http://127.0.0.1:"), "{gateway}");

    // No hub yet: the request fails at once instead of hanging.
    let started = Instant::now();
    let response = http().post(format!("{gateway}/v1/messages")).body("{}").send().await.unwrap();
    assert_eq!(response.status().as_u16(), 502);
    assert!(started.elapsed() < Duration::from_secs(5));

    let mut hub = HubConn::connected(sandbox.port).await;
    hub.wait_for("a heartbeat", |frame| matches!(frame, NodeFrame::Heartbeat(_)).then_some(())).await;
    let body = serde_json::json!({ "model": "m", "stream": true, "messages": [{ "role": "user", "content": "hi" }] }).to_string();
    let client = {
        let (url, body) = (format!("{gateway}/v1/messages?beta=true"), body.clone());
        tokio::spawn(async move {
            http()
                .post(url)
                .header("authorization", "Bearer turn-scoped-token")
                .header("anthropic-version", "2023-06-01")
                .header("content-type", "application/json")
                .body(body)
                .send()
                .await
                .unwrap()
        })
    };
    let req: GatewayHttpReq = hub.wait_for("the tunnelled request", |frame| if let NodeFrame::GatewayHttpReq(req) = frame { Some(req.clone()) } else { None }).await;
    assert_eq!((req.method.as_str(), req.path_and_query.as_str(), req.body_chunked), ("POST", "/v1/messages?beta=true", false));
    assert_eq!(b64_decode(&req.body_b64).unwrap(), body.as_bytes());
    let headers: BTreeMap<String, String> = req.headers.iter().map(|(n, v)| (n.to_ascii_lowercase(), v.clone())).collect();
    assert_eq!(headers.get("authorization").map(String::as_str), Some("Bearer turn-scoped-token"));
    assert_eq!(headers.get("anthropic-version").map(String::as_str), Some("2023-06-01"));
    assert!(!headers.contains_key("host") && !headers.contains_key("connection"), "{headers:?}");

    let id = req.req_id.clone();
    hub.send(&HubFrame::GatewayHttpHead(GatewayHttpHead {
        req_id: id.clone(),
        status: 200,
        headers: vec![("content-type".into(), "text/event-stream".into()), ("x-request-id".into(), "req-1".into())],
    }));
    let mut response = client.await.unwrap();
    assert_eq!(response.status().as_u16(), 200);
    assert_eq!(response.headers()["content-type"], "text/event-stream");
    assert_eq!(response.headers()["x-request-id"], "req-1");
    // Each event reaches the harness before the next is even sent.
    let events = ["event: message_start\ndata: {}\n\n", "event: content_block_delta\ndata: {\"text\":\"Hel\"}\n\n", "event: message_stop\ndata: {}\n\n"];
    for event in events {
        hub.send(&HubFrame::GatewayHttpChunk(GatewayHttpChunk { req_id: id.clone(), data_b64: b64_encode(event.as_bytes()) }));
        let mut got = Vec::new();
        while got.len() < event.len() {
            let chunk = tokio::time::timeout(Duration::from_secs(10), response.chunk()).await.expect("the event arrives without waiting for the next").unwrap().expect("more of the answer");
            got.extend_from_slice(&chunk);
        }
        assert_eq!(got, event.as_bytes());
    }
    hub.send(&HubFrame::GatewayHttpEnd(GatewayHttpEnd { req_id: id, error: None }));
    assert!(tokio::time::timeout(Duration::from_secs(10), response.chunk()).await.unwrap().unwrap().is_none(), "the answer ends cleanly");

    // A gateway error before any head is the harness's 502, at once.
    let client = tokio::spawn({
        let url = format!("{gateway}/v1/models");
        async move { http().get(url).send().await.unwrap() }
    });
    let req = hub.wait_for("the second request", |frame| if let NodeFrame::GatewayHttpReq(req) = frame { Some(req.clone()) } else { None }).await;
    hub.send(&HubFrame::GatewayHttpEnd(GatewayHttpEnd { req_id: req.req_id, error: Some("the gateway did not answer".into()) }));
    let response = client.await.unwrap();
    assert_eq!(response.status().as_u16(), 502);
    assert!(response.text().await.unwrap().contains("the gateway did not answer"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_harness_that_goes_away_mid_stream_cancels_its_request_at_the_hub() {
    let scratch = Scratch::new("sandbox-cancel");
    let sandbox = Sandbox::start(&scratch, &[]).await;
    let gateway = sandbox.gateway();
    let mut hub = HubConn::connected(sandbox.port).await;
    hub.wait_for("a heartbeat", |frame| matches!(frame, NodeFrame::Heartbeat(_)).then_some(())).await;
    let client = tokio::spawn({
        let url = format!("{gateway}/v1/messages");
        async move { http().post(url).body("{\"stream\":true}").send().await.unwrap() }
    });
    let req = hub.wait_for("the tunnelled request", |frame| if let NodeFrame::GatewayHttpReq(req) = frame { Some(req.clone()) } else { None }).await;
    let id = req.req_id.clone();
    hub.send(&HubFrame::GatewayHttpHead(GatewayHttpHead { req_id: id.clone(), status: 200, headers: vec![("content-type".into(), "text/event-stream".into())] }));
    hub.send(&HubFrame::GatewayHttpChunk(GatewayHttpChunk { req_id: id.clone(), data_b64: b64_encode(b"data: first\n\n") }));
    let mut response = client.await.unwrap();
    let first = tokio::time::timeout(Duration::from_secs(10), response.chunk()).await.unwrap().unwrap().unwrap();
    assert_eq!(&first[..], b"data: first\n\n");
    // The harness goes away.
    drop(response);
    let cancelled = hub.wait_for("the cancel", |frame| if let NodeFrame::GatewayHttpCancel(cancel) = frame { Some(cancel.req_id.clone()) } else { None }).await;
    assert_eq!(cancelled, id);
    // What the hub still sends of it goes nowhere, and the tunnel takes the next.
    hub.send(&HubFrame::GatewayHttpChunk(GatewayHttpChunk { req_id: id, data_b64: b64_encode(b"data: late\n\n") }));
    let client = tokio::spawn({
        let url = format!("{gateway}/v1/models");
        async move { http().get(url).send().await.unwrap() }
    });
    let next = hub.wait_for("the next request", |frame| if let NodeFrame::GatewayHttpReq(req) = frame { Some(req.clone()) } else { None }).await;
    hub.send(&HubFrame::GatewayHttpHead(GatewayHttpHead { req_id: next.req_id.clone(), status: 204, headers: Vec::new() }));
    hub.send(&HubFrame::GatewayHttpEnd(GatewayHttpEnd { req_id: next.req_id, error: None }));
    assert_eq!(client.await.unwrap().status().as_u16(), 204);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hub_that_connects_again_replaces_the_session_and_hears_the_turn_it_missed() {
    let scratch = Scratch::new("sandbox-swap");
    // A turn long enough to still be running when the hub comes back. Each piece
    // is a store commit, and a busy disk can hold one, and the node's runtime
    // with it, past the 3.5 s of silence a 500 ms beat allows: beat slower.
    let slow_turn = [("ZERON_MOCK_DELAY_MS", "40"), ("ZERON_MOCK_REPEAT", "120"), ("PILL_HEARTBEAT_MS", "5000")];
    let sandbox = Sandbox::start(&scratch, &slow_turn).await;
    let gateway = sandbox.gateway();
    let mut first = HubConn::connected(sandbox.port).await;
    let thread = first.create_thread().await;
    let (turn_id, frame) = turn(&thread, "count slowly").await;
    first.send(&frame);
    first.applied(&turn_id).await;
    // The first hub acknowledges nothing: every piece stays in the store.
    let mut heard: Vec<EntryFrame> = Vec::new();
    while heard.len() < 5 {
        let piece = first.wait_for("a piece of the turn", |frame| if let NodeFrame::Entry(piece) = frame { Some(piece.clone()) } else { None }).await;
        if !heard.iter().any(|p| p.seq == piece.seq) {
            heard.push(piece);
        }
    }
    // A request in flight on the first session.
    let pending = tokio::spawn({
        let url = format!("{gateway}/v1/messages");
        async move { http().post(url).body("{}").send().await.unwrap() }
    });
    first.wait_for("the tunnelled request", |frame| matches!(frame, NodeFrame::GatewayHttpReq(_)).then_some(())).await;

    // The hub comes back on a new connection while the first is still open.
    let mut second = dial(sandbox.port, Auth::Bearer(SECRET)).await.expect("the second connection is taken");
    let reason = first.wait_closed().await;
    assert!(reason.contains("newer"), "the first session is closed for the newer one: {reason:?}");
    // The request in flight on the first session ends at once.
    let response = tokio::time::timeout(Duration::from_secs(10), pending).await.expect("the request ends with its session").unwrap();
    assert_eq!(response.status().as_u16(), 502);

    let hello = second.hello().await;
    assert!(
        hello.live.as_ref().is_some_and(|live| live.iter().any(|t| t.thread == thread)),
        "the turn runs on, untouched by the swap: {:?}",
        hello.live
    );
    // The hub holds the first piece; everything after it comes again.
    second.welcome(vec![Ack { thread: thread.clone(), seq: 1 }]);
    let mut replayed: Vec<EntryFrame> = Vec::new();
    let mut outcome = None;
    while outcome.is_none() {
        let piece = second.wait_for("a piece of the turn", |frame| match frame {
            NodeFrame::Entry(piece) if piece.thread == thread => Some(piece.clone()),
            _ => None,
        })
        .await;
        second.send(&HubFrame::Ack(Ack { thread: thread.clone(), seq: piece.seq }));
        if let Some(TurnMark::Ended { outcome: ended, .. }) = &piece.turn {
            outcome = Some(*ended);
        }
        if !replayed.iter().any(|p| p.seq == piece.seq) {
            replayed.push(piece);
        }
    }
    assert_eq!(outcome, Some(TurnOutcome::Completed), "the turn completed, not cut");
    assert_eq!(replayed.first().map(|p| p.seq), Some(2), "the replay starts after what the hub holds");
    for (n, piece) in replayed.iter().enumerate() {
        assert_eq!(piece.seq, n as u64 + 2, "no gap");
    }
    for piece in heard.iter().filter(|p| p.seq >= 2) {
        let again = replayed.iter().find(|p| p.seq == piece.seq).expect("every piece the first hub missed acknowledging comes again");
        assert_eq!(again, piece, "the same piece, unchanged");
    }
    assert!(replayed.len() as u64 + 1 > heard.iter().map(|p| p.seq).max().unwrap(), "the turn went on past what the first hub heard");
}

/// A harness's request to the gateway, sent now; its answer when it ends.
fn gateway_request(gateway: &str) -> tokio::task::JoinHandle<reqwest::Response> {
    let url = format!("{gateway}/v1/models");
    tokio::spawn(async move { http().get(url).send().await.unwrap() })
}

/// The hub that carried the tunnel is taken over by a newer connection:
/// the first session lets the tunnel go, and a harness's request from then
/// on waits for the hub to come back, as on a routine reconnect. The
/// returned connection has been greeted, not welcomed.
async fn a_request_waiting_for_the_hub(sandbox: &Sandbox) -> (HubConn, tokio::task::JoinHandle<reqwest::Response>) {
    let mut first = HubConn::connected(sandbox.port).await;
    // An order answered: the welcome was taken, and the tunnel attached.
    first.create_thread().await;
    // The first session carries the tunnel: a request crosses it.
    let crossed = gateway_request(&sandbox.gateway());
    let req = first.wait_for("the tunnelled request", |frame| if let NodeFrame::GatewayHttpReq(req) = frame { Some(req.clone()) } else { None }).await;
    first.send(&HubFrame::GatewayHttpHead(GatewayHttpHead { req_id: req.req_id.clone(), status: 200, headers: Vec::new() }));
    first.send(&HubFrame::GatewayHttpEnd(GatewayHttpEnd { req_id: req.req_id, error: None }));
    assert_eq!(tokio::time::timeout(Duration::from_secs(10), crossed).await.expect("the request crossed").unwrap().status().as_u16(), 200);

    let mut second = dial(sandbox.port, Auth::Bearer(SECRET)).await.expect("the second connection is taken");
    let reason = first.wait_closed().await;
    assert!(reason.contains("newer"), "the first session is closed for the newer one: {reason:?}");
    second.hello().await;
    let waiting = gateway_request(&sandbox.gateway());
    // Well inside the tunnel's reconnect wait (15 s): it still waits.
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!waiting.is_finished(), "the request waits for the hub to come back");
    (second, waiting)
}

/// A refusal of the gateway tunnel's own: `502`, retried after a second,
/// saying `why`.
async fn assert_tunnel_refused(response: reqwest::Response, why: &str) {
    assert_eq!(response.status().as_u16(), 502);
    assert_eq!(response.headers().get("retry-after").and_then(|v| v.to_str().ok()), Some("1"));
    assert_eq!(response.headers().get("x-pill-origin").and_then(|v| v.to_str().ok()), Some("gateway"));
    let body = response.text().await.unwrap();
    assert!(body.contains(why), "{body}");
}

/// The hub comes back without the tunnel: a request waiting for it is
/// refused at once, never left to wait out the reconnect wait, and so is
/// every one after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hub_that_comes_back_without_the_tunnel_refuses_a_waiting_request_at_once() {
    let scratch = Scratch::new("sandbox-tunnel-unsupported");
    let sandbox = Sandbox::start(&scratch, &[]).await;
    let (second, waiting) = a_request_waiting_for_the_hub(&sandbox).await;
    let began = Instant::now();
    second.welcome_with(Vec::new(), Vec::new());
    let response = tokio::time::timeout(Duration::from_secs(10), waiting).await.expect("the waiting request is answered").unwrap();
    assert!(began.elapsed() < Duration::from_secs(5), "refused at the welcome, not at the wait's end: {:?}", began.elapsed());
    assert_tunnel_refused(response, "the sandbox is not connected to its hub").await;
    let began = Instant::now();
    let response = tokio::time::timeout(Duration::from_secs(10), gateway_request(&sandbox.gateway())).await.expect("a later request is answered").unwrap();
    assert!(began.elapsed() < Duration::from_secs(5), "a later request waits for nothing: {:?}", began.elapsed());
    assert_tunnel_refused(response, "the sandbox is not connected to its hub").await;
}

/// The sandbox server told to stop (`Node::close`) stops its gateway
/// tunnel from the start of the stop: a request waiting for the hub is
/// refused at once as stopping, never left to hold the stop up.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stopping_sandbox_refuses_a_waiting_request_as_stopping_at_once() {
    let scratch = Scratch::new("sandbox-tunnel-stopping");
    let sandbox = Sandbox::start(&scratch, &[]).await;
    let (_second, waiting) = a_request_waiting_for_the_hub(&sandbox).await;
    let began = Instant::now();
    // SAFETY: a signal to the child this test started, still running.
    assert_eq!(unsafe { libc::kill(sandbox.pid() as libc::pid_t, libc::SIGTERM) }, 0);
    let response = tokio::time::timeout(Duration::from_secs(10), waiting).await.expect("the waiting request is answered").unwrap();
    assert!(began.elapsed() < Duration::from_secs(5), "refused at the stop, not at the wait's end: {:?}", began.elapsed());
    assert_tunnel_refused(response, "the gateway tunnel is stopping").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_secret_is_gone_from_the_process_environment_and_never_reaches_a_child() {
    let scratch = Scratch::new("sandbox-scrub");
    let sandbox = Sandbox::start(&scratch, &[]).await;
    #[cfg(target_os = "linux")]
    {
        let environ = std::fs::read(format!("/proc/{}/environ", sandbox.pid())).unwrap();
        let text = String::from_utf8_lossy(&environ);
        assert!(!text.contains(SECRET), "the secret is still in /proc/<pid>/environ");
    }
    let _ = sandbox.pid();
    let mut hub = HubConn::connected(sandbox.port).await;
    let thread = hub.create_thread().await;
    let printed = hub.run_job(&thread, "env; echo end-of-env").await;
    assert!(printed.contains("end-of-env"), "{printed}");
    assert!(!printed.contains(SECRET) && !printed.contains("PILL_SANDBOX_SECRET"), "a process the sandbox started was handed the secret");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_secret_or_with_a_file_anyone_can_read_it_does_not_start() {
    let scratch = Scratch::new("sandbox-nosecret");
    let mut sandbox = Sandbox::spawn(&scratch, &[], &[]);
    assert!(sandbox.exited(Duration::from_secs(20)).is_some_and(|code| code != 0), "it started with no secret");
    assert!(sandbox.log().contains("no secret"), "{}", sandbox.log());

    let mut short = Sandbox::spawn(&scratch, &[], &[("PILL_SANDBOX_SECRET", "too-short")]);
    assert!(short.exited(Duration::from_secs(20)).is_some_and(|code| code != 0), "it started with a short secret");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file = scratch.dir.join("secret");
        std::fs::write(&file, format!("{SECRET}\n")).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let path = file.to_string_lossy().into_owned();
        let mut open = Sandbox::spawn(&scratch, &["--secret-file", &path], &[]);
        assert!(open.exited(Duration::from_secs(20)).is_some_and(|code| code != 0), "it took a secret file others can read");
        assert!(!open.log().contains(SECRET));
        // Mode 600: taken.
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        let mut sandbox = Sandbox::spawn(&scratch, &["--secret-file", &path], &[]);
        sandbox.wait_up().await;
        let mut hub = dial(sandbox.port, Auth::Bearer(SECRET)).await.expect("the secret from the file is taken");
        hub.hello().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_hubs_gateway_address_never_reaches_a_harness_and_an_update_is_passed_over() {
    const HUB_ADDRESS: &str = "https://hub.example.test";
    let scratch = Scratch::new("sandbox-override");
    let sandbox = Sandbox::start(&scratch, &[]).await;
    let gateway = sandbox.gateway();
    let mut hub = HubConn::connected(sandbox.port).await;

    // The hub's settings name its own gateway address, in a harness's file
    // and its run's variables, as a hub's settings do.
    let table = HarnessSettings {
        harness: STAND_IN.into(),
        env: BTreeMap::from([("SANDBOX_TEST_GATEWAY".to_owned(), "{address}".to_owned())]),
        files: vec![SettingsFile { path: "{home}/gateway.conf".into(), body: "gateway = {address}\n".into() }],
        ..HarnessSettings::default()
    };
    let settings = Settings { id: "settings-1".into(), address: Some(HUB_ADDRESS.into()), harnesses: vec![table], ..Settings::default() };
    hub.send(&HubFrame::Settings(settings));
    hub.applied("settings-1").await;

    // The harness's file holds the sandbox's own tunnel, never the hub's address.
    let file = sandbox.data.join("homes").join(STAND_IN).join("gateway.conf");
    let written = std::fs::read_to_string(&file).unwrap_or_else(|err| panic!("{}: {err}\n{}", file.display(), sandbox.log()));
    assert_eq!(written, format!("gateway = {gateway}\n"));
    assert!(!written.contains("hub.example.test"));
    // Nor does anything the sandbox runs see it.
    let thread = hub.create_thread().await;
    let printed = hub.run_job(&thread, "env; echo end-of-env").await;
    assert!(printed.contains("end-of-env"), "{printed}");
    assert!(!printed.contains("hub.example.test"), "{printed}");
    let homes = hub.run_job(&thread, &format!("grep -rh gateway {} ; echo end-of-grep", sandbox.data.join("homes").display())).await;
    assert!(homes.contains(&gateway) && !homes.contains("hub.example.test"), "{homes}");

    // An update order is passed over: no report, and the sandbox stays up.
    let update: HubFrame = serde_json::from_value(serde_json::json!({
        "frame": "update", "id": "update-1", "version": "99.0.0", "manifest": "", "signatures": [], "artifact": "", "artifact_url": "http://127.0.0.1:9/x"
    }))
    .unwrap();
    hub.send(&update);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    let mut beats = 0;
    while let Ok(Some(frame)) = tokio::time::timeout_at(deadline, hub.frames.recv()).await {
        assert!(!matches!(frame, NodeFrame::UpdateState(_)), "a sandbox reported on an update: {frame:?}");
        beats += usize::from(matches!(frame, NodeFrame::Heartbeat(_)));
    }
    assert!(beats >= 2, "the session stands after the update order");
    assert!(hub.closed.borrow().is_none());
    assert_eq!(get(sandbox.port, "/healthz").await.map(|(status, _)| status), Some(200));
    assert!(!sandbox.log().contains("update-1") || sandbox.log().contains("passed over"), "{}", sandbox.log());
}

// --- a harness a turn needs, installed before it ---------------------------

impl HubConn {
    /// Make a thread of `harness`.
    async fn create_thread_of(&mut self, harness: &str, id: &str) -> ThreadId {
        let thread: ThreadId = IdGen::new().id(now_ms());
        self.send(&HubFrame::CreateThread(CreateThread {
            id: id.into(),
            thread: thread.clone(),
            title: format!("{harness} in a sandbox"),
            harness: harness.into(),
            model: None,
            folder: None,
            ask_before: AskBefore::Nothing,
            worktree: false,
            reads_only: false,
            moved: false,
            base: 0,
            folder_threads: Vec::new(),
        }));
        self.applied(id).await;
        thread
    }

    /// Every frame until `id` is answered, as the hub reads them, and the answer.
    async fn until_answered(&mut self, id: &str) -> (pill_proto::wire::Applied, Vec<String>) {
        let mut seen = Vec::new();
        let applied = self
            .wait_for(&format!("the answer to {id}"), |frame| {
                seen.push(serde_json::to_string(frame).unwrap());
                match frame {
                    NodeFrame::Applied(applied) if applied.id == id => Some(applied.clone()),
                    _ => None,
                }
            })
            .await;
        (applied, seen)
    }
}

/// Whether `frame` (as the hub reads it) is a node's carries naming `harness` installed.
fn carries_installed(frame: &str, harness: &str) -> bool {
    let Ok(NodeFrame::Carries(carries)) = serde_json::from_str::<NodeFrame>(frame) else { return false };
    carries.harnesses.iter().any(|h| h.name == harness && h.installed)
}

/// A sandbox install's or update's note in its thread, as the hub reads it:
/// its block, whether more of it follows, and its words.
fn install_note(frame: &NodeFrame) -> Option<(u64, bool, String)> {
    let NodeFrame::Entry(entry) = frame else { return None };
    match &entry.entry {
        Some(pill_proto::transcript::EntryBody::Note { text, .. }) if text.contains("in this sandbox") || text.starts_with("Couldn't update") => Some((entry.block, entry.open, text.clone())),
        _ => None,
    }
}

impl HubConn {
    /// The thread's install notes, from those among `seen` (frames read
    /// already: a note goes out through its thread's line, before or after
    /// the turn's answer) on, until one says `last`.
    async fn install_notes_until(&mut self, seen: &[String], last: &str) -> Vec<(u64, bool, String)> {
        let mut notes: Vec<(u64, bool, String)> = seen.iter().filter_map(|frame| serde_json::from_str::<NodeFrame>(frame).ok()).filter_map(|frame| install_note(&frame)).collect();
        if !notes.iter().any(|(_, _, said)| said == last) {
            self.wait_for(&format!("the note {last:?}"), |frame| {
                let note = install_note(frame)?;
                let done = note.2 == last;
                notes.push(note);
                done.then_some(())
            })
            .await;
        }
        notes
    }
}

/// An install said in one place: `installing`, open, then `last` in the
/// same block, closed: never left "Installing …".
fn said_over(notes: &[(u64, bool, String)], installing: &str, last: &str) {
    let first = notes.iter().find(|(_, _, said)| said == installing).unwrap_or_else(|| panic!("no {installing:?} in {notes:?}"));
    assert!(first.1, "{installing:?} stays open while it installs: {notes:?}");
    let end = notes.iter().rev().find(|(_, _, said)| said == last).unwrap_or_else(|| panic!("no {last:?} in {notes:?}"));
    assert!(!end.1, "{last:?} is the install's last word: closed: {notes:?}");
    assert_eq!(end.0, first.0, "{last:?} in place of {installing:?}: {notes:?}");
}

/// Codex's settings as a hub sends them, pointed at the gateway, installed
/// by `install` (a stand-in for its published installer).
fn codex_settings(install: &str) -> Settings {
    let table: HarnessSettings = serde_json::from_value(serde_json::json!({
        "harness": "codex",
        "env": { "PILL_MODEL_KEY": "{token}" },
        "setup": { "command": "codex", "places": ["~/.local/bin"], "version": ["--version"], "install": { "run": install, "timeout_s": 60 } },
    }))
    .unwrap();
    Settings { id: "settings-codex".into(), address: Some("https://hub.example.test".into()), harnesses: vec![table], ..Settings::default() }
}

/// The version a hello or a `carries` gives `harness`, where it says it is
/// installed.
fn version_of(carries: &pill_proto::wire::Carries, harness: &str) -> Option<Option<String>> {
    carries.harnesses.iter().find(|state| state.name == harness && state.installed).map(|state| state.version.clone())
}

/// The hub's first thread waits on the hello, so no harness is run for it: an
/// installed Codex is named with no version, and what it says itself follows
/// once its settings are here. A hub that comes back is told the version last
/// heard at once, and a newer one after its welcome.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_hello_runs_no_harness_and_the_versions_follow() {
    let scratch = Scratch::new("sandbox-hello-carries");
    let codex = scratch.dir.join("home/.local/bin/codex");
    let calls = scratch.dir.join("calls");
    let called = || std::fs::read_to_string(&calls).unwrap_or_default();
    std::fs::create_dir_all(codex.parent().unwrap()).unwrap();
    // Slow to answer: a hello that waited for it would say its version.
    let codex_says = |version: &str| common::write_executable(&codex, format!("#!/bin/sh\necho {version} >> '{}'\nsleep 1\necho codex-cli {version}\n", calls.display()));
    codex_says("1.2.3");
    let env = [("CODEX_EXECUTABLE", codex.to_str().unwrap()), ("PILL_SYSTEM_HARNESSES_DIR", "/nonexistent"), ("ZERON_NO_LOGIN_SHELL", "1")];
    let sandbox = Sandbox::start(&scratch, &env).await;

    let mut hub = dial(sandbox.port, Auth::Bearer(SECRET)).await.unwrap();
    let hello = hub.hello().await;
    assert_eq!(called(), "", "no harness is run before the hello");
    assert_eq!(version_of(&hello.carries, "codex"), Some(None), "{:?}", hello.carries);

    hub.welcome(Vec::new());
    hub.send(&HubFrame::Settings(codex_settings("exit 1")));
    let said = |frame: &NodeFrame| if let NodeFrame::Carries(carries) = frame { version_of(carries, "codex").flatten() } else { None };
    assert_eq!(hub.wait_for("Codex's version", said).await, "codex-cli 1.2.3");
    drop(hub);

    // Replaced while no hub was there, then a hub comes back.
    codex_says("1.2.40");
    let before = called();
    let mut hub = dial(sandbox.port, Auth::Bearer(SECRET)).await.unwrap();
    let hello = hub.hello().await;
    assert_eq!(called(), before, "nor before a later hello");
    assert_eq!(version_of(&hello.carries, "codex"), Some(Some("codex-cli 1.2.3".into())), "as last heard: {:?}", hello.carries);
    hub.welcome(Vec::new());
    assert_eq!(hub.wait_for("Codex's new version", said).await, "codex-cli 1.2.40");
}

/// From the moment its port is open, a hub's dial is held rather than
/// refused: the first one that connects, long before the engine is up, is
/// the one that is greeted. The start is then said in one line, and it looked
/// for no VM of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hub_that_dials_while_the_node_starts_is_held_then_greeted() {
    let scratch = Scratch::new("sandbox-early-dial");
    let sandbox = Sandbox::spawn(&scratch, &[], &[("PILL_SANDBOX_SECRET", SECRET)]);
    let deadline = Instant::now() + SOON;
    let mut hub = loop {
        match dial(sandbox.port, Auth::Bearer(SECRET)).await {
            Ok(hub) => break hub,
            // Only while nothing listens yet.
            Err(tokio_tungstenite::tungstenite::Error::Io(err)) if err.kind() == std::io::ErrorKind::ConnectionRefused && Instant::now() < deadline => tokio::time::sleep(Duration::from_millis(2)).await,
            Err(err) => panic!("a dial the node took came to nothing: {err}"),
        }
    };
    let hello = hub.hello().await;
    let vm = hello.microvm.expect("a node says how its VM stands");
    assert!(!vm.available, "{vm:?}");
    assert_eq!(vm.reason.as_deref(), Some("the node has not looked yet"), "a sandbox is not probed for a VM");
    hub.welcome(Vec::new());
    hub.wait_for("a heartbeat", |frame| matches!(frame, NodeFrame::Heartbeat(_)).then_some(())).await;

    let log = sandbox.log();
    assert!(!log.contains("the Isolated VM"), "{log}");
    let started: Vec<&str> = log.lines().filter(|line| line.contains("sandbox server: started")).collect();
    assert_eq!(started.len(), 1, "{log}");
    for field in ["store_ms", "engine_ms", "proxy_ms", "serve_ready_ms", "hello_ms", "total_ms"] {
        assert!(started[0].contains(field), "{field}: {}", started[0]);
    }
    eprintln!("{}", started[0]);
}

/// Once its ready file is there, the very first dial is taken.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_first_dial_after_the_ready_file_is_taken() {
    let scratch = Scratch::new("sandbox-ready-dial");
    let ready = scratch.dir.join("ready");
    let sandbox = Sandbox::spawn(&scratch, &[], &[("PILL_SANDBOX_SECRET", SECRET), ("PILL_SANDBOX_READY_FILE", ready.to_str().unwrap())]);
    let deadline = Instant::now() + SOON;
    while !ready.exists() {
        assert!(Instant::now() < deadline, "no ready file in time");
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    let mut hub = dial(sandbox.port, Auth::Bearer(SECRET)).await.expect("the first dial is taken");
    hub.hello().await;
}

/// On a sandbox server, a turn of a harness it does not have yet installs
/// it first, by the install its settings name, and says so in its thread;
/// the hub hears what it carries now, and the turn begins. The next turn
/// finds it there: nothing installed again, nothing said. Codex is one the
/// engine resolves without looking at the disk: only its own word that its
/// program is there counts.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_installs_its_harness_first_says_so_and_begins() {
    let scratch = Scratch::new("sandbox-turn-install");
    let home = scratch.dir.join("home");
    let codex = home.join(".local/bin/codex");
    let sandbox = Sandbox::start(&scratch, &[("CODEX_EXECUTABLE", codex.to_str().unwrap())]).await;
    let mut hub = HubConn::connected(sandbox.port).await;
    let install = r#"mkdir -p "$HOME/.local/bin" && printf '#!/bin/sh\necho codex-cli 0.0.0-test\n' > "$HOME/.local/bin/codex" && chmod +x "$HOME/.local/bin/codex" && echo once >> "$HOME/installs""#;
    hub.send(&HubFrame::Settings(codex_settings(install)));
    hub.applied("settings-codex").await;
    let thread = hub.create_thread_of("codex", "create-codex").await;
    assert!(!codex.exists());

    let (turn_id, frame) = turn(&thread, "hello").await;
    hub.send(&frame);
    let (applied, seen) = hub.until_answered(&turn_id).await;
    assert!(applied.ok, "the turn begins once Codex is installed: {:?}\n{}", applied.error, sandbox.log());
    assert!(codex.is_file(), "installed by its own install");
    assert_eq!(std::fs::read_to_string(home.join("installs")).unwrap(), "once\n");
    let said = seen.join("\n");
    assert!(said.contains("Installing ChatGPT in this sandbox"), "the thread is told while it installs: {said}");
    assert!(seen.iter().any(|f| carries_installed(f, "codex")), "the hub hears Codex is carried now");
    // Said over in the same place once it is installed: never left open.
    let notes = hub.install_notes_until(&seen, "Installed ChatGPT in this sandbox.").await;
    said_over(&notes, "Installing ChatGPT in this sandbox…", "Installed ChatGPT in this sandbox.");

    // The next turn: there already, so nothing installed, nothing said.
    let (turn_id, frame) = turn(&thread, "again").await;
    hub.send(&frame);
    let (applied, seen) = hub.until_answered(&turn_id).await;
    assert!(applied.ok, "{:?}", applied.error);
    assert!(!seen.join("\n").contains("Installing ChatGPT"), "nothing said for one already there");
    assert_eq!(std::fs::read_to_string(home.join("installs")).unwrap(), "once\n", "never installed twice");
}

/// An install that leaves the harness missing fails the turn at once,
/// saying so, before anything runs: never a late "binary not found".
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_harness_that_cannot_be_installed_fails_its_turn_at_once_saying_so() {
    let scratch = Scratch::new("sandbox-turn-install-fails");
    let nowhere = scratch.dir.join("home/nowhere/codex");
    let sandbox = Sandbox::start(&scratch, &[("CODEX_EXECUTABLE", nowhere.to_str().unwrap())]).await;
    let mut hub = HubConn::connected(sandbox.port).await;
    hub.send(&HubFrame::Settings(codex_settings("echo nothing to install")));
    hub.applied("settings-codex").await;
    let thread = hub.create_thread_of("codex", "create-codex").await;
    let (turn_id, frame) = turn(&thread, "hello").await;
    hub.send(&frame);
    let (applied, seen) = hub.until_answered(&turn_id).await;
    assert!(!applied.ok, "a turn with no harness never begins");
    let why = applied.error.unwrap_or_default();
    assert!(why.contains("ChatGPT") && why.contains("install"), "{why}");
    // Still missing after its install: the thread is told so where it was
    // told it installs, never left "Installing …".
    let notes = hub.install_notes_until(&seen, "Couldn't install ChatGPT in this sandbox.").await;
    said_over(&notes, "Installing ChatGPT in this sandbox…", "Couldn't install ChatGPT in this sandbox.");
}

/// An install that fails fails the turn saying why, and its thread's
/// "Installing …" is said over with "Couldn't install …", closed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_install_says_so_in_its_thread_and_fails_the_turn() {
    let scratch = Scratch::new("sandbox-turn-install-errs");
    let nowhere = scratch.dir.join("home/nowhere/codex");
    let sandbox = Sandbox::start(&scratch, &[("CODEX_EXECUTABLE", nowhere.to_str().unwrap())]).await;
    let mut hub = HubConn::connected(sandbox.port).await;
    hub.send(&HubFrame::Settings(codex_settings("echo the download failed >&2; exit 3")));
    hub.applied("settings-codex").await;
    let thread = hub.create_thread_of("codex", "create-codex").await;
    let (turn_id, frame) = turn(&thread, "hello").await;
    hub.send(&frame);
    let (applied, seen) = hub.until_answered(&turn_id).await;
    assert!(!applied.ok, "a turn whose harness failed to install never begins");
    let why = applied.error.unwrap_or_default();
    assert!(why.contains("ChatGPT") && why.contains("could not be installed"), "the detailed why: {why}");
    assert!(!seen.iter().any(|f| carries_installed(f, "codex")), "nothing carried that is not there");
    let notes = hub.install_notes_until(&seen, "Couldn't install ChatGPT in this sandbox.").await;
    said_over(&notes, "Installing ChatGPT in this sandbox…", "Couldn't install ChatGPT in this sandbox.");
}

/// A sandbox whose Codex runs but is older than its pin, and whose update
/// never ends: the turn waits a short while for it, is told it updates (not
/// installs), then runs on the build there. Nothing half-made is left, and
/// the update is not tried again by the next turn, nor by the sandbox's
/// server once started again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_update_that_hangs_leaves_its_turn_the_build_there_and_is_not_tried_again() {
    let scratch = Scratch::new("sandbox-turn-update-hangs");
    let harnesses = scratch.dir.join("node/engine/harnesses");
    std::fs::create_dir_all(harnesses.join("bin")).unwrap();
    common::write_executable(&harnesses.join("bin/codex"), "#!/bin/sh\necho codex-cli 0.0.1\n");
    // A stand-in for `pill-node install-harness`: stages, then hangs.
    let installer = scratch.dir.join("installer");
    common::write_executable(&installer, "#!/bin/sh\necho once >> \"$HOME/installs\"\nmkdir -p \"$PILL_HARNESSES_DIR/.tmp-codex-9.9.9-$$-0123456789abcdef0123456789abcdef/pkg\"\nexec sleep 600\n");
    let mut settings = codex_settings("\"${PILL_NODE:-pill-node}\" install-harness codex");
    let plan = settings.harnesses[0].setup.as_mut().unwrap().install.as_mut().unwrap();
    plan.env.insert("PILL_NODE".into(), installer.display().to_string());
    // Sooner than an update's own limit, to keep the test short.
    plan.timeout_s = Some(3);
    let no_image = scratch.dir.join("no-image");
    // The system's own programs alone: the newest Codex found is the one run,
    // and the machine may have one of its own.
    let env = [("PILL_SYSTEM_HARNESSES_DIR", no_image.to_str().unwrap()), ("PATH", "/usr/bin:/bin"), ("ZERON_NO_LOGIN_SHELL", "1")];
    let installs = || std::fs::read_to_string(scratch.dir.join("home/installs")).unwrap_or_default().lines().count();
    let kept = "Couldn't update ChatGPT; running on 0.0.1.";

    let sandbox = Sandbox::start(&scratch, &env).await;
    let mut hub = HubConn::connected(sandbox.port).await;
    hub.send(&HubFrame::Settings(settings.clone()));
    hub.applied("settings-codex").await;
    let notes = first_turn_on_the_build_there(&mut hub, &sandbox, "first", kept).await;
    said_over(&notes, "Updating ChatGPT in this sandbox…", kept);
    assert!(!notes.iter().any(|(_, _, said)| said.starts_with("Installing")), "{notes:?}");
    assert!(sandbox.log().contains("this sandbox's codex is older than its pin: updating it before its turn (timeout 90 s)"), "{}", sandbox.log());
    assert_eq!(installs(), 1);
    assert!(!std::fs::read_dir(&harnesses).unwrap().flatten().any(|entry| entry.file_name().to_string_lossy().starts_with(".tmp-")), "nothing half-made left");

    // The next turn, and one after the server starts again: on the build
    // there at once.
    let notes = first_turn_on_the_build_there(&mut hub, &sandbox, "second", kept).await;
    assert!(notes.iter().all(|(_, _, said)| said == kept), "{notes:?}");
    drop(hub);
    drop(sandbox);
    let sandbox = Sandbox::start(&scratch, &env).await;
    let mut hub = HubConn::connected(sandbox.port).await;
    settings.id = "settings-again".into();
    hub.send(&HubFrame::Settings(settings));
    hub.applied("settings-again").await;
    let notes = first_turn_on_the_build_there(&mut hub, &sandbox, "third", kept).await;
    assert!(notes.iter().all(|(_, _, said)| said == kept), "{notes:?}");
    assert_eq!(installs(), 1, "never tried again while it waits");
}

/// The first turn of a new Codex thread, which begins, and its thread's
/// install notes until `last`. `name`: its ids' own, as the stand-in hub
/// numbers every first turn alike.
async fn first_turn_on_the_build_there(hub: &mut HubConn, sandbox: &Sandbox, name: &str, last: &str) -> Vec<(u64, bool, String)> {
    let thread = hub.create_thread_of("codex", &format!("create-{name}")).await;
    let (_, frame) = turn(&thread, "hello").await;
    let HubFrame::StartTurn(mut start) = frame else { panic!("a turn") };
    start.id = format!("turn-{name}");
    start.message.id = format!("message-{name}");
    let id = start.id.clone();
    hub.send(&HubFrame::StartTurn(start));
    let (applied, seen) = hub.until_answered(&id).await;
    assert!(applied.ok, "the {name} turn begins on the build there: {:?}\n{}", applied.error, sandbox.log());
    hub.install_notes_until(&seen, last).await
}

/// A thread stopped while its sandbox installs its harness: the turn ends
/// at once (it never began), the install goes on, and once it is done the
/// hub hears what the node carries and the thread's "Installing …" is said
/// over with "Installed …", closed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_stopped_while_its_harness_installs_still_has_the_install_said_done() {
    let scratch = Scratch::new("sandbox-turn-install-stopped");
    let home = scratch.dir.join("home");
    let codex = home.join(".local/bin/codex");
    let sandbox = Sandbox::start(&scratch, &[("CODEX_EXECUTABLE", codex.to_str().unwrap())]).await;
    let mut hub = HubConn::connected(sandbox.port).await;
    let install = r#"sleep 4 && mkdir -p "$HOME/.local/bin" && printf '#!/bin/sh\necho codex-cli 0.0.0-test\n' > "$HOME/.local/bin/codex" && chmod +x "$HOME/.local/bin/codex""#;
    hub.send(&HubFrame::Settings(codex_settings(install)));
    hub.applied("settings-codex").await;
    let thread = hub.create_thread_of("codex", "create-codex").await;
    let (turn_id, frame) = turn(&thread, "hello").await;
    hub.send(&frame);
    let installing = hub
        .wait_for("the install's note", |frame| install_note(frame).filter(|(_, open, said)| *open && said == "Installing ChatGPT in this sandbox…").map(|(block, _, _)| block))
        .await;
    let stop = format!("interrupt:{thread}:1");
    hub.send(&HubFrame::Interrupt(ThreadOrder { id: stop.clone(), thread: thread.clone() }));
    let (applied, seen) = hub.until_answered(&turn_id).await;
    assert!(!applied.ok && applied.stopped, "stopped before it began: {applied:?}");
    assert!(!codex.exists(), "the turn's wait ended before the install did");
    assert!(!seen.iter().any(|f| f.contains("Installed ChatGPT")), "not said done before it is");
    // The install goes on, and says itself done.
    let mut carried = false;
    let closed = hub
        .wait_for("the install said done", |frame| {
            carried |= matches!(frame, NodeFrame::Carries(c) if c.harnesses.iter().any(|h| h.name == "codex" && h.installed));
            install_note(frame).filter(|(_, _, said)| said == "Installed ChatGPT in this sandbox.").map(|(block, open, _)| (block, open))
        })
        .await;
    assert_eq!(closed, (installing, false), "in place of \"Installing …\", closed");
    assert!(codex.is_file(), "installed by its own install");
    if !carried {
        hub.wait_for("what the node carries now", |frame| matches!(frame, NodeFrame::Carries(c) if c.harnesses.iter().any(|h| h.name == "codex" && h.installed)).then_some(())).await;
    }
}

/// Live: a sandbox's first Antigravity turn fetches Antigravity's server
/// itself (about 450 MB, never under the engine's 15-minute install cap),
/// says so in the thread, tells the hub, and begins.
/// `PILL_LIVE_AGY_INSTALL=1 cargo test -p pill-node --test sandbox_server -- --ignored live`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "fetches about 450 MB from google: PILL_LIVE_AGY_INSTALL=1"]
async fn live_a_sandboxs_first_antigravity_turn_installs_it_first() {
    if std::env::var_os("PILL_LIVE_AGY_INSTALL").is_none() {
        return;
    }
    let scratch = Scratch::new("sandbox-turn-agy");
    let sandbox = Sandbox::start(&scratch, &[("PILL_SYSTEM_ADAPTERS_DIR", scratch.dir.join("no-image").to_str().unwrap())]).await;
    let mut hub = HubConn::connected(sandbox.port).await;
    let text = std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../harnesses/antigravity.json")).unwrap();
    let mut table: HarnessSettings = serde_json::from_str(&text).unwrap();
    table.models.insert("default".into(), "gemini-4-neon".into());
    hub.send(&HubFrame::Settings(Settings { id: "settings-agy".into(), address: Some("https://hub.example.test".into()), harnesses: vec![table], ..Settings::default() }));
    hub.applied("settings-agy").await;
    let thread = hub.create_thread_of("antigravity", "create-agy").await;
    let (turn_id, frame) = turn(&thread, "hello").await;
    let started = Instant::now();
    hub.send(&frame);
    let mut seen = Vec::new();
    let applied = loop {
        match tokio::time::timeout(Duration::from_secs(90 * 60), hub.frames.recv()).await.expect("an answer within 90 minutes") {
            Some(NodeFrame::Applied(applied)) if applied.id == turn_id => break applied,
            Some(frame) => seen.push(serde_json::to_string(&frame).unwrap()),
            None => panic!("the connection ended"),
        }
    };
    eprintln!("the turn was answered after {:?}: ok {} {:?}", started.elapsed(), applied.ok, applied.error);
    assert!(applied.ok, "{:?}\n{}", applied.error, sandbox.log());
    let said = seen.join("\n");
    assert!(said.contains("Installing Antigravity in this sandbox"), "{said}");
    assert!(!said.contains("Couldn't install"), "{said}");
    assert!(sandbox.data.join("engine/adapters/antigravity-acp/1.5.2/.zeron-install-ok").is_file());
    assert!(!sandbox.log().contains("deadline"), "never under the engine's install cap");
}

// --- a grant taken back while a turn waits on its thread's line ----------------

/// A grant of the stand-in harness's: its token in a file of its home.
fn stand_in_grant(token: &str, revoked: bool) -> HarnessGrant {
    HarnessGrant {
        harness: STAND_IN.into(),
        account: "Stand-in Max".into(),
        version: 5,
        expires_at: None,
        files: if revoked { Vec::new() } else { vec![GrantFile { path: "{home}/.mock/token.json".into(), write: GrantWrite::Whole { body: format!("{{\"token\":\"{token}\"}}\n") } }] },
        revoked,
    }
}

/// Whether any file under `dir` holds `words`.
fn any_file_holds(dir: &std::path::Path, words: &str) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    entries.filter_map(Result::ok).any(|entry| {
        let path = entry.path();
        if path.is_dir() { any_file_holds(&path, words) } else { std::fs::read(&path).is_ok_and(|bytes| String::from_utf8_lossy(&bytes).contains(words)) }
    })
}

/// #11486 R1 through the real line of orders: a sandbox's turn, its grant
/// carried, taken and held on its thread's line (here, copying a file the
/// hub has not answered for yet) while the hub takes the grant back: once
/// its line reaches it, the turn fails saying so and its grant never
/// reaches the disk. A turn sent after the take-back writes the very same
/// grant.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_held_on_its_line_while_its_grant_is_taken_back_never_writes_it() {
    let scratch = Scratch::new("sandbox-turn-fence");
    let sandbox = Sandbox::start(&scratch, &[]).await;
    let mut hub = HubConn::connected(sandbox.port).await;
    let thread = hub.create_thread().await;

    let (id, frame) = turn(&thread, "Look at this").await;
    let HubFrame::StartTurn(mut start) = frame else { panic!("a turn") };
    start.auth = Some(TurnAuth::Account { grant: Some(stand_in_grant("tok-late", false)) });
    start.message.staged = vec![StagedAttachment {
        id: IdGen::new().id(now_ms()),
        name: "photo.png".into(),
        mime: "image/png".into(),
        sha256: "ab".repeat(32),
        size: 16,
        hub_path: "/var/lib/pill-hub/uploads/ab/photo.png".into(),
        preview_mime: None,
        preview_sha256: None,
        preview_size: None,
        preview_hub_path: None,
        native: false,
        native_is_preview: false,
        native_preview_max_bytes: None,
        original_by_path: false,
    }];
    hub.send(&HubFrame::StartTurn(start));
    // The turn holds its line, copying its file: the hub takes the grant
    // back meanwhile, and the node has carried that out once the settings
    // sent behind it are answered (the same line of orders).
    let read = hub.wait_for("the turn's file asked for", |frame| if let NodeFrame::ReadAttachment(read) = frame { Some(read.id.clone()) } else { None }).await;
    hub.send(&HubFrame::Grant(stand_in_grant("", true)));
    hub.send(&HubFrame::Settings(Settings { id: "settings-after-take-back".into(), ..Settings::default() }));
    hub.applied("settings-after-take-back").await;
    hub.send(&HubFrame::AttachmentPiece(AttachmentPiece { id: read, error: Some("the hub keeps no such file for this thread".into()), ..Default::default() }));
    let refused = hub.wait_for("the turn's answer", |frame| if let NodeFrame::Applied(applied) = frame { (applied.id == id).then(|| applied.clone()) } else { None }).await;
    assert!(!refused.ok, "{refused:?}");
    assert!(refused.error.as_deref().is_some_and(|why| why.contains("taken back before the turn started")), "{refused:?}");
    assert!(!sandbox.data.join("grants").join(format!("{STAND_IN}.json")).exists(), "no note of the grant");
    assert!(!any_file_holds(&sandbox.data.join("homes"), "tok-late"), "the grant never reached the harness's home");

    // A turn the hub sends after the take-back writes the same grant.
    let (_, frame) = turn(&thread, "Once more").await;
    let HubFrame::StartTurn(mut start) = frame else { panic!("a turn") };
    // Its own ids: the stand-in numbers every hub's first turn alike.
    let id = "turn-after-take-back".to_owned();
    start.id = id.clone();
    start.message.id = "message-after-take-back".into();
    start.auth = Some(TurnAuth::Account { grant: Some(stand_in_grant("tok-after", false)) });
    hub.send(&HubFrame::StartTurn(start));
    let answered: Applied = hub.wait_for("the next turn's answer", |frame| if let NodeFrame::Applied(applied) = frame { (applied.id == id).then(|| applied.clone()) } else { None }).await;
    assert!(answered.error.as_deref().is_none_or(|why| !why.contains("taken back")), "{answered:?}");
    assert!(sandbox.data.join("grants").join(format!("{STAND_IN}.json")).exists(), "{answered:?}\n{}", sandbox.log());
    assert!(any_file_holds(&sandbox.data.join("homes"), "tok-after"));
}

// --- nothing of a grant left on a sandbox's disk as it goes to sleep -----------

/// Whether the node's own file, or the files SQLite keeps beside it, hold
/// `words`.
fn node_file_holds(data: &std::path::Path, words: &str) -> bool {
    ["node.sqlite3", "node.sqlite3-wal", "node.sqlite3-shm"].iter().any(|name| std::fs::read(data.join(name)).is_ok_and(|bytes| String::from_utf8_lossy(&bytes).contains(words)))
}

/// N3: a sandbox's turn signed in by a grant runs and ends; the hub takes
/// the grant back and sends its sleep barrier: once the barrier is answered
/// done, no byte of the grant's token is left anywhere in the sandbox's
/// folder (the node's file and its write-ahead log, the grants' notes, the
/// harness's home, the engine's own files). The node's file never held it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sandbox_asleep_holds_no_byte_of_a_grant_its_turn_wrote() {
    const TOKEN: &str = "tok-sleep-scrub";
    let scratch = Scratch::new("sandbox-sleep-scrub");
    let sandbox = Sandbox::start(&scratch, &[]).await;
    let mut hub = HubConn::connected(sandbox.port).await;
    let thread = hub.create_thread().await;

    let (id, frame) = turn(&thread, "Hello").await;
    let HubFrame::StartTurn(mut start) = frame else { panic!("a turn") };
    start.auth = Some(TurnAuth::Account { grant: Some(stand_in_grant(TOKEN, false)) });
    hub.send(&HubFrame::StartTurn(start));
    let answered: Applied = hub.wait_for("the turn's answer", |frame| if let NodeFrame::Applied(applied) = frame { (applied.id == id).then(|| applied.clone()) } else { None }).await;
    assert!(answered.ok, "{answered:?}\n{}", sandbox.log());
    assert!(any_file_holds(&sandbox.data.join("homes"), TOKEN), "the turn wrote its grant");
    assert!(!node_file_holds(&sandbox.data, TOKEN), "the node's file never holds a grant's token");

    hub.send(&HubFrame::Grant(stand_in_grant("", true)));
    hub.send(&HubFrame::Settings(Settings { id: "sandbox-revoke:1".into(), ..Settings::default() }));
    hub.applied("sandbox-revoke:1").await;
    assert!(!any_file_holds(&sandbox.data, TOKEN), "a byte of the grant left in the sandbox's folder\n{}", sandbox.log());
    assert!(!sandbox.log().contains(TOKEN), "the grant's token in the node's log");
}

/// N3: a turn signed in by a grant, held on its thread's line (copying a
/// file the hub has not answered for yet) as the hub's sleep barrier comes:
/// once the barrier is answered done, no byte of its token is anywhere in
/// the sandbox's folder; and once its line reaches it, the turn fails
/// saying the sandbox went to sleep, its grant never written.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_held_as_its_sandbox_goes_to_sleep_leaves_no_byte_of_its_grant() {
    const TOKEN: &str = "tok-held-scrub";
    let scratch = Scratch::new("sandbox-sleep-held");
    let sandbox = Sandbox::start(&scratch, &[]).await;
    let mut hub = HubConn::connected(sandbox.port).await;
    let thread = hub.create_thread().await;

    let (id, frame) = turn(&thread, "Look at this").await;
    let HubFrame::StartTurn(mut start) = frame else { panic!("a turn") };
    start.auth = Some(TurnAuth::Account { grant: Some(stand_in_grant(TOKEN, false)) });
    start.message.staged = vec![StagedAttachment {
        id: IdGen::new().id(now_ms()),
        name: "photo.png".into(),
        mime: "image/png".into(),
        sha256: "cd".repeat(32),
        size: 16,
        hub_path: "/var/lib/pill-hub/uploads/cd/photo.png".into(),
        preview_mime: None,
        preview_sha256: None,
        preview_size: None,
        preview_hub_path: None,
        native: false,
        native_is_preview: false,
        native_preview_max_bytes: None,
        original_by_path: false,
    }];
    hub.send(&HubFrame::StartTurn(start));
    let read = hub.wait_for("the turn's file asked for", |frame| if let NodeFrame::ReadAttachment(read) = frame { Some(read.id.clone()) } else { None }).await;
    hub.send(&HubFrame::Grant(stand_in_grant("", true)));
    hub.send(&HubFrame::Settings(Settings { id: "sandbox-revoke:1".into(), ..Settings::default() }));
    hub.applied("sandbox-revoke:1").await;
    assert!(!any_file_holds(&sandbox.data, TOKEN), "a byte of the held turn's grant in the sandbox's folder\n{}", sandbox.log());

    hub.send(&HubFrame::AttachmentPiece(AttachmentPiece { id: read, error: Some("the hub keeps no such file for this thread".into()), ..Default::default() }));
    let refused = hub.wait_for("the turn's answer", |frame| if let NodeFrame::Applied(applied) = frame { (applied.id == id).then(|| applied.clone()) } else { None }).await;
    assert!(!refused.ok, "{refused:?}");
    assert!(refused.error.as_deref().is_some_and(|why| why.contains("taken back as it goes to sleep")), "{refused:?}");
    assert!(!sandbox.data.join("grants").join(format!("{STAND_IN}.json")).exists(), "no note of the grant");
    assert!(!any_file_holds(&sandbox.data, TOKEN), "the held turn never wrote its grant\n{}", sandbox.log());
    assert!(!sandbox.log().contains(TOKEN), "the grant's token in the node's log");
}
