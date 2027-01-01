//! The gateway for model requests, as the hub keeps it.
//!
//! The real program `pill-gateway`, started by the real hub. A stand-in
//! node takes the turn, the test asks as the thread's harness would,
//! and a stand-in answers at the account's address.
//!
//! The gateway's program is a package of its own: this test is given its
//! path in `PILL_GATEWAY_BIN`, or finds it built beside the hub's.

mod common;

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use pill_proto::transcript::EntryBody;
use pill_proto::wire::{ContextFrame, EntryFrame, HubFrame, LiveState, NodeFrame, Settings, StartTurn, StateFrame, TurnAuth, TurnMark, TurnOutcome, CROSS_HARNESS_HANDOFF_FEATURE, DRAINING_SLOTS_FEATURE, HOLDS_BACKGROUND_FEATURE, HUB_COMPACT_FEATURE, THREAD_ENTRY_FEATURE};
use pill_proto::ThreadId;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const QUICK: Duration = Duration::from_secs(15);
/// The account's key, as the hub's store holds it.
const KEY: &str = "the-key-of-the-account";
/// How many pieces a streamed answer comes in, and how far apart.
const PIECES: usize = 20;
const GAP: Duration = Duration::from_millis(150);

fn gateway_program() -> String {
    let path = match std::env::var_os("PILL_GATEWAY_BIN") {
        Some(path) => std::path::PathBuf::from(path),
        None => beside_hub("pill-gateway"),
    };
    assert!(path.exists(), "{}: no such program; build `pill-gateway`, or name it in PILL_GATEWAY_BIN", path.display());
    path.to_string_lossy().into_owned()
}

// --- a stand-in for an account's address --------------------------------------

/// What the account's address saw of one request.
#[derive(Clone, Debug)]
struct Seen {
    path: String,
    /// The request's head, in lower case.
    head: String,
    /// The key it came with.
    key: String,
    body: Value,
}

struct Provider {
    addr: SocketAddr,
    seen: Arc<Mutex<Vec<Seen>>>,
    task: tokio::task::JoinHandle<()>,
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|window| window == needle)
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().find_map(|line| line.strip_prefix(name).and_then(|rest| rest.strip_prefix(':'))).map(str::trim)
}

/// A provider's id for one answer, never the same twice in a run.
fn answer_id() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    format!("m{}", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
}

fn event(name: &str, data: &str) -> String {
    format!("event: {name}\ndata: {data}\n\n")
}

impl Provider {
    /// Answers every request in the `messages` format: whole, or, where the
    /// request asks for a stream, in pieces a set time apart.
    async fn start() -> Provider {
        Self::start_at("127.0.0.1:0".parse().unwrap()).await
    }

    /// The same, at an address given: one that answers again where nobody
    /// did. It lists no models: a `GET` is answered 404, as a proxy that
    /// serves only `POST /v1/messages` answers it.
    async fn start_at(at: SocketAddr) -> Provider {
        let listener = TcpListener::bind(at).await.expect("a port for the account's address");
        Self::start_listening(listener)
    }

    /// The same, at a port held for it: refused until now, listening from
    /// now, and no other test's in between.
    fn start_held(held: HeldPort) -> Provider {
        let listener = held.listen();
        listener.set_nonblocking(true).unwrap();
        Self::start_listening(TcpListener::from_std(listener).expect("a port for the account's address"))
    }

    fn start_listening(listener: TcpListener) -> Provider {
        let addr = listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let all = seen.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else { return };
                tokio::spawn(Self::serve(stream, all.clone()));
            }
        });
        Provider { addr, seen, task }
    }

    async fn serve(mut stream: TcpStream, seen: Arc<Mutex<Vec<Seen>>>) {
        let mut got: Vec<u8> = Vec::new();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            // One request: its head, then as much body as it says.
            let (head_end, length) = loop {
                if let Some(at) = find(&got, b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&got[..at]).to_ascii_lowercase();
                    let length: usize = header(&head, "content-length").and_then(|value| value.parse().ok()).unwrap_or(0);
                    if got.len() >= at + 4 + length {
                        break (at + 4, length);
                    }
                }
                match stream.read(&mut buf).await {
                    Ok(n) if n > 0 => got.extend_from_slice(&buf[..n]),
                    _ => return,
                }
            };
            let head = String::from_utf8_lossy(&got[..head_end]).to_ascii_lowercase();
            let body: Value = serde_json::from_slice(&got[head_end..head_end + length]).unwrap_or(Value::Null);
            got.drain(..head_end + length);
            let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
            let key = header(&head, "x-api-key")
                .or_else(|| header(&head, "authorization").map(|value| value.trim_start_matches("bearer ")))
                .unwrap_or_default()
                .to_owned();
            let streamed = body["stream"] == true;
            let listing = head.starts_with("get ");
            seen.lock().unwrap().push(Seen { path, head, key, body });
            let sent = if listing {
                let body = r#"{"error":"not found"}"#;
                let whole = format!("HTTP/1.1 404 Not Found\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}", body.len());
                stream.write_all(whole.as_bytes()).await
            } else if streamed {
                Self::stream(&mut stream).await
            } else {
                // Each answer its own id, as a provider's are: the usage
                // store keeps an answer once by it.
                let body = format!(r#"{{"id":"{}","type":"message","content":[{{"type":"text","text":"an answer that is nobody's business"}}],"usage":{{"input_tokens":12,"output_tokens":9}}}}"#, answer_id());
                let whole = format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}", body.len());
                stream.write_all(whole.as_bytes()).await
            };
            if sent.is_err() {
                return;
            }
        }
    }

    async fn stream(stream: &mut TcpStream) -> std::io::Result<()> {
        async fn chunk(stream: &mut TcpStream, text: &str) -> std::io::Result<()> {
            stream.write_all(format!("{:x}\r\n{text}\r\n", text.len()).as_bytes()).await?;
            stream.flush().await
        }
        stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n").await?;
        let start = format!(r#"{{"type":"message_start","message":{{"id":"{}","usage":{{"input_tokens":12,"output_tokens":1}}}}}}"#, answer_id());
        chunk(stream, &event("message_start", &start)).await?;
        for n in 0..PIECES {
            tokio::time::sleep(GAP).await;
            let delta = format!(r#"{{"type":"content_block_delta","delta":{{"type":"text_delta","text":"piece {n} of the answer. "}}}}"#);
            chunk(stream, &event("content_block_delta", &delta)).await?;
        }
        let end = r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":40}}"#;
        chunk(stream, &event("message_delta", end)).await?;
        chunk(stream, &event("message_stop", r#"{"type":"message_stop"}"#)).await?;
        stream.write_all(b"0\r\n\r\n").await?;
        stream.flush().await
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

impl Drop for Provider {
    fn drop(&mut self) {
        self.task.abort();
    }
}

// --- asking, as a harness does ------------------------------------------

/// One model request with a thread's token. Gives the status and the body
/// as far as it came; status 0 when nothing answered.
async fn ask(address: &str, token: &str, stream: bool) -> (u16, String) {
    ask_for(address, token, "a-model", stream).await
}

/// [`ask`], for the model named.
async fn ask_for(address: &str, token: &str, model: &str, stream: bool) -> (u16, String) {
    let body = format!(
        r#"{{"model":"{model}","max_tokens":64,"stream":{stream},"messages":[{{"role":"user","content":"a question that is nobody's business"}}]}}"#
    );
    ask_at(address, token, "POST /v1/messages", &body).await
}

/// A request beside a turn (a count of tokens), which a thread's post-turn
/// grace alone still serves once its turn is over.
async fn ask_beside(address: &str, token: &str) -> (u16, String) {
    ask_at(address, token, "POST /v1/messages/count_tokens", r#"{"model":"a-model","messages":[{"role":"user","content":"a question that is nobody's business"}]}"#).await
}

/// One request with a thread's token, `to` its method and path.
async fn ask_at(address: &str, token: &str, to: &str, body: &str) -> (u16, String) {
    let Ok(mut line) = TcpStream::connect(address).await else { return (0, String::new()) };
    let request = format!(
        "{to} HTTP/1.1\r\nhost: models.test\r\nauthorization: Bearer {token}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
        body.len()
    );
    if line.write_all(request.as_bytes()).await.is_err() {
        return (0, String::new());
    }
    let mut got: Vec<u8> = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    let whole = |got: &[u8], ended: bool| -> Option<(u16, String)> {
        let head_end = find(got, b"\r\n\r\n")? + 4;
        let head = String::from_utf8_lossy(&got[..head_end]).to_ascii_lowercase();
        let status: u16 = head.split(' ').nth(1)?.parse().ok()?;
        let rest = &got[head_end..];
        let done = match header(&head, "content-length").and_then(|value| value.parse::<usize>().ok()) {
            Some(length) => rest.len() >= length,
            None if header(&head, "transfer-encoding").is_some_and(|value| value.contains("chunked")) => rest.ends_with(b"0\r\n\r\n"),
            None => false,
        };
        (done || ended).then(|| (status, String::from_utf8_lossy(rest).into_owned()))
    };
    let until = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(answer) = whole(&got, false) {
            return answer;
        }
        let left = until.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, line.read(&mut buf)).await {
            Ok(Ok(n)) if n > 0 => got.extend_from_slice(&buf[..n]),
            _ => return whole(&got, true).unwrap_or((0, String::from_utf8_lossy(&got).into_owned())),
        }
    }
}

/// Asks until the answer has the status that is waited for.
async fn ask_until(address: &str, token: &str, wanted: u16, what: &str) -> String {
    ask_until_for(address, token, "a-model", wanted, what).await
}

/// [`ask_until`], for the model named.
async fn ask_until_for(address: &str, token: &str, model: &str, wanted: u16, what: &str) -> String {
    let until = Instant::now() + SOON;
    loop {
        let (status, body) = ask_for(address, token, model, false).await;
        if status == wanted {
            return body;
        }
        assert!(Instant::now() < until, "waited for {what}: the last answer was {status}: {body}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

// --- the hub's side ------------------------------------------------------------

fn turn_of(frame: &HubFrame) -> Option<StartTurn> {
    match frame {
        HubFrame::StartTurn(turn) => Some(turn.clone()),
        _ => None,
    }
}

fn settings_of(frame: &HubFrame) -> Option<Settings> {
    match frame {
        HubFrame::Settings(settings) => Some(settings.clone()),
        _ => None,
    }
}

async fn take_turn(node: &mut StandIn) -> StartTurn {
    let turn = node.until("a turn", turn_of).await;
    node.applied(&turn.id).await;
    turn
}

async fn piece(node: &mut StandIn, piece: EntryFrame) {
    node.send(&NodeFrame::Entry(piece)).await;
}

/// The gateway as the hub shows it, once it is linked and started `starts`
/// times by this hub.
fn linked(client: &mut Client, what: &str, wanted: impl Fn(&Value) -> bool) -> Value {
    wait(what, SOON, || {
        let view = client.get("gateway", json!({}));
        (view["process"]["link"]["connected"] == true && view["process"]["pid"].is_u64() && wanted(&view["process"])).then_some(view)
    })
}

/// A program that has the port `at`, once it is free.
#[cfg(unix)]
async fn takes(at: &str) -> TcpListener {
    let until = Instant::now() + SOON;
    loop {
        match TcpListener::bind(at).await {
            Ok(listener) => return listener,
            Err(err) => assert!(Instant::now() < until, "{at} never came free: {err}"),
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// The port the hub chose for its gateway, taken by another program: while
/// the hub runs and no gateway has it, and while a hub starts and finds a
/// gateway that never had it. Each time the hub moves the gateway to
/// another port, tells a connected node at once, and model requests are
/// answered there.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the gateway's program: PILL_GATEWAY_BIN, or `pill-gateway` built beside the hub's"]
async fn a_gateway_whose_port_another_program_took_is_moved_and_its_nodes_told() {
    let scratch = Scratch::new("gateway-moved");
    // The gateway, held back from starting while `hold` is there.
    let hold = scratch.dir.join("hold");
    let program = scratch.dir.join("pill-gateway");
    std::fs::write(&program, format!("#!/bin/sh\nwhile [ -e '{}' ]; do sleep 0.05; done\nexec '{}' \"$@\"\n", hold.display(), gateway_program())).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_GATEWAY", &program.to_string_lossy()), ("PILL_HUB_TICK_MS", "100")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let up = linked(&mut client, "the gateway, linked", |process| process["link"]["listeners"]["addrs"][0].is_string());
    let first = up["process"]["address"].as_str().unwrap().to_owned();
    let (node_id, node_key) = hub.pair("a machine");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    let settings = node.until("the settings", settings_of).await;
    node.applied(&settings.id).await;
    assert_eq!(settings.address, Some(format!("http://{first}")));

    // While the hub runs.
    std::fs::write(&hold, "").unwrap();
    kill_at_once(up["process"]["pid"].as_u64().unwrap());
    let other = takes(&first).await;
    std::fs::remove_file(&hold).unwrap();
    let moved = node.until("the gateway's new address", |frame| settings_of(frame).and_then(|settings| settings.address).filter(|at| *at != format!("http://{first}"))).await;
    let second = moved.trim_start_matches("http://").to_owned();
    let up = linked(&mut client, "the gateway, on its new port", |process| process["address"] == json!(second) && process["link"]["listeners"]["addrs"] == json!([second]));
    assert_eq!(std::fs::read_to_string(hub.data.join("models.addr")).unwrap(), second);
    assert_eq!(ask(&second, "a-token-nobody-was-given", false).await.0, 401, "the gateway answers at its new address");
    drop(other);

    // While a hub starts: the hub goes as its gateway is being started
    // again, held before it binds, and another program takes the port.
    std::fs::write(&hold, "").unwrap();
    kill_at_once(up["process"]["pid"].as_u64().unwrap());
    let starts = up["process"]["starts"].as_u64().unwrap();
    wait("the gateway, being started again", SOON, || (client.get("gateway", json!({}))["process"]["starts"].as_u64() > Some(starts)).then_some(()));
    hub.kill();
    let other = takes(&second).await;
    hub.start_again();
    let mut client = hub.client();
    let taken = wait("the gateway that has not bound its port, taken as it is", SOON, || Some(client.get("gateway", json!({}))["process"].clone()).filter(|process| process["adopted"] == true));
    assert_eq!(taken["address"], json!(second), "its port is taken for its own");
    std::fs::remove_file(&hold).unwrap();
    let up = linked(&mut client, "a gateway on a third port", |process| process["address"] != json!(second) && process["link"]["listeners"]["addrs"][0].is_string());
    let third = up["process"]["address"].as_str().unwrap().to_owned();
    assert_eq!(ask(&third, "a-token-nobody-was-given", false).await.0, 401);
    let (_node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    drop(other);
    hub.cli(&["gateway", "stop"]);
}

/// How many times the hub has told the gateway whose a token is changed.
fn link_changes(client: &mut Client) -> u64 {
    client.get("gateway", json!({}))["process"]["link"]["changes"].as_u64().expect("the link's count of changes")
}

/// Waits until the hub has told the gateway of a change since `before`:
/// what the gateway asks from then on is answered as the record stands.
fn told_since(client: &mut Client, before: u64, what: &str) {
    wait(what, SOON, || (link_changes(client) > before).then_some(()));
}

fn kill_at_once(pid: u64) {
    #[cfg(unix)]
    // SAFETY: a signal to a process this test's hub started.
    unsafe {
        libc::kill(pid as i32, libc::SIGKILL)
    };
    #[cfg(windows)]
    assert!(pill_hub::win_os::terminate_process(pid as u32), "the process {pid} is ended");
}

fn requests_of(client: &mut Client, thread: &str) -> Vec<Value> {
    client.get("requests", json!({ "thread": thread })).as_array().cloned().unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the gateway's program: PILL_GATEWAY_BIN, or `pill-gateway` built beside the hub's"]
async fn the_hub_starts_the_gateway_answers_it_and_keeps_it_running() {
    let scratch = Scratch::new("gateway");
    let provider = Provider::start().await;
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_GATEWAY", &gateway_program()), ("PILL_HUB_TICK_MS", "100"), ("PILL_HUB_CLIENTS", "127.0.0.1:0")]);
    let mut client = hub.client();
    client.harness("a-harness");

    // The hub starts the gateway, and the gateway dials back.
    let first = linked(&mut client, "the gateway, linked", |process| process["starts"] == 1);
    let address = first["process"]["address"].as_str().expect("where model requests are taken").to_owned();
    let first_pid = first["process"]["pid"].as_u64().unwrap();
    assert_eq!(first["process"]["adopted"], false);
    // A gateway started fresh has nothing to replace: `/healthz` says so in
    // one word, for the watchdog's probation.
    assert_eq!(first["process"]["upgrade"], "none", "{first}");
    let clients = client.get("status", json!({}))["clients_address"].as_str().expect("the clients' address").to_owned();
    let mut plain = TcpStream::connect(clients.trim_start_matches("ws://").trim_start_matches("http://").trim_end_matches('/')).await.unwrap();
    plain.write_all(b"GET /healthz HTTP/1.1\r\nhost: hub\r\nconnection: close\r\n\r\n").await.unwrap();
    let mut answer = String::new();
    plain.read_to_string(&mut answer).await.unwrap();
    let health: Value = serde_json::from_str(answer.split_once("\r\n\r\n").map(|(_, body)| body).unwrap_or_default()).unwrap_or_else(|err| panic!("{err}: {answer}"));
    assert_eq!(health["gateway_upgrade"], "none", "{health}");

    // An account like any other: a row in the record, and its key in the
    // hub's store under the name the row gives. The key comes in on
    // standard input and is shown nowhere.
    let put = hub.cli_with(&["secret", "the-account-key"], KEY);
    assert_eq!((&put["ok"], &put["result"]["version"]), (&json!(true), &json!(1)), "{put}");
    assert!(!put.to_string().contains(KEY));
    assert_eq!(client.get("secrets", json!({})), json!([{ "name": "the-account-key", "version": 1 }]));
    client.done("model.add", json!({ "name": "a-model" }));
    client.done(
        "account.add",
        json!({
            "name": "an-account", "provider": "a-provider", "kind": "key", "format": "messages",
            "address": format!("http://{}", provider.addr), "credential": "the-account-key",
            "models": { "a-model": "a-model-there" },
        }),
    );
    // The harness runs on that account: the member's choice of API provider for it, so the gateway serves
    // its requests there (an account no harness runs on serves none).
    client.done("harness.set_auth", json!({ "harness": "a-harness", "mode": "api", "provider": "an-account" }));

    // A node is told the gateway's address with each harness's settings.
    let (node_id, node_key) = hub.pair("a machine");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    let settings = node.until("the settings", settings_of).await;
    node.applied(&settings.id).await;
    assert_eq!(settings.address, Some(format!("http://{address}")));

    // Before any turn, a thread's token is not yet anybody's.
    let thread = client.created("thread.create", json!({ "title": "Ask a model", "harness": "a-harness" }));
    let id = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Ask it something" }));
    let turn = take_turn(&mut node).await;
    let token = turn.token.clone();
    let said = EntryFrame {
        entry: Some(EntryBody::Message { from: turn.message.from.clone(), text: turn.message.text.clone(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None }),
        ..text_piece(&id, 1, 1, false, "")
    };
    piece(&mut node, said).await;
    piece(&mut node, mark_piece(&id, 2, started())).await;

    // The harness's request: the thread's token in, the account's key out,
    // under the model's name at that account.
    let (status, body) = ask(&address, &token, false).await;
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("an answer that is nobody's business"), "{body}");
    let seen = provider.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!((seen[0].path.as_str(), seen[0].key.as_str()), ("/v1/messages", KEY));
    assert_eq!(seen[0].body["model"], "a-model-there");
    assert!(!seen[0].head.contains(&token), "a thread's token goes no further than the gateway");

    // The record hears which account the thread was put on, and the
    // request's record names the thread and the account.
    wait("the thread's account, in the record", QUICK, || (client.thread(&thread).0["account"]["name"] == "an-account").then_some(()));
    let records = wait("the request's record", QUICK, || Some(requests_of(&mut client, &thread)).filter(|records| records.len() == 1));
    assert_eq!((&records[0]["thread"], &records[0]["account"], &records[0]["status"]), (&json!(thread), &json!("an-account"), &json!(200)));
    assert_eq!((&records[0]["sizes"]["input"], &records[0]["sizes"]["output"]), (&json!(12), &json!(9)));
    assert!(!records[0].to_string().contains("nobody's business"), "a record holds no text of a request or an answer");

    // A token nobody was given is refused, and recorded with no thread.
    let (status, _) = ask(&address, "a-token-nobody-was-given", false).await;
    assert_eq!(status, 401);
    assert_eq!(provider.seen().len(), 1, "a refused request reaches no account");
    // The gateway hands its records over in batches, half a second apart at
    // most. One that is killed at once loses what it had not handed over, so
    // the test waits for this one before it kills.
    wait("the refused request's record", QUICK, || {
        client.get("requests", json!({})).as_array().is_some_and(|all| all.len() == 2).then_some(())
    });

    // The gateway is killed. The hub starts another at the same address,
    // and the thread is still on its account: the new one asks whose the
    // token is and is told the thread and where it is bound.
    kill_at_once(first_pid);
    let second = linked(&mut client, "another gateway", |process| process["starts"] == 2);
    let second_pid = second["process"]["pid"].as_u64().unwrap();
    assert_ne!(second_pid, first_pid);
    assert_eq!(second["process"]["address"], json!(address));
    ask_until(&address, &token, 200, "the gateway that was started again").await;
    assert_eq!(provider.seen().len(), 2);

    // The hub is killed in the middle of an answer. The gateway is not the
    // hub's to end, and the answer arrives whole.
    let streaming = tokio::spawn({
        let (address, token) = (address.clone(), token.clone());
        async move { ask(&address, &token, true).await }
    });
    wait("the answer, under way", QUICK, || (provider.seen().len() == 3).then_some(()));
    tokio::time::sleep(GAP * 3).await;
    hub.kill();
    let (status, body) = streaming.await.unwrap();
    assert_eq!(status, 200, "{body}");
    for n in 0..PIECES {
        assert!(body.contains(&format!("piece {n} of the answer. ")), "piece {n} is missing: {body}");
    }
    assert!(body.contains("message_stop"), "{body}");
    // With no hub there, a thread the gateway knows is still served.
    let (status, body) = ask(&address, &token, false).await;
    assert_eq!(status, 200, "{body}");

    // The hub is back, and takes the gateway it finds as its own. Every
    // request is in the records once, the ones made while it was away too.
    hub.start_again();
    let third = linked(&mut client, "the same gateway, taken by the hub that came back", |process| process["adopted"] == true);
    assert_eq!(third["process"]["pid"].as_u64(), Some(second_pid));
    let records = wait("every request's record", QUICK, || Some(requests_of(&mut client, &thread)).filter(|records| records.len() >= 4));
    assert_eq!(records.len(), 4, "{records:?}");
    assert!(records.iter().all(|record| record["account"] == "an-account" && record["status"] == 200), "{records:?}");
    assert!(records.iter().any(|record| record["streamed"] == true && record["sizes"]["output"] == 40), "{records:?}");
    let all = client.get("requests", json!({}));
    assert_eq!(all.as_array().map(Vec::len), Some(5), "the refused one is recorded too: {all}");
    assert!(all.as_array().unwrap().iter().any(|record| record["status"] == 401 && record["thread"].is_null()), "{all}");

    // The turn ends. A token is good for model requests only while a turn
    // is open: the gateway that served it a moment ago is told to ask
    // again, and is told the hub knows no such token.
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    piece(&mut node, text_piece(&id, 3, 2, false, "It answered.\n")).await;
    piece(&mut node, mark_piece(&id, 4, ended(TurnOutcome::Completed))).await;
    client.at_rest(&thread, 0, QUICK);
    // The token is closed when the hub has heard the record's end of the
    // turn, a moment after the row says so.
    tokio::task::block_in_place(|| {
        wait("the token, closed with the turn", QUICK, || (client.get("thread", json!({ "thread": thread }))["token_good"] == false).then_some(()))
    });
    ask_until(&address, &token, 401, "a refusal between turns, from the gateway that saw the token in the turn").await;
    eprintln!("between turns, the gateway that saw the token while the turn was open answers 401");
    // So does a gateway that first sees the token between turns.
    kill_at_once(second_pid);
    linked(&mut client, "a gateway started between turns", |process| process["starts"] == 1 && process["adopted"] == false);
    ask_until(&address, &token, 401, "a refusal between turns").await;

    // Its node says it holds work that asks the model in the background (an
    // agent of its harness's own): served, and the gateway holds the token
    // as the thread's. Then the work is over: the node's word alone closes
    // it, the gateway told to ask again and letting go of what it held.
    let state = |holds_work| NodeFrame::State(StateFrame { thread: id.clone(), state: LiveState::Warm, at: now_ms(), last_seq: 4, holds_work, holds_background: false });
    node.send(&state(true)).await;
    ask_until(&address, &token, 200, "background work, served between turns").await;
    node.send(&state(false)).await;
    let refused = ask_until(&address, &token, 401, "the work over, the gateway that held the token refuses it").await;
    assert!(refused.contains("turn_closed"), "{refused}");
    eprintln!("a node's word that its work is over closes the token at a gateway that held it");

    // The thread's next turn: the same token, good again.
    client.done("thread.send", json!({ "thread": thread, "text": "Ask it again" }));
    let again = node.until("the next turn", |frame| turn_of(frame).filter(|turn| turn.message.text == "Ask it again")).await;
    node.applied(&again.id).await;
    assert_eq!(again.token, token, "a thread keeps its token");
    ask_until(&address, &token, 200, "the token, good again in the next turn").await;

    // The thread is removed with its turn running: its token ends at the
    // gateway that held it.
    client.done("thread.remove", json!({ "thread": thread }));
    let refused = ask_until(&address, &token, 401, "a removed thread's token, refused by the gateway that held it").await;
    assert!(refused.contains("thread_ended"), "{refused}");

    // `pill-hub gateway stop` ends the gateway; a running hub starts another.
    let stopped = hub.cli(&["gateway", "stop"]);
    assert_eq!(stopped, json!({ "ok": true, "stopped": true }));
    linked(&mut client, "a gateway after it was stopped by hand", |process| process["starts"] == 2);
    node.close().await;
}

/// A thread in its first turn, served through the real gateway, its node a
/// stand-in: what the wakes below begin from.
struct InTurn {
    client: Client,
    node: StandIn,
    address: String,
    token: String,
    thread: String,
    id: ThreadId,
    hub: HubProcess,
    _provider: Provider,
    _scratch: Scratch,
}

impl InTurn {
    async fn start(name: &str) -> InTurn {
        InTurn::start_in(name, "a-harness", &[], &[]).await
    }

    /// [`InTurn::start`] in `harness`, its hub run with `env` too, its node
    /// one that says `features`.
    async fn start_in(name: &str, harness: &str, env: &[(&str, &str)], features: &[&str]) -> InTurn {
        let scratch = Scratch::new(name);
        let provider = Provider::start().await;
        let program = gateway_program();
        let mut all = vec![("PILL_HUB_GATEWAY", program.as_str()), ("PILL_HUB_TICK_MS", "100"), ("PILL_HUB_HARNESS", harness)];
        all.extend_from_slice(env);
        let hub = HubProcess::start(&scratch.dir, &all);
        let mut client = hub.client();
        client.harness(harness);
        let first = linked(&mut client, "the gateway, linked", |process| process["starts"] == 1);
        let address = first["process"]["address"].as_str().expect("where model requests are taken").to_owned();
        hub.cli_with(&["secret", "the-account-key"], KEY);
        client.done("model.add", json!({ "name": "a-model" }));
        client.done(
            "account.add",
            json!({
                "name": "an-account", "provider": "a-provider", "kind": "key", "format": "messages",
                "address": format!("http://{}", provider.addr), "credential": "the-account-key",
                "models": { "a-model": "a-model-there" },
            }),
        );
        client.done("harness.set_auth", json!({ "harness": harness, "mode": "api", "provider": "an-account" }));
        let (node_id, node_key) = hub.pair("a machine");
        let mut node = match StandIn::hello_full(&hub.address(), &node_id, &node_key, None, false, features).await {
            Greeted::Welcomed(node, _) => node,
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        };
        let thread = client.created("thread.create", json!({ "title": "Waits on a shell", "harness": harness }));
        let id = thread_id(&thread);
        client.done("thread.send", json!({ "thread": thread, "text": "Run it in the background" }));
        let token = take_turn(&mut node).await.token;
        piece(&mut node, mark_piece(&id, 1, started())).await;
        ask_until(&address, &token, 200, "served in its turn").await;
        InTurn { client, node, address, token, thread, id, hub, _provider: provider, _scratch: scratch }
    }

    /// Its node says what the thread is doing there.
    async fn says(&mut self, state: LiveState, holds_work: bool, holds_background: bool) {
        self.node.send(&NodeFrame::State(StateFrame { thread: self.id.clone(), state, at: now_ms(), last_seq: 2, holds_work, holds_background })).await;
    }

    /// Its node says it is `state`, holding nothing, its last piece `last_seq`.
    async fn says_at(&mut self, state: LiveState, last_seq: u64) {
        self.node.send(&NodeFrame::State(StateFrame { thread: self.id.clone(), state, at: now_ms(), last_seq, holds_work: false, holds_background: false })).await;
    }

    /// Its turn over on its node, as `outcome`, and in the record.
    async fn ends(&mut self, outcome: TurnOutcome) {
        piece(&mut self.node, mark_piece(&self.id, 2, ended(outcome))).await;
        self.client.at_rest(&self.thread, 0, QUICK);
    }

    /// Asks the model as its harness just woken does, ahead of its node's
    /// word: held, and served once its node says `state`.
    async fn wakes(&mut self, state: LiveState, holds_work: bool, holds_background: bool) {
        let asking = tokio::spawn({
            let (address, token) = (self.address.clone(), self.token.clone());
            async move { ask(&address, &token, false).await }
        });
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!asking.is_finished(), "held for its wake");
        self.says(state, holds_work, holds_background).await;
        let (status, body) = asking.await.unwrap();
        assert_eq!(status, 200, "{body}");
    }

    /// Refused as closed, and not held for a wake.
    async fn refused_at_once(&self, to: &str, body: &str) {
        let began = Instant::now();
        let (status, said) = ask_at(&self.address, &self.token, to, body).await;
        assert_eq!(status, 401, "{to}: {said}");
        assert!(said.contains("turn_closed"), "{to}: {said}");
        assert!(began.elapsed() < Duration::from_millis(1_000), "{to}: refused at once: {:?}", began.elapsed());
    }

    async fn close(self) {
        self.node.close().await;
        self.hub.cli(&["gateway", "stop"]);
    }
}

/// A harness whose background shell ended wakes by itself and asks the model
/// some 10 ms later, before its node's word of it is at the hub: the request
/// is held at the hub until that word comes, and served, through the real
/// gateway. With no shell left running, a request between turns is refused
/// at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the gateway's program: PILL_GATEWAY_BIN, or `pill-gateway` built beside the hub's"]
async fn a_wakes_first_request_sent_before_its_nodes_word_is_served() {
    let mut w = InTurn::start("gateway-wake-shell").await;
    w.ends(TurnOutcome::Completed).await;

    // Nothing left running: refused, and not held for a wake.
    w.says(LiveState::Warm, false, false).await;
    let refused = ask_until(&w.address, &w.token, 401, "between turns").await;
    assert!(refused.contains("turn_closed"), "{refused}");
    let began = Instant::now();
    assert_eq!(ask(&w.address, &w.token, false).await.0, 401);
    assert!(began.elapsed() < Duration::from_millis(1_000), "refused at once: {:?}", began.elapsed());

    // A shell left running: still closed, and its wake's first request,
    // ahead of the node's word, is held.
    w.says(LiveState::Warm, false, true).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(w.client.get("thread", json!({ "thread": w.thread }))["token_good"], false, "a shell opens nothing");
    w.wakes(LiveState::Warm, true, true).await;
    w.close().await;
}

/// The same once the turn's grace is over: a shell that runs on past
/// `POST_TURN_SIDE_GRACE_MS` leaves its thread closed to a request beside
/// the turn too, and its wake's first request is held and served all the
/// same. The model list, which no wake asks for, is refused at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "waits out the post-turn grace (60 s); needs the gateway's program: PILL_GATEWAY_BIN, or `pill-gateway` built beside the hub's"]
async fn a_wakes_first_request_past_the_post_turn_grace_is_served() {
    let grace = Duration::from_millis(pill_hub::tokens::POST_TURN_SIDE_GRACE_MS);
    let mut w = InTurn::start("gateway-wake-late").await;
    let over = Instant::now();
    w.ends(TurnOutcome::Completed).await;
    w.says(LiveState::Warm, false, true).await;

    // In its grace a request beside the turn is served; once that is
    // refused, the grace is over and the thread is closed to everything.
    let (status, body) = ask_beside(&w.address, &w.token).await;
    assert_eq!(status, 200, "in its grace: {body}");
    let refused = loop {
        let (status, body) = ask_beside(&w.address, &w.token).await;
        if status != 200 {
            assert_eq!(status, 401, "{body}");
            break body;
        }
        assert!(over.elapsed() < grace + Duration::from_secs(30), "its grace never ended");
        // Its line is read meanwhile, as a node's is.
        let _ = w.node.next(Duration::from_secs(1)).await;
    };
    assert!(refused.contains("turn_closed"), "{refused}");
    assert!(over.elapsed() >= grace, "its grace ended early: {:?}", over.elapsed());

    w.refused_at_once("GET /v1/models", "").await;
    w.wakes(LiveState::Running, false, false).await;
    w.close().await;
}

/// A turn the member stops leaves no grace, and a shell it began may run on
/// all the same: that shell's wake is held for and served as any other's.
/// With none left running, a request is refused at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the gateway's program: PILL_GATEWAY_BIN, or `pill-gateway` built beside the hub's"]
async fn a_shell_that_outlives_a_stop_wakes_its_thread() {
    let mut w = InTurn::start("gateway-wake-stopped").await;
    w.says(LiveState::Running, false, true).await;
    w.client.done("thread.interrupt", json!({ "thread": w.thread }));
    let id = w.id.clone();
    w.node.until("the stop", |frame| matches!(frame, HubFrame::Interrupt(order) if order.thread == id).then_some(())).await;
    w.ends(TurnOutcome::Interrupted).await;

    // Its shells gone with it: nothing to wait for.
    w.says(LiveState::Warm, false, false).await;
    let refused = ask_until(&w.address, &w.token, 401, "stopped").await;
    assert!(refused.contains("turn_closed"), "{refused}");
    w.refused_at_once("POST /v1/messages/count_tokens", r#"{"model":"a-model","messages":[]}"#).await;

    // One left running: closed, and its wake is held for.
    w.says(LiveState::Warm, false, true).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(w.client.get("thread", json!({ "thread": w.thread }))["token_good"], false, "a shell opens nothing");
    w.wakes(LiveState::Running, false, false).await;
    w.close().await;
}

/// A node that takes the hub's handoffs and keeps slots draining (NH-3):
/// every turn runs on its slot's own lease token. `live`: the turns it
/// says it still runs.
async fn draining_node(address: &str, id: &str, key: &str, live: Option<&[ThreadId]>) -> StandIn {
    let features: &[&str] = &["durable_steer", THREAD_ENTRY_FEATURE, CROSS_HARNESS_HANDOFF_FEATURE, DRAINING_SLOTS_FEATURE];
    match StandIn::hello_full(address, id, key, live, false, features).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    }
}

/// NH-3 across a hub restart (#36550): a draining node's processes hold
/// their slots' lease tokens, which live in the hub's memory alone. The
/// hub is killed with a turn running and started again; the gateway it
/// adopts names the running slot's token in its hello before the node is
/// back. The hub knows it at once (its foreground lease put back as it
/// starts): served throughout, never refused as no thread's (and cached
/// so). An idle thread's slot token is refused as closed between turns,
/// never as no thread's, though the thread was handed to another harness
/// before the restart: its slot is the harness its process runs in, never
/// the target not started yet. The node back, the running turn goes on
/// served, and the idle thread's next turn, back in its harness, runs on
/// the same slot token, served.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the gateway's program: PILL_GATEWAY_BIN, or `pill-gateway` built beside the hub's"]
async fn a_draining_slots_token_is_served_across_a_hub_restart_before_its_node_is_back() {
    let scratch = Scratch::new("gateway-slot-restart");
    let provider = Provider::start().await;
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_GATEWAY", &gateway_program()), ("PILL_HUB_TICK_MS", "100"), ("PILL_HUB_HARNESS", "a-harness")]);
    let mut client = hub.client();
    client.harness("a-harness");
    client.harness("b-harness");
    let first = linked(&mut client, "the gateway, linked", |process| process["starts"] == 1);
    let address = first["process"]["address"].as_str().expect("where model requests are taken").to_owned();
    hub.cli_with(&["secret", "the-account-key"], KEY);
    client.done("model.add", json!({ "name": "a-model" }));
    client.done(
        "account.add",
        json!({
            "name": "an-account", "provider": "a-provider", "kind": "key", "format": "messages",
            "address": format!("http://{}", provider.addr), "credential": "the-account-key",
            "models": { "a-model": "a-model-there" },
        }),
    );
    for harness in ["a-harness", "b-harness"] {
        client.done("harness.set_auth", json!({ "harness": harness, "mode": "api", "provider": "an-account" }));
    }
    let (node_id, node_key) = hub.pair("a draining machine");
    let mut node = draining_node(&hub.address(), &node_id, &node_key, None).await;

    // An idle thread: one turn on its slot's lease, run to its end.
    let idle = client.created("thread.create", json!({ "title": "Idle", "harness": "a-harness" }));
    let idle_id = thread_id(&idle);
    client.done("thread.send", json!({ "thread": idle, "text": "Ask once" }));
    let turn = take_turn(&mut node).await;
    assert_eq!(turn.slot_id.as_deref(), Some("fg:a-harness"), "a turn on its slot");
    let idle_token = turn.token.clone();
    piece(&mut node, mark_piece(&idle_id, 1, started())).await;
    ask_until(&address, &idle_token, 200, "the idle thread's slot, served in its turn").await;
    piece(&mut node, mark_piece(&idle_id, 2, ended(TurnOutcome::Completed))).await;
    client.at_rest(&idle, 0, QUICK);
    let refused = ask_until(&address, &idle_token, 401, "the idle thread's slot, closed between turns").await;
    assert!(refused.contains("turn_closed"), "{refused}");
    // Handed to b between turns: its row names b, though its process (and
    // `runs_on`) is still a's until its next turn starts.
    client.done("thread.handoff", json!({ "thread": idle, "model": "a-model", "harness": "b-harness" }));
    assert_eq!(client.thread(&idle).0["harness"], "b-harness");

    // A running thread: its turn on its slot's lease, still open, the
    // gateway holding the token as the thread's.
    let running = client.created("thread.create", json!({ "title": "Running", "harness": "a-harness" }));
    let running_id = thread_id(&running);
    client.done("thread.send", json!({ "thread": running, "text": "Work on" }));
    let turn = take_turn(&mut node).await;
    assert_eq!(turn.slot_id.as_deref(), Some("fg:a-harness"));
    let token = turn.token.clone();
    assert_ne!(token, idle_token, "a token per thread's slot");
    piece(&mut node, mark_piece(&running_id, 1, started())).await;
    ask_until(&address, &token, 200, "the running slot, served").await;

    // The hub is killed mid-turn and started again; its node is not back.
    // The gateway it adopts names the running slot's token in its hello.
    hub.kill();
    drop(node);
    hub.start_again();
    linked(&mut client, "the gateway, adopted by the hub that came back", |process| process["adopted"] == true);
    // Long past the gateway's answer to its hello and its negative cache
    // of a token the hub calls no thread's (1 s): served throughout.
    let until = Instant::now() + Duration::from_secs(4);
    while Instant::now() < until {
        let (status, body) = ask(&address, &token, false).await;
        assert!(!body.contains("unknown_token"), "the running slot refused as no thread's before its node is back: {status}: {body}");
        assert_eq!(status, 200, "the running slot, served before its node is back: {body}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    // The idle thread's slot, first seen by the gateway now: closed between
    // turns, never no thread's. Its row names b; its slot is a's, the
    // harness its process runs in (`runs_on` over the row's target).
    assert_eq!(client.thread(&idle).0["harness"], "b-harness", "the target not started yet, kept across the restart");
    let (status, body) = ask(&address, &idle_token, false).await;
    assert_eq!(status, 401, "{body}");
    assert!(body.contains("turn_closed") && !body.contains("unknown_token"), "the slot of the harness its process runs in: {body}");

    // The node is back, still running the turn: the slot goes on served.
    let mut node = draining_node(&hub.address(), &node_id, &node_key, Some(std::slice::from_ref(&running_id))).await;
    ask_until(&address, &token, 200, "the running slot, served once its node is back").await;
    let (status, body) = ask(&address, &token, false).await;
    assert_eq!(status, 200, "{body}");

    // The idle thread back in a, its next turn: the same slot, the same
    // token its process holds, served.
    client.done("thread.handoff", json!({ "thread": idle, "model": "a-model", "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": idle, "text": "Ask again" }));
    let next = node.until("the idle thread's next turn", |frame| turn_of(frame).filter(|turn| turn.thread == idle_id)).await;
    node.applied(&next.id).await;
    assert_eq!(next.slot_id.as_deref(), Some("fg:a-harness"));
    assert_eq!(next.token, idle_token, "the slot's token, as before the restart");
    piece(&mut node, mark_piece(&idle_id, 3, started())).await;
    ask_until(&address, &idle_token, 200, "the idle thread's slot, served in its next turn").await;
    node.close().await;
    hub.cli(&["gateway", "stop"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the gateway's program: PILL_GATEWAY_BIN, or `pill-gateway` built beside the hub's"]
async fn a_reach_set_in_the_middle_of_a_turn_reaches_the_gateway_at_once() {
    let scratch = Scratch::new("gateway-reach");
    let provider = Provider::start().await;
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_GATEWAY", &gateway_program()), ("PILL_HUB_TICK_MS", "100")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let first = linked(&mut client, "the gateway, linked", |process| process["starts"] == 1);
    let address = first["process"]["address"].as_str().expect("where model requests are taken").to_owned();
    hub.cli_with(&["secret", "the-account-key"], KEY);
    client.done("model.add", json!({ "name": "a-model" }));
    client.done(
        "account.add",
        json!({
            "name": "an-account", "provider": "a-provider", "kind": "key", "format": "messages",
            "address": format!("http://{}", provider.addr), "credential": "the-account-key",
            "models": { "a-model": "a-model-there" },
        }),
    );
    // The harness runs on that account: the member's choice of API provider for it, so the gateway serves
    // its requests there (an account no harness runs on serves none).
    client.done("harness.set_auth", json!({ "harness": "a-harness", "mode": "api", "provider": "an-account" }));
    let (node_id, node_key) = hub.pair("a machine");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    let settings = node.until("the settings", settings_of).await;
    node.applied(&settings.id).await;

    // A thread outside projects, its turn open, not yet on any account.
    let thread = client.created("thread.create", json!({ "title": "Ask a model", "harness": "a-harness" }));
    let id = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Ask it something" }));
    let turn = take_turn(&mut node).await;
    let token = turn.token.clone();
    piece(&mut node, mark_piece(&id, 1, started())).await;
    assert!(client.thread(&thread).0["account"].is_null());

    // The account is kept from it while its turn is open: the hub tells the
    // gateway at once, and the thread's next request reaches no account.
    // The first request waits for the hub to have told it (B50 R10): asked
    // before the hub seated the thread anew, the gateway would be answered
    // from the reach before, served, and the provider would see it.
    let account = json!({ "kind": "account", "account": "an-account" });
    let told = link_changes(&mut client);
    client.done("reach.set", json!({ "target": account, "reach": { "projects": { "kind": "none" }, "threads": { "kind": "none" } } }));
    told_since(&mut client, told, "the gateway, told of the reach");
    let body = ask_until(&address, &token, 403, "a request out of reach, after the reach was set").await;
    assert!(body.contains("out_of_reach"), "{body}");
    assert!(provider.seen().is_empty(), "a request out of reach reaches no account");

    // Everywhere again: the same turn's request is served.
    let told = link_changes(&mut client);
    client.done("reach.set", json!({ "target": account, "reach": {} }));
    told_since(&mut client, told, "the gateway, told of the reach");
    ask_until(&address, &token, 200, "a request within reach again").await;
    wait("the thread's account, in the record", QUICK, || (client.thread(&thread).0["account"]["name"] == "an-account").then_some(()));

    // Now on it and running, the thread is never moved under itself: the
    // reach is refused, even forced, and the gateway still serves it.
    let refused = client
        .cmd("reach.set", json!({ "target": account, "reach": { "projects": { "kind": "none" }, "threads": { "kind": "none" } }, "force": true }))
        .unwrap_err();
    assert!(refused.to_string().contains("running there now"), "{refused}");
    ask_until(&address, &token, 200, "a request on the account it is on").await;
    node.close().await;
}

/// What the gateway withholds from a harness on a provider is worked out
/// from the models' rows too, and reaches it as soon as one changes, with
/// no account's row changed: a GPT model on a shared provider is refused
/// to Claude Code (another maker's harness) until the member gives the
/// model a name for Claude Code, served from then on, and refused again
/// once its names leave Claude Code out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the gateway's program: PILL_GATEWAY_BIN, or `pill-gateway` built beside the hub's"]
async fn a_models_names_reach_the_gateway_with_no_accounts_row_changed() {
    let scratch = Scratch::new("gateway-withheld");
    let provider = Provider::start().await;
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_GATEWAY", &gateway_program()), ("PILL_HUB_TICK_MS", "100")]);
    let mut client = hub.client();
    client.harness("claude-code");
    client.harness("opencode");
    let first = linked(&mut client, "the gateway, linked", |process| process["starts"] == 1);
    let address = first["process"]["address"].as_str().expect("where model requests are taken").to_owned();
    client.done(
        "api_provider.add",
        json!({ "name": "Shared", "preset": "custom", "base_url": format!("http://{}", provider.addr), "wire": "anthropic",
                "models": { "glm-5.3": "glm-5.3-there", "gpt-6-luna": "gpt-6-luna-there" }, "harnesses": ["claude-code"], "verify": false, "key": KEY }),
    );
    let (node_id, node_key) = hub.pair("a machine");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    let settings = node.until("the settings", settings_of).await;
    node.applied(&settings.id).await;

    // A Claude Code thread on the provider's open model, its turn open.
    let thread = client.created("thread.create", json!({ "title": "Ask a model", "harness": "claude-code", "model": "glm-5.3" }));
    let id = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Ask it something" }));
    let turn = take_turn(&mut node).await;
    let token = turn.token.clone();
    piece(&mut node, mark_piece(&id, 1, started())).await;
    ask_until_for(&address, &token, "glm-5.3", 200, "the thread's own model").await;

    // GPT is withheld from Claude Code there: refused, and the refusal
    // names the harness.
    let body = ask_until_for(&address, &token, "gpt-6-luna", 404, "GPT, withheld from Claude Code").await;
    assert!(body.contains("no_such_model") && body.contains("to the harness `claude-code`"), "{body}");
    let account_rev = |client: &mut Client| client.get("row", json!({ "kind": "account", "id": "Shared" }))["row"]["rev"].clone();
    let before = account_rev(&mut client);
    assert!(before.is_u64(), "the provider's row: {before}");

    // The member names it for Claude Code: the model's row alone changes,
    // and the gateway serves it.
    let named = |harnesses: &[&str]| json!({ "model": "gpt-6-luna", "names": { "harnesses": harnesses.iter().map(|h| json!({ "harness": h, "name": "gpt-6-luna" })).collect::<Vec<_>>(), "providers": [] } });
    client.done("model.update", named(&["claude-code"]));
    ask_until_for(&address, &token, "gpt-6-luna", 200, "GPT, named for Claude Code").await;
    assert_eq!(account_rev(&mut client), before, "no account's row changed");
    assert!(provider.seen().iter().any(|seen| seen.body["model"] == "gpt-6-luna-there"), "sent as the provider serves it");

    // Its names leave Claude Code out again: withheld again.
    client.done("model.update", named(&["opencode"]));
    ask_until_for(&address, &token, "gpt-6-luna", 404, "GPT, its names leaving Claude Code out").await;
    node.close().await;
}

/// A provider's token endpoint on a local port: answers every renewal with
/// `answer`, and hands back the bodies it was sent.
async fn token_endpoint(answer: &'static str) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1/oauth/token", listener.local_addr().unwrap());
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let seen = bodies.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else { return };
            let mut got = Vec::new();
            let mut buf = vec![0u8; 8192];
            let body = loop {
                if let Some(at) = find(&got, b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&got[..at]).to_ascii_lowercase();
                    let length: usize = header(&head, "content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
                    if got.len() >= at + 4 + length {
                        break String::from_utf8_lossy(&got[at + 4..at + 4 + length]).into_owned();
                    }
                }
                match stream.read(&mut buf).await {
                    Ok(n) if n > 0 => got.extend_from_slice(&buf[..n]),
                    _ => return,
                }
            };
            seen.lock().unwrap().push(body);
            let reply = format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len());
            let _ = stream.write_all(reply.as_bytes()).await;
        }
    });
    (url, bodies)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the gateway's program: PILL_GATEWAY_BIN, or `pill-gateway` built beside the hub's"]
async fn a_claude_subscription_the_hub_holds_runs_its_turns_on_a_grant_renewed_first_and_never_through_the_gateway() {
    const PLAN: &str = "Claude Max";
    let scratch = Scratch::new("gateway-held");
    let provider = Provider::start().await;
    let (token_url, renewals) = token_endpoint(r#"{"access_token":"fresh-token","refresh_token":"r-2","expires_in":3600}"#).await;
    // The tests' token endpoint is on this machine, so the hub is told it may renew there.
    let hub = HubProcess::start(
        &scratch.dir,
        &[
            ("PILL_HUB_GATEWAY", &gateway_program()),
            ("PILL_HUB_TICK_MS", "100"),
            ("PILL_HUB_TOKEN_HOSTS", "127.0.0.1"),
            // The hub's own look at the subscription's usage and models goes to the same stand-in: kept off for
            // the test's life, so what the stand-in sees is the gateway's alone.
            ("PILL_HUB_QUOTA_LOOK_MS", "3600000"),
        ],
    );
    let mut client = hub.client();
    client.harness("claude-code");
    let first = linked(&mut client, "the gateway, linked", |process| process["starts"] == 1);
    let address = first["process"]["address"].as_str().expect("where model requests are taken").to_owned();

    // A Claude subscription the hub holds, added under the format's other name: kept as the gateway's own
    // format. Its pasted token has lapsed.
    client.done("model.add", json!({ "name": "a-model" }));
    client.done(
        "account.add",
        json!({
            "name": PLAN, "provider": "anthropic", "kind": "sign_in", "plan": "Max", "format": "anthropic",
            "address": format!("http://{}", provider.addr), "models": { "a-model": "a-model-there" },
        }),
    );
    let row = client.get("row", json!({ "kind": "account", "id": PLAN }))["row"].clone();
    assert_eq!((&row["format"], &row["serves"]["kind"]), (&json!("messages"), &json!("any")), "{row}");
    client.done("account.sign_in", json!({ "account": PLAN }));
    let pasted = json!({ "claudeAiOauth": { "accessToken": "lapsed-token", "refreshToken": "r-1", "expiresAt": 1_000_i64 } }).to_string();
    client.done("account.finish_sign_in", json!({ "account": PLAN, "pasted": pasted, "token_url": token_url }));
    wait("the sign-in, done", QUICK, || (client.get("row", json!({ "kind": "sign_in", "id": PLAN }))["row"]["state"] == "done").then_some(()));

    // A thread's turn on a node: Claude Code runs on its own account, the subscription, straight to its
    // provider. The hub renews the lapsed token at the provider's token endpoint first and hands the node a
    // grant of the new access token alone: the refresh tokens stay the hub's.
    let (node_id, node_key) = hub.pair("a machine");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    let settings = node.until("the settings", settings_of).await;
    node.applied(&settings.id).await;
    let thread = client.created("thread.create", json!({ "title": "Ask a model", "harness": "claude-code" }));
    let id = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Ask it something" }));
    let turn = take_turn(&mut node).await;
    let token = turn.token.clone();
    let Some(TurnAuth::Account { grant: Some(grant) }) = turn.auth.clone() else { panic!("a turn on the subscription's grant: {:?}", turn.auth) };
    assert_eq!((grant.harness.as_str(), grant.account.as_str(), grant.revoked), ("claude-code", PLAN, false));
    let written = serde_json::to_string(&grant.files).unwrap();
    assert!(written.contains("fresh-token"), "the grant carries the renewed access token: {grant:?}");
    for kept in ["lapsed-token", "r-1", "r-2"] {
        assert!(!written.contains(kept), "`{kept}` is never handed to a node: {grant:?}");
    }
    let renewed = renewals.lock().unwrap().clone();
    assert_eq!(renewed.len(), 1, "{renewed:?}");
    let sent: Value = serde_json::from_str(&renewed[0]).unwrap();
    assert_eq!((&sent["grant_type"], &sent["refresh_token"]), (&json!("refresh_token"), &json!("r-1")));
    // The renewal is a newer version of its secret, and the subscription stays signed in.
    assert_eq!(client.get("secrets", json!({})), json!([{ "name": "account:Claude Max", "version": 2 }]));
    assert_eq!(client.get("row", json!({ "kind": "account", "id": PLAN }))["row"]["state"], "ok");
    let said = EntryFrame {
        entry: Some(EntryBody::Message { from: turn.message.from.clone(), text: turn.message.text.clone(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None }),
        ..text_piece(&id, 1, 1, false, "")
    };
    piece(&mut node, said).await;
    piece(&mut node, mark_piece(&id, 2, started())).await;

    // The gateway is a passthrough for API providers' keys alone: a request with the thread's token while
    // its turn is open is known (no 401), but no account serves it, as a sign-in is never picked; nothing
    // reaches the subscription's address.
    let (status, body) = ask(&address, &token, false).await;
    assert_eq!(status, 404, "a sign-in is never picked: {body}");
    assert!(body.contains(r#""code":"no_such_model""#) && body.contains(r#""origin":"gateway""#), "{body}");
    assert!(provider.seen().is_empty(), "nothing of a sign-in's is sent through the gateway: {:?}", provider.seen());
    node.close().await;
}

// --- a Google sign-in the hub keeps ------------------------------------------

/// A Google sign-in is never added, changed or signed in at a format its
/// token is not spoken in, or at an address that is not Google's: its token
/// could otherwise leave as a key for whatever the address names. Needs no
/// gateway: the hub refuses before anything is kept or sent.
#[test]
fn a_google_sign_in_is_never_pointed_at_another_format_or_another_host() {
    let scratch = Scratch::new("google-pinned");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.done("model.add", json!({ "name": "gemini-2.5-pro" }));
    let models = json!({ "gemini-2.5-pro": "gemini-2.5-pro" });
    for provider in ["google-antigravity", "antigravity"] {
        for (format, address) in [
            ("messages", "https://evil.example"),
            ("messages", ""),
            ("anthropic", "https://cloudcode-pa.googleapis.com"),
            ("gemini", "https://evil.example"),
            ("gemini", "http://cloudcode-pa.googleapis.com"),
            ("gemini", "https://cloudcode-pa.googleapis.com.evil.example"),
            ("gemini", "https://cloudcode-pa.googleapis.com:8443"),
            ("gemini", "http://10.0.0.1"),
        ] {
            let name = format!("{provider}-bad");
            let refused = client
                .cmd("account.add", json!({ "name": name, "provider": provider, "kind": "sign_in", "format": format, "address": address, "models": models }))
                .expect_err(&format!("{provider} at {format} {address} was taken"));
            assert!(client.get("row", json!({ "kind": "account", "id": name }))["row"].is_null(), "{refused}");
        }
    }
    // Its own format and address: taken, and its sign-in started.
    // Gemini CLI's own sign-in is no longer supported, at any format or address.
    for provider in ["google-gemini-cli", "gemini-cli"] {
        let refused = client.cmd("account.add", json!({ "name": "retired", "provider": provider, "kind": "sign_in", "format": "", "address": "", "models": models })).expect_err(provider);
        assert!(refused.to_string().contains("no longer supported"), "{provider}: {refused}");
    }
    client.done("account.add", json!({ "name": "gc", "provider": "google-antigravity", "kind": "sign_in", "format": "", "address": "", "models": models }));
    for (field, value) in [("format", "messages"), ("address", "https://evil.example"), ("address", "http://cloudcode-pa.googleapis.com")] {
        let refused = client.cmd("account.update", json!({ "account": "gc", field: value })).expect_err(&format!("{field} {value} was taken"));
        let row = client.get("row", json!({ "kind": "account", "id": "gc" }))["row"].clone();
        assert_eq!((&row["format"], &row["address"]), (&json!("gemini"), &json!("https://daily-cloudcode-pa.googleapis.com")), "{refused} {row}");
    }
    let started = client.done("account.sign_in", json!({ "account": "gc" }));
    assert_eq!(started["output"]["kind"], "sign_in_link", "{started}");

    // The address a browser landed on, pasted where no sign-in is under way for the account: never kept as a
    // token, and the member told to start again.
    client.done("account.add", json!({ "name": "gc-lapsed", "provider": "claude", "kind": "sign_in", "format": "", "address": "", "models": {} }));
    let landed = "http://127.0.0.1:8085/?state=gone&code=4/0Ab-lapsed&scope=x";
    let refused = client.cmd("account.finish_sign_in", json!({ "account": "gc-lapsed", "pasted": landed })).expect_err("a lapsed sign-in's address was taken");
    assert!(refused.to_string().contains("the sign-in timed out; start the sign-in again"), "{refused}");
    assert_ne!(client.get("row", json!({ "kind": "sign_in", "id": "gc-lapsed" }))["row"]["state"], "done");

    // Names that begin `signin:` are the hub's sign-in flows' own: no member's secret or credential is named so,
    // or the upkeep would let go of it with the flows.
    let refused = client.ask(json!({ "do": "secret", "name": "signin:mine", "value": "a value" }));
    assert_ne!(refused["ok"], true, "{refused}");
    let refused = client.ask(json!({ "do": "secret", "name": "signin:gc", "drop": true }));
    assert_ne!(refused["ok"], true, "a flow is not the member's to drop: {refused}");
    assert!(client.ask(json!({ "do": "secret", "name": "mine", "value": "a value" }))["ok"] == true);
    let refused = client.cmd("account.add", json!({ "name": "k", "provider": "north", "kind": "key", "format": "messages", "address": "https://x.example", "credential": "signin:gc", "models": {} }));
    assert!(refused.is_err(), "{refused:?}");
    let refused = client.cmd("account.update", json!({ "account": "gc", "credential": "signin:gc" }));
    assert!(refused.is_err(), "{refused:?}");
}

/// The usage events of a thread's requests, oldest first: each with its
/// turn and why that turn woke, read from the hub's usage store as it is.
fn usage_events(data: &std::path::Path, thread: &str) -> Vec<(Option<String>, Option<String>)> {
    let Ok(db) = rusqlite::Connection::open_with_flags(data.join("usage.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY) else { return Vec::new() };
    let _ = db.busy_timeout(Duration::from_secs(5));
    let Ok(mut stmt) = db.prepare("SELECT turn, wake_cause FROM usage_event WHERE thread = ?1 ORDER BY at_ms, id") else { return Vec::new() };
    stmt.query_map([thread], |row| Ok((row.get(0)?, row.get(1)?))).map(|rows| rows.filter_map(Result::ok).collect()).unwrap_or_default()
}

/// Token Efficiency Fix 1 (N4), end to end through the gateway: a turn a
/// job's end woke asks the model through the gateway, and its usage is kept
/// with that turn and why it woke (`job_ended`), counted so by the wake
/// diagnostics. The thread's next turn, the member's, is told to the
/// gateway afresh: its usage is kept with the new turn and says a member
/// woke it, nothing of the turn before it carried over. A turn the node
/// then begins by itself on Claude Code says Claude Code woke itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the gateway's program: PILL_GATEWAY_BIN, or `pill-gateway` built beside the hub's"]
async fn a_turn_a_jobs_end_woke_keeps_why_with_its_usage_and_the_next_turn_does_not() {
    let scratch = Scratch::new("gateway-wake");
    let provider = Provider::start().await;
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_GATEWAY", &gateway_program()), ("PILL_HUB_TICK_MS", "100")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let first = linked(&mut client, "the gateway, linked", |process| process["starts"] == 1);
    let address = first["process"]["address"].as_str().expect("where model requests are taken").to_owned();
    hub.cli_with(&["secret", "the-account-key"], KEY);
    client.done("model.add", json!({ "name": "a-model" }));
    client.done(
        "account.add",
        json!({
            "name": "an-account", "provider": "a-provider", "kind": "key", "format": "messages",
            "address": format!("http://{}", provider.addr), "credential": "the-account-key",
            "models": { "a-model": "a-model-there" },
        }),
    );
    client.done("harness.set_auth", json!({ "harness": "a-harness", "mode": "api", "provider": "an-account" }));
    let (node_id, node_key) = hub.pair("a machine");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    let settings = node.until("the settings", settings_of).await;
    node.applied(&settings.id).await;

    // A job of the thread's ends (it fails before it starts: the thread is
    // on no machine yet), and its end wakes the thread.
    let thread = client.created("thread.create", json!({ "title": "Build it", "harness": "a-harness" }));
    let id = thread_id(&thread);
    let job = client.created("job.start", json!({ "thread": thread, "command": "cargo build", "notify_on_end": true }));
    let woke = take_turn(&mut node).await;
    assert!(woke.message.text.contains(&job), "the turn its end woke: {}", woke.message.text);
    let token = woke.token.clone();
    let said = EntryFrame {
        entry: Some(EntryBody::Message { from: woke.message.from.clone(), text: woke.message.text.clone(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None }),
        ..text_piece(&id, 1, 1, false, "")
    };
    piece(&mut node, said).await;
    piece(&mut node, mark_piece(&id, 2, started())).await;
    let woke_turn = wait("the woken turn, open in the record", QUICK, || client.thread(&thread).0["turn"].as_str().map(str::to_owned));
    ask_until(&address, &token, 200, "a model request in the turn a job's end woke").await;
    piece(&mut node, text_piece(&id, 3, 2, false, "It failed early.\n")).await;
    piece(&mut node, mark_piece(&id, 4, ended(TurnOutcome::Completed))).await;
    client.at_rest(&thread, 0, QUICK);

    // The member's turn next, with the same token.
    client.done("thread.send", json!({ "thread": thread, "text": "Ask it again" }));
    let again = node.until("the member's turn", |frame| turn_of(frame).filter(|turn| turn.message.text == "Ask it again")).await;
    node.applied(&again.id).await;
    assert_eq!(again.token, token, "a thread keeps its token");
    piece(&mut node, mark_piece(&id, 5, started())).await;
    let members_turn = wait("the member's turn, open in the record", QUICK, || client.thread(&thread).0["turn"].as_str().filter(|turn| *turn != woke_turn).map(str::to_owned));
    ask_until(&address, &token, 200, "a model request in the member's turn").await;
    piece(&mut node, mark_piece(&id, 6, ended(TurnOutcome::Completed))).await;
    client.at_rest(&thread, 4, QUICK);

    // Then a turn the node begins by itself on Claude Code, with no member
    // waiting (Claude Code waking itself when its background work is done):
    // the record makes it a turn, and its usage says so (5.1b).
    let own = TurnMark::Started { harness: Some("claude-code".into()), model: None, member: false, grant: None, turn_id: None };
    piece(&mut node, mark_piece(&id, 7, own)).await;
    let own_turn = wait("the node's own turn, open in the record", QUICK, || {
        client.thread(&thread).0["turn"].as_str().filter(|turn| *turn != woke_turn && *turn != members_turn).map(str::to_owned)
    });
    ask_until(&address, &token, 200, "a model request in the turn the node began").await;
    piece(&mut node, mark_piece(&id, 8, ended(TurnOutcome::Completed))).await;
    client.at_rest(&thread, 6, QUICK);

    // Each turn's usage, kept with it: the woken turn's says why it woke,
    // the member's that a member woke it (nothing of the turn before it
    // carried over), the node's own that Claude Code woke itself; and no
    // event is left without its turn.
    let events = wait("the three turns' usage, kept with why each woke", QUICK, || {
        let events = usage_events(&hub.data, &thread);
        let has = |turn: &str| events.iter().any(|(t, cause)| t.as_deref() == Some(turn) && cause.is_some());
        (has(&woke_turn) && has(&members_turn) && has(&own_turn)).then_some(events)
    });
    for (turn, cause) in &events {
        match turn.as_deref() {
            Some(turn) if turn == woke_turn => assert_eq!(cause.as_deref(), Some("job_ended"), "{events:?}"),
            Some(turn) if turn == members_turn => assert_eq!(cause.as_deref(), Some("member"), "the next turn carries nothing over: {events:?}"),
            Some(turn) if turn == own_turn => assert_eq!(cause.as_deref(), Some("claude_bg_task"), "{events:?}"),
            other => panic!("an event of no turn of the thread's ({other:?}): {events:?}"),
        }
    }

    // The wake diagnostics count it, from the store the hub kept.
    hub.kill();
    let requests = pill_hub::usage::Requests::open(&hub.data.join("usage.db"), pill_hub::usage::Keep::default()).expect("the usage store");
    let now = now_ms();
    let diag = requests.diagnostics(&pill_hub::usage::read::DiagnosticsAsk { from: now - 3_600_000, to: now + 60_000, filter: Default::default() }).expect("diagnostics");
    let by_wake = diag["byWakeCause"].as_array().cloned().unwrap_or_default();
    let woke = by_wake.iter().find(|row| row["wakeCause"] == "job_ended").unwrap_or_else(|| panic!("job_ended counted: {diag}"));
    let member = by_wake.iter().find(|row| row["wakeCause"] == "member").unwrap_or_else(|| panic!("the member's turn counted: {diag}"));
    let own = by_wake.iter().find(|row| row["wakeCause"] == "claude_bg_task").unwrap_or_else(|| panic!("the node's own turn counted: {diag}"));
    eprintln!("byWakeCause: job_ended {woke}, member {member}, claude_bg_task {own}");
    node.close().await;
}

/// Track C: the model goes down while its account's address is not reached,
/// the thread whose requests found that out is archived (no thread is left
/// whose request would try the address again), and a new thread's turn
/// waits for the model. The address answers again, as a proxy that serves
/// only `POST /v1/messages`: the gateway's own probe finds it, the model is
/// up, and the waiting turn starts by itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the gateway's program: PILL_GATEWAY_BIN, or `pill-gateway` built beside the hub's"]
async fn a_model_down_with_no_thread_left_to_try_it_comes_back_up_and_its_waiting_turn_starts() {
    let scratch = Scratch::new("gateway-reprobe");
    // A port held for the provider to come: nobody answers at it yet.
    let held = HeldPort::new();
    let at = held.addr();
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_GATEWAY", &gateway_program()), ("PILL_HUB_TICK_MS", "100")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let first = linked(&mut client, "the gateway, linked", |process| process["starts"] == 1);
    let address = first["process"]["address"].as_str().expect("where model requests are taken").to_owned();
    hub.cli_with(&["secret", "the-account-key"], KEY);
    client.done("model.add", json!({ "name": "a-model" }));
    client.done(
        "account.add",
        json!({
            "name": "an-account", "provider": "a-provider", "kind": "key", "format": "messages",
            "address": format!("http://{at}"), "credential": "the-account-key",
            "models": { "a-model": "a-model-there" },
        }),
    );
    client.done("harness.set_auth", json!({ "harness": "a-harness", "mode": "api", "provider": "an-account" }));
    let (node_id, node_key) = hub.pair("a machine");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    let settings = node.until("the settings", settings_of).await;
    node.applied(&settings.id).await;

    // A turn whose requests find nobody at the address: the model is down.
    let failed = client.created("thread.create", json!({ "title": "Ask a model that is away", "harness": "a-harness", "model": "a-model" }));
    let failed_id = thread_id(&failed);
    client.done("thread.send", json!({ "thread": failed, "text": "Ask it something" }));
    let turn = take_turn(&mut node).await;
    piece(&mut node, mark_piece(&failed_id, 1, started())).await;
    for _ in 0..3 {
        let (status, body) = ask(&address, &turn.token, false).await;
        assert_eq!(status, 502, "{body}");
    }
    let said = |client: &mut Client, to: &str| {
        let events = client.events();
        events_of(&events, "model.state_set", "a-model").iter().filter(|event| event["detail"]["to"]["state"] == to).count()
    };
    let up_before = said(&mut client, "up");
    wait("the model, down", QUICK, || (said(&mut client, "down") > 0).then_some(()));

    // Its turn fails and the thread is archived: nothing is left to try
    // the address.
    piece(&mut node, mark_piece(&failed_id, 2, ended(TurnOutcome::Failed))).await;
    wait("the failed turn, ended", QUICK, || (client.thread(&failed).1["turn_open"] == false).then_some(()));
    client.done("thread.archive", json!({ "thread": failed }));

    // A new thread's turn waits for the model.
    let waiting = client.created("thread.create", json!({ "title": "Ask it later", "harness": "a-harness", "model": "a-model" }));
    client.done("thread.send", json!({ "thread": waiting, "text": "Ask it once it is back" }));
    wait("the new turn, waiting for the model", QUICK, || (client.thread(&waiting).0["state"] == "queued").then_some(()));

    // The address answers again. Nobody asks it: the gateway's probe does.
    let provider = Provider::start_held(held);
    let began = Instant::now();
    let again = node.until("the waiting turn, started once the model is up", |frame| turn_of(frame).filter(|turn| turn.message.text == "Ask it once it is back")).await;
    node.applied(&again.id).await;
    eprintln!("the waiting turn started {:?} after the address answered again", began.elapsed());
    assert!(said(&mut client, "up") > up_before, "the model said up again");
    let seen = provider.seen();
    assert!(!seen.is_empty(), "the gateway probed the address");
    assert!(seen[0].head.starts_with("get /v1/models"), "a probe of the list of models, no tokens spent: {}", seen[0].head);
    assert_eq!(seen[0].key, KEY, "a probe carries the account's key");

    // The turn's requests are served.
    let (status, body) = ask(&address, &again.token, false).await;
    assert_eq!(status, 200, "{body}");
    node.close().await;
}

/// A thread idle on a blocking ask of its own, refused by the real gateway
/// as closed, as the hub's own compaction of it runs there (begun at piece
/// 4), its requests served from the first on: with the compaction's turn.
async fn compacted_while_asking(name: &str, env: &[(&str, &str)]) -> (InTurn, StartTurn) {
    let mut all = vec![("PILL_HUB_COLD_BOUNDARY_MS", "6000"), ("PILL_HUB_PRE_EXPIRY_LEAD_MS", "2000"), ("PILL_HUB_PROGRESS_MS", "20")];
    all.extend_from_slice(env);
    // Its node says what its harness holds in the background: one that does
    // not is taken to hold some while warm, and is never compacted.
    let features = ["durable_steer", "system_message", HUB_COMPACT_FEATURE, HOLDS_BACKGROUND_FEATURE];
    let mut w = InTurn::start_in(name, "claude-code", &all, &features).await;
    w.client.done("workspace.set_idle_compact", json!({ "mode": "idle" }));
    w.node.send(&NodeFrame::Context(ContextFrame { thread: w.id.clone(), used: Some(140_000), limit: Some(1_000_000), at: now_ms() })).await;
    // Its context goes into the record with a piece said after it, while its
    // turn runs: a thread whose context is not known there is never
    // compacted. Its row as a client reads it shows what its node said last,
    // in the record or not, so the record's own event is waited for.
    let reply = EntryFrame { entry: Some(EntryBody::Text { text: "The export needs a paid plan.".into() }), turn: None, block: 2, ..mark_piece(&w.id, 2, started()) };
    piece(&mut w.node, reply).await;
    let (client, thread) = (&mut w.client, &w.thread);
    wait("its context, in the record", SOON, || events_of(&client.events(), "thread.progress", thread).iter().any(|event| event["detail"]["last_seq"] == 2).then_some(()));
    w.client.done(
        "ask.raise",
        json!({
            "thread": w.thread, "title": "Authorize the payment", "blocking": true,
            "context": "The export needs a paid plan, and the bank waits for the member to authorize the payment before it goes through.",
            "parts": [{ "id": "p1", "kind": "text", "question": "Is the payment authorized?" }]
        }),
    );
    piece(&mut w.node, mark_piece(&w.id, 3, ended(TurnOutcome::Completed))).await;
    w.client.at_rest(&w.thread, 2, QUICK);
    w.says_at(LiveState::Warm, 3).await;
    let refused = ask_until(&w.address, &w.token, 401, "waiting on its ask").await;
    assert!(refused.contains("turn_closed"), "{refused}");

    let compact = take_turn(&mut w.node).await;
    assert!(compact.compact.is_some(), "the hub's own compaction: {}", compact.message.text);
    // Asked at once, as its harness may before its node's word is in.
    let (status, body) = ask(&w.address, &compact.token, false).await;
    assert_eq!(status, 200, "{body}");
    piece(&mut w.node, mark_piece(&w.id, 4, started())).await;
    w.says_at(LiveState::Running, 4).await;
    let (status, body) = ask(&w.address, &compact.token, false).await;
    assert_eq!(status, 200, "{body}");
    (w, compact)
}

/// A thread idle on a blocking ask of its own is refused as closed, yet the
/// hub's own compaction of it is served through the real gateway, from its
/// first request on. Once it is over the gateway, which held the token as
/// the thread's, refuses it again, the ask still open.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the gateway's program: PILL_GATEWAY_BIN, or `pill-gateway` built beside the hub's"]
async fn the_hubs_compaction_of_a_thread_waiting_on_its_ask_is_served() {
    let (mut w, compact) = compacted_while_asking("gateway-compacts-asking", &[]).await;
    piece(&mut w.node, mark_piece(&w.id, 5, ended(TurnOutcome::Completed))).await;
    w.says_at(LiveState::Warm, 5).await;
    let refused = ask_until(&w.address, &compact.token, 401, "the compaction over, the gateway that held the token refuses it").await;
    assert!(refused.contains("turn_closed"), "{refused}");
    w.close().await;
}

/// The same compaction past its deadline, its harness never stopping: the
/// gateway, which held its token as good, refuses what it asks next, though
/// its node still says it runs and no end of it was heard.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the gateway's program: PILL_GATEWAY_BIN, or `pill-gateway` built beside the hub's"]
async fn the_hubs_compaction_past_its_deadline_is_served_no_longer() {
    let (mut w, compact) = compacted_while_asking("gateway-compacts-overrun", &[("PILL_HUB_COMPACT_DEADLINE_MS", "4000")]).await;
    let thread = w.id.clone();
    let stop = w.node.until("its stop", |frame| match frame {
        HubFrame::Interrupt(order) if order.thread == thread => Some(order.id.clone()),
        _ => None,
    });
    let stop = tokio::time::timeout(QUICK, stop).await.expect("stopped at its deadline");
    assert!(stop.contains(":over:"), "{stop}");
    let refused = ask_until(&w.address, &compact.token, 401, "the compaction past its deadline").await;
    assert!(refused.contains("turn_closed"), "{refused}");
    w.says_at(LiveState::Running, 4).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let (status, body) = ask(&w.address, &compact.token, false).await;
    assert_eq!(status, 401, "its node's word opens nothing: {body}");
    w.close().await;
}
