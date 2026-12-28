//! A sign-in's return caught on the member's own machines, so nobody pastes
//! an address (`oauth_loopback_capture`), end to end on a real hub:
//!
//! - An account's sign-in (`account.sign_in`) that comes back to a loopback
//!   address: every machine that catches is given one order, with the
//!   `state` its return must name and nothing else of the sign-in. What a
//!   machine never given it sends, or one with another `state`, is taken by
//!   nobody. The first true return calls every listener off, the member's
//!   device is told, and `account.finish_sign_in` with nothing pasted
//!   finishes with it, once.
//! - A hosted MCP server's (`integration.remote_mcp_oauth_start`): the poll
//!   says how the catchers stand (a port taken on every machine), a machine
//!   that connects again is given it again, and the owner's own poll
//!   finishes. One called off calls its listeners off; one that comes back
//!   to the hub, or to the caller's own port, is sent to no machine.
//! - An account's finish is the hub's own once sent: a page loaded again while
//!   its code is with the provider leaves it signed in all the same, and the
//!   page's resend is told so. Nothing the same page sends after it waits for
//!   it: called off, started again and finished, the new sign-in is made, and
//!   the one before it then changes nothing.
//! - What costs a caught return nothing: a finish while an address pasted is
//!   with the provider, one after the sign-in lapsed, and one the hub has no
//!   HTTPS client for yet.
//! - In a workspace of two members, one's sign-in reaches their own machines
//!   and devices alone, as it starts and as a machine connects; a machine
//!   that goes away is told of at once, as is one that comes back catching
//!   no more, and a page loaded again hears how it stands. A member who may
//!   not send an integration's commands changes nothing of its sign-in.
//! - One that comes back to the app's own static page (`bounce_origin`) is
//!   finished with the address the waiting tab hands back, checked as a pasted
//!   one is, and is sent to no machine.
//! - A program's own sign-in on another machine (`integration.owner_step_start`):
//!   where it listens is caught for on the owner's other machines alone, and
//!   its return handed once to the machine that runs it, never told to a
//!   screen; one called off, ended or on a machine that goes away is caught
//!   for no longer, and a machine that takes no return never is.
//! - On a hub that does not offer the feature nothing is sent at all.
//! - A step that is slow at the provider changes nothing of a sign-in started
//!   since: a pasted Google token still being made ready, or a device code
//!   asked for before another device asked for its own, or turned down while
//!   the new one is asked for. One that lapsed meanwhile is told that, not
//!   that it was called off, and a token pasted for one that has ended is
//!   sent nowhere.
//!
//! The hub's descriptors are the process's, so the tests that point one at a
//! stand-in take turns with the others ([`alone`]). A program's own sign-in
//! (`oauth_pkce`) is caught in `oauth_pkce_cli`.
//!
//! Run with `cargo test -p pill-hub --test oauth_capture`.

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use pill_hub::remote_mcp::{HttpRequest, HttpResponse, Transport};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::client::{ClientFrame, FeedFrame, OauthCaptureSaid};
use pill_proto::integrations_exec::{
    IntegrationAnswer, IntegrationOp, IntegrationResult, OwnerStepCallback, OwnerStepParsed, OwnerStepSessionState, INTEGRATION_EXEC_FEATURE, INTEGRATION_OWNER_STEP_STREAM_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE,
};
use pill_proto::wire::{HubFrame, NodeFrame, OauthCaptureCaughtFrame, OauthCaptureDeliver, OauthCaptureDeliveredFrame, OauthCaptureOrder, OauthCaptureStateFrame, OAUTH_CALLBACK_ACK_FEATURE, OAUTH_CALLBACK_DELIVER_FEATURE, OAUTH_CAPTURE_FEATURE};
use pill_proto::{NodeId, SignIn, SignInState};
use pill_record::RecordStore as _;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const LAPTOP: &str = "nod_01JD0000000000000000000001";
const DESK: &str = "nod_01JD0000000000000000000002";
const OLD: &str = "nod_01JD0000000000000000000003";
const MCP: &str = "https://mcp.betterstack.com";
const ISSUER: &str = "https://betterstack.com";
const PASTE: &str = "http://127.0.0.1:51180/";

/// Taken by each test before it starts a hub, and held to its end. What a hub
/// knows of providers is the process's: one that starts puts its own
/// descriptors in the place of another's, and the hosts its operator named
/// (`PILL_HUB_TOKEN_HOSTS`) are read once, by whichever starts first. Not
/// named by then, the stand-in is refused, and Claude's own descriptor stands.
async fn alone() -> tokio::sync::MutexGuard<'static, ()> {
    static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let alone = ONE_AT_A_TIME.lock().await;
    // As `oauth_flows`: the stand-in is on this machine.
    std::env::set_var("PILL_HUB_TOKEN_HOSTS", "127.0.0.1");
    alone
}

/// The other member of a workspace of two, no owner of it.
const BEA: &str = "mem_01JD00000000000000000000BE";

/// Claude's token endpoint: the bodies it was sent. A code that names
/// `held` is answered once it is let go.
async fn token_endpoint() -> (String, Arc<Mutex<Vec<String>>>, Arc<tokio::sync::Notify>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let let_go = Arc::new(tokio::sync::Notify::new());
    let (kept, held) = (bodies.clone(), let_go.clone());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let (kept, held) = (kept.clone(), held.clone());
            tokio::spawn(async move {
                let (mut got, mut buf) = (Vec::new(), [0u8; 8192]);
                let body = loop {
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    got.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&got).into_owned();
                    if let Some((head, body)) = text.split_once("\r\n\r\n") {
                        let length = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0);
                        if body.len() >= length || n == 0 {
                            break body.to_owned();
                        }
                    } else if n == 0 {
                        break String::new();
                    }
                };
                let waits = body.contains("held");
                kept.lock().unwrap().push(body);
                if waits {
                    held.notified().await;
                }
                let answer = json!({ "access_token": "caught-access-token", "refresh_token": "caught-refresh-token", "expires_in": 28800, "token_type": "Bearer" }).to_string();
                let _ = socket.write_all(format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len()).as_bytes()).await;
            });
        }
    });
    (url, bodies, let_go)
}

/// A certificate that signs itself, for the hub to trust besides the
/// system's.
fn certificate(at: &std::path::Path) {
    let made = std::process::Command::new("openssl")
        .args(["req", "-x509", "-nodes", "-days", "2", "-subj", "/CN=a stand-in", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-keyout"])
        .arg(at.with_extension("key"))
        .arg("-out")
        .arg(at)
        .output()
        .expect("the openssl program makes the certificate");
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
}

async fn eventually(what: &str, mut is: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while !is() {
        assert!(std::time::Instant::now() < deadline, "{what} in time");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// A hosted MCP server that registers any client: what its registration and
/// token endpoints were sent.
#[derive(Default)]
struct Vendor {
    registered: Mutex<Vec<Value>>,
    traded: Mutex<Vec<String>>,
    /// Its token endpoint answers once let go.
    holds: AtomicBool,
    let_go: tokio::sync::Notify,
}

fn answered(status: u16, body: Value) -> HttpResponse {
    HttpResponse { status, headers: vec![("content-type".into(), "application/json".into())], body: body.to_string().into_bytes() }
}

impl Transport for Vendor {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let said: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
        Ok(match (request.method, request.url.strip_prefix(ISSUER).unwrap_or(&request.url)) {
            ("POST", MCP) if request.header("authorization").is_none() => {
                HttpResponse { status: 401, headers: vec![("www-authenticate".into(), format!("Bearer resource_metadata=\"{MCP}/.well-known/oauth-protected-resource\""))], body: Vec::new() }
            }
            ("POST", MCP) => match said["method"].as_str() {
                Some("initialize") => answered(200, json!({ "jsonrpc": "2.0", "id": said["id"], "result": { "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "bs" } } })),
                Some("tools/list") => answered(200, json!({ "jsonrpc": "2.0", "id": said["id"], "result": { "tools": [{ "name": "search" }] } })),
                _ => answered(202, Value::Null),
            },
            ("GET", url) if url == format!("{MCP}/.well-known/oauth-protected-resource") => answered(200, json!({ "resource": MCP, "authorization_servers": [ISSUER] })),
            ("GET", "/.well-known/oauth-authorization-server") => answered(
                200,
                json!({ "issuer": ISSUER, "authorization_endpoint": format!("{ISSUER}/authorize"), "token_endpoint": format!("{ISSUER}/token"), "registration_endpoint": format!("{ISSUER}/register"), "code_challenge_methods_supported": ["S256"], "response_types_supported": ["code"] }),
            ),
            ("POST", "/register") => {
                let mut registered = self.registered.lock().unwrap();
                registered.push(said);
                answered(201, json!({ "client_id": format!("dcr-client-{}", registered.len()), "token_endpoint_auth_method": "none" }))
            }
            ("POST", "/token") => {
                self.traded.lock().unwrap().push(String::from_utf8_lossy(&request.body).into_owned());
                if self.holds.load(Ordering::Acquire) {
                    self.let_go.notified().await;
                }
                answered(200, json!({ "access_token": "at-0123456789", "token_type": "Bearer", "expires_in": 3600, "refresh_token": "rt-0123456789" }))
            }
            ("DELETE", _) => answered(200, Value::Null),
            _ => answered(404, Value::Null),
        })
    }
}

fn param(url: &str, name: &str) -> String {
    let query = url.split_once('?').map(|(_, q)| q).unwrap_or_default();
    query.split('&').find_map(|pair| pair.split_once('=').filter(|(k, _)| *k == name).map(|(_, v)| v.replace("%3A", ":").replace("%2F", "/"))).unwrap_or_default()
}

/// A device of the member on the feed: what it is told of the catchers.
struct Device(tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>);

impl Device {
    async fn dial(address: std::net::SocketAddr, token: &str) -> Device {
        use futures_util::SinkExt;
        let (mut line, _) = tokio_tungstenite::connect_async(format!("ws://{address}")).await.expect("the feed's port");
        let hello: ClientFrame = serde_json::from_value(json!({ "t": "hello", "token": token })).unwrap();
        line.send(tokio_tungstenite::tungstenite::Message::Binary(pill_sync::codec::encode(&hello, pill_sync::codec::Packing::default()).to_vec())).await.expect("the hello is sent");
        let mut device = Device(line);
        device.until("the welcome", |frame| matches!(frame, FeedFrame::Welcome(_)).then_some(())).await;
        device
    }

    async fn send(&mut self, id: &str, name: &str, args: Value) {
        use futures_util::SinkExt;
        let command: ClientFrame = serde_json::from_value(json!({ "t": "cmd", "id": id, "name": name, "args": args })).unwrap();
        self.0.send(tokio_tungstenite::tungstenite::Message::Binary(pill_sync::codec::encode(&command, pill_sync::codec::Packing::default()).to_vec())).await.expect("it is sent");
    }

    /// How the command `id` went: why, where it was refused.
    async fn answer(&mut self, id: &str) -> Result<(), String> {
        self.until("a command's answer", |frame| match frame {
            FeedFrame::Done(done) if done.id == id => Some(Ok(())),
            FeedFrame::Refused(refused) if refused.id == id => Some(Err(refused.reason.clone())),
            _ => None,
        })
        .await
    }

    async fn until<T>(&mut self, what: &str, mut wanted: impl FnMut(&FeedFrame) -> Option<T>) -> T {
        use futures_util::StreamExt;
        use tokio_tungstenite::tungstenite::Message;
        loop {
            match tokio::time::timeout(Duration::from_secs(20), self.0.next()).await.unwrap_or_else(|_| panic!("{what} in time")) {
                Some(Ok(Message::Binary(bytes))) => {
                    let frame = pill_sync::codec::decode::<FeedFrame>(&bytes, 64 << 20).expect("a frame of the feed's");
                    if let Some(found) = wanted(&frame) {
                        return found;
                    }
                }
                Some(Ok(_)) => {}
                other => panic!("the line closed while waiting for {what}: {other:?}"),
            }
        }
    }

    /// Nothing of a sign-in's catchers reaches it.
    async fn hears_nothing(&mut self) {
        use futures_util::StreamExt;
        while let Ok(Some(Ok(message))) = tokio::time::timeout(Duration::from_millis(400), self.0.next()).await {
            if let tokio_tungstenite::tungstenite::Message::Binary(bytes) = message {
                let frame = pill_sync::codec::decode::<FeedFrame>(&bytes, 64 << 20).expect("a frame of the feed's");
                assert!(!matches!(frame, FeedFrame::OauthCapture(_)), "{frame:?}");
            }
        }
    }

    async fn told(&mut self) -> OauthCaptureSaid {
        self.until("how the catchers stand", |frame| if let FeedFrame::OauthCapture(said) = frame { Some(said.clone()) } else { None }).await
    }
}

async fn on_line(hub: &Hub, node: &str, features: &[&str]) -> StandIn {
    let address = format!("ws://{}", hub.node_address());
    let line = match StandIn::hello_full(&address, node, &format!("key-of-{node}"), None, false, features).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    said_connected(hub, &NodeId::parse(node).unwrap()).await;
    line
}

fn on_line_now(hub: &Hub, node: &str) -> bool {
    hub.nodes.connected_now().iter().any(|(id, _)| id.as_str() == node)
}

async fn ordered(node: &mut StandIn) -> OauthCaptureOrder {
    node.until("a return to catch", |frame| if let HubFrame::OauthCapture(order) = frame { Some(order.clone()) } else { None }).await
}

async fn called_off(node: &mut StandIn, id: &str) {
    node.until("its listener called off", |frame| matches!(frame, HubFrame::OauthCaptureCancel(cancel) if cancel.id == id).then_some(())).await;
}

/// Nothing to catch reaches `node`.
async fn left_alone(node: &mut StandIn) {
    while let Ok(frame) = node.next(Duration::from_millis(400)).await {
        assert!(!matches!(frame, HubFrame::OauthCapture(_)), "{frame:?}");
    }
}

/// `node` is given nothing to catch, and nothing it listens for is called
/// off.
async fn goes_on(node: &mut StandIn) {
    while let Ok(frame) = node.next(Duration::from_millis(400)).await {
        assert!(!matches!(frame, HubFrame::OauthCapture(_) | HubFrame::OauthCaptureCancel(_)), "{frame:?}");
    }
}

/// A command from a line of its own.
fn later(hub: &Hub, who: &Value, name: &'static str, args: Value) -> tokio::task::JoinHandle<Result<Value, Value>> {
    let (socket, who) = (hub.config.socket.clone(), who.clone());
    tokio::task::spawn_blocking(move || Client::connect(&socket, who).cmd(name, args))
}

fn says(id: &str, state: &str) -> NodeFrame {
    NodeFrame::OauthCaptureState(OauthCaptureStateFrame { id: id.into(), state: state.into(), ..OauthCaptureStateFrame::default() })
}

fn caught(id: &str, query: &str) -> NodeFrame {
    NodeFrame::OauthCaptureCaught(OauthCaptureCaughtFrame { id: id.into(), query: query.into() })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_ins_return_is_caught_on_the_members_machines_and_finished_by_the_member() {
    let _alone = alone().await;
    // With a phone paired, the command line still sets each sign-in up here.
    demo_seats();
    let (url, bodies, let_go) = token_endpoint().await;
    let scratch = Scratch::new("oauth-capture");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(data.join("providers")).unwrap();
    // Claude's descriptor, its token endpoint the stand-in's, sent back to a
    // loopback address as Codex's is.
    let mut claude: Value = serde_json::from_str(include_str!("../../../providers/claude.json")).unwrap();
    claude["oauth"]["token_url"] = json!(format!("{url}/v1/oauth/token"));
    claude["oauth"]["extra_token_hosts"] = json!([]);
    claude["oauth"]["redirect_uri"] = json!("http://localhost:54545/callback");
    std::fs::write(data.join("providers").join("claude.json"), claude.to_string()).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.clients = Some("127.0.0.1:0".into());
    config.features_override = Some("oauth_loopback_capture".into());
    // It trusts a certificate that is not there yet: until it is, the hub
    // has no HTTPS client to reach a provider with.
    let (settings, trusted) = (data.join("gateway-settings.json"), data.join("trusted.pem"));
    std::fs::write(&settings, json!({ "trusted_certificates": [trusted] }).to_string()).unwrap();
    config.gateway_settings = Some(settings);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let vendor = Arc::new(Vendor::default());
    hub.way.remote_mcp_oauth_flows().set_transport(vendor.clone());
    let who = json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() });
    let mut member = Client::connect(&hub.config.socket, who.clone());
    for (id, name) in [(LAPTOP, "Laptop"), (DESK, "Desk"), (OLD, "Old desk")] {
        member.done("node.pair", json!({ "id": id, "name": name, "public_key": pill_hub::keys::digest(&format!("key-of-{id}")) }));
    }
    let catches = ["durable_steer", OAUTH_CAPTURE_FEATURE];
    let mut laptop = on_line(&hub, LAPTOP, &catches).await;
    let mut desk = on_line(&hub, DESK, &catches).await;
    let mut old = on_line(&hub, OLD, &["durable_steer"]).await;
    member.created("device.pair", json!({ "name": "Phone", "public_key": pill_hub::keys::digest("a-token-for-a-phone") }));
    let mut phone = Device::dial(hub.clients.as_ref().expect("listening for clients").address(), "a-token-for-a-phone").await;

    // ------------------------------------------------- an account's sign-in
    member.done("account.add", json!({ "name": "Claude Max", "kind": "sign_in", "provider": "claude", "format": "", "address": "", "models": { "claude-x": "" } }));
    let started = member.done("account.sign_in", json!({ "account": "Claude Max" }))["output"].clone();
    let state = param(started["link"].as_str().unwrap(), "state");
    let order = ordered(&mut laptop).await;
    assert_eq!((order.host.as_str(), order.port, order.path.as_str(), order.state.as_str()), ("localhost", 54545, "/callback", state.as_str()));
    assert!(order.ttl_ms > 0 && order.ttl_ms <= 600_000, "{}", order.ttl_ms);
    let keys: Vec<String> = serde_json::to_value(&order).unwrap().as_object().unwrap().keys().cloned().collect();
    assert_eq!(keys, ["host", "id", "path", "port", "state", "ttl_ms"], "nothing else of the sign-in leaves the hub");
    assert_eq!(ordered(&mut desk).await, order, "each that catches");
    let told = phone.told().await;
    assert_eq!((told.account.as_deref(), told.flow_id.as_deref(), told.state.as_str(), told.port), (Some("Claude Max"), None, "starting", Some(54545)));

    laptop.send(&says(&order.id, "port_in_use")).await;
    desk.send(&says(&order.id, "port_in_use")).await;
    assert_eq!(phone.told().await.state, "port_in_use", "told at once that it is pasted");
    desk.send(&says(&order.id, "listening")).await;
    assert_eq!(phone.told().await.state, "listening");

    // A machine never given the order, then one that was, with another
    // `state`: neither is taken.
    let query = format!("code=the-code&state={state}");
    old.send(&caught(&order.id, &query)).await;
    laptop.send(&caught(&order.id, "code=a-strangers&state=another")).await;
    laptop.send(&caught("oac_unknown", &query)).await;
    laptop.send(&says("oac_unknown", "listening")).await;
    called_off(&mut laptop, "oac_unknown").await;
    let refused = member.cmd("account.finish_sign_in", json!({ "account": "Claude Max" })).unwrap_err().to_string();
    assert!(refused.contains("hand in"), "nothing was caught: {refused}");
    assert!(bodies.lock().unwrap().is_empty());

    desk.send(&caught(&order.id, &query)).await;
    called_off(&mut laptop, &order.id).await;
    called_off(&mut desk, &order.id).await;
    assert_eq!(phone.told().await.state, "caught");
    laptop.send(&caught(&order.id, &format!("code=a-second&state={state}"))).await;
    assert!(bodies.lock().unwrap().is_empty(), "nothing traded until the member's own finish");
    // Nothing to reach the provider with: the return is still there after.
    let refused = member.cmd("account.finish_sign_in", json!({ "account": "Claude Max" })).unwrap_err().to_string();
    assert!(refused.contains("HTTPS client"), "{refused}");
    certificate(&trusted);
    member.done("account.finish_sign_in", json!({ "account": "Claude Max" }));
    let row = hub.record.read(|store| store.find::<SignIn>("Claude Max")).await.unwrap().unwrap();
    assert_eq!(row.state, SignInState::Done, "{row:?}");
    let traded: Vec<Value> = bodies.lock().unwrap().iter().map(|body| serde_json::from_str(body).unwrap()).collect();
    assert_eq!(traded.len(), 1);
    assert_eq!((traded[0]["code"].as_str(), traded[0]["redirect_uri"].as_str()), (Some("the-code"), Some("http://localhost:54545/callback")));
    assert!(member.cmd("account.finish_sign_in", json!({ "account": "Claude Max" })).is_err(), "once");
    let events = hub.record.read(|store| store.events_since(pill_proto::Revision::ZERO)).await.unwrap();
    let events = serde_json::to_string(&events).unwrap();
    for secret in ["the-code", state.as_str(), "caught-access-token"] {
        assert!(!events.contains(secret), "{secret} is in the record");
    }

    // Caught while the same address, pasted, is with the provider: the
    // finish that hands nothing in trades nothing beside it.
    member.done("account.sign_in", json!({ "account": "Claude Max" }));
    let order = ordered(&mut laptop).await;
    let query = format!("code=code-held&state={}", order.state);
    let pasted = later(&hub, &who, "account.finish_sign_in", json!({ "account": "Claude Max", "pasted": format!("http://localhost:54545/callback?{query}") }));
    eventually("the pasted one is with the provider", || bodies.lock().unwrap().len() == 2).await;
    laptop.send(&caught(&order.id, &query)).await;
    called_off(&mut laptop, &order.id).await;
    let refused = member.cmd("account.finish_sign_in", json!({ "account": "Claude Max" })).unwrap_err().to_string();
    assert!(refused.contains("already with the provider"), "{refused}");
    let_go.notify_one();
    pasted.await.unwrap().expect("the pasted one finishes it");
    assert!(member.cmd("account.finish_sign_in", json!({ "account": "Claude Max" })).is_err());
    assert_eq!(bodies.lock().unwrap().len(), 2, "its code was traded once");

    let signed_in = || {
        let record = hub.record.clone();
        async move {
            let deadline = std::time::Instant::now() + Duration::from_secs(20);
            loop {
                let row = record.read(|store| store.find::<SignIn>("Claude Max")).await.unwrap().unwrap();
                if row.state == SignInState::Done {
                    return;
                }
                assert!(std::time::Instant::now() < deadline, "signed in in time: {row:?}");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    };
    // The page that sent a finish is loaded again while its code is with the
    // provider, and sends it again: the return is spent by then.
    member.done("account.sign_in", json!({ "account": "Claude Max" }));
    let order = ordered(&mut laptop).await;
    laptop.send(&caught(&order.id, &format!("code=held-by-a-page&state={}", order.state))).await;
    called_off(&mut laptop, &order.id).await;
    let feed = hub.clients.as_ref().unwrap().address();
    phone.send("page-finish", "account.finish_sign_in", json!({ "account": "Claude Max" })).await;
    eventually("the page's is with the provider", || bodies.lock().unwrap().len() == 3).await;
    drop(phone);
    let mut phone = Device::dial(feed, "a-token-for-a-phone").await;
    phone.send("page-finish", "account.finish_sign_in", json!({ "account": "Claude Max" })).await;
    let_go.notify_one();
    assert_eq!(phone.answer("page-finish").await, Ok(()));
    signed_in().await;
    assert_eq!(bodies.lock().unwrap().len(), 3, "each code was traded once");

    // All on one line: a finish is with the provider, and the sign-in is
    // called off, started again and finished before it ends, with another
    // command between them.
    member.done("account.sign_in", json!({ "account": "Claude Max" }));
    let order = ordered(&mut laptop).await;
    let landed = format!("http://localhost:54545/callback?code=held-and-called-off&state={}", order.state);
    phone.send("slow-finish", "account.finish_sign_in", json!({ "account": "Claude Max", "pasted": landed })).await;
    eventually("the first is with the provider", || bodies.lock().unwrap().len() == 4).await;
    for (id, name, args) in [
        ("called-off", "account.cancel_sign_in", json!({ "account": "Claude Max" })),
        ("again", "account.sign_in", json!({ "account": "Claude Max" })),
        ("between", "account.add", json!({ "name": "Codex", "kind": "sign_in", "provider": "codex", "format": "", "address": "", "models": { "gpt-x": "" } })),
    ] {
        phone.send(id, name, args).await;
        assert_eq!(phone.answer(id).await, Ok(()), "{name}, while the finish is with the provider");
    }
    called_off(&mut laptop, &order.id).await;
    let order = ordered(&mut laptop).await;
    laptop.send(&caught(&order.id, &format!("code=started-again&state={}", order.state))).await;
    called_off(&mut laptop, &order.id).await;
    phone.send("new-finish", "account.finish_sign_in", json!({ "account": "Claude Max" })).await;
    assert_eq!(phone.answer("new-finish").await, Ok(()), "nor does the new one's finish wait for it");
    signed_in().await;

    // The first ends as another is waited for: refused, and that one's row,
    // flow and listeners are as they were. It is finished after.
    member.done("account.sign_in", json!({ "account": "Claude Max" }));
    let order = ordered(&mut laptop).await;
    let_go.notify_one();
    let refused = phone.answer("slow-finish").await.unwrap_err();
    assert!(refused.contains("called off, or started again"), "{refused}");
    let row = hub.record.read(|store| store.find::<SignIn>("Claude Max")).await.unwrap().unwrap();
    assert_eq!(row.state, SignInState::Waiting, "the one that waits goes on: {row:?}");
    laptop.send(&caught(&order.id, &format!("code=still-good&state={}", order.state))).await;
    called_off(&mut laptop, &order.id).await;
    member.done("account.finish_sign_in", json!({ "account": "Claude Max" }));
    signed_in().await;
    let traded = bodies.lock().unwrap().len();
    assert_eq!(traded, 6);

    // One the provider turned down is told so, not asked for a paste.
    member.done("account.sign_in", json!({ "account": "Claude Max" }));
    let order = ordered(&mut laptop).await;
    laptop.send(&caught(&order.id, &format!("error=access_denied&state={}", order.state))).await;
    called_off(&mut laptop, &order.id).await;
    let refused = member.cmd("account.finish_sign_in", json!({ "account": "Claude Max" })).unwrap_err().to_string();
    assert!(refused.contains("access_denied"), "{refused}");
    let refused = member.cmd("account.finish_sign_in", json!({ "account": "Claude Max" })).unwrap_err().to_string();
    assert!(refused.contains("used already") && refused.contains("start the sign-in again"), "{refused}");

    // Called off, its listeners are.
    member.done("account.sign_in", json!({ "account": "Claude Max" }));
    let order = ordered(&mut laptop).await;
    assert_ne!(order.state, state);
    member.done("account.cancel_sign_in", json!({ "account": "Claude Max" }));
    called_off(&mut laptop, &order.id).await;
    // Too low a port is refused before anything is started.
    let low = member.cmd("account.sign_in", json!({ "account": "Claude Max", "redirect_port": 80 })).unwrap_err().to_string();
    assert!(low.contains("redirect_port"), "{low}");

    // ----------------------------------------------- a hosted MCP server's
    member.created("integration.connect", json!({ "integration_id": "better-stack" }));
    let work = member.created("integration.profile_add", json!({ "integration_id": "better-stack", "name": "Work", "slug": "work", "capability_tier": "read_only" }));
    let begin = |member: &mut Client, more: Value| {
        let mut args = json!({ "integration_id": "better-stack", "profile_id": work, "tier": "read_only" });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let started = member.done("integration.remote_mcp_oauth_start", args)["output"].clone();
        (started["flow_id"].as_str().unwrap().to_owned(), param(started["authorize_url"].as_str().unwrap(), "state"), started["redirect_uri"].as_str().unwrap().to_owned())
    };
    let poll = |member: &mut Client, flow: &str| {
        let output = member.done("integration.remote_mcp_oauth_poll", json!({ "flow_id": flow }))["output"].clone();
        (output["state"].as_str().unwrap().to_owned(), output["capture"].as_str().map(str::to_owned))
    };
    let (flow, state, redirect) = begin(&mut member, json!({}));
    assert_eq!(redirect, PASTE);
    // The desk's line still holds the account's last order.
    let order = desk.until("its order", |frame| if let HubFrame::OauthCapture(order) = frame { (order.state == state).then(|| order.clone()) } else { None }).await;
    assert_eq!((order.host.as_str(), order.port, order.path.as_str()), ("127.0.0.1", 51180, "/"));
    assert_eq!(poll(&mut member, &flow), ("pending".into(), Some("starting".into())));
    let said = |state: &'static str| move |frame: &FeedFrame| matches!(frame, FeedFrame::OauthCapture(said) if said.state == state && said.flow_id.is_some()).then_some(());
    laptop.send(&says(&order.id, "port_in_use")).await;
    desk.send(&says(&order.id, "port_in_use")).await;
    phone.until("the port taken on both", said("port_in_use")).await;
    assert_eq!(poll(&mut member, &flow), ("pending".into(), Some("port_in_use".into())));

    // The laptop goes and comes back: given it again, for the time left.
    laptop.close().await;
    let mut laptop = on_line(&hub, LAPTOP, &catches).await;
    let again = ordered(&mut laptop).await;
    assert_eq!((&again.id, &again.state), (&order.id, &order.state));
    assert!(again.ttl_ms <= order.ttl_ms);
    laptop.send(&caught(&order.id, &format!("code=code-0123456789&state={state}"))).await;
    phone.until("it is caught", said("caught")).await;
    called_off(&mut desk, &order.id).await;
    assert!(vendor.traded.lock().unwrap().is_empty(), "nothing traded until the owner's own poll");
    assert_eq!(poll(&mut member, &flow).0, "done");
    assert!(vendor.traded.lock().unwrap().len() == 1 && vendor.traded.lock().unwrap()[0].contains("code-0123456789"));

    // Called off.
    let (flow, state, _) = begin(&mut member, json!({}));
    let order = ordered(&mut desk).await;
    assert_eq!(order.state, state);
    assert_eq!(member.done("integration.remote_mcp_oauth_cancel", json!({ "flow_id": flow }))["output"]["cancelled"], true);
    called_off(&mut desk, &order.id).await;

    // Pasted while the machines listen: finished, and they are called off.
    let (flow, state, _) = begin(&mut member, json!({}));
    let order = ordered(&mut desk).await;
    assert!(member.cmd("integration.remote_mcp_oauth_finish", json!({ "flow_id": flow, "returned_url": format!("{PASTE}?code=c&state=mistyped") })).is_err());
    assert_eq!(poll(&mut member, &flow), ("pending".into(), Some("starting".into())), "a mistyped paste leaves them listening");
    member.done("integration.remote_mcp_oauth_finish", json!({ "flow_id": flow, "returned_url": format!("{PASTE}?code=pasted-0123456789&state={state}") }));
    called_off(&mut desk, &order.id).await;

    // Back to the hub's own callback, or to a port the caller has: no
    // machine is asked, and the caller's port is the one registered.
    left_alone(&mut desk).await;
    let (_, _, redirect) = begin(&mut member, json!({ "callback_origin": "https://hub.example.com" }));
    assert_eq!(redirect, "https://hub.example.com/oauth/remote-mcp/callback");
    let (_, _, redirect) = begin(&mut member, json!({ "redirect_port": 49200 }));
    assert_eq!(redirect, "http://127.0.0.1:49200/");
    assert_eq!(vendor.registered.lock().unwrap().last().unwrap()["redirect_uris"], json!([redirect]));
    assert!(member.cmd("integration.remote_mcp_oauth_start", json!({ "integration_id": "better-stack", "profile_id": work, "redirect_port": 443 })).is_err());

    // Back to the app's own static page: its waiting tab hands the return
    // over, held to that address and `state`.
    const BOUNCE: &str = "https://app.pill.link/oauth/callback";
    let start = |more: Value| {
        let mut args = json!({ "integration_id": "better-stack", "profile_id": work, "tier": "read_only", "bounce_origin": "https://app.pill.link" });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        args
    };
    let started = member.done("integration.remote_mcp_oauth_start", start(json!({})))["output"].clone();
    assert_eq!((started["callback_mode"].as_str(), started["redirect_uri"].as_str()), (Some("bounce"), Some(BOUNCE)), "{started}");
    assert_eq!(vendor.registered.lock().unwrap().last().unwrap()["redirect_uris"], json!([BOUNCE]));
    let (flow, state) = (started["flow_id"].as_str().unwrap().to_owned(), param(started["authorize_url"].as_str().unwrap(), "state"));
    assert_eq!(poll(&mut member, &flow), ("pending".into(), None), "no machine listens for it");
    for not in [format!("{BOUNCE}?code=c&state=another"), format!("https://evil.example/oauth/callback?code=c&state={state}"), format!("{PASTE}?code=c&state={state}")] {
        assert!(member.cmd("integration.remote_mcp_oauth_finish", json!({ "flow_id": flow, "returned_url": not })).is_err(), "{not}");
    }
    let before = vendor.traded.lock().unwrap().len();
    let done = member.done("integration.remote_mcp_oauth_finish", json!({ "flow_id": flow, "returned_url": format!("{BOUNCE}?code=bounced-0123456789&state={state}") }));
    assert_eq!(done["output"]["state"], "done", "{done}");
    assert!(vendor.traded.lock().unwrap().len() == before + 1 && vendor.traded.lock().unwrap()[before].contains("bounced-0123456789"));
    // The hub's own callback, or a port the caller has, comes first.
    for (more, mode) in [(json!({ "callback_origin": "https://hub.example.com" }), "hub"), (json!({ "redirect_port": 49200 }), "paste")] {
        assert_eq!(member.done("integration.remote_mcp_oauth_start", start(more))["output"]["callback_mode"], mode);
    }
    for origin in ["http://app.pill.link", "https://app.pill.link/x", "capacitor://localhost"] {
        assert!(member.cmd("integration.remote_mcp_oauth_start", start(json!({ "bounce_origin": origin }))).is_err(), "{origin}");
    }
    left_alone(&mut desk).await;
    left_alone(&mut old).await;

    // An account's, caught and then left until it lapsed: nothing is traded.
    member.done("account.sign_in", json!({ "account": "Claude Max" }));
    let order = ordered(&mut desk).await;
    desk.send(&caught(&order.id, &format!("code=too-late&state={}", order.state))).await;
    called_off(&mut desk, &order.id).await;
    let lapses_at = hub.record.read(|store| store.find::<SignIn>("Claude Max")).await.unwrap().unwrap().lapses_at;
    clock.advance(lapses_at - pill_hub::Clock::now(clock.as_ref()) + 1);
    let refused = member.cmd("account.finish_sign_in", json!({ "account": "Claude Max" })).unwrap_err().to_string();
    assert!(refused.contains("start it again"), "{refused}");
    assert_eq!(bodies.lock().unwrap().len(), traded, "none of it reached the provider");
    hub.stop().await;

    // ------------------------------------------ a hub that does not offer it
    let data = scratch.dir.join("plain");
    std::fs::create_dir_all(&data).unwrap();
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.features_override = Some("-oauth_loopback_capture".into());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock).await.unwrap();
    hub.way.remote_mcp_oauth_flows().set_transport(vendor.clone());
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.done("node.pair", json!({ "id": LAPTOP, "name": "Laptop", "public_key": pill_hub::keys::digest(&format!("key-of-{LAPTOP}")) }));
    let mut laptop = on_line(&hub, LAPTOP, &catches).await;
    member.created("integration.connect", json!({ "integration_id": "better-stack" }));
    let work = member.created("integration.profile_add", json!({ "integration_id": "better-stack", "name": "Work", "slug": "work", "capability_tier": "read_only" }));
    let started = member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "better-stack", "profile_id": work }))["output"].clone();
    assert_eq!(started["redirect_uri"].as_str(), Some(PASTE));
    let polled = member.done("integration.remote_mcp_oauth_poll", json!({ "flow_id": started["flow_id"] }))["output"].clone();
    assert!(polled["state"] == "pending" && polled.get("capture").is_none(), "{polled}");
    left_alone(&mut laptop).await;
    // Nor does it send a browser to the app's static page.
    let started = member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "better-stack", "profile_id": work, "bounce_origin": "https://app.pill.link" }))["output"].clone();
    assert_eq!((started["callback_mode"].as_str(), started["redirect_uri"].as_str()), (Some("paste"), Some(PASTE)));
    hub.stop().await;
}

/// What a machine that signs in with `github`'s own program says it does.
const RUNS_STEPS: [&str; 5] = ["durable_steer", INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE, INTEGRATION_OWNER_STEP_STREAM_FEATURE];

/// The studio answers the next order of an integration's.
async fn answers(studio: &mut StandIn, result: impl FnOnce(&IntegrationOp) -> IntegrationResult) {
    let order = studio.until("an order for the studio", |frame| if let HubFrame::Integration(order) = frame { Some(order.clone()) } else { None }).await;
    let result = result(&order.op);
    studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result })).await;
}

/// A live sign-in started on the studio: its session.
async fn step_started(hub: &Hub, who: &Value, studio: &mut StandIn) -> String {
    let asked = later(hub, who, "integration.owner_step_start", json!({ "integration_id": "github" }));
    answers(studio, |op| {
        let IntegrationOp::OwnerStepStart { session_id, .. } = op else { panic!("{op:?}") };
        IntegrationResult::OwnerStepStarted { session_id: session_id.clone() }
    })
    .await;
    asked.await.unwrap().unwrap()["output"]["session_id"].as_str().unwrap().to_owned()
}

/// One poll of it, its program listening on `port` with `state`: what the
/// screen is told.
async fn step_polled(hub: &Hub, who: &Value, studio: &mut StandIn, session: &str, port: u16, state: &str, stands: OwnerStepSessionState) -> Value {
    let page = format!("https://auth.example.com/oauth2/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A{port}%2Fcallback&state={state}");
    let callback = OwnerStepCallback::of(&page);
    assert!(callback.is_some());
    let asked = later(hub, who, "integration.owner_step_poll", json!({ "session_id": session, "wait_ms": 0 }));
    let parsed = OwnerStepParsed { verification_uri: Some(page.clone()), callback, ..OwnerStepParsed::default() };
    answers(studio, |_| IntegrationResult::OwnerStepEvents { session_id: session.to_owned(), state: stands, seq: 1, chunks: Vec::new(), parsed, exit_code: None, error: None }).await;
    let polled = asked.await.unwrap().unwrap()["output"].clone();
    assert_eq!(polled["parsed"], json!({ "verification_uri": page, "qr_seq": 0 }), "where it listens is the hub's own");
    polled
}

/// A poll of one whose return was lost, `stands` as its machine still says:
/// ended there, and why, as the screen is told.
async fn step_ends(hub: &Hub, who: &Value, studio: &mut StandIn, session: &str) -> String {
    let asked = later(hub, who, "integration.owner_step_poll", json!({ "session_id": session, "wait_ms": 0 }));
    answers(studio, |op| {
        assert!(matches!(op, IntegrationOp::OwnerStepPoll { .. }), "{op:?}");
        IntegrationResult::OwnerStepEvents { session_id: session.to_owned(), state: OwnerStepSessionState::Running, seq: 1, chunks: Vec::new(), parsed: OwnerStepParsed::default(), exit_code: None, error: None }
    })
    .await;
    answers(studio, |op| {
        assert!(matches!(op, IntegrationOp::OwnerStepCancel { session_id } if session_id == session), "its program is ended: {op:?}");
        IntegrationResult::OwnerStepCancelled { session_id: session.to_owned(), cancelled: true }
    })
    .await;
    let polled = asked.await.unwrap().unwrap()["output"].clone();
    assert_eq!(polled["state"], "failed", "{polled}");
    assert!(!polled.to_string().contains("the-code") && !polled.to_string().contains("state-lost"), "nothing of the return: {polled}");
    let again = later(hub, who, "integration.owner_step_poll", json!({ "session_id": session, "wait_ms": 0 }));
    assert!(again.await.unwrap().is_err(), "it is over");
    polled["error"].as_str().unwrap().to_owned()
}

/// What `node` says came of the return it was given.
fn came(session: &str, reason: Option<&str>) -> NodeFrame {
    NodeFrame::OauthCaptureDelivered(OauthCaptureDeliveredFrame { id: session.into(), ok: reason.is_none(), reason: reason.map(Into::into) })
}

async fn delivered(node: &mut StandIn) -> OauthCaptureDeliver {
    node.until("its program's return", |frame| if let HubFrame::OauthCaptureDeliver(deliver) = frame { Some(deliver.clone()) } else { None }).await
}

/// Neither a return nor an order reaches `node`.
async fn handed_nothing(node: &mut StandIn) {
    while let Ok(frame) = node.next(Duration::from_millis(400)).await {
        assert!(!matches!(frame, HubFrame::OauthCapture(_) | HubFrame::OauthCaptureDeliver(_)), "{frame:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_programs_own_sign_in_elsewhere_is_caught_here_and_handed_to_its_machine_once() {
    use OwnerStepSessionState::{Done, Running};
    let _alone = alone().await;
    let scratch = Scratch::new("oauth-capture-step");
    for offered in [true, false] {
        let data = scratch.dir.join(format!("hub-{offered}"));
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(ManualClock::at(now_ms()));
        let mut config = Config::at(&data);
        config.tick_ms = 50;
        config.features_override = (!offered).then(|| "-oauth_loopback_capture".into());
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
        let hub = Hub::start(config, clock).await.unwrap();
        let who = json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() });
        let mut member = Client::connect(&hub.config.socket, who.clone());
        for (id, name) in [(LAPTOP, "Laptop"), (DESK, "Studio"), (OLD, "Second laptop")] {
            member.done("node.pair", json!({ "id": id, "name": name, "public_key": pill_hub::keys::digest(&format!("key-of-{id}")) }));
        }
        // The studio both runs the program and has a desktop of its own.
        let runs: Vec<&str> = RUNS_STEPS.into_iter().chain([OAUTH_CAPTURE_FEATURE, OAUTH_CALLBACK_DELIVER_FEATURE]).collect();
        let mut laptop = on_line(&hub, LAPTOP, &["durable_steer", OAUTH_CAPTURE_FEATURE]).await;
        let mut second = on_line(&hub, OLD, &["durable_steer", OAUTH_CAPTURE_FEATURE]).await;
        let mut studio = on_line(&hub, DESK, &runs).await;
        member.done("integration.connect", json!({ "integration_id": "github", "default_node": DESK }));

        let session = step_started(&hub, &who, &mut studio).await;
        step_polled(&hub, &who, &mut studio, &session, 8085, "state-one", Running).await;
        if !offered {
            left_alone(&mut laptop).await;
            handed_nothing(&mut studio).await;
            hub.stop().await;
            continue;
        }
        let order = ordered(&mut laptop).await;
        assert_eq!((order.host.as_str(), order.port, order.path.as_str(), order.state.as_str()), ("localhost", 8085, "/callback", "state-one"));
        assert_eq!(ordered(&mut second).await.id, order.id);
        handed_nothing(&mut studio).await;
        // Said again by the next poll: ordered once.
        step_polled(&hub, &who, &mut studio, &session, 8085, "state-one", Running).await;
        goes_on(&mut laptop).await;

        // Taken from a machine given the order, with its `state`, once: for
        // the studio alone.
        studio.send(&caught(&order.id, "code=c&state=state-one")).await;
        laptop.send(&caught(&order.id, "code=c&state=state-two")).await;
        handed_nothing(&mut studio).await;
        laptop.send(&caught(&order.id, "code=the-code&state=state-one")).await;
        let handed = delivered(&mut studio).await;
        assert_eq!(handed, OauthCaptureDeliver { id: session.clone(), host: "localhost".into(), port: 8085, path: "/callback".into(), query: "code=the-code&state=state-one".into() });
        called_off(&mut laptop, &order.id).await;
        called_off(&mut second, &order.id).await;
        second.send(&caught(&order.id, "code=the-code&state=state-one")).await;
        step_polled(&hub, &who, &mut studio, &session, 8085, "state-three", Running).await;
        handed_nothing(&mut studio).await;
        handed_nothing(&mut laptop).await;
        step_polled(&hub, &who, &mut studio, &session, 8085, "state-one", Done).await;

        // One called off, and one that ends, are caught for no longer.
        let session = step_started(&hub, &who, &mut studio).await;
        step_polled(&hub, &who, &mut studio, &session, 8086, "state-off", Running).await;
        let order = ordered(&mut laptop).await;
        let asked = later(&hub, &who, "integration.owner_step_cancel", json!({ "session_id": session }));
        answers(&mut studio, |_| IntegrationResult::OwnerStepCancelled { session_id: session.clone(), cancelled: true }).await;
        asked.await.unwrap().unwrap();
        called_off(&mut laptop, &order.id).await;
        laptop.send(&caught(&order.id, "code=c&state=state-off")).await;
        let session = step_started(&hub, &who, &mut studio).await;
        step_polled(&hub, &who, &mut studio, &session, 8087, "state-ends", Running).await;
        let order = ordered(&mut laptop).await;
        step_polled(&hub, &who, &mut studio, &session, 8087, "state-ends", Done).await;
        called_off(&mut laptop, &order.id).await;
        handed_nothing(&mut studio).await;

        // The studio goes away: its listeners close at once. Back, it is
        // never one of them, and its next poll has them listen again.
        let session = step_started(&hub, &who, &mut studio).await;
        step_polled(&hub, &who, &mut studio, &session, 8088, "state-away", Running).await;
        let order = ordered(&mut laptop).await;
        studio.close().await;
        called_off(&mut laptop, &order.id).await;
        let mut studio = on_line(&hub, DESK, &runs).await;
        step_polled(&hub, &who, &mut studio, &session, 8088, "state-away", Running).await;
        let again = ordered(&mut laptop).await;
        assert_ne!(again.id, order.id);
        handed_nothing(&mut studio).await;

        // One from before takes no return: nothing is caught for it.
        studio.close().await;
        called_off(&mut laptop, &again.id).await;
        let mut studio = on_line(&hub, DESK, &RUNS_STEPS).await;
        let session = step_started(&hub, &who, &mut studio).await;
        step_polled(&hub, &who, &mut studio, &session, 8089, "state-old", Running).await;
        left_alone(&mut laptop).await;
        hub.stop().await;
    }
}

/// A program's return that never got to it ends the sign-in at its next poll,
/// saying why, and ends the program: refused there, nothing listening, or no
/// sign-in there to take it. One taken goes on, as does one whose machine's
/// line dropped before it said, until it says; so does one on a machine from
/// before, which says nothing; and a program that ended by itself says how,
/// whatever came of its return.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_programs_return_that_never_got_to_it_ends_its_sign_in() {
    use OwnerStepSessionState::{Done, Running};
    let _alone = alone().await;
    let scratch = Scratch::new("oauth-capture-lost");
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&scratch.dir);
    config.tick_ms = 50;
    config.features_override = Some("oauth_loopback_capture".into());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock).await.unwrap();
    let who = json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() });
    let mut member = Client::connect(&hub.config.socket, who.clone());
    for (id, name) in [(LAPTOP, "Laptop"), (DESK, "Studio"), (OLD, "Second laptop")] {
        member.done("node.pair", json!({ "id": id, "name": name, "public_key": pill_hub::keys::digest(&format!("key-of-{id}")) }));
    }
    let before: Vec<&str> = RUNS_STEPS.into_iter().chain([OAUTH_CALLBACK_DELIVER_FEATURE]).collect();
    let runs: Vec<&str> = before.iter().copied().chain([OAUTH_CALLBACK_ACK_FEATURE]).collect();
    let mut laptop = on_line(&hub, LAPTOP, &["durable_steer", OAUTH_CAPTURE_FEATURE]).await;
    let mut second = on_line(&hub, OLD, &["durable_steer"]).await;
    let mut studio = on_line(&hub, DESK, &runs).await;
    member.done("integration.connect", json!({ "integration_id": "github", "default_node": DESK }));

    // One whose return is caught, and sent to the studio.
    macro_rules! sent {
        ($port:expr) => {{
            let session = step_started(&hub, &who, &mut studio).await;
            step_polled(&hub, &who, &mut studio, &session, $port, "state-lost", Running).await;
            let order = ordered(&mut laptop).await;
            laptop.send(&caught(&order.id, "code=the-code&state=state-lost")).await;
            assert_eq!(delivered(&mut studio).await.id, session);
            session
        }};
    }

    for (port, reason, says) in [(8085, "refused", "did not accept it"), (8086, "not_listening", "no longer waiting"), (8087, "not_waiting", "did not reach Studio"), (8088, "code=the-code", "did not reach Studio")] {
        let session = sent!(port);
        // Another machine's word of it is nobody's.
        second.send(&came(&session, None)).await;
        studio.send(&came(&session, Some(reason))).await;
        let why = step_ends(&hub, &who, &mut studio, &session).await;
        assert!(why.contains(says) && why.contains("Studio") && why.ends_with("Try again."), "{reason}: {why}");
    }

    // Taken: it goes on, however its line goes since, until it ends.
    let session = sent!(8089);
    studio.send(&came(&session, None)).await;
    let polled = step_polled(&hub, &who, &mut studio, &session, 8089, "state-lost", Running).await;
    assert_eq!((polled["state"].as_str(), polled["error"].as_str()), (Some("running"), None));
    left_alone(&mut laptop).await;
    step_polled(&hub, &who, &mut studio, &session, 8089, "state-lost", Done).await;

    // The program ended by itself: done is done.
    let session = sent!(8090);
    studio.send(&came(&session, Some("refused"))).await;
    let polled = step_polled(&hub, &who, &mut studio, &session, 8090, "state-lost", Done).await;
    assert_eq!((polled["state"].as_str(), polled["error"].as_str()), (Some("done"), None));

    // The studio's line drops before it says, as its program trades the code:
    // the sign-in goes on as it is back, not caught for again. What it says
    // then counts, a refusal too.
    for (port, said) in [(8091, None), (8092, Some(None)), (8094, Some(Some("refused")))] {
        let session = sent!(port);
        studio.close().await;
        eventually("the studio is away", || !on_line_now(&hub, DESK)).await;
        studio = on_line(&hub, DESK, &runs).await;
        let polled = step_polled(&hub, &who, &mut studio, &session, port, "state-lost", Running).await;
        assert_eq!((polled["state"].as_str(), polled["error"].as_str()), (Some("running"), None), "{polled}");
        if let Some(reason) = said {
            studio.send(&came(&session, reason)).await;
        }
        if said == Some(Some("refused")) {
            assert!(step_ends(&hub, &who, &mut studio, &session).await.contains("did not accept it"));
        } else {
            let polled = step_polled(&hub, &who, &mut studio, &session, port, "state-lost", Running).await;
            assert_eq!((polled["state"].as_str(), polled["error"].as_str()), (Some("running"), None), "{polled}");
            step_polled(&hub, &who, &mut studio, &session, port, "state-lost", Done).await;
        }
        left_alone(&mut laptop).await;
    }

    // One from before says nothing of it: taken for handed on, as ever.
    studio.close().await;
    eventually("the studio is away", || !on_line_now(&hub, DESK)).await;
    studio = on_line(&hub, DESK, &before).await;
    let session = sent!(8093);
    let polled = step_polled(&hub, &who, &mut studio, &session, 8093, "state-lost", Running).await;
    assert_eq!((polled["state"].as_str(), polled["error"].as_str()), (Some("running"), None));
    hub.stop().await;
}

/// A poll of one whose machine is away: what the screen is told.
async fn polled_away(hub: &Hub, who: &Value, session: &str) -> Value {
    later(hub, who, "integration.owner_step_poll", json!({ "session_id": session, "after_seq": 7, "wait_ms": 0 })).await.unwrap().unwrap()["output"].clone()
}

/// The machine's line is down as the screen polls, after it was sent the
/// return: the sign-in goes on, the page still on the screen, and ends as its
/// program does once it is back. So it does where a poll waited through all
/// of its time for an answer that never came, the program ending meanwhile:
/// 25 s on, the next poll is told how. So it does once its program took the
/// return, which it may answer before it trades the code. A machine that says
/// it runs no such sign-in ends it at once, taken or not, as does one away
/// that was sent no return.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_poll_while_the_machine_is_away_ends_no_sign_in_whose_return_it_was_sent() {
    use OwnerStepSessionState::{Done, Running};
    let _alone = alone().await;
    let scratch = Scratch::new("oauth-capture-away");
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&scratch.dir);
    config.tick_ms = 50;
    config.features_override = Some("oauth_loopback_capture".into());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock).await.unwrap();
    let who = json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() });
    let mut member = Client::connect(&hub.config.socket, who.clone());
    for (id, name) in [(LAPTOP, "Laptop"), (DESK, "Studio")] {
        member.done("node.pair", json!({ "id": id, "name": name, "public_key": pill_hub::keys::digest(&format!("key-of-{id}")) }));
    }
    let runs: Vec<&str> = RUNS_STEPS.into_iter().chain([OAUTH_CALLBACK_DELIVER_FEATURE, OAUTH_CALLBACK_ACK_FEATURE]).collect();
    let mut laptop = on_line(&hub, LAPTOP, &["durable_steer", OAUTH_CAPTURE_FEATURE]).await;
    let mut studio = on_line(&hub, DESK, &runs).await;
    member.done("integration.connect", json!({ "integration_id": "github", "default_node": DESK }));

    // One whose return is sent to the studio: its session, and what its
    // screen draws.
    macro_rules! sent {
        ($port:expr) => {{
            let session = step_started(&hub, &who, &mut studio).await;
            let drawn = step_polled(&hub, &who, &mut studio, &session, $port, "state-lost", Running).await["parsed"].clone();
            let order = ordered(&mut laptop).await;
            laptop.send(&caught(&order.id, "code=the-code&state=state-lost")).await;
            assert_eq!(delivered(&mut studio).await.id, session);
            (session, drawn)
        }};
    }
    macro_rules! goes {
        () => {{
            studio.close().await;
            eventually("the studio is away", || !on_line_now(&hub, DESK)).await;
        }};
    }
    // Back, it says the return was taken, and its program ends well.
    macro_rules! back_and_done {
        ($session:expr, $port:expr) => {{
            studio = on_line(&hub, DESK, &runs).await;
            studio.send(&came(&$session, None)).await;
            let polled = step_polled(&hub, &who, &mut studio, &$session, $port, "state-lost", Running).await;
            assert_eq!((polled["state"].as_str(), polled["error"].as_str()), (Some("running"), None), "{polled}");
            step_polled(&hub, &who, &mut studio, &$session, $port, "state-lost", Done).await;
        }};
    }
    let goes_on = |polled: &Value, drawn: &Value| {
        assert_eq!((polled["state"].as_str(), polled["error"].as_str(), polled["seq"].as_u64()), (Some("running"), None, Some(7)), "{polled}");
        assert_eq!(&polled["parsed"], drawn, "the page stays on the screen");
        assert!(drawn["verification_uri"].is_string());
    };

    // Polled while its line is down, more than once: never answered at once,
    // or the screen would ask again and again.
    let (session, drawn) = sent!(8101);
    goes!();
    for _ in 0..2 {
        let began = std::time::Instant::now();
        goes_on(&polled_away(&hub, &who, &session).await, &drawn);
        assert!(began.elapsed() >= Duration::from_millis(400), "{:?}", began.elapsed());
    }
    back_and_done!(session, 8101);

    // A poll on its way as the line drops, for longer than it waits (its own
    // wait and what an answer is given beyond it, 19 s), and its program
    // ends meanwhile: what the studio answered it, sent once it is back, is
    // nobody's by then, and the next poll is told the same.
    let (session, drawn) = sent!(8102);
    let asked = later(&hub, &who, "integration.owner_step_poll", json!({ "session_id": session, "after_seq": 7, "wait_ms": 4_000 }));
    let given_up = studio.until("the poll", |frame| if let HubFrame::Integration(order) = frame { matches!(order.op, IntegrationOp::OwnerStepPoll { .. }).then(|| order.id.clone()) } else { None }).await;
    let began = std::time::Instant::now();
    goes!();
    goes_on(&asked.await.unwrap().unwrap()["output"], &drawn);
    assert!(began.elapsed() >= Duration::from_secs(18), "it waited for all of it: {:?}", began.elapsed());
    while began.elapsed() < Duration::from_secs(25) {
        goes_on(&polled_away(&hub, &who, &session).await, &drawn);
    }
    studio = on_line(&hub, DESK, &runs).await;
    studio.send(&came(&session, None)).await;
    let done = IntegrationResult::OwnerStepEvents { session_id: session.clone(), state: Done, seq: 8, chunks: Vec::new(), parsed: OwnerStepParsed::default(), exit_code: Some(0), error: None };
    studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: given_up, result: done })).await;
    let polled = step_polled(&hub, &who, &mut studio, &session, 8102, "state-lost", Done).await;
    assert_eq!((polled["state"].as_str(), polled["error"].as_str()), (Some("done"), None), "{polled}");

    // Its program took the return, then the line drops as it trades the code:
    // it goes on, and ends as its program does.
    let (session, drawn) = sent!(8105);
    studio.send(&came(&session, None)).await;
    step_polled(&hub, &who, &mut studio, &session, 8105, "state-lost", Running).await;
    goes!();
    for _ in 0..2 {
        goes_on(&polled_away(&hub, &who, &session).await, &drawn);
    }
    studio = on_line(&hub, DESK, &runs).await;
    let polled = step_polled(&hub, &who, &mut studio, &session, 8105, "state-lost", Done).await;
    assert_eq!((polled["state"].as_str(), polled["error"].as_str()), (Some("done"), None), "{polled}");

    // Taken, but its machine does not run it any more: over at once.
    let (session, _) = sent!(8106);
    studio.send(&came(&session, None)).await;
    step_polled(&hub, &who, &mut studio, &session, 8106, "state-lost", Running).await;
    let asked = later(&hub, &who, "integration.owner_step_poll", json!({ "session_id": session, "wait_ms": 0 }));
    answers(&mut studio, |_| IntegrationResult::Refused { reason: "that sign-in session is not running here".into() }).await;
    assert_eq!(asked.await.unwrap().unwrap()["output"]["state"], "failed");

    // Its machine does not run it any more: over, though its return was sent.
    let (session, _) = sent!(8103);
    let asked = later(&hub, &who, "integration.owner_step_poll", json!({ "session_id": session, "wait_ms": 0 }));
    answers(&mut studio, |_| IntegrationResult::Refused { reason: "that sign-in session is not running here".into() }).await;
    let polled = asked.await.unwrap().unwrap()["output"].clone();
    assert_eq!((polled["state"].as_str(), polled["error"].as_str()), (Some("failed"), Some("that sign-in session is not running here")), "{polled}");
    assert!(later(&hub, &who, "integration.owner_step_poll", json!({ "session_id": session, "wait_ms": 0 })).await.unwrap().is_err(), "it is over");

    // Sent none, though one is caught for: a machine away ends it.
    let session = step_started(&hub, &who, &mut studio).await;
    step_polled(&hub, &who, &mut studio, &session, 8104, "state-lost", Running).await;
    let order = ordered(&mut laptop).await;
    goes!();
    called_off(&mut laptop, &order.id).await;
    let polled = later(&hub, &who, "integration.owner_step_poll", json!({ "session_id": session, "wait_ms": 0 })).await.unwrap().unwrap()["output"].clone();
    assert_eq!(polled["state"], "failed", "{polled}");
    assert!(polled["error"].as_str().is_some_and(|why| why.contains("Studio")), "{polled}");
    assert!(later(&hub, &who, "integration.owner_step_poll", json!({ "session_id": session, "wait_ms": 0 })).await.unwrap().is_err(), "it is over");
    hub.stop().await;
}

/// A second member, no owner, written into the record's file as no command
/// of today makes one.
fn add_bea(record: &std::path::Path, owner: &str) {
    let conn = rusqlite::Connection::open(record).unwrap();
    let (body, rev, created): (String, i64, i64) = conn.query_row("SELECT body, rev, created_rev FROM r_member WHERE id = ?1", [owner], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap();
    let mut row: Value = serde_json::from_str(&body).unwrap();
    row["id"] = json!(BEA);
    row["name"] = json!("Bea");
    row["role"] = json!("member");
    conn.execute("INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) VALUES (?1, ?2, ?3, 0, ?4, 0)", rusqlite::params![BEA, rev, created, row.to_string()]).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_in_is_caught_on_its_own_members_machines_and_told_to_their_devices_alone() {
    let _alone = alone().await;
    // Two people's devices are paired by the local key, the second after the first.
    demo_seats();
    let scratch = Scratch::new("oauth-capture-two");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.clients = Some("127.0.0.1:0".into());
    config.features_override = Some("oauth_loopback_capture".into());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    add_bea(&config.record_path(), &owner);
    let hub = Hub::start(config, clock).await.unwrap();
    let vendor = Arc::new(Vendor::default());
    hub.way.remote_mcp_oauth_flows().set_transport(vendor.clone());
    let who = json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() });
    let mut member = Client::connect(&hub.config.socket, who.clone());
    let mut bea = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": BEA, "key": hub.keys.local_key() }));
    for (by, id, name) in [(&mut member, LAPTOP, "Laptop"), (&mut bea, DESK, "Bea's desk")] {
        by.done("node.pair", json!({ "id": id, "name": name, "public_key": pill_hub::keys::digest(&format!("key-of-{id}")) }));
        by.created("device.pair", json!({ "name": name, "public_key": pill_hub::keys::digest(&format!("a-token-beside-{id}")) }));
    }
    let catches = ["durable_steer", OAUTH_CAPTURE_FEATURE];
    let mut laptop = on_line(&hub, LAPTOP, &catches).await;
    let mut desk = on_line(&hub, DESK, &catches).await;
    let feed = hub.clients.as_ref().expect("listening for clients").address();
    let (mine, beas) = (format!("a-token-beside-{LAPTOP}"), format!("a-token-beside-{DESK}"));
    let mut phone = Device::dial(feed, &mine).await;
    let mut beas_phone = Device::dial(feed, &beas).await;

    // The owner's sign-in: to the owner's machine alone, as it starts and as
    // Bea's connects.
    member.done("account.add", json!({ "name": "Codex", "kind": "sign_in", "provider": "codex", "format": "", "address": "", "models": { "gpt-x": "" } }));
    member.done("account.sign_in", json!({ "account": "Codex" }));
    let order = ordered(&mut laptop).await;
    assert_eq!((order.host.as_str(), order.port, order.path.as_str()), ("localhost", 1455, "/auth/callback"));
    assert_eq!(phone.told().await.state, "starting");
    left_alone(&mut desk).await;
    desk.close().await;
    let mut desk = on_line(&hub, DESK, &catches).await;
    left_alone(&mut desk).await;
    desk.send(&caught(&order.id, &format!("code=beas&state={}", order.state))).await;
    laptop.send(&says(&order.id, "listening")).await;
    assert_eq!(phone.told().await.state, "listening", "and nothing Bea's machine sends is taken");

    // The page loaded again, the machine gone and back, the return caught,
    // and the page loaded again.
    drop(phone);
    let mut phone = Device::dial(feed, &mine).await;
    let told = phone.told().await;
    assert_eq!((told.account.as_deref(), told.state.as_str(), told.port), (Some("Codex"), "listening", Some(1455)));
    laptop.close().await;
    assert_eq!(phone.told().await.state, "none", "nothing listens: the address is pasted");
    let mut laptop = on_line(&hub, LAPTOP, &catches).await;
    let again = ordered(&mut laptop).await;
    assert_eq!((&again.id, &again.state), (&order.id, &order.state));
    assert_eq!(phone.told().await.state, "starting");
    // Another line of its takes this one's place, of a version that catches
    // no more: nothing listens, whatever the one before said.
    laptop.send(&says(&order.id, "listening")).await;
    assert_eq!(phone.told().await.state, "listening");
    let _older = on_line(&hub, LAPTOP, &["durable_steer"]).await;
    assert_eq!(phone.told().await.state, "none");
    let mut laptop = on_line(&hub, LAPTOP, &catches).await;
    assert_eq!(ordered(&mut laptop).await.id, order.id);
    assert_eq!(phone.told().await.state, "starting");
    laptop.send(&caught(&order.id, &format!("code=c&state={}", order.state))).await;
    assert_eq!(phone.told().await.state, "caught", "the return it gives once it is back is taken");
    called_off(&mut laptop, &order.id).await;
    drop(phone);
    let mut phone = Device::dial(feed, &mine).await;
    assert_eq!(phone.told().await.state, "caught", "told again, so it is finished");
    beas_phone.hears_nothing().await;
    drop(beas_phone);
    let mut beas_phone = Device::dial(feed, &beas).await;
    beas_phone.hears_nothing().await;

    // Bea's own, of the same account: hers alone.
    bea.done("account.sign_in", json!({ "account": "Codex" }));
    let order = ordered(&mut desk).await;
    assert_eq!(beas_phone.told().await.state, "starting");
    left_alone(&mut laptop).await;
    // One whose caller listens on the provider's own port itself: no machine
    // is asked, and the one before is called off.
    member.done("account.sign_in", json!({ "account": "Codex", "redirect_port": 1455 }));
    called_off(&mut desk, &order.id).await;
    left_alone(&mut laptop).await;

    // An integration's: one who may not send its commands changes nothing.
    member.created("integration.connect", json!({ "integration_id": "better-stack" }));
    let work = member.created("integration.profile_add", json!({ "integration_id": "better-stack", "name": "Work", "slug": "work", "capability_tier": "read_only" }));
    let started = member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "better-stack", "profile_id": work, "tier": "read_only" }))["output"].clone();
    let (flow, state) = (started["flow_id"].as_str().unwrap().to_owned(), param(started["authorize_url"].as_str().unwrap(), "state"));
    let order = ordered(&mut laptop).await;
    laptop.send(&says(&order.id, "listening")).await;
    phone.until("it listens", |frame| matches!(frame, FeedFrame::OauthCapture(said) if said.flow_id.is_some() && said.state == "listening").then_some(())).await;
    let returned = format!("{PASTE}?code=pasted-0123456789&state={state}");
    let may_not = |bea: &mut Client| {
        for (name, args) in [
            ("integration.remote_mcp_oauth_poll", json!({ "flow_id": flow })),
            ("integration.remote_mcp_oauth_finish", json!({ "flow_id": flow, "returned_url": returned })),
            ("integration.remote_mcp_oauth_cancel", json!({ "flow_id": flow })),
        ] {
            assert!(bea.cmd(name, args).is_err(), "{name}");
        }
    };
    may_not(&mut bea);
    goes_on(&mut laptop).await;
    let polled = member.done("integration.remote_mcp_oauth_poll", json!({ "flow_id": flow }))["output"].clone();
    assert_eq!((polled["state"].as_str(), polled["capture"].as_str()), (Some("pending"), Some("listening")));
    // Nor while it is being finished.
    vendor.holds.store(true, Ordering::Release);
    let finishing = later(&hub, &who, "integration.remote_mcp_oauth_finish", json!({ "flow_id": flow, "returned_url": returned }));
    eventually("the pasted return is with the vendor", || vendor.traded.lock().unwrap().len() == 1).await;
    may_not(&mut bea);
    goes_on(&mut laptop).await;
    vendor.holds.store(false, Ordering::Release);
    vendor.let_go.notify_one();
    assert_eq!(finishing.await.unwrap().expect("finished")["output"]["state"], "done");
    called_off(&mut laptop, &order.id).await;
    left_alone(&mut desk).await;
    hub.stop().await;
}

/// What [`slow_provider`] was asked, and lets go of.
#[derive(Default)]
struct Slow {
    /// Google tokens a project was asked for.
    projects: Mutex<Vec<String>>,
    /// Device codes asked for, and the bodies of the polls.
    devices: Mutex<usize>,
    polls: Mutex<Vec<String>>,
    let_go: tokio::sync::Notify,
}

/// A stand-in of Google's Cloud Code and of a device-code sign-in: a project
/// asked for with a token that names `held`, and the first, third and sixth
/// device codes, are answered once let go, the first one with an error. The
/// fourth code alone is approved; the fifth is turned down once the sixth is
/// asked for.
async fn slow_provider() -> (String, Arc<Slow>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let slow = Arc::new(Slow::default());
    let seen = slow.clone();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let seen = seen.clone();
            tokio::spawn(async move {
                let (mut got, mut buf) = (Vec::new(), [0u8; 8192]);
                let (head, body) = loop {
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    got.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&got).into_owned();
                    if let Some((head, body)) = text.split_once("\r\n\r\n") {
                        let length = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0);
                        if body.len() >= length {
                            break (head.to_owned(), body.to_owned());
                        }
                    }
                    if n == 0 {
                        return;
                    }
                };
                let path = head.split_whitespace().nth(1).unwrap_or_default().to_owned();
                let (status, answer) = if path.ends_with(":loadCodeAssist") {
                    let waits = head.contains("held");
                    seen.projects.lock().unwrap().push(head);
                    if waits {
                        seen.let_go.notified().await;
                    }
                    (200, json!({ "cloudaicompanionProject": "a-project", "currentTier": { "id": "free-tier" } }))
                } else if path.starts_with("/device") {
                    let n = {
                        let mut devices = seen.devices.lock().unwrap();
                        *devices += 1;
                        *devices
                    };
                    if matches!(n, 1 | 3 | 6) {
                        seen.let_go.notified().await;
                    }
                    match n {
                        1 => (400, json!({ "error": "invalid_request" })),
                        n => (200, json!({ "device_code": format!("device-secret-{n}"), "user_code": format!("WXYZ-{n}"), "verification_uri": "https://claude.example/device", "interval": 1, "expires_in": 600 })),
                    }
                } else if body.contains("grant-type%3Adevice_code") {
                    let (approved, turned_down) = (body.contains("device-secret-4"), body.contains("device-secret-5") && *seen.devices.lock().unwrap() >= 6);
                    seen.polls.lock().unwrap().push(body);
                    if approved {
                        (200, json!({ "access_token": "device-access-token", "refresh_token": "device-refresh-token", "expires_in": 3600 }))
                    } else {
                        (400, json!({ "error": if turned_down { "access_denied" } else { "authorization_pending" } }))
                    }
                } else {
                    (404, json!({}))
                };
                let answer = answer.to_string();
                let _ = socket.write_all(format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len()).as_bytes()).await;
            });
        }
    });
    (url, slow)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_step_slow_at_the_provider_changes_nothing_of_a_sign_in_started_since() {
    let _alone = alone().await;
    let (url, slow) = slow_provider().await;
    let scratch = Scratch::new("oauth-slow");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(data.join("providers")).unwrap();
    let mut google: Value = serde_json::from_str(include_str!("../../../providers/google-antigravity.json")).unwrap();
    google["address"] = json!(url);
    google["control_address"] = json!(url);
    google["oauth"]["userinfo_url"] = json!(format!("{url}/userinfo"));
    std::fs::write(data.join("providers").join("google-antigravity.json"), google.to_string()).unwrap();
    let mut claude: Value = serde_json::from_str(include_str!("../../../providers/claude.json")).unwrap();
    claude["oauth"]["token_url"] = json!(format!("{url}/v1/oauth/token"));
    claude["oauth"]["extra_token_hosts"] = json!([]);
    claude["oauth"]["device"] = json!({ "authorization_url": format!("{url}/device/code") });
    std::fs::write(data.join("providers").join("claude.json"), claude.to_string()).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let who = json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() });
    let mut member = Client::connect(&hub.config.socket, who.clone());
    let row = |account: &'static str| {
        let record = hub.record.clone();
        async move { record.read(move |store| store.find::<SignIn>(account)).await.unwrap().unwrap() }
    };
    let reaches = |account: &'static str, state: SignInState| async move {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while row(account).await.state != state {
            assert!(std::time::Instant::now() < deadline, "{state:?} in time: {:?}", row(account).await);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    let looked_for = || slow.projects.lock().unwrap().iter().filter(|head| head.contains("held")).count();
    let keeps = |name: &str| hub.keys.secret_names().iter().any(|(kept, _)| kept == name);

    // A Google token pasted, and its sign-in called off and started again as
    // its project is looked for: the new one still waits, for its own finish.
    member.done("account.add", json!({ "name": "Antigravity", "kind": "sign_in", "provider": "google-antigravity", "format": "", "address": "", "models": { "gemini-x": "" } }));
    let none = member.cmd("account.finish_sign_in", json!({ "account": "Antigravity", "pasted": "early-google-token" })).unwrap_err().to_string();
    assert!(none.contains("no sign-in was started"), "{none}");
    assert!(slow.projects.lock().unwrap().is_empty(), "nothing asked of Google for it");
    member.done("account.sign_in", json!({ "account": "Antigravity" }));
    let pasted = later(&hub, &who, "account.finish_sign_in", json!({ "account": "Antigravity", "pasted": "held-google-token" }));
    eventually("its project is looked for", || looked_for() == 1).await;
    member.done("account.cancel_sign_in", json!({ "account": "Antigravity" }));
    member.done("account.sign_in", json!({ "account": "Antigravity" }));
    let waits = row("Antigravity").await;
    slow.let_go.notify_one();
    let refused = pasted.await.unwrap().unwrap_err().to_string();
    assert!(refused.contains("called off, or started again"), "{refused}");
    assert_eq!(row("Antigravity").await, waits, "the one that waits goes on");
    assert!(keeps("signin:Antigravity") && !keeps("account:Antigravity"));
    member.done("account.finish_sign_in", json!({ "account": "Antigravity", "pasted": "ready-google-token" }));
    assert_eq!(row("Antigravity").await.state, SignInState::Done);
    assert!(keeps("account:Antigravity"));

    // One that lapses as it is made ready is told so.
    member.done("account.sign_in", json!({ "account": "Antigravity" }));
    let pasted = later(&hub, &who, "account.finish_sign_in", json!({ "account": "Antigravity", "pasted": "held-google-token" }));
    eventually("its project is looked for", || looked_for() == 2).await;
    clock.advance(row("Antigravity").await.lapses_at - pill_hub::Clock::now(clock.as_ref()) + 1);
    reaches("Antigravity", SignInState::Lapsed).await;
    slow.let_go.notify_one();
    let refused = pasted.await.unwrap().unwrap_err().to_string();
    assert!(refused.contains("has lapsed") && !refused.contains("called off"), "{refused}");

    // A token pasted for one that has ended already: refused, and nothing is
    // asked of Google for it.
    let late = json!({ "account": "Antigravity", "pasted": "late-google-token" });
    let refused = member.cmd("account.finish_sign_in", late.clone()).unwrap_err().to_string();
    assert!(refused.contains("has lapsed"), "{refused}");
    member.done("account.sign_in", json!({ "account": "Antigravity" }));
    member.done("account.cancel_sign_in", json!({ "account": "Antigravity" }));
    let refused = member.cmd("account.finish_sign_in", late).unwrap_err().to_string();
    assert!(refused.contains("has ended"), "{refused}");
    assert!(!slow.projects.lock().unwrap().iter().any(|head| head.contains("late")), "nothing asked of Google for it");

    // Two devices ask for a code at once, and the first's is slow to come:
    // refused by the provider, then given. The second's is the one shown,
    // kept and polled either way.
    member.done("account.add", json!({ "name": "Claude Max", "kind": "sign_in", "provider": "claude", "format": "", "address": "", "models": { "claude-x": "" } }));
    let device = json!({ "account": "Claude Max", "shape": "device_code" });
    for (asked, code) in [(1, "WXYZ-2"), (3, "WXYZ-4")] {
        let first = later(&hub, &who, "account.sign_in", device.clone());
        eventually("the first asks for a code", || *slow.devices.lock().unwrap() == asked).await;
        let second = member.done("account.sign_in", device.clone())["output"].clone();
        assert_eq!(second["code"].as_str(), Some(code), "{second}");
        let rev = row("Claude Max").await.rev;
        slow.let_go.notify_one();
        let first = first.await.unwrap().expect("answered")["output"].clone();
        assert!(first.get("code").is_none() && first.get("link").is_none(), "no code that nothing polls: {first}");
        let now = row("Claude Max").await;
        assert!(now.state == SignInState::Done || (now.state, now.rev) == (SignInState::Waiting, rev), "the second goes on: {now:?}");
    }
    reaches("Claude Max", SignInState::Done).await;
    assert!(keeps("account:Claude Max"));
    assert!(!slow.polls.lock().unwrap().iter().any(|poll| poll.contains("device-secret-3")), "the first's code is not polled");

    // A code turned down as the sign-in started since still asks for its own:
    // that one is given it, and waits.
    assert_eq!(member.done("account.sign_in", device.clone())["output"]["code"].as_str(), Some("WXYZ-5"));
    let again = later(&hub, &who, "account.sign_in", device);
    eventually("the new one asks for a code", || *slow.devices.lock().unwrap() == 6).await;
    let rev = row("Claude Max").await.rev;
    eventually("the old one's code is turned down, and its flow let go", || !keeps("signin:Claude Max")).await;
    // Its poller says so to the record next.
    tokio::time::sleep(Duration::from_millis(200)).await;
    slow.let_go.notify_one();
    let again = again.await.unwrap().expect("started")["output"].clone();
    assert_eq!(again["code"].as_str(), Some("WXYZ-6"), "{again}");
    let now = row("Claude Max").await;
    assert_eq!((now.state, now.rev), (SignInState::Waiting, rev), "{now:?}");
    assert!(keeps("signin:Claude Max"));
    hub.stop().await;
}
