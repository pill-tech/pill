//! Sign-ins the hub runs itself: OAuth's authorization-code flow, with PKCE,
//! for a provider whose descriptor names an OAuth client (Claude, Codex,
//! Google's Antigravity and Gemini CLI), and the device-code flow (RFC 8628)
//! for one that offers it. Nobody pastes a refresh token: the person signs
//! in at the provider and hands back the address the browser landed on (or
//! Claude's `code#state`), or enters a short code, and the hub does the rest.
//!
//! 1. `account.sign_in`: [`start`] makes a `state` (32 random bytes) and a
//!    PKCE verifier and its S256 challenge, and the address the member
//!    opens ([`authorize_url`]). The browser is sent back where the
//!    descriptor says (`redirect_uri`), else to a loopback address
//!    (`http://127.0.0.1:<port>/`). A helper on the member's
//!    machine may catch it; else nothing answers there, and the member
//!    pastes the address the browser shows. The flow is kept in the hub's
//!    store under `signin:<account>` until it is finished or lapses, so a
//!    hub that restarts does not lose it.
//! 2. `account.finish_sign_in`: [`code_of`] reads the pasted address (or a
//!    bare code, or Claude's `code#state`) and checks it: its `state` is the
//!    flow's, it carries a code or an error and not both, and an issuer,
//!    where named, is the provider's.
//!    [`exchange`] trades the code for tokens, and [`userinfo`] reads the
//!    provider's stable id for the person, kept only as its SHA-256: one
//!    person is signed in once. The email is never kept.
//!
//! A device-code sign-in ([`device_start`]) keeps the device code in the
//! flow, sends the member's devices the page to open and the code to enter,
//! and the hub polls the token endpoint ([`device_poll`]) at the interval
//! the provider asks, slower when told to, until the person approves, the
//! flow lapses or the member calls it off (`account.cancel_sign_in`).
//!
//! A flow lasts as long as its `SignIn` row waits (ten minutes), then
//! lapses: the upkeep lets go of what was kept for it.
//!
//! Nothing of a token endpoint's answer is repeated but an OAuth error's
//! code and description.

use std::time::Duration;

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use pill_proto::wire::{oauth_percent_decode, oauth_state_of};
use pill_proto::Millis;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::decisions::Https;
use crate::providers::Descriptor;
use crate::signed_in::{form, token_address, Held};

/// The issuer Google names on a return.
pub const GOOGLE_ISSUER: &str = "https://accounts.google.com";
/// The port the browser is sent back to where the descriptor names none.
const DEFAULT_PORT: u16 = 51121;
/// How long one call to the provider may take.
pub const WITHIN: Duration = Duration::from_secs(30);
/// The most of an answer read.
const MOST: usize = 1024 * 1024;

/// The name a flow is kept under.
pub fn kept_under(account: &str) -> String {
    format!("{FLOW_PREFIX}{account}")
}

/// The names sign-in flows are kept under start so. They are the hub's
/// alone: a member's secret or an account's credential is never named so,
/// or the upkeep, letting go of lapsed flows, would let go of it too.
pub const FLOW_PREFIX: &str = "signin:";

/// Whether a secret's name is one only the hub's sign-in flows use.
pub fn reserved(name: &str) -> bool {
    name.trim().get(..FLOW_PREFIX.len()).is_some_and(|head| head.eq_ignore_ascii_case(FLOW_PREFIX))
}

/// One sign-in under way. Kept in the hub's store, never in the record.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Flow {
    pub account: String,
    pub provider: String,
    pub state: String,
    pub verifier: String,
    pub redirect_uri: String,
    pub lapses_at: Millis,
    /// A device-code sign-in's device code: the hub's alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_code: Option<String>,
    /// How long the hub waits between polls of a device-code sign-in, in s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval_s: Option<u64>,
    /// The revision of the sign-in's row this flow was started for: any
    /// change of it since (called off, started again, lapsed) makes this
    /// flow another sign-in's. None in one kept by an older hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sign_in_rev: Option<pill_proto::Revision>,
}

impl std::fmt::Debug for Flow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Flow").field("account", &self.account).field("provider", &self.provider).field("lapses_at", &self.lapses_at).finish_non_exhaustive()
    }
}

/// Base64url without padding.
pub fn base64url(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len() * 4 / 3 + 2);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().fold(0u32, |acc, b| (acc << 8) | *b as u32) << (8 * (3 - chunk.len()));
        for i in 0..=chunk.len() {
            out.push(A[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

fn random(bytes: usize) -> Result<String, String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|err| format!("no random bytes: {err}"))?;
    Ok(base64url(&buf))
}

/// The S256 challenge of a verifier.
pub fn challenge(verifier: &str) -> String {
    base64url(&Sha256::digest(verifier.as_bytes()))
}

/// The SHA-256 of a provider's stable id for a person, as kept.
pub fn account_key(provider: &str, id: &str) -> String {
    let digest = Sha256::digest(format!("{provider}:{id}").as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether the provider is signed in through the hub.
pub fn runs(descriptor: &Descriptor) -> bool {
    descriptor.sign_in == "oauth" && descriptor.oauth.as_ref().is_some_and(|o| (o.authorize_url.is_some() || o.device.is_some()) && o.client_id.is_some())
}

/// Whether the provider offers a device-code sign-in.
pub fn offers_device(descriptor: &Descriptor) -> bool {
    runs(descriptor) && descriptor.oauth.as_ref().is_some_and(|o| o.device.is_some())
}

/// Whether the provider offers a sign-in in the browser.
pub fn offers_browser(descriptor: &Descriptor) -> bool {
    runs(descriptor) && descriptor.oauth.as_ref().is_some_and(|o| o.authorize_url.is_some())
}

/// The issuer a return of the provider's names, where it names one.
fn issuer_of(descriptor: &Descriptor) -> Option<String> {
    let oauth = descriptor.oauth.as_ref()?;
    if let Some(issuer) = &oauth.issuer {
        return Some(issuer.trim_end_matches('/').to_owned());
    }
    // A Google descriptor of old names none: Google's.
    oauth.authorize_url.as_deref().filter(|u| u.starts_with("https://accounts.google.com/")).map(|_| GOOGLE_ISSUER.to_owned())
}

/// A new flow for `account`, and the address the member opens.
pub fn start(descriptor: &Descriptor, account: &str, lapses_at: Millis) -> Result<(Flow, String), String> {
    start_on(descriptor, account, lapses_at, None)
}

/// [`start`], the browser sent back to `port` of its own machine where the
/// caller listens there and the provider takes any loopback port (RFC 8252):
/// one whose descriptor writes its whole `redirect_uri` out takes that
/// address alone, and it stays.
pub fn start_on(descriptor: &Descriptor, account: &str, lapses_at: Millis, port: Option<u16>) -> Result<(Flow, String), String> {
    if !offers_browser(descriptor) {
        return Err(format!("{} is not signed in through the hub in a browser", descriptor.name));
    }
    let oauth = descriptor.oauth.as_ref().ok_or("the provider has no OAuth client")?;
    let port = port.or(oauth.redirect_port).unwrap_or(DEFAULT_PORT);
    let redirect_uri = oauth.redirect_uri.clone().unwrap_or_else(|| format!("http://127.0.0.1:{port}/"));
    let flow = Flow {
        account: account.to_owned(),
        provider: descriptor.id.clone(),
        state: random(32)?,
        verifier: random(48)?,
        redirect_uri,
        lapses_at,
        device_code: None,
        interval_s: None,
        sign_in_rev: None,
    };
    let url = authorize_url(descriptor, &flow);
    Ok((flow, url))
}

/// The address the member opens to sign in.
pub fn authorize_url(descriptor: &Descriptor, flow: &Flow) -> String {
    let oauth = descriptor.oauth.clone().unwrap_or_default();
    let mut fields: Vec<(String, String)> = vec![
        ("client_id".into(), oauth.client_id.unwrap_or_default()),
        ("response_type".into(), "code".into()),
        ("redirect_uri".into(), flow.redirect_uri.clone()),
        ("scope".into(), oauth.scopes.join(" ")),
        ("state".into(), flow.state.clone()),
    ];
    if oauth.pkce {
        fields.push(("code_challenge".into(), challenge(&flow.verifier)));
        fields.push(("code_challenge_method".into(), "S256".into()));
    }
    for (k, v) in &oauth.extra_authorize {
        fields.push((k.clone(), v.clone()));
    }
    let query: Vec<String> = fields.iter().map(|(k, v)| format!("{}={}", form(k), form(v))).collect();
    format!("{}?{}", oauth.authorize_url.unwrap_or_default(), query.join("&"))
}

/// Whether a code may be traded for `descriptor` at all, before one is: a
/// token endpoint the hub does not send to costs no sign-in its one code.
pub(crate) fn may_exchange(descriptor: &Descriptor) -> Result<(), String> {
    let oauth = descriptor.oauth.as_ref().ok_or("the provider has no OAuth client")?;
    token_address(&oauth.token_url).map(drop)
}

/// The code a return carries: from the whole address the browser was sent
/// back to, its query alone, or a bare code. Refused with why when its
/// `state` is not the flow's, when it carries both a code and an error or
/// neither, or when it names an issuer that is not Google's.
pub fn code_of(pasted: &str, flow: &Flow) -> Result<String, String> {
    code_of_from(pasted, flow, Some(GOOGLE_ISSUER), true)
}

/// [`code_of`] for a provider: a return that names an issuer must name
/// `issuer`, where the provider has one.
pub fn code_of_for(pasted: &str, flow: &Flow, descriptor: &Descriptor) -> Result<String, String> {
    code_of_from(pasted, flow, issuer_of(descriptor).as_deref(), descriptor.oauth.as_ref().is_some_and(|oauth| oauth.pkce))
}

/// Whether what was pasted is an address on this machine, with its
/// `http://` or, as an address bar shows one, without: `localhost`,
/// `127.0.0.1` or `[::1]`, then its port, its path, or nothing more. Cut off
/// before its `?` it carries nothing, and no code, token or auth file reads
/// so.
pub(crate) fn names_this_machine(pasted: &str) -> bool {
    let lower = pasted.trim().trim_matches(['"', '\'', '<', '>']).to_ascii_lowercase();
    let rest = ["http://", "https://"].iter().find_map(|scheme| lower.strip_prefix(scheme)).unwrap_or(&lower);
    let at = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let (host, port) = match at.strip_prefix('[').and_then(|v6| v6.split_once(']')) {
        Some((host, "")) => (host, ""),
        Some((host, after)) => match after.strip_prefix(':') {
            Some(port) => (host, port),
            None => return false,
        },
        None => at.split_once(':').unwrap_or((at, "")),
    };
    let loopback = host == "localhost" || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback());
    loopback && port.bytes().all(|b| b.is_ascii_digit())
}

/// `pkce`: the sign-in was started with a challenge, so a code from another
/// one is refused by the provider. A bare code says nothing of the sign-in it
/// is from, so only then is one taken.
fn code_of_from(pasted: &str, flow: &Flow, issuer: Option<&str>, pkce: bool) -> Result<String, String> {
    let pasted = pasted.trim().trim_matches(['"', '\'', '<', '>']);
    if pasted.is_empty() {
        return Err("nothing was pasted".into());
    }
    // Claude's page shows `code#state`: the code, and the flow's state.
    if !pasted.contains('?') && !pasted.contains('=') && !pasted.contains("://") {
        if let Some((code, state)) = pasted.split_once('#') {
            if !crate::remote_mcp_oauth::same(state.as_bytes(), flow.state.as_bytes()) {
                return Err("that code is not from this sign-in (its state differs): start the sign-in again and paste the code it shows".into());
            }
            if code.is_empty() || code.chars().any(|c| c.is_whitespace() || c == '&' || c == '#') {
                return Err("that is not a sign-in code: paste what the provider's page shows".into());
            }
            return Ok(code.to_owned());
        }
    }
    let query = if let Some((_, after)) = pasted.split_once('?') {
        Some(after)
    } else if pasted.contains("code=") || pasted.contains("error=") || pasted.contains("state=") {
        Some(pasted)
    } else {
        None
    };
    let Some(query) = query else {
        // A bare code: nothing to check it by but the provider. Never the
        // address itself, cut off before what it brings back.
        if names_this_machine(pasted) || pasted.chars().any(|c| c.is_whitespace() || c == '&' || c == '=') {
            return Err("that is not a sign-in code: paste the whole address the browser landed on".into());
        }
        if !pkce {
            return Err("a code alone does not say which sign-in it is from: paste the whole address the browser landed on".into());
        }
        return Ok(pasted.to_owned());
    };
    let query = query.split('#').next().unwrap_or(query);
    let mut code = None;
    let mut error = None;
    // As the catchers and the hub's own callback read it: its name decoded,
    // and none where it is named twice.
    let state = oauth_state_of(query);
    let mut iss = None;
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let v = oauth_percent_decode(v);
        match oauth_percent_decode(k).as_str() {
            "code" => code = Some(v),
            "error" => error = Some(v),
            "iss" => iss = Some(v),
            _ => {}
        }
    }
    if !state.is_some_and(|state| crate::remote_mcp_oauth::same(state.as_bytes(), flow.state.as_bytes())) {
        return Err("that address is not from this sign-in (its state differs): start the sign-in again and paste the address it lands on".into());
    }
    if let (Some(iss), Some(issuer)) = (iss, issuer) {
        if iss.trim_end_matches('/') != issuer {
            let who = if issuer == GOOGLE_ISSUER { "Google" } else { "the provider" };
            return Err(format!("that address was not sent back by {who}: paste the address the browser landed on after signing in"));
        }
    }
    match (code.filter(|c| !c.is_empty()), error) {
        (Some(_), Some(_)) => Err("that address carries both a code and an error: start the sign-in again".into()),
        (None, Some(error)) => {
            let error: String = error.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(64).collect();
            Err(format!("the sign-in was refused ({error})"))
        }
        (Some(code), None) => Ok(code),
        (None, None) => Err("that address carries no sign-in code".into()),
    }
}

/// One call to a provider: the status and the body, at most [`MOST`].
pub async fn call(client: &Https, request: hyper::Request<Full<Bytes>>, within: Duration) -> Result<(u16, Bytes), String> {
    call_capped(client, request, within, MOST).await
}

/// One call, reading at most `most` of its answer: for a large public
/// catalog (models.dev's) that [`MOST`] would cut off.
pub async fn call_capped(client: &Https, request: hyper::Request<Full<Bytes>>, within: Duration, most: usize) -> Result<(u16, Bytes), String> {
    let at = shown(request.uri());
    tokio::time::timeout(within, async {
        let response = client.request(request).await.map_err(|_| format!("{at} could not be reached"))?;
        let status = response.status().as_u16();
        let body = Limited::new(response.into_body(), most).collect().await.map_err(|err| crate::remote_mcp::failure::unread(&at, most, err.as_ref()))?.to_bytes();
        Ok((status, body))
    })
    .await
    .map_err(|_| format!("{at} did not answer within {} s", within.as_secs()))?
}

/// An address as it may be shown: scheme, host and path.
fn shown(uri: &hyper::Uri) -> String {
    format!("{}://{}{}", uri.scheme_str().unwrap_or("https"), uri.authority().map(|a| a.host()).unwrap_or_default(), uri.path())
}

/// Trades a code for the tokens it stands for. What comes back is a held
/// sign-in of the provider, with its client, ready to be renewed.
pub async fn exchange(client: &Https, descriptor: &Descriptor, flow: &Flow, code: &str, now: Millis) -> Result<Held, String> {
    let oauth = descriptor.oauth.as_ref().ok_or("the provider has no OAuth client")?;
    let at = token_address(&oauth.token_url)?;
    let mut fields = vec![
        ("grant_type", "authorization_code".to_owned()),
        ("code", code.to_owned()),
        ("redirect_uri", flow.redirect_uri.clone()),
        ("client_id", oauth.client_id.clone().unwrap_or_default()),
    ];
    if let Some(secret) = &oauth.client_secret {
        fields.push(("client_secret", secret.clone()));
    }
    if oauth.pkce {
        fields.push(("code_verifier", flow.verifier.clone()));
    }
    if oauth.exchange_state {
        fields.push(("state", flow.state.clone()));
    }
    let (status, answer) = post_token(client, &oauth.token_url, &fields, &serde_json::Map::new(), oauth.exchange_body, descriptor.sign_in_user_agent().as_deref()).await?;
    if !(200..300).contains(&status) {
        return Err(match crate::signed_in::oauth_error_of(&answer) {
            Some((code, why)) => format!("{at} refused the code: {code}{why}"),
            None => format!("{at} answered {status}"),
        });
    }
    held_of(&at, &answer, descriptor, now)
}

/// A token endpoint sent `fields` and `extra` (as JSON values: a JSON body
/// keeps their types, a form writes them as text), as a form or as JSON,
/// with the provider's own user agent where it wants one sent.
async fn post_token(client: &Https, token_url: &str, fields: &[(&str, String)], extra: &serde_json::Map<String, Value>, body: crate::signed_in::Body, user_agent: Option<&str>) -> Result<(u16, Bytes), String> {
    let at = token_address(token_url)?;
    let (content_type, body) = match body {
        crate::signed_in::Body::Form => {
            let mut pairs: Vec<String> = fields.iter().map(|(k, v)| format!("{k}={}", form(v))).collect();
            for (k, v) in extra {
                let text = match v {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                };
                pairs.push(format!("{}={}", form(k), form(&text)));
            }
            ("application/x-www-form-urlencoded", pairs.join("&"))
        }
        crate::signed_in::Body::Json => {
            let mut map: serde_json::Map<String, Value> = fields.iter().map(|(k, v)| ((*k).to_owned(), Value::String(v.clone()))).collect();
            for (k, v) in extra {
                map.entry(k.clone()).or_insert_with(|| v.clone());
            }
            ("application/json", Value::Object(map).to_string())
        }
    };
    let mut request = hyper::Request::post(token_url).header("content-type", content_type).header("accept", "application/json");
    if let Some(agent) = user_agent {
        request = request.header("user-agent", agent);
    }
    let request = request.body(Full::new(Bytes::from(body))).map_err(|_| format!("{at} cannot be called"))?;
    call(client, request, WITHIN).await
}

/// A page a device-code start names, as the person may open it: an HTTPS
/// address as it is, or a path (`/console/device?…`, as OpenCode's console
/// gives it) on the origin (scheme and host) of the address the code was
/// asked at, and then HTTPS only. Never a protocol-relative `//host/…`,
/// which would name another host.
pub(crate) fn page_of(given: &str, asked_at: &str) -> Option<String> {
    let given = given.trim();
    let resolved = if given.starts_with('/') {
        if given.starts_with("//") || given.starts_with("/\\") {
            return None;
        }
        let origin = crate::quota::redeem::origin(asked_at);
        format!("{}{given}", origin.trim_end_matches('/'))
    } else {
        given.to_owned()
    };
    let uri: hyper::Uri = resolved.parse().ok()?;
    let authority = uri.authority()?;
    if uri.scheme_str() != Some("https") || authority.as_str().contains('@') || authority.host().is_empty() {
        return None;
    }
    Some(resolved)
}

/// A token endpoint's answer, as a held sign-in of the provider.
fn held_of(at: &str, answer: &[u8], descriptor: &Descriptor, now: Millis) -> Result<Held, String> {
    let value: Value = serde_json::from_slice(answer).map_err(|_| format!("{at} answered with no JSON"))?;
    let access = value.get("access_token").and_then(Value::as_str).filter(|a| !a.is_empty()).ok_or_else(|| format!("{at} answered with no access token"))?;
    let refresh = value.get("refresh_token").and_then(Value::as_str).filter(|r| !r.is_empty());
    let expires_in = value.get("expires_in").and_then(Value::as_i64);
    let mut held = Held::token(access.to_owned());
    held.refresh = refresh.map(str::to_owned);
    held.expires_at = expires_in.map(|s| now + s * 1000);
    // Codex's id token names the ChatGPT account its requests act for.
    held.read_claims(value.get("id_token").and_then(Value::as_str), crate::signed_in::keeps_id_token(Some(descriptor.id.as_str())));
    // The answer's own lifetime, over what the token's claims said.
    if expires_in.is_some() {
        held.expires_at = expires_in.map(|s| now + s * 1000);
    }
    held.attach(descriptor);
    // What was granted: the answer's own `scope`, else what this sign-in
    // asked for (an answer may leave it out when all asked was granted).
    held.granted_scope = value
        .get("scope")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| descriptor.oauth.as_ref().map(|o| o.scopes.join(" ")).filter(|s| !s.trim().is_empty()));
    // The organization the token acts for, where the provider's sign-in
    // names one (OpenCode's `org_id`): its requests name it. Never read from
    // another provider's answer.
    if descriptor.names_orgs() {
        if let Some(org) = value.get("org_id").and_then(Value::as_str).map(str::trim).filter(|o| !o.is_empty()) {
            held.account_id = Some(org.to_owned());
        }
    }
    // A provider whose token endpoint renews nothing (Meta's, for Muse
    // Code): its sign-in is taken without a refresh token, and any it gives
    // is dropped, never kept for a renewal that cannot happen. Its token
    // lapses, and the account is signed in again.
    if !descriptor.renews() {
        held.refresh = None;
        // The person it is, by the provider's own stable id for them (the
        // `sub` of its id token), where the answer carries one: never their
        // email.
        if let Some(sub) = value.get("id_token").and_then(Value::as_str).and_then(crate::signed_in::jwt_claims).and_then(|claims| claims.get("sub").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)) {
            held.account_key = Some(account_key(&descriptor.id, &sub));
        }
        return Ok(held);
    }
    if held.refresh.is_none() {
        return Err(format!("{at} gave no refresh token: start the sign-in again (it asks {} for offline access)", descriptor.name));
    }
    Ok(held)
}

/// What a provider's mint answered (Muse Code's `POST /muse-code/key`): the
/// API key its harness runs on, where it is reached, and the plan. Never
/// the person's email, name or picture, which its answer carries too: those
/// are not read out of it (but for [`Minted::person`], a keyed digest of
/// the email, where no stable id was had otherwise).
#[derive(Clone, PartialEq)]
pub struct Minted {
    pub api_key: String,
    /// Its base URL, at one of the provider's own hosts.
    pub base_url: String,
    pub tier: Option<String>,
    pub tier_name: Option<String>,
    pub paid: Option<bool>,
    /// When the key lapses, where the answer says.
    pub expires_at: Option<Millis>,
    /// [`person_key`] of the email the answer names: who it is, where the
    /// sign-in itself said not. Never the email.
    pub person: Option<String>,
}

impl std::fmt::Debug for Minted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Minted").field("base_url", &self.base_url).field("tier", &self.tier).field("paid", &self.paid).field("expires_at", &self.expires_at).finish_non_exhaustive()
    }
}

/// Why a key was not minted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unminted {
    /// The provider refused the sign-in's token: signed in again.
    Refused(String),
    /// The account cannot have a key (no plan, a payment wanted): said.
    Plan(String),
    /// Not this time: tried again later.
    Later(String),
}

impl std::fmt::Display for Unminted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unminted::Refused(why) | Unminted::Plan(why) | Unminted::Later(why) => f.write_str(why),
        }
    }
}

/// The version of Muse Code's key API the mint names.
const MINT_API_VERSION: &str = "1.0.0";
/// The most of a mint's answer read.
const MINT_MOST: usize = 64 * 1024;
/// How long a mint may take.
const MINT_WITHIN: Duration = Duration::from_secs(20);

/// A keyed digest of a person's email (lowercase, trimmed) under `secret`
/// (HMAC-SHA256): the same person gives the same key on this hub, and the
/// email cannot be read back out of it by trying likely ones, as a plain
/// hash could be. Used only where the provider gave no stable id.
pub fn person_key(provider: &str, email: &str, secret: &[u8]) -> String {
    let message = format!("{provider}:{}", email.trim().to_ascii_lowercase());
    let digest = hmac_sha256(secret, message.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// The hub's own secret a person's email is keyed under ([`person_key`]):
/// a random one of its own, kept sealed in `keys.db` (and moving with it),
/// no other key's ([`crate::keys::Keys::person_key_secret`]).
pub fn person_secret(keys: &crate::keys::Keys) -> Result<zeroize::Zeroizing<[u8; 32]>, String> {
    keys.person_key_secret()
}

/// HMAC-SHA256 (RFC 2104).
fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut block = [0u8; BLOCK];
    if key.len() > BLOCK {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(block.iter().map(|b| b ^ 0x36).collect::<Vec<u8>>());
    inner.update(message);
    let inner = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(block.iter().map(|b| b ^ 0x5c).collect::<Vec<u8>>());
    outer.update(inner);
    outer.finalize().into()
}

/// Trades a sign-in's token for an API key at the provider's mint
/// (`mint_url`), at the hub alone: the token goes nowhere else. The key's
/// base URL must be one of the provider's own (else its own address's
/// `/v1`). `secret` keys the digest of the email the answer names
/// ([`person_key`]). Nothing of the answer is repeated but a payment page
/// at the provider's own host.
pub async fn mint_key(client: &Https, descriptor: &Descriptor, access: &str, secret: &[u8], now: Millis) -> Result<Minted, Unminted> {
    let Some(url) = descriptor.mint_url() else { return Err(Unminted::Refused(format!("{} names no mint", descriptor.name))) };
    let at = token_address(url).unwrap_or_else(|_| url.split('?').next().unwrap_or(url).to_owned());
    let mut request = hyper::Request::post(url)
        .header("authorization", format!("Bearer {}", access.trim()))
        .header("x-api-version", MINT_API_VERSION)
        .header("content-type", "application/json")
        .header("accept", "application/json");
    // Meta answers a call with no user agent with a redirect to its
    // "unsupported browser" page: the mint names Muse Code's own.
    if let Some(agent) = descriptor.sign_in_user_agent() {
        request = request.header("user-agent", agent);
    }
    let request = request.body(Full::new(Bytes::from_static(br#"{"onboard":false}"#))).map_err(|_| Unminted::Later(format!("{at} cannot be called")))?;
    let (status, answer) = tokio::time::timeout(MINT_WITHIN, async {
        let response = client.request(request).await.map_err(|_| format!("{at} could not be reached"))?;
        let status = response.status().as_u16();
        let body = Limited::new(response.into_body(), MINT_MOST).collect().await.map_err(|err| crate::remote_mcp::failure::unread(&at, MINT_MOST, err.as_ref()))?.to_bytes();
        Ok::<_, String>((status, body))
    })
    .await
    .map_err(|_| Unminted::Later(format!("{at} did not answer within {} s", MINT_WITHIN.as_secs())))?
    .map_err(Unminted::Later)?;
    minted_of(descriptor, &at, status, &answer, secret, now)
}

/// A mint's answer, read.
pub(crate) fn minted_of(descriptor: &Descriptor, at: &str, status: u16, answer: &[u8], secret: &[u8], now: Millis) -> Result<Minted, Unminted> {
    match status {
        200..=299 => {}
        401 | 403 => return Err(Unminted::Refused(format!("{} refused the sign-in ({status}): sign in again", descriptor.name))),
        402 => return Err(Unminted::Plan("This Meta account has no Muse plan that issues an API key: check the account at Meta".to_owned())),
        404 | 408 | 429 | 500..=599 => return Err(Unminted::Later(format!("{at} answered {status}"))),
        _ => return Err(Unminted::Refused(format!("{at} answered {status}"))),
    }
    let value: Value = serde_json::from_slice(answer).map_err(|_| Unminted::Later(format!("{at} answered with no JSON")))?;
    let text = |k: &str| value.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned);
    let api_key = text("api_key").filter(|k| !k.chars().any(char::is_whitespace));
    let Some(api_key) = api_key else {
        if value.get("require_payment").and_then(Value::as_bool) == Some(true) {
            // A page to pay at, only where it is the provider's own.
            let page = text("action_url").filter(|u| u.starts_with("https://") && meta_page(u));
            return Err(Unminted::Plan(match page {
                Some(page) => format!("{} needs a paid plan for a key: see {page}", descriptor.name),
                None => format!("{} needs a paid plan for a key", descriptor.name),
            }));
        }
        return Err(Unminted::Later(format!("{at} gave no key")));
    };
    let base_url = match text("base_url") {
        Some(base) if descriptor.owns_address(&base) => base.trim_end_matches('/').to_owned(),
        Some(_) => return Err(Unminted::Refused(format!("{at} named a base URL that is not {}'s own: the key is not kept", descriptor.name))),
        None => format!("{}/v1", descriptor.address.trim_end_matches('/')),
    };
    let expires_at = value
        .get("expires_in")
        .and_then(Value::as_i64)
        .filter(|s| *s > 0)
        .map(|s| now.saturating_add(s.saturating_mul(1000)))
        .or_else(|| value.get("expires_at").and_then(Value::as_i64).filter(|t| *t > 0).map(|t| if t < 100_000_000_000 { t.saturating_mul(1000) } else { t }));
    let person = text("user_email").map(|email| person_key(&descriptor.id, &email, secret));
    Ok(Minted {
        api_key,
        base_url,
        tier: text("subs_tier_id").or_else(|| value.get("subs_tier_id").and_then(Value::as_i64).map(|n| n.to_string())),
        tier_name: text("subs_tier_name"),
        paid: value.get("is_subs_active").and_then(Value::as_bool),
        expires_at,
        person,
    })
}

/// Whether a page the provider names is at one of Meta's own hosts.
fn meta_page(url: &str) -> bool {
    let Ok(uri) = url.parse::<hyper::Uri>() else { return false };
    if uri.authority().is_some_and(|a| a.as_str().contains('@')) {
        return false;
    }
    let host = uri.host().unwrap_or_default().to_ascii_lowercase();
    ["meta.ai", "meta.com"].iter().any(|own| host == *own || host.ends_with(&format!(".{own}")))
}

/// A device-code sign-in started at the provider.
#[derive(Clone, PartialEq)]
pub struct DeviceStarted {
    pub device_code: String,
    /// What the person enters on the provider's page.
    pub user_code: String,
    /// The page they open.
    pub verification_uri: String,
    /// The page with the code filled in, where the provider gives one.
    pub verification_uri_complete: Option<String>,
    pub interval_s: u64,
    pub expires_in_s: i64,
}

impl std::fmt::Debug for DeviceStarted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceStarted").field("verification_uri", &self.verification_uri).field("interval_s", &self.interval_s).finish_non_exhaustive()
    }
}

/// The shortest wait between polls, whatever the provider says.
const POLL_LEAST_S: u64 = 2;
/// The longest.
const POLL_MOST_S: u64 = 60;

/// Asks the provider for a device code (RFC 8628 §3.1).
pub async fn device_start(client: &Https, descriptor: &Descriptor) -> Result<DeviceStarted, String> {
    let oauth = descriptor.oauth.as_ref().ok_or("the provider has no OAuth client")?;
    let device = oauth.device.as_ref().ok_or_else(|| format!("{} offers no sign-in with a code", descriptor.name))?;
    let at = token_address(&device.authorization_url).unwrap_or_else(|_| device.authorization_url.clone());
    let scope = device.scope.clone().unwrap_or_else(|| oauth.scopes.join(" "));
    let mut fields = vec![("client_id", oauth.client_id.clone().unwrap_or_default())];
    if !scope.is_empty() {
        fields.push(("scope", scope));
    }
    let extra: serde_json::Map<String, Value> = device.extra.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    let (status, answer) = post_token(client, &device.authorization_url, &fields, &extra, device.body, descriptor.sign_in_user_agent().as_deref()).await?;
    if !(200..300).contains(&status) {
        return Err(match crate::signed_in::oauth_error_of(&answer) {
            Some((code, why)) => format!("{at} refused the sign-in: {code}{why}"),
            None => format!("{at} answered {status}"),
        });
    }
    let value: Value = serde_json::from_slice(&answer).map_err(|_| format!("{at} answered with no JSON"))?;
    let text = |k: &str| value.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned);
    let device_code = text("device_code").ok_or_else(|| format!("{at} gave no device code"))?;
    let user_code = text("user_code").ok_or_else(|| format!("{at} gave no code to enter"))?;
    let verification_uri = text("verification_uri").or_else(|| text("verification_url")).ok_or_else(|| format!("{at} named no page to enter the code on"))?;
    // The page is opened by the person: only ever an HTTPS one, a path
    // given on the provider's own origin.
    let verification_uri = page_of(&verification_uri, &device.authorization_url).ok_or_else(|| format!("{at} named a page that is not HTTPS"))?;
    let verification_uri_complete = text("verification_uri_complete").and_then(|u| page_of(&u, &device.authorization_url));
    let interval_s = value.get("interval").and_then(Value::as_u64).unwrap_or(5).clamp(POLL_LEAST_S, POLL_MOST_S);
    let expires_in_s = value.get("expires_in").and_then(Value::as_i64).unwrap_or(600).clamp(30, 3600);
    Ok(DeviceStarted { device_code, user_code, verification_uri, verification_uri_complete, interval_s, expires_in_s })
}

/// One poll of a device-code sign-in (RFC 8628 §3.4, §3.5).
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum DevicePoll {
    /// The person has not approved yet: poll again after the interval.
    Pending,
    /// Poll slower: the interval grows by five seconds.
    SlowDown,
    /// Approved: the tokens.
    Done(Held),
    /// It ended: denied, expired, or refused. Why, in words.
    Failed(String),
    /// The provider could not be reached this time: poll again.
    Later(String),
}

/// Polls the token endpoint once for a device code.
pub async fn device_poll(client: &Https, descriptor: &Descriptor, device_code: &str, now: Millis) -> DevicePoll {
    let Some(oauth) = descriptor.oauth.as_ref() else { return DevicePoll::Failed("the provider has no OAuth client".into()) };
    let at = token_address(&oauth.token_url).unwrap_or_default();
    let mut fields = vec![
        ("grant_type", "urn:ietf:params:oauth:grant-type:device_code".to_owned()),
        ("device_code", device_code.to_owned()),
        ("client_id", oauth.client_id.clone().unwrap_or_default()),
    ];
    if let Some(secret) = &oauth.client_secret {
        fields.push(("client_secret", secret.clone()));
    }
    let body = oauth.device.as_ref().map(|d| d.body).unwrap_or_default();
    let (status, answer) = match post_token(client, &oauth.token_url, &fields, &serde_json::Map::new(), body, descriptor.sign_in_user_agent().as_deref()).await {
        Ok(answered) => answered,
        Err(why) => return DevicePoll::Later(why),
    };
    if (200..300).contains(&status) {
        return match held_of(&at, &answer, descriptor, now) {
            Ok(held) => DevicePoll::Done(held),
            Err(why) => DevicePoll::Failed(why),
        };
    }
    match crate::signed_in::oauth_error_of(&answer) {
        Some((code, _)) if code == "authorization_pending" => DevicePoll::Pending,
        Some((code, _)) if code == "slow_down" => DevicePoll::SlowDown,
        Some((code, _)) if code == "access_denied" => DevicePoll::Failed("the sign-in was turned down at the provider".into()),
        Some((code, _)) if code == "expired_token" => DevicePoll::Failed("the code expired before it was entered: start the sign-in again".into()),
        Some((code, why)) => DevicePoll::Failed(format!("{at} refused the sign-in: {code}{why}")),
        None if status >= 500 || status == 429 => DevicePoll::Later(format!("{at} answered {status}")),
        None => DevicePoll::Failed(format!("{at} answered {status}")),
    }
}

/// The wait before the next poll, after `poll` with `interval_s`.
pub fn next_interval(interval_s: u64, poll: &DevicePoll) -> u64 {
    match poll {
        DevicePoll::SlowDown => (interval_s + 5).min(POLL_MOST_S),
        _ => interval_s.clamp(POLL_LEAST_S, POLL_MOST_S),
    }
}

/// A device-code flow for `account`, kept like any other.
pub fn device_flow(descriptor: &Descriptor, account: &str, started: &DeviceStarted, lapses_at: Millis) -> Result<Flow, String> {
    Ok(Flow {
        account: account.to_owned(),
        provider: descriptor.id.clone(),
        state: random(32)?,
        verifier: String::new(),
        redirect_uri: String::new(),
        lapses_at,
        device_code: Some(started.device_code.clone()),
        interval_s: Some(started.interval_s),
        sign_in_rev: None,
    })
}

/// The address a userinfo is asked at: Google's own wants `?alt=json`;
/// any other provider's is asked as it is named.
pub(crate) fn userinfo_address(url: &str) -> String {
    let host = url.parse::<hyper::Uri>().ok().and_then(|u| u.host().map(str::to_ascii_lowercase)).unwrap_or_default();
    let google = host == "googleapis.com" || host.ends_with(".googleapis.com");
    if google && !url.contains("alt=") {
        let joiner = if url.contains('?') { '&' } else { '?' };
        format!("{url}{joiner}alt=json")
    } else {
        url.to_owned()
    }
}

/// The provider's stable id for the person signed in. Their email is not
/// read out of the answer.
pub async fn userinfo(client: &Https, descriptor: &Descriptor, access: &str) -> Result<String, String> {
    let url = descriptor.oauth.as_ref().and_then(|o| o.userinfo_url.clone()).ok_or("the provider names no userinfo address")?;
    let mut request = hyper::Request::get(userinfo_address(&url)).header("authorization", format!("Bearer {access}")).header("accept", "application/json");
    if let Some(agent) = descriptor.sign_in_user_agent() {
        request = request.header("user-agent", agent);
    }
    let request = request.body(Full::new(Bytes::new())).map_err(|_| "the userinfo address cannot be called".to_string())?;
    let (status, body) = call(client, request, WITHIN).await?;
    if !(200..300).contains(&status) {
        return Err(format!("the provider's userinfo answered {status}"));
    }
    let value: Value = serde_json::from_slice(&body).map_err(|_| "the provider's userinfo answered with no JSON".to_string())?;
    let id = value.get("id").or_else(|| value.get("sub")).and_then(|v| v.as_str().map(str::to_owned).or_else(|| v.as_i64().map(|n| n.to_string())));
    id.filter(|id| !id.is_empty()).ok_or_else(|| "the provider's userinfo named no id".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn descriptor() -> std::sync::Arc<Descriptor> {
        crate::providers::registry().find("google-antigravity").unwrap()
    }

    fn query_of(url: &str) -> std::collections::BTreeMap<String, String> {
        url.split_once('?').unwrap().1.split('&').map(|p| p.split_once('=').unwrap()).map(|(k, v)| (k.to_owned(), oauth_percent_decode(v))).collect()
    }

    #[test]
    fn a_sign_in_keeps_what_was_granted_apart_from_what_a_renewal_names() {
        let d = descriptor();
        // The answer's own scope is what was granted.
        let answer = br#"{"access_token":"ya29.a","refresh_token":"1//r","expires_in":3600,"scope":"https://www.googleapis.com/auth/cloud-platform openid"}"#;
        let held = held_of("google", answer, &d, 0).unwrap();
        assert_eq!(held.granted_scope.as_deref(), Some("https://www.googleapis.com/auth/cloud-platform openid"));
        assert_eq!(held.scope, d.oauth.as_ref().unwrap().refresh_scope, "a renewal names only the provider's renewal scope");
        // An answer without one was granted what it asked for.
        let answer = br#"{"access_token":"ya29.a","refresh_token":"1//r","expires_in":3600}"#;
        let held = held_of("google", answer, &d, 0).unwrap();
        assert_eq!(held.granted_scope, Some(d.oauth.as_ref().unwrap().scopes.join(" ")));
        assert!(held.granted_scope.as_deref().unwrap().contains("https://www.googleapis.com/auth/aicode"));
        // It is kept with the sign-in.
        assert_eq!(Held::from_secret(&held.to_secret()).granted_scope, held.granted_scope);
    }

    #[test]
    fn the_authorize_address_asks_for_offline_access_with_an_s256_challenge() {
        let d = descriptor();
        let (flow, url) = start(&d, "ag-1", 99).unwrap();
        assert!(url.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"));
        let q = query_of(&url);
        assert_eq!(q["response_type"], "code");
        assert_eq!(q["access_type"], "offline");
        assert_eq!(q["prompt"], "consent");
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["code_challenge"], challenge(&flow.verifier));
        assert_eq!(q["state"], flow.state);
        assert_eq!(q["redirect_uri"], "http://127.0.0.1:51121/");
        assert_eq!(q["client_id"], d.oauth.as_ref().unwrap().client_id.clone().unwrap());
        let scopes: Vec<&str> = q["scope"].split(' ').collect();
        assert_eq!(scopes.len(), 6);
        assert!(scopes.contains(&"https://www.googleapis.com/auth/cclog"));
        assert!(scopes.contains(&"https://www.googleapis.com/auth/aicode"), "Antigravity's server renews with it");
        // 32 random bytes of state: 43 characters, and never the same twice.
        assert_eq!(flow.state.len(), 43);
        assert_ne!(start(&d, "ag-1", 99).unwrap().0.state, flow.state);
        assert!(!url.contains(&flow.verifier), "the verifier stays with the hub");
        assert!(!url.contains("client_secret"));
        // RFC 7636's own example.
        assert_eq!(challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert!(!format!("{flow:?}").contains(&flow.state));
    }

    /// A caller's own port goes where the provider takes any (Google's
    /// Desktop clients), and nowhere the descriptor writes the address out.
    #[test]
    fn a_callers_own_port_is_taken_only_where_any_loopback_port_is() {
        let (flow, url) = start_on(&descriptor(), "ag-1", 99, Some(49200)).unwrap();
        assert_eq!(flow.redirect_uri, "http://127.0.0.1:49200/");
        assert_eq!(query_of(&url)["redirect_uri"], flow.redirect_uri);
        for (id, pinned) in [("codex", "http://localhost:1455/auth/callback"), ("claude", "https://console.anthropic.com/oauth/code/callback")] {
            assert_eq!(start_on(&named(id), "one", 99, Some(49200)).unwrap().0.redirect_uri, pinned, "{id}");
        }
    }

    #[test]
    fn a_return_is_read_from_the_whole_address_or_a_bare_code_and_checked() {
        let (flow, _) = start(&descriptor(), "ag-1", 99).unwrap();
        let state = flow.state.clone();
        let url = format!("http://127.0.0.1:51121/?state={state}&code=4%2F0Ab-code&scope=x&iss=https%3A%2F%2Faccounts.google.com");
        assert_eq!(code_of(&url, &flow).unwrap(), "4/0Ab-code");
        assert_eq!(code_of(&format!("state={state}&code=c1"), &flow).unwrap(), "c1");
        assert_eq!(code_of(&format!("<127.0.0.1:51121/?code=c1&state={state}>"), &flow).unwrap(), "c1", "wrapped as a chat wraps an address");
        assert_eq!(code_of("  4/0Ab-bare  ", &flow).unwrap(), "4/0Ab-bare");
        // A wrong state, both a code and an error, a foreign issuer, an error, nothing.
        assert!(code_of("http://127.0.0.1:51121/?state=other&code=c", &flow).unwrap_err().contains("state"));
        assert!(code_of("http://127.0.0.1:51121/?code=c", &flow).unwrap_err().contains("state"));
        // Named as the catchers read it: decoded, and once.
        assert_eq!(code_of(&format!("http://x/?st%61te={state}&c%6Fde=c1"), &flow).unwrap(), "c1");
        assert!(code_of(&format!("http://x/?state={state}&st%61te=other&code=c"), &flow).unwrap_err().contains("state"));
        assert!(code_of(&format!("http://x/?state={state}&state={state}&code=c"), &flow).unwrap_err().contains("state"));
        assert!(code_of(&format!("http://x/?state={state}&code=c&error=access_denied"), &flow).unwrap_err().contains("both"));
        assert!(code_of(&format!("http://x/?state={state}&code=c&iss=https://evil.example"), &flow).unwrap_err().contains("Google"));
        assert!(code_of(&format!("http://x/?state={state}&error=access_denied"), &flow).unwrap_err().contains("access_denied"));
        assert!(code_of(&format!("http://x/?state={state}"), &flow).unwrap_err().contains("no sign-in code"));
        assert!(code_of("two words", &flow).is_err());
        // Cut off before its `?`: its address is no code, with its scheme or not.
        for cut in ["localhost:51121/oauth-callback", "127.0.0.1:51121/", "[::1]:51121/", "http://127.0.0.1:51121/", "<localhost:51121>"] {
            assert!(code_of(cut, &flow).unwrap_err().contains("paste the whole address"), "{cut}");
        }
        assert!(code_of("", &flow).is_err());
    }

    #[test]
    fn one_persons_key_is_a_digest_of_their_id_alone() {
        let key = account_key("google-antigravity", "1234567890");
        assert_eq!(key.len(), 64);
        assert!(!key.contains("1234567890"));
        assert_eq!(key, account_key("google-antigravity", "1234567890"));
        assert_ne!(key, account_key("claude", "1234567890"));
    }

    #[tokio::test]
    async fn a_code_is_exchanged_with_its_verifier_and_the_userinfo_gives_the_id() {
        use crate::signed_in::tests::endpoint;
        let (url, seen) = endpoint(vec![
            (200, r#"{"access_token":"ya29.fresh","refresh_token":"1//r","expires_in":3599,"scope":"x","token_type":"Bearer"}"#),
            (200, r#"{"id":"1234567890","email":"someone@example.com","verified_email":true}"#),
            (400, r#"{"error":"invalid_grant","error_description":"Bad Request"}"#),
        ])
        .await;
        let mut d = (*descriptor()).clone();
        let oauth = d.oauth.as_mut().unwrap();
        oauth.token_url = url.clone();
        oauth.userinfo_url = Some(url.replace("/token", "/userinfo"));
        // Its secret comes from the build or the environment: a stand-in here.
        oauth.client_secret.get_or_insert_with(|| "installed-app-secret".into());
        let (flow, _) = start(&d, "ag-1", 99).unwrap();
        let client = crate::decisions::https(&[]).unwrap();
        let held = exchange(&client, &d, &flow, "4/code", 1_000).await.unwrap();
        assert_eq!((held.access.as_str(), held.refresh.as_deref(), held.expires_at), ("ya29.fresh", Some("1//r"), Some(1_000 + 3_599_000)));
        assert_eq!(held.token_url.as_deref(), Some(url.as_str()));
        assert!(held.client_secret.is_some() && held.renewable());
        assert_eq!(held.provider.as_deref(), Some("google-antigravity"));
        let id = userinfo(&client, &d, &held.access).await.unwrap();
        assert_eq!(id, "1234567890");
        let refused = exchange(&client, &d, &flow, "4/old", 1_000).await.unwrap_err();
        assert!(refused.contains("invalid_grant"), "{refused}");
        let bodies = seen.await.unwrap();
        assert!(bodies[0].contains("grant_type=authorization_code") && bodies[0].contains("code=4%2Fcode"));
        assert!(bodies[0].contains(&format!("code_verifier={}", flow.verifier)));
        assert!(bodies[0].contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A51121%2F"));
    }

    fn named(id: &str) -> Descriptor {
        (*crate::providers::registry().find(id).unwrap()).clone()
    }

    #[test]
    fn claudes_sign_in_lands_on_its_code_page_and_its_code_and_state_are_checked() {
        let d = named("claude");
        assert!(offers_browser(&d) && !offers_device(&d));
        let (flow, url) = start(&d, "claude-1", 99).unwrap();
        assert!(url.starts_with("https://claude.ai/oauth/authorize?"), "{url}");
        let q = query_of(&url);
        assert_eq!(q["code"], "true");
        assert_eq!(q["redirect_uri"], "https://console.anthropic.com/oauth/code/callback");
        assert_eq!(q["scope"], "org:create_api_key user:profile user:inference");
        assert_eq!((q["code_challenge"].as_str(), q["code_challenge_method"].as_str()), (challenge(&flow.verifier).as_str(), "S256"));
        assert_eq!(q["state"], flow.state);
        assert!(!url.contains(&flow.verifier));
        // What Claude's page shows: `code#state`.
        assert_eq!(code_of_for(&format!("abc-123_x#{}", flow.state), &flow, &d).unwrap(), "abc-123_x");
        assert!(code_of_for("abc#another-state", &flow, &d).unwrap_err().contains("state"));
        assert!(code_of_for(&format!("#{}", flow.state), &flow, &d).is_err());
        assert!(code_of_for(&format!("a b#{}", flow.state), &flow, &d).is_err());
    }

    /// SEC-3A L-2: with no challenge, nothing ties a bare code to the sign-in
    /// it is pasted into: another's would sign the member in as them.
    #[test]
    fn a_bare_code_is_taken_only_where_the_sign_in_has_a_challenge() {
        let with = named("codex");
        let (flow, _) = start(&with, "codex-1", 99).unwrap();
        assert_eq!(code_of_for("ac_bare", &flow, &with).unwrap(), "ac_bare");
        let mut without = with.clone();
        without.oauth.as_mut().unwrap().pkce = false;
        assert!(code_of_for("ac_bare", &flow, &without).unwrap_err().contains("paste the whole address"));
        // What says the sign-in it is from is taken all the same.
        let landed = format!("http://localhost:1455/auth/callback?code=ac_1&state={}", flow.state);
        assert_eq!(code_of_for(&landed, &flow, &without).unwrap(), "ac_1");
        assert_eq!(code_of_for(&format!("ac_1#{}", flow.state), &flow, &without).unwrap(), "ac_1");
        // A provider with no OAuth client of its own said has no challenge.
        without.oauth = None;
        assert!(code_of_for("ac_bare", &flow, &without).is_err());
    }

    #[test]
    fn codexs_sign_in_returns_to_its_own_callback_and_names_its_client_flow() {
        let d = named("codex");
        let (flow, url) = start(&d, "codex-1", 99).unwrap();
        assert!(url.starts_with("https://auth.openai.com/oauth/authorize?"), "{url}");
        let q = query_of(&url);
        assert_eq!(q["redirect_uri"], "http://localhost:1455/auth/callback");
        assert_eq!(q["originator"], "codex_cli_rs");
        assert_eq!(q["codex_cli_simplified_flow"], "true");
        assert_eq!(q["id_token_add_organizations"], "true");
        assert!(q["scope"].split(' ').any(|s| s == "offline_access"));
        let landed = format!("http://localhost:1455/auth/callback?code=ac_1&scope=openid&state={}", flow.state);
        assert_eq!(code_of_for(&landed, &flow, &d).unwrap(), "ac_1");
        assert!(code_of_for("http://localhost:1455/auth/callback?code=ac_1&state=forged", &flow, &d).unwrap_err().contains("state"));
        // An issuer is checked where the provider names one: Google's.
        let g = named("google-antigravity");
        let (gf, _) = start(&g, "g-1", 99).unwrap();
        assert!(code_of_for(&format!("http://127.0.0.1:51121/?state={}&code=c&iss=https://evil.example", gf.state), &gf, &g).unwrap_err().contains("Google"));
        assert_eq!(code_of_for(&format!("http://127.0.0.1:51121/?state={}&code=c&iss=https%3A%2F%2Faccounts.google.com", gf.state), &gf, &g).unwrap(), "c");
    }

    fn leak(text: String) -> &'static str {
        Box::leak(text.into_boxed_str())
    }

    #[tokio::test]
    async fn claudes_code_is_traded_as_json_with_its_state_and_codexs_as_a_form_with_its_account() {
        use crate::signed_in::tests::endpoint;
        let id_token = format!("{}.{}.sig", base64url(br#"{"alg":"none"}"#), base64url(serde_json::json!({ "https://api.openai.com/auth": { "chatgpt_account_id": "acct-42" } }).to_string().as_bytes()));
        let (url, seen) = endpoint(vec![
            (200, r#"{"access_token":"sk-ant-oat-fresh","refresh_token":"sk-ant-ort-renew","expires_in":28800,"token_type":"Bearer"}"#),
            (200, leak(format!(r#"{{"access_token":"codex-access","refresh_token":"codex-refresh","expires_in":3600,"id_token":"{id_token}"}}"#))),
            (200, r#"{"access_token":"no-refresh"}"#),
        ])
        .await;
        let client = crate::decisions::https(&[]).unwrap();
        let mut claude = named("claude");
        claude.oauth.as_mut().unwrap().token_url = url.clone();
        let (flow, _) = start(&claude, "claude-1", 99).unwrap();
        let held = exchange(&client, &claude, &flow, "abc", 1_000).await.unwrap();
        assert_eq!((held.access.as_str(), held.refresh.as_deref(), held.expires_at), ("sk-ant-oat-fresh", Some("sk-ant-ort-renew"), Some(1_000 + 28_800_000)));
        assert!(held.renewable());
        assert!(!format!("{held:?}").contains("sk-ant"), "never in Debug");
        let mut codex = named("codex");
        codex.oauth.as_mut().unwrap().token_url = url.clone();
        let (cflow, _) = start(&codex, "codex-1", 99).unwrap();
        let held = exchange(&client, &codex, &cflow, "ac_1", 1_000).await.unwrap();
        assert_eq!(held.account_id.as_deref(), Some("acct-42"), "the id token names the ChatGPT account");
        assert_eq!(held.expires_at, Some(1_000 + 3_600_000));
        let refused = exchange(&client, &codex, &cflow, "ac_2", 1_000).await.unwrap_err();
        assert!(refused.contains("refresh token") && refused.contains("ChatGPT"), "{refused}");
        let bodies = seen.await.unwrap();
        let first: Value = serde_json::from_str(&bodies[0]).expect("Claude's trade is JSON");
        assert_eq!(first["grant_type"], "authorization_code");
        assert_eq!(first["code"], "abc");
        assert_eq!(first["state"], flow.state.as_str());
        assert_eq!(first["code_verifier"], flow.verifier.as_str());
        assert_eq!(first["redirect_uri"], "https://console.anthropic.com/oauth/code/callback");
        assert!(bodies[1].starts_with("grant_type=authorization_code&"), "Codex's is a form: {}", bodies[1]);
        assert!(bodies[1].contains(&format!("code_verifier={}", cflow.verifier)) && !bodies[1].contains("state="));
        assert!(bodies[1].contains("redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback"));
    }

    #[tokio::test]
    async fn a_device_code_sign_in_is_started_polled_slowed_finished_and_refused_by_the_provider() {
        use crate::signed_in::tests::endpoint;
        let (url, seen) = endpoint(vec![
            (200, r#"{"device_code":"dev-secret-123","user_code":"ABCD-EFGH","verification_uri":"https://provider.example/device","verification_uri_complete":"https://provider.example/device?user_code=ABCD-EFGH","interval":1,"expires_in":600}"#),
            (400, r#"{"error":"authorization_pending"}"#),
            (400, r#"{"error":"slow_down"}"#),
            (200, r#"{"access_token":"dev-access","refresh_token":"dev-refresh","expires_in":3600}"#),
            (400, r#"{"error":"access_denied"}"#),
            (400, r#"{"error":"expired_token"}"#),
            (503, "down for a moment"),
            (200, r#"{"device_code":"d","user_code":"u","verification_uri":"http://provider.example/device"}"#),
        ])
        .await;
        let client = crate::decisions::https(&[]).unwrap();
        let mut d = named("google-antigravity");
        let oauth = d.oauth.as_mut().unwrap();
        oauth.token_url = url.clone();
        oauth.device = Some(crate::providers::DeviceOAuth { authorization_url: url.replace("/token", "/device"), ..Default::default() });
        assert!(offers_device(&d) && offers_browser(&d));
        let started = device_start(&client, &d).await.unwrap();
        assert_eq!(started.user_code, "ABCD-EFGH");
        assert_eq!(started.verification_uri_complete.as_deref(), Some("https://provider.example/device?user_code=ABCD-EFGH"));
        assert_eq!(started.interval_s, POLL_LEAST_S, "never polled faster than the least wait");
        assert!(!format!("{started:?}").contains("dev-secret-123"));
        let flow = device_flow(&d, "acct", &started, 99).unwrap();
        assert_eq!(flow.device_code.as_deref(), Some("dev-secret-123"));
        assert!(!format!("{flow:?}").contains("dev-secret-123"), "the device code is never in Debug");
        assert!(matches!(device_poll(&client, &d, "dev-secret-123", 1_000).await, DevicePoll::Pending));
        let slow = device_poll(&client, &d, "dev-secret-123", 1_000).await;
        assert!(matches!(slow, DevicePoll::SlowDown));
        assert_eq!(next_interval(2, &slow), 7);
        assert_eq!(next_interval(58, &slow), POLL_MOST_S);
        match device_poll(&client, &d, "dev-secret-123", 1_000).await {
            DevicePoll::Done(held) => {
                assert_eq!((held.access.as_str(), held.refresh.as_deref(), held.expires_at), ("dev-access", Some("dev-refresh"), Some(1_000 + 3_600_000)));
                assert_eq!(held.provider.as_deref(), Some("google-antigravity"));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(device_poll(&client, &d, "x", 1).await, DevicePoll::Failed(why) if why.contains("turned down")));
        assert!(matches!(device_poll(&client, &d, "x", 1).await, DevicePoll::Failed(why) if why.contains("expired")));
        assert!(matches!(device_poll(&client, &d, "x", 1).await, DevicePoll::Later(_)), "a hiccup is polled again");
        assert!(device_start(&client, &d).await.unwrap_err().contains("HTTPS"), "a page that is not HTTPS is never opened");
        let bodies = seen.await.unwrap();
        assert!(bodies[0].contains("client_id=") && bodies[0].contains("scope="), "{}", bodies[0]);
        assert!(bodies[1].contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code"), "{}", bodies[1]);
        assert!(bodies[1].contains("device_code=dev-secret-123"));
    }

    fn opencode_at(base: &str) -> Descriptor {
        let mut d = named("opencode");
        let oauth = d.oauth.as_mut().unwrap();
        oauth.token_url = format!("{base}/console/auth/device/token");
        oauth.userinfo_url = Some(format!("{base}/console/api/user"));
        oauth.device.as_mut().unwrap().authorization_url = format!("{base}/console/auth/device/code");
        d
    }

    #[test]
    fn opencode_signs_in_with_a_code_at_its_console_as_json() {
        let d = named("opencode");
        assert!(offers_device(&d) && !offers_browser(&d));
        assert_eq!(d.public()["sign_in_ways"], serde_json::json!(["device"]));
        let device = d.oauth.as_ref().unwrap().device.clone().unwrap();
        assert_eq!(device.body, crate::signed_in::Body::Json);
        assert_eq!(device.extra.get("supports_org_scope"), Some(&serde_json::json!(true)), "a JSON boolean, not the string");
        assert_eq!(d.sign_in_user_agent().as_deref(), Some("opencode/2.0.22"));
        assert!(d.renews() && d.mint_url().is_none());
        // Muse Code's names its own too: Meta's sign-in refuses a call without one.
        assert_eq!(named("muse").sign_in_user_agent().as_deref(), Some("muse-code/1.4.28"));
        // No other provider's sign-in calls change: none sends a user agent.
        for other in ["claude", "codex", "google-antigravity"] {
            assert_eq!(named(other).sign_in_user_agent(), None, "{other}");
        }
    }

    #[test]
    fn a_device_page_given_as_a_path_is_on_the_providers_origin_and_https_alone() {
        let at = "https://opencode.ai/console/auth/device/code";
        assert_eq!(page_of("/console/device", at).as_deref(), Some("https://opencode.ai/console/device"));
        assert_eq!(page_of("/console/device?user_code=ABCD-EFGH&client_id=opencode-cli", at).as_deref(), Some("https://opencode.ai/console/device?user_code=ABCD-EFGH&client_id=opencode-cli"));
        assert_eq!(page_of("https://opencode.ai/console/device", at).as_deref(), Some("https://opencode.ai/console/device"));
        // Protocol-relative: another host. Never.
        assert_eq!(page_of("//evil.example/console/device", at), None);
        assert_eq!(page_of("/\\evil.example/console/device", at), None);
        // Plain HTTP, whether given or by the origin it was asked at.
        assert_eq!(page_of("http://opencode.ai/console/device", at), None);
        assert_eq!(page_of("/console/device", "http://127.0.0.1:9/console/auth/device/code"), None);
        assert_eq!(page_of("https://user@opencode.ai/device", at), None);
        assert_eq!(page_of("device", at), None, "a bare word is no page");
    }

    #[test]
    fn a_userinfo_names_alt_json_only_at_google() {
        assert_eq!(userinfo_address("https://www.googleapis.com/oauth2/v2/userinfo"), "https://www.googleapis.com/oauth2/v2/userinfo?alt=json");
        assert_eq!(userinfo_address("https://opencode.ai/console/api/user"), "https://opencode.ai/console/api/user");
        assert_eq!(userinfo_address("https://www.googleapis.com/oauth2/v2/userinfo?alt=json"), "https://www.googleapis.com/oauth2/v2/userinfo?alt=json");
        assert_eq!(userinfo_address("https://evilgoogleapis.com/u"), "https://evilgoogleapis.com/u");
    }

    /// OpenCode's console, stood in for: a device code asked for as JSON
    /// (`supports_org_scope: true`), polled as JSON until approved, its
    /// `org_id` kept, the person read with no `?alt=json`, every call with
    /// OpenCode's user agent; then renewed as JSON, its refresh token
    /// turned over and its org kept, until the console refuses it.
    #[tokio::test]
    async fn opencodes_device_sign_in_is_asked_polled_and_renewed_as_json_with_its_user_agent() {
        use serde_json::json;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let polls = std::sync::Arc::new(AtomicUsize::new(0));
        let renewals = std::sync::Arc::new(AtomicUsize::new(0));
        let (p, r) = (polls.clone(), renewals.clone());
        let (base, seen) = crate::cloudcode::tests::fake(move |s| match s.path.as_str() {
            "/console/auth/device/code" => (200, json!({ "device_code": "dc-secret", "user_code": "ABCD-EFGH", "verification_uri": "https://opencode.ai/console/device", "verification_uri_complete": "https://opencode.ai/console/device?user_code=ABCD-EFGH&client_id=opencode-cli", "expires_in": 600, "interval": 5 }).to_string()),
            "/console/auth/device/token" if s.body.contains("device_code") => match p.fetch_add(1, Ordering::SeqCst) {
                0 => (400, json!({ "error": "authorization_pending" }).to_string()),
                _ => (200, json!({ "access_token": "oc-access-1", "refresh_token": "oc-refresh-1", "token_type": "Bearer", "expires_in": 2591999, "org_id": "org_01ABC" }).to_string()),
            },
            "/console/auth/device/token" => match r.fetch_add(1, Ordering::SeqCst) {
                0 => (200, json!({ "access_token": "oc-access-2", "refresh_token": "oc-refresh-2", "token_type": "Bearer", "expires_in": 2591999 }).to_string()),
                _ => (400, json!({ "error": "invalid_grant" }).to_string()),
            },
            "/console/api/user" => (200, json!({ "id": "usr_01XYZ", "email": "person@example.com" }).to_string()),
            _ => (404, "{}".into()),
        })
        .await;
        let d = opencode_at(&base);
        let client = crate::decisions::https(&[]).unwrap();
        let started = device_start(&client, &d).await.unwrap();
        assert_eq!((started.user_code.as_str(), started.interval_s, started.expires_in_s), ("ABCD-EFGH", 5, 600));
        assert_eq!(started.verification_uri, "https://opencode.ai/console/device");
        assert_eq!(started.verification_uri_complete.as_deref(), Some("https://opencode.ai/console/device?user_code=ABCD-EFGH&client_id=opencode-cli"));
        assert!(matches!(device_poll(&client, &d, &started.device_code, 1_000).await, DevicePoll::Pending));
        let DevicePoll::Done(held) = device_poll(&client, &d, &started.device_code, 1_000).await else { panic!("approved") };
        assert_eq!((held.access.as_str(), held.refresh.as_deref(), held.expires_at), ("oc-access-1", Some("oc-refresh-1"), Some(1_000 + 2_591_999_000)));
        assert_eq!(held.account_id.as_deref(), Some("org_01ABC"), "the org it acts for");
        assert_eq!((held.provider.as_deref(), held.client_id.as_deref(), held.body), (Some("opencode"), Some("opencode-cli"), crate::signed_in::Body::Json));
        assert!(held.renewable() && held.id_token.is_none());
        let id = userinfo(&client, &d, &held.access).await.unwrap();
        assert_eq!(id, "usr_01XYZ");
        assert!(!held.to_secret().contains("person@example.com"), "never the email");
        // Renewed as JSON, its refresh token turned over, its org kept.
        let renewer = crate::signed_in::Renewer::new(Vec::new());
        let renewed = renewer.renew(&held, 2_000).await.unwrap();
        assert_eq!((renewed.access.as_str(), renewed.refresh.as_deref(), renewed.account_id.as_deref()), ("oc-access-2", Some("oc-refresh-2"), Some("org_01ABC")));
        // The rotated one used already: refused for good, signed in again.
        assert!(matches!(renewer.renew(&held, 3_000).await, Err(crate::signed_in::Unrenewed::Refused(why)) if why.contains("invalid_grant")));
        let seen = seen.lock().unwrap();
        assert!(seen.iter().all(|s| s.header("user-agent") == Some("opencode/2.0.22")), "every call to the console names OpenCode's user agent");
        let start = seen.iter().find(|s| s.path == "/console/auth/device/code").unwrap();
        assert_eq!(start.header("content-type"), Some("application/json"));
        assert_eq!(serde_json::from_str::<Value>(&start.body).unwrap(), json!({ "client_id": "opencode-cli", "supports_org_scope": true }));
        let polled: Vec<Value> = seen.iter().filter(|s| s.path == "/console/auth/device/token" && s.body.contains("device_code")).map(|s| serde_json::from_str(&s.body).unwrap()).collect();
        assert_eq!(polled[0], json!({ "grant_type": "urn:ietf:params:oauth:grant-type:device_code", "device_code": "dc-secret", "client_id": "opencode-cli" }));
        let renewal = seen.iter().find(|s| s.path == "/console/auth/device/token" && s.body.contains("refresh_token")).unwrap();
        assert_eq!(renewal.header("content-type"), Some("application/json"));
        assert_eq!(serde_json::from_str::<Value>(&renewal.body).unwrap(), json!({ "grant_type": "refresh_token", "refresh_token": "oc-refresh-1", "client_id": "opencode-cli" }));
        let user = seen.iter().find(|s| s.path.starts_with("/console/api/user")).unwrap();
        assert_eq!(user.path, "/console/api/user", "no `?alt=json` at OpenCode");
        assert_eq!(user.header("authorization"), Some("Bearer oc-access-1"));
    }

    /// A provider's answer, or its mint's, past what is read of one is said
    /// to be too long, never to have broken off; one that did break off is
    /// still said so.
    #[tokio::test]
    async fn an_answer_too_long_is_told_from_one_broken_off() {
        use crate::remote_mcp::failure;
        use crate::signed_in::tests::{breaking, endpoint};
        let client = crate::decisions::https(&[]).unwrap();
        let ask = |url: &str| hyper::Request::get(url).body(Full::new(Bytes::new())).unwrap();
        let at = |url: &str| shown(&url.parse().unwrap());
        let (url, _answering) = endpoint(vec![(200, leak(" ".repeat(1024))), (200, leak(" ".repeat(1025)))]).await;
        assert_eq!(call_capped(&client, ask(&url), WITHIN, 1024).await.map(|(status, body)| (status, body.len())), Ok((200, 1024)), "to the byte");
        assert_eq!(call_capped(&client, ask(&url), WITHIN, 1024).await, Err(failure::too_long(&at(&url), 1024)));
        let url = breaking().await;
        assert_eq!(call(&client, ask(&url), WITHIN).await, Err(failure::broke_off(&at(&url))));

        let mint = |url: &str| {
            let mut d = named("muse");
            d.oauth.as_mut().unwrap().mint_url = Some(url.to_owned());
            let client = &client;
            async move {
                match mint_key(client, &d, "access-1", b"secret", 0).await {
                    Err(Unminted::Later(why)) => why,
                    _ => panic!("for now"),
                }
            }
        };
        let (url, _answering) = endpoint(vec![(200, leak(" ".repeat(MINT_MOST + 1)))]).await;
        assert_eq!(mint(&url).await, failure::too_long(&token_address(&url).unwrap(), MINT_MOST));
        let url = breaking().await;
        assert_eq!(mint(&url).await, failure::broke_off(&token_address(&url).unwrap()));
    }

    fn muse_at(base: &str) -> Descriptor {
        let mut d = named("muse");
        let oauth = d.oauth.as_mut().unwrap();
        oauth.token_url = format!("{base}/oidc/device/token/");
        oauth.device.as_mut().unwrap().authorization_url = format!("{base}/oidc/device/authorization/");
        oauth.mint_url = Some(format!("{base}/muse-code/key"));
        d
    }

    /// Muse Code's sign-in, end to end against a Meta that, like the real
    /// one, sends a call with no user agent to its "unsupported browser"
    /// page: a code asked for and polled as a form, then a key minted, each
    /// call naming Muse Code's own user agent; the key kept, never the email.
    #[tokio::test]
    async fn muse_codes_device_sign_in_and_mint_name_its_user_agent_at_meta() {
        use serde_json::json;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let polls = std::sync::Arc::new(AtomicUsize::new(0));
        let p = polls.clone();
        let (base, seen) = crate::cloudcode::tests::fake(move |s| {
            if s.header("user-agent").is_none() {
                return (302, String::new());
            }
            match s.path.as_str() {
                "/oidc/device/authorization/" => (200, json!({ "device_code": "dc-meta-secret", "user_code": "WXYZ-1234", "verification_uri": "https://auth.meta.com/device", "verification_uri_complete": "https://auth.meta.com/device?user_code=WXYZ-1234", "expires_in": 600, "interval": 1 }).to_string()),
                "/oidc/device/token/" => match p.fetch_add(1, Ordering::SeqCst) {
                    0 => (400, json!({ "error": "authorization_pending" }).to_string()),
                    _ => (200, json!({ "access_token": "meta-access-1", "refresh_token": "never-kept", "token_type": "Bearer", "expires_in": 3600 }).to_string()),
                },
                "/muse-code/key" => (200, json!({ "api_key": "mc-key-123", "base_url": "https://api.meta.ai/v1", "subs_tier_id": "pro", "subs_tier_name": "Pro", "is_subs_active": true, "expires_in": 86400, "user_email": "Person@Example.com" }).to_string()),
                _ => (404, "{}".into()),
            }
        })
        .await;
        let d = muse_at(&base);
        let client = crate::decisions::https(&[]).unwrap();
        let started = device_start(&client, &d).await.unwrap();
        assert_eq!((started.user_code.as_str(), started.expires_in_s), ("WXYZ-1234", 600));
        assert_eq!(started.verification_uri_complete.as_deref(), Some("https://auth.meta.com/device?user_code=WXYZ-1234"));
        assert!(matches!(device_poll(&client, &d, &started.device_code, 1_000).await, DevicePoll::Pending));
        let DevicePoll::Done(held) = device_poll(&client, &d, &started.device_code, 1_000).await else { panic!("approved") };
        assert_eq!((held.access.as_str(), held.refresh.as_deref(), held.expires_at), ("meta-access-1", None, Some(1_000 + 3_600_000)));
        assert_eq!(held.provider.as_deref(), Some("muse"));
        let secret = b"hub-person-secret";
        let minted = mint_key(&client, &d, &held.access, secret, 2_000).await.unwrap();
        assert_eq!((minted.api_key.as_str(), minted.base_url.as_str()), ("mc-key-123", "https://api.meta.ai/v1"));
        assert_eq!((minted.tier.as_deref(), minted.tier_name.as_deref(), minted.paid), (Some("pro"), Some("Pro"), Some(true)));
        assert_eq!(minted.expires_at, Some(2_000 + 86_400_000));
        assert_eq!(minted.person.as_deref(), Some(person_key("muse", "person@example.com", secret).as_str()));
        let shown = format!("{minted:?}");
        assert!(!shown.contains("mc-key-123") && !shown.to_ascii_lowercase().contains("person@example.com"), "{shown}");
        // Without its user agent, Meta's answer is a redirect: the sign-in is not started.
        let mut bare = d.clone();
        bare.oauth.as_mut().unwrap().send_user_agent = false;
        assert_eq!(bare.sign_in_user_agent(), None);
        let refused = device_start(&client, &bare).await.unwrap_err();
        assert!(refused.contains("302"), "{refused}");
        let seen = seen.lock().unwrap();
        let (called, last) = seen.split_at(seen.len() - 1);
        assert_eq!(called.len(), 4, "a start, two polls and a mint");
        assert!(called.iter().all(|s| s.header("user-agent") == Some("muse-code/1.4.28")), "every call to Meta names Muse Code's user agent");
        assert_eq!((last[0].path.as_str(), last[0].header("user-agent")), ("/oidc/device/authorization/", None));
        let start = &called[0];
        assert_eq!(start.path, "/oidc/device/authorization/");
        assert_eq!(start.header("content-type"), Some("application/x-www-form-urlencoded"));
        assert_eq!(start.body, "client_id=1031625952748946", "no scope: Meta's names none");
        for poll in &called[1..3] {
            assert_eq!(poll.path, "/oidc/device/token/");
            assert_eq!(poll.header("content-type"), Some("application/x-www-form-urlencoded"));
            assert!(poll.body.contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code") && poll.body.contains("device_code=dc-meta-secret") && poll.body.contains("client_id=1031625952748946"), "{}", poll.body);
        }
        let mint = &called[3];
        assert_eq!(mint.path, "/muse-code/key");
        assert_eq!(mint.header("authorization"), Some("Bearer meta-access-1"));
        assert_eq!(mint.header("x-api-version"), Some("1.0.0"));
        assert_eq!(mint.header("content-type"), Some("application/json"));
        assert_eq!(mint.header("accept"), Some("application/json"));
        assert_eq!(serde_json::from_str::<Value>(&mint.body).unwrap(), json!({ "onboard": false }));
    }

    #[test]
    fn a_renewal_that_names_no_org_keeps_the_one_it_had() {
        let d = named("opencode");
        let held = held_of("https://opencode.ai/console/auth/device/token", br#"{"access_token":"a","refresh_token":"r","expires_in":60,"org_id":"org_1"}"#, &d, 0).unwrap();
        assert_eq!(held.account_id.as_deref(), Some("org_1"));
        let codex = named("codex");
        assert!(d.names_orgs() && !codex.names_orgs());
        let held = held_of("https://auth.openai.com/oauth/token", br#"{"access_token":"a","refresh_token":"r","expires_in":60}"#, &codex, 0).unwrap();
        assert_eq!(held.account_id, None, "no org named: none made up");
        // Another provider's answer is never read for an org: Codex's
        // ChatGPT account, from its id token, stands.
        let id_token = format!("{}.{}.sig", base64url(br#"{"alg":"none"}"#), base64url(serde_json::json!({ "https://api.openai.com/auth": { "chatgpt_account_id": "acct-42" } }).to_string().as_bytes()));
        let answer = format!(r#"{{"access_token":"a","refresh_token":"r","id_token":"{id_token}","org_id":"org_evil"}}"#);
        let held = held_of("https://auth.openai.com/oauth/token", answer.as_bytes(), &codex, 0).unwrap();
        assert_eq!(held.account_id.as_deref(), Some("acct-42"));
    }

    /// HMAC-SHA256 against RFC 4231's own test cases 1, 2 and 6 (a key
    /// longer than a block is hashed first).
    #[test]
    fn hmac_sha256_gives_rfc_4231s_answers() {
        let hex = |bytes: [u8; 32]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(hex(hmac_sha256(&[0x0b; 20], b"Hi There")), "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7");
        assert_eq!(hex(hmac_sha256(b"Jefe", b"what do ya want for nothing?")), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
        assert_eq!(hex(hmac_sha256(&[0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First")), "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54");
    }

    /// The hub's person key is its own, random, kept, and the same when
    /// asked again; letting the relay seed go never changes it.
    #[test]
    fn the_person_key_is_the_hubs_own_and_kept() {
        let dir = std::env::temp_dir().join(format!("pill-hub-person-key-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = crate::keys::Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let first = person_secret(&keys).unwrap();
        assert_ne!(*first, [0u8; 32]);
        assert_eq!(*person_secret(&keys).unwrap(), *first);
        let _ = keys.relay_identity_seed().unwrap();
        keys.clear_relay_identity().unwrap();
        assert_eq!(*person_secret(&keys).unwrap(), *first, "the relay seed is no part of it");
        assert!(keys.secret_names().iter().all(|(name, _)| !name.contains("person")), "never among the secrets members see");
        drop(keys);
        let again = crate::keys::Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        assert_eq!(*person_secret(&again).unwrap(), *first, "kept in keys.db");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn muse() -> std::sync::Arc<Descriptor> {
        crate::providers::registry().find("muse").unwrap()
    }

    fn jwt(claims: &str) -> String {
        format!("eyJhbGciOiJub25lIn0.{}.sig", base64url(claims.as_bytes()))
    }

    #[test]
    fn metas_device_answer_is_taken_with_no_refresh_token_and_any_it_gives_is_dropped() {
        let d = muse();
        let answer = br#"{"access_token":"meta-oidc","expires_in":3600}"#;
        let held = held_of("https://auth.meta.com/oidc/device/token/", answer, &d, 1_000).unwrap();
        assert_eq!((held.access.as_str(), held.refresh.as_deref(), held.expires_at), ("meta-oidc", None, Some(1_000 + 3_600_000)));
        assert!(!held.renewable() && held.account_key.is_none() && held.api_key.is_none());
        // A refresh token Meta gives anyway is never kept, and the id token's
        // `sub` (never an email) says who it is.
        let given = format!(r#"{{"access_token":"meta-oidc","refresh_token":"never-kept","id_token":"{}"}}"#, jwt(r#"{"sub":"meta-person-1","email":"p@example.com"}"#));
        let held = held_of("https://auth.meta.com/oidc/device/token/", given.as_bytes(), &d, 1_000).unwrap();
        assert_eq!(held.refresh, None);
        assert_eq!(held.account_key, Some(account_key("muse", "meta-person-1")));
        assert!(held.id_token.is_none());
        let kept = held.to_secret();
        assert!(!kept.contains("never-kept") && !kept.contains("p@example.com"), "{kept}");
        // Every other provider still wants its refresh token.
        let google = descriptor();
        assert!(held_of("https://oauth2.googleapis.com/token", br#"{"access_token":"ya29.a"}"#, &google, 1_000).is_err());
    }

    #[test]
    fn a_mint_keeps_the_key_and_its_meta_base_url_and_nothing_of_the_person() {
        let d = muse();
        let secret = [7u8; 32];
        let answer = br#"{"api_key":"mk-1","base_url":"https://api.meta.ai/v1","user_full_name":"A Person","user_email":"Person@Example.com ","user_avatar_url":"https://x/a.png","is_subs_active":true,"subs_tier_id":"pro","subs_tier_name":"Muse Pro","require_payment":false}"#;
        let minted = minted_of(&d, "https://api.meta.ai/muse-code/key", 200, answer, &secret, 5).unwrap();
        assert_eq!((minted.api_key.as_str(), minted.base_url.as_str()), ("mk-1", "https://api.meta.ai/v1"));
        assert_eq!((minted.tier.as_deref(), minted.tier_name.as_deref(), minted.paid), (Some("pro"), Some("Muse Pro"), Some(true)));
        // A keyed digest of the email, the same however it is written, and
        // never the email or a plain hash of it.
        let person = minted.person.clone().unwrap();
        assert_eq!(Some(person.clone()), minted_of(&d, "x", 200, br#"{"api_key":"k","user_email":"person@example.com"}"#, &secret, 5).unwrap().person);
        assert_ne!(person, account_key("muse", "person@example.com"));
        assert_ne!(Some(person), minted_of(&d, "x", 200, br#"{"api_key":"k","user_email":"person@example.com"}"#, &[8u8; 32], 5).unwrap().person, "keyed by the hub's secret");
        let shown = format!("{minted:?}");
        assert!(!shown.contains("mk-1") && !shown.contains("Person") && !shown.contains("avatar"), "{shown}");
        let mut held = Held::token("meta-oidc".into());
        held.take_minted(&minted, 5);
        let kept = held.to_secret();
        assert!(kept.contains("mk-1") && !kept.to_lowercase().contains("person") && !kept.contains("a.png"), "{kept}");
        assert!(!format!("{held:?}").contains("mk-1"));
        // No base URL named: its own address's `/v1`.
        assert_eq!(minted_of(&d, "x", 200, br#"{"api_key":"k"}"#, &secret, 5).unwrap().base_url, "https://api.meta.ai/v1");
    }

    #[test]
    fn a_mint_refused_or_off_metas_hosts_keeps_nothing() {
        let d = muse();
        let s = [1u8; 32];
        assert!(matches!(minted_of(&d, "x", 401, b"{}", &s, 0), Err(Unminted::Refused(_))));
        assert!(matches!(minted_of(&d, "x", 403, b"{}", &s, 0), Err(Unminted::Refused(_))));
        assert!(matches!(minted_of(&d, "x", 503, b"{}", &s, 0), Err(Unminted::Later(_))));
        assert!(matches!(minted_of(&d, "x", 404, b"{}", &s, 0), Err(Unminted::Later(_))));
        assert!(matches!(minted_of(&d, "x", 408, b"{}", &s, 0), Err(Unminted::Later(_))));
        assert_eq!(minted_of(&d, "x", 402, b"{}", &s, 0), Err(Unminted::Plan("This Meta account has no Muse plan that issues an API key: check the account at Meta".into())));
        // An absurd lapse is pinned, never overflowing.
        assert_eq!(minted_of(&d, "x", 200, br#"{"api_key":"k","expires_in":9223372036854775807}"#, &s, 1_000).unwrap().expires_at, Some(i64::MAX));
        assert!(matches!(minted_of(&d, "x", 200, b"not json", &s, 0), Err(Unminted::Later(_))));
        assert!(matches!(minted_of(&d, "x", 200, br#"{"api_key":"k","base_url":"https://evil.example/v1"}"#, &s, 0), Err(Unminted::Refused(_))));
        // A payment wanted: its page shown only where it is Meta's own.
        let Err(Unminted::Plan(why)) = minted_of(&d, "x", 200, br#"{"require_payment":true,"action_url":"https://www.meta.ai/pay"}"#, &s, 0) else { panic!() };
        assert!(why.contains("https://www.meta.ai/pay"), "{why}");
        let Err(Unminted::Plan(why)) = minted_of(&d, "x", 200, br#"{"require_payment":true,"action_url":"https://evil.example/meta.ai"}"#, &s, 0) else { panic!() };
        assert!(!why.contains("evil"), "{why}");
        // A lapse the answer names is kept.
        assert_eq!(minted_of(&d, "x", 200, br#"{"api_key":"k","expires_in":60}"#, &s, 1_000).unwrap().expires_at, Some(61_000));
    }
}
