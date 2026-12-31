//! pill-router's Sound MCP server through a live hub
//! (`architecture/codex-sound-generation`): a stand-in pill-router that
//! says it serves Sound and notes every request, and stand-in machines
//! whose harnesses call it.
//!
//! - It is given to threads of work while pill-router serves it, and taken
//!   away as it stops, mid-turn too. A harness sees five tools and calls no
//!   other; its session is the hub's own.
//! - A finished sound is fetched from the owner's pill-router alone,
//!   whatever host its address names, kept for its thread and project, and
//!   named by its `pill-att://` link in all three places. No answer carries
//!   an address or the key.
//! - A render is asked for once, whatever becomes of its answer, and one
//!   whose server is taken away under it is answered at once.
//! - A task is its own thread's to ask for, one pill-router lost track of
//!   too, and while no account can take a new render. It is still, as is
//!   the file it was kept as, once the hub starts again, and once
//!   pill-router no longer has it.
//!
//! Run with `cargo test -p pill-hub --test plugins sound_mcp::`.

use crate::common;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::mcp::*;
use common::*;
use pill_hub::attachments;
use pill_hub::sound_mcp::server_id;
use pill_proto::{AttachmentId, IdGen, NodeId, ThreadId};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const T0: i64 = 1_900_000_000_000;
const NODE_KEY: &str = "the-key-of-the-studio";
const KEY: &str = "sk-router-sound-0123456789";
const EXPIRED: &str = "No such render, or it is no longer kept.";
const NOT_FOUND: &str = "sound task not found (only tasks started in this thread can be looked up here, or this task is no longer retained)";

#[derive(Clone, Debug)]
struct Seen {
    method: String,
    path: String,
    authorization: Option<String>,
    body: Value,
}

/// How the stand-in answers one `tools/call`.
#[derive(Clone)]
enum Say {
    /// A tool's result, on an event stream.
    Result(Value),
    Status(u16),
    /// The line closed with nothing said.
    Drop,
    /// A tool's result, once told to go on.
    Later(Arc<tokio::sync::Notify>, Value),
}

#[derive(Default)]
struct Shared {
    sound: Value,
    /// `/v1/capabilities` fails.
    down: bool,
    seen: Vec<Seen>,
    calls: VecDeque<Say>,
    /// What `/v1/sound/files/<id>` answers: its status, headers and bytes.
    file: (u16, String, Vec<u8>),
}

/// A stand-in pill-router.
struct Router {
    url: String,
    shared: Arc<Mutex<Shared>>,
}

fn wav() -> Vec<u8> {
    [b"RIFF\x24\x10\0\0WAVEfmt ".as_slice(), &(0..4096u32).map(|n| (n % 251) as u8).collect::<Vec<_>>()].concat()
}

fn tools() -> Value {
    let tool = |name: &str| {
        let text = json!({ "type": "string", "description": "As https://docs.example/text says", "_meta": { "deep": 1 } });
        let schema = json!({ "$schema": "https://json-schema.org/draft/2020-12/schema", "type": "object", "properties": { "text": text } });
        json!({ "name": name, "description": format!("{name}, see https://docs.example/{name}?a=1"), "inputSchema": schema, "annotations": { "_meta": 1, "title": name }, "_meta": { "openai/x": 1 } })
    };
    let listed = ["generate_audio", "extend_audio", "get_audio_result", "list_voices", "get_voice", "list_generations", "create_voice"].map(tool);
    json!({ "_meta": { "y": 1 }, "tools": listed })
}

async fn router() -> Router {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let shared = Arc::new(Mutex::new(Shared { sound: json!({ "version": 1, "mcp": "/v1/mcp/sound", "available": true }), file: (200, String::new(), wav()), ..Shared::default() }));
    let held = shared.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let shared = held.clone();
            tokio::spawn(async move {
                let (mut read, mut chunk) = (Vec::new(), [0u8; 4096]);
                let end = loop {
                    if let Some(at) = read.windows(4).position(|w| w == b"\r\n\r\n") {
                        break at + 4;
                    }
                    match stream.read(&mut chunk).await {
                        Ok(n) if n > 0 => read.extend_from_slice(&chunk[..n]),
                        _ => return,
                    }
                };
                let head = String::from_utf8_lossy(&read[..end]).into_owned();
                let header = |name: &str| head.lines().find_map(|l| l.split_once(':').filter(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_owned()));
                let length: usize = header("content-length").and_then(|n| n.parse().ok()).unwrap_or(0);
                while read.len() < end + length {
                    match stream.read(&mut chunk).await {
                        Ok(n) if n > 0 => read.extend_from_slice(&chunk[..n]),
                        _ => return,
                    }
                }
                let mut words = head.split_whitespace();
                let (method, path) = (words.next().unwrap_or_default().to_owned(), words.next().unwrap_or_default().to_owned());
                let body: Value = serde_json::from_slice(&read[end..]).unwrap_or_default();
                let mut wait = None;
                let (status, extra, said) = {
                    let mut shared = shared.lock().unwrap();
                    shared.seen.push(Seen { method, path: path.clone(), authorization: header("authorization"), body: body.clone() });
                    let answer = |result: Value| json!({ "jsonrpc": "2.0", "id": body["id"], "result": result });
                    let streamed = |result: Value| {
                        let progress = json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": {} });
                        (200, "content-type: text/event-stream\r\n".to_owned(), format!("data: {progress}\n\nevent: message\ndata: {}\n\n", answer(result)).into_bytes())
                    };
                    match (path.as_str(), body["method"].as_str()) {
                        ("/v1/capabilities", _) if shared.down => (503, String::new(), Vec::new()),
                        ("/v1/capabilities", _) => (200, "content-type: application/json\r\n".to_owned(), json!({ "service": "pill-router", "version": "0.3.0", "models": [], "sound": shared.sound }).to_string().into_bytes()),
                        ("/v1/mcp/sound", Some("tools/list")) => (200, "content-type: application/json\r\n".to_owned(), answer(tools()).to_string().into_bytes()),
                        ("/v1/mcp/sound", Some("tools/call")) => match shared.calls.pop_front().expect("a call the test expects") {
                            Say::Result(result) => streamed(result),
                            Say::Later(go, result) => {
                                wait = Some(go);
                                streamed(result)
                            }
                            Say::Status(status) => (status, String::new(), b"upstream said https://signed.example/x?sig=1".to_vec()),
                            Say::Drop => return,
                        },
                        (path, _) if path.starts_with("/v1/sound/files/") => shared.file.clone(),
                        _ => (404, String::new(), b"{}".to_vec()),
                    }
                };
                if let Some(go) = wait {
                    go.notified().await;
                }
                let length = if extra.contains("content-length") { String::new() } else { format!("content-length: {}\r\n", said.len()) };
                let _ = stream.write_all(format!("HTTP/1.1 {status} X\r\n{extra}{length}connection: close\r\n\r\n").as_bytes()).await;
                let _ = stream.write_all(&said).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    Router { url, shared }
}

impl Router {
    fn says(&self, say: Say) {
        self.shared.lock().unwrap().calls.push_back(say);
    }

    fn file(&self, status: u16, headers: &str, bytes: Vec<u8>) {
        self.shared.lock().unwrap().file = (status, headers.to_owned(), bytes);
    }

    /// What it was asked but how it is, since last looked at.
    fn asked(&self) -> Vec<Seen> {
        std::mem::take(&mut self.shared.lock().unwrap().seen).into_iter().filter(|seen| seen.path != "/v1/capabilities" && !seen.path.starts_with("/api/") && seen.path != "/mcp").collect()
    }
}

/// A finished render's result, its file at `url`.
fn finished(task: &str, url: &str) -> Value {
    let said = json!({ "task_id": task, "status": "completed", "seconds": 1.0, "file": { "url": url, "name": "rain.wav", "mime_type": "audio/wav", "size": wav().len() } });
    json!({
        "_meta": { "token": "t" },
        "content": [{ "type": "text", "text": said.to_string() }, { "type": "resource_link", "uri": url, "name": "rain.wav", "mimeType": "audio/wav" }],
        "structuredContent": said,
    })
}

/// What pill-router answers of a render it lost track of: its task named,
/// to be asked for again.
fn lost(task: &str) -> Value {
    let said = json!({ "status": "unknown", "error": { "code": "unknown_outcome", "message": "The render may have happened." }, "task_id": task, "seconds": 1.0 });
    json!({ "content": [{ "type": "text", "text": said.to_string() }], "structuredContent": said, "isError": true })
}

fn pending(task: &str) -> Value {
    let said = json!({ "task_id": task, "status": "pending" });
    json!({ "content": [{ "type": "text", "text": said.to_string() }], "structuredContent": said })
}

/// What pill-router answers of a task it does not have, or no longer.
fn expired() -> Value {
    let said = json!({ "error": { "code": "not_found", "message": EXPIRED } });
    json!({ "content": [{ "type": "text", "text": said.to_string() }], "structuredContent": said, "isError": true })
}

struct World {
    _scratch: Scratch,
    clock: Arc<pill_hub::ManualClock>,
    hub: pill_hub::Hub,
    member: Client,
    router: Router,
    node_id: String,
    node: StandIn,
    film: String,
    other: String,
    calls: u64,
}

async fn world(name: &str) -> World {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(pill_hub::ManualClock::at(T0));
    let mut config = pill_hub::Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = pill_hub::Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let node_id: NodeId = IdGen::new().id(T0);
    member.done("node.pair", json!({ "id": node_id, "name": "Studio", "public_key": pill_hub::keys::digest(NODE_KEY) }));
    let node = match StandIn::hello_full(&format!("ws://{}", hub.node_address()), node_id.as_str(), NODE_KEY, None, false, MCP_FEATURES).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    member.harness("a-harness");
    let film = member.created("project.create", json!({ "name": "Film" }));
    let other = member.created("project.create", json!({ "name": "Other" }));
    let router = router().await;
    member.done("pill_router.connect", json!({ "url": format!("{}/v1", router.url), "key": KEY }));
    let mut w = World { _scratch: scratch, clock, hub, member, router, node_id: node_id.to_string(), node, film, other, calls: 0 };
    w.serving(true).await;
    w
}

impl World {
    /// The hub stopped and started again on the same folder, its machine
    /// back with the turns of `live` still under way.
    async fn restarted(mut self, live: &[ThreadId]) -> World {
        let config = (*self.hub.config).clone();
        let owner = self.member_id().await;
        drop(self.node);
        self.hub.stop().await;
        self.hub = pill_hub::Hub::start(config, self.clock.clone()).await.unwrap();
        self.member = Client::connect(&self.hub.config.socket, json!({ "kind": "member", "member": owner, "key": self.hub.keys.local_key() }));
        self.node = match StandIn::hello_full(&format!("ws://{}", self.hub.node_address()), &self.node_id, NODE_KEY, Some(live), false, MCP_FEATURES).await {
            Greeted::Welcomed(node, _) => node,
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        };
        self.router.asked();
        self
    }

    async fn member_id(&self) -> String {
        self.hub.record.read(|store| store.all::<pill_proto::Member>()).await.unwrap()[0].id.to_string()
    }

    /// `thread` asks for `task`, which the router answers with `says`.
    async fn asks(&mut self, thread: &ThreadId, task: &str, says: Value) -> Value {
        self.router.says(Say::Result(says));
        self.call(thread, "get_audio_result", json!({ "task_id": task })).await
    }

    /// How often a file was fetched since last looked at.
    fn fetched(&self) -> usize {
        self.router.asked().iter().filter(|seen| seen.method == "GET").count()
    }

    /// Has the router say whether it serves Sound, and waits for the hub to
    /// have heard.
    async fn serving(&mut self, available: bool) {
        self.says_of_itself("it serves Sound, or not now", |shared| shared.sound = json!({ "version": 1, "mcp": "/v1/mcp/sound", "available": available }), |status| {
            status.ok && status.sound.as_ref().is_some_and(|sound| sound.available == available)
        })
        .await;
    }

    /// Changes what the router says of itself, has the hub look, and waits
    /// until it kept what `heard` takes.
    async fn says_of_itself(&mut self, what: &str, change: impl FnOnce(&mut Shared), heard: impl Fn(&pill_proto::PillRouterStatus) -> bool) {
        change(&mut self.router.shared.lock().unwrap());
        self.member.done("pill_router.sync", json!({}));
        for _ in 0..600 {
            let ws = self.hub.record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap().unwrap();
            if ws.pill_router.and_then(|pr| pr.status).is_some_and(|status| heard(&status)) {
                // What turns were given is held to it again a moment later.
                tokio::time::sleep(Duration::from_millis(300)).await;
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the hub never heard: {what}");
    }

    /// Sends one call of `thread`'s harness, and waits until the router has
    /// it: its call id, to be answered later.
    async fn start(&mut self, thread: &ThreadId, tool: &str) -> String {
        self.calls += 1;
        let call_id = format!("s-{}", self.calls);
        self.node.send(&request_in(&call_id, thread, server_id().as_str(), "session-1", json!({ "jsonrpc": "2.0", "id": self.calls, "method": "tools/call", "params": { "name": tool, "arguments": {} } }), true)).await;
        for _ in 0..400 {
            if self.router.shared.lock().unwrap().seen.iter().any(|seen| seen.body["params"]["name"] == tool) {
                return call_id;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the router was never asked for {tool}");
    }

    async fn thread(&mut self, project: &str) -> (ThreadId, pill_proto::wire::StartTurn) {
        let node_id = self.node_id.clone();
        running(&mut self.member, &mut self.node, &node_id, project).await
    }

    /// One message of `thread`'s harness to the Sound server: its answer.
    async fn say(&mut self, thread: &ThreadId, method: &str, params: Value) -> Value {
        self.calls += 1;
        let call_id = format!("s-{}", self.calls);
        self.node.send(&request_in(&call_id, thread, server_id().as_str(), "session-1", json!({ "jsonrpc": "2.0", "id": self.calls, "method": method, "params": params }), true)).await;
        let reply = reply(&mut self.node, &call_id).await;
        let message = reply.message.unwrap_or_else(|| panic!("no answer: {:?}", reply.error));
        assert_eq!(message["id"], self.calls);
        let text = message.to_string();
        assert!(!text.contains(KEY) && !text.contains("http") && !text.contains(&self.router.url["http://".len()..]) && !text.contains("_meta"), "no address, key or meta: {text}");
        message
    }

    async fn call(&mut self, thread: &ThreadId, tool: &str, arguments: Value) -> Value {
        self.say(thread, "tools/call", json!({ "name": tool, "arguments": arguments, "_meta": { "progressToken": 1 } })).await["result"].clone()
    }

    fn uploads(&self) -> std::path::PathBuf {
        self.hub.config.data.join("uploads")
    }

    /// Whether no file is left where one is written as it comes.
    fn staged(&self) -> usize {
        std::fs::read_dir(self.uploads().join(attachments::STAGING)).map_or(0, Iterator::count)
    }
}

fn error_code(result: &Value) -> &str {
    assert_eq!(result["isError"], true, "{result}");
    let code = result["structuredContent"]["error"]["code"].as_str().unwrap_or_default();
    let text: Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(text, result["structuredContent"], "said alike as text");
    code
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_work_thread_is_given_sounds_five_tools_while_the_router_serves_it() {
    let mut w = world("sound-given").await;
    let (film, server) = (w.film.clone(), server_id().to_string());
    let (thread, turn) = w.thread(&film).await;
    let given: Vec<_> = turn.mcp_servers.iter().map(|s| (s.id.as_str(), s.name.as_str(), s.local)).collect();
    assert_eq!(given, [(server.as_str(), "sound", false)]);
    assert!(!serde_json::to_string(&turn).unwrap().contains(&w.router.url), "a turn is told no address");
    w.router.asked();

    // Its session is the hub's own: nothing of it reaches pill-router.
    let opened = w.say(&thread, "initialize", json!({ "protocolVersion": "2025-11-25", "capabilities": {} })).await;
    assert_eq!((opened["result"]["protocolVersion"].as_str(), opened["result"]["capabilities"].clone()), (Some("2025-11-25"), json!({ "tools": {} })));
    w.node.send(&request_in("n-1", &thread, &server, "session-1", json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }), false)).await;
    assert_eq!(w.say(&thread, "ping", json!({})).await["result"], json!({}));
    assert_eq!(w.say(&thread, "resources/list", json!({})).await["error"]["code"], -32601);
    assert!(w.router.asked().is_empty());

    let listed = w.say(&thread, "tools/list", json!({})).await;
    let names: Vec<&str> = listed["result"]["tools"].as_array().unwrap().iter().filter_map(|tool| tool["name"].as_str()).collect();
    assert_eq!(names, pill_hub::sound_mcp::TOOLS);
    // With no address or `_meta` at any depth (`say` looks for both), its
    // schemas still schemas, and each render's caution with it.
    for tool in listed["result"]["tools"].as_array().unwrap() {
        let (name, said) = (tool["name"].as_str().unwrap(), tool["description"].as_str().unwrap());
        assert!(said.starts_with(&format!("{name}, see [address removed]")), "{said}");
        assert_eq!(said.contains("confirm with the user before rendering it again"), pill_hub::sound_mcp::RENDERS.contains(&name), "{said}");
        assert_eq!(said.ends_with("Only tasks started in this thread can be looked up here; share a finished clip with other threads using its pill-att:// attachment ID."), name == "get_audio_result", "{said}");
        assert_eq!(tool["inputSchema"], json!({ "type": "object", "properties": { "text": { "type": "string", "description": "As [address removed] says" } } }));
        assert_eq!(tool["annotations"], json!({ "title": name }));
    }
    let asked = w.router.asked();
    assert_eq!(asked.iter().map(|seen| (seen.method.as_str(), seen.path.as_str(), seen.authorization.clone())).collect::<Vec<_>>(), [("POST", "/v1/mcp/sound", Some(format!("Bearer {KEY}")))]);

    // Any other tool, one it lists too, is refused before it hears of it.
    for tool in ["list_generations", "create_voice", "Generate_Audio", "generate_audio ", ""] {
        let refused = w.say(&thread, "tools/call", json!({ "name": tool, "arguments": {} })).await;
        assert_eq!(refused["error"]["code"], pill_proto::MCP_ACCESS_DENIED, "{tool:?}");
    }
    assert!(w.router.asked().is_empty());
    // One of the five goes on, its name and arguments alone.
    w.router.says(Say::Result(json!({ "content": [{ "type": "text", "text": "a voice, sampled at https://signed.example/v" }], "structuredContent": { "voices": [] } })));
    let voices = w.call(&thread, "list_voices", json!({ "query": "warm" })).await;
    assert_eq!(voices["content"][0]["text"], "a voice, sampled at [address removed]");
    let asked = w.router.asked();
    assert_eq!(asked[0].body["params"], json!({ "name": "list_voices", "arguments": { "query": "warm" } }));

    // No account free: still the turn's that has it, given to no later one.
    w.serving(false).await;
    assert!(w.say(&thread, "tools/list", json!({})).await["result"]["tools"].is_array());
    assert!(w.thread(&film).await.1.mcp_servers.is_empty());
    // Named no longer: taken away mid-turn; served again, given again.
    w.says_of_itself("it has no Sound", |shared| shared.sound = Value::Null, |status| status.ok && status.sound.is_none()).await;
    closed_all(&mut w.node, &server).await;
    let refused = w.say(&thread, "tools/list", json!({})).await;
    assert_eq!(refused["error"]["code"], pill_proto::MCP_ACCESS_DENIED);
    assert!(w.thread(&film).await.1.mcp_servers.is_empty());
    w.serving(true).await;
    assert_eq!(w.thread(&film).await.1.mcp_servers.len(), 1);
    // Disconnected: gone the same way.
    let (last, _) = w.thread(&film).await;
    w.member.done("pill_router.disconnect", json!({}));
    closed_all(&mut w.node, &server).await;
    assert_eq!(w.say(&last, "tools/list", json!({})).await["error"]["code"], pill_proto::MCP_ACCESS_DENIED);
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_finished_sound_is_kept_for_its_thread_and_project_alone() {
    let mut w = world("sound-kept").await;
    let (film, other) = (w.film.clone(), w.other.clone());
    let (maker, _) = w.thread(&film).await;
    let (beside, _) = w.thread(&film).await;
    let (outside, _) = w.thread(&other).await;
    w.router.asked();
    // Its address names another host: never asked, the owner's router is.
    w.router.says(Say::Result(finished("snd_1", "https://cdn.elsewhere.example/v1/sound/files/f-1.wav")));
    let made = w.call(&maker, "generate_audio", json!({ "prompt": "rain" })).await;
    let said = &made["structuredContent"];
    let id = AttachmentId::parse(said["file"]["attachment_id"].as_str().unwrap_or_else(|| panic!("{made}"))).unwrap();
    let uri = format!("pill-att://{id}");
    assert_eq!((said["file"]["url"].as_str(), said["task_id"].as_str()), (Some(uri.as_str()), Some("snd_1")));
    assert!(said["save_hint"].as_str().unwrap().contains(&format!("[name]({uri})")));
    assert_eq!(&serde_json::from_str::<Value>(made["content"][0]["text"].as_str().unwrap()).unwrap(), said);
    assert_eq!(made["content"][1], json!({ "type": "resource_link", "uri": uri, "name": "rain.wav", "mimeType": "audio/wav" }));
    let asked: Vec<_> = w.router.asked().into_iter().map(|seen| (seen.method, seen.path, seen.authorization)).collect();
    let bearer = Some(format!("Bearer {KEY}"));
    assert_eq!(asked, [("POST".to_owned(), "/v1/mcp/sound".to_owned(), bearer.clone()), ("GET".to_owned(), "/v1/sound/files/f-1.wav".to_owned(), bearer)]);

    // Kept for good, as its thread's.
    let uploads = w.uploads();
    let meta = attachments::recall(&uploads, &id).expect("kept");
    assert_eq!((meta.name.as_str(), meta.mime.as_str(), std::fs::read(&meta.path).unwrap()), ("rain.wav", "audio/wav", wav()));
    assert_eq!(attachments::made_in(&uploads, &id).as_deref(), Some(maker.as_str()));
    assert_eq!(attachments::owner_of(&uploads, &id).as_deref(), Some(attachments::OWNER));
    assert!(attachments::carried_into(&uploads, &id, &film.parse().unwrap()));
    assert!(!attachments::unsent_upload(&uploads, &id) && !attachments::forget_unsent(&uploads, &id));
    assert_eq!(w.staged(), 0);

    // Its thread and its project's read it; another project's does not, by
    // any way a thread or its screen has.
    let read = |client: &mut Client, args: Value| client.try_get("read", json!({ "name": "attachment.file", "args": args }));
    for (thread, may) in [(&maker, true), (&beside, true), (&outside, false)] {
        let mut its = connect_thread(&w.hub, thread, T0);
        assert_eq!(read(&mut its, json!({ "attachment": id })).is_ok(), may, "read by {thread}");
        let (_, refused) = w.hub.tools.call_as_thread(thread, &format!("save-{thread}"), "attachment_save", json!({ "attachment": id, "to": "rain.wav" })).await;
        // Let past the file's walls, it is stopped by its machine, which
        // saves no files.
        let refused = refused.expect("this machine saves no files");
        assert_eq!(refused.contains("no file is kept"), !may, "saved by {thread}: {refused}");
    }
    let shown = read(&mut w.member, json!({ "attachment": id, "thread": maker })).expect("shown in its thread");
    assert_eq!(pill_proto::sandbox_tunnel::b64_decode(shown["bytes_b64"].as_str().unwrap()).unwrap(), wav());
    w.member.try_get("read", json!({ "name": "files.stream_ticket", "args": { "target": { "kind": "attachment", "attachment": id, "thread": maker } } })).expect("streamed to the member");
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_task_is_its_own_threads_to_ask_for() {
    let mut w = world("sound-tasks").await;
    let film = w.film.clone();
    let (maker, _) = w.thread(&film).await;
    let (other, _) = w.thread(&film).await;
    w.router.says(Say::Result(pending("snd_7")));
    assert_eq!(w.call(&maker, "extend_audio", json!({})).await["structuredContent"]["status"], "pending");
    w.router.asked();
    for (thread, arguments) in [(&other, json!({ "task_id": "snd_7" })), (&maker, json!({ "task_id": "snd_8" })), (&maker, json!({})), (&maker, json!({ "task_id": 7 }))] {
        let refused = w.call(thread, "get_audio_result", arguments.clone()).await;
        assert_eq!((error_code(&refused), refused["structuredContent"]["error"]["message"].as_str()), ("not_found", Some(NOT_FOUND)), "{arguments}");
    }
    assert!(w.router.asked().is_empty(), "never asked of pill-router");
    // Its own: asked for, and kept as it is finished.
    w.router.says(Say::Result(pending("snd_7")));
    w.router.says(Say::Result(finished("snd_7", "/v1/sound/files/f7")));
    assert_eq!(w.call(&maker, "get_audio_result", json!({ "task_id": "snd_7" })).await["structuredContent"]["status"], "pending");
    let done = w.call(&maker, "get_audio_result", json!({ "task_id": "snd_7" })).await;
    assert!(done["structuredContent"]["file"]["attachment_id"].is_string(), "{done}");
    // Asked for once more: the same file, not fetched again.
    w.router.says(Say::Result(finished("snd_7", "/v1/sound/files/f7")));
    assert_eq!(w.call(&maker, "get_audio_result", json!({ "task_id": "snd_7" })).await, done);
    assert_eq!(w.router.asked().iter().filter(|seen| seen.method == "GET").count(), 1);
    // Its answer names no task: it is of the one asked for.
    let mut unnamed = finished("snd_7", "/v1/sound/files/f7");
    unnamed["structuredContent"].as_object_mut().unwrap().remove("task_id");
    w.router.says(Say::Result(unnamed));
    let again = w.call(&maker, "get_audio_result", json!({ "task_id": "snd_7" })).await;
    assert_eq!(again["structuredContent"]["file"]["attachment_id"], done["structuredContent"]["file"]["attachment_id"], "{again}");
    // It names another: refused, nothing fetched, and still to be asked for.
    for another in [json!("snd_8"), json!(""), json!(7)] {
        let mut other = finished("snd_7", "/v1/sound/files/f8");
        other["structuredContent"]["task_id"] = another.clone();
        w.router.says(Say::Result(other));
        let refused = w.call(&maker, "get_audio_result", json!({ "task_id": "snd_7" })).await;
        assert_eq!((error_code(&refused), refused["structuredContent"]["task_id"].as_str()), ("unavailable", Some("snd_7")), "{another}");
    }
    assert!(w.router.asked().iter().all(|seen| seen.method != "GET"));
    // Another thread's answer that names it takes it from no one.
    w.router.says(Say::Result(pending("snd_7")));
    w.call(&other, "generate_audio", json!({})).await;
    assert_eq!(error_code(&w.call(&other, "get_audio_result", json!({ "task_id": "snd_7" })).await), "not_found");
    w.hub.stop().await;
}

/// Step 2 P2-1: a render pill-router lost track of names its task beside
/// its error. It is its thread's to ask for until it is found finished,
/// and no other's; nothing is rendered twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_render_lost_track_of_can_still_be_asked_for() {
    let mut w = world("sound-lost").await;
    let film = w.film.clone();
    let (maker, _) = w.thread(&film).await;
    let (other, _) = w.thread(&film).await;
    w.router.asked();
    w.router.says(Say::Result(lost("snd_9")));
    let said = w.call(&maker, "generate_audio", json!({ "description": "rain" })).await;
    assert_eq!((error_code(&said), said["structuredContent"]["task_id"].as_str()), ("unknown_outcome", Some("snd_9")));
    assert_eq!(error_code(&w.call(&other, "get_audio_result", json!({ "task_id": "snd_9" })).await), "not_found");
    for answer in [lost("snd_9"), pending("snd_9"), finished("snd_9", "/v1/sound/files/f9")] {
        w.router.says(Say::Result(answer));
    }
    assert_eq!(error_code(&w.call(&maker, "get_audio_result", json!({ "task_id": "snd_9" })).await), "unknown_outcome");
    assert_eq!(w.call(&maker, "get_audio_result", json!({ "task_id": "snd_9" })).await["structuredContent"]["status"], "pending");
    let done = w.call(&maker, "get_audio_result", json!({ "task_id": "snd_9" })).await;
    assert!(done["structuredContent"]["file"]["attachment_id"].is_string(), "{done}");
    let renders = w.router.asked().iter().filter(|seen| seen.body["params"]["name"] == "generate_audio").count();
    assert_eq!(renders, 1);
    w.hub.stop().await;
}

/// The hub started again: a finished task is still its own thread's to ask
/// for, and is given the file it has, not fetched again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_finished_task_is_its_threads_after_a_restart() {
    let mut w = world("sound-restart-done").await;
    let film = w.film.clone();
    let (maker, _) = w.thread(&film).await;
    let (other, _) = w.thread(&film).await;
    w.router.says(Say::Result(finished("snd_1", "/v1/sound/files/f1")));
    let made = w.call(&maker, "generate_audio", json!({})).await;
    assert!(made["structuredContent"]["file"]["attachment_id"].is_string(), "{made}");

    let mut w = w.restarted(&[maker.clone(), other.clone()]).await;
    for (thread, task) in [(&other, "snd_1"), (&maker, "snd_2")] {
        let refused = w.call(thread, "get_audio_result", json!({ "task_id": task })).await;
        assert_eq!((error_code(&refused), refused["structuredContent"]["error"]["message"].as_str()), ("not_found", Some(NOT_FOUND)), "{task}");
    }
    assert!(w.router.asked().is_empty(), "never asked of pill-router");
    assert_eq!(w.asks(&maker, "snd_1", finished("snd_1", "/v1/sound/files/f1")).await, made);
    assert_eq!(w.fetched(), 0);
    // Another thread's answer that names it takes it from no one still.
    w.router.says(Say::Result(pending("snd_1")));
    w.call(&other, "generate_audio", json!({})).await;
    assert_eq!(error_code(&w.call(&other, "get_audio_result", json!({ "task_id": "snd_1" })).await), "not_found");
    assert_eq!(w.asks(&maker, "snd_1", finished("snd_1", "/v1/sound/files/f1")).await, made);
    w.hub.stop().await;
}

/// The hub started again under a render not finished, or lost track of: it
/// is asked for as before, and kept once it is finished.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_render_under_way_can_be_asked_for_after_a_restart() {
    let mut w = world("sound-restart-pending").await;
    let film = w.film.clone();
    let (maker, _) = w.thread(&film).await;
    for answer in [pending("snd_1"), lost("snd_2")] {
        w.router.says(Say::Result(answer));
        w.call(&maker, "generate_audio", json!({})).await;
    }
    let mut w = w.restarted(std::slice::from_ref(&maker)).await;
    for task in ["snd_1", "snd_2"] {
        assert_eq!(w.asks(&maker, task, pending(task)).await["structuredContent"]["status"], "pending", "{task}");
        let done = w.asks(&maker, task, finished(task, "/v1/sound/files/f")).await;
        assert!(done["structuredContent"]["file"]["attachment_id"].is_string(), "{task}: {done}");
        assert_eq!(w.fetched(), 1, "{task}");
        assert_eq!(w.asks(&maker, task, finished(task, "/v1/sound/files/f")).await, done, "{task}");
        assert_eq!(w.fetched(), 0, "{task}: not fetched again");
    }
    w.hub.stop().await;
}

/// A finished task pill-router no longer has is answered as it was, before
/// the hub starts again and after, while its file is there; then, as one
/// never finished, with pill-router's own words.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_finished_task_outlives_pill_routers_keeping_of_it() {
    let mut w = world("sound-expired").await;
    let film = w.film.clone();
    let (maker, _) = w.thread(&film).await;
    let (other, _) = w.thread(&film).await;
    w.router.says(Say::Result(finished("snd_1", "/v1/sound/files/f1")));
    let made = w.call(&maker, "generate_audio", json!({})).await;
    let id = AttachmentId::parse(made["structuredContent"]["file"]["attachment_id"].as_str().unwrap_or_else(|| panic!("{made}"))).unwrap();
    w.router.says(Say::Result(pending("snd_2")));
    w.call(&maker, "generate_audio", json!({})).await;
    w.router.asked();
    assert_eq!(w.asks(&maker, "snd_1", expired()).await, made);

    let mut w = w.restarted(&[maker.clone(), other.clone()]).await;
    assert_eq!(w.asks(&maker, "snd_1", expired()).await, made);
    assert_eq!((made["isError"].as_bool(), w.fetched()), (Some(false), 0));
    assert_eq!(error_code(&w.call(&other, "get_audio_result", json!({ "task_id": "snd_1" })).await), "not_found");
    // Any other failure is said as it is.
    assert_eq!(error_code(&w.asks(&maker, "snd_1", lost("snd_1")).await), "unknown_outcome");

    let words = |said: &Value| (error_code(said).to_owned(), said["structuredContent"]["error"]["message"].as_str().map(str::to_owned));
    let gone = ("not_found".to_owned(), Some(EXPIRED.to_owned()));
    assert_eq!(words(&w.asks(&maker, "snd_2", expired()).await), gone, "never finished");
    attachments::forget(&w.uploads(), &id);
    assert_eq!(words(&w.asks(&maker, "snd_1", expired()).await), gone, "its file is gone");
    w.hub.stop().await;
}

/// What `keys.db` keeps of an answer is what its thread was given: no
/// address, key or `_meta`, whatever pill-router said. One too long is not
/// kept at all, and is made again from its file.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_is_kept_with_no_address_or_key_and_only_up_to_its_most() {
    let mut w = world("sound-stored").await;
    let film = w.film.clone();
    let (maker, _) = w.thread(&film).await;
    let host = w.router.url["http://".len()..].to_owned();
    let stored = |w: &World, task: &str| -> (Option<String>, Option<String>) {
        let db = rusqlite::Connection::open_with_flags(w.hub.config.data.join("keys.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        db.query_row("SELECT attachment_id, result_json FROM sound_task WHERE task_id = ?1", [task], |row| Ok((row.get(0)?, row.get(1)?))).unwrap()
    };
    let saying = |w: &World, task: &str, more: Value| {
        let mut said = finished(task, &format!("{}/v1/sound/files/f1", w.router.url));
        said["structuredContent"].as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        said["content"][0]["text"] = json!(said["structuredContent"].to_string());
        said["content"].as_array_mut().unwrap().push(json!({ "type": "text", "text": format!("made at {} ({host}) with {KEY}", w.router.url) }));
        said
    };
    let leaky = json!({ "_meta": { "token": "t" }, "seen": [{ "_meta": 1, "at": format!("{}/v1/mcp/sound", w.router.url), "host": host.clone(), "sent": format!("Bearer {KEY}") }] });
    let answer = saying(&w, "snd_1", leaky);
    for leak in [KEY, "_meta", "http://", &host] {
        assert!(answer.to_string().contains(leak), "the router says {leak}");
    }
    w.router.says(Say::Result(answer));
    let made = w.call(&maker, "generate_audio", json!({})).await;
    let (file, kept) = stored(&w, "snd_1");
    let kept = kept.expect("its answer is kept");
    assert_eq!(file.as_deref(), made["structuredContent"]["file"]["attachment_id"].as_str());
    assert_eq!(serde_json::from_str::<Value>(&kept).unwrap(), made);
    for leak in [KEY, "Bearer sk-", "_meta", "http", &host] {
        assert!(!kept.contains(leak), "{leak} is kept: {kept}");
    }

    let long = saying(&w, "snd_2", json!({ "notes": "x".repeat(64 * 1024) }));
    w.router.says(Say::Result(long));
    let made = w.call(&maker, "generate_audio", json!({})).await;
    let file = &made["structuredContent"]["file"];
    assert!(made["structuredContent"]["notes"].is_string() && file["attachment_id"].is_string(), "given whole");
    assert_eq!(stored(&w, "snd_2"), (file["attachment_id"].as_str().map(str::to_owned), None));
    let again = w.asks(&maker, "snd_2", expired()).await;
    let said = &again["structuredContent"];
    assert_eq!((again["isError"].as_bool(), said["task_id"].as_str(), said["status"].as_str()), (Some(false), Some("snd_2"), Some("completed")));
    assert_eq!((&said["file"], said.get("notes")), (file, None));
    w.hub.stop().await;
}

/// Step 2 P2-2: a router with no account free, or one a look failed to
/// reach, takes nothing from a turn that has Sound: its render under way is
/// answered and kept, and its tasks can be asked for. No new turn is given
/// it meanwhile.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_render_under_way_outlives_a_router_with_no_account_free_or_a_failed_look() {
    let mut w = world("sound-passing").await;
    let film = w.film.clone();
    let (maker, _) = w.thread(&film).await;
    w.router.says(Say::Result(pending("snd_1")));
    w.call(&maker, "generate_audio", json!({})).await;
    for down in [false, true] {
        w.router.asked();
        let go = Arc::new(tokio::sync::Notify::new());
        w.router.says(Say::Later(go.clone(), finished("snd_2", "/v1/sound/files/f2")));
        let under_way = w.start(&maker, "extend_audio").await;
        if down {
            w.says_of_itself("it is down", |shared| shared.down = true, |status| !status.ok && status.sound.is_some()).await;
        } else {
            w.serving(false).await;
        }
        w.router.says(Say::Result(pending("snd_1")));
        assert_eq!(w.call(&maker, "get_audio_result", json!({ "task_id": "snd_1" })).await["structuredContent"]["status"], "pending", "down: {down}");
        go.notify_one();
        let done = reply(&mut w.node, &under_way).await.message.expect("answered");
        assert!(done["result"]["structuredContent"]["file"]["attachment_id"].is_string(), "down {down}: {done}");
        assert!(w.thread(&film).await.1.mcp_servers.is_empty(), "down {down}: given to no new turn");
        w.router.shared.lock().unwrap().down = false;
        w.serving(true).await;
        assert_eq!(w.thread(&film).await.1.mcp_servers.len(), 1, "down {down}: given again");
    }
    w.hub.stop().await;
}

/// Step 2 P2-2: Sound taken away for good under a render: its caller is
/// answered at once that it may have happened, never left to wait its time
/// out; any other call is told it is not the thread's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_render_whose_server_is_taken_away_is_answered_at_once() {
    let mut w = world("sound-revoked").await;
    let film = w.film.clone();
    for how in ["switched off", "named no longer", "disconnected"] {
        let (maker, _) = w.thread(&film).await;
        w.router.asked();
        let never = Arc::new(tokio::sync::Notify::new());
        w.router.says(Say::Later(never.clone(), finished("snd_1", "/v1/sound/files/f1")));
        let render = w.start(&maker, "generate_audio").await;
        w.router.says(Say::Later(never.clone(), json!({ "content": [] })));
        let read = w.start(&maker, "list_voices").await;
        match how {
            "switched off" => drop(w.member.done("pill_router.update", json!({ "enabled": false, "verify": false }))),
            "named no longer" => w.says_of_itself(how, |shared| shared.sound = Value::Null, |status| status.ok && status.sound.is_none()).await,
            _ => drop(w.member.done("pill_router.disconnect", json!({}))),
        }
        let mut answers = std::collections::HashMap::new();
        let both = [render.clone(), read.clone()];
        tokio::time::timeout(Duration::from_secs(10), async {
            while answers.len() < 2 {
                let reply = w.node.until("an MCP reply", |frame| if let pill_proto::wire::HubFrame::McpProxyReply(reply) = frame { both.contains(&reply.call_id).then(|| reply.clone()) } else { None }).await;
                answers.insert(reply.call_id.clone(), reply.message.expect("a message"));
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{how}: not answered at once"));
        assert_eq!(error_code(&answers[&render]["result"]), "unknown_outcome", "{how}");
        assert_eq!(answers[&read]["error"]["code"], pill_proto::MCP_ACCESS_DENIED, "{how}");
        assert_eq!(w.router.asked().len(), 2, "{how}: each asked once");
        if how == "switched off" {
            w.member.done("pill_router.update", json!({ "enabled": true, "verify": false }));
        } else if how == "named no longer" {
            w.serving(true).await;
        }
    }
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_render_is_asked_for_once_whatever_becomes_of_its_answer() {
    let mut w = world("sound-once").await;
    let film = w.film.clone();
    let (maker, _) = w.thread(&film).await;
    let unknown = json!({ "error": { "code": "unknown_outcome", "message": "it may have rendered" } });
    let unknown = json!({ "isError": true, "content": [{ "type": "text", "text": unknown.to_string() }], "structuredContent": unknown });
    w.router.asked();
    for tool in pill_hub::sound_mcp::RENDERS {
        for (say, code) in [
            (Say::Drop, "unknown_outcome"),
            (Say::Status(500), "unknown_outcome"),
            (Say::Status(503), "unknown_outcome"),
            (Say::Status(404), "unavailable"),
            (Say::Status(401), "unavailable"),
            (Say::Status(307), "unavailable"),
            (Say::Result(unknown.clone()), "unknown_outcome"),
        ] {
            w.router.says(say);
            let failed = w.call(&maker, tool, json!({ "prompt": "rain" })).await;
            assert_eq!(error_code(&failed), code, "{tool}");
            assert_eq!(w.router.asked().len(), 1, "{tool} asked once: {code}");
        }
    }
    // One that changes nothing is only unavailable.
    w.router.says(Say::Drop);
    assert_eq!(error_code(&w.call(&maker, "get_voice", json!({ "voice_id": "v" })).await), "unavailable");
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sound_whose_file_cannot_be_kept_is_said_so_and_may_be_asked_for_again() {
    let mut w = world("sound-unkept").await;
    let film = w.film.clone();
    let (maker, _) = w.thread(&film).await;
    w.router.asked();
    // An address that is none of its files is never asked for.
    for url in ["https://evil.example/x", "/v1/sound/files/../../admin", "/v1/sound/files/a/b", "/v1/sound/files/a?sig=1", "/v1/sound/files/a#b", "file:///etc/passwd"] {
        w.router.says(Say::Result(finished("snd_1", url)));
        assert_eq!(error_code(&w.call(&maker, "generate_audio", json!({})).await), "unavailable", "{url}");
        assert!(w.router.asked().iter().all(|seen| seen.method == "POST"), "{url} never asked for");
    }
    for (status, headers, bytes, why) in [
        (404, "", wav(), "gone"),
        (500, "", wav(), "failing"),
        (302, "location: http://169.254.169.254/latest\r\n", Vec::new(), "a redirect"),
        (200, "", b"<html>not a sound</html>".to_vec(), "no WAV"),
        (200, "", Vec::new(), "empty"),
        (200, "content-length: 67108865\r\n", wav(), "over 64 MiB"),
        (200, "content-length: 9000\r\n", wav(), "broken off"),
    ] {
        w.router.file(status, headers, bytes);
        w.router.says(Say::Result(finished("snd_2", "/v1/sound/files/f2")));
        let failed = w.call(&maker, "generate_audio", json!({})).await;
        // One too large never will fit: not to be asked for again.
        let task = (why != "over 64 MiB").then_some("snd_2");
        assert_eq!((error_code(&failed), failed["structuredContent"]["task_id"].as_str()), ("unavailable", task), "{why}");
        let words = failed["structuredContent"]["error"]["message"].as_str().unwrap();
        assert_eq!((words.contains("get_audio_result"), words.contains("Do not ask for it again")), (task.is_some(), task.is_none()), "{why}: {words}");
        assert_eq!(w.router.asked().iter().filter(|seen| seen.method == "GET").count(), 1, "{why}");
        assert_eq!(w.staged(), 0, "{why}: nothing left behind");
    }
    // Asked for again once it can be.
    w.router.file(200, "", wav());
    w.router.says(Say::Result(finished("snd_2", "/v1/sound/files/f2")));
    let done = w.call(&maker, "get_audio_result", json!({ "task_id": "snd_2" })).await;
    assert!(done["structuredContent"]["file"]["attachment_id"].is_string(), "{done}");
    w.hub.stop().await;
}
