//! A stand-in hub for the client's own tests: the feed over the real
//! record, a small store of pieces and a table of tokens, the same ones the
//! feed's tests use, as a program another process can start and drive.
//!
//! ```text
//! cargo run --release -p pill-sync --example stand_in
//! ```
//!
//! Clients dial `ws://<addr>/` with the token `owner`. In front of the feed
//! is a line the tests can cut, hold or take away. The program reads one
//! JSON object a line on its standard input, does it, and answers on its
//! standard output with one JSON object a line: `{"ok": …}` or
//! `{"error": "…"}`. The first line it writes is `{"ready": {"addr": …}}`.
//!
//! What it is asked (`op`):
//!
//! - `world`: fill the record (`threads`, `items`, `outcomes`, `asks`).
//! - `cmd`: apply a command of the record as the owner (`name`, `args`).
//! - `copy`: the rows a client should hold, and the revision.
//! - `rev`, `stats`.
//! - `say`: pieces arrive in a thread (`thread`, `count`, `per_block`),
//!   or `words` as one piece of `block`.
//! - `mark`, `act`: a turn's start or end, an action, as the next piece.
//! - `stream`: `count` pieces into `thread`, one every `every_ms`, each
//!   with the time it arrived (microseconds since 1970) as its text.
//! - `running`: `threads` threads' rows change `per_second` times a
//!   second (or `per_minute` times a minute) for `seconds`, as running
//!   threads' rows do.
//! - `threads`: the ids of `count` threads from `from` on, in the order made.
//! - `health`: the hub sets the health row (`row`).
//! - `clock`: the record's clock is set to `at` (UTC milliseconds; left
//!   out, the time now), each command after it applied a millisecond
//!   later. From the start it stands at `START`, weeks before a client's.
//! - `cut`: every line through the front is dropped.
//! - `offline`: with `on`, lines are dropped and new ones refused.
//! - `hold`: what the hub sends on the lines open now is thrown away until
//!   they are cut. What the client sends still arrives.
//! - `restart`: the feed is started afresh over the same record, as when
//!   the hub was started again. Lines through the front are cut. With `app_version`, the
//!   new feed serves that app (`--app-version` names the first).
//! - `last`: the last piece of `thread`, and its text.
//! - `pair`: another device of the owner, with `token`.
//! - `revoke`: the device of `token` has its access taken away: its lines
//!   are cut with `reason`, and it is let in no more.
//! - `sign_in_link`: a sign-in address (`account`, `link`, `code?`) to the
//!   owner's connected devices, as a harness's sign-in on a node gives one.
//! - `oauth_capture`: how the catchers of a sign-in's return stand
//!   (`account?`, `flow_id?`, `state`, `port?`) to the owner's connected
//!   devices, as the hub says it.
//! - `sidebar_page_store_changed`: one key of a View's store as it is now
//!   (`page`, `scope`, `key`, `value?`, `entry_rev`, `removed`,
//!   `updated_at`) to the owner's connected devices, as the hub sends a
//!   member's own key.

#[path = "../tests/common/mod.rs"]
mod common;

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use common::world::*;
use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_sync::Config;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::AbortHandle;

/// One line through the front.
struct Line {
    /// What the hub sends is thrown away.
    held: Arc<AtomicBool>,
    pumps: [AbortHandle; 2],
}

/// The front: a line the tests can cut.
struct Front {
    target: Mutex<SocketAddr>,
    lines: Mutex<Vec<Line>>,
    offline: AtomicBool,
    dialled: AtomicU64,
}

impl Front {
    fn cut(&self) -> usize {
        let lines: Vec<Line> = std::mem::take(&mut *self.lines.lock().unwrap());
        for line in &lines {
            for pump in &line.pumps {
                pump.abort();
            }
        }
        lines.len()
    }
}

async fn pump(mut from: tokio::net::tcp::OwnedReadHalf, mut to: tokio::net::tcp::OwnedWriteHalf, held: Arc<AtomicBool>) {
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let n = match from.read(&mut buffer).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        if held.load(Ordering::Relaxed) {
            continue;
        }
        if to.write_all(&buffer[..n]).await.is_err() {
            break;
        }
    }
    let _ = to.shutdown().await;
}

async fn serve_front(listener: TcpListener, front: Arc<Front>) {
    loop {
        let Ok((client, _)) = listener.accept().await else {
            return;
        };
        let _ = client.set_nodelay(true);
        if front.offline.load(Ordering::Relaxed) {
            drop(client);
            continue;
        }
        let target = *front.target.lock().unwrap();
        let Ok(hub) = TcpStream::connect(target).await else {
            continue;
        };
        let _ = hub.set_nodelay(true);
        front.dialled.fetch_add(1, Ordering::Relaxed);
        let (client_in, client_out) = client.into_split();
        let (hub_in, hub_out) = hub.into_split();
        let held = Arc::new(AtomicBool::new(false));
        let up = tokio::spawn(pump(client_in, hub_out, Arc::new(AtomicBool::new(false))));
        let down = tokio::spawn(pump(hub_in, client_out, held.clone()));
        front.lines.lock().unwrap().push(Line { held, pumps: [up.abort_handle(), down.abort_handle()] });
    }
}

fn micros() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_micros() as u64).unwrap_or(0)
}

fn row_json(row: &AnyRow) -> Value {
    serde_json::to_value(row).unwrap_or(Value::Null)
}

struct State {
    hub: Option<Hub>,
    front: Arc<Front>,
    config: Config,
    projects: Vec<ProjectId>,
    threads: Vec<ThreadId>,
}

impl State {
    fn hub(&self) -> &Hub {
        self.hub.as_ref().expect("the hub runs")
    }
}

fn thread_arg(request: &Value) -> Result<ThreadId, String> {
    let text = request["thread"].as_str().ok_or("no `thread`")?;
    ThreadId::parse(text).map_err(|e| e.to_string())
}

async fn handle(state: &mut State, request: Value) -> Result<Value, String> {
    let op = request["op"].as_str().ok_or("no `op`")?.to_owned();
    let num = |name: &str, default: u64| request[name].as_u64().unwrap_or(default);
    match op.as_str() {
        "world" => {
            let world = tokio::task::block_in_place(|| {
                world(
                    num("threads", 10_000) as usize,
                    num("items", 5_000) as usize,
                    num("outcomes", 200) as usize,
                    num("asks", 500) as usize,
                )
            });
            // The world is a record of its own: the hub is started over it.
            let old = state.hub.take().expect("the hub runs");
            old.stop();
            state.front.cut();
            let hub = Hub::over(world.record, old.store, old.tokens, state.config.clone(), None).await;
            *state.front.target.lock().unwrap() = hub.addr;
            hub.level().await;
            state.hub = Some(hub);
            state.projects = world.projects;
            state.threads = world.threads;
            Ok(json!({
                "rev": state.hub().record.rev().0,
                "projects": state.projects,
                "threads": state.threads.len(),
                "first_threads": state.threads.iter().take(64).collect::<Vec<_>>(),
                "asks": world.asks.len(),
            }))
        }
        "cmd" => {
            let name = request["name"].as_str().ok_or("no `name`")?;
            let command: Command = serde_json::from_value(json!({ "name": name, "args": request["args"] }))
                .map_err(|e| format!("`{name}`: {e}"))?;
            let hub = state.hub();
            // `as`: a thread's id, to send it as that thread (agents post on
            // the board; the owner never does).
            let actor = match request["as"].as_str() {
                Some(thread) => pill_proto::Actor::Thread { thread: ThreadId::parse(thread).map_err(|e| e.to_string())? },
                None => hub.record.owner(),
            };
            let result = hub.record.send(actor, command);
            match result {
                Ok(applied) => Ok(json!({ "rev": applied.revision.0, "output": applied.output })),
                Err(rejected) => Ok(json!({ "rejected": rejected, "reason": rejected.to_string() })),
            }
        }
        "project" => Ok(json!({ "id": state.hub().record.project(request["name"].as_str().unwrap_or("A project")) })),
        "outcome" => {
            let project = ProjectId::parse(request["project"].as_str().ok_or("no `project`")?).map_err(|e| e.to_string())?;
            Ok(json!({ "id": state.hub().record.outcome(&project, request["title"].as_str().unwrap_or("An outcome")) }))
        }
        "thread" => {
            let project = match request["project"].as_str() {
                Some(id) => Some(ProjectId::parse(id).map_err(|e| e.to_string())?),
                None => None,
            };
            let title = request["title"].as_str().unwrap_or("A thread");
            let record = &state.hub().record;
            let id = match (&project, request["hive"].as_bool() == Some(true)) {
                (Some(project), true) => record.hive(project, title),
                _ => record.thread(project.as_ref(), title),
            };
            Ok(json!({ "id": id }))
        }
        "item" => {
            let outcome = OutcomeId::parse(request["outcome"].as_str().ok_or("no `outcome`")?).map_err(|e| e.to_string())?;
            Ok(json!({ "id": state.hub().record.item(&outcome, request["title"].as_str().unwrap_or("An item")) }))
        }
        "close" => {
            let item = ItemId::parse(request["item"].as_str().ok_or("no `item`")?).map_err(|e| e.to_string())?;
            state.hub().record.close(&item);
            Ok(json!({ "rev": state.hub().record.rev().0 }))
        }
        "ask" => {
            let thread = thread_arg(&request)?;
            let id = state.hub().record.ask(&thread, None, request["title"].as_str().unwrap_or("Which one?"));
            Ok(json!({ "id": id }))
        }
        "copy" => {
            let (rev, copy) = state.hub().record.copy();
            let mut out = serde_json::Map::new();
            for (n, collection) in SyncCollection::ALL.iter().enumerate() {
                let rows: Vec<Value> = copy[n].values().map(row_json).collect();
                out.insert(serde_json::to_value(collection).unwrap().as_str().unwrap().to_owned(), Value::Array(rows));
            }
            Ok(json!({ "rev": rev.0, "rows": out }))
        }
        "rev" => Ok(json!({ "rev": state.hub().record.rev().0, "owner": state.hub().record.owner })),
        "stats" => {
            let stats = state.hub().feed.stats();
            Ok(json!({
                "rev": stats.rev.0,
                "tails": stats.tails,
                "dialled": state.front.dialled.load(Ordering::Relaxed),
                "store_reads": state.hub().store.reads(),
            }))
        }
        "level" => {
            state.hub().level().await;
            Ok(json!({ "rev": state.hub().record.rev().0 }))
        }
        "say" => {
            let thread = thread_arg(&request)?;
            let store = &state.hub().store;
            if let Some(words) = request["words"].as_str() {
                let seq = store.say(&thread, num("block", 1), request["open"].as_bool().unwrap_or(false), words);
                return Ok(json!({ "last": seq }));
            }
            let count = num("count", 1);
            if request["transcript"].as_bool() == Some(true) {
                let target = store.last(&thread) + count;
                transcript(store, &thread, target);
            } else {
                store.fill(&thread, count, num("per_block", 10));
            }
            Ok(json!({ "last": store.last(&thread) }))
        }
        "mark" => {
            let thread = thread_arg(&request)?;
            let seq = state.hub().store.mark(&thread, num("block", 1), request["ended"].as_bool().unwrap_or(false));
            Ok(json!({ "last": seq }))
        }
        "act" => {
            let thread = thread_arg(&request)?;
            let detail = pill_proto::wire::ActionDetail {
                tool: "read".into(),
                input: Some(json!({ "path": "notes.md" })),
                output: Some("Three lines.".into()),
                exit_code: Some(0),
                closed_by_node: false,
                ..pill_proto::wire::ActionDetail::default()
            };
            let seq = state.hub().store.act(&thread, num("block", 1), request["label"].as_str().unwrap_or("A step"), detail);
            Ok(json!({ "last": seq }))
        }
        "last" => {
            let thread = thread_arg(&request)?;
            let store = &state.hub().store;
            let last = store.last(&thread);
            Ok(json!({ "last": last, "text": store.text(&thread, num("after", 0), last) }))
        }
        "stream" => {
            let thread = thread_arg(&request)?;
            let store = state.hub().store.clone();
            let (count, every) = (num("count", 100), Duration::from_millis(num("every_ms", 20)));
            let block = num("block", 1);
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(every);
                for n in 0..count {
                    tick.tick().await;
                    store.say(&thread, block, n + 1 < count, &format!("t={} ", micros()));
                }
            });
            Ok(json!({ "started": true }))
        }
        "running" => {
            let take = num("threads", 300) as usize;
            let threads: Vec<ThreadId> = state.threads.iter().take(take).cloned().collect();
            if threads.is_empty() {
                return Err("no threads: ask for a `world` first".into());
            }
            let record = state.hub().record.clone();
            // Times a second each thread's row changes: `per_second`, or
            // `per_minute` / 60.
            let rate = match request["per_minute"].as_u64() {
                Some(per_minute) => per_minute.max(1) as f64 / 60.0,
                None => num("per_second", 1).max(1) as f64,
            };
            let seconds = num("seconds", 10);
            tokio::spawn(async move {
                // Spread over the second.
                let steps = (threads.len() as f64 * rate * seconds as f64) as u64;
                let gap = Duration::from_secs_f64(1.0 / (threads.len() as f64 * rate));
                let mut tick = tokio::time::interval(gap);
                for n in 0..steps {
                    tick.tick().await;
                    let thread = threads[(n as usize) % threads.len()].clone();
                    let record = record.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        record.send(
                            record.owner(),
                            Command::ThreadRename(ThreadRename { thread, title: format!("Working, step {n}") }),
                        )
                    })
                    .await;
                }
            });
            Ok(json!({ "started": true }))
        }
        "pair" => {
            let token = request["token"].as_str().ok_or("no `token`")?;
            let hub = state.hub();
            hub.tokens.pair(token, &hub.record.owner);
            Ok(json!({ "device": Tokens::device(token) }))
        }
        "revoke" => {
            let token = request["token"].as_str().ok_or("no `token`")?;
            let reason = request["reason"].as_str().unwrap_or("the device was signed out");
            let hub = state.hub();
            let device = hub.tokens.revoke(token);
            Ok(json!({ "device": device, "cut": hub.feed.revoke(&device, reason) }))
        }
        "sign_in_link" => {
            let link: pill_proto::client::SignInLink =
                serde_json::from_value(request.clone()).map_err(|e| format!("the link: {e}"))?;
            let hub = state.hub();
            let sent = hub.feed.to_member(&hub.record.owner, &pill_proto::client::FeedFrame::SignInLink(link));
            Ok(json!({ "sent": sent }))
        }
        "oauth_capture" => {
            let said: pill_proto::client::OauthCaptureSaid =
                serde_json::from_value(request.clone()).map_err(|e| format!("how it stands: {e}"))?;
            let hub = state.hub();
            let sent = hub.feed.to_member(&hub.record.owner, &pill_proto::client::FeedFrame::OauthCapture(said));
            Ok(json!({ "sent": sent }))
        }
        "sidebar_page_store_changed" => {
            let changed: pill_proto::client::SidebarPageStoreChanged =
                serde_json::from_value(request.clone()).map_err(|e| format!("the change: {e}"))?;
            let hub = state.hub();
            let sent = hub.feed.to_member(&hub.record.owner, &pill_proto::client::FeedFrame::SidebarPageStoreChanged(changed));
            Ok(json!({ "sent": sent }))
        }
        "sidebar_page_auth_changed" => {
            let changed: pill_proto::client::SidebarPageAuthChanged =
                serde_json::from_value(request.clone()).map_err(|e| format!("the change: {e}"))?;
            let hub = state.hub();
            let sent = hub.feed.to_member(&hub.record.owner, &pill_proto::client::FeedFrame::SidebarPageAuthChanged(changed));
            Ok(json!({ "sent": sent }))
        }
        "health" => {
            let row: pill_proto::client::Health =
                serde_json::from_value(request["row"].clone()).map_err(|e| format!("`row`: {e}"))?;
            state.hub().feed.health(row);
            Ok(json!({}))
        }
        "threads" => {
            let from = num("from", 0) as usize;
            let ids: Vec<&ThreadId> = state.threads.iter().skip(from).take(num("count", 10) as usize).collect();
            Ok(json!({ "threads": ids }))
        }
        "clock" => {
            let at = match request["at"].as_i64() {
                Some(at) => at,
                None => SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e| e.to_string())?.as_millis() as i64,
            };
            state.hub().record.set_now(at);
            Ok(json!({ "at": at }))
        }
        "cut" => Ok(json!({ "cut": state.front.cut() })),
        "offline" => {
            let on = request["on"].as_bool().unwrap_or(true);
            state.front.offline.store(on, Ordering::Relaxed);
            let cut = if on { state.front.cut() } else { 0 };
            Ok(json!({ "offline": on, "cut": cut }))
        }
        "hold" => {
            let lines = state.front.lines.lock().unwrap();
            for line in lines.iter() {
                line.held.store(true, Ordering::Relaxed);
            }
            Ok(json!({ "held": lines.len() }))
        }
        "restart" => {
            // Back serving another app, where one is named.
            if let Some(version) = request["app_version"].as_str() {
                state.config.app_version = Some(version.to_owned());
            }
            let old = state.hub.take().expect("the hub runs");
            state.front.cut();
            let hub = old.again(state.config.clone()).await;
            *state.front.target.lock().unwrap() = hub.addr;
            hub.level().await;
            state.hub = Some(hub);
            Ok(json!({ "rev": state.hub().record.rev().0 }))
        }
        other => Err(format!("no op `{other}`")),
    }
}

#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn main() {
    let port: u16 = std::env::args()
        .skip_while(|arg| arg != "--port")
        .nth(1)
        .and_then(|port| port.parse().ok())
        .unwrap_or(0);
    let quick = std::env::args().any(|arg| arg == "--quick");
    let mut config = if quick { common::quick() } else { Config::default() };
    config.app_version = std::env::args().skip_while(|arg| arg != "--app-version").nth(1);
    let hub = Hub::start(config.clone()).await;
    let front = Arc::new(Front {
        target: Mutex::new(hub.addr),
        lines: Mutex::new(Vec::new()),
        offline: AtomicBool::new(false),
        dialled: AtomicU64::new(0),
    });
    let listener = TcpListener::bind(("127.0.0.1", port)).await.expect("the front's port is free");
    let addr = listener.local_addr().expect("an address");
    tokio::spawn(serve_front(listener, front.clone()));
    let mut state = State { hub: Some(hub), front, config, projects: Vec::new(), threads: Vec::new() };

    let mut out = tokio::io::stdout();
    let say = |value: Value| format!("{value}\n");
    out.write_all(say(json!({ "ready": { "addr": addr.to_string(), "token": "owner" } })).as_bytes()).await.ok();
    out.flush().await.ok();
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if line.trim().is_empty() {
            continue;
        }
        let answer = match serde_json::from_str::<Value>(&line) {
            Err(e) => json!({ "error": format!("not JSON: {e}") }),
            Ok(request) => {
                let id = request.get("id").cloned().unwrap_or(Value::Null);
                match handle(&mut state, request).await {
                    Ok(ok) => json!({ "id": id, "ok": ok }),
                    Err(error) => json!({ "id": id, "error": error }),
                }
            }
        };
        out.write_all(say(answer).as_bytes()).await.ok();
        out.flush().await.ok();
    }
    if let Some(hub) = state.hub.take() {
        hub.stop();
    }
}
