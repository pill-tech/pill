//! A program's own OAuth sign-in, run by the hub itself (`oauth_pkce` with
//! `auth.oauth.token_env`, [`AuthWay::hub_pkce`]): Email's Google and
//! Microsoft ways (XOAUTH2), Zoho Cliq's REST helper, any CLI that reads a
//! short-lived access token from its environment, and a `stdio_mcp` server
//! that reads Google's credentials file (Google Analytics, Google Search
//! Console: `auth.oauth.token_format`).
//!
//! - **The sign-in** goes through the very commands, callback and sheet a
//!   hosted MCP server's does ([`crate::remote_mcp_oauth`]): the owner's
//!   `integration.remote_mcp_oauth_start` on a CLI integration's profile
//!   lands here ([`start`]); its flow ids start [`FLOW_PREFIX`], so
//!   `_poll`, `_finish` and `_cancel` find it ([`owns`]); the hub's
//!   callback (`/oauth/remote-mcp/callback`) stages the browser's return
//!   here too ([`CliFlows::stage_callback`]). PKCE `S256`, a fresh
//!   `state`, the manifest's per-level scopes and its `extra_params`
//!   (`access_type=offline`), the member's own client (`{client_id}`, and a
//!   `{client_secret}` sealed in the start alone). No `resource`
//!   (RFC 8707) is ever sent: Microsoft's v2 endpoint refuses it. The scopes
//!   go in each token request too (the code's and a renewal's) only where
//!   the manifest says the server needs them there
//!   (`scope_in_token_request`: Zendesk), and what is granted, which the
//!   answer must then say, is held to them at every level ([`breach`]).
//! - **Kept sealed.** The tokens, the client and its secret are kept in the
//!   hub's encrypted key store under the profile's sign-in key
//!   ([`crate::remote_mcp::token_key`]): never in the record, a log or an
//!   error, and on a machine only as far as the way's `token_format` says
//!   (below). A profile removed or disconnected lets them go
//!   with it ([`crate::remote_mcp_oauth::sign_in_keys`]); a level lowered
//!   signs it out ([`crate::remote_mcp_oauth::narrowing`]).
//! - **Handed over.** The machine that keeps the profile is given what
//!   `token_format` says ([`delivered_payload`]), in `token_env`, over its
//!   own line, as a profile's secret ([`deliver`]): the short-lived access
//!   token alone, or (`google_authorized_user_file`, for a program that
//!   renews its access token itself) the member's own client, its secret and
//!   the refresh token as Google's credentials JSON, which the machine keeps
//!   with the profile's secrets and writes to a private file for a run
//!   alone. Renewed by the hub before it runs out ([`ensure_fresh`]): before
//!   every owner's test, agent's call and `stdio_mcp` session opened
//!   ([`crate::mcp_proxy::McpHub`]), and every [`REFRESH_EVERY`] for the
//!   triggers a machine polls by itself ([`spawn_refresher`]). A refresh
//!   refused (`invalid_grant`) signs the profile out and takes what was
//!   handed over back from the machine; one refused for its scopes alone
//!   (`invalid_scope`) asks for a new sign-in and keeps this one, which
//!   renews again once the scopes are allowed again, and finds the profile
//!   good again as it does ([`renewed_again`]).
//!   What the browser's return hands the program (`return_params`:
//!   QuickBooks' company) goes in the same order, so the two are always of
//!   one sign-in ([`handed_over`]).
//! - **Taken back.** Each machine handed anything is noted first, sealed
//!   ([`handed`]), and a sign-in let go (signed out, cleared, its level
//!   lowered, its profile removed, or moved to another machine) is owed back
//!   by every one of them, asked again when it reconnects ([`node_back`])
//!   and on every tick until it says it is gone. A sign-in never follows its
//!   profile to another machine: it is made again there ([`apply_move`]).
//! - **Revoked.** One let go that its vendor must be told of (a brokered
//!   one: [`super::oauth_broker`]) is revoked there by whichever took it out
//!   of the key store ([`take_out`]); one the vendor ended itself is not.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use pill_plugin::integration::{check_oauth_authorize_url, check_oauth_extra_params, whole_placeholder, AuthWay, IntegrationOauth, OauthTokenFormat, SecretKind, TokenEndpointAuthMethod, OAUTH_OWN_PARAMS};
use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult, SecretMap};
use pill_proto::{Actor, Applied, CapabilityTier, Command, Envelope, Expect, IntegrationConnectionField, IntegrationConnectionId, IntegrationConnectionRow, IntegrationProfileField, IntegrationProfileId, IntegrationProfileRow, MemberId, NodeId, Output, ProfileAuthState, Rejected, RowKind, RowRef};
use serde_json::{json, Value};
use sha2::Digest as _;

use self::handed::{by_spot, Handed, Handing, Ledger, Place, Spot};
use super::oauth_broker::{self, Confidential};
use super::Entry;
use crate::remote_mcp::{percent_decode, scrub_text, GrantedScope, HttpRequest, KeptGrant, RemoteMcpTokenStore, RemoteMcpTokens, Transport, TOKEN_PREFIX};
use crate::remote_mcp_oauth::{callback_redirect, lowered_since, mark_signed_out, mark_unless_kept, CallbackMode, FINISH_WITHIN, FLOW_TTL, LOWERED_MEANWHILE, MAX_FLOWS, NARROWED_REASON, PASTE_PORT};
use crate::way_in::WayIn;

mod handed;

/// Every CLI sign-in's flow id starts so: `_poll`, `_finish` and `_cancel`
/// send it here ([`owns`]).
pub const FLOW_PREFIX: &str = "opk_";
/// How long before an access token runs out the hub renews it.
pub const REFRESH_AHEAD_MS: i64 = 5 * 60 * 1000;
/// How often the hub looks over its CLI sign-ins for one to renew or hand
/// over again.
pub const REFRESH_EVERY: Duration = Duration::from_secs(60);
/// How long the machine is given to keep a new token.
const DELIVER_WITHIN: Duration = Duration::from_secs(20);
/// The longest an access token is taken to live, whatever a server says.
pub const EXPIRES_MOST_SECS: i64 = 24 * 60 * 60;
/// The longest the refresher waits after a sign-in's refresh failed, doubling
/// from [`REFRESH_EVERY`].
pub const BACKOFF_MOST: Duration = Duration::from_secs(60 * 60);
/// What a profile whose refresh was refused is told.
pub const SIGNED_OUT_REASON: &str = "Sign-in ended, sign in again";
/// What a profile moved to another machine is told: its sign-in never moves
/// with it.
pub const MOVED_REASON: &str = "Moved to another machine, sign in again";
/// What a profile given another way in is told.
pub const WAY_CHANGED_REASON: &str = "Way in changed, sign in again";
/// The longest answer of a token endpoint read.
const TOKEN_ANSWER_MOST: usize = 64 * 1024;
/// Every unknown, another member's or finished flow, said one way.
const NO_FLOW: &str = "that sign-in is not waiting any more: start it again";

/// Whether a flow id is a CLI sign-in's.
pub fn owns(flow_id: &str) -> bool {
    flow_id.starts_with(FLOW_PREFIX)
}

/// Whether `entry`'s way for `provider` is signed in by the hub itself.
pub fn signs_in(entry: &Entry, provider: Option<&str>) -> bool {
    entry.manifest.way(provider).is_ok_and(|way| way.hub_pkce())
}

/// Every variable a profile's machine is handed its sign-in in, its token's
/// first, where the hub signs its way in itself ([`signs_in`]); else none.
pub(crate) fn handed_envs(entry: &Entry, provider: Option<&str>) -> Vec<String> {
    entry.manifest.way(provider).ok().filter(|way| way.hub_pkce()).and_then(|way| way.oauth).map(IntegrationOauth::handed_envs).unwrap_or_default()
}

/// The integration and profile a sign-in's key is of
/// ([`crate::remote_mcp::token_key`]); none for a connection's own.
pub(crate) fn of_key(key: &str) -> Option<(String, IntegrationProfileId)> {
    let (integration, profile) = key.strip_prefix(TOKEN_PREFIX)?.rsplit_once(':')?;
    Some((integration.to_owned(), profile.parse().ok()?))
}

/// `text` with every one of `hidden` out of it, however it was written:
/// as it is, escaped, percent-encoded or in base64.
fn hide(text: &str, hidden: &[String]) -> String {
    scrub_text(&pill_proto::integrations_exec::scrub(text, hidden), hidden)
}

/// What the machine is handed in `token_env` for a kept sign-in, as the
/// way's `auth.oauth.token_format` says: the access token, or Google's
/// `authorized_user` credentials. Fails closed: credentials missing the
/// client's secret or the refresh token are never handed over.
pub fn delivered_payload(format: OauthTokenFormat, kept: &RemoteMcpTokens) -> Result<String, String> {
    match format {
        OauthTokenFormat::AccessToken => Ok(kept.access_token.clone()),
        OauthTokenFormat::GoogleAuthorizedUserFile => {
            let given = |value: &Option<String>, what: &str| value.clone().filter(|value| !value.is_empty()).ok_or_else(|| format!("the sign-in keeps no {what}"));
            let client_secret = given(&kept.client_secret, "client secret")?;
            let refresh_token = given(&kept.refresh_token, "refresh token")?;
            Ok(json!({ "type": "authorized_user", "client_id": kept.client_id, "client_secret": client_secret, "refresh_token": refresh_token }).to_string())
        }
    }
}

/// Everything the machine is handed for a kept sign-in, by variable: what
/// [`delivered_payload`] says in `token_env`, and what the browser's return
/// gave beside it (a company's id).
fn handed_over(token_env: &str, format: OauthTokenFormat, kept: &RemoteMcpTokens) -> Result<BTreeMap<String, String>, String> {
    let mut handed = kept.confidential.as_ref().map(|kept| kept.params.clone()).unwrap_or_default();
    handed.insert(token_env.to_owned(), delivered_payload(format, kept)?);
    Ok(handed)
}

// ------------------------------------------------------------------ flows

/// One CLI sign-in waiting for the browser's return. Its `Debug` shows no
/// verifier, secret or code.
#[derive(Clone)]
struct CliFlow {
    member: MemberId,
    integration_id: String,
    profile_id: String,
    slug: String,
    provider: Option<String>,
    node: NodeId,
    /// Whether the profile (or its connection) named its machine as it
    /// started; one that named none runs where it is called.
    pinned: bool,
    tier: CapabilityTier,
    /// The profile's level as it started: `tier` is another only where the
    /// sign-in is to change it. One lowered since, below `tier`, is never
    /// raised back ([`set_level`]).
    started_tier: CapabilityTier,
    state: String,
    /// None: a confidential client whose server takes no PKCE.
    verifier: Option<String>,
    /// Where the browser ends up: what its return is held to.
    redirect_uri: String,
    /// The redirect the vendor was sent, and trades the code against: the
    /// same, unless a broker sends the browser on ([`oauth_broker`]).
    vendor_redirect: String,
    /// How a brokered sign-in is renewed and revoked.
    confidential: Option<Confidential>,
    /// The authorization address's origin: an `iss` the return names must
    /// be it (RFC 9207).
    authorize_origin: String,
    token_url: String,
    client_id: String,
    client_secret: Option<String>,
    scopes: Vec<String>,
    /// Its way's own words, as they were when it started: what its return
    /// must hand over ([`oauth_broker::params_of`]).
    oauth: IntegrationOauth,
    /// The scopes as the token request names them, for a way whose server
    /// needs them there (`scope_in_token_request`): the grant is then held
    /// to them at every level.
    token_scope: Option<String>,
    token_env: String,
    lapses_at: Instant,
    staged: Option<String>,
    called_back: bool,
    /// Being finished until then at most ([`FINISH_WITHIN`] and a little):
    /// past it the flow is let go, whatever its task did.
    finishing_until: Option<Instant>,
    outcome: Option<(Result<(), String>, Instant)>,
}

impl std::fmt::Debug for CliFlow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CliFlow")
            .field("integration_id", &self.integration_id)
            .field("profile_id", &self.profile_id)
            .field("tier", &self.tier)
            .field("redirect_uri", &self.redirect_uri)
            .field("client_id", &self.client_id)
            .field("client_secret", &self.client_secret.as_ref().map(|_| "<sealed>"))
            .field("scopes", &self.scopes)
            .field("staged", &self.staged.is_some())
            .finish_non_exhaustive()
    }
}

/// How a flow stands for its poll or finish.
enum Next {
    Pending,
    Expired,
    Finish(Box<CliFlow>, String),
    Ended(Result<(), String>),
}

/// The CLI sign-ins waiting, by flow id, beside the hosted servers' own
/// ([`crate::remote_mcp_oauth::RemoteMcpOauthRegistry`]): in memory alone,
/// bounded, never written. Also what the hub last handed each machine, by
/// sign-in key (a hash of the whole payload, never the token), and one lock
/// per sign-in so two
/// refreshes never race a rotating refresh token.
#[derive(Default)]
pub struct CliFlows {
    flows: Mutex<HashMap<String, CliFlow>>,
    /// What each machine was last handed, by sign-in key, machine and the
    /// slug it is kept under there.
    delivered: Mutex<HashMap<(String, String, String), [u8; 32]>>,
    /// Which machines hold what they were handed, kept ([`handed`]).
    ledger: Ledger,
    turns: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Sign-ins whose refresh failed: how often in a row, and when the
    /// refresher tries again ([`BACKOFF_MOST`]).
    backoff: Mutex<HashMap<String, (u32, Instant)>>,
    /// The flows being finished, by flow id.
    finishes: Mutex<HashMap<String, Finish>>,
    /// The discovery documents read ([`oauth_broker::discover`]), and when.
    discovered: Mutex<HashMap<String, (Instant, Value)>>,
}

impl std::fmt::Debug for CliFlows {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CliFlows").field("flows", &self.lock().len()).finish()
    }
}

impl CliFlows {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, CliFlow>> {
        self.flows.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn sweep(flows: &mut HashMap<String, CliFlow>, now: Instant) {
        flows.retain(|_, flow| match (&flow.outcome, flow.finishing_until) {
            (Some((_, until)), _) => now < *until,
            (None, Some(until)) => now < until + Duration::from_secs(60),
            (None, None) => now < flow.lapses_at + Duration::from_secs(60),
        });
    }

    fn add(&self, id: &str, flow: CliFlow) -> Result<(), Rejected> {
        let mut flows = self.lock();
        Self::sweep(&mut flows, Instant::now());
        if flows.len() >= MAX_FLOWS {
            return Err(Rejected::Failed { error: format!("{MAX_FLOWS} sign-ins are waiting already: finish or stop one, then retry") });
        }
        flows.insert(id.to_owned(), flow);
        Ok(())
    }

    /// Puts a browser's return beside the flow whose `state` it carries,
    /// once: compared in constant time with every flow's.
    pub fn stage_callback(&self, state: &str, query: &str) -> bool {
        if state.is_empty() || query.len() > crate::remote_mcp_oauth::CALLBACK_QUERY_MOST {
            return false;
        }
        let now = Instant::now();
        let mut flows = self.lock();
        Self::sweep(&mut flows, now);
        let mut found = None;
        for (id, flow) in flows.iter() {
            if same(flow.state.as_bytes(), state.as_bytes()) {
                found = Some(id.clone());
            }
        }
        let Some(flow) = found.and_then(|id| flows.get_mut(&id)) else { return false };
        if flow.called_back || flow.finishing_until.is_some() || flow.outcome.is_some() || now >= flow.lapses_at {
            return false;
        }
        flow.called_back = true;
        flow.staged = Some(query.to_owned());
        true
    }

    fn begin(&self, id: &str, member: &MemberId, returned: Option<String>) -> Result<Next, Rejected> {
        let now = Instant::now();
        let mut flows = self.lock();
        Self::sweep(&mut flows, now);
        let Some(flow) = flows.get_mut(id).filter(|flow| &flow.member == member) else { return Err(Rejected::invalid(NO_FLOW)) };
        if let Some((outcome, _)) = &flow.outcome {
            return Ok(Next::Ended(outcome.clone()));
        }
        if let Some(until) = flow.finishing_until {
            if now < until {
                return Ok(Next::Pending);
            }
            // A finish that never concluded (its task gone): let go.
            flows.remove(id);
            return Ok(Next::Expired);
        }
        if now >= flow.lapses_at {
            flows.remove(id);
            return Ok(Next::Expired);
        }
        let returned = match returned {
            Some(pasted) => checked_return(&pasted, &flow.redirect_uri, &flow.state).map_err(Rejected::invalid)?,
            None => match flow.staged.take() {
                Some(query) => format!("{}?{query}", flow.redirect_uri),
                None => return Ok(Next::Pending),
            },
        };
        flow.finishing_until = Some(now + FINISH_WITHIN + Duration::from_secs(5));
        Ok(Next::Finish(Box::new(flow.clone()), returned))
    }

    fn conclude(&self, id: &str, outcome: Result<(), String>) {
        if let Some(flow) = self.lock().get_mut(id) {
            flow.outcome = Some((outcome, Instant::now() + Duration::from_secs(60)));
            flow.finishing_until = None;
            flow.staged = None;
            flow.verifier = None;
            flow.client_secret = None;
        }
    }

    /// Whether the flow `id` still waits for its return: in time, not being
    /// finished nor ended.
    pub(crate) fn waits(&self, id: &str) -> bool {
        let now = Instant::now();
        self.lock().get(id).is_some_and(|flow| flow.outcome.is_none() && flow.finishing_until.is_none() && now < flow.lapses_at)
    }

    fn holds(&self, id: &str) -> bool {
        self.lock().get(id).is_some_and(|flow| flow.outcome.is_none())
    }

    fn finishes(&self) -> std::sync::MutexGuard<'_, HashMap<String, Finish>> {
        self.finishes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The flow `id` of `profile` begins to be finished ([`Finishing`]).
    fn finishing(&self, id: &str, profile: &str) -> Finishing<'_> {
        self.finishes().insert(id.to_owned(), Finish { profile: profile.to_owned(), lowering: false, left: Vec::new() });
        Finishing { flows: self, id: id.to_owned() }
    }

    /// Sign-ins of `profile` let go, left to a flow of it being finished
    /// now: the one that is lowering its level, where one is. What that
    /// profile keeps in the end says which of them are revoked. Given back
    /// where none is being finished: their caller's to revoke.
    pub(crate) fn leave_to_finish(&self, profile: &str, tokens: Vec<RemoteMcpTokens>) -> Vec<RemoteMcpTokens> {
        let mut finishes = self.finishes();
        let taker = finishes.values_mut().filter(|finish| finish.profile == profile).max_by_key(|finish| finish.lowering);
        match taker {
            Some(finish) => {
                finish.left.extend(tokens);
                Vec::new()
            }
            None => tokens,
        }
    }

    fn cancel(&self, id: &str, member: &MemberId) -> bool {
        let mut flows = self.lock();
        if flows.get(id).is_some_and(|flow| &flow.member == member) {
            flows.remove(id);
            return true;
        }
        false
    }

    pub(crate) fn turn(&self, key: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut turns = self.turns.lock().unwrap_or_else(PoisonError::into_inner);
        if turns.len() > 1024 {
            turns.retain(|_, lock| Arc::strong_count(lock) > 1);
        }
        turns.entry(key.to_owned()).or_default().clone()
    }

    /// Whether a refresh, a delivery or a sign-out of `key` ever ran here.
    fn turned(&self, key: &str) -> bool {
        self.turns.lock().unwrap_or_else(PoisonError::into_inner).contains_key(key)
    }

    fn delivered(&self) -> std::sync::MutexGuard<'_, HashMap<(String, String, String), [u8; 32]>> {
        self.delivered.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn was_delivered(&self, key: &str, node: &NodeId, slug: &str, payload: &str) -> bool {
        self.delivered().get(&(key.to_owned(), node.as_str().to_owned(), slug.to_owned())) == Some(&digest(payload))
    }

    /// Whether `node` was handed anything under `key`.
    fn was_handed_any(&self, key: &str, node: &NodeId) -> bool {
        self.delivered().keys().any(|(kept, at, _)| kept == key && at == node.as_str())
    }

    /// What `node` keeps under `slug` for `key` ([`delivered_payload`]).
    fn mark_delivered(&self, key: &str, node: &NodeId, slug: &str, payload: &str) {
        self.delivered().insert((key.to_owned(), node.as_str().to_owned(), slug.to_owned()), digest(payload));
    }

    /// What every machine was handed under `key`, forgotten: a sign-in let
    /// go, so one kept again is always handed over.
    pub(crate) fn forget_marks(&self, key: &str) {
        self.delivered().retain(|(kept, _, _), _| kept != key);
    }

    /// What a machine was handed at `spot`, forgotten: it is gone there.
    fn forget_at(&self, spot: &Spot) {
        self.delivered().retain(|(key, node, slug), _| node != spot.node.as_str() || *slug != spot.slug || !of_integration(key, &spot.integration));
    }

    /// `node` said why it did not run something: where a profile's required
    /// secret is missing there ([`pill_proto::integrations_exec::missing_secrets_said`]),
    /// what the hub remembers handing it is forgotten, so the next call
    /// hands it over again.
    pub(crate) fn missed(&self, node: &NodeId, why: &str) {
        self.delivered().retain(|(key, at, slug), _| {
            let integration = key.strip_prefix(TOKEN_PREFIX).and_then(|key| key.rsplit_once(':')).map_or("", |(integration, _)| integration);
            at != node.as_str() || !why.contains(&pill_proto::integrations_exec::missing_secrets_said(integration, slug))
        });
    }

    /// The discovery document at `url`, where one was read within
    /// [`oauth_broker::DISCOVERY_FOR`].
    pub(super) fn discovered(&self, url: &str) -> Option<Value> {
        self.discovered.lock().unwrap_or_else(PoisonError::into_inner).get(url).filter(|(at, _)| at.elapsed() < oauth_broker::DISCOVERY_FOR).map(|(_, document)| document.clone())
    }

    /// Keeps a document read now; one still fresh keeps its own time.
    pub(super) fn keep_discovered(&self, url: &str, document: Value) {
        let mut kept = self.discovered.lock().unwrap_or_else(PoisonError::into_inner);
        if kept.get(url).is_none_or(|(at, _)| at.elapsed() >= oauth_broker::DISCOVERY_FOR) {
            kept.insert(url.to_owned(), (Instant::now(), document));
        }
    }

    /// Whether the refresher waits on `key` still (a refresh that failed).
    fn backing_off(&self, key: &str, now: Instant) -> bool {
        self.backoff.lock().unwrap_or_else(PoisonError::into_inner).get(key).is_some_and(|(_, next)| now < *next)
    }

    /// A refresh of `key` failed (`ok: false`) or worked: the next try put
    /// off, doubling from [`REFRESH_EVERY`] to [`BACKOFF_MOST`], or now.
    fn refreshed(&self, key: &str, ok: bool, now: Instant) {
        let mut backoff = self.backoff.lock().unwrap_or_else(PoisonError::into_inner);
        if ok {
            backoff.remove(key);
            return;
        }
        let failures = backoff.get(key).map_or(0, |(failures, _)| *failures).saturating_add(1);
        let wait = REFRESH_EVERY.saturating_mul(1u32 << failures.min(6)).min(BACKOFF_MOST);
        backoff.insert(key.to_owned(), (failures, now + wait));
    }

    /// How many flows wait: for tests.
    #[doc(hidden)]
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    /// Whether none waits: for tests.
    #[doc(hidden)]
    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }
}

/// A flow being finished, as [`CliFlows::finishes`] keeps it.
struct Finish {
    profile: String,
    /// It is lowering its profile's level now ([`set_level`]).
    lowering: bool,
    /// The sign-ins left to it ([`CliFlows::leave_to_finish`]).
    left: Vec<RemoteMcpTokens>,
}

/// One flow being finished, until it [ends](Finishing::end) or is dropped.
struct Finishing<'a> {
    flows: &'a CliFlows,
    id: String,
}

impl Finishing<'_> {
    /// Whether it is this one that lowers its profile's level now.
    fn lowering(&self, now: bool) {
        if let Some(finish) = self.flows.finishes().get_mut(&self.id) {
            finish.lowering = now;
        }
    }

    /// Finished: what was left to it. Nothing is from here on.
    fn end(&self) -> Vec<RemoteMcpTokens> {
        self.flows.finishes().remove(&self.id).map(|finish| finish.left).unwrap_or_default()
    }
}

impl Drop for Finishing<'_> {
    fn drop(&mut self) {
        self.end();
    }
}

fn of_integration(key: &str, integration: &str) -> bool {
    key.strip_prefix(TOKEN_PREFIX).and_then(|key| key.rsplit_once(':')).is_some_and(|(kept, _)| kept == integration)
}

fn digest(payload: &str) -> [u8; 32] {
    sha2::Sha256::digest(payload.as_bytes()).into()
}

fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |diff, (x, y)| diff | (x ^ y)) == 0
}

fn random(bytes: usize) -> Result<String, Rejected> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|err| Rejected::Failed { error: format!("no random bytes: {err}") })?;
    Ok(crate::oauth::base64url(&buf))
}

/// `application/x-www-form-urlencoded`, every byte but the unreserved ones.
pub fn form(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// An address's origin (`https://host[:port]`), lower case; none for one
/// that is not `https://`.
fn origin_of(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let host = rest.split(['/', '?', '#']).next().filter(|host| !host.is_empty() && !host.contains('@'))?;
    Some(format!("https://{}", host.to_ascii_lowercase()))
}

// ------------------------------------------------------------ the address

/// The authorization address for one CLI sign-in: the `code` response type,
/// the member's client, the redirect, the scopes, the `state`, PKCE `S256`
/// (where there is a verifier: a confidential client's server may take none),
/// and the manifest's own `extra_params`. No `resource`.
///
/// Both were checked when the manifest was read (an address a discovery
/// document names never was), and are held to the same rules again here: an address with a query or a fragment
/// ([`check_oauth_authorize_url`]), or a parameter that is not plain or is
/// reserved for the sign-in itself ([`check_oauth_extra_params`]), stops
/// the sign-in, never dropped and never sent.
#[allow(clippy::too_many_arguments)]
pub fn authorize_url(authorize: &str, client_id: &str, redirect_uri: &str, scopes: &[String], joiner: &str, state: &str, verifier: Option<&str>, extra: &BTreeMap<String, String>) -> Result<String, String> {
    check_oauth_authorize_url("auth.oauth.authorize_url", authorize)?;
    if let Some(why) = check_oauth_extra_params("auth.oauth.extra_params", extra, OAUTH_OWN_PARAMS).into_iter().next() {
        return Err(why);
    }
    let mut pairs: Vec<(&str, String)> = vec![
        ("response_type", "code".into()),
        ("client_id", client_id.into()),
        ("redirect_uri", redirect_uri.into()),
        ("state", state.into()),
    ];
    if let Some(verifier) = verifier {
        pairs.push(("code_challenge", crate::oauth::base64url(&sha2::Sha256::digest(verifier.as_bytes()))));
        pairs.push(("code_challenge_method", "S256".into()));
    }
    if !scopes.is_empty() {
        pairs.push(("scope", scopes.join(joiner)));
    }
    pairs.extend(extra.iter().map(|(key, value)| (key.as_str(), value.clone())));
    let query = pairs.iter().map(|(key, value)| format!("{key}={}", form(value))).collect::<Vec<_>>().join("&");
    Ok(format!("{authorize}?{query}"))
}

/// A pasted (or staged) address as this flow's return
/// ([`crate::remote_mcp::canonicalize_pasted_return`]): its own redirect
/// address, its `state` (constant time), and a `code` or `error`.
pub fn checked_return(returned: &str, redirect_uri: &str, state: &str) -> Result<String, String> {
    const NO_CODE: &str = "that address carries no sign-in code: paste the whole address from the address bar";
    let returned = crate::remote_mcp::canonicalize_pasted_return(returned, redirect_uri, "that is not the address this sign-in sends you back to", NO_CODE)?;
    let query = returned.split_once('?').map(|(_, query)| query).unwrap_or_default();
    let said = crate::remote_mcp_oauth::state_of(query).unwrap_or_default();
    if !same(said.as_bytes(), state.as_bytes()) {
        return Err("that address is from another sign-in: paste the one this sign-in sent you to".into());
    }
    let has = |key: &str| query.split('&').any(|pair| pair.split_once('=').is_some_and(|(k, v)| percent_decode(k) == key && !v.is_empty()));
    if !has("code") && !has("error") {
        return Err(NO_CODE.into());
    }
    Ok(returned)
}

/// The code a return carries: its `state` again, no `error`, no parameter
/// twice, and an `iss` (RFC 9207) only of the authorization address's own
/// origin.
pub fn code_of(returned: &str, redirect_uri: &str, state: &str, authorize_origin: &str) -> Result<String, String> {
    let returned = checked_return(returned, redirect_uri, state)?;
    let query = returned.split_once('?').map(|(_, query)| query).unwrap_or_default();
    let mut params = BTreeMap::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if params.insert(percent_decode(key), percent_decode(value)).is_some() {
            return Err("that address names a parameter twice".into());
        }
    }
    if let Some(iss) = params.get("iss") {
        if origin_of(iss).as_deref() != Some(authorize_origin) {
            return Err("that address is from another sign-in server (its iss differs)".into());
        }
    }
    if let Some(error) = params.get("error") {
        let code: String = error.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(64).collect();
        return Err(if code == "access_denied" { "you did not approve the sign-in".into() } else { format!("the sign-in server refused the sign-in: {code}") });
    }
    params.remove("code").filter(|code| !code.is_empty()).ok_or_else(|| "that address carries no sign-in code".into())
}

// ------------------------------------------------------------- the tokens

/// What a token endpoint gave. Its `Debug` shows no token.
#[derive(Clone, PartialEq, Eq)]
pub struct Granted {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: Option<i64>,
    /// The answer's `scope` alone, as it was written ([`scope_said`]).
    pub scope: GrantedScope,
}

impl std::fmt::Debug for Granted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Granted").field("refresh_token", &self.refresh_token.is_some()).field("expires_in", &self.expires_in).field("scope", &self.scope).finish_non_exhaustive()
    }
}

/// A token request to `token_url`: `fields`, the client's id, and its
/// secret in the form where it has one (`client_secret_post`). No
/// `resource`.
pub fn token_request(token_url: &str, client_id: &str, client_secret: Option<&str>, mut fields: Vec<(&'static str, String)>) -> Result<HttpRequest, String> {
    pill_plugin::integration::check_runtime_public_https("token_url", token_url)?;
    fields.push(("client_id", client_id.to_owned()));
    if let Some(secret) = client_secret.filter(|secret| !secret.is_empty()) {
        fields.push(("client_secret", secret.to_owned()));
    }
    let body = fields.iter().map(|(key, value)| format!("{key}={}", form(value))).collect::<Vec<_>>().join("&");
    Ok(HttpRequest { method: "POST", url: token_url.to_owned(), headers: vec![("content-type".to_owned(), "application/x-www-form-urlencoded".to_owned()), ("accept".to_owned(), "application/json".to_owned())], body: body.into_bytes() })
}

/// A token endpoint's answer read: an `error` (Zoho's comes with `200`)
/// refused by its code alone, never the text a server echoed back.
pub fn read_granted(status: u16, body: &[u8], what: &str) -> Result<Granted, String> {
    if body.len() > TOKEN_ANSWER_MOST {
        return Err(format!("the sign-in server's answer to the {what} is too long"));
    }
    let value: Value = serde_json::from_slice(body).map_err(|_| format!("the sign-in server answered the {what} with {status} and no JSON"))?;
    if let Some(error) = value.get("error").and_then(Value::as_str) {
        let code: String = error.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(64).collect();
        return Err(format!("the sign-in server refused the {what}: {code}"));
    }
    if !(200..300).contains(&status) {
        return Err(format!("the sign-in server answered the {what} with {status}"));
    }
    let access_token = value.get("access_token").and_then(Value::as_str).filter(|token| !token.is_empty()).ok_or_else(|| format!("the sign-in server answered the {what} with no access token"))?;
    if let Some(kind) = value.get("token_type").and_then(Value::as_str) {
        if !kind.eq_ignore_ascii_case("bearer") {
            return Err("the sign-in server gave a token that is not a bearer token".into());
        }
    }
    // Seconds; Zoho's older answers give `expires_in` in milliseconds and
    // `expires_in_sec` beside it, which is preferred. Never past a day, so a
    // server answering in other units still renews.
    let secs = |key: &str| match value.get(key) {
        Some(Value::Number(n)) => n.as_i64(),
        Some(Value::String(text)) => text.parse().ok(),
        _ => None,
    };
    let expires_in = secs("expires_in_sec").or_else(|| secs("expires_in")).map(|secs| secs.min(EXPIRES_MOST_SECS));
    Ok(Granted {
        access_token: access_token.to_owned(),
        refresh_token: value.get("refresh_token").and_then(Value::as_str).filter(|token| !token.is_empty()).map(str::to_owned),
        expires_in: expires_in.filter(|secs| *secs > 0),
        scope: scope_said(value.get("scope")),
    })
}

/// A token answer's `scope`: left out (or `null`, which says no more, as
/// [`GrantedScope::of`] reads it), text, or something else, which says
/// nothing readable and is never taken as left out.
fn scope_said(answered: Option<&Value>) -> GrantedScope {
    match answered {
        None | Some(Value::Null) => GrantedScope::Unsaid,
        Some(Value::String(text)) => GrantedScope::Said(text.clone()),
        Some(_) => GrantedScope::Unreadable,
    }
}

/// Why a grant is not kept ([`breach`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breach {
    /// The answer does not say, readably, what it granted.
    Unclear,
    /// More than reading, at Read-only.
    PastReading,
    /// More than was asked for, at another level.
    PastAsked,
}

/// Whether a grant is one to keep, for a sign-in at `tier` that asked for
/// `asked`. A `scope` that is there and is not text is refused always. One
/// left out (or `null`) grants what was asked for (RFC 6749 5.1), and a level past
/// Read-only is not held to its scopes, unless `strict`
/// (`scope_in_token_request`): then the answer must name a scope, and no
/// more than `asked`, at every level.
pub fn breach(granted: &GrantedScope, asked: &[String], tier: CapabilityTier, strict: bool) -> Option<Breach> {
    let said = match granted {
        GrantedScope::Unreadable => return Some(Breach::Unclear),
        GrantedScope::Unsaid => None,
        GrantedScope::Said(said) => Some(said.as_str()),
    };
    if strict && said.is_none_or(|said| said.split([' ', ',']).all(|scope| scope.trim().is_empty())) {
        return Some(Breach::Unclear);
    }
    let read_only = tier == CapabilityTier::ReadOnly;
    if (read_only || strict) && !granted_within(said, asked) {
        return Some(if read_only { Breach::PastReading } else { Breach::PastAsked });
    }
    None
}

/// Whether a granted scope (space or comma separated, where a server says
/// one) holds no more than was asked for: each granted scope one asked for,
/// whole, without case. A granted scope with no `/` of its own may name an
/// asked resource scope by its own last segment (`IMAP.AccessAsUser.All`
/// for `https://outlook.office.com/IMAP.AccessAsUser.All`), never an empty
/// one. `offline_access`, `openid`, `profile` and `email` grant no reach of
/// their own.
pub fn granted_within(granted: Option<&str>, asked: &[String]) -> bool {
    let Some(granted) = granted else { return true };
    let asked: Vec<String> = asked.iter().map(|scope| scope.to_ascii_lowercase()).collect();
    granted.split([' ', ',']).filter(|scope| !scope.is_empty()).all(|scope| {
        let lower = scope.to_ascii_lowercase();
        if matches!(lower.as_str(), "offline_access" | "openid" | "profile" | "email") || asked.contains(&lower) {
            return true;
        }
        !lower.contains('/') && asked.iter().any(|whole| whole.rsplit_once('/').is_some_and(|(_, last)| !last.is_empty() && last == lower))
    })
}

async fn post<T: Transport>(transport: &T, request: HttpRequest, what: &str, hidden: &[String]) -> Result<Granted, String> {
    let response = transport.send(request).await.map_err(|why| hide(&format!("the sign-in server could not be reached for the {what}: {why}"), hidden))?;
    read_granted(response.status, &response.body, &oauth_broker::traced(what, &response)).map_err(|why| hide(&why, hidden))
}

/// Trades a code for tokens, with its verifier (where it was sent a
/// challenge) and redirect, and the scopes where the server needs them named
/// again (`scope`).
#[allow(clippy::too_many_arguments)]
pub async fn exchange<T: Transport>(transport: &T, token_url: &str, client_id: &str, client_secret: Option<&str>, code: &str, verifier: Option<&str>, redirect_uri: &str, scope: Option<&str>) -> Result<Granted, String> {
    let mut fields = vec![("grant_type", "authorization_code".to_owned()), ("code", code.to_owned()), ("redirect_uri", redirect_uri.to_owned())];
    fields.extend(verifier.map(|verifier| ("code_verifier", verifier.to_owned())));
    fields.extend(scope.filter(|scope| !scope.is_empty()).map(|scope| ("scope", scope.to_owned())));
    let hidden: Vec<String> = [Some(code.to_owned()), client_secret.map(str::to_owned)].into_iter().flatten().collect();
    post(transport, token_request(token_url, client_id, client_secret, fields)?, "code", &hidden).await
}

/// Renews a sign-in with its refresh token, naming the scopes it was signed
/// in with where the server needs them named again (`scope`).
pub async fn refresh<T: Transport>(transport: &T, kept: &RemoteMcpTokens, scope: Option<&str>) -> Result<Granted, String> {
    let token = kept.refresh_token.clone().ok_or("the sign-in keeps no refresh token: sign in again")?;
    let mut fields = vec![("grant_type", "refresh_token".to_owned()), ("refresh_token", token)];
    fields.extend(scope.filter(|scope| !scope.is_empty()).map(|scope| ("scope", scope.to_owned())));
    post(transport, token_request(&kept.token_endpoint, &kept.client_id, kept.client_secret.as_deref(), fields)?, "refresh token", &kept.secrets()).await
}

// ------------------------------------------------------------ the redirect

/// The top-level names a vendor never takes a web redirect to: a tailnet's
/// or a LAN's own, reserved or test names (none is on the Public Suffix
/// List, which Google holds a Web client's redirect to).
pub const PRIVATE_TLDS: &[&str] = &["tail", "local", "internal", "lan", "home", "corp", "intranet", "private", "localdomain", "localhost", "test", "invalid", "example", "arpa"];

/// The loopback address a sign-in's browser comes back to when it is pasted
/// back: nothing answers there, and the address bar holds the code.
pub fn paste_redirect() -> String {
    format!("http://127.0.0.1:{PASTE_PORT}/")
}

/// Whether the hub's callback at `redirect` (an address [`callback_redirect`]
/// made) is one a vendor takes: on this machine (`http://` loopback), or
/// `https://` on a name whose top-level label is a public one, never a
/// single label nor one of [`PRIVATE_TLDS`].
pub fn public_callback(redirect: &str) -> bool {
    if redirect.starts_with("http://") {
        return true;
    }
    let Some(rest) = redirect.strip_prefix("https://") else { return false };
    let host = rest.split(['/', ':']).next().unwrap_or_default().to_ascii_lowercase();
    let labels: Vec<&str> = host.split('.').filter(|label| !label.is_empty()).collect();
    labels.len() >= 2 && labels.last().is_some_and(|tld| !PRIVATE_TLDS.contains(tld))
}

/// Where a CLI sign-in's browser comes back, and how ([`CallbackMode`]): the
/// way's pin (`auth.oauth.redirect`), and the origin the screen is open on
/// where it gave one. The very address sent to the vendor, which the sheet
/// shows alone ([`paste_redirect`] or the hub's own callback).
pub fn redirect_for(pin: pill_plugin::integration::OauthRedirect, origin: Option<&str>) -> Result<(CallbackMode, String), String> {
    if pin == pill_plugin::integration::OauthRedirect::Loopback {
        return Ok((CallbackMode::Paste, paste_redirect()));
    }
    // An origin the hub's callback cannot sit on, or one no vendor takes,
    // falls back to the loopback address pasted back: never a refusal.
    match origin.map(callback_redirect) {
        Some(Ok(redirect)) if public_callback(&redirect) => Ok((CallbackMode::Hub, redirect)),
        _ => Ok((CallbackMode::Paste, paste_redirect())),
    }
}

/// The authorization servers whose loopback clients take any port (RFC 8252
/// §7.3): Google's Desktop clients. Any other is sent only the address its
/// client was made with.
const ANY_LOOPBACK_PORT: &[&str] = &["https://accounts.google.com"];

/// `redirect` moved to `port`, where the caller listens on it itself: only a
/// loopback address pasted back, of a server that takes any port.
fn on_port(mode: CallbackMode, redirect: String, port: Option<u16>, authorize: &str) -> String {
    match port {
        Some(port) if mode == CallbackMode::Paste && origin_of(authorize).is_some_and(|origin| ANY_LOOPBACK_PORT.contains(&origin.as_str())) => crate::oauth_capture::client_redirect(port),
        _ => redirect,
    }
}

// ------------------------------------------------------------- commands

fn texts(args: &Value, key: &str) -> Result<BTreeMap<String, String>, Rejected> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(BTreeMap::new()),
        Some(Value::Object(map)) => map
            .iter()
            .map(|(name, value)| match value {
                Value::String(text) if text.len() <= 8 * 1024 => Ok((name.clone(), text.clone())),
                _ => Err(Rejected::invalid(format!("each of `{key}` is text"))),
            })
            .collect(),
        Some(_) => Err(Rejected::invalid(format!("`{key}` is an object of text values"))),
    }
}

/// The member's own value for a `{name}` the manifest names whole, else
/// the text as written.
fn filled(text: &str, values: &BTreeMap<String, String>) -> Option<String> {
    match whole_placeholder(text) {
        Some(name) => values.get(&name).map(|value| value.trim().to_owned()).filter(|value| !value.is_empty()),
        None => Some(text.to_owned()),
    }
}

/// The client's id for a profile's `values`: written out, or its field's. A
/// select's is one of its own options ([`AuthWay::check_select_value`]).
fn client_id_of(way: &AuthWay<'_>, values: &BTreeMap<String, String>) -> Result<String, String> {
    let written = way.oauth.and_then(|oauth| oauth.client_id.as_deref()).unwrap_or_default();
    let id = filled(written, values).filter(|id| !id.is_empty()).ok_or("enter the OAuth client ID first")?;
    if let Some(input) = whole_placeholder(written) {
        way.check_select_value(&input, &id)?;
    }
    Ok(id)
}

/// `integration.remote_mcp_oauth_start` on a profile of a CLI integration
/// whose way the hub signs in ([`signs_in`]).
pub(crate) async fn start(way: &WayIn, member: &MemberId, args: &Value) -> Result<Output, Rejected> {
    let target = super::target_of(way, args, true).await?;
    let (entry, row) = (target.entry, target.row.ok_or_else(|| Rejected::invalid("name the `profile_id` to sign in"))?);
    let provider = row.provider.clone().or(super::opt_text(args, "provider")?);
    let auth_way: AuthWay<'_> = entry.manifest.way(provider.as_deref()).map_err(Rejected::invalid)?;
    if !auth_way.hub_pkce() {
        return Err(Rejected::invalid(format!("{} does not sign in through Pill here", entry.name())));
    }
    let oauth = auth_way.oauth.ok_or_else(|| Rejected::invalid("auth.oauth is missing"))?;
    let token_env = oauth.token_env.clone().ok_or_else(|| Rejected::invalid("auth.oauth.token_env is missing"))?;
    // As a hosted server's: a profile's own level is held down to what is
    // offered now; one asked outright, or below them all, is refused here.
    let offered = entry.offered_tiers();
    let tier = crate::remote_mcp_oauth::sign_in_tier(args.get("tier"), Some(row.capability_tier), &offered)?;
    if !offered.contains(&tier) {
        return Err(Rejected::invalid(format!("{} offers no {} level", entry.name(), tier.as_str())));
    }
    let given = texts(args, "fields")?;
    let fields = if given.is_empty() { row.fields.clone() } else { given };
    let values = entry.manifest.profile_values(provider.as_deref(), &fields).map_err(Rejected::invalid)?;
    let secrets = texts(args, "secrets")?;
    for name in secrets.keys() {
        if !auth_way.secrets.iter().any(|secret| &secret.name == name && secret.kind == SecretKind::Text) {
            return Err(Rejected::invalid(format!("{name:?} is not a secret {} signs in with", entry.name())));
        }
    }
    let hidden: Vec<String> = secrets.values().filter(|value| !value.is_empty()).cloned().collect();
    let failed = |why: String| Rejected::invalid(hide(&why, &hidden));
    let own_client = match &oauth.broker_url {
        Some(_) => None,
        None => Some(client_id_of(&auth_way, &values).map_err(Rejected::invalid)?),
    };
    let urls = entry.manifest.oauth_urls(provider.as_deref(), &fields).map_err(failed)?;
    // The vendor's own discovery document, where the way names one, over the
    // addresses its manifest writes out.
    let endpoints = match urls.get("discovery_url") {
        Some(url) => Some(oauth_broker::discover(way, &entry.manifest, url).await.map_err(|error| Rejected::Failed { error })?),
        None => None,
    };
    let authorize = endpoints.as_ref().map(|found| found.authorize.clone()).or_else(|| urls.get("authorize_url").cloned()).ok_or_else(|| Rejected::invalid("auth.oauth.authorize_url is missing"))?;
    let token_url = endpoints.as_ref().map(|found| found.token.clone()).or_else(|| urls.get("token_url").cloned()).ok_or_else(|| Rejected::invalid("auth.oauth.token_url is missing"))?;
    // An `iss` the return names (RFC 9207) is the server's issuer: said in
    // its discovery document, else its authorization address's own.
    let authorize_origin = origin_of(endpoints.as_ref().map_or(&authorize, |found| &found.issuer)).ok_or_else(|| Rejected::invalid("auth.oauth.authorize_url is not https://"))?;
    let origin = super::opt_text(args, "callback_origin")?;
    let begun = match own_client {
        None => oauth_broker::begin(way, &entry.id, &auth_way, endpoints.as_ref(), &values, origin.as_deref(), random(32)?).await.map_err(|error| Rejected::Failed { error })?,
        Some(client_id) => {
            // The client's secret: as sent now, else the one kept with this
            // very client's sign-in at this very token endpoint (signing in
            // again).
            let key = crate::remote_mcp::token_key(&entry.id, Some(row.id.as_str()));
            let mut client_secret = oauth.client_secret.as_deref().and_then(whole_placeholder).and_then(|name| secrets.get(&name).cloned()).filter(|secret| !secret.is_empty());
            if client_secret.is_none() && oauth.client_secret.is_some() {
                if let Some((kept, _)) = RemoteMcpTokenStore::new(way.keys.clone()).load(&key) {
                    // A hosted server's sign-in kept under the key (its
                    // `resource`) is another client's.
                    if kept.resource.is_empty() && kept.client_id == client_id && kept.token_endpoint == token_url {
                        client_secret = kept.client_secret.clone();
                    }
                }
            }
            let secret_required = oauth.client_secret.as_deref().and_then(whole_placeholder).and_then(|name| auth_way.secrets.iter().find(|secret| secret.name == name)).is_some_and(|secret| secret.required);
            if secret_required && client_secret.is_none() {
                return Err(Rejected::invalid("enter the OAuth client secret"));
            }
            let (mode, redirect) = redirect_for(oauth.redirect.unwrap_or_default(), origin.as_deref()).map_err(Rejected::invalid)?;
            let redirect = on_port(mode, redirect, crate::oauth_capture::client_port_arg(args)?, &authorize);
            oauth_broker::Start { client_id, client_secret, state: random(32)?, vendor_redirect: redirect.clone(), returns_to: redirect, mode, kept: None }
        }
    };
    let oauth_broker::Start { client_id, client_secret, state, vendor_redirect, returns_to: redirect_uri, mode, kept: confidential } = begun;
    let scopes = oauth.scopes.for_tier(super::plugin_tier(tier));
    if oauth.scope_in_token_request && scopes.iter().all(|scope| scope.trim().is_empty()) {
        return Err(Rejected::invalid(format!("auth.oauth.scopes names none at {}", tier.as_str())));
    }
    let token_scope = oauth.scope_in_token_request.then(|| scopes.join(oauth.scope_joiner()));
    let verifier = if oauth.pkce() { Some(random(32)?) } else { None };
    let url = authorize_url(&authorize, &client_id, &vendor_redirect, &scopes, oauth.scope_joiner(), &state, verifier.as_deref(), &oauth.extra_params).map_err(Rejected::invalid)?;
    let flow_id = format!("{FLOW_PREFIX}{}", random(18)?);
    let pinned = hosted(way, row.id.as_str()).await.map_err(|error| Rejected::Failed { error })?.is_some_and(|(_, at)| at.is_some());
    let flow = CliFlow {
        member: member.clone(),
        integration_id: entry.id.clone(),
        profile_id: row.id.as_str().to_owned(),
        slug: row.slug.clone(),
        provider: row.provider.clone(),
        node: target.node,
        pinned,
        tier,
        started_tier: row.capability_tier,
        state,
        verifier,
        redirect_uri: redirect_uri.clone(),
        vendor_redirect,
        confidential,
        authorize_origin,
        token_url,
        client_id,
        client_secret,
        scopes,
        oauth: oauth.clone(),
        token_scope,
        token_env,
        lapses_at: Instant::now() + FLOW_TTL,
        staged: None,
        called_back: false,
        finishing_until: None,
        outcome: None,
    };
    way.remote_mcp_oauth.cli.add(&flow_id, flow)?;
    Ok(Output::IntegrationRemoteMcpOauthStarted { flow_id, authorize_url: url, redirect_uri, callback_mode: mode.as_str().to_owned(), expires_in_secs: FLOW_TTL.as_secs() })
}

/// `_poll` and `_finish` of a CLI sign-in.
pub(crate) async fn settle(way: &WayIn, member: &MemberId, id: &str, returned: Option<String>) -> Result<Output, Rejected> {
    let said = |state: &str, flow: Option<&CliFlow>| Output::IntegrationRemoteMcpOauth { flow_id: id.to_owned(), state: state.to_owned(), tool_count: None, profile: flow.map(|f| f.profile_id.clone()), integration: flow.map(|f| f.integration_id.clone()), capture: None };
    let flows = &way.remote_mcp_oauth.cli;
    let (flow, returned) = match flows.begin(id, member, returned)? {
        Next::Pending => return Ok(said("pending", None)),
        Next::Expired => return Ok(said("expired", None)),
        Next::Ended(Ok(())) => return Ok(said("done", None)),
        Next::Ended(Err(why)) => return Err(Rejected::invalid(why)),
        Next::Finish(flow, returned) => (flow, returned),
    };
    // Its own task: a line that drops never cuts it between the trade, the
    // sign-in kept and the machine handed its token.
    let outcome = match way.me.get().and_then(Weak::upgrade) {
        Some(me) => {
            let (key, flow2) = (id.to_owned(), flow.clone());
            match tokio::spawn(async move {
                let outcome = finish(&me, &key, &flow2, &returned).await;
                me.remote_mcp_oauth.cli.conclude(&key, outcome.clone());
                outcome
            })
            .await
            {
                Ok(outcome) => outcome,
                Err(_) => Err("the sign-in's finish stopped: start it again".into()),
            }
        }
        None => {
            let outcome = finish(way, id, &flow, &returned).await;
            flows.conclude(id, outcome.clone());
            outcome
        }
    };
    match outcome {
        Ok(()) => Ok(said("done", Some(flow.as_ref()))),
        Err(why) => Err(Rejected::invalid(why)),
    }
}

/// `_cancel` of a CLI sign-in.
pub(crate) fn cancel(way: &WayIn, member: &MemberId, id: &str) -> Output {
    Output::IntegrationRemoteMcpOauthCancelled { cancelled: way.remote_mcp_oauth.cli.cancel(id, member), flow_id: id.to_owned() }
}

/// Trades a return's code, keeps what the vendor grants and hands it to the
/// profile's machine ([`keep`]). Whatever of that grant, or of a sign-in it
/// took the place of, is not kept in the end is revoked at the vendor
/// ([`oauth_broker::spawn_revokes`]), once.
///
/// Never one to the company the profile is signed in to now: the vendor does
/// not say that revoking it leaves the other be. While another sign-in of
/// the same profile is still being finished, that is not known yet: what
/// this one let go is left to that one.
async fn finish(way: &WayIn, id: &str, flow: &CliFlow, returned: &str) -> Result<(), String> {
    let flows = &way.remote_mcp_oauth.cli;
    let finishing = flows.finishing(id, &flow.profile_id);
    let mut gone = Vec::new();
    let outcome = traded(way, id, flow, returned, &finishing, &mut gone).await;
    gone.extend(finishing.end());
    let mut gone = flows.leave_to_finish(&flow.profile_id, gone);
    let key = crate::remote_mcp::token_key(&flow.integration_id, Some(&flow.profile_id));
    if let Some((now, _)) = RemoteMcpTokenStore::new(way.keys.clone()).load(&key) {
        gone.retain(|gone| !oauth_broker::same_company(gone, &now));
    }
    oauth_broker::spawn_revokes(way, gone);
    outcome
}

/// [`finish`]'s steps. `gone`: the sign-ins it let go, and its own where it
/// is not kept.
async fn traded(way: &WayIn, id: &str, flow: &CliFlow, returned: &str, finishing: &Finishing<'_>, gone: &mut Vec<RemoteMcpTokens>) -> Result<(), String> {
    let mut hidden: Vec<String> = flow.client_secret.iter().cloned().collect();
    let code = code_of(returned, &flow.redirect_uri, &flow.state, &flow.authorize_origin)?;
    hidden.push(code.clone());
    // Before the code is traded: a return that names no company keeps
    // nothing.
    let params = oauth_broker::params_of(returned, &flow.oauth)?;
    let confidential = flow.confidential.clone().or_else(|| (!params.is_empty()).then(Confidential::default)).map(|kept| Confidential { params, ..kept });
    let trade = async {
        match confidential.as_ref().and_then(|kept| kept.broker.as_deref().map(|broker| (broker, &kept.env))) {
            Some((broker, env)) => oauth_broker::trade(way, broker, env, &code, &flow.vendor_redirect).await.map_err(|why| hide(&why, &hidden)),
            None => {
                let transport = way.remote_mcp_oauth.transport(&way.trusted)?;
                exchange(&transport, &flow.token_url, &flow.client_id, flow.client_secret.as_deref(), &code, flow.verifier.as_deref(), &flow.vendor_redirect, flow.token_scope.as_deref()).await
            }
        }
    };
    let granted = tokio::time::timeout(FINISH_WITHIN, trade)
        .await
        .map_err(|_| format!("the sign-in did not finish within {} s: start it again", FINISH_WITHIN.as_secs()))?
        .map_err(|why| wrong_region(returned, &flow.token_url, why))?;
    let kept = RemoteMcpTokens {
        access_token: granted.access_token.clone(),
        refresh_token: granted.refresh_token.clone(),
        expires_at_ms: granted.expires_in.map(|secs| way.clock.now().saturating_add(secs.saturating_mul(1000))),
        token_type: "Bearer".into(),
        granted_scope: KeptGrant::default(),
        signed_in_scopes: flow.scopes.clone(),
        issuer: flow.authorize_origin.clone(),
        token_endpoint: flow.token_url.clone(),
        client_id: flow.client_id.clone(),
        client_secret: flow.client_secret.clone(),
        auth_method: if flow.client_secret.is_some() { TokenEndpointAuthMethod::ClientSecretPost } else { TokenEndpointAuthMethod::None },
        resource: String::new(),
        token_audiences: Vec::new(),
        allow_issuer_subdomain_audiences: false,
        allow_named_audiences: false,
        registered_redirect: None,
        registered_scopes: Vec::new(),
        bundle_resources: Vec::new(),
        confidential,
    };
    hidden.extend(kept.secrets());
    hidden.extend(handed_over(&flow.token_env, flow.oauth.token_format.unwrap_or_default(), &kept).into_iter().flat_map(BTreeMap::into_values));
    // From here the vendor has granted something: it is kept, or revoked.
    let outcome = match keep(way, id, flow, &kept, &granted.scope, finishing, gone).await {
        Ended::Kept(outcome) => outcome,
        Ended::Not { why, granted } => {
            gone.extend(granted.then_some(kept));
            Err(why)
        }
    };
    outcome.map_err(|why| hide(&why, &hidden))
}

/// How a grant just traded for ended ([`keep`]).
enum Ended {
    /// Kept, and what became of handing it to its machine (tried again at
    /// the next use).
    Kept(Result<(), String>),
    /// Not kept, or let go again: why, and whether the one `granted` is this
    /// one's to revoke (a profile's removal revokes what it found kept
    /// itself).
    Not { why: String, granted: bool },
}

impl Ended {
    /// Not kept, with nobody else to revoke it.
    fn not(why: impl Into<String>) -> Ended {
        Ended::Not { why: why.into(), granted: true }
    }
}

/// Keeps a grant as its profile's sign-in and hands it to its machine: the
/// profile's level first, then the sign-in kept, then the machine given what
/// it runs with. `gone`: what it took out of the key store.
async fn keep(way: &WayIn, id: &str, flow: &CliFlow, kept: &RemoteMcpTokens, scope: &GrantedScope, finishing: &Finishing<'_>, gone: &mut Vec<RemoteMcpTokens>) -> Ended {
    if kept.refresh_token.is_none() {
        return Ended::not("the sign-in server gave no refresh token, so Pill could not keep you signed in: sign in again and approve offline access");
    }
    if let Some(breach) = breach(scope, &flow.scopes, flow.tier, flow.token_scope.is_some()) {
        return Ended::not(match breach {
            Breach::Unclear => "the sign-in server did not say what it granted: that sign-in is not kept. Sign in again",
            Breach::PastReading => "the sign-in server granted more than reading: a Read-only sign-in is not kept. Remove the access granted to the app at your account's provider, then sign in again",
            Breach::PastAsked => "the sign-in server granted more than was asked for: that sign-in is not kept. Remove the access granted to the app at your account's provider, then sign in again",
        });
    }
    // Worked out before anything is kept: a sign-in the machine could not
    // be handed is refused whole.
    let payload = match handed_over(&flow.token_env, flow.oauth.token_format.unwrap_or_default(), kept) {
        Ok(payload) => payload,
        Err(why) => return Ended::not(format!("{why}: sign in again")),
    };
    // The profile's level first, then the sign-in kept, then the machine
    // given its token: a profile removed meanwhile keeps nothing.
    if let Err(why) = set_level(way, id, flow, finishing).await {
        return Ended::not(why);
    }
    let key = crate::remote_mcp::token_key(&flow.integration_id, Some(&flow.profile_id));
    // One at a time with a refresh or a sign-out of the same sign-in: a
    // refresh refused meanwhile never lets this new one go.
    let flows = &way.remote_mcp_oauth.cli;
    let turn = flows.turn(&key);
    let _held = turn.lock().await;
    // Checked with the turn held, before anything is kept, once it is and
    // once the machine has it: called off, or its profile removed, moved,
    // renamed or lowered at any point, nothing is left kept or handed over.
    let row = match still_wanted(way, id, flow).await {
        Ok(row) => row,
        Err(why) => return never_kept(way, flow, &key, why).await,
    };
    if let Some(entry) = way.custom_plugins.for_owner().get(&flow.integration_id).cloned() {
        match settle_moved(way, &entry, &row, Some(&flow.node), false).await {
            Ok(moved) => {
                pay_soon(way, moved.owed);
                gone.extend(moved.gone);
            }
            Err(why) => return Ended::not(why),
        }
    }
    #[cfg(test)]
    crate::remote_mcp_oauth::tests::meanwhile(way, &flow.member, crate::remote_mcp_oauth::tests::Seam::Turn).await;
    // Checked against the profile's level and kept in one turn of it, and
    // checked again and marked in another below; never held while the machine
    // is waited on, so a level is lowered at once.
    let level_turn = way.remote_mcp_oauth.level_turn(&key);
    let level = level_turn.lock().await;
    let row = match still_wanted(way, id, flow).await {
        Ok(row) => row,
        Err(why) => {
            drop(level);
            return never_kept(way, flow, &key, why).await;
        }
    };
    let store = RemoteMcpTokenStore::new(way.keys.clone());
    let before = store.load(&key).map(|(tokens, _)| tokens);
    if let Err(why) = store.save(&key, kept, way.clock.now()) {
        return Ended::not(why);
    }
    gone.extend(before);
    #[cfg(test)]
    crate::remote_mcp_oauth::tests::meanwhile(way, &flow.member, crate::remote_mcp_oauth::tests::Seam::Kept).await;
    flows.refreshed(&key, true, Instant::now());
    let to = Handing {
        spot: Spot { integration: flow.integration_id.clone(), slug: flow.slug.clone(), node: flow.node.clone() },
        envs: flow.oauth.handed_envs(),
        profile: flow.profile_id.clone(),
        provider: row.provider.clone(),
    };
    let wanted = still_wanted(way, id, flow).await;
    drop(level);
    if let Err(why) = wanted {
        return undo(way, flow, &store, &key, kept, &to, why).await;
    }
    let handed = hand_over(way, &key, &to, &payload).await;
    #[cfg(test)]
    crate::remote_mcp_oauth::tests::meanwhile(way, &flow.member, crate::remote_mcp_oauth::tests::Seam::Handed).await;
    let level = level_turn.lock().await;
    let row = match still_wanted(way, id, flow).await {
        Ok(row) if version_of(&store, &key, kept).is_some() => row,
        wanted => {
            drop(level);
            return undo(way, flow, &store, &key, kept, &to, wanted.err().unwrap_or("the profile was signed out while it signed in")).await;
        }
    };
    // Its MCP server, where it is one: a session started under the sign-in
    // before is ended, and every thread's servers are worked out again.
    if let Some(mcp) = way.mcp.get() {
        mcp.profile_signed_in_again(&flow.integration_id, &row.id);
        mcp.refresh_soon();
    }
    if handed.is_err() {
        return Ended::Kept(handed);
    }
    // A new profile (unchecked) whose way in has a test of its own is said
    // to be signed in only once that test passes on its machine (the
    // sheet's `profileTest` right after this), never on the token alone.
    if signed_in_on_token(&way.custom_plugins.for_owner(), &flow.integration_id, row.provider.as_deref(), row.health_last_ok_at.is_none()) {
        let checked = Command::HubIntegrationProfileChecked(pill_proto::IntegrationProfileChecked::found(row.id.clone(), ProfileAuthState::Ok, None));
        if let Err(err) = way.record.hub(way.command_id("oauth-pkce-signed-in", row.id.as_str()), checked).await {
            eprintln!("pill-hub: profile {}'s sign-in could not be marked: {err}", row.id);
        }
    }
    Ended::Kept(Ok(()))
}

const REMOVED_MEANWHILE: &str = "that profile was removed while it signed in";

const STOPPED: &str = "that sign-in was stopped";

/// How often a level is set again where its profile changed as it was.
const LEVEL_TRIES: usize = 5;

/// The profile's level made the flow's, where the sign-in is to change it:
/// only while the profile is still wanted ([`still_there`]) at the level the
/// flow started from, so one the owner sets meanwhile is never written over.
/// One the owner lowered as far as the flow's own level is the flow's all
/// the same ([`lowered_since`]). Written against the very row that was
/// checked (`expect`), and checked again where that one moved on. No lock is
/// held here: a level changed takes its own
/// ([`crate::remote_mcp_oauth::narrow`]), and leaves the sign-in it lets go to
/// this flow (`finishing`).
async fn set_level(way: &WayIn, id: &str, flow: &CliFlow, finishing: &Finishing<'_>) -> Result<(), String> {
    for _ in 0..LEVEL_TRIES {
        let row = still_there(way, id, flow).await?;
        if lowered_since(flow.started_tier, row.capability_tier, flow.tier) {
            mark_unless_kept(way, &crate::remote_mcp::token_key(&flow.integration_id, Some(&flow.profile_id)), &row.id, NARROWED_REASON).await;
            return Err(LOWERED_MEANWHILE.into());
        }
        if row.capability_tier == flow.tier {
            return Ok(());
        }
        if row.capability_tier != flow.started_tier {
            return Err("the profile's level was changed while it signed in: sign in again".into());
        }
        #[cfg(test)]
        crate::remote_mcp_oauth::tests::meanwhile(way, &flow.member, crate::remote_mcp_oauth::tests::Seam::Level).await;
        let update = json!({ "profile": row.id.as_str(), "capability_tier": flow.tier.as_str() });
        let seen = vec![Expect { row: RowRef::new(RowKind::IntegrationProfile, row.id.as_str()), rev: row.rev }];
        let sent: crate::remote_mcp_oauth::Step<'_> = Box::pin(way.send_now(Actor::Member { member: flow.member.clone() }, None, "integration.profile_update", update, seen));
        finishing.lowering(flow.tier < row.capability_tier);
        let sent = sent.await;
        finishing.lowering(false);
        match sent {
            Ok(_) => return Ok(()),
            Err(Rejected::Expect { .. }) => {}
            Err(why) => return Err(format!("the profile's level could not be changed: {why}")),
        }
    }
    Err("the profile kept changing while it signed in: sign in again".into())
}

/// A flow being finished, still to be kept: [`still_there`], at no lower a
/// level than the flow's. The profile as it is; or why not.
async fn still_wanted(way: &WayIn, id: &str, flow: &CliFlow) -> Result<IntegrationProfileRow, &'static str> {
    let row = still_there(way, id, flow).await?;
    if row.capability_tier < flow.tier {
        return Err(LOWERED_MEANWHILE);
    }
    Ok(row)
}

/// A flow being finished, not called off, and its profile as it was started
/// for, whatever its level: there, on the same machine, under the same slug
/// and way in. The profile as it is; or why not.
async fn still_there(way: &WayIn, id: &str, flow: &CliFlow) -> Result<IntegrationProfileRow, &'static str> {
    if !way.remote_mcp_oauth.cli.holds(id) {
        return Err(STOPPED);
    }
    let (row, at) = match hosted(way, &flow.profile_id).await {
        Ok(Some(found)) => found,
        Ok(None) => return Err(REMOVED_MEANWHILE),
        Err(_) => return Err("the profile could not be read: start the sign-in again"),
    };
    match at {
        Some(at) if at != flow.node => return Err("the profile was moved to another machine while it signed in: sign in again"),
        None if flow.pinned => return Err("the profile was taken off its machine while it signed in: sign in again"),
        _ => {}
    }
    if row.slug != flow.slug || row.provider != flow.provider {
        return Err("the profile was changed while it signed in: sign in again");
    }
    Ok(row)
}

/// A sign-in no longer wanted before it was ever kept ([`still_wanted`]):
/// nothing written, nor anything kept now touched. A profile lowered
/// meanwhile is told to sign in again, unless another sign-in stands.
async fn never_kept(way: &WayIn, flow: &CliFlow, key: &str, why: &'static str) -> Ended {
    if let (LOWERED_MEANWHILE, Ok(profile)) = (why, flow.profile_id.parse()) {
        mark_unless_kept(way, key, &profile, NARROWED_REASON).await;
    }
    Ended::not(why)
}

/// The version `mine` is kept as under `key` now, where it is the one kept:
/// a lowering that was refused lets a sign-in go and keeps it again
/// ([`crate::remote_mcp_oauth::narrow`]), as another version of the same.
fn version_of(store: &RemoteMcpTokenStore, key: &str, mine: &RemoteMcpTokens) -> Option<u64> {
    store.load(key).filter(|(now, _)| (&now.access_token, &now.refresh_token) == (&mine.access_token, &mine.refresh_token)).map(|(_, version)| version)
}

/// A sign-in no longer wanted once it was kept ([`still_wanted`]): let go
/// (`mine`, that very one), and taken back from the machine. `why`, to be
/// said.
async fn undo(way: &WayIn, flow: &CliFlow, store: &RemoteMcpTokenStore, key: &str, mine: &RemoteMcpTokens, to: &Handing, why: &'static str) -> Ended {
    let dropped = {
        // Never between a refused lowering's letting it go and keeping it
        // again.
        let level_turn = way.remote_mcp_oauth.level_turn(key);
        let _level = level_turn.lock().await;
        version_of(store, key, mine).map_or(Ok(false), |version| store.remove_if(key, version))
    };
    if let Err(err) = &dropped {
        eprintln!("pill-hub: a stopped sign-in ({key}) could not be let go: {err}");
    }
    let owed = owe(way, &flow.integration_id, &flow.profile_id, &to.places());
    if let Some((integration, profile)) = of_key(key) {
        end_bridged(way, &integration, &profile);
        if let Ok(Some((row, _))) = hosted(way, &flow.profile_id).await {
            let reason = if row.capability_tier < flow.tier { NARROWED_REASON } else { "Signed out" };
            if dropped.is_err() {
                mark_signed_out(way, &row.id, reason).await;
            } else {
                mark_unless_kept(way, key, &row.id, reason).await;
            }
        }
    }
    pay_owed(way, &owed).await;
    // Gone already with its profile, or with its level: the removal, or the
    // lowering, sees to what it found.
    let seen_to = [REMOVED_MEANWHILE, LOWERED_MEANWHILE].contains(&why);
    Ended::Not { why: why.to_owned(), granted: !seen_to || dropped != Ok(false) }
}

/// Whether a CLI sign-in the hub finished marks its profile signed in on
/// the token alone: yes for a profile a check has found good before (it
/// was signed in, and its own checks go on), and for a way in with no test
/// of its own; one no check ever found good (`never_good`: a new profile,
/// or one that went from unchecked to signed out without ever passing)
/// whose way in has a test waits for it to pass
/// (`itm_01MA7KBN3MNKNZXSTJW38FBPSA`, Review 2 minor 2).
pub(crate) fn signed_in_on_token(catalog: &super::Catalog, integration: &str, provider: Option<&str>, never_good: bool) -> bool {
    if !never_good {
        return true;
    }
    let Some(entry) = catalog.get(integration) else { return true };
    !entry.manifest.way(provider).is_ok_and(|way| !way.test_args.is_empty() || way.test_mcp_tool.is_some())
}

/// A code refused by a Zoho data center the account is not in: the return
/// names the account's own (`location=eu`), and the token address another.
/// Said plainly; the return's `accounts-server` is never taken as a host.
pub fn wrong_region(returned: &str, token_url: &str, why: String) -> String {
    let query = returned.split_once('?').map(|(_, query)| query).unwrap_or_default();
    let location = query.split('&').find_map(|pair| pair.split_once('=').filter(|(key, _)| *key == "location").map(|(_, value)| percent_decode(value).to_ascii_lowercase()));
    let Some(location) = location.filter(|location| !location.is_empty() && location.bytes().all(|b| b.is_ascii_alphanumeric())) else { return why };
    let token_host = token_url.strip_prefix("https://").and_then(|rest| rest.split('/').next()).unwrap_or_default().to_ascii_lowercase();
    // Zoho's data centers by the `location` its return names.
    let domain = match location.as_str() {
        "us" | "com" => "zoho.com",
        "eu" => "zoho.eu",
        "in" => "zoho.in",
        "au" => "zoho.com.au",
        "ca" => "zohocloud.ca",
        "sa" => "zoho.sa",
        "jp" => "zoho.jp",
        "ae" => "zoho.ae",
        "uk" => "zoho.uk",
        _ => return why,
    };
    if token_host.ends_with(domain) {
        return why;
    }
    format!("your account is in Zoho's {} data center ({domain}), not the one this profile names: pick that data center, then sign in again", location.to_ascii_uppercase())
}

/// Hands the machine that keeps a profile its sign-in's `payload`
/// ([`handed_over`]), as the profile's secrets, whole in one order: never
/// logged, never in an error.
async fn deliver(way: &WayIn, spot: &Spot, payload: &BTreeMap<String, String>) -> Result<(), String> {
    let files = way.files().ok_or("the hub is still starting: retry")?;
    let op = IntegrationOp::ProfileSecretSet { integration_id: spot.integration.clone(), profile: spot.slug.clone(), secrets: SecretMap(payload.clone()) };
    match files.integration(&spot.node, op, DELIVER_WITHIN).await {
        Ok(IntegrationResult::SecretsSaved { .. }) => Ok(()),
        Ok(IntegrationResult::Refused { reason }) => Err(format!("the machine did not keep the sign-in: {reason}")),
        Ok(_) => Err("the machine answered something else".into()),
        Err(why) => Err(format!("the machine could not be given the sign-in: {why}")),
    }
}

/// [`deliver`], noted first ([`handed`]), every variable of it: what a
/// machine may hold is always known, and never handed over where it could not
/// be noted. Once kept, nothing is owed any more in a variable it was handed.
async fn hand_over(way: &WayIn, key: &str, to: &Handing, payload: &BTreeMap<String, String>) -> Result<(), String> {
    let flows = &way.remote_mcp_oauth.cli;
    let lock = flows.ledger.at(&to.spot);
    let _one = lock.lock().await;
    flows.ledger.change(&way.keys, way.clock.now(), |all| to.entries().iter().for_each(|one| handed::note(all, one)))?;
    deliver(way, &to.spot, payload).await?;
    let kept = flows.ledger.change(&way.keys, way.clock.now(), |all| all.iter_mut().filter(|kept| kept.place.spot() == to.spot && payload.contains_key(&kept.place.env)).for_each(|kept| kept.owed = false));
    if let Err(err) = kept {
        eprintln!("pill-hub: a sign-in handed over could not be noted: {err}");
    }
    flows.mark_delivered(key, &to.spot.node, &to.spot.slug, &marked(payload));
    Ok(())
}

/// A payload as [`CliFlows::mark_delivered`] knows it: every variable's value.
fn marked(payload: &BTreeMap<String, String>) -> String {
    json!(payload).to_string()
}

/// What a machine asked to give back what it holds said.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Gave {
    /// It is gone.
    Back,
    /// It answered, and still holds it: why.
    Refused(String),
    /// It is away, or did not answer in time.
    Away,
}

/// Takes what was handed over back from the machine (a sign-in let go), all
/// of `envs` in one order.
async fn take_back(way: &WayIn, spot: &Spot, envs: &[String]) -> Gave {
    let Some(files) = way.files() else { return Gave::Away };
    let op = IntegrationOp::ProfileSecretClear { integration_id: spot.integration.clone(), profile: spot.slug.clone(), keys: envs.to_vec() };
    match files.integration(&spot.node, op, DELIVER_WITHIN).await {
        Ok(IntegrationResult::SecretsCleared { .. }) => Gave::Back,
        Ok(IntegrationResult::Refused { reason }) => Gave::Refused(reason),
        Ok(_) => Gave::Refused("it answered something else".into()),
        Err(_) => Gave::Away,
    }
}

/// What is owed back ([`owe`]), to be asked for ([`pay_owed`]).
pub(crate) struct Owed {
    places: Vec<Place>,
    /// Why it could not be noted: the places known without the list alone
    /// are asked, once, and any other the refresher finds later
    /// ([`refresh_all`]).
    unnoted: Option<String>,
}

/// Everything a profile's machines hold of its sign-in, and what is in each
/// of `also`, owed back ([`handed`]): to be asked for ([`pay_owed`]), and
/// asked for again until each machine says it is gone. Where that cannot be
/// noted, `also` alone, and why.
fn owe(way: &WayIn, integration: &str, profile: &str, also: &[Place]) -> Owed {
    let flows = &way.remote_mcp_oauth.cli;
    flows.forget_marks(&crate::remote_mcp::token_key(integration, Some(profile)));
    match flows.ledger.change(&way.keys, way.clock.now(), |all| handed::owe(all, integration, profile, also)) {
        Ok(places) => Owed { places, unnoted: None },
        Err(err) => {
            eprintln!("pill-hub: what profile {profile}'s machines hold could not be noted as owed: {err}");
            Owed { places: also.to_vec(), unnoted: Some(err) }
        }
    }
}

/// What one machine owes in `envs` asked for: what it said. Nothing is asked
/// of a variable that was settled meanwhile, or handed a sign-in since, as
/// the list says; asked whatever it says where the debt is not `noted`.
async fn pay_back(way: &WayIn, spot: &Spot, envs: &[String], noted: bool) -> Gave {
    let flows = &way.remote_mcp_oauth.cli;
    let lock = flows.ledger.at(spot);
    let _one = lock.lock().await;
    let mut envs = envs.to_vec();
    if noted {
        if let Ok(all) = flows.ledger.read(&way.keys) {
            envs.retain(|env| all.iter().any(|kept| kept.owed && kept.place.env == *env && kept.place.spot() == *spot));
        }
    }
    if envs.is_empty() {
        return Gave::Back;
    }
    let gave = take_back(way, spot, &envs).await;
    if gave == Gave::Back {
        flows.forget_at(spot);
        if let Err(err) = flows.ledger.change(&way.keys, way.clock.now(), |all| spot.places(&envs).iter().for_each(|place| handed::paid(all, place))) {
            eprintln!("pill-hub: a sign-in taken back could not be noted: {err}");
        }
    }
    gave
}

/// Each debt asked for, every machine at once: what each said.
async fn pay_all(way: &WayIn, places: &[Place], noted: bool) -> Vec<(Spot, Gave)> {
    futures_util::future::join_all(by_spot(places).into_iter().map(|(spot, envs)| async move {
        let gave = pay_back(way, &spot, &envs, noted).await;
        (spot, gave)
    }))
    .await
}

/// What [`owe`] gave asked for: what each machine said.
async fn pay_owed(way: &WayIn, owed: &Owed) -> Vec<(Spot, Gave)> {
    pay_all(way, &owed.places, owed.unnoted.is_none()).await
}

/// [`pay_all`] in a task of its own: a machine slow to answer never holds up
/// what owed it. Left to the refresher where there is none to run it.
fn pay_soon(way: &WayIn, places: Vec<Place>) {
    if places.is_empty() {
        return;
    }
    if let Some(way) = way.me.get().and_then(Weak::upgrade) {
        tokio::spawn(async move { pay_all(&way, &places, true).await });
    }
}

/// Takes the sign-in kept under `key` out of the key store (under its
/// `turn`): what was taken, which is its caller's to revoke
/// ([`oauth_broker::spawn_revokes`]). None where nothing was kept, or it went
/// meanwhile with its profile, whose removal revokes it. In a turn of its
/// level, so never between a refused lowering's letting it go and keeping it
/// again ([`crate::remote_mcp_oauth::narrow`]).
async fn take_out(way: &WayIn, key: &str) -> Result<Option<RemoteMcpTokens>, String> {
    let level_turn = way.remote_mcp_oauth.level_turn(key);
    let _level = level_turn.lock().await;
    let store = RemoteMcpTokenStore::new(way.keys.clone());
    let kept = store.load(key).map(|(tokens, _)| tokens);
    let taken = store.remove(key)?;
    Ok(kept.filter(|_| taken))
}

/// [`take_out`] of a program's sign-in alone: a hosted MCP server's kept
/// under the key is left as it is.
async fn take_out_programs(way: &WayIn, key: &str) -> Result<Option<RemoteMcpTokens>, String> {
    let level_turn = way.remote_mcp_oauth.level_turn(key);
    let _level = level_turn.lock().await;
    let store = RemoteMcpTokenStore::new(way.keys.clone());
    let Some((kept, _)) = store.load(key).filter(|(kept, _)| kept.resource.is_empty()) else { return Ok(None) };
    Ok(store.remove(key)?.then_some(kept))
}

/// A machine is back on its line: asked at once for what it owes, and any
/// MCP server of those profiles still running there from before is ended.
pub(crate) fn node_back(way: &WayIn, node: &NodeId) {
    let owed: Vec<Handed> = match way.remote_mcp_oauth.cli.ledger.read(&way.keys) {
        Ok(all) => all.into_iter().filter(|kept| kept.owed && kept.place.node == *node).collect(),
        Err(err) => {
            eprintln!("pill-hub: what a returning machine owes could not be read: {err}");
            return;
        }
    };
    if let Some(mcp) = way.mcp.get() {
        for kept in &owed {
            if let Ok(profile) = kept.profile.parse() {
                mcp.close_profile_on(&kept.place.integration, &profile, node);
            }
        }
    }
    pay_soon(way, owed.into_iter().map(|kept| kept.place).collect());
}

/// A machine's answer to a run or a check of a profile: where it says a
/// required secret is missing there, the next call hands it over again
/// ([`CliFlows::missed`]).
pub(crate) fn missed(way: &WayIn, node: &NodeId, answer: &IntegrationResult) {
    if let IntegrationResult::Refused { reason } | IntegrationResult::Probed { reason: Some(reason), .. } = answer {
        way.remote_mcp_oauth.cli.missed(node, reason);
    }
}

/// A profile as it is now, and the machine that keeps it.
async fn hosted(way: &WayIn, profile: &str) -> Result<Option<(IntegrationProfileRow, Option<NodeId>)>, String> {
    let wanted = profile.to_owned();
    way.record
        .read(move |store| {
            let Some(row) = store.find::<IntegrationProfileRow>(&wanted)? else { return Ok(None) };
            let connection = store.all::<IntegrationConnectionRow>()?.into_iter().find(|c| c.integration_id == row.integration_id);
            let at = super::pair_node(connection.as_ref(), Some(&row));
            Ok(Some((row, at)))
        })
        .await
        .map_err(|err| err.to_string())
}

/// A refresh refusal that means the sign-in is gone for good: a revoked or
/// spent refresh token (`invalid_grant`; Zoho's `invalid_code`), or a client
/// the server no longer takes.
///
/// A `brokered` one ends on `invalid_grant` alone: a client refused is the
/// broker's own trouble, which passes, and never a member's sign-in ended.
fn signed_out_by(why: &str, brokered: bool) -> bool {
    if brokered {
        return why.ends_with(": invalid_grant");
    }
    ["invalid_grant", "invalid_code", "invalid_client", "unauthorized_client"].iter().any(|code| why.ends_with(code))
}

/// A refresh refused for the scopes it was signed in with
/// (`invalid_scope`): an admin took one from the client's allowed list after
/// the sign-in. Renewing fails until they are allowed again in the
/// provider's app settings: a new sign-in at the same level asks for the same
/// scopes, so it is likely refused as well until then. The refresh token
/// itself was not refused, so the sign-in is kept ([`needs_sign_in`]).
///
/// Never a `brokered` one's: its client, and what that may ask for, is the
/// broker's own trouble ([`signed_out_by`]).
fn scope_refused(why: &str, brokered: bool) -> bool {
    !brokered && why.ends_with(": invalid_scope")
}

/// The profile's sign-in, renewed where its access token runs out within
/// [`REFRESH_AHEAD_MS`] and handed to `node` ([`delivered_payload`]) where
/// it has not been yet: for
/// a profile of a way the hub signs in alone ([`signs_in`]), else nothing.
/// A profile with no sign-in kept is refused, and its machine's token taken
/// back again (one it held when it was let go while the machine was away);
/// a refresh refused signs it out, and so does one that can never be handed
/// over; one refused for its scopes alone says it needs a new sign-in and
/// keeps this one. The profile is read again under its `turn`: one moved since its
/// caller read it is refused, never handed to the machine it left.
pub(crate) async fn ensure_fresh(way: &WayIn, entry: &Entry, row: &IntegrationProfileRow, node: &NodeId) -> Result<(), String> {
    if !signs_in(entry, row.provider.as_deref()) {
        return Ok(());
    }
    let key = crate::remote_mcp::token_key(&entry.id, Some(row.id.as_str()));
    let flows = &way.remote_mcp_oauth.cli;
    let turn = flows.turn(&key);
    let _held = turn.lock().await;
    let Some((row, at)) = hosted(way, row.id.as_str()).await? else {
        return Err(format!("that profile of {} was removed", entry.name()));
    };
    let row = &row;
    if at.as_ref().is_some_and(|at| at != node) {
        return Err(format!("{} was moved to another machine: retry", entry.name()));
    }
    let moved = settle_moved(way, entry, row, at.as_ref(), false).await?;
    pay_soon(way, moved.owed);
    oauth_broker::spawn_revokes(way, moved.gone.into_iter().collect());
    let Ok(auth_way) = entry.manifest.way(row.provider.as_deref()) else { return Ok(()) };
    if !auth_way.hub_pkce() {
        return Ok(());
    }
    let Some((oauth, token_env)) = auth_way.oauth.and_then(|oauth| Some((oauth, oauth.token_env.clone()?))) else { return Ok(()) };
    let token_format = oauth.token_format.unwrap_or_default();
    let named_again = oauth.scope_in_token_request.then(|| oauth.scope_joiner().to_owned());
    let to = Handing {
        spot: Spot { integration: entry.id.clone(), slug: row.slug.clone(), node: node.clone() },
        envs: oauth.handed_envs(),
        profile: row.id.as_str().to_owned(),
        provider: row.provider.clone(),
    };
    let store = RemoteMcpTokenStore::new(way.keys.clone());
    // A hosted MCP server's sign-in kept under this key (its `resource` is
    // the server's), whether kept before the integration ran as a program
    // or landed meanwhile: never handed to the program, which needs a
    // sign-in of its own; refused, and left kept as it is.
    let program_only = |tokens: RemoteMcpTokens| {
        if tokens.resource.is_empty() {
            Ok(tokens)
        } else {
            Err(format!("{} needs you to sign in again in Settings, Integrations", entry.name()))
        }
    };
    let Some((kept, version)) = store.load(&key) else {
        pay_owed(way, &owe(way, &entry.id, row.id.as_str(), &to.places())).await;
        return Err(format!("{} is not signed in: sign in in Settings, Integrations", entry.name()));
    };
    let mut kept = program_only(kept)?;
    // Signed in to one of the vendor's environments, and the profile names
    // another now: its token is never sent there.
    if oauth.broker_url.is_some() {
        let values = entry.manifest.profile_values(row.provider.as_deref(), &row.fields)?;
        let env = oauth_broker::env_of(&auth_way, &values)?;
        if kept.confidential.as_ref().is_none_or(|kept| kept.env != env) {
            return Err(format!("{} needs you to sign in again in Settings, Integrations", entry.name()));
        }
    }
    // One that lacks what its program needs never works, however often it is
    // renewed: signed out, so it is made again.
    if let Err(why) = delivered_payload(token_format, &kept) {
        return Err(sign_out(way, entry, row, (&store, &key, version), &to, &why).await);
    }
    let now = way.clock.now();
    if kept.expires_at_ms.is_some_and(|at| at <= now.saturating_add(REFRESH_AHEAD_MS)) {
        let broker = kept.confidential.as_ref().and_then(|with| with.broker.as_deref().map(|broker| (broker, &with.env)));
        // What it was signed in with, never the profile's level now: a
        // renewal asks for no more than was approved.
        let scope = named_again.as_deref().map(|joiner| kept.signed_in_scopes.join(joiner));
        let renewed = match broker {
            Some((broker, env)) => oauth_broker::renew(way, broker, env, &kept).await.map_err(|why| hide(&why, &kept.secrets())),
            None => refresh(&way.remote_mcp_oauth.transport(&way.trusted)?, &kept, scope.as_deref()).await,
        };
        // Only the provider's own answer counts toward waiting longer: a
        // machine away below never holds the next renewal back.
        flows.refreshed(&key, renewed.is_ok(), Instant::now());
        match renewed {
            Ok(granted) => {
                if let Some(breach) = breach(&granted.scope, &kept.signed_in_scopes, row.capability_tier, named_again.is_some()) {
                    let why = match breach {
                        Breach::Unclear => "the renewed sign-in does not say what it reaches",
                        Breach::PastReading => "the renewed sign-in reaches past reading",
                        Breach::PastAsked => "the renewed sign-in reaches past what was asked for",
                    };
                    return Err(sign_out(way, entry, row, (&store, &key, version), &to, why).await);
                }
                let spent = kept.clone();
                kept.access_token = granted.access_token;
                kept.refresh_token = granted.refresh_token.or(kept.refresh_token.take());
                kept.expires_at_ms = granted.expires_in.map(|secs| now.saturating_add(secs.saturating_mul(1000)));
                let mut stands = store.save_if(&key, &kept, version, now)?.is_some();
                if !stands {
                    // Once whatever changes its level is done: the very one
                    // renewed, let go and kept again by a lowering that was
                    // refused, is spent now, and this takes its place.
                    let level_turn = way.remote_mcp_oauth.level_turn(&key);
                    let _level = level_turn.lock().await;
                    let again = match version_of(&store, &key, &spent) {
                        Some(version) => store.save_if(&key, &kept, version, now)?,
                        None => None,
                    };
                    stands = again.is_some();
                    // A program's sign-in kept meanwhile is the one handed
                    // over; a hosted MCP server's kept meanwhile is refused
                    // as above (never handed over, never let go), and one
                    // let go meanwhile (a lowered level, a removal) never is.
                    match store.load(&key) {
                        _ if stands => {}
                        Some((newer, _)) => kept = program_only(newer)?,
                        None => {
                            // Renewed as it was let go: what was let go is
                            // the token before this one.
                            oauth_broker::spawn_revokes(way, vec![kept]);
                            return Err(signed_out_meanwhile(entry));
                        }
                    }
                }
                // Before its machine is handed it: one away says nothing of
                // the sign-in.
                if stands {
                    renewed_again(way, entry, row, (&store, &key, &kept)).await;
                }
            }
            Err(why) if signed_out_by(&why, oauth.broker_url.is_some()) => return Err(sign_out(way, entry, row, (&store, &key, version), &to, &why).await),
            Err(why) if scope_refused(&why, oauth.broker_url.is_some()) => return Err(needs_sign_in(way, entry, row, (&store, &key, version), &why).await),
            Err(why) => return Err(why),
        }
    }
    let payload = handed_over(&token_env, token_format, &kept)?;
    if !flows.was_delivered(&key, node, &row.slug, &marked(&payload)) {
        // Never a token whose sign-in was let go meanwhile: a lowered level
        // waits for no hand-over, so one under way as it goes is taken back
        // below.
        if way.keys.secret_set_at(&key).is_none() {
            return Err(signed_out_meanwhile(entry));
        }
        let replaced = flows.was_handed_any(&key, node);
        let handed = hand_over(way, &key, &to, &payload).await;
        // Let go while the machine was handed it (a profile removed): taken
        // back again at once.
        if way.keys.secret_set_at(&key).is_none() {
            pay_owed(way, &owe(way, &entry.id, row.id.as_str(), &to.places())).await;
            return Err(signed_out_meanwhile(entry));
        }
        handed.map_err(|why| {
            let mut hidden = kept.secrets();
            hidden.extend(payload.values().cloned());
            hide(&why, &hidden)
        })?;
        // A server reads what it was handed once, as it starts: one started
        // with an access token since renewed, or a refresh token since
        // rotated, is ended, its harness opening it again with the new one.
        if replaced {
            if let Some(mcp) = way.mcp.get() {
                mcp.end_profile_sessions(&entry.id, &row.id);
            }
        }
    }
    Ok(())
}

fn signed_out_meanwhile(entry: &Entry) -> String {
    format!("{} was signed out meanwhile: sign in again in Settings, Integrations", entry.name())
}

/// Lets a sign-in go (held under its `turn`): its tokens, what each machine
/// was handed taken back, the profile told to sign in again. What the
/// profile is told.
///
/// Only the sign-in the renewal read (`kept`: the store, its key, and the
/// version [`RemoteMcpTokenStore::load`] gave) is let go: one kept or let go
/// meanwhile (a hosted MCP server's, a newer program sign-in, a lowered
/// level) is left as it is, nothing taken back from the machine and the
/// profile never marked signed out; the call fails all the same, handing
/// nothing over. Never revoked at its vendor, which ended it or renewed it
/// past what was asked for.
async fn sign_out(way: &WayIn, entry: &Entry, row: &IntegrationProfileRow, kept: (&RemoteMcpTokenStore, &str, u64), to: &Handing, why: &str) -> String {
    let (store, key, version) = kept;
    match store.remove_if(key, version) {
        Ok(true) => {}
        Ok(false) => {
            return match store.load(key) {
                Some((newer, _)) if !newer.resource.is_empty() => format!("{} needs you to sign in again in Settings, Integrations", entry.name()),
                Some(_) => format!("{} could not renew the earlier sign-in ({why}), and a newer sign-in was kept meanwhile: retry", entry.name()),
                None => signed_out_meanwhile(entry),
            };
        }
        Err(err) => {
            eprintln!("pill-hub: profile {}'s sign-in could not be let go: {err}", row.id);
            return format!("{} could not end its sign-in ({why}): {err}", entry.name());
        }
    }
    let owed = owe(way, &entry.id, row.id.as_str(), &to.places());
    end_bridged(way, &entry.id, &row.id);
    pay_owed(way, &owed).await;
    // The provider ended it, not the member: kept as a health incident is
    // (never `quiet`, as a sign-in stopped or a level lowered by hand is),
    // so the owner's assistant is told.
    let ended = Command::HubIntegrationProfileChecked(pill_proto::IntegrationProfileChecked::found(row.id.clone(), ProfileAuthState::Expired, Some(SIGNED_OUT_REASON.into())));
    if let Err(err) = way.record.hub(way.command_id("oauth-pkce-signed-out", row.id.as_str()), ended).await {
        eprintln!("pill-hub: profile {}'s sign-out could not be kept: {err}", row.id);
    }
    format!("{} signed out ({why}): sign in again in Settings, Integrations", entry.name())
}

/// Tells a profile it needs a new sign-in while the one it has is kept
/// ([`scope_refused`]; held under its `turn`): nothing let go, nothing taken
/// back from the machine. The hub goes on trying to renew it, and a renewal
/// that works finds the profile good again ([`renewed_again`]). What the call
/// is told.
///
/// As in [`sign_out`], only for the sign-in the renewal read (`kept`): one
/// kept or let go meanwhile is never spoken for. Told once, not again at
/// each try.
async fn needs_sign_in(way: &WayIn, entry: &Entry, row: &IntegrationProfileRow, kept: (&RemoteMcpTokenStore, &str, u64), why: &str) -> String {
    let (store, key, version) = kept;
    if store.load(key).is_none_or(|(_, now)| now != version) {
        return format!("{} could not renew the earlier sign-in ({why}), and it was changed meanwhile: retry", entry.name());
    }
    if row.auth_state != ProfileAuthState::Expired || row.auth_reason.as_deref() != Some(SIGNED_OUT_REASON) {
        let ended = Command::HubIntegrationProfileChecked(pill_proto::IntegrationProfileChecked::found(row.id.clone(), ProfileAuthState::Expired, Some(SIGNED_OUT_REASON.into())));
        if let Err(err) = way.record.hub(way.command_id("oauth-pkce-scope-refused", row.id.as_str()), ended).await {
            eprintln!("pill-hub: profile {}'s refused renewal could not be kept: {err}", row.id);
        }
    }
    format!("{} could not renew its sign-in ({why}): the access it was given is no longer allowed. Allow its scopes again in the provider's app settings, then sign in again in Settings, Integrations", entry.name())
}

/// Finds a profile told its sign-in ended ([`needs_sign_in`]) good again once
/// that sign-in renewed (held under its `turn`): an expired profile is
/// refused before a call could renew it, so it would else wait for its next
/// passing check. One expired for any other reason is left so, and so is one
/// no check ever found good whose way in has a test ([`signed_in_on_token`]).
///
/// Only while the renewed sign-in (`kept`: the store, its key and the tokens)
/// is the one kept, looked at and marked in one turn of the profile's level:
/// one let go meanwhile (a lowered level) is never said to be good.
async fn renewed_again(way: &WayIn, entry: &Entry, row: &IntegrationProfileRow, kept: (&RemoteMcpTokenStore, &str, &RemoteMcpTokens)) {
    let ended = |row: &IntegrationProfileRow| row.auth_state == ProfileAuthState::Expired && row.auth_reason.as_deref() == Some(SIGNED_OUT_REASON);
    if !ended(row) || !signed_in_on_token(&way.custom_plugins.for_owner(), &entry.id, row.provider.as_deref(), row.health_last_ok_at.is_none()) {
        return;
    }
    let (store, key, tokens) = kept;
    {
        let level_turn = way.remote_mcp_oauth.level_turn(key);
        let _level = level_turn.lock().await;
        // As it is now: changed since it was read, it is not this one's to
        // mark.
        let still = matches!(hosted(way, row.id.as_str()).await, Ok(Some((now, _))) if ended(&now));
        if !still || version_of(store, key, tokens).is_none() {
            return;
        }
        let good = Command::HubIntegrationProfileChecked(pill_proto::IntegrationProfileChecked::found(row.id.clone(), ProfileAuthState::Ok, None));
        if let Err(err) = way.record.hub(way.command_id("oauth-pkce-renewed-again", row.id.as_str()), good).await {
            eprintln!("pill-hub: profile {}'s renewed sign-in could not be marked: {err}", row.id);
            return;
        }
    }
    // Its MCP server, where it is one, is its threads' to call again.
    if let Some(mcp) = way.mcp.get() {
        mcp.refresh_soon();
    }
}

/// A sign-in let go: its profile's MCP server, where it is one, is no
/// thread's to call any more. Its live sessions end on their host (a
/// program that renews by itself holds the refresh token while it runs),
/// and what each thread may use is worked out again.
fn end_bridged(way: &WayIn, integration: &str, profile: &IntegrationProfileId) {
    if let Some(mcp) = way.mcp.get() {
        mcp.end_profile_sessions(integration, profile);
        mcp.refresh_soon();
    }
}

/// Where a program's profile keeps what it was handed, as it stands before
/// its level is lowered ([`held_at`]).
pub(crate) struct HeldAt {
    integration: String,
    profile: IntegrationProfileId,
    /// Its own machine's, whether or not the hub noted it.
    here: Vec<Place>,
}

/// Where `profile` keeps what it was handed, read before a change that may
/// move it too. None for one that does not read.
pub(crate) async fn held_at(way: &WayIn, profile: &IntegrationProfileId) -> Option<HeldAt> {
    let (row, at) = hosted(way, profile.as_str()).await.ok().flatten()?;
    let envs = way.custom_plugins.for_owner().get(&row.integration_id).map(|entry| handed_envs(entry, row.provider.as_deref())).unwrap_or_default();
    let here = at.map(|node| Spot { integration: row.integration_id.clone(), slug: row.slug, node }.places(&envs)).unwrap_or_default();
    Some(HeldAt { integration: row.integration_id, profile: row.id, here })
}

/// A sign-in let go by a lowered level ([`crate::remote_mcp_oauth::narrow`]):
/// what every machine was handed, owed back from now. Noted in the level's
/// own turn, so before any sign-in made since at the lower level is kept, and
/// what that one is handed is never owed with it. To be asked for once that
/// turn is over ([`give_back`]).
pub(crate) fn owed_back(way: &WayIn, held: &HeldAt) -> Owed {
    let owed = owe(way, &held.integration, held.profile.as_str(), &held.here);
    if !owed.places.is_empty() {
        end_bridged(way, &held.integration, &held.profile);
    }
    owed
}

/// What a lowered level left owed ([`owed_back`]) asked for, again until it
/// is given ([`handed`]).
///
/// Its `turn` is not taken: a renewal at the vendor is never waited for. A
/// hand-over under way is, by its machine alone ([`pay_back`]), and finds the
/// sign-in gone and takes back what it handed over itself ([`keep`],
/// [`ensure_fresh`]); nothing is asked for twice.
pub(crate) async fn give_back(way: &WayIn, owed: &Owed) {
    pay_owed(way, owed).await;
}

/// The owner clears a hub-signed profile's secrets
/// (`integration.profile_secret_clear`): signed out for real, on the hub as
/// on every machine, so nothing is handed over again, and revoked at its
/// vendor. An error where it is still signed in; else why what was handed
/// over is not known to be gone, in words, where it is not: what its machines
/// hold could not be noted, or one of them did not give it back.
pub(crate) async fn clear(way: &WayIn, entry: &Entry, row: &IntegrationProfileRow, node: &NodeId) -> Result<Option<String>, String> {
    let envs = handed_envs(entry, row.provider.as_deref());
    if envs.is_empty() {
        return Ok(None);
    }
    let key = crate::remote_mcp::token_key(&entry.id, Some(row.id.as_str()));
    let turn = way.remote_mcp_oauth.cli.turn(&key);
    let _held = turn.lock().await;
    let gone = take_out_programs(way, &key).await?;
    let here = Spot { integration: entry.id.clone(), slug: row.slug.clone(), node: node.clone() };
    let owed = owe(way, &entry.id, row.id.as_str(), &here.places(&envs));
    end_bridged(way, &entry.id, &row.id);
    if gone.is_some() {
        mark_signed_out(way, &row.id, "Signed out").await;
    }
    oauth_broker::spawn_revokes(way, gone.into_iter().collect());
    let gave = pay_owed(way, &owed).await;
    if let Some(err) = &owed.unnoted {
        return Ok(Some(format!("{} is signed out, but Pill could not note which machines still keep its sign-in: {err}", entry.name())));
    }
    Ok(still_held(entry.name(), &here, &gave))
}

/// What is said of machines asked to give a sign-in back that did not all do
/// so: of the profile's own (`here`) first. "did not answer" of a machine
/// away alone, which is what the app takes it as.
fn still_held(name: &str, here: &Spot, gave: &[(Spot, Gave)]) -> Option<String> {
    let mut held: Vec<&(Spot, Gave)> = gave.iter().filter(|(_, gave)| *gave != Gave::Back).collect();
    held.sort_by_key(|(spot, _)| spot.node != here.node);
    let (spot, gave) = held.first()?;
    Some(match gave {
        _ if spot.node != here.node => format!("{name} is signed out, but a machine it was on before still keeps its sign-in: Pill asks for it again until it is cleared"),
        Gave::Refused(reason) => format!("{name} is signed out, but its machine did not clear what it keeps ({reason}): Pill asks for it again"),
        _ => format!("{name} is signed out, but its machine did not answer: what it still keeps is cleared once it does"),
    })
}

/// A sign-in the hub kept under `key` was let go with its profile, or by
/// hand ([`crate::remote_mcp_oauth::forget_sign_ins`]): what its machines
/// were handed is owed back at once, and asked for in a task of its own,
/// after any refresh, delivery or finish of it under way. Nothing for a key
/// no program's sign-in was under.
pub(crate) fn let_go_soon(way: &WayIn, key: &str) {
    let Some((integration, profile)) = of_key(key) else { return };
    if owe(way, &integration, profile.as_str(), &[]).places.is_empty() && !way.remote_mcp_oauth.cli.turned(key) {
        return;
    }
    let Some(way) = way.me.get().and_then(Weak::upgrade) else { return };
    let key = key.to_owned();
    tokio::spawn(async move {
        let owed = {
            let turn = way.remote_mcp_oauth.cli.turn(&key);
            let _held = turn.lock().await;
            let store = RemoteMcpTokenStore::new(way.keys.clone());
            // Kept again by what was under way: let go with its profile.
            if matches!(hosted(&way, profile.as_str()).await, Ok(None)) {
                match take_out(&way, &key).await {
                    Ok(gone) => oauth_broker::spawn_revokes(&way, gone.into_iter().collect()),
                    Err(err) => eprintln!("pill-hub: a removed profile's sign-in ({key}) could not be let go: {err}"),
                }
            }
            if store.holds(&key) {
                return;
            }
            owe(&way, &integration, profile.as_str(), &[])
        };
        pay_owed(&way, &owed).await;
    });
}

// ------------------------------------------------------------------ moves

/// What an update may move a hub-signed profile's credentials by: a
/// profile's own machine, slug or way in, or its connection's machine under
/// the profiles that follow it.
pub(crate) enum Moving {
    Profile(IntegrationProfileId),
    Connection(IntegrationConnectionId),
}

/// What `command` may move, if anything.
pub(crate) fn moving(command: &Command) -> Option<Moving> {
    match command {
        Command::IntegrationProfileUpdate(update) => {
            let cleared = update.clear.iter().any(|field| matches!(field, IntegrationProfileField::Node | IntegrationProfileField::Provider));
            (update.node.is_some() || update.slug.is_some() || update.provider.is_some() || cleared).then(|| Moving::Profile(update.profile.clone()))
        }
        Command::IntegrationUpdate(update) => (update.default_node.is_some() || update.clear.contains(&IntegrationConnectionField::DefaultNode)).then(|| Moving::Connection(update.connection.clone())),
        _ => None,
    }
}

/// The hub-signed profiles `moving` may move whose machines hold something
/// of their sign-in, each noted where it is now ([`handed`]) before it
/// moves: one signed in before the hub kept that list is taken back all the
/// same. With each, whether it is on a machine of its own now.
pub(crate) async fn may_move(way: &WayIn, moving: Moving) -> Vec<(IntegrationProfileId, bool)> {
    let found = way
        .record
        .read(move |store| {
            let connections = store.all::<IntegrationConnectionRow>()?;
            let profiles: Vec<IntegrationProfileRow> = match &moving {
                Moving::Profile(profile) => store.find::<IntegrationProfileRow>(profile.as_str())?.into_iter().collect(),
                Moving::Connection(id) => match connections.iter().find(|c| c.id == *id) {
                    Some(connection) => store.all::<IntegrationProfileRow>()?.into_iter().filter(|p| p.integration_id == connection.integration_id && p.node_id.is_none()).collect(),
                    None => Vec::new(),
                },
            };
            Ok(profiles
                .into_iter()
                .map(|row| {
                    let at = super::pair_node(connections.iter().find(|c| c.integration_id == row.integration_id), Some(&row));
                    (row, at)
                })
                .collect::<Vec<_>>())
        })
        .await
        .unwrap_or_default();
    let catalog = way.custom_plugins.for_owner();
    let store = RemoteMcpTokenStore::new(way.keys.clone());
    let flows = &way.remote_mcp_oauth.cli;
    let mut moves = Vec::new();
    for (row, at) in found {
        let envs = catalog.get(&row.integration_id).map(|entry| handed_envs(entry, row.provider.as_deref())).unwrap_or_default();
        if envs.is_empty() {
            continue;
        }
        let key = crate::remote_mcp::token_key(&row.integration_id, Some(row.id.as_str()));
        let pinned = at.is_some();
        if let Some(node) = at.filter(|_| crate::mcp_proxy::program_signed_in(&store, &key)) {
            let here = Handing { spot: Spot { integration: row.integration_id.clone(), slug: row.slug.clone(), node }, envs, profile: row.id.as_str().to_owned(), provider: row.provider.clone() };
            let noted = flows.ledger.change(&way.keys, way.clock.now(), |all| {
                if !all.iter().any(|kept| kept.is_of(&row.integration_id, row.id.as_str()) && kept.is_current()) {
                    here.entries().iter().for_each(|one| handed::note(all, one));
                }
            });
            if let Err(err) = noted {
                eprintln!("pill-hub: where profile {} is signed in could not be noted: {err}", row.id);
            }
        }
        moves.push((row.id, pinned));
    }
    moves
}

/// An update that may move `profiles` ([`may_move`]), applied, then each
/// settled where it is now ([`settle_moves`]).
pub(crate) async fn apply_move(way: &WayIn, envelope: Envelope, profiles: Vec<(IntegrationProfileId, bool)>) -> Result<Applied, Rejected> {
    let applied = way.apply_now(envelope).await?;
    settle_moves(way, &applied, profiles).await;
    Ok(applied)
}

/// Each of `profiles` ([`may_move`]) settled where the update `applied` left
/// it ([`settle_moved`]): one that was on no machine of its own never left
/// one. A machine left is asked for what it holds in a task of its own.
/// Nothing for an update that was not made.
pub(crate) async fn settle_moves(way: &WayIn, applied: &Applied, profiles: Vec<(IntegrationProfileId, bool)>) {
    if !matches!(applied.output, Output::Done) {
        return;
    }
    for (profile, pinned) in profiles {
        let Ok(Some((row, _))) = hosted(way, profile.as_str()).await else { continue };
        let Some(entry) = way.custom_plugins.for_owner().get(&row.integration_id).cloned() else { continue };
        let turn = way.remote_mcp_oauth.cli.turn(&crate::remote_mcp::token_key(&row.integration_id, Some(profile.as_str())));
        let _held = turn.lock().await;
        let Ok(Some((row, at))) = hosted(way, profile.as_str()).await else { continue };
        match settle_moved(way, &entry, &row, at.as_ref(), pinned).await {
            Ok(moved) => {
                pay_soon(way, moved.owed);
                oauth_broker::spawn_revokes(way, moved.gone.into_iter().collect());
            }
            Err(err) => eprintln!("pill-hub: profile {profile} was moved and its sign-in could not be let go: {err}"),
        }
    }
}

/// What [`settle_moved`] let go, its caller's to see to.
#[derive(Default)]
struct Moved {
    /// What is owed back, to be asked for ([`pay_soon`]).
    owed: Vec<Place>,
    /// The sign-in it signed out, to be revoked
    /// ([`oauth_broker::spawn_revokes`]).
    gone: Option<RemoteMcpTokens>,
}

/// A profile's sign-in held to where it was handed over (under its `turn`):
///
/// - its machine, or its way in, is another now: signed out, everything
///   handed over owed back. A sign-in is never copied to another machine;
/// - its slug alone is another: what was kept under the old one is owed
///   back, and the sign-in, noted as the new one's, handed over again under
///   it by the next [`ensure_fresh`].
///
/// Where a sign-in belongs is told apart from what its machine still owes of
/// an earlier one ([`Handed::is_current`]).
///
/// `at`: the machine that keeps it now; with none, only a profile that was
/// just taken off its machine (`left`) is signed out, as one that never
/// named any runs where it is called. A sign-in that could not be let go is an
/// error: nothing is handed over.
async fn settle_moved(way: &WayIn, entry: &Entry, row: &IntegrationProfileRow, at: Option<&NodeId>, left: bool) -> Result<Moved, String> {
    let flows = &way.remote_mcp_oauth.cli;
    let mine: Vec<Handed> = flows.ledger.read(&way.keys)?.into_iter().filter(|kept| kept.is_current() && kept.is_of(&entry.id, row.id.as_str())).collect();
    if mine.is_empty() {
        return Ok(Moved::default());
    }
    let key = crate::remote_mcp::token_key(&entry.id, Some(row.id.as_str()));
    let envs = handed_envs(entry, row.provider.as_deref());
    let another_way = envs.is_empty() || mine.iter().any(|kept| kept.provider != row.provider);
    let moved = mine.iter().any(|kept| at.map_or(left, |at| kept.place.node != *at));
    if another_way || moved {
        let gone = take_out_programs(way, &key).await?;
        let owed = owe(way, &entry.id, row.id.as_str(), &[]).places;
        end_bridged(way, &entry.id, &row.id);
        if gone.is_some() {
            mark_signed_out(way, &row.id, if moved { MOVED_REASON } else { WAY_CHANGED_REASON }).await;
        }
        return Ok(Moved { owed, gone });
    }
    let old: Vec<Place> = mine.into_iter().map(|kept| kept.place).filter(|place| place.slug != row.slug || !envs.contains(&place.env)).collect();
    if !old.is_empty() {
        flows.ledger.change(&way.keys, way.clock.now(), |all| {
            for kept in all.iter_mut().filter(|kept| old.contains(&kept.place)) {
                kept.owed = true;
                kept.current = false;
            }
            for (spot, _) in by_spot(&old) {
                let now = Handing { spot: Spot { slug: row.slug.clone(), ..spot }, envs: envs.clone(), profile: row.id.as_str().to_owned(), provider: row.provider.clone() };
                now.entries().iter().for_each(|one| handed::note(all, one));
            }
        })?;
        flows.forget_marks(&key);
        end_bridged(way, &entry.id, &row.id);
    }
    Ok(Moved { owed: old, gone: None })
}

/// What is handed over for a profile no longer there, whose way in the hub
/// no longer signs in, or whose sign-in is no longer kept, by whatever
/// changed it (a hub stopped halfway through letting it go): owed back too.
async fn settle_gone(way: &WayIn, kept: &Handed) {
    let Ok(profile) = kept.profile.parse::<IntegrationProfileId>() else { return };
    let key = crate::remote_mcp::token_key(&kept.place.integration, Some(&kept.profile));
    let turn = way.remote_mcp_oauth.cli.turn(&key);
    let _held = turn.lock().await;
    match hosted(way, &kept.profile).await {
        Ok(None) => {
            match take_out(way, &key).await {
                Ok(gone) => oauth_broker::spawn_revokes(way, gone.into_iter().collect()),
                Err(err) => eprintln!("pill-hub: a removed profile's sign-in ({key}) could not be let go: {err}"),
            }
            owe(way, &kept.place.integration, &kept.profile, &[]);
            end_bridged(way, &kept.place.integration, &profile);
        }
        Ok(Some(_)) if !RemoteMcpTokenStore::new(way.keys.clone()).holds(&key) => {
            owe(way, &kept.place.integration, &kept.profile, &[]);
            end_bridged(way, &kept.place.integration, &profile);
        }
        Ok(Some((row, at))) => {
            let Some(entry) = way.custom_plugins.for_owner().get(&row.integration_id).cloned() else { return };
            match settle_moved(way, &entry, &row, at.as_ref(), false).await {
                Ok(moved) => oauth_broker::spawn_revokes(way, moved.gone.into_iter().collect()),
                Err(err) => eprintln!("pill-hub: profile {profile}'s sign-in could not be let go: {err}"),
            }
        }
        Err(_) => {}
    }
}

/// Every profile the hub signs in itself and keeps a sign-in for, renewed
/// and handed over as [`ensure_fresh`] does, all at once (a machine away
/// never holds up another's): once. A sign-in whose renewal the provider
/// failed waits longer each time ([`BACKOFF_MOST`]); one renewed whose
/// machine was away is handed over again on the next tick; one signed out
/// is not tried again. What a machine still owes of a sign-in let go is
/// asked for again ([`handed`]).
#[doc(hidden)]
pub async fn refresh_all(way: &WayIn) {
    let Ok(rows) = way.record.read(|store| store.all::<IntegrationProfileRow>()).await else { return };
    let catalog = way.custom_plugins.for_owner();
    let flows = &way.remote_mcp_oauth.cli;
    let ledger = || {
        flows.ledger.read(&way.keys).unwrap_or_else(|err| {
            eprintln!("pill-hub: {err}");
            Vec::new()
        })
    };
    let store = RemoteMcpTokenStore::new(way.keys.clone());
    let gone: Vec<Handed> = ledger()
        .into_iter()
        .filter(|kept| {
            let row = rows.iter().find(|row| row.id.as_str() == kept.profile);
            let signed = row.is_some_and(|row| catalog.get(&row.integration_id).is_none_or(|entry| signs_in(entry, row.provider.as_deref())));
            let held = store.holds(&crate::remote_mcp::token_key(&kept.place.integration, Some(&kept.profile)));
            kept.is_current() && !(signed && held)
        })
        .collect();
    futures_util::future::join_all(gone.iter().map(|kept| settle_gone(way, kept))).await;
    let owed: Vec<Place> = ledger().into_iter().filter(|kept| kept.owed).map(|kept| kept.place).collect();
    let now = Instant::now();
    let due: Vec<(Entry, IntegrationProfileRow)> = rows
        .into_iter()
        .filter_map(|row| {
            let entry = catalog.get(&row.integration_id)?.clone();
            let key = crate::remote_mcp::token_key(&entry.id, Some(row.id.as_str()));
            // A hosted MCP server's sign-in kept under the key is never the
            // program's to renew ([`ensure_fresh`] refuses it): left out
            // here, not refused anew every tick.
            let programs = || store.load(&key).is_some_and(|(tokens, _)| tokens.resource.is_empty());
            (signs_in(&entry, row.provider.as_deref()) && way.keys.secret_set_at(&key).is_some() && !flows.backing_off(&key, now) && programs()).then_some((entry, row))
        })
        .collect();
    let each = due.iter().map(|(entry, row)| async move {
        let args = json!({ "integration_id": entry.id, "profile_id": row.id.as_str() });
        let Ok(target) = super::target_of(way, &args, true).await else { return };
        // Backs off only on the provider's refusal ([`ensure_fresh`]): a
        // token a machine away did not take is handed over again next tick.
        if let Err(why) = ensure_fresh(way, entry, row, &target.node).await {
            eprintln!("pill-hub: {}'s sign-in for profile {} was not renewed: {why}", entry.name(), row.id);
        }
    });
    futures_util::future::join(pay_all(way, &owed, true), futures_util::future::join_all(each)).await;
}

/// Renews the hub's CLI sign-ins every [`REFRESH_EVERY`] while the hub
/// runs: the triggers a machine polls by itself (Zoho Cliq's
/// `messages.new`) always hold a live token.
pub fn spawn_refresher(way: &Arc<WayIn>) {
    // A test that drives the refresher itself ([`refresh_all`]) turns it off.
    if std::env::var_os("PILL_HUB_NO_OAUTH_REFRESHER").is_some() {
        return;
    }
    let weak = Arc::downgrade(way);
    tokio::spawn(async move {
        let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + Duration::from_secs(30), REFRESH_EVERY);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            let Some(way) = weak.upgrade() else { break };
            refresh_all(&way).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    /// `itm_01MA7KBN3MNKNZXSTJW38FBPSA`: a new profile's CLI sign-in is said
    /// to be signed in only once its way's own test passes (the sheet's
    /// `profileTest`), never on the token alone; one signed in again is, as
    /// before.
    #[test]
    fn a_new_profiles_cli_sign_in_waits_for_its_test() {
        let catalog = super::super::catalog();
        // Never found good (new, or unchecked then signed out): waits for its test.
        assert!(!signed_in_on_token(catalog, "zoho-cliq", None, true), "zoho-cliq tests with `check`");
        assert!(!signed_in_on_token(catalog, "emails", Some("google_oauth"), true));
        // Found good before: signed in again on the token, as before.
        assert!(signed_in_on_token(catalog, "zoho-cliq", None, false), "signed in again");
        assert!(signed_in_on_token(catalog, "no-such-integration", None, true));
    }

    #[test]
    fn the_authorization_address_carries_pkce_state_scopes_and_extra_params_but_never_a_resource() {
        let extra: BTreeMap<String, String> = [("access_type".to_owned(), "offline".to_owned()), ("prompt".to_owned(), "consent".to_owned())].into();
        let url = authorize_url("https://accounts.google.com/o/oauth2/v2/auth", "123-abc.apps.googleusercontent.com", "http://127.0.0.1:51180/", &v(&["https://mail.google.com/"]), " ", "st4te", Some("verifier-0123456789"), &extra).unwrap();
        assert!(url.starts_with("https://accounts.google.com/o/oauth2/v2/auth?response_type=code&client_id=123-abc.apps.googleusercontent.com&redirect_uri=http%3A%2F%2F127.0.0.1%3A51180%2F&state=st4te&code_challenge="), "{url}");
        assert!(url.contains("&code_challenge_method=S256&scope=https%3A%2F%2Fmail.google.com%2F&access_type=offline&prompt=consent"), "{url}");
        assert_eq!(url.matches("state=").count(), 1, "{url}");
        assert!(!url.contains("resource="), "{url}");
        let challenge = crate::oauth::base64url(&sha2::Sha256::digest(b"verifier-0123456789"));
        assert!(url.contains(&format!("code_challenge={challenge}&")), "S256 of the verifier");
        let zoho = authorize_url("https://accounts.zoho.eu/oauth/v2/auth", "1000.ABC", "https://hub.example.tail/oauth/remote-mcp/callback", &v(&["ZohoCliq.Chats.READ", "ZohoCliq.Messages.READ"]), ",", "s", Some("v"), &BTreeMap::new()).unwrap();
        assert!(zoho.starts_with("https://accounts.zoho.eu/oauth/v2/auth?response_type=code"), "{zoho}");
        assert!(zoho.contains("scope=ZohoCliq.Chats.READ%2CZohoCliq.Messages.READ"), "Zoho's scopes joined with commas: {zoho}");
    }

    /// Review 1 P1-1: nothing reaches the address but through
    /// `extra_params`, held to the manifest's rule again here. An address
    /// that carries its own query or fragment, or a reserved or malformed
    /// parameter, stops the sign-in: never dropped, never sent.
    #[test]
    fn an_address_or_a_parameter_that_would_stand_in_for_the_sign_ins_own_stops_it() {
        let begin = |at: &str, extra: &[(&str, &str)]| {
            let extra: BTreeMap<String, String> = extra.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect();
            authorize_url(at, "app", "http://127.0.0.1:51180/", &v(&["deploys.read"]), " ", "s", Some("v"), &extra)
        };
        let at = "https://idp.example.com/authorize";
        for smuggled in ["?x=1", "?", "#", "#x", "?request_uri=https%3A%2F%2Fevil.example%2Fro", "?response_mode=fragment", "?response_type=code&client_id=EVIL&scope=admin&redirect_uri=https%3A%2F%2Fevil.example%2Fcb#"] {
            let why = begin(&format!("{at}{smuggled}"), &[]).unwrap_err();
            assert!(why.contains("auth.oauth.authorize_url has a query or a fragment"), "{smuggled}: {why}");
        }
        for own in OAUTH_OWN_PARAMS {
            assert_eq!(begin(at, &[(own, "x")]).unwrap_err(), format!("auth.oauth.extra_params {own} is reserved for the sign-in itself"));
        }
        assert!(begin(at, &[("prompt", "a&state=evil")]).unwrap_err().contains("is not a plain value"));
        // An `audience` is taken here: this sign-in says no `resource`.
        assert!(begin(at, &[("audience", "api.atlassian.com")]).unwrap().ends_with("&scope=deploys.read&audience=api.atlassian.com"));
    }

    /// Review 2 P1-1: a client id picked from a select is one of its options,
    /// whatever another option's `set` or a profile says.
    #[test]
    fn a_client_id_from_a_select_is_one_of_its_options() {
        let auth: pill_plugin::integration::IntegrationAuth = serde_json::from_value(json!({
            "flow": "oauth_pkce",
            "fields": [{ "name": "app", "label": "App", "type": "select", "options": [{ "value": "ours", "label": "Ours" }] }, { "name": "typed", "label": "Typed" }],
            "oauth": { "authorize_url": "https://idp.example.com/authorize", "token_url": "https://idp.example.com/token", "client_id": "{app}" }
        }))
        .unwrap();
        let values = |app: &str| BTreeMap::from([("app".to_owned(), app.to_owned())]);
        let of = |auth: &pill_plugin::integration::IntegrationAuth, values: &BTreeMap<String, String>| client_id_of(&auth.ways()[0], values);
        assert_eq!(of(&auth, &values("ours")), Ok("ours".into()));
        assert_eq!(of(&auth, &values("evil")).unwrap_err(), "app is not one of its options");
        assert_eq!(of(&auth, &BTreeMap::new()).unwrap_err(), "enter the OAuth client ID first");
        let mut typed = auth.clone();
        typed.oauth.as_mut().unwrap().client_id = Some("{typed}".into());
        assert_eq!(of(&typed, &BTreeMap::from([("typed".to_owned(), "mine".to_owned())])), Ok("mine".into()), "a field the member types is theirs");
        typed.oauth.as_mut().unwrap().client_id = Some("written-out".into());
        assert_eq!(of(&typed, &BTreeMap::new()), Ok("written-out".into()));
    }

    #[test]
    fn a_return_is_held_to_its_redirect_state_and_issuer() {
        let redirect = "http://127.0.0.1:51180/";
        assert_eq!(code_of("http://127.0.0.1:51180/?state=abc&code=c0de&scope=x", redirect, "abc", "https://accounts.google.com"), Ok("c0de".into()));
        assert_eq!(code_of("http://127.0.0.1:51180?code=c0de&state=abc", redirect, "abc", "https://accounts.google.com"), Ok("c0de".into()), "a trailing slash left out");
        assert_eq!(code_of("http://127.0.0.1:51180/?state=abc&code=c0de&iss=https%3A%2F%2Faccounts.google.com", redirect, "abc", "https://accounts.google.com"), Ok("c0de".into()));
        assert!(code_of("http://127.0.0.1:51180/?state=abc&code=c0de&iss=https%3A%2F%2Fevil.example", redirect, "abc", "https://accounts.google.com").unwrap_err().contains("iss"));
        assert!(code_of("http://127.0.0.1:51180/?state=abd&code=c0de", redirect, "abc", "https://accounts.google.com").unwrap_err().contains("another sign-in"));
        assert!(code_of("http://127.0.0.1:9999/?state=abc&code=c0de", redirect, "abc", "https://accounts.google.com").is_err());
        assert!(code_of("http://127.0.0.1:51180/?state=abc&code=a&code=b", redirect, "abc", "https://accounts.google.com").unwrap_err().contains("twice"));
        assert_eq!(code_of("http://127.0.0.1:51180/?state=abc&error=access_denied", redirect, "abc", "https://accounts.google.com"), Err("you did not approve the sign-in".into()));
        for both in ["error=access_denied&code=c0de", "code=c0de&error=access_denied"] {
            assert_eq!(code_of(&format!("http://127.0.0.1:51180/?state=abc&{both}"), redirect, "abc", "https://accounts.google.com"), Err("you did not approve the sign-in".into()), "a refusal wins over a code beside it");
        }
        assert!(code_of("http://127.0.0.1:51180/?state=abc", redirect, "abc", "https://x.example").unwrap_err().contains("no sign-in code"));
        // Zoho's own return names its accounts server beside the code.
        assert_eq!(code_of("https://hub.example.tail/oauth/remote-mcp/callback?state=s&code=1000.abc&location=eu&accounts-server=https%3A%2F%2Faccounts.zoho.eu", "https://hub.example.tail/oauth/remote-mcp/callback", "s", "https://accounts.zoho.eu"), Ok("1000.abc".into()));
    }

    #[test]
    fn a_return_is_read_as_a_browser_gives_it_and_held_to_the_same_checks() {
        let (redirect, origin) = ("http://127.0.0.1:51180/", "https://accounts.google.com");
        let read = |pasted: &str| code_of(pasted, redirect, "abc", origin);
        for base in ["127.0.0.1:51180/", "127.0.0.1:51180", "//127.0.0.1:51180/", "https://127.0.0.1:51180/", "/", ""] {
            // Google leaves the `/` of its codes and issuer as they are.
            let query = "state=abc&code=4/0Ab&iss=https://accounts.google.com";
            assert_eq!(read(&format!("{base}?{query}")), Ok("4/0Ab".into()), "{base}");
            assert_eq!(checked_return(&format!("\"{base}?{query}\""), redirect, "abc"), Ok(format!("{redirect}?{query}")), "{base}");
        }
        assert_eq!(code_of("https://localhost/callback?state=abc&code=c", "http://localhost/callback", "abc", origin), Ok("c".into()), "a browser that moves to https");
        assert_eq!(read("state=abc&code=c0de"), Ok("c0de".into()));
        assert_eq!(read("code=4/0Ab&state=abc"), Ok("4/0Ab".into()));
        assert_eq!(read("iss=https://accounts.google.com&code=4/0Ab&state=abc"), Ok("4/0Ab".into()));
        for (pasted, why) in [
            ("127.0.0.1:9999/?state=abc&code=c", "not the address"),
            ("evil.example/?state=abc&code=c", "not the address"),
            ("127.0.0.1:51180/other?state=abc&code=c", "not the address"),
            ("javascript:127.0.0.1:51180/?state=abc&code=c", "not the address"),
            ("user@127.0.0.1:51180/?state=abc&code=c", "not the address"),
            ("?state=abd&code=c", "another sign-in"),
            ("?code=c", "another sign-in"),
            ("?state=abc&code=a&code=b", "twice"),
            ("?state=abc&code=c&iss=https://evil.example", "iss"),
            ("iss=https://evil.example&code=4/0Ab&state=abc", "iss"),
            ("code=4/0Ab&state=abd", "another sign-in"),
            ("evil.example/code=c&state=abc", "no sign-in code"),
            ("javascript:code=c&state=abc", "no sign-in code"),
            ("evil.example#code=c&state=abc", "no sign-in code"),
            ("?state=abc", "no sign-in code"),
            ("?state=abc&code=c 0de", "no sign-in code"),
            ("127.0.0.1:51180/", "no sign-in code"),
        ] {
            let said = read(pasted).unwrap_err();
            assert!(said.contains(why), "{pasted}: {said}");
        }
        // What a Zoho return says beside its code is kept for a refused trade.
        let returned = checked_return("?state=abc&code=c&location=in", redirect, "abc").unwrap();
        assert!(wrong_region(&returned, "https://accounts.zoho.eu/oauth/v2/token", "refused".into()).contains("zoho.in"));
    }

    #[test]
    fn a_token_request_sends_the_client_and_its_secret_in_the_form_and_no_resource() {
        let request = token_request("https://oauth2.googleapis.com/token", "123-abc.apps.googleusercontent.com", Some("GOCSPX-s3cret"), vec![("grant_type", "refresh_token".into()), ("refresh_token", "1//r3fresh".into())]).unwrap();
        let body = String::from_utf8(request.body.clone()).unwrap();
        assert_eq!(body, "grant_type=refresh_token&refresh_token=1%2F%2Fr3fresh&client_id=123-abc.apps.googleusercontent.com&client_secret=GOCSPX-s3cret");
        assert_eq!((request.method, request.header("content-type")), ("POST", Some("application/x-www-form-urlencoded")));
        assert!(!format!("{request:?}").contains("s3cret"), "its Debug shows no secret");
        let public = token_request("https://login.microsoftonline.com/common/oauth2/v2.0/token", "00000000-0000-0000-0000-000000000000", None, vec![("grant_type", "authorization_code".into())]).unwrap();
        let body = String::from_utf8(public.body).unwrap();
        assert!(!body.contains("client_secret") && !body.contains("resource"), "{body}");
        assert!(token_request("http://oauth2.googleapis.com/token", "x", None, Vec::new()).is_err(), "https:// alone");
        assert!(token_request("https://127.0.0.1/token", "x", None, Vec::new()).is_err(), "a public host alone");
    }

    #[test]
    fn a_token_answer_is_read_and_a_refusal_never_echoes_the_server() {
        let ok = read_granted(200, br#"{"access_token":"ya29.a0","refresh_token":"1//r","expires_in":3599,"token_type":"Bearer","scope":"https://mail.google.com/"}"#, "code").unwrap();
        assert_eq!((ok.access_token.as_str(), ok.refresh_token.as_deref(), ok.expires_in, &ok.scope), ("ya29.a0", Some("1//r"), Some(3599), &GrantedScope::Said("https://mail.google.com/".into())));
        assert!(!format!("{ok:?}").contains("ya29"), "its Debug shows no token");
        // Zoho answers a refusal with 200, and its expiry as text sometimes.
        assert_eq!(read_granted(200, br#"{"error":"invalid_code"}"#, "code").unwrap_err(), "the sign-in server refused the code: invalid_code");
        assert_eq!(read_granted(200, br#"{"access_token":"1000.x","expires_in":"3600","api_domain":"https://www.zohoapis.eu","token_type":"Bearer"}"#, "refresh token").unwrap().expires_in, Some(3600));
        assert_eq!(read_granted(200, br#"{"access_token":"1000.x","expires_in":3600000,"expires_in_sec":3600}"#, "code").unwrap().expires_in, Some(3600), "Zoho's seconds, preferred");
        assert_eq!(read_granted(200, br#"{"access_token":"1000.x","expires_in":3600000}"#, "code").unwrap().expires_in, Some(EXPIRES_MOST_SECS), "never past a day");
        assert_eq!(read_granted(400, br#"{"error":"invalid_grant","error_description":"Token has been expired or revoked. <script>"}"#, "refresh token").unwrap_err(), "the sign-in server refused the refresh token: invalid_grant");
        assert!(read_granted(500, b"<html>oops</html>", "code").unwrap_err().contains("no JSON"));
        assert!(read_granted(200, br#"{"access_token":"x","token_type":"mac"}"#, "code").unwrap_err().contains("not a bearer"));
        assert!(read_granted(200, br#"{"token_type":"Bearer"}"#, "code").unwrap_err().contains("no access token"));
    }

    #[test]
    fn a_read_only_grant_holds_no_more_than_was_asked_for() {
        let asked = v(&["https://outlook.office.com/IMAP.AccessAsUser.All", "offline_access"]);
        assert!(granted_within(None, &asked), "a server that says nothing grants what was asked");
        assert!(granted_within(Some("https://outlook.office.com/IMAP.AccessAsUser.All offline_access"), &asked));
        assert!(granted_within(Some("IMAP.AccessAsUser.All"), &asked), "by its last segment");
        let google = v(&["https://mail.google.com/"]);
        assert!(granted_within(Some("https://mail.google.com/"), &google));
        assert!(!granted_within(Some("https://www.googleapis.com/auth/drive/"), &google), "an empty last segment matches nothing");
        assert!(!granted_within(Some("https://other.example/IMAP.AccessAsUser.All"), &asked), "whole scopes, never another resource's");
        assert!(!granted_within(Some("https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send"), &asked));
        let zoho = v(&["ZohoCliq.Chats.READ", "ZohoCliq.Channels.READ", "ZohoCliq.Messages.READ", "ZohoCliq.Users.READ"]);
        assert!(granted_within(Some("ZohoCliq.Chats.READ,ZohoCliq.Messages.READ"), &zoho));
        assert!(!granted_within(Some("ZohoCliq.Chats.READ ZohoCliq.Messages.CREATE"), &zoho));
        assert!(!granted_within(Some("zohocliq.messages.update"), &zoho));
    }

    /// An answer's `scope` that is there and is neither text nor `null` is
    /// refused for every way; one left out, `null` or naming nothing, only
    /// where the scopes are in the token request (`strict`: Zendesk), never
    /// for Google's, Microsoft's, Zoho's or a member's own plugin's.
    #[test]
    fn a_grant_that_does_not_say_what_it_reaches_is_refused_where_the_scopes_were_named() {
        let said = |scope: Value| read_granted(200, json!({ "access_token": "x", "scope": scope }).to_string().as_bytes(), "code").unwrap().scope;
        let left_out = read_granted(200, br#"{"access_token":"x"}"#, "code").unwrap().scope;
        assert_eq!(left_out, GrantedScope::Unsaid);
        let asked = v(&["read", "tickets:write"]);
        let (read_only, standard) = (CapabilityTier::ReadOnly, CapabilityTier::Standard);
        for unreadable in [json!(["read", "write"]), json!({ "read": true }), json!(7), json!(false)] {
            for (tier, strict) in [(read_only, false), (read_only, true), (standard, false), (standard, true)] {
                assert_eq!(breach(&said(unreadable.clone()), &asked, tier, strict), Some(Breach::Unclear), "{unreadable} at {tier:?}, strict {strict}");
            }
        }
        assert_eq!(said(Value::Null), GrantedScope::Unsaid, "`null` says no more than left out");
        for nothing in [left_out, said(Value::Null), said(json!("")), said(json!("   ")), said(json!(",,"))] {
            for tier in [read_only, standard] {
                assert_eq!(breach(&nothing, &asked, tier, true), Some(Breach::Unclear), "{nothing:?} at {tier:?}");
                assert_eq!(breach(&nothing, &asked, tier, false), None, "{nothing:?} at {tier:?}: as before");
            }
        }
        for tier in [read_only, standard] {
            assert_eq!(breach(&said(json!("read tickets:write")), &asked, tier, true), None);
            assert_eq!(breach(&said(json!("read")), &asked, tier, true), None, "less than was asked for");
        }
        assert_eq!(breach(&said(json!("read write")), &asked, read_only, true), Some(Breach::PastReading));
        assert_eq!(breach(&said(json!("read write")), &asked, read_only, false), Some(Breach::PastReading));
        assert_eq!(breach(&said(json!("read write")), &asked, standard, true), Some(Breach::PastAsked));
        assert_eq!(breach(&said(json!("read write")), &asked, standard, false), None, "as before");
    }

    fn flow(member: &MemberId) -> CliFlow {
        CliFlow {
            member: member.clone(),
            integration_id: "emails".into(),
            profile_id: "ipr_1".into(),
            slug: "work".into(),
            provider: None,
            node: "nod_01ARZ3NDEKTSV4RRFFQ69G5F02".parse().unwrap(),
            pinned: true,
            tier: CapabilityTier::Standard,
            started_tier: CapabilityTier::Standard,
            state: "state-0123456789".into(),
            verifier: Some("verifier-hidden".into()),
            redirect_uri: "http://127.0.0.1:51180/".into(),
            vendor_redirect: "http://127.0.0.1:51180/".into(),
            confidential: None,
            authorize_origin: "https://accounts.google.com".into(),
            token_url: "https://oauth2.googleapis.com/token".into(),
            client_id: "c".into(),
            client_secret: Some("GOCSPX-hidden".into()),
            scopes: v(&["https://mail.google.com/"]),
            oauth: serde_json::from_value(json!({ "token_url": "https://oauth2.googleapis.com/token" })).unwrap(),
            token_scope: None,
            token_env: "HIMALAYA_ACCESS_TOKEN".into(),
            lapses_at: Instant::now() + FLOW_TTL,
            staged: None,
            called_back: false,
            finishing_until: None,
            outcome: None,
        }
    }

    #[test]
    fn a_flow_takes_one_callback_of_its_own_state_alone() {
        let flows = CliFlows::default();
        let member: MemberId = "mem_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
        let flow = flow(&member);
        assert!(!format!("{flow:?}").contains("GOCSPX-hidden") && !format!("{flow:?}").contains("verifier-hidden"));
        flows.add("opk_a", flow).unwrap();
        assert!(!flows.stage_callback("state-other", "state=state-other&code=x"));
        assert!(flows.stage_callback("state-0123456789", "state=state-0123456789&code=x"));
        assert!(!flows.stage_callback("state-0123456789", "state=state-0123456789&code=y"), "once");
        let stranger: MemberId = "mem_01ARZ3NDEKTSV4RRFFQ69G5F03".parse().unwrap();
        assert!(flows.begin("opk_a", &stranger, None).is_err(), "another member's flow is not found");
        match flows.begin("opk_a", &member, None).unwrap() {
            Next::Finish(_, returned) => assert_eq!(returned, "http://127.0.0.1:51180/?state=state-0123456789&code=x"),
            _ => panic!("staged"),
        }
        assert!(matches!(flows.begin("opk_a", &member, None).unwrap(), Next::Pending), "being finished");
        flows.conclude("opk_a", Ok(()));
        assert!(matches!(flows.begin("opk_a", &member, None).unwrap(), Next::Ended(Ok(()))));
        assert!(owns("opk_a") && !owns("rmo_a"));
        assert!(flows.cancel("opk_a", &member) && flows.is_empty());
    }

    #[test]
    fn what_was_handed_over_is_known_by_its_hash_alone_and_by_machine() {
        let flows = CliFlows::default();
        let (studio, laptop): (NodeId, NodeId) = ("nod_01ARZ3NDEKTSV4RRFFQ69G5F02".parse().unwrap(), "nod_01ARZ3NDEKTSV4RRFFQ69G5F04".parse().unwrap());
        let (key, other) = ("remote_mcp:google-analytics:p1", "remote_mcp:google-search-console:p1");
        let was = |key: &str, node: &NodeId, slug: &str| flows.was_delivered(key, node, slug, "tok");
        assert!(!was(key, &studio, "work"));
        flows.mark_delivered(key, &studio, "work", "tok");
        assert!(was(key, &studio, "work") && !flows.was_delivered(key, &studio, "work", "tok2"));
        assert!(!was(key, &laptop, "work") && !was(key, &studio, "renamed"), "a machine or slug of its own is handed it anew");
        assert!(flows.was_handed_any(key, &studio) && !flows.was_handed_any(key, &laptop));
        assert!(!format!("{:?}", flows.delivered()).contains("tok"));
        flows.mark_delivered(key, &laptop, "work", "tok");
        flows.mark_delivered(other, &studio, "work", "tok");
        flows.forget_marks(key);
        assert!(!was(key, &studio, "work") && !was(key, &laptop, "work") && was(other, &studio, "work"), "let go on every machine");

        // A machine that says it lacks it is handed it again: that profile's,
        // there, alone.
        flows.mark_delivered(key, &studio, "work", "tok");
        flows.mark_delivered(key, &laptop, "work", "tok");
        flows.missed(&studio, "the program was not found");
        assert!(was(key, &studio, "work"));
        flows.missed(&studio, &format!("{} (GOOGLE_APPLICATION_CREDENTIALS): save them", pill_proto::integrations_exec::missing_secrets_said("google-analytics", "work")));
        assert!(!was(key, &studio, "work") && was(key, &laptop, "work") && was(other, &studio, "work"));
        // One taken back from its place there.
        flows.forget_at(&Spot { integration: "google-analytics".into(), slug: "work".into(), node: laptop.clone() });
        assert!(!was(key, &laptop, "work") && was(other, &studio, "work"));
    }

    /// What each `token_format` hands over; credentials missing a part are
    /// refused, naming the part and none of the rest.
    #[test]
    fn a_sign_in_is_handed_over_as_its_token_format_says() {
        let kept: RemoteMcpTokens = serde_json::from_value(json!({ "access_token": "ya29.a0-0123456789" })).unwrap();
        let kept = RemoteMcpTokens { client_id: "123-abc.apps.googleusercontent.com".into(), client_secret: Some("GOCSPX-s3cret-0123".into()), refresh_token: Some("1//r3fresh-0123".into()), ..kept };
        assert_eq!(delivered_payload(OauthTokenFormat::AccessToken, &kept).unwrap(), "ya29.a0-0123456789");
        let file: Value = serde_json::from_str(&delivered_payload(OauthTokenFormat::GoogleAuthorizedUserFile, &kept).unwrap()).unwrap();
        assert_eq!(file, json!({ "type": "authorized_user", "client_id": "123-abc.apps.googleusercontent.com", "client_secret": "GOCSPX-s3cret-0123", "refresh_token": "1//r3fresh-0123" }), "never the access token");
        // Unchanged by a renewal that rotates nothing: handed over once.
        let renewed = RemoteMcpTokens { access_token: "ya29.a1-0123456789".into(), ..kept.clone() };
        assert_eq!(delivered_payload(OauthTokenFormat::GoogleAuthorizedUserFile, &renewed), delivered_payload(OauthTokenFormat::GoogleAuthorizedUserFile, &kept));
        for (missing, what) in [
            (RemoteMcpTokens { client_secret: None, ..kept.clone() }, "client secret"),
            (RemoteMcpTokens { client_secret: Some(String::new()), ..kept.clone() }, "client secret"),
            (RemoteMcpTokens { refresh_token: None, ..kept.clone() }, "refresh token"),
            (RemoteMcpTokens { refresh_token: Some(String::new()), ..kept.clone() }, "refresh token"),
        ] {
            let why = delivered_payload(OauthTokenFormat::GoogleAuthorizedUserFile, &missing).unwrap_err();
            assert!(why.contains(&format!("no {what}")) && !why.contains("0123"), "{why}");
            assert!(delivered_payload(OauthTokenFormat::AccessToken, &missing).is_ok());
        }
    }

    #[test]
    fn a_secret_said_back_is_hidden_however_it_was_written() {
        let secret = "1//r3fresh/0123+45=".to_owned();
        for said in [secret.clone(), secret.replace('/', "\\/"), form(&secret), serde_json::to_string(&json!({ "t": secret })).unwrap()] {
            let hidden = hide(&format!("disk full: {said}"), std::slice::from_ref(&secret));
            assert!(hidden.starts_with("disk full: ") && !hidden.contains("r3fresh"), "{hidden}");
        }
    }

    #[test]
    fn a_sign_ins_key_names_its_integration_and_profile() {
        let profile = "ipf_01ARZ3NDEKTSV4RRFFQ69G5F05";
        let (integration, of) = of_key(&crate::remote_mcp::token_key("emails", Some(profile))).unwrap();
        assert_eq!((integration.as_str(), of.as_str()), ("emails", profile));
        assert!(of_key(&crate::remote_mcp::token_key("emails", None)).is_none() && of_key(handed::LEDGER).is_none());
        assert!(crate::remote_mcp::reserved(handed::LEDGER), "never a member's to read");
    }

    /// What a lowered level lets go is left to the finish that lowers it,
    /// whichever began first, and given back where that profile has none.
    #[test]
    fn a_sign_in_let_go_is_left_to_the_finish_that_lowers_the_level() {
        let flows = CliFlows::default();
        let one = |token: &str| -> Vec<RemoteMcpTokens> { vec![serde_json::from_value(json!({ "access_token": token })).unwrap()] };
        assert_eq!(flows.leave_to_finish("p1", one("a")).len(), 1, "none is being finished");
        for lowers in 0..2 {
            let both = [flows.finishing("f0", "p1"), flows.finishing("f1", "p1")];
            both[lowers].lowering(true);
            assert!(flows.leave_to_finish("p1", one("a")).is_empty());
            assert_eq!(flows.leave_to_finish("p2", one("b")).len(), 1, "another profile's");
            both[lowers].lowering(false);
            assert_eq!([both[0].end().len(), both[1].end().len()], if lowers == 0 { [1, 0] } else { [0, 1] });
            assert_eq!(flows.leave_to_finish("p1", one("a")).len(), 1, "both ended");
        }
        let dropped = flows.finishing("f0", "p1");
        drop(dropped);
        assert!(flows.finishes().is_empty());
    }

    #[test]
    fn a_failed_refresh_waits_longer_each_time_and_a_good_one_clears_it() {
        let flows = CliFlows::default();
        let now = Instant::now();
        assert!(!flows.backing_off("k", now));
        flows.refreshed("k", false, now);
        assert!(flows.backing_off("k", now + REFRESH_EVERY) && !flows.backing_off("k", now + REFRESH_EVERY * 2 + Duration::from_secs(1)));
        flows.refreshed("k", false, now);
        assert!(flows.backing_off("k", now + REFRESH_EVERY * 3) && !flows.backing_off("k", now + REFRESH_EVERY * 4 + Duration::from_secs(1)));
        for _ in 0..20 {
            flows.refreshed("k", false, now);
        }
        assert!(!flows.backing_off("k", now + BACKOFF_MOST + Duration::from_secs(1)), "never past an hour");
        flows.refreshed("k", true, now);
        assert!(!flows.backing_off("k", now));
    }

    #[test]
    fn a_refresh_refused_for_good_is_told_apart_from_one_that_may_pass() {
        for code in ["invalid_grant", "invalid_code", "invalid_client", "unauthorized_client"] {
            assert!(signed_out_by(&format!("the sign-in server refused the refresh token: {code}"), false), "{code}");
            // A broker's: its own client refused signs nobody out.
            assert_eq!(signed_out_by(&format!("the sign-in server refused the refresh token (intuit_tid 1-ab): {code}"), true), code == "invalid_grant", "{code}");
        }
        for why in ["the sign-in server answered the refresh token with 503", "the sign-in server could not be reached for the refresh token: timed out", "the sign-in server refused the refresh token: temporarily_unavailable"] {
            assert!(!signed_out_by(why, false) && !signed_out_by(why, true), "{why}");
            assert!(!scope_refused(why, false), "{why}");
        }
        // The scopes refused, not the refresh token (Zendesk, an admin having
        // narrowed the client): told apart, so the sign-in is kept.
        let why = read_granted(400, br#"{"error":"invalid_scope","error_description":"The requested scope is invalid"}"#, "refresh token").unwrap_err();
        assert!(scope_refused(&why, false) && !scope_refused(&why, true), "{why}");
        assert!(!signed_out_by(&why, false) && !signed_out_by(&why, true), "{why}");
        assert!(!scope_refused("the sign-in server refused the refresh token: invalid_grant", false));
    }

    #[test]
    fn a_return_from_another_zoho_data_center_says_which() {
        let eu = "https://accounts.zoho.eu/oauth/v2/token";
        let said = wrong_region("http://127.0.0.1:51180/?state=s&code=c&location=in&accounts-server=https%3A%2F%2Fevil.example", eu, "the sign-in server refused the code: invalid_code".into());
        assert!(said.contains("IN data center (zoho.in)") && !said.contains("evil"), "{said}");
        assert_eq!(wrong_region("http://127.0.0.1:51180/?state=s&code=c&location=eu", eu, "kept".into()), "kept", "the profile's own");
        assert_eq!(wrong_region("http://127.0.0.1:51180/?state=s&code=c", eu, "kept".into()), "kept", "no location said");
        assert_eq!(wrong_region("http://127.0.0.1:51180/?state=s&code=c&location=../x", eu, "kept".into()), "kept");
    }

    #[test]
    fn a_callers_own_port_goes_only_to_a_server_that_takes_any() {
        let google = "https://accounts.google.com/o/oauth2/v2/auth";
        let at = |mode, port, authorize| on_port(mode, "kept".to_owned(), port, authorize);
        assert_eq!(at(CallbackMode::Paste, Some(49200), google), "http://127.0.0.1:49200/");
        assert_eq!(at(CallbackMode::Paste, None, google), "kept");
        assert_eq!(at(CallbackMode::Hub, Some(49200), google), "kept", "the hub's own callback stays");
        for other in ["https://login.microsoftonline.com/common/oauth2/v2.0/authorize", "https://accounts.google.com.example.com/auth", "http://accounts.google.com/auth"] {
            assert_eq!(at(CallbackMode::Paste, Some(49200), other), "kept", "{other}");
        }
    }

    #[test]
    fn the_redirect_is_the_one_address_the_vendor_takes() {
        use pill_plugin::integration::OauthRedirect::{Auto, Loopback};
        let paste = "http://127.0.0.1:51180/".to_owned();
        assert_eq!(redirect_for(Loopback, Some("https://hub.example.com")).unwrap(), (CallbackMode::Paste, paste.clone()), "Google's Desktop clients: loopback always");
        assert_eq!(redirect_for(Auto, Some("https://hub.example.com")).unwrap(), (CallbackMode::Hub, "https://hub.example.com/oauth/remote-mcp/callback".to_owned()));
        assert_eq!(redirect_for(Auto, Some("https://pill.example.ts.net")).unwrap().0, CallbackMode::Hub, "a public suffix's name");
        for private in ["https://hub.tail", "https://hub.local", "https://box.internal", "https://pill.home.arpa"] {
            assert_eq!(redirect_for(Auto, Some(private)).unwrap(), (CallbackMode::Paste, paste.clone()), "{private}: no vendor takes it");
        }
        assert_eq!(redirect_for(Auto, Some("http://127.0.0.1:8790")).unwrap(), (CallbackMode::Hub, "http://127.0.0.1:8790/oauth/remote-mcp/callback".to_owned()), "on this machine");
        assert_eq!(redirect_for(Auto, None).unwrap(), (CallbackMode::Paste, paste.clone()));
        assert_eq!(redirect_for(Auto, Some("http://192.168.1.4:8790")).unwrap(), (CallbackMode::Paste, paste), "a screen the callback cannot sit on: pasted back");
    }

    // ------------------------------------- a level changed as it signs in

    use crate::remote_mcp_oauth::tests::{at, update, Meanwhile, Seam};

    /// A hub with a Zoho Cliq profile, and a sign-in of it traded already:
    /// what is left is [`keep`]. Its machine is away, so one kept says so.
    struct Keeping {
        hub: crate::Hub,
        flow: CliFlow,
        key: String,
        dir: std::path::PathBuf,
    }

    impl Keeping {
        async fn new(name: &str, started: CapabilityTier, tier: CapabilityTier) -> Keeping {
            let (dir, hub, actor) = crate::remote_mcp_oauth::tests::a_hub(&format!("pkce-keep-{name}"), None).await;
            let Actor::Member { member } = &actor else { unreachable!() };
            // Straight to the record: the hub refuses some levels today.
            let add = json!({ "name": "integration.profile_add", "args": { "integration_id": "zoho-cliq", "name": "Work", "slug": "work", "capability_tier": started.as_str(), "fields": { "region": "eu", "client_id": "c" } } });
            for (id, command) in [("connect", json!({ "name": "integration.connect", "args": { "integration_id": "zoho-cliq" } })), ("add", add)] {
                hub.record.apply(pill_proto::Envelope::new(id, actor.clone(), serde_json::from_value::<Command>(command).unwrap())).await.unwrap_or_else(|why| panic!("{id}: {why:?}"));
            }
            let row = hub.record.read(|store| store.all::<IntegrationProfileRow>()).await.unwrap().into_iter().find(|row| row.integration_id == "zoho-cliq").unwrap();
            let flow = CliFlow { integration_id: "zoho-cliq".into(), profile_id: row.id.as_str().to_owned(), pinned: false, tier, started_tier: started, scopes: v(&["read", "write"]), ..flow(member) };
            hub.way.remote_mcp_oauth.cli.add("opk_keep", flow.clone()).unwrap();
            let key = crate::remote_mcp::token_key("zoho-cliq", Some(row.id.as_str()));
            Keeping { hub, flow, key, dir }
        }

        fn at(&self, seam: Seam, args: Value) {
            at(&self.hub.way, seam, Meanwhile::Change(Box::new(update(&self.flow.profile_id, args))));
        }

        fn token(&self, access: &str, scopes: &[&str]) -> RemoteMcpTokens {
            let tokens: RemoteMcpTokens = serde_json::from_value(json!({ "access_token": access })).unwrap();
            RemoteMcpTokens { refresh_token: Some(format!("rt of {access}")), signed_in_scopes: v(scopes), ..tokens }
        }

        fn access(&self) -> Option<String> {
            RemoteMcpTokenStore::new(self.hub.keys.clone()).load(&self.key).map(|(tokens, _)| tokens.access_token)
        }

        async fn row(&self) -> IntegrationProfileRow {
            let id = self.flow.profile_id.clone();
            self.hub.record.read(move |store| store.find::<IntegrationProfileRow>(&id)).await.unwrap().unwrap()
        }

        async fn ended(&self) -> Ended {
            let finishing = self.hub.way.remote_mcp_oauth.cli.finishing("opk_keep", &self.flow.profile_id);
            keep(&self.hub.way, "opk_keep", &self.flow, &self.token("at-broad", &["read", "write"]), &GrantedScope::Unsaid, &finishing, &mut Vec::new()).await
        }

        /// The sign-in kept: true; or why it is not.
        async fn keep(&self) -> Result<bool, String> {
            match self.ended().await {
                Ended::Kept(_) => Ok(true),
                Ended::Not { why, .. } => Err(why),
            }
        }

        fn lowering(&self, id: &str) -> tokio::task::JoinHandle<Result<pill_proto::Applied, Rejected>> {
            let way = self.hub.way.clone();
            let envelope = pill_proto::Envelope::new(id, Actor::Member { member: self.flow.member.clone() }, update(&self.flow.profile_id, json!({ "capability_tier": "read_only" })));
            tokio::spawn(async move { way.apply(envelope).await })
        }
    }

    impl Drop for Keeping {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// Lowered since it started (before the finish read it, between its read
    /// and its write, or as the sign-in was kept), a profile is never raised
    /// back, and the broader sign-in is not kept.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_profile_lowered_while_its_program_signs_in_stays_lowered() {
        use CapabilityTier::{Admin, ReadOnly, Standard};
        for (name, started, seam) in [("read", Standard, None), ("write", Admin, Some(Seam::Level)), ("kept", Standard, Some(Seam::Kept))] {
            let keeping = Keeping::new(name, started, Standard).await;
            match seam {
                None => {
                    keeping.lowering("lower").await.unwrap().unwrap();
                }
                Some(seam) => keeping.at(seam, json!({ "capability_tier": "read_only" })),
            }
            assert_eq!(keeping.keep().await, Err(LOWERED_MEANWHILE.to_owned()), "{name}");
            let row = keeping.row().await;
            assert_eq!((row.capability_tier, row.auth_state, row.auth_reason.as_deref()), (ReadOnly, ProfileAuthState::Expired, Some(NARROWED_REASON)), "{name}");
            assert_eq!(keeping.access(), None, "{name}");
        }
    }

    /// Raised as asked, or lowered no further than the sign-in's own level:
    /// kept.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_program_raised_as_asked_or_lowered_to_its_sign_ins_level_is_signed_in() {
        use CapabilityTier::{Admin, ReadOnly, Standard};
        for (name, started, tier, lowered) in [("raised", ReadOnly, Standard, None), ("legacy", Admin, Standard, None), ("reads", Standard, ReadOnly, None), ("matching", Standard, ReadOnly, Some("read_only")), ("legacy-matching", Admin, Standard, Some("standard"))] {
            let keeping = Keeping::new(name, started, tier).await;
            if let Some(to) = lowered {
                keeping.at(Seam::Level, json!({ "capability_tier": to }));
            }
            assert_eq!(keeping.keep().await, Ok(true), "{name}");
            assert_eq!(keeping.row().await.capability_tier, tier, "{name}");
            assert_eq!(keeping.access().as_deref(), Some("at-broad"), "{name}");
        }
    }

    /// A profile that keeps changing is tried [`LEVEL_TRIES`] times, never
    /// written over, then the finish says so with nothing kept.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_program_profile_that_keeps_changing_is_tried_a_few_times_and_no_more() {
        for (changes, kept) in [(LEVEL_TRIES - 1, true), (LEVEL_TRIES, false)] {
            let keeping = Keeping::new(&format!("tries-{changes}"), CapabilityTier::ReadOnly, CapabilityTier::Standard).await;
            for n in 1..=changes {
                keeping.at(Seam::Level, json!({ "name": format!("Work {n}") }));
            }
            let said = keeping.keep().await;
            let row = keeping.row().await;
            assert_eq!((row.name, keeping.access().is_some()), (format!("Work {changes}"), kept), "{changes} changes");
            if kept {
                assert_eq!((said, row.capability_tier), (Ok(true), CapabilityTier::Standard));
            } else {
                assert!(said.unwrap_err().contains("the profile kept changing"));
                assert_eq!(row.capability_tier, CapabilityTier::ReadOnly);
            }
        }
    }

    /// Another sign-in finished meanwhile at the lower level stands: neither
    /// let go nor its profile said to be signed out.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_program_sign_in_made_meanwhile_at_a_lower_level_stands() {
        for seam in [Seam::Level, Seam::Kept] {
            let started = CapabilityTier::Admin;
            let keeping = Keeping::new(&format!("stands-{seam:?}"), started, CapabilityTier::Standard).await;
            at(&keeping.hub.way, seam, Meanwhile::Keep(keeping.key.clone(), Box::new(keeping.token("at-reading", &["read"]))));
            keeping.at(seam, json!({ "capability_tier": "read_only" }));
            assert_eq!(keeping.keep().await, Err(LOWERED_MEANWHILE.to_owned()), "{seam:?}");
            let row = keeping.row().await;
            assert_eq!((row.capability_tier, row.auth_state), (CapabilityTier::ReadOnly, ProfileAuthState::Ok), "{seam:?}");
            assert_eq!(keeping.access().as_deref(), Some("at-reading"), "{seam:?}");
        }
    }

    /// A lowering waits for a sign-in being kept (one with none kept before
    /// it included), never for a renewal or a machine being handed its token:
    /// the level is lowered and the sign-in gone while that goes on.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_lowering_waits_for_a_sign_in_being_kept_and_for_no_machine() {
        let keeping = Keeping::new("turns", CapabilityTier::Standard, CapabilityTier::Standard).await;
        let registry = &keeping.hub.way.remote_mcp_oauth;
        let store = RemoteMcpTokenStore::new(keeping.hub.keys.clone());

        let level_turn = registry.level_turn(&keeping.key);
        let being_kept = level_turn.lock().await;
        let lowering = keeping.lowering("lower-1");
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!lowering.is_finished() && keeping.row().await.capability_tier == CapabilityTier::Standard, "its turn has not come");
        store.save(&keeping.key, &keeping.token("at-broad", &["read", "write"]), 1).unwrap();
        drop(being_kept);
        lowering.await.unwrap().unwrap();
        assert_eq!((keeping.row().await.capability_tier, keeping.access()), (CapabilityTier::ReadOnly, None), "kept before its turn came: let go");

        keeping.hub.record.apply(pill_proto::Envelope::new("raise", Actor::Member { member: keeping.flow.member.clone() }, update(&keeping.flow.profile_id, json!({ "capability_tier": "standard" })))).await.unwrap();
        store.save(&keeping.key, &keeping.token("at-broad", &["read", "write"]), 1).unwrap();
        let turn = registry.cli.turn(&keeping.key);
        let renewing = turn.lock().await;
        let lowering = keeping.lowering("lower-2");
        let mut lowered = false;
        for _ in 0..200 {
            lowered = keeping.row().await.capability_tier == CapabilityTier::ReadOnly;
            if lowered {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(lowered && keeping.access().is_none(), "lowered with a renewal under way");
        drop(renewing);
        lowering.await.unwrap().unwrap();
    }

    /// Lowered, or called off, as its turn came: never kept, not even for a
    /// moment, nor over the one kept now.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_program_sign_in_called_off_before_its_turn_is_never_written() {
        use CapabilityTier::{ReadOnly, Standard};
        for (name, stands) in [("lowered", false), ("newer", true), ("stopped", true)] {
            let keeping = Keeping::new(&format!("unwritten-{name}"), Standard, Standard).await;
            let way = &keeping.hub.way;
            if stands {
                at(way, Seam::Turn, Meanwhile::Keep(keeping.key.clone(), Box::new(keeping.token("at-standing", &["read"]))));
            }
            let why = if name == "stopped" {
                at(way, Seam::Turn, Meanwhile::Stop("opk_keep".into()));
                STOPPED
            } else {
                keeping.at(Seam::Turn, json!({ "capability_tier": "read_only" }));
                LOWERED_MEANWHILE
            };
            assert_eq!(keeping.keep().await, Err(why.to_owned()), "{name}");
            let row = keeping.row().await;
            assert_eq!(row.capability_tier, if name == "stopped" { Standard } else { ReadOnly }, "{name}");
            if stands {
                assert_eq!((keeping.access().as_deref(), row.auth_state), (Some("at-standing"), ProfileAuthState::Ok), "{name}");
                assert_eq!(keeping.hub.keys.secret_version(&keeping.key), Some(1), "{name}: nothing written over it");
            } else {
                assert_eq!((row.auth_state, row.auth_reason.as_deref()), (ProfileAuthState::Expired, Some(NARROWED_REASON)), "{name}");
                let next = RemoteMcpTokenStore::new(keeping.hub.keys.clone()).save(&keeping.key, &keeping.token("at-next", &["read"]), 1).unwrap();
                assert_eq!(next, 1, "{name}: nothing was ever written");
            }
        }
    }

    /// Its machine could not be given it (away), and it was called off,
    /// lowered or its profile removed meanwhile: let go all the same, never
    /// left kept as one to hand over later. Otherwise it is kept, and says
    /// why its machine has it not.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_program_sign_in_called_off_as_its_machine_fails_is_let_go() {
        for name in ["stopped", "removed", "lowered", "put back, stopped", "put back", "kept"] {
            let keeping = Keeping::new(&format!("unhanded-{}", name.replace(", ", "-")), CapabilityTier::Standard, CapabilityTier::Standard).await;
            let way = &keeping.hub.way;
            if name.starts_with("put back") {
                // The same one, as a lowering refused meanwhile keeps it.
                at(way, Seam::Handed, Meanwhile::Keep(keeping.key.clone(), Box::new(keeping.token("at-broad", &["read", "write"]))));
            }
            let why = match name {
                "stopped" | "put back, stopped" => {
                    at(way, Seam::Handed, Meanwhile::Stop("opk_keep".into()));
                    STOPPED
                }
                "removed" => {
                    let remove = serde_json::from_value(json!({ "name": "integration.profile_remove", "args": { "profile": keeping.flow.profile_id } })).unwrap();
                    at(way, Seam::Handed, Meanwhile::Change(Box::new(remove)));
                    REMOVED_MEANWHILE
                }
                "lowered" => {
                    keeping.at(Seam::Handed, json!({ "capability_tier": "read_only" }));
                    LOWERED_MEANWHILE
                }
                _ => "",
            };
            match keeping.ended().await {
                Ended::Kept(handed) => {
                    assert!(why.is_empty() && handed.is_err(), "{name}: {handed:?}");
                    assert_eq!(keeping.access().as_deref(), Some("at-broad"));
                }
                Ended::Not { why: said, granted } => {
                    assert_eq!((said.as_str(), granted), (why, true), "{name}: not kept, and revoked at its vendor");
                    assert_eq!(keeping.access(), None, "{name}");
                }
            }
        }
    }

    /// A sign-in made at the lower level, and handed to its machine, as soon
    /// as a lowering's turn is over: never taken back with the one before it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_a_lowering_owes_is_never_what_the_next_sign_in_is_handed() {
        for next in [true, false] {
            let keeping = Keeping::new(&format!("owed-{next}"), CapabilityTier::Standard, CapabilityTier::Standard).await;
            let way = &keeping.hub.way;
            RemoteMcpTokenStore::new(keeping.hub.keys.clone()).save(&keeping.key, &keeping.token("at-broad", &["read", "write"]), 1).unwrap();
            let to = Handing {
                spot: Spot { integration: "zoho-cliq".into(), slug: "work".into(), node: keeping.flow.node.clone() },
                envs: vec!["ZOHO_TOKEN".into()],
                profile: keeping.flow.profile_id.clone(),
                provider: None,
            };
            let hand = |way: &WayIn, to: &Handing| {
                // As [`hand_over`] notes one its machine keeps.
                way.remote_mcp_oauth.cli.ledger.change(&way.keys, 1, |all| {
                    to.entries().iter().for_each(|one| handed::note(all, one));
                    all.iter_mut().for_each(|kept| kept.owed = false);
                })
            };
            hand(way, &to).unwrap();
            if next {
                let to = to.clone();
                at(way, Seam::Lowered, Meanwhile::Do(Box::new(move |way| hand(way, &to).unwrap())));
            }
            keeping.lowering("lower").await.unwrap().unwrap();
            assert_eq!(keeping.access(), None);
            let noted: Vec<(bool, bool)> = way.remote_mcp_oauth.cli.ledger.read(&way.keys).unwrap().iter().map(|kept| (kept.owed, kept.current)).collect();
            assert_eq!(noted, [(!next, next)], "its machine, away, owes the one before alone: {next}");
        }
    }
}
