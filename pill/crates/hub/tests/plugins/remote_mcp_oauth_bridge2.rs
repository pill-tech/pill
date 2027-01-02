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
//! - ElevenLabs, as shipped: its access tokens name an audience that is a
//!   name and no address (`elevenlabs-api`), taken at the sign-in and at every
//!   renewal alike, only from its own issuer; its return names that issuer.
//! - A built-in's `sibling_audiences` are kept with its sign-in and held
//!   again at every renewal: one region's audience, from its discovered or
//!   pinned issuer alone. Drata, as shipped, signs in and renews by them in
//!   every region. A plugin of the owner's that lists any is never signed
//!   in.
//! - A server whose sign-in is on a host its manifest does not name is
//!   refused before that host is asked for anything.
//! - A sign-in at one company's subdomain (BambooHR) stays on it: metadata
//!   naming another company's stops it, and after the subdomain is changed
//!   neither its tokens nor its client secret reach the new address, the
//!   profile reads signed out at once, and a sign-in under way for the old
//!   address is refused.
//! - A thread's sign-in for the owner (TP-4) is its own to poll and call
//!   off, comes back to an address of the hub's alone, never moves the
//!   profile's level, reaches no plugin still in test, leaves no client
//!   registered at the vendor when it would have to be pasted, and never
//!   fills the member's room.

use crate::common;

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::*;
use pill_hub::integrations::{remote_mcp_auth, Catalog};
use pill_hub::mcp_proxy::RemotePlan;
use pill_hub::remote_mcp::{token_key, HttpRequest, HttpResponse, RemoteMcpTokenStore, SignInHosts, Transport};
use pill_proto::integrations_exec::{IntegrationAnswer, IntegrationOp, IntegrationOrder, IntegrationResult, INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE};
use pill_proto::wire::{HubFrame, NodeFrame};
use pill_proto::{IntegrationProfileRow, NodeId, ProfileAuthState};
use serde_json::{json, Value};

const MCP: &str = "https://mcp.betterstack.com";
const ISSUER: &str = "https://betterstack.com";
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
    /// The MCP server speaks 2026-07-28 alone, as Supabase's does.
    stateless: AtomicBool,
    /// The scopes the server's challenge asks for (none: says none).
    scope: Mutex<Option<String>>,
    /// Each client registered, with the scopes it was registered for.
    clients: Mutex<Vec<(String, Vec<String>)>>,
    /// Clients the server has purged: refused at its authorize and token
    /// endpoints.
    purged: Mutex<Vec<String>>,
    /// It registers a loopback redirect alone, as Zoho's does for a
    /// tailnet's name.
    loopback_only: AtomicBool,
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
                if self.stateless.load(Ordering::SeqCst) {
                    let speaks = said["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"] == "2026-07-28" && request.header("mcp-protocol-version") == Some("2026-07-28") && request.header("mcp-method") == said["method"].as_str();
                    if !speaks {
                        return Vendor::json(400, json!({ "jsonrpc": "2.0", "id": said["id"], "error": { "code": -32022, "message": "Unsupported protocol version", "data": { "supported": ["2026-07-28"] } } }), &[]);
                    }
                }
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
                if self.loopback_only.load(Ordering::SeqCst) && !said["redirect_uris"].to_string().contains("http://127.0.0.1") {
                    return Vendor::json(400, json!({ "error": "invalid_redirect_uri" }), &[]);
                }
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
        revocation_endpoint: None,
        client_id: "dcr-client-1".into(),
        client_secret: None,
        auth_method: pill_plugin::integration::TokenEndpointAuthMethod::None,
        resource: MCP.into(),
        token_audiences: Vec::new(),
        allow_issuer_subdomain_audiences: false,
        allow_named_audiences: false,
        allow_resource_origin_audiences: false,
        allow_uuid_audiences: false,
        sibling_audiences: Vec::new(),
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

/// A server that speaks 2026-07-28 alone (Supabase's) is signed in to: the
/// new sign-in is proved by its list of tools, asked for with no session
/// opened, and none is ended.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_that_speaks_2026_07_28_alone_is_signed_in_to() {
    use pill_hub::{Config, Hub, ManualClock};
    let scratch = Scratch::new("bridge2-stateless");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let vendor = Arc::new(Vendor::default());
    vendor.stateless.store(true, Ordering::SeqCst);
    let flows = hub.way.remote_mcp_oauth_flows().clone();
    flows.set_transport(vendor.clone());
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.created("integration.connect", json!({ "integration_id": "better-stack" }));
    let work = member.created("integration.profile_add", json!({ "integration_id": "better-stack", "name": "Work", "slug": "work", "capability_tier": "read_only" }));

    let started = member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "better-stack", "profile_id": work, "tier": "read_only", "callback_origin": ORIGIN }))["output"].clone();
    let state = param(started["authorize_url"].as_str().unwrap(), "state");
    let (status, _) = pill_hub::remote_mcp_oauth::callback_answer(Some(&flows), &format!("/oauth/remote-mcp/callback?code=code-stateless&state={state}"));
    assert_eq!(status, 200);
    let done = member.done("integration.remote_mcp_oauth_finish", json!({ "flow_id": started["flow_id"] }))["output"].clone();
    assert_eq!((done["state"].as_str(), done["tool_count"].as_u64(), done["profile"].as_str()), (Some("done"), Some(2), Some(work.as_str())), "{done}");
    assert_eq!(profile(&hub, &work).await.unwrap().auth_state, ProfileAuthState::Ok);
    let signed: Vec<HttpRequest> = vendor.seen().into_iter().filter(|request| request.url == MCP && request.header("authorization").is_some()).collect();
    assert_eq!(signed.iter().map(|request| request.header("mcp-method")).collect::<Vec<_>>(), [None, Some("tools/list")], "refused its `initialize`, then listed");
    assert!(signed.iter().all(|request| request.method == "POST" && request.header("mcp-session-id").is_none()));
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

/// Sentry's own sign-in server: its MCP server's origin.
const SENTRY_ISSUER: &str = "https://mcp.sentry.dev";

/// The scripted vendor at Sentry's own addresses.
struct AtSentry(Arc<Vendor>);

impl Transport for AtSentry {
    async fn send(&self, mut request: HttpRequest) -> Result<HttpResponse, String> {
        // The server's address first: it starts with its issuer's.
        request.url = request.url.replace(SENTRY, MCP).replace(SENTRY_ISSUER, ISSUER);
        let there = |said: &str| said.replace(MCP, SENTRY).replace(ISSUER, SENTRY_ISSUER);
        let mut answer = self.0.send(request).await?;
        for (_, value) in &mut answer.headers {
            *value = there(value);
        }
        answer.body = there(&String::from_utf8(answer.body).unwrap()).into_bytes();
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
    node.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: wipe.id, result: IntegrationResult::ProfileWiped { removed_secrets: true, removed_profile_dir: false, left: None } })).await;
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
        revocation_endpoint: None,
        client_id: KEY_1.into(),
        client_secret: Some("byo-secret-0123456789".into()),
        auth_method: pill_plugin::integration::TokenEndpointAuthMethod::ClientSecretPost,
        resource: "https://mcp.pagerduty.com/mcp".into(),
        token_audiences: Vec::new(),
        allow_issuer_subdomain_audiences: false,
        allow_named_audiences: false,
        allow_resource_origin_audiences: false,
        allow_uuid_audiences: false,
        sibling_audiences: Vec::new(),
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
    keep_cimd_plugin_as(data, |manifest| manifest["auth"]["fields"] = fields);
}

/// [`keep_cimd_plugin`], its manifest changed first; gives its text.
fn keep_cimd_plugin_as(data: &std::path::Path, change: impl FnOnce(&mut Value)) -> String {
    let mut manifest = json!({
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
        "auth": { "flow": "remote_mcp_oauth", "fields": [], "remote_mcp_oauth": { "registration": "cimd", "cimd_url": CIMD_DOC } },
        "agent_hints": { "summary_line": "Cimd Example: search and query." },
        "permissions": { "network": ["mcp.cimd.example", "auth.cimd.example", "clients.cimd.example"] }
    });
    change(&mut manifest);
    let manifest = manifest.to_string();
    let stored = json!({
        "id": CIMD_PLUGIN,
        "node": "nod_01ARZ3NDEKTSV4RRFFQ69G5F01",
        "file": "/home/owner/cimdmcp/pill-plugin.json",
        "state": "ok",
        "from": "file",
        "manifest_sha256": pill_hub::custom_plugins::sha256_of(&manifest),
        "manifest_json": manifest.clone(),
        "added_at": 1,
        "approved_at": 2
    });
    let folder = data.join("integrations");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(pill_hub::custom_plugins::FILE), json!({ "version": 1, "plugins": [stored] }).to_string()).unwrap();
    manifest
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
    let plan = RemotePlan { integration: "dropbox".into(), server_name: None, url: DROPBOX_MCP.into(), headers: Default::default(), token_key: key.clone(), tier: pill_proto::CapabilityTier::ReadOnly, auth, tool_most: usize::MAX, read_only_tools: None, tier_tools: None };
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
    /// Whether it says it names itself in each return (RFC 9207).
    names_iss: std::sync::atomic::AtomicBool,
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
                    "code_challenge_methods_supported": ["S256"],
                    "authorization_response_iss_parameter_supported": self.names_iss.load(Ordering::SeqCst)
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

const ELEVEN_MCP: &str = "https://api.elevenlabs.io/v1/mcp";
const ELEVEN_ISSUER: &str = "https://api.us.elevenlabs.io";
const ELEVEN_CALLBACK: &str = "http://127.0.0.1:51180/";
const PILL_DOC: &str = "https://pill.dev/oauth/client.json";

/// ElevenLabs's global server as its live metadata and tokens say
/// (2026-12-26, its `AUDIT.md`): the server and its issuer on two hosts, no
/// registration, each return naming its issuer, and JWT access tokens whose
/// `aud` is `elevenlabs-api`. What it was sent is kept.
struct ElevenLabs {
    seen: Mutex<Vec<HttpRequest>>,
    minted: AtomicU32,
    /// The `iss` and `aud` of the next tokens.
    says: Mutex<(String, Value)>,
    /// The sign-in server its metadata names.
    issuer: Mutex<String>,
}

impl Default for ElevenLabs {
    fn default() -> ElevenLabs {
        ElevenLabs { seen: Mutex::default(), minted: AtomicU32::new(0), says: Mutex::new((ELEVEN_ISSUER.into(), json!("elevenlabs-api"))), issuer: Mutex::new(ELEVEN_ISSUER.into()) }
    }
}

impl ElevenLabs {
    /// The token requests it was sent, each its form.
    fn traded(&self) -> Vec<String> {
        self.seen.lock().unwrap().iter().filter(|r| r.url == format!("{ELEVEN_ISSUER}/v1/oauth/token")).map(|r| String::from_utf8(r.body.clone()).unwrap()).collect()
    }

    fn answer(&self, request: &HttpRequest) -> HttpResponse {
        use base64::Engine as _;
        const READ: &str = "user_read speech_history_read convai_read pronunciation_dictionaries_read ads_read";
        match (request.method, request.url.as_str()) {
            ("POST", ELEVEN_MCP) if request.header("authorization").is_none() => {
                HttpResponse { status: 401, headers: vec![("www-authenticate".into(), "Bearer resource_metadata=\"https://api.elevenlabs.io/.well-known/oauth-protected-resource\"".into())], body: Vec::new() }
            }
            ("POST", ELEVEN_MCP) => {
                let said: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
                match said["method"].as_str() {
                    Some("initialize") => Vendor::json(200, json!({ "jsonrpc": "2.0", "id": said["id"], "result": { "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "elevenlabs" } } }), &[]),
                    Some("tools/list") => Vendor::json(200, json!({ "jsonrpc": "2.0", "id": said["id"], "result": { "tools": [{ "name": "creative_get_guide" }] } }), &[]),
                    _ => HttpResponse { status: 202, ..HttpResponse::default() },
                }
            }
            ("GET", "https://api.elevenlabs.io/.well-known/oauth-protected-resource") => Vendor::json(200, json!({ "resource": ELEVEN_MCP, "authorization_servers": [*self.issuer.lock().unwrap()], "bearer_methods_supported": ["header"] }), &[]),
            ("GET", url) if url == format!("{ELEVEN_ISSUER}/.well-known/oauth-authorization-server") => Vendor::json(
                200,
                json!({
                    "issuer": ELEVEN_ISSUER,
                    "authorization_endpoint": "https://elevenlabs.io/app/oauth/authorize",
                    "token_endpoint": format!("{ELEVEN_ISSUER}/v1/oauth/token"),
                    "revocation_endpoint": format!("{ELEVEN_ISSUER}/v1/oauth/revoke"),
                    "code_challenge_methods_supported": ["S256"],
                    "grant_types_supported": ["authorization_code", "refresh_token"],
                    "token_endpoint_auth_methods_supported": ["none", "client_secret_post", "private_key_jwt"],
                    "client_id_metadata_document_supported": true,
                    "authorization_response_iss_parameter_supported": true
                }),
                &[],
            ),
            ("GET", PILL_DOC) => Vendor::json(
                200,
                json!({ "client_id": PILL_DOC, "client_name": "Pill", "redirect_uris": [ELEVEN_CALLBACK], "grant_types": ["authorization_code", "refresh_token"], "response_types": ["code"], "token_endpoint_auth_method": "none" }),
                &[],
            ),
            ("POST", url) if url == format!("{ELEVEN_ISSUER}/v1/oauth/token") => {
                let n = self.minted.fetch_add(1, Ordering::SeqCst) + 1;
                let (iss, aud) = self.says.lock().unwrap().clone();
                let part = |value: Value| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(value.to_string());
                let token = format!("{}.{}.c2ln", part(json!({ "alg": "ES256", "typ": "JWT" })), part(json!({ "iss": iss, "aud": aud, "scope": READ, "jti": format!("j-{n}") })));
                Vendor::json(200, json!({ "access_token": token, "token_type": "Bearer", "expires_in": 3600, "refresh_token": format!("rt-eleven-{n}"), "scope": READ }), &[])
            }
            _ => HttpResponse { status: 404, ..HttpResponse::default() },
        }
    }
}

impl Transport for ElevenLabs {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let answer = self.answer(&request);
        self.seen.lock().unwrap().push(request);
        Ok(answer)
    }
}

/// `allow_named_audiences` carried whole, from the shipped manifest through
/// start, finish, what is kept and each renewal: ElevenLabs's tokens name
/// `elevenlabs-api`, so a sign-in that lost the flag on the way would fail at
/// Connect or at its first renewal. The name counts from its own issuer
/// alone, at both; and a refused renewal keeps the refresh token rotated.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn elevenlabs_named_audience_is_taken_from_start_to_renewal() {
    use pill_hub::{Config, Hub, ManualClock};
    let scratch = Scratch::new("bridge2-elevenlabs");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let vendor = Arc::new(ElevenLabs::default());
    hub.way.remote_mcp_oauth_flows().set_transport(vendor.clone());
    let mcp = hub.way.mcp().expect("the hub's MCP servers").clone();
    mcp.set_remote_transport(vendor.clone());
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.created("integration.connect", json!({ "integration_id": "elevenlabs" }));
    let work = member.created("integration.profile_add", json!({ "integration_id": "elevenlabs", "name": "Work", "slug": "work", "capability_tier": "read_only", "fields": { "region": "global" } }));
    let key = token_key("elevenlabs", Some(&work));
    let ask = json!({ "integration_id": "elevenlabs", "profile_id": work, "tier": "read_only" });
    // Begun, and the address the browser came back at with `rest` after its code.
    let begin = |member: &mut Client, rest: &str| {
        let started = member.done("integration.remote_mcp_oauth_start", ask.clone())["output"].clone();
        let authorize = started["authorize_url"].as_str().unwrap().to_owned();
        assert!(authorize.starts_with("https://elevenlabs.io/app/oauth/authorize?"), "{authorize}");
        assert_eq!((param(&authorize, "resource").as_str(), param(&authorize, "client_id").as_str()), (ELEVEN_MCP, PILL_DOC), "{authorize}");
        json!({ "flow_id": started["flow_id"], "returned_url": format!("{ELEVEN_CALLBACK}?code=code-eleven&state={}{rest}", param(&authorize, "state")) })
    };
    const NAMED: &str = "&iss=https%3A%2F%2Fapi.us.elevenlabs.io";

    // Metadata naming a sign-in server the manifest does not: never asked.
    *vendor.issuer.lock().unwrap() = "https://login.evil.example.com".into();
    let refused = member.cmd("integration.remote_mcp_oauth_start", ask.clone()).unwrap_err().to_string();
    assert!(refused.contains("on another host than its own") && refused.contains("add `login.evil.example.com` to permissions.network"), "{refused}");
    assert!(!vendor.seen.lock().unwrap().iter().any(|r| r.url.contains("evil")), "never asked for anything");
    *vendor.issuer.lock().unwrap() = ELEVEN_ISSUER.into();

    // A return that does not name the issuer, where ElevenLabs always does:
    // its code never traded.
    let returned = begin(&mut member, "");
    let refused = member.cmd("integration.remote_mcp_oauth_finish", returned).unwrap_err().to_string();
    assert!(refused.contains("has no iss"), "{refused}");
    assert!(vendor.traded().is_empty(), "the code was traded");

    // Another issuer's token of that name, or another name: never kept.
    for (iss, aud) in [("https://api.eu.residency.elevenlabs.io", "elevenlabs-api"), (ELEVEN_ISSUER, "elevenlabs-admin")] {
        *vendor.says.lock().unwrap() = (iss.into(), json!(aud));
        let returned = begin(&mut member, NAMED);
        let refused = member.cmd("integration.remote_mcp_oauth_finish", returned).unwrap_err().to_string();
        assert!(refused.contains("another audience") && refused.contains(aud), "{iss} {aud}: {refused}");
        assert_eq!(kept(&hub, &key), None);
    }

    // ElevenLabs's own: signed in, the flag kept with it.
    *vendor.says.lock().unwrap() = (ELEVEN_ISSUER.into(), json!("elevenlabs-api"));
    let returned = begin(&mut member, NAMED);
    let done = member.done("integration.remote_mcp_oauth_finish", returned)["output"].clone();
    assert_eq!((done["state"].as_str(), done["tool_count"].as_u64()), (Some("done"), Some(1)), "{done}");
    let store = RemoteMcpTokenStore::new(hub.keys.clone());
    let first = store.load(&key).unwrap().0;
    assert!(first.allow_named_audiences && first.token_audiences == ["elevenlabs-api"], "{first:?}");
    assert_eq!(first.revocation_endpoint, Some(format!("{ELEVEN_ISSUER}/v1/oauth/revoke")), "where its metadata says, on a host the manifest names");

    // Renewed twice over, each from what the one before kept.
    let run_out = || {
        let (mut tokens, _) = store.load(&key).unwrap();
        tokens.expires_at_ms = Some(now_ms() - 1);
        store.save(&key, &tokens, now_ms()).unwrap();
    };
    let mut before = first.access_token;
    for _ in 0..2 {
        run_out();
        let renewed = mcp.fresh_sign_in(&key, &[ELEVEN_MCP], "elevenlabs", None).await.expect("renewed").access_token;
        assert!(renewed != before && kept(&hub, &key).as_deref() == Some(renewed.as_str()), "kept renewed");
        before = renewed;
    }
    let renewals: Vec<String> = vendor.traded().into_iter().filter(|form| form.contains("grant_type=refresh_token")).collect();
    assert_eq!(renewals.len(), 2);
    assert!(renewals.iter().all(|form| !form.contains("scope=") && form.contains("resource=https%3A%2F%2Fapi.elevenlabs.io%2Fv1%2Fmcp")), "{renewals:?}");

    // Another issuer's at a renewal: refused, never kept; the refresh token
    // rotated with it is, so the next one renews with no one signing in.
    *vendor.says.lock().unwrap() = ("https://api.eu.residency.elevenlabs.io".into(), json!("elevenlabs-api"));
    run_out();
    assert_eq!(mcp.fresh_sign_in(&key, &[ELEVEN_MCP], "elevenlabs", None).await.map(|_| ()), Err(pill_hub::mcp_proxy::SIGNED_OUT));
    let now = store.load(&key).unwrap().0;
    let last = format!("rt-eleven-{}", vendor.minted.load(Ordering::SeqCst));
    assert_eq!((now.access_token.as_str(), now.refresh_token.as_deref()), (before.as_str(), Some(last.as_str())));
    *vendor.says.lock().unwrap() = (ELEVEN_ISSUER.into(), json!("elevenlabs-api"));
    assert!(mcp.fresh_sign_in(&key, &[ELEVEN_MCP], "elevenlabs", None).await.is_ok());
    assert!(vendor.traded().last().unwrap().contains(&format!("refresh_token={last}")));
}

const ATTIO_MCP: &str = "https://mcp.attio.com/mcp";
const ATTIO_ISSUER: &str = "https://app.attio.com";
const ATTIO_AUDIENCE: &str = "https://mcp.attio.com";

/// Attio's server as its live metadata and tokens say (its `AUDIT.md`): the
/// server and its issuer on two sibling hosts, a public client registered,
/// and JWT access tokens whose `aud` is the root of the server's origin,
/// without `/mcp`. Their `iss` is assumed to be the discovered issuer: no
/// live token's has been read yet. What its token endpoint was sent is kept.
struct Attio {
    traded: Mutex<Vec<String>>,
    /// The `iss` and `aud` of the next tokens.
    says: Mutex<(String, Value)>,
}

impl Default for Attio {
    fn default() -> Attio {
        Attio { traded: Mutex::default(), says: Mutex::new((ATTIO_ISSUER.into(), json!(ATTIO_AUDIENCE))) }
    }
}

impl Transport for Attio {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        use base64::Engine as _;
        let said: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
        Ok(match (request.method, request.url.as_str()) {
            ("POST", ATTIO_MCP) if request.header("authorization").is_none() => HttpResponse {
                status: 401,
                headers: vec![("www-authenticate".into(), "Bearer resource_metadata=\"https://mcp.attio.com/.well-known/oauth-protected-resource\", scope=\"openid offline_access mcp\"".into())],
                body: Vec::new(),
            },
            ("POST", ATTIO_MCP) => match said["method"].as_str() {
                Some("initialize") => Vendor::json(200, json!({ "jsonrpc": "2.0", "id": said["id"], "result": { "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "attio" } } }), &[]),
                Some("tools/list") => Vendor::json(200, json!({ "jsonrpc": "2.0", "id": said["id"], "result": { "tools": [{ "name": "list-records", "annotations": { "readOnlyHint": true } }] } }), &[]),
                _ => HttpResponse { status: 202, ..HttpResponse::default() },
            },
            ("GET", "https://mcp.attio.com/.well-known/oauth-protected-resource") => {
                Vendor::json(200, json!({ "resource": ATTIO_MCP, "authorization_servers": [ATTIO_ISSUER], "scopes_supported": ["openid", "offline_access", "mcp"], "bearer_methods_supported": ["header"] }), &[])
            }
            ("GET", "https://app.attio.com/.well-known/oauth-authorization-server") => Vendor::json(
                200,
                json!({
                    "issuer": ATTIO_ISSUER,
                    "authorization_endpoint": format!("{ATTIO_ISSUER}/oidc/authorize"),
                    "token_endpoint": format!("{ATTIO_ISSUER}/oidc/token"),
                    "registration_endpoint": format!("{ATTIO_ISSUER}/oauth/register"),
                    "revocation_endpoint": format!("{ATTIO_ISSUER}/oidc/revoke"),
                    "response_types_supported": ["code"],
                    "code_challenge_methods_supported": ["S256"],
                    "token_endpoint_auth_methods_supported": ["none"]
                }),
                &[],
            ),
            ("POST", "https://app.attio.com/oauth/register") => Vendor::json(201, json!({ "client_id": "attio-dyn-1", "redirect_uris": said["redirect_uris"], "token_endpoint_auth_method": "none" }), &[]),
            ("POST", "https://app.attio.com/oidc/token") => {
                let n = {
                    let mut traded = self.traded.lock().unwrap();
                    traded.push(String::from_utf8(request.body.clone()).unwrap());
                    traded.len()
                };
                let (iss, aud) = self.says.lock().unwrap().clone();
                let part = |value: Value| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(value.to_string());
                let token = format!("{}.{}.c2ln", part(json!({ "alg": "ES256", "typ": "JWT" })), part(json!({ "iss": iss, "aud": aud, "jti": format!("j-{n}") })));
                Vendor::json(200, json!({ "access_token": token, "token_type": "Bearer", "expires_in": 3600, "refresh_token": format!("rt-attio-{n}") }), &[])
            }
            _ => HttpResponse { status: 404, ..HttpResponse::default() },
        })
    }
}

/// `allow_resource_origin_audiences` carried whole, from the shipped
/// manifest through start, finish, what is kept and each renewal: Attio's
/// tokens name the root of its server's origin. It counts from its own
/// issuer alone, at both.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn attio_resource_origin_audience_is_taken_from_start_to_renewal() {
    use pill_hub::{Config, Hub, ManualClock};
    let scratch = Scratch::new("bridge2-attio");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let vendor = Arc::new(Attio::default());
    hub.way.remote_mcp_oauth_flows().set_transport(vendor.clone());
    let mcp = hub.way.mcp().expect("the hub's MCP servers").clone();
    mcp.set_remote_transport(vendor.clone());
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.created("integration.connect", json!({ "integration_id": "attio" }));
    let work = member.created("integration.profile_add", json!({ "integration_id": "attio", "name": "Work", "slug": "work", "capability_tier": "read_only" }));
    let key = token_key("attio", Some(&work));
    let ask = json!({ "integration_id": "attio", "profile_id": work, "tier": "read_only" });
    let begin = |member: &mut Client| {
        let started = member.done("integration.remote_mcp_oauth_start", ask.clone())["output"].clone();
        let authorize = started["authorize_url"].as_str().unwrap().to_owned();
        assert!(authorize.starts_with("https://app.attio.com/oidc/authorize?"), "{authorize}");
        assert_eq!((param(&authorize, "resource").as_str(), param(&authorize, "client_id").as_str()), (ATTIO_MCP, "attio-dyn-1"), "{authorize}");
        json!({ "flow_id": started["flow_id"], "returned_url": format!("{}?code=code-attio&state={}", param(&authorize, "redirect_uri"), param(&authorize, "state")) })
    };

    // Another issuer's token of that audience, or the issuer's own for a
    // sibling path or host: never kept.
    for (iss, aud) in [("https://evil.example.com", ATTIO_AUDIENCE), (ATTIO_AUDIENCE, ATTIO_AUDIENCE), (ATTIO_ISSUER, "https://mcp.attio.com/other"), (ATTIO_ISSUER, "https://other.attio.com")] {
        *vendor.says.lock().unwrap() = (iss.into(), json!(aud));
        let returned = begin(&mut member);
        let refused = member.cmd("integration.remote_mcp_oauth_finish", returned).unwrap_err().to_string();
        assert!(refused.contains("another audience") && refused.contains(aud), "{iss} {aud}: {refused}");
        assert_eq!(kept(&hub, &key), None);
    }

    // Attio's own: signed in, the flag kept with it.
    *vendor.says.lock().unwrap() = (ATTIO_ISSUER.into(), json!(ATTIO_AUDIENCE));
    let returned = begin(&mut member);
    let done = member.done("integration.remote_mcp_oauth_finish", returned)["output"].clone();
    assert_eq!((done["state"].as_str(), done["tool_count"].as_u64()), (Some("done"), Some(1)), "{done}");
    let store = RemoteMcpTokenStore::new(hub.keys.clone());
    let first = store.load(&key).unwrap().0;
    assert!(first.allow_resource_origin_audiences && first.token_audiences == [ATTIO_AUDIENCE], "{first:?}");

    // Renewed twice over, each from what the one before kept.
    let run_out = || {
        let (mut tokens, _) = store.load(&key).unwrap();
        tokens.expires_at_ms = Some(now_ms() - 1);
        store.save(&key, &tokens, now_ms()).unwrap();
    };
    let mut before = first.access_token;
    for _ in 0..2 {
        run_out();
        let renewed = mcp.fresh_sign_in(&key, &[ATTIO_MCP], "attio", None).await.expect("renewed").access_token;
        assert!(renewed != before && kept(&hub, &key).as_deref() == Some(renewed.as_str()), "kept renewed");
        before = renewed;
    }
    let last = vendor.traded.lock().unwrap().last().unwrap().clone();
    assert!(last.contains("grant_type=refresh_token") && last.contains("resource=https%3A%2F%2Fmcp.attio.com%2Fmcp"), "{last}");

    // Another issuer's at a renewal: refused, never kept.
    *vendor.says.lock().unwrap() = ("https://evil.example.com".into(), json!(ATTIO_AUDIENCE));
    run_out();
    assert_eq!(mcp.fresh_sign_in(&key, &[ATTIO_MCP], "attio", None).await.map(|_| ()), Err(pill_hub::mcp_proxy::SIGNED_OUT));
    assert_eq!(kept(&hub, &key).as_deref(), Some(before.as_str()));
}

const DRATA_MCP: &str = "https://mcp.drata.com";
const DRATA_ISSUER: &str = "https://mcp.drata.com/auth0-proxy";
const DRATA_TOKEN: &str = "https://drata-prod.us.auth0.com/oauth/token";
const DRATA_PIN: &str = "https://drata-prod.us.auth0.com/";
const DRATA_AUDIENCE: &str = "https://mcp-us.drata.com";

/// A token endpoint of Drata's shape: each refresh gives a JWT that says
/// what it is told to.
struct DrataTokens {
    minted: AtomicU32,
    /// The next token's claims, but for its `jti`.
    says: Mutex<Value>,
}

impl Transport for DrataTokens {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        use base64::Engine as _;
        if (request.method, request.url.as_str()) != ("POST", DRATA_TOKEN) {
            return Ok(HttpResponse { status: 404, ..HttpResponse::default() });
        }
        let n = self.minted.fetch_add(1, Ordering::SeqCst) + 1;
        let mut claims = self.says.lock().unwrap().clone();
        claims["jti"] = json!(format!("j-{n}"));
        let part = |value: Value| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(value.to_string());
        let token = format!("{}.{}.c2ln", part(json!({ "alg": "RS256", "typ": "JWT" })), part(claims));
        Ok(Vendor::json(200, json!({ "access_token": token, "token_type": "Bearer", "expires_in": 3600, "refresh_token": format!("rt-drata-{n}") }), &[]))
    }
}

/// A built-in's `sibling_audiences` are kept with its sign-in and held again
/// at every refresh of the hub's own: the region's audience from the
/// discovered issuer or the pinned one renews, and nothing else does. One
/// kept before the list was, renews with none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_kept_sibling_audience_is_held_again_at_every_refresh() {
    use pill_hub::{Config, Hub, ManualClock};
    use pill_plugin::integration::SiblingAudience;
    let scratch = Scratch::new("bridge2-siblings");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let vendor = Arc::new(DrataTokens { minted: AtomicU32::new(0), says: Mutex::new(Value::Null) });
    let mcp = hub.way.mcp().expect("the hub's MCP servers").clone();
    mcp.set_remote_transport(vendor.clone());
    let store = RemoteMcpTokenStore::new(hub.keys.clone());
    let key = token_key("drata", None);
    let pair = |resource: &str, audience: &str, issuer: &str| SiblingAudience { resource: resource.into(), audience: audience.into(), issuer: Some(issuer.into()) };
    let signed_in = pill_hub::remote_mcp::RemoteMcpTokens {
        access_token: "at-drata-0123456789".into(),
        refresh_token: Some("rt-drata-0".into()),
        expires_at_ms: Some(now_ms() - 1),
        token_type: "Bearer".into(),
        granted_scope: Default::default(),
        signed_in_scopes: Vec::new(),
        issuer: DRATA_ISSUER.into(),
        token_endpoint: DRATA_TOKEN.into(),
        revocation_endpoint: None,
        client_id: "dcr-drata-1".into(),
        client_secret: None,
        auth_method: pill_plugin::integration::TokenEndpointAuthMethod::None,
        resource: DRATA_MCP.into(),
        token_audiences: Vec::new(),
        allow_issuer_subdomain_audiences: false,
        allow_named_audiences: false,
        allow_resource_origin_audiences: false,
        allow_uuid_audiences: false,
        sibling_audiences: vec![pair(DRATA_MCP, DRATA_AUDIENCE, DRATA_PIN), pair("https://mcp-euc1.drata.com", "https://mcp-eu.drata.com", "https://drata-prod.eu.auth0.com/")],
        registered_redirect: None,
        registered_scopes: Vec::new(),
        bundle_resources: Vec::new(),
        confidential: None,
    };
    let run_out = || {
        let (mut tokens, _) = store.load(&key).unwrap();
        tokens.expires_at_ms = Some(now_ms() - 1);
        store.save(&key, &tokens, now_ms()).unwrap();
    };
    store.save(&key, &signed_in, now_ms()).unwrap();

    // Twice over from each issuer that counts, each from what the one
    // before kept.
    let mut before = signed_in.access_token.clone();
    for iss in [DRATA_PIN, DRATA_ISSUER, DRATA_PIN, DRATA_ISSUER] {
        *vendor.says.lock().unwrap() = json!({ "iss": iss, "aud": [DRATA_AUDIENCE, "https://drata-prod.us.auth0.com/userinfo"] });
        run_out();
        let renewed = mcp.fresh_sign_in(&key, &[DRATA_MCP], "drata", None).await.unwrap_or_else(|why| panic!("{iss}: {why}")).access_token;
        assert!(renewed != before && kept(&hub, &key).as_deref() == Some(renewed.as_str()), "{iss}: kept renewed");
        assert_eq!(store.load(&key).unwrap().0.sibling_audiences, signed_in.sibling_audiences, "{iss}: and its list with it");
        before = renewed;
    }

    // Another issuer's, its pin respelled, none at all, another region's
    // audience or issuer, a host the list does not name: never kept.
    for says in [
        json!({ "iss": "https://evil.us.auth0.com/", "aud": DRATA_AUDIENCE }),
        json!({ "iss": "https://drata-prod.us.auth0.com", "aud": DRATA_AUDIENCE }),
        json!({ "iss": "https://drata-prod.eu.auth0.com/", "aud": DRATA_AUDIENCE }),
        json!({ "aud": DRATA_AUDIENCE }),
        json!({ "iss": DRATA_PIN, "aud": "https://mcp-eu.drata.com" }),
        json!({ "iss": "https://drata-prod.eu.auth0.com/", "aud": "https://mcp-eu.drata.com" }),
        json!({ "iss": DRATA_PIN, "aud": "https://app.drata.com" }),
        json!({ "iss": DRATA_PIN, "aud": "https://mcp-us.drata.com.evil.com" }),
    ] {
        *vendor.says.lock().unwrap() = says.clone();
        run_out();
        assert_eq!(mcp.fresh_sign_in(&key, &[DRATA_MCP], "drata", None).await.map(|_| ()), Err(pill_hub::mcp_proxy::SIGNED_OUT), "{says}");
        assert_eq!(kept(&hub, &key).as_deref(), Some(before.as_str()), "{says}: never kept");
    }

    // The token endpoint no longer on the pin's origin: the pin counts for
    // nothing, and a sign-in kept with no list takes no sibling.
    let ours = json!({ "iss": DRATA_PIN, "aud": DRATA_AUDIENCE });
    *vendor.says.lock().unwrap() = ours;
    let moved = pill_hub::remote_mcp::RemoteMcpTokens { sibling_audiences: vec![pair(DRATA_MCP, DRATA_AUDIENCE, "https://other.us.auth0.com/")], ..signed_in.clone() };
    let mut old = serde_json::to_value(&signed_in).unwrap();
    assert!(old.as_object_mut().unwrap().remove("sibling_audiences").is_some());
    let old: pill_hub::remote_mcp::RemoteMcpTokens = serde_json::from_value(old).unwrap();
    assert!(old.sibling_audiences.is_empty());
    for tokens in [moved, old] {
        store.save(&key, &tokens, now_ms()).unwrap();
        assert_eq!(mcp.fresh_sign_in(&key, &[DRATA_MCP], "drata", None).await.map(|_| ()), Err(pill_hub::mcp_proxy::SIGNED_OUT), "{:?}", tokens.sibling_audiences);
        assert_eq!(kept(&hub, &key).as_deref(), Some(tokens.access_token.as_str()));
    }
    // The list back, it renews: nothing else stood in its way.
    store.save(&key, &signed_in, now_ms()).unwrap();
    assert!(mcp.fresh_sign_in(&key, &[DRATA_MCP], "drata", None).await.is_ok());
}

/// Each region of Drata as its manifest ships it: the profile's `region`, its
/// server's origin, the audience of its tokens and the Auth0 tenant that
/// mints them, whose issuer is that address and a slash.
const DRATA_REGIONS: [[&str; 4]; 3] = [
    ["us", DRATA_MCP, DRATA_AUDIENCE, "https://drata-prod.us.auth0.com"],
    ["eu", "https://mcp-euc1.drata.com", "https://mcp-eu.drata.com", "https://drata-prod.eu.auth0.com"],
    ["apac", "https://mcp-apse2.drata.com", "https://mcp-apac.drata.com", "https://drata-prod.au.auth0.com"],
];

/// Drata's servers as read live, signed out (2027-01-01, its `AUDIT.md`):
/// `/mcp` sends on to `/mcp/`, whose challenge names no metadata; only the
/// root of each well-known address answers; the issuer is a proxy on the
/// server's own host, read at its own OpenID address alone, with its tokens
/// and registration at Auth0; and a public client is given a secret all the
/// same. Its tokens' claims are assumed from what each sign-in asks for: no
/// live token's have been read yet. What it was sent is kept.
struct Drata {
    seen: Mutex<Vec<HttpRequest>>,
    /// The next token's claims, but for its `jti`.
    says: Mutex<Value>,
}

impl Drata {
    /// The token requests it was sent, each its address and its form.
    fn traded(&self) -> Vec<(String, String)> {
        self.seen.lock().unwrap().iter().filter(|r| r.url.ends_with("/oauth/token")).map(|r| (r.url.clone(), String::from_utf8(r.body.clone()).unwrap())).collect()
    }

    fn answer(&self, request: &HttpRequest) -> HttpResponse {
        use base64::Engine as _;
        let missing = HttpResponse { status: 404, ..HttpResponse::default() };
        let Some([region, origin, _, auth0]) = DRATA_REGIONS.into_iter().find(|[_, origin, _, auth0]| [origin, auth0].iter().any(|base| request.url.starts_with(&format!("{base}/")))) else { return missing };
        let said: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
        let at = request.url.strip_prefix(origin).or_else(|| request.url.strip_prefix(auth0)).unwrap();
        match (request.method, at) {
            ("POST", "/mcp") => HttpResponse { status: 307, headers: vec![("location".into(), format!("{origin}/mcp/"))], body: Vec::new() },
            ("POST", "/mcp/") if request.header("authorization").is_none() => HttpResponse { status: 401, headers: vec![("www-authenticate".into(), "Bearer realm=\"drata-mcp\"".into())], body: Vec::new() },
            ("POST", "/mcp/") => match said["method"].as_str() {
                Some("initialize") => Vendor::json(200, json!({ "jsonrpc": "2.0", "id": said["id"], "result": { "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "drata" } } }), &[]),
                Some("tools/list") => Vendor::json(200, json!({ "jsonrpc": "2.0", "id": said["id"], "result": { "tools": [{ "name": "a_read", "annotations": { "readOnlyHint": true } }] } }), &[]),
                _ => HttpResponse { status: 202, ..HttpResponse::default() },
            },
            ("GET", "/.well-known/oauth-protected-resource") => {
                Vendor::json(200, json!({ "resource": origin, "authorization_servers": [format!("{origin}/auth0-proxy")], "scopes_supported": ["read:control", "update:control"], "bearer_methods_supported": ["header"] }), &[])
            }
            ("GET", "/auth0-proxy/.well-known/openid-configuration") => Vendor::json(
                200,
                json!({
                    "issuer": format!("{origin}/auth0-proxy"),
                    "authorization_endpoint": format!("{origin}/auth0-proxy/authorize"),
                    "token_endpoint": format!("{auth0}/oauth/token"),
                    "registration_endpoint": format!("{auth0}/oidc/register"),
                    "revocation_endpoint": format!("{auth0}/oauth/revoke"),
                    "response_types_supported": ["code"],
                    "code_challenge_methods_supported": ["S256"],
                    "token_endpoint_auth_methods_supported": ["client_secret_basic", "client_secret_post", "private_key_jwt", "none"]
                }),
                &[],
            ),
            ("POST", "/oidc/register") => {
                Vendor::json(201, json!({ "client_id": format!("drata-dyn-{region}"), "client_secret": "secret-never-sent", "redirect_uris": said["redirect_uris"], "token_endpoint_auth_method": "none" }), &[])
            }
            ("POST", "/oauth/token") => {
                let n = self.traded().len() + 1;
                let mut claims = self.says.lock().unwrap().clone();
                claims["jti"] = json!(format!("j-{n}"));
                let part = |value: Value| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(value.to_string());
                let token = format!("{}.{}.c2ln", part(json!({ "alg": "RS256", "typ": "JWT" })), part(claims));
                Vendor::json(200, json!({ "access_token": token, "token_type": "Bearer", "expires_in": 3600, "refresh_token": format!("rt-drata-{n}") }), &[])
            }
            _ => missing,
        }
    }
}

impl Transport for Drata {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let answer = self.answer(&request);
        self.seen.lock().unwrap().push(request);
        Ok(answer)
    }
}

/// `sibling_audiences` carried whole, from the shipped manifest through
/// start, finish, what is kept and each renewal, in every region: Drata's
/// tokens name an audience beside the server and Auth0's own issuer, so a
/// sign-in that lost the list on the way would fail at Connect or at its
/// first renewal. Another region's audience or issuer counts at neither.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn drata_as_shipped_signs_in_and_renews_in_every_region() {
    use pill_hub::{Config, Hub, ManualClock};
    use pill_plugin::integration::SiblingAudience;
    let scratch = Scratch::new("bridge2-drata");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let vendor = Arc::new(Drata { seen: Mutex::default(), says: Mutex::new(Value::Null) });
    hub.way.remote_mcp_oauth_flows().set_transport(vendor.clone());
    let mcp = hub.way.mcp().expect("the hub's MCP servers").clone();
    mcp.set_remote_transport(vendor.clone());
    let store = RemoteMcpTokenStore::new(hub.keys.clone());
    let shipped = DRATA_REGIONS.map(|[_, origin, audience, auth0]| SiblingAudience { resource: origin.into(), audience: audience.into(), issuer: Some(format!("{auth0}/")) });
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    // Held back until a live sign-in has been seen: no new connection, no
    // sign-in ahead of one, and one made before signs in and renews all the
    // same.
    let refused = member.cmd("integration.connect", json!({ "integration_id": "drata" })).unwrap_err().to_string();
    assert!(refused.contains("is not offered yet"), "{refused}");
    let refused = member.cmd("integration.remote_mcp_oauth_start", json!({ "integration_id": "drata", "fields": { "region": "us" }, "tier": "read_only" })).unwrap_err().to_string();
    assert!(refused.contains("is not offered yet"), "{refused}");
    assert!(vendor.seen.lock().unwrap().is_empty(), "its vendor is asked for nothing");
    let node = "nod_01JD0000000000000000000074";
    member.done("node.pair", json!({ "id": node, "name": "Studio server", "public_key": pill_hub::keys::digest("the-key-of-the-studio") }));
    connected_before(&hub, "drata", node).await;

    for (i, [region, origin, audience, auth0]) in DRATA_REGIONS.into_iter().enumerate() {
        let [_, _, other_audience, other_auth0] = DRATA_REGIONS[(i + 1) % DRATA_REGIONS.len()];
        let (url, pin, other_pin) = (format!("{origin}/mcp/"), format!("{auth0}/"), format!("{other_auth0}/"));
        let ours = json!({ "iss": pin, "aud": [audience, format!("{auth0}/userinfo")] });
        // Its audience from another region's issuer, the pin without its
        // slash, another tenant or no one; and another region's audience,
        // from its own issuer or that region's.
        let never = [
            json!({ "iss": other_pin, "aud": audience }),
            json!({ "iss": auth0, "aud": audience }),
            json!({ "iss": "https://evil.us.auth0.com/", "aud": audience }),
            json!({ "aud": audience }),
            json!({ "iss": pin, "aud": other_audience }),
            json!({ "iss": other_pin, "aud": other_audience }),
        ];
        let profile = member.created("integration.profile_add", json!({ "integration_id": "drata", "name": region, "slug": region, "capability_tier": "read_only", "fields": { "region": region } }));
        let key = token_key("drata", Some(&profile));
        let ask = json!({ "integration_id": "drata", "profile_id": profile, "tier": "read_only" });
        // Begun, and the address the browser came back at with `rest` after its state.
        let begin = |member: &mut Client, rest: &str| {
            let started = member.done("integration.remote_mcp_oauth_start", ask.clone())["output"].clone();
            let authorize = started["authorize_url"].as_str().unwrap().to_owned();
            assert!(authorize.starts_with(&format!("{origin}/auth0-proxy/authorize?")), "{authorize}");
            assert_eq!((param(&authorize, "resource"), param(&authorize, "client_id")), (origin.to_owned(), format!("drata-dyn-{region}")), "{authorize}");
            json!({ "flow_id": started["flow_id"], "returned_url": format!("{}?code=code-drata&state={}{rest}", param(&authorize, "redirect_uri"), param(&authorize, "state")) })
        };

        // A return naming an issuer is held to the one discovered, never to
        // the pin, which is for tokens alone: its code never traded.
        let before = vendor.traded().len();
        let returned = begin(&mut member, &format!("&iss={}", pin.replace(':', "%3A").replace('/', "%2F")));
        let refused = member.cmd("integration.remote_mcp_oauth_finish", returned).unwrap_err().to_string();
        assert!(refused.contains("its iss differs"), "{region}: {refused}");
        assert_eq!(vendor.traded().len(), before, "{region}: the code was traded");

        for says in &never {
            *vendor.says.lock().unwrap() = says.clone();
            let returned = begin(&mut member, "");
            let refused = member.cmd("integration.remote_mcp_oauth_finish", returned).unwrap_err().to_string();
            assert!(refused.contains("another audience"), "{region} {says}: {refused}");
            assert_eq!(kept(&hub, &key), None, "{region} {says}");
        }

        // Drata's own, its return naming no issuer: signed in, the list kept
        // with it as shipped.
        *vendor.says.lock().unwrap() = ours.clone();
        let returned = begin(&mut member, "");
        let done = member.done("integration.remote_mcp_oauth_finish", returned)["output"].clone();
        assert_eq!((done["state"].as_str(), done["tool_count"].as_u64()), (Some("done"), Some(1)), "{region}: {done}");
        let first = store.load(&key).unwrap().0;
        assert_eq!(first.sibling_audiences, shipped, "{region}");
        assert!(first.token_audiences.is_empty(), "{region}: {:?}", first.token_audiences);
        assert_eq!((first.issuer, first.resource), (format!("{origin}/auth0-proxy"), origin.to_owned()), "{region}");

        // Renewed twice over, each from what the one before kept.
        let run_out = || {
            let (mut tokens, _) = store.load(&key).unwrap();
            tokens.expires_at_ms = Some(now_ms() - 1);
            store.save(&key, &tokens, now_ms()).unwrap();
        };
        let mut before = first.access_token;
        for _ in 0..2 {
            run_out();
            let renewed = mcp.fresh_sign_in(&key, &[&url], "drata", None).await.unwrap_or_else(|why| panic!("{region}: {why}")).access_token;
            assert!(renewed != before && kept(&hub, &key).as_deref() == Some(renewed.as_str()), "{region}: kept renewed");
            assert_eq!(store.load(&key).unwrap().0.sibling_audiences, shipped, "{region}: and its list with it");
            before = renewed;
        }
        let (asked, form) = vendor.traded().last().unwrap().clone();
        assert!(asked == format!("{auth0}/oauth/token") && form.contains("grant_type=refresh_token"), "{region}: {asked} {form}");

        // The same tokens at a renewal: refused, the one before kept.
        for says in &never {
            *vendor.says.lock().unwrap() = says.clone();
            run_out();
            assert_eq!(mcp.fresh_sign_in(&key, &[&url], "drata", None).await.map(|_| ()), Err(pill_hub::mcp_proxy::SIGNED_OUT), "{region} {says}");
            assert_eq!(kept(&hub, &key).as_deref(), Some(before.as_str()), "{region} {says}: never kept");
        }
        // Its own again: nothing else stood in its way.
        *vendor.says.lock().unwrap() = ours;
        assert!(mcp.fresh_sign_in(&key, &[&url], "drata", None).await.is_ok(), "{region}");
    }

    assert!(vendor.traded().iter().all(|(_, form)| !form.contains("secret-never-sent")), "a public client sends no secret");
    let network = &pill_hub::integrations::catalog().iter().find(|entry| entry.id == "drata").expect("Drata ships").manifest.permissions;
    for request in vendor.seen.lock().unwrap().iter() {
        let host = request.url.trim_start_matches("https://").split('/').next().unwrap();
        assert!(network.allows(host) && !request.url.ends_with("/mcp"), "never sent: {}", request.url);
    }
}

/// A plugin of the owner's that lists `sibling_audiences` is never one the
/// hub signs in, though it was kept as approved: the same plugin without
/// them is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_plugin_of_the_owners_never_lists_a_sibling_audience() {
    use pill_hub::{Config, Hub, ManualClock};
    for (name, built_in, listed) in [("plain", false, false), ("listed", false, true), ("spoofed", true, true)] {
        let scratch = Scratch::new(&format!("bridge2-sibling-{name}"));
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let text = keep_cimd_plugin_as(&data, |manifest| {
            if built_in {
                manifest["built_in"] = json!(true);
                manifest["setup_url"] = json!("https://cimd.example/docs");
            }
            if listed {
                manifest["auth"]["remote_mcp_oauth"]["sibling_audiences"] = json!([{ "resource": CIMD_MCP, "audience": "https://clients.cimd.example", "issuer": CIMD_ISSUER }]);
            }
        });
        let read = pill_hub::custom_plugins::custom_entry(&text, pill_hub::integrations::catalog());
        assert_eq!(read.is_ok(), !listed, "{name}");
        if let Err(why) = read {
            assert!(why.contains("sibling_audiences is a built-in's alone"), "{name}: {why}");
        }

        let clock = Arc::new(ManualClock::at(now_ms()));
        let mut config = Config::at(&data);
        config.tick_ms = 50;
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
        let hub = Hub::start(config, clock.clone()).await.unwrap();
        let vendor = Arc::new(CimdVendor::listing(&[PASTE]));
        let flows = hub.way.remote_mcp_oauth_flows().clone();
        flows.set_transport(vendor.clone());
        let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        assert_eq!(member.cmd("integration.connect", json!({ "integration_id": CIMD_PLUGIN })).is_ok(), !listed, "{name}");
        let started = member.cmd("integration.remote_mcp_oauth_start", json!({ "integration_id": CIMD_PLUGIN }));
        assert_eq!(started.is_ok(), !listed, "{name}: {started:?}");
        assert_eq!((flows.is_empty(), vendor.seen().is_empty()), (listed, listed), "{name}: no flow, and nothing asked of its server");
    }
}

const ATLASSIAN_MCP: &str = "https://mcp.atlassian.com/v2/mcp";
const ATLASSIAN_ISSUER: &str = "https://auth.atlassian.com/VCeDsk8ZHncYF1g234fKtc4lNipbBhu3";
const ATLASSIAN_ROOT: &str = "https://auth.atlassian.com";

/// Atlassian's server as its live metadata and tokens say (Jira's and
/// Confluence's `AUDIT.md`): an issuer with a path, a token endpoint outside
/// it, a public client registered, and JWT access tokens whose `aud` is the
/// client's ID and the member's site by product, never the server. Which
/// `iss` they name has not been read yet: the issuer's or its host's root.
#[derive(Default)]
struct Atlassian {
    traded: Mutex<Vec<String>>,
    /// The `iss` and `aud` of the next tokens.
    says: Mutex<(String, Value)>,
}

impl Transport for Atlassian {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        use base64::Engine as _;
        let said: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
        Ok(match (request.method, request.url.as_str()) {
            ("POST", ATLASSIAN_MCP) if request.header("authorization").is_none() => HttpResponse {
                status: 401,
                headers: vec![("www-authenticate".into(), "Bearer resource_metadata=\"https://mcp.atlassian.com/.well-known/oauth-protected-resource/v2/mcp\"".into())],
                body: Vec::new(),
            },
            ("POST", ATLASSIAN_MCP) => match said["method"].as_str() {
                Some("initialize") => Vendor::json(200, json!({ "jsonrpc": "2.0", "id": said["id"], "result": { "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "atlassian" } } }), &[]),
                Some("tools/list") => Vendor::json(200, json!({ "jsonrpc": "2.0", "id": said["id"], "result": { "tools": [{ "name": "getAccessibleAtlassianResources", "annotations": { "readOnlyHint": true } }] } }), &[]),
                _ => HttpResponse { status: 202, ..HttpResponse::default() },
            },
            ("GET", "https://mcp.atlassian.com/.well-known/oauth-protected-resource/v2/mcp") => Vendor::json(200, json!({ "resource": ATLASSIAN_MCP, "authorization_servers": [ATLASSIAN_ISSUER], "bearer_methods_supported": ["header"] }), &[]),
            ("GET", "https://auth.atlassian.com/.well-known/oauth-authorization-server/VCeDsk8ZHncYF1g234fKtc4lNipbBhu3") => Vendor::json(
                200,
                json!({
                    "issuer": ATLASSIAN_ISSUER,
                    "authorization_endpoint": format!("{ATLASSIAN_ROOT}/authorize"),
                    "token_endpoint": format!("{ATLASSIAN_ROOT}/oauth/token"),
                    "registration_endpoint": format!("{ATLASSIAN_ISSUER}/dcr/register"),
                    "response_types_supported": ["code"],
                    "code_challenge_methods_supported": ["S256"],
                    "token_endpoint_auth_methods_supported": ["none", "client_secret_post", "client_secret_basic", "private_key_jwt"]
                }),
                &[],
            ),
            ("POST", "https://auth.atlassian.com/VCeDsk8ZHncYF1g234fKtc4lNipbBhu3/dcr/register") => Vendor::json(201, json!({ "client_id": "atlassian-dyn-1", "redirect_uris": said["redirect_uris"], "token_endpoint_auth_method": "none" }), &[]),
            ("POST", "https://auth.atlassian.com/oauth/token") => {
                let n = {
                    let mut traded = self.traded.lock().unwrap();
                    traded.push(String::from_utf8(request.body.clone()).unwrap());
                    traded.len()
                };
                let (iss, aud) = self.says.lock().unwrap().clone();
                let part = |value: Value| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(value.to_string());
                let token = format!("{}.{}.c2ln", part(json!({ "alg": "RS256", "typ": "JWT" })), part(json!({ "iss": iss, "aud": aud, "jti": format!("j-{n}") })));
                Vendor::json(200, json!({ "access_token": token, "token_type": "Bearer", "expires_in": 3600, "refresh_token": format!("rt-atlassian-{n}") }), &[])
            }
            _ => HttpResponse { status: 404, ..HttpResponse::default() },
        })
    }
}

/// `allow_uuid_audiences` carried whole, from the shipped manifests through
/// start, finish, what is kept and each renewal: Atlassian's tokens name the
/// member's site. It counts for the products listed alone, from its own
/// issuer or that issuer's root, at both.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn atlassian_site_audiences_are_taken_from_start_to_renewal() {
    use pill_hub::{Config, Hub, ManualClock};
    let scratch = Scratch::new("bridge2-atlassian");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let vendor = Arc::new(Atlassian::default());
    hub.way.remote_mcp_oauth_flows().set_transport(vendor.clone());
    let mcp = hub.way.mcp().expect("the hub's MCP servers").clone();
    mcp.set_remote_transport(vendor.clone());
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let store = RemoteMcpTokenStore::new(hub.keys.clone());
    let site = |product: &str| format!("ari:cloud:{product}::site/0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9");
    // As seen live, for either product.
    let live = json!(["atlassian-dyn-1", site("rovo"), site("jira")]);
    for (integration, other, iss) in [("jira", "confluence", ATLASSIAN_ISSUER), ("confluence", "jira", ATLASSIAN_ROOT)] {
        member.created("integration.connect", json!({ "integration_id": integration }));
        let work = member.created("integration.profile_add", json!({ "integration_id": integration, "name": "Work", "slug": "work", "capability_tier": "read_only" }));
        let key = token_key(integration, Some(&work));
        let ask = json!({ "integration_id": integration, "profile_id": work, "tier": "read_only" });
        let begin = |member: &mut Client| {
            let started = member.done("integration.remote_mcp_oauth_start", ask.clone())["output"].clone();
            let authorize = started["authorize_url"].as_str().unwrap().to_owned();
            assert!(authorize.starts_with("https://auth.atlassian.com/authorize?"), "{authorize}");
            assert_eq!((param(&authorize, "resource").as_str(), param(&authorize, "client_id").as_str()), (ATLASSIAN_MCP, "atlassian-dyn-1"), "{authorize}");
            json!({ "flow_id": started["flow_id"], "returned_url": format!("{}?code=code-atlassian&state={}", param(&authorize, "redirect_uri"), param(&authorize, "state")) })
        };

        // Another issuer's token, or the issuer's own for the other product
        // alone or for no whole UUID: never kept.
        for (iss, aud) in [
            ("https://evil.example.com", live.clone()),
            ("https://auth.atlassian.com/other", live.clone()),
            (iss, json!(["atlassian-dyn-1", site(other)])),
            (iss, json!(["atlassian-dyn-1", format!("{}/x", site(integration))])),
        ] {
            *vendor.says.lock().unwrap() = (iss.into(), aud.clone());
            let returned = begin(&mut member);
            let refused = member.cmd("integration.remote_mcp_oauth_finish", returned).unwrap_err().to_string();
            assert!(refused.contains("another audience"), "{integration} {iss} {aud}: {refused}");
            assert_eq!(kept(&hub, &key), None);
        }

        // Atlassian's own: signed in, the flag kept with it.
        *vendor.says.lock().unwrap() = (iss.into(), live.clone());
        let returned = begin(&mut member);
        let done = member.done("integration.remote_mcp_oauth_finish", returned)["output"].clone();
        assert_eq!((done["state"].as_str(), done["tool_count"].as_u64()), (Some("done"), Some(1)), "{done}");
        let first = store.load(&key).unwrap().0;
        assert!(first.allow_uuid_audiences, "{first:?}");
        assert_eq!(first.token_audiences, ["ari:cloud:rovo::site/{uuid}".to_owned(), format!("ari:cloud:{integration}::site/{{uuid}}")]);

        // Renewed twice over, each from what the one before kept.
        let run_out = || {
            let (mut tokens, _) = store.load(&key).unwrap();
            tokens.expires_at_ms = Some(now_ms() - 1);
            store.save(&key, &tokens, now_ms()).unwrap();
        };
        let mut before = first.access_token;
        for _ in 0..2 {
            run_out();
            let renewed = mcp.fresh_sign_in(&key, &[ATLASSIAN_MCP], integration, None).await.expect("renewed").access_token;
            assert!(renewed != before && kept(&hub, &key).as_deref() == Some(renewed.as_str()), "kept renewed");
            before = renewed;
        }
        let last = vendor.traded.lock().unwrap().last().unwrap().clone();
        assert!(last.contains("grant_type=refresh_token") && last.contains("resource=https%3A%2F%2Fmcp.atlassian.com%2Fv2%2Fmcp"), "{last}");

        // Another issuer's at a renewal: refused, never kept.
        *vendor.says.lock().unwrap() = ("https://evil.example.com".into(), live.clone());
        run_out();
        assert_eq!(mcp.fresh_sign_in(&key, &[ATLASSIAN_MCP], integration, None).await.map(|_| ()), Err(pill_hub::mcp_proxy::SIGNED_OUT));
        assert_eq!(kept(&hub, &key).as_deref(), Some(before.as_str()));
    }
}

/// `itm_01MASTNR3NB76FK9M3RH3V4EF9`: a client the member made is sent the one
/// address the sheet showed them, by how their screen is connected: the hub's
/// own callback on a public name; the app's own page where that name is one no
/// vendor takes (`https://hub.tail`), or there is none; else its manifest's
/// loopback address. The page's return is finished whole, `iss` with it, and
/// refused without it where the server says it names itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_own_client_comes_back_by_the_route_its_screen_is_connected_by() {
    use pill_hub::{Config, Hub, ManualClock};
    const SECRET: &str = "the-apps-secret-0123456789";
    const LOOPBACK: &str = "http://localhost:51134/callback";
    const PAGE: &str = "https://app.pill.link/oauth/callback";
    const APP: &str = "https://app.pill.link";
    for offered in [true, false] {
        let scratch = Scratch::new(if offered { "bridge2-routes" } else { "bridge2-routes-off" });
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(ManualClock::at(now_ms()));
        let mut config = Config::at(&data);
        config.tick_ms = 50;
        config.features_override = (!offered).then(|| "-oauth_loopback_capture".to_owned());
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
        let hub = Hub::start(config, clock.clone()).await.unwrap();
        let vendor = Arc::new(Tenants::default());
        vendor.names_iss.store(true, Ordering::SeqCst);
        hub.way.remote_mcp_oauth_flows().set_transport(vendor.clone());
        let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        member.created("integration.connect", json!({ "integration_id": "bamboohr" }));
        let work = member.created("integration.profile_add", json!({ "integration_id": "bamboohr", "name": "Work", "slug": "work", "capability_tier": "read_only", "fields": { "subdomain": "acme", "client_id": "the-app" } }));
        let key = token_key("bamboohr", Some(&work));
        let mut start = |more: Value| {
            let mut args = json!({ "integration_id": "bamboohr", "profile_id": work, "secrets": { "client_secret": SECRET }, "connected_redirect": true });
            args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            let started = member.done("integration.remote_mcp_oauth_start", args)["output"].clone();
            let authorize = started["authorize_url"].as_str().unwrap().to_owned();
            assert_eq!(started["redirect_uri"].as_str(), Some(param(&authorize, "redirect_uri").as_str()), "shown as it is sent");
            (started["callback_mode"].as_str().unwrap().to_owned(), param(&authorize, "redirect_uri"), started["flow_id"].clone(), param(&authorize, "state"))
        };
        let page = if offered { ("bounce", PAGE) } else { ("paste", LOOPBACK) };
        for (what, more, (mode, uri)) in [
            ("a public name", json!({ "callback_origin": "https://hub.example.com", "bounce_origin": APP }), ("hub", "https://hub.example.com/oauth/remote-mcp/callback")),
            ("a tailnet's public name", json!({ "callback_origin": "https://studio.fox-bear.ts.net" }), ("hub", "https://studio.fox-bear.ts.net/oauth/remote-mcp/callback")),
            ("this machine", json!({ "callback_origin": "http://127.0.0.1:8790" }), ("hub", "http://localhost:8790/oauth/remote-mcp/callback")),
            ("a private name", json!({ "callback_origin": "https://hub.tail", "bounce_origin": APP }), page),
            ("no line of its own", json!({ "bounce_origin": APP }), page),
            ("a private name, and no page to come back to", json!({ "callback_origin": "https://hub.tail" }), ("paste", LOOPBACK)),
            ("another's page", json!({ "bounce_origin": "https://evil.example.com" }), ("paste", LOOPBACK)),
            ("nothing said", json!({}), ("paste", LOOPBACK)),
        ] {
            let (said, sent, ..) = start(more);
            assert_eq!((said.as_str(), sent.as_str()), (mode, uri), "{what}, offered: {offered}");
        }
        if !offered {
            continue;
        }
        // The page's return, as the browser sent it: without `iss` refused,
        // and with it finished, traded for the very address it was sent.
        let (.., flow, state) = start(json!({ "callback_origin": "https://hub.tail", "bounce_origin": APP }));
        let refused = member.cmd("integration.remote_mcp_oauth_finish", json!({ "flow_id": flow, "returned_url": format!("{PAGE}?code=code-one&state={state}") })).unwrap_err().to_string();
        assert!(!refused.contains("code-one") && !refused.contains(&state), "{refused}");
        assert_eq!(kept(&hub, &key), None, "{refused}");
        let mut args = json!({ "integration_id": "bamboohr", "profile_id": work, "secrets": { "client_secret": SECRET }, "bounce_origin": APP, "connected_redirect": true });
        let started = member.done("integration.remote_mcp_oauth_start", args.take())["output"].clone();
        let state = param(started["authorize_url"].as_str().unwrap(), "state");
        let done = member.done("integration.remote_mcp_oauth_finish", json!({ "flow_id": started["flow_id"], "returned_url": format!("{PAGE}?code=code%2Ftwo&state={state}&iss=https%3A%2F%2Facme.bamboohr.com") }))["output"].clone();
        assert_eq!(done["state"], "done", "{done}");
        assert_eq!(kept(&hub, &key).as_deref(), Some("at-acme.bamboohr.com"));
        let traded = vendor.sent_to("acme.bamboohr.com").into_iter().rfind(|sent| sent.contains("grant_type=authorization_code")).unwrap();
        assert!(traded.contains("code=code%2Ftwo") && traded.contains("redirect_uri=https%3A%2F%2Fapp.pill.link%2Foauth%2Fcallback"), "{traded}");
    }
}

/// A vendor for any hosted server: whichever address is asked for its tools
/// signs in at its own origin.
#[derive(Default)]
struct AnyVendor(Mutex<std::collections::BTreeMap<String, String>>);

impl Transport for AnyVendor {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let rest = request.url.strip_prefix("https://").unwrap_or_default();
        let origin = format!("https://{}", &rest[..rest.find('/').unwrap_or(rest.len())]);
        Ok(match (request.method, &request.url[origin.len()..]) {
            ("GET", "/.well-known/oauth-protected-resource") => Vendor::json(200, json!({ "resource": self.0.lock().unwrap().get(&origin), "authorization_servers": [origin] }), &[]),
            ("GET", "/.well-known/oauth-authorization-server") => Vendor::json(
                200,
                json!({
                    "issuer": origin,
                    "authorization_endpoint": format!("{origin}/authorize"),
                    "token_endpoint": format!("{origin}/token"),
                    "response_types_supported": ["code"],
                    "token_endpoint_auth_methods_supported": ["client_secret_post", "client_secret_basic", "none"],
                    "code_challenge_methods_supported": ["S256"]
                }),
                &[],
            ),
            ("POST", _) => {
                self.0.lock().unwrap().insert(origin.clone(), request.url.clone());
                HttpResponse { status: 401, headers: vec![("www-authenticate".into(), format!("Bearer resource_metadata=\"{origin}/.well-known/oauth-protected-resource\""))], body: Vec::new() }
            }
            _ => HttpResponse { status: 404, ..HttpResponse::default() },
        })
    }
}

/// Review 1 P1-1: an app from before a member's own client came back by how
/// the screen is connected says nothing of it, on an updated hub. For each of
/// the nine it is served the one address it shows, in Slack's link too, and
/// its sign-in is sent that very address by every route. An app that says it
/// shows the address is sent the route's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_app_from_before_is_sent_the_address_it_shows_for_every_members_own_client() {
    use pill_hub::{Config, Hub, ManualClock};
    const NINE: [(&str, &str); 9] = [
        ("asana", "http://localhost:51137/callback"),
        ("bamboohr", "http://localhost:51134/callback"),
        ("box", "http://localhost:51135/callback"),
        ("front", "http://localhost:51134/callback"),
        ("hubspot", "http://localhost:51129/callback"),
        ("pagerduty", "http://localhost:51130/callback"),
        ("slack", "http://localhost:51125/callback"),
        ("xero", "http://localhost:51122/"),
        ("zoom", "http://127.0.0.1:51138/callback"),
    ];
    const APP: &str = "https://app.pill.link";
    let scratch = Scratch::new("bridge2-older-app");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.features_override = Some("oauth_loopback_capture".to_owned());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    hub.way.remote_mcp_oauth_flows().set_transport(Arc::new(AnyVendor::default()));
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let mut catalog = |args: Value| member.try_get("read", json!({ "name": "integration.catalog", "args": args })).unwrap()["entries"].as_array().unwrap().clone();
    let (before, now) = (catalog(json!({ "draws": ["telegram_auth"] })), catalog(json!({ "draws": ["telegram_auth", "connected_redirect"] })));
    let entry = |all: &[Value], id: &str| all.iter().find(|entry| entry["id"] == id).unwrap_or_else(|| panic!("{id} is listed")).clone();
    assert!(!before.iter().any(|entry| entry["auth"]["remote_mcp_oauth"]["fallback_redirect_uri"].is_string()), "none is served with an address no older app reads");
    let listed: Vec<&str> = now.iter().filter(|entry| entry["auth"]["remote_mcp_oauth"]["fallback_redirect_uri"].is_string()).filter_map(|entry| entry["id"].as_str()).collect();
    assert_eq!(listed, NINE.map(|(id, _)| id), "every one of them is tried here");
    for (id, uri) in NINE {
        let shown = entry(&before, id);
        assert_eq!(shown["auth"]["remote_mcp_oauth"]["redirect_uri"], uri, "{id}: pinned, as it was");
        let text = shown.to_string();
        assert!(!text.contains("{redirect_uri}") && !text.contains("%7Bredirect_uri%7D"), "{id}: {text}");
        assert!(entry(&now, id)["auth"]["remote_mcp_oauth"].get("redirect_uri").is_none(), "{id}");
        if id == "slack" {
            let link = shown["auth"]["fields"][0]["create_url"].as_str().unwrap();
            assert!(link.contains("new_app=1") && link.contains("http%3A%2F%2Flocalhost%3A51125%2Fcallback"), "{link}");
        }
        member.created("integration.connect", json!({ "integration_id": id }));
        let client = match id {
            "slack" => "123456789012.1234567890123",
            _ => "91E5715B1199038080D6D0296EBC1648",
        };
        let mut fields = json!({ "client_id": client });
        match id {
            "bamboohr" => fields["subdomain"] = json!("acme"),
            "pagerduty" => fields["region"] = json!("us"),
            _ => {}
        }
        let work = member.created("integration.profile_add", json!({ "integration_id": id, "name": "Work", "slug": "work", "capability_tier": "read_only", "fields": fields }));
        let secrets = if matches!(id, "xero" | "zoom") { json!({}) } else { json!({ "client_secret": "the-apps-secret-0123456789" }) };
        let mut start = |more: &Value, says: bool| {
            let mut args = json!({ "integration_id": id, "profile_id": work, "secrets": secrets });
            args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            if says {
                args["connected_redirect"] = json!(true);
            }
            let started = member.done("integration.remote_mcp_oauth_start", args)["output"].clone();
            let sent = param(started["authorize_url"].as_str().unwrap(), "redirect_uri");
            assert_eq!(started["redirect_uri"], sent.as_str(), "{id}");
            member.done("integration.remote_mcp_oauth_cancel", json!({ "flow_id": started["flow_id"] }));
            (started["callback_mode"].as_str().unwrap().to_owned(), sent)
        };
        for (more, mode) in [
            (json!({ "callback_origin": "https://hub.example.com" }), "hub"),
            (json!({ "callback_origin": "http://127.0.0.1:8790" }), "hub"),
            (json!({ "callback_origin": "https://hub.tail" }), "paste"),
            (json!({ "bounce_origin": APP }), "bounce"),
            (json!({}), "paste"),
        ] {
            assert_eq!(start(&more, false), ("paste".to_owned(), uri.to_owned()), "{id}, an app from before: {more}");
            assert_eq!(start(&more, true).0, mode, "{id}, one that shows it: {more}");
        }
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
        let found = pill_hub::remote_mcp::discover(&vendor, ACME, SignInHosts::Tenant(&named)).await;
        assert_eq!(found.is_ok(), taken, "{bent} {url}: {found:?}");
        assert!(vendor.sent_to("evil.bamboohr.com").is_empty(), "{bent} {url}");
        // Named by no one, the same host is refused.
        if taken {
            assert!(pill_hub::remote_mcp::discover(&vendor, ACME, SignInHosts::Tenant(&[])).await.unwrap_err().contains("another host than its own"), "{bent} {url}");
        }
    }
}

/// A hub whose owner opens it on [`ORIGIN`], and two Home threads that may
/// set an integration up for them.
struct ForThreads {
    hub: pill_hub::Hub,
    member: Client,
    setup: pill_proto::ThreadId,
    other: pill_proto::ThreadId,
    _scratch: Scratch,
}

const START: &str = "integration_remote_mcp_oauth_start";
const POLL: &str = "integration_remote_mcp_oauth_poll";
const CANCEL: &str = "integration_remote_mcp_oauth_cancel";

impl ForThreads {
    /// `before` run on the hub's folder before it starts.
    async fn new(name: &str, transport: Arc<dyn pill_hub::remote_mcp::DynTransport>, before: impl FnOnce(&std::path::Path)) -> ForThreads {
        use pill_hub::{Config, Hub, ManualClock};
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        before(&data);
        let clock = Arc::new(ManualClock::at(now_ms()));
        let mut config = Config::at(&data);
        config.tick_ms = 50;
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
        let hub = Hub::start(config, clock).await.unwrap();
        hub.way.remote_mcp_oauth_flows().set_transport(transport);
        let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        member.done("workspace.set_connection", json!({ "custom": ORIGIN }));
        member.harness("a-harness");
        let setup = member.created("thread.create", json!({ "title": "Setting up", "harness": "a-harness" })).parse().unwrap();
        let other = member.created("thread.create", json!({ "title": "Someone else", "harness": "a-harness" })).parse().unwrap();
        ForThreads { hub, member, setup, other, _scratch: scratch }
    }

    fn profile(&mut self, integration: &str, slug: &str, tier: &str) -> String {
        self.member.created("integration.profile_add", json!({ "integration_id": integration, "name": slug, "slug": slug, "capability_tier": tier }))
    }

    /// `tool` called by `thread`: its answer, or why not.
    async fn call(&self, thread: &pill_proto::ThreadId, tool: &str, args: Value) -> Result<Value, String> {
        let (said, refused) = pill_hub::integrations::call(&self.hub.way, thread, tool, &args).await;
        if let Some(why) = refused {
            return Err(why);
        }
        let said: Value = serde_json::from_str(&said).unwrap();
        Ok(said.get("output").cloned().unwrap_or(said))
    }

    /// What a check of `profile` found.
    async fn found(&self, profile: &str, state: ProfileAuthState) {
        let now = pill_proto::Command::HubIntegrationProfileChecked(pill_proto::IntegrationProfileChecked::found(profile.parse().unwrap(), state, None));
        self.hub.record.hub(format!("found-{profile}-{}", self.hub.record.revision()), now).await.unwrap();
    }

    /// A sign-in the setting-up thread starts: its flow and its `state`.
    async fn started(&self, integration: &str, profile: &str) -> (String, String) {
        let started = self.call(&self.setup, START, json!({ "integration_id": integration, "profile_id": profile, "callback_origin": ORIGIN })).await.unwrap();
        assert_eq!((started["callback_mode"].as_str(), started["redirect_uri"].as_str()), (Some("hub"), Some(CALLBACK)), "{started}");
        (started["flow_id"].as_str().unwrap().to_owned(), param(started["authorize_url"].as_str().unwrap(), "state"))
    }

    /// The owner's browser comes back to the hub.
    fn returns(&self, state: &str) {
        let flows = self.hub.way.remote_mcp_oauth_flows();
        let (status, _) = pill_hub::remote_mcp_oauth::callback_answer(Some(flows), &format!("/oauth/remote-mcp/callback?code=code-thread&state={state}"));
        assert_eq!(status, 200);
    }
}

/// TP-4 Extra Round 1 (P2-A, M1): a thread's start of a hosted server's
/// sign-in for the owner (`integration_remote_mcp_oauth_start`) is at the
/// profile's own level, whatever `tier` it names: a read-only profile
/// signed in that way stays read-only (raising it is
/// `integration_profile_update`, asked of the member). Its browser comes
/// back to the hub alone (`callback_origin` required); only the thread
/// that started a flow polls it or calls it off.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_sign_in_for_the_owner_never_raises_the_profiles_level() {
    let vendor = Arc::new(Vendor::default());
    let mut w = ForThreads::new("bridge2-thread-tier", vendor.clone(), |_| {}).await;
    w.member.created("integration.connect", json!({ "integration_id": "better-stack" }));
    let work = w.profile("better-stack", "work", "read_only");

    // M1: no `callback_origin`, no sign-in.
    let refused = w.call(&w.setup, START, json!({ "integration_id": "better-stack", "profile_id": "work" })).await.unwrap_err();
    assert_eq!(refused, pill_hub::remote_mcp_oauth::THREAD_CALLBACK_NEEDED);

    // P2-A: `admin` asked, with a port and a page of the caller's own to
    // come back to: the profile's own level signed in, back to the hub.
    let args = json!({ "integration_id": "better-stack", "profile_id": "work", "tier": "admin", "redirect_port": 51999, "bounce_origin": "https://elsewhere.example.com", "callback_origin": ORIGIN });
    let started = w.call(&w.setup, START, args).await.unwrap();
    assert_eq!((started["callback_mode"].as_str(), started["redirect_uri"].as_str()), (Some("hub"), Some(CALLBACK)), "{started}");
    let flow = started["flow_id"].as_str().unwrap().to_owned();
    let state = param(started["authorize_url"].as_str().unwrap(), "state");

    // Only the thread that started it polls it or calls it off.
    for tool in [POLL, CANCEL] {
        let refused = w.call(&w.other, tool, json!({ "flow_id": flow })).await.unwrap_err();
        assert!(refused.contains("not one this thread started"), "{tool}: {refused}");
    }
    assert_eq!(w.call(&w.setup, POLL, json!({ "flow_id": flow })).await.unwrap()["state"], "pending");

    w.returns(&state);
    let done = w.call(&w.setup, POLL, json!({ "flow_id": flow })).await.unwrap();
    assert_eq!(done["state"], "done", "{done}");
    assert!(!done.to_string().contains("at-1") && !done.to_string().contains("code-thread"), "no token or code said: {done}");
    let row = profile(&w.hub, &work).await.unwrap();
    assert_eq!(row.capability_tier, pill_proto::CapabilityTier::ReadOnly, "a thread's sign-in never raised the profile's level");
    assert!(kept(&w.hub, &token_key("better-stack", Some(&work))).is_some(), "signed in at its own level");

    // One the member's own screen started is no thread's.
    let theirs = w.member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "better-stack", "profile_id": work, "callback_origin": ORIGIN }))["output"]["flow_id"].clone();
    for tool in [POLL, CANCEL] {
        let refused = w.call(&w.setup, tool, json!({ "flow_id": theirs })).await.unwrap_err();
        assert!(refused.contains("not one this thread started"), "{tool}: {refused}");
    }
}

/// TP-4 residual R1: a level the member set while a thread's sign-in waited
/// for the browser stays as they set it. Lowered, the broader sign-in is not
/// kept and the profile asks to be signed in again; raised, it is not brought
/// back down to where the sign-in started.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_level_the_member_sets_while_a_threads_sign_in_waits_is_never_undone() {
    use pill_proto::CapabilityTier;
    let mut w = ForThreads::new("bridge2-thread-level", Arc::new(Vendor::default()), |_| {}).await;
    w.member.created("integration.connect", json!({ "integration_id": "better-stack" }));
    let lowered = w.profile("better-stack", "lowered", "standard");
    let (flow, state) = w.started("better-stack", "lowered").await;
    w.member.done("integration.profile_update", json!({ "profile": lowered, "capability_tier": "read_only" }));
    w.returns(&state);
    for told in ["finished", "told again"] {
        let refused = w.call(&w.setup, POLL, json!({ "flow_id": flow })).await.unwrap_err();
        assert!(refused.contains("the profile's level was lowered while it signed in"), "{told}: {refused}");
    }
    let row = wait_row(&w.hub, &lowered, |row| row.auth_state == ProfileAuthState::Expired).await;
    assert_eq!((row.capability_tier, row.auth_reason.as_deref()), (CapabilityTier::ReadOnly, Some(pill_hub::remote_mcp_oauth::NARROWED_REASON)));
    assert_eq!(kept(&w.hub, &token_key("better-stack", Some(&lowered))), None, "nothing kept");

    let raised = w.profile("better-stack", "raised", "read_only");
    let (flow, state) = w.started("better-stack", "raised").await;
    w.member.done("integration.profile_update", json!({ "profile": raised, "capability_tier": "standard" }));
    w.returns(&state);
    let refused = w.call(&w.setup, POLL, json!({ "flow_id": flow })).await.unwrap_err();
    assert!(refused.contains("the profile's level was changed while it signed in"), "{refused}");
    assert_eq!(profile(&w.hub, &raised).await.unwrap().capability_tier, CapabilityTier::Standard, "as the member set it");
    assert_eq!(kept(&w.hub, &token_key("better-stack", Some(&raised))), None, "nothing kept");
}

/// TP-4 residual R2: a plugin of the owner's still in test is the owner's
/// alone to sign in. To a thread it reads, by its id or by a profile of it,
/// word for word as an integration that is not there, and its vendor is
/// asked for nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_plugin_in_test_is_no_integration_to_a_threads_sign_in() {
    let vendor = Arc::new(CimdVendor::listing(&[CALLBACK]));
    let mut w = ForThreads::new("bridge2-thread-in-test", vendor.clone(), keep_cimd_plugin).await;
    // Connected while approved (one in test is not), then back in test: a
    // connection and a profile are there to be told of.
    w.member.created("integration.connect", json!({ "integration_id": CIMD_PLUGIN }));
    w.profile(CIMD_PLUGIN, "work", "read_only");
    let back = w.hub.way.custom_plugins().update(CIMD_PLUGIN, |kept| {
        kept.state = pill_hub::custom_plugins::CustomPluginState::Test;
        kept.approved_at = None;
    });
    assert!(back.unwrap().is_some(), "the premise: in test");
    for named in [json!({}), json!({ "profile_id": "work" }), json!({ "profile_id": "nobody-here" })] {
        let mut said = Vec::new();
        for id in [CIMD_PLUGIN, "com.example.nowhere"] {
            let mut args = json!({ "integration_id": id, "callback_origin": ORIGIN });
            args.as_object_mut().unwrap().extend(named.as_object().unwrap().clone());
            said.push(w.call(&w.setup, START, args).await.unwrap_err().replace(id, "<id>"));
        }
        assert_eq!(said[0], said[1], "{named}");
        assert!(said[0].contains("no integration `<id>` in the catalog"), "{}", said[0]);
    }
    assert!(vendor.seen().is_empty(), "its vendor is asked for nothing");
    // The owner signs it in all the same.
    let started = w.member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": CIMD_PLUGIN, "profile_id": "work", "callback_origin": ORIGIN }))["output"].clone();
    assert_eq!(started["callback_mode"], "hub", "{started}");
}

/// A built-in held back and not connected is refused to a thread's sign-in
/// as to the member's, and its vendor is asked for nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_built_in_held_back_is_not_signed_in_by_a_thread_before_it_is_connected() {
    let vendor = Arc::new(Drata { seen: Mutex::default(), says: Mutex::new(Value::Null) });
    let w = ForThreads::new("bridge2-thread-held-back", vendor.clone(), |_| {}).await;
    let refused = w.call(&w.setup, START, json!({ "integration_id": "drata", "fields": { "region": "us" }, "callback_origin": ORIGIN })).await.unwrap_err();
    assert!(refused.contains("is not offered yet"), "{refused}");
    assert!(vendor.seen.lock().unwrap().is_empty(), "its vendor is asked for nothing");
}

/// TP-4 residual R3: a sign-in whose return would have to be pasted is
/// refused to a thread in one way, no flow kept: a server that will not
/// register the hub's callback is asked for that one alone, so no client for
/// an address to paste is left there; one whose document lists no callback of
/// the hub's; and one whose manifest pins a loopback address, its vendor
/// asked for nothing. A server that is down is said as it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_sign_in_that_would_be_pasted_is_refused_and_leaves_no_client() {
    let refused_as = pill_hub::remote_mcp_oauth::THREAD_PASTE_REFUSED;
    let vendor = Arc::new(Vendor::default());
    vendor.loopback_only.store(true, Ordering::SeqCst);
    let mut w = ForThreads::new("bridge2-thread-paste", vendor.clone(), |_| {}).await;
    w.member.created("integration.connect", json!({ "integration_id": "better-stack" }));
    w.profile("better-stack", "work", "read_only");
    let start = json!({ "integration_id": "better-stack", "profile_id": "work", "callback_origin": ORIGIN });
    assert_eq!(w.call(&w.setup, START, start.clone()).await.unwrap_err(), refused_as);
    let registering = |vendor: &Vendor| vendor.seen().iter().filter(|r| r.url.ends_with("/register")).count();
    assert_eq!((registering(&vendor), vendor.registrations()), (1, 0), "asked for the hub's callback alone, and no client left");
    assert!(w.hub.way.remote_mcp_oauth_flows().is_empty(), "no flow kept");
    // The member's own moves on to pasting, as before.
    let started = w.member.done("integration.remote_mcp_oauth_start", start)["output"].clone();
    assert_eq!((started["callback_mode"].as_str(), vendor.registrations()), (Some("paste"), 1), "{started}");

    // Pinned by its manifest: nobody is asked for anything.
    let asked = vendor.seen().len();
    w.member.created("integration.connect", json!({ "integration_id": "dropbox" }));
    w.profile("dropbox", "files", "read_only");
    let refused = w.call(&w.setup, START, json!({ "integration_id": "dropbox", "profile_id": "files", "callback_origin": ORIGIN })).await.unwrap_err();
    assert_eq!((refused.as_str(), vendor.seen().len()), (refused_as, asked));

    // A document that lists the loopback address alone.
    let vendor = Arc::new(CimdVendor::listing(&[PASTE]));
    let mut w = ForThreads::new("bridge2-thread-paste-cimd", vendor, keep_cimd_plugin).await;
    w.member.created("integration.connect", json!({ "integration_id": CIMD_PLUGIN }));
    w.profile(CIMD_PLUGIN, "work", "read_only");
    let refused = w.call(&w.setup, START, json!({ "integration_id": CIMD_PLUGIN, "profile_id": "work", "callback_origin": ORIGIN })).await.unwrap_err();
    assert_eq!(refused, refused_as);
    assert!(w.hub.way.remote_mcp_oauth_flows().is_empty(), "no flow kept");
}

/// TP-4 residual M2: the vendor sends the owner's code to `callback_origin`,
/// so a thread names only an address of the hub's own. Any other is refused
/// before the vendor is asked for anything.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_sign_in_comes_back_to_an_address_of_the_hubs_alone() {
    let vendor = Arc::new(Vendor::default());
    let mut w = ForThreads::new("bridge2-thread-origin", vendor.clone(), |_| {}).await;
    w.member.created("integration.connect", json!({ "integration_id": "better-stack" }));
    w.profile("better-stack", "work", "read_only");
    for origin in ["https://elsewhere.example.com", "https://hub.tail.example.com", "https://hub.tail:8443", "http://hub.tail", "http://127.0.0.1:9", "https://pill.link", "https://hub.tail/path", "not an address"] {
        let refused = w.call(&w.setup, START, json!({ "integration_id": "better-stack", "profile_id": "work", "callback_origin": origin })).await.unwrap_err();
        assert_eq!(refused, pill_hub::remote_mcp_oauth::THREAD_ORIGIN_REFUSED, "{origin}");
    }
    assert!(vendor.seen().is_empty(), "nothing asked of the vendor");
    w.started("better-stack", "work").await;
}

/// Step 4 F6: a thread never signs in a profile that is signed in already,
/// at its start (nothing asked of the vendor) or, where the member signs it
/// in while the thread's waits, at its finish: the account the owner's work
/// runs on stays. One whose sign-in ended is a thread's to sign in again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_sign_in_never_takes_the_place_of_one_that_works() {
    let refused_as = pill_hub::remote_mcp_oauth::THREAD_SIGNED_IN_REFUSED;
    let vendor = Arc::new(Vendor::default());
    let mut w = ForThreads::new("bridge2-thread-overwrite", vendor.clone(), |_| {}).await;
    w.member.created("integration.connect", json!({ "integration_id": "better-stack" }));
    let work = w.profile("better-stack", "work", "read_only");
    let key = token_key("better-stack", Some(&work));
    let start = json!({ "integration_id": "better-stack", "profile_id": "work", "callback_origin": ORIGIN });
    let (flow, state) = w.started("better-stack", "work").await;
    w.returns(&state);
    assert_eq!(w.call(&w.setup, POLL, json!({ "flow_id": flow })).await.unwrap()["state"], "done", "a new profile's is its to make");

    let (good, asked) = (kept(&w.hub, &key), vendor.seen().len());
    assert!(good.is_some());
    for thread in [&w.setup, &w.other] {
        assert!(w.call(thread, START, start.clone()).await.unwrap_err().contains(refused_as));
    }
    assert_eq!((kept(&w.hub, &key), vendor.seen().len()), (good.clone(), asked), "as it was, and nothing asked of the vendor");

    // Ended: signed in again. The member's own, made while that one waits,
    // stands, and is told of no thread's.
    w.found(&work, ProfileAuthState::Expired).await;
    let (flow, state) = w.started("better-stack", "work").await;
    let own = w.member.done("integration.remote_mcp_oauth_start", start)["output"].clone();
    w.returns(&param(own["authorize_url"].as_str().unwrap(), "state"));
    assert_eq!(w.member.done("integration.remote_mcp_oauth_poll", json!({ "flow_id": own["flow_id"] }))["output"]["state"], "done");
    let members = kept(&w.hub, &key);
    assert_ne!(members, good, "the premise: another sign-in");
    w.returns(&state);
    let refused = w.call(&w.setup, POLL, json!({ "flow_id": flow })).await.unwrap_err();
    assert!(refused.contains(refused_as), "{refused}");
    assert_eq!((kept(&w.hub, &key), profile(&w.hub, &work).await.unwrap().auth_state), (members, ProfileAuthState::Ok), "the member's stands");
}

/// Step 4 F8: a thread that starts many sign-ins at once is let into its own
/// few before any vendor is asked: no client is registered for one refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sign_ins_a_thread_starts_at_once_leave_no_client_past_its_few() {
    use pill_hub::remote_mcp_oauth::MAX_THREAD_FLOWS;
    let vendor = Arc::new(Vendor::default());
    let mut w = ForThreads::new("bridge2-thread-at-once", vendor.clone(), |_| {}).await;
    w.member.created("integration.connect", json!({ "integration_id": "better-stack" }));
    w.profile("better-stack", "work", "read_only");
    let start = json!({ "integration_id": "better-stack", "profile_id": "work", "callback_origin": ORIGIN });
    let said = futures_util::future::join_all((0..3 * MAX_THREAD_FLOWS).map(|_| w.call(&w.setup, START, start.clone()))).await;
    let refused: Vec<&String> = said.iter().filter_map(|one| one.as_ref().err()).collect();
    assert_eq!(refused.len(), 2 * MAX_THREAD_FLOWS, "{said:?}");
    assert!(refused.iter().all(|why| why.contains("this thread has 4 sign-ins waiting already")), "{refused:?}");
    assert_eq!((vendor.registrations(), w.hub.way.remote_mcp_oauth_flows().len()), (MAX_THREAD_FLOWS, MAX_THREAD_FLOWS), "a client for each kept, and no other");
}

/// TP-4 residual M6: a thread that starts sign-ins in a loop is stopped at
/// its own few, before another client is registered at the vendor; another
/// thread and the member start theirs all the same, and one called off makes
/// room again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_that_starts_sign_ins_in_a_loop_leaves_the_member_room() {
    use pill_hub::remote_mcp_oauth::MAX_THREAD_FLOWS;
    let vendor = Arc::new(Vendor::default());
    let mut w = ForThreads::new("bridge2-thread-loop", vendor.clone(), |_| {}).await;
    w.member.created("integration.connect", json!({ "integration_id": "better-stack" }));
    w.profile("better-stack", "work", "read_only");
    let start = json!({ "integration_id": "better-stack", "profile_id": "work", "callback_origin": ORIGIN });
    let mut flows = Vec::new();
    for _ in 0..MAX_THREAD_FLOWS {
        flows.push(w.started("better-stack", "work").await.0);
    }
    let (asked, registered) = (vendor.seen().len(), vendor.registrations());
    for _ in 0..40 {
        let refused = w.call(&w.setup, START, start.clone()).await.unwrap_err();
        assert!(refused.contains("this thread has 4 sign-ins waiting already"), "{refused}");
    }
    assert_eq!((vendor.seen().len(), vendor.registrations()), (asked, registered), "nothing asked of the vendor");
    assert_eq!(w.hub.way.remote_mcp_oauth_flows().len(), MAX_THREAD_FLOWS);
    w.call(&w.other, START, start.clone()).await.expect("another thread's own");
    w.member.done("integration.remote_mcp_oauth_start", start);
    assert_eq!(w.call(&w.setup, CANCEL, json!({ "flow_id": flows[0] })).await.unwrap()["cancelled"], true);
    w.started("better-stack", "work").await;
}
