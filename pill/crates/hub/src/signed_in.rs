//! Sign-ins the hub holds: subscriptions routed through the hub's gateway.
//!
//! A sign-in account that serves any turn (`serves: any`, the default) is a
//! subscription the hub is the provider for, as a key account is: every
//! node's turns reach it through the gateway, which routes across it and
//! the key accounts alike. Its credential is what the member pasted when
//! the sign-in was finished: a bearer token, or a provider's auth file
//! (an OAuth answer, Claude Code's `claudeAiOauth`, Codex's `tokens`),
//! with, where the provider gave them, a refresh token, when it lapses,
//! and where it is renewed. All of it is kept in the hub's own store under
//! the name the account's row gives (`account:<name>` by default), never in
//! the record.
//!
//! The gateway asks the hub for it ([`crate::gateway::Feed`]). A credential
//! with a refresh token and a token address is renewed before it lapses and
//! when the provider refuses it (an OAuth `refresh_token` grant), and the
//! renewal is kept as a newer version. One without is used until it lapses
//! or is refused; then the account needs signing in again, and says so.
//!
//! A renewal carries the refresh token, so it goes only to a provider's own
//! token endpoint: over HTTPS, to a host a provider descriptor names
//! ([`crate::providers`], [`token_hosts`]) or one its operator named in
//! `PILL_HUB_TOKEN_HOSTS`, never to an address inside a network (private,
//! link-local, a cloud's metadata). Only an OAuth error's code and
//! description are ever repeated from the answer.
//!
//! A provider's own client (its id, its public secret, its token endpoint,
//! where its auth file keeps its tokens) is the provider descriptor's, not
//! this module's: a pasted auth file that names no client is given the
//! descriptor's of the account's provider.

use std::path::PathBuf;
use std::time::Duration;

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use pill_proto::Millis;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::decisions::{https, Https};

/// How long a renewal may take.
const WITHIN: Duration = Duration::from_secs(15);
/// The most a token endpoint's answer is read.
const MOST: usize = 256 * 1024;

/// How a token endpoint is sent a renewal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Body {
    /// `application/x-www-form-urlencoded`, as OAuth says.
    #[default]
    Form,
    /// JSON, as some providers' own endpoints want.
    Json,
}

/// A sign-in's credential, as the hub keeps it.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Held {
    /// Marks a value as this shape: a bare value under the same name is a
    /// token alone.
    pill_sign_in: u8,
    pub access: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
    #[serde(default)]
    pub body: Body,
    /// The provider's own account the token acts for, where its requests
    /// name it (Codex's `tokens.account_id`). Not a secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    /// The scope a renewal asks for, where its provider wants one named
    /// (Codex's `openid profile email`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// The scopes the provider granted, space-separated, as its token
    /// answer or the pasted auth file named them. Kept apart from `scope`
    /// (what a renewal asks for), and never overwritten by it: a harness's
    /// own token file names only what was granted. `None` for a sign-in
    /// kept before this was recorded: not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub granted_scope: Option<String>,
    /// The provider descriptor's id, so renewal and project discovery know
    /// its kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// Its Cloud Code project (`cloudaicompanionProject`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// Its provider's tier (`paidTier.id`, else `currentTier.id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
    /// The tier's name, as the provider gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier_name: Option<String>,
    /// Whether Google named a paid tier (`paidTier`) when it was last
    /// asked: `Some(false)` is a free account, `None` not known yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paid: Option<bool>,
    /// The SHA-256 of the provider's stable id for the person signed in:
    /// one person is signed in once. Never their email.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_key: Option<String>,
    /// The provider's own `id_token`, handed in with the access token
    /// (Codex's), where it was a whole JWT: what Codex reads its account
    /// and plan from, as its provider signed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id_token: Option<String>,
    /// The API key the hub minted with the sign-in's token, where its
    /// provider trades one for it (Muse Code's): the only credential of the
    /// account a node is ever granted. The sign-in's own token stays here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    /// Where that key is reached, at one of the provider's own hosts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_base_url: Option<String>,
    /// When it was minted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_minted_at_ms: Option<Millis>,
    /// When it lapses, where the provider said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_expires_at: Option<Millis>,
    /// The name of the organization `account_id` names, where the provider
    /// lists it (OpenCode's org, `Personal`). Not a secret, never a person's
    /// name or email.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub org_name: Option<String>,
}

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Held")
            .field("refresh", &self.refresh.is_some())
            .field("expires_at", &self.expires_at)
            .field("token_url", &self.token_url)
            .field("client_id", &self.client_id)
            .field("client_secret", &self.client_secret.is_some())
            .field("provider", &self.provider)
            .field("granted_scope", &self.granted_scope)
            .field("project", &self.project.is_some())
            .field("tier", &self.tier)
            .field("paid", &self.paid)
            .field("api_key", &self.api_key.is_some())
            .field("api_base_url", &self.api_base_url)
            .field("key_minted_at_ms", &self.key_minted_at_ms)
            .field("key_expires_at", &self.key_expires_at)
            .field("org_name", &self.org_name)
            .finish_non_exhaustive()
    }
}

/// What a member may hand in beside what was pasted.
#[derive(Clone, Debug, Default)]
pub struct Beside {
    pub refresh_token: Option<String>,
    pub expires_at: Option<Millis>,
    pub token_url: Option<String>,
    pub client_id: Option<String>,
}

/// The claim of an OpenAI token that says which ChatGPT account it acts for.
const OPENAI_AUTH_CLAIM: &str = "https://api.openai.com/auth";

/// The claims of a JWT, read without checking its signature: only what it
/// says of itself (which account it is for, when it lapses) is taken, for
/// the provider checks the token. None for a token that is not a JWT.
pub(crate) fn jwt_claims(token: &str) -> Option<Map<String, Value>> {
    let mut parts = token.split('.');
    let (_, payload, _) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let bytes = base64url(payload)?;
    match serde_json::from_slice::<Value>(&bytes).ok()? {
        Value::Object(map) => Some(map),
        _ => None,
    }
}

/// Whether `token` is a whole JWT as a reader that checks its shape takes
/// it: three parts, none empty, each base64url, the claims a JSON object.
pub(crate) fn whole_jwt(token: &str) -> bool {
    let parts: Vec<&str> = token.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
        && parts.iter().all(|part| base64url(part).is_some_and(|bytes| !bytes.is_empty()))
        && jwt_claims(token).is_some()
}

/// The provider whose sign-ins keep their `id_token`: Codex reads its
/// account and plan from it. No other provider's is kept.
const ID_TOKEN_READ_BY: &str = "codex";

/// Whether a sign-in of `provider` keeps the `id_token` handed in with it.
pub(crate) fn keeps_id_token(provider: Option<&str>) -> bool {
    provider == Some(ID_TOKEN_READ_BY)
}

/// Whether a sign-in held for `held_provider` (its [`Held::provider`]) may
/// be sent for an account of `account_provider`: the same provider, by its
/// descriptor's id or any of its aliases, in any case. A held sign-in that
/// names no provider (one kept before it was noted, a bare token) is any
/// account's; an account that names none takes no provider's. A provider
/// the hub knows never matches one it does not (a custom provider's), and
/// two it does not know match by name alone, in any case.
pub(crate) fn provider_matches(held_provider: &str, account_provider: &str) -> bool {
    let (held, account) = (held_provider.trim(), account_provider.trim());
    if held.is_empty() {
        return true;
    }
    if account.is_empty() {
        return false;
    }
    let providers = crate::providers::registry();
    match (providers.find(held), providers.find(account)) {
        (Some(held), Some(account)) => held.id == account.id,
        (Some(_), None) | (None, Some(_)) => false,
        (None, None) => held.eq_ignore_ascii_case(account),
    }
}

/// What a sign-in held for `held_provider` is, said beside an account of
/// `account_provider` it does not match ([`provider_matches`]): a sign-in
/// for one provider, not the account's; or, for an account that names no
/// provider, that it names none (never an empty name in backticks).
pub(crate) fn foreign_sign_in(held_provider: &str, account_provider: &str) -> String {
    match account_provider.trim() {
        "" => format!("a sign-in for `{}`, and this account names no provider", held_provider.trim()),
        account => format!("a sign-in for `{}`, not `{account}`", held_provider.trim()),
    }
}

/// Base64url without padding (or with it), as JWTs are written.
pub(crate) fn base64url(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=');
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// The ChatGPT account an OpenAI token acts for, from its claims.
fn chatgpt_account(claims: &Map<String, Value>) -> Option<String> {
    claims
        .get(OPENAI_AUTH_CLAIM)
        .and_then(Value::as_object)
        .and_then(|auth| text(auth, &["chatgpt_account_id"]))
}

/// When a token lapses, from its claims (`exp`, in seconds).
pub(crate) fn expiry(claims: &Map<String, Value>) -> Option<Millis> {
    claims.get("exp").and_then(Value::as_i64).filter(|exp| *exp > 0).map(|exp| exp * 1000)
}

/// A `scopes` list (Claude Code's), joined by spaces; `None` when empty.
fn scope_list(map: &Map<String, Value>) -> Option<String> {
    let list = map.get("scopes")?.as_array()?;
    let joined = list.iter().filter_map(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
    (!joined.is_empty()).then_some(joined)
}

fn text(map: &Map<String, Value>, names: &[&str]) -> Option<String> {
    names.iter().find_map(|name| map.get(*name).and_then(Value::as_str)).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

/// A time as a provider writes it: ms or seconds since the epoch.
fn time(map: &Map<String, Value>, names: &[&str]) -> Option<Millis> {
    let n = names.iter().find_map(|name| map.get(*name).and_then(|v| v.as_i64().or_else(|| v.as_str()?.trim().parse().ok())))?;
    Some(if n < 100_000_000_000 { n * 1000 } else { n })
}

fn seconds(map: &Map<String, Value>, names: &[&str]) -> Option<i64> {
    names.iter().find_map(|name| map.get(*name).and_then(|v| v.as_i64().or_else(|| v.as_str()?.trim().parse().ok())))
}

/// The token endpoints of the providers the hub holds sign-ins for: every
/// one a provider descriptor names.
pub fn token_hosts() -> Vec<String> {
    crate::providers::registry().token_hosts()
}

/// The hosts the hub's operator named besides (`PILL_HUB_TOKEN_HOSTS`,
/// separated by commas), lower case. A loopback host named here may be
/// reached over plain HTTP: a token endpoint on the hub's own machine.
fn named_hosts() -> &'static [String] {
    static NAMED: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    NAMED.get_or_init(|| {
        let mut named: Vec<String> = std::env::var("PILL_HUB_TOKEN_HOSTS")
            .unwrap_or_default()
            .split(',')
            .map(|h| h.trim().trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase())
            .filter(|h| !h.is_empty())
            .collect();
        if cfg!(test) {
            named.push("127.0.0.1".into());
        }
        named
    })
}

/// Whether `host` is the hub's own machine and its operator named it
/// (`PILL_HUB_TOKEN_HOSTS`): the only host besides a provider's own that a
/// subscription may be pointed at, and over plain HTTP, for local stand-ins.
pub(crate) fn loopback_named(host: &str) -> bool {
    let host = host.trim().trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    let loopback = host == "localhost" || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback());
    loopback && named_hosts().contains(&host)
}

/// An address no renewal is sent to: inside a network, or the machine's
/// own unless the operator named it.
fn inside(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_private() || v4.is_loopback() || v4.is_link_local() || v4.is_unspecified() || v4.is_broadcast() || v4.is_multicast()
                // Shared address space (carrier NAT), and 0/8.
                || (a == 100 && (64..128).contains(&b)) || a == 0
        }
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            v6.is_loopback() || v6.is_unspecified() || v6.is_multicast()
                // Unique local (fc00::/7) and link-local (fe80::/10).
                || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
                || v6.to_ipv4_mapped().is_some_and(|v4| inside(IpAddr::V4(v4)))
        }
    }
}

/// Where a renewal may be sent, or why not. Gives the address as it may be
/// shown: no query, no user.
pub fn token_address(url: &str) -> Result<String, String> {
    token_address_among(url, &token_hosts())
}

/// The same, among the token hosts given.
pub fn token_address_among(url: &str, known: &[String]) -> Result<String, String> {
    let bad = || format!("`{}` is not an address to renew a sign-in at: give the provider's HTTPS token URL", shown_url(url));
    if url.chars().any(char::is_whitespace) {
        return Err(bad());
    }
    let uri: hyper::Uri = url.parse().map_err(|_| bad())?;
    let (Some(scheme), Some(authority)) = (uri.scheme_str(), uri.authority()) else { return Err(bad()) };
    if authority.as_str().contains('@') {
        return Err(bad());
    }
    let host = authority.host().trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    let named = named_hosts().contains(&host);
    let ip = host.parse::<std::net::IpAddr>().ok();
    let loopback = ip.is_some_and(|ip| ip.is_loopback()) || host == "localhost";
    match scheme {
        "https" => {}
        "http" if named && loopback => {}
        _ => return Err(format!("`{}`: a sign-in is renewed over HTTPS only", shown_url(url))),
    }
    if ip.is_some_and(inside) && !(named && loopback) {
        return Err(format!("`{}` is inside a network: a sign-in is renewed only at its provider", shown_url(url)));
    }
    if !named && !known.iter().any(|k| k.eq_ignore_ascii_case(&host)) {
        return Err(format!(
            "`{host}` is not a token endpoint the hub knows ({}); its operator may name it in PILL_HUB_TOKEN_HOSTS",
            known.join(", ")
        ));
    }
    Ok(shown_url(url))
}

/// An address as it may be shown: scheme, host and path, nothing after.
fn shown_url(url: &str) -> String {
    let cut = url.find(['?', '#']).unwrap_or(url.len());
    let url = &url[..cut];
    match url.split_once("://") {
        Some((scheme, rest)) => {
            let rest = rest.rsplit_once('@').map_or(rest, |(_, after)| after);
            format!("{scheme}://{rest}").chars().take(200).collect()
        }
        None => url.chars().take(200).collect(),
    }
}

/// A pasted token as it was meant: no quotes round it, no `Bearer` before it.
fn bare(pasted: &str) -> &str {
    fn unquoted(s: &str) -> &str {
        s.trim().trim_matches(|c| c == '"' || c == '\'' || c == '`').trim()
    }
    let token = unquoted(pasted);
    let token = match token.get(..7) {
        Some(head) if head.eq_ignore_ascii_case("bearer ") => &token[7..],
        // `Bearer` and nothing after it: no token.
        _ if token.eq_ignore_ascii_case("bearer") => "",
        _ => token,
    };
    unquoted(token)
}

impl Held {
    pub(crate) fn token(access: String) -> Held {
        Held {
            pill_sign_in: 1,
            access,
            refresh: None,
            expires_at: None,
            token_url: None,
            client_id: None,
            client_secret: None,
            body: Body::Form,
            account_id: None,
            scope: None,
            granted_scope: None,
            provider: None,
            project: None,
            tier: None,
            tier_name: None,
            paid: None,
            account_key: None,
            id_token: None,
            api_key: None,
            api_base_url: None,
            key_minted_at_ms: None,
            key_expires_at: None,
            org_name: None,
        }
    }

    /// A key its provider minted for it ([`crate::oauth::mint_key`]), kept
    /// with it, and the plan the mint named.
    pub fn take_minted(&mut self, minted: &crate::oauth::Minted, now: Millis) {
        self.api_key = Some(minted.api_key.clone());
        self.api_base_url = Some(minted.base_url.clone());
        self.key_minted_at_ms = Some(now);
        self.key_expires_at = minted.expires_at;
        self.tier = minted.tier.clone().or(self.tier.take());
        self.tier_name = minted.tier_name.clone().or(self.tier_name.take());
        self.paid = minted.paid.or(self.paid);
    }

    /// The minted key, where one is held and has not lapsed by `now`.
    pub fn usable_key(&self, now: Millis) -> Option<&str> {
        self.api_key.as_deref().map(str::trim).filter(|k| !k.is_empty()).filter(|_| self.key_expires_at.is_none_or(|at| at > now))
    }

    /// What a JWT access token says of itself fills in what was not given:
    /// the ChatGPT account it acts for, and when it lapses. `also` is
    /// another token handed in with it (Codex's `id_token`).
    ///
    /// `keep_id_token`: the sign-in is one whose harness reads the
    /// provider's `id_token` itself (Codex, [`keeps_id_token`]). Only then
    /// is that token kept, whole, and a renewal that brings none keeps the
    /// last. Any other provider's (Google's carries the person's email,
    /// and nothing reads it) is never kept, and one kept before is dropped.
    pub(crate) fn read_claims(&mut self, also: Option<&str>, keep_id_token: bool) {
        if !keep_id_token {
            self.id_token = None;
        } else if let Some(id_token) = also.map(str::trim).filter(|token| whole_jwt(token)) {
            self.id_token = Some(id_token.to_owned());
        }
        for token in std::iter::once(self.access.clone()).chain(also.map(str::to_owned)) {
            let Some(claims) = jwt_claims(&token) else { continue };
            if self.account_id.is_none() {
                self.account_id = chatgpt_account(&claims);
            }
            // Only the access token's own lapse is its lapse.
            if self.expires_at.is_none() && token == self.access {
                self.expires_at = expiry(&claims);
            }
        }
    }

    /// What a member handed in: a token, or an auth file, with what was
    /// given beside it. Refused with why, before anything is kept.
    pub fn from_pasted(pasted: &str, beside: &Beside, now: Millis) -> Result<Held, String> {
        Self::from_pasted_for(pasted, beside, now, None)
    }

    /// The same, for an account of `provider`: an auth file that names no
    /// client (Gemini CLI's `oauth_creds.json`) is given the provider's.
    pub fn from_pasted_for(pasted: &str, beside: &Beside, now: Millis, provider: Option<&crate::providers::Descriptor>) -> Result<Held, String> {
        let pasted = pasted.trim();
        if pasted.is_empty() {
            return Err("nothing was pasted".into());
        }
        let mut held = if pasted.starts_with('{') {
            let value: Value = serde_json::from_str(pasted).map_err(|_| "what was pasted starts like JSON and is not: paste the token alone, or the whole auth file")?;
            Self::from_file(&value, now)?
        } else {
            let token = bare(pasted);
            if token.is_empty() || token.chars().any(char::is_whitespace) {
                return Err("a token has no spaces in it: paste the token alone, or the whole auth file".into());
            }
            // Whatever was given beside it: an address is no token.
            if crate::oauth::names_this_machine(token) {
                return Err("that is the address the browser landed on, not a token: paste the token alone, or the whole auth file".into());
            }
            Held::token(token.to_owned())
        };
        let given = |v: &Option<String>| v.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
        if let Some(refresh) = given(&beside.refresh_token) {
            held.refresh = Some(refresh);
        }
        if let Some(url) = given(&beside.token_url) {
            held.token_url = Some(url);
        }
        if let Some(client) = given(&beside.client_id) {
            held.client_id = Some(client);
        }
        if let Some(at) = beside.expires_at {
            held.expires_at = Some(at);
        }
        held.read_claims(None, false);
        if let Some(provider) = provider {
            held.attach(provider);
        }
        if let Some(url) = &held.token_url {
            token_address(url)?;
        }
        if held.expires_at.is_some_and(|at| at <= now) && !held.renewable() {
            return Err("that token has lapsed already, and nothing was given to renew it: sign in again and paste the new one".into());
        }
        Ok(held)
    }

    /// An auth file: the token and what renews it, wherever its provider
    /// puts them.
    fn from_file(value: &Value, now: Millis) -> Result<Held, String> {
        let Some(top) = value.as_object() else { return Err("the auth file is not a JSON object".into()) };
        // A provider's own auth file, by the key it keeps its tokens under
        // (Claude Code's `claudeAiOauth`, Codex's `tokens`).
        let providers = crate::providers::registry();
        let own = providers.all().iter().find_map(|d| {
            let key = d.token_file.as_ref()?.key.as_deref()?;
            top.get(key).and_then(Value::as_object).map(|map| (map, d.clone()))
        });
        let (map, descriptor) = match own {
            Some((map, d)) => (map, Some(d)),
            None => match top.get("token").and_then(Value::as_object) {
                Some(token) => (token, None),
                None => (top, None),
            },
        };
        let token_url = descriptor.as_ref().and_then(|d| d.oauth.as_ref()).map(|o| o.token_url.as_str());
        let client_id = descriptor.as_ref().and_then(|d| d.oauth.as_ref()).and_then(|o| o.client_id.as_deref());
        let body = descriptor.as_ref().and_then(|d| d.token_file.as_ref()).map(|f| f.body).unwrap_or_default();
        let refresh = text(map, &["refresh_token", "refreshToken", "refresh"]);
        let access = match text(map, &["access_token", "accessToken", "access"]) {
            Some(access) => access,
            // A file that keeps only what renews it (Antigravity's
            // `acp_token.json`): renewed before its first use.
            None if refresh.is_some() => PENDING.to_owned(),
            None => return Err("the auth file holds no access token (`access_token`)".into()),
        };
        let pending = access == PENDING;
        let mut held = Held::token(access);
        held.refresh = text(map, &["refresh_token", "refreshToken", "refresh"]);
        held.expires_at = time(map, &["expires_at", "expiresAt", "expiry_date", "expiry"])
            .or_else(|| seconds(map, &["expires_in", "expiresIn"]).map(|s| now + s * 1000));
        held.token_url = text(map, &["token_url", "tokenUrl", "token_uri"]).or_else(|| text(top, &["token_url", "token_uri"])).or(token_url.map(str::to_owned));
        held.client_id = text(map, &["client_id", "clientId"]).or_else(|| text(top, &["client_id"])).or(client_id.map(str::to_owned));
        held.client_secret = text(map, &["client_secret", "clientSecret"]).or_else(|| text(top, &["client_secret"]));
        held.body = body;
        held.account_id = text(map, &["account_id", "accountId"]).or_else(|| text(top, &["account_id"]));
        held.scope = text(map, &["scope"]).or_else(|| text(top, &["scope"]));
        // What the file says was granted (`scope`, or a `scopes` list),
        // before a renewal scope takes `scope`'s place.
        held.granted_scope = held.scope.clone().or_else(|| scope_list(map).or_else(|| scope_list(top)));
        if let Some(descriptor) = &descriptor {
            held.provider = Some(descriptor.id.clone());
            held.scope = descriptor.oauth.as_ref().and_then(|o| o.refresh_scope.clone()).or(held.scope);
        }
        if pending {
            held.expires_at = Some(0);
        } else {
            held.read_claims(text(map, &["id_token", "idToken"]).as_deref(), keeps_id_token(descriptor.as_ref().map(|d| d.id.as_str())));
        }
        Ok(held)
    }

    /// Gives it what its provider's descriptor says renews it, where it was
    /// not given: the token endpoint, the public client, how a renewal is
    /// sent and the scope it names. A token endpoint of another provider's
    /// is left as it is, and so is a client given with it.
    pub fn attach(&mut self, provider: &crate::providers::Descriptor) {
        let Some(oauth) = &provider.oauth else {
            self.provider.get_or_insert_with(|| provider.id.clone());
            return;
        };
        let own_endpoint = self.token_url.as_deref().is_none_or(|url| url == oauth.token_url);
        if !own_endpoint {
            return;
        }
        let had_client = self.client_id.is_some();
        self.token_url = Some(oauth.token_url.clone());
        if !had_client {
            self.client_id = oauth.client_id.clone();
            self.client_secret = self.client_secret.take().or_else(|| oauth.client_secret.clone());
        } else if self.client_id == oauth.client_id && self.client_secret.is_none() {
            self.client_secret = oauth.client_secret.clone();
        }
        self.body = oauth.refresh_body;
        // A Google file's `scope` is what was granted, not what a renewal
        // names: only the provider's own renewal scope is sent. What was
        // granted stays in `granted_scope`.
        self.scope = oauth.refresh_scope.clone();
        self.provider = Some(provider.id.clone());
    }

    /// What is kept under its name.
    pub fn to_secret(&self) -> String {
        serde_json::to_string(self).expect("a sign-in is written as JSON")
    }

    /// What is kept under a name: this shape, or a bare token (a member's
    /// `pill-hub secret`).
    pub fn from_secret(value: &str) -> Held {
        match serde_json::from_str::<Held>(value) {
            Ok(held) if held.pill_sign_in == 1 && !held.access.is_empty() => held,
            _ => Held::token(value.trim().to_owned()),
        }
    }

    /// Whether what is kept under a name is a sign-in the hub holds, not a
    /// bare value (a key, or a member's `pill-hub secret`).
    pub fn is_held(value: &str) -> bool {
        serde_json::from_str::<Held>(value).is_ok_and(|held| held.pill_sign_in == 1 && !held.access.is_empty())
    }

    /// It can be renewed here: a refresh token and where to send it.
    pub fn renewable(&self) -> bool {
        self.refresh.is_some() && self.token_url.is_some()
    }

    /// Whether it is a free account: Google named no paid tier when last
    /// asked. One kept before that was asked is free only by its tier's id.
    /// Not known is not free.
    pub fn free(&self) -> bool {
        match self.paid {
            Some(paid) => !paid,
            None => self.tier.as_deref() == Some("free-tier"),
        }
    }

    /// What Google said of its project and its tier, kept with it.
    pub fn take_found(&mut self, found: &crate::cloudcode::Found) {
        self.project = Some(found.project.clone());
        self.tier = found.tier.clone().or(self.tier.take());
        self.tier_name = found.tier_name.clone().or(self.tier_name.take());
        self.paid = Some(found.paid);
    }

    /// Lapsed by `now`.
    pub fn lapsed(&self, now: Millis) -> bool {
        self.expires_at.is_some_and(|at| at <= now)
    }

    /// Why it cannot be renewed, for the member.
    pub fn why_not_renewable(&self) -> String {
        match (&self.refresh, &self.token_url) {
            (None, _) => "no refresh token was kept with it".into(),
            (Some(_), None) => "a refresh token was kept, but no address to renew it at".into(),
            _ => String::new(),
        }
    }

    /// The renewal's request body.
    fn renewal(&self) -> (String, &'static str) {
        let refresh = self.refresh.clone().unwrap_or_default();
        let mut fields: Vec<(&str, String)> = vec![("grant_type", "refresh_token".into()), ("refresh_token", refresh)];
        if let Some(client) = &self.client_id {
            fields.push(("client_id", client.clone()));
        }
        if let Some(secret) = &self.client_secret {
            fields.push(("client_secret", secret.clone()));
        }
        // Some endpoints want the scope their own client asks for (Codex's).
        let scope = self.scope.clone().or_else(|| {
            let url = self.token_url.as_deref()?;
            crate::providers::registry().by_token_url(url)?.oauth.as_ref()?.refresh_scope.clone()
        });
        if let Some(scope) = scope {
            fields.push(("scope", scope));
        }
        match self.body {
            Body::Json => {
                let map: Map<String, Value> = fields.into_iter().map(|(k, v)| (k.to_owned(), json!(v))).collect();
                (Value::Object(map).to_string(), "application/json")
            }
            Body::Form => (fields.iter().map(|(k, v)| format!("{k}={}", form(v))).collect::<Vec<_>>().join("&"), "application/x-www-form-urlencoded"),
        }
    }

    /// The provider's answer to a renewal, taken over this one.
    fn renewed(&self, answer: &Value, now: Millis) -> Result<Held, String> {
        let Some(map) = answer.as_object() else { return Err("the token endpoint answered with no JSON object".into()) };
        let access = text(map, &["access_token", "accessToken"]).ok_or("the token endpoint answered with no access token")?;
        let mut held = self.clone();
        held.access = access;
        if let Some(refresh) = text(map, &["refresh_token", "refreshToken"]) {
            held.refresh = Some(refresh);
        }
        held.expires_at = seconds(map, &["expires_in", "expiresIn"]).map(|s| now + s * 1000).or_else(|| time(map, &["expires_at", "expiresAt"]));
        // A renewal that names its scopes says what is granted now; one
        // that does not leaves what was granted as it was.
        if let Some(granted) = text(map, &["scope"]) {
            held.granted_scope = Some(granted);
        }
        // The organization a renewal names, where its provider's sign-in acts
        // for one (OpenCode's `org_id`); one that names none keeps the one it
        // had. Another org: the name kept was the old one's, and goes.
        let names_orgs = held.provider.as_deref().and_then(|p| crate::providers::registry().find(p)).is_some_and(|d| d.names_orgs());
        if let Some(org) = text(map, &["org_id"]).filter(|_| names_orgs) {
            if held.account_id.as_deref() != Some(org.as_str()) {
                held.org_name = None;
            }
            held.account_id = Some(org);
        }
        held.read_claims(text(map, &["id_token", "idToken"]).as_deref(), keeps_id_token(held.provider.as_deref()));
        Ok(held)
    }
}

/// The access token of a file that kept only what renews it, until it is.
pub const PENDING: &str = "pending-renewal";

pub(crate) fn form(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// An OAuth error's code, and its description after `: `, from a token
/// endpoint's answer: `{"error": "invalid_grant", "error_description": ..}`,
/// or `{"error": {"code"|"type": .., "message": ..}}`. Nothing else of the
/// answer is repeated.
fn oauth_error(body: &[u8]) -> Option<(String, String)> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let clean = |s: &str| -> String { s.chars().filter(|c| !c.is_control()).take(160).collect() };
    let (code, why) = match value.get("error")? {
        Value::String(code) => (code.clone(), value.get("error_description").and_then(Value::as_str).map(str::to_owned)),
        // `"code": null` beside a `type` is read by its type.
        Value::Object(error) => (
            error.get("code").and_then(Value::as_str).or_else(|| error.get("type").and_then(Value::as_str))?.to_owned(),
            error.get("message").and_then(Value::as_str).map(str::to_owned),
        ),
        _ => return None,
    };
    let code: String = code.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-' || *c == '.').take(64).collect();
    if code.is_empty() {
        return None;
    }
    Some((code, why.map(|w| format!(": {}", clean(&w))).unwrap_or_default()))
}

/// The same, for the other sign-in steps.
pub(crate) fn oauth_error_of(body: &[u8]) -> Option<(String, String)> {
    oauth_error(body)
}

/// An OAuth error that renewing again will not get past.
pub(crate) fn lasting(code: &str) -> bool {
    matches!(code, "invalid_grant" | "invalid_client" | "unauthorized_client") || code.starts_with("refresh_token_")
}

/// Why a renewal failed: for good (the provider refused the refresh
/// token), or for now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unrenewed {
    Refused(String),
    Later(String),
}

/// Renews held sign-ins at their providers.
pub struct Renewer {
    trusted: Vec<PathBuf>,
    /// How long a renewal may take.
    within: Duration,
    /// Made the first time a renewal needs it. One that could not be made
    /// is tried again at the next renewal, not held against the hub's life.
    client: tokio::sync::OnceCell<Https>,
    /// Tests only: held once more by each [`crate::upkeep::renewing`] going on.
    #[cfg(test)]
    pub(crate) looking: std::sync::Arc<()>,
}

impl Renewer {
    pub fn new(trusted: Vec<PathBuf>) -> Renewer {
        Renewer {
            trusted,
            within: WITHIN,
            client: tokio::sync::OnceCell::new(),
            #[cfg(test)]
            looking: Default::default(),
        }
    }

    /// The hub's HTTPS client for its providers, made the first time.
    pub(crate) async fn client(&self) -> Result<&Https, String> {
        self.client
            .get_or_try_init(|| async {
                let trusted = self.trusted.clone();
                tokio::task::spawn_blocking(move || https(&trusted)).await.unwrap_or_else(|err| Err(err.to_string()))
            })
            .await
            .map_err(|why| format!("the hub could not make its HTTPS client ({why}); it is tried again at the next renewal"))
    }

    /// A newer credential for `held`, from its provider. Refused for good
    /// only when the provider says the refresh token or the client is no
    /// longer good (`invalid_grant`, `invalid_client`); anything else, a
    /// slow, busy or unreachable endpoint among it, is for now.
    pub async fn renew(&self, held: &Held, now: Millis) -> Result<Held, Unrenewed> {
        let Some(url) = held.token_url.as_deref().filter(|_| held.refresh.is_some()) else {
            return Err(Unrenewed::Refused(held.why_not_renewable()));
        };
        let at = token_address(url).map_err(Unrenewed::Refused)?;
        let (body, kind) = held.renewal();
        let mut request = hyper::Request::post(url).header("content-type", kind).header("accept", "application/json");
        // A provider that wants its own client's user agent on its sign-in
        // calls (OpenCode's console) is sent it on a renewal too.
        if let Some(agent) = held.provider.as_deref().and_then(|p| crate::providers::registry().find(p)).and_then(|d| d.sign_in_user_agent()) {
            request = request.header("user-agent", agent);
        }
        let request = request.body(Full::new(Bytes::from(body))).map_err(|_| Unrenewed::Refused(format!("{at} cannot be called")))?;
        let client = self.client().await.map_err(Unrenewed::Later)?;
        let answer = tokio::time::timeout(self.within, async {
            let response = client.request(request).await.map_err(|_| Unrenewed::Later(format!("{at} could not be reached")))?;
            let status = response.status();
            let body = Limited::new(response.into_body(), MOST).collect().await.map_err(|err| Unrenewed::Later(crate::remote_mcp::failure::unread(&at, MOST, err.as_ref())))?.to_bytes();
            if !status.is_success() {
                return Err(match oauth_error(&body) {
                    Some((code, why)) if lasting(&code) => Unrenewed::Refused(format!("{at} refused the refresh token: {code}{why}")),
                    Some((code, why)) => Unrenewed::Later(format!("{at} answered {status}: {code}{why}")),
                    None => Unrenewed::Later(format!("{at} answered {status}")),
                });
            }
            serde_json::from_slice::<Value>(&body).map_err(|_| Unrenewed::Later(format!("{at} answered with no JSON")))
        })
        .await
        .map_err(|_| Unrenewed::Later(format!("{at} did not answer within {} s", self.within.as_secs_f32())))??;
        held.renewed(&answer, now).map_err(Unrenewed::Later)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// #25974 n1: a sign-in held for one provider is sent for an account of
    /// that provider alone, named by its id or an alias, in any case; one
    /// that names none is any account's, an account naming none takes no
    /// provider's, and a provider the hub knows never matches a custom one.
    #[test]
    fn a_held_sign_in_matches_its_own_provider_alone() {
        // The same id, an alias, any case, padded.
        for (held, account) in [("claude", "claude"), ("claude", "anthropic"), ("codex", "ChatGPT"), (" codex ", "OpenAI"), ("google-antigravity", "antigravity")] {
            assert!(provider_matches(held, account), "{held:?} for {account:?}");
        }
        // Another provider's.
        for (held, account) in [("codex", "claude"), ("claude", "openai"), ("muse", "opencode"), ("google-antigravity", "codex")] {
            assert!(!provider_matches(held, account), "{held:?} for {account:?}");
        }
        // A known provider's and a custom one's never match, either way.
        assert!(!provider_matches("codex", "my-openai-proxy"));
        assert!(!provider_matches("my-openai-proxy", "codex"));
        // Two the hub does not know, by name, in any case.
        assert!(provider_matches("Custom-Lab", " custom-lab "));
        assert!(!provider_matches("custom-lab", "custom-other"));
        // A held sign-in that names none is any account's; an account that
        // names none takes no provider's.
        assert!(provider_matches("", "claude") && provider_matches("  ", ""));
        assert!(!provider_matches("claude", "") && !provider_matches("custom-lab", "  "));
        // Said with the account's provider, or that it names none.
        assert_eq!(foreign_sign_in(" codex ", "claude"), "a sign-in for `codex`, not `claude`");
        for none in ["", "  "] {
            let said = foreign_sign_in("codex", none);
            assert_eq!(said, "a sign-in for `codex`, and this account names no provider");
            assert!(!said.contains("``") && !said.contains("` `"), "{said}");
        }
    }

    /// Only a Codex sign-in keeps the `id_token` handed in with it (Codex
    /// reads it). Another provider's (Google's names the person's email,
    /// and nothing reads it) is never kept, and a renewal of such a sign-in
    /// drops one an earlier build kept.
    #[test]
    fn only_a_codex_sign_in_keeps_its_id_token() {
        // {"alg":"none","typ":"JWT"} . {"email":"a@b.c"} . "signed"
        let id_token = "eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0.eyJlbWFpbCI6ImFAYi5jIn0.c2lnbmVk";
        // Codex's auth.json.
        let codex = json!({ "OPENAI_API_KEY": null, "tokens": { "access_token": "codex-access", "refresh_token": "r", "id_token": id_token, "account_id": "acct" } });
        let held = Held::from_file(&codex, 1_000).unwrap();
        assert_eq!(held.provider.as_deref(), Some("codex"));
        assert_eq!(held.id_token.as_deref(), Some(id_token));
        // A Google sign-in's file, and its token endpoint's answer.
        let google = json!({ "access_token": "ya29.access", "refresh_token": "1//r", "id_token": id_token, "token_uri": "https://oauth2.googleapis.com/token", "client_id": "c" });
        let held = Held::from_file(&google, 1_000).unwrap();
        assert_ne!(held.provider.as_deref(), Some("codex"));
        assert_eq!(held.id_token, None, "a Google id token was kept");
        let mut earlier = held.clone();
        earlier.id_token = Some(id_token.to_owned());
        let renewed = earlier.renewed(&json!({ "access_token": "ya29.new", "expires_in": 3600, "id_token": id_token }), 2_000).unwrap();
        assert_eq!(renewed.id_token, None, "a renewal kept a Google id token");
        // A Codex renewal that brings none keeps the last.
        let mut codex_held = Held::from_file(&codex, 1_000).unwrap();
        codex_held = codex_held.renewed(&json!({ "access_token": "codex-new", "expires_in": 3600 }), 2_000).unwrap();
        assert_eq!(codex_held.id_token.as_deref(), Some(id_token));
        // read_claims alone says the same.
        let mut bare = Held::token("access".into());
        bare.read_claims(Some(id_token), false);
        assert_eq!(bare.id_token, None);
        bare.read_claims(Some(id_token), true);
        assert_eq!(bare.id_token.as_deref(), Some(id_token));
    }

    #[test]
    fn a_bare_token_is_kept_as_it_is_and_says_it_cannot_be_renewed() {
        let held = Held::from_pasted("  Bearer sk-abc123 ", &Beside::default(), 0).unwrap();
        assert_eq!(held.access, "sk-abc123");
        assert!(!held.renewable());
        assert_eq!(held.why_not_renewable(), "no refresh token was kept with it");
        assert!(Held::from_pasted("two words", &Beside::default(), 0).is_err());
        // However it is written: `bearer`, `BEARER`, in quotes.
        for pasted in ["bearer sk-abc123", "BEARER sk-abc123", "\"sk-abc123\"", "'Bearer sk-abc123'", "\"Bearer \"sk-abc123\"\""] {
            assert_eq!(Held::from_pasted(pasted, &Beside::default(), 0).unwrap().access, "sk-abc123", "{pasted}");
        }
        assert!(Held::from_pasted("Bearer ", &Beside::default(), 0).is_err());
        assert!(Held::is_held(&held.to_secret()) && !Held::is_held("a-bare-key"));
        assert!(Held::from_pasted("   ", &Beside::default(), 0).is_err());
        // A bare value kept by `pill-hub secret` is a token.
        assert_eq!(Held::from_secret("tok").access, "tok");
        assert_eq!(Held::from_secret(&held.to_secret()), held);
    }

    #[test]
    fn auth_files_give_the_token_and_what_renews_it() {
        let claude = r#"{"claudeAiOauth":{"accessToken":"a1","refreshToken":"r1","expiresAt":1900000000000,"scopes":["user:inference"]}}"#;
        let held = Held::from_pasted(claude, &Beside::default(), 0).unwrap();
        assert_eq!((held.access.as_str(), held.refresh.as_deref(), held.expires_at), ("a1", Some("r1"), Some(1_900_000_000_000)));
        assert_eq!(held.token_url.as_deref(), Some("https://console.anthropic.com/v1/oauth/token"));
        assert_eq!(held.body, Body::Json);
        assert!(held.renewable());

        let codex = r#"{"OPENAI_API_KEY":null,"tokens":{"access_token":"a2","refresh_token":"r2","id_token":"x","account_id":"acct-9"}}"#;
        let held = Held::from_pasted(codex, &Beside::default(), 0).unwrap();
        assert_eq!((held.access.as_str(), held.token_url.as_deref(), held.client_id.as_deref()), ("a2", Some("https://auth.openai.com/oauth/token"), Some("app_EMoamEEZ73f0CkXaXp7hrann")));
        // The ChatGPT account it acts for is kept with it, for its requests to name.
        assert_eq!(held.account_id.as_deref(), Some("acct-9"));
        assert_eq!(Held::from_secret(&held.to_secret()).account_id.as_deref(), Some("acct-9"));

        let oauth = r#"{"access_token":"a3","refresh_token":"r3","expires_in":3600,"token_uri":"https://oauth2.googleapis.com/token","client_id":"c","client_secret":"s"}"#;
        let held = Held::from_pasted(oauth, &Beside::default(), 1_000).unwrap();
        assert_eq!(held.expires_at, Some(1_000 + 3_600_000));
        assert_eq!((held.token_url.as_deref(), held.client_secret.as_deref(), held.body), (Some("https://oauth2.googleapis.com/token"), Some("s"), Body::Form));
        // One that names a token endpoint the hub does not know is refused before anything is kept.
        let elsewhere = r#"{"access_token":"a3","refresh_token":"r3","token_uri":"https://oauth2.example/token"}"#;
        assert!(Held::from_pasted(elsewhere, &Beside::default(), 0).unwrap_err().contains("PILL_HUB_TOKEN_HOSTS"));
        // Seconds are read as seconds.
        let held = Held::from_pasted(r#"{"access_token":"a","expiry":1900000000}"#, &Beside::default(), 0).unwrap();
        assert_eq!(held.expires_at, Some(1_900_000_000_000));

        assert!(Held::from_pasted(r#"{"nope":1}"#, &Beside::default(), 0).unwrap_err().contains("no access token"));
        assert!(Held::from_pasted("{broken", &Beside::default(), 0).is_err());
        // The secrets never show in a debug print.
        assert!(!format!("{held:?}").contains("\"a\""));
    }

    /// `#75680`: the address a sign-in lands on, whole or cut short, with a
    /// refresh token beside it or not, is kept as nobody's token.
    #[test]
    fn an_address_on_this_machine_is_never_kept_as_a_token() {
        let with_refresh = Beside { refresh_token: Some("1//refresh-x".into()), ..Beside::default() };
        for address in ["localhost:1455/auth/callback", "127.0.0.1:51121/", "[::1]:1455/auth/callback", "localhost:1455", "http://localhost:1455/auth/callback", "Bearer localhost:1455/auth/callback"] {
            for beside in [&Beside::default(), &with_refresh] {
                assert!(Held::from_pasted(address, beside, 0).unwrap_err().contains("not a token"), "{address}");
            }
        }
        for token in ["ya29.a0AfB_byC", "sk-ant-oat01-abc_DEF-123", "eyJhbGciOi.eyJzdWIi.c2ln", "4/0Ab-code", "opaque:token/with+parts="] {
            for beside in [&Beside::default(), &with_refresh] {
                assert_eq!(Held::from_pasted(token, beside, 0).unwrap().access, token);
            }
        }
        let file = r#"{"tokens":{"access_token":"at-1","refresh_token":"rt-1","account_id":"acc"}}"#;
        assert_eq!(Held::from_pasted(file, &Beside::default(), 0).unwrap().access, "at-1");
    }

    #[test]
    fn google_auth_files_are_given_their_providers_client_and_keep_nothing_in_debug() {
        let providers = crate::providers::registry();
        // Its secret comes from the build or the environment: a stand-in here.
        let mut ag = (*providers.find("google-antigravity").unwrap()).clone();
        ag.oauth.as_mut().unwrap().client_secret.get_or_insert_with(|| "installed-app-secret".into());
        let gc = ag.clone();
        let gc_client = gc.oauth.as_ref().unwrap();
        // A Google `oauth_creds.json` (as Google's Node auth library keeps it): no client in it.
        let creds = r#"{"access_token":"ya29.access-x","refresh_token":"1//refresh-x","expiry_date":1900000000000,"scope":"https://www.googleapis.com/auth/cloud-platform openid","token_type":"Bearer","id_token":"e.y.z"}"#;
        let held = Held::from_pasted_for(creds, &Beside::default(), 0, Some(&gc)).unwrap();
        assert_eq!((held.access.as_str(), held.refresh.as_deref(), held.expires_at), ("ya29.access-x", Some("1//refresh-x"), Some(1_900_000_000_000)));
        assert_eq!(held.token_url.as_deref(), Some("https://oauth2.googleapis.com/token"));
        assert_eq!(held.client_id, gc_client.client_id);
        assert_eq!(held.client_secret, gc_client.client_secret);
        assert_eq!((held.body, held.scope.as_deref(), held.provider.as_deref()), (Body::Form, None, Some("google-antigravity")));
        assert!(held.renewable());
        // A renewal names the client, and no scope.
        let (body, _) = held.renewal();
        assert!(body.contains("client_secret=") && !body.contains("scope="), "the renewal body is the provider's own");
        // A legacy Antigravity `acp_token.json`: what renews it alone, renewed before its first use.
        let acp = format!(r#"{{"client_id":{},"client_secret":{},"refresh_token":"1//refresh-y"}}"#, json!(ag.oauth.as_ref().unwrap().client_id), json!(ag.oauth.as_ref().unwrap().client_secret));
        let held = Held::from_pasted_for(&acp, &Beside::default(), 10, Some(&ag)).unwrap();
        assert_eq!(held.access, PENDING);
        assert!(held.lapsed(10) && held.renewable());
        assert_eq!(held.provider.as_deref(), Some("google-antigravity"));
        // Without its provider, a file that cannot be renewed and has no token is refused.
        assert!(Held::from_pasted(r#"{"refresh_token":"r"}"#, &Beside::default(), 10).is_err());
        // A generic OAuth answer is read as before, and its own client kept.
        let generic = r#"{"access_token":"a","refresh_token":"r","token_uri":"https://oauth2.googleapis.com/token","client_id":"own-client","client_secret":"own-secret"}"#;
        let held = Held::from_pasted_for(generic, &Beside::default(), 0, Some(&gc)).unwrap();
        assert_eq!((held.client_id.as_deref(), held.client_secret.as_deref()), (Some("own-client"), Some("own-secret")));
        // The new fields go with it, and none of the secrets shows in a debug print.
        let mut held = held;
        held.project = Some("proj-secret-1".into());
        held.tier = Some("g1-pro-tier".into());
        held.account_key = Some("key-1".into());
        let back = Held::from_secret(&held.to_secret());
        assert_eq!((back.project.as_deref(), back.tier.as_deref(), back.account_key.as_deref()), (Some("proj-secret-1"), Some("g1-pro-tier"), Some("key-1")));
        let shown = format!("{back:?}");
        for hidden in ["ya29", "\"a\"", "own-secret", "proj-secret-1", "\"r\""] {
            assert!(!shown.contains(hidden), "{hidden} in {shown}");
        }
        assert!(shown.contains("project: true"));
        // A file pasted before these fields existed still reads.
        let old = r#"{"pill_sign_in":1,"access":"t"}"#;
        assert_eq!(Held::from_secret(old).project, None);
    }

    /// A JWT as an OpenAI sign-in hands one out: a header, its claims, and
    /// a signature nobody here checks.
    fn jwt(claims: Value) -> String {
        fn enc(bytes: &[u8]) -> String {
            const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
            let mut out = String::new();
            for chunk in bytes.chunks(3) {
                let n = chunk.iter().fold(0u32, |acc, b| (acc << 8) | *b as u32) << (8 * (3 - chunk.len()));
                for i in 0..=chunk.len() {
                    out.push(A[((n >> (18 - 6 * i)) & 63) as usize] as char);
                }
            }
            out
        }
        format!("{}.{}.sig", enc(br#"{"alg":"RS256"}"#), enc(claims.to_string().as_bytes()))
    }

    #[test]
    fn a_bare_codex_token_gives_its_account_and_when_it_lapses() {
        let token = jwt(json!({ "exp": 1_900_000_000, "https://api.openai.com/auth": { "chatgpt_account_id": "acct-77", "chatgpt_plan_type": "pro" } }));
        let held = Held::from_pasted(&format!("Bearer {token}"), &Beside::default(), 0).unwrap();
        assert_eq!(held.access, token);
        assert_eq!((held.account_id.as_deref(), held.expires_at), (Some("acct-77"), Some(1_900_000_000_000)));
        // What is given wins over what the token says.
        let given = Beside { expires_at: Some(5_000), ..Beside::default() };
        assert_eq!(Held::from_pasted(&token, &given, 0).unwrap().expires_at, Some(5_000));
        // An auth file's own account id wins too; one with none reads it from its id token.
        let file = json!({ "tokens": { "access_token": "opaque", "refresh_token": "r", "id_token": token } }).to_string();
        let held = Held::from_pasted(&file, &Beside::default(), 0).unwrap();
        assert_eq!((held.account_id.as_deref(), held.expires_at), (Some("acct-77"), None), "the id token's lapse is not the access token's");
        let file = json!({ "tokens": { "access_token": token, "account_id": "acct-given" } }).to_string();
        assert_eq!(Held::from_pasted(&file, &Beside::default(), 0).unwrap().account_id.as_deref(), Some("acct-given"));
        // Lapsed already, and nothing renews it: refused.
        let old = jwt(json!({ "exp": 1, "https://api.openai.com/auth": { "chatgpt_account_id": "acct-77" } }));
        assert!(Held::from_pasted(&old, &Beside::default(), 10_000).unwrap_err().contains("lapsed"));
        // A token that is not a JWT is kept as it is, with nothing read from it.
        let plain = Held::from_pasted("sk-ant-oat01-abc", &Beside::default(), 0).unwrap();
        assert_eq!((plain.account_id, plain.expires_at), (None, None));
        assert!(jwt_claims("a.!!.c").is_none() && jwt_claims("a.b").is_none());
        // A renewal's new token says when it lapses, where the answer does not.
        let renewed = held_renewable().renewed(&json!({ "access_token": jwt(json!({ "exp": 1_950_000_000 })) }), 0).unwrap();
        assert_eq!(renewed.expires_at, Some(1_950_000_000_000));
    }

    #[test]
    fn what_was_granted_is_kept_through_attach_and_renewals() {
        let providers = crate::providers::registry();
        let gc = providers.find("google-antigravity").unwrap();
        // A file's `scope` is what was granted; attaching the provider
        // takes `scope` for the renewal and leaves what was granted.
        let creds = r#"{"access_token":"ya29.x","refresh_token":"1//r","expiry_date":1900000000000,"scope":"https://www.googleapis.com/auth/cloud-platform openid"}"#;
        let mut held = Held::from_pasted_for(creds, &Beside::default(), 0, Some(&gc)).unwrap();
        assert_eq!(held.scope, None);
        assert_eq!(held.granted_scope.as_deref(), Some("https://www.googleapis.com/auth/cloud-platform openid"));
        held.attach(&gc);
        assert_eq!(held.granted_scope.as_deref(), Some("https://www.googleapis.com/auth/cloud-platform openid"));
        // A `scopes` list is read too (Claude Code's file).
        let claude = r#"{"claudeAiOauth":{"accessToken":"a1","refreshToken":"r1","expiresAt":1900000000000,"scopes":["user:inference","user:profile"]}}"#;
        assert_eq!(Held::from_pasted(claude, &Beside::default(), 0).unwrap().granted_scope.as_deref(), Some("user:inference user:profile"));
        // A renewal without a scope keeps what was granted; one with a scope says what is granted now.
        let kept = held.renewed(&json!({"access_token": "ya29.y", "expires_in": 60}), 0).unwrap();
        assert_eq!(kept.granted_scope, held.granted_scope);
        let narrowed = held.renewed(&json!({"access_token": "ya29.z", "expires_in": 60, "scope": "https://www.googleapis.com/auth/cloud-platform"}), 0).unwrap();
        assert_eq!(narrowed.granted_scope.as_deref(), Some("https://www.googleapis.com/auth/cloud-platform"));
        // One kept before it was recorded reads as not known, and is written back without it.
        let mut old: Value = serde_json::from_str(&held.to_secret()).unwrap();
        old.as_object_mut().unwrap().remove("granted_scope");
        let old = Held::from_secret(&old.to_string());
        assert_eq!(old.granted_scope, None);
        assert!(!old.to_secret().contains("granted_scope"));
    }

    /// OpenCode's renewals turn its refresh token over, and may name the
    /// org again: a new one is kept, and one that names none keeps the
    /// org (and its name) it had.
    #[test]
    fn a_renewal_keeps_the_org_unless_it_names_another() {
        let mut held = held_renewable();
        held.provider = Some("opencode".into());
        held.account_id = Some("org_1".into());
        held.org_name = Some("Personal".into());
        let kept = held.renewed(&json!({ "access_token": "a2", "refresh_token": "r2", "expires_in": 60 }), 0).unwrap();
        assert_eq!((kept.account_id.as_deref(), kept.org_name.as_deref(), kept.refresh.as_deref()), (Some("org_1"), Some("Personal"), Some("r2")));
        // The same org named again: its name stays.
        let same = held.renewed(&json!({ "access_token": "a4", "org_id": "org_1" }), 0).unwrap();
        assert_eq!((same.account_id.as_deref(), same.org_name.as_deref()), (Some("org_1"), Some("Personal")));
        // Another org: taken, and the old one's name never goes with it.
        let moved = held.renewed(&json!({ "access_token": "a3", "org_id": "org_2" }), 0).unwrap();
        assert_eq!((moved.account_id.as_deref(), moved.org_name), (Some("org_2"), None));
        // Another provider's renewal is never read for an org.
        let mut codex = held_renewable();
        codex.provider = Some("codex".into());
        codex.account_id = Some("acct-9".into());
        let renewed = codex.renewed(&json!({ "access_token": "c2", "org_id": "org_evil" }), 0).unwrap();
        assert_eq!(renewed.account_id.as_deref(), Some("acct-9"));
        // The org's name goes with the sign-in, and an older one without it still reads.
        assert_eq!(Held::from_secret(&kept.to_secret()).org_name.as_deref(), Some("Personal"));
        assert!(!Held::token("t".into()).to_secret().contains("org_name"));
    }

    fn held_renewable() -> Held {
        let beside = Beside { refresh_token: Some("r".into()), token_url: Some("https://auth.openai.com/oauth/token".into()), ..Beside::default() };
        Held::from_pasted("tok", &beside, 0).unwrap()
    }

    #[test]
    fn what_is_given_beside_wins_and_a_lapsed_token_with_no_renewal_is_refused() {
        let beside = Beside { refresh_token: Some("r".into()), expires_at: Some(5_000), token_url: Some("https://auth.openai.com/oauth/token".into()), client_id: Some("c".into()) };
        let held = Held::from_pasted("tok", &beside, 1_000).unwrap();
        assert!(held.renewable());
        assert_eq!(held.expires_at, Some(5_000));
        let bad = Beside { token_url: Some("ftp://x".into()), ..Beside::default() };
        assert!(Held::from_pasted("tok", &bad, 0).is_err());
        let lapsed = Beside { expires_at: Some(500), ..Beside::default() };
        assert!(Held::from_pasted("tok", &lapsed, 1_000).unwrap_err().contains("lapsed"));
    }

    #[test]
    fn a_renewal_is_sent_as_its_provider_wants() {
        let beside = Beside { refresh_token: Some("r t".into()), token_url: Some("https://auth.openai.com/oauth/token".into()), client_id: Some("c".into()), ..Beside::default() };
        let held = Held::from_pasted("tok", &beside, 0).unwrap();
        // Codex's endpoint is sent the scope its own client asks for.
        assert_eq!(held.renewal(), ("grant_type=refresh_token&refresh_token=r%20t&client_id=c&scope=openid%20profile%20email".into(), "application/x-www-form-urlencoded"));
        let json_held = Held { body: Body::Json, ..held.clone() };
        let (body, kind) = json_held.renewal();
        assert_eq!(kind, "application/json");
        assert_eq!(serde_json::from_str::<Value>(&body).unwrap(), json!({"grant_type": "refresh_token", "refresh_token": "r t", "client_id": "c", "scope": "openid profile email"}));
        // Another provider's is sent none.
        let google = Held { token_url: Some("https://oauth2.googleapis.com/token".into()), ..held.clone() };
        assert_eq!(google.renewal().0, "grant_type=refresh_token&refresh_token=r%20t&client_id=c");
        // A Codex auth file's renewal names it too.
        let codex = Held::from_pasted(r#"{"tokens":{"access_token":"a","refresh_token":"r"}}"#, &Beside::default(), 0).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&codex.renewal().0).unwrap()["scope"], "openid profile email");
        // The answer: a new access token; the refresh token stays unless a new one comes.
        let renewed = held.renewed(&json!({"access_token": "new", "expires_in": 60}), 1_000).unwrap();
        assert_eq!((renewed.access.as_str(), renewed.refresh.as_deref(), renewed.expires_at), ("new", Some("r t"), Some(61_000)));
        assert!(held.renewed(&json!({"error": "x"}), 0).is_err());
    }

    #[test]
    fn a_renewal_goes_only_over_https_to_a_providers_token_endpoint() {
        assert_eq!(token_address("https://console.anthropic.com/v1/oauth/token?x=secret").unwrap(), "https://console.anthropic.com/v1/oauth/token");
        assert!(token_address("https://AUTH.openai.com/oauth/token").is_ok());
        for (url, why) in [
            ("http://console.anthropic.com/v1/oauth/token", "HTTPS only"),
            ("https://evil.example/token", "not a token endpoint"),
            ("https://169.254.169.254/latest/meta-data", "inside a network"),
            ("https://10.0.0.5/token", "inside a network"),
            ("https://[fd00::1]/token", "inside a network"),
            ("https://[::ffff:192.168.1.1]/token", "inside a network"),
            ("https://100.100.1.1/token", "inside a network"),
            ("https://user:pass@console.anthropic.com/token", "not an address"),
            ("ftp://console.anthropic.com/token", "HTTPS only"),
            ("not a url", "not an address"),
        ] {
            let refused = token_address(url).unwrap_err();
            assert!(refused.contains(why), "{url}: {refused}");
            assert!(!refused.contains("pass") && !refused.contains("secret"), "{refused}");
        }
        // A loopback endpoint the operator named (here, the tests'): plain HTTP is let through for it alone.
        assert!(token_address("http://127.0.0.1:9/token").is_ok());
        assert!(token_address("http://127.0.0.2:9/token").is_err());
    }

    #[test]
    fn only_an_oauth_errors_code_and_description_are_repeated() {
        assert_eq!(oauth_error(br#"{"error":"invalid_grant","error_description":"Refresh token revoked","echo":"r-secret"}"#), Some(("invalid_grant".into(), ": Refresh token revoked".into())));
        assert_eq!(oauth_error(br#"{"error":{"code":"refresh_token_reused","message":"used already"}}"#), Some(("refresh_token_reused".into(), ": used already".into())));
        assert_eq!(oauth_error(b"<html>r-secret</html>"), None);
        // `"code": null` is read by its type, not dropped.
        assert_eq!(
            oauth_error(br#"{"error":{"message":"Could not validate your token","type":"invalid_grant","param":null,"code":null}}"#),
            Some(("invalid_grant".into(), ": Could not validate your token".into()))
        );
        assert!(lasting("invalid_grant") && lasting("invalid_client") && lasting("refresh_token_expired"));
        assert!(!lasting("temporarily_unavailable") && !lasting("invalid_request") && !lasting("slow_down"));
    }

    /// A token endpoint on a local port that answers each request with the
    /// next of `answers`, and hands back the bodies it was sent.
    pub(crate) async fn endpoint(answers: Vec<(u16, &'static str)>) -> (String, tokio::task::JoinHandle<Vec<String>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/token", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            let mut seen = Vec::new();
            for (status, body) in answers {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    let n = socket.read(&mut buf).await.unwrap();
                    got.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&got).to_string();
                    if let Some(head) = text.find("\r\n\r\n") {
                        let length = text[..head]
                            .lines()
                            .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                            .unwrap_or(0);
                        if got.len() >= head + 4 + length {
                            seen.push(text[head + 4..].to_owned());
                            break;
                        }
                    }
                    if n == 0 {
                        break;
                    }
                }
                let reply = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                socket.write_all(reply.as_bytes()).await.unwrap();
            }
            seen
        });
        (url, task)
    }

    /// An endpoint that says it sends more than it does, and goes away.
    pub(crate) async fn breaking() -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/token", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let _ = socket.read(&mut [0u8; 8192]).await;
            let _ = socket.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 1024\r\nconnection: close\r\n\r\n{\"access").await;
        });
        url
    }

    /// An answer past what is read of one is said to be too long, never to
    /// have broken off; one that did break off is still said so. Either way
    /// the sign-in is kept.
    #[tokio::test]
    async fn a_renewals_answer_too_long_is_told_from_one_broken_off() {
        use crate::remote_mcp::failure;
        let renewer = Renewer::new(Vec::new());
        let renew = |url: String| {
            let beside = Beside { refresh_token: Some("r1".into()), token_url: Some(url), client_id: Some("c".into()), ..Beside::default() };
            let held = Held::from_pasted("old", &beside, 0).unwrap();
            let renewer = &renewer;
            async move { renewer.renew(&held, 10).await }
        };
        let (url, _answering) = endpoint(vec![(200, Box::leak(" ".repeat(MOST + 1).into_boxed_str()))]).await;
        assert_eq!(renew(url.clone()).await, Err(Unrenewed::Later(failure::too_long(&token_address(&url).unwrap(), MOST))));
        let url = breaking().await;
        assert_eq!(renew(url.clone()).await, Err(Unrenewed::Later(failure::broke_off(&token_address(&url).unwrap()))));
    }

    #[tokio::test]
    async fn a_renewal_asks_the_token_endpoint_and_tells_a_refusal_from_a_hiccup() {
        let (url, seen) = endpoint(vec![
            (200, r#"{"access_token":"fresh","refresh_token":"r2","expires_in":3600}"#),
            (503, "busy, and r2 is nobody's business"),
            (429, r#"{"error":"slow_down"}"#),
            (400, r#"{"error":"invalid_request","error_description":"try again"}"#),
            (403, "<html>a wall in the way</html>"),
            (400, r#"{"error":"invalid_grant","error_description":"revoked"}"#),
        ])
        .await;
        let beside = Beside { refresh_token: Some("r1".into()), token_url: Some(url), client_id: Some("c".into()), ..Beside::default() };
        let held = Held::from_pasted("old", &beside, 0).unwrap();
        let renewer = Renewer::new(Vec::new());
        let fresh = renewer.renew(&held, 10).await.unwrap();
        assert_eq!((fresh.access.as_str(), fresh.refresh.as_deref(), fresh.expires_at), ("fresh", Some("r2"), Some(10 + 3_600_000)));
        // Busy, slow, a request it did not like, a wall: for now, never for good, and nothing of the answer but
        // an OAuth error is repeated.
        for _ in 0..4 {
            match renewer.renew(&fresh, 20).await {
                Err(Unrenewed::Later(why)) => assert!(!why.contains("r2") && !why.contains("wall"), "{why}"),
                other => panic!("for now, not {other:?}"),
            }
        }
        assert!(matches!(renewer.renew(&fresh, 30).await, Err(Unrenewed::Refused(why)) if why.ends_with("refused the refresh token: invalid_grant: revoked")));
        let bodies = seen.await.unwrap();
        assert_eq!(bodies[0], "grant_type=refresh_token&refresh_token=r1&client_id=c");
        assert_eq!(bodies[1], "grant_type=refresh_token&refresh_token=r2&client_id=c");
        // An endpoint that does not answer in time: for now.
        let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let held = Held { token_url: Some(format!("http://{}/token", silent.local_addr().unwrap())), ..fresh.clone() };
        let quick = Renewer { within: Duration::from_millis(300), ..Renewer::new(Vec::new()) };
        let raced = tokio::time::timeout(Duration::from_secs(5), quick.renew(&held, 40)).await;
        assert!(matches!(&raced, Ok(Err(Unrenewed::Later(why))) if why.contains("did not answer")), "{raced:?}");
        drop(silent);
        // Nothing to renew with: refused at once, with why.
        assert_eq!(renewer.renew(&Held::from_secret("tok"), 0).await, Err(Unrenewed::Refused("no refresh token was kept with it".into())));
    }
}
