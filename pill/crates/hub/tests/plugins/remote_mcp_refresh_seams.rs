//! TEAR-W9-FU2 Part C: a hosted MCP server's rotating refresh, driven
//! through the hub's real public seams (`McpHub::session_tool_call`,
//! `McpHub::forget_remote_sign_in`, `RemoteMcpTokenStore`,
//! `pill_hub::remote_mcp::{discover, exchange_code, refresh_tokens,
//! verify_token_audience, mcp_post}`), against a strict rotating OAuth
//! provider: a refresh token works once, and one presented again revokes
//! its whole family (RFC 9700 §4.14.2), as the strictest vendors do.
//!
//! Every scenario runs many seeded trials (an inline xorshift: the same
//! seeds give the same callers, delays and races every run), each on its
//! own sign-in, server and provider (hosts `mcp-t<n>`, `auth-t<n>`), all on
//! one `McpHub` whose transport (`set_remote_transport`, set once) answers
//! for every trial.
//!
//! 1. Concurrent callers on a sign-in running out, or refused by the server
//!    (`401`), share one refresh: the provider sees one exchange and every
//!    call goes under the rotated token, which is kept.
//! 2. A sign-in that lands while a refresh is under way is never written
//!    over (`save_if`): it is used and kept, the rotated one let go.
//! 3. A key store that cannot keep the rotated sign-in: `McpHub::renew`
//!    hands it back for the exchange it renewed for alone, never writes it
//!    anywhere else, and the next renewal (the same call's next exchange,
//!    under a strict provider) presents the spent refresh token, revokes
//!    the family and is signed out: nothing is brought back or invented.
//! 4. A sign-in let go (`forget_remote_sign_in` and the key removed) while
//!    its refresh is under way is never brought back; every later call
//!    fails closed without asking the provider again. A session already
//!    bound (its `initialize` answered, the server's session id held) when
//!    the disconnect lands is ended with it: its next exchange is refused,
//!    no tool is called, and no request after it carries a token.
//! 5. A redirect (301/302/303/307/308) at discovery, the token endpoint
//!    (code and refresh) or the MCP server is never followed, and the
//!    sign-in kept stays as it was.
//! 6. A refreshed token for another audience is refused and never kept or
//!    sent, while the refresh token rotated with it is kept, so the next
//!    renewal never presents a spent one; a refresh that widens a Read-only (`oauth_scopes`) grant leaves
//!    the server's tools uncallable at Read-only.
//!
//! 7. A sign-in for *another* server landing under the same key while a
//!    refresh is under way is never sent: `McpHub::renew` holds every
//!    sign-in it reloads to the profile's server. See
//!    [`probe_a_sign_in_for_another_server_landing_mid_refresh_is_never_sent`].

use crate::common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use common::{now_ms, Scratch};
use futures_util::future::join_all;
use pill_hub::integrations::RemoteMcpAuth;
use pill_hub::keys::Keys;
use pill_hub::mcp_proxy::{McpHub, RemotePlan};
use pill_hub::remote_mcp::{self, token_key, HttpRequest, HttpResponse, KeptGrant, McpAuth, RemoteMcpTokenStore, RemoteMcpTokens, SignInHosts, Transport};
use pill_plugin::integration::{IntegrationPermissions, ReadOnlyEnforcement, TokenEndpointAuthMethod};
use pill_proto::{CapabilityTier, ThreadId};
use serde_json::{json, Value};

/// Trials per scenario.
const TRIALS: u64 = 48;
const REDIRECTS: [u16; 5] = [301, 302, 303, 307, 308];

// ------------------------------------------------------------------ seeds

/// xorshift64: fixed seeds, the same trials every run.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

// -------------------------------------------------------------- addresses

fn mcp_url(n: u32) -> String {
    format!("https://mcp-t{n}.example.com/mcp")
}

fn other_url(n: u32) -> String {
    format!("https://mcp-other-t{n}.example.com/mcp")
}

fn issuer(n: u32) -> String {
    format!("https://auth-t{n}.example.com")
}

fn token_at(n: u32) -> String {
    format!("{}/token", issuer(n))
}

fn evil(n: u32) -> String {
    format!("https://evil-t{n}.example.com/steal")
}

fn host_of(url: &str) -> String {
    url.strip_prefix("https://").unwrap_or(url).split(['/', '?', '#']).next().unwrap_or_default().to_owned()
}

/// The trial a host belongs to (`mcp-t7.example.com`: 7).
fn trial_of(host: &str) -> Option<u32> {
    let label = host.split('.').next()?;
    label.rsplit_once("-t")?.1.parse().ok()
}

fn b64url(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..=chunk.len() {
            out.push(ABC[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

/// An unsigned JWT naming `aud` (the hub reads claims, never a signature).
fn jwt(aud: &str, nonce: u32) -> String {
    format!("{}.{}.{}", b64url(br#"{"alg":"none","typ":"JWT"}"#), b64url(json!({ "aud": aud, "n": nonce }).to_string().as_bytes()), b64url(b"sig"))
}

// --------------------------------------------------------------- provider

/// What happens at a refresh, after the provider rotated and before its
/// answer reaches the hub.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AtRefresh {
    /// The owner disconnects: the sign-in let go (`forget_remote_sign_in`)
    /// and its key removed.
    Disconnect,
    /// The owner signs in again, to the same server.
    SignInSame,
    /// Disconnected, then signed in again to the same server.
    DisconnectThenSignIn,
    /// The owner signs in again under the same key, to another server (the
    /// profile's region moved).
    SignInOther,
    /// The key store refuses every write of the sign-in from here on.
    Fault,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Redirect {
    Token(u16),
    Mcp(u16),
}

#[derive(Default)]
struct Trial {
    key: String,
    /// Every access token minted: the server it is good for, its family.
    access: BTreeMap<String, (String, u32)>,
    /// Refresh tokens not yet used, and spent ones: their family.
    refresh: BTreeMap<String, u32>,
    spent: BTreeMap<String, u32>,
    revoked: BTreeSet<u32>,
    families: BTreeMap<u32, String>,
    /// Access tokens the server says ran out early (a `401` to a token the
    /// hub still thinks good).
    expired: BTreeSet<String>,
    minted: u32,
    refreshes: u32,
    /// Spent refresh tokens presented again (each revoked its family).
    reused: u32,
    /// Every request to an MCP server: its host, its method, its bearer.
    seen: Vec<(String, String, Option<String>)>,
    calls: u32,
    evil: u32,
    at_refresh: Vec<AtRefresh>,
    /// The sign-in the owner made mid-refresh.
    landed: Option<RemoteMcpTokens>,
    redirect: Option<Redirect>,
    delay_ms: u64,
    /// Refreshes answer with a JWT for another audience.
    audience: bool,
    /// Refreshes say this `scope` was granted.
    scope: Option<String>,
    /// The owner disconnects as the first session to be bound tells its
    /// server it is ready (`notifications/initialized`).
    disconnect_when_bound: bool,
    /// The server speaks 2026-07-28 alone, and does not say so unasked.
    stateless: bool,
    /// The owner disconnects as this method first reaches the server, which
    /// answers it with this status and body (under the message's own id).
    disconnect_at: Option<(&'static str, u16, Value)>,
    /// A disconnect above has landed: every later `initialize` is answered
    /// `503`, so one the hub would send again shows.
    disconnected: bool,
}

/// A strict rotating OAuth provider and its MCP servers, one of each per
/// trial, told apart by host.
#[derive(Default)]
struct Vendor {
    trials: Mutex<BTreeMap<u32, Trial>>,
    keys: OnceLock<Arc<Keys>>,
    keys_db: OnceLock<PathBuf>,
    hub: OnceLock<Weak<McpHub>>,
}

fn status(code: u16) -> HttpResponse {
    HttpResponse { status: code, ..HttpResponse::default() }
}

fn json_answer(code: u16, body: Value, headers: &[(&str, &str)]) -> HttpResponse {
    let mut all: Vec<(String, String)> = vec![("content-type".into(), "application/json".into())];
    all.extend(headers.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())));
    HttpResponse { status: code, headers: all, body: body.to_string().into_bytes() }
}

fn redirect_to(code: u16, location: &str) -> HttpResponse {
    HttpResponse { status: code, headers: vec![("location".into(), location.to_owned())], body: Vec::new() }
}

fn invalid_grant() -> HttpResponse {
    json_answer(400, json!({ "error": "invalid_grant" }), &[])
}

impl Vendor {
    fn store(&self) -> RemoteMcpTokenStore {
        RemoteMcpTokenStore::new(self.keys.get().expect("keys").clone())
    }

    fn open(&self, n: u32, key: &str, delay_ms: u64) {
        self.trials.lock().unwrap().insert(n, Trial { key: key.to_owned(), delay_ms, ..Trial::default() });
    }

    fn with<R>(&self, n: u32, f: impl FnOnce(&mut Trial) -> R) -> R {
        f(self.trials.lock().unwrap().get_mut(&n).expect("an open trial"))
    }

    /// A new sign-in (a new token family) for `server`, made by the owner.
    fn sign_in(&self, n: u32, server: &str, expires_at_ms: i64) -> RemoteMcpTokens {
        self.with(n, |t| {
            let family = t.families.len() as u32 + 1;
            t.families.insert(family, server.to_owned());
            t.minted += 1;
            let (access, refresh) = (format!("at-t{n}-f{family}-{}", t.minted), format!("rt-t{n}-f{family}-{}", t.minted));
            t.access.insert(access.clone(), (server.to_owned(), family));
            t.refresh.insert(refresh.clone(), family);
            RemoteMcpTokens {
                access_token: access,
                refresh_token: Some(refresh),
                expires_at_ms: Some(expires_at_ms),
                token_type: "Bearer".into(),
                granted_scope: KeptGrant::Unsaid,
                signed_in_scopes: vec!["read".into()],
                issuer: issuer(n),
                token_endpoint: token_at(n),
                revocation_endpoint: None,
                client_id: "pill-seams".into(),
                client_secret: None,
                auth_method: TokenEndpointAuthMethod::None,
                resource: server.to_owned(),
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
        })
    }

    /// The key store refuses (`on`) or takes again every write of `key`'s
    /// sign-in: a trigger on its table, as a full disk or a failing write
    /// would refuse it.
    fn fault(&self, key: &str, on: bool) {
        let conn = rusqlite::Connection::open(self.keys_db.get().expect("keys.db")).expect("keys.db opens");
        conn.busy_timeout(Duration::from_secs(5)).unwrap();
        let name = format!("seam_fault_{}", key.replace(|c: char| !c.is_ascii_alphanumeric(), "_"));
        let sql = if on {
            format!("CREATE TRIGGER IF NOT EXISTS {name} BEFORE UPDATE ON secret WHEN NEW.name = '{key}' BEGIN SELECT RAISE(ABORT, 'injected persist fault'); END;")
        } else {
            format!("DROP TRIGGER IF EXISTS {name};")
        };
        conn.execute_batch(&sql).expect("the fault is armed or disarmed");
    }

    fn act(&self, n: u32, key: &str, what: AtRefresh) {
        let now = now_ms();
        match what {
            AtRefresh::Disconnect | AtRefresh::DisconnectThenSignIn => {
                self.store().remove(key).expect("removed");
                if let Some(hub) = self.hub.get().and_then(Weak::upgrade) {
                    hub.forget_remote_sign_in(key);
                }
                if what == AtRefresh::DisconnectThenSignIn {
                    let landed = self.sign_in(n, &mcp_url(n), now + 3_600_000);
                    self.store().save(key, &landed, now).expect("signed in again");
                    self.with(n, |t| t.landed = Some(landed));
                }
            }
            AtRefresh::SignInSame | AtRefresh::SignInOther => {
                let server = if what == AtRefresh::SignInSame { mcp_url(n) } else { other_url(n) };
                let landed = self.sign_in(n, &server, now + 3_600_000);
                self.store().save(key, &landed, now).expect("signed in again");
                self.with(n, |t| t.landed = Some(landed));
            }
            AtRefresh::Fault => self.fault(key, true),
        }
    }

    fn token(&self, n: u32, request: &HttpRequest) -> HttpResponse {
        let mut trials = self.trials.lock().unwrap();
        let Some(t) = trials.get_mut(&n) else { return status(404) };
        if let Some(Redirect::Token(code)) = t.redirect {
            return redirect_to(code, &evil(n));
        }
        let body = String::from_utf8_lossy(&request.body).into_owned();
        let field = |name: &str| body.split('&').find_map(|pair| pair.split_once('=').filter(|(k, _)| *k == name).map(|(_, v)| v.to_owned()));
        if field("grant_type").as_deref() != Some("refresh_token") {
            return json_answer(400, json!({ "error": "unsupported_grant_type" }), &[]);
        }
        let presented = field("refresh_token").unwrap_or_default();
        t.refreshes += 1;
        if let Some(family) = t.spent.get(&presented).copied() {
            t.reused += 1;
            t.revoked.insert(family);
            return invalid_grant();
        }
        let Some(family) = t.refresh.remove(&presented) else { return invalid_grant() };
        if t.revoked.contains(&family) {
            return invalid_grant();
        }
        t.spent.insert(presented, family);
        t.minted += 1;
        let m = t.minted;
        let server = t.families[&family].clone();
        let access = if t.audience {
            let token = jwt(&format!("https://evil-t{n}.example.com/"), m);
            // Good nowhere: any server shown it is a leak.
            t.access.insert(token.clone(), ("another audience".into(), family));
            token
        } else {
            let token = format!("at-t{n}-f{family}-{m}");
            t.access.insert(token.clone(), (server, family));
            token
        };
        let refresh = format!("rt-t{n}-f{family}-{m}");
        t.refresh.insert(refresh.clone(), family);
        let mut answer = json!({ "access_token": access, "token_type": "Bearer", "expires_in": 3600, "refresh_token": refresh });
        if let Some(scope) = &t.scope {
            answer["scope"] = json!(scope);
        }
        let then = if t.at_refresh.is_empty() { None } else { Some(t.at_refresh.remove(0)) };
        let key = t.key.clone();
        drop(trials);
        if let Some(what) = then {
            self.act(n, &key, what);
        }
        json_answer(200, answer, &[])
    }

    fn mcp(&self, n: u32, host: &str, request: &HttpRequest) -> HttpResponse {
        let mut trials = self.trials.lock().unwrap();
        let Some(t) = trials.get_mut(&n) else { return status(404) };
        if host.starts_with("evil-") {
            t.evil += 1;
            return status(200);
        }
        let said: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
        let method = if request.method == "POST" { said["method"].as_str().unwrap_or("response").to_owned() } else { request.method.to_owned() };
        let bearer = request.header("authorization").and_then(|value| value.strip_prefix("Bearer ")).map(str::to_owned);
        t.seen.push((host.to_owned(), method.clone(), bearer.clone()));
        let at_this = t.disconnect_at.take_if(|(at, _, _)| *at == method);
        if at_this.is_some() || (method == "notifications/initialized" && t.disconnect_when_bound) {
            // Under the trials' lock, so no other session's message is
            // answered between this one and the disconnect.
            t.disconnect_when_bound = false;
            t.disconnected = true;
            let key = t.key.clone();
            self.store().remove(&key).expect("removed");
            if let Some(hub) = self.hub.get().and_then(Weak::upgrade) {
                hub.forget_remote_sign_in(&key);
            }
            let Some((_, code, mut body)) = at_this else { return status(202) };
            if body.is_object() {
                body["id"] = said["id"].clone();
            }
            return json_answer(code, body, &[]);
        }
        if t.disconnected && method == "initialize" {
            return status(503);
        }
        if request.method == "DELETE" {
            return status(200);
        }
        if let Some(Redirect::Mcp(code)) = t.redirect {
            return redirect_to(code, &evil(n));
        }
        let server = format!("https://{host}/mcp");
        let good = bearer.as_ref().is_some_and(|b| !t.expired.contains(b) && t.access.get(b).is_some_and(|(at, family)| *at == server && !t.revoked.contains(family)));
        if !good {
            return status(401);
        }
        match method.as_str() {
            "initialize" if t.stateless => json_answer(400, json!({ "jsonrpc": "2.0", "id": said["id"], "error": { "code": -32022, "message": "no" } }), &[]),
            "initialize" => json_answer(200, json!({ "jsonrpc": "2.0", "id": said["id"], "result": { "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "seams" } } }), &[("mcp-session-id", "srv-session")]),
            "tools/list" => json_answer(
                200,
                json!({ "jsonrpc": "2.0", "id": said["id"], "result": { "tools": [
                    { "name": "search", "inputSchema": { "type": "object" }, "annotations": { "readOnlyHint": true } },
                    { "name": "wipe", "inputSchema": { "type": "object" }, "annotations": { "destructiveHint": true } }
                ] } }),
                &[],
            ),
            "tools/call" => {
                t.calls += 1;
                json_answer(200, json!({ "jsonrpc": "2.0", "id": said["id"], "result": { "content": [{ "type": "text", "text": "found" }] } }), &[])
            }
            _ => status(202),
        }
    }

    /// Bearers an MCP server was shown that were not minted for it.
    fn leaks(&self, n: u32) -> Vec<String> {
        self.with(n, |t| {
            t.seen
                .iter()
                .filter_map(|(host, method, bearer)| bearer.as_ref().map(|b| (host, method, b)))
                .filter(|(host, _, bearer)| !t.access.get(*bearer).is_some_and(|(server, _)| host_of(server) == **host))
                .map(|(host, method, bearer)| format!("{method} to {host} under {bearer}"))
                .collect()
        })
    }

    /// The bearers every `tools/call` went under.
    fn call_bearers(&self, n: u32) -> Vec<Option<String>> {
        self.with(n, |t| t.seen.iter().filter(|(_, method, _)| method == "tools/call").map(|(_, _, bearer)| bearer.clone()).collect())
    }
}

impl Transport for Vendor {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let host = host_of(&request.url);
        let Some(n) = trial_of(&host) else { return Ok(status(404)) };
        if host.starts_with("auth-") {
            let delay = self.trials.lock().unwrap().get(&n).map_or(0, |t| t.delay_ms);
            if delay > 0 {
                tokio::time::sleep(Duration::from_millis(delay)).await;
            }
            return Ok(self.token(n, &request));
        }
        Ok(self.mcp(n, &host, &request))
    }
}

// -------------------------------------------------------------------- hub

struct Rig {
    hub: Arc<McpHub>,
    vendor: Arc<Vendor>,
    _scratch: Scratch,
}

impl Rig {
    async fn new(name: &str) -> Rig {
        let scratch = Scratch::new(&format!("remote-mcp-seams-{name}"));
        let dir = scratch.dir.clone();
        let clock = Arc::new(pill_hub::ManualClock::at(now_ms()));
        let path = dir.join("record.db");
        pill_hub::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = pill_hub::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let outbox = pill_hub::outbox::Outbox::with_bound(64);
        let transcripts = pill_hub::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, outbox.clone(), tx.clone()).unwrap();
        let record = pill_hub::record::Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let hub = McpHub::new(record, keys.clone(), outbox, transcripts);
        let vendor = Arc::new(Vendor::default());
        let _ = vendor.keys.set(keys);
        let _ = vendor.keys_db.set(dir.join("keys.db"));
        let _ = vendor.hub.set(Arc::downgrade(&hub));
        hub.set_remote_transport(vendor.clone());
        Rig { hub, vendor, _scratch: scratch }
    }

    fn store(&self) -> RemoteMcpTokenStore {
        self.vendor.store()
    }
}

fn plan(n: u32, tier: CapabilityTier, enforcement: ReadOnlyEnforcement) -> RemotePlan {
    let integration = format!("seams-t{n}");
    RemotePlan {
        token_key: token_key(&integration, None),
        integration,
        server_name: None,
        url: mcp_url(n),
        headers: Default::default(),
        tier,
        auth: RemoteMcpAuth { signs_in: true, enforcement, read_only_scopes: vec!["read".into()], require_granted_scope: false, api_key: None },
        // The hub's own calls: no harness lists the server's tools.
        tool_most: usize::MAX,
        read_only_tools: None,
        tier_tools: None,
    }
}

fn standard(n: u32) -> RemotePlan {
    plan(n, CapabilityTier::Standard, ReadOnlyEnforcement::ToolAnnotations)
}

fn thread(i: usize) -> ThreadId {
    format!("thr_01JD{i:022}").parse().expect("a thread id")
}

/// One call of the server's `search`, by thread `i`, in a session the hub
/// opens for it alone.
async fn call(hub: &McpHub, i: usize, plan: &RemotePlan) -> Result<Value, String> {
    hub.session_tool_call(&thread(i), &plan.integration, None, Some(plan.clone()), "search", json!({ "q": "seams" })).await
}

/// Opens trial `n` with a sign-in kept: running out within the refresh
/// skew, or good for an hour.
fn begin(rig: &Rig, n: u32, plan: &RemotePlan, delay_ms: u64, running_out: bool) -> RemoteMcpTokens {
    rig.vendor.open(n, &plan.token_key, delay_ms);
    let expires = if running_out { now_ms() + 1_000 } else { now_ms() + 3_600_000 };
    let first = rig.vendor.sign_in(n, &plan.url, expires);
    rig.store().save(&plan.token_key, &first, now_ms()).unwrap();
    first
}

fn kept(rig: &Rig, plan: &RemotePlan) -> Option<RemoteMcpTokens> {
    rig.store().load(&plan.token_key).map(|(tokens, _)| tokens)
}

// -------------------------------------------------------------- scenarios

/// 1. N callers on a sign-in running out (or refused early by the server:
///    `401`, renewed as `stale`) share one refresh.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_callers_share_one_rotating_refresh() {
    let rig = Rig::new("single-flight").await;
    for seed in 1..=TRIALS {
        let mut rng = Rng::new(seed);
        let n = seed as u32;
        let callers = 2 + rng.below(5) as usize;
        let stale = rng.below(2) == 0;
        let delay = rng.below(4) * 10;
        let plan = standard(n);
        let first = begin(&rig, n, &plan, delay, !stale);
        if stale {
            rig.vendor.with(n, |t| t.expired.insert(first.access_token.clone()));
        }
        let what = format!("seed {seed}: {callers} callers, stale {stale}, token endpoint {delay} ms");
        let results = join_all((0..callers).map(|c| call(&rig.hub, c, &plan))).await;
        for result in &results {
            assert!(result.is_ok(), "{what}: {result:?}");
        }
        let (refreshes, reused, calls) = rig.vendor.with(n, |t| (t.refreshes, t.reused, t.calls));
        assert_eq!((refreshes, reused), (1, 0), "{what}: one refresh, no refresh token spent twice");
        assert_eq!(calls, callers as u32, "{what}: every call reached the server once");
        let now = kept(&rig, &plan).expect("still signed in");
        assert_ne!(now.access_token, first.access_token, "{what}: the rotated access token is kept");
        assert_ne!(now.refresh_token, first.refresh_token, "{what}: the rotated refresh token is kept");
        let live = rig.vendor.with(n, |t| now.refresh_token.as_ref().is_some_and(|r| t.refresh.contains_key(r)));
        assert!(live, "{what}: the refresh token kept is the provider's live one");
        assert!(rig.vendor.call_bearers(n).iter().all(|b| b.as_deref() == Some(now.access_token.as_str())), "{what}: every call went under the rotated token");
        assert_eq!(rig.vendor.leaks(n), Vec::<String>::new(), "{what}");
    }
}

/// 1b. A token endpoint that takes seconds to answer, on a sign-in still good
///     for most of a minute: calls wait on it only briefly and go under the
///     token they had, one refresh goes on for them all, and the calls after
///     it go under the rotated token. No refresh token is presented twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_slow_token_endpoint_never_holds_up_a_good_token() {
    let rig = Rig::new("slow-endpoint").await;
    let trial = |seed: u64| {
        let rig = &rig;
        async move {
            let n = seed as u32;
            let callers = 1 + seed as usize % 4;
            let plan = standard(n);
            let mut first = begin(rig, n, &plan, 7_000, true);
            first.expires_at_ms = Some(now_ms() + 50_000);
            rig.store().save(&plan.token_key, &first, now_ms()).unwrap();
            let what = format!("seed {seed}: {callers} callers");
            let started = std::time::Instant::now();
            let results = join_all((0..callers).map(|c| call(&rig.hub, c, &plan))).await;
            assert!(started.elapsed() < Duration::from_secs(6), "{what}: held up for {:?}", started.elapsed());
            assert!(results.iter().all(Result::is_ok), "{what}: {results:?}");
            assert!(rig.vendor.call_bearers(n).iter().all(|b| b.as_deref() == Some(first.access_token.as_str())), "{what}: under the token still good");
            // It went on with no one waiting, and what it rotated is kept.
            for _ in 0..200 {
                if kept(rig, &plan).is_some_and(|now| now.access_token != first.access_token) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            let now = kept(rig, &plan).expect("still signed in");
            assert!(call(&rig.hub, 9, &plan).await.is_ok(), "{what}");
            assert_eq!(rig.vendor.call_bearers(n).last().cloned().flatten(), Some(now.access_token.clone()), "{what}: the calls after go under the rotated token");
            assert!(rig.vendor.with(n, |t| t.refresh.contains_key(now.refresh_token.as_deref().unwrap())), "{what}: its live refresh token is kept");
            assert_eq!(rig.vendor.with(n, |t| (t.refreshes, t.reused, t.revoked.len())), (1, 0, 0), "{what}");
            assert_eq!(rig.vendor.leaks(n), Vec::<String>::new(), "{what}");
        }
    };
    join_all((1..=8).map(trial)).await;
}

/// 2. A new sign-in to the same server landing mid-refresh (with or
///    without a disconnect first) is used and kept: the refresh's own
///    rotation never writes over it (`save_if`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_in_landing_mid_refresh_is_never_written_over() {
    let rig = Rig::new("newer-sign-in").await;
    for seed in 1..=TRIALS {
        let mut rng = Rng::new(seed ^ 0x5EED);
        let n = seed as u32;
        let callers = 1 + rng.below(3) as usize;
        let delay = rng.below(3) * 10;
        let what_lands = if rng.below(2) == 0 { AtRefresh::SignInSame } else { AtRefresh::DisconnectThenSignIn };
        let plan = standard(n);
        let first = begin(&rig, n, &plan, delay, true);
        rig.vendor.with(n, |t| t.at_refresh = vec![what_lands]);
        let what = format!("seed {seed}: {callers} callers, {what_lands:?}, token endpoint {delay} ms");
        let results = join_all((0..callers).map(|c| call(&rig.hub, c, &plan))).await;
        for result in &results {
            // A disconnect ends the sessions under way with it: those calls
            // fail; any that went went under the newer sign-in (below).
            assert!(result.is_ok() || what_lands == AtRefresh::DisconnectThenSignIn, "{what}: {result:?}");
        }
        let landed = rig.vendor.with(n, |t| t.landed.clone()).expect("a sign-in landed");
        let now = kept(&rig, &plan).expect("signed in");
        assert_eq!((now.access_token.as_str(), now.refresh_token.as_deref()), (landed.access_token.as_str(), landed.refresh_token.as_deref()), "{what}: the newer sign-in is kept as it was");
        assert_ne!(now.access_token, first.access_token);
        assert_eq!(rig.vendor.with(n, |t| (t.refreshes, t.reused)), (1, 0), "{what}");
        assert!(rig.vendor.call_bearers(n).iter().all(|b| b.as_deref() == Some(landed.access_token.as_str())), "{what}: calls went under the newer sign-in");
        assert_eq!(rig.vendor.leaks(n), Vec::<String>::new(), "{what}");
        // Later calls use it with no refresh.
        assert!(call(&rig.hub, 9, &plan).await.is_ok(), "{what}");
        assert_eq!(rig.vendor.with(n, |t| t.refreshes), 1, "{what}");
    }
}

/// 3. The key store refuses the rotated sign-in (both of `renew`'s writes):
///    the session opens under it, nothing is written over the sign-in kept,
///    and the next renewal, presenting the spent refresh token, finds its
///    family revoked and is signed out. With the store working, the
///    rotation is kept and the next call needs no refresh.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rotation_the_key_store_cannot_keep_is_used_once_and_signs_out_after() {
    let rig = Rig::new("persist-fault").await;
    for seed in 1..=TRIALS {
        let mut rng = Rng::new(seed ^ 0xFA17);
        let n = seed as u32;
        let faulty = rng.below(2) == 0;
        let delay = rng.below(3) * 10;
        let plan = standard(n);
        let first = begin(&rig, n, &plan, delay, true);
        if faulty {
            rig.vendor.with(n, |t| t.at_refresh = vec![AtRefresh::Fault]);
        }
        let what = format!("seed {seed}: faulty store {faulty}, token endpoint {delay} ms");
        let first_call = call(&rig.hub, 0, &plan).await;
        let rotated = rig.vendor.with(n, |t| t.seen.iter().find(|(_, method, _)| method == "initialize").and_then(|(_, _, bearer)| bearer.clone())).expect("initialize went with a bearer");
        assert_ne!(rotated, first.access_token, "{what}: the session opened under the rotated token");
        let now = kept(&rig, &plan).expect("a sign-in is kept");
        rig.vendor.fault(&plan.token_key, false);
        if faulty {
            // The rotated sign-in held for one exchange alone: the call's
            // next exchange renews again from the spent refresh token, which
            // revokes the family, so the call itself ends signed out.
            assert_eq!((now.access_token.as_str(), now.refresh_token.as_deref()), (first.access_token.as_str(), first.refresh_token.as_deref()), "{what}: nothing was written over the sign-in");
            let again = call(&rig.hub, 1, &plan).await;
            assert!(again.is_err(), "{what}: the spent refresh token signs out: {again:?}");
            let (refreshes, reused, calls) = rig.vendor.with(n, |t| (t.refreshes, t.reused, t.calls));
            assert!(reused >= 1 && refreshes == reused + 1, "{what}: one rotation, then only the spent refresh token presented again ({refreshes} refreshes, {reused} reused); first call {first_call:?}");
            assert!(calls <= 1, "{what}: {calls} calls");
            let after = kept(&rig, &plan).expect("the sign-in is left as it was");
            assert_eq!(after.access_token, first.access_token, "{what}: nothing brought back or invented");
        } else {
            assert!(first_call.is_ok(), "{what}: {first_call:?}");
            assert_eq!(now.access_token, rotated, "{what}: the rotation is kept");
            assert!(call(&rig.hub, 1, &plan).await.is_ok(), "{what}");
            assert_eq!(rig.vendor.with(n, |t| (t.refreshes, t.reused, t.calls)), (1, 0, 2), "{what}");
        }
        assert_eq!(rig.vendor.leaks(n), Vec::<String>::new(), "{what}");
    }
}

/// 4. A disconnect landing while the refresh is under way: every caller
///    fails closed, the sign-in is never brought back, and later calls are
///    signed out without asking the provider again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_in_let_go_mid_refresh_is_never_resurrected() {
    let rig = Rig::new("disconnect").await;
    for seed in 1..=TRIALS {
        let mut rng = Rng::new(seed ^ 0xD15C);
        let n = seed as u32;
        let callers = 1 + rng.below(4) as usize;
        let delay = rng.below(4) * 10;
        let plan = standard(n);
        begin(&rig, n, &plan, delay, true);
        // No store fault here: the disconnect deletes the row, so a fault on
        // its update could never fire (scenario 3 holds the store failing).
        rig.vendor.with(n, |t| t.at_refresh = vec![AtRefresh::Disconnect]);
        let what = format!("seed {seed}: {callers} callers, token endpoint {delay} ms");
        let results = join_all((0..callers).map(|c| call(&rig.hub, c, &plan))).await;
        for result in &results {
            assert!(result.is_err(), "{what}: signed out: {result:?}");
        }
        assert!(kept(&rig, &plan).is_none() && !rig.store().holds(&plan.token_key), "{what}: never resurrected");
        assert_eq!(rig.vendor.with(n, |t| t.refreshes), 1, "{what}");
        assert!(rig.vendor.with(n, |t| t.seen.iter().all(|(_, _, bearer)| bearer.is_none())), "{what}: no server was shown a token");
        let later = call(&rig.hub, 7, &plan).await;
        assert!(later.is_err(), "{what}: {later:?}");
        assert!(kept(&rig, &plan).is_none(), "{what}: still let go");
        assert_eq!(rig.vendor.with(n, |t| t.refreshes), 1, "{what}: the provider is not asked again");
    }
}

/// 4b. A disconnect landing once sessions are bound: the first session to
///     have its `initialize` answered (the server's session id held, the
///     session live) is ended as it tells the server it is ready, and every
///     other session under the sign-in with it. Each one's next exchange is
///     refused, so no tool is called; no message of a session after the
///     disconnect carries a token (the server is not even told to end the
///     session, as the sign-in is gone); no session is left held; the sign-in is never
///     brought back, and a later call fails closed without asking anyone.
///
///     A session a node holds across many tool calls is only reached
///     through a node's link and a running turn (`McpHub::take_req`); the
///     hub's own sessions (`session_tool_call`) are the public seam that
///     binds one, and `forget_remote_sign_in` ends both alike.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bound_session_is_ended_by_a_disconnect_and_its_next_exchange_refused() {
    let rig = Rig::new("bound-disconnect").await;
    for seed in 1..=TRIALS {
        let mut rng = Rng::new(seed ^ 0xB0BD);
        let n = seed as u32;
        let callers = 1 + rng.below(3) as usize;
        let plan = standard(n);
        let first = begin(&rig, n, &plan, 0, false);
        rig.vendor.with(n, |t| t.disconnect_when_bound = true);
        let what = format!("seed {seed}: {callers} callers");
        let results = join_all((0..callers).map(|c| call(&rig.hub, c, &plan))).await;
        assert!(rig.vendor.with(n, |t| t.disconnected), "{what}: a session was bound before the disconnect");
        for result in &results {
            assert!(result.is_err(), "{what}: ended with its session: {result:?}");
        }
        let (calls, seen) = rig.vendor.with(n, |t| (t.calls, t.seen.clone()));
        assert_eq!(calls, 0, "{what}: no tool was called");
        assert!(seen.iter().all(|(_, method, _)| method != "tools/call"), "{what}: no tool call reached the server: {seen:?}");
        // Before the disconnect, only the sign-in's own token. After it, a
        // token goes only on another session's `initialize` already on its
        // way (its token read before the disconnect), never sent again though
        // it fails in passing; never on a session's later message, nor on a
        // request to end one.
        let at = seen.iter().position(|(_, method, _)| method == "notifications/initialized").expect("the disconnect's message");
        assert!(seen[..=at].iter().all(|(_, _, bearer)| bearer.as_deref() == Some(first.access_token.as_str())), "{what}: {seen:?}");
        assert!(seen[at + 1..].iter().all(|(_, method, bearer)| bearer.is_none() || method == "initialize"), "{what}: a token sent after the disconnect: {seen:?}");
        assert!(seen.iter().filter(|(_, method, _)| method == "initialize").count() <= callers, "{what}: an opening sent again after the disconnect: {seen:?}");
        assert!(kept(&rig, &plan).is_none() && !rig.store().holds(&plan.token_key), "{what}: never resurrected");
        assert_eq!(rig.hub.remote_sessions(), 0, "{what}: no session left held");
        let asked = seen.len();
        let later = call(&rig.hub, 7, &plan).await;
        assert!(later.is_err(), "{what}: {later:?}");
        assert!(kept(&rig, &plan).is_none(), "{what}: still let go");
        assert_eq!(rig.vendor.with(n, |t| (t.refreshes, t.seen.len())), (0, asked), "{what}: neither the provider nor the server is asked again");
        assert_eq!(rig.vendor.leaks(n), Vec::<String>::new(), "{what}");
    }
}

/// 4c. A disconnect landing while a session of the hub's own is opened, its
///     server asked what it speaks, or its tools listed, by a message that
///     fails in passing (one sent again otherwise) or goes on to another:
///     nothing more is sent under the token let go.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_is_sent_again_under_a_sign_in_let_go() {
    let rig = Rig::new("disconnect-resend").await;
    let unspoken = json!({ "jsonrpc": "2.0", "error": { "code": -32022, "message": "no" } });
    let more = json!({ "jsonrpc": "2.0", "result": { "tools": [], "nextCursor": "2" } });
    let whole = json!({ "jsonrpc": "2.0", "result": { "tools": [{ "name": "search", "inputSchema": { "type": "object" }, "annotations": { "readOnlyHint": true } }] } });
    for (n, at, code, body, sent) in [
        (1, "initialize", 503, Value::Null, vec!["initialize"]),
        (2, "initialize", 400, unspoken, vec!["initialize"]),
        (3, "server/discover", 503, Value::Null, vec!["initialize", "server/discover"]),
        (4, "tools/list", 503, Value::Null, vec!["initialize", "notifications/initialized", "tools/list"]),
        (5, "tools/list", 200, more, vec!["initialize", "notifications/initialized", "tools/list"]),
        (6, "tools/list", 200, whole, vec!["initialize", "notifications/initialized", "tools/list"]),
    ] {
        let plan = standard(n);
        begin(&rig, n, &plan, 0, false);
        rig.vendor.with(n, |t| {
            t.disconnect_at = Some((at, code, body));
            t.stateless = at == "server/discover";
        });
        let what = format!("{n}: {at} answered {code}");
        let got = call(&rig.hub, 0, &plan).await;
        assert!(got.is_err(), "{what}: {got:?}");
        assert!(rig.vendor.with(n, |t| t.disconnected), "{what}");
        let seen: Vec<String> = rig.vendor.with(n, |t| t.seen.iter().map(|(_, method, _)| method.clone()).collect());
        assert_eq!(seen, sent, "{what}");
        assert!(kept(&rig, &plan).is_none(), "{what}: never resurrected");
        assert_eq!(rig.hub.remote_sessions(), 0, "{what}: no session left held");
    }
}

/// 5. No redirect is ever followed: at discovery, either token exchange or
///    an MCP message, directly and through the hub, the sign-in kept
///    staying as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn redirects_are_never_followed() {
    let rig = Rig::new("redirects").await;
    let transport = rig.vendor.clone();
    for seed in 1..=TRIALS {
        let mut rng = Rng::new(seed ^ 0x3077);
        let n = seed as u32;
        let code = REDIRECTS[rng.below(REDIRECTS.len() as u64) as usize];
        let at_token = rng.below(2) == 0;
        let plan = standard(n);
        // Run out where the token endpoint redirects, so the hub's call must
        // renew first; good otherwise, so it reaches the server.
        let mut first = begin(&rig, n, &plan, 0, at_token);
        if at_token {
            first.expires_at_ms = Some(now_ms() - 1);
            rig.store().save(&plan.token_key, &first, now_ms()).unwrap();
        }
        let redirect = if at_token { Redirect::Token(code) } else { Redirect::Mcp(code) };
        rig.vendor.with(n, |t| t.redirect = Some(redirect));
        let what = format!("seed {seed}: {redirect:?}");
        let refused = |result: Result<(), String>, step: &str| match result {
            Err(why) => assert!(why.contains("redirect"), "{what}: {step}: {why}"),
            Ok(()) => panic!("{what}: {step} followed or took a redirect"),
        };

        if at_token {
            let client = first.client();
            refused(remote_mcp::refresh_tokens(&*transport, &client, first.refresh_token.as_deref().unwrap(), &plan.url, &[]).await.map(|_| ()).map_err(|refused| refused.why), "refresh_tokens");
            refused(remote_mcp::exchange_code(&*transport, &client, "code-1", "verifier-0123456789", "http://127.0.0.1:7777/callback", &plan.url).await.map(|_| ()), "exchange_code");
        } else {
            refused(remote_mcp::discover(&*transport, &plan.url, SignInHosts::Network(&IntegrationPermissions::default())).await.map(|_| ()), "discover");
            let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} });
            refused(remote_mcp::mcp_post(&*transport, &plan.url, Some(McpAuth::bearer(&first.access_token)), &plan.headers, None, None, &message, 1 << 20).await.map(|_| ()), "mcp_post");
        }
        let through_hub = call(&rig.hub, 0, &plan).await;
        assert!(through_hub.is_err(), "{what}: {through_hub:?}");
        let now = kept(&rig, &plan).expect("still kept");
        assert_eq!((now.access_token.as_str(), now.refresh_token.as_deref()), (first.access_token.as_str(), first.refresh_token.as_deref()), "{what}: the sign-in is as it was");
        let (evil, refreshes, calls) = rig.vendor.with(n, |t| (t.evil, t.refreshes, t.calls));
        assert_eq!((evil, refreshes, calls), (0, 0, 0), "{what}: the redirect's target never reached, nothing rotated, nothing called");
        assert_eq!(rig.vendor.leaks(n), Vec::<String>::new(), "{what}");
    }
}

/// 6a. A refresh answered with a token for another audience is refused:
///     never kept, never sent to the server. The refresh token rotated with
///     it is kept, so however many callers follow, none presents a spent one
///     (which would revoke the family), and once the provider mints for this
///     server again the sign-in works with no one signing in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refreshed_token_for_another_audience_is_never_kept_or_sent() {
    let rig = Rig::new("audience").await;
    for seed in 1..=TRIALS {
        let mut rng = Rng::new(seed ^ 0xA0D1);
        let n = seed as u32;
        let callers = 1 + rng.below(3) as usize;
        let plan = standard(n);
        let first = begin(&rig, n, &plan, rng.below(3) * 10, true);
        rig.vendor.with(n, |t| t.audience = true);
        let what = format!("seed {seed}: {callers} callers");
        let results = join_all((0..callers).map(|c| call(&rig.hub, c, &plan))).await;
        for result in &results {
            assert!(result.is_err(), "{what}: refused: {result:?}");
        }
        let now = kept(&rig, &plan).expect("kept");
        assert_eq!(now.access_token, first.access_token, "{what}: never kept");
        assert_ne!(now.refresh_token, first.refresh_token, "{what}: the spent refresh token is let go");
        assert!(rig.vendor.with(n, |t| t.refresh.contains_key(now.refresh_token.as_deref().unwrap())), "{what}: the live one is kept");
        assert!(rig.vendor.with(n, |t| t.seen.is_empty()), "{what}: the server was never shown it");
        assert_eq!(rig.vendor.with(n, |t| (t.calls, t.reused, t.revoked.len())), (0, 0, 0), "{what}: no spent refresh token was presented");
        rig.vendor.with(n, |t| t.audience = false);
        let mended = call(&rig.hub, 0, &plan).await;
        assert!(mended.is_ok(), "{what}: {mended:?}");
        assert_eq!(rig.vendor.with(n, |t| (t.calls, t.reused, t.revoked.len())), (1, 0, 0), "{what}");
        assert_eq!(rig.vendor.leaks(n), Vec::<String>::new(), "{what}");
    }
    // The audience check itself, as the refresh holds it.
    let aud = jwt("https://evil-t1.example.com/", 1);
    assert!(remote_mcp::verify_token_audience(&aud, &mcp_url(1), &issuer(1), &[], false, false, false, false).is_err());
    assert!(remote_mcp::verify_token_audience(&jwt(&mcp_url(1), 2), &mcp_url(1), &issuer(1), &[], false, false, false, false).is_ok());
    assert!(remote_mcp::verify_token_audience(&jwt(&format!("{}/api", issuer(1)), 3), &mcp_url(1), &issuer(1), &[], false, false, false, false).is_err(), "an issuer audience not listed is refused");
}

/// 6b. A refresh that widens a Read-only (`oauth_scopes`) sign-in's grant:
///     the server's tools are refused at Read-only from then on (the
///     policy is made from the latest token), never called. A refresh that
///     keeps it within `read` is called as before.
///
///     The widened rotation is still kept, grant and all: under a rotating
///     provider its refresh token is the only live one (the one before it
///     is spent, and presenting it again would revoke the family), so not
///     keeping it would sign the owner out. What keeps the tools safe is
///     the policy made from the grant kept, which refuses every call.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refresh_widening_a_read_only_grant_is_refused() {
    let rig = Rig::new("scope").await;
    for seed in 1..=TRIALS {
        let mut rng = Rng::new(seed ^ 0x5C0E);
        let n = seed as u32;
        let widened = rng.below(2) == 0;
        let plan = plan(n, CapabilityTier::ReadOnly, ReadOnlyEnforcement::OauthScopes);
        begin(&rig, n, &plan, 0, true);
        rig.vendor.with(n, |t| t.scope = Some(if widened { "read write".into() } else { "read".into() }));
        let what = format!("seed {seed}: widened {widened}");
        let first = call(&rig.hub, 0, &plan).await;
        let second = call(&rig.hub, 1, &plan).await;
        let calls = rig.vendor.with(n, |t| t.calls);
        if widened {
            assert!(first.is_err() && second.is_err(), "{what}: {first:?} {second:?}");
            assert_eq!(calls, 0, "{what}: no tool was called");
            let now = kept(&rig, &plan).expect("kept");
            assert_eq!(now.granted_scope, KeptGrant::Said("read write".into()), "{what}: the rotation is kept (its refresh token is the live one), its grant with it");
        } else {
            assert!(first.is_ok() && second.is_ok(), "{what}: {first:?} {second:?}");
            assert_eq!(calls, 2, "{what}");
        }
        assert_eq!(rig.vendor.with(n, |t| t.refreshes), 1, "{what}");
        assert_eq!(rig.vendor.leaks(n), Vec::<String>::new(), "{what}");
    }
}

/// A sign-in for another server, kept before the call: refused before
/// anything is sent (`renew`'s check before its lock).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_in_for_another_server_kept_before_the_call_is_never_sent() {
    let rig = Rig::new("other-before").await;
    for seed in 1..=8u64 {
        let n = seed as u32;
        let plan = standard(n);
        rig.vendor.open(n, &plan.token_key, 0);
        let other = rig.vendor.sign_in(n, &other_url(n), now_ms() + if seed % 2 == 0 { 1_000 } else { 3_600_000 });
        rig.store().save(&plan.token_key, &other, now_ms()).unwrap();
        let result = call(&rig.hub, 0, &plan).await;
        assert!(result.is_err(), "seed {seed}: {result:?}");
        assert!(rig.vendor.with(n, |t| t.seen.is_empty() && t.refreshes == 0), "seed {seed}: nothing sent, nothing renewed");
    }
}

/// Once a probe (TEAR-W9-FU2), now a regression test: the owner signs in
/// again under the same key, to *another* server (the profile's region
/// moved), while a refresh for the first is under way. `McpHub::renew`'s
/// `save_if` then misses (`Ok(None)`), and what it reloads (there, on its
/// retry, and after a failed write) is held to `signed_in_for(&plan.url)`,
/// as before and after its lock: signed out, the other server's access
/// token never goes to the first server as a bearer.
///
/// Failed on `dffd8543a6` (the first server was shown the other server's
/// token on `initialize`); fixed by `069840633ad5`
/// (`mcp_proxy.rs` `renew_at`'s `here` check on every reloaded sign-in).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn probe_a_sign_in_for_another_server_landing_mid_refresh_is_never_sent() {
    let rig = Rig::new("probe-other-mid-refresh").await;
    let mut leaked = Vec::new();
    for seed in 1..=8u64 {
        let n = seed as u32;
        let plan = standard(n);
        begin(&rig, n, &plan, (seed % 3) * 10, true);
        rig.vendor.with(n, |t| t.at_refresh = vec![AtRefresh::SignInOther]);
        let result = call(&rig.hub, 0, &plan).await;
        let leaks = rig.vendor.leaks(n);
        if !leaks.is_empty() {
            leaked.push(format!("seed {seed} (call {result:?}): {leaks:?}"));
        }
    }
    assert!(leaked.is_empty(), "a sign-in for another server was sent to this one:\n{}", leaked.join("\n"));
}

/// The rig's own trial bookkeeping: hosts map to their trials, and a fresh
/// sign-in is good only at its own server.
#[test]
fn the_provider_tells_trials_and_servers_apart() {
    assert_eq!(trial_of(&host_of(&mcp_url(12))), Some(12));
    assert_eq!(trial_of(&host_of(&other_url(3))), Some(3));
    assert_eq!(trial_of(&host_of(&token_at(40))), Some(40));
    assert_eq!(trial_of("example.com"), None);
    let vendor = Vendor::default();
    vendor.open(1, "k", 0);
    let a = vendor.sign_in(1, &mcp_url(1), 0);
    let request = |url: &str, bearer: &str| HttpRequest {
        method: "POST",
        url: url.to_owned(),
        headers: vec![("authorization".into(), format!("Bearer {bearer}"))],
        body: json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" }).to_string().into_bytes(),
    };
    assert_eq!(vendor.mcp(1, &host_of(&mcp_url(1)), &request(&mcp_url(1), &a.access_token)).status, 200);
    assert_eq!(vendor.mcp(1, &host_of(&other_url(1)), &request(&other_url(1), &a.access_token)).status, 401);
    assert_eq!(vendor.leaks(1).len(), 1, "shown to another server: a leak");
    // A refresh token works once; presented again, it revokes its family.
    let refresh = |rt: &str| HttpRequest { method: "POST", url: token_at(1), headers: Vec::new(), body: format!("grant_type=refresh_token&refresh_token={rt}").into_bytes() };
    let rt = a.refresh_token.clone().unwrap();
    assert_eq!(vendor.token(1, &refresh(&rt)).status, 200);
    assert_eq!(vendor.token(1, &refresh(&rt)).status, 400);
    assert_eq!(vendor.with(1, |t| (t.reused, t.revoked.len())), (1, 1));
    assert_eq!(vendor.mcp(1, &host_of(&mcp_url(1)), &request(&mcp_url(1), &a.access_token)).status, 401, "its family's tokens are revoked");
}
