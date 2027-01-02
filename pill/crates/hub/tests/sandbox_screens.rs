//! Cloud sandboxes' screens through the hub (Plugin API v1.6), end to end:
//! the agent's three tools, the member's take over, and VNC carried from the
//! app to the provider.
//!
//! The provider is a stand-in `pill-sandbox-instabox` (a shell script on
//! this process's `PATH`): each sandbox is a folder `exec` really runs in, so
//! the job that makes one is a real one; its screen answers from files beside
//! it. Every test's hub has a key of its own, which says which folder is its
//! own. The provider's VNC is a stand-in WebSocket server in this process.
//!
//! A binary of its own: it changes `PATH`, which other groups' hubs read.
//!
//! Run with `cargo test -p pill-hub --test sandbox_screens`.
#![cfg(unix)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use common::*;
use futures_util::{SinkExt, StreamExt};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::{Actor, IntegrationSessionId, IntegrationSessionRow, IntegrationSessionState, IntegrationSessionStopReason, Job, LiveStreamMode, MemberId, SandboxOs, ScreenController, ThreadId, SESSION_VNC_PROTOCOL};
use serde_json::{json, Value};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http;
use tokio_tungstenite::tungstenite::{Error, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

const WITHIN: Duration = Duration::from_secs(60);

/// A 1x1 PNG.
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

/// The stand-in provider. Beside its folder's calls (`calls`: every
/// `screen-...` command as it was asked; `actions`: what each action was
/// given on stdin; `created`; `destroyed`), files that change what it does:
/// `human`: a person drives the screen by its own word; `action-says`: what
/// the next input answers instead (then gone); `vnc-url`; `vnc-says`: the
/// whole of `screen-vnc`'s answer instead; `create-fails`; `start-fails`;
/// `destroy-fails`; `destroy-slow`: it takes 2 s, begun in `destroying`.
const PLUGIN: &str = r#"#!/bin/sh
c="$1"; shift
if [ "$c" = describe ]; then
  echo '{"api":1,"name":"instabox.sh","secrets":["INSTABOX_API_KEY"],"create":["project","ttl","isolated","os","size"],"fields":{"active_count":true,"live_sandboxes":true,"stop_action":true},"capabilities":{"endpoint":true,"resume":true,"screen":true,"screen_stream":true,"screen_vnc":true},"resources":{"sizes":[{"name":"default","vcpu":4,"ram_gb":8}],"default_vcpu":4,"default_ram_gb":8,"windows":{"sizes":[{"name":"default","vcpu":4,"ram_gb":8}],"license_surcharge":true},"android":{"default_vcpu":4,"default_ram_gb":8},"macos":{"min_lease_hours":24}}}'; exit 0
fi
here="$(cat "$(dirname "$0")/by-key/$INSTABOX_API_KEY")" || { echo '{"error":{"code":"unauthorized","message":"no such key"}}'; exit 1; }
root="$here/boxes"; mkdir -p "$root"
gone() { echo '{"error":{"code":"not_found","message":"no such sandbox"}}'; exit 1; }
case "$c" in
create)
  [ -f "$here/create-fails" ] && { echo '{"error":{"code":"unavailable","message":"no room today"}}'; exit 1; }
  echo "$*" >> "$here/created"
  n="m_$$"; mkdir -p "$root/$n"; echo "{\"id\":\"$n\",\"state\":\"running\"}" ;;
status) [ -d "$root/$2" ] || gone; echo "{\"id\":\"$2\",\"state\":\"running\"}" ;;
exec) shift; id="$1"; shift; [ -d "$root/$id" ] || gone; cd "$root/$id" && HOME="$root/$id" TMPDIR="$root/$id" "$@" ;;
destroy) [ -f "$here/destroy-slow" ] && { echo "$2" >> "$here/destroying"; sleep 2; }
  [ -f "$here/destroy-fails" ] && { echo "$2" >> "$here/refused"; echo '{"error":{"code":"unavailable","message":"not now"}}'; exit 1; }
  echo "$2" >> "$here/destroyed"; [ -d "$root/$2" ] || gone; rm -rf "$root/$2"; echo "{\"id\":\"$2\",\"state\":\"destroyed\"}" ;;
count) echo '{"active":0}' ;;
list) echo '{"sandboxes":[],"next":null}' ;;
screen-*)
  echo "$c $*" >> "$here/calls"
  [ -d "$root/$2" ] || gone
  who=agent; [ -f "$here/human" ] && who=human
  case "$c" in
  screen-start)
    [ -f "$here/start-fails" ] && { echo '{"error":{"code":"screen_failed","message":"no desktop would start"}}'; exit 1; }
    os=linux; prev=""; for a in "$@"; do [ "$prev" = "--os" ] && os="$a"; prev="$a"; done
    w=1280; h=800; [ "$os" = android ] && { w=800; h=1422; }
    echo "{\"running\":true,\"kind\":\"x11\",\"os\":\"$os\",\"controller\":\"$who\",\"agent_pausable\":true,\"width\":$w,\"height\":$h}" ;;
  screen-action)
    input="$(cat)"; echo "$input" >> "$here/actions"
    case "$input" in
    *'"action":"screenshot"'*) echo "{\"ok\":true,\"image_base64\":\"PNG\",\"image_mime\":\"image/png\",\"width\":1,\"height\":1,\"controller\":\"$who\"}" ;;
    *'"action":"accessibility_tree"'*) echo '{"ok":true,"text":"a button"}' ;;
    *) if [ -f "$here/action-says" ]; then said="$(cat "$here/action-says")"; rm "$here/action-says"; echo "$said"; case "$said" in *'"error"'*) exit 1 ;; esac
       else echo "{\"ok\":true,\"controller\":\"$who\"}"; fi ;;
    esac ;;
  screen-takeover) echo "{\"controller\":\"$4\",\"agent_pausable\":true}" ;;
  screen-stream) v=false; case "$*" in *--view-only*) v=true ;; esac
    n=$(cat "$here/streams" 2>/dev/null || echo 0); n=$((n+1)); echo $n > "$here/streams"
    echo "{\"url\":\"https://dashboard.instabox.sh/desktop/$2#token=tok$n\",\"view_only\":$v}" ;;
  screen-stream-revoke) echo '{"revoked":true}' ;;
  screen-vnc) if [ -f "$here/vnc-says" ]; then cat "$here/vnc-says"; else echo "{\"ws_url\":\"$(cat "$here/vnc-url")\",\"credential_header\":\"X-API-Key\",\"credential_prefix\":\"Key \",\"headers\":{\"X-Machine\":\"$2\"},\"subprotocols\":[\"binary\"]}"; fi ;;
  screen-stop) echo '{"stopped":true}' ;;
  esac ;;
*) echo '{"error":{"code":"unsupported","message":"no"}}'; exit 3 ;;
esac
"#;

/// The folder the stand-in is in, first on this process's `PATH` from
/// before any hub here starts.
fn plugins() -> &'static Path {
    static BIN: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    static SET: Once = Once::new();
    let bin = BIN.get_or_init(|| {
        let bin = std::env::temp_dir().join(format!("pill-screens-bin-{}", std::process::id()));
        std::fs::create_dir_all(bin.join("by-key")).unwrap();
        let program = bin.join("pill-sandbox-instabox");
        std::fs::write(&program, PLUGIN.replace("PNG", PNG)).unwrap();
        std::fs::set_permissions(&program, <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755)).unwrap();
        bin
    });
    SET.call_once(|| {
        std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
        std::env::set_var("PILL_HUB_SANDBOX_BESIDE", "off");
    });
    bin
}

struct World {
    scratch: Scratch,
    here: PathBuf,
    key: String,
    hub: Hub,
    client: Client,
    me: Actor,
    provider: String,
    thread: ThreadId,
    calls: u64,
}

async fn world(name: &str) -> World {
    world_with(name, |_| {}).await
}

/// A hub that offers sandboxes' screens (a hidden feature, told by name)
/// and has instabox.sh, whose sandboxes are the stand-in's.
async fn world_with(name: &str, tweak: impl FnOnce(&mut Config)) -> World {
    let bin = plugins();
    let scratch = Scratch::new(name);
    let (data, here) = (scratch.dir.join("hub"), scratch.dir.join("provider"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&here).unwrap();
    let key = format!("ibk-{name}-0123456789abcdef");
    std::fs::write(bin.join("by-key").join(&key), here.display().to_string()).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.clients = Some("127.0.0.1:0".into());
    config.sandbox_loopback_endpoints = true;
    config.features_override = Some(pill_hub::sandbox_screens::FEATURE.into());
    tweak(&mut config);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock).await.unwrap();
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    client.harness("a-harness");
    client.get("secret", json!({ "name": "insta-key", "value": key }));
    client.done("sandbox_provider.add", json!({ "kind": "integrated", "plugin": "instabox.sh", "credential": "insta-key", "use_for_heavy_jobs": true }));
    let provider = client.get("rows", json!({ "kind": "workspace" }))[0]["row"]["sandbox_providers"][0]["id"].as_str().unwrap().to_owned();
    let thread = ThreadId::parse(&client.created("thread.create", json!({ "title": "Drives a screen", "harness": "a-harness" }))).unwrap();
    World { scratch, here, key, hub, client, me: Actor::Member { member: MemberId::parse(&owner).unwrap() }, provider, thread, calls: 0 }
}

impl World {
    async fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let thread = self.thread.clone();
        self.call_as(&thread, tool, args).await
    }

    async fn call_as(&mut self, thread: &ThreadId, tool: &str, args: Value) -> Result<Value, String> {
        self.calls += 1;
        let (content, error) = Box::pin(self.hub.tools.call_as_thread(thread, &format!("call-{}", self.calls), tool, args)).await;
        match error {
            None => Ok(serde_json::from_str(&content).unwrap_or(Value::String(content))),
            Some(why) => Err(why),
        }
    }

    /// A running screen, as its thread started it.
    async fn screen(&mut self, args: Value) -> (IntegrationSessionId, Value) {
        let started = self.start(args).await.expect("started");
        (started["session_id"].as_str().unwrap().parse().unwrap(), started)
    }

    /// A start, the member's yes and the start after it where they are asked.
    async fn start(&mut self, mut args: Value) -> Result<Value, String> {
        let answer = self.call("sandbox_screen_start", args.clone()).await?;
        if answer["status"] != "asked" {
            return Ok(answer);
        }
        let job = self.approved(answer["ask"].as_str().unwrap()).await;
        args["sandbox"] = json!(job.sandbox_id.ok_or(job.log.unwrap_or_default())?);
        self.call("sandbox_screen_start", args).await
    }

    /// A sandbox a job of the thread's kept, running `command` to make it.
    async fn kept(&mut self, command: &str) -> String {
        let job = self.client.created("job.start", json!({ "thread": self.thread, "command": command, "sandbox": { "keep": true, "ttl_s": 7200, "upload": false } }));
        let until = tokio::time::Instant::now() + WITHIN;
        loop {
            let row = self.jobs().await.into_iter().find(|row| row.id.as_str() == job).unwrap();
            if row.state.ended() {
                return row.sandbox_id.expect("kept");
            }
            assert!(tokio::time::Instant::now() < until, "{row:?}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// The job the member's yes to `ask` starts, once it ended.
    async fn approved(&mut self, ask: &str) -> Job {
        let before: Vec<_> = self.jobs().await.into_iter().map(|job| job.id).collect();
        let id = ask.to_owned();
        let row = self.hub.record.read(move |store| store.find::<pill_proto::Ask>(&id)).await.unwrap().unwrap();
        self.client.done("ask.answer", json!({ "ask": ask, "part": row.parts[0].id, "value": { "kind": "yes" } }));
        let until = tokio::time::Instant::now() + WITHIN;
        loop {
            let made = self.jobs().await.into_iter().find(|job| !before.contains(&job.id));
            if let Some(job) = made.filter(|job| job.state.ended()) {
                return job;
            }
            assert!(tokio::time::Instant::now() < until, "the job a yes starts ends");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn session(&self, id: &IntegrationSessionId) -> IntegrationSessionRow {
        let id = id.clone();
        self.hub.record.read(move |store| store.find::<IntegrationSessionRow>(id.as_str())).await.unwrap().unwrap()
    }

    async fn jobs(&self) -> Vec<Job> {
        self.hub.record.read(|store| store.all::<Job>()).await.unwrap()
    }

    async fn takeover(&self, id: &IntegrationSessionId, mode: &str) -> Result<(), pill_proto::Rejected> {
        self.hub.way.send(self.me.clone(), None, "integration_session.takeover", json!({ "session_id": id, "mode": mode }), Vec::new()).await.map(|_| ())
    }

    fn lines(&self, file: &str) -> Vec<String> {
        std::fs::read_to_string(self.here.join(file)).unwrap_or_default().lines().map(str::to_owned).collect()
    }

    fn told(&self, file: &str, text: &str) {
        std::fs::write(self.here.join(file), text).unwrap();
    }

    fn address(&self) -> String {
        std::fs::read_to_string(self.hub.config.data.join(pill_hub::CLIENTS_ADDRESS_FILE)).unwrap()
    }

    fn ticket(&mut self, id: &IntegrationSessionId) -> Value {
        self.client.get("read", json!({ "name": "integration_session.vnc_ticket", "args": { "session_id": id } }))
    }

    /// Opens a screen's VNC as the app does, offering `protocols`.
    async fn vnc(&self, path: &str, protocols: &str) -> Result<Socket, u16> {
        let mut request = format!("ws://{}{path}", self.address()).into_client_request().unwrap();
        request.headers_mut().insert("sec-websocket-protocol", protocols.parse().unwrap());
        match tokio::time::timeout(WITHIN, tokio_tungstenite::connect_async(request)).await.expect("answered") {
            Ok((socket, answer)) => {
                assert_eq!(answer.headers()["sec-websocket-protocol"], SESSION_VNC_PROTOCOL, "its ticket is never said back");
                Ok(socket)
            }
            Err(Error::Http(answer)) => Err(answer.status().as_u16()),
            Err(other) => panic!("{other}"),
        }
    }

    async fn vnc_with(&mut self, id: &IntegrationSessionId) -> Result<Socket, u16> {
        let ticket = self.ticket(id);
        let protocols: Vec<&str> = ticket["protocols"].as_array().unwrap().iter().map(|p| p.as_str().unwrap()).collect();
        self.vnc(ticket["path"].as_str().unwrap(), &protocols.join(", ")).await
    }
}

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// The next message, or how it closed.
async fn next(socket: &mut Socket) -> Result<Vec<u8>, Option<u16>> {
    loop {
        match tokio::time::timeout(WITHIN, socket.next()).await.expect("something came") {
            Some(Ok(Message::Binary(bytes))) => return Ok(bytes),
            Some(Ok(Message::Close(frame))) => return Err(frame.map(|f| f.code.into())),
            Some(Ok(_)) => {}
            None | Some(Err(_)) => return Err(None),
        }
    }
}

/// The provider's VNC: says `RFB`, then gives back what it is sent, a
/// letter before it. What each handshake carried is noted.
async fn provider_vnc(w: &World) -> Arc<Mutex<Vec<http::HeaderMap>>> {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    w.told("vnc-url", &format!("ws://{}/v1/machines/m/vnc?hint=1", listener.local_addr().unwrap()));
    let seen: Arc<Mutex<Vec<http::HeaderMap>>> = Arc::default();
    let noted = seen.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let noted = noted.clone();
            tokio::spawn(async move {
                #[allow(clippy::result_large_err)]
                let check = |request: &tokio_tungstenite::tungstenite::handshake::server::Request, mut answer: tokio_tungstenite::tungstenite::handshake::server::Response| {
                    noted.lock().unwrap().push(request.headers().clone());
                    answer.headers_mut().insert("sec-websocket-protocol", "binary".parse().unwrap());
                    Ok(answer)
                };
                let Ok(mut socket) = tokio_tungstenite::accept_hdr_async(stream, check).await else { return };
                socket.send(Message::Binary(b"RFB 003.008\n".to_vec())).await.unwrap();
                while let Some(Ok(message)) = socket.next().await {
                    if let Message::Binary(bytes) = message {
                        if bytes == b"hang up" {
                            return;
                        }
                        let _ = socket.send(Message::Binary([b"<", bytes.as_slice()].concat())).await;
                    }
                }
            });
        }
    });
    seen
}

/// A screen with no sandbox named: nobody asked, one is made by a job of the
/// thread's own that keeps it a bounded time, its screen started and
/// pictured, driven, and destroyed with it, the record told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_screen_is_made_driven_and_gone_with_its_sandbox() {
    let mut w = world("screens-whole").await;
    let started = w.call("sandbox_screen_start", json!({})).await.expect("started, nobody asked");
    let id: IntegrationSessionId = started["session_id"].as_str().unwrap().parse().unwrap();
    let sandbox = started["sandbox"].as_str().unwrap().to_owned();
    assert_eq!((&started["os"], &started["live_stream_mode"], &started["controller"], &started["sandbox_made"]), (&json!("linux"), &json!("vnc"), &json!("agent"), &json!(true)), "{started}");
    assert_eq!((&started["media_type"], &started["bytes_b64"], &started["screenshot"]), (&json!("image/png"), &json!(PNG), &json!({ "width": 1, "height": 1 })));
    let created = w.lines("created");
    assert!(created.len() == 1 && created[0].contains("--ttl 4500") && created[0].contains("--isolated") && !created[0].contains("--os"), "{created:?}");
    let row = w.session(&id).await;
    assert_eq!((row.sandbox_os, row.live_stream_mode, row.width, row.height, row.controller, row.agent_paused), (Some(SandboxOs::Linux), Some(LiveStreamMode::Vnc), Some(1280), Some(800), Some(ScreenController::Agent), Some(false)));
    assert_eq!((row.label.as_str(), row.thread_id.as_ref(), row.live_url), ("Linux Desktop", Some(&w.thread), None));
    let frames = w.hub.way.sessions().unwrap().frames(&id, None);
    assert_eq!(frames.len(), 1, "whoever watches is shown it");

    let clicked = w.call("sandbox_screen_action", json!({ "session_id": id, "action": "click", "x": 412, "y": 280, "button": null })).await.unwrap();
    assert_eq!((&clicked["ok"], &clicked["bytes_b64"]), (&json!(true), &json!(PNG)), "a picture of what came of it: {clicked}");
    w.call("sandbox_screen_action", json!({ "session_id": id, "action": "type", "text": "hunter2" })).await.unwrap();
    let actions = w.lines("actions");
    assert_eq!(serde_json::from_str::<Value>(&actions[1]).unwrap(), json!({ "action": "click", "x": 412, "y": 280 }));
    assert!(w.lines("calls").iter().all(|call| !call.contains("hunter2")), "what is typed is on no argument");
    let labels: Vec<String> = w.hub.way.sessions().unwrap().frames(&id, None).into_iter().filter_map(|f| f.last_action_label).collect();
    assert_eq!(labels, ["Started the screen", "Clicked (412, 280)", "Typed text"]);
    let read = w.call("sandbox_screen_action", json!({ "session_id": id, "action": "accessibility_tree" })).await.unwrap();
    assert_eq!((&read["text"], read.get("bytes_b64")), (&json!("a button"), None), "{read}");

    // Another thread has none of it.
    let other = ThreadId::parse(&w.client.created("thread.create", json!({ "title": "Another", "harness": "a-harness" }))).unwrap();
    for (tool, args) in [("sandbox_screen_action", json!({ "session_id": id, "action": "screenshot" })), ("sandbox_screen_stop", json!({ "session_id": id })), ("sandbox_screen_start", json!({ "sandbox": sandbox }))] {
        let refused = w.call_as(&other, tool, args).await.unwrap_err();
        assert!(refused.contains("no screen this thread started") || refused.contains("no sandbox a job of yours kept"), "{tool}: {refused}");
    }

    // Nobody was asked to keep it: it is never kept past its screen.
    let refused = w.call("sandbox_screen_stop", json!({ "session_id": id, "destroy_sandbox": false })).await.unwrap_err();
    assert!(refused.contains("goes with it"), "{refused}");
    let row = w.session(&id).await;
    assert_eq!((row.state, row.sandbox_made), (IntegrationSessionState::Active, Some(true)), "as it was");
    let stopped = w.call("sandbox_screen_stop", json!({ "session_id": id })).await.unwrap();
    assert_eq!((&stopped["stopped"], &stopped["sandbox_destroyed"]), (&json!(true), &json!(true)), "{stopped}");
    assert_eq!(w.lines("destroyed"), [sandbox]);
    let row = w.session(&id).await;
    assert_eq!((row.state, row.stop_reason), (IntegrationSessionState::Stopped, Some(IntegrationSessionStopReason::Manual)));
    let jobs = w.jobs().await;
    assert!(jobs.len() == 1 && jobs[0].for_screen && jobs[0].sandbox_destroyed && jobs[0].notify_thread.is_none(), "{jobs:?}");
    let refused = w.call("sandbox_screen_action", json!({ "session_id": id, "action": "screenshot" })).await.unwrap_err();
    assert!(refused.contains("no longer running"), "{refused}");
    w.hub.stop().await;
}

/// Only the hub's own start of a screen goes unasked: a job of the thread's
/// that keeps a sandbox there is asked, whatever its words. A thread whose
/// approvals ask first is asked for a screen too, and the sandbox the
/// member's yes makes is the screen's own: gone with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_screen_goes_unasked_by_the_hubs_word_alone_and_never_past_a_threads_approvals() {
    let mut w = world("screens-asked").await;
    let kept = json!({ "command": ": make a cloud sandbox for a screen, call 1", "sandbox": { "keep": true, "ttl_s": 4500, "upload": false } });
    let asked = w.call("job_start", kept).await.unwrap();
    assert_eq!(asked["output"]["kind"], "raised", "{asked}");
    w.client.done("workspace.set_asks_first", json!({ "asks_first": "commands" }));
    let asked = w.call("sandbox_screen_start", json!({})).await.unwrap();
    assert!(asked["status"] == "asked" && asked["note"].as_str().unwrap().contains("`sandbox`"), "{asked}");
    assert!(w.lines("created").is_empty() && w.jobs().await.is_empty(), "nothing made before the member's yes");
    let job = w.approved(asked["ask"].as_str().unwrap()).await;
    assert!(!job.for_screen, "the member's yes, not the hub's own accord");
    let sandbox = job.sandbox_id.expect("made");
    let (id, started) = w.screen(json!({ "sandbox": sandbox })).await;
    assert_eq!(started["sandbox_made"], true, "{started}");
    // The member said it may be kept: so it may outlast its screen.
    w.call("sandbox_screen_stop", json!({ "session_id": id, "destroy_sandbox": false })).await.unwrap();
    assert!(w.lines("destroyed").is_empty());
    let (id, _) = w.screen(json!({ "sandbox": sandbox })).await;
    w.call("sandbox_screen_stop", json!({ "session_id": id })).await.unwrap();
    assert_eq!(w.lines("destroyed"), [sandbox]);
    w.hub.stop().await;
}

/// C3 through the tools: while the member drives, nothing of the agent's is
/// sent and only looking goes on; and an input whose end is not known is
/// never sent twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_is_held_back_while_a_person_drives_and_never_sends_twice() {
    let mut w = world("screens-gate").await;
    let (id, _) = w.screen(json!({ "os": "android", "label": "Pixel" })).await;
    let row = w.session(&id).await;
    assert_eq!((row.kind.as_str(), row.width.zip(row.height), row.label.as_str()), ("sandbox_android", Some((800, 1422)), "Pixel"));
    let sent = |w: &World| w.lines("actions").iter().filter(|a| !a.contains("screenshot") && !a.contains("accessibility_tree")).count();

    w.takeover(&id, "human").await.unwrap();
    let row = w.session(&id).await;
    assert_eq!((row.controller, row.agent_paused), (Some(ScreenController::Human), Some(true)));
    for args in [json!({ "action": "click", "x": 1, "y": 1 }), json!({ "action": "type", "text": "x" }), json!({ "action": "mcp_tool", "tool": "get_desktop_state" })] {
        let mut args = args;
        args["session_id"] = json!(id);
        let refused = w.call("sandbox_screen_action", args.clone()).await.unwrap_err();
        assert!(refused.contains("\"code\":\"human_in_control\""), "{args}: {refused}");
    }
    assert_eq!(sent(&w), 0, "never sent");
    // Nor stopped from under them, by the agent; they may stop it.
    let refused = w.call("sandbox_screen_stop", json!({ "session_id": id })).await.unwrap_err();
    assert!(refused.contains("\"code\":\"human_in_control\""), "{refused}");
    assert!(w.session(&id).await.state == IntegrationSessionState::Active && w.lines("destroyed").is_empty());
    for looks in ["screenshot", "accessibility_tree", "list_windows"] {
        w.call("sandbox_screen_action", json!({ "session_id": id, "action": looks })).await.unwrap_or_else(|why| panic!("{looks}: {why}"));
    }
    w.takeover(&id, "agent").await.unwrap();
    assert!(w.lines("calls").iter().any(|c| c.contains("--mode agent")), "handed back at the provider");

    // Each may or may not have been done: said so, and sent once.
    for code in ["action_uncertain", "network", "timeout"] {
        let before = sent(&w);
        w.told("action-says", &format!(r#"{{"error":{{"code":"{code}","message":"the line broke"}}}}"#));
        let refused = w.call("sandbox_screen_action", json!({ "session_id": id, "action": "click", "x": 1, "y": 1 })).await.unwrap_err();
        assert!(refused.contains("\"code\":\"action_uncertain\"") && refused.contains("take a `screenshot`"), "{code}: {refused}");
        assert_eq!(sent(&w), before + 1, "{code}: once");
    }
    // One that reached the screen and was not done says why.
    w.told("action-says", r#"{"ok":false,"text":"nothing is there"}"#);
    let refused = w.call("sandbox_screen_action", json!({ "session_id": id, "action": "click", "x": 1, "y": 1 })).await.unwrap_err();
    assert!(refused.contains("nothing is there") && !refused.contains("action_uncertain"), "{refused}");
    // Taken over at the provider itself: held back here too.
    w.told("action-says", r#"{"ok":false,"human_in_control":true}"#);
    let refused = w.call("sandbox_screen_action", json!({ "session_id": id, "action": "click", "x": 1, "y": 1 })).await.unwrap_err();
    assert!(refused.contains("human_in_control"), "{refused}");
    assert_eq!(w.session(&id).await.controller, Some(ScreenController::Human));
    // Arguments that cannot be read say what is wrong, never what was typed.
    let refused = w.call("sandbox_screen_action", json!({ "session_id": id, "action": "type", "text": ["hunter2-hunter2"] })).await.unwrap_err();
    assert!(refused.contains("text") && !refused.contains("hunter2"), "{refused}");
    // An address that is none a browser opens is refused before it is sent.
    let refused = w.call("sandbox_screen_action", json!({ "session_id": id, "action": "open_url", "url": "file:///etc/passwd" })).await.unwrap_err();
    assert!(refused.contains("http:// or https://"), "{refused}");
    w.hub.stop().await;
}

/// A screen started again while a person has it is left as they have it,
/// however it is asked to be shown; and two starts of one sandbox at once are
/// one screen, held by one person.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_is_never_a_way_past_a_person_who_has_the_screen() {
    let mut w = world("screens-held").await;
    let seen = provider_vnc(&w).await;
    for mode in ["vnc", "iframe"] {
        let sandbox = w.kept("true").await;
        let (id, _) = w.screen(json!({ "sandbox": sandbox, "stream_mode": mode })).await;
        let mut watching = if mode == "vnc" { Some(w.vnc_with(&id).await.expect("opened")) } else { None };
        w.takeover(&id, "human").await.unwrap();
        let (calls, view) = (w.lines("calls"), w.hub.way.sessions().unwrap().live_view_url(&id));
        for args in [json!({}), json!({ "stream_mode": "frames" }), json!({ "stream_mode": "iframe" }), json!({ "stream_mode": "vnc", "label": "Mine" })] {
            let mut args = args;
            args["sandbox"] = json!(sandbox);
            let refused = w.call("sandbox_screen_start", args.clone()).await.unwrap_err();
            assert!(refused.contains("\"code\":\"human_in_control\""), "{mode} {args}: {refused}");
        }
        let row = w.session(&id).await;
        assert_eq!((row.controller, row.live_stream_mode.map(|mode| mode.as_str()), row.label.as_str()), (Some(ScreenController::Human), Some(mode), "Linux Desktop"));
        assert_eq!((w.lines("calls"), w.hub.way.sessions().unwrap().live_view_url(&id)), (calls, view), "{mode}: nothing asked of the provider");
        if let Some(app) = &mut watching {
            assert_eq!(next(app).await.unwrap(), b"RFB 003.008\n");
            app.send(Message::Binary(b"still here".to_vec())).await.unwrap();
            assert_eq!(next(app).await.unwrap(), b"<still here");
        }
    }
    assert_eq!(seen.lock().unwrap().len(), 1);

    let sandbox = w.kept("true").await;
    let start = |call: &'static str| Box::pin(w.hub.tools.call_as_thread(&w.thread, call, "sandbox_screen_start", json!({ "sandbox": sandbox })));
    let (one, two) = tokio::join!(start("at-once-1"), start("at-once-2"));
    let session = |(said, why): (String, Option<String>)| serde_json::from_str::<Value>(&said).unwrap_or_else(|_| panic!("{why:?}"))["session_id"].clone();
    let (one, two) = (session(one), session(two));
    assert_eq!(one, two);
    let live = w.hub.record.read(|store| store.live_integration_sessions()).await.unwrap();
    assert_eq!(live.iter().filter(|row| row.provider_session_id == sandbox).count(), 1);
    w.hub.stop().await;
}

/// A sandbox with a job in it is not destroyed from under it by the way of
/// its screen, as `sandbox_destroy` would not: the screen goes on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_in_use_is_not_destroyed_by_stopping_its_screen() {
    let mut w = world("screens-in-use").await;
    let sandbox = w.kept("true").await;
    let (id, _) = w.screen(json!({ "sandbox": sandbox })).await;
    let job = w.client.created("job.start", json!({ "thread": w.thread, "command": "sleep 600", "sandbox": { "sandbox": sandbox, "upload": false } }));
    let refused = w.call("sandbox_screen_stop", json!({ "session_id": id, "destroy_sandbox": true })).await.unwrap_err();
    assert!(refused.contains(&job) || refused.contains("in use"), "{refused}");
    let row = w.session(&id).await;
    assert_eq!((row.state, row.sandbox_made), (IntegrationSessionState::Active, Some(false)));
    assert!(w.lines("destroyed").is_empty());
    w.call("sandbox_screen_stop", json!({ "session_id": id })).await.unwrap();
    w.client.done("job.stop", json!({ "job": job }));
    w.hub.stop().await;
}

/// A sandbox is not destroyed by a thread, the one that keeps it or its
/// project's Hive, while a person drives its screen, nor is the screen taken
/// over while it is; its owner destroys it all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_never_destroys_a_sandbox_whose_screen_a_person_drives() {
    let mut w = world("screens-destroy-held").await;
    let project = w.client.created("project.create", json!({ "name": "Site" }));
    let hive = ThreadId::parse(&w.client.created("thread.create", json!({ "title": "Hive", "harness": "a-harness", "project": project }))).unwrap();
    let roles = w.client.get("rows", json!({ "kind": "role" }));
    let workhorse = roles.as_array().unwrap().iter().map(|row| &row["row"]).find(|row| row["project_role"] == "workhorse" && row["scope"]["project"] == project.as_str()).unwrap()["id"].clone();
    w.thread = ThreadId::parse(&connect_thread(&w.hub, &hive, now_ms()).created("thread.create", json!({ "title": "Keeps it", "harness": "a-harness", "project": project, "role": workhorse }))).unwrap();
    let keeper = w.thread.clone();

    let sandbox = w.kept("true").await;
    let (id, _) = w.screen(json!({ "sandbox": sandbox })).await;
    w.takeover(&id, "human").await.unwrap();
    for thread in [&keeper, &hive] {
        let refused = w.call_as(thread, "sandbox_destroy", json!({ "sandbox": sandbox })).await.unwrap_err();
        assert!(refused.contains("\"code\":\"human_in_control\""), "{refused}");
    }
    // One that does not reach it is told of no screen.
    let stranger = ThreadId::parse(&w.client.created("thread.create", json!({ "title": "Elsewhere", "harness": "a-harness" }))).unwrap();
    let refused = w.call_as(&stranger, "sandbox_destroy", json!({ "sandbox": sandbox })).await.unwrap_err();
    assert!(refused.contains("no sandbox a job of yours kept"), "{refused}");
    let row = w.session(&id).await;
    assert_eq!((row.state, row.controller), (IntegrationSessionState::Active, Some(ScreenController::Human)));
    assert!(w.lines("destroyed").is_empty());

    // Handed back, it is the thread's to destroy; a person who asks for the
    // screen meanwhile is not given it.
    w.takeover(&id, "agent").await.unwrap();
    let before = w.lines("calls").len();
    w.told("destroy-slow", "");
    let taking = async {
        let until = tokio::time::Instant::now() + WITHIN;
        while w.lines("destroying").is_empty() {
            assert!(tokio::time::Instant::now() < until, "it is being destroyed");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        w.takeover(&id, "human").await
    };
    let destroying = Box::pin(w.hub.tools.call_as_thread(&keeper, "destroy-back", "sandbox_destroy", json!({ "sandbox": sandbox })));
    let ((_, failed), taken) = tokio::join!(destroying, taking);
    assert_eq!(failed, None);
    assert!(format!("{:?}", taken.unwrap_err()).contains("no longer running"));
    assert!(!w.lines("calls")[before..].iter().any(|call| call.starts_with("screen-takeover ")), "{:?}", w.lines("calls"));
    assert!(w.session(&id).await.state.ended());
    std::fs::remove_file(w.here.join("destroy-slow")).unwrap();

    let other = w.kept("true").await;
    let (id, _) = w.screen(json!({ "sandbox": other })).await;
    w.takeover(&id, "human").await.unwrap();
    w.client.get("read", json!({ "name": "sandbox.destroy", "args": { "sandbox": other } }));
    assert!(w.session(&id).await.state.ended());
    assert!([&sandbox, &other].iter().all(|gone| w.lines("destroyed").contains(gone)), "{:?}", w.lines("destroyed"));
    w.hub.stop().await;
}

/// Windows is the member's to allow; it and Android are given to `create`
/// as they are asked, and neither is placed on a hub that does not offer
/// screens, whoever asks.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn windows_is_made_only_once_allowed_and_nothing_is_where_screens_are_not_offered() {
    let mut w = world("screens-windows").await;
    let refused = w.call("sandbox_screen_start", json!({ "os": "windows" })).await.unwrap_err();
    assert!(refused.contains("Windows sandboxes are off"), "{refused}");
    let refused = w.call("sandbox_screen_start", json!({ "os": "macos" })).await.unwrap_err();
    assert!(refused.contains("Allow macOS"), "{refused}");
    assert!(w.lines("created").is_empty() && w.jobs().await.is_empty(), "nothing made or asked");
    let provider = w.provider.clone();
    w.client.done("sandbox_provider.update", json!({ "provider": provider, "allow_windows": true }));
    let (id, started) = w.screen(json!({ "os": "windows" })).await;
    assert_eq!(started["os"], "windows");
    assert!(w.lines("created")[0].ends_with("--os windows"), "{:?}", w.lines("created"));
    assert_eq!(w.session(&id).await.label, "Windows Desktop");
    // Its own system, not another.
    let refused = w.call("sandbox_screen_start", json!({ "sandbox": started["sandbox"], "os": "linux" })).await.unwrap_err();
    assert!(refused.contains("runs Windows, not Linux"), "{refused}");
    w.hub.stop().await;

    // As every hub is until the feature is said.
    let mut w = world_with("screens-off", |config| config.features_override = None).await;
    let provider = w.provider.clone();
    w.client.done("sandbox_provider.update", json!({ "provider": provider, "allow_windows": true }));
    for tool in pill_hub::sandbox_screens::TOOLS {
        let refused = w.call(tool, json!({ "session_id": "ise_01JD0000000000000000000001", "action": "screenshot" })).await.unwrap_err();
        assert!(refused.contains("not one of this thread's tools") || refused.contains(tool), "{tool}: {refused}");
    }
    for os in ["windows", "android"] {
        let asked = json!({ "thread": w.thread, "command": "ver", "sandbox": { "os": os, "upload": false } });
        let refused = w.client.cmd("job.start", asked.clone()).expect_err(os);
        assert!(refused.to_string().contains(pill_hub::way_in::JOB_OS_NOT_OFFERED), "{os}, the member: {refused}");
        let refused = w.call("job_start", json!({ "command": "ver", "sandbox": { "os": os, "upload": false } })).await.unwrap_err();
        assert!(refused.contains(pill_hub::way_in::JOB_OS_NOT_OFFERED), "{os}, a thread: {refused}");
    }
    assert!(w.lines("created").is_empty());
    w.hub.stop().await;
}

/// A sandbox a job kept is shown and never destroyed with its screen,
/// unless asked; a screen that never started leaves no sandbox behind; and
/// one whose sandbox could not be made says why.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_is_destroyed_only_where_it_was_made_for_the_screen() {
    let mut w = world("screens-kept").await;
    let sandbox = w.kept("true").await;
    let (id, started) = w.screen(json!({ "sandbox": sandbox, "stream_mode": "iframe" })).await;
    assert_eq!((&started["sandbox_made"], &started["live_stream_mode"]), (&json!(false), &json!("iframe")));
    assert!(w.lines("calls").iter().any(|c| c.starts_with("screen-stream ") && c.contains("--view-only")), "{:?}", w.lines("calls"));
    let (_, view) = w.hub.way.sessions().unwrap().live_view_url(&id).expect("held in memory");
    assert_eq!(view, format!("https://dashboard.instabox.sh/desktop/{sandbox}#token=tok1"));
    w.call("sandbox_screen_stop", json!({ "session_id": id })).await.unwrap();
    assert!(w.lines("destroyed").is_empty(), "it was there before, and is after");
    assert!(w.lines("calls").iter().any(|c| c.starts_with("screen-stop ")), "its addresses ended");
    // Started again, and let go of with it this time.
    let (id, _) = w.screen(json!({ "sandbox": sandbox })).await;
    w.call("sandbox_screen_stop", json!({ "session_id": id, "destroy_sandbox": true })).await.unwrap();
    assert_eq!(w.lines("destroyed"), [sandbox]);

    w.told("start-fails", "");
    let refused = w.start(json!({})).await.unwrap_err();
    assert!(refused.contains("no desktop would start"), "{refused}");
    assert_eq!(w.lines("destroyed").len(), 2, "made for it, gone with it");
    std::fs::remove_file(w.here.join("start-fails")).unwrap();
    w.told("create-fails", "");
    let refused = w.start(json!({})).await.unwrap_err();
    assert!(refused.contains("no room today"), "{refused}");
    let live = w.hub.record.read(|store| store.live_integration_sessions()).await.unwrap();
    assert!(live.is_empty(), "{live:?}");
    w.hub.stop().await;
}

/// A hub that stops with a screen running finds it as it starts again, and
/// a screen stopped then is destroyed with its sandbox: whose it was made
/// for is in the record.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_started_again_still_destroys_what_it_made() {
    let mut w = world("screens-restart").await;
    let (id, started) = w.screen(json!({})).await;
    let World { scratch, here, hub, client, me, .. } = w;
    let mut config = (*hub.config).clone();
    drop(client);
    hub.stop().await;
    config.clients = Some("127.0.0.1:0".into());
    let hub = Hub::start(config, Arc::new(ManualClock::at(now_ms()))).await.unwrap();
    hub.way.send(me, None, "integration.session_stop", json!({ "session_id": id }), Vec::new()).await.unwrap();
    let until = tokio::time::Instant::now() + WITHIN;
    while !std::fs::read_to_string(here.join("destroyed")).unwrap_or_default().contains(started["sandbox"].as_str().unwrap()) {
        assert!(tokio::time::Instant::now() < until, "destroyed as it is stopped");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    hub.stop().await;
    drop(scratch);
}

/// A sandbox the hub made for a screen that no screen has (it stopped before
/// the session was kept, or a destroy was not taken) is destroyed as it
/// starts again, and tried again where the provider refuses. One a job kept
/// is left, whatever its words are.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_no_screen_has_is_destroyed_by_the_hub_that_finds_it() {
    let mut w = world("screens-left").await;
    let (left, started) = w.screen(json!({})).await;
    let left_sandbox = started["sandbox"].as_str().unwrap().to_owned();
    let words = w.jobs().await[0].command.clone();
    let kept = w.kept(&words).await;
    // As if its session had never been kept: ended, with nothing torn down.
    let ended = pill_proto::IntegrationSessionEnd { session_id: left, state: IntegrationSessionState::Stopped, reason: Some(IntegrationSessionStopReason::Manual), error: None };
    w.hub.record.hub("test-left", pill_proto::Command::HubIntegrationSessionStop(ended)).await.unwrap();
    w.told("destroy-fails", "");
    let World { scratch, here, hub, client, .. } = w;
    let config = (*hub.config).clone();
    drop(client);
    hub.stop().await;
    let lines = |file: &str| std::fs::read_to_string(here.join(file)).unwrap_or_default().lines().map(str::to_owned).collect::<Vec<_>>();
    let mut at = now_ms();
    for (file, fails) in [("refused", true), ("destroyed", false)] {
        if !fails {
            std::fs::remove_file(here.join("destroy-fails")).unwrap();
        }
        at += 180_000;
        let mut config = config.clone();
        config.clients = Some("127.0.0.1:0".into());
        let hub = Hub::start(config, Arc::new(ManualClock::at(at))).await.unwrap();
        let until = tokio::time::Instant::now() + WITHIN;
        while !lines(file).contains(&left_sandbox) {
            assert!(tokio::time::Instant::now() < until, "{file}: {:?}", lines(file));
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let jobs = hub.record.read(|store| store.all::<Job>()).await.unwrap();
        assert!(!jobs.iter().any(|job| job.sandbox_id.as_deref() == Some(kept.as_str()) && (job.for_screen || job.sandbox_destroyed)));
        hub.stop().await;
    }
    assert!(!lines("destroyed").contains(&kept) && !lines("refused").contains(&kept), "a job's own, though of the same words");
    drop(scratch);
}

/// The app's WebSocket is carried to the provider's, bytes both ways, with
/// the provider's key put in by the hub under the header its plugin names;
/// the app is never given the key, and it ends with the screen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn vnc_is_carried_both_ways_with_the_key_put_in_by_the_hub() {
    let mut w = world("screens-vnc").await;
    let seen = provider_vnc(&w).await;
    let (id, _) = w.screen(json!({})).await;
    let ticket = w.ticket(&id);
    assert!(!ticket.to_string().contains(&w.key) && !ticket.to_string().contains("ws://"), "{ticket}");
    let mut app = w.vnc_with(&id).await.expect("opened");
    assert_eq!(next(&mut app).await.unwrap(), b"RFB 003.008\n");
    let frame: Vec<u8> = (0..200_000u32).map(|n| (n % 251) as u8).collect();
    app.send(Message::Binary(frame.clone())).await.unwrap();
    assert_eq!(next(&mut app).await.unwrap(), [b"<", frame.as_slice()].concat(), "as it was, whole");
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0]["x-api-key"], format!("Key {}", w.key).as_str());
        assert_eq!((seen[0]["sec-websocket-protocol"].to_str().unwrap(), seen[0].contains_key("x-machine")), ("binary", true));
        assert!(!format!("{seen:?}").contains("pill.ticket"), "nor is the provider given the ticket");
    }
    // Its row says nothing of either.
    let row = serde_json::to_string(&w.session(&id).await).unwrap();
    assert!(!row.contains(&w.key) && !row.contains("ws://"), "{row}");
    // The provider's end lost: told so, to try again.
    app.send(Message::Binary(b"hang up".to_vec())).await.unwrap();
    assert_eq!(next(&mut app).await, Err(Some(pill_hub::screen_vnc::CLOSED_LOST)));
    let mut app = w.vnc_with(&id).await.expect("opened again");
    next(&mut app).await.unwrap();
    w.call("sandbox_screen_stop", json!({ "session_id": id })).await.unwrap();
    assert_eq!(next(&mut app).await, Err(Some(pill_hub::screen_vnc::CLOSED_ENDED)));
    w.hub.stop().await;
}

/// The same over a stream end to end encrypted (`/e2e`, as through the
/// relay): its first message is the ticket, not a feed's hello. What the
/// screen says comes in parts, as RFB is bytes and no messages; a spent
/// ticket, and a screen that was stopped, close it on purpose.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn vnc_goes_over_an_end_to_end_stream_by_its_first_message() {
    use pill_link_client::{connect_device_url, DeviceOptions, HubKey};
    let mut w = world("screens-vnc-e2e").await;
    let seen = provider_vnc(&w).await;
    let (id, _) = w.screen(json!({})).await;
    let ws = w.client.get("row", json!({ "kind": "workspace", "id": pill_proto::WORKSPACE_KEY }))["row"].clone();
    let key = HubKey::parse(ws["connection"]["relay"]["hub_key"].as_str().expect("the hub's key")).unwrap();
    let url = format!("ws://{}/e2e", w.address());
    let ticket = w.ticket(&id);
    let hello = json!({ "t": "session_vnc", "session_id": id, "ticket": ticket["ticket"] }).to_string();
    let mut app = connect_device_url(&url, &key, DeviceOptions::default()).await.unwrap();
    app.send(hello.as_bytes()).await.unwrap();
    let heard = |got: Result<Result<Option<Vec<u8>>, pill_link_client::ClientError>, tokio::time::error::Elapsed>| got.expect("in time").expect("never cut short");
    assert_eq!(heard(tokio::time::timeout(WITHIN, app.recv()).await).unwrap(), b"RFB 003.008\n");
    let frame: Vec<u8> = (0..200_000u32).map(|n| (n % 251) as u8).collect();
    app.send(&frame).await.unwrap();
    let (mut back, mut parts) = (Vec::new(), 0);
    while back.len() < frame.len() + 1 {
        back.extend(heard(tokio::time::timeout(WITHIN, app.recv()).await).expect("more"));
        parts += 1;
    }
    assert!(back == [b"<", frame.as_slice()].concat() && parts > 1, "every byte, in {parts} parts");
    assert_eq!(seen.lock().unwrap()[0]["x-api-key"], format!("Key {}", w.key).as_str());
    // Its ticket again: closed, and nothing dialled.
    let mut again = connect_device_url(&url, &key, DeviceOptions::default()).await.unwrap();
    again.send(hello.as_bytes()).await.unwrap();
    assert_eq!(heard(tokio::time::timeout(WITHIN, again.recv()).await), None, "once");
    assert_eq!(seen.lock().unwrap().len(), 1);
    w.call("sandbox_screen_stop", json!({ "session_id": id })).await.unwrap();
    assert_eq!(heard(tokio::time::timeout(WITHIN, app.recv()).await), None, "it ends with the screen");
    w.hub.stop().await;
}

/// A screen's VNC open on `/e2e` holds none of its slots, though the feed
/// never welcomes it: with room for one stream to prove itself, another is
/// taken at once, and a third puts that one out, never the VNC.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn vnc_over_an_end_to_end_stream_holds_no_slot_and_is_never_put_out() {
    use pill_link_client::{connect_device_url, DeviceOptions, HubKey};
    let mut w = world_with("screens-vnc-slot", |config| config.relay_unauth_limit = Some(1)).await;
    provider_vnc(&w).await;
    let (id, _) = w.screen(json!({})).await;
    let ws = w.client.get("row", json!({ "kind": "workspace", "id": pill_proto::WORKSPACE_KEY }))["row"].clone();
    let key = HubKey::parse(ws["connection"]["relay"]["hub_key"].as_str().expect("the hub's key")).unwrap();
    let url = format!("ws://{}/e2e", w.address());
    let ticket = w.ticket(&id);
    let hello = json!({ "t": "session_vnc", "session_id": id, "ticket": ticket["ticket"] }).to_string();
    let mut app = connect_device_url(&url, &key, DeviceOptions::default()).await.unwrap();
    app.send(hello.as_bytes()).await.unwrap();
    assert_eq!(tokio::time::timeout(WITHIN, app.recv()).await.unwrap().unwrap().unwrap(), b"RFB 003.008\n");

    let mut silent = connect_device_url(&url, &key, DeviceOptions::default()).await.expect("the one slot is free");
    assert!(connect_device_url(&url, &key, DeviceOptions::default()).await.is_err(), "and taken now");
    // Past the grace every one of them has.
    tokio::time::sleep(pill_hub::knocks::GRACE + Duration::from_millis(100)).await;
    let _next = connect_device_url(&url, &key, DeviceOptions::default()).await.expect("the one that says nothing gives way");
    assert!(matches!(tokio::time::timeout(WITHIN, silent.recv()).await, Ok(Ok(None) | Err(_))), "it is put out");
    app.send(b"still here").await.unwrap();
    assert_eq!(tokio::time::timeout(WITHIN, app.recv()).await.unwrap().unwrap().unwrap(), b"<still here");
    w.hub.stop().await;
}

/// A provider that carries no more screens (its HTTP 429) is told apart from
/// one that failed, by a close a page can read: its viewer goes to pictures
/// at once and does not try again. Any other refusal stays what it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn vnc_a_provider_has_no_more_of_is_said_to_be_so() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut w = world("screens-vnc-full").await;
    let (id, _) = w.screen(json!({})).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    w.told("vnc-url", &format!("ws://{}/vnc", listener.local_addr().unwrap()));
    tokio::spawn(async move {
        for status in ["429 Too Many Requests", "503 Service Unavailable"] {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut head = [0u8; 4096];
            let _ = stream.read(&mut head).await;
            stream.write_all(format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").as_bytes()).await.unwrap();
        }
    });
    let mut full = w.vnc_with(&id).await.expect("opened, to say why");
    assert_eq!(next(&mut full).await, Err(Some(pill_hub::screen_vnc::CLOSED_FULL)));
    assert_eq!(w.vnc_with(&id).await.err(), Some(502));
    assert_eq!(w.session(&id).await.state, IntegrationSessionState::Active, "the screen goes on");
    w.hub.stop().await;
}

/// Who is let in: a ticket, once, of that very screen, while it runs and is
/// shown by VNC. Each refusal is its own status, and the provider is dialled
/// for none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn vnc_lets_in_one_ticket_once_for_a_screen_that_runs() {
    let mut w = world("screens-vnc-auth").await;
    let seen = provider_vnc(&w).await;
    let (id, _) = w.screen(json!({})).await;
    let path = pill_proto::session_vnc_path(&id);
    assert_eq!(w.vnc(&path, SESSION_VNC_PROTOCOL).await.err(), Some(403), "no ticket");
    assert_eq!(w.vnc(&path, &format!("{SESSION_VNC_PROTOCOL}, pill.ticket.{}", "0".repeat(64))).await.err(), Some(403), "not one");
    let of = |ticket: &Value| ticket["protocols"].as_array().unwrap().iter().map(|p| p.as_str().unwrap().to_owned()).collect::<Vec<_>>().join(", ");
    let spent = of(&w.ticket(&id));
    drop(w.vnc(&path, &spent).await.expect("opened"));
    assert_eq!(w.vnc(&path, &spent).await.err(), Some(403), "once");
    let other = pill_proto::session_vnc_path(&"ise_01JD0000000000000000000009".parse().unwrap());
    let ticket = of(&w.ticket(&id));
    assert_eq!(w.vnc(&other, &ticket).await.err(), Some(403), "another screen's");
    assert_eq!(w.vnc("/api/integration-sessions/x/vnc", &ticket).await.err(), Some(404));
    let dialled = seen.lock().unwrap().len();
    assert_eq!(dialled, 1);

    // A page of another site opens none.
    let mut request = format!("ws://{}{path}", w.address()).into_client_request().unwrap();
    request.headers_mut().insert("sec-websocket-protocol", of(&w.ticket(&id)).parse().unwrap());
    request.headers_mut().insert("origin", "https://evil.example".parse().unwrap());
    let Err(Error::Http(refused)) = tokio_tungstenite::connect_async(request).await else { panic!("let in") };
    assert_eq!(refused.status().as_u16(), 403);

    // A ticket is the app's to ask, of a screen shown by VNC that runs.
    let ask = |w: &mut World, id: &IntegrationSessionId| w.client.try_get("read", json!({ "name": "integration_session.vnc_ticket", "args": { "session_id": id } })).map_err(|why| why.to_string());
    let as_thread = w.call("integration_session_vnc_ticket", json!({ "session_id": id })).await;
    assert!(as_thread.is_err(), "never a tool");
    assert!(ask(&mut w, &"ise_01JD0000000000000000000009".parse().unwrap()).unwrap_err().contains("no such session"));
    let (framed, _) = w.screen(json!({ "stream_mode": "frames" })).await;
    assert!(ask(&mut w, &framed).unwrap_err().contains("not shown by VNC"));
    // Made while it ran, used once it was stopped.
    let (gone, _) = w.screen(json!({})).await;
    let late = of(&w.ticket(&gone));
    w.call("sandbox_screen_stop", json!({ "session_id": gone })).await.unwrap();
    assert_eq!(w.vnc(&pill_proto::session_vnc_path(&gone), &late).await.err(), Some(409));
    assert!(ask(&mut w, &gone).unwrap_err().contains("no longer running"));

    // A device's access revoked: every ticket goes, and every screen's VNC
    // ends, as no ticket is one device's own.
    let mut open = w.vnc_with(&id).await.expect("opened");
    next(&mut open).await.unwrap();
    let held = of(&w.ticket(&id));
    let paired = w.hub.way.send(w.me.clone(), None, "device.pair", json!({ "name": "A phone", "public_key": pill_hub::keys::digest("a-token-of-his-phone") }), Vec::new()).await.unwrap();
    let pill_proto::Output::Created { row: device } = paired.output else { panic!("{:?}", paired.output) };
    // From now on the hub's local key alone is held from it, as from a take over.
    assert!(ask(&mut w, &id).unwrap_err().contains("already paired"), "a paired device's");
    w.hub.way.send(w.me.clone(), None, "device.revoke", json!({ "device": device.id }), Vec::new()).await.unwrap();
    assert_eq!(next(&mut open).await, Err(Some(pill_hub::screen_vnc::CLOSED_ACCESS)));
    assert_eq!(w.vnc(&path, &held).await.err(), Some(403));
    w.hub.stop().await;
}

/// A plugin's answer never points the hub inside, nor gives its key away:
/// what is no public `wss://` address is refused before anything is dialled,
/// and an answer that prints the key is dropped.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn vnc_is_never_dialled_inside_nor_for_an_answer_with_the_key_in_it() {
    let mut w = world_with("screens-vnc-ssrf", |config| config.sandbox_loopback_endpoints = false).await;
    let seen = provider_vnc(&w).await;
    let (id, _) = w.screen(json!({})).await;
    let loopback = w.lines("vnc-url")[0].clone();
    for url in [loopback.as_str(), "wss://127.0.0.1/vnc", "wss://localhost/vnc", "wss://169.254.169.254/latest", "wss://10.0.0.8/vnc", "wss://[::1]/vnc", "wss://[fd7a:115c:a1e0::1]/vnc", "ws://vnc.example.com/", "https://vnc.example.com/", "wss://user@vnc.example.com/"] {
        w.told("vnc-url", url);
        assert_eq!(w.vnc_with(&id).await.err(), Some(502), "{url}");
    }
    let key = w.key.clone();
    w.told("vnc-says", &format!(r#"{{"ws_url":"{loopback}","headers":{{"X-API-Key":"{key}"}}}}"#));
    assert_eq!(w.vnc_with(&id).await.err(), Some(502));
    // Nor may it name a header that makes the connection what it is.
    w.told("vnc-says", &format!(r#"{{"ws_url":"{loopback}","credential_header":"Host"}}"#));
    assert_eq!(w.vnc_with(&id).await.err(), Some(502));
    assert!(seen.lock().unwrap().is_empty(), "never dialled");
    w.hub.stop().await;
}

/// Settings' Destroy (`sandbox.stop` with `kill`) of a job's sandbox has its
/// provider destroy it, never only stop it (the stand-in has no `kill`, nor
/// `stop`), and the job that kept it says so. One its provider would not
/// destroy is said not destroyed, and kept. A job still in it ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_members_destroy_of_a_jobs_sandbox_destroys_it_at_its_provider() {
    let mut w = world("screens-member-destroy").await;
    let keeper = async |w: &World, sandbox: &str| w.jobs().await.into_iter().find(|job| job.sandbox_id.as_deref() == Some(sandbox)).unwrap();

    let kept = w.kept("true").await;
    let kill = |w: &World, sandbox: &str| json!({ "provider": w.provider, "sandbox": sandbox, "kill": true });
    w.told("destroy-fails", "");
    let args = kill(&w, &kept);
    let refused = w.client.cmd("sandbox.stop", args.clone()).expect_err("its provider would not");
    assert!(refused.to_string().contains("could not destroy") && refused.to_string().contains("not now"), "{refused}");
    let row = keeper(&w, &kept).await;
    assert!(!row.sandbox_destroyed && row.sandbox_destroying.is_none(), "kept still: {row:?}");
    std::fs::remove_file(w.here.join("destroy-fails")).unwrap();
    w.client.done("sandbox.stop", args);
    assert_eq!(w.lines("destroyed"), std::slice::from_ref(&kept));
    assert!(!w.here.join("boxes").join(&kept).exists());
    let row = keeper(&w, &kept).await;
    assert!(row.sandbox_destroyed && row.sandbox_destroying.is_none(), "{row:?}");

    // Another job runs in a kept one: it ends, and the keeper's is gone.
    let kept = w.kept("true").await;
    let inside = running(&mut w, json!({ "sandbox": kept, "upload": false })).await;
    let args = kill(&w, &kept);
    w.client.done("sandbox.stop", args);
    assert!(w.lines("destroyed").contains(&kept), "{:?}", w.lines("destroyed"));
    assert!(keeper(&w, &kept).await.sandbox_destroyed);
    assert_eq!(ended(&w, &inside).await.state, pill_proto::JobState::Failed);

    // A job's own, destroyed as it ends: gone at once, under it.
    let before = boxes(&w);
    let alone = running(&mut w, json!({ "upload": false })).await;
    let made: Vec<String> = boxes(&w).into_iter().filter(|name| !before.contains(name)).collect();
    let [made] = made.as_slice() else { panic!("one sandbox made: {made:?}") };
    let args = kill(&w, made);
    w.client.done("sandbox.stop", args);
    assert!(w.lines("destroyed").contains(made) && !w.here.join("boxes").join(made).exists());
    assert_eq!(ended(&w, &alone).await.state, pill_proto::JobState::Failed);
    w.hub.stop().await;
}

/// The sandboxes the stand-in has now.
fn boxes(w: &World) -> Vec<String> {
    std::fs::read_dir(w.here.join("boxes")).map(|all| all.map(|one| one.unwrap().file_name().into_string().unwrap()).collect()).unwrap_or_default()
}

/// A job asked for with `sandbox`, its command running there.
async fn running(w: &mut World, sandbox: Value) -> String {
    let up = w.here.join(format!("up-{}", w.calls));
    w.calls += 1;
    let job = w.client.created("job.start", json!({ "thread": w.thread, "command": format!("touch '{}'; sleep 45", up.display()), "sandbox": sandbox }));
    let until = tokio::time::Instant::now() + WITHIN;
    while !up.exists() {
        assert!(tokio::time::Instant::now() < until, "it runs in its sandbox");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    job
}

/// The job `id`, once it ended: well before its command would by itself.
async fn ended(w: &World, id: &str) -> Job {
    let until = tokio::time::Instant::now() + Duration::from_secs(30);
    loop {
        let row = w.jobs().await.into_iter().find(|job| job.id.as_str() == id).unwrap();
        if row.state.ended() {
            return row;
        }
        assert!(tokio::time::Instant::now() < until, "its sandbox gone, it ends: {row:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
