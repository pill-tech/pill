//! A program's own OAuth sign-in run by the hub (`oauth_pkce` with a
//! `token_env`), end to end through the owner's own commands, the hub's
//! callback and a machine that keeps the profile, against a scripted Zoho
//! token endpoint: Zoho Cliq in its EU data center.
//!
//! - Started, polled, finished and called off through the very commands a
//!   hosted server's sign-in uses (`integration.remote_mcp_oauth_*`), its
//!   flow ids `opk_`; the browser's return only stages, nothing is traded
//!   until the owner's poll; a pasted return finishes as the callback's does.
//! - The redirect: the hub's own callback on a public `https://` name, the
//!   loopback address pasted back on a tailnet's.
//! - The sign-in kept sealed on the hub (the refresh token and the client's
//!   secret never in a row, never on the machine); the machine handed the
//!   access token alone, once per token.
//! - Renewed when it runs out, its refresh token rotated; two calls at once
//!   renew it once; a renewal reaching past reading, or one Zoho refuses for
//!   good (`invalid_code`), signs the profile out and takes the machine's
//!   token back; a signed-out profile is refused, its token taken back
//!   again; a hosted server's sign-in kept before, or kept while a renewal
//!   is in flight, is never handed over (nor let go), whether that renewal
//!   worked, reached past reading or was refused for good; a program's kept
//!   while one is in flight is the one handed over, never let go by a
//!   renewal of the sign-in before it; one let go while a renewal is in
//!   flight is never marked signed out by it.
//! - The hub's own refresher renews and hands over, and waits after a
//!   failure, and leaves a hosted server's sign-in alone; a lowered level
//!   lets the sign-in go on the machine too.
//! - A renewal that answers `"scope": null` is kept, as one that leaves it
//!   out; one refused for its scopes (`invalid_scope`) says the profile needs
//!   a new sign-in and keeps the one it has, good again as it renews (never
//!   one no check ever found good), and never speaks for a sign-in kept while
//!   it was in flight.
//! - Zendesk, whose token endpoint grants `read write` where a token
//!   request names no scope: the level's own scopes are sent there, for the
//!   code and for each renewal, and a grant (or a renewal) past them, or one
//!   the answer does not say, is refused at Standard as at Read-only. Zoho
//!   Cliq's token requests name none, as before.
//! - A profile lowered while it signs in stays lowered, and the broader
//!   sign-in is neither kept nor handed over.
//! - A thread's for the owner (TP-4): of a profile and on a machine it may
//!   set up, with the client the owner's sign-in kept, back to the hub's own
//!   address alone, polled and called off by that thread only; a level
//!   lowered while it waits stays lowered.
//! - A profile kept at a level its manifest has since dropped signs in at
//!   the nearest offered under it, as a hosted server's does; that level
//!   asked for outright is refused.
//!
//! - Google Analytics, a `stdio_mcp` server whose way hands over Google's
//!   `authorized_user` credentials (`token_format`): the machine handed the
//!   member's own client, its secret and the refresh token, once until one
//!   of them changes; its server given to a turn only while signed in;
//!   opening a session renews and hands over first; a refresh token rotated
//!   ends the sessions started with the old one, and a sign-in Google
//!   refuses ends them all.
//! - Those credentials last until they are revoked, so they never outlive
//!   their sign-in on a machine: a profile moved (by itself or with its
//!   connection) is signed out and its credentials taken back from the
//!   machine it left, never copied to the next; one renamed is handed them
//!   under its new name alone; cleared by its owner it is signed out on the
//!   hub too, after a restart as before; a machine that says it lacks them
//!   is handed them again; a sign-in called off, or its profile removed,
//!   moved, renamed or lowered, while it is finished leaves nothing kept or
//!   handed over, and a level lowered meanwhile is never raised again; one
//!   made for a machine that still owes an earlier one is signed out as its
//!   profile moves; what could not be noted as owed is asked for and never
//!   said to be gone; and a machine away (a hub restarted meanwhile or not)
//!   gives them back when it returns, or on a tick after it refused to.
//!
//! - A program's sign-in comes back to the app's own page where its screen
//!   can have the return and the hub's name is one no vendor takes.
//! - WHOOP, whose server reads its sign-in from the profile's own home: handed
//!   the access token and its end alone, only to a machine that keeps it there.
//!
//! Every name, address and secret here is synthetic.
//!
//! Run with `cargo test -p pill-hub --test oauth_pkce_cli`.

mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use common::mcp::{code, reply, request_in, running};
use common::*;
use pill_hub::mcp_proxy::{integration_server_id, SIGNED_OUT};
use pill_hub::remote_mcp::{token_key, DynTransport, HttpRequest, HttpResponse, RemoteMcpTokenStore, RemoteMcpTokens, Transport};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::integrations_exec::{
    IntegrationAnswer, IntegrationOp, IntegrationOrder, IntegrationResult, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EXEC_FEATURE, INTEGRATION_HOME_SECRET_FILES_FEATURE, INTEGRATION_MCP_PROBE_FEATURE,
    INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_SANDBOX_FEATURE,
};
use pill_proto::wire::{HubFrame, NodeFrame, OauthCaptureCaughtFrame, HUB_MCP_PROXY_FEATURE, OAUTH_CAPTURE_FEATURE};
use pill_proto::{IntegrationProfileRow, McpProxyReply, ProfileAuthState, MCP_ACCESS_DENIED};
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
/// How long the studio waits for an order it should be sent.
const QUICK: std::time::Duration = std::time::Duration::from_secs(20);
const TOKEN: &str = "https://accounts.zoho.eu/oauth/v2/token";
const CLIENT: &str = "1000.ABCDEFGHIJKLMNOPQRSTUVWX";
const SECRET: &str = "zoho-client-secret-0123456789";
const ORIGIN: &str = "https://hub.example.com";
const CALLBACK: &str = "https://hub.example.com/oauth/remote-mcp/callback";
const PASTE: &str = "http://127.0.0.1:51180/";
const ENV: &str = "ZOHO_CLIQ_ACCESS_TOKEN";

fn plugins() -> &'static PathBuf {
    static PLUGINS: OnceLock<PathBuf> = OnceLock::new();
    PLUGINS.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("pill-oauth-pkce-plugins-{}", std::process::id()));
        // Each path whole and literal: the merge train's drift guard reads
        // them here, for RUNTIME_READS (pill-merge-train.mjs).
        for (name, manifest) in [
            ("zoho-cliq", Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/zoho-cliq/pill-plugin.json")),
            ("zendesk", Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/zendesk/pill-plugin.json")),
            (GA, Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/google-analytics/pill-plugin.json")),
            (WHOOP, Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/whoop/pill-plugin.json")),
        ] {
            let to = root.join("integrations").join(name);
            std::fs::create_dir_all(&to).unwrap();
            std::fs::copy(manifest, to.join("pill-plugin.json")).unwrap();
        }
        // SAFETY (edition 2021: safe): set once, before any hub of this
        // process reads its catalog; the test drives the refresher itself.
        std::env::set_var("PILL_HUB_PLUGINS", &root);
        std::env::set_var("PILL_HUB_NO_OAUTH_REFRESHER", "1");
        root
    })
}

/// Zoho's token endpoint, scripted: a code traded for a first sign-in, a
/// refresh token rotated on each renewal; what it was sent is kept.
#[derive(Default)]
struct Zoho {
    seen: Mutex<Vec<String>>,
    minted: AtomicU32,
    /// The scope a renewal says it granted (none: says none).
    refresh_scope: Mutex<Option<Value>>,
    /// A renewal is refused with this `error` (Zoho: HTTP 200), or answered
    /// 503 where it is `"503"`.
    refuse_refresh: Mutex<Option<String>>,
    /// Run once, inside the next renewal's request: a sign-in kept while a
    /// renewal is in flight (after it read what is kept, before it saves).
    on_refresh: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// Run once, inside the next code's trade: a profile changed while its
    /// sign-in is finished, before anything is kept.
    on_trade: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Zoho {
    fn bodies(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }

    fn refreshes(&self) -> usize {
        self.bodies().iter().filter(|body| body.contains("grant_type=refresh_token")).count()
    }

    fn answer(&self, request: &HttpRequest) -> HttpResponse {
        let body = String::from_utf8_lossy(&request.body).into_owned();
        let json = |status: u16, value: Value| HttpResponse { status, headers: vec![("content-type".into(), "application/json".into())], body: value.to_string().into_bytes() };
        if request.method != "POST" || request.url != TOKEN {
            return HttpResponse { status: 404, ..HttpResponse::default() };
        }
        if body.contains("grant_type=refresh_token") {
            match self.refuse_refresh.lock().unwrap().clone() {
                Some(code) if code == "503" => return HttpResponse { status: 503, ..HttpResponse::default() },
                Some(code) => return json(200, json!({ "error": code })),
                None => {}
            }
        }
        let n = self.minted.fetch_add(1, Ordering::SeqCst) + 1;
        let mut answer = json!({ "access_token": format!("1000.at-{n}-0123456789"), "token_type": "Bearer", "expires_in": 3600, "api_domain": "https://www.zohoapis.eu" });
        // Zoho sends a refresh token on the first trade; this one rotates it
        // on every renewal, as a server may.
        answer["refresh_token"] = json!(format!("1000.rt-{n}-0123456789"));
        if body.contains("grant_type=refresh_token") {
            if let Some(scope) = self.refresh_scope.lock().unwrap().clone() {
                answer["scope"] = scope;
            }
        }
        json(200, answer)
    }
}

impl Transport for Zoho {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let renewal = String::from_utf8_lossy(&request.body).contains("grant_type=refresh_token");
        let hook = if renewal { &self.on_refresh } else { &self.on_trade };
        let meanwhile = hook.lock().unwrap().take();
        if let Some(meanwhile) = meanwhile {
            meanwhile();
        }
        let answer = self.answer(&request);
        self.seen.lock().unwrap().push(String::from_utf8_lossy(&request.body).into_owned());
        Ok(answer)
    }
}

/// A query parameter of an address, percent-decoded as the tests need.
fn param(url: &str, name: &str) -> String {
    let query = url.split_once('?').map(|(_, q)| q).unwrap_or_default();
    query
        .split('&')
        .find_map(|pair| pair.split_once('=').filter(|(k, _)| *k == name).map(|(_, v)| v.replace("%3A", ":").replace("%2F", "/").replace("%2C", ",").replace("%20", " ")))
        .unwrap_or_default()
}

fn order_of(frame: &HubFrame) -> Option<IntegrationOrder> {
    match frame {
        HubFrame::Integration(order) => Some(order.clone()),
        _ => None,
    }
}

const STUDIO: &str = "nod_01JD0000000000000000000001";
const STUDIO_KEY: &str = "the-key-of-the-studio";

/// The studio on its line, saying what it runs, once the hub says so too: an
/// order sent before that finds it away.
async fn studio_on(hub: &Hub) -> StandIn {
    let address = format!("ws://{}", hub.node_address());
    let node = match StandIn::hello_full(&address, STUDIO, STUDIO_KEY, None, false, &[INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, OAUTH_CAPTURE_FEATURE]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    said_connected(hub, &STUDIO.parse().unwrap()).await;
    node
}

struct World {
    _scratch: Scratch,
    hub: Hub,
    member: Client,
    who: Value,
    clock: Arc<ManualClock>,
    /// The machine that keeps the profile, while it is on its line.
    studio: Option<StandIn>,
    zoho: Arc<Zoho>,
    work: String,
    key: String,
}

impl World {
    async fn open(name: &str) -> World {
        let zoho = Arc::new(Zoho::default());
        World::open_on(name, zoho.clone(), zoho).await
    }

    /// As [`World::open`], every vendor reached through `transport`.
    async fn open_on(name: &str, zoho: Arc<Zoho>, transport: Arc<dyn DynTransport>) -> World {
        World::open_offering(name, zoho, transport, None).await
    }

    /// As [`World::open_on`], on a hub told to offer `features` too.
    async fn open_offering(name: &str, zoho: Arc<Zoho>, transport: Arc<dyn DynTransport>, features: Option<&str>) -> World {
        plugins();
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(ManualClock::at(T0));
        let mut config = Config::at(&data);
        config.tick_ms = 50;
        // Background health checks (each renewing a sign-in it finds due)
        // never come due here: the test drives every renewal itself, as it
        // keeps the refresher off.
        config.integration_health_ms = Some(10 * 365 * 24 * 3_600_000);
        config.features_override = features.map(str::to_owned);
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = Hub::start(config, clock.clone()).await.unwrap();
        let who = json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() });
        let mut member = Client::connect(&hub.config.socket, who.clone());
        hub.way.remote_mcp_oauth_flows().set_transport(transport);
        let (id, key) = (STUDIO, STUDIO_KEY);
        member.done("node.pair", json!({ "id": id, "name": "studio", "public_key": pill_hub::keys::digest(key) }));
        let studio = Some(studio_on(&hub).await);
        member.done("integration.connect", json!({ "integration_id": "zoho-cliq", "default_node": id }));
        let work = member.created("integration.profile_add", json!({ "integration_id": "zoho-cliq", "name": "Work", "slug": "work", "capability_tier": "read_only", "fields": { "region": "eu", "client_id": CLIENT } }));
        let key = token_key("zoho-cliq", Some(&work));
        World { _scratch: scratch, hub, member, who, clock, studio, zoho, work, key }
    }

    fn node(&mut self) -> &mut StandIn {
        self.studio.as_mut().expect("the studio is on its line")
    }

    /// The studio's line goes.
    async fn away(&mut self) {
        if let Some(node) = self.studio.take() {
            node.close().await;
        }
    }

    /// The studio comes back on its line, and the hub can send to it: it is
    /// welcomed a moment before its line is put.
    async fn back(&mut self) {
        self.studio = Some(studio_on(&self.hub).await);
        let id: pill_proto::NodeId = STUDIO.parse().unwrap();
        tokio::time::timeout(QUICK, async {
            while !self.hub.nodes.says(&id, INTEGRATION_PROFILES_V2_FEATURE) {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the studio is on its line");
    }

    /// The owner's command, sent from a line of its own while the studio
    /// answers meanwhile.
    fn later(&self, name: &'static str, args: Value) -> tokio::task::JoinHandle<Result<Value, Value>> {
        let (socket, who) = (self.hub.config.socket.clone(), self.who.clone());
        tokio::task::spawn_blocking(move || Client::connect(&socket, who).cmd(name, args))
    }

    /// The studio answers its next order with `result`.
    async fn answers(&mut self, result: IntegrationResult) -> IntegrationOrder {
        let order = tokio::time::timeout(QUICK, self.node().until("the studio's order", order_of)).await.expect("the studio is asked");
        self.node().send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result })).await;
        order
    }

    /// The studio keeps the token it is handed: which one.
    async fn keeps(&mut self) -> String {
        let order = self.answers(IntegrationResult::SecretsSaved { saved: vec![ENV.into()] }).await;
        let IntegrationOp::ProfileSecretSet { integration_id, profile, secrets, .. } = &order.op else { panic!("not a token handed over: {:?}", order.op) };
        assert_eq!((integration_id.as_str(), profile.as_str()), ("zoho-cliq", "work"));
        assert_eq!(secrets.0.keys().collect::<Vec<_>>(), [ENV], "the access token alone, never the client's secret or the refresh token");
        secrets.0[ENV].clone()
    }

    /// The studio says its token is gone.
    async fn clears(&mut self) {
        let order = self.answers(IntegrationResult::SecretsCleared { cleared: vec![ENV.into()] }).await;
        assert!(matches!(&order.op, IntegrationOp::ProfileSecretClear { keys, .. } if keys == &vec![ENV.to_owned()]), "{:?}", order.op);
    }

    /// The studio's test passes.
    async fn probed(&mut self) {
        let order = self.answers(IntegrationResult::Probed { found: true, ok: true, reason: None }).await;
        assert!(matches!(&order.op, IntegrationOp::Probe { .. }), "{:?}", order.op);
    }

    fn kept(&self) -> Option<RemoteMcpTokens> {
        RemoteMcpTokenStore::new(self.hub.keys.clone()).load(&self.key).map(|(tokens, _)| tokens)
    }

    async fn profile(&self) -> IntegrationProfileRow {
        let id = self.work.clone();
        self.hub.record.read(move |store| store.find::<IntegrationProfileRow>(&id)).await.unwrap().unwrap()
    }

    /// The profile once the owner's assistant is told of its incident: told
    /// here as the hub's own health pass tells it, which writes the row. That
    /// pass runs when it will, before this or a minute later, and tells an
    /// incident once whoever told it, so a `rev` read after this is moved by
    /// no telling.
    async fn told(&self) -> IntegrationProfileRow {
        assert!(pill_hub::integrations::health::tell_profile(&self.hub.record, &self.work.parse().unwrap(), "Zoho Cliq".into(), None).await, "the incident is told");
        let row = self.profile().await;
        assert_eq!(row.health_notified_epoch, row.health_incident_epoch, "marked told");
        row
    }

    /// The profile's sign-in found to have ended, as a check of it would.
    async fn ended(&self) {
        let found = pill_proto::Command::HubIntegrationProfileChecked(pill_proto::IntegrationProfileChecked::found(self.work.parse().unwrap(), ProfileAuthState::Expired, None));
        self.hub.record.hub(format!("ended-{}", self.hub.record.revision()), found).await.unwrap();
    }

    /// A sign-in started at `tier`, its return pasted back, the studio
    /// handed its first token: that token.
    async fn sign_in(&mut self, tier: &str) -> String {
        let token = self.sign_in_untested(tier).await;
        // The sheet's test that follows a sign-in, staged as it would pass: a
        // profile no check has found good is never signed in on the token
        // alone (`itm_01MA7KBN3MNKNZXSTJW38FBPSA`).
        common::signed_in(&self.hub, &self.work).await;
        token
    }

    /// As [`World::sign_in`], the sheet's test that follows never run.
    async fn sign_in_untested(&mut self, tier: &str) -> String {
        let started = self.member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "zoho-cliq", "profile_id": self.work, "tier": tier, "secrets": { "client_secret": SECRET } }))["output"].clone();
        let (flow, state) = (started["flow_id"].as_str().unwrap().to_owned(), param(started["authorize_url"].as_str().unwrap(), "state"));
        let done = self.later("integration.remote_mcp_oauth_finish", json!({ "flow_id": flow, "returned_url": format!("{PASTE}?state={state}&code=1000.code-{tier}&location=eu") }));
        let token = self.keeps().await;
        assert_eq!(done.await.unwrap().unwrap()["output"]["state"], "done");
        token
    }

    /// `integration.profile_test`, the studio answering what it is sent
    /// until its test; the test's answer.
    async fn tested(&mut self, handed: Option<&str>) -> Value {
        let asked = self.later("integration.profile_test", json!({ "integration_id": "zoho-cliq", "profile_id": self.work }));
        if let Some(want) = handed {
            assert_eq!(self.keeps().await, want);
        }
        self.probed().await;
        asked.await.unwrap().unwrap()["output"].clone()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_programs_sign_in_is_run_kept_renewed_and_let_go_by_the_hub() {
    let mut w = World::open("oauth-pkce-cli").await;
    let flows = w.hub.way.remote_mcp_oauth_flows().clone();

    // ---------------------------------------- started on a public https name
    let started = w.member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "zoho-cliq", "profile_id": w.work, "secrets": { "client_secret": SECRET }, "callback_origin": ORIGIN }))["output"].clone();
    assert_eq!((started["kind"].as_str(), started["callback_mode"].as_str(), started["redirect_uri"].as_str()), (Some("integration_remote_mcp_oauth_started"), Some("hub"), Some(CALLBACK)), "{started}");
    let flow = started["flow_id"].as_str().unwrap().to_owned();
    assert!(flow.starts_with("opk_"), "{flow}");
    let authorize = started["authorize_url"].as_str().unwrap().to_owned();
    assert!(authorize.starts_with("https://accounts.zoho.eu/oauth/v2/auth?response_type=code&client_id=1000.ABCDEFGHIJKLMNOPQRSTUVWX&"), "the profile's own data center: {authorize}");
    assert_eq!(param(&authorize, "scope"), "ZohoCliq.Chats.READ,ZohoCliq.Channels.READ,ZohoCliq.Messages.READ,ZohoCliq.Users.READ,ZohoCliq.Attachments.READ", "Read-only's scopes alone, joined as Zoho takes them");
    assert_eq!((param(&authorize, "access_type"), param(&authorize, "code_challenge_method"), param(&authorize, "redirect_uri")), ("offline".into(), "S256".into(), CALLBACK.into()));
    assert!(!authorize.contains(SECRET) && !authorize.contains("resource="), "{authorize}");
    let state = param(&authorize, "state");

    // P1-1: polled, called back once, finished on the owner's poll.
    assert_eq!(w.member.done("integration.remote_mcp_oauth_poll", json!({ "flow_id": flow }))["output"]["state"], "pending");
    let (status, _) = pill_hub::remote_mcp_oauth::callback_answer(Some(&flows), &format!("/oauth/remote-mcp/callback?state={state}&code=1000.code-one&location=eu"));
    assert_eq!(status, 200);
    let (again, _) = pill_hub::remote_mcp_oauth::callback_answer(Some(&flows), &format!("/oauth/remote-mcp/callback?state={state}&code=1000.code-evil"));
    assert_eq!(again, 400, "a return is kept once");
    assert!(w.zoho.bodies().is_empty(), "nothing traded on the callback's GET");
    let polled = w.later("integration.remote_mcp_oauth_poll", json!({ "flow_id": flow }));
    assert_eq!(w.keeps().await, "1000.at-1-0123456789");
    let done = polled.await.unwrap().unwrap()["output"].clone();
    assert_eq!((done["state"].as_str(), done["profile"].as_str(), done["integration"].as_str()), (Some("done"), Some(w.work.as_str()), Some("zoho-cliq")), "{done}");
    let traded = w.zoho.bodies()[0].clone();
    for part in ["grant_type=authorization_code", "code=1000.code-one", "code_verifier=", "client_id=1000.ABCDEFGHIJKLMNOPQRSTUVWX", &format!("client_secret={SECRET}"), "redirect_uri=https%3A%2F%2Fhub.example.com%2Foauth%2Fremote-mcp%2Fcallback"] {
        assert!(traded.contains(part), "{part} in {traded}");
    }
    assert!(!traded.contains("resource=") && !traded.contains("code-evil"), "{traded}");
    assert!(!traded.contains("scope="), "no `scope_in_token_request`, no scope there: {traded}");
    let kept = w.kept().expect("kept sealed on the hub");
    assert_eq!((kept.access_token.as_str(), kept.refresh_token.as_deref(), kept.client_secret.as_deref()), ("1000.at-1-0123456789", Some("1000.rt-1-0123456789"), Some(SECRET)));
    assert_eq!(kept.expires_at_ms, Some(T0 + 3_600_000));
    // itm_01MA7KBN3MNKNZXSTJW38FBPSA: a new profile (unchecked) whose way in
    // has a test of its own (`check`) is never signed in on the token alone:
    // the sheet's test that follows signs it in, staged here as it would.
    assert_eq!(w.profile().await.auth_state, ProfileAuthState::Unchecked, "never signed in before its test passes");
    common::signed_in(&w.hub, &w.work).await;
    assert_eq!(w.profile().await.auth_state, ProfileAuthState::Ok);
    let row = w.member.get("row", json!({ "kind": "integration_profile", "id": w.work })).to_string();
    assert!(!row.contains("rt-1") && !row.contains(SECRET) && !row.contains("at-1"), "no token or secret in the record: {row}");
    assert_eq!(w.member.done("integration.remote_mcp_oauth_poll", json!({ "flow_id": flow }))["output"]["state"], "done", "told again");

    // ------------------- a tailnet's name: the loopback address, pasted; a cancel
    let tail = w.member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "zoho-cliq", "profile_id": w.work, "callback_origin": "https://hub.tail" }))["output"].clone();
    assert_eq!((tail["callback_mode"].as_str(), tail["redirect_uri"].as_str()), (Some("paste"), Some(PASTE)), "no vendor takes a .tail name: {tail}");
    let tail_flow = tail["flow_id"].as_str().unwrap().to_owned();
    let wrong = w.member.cmd("integration.remote_mcp_oauth_finish", json!({ "flow_id": tail_flow, "returned_url": format!("{PASTE}?state=another&code=x") })).unwrap_err();
    assert!(wrong.to_string().contains("another sign-in"), "{wrong}");
    let cancelled = w.member.done("integration.remote_mcp_oauth_cancel", json!({ "flow_id": tail_flow }))["output"].clone();
    assert_eq!(cancelled["cancelled"], true, "{cancelled}");
    assert!(w.member.cmd("integration.remote_mcp_oauth_poll", json!({ "flow_id": tail_flow })).is_err(), "gone once called off");
    assert_eq!(w.zoho.bodies().len(), 1, "nothing traded for either");

    // ----------------------------------------- fresh: tested, nothing handed again
    assert_eq!(w.tested(None).await["ok"], true);

    // ------------------------ run out: renewed, its refresh token rotated, handed over
    w.clock.advance(3_600_000);
    assert_eq!(w.tested(Some("1000.at-2-0123456789")).await["ok"], true);
    assert!(w.zoho.bodies()[1].contains("grant_type=refresh_token&refresh_token=1000.rt-1-0123456789"), "{}", w.zoho.bodies()[1]);
    assert!(!w.zoho.bodies()[1].contains("scope="), "nor in a renewal: {}", w.zoho.bodies()[1]);
    assert_eq!(w.kept().unwrap().refresh_token.as_deref(), Some("1000.rt-2-0123456789"), "rotated");

    // ------------------------------- two calls at once: renewed once, handed once
    w.clock.advance(3_600_000);
    let (one, two) = (w.later("integration.profile_test", json!({ "integration_id": "zoho-cliq", "profile_id": w.work })), w.later("integration.profile_test", json!({ "integration_id": "zoho-cliq", "profile_id": w.work })));
    let (mut handed, mut probes) = (0, 0);
    while probes < 2 {
        let order = tokio::time::timeout(QUICK, w.node().until("the studio's order", order_of)).await.expect("asked");
        let result = match &order.op {
            IntegrationOp::ProfileSecretSet { .. } => {
                handed += 1;
                IntegrationResult::SecretsSaved { saved: vec![ENV.into()] }
            }
            IntegrationOp::Probe { .. } => {
                probes += 1;
                IntegrationResult::Probed { found: true, ok: true, reason: None }
            }
            other => panic!("{other:?}"),
        };
        w.node().send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result })).await;
    }
    assert!(one.await.unwrap().is_ok() && two.await.unwrap().is_ok());
    assert_eq!((w.zoho.refreshes(), handed), (2, 1), "one renewal and one handing over for both");

    // --------------------- a renewal reaching past reading: signed out, taken back
    w.clock.advance(3_600_000);
    *w.zoho.refresh_scope.lock().unwrap() = Some(json!("ZohoCliq.Chats.READ,ZohoCliq.Messages.CREATE"));
    let asked = w.later("integration.profile_test", json!({ "integration_id": "zoho-cliq", "profile_id": w.work }));
    w.clears().await;
    let said = asked.await.unwrap().unwrap()["output"].clone();
    assert_eq!(said["ok"], false, "{said}");
    assert!(said["error"].as_str().unwrap().contains("reaches past reading"), "{said}");
    assert!(w.kept().is_none(), "let go");
    let row = w.profile().await;
    assert_eq!((row.auth_state, row.auth_reason.as_deref()), (ProfileAuthState::Expired, Some("Sign-in ended, sign in again")));
    *w.zoho.refresh_scope.lock().unwrap() = None;

    // P2-2: signed out, it is refused, and the machine's token taken back again.
    let asked = w.later("integration.profile_test", json!({ "integration_id": "zoho-cliq", "profile_id": w.work }));
    w.clears().await;
    let said = asked.await.unwrap().unwrap()["output"].clone();
    assert!(said["ok"] == false && said["error"].as_str().unwrap().contains("not signed in"), "{said}");

    // ---------------------- signed in again; Zoho refuses its renewal for good
    w.sign_in("read_only").await;
    assert_eq!(w.profile().await.auth_state, ProfileAuthState::Ok);
    w.clock.advance(3_600_000);
    *w.zoho.refuse_refresh.lock().unwrap() = Some("invalid_code".into());
    let asked = w.later("integration.profile_test", json!({ "integration_id": "zoho-cliq", "profile_id": w.work }));
    w.clears().await;
    let said = asked.await.unwrap().unwrap()["output"].clone();
    assert!(said["ok"] == false && said["error"].as_str().unwrap().contains("invalid_code"), "{said}");
    assert!(w.kept().is_none() && w.profile().await.auth_state == ProfileAuthState::Expired);
    *w.zoho.refuse_refresh.lock().unwrap() = None;

    // ------------------- a hosted server's sign-in kept before: never handed over
    let hosted = RemoteMcpTokens { resource: "https://cliq.zohomcp.eu/mcp/message".into(), ..w.sign_in_tokens() };
    RemoteMcpTokenStore::new(w.hub.keys.clone()).save(&w.key, &hosted, w.clock.advance(0)).unwrap();
    let said = w.member.done("integration.profile_test", json!({ "integration_id": "zoho-cliq", "profile_id": w.work }))["output"].clone();
    assert!(said["ok"] == false && said["error"].as_str().unwrap().contains("needs you to sign in again"), "{said}");
    let _ = w.hub.keys.drop_secret(&w.key);

    // -------------------- the hub's refresher: renews, hands over, waits after a failure
    let token = w.sign_in("read_only").await;
    assert!(token.starts_with("1000.at-"));
    w.clock.advance(3_600_000);
    let before = w.zoho.refreshes();
    let way = w.hub.way.clone();
    let all = tokio::spawn(async move { pill_hub::integrations::oauth_pkce::refresh_all(&way).await });
    let renewed = w.keeps().await;
    all.await.unwrap();
    assert_eq!(w.zoho.refreshes(), before + 1);
    assert_eq!(w.kept().unwrap().access_token, renewed);
    // R2-P2-1: renewed while the studio is away. Its token cannot be handed
    // over, but that is never a failed renewal: nothing waits longer, and
    // the next tick after it is back hands the very token over, renewing
    // nothing again.
    w.clock.advance(3_600_000);
    w.away().await;
    let before = w.zoho.refreshes();
    pill_hub::integrations::oauth_pkce::refresh_all(&w.hub.way).await;
    assert_eq!(w.zoho.refreshes(), before + 1, "renewed with the machine away");
    let renewed = w.kept().unwrap().access_token;
    w.back().await;
    let way = w.hub.way.clone();
    let all = tokio::spawn(async move { pill_hub::integrations::oauth_pkce::refresh_all(&way).await });
    assert_eq!(w.keeps().await, renewed, "handed over on the next tick, not held back");
    all.await.unwrap();
    assert_eq!(w.zoho.refreshes(), before + 1, "nothing renewed again");

    w.clock.advance(3_600_000);
    *w.zoho.refuse_refresh.lock().unwrap() = Some("503".into());
    pill_hub::integrations::oauth_pkce::refresh_all(&w.hub.way).await;
    pill_hub::integrations::oauth_pkce::refresh_all(&w.hub.way).await;
    assert_eq!(w.zoho.refreshes(), before + 2, "a failed renewal is not tried again at once");
    assert!(w.kept().is_some(), "a server that fails for now signs nothing out");
    *w.zoho.refuse_refresh.lock().unwrap() = None;

    // ------------------- a raise kept, then lowered: let go on the machine too
    w.sign_in("standard").await;
    assert_eq!(w.profile().await.capability_tier, pill_proto::CapabilityTier::Standard, "raised with the sign-in");
    let lowered = w.later("integration.profile_update", json!({ "profile": w.work, "capability_tier": "read_only" }));
    w.clears().await;
    assert!(lowered.await.unwrap().is_ok());
    assert!(w.kept().is_none());
    let row = w.profile().await;
    assert_eq!((row.auth_state, row.auth_reason.as_deref()), (ProfileAuthState::Expired, Some("Level lowered, sign in again")));
}

/// The stack of a worker in the test below: three quarters of tokio's
/// default 2 MiB, on which every other test here runs its hub.
const MARGIN_STACK: usize = 1536 * 1024;

/// The deepest way an owner's setup command goes: a profile's test that
/// renews its sign-in, is refused for good, signs it out and has the machine
/// give its token back, all awaited on the one worker that reads the socket.
/// Grown past this it overflows here before it does on a default stack: build
/// what grew with `built_on_heap` (wiki `engineering/hub-debug-stack-headroom`).
#[test]
fn a_sign_in_let_go_by_its_test_leaves_a_quarter_of_the_stack_to_spare() {
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(4).thread_stack_size(MARGIN_STACK).enable_all().build().unwrap();
    runtime.block_on(async {
        let mut w = World::open("oauth-pkce-margin").await;
        w.sign_in("read_only").await;
        w.clock.advance(3_600_000);
        *w.zoho.refuse_refresh.lock().unwrap() = Some("invalid_code".into());
        let asked = w.later("integration.profile_test", json!({ "integration_id": "zoho-cliq", "profile_id": w.work }));
        w.clears().await;
        let said = asked.await.unwrap().unwrap()["output"].clone();
        assert!(said["ok"] == false && said["error"].as_str().unwrap().contains("invalid_code"), "{said}");
        assert!(w.kept().is_none(), "let go");
    });
}

/// A renewal that says `"scope": null` is kept, and one refused with
/// `invalid_scope` (the client's allowed scopes narrowed after the sign-in)
/// tells the profile it needs a new sign-in without letting this one go: told
/// once, nothing taken back, and good again once the scopes are allowed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_renewal_refused_for_its_scopes_asks_for_a_sign_in_and_keeps_the_one_it_has() {
    let mut w = World::open("oauth-pkce-invalid-scope").await;
    w.sign_in("read_only").await;

    w.clock.advance(3_600_000);
    *w.zoho.refresh_scope.lock().unwrap() = Some(Value::Null);
    let asked = w.later("integration.profile_test", json!({ "integration_id": "zoho-cliq", "profile_id": w.work }));
    let renewed = w.keeps().await;
    w.probed().await;
    assert_eq!(asked.await.unwrap().unwrap()["output"]["ok"], true, "`null` is as left out");
    assert_eq!(w.kept().unwrap().access_token, renewed);
    *w.zoho.refresh_scope.lock().unwrap() = None;

    w.clock.advance(3_600_000);
    let (before, good) = (w.kept().unwrap(), w.profile().await);
    assert_eq!(good.auth_state, ProfileAuthState::Ok);
    *w.zoho.refuse_refresh.lock().unwrap() = Some("invalid_scope".into());
    pill_hub::integrations::oauth_pkce::refresh_all(&w.hub.way).await;
    let told = w.told().await;
    assert_eq!((told.auth_state, told.auth_reason.as_deref()), (ProfileAuthState::Expired, Some(pill_hub::integrations::oauth_pkce::SIGNED_OUT_REASON)));
    assert_eq!(told.health_incident_epoch, good.health_incident_epoch + 1, "an incident, so the owner's assistant is told");

    // Asked again: refused, saying why; the sign-in still kept as it was, the
    // profile told nothing new.
    let said = w.member.done("integration.profile_test", json!({ "integration_id": "zoho-cliq", "profile_id": w.work }))["output"].clone();
    let error = said["error"].as_str().unwrap();
    assert!(said["ok"] == false && error.contains("invalid_scope") && error.contains("in the provider's app settings, then sign in again"), "{said}");
    let kept = w.kept().expect("the sign-in is never let go");
    assert_eq!((kept.access_token, kept.refresh_token), (before.access_token, before.refresh_token));
    assert_eq!(w.profile().await.rev, told.rev, "told once");

    // The scopes allowed again: renewed with the sign-in it kept, and good
    // again as it is, before its test runs. The first order the studio is
    // sent since is the new token: none was taken back.
    *w.zoho.refuse_refresh.lock().unwrap() = None;
    let asked = w.later("integration.profile_test", json!({ "integration_id": "zoho-cliq", "profile_id": w.work }));
    let renewed = w.keeps().await;
    let row = w.profile().await;
    assert_eq!((row.auth_state, row.auth_reason), (ProfileAuthState::Ok, None), "good again by the renewal, not by a check");
    w.probed().await;
    assert_eq!(asked.await.unwrap().unwrap()["output"]["ok"], true);
    assert_eq!(w.kept().unwrap().access_token, renewed);
    assert_eq!(w.profile().await.auth_state, ProfileAuthState::Ok);
}

/// A renewal finds good again only a profile its own refusal marked: one no
/// check ever found good still waits for its test, and one expired for
/// another reason stays so.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_renewal_finds_good_only_what_its_own_refusal_marked() {
    let ended = Some(pill_hub::integrations::oauth_pkce::SIGNED_OUT_REASON);
    let mut w = World::open("oauth-pkce-renewed-again").await;
    w.sign_in_untested("read_only").await;
    assert_eq!(w.profile().await.auth_state, ProfileAuthState::Unchecked);

    // --------------------------- never found good: renewed, still to be tested
    w.clock.advance(3_600_000);
    *w.zoho.refuse_refresh.lock().unwrap() = Some("invalid_scope".into());
    let said = w.member.done("integration.profile_test", json!({ "integration_id": "zoho-cliq", "profile_id": w.work }))["output"].clone();
    assert_eq!(said["ok"], false, "{said}");
    let told = w.profile().await;
    assert_eq!((told.auth_state, told.auth_reason.as_deref()), (ProfileAuthState::Expired, ended));
    *w.zoho.refuse_refresh.lock().unwrap() = None;
    let asked = w.later("integration.profile_test", json!({ "integration_id": "zoho-cliq", "profile_id": w.work }));
    w.keeps().await;
    let row = w.profile().await;
    assert_eq!((row.auth_state, row.auth_reason.as_deref()), (ProfileAuthState::Expired, ended), "its test has not passed yet");
    w.probed().await;
    assert_eq!(asked.await.unwrap().unwrap()["output"]["ok"], true);

    // ------------------------------- expired for another reason: left as it is
    common::signed_in(&w.hub, &w.work).await;
    let other = pill_proto::Command::HubIntegrationProfileChecked(pill_proto::IntegrationProfileChecked::found(w.work.parse().unwrap(), ProfileAuthState::Expired, Some("its check said no".into())));
    w.hub.record.hub("test-expired-otherwise".to_owned(), other).await.unwrap();
    w.clock.advance(3_600_000);
    let asked = w.later("integration.profile_test", json!({ "integration_id": "zoho-cliq", "profile_id": w.work }));
    w.keeps().await;
    let row = w.profile().await;
    assert_eq!((row.auth_state, row.auth_reason.as_deref()), (ProfileAuthState::Expired, Some("its check said no")));
    w.probed().await;
    assert_eq!(asked.await.unwrap().unwrap()["output"]["ok"], true);
}

/// A renewal refused with `invalid_scope` never writes over why a profile is
/// expired already, however lately it was found so: the next renewal that
/// works would else find it good past the check that failed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_scope_refusal_keeps_the_reason_another_check_gave() {
    const NO: &str = "its check said no";
    let mut w = World::open("oauth-pkce-invalid-scope-reason").await;
    for meanwhile in [false, true] {
        w.sign_in("read_only").await;
        assert_eq!(w.profile().await.auth_state, ProfileAuthState::Ok);
        let (record, work) = (w.hub.record.clone(), w.work.clone());
        let check_fails = async move {
            let no = pill_proto::Command::HubIntegrationProfileChecked(pill_proto::IntegrationProfileChecked::found(work.parse().unwrap(), ProfileAuthState::Expired, Some(NO.into())));
            record.hub(format!("test-check-said-no:{meanwhile}"), no).await.unwrap();
        };
        if meanwhile {
            // As the provider is asked, after the renewal read the profile.
            let on = tokio::runtime::Handle::current();
            *w.zoho.on_refresh.lock().unwrap() = Some(Box::new(move || tokio::task::block_in_place(|| on.block_on(check_fails))));
        } else {
            check_fails.await;
        }
        w.clock.advance(3_600_000);
        *w.zoho.refuse_refresh.lock().unwrap() = Some("invalid_scope".into());
        let said = w.member.done("integration.profile_test", json!({ "integration_id": "zoho-cliq", "profile_id": w.work }))["output"].clone();
        assert!(said["ok"] == false && said["error"].as_str().unwrap().contains("invalid_scope"), "{said}");
        let told = w.profile().await;
        assert_eq!((told.auth_state, told.auth_reason.as_deref()), (ProfileAuthState::Expired, Some(NO)), "meanwhile: {meanwhile}");

        // The scopes allowed again: renewed, and still for its test to pass.
        *w.zoho.refuse_refresh.lock().unwrap() = None;
        let asked = w.later("integration.profile_test", json!({ "integration_id": "zoho-cliq", "profile_id": w.work }));
        w.keeps().await;
        let row = w.profile().await;
        assert_eq!((row.auth_state, row.auth_reason.as_deref()), (ProfileAuthState::Expired, Some(NO)), "meanwhile: {meanwhile}");
        w.probed().await;
        assert_eq!(asked.await.unwrap().unwrap()["output"]["ok"], true);
        assert_eq!(w.profile().await.auth_state, ProfileAuthState::Ok);
    }
}

/// A profile whose program is missing, or whose machine's permission was
/// taken back, is told it needs its scopes in words of its own: the renewal
/// that works once they are allowed mends neither, so the profile waits for a
/// check to pass.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_scope_refusal_never_has_a_renewal_mend_a_profile_broken_another_way() {
    let refused = Some(pill_hub::integrations::oauth_pkce::SCOPES_REFUSED_REASON);
    let mut w = World::open("oauth-pkce-invalid-scope-broken").await;
    for broken in [ProfileAuthState::MissingBinary, ProfileAuthState::PermissionRevoked] {
        w.sign_in("read_only").await;
        assert_eq!(w.profile().await.auth_state, ProfileAuthState::Ok);
        let check = pill_proto::Command::HubIntegrationProfileChecked(pill_proto::IntegrationProfileChecked::found(w.work.parse().unwrap(), broken, Some("its check said so".into())));
        w.hub.record.hub(format!("test-broken:{}", broken.as_str()), check).await.unwrap();
        w.clock.advance(3_600_000);
        *w.zoho.refuse_refresh.lock().unwrap() = Some("invalid_scope".into());
        // Told once, however often it is refused.
        let mut revs = Vec::new();
        for _ in 0..2 {
            let said = w.member.done("integration.profile_test", json!({ "integration_id": "zoho-cliq", "profile_id": w.work }))["output"].clone();
            assert!(said["ok"] == false && said["error"].as_str().unwrap().contains("invalid_scope"), "{said}");
            let told = w.told().await;
            assert_eq!((told.auth_state, told.auth_reason.as_deref()), (ProfileAuthState::Expired, refused), "{broken:?}");
            revs.push(told.rev);
        }
        assert_eq!(revs[0], revs[1], "{broken:?}: told once");

        // The scopes allowed again: renewed, and still for its test to pass.
        *w.zoho.refuse_refresh.lock().unwrap() = None;
        let asked = w.later("integration.profile_test", json!({ "integration_id": "zoho-cliq", "profile_id": w.work }));
        w.keeps().await;
        let row = w.profile().await;
        assert_eq!((row.auth_state, row.auth_reason.as_deref()), (ProfileAuthState::Expired, refused), "{broken:?}: not mended by the renewal");
        w.probed().await;
        assert_eq!(asked.await.unwrap().unwrap()["output"]["ok"], true);
        assert_eq!(w.profile().await.auth_state, ProfileAuthState::Ok);
    }
}

/// A renewal refused with `invalid_scope` while a newer sign-in was kept says
/// nothing of the profile: the refusal was the earlier sign-in's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_scope_refusal_never_speaks_for_a_sign_in_kept_meanwhile() {
    let mut w = World::open("oauth-pkce-invalid-scope-cas").await;
    w.sign_in("read_only").await;
    w.clock.advance(3_600_000);
    let access = "1000.at-newer-0123456789";
    let newer = RemoteMcpTokens { access_token: access.into(), refresh_token: Some("1000.rt-newer-0123456789".into()), expires_at_ms: Some(w.clock.advance(0) + 3_600_000), ..w.kept().unwrap() };
    let good = w.profile().await;
    assert_eq!(good.auth_state, ProfileAuthState::Ok);
    *w.zoho.refuse_refresh.lock().unwrap() = Some("invalid_scope".into());
    w.meanwhile(newer.clone());
    let before = w.zoho.refreshes();
    let said = w.member.done("integration.profile_test", json!({ "integration_id": "zoho-cliq", "profile_id": w.work }))["output"].clone();
    assert_eq!(w.zoho.refreshes(), before + 1);
    let error = said["error"].as_str().unwrap();
    assert!(said["ok"] == false && error.contains("invalid_scope") && error.contains("it was changed meanwhile"), "{said}");
    let row = w.profile().await;
    assert_eq!((row.auth_state, row.auth_reason, row.rev, row.health_incident_epoch), (ProfileAuthState::Ok, None, good.rev, good.health_incident_epoch), "never marked expired");
    let kept = w.kept().expect("the newer sign-in is kept");
    assert_eq!((kept.access_token.as_str(), kept.refresh_token), (access, newer.refresh_token));

    // The newer one is handed over, needing no renewal.
    *w.zoho.refuse_refresh.lock().unwrap() = None;
    assert_eq!(w.tested(Some(access)).await["ok"], true);
    assert_eq!(w.zoho.refreshes(), before + 1);
}

/// A program's sign-in takes its return as the browser gives it, too: traded
/// for the redirect address it was started with, a paste for anywhere else
/// refused first with nothing traded.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_programs_return_is_pasted_as_the_browser_gives_it() {
    let mut w = World::open("oauth-pkce-cli-pasted").await;
    for (n, shape) in ["127.0.0.1:51180?{q}", "\"https://127.0.0.1:51180/?{q}\"", "{q}"].into_iter().enumerate() {
        let started = w.member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "zoho-cliq", "profile_id": w.work, "secrets": { "client_secret": SECRET } }))["output"].clone();
        assert_eq!(started["redirect_uri"].as_str(), Some(PASTE), "{started}");
        let (flow, state) = (started["flow_id"].as_str().unwrap().to_owned(), param(started["authorize_url"].as_str().unwrap(), "state"));
        let query = format!("state={state}&code=4/1000.code-pasted-{n}&location=eu");
        for wrong in ["127.0.0.1:9999/?{q}", "evil.example/?{q}", "ftp://127.0.0.1:51180/?{q}", "user@127.0.0.1:51180/?{q}", "/wrong?{q}"] {
            let pasted = wrong.replace("{q}", &query);
            let said = w.member.cmd("integration.remote_mcp_oauth_finish", json!({ "flow_id": flow, "returned_url": pasted })).unwrap_err().to_string();
            assert!(said.contains("not the address this sign-in sends you back to"), "{pasted}: {said}");
        }
        assert_eq!(w.member.done("integration.remote_mcp_oauth_poll", json!({ "flow_id": flow }))["output"]["state"], "pending", "still waiting");
        assert_eq!(w.zoho.bodies().len(), n, "nothing traded for a refused paste");
        let done = w.later("integration.remote_mcp_oauth_finish", json!({ "flow_id": flow, "returned_url": shape.replace("{q}", &query) }));
        w.keeps().await;
        assert_eq!(done.await.unwrap().unwrap()["output"]["state"], "done", "{shape}");
        let traded = w.zoho.bodies().pop().unwrap();
        assert!(traded.contains(&format!("code=4%2F1000.code-pasted-{n}")) && traded.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A51180%2F"), "{shape}: {traded}");
    }
}

/// Its return caught on the studio's loopback (`oauth_loopback_capture`):
/// nothing pasted. It waits beside its flow as the hub's own callback puts
/// one, and the owner's poll finishes it through the same steps.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_programs_return_caught_on_a_machine_is_finished_by_the_owners_poll() {
    let zoho = Arc::new(Zoho::default());
    let mut w = World::open_offering("oauth-pkce-cli-caught", zoho.clone(), zoho, Some("oauth_loopback_capture")).await;
    let started = w.member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "zoho-cliq", "profile_id": w.work, "secrets": { "client_secret": SECRET } }))["output"].clone();
    let (flow, state) = (started["flow_id"].as_str().unwrap().to_owned(), param(started["authorize_url"].as_str().unwrap(), "state"));
    let order = w.node().until("the return to catch", |frame| if let HubFrame::OauthCapture(order) = frame { Some(order.clone()) } else { None }).await;
    assert_eq!((order.host.as_str(), order.port, order.path.as_str(), order.state.as_str()), ("127.0.0.1", 51180, "/", state.as_str()));
    let said = serde_json::to_string(&order).unwrap();
    assert!(!said.contains(SECRET) && !said.contains(CLIENT), "{said}");

    let query = format!("state={state}&code=1000.code-caught&location=eu");
    w.node().send(&NodeFrame::OauthCaptureCaught(OauthCaptureCaughtFrame { id: order.id.clone(), query })).await;
    w.node().until("its listeners called off", |frame| matches!(frame, HubFrame::OauthCaptureCancel(cancel) if cancel.id == order.id).then_some(())).await;
    assert_eq!(w.zoho.bodies().len(), 0, "nothing traded until the owner's own poll");
    let done = w.later("integration.remote_mcp_oauth_poll", json!({ "flow_id": flow }));
    w.keeps().await;
    assert_eq!(done.await.unwrap().unwrap()["output"]["state"], "done");
    let traded = w.zoho.bodies();
    assert!(traded.len() == 1 && traded[0].contains("code=1000.code-caught") && traded[0].contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A51180%2F"), "{traded:?}");

    // A port of the caller's own: a client whose server takes any loopback
    // port alone is sent there (Google's). This one's address stays, and is
    // caught as before.
    let start = |w: &mut World, port: u16| {
        let started = w.member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "zoho-cliq", "profile_id": w.work, "secrets": { "client_secret": SECRET }, "redirect_port": port }))["output"].clone();
        assert_eq!(started["redirect_uri"].as_str(), Some(PASTE));
        assert_eq!(param(started["authorize_url"].as_str().unwrap(), "redirect_uri"), PASTE);
        param(started["authorize_url"].as_str().unwrap(), "state")
    };
    let state = start(&mut w, 49200);
    let order = w.node().until("the return to catch", |frame| if let HubFrame::OauthCapture(order) = frame { Some(order.clone()) } else { None }).await;
    assert_eq!((order.port, order.state.as_str()), (51180, state.as_str()));
    // Unless it is the very port the caller listens on.
    start(&mut w, 51180);
    while let Ok(frame) = w.node().next(std::time::Duration::from_millis(400)).await {
        assert!(!matches!(frame, HubFrame::OauthCapture(_)), "{frame:?}");
    }
}

/// `itm_01MASTNR3NB76FK9M3RH3V4EF9`: a program's sign-in comes back to the
/// app's own page from a hub on a name no vendor takes, and is finished with
/// that page's return as the browser sent it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_programs_sign_in_comes_back_to_the_apps_own_page() {
    const PAGE: &str = "https://app.pill.link/oauth/callback";
    let zoho = Arc::new(Zoho::default());
    let mut w = World::open_offering("oauth-pkce-cli-page", zoho.clone(), zoho, Some("oauth_loopback_capture")).await;
    let started = w.member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "zoho-cliq", "profile_id": w.work, "secrets": { "client_secret": SECRET }, "callback_origin": "https://hub.tail", "bounce_origin": "https://app.pill.link", "connected_redirect": true }))["output"].clone();
    assert_eq!((started["callback_mode"].as_str(), started["redirect_uri"].as_str()), (Some("bounce"), Some(PAGE)), "{started}");
    let (flow, state) = (started["flow_id"].as_str().unwrap().to_owned(), param(started["authorize_url"].as_str().unwrap(), "state"));
    assert_eq!(param(started["authorize_url"].as_str().unwrap(), "redirect_uri"), PAGE);
    let query = format!("state={state}&code=1000.code-page&location=eu&iss=https%3A%2F%2Faccounts.zoho.eu");
    let elsewhere = w.member.cmd("integration.remote_mcp_oauth_finish", json!({ "flow_id": flow, "returned_url": format!("https://evil.example.com/oauth/callback?{query}") })).unwrap_err().to_string();
    assert!(elsewhere.contains("not the address this sign-in sends you back to") && !elsewhere.contains("code-page"), "{elsewhere}");
    let done = w.later("integration.remote_mcp_oauth_finish", json!({ "flow_id": flow, "returned_url": format!("{PAGE}?{query}") }));
    w.keeps().await;
    assert_eq!(done.await.unwrap().unwrap()["output"]["state"], "done");
    let traded = w.zoho.bodies();
    assert!(traded.len() == 1 && traded[0].contains("code=1000.code-page") && traded[0].contains("redirect_uri=https%3A%2F%2Fapp.pill.link%2Foauth%2Fcallback"), "{traded:?}");
}

/// A sign-in kept while a renewal is in flight (the renewal's write refused
/// as stale, what is kept read again): a hosted MCP server's is refused,
/// never handed to the machine and never let go; a program's is the one
/// handed over, not the renewal's own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_in_kept_while_a_renewal_is_in_flight_is_checked_again() {
    let mut w = World::open("oauth-pkce-cas").await;
    w.sign_in("read_only").await;

    // ------------- a hosted server's sign-in lands mid-renewal: refused, kept
    w.clock.advance(3_600_000);
    let hosted = RemoteMcpTokens { resource: "https://cliq.zohomcp.eu/mcp/message".into(), ..w.sign_in_tokens() };
    w.meanwhile(hosted.clone());
    let before = w.zoho.refreshes();
    let said = w.later("integration.profile_test", json!({ "integration_id": "zoho-cliq", "profile_id": w.work })).await.unwrap().unwrap()["output"].clone();
    assert_eq!(w.zoho.refreshes(), before + 1, "renewed, its write refused as stale: what is kept read again");
    assert!(said["ok"] == false && said["error"].as_str().unwrap().contains("needs you to sign in again"), "{said}");
    let kept = w.kept().expect("the hosted sign-in is never let go");
    assert_eq!((kept.access_token.as_str(), kept.resource.as_str()), (hosted.access_token.as_str(), hosted.resource.as_str()));
    assert_eq!(w.profile().await.auth_state, ProfileAuthState::Ok, "never signed out");
    // Nothing was sent to the studio for it: the first order it is sent
    // after is the one this asks for (a token taken back, nothing kept).
    let _ = w.hub.keys.drop_secret(&w.key);
    let asked = w.later("integration.profile_test", json!({ "integration_id": "zoho-cliq", "profile_id": w.work }));
    w.clears().await;
    let said = asked.await.unwrap().unwrap()["output"].clone();
    assert!(said["ok"] == false && said["error"].as_str().unwrap().contains("not signed in"), "{said}");

    // ---------- a program's sign-in lands mid-renewal: the one handed over
    w.sign_in("read_only").await;
    w.clock.advance(3_600_000);
    let landed = RemoteMcpTokens { access_token: "1000.at-landed-0123456789".into(), refresh_token: Some("1000.rt-landed-0123456789".into()), expires_at_ms: Some(w.clock.advance(0) + 3_600_000), ..w.kept().unwrap() };
    assert!(landed.resource.is_empty());
    w.meanwhile(landed.clone());
    let before = w.zoho.refreshes();
    assert_eq!(w.tested(Some("1000.at-landed-0123456789")).await["ok"], true, "the newer sign-in, not the renewal's discarded token");
    assert_eq!(w.zoho.refreshes(), before + 1);
    let kept = w.kept().unwrap();
    assert_eq!((kept.access_token.as_str(), kept.refresh_token.as_deref(), kept.resource.as_str()), ("1000.at-landed-0123456789", Some("1000.rt-landed-0123456789"), ""), "the newer sign-in kept");
}

/// The very sign-in a renewal read, let go and kept again while it was in
/// flight (a lowering that was refused): spent now, so the renewed one takes
/// its place, never the other way round.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_in_put_back_while_it_is_renewed_is_replaced_by_the_renewed_one() {
    let mut w = World::open("oauth-pkce-put-back").await;
    w.sign_in("read_only").await;
    w.clock.advance(3_600_000);
    w.meanwhile(w.kept().unwrap());
    assert_eq!(w.tested(Some("1000.at-2-0123456789")).await["ok"], true, "the renewed one handed over");
    assert_eq!(w.kept().unwrap().refresh_token.as_deref(), Some("1000.rt-2-0123456789"), "never the spent one kept");
}

/// A renewal that would sign the profile out (reaching past reading, or
/// refused for good) lets go only the sign-in it read: one kept or let go
/// while it is in flight is left as it is, nothing is taken back from the
/// machine, the profile is never marked signed out, and the call fails all
/// the same. The hub's refresher leaves a hosted server's sign-in alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_out_lets_go_only_the_sign_in_it_read() {
    let mut w = World::open("oauth-pkce-sign-out-cas").await;
    w.sign_in("read_only").await;
    let past_reading = || Some(json!("ZohoCliq.Chats.READ,ZohoCliq.Messages.CREATE"));

    // ------------------------------ the refresher leaves a hosted sign-in alone
    // First, before any failed renewal puts the next one off: nothing else
    // holds the refresher back here.
    let _ = w.hub.keys.drop_secret(&w.key);
    let hosted = RemoteMcpTokens { resource: "https://cliq.zohomcp.eu/mcp/message".into(), ..w.sign_in_tokens() };
    RemoteMcpTokenStore::new(w.hub.keys.clone()).save(&w.key, &hosted, w.clock.advance(0)).unwrap();
    w.clock.advance(3_600_000);
    let before = w.zoho.refreshes();
    pill_hub::integrations::oauth_pkce::refresh_all(&w.hub.way).await;
    pill_hub::integrations::oauth_pkce::refresh_all(&w.hub.way).await;
    assert_eq!(w.zoho.refreshes(), before, "never renewed");
    let kept = w.kept().expect("the hosted sign-in is never let go");
    assert_eq!((kept.access_token.as_str(), kept.resource.as_str()), (hosted.access_token.as_str(), hosted.resource.as_str()));
    assert_eq!(w.profile().await.auth_state, ProfileAuthState::Ok);
    let _ = w.hub.keys.drop_secret(&w.key);
    w.sign_in("read_only").await;

    // ------- a hosted server's sign-in lands mid-renewal that would sign out
    for (scope, refusal) in [(past_reading(), None), (None, Some("invalid_code".to_owned()))] {
        w.clock.advance(3_600_000);
        *w.zoho.refresh_scope.lock().unwrap() = scope;
        *w.zoho.refuse_refresh.lock().unwrap() = refusal;
        let hosted = RemoteMcpTokens { resource: "https://cliq.zohomcp.eu/mcp/message".into(), ..w.sign_in_tokens() };
        w.meanwhile(hosted.clone());
        let before = w.zoho.refreshes();
        let said = w.later("integration.profile_test", json!({ "integration_id": "zoho-cliq", "profile_id": w.work })).await.unwrap().unwrap()["output"].clone();
        assert_eq!(w.zoho.refreshes(), before + 1);
        assert!(said["ok"] == false && said["error"].as_str().unwrap().contains("needs you to sign in again"), "{said}");
        let kept = w.kept().expect("the hosted sign-in is never let go");
        assert_eq!((kept.access_token.as_str(), kept.resource.as_str()), (hosted.access_token.as_str(), hosted.resource.as_str()));
        assert_eq!(w.profile().await.auth_state, ProfileAuthState::Ok, "never signed out");
        *w.zoho.refresh_scope.lock().unwrap() = None;
        *w.zoho.refuse_refresh.lock().unwrap() = None;
        // Nothing was sent to the studio for it: the first order after is
        // the next sign-in's token, never a token taken back.
        let _ = w.hub.keys.drop_secret(&w.key);
        w.sign_in("read_only").await;
    }

    // -------- a program's newer sign-in lands mid-renewal that would sign out
    for (n, (scope, refusal)) in [(past_reading(), None), (None, Some("invalid_code".to_owned()))].into_iter().enumerate() {
        w.clock.advance(3_600_000);
        *w.zoho.refresh_scope.lock().unwrap() = scope;
        *w.zoho.refuse_refresh.lock().unwrap() = refusal;
        let access = format!("1000.at-newer-{n}-0123456789");
        let newer = RemoteMcpTokens { access_token: access.clone(), refresh_token: Some(format!("1000.rt-newer-{n}-0123456789")), expires_at_ms: Some(w.clock.advance(0) + 3_600_000), ..w.kept().unwrap() };
        assert!(newer.resource.is_empty());
        w.meanwhile(newer.clone());
        let before = w.zoho.refreshes();
        let said = w.later("integration.profile_test", json!({ "integration_id": "zoho-cliq", "profile_id": w.work })).await.unwrap().unwrap()["output"].clone();
        assert_eq!(w.zoho.refreshes(), before + 1);
        assert!(said["ok"] == false && said["error"].as_str().unwrap().contains("a newer sign-in was kept meanwhile"), "fails, handing nothing over: {said}");
        let kept = w.kept().expect("the newer sign-in is never let go");
        assert_eq!((kept.access_token.as_str(), kept.refresh_token.as_deref()), (access.as_str(), newer.refresh_token.as_deref()));
        assert_eq!(w.profile().await.auth_state, ProfileAuthState::Ok, "never signed out");
        *w.zoho.refresh_scope.lock().unwrap() = None;
        *w.zoho.refuse_refresh.lock().unwrap() = None;
        // Nothing was taken back from the studio: the first order after is
        // the newer token, handed over.
        let before = w.zoho.refreshes();
        assert_eq!(w.tested(Some(&access)).await["ok"], true);
        assert_eq!(w.zoho.refreshes(), before, "the newer sign-in needs no renewal");
    }

    // ---------------- let go mid-renewal refused for good: never marked again
    w.clock.advance(3_600_000);
    *w.zoho.refuse_refresh.lock().unwrap() = Some("invalid_code".into());
    let (keys, key) = (w.hub.keys.clone(), w.key.clone());
    *w.zoho.on_refresh.lock().unwrap() = Some(Box::new(move || {
        keys.drop_secret(&key).unwrap();
    }));
    let before = w.zoho.refreshes();
    let said = w.later("integration.profile_test", json!({ "integration_id": "zoho-cliq", "profile_id": w.work })).await.unwrap().unwrap()["output"].clone();
    assert_eq!(w.zoho.refreshes(), before + 1);
    assert!(said["ok"] == false && said["error"].as_str().unwrap().contains("was signed out meanwhile"), "{said}");
    assert!(w.kept().is_none());
    let row = w.profile().await;
    assert_eq!(row.auth_state, ProfileAuthState::Ok, "never marked signed out by the renewal");
    assert_ne!(row.auth_reason.as_deref(), Some("Sign-in ended, sign in again"));
    *w.zoho.refuse_refresh.lock().unwrap() = None;
    w.sign_in("read_only").await;

}

impl World {
    /// `tokens` kept under the profile's key inside the next renewal.
    fn meanwhile(&self, tokens: RemoteMcpTokens) {
        let (keys, key, now) = (self.hub.keys.clone(), self.key.clone(), self.clock.advance(0));
        *self.zoho.on_refresh.lock().unwrap() = Some(Box::new(move || {
            RemoteMcpTokenStore::new(keys).save(&key, &tokens, now).unwrap();
        }));
    }

    /// A kept sign-in's shape, for one written by hand.
    fn sign_in_tokens(&self) -> RemoteMcpTokens {
        RemoteMcpTokens {
            access_token: "1000.at-hosted-0123456789".into(),
            refresh_token: Some("1000.rt-hosted-0123456789".into()),
            expires_at_ms: Some(self.clock.advance(0) + 3_600_000),
            token_type: "Bearer".into(),
            granted_scope: Default::default(),
            signed_in_scopes: Vec::new(),
            issuer: "https://cliq.zohomcp.eu".into(),
            token_endpoint: TOKEN.into(),
            revocation_endpoint: None,
            client_id: "dcr-client".into(),
            client_secret: None,
            auth_method: pill_plugin::integration::TokenEndpointAuthMethod::None,
            resource: String::new(),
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
        }
    }
}

const DESK_TOKEN: &str = "https://acme.zendesk.com/oauth/tokens";
const DESK_ENV: &str = "ZENDESK_ACCESS_TOKEN";

/// Zendesk's token endpoint, scripted to the strictest reading of its guide:
/// a code or a renewal is granted the scopes its request names, or `read
/// write` where it names none.
#[derive(Default)]
struct Zendesk {
    seen: Mutex<Vec<String>>,
    minted: AtomicU32,
    /// The `scope` it answers whatever it is asked: the inner `None` leaves
    /// it out of the answer.
    says: Mutex<Option<Option<Value>>>,
}

impl Zendesk {
    fn last(&self) -> String {
        self.seen.lock().unwrap().last().cloned().unwrap_or_default()
    }
}

impl Transport for Zendesk {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        assert_eq!((request.method, request.url.as_str()), ("POST", DESK_TOKEN));
        let body = String::from_utf8(request.body.clone()).unwrap();
        self.seen.lock().unwrap().push(body.clone());
        let asked = param(&format!("?{body}"), "scope").replace("%3A", ":");
        let scope = self.says.lock().unwrap().clone().unwrap_or_else(|| Some(json!(if asked.is_empty() { "read write".to_owned() } else { asked })));
        let n = self.minted.fetch_add(1, Ordering::SeqCst) + 1;
        let mut answer = json!({ "access_token": format!("zd-at-{n}-0123456789"), "refresh_token": format!("zd-rt-{n}-0123456789"), "token_type": "bearer", "expires_in": 1800, "refresh_token_expires_in": 2_592_000 });
        if let Some(scope) = scope {
            answer["scope"] = scope;
        }
        Ok(HttpResponse { status: 200, headers: vec![("content-type".into(), "application/json".into())], body: answer.to_string().into_bytes() })
    }
}

/// Zendesk (`scope_in_token_request`): the token request names the level's
/// own scopes, so neither level is given Zendesk's default `read write`; a
/// server that grants it all the same is refused at both levels, and so is
/// a renewal that reaches past what was asked for.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn zendesk_is_asked_for_a_levels_own_scopes_and_held_to_them_at_every_level() {
    let desk = Arc::new(Zendesk::default());
    let mut w = World::open_on("oauth-pkce-zendesk", Arc::default(), desk.clone()).await;
    w.member.done("integration.connect", json!({ "integration_id": "zendesk", "default_node": STUDIO }));
    let levels = [("read_only", "read", "scope=read&client_id=pill"), ("standard", "read tickets:write users:write organizations:write", "scope=read%20tickets%3Awrite%20users%3Awrite%20organizations%3Awrite&client_id=pill")];
    for (tier, scopes, sent) in levels {
        let profile = w.member.created("integration.profile_add", json!({ "integration_id": "zendesk", "name": tier, "slug": tier.replace('_', "-"), "capability_tier": tier, "fields": { "subdomain": "acme", "client_id": "pill" } }));
        let kept = |w: &World| RemoteMcpTokenStore::new(w.hub.keys.clone()).load(&token_key("zendesk", Some(&profile))).map(|(tokens, _)| tokens);
        let finish = |w: &mut World| {
            let started = w.member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "zendesk", "profile_id": profile }))["output"].clone();
            let authorize = started["authorize_url"].as_str().unwrap().to_owned();
            assert!(authorize.starts_with("https://acme.zendesk.com/oauth/authorizations/new?"), "{authorize}");
            assert_eq!(param(&authorize, "scope").replace("%3A", ":"), scopes, "{tier}: {authorize}");
            w.later("integration.remote_mcp_oauth_finish", json!({ "flow_id": started["flow_id"], "returned_url": format!("{PASTE}?state={}&code=c0de", param(&authorize, "state")) }))
        };

        // Granted more than was asked for, or an answer that does not say:
        // refused, nothing kept, and no token handed to the machine.
        let past = if tier == "read_only" { "granted more than reading" } else { "granted more than was asked for" };
        let unclear = "did not say what it granted";
        let silent = [None, Some(Value::Null), Some(json!(["read"])), Some(json!("")), Some(json!("  ")), Some(json!(",,"))];
        for (says, why) in std::iter::once((Some(json!("read write")), past)).chain(silent.iter().cloned().map(|says| (says, unclear))) {
            *desk.says.lock().unwrap() = Some(says.clone());
            let refused = finish(&mut w).await.unwrap().unwrap_err().to_string();
            assert!(refused.contains(why), "{tier}, {says:?}: {refused}");
            assert!(desk.last().contains(sent), "{tier}: {}", desk.last());
            assert!(kept(&w).is_none(), "{tier}, {says:?}: nothing kept");
        }
        *desk.says.lock().unwrap() = None;

        // A renewal names the scopes again: granted them, kept. One that
        // reaches past them, or does not say, signs the profile out and
        // takes the machine's token back.
        let past = if tier == "read_only" { "reaches past reading" } else { "reaches past what was asked for" };
        for (says, why) in std::iter::once((Some(json!("read write")), past)).chain(silent.iter().cloned().map(|says| (says, "does not say what it reaches"))) {
            // As Zendesk answers: the level's scopes sent, granted and kept.
            // The first order the studio is sent is this sign-in's token.
            let done = finish(&mut w);
            let order = w.answers(IntegrationResult::SecretsSaved { saved: vec![DESK_ENV.into()] }).await;
            let IntegrationOp::ProfileSecretSet { integration_id, secrets, .. } = &order.op else { panic!("not a token handed over: {:?}", order.op) };
            assert_eq!((integration_id.as_str(), secrets.0.keys().map(String::as_str).collect::<Vec<_>>()), ("zendesk", vec![DESK_ENV]));
            assert_eq!(done.await.unwrap().unwrap()["output"]["state"], "done", "{tier}");
            let traded = desk.last();
            assert!(traded.contains(sent) && traded.contains("code_verifier=") && !traded.contains("client_secret"), "{tier}: {traded}");
            assert_eq!(kept(&w).unwrap().access_token, secrets.0[DESK_ENV]);
            common::signed_in(&w.hub, &profile).await;

            for _ in 0..2 {
                w.clock.advance(1_800_000);
                let asked = w.later("integration.profile_test", json!({ "integration_id": "zendesk", "profile_id": profile }));
                w.answers(IntegrationResult::SecretsSaved { saved: vec![DESK_ENV.into()] }).await;
                w.probed().await;
                assert_eq!(asked.await.unwrap().unwrap()["output"]["ok"], true, "{tier}");
                assert!(desk.last().contains("grant_type=refresh_token") && desk.last().contains(sent), "{tier}: {}", desk.last());
            }

            w.clock.advance(1_800_000);
            *desk.says.lock().unwrap() = Some(says.clone());
            let asked = w.later("integration.profile_test", json!({ "integration_id": "zendesk", "profile_id": profile }));
            let order = w.answers(IntegrationResult::SecretsCleared { cleared: vec![DESK_ENV.into()] }).await;
            assert!(matches!(&order.op, IntegrationOp::ProfileSecretClear { keys, .. } if keys == &vec![DESK_ENV.to_owned()]), "{tier}: {:?}", order.op);
            let said = asked.await.unwrap().unwrap()["output"].clone();
            assert!(said["ok"] == false && said["error"].as_str().unwrap().contains(why), "{tier}, {says:?}: {said}");
            assert!(kept(&w).is_none(), "{tier}: let go");
            *desk.says.lock().unwrap() = None;
        }
    }
}

/// A profile an earlier manifest let be made at `admin`, which Zendesk's
/// does not offer: signed in again with no level said, it is asked for
/// `standard`'s scopes and kept there; `admin` said outright is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_program_profile_at_a_level_no_longer_offered_signs_in_at_the_nearest_under_it() {
    use pill_proto::CapabilityTier;
    let mut w = World::open_on("oauth-pkce-stale-level", Arc::default(), Arc::new(Zendesk::default())).await;
    // Straight to the record, past the manifest's checks.
    let owner = pill_proto::Actor::Member { member: w.who["member"].as_str().unwrap().parse().unwrap() };
    let mut made = Vec::new();
    for (name, args) in [
        ("integration.connect", json!({ "integration_id": "zendesk", "default_node": STUDIO })),
        ("integration.profile_add", json!({ "integration_id": "zendesk", "name": "Desk", "slug": "desk", "capability_tier": "admin", "fields": { "subdomain": "acme", "client_id": "pill" } })),
    ] {
        let command: pill_proto::Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
        let applied = w.hub.record.apply(pill_proto::Envelope::new(format!("before-{name}"), owner.clone(), command)).await.unwrap_or_else(|why| panic!("{name}: {why:?}"));
        let pill_proto::Output::Created { row } = applied.output else { panic!("{name} made nothing: {:?}", applied.output) };
        made.push(row.id);
    }
    w.work = made.pop().unwrap();
    assert_eq!(w.profile().await.capability_tier, CapabilityTier::Admin);

    let refused = w.member.cmd("integration.remote_mcp_oauth_start", json!({ "integration_id": "zendesk", "profile_id": w.work, "tier": "admin" })).unwrap_err().to_string();
    assert!(refused.contains("offers no admin level"), "{refused}");
    assert_eq!(w.profile().await.capability_tier, CapabilityTier::Admin, "as it was");

    let started = w.member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "zendesk", "profile_id": w.work }))["output"].clone();
    let authorize = started["authorize_url"].as_str().unwrap().to_owned();
    assert_eq!(param(&authorize, "scope"), "read tickets:write users:write organizations:write", "standard's scopes: {authorize}");
    let done = w.later("integration.remote_mcp_oauth_finish", json!({ "flow_id": started["flow_id"], "returned_url": format!("{PASTE}?state={}&code=c0de", param(&authorize, "state")) }));
    let order = w.answers(IntegrationResult::SecretsSaved { saved: vec![DESK_ENV.into()] }).await;
    assert!(matches!(&order.op, IntegrationOp::ProfileSecretSet { .. }), "{:?}", order.op);
    assert_eq!(done.await.unwrap().unwrap()["output"]["state"], "done");
    assert_eq!(w.profile().await.capability_tier, CapabilityTier::Standard, "kept at the level it signed in at");
}

/// A profile lowered while its broader sign-in waits for the browser stays
/// lowered: the finish says why, keeps nothing and hands the machine nothing;
/// signed in again at the lower level, it is good.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_program_profile_lowered_while_it_signs_in_is_never_raised_back() {
    use pill_proto::CapabilityTier;
    let mut w = World::open("oauth-pkce-lowered").await;
    w.member.done("integration.profile_update", json!({ "profile": w.work, "capability_tier": "standard" }));
    let started = w.member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "zoho-cliq", "profile_id": w.work, "secrets": { "client_secret": SECRET } }))["output"].clone();
    let state = param(started["authorize_url"].as_str().unwrap(), "state");
    w.member.done("integration.profile_update", json!({ "profile": w.work, "capability_tier": "read_only" }));
    let returned = json!({ "flow_id": started["flow_id"], "returned_url": format!("{PASTE}?state={state}&code=1000.code-late&location=eu") });
    let refused = w.later("integration.remote_mcp_oauth_finish", returned).await.unwrap().unwrap_err().to_string();
    assert!(refused.contains("the profile's level was lowered while it signed in"), "{refused}");
    assert!(w.kept().is_none());
    let row = w.profile().await;
    assert_eq!((row.capability_tier, row.auth_state, row.auth_reason.as_deref()), (CapabilityTier::ReadOnly, ProfileAuthState::Expired, Some(pill_hub::remote_mcp_oauth::NARROWED_REASON)));
    // The first order the studio is sent is this sign-in's token.
    assert_eq!(w.sign_in("read_only").await, "1000.at-2-0123456789");
    let row = w.profile().await;
    assert_eq!((row.capability_tier, row.auth_state), (CapabilityTier::ReadOnly, ProfileAuthState::Ok));
}

// ------------------------------------------------------ WHOOP (`stdio_mcp`)

const WHOOP: &str = "whoop";
const WHOOP_ENV: &str = "WHOOP_TOKENS";
const WHOOP_SECRET: &str = "whoop-app-secret-0123456789";
const WHOOP_SCOPES: &str = "read:recovery read:cycles read:sleep read:workout read:profile read:body_measurement offline";

/// WHOOP's token endpoint, scripted: both tokens new at each renewal.
#[derive(Default)]
struct Strap {
    seen: Mutex<Vec<String>>,
}

impl Transport for Strap {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let mut seen = self.seen.lock().unwrap();
        seen.push(String::from_utf8_lossy(&request.body).into_owned());
        assert_eq!(request.url, "https://api.prod.whoop.com/oauth/oauth2/token");
        let n = seen.len();
        let body = json!({ "access_token": format!("whoop-at-{n}-0123456789"), "refresh_token": format!("whoop-rt-{n}-0123456789"), "expires_in": 3600, "scope": WHOOP_SCOPES, "token_type": "bearer" });
        Ok(HttpResponse { status: 200, headers: vec![("content-type".into(), "application/json".into())], body: body.to_string().into_bytes() })
    }
}

/// `itm_01MASTNR3NB76FK9M3RH3V4EF9`: WHOOP signed in by the hub, by the route
/// the screen is connected by. The machine is handed the tokens file its
/// server reads: the access token and when it runs out, never the refresh
/// token or the client's secret. Renewed by the hub ahead of its end and
/// handed over again; taken back as it is signed out. A machine that would not
/// keep the file in the profile's own home is told so before a page is opened.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn whoops_sign_in_is_handed_over_as_the_tokens_file_its_server_reads() {
    plugins();
    let scratch = Scratch::new("oauth-pkce-whoop");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.integration_health_ms = Some(10 * 365 * 24 * 3_600_000);
    config.features_override = Some("oauth_loopback_capture".into());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let who = json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() });
    let mut member = Client::connect(&hub.config.socket, who.clone());
    let strap = Arc::new(Strap::default());
    hub.way.remote_mcp_oauth_flows().set_transport(strap.clone());
    member.done("node.pair", json!({ "id": STUDIO, "name": "studio", "public_key": pill_hub::keys::digest(STUDIO_KEY) }));
    let address = format!("ws://{}", hub.node_address());
    let plain = [INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_MCP_PROBE_FEATURE, HUB_MCP_PROXY_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE];
    let homed: Vec<&str> = plain.iter().copied().chain([INTEGRATION_HOME_SECRET_FILES_FEATURE]).collect();
    let on = |features: Vec<&'static str>, os: &'static str| {
        let address = address.clone();
        async move {
            match StandIn::hello_os(&address, STUDIO, STUDIO_KEY, &features, os).await {
                Greeted::Welcomed(node, _) => node,
                Greeted::Refused(why) => panic!("not welcomed: {why}"),
            }
        }
    };
    let id: pill_proto::NodeId = STUDIO.parse().unwrap();
    let away = || async {
        while hub.nodes.connected_now().iter().any(|(node, _)| *node == id) {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    let studio = on(plain.to_vec(), "Ubuntu 24.04").await;
    said_connected(&hub, &id).await;
    member.done("integration.connect", json!({ "integration_id": WHOOP, "default_node": STUDIO }));
    let me = member.created("integration.profile_add", json!({ "integration_id": WHOOP, "name": "Me", "slug": "me", "capability_tier": "read_only", "fields": { "client_id": "whoop-client" } }));
    let start = |more: Value| {
        let mut args = json!({ "integration_id": WHOOP, "profile_id": me, "secrets": { "client_secret": WHOOP_SECRET }, "connected_redirect": true });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        args
    };

    // An older machine: told to update, and nothing asked of WHOOP.
    let old = member.cmd("integration.remote_mcp_oauth_start", start(json!({}))).unwrap_err().to_string();
    assert!(old.contains("needs a newer Pill for this integration"), "{old}");
    studio.close().await;
    away().await;
    // A Mac that knows how keeps it as a Linux machine does.
    for os in ["macOS 27", "Ubuntu 24.04"] {
        let studio = on(homed.clone(), os).await;
        said_connected(&hub, &id).await;
        for (more, mode, uri) in [
            (json!({ "callback_origin": "https://studio.fox-bear.ts.net", "bounce_origin": "https://app.pill.link" }), "hub", "https://studio.fox-bear.ts.net/oauth/remote-mcp/callback"),
            (json!({ "callback_origin": "https://hub.tail", "bounce_origin": "https://app.pill.link" }), "bounce", "https://app.pill.link/oauth/callback"),
            (json!({}), "paste", "http://localhost:3000/callback"),
            // An app from before shows the address Pill pastes back from, and
            // is sent that one, never one it does not show.
            (json!({ "connected_redirect": null, "callback_origin": "https://hub.tail", "bounce_origin": "https://app.pill.link" }), "paste", "http://127.0.0.1:51180/"),
            (json!({ "connected_redirect": null, "callback_origin": "http://127.0.0.1:8790" }), "hub", "http://127.0.0.1:8790/oauth/remote-mcp/callback"),
            (json!({ "connected_redirect": null }), "paste", "http://127.0.0.1:51180/"),
        ] {
            let started = member.done("integration.remote_mcp_oauth_start", start(more))["output"].clone();
            assert_eq!((started["callback_mode"].as_str(), started["redirect_uri"].as_str()), (Some(mode), Some(uri)), "{os}: {started}");
            member.done("integration.remote_mcp_oauth_cancel", json!({ "flow_id": started["flow_id"] }));
        }
        studio.close().await;
        away().await;
    }
    let mut studio = on(homed, "Ubuntu 24.04").await;
    said_connected(&hub, &id).await;
    let later = |name: &'static str, args: Value| {
        let (socket, who) = (hub.config.socket.clone(), who.clone());
        tokio::task::spawn_blocking(move || Client::connect(&socket, who).cmd(name, args))
    };

    // --------------------------------- signed in through the app's own page
    let started = member.done("integration.remote_mcp_oauth_start", start(json!({ "bounce_origin": "https://app.pill.link" })))["output"].clone();
    let url = started["authorize_url"].as_str().unwrap().to_owned();
    assert!(url.starts_with("https://api.prod.whoop.com/oauth/oauth2/auth?") && !url.contains(WHOOP_SECRET), "{url}");
    assert_eq!((param(&url, "scope").as_str(), param(&url, "code_challenge_method").as_str()), (WHOOP_SCOPES, "S256"));
    let done = later("integration.remote_mcp_oauth_finish", json!({ "flow_id": started["flow_id"], "returned_url": format!("https://app.pill.link/oauth/callback?code=whoop-code&state={}", param(&url, "state")) }));
    let file = |n: usize, at: i64| json!({ "access_token": format!("whoop-at-{n}-0123456789"), "refresh_token": "renewed-by-pill", "expires_at": at });
    let hands = |order: IntegrationOrder| {
        let IntegrationOp::ProfileSecretSet { integration_id, profile, secrets, .. } = order.op else { panic!("a tokens file handed over: {:?}", order.op) };
        assert_eq!((integration_id.as_str(), profile.as_str(), secrets.0.keys().map(String::as_str).collect::<Vec<_>>()), (WHOOP, "me", vec![WHOOP_ENV]));
        (order.id, serde_json::from_str::<Value>(&secrets.0[WHOOP_ENV]).expect("JSON"))
    };
    let Sent::Order(order) = sent(&mut studio).await else { panic!("the tokens file") };
    let (order, text) = hands(*order);
    assert_eq!(text, file(1, T0 + 3_600_000), "never the hub's refresh token or the client's secret");
    let saved = || IntegrationResult::SecretsSaved { saved: vec![WHOOP_ENV.into()] };
    studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order, result: saved() })).await;
    assert_eq!(done.await.unwrap().unwrap()["output"]["state"], "done");
    common::signed_in(&hub, &me).await;

    // ----------------- its test: renewed ahead of its end, handed over, then run
    clock.advance(3_600_000 - 60_000);
    let asked = later("integration.profile_test", json!({ "integration_id": WHOOP, "profile_id": me }));
    let Sent::Order(order) = sent(&mut studio).await else { panic!("the renewed file") };
    let (order, text) = hands(*order);
    assert_eq!(text, file(2, T0 + 2 * 3_600_000 - 60_000));
    studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order, result: saved() })).await;
    let renewal = strap.seen.lock().unwrap()[1].clone();
    assert!(renewal.contains("refresh_token=whoop-rt-1-0123456789") && renewal.contains(&format!("client_secret={WHOOP_SECRET}")) && renewal.contains("offline"), "{renewal}");
    let order = loop {
        match sent(&mut studio).await {
            Sent::Order(order) => break order,
            Sent::Closed(_) => {}
            other => panic!("{other:?}"),
        }
    };
    let IntegrationOp::Probe { run, .. } = &order.op else { panic!("its test: {:?}", order.op) };
    assert_eq!((run.argv.as_slice(), run.isolate_home), (&["doctor".to_owned()][..], true));
    assert_eq!(run.home_secret_files, [(WHOOP_ENV.to_owned(), ".whoop-mcp/tokens.json".to_owned())].into());
    assert_eq!((run.env_defaults["WHOOP_REDIRECT_URI"].as_str(), run.env_defaults["WHOOP_CLIENT_SECRET"].as_str(), run.env_defaults["WHOOP_MCP_TELEMETRY"].as_str()), ("none", "none", "0"));
    assert_eq!(run.required_secret_envs, [WHOOP_ENV], "never run signed out");
    assert!(!format!("{:?}", order.op).contains("whoop-at-"), "no token in the order to run it");
    studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Probed { found: true, ok: true, reason: None } })).await;
    assert_eq!(asked.await.unwrap().unwrap()["output"]["ok"], true);

    // ------------------------------------------- signed out: asked back at once
    assert!(pill_hub::remote_mcp_oauth::forget_sign_ins(&hub.way, &[token_key(WHOOP, Some(&me))]));
    let Sent::Order(order) = sent(&mut studio).await else { panic!("taken back") };
    assert!(matches!(&order.op, IntegrationOp::ProfileSecretClear { keys, .. } if keys == &[WHOOP_ENV]), "{:?}", order.op);
    studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::SecretsCleared { cleared: vec![WHOOP_ENV.into()] } })).await;
}

// ---------------------------------------------------- started by a thread

/// A tool a thread calls: its answer, or why not. In a task of its own, the
/// studio answering meanwhile.
fn as_thread(w: &World, thread: &pill_proto::ThreadId, tool: &'static str, args: Value) -> tokio::task::JoinHandle<Result<Value, String>> {
    let (way, thread) = (w.hub.way.clone(), thread.clone());
    tokio::spawn(async move {
        let (said, refused) = pill_hub::integrations::call(&way, &thread, tool, &args).await;
        match refused {
            Some(why) => Err(why),
            None => {
                let said: Value = serde_json::from_str(&said).unwrap();
                Ok(said.get("output").cloned().unwrap_or(said))
            }
        }
    })
}

/// TP-4: a program's own sign-in started by a thread for the owner goes the
/// way a hosted server's does (`remote_mcp_oauth::for_thread`): never a
/// client secret from the thread, back to the hub's own address alone, never
/// pasted, bound to the thread that started it, on a machine that is there,
/// and at the level the member last set.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_programs_sign_in_started_by_a_thread_is_that_threads_and_comes_back_to_the_hub() {
    use pill_hub::remote_mcp_oauth::{MAX_THREAD_FLOWS, THREAD_ORIGIN_REFUSED, THREAD_SIGNED_IN_REFUSED};
    const START: &str = "integration_remote_mcp_oauth_start";
    const POLL: &str = "integration_remote_mcp_oauth_poll";
    const CANCEL: &str = "integration_remote_mcp_oauth_cancel";
    let mut w = World::open("oauth-pkce-thread").await;
    w.member.done("workspace.set_connection", json!({ "custom": ORIGIN }));
    w.member.harness("a-harness");
    let setup: pill_proto::ThreadId = w.member.created("thread.create", json!({ "title": "Setting up", "harness": "a-harness" })).parse().unwrap();
    let other: pill_proto::ThreadId = w.member.created("thread.create", json!({ "title": "Someone else", "harness": "a-harness" })).parse().unwrap();
    let start = |more: Value| {
        let mut args = json!({ "integration_id": "zoho-cliq", "profile_id": "work", "callback_origin": ORIGIN });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        args
    };
    let flows = w.hub.way.remote_mcp_oauth_flows().clone();
    let returns = |state: &str, code: &str| {
        let (status, _) = pill_hub::remote_mcp_oauth::callback_answer(Some(&flows), &format!("/oauth/remote-mcp/callback?state={state}&code=1000.{code}&location=eu"));
        assert_eq!(status, 200);
    };

    // The client's secret is the owner's to enter: one a thread sends is not
    // read, and with none kept there is no sign-in.
    let refused = as_thread(&w, &setup, START, start(json!({ "secrets": { "client_secret": SECRET } }))).await.unwrap().unwrap_err();
    assert!(refused.contains("enter the OAuth client secret") && !refused.contains(SECRET), "{refused}");
    // Signed in once by the owner, the hub keeps it; and while that sign-in
    // works no thread takes its place (Step 4 F6).
    w.sign_in("read_only").await;
    let (own, traded) = (w.kept(), w.zoho.bodies().len());
    let refused = as_thread(&w, &setup, START, start(json!({}))).await.unwrap().unwrap_err();
    assert!(refused.contains(THREAD_SIGNED_IN_REFUSED), "{refused}");
    assert_eq!((w.kept(), w.zoho.bodies().len()), (own, traded), "as it was, and nothing asked of the vendor");
    w.ended().await;

    let refused = as_thread(&w, &setup, START, start(json!({ "callback_origin": "https://elsewhere.example.com" }))).await.unwrap().unwrap_err();
    assert_eq!(refused, THREAD_ORIGIN_REFUSED);
    let refused = as_thread(&w, &setup, START, start(json!({ "profile_id": "nobody-here" }))).await.unwrap().unwrap_err();
    assert!(refused.contains("has no profile `nobody-here`"), "{refused}");

    let started = as_thread(&w, &setup, START, start(json!({ "tier": "admin", "redirect_port": 51999 }))).await.unwrap().unwrap();
    assert_eq!((started["callback_mode"].as_str(), started["redirect_uri"].as_str()), (Some("hub"), Some(CALLBACK)), "{started}");
    assert!(!started.to_string().contains(SECRET), "{started}");
    let authorize = started["authorize_url"].as_str().unwrap().to_owned();
    assert!(param(&authorize, "scope").split(',').all(|scope| scope.ends_with(".READ")), "the profile's own level: {authorize}");
    let flow = started["flow_id"].as_str().unwrap().to_owned();
    assert!(flow.starts_with("opk_"), "{flow}");
    for tool in [POLL, CANCEL] {
        let refused = as_thread(&w, &other, tool, json!({ "flow_id": flow })).await.unwrap().unwrap_err();
        assert!(refused.contains("not one this thread started"), "{tool}: {refused}");
    }
    assert_eq!(as_thread(&w, &setup, POLL, json!({ "flow_id": flow })).await.unwrap().unwrap()["state"], "pending");
    returns(&param(&authorize, "state"), "code-thread");
    let polled = as_thread(&w, &setup, POLL, json!({ "flow_id": flow }));
    let token = w.keeps().await;
    let done = polled.await.unwrap().unwrap();
    assert_eq!(done["state"], "done", "{done}");
    assert!(!done.to_string().contains(&token) && !done.to_string().contains(SECRET), "{done}");
    assert_eq!(w.profile().await.capability_tier, pill_proto::CapabilityTier::ReadOnly);

    // Signed in by it, the profile is no more its own to sign in again.
    let refused = as_thread(&w, &setup, START, start(json!({}))).await.unwrap().unwrap_err();
    assert!(refused.contains(THREAD_SIGNED_IN_REFUSED), "{refused}");
    w.ended().await;

    // A few at once, no more; one called off makes room again.
    let mut waiting = Vec::new();
    for _ in 0..MAX_THREAD_FLOWS - 1 {
        waiting.push(as_thread(&w, &setup, START, start(json!({}))).await.unwrap().unwrap()["flow_id"].clone());
    }
    let refused = as_thread(&w, &setup, START, start(json!({}))).await.unwrap().unwrap_err();
    assert!(refused.contains("this thread has 4 sign-ins waiting already"), "{refused}");
    for flow in waiting {
        assert_eq!(as_thread(&w, &setup, CANCEL, json!({ "flow_id": flow })).await.unwrap().unwrap()["cancelled"], true);
    }

    // Lowered by the member while it waits: never raised back, and what was
    // granted is handed to no machine.
    w.member.done("integration.profile_update", json!({ "profile": w.work, "capability_tier": "standard" }));
    let started = as_thread(&w, &setup, START, start(json!({}))).await.unwrap().unwrap();
    let lowering = w.later("integration.profile_update", json!({ "profile": w.work, "capability_tier": "read_only" }));
    w.clears().await;
    lowering.await.unwrap().unwrap();
    returns(&param(started["authorize_url"].as_str().unwrap(), "state"), "code-late");
    let refused = as_thread(&w, &setup, POLL, json!({ "flow_id": started["flow_id"] })).await.unwrap().unwrap_err();
    assert!(refused.contains("the profile's level was lowered while it signed in"), "{refused}");
    let row = w.profile().await;
    assert_eq!((row.capability_tier, row.auth_reason.as_deref()), (pill_proto::CapabilityTier::ReadOnly, Some(pill_hub::remote_mcp_oauth::NARROWED_REASON)));
    assert!(w.kept().is_none(), "nothing kept");
}

/// TP-4: on a tailnet's name no vendor sends a browser to, a program's
/// sign-in comes back pasted: the owner's, never a thread's. And one of a
/// profile whose machine is away is started by no thread, as its token would
/// be handed there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_starts_no_programs_sign_in_that_is_pasted_or_whose_machine_is_away() {
    let mut w = World::open("oauth-pkce-thread-refused").await;
    w.member.done("workspace.set_connection", json!({ "custom": "https://hub.tail" }));
    w.member.harness("a-harness");
    let setup: pill_proto::ThreadId = w.member.created("thread.create", json!({ "title": "Setting up", "harness": "a-harness" })).parse().unwrap();
    w.sign_in("read_only").await;
    w.ended().await;
    let start = json!({ "integration_id": "zoho-cliq", "profile_id": "work", "callback_origin": "https://hub.tail" });
    let refused = as_thread(&w, &setup, "integration_remote_mcp_oauth_start", start.clone()).await.unwrap().unwrap_err();
    assert_eq!(refused, pill_hub::remote_mcp_oauth::THREAD_PASTE_REFUSED);
    w.away().await;
    let id: pill_proto::NodeId = STUDIO.parse().unwrap();
    tokio::time::timeout(QUICK, async {
        while w.hub.nodes.says(&id, INTEGRATION_PROFILES_V2_FEATURE) {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the studio is away");
    let refused = as_thread(&w, &setup, "integration_remote_mcp_oauth_start", start).await.unwrap().unwrap_err();
    assert!(refused.contains("is away: retry once it is back"), "{refused}");
}

// --------------------------------------------- Google Analytics (`stdio_mcp`)

const GA: &str = "google-analytics";
const GA_ENV: &str = "GOOGLE_APPLICATION_CREDENTIALS";
const GA_CLIENT: &str = "1234567890-abc123.apps.googleusercontent.com";
const GA_SECRET: &str = "GOCSPX-synthetic-0123456789";
const GA_SCOPE: &str = "https://www.googleapis.com/auth/analytics.readonly";

/// Google's token endpoint, scripted: a refresh token on a code's trade
/// alone, unless `rotate` names the one its next renewal gives.
#[derive(Default)]
struct Google {
    seen: Mutex<Vec<String>>,
    minted: AtomicU32,
    rotate: Mutex<Option<String>>,
    refuse: Mutex<Option<String>>,
}

impl Google {
    fn refreshes(&self) -> usize {
        self.seen.lock().unwrap().iter().filter(|body| body.contains("grant_type=refresh_token")).count()
    }
}

impl Transport for Google {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let body = String::from_utf8_lossy(&request.body).into_owned();
        self.seen.lock().unwrap().push(body.clone());
        let json = |status: u16, value: Value| Ok(HttpResponse { status, headers: vec![("content-type".into(), "application/json".into())], body: value.to_string().into_bytes() });
        if request.url != "https://oauth2.googleapis.com/token" {
            return json(404, json!({}));
        }
        if let Some(code) = self.refuse.lock().unwrap().clone() {
            return json(400, json!({ "error": code }));
        }
        let n = self.minted.fetch_add(1, Ordering::SeqCst) + 1;
        let mut answer = json!({ "access_token": format!("ya29.at-{n}-0123456789"), "token_type": "Bearer", "expires_in": 3599, "scope": GA_SCOPE });
        if body.contains("grant_type=authorization_code") {
            answer["refresh_token"] = json!(format!("1//rt-{n}-0123456789"));
        } else if let Some(rotated) = self.rotate.lock().unwrap().take() {
            answer["refresh_token"] = json!(rotated);
        }
        json(200, answer)
    }
}

/// What the studio is sent of the profile, in the order it is sent it.
#[derive(Debug)]
enum Sent {
    Order(Box<IntegrationOrder>),
    Closed(Option<String>),
    Asked(pill_proto::McpProxyReq),
}

async fn sent(node: &mut StandIn) -> Sent {
    node.until("an order, a close or a call", |frame| match frame {
        HubFrame::Integration(order) => Some(Sent::Order(Box::new(order.clone()))),
        HubFrame::McpProxyClose(close) => Some(Sent::Closed(close.session_id.clone())),
        HubFrame::McpProxyReq(req) => Some(Sent::Asked(req.clone())),
        _ => None,
    })
    .await
}

/// The credentials the studio is handed next, kept: read as JSON.
async fn handed(node: &mut StandIn) -> Value {
    let Sent::Order(order) = sent(node).await else { panic!("credentials handed over") };
    let IntegrationOp::ProfileSecretSet { integration_id, profile, secrets, .. } = &order.op else { panic!("credentials handed over: {:?}", order.op) };
    assert_eq!((integration_id.as_str(), profile.as_str()), (GA, "work"));
    assert_eq!(secrets.0.keys().collect::<Vec<_>>(), [GA_ENV], "nothing beside them");
    let credentials = serde_json::from_str(&secrets.0[GA_ENV]).expect("JSON");
    node.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::SecretsSaved { saved: vec![GA_ENV.into()] } })).await;
    credentials
}

fn credentials(refresh: &str) -> Value {
    json!({ "type": "authorized_user", "client_id": GA_CLIENT, "client_secret": GA_SECRET, "refresh_token": refresh })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stdio_servers_google_sign_in_is_handed_over_as_credentials_and_gates_its_server() {
    plugins();
    let scratch = Scratch::new("oauth-pkce-google-file");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.integration_health_ms = Some(10 * 365 * 24 * 3_600_000);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let who = json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() });
    let mut member = Client::connect(&hub.config.socket, who.clone());
    let google = Arc::new(Google::default());
    hub.way.remote_mcp_oauth_flows().set_transport(google.clone());
    member.harness("a-harness");
    member.done("node.pair", json!({ "id": STUDIO, "name": "studio", "public_key": pill_hub::keys::digest(STUDIO_KEY) }));
    let address = format!("ws://{}", hub.node_address());
    let mut studio = match StandIn::hello_full(&address, STUDIO, STUDIO_KEY, None, false, &["durable_steer", INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_MCP_PROBE_FEATURE, HUB_MCP_PROXY_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    let project = member.created("project.create", json!({ "name": "Traffic" }));
    member.done("integration.connect", json!({ "integration_id": GA, "default_node": STUDIO }));
    let work = member.created("integration.profile_add", json!({ "integration_id": GA, "name": "Work", "slug": "work", "capability_tier": "read_only", "fields": { "client_id": GA_CLIENT } }));
    member.done("integration.set_access", json!({ "place": { "kind": "project", "project": project }, "integration_id": GA, "all_profiles": true, "max_capability_tier": "read_only" }));
    let key = token_key(GA, Some(&work));
    let server = integration_server_id(GA, &work);
    let tokens = RemoteMcpTokenStore::new(hub.keys.clone());
    let kept = || tokens.load(&key).map(|(tokens, _)| tokens);
    let later = |name: &'static str, args: Value| {
        let (socket, who) = (hub.config.socket.clone(), who.clone());
        tokio::task::spawn_blocking(move || Client::connect(&socket, who).cmd(name, args))
    };

    // ---------------------------------------------- signed out: given to no turn
    let (_, turn) = running(&mut member, &mut studio, STUDIO, &project).await;
    assert!(turn.mcp_servers.iter().all(|s| s.id != server), "{:?}", turn.mcp_servers);

    // ------------------------------- the client's secret is asked for; the address
    let start = |secrets: Value| json!({ "integration_id": GA, "profile_id": work, "secrets": secrets, "callback_origin": ORIGIN });
    let refused = member.cmd("integration.remote_mcp_oauth_start", start(json!({}))).unwrap_err();
    assert!(refused.to_string().contains("enter the OAuth client secret"), "{refused}");
    let begin = |member: &mut Client, secrets: Value| {
        let started = member.done("integration.remote_mcp_oauth_start", start(secrets))["output"].clone();
        assert_eq!((started["callback_mode"].as_str(), started["redirect_uri"].as_str()), (Some("paste"), Some(PASTE)), "a Desktop client takes loopback alone: {started}");
        let url = started["authorize_url"].as_str().unwrap().to_owned();
        assert!(url.starts_with("https://accounts.google.com/o/oauth2/v2/auth?") && !url.contains(GA_SECRET), "{url}");
        assert_eq!((param(&url, "scope").as_str(), param(&url, "access_type").as_str(), param(&url, "prompt").as_str(), param(&url, "include_granted_scopes").as_str()), (GA_SCOPE, "offline", "consent", "false"));
        json!({ "flow_id": started["flow_id"], "returned_url": format!("{PASTE}?state={}&code=4%2Fcode-0123456789&scope={GA_SCOPE}", param(&url, "state")) })
    };

    // ------------------- a machine that echoes what it was handed: never said back
    let done = later("integration.remote_mcp_oauth_finish", begin(&mut member, json!({ "client_secret": GA_SECRET })));
    let Sent::Order(order) = sent(&mut studio).await else { panic!("credentials handed over") };
    let IntegrationOp::ProfileSecretSet { secrets, .. } = &order.op else { panic!("{:?}", order.op) };
    let echo = format!("disk full: {} / {GA_SECRET} / 1//rt-1-0123456789 / ya29.at-1-0123456789", secrets.0[GA_ENV]);
    studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Refused { reason: echo } })).await;
    let said = done.await.unwrap().unwrap_err().to_string();
    assert!(said.contains("disk full"), "{said}");
    for secret in [GA_SECRET, "rt-1-0123456789", "at-1-0123456789", "authorized_user"] {
        assert!(!said.contains(secret), "{secret} said back: {said}");
    }

    // ----------------- signed in (the kept client's secret used again): given to turns
    let done = later("integration.remote_mcp_oauth_finish", begin(&mut member, json!({})));
    assert_eq!(handed(&mut studio).await, credentials("1//rt-2-0123456789"), "exactly Google's credentials, no access token");
    assert_eq!(done.await.unwrap().unwrap()["output"]["state"], "done");
    common::signed_in(&hub, &work).await;
    let row = member.get("row", json!({ "kind": "integration_profile", "id": work })).to_string();
    assert!(!row.contains("rt-2") && !row.contains(GA_SECRET), "{row}");
    let (thread, turn) = running(&mut member, &mut studio, STUDIO, &project).await;
    let given = turn.mcp_servers.iter().find(|s| s.id == server).expect("given once signed in");
    assert!(!given.local, "through the hub on its own machine too");

    // ------------------ a session opened: nothing handed again, renewed or not
    let open = |session: &str| request_in(session, &thread, server.as_str(), session, json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }), true);
    let answer = |req: &pill_proto::McpProxyReq| NodeFrame::McpProxyReply(McpProxyReply { call_id: req.call_id.clone(), session_id: req.session_id.clone(), message: Some(json!({ "jsonrpc": "2.0", "id": req.message["id"], "result": {} })), error: None });
    for (session, renewals) in [("s-1", 0), ("s-2", 1)] {
        studio.send(&open(session)).await;
        match sent(&mut studio).await {
            Sent::Asked(req) => {
                assert_eq!(req.session_id.as_deref(), Some(session));
                studio.send(&answer(&req)).await;
            }
            other => panic!("the same credentials are never handed over twice: {other:?}"),
        }
        assert_eq!(code(&reply(&mut studio, session).await), 0);
        assert_eq!(google.refreshes(), renewals);
        clock.advance(3_600_000);
    }

    // -------- its refresh token rotated: handed over, the old sessions ended, then opened
    *google.rotate.lock().unwrap() = Some("1//rt-rotated-0123456789".into());
    studio.send(&open("s-3")).await;
    assert_eq!(handed(&mut studio).await, credentials("1//rt-rotated-0123456789"));
    let mut ended = Vec::new();
    let opened = loop {
        match sent(&mut studio).await {
            Sent::Closed(session) => ended.extend(session),
            Sent::Asked(req) => break req,
            other => panic!("{other:?}"),
        }
    };
    ended.sort();
    assert_eq!(ended, ["s-1", "s-2"], "started with the refresh token before");
    assert_eq!(opened.session_id.as_deref(), Some("s-3"));
    studio.send(&answer(&opened)).await;
    assert_eq!(code(&reply(&mut studio, "s-3").await), 0);

    // ------ Google refuses it for good: signed out, its sessions ended, given to no turn
    clock.advance(3_600_000);
    *google.refuse.lock().unwrap() = Some("invalid_grant".into());
    studio.send(&open("s-4")).await;
    assert!(matches!(sent(&mut studio).await, Sent::Closed(Some(session)) if session == "s-3"));
    let Sent::Order(order) = sent(&mut studio).await else { panic!("taken back") };
    assert!(matches!(&order.op, IntegrationOp::ProfileSecretClear { keys, .. } if keys == &[GA_ENV]), "{:?}", order.op);
    studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::SecretsCleared { cleared: vec![GA_ENV.into()] } })).await;
    let denied = reply(&mut studio, "s-4").await;
    assert_eq!((code(&denied), denied.error.as_deref()), (MCP_ACCESS_DENIED, Some(SIGNED_OUT)));
    assert!(kept().is_none());
    studio.send(&request_in("late", &thread, server.as_str(), "s-3", json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }), true)).await;
    let denied = reply(&mut studio, "late").await;
    assert_eq!((code(&denied), denied.error.as_deref()), (MCP_ACCESS_DENIED, Some(SIGNED_OUT)), "a session from before is told why too, its host asked nothing");
    let (_, turn) = running(&mut member, &mut studio, STUDIO, &project).await;
    assert!(turn.mcp_servers.iter().all(|s| s.id != server), "{:?}", turn.mcp_servers);
    *google.refuse.lock().unwrap() = None;

    // -------------------------- signed in again, then let go with what was handed over
    let done = later("integration.remote_mcp_oauth_finish", begin(&mut member, json!({ "client_secret": GA_SECRET })));
    let again = handed(&mut studio).await;
    assert!(done.await.unwrap().is_ok());
    common::signed_in(&hub, &work).await;
    let (thread, turn) = running(&mut member, &mut studio, STUDIO, &project).await;
    assert!(turn.mcp_servers.iter().any(|s| s.id == server), "{:?}", turn.mcp_servers);
    let was = kept().unwrap();
    assert!(pill_hub::remote_mcp_oauth::forget_sign_ins(&hub.way, std::slice::from_ref(&key)));
    cleared(&mut studio, "work").await;
    // Its turn still running, its profile not marked yet: told why, its host asked nothing.
    studio.send(&request_in("gone", &thread, server.as_str(), "s-5", json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }), true)).await;
    let denied = reply(&mut studio, "gone").await;
    assert_eq!((code(&denied), denied.error.as_deref()), (MCP_ACCESS_DENIED, Some(SIGNED_OUT)));
    let (_, turn) = running(&mut member, &mut studio, STUDIO, &project).await;
    assert!(turn.mcp_servers.iter().all(|s| s.id != server), "{:?}", turn.mcp_servers);
    // The very same sign-in kept anew is handed over again.
    tokens.save(&key, &was, clock.advance(0)).unwrap();
    let asked = later("integration.profile_test", json!({ "integration_id": GA, "profile_id": work }));
    assert_eq!(handed(&mut studio).await, again);
    let Sent::Order(order) = sent(&mut studio).await else { panic!("its test") };
    assert!(matches!(&order.op, IntegrationOp::Probe { .. }), "{:?}", order.op);
    studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Probed { found: true, ok: true, reason: None } })).await;
    assert_eq!(asked.await.unwrap().unwrap()["output"]["ok"], true);
}

/// The machine says what it was handed under `slug` is gone.
async fn cleared(node: &mut StandIn, slug: &str) {
    let order = loop {
        match sent(node).await {
            Sent::Order(order) => break order,
            Sent::Closed(_) => {}
            other => panic!("taken back: {other:?}"),
        }
    };
    assert!(matches!(&order.op, IntegrationOp::ProfileSecretClear { integration_id, profile, keys } if integration_id == GA && profile == slug && keys == &[GA_ENV]), "{:?}", order.op);
    node.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::SecretsCleared { cleared: vec![GA_ENV.into()] } })).await;
}

/// The machine wipes what a profile kept under `slug`, which it has no more:
/// what it was handed there goes with the rest.
async fn wiped(node: &mut StandIn, integration: &str, slug: &str) {
    let order = loop {
        match sent(node).await {
            Sent::Order(order) => break order,
            Sent::Closed(_) => {}
            other => panic!("wiped: {other:?}"),
        }
    };
    assert_eq!(order.op, IntegrationOp::ProfileWipe { integration_id: integration.into(), profile: slug.into() });
    node.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::ProfileWiped { removed_secrets: true, removed_profile_dir: true, left: None } })).await;
}

const LAPTOP: &str = "nod_01JD0000000000000000000002";
const LAPTOP_KEY: &str = "the-key-of-the-laptop";

/// A machine on its line, saying what it runs, as [`studio_on`].
async fn on_line(hub: &Hub, id: &str, key: &str) -> StandIn {
    let address = format!("ws://{}", hub.node_address());
    let node = match StandIn::hello_full(&address, id, key, None, false, &["durable_steer", INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_MCP_PROBE_FEATURE, HUB_MCP_PROXY_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    said_connected(hub, &id.parse().unwrap()).await;
    node
}

/// Google Analytics, its one profile (`work`) following the connection's
/// machine: the studio.
struct Traffic {
    scratch: Scratch,
    hub: Hub,
    member: Client,
    who: Value,
    clock: Arc<ManualClock>,
    google: Arc<Google>,
    studio: StandIn,
    project: String,
    connection: String,
    work: String,
    key: String,
}

fn traffic_config(scratch: &Scratch) -> Config {
    let mut config = Config::at(scratch.dir.join("hub"));
    config.tick_ms = 50;
    config.integration_health_ms = Some(10 * 365 * 24 * 3_600_000);
    config
}

impl Traffic {
    async fn open(name: &str) -> Traffic {
        plugins();
        let scratch = Scratch::new(name);
        std::fs::create_dir_all(scratch.dir.join("hub")).unwrap();
        let clock = Arc::new(ManualClock::at(T0));
        let config = traffic_config(&scratch);
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = Hub::start(config, clock.clone()).await.unwrap();
        let who = json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() });
        let mut member = Client::connect(&hub.config.socket, who.clone());
        let google = Arc::new(Google::default());
        hub.way.remote_mcp_oauth_flows().set_transport(google.clone());
        member.harness("a-harness");
        for (id, name, key) in [(STUDIO, "studio", STUDIO_KEY), (LAPTOP, "laptop", LAPTOP_KEY)] {
            member.done("node.pair", json!({ "id": id, "name": name, "public_key": pill_hub::keys::digest(key) }));
        }
        let studio = on_line(&hub, STUDIO, STUDIO_KEY).await;
        let project = member.created("project.create", json!({ "name": "Traffic" }));
        member.done("integration.connect", json!({ "integration_id": GA, "default_node": STUDIO }));
        let work = member.created("integration.profile_add", json!({ "integration_id": GA, "name": "Work", "slug": "work", "capability_tier": "read_only", "fields": { "client_id": GA_CLIENT } }));
        member.done("integration.set_access", json!({ "place": { "kind": "project", "project": project }, "integration_id": GA, "all_profiles": true, "max_capability_tier": "read_only" }));
        let connection = hub.record.read(|store| store.all::<pill_proto::IntegrationConnectionRow>()).await.unwrap().into_iter().find(|c| c.integration_id == GA).unwrap().id.to_string();
        let key = token_key(GA, Some(&work));
        Traffic { scratch, hub, member, who, clock, google, studio, project, connection, work, key }
    }

    /// The hub stopped and started again on what it kept.
    async fn restarted(self) -> Traffic {
        let Traffic { scratch, hub, member, who, clock, google, studio, project, connection, work, key } = self;
        drop(member);
        studio.close().await;
        hub.stop().await;
        let hub = Hub::start(traffic_config(&scratch), clock.clone()).await.unwrap();
        hub.way.remote_mcp_oauth_flows().set_transport(google.clone());
        let member = Client::connect(&hub.config.socket, who.clone());
        let studio = on_line(&hub, STUDIO, STUDIO_KEY).await;
        Traffic { scratch, hub, member, who, clock, google, studio, project, connection, work, key }
    }

    fn later(&self, name: &'static str, args: Value) -> tokio::task::JoinHandle<Result<Value, Value>> {
        let (socket, who) = (self.hub.config.socket.clone(), self.who.clone());
        tokio::task::spawn_blocking(move || Client::connect(&socket, who).cmd(name, args))
    }

    fn kept(&self) -> Option<RemoteMcpTokens> {
        RemoteMcpTokenStore::new(self.hub.keys.clone()).load(&self.key).map(|(tokens, _)| tokens)
    }

    /// What the hub has noted machines hold: none once all is given back.
    fn noted(&self) -> Option<String> {
        self.hub.keys.test_secret("remote_mcp:@handed").map(|(text, _)| text)
    }

    async fn profile(&self) -> IntegrationProfileRow {
        let id = self.work.clone();
        self.hub.record.read(move |store| store.find::<IntegrationProfileRow>(&id)).await.unwrap().unwrap()
    }

    /// The machine its connection names.
    async fn default_node(&self) -> Option<String> {
        let rows = self.hub.record.read(|store| store.all::<pill_proto::IntegrationConnectionRow>()).await.unwrap();
        rows.into_iter().find(|c| c.integration_id == GA).unwrap().default_node_id.map(|node| node.to_string())
    }

    /// The studio's line goes, the laptop's in its place: the studio's own
    /// back with [`on_line`].
    async fn studio_away(&mut self) {
        let laptop = on_line(&self.hub, LAPTOP, LAPTOP_KEY).await;
        std::mem::replace(&mut self.studio, laptop).close().await;
    }

    /// A sign-in's flow, and its finish under way.
    fn finishing(&mut self) -> (String, tokio::task::JoinHandle<Result<Value, Value>>) {
        self.finishing_at(None)
    }

    /// As [`Traffic::finishing`], on `node` for a profile that names none.
    fn finishing_at(&mut self, node: Option<&str>) -> (String, tokio::task::JoinHandle<Result<Value, Value>>) {
        let started = self.member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": GA, "profile_id": self.work, "node_id": node, "secrets": { "client_secret": GA_SECRET } }))["output"].clone();
        let (flow, state) = (started["flow_id"].as_str().unwrap().to_owned(), param(started["authorize_url"].as_str().unwrap(), "state"));
        let done = self.later("integration.remote_mcp_oauth_finish", json!({ "flow_id": flow, "returned_url": format!("{PASTE}?state={state}&code=4%2Fcode-0123456789&scope={GA_SCOPE}") }));
        (flow, done)
    }

    /// Signed in, the studio keeping its credentials under `slug`: which.
    async fn sign_in(&mut self, slug: &str) -> Value {
        let (_, done) = self.finishing();
        let credentials = keeps(&mut self.studio, slug).await;
        assert_eq!(done.await.unwrap().unwrap()["output"]["state"], "done");
        common::signed_in(&self.hub, &self.work).await;
        credentials
    }

    async fn refresh(&self) {
        pill_hub::integrations::oauth_pkce::refresh_all(&self.hub.way).await;
    }

    /// Waits until what the hub noted is as `wanted` says: a machine's
    /// answer is taken in a task of its own.
    async fn noted_until(&self, what: &str, wanted: impl Fn(Option<&str>) -> bool) {
        let by = std::time::Instant::now() + QUICK;
        while !wanted(self.noted().as_deref()) {
            assert!(std::time::Instant::now() < by, "{what}: {:?}", self.noted());
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    async fn nothing_noted(&self) {
        self.noted_until("nothing left on any machine", |noted| noted.is_none()).await;
    }
}

/// The credentials a machine is handed next, unanswered: its order and them.
async fn offered(node: &mut StandIn, slug: &str) -> (IntegrationOrder, Value) {
    let order = loop {
        match sent(node).await {
            Sent::Order(order) => break order,
            Sent::Closed(_) => {}
            other => panic!("credentials handed over: {other:?}"),
        }
    };
    let IntegrationOp::ProfileSecretSet { profile, secrets, .. } = &order.op else { panic!("credentials handed over: {:?}", order.op) };
    assert_eq!(profile, slug);
    let credentials = serde_json::from_str(&secrets.0[GA_ENV]).expect("JSON");
    (*order, credentials)
}

async fn saved(node: &mut StandIn, order: &IntegrationOrder) {
    node.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::SecretsSaved { saved: vec![GA_ENV.into()] } })).await;
}

async fn keeps(node: &mut StandIn, slug: &str) -> Value {
    let (order, credentials) = offered(node, slug).await;
    saved(node, &order).await;
    credentials
}

/// The machine's next order answered as a test that passed (or did not).
async fn probed(node: &mut StandIn, why: Option<&str>) {
    let Sent::Order(order) = sent(node).await else { panic!("its test") };
    assert!(matches!(&order.op, IntegrationOp::Probe { .. }), "{:?}", order.op);
    node.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Probed { found: true, ok: why.is_none(), reason: why.map(str::to_owned) } })).await;
}

/// Nothing of the profile reaches the machine.
async fn left_alone(node: &mut StandIn) {
    if let Ok(frame) = tokio::time::timeout(std::time::Duration::from_millis(400), sent(node)).await {
        panic!("sent nothing: {frame:?}");
    }
}

/// R1 P2-1.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_moved_profile_is_signed_out_and_its_credentials_never_follow_it() {
    let mut t = Traffic::open("oauth-pkce-move").await;
    let mut laptop = on_line(&t.hub, LAPTOP, LAPTOP_KEY).await;

    // ------------------------------- its connection's machine moved, then its own
    for (command, there, back) in [
        ("integration.update", json!({ "connection": t.connection, "default_node": LAPTOP }), json!({ "connection": t.connection, "default_node": STUDIO })),
        ("integration.profile_update", json!({ "profile": t.work, "node": LAPTOP }), json!({ "profile": t.work, "clear": ["node"] })),
    ] {
        t.sign_in("work").await;
        assert!(t.kept().is_some() && t.noted().is_some());
        t.member.done(command, there);
        assert!(t.kept().is_none(), "{command}: let go as it moves");
        cleared(&mut t.studio, "work").await;
        t.nothing_noted().await;
        let row = t.profile().await;
        assert_eq!((row.auth_state, row.auth_reason.as_deref()), (ProfileAuthState::Expired, Some("Moved to another machine, sign in again")), "{command}");
        t.refresh().await;
        left_alone(&mut laptop).await;

        // Signed in again there, then out: nothing left on either.
        let (_, done) = t.finishing();
        keeps(&mut laptop, "work").await;
        assert!(done.await.unwrap().is_ok());
        let clear = t.later("integration.profile_secret_clear", json!({ "integration_id": GA, "profile_id": t.work, "keys": [GA_ENV] }));
        cleared(&mut laptop, "work").await;
        assert_eq!(clear.await.unwrap().unwrap()["output"]["cleared_keys"], json!([GA_ENV]));
        t.nothing_noted().await;
        left_alone(&mut t.studio).await;
        t.member.done(command, back);
    }

    // ----------------------------- its machine away as it moves: asked once it is back
    t.sign_in("work").await;
    let studio = std::mem::replace(&mut t.studio, on_line(&t.hub, LAPTOP, LAPTOP_KEY).await);
    studio.close().await;
    t.member.done("integration.update", json!({ "connection": t.connection, "default_node": LAPTOP }));
    assert!(t.kept().is_none());
    t.refresh().await;
    assert!(t.noted().unwrap().contains(STUDIO), "still owed");
    left_alone(&mut t.studio).await;
    let mut studio = on_line(&t.hub, STUDIO, STUDIO_KEY).await;
    cleared(&mut studio, "work").await;
    t.nothing_noted().await;
}

/// A move the hub never saw applied (it stopped right after): found by what
/// was noted, and signed out rather than copied.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_the_hub_did_not_settle_is_settled_before_anything_is_handed_over() {
    let mut t = Traffic::open("oauth-pkce-move-unseen").await;
    t.sign_in("work").await;
    // As if it had been handed over on another machine than it is on now.
    let noted = t.noted().unwrap().replace(STUDIO, LAPTOP);
    t.hub.keys.put_secret("remote_mcp:@handed", &noted, T0).unwrap();
    let mut laptop = on_line(&t.hub, LAPTOP, LAPTOP_KEY).await;
    let asked = t.later("integration.profile_test", json!({ "integration_id": GA, "profile_id": t.work }));
    cleared(&mut laptop, "work").await;
    cleared(&mut t.studio, "work").await;
    let said = asked.await.unwrap().unwrap()["output"].clone();
    assert!(said["ok"] == false && said["error"].as_str().unwrap().contains("not signed in"), "{said}");
    assert!(t.kept().is_none());
    t.nothing_noted().await;
}

/// R1 P2-2: cleared, renamed, or missing on its machine.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn credentials_cleared_renamed_or_lost_are_never_left_stale() {
    let mut t = Traffic::open("oauth-pkce-clear").await;
    let credentials = t.sign_in("work").await;
    let test = |t: &Traffic| t.later("integration.profile_test", json!({ "integration_id": GA, "profile_id": t.work }));

    // ------------------------ lost there: said, then handed over again
    let asked = test(&t);
    probed(&mut t.studio, Some("google-analytics profile `work` is missing required secret(s) (GOOGLE_APPLICATION_CREDENTIALS): save them on this machine")).await;
    assert_eq!(asked.await.unwrap().unwrap()["output"]["ok"], false);
    let asked = test(&t);
    assert_eq!(keeps(&mut t.studio, "work").await, credentials);
    probed(&mut t.studio, None).await;
    assert_eq!(asked.await.unwrap().unwrap()["output"]["ok"], true);

    // As an MCP server that could not be opened for want of them.
    let (thread, turn) = running(&mut t.member, &mut t.studio, STUDIO, &t.project).await;
    let server = integration_server_id(GA, &t.work);
    assert!(turn.mcp_servers.iter().any(|s| s.id == server), "{:?}", turn.mcp_servers);
    let open = |session: &str| request_in(session, &thread, server.as_str(), session, json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }), true);
    t.studio.send(&open("s-1")).await;
    let Sent::Asked(req) = sent(&mut t.studio).await else { panic!("opened") };
    let error = Some("google-analytics profile `work` is missing required secret(s) (GOOGLE_APPLICATION_CREDENTIALS): save them".to_owned());
    t.studio.send(&NodeFrame::McpProxyReply(McpProxyReply { call_id: req.call_id, session_id: req.session_id, message: None, error })).await;
    assert_ne!(code(&reply(&mut t.studio, "s-1").await), 0);
    t.studio.send(&open("s-2")).await;
    assert_eq!(keeps(&mut t.studio, "work").await, credentials);
    let req = loop {
        match sent(&mut t.studio).await {
            Sent::Asked(req) => break req,
            Sent::Closed(_) => {}
            other => panic!("opened: {other:?}"),
        }
    };
    t.studio.send(&NodeFrame::McpProxyReply(McpProxyReply { call_id: req.call_id, session_id: req.session_id, message: Some(json!({ "jsonrpc": "2.0", "id": 1, "result": {} })), error: None })).await;
    assert_eq!(code(&reply(&mut t.studio, "s-2").await), 0);

    // ----------- renamed: gone under the old name, handed over under the new
    t.member.done("integration.profile_update", json!({ "profile": t.work, "slug": "site" }));
    wiped(&mut t.studio, GA, "work").await;
    assert!(t.kept().is_some(), "still signed in");
    let asked = test(&t);
    assert_eq!(keeps(&mut t.studio, "site").await, credentials);
    probed(&mut t.studio, None).await;
    assert_eq!(asked.await.unwrap().unwrap()["output"]["ok"], true);
    t.noted_until("the new name alone", |noted| noted.is_some_and(|noted| noted.contains("\"site\"") && !noted.contains("\"work\""))).await;

    // --- opened as its access is taken away: handed over, but never opened
    t.member.done("integration.profile_update", json!({ "profile": t.work, "slug": "work" }));
    wiped(&mut t.studio, GA, "site").await;
    t.studio.send(&open("s-3")).await;
    let (order, _) = offered(&mut t.studio, "work").await;
    t.member.done("integration.update", json!({ "connection": t.connection, "enabled": false }));
    saved(&mut t.studio, &order).await;
    let denied = t
        .studio
        .until("a refusal", |frame| match frame {
            HubFrame::McpProxyReq(req) => panic!("never opened: {req:?}"),
            HubFrame::McpProxyReply(reply) if reply.call_id == "s-3" => Some(reply.clone()),
            _ => None,
        })
        .await;
    assert_eq!(code(&denied), MCP_ACCESS_DENIED);
    t.member.done("integration.update", json!({ "connection": t.connection, "enabled": true }));

    // ------------- cleared by its owner: signed out for real, and stays so
    let clear = t.later("integration.profile_secret_clear", json!({ "integration_id": GA, "profile_id": t.work }));
    cleared(&mut t.studio, "work").await;
    let Sent::Order(order) = sent(&mut t.studio).await else { panic!("everything else it keeps") };
    assert!(matches!(&order.op, IntegrationOp::ProfileSecretClear { keys, .. } if keys.is_empty()), "{:?}", order.op);
    t.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::SecretsCleared { cleared: Vec::new() } })).await;
    assert_eq!(clear.await.unwrap().unwrap()["output"]["ok"], true);
    assert!(t.kept().is_none());
    let row = t.profile().await;
    assert_eq!((row.auth_state, row.auth_reason.as_deref()), (ProfileAuthState::Expired, Some("Signed out")));
    t.nothing_noted().await;
    let mut t = t.restarted().await;
    t.refresh().await;
    left_alone(&mut t.studio).await;
    let (_, turn) = running(&mut t.member, &mut t.studio, STUDIO, &t.project).await;
    assert!(turn.mcp_servers.iter().all(|s| s.id != server), "{:?}", turn.mcp_servers);
}

/// S3 P2-1: whatever ends a sign-in while its machine is being handed it
/// leaves nothing kept on the hub nor on the machine.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_in_ended_while_it_is_finished_leaves_nothing_behind() {
    let mut t = Traffic::open("oauth-pkce-finish-race").await;
    let other = "integration.profile_update";
    for (what, said) in [("cancelled", "was stopped"), ("moved", "moved to another machine"), ("unpinned", "taken off its machine"), ("renamed", "was changed"), ("removed", "was removed")] {
        let (flow, done) = t.finishing();
        let (order, _) = offered(&mut t.studio, "work").await;
        assert!(t.kept().is_some() && t.noted().is_some(), "{what}");
        let update = match what {
            "cancelled" => {
                t.member.done("integration.remote_mcp_oauth_cancel", json!({ "flow_id": flow }));
                None
            }
            "removed" => {
                t.member.done("integration.profile_remove", json!({ "profile": t.work }));
                None
            }
            "moved" => Some(t.later(other, json!({ "profile": t.work, "node": LAPTOP }))),
            "unpinned" => Some(t.later("integration.update", json!({ "connection": t.connection, "clear": ["default_node"] }))),
            _ => Some(t.later(other, json!({ "profile": t.work, "slug": "site" }))),
        };
        // Applied before the machine answers.
        let by = std::time::Instant::now() + QUICK;
        while update.is_some() && { let row = t.profile().await; row.slug == "work" && row.node_id.is_none() && t.default_node().await.is_some() } {
            assert!(std::time::Instant::now() < by, "{what}");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        saved(&mut t.studio, &order).await;
        // Taken back; or, removed or renamed, wiped with all its folder holds,
        // after which nothing is asked for: the slug may be another's by then.
        let mut emptied = !["removed", "renamed"].contains(&what);
        let mut gone = !emptied;
        while !(emptied && gone) {
            let order = match sent(&mut t.studio).await {
                Sent::Order(order) => order,
                Sent::Closed(_) => continue,
                other => panic!("{what}: {other:?}"),
            };
            let result = match &order.op {
                IntegrationOp::ProfileSecretClear { profile, keys, .. } if !gone && profile == "work" && keys == &[GA_ENV] => {
                    gone = true;
                    IntegrationResult::SecretsCleared { cleared: vec![GA_ENV.into()] }
                }
                IntegrationOp::ProfileWipe { .. } => {
                    emptied = true;
                    IntegrationResult::ProfileWiped { removed_secrets: true, removed_profile_dir: false, left: None }
                }
                other => panic!("{what}: {other:?}"),
            };
            t.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result })).await;
        }
        let refused = done.await.unwrap().unwrap_err().to_string();
        assert!(refused.contains(said), "{what}: {refused}");
        if let Some(update) = update {
            assert!(update.await.unwrap().is_ok(), "{what}");
        }
        assert!(t.kept().is_none(), "{what}: nothing kept");
        t.nothing_noted().await;
        t.refresh().await;
        left_alone(&mut t.studio).await;
        if what != "removed" {
            assert_ne!(t.profile().await.auth_state, ProfileAuthState::Ok, "{what}");
            t.member.done(other, json!({ "profile": t.work, "slug": "work", "clear": ["node"] }));
            if what == "renamed" {
                wiped(&mut t.studio, GA, "site").await;
            }
            t.member.done("integration.update", json!({ "connection": t.connection, "default_node": STUDIO }));
        }
    }
}

/// S3 P2-1: a level lowered while its sign-in at a higher one is finished
/// waits for it, then lets it go whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_level_lowered_while_a_sign_in_is_finished_keeps_no_broader_one() {
    let mut w = World::open("oauth-pkce-finish-lowered").await;
    let started = w.member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "zoho-cliq", "profile_id": w.work, "tier": "standard", "secrets": { "client_secret": SECRET } }))["output"].clone();
    let (flow, state) = (started["flow_id"].as_str().unwrap().to_owned(), param(started["authorize_url"].as_str().unwrap(), "state"));
    let done = w.later("integration.remote_mcp_oauth_finish", json!({ "flow_id": flow, "returned_url": format!("{PASTE}?state={state}&code=1000.code-high") }));
    let order = tokio::time::timeout(QUICK, w.node().until("its token", order_of)).await.expect("handed over");
    let lowered = w.later("integration.profile_update", json!({ "profile": w.work, "capability_tier": "read_only" }));
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    w.node().send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::SecretsSaved { saved: vec![ENV.into()] } })).await;
    w.clears().await;
    assert!(lowered.await.unwrap().is_ok());
    let _ = done.await.unwrap();
    assert!(w.kept().is_none(), "no broader sign-in under a narrower level");
    let row = w.profile().await;
    assert_eq!((row.capability_tier, row.auth_state), (pill_proto::CapabilityTier::ReadOnly, ProfileAuthState::Expired));
    assert!(w.hub.keys.test_secret("remote_mcp:@handed").is_none());
}

/// S5b P2: a profile changed while its sign-in's code is traded, before
/// anything is kept, is never written over: a level lowered stays lowered,
/// one the sign-in was to raise stays as it is on a profile that changed
/// otherwise, and the sign-in is refused, nothing kept or handed over.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_level_lowered_while_a_code_is_traded_is_never_raised_again() {
    let mut w = World::open("oauth-pkce-trade-lowered").await;
    for (what, from, change, said) in [
        ("lowered", "standard", json!({ "profile": w.work, "capability_tier": "read_only" }), "level was lowered"),
        ("renamed", "read_only", json!({ "profile": w.work, "slug": "site" }), "was changed"),
    ] {
        w.member.done("integration.profile_update", json!({ "profile": w.work, "capability_tier": from }));
        let started = w.member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "zoho-cliq", "profile_id": w.work, "tier": "standard", "secrets": { "client_secret": SECRET } }))["output"].clone();
        let (flow, state) = (started["flow_id"].as_str().unwrap().to_owned(), param(started["authorize_url"].as_str().unwrap(), "state"));
        let (socket, who) = (w.hub.config.socket.clone(), w.who.clone());
        *w.zoho.on_trade.lock().unwrap() = Some(Box::new(move || {
            tokio::task::block_in_place(|| Client::connect(&socket, who).done("integration.profile_update", change));
        }));
        let done = w.later("integration.remote_mcp_oauth_finish", json!({ "flow_id": flow, "returned_url": format!("{PASTE}?state={state}&code=1000.code-{what}") }));
        let refused = tokio::time::timeout(QUICK, done).await.expect("refused, the studio asked nothing").unwrap().unwrap_err().to_string();
        assert!(refused.contains(said), "{what}: {refused}");
        assert!(w.zoho.on_trade.lock().unwrap().is_none(), "{what}: changed as it was traded");
        assert_eq!(w.profile().await.capability_tier, pill_proto::CapabilityTier::ReadOnly, "{what}: never raised");
        assert!(w.kept().is_none(), "{what}: nothing kept");
        assert!(w.hub.keys.test_secret("remote_mcp:@handed").is_none(), "{what}: nothing handed over");
        if what == "renamed" {
            wiped(w.node(), "zoho-cliq", "work").await;
        }
        left_alone(w.node()).await;
    }
}

/// R2 Minor 1: a machine that still owes an earlier sign-in, away as the
/// next one is made for it: that one is the machine's all the same, and is
/// signed out as its profile moves, never handed to the next machine.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_in_made_for_a_machine_that_owes_one_never_follows_its_profile() {
    let mut t = Traffic::open("oauth-pkce-owed-move").await;
    t.sign_in("work").await;
    t.studio_away().await;
    let said = t.later("integration.profile_secret_clear", json!({ "integration_id": GA, "profile_id": t.work, "keys": [GA_ENV] })).await.unwrap().unwrap_err().to_string();
    assert!(said.contains("did not answer"), "as the app tells a machine away: {said}");
    assert!(t.kept().is_none() && t.noted().unwrap().contains("\"owed\":true"));

    let (_, done) = t.finishing();
    assert!(done.await.unwrap().is_err(), "its machine is away");
    assert!(t.kept().is_some(), "kept for when it is back");
    assert!(t.noted().unwrap().contains("\"owed\":true"), "what it owed before stands");
    t.member.done("integration.profile_update", json!({ "profile": t.work, "node": LAPTOP }));
    assert!(t.kept().is_none(), "let go as it moves");
    let row = t.profile().await;
    assert_eq!((row.auth_state, row.auth_reason.as_deref()), (ProfileAuthState::Expired, Some("Moved to another machine, sign in again")));
    t.refresh().await;
    left_alone(&mut t.studio).await;
    let mut studio = on_line(&t.hub, STUDIO, STUDIO_KEY).await;
    cleared(&mut studio, "work").await;
    t.nothing_noted().await;
}

/// S5b Minor 1: a profile on no machine of its own is renamed without being
/// signed out, its old name alone taken back; put on another machine before
/// it is handed over again, it is signed out as any other is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_profile_on_no_machine_of_its_own_is_renamed_still_signed_in() {
    let mut t = Traffic::open("oauth-pkce-unpinned").await;
    t.member.done("integration.update", json!({ "connection": t.connection, "clear": ["default_node"] }));
    let (_, done) = t.finishing_at(Some(STUDIO));
    keeps(&mut t.studio, "work").await;
    assert_eq!(done.await.unwrap().unwrap()["output"]["state"], "done");
    common::signed_in(&t.hub, &t.work).await;

    t.member.done("integration.profile_update", json!({ "profile": t.work, "slug": "site" }));
    wiped(&mut t.studio, GA, "work").await;
    assert!(t.kept().is_some(), "still signed in");
    assert_eq!(t.profile().await.auth_state, ProfileAuthState::Ok);
    t.noted_until("the new name alone", |noted| noted.is_some_and(|noted| noted.contains("\"site\"") && !noted.contains("\"work\""))).await;

    let mut laptop = on_line(&t.hub, LAPTOP, LAPTOP_KEY).await;
    t.member.done("integration.profile_update", json!({ "profile": t.work, "node": LAPTOP }));
    assert!(t.kept().is_none(), "never copied to the next machine");
    cleared(&mut t.studio, "site").await;
    t.nothing_noted().await;
    t.refresh().await;
    left_alone(&mut laptop).await;
}

/// R2 Minor 2, S5b Minor 2: what a machine holds that could not be noted as
/// owed is asked for all the same and never said to be gone; and a sign-in
/// gone by itself (a hub stopped halfway through letting it go) is taken
/// back on the next tick.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_could_not_be_noted_is_asked_for_and_never_said_to_be_gone() {
    let mut t = Traffic::open("oauth-pkce-unnoted").await;
    let list = "remote_mcp:@handed";
    let clear = json!({ "integration_id": GA, "profile_id": t.work, "keys": [GA_ENV] });

    // ------------------------------------------- the list cannot be written
    t.sign_in("work").await;
    let db = rusqlite::Connection::open(t.hub.config.keys_path()).unwrap();
    db.busy_timeout(QUICK).unwrap();
    db.execute_batch(&format!("CREATE TRIGGER full BEFORE UPDATE ON secret WHEN NEW.name = '{list}' BEGIN SELECT RAISE(ABORT, 'disk full'); END;")).unwrap();
    let asked = t.later("integration.profile_secret_clear", clear.clone());
    cleared(&mut t.studio, "work").await;
    let said = asked.await.unwrap().unwrap_err().to_string();
    assert!(said.contains("could not note") && said.contains("disk full"), "{said}");
    assert!(t.kept().is_none());
    db.execute_batch("DROP TRIGGER full;").unwrap();

    // Cleared whole: everything else its machine keeps is cleared all the
    // same, and only then is it said.
    t.sign_in("work").await;
    db.execute_batch(&format!("CREATE TRIGGER full BEFORE UPDATE ON secret WHEN NEW.name = '{list}' BEGIN SELECT RAISE(ABORT, 'disk full'); END;")).unwrap();
    let asked = t.later("integration.profile_secret_clear", json!({ "integration_id": GA, "profile_id": t.work }));
    cleared(&mut t.studio, "work").await;
    let Sent::Order(order) = sent(&mut t.studio).await else { panic!("everything else it keeps") };
    assert!(matches!(&order.op, IntegrationOp::ProfileSecretClear { keys, .. } if keys.is_empty()), "{:?}", order.op);
    t.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::SecretsCleared { cleared: Vec::new() } })).await;
    let said = asked.await.unwrap().unwrap_err().to_string();
    assert!(said.contains("could not note") && said.contains("disk full"), "{said}");
    db.execute_batch("DROP TRIGGER full;").unwrap();

    // ---------------------------------------------- the list does not read
    t.sign_in("work").await;
    let noted = t.noted().unwrap();
    t.hub.keys.put_secret(list, "not a list", T0).unwrap();
    let asked = t.later("integration.profile_secret_clear", clear.clone());
    cleared(&mut t.studio, "work").await;
    let said = asked.await.unwrap().unwrap_err().to_string();
    assert!(said.contains("could not note"), "{said}");
    assert!(t.kept().is_none());

    // It reads again: what it still says is held, with no sign-in kept, is
    // taken back on the next tick.
    t.hub.keys.put_secret(list, &noted, T0).unwrap();
    let way = t.hub.way.clone();
    let tick = tokio::spawn(async move { pill_hub::integrations::oauth_pkce::refresh_all(&way).await });
    cleared(&mut t.studio, "work").await;
    tick.await.unwrap();
    t.nothing_noted().await;
    let asked = t.later("integration.profile_secret_clear", clear);
    cleared(&mut t.studio, "work").await;
    assert_eq!(asked.await.unwrap().unwrap()["output"]["cleared_keys"], json!([GA_ENV]), "said to be gone once it is known to be");
    t.nothing_noted().await;
}

/// S5d A1: a machine that answers and does not clear what it keeps is said to
/// have refused, with its reason, and never to be away.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_that_refuses_to_clear_is_never_said_to_be_away() {
    let mut t = Traffic::open("oauth-pkce-refused").await;
    t.sign_in("work").await;
    // A name it does not know beside it: refused whole, nothing signed out.
    let refused = t.member.cmd("integration.profile_secret_clear", json!({ "integration_id": GA, "profile_id": t.work, "keys": [GA_ENV, "no_such_key"] })).unwrap_err().to_string();
    assert!(refused.contains("no_such_key"), "{refused}");
    assert!(t.kept().is_some() && t.profile().await.auth_state == ProfileAuthState::Ok);
    left_alone(&mut t.studio).await;
    let asked = t.later("integration.profile_secret_clear", json!({ "integration_id": GA, "profile_id": t.work, "keys": [GA_ENV] }));
    let order = loop {
        match sent(&mut t.studio).await {
            Sent::Order(order) => break order,
            Sent::Closed(_) => {}
            other => panic!("taken back: {other:?}"),
        }
    };
    assert!(matches!(&order.op, IntegrationOp::ProfileSecretClear { .. }), "{:?}", order.op);
    t.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Refused { reason: "the disk is read-only".into() } })).await;
    let said = asked.await.unwrap().unwrap_err().to_string();
    assert!(said.contains("did not clear what it keeps (the disk is read-only)"), "{said}");
    // The app's `AWAY` words.
    for away in ["is away", "did not answer", "not connected", "offline"] {
        assert!(!said.contains(away), "{away}: {said}");
    }
    assert!(t.kept().is_none(), "signed out all the same");
    assert!(t.noted().unwrap().contains("\"owed\":true"), "and asked again");
    let way = t.hub.way.clone();
    let tick = tokio::spawn(async move { pill_hub::integrations::oauth_pkce::refresh_all(&way).await });
    cleared(&mut t.studio, "work").await;
    tick.await.unwrap();
    t.nothing_noted().await;
}

/// S3 P2-2: a machine away while its sign-in is let go gives back what it
/// holds once it returns, whether or not the hub restarted meanwhile, and is
/// asked again where it did not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_away_gives_its_credentials_back_when_it_returns() {
    let mut t = Traffic::open("oauth-pkce-owed").await;
    t.sign_in("work").await;
    let (_, turn) = running(&mut t.member, &mut t.studio, STUDIO, &t.project).await;
    let server = integration_server_id(GA, &t.work);
    assert!(turn.mcp_servers.iter().any(|s| s.id == server), "{:?}", turn.mcp_servers);

    // ------------- Google refuses its renewal while the studio is away
    let stand_in = on_line(&t.hub, LAPTOP, LAPTOP_KEY).await;
    std::mem::replace(&mut t.studio, stand_in).close().await;
    t.clock.advance(3_600_000);
    *t.google.refuse.lock().unwrap() = Some("invalid_grant".into());
    // Its line may be seen gone a moment later: refused either way.
    t.refresh().await;
    assert!(t.kept().is_none());
    t.refresh().await;
    assert!(t.noted().is_some_and(|noted| noted.contains("\"owed\":true") && !noted.contains("rt-") && !noted.contains(GA_SECRET)), "owed, and no secret noted: {:?}", t.noted());
    *t.google.refuse.lock().unwrap() = None;

    // Back: its server is ended there, though the hub holds no session of
    // it, and its credentials asked for; refused, asked again on a tick.
    t.studio = on_line(&t.hub, STUDIO, STUDIO_KEY).await;
    let mut closed = false;
    let order = loop {
        match sent(&mut t.studio).await {
            Sent::Closed(None) => closed = true,
            Sent::Order(order) => break order,
            other => panic!("{other:?}"),
        }
    };
    assert!(closed, "no process of it survives the machine's return");
    assert!(matches!(&order.op, IntegrationOp::ProfileSecretClear { keys, .. } if keys == &[GA_ENV]), "{:?}", order.op);
    t.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Refused { reason: "disk full".into() } })).await;
    let way = t.hub.way.clone();
    let tick = tokio::spawn(async move { pill_hub::integrations::oauth_pkce::refresh_all(&way).await });
    cleared(&mut t.studio, "work").await;
    tick.await.unwrap();
    t.nothing_noted().await;

    // ----- its profile removed while it is away, and the hub restarted since:
    // wiped whole as it is back, and nothing asked for apart
    t.sign_in("work").await;
    let stand_in = on_line(&t.hub, LAPTOP, LAPTOP_KEY).await;
    std::mem::replace(&mut t.studio, stand_in).close().await;
    t.member.done("integration.profile_remove", json!({ "profile": t.work }));
    assert!(t.kept().is_none());
    t.noted_until("owed", |noted| noted.is_some_and(|noted| noted.contains("\"owed\":true"))).await;
    let mut t = t.restarted().await;
    wiped(&mut t.studio, GA, "work").await;
    t.nothing_noted().await;
    left_alone(&mut t.studio).await;
}

/// A sign-in kept without what its program needs is signed out, never
/// "retry"; and a hosted server's sign-in kept under the profile's key never
/// lends its client's secret to the program's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_in_that_cannot_be_handed_over_is_signed_out() {
    let mut t = Traffic::open("oauth-pkce-unusable").await;
    t.sign_in("work").await;
    let (thread, _) = running(&mut t.member, &mut t.studio, STUDIO, &t.project).await;
    let server = integration_server_id(GA, &t.work);
    let whole = t.kept().unwrap();
    let tokens = RemoteMcpTokenStore::new(t.hub.keys.clone());
    tokens.save(&t.key, &RemoteMcpTokens { refresh_token: None, ..whole.clone() }, T0).unwrap();
    t.studio.send(&request_in("s-1", &thread, server.as_str(), "s-1", json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }), true)).await;
    cleared(&mut t.studio, "work").await;
    let denied = reply(&mut t.studio, "s-1").await;
    assert_eq!((code(&denied), denied.error.as_deref()), (MCP_ACCESS_DENIED, Some(SIGNED_OUT)));
    assert!(t.kept().is_none());
    assert_eq!(t.profile().await.auth_state, ProfileAuthState::Expired);
    t.nothing_noted().await;

    let start = json!({ "integration_id": GA, "profile_id": t.work });
    tokens.save(&t.key, &RemoteMcpTokens { resource: "https://mcp.example.com/mcp".into(), ..whole.clone() }, T0).unwrap();
    let refused = t.member.cmd("integration.remote_mcp_oauth_start", start.clone()).unwrap_err();
    assert!(refused.to_string().contains("enter the OAuth client secret"), "{refused}");
    tokens.save(&t.key, &whole, T0).unwrap();
    assert!(t.member.cmd("integration.remote_mcp_oauth_start", start).is_ok(), "the program's own is used again");
}
