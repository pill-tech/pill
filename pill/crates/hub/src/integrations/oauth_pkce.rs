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
use pill_proto::{Actor, Applied, CapabilityTier, Command, Envelope, Expect, IntegrationConnectionField, IntegrationConnectionId, IntegrationConnectionRow, IntegrationProfileField, IntegrationProfileId, IntegrationProfileRow, MemberId, NodeId, Output, ProfileAuthState, Rejected, RowKind, RowRef, ThreadId};
use serde_json::{json, Value};
use sha2::Digest as _;

use self::handed::{by_spot, Handed, Handing, Ledger, Place, Spot};
use super::oauth_broker::{self, Confidential};
use super::Entry;
use crate::remote_mcp::{percent_decode, scrub_text, GrantedScope, HttpRequest, KeptGrant, RemoteMcpTokenStore, RemoteMcpTokens, Transport, TOKEN_PREFIX};
use crate::remote_mcp_oauth::{connected_redirect, lowered_since, mark_signed_out, mark_unless_kept, removed_profiles_past, revoke_past_removed, CallbackMode, ThreadSlot, FINISH_WITHIN, FLOW_TTL, LEVEL_CHANGED, LOWERED_MEANWHILE, MAX_FLOWS, NARROWED_REASON, PASTE_PORT, THREAD_PASTE_REFUSED, THREAD_SIGNED_IN_REFUSED};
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
/// [`BACKOFF_MOST`] for a refresh refused for its scopes alone
/// ([`scope_refused`]): the sign-in works again as soon as they are allowed
/// again, and only a renewal finds that out.
pub const SCOPE_BACKOFF_MOST: Duration = Duration::from_secs(10 * 60);
/// What a profile whose refresh was refused is told.
pub const SIGNED_OUT_REASON: &str = "Sign-in ended, sign in again";
/// What a profile broken another way already (its program not installed, a
/// machine's permission taken back) is told once its refresh is refused for
/// its scopes: never [`SIGNED_OUT_REASON`], which a renewal that works takes
/// back ([`renewed_again`]) and so would find it good with that still broken.
pub const SCOPES_REFUSED_REASON: &str = "Scopes no longer allowed, sign in again";
/// What a profile moved to another machine is told: its sign-in never moves
/// with it.
pub const MOVED_REASON: &str = "Moved to another machine, sign in again";
/// What a profile given another way in is told.
pub const WAY_CHANGED_REASON: &str = "Way in changed, sign in again";
/// The longest answer of a token endpoint read.
const TOKEN_ANSWER_MOST: usize = 64 * 1024;
/// What stands in for a refresh token where a program asks for one and the hub
/// alone renews its sign-in: no secret, and no token any server gave.
const HUB_RENEWS: &str = "renewed-by-pill";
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
/// way's `auth.oauth.token_format` says: the access token, Google's
/// `authorized_user` credentials, or `whoop-ai-mcp`'s tokens file. Fails
/// closed: credentials missing the client's secret or the refresh token are
/// never handed over, nor a tokens file with no end to it.
pub fn delivered_payload(format: OauthTokenFormat, kept: &RemoteMcpTokens) -> Result<String, String> {
    match format {
        OauthTokenFormat::AccessToken => Ok(kept.access_token.clone()),
        OauthTokenFormat::GoogleAuthorizedUserFile => {
            let given = |value: &Option<String>, what: &str| value.clone().filter(|value| !value.is_empty()).ok_or_else(|| format!("the sign-in keeps no {what}"));
            let client_secret = given(&kept.client_secret, "client secret")?;
            let refresh_token = given(&kept.refresh_token, "refresh token")?;
            Ok(json!({ "type": "authorized_user", "client_id": kept.client_id, "client_secret": client_secret, "refresh_token": refresh_token }).to_string())
        }
        // `whoop-ai-mcp`'s `OAuthTokens`: it takes no file without all three,
        // `expires_at` in milliseconds. WHOOP ends the tokens before at each
        // renewal, so only the hub renews: what stands in for the refresh
        // token renews nothing.
        OauthTokenFormat::WhoopTokensFile => {
            let expires_at = kept.expires_at_ms.ok_or("the sign-in does not say when it runs out")?;
            Ok(json!({ "access_token": kept.access_token, "refresh_token": HUB_RENEWS, "expires_at": expires_at }).to_string())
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
    /// The thread that started it for the owner, which alone polls or calls
    /// it off ([`crate::remote_mcp_oauth::for_thread`]); none for one the
    /// member's own screen started.
    thread: Option<ThreadId>,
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
    /// The version of the sign-in kept for the profile as this one started
    /// (none kept: none): a thread's never takes the place of one kept since
    /// ([`crate::remote_mcp_oauth::would_replace`]).
    stood: Option<u64>,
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
            .field("thread", &self.thread)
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
    /// Sign-ins whose refresh failed: how, how often in a row that way, and
    /// when the refresher tries again ([`Failed::most`]).
    backoff: Mutex<HashMap<String, (Failed, u32, Instant)>>,
    /// The flows being finished, by flow id.
    finishes: Mutex<HashMap<String, Finish>>,
    /// The discovery documents read ([`oauth_broker::discover`]), and when.
    discovered: Mutex<HashMap<String, (Instant, Value)>>,
}

/// How a refresh failed, as the refresher waits after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Failed {
    /// Refused for its scopes alone ([`scope_refused`]).
    Scopes,
    /// Any other way.
    Otherwise,
}

impl Failed {
    /// The longest wait after it.
    fn most(self) -> Duration {
        match self {
            Failed::Scopes => SCOPE_BACKOFF_MOST,
            Failed::Otherwise => BACKOFF_MOST,
        }
    }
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

    /// Whether the flow `id` is kept and was started by `thread`.
    pub(crate) fn started_by(&self, id: &str, thread: &ThreadId) -> bool {
        self.lock().get(id).is_some_and(|flow| flow.thread.as_ref() == Some(thread))
    }

    /// How many programs' sign-ins `thread` started are kept.
    pub(crate) fn kept_for(&self, thread: &ThreadId) -> usize {
        let mut flows = self.lock();
        Self::sweep(&mut flows, Instant::now());
        flows.values().filter(|flow| flow.thread.as_ref() == Some(thread)).count()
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

    /// The flow `id` of `profile`, a program's own or a hosted server's,
    /// begins to be finished ([`Finishing`]).
    pub(crate) fn finishing(&self, id: &str, profile: &str) -> Finishing<'_> {
        self.finishes().insert(id.to_owned(), Finish { profile: profile.to_owned(), lowering: false, left: Vec::new() });
        Finishing { flows: self, id: id.to_owned() }
    }

    /// Whether the flow `id`, being finished, lowers its profile's level now.
    pub(crate) fn lowering(&self, id: &str, now: bool) {
        if let Some(finish) = self.finishes().get_mut(id) {
            finish.lowering = now;
        }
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
        self.backoff.lock().unwrap_or_else(PoisonError::into_inner).get(key).is_some_and(|(_, _, next)| now < *next)
    }

    /// A refresh of `key` failed or worked (`failed: None`): the next try put
    /// off, doubling from [`REFRESH_EVERY`] to [`Failed::most`], or now. One
    /// that failed another way than the last is the first of its own: many
    /// refused for their scopes never put off the next after a passing outage
    /// for an hour.
    fn refreshed(&self, key: &str, failed: Option<Failed>, now: Instant) {
        let mut backoff = self.backoff.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(failed) = failed else {
            backoff.remove(key);
            return;
        };
        let failures = backoff.get(key).filter(|(last, _, _)| *last == failed).map_or(0, |(_, failures, _)| *failures).saturating_add(1);
        let wait = REFRESH_EVERY.saturating_mul(1u32 << failures.min(6)).min(failed.most());
        backoff.insert(key.to_owned(), (failed, failures, now + wait));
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
pub(crate) struct Finishing<'a> {
    flows: &'a CliFlows,
    id: String,
}

impl Finishing<'_> {
    /// Whether it is this one that lowers its profile's level now.
    fn lowering(&self, now: bool) {
        self.flows.lowering(&self.id, now);
    }

    /// Finished: what was left to it. Nothing is from here on.
    pub(crate) fn end(&self) -> Vec<RemoteMcpTokens> {
        self.flows.finishes().remove(&self.id).map(|finish| finish.left).unwrap_or_default()
    }
}

impl Drop for Finishing<'_> {
    /// One that [ended](Finishing::end) left nothing. One cut short (its task
    /// gone) with sign-ins left to it is said: nobody revokes them now.
    fn drop(&mut self) {
        let unseen = self.flows.finishes().remove(&self.id);
        if let Some(said) = unseen.and_then(|finish| left_unseen(&finish)) {
            eprintln!("pill-hub: {said}");
        }
    }
}

/// What is said of a finish that never saw to what was left to it: whose and
/// how many, never a token. None where nothing was.
fn left_unseen(finish: &Finish) -> Option<String> {
    let left = finish.left.len();
    (left > 0).then(|| format!("a sign-in of profile {} stopped before it ended, with {left} let go left to it: not revoked at their vendor, which may still list Pill", finish.profile))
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

/// Whether the hub's callback at `redirect` (an address
/// [`crate::remote_mcp_oauth::callback_redirect`]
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
/// way's pin (`auth.oauth.redirect`), else the route the screen is connected
/// by ([`connected_redirect`]: the hub's own callback on `origin`, the app's
/// page on `bounce`, the loopback address pasted back, `fallback` where the
/// way names its own). The very address sent to the vendor, which the sheet
/// shows alone.
pub fn redirect_for(pin: pill_plugin::integration::OauthRedirect, origin: Option<&str>, bounce: Option<&str>, fallback: Option<&str>) -> (CallbackMode, String) {
    if pin == pill_plugin::integration::OauthRedirect::Loopback {
        return (CallbackMode::Paste, paste_redirect());
    }
    connected_redirect(origin, bounce, fallback)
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
/// whose way the hub signs in ([`signs_in`]). One a `thread` starts for the
/// owner (by the `slot` it reserved) is of a profile it sees whose sign-in
/// does not stand ([`crate::remote_mcp_oauth::may_sign_in`]), on a machine it
/// may set an integration up on (its token is handed there), and comes back
/// to the hub alone.
pub(crate) async fn start(way: &WayIn, member: &MemberId, slot: Option<ThreadSlot<'_>>, args: &Value) -> Result<Output, Rejected> {
    let by = slot.as_ref().map(|slot| slot.thread().clone());
    let thread = by.as_ref();
    let target = match thread {
        Some(thread) => {
            let target = super::target_for(way, thread, args, true).await?;
            super::node_for_thread(way, thread, &target.node).await?;
            target
        }
        None => super::target_of(way, args, true).await?,
    };
    let (entry, row) = (target.entry, target.row.ok_or_else(|| Rejected::invalid("name the `profile_id` to sign in"))?);
    let provider = row.provider.clone().or(super::opt_text(args, "provider")?);
    let auth_way: AuthWay<'_> = entry.manifest.way(provider.as_deref()).map_err(Rejected::invalid)?;
    if !auth_way.hub_pkce() {
        return Err(Rejected::invalid(format!("{} does not sign in through Pill here", entry.name())));
    }
    // Before anything is asked of the vendor.
    let stood = match thread {
        Some(_) => crate::remote_mcp_oauth::may_sign_in(way, Some(row.auth_state), &crate::remote_mcp::token_key(&entry.id, Some(row.id.as_str())))?,
        None => None,
    };
    let oauth = auth_way.oauth.ok_or_else(|| Rejected::invalid("auth.oauth is missing"))?;
    let token_env = oauth.token_env.clone().ok_or_else(|| Rejected::invalid("auth.oauth.token_env is missing"))?;
    // Before any browser is opened: a machine that could not keep the sign-in
    // where its program reads it.
    if oauth.token_format.is_some_and(|format| format.home_file().is_some()) {
        way.files().map_or(Ok(()), |files| files.keeps_home_secret_files(&target.node)).map_err(Rejected::invalid)?;
    }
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
            let bounce = super::opt_text(args, "bounce_origin")?.filter(|_| way.offers_feature(crate::oauth_capture::FEATURE));
            // An app from before shows the loopback address Pill pastes back
            // from, and knows no other: it is sent that, never the way's own.
            let shows = crate::remote_mcp_oauth::shows_connected_redirect(args);
            let (mode, redirect) = redirect_for(oauth.redirect.unwrap_or_default(), origin.as_deref(), bounce.as_deref().filter(|_| shows), oauth.fallback_redirect_uri.as_deref().filter(|_| shows));
            let redirect = on_port(mode, redirect, crate::oauth_capture::client_port_arg(args)?, &authorize);
            oauth_broker::Start { client_id, client_secret, state: random(32)?, vendor_redirect: redirect.clone(), returns_to: redirect, mode, kept: None }
        }
    };
    let oauth_broker::Start { client_id, client_secret, state, vendor_redirect, returns_to: redirect_uri, mode, kept: confidential } = begun;
    if thread.is_some() && mode != CallbackMode::Hub {
        return Err(Rejected::invalid(THREAD_PASTE_REFUSED));
    }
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
        thread: thread.cloned(),
        integration_id: entry.id.clone(),
        profile_id: row.id.as_str().to_owned(),
        slug: row.slug.clone(),
        provider: row.provider.clone(),
        node: target.node,
        pinned,
        tier,
        started_tier: row.capability_tier,
        stood,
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
    match slot {
        Some(slot) => slot.keep(|| way.remote_mcp_oauth.cli.add(&flow_id, flow))?,
        None => way.remote_mcp_oauth.cli.add(&flow_id, flow)?,
    }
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
/// ([`oauth_broker::spawn_revokes_past`]), once.
///
/// Never one to the company the profile is signed in to now: the vendor does
/// not say that revoking it leaves the other be. While another sign-in of
/// the same profile is still being finished, that is not known yet: what
/// this one let go is left to that one.
async fn finish(way: &WayIn, id: &str, flow: &CliFlow, returned: &str) -> Result<(), String> {
    let finishing = way.remote_mcp_oauth.cli.finishing(id, &flow.profile_id);
    let mut gone = Vec::new();
    let outcome = traded(way, id, flow, returned, &finishing, &mut gone).await;
    see_to_gone(way, flow, &finishing, gone).await;
    outcome
}

/// [`finish`]'s end: what it let go (`gone`), and what was left to it, left
/// to another finish of the profile or revoked.
///
/// In a turn of the profile's level, so what is kept is never read between a
/// refused lowering's letting it go and keeping it again
/// ([`crate::remote_mcp_oauth::narrow`]), and a lowering under way has left
/// what it let go.
///
/// What is under a removed profile's key keeps none of it from being revoked
/// ([`removed_profiles_past`]), this very profile's included: its removal lets
/// go of that.
async fn see_to_gone(way: &WayIn, flow: &CliFlow, finishing: &Finishing<'_>, mut gone: Vec<RemoteMcpTokens>) {
    let key = crate::remote_mcp::token_key(&flow.integration_id, Some(&flow.profile_id));
    let level_turn = way.remote_mcp_oauth.level_turn(&key);
    let _level = level_turn.lock().await;
    // Both read first: what is kept is told, and the rest revoked, with no
    // wait between.
    let mut past = removed_profiles_past(way).await;
    #[cfg(test)]
    crate::remote_mcp_oauth::tests::meanwhile(way, &flow.member, crate::remote_mcp_oauth::tests::Seam::Told).await;
    let removed = matches!(hosted(way, &flow.profile_id).await, Ok(None));
    // Removed between the two, it was not told above.
    if removed {
        past.removed(std::slice::from_ref(&key));
    }
    gone.extend(finishing.end());
    let now = RemoteMcpTokenStore::new(way.keys.clone()).load(&key).filter(|_| !removed).map(|(now, _)| now);
    let mut mine: Vec<RemoteMcpTokens> = Vec::new();
    for gone in way.remote_mcp_oauth.cli.leave_to_finish(&flow.profile_id, gone) {
        // Called off or moved, and its level lowered too, a sign-in is let go
        // by both: revoked once. So is one let go as it renewed, with the one
        // it was before, where its refresh token stayed the same.
        let again = mine.iter().any(|one| revoked_as_one(one, &gone));
        if !again && !now.as_ref().is_some_and(|now| oauth_broker::same_company(&gone, now)) {
            mine.push(gone);
        }
    }
    oauth_broker::spawn_revokes_past(way, mine, past);
}

/// Whether revoking one of two sign-ins let go is revoking the other: the
/// very same one ([`same_tokens`]), or two that only one token is sent for,
/// the same, by the same client to the same place ([`oauth_broker::revoke`]:
/// its refresh token alone, or its access token where it has none).
fn revoked_as_one(a: &RemoteMcpTokens, b: &RemoteMcpTokens) -> bool {
    let (Some(at), Some(bt)) = (&a.confidential, &b.confidential) else { return same_tokens(a, b) };
    fn sent(tokens: &RemoteMcpTokens) -> &str {
        tokens.refresh_token.as_deref().unwrap_or(&tokens.access_token)
    }
    (&a.client_id, &at.broker, &at.env, &at.revoke_url) == (&b.client_id, &bt.broker, &bt.env, &bt.revoke_url) && sent(a) == sent(b)
}

/// Sign-ins of `profile` let go under its `turn`, revoked at their vendor:
/// by a sign-in of it being finished, where one is, once what the profile
/// keeps in the end is known ([`see_to_gone`]). That one may be to the same
/// company, and waits for this very turn to be kept: held until this returns,
/// what else is kept having been read by then. Seen to all the same where its
/// caller goes meanwhile.
async fn revoke_or_leave_in_turn(way: &WayIn, profile: &IntegrationProfileId, gone: Vec<RemoteMcpTokens>) {
    let Some(revoking) = revoking_or_left(way, profile, gone) else { return };
    if let Err(err) = revoking.await {
        eprintln!("pill-hub: profile {profile}'s sign-in was let go, and its revoking cut short: {err}");
    }
}

/// [`revoke_or_leave_in_turn`], of a hosted server's let go as it renewed
/// ([`crate::mcp_proxy`]), and never waited for. What else is kept is read a
/// moment later, in no turn: another by its client at its server kept
/// meanwhile only holds it back.
pub(crate) fn revoke_or_leave(way: &WayIn, profile: &IntegrationProfileId, gone: Vec<RemoteMcpTokens>) {
    drop(revoking_or_left(way, profile, gone));
}

/// `gone`, left at once to a sign-in of `profile` being finished; or, where
/// none is, revoked past what removed profiles still have kept, in the task
/// given back ([`revoke_past_removed`]): over once what else is kept was read.
/// None where there is nothing to revoke.
fn revoking_or_left(way: &WayIn, profile: &IntegrationProfileId, gone: Vec<RemoteMcpTokens>) -> Option<tokio::task::JoinHandle<()>> {
    let mine = way.remote_mcp_oauth.cli.leave_to_finish(profile.as_str(), gone);
    revoke_past_removed(way, mine, oauth_broker::PassedOver::default())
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
    // It is good once: never traded for a sign-in a move would keep nowhere.
    way.keys.stays()?;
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
        revocation_endpoint: None,
        client_id: flow.client_id.clone(),
        client_secret: flow.client_secret.clone(),
        auth_method: if flow.client_secret.is_some() { TokenEndpointAuthMethod::ClientSecretPost } else { TokenEndpointAuthMethod::None },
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
    let key = crate::remote_mcp::token_key(&flow.integration_id, Some(&flow.profile_id));
    // Signed in by the member while a thread's waited: nothing of theirs is
    // touched, the level before it included.
    let replaces = || crate::remote_mcp_oauth::would_replace(way, Some(&flow.profile_id), &key, flow.stood);
    if flow.thread.is_some() && replaces().await {
        return Ended::not(THREAD_SIGNED_IN_REFUSED);
    }
    // The profile's level first, then the sign-in kept, then the machine
    // given its token: a profile removed meanwhile keeps nothing.
    if let Err(why) = set_level(way, id, flow, finishing).await {
        return Ended::not(why);
    }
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
    // Again in this turn, which the member's own sign-in is kept in too.
    if flow.thread.is_some() && replaces().await {
        drop(level);
        return Ended::not(THREAD_SIGNED_IN_REFUSED);
    }
    let store = RemoteMcpTokenStore::new(way.keys.clone());
    let before = store.load(&key).map(|(tokens, _)| tokens);
    if let Err(why) = way.keys.write(|_| store.save(&key, kept, way.clock.now())).await {
        return Ended::not(why);
    }
    gone.extend(before);
    #[cfg(test)]
    crate::remote_mcp_oauth::tests::meanwhile(way, &flow.member, crate::remote_mcp_oauth::tests::Seam::Kept).await;
    flows.refreshed(&key, None, Instant::now());
    let to = Handing {
        spot: Spot { integration: flow.integration_id.clone(), slug: flow.slug.clone(), node: flow.node.clone() },
        envs: flow.oauth.handed_envs(),
        profile: flow.profile_id.clone(),
        provider: row.provider.clone(),
    };
    let wanted = still_wanted(way, id, flow).await;
    drop(level);
    if let Err(why) = wanted {
        return undo(way, flow, &store, &key, kept, (&to, false), why).await;
    }
    let handed = hand_over(way, &key, &to, &payload).await;
    #[cfg(test)]
    crate::remote_mcp_oauth::tests::meanwhile(way, &flow.member, crate::remote_mcp_oauth::tests::Seam::Handed).await;
    let level = level_turn.lock().await;
    let row = match still_wanted(way, id, flow).await {
        Ok(row) if version_of(&store, &key, kept).is_some() => row,
        wanted => {
            drop(level);
            return undo(way, flow, &store, &key, kept, (&to, handed.is_ok()), wanted.err().unwrap_or("the profile was signed out while it signed in")).await;
        }
    };
    // Its MCP server, where it is one: a session started under the sign-in
    // before is ended, and every thread's servers are worked out again.
    super::profile_signed_in_again(way, &flow.integration_id, &row.id);
    if let Some(mcp) = way.mcp.get() {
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
            return Err(LEVEL_CHANGED.into());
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
/// level than the flow's, and a thread's at no higher one either (it was
/// brought to the flow's by [`set_level`], and a narrower sign-in is never
/// good for a level raised since). The profile as it is; or why not.
async fn still_wanted(way: &WayIn, id: &str, flow: &CliFlow) -> Result<IntegrationProfileRow, &'static str> {
    let row = still_there(way, id, flow).await?;
    if row.capability_tier < flow.tier {
        return Err(LOWERED_MEANWHILE);
    }
    if flow.thread.is_some() && row.capability_tier != flow.tier {
        return Err(LEVEL_CHANGED);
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
    store.load(key).filter(|(now, _)| same_tokens(now, mine)).map(|(_, version)| version)
}

/// Whether two sign-ins are the very same one, neither renewed since: both
/// tokens, as a renewal may give a new one of either alone.
pub(crate) fn same_tokens(a: &RemoteMcpTokens, b: &RemoteMcpTokens) -> bool {
    (&a.access_token, &a.refresh_token) == (&b.access_token, &b.refresh_token)
}

/// Whether none is kept under `key`, for certain: never where the key store,
/// or what it keeps there, does not read. Asked in the turn of the profile's
/// level, where a lowering that may be refused has none out for a moment.
pub(crate) fn none_kept(keys: &crate::keys::Keys, key: &str) -> bool {
    matches!(keys.try_secret(key), Ok(None))
}

/// The turn of the level of the profile whose sign-in is kept under `key`.
async fn its_level(way: &WayIn, key: &str) -> tokio::sync::OwnedMutexGuard<()> {
    let turn = way.remote_mcp_oauth.level_turn(key).lock_owned();
    #[cfg(test)]
    let turn = {
        use crate::remote_mcp_oauth::tests::{in_line, meanwhile, Seam, OWNER};
        in_line(turn, async { meanwhile(way, &OWNER.parse().unwrap(), Seam::InLine).await })
    };
    turn.await
}

/// Whether a sign-in is kept under `key`, asked in a turn of its profile's
/// level (under its `turn`): never between a lowering's letting it go and
/// either keeping it again, refused, or noting what its machines owe
/// ([`crate::remote_mcp_oauth::narrow`]). The turn is over as this answers:
/// no vendor or machine is ever waited on in it.
async fn still_kept(way: &WayIn, key: &str) -> bool {
    let _level = its_level(way, key).await;
    way.keys.secret_set_at(key).is_some()
}

/// The sign-in kept under `key`, and its version, read in a turn of its
/// profile's level ([`still_kept`]): what it is read as is what that turn
/// has, never what the next lowering leaves. The turn is over as this answers.
async fn load_in_turn(way: &WayIn, store: &RemoteMcpTokenStore, key: &str) -> Option<(RemoteMcpTokens, u64)> {
    let _level = its_level(way, key).await;
    #[cfg(test)]
    crate::remote_mcp_oauth::tests::meanwhile(way, &crate::remote_mcp_oauth::tests::OWNER.parse().unwrap(), crate::remote_mcp_oauth::tests::Seam::Again).await;
    store.load(key)
}

/// A sign-in no longer wanted once it was kept ([`still_wanted`]): let go
/// (`mine`, that very one), and taken back from the machine (`to`: where, and
/// whether it was handed over there, [`owe_handed`]). `why`, to be said.
async fn undo(way: &WayIn, flow: &CliFlow, store: &RemoteMcpTokenStore, key: &str, mine: &RemoteMcpTokens, to: (&Handing, bool), why: &'static str) -> Ended {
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
    let owed = owe_handed(way, to.0, to.1);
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
/// logged, never in an error. `profile`: the one it is for, by its id.
async fn deliver(way: &WayIn, spot: &Spot, profile: &str, payload: &BTreeMap<String, String>) -> Result<(), String> {
    let files = way.files().ok_or("the hub is still starting: retry")?;
    let op = IntegrationOp::ProfileSecretSet { integration_id: spot.integration.clone(), profile: spot.slug.clone(), secrets: SecretMap(payload.clone()), forge_hosts: Vec::new() };
    let profile: IntegrationProfileId = profile.parse().map_err(|_| "the sign-in names no profile")?;
    match files.integration_for_profile(&spot.node, Some(&profile), op, DELIVER_WITHIN).await {
        Ok(IntegrationResult::SecretsSaved { .. }) => Ok(()),
        Ok(IntegrationResult::Refused { reason }) => Err(format!("the machine did not keep the sign-in: {reason}")),
        Ok(_) => Err("the machine answered something else".into()),
        Err(why) => Err(format!("the machine could not be given the sign-in: {why}")),
    }
}

/// Refused, as [`deliver`] would be, where the profile a sign-in is for is no
/// longer there: removed, renamed or moved ([`super::profile_still_on`]).
async fn still_on(way: &WayIn, to: &Handing) -> Result<(), String> {
    let profile: IntegrationProfileId = to.profile.parse().map_err(|_| "the sign-in names no profile")?;
    let key = (to.spot.node.clone(), to.spot.integration.clone(), to.spot.slug.clone());
    match way.record.read(move |store| super::profile_still_on(store, &key, &super::Planned::Profile(profile), super::Errand::Setup)).await {
        Ok(true) => Ok(()),
        Ok(false) => Err("the machine could not be given the sign-in: that profile was removed, or moved to another machine".into()),
        Err(err) => Err(format!("the machine could not be given the sign-in: whether that profile was removed could not be read: {err}")),
    }
}

/// [`deliver`], noted first ([`handed`]), every variable of it: what a
/// machine may hold is always known, and never handed over where it could not
/// be noted. Once kept, nothing is owed any more in a variable it was handed
/// ([`settled`]).
///
/// Nothing is noted for a profile no longer there ([`still_on`]): its slug may
/// be another's by now, whose place it would be noted over.
async fn hand_over(way: &WayIn, key: &str, to: &Handing, payload: &BTreeMap<String, String>) -> Result<(), String> {
    let flows = &way.remote_mcp_oauth.cli;
    let lock = flows.ledger.at(&to.spot);
    let _one = lock.lock().await;
    still_on(way, to).await?;
    flows.ledger.change(&way.keys, way.clock.now(), |all| to.entries().iter().for_each(|one| handed::note(all, one)))?;
    deliver(way, &to.spot, &to.profile, payload).await?;
    let kept = flows.ledger.change(&way.keys, way.clock.now(), |all| settled(all, &to.spot, payload));
    if let Err(err) = kept {
        eprintln!("pill-hub: a sign-in handed over could not be noted: {err}");
    }
    flows.mark_delivered(key, &to.spot.node, &to.spot.slug, &marked(payload));
    Ok(())
}

/// What a machine owed at `spot` in the variables of a `payload` it keeps
/// now, written over: owed no more. Unless the sign-in it was handed was let
/// go meanwhile (a lowered level, [`owed_back`]): it is what is owed then,
/// and stays so until it is taken back.
fn settled(all: &mut [Handed], spot: &Spot, payload: &BTreeMap<String, String>) {
    all.iter_mut().filter(|kept| kept.current && kept.place.spot() == *spot && payload.contains_key(&kept.place.env)).for_each(|kept| kept.owed = false);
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
///
/// It names no profile, unlike [`deliver`]: a moved one's is still owed on the
/// machine it left, and refused by its id it never would be paid. Another
/// profile's under the same slug is not taken with it: a removed one's debt
/// ends with its wipe, before that other's first order ([`wiped`]), and only
/// what the list still says is owed is asked for, under the spot's own lock
/// ([`pay_back`]).
async fn take_back(way: &WayIn, spot: &Spot, envs: &[String]) -> Gave {
    let Some(files) = way.files() else { return Gave::Away };
    let op = IntegrationOp::ProfileSecretClear { integration_id: spot.integration.clone(), profile: spot.slug.clone(), keys: envs.to_vec() };
    match files.integration_for_profile(&spot.node, None, op, DELIVER_WITHIN).await {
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
/// of `also` that is not another profile's own by now ([`handed::owe`]), owed
/// back ([`handed`]): to be asked for ([`pay_owed`]), and asked for again
/// until each machine says it is gone. Where that cannot be noted, all of
/// `also` alone, and why.
fn owe(way: &WayIn, integration: &str, profile: &str, also: &[Place]) -> Owed {
    owe_where(way, integration, profile, also, |_, _| true)
}

/// [`owe`], for a sign-in let go as `to` was handed it ([`hand_over`], which
/// worked where `handed`). Noted before it was, a place is on the list until
/// the machine gives it back: one no longer there was asked for already, by
/// what let the sign-in go ([`give_back`]), and is never owed again.
fn owe_handed(way: &WayIn, to: &Handing, handed: bool) -> Owed {
    owe_where(way, &to.spot.integration, &to.profile, &to.places(), |all, place| !handed || all.iter().any(|kept| kept.place == *place))
}

/// [`owe`], each of `also` only where `still` says so of the list as it is.
fn owe_where(way: &WayIn, integration: &str, profile: &str, also: &[Place], still: impl Fn(&[Handed], &Place) -> bool) -> Owed {
    let flows = &way.remote_mcp_oauth.cli;
    flows.forget_marks(&crate::remote_mcp::token_key(integration, Some(profile)));
    let owing = |all: &mut Vec<Handed>| {
        let also: Vec<Place> = also.iter().filter(|place| still(all, place)).cloned().collect();
        handed::owe(all, integration, profile, &also)
    };
    match flows.ledger.change(&way.keys, way.clock.now(), owing) {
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
    // What a removed profile left there is wiped whole first, its debts with it
    // ([`wiped`]): asked for after that, they would be taken from whoever has
    // its slug by now.
    if let Some(files) = way.files() {
        let at = (spot.node.clone(), spot.integration.clone(), spot.slug.clone());
        match crate::reads::built_on_heap(|| files.ensure_profile_clean(&at)).await {
            Ok(false) => {}
            Ok(true) => {
                flows.forget_at(spot);
                return Gave::Back;
            }
            Err(why) if why.is_transport() => return Gave::Away,
            Err(why) => return Gave::Refused(why.into_message()),
        }
    }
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

/// A machine wiped all it kept under a slug `gone` had there: whatever it was
/// handed for them went with it, let go of yet or not, and whatever it owed.
/// Not what is to be handed over there now, which is another's.
pub(crate) fn wiped(way: &WayIn, (node, integration, slug): &crate::files::ProfileOnNode, gone: &[String]) {
    let spot = Spot { integration: integration.clone(), slug: slug.clone(), node: node.clone() };
    // Handed anything there, it has it no more: whoever is next is handed it
    // anew, one given that slug again too.
    way.remote_mcp_oauth.cli.forget_at(&spot);
    let paid = way.remote_mcp_oauth.cli.ledger.change(&way.keys, way.clock.now(), |all| {
        all.retain(|kept| kept.place.spot() != spot || !gone.contains(&kept.profile));
        let owed: Vec<Place> = all.iter().filter(|kept| kept.owed && kept.place.spot() == spot).map(|kept| kept.place.clone()).collect();
        owed.iter().for_each(|place| handed::paid(all, place));
    });
    if let Err(err) = paid {
        eprintln!("pill-hub: that a wiped machine owes no sign-in any more could not be noted: {err}");
    }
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
/// ([`oauth_broker::spawn_revokes_past`]). None where nothing was kept, or it went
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

/// A profile as it is now, and the machine that keeps it. An error where it or
/// its connection does not read, and never for another integration's: a move
/// made past one ([`may_move`]) is settled past it too ([`settle_moves`]).
async fn hosted(way: &WayIn, profile: &str) -> Result<Option<(IntegrationProfileRow, Option<NodeId>)>, String> {
    let wanted = profile.to_owned();
    way.record
        .read(move |store| {
            let Some(row) = store.find::<IntegrationProfileRow>(&wanted)? else { return Ok(None) };
            let connection = store.integration_connection_of(&row.integration_id)?;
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
    revoke_or_leave_in_turn(way, &row.id, moved.gone.into_iter().collect()).await;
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
    let found = match store.load(&key) {
        // Out for a moment, it may be, by a lowering: read again in its turn.
        None => load_in_turn(way, &store, &key).await,
        found => found,
    };
    let Some((kept, version)) = found else {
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
        // Never while a move copies the hub, nor once it has moved: a refresh
        // token may be good once, and the copy holds this one.
        way.keys.stays()?;
        // What it was signed in with, never the profile's level now: a
        // renewal asks for no more than was approved.
        let scope = named_again.as_deref().map(|joiner| kept.signed_in_scopes.join(joiner));
        let renewed = match broker {
            Some((broker, env)) => oauth_broker::renew(way, broker, env, &kept).await.map_err(|why| hide(&why, &kept.secrets())),
            None => refresh(&way.remote_mcp_oauth.transport(&way.trusted)?, &kept, scope.as_deref()).await,
        };
        // Only the provider's own answer counts toward waiting longer: a
        // machine away below never holds the next renewal back.
        let brokered = oauth.broker_url.is_some();
        let failed = renewed.as_ref().err().map(|why| if scope_refused(why, brokered) { Failed::Scopes } else { Failed::Otherwise });
        flows.refreshed(&key, failed, Instant::now());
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
                let mut stands = match way.keys.write(|_| store.save_if(&key, &kept, version, now)).await {
                    Ok(saved) => saved.is_some(),
                    Err(err) => {
                        eprintln!("pill-hub: profile {}'s renewed sign-in could not be kept over the one it renewed: {err}; trying once more", row.id);
                        false
                    }
                };
                if !stands {
                    // Once whatever changes its level is done: the very one
                    // renewed, let go and kept again by a lowering that was
                    // refused, is spent now, and this takes its place. The
                    // same where the key store failed.
                    let level_turn = way.remote_mcp_oauth.level_turn(&key);
                    let _level = level_turn.lock().await;
                    // Read once, and all told from that: a key store that fails
                    // one read and not the next never has the one spent taken
                    // for a newer one.
                    let mut found = store.load(&key);
                    let again = match found.as_ref().filter(|(found, _)| same_tokens(found, &spent)).map(|(_, version)| *version) {
                        Some(version) => Some(way.keys.write(|_| store.save_if(&key, &kept, version, now)).await),
                        None => None,
                    };
                    // Changed between the two all the same: what it is now.
                    if matches!(again, Some(Ok(None))) {
                        found = store.load(&key);
                    }
                    match again {
                        Some(Ok(Some(_))) => stands = true,
                        // As a hosted server's ([`crate::mcp_proxy`]): the one
                        // kept is spent, and this one good while it lasts.
                        Some(Err(err)) => eprintln!("pill-hub: profile {}'s renewed sign-in could not be kept: {err}; used for this call alone, its next renewal may need the owner to sign in again", row.id),
                        // A program's sign-in kept meanwhile is the one handed
                        // over (this very one, where it was kept after all); a
                        // hosted MCP server's kept meanwhile is refused as
                        // above (never handed over, never let go), and one let
                        // go meanwhile (a lowered level, a removal) never is.
                        Some(Ok(None)) | None => match found {
                            Some((newer, _)) => {
                                stands = same_tokens(&newer, &kept);
                                kept = program_only(newer)?;
                            }
                            None if none_kept(&way.keys, &key) => {
                                // Renewed as it was let go: what was let go is
                                // the token before this one.
                                revoke_or_leave_in_turn(way, &row.id, vec![kept]).await;
                                return Err(signed_out_meanwhile(entry));
                            }
                            // It may be kept still: revoked, this one could
                            // end it.
                            None => return Err(format!("{}'s sign-in could not be read as it was renewed: retry", entry.name())),
                        },
                    }
                }
                // Before its machine is handed it: one away says nothing of
                // the sign-in.
                if stands {
                    #[cfg(test)]
                    crate::remote_mcp_oauth::tests::meanwhile(way, &crate::remote_mcp_oauth::tests::OWNER.parse().unwrap(), crate::remote_mcp_oauth::tests::Seam::Renewed).await;
                    renewed_again(way, entry, row, (&store, &key, &kept)).await;
                }
            }
            Err(why) if signed_out_by(&why, brokered) => return Err(sign_out(way, entry, row, (&store, &key, version), &to, &why).await),
            Err(why) if scope_refused(&why, brokered) => return Err(needs_sign_in(way, entry, row, (&store, &key, version), &why).await),
            Err(why) => return Err(why),
        }
    }
    // Never to a machine that would not keep it where its program reads it.
    if token_format.home_file().is_some() {
        way.files().map_or(Ok(()), |files| files.keeps_home_secret_files(node))?;
    }
    let payload = handed_over(&token_env, token_format, &kept)?;
    if !flows.was_delivered(&key, node, &row.slug, &marked(&payload)) {
        // Never a token whose sign-in was let go meanwhile: a lowered level
        // waits for no hand-over, so one under way as it goes is taken back
        // below.
        if !still_kept(way, &key).await {
            return Err(signed_out_meanwhile(entry));
        }
        let replaced = flows.was_handed_any(&key, node);
        let handed = hand_over(way, &key, &to, &payload).await;
        // Let go while the machine was handed it (a profile removed, its level
        // lowered): taken back again at once, unless it was already.
        if !still_kept(way, &key).await {
            pay_owed(way, &owe_handed(way, &to, handed.is_ok())).await;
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
/// kept or let go meanwhile is never spoken for, looked at and told in one
/// turn of the profile's level. Told once, not again at each try, and never
/// one expired already: another reason it was given (a check that failed)
/// stays, so that a renewal never finds it good over that. One broken another
/// way ([`SCOPES_REFUSED_REASON`]) is told so in words of its own, and waits
/// for a check to pass. A check kept since it was looked at stays too
/// ([`mark`]): the next refusal looks again.
async fn needs_sign_in(way: &WayIn, entry: &Entry, row: &IntegrationProfileRow, kept: (&RemoteMcpTokenStore, &str, u64), why: &str) -> String {
    let (store, key, version) = kept;
    let level_turn = way.remote_mcp_oauth.level_turn(key);
    let _level = level_turn.lock().await;
    if store.load(key).is_none_or(|(_, now)| now != version) {
        return format!("{} could not renew the earlier sign-in ({why}), and it was changed meanwhile: retry", entry.name());
    }
    // As it is now: a check may have failed while the provider was asked.
    let now = hosted(way, row.id.as_str()).await.ok().flatten().map(|(now, _)| now);
    let row = now.as_ref().unwrap_or(row);
    if row.auth_state != ProfileAuthState::Expired {
        let reason = match row.auth_state {
            ProfileAuthState::MissingBinary | ProfileAuthState::PermissionRevoked => SCOPES_REFUSED_REASON,
            _ => SIGNED_OUT_REASON,
        };
        if let Err(err) = mark(way, "oauth-pkce-scope-refused", row, ProfileAuthState::Expired, Some(reason)).await {
            eprintln!("pill-hub: profile {}'s refused renewal could not be kept: {err}", row.id);
        }
    }
    format!("{} could not renew its sign-in ({why}): the access it was given is no longer allowed. Allow its scopes again in the provider's app settings, then sign in again in Settings, Integrations", entry.name())
}

/// Marks a profile as its renewal found it, `row` being how it was just read:
/// skipped where it was checked since. A check takes no turn of the profile's
/// level, so one may be kept between that read and this write, and says more
/// of the profile than a renewal does.
async fn mark(way: &WayIn, what: &str, row: &IntegrationProfileRow, state: ProfileAuthState, reason: Option<&str>) -> Result<Applied, Rejected> {
    #[cfg(test)]
    crate::remote_mcp_oauth::tests::meanwhile(way, &crate::remote_mcp_oauth::tests::OWNER.parse().unwrap(), crate::remote_mcp_oauth::tests::Seam::Marking).await;
    let found = pill_proto::IntegrationProfileChecked { last_tested: Some(row.last_tested_at.unwrap_or(0)), ..pill_proto::IntegrationProfileChecked::found(row.id.clone(), state, reason.map(str::to_owned)) };
    way.record.hub(way.command_id(what, row.id.as_str()), Command::HubIntegrationProfileChecked(found)).await
}

/// Finds a profile told its sign-in ended ([`needs_sign_in`]) good again once
/// that sign-in renewed (held under its `turn`): an expired profile is
/// refused before a call could renew it, so it would else wait for its next
/// passing check. One expired for any other reason is left so, and so is one
/// no check ever found good whose way in has a test ([`signed_in_on_token`]).
///
/// Only while the renewed sign-in (`kept`: the store, its key and the tokens)
/// is the one kept, looked at and marked in one turn of the profile's level:
/// one let go meanwhile (a lowered level) is never said to be good, nor one a
/// check was kept of since ([`mark`]).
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
        let Ok(Some((now, _))) = hosted(way, row.id.as_str()).await else { return };
        if !ended(&now) || version_of(store, key, tokens).is_none() {
            return;
        }
        match mark(way, "oauth-pkce-renewed-again", &now, ProfileAuthState::Ok, None).await {
            Ok(applied) if matches!(applied.output, Output::Skipped { .. }) => return,
            Ok(_) => {}
            Err(err) => return eprintln!("pill-hub: profile {}'s renewed sign-in could not be marked: {err}", row.id),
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
/// hand-over under way is, by its machine alone ([`pay_back`]): what it handed
/// over is owed still ([`settled`]), and asked for here. It finds the sign-in
/// gone and asks for it as well ([`keep`], [`ensure_fresh`]), in case this
/// never does: whichever comes second finds it given back ([`owe_handed`]),
/// and asks nothing.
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
    revoke_or_leave_in_turn(way, &row.id, gone.into_iter().collect()).await;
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
///
/// One still there, or kept again, once its profile is gone is let go too, and
/// revoked as its removal has it: `late` ([`oauth_broker::spawn_revokes`]) where
/// a start of the hub looks for what that left, as the member asks for it
/// otherwise.
pub(crate) fn let_go_soon(way: &WayIn, key: &str, late: bool) {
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
            // Kept again by what was under way: let go with its profile.
            if matches!(hosted(&way, profile.as_str()).await, Ok(None)) {
                let past = removed_profiles_past(&way).await;
                match take_out(&way, &key).await {
                    Ok(gone) => oauth_broker::spawn_revokes(&way, gone.into_iter().collect(), past, late),
                    Err(err) => eprintln!("pill-hub: a removed profile's sign-in ({key}) could not be let go: {err}"),
                }
            }
            // Nor is one a lowering that may be refused has out for a moment
            // owed.
            if still_kept(&way, &key).await {
                return;
            }
            owe(&way, &integration, profile.as_str(), &[])
        };
        pay_owed(&way, &owed).await;
    });
}

// ------------------------------------------------------------------ moves

/// What an update may move a hub-signed profile's credentials by: a
/// profile's own machine, slug or way in, its connection's machine under
/// the profiles that follow it, or the machine of the Git account it is on.
pub(crate) enum Moving {
    Profile(IntegrationProfileId),
    Connection(IntegrationConnectionId),
    GitAccount(pill_proto::GitAccountId),
}

/// What `command` may move, if anything.
pub(crate) fn moving(command: &Command) -> Option<Moving> {
    match command {
        Command::IntegrationProfileUpdate(update) => {
            let cleared = update.clear.iter().any(|field| matches!(field, IntegrationProfileField::Node | IntegrationProfileField::Provider));
            (update.node.is_some() || update.slug.is_some() || update.provider.is_some() || cleared).then(|| Moving::Profile(update.profile.clone()))
        }
        Command::IntegrationUpdate(update) => (update.default_node.is_some() || update.clear.contains(&IntegrationConnectionField::DefaultNode)).then(|| Moving::Connection(update.connection.clone())),
        Command::GitAccountUpdate(update) => update.sign_in.is_some().then(|| Moving::GitAccount(update.git_account.clone())),
        _ => None,
    }
}

/// What `command` leaves once it moves what it may: the hub-signed profiles to
/// settle ([`may_move`]), and what is to be wiped ([`super::renaming`]).
pub(crate) type Leaving = (Vec<(IntegrationProfileId, bool)>, super::Renaming);

/// What `command` leaves, read and noted before the record is told of it.
/// Nothing for one that moves nothing ([`moving`]).
pub(crate) async fn leaving(way: &WayIn, command: &Command) -> Result<Leaving, Rejected> {
    let Some(moves) = moving(command) else { return Ok(Leaving::default()) };
    let renaming = super::renaming(way, command).await?;
    Ok((may_move(way, moves).await?, renaming))
}

/// The hub-signed profiles `moving` may move whose machines hold something
/// of their sign-in, each noted where it is now ([`handed`]) before it
/// moves: one signed in before the hub kept that list is taken back all the
/// same. With each, whether it is on a machine of its own now. An error where
/// the record does not read, or where one could not be noted: never none, nor
/// one moved unnoted, which would leave its sign-in on the machine it left with
/// nothing to take it back ([`settle_moved`] goes by the list alone). Another
/// integration's profile or connection that does not read is no such error.
pub(crate) async fn may_move(way: &WayIn, moving: Moving) -> Result<Vec<(IntegrationProfileId, bool)>, Rejected> {
    let found = way
        .record
        .read(move |store| {
            let (connection, profiles): (Option<IntegrationConnectionRow>, Vec<IntegrationProfileRow>) = match &moving {
                Moving::Profile(profile) => match store.find::<IntegrationProfileRow>(profile.as_str())? {
                    Some(row) => (store.integration_connection_of(&row.integration_id)?, vec![row]),
                    None => (None, Vec::new()),
                },
                Moving::Connection(id) => match store.find::<IntegrationConnectionRow>(id.as_str())? {
                    Some(connection) => {
                        let following = store.integration_profiles_of(&connection.integration_id)?.into_iter().filter(|p| p.node_id.is_none()).collect();
                        (Some(connection), following)
                    }
                    None => (None, Vec::new()),
                },
                Moving::GitAccount(account) => match super::on_git_account(store, account)? {
                    Some((row, connection)) => (connection, vec![row]),
                    None => (None, Vec::new()),
                },
            };
            Ok(profiles
                .into_iter()
                .map(|row| {
                    let at = super::pair_node(connection.as_ref(), Some(&row));
                    (row, at)
                })
                .collect::<Vec<_>>())
        })
        .await
        .map_err(|err| Rejected::Failed { error: err.to_string() })?;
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
            noted.map_err(|err| Rejected::Failed { error: format!("where the profile is signed in could not be noted, so it was not changed: {err}") })?;
        }
        moves.push((row.id, pinned));
    }
    Ok(moves)
}

/// An update that may move `profiles` ([`may_move`]), that changes the values
/// of `fields_moved`, or that leaves `renaming` under an old slug
/// ([`super::renaming`]), applied, then settled ([`settle_changed`]).
///
/// In a task of its own: it runs to its end though its caller goes meanwhile
/// (its line closed), so an update made is always settled.
pub(crate) async fn apply_move(way: &WayIn, envelope: Envelope, fields_moved: Option<IntegrationProfileId>, profiles: Vec<(IntegrationProfileId, bool)>, renaming: super::Renaming) -> Result<Applied, Rejected> {
    let Some(way) = way.me.get().and_then(Weak::upgrade) else { return Err(Rejected::Failed { error: "the hub is starting or stopping: try again in a moment".into() }) };
    let moved = tokio::spawn(crate::reads::built_on_heap(|| async move {
        let applied = way.apply_now(envelope).await?;
        #[cfg(test)]
        crate::remote_mcp_oauth::tests::made(&way).await;
        settle_changed(&way, &applied, fields_moved, profiles, renaming).await;
        Ok(applied)
    }));
    moved.await.unwrap_or_else(|err| Err(Rejected::Failed { error: format!("the change was cut short: {err}") }))
}

/// A Git account's change with a token pasted in it: kept, applied, and what its
/// profile left settled ([`WayIn::keep_pasted`]), in a task of its own as
/// [`apply_move`]'s is.
pub(crate) async fn keep_and_move(way: &WayIn, envelope: Envelope) -> Result<Applied, Rejected> {
    let Some(way) = way.me.get().and_then(Weak::upgrade) else { return Err(Rejected::Failed { error: "the hub is starting or stopping: try again in a moment".into() }) };
    let kept = tokio::spawn(crate::reads::built_on_heap(|| async move { way.keep_pasted(envelope).await }));
    kept.await.unwrap_or_else(|err| Err(Rejected::Failed { error: format!("the change was cut short: {err}") }))
}

/// What an update `applied` left: the profile whose values it changed
/// (`fields_moved`) said to be signed out where they name another hosted
/// server ([`crate::remote_mcp_oauth::signed_out_by_move`]), each of `profiles`
/// settled where it is now ([`settle_moves`]), and what is under an old slug
/// wiped. That is known to be wiped still before anything is asked back from
/// under it, so a machine is asked to wipe it, whole, and for nothing after.
///
/// In no turn of a profile's level: settling takes a sign-in's own `turn`,
/// which comes before it.
pub(crate) async fn settle_changed(way: &WayIn, applied: &Applied, fields_moved: Option<IntegrationProfileId>, profiles: Vec<(IntegrationProfileId, bool)>, renaming: super::Renaming) {
    if let Some(profile) = fields_moved.filter(|_| matches!(applied.output, Output::Done)) {
        crate::remote_mcp_oauth::signed_out_by_move(way, profile).await;
    }
    let renamed = super::renamed(way, applied, renaming).await;
    settle_moves(way, applied, profiles).await;
    super::spawn_renamed_wipes(way, renamed);
}

/// Each of `profiles` ([`may_move`]) settled where the update `applied` left
/// it ([`settle_moved`]): one that was on no machine of its own never left
/// one. A machine left is asked for what it holds in a task of its own.
/// Nothing for an update that was not made, nor for one told again: it was
/// settled as it was made, and the profile may have been signed in since.
pub(crate) async fn settle_moves(way: &WayIn, applied: &Applied, profiles: Vec<(IntegrationProfileId, bool)>) {
    if applied.replayed || !matches!(applied.output, Output::Done) {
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
                revoke_or_leave_in_turn(way, &profile, moved.gone.into_iter().collect()).await;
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
    /// ([`oauth_broker::spawn_revokes_past`]).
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
///
/// Whether it is kept is asked only of a profile still there, in a turn of its
/// level ([`still_kept`]), over before any machine is: one a lowering has out
/// for a moment, and keeps again as it is refused, is never taken back. None
/// can be handed over since, under the `turn` held here.
///
/// A removed profile's sign-in found here was left by whatever removed it, a
/// while ago: revoked as a start of the hub revokes one, never where that could
/// end another ([`oauth_broker::spawn_revokes`], `late`). Its removal told its
/// vendor there and then of any it could read, let go of or not.
async fn settle_gone(way: &WayIn, kept: &Handed) {
    let Ok(profile) = kept.profile.parse::<IntegrationProfileId>() else { return };
    let key = crate::remote_mcp::token_key(&kept.place.integration, Some(&kept.profile));
    let turn = way.remote_mcp_oauth.cli.turn(&key);
    let _held = turn.lock().await;
    match hosted(way, &kept.profile).await {
        Ok(None) => {
            let past = removed_profiles_past(way).await;
            match take_out(way, &key).await {
                Ok(gone) => oauth_broker::spawn_revokes(way, gone.into_iter().collect(), past, true),
                Err(err) => eprintln!("pill-hub: a removed profile's sign-in ({key}) could not be let go: {err}"),
            }
            owe(way, &kept.place.integration, &kept.profile, &[]);
            end_bridged(way, &kept.place.integration, &profile);
        }
        Ok(Some((row, at))) => {
            if !still_kept(way, &key).await {
                owe(way, &kept.place.integration, &kept.profile, &[]);
                end_bridged(way, &kept.place.integration, &profile);
                return;
            }
            let Some(entry) = way.custom_plugins.for_owner().get(&row.integration_id).cloned() else { return };
            match settle_moved(way, &entry, &row, at.as_ref(), false).await {
                Ok(moved) => revoke_or_leave_in_turn(way, &profile, moved.gone.into_iter().collect()).await,
                Err(err) => eprintln!("pill-hub: profile {profile}'s sign-in could not be let go: {err}"),
            }
        }
        Err(_) => {}
    }
}

/// Every profile the hub signs in itself and keeps a sign-in for, renewed
/// and handed over as [`ensure_fresh`] does, all at once (a machine away
/// never holds up another's): once. A sign-in whose renewal the provider
/// failed waits longer each time ([`BACKOFF_MOST`], or
/// [`SCOPE_BACKOFF_MOST`] for its scopes alone); one renewed whose
/// machine was away is handed over again on the next tick; one signed out
/// is not tried again. What a machine still owes of a sign-in let go is
/// asked for again ([`handed`]). Nothing on a copy of the hub a move left:
/// the sign-ins, and the machines that hold them, are the hub's it moved to.
#[doc(hidden)]
pub async fn refresh_all(way: &WayIn) {
    let Ok(rows) = way.record.read(|store| store.all::<IntegrationProfileRow>()).await else { return };
    if way.record.is_demoted() {
        return;
    }
    let catalog = way.custom_plugins.for_owner();
    let flows = &way.remote_mcp_oauth.cli;
    let ledger = || {
        flows.ledger.read(&way.keys).unwrap_or_else(|err| {
            eprintln!("pill-hub: {err}");
            Vec::new()
        })
    };
    let store = RemoteMcpTokenStore::new(way.keys.clone());
    // Those that may be gone: looked at here in no turn, so [`settle_gone`]
    // tells for certain.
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
    // Demoted meanwhile: no machine is asked for anything from here on.
    if way.record.is_demoted() {
        return;
    }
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
/// `messages.new`) always hold a live token. None where it is turned off.
pub fn spawn_refresher(way: &Arc<WayIn>) -> Option<tokio::task::JoinHandle<()>> {
    // A test that drives the refresher itself ([`refresh_all`]) turns it off.
    if std::env::var_os("PILL_HUB_NO_OAUTH_REFRESHER").is_some() {
        return None;
    }
    let weak = Arc::downgrade(way);
    Some(tokio::spawn(async move {
        let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + Duration::from_secs(30), REFRESH_EVERY);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            let Some(way) = weak.upgrade() else { break };
            refresh_all(&way).await;
        }
    }))
}

#[cfg(test)]
pub(crate) mod tests {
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

    /// A flow `thread` started, kept in `flows` as `id`.
    pub(crate) fn add_for(flows: &CliFlows, id: &str, thread: &ThreadId) -> Result<(), Rejected> {
        let member: MemberId = "mem_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
        flows.add(id, CliFlow { thread: Some(thread.clone()), state: format!("state of {id}"), ..flow(&member) })
    }

    fn flow(member: &MemberId) -> CliFlow {
        CliFlow {
            member: member.clone(),
            thread: None,
            integration_id: "emails".into(),
            profile_id: "ipr_1".into(),
            slug: "work".into(),
            provider: None,
            node: "nod_01ARZ3NDEKTSV4RRFFQ69G5F02".parse().unwrap(),
            pinned: true,
            tier: CapabilityTier::Standard,
            started_tier: CapabilityTier::Standard,
            stood: None,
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
        // `whoop-ai-mcp`'s: the access token and when it runs out, and a
        // refresh token that renews nothing, never the hub's or the secret.
        let whoop = RemoteMcpTokens { expires_at_ms: Some(1_800_000_000_000), ..kept.clone() };
        let text = delivered_payload(OauthTokenFormat::WhoopTokensFile, &whoop).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), json!({ "access_token": "ya29.a0-0123456789", "refresh_token": "renewed-by-pill", "expires_at": 1_800_000_000_000_i64 }));
        assert!(!text.contains("r3fresh") && !text.contains("GOCSPX"));
        assert!(delivered_payload(OauthTokenFormat::WhoopTokensFile, &kept).unwrap_err().contains("runs out"));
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

        // One cut short says what it leaves: whose and how many, no token.
        let cut_short = flows.finishing("f0", "p1");
        assert_eq!(flows.finishes().get("f0").and_then(left_unseen), None, "nothing left to it");
        assert!(flows.leave_to_finish("p1", vec![one("at-hidden").remove(0), one("at-hidden-2").remove(0)]).is_empty());
        let said = flows.finishes().get("f0").and_then(left_unseen).unwrap();
        assert!(said.contains("profile p1") && said.contains("with 2 let go") && !said.contains("at-hidden"), "{said}");
        drop(cut_short);
        assert!(flows.finishes().is_empty());
    }

    /// Two sign-ins let go are one to revoke where the same token is sent for
    /// both, to the same place: a brokered one's refresh token, whatever its
    /// access token. Any other is one only where it is the very same.
    #[test]
    fn a_brokered_sign_in_is_told_by_the_token_it_is_revoked_with() {
        let of = |access: &str, refresh: Option<&str>, at: Option<(Option<&str>, &str, Option<&str>)>| -> RemoteMcpTokens {
            let tokens: RemoteMcpTokens = serde_json::from_value(json!({ "access_token": access })).unwrap();
            let confidential = at.map(|(broker, env, revoke)| Confidential { broker: broker.map(str::to_owned), env: env.into(), revoke_url: revoke.map(str::to_owned), ..Confidential::default() });
            RemoteMcpTokens { refresh_token: refresh.map(str::to_owned), confidential, ..tokens }
        };
        let live = Some((Some("https://broker.example.com"), "production", None));
        let one = of("at-1", Some("rt-1"), live);
        for (name, other, same) in [
            ("renewed, its refresh token kept", of("at-2", Some("rt-1"), live), true),
            ("rotated", of("at-2", Some("rt-2"), live), false),
            ("rotated alone", of("at-1", Some("rt-2"), live), false),
            ("another environment", of("at-2", Some("rt-1"), Some((Some("https://broker.example.com"), "sandbox", None))), false),
            ("another broker", of("at-2", Some("rt-1"), Some((Some("https://other.example.com"), "production", None))), false),
            ("a client held here", of("at-2", Some("rt-1"), Some((None, "production", Some("https://idp.example.com/revoke")))), false),
            ("no broker's", of("at-2", Some("rt-1"), None), false),
        ] {
            assert_eq!((revoked_as_one(&one, &other), revoked_as_one(&other, &one)), (same, same), "{name}");
        }
        // With no broker, its vendor is asked as its own client.
        let held = |client: &str| RemoteMcpTokens { client_id: client.into(), ..of("at-1", Some("rt-1"), Some((None, "production", Some("https://idp.example.com/revoke")))) };
        assert!(revoked_as_one(&held("one"), &held("one")) && !revoked_as_one(&held("one"), &held("other")), "by its own client");
        assert!(revoked_as_one(&of("at-1", None, live), &of("at-1", None, live)) && !revoked_as_one(&of("at-1", None, live), &of("at-2", None, live)), "by its access token, with no other");
        assert!(revoked_as_one(&of("at-1", Some("rt-1"), None), &of("at-1", Some("rt-1"), None)));
        assert!(!revoked_as_one(&of("at-1", Some("rt-1"), None), &of("at-2", Some("rt-1"), None)), "both tokens, where both are sent");
    }

    #[test]
    fn a_failed_refresh_waits_longer_each_time_and_a_good_one_clears_it() {
        let flows = CliFlows::default();
        let now = Instant::now();
        assert!(!flows.backing_off("k", now));
        flows.refreshed("k", Some(Failed::Otherwise), now);
        assert!(flows.backing_off("k", now + REFRESH_EVERY) && !flows.backing_off("k", now + REFRESH_EVERY * 2 + Duration::from_secs(1)));
        flows.refreshed("k", Some(Failed::Otherwise), now);
        assert!(flows.backing_off("k", now + REFRESH_EVERY * 3) && !flows.backing_off("k", now + REFRESH_EVERY * 4 + Duration::from_secs(1)));
        for _ in 0..20 {
            flows.refreshed("k", Some(Failed::Otherwise), now);
        }
        assert!(flows.backing_off("k", now + BACKOFF_MOST - Duration::from_secs(1)) && !flows.backing_off("k", now + BACKOFF_MOST + Duration::from_secs(1)), "never past an hour");
        for _ in 0..20 {
            flows.refreshed("k", Some(Failed::Scopes), now);
        }
        assert!(flows.backing_off("k", now + SCOPE_BACKOFF_MOST - Duration::from_secs(1)) && !flows.backing_off("k", now + SCOPE_BACKOFF_MOST + Duration::from_secs(1)), "sooner for its scopes alone");
        // Failed another way than the last: counted from the first again, both
        // ways round.
        for failed in [Failed::Otherwise, Failed::Scopes] {
            flows.refreshed("k", Some(failed), now);
            assert!(flows.backing_off("k", now + REFRESH_EVERY) && !flows.backing_off("k", now + REFRESH_EVERY * 2 + Duration::from_secs(1)), "{failed:?}, the first of its own");
        }
        flows.refreshed("k", None, now);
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
        const APP: Option<&str> = Some("https://app.pill.link");
        let page = || (CallbackMode::Bounce, "https://app.pill.link/oauth/callback".to_owned());
        assert_eq!(redirect_for(Loopback, Some("https://hub.example.com"), APP, None), (CallbackMode::Paste, paste.clone()), "Google's Desktop clients: loopback always");
        assert_eq!(redirect_for(Auto, Some("https://hub.example.com"), APP, None), (CallbackMode::Hub, "https://hub.example.com/oauth/remote-mcp/callback".to_owned()));
        assert_eq!(redirect_for(Auto, Some("https://pill.example.ts.net"), APP, None).0, CallbackMode::Hub, "a public suffix's name");
        for private in ["https://hub.tail", "https://hub.local", "https://box.internal", "https://pill.home.arpa"] {
            assert_eq!(redirect_for(Auto, Some(private), None, None), (CallbackMode::Paste, paste.clone()), "{private}: no vendor takes it");
            assert_eq!(redirect_for(Auto, Some(private), APP, None), page(), "{private}: the app's page, where the screen has its return");
        }
        assert_eq!(redirect_for(Auto, Some("http://127.0.0.1:8790"), APP, None), (CallbackMode::Hub, "http://127.0.0.1:8790/oauth/remote-mcp/callback".to_owned()), "on this machine");
        assert_eq!(redirect_for(Auto, None, None, None), (CallbackMode::Paste, paste.clone()));
        assert_eq!(redirect_for(Auto, None, APP, None), page(), "through a relay, or in a phone's app");
        assert_eq!(redirect_for(Auto, Some("http://192.168.1.4:8790"), None, None), (CallbackMode::Paste, paste.clone()), "a screen the callback cannot sit on: pasted back");
        // The page is the app's own alone: any other host would be sent the code.
        for other in ["https://evil.example.com", "https://app.pill.link.evil.example", "https://app.pill.link:8443", "https://app.pill.link/", "http://app.pill.link", "https://pill.link", "javascript:alert(1)", ""] {
            assert_eq!(redirect_for(Auto, None, Some(other), None), (CallbackMode::Paste, paste.clone()), "{other}");
        }
        // A vendor held to a loopback address of its own, and to the name it
        // takes this machine by: `localhost`, or `127.0.0.1`.
        const WHOOP: Option<&str> = Some("http://localhost:3000/callback");
        assert_eq!(redirect_for(Auto, None, None, WHOOP), (CallbackMode::Paste, "http://localhost:3000/callback".to_owned()));
        assert_eq!(redirect_for(Auto, Some("https://hub.tail"), APP, WHOOP), page());
        for (origin, fallback, sent) in [
            ("http://127.0.0.1:8790", WHOOP, "http://localhost:8790/oauth/remote-mcp/callback"),
            ("http://localhost:8790", WHOOP, "http://localhost:8790/oauth/remote-mcp/callback"),
            ("http://localhost:8790", Some("http://127.0.0.1:51138/callback"), "http://127.0.0.1:8790/oauth/remote-mcp/callback"),
            ("https://hub.example.com", WHOOP, "https://hub.example.com/oauth/remote-mcp/callback"),
        ] {
            assert_eq!(redirect_for(Auto, Some(origin), None, fallback), (CallbackMode::Hub, sent.to_owned()), "{origin}");
        }
        assert_eq!(redirect_for(Auto, Some("http://[::1]:8790"), None, WHOOP).0, CallbackMode::Paste, "no name of its own there");
    }

    // ------------------------------------- a level changed as it signs in

    use crate::remote_mcp_oauth::tests::{another_profile, at, both, caller_gone, in_keys, in_line, in_one_row, never_let_go, removed_alone, revocable, soon, told_in_line, update, Meanwhile, Revokes, Seam, AS_KEPT};

    /// A hub with a Zoho Cliq profile, and a sign-in of it traded already:
    /// what is left is [`keep`]. Its machine is away, so one kept says so.
    struct Keeping {
        hub: crate::Hub,
        flow: CliFlow,
        key: String,
        dir: std::path::PathBuf,
        clock: Arc<crate::clock::ManualClock>,
        /// How [`Renewing`] refuses, where it is what answers.
        refused: Arc<Mutex<Option<&'static str>>>,
    }

    impl Keeping {
        async fn new(name: &str, started: CapabilityTier, tier: CapabilityTier) -> Keeping {
            let clock = Arc::new(crate::clock::ManualClock::at(1_900_000_000_000));
            let (dir, hub, actor) = crate::remote_mcp_oauth::tests::a_hub_at(&format!("pkce-keep-{name}"), None, clock.clone()).await;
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
            Keeping { hub, flow, key, dir, clock, refused: Arc::default() }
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

    impl Keeping {
        /// As one a thread started for the owner, on a profile whose sign-in
        /// before had ended.
        async fn for_a_thread(mut self) -> Keeping {
            let ended = pill_proto::IntegrationProfileChecked::found(self.flow.profile_id.parse().unwrap(), ProfileAuthState::Expired, None);
            self.hub.record.hub("ended", Command::HubIntegrationProfileChecked(ended)).await.unwrap();
            self.flow.thread = Some("thr_01ARZ3NDEKTSV4RRFFQ69G5F03".parse().unwrap());
            self.flow.stood = self.hub.keys.secret_version(&self.key);
            self
        }
    }

    /// Step 4 F6 and MC-2, a program's own: a thread's sign-in finished after
    /// the member's own leaves it be, and one whose level the member raised
    /// meanwhile is not kept for it; with neither, it is kept, a legacy level
    /// held down included.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_threads_program_sign_in_takes_no_place_and_signs_in_no_other_level() {
        use CapabilityTier::{Admin, ReadOnly, Standard};
        let store = |keeping: &Keeping| RemoteMcpTokenStore::new(keeping.hub.keys.clone());
        for before in [false, true] {
            let keeping = Keeping::new(&format!("thread-meanwhile-{before}"), Standard, Standard).await;
            if before {
                store(&keeping).save(&keeping.key, &keeping.token("at-ended", &["read"]), 1).unwrap();
            }
            let keeping = keeping.for_a_thread().await;
            at(&keeping.hub.way, Seam::Turn, Meanwhile::Keep(keeping.key.clone(), Box::new(keeping.token("at-the-members", &["read"]))));
            assert_eq!(keeping.keep().await, Err(THREAD_SIGNED_IN_REFUSED.to_owned()), "one kept before: {before}");
            assert_eq!(keeping.access().as_deref(), Some("at-the-members"), "one kept before: {before}");
        }
        for seam in [Seam::Turn, Seam::Kept, Seam::Handed] {
            let keeping = Keeping::new(&format!("thread-raised-{seam:?}"), ReadOnly, ReadOnly).await.for_a_thread().await;
            keeping.at(seam, json!({ "capability_tier": "standard" }));
            assert_eq!(keeping.keep().await, Err(LEVEL_CHANGED.to_owned()), "{seam:?}");
            let row = keeping.row().await;
            assert_eq!((row.capability_tier, row.auth_state, keeping.access()), (Standard, ProfileAuthState::Expired, None), "{seam:?}");
        }
        for (name, started) in [("same", Standard), ("legacy", Admin)] {
            let keeping = Keeping::new(&format!("thread-kept-{name}"), started, Standard).await;
            store(&keeping).save(&keeping.key, &keeping.token("at-ended", &["read"]), 1).unwrap();
            let keeping = keeping.for_a_thread().await;
            assert_eq!(keeping.keep().await, Ok(true), "{name}");
            assert_eq!((keeping.row().await.capability_tier, keeping.access().as_deref()), (Standard, Some("at-broad")), "{name}");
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

    /// A profile removed, and another made under its slug: the removed one's
    /// sign-in is never kept for the new one, and what it left is taken back
    /// once its wipe is over, whether or not that reached the machine, never
    /// with what the new one was handed since.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_removed_profiles_sign_in_never_reaches_the_one_made_again() {
        use pill_proto::integrations_exec::{IntegrationAnswer, INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE};
        use pill_proto::wire::{HubFrame, NodeFrame};
        const ENV: &str = "ZOHO_CLIQ_ACCESS_TOKEN";
        let keeping = Keeping::new("made-again", CapabilityTier::Standard, CapabilityTier::Standard).await;
        let (way, node) = (keeping.hub.way.clone(), keeping.flow.node.clone());
        let files = keeping.hub.nodes.files();
        let (line, mut sent) = keeping.hub.nodes.outbox().line();
        keeping.hub.nodes.outbox().put(&node, 1, line);
        files.note_features(&node, &[INTEGRATION_EXEC_FEATURE.to_owned(), INTEGRATION_PROFILES_V2_FEATURE.to_owned()], false);
        // The machine's next order within `ms`, if any.
        let mut order = async |ms: u64| {
            let until = tokio::time::Instant::now() + Duration::from_millis(ms);
            while let Ok(Some(out)) = tokio::time::timeout_at(until, sent.recv()).await {
                let crate::outbox::Out::Frame(text) = out else { continue };
                if let Ok(HubFrame::Integration(order)) = serde_json::from_str::<HubFrame>(&text) {
                    return Some(order);
                }
            }
            None
        };
        let key = (node.clone(), "zoho-cliq".to_owned(), "work".to_owned());
        let handing = |profile: &str| Handing { spot: Spot { integration: "zoho-cliq".into(), slug: "work".into(), node: node.clone() }, envs: v(&[ENV]), profile: profile.to_owned(), provider: None };
        let payload = |token: &str| BTreeMap::from([(ENV.to_owned(), token.to_owned())]);

        // Removed as a renewal of it waits for a wipe's turn, already noted,
        // and another added under its slug.
        let turn = files.wipe_turn(&key).await;
        let old = handing(&keeping.flow.profile_id);
        let late = {
            let (way, key, to, payload) = (way.clone(), keeping.key.clone(), old.clone(), payload("at-old"));
            tokio::spawn(async move { hand_over(&way, &key, &to, &payload).await })
        };
        assert!(order(200).await.is_none() && !late.is_finished(), "never ahead of the wipe");
        assert!(way.remote_mcp_oauth.cli.ledger.read(&way.keys).unwrap().iter().any(|kept| kept.profile == old.profile), "noted before it goes");
        let added = json!({ "name": "integration.profile_add", "args": { "integration_id": "zoho-cliq", "name": "Work", "slug": "work", "capability_tier": "standard", "fields": { "region": "eu", "client_id": "c" } } });
        for (id, command) in [("remove", json!({ "name": "integration.profile_remove", "args": { "profile": keeping.flow.profile_id } })), ("add-again", added)] {
            let member = Actor::Member { member: keeping.flow.member.clone() };
            keeping.hub.record.apply(pill_proto::Envelope::new(id, member, serde_json::from_value::<Command>(command).unwrap())).await.unwrap_or_else(|why| panic!("{id}: {why:?}"));
        }
        let again = keeping.hub.record.read(|store| store.all::<IntegrationProfileRow>()).await.unwrap().into_iter().find(|row| row.integration_id == "zoho-cliq").unwrap();
        assert!(again.id.as_str() != keeping.flow.profile_id && again.slug == "work");
        let new = handing(again.id.as_str());
        drop(turn);
        let refused = late.await.unwrap().unwrap_err();
        assert!(refused.contains("was removed"), "{refused}");
        assert!(order(200).await.is_none(), "never handed over");

        // What it left is asked for after a wipe, and is not refused.
        let turn = files.wipe_turn(&key).await;
        let owed = owe(&way, "zoho-cliq", &old.profile, &old.places());
        let paying = {
            let way = way.clone();
            tokio::spawn(async move { pay_owed(&way, &owed).await })
        };
        assert!(order(300).await.is_none(), "never ahead of the wipe");
        drop(turn);
        let back = order(10_000).await.expect("taken back once the wipe is over");
        assert_eq!(back.op, IntegrationOp::ProfileSecretClear { integration_id: "zoho-cliq".into(), profile: "work".into(), keys: v(&[ENV]) });
        files.answered(&node, NodeFrame::IntegrationAnswer(IntegrationAnswer { id: back.id, result: IntegrationResult::SecretsCleared { cleared: v(&[ENV]) } }));
        assert_eq!(paying.await.unwrap(), [(old.spot.clone(), Gave::Back)]);
        assert!(way.remote_mcp_oauth.cli.ledger.read(&way.keys).unwrap().is_empty(), "nothing owed any more");

        // The new one's goes, and a debt read before it is not paid with it.
        let handed = {
            let (way, to, payload) = (way.clone(), new.clone(), payload("at-new"));
            tokio::spawn(async move { hand_over(&way, "remote_mcp:zoho-cliq:new", &to, &payload).await })
        };
        let kept = order(10_000).await.expect("handed over");
        assert_eq!(kept.op, IntegrationOp::ProfileSecretSet { integration_id: "zoho-cliq".into(), profile: "work".into(), secrets: SecretMap(payload("at-new")), forge_hosts: Vec::new() });
        files.answered(&node, NodeFrame::IntegrationAnswer(IntegrationAnswer { id: kept.id, result: IntegrationResult::SecretsSaved { saved: v(&[ENV]) } }));
        assert_eq!(handed.await.unwrap(), Ok(()));
        assert_eq!(pay_all(&way, &old.places(), true).await, [(old.spot.clone(), Gave::Back)], "nothing is owed there now");
        // Nor is it owed by an undo of the old one that ends only now.
        let owed = owe(&way, "zoho-cliq", &old.profile, &old.places());
        assert!(owed.unnoted.is_none() && pay_owed(&way, &owed).await.is_empty(), "nothing is asked for");
        let noted = way.remote_mcp_oauth.cli.ledger.read(&way.keys).unwrap();
        assert!(matches!(&noted[..], [kept] if kept.profile == new.profile && !kept.owed && kept.current), "{noted:?}");
        // A renewal of the old one that comes only now is refused, and never
        // noted over the new one's: an undo of it still asks for nothing.
        let refused = hand_over(&way, &keeping.key, &old, &payload("at-old")).await.unwrap_err();
        assert!(refused.contains("was removed"), "{refused}");
        assert_eq!(way.remote_mcp_oauth.cli.ledger.read(&way.keys).unwrap(), noted, "the new one's place still");
        let owed = owe(&way, "zoho-cliq", &old.profile, &old.places());
        assert!(owed.unnoted.is_none() && pay_owed(&way, &owed).await.is_empty(), "nothing is asked for");
        assert_eq!(way.remote_mcp_oauth.cli.ledger.read(&way.keys).unwrap(), noted);
        assert!(order(200).await.is_none(), "the new one's is left as it is");

        // The new one's own secrets cleared: taken back from its machine.
        let entry = way.custom_plugins.for_owner().get("zoho-cliq").cloned().unwrap();
        let clearing = {
            let way = way.clone();
            tokio::spawn(async move { clear(&way, &entry, &again, &node).await })
        };
        let back = order(10_000).await.expect("asked for");
        assert_eq!(back.op, IntegrationOp::ProfileSecretClear { integration_id: "zoho-cliq".into(), profile: "work".into(), keys: v(&[ENV]) });
        files.answered(&new.spot.node, NodeFrame::IntegrationAnswer(IntegrationAnswer { id: back.id, result: IntegrationResult::SecretsCleared { cleared: v(&[ENV]) } }));
        assert_eq!(clearing.await.unwrap(), Ok(None), "gone from its machine");
        assert!(way.remote_mcp_oauth.cli.ledger.read(&way.keys).unwrap().is_empty());
    }

    /// A machine wiped under a slug has nothing it was handed there: a profile
    /// given that slug again is handed its sign-in anew, whatever the list said
    /// of it. What another slug there was handed stands.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_a_wiped_machine_was_handed_is_handed_over_again() {
        let keeping = Keeping::new("wiped-marks", CapabilityTier::Standard, CapabilityTier::Standard).await;
        let (way, node) = (keeping.hub.way.clone(), keeping.flow.node.clone());
        let flows = &way.remote_mcp_oauth.cli;
        for slug in ["work", "site"] {
            flows.mark_delivered(&keeping.key, &node, slug, "a-payload");
        }
        assert!(flows.ledger.read(&way.keys).unwrap().is_empty(), "the premise: the list says nothing of it");
        super::wiped(&way, &(node.clone(), "zoho-cliq".into(), "work".into()), &[]);
        assert!(!flows.was_delivered(&keeping.key, &node, "work", "a-payload"));
        assert!(flows.was_delivered(&keeping.key, &node, "site", "a-payload"));
        let _ = std::fs::remove_dir_all(&keeping.dir);
    }

    /// A machine that keeps what it was handed owes nothing any more of what
    /// it wrote over; where that very sign-in was let go meanwhile, it is owed
    /// still, whoever asks for it and whenever the hub stops.
    #[test]
    fn a_sign_in_let_go_as_it_is_handed_over_stays_owed() {
        let spot = |slug: &str| Spot { integration: "quickbooks".into(), slug: slug.into(), node: "nod_01ARZ3NDEKTSV4RRFFQ69G5F02".parse().unwrap() };
        let to = |slug: &str| Handing { spot: spot(slug), envs: v(&["TOKEN", "REALM"]), profile: "p1".into(), provider: None };
        let payload = BTreeMap::from([("TOKEN".to_owned(), "at".to_owned()), ("REALM".to_owned(), "1".to_owned())]);
        let stands = |all: &[Handed], slug: &str| all.iter().filter(|kept| kept.place.slug == slug).map(|kept| (kept.owed, kept.current)).collect::<Vec<_>>();
        let mut all = Vec::new();
        // One before it, owed by the same machine, and another slug's.
        for one in to("work").entries().iter().chain(&to("old").entries()) {
            handed::note(&mut all, one);
        }
        handed::owe(&mut all, "quickbooks", "p1", &[]);
        to("work").entries().iter().for_each(|one| handed::note(&mut all, one));
        let noted = all.clone();
        settled(&mut all, &spot("work"), &payload);
        assert_eq!((stands(&all, "work"), stands(&all, "old")), (vec![(false, true); 2], vec![(true, false); 2]), "written over there alone");

        let mut all = noted;
        handed::owe(&mut all, "quickbooks", "p1", &[]);
        settled(&mut all, &spot("work"), &payload);
        assert_eq!(stands(&all, "work"), [(true, false); 2], "let go while it was handed over");
    }

    /// A machine handed a sign-in that was let go meanwhile, and that gave it
    /// back already, owes nothing more: it is never asked a second time, nor
    /// left owing what it no longer has.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sign_in_given_back_already_is_never_owed_again() {
        let keeping = Keeping::new("given-back", CapabilityTier::Standard, CapabilityTier::Standard).await;
        let way = &keeping.hub.way;
        let spot = Spot { integration: "zoho-cliq".into(), slug: "work".into(), node: keeping.flow.node.clone() };
        let to = Handing { spot, envs: v(&["ZOHO_CLIQ_ACCESS_TOKEN"]), profile: keeping.flow.profile_id.clone(), provider: None };
        let change = |change: &dyn Fn(&mut Vec<Handed>)| way.remote_mcp_oauth.cli.ledger.change(&way.keys, 1, |all| change(all)).unwrap();
        let noted = || way.remote_mcp_oauth.cli.ledger.read(&way.keys).unwrap().iter().map(|kept| kept.owed).collect::<Vec<_>>();
        change(&|all| to.entries().iter().for_each(|one| handed::note(all, one)));
        assert_eq!((owe_handed(way, &to, true).places, noted()), (to.places(), vec![true]), "still there: owed");
        change(&|all| to.places().iter().for_each(|place| handed::paid(all, place)));
        assert_eq!((owe_handed(way, &to, true).places, noted()), (vec![], vec![]), "given back");
        assert_eq!((owe_handed(way, &to, false).places, noted()), (to.places(), vec![true]), "one that may hold it all the same is asked");
    }

    /// The broker's own answers to a revocation, each kept.
    #[derive(Default)]
    struct Revoking(Mutex<Vec<String>>);

    impl Transport for Revoking {
        async fn send(&self, request: HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
            assert!(request.url.ends_with("/revoke"), "{}", request.url);
            self.0.lock().unwrap().push(serde_json::from_slice::<Value>(&request.body).unwrap()["token"].as_str().unwrap().to_owned());
            Ok(crate::remote_mcp::HttpResponse { status: 200, headers: vec![("content-type".into(), "application/json".into())], body: b"{\"revoked\":true}".to_vec() })
        }
    }

    /// What a finish let go is told apart from what is kept in a turn of the
    /// profile's level: never while a lowering has the sign-in out, which it
    /// may keep again. Let go twice over, it is revoked once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_finish_never_takes_a_sign_in_out_for_a_moment_as_none_kept() {
        for put_back in [true, false] {
            let keeping = Keeping::new(&format!("company-{put_back}"), CapabilityTier::Standard, CapabilityTier::Standard).await;
            let (way, vendor) = (keeping.hub.way.clone(), Arc::new(Revoking::default()));
            way.remote_mcp_oauth.set_transport(vendor.clone());
            let of_company = |access: &str| {
                let company = Confidential { broker: Some("https://oauth.pill.dev/intuit".into()), env: "production".into(), params: BTreeMap::from([("realmId".to_owned(), "1".to_owned())]), ..Confidential::default() };
                RemoteMcpTokens { confidential: Some(company), ..keeping.token(access, &["read"]) }
            };
            let level_turn = way.remote_mcp_oauth.level_turn(&keeping.key);
            let lowering = level_turn.lock().await;
            let (old, flow) = (of_company("at-old"), keeping.flow.clone());
            let ending = tokio::spawn({
                let way = way.clone();
                async move {
                    let finishing = way.remote_mcp_oauth.cli.finishing("opk_keep", &flow.profile_id);
                    assert!(way.remote_mcp_oauth.cli.leave_to_finish(&flow.profile_id, vec![old.clone()]).is_empty());
                    see_to_gone(&way, &flow, &finishing, vec![old]).await;
                }
            });
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert!(!ending.is_finished(), "its turn has not come");
            if put_back {
                RemoteMcpTokenStore::new(keeping.hub.keys.clone()).save(&keeping.key, &of_company("at-kept"), 1).unwrap();
            }
            drop(lowering);
            ending.await.unwrap();
            tokio::time::sleep(Duration::from_millis(500)).await;
            let revoked = if put_back { vec![] } else { vec!["rt of at-old".to_owned()] };
            assert_eq!(*vendor.0.lock().unwrap(), revoked, "kept again: {put_back}");
        }
    }

    /// A move told again, the profile signed in since: its sign-in is left as
    /// it is. As it is made, the one handed to the machine it left is let go.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_move_told_again_settles_nothing() {
        for replayed in [true, false] {
            let keeping = Keeping::new(&format!("moved-{replayed}"), CapabilityTier::Standard, CapabilityTier::Standard).await;
            let way = &keeping.hub.way;
            RemoteMcpTokenStore::new(keeping.hub.keys.clone()).save(&keeping.key, &keeping.token("at-kept", &["read"]), 1).unwrap();
            let spot = Spot { integration: "zoho-cliq".into(), slug: "work".into(), node: keeping.flow.node.clone() };
            let to = Handing { spot, envs: v(&["ZOHO_CLIQ_ACCESS_TOKEN"]), profile: keeping.flow.profile_id.clone(), provider: keeping.row().await.provider };
            way.remote_mcp_oauth.cli.ledger.change(&way.keys, 1, |all| to.entries().iter().for_each(|one| handed::note(all, one))).unwrap();
            // Taken off its machine.
            let applied = Applied { revision: Default::default(), events: Vec::new(), output: Output::Done, replayed };
            settle_moves(way, &applied, vec![(keeping.flow.profile_id.parse().unwrap(), true)]).await;
            assert_eq!(keeping.access().as_deref(), replayed.then_some("at-kept"), "told again: {replayed}");
        }
    }

    // ------------------------------------- a profile marked as it renews

    /// Zoho's token endpoint: every renewal works, or is refused with this
    /// `error`, which a test may change ([`Keeping::refused`]).
    struct Renewing(Arc<Mutex<Option<&'static str>>>);

    impl Transport for Renewing {
        async fn send(&self, _: HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
            let refused = *self.0.lock().unwrap();
            let answer = match refused {
                Some(error) => json!({ "error": error }),
                None => json!({ "access_token": "at-renewed", "refresh_token": "rt-renewed", "token_type": "Bearer", "expires_in": 3600 }),
            };
            Ok(crate::remote_mcp::HttpResponse { status: 200, headers: vec![("content-type".into(), "application/json".into())], body: answer.to_string().into_bytes() })
        }
    }

    impl Keeping {
        /// A profile found good once and told since that its sign-in ended,
        /// that sign-in kept and due to be renewed.
        async fn due(name: &str, refused: Option<&'static str>) -> Keeping {
            let keeping = Keeping::new(name, CapabilityTier::Standard, CapabilityTier::Standard).await;
            *keeping.refused.lock().unwrap() = refused;
            keeping.hub.way.remote_mcp_oauth.set_transport(Arc::new(Renewing(keeping.refused.clone())));
            let due = RemoteMcpTokens { expires_at_ms: Some(0), token_endpoint: "https://accounts.zoho.eu/oauth/v2/token".into(), client_id: "c".into(), ..keeping.token("at-spent", &["read", "write"]) };
            RemoteMcpTokenStore::new(keeping.hub.keys.clone()).save(&keeping.key, &due, 1).unwrap();
            found(&keeping.hub.way, &keeping.flow.profile_id, ProfileAuthState::Ok, None).await;
            found(&keeping.hub.way, &keeping.flow.profile_id, ProfileAuthState::Expired, Some(SIGNED_OUT_REASON)).await;
            keeping
        }

        /// [`ensure_fresh`], its machine away: why it could not be used.
        async fn renew(&self) -> String {
            let way = &self.hub.way;
            let entry = way.custom_plugins.for_owner().get("zoho-cliq").unwrap().clone();
            ensure_fresh(way, &entry, &self.row().await, &self.flow.node).await.unwrap_err()
        }
    }

    /// A check of `profile` found so.
    async fn found(way: &WayIn, profile: &str, state: ProfileAuthState, reason: Option<&str>) {
        let checked = pill_proto::IntegrationProfileChecked::found(profile.parse().unwrap(), state, reason.map(str::to_owned));
        way.record.hub(way.command_id("test-found", profile), Command::HubIntegrationProfileChecked(checked)).await.unwrap();
    }

    /// Between a renewed sign-in kept and its profile marked: its level
    /// lowered, its sign-in let go or a check of it failed, the profile is
    /// never said to be good.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_renewal_never_finds_good_a_profile_changed_before_it_is_marked() {
        for name in ["as it was", "lowered", "let go", "check failed"] {
            let keeping = Keeping::due(&format!("renewed-{}", name.replace(' ', "-")), None).await;
            let (way, keys, key, id) = (keeping.hub.way.clone(), keeping.hub.keys.clone(), keeping.key.clone(), keeping.flow.profile_id.clone());
            let (expected, access) = match name {
                "as it was" => ((ProfileAuthState::Ok, None), Some("at-renewed")),
                "lowered" => {
                    let lower = pill_proto::Envelope::new("lower", Actor::Member { member: keeping.flow.member.clone() }, update(&id, json!({ "capability_tier": "read_only" })));
                    at(&keeping.hub.way, Seam::Renewed, Meanwhile::Wait(Box::pin(async move { drop(way.apply(lower).await.unwrap()) })));
                    ((ProfileAuthState::Expired, Some(NARROWED_REASON)), None)
                }
                "let go" => {
                    at(&keeping.hub.way, Seam::Renewed, Meanwhile::Do(Box::new(move |_| assert!(RemoteMcpTokenStore::new(keys).remove(&key).unwrap()))));
                    ((ProfileAuthState::Expired, Some(SIGNED_OUT_REASON)), None)
                }
                _ => {
                    at(&keeping.hub.way, Seam::Renewed, Meanwhile::Wait(Box::pin(async move { found(&way, &id, ProfileAuthState::Expired, Some("its check said no")).await })));
                    ((ProfileAuthState::Expired, Some("its check said no")), Some("at-renewed"))
                }
            };
            keeping.renew().await;
            let row = keeping.row().await;
            assert_eq!((row.auth_state, row.auth_reason.as_deref()), expected, "{name}");
            assert_eq!(keeping.access().as_deref(), access, "{name}");
        }
    }

    /// However often it was refused for its scopes alone, the refresher tries
    /// again within [`SCOPE_BACKOFF_MOST`]; any other failure waits as long
    /// as before.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_renewal_refused_for_its_scopes_is_tried_again_sooner() {
        for (error, most) in [("invalid_scope", SCOPE_BACKOFF_MOST), ("server_error", BACKOFF_MOST)] {
            let keeping = Keeping::due(&format!("waits-{error}"), Some(error)).await;
            let flows = &keeping.hub.way.remote_mcp_oauth.cli;
            for _ in 0..8 {
                let why = keeping.renew().await;
                assert!(why.contains(error), "{why}");
            }
            let now = Instant::now();
            assert!(flows.backing_off(&keeping.key, now + most - Duration::from_secs(60)), "{error}");
            assert!(!flows.backing_off(&keeping.key, now + most + Duration::from_secs(1)), "{error}");
            // Failed the other way next: no longer than after a first failure.
            let other = if error == "invalid_scope" { "server_error" } else { "invalid_scope" };
            *keeping.refused.lock().unwrap() = Some(other);
            let why = keeping.renew().await;
            assert!(why.contains(other), "{why}");
            let now = Instant::now();
            assert!(flows.backing_off(&keeping.key, now + REFRESH_EVERY) && !flows.backing_off(&keeping.key, now + REFRESH_EVERY * 2 + Duration::from_secs(1)), "{error}, then {other}");
        }
    }

    /// A check kept between a renewal's last look at its profile and its mark
    /// is never written over: neither found good by one that worked, nor told
    /// anew by one refused for its scopes.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_renewal_never_marks_over_a_check_kept_since_it_looked() {
        const NO: &str = "its check said no";
        use ProfileAuthState::{Expired, MissingBinary, Ok as Good};
        for (n, (refused, check, expected)) in [
            // With no check since: marked.
            (None, None, (Good, None)),
            (Some("invalid_scope"), None, (Expired, Some(SIGNED_OUT_REASON))),
            (None, Some((Expired, Some(NO))), (Expired, Some(NO))),
            // Found just as it was: its time alone tells.
            (None, Some((Expired, Some(SIGNED_OUT_REASON))), (Expired, Some(SIGNED_OUT_REASON))),
            (Some("invalid_scope"), Some((Expired, Some(NO))), (Expired, Some(NO))),
            (Some("invalid_scope"), Some((MissingBinary, Some(NO))), (MissingBinary, Some(NO))),
        ]
        .into_iter()
        .enumerate()
        {
            let keeping = Keeping::due(&format!("marks-{n}"), refused).await;
            let (way, clock, id) = (keeping.hub.way.clone(), keeping.clock.clone(), keeping.flow.profile_id.clone());
            if refused.is_some() {
                found(&way, &id, Good, None).await;
            }
            let looked = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let marking = {
                let (way, looked) = (way.clone(), looked.clone());
                async move {
                    looked.store(true, std::sync::atomic::Ordering::SeqCst);
                    if let Some((state, reason)) = check {
                        clock.advance(1);
                        found(&way, &id, state, reason).await;
                    }
                }
            };
            at(&way, Seam::Marking, Meanwhile::Wait(Box::pin(marking)));
            keeping.renew().await;
            assert!(looked.load(std::sync::atomic::Ordering::SeqCst), "{n}: it came to its mark");
            let row = keeping.row().await;
            assert_eq!((row.auth_state, row.auth_reason.as_deref()), expected, "{n}");
        }
    }

    /// The mark waits for a level being lowered, and finds the sign-in it
    /// let go: never good for a moment.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_renewal_marks_its_profile_in_its_levels_turn() {
        let keeping = Arc::new(Keeping::due("renewed-turn", None).await);
        let level_turn = keeping.hub.way.remote_mcp_oauth.level_turn(&keeping.key);
        let being_lowered = level_turn.lock().await;
        let (reached, renewed) = tokio::sync::oneshot::channel();
        at(&keeping.hub.way, Seam::Renewed, Meanwhile::Do(Box::new(move |_| reached.send(()).unwrap())));
        let renewing = tokio::spawn({
            let keeping = keeping.clone();
            async move { keeping.renew().await }
        });
        renewed.await.unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!renewing.is_finished(), "its turn has not come");
        assert_eq!((keeping.row().await.auth_state, keeping.access().as_deref()), (ProfileAuthState::Expired, Some("at-renewed")), "kept, not marked yet");
        assert!(RemoteMcpTokenStore::new(keeping.hub.keys.clone()).remove(&keeping.key).unwrap());
        drop(being_lowered);
        renewing.await.unwrap();
        assert_eq!(keeping.row().await.auth_state, ProfileAuthState::Expired);
    }

    // --------------------- let go, or the key store failing, as it renews

    /// A broker that renews every sign-in to `at-renewed` (its refresh token
    /// another where it `rotates`), once what `lands` meanwhile is done, and
    /// takes every revocation.
    #[derive(Default)]
    struct Broker {
        rotates: bool,
        lands: Mutex<Option<futures_util::future::BoxFuture<'static, ()>>>,
        revoked: Mutex<Vec<String>>,
    }

    impl Transport for Broker {
        async fn send(&self, request: HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
            let answer = if request.url.ends_with("/revoke") {
                self.revoked.lock().unwrap().push(serde_json::from_slice::<Value>(&request.body).unwrap()["token"].as_str().unwrap().to_owned());
                json!({ "revoked": true })
            } else {
                assert!(request.url.ends_with("/refresh"), "{}", request.url);
                let lands = self.lands.lock().unwrap().take();
                if let Some(lands) = lands {
                    lands.await;
                }
                json!({ "access_token": "at-renewed", "refresh_token": self.rotates.then_some("rt-renewed"), "token_type": "Bearer", "expires_in": 3600 })
            };
            Ok(crate::remote_mcp::HttpResponse { status: 200, headers: vec![("content-type".into(), "application/json".into())], body: answer.to_string().into_bytes() })
        }
    }

    impl Broker {
        /// What was revoked, once there are `n` or a while passed, and one
        /// more would have been told.
        async fn revoked(&self, n: usize) -> Vec<String> {
            for _ in 0..500 {
                if self.revoked.lock().unwrap().len() >= n {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
            let mut revoked = self.revoked.lock().unwrap().clone();
            revoked.sort();
            revoked
        }
    }

    type Machine = (Arc<crate::files::Files>, NodeId, tokio::sync::mpsc::Receiver<crate::outbox::Out>);

    /// The next order `machine` is sent within `ms`, if any.
    async fn order(machine: &mut Machine, ms: u64) -> Option<pill_proto::integrations_exec::IntegrationOrder> {
        let until = tokio::time::Instant::now() + Duration::from_millis(ms);
        while let Ok(Some(out)) = tokio::time::timeout_at(until, machine.2.recv()).await {
            let crate::outbox::Out::Frame(text) = out else { continue };
            if let Ok(pill_proto::wire::HubFrame::Integration(order)) = serde_json::from_str(&text) {
                return Some(order);
            }
        }
        None
    }

    /// `machine` keeps, or gives back, what `order` says.
    fn done(machine: &Machine, order: pill_proto::integrations_exec::IntegrationOrder) {
        let result = match order.op {
            IntegrationOp::ProfileSecretSet { secrets, .. } => IntegrationResult::SecretsSaved { saved: secrets.0.into_keys().collect() },
            IntegrationOp::ProfileSecretClear { keys, .. } => IntegrationResult::SecretsCleared { cleared: keys },
            other => panic!("{other:?}"),
        };
        machine.0.answered(&machine.1, pill_proto::wire::NodeFrame::IntegrationAnswer(pill_proto::integrations_exec::IntegrationAnswer { id: order.id, result }));
    }

    const TOKEN_ENV: &str = "ZOHO_CLIQ_ACCESS_TOKEN";

    impl Keeping {
        fn store(&self) -> RemoteMcpTokenStore {
            RemoteMcpTokenStore::new(self.hub.keys.clone())
        }

        fn brokered(&self, broker: Broker) -> Arc<Broker> {
            let broker = Arc::new(broker);
            self.hub.way.remote_mcp_oauth.set_transport(broker.clone());
            broker
        }

        /// A brokered sign-in to the company `realm`, due to be renewed or not.
        fn of_company(&self, access: &str, realm: &str, due: bool) -> RemoteMcpTokens {
            let company = Confidential { broker: Some("https://oauth.pill.dev/intuit".into()), env: "production".into(), params: BTreeMap::from([("realmId".to_owned(), realm.to_owned())]), ..Confidential::default() };
            RemoteMcpTokens { confidential: Some(company), expires_at_ms: due.then_some(0), ..self.token(access, &["read"]) }
        }

        /// Its machine, on its line.
        fn machine(&self) -> Machine {
            use pill_proto::integrations_exec::{INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE};
            let (node, files) = (self.flow.node.clone(), self.hub.nodes.files());
            let (line, sent) = self.hub.nodes.outbox().line();
            self.hub.nodes.outbox().put(&node, 1, line);
            files.note_features(&node, &[INTEGRATION_EXEC_FEATURE.to_owned(), INTEGRATION_PROFILES_V2_FEATURE.to_owned()], false);
            (files, node, sent)
        }

        /// Its machine paired, and the profile's own: what the refresher
        /// hands it over to, and a lowering owes for whether or not it was
        /// noted there.
        async fn pinned(&self) -> Machine {
            let pair: Command = serde_json::from_value(json!({ "name": "node.pair", "args": { "id": self.flow.node, "name": "Studio", "public_key": crate::keys::digest("a-studios-key") } })).unwrap();
            for (id, command) in [("pair", pair), ("pin", update(&self.flow.profile_id, json!({ "node": self.flow.node })))] {
                self.hub.record.apply(Envelope::new(id, Actor::Member { member: self.flow.member.clone() }, command)).await.unwrap_or_else(|why| panic!("{id}: {why:?}"));
            }
            self.machine()
        }

        /// What its machines hold, as the list has it: owed, and current.
        fn noted(&self) -> Vec<(bool, bool)> {
            self.hub.way.remote_mcp_oauth.cli.ledger.read(&self.hub.way.keys).unwrap().iter().map(|kept| (kept.owed, kept.current)).collect()
        }

        /// [`ensure_fresh`] in a task of its own.
        async fn freshening(&self) -> tokio::task::JoinHandle<Result<(), String>> {
            let (way, row, node) = (self.hub.way.clone(), self.row().await, self.flow.node.clone());
            let entry = way.custom_plugins.for_owner().get("zoho-cliq").unwrap().clone();
            tokio::spawn(async move { ensure_fresh(&way, &entry, &row, &node).await })
        }
    }

    /// A renewal that keeps its refresh token, its profile lowered
    /// meanwhile by a sign-in to another company: both what the lowering let
    /// go and what the renewal gave are that finish's to revoke, by the one
    /// refresh token they share, once. Nothing is where the company is the
    /// same; a rotated one is revoked as well.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_refresh_token_kept_through_a_renewal_is_revoked_once() {
        for (name, rotates, company, revoked) in [("another", false, "2", vec!["rt of at-spent"]), ("same", false, "1", vec![]), ("rotated", true, "2", vec!["rt of at-spent", "rt-renewed"])] {
            let keeping = Keeping::new(&format!("one-refresh-token-{name}"), CapabilityTier::Standard, CapabilityTier::ReadOnly).await;
            let way = keeping.hub.way.clone();
            keeping.store().save(&keeping.key, &keeping.of_company("at-spent", "1", true), 1).unwrap();
            let finishing = way.remote_mcp_oauth.cli.finishing("opk_keep", &keeping.flow.profile_id);
            let lower = Envelope::new("lower", Actor::Member { member: keeping.flow.member.clone() }, update(&keeping.flow.profile_id, json!({ "capability_tier": "read_only" })));
            let lands: futures_util::future::BoxFuture<'static, ()> = {
                let way = way.clone();
                Box::pin(async move { drop(way.apply(lower).await.unwrap()) })
            };
            let vendor = keeping.brokered(Broker { rotates, lands: Mutex::new(Some(lands)), ..Broker::default() });
            let why = keeping.freshening().await.await.unwrap().unwrap_err();
            assert!(why.contains("signed out meanwhile"), "{name}: {why}");
            assert_eq!(way.remote_mcp_oauth.cli.finishes()["opk_keep"].left.len(), 2, "{name}: both left to it");

            keeping.store().save(&keeping.key, &keeping.of_company("at-new", company, false), 1).unwrap();
            see_to_gone(&way, &keeping.flow, &finishing, Vec::new()).await;
            assert_eq!(vendor.revoked(revoked.len()).await, revoked, "{name}");
        }
    }

    /// Every way a profile's sign-in is let go under its `turn` (its
    /// secrets cleared, a move settled, its next use or the refresher finding
    /// it moved) while another of it is being finished leaves it to that one,
    /// which may be to the same company: revoked only where it is not.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_is_let_go_while_another_is_finished_is_left_to_it() {
        for site in ["cleared", "moved", "used", "swept"] {
            for (company, revoked) in [("1", vec![]), ("2", vec!["rt of at-old"])] {
                let keeping = Keeping::new(&format!("left-{site}-{company}"), CapabilityTier::Standard, CapabilityTier::Standard).await;
                let (way, vendor) = (keeping.hub.way.clone(), keeping.brokered(Broker::default()));
                keeping.store().save(&keeping.key, &keeping.of_company("at-old", "1", false), 1).unwrap();
                // Handed over under a way in the profile no longer has.
                let spot = Spot { integration: "zoho-cliq".into(), slug: "work".into(), node: keeping.flow.node.clone() };
                let before = Handing { spot, envs: v(&[TOKEN_ENV]), profile: keeping.flow.profile_id.clone(), provider: Some("before".into()) };
                if site != "cleared" {
                    way.remote_mcp_oauth.cli.ledger.change(&way.keys, 1, |all| before.entries().iter().for_each(|one| handed::note(all, one))).unwrap();
                }
                let finishing = way.remote_mcp_oauth.cli.finishing("opk_keep", &keeping.flow.profile_id);
                match site {
                    "cleared" => {
                        let entry = way.custom_plugins.for_owner().get("zoho-cliq").unwrap().clone();
                        clear(&way, &entry, &keeping.row().await, &keeping.flow.node).await.unwrap();
                    }
                    "moved" => {
                        let applied = Applied { revision: Default::default(), events: Vec::new(), output: Output::Done, replayed: false };
                        settle_moves(&way, &applied, vec![(keeping.flow.profile_id.parse().unwrap(), true)]).await;
                    }
                    "used" => {
                        keeping.freshening().await.await.unwrap().unwrap_err();
                    }
                    _ => settle_gone(&way, &before.entries()[0]).await,
                }
                assert_eq!(keeping.access(), None, "{site}: let go");
                assert_eq!(vendor.revoked(0).await, Vec::<String>::new(), "{site}: not known yet whether it may be");

                keeping.store().save(&keeping.key, &keeping.of_company("at-new", company, false), 1).unwrap();
                see_to_gone(&way, &keeping.flow, &finishing, Vec::new()).await;
                assert_eq!(vendor.revoked(revoked.len()).await, revoked, "{site}, then signed in to company {company}");
            }
        }
    }

    /// Every way a sign-in is let go here is revoked though a removed profile's,
    /// by the same client at the same server, is there still (its removal about
    /// to let go of it, or not able to): it is no one's again. A live
    /// profile's holds it back.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_is_let_go_is_never_held_back_by_a_removed_profiles_sign_in() {
        for (site, live) in ["finished", "cleared", "renewed", "let-go-soon", "swept"].into_iter().flat_map(|site| [false, true].map(|live| (site, live))) {
            let name = format!("{site}-{live}");
            let keeping = Keeping::new(&format!("past-{name}"), CapabilityTier::Standard, CapabilityTier::Standard).await;
            let (way, member, vendor) = (keeping.hub.way.clone(), keeping.flow.member.clone(), Arc::new(Revokes::default()));
            way.remote_mcp_oauth.set_transport(vendor.clone());
            let removed = another_profile(&way, &member, "better-stack").await;
            keeping.store().save(&removed, &revocable("removed", AS_KEPT), 1).unwrap();
            removed_alone(&way, &member, &removed).await;
            if live {
                keeping.store().save(&another_profile(&way, &member, "intercom").await, &revocable("live", AS_KEPT), 1).unwrap();
            }
            let old = RemoteMcpTokens { resource: String::new(), ..revocable("old", AS_KEPT) };
            let profile: IntegrationProfileId = keeping.flow.profile_id.parse().unwrap();
            match site {
                "finished" => {
                    let finishing = way.remote_mcp_oauth.cli.finishing("opk_keep", &keeping.flow.profile_id);
                    see_to_gone(&way, &keeping.flow, &finishing, vec![old]).await;
                }
                "cleared" => {
                    keeping.store().save(&keeping.key, &old, 1).unwrap();
                    let entry = way.custom_plugins.for_owner().get("zoho-cliq").unwrap().clone();
                    clear(&way, &entry, &keeping.row().await, &keeping.flow.node).await.unwrap();
                }
                // As a hosted server's is, in no turn.
                "renewed" => revoke_or_leave(&way, &profile, vec![old]),
                // Kept again under its own removed profile by what was under way.
                _ => {
                    keeping.store().save(&keeping.key, &old, 1).unwrap();
                    removed_alone(&way, &member, &keeping.key).await;
                    if site == "swept" {
                        let spot = Spot { integration: "zoho-cliq".into(), slug: "work".into(), node: keeping.flow.node.clone() };
                        let kept = Handing { spot, envs: v(&[TOKEN_ENV]), profile: keeping.flow.profile_id.clone(), provider: None };
                        settle_gone(&way, &kept.entries()[0]).await;
                    } else {
                        // One of it ran here, so it is looked for.
                        drop(way.remote_mcp_oauth.cli.turn(&keeping.key));
                        let_go_soon(&way, &keeping.key, false);
                    }
                }
            }
            let expected = if live { vec![] } else { both("old") };
            assert_eq!(vendor.sent(expected.len()).await, expected, "{name}");
            assert_eq!(keeping.access(), None, "{name}");
            assert!(keeping.store().holds(&removed), "{name}: its removal's to let go");
        }
    }

    /// What a finish let go is revoked though its own profile, removed
    /// meanwhile, has a sign-in to the same company there still: its removal
    /// lets go of that one. While the profile stands, it is not.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_finish_whose_profile_is_removed_leaves_no_sign_in_to_its_company() {
        for (removed, revoked) in [(true, vec!["rt of at-old"]), (false, vec![])] {
            let keeping = Keeping::new(&format!("finish-removed-{removed}"), CapabilityTier::Standard, CapabilityTier::Standard).await;
            let (way, vendor) = (keeping.hub.way.clone(), keeping.brokered(Broker::default()));
            keeping.store().save(&keeping.key, &keeping.of_company("at-kept", "1", false), 1).unwrap();
            let finishing = way.remote_mcp_oauth.cli.finishing("opk_keep", &keeping.flow.profile_id);
            if removed {
                removed_alone(&way, &keeping.flow.member, &keeping.key).await;
            }
            see_to_gone(&way, &keeping.flow, &finishing, vec![keeping.of_company("at-old", "1", false)]).await;
            assert_eq!(vendor.revoked(revoked.len()).await, revoked, "removed: {removed}");
        }
    }

    /// The same of one by a public client, its profile removed just after the
    /// removed ones were told: what is under its key still, its removal's to let
    /// go, never holds back what the finish let go. A live profile's does.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_finish_whose_profile_is_removed_meanwhile_is_not_held_back_by_its_own() {
        for live in [false, true] {
            let keeping = Keeping::new(&format!("finish-removed-late-{live}"), CapabilityTier::Standard, CapabilityTier::Standard).await;
            let (way, member, vendor) = (keeping.hub.way.clone(), keeping.flow.member.clone(), Arc::new(Revokes::default()));
            way.remote_mcp_oauth.set_transport(vendor.clone());
            keeping.store().save(&keeping.key, &revocable("kept", AS_KEPT), 1).unwrap();
            if live {
                keeping.store().save(&another_profile(&way, &member, "intercom").await, &revocable("live", AS_KEPT), 1).unwrap();
            }
            let remove: Command = serde_json::from_value(json!({ "name": "integration.profile_remove", "args": { "profile": keeping.flow.profile_id } })).unwrap();
            at(&way, Seam::Told, Meanwhile::Change(Box::new(remove)));
            let finishing = way.remote_mcp_oauth.cli.finishing("opk_keep", &keeping.flow.profile_id);
            see_to_gone(&way, &keeping.flow, &finishing, vec![revocable("old", AS_KEPT)]).await;
            assert!(matches!(hosted(&way, &keeping.flow.profile_id).await, Ok(None)), "removed meanwhile");
            let expected = if live { vec![] } else { both("old") };
            assert_eq!(vendor.sent(expected.len()).await, expected, "one live: {live}");
            assert_eq!(keeping.access().as_deref(), Some("at-kept"), "its removal's to let go");
        }
    }

    /// A sign-in no one revokes (its server named nowhere to) starts no task to
    /// revoke it, alone or beside one that is.
    #[tokio::test]
    async fn nothing_is_done_for_a_sign_in_that_is_not_revoked() {
        let keeping = Keeping::new("not-revoked", CapabilityTier::Standard, CapabilityTier::Standard).await;
        let (way, vendor) = (&keeping.hub.way, Arc::new(Revokes::default()));
        way.remote_mcp_oauth.set_transport(vendor.clone());
        let profile: IntegrationProfileId = keeping.flow.profile_id.parse().unwrap();
        let unnamed = || keeping.token("at-unnamed", &["read"]);
        assert!(revoking_or_left(way, &profile, vec![]).is_none());
        assert!(revoking_or_left(way, &profile, vec![unnamed()]).is_none());
        revoking_or_left(way, &profile, vec![unnamed(), revocable("old", AS_KEPT)]).expect("one is").await.unwrap();
        assert_eq!(vendor.sent(2).await, both("old"));
    }

    /// One update that names a level and takes the profile off its machine,
    /// whose caller goes (its line closed) before it is made: the move is
    /// settled all the same, its sign-in let go and revoked. Settled with the
    /// level's turn over: that comes after the sign-in's own `turn`, which
    /// settling waits for.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_move_with_a_level_named_is_settled_though_its_caller_goes() {
        let keeping = Keeping::new("level-moved-caller-gone", CapabilityTier::Standard, CapabilityTier::Standard).await;
        let (way, vendor) = (keeping.hub.way.clone(), keeping.brokered(Broker::default()));
        let _machine = keeping.pinned().await;
        keeping.store().save(&keeping.key, &keeping.of_company("at-kept", "1", false), 1).unwrap();
        let ((reached, under_way), (go_on, may_go)) = (tokio::sync::oneshot::channel(), tokio::sync::oneshot::channel::<()>());
        at(&way, Seam::Narrow, Meanwhile::Wait(Box::pin(async move {
            reached.send(()).unwrap();
            may_go.await.unwrap();
        })));
        let change = Envelope::new("move", Actor::Member { member: keeping.flow.member.clone() }, update(&keeping.flow.profile_id, json!({ "capability_tier": "standard", "clear": ["node"] })));
        let asked = tokio::spawn({
            let way = way.clone();
            async move { way.apply(change).await }
        });
        soon(under_way, "in its level's turn").await.unwrap();
        asked.abort();
        assert!(asked.await.unwrap_err().is_cancelled());
        let turn = way.remote_mcp_oauth.cli.turn(&keeping.key);
        let another = turn.lock().await;
        assert!(go_on.send(()).is_ok(), "under way still, its caller gone");

        drop(soon(way.remote_mcp_oauth.level_turn(&keeping.key).lock_owned(), "its level's turn over").await);
        assert_eq!((keeping.row().await.node_id, keeping.access().as_deref()), (None, Some("at-kept")), "moved, and not settled yet");
        drop(another);
        assert_eq!(vendor.revoked(1).await, ["rt of at-kept"]);
        let row = keeping.row().await;
        assert_eq!((keeping.access(), row.capability_tier, row.auth_state), (None, CapabilityTier::Standard, ProfileAuthState::Expired));
    }

    /// A profile taken off its machine, given another slug or removed, whose
    /// caller goes (its line closed) once the record made it: seen to its end
    /// all the same. What it left under its old slug is wiped off its machine,
    /// and a sign-in that does not go with it is let go and revoked.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_move_a_new_slug_and_a_removal_are_settled_though_their_caller_goes() {
        for case in ["moved", "renamed", "removed"] {
            let keeping = Keeping::new(&format!("caller-gone-{case}"), CapabilityTier::Standard, CapabilityTier::Standard).await;
            let (way, vendor) = (keeping.hub.way.clone(), keeping.brokered(Broker::default()));
            let mut machine = keeping.pinned().await;
            keeping.store().save(&keeping.key, &keeping.of_company("at-kept", "1", false), 1).unwrap();
            let profile = &keeping.flow.profile_id;
            let command = match case {
                "moved" => update(profile, json!({ "clear": ["node"] })),
                "renamed" => update(profile, json!({ "slug": "operations" })),
                _ => serde_json::from_value(json!({ "name": "integration.profile_remove", "args": { "profile": profile } })).unwrap(),
            };
            caller_gone(&way, &keeping.flow.member, Seam::Made, command).await;

            if case != "moved" {
                let wiped = async {
                    loop {
                        let order = order(&mut machine, 30_000).await.expect("a wipe");
                        if let IntegrationOp::ProfileWipe { profile, .. } = order.op {
                            return profile;
                        }
                    }
                };
                assert_eq!(soon(wiped, case).await, "work", "{case}");
            }
            let gone = case != "renamed";
            let revoked: &[&str] = if gone { &["rt of at-kept"] } else { &[] };
            assert_eq!(vendor.revoked(revoked.len()).await, revoked, "{case}");
            assert_eq!(keeping.access().as_deref(), (!gone).then_some("at-kept"), "{case}");
        }
    }

    /// A move or a new slug whose profile, or what it leaves, does not read just
    /// before it is refused, with nothing changed: never made with the sign-in
    /// left where it was, or what is under the old slug known to nobody. Made
    /// once they read.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_move_or_a_new_slug_is_refused_where_what_it_leaves_does_not_read() {
        let keeping = Keeping::new("move-unread", CapabilityTier::Standard, CapabilityTier::Standard).await;
        let (way, vendor) = (&keeping.hub.way, keeping.brokered(Broker::default()));
        let _machine = keeping.pinned().await;
        keeping.store().save(&keeping.key, &keeping.of_company("at-kept", "1", false), 1).unwrap();
        let path = keeping.hub.config.record_path();
        let change = |id: &str, args: Value| way.apply(Envelope::new(id, Actor::Member { member: keeping.flow.member.clone() }, update(&keeping.flow.profile_id, args)));
        let (away, renamed) = (json!({ "clear": ["node"] }), json!({ "slug": "operations" }));
        let connection = keeping.hub.record.read(|store| store.all::<IntegrationConnectionRow>()).await.unwrap().into_iter().find(|row| row.integration_id == "zoho-cliq").unwrap().id;

        let before = keeping.row().await;
        in_keys(&path, "UPDATE r_integration_connection SET body = '~' || body");
        for moving in [Moving::Profile(before.id.clone()), Moving::Connection(connection.clone())] {
            assert!(matches!(may_move(way, moving).await, Err(Rejected::Failed { .. })));
        }
        assert!(matches!(crate::integrations::renaming(way, &update(&keeping.flow.profile_id, renamed.clone())).await, Err(Rejected::Failed { .. })));
        for (id, args) in [("away-unread", &away), ("renamed-unread", &renamed)] {
            let said = change(id, args.clone()).await;
            assert!(matches!(said, Err(Rejected::Failed { .. })), "{id}: {said:?}");
        }
        in_keys(&path, "UPDATE r_integration_connection SET body = substr(body, 2)");
        let row = keeping.row().await;
        assert_eq!((row.rev, row.slug.as_str(), row.node_id.as_ref(), keeping.access().as_deref()), (before.rev, "work", Some(&keeping.flow.node), Some("at-kept")));
        assert_eq!(vendor.revoked(0).await, Vec::<String>::new());

        // No update of a slug: nothing is read for one.
        assert!(crate::integrations::renaming(way, &update(&keeping.flow.profile_id, away.clone())).await.is_ok_and(|left| left.is_empty()));
        change("renamed", renamed).await.unwrap();
        change("away", away).await.unwrap();
        assert_eq!((keeping.row().await.slug.as_str(), keeping.access()), ("operations", None));
        assert_eq!(vendor.revoked(1).await, ["rt of at-kept"]);
    }

    /// A profile signed in before the hub kept its list of machines, moved or
    /// given another slug where that list cannot be written: refused, with
    /// nothing changed, as nothing could take its sign-in back from the machine
    /// it would leave. Made once it can.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_move_is_refused_where_its_sign_in_cannot_be_noted() {
        let keeping = Keeping::new("move-unnoted", CapabilityTier::Standard, CapabilityTier::Standard).await;
        let (way, vendor) = (&keeping.hub.way, keeping.brokered(Broker::default()));
        let mut machine = keeping.pinned().await;
        keeping.store().save(&keeping.key, &keeping.of_company("at-kept", "1", false), 1).unwrap();
        assert!(keeping.noted().is_empty(), "the premise: signed in before the list was");
        let path = keeping.hub.config.keys_path();
        in_keys(&path, &format!("CREATE TRIGGER unnoted BEFORE INSERT ON secret WHEN NEW.name = '{}' BEGIN SELECT RAISE(ABORT, 'unnoted'); END", handed::LEDGER));
        let change = |id: &str, args: Value| way.apply(Envelope::new(id, Actor::Member { member: keeping.flow.member.clone() }, update(&keeping.flow.profile_id, args)));

        let before = keeping.row().await;
        for (id, args) in [("away", json!({ "clear": ["node"] })), ("renamed", json!({ "slug": "operations" })), ("away-with-a-level", json!({ "clear": ["node"], "capability_tier": "standard" }))] {
            let said = change(id, args).await;
            assert!(matches!(&said, Err(Rejected::Failed { error }) if error.contains("could not be noted")), "{id}: {said:?}");
        }
        assert_eq!((keeping.row().await.rev, keeping.access().as_deref(), keeping.noted()), (before.rev, Some("at-kept"), vec![]));
        assert_eq!(vendor.revoked(0).await, Vec::<String>::new());

        in_keys(&path, "DROP TRIGGER unnoted");
        change("away-again", json!({ "clear": ["node"] })).await.unwrap();
        assert_eq!((keeping.row().await.node_id, keeping.access()), (None, None));
        assert_eq!(vendor.revoked(1).await, ["rt of at-kept"]);
        let back = order(&mut machine, 10_000).await.expect("taken back from the machine it left");
        assert_eq!(back.op, IntegrationOp::ProfileSecretClear { integration_id: "zoho-cliq".into(), profile: "work".into(), keys: v(&[TOKEN_ENV]) });
    }

    /// What a removed profile left signed in and handed to its machine, let go
    /// as the hub starts: revoked, and taken back from that machine.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_a_removed_profile_left_on_a_machine_is_taken_back_at_a_start() {
        let keeping = Keeping::new("swept-machine", CapabilityTier::Standard, CapabilityTier::Standard).await;
        let (way, vendor) = (keeping.hub.way.clone(), keeping.brokered(Broker::default()));
        let mut machine = keeping.pinned().await;
        keeping.store().save(&keeping.key, &keeping.of_company("at-old", "1", false), 1).unwrap();
        let spot = Spot { integration: "zoho-cliq".into(), slug: "work".into(), node: keeping.flow.node.clone() };
        let to = Handing { spot, envs: v(&[TOKEN_ENV]), profile: keeping.flow.profile_id.clone(), provider: keeping.row().await.provider };
        way.remote_mcp_oauth.cli.ledger.change(&way.keys, 1, |all| to.entries().iter().for_each(|one| handed::note(all, one))).unwrap();
        removed_alone(&way, &keeping.flow.member, &keeping.key).await;
        assert_eq!((keeping.access().as_deref(), keeping.noted()), (Some("at-old"), vec![(false, true)]), "left by its removal");

        crate::remote_mcp_oauth::sweep_removed_profiles(&way, crate::remote_mcp_oauth::own_sign_ins(&way)).await;
        assert_eq!((keeping.access(), keeping.noted()), (None, vec![(true, false)]), "owed back");
        assert_eq!(vendor.revoked(1).await, ["rt of at-old"]);
        let back = order(&mut machine, 10_000).await.expect("asked for");
        assert_eq!(back.op, IntegrationOp::ProfileSecretClear { integration_id: "zoho-cliq".into(), profile: "work".into(), keys: v(&[TOKEN_ENV]) });
        done(&machine, back);
        soon(async { while !keeping.noted().is_empty() { tokio::time::sleep(Duration::from_millis(5)).await } }, "given back").await;
    }

    /// A brokered sign-in a removed profile left is let go as the hub starts,
    /// and not revoked while a live profile is signed in to the same company,
    /// or that cannot be told: the vendor may end both. Beside one to another
    /// company, or only another removed profile's, it is; and a removal as it is
    /// asked for revokes it all the same.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_a_removed_profile_left_never_ends_a_live_sign_in_to_its_company_at_a_start() {
        for (case, revoked) in [("same", vec![]), ("untold", vec![]), ("another", vec!["rt of at-old"]), ("both-removed", vec!["rt of at-beside", "rt of at-old"]), ("asked-for", vec!["rt of at-old"])] {
            let keeping = Keeping::new(&format!("swept-company-{case}"), CapabilityTier::Standard, CapabilityTier::Standard).await;
            let (way, member, vendor) = (keeping.hub.way.clone(), keeping.flow.member.clone(), keeping.brokered(Broker::default()));
            keeping.store().save(&keeping.key, &keeping.of_company("at-old", "1", false), 1).unwrap();
            let beside = another_profile(&way, &member, "zoho-cliq").await;
            let company = if matches!(case, "another" | "untold") { "2" } else { "1" };
            keeping.store().save(&beside, &keeping.of_company("at-beside", company, false), 1).unwrap();
            if case == "asked-for" {
                let remove = json!({ "name": "integration.profile_remove", "args": { "profile": keeping.flow.profile_id } });
                way.apply(Envelope::new("remove", Actor::Member { member }, serde_json::from_value::<Command>(remove).unwrap())).await.unwrap();
            } else {
                removed_alone(&way, &member, &keeping.key).await;
                if case == "both-removed" {
                    removed_alone(&way, &member, &beside).await;
                }
                if case == "untold" {
                    in_keys(&keeping.hub.config.keys_path(), &format!("UPDATE secret SET value = substr(value, 1, 20) WHERE name = '{beside}'"));
                }
                crate::remote_mcp_oauth::sweep_removed_profiles(&way, crate::remote_mcp_oauth::own_sign_ins(&way)).await;
            }
            assert_eq!(vendor.revoked(revoked.len()).await, revoked, "{case}");
            assert_eq!([&keeping.key, &beside].map(|key| keeping.store().holds(key)), [false, case != "both-removed"], "{case}");
        }
    }

    /// What a start of the hub could not let go of there and then, or left to the
    /// refresher, is let go later, and is no more revoked beside a live sign-in
    /// to its company, or where that cannot be told, than at that start
    /// ("start": the key store fails for a moment; "soon" and "settled": each
    /// that looks again, by itself). Alone, it is.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_is_let_go_late_never_ends_a_live_sign_in_to_its_company() {
        for (site, case) in ["start", "soon", "settled"].into_iter().flat_map(|site| ["same", "untold", "another"].map(|case| (site, case))) {
            let name = format!("{site}-{case}");
            let keeping = Keeping::new(&format!("late-company-{name}"), CapabilityTier::Standard, CapabilityTier::Standard).await;
            let (way, member, vendor) = (keeping.hub.way.clone(), keeping.flow.member.clone(), keeping.brokered(Broker::default()));
            let (path, store) = (keeping.hub.config.keys_path(), keeping.store());
            store.save(&keeping.key, &keeping.of_company("at-old", "1", false), 1).unwrap();
            let beside = another_profile(&way, &member, "zoho-cliq").await;
            store.save(&beside, &keeping.of_company("at-beside", if case == "same" { "1" } else { "2" }, false), 1).unwrap();
            removed_alone(&way, &member, &keeping.key).await;
            if case == "untold" {
                in_keys(&path, &format!("UPDATE secret SET value = substr(value, 1, 20) WHERE name = '{beside}'"));
            }
            let revoked = if case == "another" { vec!["rt of at-old"] } else { vec![] };

            let turn = way.remote_mcp_oauth.cli.turn(&keeping.key);
            match site {
                "start" => {
                    let under_way = turn.lock().await;
                    in_keys(&path, &never_let_go(&keeping.key));
                    crate::remote_mcp_oauth::sweep_removed_profiles(&way, crate::remote_mcp_oauth::own_sign_ins(&way)).await;
                    assert_eq!(vendor.revoked(revoked.len()).await, revoked, "{name}: at the start");
                    assert!(store.holds(&keeping.key), "{name}: not let go of yet");
                    in_keys(&path, "DROP TRIGGER stuck");
                    drop(under_way);
                }
                "soon" => let_go_soon(&way, &keeping.key, true),
                _ => {
                    let spot = Spot { integration: "zoho-cliq".into(), slug: "work".into(), node: keeping.flow.node.clone() };
                    let kept = Handing { spot, envs: v(&[TOKEN_ENV]), profile: keeping.flow.profile_id.clone(), provider: None };
                    settle_gone(&way, &kept.entries()[0]).await;
                }
            }
            soon(async { while store.holds(&keeping.key) { tokio::time::sleep(Duration::from_millis(5)).await } }, &name).await;
            assert_eq!(vendor.revoked(revoked.len()).await, revoked, "{name}");
            assert!(store.holds(&beside), "{name}");
        }
    }

    /// A removal the member asks for revokes what it lets go, and what was kept
    /// again under its profile by what was under way, though a live profile is
    /// signed in to the same company.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_removal_asked_for_revokes_what_is_kept_again_beside_its_company() {
        let keeping = Keeping::new("asked-company-again", CapabilityTier::Standard, CapabilityTier::Standard).await;
        let (way, member, vendor) = (keeping.hub.way.clone(), keeping.flow.member.clone(), keeping.brokered(Broker::default()));
        let store = keeping.store();
        store.save(&keeping.key, &keeping.of_company("at-old", "1", false), 1).unwrap();
        let beside = another_profile(&way, &member, "zoho-cliq").await;
        store.save(&beside, &keeping.of_company("at-beside", "1", false), 1).unwrap();

        let turn = way.remote_mcp_oauth.cli.turn(&keeping.key);
        let under_way = turn.lock().await;
        let remove = json!({ "name": "integration.profile_remove", "args": { "profile": keeping.flow.profile_id } });
        way.apply(Envelope::new("remove", Actor::Member { member }, serde_json::from_value::<Command>(remove).unwrap())).await.unwrap();
        assert_eq!((keeping.access(), vendor.revoked(1).await), (None, vec!["rt of at-old".to_owned()]));
        store.save(&keeping.key, &keeping.of_company("at-again", "1", false), 1).unwrap();
        drop(under_way);
        assert_eq!(vendor.revoked(2).await, ["rt of at-again", "rt of at-old"]);
        assert_eq!((keeping.access(), store.holds(&beside)), (None, true));
    }

    /// One to the same company kept once a sign-in was let go late, and before
    /// its vendor is told: told nothing, at its first try as at any other. One
    /// let go as the member asks for it is told all the same.
    #[tokio::test]
    async fn a_sign_in_kept_before_a_late_revocation_is_sent_holds_it_back() {
        for (late, revoked) in [(true, vec![]), (false, vec!["rt of at-old"])] {
            let keeping = Keeping::new(&format!("late-first-try-{late}"), CapabilityTier::Standard, CapabilityTier::Standard).await;
            let (way, vendor) = (keeping.hub.way.clone(), keeping.brokered(Broker::default()));
            oauth_broker::spawn_revokes(&way, vec![keeping.of_company("at-old", "1", false)], oauth_broker::PassedOver::default(), late);
            // Its task has not run yet on this thread.
            keeping.store().save(&keeping.key, &keeping.of_company("at-new", "1", false), 1).unwrap();
            assert_eq!(vendor.revoked(revoked.len()).await, revoked, "late: {late}");
        }
    }

    /// A revocation let go late holds itself to what is kept as it is sent,
    /// whatever its caller says was kept before: never sent beside a live
    /// sign-in to its company, though that very one is what it was told of, nor
    /// where what is kept does not read. Alone, it is, told of nothing or not.
    /// One the member asked for goes by what it was told.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_late_revocation_goes_by_what_is_kept_whatever_it_is_told() {
        let keeping = Keeping::new("late-told", CapabilityTier::Standard, CapabilityTier::Standard).await;
        let (way, vendor, store) = (&keeping.hub.way, keeping.brokered(Broker::default()), keeping.store());
        let past = oauth_broker::PassedOver::default();
        let revoke = |access: &'static str, there: Option<oauth_broker::KeptTo>, late: bool| {
            let (gone, past) = (keeping.of_company(access, "1", false), &past);
            async move { oauth_broker::revoke(way, &gone, there.as_ref(), past, &[Duration::ZERO; 2], late).await }
        };
        store.save(&keeping.key, &keeping.of_company("at-live", "1", false), 1).unwrap();
        let live = oauth_broker::kept_to(way, &keeping.of_company("at-old", "1", false), &past).unwrap();
        assert_eq!(live.len(), 1);

        for there in [None, Some(Default::default()), Some(live.clone())] {
            let said = revoke("at-old", there.clone(), true).await;
            assert!(said.is_err(), "beside a live one, told of {there:?}: {said:?}");
        }
        assert_eq!(vendor.revoked(0).await, Vec::<String>::new());
        revoke("at-asked", Some(live.clone()), false).await.unwrap();
        assert_eq!(vendor.revoked(1).await, ["rt of at-asked"]);

        in_keys(&keeping.hub.config.keys_path(), &format!("UPDATE secret SET value = substr(value, 1, 20) WHERE name = '{}'", keeping.key));
        for there in [None, Some(Default::default()), Some(live.clone())] {
            let said = revoke("at-old", there.clone(), true).await;
            assert!(said.is_err(), "what is kept does not read, told of {there:?}: {said:?}");
        }
        assert_eq!(vendor.revoked(1).await, ["rt of at-asked"]);

        assert!(store.remove(&keeping.key).unwrap());
        revoke("at-old", None, true).await.unwrap();
        revoke("at-older", Some(live), true).await.unwrap();
        assert_eq!(vendor.revoked(3).await, ["rt of at-asked", "rt of at-old", "rt of at-older"]);
    }

    /// A connection taken off its machine takes the profiles that follow it, a
    /// profile taken off its own is moved alone, and one is given another slug,
    /// though another integration's profile and connection do not read: neither
    /// is any of theirs. Settled past them as well: signed out, revoked, and
    /// asked back from the machine left; what is under an old slug is wiped
    /// there, and one given a new slug alone stays signed in. One of its own
    /// that does not read refuses it, with nothing changed.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_move_is_made_though_another_integrations_rows_do_not_read() {
        for how in ["connection", "profile", "renamed", "renamed-away"] {
            let renames = how.starts_with("renamed");
            let keeping = Keeping::new(&format!("moves-past-{how}"), CapabilityTier::Standard, CapabilityTier::Standard).await;
            let (way, member, vendor) = (&keeping.hub.way, &keeping.flow.member, keeping.brokered(Broker::default()));
            let mut machine = keeping.pinned().await;
            let connections = keeping.hub.record.read(|store| store.all::<IntegrationConnectionRow>()).await.unwrap();
            let connection = connections.into_iter().find(|row| row.integration_id == "zoho-cliq").unwrap().id;
            let connection_moved = |to: Value| -> Command {
                let mut args = json!({ "connection": connection });
                args.as_object_mut().unwrap().extend(to.as_object().unwrap().clone());
                serde_json::from_value(json!({ "name": "integration.update", "args": args })).unwrap()
            };
            let unpinned = || update(&keeping.flow.profile_id, json!({ "clear": ["node"] }));
            let away = || match how {
                "connection" => connection_moved(json!({ "clear": ["default_node"] })),
                "renamed" => update(&keeping.flow.profile_id, json!({ "slug": "operations" })),
                "renamed-away" => update(&keeping.flow.profile_id, json!({ "slug": "operations", "clear": ["node"] })),
                _ => unpinned(),
            };
            if how == "connection" {
                // On its connection's machine, not one of its own.
                for (id, command) in [("follows", unpinned()), ("there", connection_moved(json!({ "default_node": keeping.flow.node })))] {
                    keeping.hub.record.apply(Envelope::new(id, Actor::Member { member: member.clone() }, command)).await.unwrap_or_else(|why| panic!("{id}: {why:?}"));
                }
            }
            keeping.store().save(&keeping.key, &keeping.of_company("at-kept", "1", false), 1).unwrap();
            another_profile(way, member, "better-stack").await;
            let path = keeping.hub.config.record_path();
            let spoil = |table: &str, integration: &str| in_one_row(&path, &format!("UPDATE {table} SET body = '~' || body WHERE integration_id = '{integration}'"));
            let mend = |table: &str, integration: &str| in_one_row(&path, &format!("UPDATE {table} SET body = substr(body, 2) WHERE integration_id = '{integration}'"));
            let change = |id: String| way.apply(Envelope::new(id, Actor::Member { member: member.clone() }, away()));
            const ROWS: [&str; 2] = ["r_integration_profile", "r_integration_connection"];

            let before = keeping.row().await;
            for table in ROWS {
                spoil(table, "zoho-cliq");
                // What is marked unchecked before (`mark_moves_unchecked`) may
                // refuse it first: this refuses it by itself.
                assert!(matches!(may_move(way, moving(&away()).unwrap()).await, Err(Rejected::Failed { .. })), "{how}: its own {table}");
                // So does reading what is under its old slug, by itself.
                assert!(!renames || matches!(crate::integrations::renaming(way, &away()).await, Err(Rejected::Failed { .. })), "{how}: its own {table}, under its old slug");
                let said = change(format!("away-unread-{table}")).await;
                mend(table, "zoho-cliq");
                assert!(matches!(said, Err(Rejected::Failed { .. })), "{how}: its own {table}: {said:?}");
            }
            let row = keeping.row().await;
            assert_eq!((row.rev, row.slug.as_str(), row.auth_state, keeping.access().as_deref()), (before.rev, "work", before.auth_state, Some("at-kept")), "{how}");
            assert_eq!(vendor.revoked(0).await, Vec::<String>::new(), "{how}");
            assert!(order(&mut machine, 300).await.is_none(), "{how}: nothing is asked back yet");
            assert!(!way.files().unwrap().wipes_pending_of(&keeping.flow.node, "zoho-cliq"), "{how}: nor is anything to be wiped");

            ROWS.iter().for_each(|table| spoil(table, "better-stack"));
            let said = change("away".into()).await;
            assert!(matches!(&said, Ok(applied) if matches!(applied.output, Output::Done)), "{how}: {said:?}");
            let row = keeping.row().await;
            assert_eq!(row.slug, if renames { "operations" } else { "work" }, "{how}");
            if how == "renamed" {
                assert_eq!(vendor.revoked(0).await, Vec::<String>::new(), "{how}");
                assert_eq!((keeping.access().as_deref(), row.auth_state), (Some("at-kept"), before.auth_state), "{how}: still on its machine, so signed in still");
            } else {
                assert_eq!(vendor.revoked(1).await, ["rt of at-kept"], "{how}");
                assert_eq!((keeping.access(), row.auth_state), (None, ProfileAuthState::Expired), "{how}: signed out of the machine it left");
            }
            let back = order(&mut machine, 30_000).await.expect("asked back");
            let (integration_id, profile) = ("zoho-cliq".into(), "work".into());
            // Under an old slug all of it goes, its secrets among it.
            let asked = if renames { IntegrationOp::ProfileWipe { integration_id, profile } } else { IntegrationOp::ProfileSecretClear { integration_id, profile, keys: v(&[TOKEN_ENV]) } };
            assert_eq!(back.op, asked, "{how}");
        }
    }

    /// A sign-in let go under its `turn` whose caller goes as what else is kept
    /// is read: revoked all the same.
    #[tokio::test]
    async fn what_is_let_go_is_revoked_though_its_caller_goes() {
        let keeping = Keeping::new("let-go-caller-gone", CapabilityTier::Standard, CapabilityTier::Standard).await;
        let (way, vendor) = (keeping.hub.way.clone(), keeping.brokered(Broker::default()));
        let profile: IntegrationProfileId = keeping.flow.profile_id.parse().unwrap();
        {
            // Asked once, and dropped: its task has not run yet on this thread.
            let mut going = std::pin::pin!(revoke_or_leave_in_turn(&way, &profile, vec![keeping.of_company("at-old", "1", false)]));
            assert!(futures_util::poll!(going.as_mut()).is_pending());
        }
        assert_eq!(vendor.revoked(1).await, ["rt of at-old"]);
    }

    /// A sign-in out for a moment, by a lowering that is then refused,
    /// as it is read, just before its machine is handed it or while it is: the
    /// use waits for that turn, and never says it was signed out, takes it back
    /// or hands it over twice. The same where another lowering waits behind it
    /// (`queued`), to take it out again as soon as it was read: it is read
    /// again in that very turn, not once it is over.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_refused_lowering_never_signs_out_a_sign_in_as_it_is_handed_over() {
        for when in ["read", "queued", "before", "during"] {
            let keeping = Keeping::new(&format!("out-a-moment-{when}"), CapabilityTier::Standard, CapabilityTier::Standard).await;
            let (way, store) = (keeping.hub.way.clone(), keeping.store());
            let mut machine = keeping.machine();
            keeping.brokered(Broker { rotates: true, ..Broker::default() });
            store.save(&keeping.key, &keeping.of_company("at-kept", "1", when == "before"), 1).unwrap();
            // The lowering's turn, the sign-in let go in it.
            let taken_out = {
                let (level_turn, store, key) = (way.remote_mcp_oauth.level_turn(&keeping.key), store.clone(), keeping.key.clone());
                move || {
                    let turn = level_turn.try_lock_owned().unwrap();
                    let (kept, _) = store.load(&key).unwrap();
                    assert!(store.remove(&key).unwrap());
                    (turn, kept)
                }
            };
            // The use in line for the lowering's turn, and again for the next's.
            let (waits, waits_again) = (told_in_line(&way), told_in_line(&way));
            let (told, mut in_turn) = tokio::sync::oneshot::channel();
            let level_turn = way.remote_mcp_oauth.level_turn(&keeping.key);
            at(&way, Seam::Again, Meanwhile::Do(Box::new(move |_| {
                let held = level_turn.try_lock().is_err();
                told.send(held).unwrap();
            })));
            let (using, (turn, kept)) = match when {
                "read" | "queued" => {
                    let out = taken_out();
                    (keeping.freshening().await, out)
                }
                "before" => {
                    let (told, out) = tokio::sync::oneshot::channel();
                    at(&way, Seam::Renewed, Meanwhile::Do(Box::new(move |_| assert!(told.send(taken_out()).is_ok()))));
                    let using = keeping.freshening().await;
                    (using, out.await.unwrap())
                }
                _ => {
                    let using = keeping.freshening().await;
                    let handed = order(&mut machine, 10_000).await.expect("handed over");
                    let out = taken_out();
                    done(&machine, handed);
                    (using, out)
                }
            };
            soon(waits, when).await.unwrap();
            assert!(order(&mut machine, 100).await.is_none() && !using.is_finished(), "{when}: its turn has not come");
            let next = if when == "queued" {
                let (level_turn, store, key) = (way.remote_mcp_oauth.level_turn(&keeping.key), store.clone(), keeping.key.clone());
                let (told, behind) = tokio::sync::oneshot::channel();
                let next = tokio::spawn(async move {
                    let _turn = in_line(level_turn.lock_owned(), async { told.send(()).unwrap() }).await;
                    let (kept, _) = store.load(&key).unwrap();
                    assert!(store.remove(&key).unwrap());
                    // Out until the use, which read it before, asks once more
                    // whether it is kept.
                    soon(waits_again, "the use, behind the next lowering").await.unwrap();
                    store.save(&key, &kept, 1).unwrap();
                });
                soon(behind, "the next lowering, behind the use").await.unwrap();
                Some(next)
            } else {
                None
            };
            let payload = handed_over(TOKEN_ENV, OauthTokenFormat::AccessToken, &kept).unwrap();
            store.save(&keeping.key, &kept, 1).unwrap();
            drop(turn);
            if let Some(next) = next {
                next.await.unwrap();
            }
            if when != "during" {
                let handed = order(&mut machine, 10_000).await.expect("handed over");
                assert_eq!(handed.op, IntegrationOp::ProfileSecretSet { integration_id: "zoho-cliq".into(), profile: "work".into(), secrets: SecretMap(payload), forge_hosts: Vec::new() }, "{when}");
                done(&machine, handed);
            }
            assert_eq!(using.await.unwrap(), Ok(()), "{when}");
            assert_eq!(in_turn.try_recv().ok(), matches!(when, "read" | "queued").then_some(true), "{when}: read again in the level's turn, where it was out");
            assert_eq!(keeping.freshening().await.await.unwrap(), Ok(()), "{when}: used again");
            assert!(order(&mut machine, 200).await.is_none(), "{when}: neither taken back nor handed over again");
        }
    }

    /// A sign-in let go by a lowering while its machine is handed it:
    /// what is owed is noted in the lowering's turn, and asked for once, by
    /// whichever comes first.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_lowering_as_a_sign_in_is_handed_over_asks_for_it_once() {
        let keeping = Keeping::new("asked-once", CapabilityTier::Standard, CapabilityTier::Standard).await;
        let way = keeping.hub.way.clone();
        let mut machine = keeping.pinned().await;
        keeping.store().save(&keeping.key, &keeping.token("at-kept", &["read", "write"]), 1).unwrap();
        let using = keeping.freshening().await;
        let handed = order(&mut machine, 10_000).await.expect("handed over");

        let ((reached, taken_out), (go_on, lowered)) = (tokio::sync::oneshot::channel(), tokio::sync::oneshot::channel::<()>());
        at(
            &way,
            Seam::Narrow,
            Meanwhile::Wait(Box::pin(async move {
                reached.send(()).unwrap();
                lowered.await.unwrap();
            })),
        );
        let lowering = keeping.lowering("lower");
        taken_out.await.unwrap();
        assert_eq!(keeping.access(), None, "let go, its level not lowered yet");
        done(&machine, handed);
        assert!(order(&mut machine, 300).await.is_none() && !using.is_finished(), "never asked for before it is noted as owed");
        go_on.send(()).unwrap();

        let back = order(&mut machine, 10_000).await.expect("asked for");
        assert_eq!(back.op, IntegrationOp::ProfileSecretClear { integration_id: "zoho-cliq".into(), profile: "work".into(), keys: v(&[TOKEN_ENV]) });
        done(&machine, back);
        assert!(order(&mut machine, 500).await.is_none(), "once");
        lowering.await.unwrap().unwrap();
        let why = using.await.unwrap().unwrap_err();
        assert!(why.contains("signed out meanwhile"), "{why}");
        assert!(way.remote_mcp_oauth.cli.ledger.read(&way.keys).unwrap().is_empty(), "nothing owed any more");
    }

    /// The refresher, as a lowering has a sign-in out for a moment: it waits
    /// for that turn, and one kept again, the lowering refused, is neither
    /// taken back from its machine nor owed. One let go for good is, once: by
    /// a lowering made, by a hub stopped halfway, or with its profile.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_refresher_never_takes_back_a_sign_in_a_refused_lowering_has_out() {
        for name in ["refused", "lowered", "halfway", "removed"] {
            let keeping = Keeping::new(&format!("refresher-{name}"), CapabilityTier::Standard, CapabilityTier::Standard).await;
            let (way, id, me) = (keeping.hub.way.clone(), keeping.flow.profile_id.clone(), Actor::Member { member: keeping.flow.member.clone() });
            let mut machine = keeping.pinned().await;
            keeping.store().save(&keeping.key, &keeping.token("at-kept", &["read", "write"]), 1).unwrap();
            let using = keeping.freshening().await;
            let handed = order(&mut machine, 30_000).await.expect("handed over");
            done(&machine, handed);
            assert_eq!(using.await.unwrap(), Ok(()));
            assert_eq!(keeping.noted(), [(false, true)], "{name}");

            let refreshing = |way: Arc<WayIn>| tokio::spawn(async move { refresh_all(&way).await });
            let (refreshing, lowering) = match name {
                "refused" | "lowered" => {
                    let ((reached, taken_out), (go_on, answered)) = (tokio::sync::oneshot::channel(), tokio::sync::oneshot::channel::<()>());
                    at(
                        &way,
                        Seam::Narrow,
                        Meanwhile::Wait(Box::pin(async move {
                            reached.send(()).unwrap();
                            answered.await.unwrap();
                        })),
                    );
                    let mut lower = Envelope::new("lower", me.clone(), update(&id, json!({ "capability_tier": "read_only" })));
                    lower.expect = vec![pill_proto::Expect { row: pill_proto::RowRef::new(pill_proto::RowKind::IntegrationProfile, &id), rev: keeping.row().await.rev }];
                    let lowering = tokio::spawn({
                        let way = way.clone();
                        async move { way.apply(lower).await }
                    });
                    soon(taken_out, name).await.unwrap();
                    assert_eq!(keeping.access(), None, "{name}: out for a moment");
                    let waits = told_in_line(&way);
                    let refreshing = refreshing(way.clone());
                    soon(waits, name).await.unwrap();
                    assert!(order(&mut machine, 100).await.is_none() && !refreshing.is_finished(), "{name}: its turn has not come");
                    assert_eq!(keeping.noted(), [(false, true)], "{name}: not known yet");
                    if name == "refused" {
                        keeping.hub.record.apply(Envelope::new("rename", me, update(&id, json!({ "name": "Operations" })))).await.unwrap();
                    }
                    go_on.send(()).unwrap();
                    (refreshing, Some(lowering))
                }
                "halfway" => {
                    assert!(keeping.store().remove(&keeping.key).unwrap());
                    (refreshing(way.clone()), None)
                }
                _ => {
                    let removal: Command = serde_json::from_value(json!({ "name": "integration.profile_remove", "args": { "profile": id } })).unwrap();
                    keeping.hub.record.apply(Envelope::new("remove", me, removal)).await.unwrap();
                    (refreshing(way.clone()), None)
                }
            };
            if name != "refused" {
                let back = order(&mut machine, 30_000).await.expect("asked for");
                assert_eq!(back.op, IntegrationOp::ProfileSecretClear { integration_id: "zoho-cliq".into(), profile: "work".into(), keys: v(&[TOKEN_ENV]) }, "{name}");
                done(&machine, back);
            }
            soon(refreshing, name).await.unwrap();
            if let Some(lowering) = lowering {
                assert_eq!(soon(lowering, name).await.unwrap().is_err(), name == "refused", "{name}");
            }
            assert!(order(&mut machine, 300).await.is_none(), "{name}: nothing more");
            let kept = name == "refused";
            assert_eq!(keeping.access().as_deref(), kept.then_some("at-kept"), "{name}");
            assert_eq!(keeping.noted(), if kept { vec![(false, true)] } else { vec![] }, "{name}");
            assert_eq!(way.remote_mcp_oauth.cli.was_handed_any(&keeping.key, &keeping.flow.node), kept, "{name}: what it was handed is known still");
        }
    }

    /// The refresher on a copy of the hub a move left: what a machine holds
    /// and owes is the hub's it moved to, so nothing is asked of it and the
    /// list stays as the move left it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_refresher_asks_nothing_of_a_machine_once_its_hub_moved() {
        for demoted in [true, false] {
            let keeping = Keeping::new(&format!("refresher-moved-{demoted}"), CapabilityTier::Standard, CapabilityTier::Standard).await;
            let way = keeping.hub.way.clone();
            let mut machine = keeping.pinned().await;
            let spot = Spot { integration: "zoho-cliq".into(), slug: "work".into(), node: keeping.flow.node.clone() };
            let to = Handing { spot, envs: v(&[TOKEN_ENV]), profile: keeping.flow.profile_id.clone(), provider: None };
            way.remote_mcp_oauth.cli.ledger.change(&way.keys, 1, |all| to.entries().iter().for_each(|one| handed::note(all, one))).unwrap();
            owe(&way, "zoho-cliq", &keeping.flow.profile_id, &[]);
            let owed = keeping.noted();
            assert!(owed.iter().any(|(owed, _)| *owed), "the premise: {owed:?}");
            if demoted {
                let moving = json!({ "name": "workspace.move_hub", "args": { "dest": { "kind": "new", "mode": "standalone" }, "digest": format!("sha256:{}", "ab".repeat(32)) } });
                keeping.hub.record.apply(Envelope::new("move", Actor::Member { member: keeping.flow.member.clone() }, serde_json::from_value(moving).unwrap())).await.unwrap();
                let moved = pill_proto::command::HubDemoted { to: "another machine".into(), export_id: "exp-1".into() };
                keeping.hub.record.hub("demoted", Command::HubDemoted(moved)).await.unwrap();
            }
            let refreshing = tokio::spawn({
                let way = way.clone();
                async move { refresh_all(&way).await }
            });
            if demoted {
                assert!(order(&mut machine, 500).await.is_none(), "nothing is asked of it");
            } else {
                let back = order(&mut machine, 30_000).await.expect("asked for");
                assert_eq!(back.op, IntegrationOp::ProfileSecretClear { integration_id: "zoho-cliq".into(), profile: "work".into(), keys: v(&[TOKEN_ENV]) });
                done(&machine, back);
            }
            soon(refreshing, "the refresher").await.unwrap();
            assert_eq!(keeping.noted(), if demoted { owed } else { vec![] }, "demoted: {demoted}");
        }
    }

    /// A profile that does not read is left as it is by the refresher, which
    /// waits for no turn of its level to find that out.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_profile_that_does_not_read_is_settled_in_no_turn_of_its_level() {
        let keeping = Keeping::new("unread-settled", CapabilityTier::Standard, CapabilityTier::Standard).await;
        let way = &keeping.hub.way;
        keeping.store().save(&keeping.key, &keeping.token("at-kept", &["read"]), 1).unwrap();
        let spot = Spot { integration: "zoho-cliq".into(), slug: "work".into(), node: keeping.flow.node.clone() };
        let to = Handing { spot, envs: v(&[TOKEN_ENV]), profile: keeping.flow.profile_id.clone(), provider: None };
        way.remote_mcp_oauth.cli.ledger.change(&way.keys, 1, |all| to.entries().iter().for_each(|one| handed::note(all, one))).unwrap();
        let before = keeping.noted();
        let raw = rusqlite::Connection::open(keeping.hub.config.record_path()).unwrap();
        raw.busy_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(raw.execute("UPDATE r_integration_profile SET body = '~' || body WHERE id = ?1", [&keeping.flow.profile_id]).unwrap(), 1);
        assert!(hosted(way, &keeping.flow.profile_id).await.is_err());

        let level_turn = way.remote_mcp_oauth.level_turn(&keeping.key);
        let _another = level_turn.lock().await;
        soon(settle_gone(way, &to.entries()[0]), "in its level's turn").await;
        assert_eq!((keeping.access().as_deref(), keeping.noted()), (Some("at-kept"), before));
    }

    /// A sign-in let go by hand, and another kept and handed over since by what
    /// was under way: that one is not owed, though a lowering that is then
    /// refused has it out as it is looked for.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_sign_in_kept_since_one_was_let_go_is_not_owed_while_a_refused_lowering_has_it_out() {
        let keeping = Keeping::new("let-go-soon", CapabilityTier::Standard, CapabilityTier::Standard).await;
        let (way, store) = (keeping.hub.way.clone(), keeping.store());
        let mut machine = keeping.machine();
        let spot = Spot { integration: "zoho-cliq".into(), slug: "work".into(), node: keeping.flow.node.clone() };
        let to = Handing { spot, envs: v(&[TOKEN_ENV]), profile: keeping.flow.profile_id.clone(), provider: None };
        let note = |settle: bool| {
            let change = |all: &mut Vec<Handed>| {
                to.entries().iter().for_each(|one| handed::note(all, one));
                if settle {
                    settled(all, &to.spot, &BTreeMap::from([(TOKEN_ENV.to_owned(), "at-new".to_owned())]));
                }
            };
            way.remote_mcp_oauth.cli.ledger.change(&way.keys, 1, change).unwrap();
        };
        note(false);
        let turn = way.remote_mcp_oauth.cli.turn(&keeping.key);
        let under_way = turn.lock().await;
        let_go_soon(&way, &keeping.key, false);
        assert_eq!(keeping.noted(), [(true, false)], "the one let go is owed at once");
        note(true);
        let level_turn = way.remote_mcp_oauth.level_turn(&keeping.key);
        let lowering = level_turn.lock().await;
        let waits = told_in_line(&way);
        drop(under_way);
        soon(waits, "in line").await.unwrap();
        store.save(&keeping.key, &keeping.token("at-new", &["read"]), 1).unwrap();
        drop(lowering);
        // Its `turn` over once it has looked.
        drop(soon(turn.lock(), "its turn").await);
        assert!(order(&mut machine, 300).await.is_none(), "never asked for");
        assert_eq!(keeping.noted(), [(false, true)]);
    }

    /// A renewal that keeps its refresh token, its profile lowered meanwhile
    /// with no sign-in of it being finished: the lowering and the renewal each
    /// let one go, and the refresh token they share is revoked once. A rotated
    /// one is revoked as well.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_refresh_token_kept_through_a_renewal_is_revoked_once_with_none_being_finished() {
        for (rotates, revoked) in [(false, vec!["rt of at-spent"]), (true, vec!["rt of at-spent", "rt-renewed"])] {
            let keeping = Keeping::new(&format!("none-finishing-{rotates}"), CapabilityTier::Standard, CapabilityTier::Standard).await;
            let way = keeping.hub.way.clone();
            keeping.store().save(&keeping.key, &keeping.of_company("at-spent", "1", true), 1).unwrap();
            let lower = Envelope::new("lower", Actor::Member { member: keeping.flow.member.clone() }, update(&keeping.flow.profile_id, json!({ "capability_tier": "read_only" })));
            let lands: futures_util::future::BoxFuture<'static, ()> = {
                let way = way.clone();
                Box::pin(async move { drop(way.apply(lower).await.unwrap()) })
            };
            let vendor = keeping.brokered(Broker { rotates, lands: Mutex::new(Some(lands)), ..Broker::default() });
            let why = keeping.freshening().await.await.unwrap().unwrap_err();
            assert!(why.contains("signed out meanwhile"), "{rotates}: {why}");
            assert!(way.remote_mcp_oauth.cli.finishes().is_empty(), "none being finished");
            assert_eq!(vendor.revoked(revoked.len()).await, revoked, "rotated: {rotates}");
        }
    }

    /// A renewed sign-in the key store fails to keep waits for the
    /// profile's level and is kept once more, over the one it renewed as it is
    /// kept by then, or found kept after all. One let go meanwhile is revoked;
    /// never one that may be kept still, where the store does not read.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_renewal_the_key_store_fails_to_keep_is_kept_once_more() {
        for (name, access, revoked) in [("able again", Some("at-renewed"), vec![]), ("put back", Some("at-renewed"), vec![]), ("kept after all", Some("at-renewed"), vec![]), ("let go", None, vec!["rt-renewed"]), ("failing still", Some("at-spent"), vec![]), ("unread", Some("at-spent"), vec![])] {
            let keeping = Keeping::new(&format!("unkept-{}", name.replace(' ', "-")), CapabilityTier::Standard, CapabilityTier::Standard).await;
            let (way, store, key) = (keeping.hub.way.clone(), keeping.store(), keeping.key.clone());
            let spent = keeping.of_company("at-spent", "1", true);
            store.save(&key, &spent, 1).unwrap();
            for (state, reason) in [(ProfileAuthState::Ok, None), (ProfileAuthState::Expired, Some(SIGNED_OUT_REASON))] {
                found(&way, &keeping.flow.profile_id, state, reason).await;
            }
            // With its versions' table away, every save fails and every read
            // still reads; with the secrets' own, neither does.
            let moved = {
                let path = keeping.hub.config.keys_path();
                move |from: &str, to: &str| {
                    let raw = rusqlite::Connection::open(&path).unwrap();
                    raw.busy_timeout(Duration::from_secs(10)).unwrap();
                    raw.execute_batch(&format!("ALTER TABLE {from} RENAME TO {to}")).unwrap();
                }
            };
            let lands: futures_util::future::BoxFuture<'static, ()> = {
                let moved = moved.clone();
                Box::pin(async move { moved("secret_version", "secret_version_away") })
            };
            let vendor = keeping.brokered(Broker { rotates: true, lands: Mutex::new(Some(lands)), ..Broker::default() });
            let level_turn = way.remote_mcp_oauth.level_turn(&key);
            let level = level_turn.lock().await;
            let renewing = keeping.freshening().await;
            tokio::time::sleep(Duration::from_millis(500)).await;
            assert!(!renewing.is_finished(), "{name}: not given up on");
            assert_eq!(keeping.access().as_deref(), Some("at-spent"), "{name}: not kept yet");

            if name == "unread" {
                moved("secret", "secret_away");
            } else if name != "failing still" {
                moved("secret_version_away", "secret_version");
            }
            let mut version = None;
            match name {
                "put back" => {
                    assert!(store.remove(&key).unwrap());
                    store.save(&key, &spent, 1).unwrap();
                }
                "kept after all" => {
                    let renewed = RemoteMcpTokens { access_token: "at-renewed".into(), refresh_token: Some("rt-renewed".into()), expires_at_ms: None, ..spent };
                    version = Some(store.save(&key, &renewed, 1).unwrap());
                }
                "let go" => assert!(store.remove(&key).unwrap()),
                _ => {}
            }
            drop(level);
            let why = renewing.await.unwrap().unwrap_err();
            match name {
                "unread" => moved("secret_away", "secret"),
                "failing still" => moved("secret_version_away", "secret_version"),
                _ => {}
            }
            assert_eq!((why.contains("signed out meanwhile"), why.contains("could not be read")), (name == "let go", name == "unread"), "{name}: {why}");
            assert!(!why.contains("at-") && !why.contains("rt-"), "{name}: {why}");
            assert_eq!(keeping.access().as_deref(), access, "{name}");
            if version.is_some() {
                assert_eq!(keeping.hub.keys.secret_version(&key), version, "{name}: not written again");
            }
            assert_eq!(vendor.revoked(revoked.len()).await, revoked, "{name}");
            let good = access == Some("at-renewed");
            assert_eq!(keeping.row().await.auth_state, if good { ProfileAuthState::Ok } else { ProfileAuthState::Expired }, "{name}");
        }
    }
}
