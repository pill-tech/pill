//! Bridge 2: a hosted MCP server's sign-in run by the hub itself, end to end
//! against a scripted vendor (discovery, RFC 7591 registration to the hub's
//! own `https://` callback, the code traded, the server called once with the
//! new token), and its sign-in let go with its profile, its connection or a
//! narrower level.
//!
//! - The browser's return only stages: nothing is traded until the owner's
//!   own poll, and a second return of the same `state` is refused.
//! - A sign-in the server will not take is never kept, and the one kept
//!   before stays.
//! - A pasted return finishes as the callback's does; a flow called off is
//!   gone.
//! - A sign-in at a higher level raises the profile's; lowering the level
//!   lets the sign-in go and tells the profile to sign in again.
//! - A profile lowered while its sign-in is under way is never raised back,
//!   nor the broader sign-in kept.
//! - Removing the profile, or disconnecting, lets its sign-ins go.
//! - A profile kept from an integration's earlier CLI, with a value its
//!   hosted server no longer asks for, is checked and signs in again; that
//!   value given now is still refused. Its machine is told to wipe what the
//!   CLI kept there once it is signed in, and never by a sign-in that failed
//!   or was called off.
//! - A server listing more tools than fit in any other answer (Linear's) is
//!   signed in to all the same.
//! - A Client ID Metadata Document sign-in is held to the redirects its
//!   document lists: refused before any flow is kept where it lists none
//!   usable, moved to the pasted loopback address where the hub's callback
//!   is not listed, and traded as the document's public client.
//! - Dropbox, as shipped: registered and pasted at its pinned loopback
//!   `/callback`, its browser address asking once for a sign-in that renews
//!   itself (`extra_params`); a Read-only grant past what was asked, or
//!   that Dropbox says nothing of, refused; and, signed in, only the tools
//!   Dropbox marks read-only called, before and after a renewal.
//! - A sign-in at one company's subdomain (BambooHR) stays on it: metadata
//!   naming another company's stops it, and after the subdomain is changed
//!   neither its tokens nor its client secret reach the new address, the
//!   profile reads signed out at once, and a sign-in under way for the old
//!   address is refused.

use crate::common;

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::*;
use pill_hub::integrations::{remote_mcp_auth, Catalog};
use pill_hub::mcp_proxy::RemotePlan;
use pill_hub::remote_mcp::{token_key, HttpRequest, HttpResponse, RemoteMcpTokenStore, Transport};
use pill_proto::integrations_exec::{IntegrationAnswer, IntegrationOp, IntegrationOrder, IntegrationResult, INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE};
use pill_proto::wire::{HubFrame, NodeFrame};
use pill_proto::{IntegrationProfileRow, NodeId, ProfileAuthState};
use serde_json::{json, Value};

const MCP: &str = "https://mcp.betterstack.com";
const ISSUER: &str = "https://auth.betterstack.example";
const ORIGIN: &str = "https://hub.tail";
const CALLBACK: &str = "https://hub.tail/oauth/remote-mcp/callback";

/// A vendor answering by address: its MCP server (a `401` with a challenge
/// to an unsigned call, a session to a signed one), its metadata, its
/// registration and its token endpoint. What it was sent is kept.
#[derive(Default)]
struct Vendor {
    seen: Mutex<Vec<HttpRequest>>,
    /// The MCP server refuses every token.
    refuse: AtomicBool,
    /// The token endpoint takes a while to answer.
    slow: AtomicBool,
    minted: AtomicU32,
    /// How long the first tool it lists describes itself.
    wordy: AtomicUsize,
    /// The scopes the server's challenge asks for (none: says none).
    scope: Mutex<Option<String>>,
    /// Each client registered, with the scopes it was registered for.
    clients: Mutex<Vec<(String, Vec<String>)>>,
    /// Clients the server has purged: refused at its authorize and token
    /// endpoints.
    purged: Mutex<Vec<String>>,
}

impl Vendor {
    fn seen(&self) -> Vec<HttpRequest> {
        self.seen.lock().unwrap().clone()
    }

    fn json(status: u16, body: Value, headers: &[(&str, &str)]) -> HttpResponse {
        let mut all: Vec<(String, String)> = vec![("content-type".into(), "application/json".into())];
        all.extend(headers.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())));
        HttpResponse { status, headers: all, body: body.to_string().into_bytes() }
    }

    fn answer(&self, request: &HttpRequest) -> HttpResponse {
        let token = format!("{ISSUER}/token");
        match (request.method, request.url.as_str()) {
            ("POST", url) if url == MCP => {
                let bearer = request.header("authorization");
                if bearer.is_none() {
                    let scope = self.scope.lock().unwrap().clone().map(|scope| format!(", scope=\"{scope}\"")).unwrap_or_default();
                    return HttpResponse {
                        status: 401,
                        headers: vec![("www-authenticate".into(), format!("Bearer resource_metadata=\"{MCP}/.well-known/oauth-protected-resource\"{scope}"))],
                        body: Vec::new(),
                    };
                }
                if self.refuse.load(Ordering::SeqCst) {
                    return HttpResponse { status: 401, ..HttpResponse::default() };
                }
                let said: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
                match said["method"].as_str() {
                    Some("initialize") => Vendor::json(200, json!({ "jsonrpc": "2.0", "id": said["id"], "result": { "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "bs" } } }), &[("mcp-session-id", "srv-1")]),
                    Some("tools/list") => Vendor::json(200, json!({ "jsonrpc": "2.0", "id": said["id"], "result": { "tools": [{ "name": "search", "description": "x".repeat(self.wordy.load(Ordering::SeqCst)) }, { "name": "query" }] } }), &[]),
                    _ => HttpResponse { status: 202, ..HttpResponse::default() },
                }
            }
            ("GET", url) if url == format!("{MCP}/.well-known/oauth-protected-resource") => Vendor::json(200, json!({ "resource": MCP, "authorization_servers": [ISSUER] }), &[]),
            ("GET", url) if url == format!("{ISSUER}/.well-known/oauth-authorization-server") => Vendor::json(
                200,
                json!({
                    "issuer": ISSUER,
                    "authorization_endpoint": format!("{ISSUER}/authorize"),
                    "token_endpoint": token,
                    "registration_endpoint": format!("{ISSUER}/register"),
                    "code_challenge_methods_supported": ["S256"],
                    "response_types_supported": ["code"]
                }),
                &[],
            ),
            ("POST", url) if url == format!("{ISSUER}/register") => {
                let said: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
                let scopes: Vec<String> = said["scope"].as_str().unwrap_or_default().split_whitespace().map(str::to_owned).collect();
                let mut clients = self.clients.lock().unwrap();
                let id = format!("dcr-client-{}", clients.len() + 1);
                clients.push((id.clone(), scopes));
                Vendor::json(201, json!({ "client_id": id, "token_endpoint_auth_method": "none" }), &[])
            }
            ("POST", url) if url == token && { let body = String::from_utf8_lossy(&request.body).into_owned(); self.purged.lock().unwrap().iter().any(|id| body.contains(&format!("client_id={id}&")) || body.ends_with(&format!("client_id={id}"))) } => {
                Vendor::json(401, json!({ "error": "invalid_client" }), &[])
            }
            ("POST", url) if url == token => {
                let n = self.minted.fetch_add(1, Ordering::SeqCst) + 1;
                Vendor::json(200, json!({ "access_token": format!("at-{n}-0123456789"), "token_type": "Bearer", "expires_in": 3600, "refresh_token": format!("rt-{n}-0123456789") }), &[])
            }
            ("DELETE", _) => HttpResponse { status: 200, ..HttpResponse::default() },
            _ => HttpResponse { status: 404, ..HttpResponse::default() },
        }
    }
}

impl Vendor {
    /// The vendor's authorize endpoint as a browser meets it: the address it
    /// sends the browser back to, with a code where the client is one it
    /// registered (not purged) for every scope asked, else an error.
    fn authorize(&self, url: &str) -> String {
        let (client, state, redirect, scope) = (param(url, "client_id"), param(url, "state"), param(url, "redirect_uri"), param(url, "scope").replace("%20", " ").replace('+', " "));
        let asked: Vec<&str> = scope.split_whitespace().collect();
        let error = if self.purged.lock().unwrap().contains(&client) {
            Some("invalid_client")
        } else {
            match self.clients.lock().unwrap().iter().find(|(id, _)| *id == client) {
                None => Some("invalid_client"),
                Some((_, registered)) if !asked.iter().all(|scope| registered.iter().any(|r| r == scope)) => Some("invalid_scope"),
                Some(_) => None,
            }
        };
        match error {
            Some(error) => format!("{redirect}?error={error}&state={state}"),
            None => format!("{redirect}?code=code-authorized-{}&state={state}", self.clients.lock().unwrap().len()),
        }
    }

    fn registrations(&self) -> usize {
        self.clients.lock().unwrap().len()
    }
}

impl Transport for Vendor {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        if self.slow.load(Ordering::SeqCst) && request.url.ends_with("/token") {
            tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
        }
        let answer = self.answer(&request);
        self.seen.lock().unwrap().push(request);
        Ok(answer)
    }
}

/// A query parameter of an address, percent-decoded as the tests need.
fn param(url: &str, name: &str) -> String {
    let query = url.split_once('?').map(|(_, q)| q).unwrap_or_default();
    query
        .split('&')
        .find_map(|pair| pair.split_once('=').filter(|(k, _)| *k == name).map(|(_, v)| v.replace("%3A", ":").replace("%2F", "/").replace("%2B", "+").replace("%3D", "=")))
        .unwrap_or_default()
}

async fn profile(hub: &pill_hub::Hub, id: &str) -> Option<IntegrationProfileRow> {
    let id = id.to_owned();
    hub.record.read(move |store| store.find::<IntegrationProfileRow>(&id)).await.unwrap()
}

fn kept(hub: &pill_hub::Hub, key: &str) -> Option<String> {
    RemoteMcpTokenStore::new(hub.keys.clone()).load(key).map(|(tokens, _)| tokens.access_token)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hub_signs_a_hosted_server_in_and_lets_the_sign_in_go_with_its_profile() {
    use pill_hub::{Config, Hub, ManualClock};
    let scratch = Scratch::new("bridge2-remote-oauth");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let vendor = Arc::new(Vendor::default());
    let flows = hub.way.remote_mcp_oauth_flows().clone();
    flows.set_transport(vendor.clone());
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let connection = member.created("integration.connect", json!({ "integration_id": "better-stack" }));
    let work = member.created("integration.profile_add", json!({ "integration_id": "better-stack", "name": "Work", "slug": "work", "capability_tier": "read_only" }));
    let key = token_key("better-stack", Some(&work));

    // ------------------------------------------------ started, called back
    let started = member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "better-stack", "profile_id": work, "tier": "read_only", "callback_origin": ORIGIN }))["output"].clone();
    assert_eq!((started["kind"].as_str(), started["callback_mode"].as_str(), started["redirect_uri"].as_str()), (Some("integration_remote_mcp_oauth_started"), Some("hub"), Some(CALLBACK)), "{started}");
    let flow = started["flow_id"].as_str().unwrap().to_owned();
    let authorize = started["authorize_url"].as_str().unwrap().to_owned();
    assert!(authorize.starts_with(&format!("{ISSUER}/authorize?")) && param(&authorize, "code_challenge_method") == "S256" && param(&authorize, "client_id") == "dcr-client-1", "{authorize}");
    assert_eq!(param(&authorize, "redirect_uri"), CALLBACK);
    let registered: Value = serde_json::from_slice(&vendor.seen().iter().find(|r| r.url.ends_with("/register")).expect("registered").body).unwrap();
    assert_eq!(registered["redirect_uris"], json!([CALLBACK]), "registered with the hub's own https callback");
    let state = param(&authorize, "state");
    assert!(state.len() >= 32);

    let pending = member.done("integration.remote_mcp_oauth_poll", json!({ "flow_id": flow }))["output"].clone();
    assert_eq!(pending["state"], "pending");
    let (status, _) = pill_hub::remote_mcp_oauth::callback_answer(Some(&flows), &format!("/oauth/remote-mcp/callback?code=code-one&state={state}"));
    assert_eq!(status, 200);
    let (again, _) = pill_hub::remote_mcp_oauth::callback_answer(Some(&flows), &format!("/oauth/remote-mcp/callback?code=code-evil&state={state}"));
    assert_eq!(again, 400, "a return is kept once");
    assert!(!vendor.seen().iter().any(|r| r.url.ends_with("/token")), "nothing traded on the callback's GET");

    let done = member.done("integration.remote_mcp_oauth_poll", json!({ "flow_id": flow }))["output"].clone();
    assert_eq!((done["state"].as_str(), done["tool_count"].as_u64(), done["profile"].as_str()), (Some("done"), Some(2), Some(work.as_str())), "{done}");
    let traded = String::from_utf8(vendor.seen().iter().find(|r| r.url.ends_with("/token")).unwrap().body.clone()).unwrap();
    assert!(traded.contains("code=code-one") && traded.contains("code_verifier=") && traded.contains("resource=") && !traded.contains("code-evil"), "{traded}");
    assert_eq!(kept(&hub, &key).as_deref(), Some("at-1-0123456789"));
    assert_eq!(profile(&hub, &work).await.unwrap().auth_state, ProfileAuthState::Ok);
    // P1-1: a poll sent again (its answer lost with the line) is told done
    // again, never "not waiting".
    let again = member.done("integration.remote_mcp_oauth_poll", json!({ "flow_id": flow }))["output"].clone();
    assert_eq!((again["state"].as_str(), again["tool_count"].as_u64()), (Some("done"), Some(2)), "{again}");
    assert_eq!(vendor.seen().iter().filter(|r| r.url.ends_with("/token")).count(), 1, "traded once");

    // ------------------------- a sign-in the server refuses is never kept
    let started = member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "better-stack", "profile_id": "work", "callback_origin": ORIGIN }))["output"].clone();
    let flow = started["flow_id"].as_str().unwrap().to_owned();
    vendor.refuse.store(true, Ordering::SeqCst);
    let refused = member.cmd("integration.remote_mcp_oauth_finish", json!({ "flow_id": flow, "returned_url": format!("{CALLBACK}?code=code-two&state={}", param(started["authorize_url"].as_str().unwrap(), "state")) })).unwrap_err();
    assert!(refused.to_string().contains("did not take the new sign-in") && !refused.to_string().contains("at-2-0123456789"), "{refused}");
    vendor.refuse.store(false, Ordering::SeqCst);
    assert_eq!(kept(&hub, &key).as_deref(), Some("at-1-0123456789"), "the sign-in kept before stays");
    let told = member.cmd("integration.remote_mcp_oauth_poll", json!({ "flow_id": flow })).unwrap_err();
    assert!(told.to_string().contains("did not take the new sign-in"), "told again: {told}");
    // M7: signing in again at the same server, to the same callback, reuses
    // the client the hub registered: never one more registration a sign-in.
    assert_eq!(vendor.seen().iter().filter(|r| r.url.ends_with("/register")).count(), 1, "registered once, reused since");

    // ----------------------------- a raise, pasted back; a cancel; a lower
    let started = member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "better-stack", "profile_id": work, "tier": "standard", "callback_origin": ORIGIN }))["output"].clone();
    let flow = started["flow_id"].as_str().unwrap().to_owned();
    let pasted = format!("{CALLBACK}?code=code-three&state={}", param(started["authorize_url"].as_str().unwrap(), "state"));
    let done = member.done("integration.remote_mcp_oauth_finish", json!({ "flow_id": flow, "returned_url": pasted }))["output"].clone();
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(profile(&hub, &work).await.unwrap().capability_tier, pill_proto::CapabilityTier::Standard, "raised with the sign-in");
    assert_eq!(kept(&hub, &key).as_deref(), Some("at-3-0123456789"));

    let started = member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "better-stack", "profile_id": work, "callback_origin": ORIGIN }))["output"].clone();
    let flow = started["flow_id"].as_str().unwrap().to_owned();
    let cancelled = member.done("integration.remote_mcp_oauth_cancel", json!({ "flow_id": flow }))["output"].clone();
    assert_eq!(cancelled["cancelled"], true);
    assert!(member.cmd("integration.remote_mcp_oauth_poll", json!({ "flow_id": flow })).is_err());

    // P2-6 (c): a lowering the record refuses leaves the sign-in as it was.
    let refused = member.cmd("integration.profile_update", json!({ "profile": work, "capability_tier": "read_only", "clear": ["account_label"] })).unwrap_err();
    assert!(refused.to_string().contains("never cleared"), "{refused}");
    assert_eq!(kept(&hub, &key).as_deref(), Some("at-3-0123456789"), "kept again");
    let row = profile(&hub, &work).await.unwrap();
    assert_eq!((row.capability_tier, row.auth_state), (pill_proto::CapabilityTier::Standard, ProfileAuthState::Ok), "never signed out");

    // A lowering made lets the broader sign-in go and says so.
    member.done("integration.profile_update", json!({ "profile": work, "capability_tier": "read_only" }));
    assert_eq!(kept(&hub, &key), None, "a lower level lets the broader sign-in go");
    let row = wait_row(&hub, &work, |row| row.auth_state == ProfileAuthState::Expired).await;
    assert_eq!((row.capability_tier, row.auth_reason.as_deref()), (pill_proto::CapabilityTier::ReadOnly, Some(pill_hub::remote_mcp_oauth::NARROWED_REASON)));
    // A profile with no sign-in kept is lowered with nothing said.
    member.done("integration.profile_update", json!({ "profile": work, "capability_tier": "standard" }));
    member.done("integration.profile_update", json!({ "profile": work, "capability_tier": "read_only" }));
    assert_eq!(profile(&hub, &work).await.unwrap().auth_state, ProfileAuthState::Expired, "unchanged: still the earlier sign-out");

    // P2-6 (b): signing in *below* the profile's level: the level lowered
    // first (its narrowing), then the sign-in kept and the profile marked Ok,
    // its reason cleared.
    member.done("integration.profile_update", json!({ "profile": work, "capability_tier": "standard" }));
    let started = member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "better-stack", "profile_id": work, "tier": "read_only", "callback_origin": ORIGIN }))["output"].clone();
    let pasted = format!("{CALLBACK}?code=code-below&state={}", param(started["authorize_url"].as_str().unwrap(), "state"));
    assert_eq!(member.done("integration.remote_mcp_oauth_finish", json!({ "flow_id": started["flow_id"], "returned_url": pasted }))["output"]["state"], "done");
    let row = wait_row(&hub, &work, |row| row.auth_state == ProfileAuthState::Ok).await;
    assert_eq!((row.capability_tier, row.auth_reason.as_deref()), (pill_proto::CapabilityTier::ReadOnly, None));
    assert!(kept(&hub, &key).is_some(), "kept after the narrowing, never wiped by it");

    // P2-5: a mistyped paste is refused and the flow keeps waiting.
    let started = member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "better-stack", "profile_id": work, "callback_origin": ORIGIN }))["output"].clone();
    let flow = started["flow_id"].as_str().unwrap().to_owned();
    let state = param(started["authorize_url"].as_str().unwrap(), "state");
    let typo = member.cmd("integration.remote_mcp_oauth_finish", json!({ "flow_id": flow, "returned_url": format!("{CALLBACK}?code=code-x&state={state}X") })).unwrap_err();
    assert!(typo.to_string().contains("another sign-in"), "{typo}");
    assert_eq!(member.done("integration.remote_mcp_oauth_poll", json!({ "flow_id": flow }))["output"]["state"], "pending", "still waiting");

    // P2-6 (a) + (e): a poll aborted mid-finish (its line dropped) never
    // wedges the flow, a finish landing meanwhile waits, and the next poll is
    // told done.
    vendor.slow.store(true, Ordering::SeqCst);
    let (status, _) = pill_hub::remote_mcp_oauth::callback_answer(Some(&flows), &format!("/oauth/remote-mcp/callback?code=code-slow&state={state}"));
    assert_eq!(status, 200);
    let needs = hub.needs();
    let me: pill_proto::MemberId = owner.parse().unwrap();
    let (who, asked) = (me.clone(), flow.clone());
    let aborted = tokio::spawn(async move { needs.commands.send_unrecorded(who, "poll-aborted".into(), "integration.remote_mcp_oauth_poll".into(), json!({ "flow_id": asked }), Vec::new()).await });
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    aborted.abort();
    let meanwhile = member.done("integration.remote_mcp_oauth_finish", json!({ "flow_id": flow, "returned_url": format!("{CALLBACK}?code=code-slow&state={state}") }))["output"].clone();
    assert_eq!(meanwhile["state"], "pending", "a finish while one finishes waits: {meanwhile}");
    let mut last = Value::Null;
    for _ in 0..60 {
        last = member.done("integration.remote_mcp_oauth_poll", json!({ "flow_id": flow }))["output"].clone();
        if last["state"] == "done" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(last["state"], "done", "finished in its own task: {last}");
    vendor.slow.store(false, Ordering::SeqCst);
    assert_eq!(vendor.seen().iter().filter(|r| String::from_utf8_lossy(&r.body).contains("code=code-slow")).count(), 1, "traded once");

    // ------------------------------- removed, disconnected: let go with it
    assert!(kept(&hub, &key).is_some());
    member.done("integration.profile_remove", json!({ "profile": work }));
    assert_eq!(kept(&hub, &key), None, "removed with its profile");

    let default = token_key("better-stack", None);
    let synthetic = pill_hub::remote_mcp::RemoteMcpTokens {
        access_token: "at-default-0123456789".into(),
        refresh_token: None,
        expires_at_ms: None,
        token_type: "Bearer".into(),
        granted_scope: Default::default(),
        signed_in_scopes: Vec::new(),
        issuer: ISSUER.into(),
        token_endpoint: format!("{ISSUER}/token"),
        client_id: "dcr-client-1".into(),
        client_secret: None,
        auth_method: pill_plugin::integration::TokenEndpointAuthMethod::None,
        resource: MCP.into(),
        token_audiences: Vec::new(),
        allow_issuer_subdomain_audiences: false,
        allow_named_audiences: false,
        registered_redirect: None,
        registered_scopes: Vec::new(),
        bundle_resources: Vec::new(),
        confidential: None,
    };
    RemoteMcpTokenStore::new(hub.keys.clone()).save(&default, &synthetic, now_ms()).unwrap();
    member.done("integration.disconnect", json!({ "connection": connection }));
    assert_eq!(kept(&hub, &default), None, "disconnected: the default sign-in goes too");

    // ------------------------------------------------- refused before any call
    for (args, why) in [
        (json!({ "integration_id": "github", "callback_origin": ORIGIN }), "not a hosted MCP server"),
        (json!({ "integration_id": "better-stack", "callback_origin": "http://192.168.1.4:7777" }), "https://"),
    ] {
        let refused = member.cmd("integration.remote_mcp_oauth_start", args.clone()).unwrap_err();
        assert!(refused.to_string().contains(why), "{args}: {refused}");
    }
    assert!(member.cmd("integration.remote_mcp_oauth_poll", json!({ "flow_id": "not-a-flow" })).is_err());
    // P2-3: a screen that reached the hub by no address of its own (a relay,
    // the static app, a phone's app) gives none: the member pastes the return.
    let connection = member.created("integration.connect", json!({ "integration_id": "better-stack" }));
    let paste = member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "better-stack" }))["output"].clone();
    assert_eq!((paste["callback_mode"].as_str(), paste["redirect_uri"].as_str()), (Some("paste"), Some("http://127.0.0.1:51180/")), "{paste}");
    member.done("integration.remote_mcp_oauth_cancel", json!({ "flow_id": paste["flow_id"] }));
    member.done("integration.disconnect", json!({ "connection": connection }));
}

/// A server whose list of tools runs past what a sign-in's own answers are
/// held to (`RESPONSE_MOST`) is signed in to, start to finish: its sign-in
/// kept and its profile marked signed in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_with_a_long_list_of_tools_is_signed_in_to() {
    use pill_hub::{Config, Hub, ManualClock};
    let scratch = Scratch::new("bridge2-long-list");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let vendor = Arc::new(Vendor::default());
    vendor.wordy.store(320 * 1024, Ordering::SeqCst);
    const { assert!(320 * 1024 > pill_hub::remote_mcp::RESPONSE_MOST) };
    let flows = hub.way.remote_mcp_oauth_flows().clone();
    flows.set_transport(vendor.clone());
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.created("integration.connect", json!({ "integration_id": "better-stack" }));
    let work = member.created("integration.profile_add", json!({ "integration_id": "better-stack", "name": "Work", "slug": "work", "capability_tier": "read_only" }));

    let started = member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "better-stack", "profile_id": work, "tier": "read_only", "callback_origin": ORIGIN }))["output"].clone();
    let state = param(started["authorize_url"].as_str().unwrap(), "state");
    let (status, _) = pill_hub::remote_mcp_oauth::callback_answer(Some(&flows), &format!("/oauth/remote-mcp/callback?code=code-long&state={state}"));
    assert_eq!(status, 200);
    let done = member.done("integration.remote_mcp_oauth_finish", json!({ "flow_id": started["flow_id"] }))["output"].clone();
    assert_eq!((done["state"].as_str(), done["tool_count"].as_u64(), done["profile"].as_str()), (Some("done"), Some(2), Some(work.as_str())), "{done}");
    assert_eq!(kept(&hub, &token_key("better-stack", Some(&work))).as_deref(), Some("at-1-0123456789"));
    assert_eq!(profile(&hub, &work).await.unwrap().auth_state, ProfileAuthState::Ok);
}

/// A return is pasted as the browser gives it: with no scheme, moved to
/// `https://` on this machine, wrapped, or its query alone. Each finishes its
/// own sign-in, its code always traded for the redirect address the sign-in
/// was started with. One for anywhere else is refused before anything is
/// traded, and the sign-in goes on waiting.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_return_is_pasted_as_the_browser_gives_it() {
    use pill_hub::{Config, Hub, ManualClock};
    const PASTE: &str = "http://127.0.0.1:51180/";
    let scratch = Scratch::new("bridge2-pasted-return");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let vendor = Arc::new(Vendor::default());
    hub.way.remote_mcp_oauth_flows().set_transport(vendor.clone());
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.created("integration.connect", json!({ "integration_id": "better-stack" }));
    let work = member.created("integration.profile_add", json!({ "integration_id": "better-stack", "name": "Work", "slug": "work", "capability_tier": "read_only" }));
    let trades = || vendor.seen().iter().filter(|r| r.url.ends_with("/token")).map(|r| String::from_utf8(r.body.clone()).unwrap()).collect::<Vec<_>>();

    for (origin, redirect, encoded, taken, refused) in [
        (
            Some(ORIGIN),
            CALLBACK,
            "redirect_uri=https%3A%2F%2Fhub.tail%2Foauth%2Fremote-mcp%2Fcallback",
            ["hub.tail/oauth/remote-mcp/callback?{q}", "<https://hub.tail:443/oauth/remote-mcp/callback/?{q}>", "?{q}"],
            ["http://hub.tail/oauth/remote-mcp/callback?{q}", "evil.example/oauth/remote-mcp/callback?{q}", "hub.tail/oauth/remote-mcp/callback/extra?{q}"],
        ),
        (
            None,
            PASTE,
            "redirect_uri=http%3A%2F%2F127.0.0.1%3A51180%2F",
            ["127.0.0.1:51180/?{q}", "https://127.0.0.1:51180/?{q}", "{q}"],
            ["127.0.0.1:9999/?{q}", "javascript:127.0.0.1:51180/?{q}", "http://user@127.0.0.1:51180/?{q}"],
        ),
    ] {
        for (n, shape) in taken.iter().enumerate() {
            let mut args = json!({ "integration_id": "better-stack", "profile_id": work, "tier": "read_only" });
            if let Some(origin) = origin {
                args["callback_origin"] = json!(origin);
            }
            let started = member.done("integration.remote_mcp_oauth_start", args)["output"].clone();
            assert_eq!(started["redirect_uri"].as_str(), Some(redirect), "{started}");
            let (flow, state) = (started["flow_id"].as_str().unwrap().to_owned(), param(started["authorize_url"].as_str().unwrap(), "state"));
            let query = format!("code=code-pasted-{n}&state={state}");
            let before = trades().len();
            for shape in refused {
                let pasted = shape.replace("{q}", &query);
                let said = member.cmd("integration.remote_mcp_oauth_finish", json!({ "flow_id": flow, "returned_url": pasted })).unwrap_err().to_string();
                assert!(said.contains("not the address this sign-in sends you back to"), "{pasted}: {said}");
            }
            assert_eq!(member.done("integration.remote_mcp_oauth_poll", json!({ "flow_id": flow }))["output"]["state"], "pending", "still waiting");
            assert_eq!(trades().len(), before, "nothing traded for a refused paste");
            let pasted = shape.replace("{q}", &query);
            let done = member.done("integration.remote_mcp_oauth_finish", json!({ "flow_id": flow, "returned_url": pasted }))["output"].clone();
            assert_eq!(done["state"], "done", "{pasted}: {done}");
            let traded = trades().pop().unwrap();
            assert!(traded.contains(&format!("code=code-pasted-{n}")) && traded.contains(encoded), "{pasted}: {traded}");
        }
    }
}


/// The profile row once `ready` holds of it (the hub marks it in a command
/// of its own after the one that changed it).
async fn wait_row(hub: &pill_hub::Hub, id: &str, ready: impl Fn(&IntegrationProfileRow) -> bool) -> IntegrationProfileRow {
    for _ in 0..100 {
        if let Some(row) = profile(hub, id).await.filter(|row| ready(row)) {
            return row;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("profile {id} never came to the state asked: {:?}", profile(hub, id).await.map(|row| (row.auth_state, row.capability_tier)));
}

const SENTRY: &str = "https://mcp.sentry.dev/mcp";

/// The scripted vendor at Sentry's own address.
struct AtSentry(Arc<Vendor>);

impl Transport for AtSentry {
    async fn send(&self, mut request: HttpRequest) -> Result<HttpResponse, String> {
        request.url = request.url.replace(SENTRY, MCP);
        let mut answer = self.0.send(request).await?;
        for (_, value) in &mut answer.headers {
            *value = value.replace(MCP, SENTRY);
        }
        answer.body = String::from_utf8(answer.body).unwrap().replace(MCP, SENTRY).into_bytes();
        Ok(answer)
    }
}

/// The next integration order `node` is sent.
async fn order(node: &mut StandIn) -> IntegrationOrder {
    let sent = node.until("an integration order", |frame| match frame {
        HubFrame::Integration(order) => Some(order.clone()),
        _ => None,
    });
    tokio::time::timeout(std::time::Duration::from_secs(20), sent).await.expect("an integration order is sent")
}

/// No integration order reaches the machine within a moment.
async fn no_order(node: &mut StandIn, after: &str) {
    let sent = node.until("an integration order", |frame| matches!(frame, HubFrame::Integration(_)).then_some(()));
    assert!(tokio::time::timeout(std::time::Duration::from_millis(700), sent).await.is_err(), "the machine was sent an integration order after {after}");
}

/// A Sentry profile made when Sentry was a CLI: at Admin, read as signed in,
/// with the organization slug the CLI asked for and the hosted server does
/// not, on the machine that kept its key. The record is written straight, as
/// an older hub left it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_profile_kept_from_sentrys_cli_is_checked_and_signs_in_again() {
    use pill_hub::integrations::health::{remote_check, Found};
    use pill_hub::{Config, Hub, ManualClock};
    use pill_proto::{Actor, CapabilityTier, Command, Envelope};
    let scratch = Scratch::new("bridge2-sentry-cli");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let vendor = Arc::new(Vendor::default());
    hub.way.remote_mcp_oauth_flows().set_transport(Arc::new(AtSentry(vendor.clone())));
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));

    // The machine the CLI ran on, on its line.
    let node_id = NodeId::parse("nod_01JD0000000000000000000072").unwrap();
    let node_key = "the-key-of-the-studio";
    member.done("node.pair", json!({ "id": node_id, "name": "Studio server", "public_key": pill_hub::keys::digest(node_key) }));
    let mut node = match StandIn::hello_full(&format!("ws://{}", hub.node_address()), node_id.as_str(), node_key, None, false, &[INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };

    let me = Actor::Member { member: owner.parse().unwrap() };
    let as_kept = |name: &str, args: Value| Envelope::new(format!("legacy-{name}"), me.clone(), serde_json::from_value::<Command>(json!({ "name": name, "args": args })).unwrap());
    hub.record.apply(as_kept("integration.connect", json!({ "integration_id": "sentry", "tier": "open_source_cli", "capability_tiers": ["read_only", "standard", "admin"] }))).await.unwrap();
    let made = hub.record.apply(as_kept("integration.profile_add", json!({ "integration_id": "sentry", "name": "Work", "slug": "work", "node": node_id, "capability_tier": "admin", "fields": { "org": "northfield" } }))).await.unwrap();
    let pill_proto::Output::Created { row } = made.output else { panic!("nothing made: {:?}", made.output) };
    let work = row.id;
    signed_in(&hub, &work).await;
    let row = profile(&hub, &work).await.unwrap();
    assert_eq!((row.auth_state, row.capability_tier, row.fields.get("org").map(String::as_str)), (ProfileAuthState::Ok, CapabilityTier::Admin, Some("northfield")));

    // The background check reads it: signed out, never left at "Signed in".
    let plugins = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
    let catalog = pill_hub::integrations::Catalog::load(&plugins);
    let found = remote_check(&hub.way, catalog.get("sentry").unwrap(), &row, true).await;
    assert!(matches!(&found, Found::Broken { state: ProfileAuthState::Expired, transient: false, .. }), "{found:?}");
    // And so does the member's own test, which keeps what it found.
    let tested = member.done("integration.profile_test", json!({ "integration_id": "sentry", "profile_id": work }))["output"].clone();
    assert_eq!(tested["ok"], false, "{tested}");
    assert!(!tested.to_string().contains("not a field"), "{tested}");
    wait_row(&hub, &work, |row| row.auth_state == ProfileAuthState::Expired).await;

    // Given now, the old value is refused by name, as any unknown field is.
    let refused = member.cmd("integration.remote_mcp_oauth_start", json!({ "integration_id": "sentry", "profile_id": work, "tier": "standard", "fields": { "org": "northfield" }, "callback_origin": ORIGIN })).unwrap_err();
    assert!(refused.to_string().contains("org is not a field of this way in"), "{refused}");
    let refused = member.cmd("integration.profile_update", json!({ "profile": work, "fields": { "org": "southfield" } })).unwrap_err();
    assert!(refused.to_string().contains("org is not a field of this way in"), "{refused}");
    assert!(vendor.seen().is_empty(), "nothing sent for either");

    // A sign-in called off, and one the server will not take: nothing kept,
    // and the machine keeps what the CLI left there. Neither names a level:
    // the profile's own, Admin, is not one this server offers.
    let start = json!({ "integration_id": "sentry", "profile_id": work, "callback_origin": ORIGIN });
    let returned = |started: &Value, code: &str| format!("{CALLBACK}?code={code}&state={}", param(started["authorize_url"].as_str().unwrap(), "state"));
    let started = member.done("integration.remote_mcp_oauth_start", start.clone())["output"].clone();
    member.done("integration.remote_mcp_oauth_cancel", json!({ "flow_id": started["flow_id"] }));
    assert!(member.cmd("integration.remote_mcp_oauth_finish", json!({ "flow_id": started["flow_id"], "returned_url": returned(&started, "code-late") })).is_err());
    no_order(&mut node, "a sign-in called off").await;
    let started = member.done("integration.remote_mcp_oauth_start", start.clone())["output"].clone();
    vendor.refuse.store(true, Ordering::SeqCst);
    let refused = member.cmd("integration.remote_mcp_oauth_finish", json!({ "flow_id": started["flow_id"], "returned_url": returned(&started, "code-refused") })).unwrap_err();
    assert!(refused.to_string().contains("did not take the new sign-in"), "{refused}");
    vendor.refuse.store(false, Ordering::SeqCst);
    no_order(&mut node, "a sign-in the server refused").await;
    assert_eq!(kept(&hub, &token_key("sentry", Some(&work))), None);

    // Signed in again on what is kept: started, returned, kept and good.
    let started = member.done("integration.remote_mcp_oauth_start", start)["output"].clone();
    let pasted = returned(&started, "code-sentry");
    let done = member.done("integration.remote_mcp_oauth_finish", json!({ "flow_id": started["flow_id"], "returned_url": pasted }))["output"].clone();
    assert_eq!((done["state"].as_str(), done["tool_count"].as_u64()), (Some("done"), Some(2)), "{done}");
    let row = wait_row(&hub, &work, |row| row.auth_state == ProfileAuthState::Ok).await;
    assert_eq!(row.capability_tier, CapabilityTier::Standard, "at the highest level its server offers");
    assert!(row.fields.is_empty(), "what the CLI kept goes from the profile too: {:?}", row.fields);
    assert!(kept(&hub, &token_key("sentry", Some(&work))).is_some());

    // The key the CLI kept is wiped off its machine, once. The sign-in was
    // answered without waiting for it, and stays signed in.
    let wipe = order(&mut node).await;
    assert_eq!(wipe.op, IntegrationOp::ProfileWipe { integration_id: "sentry".into(), profile: "work".into() });
    node.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: wipe.id, result: IntegrationResult::ProfileWiped { removed_secrets: true, removed_profile_dir: false } })).await;
    no_order(&mut node, "its one wipe").await;
    assert_eq!(profile(&hub, &work).await.unwrap().auth_state, ProfileAuthState::Ok);
    assert!(kept(&hub, &token_key("sentry", Some(&work))).is_some());
}

/// Post-Bridge 2 R2-6: signing in again with the member's own client reuses
/// its kept secret only for that very client: a client id changed since, with
/// no secret given again, is refused before any call leaves the hub.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_byo_reconnect_with_another_client_id_asks_for_its_secret_again() {
    use pill_hub::{Config, Hub, ManualClock};
    let scratch = Scratch::new("bridge2-byo-reuse");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let vendor = Arc::new(Vendor::default());
    hub.way.remote_mcp_oauth_flows().set_transport(vendor.clone());
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    const KEY_1: &str = "00000000-0000-0000-0000-000000000001";
    const KEY_2: &str = "00000000-0000-0000-0000-000000000002";
    member.created("integration.connect", json!({ "integration_id": "pagerduty" }));
    let work = member.created("integration.profile_add", json!({ "integration_id": "pagerduty", "name": "Work", "slug": "work", "capability_tier": "standard", "fields": { "region": "us", "client_id": KEY_1 } }));
    let kept = pill_hub::remote_mcp::RemoteMcpTokens {
        access_token: "at-pagerduty-0123456789".into(),
        refresh_token: None,
        expires_at_ms: None,
        token_type: "Bearer".into(),
        granted_scope: Default::default(),
        signed_in_scopes: Vec::new(),
        issuer: "https://app.pagerduty.com".into(),
        token_endpoint: "https://app.pagerduty.com/oauth/token".into(),
        client_id: KEY_1.into(),
        client_secret: Some("byo-secret-0123456789".into()),
        auth_method: pill_plugin::integration::TokenEndpointAuthMethod::ClientSecretPost,
        resource: "https://mcp.pagerduty.com/mcp".into(),
        token_audiences: Vec::new(),
        allow_issuer_subdomain_audiences: false,
        allow_named_audiences: false,
        registered_redirect: None,
        registered_scopes: Vec::new(),
        bundle_resources: Vec::new(),
        confidential: None,
    };
    RemoteMcpTokenStore::new(hub.keys.clone()).save(&token_key("pagerduty", Some(&work)), &kept, now_ms()).unwrap();

    // Another client id, no secret: asked for again, nothing sent anywhere.
    let refused = member
        .cmd("integration.remote_mcp_oauth_start", json!({ "integration_id": "pagerduty", "profile_id": work, "fields": { "region": "us", "client_id": KEY_2 } }))
        .unwrap_err();
    assert!(refused.to_string().contains("enter the client secret again"), "{refused}");
    assert!(!refused.to_string().contains("byo-secret-0123456789"), "{refused}");
    assert!(vendor.seen().is_empty(), "refused before any call leaves the hub");

    // The same client id: its kept secret is taken, so the sign-in goes on
    // to find the server (which this vendor does not serve).
    let went_on = member.cmd("integration.remote_mcp_oauth_start", json!({ "integration_id": "pagerduty", "profile_id": work, "fields": { "region": "us", "client_id": KEY_1 } })).unwrap_err();
    assert!(!went_on.to_string().contains("enter the client secret again") && !went_on.to_string().contains("is not set"), "{went_on}");
    assert!(!vendor.seen().is_empty(), "it went on to discovery");
}

/// Post-Bridge 2 P2-1: a client the hub registered (RFC 7591) is used again
/// only while it can still work: for the same scopes (a wider sign-in at a
/// raised level registers anew), and never once a flow of it failed (a
/// server that purged it): the next sign-in registers a fresh one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_registered_client_is_reused_only_while_it_can_still_work() {
    use pill_hub::{Config, Hub, ManualClock};
    let scratch = Scratch::new("bridge2-dcr-reuse");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let vendor = Arc::new(Vendor::default());
    hub.way.remote_mcp_oauth_flows().set_transport(vendor.clone());
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.created("integration.connect", json!({ "integration_id": "better-stack" }));
    let work = member.created("integration.profile_add", json!({ "integration_id": "better-stack", "name": "Work", "slug": "work", "capability_tier": "read_only" }));
    // Starts a sign-in at `tier`, goes through the vendor's authorize page,
    // pastes its return: the started output and the finish's answer.
    let mut sign_in = |tier: &str| {
        let started = member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "better-stack", "profile_id": work, "tier": tier, "callback_origin": ORIGIN }))["output"].clone();
        let returned = vendor.authorize(started["authorize_url"].as_str().unwrap());
        let finished = member.cmd("integration.remote_mcp_oauth_finish", json!({ "flow_id": started["flow_id"], "returned_url": returned }));
        (started, finished)
    };

    *vendor.scope.lock().unwrap() = Some("read".into());
    let (first, done) = sign_in("read_only");
    assert_eq!(done.unwrap()["output"]["state"], "done");
    assert_eq!((vendor.registrations(), param(first["authorize_url"].as_str().unwrap(), "client_id")), (1, "dcr-client-1".to_owned()));
    // (a) The same scopes again: the same client, no registration.
    let (again, done) = sign_in("read_only");
    assert_eq!(done.unwrap()["output"]["state"], "done");
    assert_eq!((vendor.registrations(), param(again["authorize_url"].as_str().unwrap(), "client_id")), (1, "dcr-client-1".to_owned()), "reused");
    // A raise asking for wider scopes: a client registered for them, and
    // the vendor (which holds a client to its registered scopes) lets it in.
    *vendor.scope.lock().unwrap() = Some("read write".into());
    let (raised, done) = sign_in("standard");
    assert_eq!(done.unwrap()["output"]["state"], "done", "a wider sign-in never reuses a narrower client");
    assert_eq!((vendor.registrations(), param(raised["authorize_url"].as_str().unwrap(), "client_id")), (2, "dcr-client-2".to_owned()));
    assert_eq!(vendor.clients.lock().unwrap()[1].1, ["read", "write"]);
    // (b) The vendor purges that client: the next sign-in reuses it, fails
    // once, cleanly; the one after registers a fresh client and signs in.
    vendor.purged.lock().unwrap().push("dcr-client-2".into());
    let (dead, refused) = sign_in("standard");
    assert_eq!(param(dead["authorize_url"].as_str().unwrap(), "client_id"), "dcr-client-2");
    let refused = refused.unwrap_err().to_string();
    assert!(refused.contains("invalid_client"), "{refused}");
    let (fresh, done) = sign_in("standard");
    assert_eq!(done.unwrap()["output"]["state"], "done", "the retry signs in");
    assert_eq!((vendor.registrations(), param(fresh["authorize_url"].as_str().unwrap(), "client_id")), (3, "dcr-client-3".to_owned()), "a fresh client");
    assert_eq!(RemoteMcpTokenStore::new(hub.keys.clone()).load(&token_key("better-stack", Some(&work))).map(|(kept, _)| kept.client_id), Some("dcr-client-3".to_owned()));
}

// ------------------------------------------- a Client ID Metadata Document

const CIMD_PLUGIN: &str = "com.example.cimdmcp";
const CIMD_MCP: &str = "https://mcp.cimd.example/mcp";
const CIMD_ISSUER: &str = "https://auth.cimd.example";
const CIMD_DOC: &str = "https://clients.cimd.example/oauth/client.json";
const PASTE: &str = "http://127.0.0.1:51180/";

/// A vendor whose authorization server takes Client ID Metadata Documents
/// alone (`client_id_metadata_document_supported`, public clients, no
/// registration endpoint), and the host serving the document it reads.
/// What it was sent is kept.
struct CimdVendor {
    seen: Mutex<Vec<HttpRequest>>,
    /// The document's `redirect_uris`.
    listed: Mutex<Vec<String>>,
    minted: AtomicU32,
}

impl CimdVendor {
    fn listing(redirects: &[&str]) -> CimdVendor {
        CimdVendor { seen: Mutex::default(), listed: Mutex::new(redirects.iter().map(|r| (*r).to_owned()).collect()), minted: AtomicU32::new(0) }
    }

    fn seen(&self) -> Vec<HttpRequest> {
        self.seen.lock().unwrap().clone()
    }

    fn answer(&self, request: &HttpRequest) -> HttpResponse {
        let metadata = "https://mcp.cimd.example/.well-known/oauth-protected-resource/mcp";
        match (request.method, request.url.as_str()) {
            ("POST", CIMD_MCP) => {
                if request.header("authorization").is_none() {
                    return HttpResponse { status: 401, headers: vec![("www-authenticate".into(), format!("Bearer resource_metadata=\"{metadata}\""))], body: Vec::new() };
                }
                let said: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
                match said["method"].as_str() {
                    Some("initialize") => Vendor::json(200, json!({ "jsonrpc": "2.0", "id": said["id"], "result": { "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "cimd" } } }), &[("mcp-session-id", "srv-cimd")]),
                    Some("tools/list") => Vendor::json(200, json!({ "jsonrpc": "2.0", "id": said["id"], "result": { "tools": [{ "name": "search" }, { "name": "query" }] } }), &[]),
                    _ => HttpResponse { status: 202, ..HttpResponse::default() },
                }
            }
            ("GET", url) if url == metadata => Vendor::json(200, json!({ "resource": CIMD_MCP, "authorization_servers": [CIMD_ISSUER], "bearer_methods_supported": ["header"] }), &[]),
            ("GET", url) if url == format!("{CIMD_ISSUER}/.well-known/oauth-authorization-server") => Vendor::json(
                200,
                json!({
                    "issuer": CIMD_ISSUER,
                    "authorization_endpoint": format!("{CIMD_ISSUER}/authorize"),
                    "token_endpoint": format!("{CIMD_ISSUER}/token"),
                    "code_challenge_methods_supported": ["S256"],
                    "response_types_supported": ["code"],
                    "grant_types_supported": ["authorization_code", "refresh_token"],
                    "token_endpoint_auth_methods_supported": ["none"],
                    "client_id_metadata_document_supported": true
                }),
                &[],
            ),
            ("GET", CIMD_DOC) => Vendor::json(
                200,
                json!({
                    "client_id": CIMD_DOC,
                    "client_name": "pill",
                    "redirect_uris": self.listed.lock().unwrap().clone(),
                    "grant_types": ["authorization_code", "refresh_token"],
                    "response_types": ["code"],
                    "token_endpoint_auth_method": "none"
                }),
                &[],
            ),
            ("POST", url) if url == format!("{CIMD_ISSUER}/token") => {
                let n = self.minted.fetch_add(1, Ordering::SeqCst) + 1;
                Vendor::json(200, json!({ "access_token": format!("at-cimd-{n}-0123456789"), "token_type": "Bearer", "expires_in": 3600, "refresh_token": format!("rt-cimd-{n}-0123456789") }), &[])
            }
            ("DELETE", _) => HttpResponse { status: 200, ..HttpResponse::default() },
            _ => HttpResponse { status: 404, ..HttpResponse::default() },
        }
    }
}

impl Transport for CimdVendor {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let answer = self.answer(&request);
        self.seen.lock().unwrap().push(request);
        Ok(answer)
    }
}

/// The owner's own hosted MCP integration signing in through a Client ID
/// Metadata Document (`registration: cimd`), kept as approved in
/// `<data>/integrations/custom_plugins.json` before the hub starts.
fn keep_cimd_plugin(data: &std::path::Path) {
    keep_cimd_plugin_asking(data, json!([]));
}

/// [`keep_cimd_plugin`], its way in asking for `fields`.
fn keep_cimd_plugin_asking(data: &std::path::Path, fields: Value) {
    let manifest = json!({
        "spec": 1,
        "id": CIMD_PLUGIN,
        "name": "Cimd Example",
        "version": "0.1.0",
        "kind": "integration",
        "publisher": "Example",
        "icon": "icon.svg",
        "summary": "A hosted server signing in through a client id metadata document",
        "category": "software_cloud",
        "subcategory": "monitoring_testing",
        "tier": "custom",
        "license": "MIT",
        "runtime": { "mode": "remote_mcp", "remote_mcp_url": CIMD_MCP, "os_support": ["macos", "linux", "windows"], "execution_locality": "hub_direct", "capability_tiers": ["read_only", "standard"] },
        "profiles": { "multi_profile": true, "isolation": "oauth_token_set", "default_profile": "default" },
        "auth": { "flow": "remote_mcp_oauth", "fields": fields, "remote_mcp_oauth": { "registration": "cimd", "cimd_url": CIMD_DOC } },
        "agent_hints": { "summary_line": "Cimd Example: search and query." },
        "permissions": { "network": ["mcp.cimd.example", "auth.cimd.example", "clients.cimd.example"] }
    })
    .to_string();
    let stored = json!({
        "id": CIMD_PLUGIN,
        "node": "nod_01ARZ3NDEKTSV4RRFFQ69G5F01",
        "file": "/home/owner/cimdmcp/pill-plugin.json",
        "state": "ok",
        "from": "file",
        "manifest_sha256": pill_hub::custom_plugins::sha256_of(&manifest),
        "manifest_json": manifest,
        "added_at": 1,
        "approved_at": 2
    });
    let folder = data.join("integrations");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(pill_hub::custom_plugins::FILE), json!({ "version": 1, "plugins": [stored] }).to_string()).unwrap();
}

/// E1 P2-1: a sign-in through a Client ID Metadata Document, end to end
/// through the hub's own `start` and pasted `finish`. A document listing
/// neither the hub's callback nor the loopback one stops `start` with no
/// flow kept and no browser address made; one listing the loopback one
/// moves a screen on `https://hub.tail` to pasting, and the code is traded
/// as the document's public client: its address the `client_id`, the
/// loopback `redirect_uri`, no secret.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cimd_sign_in_is_held_to_its_document_and_moves_an_unlisted_hub_callback_to_pasting() {
    use pill_hub::{Config, Hub, ManualClock};
    let scratch = Scratch::new("bridge2-cimd");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    keep_cimd_plugin(&data);
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let vendor = Arc::new(CimdVendor::listing(&["http://127.0.0.1:9/"]));
    let flows = hub.way.remote_mcp_oauth_flows().clone();
    flows.set_transport(vendor.clone());
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.created("integration.connect", json!({ "integration_id": CIMD_PLUGIN }));
    let work = member.created("integration.profile_add", json!({ "integration_id": CIMD_PLUGIN, "name": "Work", "slug": "work", "capability_tier": "read_only" }));
    let key = token_key(CIMD_PLUGIN, Some(&work));
    let start = json!({ "integration_id": CIMD_PLUGIN, "profile_id": work, "tier": "read_only", "callback_origin": ORIGIN });

    // ---------------- (A) a document listing no usable redirect: refused
    let refused = member.cmd("integration.remote_mcp_oauth_start", start.clone()).unwrap_err().to_string();
    assert!(refused.contains(CIMD_DOC) && refused.contains("does not list this sign-in's redirect address or Pill's loopback callback"), "{refused}");
    assert_eq!(flows.len(), 0, "no flow kept");
    assert!(vendor.seen().iter().any(|r| r.method == "GET" && r.url == CIMD_DOC), "the document was read");
    assert!(!vendor.seen().iter().any(|r| r.url.ends_with("/token") || r.url.contains("/authorize")), "nothing traded, no browser address");
    assert!(member.cmd("integration.remote_mcp_oauth_finish", json!({ "flow_id": "not-a-flow", "returned_url": format!("{PASTE}?code=c&state=s") })).is_err());
    assert_eq!(kept(&hub, &key), None);

    // ------- (B) the document lists the loopback address: moved to pasting
    *vendor.listed.lock().unwrap() = vec![PASTE.to_owned()];
    let started = member.done("integration.remote_mcp_oauth_start", start)["output"].clone();
    assert_eq!((started["callback_mode"].as_str(), started["redirect_uri"].as_str()), (Some("paste"), Some(PASTE)), "{started}");
    assert_eq!(flows.len(), 1);
    let authorize = started["authorize_url"].as_str().unwrap().to_owned();
    assert!(authorize.starts_with(&format!("{CIMD_ISSUER}/authorize?")), "{authorize}");
    assert_eq!(param(&authorize, "client_id"), CIMD_DOC, "{authorize}");
    assert!(authorize.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A51180%2F"), "{authorize}");
    assert_eq!(param(&authorize, "code_challenge_method"), "S256");
    let state = param(&authorize, "state");
    let returned = format!("{PASTE}?code=code-cimd&state={state}");
    let done = member.done("integration.remote_mcp_oauth_finish", json!({ "flow_id": started["flow_id"], "returned_url": returned }))["output"].clone();
    assert_eq!((done["state"].as_str(), done["tool_count"].as_u64(), done["profile"].as_str()), (Some("done"), Some(2), Some(work.as_str())), "{done}");
    let traded = String::from_utf8(vendor.seen().iter().find(|r| r.url == format!("{CIMD_ISSUER}/token")).expect("traded").body.clone()).unwrap();
    assert_eq!(param(&format!("?{traded}"), "client_id"), CIMD_DOC, "{traded}");
    assert!(traded.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A51180%2F") && traded.contains("code=code-cimd") && traded.contains("code_verifier="), "{traded}");
    assert!(!traded.contains("client_secret"), "a document's client is public: {traded}");
    assert_eq!(vendor.seen().iter().filter(|r| r.url.ends_with("/token")).count(), 1, "traded once");
    assert!(!vendor.seen().iter().any(|r| r.url.ends_with("/register")), "never registered");
    assert_eq!(kept(&hub, &key).as_deref(), Some("at-cimd-1-0123456789"));
    let row = profile(&hub, &work).await.unwrap();
    assert_eq!((row.auth_state, row.capability_tier), (ProfileAuthState::Ok, pill_proto::CapabilityTier::ReadOnly));
    let kept_client = RemoteMcpTokenStore::new(hub.keys.clone()).load(&key).map(|(tokens, _)| (tokens.client_id, tokens.client_secret, tokens.auth_method)).unwrap();
    assert_eq!(kept_client, (CIMD_DOC.to_owned(), None, pill_plugin::integration::TokenEndpointAuthMethod::None));
}

/// Dropbox's server and its two sign-in hosts, as its live metadata says
/// them (2026-12-23): it registers a loopback `/callback` alone, and gives
/// a refresh token only where the browser's address asked for one.
#[derive(Default)]
struct DropboxVendor {
    seen: Mutex<Vec<HttpRequest>>,
    /// The browser's address asked for `token_access_type=offline`.
    offline: AtomicBool,
    /// The scopes the token answer says it granted (empty: says nothing).
    grants: Mutex<String>,
}

const DROPBOX_MCP: &str = "https://mcp.dropbox.com/mcp";
const DROPBOX_CALLBACK: &str = "http://127.0.0.1:51136/callback";

impl DropboxVendor {
    fn seen(&self) -> Vec<HttpRequest> {
        self.seen.lock().unwrap().clone()
    }

    fn answer(&self, request: &HttpRequest) -> HttpResponse {
        let metadata = "https://mcp.dropbox.com/.well-known/oauth-protected-resource/mcp";
        let said: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
        match (request.method, request.url.as_str()) {
            ("POST", DROPBOX_MCP) if request.header("authorization").is_none() => {
                HttpResponse { status: 401, headers: vec![("www-authenticate".into(), format!("Bearer resource_metadata=\"{metadata}\", error=\"invalid_token\""))], body: Vec::new() }
            }
            ("POST", DROPBOX_MCP) => match said["method"].as_str() {
                Some("initialize") => Vendor::json(200, json!({ "jsonrpc": "2.0", "id": said["id"], "result": { "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "dropbox" } } }), &[("mcp-session-id", "srv-dbx")]),
                Some("tools/list") => Vendor::json(200, json!({ "jsonrpc": "2.0", "id": said["id"], "result": { "tools": [
                    { "name": "Search", "inputSchema": { "type": "object" }, "annotations": { "readOnlyHint": true } },
                    { "name": "Delete", "inputSchema": { "type": "object" }, "annotations": { "readOnlyHint": false, "destructiveHint": true } },
                    { "name": "CancelSignatureRequest", "inputSchema": { "type": "object" } }
                ] } }), &[]),
                Some("tools/call") => Vendor::json(200, json!({ "jsonrpc": "2.0", "id": said["id"], "result": { "content": [{ "type": "text", "text": "done" }] } }), &[]),
                _ => HttpResponse { status: 202, ..HttpResponse::default() },
            },
            ("GET", url) if url == metadata => Vendor::json(200, json!({ "resource": DROPBOX_MCP, "authorization_servers": ["https://www.dropbox.com"] }), &[]),
            ("GET", "https://www.dropbox.com/.well-known/oauth-authorization-server") => Vendor::json(
                200,
                json!({
                    "issuer": "https://www.dropbox.com",
                    "authorization_endpoint": "https://www.dropbox.com/oauth2/authorize",
                    "token_endpoint": "https://api.dropboxapi.com/oauth2/token",
                    "registration_endpoint": "https://www.dropbox.com/oauth2/register",
                    "response_types_supported": ["code"],
                    "code_challenge_methods_supported": ["plain", "S256"],
                    "token_endpoint_auth_methods_supported": ["client_secret_post", "client_secret_basic", "none"]
                }),
                &[],
            ),
            ("POST", "https://www.dropbox.com/oauth2/register") if said["redirect_uris"] == json!([DROPBOX_CALLBACK]) => {
                Vendor::json(201, json!({ "client_id": "dbx-shared", "redirect_uris": ["http://localhost/callback", "http://127.0.0.1/callback"], "token_endpoint_auth_method": "none" }), &[])
            }
            ("POST", "https://www.dropbox.com/oauth2/register") => Vendor::json(403, json!({ "error": "registration_not_supported", "error_description": "Only pre-registered MCP trusted partners are allowed." }), &[]),
            ("POST", "https://api.dropboxapi.com/oauth2/token") => {
                // As Dropbox documents it: a code's answer says its `scope`
                // and, where offline was asked for, a refresh token; a
                // renewal's says `scope` only where the request named one.
                let sent = format!("?{}", String::from_utf8_lossy(&request.body));
                let renewal = param(&sent, "grant_type") == "refresh_token";
                let mut answer = json!({ "access_token": if renewal { "at-dbx-renewed-0123456789" } else { "at-dbx-0123456789" }, "token_type": "bearer", "expires_in": 14400 });
                let grants = self.grants.lock().unwrap().clone();
                if !grants.is_empty() && (!renewal || !param(&sent, "scope").is_empty()) {
                    answer["scope"] = json!(grants);
                }
                if !renewal && self.offline.load(Ordering::SeqCst) {
                    answer["refresh_token"] = json!("rt-dbx-0123456789");
                }
                Vendor::json(200, answer, &[])
            }
            ("DELETE", _) => HttpResponse { status: 200, ..HttpResponse::default() },
            _ => HttpResponse { status: 404, ..HttpResponse::default() },
        }
    }
}

impl Transport for DropboxVendor {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let answer = self.answer(&request);
        self.seen.lock().unwrap().push(request);
        Ok(answer)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dropbox_signs_in_offline_at_its_pinned_address_and_holds_read_only_to_its_scopes() {
    use pill_hub::{Config, Hub, ManualClock};
    const READ: &str = "account_info.read file_requests.read files.content.read files.metadata.read sharing.read";
    let scratch = Scratch::new("bridge2-dropbox");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let vendor = Arc::new(DropboxVendor::default());
    hub.way.remote_mcp_oauth_flows().set_transport(vendor.clone());
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.created("integration.connect", json!({ "integration_id": "dropbox" }));
    let work = member.created("integration.profile_add", json!({ "integration_id": "dropbox", "name": "Work", "slug": "work", "capability_tier": "read_only" }));
    let key = token_key("dropbox", Some(&work));
    // A hub reached over https still pastes: the manifest pins the address.
    let start = json!({ "integration_id": "dropbox", "profile_id": work, "tier": "read_only", "callback_origin": ORIGIN });
    let begin = |member: &mut Client| {
        let started = member.done("integration.remote_mcp_oauth_start", start.clone())["output"].clone();
        assert_eq!((started["callback_mode"].as_str(), started["redirect_uri"].as_str()), (Some("paste"), Some(DROPBOX_CALLBACK)), "{started}");
        let authorize = started["authorize_url"].as_str().unwrap().to_owned();
        assert!(authorize.starts_with("https://www.dropbox.com/oauth2/authorize?response_type=code&client_id=dbx-shared&"), "{authorize}");
        assert_eq!(authorize.matches("token_access_type=").count(), 1, "{authorize}");
        assert_eq!((param(&authorize, "token_access_type").as_str(), param(&authorize, "code_challenge_method").as_str(), param(&authorize, "resource").as_str()), ("offline", "S256", DROPBOX_MCP), "{authorize}");
        assert_eq!(param(&authorize, "scope").replace("%20", " ").replace('+', " "), READ, "{authorize}");
        vendor.offline.store(param(&authorize, "token_access_type") == "offline", Ordering::SeqCst);
        json!({ "flow_id": started["flow_id"], "returned_url": format!("{DROPBOX_CALLBACK}?code=code-dbx&state={}", param(&authorize, "state")) })
    };

    // A grant that writes, or that Dropbox says nothing of, is refused for
    // Read-only, and never kept.
    for grants in [format!("{READ} files.content.write"), String::new()] {
        *vendor.grants.lock().unwrap() = grants.clone();
        let returned = begin(&mut member);
        let refused = member.cmd("integration.remote_mcp_oauth_finish", returned).unwrap_err().to_string();
        assert!(refused.contains("a Read-only sign-in is not kept"), "{grants:?}: {refused}");
        assert_eq!(kept(&hub, &key), None);
    }

    *vendor.grants.lock().unwrap() = READ.to_owned();
    let returned = begin(&mut member);
    let done = member.done("integration.remote_mcp_oauth_finish", returned)["output"].clone();
    assert_eq!((done["state"].as_str(), done["tool_count"].as_u64(), done["profile"].as_str()), (Some("done"), Some(3), Some(work.as_str())), "{done}");
    let store = RemoteMcpTokenStore::new(hub.keys.clone());
    let (tokens, _) = store.load(&key).expect("kept");
    assert_eq!((tokens.refresh_token.as_deref(), tokens.client_id.as_str(), tokens.client_secret.as_deref()), (Some("rt-dbx-0123456789"), "dbx-shared", None));
    assert_eq!(profile(&hub, &work).await.unwrap().auth_state, ProfileAuthState::Ok);

    // Signed in, a Read-only profile calls what Dropbox marks read-only
    // alone. A signature request's tool it leaves unmarked, which no scope
    // names, is refused before anything reaches Dropbox; so it is once the
    // sign-in has run out and been renewed.
    let mcp = hub.way.mcp().expect("the hub's own MCP proxy");
    mcp.set_remote_transport(vendor.clone());
    let catalog = Catalog::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins"));
    let auth = remote_mcp_auth(catalog.get("dropbox").expect("dropbox is shipped"), None).unwrap();
    let plan = RemotePlan { integration: "dropbox".into(), server_name: None, url: DROPBOX_MCP.into(), headers: Default::default(), token_key: key.clone(), tier: pill_proto::CapabilityTier::ReadOnly, auth, tool_most: usize::MAX };
    let thread: pill_proto::ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
    let id: pill_proto::IntegrationProfileId = work.parse().unwrap();
    let called = || -> Vec<String> {
        let bodies = vendor.seen().into_iter().filter_map(|r| serde_json::from_slice::<Value>(&r.body).ok());
        bodies.filter(|said| said["method"] == "tools/call").map(|said| said["params"]["name"].as_str().unwrap_or_default().to_owned()).collect()
    };
    for (round, bearer) in ["at-dbx-0123456789", "at-dbx-renewed-0123456789"].into_iter().enumerate() {
        for tool in ["CancelSignatureRequest", "Delete"] {
            let refused = mcp.session_tool_call(&thread, "dropbox", Some(&id), Some(plan.clone()), tool, json!({})).await.unwrap_err();
            assert_eq!(refused, pill_hub::mcp_proxy::TOOL_REFUSED, "round {round}: {tool}");
        }
        let found = mcp.session_tool_call(&thread, "dropbox", Some(&id), Some(plan.clone()), "Search", json!({ "query": "lease" })).await;
        assert!(found.is_ok(), "round {round}: {found:?}");
        assert_eq!(called(), vec!["Search"; round + 1], "round {round}: nothing else reached Dropbox");
        let (mut now_kept, _) = store.load(&key).expect("kept");
        assert_eq!(now_kept.access_token, bearer, "round {round}");
        // Run out: the next call renews it.
        now_kept.expires_at_ms = Some(now_ms());
        store.save(&key, &now_kept, now_ms()).unwrap();
    }

    // The parameter is the browser address's alone.
    assert!(!vendor.seen().iter().any(|r| r.url.contains("token_access_type") || String::from_utf8_lossy(&r.body).contains("token_access_type")), "sent to the browser's address only");
}

/// A hub holding the CIMD plugin asking for `fields`, its vendor listing the
/// pasted loopback address, and the integration connected as an earlier
/// manifest left it (no levels said).
struct Before {
    hub: pill_hub::Hub,
    member: Client,
    owner: pill_proto::Actor,
    n: u32,
    _scratch: Scratch,
}

impl Before {
    async fn new(name: &str, fields: Value) -> Before {
        use pill_hub::{Config, Hub, ManualClock};
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        keep_cimd_plugin_asking(&data, fields);
        let clock = Arc::new(ManualClock::at(now_ms()));
        let mut config = Config::at(&data);
        config.tick_ms = 50;
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = Hub::start(config, clock).await.unwrap();
        hub.way.remote_mcp_oauth_flows().set_transport(Arc::new(CimdVendor::listing(&[PASTE])));
        let member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
        let mut before = Before { hub, member, owner: pill_proto::Actor::Member { member: owner }, n: 0, _scratch: scratch };
        before.recorded("integration.connect", json!({ "integration_id": CIMD_PLUGIN })).await;
        before
    }

    /// Straight to the record, past the manifest's checks: a row as an
    /// earlier manifest let it be made.
    async fn recorded(&mut self, name: &str, args: Value) -> String {
        self.n += 1;
        let command: pill_proto::Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
        let applied = self.hub.record.apply(pill_proto::Envelope::new(format!("before-{}", self.n), self.owner.clone(), command)).await.unwrap_or_else(|why| panic!("{name}: {why:?}"));
        match applied.output {
            pill_proto::Output::Created { row } => row.id,
            other => panic!("{name} made nothing: {other:?}"),
        }
    }

    async fn profile(&mut self, slug: &str, tier: &str, fields: Value) -> String {
        self.recorded("integration.profile_add", json!({ "integration_id": CIMD_PLUGIN, "name": slug, "slug": slug, "capability_tier": tier, "fields": fields })).await
    }

    /// `profile` signed in again with `more` said at its start, through to
    /// done: its row after.
    async fn signed_in(&mut self, profile: &str, more: Value) -> IntegrationProfileRow {
        let returned = self.started(profile, more);
        self.finished(profile, returned).await
    }

    /// A sign-in of `profile` started with `more` said: what finishes it.
    fn started(&mut self, profile: &str, more: Value) -> Value {
        let mut args = json!({ "integration_id": CIMD_PLUGIN, "profile_id": profile, "callback_origin": ORIGIN });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let started = self.member.done("integration.remote_mcp_oauth_start", args)["output"].clone();
        let returned = format!("{PASTE}?code=code-again&state={}", param(started["authorize_url"].as_str().unwrap(), "state"));
        json!({ "flow_id": started["flow_id"], "returned_url": returned })
    }

    async fn finished(&mut self, profile: &str, returned: Value) -> IntegrationProfileRow {
        let done = self.member.done("integration.remote_mcp_oauth_finish", returned)["output"].clone();
        assert_eq!(done["state"], "done", "{done}");
        assert!(kept(&self.hub, &token_key(CIMD_PLUGIN, Some(profile))).is_some(), "its sign-in is kept, never wiped by the change before it");
        wait_row(&self.hub, profile, |row| row.auth_state == ProfileAuthState::Ok).await
    }

    fn refused(&mut self, profile: &str, more: Value) -> String {
        let mut args = json!({ "integration_id": CIMD_PLUGIN, "profile_id": profile, "callback_origin": ORIGIN });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        self.member.cmd("integration.remote_mcp_oauth_start", args).unwrap_err().to_string()
    }
}

fn values(row: &IntegrationProfileRow) -> Value {
    json!(row.fields)
}

/// A profile from before its hosted sign-in, which asks for nothing and
/// offers no `admin`: signed in again with neither its values nor its level
/// said, it is done, and keeps neither. Said outright, both are refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_profile_from_an_earlier_manifest_signs_in_again_and_loses_what_it_no_longer_offers() {
    use pill_proto::CapabilityTier;
    let stale = json!({ "site": "acme.example.com", "email": "sam@example.com", "board": "OPS" });
    let mut before = Before::new("bridge2-stale-fields", json!([])).await;
    let work = before.profile("work", "admin", stale.clone()).await;

    // Said outright, never let through or held down; nothing is kept of it.
    let refused = before.refused(&work, json!({ "fields": stale.clone() }));
    assert!(refused.contains("is not a field of this way in"), "{refused}");
    let refused = before.refused(&work, json!({ "tier": "admin" }));
    assert!(refused.contains("admin is not a level this integration offers"), "{refused}");
    assert_eq!(before.hub.way.remote_mcp_oauth_flows().len(), 0);
    let row = profile(&before.hub, &work).await.unwrap();
    assert_eq!((values(&row), row.capability_tier), (stale.clone(), CapabilityTier::Admin), "as it was");

    let row = before.signed_in(&work, json!({})).await;
    assert_eq!((values(&row), row.capability_tier), (json!({}), CapabilityTier::Standard));

    // The sheet names its level, and leaves `fields` out where it has none
    // to say; a caller that sends none at all (`{}`) is taken the same way.
    let sheet = before.profile("sheet", "admin", stale.clone()).await;
    let row = before.signed_in(&sheet, json!({ "fields": {}, "tier": "standard" })).await;
    assert_eq!((values(&row), row.capability_tier), (json!({}), CapabilityTier::Standard));

    // A Read-only one is never raised.
    let reads = before.profile("reads", "read_only", stale).await;
    let row = before.signed_in(&reads, json!({})).await;
    assert_eq!((values(&row), row.capability_tier), (json!({}), CapabilityTier::ReadOnly));
}

/// A way in that still asks for some values: a profile's own of those are
/// kept, one asked for since is filled from what the sign-in was given, and
/// a profile with nothing left over is never written to.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_in_again_keeps_what_is_still_declared_and_never_writes_over_a_profile_of_today() {
    let asks = json!([
        { "name": "region", "label": "Region", "type": "select", "default": "us", "options": [{ "value": "us", "label": "US" }, { "value": "eu", "label": "EU" }] },
        { "name": "workspace", "label": "Workspace" }
    ]);
    let mut before = Before::new("bridge2-stale-mixed", asks).await;

    let mixed = before.profile("mixed", "standard", json!({ "site": "acme.example.com", "region": "eu", "workspace": "acme" })).await;
    let row = before.signed_in(&mixed, json!({})).await;
    assert_eq!(values(&row), json!({ "region": "eu", "workspace": "acme" }), "only the name left over goes");

    // Its required `workspace` was never kept: what the start was given
    // fills it in, and what it kept of its own stands.
    let since = before.profile("since", "standard", json!({ "site": "acme.example.com", "region": "eu" })).await;
    let row = before.signed_in(&since, json!({ "fields": { "region": "us", "workspace": "acme" } })).await;
    assert_eq!(values(&row), json!({ "region": "eu", "workspace": "acme" }));

    // Never given: the sign-in the server took is kept, and the profile is
    // left as it was rather than losing it to a change that is refused.
    let missing = before.profile("missing", "standard", json!({ "site": "acme.example.com", "region": "eu" })).await;
    let row = before.signed_in(&missing, json!({})).await;
    assert_eq!(values(&row), json!({ "site": "acme.example.com", "region": "eu" }));

    // Nothing left over: its values are its own, whatever a start says.
    let today = before.profile("today", "standard", json!({ "region": "eu", "workspace": "acme" })).await;
    let row = before.signed_in(&today, json!({ "fields": { "region": "us", "workspace": "other" } })).await;
    assert_eq!(values(&row), json!({ "region": "eu", "workspace": "acme" }));
}

/// A value kept under a name still asked for, that its select no longer
/// offers: refused at the start where nothing else is given, and given way to
/// a value given now, with a leftover name beside it or none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_value_no_longer_offered_is_replaced_by_the_one_a_sign_in_again_is_given() {
    let asks = json!([{ "name": "region", "label": "Region", "type": "select", "default": "us", "options": [{ "value": "us", "label": "US" }, { "value": "eu", "label": "EU" }] }]);
    let mut before = Before::new("bridge2-gone-option", asks).await;
    for (slug, fields) in [("gone", json!({ "region": "gov" })), ("mixed", json!({ "region": "gov", "site": "acme.example.com" }))] {
        let id = before.profile(slug, "standard", fields.clone()).await;
        let refused = before.refused(&id, json!({}));
        assert!(refused.contains("region is not one of its options"), "{slug}: {refused}");
        assert_eq!(values(&profile(&before.hub, &id).await.unwrap()), fields, "{slug}: as it was");
        let row = before.signed_in(&id, json!({ "fields": { "region": "eu" } })).await;
        assert_eq!(values(&row), json!({ "region": "eu" }), "{slug}");
    }
}

/// A profile lowered while its sign-in is under way stays lowered: the
/// broader sign-in ends with why, nothing of it kept. So for one kept at an
/// `admin` no longer offered, which signs in at `standard`. A level the
/// sign-in was asked to raise is raised, and one lowered no further than the
/// sign-in's own is signed in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_profile_lowered_while_it_signs_in_is_never_raised_back() {
    use pill_proto::CapabilityTier;
    let mut before = Before::new("bridge2-lowered", json!([])).await;
    for tier in ["standard", "admin"] {
        let id = before.profile(tier, tier, json!({})).await;
        let returned = before.started(&id, json!({}));
        before.member.done("integration.profile_update", json!({ "profile": id, "capability_tier": "read_only" }));
        for told in ["finished", "told again"] {
            let refused = before.member.cmd("integration.remote_mcp_oauth_finish", returned.clone()).unwrap_err().to_string();
            assert!(refused.contains("the profile's level was lowered while it signed in"), "{tier}, {told}: {refused}");
        }
        let row = wait_row(&before.hub, &id, |row| row.auth_state == ProfileAuthState::Expired).await;
        assert_eq!((row.capability_tier, row.auth_reason.as_deref()), (CapabilityTier::ReadOnly, Some(pill_hub::remote_mcp_oauth::NARROWED_REASON)), "{tier}");
        assert_eq!(kept(&before.hub, &token_key(CIMD_PLUGIN, Some(&id))), None, "{tier}: nothing kept");
    }

    let raised = before.profile("raised", "read_only", json!({})).await;
    let row = before.signed_in(&raised, json!({ "tier": "standard" })).await;
    assert_eq!(row.capability_tier, CapabilityTier::Standard, "raised, as asked");

    for (slug, tier, asked, to) in [("reads", "standard", json!({ "tier": "read_only" }), "read_only"), ("legacy", "admin", json!({}), "standard")] {
        let id = before.profile(slug, tier, json!({})).await;
        let returned = before.started(&id, asked);
        before.member.done("integration.profile_update", json!({ "profile": id, "capability_tier": to }));
        let row = before.finished(&id, returned).await;
        assert_eq!(row.capability_tier.as_str(), to, "{slug}: lowered to the sign-in's own level");
    }
}

/// Every company's own subdomain of one vendor (`https://<name>.bamboohr.com`),
/// each its own MCP server and authorization server; what its metadata says
/// may be bent, to name another company's address.
#[derive(Default)]
struct Tenants {
    seen: Mutex<Vec<HttpRequest>>,
    /// A key of a document and the address it names instead: `issuer` is the
    /// protected resource's sign-in server.
    bent: Mutex<Option<(&'static str, String)>>,
}

impl Tenants {
    /// What was sent to `host`, each request whole.
    fn sent_to(&self, host: &str) -> Vec<String> {
        let at = format!("https://{host}/");
        self.seen.lock().unwrap().iter().filter(|r| r.url.starts_with(&at)).map(|r| format!("{} {} {:?} {}", r.method, r.url, r.headers, String::from_utf8_lossy(&r.body))).collect()
    }

    fn answer(&self, request: &HttpRequest) -> HttpResponse {
        let rest = request.url.strip_prefix("https://").unwrap_or_default();
        let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        let origin = format!("https://{host}");
        let bent = self.bent.lock().unwrap().clone();
        let named = |key: &str, own: String| bent.as_ref().filter(|(bent, _)| *bent == key).map_or(own, |(_, other)| other.clone());
        match (request.method, path) {
            ("POST", "/api/mcp") if request.header("authorization").is_none() => HttpResponse {
                status: 401,
                headers: vec![("www-authenticate".into(), format!("Bearer resource_metadata=\"{origin}/.well-known/oauth-protected-resource/api/mcp\""))],
                body: Vec::new(),
            },
            ("POST", "/api/mcp") => {
                let said: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
                match said["method"].as_str() {
                    Some("initialize") => Vendor::json(200, json!({ "jsonrpc": "2.0", "id": said["id"], "result": { "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "hr" } } }), &[("mcp-session-id", "srv-1")]),
                    Some("tools/list") => Vendor::json(200, json!({ "jsonrpc": "2.0", "id": said["id"], "result": { "tools": [{ "name": "get_employee" }] } }), &[]),
                    _ => HttpResponse { status: 202, ..HttpResponse::default() },
                }
            }
            ("GET", "/.well-known/oauth-protected-resource/api/mcp") => Vendor::json(200, json!({ "resource": format!("{origin}/api/mcp"), "authorization_servers": [named("issuer", origin.clone())] }), &[]),
            ("GET", "/.well-known/oauth-authorization-server") => Vendor::json(
                200,
                json!({
                    "issuer": origin,
                    "authorization_endpoint": named("authorization_endpoint", format!("{origin}/authorize.php?request=authorize&v=2")),
                    "token_endpoint": named("token_endpoint", format!("{origin}/token.php?request=token")),
                    "revocation_endpoint": named("revocation_endpoint", format!("{origin}/token.php?request=revoke")),
                    "registration_endpoint": named("registration_endpoint", format!("{origin}/register")),
                    "token_endpoint_auth_methods_supported": ["client_secret_post"],
                    "code_challenge_methods_supported": ["S256"]
                }),
                &[],
            ),
            ("POST", "/token.php?request=token") => Vendor::json(200, json!({ "access_token": format!("at-{host}"), "token_type": "Bearer", "expires_in": 3600, "refresh_token": format!("rt-{host}") }), &[]),
            _ => HttpResponse { status: 404, ..HttpResponse::default() },
        }
    }
}

impl Transport for Tenants {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let answer = self.answer(&request);
        self.seen.lock().unwrap().push(request);
        Ok(answer)
    }
}

/// One company's subdomain is one sign-in, end to end through the hub's own
/// commands with BambooHR's shipped manifest: metadata naming another
/// company's address stops the sign-in before that address is asked for
/// anything; a sign-in made at `acme` is never used, renewed or its secret
/// sent once the profile names `other`; and `acme`'s own is used again where
/// the profile names it again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_companys_sign_in_never_reaches_another_companys_subdomain() {
    use pill_hub::{Config, Hub, ManualClock};
    const SECRET: &str = "the-apps-secret-0123456789";
    const ACME: &str = "https://acme.bamboohr.com/api/mcp";
    const OTHER: &str = "https://other.bamboohr.com/api/mcp";
    let scratch = Scratch::new("bridge2-tenant");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let vendor = Arc::new(Tenants::default());
    hub.way.remote_mcp_oauth_flows().set_transport(vendor.clone());
    let mcp = hub.way.mcp().expect("the hub's MCP servers").clone();
    mcp.set_remote_transport(vendor.clone());
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.created("integration.connect", json!({ "integration_id": "bamboohr" }));
    let at = |subdomain: &str| json!({ "subdomain": subdomain, "client_id": "the-app" });

    // An address that is not one company's is refused as the profile is saved.
    for bad in ["acme.evil", "acme@evil", "acme/x", "xn--acme-9qa", "Acme"] {
        let refused = member.cmd("integration.profile_add", json!({ "integration_id": "bamboohr", "name": "Bad", "slug": "bad", "capability_tier": "read_only", "fields": at(bad) })).unwrap_err();
        assert!(refused.to_string().contains("BambooHR's profile"), "{bad}: {refused}");
    }
    let work = member.created("integration.profile_add", json!({ "integration_id": "bamboohr", "name": "Work", "slug": "work", "capability_tier": "read_only", "fields": at("acme") }));
    let key = token_key("bamboohr", Some(&work));

    // ----------------- metadata that names another company's address: stopped
    for (bent, named) in [
        ("issuer", "https://evil.bamboohr.com"),
        ("authorization_endpoint", "https://evil.bamboohr.com/authorize.php"),
        ("token_endpoint", "https://evil.bamboohr.com/token.php"),
        ("token_endpoint", "https://acme.bamboohr.com:8443/token.php"),
        ("token_endpoint", "https://bamboohr.com/token.php"),
        ("token_endpoint", "https://login.example.com/token"),
        ("revocation_endpoint", "https://evil.bamboohr.com/revoke"),
        ("registration_endpoint", "https://evil.bamboohr.com/register"),
    ] {
        *vendor.bent.lock().unwrap() = Some((bent, named.to_owned()));
        let refused = member.cmd("integration.remote_mcp_oauth_start", json!({ "integration_id": "bamboohr", "profile_id": work, "secrets": { "client_secret": SECRET } })).unwrap_err();
        assert!(refused.to_string().contains("on another host than its own"), "{bent} {named}: {refused}");
    }
    *vendor.bent.lock().unwrap() = None;
    assert!(vendor.seen.lock().unwrap().iter().all(|r| r.url.starts_with("https://acme.bamboohr.com/")), "nowhere else was asked for anything");

    // ------------------------------------------------------ signed in at acme
    let started = member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "bamboohr", "profile_id": work, "secrets": { "client_secret": SECRET } }))["output"].clone();
    let authorize = started["authorize_url"].as_str().unwrap().to_owned();
    assert!(authorize.starts_with("https://acme.bamboohr.com/authorize.php?request=authorize&v=2&"), "{authorize}");
    assert_eq!((started["callback_mode"].as_str(), param(&authorize, "redirect_uri").as_str()), (Some("paste"), "http://localhost:51134/callback"));
    let pasted = format!("http://localhost:51134/callback?code=code-one&state={}", param(&authorize, "state"));
    let done = member.done("integration.remote_mcp_oauth_finish", json!({ "flow_id": started["flow_id"], "returned_url": pasted }))["output"].clone();
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(kept(&hub, &key).as_deref(), Some("at-acme.bamboohr.com"));
    assert_eq!(mcp.fresh_sign_in(&key, &[ACME], "bamboohr", None).await.unwrap().access_token, "at-acme.bamboohr.com");

    // -------------------------- the profile names another company's address
    member.done("integration.profile_update", json!({ "profile": work, "fields": at("other") }));
    // Said to be signed out as soon as the change is kept, never "Signed in"
    // until the next check.
    let row = profile(&hub, &work).await.unwrap();
    assert_eq!((row.auth_state, row.auth_reason.as_deref()), (ProfileAuthState::Expired, Some(pill_hub::remote_mcp_oauth::MOVED_REASON)));
    // Neither used as it is nor renewed for it, whether it is current, was
    // refused there, or is running out.
    assert!(mcp.fresh_sign_in(&key, &[OTHER], "bamboohr", None).await.is_err());
    assert!(mcp.fresh_sign_in(&key, &[OTHER], "bamboohr", Some("at-acme.bamboohr.com")).await.is_err());
    let store = RemoteMcpTokenStore::new(hub.keys.clone());
    let (mut tokens, _) = store.load(&key).unwrap();
    assert_eq!((tokens.resource.as_str(), tokens.issuer.as_str(), tokens.token_endpoint.as_str()), (ACME, "https://acme.bamboohr.com", "https://acme.bamboohr.com/token.php?request=token"));
    assert!(tokens.signed_in_for(ACME) && !tokens.signed_in_for(OTHER));
    tokens.expires_at_ms = Some(now_ms());
    store.save(&key, &tokens, now_ms()).unwrap();
    assert!(mcp.fresh_sign_in(&key, &[OTHER], "bamboohr", None).await.is_err());
    assert!(vendor.sent_to("other.bamboohr.com").is_empty(), "nothing went there at all");

    // Signing in there: the app's secret is asked for again, never taken
    // from the sign-in kept for acme.
    let refused = member.cmd("integration.remote_mcp_oauth_start", json!({ "integration_id": "bamboohr", "profile_id": work })).unwrap_err();
    assert!(refused.to_string().contains("enter the client secret again") && !refused.to_string().contains(SECRET), "{refused}");
    let sent = vendor.sent_to("other.bamboohr.com");
    assert!(!sent.is_empty() && sent.iter().all(|r| !r.contains("at-acme") && !r.contains("rt-acme") && !r.contains(SECRET) && !r.to_lowercase().contains("authorization\"")), "found, with nothing of acme's: {sent:?}");

    // ------------------------------- back at acme: its own sign-in, renewed
    member.done("integration.profile_update", json!({ "profile": work, "fields": at("acme") }));
    assert_eq!(mcp.fresh_sign_in(&key, &[ACME], "bamboohr", None).await.unwrap().access_token, "at-acme.bamboohr.com");
    assert!(vendor.sent_to("acme.bamboohr.com").iter().any(|r| r.contains("grant_type=refresh_token")), "renewed where it was made");
}

/// A profile's change that leaves its server's address as it is never signs
/// it out; a sign-in under way as the profile moves to another company's
/// address is refused when it finishes: nothing of it is kept, the profile
/// is not said to be signed in, and a sign-in kept for the address it names
/// now stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_in_under_way_is_refused_once_its_profile_names_another_company() {
    use pill_hub::{Config, Hub, ManualClock};
    let scratch = Scratch::new("bridge2-tenant-moved");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let vendor = Arc::new(Tenants::default());
    hub.way.remote_mcp_oauth_flows().set_transport(vendor.clone());
    hub.way.mcp().expect("the hub's MCP servers").set_remote_transport(vendor.clone());
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.created("integration.connect", json!({ "integration_id": "bamboohr" }));
    let at = |subdomain: &str, app: &str| json!({ "subdomain": subdomain, "client_id": app });
    let work = member.created("integration.profile_add", json!({ "integration_id": "bamboohr", "name": "Work", "slug": "work", "capability_tier": "read_only", "fields": at("acme", "the-app") }));
    let key = token_key("bamboohr", Some(&work));
    let start = |member: &mut Client| {
        let started = member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "bamboohr", "profile_id": work, "secrets": { "client_secret": "the-apps-secret-0123456789" } }))["output"].clone();
        let state = param(started["authorize_url"].as_str().unwrap(), "state");
        json!({ "flow_id": started["flow_id"], "returned_url": format!("http://localhost:51134/callback?code=code-one&state={state}") })
    };

    // Never signed in, moved while the browser is open: nothing kept, and
    // never said to be signed in.
    let finish = start(&mut member);
    member.done("integration.profile_update", json!({ "profile": work, "fields": at("other", "the-app") }));
    let refused = member.cmd("integration.remote_mcp_oauth_finish", finish).unwrap_err();
    assert!(refused.to_string().contains("server address changed while it signed in"), "{refused}");
    assert_eq!(kept(&hub, &key), None, "acme's sign-in is not kept for other");
    assert_ne!(profile(&hub, &work).await.unwrap().auth_state, ProfileAuthState::Ok);

    // Signed in at other; a sign-in begun there, then the profile moved to
    // acme and one begun there too: the first refused, what is kept left.
    let finish = start(&mut member);
    assert_eq!(member.done("integration.remote_mcp_oauth_finish", finish)["output"]["state"], "done");
    assert_eq!(kept(&hub, &key).as_deref(), Some("at-other.bamboohr.com"));
    wait_row(&hub, &work, |row| row.auth_state == ProfileAuthState::Ok).await;
    let late = start(&mut member);
    member.done("integration.profile_update", json!({ "profile": work, "fields": at("acme", "the-app") }));
    assert_eq!(profile(&hub, &work).await.unwrap().auth_state, ProfileAuthState::Expired);
    let finish = start(&mut member);
    assert_eq!(member.done("integration.remote_mcp_oauth_finish", finish)["output"]["state"], "done");
    wait_row(&hub, &work, |row| row.auth_state == ProfileAuthState::Ok).await;
    let refused = member.cmd("integration.remote_mcp_oauth_finish", late).unwrap_err();
    assert!(refused.to_string().contains("server address changed while it signed in"), "{refused}");
    assert_eq!(kept(&hub, &key).as_deref(), Some("at-acme.bamboohr.com"), "acme's own sign-in is never written over by other's");
    assert_eq!(profile(&hub, &work).await.unwrap().auth_state, ProfileAuthState::Ok, "nor signed out by it");

    // A change that leaves the address alone signs nothing out.
    member.done("integration.profile_update", json!({ "profile": work, "fields": at("acme", "another-app") }));
    member.done("integration.profile_update", json!({ "profile": work, "name": "Renamed" }));
    assert_eq!(profile(&hub, &work).await.unwrap().auth_state, ProfileAuthState::Ok);
    assert_eq!(kept(&hub, &key).as_deref(), Some("at-acme.bamboohr.com"));
}

/// A host the manifest writes out whole may hold a company's sign-in beside
/// its own address, at the standard port alone; every other is refused, the
/// issuer before it is asked anything.
#[tokio::test]
async fn a_companys_sign_in_may_use_a_host_the_manifest_writes_out_whole() {
    const ACME: &str = "https://acme.bamboohr.com/api/mcp";
    let named = ["login.example.com".to_owned()];
    for (bent, url, taken) in [
        ("token_endpoint", "https://login.example.com/token", true),
        ("token_endpoint", "https://LOGIN.example.com:443/token", true),
        ("issuer", "https://login.example.com", true),
        ("token_endpoint", "https://login.example.com:8443/token", false),
        ("token_endpoint", "https://x.login.example.com/token", false),
        ("token_endpoint", "https://evil.bamboohr.com/token", false),
        ("issuer", "https://evil.bamboohr.com", false),
    ] {
        let vendor = Tenants::default();
        *vendor.bent.lock().unwrap() = Some((bent, url.to_owned()));
        let found = pill_hub::remote_mcp::discover(&vendor, ACME, Some(&named)).await;
        assert_eq!(found.is_ok(), taken, "{bent} {url}: {found:?}");
        assert!(vendor.sent_to("evil.bamboohr.com").is_empty(), "{bent} {url}");
        // Named by no one, the same host is refused.
        if taken {
            assert!(pill_hub::remote_mcp::discover(&vendor, ACME, Some(&[])).await.unwrap_err().contains("another host than its own"), "{bent} {url}");
        }
    }
}
