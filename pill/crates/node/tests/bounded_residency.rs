//! Return-to-baseline: a node that has served many threads, each with its
//! harness's tool sessions over Streamable HTTP, holds nothing of them once
//! they are over, however many came before. Every cycle drives a burst of
//! threads through the node's real HTTP tool server (`initialize`, a call,
//! a stream of notices) and drains them the three ways a session ends: its
//! harness says so (`DELETE`), its harness is gone (the idle reap), or its
//! thread is forgotten (the orphan reap, with a stream still open). After
//! each cycle the session table, the servers behind it and the threads with
//! a session are back at zero, and stay there cycle after cycle.
//!
//! The node's own bookkeeping that outlived its threads is bounded too: the
//! asks it answered, and what its file kept of a forgotten thread beside
//! its rows; and the file's write-ahead log is emptied by its checkpoint.

use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use pill_node::node::{ANSWERED_KEPT, Answered};
use pill_node::store::{API_MODELS_META, Store, ThreadRow};
use pill_node::tools::http::{self, Backend, Server, SessionRead, SessionWrite, Sessions};
use pill_proto::{AskId, IdGen, ThreadId};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// Cycles of work and drain.
const CYCLES: usize = 60;
/// Threads in each cycle's burst.
const BURST: usize = 8;

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// The node's side as the HTTP tool server sees it: threads by key (only
/// those not forgotten), and a tool server that answers every request,
/// counted while it runs.
struct Fake {
    live: Mutex<HashSet<ThreadId>>,
    sessions: Sessions,
    serving: Arc<AtomicUsize>,
    served: AtomicUsize,
}

impl Fake {
    fn key(thread: &ThreadId) -> String {
        format!("key-{}", thread.as_str())
    }

    fn live(&self, thread: &ThreadId) -> bool {
        self.live.lock().unwrap().contains(thread)
    }
}

/// Counts a tool server running until it ends.
struct Serving(Arc<AtomicUsize>);

impl Drop for Serving {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Backend for Fake {
    fn thread_of(&self, key: &str) -> Option<ThreadId> {
        let thread = key.strip_prefix("key-")?.parse::<ThreadId>().ok()?;
        self.live(&thread).then_some(thread)
    }

    fn serve(&self, _thread: ThreadId, _key: &str, _server: Server, read: SessionRead, mut write: SessionWrite) -> BoxFuture<'static, anyhow::Result<()>> {
        self.serving.fetch_add(1, Ordering::AcqRel);
        self.served.fetch_add(1, Ordering::AcqRel);
        let serving = Serving(self.serving.clone());
        Box::pin(async move {
            let _serving = serving;
            let mut lines = read.lines();
            while let Some(line) = lines.next_line().await? {
                let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
                let (Some(id), Some(method)) = (message.get("id"), message.get("method").and_then(Value::as_str)) else { continue };
                let result = match method {
                    "initialize" => json!({ "protocolVersion": "2025-06-18", "capabilities": { "tools": { "listChanged": true } }, "serverInfo": { "name": "fake", "version": "1" } }),
                    _ => json!({ "content": [{ "type": "text", "text": "done" }] }),
                };
                let mut answer = serde_json::to_vec(&json!({ "jsonrpc": "2.0", "id": id, "result": result }))?;
                answer.push(b'\n');
                write.write_all(&answer).await?;
                // A notice with every answer: it waits for a stream, if one
                // is open, at most `NOTICES_MOST` at once.
                write.write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/tools/list_changed\"}\n").await?;
                write.flush().await?;
            }
            Ok(())
        })
    }

    fn sessions(&self) -> &Sessions {
        &self.sessions
    }
}

/// An HTTP response, read whole (or its head, for a stream left open).
struct Reply {
    status: u16,
    session: Option<String>,
    body: String,
}

fn head(method: &str, key: &ThreadId, session: Option<&str>, events: bool, body: &str) -> String {
    let mut out = format!("{method} {} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nAuthorization: Bearer {}\r\n", http::PILL_PATH, Fake::key(key));
    out.push_str(if events { "Accept: application/json, text/event-stream\r\n" } else { "Accept: application/json\r\n" });
    if let Some(session) = session {
        out.push_str(&format!("{}: {session}\r\n", http::SESSION_HEADER));
    }
    if !body.is_empty() {
        out.push_str(&format!("Content-Type: application/json\r\nContent-Length: {}\r\n", body.len()));
    }
    out.push_str("\r\n");
    out.push_str(body);
    out
}

fn parse(raw: &str) -> Reply {
    let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((raw, ""));
    let status = head.split(' ').nth(1).and_then(|code| code.parse().ok()).unwrap_or(0);
    let session = head.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim().eq_ignore_ascii_case(http::SESSION_HEADER).then(|| value.trim().to_owned())
    });
    Reply { status, session, body: body.to_owned() }
}

/// One request on a connection of its own, read to its end.
async fn request(addr: &str, method: &str, thread: &ThreadId, session: Option<&str>, events: bool, body: &Value) -> Reply {
    let body = if body.is_null() { String::new() } else { body.to_string() };
    let mut stream = TcpStream::connect(addr).await.expect("the tool server takes a connection");
    stream.write_all(head(method, thread, session, events, &body).as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut raw)).await.expect("a whole response in time").unwrap();
    parse(&String::from_utf8_lossy(&raw))
}

/// Opens a session's stream of notices and reads its head: the stream is
/// left open, as a harness keeps it.
async fn open_stream(addr: &str, thread: &ThreadId, session: &str) -> TcpStream {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream.write_all(head("GET", thread, Some(session), true, "").as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    let mut byte = [0u8; 1];
    while !raw.ends_with(b"\r\n\r\n") {
        let read = tokio::time::timeout(Duration::from_secs(10), stream.read(&mut byte)).await.expect("the stream's head in time").unwrap();
        assert_eq!(read, 1, "the stream opens");
        raw.push(byte[0]);
    }
    assert_eq!(parse(&String::from_utf8_lossy(&raw)).status, 200, "a stream of notices for a live session");
    stream
}

/// Waits until `test` holds, or fails saying `what`.
async fn until(what: &str, test: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !test() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// How a cycle's session ends.
#[derive(Clone, Copy, Debug)]
enum Drain {
    /// Its harness ends it.
    Delete,
    /// Its harness is gone without a word: the idle reap ends it.
    Abandon,
    /// Its thread is forgotten, a stream still open: the orphan reap ends it.
    Forget,
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tool_sessions_over_http_return_to_baseline_after_every_cycle() {
    let fake = Arc::new(Fake { live: Mutex::default(), sessions: Sessions::default(), serving: Arc::new(AtomicUsize::new(0)), served: AtomicUsize::new(0) });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    tokio::spawn({
        let fake = fake.clone();
        async move {
            while let Ok((stream, _)) = listener.accept().await {
                let fake = fake.clone();
                tokio::spawn(async move {
                    let _ = http::serve(fake, stream).await;
                });
            }
        }
    });
    let mut ids = IdGen::new();
    let drains = [Drain::Delete, Drain::Abandon, Drain::Forget];
    for cycle in 0..CYCLES {
        let threads: Vec<ThreadId> = (0..BURST).map(|_| ids.id(now_ms())).collect();
        fake.live.lock().unwrap().extend(threads.iter().cloned());
        let mut open = Vec::new();
        for (n, thread) in threads.iter().enumerate() {
            let init = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "harness", "version": "1" } } });
            let opened = request(&addr, "POST", thread, None, false, &init).await;
            assert_eq!(opened.status, 200, "cycle {cycle}: initialize opens a session");
            let session = opened.session.expect("a session id");
            let called = request(&addr, "POST", thread, Some(&session), n % 2 == 0, &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "x", "arguments": {} } })).await;
            assert_eq!(called.status, 200, "cycle {cycle}: a call is answered");
            assert!(called.body.contains("\"done\""), "cycle {cycle}: the call's answer: {}", called.body);
            let drain = drains[(cycle + n) % drains.len()];
            match drain {
                Drain::Delete => {
                    assert_eq!(request(&addr, "DELETE", thread, Some(&session), false, &Value::Null).await.status, 200);
                }
                Drain::Abandon => {
                    // A stream opened and dropped as its harness dies.
                    drop(open_stream(&addr, thread, &session).await);
                }
                Drain::Forget => open.push(open_stream(&addr, thread, &session).await),
            }
        }
        assert!(fake.sessions.len() <= BURST, "cycle {cycle}: at most the burst's sessions are open");
        // The node forgets the threads it removed: their sessions end at the
        // next reap, open streams and all, as its harness has no use for them.
        let forgotten: Vec<ThreadId> = threads.iter().enumerate().filter(|(n, _)| matches!(drains[(cycle + n) % drains.len()], Drain::Forget)).map(|(_, thread)| thread.clone()).collect();
        fake.live.lock().unwrap().retain(|thread| !forgotten.contains(thread));
        let orphans = fake.sessions.reap_orphans(|thread| fake.live(thread));
        assert_eq!(orphans, forgotten.len(), "cycle {cycle}: every forgotten thread's session ends, its stream open or not");
        for mut stream in open.drain(..) {
            // The stream ends with its session.
            let mut rest = Vec::new();
            let ended = tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut rest)).await;
            assert!(ended.is_ok(), "cycle {cycle}: an orphan's open stream ends");
        }
        // The rest of the burst's harnesses are gone: the idle reap ends
        // what they left once nothing is open on it.
        until("the dropped streams to let go of their sessions", || fake.sessions.reap(Duration::ZERO) == 0 && fake.sessions.is_empty()).await;
        fake.live.lock().unwrap().clear();
        until("every session's server to end", || fake.serving.load(Ordering::Acquire) == 0).await;
        assert_eq!(fake.sessions.len(), 0, "cycle {cycle}: no session is left");
        assert_eq!(fake.sessions.threads(), 0, "cycle {cycle}: no thread holds a session");
    }
    assert_eq!(fake.served.load(Ordering::Acquire), CYCLES * BURST, "one server for every session there was");
}

#[test]
fn the_asks_a_node_answered_are_remembered_only_up_to_a_bound() {
    let mut answered = Answered::default();
    let mut ids = IdGen::new();
    let asks: Vec<AskId> = (0..ANSWERED_KEPT * 3).map(|_| ids.id(now_ms())).collect();
    for ask in &asks {
        assert!(answered.insert(ask.clone()), "a first answer is taken");
        assert!(!answered.insert(ask.clone()), "a second to the same ask is refused");
        assert!(answered.len() <= ANSWERED_KEPT, "never more than the bound");
    }
    assert_eq!(answered.len(), ANSWERED_KEPT);
    assert!(answered.contains(asks.last().unwrap()), "the latest are remembered");
    assert!(!answered.contains(&asks[0]), "the oldest are let go");
    // One not given after all may be answered again.
    let last = asks.last().unwrap();
    assert!(answered.remove(last));
    assert_eq!(answered.len(), ANSWERED_KEPT - 1);
    assert!(answered.insert(last.clone()));
}

#[test]
fn a_forgotten_threads_file_entries_go_with_it_and_the_log_is_emptied() {
    let dir = std::env::temp_dir().join(format!("pill-node-residency-{}-{}", std::process::id(), now_ms()));
    let path = dir.join("node.sqlite3");
    let store = Store::open(&path).unwrap();
    let wal = || std::fs::metadata(format!("{}-wal", path.display())).map_or(0, |meta| meta.len());
    let mut ids = IdGen::new();
    let mut sizes = Vec::new();
    for cycle in 0..CYCLES {
        let threads: Vec<ThreadId> = (0..BURST).map(|_| ids.id(now_ms())).collect();
        for thread in &threads {
            store
                .add_thread(&ThreadRow {
                    thread: thread.clone(),
                    chat: format!("chat-{}", thread.as_str()),
                    title: String::new(),
                    harness: "claude-code".into(),
                    model: None,
                    folder: dir.to_string_lossy().into_owned(),
                    parent: None,
                    token: None,
                    merge: "x".repeat(4096),
                    quiet_after_ms: None,
                    created_at: now_ms(),
                    ask_before: Default::default(),
                    effort: None,
                    run_auth: None,
                })
                .unwrap();
            store.set_meta(&format!("{API_MODELS_META}{}", thread.as_str()), r#"["model-a","model-b"]"#).unwrap();
            assert!(store.tools_key(thread).is_ok());
        }
        for thread in &threads {
            store.forget_thread(thread).unwrap();
            assert!(!store.thread_exists(thread).unwrap(), "cycle {cycle}: the row is gone");
            assert_eq!(store.meta(&format!("{API_MODELS_META}{}", thread.as_str())).unwrap(), None, "cycle {cycle}: its API models go with it");
        }
        assert!(store.threads().unwrap().is_empty(), "cycle {cycle}: no thread is left");
        store.checkpoint_wal();
        sizes.push(wal());
    }
    // Folded back and cut every cycle: nothing is read meanwhile, so the
    // log is empty after each, never growing with the cycles before.
    assert!(sizes.iter().all(|size| *size == 0), "the log is emptied by every checkpoint: {sizes:?}");
    drop(store);
    let _ = std::fs::remove_dir_all(dir);
}
