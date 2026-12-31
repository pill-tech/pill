//! IC-3: a hosted MCP server signed in with an API key (Browser Use
//! Cloud's), set up by the owner end to end against the hub itself and a
//! scripted server, with a paired machine on its line the whole time.
//!
//! - The key is kept in the hub's own key store under the profile's sign-in
//!   (`remote_mcp:`), told present by name, and never sent to a machine: not
//!   one integration order reaches the machine the connection names.
//! - Its test calls the server with it (`initialize`, `tools/list`, one
//!   read-only check). Passed, the profile is signed in. Refused outright
//!   (`401`), the key is let go at once and the profile is signed out, so no
//!   thread is offered it, unless a newer key was kept meanwhile: that one
//!   and its profile stay as they were. A `403`, a check failing in its own
//!   words or the server out of reach say nothing sure of the key: it is
//!   kept and the profile is never signed out.
//! - Cleared, the key is gone.
//! - A server listing more tools than fit in any other answer passes too.
//!
//! Run with `cargo test -p pill-hub --test plugins remote_mcp_api_key::`.

use crate::common;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use pill_hub::remote_mcp::{token_key, HttpRequest, HttpResponse, RemoteMcpTokenStore, Transport};
use pill_proto::integrations_exec::{INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE};
use pill_proto::wire::HubFrame;
use pill_proto::{IntegrationProfileRow, NodeId, ProfileAuthState};
use serde_json::{json, Value};

const MCP: &str = "https://api.browser-use.com/v3/mcp";
const GOOD: &str = "bu_good-key-0123456789";
const BAD: &str = "bu_bad-key-9876543210";
/// Browser Use's seven tools, as its live list names them.
const TOOLS: [&str; 7] = ["run_session", "send_task", "get_session", "get_session_messages", "stop_session", "list_sessions", "list_browser_profiles"];

/// Browser Use's server as the audit found it: it opens a session and lists
/// its tools for anyone, and takes a key only on a call (`401` without the
/// one it knows). `down`: every request answered `503`. `call`: how a call
/// with the key it knows is answered. `on_refusal`: run once as it refuses
/// a key, before it answers (another key kept meanwhile). `wordy`: how long
/// each tool it lists describes itself.
#[derive(Default)]
struct Server {
    seen: Mutex<Vec<HttpRequest>>,
    down: AtomicBool,
    wordy: AtomicUsize,
    call: Mutex<Call>,
    on_refusal: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

/// How the server answers a call with the key it knows.
#[derive(Clone, Copy, Debug, Default)]
enum Call {
    #[default]
    Takes,
    /// `403`: a firewall, the account's plan or its billing.
    Forbidden,
    /// A tool result with `isError`.
    IsError,
    /// A JSON-RPC error.
    RpcError,
    /// `404`: its session gone mid-probe.
    SessionGone,
}

impl Server {
    fn answer(&self, request: &HttpRequest) -> HttpResponse {
        if self.down.load(Ordering::SeqCst) {
            return HttpResponse { status: 503, ..HttpResponse::default() };
        }
        if request.method == "DELETE" {
            return HttpResponse { status: 200, ..HttpResponse::default() };
        }
        let message: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
        let id = message.get("id").cloned().unwrap_or(Value::Null);
        let result = match message["method"].as_str() {
            Some("initialize") => json!({ "protocolVersion": "2024-11-05", "capabilities": { "tools": {} }, "serverInfo": { "name": "browser-use-v3-agent", "version": "3.0.0" } }),
            Some("tools/list") => {
                let tools: Vec<Value> = TOOLS.iter().map(|name| json!({ "name": name, "description": "x".repeat(self.wordy.load(Ordering::SeqCst)), "inputSchema": { "type": "object" } })).collect();
                json!({ "tools": tools })
            }
            Some("tools/call") if request.header("authorization") != Some(&format!("Bearer {GOOD}")) => {
                if let Some(meanwhile) = self.on_refusal.lock().unwrap().take() {
                    meanwhile();
                }
                return HttpResponse { status: 401, ..HttpResponse::default() };
            }
            Some("tools/call") => match *self.call.lock().unwrap() {
                Call::Takes => json!({ "content": [{ "type": "text", "text": "[]" }] }),
                Call::Forbidden => return HttpResponse { status: 403, ..HttpResponse::default() },
                Call::SessionGone => return HttpResponse { status: 404, ..HttpResponse::default() },
                Call::IsError => json!({ "content": [{ "type": "text", "text": "upstream timeout" }], "isError": true }),
                Call::RpcError => {
                    let body = json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32603, "message": "internal error" } }).to_string().into_bytes();
                    return HttpResponse { status: 200, headers: vec![("content-type".into(), "application/json".into())], body };
                }
            },
            _ => return HttpResponse { status: 202, ..HttpResponse::default() },
        };
        let body = json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string().into_bytes();
        HttpResponse { status: 200, headers: vec![("content-type".into(), "application/json".into())], body }
    }

    fn calls(&self) -> Vec<String> {
        self.seen.lock().unwrap().iter().filter_map(|request| serde_json::from_slice::<Value>(&request.body).ok()?["params"]["name"].as_str().map(str::to_owned)).collect()
    }
}

impl Transport for Server {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        assert_eq!(request.url, MCP, "the profile's own server alone");
        let answer = self.answer(&request);
        self.seen.lock().unwrap().push(request);
        Ok(answer)
    }
}

fn kept(hub: &pill_hub::Hub, key: &str) -> Option<String> {
    RemoteMcpTokenStore::new(hub.keys.clone()).load(key).map(|(tokens, _)| tokens.access_token)
}

async fn profile(hub: &pill_hub::Hub, id: &str) -> IntegrationProfileRow {
    let id = id.to_owned();
    hub.record.read(move |store| store.find::<IntegrationProfileRow>(&id)).await.unwrap().expect("the profile")
}

/// No integration order reaches the machine within a moment.
async fn no_order(node: &mut StandIn, after: &str) {
    let order = tokio::time::timeout(Duration::from_millis(700), node.until("an integration order", |frame| matches!(frame, HubFrame::Integration(_)).then_some(()))).await;
    assert!(order.is_err(), "the machine was sent an integration order after {after}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hosted_servers_api_key_is_kept_and_tested_by_the_hub_and_never_sent_to_a_machine() {
    use pill_hub::{Config, Hub, ManualClock};
    let scratch = Scratch::new("remote-mcp-api-key");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let server = Arc::new(Server::default());
    hub.way.remote_mcp_oauth_flows().set_transport(server.clone());
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));

    // A paired machine on its line, named by the connection.
    let node_id = NodeId::parse("nod_01JD0000000000000000000071").unwrap();
    let node_key = "the-key-of-the-studio";
    member.done("node.pair", json!({ "id": node_id, "name": "Studio server", "public_key": pill_hub::keys::digest(node_key) }));
    let mut node = match StandIn::hello_full(&format!("ws://{}", hub.node_address()), node_id.as_str(), node_key, None, false, &[INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_RUNTIME_V3_FEATURE]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    member.done("integration.connect", json!({ "integration_id": "browser-use-cloud", "default_node": node_id }));
    let work = member.created("integration.profile_add", json!({ "integration_id": "browser-use-cloud", "name": "Work", "slug": "work", "capability_tier": "read_only" }));
    let key = token_key("browser-use-cloud", Some(&work));
    let status = |member: &mut Client| member.get("read", json!({ "name": "integration.profile_secrets_status", "args": { "integration_id": "browser-use-cloud", "profile_id": "work" } }));

    // ------------------------------------------------ kept by the hub alone
    let refused = member.cmd("integration.profile_secret_set", json!({ "integration_id": "browser-use-cloud", "profile_id": work, "secrets": { "org": "x" } })).unwrap_err();
    assert!(refused.to_string().contains("not a secret"), "{refused}");
    let refused = member.cmd("integration.profile_secret_set", json!({ "integration_id": "browser-use-cloud", "profile_id": work, "secrets": { "api_key": "bu_x\r\nX-Evil: 1" } })).unwrap_err();
    assert!(refused.to_string().contains("line break") && !refused.to_string().contains("X-Evil"), "{refused}");
    assert_eq!(status(&mut member), json!({ "keys": { "api_key": false } }));
    let saved = member.done("integration.profile_secret_set", json!({ "integration_id": "browser-use-cloud", "profile_id": work, "secrets": { "api_key": GOOD } }));
    assert_eq!(saved["output"], json!({ "kind": "integration_secrets_saved", "ok": true, "saved_keys": ["api_key"] }));
    assert!(!saved.to_string().contains(GOOD));
    assert_eq!(kept(&hub, &key).as_deref(), Some(GOOD), "in the hub's key store, under the profile's sign-in");
    assert_eq!(status(&mut member), json!({ "keys": { "api_key": true } }));
    no_order(&mut node, "the key was kept and told present").await;

    // ------------------------------------------- tested by the hub: passed
    let tested = member.done("integration.profile_test", json!({ "integration_id": "browser-use-cloud", "profile_id": work }));
    assert_eq!((tested["output"]["ok"].as_bool(), tested["output"]["summary"].as_str()), (Some(true), Some("Browser Use Cloud took the key and listed 7 tools")), "{tested}");
    assert_eq!(server.calls(), vec!["list_browser_profiles".to_owned()], "proved by its one read-only check");
    assert_eq!(profile(&hub, &work).await.auth_state, ProfileAuthState::Ok);
    no_order(&mut node, "the test").await;

    // -------------- out of reach: the key and the profile stay as they were
    server.down.store(true, Ordering::SeqCst);
    let tested = member.done("integration.profile_test", json!({ "integration_id": "browser-use-cloud", "profile_id": work }));
    let error = tested["output"]["error"].as_str().unwrap_or_default().to_owned();
    assert!(tested["output"]["ok"] == false && error.contains("could not be reached") && error.contains("The key is kept"), "{tested}");
    assert_eq!(kept(&hub, &key).as_deref(), Some(GOOD), "an outage never lets a good key go");
    assert_eq!(profile(&hub, &work).await.auth_state, ProfileAuthState::Ok, "nor signs it out");
    server.down.store(false, Ordering::SeqCst);

    // ------- a 403, or a check failing in its own words: nothing sure of
    // the key, so it is kept and the profile never signed out (M-a)
    for (call, said) in [(Call::Forbidden, "answered 403"), (Call::IsError, "did not pass its check"), (Call::RpcError, "did not pass its check"), (Call::SessionGone, "did not pass its check")] {
        *server.call.lock().unwrap() = call;
        let tested = member.done("integration.profile_test", json!({ "integration_id": "browser-use-cloud", "profile_id": work }));
        let error = tested["output"]["error"].as_str().unwrap_or_default().to_owned();
        assert!(tested["output"]["ok"] == false && error.contains(said) && error.contains("The key is kept"), "{call:?}: {tested}");
        assert!(!tested.to_string().contains(GOOD));
        assert_eq!(kept(&hub, &key).as_deref(), Some(GOOD), "{call:?} never lets the key go");
        assert_eq!(status(&mut member), json!({ "keys": { "api_key": true } }));
        let row = profile(&hub, &work).await;
        assert!(row.auth_state != ProfileAuthState::Expired, "{call:?} never signs the profile out: {row:?}");
    }
    *server.call.lock().unwrap() = Call::Takes;
    let tested = member.done("integration.profile_test", json!({ "integration_id": "browser-use-cloud", "profile_id": work }));
    assert_eq!(tested["output"]["ok"].as_bool(), Some(true), "{tested}");
    assert_eq!(profile(&hub, &work).await.auth_state, ProfileAuthState::Ok, "signed in again, with the key it kept");

    // --- a stale refusal of key A, with key B kept meanwhile: B, its
    // sessions and its profile stay as they were (M-b)
    member.done("integration.profile_secret_set", json!({ "integration_id": "browser-use-cloud", "profile_id": work, "secrets": { "api_key": BAD } }));
    let (keys, named) = (hub.keys.clone(), key.clone());
    *server.on_refusal.lock().unwrap() = Some(Box::new(move || {
        let newer = pill_hub::remote_mcp_key::kept_key(GOOD, MCP).unwrap();
        RemoteMcpTokenStore::new(keys).save(&named, &newer, now_ms()).unwrap();
    }));
    let tested = member.done("integration.profile_test", json!({ "integration_id": "browser-use-cloud", "profile_id": work }));
    let error = tested["output"]["error"].as_str().unwrap_or_default().to_owned();
    assert!(tested["output"]["ok"] == false && error.contains("a new one was kept meanwhile"), "{tested}");
    assert!(server.on_refusal.lock().unwrap().is_none(), "key B was kept while key A was tested");
    assert_eq!(kept(&hub, &key).as_deref(), Some(GOOD), "key B is never let go for key A's refusal");
    let row = profile(&hub, &work).await;
    assert_eq!(row.auth_state, ProfileAuthState::Ok, "nor its profile signed out: {row:?}");
    let tested = member.done("integration.profile_test", json!({ "integration_id": "browser-use-cloud", "profile_id": work }));
    assert_eq!(tested["output"]["ok"].as_bool(), Some(true), "key B still signs in: {tested}");

    // ---------------------- refused: let go at once, the profile signed out
    member.done("integration.profile_secret_set", json!({ "integration_id": "browser-use-cloud", "profile_id": work, "secrets": { "BROWSER_USE_API_KEY": BAD } }));
    assert_eq!(kept(&hub, &key).as_deref(), Some(BAD), "by its variable's name too");
    let tested = member.done("integration.profile_test", json!({ "integration_id": "browser-use-cloud", "profile_id": work }));
    assert_eq!((tested["output"]["ok"].as_bool(), tested["output"]["error"].as_str()), (Some(false), Some("Browser Use Cloud refused this API key. Check it was copied whole, or make a new one.")), "{tested}");
    assert!(!tested.to_string().contains(BAD));
    assert_eq!(kept(&hub, &key), None, "a refused key is never kept");
    assert_eq!(status(&mut member), json!({ "keys": { "api_key": false } }));
    let row = profile(&hub, &work).await;
    assert_eq!(row.auth_state, ProfileAuthState::Expired, "{row:?}");
    let tested = member.done("integration.profile_test", json!({ "integration_id": "browser-use-cloud", "profile_id": work }));
    assert!(tested["output"]["error"].as_str().unwrap_or_default().contains("No API key is kept"), "{tested}");

    // ------------------------------------------------------------- cleared
    member.done("integration.profile_secret_set", json!({ "integration_id": "browser-use-cloud", "profile_id": work, "secrets": { "api_key": GOOD } }));
    let cleared = member.done("integration.profile_secret_clear", json!({ "integration_id": "browser-use-cloud", "profile_id": work }));
    assert_eq!(cleared["output"], json!({ "kind": "integration_secrets_cleared", "ok": true, "cleared_keys": ["api_key"] }));
    assert_eq!(kept(&hub, &key), None);

    no_order(&mut node, "every setup step").await;

    // ------------------------------------------ let go with its profile
    // (its removal wipes the profile's folder on the connection's machine, as
    // any profile's: the only order it is ever sent, and no key in it).
    member.done("integration.profile_secret_set", json!({ "integration_id": "browser-use-cloud", "profile_id": work, "secrets": { "api_key": GOOD } }));
    member.done("integration.profile_remove", json!({ "profile": work }));
    assert_eq!(kept(&hub, &key), None, "let go with its profile");
    let refused = member.cmd("integration.profile_secret_set", json!({ "integration_id": "browser-use-cloud", "profile_id": work, "secrets": { "api_key": GOOD } })).unwrap_err();
    assert!(refused.to_string().contains("that profile was removed, so there is no profile to use: ask again"), "{refused}");
    assert!(!refused.to_string().contains(&work), "its id is never said: {refused}");
    assert!(server.seen.lock().unwrap().iter().all(|request| request.header("x-browser-use-api-key").is_none()), "in its one header alone");
}

/// A key's test passes against a server whose list of tools runs past what
/// a sign-in's own answers are held to (`RESPONSE_MOST`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_key_is_tested_against_a_server_with_a_long_list_of_tools() {
    use pill_hub::{Config, Hub, ManualClock};
    let scratch = Scratch::new("remote-mcp-api-key-long");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let server = Arc::new(Server::default());
    server.wordy.store(48 * 1024, Ordering::SeqCst);
    const { assert!(TOOLS.len() * 48 * 1024 > pill_hub::remote_mcp::RESPONSE_MOST) };
    hub.way.remote_mcp_oauth_flows().set_transport(server.clone());
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.done("integration.connect", json!({ "integration_id": "browser-use-cloud" }));
    let work = member.created("integration.profile_add", json!({ "integration_id": "browser-use-cloud", "name": "Work", "slug": "work", "capability_tier": "read_only" }));
    member.done("integration.profile_secret_set", json!({ "integration_id": "browser-use-cloud", "profile_id": work, "secrets": { "api_key": GOOD } }));
    let tested = member.done("integration.profile_test", json!({ "integration_id": "browser-use-cloud", "profile_id": work }));
    assert_eq!((tested["output"]["ok"].as_bool(), tested["output"]["summary"].as_str()), (Some(true), Some("Browser Use Cloud took the key and listed 7 tools")), "{tested}");
    assert_eq!(server.calls(), vec!["list_browser_profiles".to_owned()], "proved by its one read-only check");
    assert_eq!(kept(&hub, &token_key("browser-use-cloud", Some(&work))).as_deref(), Some(GOOD));
    assert_eq!(profile(&hub, &work).await.auth_state, ProfileAuthState::Ok);
}
