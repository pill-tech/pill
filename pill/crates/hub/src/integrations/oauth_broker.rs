//! A program's sign-in whose vendor takes confidential clients alone
//! (`auth.oauth.broker_url`: QuickBooks Online), run by the hub beside the
//! others ([`super::oauth_pkce`]) with no client secret on this machine.
//!
//! - **The broker** (`https://oauth.pill.dev/intuit`) keeps the client's
//!   secret and nothing else. The hub asks it for the client's id
//!   (`GET /client`), and has it trade the code (`POST /token`), renew
//!   (`POST /refresh`) and revoke (`POST /revoke`): each a small JSON body,
//!   answered with the vendor's own status and JSON.
//! - **The return.** The vendor sends the browser back to the broker's one
//!   registered address, and the broker sends it on to the hub's own, which
//!   the `state` carries ([`state_with`]). The whole `state` is held in
//!   constant time to the one sent, so a changed address is another sign-in.
//!   The broker sends on to the browser's own machine alone
//!   ([`broker_return`]): a hub opened at any other address has the return
//!   pasted back.
//! - **The endpoints** come from the vendor's discovery document, each held
//!   to a host the manifest's `permissions.network` names ([`endpoints_of`]).
//! - **Renewal.** Only `invalid_grant` ends such a sign-in: a client the
//!   vendor refuses is the broker's trouble, and never signs a member out.
//! - **Let go.** A sign-in no longer kept is revoked at the vendor
//!   ([`spawn_revokes`]): its profile removed, its level lowered, its
//!   integration disconnected, another company signed in to in its place, or
//!   a sign-in granted and then stopped. Signing in again to the same company
//!   revokes nothing.
//! - **Support.** The vendor's own request id (`intuit_tid`) is said in the
//!   hub's log and in errors ([`trace_of`]); a token, a code, a secret or a
//!   company id never is.
//!
//! For a hub of a developer's own, the environment gives another broker or a
//! client held here ([`Overrides`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Weak;
use std::time::Duration;

use pill_plugin::integration::{check_runtime_public_https, whole_placeholder, AuthWay, IntegrationManifest, IntegrationOauth, OauthRedirect};
use pill_proto::IntegrationProfileRow;
use serde_json::{json, Value};

use super::oauth_pkce::{paste_redirect, read_granted, redirect_for, Granted};
use crate::remote_mcp::{base64_standard, percent_decode, HttpRequest, HttpResponse, LoopbackTransport, RemoteMcpTokenStore, RemoteMcpTokens, Transport};
use crate::remote_mcp_oauth::{callback_redirect, CallbackMode};
use crate::way_in::WayIn;

/// What a `state` that carries the hub's address begins with.
pub const STATE_PREFIX: &str = "pill1.";
/// The broker's client used where a way names none (`broker_env`).
pub const DEFAULT_ENV: &str = "production";
/// The headers a vendor says a request's own id in.
const TRACE_HEADERS: [&str; 2] = ["intuit_tid", "x-intuit-tid"];
/// How long a discovery document is used before it is read again.
pub const DISCOVERY_FOR: Duration = Duration::from_secs(60 * 60);
/// The longest discovery document or client answer read.
const ANSWER_MOST: usize = 64 * 1024;
/// How long the broker is given to trade a code or renew a sign-in: it may
/// take 15 s to read the vendor's discovery document and 15 s more for the
/// tokens. Given up on sooner, a refresh token rotated meanwhile would be
/// lost, and the member signed out at the next renewal.
pub const BROKER_WITHIN: Duration = Duration::from_secs(60);
/// How long each try to revoke waits first.
const REVOKE_TRIES: [Duration; 4] = [Duration::ZERO, Duration::from_secs(5), Duration::from_secs(30), Duration::from_secs(120)];

/// What a confidential sign-in keeps beside its tokens, to renew, hand over
/// and revoke it.
#[derive(Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Confidential {
    /// The broker that holds its client; none: the client is held here
    /// ([`Overrides`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broker: Option<String>,
    /// Which of the vendor's environments it signed in to.
    pub env: String,
    /// Where a client held here revokes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoke_url: Option<String>,
    /// What its return handed over (`QBO_REALM_ID`), by variable.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
}

impl std::fmt::Debug for Confidential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Confidential").field("broker", &self.broker).field("env", &self.env).field("params", &self.params.keys().collect::<Vec<_>>()).finish_non_exhaustive()
    }
}

// ------------------------------------------------------------- overrides

/// The variables that give an integration another broker or client, by their
/// prefix.
const OVERRIDES: &[(&str, &str)] = &[("quickbooks", "PILL_QBO")];

/// What the hub's own environment says of a brokered sign-in, for a
/// developer's hub: `<prefix>_BROKER_URL`, or a client held here
/// (`_CLIENT_ID` and `_CLIENT_SECRET`, for `_ENV` alone where given), and
/// the `_REDIRECT_URI` either is registered with. Its `Debug` shows no secret.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Overrides {
    pub broker: Option<String>,
    pub client: Option<(String, String)>,
    pub redirect: Option<String>,
    pub env: Option<String>,
}

impl std::fmt::Debug for Overrides {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Overrides").field("broker", &self.broker).field("client", &self.client.as_ref().map(|(id, _)| id)).field("redirect", &self.redirect).field("env", &self.env).finish()
    }
}

/// An `https://` address of a public host, or `http://` on this machine, with
/// no query or fragment: a path is put after the broker's.
fn own_address(field: &str, url: &str) -> Result<(), String> {
    if url.contains(['?', '#']) {
        return Err(format!("{field} is a plain address: no query or fragment"));
    }
    if LoopbackTransport::takes(url) {
        return Ok(());
    }
    check_runtime_public_https(field, url)
}

impl Overrides {
    pub fn read(integration: &str, var: impl Fn(&str) -> Option<String>) -> Result<Overrides, String> {
        let Some((_, prefix)) = OVERRIDES.iter().find(|(id, _)| *id == integration) else { return Ok(Overrides::default()) };
        let said = |name: &str| var(&format!("{prefix}_{name}")).map(|value| value.trim().to_owned()).filter(|value| !value.is_empty());
        let client = match (said("CLIENT_ID"), said("CLIENT_SECRET")) {
            (Some(id), Some(secret)) => Some((id, secret)),
            (None, None) => None,
            _ => return Err(format!("this hub is given one of {prefix}_CLIENT_ID and {prefix}_CLIENT_SECRET: give both or neither")),
        };
        let broker = said("BROKER_URL").map(|url| url.trim_end_matches('/').to_owned());
        let redirect = said("REDIRECT_URI");
        for (name, url) in [("BROKER_URL", &broker), ("REDIRECT_URI", &redirect)] {
            if let Some(url) = url {
                own_address(&format!("{prefix}_{name}"), url)?;
            }
        }
        Ok(Overrides { broker, client, redirect, env: said("ENV") })
    }
}

// ------------------------------------------------------------- requests

/// The id the vendor gave a request, as it may be said: its plain
/// characters alone.
pub fn trace_of(response: &HttpResponse) -> Option<String> {
    let said = TRACE_HEADERS.iter().find_map(|name| response.headers_named(name).next())?;
    let plain: String = said.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')).take(80).collect();
    (!plain.is_empty()).then_some(plain)
}

/// `what` with the vendor's id of its answer beside it, which is logged with
/// its status: never a body, a token or an address's query.
pub fn traced(what: &str, response: &HttpResponse) -> String {
    match trace_of(response) {
        Some(trace) => {
            eprintln!("pill-hub: oauth sign-in {what}: status={} intuit_tid={trace}", response.status);
            format!("{what} (intuit_tid {trace})")
        }
        None => what.to_owned(),
    }
}

/// Sends a request the way its address is reached: `http://` on this machine
/// (a developer's own broker) alone, else the hub's public HTTPS client.
async fn send(way: &WayIn, request: HttpRequest) -> Result<HttpResponse, String> {
    if request.url.starts_with("http://") {
        return LoopbackTransport.send(request).await;
    }
    way.remote_mcp_oauth.transport(&way.trusted)?.send(request).await
}

/// [`send`], given [`BROKER_WITHIN`]: for an answer that is lost for good if
/// it is not waited for.
async fn send_patiently(way: &WayIn, request: HttpRequest) -> Result<HttpResponse, String> {
    if request.url.starts_with("http://") {
        return LoopbackTransport.send_within(request, BROKER_WITHIN).await;
    }
    way.remote_mcp_oauth.patient_transport(&way.trusted)?.send(request).await
}

fn get(url: String) -> HttpRequest {
    HttpRequest { method: "GET", url, headers: vec![("accept".into(), "application/json".into())], body: Vec::new() }
}

fn post_json(url: String, body: &Value) -> HttpRequest {
    HttpRequest { method: "POST", url, headers: vec![("content-type".into(), "application/json".into()), ("accept".into(), "application/json".into())], body: body.to_string().into_bytes() }
}

fn read_json(response: &HttpResponse, what: &str) -> Result<Value, String> {
    if response.status != 200 {
        return Err(format!("{what} answered {}", response.status));
    }
    if response.body.len() > ANSWER_MOST {
        return Err(format!("{what} answered more than is read"));
    }
    serde_json::from_slice(&response.body).map_err(|_| format!("{what} answered with no JSON"))
}

// ------------------------------------------------------------- discovery

/// The vendor's endpoints, from its discovery document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoints {
    pub issuer: String,
    pub authorize: String,
    pub token: String,
    pub revoke: Option<String>,
}

/// A discovery document read: each endpoint a public `https://` address on a
/// host the manifest names, so a document changed on its way sends no code
/// or token elsewhere.
pub fn endpoints_of(document: &Value, manifest: &IntegrationManifest) -> Result<Endpoints, String> {
    let read = |key: &str| -> Result<Option<String>, String> {
        let Some(url) = document.get(key).and_then(Value::as_str) else { return Ok(None) };
        let what = format!("the sign-in server's {key}");
        check_runtime_public_https(&what, url)?;
        let host = url.strip_prefix("https://").and_then(|rest| rest.split(['/', '?', '#']).next()).unwrap_or_default().to_ascii_lowercase();
        if url.contains('#') || !manifest.permissions.allows(&host) {
            return Err(format!("{what} is on {host}, which {} does not name", manifest.name));
        }
        // The browser's page takes the sign-in's own parameters and no other:
        // one the document adds would go ahead of them, unchecked.
        if key == "authorization_endpoint" && url.contains('?') {
            return Err(format!("{what} has a query"));
        }
        Ok(Some(url.to_owned()))
    };
    let needs = |key: &str| read(key)?.ok_or_else(|| format!("the sign-in server names no {key}"));
    Ok(Endpoints { issuer: needs("issuer")?, authorize: needs("authorization_endpoint")?, token: needs("token_endpoint")?, revoke: read("revocation_endpoint")? })
}

/// The endpoints `url`'s document names, read at most once every
/// [`DISCOVERY_FOR`].
pub(crate) async fn discover(way: &WayIn, manifest: &IntegrationManifest, url: &str) -> Result<Endpoints, String> {
    let flows = &way.remote_mcp_oauth.cli;
    let document = match flows.discovered(url) {
        Some(document) => document,
        None => {
            let response = send(way, get(url.to_owned())).await.map_err(|why| format!("the sign-in server could not be reached: {why}"))?;
            read_json(&response, "the sign-in server's discovery document")?
        }
    };
    // Kept only once it reads well: a bad answer is asked for again.
    let endpoints = endpoints_of(&document, manifest)?;
    flows.keep_discovered(url, document);
    Ok(endpoints)
}

// ------------------------------------------------------------- the start

/// The environment a profile signs in to (`broker_env`), by its values: a
/// select's is one of its own options ([`AuthWay::check_select_value`]).
pub fn env_of(signs: &AuthWay<'_>, values: &BTreeMap<String, String>) -> Result<String, String> {
    let said = signs.oauth.and_then(|oauth| oauth.broker_env.as_deref()).unwrap_or(DEFAULT_ENV);
    let Some(name) = whole_placeholder(said) else { return Ok(said.to_owned()) };
    let Some(env) = values.get(&name) else { return Ok(DEFAULT_ENV.to_owned()) };
    signs.check_select_value(&name, env).map_err(|why| format!("auth.oauth.broker_env: {why}"))?;
    Ok(env.clone())
}

/// Whether the broker sends a browser on to `redirect` (one
/// [`callback_redirect`] made): the browser's own machine alone, on a port it
/// names. A code never goes to a host on a network, a relay's or a tailnet's
/// either: a hub reached there has the return pasted back.
pub fn broker_sends_to(redirect: &str) -> bool {
    let Some(authority) = redirect.strip_prefix("http://").and_then(|rest| rest.split('/').next()) else { return false };
    let Some((host, port)) = authority.rsplit_once(':') else { return false };
    // `:80` is not how a browser writes the address.
    matches!(host, "127.0.0.1" | "localhost" | "[::1]") && port != "80" && !port.starts_with('0')
}

/// Where the broker sends the browser on to, and how the sheet has it back.
pub fn broker_return(origin: Option<&str>) -> (CallbackMode, String) {
    match origin.map(callback_redirect) {
        Some(Ok(redirect)) if broker_sends_to(&redirect) => (CallbackMode::Hub, redirect),
        _ => (CallbackMode::Paste, paste_redirect()),
    }
}

/// The `state` that carries where the browser goes on to: a fresh `nonce`
/// and the address, as the broker reads them.
pub fn state_with(nonce: &str, back: &str) -> String {
    format!("{STATE_PREFIX}{}", crate::oauth::base64url(json!({ "n": nonce, "r": back }).to_string().as_bytes()))
}

/// What a sign-in starts with, brokered or a member's own.
pub(crate) struct Start {
    pub client_id: String,
    pub client_secret: Option<String>,
    pub state: String,
    /// The redirect the vendor is sent, and trades the code against.
    pub vendor_redirect: String,
    /// Where the browser ends up, and how it is had back.
    pub returns_to: String,
    pub mode: CallbackMode,
    /// How a brokered one is renewed; none for a member's own client.
    pub kept: Option<Confidential>,
}

/// The broker's client for `env`: its id, and the redirect it is registered
/// with, which must be `redirect`.
async fn client_of(way: &WayIn, broker: &str, env: &str, redirect: &str) -> Result<String, String> {
    let response = send(way, get(format!("{broker}/client?env={}", super::oauth_pkce::form(env)))).await.map_err(|why| format!("Pill's sign-in broker could not be reached: {why}"))?;
    let answer = read_json(&response, "Pill's sign-in broker")?;
    let id = answer.get("client_id").and_then(Value::as_str).unwrap_or_default();
    if !(8..=128).contains(&id.len()) || !id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')) {
        return Err("Pill's sign-in broker named no client".into());
    }
    if answer.get("redirect_uri").and_then(Value::as_str) != Some(redirect) {
        return Err("Pill's sign-in broker is registered with another address: update Pill, then retry".into());
    }
    Ok(id.to_owned())
}

/// Works out a brokered way's client, `state` and redirect: the broker's
/// client, or one this hub's environment gives.
pub(crate) async fn begin(way: &WayIn, integration: &str, signs: &AuthWay<'_>, endpoints: Option<&Endpoints>, values: &BTreeMap<String, String>, origin: Option<&str>, nonce: String) -> Result<Start, String> {
    let mut given = Overrides::read(integration, |name| std::env::var(name).ok())?;
    let oauth = signs.oauth.ok_or("auth.oauth is missing")?;
    let env = env_of(signs, values)?;
    let registered = oauth.redirect_uri.clone().ok_or("auth.oauth.redirect_uri is missing")?;
    if let Some(client) = given.client.take() {
        return own_client(client, given, env, &registered, endpoints, origin, nonce);
    }
    let broker = given.broker.or_else(|| oauth.broker_url.clone()).ok_or("auth.oauth.broker_url is missing")?;
    let redirect = given.redirect.unwrap_or(registered);
    let client_id = client_of(way, &broker, &env, &redirect).await?;
    let (mode, back) = broker_return(origin);
    let kept = Confidential { broker: Some(broker), env, ..Confidential::default() };
    Ok(Start { client_id, client_secret: None, state: state_with(&nonce, &back), vendor_redirect: redirect, returns_to: back, mode, kept: Some(kept) })
}

/// A start with a client held here ([`Overrides::client`]), asking no broker
/// for anything.
fn own_client((client_id, client_secret): (String, String), given: Overrides, env: String, registered: &str, endpoints: Option<&Endpoints>, origin: Option<&str>, nonce: String) -> Result<Start, String> {
    if let Some(only) = given.env.filter(|only| *only != env) {
        return Err(format!("this hub's own client signs in to {only} alone, and this profile names {env}"));
    }
    let (own_mode, own) = redirect_for(OauthRedirect::Auto, origin)?;
    let (state, vendor_redirect, returns_to, mode) = match given.redirect {
        // Through the broker's address all the same.
        Some(redirect) if redirect == registered => {
            let (mode, back) = broker_return(origin);
            (state_with(&nonce, &back), redirect, back, mode)
        }
        // Back to the hub itself, where the screen's own address is it; else
        // wherever it is, pasted back.
        Some(redirect) => {
            let mode = if own == redirect { own_mode } else { CallbackMode::Paste };
            (nonce, redirect.clone(), redirect, mode)
        }
        None => (nonce, own.clone(), own, own_mode),
    };
    let kept = Confidential { env, revoke_url: endpoints.and_then(|endpoints| endpoints.revoke.clone()), ..Confidential::default() };
    Ok(Start { client_id, client_secret: Some(client_secret), state, vendor_redirect, returns_to, mode, kept: Some(kept) })
}

/// What a return (already held to its sign-in) hands the program, by
/// variable: each parameter the way names, matched whole, one it needs never
/// missing. A refusal names the parameter, never its value.
pub fn params_of(returned: &str, oauth: &IntegrationOauth) -> Result<BTreeMap<String, String>, String> {
    let query = returned.trim().split_once('?').map(|(_, query)| query).unwrap_or_default();
    let query = query.split('#').next().unwrap_or_default();
    let mut out = BTreeMap::new();
    for (name, param) in &oauth.return_params {
        let mut every = query.split('&').filter_map(|pair| pair.split_once('=')).filter(|(key, _)| percent_decode(key) == *name).map(|(_, value)| percent_decode(value));
        let said = every.next().filter(|value| !value.is_empty());
        if every.next().is_some() {
            return Err(format!("the sign-in came back with its {name} twice: sign in again"));
        }
        match said {
            Some(value) if param.takes(&value) => {
                out.insert(param.env.clone(), value);
            }
            Some(_) => return Err(format!("the sign-in came back with a {name} that is not one: sign in again")),
            None if param.required => return Err(format!("the sign-in came back with no {name}: sign in again, and choose a company")),
            None => {}
        }
    }
    Ok(out)
}

// ------------------------------------------------------------- the tokens

async fn granted(way: &WayIn, url: String, body: &Value, what: &str) -> Result<Granted, String> {
    let response = send_patiently(way, post_json(url, body)).await.map_err(|why| format!("the sign-in broker could not be reached for the {what}: {why}"))?;
    read_granted(response.status, &response.body, &traced(what, &response))
}

/// Has the broker trade a code.
pub(crate) async fn trade(way: &WayIn, broker: &str, env: &str, code: &str, redirect: &str) -> Result<Granted, String> {
    granted(way, format!("{broker}/token"), &json!({ "code": code, "redirect_uri": redirect, "env": env }), "code").await
}

/// Has the broker renew a sign-in.
pub(crate) async fn renew(way: &WayIn, broker: &str, env: &str, kept: &RemoteMcpTokens) -> Result<Granted, String> {
    let token = kept.refresh_token.as_deref().ok_or("the sign-in keeps no refresh token: sign in again")?;
    granted(way, format!("{broker}/refresh"), &json!({ "refresh_token": token, "env": env }), "refresh token").await
}

// ------------------------------------------------------------- let go

/// The brokered sign-ins kept under `keys`, read before they are let go.
pub(crate) fn to_revoke(way: &WayIn, keys: &[String]) -> Vec<RemoteMcpTokens> {
    let store = RemoteMcpTokenStore::new(way.keys.clone());
    keys.iter().filter(|key| store.holds(key)).filter_map(|key| store.load(key)).map(|(tokens, _)| tokens).filter(|tokens| tokens.confidential.is_some()).collect()
}

/// Whether two sign-ins are to one company in one environment of the
/// vendor's.
pub(crate) fn same_company(a: &RemoteMcpTokens, b: &RemoteMcpTokens) -> bool {
    matches!((&a.confidential, &b.confidential), (Some(a), Some(b)) if a.env == b.env && a.params == b.params)
}

/// The keys of the sign-ins kept to the company `gone` was to.
async fn kept_to(way: &WayIn, gone: &RemoteMcpTokens) -> BTreeSet<String> {
    let Ok(rows) = way.record.read(|store| store.all::<IntegrationProfileRow>()).await else { return BTreeSet::new() };
    let store = RemoteMcpTokenStore::new(way.keys.clone());
    rows.iter()
        .map(|row| crate::remote_mcp::token_key(&row.integration_id, Some(row.id.as_str())))
        .filter(|key| store.holds(key) && store.load(key).is_some_and(|(kept, _)| kept.client_id == gone.client_id && same_company(&kept, gone)))
        .collect()
}

/// How one try to revoke ended.
#[derive(Debug, PartialEq, Eq)]
enum Revoked {
    Done,
    Again(String),
    Refused(String),
}

async fn revoke_once(way: &WayIn, tokens: &RemoteMcpTokens, kept: &Confidential) -> Revoked {
    // The refresh token: its access token goes with it.
    let token = tokens.refresh_token.as_deref().unwrap_or(&tokens.access_token);
    let request = match (&kept.broker, &kept.revoke_url) {
        (Some(broker), _) => post_json(format!("{broker}/revoke"), &json!({ "token": token, "env": kept.env })),
        (None, Some(url)) => {
            let mut request = post_json(url.clone(), &json!({ "token": token }));
            request.headers.push(("authorization".into(), format!("Basic {}", base64_standard(format!("{}:{}", tokens.client_id, tokens.client_secret.as_deref().unwrap_or_default()).as_bytes()))));
            request
        }
        (None, None) => return Revoked::Refused("the sign-in server names nowhere to revoke it".into()),
    };
    match send(way, request).await {
        Err(_) => Revoked::Again("not reached".into()),
        Ok(response) => {
            let said = traced("revocation", &response);
            match response.status {
                200..=299 => Revoked::Done,
                429 | 500..=599 => Revoked::Again(format!("{said} answered {}", response.status)),
                status => Revoked::Refused(format!("{said} answered {status}")),
            }
        }
    }
}

/// Revokes at their vendor the sign-ins just let go here (those that need it:
/// [`RemoteMcpTokens::confidential`]), in a task of its own: a vendor slow or
/// away never holds the member's command, and what is kept here is gone
/// whatever it says.
pub(crate) fn spawn_revokes(way: &WayIn, gone: Vec<RemoteMcpTokens>) {
    let gone: Vec<RemoteMcpTokens> = gone.into_iter().filter(|tokens| tokens.confidential.is_some()).collect();
    if gone.is_empty() {
        return;
    }
    let Some(way) = way.me.get().and_then(Weak::upgrade) else { return };
    tokio::spawn(async move {
        let each = gone.iter().map(|tokens| async {
            if let Err(why) = revoke(&way, tokens).await {
                eprintln!("pill-hub: a sign-in let go here could not be revoked at its vendor ({why}): it may still list Pill, and can end that access itself");
            }
        });
        futures_util::future::join_all(each).await;
    });
}

/// Revokes one sign-in, tried again ([`REVOKE_TRIES`]) while the vendor is
/// away or busy. A later try is called off once the same company is signed in
/// to anew: it could end the sign-in just made.
async fn revoke(way: &WayIn, tokens: &RemoteMcpTokens) -> Result<(), String> {
    let Some(kept) = &tokens.confidential else { return Ok(()) };
    let there = kept_to(way, tokens).await;
    let mut last = Err("not tried".to_owned());
    for (n, wait) in REVOKE_TRIES.into_iter().enumerate() {
        tokio::time::sleep(wait).await;
        if n > 0 && !kept_to(way, tokens).await.is_subset(&there) {
            return Err("its company was signed in to again meanwhile".into());
        }
        match revoke_once(way, tokens, kept).await {
            Revoked::Done => return Ok(()),
            Revoked::Refused(why) => return Err(why),
            Revoked::Again(why) => last = Err(why),
        }
    }
    last
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMED: &str = "https://oauth.pill.dev/intuit/callback";

    fn quickbooks() -> &'static IntegrationManifest {
        &super::super::catalog().get("quickbooks").expect("quickbooks is carried").manifest
    }

    fn oauth() -> &'static IntegrationOauth {
        quickbooks().way(None).unwrap().oauth.unwrap()
    }

    fn document() -> Value {
        json!({
            "issuer": "https://oauth.platform.intuit.com/op/v1",
            "authorization_endpoint": "https://appcenter.intuit.com/connect/oauth2",
            "token_endpoint": "https://oauth.platform.intuit.com/oauth2/v1/tokens/bearer",
            "revocation_endpoint": "https://developer.api.intuit.com/v2/oauth2/tokens/revoke",
        })
    }

    #[test]
    fn a_discovery_document_names_only_hosts_the_manifest_does() {
        let found = endpoints_of(&document(), quickbooks()).unwrap();
        assert_eq!((found.authorize.as_str(), found.revoke.as_deref()), ("https://appcenter.intuit.com/connect/oauth2", Some("https://developer.api.intuit.com/v2/oauth2/tokens/revoke")));
        for (key, bad) in [
            ("token_endpoint", "https://evil.example/token"),
            ("token_endpoint", "http://oauth.platform.intuit.com/oauth2/v1/tokens/bearer"),
            ("token_endpoint", "https://oauth.platform.intuit.com@evil.example/token"),
            ("authorization_endpoint", "https://127.0.0.1/authorize"),
            ("authorization_endpoint", "https://appcenter.intuit.com.evil.example/connect"),
            ("authorization_endpoint", "https://appcenter.intuit.com/connect/oauth2?request_uri=https%3A%2F%2Fevil.example%2Fro"),
            ("authorization_endpoint", "https://appcenter.intuit.com/connect/oauth2?"),
            ("authorization_endpoint", "https://appcenter.intuit.com/connect/oauth2#x"),
            ("revocation_endpoint", "https://evil.example/revoke"),
            ("issuer", "https://evil.example"),
        ] {
            let mut document = document();
            document[key] = json!(bad);
            assert!(endpoints_of(&document, quickbooks()).is_err(), "{key} {bad}");
        }
        let mut short = document();
        short.as_object_mut().unwrap().remove("token_endpoint");
        assert!(endpoints_of(&short, quickbooks()).unwrap_err().contains("names no token_endpoint"));
    }

    /// `broker_env` picks which of the broker's clients is used: from its
    /// select's own options alone, whatever a profile's values say.
    #[test]
    fn the_brokers_environment_is_one_of_its_selects_options() {
        let signs = quickbooks().way(None).unwrap();
        let of = |env: &str| env_of(&signs, &BTreeMap::from([("environment".to_owned(), env.to_owned())]));
        assert_eq!((of("sandbox"), of("production")), (Ok("sandbox".into()), Ok("production".into())));
        assert_eq!(of("evil").unwrap_err(), "auth.oauth.broker_env: environment is not one of its options");
        assert_eq!(env_of(&signs, &BTreeMap::new()), Ok(DEFAULT_ENV.into()), "none said");
    }

    #[test]
    fn the_browser_is_sent_on_only_where_the_broker_sends_one() {
        let on = |origin: &str| broker_return(Some(origin));
        for origin in ["http://127.0.0.1:8790", "http://localhost:8790", "http://[::1]:8790"] {
            assert_eq!(on(origin), (CallbackMode::Hub, format!("{origin}/oauth/remote-mcp/callback")), "{origin}");
        }
        for origin in ["https://hub.example.com", "https://hub.tail", "http://127.0.0.1", "http://[::1]", "http://localhost:80", "http://[::1]:80", "https://app.pill.link", "https://pill.example-net.ts.net", "https://127.0.0.1:8790", "http://localhost.evil.example:8790", "http://192.168.1.4:8790"] {
            assert_eq!(on(origin), (CallbackMode::Paste, "http://127.0.0.1:51180/".to_owned()), "{origin}");
        }
        assert_eq!(broker_return(None).0, CallbackMode::Paste);
    }

    #[test]
    fn the_state_carries_the_nonce_and_the_hubs_address_alone() {
        let state = state_with("n0nce-0123456789", "http://127.0.0.1:51180/");
        let packed = state.strip_prefix(STATE_PREFIX).expect("its prefix");
        assert!(packed.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'), "base64url with no padding: {packed}");
        let read: Value = serde_json::from_slice(&crate::signed_in::base64url(packed).unwrap()).unwrap();
        assert_eq!(read, json!({ "n": "n0nce-0123456789", "r": "http://127.0.0.1:51180/" }));
    }

    #[test]
    fn a_return_hands_over_a_company_or_nothing() {
        let back = |query: &str| params_of(&format!("http://127.0.0.1:51180/?state=s&code=c{query}"), oauth());
        assert_eq!(back("&realmId=9341450000000001").unwrap(), BTreeMap::from([("QBO_REALM_ID".to_owned(), "9341450000000001".to_owned())]));
        assert!(back("").unwrap_err().contains("no realmId") && back("&realmId=").unwrap_err().contains("no realmId"));
        for bad in ["12a", "-1", "1%0A", "%31%20", "1/../2", &"1".repeat(33)] {
            let why = back(&format!("&realmId={bad}")).unwrap_err();
            assert!(why.contains("realmId") && !why.contains(bad), "{why}");
        }
        assert!(back(&format!("&realmId={}", "1".repeat(32))).is_ok());
        for twice in ["&realmId=1&realmId=2", "&realmId=&realmId=2", "&realmId=1&realm%49d=1"] {
            assert!(back(twice).unwrap_err().contains("twice"), "{twice}");
        }
    }

    #[test]
    fn a_developers_hub_gives_its_own_broker_or_client() {
        let read = |vars: &[(&str, &str)]| Overrides::read("quickbooks", |name| vars.iter().find(|(key, _)| *key == name).map(|(_, value)| (*value).to_owned()));
        assert_eq!(read(&[]).unwrap(), Overrides::default());
        assert_eq!(read(&[("PILL_QBO_BROKER_URL", "http://127.0.0.1:8787/intuit/")]).unwrap().broker.as_deref(), Some("http://127.0.0.1:8787/intuit"));
        for bad in ["http://broker.example.com", "http://192.168.1.4:80", "http://127.0.0.1", "ftp://127.0.0.1:1", "https://localhost/x", "http://x@127.0.0.1:1/", "https://broker.example.com/x?y=1", "http://127.0.0.1:1/x#y"] {
            assert!(read(&[("PILL_QBO_BROKER_URL", bad)]).is_err(), "{bad}");
        }
        assert!(read(&[("PILL_QBO_CLIENT_ID", "id")]).unwrap_err().contains("both or neither"));
        let other = Overrides::read("zoho-cliq", |_| Some("x".into())).unwrap();
        assert_eq!(other, Overrides::default(), "no other integration reads them");
        let given = read(&[("PILL_QBO_CLIENT_ID", "id-1"), ("PILL_QBO_CLIENT_SECRET", "s3cret"), ("PILL_QBO_ENV", "sandbox"), ("PILL_QBO_REDIRECT_URI", "http://localhost:8790/oauth/remote-mcp/callback")]).unwrap();
        assert!(!format!("{given:?}").contains("s3cret"));

        let endpoints = endpoints_of(&document(), quickbooks()).unwrap();
        let begin = |given: &Overrides, env: &str, origin: &str| {
            let mut given = given.clone();
            own_client(given.client.take().unwrap(), given, env.into(), NAMED, Some(&endpoints), Some(origin), "nonce".into())
        };
        assert!(begin(&given, "production", "http://localhost:8790").err().unwrap().contains("sandbox alone"), "a sandbox client never signs in to live books");
        let start = begin(&given, "sandbox", "http://localhost:8790").unwrap();
        assert_eq!((start.mode, start.state.as_str(), start.vendor_redirect.as_str()), (CallbackMode::Hub, "nonce", "http://localhost:8790/oauth/remote-mcp/callback"));
        let kept = start.kept.unwrap();
        assert_eq!((kept.broker, kept.env.as_str(), kept.revoke_url.as_deref()), (None, "sandbox", Some("https://developer.api.intuit.com/v2/oauth2/tokens/revoke")));
        // The hub is open on another address than the one registered: pasted.
        assert_eq!(begin(&given, "sandbox", "https://hub.example.com").unwrap().mode, CallbackMode::Paste);
        // Registered with the broker's address: sent on by it.
        let through = Overrides { redirect: Some(NAMED.into()), ..given };
        let start = begin(&through, "sandbox", "http://127.0.0.1:8790").unwrap();
        assert!(start.state.starts_with(STATE_PREFIX) && start.vendor_redirect == NAMED && start.returns_to == "http://127.0.0.1:8790/oauth/remote-mcp/callback");
    }

    #[test]
    fn an_answers_own_id_is_said_plainly_and_nothing_else_of_it() {
        let with = |name: &str, value: &str| HttpResponse { status: 400, headers: vec![(name.into(), value.into())], body: b"refresh-token-value".to_vec() };
        assert_eq!(traced("refresh token", &with("Intuit_Tid", "1-6b2bb9a6-5bb2")), "refresh token (intuit_tid 1-6b2bb9a6-5bb2)");
        assert_eq!(trace_of(&with("x-intuit-tid", "a b\u{1b}[31m<c>")).as_deref(), Some("ab31mc"));
        assert_eq!(traced("code", &with("x-request-id", "z")), "code");
        // What ends a sign-in is still read past it.
        let said = read_granted(400, br#"{"error":"invalid_grant"}"#, &traced("refresh token", &with("intuit_tid", "1-ab"))).unwrap_err();
        assert_eq!(said, "the sign-in server refused the refresh token (intuit_tid 1-ab): invalid_grant");
        let kept = Confidential { params: BTreeMap::from([("QBO_REALM_ID".to_owned(), "9341450000000001".to_owned())]), ..Confidential::default() };
        assert!(!format!("{kept:?}").contains("934145"));
    }

    #[test]
    fn one_company_in_one_environment_is_the_same_whoever_signed_in() {
        let kept = |env: &str, realm: &str| -> RemoteMcpTokens { serde_json::from_value(json!({ "access_token": format!("at-{env}-{realm}"), "confidential": { "env": env, "params": { "QBO_REALM_ID": realm } } })).unwrap() };
        assert!(same_company(&kept("production", "1"), &kept("production", "1")));
        assert!(!same_company(&kept("production", "1"), &kept("production", "2")) && !same_company(&kept("production", "1"), &kept("sandbox", "1")));
        let plain: RemoteMcpTokens = serde_json::from_value(json!({ "access_token": "at" })).unwrap();
        assert!(!same_company(&plain, &plain), "one that is not the broker's is never told by its company");
    }

    /// A developer's own broker on this machine, over a real line.
    #[tokio::test]
    async fn a_broker_on_this_machine_is_called_in_plain_http_and_no_other_is() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let served = tokio::spawn(async move {
            let (mut line, _) = listener.accept().await.unwrap();
            let mut read = Vec::new();
            while !read.ends_with(b"{\"token\":\"t\"}") {
                assert_ne!(line.read_buf(&mut read).await.unwrap(), 0);
            }
            line.write_all(b"HTTP/1.1 200 OK\r\nintuit_tid: 1-ab\r\ncontent-length: 16\r\n\r\n{\"revoked\":true}").await.unwrap();
            String::from_utf8(read).unwrap()
        });
        let answer = LoopbackTransport.send(post_json(format!("http://127.0.0.1:{port}/intuit/revoke"), &json!({ "token": "t" }))).await.unwrap();
        assert_eq!((answer.status, trace_of(&answer).as_deref(), answer.body.as_slice()), (200, Some("1-ab"), &b"{\"revoked\":true}"[..]));
        let asked = served.await.unwrap();
        assert!(asked.starts_with("POST /intuit/revoke HTTP/1.1\r\n") && asked.contains(&format!("host: 127.0.0.1:{port}\r\n")), "{asked}");
        for elsewhere in ["http://example.com:80/", "http://127.0.0.2:80/", "https://127.0.0.1:443/", "http://127.0.0.1.example.com:80/"] {
            assert!(LoopbackTransport.send(get(elsewhere.into())).await.unwrap_err().contains("not on this machine"), "{elsewhere}");
        }
    }
}
