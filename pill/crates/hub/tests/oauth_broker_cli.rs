//! A program's sign-in through Pill's broker (`auth.oauth.broker_url`), end
//! to end through the owner's own commands, the hub's callback and a machine
//! that keeps the profile, against a scripted Intuit and broker: QuickBooks
//! Online.
//!
//! - The browser goes to the address Intuit's discovery document names, with
//!   no PKCE and the broker's one redirect; the `state` carries the hub's
//!   own address, and only that whole `state` finishes the sign-in.
//! - The company (`realmId`) comes back with the code: without a good one
//!   nothing is traded. It is handed to the machine with the access token,
//!   and neither is in the record.
//! - Renewed through the broker, each rotated refresh token kept. Only
//!   `invalid_grant` signs out: the broker's own client refused does not.
//! - Its profile removed or QuickBooks disconnected: let go here at once,
//!   wiped off the machine, and revoked at Intuit, tried again while the
//!   broker is busy.
//! - Moved to another machine, cleared, stopped or found gone: both of its
//!   variables taken back from every machine, in one order each, and the
//!   sign-in revoked once.
//! - Held back from a member until it is offered.
//!
//! Every name, id and token here is synthetic.
//!
//! Run with `cargo test -p pill-hub --test oauth_broker_cli`.

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use common::*;
use pill_hub::remote_mcp::{token_key, HttpRequest, HttpResponse, RemoteMcpTokenStore, RemoteMcpTokens, Transport};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::integrations_exec::{IntegrationAnswer, IntegrationOp, IntegrationOrder, IntegrationResult, INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE};
use pill_proto::wire::{HubFrame, NodeFrame};
use pill_proto::{IntegrationProfileRow, ProfileAuthState};
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
const HOUR: i64 = 3_600_000;
const QUICK: Duration = Duration::from_secs(20);
const DISCOVERY: &str = "https://developer.api.intuit.com/.well-known/openid_configuration";
const SANDBOX_DISCOVERY: &str = "https://developer.api.intuit.com/.well-known/openid_sandbox_configuration";
const BROKER: &str = "https://oauth.pill.dev/intuit";
const REDIRECT: &str = "https://oauth.pill.dev/intuit/callback";
const ORIGIN: &str = "http://127.0.0.1:8790";
const CALLBACK: &str = "http://127.0.0.1:8790/oauth/remote-mcp/callback";
const PASTE: &str = "http://127.0.0.1:51180/";
const REALM: &str = "9341450000000001";
const TOKEN_ENV: &str = "QBO_ACCESS_TOKEN";
const REALM_ENV: &str = "QBO_REALM_ID";
const STUDIO: &str = "nod_01JD0000000000000000000001";
const STUDIO_KEY: &str = "the-key-of-the-studio";

fn plugins() {
    static PLUGINS: OnceLock<PathBuf> = OnceLock::new();
    PLUGINS.get_or_init(|| {
        let bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations");
        let root = std::env::temp_dir().join(format!("pill-oauth-broker-plugins-{}", std::process::id()));
        let to = root.join("integrations").join("quickbooks");
        std::fs::create_dir_all(&to).unwrap();
        std::fs::copy(bundled.join("quickbooks").join("pill-plugin.json"), to.join("pill-plugin.json")).unwrap();
        // Set once, before any hub of this process reads its catalog; the
        // test drives the refresher itself.
        std::env::set_var("PILL_HUB_PLUGINS", &root);
        std::env::set_var("PILL_HUB_NO_OAUTH_REFRESHER", "1");
        root
    });
}

/// Intuit and Pill's broker, scripted: what each was sent is kept.
#[derive(Default)]
struct Intuit {
    seen: Mutex<Vec<HttpRequest>>,
    minted: Mutex<u32>,
    /// A renewal is answered with this status and `error`.
    refuse_refresh: Mutex<Option<(u16, &'static str)>>,
    /// The next revocations are answered with these, before one works.
    refuse_revoke: Mutex<Vec<u16>>,
    /// The token endpoint the discovery document names, where not Intuit's.
    token_endpoint: Mutex<Option<&'static str>>,
    /// The redirect the broker says its client is registered with.
    registered: Mutex<Option<&'static str>>,
    /// Run whole inside the next code's trade, and the next renewal's: what
    /// the member does while the broker is at it.
    during_trade: Mutex<Option<Meanwhile>>,
    during_refresh: Mutex<Option<Meanwhile>>,
}

type Meanwhile = std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>;

impl Intuit {
    /// The JSON bodies posted to the broker's `path`.
    fn posted(&self, path: &str) -> Vec<Value> {
        self.seen.lock().unwrap().iter().filter(|request| request.method == "POST" && request.url == format!("{BROKER}{path}")).map(|request| serde_json::from_slice(&request.body).unwrap()).collect()
    }

    fn asked(&self, url: &str) -> usize {
        self.seen.lock().unwrap().iter().filter(|request| request.url == url).count()
    }

    fn answer(&self, request: &HttpRequest) -> HttpResponse {
        let said = |status: u16, value: Value| HttpResponse { status, headers: vec![("content-type".into(), "application/json".into()), ("intuit_tid".into(), "1-6b2bb9a6-5bb261fe".into())], body: value.to_string().into_bytes() };
        let minted = || {
            let mut n = self.minted.lock().unwrap();
            *n += 1;
            said(200, json!({ "token_type": "bearer", "access_token": format!("qbo-at-{n}-0123456789"), "refresh_token": format!("qbo-rt-{n}-0123456789"), "expires_in": 3600, "x_refresh_token_expires_in": 8_726_400 }))
        };
        match (request.method, request.url.as_str()) {
            ("GET", DISCOVERY | SANDBOX_DISCOVERY) => said(
                200,
                json!({
                    "issuer": "https://oauth.platform.intuit.com/op/v1",
                    "authorization_endpoint": "https://appcenter.intuit.com/connect/oauth2",
                    "token_endpoint": self.token_endpoint.lock().unwrap().unwrap_or("https://oauth.platform.intuit.com/oauth2/v1/tokens/bearer"),
                    "revocation_endpoint": "https://developer.api.intuit.com/v2/oauth2/tokens/revoke",
                }),
            ),
            ("GET", url) if url.starts_with(&format!("{BROKER}/client?env=")) => {
                let env = url.rsplit('=').next().unwrap();
                said(200, json!({ "client_id": format!("ABpillclient{env}"), "redirect_uri": self.registered.lock().unwrap().unwrap_or(REDIRECT), "env": env }))
            }
            ("POST", url) if url == format!("{BROKER}/token") => minted(),
            ("POST", url) if url == format!("{BROKER}/refresh") => match *self.refuse_refresh.lock().unwrap() {
                Some((status, error)) => said(status, json!({ "error": error, "error_description": "Incorrect or invalid refresh token" })),
                None => minted(),
            },
            ("POST", url) if url == format!("{BROKER}/revoke") => match self.refuse_revoke.lock().unwrap().pop() {
                Some(status) => said(status, json!({ "error": "temporarily_unavailable" })),
                None => said(200, json!({ "revoked": true })),
            },
            other => panic!("nothing else is ever called: {other:?}"),
        }
    }
}

impl Transport for Intuit {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let answer = self.answer(&request);
        let slot = match request.url.strip_prefix(BROKER) {
            Some("/token") => Some(&self.during_trade),
            Some("/refresh") => Some(&self.during_refresh),
            _ => None,
        };
        let meanwhile = slot.and_then(|slot| slot.lock().unwrap().take());
        if let Some(meanwhile) = meanwhile {
            meanwhile.await;
        }
        self.seen.lock().unwrap().push(request);
        Ok(answer)
    }
}

/// A query parameter of an address, percent-decoded as the tests need.
fn param(url: &str, name: &str) -> Option<String> {
    let query = url.split_once('?')?.1;
    query.split('&').find_map(|pair| pair.split_once('=').filter(|(k, _)| *k == name).map(|(_, v)| v.replace("%3A", ":").replace("%2F", "/")))
}

fn order_of(frame: &HubFrame) -> Option<IntegrationOrder> {
    match frame {
        HubFrame::Integration(order) => Some(order.clone()),
        _ => None,
    }
}

struct World {
    _scratch: Scratch,
    hub: Hub,
    member: Client,
    who: Value,
    clock: Arc<ManualClock>,
    studio: StandIn,
    intuit: Arc<Intuit>,
    work: String,
}

impl World {
    async fn open(name: &str) -> World {
        plugins();
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(ManualClock::at(T0));
        let mut config = Config::at(&data);
        config.tick_ms = 50;
        // No background check comes due: the test drives every renewal.
        config.integration_health_ms = Some(10 * 365 * 24 * 3_600_000);
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = Hub::start(config, clock.clone()).await.unwrap();
        let who = json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() });
        let mut member = Client::connect(&hub.config.socket, who.clone());
        let intuit = Arc::new(Intuit::default());
        hub.way.remote_mcp_oauth_flows().set_transport(intuit.clone());
        member.done("node.pair", json!({ "id": STUDIO, "name": "studio", "public_key": pill_hub::keys::digest(STUDIO_KEY) }));
        let studio = match StandIn::hello_full(&format!("ws://{}", hub.node_address()), STUDIO, STUDIO_KEY, None, false, &[INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE]).await {
            Greeted::Welcomed(node, _) => node,
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        };
        let refused = member.cmd("integration.connect", json!({ "integration_id": "quickbooks", "default_node": STUDIO })).unwrap_err();
        assert!(refused.to_string().contains("is not offered yet"), "held back from a member: {refused}");
        connected_before(&hub, "quickbooks", STUDIO).await;
        let mut world = World { _scratch: scratch, hub, member, who, clock, studio, intuit, work: String::new() };
        world.work = world.profile_add("work", "read_only");
        world
    }

    fn profile_add(&mut self, slug: &str, tier: &str) -> String {
        self.member.created("integration.profile_add", json!({ "integration_id": "quickbooks", "name": slug, "slug": slug, "capability_tier": tier }))
    }

    fn later(&self, name: &'static str, args: Value) -> tokio::task::JoinHandle<Result<Value, Value>> {
        let (socket, who) = (self.hub.config.socket.clone(), self.who.clone());
        tokio::task::spawn_blocking(move || Client::connect(&socket, who).cmd(name, args))
    }

    async fn answers(&mut self, result: IntegrationResult) -> IntegrationOrder {
        let order = tokio::time::timeout(QUICK, self.studio.until("the studio's order", order_of)).await.expect("the studio is asked");
        self.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result })).await;
        order
    }

    /// The studio keeps what it is handed: the access token, and the
    /// company it is for, together and alone.
    async fn keeps(&mut self) -> (String, String) {
        let order = self.answers(IntegrationResult::SecretsSaved { saved: vec![TOKEN_ENV.into(), REALM_ENV.into()] }).await;
        let IntegrationOp::ProfileSecretSet { secrets, .. } = &order.op else { panic!("not a token handed over: {:?}", order.op) };
        assert_eq!(secrets.0.keys().collect::<Vec<_>>(), [TOKEN_ENV, REALM_ENV], "never the refresh token");
        (secrets.0[TOKEN_ENV].clone(), secrets.0[REALM_ENV].clone())
    }

    /// The studio says both are gone.
    async fn clears(&mut self) {
        let order = self.answers(IntegrationResult::SecretsCleared { cleared: vec![TOKEN_ENV.into(), REALM_ENV.into()] }).await;
        assert!(matches!(&order.op, IntegrationOp::ProfileSecretClear { keys, .. } if keys == &vec![TOKEN_ENV.to_owned(), REALM_ENV.to_owned()]), "{:?}", order.op);
    }

    fn kept(&self, profile: &str) -> Option<RemoteMcpTokens> {
        RemoteMcpTokenStore::new(self.hub.keys.clone()).load(&token_key("quickbooks", Some(profile))).map(|(tokens, _)| tokens)
    }

    /// Waits until nothing is kept for `profile`, its machine still waited on.
    async fn let_go(&self, profile: &str) {
        for _ in 0..500 {
            if self.kept(profile).is_none() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("still kept, waiting on a machine");
    }

    async fn auth_state(&self) -> ProfileAuthState {
        let id = self.work.clone();
        self.hub.record.read(move |store| store.find::<IntegrationProfileRow>(&id)).await.unwrap().unwrap().auth_state
    }

    fn start(&mut self, profile: &str, origin: &str) -> Value {
        self.member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "quickbooks", "profile_id": profile, "callback_origin": origin }))["output"].clone()
    }

    /// `profile`'s sign-in to `realm` started and its return pasted back: its
    /// flow, and the finish on its way.
    fn finishing(&mut self, profile: &str, realm: &str) -> (String, tokio::task::JoinHandle<Result<Value, Value>>) {
        let started = self.start(profile, "https://hub.example.com");
        let state = param(started["authorize_url"].as_str().unwrap(), "state").unwrap();
        let flow = started["flow_id"].as_str().unwrap().to_owned();
        let done = self.later("integration.remote_mcp_oauth_finish", json!({ "flow_id": flow, "returned_url": format!("{PASTE}?code=c&state={state}&realmId={realm}") }));
        (flow, done)
    }

    /// `name` sent, and answered, from a line of its own.
    fn meanwhile(&self, name: &'static str, args: Value) -> Meanwhile {
        let (socket, who) = (self.hub.config.socket.clone(), self.who.clone());
        Box::pin(async move {
            tokio::task::spawn_blocking(move || Client::connect(&socket, who).cmd(name, args)).await.unwrap().unwrap();
        })
    }

    /// The refresh tokens revoked, once there are `n`; and no more come.
    async fn revoked_exactly(&self, n: usize) -> Vec<String> {
        self.revoked(n).await;
        tokio::time::sleep(Duration::from_millis(400)).await;
        let mut tokens: Vec<String> = self.intuit.posted("/revoke").iter().map(|body| body["token"].as_str().unwrap().to_owned()).collect();
        assert_eq!(tokens.len(), n, "{tokens:?}");
        tokens.sort();
        tokens
    }

    /// `profile` signed in to `realm`, its return pasted back.
    async fn sign_in(&mut self, profile: &str, realm: &str) {
        let started = self.start(profile, "https://hub.example.com");
        assert_eq!((started["callback_mode"].as_str(), started["redirect_uri"].as_str()), (Some("paste"), Some(PASTE)), "an address the broker does not send on to");
        let state = param(started["authorize_url"].as_str().unwrap(), "state").unwrap();
        let done = self.later("integration.remote_mcp_oauth_finish", json!({ "flow_id": started["flow_id"], "returned_url": format!("{PASTE}?code=c&state={state}&realmId={realm}") }));
        assert_eq!(self.keeps().await.1, realm);
        assert_eq!(done.await.unwrap().unwrap()["output"]["state"], "done");
        signed_in(&self.hub, profile).await;
    }

    /// `integration.profile_test` where the sign-in is refused before the
    /// machine is asked anything.
    fn refused(&mut self) -> String {
        let said = self.member.done("integration.profile_test", json!({ "integration_id": "quickbooks", "profile_id": self.work }))["output"].clone();
        assert_eq!(said["ok"], false, "{said}");
        said["error"].as_str().unwrap().to_owned()
    }

    /// `integration.profile_test`, passing once the studio is handed what is
    /// new.
    async fn passes(&mut self) -> (String, String) {
        let asked = self.later("integration.profile_test", json!({ "integration_id": "quickbooks", "profile_id": self.work }));
        let handed = self.keeps().await;
        let order = self.answers(IntegrationResult::Probed { found: true, ok: true, reason: None }).await;
        assert!(matches!(&order.op, IntegrationOp::Probe { .. }), "{:?}", order.op);
        assert_eq!(asked.await.unwrap().unwrap()["output"]["ok"], true);
        handed
    }

    /// The studio wipes a removed profile, what it was handed for it with the
    /// rest: that is not asked for apart, for the slug may be another's after.
    async fn wipes(&mut self, slug: &str) {
        let order = self.answers(IntegrationResult::ProfileWiped { removed_secrets: true, removed_profile_dir: true, left: None }).await;
        assert_eq!(order.op, IntegrationOp::ProfileWipe { integration_id: "quickbooks".into(), profile: slug.into() });
    }

    /// What the hub has noted machines hold: none once all is given back.
    fn noted(&self) -> Option<String> {
        self.hub.keys.test_secret("remote_mcp:@handed").map(|(text, _)| text)
    }

    async fn nothing_noted(&self) {
        for _ in 0..400 {
            if self.noted().is_none() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("nothing left on any machine: {:?}", self.noted());
    }

    /// The revocations the broker is asked for, once there are `n`.
    async fn revoked(&self, n: usize) -> Vec<Value> {
        for _ in 0..200 {
            if self.intuit.posted("/revoke").len() >= n {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        self.intuit.posted("/revoke")
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn quickbooks_is_signed_in_renewed_and_signed_out_through_the_broker() {
    let mut w = World::open("oauth-broker-cli").await;
    let work = w.work.clone();
    let flows = w.hub.way.remote_mcp_oauth_flows().clone();

    // ------------------------------------------------------------ the start
    let started = w.start(&work, ORIGIN);
    assert_eq!((started["callback_mode"].as_str(), started["redirect_uri"].as_str()), (Some("hub"), Some(CALLBACK)), "{started}");
    let authorize = started["authorize_url"].as_str().unwrap().to_owned();
    assert!(authorize.starts_with("https://appcenter.intuit.com/connect/oauth2?response_type=code&client_id=ABpillclientproduction&"), "live books, left out: {authorize}");
    assert_eq!((param(&authorize, "redirect_uri").as_deref(), param(&authorize, "scope").as_deref()), (Some(REDIRECT), Some("com.intuit.quickbooks.accounting")));
    assert!(!authorize.contains("code_challenge"), "{authorize}");
    let state = param(&authorize, "state").unwrap();
    assert!(state.starts_with("pill1."), "{state}");

    // ----------------------------------------------------------- the return
    let back = |state: &str, realm: &str| pill_hub::remote_mcp_oauth::callback_answer(Some(&flows), &format!("/oauth/remote-mcp/callback?code=XAB-code&state={state}&realmId={realm}")).0;
    let mut other = state.clone();
    other.replace_range(6..7, if &state[6..7] == "A" { "B" } else { "A" });
    assert_eq!((back(&other, REALM), back(&state[..state.len() - 1], REALM)), (400, 400), "only the whole state sent");
    assert_eq!((back(&state, REALM), back(&state, "666")), (200, 400), "taken once");
    assert!(w.intuit.posted("/token").is_empty(), "nothing traded on the callback");
    let polled = w.later("integration.remote_mcp_oauth_poll", json!({ "flow_id": started["flow_id"] }));
    assert_eq!(w.keeps().await, ("qbo-at-1-0123456789".to_owned(), REALM.to_owned()));
    assert_eq!(polled.await.unwrap().unwrap()["output"]["state"], "done");
    assert_eq!(w.intuit.posted("/token"), [json!({ "code": "XAB-code", "redirect_uri": REDIRECT, "env": "production" })]);
    let kept = w.kept(&work).expect("kept sealed on the hub");
    assert_eq!((kept.refresh_token.as_deref(), kept.client_secret.as_deref(), kept.expires_at_ms), (Some("qbo-rt-1-0123456789"), None, Some(T0 + HOUR)));
    signed_in(&w.hub, &work).await;
    let row = w.member.get("row", json!({ "kind": "integration_profile", "id": work })).to_string();
    assert!(!row.contains("qbo-") && !row.contains(REALM), "nothing of it in the record: {row}");

    // ----------------------------------------------- renewed, each rotation kept
    for n in [2, 3] {
        // Five minutes before the hour is up.
        w.clock.advance(HOUR - 4 * 60_000);
        assert_eq!(w.passes().await, (format!("qbo-at-{n}-0123456789"), REALM.to_owned()));
        assert_eq!(w.intuit.posted("/refresh").last().unwrap(), &json!({ "refresh_token": format!("qbo-rt-{}-0123456789", n - 1), "env": "production" }));
        assert_eq!(w.kept(&work).unwrap().refresh_token, Some(format!("qbo-rt-{n}-0123456789")));
    }

    // ------------------- the broker's or Intuit's own trouble signs nobody out
    w.clock.advance(HOUR);
    for (status, error) in [(401, "invalid_client"), (429, "rate_limited"), (502, "bad_gateway"), (503, "unavailable")] {
        *w.intuit.refuse_refresh.lock().unwrap() = Some((status, error));
        let said = w.refused();
        assert!(said.contains(error) && said.contains("intuit_tid 1-6b2bb9a6-5bb261fe") && !said.contains("qbo-"), "{said}");
        assert!(w.kept(&work).is_some() && w.auth_state().await == ProfileAuthState::Ok, "{error} signs nobody out");
    }

    // ----------------------------------- access ended at Intuit: signed out
    *w.intuit.refuse_refresh.lock().unwrap() = Some((400, "invalid_grant"));
    let asked = w.later("integration.profile_test", json!({ "integration_id": "quickbooks", "profile_id": work }));
    w.clears().await;
    let said = asked.await.unwrap().unwrap()["output"]["error"].as_str().unwrap().to_owned();
    assert!(said.contains("invalid_grant") && said.contains("sign in again"), "{said}");
    assert!(w.kept(&work).is_none() && w.auth_state().await == ProfileAuthState::Expired);
    assert!(w.intuit.posted("/revoke").is_empty(), "ended there already");
    assert_eq!(w.intuit.asked(DISCOVERY), 1, "read once, then kept a while");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_in_that_does_not_add_up_trades_and_keeps_nothing() {
    let mut w = World::open("oauth-broker-refused").await;
    let work = w.work.clone();
    for bad in ["", "&realmId=", "&realmId=12a", "&realmId=../1", "&realmId=123456789012345678901234567890123", "&realmId=1&realmId=2"] {
        let started = w.start(&work, ORIGIN);
        let state = param(started["authorize_url"].as_str().unwrap(), "state").unwrap();
        let refused = w.member.cmd("integration.remote_mcp_oauth_finish", json!({ "flow_id": started["flow_id"], "returned_url": format!("{CALLBACK}?code=c&state={state}{bad}") })).unwrap_err().to_string();
        assert!(refused.contains("realmId") || refused.contains("twice"), "{bad:?}: {refused}");
    }
    assert!(w.intuit.posted("/token").is_empty() && w.kept(&work).is_none());

    // A refusal beside a code: told as the refusal, the code never traded.
    let started = w.start(&work, ORIGIN);
    let state = param(started["authorize_url"].as_str().unwrap(), "state").unwrap();
    let refused = w.member.cmd("integration.remote_mcp_oauth_finish", json!({ "flow_id": started["flow_id"], "returned_url": format!("{CALLBACK}?code=c&error=access_denied&state={state}&realmId={REALM}") })).unwrap_err().to_string();
    assert!(refused.contains("did not approve") && w.intuit.posted("/token").is_empty(), "{refused}");

    // The broker answers for another redirect than the manifest's.
    *w.intuit.registered.lock().unwrap() = Some("https://evil.example/callback");
    let start = |w: &mut World| w.member.cmd("integration.remote_mcp_oauth_start", json!({ "integration_id": "quickbooks", "profile_id": w.work, "callback_origin": ORIGIN })).unwrap_err().to_string();
    assert!(start(&mut w).contains("registered with another address"));
    *w.intuit.registered.lock().unwrap() = None;

    // A discovery document that sends the code elsewhere, in a hub of its own
    // (the first one's is kept a while).
    let mut w = World::open("oauth-broker-discovery").await;
    *w.intuit.token_endpoint.lock().unwrap() = Some("https://evil.example/token");
    assert!(start(&mut w).contains("evil.example, which QuickBooks does not name"));
    *w.intuit.token_endpoint.lock().unwrap() = None;
    let work = w.work.clone();
    w.start(&work, ORIGIN);
    assert_eq!(w.intuit.asked(DISCOVERY), 2, "a bad one is not kept");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_profile_moved_to_a_sandbox_signs_in_again_there() {
    let mut w = World::open("oauth-broker-sandbox").await;
    let work = w.work.clone();
    w.sign_in(&work, REALM).await;
    w.member.done("integration.profile_update", json!({ "profile": work, "fields": { "environment": "sandbox" } }));
    assert!(w.refused().contains("needs you to sign in again"), "live books' token is never sent to the sandbox");
    assert!(w.kept(&work).is_some());
    let authorize = w.start(&work, ORIGIN)["authorize_url"].as_str().unwrap().to_owned();
    assert_eq!(param(&authorize, "client_id").as_deref(), Some("ABpillclientsandbox"));
    assert_eq!((w.intuit.asked(DISCOVERY), w.intuit.asked(SANDBOX_DISCOVERY)), (1, 1), "each environment's own document, never the other's kept one");
    w.sign_in(&work, "123").await;
    assert_eq!(w.intuit.posted("/token").last().unwrap()["env"], "sandbox");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_in_let_go_is_gone_here_at_once_and_revoked_at_intuit() {
    let mut w = World::open("oauth-broker-revoke").await;
    let work = w.work.clone();
    w.sign_in(&work, REALM).await;
    // The broker is busy, then not: tried again.
    *w.intuit.refuse_revoke.lock().unwrap() = vec![503];
    w.member.done("integration.profile_remove", json!({ "profile": work }));
    assert!(w.kept(&work).is_none(), "let go here before anything is heard back");
    w.wipes("work").await;
    let body = json!({ "token": "qbo-rt-1-0123456789", "env": "production" });
    assert_eq!(w.revoked(2).await, [body.clone(), body], "its refresh token, and so its access token");

    // QuickBooks disconnected: every profile's, two of one company too.
    let (one, two) = (w.profile_add("one", "read_only"), w.profile_add("two", "read_only"));
    w.sign_in(&one, REALM).await;
    w.sign_in(&two, REALM).await;
    let connection = w.hub.record.read(|store| store.all::<pill_proto::IntegrationConnectionRow>()).await.unwrap().remove(0).id;
    w.member.done("integration.disconnect", json!({ "connection": connection }));
    assert!(w.kept(&one).is_none() && w.kept(&two).is_none());
    let mut tokens: Vec<String> = w.revoked(4).await[2..].iter().map(|body| body["token"].as_str().unwrap().to_owned()).collect();
    tokens.sort();
    assert_eq!(tokens, ["qbo-rt-2-0123456789", "qbo-rt-3-0123456789"]);
}

fn rt(n: u32) -> String {
    format!("qbo-rt-{n}-0123456789")
}

/// P2-1: a sign-in Intuit granted is never left there with nothing kept of
/// it here: stopped, or its profile removed, while the broker trades.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_in_stopped_or_removed_while_it_is_traded_is_revoked() {
    let mut w = World::open("oauth-broker-stopped").await;
    let work = w.work.clone();
    // Stopped: the flow's id is only known once it has started.
    let started = w.start(&work, "https://hub.example.com");
    let state = param(started["authorize_url"].as_str().unwrap(), "state").unwrap();
    *w.intuit.during_trade.lock().unwrap() = Some(w.meanwhile("integration.remote_mcp_oauth_cancel", json!({ "flow_id": started["flow_id"] })));
    let refused = w.later("integration.remote_mcp_oauth_finish", json!({ "flow_id": started["flow_id"], "returned_url": format!("{PASTE}?code=c&state={state}&realmId={REALM}") })).await.unwrap().unwrap_err().to_string();
    assert!(refused.contains("was stopped"), "{refused}");
    assert_eq!(w.revoked_exactly(1).await, [rt(1)]);
    assert!(w.kept(&work).is_none());

    // Removed.
    *w.intuit.during_trade.lock().unwrap() = Some(w.meanwhile("integration.profile_remove", json!({ "profile": work })));
    let (_, done) = w.finishing(&work, REALM);
    let refused = done.await.unwrap().unwrap_err().to_string();
    assert!(refused.contains("was removed while it signed in"), "{refused}");
    assert_eq!(w.revoked_exactly(2).await, [rt(1), rt(2)]);
    assert!(w.kept(&work).is_none(), "nothing under a profile that is gone");
}

/// P2-1: a profile removed after its sign-in was last looked at and before
/// it is kept: a renewal of the sign-in before it holds the finish there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_profile_removed_as_its_sign_in_is_kept_leaves_nothing_behind() {
    let mut w = World::open("oauth-broker-race").await;
    let work = w.work.clone();
    w.sign_in(&work, REALM).await;
    w.clock.advance(HOUR);
    let (go, wait) = tokio::sync::oneshot::channel::<()>();
    *w.intuit.during_refresh.lock().unwrap() = Some(Box::pin(async move { wait.await.unwrap() }));
    let renewing = w.later("integration.profile_test", json!({ "integration_id": "quickbooks", "profile_id": work }));
    for _ in 0..200 {
        if w.intuit.during_refresh.lock().unwrap().is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let (_, done) = w.finishing(&work, REALM);
    for _ in 0..200 {
        if w.intuit.posted("/token").len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // Traded, its profile seen, and waiting for the renewal's turn to end.
    tokio::time::sleep(Duration::from_millis(500)).await;
    w.member.done("integration.profile_remove", json!({ "profile": work }));
    go.send(()).unwrap();
    // What the machine is asked meanwhile (its wipe, a token taken back) is
    // answered in whatever order it comes.
    let answered = async {
        loop {
            let order = w.studio.until("an order", order_of).await;
            let result = match &order.op {
                IntegrationOp::ProfileSecretSet { .. } => panic!("a removed profile's machine is given nothing"),
                IntegrationOp::ProfileSecretClear { .. } => IntegrationResult::SecretsCleared { cleared: Vec::new() },
                IntegrationOp::ProfileWipe { .. } => IntegrationResult::ProfileWiped { removed_secrets: true, removed_profile_dir: true, left: None },
                other => panic!("{other:?}"),
            };
            w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result })).await;
        }
    };
    let refused = tokio::select! {
        () = answered => unreachable!(),
        done = done => done.unwrap().unwrap_err().to_string(),
    };
    assert!(refused.contains("was removed while it signed in"), "{refused}");
    let _ = renewing.await.unwrap();
    assert!(w.kept(&work).is_none(), "nothing under a profile that is gone");
    assert_eq!(w.revoked_exactly(3).await, [rt(1), rt(2), rt(3)], "the one kept, its renewal and the new one");
}

/// P2-1: signed in again, the sign-in before is revoked where it was to
/// another company or environment, and never where it was to the same one:
/// that could end the new one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn signing_in_again_revokes_the_one_before_only_where_its_company_differs() {
    let mut w = World::open("oauth-broker-again").await;
    let work = w.work.clone();
    w.sign_in(&work, REALM).await;
    w.sign_in(&work, REALM).await;
    assert!(w.revoked_exactly(0).await.is_empty(), "the same company");
    w.sign_in(&work, "222").await;
    assert_eq!(w.revoked_exactly(1).await, [rt(2)], "another company");
    assert_eq!(w.kept(&work).unwrap().refresh_token, Some(rt(3)));
    w.member.done("integration.profile_update", json!({ "profile": work, "fields": { "environment": "sandbox" } }));
    w.sign_in(&work, "222").await;
    assert_eq!(w.revoked_exactly(2).await, [rt(2), rt(3)], "another environment");
    assert_eq!(w.intuit.posted("/revoke")[1]["env"], "production", "revoked where it was signed in");
}

/// P2-1: a lowered level revokes the sign-in it lets go; one lowered by
/// signing in again at the lower level, to the same company, revokes
/// nothing; and a try left for later is called off once that company is
/// signed in to anew.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lowered_level_revokes_its_sign_in_but_never_the_one_that_follows() {
    let mut w = World::open("oauth-broker-lowered").await;
    let books = w.profile_add("books", "standard");
    let lowered = json!({ "profile": books, "capability_tier": "read_only" });
    let raised = json!({ "profile": books, "capability_tier": "standard" });
    w.sign_in(&books, REALM).await;
    let lower = w.later("integration.profile_update", lowered.clone());
    w.clears().await;
    // Its take-back runs under the sign-in's lock, which lowering holds
    // already: taken a second time it would never be answered.
    tokio::time::timeout(QUICK, lower).await.expect("lowered, never waiting on itself").unwrap().unwrap();
    assert!(w.kept(&books).is_none());
    assert_eq!(w.revoked_exactly(1).await, [rt(1)]);

    // Lowered by the sign-in itself.
    w.member.done("integration.profile_update", raised.clone());
    w.sign_in(&books, REALM).await;
    let started = w.member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "quickbooks", "profile_id": books, "tier": "read_only", "callback_origin": "https://hub.example.com" }))["output"].clone();
    let state = param(started["authorize_url"].as_str().unwrap(), "state").unwrap();
    let done = w.later("integration.remote_mcp_oauth_finish", json!({ "flow_id": started["flow_id"], "returned_url": format!("{PASTE}?code=c&state={state}&realmId={REALM}") }));
    w.clears().await;
    assert_eq!(w.keeps().await.0, "qbo-at-3-0123456789");
    assert_eq!(done.await.unwrap().unwrap()["output"]["state"], "done");
    assert_eq!(w.revoked_exactly(1).await, [rt(1)], "the same company: nothing more");

    // The broker is busy as the level is lowered; signed in again before
    // the next try, five seconds on.
    w.member.done("integration.profile_update", raised);
    *w.intuit.refuse_revoke.lock().unwrap() = vec![503, 503, 503];
    let lower = w.later("integration.profile_update", lowered);
    w.clears().await;
    lower.await.unwrap().unwrap();
    w.revoked(2).await;
    w.sign_in(&books, REALM).await;
    tokio::time::sleep(Duration::from_millis(6_000)).await;
    assert_eq!(w.intuit.posted("/revoke").len(), 2, "the later try could end the new sign-in");
    assert_eq!(w.kept(&books).unwrap().refresh_token, Some(rt(4)));
}

const LAPTOP: &str = "nod_01JD0000000000000000000002";
const LAPTOP_KEY: &str = "the-key-of-the-laptop";

/// Whatever lets a sign-in of two variables go takes both back, in one order
/// a machine, and revokes it at Intuit once: its profile moved to another
/// machine, its secrets cleared by either variable, or the sign-in stopped
/// as its machine is handed it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_way_out_takes_both_variables_back_and_revokes_once() {
    let mut w = World::open("oauth-broker-ways-out").await;
    let work = w.work.clone();
    w.member.done("node.pair", json!({ "id": LAPTOP, "name": "laptop", "public_key": pill_hub::keys::digest(LAPTOP_KEY) }));

    // Moved: signed out, never copied to the laptop.
    w.sign_in(&work, REALM).await;
    let noted = w.noted().expect("noted as it is handed over");
    assert!(noted.contains(TOKEN_ENV) && noted.contains(REALM_ENV) && !noted.contains("qbo-") && !noted.contains(REALM), "each variable, and no value: {noted}");
    w.member.done("integration.profile_update", json!({ "profile": work, "node": LAPTOP }));
    w.clears().await;
    assert!(w.kept(&work).is_none() && w.auth_state().await == ProfileAuthState::Expired);
    assert_eq!(w.revoked_exactly(1).await, [rt(1)]);
    w.nothing_noted().await;
    w.member.done("integration.profile_update", json!({ "profile": work, "clear": ["node"] }));

    // Cleared by the company's variable alone: the sign-in whole.
    w.sign_in(&work, REALM).await;
    let clear = w.later("integration.profile_secret_clear", json!({ "integration_id": "quickbooks", "profile_id": work, "keys": [REALM_ENV] }));
    w.clears().await;
    assert_eq!(clear.await.unwrap().unwrap()["output"]["cleared_keys"], json!([REALM_ENV]));
    assert!(w.kept(&work).is_none());
    assert_eq!(w.revoked_exactly(2).await, [rt(1), rt(2)]);
    w.nothing_noted().await;

    // Stopped as its machine is handed it.
    let (flow, done) = w.finishing(&work, REALM);
    let order = tokio::time::timeout(QUICK, w.studio.until("the studio's order", order_of)).await.expect("handed over");
    assert!(matches!(&order.op, IntegrationOp::ProfileSecretSet { .. }), "{:?}", order.op);
    w.member.done("integration.remote_mcp_oauth_cancel", json!({ "flow_id": flow }));
    w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::SecretsSaved { saved: vec![TOKEN_ENV.into(), REALM_ENV.into()] } })).await;
    w.clears().await;
    let refused = done.await.unwrap().unwrap_err().to_string();
    assert!(refused.contains("was stopped"), "{refused}");
    assert!(w.kept(&work).is_none());
    assert_eq!(w.revoked_exactly(3).await, [rt(1), rt(2), rt(3)]);
    w.nothing_noted().await;
}

/// Orphans: what a machine still holds of a sign-in that is no longer kept
/// (a hub stopped halfway through letting it go) is taken back on the next
/// tick, both variables; so is one noted by its token's variable alone, once
/// the hub hands the profile its sign-in again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_orphaned_sign_ins_variables_are_all_taken_back() {
    let mut w = World::open("oauth-broker-orphan").await;
    let work = w.work.clone();
    let key = token_key("quickbooks", Some(&work));
    w.sign_in(&work, REALM).await;
    w.hub.keys.drop_secret(&key).unwrap();
    let way = w.hub.way.clone();
    let tick = tokio::spawn(async move { pill_hub::integrations::oauth_pkce::refresh_all(&way).await });
    w.clears().await;
    tick.await.unwrap();
    w.nothing_noted().await;

    // The list as a hub that knew of one variable wrote it.
    w.sign_in(&work, REALM).await;
    let mut noted: Vec<Value> = serde_json::from_str(&w.noted().unwrap()).unwrap();
    noted.retain(|kept| kept["place"]["env"] == TOKEN_ENV);
    noted.iter_mut().for_each(|kept| drop(kept.as_object_mut().unwrap().remove("current")));
    assert_eq!(noted.len(), 1);
    w.hub.keys.put_secret("remote_mcp:@handed", &json!(noted).to_string(), T0).unwrap();
    w.clock.advance(HOUR);
    w.passes().await;
    assert!(w.noted().unwrap().contains(REALM_ENV), "noted with its token from then on");
    w.member.done("integration.profile_remove", json!({ "profile": work }));
    w.wipes("work").await;
    w.nothing_noted().await;
}

/// A level its owner lowers while the next sign-in's code is traded: the
/// sign-in before it, let go then, is revoked, and so is the new one, which
/// is not kept. Neither is left at Intuit with nothing of it here.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_level_lowered_while_a_code_is_traded_leaves_nothing_at_intuit() {
    let mut w = World::open("oauth-broker-trade-lowered").await;
    let books = w.profile_add("books", "standard");
    w.sign_in(&books, REALM).await;
    *w.intuit.during_trade.lock().unwrap() = Some(w.meanwhile("integration.profile_update", json!({ "profile": books, "capability_tier": "read_only" })));
    let (_, done) = w.finishing(&books, REALM);
    w.clears().await;
    let refused = tokio::time::timeout(QUICK, done).await.expect("refused, the studio handed nothing").unwrap().unwrap_err().to_string();
    assert!(refused.contains("level was lowered"), "{refused}");
    assert!(w.kept(&books).is_none());
    assert_eq!(w.revoked_exactly(2).await, [rt(1), rt(2)]);
    w.nothing_noted().await;
}

/// Two sign-ins of one profile to one company finished at once, one of them
/// lowering its level: the one refused revokes nothing, neither the sign-in
/// before them nor its own grant, whether it ends before the other is kept
/// or after. Revoking either could end the one kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_sign_ins_finished_at_once_never_revoke_the_company_kept() {
    let mut w = World::open("oauth-broker-two-at-once").await;
    let books = w.profile_add("books", "standard");
    for (round, refused_first) in [true, false].into_iter().enumerate() {
        if round > 0 {
            w.member.done("integration.profile_update", json!({ "profile": books, "capability_tier": "standard" }));
        }
        w.sign_in(&books, REALM).await;

        // At the level it has, held inside its trade.
        let (go, wait) = tokio::sync::oneshot::channel::<()>();
        *w.intuit.during_trade.lock().unwrap() = Some(Box::pin(async move { wait.await.unwrap() }));
        let (_, same) = w.finishing(&books, REALM);
        for _ in 0..400 {
            if w.intuit.during_trade.lock().unwrap().is_none() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(w.intuit.during_trade.lock().unwrap().is_none(), "being traded");

        // The one that lowers it: the level lowered, the sign-in before let
        // go, and its machine asked for that one.
        let started = w.member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "quickbooks", "profile_id": books, "tier": "read_only", "callback_origin": "https://hub.example.com" }))["output"].clone();
        let state = param(started["authorize_url"].as_str().unwrap(), "state").unwrap();
        let lower = w.later("integration.remote_mcp_oauth_finish", json!({ "flow_id": started["flow_id"], "returned_url": format!("{PASTE}?code=c&state={state}&realmId={REALM}") }));
        let order = tokio::time::timeout(QUICK, w.studio.until("the studio's order", order_of)).await.expect("asked for the one before");
        assert!(matches!(&order.op, IntegrationOp::ProfileSecretClear { .. }), "{:?}", order.op);
        let cleared = NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::SecretsCleared { cleared: vec![TOKEN_ENV.into(), REALM_ENV.into()] } });

        let refused = if refused_first {
            // Refused while nothing is kept: the other waits for the studio.
            go.send(()).unwrap();
            let refused = tokio::time::timeout(QUICK, same).await.expect("refused").unwrap().unwrap_err().to_string();
            assert!(w.kept(&books).is_none());
            w.studio.send(&cleared).await;
            assert_eq!(w.keeps().await.1, REALM);
            assert_eq!(lower.await.unwrap().unwrap()["output"]["state"], "done");
            refused
        } else {
            w.studio.send(&cleared).await;
            assert_eq!(w.keeps().await.1, REALM);
            assert_eq!(lower.await.unwrap().unwrap()["output"]["state"], "done");
            go.send(()).unwrap();
            tokio::time::timeout(QUICK, same).await.expect("refused").unwrap().unwrap_err().to_string()
        };
        assert!(refused.contains("level was lowered"), "{refused}");
        // Each round: the one before, the one refused, the one kept.
        assert_eq!(w.kept(&books).unwrap().refresh_token, Some(rt(round as u32 * 3 + 3)));
        assert!(w.revoked_exactly(0).await.is_empty(), "the company still signed in to, refused first: {refused_first}");
    }
}

/// The studio answers whatever it is asked, in whatever order, until `done`
/// ends: `set` to a token handed over.
async fn studio_answers<T>(studio: &mut StandIn, set: IntegrationResult, done: impl std::future::Future<Output = T>) -> T {
    let answered = async {
        loop {
            let order = studio.until("an order", order_of).await;
            let result = match &order.op {
                IntegrationOp::ProfileSecretSet { .. } => set.clone(),
                IntegrationOp::ProfileSecretClear { keys, .. } => IntegrationResult::SecretsCleared { cleared: keys.clone() },
                other => panic!("{other:?}"),
            };
            studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result })).await;
        }
    };
    tokio::select! {
        () = answered => unreachable!(),
        done = tokio::time::timeout(QUICK, done) => done.expect("done in time"),
    }
}

/// Called off, its level lowered, or both, while its machine is being given
/// it, which then says it did not keep it: let go here, taken back there and
/// revoked, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_in_called_off_as_its_machine_refuses_it_is_let_go_and_revoked() {
    for (stopped, lowered) in [(true, false), (false, true), (true, true)] {
        let mut w = World::open(&format!("oauth-broker-refused-{stopped}-{lowered}")).await;
        let books = w.profile_add("books", "standard");
        let (flow, done) = w.finishing(&books, REALM);
        let order = tokio::time::timeout(QUICK, w.studio.until("the token handed over", order_of)).await.unwrap();
        assert!(matches!(&order.op, IntegrationOp::ProfileSecretSet { .. }), "{:?}", order.op);
        if stopped {
            w.member.done("integration.remote_mcp_oauth_cancel", json!({ "flow_id": flow }));
        }
        let lowering = if lowered {
            let lowering = w.later("integration.profile_update", json!({ "profile": books, "capability_tier": "read_only" }));
            w.let_go(&books).await;
            Some(lowering)
        } else {
            None
        };
        let refuses = IntegrationResult::Refused { reason: "its disk is full".into() };
        w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: refuses.clone() })).await;
        let refused = studio_answers(&mut w.studio, refuses, async {
            if let Some(lowering) = lowering {
                lowering.await.unwrap().unwrap();
            }
            done.await.unwrap().unwrap_err().to_string()
        })
        .await;
        assert!(refused.contains(if stopped { "was stopped" } else { "level was lowered" }), "{refused}");
        assert!(w.kept(&books).is_none(), "never left kept, to be handed over later");
        assert_eq!(w.revoked_exactly(1).await, [rt(1)]);
        w.nothing_noted().await;
    }
}

/// A sign-in kept, and being handed to its machine, as another of the same
/// profile lowers its level: let go at once, it is left to the one that
/// lowers it, which revokes it where it was to another company, and never
/// where it was to the one just signed in to.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_in_let_go_by_another_that_lowers_the_level_is_revoked_by_it() {
    for (company, revoked) in [("222", vec![rt(1)]), (REALM, vec![])] {
        let mut w = World::open(&format!("oauth-broker-left-{company}")).await;
        let books = w.profile_add("books", "standard");
        let (_, broader) = w.finishing(&books, REALM);
        let order = tokio::time::timeout(QUICK, w.studio.until("the token handed over", order_of)).await.unwrap();
        assert!(matches!(&order.op, IntegrationOp::ProfileSecretSet { .. }), "{:?}", order.op);

        let started = w.member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "quickbooks", "profile_id": books, "tier": "read_only", "callback_origin": "https://hub.example.com" }))["output"].clone();
        let state = param(started["authorize_url"].as_str().unwrap(), "state").unwrap();
        let lower = w.later("integration.remote_mcp_oauth_finish", json!({ "flow_id": started["flow_id"], "returned_url": format!("{PASTE}?code=c&state={state}&realmId={company}") }));
        w.let_go(&books).await;

        let saved = IntegrationResult::SecretsSaved { saved: vec![TOKEN_ENV.into(), REALM_ENV.into()] };
        w.studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: saved.clone() })).await;
        let refused = studio_answers(&mut w.studio, saved, async {
            assert_eq!(lower.await.unwrap().unwrap()["output"]["state"], "done");
            broader.await.unwrap().unwrap_err().to_string()
        })
        .await;
        assert!(refused.contains("level was lowered"), "{refused}");
        assert_eq!(w.kept(&books).unwrap().refresh_token, Some(rt(2)), "the one that lowered it stands");
        assert_eq!(w.revoked_exactly(revoked.len()).await, revoked, "{company}");
    }
}

/// A sign-in being renewed as another of the same profile lowers its level:
/// the renewed one, found let go, is left to the one that lowers it, which
/// revokes it with the one before where they were to another company, and
/// neither where they were to the one just signed in to.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_in_renewed_as_another_lowers_the_level_is_revoked_by_it() {
    for (company, revoked) in [("222", vec![rt(1), rt(2)]), (REALM, vec![])] {
        let mut w = World::open(&format!("oauth-broker-renewed-{company}")).await;
        let books = w.profile_add("books", "standard");
        w.sign_in(&books, REALM).await;
        w.clock.advance(HOUR);
        let (go, wait) = tokio::sync::oneshot::channel::<()>();
        *w.intuit.during_refresh.lock().unwrap() = Some(Box::pin(async move { wait.await.unwrap() }));
        let renewing = w.later("integration.profile_test", json!({ "integration_id": "quickbooks", "profile_id": books }));
        for _ in 0..400 {
            if w.intuit.during_refresh.lock().unwrap().is_none() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(w.intuit.during_refresh.lock().unwrap().is_none(), "being renewed");

        // Its level lowered, the finish waits for the renewal's turn.
        let started = w.member.done("integration.remote_mcp_oauth_start", json!({ "integration_id": "quickbooks", "profile_id": books, "tier": "read_only", "callback_origin": "https://hub.example.com" }))["output"].clone();
        let state = param(started["authorize_url"].as_str().unwrap(), "state").unwrap();
        let lower = w.later("integration.remote_mcp_oauth_finish", json!({ "flow_id": started["flow_id"], "returned_url": format!("{PASTE}?code=c&state={state}&realmId={company}") }));
        w.let_go(&books).await;
        go.send(()).unwrap();

        let saved = IntegrationResult::SecretsSaved { saved: vec![TOKEN_ENV.into(), REALM_ENV.into()] };
        let said = studio_answers(&mut w.studio, saved, async {
            assert_eq!(lower.await.unwrap().unwrap()["output"]["state"], "done");
            renewing.await.unwrap().unwrap()["output"].clone()
        })
        .await;
        assert!(said["ok"] == false && said["error"].as_str().unwrap().contains("signed out meanwhile"), "{said}");
        assert_eq!(w.kept(&books).unwrap().refresh_token, Some(rt(3)), "the one that lowered it stands");
        assert_eq!(w.revoked_exactly(revoked.len()).await, revoked, "{company}");
    }
}

/// One update that changes a profile's level and its machine both: raised,
/// its sign-in is settled as any other moved; lowered, it is let go by its
/// level. Either way it is gone here, taken back from the machine it left,
/// revoked once, and the machine it goes to is asked nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_level_and_a_machine_changed_at_once_leave_neither_behind() {
    let mut w = World::open("oauth-broker-level-and-move").await;
    w.member.done("node.pair", json!({ "id": LAPTOP, "name": "laptop", "public_key": pill_hub::keys::digest(LAPTOP_KEY) }));
    for (n, (from, to, reason)) in [("read_only", "standard", "Moved to another machine, sign in again"), ("standard", "read_only", "Level lowered, sign in again")].into_iter().enumerate() {
        let books = w.profile_add(&format!("books-{n}"), from);
        w.sign_in(&books, REALM).await;
        let update = w.later("integration.profile_update", json!({ "profile": books, "capability_tier": to, "node": LAPTOP }));
        w.clears().await;
        tokio::time::timeout(QUICK, update).await.expect("the laptop, away, is not waited for").unwrap().unwrap();
        assert!(w.kept(&books).is_none(), "{to}: never follows it");
        let id = books.clone();
        let row = w.hub.record.read(move |store| store.find::<IntegrationProfileRow>(&id)).await.unwrap().unwrap();
        assert_eq!((row.capability_tier.as_str(), row.auth_state, row.auth_reason.as_deref()), (to, ProfileAuthState::Expired, Some(reason)));
        assert_eq!(w.revoked_exactly(n + 1).await.last(), Some(&rt(n as u32 + 1)), "{to}");
        w.nothing_noted().await;
    }
}
