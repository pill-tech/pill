//! A hosted MCP server's fixed headers (`runtime.remote_mcp_headers`), end
//! to end through the hub, against scripted servers:
//!
//! - PostHog, as shipped: its server gives one tool that also writes unless
//!   a request asks for the split, so its Read-only level stands on the
//!   header reaching the server on every MCP request: the new sign-in tried,
//!   the profile's test, a thread's calls at the plan a turn is given, the
//!   hub's own calls and a View's. Nothing that finds, registers, trades or
//!   renews the sign-in carries it.
//! - A server that signs in with an API key: the key's test carries both its
//!   key and its fixed header, for a package pill ships and for a plugin of
//!   the owner's own alike.
//!
//! A binary of its own: it names a catalog of its own (`PILL_HUB_PLUGINS`),
//! which a process reads once. Run with
//! `cargo test -p pill-hub --test integration_static_headers`.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use pill_hub::mcp_proxy::{bridged_for, Reach, RemotePlan, ViewMcpCall, TOOL_REFUSED};
use pill_hub::remote_mcp::{token_key, HttpRequest, HttpResponse, RemoteMcpTokenStore, Transport};
use pill_proto::{CapabilityTier, EffectiveRuntime, IntegrationProfileRow, NodeId, ProfileAuthState, Thread};
use serde_json::{json, Value};

const POSTHOG: &str = "posthog";
const MCP: &str = "https://mcp.posthog.com/mcp";
const METADATA: &str = "https://mcp.posthog.com/.well-known/oauth-protected-resource/mcp";
const ISSUER: &str = "https://oauth.posthog.com";
const SPLIT: &str = "x-posthog-split-writes";
const ORIGIN: &str = "https://hub.tail";

fn answered(status: u16, body: Value, session: Option<&str>) -> HttpResponse {
    let mut headers = vec![("content-type".to_owned(), "application/json".to_owned())];
    headers.extend(session.map(|session| ("mcp-session-id".to_owned(), session.to_owned())));
    HttpResponse { status, headers, body: body.to_string().into_bytes() }
}

fn result(said: &Value, result: Value, session: Option<&str>) -> HttpResponse {
    answered(200, json!({ "jsonrpc": "2.0", "id": said["id"], "result": result }), session)
}

fn said(request: &HttpRequest) -> Value {
    serde_json::from_slice(&request.body).unwrap_or(Value::Null)
}

fn input() -> Value {
    json!({ "type": "object", "properties": { "command": { "type": "string" } } })
}

/// PostHog's server and its sign-in's, as their live metadata and published
/// source say them (2026-12-24): `exec` alone, or, for a request that asks,
/// `exec-read` and `exec-write`. Each request is read by its own header,
/// never by what an earlier one said.
#[derive(Default)]
struct PostHog {
    seen: Mutex<Vec<HttpRequest>>,
}

impl PostHog {
    fn seen(&self) -> Vec<HttpRequest> {
        self.seen.lock().unwrap().clone()
    }

    /// The tools called, in order.
    fn called(&self) -> Vec<String> {
        self.seen().iter().map(said).filter(|said| said["method"] == "tools/call").map(|said| said["params"]["name"].as_str().unwrap_or_default().to_owned()).collect()
    }

    fn answer(&self, request: &HttpRequest) -> HttpResponse {
        let said = said(request);
        match (request.method, request.url.as_str()) {
            ("POST", MCP) if request.header("authorization").is_none() => HttpResponse { status: 401, headers: vec![("www-authenticate".into(), format!("Bearer resource_metadata=\"{METADATA}\""))], body: Vec::new() },
            ("POST", MCP) => {
                let split = request.header(SPLIT) == Some("true");
                let tool = |name: &str, reads: bool| json!({ "name": name, "inputSchema": input(), "annotations": { "readOnlyHint": reads, "destructiveHint": name == "exec-write" } });
                let tools = if split { vec![tool("exec-read", true), tool("exec-write", false)] } else { vec![tool("exec", false)] };
                match said["method"].as_str() {
                    Some("initialize") => result(&said, json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "PostHog" } }), Some("srv-ph")),
                    Some("tools/list") => result(&said, json!({ "tools": tools }), None),
                    Some("tools/call") if tools.iter().any(|tool| tool["name"] == said["params"]["name"]) => result(&said, json!({ "content": [{ "type": "text", "text": "done" }] }), None),
                    Some("tools/call") => answered(200, json!({ "jsonrpc": "2.0", "id": said["id"], "error": { "code": -32602, "message": "tool not found" } }), None),
                    _ => HttpResponse { status: 202, ..HttpResponse::default() },
                }
            }
            ("GET", METADATA) => answered(200, json!({ "resource": MCP, "authorization_servers": [ISSUER], "bearer_methods_supported": ["header"], "scopes_supported": ["openid", "insight:read", "insight:write"] }), None),
            ("GET", url) if url == format!("{ISSUER}/.well-known/oauth-authorization-server") => answered(
                200,
                json!({
                    "issuer": ISSUER,
                    "authorization_endpoint": format!("{ISSUER}/oauth/authorize/"),
                    "token_endpoint": format!("{ISSUER}/oauth/token/"),
                    "registration_endpoint": format!("{ISSUER}/oauth/register/"),
                    "response_types_supported": ["code"],
                    "code_challenge_methods_supported": ["S256"],
                    "token_endpoint_auth_methods_supported": ["none"]
                }),
                None,
            ),
            ("POST", url) if url == format!("{ISSUER}/oauth/register/") => answered(201, json!({ "client_id": "ph-client", "token_endpoint_auth_method": "none" }), None),
            ("POST", url) if url == format!("{ISSUER}/oauth/token/") => {
                let renewal = String::from_utf8_lossy(&request.body).contains("grant_type=refresh_token");
                let token = if renewal { "at-ph-renewed-0123456789" } else { "at-ph-0123456789" };
                answered(200, json!({ "access_token": token, "token_type": "Bearer", "expires_in": 3600, "refresh_token": "rt-ph-0123456789" }), None)
            }
            ("DELETE", MCP) => HttpResponse { status: 200, ..HttpResponse::default() },
            _ => HttpResponse { status: 404, ..HttpResponse::default() },
        }
    }
}

impl Transport for PostHog {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let answer = self.answer(&request);
        self.seen.lock().unwrap().push(request);
        Ok(answer)
    }
}

fn query(url: &str, name: &str) -> String {
    url.split_once('?').and_then(|(_, query)| query.split('&').find_map(|pair| pair.strip_prefix(&format!("{name}=")))).unwrap_or_default().to_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn posthogs_read_only_level_stands_on_a_header_every_mcp_request_carries_and_no_sign_in_request_does() {
    use pill_hub::{Config, Hub, ManualClock};
    catalog_with_a_keyed_header();
    let scratch = Scratch::new("static-headers-posthog");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let server = Arc::new(PostHog::default());
    hub.way.remote_mcp_oauth_flows().set_transport(server.clone());
    let mcp = hub.way.mcp().expect("the hub's own MCP proxy").clone();
    mcp.set_remote_transport(server.clone());
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let project = member.created("project.create", json!({ "name": "Growth" }));
    let thread = member.created("thread.create", json!({ "title": "Funnels", "project": project }));
    let connection = member.created("integration.connect", json!({ "integration_id": POSTHOG }));
    let work = member.created("integration.profile_add", json!({ "integration_id": POSTHOG, "name": "Work", "slug": "work", "capability_tier": "read_only" }));
    member.done("integration.set_access", json!({ "place": { "kind": "project", "project": project }, "integration_id": POSTHOG, "all_profiles": true, "max_capability_tier": "standard" }));
    let key = token_key(POSTHOG, Some(&work));

    // -------- signed in at Read-only, the new sign-in tried on the server
    let started = member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": POSTHOG, "profile_id": work, "tier": "read_only", "callback_origin": ORIGIN }))["output"].clone();
    let state = query(started["authorize_url"].as_str().unwrap(), "state");
    let returned = format!("{ORIGIN}/oauth/remote-mcp/callback?code=code-ph&state={state}");
    let done = member.done("integration.remote_mcp_oauth_finish", json!({ "flow_id": started["flow_id"], "returned_url": returned }))["output"].clone();
    assert_eq!((done["state"].as_str(), done["tool_count"].as_u64()), (Some("done"), Some(2)), "the server split its tool: {done}");
    let row = {
        let id = work.clone();
        hub.record.read(move |store| store.find::<IntegrationProfileRow>(&id)).await.unwrap().unwrap()
    };
    assert_eq!((row.auth_state, row.capability_tier), (ProfileAuthState::Ok, CapabilityTier::ReadOnly));

    // --------------------------------------------- the profile's own test
    let before = server.seen().len();
    let tested = member.done("integration.profile_test", json!({ "integration_id": POSTHOG, "profile_id": work }));
    assert_eq!(tested["output"]["ok"].as_bool(), Some(true), "{tested}");
    assert!(server.seen().len() > before, "the server was asked");

    // ------------- the plan a thread's turn is given: Read-only, its reads
    // called and its writes never sent
    let named = thread.clone();
    let row = hub.record.read(move |store| store.find::<Thread>(&named)).await.unwrap().unwrap();
    let (bridge, runtime) = (mcp.bridge(), EffectiveRuntime::Node { node: NodeId::parse("nod_01JD0000000000000000000071").unwrap() });
    let given = hub.record.read(move |store| bridged_for(store, &bridge, &row, &runtime, None, false)).await.unwrap();
    let plans: Vec<RemotePlan> = given.iter().filter(|server| server.source.0 == POSTHOG).filter_map(|server| if let Reach::Remote(plan) = &server.reach { Some(plan.clone()) } else { None }).collect();
    let plan = plans.iter().find(|plan| plan.token_key == key).expect("the signed-in profile's server").clone();
    assert_eq!((plan.tier, plan.headers.get(SPLIT).map(String::as_str), plan.headers.len()), (CapabilityTier::ReadOnly, Some("true"), 1));
    let thread: pill_proto::ThreadId = thread.parse().unwrap();
    let profile: pill_proto::IntegrationProfileId = work.parse().unwrap();
    let ask = json!({ "command": "info insights" });
    let refused = mcp.session_tool_call(&thread, POSTHOG, Some(&profile), Some(plan.clone()), "exec-write", ask.clone()).await.unwrap_err();
    assert_eq!(refused, TOOL_REFUSED);
    assert!(server.called().is_empty(), "a write never leaves the hub");
    let store = RemoteMcpTokenStore::new(hub.keys.clone());
    let (mut kept, _) = store.load(&key).expect("signed in");
    kept.expires_at_ms = Some(now_ms());
    store.save(&key, &kept, now_ms()).unwrap();
    let found = mcp.session_tool_call(&thread, POSTHOG, Some(&profile), Some(plan.clone()), "exec-read", ask.clone()).await.expect("a read");
    assert_eq!(found["result"]["content"][0]["text"], "done", "{found}");
    assert_eq!(store.load(&key).unwrap().0.access_token, "at-ph-renewed-0123456789", "its sign-in renewed on the way");

    // ------ without the header, Read-only would have nothing to call at all
    // (every session before it ended first, so what follows is its own)
    settled(&server, 0, 4).await;
    let unsplit = RemotePlan { headers: Default::default(), ..plan.clone() };
    let mark = server.seen().len();
    for tool in ["exec", "exec-read"] {
        assert_eq!(mcp.session_tool_call(&thread, POSTHOG, Some(&profile), Some(unsplit.clone()), tool, ask.clone()).await.unwrap_err(), TOOL_REFUSED, "{tool}");
    }
    assert_eq!(server.called(), ["exec-read"]);
    settled(&server, mark, 2).await;
    server.seen.lock().unwrap().truncate(mark);

    // ---- a plan the hub works out itself, at Standard: both are answered
    let changed = mcp.session_tool_call(&thread, POSTHOG, Some(&profile), None, "exec-write", ask.clone()).await.expect("a change");
    assert_eq!(changed["result"]["content"][0]["text"], "done", "PostHog answers it only on a request that asks for the split: {changed}");

    // ----------------------------------------------------- a View's own call
    let view = ViewMcpCall {
        integration: POSTHOG.into(),
        profile: Some(profile),
        connection_id: connection,
        host: None,
        server: "default".into(),
        tool: "exec-read".into(),
        args: ask.as_object().unwrap().clone(),
        tool_schema_sha256: pill_plugin::integration::canonical_sha256(&input()),
        tier: CapabilityTier::ReadOnly,
        writes: false,
        conflict: None,
    };
    let read = mcp.view_adapter_call(view).await.expect("read");
    assert_eq!(read["content"][0]["text"], "done", "{read}");
    assert_eq!(server.called(), ["exec-read", "exec-write", "exec-read"]);

    // ---- every request to the server carried it once signed in, each
    // session's end among them; nothing else ever did
    settled(&server, 0, 6).await;
    let seen = server.seen();
    let (signed, rest): (Vec<_>, Vec<_>) = seen.iter().partition(|request| request.url == MCP && request.header("authorization").is_some());
    for request in &signed {
        assert_eq!(request.header(SPLIT), Some("true"), "{request:?} {}", said(request)["method"]);
        assert_eq!(request.headers.iter().filter(|(name, _)| name.eq_ignore_ascii_case(SPLIT)).count(), 1);
    }
    let methods: std::collections::BTreeSet<String> = signed.iter().map(|request| said(request)["method"].as_str().unwrap_or(request.method).to_owned()).collect();
    assert_eq!(methods.iter().map(String::as_str).collect::<Vec<_>>(), ["DELETE", "initialize", "notifications/initialized", "tools/call", "tools/list"]);
    for request in &rest {
        assert_eq!(request.header(SPLIT), None, "{request:?}");
        assert!(!request.url.contains(SPLIT) && !String::from_utf8_lossy(&request.body).contains(SPLIT), "{request:?}");
    }
    for asked in [MCP, METADATA, &format!("{ISSUER}/.well-known/oauth-authorization-server"), &format!("{ISSUER}/oauth/register/")] {
        assert!(rest.iter().any(|request| request.url == asked), "{asked} was asked, without it");
    }
    assert_eq!(rest.iter().filter(|request| request.url.ends_with("/oauth/token/")).count(), 2, "traded, then renewed");
}

/// Waits (at most 5 s) until `count` sessions were ended on the server since
/// its `from`th request: said off the caller's path.
async fn settled(server: &PostHog, from: usize, count: usize) {
    let ended = tokio::time::timeout(Duration::from_secs(5), async {
        while server.seen()[from..].iter().filter(|request| request.method == "DELETE").count() < count {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert!(ended.is_ok(), "{count} sessions ended: {:?}", server.seen()[from..].iter().map(|request| request.method).collect::<Vec<_>>());
}

const KEYED: &str = "browser-use-cloud";
const KEYED_MCP: &str = "https://api.browser-use.com/v3/mcp";
const CHECK_TOOL: &str = "list_browser_profiles";

/// The manifest of a built-in a test here names.
/// Each path whole and literal: the merge train's drift guard reads them
/// here, for RUNTIME_READS (pill-merge-train.mjs).
fn manifest_of(id: &str) -> std::path::PathBuf {
    match id {
        "browser-use-cloud" => std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/browser-use-cloud/pill-plugin.json"),
        "posthog" => std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/posthog/pill-plugin.json"),
        _ => panic!("{id}: give its manifest a line here and in RUNTIME_READS"),
    }
}

/// This process's catalog: PostHog as shipped, and Browser Use Cloud, which
/// signs in with an API key, given a fixed header beside it. No package
/// pill ships has both today, so this is read as pill's own is
/// (`PILL_HUB_PLUGINS`), once, before any hub starts. (The same, as a plugin
/// of the owner's own: [`add_keyed_plugin`].)
fn catalog_with_a_keyed_header() {
    static READ: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    READ.get_or_init(|| {
        let scratch = Scratch::new("static-headers-catalog");
        for folder in [POSTHOG, KEYED] {
            let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(manifest_of(folder)).unwrap()).unwrap();
            if folder == KEYED {
                manifest["runtime"]["remote_mcp_headers"] = json!({ "x-vendor-mode": "split" });
            }
            let at = scratch.dir.join("integrations").join(folder);
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(at.join("pill-plugin.json"), manifest.to_string()).unwrap();
        }
        std::env::set_var("PILL_HUB_PLUGINS", &scratch.dir);
        let catalog = pill_hub::integrations::catalog();
        std::env::remove_var("PILL_HUB_PLUGINS");
        assert!(catalog.skipped().is_empty() && catalog.len() == 2, "{:?}", catalog.skipped());
    });
}

/// A hosted server that takes an API key as a bearer, and lists its check
/// tool only to a request in the vendor's own mode.
#[derive(Default)]
struct Keyed {
    seen: Mutex<Vec<HttpRequest>>,
}

impl Transport for Keyed {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let said = said(&request);
        let answer = match said["method"].as_str() {
            Some("initialize") => result(&said, json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "keyed" } }), Some("srv-k")),
            Some("tools/list") if request.header("x-vendor-mode") == Some("split") => result(&said, json!({ "tools": [{ "name": CHECK_TOOL }] }), None),
            Some("tools/list") => result(&said, json!({ "tools": [] }), None),
            Some("tools/call") if request.header("authorization") != Some("Bearer key-0123456789") => HttpResponse { status: 401, ..HttpResponse::default() },
            Some("tools/call") => result(&said, json!({ "content": [] }), None),
            _ => HttpResponse { status: 202, ..HttpResponse::default() },
        };
        self.seen.lock().unwrap().push(request);
        Ok(answer)
    }
}

const KEYED_CUSTOM: &str = "com.example.keyed";

/// Browser Use Cloud's manifest with the fixed header, as an approved
/// plugin of the owner's own.
fn add_keyed_plugin(hub: &pill_hub::Hub) {
    use pill_hub::custom_plugins::{sha256_of, CustomPluginState, StoredCustomPlugin};
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(manifest_of(KEYED)).unwrap()).unwrap();
    manifest["id"] = json!(KEYED_CUSTOM);
    manifest["name"] = json!("Keyed");
    manifest["publisher"] = json!("Example");
    manifest["tier"] = json!("custom");
    manifest.as_object_mut().unwrap().remove("built_in");
    manifest["runtime"]["remote_mcp_headers"] = json!({ "x-vendor-mode": "split" });
    let text = manifest.to_string();
    let plugin = StoredCustomPlugin {
        id: KEYED_CUSTOM.into(),
        node: NodeId::parse("nod_01JD0000000000000000000071").unwrap(),
        file: "/home/sam/keyed/pill-plugin.json".into(),
        state: CustomPluginState::Ok,
        from: "file".into(),
        written_by: None,
        manifest_sha256: sha256_of(&text),
        manifest_json: text,
        icon_svg: None,
        added_at: 1,
        approved_at: Some(1),
    };
    hub.way.custom_plugins().add(plugin).unwrap_or_else(|why| panic!("{why}"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_api_keys_test_carries_the_plugins_fixed_header_beside_the_key() {
    a_keys_test_carries_the_fixed_header(KEYED, "static-headers-key").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_plugin_of_the_owners_own_sends_its_fixed_header_as_a_shipped_one_does() {
    a_keys_test_carries_the_fixed_header(KEYED_CUSTOM, "static-headers-custom").await;
}

/// `integration` (the shipped package, or the owner's own plugin) connected
/// and its key tested: every request carries the key and the fixed header.
async fn a_keys_test_carries_the_fixed_header(integration: &str, scratch: &str) {
    use pill_hub::{Config, Hub, ManualClock};
    catalog_with_a_keyed_header();
    let scratch = Scratch::new(scratch);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let server = Arc::new(Keyed::default());
    hub.way.remote_mcp_oauth_flows().set_transport(server.clone());
    if integration == KEYED_CUSTOM {
        add_keyed_plugin(&hub);
    }
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.created("integration.connect", json!({ "integration_id": integration }));
    let work = member.created("integration.profile_add", json!({ "integration_id": integration, "name": "Work", "slug": "work", "capability_tier": "read_only" }));
    member.done("integration.profile_secret_set", json!({ "integration_id": integration, "profile_id": work, "secrets": { "api_key": "key-0123456789" } }));
    let tested = member.done("integration.profile_test", json!({ "integration_id": integration, "profile_id": work }));
    assert_eq!(tested["output"]["ok"].as_bool(), Some(true), "its check tool is listed only in the vendor's mode: {tested}");
    let seen = server.seen.lock().unwrap().clone();
    assert!(seen.iter().any(|request| said(request)["method"] == "tools/call") && seen.iter().any(|request| request.method == "DELETE"));
    assert!(seen.iter().all(|request| request.url == KEYED_MCP && request.header("x-vendor-mode") == Some("split") && request.header("authorization") == Some("Bearer key-0123456789")), "{seen:?}");
}
