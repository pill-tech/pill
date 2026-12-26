//! A hosted MCP server's sign-in, run by the hub itself (Bridge 2).
//!
//! The owner signs a `remote_mcp` integration's profile in from Settings →
//! Integrations; no program runs on a machine. Four commands, the owner's
//! alone, never recorded ([`pill_proto::integrations_exec::UNRECORDED_SETUP_COMMANDS`]):
//!
//! - `integration.remote_mcp_oauth_start`: the manifest's way in read
//!   (`remote_mcp_oauth`), the server's sign-in found
//!   ([`crate::remote_mcp::discover`]), the scopes for the level asked
//!   ([`crate::remote_mcp::scopes_to_request`]), a client had (the member's
//!   own with its `{field}` and `{secret}` filled from what the screen sent,
//!   a Client ID Metadata Document, or RFC 7591 registration), and the
//!   browser's address made with PKCE `S256`, a `state` and the RFC 8707
//!   `resource`. Where the browser comes back:
//!   - an address the manifest pins (`remote_mcp_oauth.redirect_uri`, a
//!     loopback one the vendor's app was registered with): `paste`, the
//!     member pastes the address the browser was sent back to;
//!   - else the hub's own `/oauth/remote-mcp/callback` on the origin the
//!     screen is open on ([`callback_redirect`]: loopback `http://`, or any
//!     `https://` host, tailnet ones too): `hub`;
//!   - else (no origin given) the loopback address pasted back
//!     ([`paste_redirect`]): `paste`.
//!
//!   A Client ID Metadata Document's sign-in reads and checks the document
//!   first ([`crate::remote_mcp::fetch_cimd_redirects`]) and holds the
//!   redirect to what it lists ([`cimd_redirect`]): a pinned address must be
//!   listed; the hub's callback is kept where listed; else the sign-in moves
//!   to the pasted loopback address (`paste`) where that is listed; else it
//!   stops, naming the document, before any browser is opened or flow kept.
//!   A registration the server refuses for an address the manifest does not
//!   pin falls back to the pasted loopback address too, then to its
//!   `localhost` form ([`paste_localhost_redirect`], [`dcr_client`]).
//! - `integration.remote_mcp_oauth_poll`: whether the hub's callback kept the
//!   browser's return yet ([`crate::front`] stages it, never more); finished
//!   here and then when it did.
//! - `integration.remote_mcp_oauth_finish`: finished from a pasted address,
//!   or from what the callback kept.
//! - `integration.remote_mcp_oauth_cancel`: the flow forgotten.
//!
//! Finishing ([`trade`], then [`keep`]): the returned address checked
//! ([`crate::remote_mcp::code_from_redirect`]: its `state` and `iss`), the
//! code traded ([`crate::remote_mcp::exchange_code`]), the token's audience
//! held to the server ([`crate::remote_mcp::verify_token_audience`]), a
//! Read-only grant held by scopes refused where the server granted more
//! ([`crate::remote_mcp::GrantedScope::within_required`]), and the server
//! called once with the new token (`initialize`, `tools/list`) before
//! anything is kept: a sign-in the server will not take is never kept, and
//! a sign-in kept before it is left as it was. Then the profile's level
//! (where the sign-in was at another), the sign-in kept sealed in the key
//! store under [`crate::remote_mcp::token_key`], and the profile marked
//! signed in.
//!
//! The callback's `GET` never trades a code nor writes the key store: it
//! only puts the browser's return beside its flow, once; the trade is the
//! owner's own authenticated command. A login CSRF (a stranger's code sent
//! to the owner's browser) finds no flow of its `state`, or finishes only
//! a flow the owner started, under the owner's own PKCE verifier.
//!
//! The flows are kept in memory alone ([`RemoteMcpOauthRegistry`]: at most
//! [`MAX_FLOWS`], each for [`FLOW_TTL`]), never in the record, never in a
//! log; no `Debug` and no error shows a secret, a code, a verifier or a
//! token.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use pill_plugin::integration::{check_remote_mcp_redirect_uri, whole_placeholder, AuthFlow, RuntimeMode, SecretKind, TokenEndpointAuthMethod};
use pill_proto::oauth_page::Returned;
use pill_proto::integrations_exec::{REMOTE_MCP_OAUTH_CANCEL_COMMAND, REMOTE_MCP_OAUTH_FINISH_COMMAND, REMOTE_MCP_OAUTH_POLL_COMMAND, REMOTE_MCP_OAUTH_START_COMMAND};
use pill_proto::{Actor, Applied, CapabilityTier, Command, IntegrationConnectionRow, IntegrationProfileRow, MemberId, Output, ProfileAuthState, Rejected};
use pill_record::SqliteStore;
use serde_json::{json, Value};

use crate::integrations::{Entry, RemoteMcpAuth};
use crate::remote_mcp::{
    discover, exchange_code, mcp_delete, mcp_post, percent_decode, plan_client, register_client, same_origin, scopes_to_request, scrub_text, start_authorization_with_params, verify_token_audience, AuthorizationStart, ClientPlan, GrantedScope, HyperTransport, KeptGrant, McpAuth,
    RegisterError, RemoteMcpTokenStore, RemoteMcpTokens, SharedTransport, TokenClient, Tokens, Transport, CLIENT_NAME, PROBE_PROTOCOL_VERSION,
};
use crate::way_in::WayIn;

/// The most sign-ins waiting at once.
pub const MAX_FLOWS: usize = 32;
/// How long a sign-in waits for the browser's return.
pub const FLOW_TTL: Duration = Duration::from_secs(10 * 60);
/// How long a flow past its time is still told `expired` to its poll
/// before it is let go unasked.
const EXPIRED_TOLD: Duration = Duration::from_secs(60);
/// The hub's own callback, on the origin the screen is open on.
pub const CALLBACK_PATH: &str = "/oauth/remote-mcp/callback";
/// The static page a browser comes back to on the app's own origin, where
/// that has no hub behind it (`https://app.pill.link`): it hands the return
/// to the app's waiting tab, whose member finishes the sign-in with it.
pub const BOUNCE_CALLBACK_PATH: &str = "/oauth/callback";
/// The longest browser's return kept for a flow (its query).
pub const CALLBACK_QUERY_MOST: usize = pill_proto::wire::OAUTH_CAPTURE_QUERY_MOST;
/// The longest address pasted back.
const RETURNED_MOST: usize = 16 * 1024;
/// The longest value a screen sends for one field or secret.
const VALUE_MOST: usize = 8 * 1024;
/// The most pages of tools the sign-in's check reads.
const PROBE_PAGES_MOST: usize = 8;
/// What the sign-in's check reads of one answer at most: as much as a
/// proxied call's, so a server whose tools can be called can be signed in to
/// (a long list of them runs past [`crate::remote_mcp::RESPONSE_MOST`]).
const PROBE_MOST: usize = pill_proto::MCP_PROXY_REPLY_MOST;
/// The longest a finish may take, from the trade to the profile marked:
/// past it the flow is let go, whatever its task is doing.
pub const FINISH_WITHIN: Duration = Duration::from_secs(120);
/// The loopback port a pasted-back sign-in's redirect names where the screen
/// gives no address of the hub's to come back to: nothing answers there, and
/// the address bar holds the code to paste.
pub const PASTE_PORT: u16 = 51180;
/// Every unknown, another member's or finished flow, said one way.
const NO_FLOW: &str = "that sign-in is not waiting any more: start it again";

/// Where a flow's browser comes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallbackMode {
    /// The hub's own callback ([`CALLBACK_PATH`]).
    Hub,
    /// An address the manifest pins (or a loopback one nothing answers on):
    /// pasted back by the member.
    Paste,
    /// The app's own static page ([`BOUNCE_CALLBACK_PATH`]): handed back by
    /// the member's waiting tab, checked as a pasted address is.
    Bounce,
}

impl CallbackMode {
    pub fn as_str(self) -> &'static str {
        match self {
            CallbackMode::Hub => "hub",
            CallbackMode::Paste => "paste",
            CallbackMode::Bounce => "bounce",
        }
    }
}

/// One sign-in waiting for the browser's return: whose, for which profile
/// at which level, and what finishing it needs. Its `Debug` shows no
/// secret, code, verifier or token.
#[derive(Clone)]
struct Flow {
    member: MemberId,
    integration_id: String,
    profile_id: Option<String>,
    profile_slug: Option<String>,
    provider: Option<String>,
    /// The non-secret values it signs in with, checked at its start.
    fields: BTreeMap<String, String>,
    tier: CapabilityTier,
    /// The profile's own level as it started: one lowered since is told from
    /// one this sign-in was asked to raise ([`lowered_meanwhile`]).
    started_tier: Option<CapabilityTier>,
    mode: CallbackMode,
    mcp_url: String,
    /// The manifest's fixed headers (`runtime.remote_mcp_headers`), sent to
    /// its MCP servers alone as the new sign-in is tried on them: never to
    /// the sign-in's own addresses.
    headers: BTreeMap<String, String>,
    /// A bundle's other servers (`runtime.remote_mcp_servers` past its
    /// first) and the `resource` each declared, each found to sign in at
    /// `issuer` ([`crate::remote_mcp::discover_bundle`]).
    bundle_urls: Vec<String>,
    bundle_resources: Vec<String>,
    /// The `state`, the PKCE verifier, the redirect and the `resource`.
    start: AuthorizationStart,
    token_client: TokenClient,
    issuer: String,
    requested_scopes: Vec<String>,
    auth: RemoteMcpAuth,
    lapses_at: Instant,
    /// The browser's return the callback kept (its query), once.
    staged: Option<String>,
    /// The callback took its one return: another is refused.
    called_back: bool,
    /// Being finished now, until then at most ([`FINISH_WITHIN`]): a poll
    /// waits, a second finish too. Past it, the flow is let go.
    finishing_until: Option<Instant>,
    /// How it ended, told again to a poll or finish sent again (a line that
    /// dropped and came back) until then: never `that sign-in is not waiting`
    /// for one that was kept.
    outcome: Option<(Outcome, Instant)>,
    /// The redirect a client the hub registered for this flow (RFC 7591) was
    /// registered with, kept with the sign-in so a sign-in again reuses it.
    registered_redirect: Option<String>,
    /// The scopes that client was registered for.
    registered_scopes: Vec<String>,
    /// The client is one registered before and used again: a flow of it that
    /// fails, runs out or is called off makes it never used again
    /// ([`RemoteMcpOauthRegistry::bury`]).
    reused_client: bool,
}

impl Flow {
    /// Its reused client, by sign-in key and client id, where it reused one.
    fn reused(&self) -> Option<(String, String)> {
        self.reused_client.then(|| (crate::remote_mcp::token_key(&self.integration_id, self.profile_id.as_deref()), self.token_client.client_id.clone()))
    }
}

/// How a finished flow ended.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Outcome {
    Done { tool_count: u64, profile: Option<String>, integration: String },
    Failed(String),
}

impl std::fmt::Debug for Flow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Flow")
            .field("member", &self.member)
            .field("integration_id", &self.integration_id)
            .field("profile_id", &self.profile_id)
            .field("profile_slug", &self.profile_slug)
            .field("provider", &self.provider)
            .field("tier", &self.tier)
            .field("started_tier", &self.started_tier)
            .field("mode", &self.mode)
            .field("start", &self.start)
            .field("token_client", &self.token_client)
            .field("requested_scopes", &self.requested_scopes)
            .field("staged", &self.staged.is_some())
            .field("finishing_until", &self.finishing_until)
            .field("outcome", &self.outcome.as_ref().map(|(outcome, _)| outcome))
            .finish_non_exhaustive()
    }
}

/// How a flow stands for its poll or finish.
enum Next {
    Pending,
    Expired,
    /// Taken to be finished, with the browser's return.
    Finish(Box<Flow>, String),
    /// Finished before: told again.
    Ended(Outcome),
}

/// The sign-ins waiting, by flow id: in memory alone, bounded, never
/// written. The hub's HTTP front stages a browser's return here
/// ([`RemoteMcpOauthRegistry::stage_callback`]); the owner's commands
/// finish it.
#[derive(Default)]
pub struct RemoteMcpOauthRegistry {
    flows: Mutex<HashMap<String, Flow>>,
    /// Registered clients never to be used again, by sign-in key and client
    /// id: one a flow reusing it failed, ran out or was called off with (a
    /// server may purge a client it registered). In memory, bounded.
    buried: Mutex<std::collections::HashSet<(String, String)>>,
    /// How hosted servers are reached: the first set stays (tests); with
    /// none, the hub's own public HTTPS client.
    transport: OnceLock<SharedTransport>,
    /// The same, for a call that may take its server longer
    /// ([`crate::integrations::oauth_broker::BROKER_WITHIN`]).
    patient: OnceLock<SharedTransport>,
    /// The same, for a server's own answers as a sign-in's check reads them
    /// (up to [`PROBE_MOST`]).
    probe: OnceLock<SharedTransport>,
    /// A program's own sign-ins the hub runs (`oauth_pkce` with a
    /// `token_env`): their flows, through these same commands and callback
    /// ([`crate::integrations::oauth_pkce`]).
    pub(crate) cli: crate::integrations::oauth_pkce::CliFlows,
    /// One lock per sign-in key ([`RemoteMcpOauthRegistry::level_turn`]).
    levels: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// What happens at a [`tests::Seam`], one a pass, in order (tests).
    #[cfg(test)]
    meanwhile: Mutex<Vec<(tests::Seam, tests::Meanwhile)>>,
}

impl std::fmt::Debug for RemoteMcpOauthRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteMcpOauthRegistry").field("flows", &self.lock().len()).finish()
    }
}

impl RemoteMcpOauthRegistry {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Flow>> {
        self.flows.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How hosted servers are reached (tests): the first set stays.
    pub fn set_transport(&self, transport: Arc<dyn crate::remote_mcp::DynTransport>) {
        let _ = self.patient.set(SharedTransport(transport.clone()));
        let _ = self.probe.set(SharedTransport(transport.clone()));
        let _ = self.transport.set(SharedTransport(transport));
    }

    /// [`Self::set_transport`], what a check calls a server through
    /// ([`Self::probe_transport`]) told apart from the rest.
    #[cfg(test)]
    pub(crate) fn set_transports_apart(&self, transport: Arc<dyn crate::remote_mcp::DynTransport>, probe: Arc<dyn crate::remote_mcp::DynTransport>) {
        let _ = self.probe.set(SharedTransport(probe));
        self.set_transport(transport);
    }

    /// [`Self::transport`], waiting as long as a sign-in broker may take.
    pub(crate) fn patient_transport(&self, trusted: &[PathBuf]) -> Result<SharedTransport, String> {
        if let Some(transport) = self.patient.get() {
            return Ok(transport.clone());
        }
        let made = HyperTransport::public(trusted)?.with_within(crate::integrations::oauth_broker::BROKER_WITHIN);
        let _ = self.patient.set(SharedTransport(Arc::new(made)));
        self.patient.get().cloned().ok_or_else(|| "no HTTPS client for the sign-in broker".to_owned())
    }

    /// [`Self::transport`], reading answers of up to [`PROBE_MOST`]: what a
    /// check calls an MCP server through ([`probe_session`]), never a
    /// sign-in's metadata or tokens.
    pub(crate) fn probe_transport(&self, trusted: &[PathBuf]) -> Result<SharedTransport, String> {
        if let Some(transport) = self.probe.get() {
            return Ok(transport.clone());
        }
        let made = HyperTransport::public(trusted)?.with_response_most(PROBE_MOST);
        let _ = self.probe.set(SharedTransport(Arc::new(made)));
        self.probe.get().cloned().ok_or_else(|| "no HTTPS client for hosted MCP servers".to_owned())
    }

    pub(crate) fn transport(&self, trusted: &[PathBuf]) -> Result<SharedTransport, String> {
        if let Some(transport) = self.transport.get() {
            return Ok(transport.clone());
        }
        let made = HyperTransport::public(trusted)?;
        let _ = self.transport.set(SharedTransport(Arc::new(made)));
        self.transport.get().cloned().ok_or_else(|| "no HTTPS client for hosted MCP servers".to_owned())
    }

    /// Lets go of every flow past its time and told so (`expired`) a while,
    /// a finish past [`FINISH_WITHIN`] and an outcome told a while: no flow
    /// outlives its deadline by more than [`EXPIRED_TOLD`]. The reused
    /// clients of those let go unfinished, to be buried ([`Self::bury`]).
    fn sweep_at(flows: &mut HashMap<String, Flow>, now: Instant) -> Vec<(String, String)> {
        let mut dead = Vec::new();
        flows.retain(|_, flow| {
            let kept = match (&flow.outcome, flow.finishing_until) {
                (Some((_, told_until)), _) => now < *told_until,
                (None, Some(until)) => now < until + EXPIRED_TOLD,
                (None, None) => now < flow.lapses_at + EXPIRED_TOLD,
            };
            if !kept && flow.outcome.is_none() {
                dead.extend(flow.reused());
            }
            kept
        });
        dead
    }

    /// Never uses these registered clients again ([`Self::buried`]).
    fn bury(&self, dead: impl IntoIterator<Item = (String, String)>) {
        let mut buried = self.buried.lock().unwrap_or_else(PoisonError::into_inner);
        for pair in dead {
            if buried.len() >= 1024 {
                buried.clear();
            }
            buried.insert(pair);
        }
    }

    /// Whether the client `client_id` registered for the sign-in `key` is
    /// one never to be used again.
    fn buried(&self, key: &str, client_id: &str) -> bool {
        self.buried.lock().unwrap_or_else(PoisonError::into_inner).contains(&(key.to_owned(), client_id.to_owned()))
    }

    /// Keeps a new flow: refused when [`MAX_FLOWS`] still wait.
    fn add(&self, id: &str, flow: Flow) -> Result<(), Rejected> {
        let now = Instant::now();
        let mut flows = self.lock();
        let dead = Self::sweep_at(&mut flows, now);
        self.bury(dead);
        if flows.len() >= MAX_FLOWS {
            return Err(Rejected::Failed { error: format!("{MAX_FLOWS} sign-ins are waiting already: finish or stop one, then retry") });
        }
        flows.insert(id.to_owned(), flow);
        Ok(())
    }

    /// Puts a browser's return (its query) beside the flow whose `state` it
    /// carries, once: compared in constant time with every flow's, never
    /// by a lookup that tells how near a guess was. False for a `state` no
    /// flow waits with, one past its time, or one already called back.
    pub fn stage_callback(&self, state: &str, query: &str) -> bool {
        if state.is_empty() || query.len() > CALLBACK_QUERY_MOST {
            return false;
        }
        // A program's own sign-in the hub runs, waiting on the same callback.
        if self.cli.stage_callback(state, query) {
            return true;
        }
        let now = Instant::now();
        let mut flows = self.lock();
        let dead = Self::sweep_at(&mut flows, now);
        self.bury(dead);
        let mut found: Option<String> = None;
        for (id, flow) in flows.iter() {
            if same(flow.start.state.as_bytes(), state.as_bytes()) {
                found = Some(id.clone());
            }
        }
        let Some(id) = found else { return false };
        let Some(flow) = flows.get_mut(&id) else { return false };
        if flow.called_back || flow.finishing_until.is_some() || flow.outcome.is_some() || now >= flow.lapses_at {
            return false;
        }
        flow.called_back = true;
        flow.staged = Some(query.to_owned());
        true
    }

    /// The flow `id`, where `member` started it, for its poll or finish:
    /// waiting (nothing back yet), past its time (let go now), or taken to
    /// be finished with what came back (`returned`, else what the callback
    /// kept). Any other member's, or one not known, is refused alike.
    ///
    /// A pasted address is checked first ([`pasted_return`]): one that is not
    /// this flow's return is refused and the flow left waiting, so a typo is
    /// corrected in place, its code never traded.
    fn begin(&self, id: &str, member: &MemberId, returned: Option<String>) -> Result<Next, Rejected> {
        let now = Instant::now();
        let mut flows = self.lock();
        let dead = Self::sweep_at(&mut flows, now);
        self.bury(dead);
        let Some(flow) = flows.get_mut(id).filter(|flow| &flow.member == member) else { return Err(Rejected::invalid(NO_FLOW)) };
        if let Some((outcome, _)) = &flow.outcome {
            return Ok(Next::Ended(outcome.clone()));
        }
        if let Some(until) = flow.finishing_until {
            if now < until {
                return Ok(Next::Pending);
            }
            let dead = flows.remove(id).into_iter().flat_map(|flow| flow.reused());
            self.bury(dead);
            return Ok(Next::Expired);
        }
        if now >= flow.lapses_at {
            let dead = flows.remove(id).into_iter().flat_map(|flow| flow.reused());
            self.bury(dead);
            return Ok(Next::Expired);
        }
        let returned = match returned {
            Some(pasted) => pasted_return(&pasted, &flow.start).map_err(Rejected::invalid)?,
            None => match flow.staged.take() {
                Some(query) => format!("{}?{query}", flow.start.redirect_uri),
                None => return Ok(Next::Pending),
            },
        };
        flow.finishing_until = Some(now + FINISH_WITHIN + Duration::from_secs(5));
        Ok(Next::Finish(Box::new(flow.clone()), returned))
    }

    /// Keeps how the flow `id` ended, to be told again for [`EXPIRED_TOLD`];
    /// what it held to finish (its verifier, a client secret) let go. None
    /// kept for a flow called off meanwhile.
    fn conclude(&self, id: &str, outcome: Outcome) {
        let mut flows = self.lock();
        if let Some(flow) = flows.get_mut(id) {
            flow.outcome = Some((outcome, Instant::now() + EXPIRED_TOLD));
            flow.finishing_until = None;
            flow.staged = None;
            flow.start.verifier.clear();
            flow.token_client.client_secret = None;
        }
    }

    /// How the flow `id` ended ([`Self::conclude`]); a reused client it
    /// failed with is never used again (`invalid_client`: purged).
    fn ended(&self, id: &str, flow: &Flow, outcome: Outcome) {
        if matches!(outcome, Outcome::Failed(_)) {
            self.bury(flow.reused());
        }
        self.conclude(id, outcome);
    }

    /// The turn of whatever sets a profile's level against the sign-in kept
    /// for it, by its key: a level changed ([`narrow`]), and a sign-in kept
    /// and checked against the level (this module's [`keep`], and
    /// [`crate::integrations::oauth_pkce`]'s). So no broader sign-in lands
    /// under a level lowered meanwhile, and none is put back or marked over
    /// a newer one.
    ///
    /// Held for the record and the key store alone, never for a vendor or a
    /// machine: lowering a level never waits on either. Where a program's own
    /// `turn` is held too, that one is taken first.
    pub(crate) fn level_turn(&self, key: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut levels = self.levels.lock().unwrap_or_else(PoisonError::into_inner);
        if levels.len() > 1024 {
            levels.retain(|_, lock| Arc::strong_count(lock) > 1);
        }
        levels.entry(key.to_owned()).or_default().clone()
    }

    /// Whether the flow `id`, a hosted server's or a program's own, still
    /// waits for its return: kept, in time, not being finished nor ended.
    pub(crate) fn waits(&self, id: &str) -> bool {
        let now = Instant::now();
        let hosted = self.lock().get(id).is_some_and(|flow| flow.outcome.is_none() && flow.finishing_until.is_none() && now < flow.lapses_at);
        hosted || self.cli.waits(id)
    }

    /// Whether the flow `id` is still kept and not ended (not called off
    /// meanwhile).
    fn holds(&self, id: &str) -> bool {
        self.lock().get(id).is_some_and(|flow| flow.outcome.is_none())
    }

    /// Forgets the flow `id`, where `member` started it: whether it was kept.
    fn cancel(&self, id: &str, member: &MemberId) -> bool {
        let mut flows = self.lock();
        match flows.get(id) {
            Some(flow) if &flow.member == member => {
                // Called off before it ended: a reused client is never
                // trusted again (the vendor's page may have refused it).
                let removed = flows.remove(id);
                let dead: Vec<(String, String)> = removed.iter().filter(|flow| flow.outcome.is_none()).flat_map(|flow| flow.reused()).collect();
                self.bury(dead);
                removed.is_some()
            }
            _ => false,
        }
    }

    #[cfg(test)]
    fn remove(&self, id: &str) {
        self.lock().remove(id);
    }

    /// How many flows it keeps: for tests.
    #[doc(hidden)]
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    /// Whether it keeps none: for tests.
    #[doc(hidden)]
    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }
}

/// Two byte strings equal, compared in time that depends on their length
/// alone.
pub(crate) fn same(a: &[u8], b: &[u8]) -> bool {
    bool::from(subtle::ConstantTimeEq::ct_eq(a, b))
}

/// A pasted address as this flow's return
/// ([`crate::remote_mcp::canonicalize_pasted_return`]), checked before its
/// code is ever traded: the flow's own redirect address, its `state`
/// (compared in constant time), and a `code` or an `error`. Why not, where it
/// is not.
fn pasted_return(returned: &str, start: &AuthorizationStart) -> Result<String, String> {
    const NO_CODE: &str = "that address carries no sign-in code: paste the whole address from the address bar";
    let returned = crate::remote_mcp::canonicalize_pasted_return(returned, &start.redirect_uri, "that is not the address this sign-in sends you back to", NO_CODE)?;
    let query = returned.split_once('?').map(|(_, query)| query).unwrap_or_default();
    let state = state_of(query).unwrap_or_default();
    if !same(state.as_bytes(), start.state.as_bytes()) {
        return Err("that address is from another sign-in: paste the one this sign-in sent you to".into());
    }
    let has = |key: &str| query.split('&').any(|pair| pair.split_once('=').is_some_and(|(k, v)| percent_decode(k) == key && !v.is_empty()));
    if !has("code") && !has("error") {
        return Err(NO_CODE.into());
    }
    Ok(returned)
}

fn random_id() -> Result<String, Rejected> {
    let mut buf = [0u8; 18];
    getrandom::fill(&mut buf).map_err(|err| Rejected::Failed { error: format!("no random bytes: {err}") })?;
    Ok(format!("rmo_{}", crate::oauth::base64url(&buf)))
}

/// A flow id as a screen sends it back, checked.
fn flow_arg(args: &Value) -> Result<String, Rejected> {
    let id = crate::integrations::opt_text(args, "flow_id")?.ok_or_else(|| Rejected::invalid("name the `flow_id`"))?;
    // A hosted server's flow (`rmo_`), or a program's own the hub runs
    // (`opk_`, [`crate::integrations::oauth_pkce::FLOW_PREFIX`]).
    if !(id.starts_with("rmo_") || crate::integrations::oauth_pkce::owns(&id)) || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return Err(Rejected::invalid(NO_FLOW));
    }
    Ok(id)
}

// ------------------------------------------------------------ the callback

/// The hub's callback address on `origin`, the origin a screen is open on
/// (`window.location.origin`): a loopback `http://` one on this machine
/// (`127.0.0.1`, `localhost`, `[::1]`, any port), or an `https://` one on a
/// DNS name (public, or a tailnet's own: `*.ts.net`, `*.tail`), each with
/// no user, path, query or fragment, and no whitespace or control
/// character. Its host is put in lower case.
pub fn callback_redirect(origin: &str) -> Result<String, String> {
    redirect_on(origin, CALLBACK_PATH)
}

/// The static page's address ([`BOUNCE_CALLBACK_PATH`]) on `origin`, held to
/// [`callback_redirect`]'s rules.
pub fn bounce_redirect(origin: &str) -> Result<String, String> {
    redirect_on(origin, BOUNCE_CALLBACK_PATH)
}

fn redirect_on(origin: &str, path: &str) -> Result<String, String> {
    const NOT: &str = "the screen's address cannot take a sign-in's return: open Pill on its https:// address or on this machine";
    if origin.len() > 255 || origin.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
        return Err(NOT.into());
    }
    let (scheme, rest) = if let Some(rest) = origin.strip_prefix("https://") {
        ("https", rest)
    } else if let Some(rest) = origin.strip_prefix("http://") {
        ("http", rest)
    } else {
        return Err(NOT.into());
    };
    if rest.is_empty() || rest.contains(['/', '?', '#', '@']) {
        return Err(NOT.into());
    }
    let (host, port) = match rest.strip_prefix('[') {
        Some(bracketed) => match bracketed.split_once(']') {
            Some((host, "")) => (format!("[{host}]"), None),
            Some((host, after)) => (format!("[{host}]"), Some(after.strip_prefix(':').ok_or(NOT)?)),
            None => return Err(NOT.into()),
        },
        None => match rest.rsplit_once(':') {
            Some((host, port)) => (host.to_owned(), Some(port)),
            None => (rest.to_owned(), None),
        },
    };
    if let Some(port) = port {
        if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) || !port.parse::<u16>().is_ok_and(|port| port >= 1) {
            return Err(NOT.into());
        }
    }
    let host = host.to_ascii_lowercase();
    match scheme {
        "http" if matches!(host.as_str(), "127.0.0.1" | "localhost" | "[::1]") => {}
        "http" => return Err(NOT.into()),
        _ => {
            let labels: Vec<&str> = host.split('.').collect();
            let dns = labels.len() >= 2 && labels.iter().all(|label| !label.is_empty() && label.len() <= 63 && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') && !label.starts_with('-') && !label.ends_with('-'));
            if !dns || labels.last().is_some_and(|tld| tld.bytes().all(|b| b.is_ascii_digit())) {
                return Err(NOT.into());
            }
        }
    }
    let redirect = match port {
        Some(port) => format!("{scheme}://{host}:{port}{path}"),
        None => format!("{scheme}://{host}{path}"),
    };
    check_remote_mcp_redirect_uri("callback_origin", &redirect).map_err(|_| NOT.to_owned())?;
    Ok(redirect)
}

/// The `state` a browser's return (a query) carries, percent-decoded;
/// none where it carries none, or carries it twice.
pub fn state_of(query: &str) -> Option<String> {
    pill_proto::wire::oauth_state_of(query)
}


/// The callback page's one script: it wakes the sheet waiting on the same
/// origin (every tab of it, `BroadcastChannel`) and closes the page where it
/// may. Pinned by its hash in the page's CSP ([`callback_headers`]), never
/// `'unsafe-inline'`. The sheet opens the vendor's page with `noopener`, so
/// there is no opener to tell.
const CALLBACK_SCRIPT: &str = "(function(){try{var c=new BroadcastChannel(\"pill-remote-mcp-oauth\");c.postMessage({type:\"callback\"});c.close()}catch(e){}setTimeout(function(){try{window.close()}catch(e){}},600)})();";

/// The page the callback answers a browser's return with, as every part of
/// Pill does ([`pill_proto::oauth_page`]): no code, no state and nothing it
/// was sent, said back.
pub fn callback_page(returned: Returned) -> String {
    returned.page(Some(CALLBACK_SCRIPT))
}

/// The callback page's CSP: nothing but its own style and its one script,
/// each pinned by `sha256-`; never framed, no base, no form.
pub fn callback_csp() -> &'static str {
    static CSP: OnceLock<String> = OnceLock::new();
    CSP.get_or_init(|| {
        use base64::Engine as _;
        use sha2::Digest as _;
        let hash = |text: &str| base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(text.as_bytes()));
        let (script, style) = (hash(CALLBACK_SCRIPT), hash(pill_proto::oauth_page::PAGE_STYLE));
        format!("default-src 'none'; script-src 'sha256-{script}'; style-src 'sha256-{style}'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'")
    })
}

/// The callback page's own headers: never cached, never sent on as a
/// referrer (its address carries the code), its script pinned.
pub fn callback_headers() -> [(&'static str, &'static str); 4] {
    [("cache-control", "no-store"), ("referrer-policy", "no-referrer"), ("content-security-policy", callback_csp()), ("x-content-type-options", "nosniff")]
}

/// What the callback answers a request for `path_and_query` (its path
/// [`CALLBACK_PATH`]) with: `200` and [`callback_page`] where its `state`
/// is a flow's waiting for its return (kept beside it, once), else a plain
/// `400` that says nothing of why.
pub fn callback_answer(registry: Option<&RemoteMcpOauthRegistry>, path_and_query: &str) -> (u16, String) {
    let query = path_and_query.split_once('?').map_or("", |(_, query)| query);
    let query = query.split('#').next().unwrap_or_default();
    let staged = match (registry, state_of(query)) {
        (Some(registry), Some(state)) => registry.stage_callback(&state, query),
        _ => false,
    };
    if staged {
        (200, callback_page(Returned::of(query)))
    } else {
        (400, "This sign-in link is not waiting any more. Start the sign-in again in Pill.".to_owned())
    }
}

// ------------------------------------------------------------- commands

/// A boxed future of a named type: finishing sends `integration.profile_update`
/// on the way in ([`WayIn::send_now`]), which holds these very commands.
pub(crate) type Step<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Result<Applied, Rejected>> + Send + 'a>>;

/// One of the four commands ([`self`]), the owner's alone.
pub(crate) fn command<'a>(way: &'a WayIn, actor: &'a Actor, name: &'a str, args: &'a Value) -> Step<'a> {
    Box::pin(step(way, actor, name, args))
}

/// The command answered, and its return caught, or no longer, on the
/// member's machines ([`crate::oauth_capture`]). A caller who may not send
/// it reaches neither.
async fn step(way: &WayIn, actor: &Actor, name: &str, args: &Value) -> Result<Applied, Rejected> {
    crate::integrations::owner_only(way, actor, name).await?;
    let Actor::Member { member } = actor else { return Err(Rejected::MembersOnly { command: name.to_owned() }) };
    let mut answered = answer(way, member, name, args).await;
    crate::oauth_capture::after(way, member, flow_arg(args).ok(), args, &mut answered).await;
    answered
}

async fn answer(way: &WayIn, member: &MemberId, name: &str, args: &Value) -> Result<Applied, Rejected> {
    use crate::integrations::oauth_pkce;
    let output = match name {
        // A CLI integration the hub signs in itself (`oauth_pkce` with a
        // `token_env`): its own flow, through these same commands.
        REMOTE_MCP_OAUTH_START_COMMAND if signs_in_cli(way, args)? => oauth_pkce::start(way, member, args).await?,
        REMOTE_MCP_OAUTH_START_COMMAND => start(way, member, args).await?,
        REMOTE_MCP_OAUTH_POLL_COMMAND | REMOTE_MCP_OAUTH_FINISH_COMMAND | REMOTE_MCP_OAUTH_CANCEL_COMMAND if oauth_pkce::owns(&flow_arg(args)?) => {
            let id = flow_arg(args)?;
            match name {
                REMOTE_MCP_OAUTH_CANCEL_COMMAND => oauth_pkce::cancel(way, member, &id),
                REMOTE_MCP_OAUTH_FINISH_COMMAND => {
                    let returned = crate::integrations::opt_text(args, "returned_url")?;
                    if returned.as_ref().is_some_and(|url| url.len() > RETURNED_MOST) {
                        return Err(Rejected::invalid("that address is too long to be a sign-in's return"));
                    }
                    oauth_pkce::settle(way, member, &id, returned).await?
                }
                _ => oauth_pkce::settle(way, member, &id, None).await?,
            }
        }
        REMOTE_MCP_OAUTH_POLL_COMMAND => {
            let id = flow_arg(args)?;
            settle(way, member, &id, None).await?
        }
        REMOTE_MCP_OAUTH_FINISH_COMMAND => {
            let id = flow_arg(args)?;
            let returned = crate::integrations::opt_text(args, "returned_url")?;
            if returned.as_ref().is_some_and(|url| url.len() > RETURNED_MOST) {
                return Err(Rejected::invalid("that address is too long to be a sign-in's return"));
            }
            settle(way, member, &id, returned).await?
        }
        REMOTE_MCP_OAUTH_CANCEL_COMMAND => {
            let id = flow_arg(args)?;
            Output::IntegrationRemoteMcpOauthCancelled { cancelled: way.remote_mcp_oauth.cancel(&id, member), flow_id: id }
        }
        other => return Err(Rejected::invalid(format!("`{other}` is not a hosted MCP server's sign-in command"))),
    };
    Ok(Applied { revision: way.record.revision(), events: Vec::new(), output, replayed: false })
}

/// Whether a start names a local program's integration with a way the hub
/// signs in itself ([`crate::integrations::oauth_pkce::signs_in`]).
fn signs_in_cli(way: &WayIn, args: &Value) -> Result<bool, Rejected> {
    let Some(integration) = crate::integrations::opt_text(args, "integration_id")? else { return Ok(false) };
    let catalog = way.custom_plugins.for_owner();
    let Some(entry) = catalog.get(&integration.to_lowercase()) else { return Ok(false) };
    Ok(entry.manifest.runtime.mode != RuntimeMode::RemoteMcp && entry.manifest.auth.ways().iter().any(|way| way.hub_pkce()))
}

/// An object of text values (`fields`, `secrets`), or none.
fn texts(args: &Value, key: &str) -> Result<Option<BTreeMap<String, String>>, Rejected> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(map)) => {
            let mut out = BTreeMap::new();
            for (name, value) in map {
                let Value::String(text) = value else { return Err(Rejected::invalid(format!("each of `{key}` is text"))) };
                if text.len() > VALUE_MOST {
                    return Err(Rejected::invalid(format!("`{key}.{name}` is too long")));
                }
                out.insert(name.clone(), text.clone());
            }
            Ok(Some(out))
        }
        Some(_) => Err(Rejected::invalid(format!("`{key}` is an object of text values"))),
    }
}

/// A refusal of the hub's, with every secret given put out of sight.
fn failed(why: impl AsRef<str>, secrets: &[String]) -> Rejected {
    Rejected::invalid(scrub_text(why.as_ref(), secrets))
}

/// The level a sign-in is at: as asked, else the profile's (never raised,
/// and held down to what the integration offers now: a profile kept at
/// `admin` from an earlier manifest signs in at `standard` where that is the
/// most), else the most the integration offers (none offered: `standard`).
/// One asked outright is never held down: a level not offered is refused
/// with its scopes
/// ([`pill_plugin::integration::IntegrationManifest::remote_mcp_oauth_scopes`]),
/// as is a profile's below every level offered. A program's own sign-in
/// ([`crate::integrations::oauth_pkce`]) reads its level here too, and
/// refuses both itself.
pub(crate) fn sign_in_tier(asked: Option<&Value>, kept: Option<CapabilityTier>, offered: &[CapabilityTier]) -> Result<CapabilityTier, Rejected> {
    match asked {
        None | Some(Value::Null) => Ok(match kept {
            Some(tier) => pill_proto::clamp_to_offered(offered, tier).unwrap_or(tier),
            None => pill_proto::highest_offered_tier(offered),
        }),
        Some(value) => serde_json::from_value::<CapabilityTier>(value.clone()).map_err(|_| Rejected::invalid("`tier` is read_only, standard or admin")),
    }
}

/// `integration.remote_mcp_oauth_start`.
async fn start(way: &WayIn, member: &MemberId, args: &Value) -> Result<Output, Rejected> {
    let integration = crate::integrations::opt_text(args, "integration_id")?.ok_or_else(|| Rejected::invalid("name the `integration_id`"))?.to_lowercase();
    let entry: Entry = way.custom_plugins.for_owner().get(&integration).ok_or_else(|| Rejected::invalid(format!("no integration `{integration}` in the catalog")))?.clone();
    if entry.manifest.runtime.mode != RuntimeMode::RemoteMcp {
        return Err(Rejected::invalid(format!("{} is not a hosted MCP server", entry.name())));
    }
    // The profile it signs in, by its id or its slug, of this integration.
    let named = crate::integrations::opt_text(args, "profile_id")?;
    let (key, wanted) = (entry.id.clone(), named.clone());
    let row: Option<IntegrationProfileRow> = way
        .record
        .read(move |store| {
            let Some(wanted) = wanted else { return Ok(None) };
            Ok(store.all::<IntegrationProfileRow>()?.into_iter().find(|p| p.integration_id == key && (p.id.as_str() == wanted || p.slug == wanted)))
        })
        .await
        .map_err(|err| Rejected::Failed { error: err.to_string() })?;
    if named.is_some() && row.is_none() {
        return Err(Rejected::invalid(format!("{} has no profile `{}`", entry.name(), named.unwrap_or_default())));
    }
    let given_provider = crate::integrations::opt_text(args, "provider")?;
    let provider = row.as_ref().and_then(|p| p.provider.clone()).or(given_provider);
    let way_in = entry.manifest.way(provider.as_deref()).map_err(Rejected::invalid)?;
    if way_in.flow != AuthFlow::RemoteMcpOauth {
        return Err(Rejected::invalid(format!("{} does not sign in with remote_mcp_oauth", entry.name())));
    }
    let tier = sign_in_tier(args.get("tier"), row.as_ref().map(|p| p.capability_tier), &entry.offered_tiers())?;
    let fields = match texts(args, "fields")? {
        Some(given) => given,
        // By the way in found above, never the row's alone.
        None => row.as_ref().map(|row| entry.manifest.declared_profile_fields(provider.as_deref(), &row.fields)).unwrap_or_default(),
    };
    let mut secrets = texts(args, "secrets")?.unwrap_or_default();
    for name in secrets.keys() {
        if !way_in.secrets.iter().any(|secret| &secret.name == name && secret.kind == SecretKind::Text) {
            return Err(Rejected::invalid(format!("{name:?} is not a secret {} signs in with", entry.name())));
        }
    }
    // Signing in again with the member's own client: its secret, not sent
    // again (its sealed field is empty), is the one the kept sign-in holds,
    // sealed in the key store, and only for that very client at that very
    // authorization server (checked below, once both are known); never read
    // from anywhere else, and never a secret a registration issued.
    let mut reused: Option<RemoteMcpTokens> = None;
    if let (Some(name), Some(row)) = (way_in.remote_mcp_oauth.and_then(|spec| spec.client_secret.as_deref()).and_then(whole_placeholder), row.as_ref()) {
        if secrets.get(&name).is_none_or(String::is_empty) {
            let kept = RemoteMcpTokenStore::new(way.keys.clone()).load(&crate::remote_mcp::token_key(&entry.id, Some(row.id.as_str()))).map(|(tokens, _)| tokens);
            if let Some(kept) = kept.filter(holds_own_secret) {
                secrets.insert(name, kept.client_secret.clone().unwrap_or_default());
                reused = Some(kept);
            }
        }
    }
    let ask_again = || Rejected::invalid("the client or its sign-in server changed since the secret was kept: enter the client secret again");
    let hidden: Vec<String> = secrets.values().filter(|value| !value.is_empty()).cloned().collect();
    let auth = crate::integrations::remote_mcp_auth(&entry, provider.as_deref()).map_err(|why| failed(why, &hidden))?;
    // Its servers: one, or a bundle behind one sign-in found at its first.
    // Their fixed headers are the manifest's, the same for each, and wait in
    // the flow until the new sign-in is tried: finding and making the
    // sign-in sends none.
    let mut endpoints = entry.remote_mcp_endpoints(provider.as_deref(), &fields).map_err(|why| failed(why, &hidden))?.into_iter();
    let (mcp_url, headers) = endpoints.next().map(|endpoint| (endpoint.url, endpoint.headers)).ok_or_else(|| failed("runtime.remote_mcp_url is missing", &hidden))?;
    let bundle_urls: Vec<String> = endpoints.map(|endpoint| endpoint.url).collect();
    let manifest_scopes = entry.remote_mcp_scopes(provider.as_deref(), tier).map_err(|why| failed(why, &hidden))?;
    // Where the browser comes back: an address the manifest pins (the
    // vendor's app was registered with it), pasted; else the hub's own
    // callback on the screen's origin.
    let pinned = way_in.remote_mcp_oauth.and_then(|spec| spec.redirect_uri.as_ref()).is_some();
    let mut client = entry.manifest.resolve_remote_mcp_oauth_client(provider.as_deref(), &fields, &secrets, 1).map_err(|why| failed(why, &hidden))?;
    if reused.as_ref().is_some_and(|kept| !same_client(kept, client.client_id.as_deref())) {
        return Err(ask_again());
    }
    // Where the browser comes back: the hub's own callback where the screen
    // reached the hub directly and says at which address; else an address
    // pasted back (a loopback one nothing answers on, whose address bar holds
    // the code), as for an address the manifest pins. `redirect_port` moves
    // that last one to a port the caller listens on itself, for a client
    // registered now with it alone: any other is held to an address written
    // down elsewhere.
    let paste = crate::oauth_capture::client_port_arg(args)?.map_or_else(paste_redirect, crate::oauth_capture::client_redirect);
    let mut mode = if pinned {
        CallbackMode::Paste
    } else {
        match crate::integrations::opt_text(args, "callback_origin")? {
            Some(origin) => {
                client.redirect_uri = callback_redirect(&origin).map_err(Rejected::invalid)?;
                CallbackMode::Hub
            }
            None => {
                client.redirect_uri = paste_redirect();
                CallbackMode::Paste
            }
        }
    };
    // The app's own static page, where the hub's callback has no address to
    // sit on: for a client registered now, or one whose document lists it. A
    // client the member made was given the addresses the sheet showed, and a
    // caller that listens itself needs none.
    let bounce = match crate::integrations::opt_text(args, "bounce_origin")? {
        Some(origin) if mode == CallbackMode::Paste && !pinned && args.get("redirect_port").is_none_or(Value::is_null) && way.offers_feature(crate::oauth_capture::FEATURE) => Some(bounce_redirect(&origin).map_err(Rejected::invalid)?),
        _ => None,
    };
    let mut redirect = client.redirect_uri.clone();
    let transport = way.remote_mcp_oauth.transport(&way.trusted).map_err(|why| Rejected::Failed { error: why })?;
    // One company's own subdomain: its sign-in stays on it.
    let tenant = entry.manifest.tenant_sign_in_hosts();
    let found = discover(&transport, &mcp_url, tenant.as_deref()).await.map_err(|why| failed(why, &hidden))?;
    if reused.as_ref().is_some_and(|kept| !same_issuer(kept, &found.server.issuer)) {
        return Err(ask_again());
    }
    let bundle_resources = crate::remote_mcp::discover_bundle(&transport, &found, &bundle_urls).await.map_err(|why| failed(why, &hidden))?;
    let scopes = scopes_to_request(&manifest_scopes, found.challenge.as_ref(), &found.protected);
    let plan = plan_client(&client, &found.server).map_err(|why| failed(why, &hidden))?;
    // Its `token_audiences`, and whether one counts on a subdomain of the
    // issuer's host or as a name: an integration Pill ships alone.
    let (audiences, subdomains, named) = (client.token_audiences.clone(), client.allow_issuer_subdomain_audiences, client.allow_named_audiences);
    let mut registered_redirect = None;
    let mut registered_scopes: Vec<String> = Vec::new();
    let mut reused_client = false;
    let token_client = match &plan {
        ClientPlan::Dcr { .. } => {
            // A client the hub registered before for this profile, at this
            // very server, to send the browser to this very address: used
            // again, never registered anew on each sign-in. Any other, a new
            // registration ([`crate::remote_mcp::register_client`]: loopback
            // or the hub's own https callback alike).
            //
            // Only while it can still work: the same server, the same
            // redirect, every scope asked for among those it was registered
            // for, the profile signed in (never one already expired or
            // failing), and never one a flow of it failed, ran out or was
            // called off with (a server may have purged it).
            //
            // A server that refuses to register the hub's own callback (Zoho's
            // refuses an address on a tailnet's private `.tail` name) is
            // registered for the loopback address pasted back instead, or for
            // its `localhost` form where the server takes no other
            // (Calendly's); an address the manifest pins alone is held to
            // ([`dcr_client`]).
            //
            // So is one that refuses the app's own static page.
            if let Some(bounce) = &bounce {
                (redirect, mode) = (bounce.clone(), CallbackMode::Bounce);
            } else if mode == CallbackMode::Paste && !pinned {
                redirect = paste.clone();
            }
            let key = crate::remote_mcp::token_key(&entry.id, row.as_ref().map(|p| p.id.as_str()));
            let healthy = row.as_ref().is_none_or(|p| p.auth_state == ProfileAuthState::Ok);
            let kept = if healthy { RemoteMcpTokenStore::new(way.keys.clone()).load(&key).map(|(kept, _)| kept) } else { None };
            let prior = |redirect: &str| kept.clone().filter(|kept| reusable_registration(kept, redirect, &found.server.issuer, &scopes) && !way.remote_mcp_oauth.buried(&key, &kept.client_id));
            let chosen = dcr_client(&transport, &found.server, (!pinned).then_some(paste.as_str()), &redirect, mode, &scopes, prior).await.map_err(|why| failed(why, &hidden))?;
            redirect = chosen.redirect;
            mode = chosen.mode;
            registered_redirect = Some(redirect.clone());
            registered_scopes = chosen.registered_scopes;
            reused_client = chosen.reused;
            TokenClient::from_authorization_server(&found.server, chosen.client_id, chosen.client_secret, chosen.method, audiences, subdomains, named)
        }
        ClientPlan::Cimd { client_id } => {
            // A Client ID Metadata Document's client sends the browser to
            // an address the document lists alone: read and checked now
            // ([`crate::remote_mcp::fetch_cimd_redirects`]), and the
            // sign-in's redirect and callback mode settled against it
            // ([`cimd_redirect`]) before any browser is opened.
            if let Some(bounce) = &bounce {
                (redirect, mode) = (bounce.clone(), CallbackMode::Bounce);
            }
            let (resolved, resolved_mode) = cimd_redirect(&transport, client_id, &redirect, mode, pinned).await.map_err(|why| failed(why, &hidden))?;
            redirect = resolved;
            mode = resolved_mode;
            TokenClient::from_plan(&found.server, &plan, audiences, subdomains, named).map_err(|why| failed(why, &hidden))?
        }
        plan => TokenClient::from_plan(&found.server, plan, audiences, subdomains, named).map_err(|why| failed(why, &hidden))?,
    };
    let started = start_authorization_with_params(&found.server, &token_client.client_id, &redirect, &scopes, &found.resource, &client.extra_params).map_err(|why| failed(why, &hidden))?;
    let flow_id = random_id()?;
    let authorize_url = started.url.clone();
    let flow = Flow {
        member: member.clone(),
        integration_id: entry.id.clone(),
        profile_id: row.as_ref().map(|p| p.id.as_str().to_owned()),
        profile_slug: row.as_ref().map(|p| p.slug.clone()),
        provider,
        fields,
        tier,
        started_tier: row.as_ref().map(|p| p.capability_tier),
        mode,
        mcp_url,
        headers,
        bundle_urls,
        bundle_resources,
        start: started,
        token_client,
        issuer: found.server.issuer.clone(),
        requested_scopes: scopes,
        auth,
        lapses_at: Instant::now() + FLOW_TTL,
        staged: None,
        called_back: false,
        finishing_until: None,
        outcome: None,
        registered_redirect,
        registered_scopes,
        reused_client,
    };
    way.remote_mcp_oauth.add(&flow_id, flow)?;
    Ok(Output::IntegrationRemoteMcpOauthStarted { flow_id, authorize_url, redirect_uri: redirect, callback_mode: mode.as_str().to_owned(), expires_in_secs: FLOW_TTL.as_secs() })
}

/// Whether a client the hub registered before (RFC 7591) may be used again for
/// a sign-in at `issuer`, sending the browser to `redirect`, asking for
/// `scopes`: registered for that very redirect, at that very server, and for
/// every scope asked for (a wider sign-in, a raised level, registers anew).
fn reusable_registration(kept: &RemoteMcpTokens, redirect: &str, issuer: &str, scopes: &[String]) -> bool {
    kept.registered_redirect.as_deref() == Some(redirect) && same_issuer(kept, issuer) && !kept.client_id.is_empty() && scopes.iter().all(|scope| kept.registered_scopes.contains(scope))
}

/// The loopback address a pasted-back sign-in's browser is sent to
/// ([`PASTE_PORT`]): nothing answers there, and the address bar holds the code.
pub(crate) fn paste_redirect() -> String {
    format!("http://127.0.0.1:{PASTE_PORT}/")
}

/// The pasted-back address `paste` ([`paste_redirect`], or the caller's own
/// port) by its name, on the same port, for a server that registers
/// `http://localhost` and refuses `http://127.0.0.1` (Calendly's:
/// "must start with https in Production"). Tried only once `paste` was
/// refused ([`dcr_client`]).
pub(crate) fn paste_localhost_redirect(paste: &str) -> String {
    format!("{}callback", paste.replacen("//127.0.0.1:", "//localhost:", 1))
}

/// Where a sign-in through a Client ID Metadata Document at `cimd_url`
/// sends the browser, and how it comes back: the document read and checked
/// ([`crate::remote_mcp::fetch_cimd_redirects`]: its address public
/// `https://`, its `client_id` its own address, a public client), then,
/// in order,
///
/// 1. an address the manifest pins (`pinned`): kept as it is, the document
///    listing it, else refused;
/// 2. the hub's own callback (`mode` [`CallbackMode::Hub`]), or the app's
///    static page ([`CallbackMode::Bounce`]): kept, the document listing it;
/// 3. the loopback address pasted back ([`paste_redirect`],
///    [`CallbackMode::Paste`]), the document listing it: so a screen on an
///    address the document does not list (`https://hub.tail`, any
///    localhost port) signs in through Pill's public document;
/// 4. else refused, naming the document.
///
/// Each refusal comes before any browser is opened or flow is kept.
async fn cimd_redirect<T: Transport>(transport: &T, cimd_url: &str, redirect: &str, mode: CallbackMode, pinned: bool) -> Result<(String, CallbackMode), String> {
    let listed = crate::remote_mcp::fetch_cimd_redirects(transport, cimd_url).await?;
    let lists = |address: &str| listed.iter().any(|one| one == address);
    if pinned {
        if lists(redirect) {
            return Ok((redirect.to_owned(), mode));
        }
        return Err(format!("{cimd_url} does not list this integration's pinned redirect address `{redirect}`"));
    }
    if mode != CallbackMode::Paste && lists(redirect) {
        return Ok((redirect.to_owned(), mode));
    }
    let paste = paste_redirect();
    if lists(&paste) {
        return Ok((paste, CallbackMode::Paste));
    }
    Err(format!("{cimd_url} does not list this sign-in's redirect address or Pill's loopback callback ({paste})"))
}

/// The client a dynamically registered (RFC 7591) sign-in uses, where its
/// browser comes back, and how. Its `Debug` never shows the secret.
struct DcrClient {
    client_id: String,
    client_secret: Option<String>,
    method: TokenEndpointAuthMethod,
    /// The redirect it was registered with, the one the sign-in names.
    redirect: String,
    mode: CallbackMode,
    registered_scopes: Vec<String>,
    /// One registered before and used again ([`Flow::reused_client`]).
    reused: bool,
}

impl std::fmt::Debug for DcrClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DcrClient")
            .field("client_id", &self.client_id)
            .field("client_secret", &self.client_secret.as_ref().map(|_| "<sealed>"))
            .field("method", &self.method)
            .field("redirect", &self.redirect)
            .field("mode", &self.mode)
            .field("reused", &self.reused)
            .finish()
    }
}

/// A dynamically registered client for a sign-in sending the browser to
/// `redirect` (`mode`): one registered before for that very redirect
/// (`prior`, [`reusable_registration`]), else a new registration.
///
/// An address the manifest pins (no `paste`) is the only one tried. Any other
/// the server refuses to register moves on, in order, each a client
/// registered before for it, else a new registration for it:
///
/// 1. the hub's own callback (`mode` [`CallbackMode::Hub`]), or the app's
///    static page ([`CallbackMode::Bounce`]), where the
///    sign-in has one: Zoho's refuses any address on a private, non-ICANN
///    name such as a tailnet's `https://hub.tail`;
/// 2. the loopback address pasted back (`paste`: [`paste_redirect`], or the
///    caller's own port; [`CallbackMode::Paste`]);
/// 3. its `localhost` form, on the same port ([`paste_localhost_redirect`]): Calendly's
///    refuses `http://127.0.0.1` and takes `http://localhost`.
///
/// Where every one is refused, every refusal is said. Only a refusal moves
/// on ([`RegisterError::Refused`]): a server down, unreached, slow, busy or
/// answering nonsense is said as it is, at once, and a member whose hub
/// callback works is never moved to pasting by it.
async fn dcr_client<T: Transport>(transport: &T, server: &crate::remote_mcp::AuthorizationServer, paste: Option<&str>, redirect: &str, mode: CallbackMode, scopes: &[String], prior: impl Fn(&str) -> Option<RemoteMcpTokens>) -> Result<DcrClient, String> {
    let mut candidates = vec![(redirect.to_owned(), mode)];
    if let Some(paste) = paste {
        if mode != CallbackMode::Paste {
            candidates.push((paste.to_owned(), CallbackMode::Paste));
        }
        let localhost = paste_localhost_redirect(paste);
        if redirect != localhost {
            candidates.push((localhost, CallbackMode::Paste));
        }
    }
    let mut refusals: Vec<String> = Vec::new();
    for (address, mode) in candidates {
        if let Some(kept) = prior(&address) {
            return Ok(DcrClient { client_id: kept.client_id, client_secret: kept.client_secret, method: kept.auth_method, redirect: address, mode, registered_scopes: kept.registered_scopes, reused: true });
        }
        match register_client(transport, server, &address, scopes).await {
            Ok(made) => return Ok(DcrClient { client_id: made.client_id, client_secret: made.client_secret, method: made.method, redirect: address, mode, registered_scopes: scopes.to_vec(), reused: false }),
            Err(RegisterError::Refused(why)) => refusals.push(why),
            // Not a refusal: said with what was refused before it, if anything.
            Err(RegisterError::Other(why)) => {
                refusals.push(why);
                break;
            }
        }
    }
    Err(refusals.join("; registering for a pasted-back address failed too: "))
}

/// Whether a kept sign-in holds a client secret of its own to reuse: one sent
/// at the token endpoint (`client_secret_basic` or `_post`), not empty.
fn holds_own_secret(kept: &RemoteMcpTokens) -> bool {
    kept.auth_method.uses_secret() && kept.client_secret.as_ref().is_some_and(|secret| !secret.is_empty())
}

/// Whether the client a sign-in resolves now is the one a kept sign-in's
/// secret belongs to: the member's own client id, exactly. A client a
/// registration made has an id the manifest never names, so its secret is
/// never taken for the member's.
fn same_client(kept: &RemoteMcpTokens, client_id: Option<&str>) -> bool {
    client_id.is_some_and(|id| !id.is_empty() && id == kept.client_id)
}

/// Whether the authorization server found now is the one a kept sign-in's
/// secret was sent to ([`crate::remote_mcp::canonical_issuer`]).
fn same_issuer(kept: &RemoteMcpTokens, issuer: &str) -> bool {
    match (crate::remote_mcp::canonical_issuer(&kept.issuer), crate::remote_mcp::canonical_issuer(issuer)) {
        (Ok(kept), Ok(now)) => kept == now,
        _ => false,
    }
}

/// `integration.remote_mcp_oauth_poll` and `_finish`: how the flow stands,
/// finished here where the browser's return is had.
async fn settle(way: &WayIn, member: &MemberId, id: &str, returned: Option<String>) -> Result<Output, Rejected> {
    let state = |state: &str| Output::IntegrationRemoteMcpOauth { flow_id: id.to_owned(), state: state.to_owned(), tool_count: None, profile: None, integration: None, capture: None };
    let told = |outcome: Outcome| match outcome {
        Outcome::Done { tool_count, profile, integration } => Ok(Output::IntegrationRemoteMcpOauth { flow_id: id.to_owned(), state: "done".into(), tool_count: Some(tool_count), profile, integration: Some(integration), capture: None }),
        Outcome::Failed(why) => Err(Rejected::invalid(why)),
    };
    let (flow, returned) = match way.remote_mcp_oauth.begin(id, member, returned)? {
        Next::Pending => return Ok(state("pending")),
        Next::Expired => return Ok(state("expired")),
        Next::Ended(outcome) => return told(outcome),
        Next::Finish(flow, returned) => (flow, returned),
    };
    // Finished in a task of its own, within FINISH_WITHIN: a line that drops
    // (its command's task aborted) never cuts it between the level, the
    // sign-in kept and the profile marked, nor leaves the flow being finished
    // for good. How it ended is kept a while for a poll sent again.
    let Some(me) = way.me.get().and_then(std::sync::Weak::upgrade) else {
        let outcome = finish_within(way, id, &flow, &returned).await;
        way.remote_mcp_oauth.ended(id, &flow, outcome.clone());
        return told(outcome);
    };
    let (key, flow, returned) = (id.to_owned(), *flow, returned);
    let task = tokio::spawn(async move {
        let outcome = finish_within(&me, &key, &flow, &returned).await;
        me.remote_mcp_oauth.ended(&key, &flow, outcome.clone());
        outcome
    });
    match task.await {
        Ok(outcome) => told(outcome),
        Err(_) => Err(Rejected::Failed { error: "the sign-in's finish stopped: start it again".into() }),
    }
}

/// A finish, as an [`Outcome`].
///
/// Only the calls out ([`trade`]: the code traded, the server called with the
/// new token) are bounded: the hub's own tail ([`keep`]: the profile's level,
/// the sign-in kept, the profile marked) runs to its end, never cut between
/// its steps by a late deadline.
async fn finish_within(way: &WayIn, id: &str, flow: &Flow, returned: &str) -> Outcome {
    let said = |rejected: Rejected| {
        Outcome::Failed(match rejected {
            Rejected::Failed { error } => error,
            other => other.to_string(),
        })
    };
    let traded = match tokio::time::timeout(FINISH_WITHIN, trade(way, flow, returned)).await {
        Ok(Ok(traded)) => traded,
        Ok(Err(rejected)) => return said(rejected),
        Err(_) => return Outcome::Failed(format!("the sign-in did not finish within {} s: start it again", FINISH_WITHIN.as_secs())),
    };
    match keep(way, id, flow, traded).await {
        Ok(tool_count) => Outcome::Done { tool_count, profile: flow.profile_id.clone(), integration: flow.integration_id.clone() },
        Err(rejected) => said(rejected),
    }
}

/// What a finish's calls out gave: the sign-in to keep, the tools the server
/// listed with it, and every secret no word may carry.
struct Traded {
    kept: RemoteMcpTokens,
    tool_count: u64,
    hidden: Vec<String>,
}

/// A finish's calls out ([`self`]): the code traded and checked, and the
/// server called with the new token. Nothing is kept here.
async fn trade(way: &WayIn, flow: &Flow, returned: &str) -> Result<Traded, Rejected> {
    let mut hidden: Vec<String> = flow.token_client.client_secret.iter().cloned().collect();
    let code = crate::remote_mcp::code_from_redirect(returned, &flow.start, &flow.issuer).map_err(|why| failed(why, &hidden))?;
    hidden.push(code.clone());
    // Both made before the code is traded: a code is good once, so nothing
    // that can fail here may come after it.
    let transport = way.remote_mcp_oauth.transport(&way.trusted).map_err(|why| Rejected::Failed { error: why })?;
    let probe_transport = way.remote_mcp_oauth.probe_transport(&way.trusted).map_err(|why| Rejected::Failed { error: why })?;
    let tokens: Tokens = exchange_code(&transport, &flow.token_client, &code, &flow.start.verifier, &flow.start.redirect_uri, &flow.start.resource).await.map_err(|why| failed(why, &hidden))?;
    hidden.extend([Some(tokens.access_token.clone()), tokens.refresh_token.clone()].into_iter().flatten());
    verify_token_audience(&tokens.access_token, &flow.start.resource, &flow.issuer, &flow.token_client.token_audiences, flow.token_client.allow_issuer_subdomain_audiences, flow.token_client.allow_named_audiences).map_err(|why| failed(why, &hidden))?;
    held_to_level(flow, &tokens.scope)?;
    let now = way.clock.now();
    let kept = RemoteMcpTokens {
        access_token: tokens.access_token.clone(),
        refresh_token: tokens.refresh_token.clone(),
        expires_at_ms: tokens.expires_in.map(|secs| now.saturating_add(secs.saturating_mul(1000))),
        token_type: "Bearer".into(),
        granted_scope: KeptGrant::of(&tokens.scope),
        signed_in_scopes: flow.requested_scopes.clone(),
        issuer: flow.issuer.clone(),
        token_endpoint: flow.token_client.token_endpoint.clone(),
        client_id: flow.token_client.client_id.clone(),
        client_secret: flow.token_client.client_secret.clone().filter(|_| flow.token_client.method != TokenEndpointAuthMethod::None),
        auth_method: flow.token_client.method,
        resource: flow.start.resource.clone(),
        token_audiences: flow.token_client.token_audiences.clone(),
        allow_issuer_subdomain_audiences: flow.token_client.allow_issuer_subdomain_audiences,
        allow_named_audiences: flow.token_client.allow_named_audiences,
        registered_redirect: flow.registered_redirect.clone(),
        registered_scopes: flow.registered_scopes.clone(),
        bundle_resources: flow.bundle_resources.clone(),
        confidential: None,
    };
    // The server called with the new sign-in before anything is kept: one
    // it will not take is never kept, and one kept before is left as it is.
    let mut tool_count = probe_tools(&probe_transport, &flow.mcp_url, &flow.headers, &kept.access_token).await.map_err(|why| failed(format!("{} did not take the new sign-in: {why}", flow.integration_id), &hidden))?;
    // A bundle's other servers counted where they answer, all at once and
    // each within its own bound: one the account has not turned on (an API
    // not enabled), or one that stalls, leaves the rest usable and never
    // holds the sign-in past FINISH_WITHIN.
    tool_count = tool_count.saturating_add(probe_bundle(&probe_transport, &flow.bundle_urls, &flow.headers, &kept.access_token, BUNDLE_PROBE_WITHIN).await);
    Ok(Traded { kept, tool_count, hidden })
}

/// A finish's own tail, after its calls out: the profile's level, the
/// sign-in kept and the profile marked signed in, each checked again against
/// a cancel, a removal or a lowering meanwhile. The tools the server listed.
async fn keep(way: &WayIn, id: &str, flow: &Flow, traded: Traded) -> Result<u64, Rejected> {
    let Traded { kept, tool_count, hidden } = traded;
    let now = way.clock.now();
    // The profile's level first: a lower one wipes what was kept for it
    // ([`narrowing`]), so the sign-in is kept only after.
    let row = brought_to_level(way, id, flow, &hidden).await?;
    let key = crate::remote_mcp::token_key(&flow.integration_id, flow.profile_id.as_deref());
    #[cfg(test)]
    tests::meanwhile(way, &flow.member, tests::Seam::Turn).await;
    // From the profile looked at to it marked, no level changes.
    let level_turn = way.remote_mcp_oauth.level_turn(&key);
    let _level = level_turn.lock().await;
    let store = RemoteMcpTokenStore::new(way.keys.clone());
    // Called off, its profile removed, moved to another server or lowered
    // before its turn came: never kept, not even for a moment (a call or a
    // renewal reads what is kept without this turn), nor over one kept since.
    let after = after_of(way, row.as_ref(), flow).await;
    if after != After::Kept || !way.remote_mcp_oauth.holds(id) {
        if let (After::Lowered, Some(row), false) = (after, &row, store.holds(&key)) {
            mark_signed_out(way, &row.id, NARROWED_REASON).await;
        }
        return Err(Rejected::invalid(after.said()));
    }
    let version = store.save(&key, &kept, now).map_err(|why| Rejected::Failed { error: scrub_text(&why, &hidden) })?;
    #[cfg(test)]
    tests::meanwhile(way, &flow.member, tests::Seam::Kept).await;
    // Called off, its profile removed, moved to another server, or lowered
    // past this turn, while it was kept: let go again, so a stopped sign-in
    // is never left signed in, a removed profile leaves none behind, a
    // broader grant never stays under a narrower profile, and another
    // server's sign-in is never left under a moved one. A removed profile
    // has no row left to mark.
    let after = after_of(way, row.as_ref(), flow).await;
    let stopped = !way.remote_mcp_oauth.holds(id);
    if stopped || after != After::Kept {
        let gone = let_go_kept(&store, &key, &kept, version);
        if gone {
            sessions_ended(way, &key);
        }
        let reason = match after {
            After::Removed => None,
            After::Moved => Some(MOVED_REASON),
            After::Lowered => Some(NARROWED_REASON),
            After::Kept => Some("Signed out"),
        };
        // Never where another sign-in stands in its place: that one is good.
        if let (Some(row), Some(reason), true) = (&row, reason, gone) {
            mark_signed_out(way, &row.id, reason).await;
        }
        return Err(Rejected::invalid(after.said()));
    }
    if let Some(row) = &row {
        let checked = Command::HubIntegrationProfileChecked(pill_proto::IntegrationProfileChecked::found(row.id.clone(), ProfileAuthState::Ok, None));
        match way.record.hub(way.command_id("remote-mcp-signed-in", row.id.as_str()), checked).await {
            Ok(_) => wipe_machine(way, &row.id).await,
            Err(err) => eprintln!("pill-hub: profile {}'s sign-in could not be marked: {err}", row.id),
        }
        // Moved between the look above and the mark: the move's own sign-out
        // ([`signed_out_by_move`]) came before the mark, so it is said again.
        // One that lands after this look comes after the mark, and says so.
        let wanted = row.id.clone();
        let now_row = way.record.read(move |store| store.find::<IntegrationProfileRow>(wanted.as_str())).await.ok().flatten();
        if now_row.is_some_and(|now_row| !still_names(way, &now_row, flow)) {
            if let_go_kept(&store, &key, &kept, version) {
                sessions_ended(way, &key);
                mark_signed_out(way, &row.id, MOVED_REASON).await;
            }
            return Err(Rejected::invalid(MOVED_MEANWHILE));
        }
    }
    if let Some(mcp) = way.mcp.get() {
        mcp.refresh_soon();
    }
    Ok(tool_count)
}

/// Lets the sign-in just kept under `key` go: `kept`, as `version`, or what a
/// renewal has made of it since. One another sign-in put in its place is left
/// as it is: false, for that one alone (true where the key store fails, which
/// is logged: the profile is told all the same).
fn let_go_kept(store: &RemoteMcpTokenStore, key: &str, kept: &RemoteMcpTokens, mut version: u64) -> bool {
    loop {
        match store.remove_if(key, version) {
            Ok(true) => return true,
            Ok(false) => {}
            Err(err) => {
                eprintln!("pill-hub: a hosted MCP server's sign-in ({key}) could not be let go: {err}");
                return true;
            }
        }
        match store.load(key) {
            // A renewal keeps all of these ([`RemoteMcpTokens::renewed`]).
            Some((now, newer)) if (&now.client_id, &now.issuer, &now.resource, &now.signed_in_scopes) == (&kept.client_id, &kept.issuer, &kept.resource, &kept.signed_in_scopes) => version = newer,
            Some(_) => return false,
            None => return !store.holds(key),
        }
    }
}

/// How many times a finish reads and changes a profile that keeps changing
/// under it ([`brought_to_level`]) before it gives up.
pub(crate) const UPDATE_TRIES: usize = 3;

/// What a sign-in whose profile was lowered under it is told.
pub(crate) const LOWERED_MEANWHILE: &str = "the profile's level was lowered while it signed in: sign in again";

/// A finish's profile brought to the sign-in's level, and in the same change
/// rid of the values an earlier manifest left on it ([`migrated_fields`]):
/// its row as read, none for a sign-in of no profile.
///
/// Changed only as it was read (an [`pill_proto::Expect`] of its revision):
/// one that changed in between is read, checked and worked out again, at most
/// [`UPDATE_TRIES`] times, so a change made meanwhile is never written over.
/// Each time, nothing is changed for a sign-in called off, a profile removed,
/// one whose server address changed ([`still_names`]), or one lowered since
/// the sign-in started ([`lowered_meanwhile`]).
async fn brought_to_level(way: &WayIn, id: &str, flow: &Flow, hidden: &[String]) -> Result<Option<IntegrationProfileRow>, Rejected> {
    let mut tries = 0;
    loop {
        tries += 1;
        // Called off meanwhile: nothing kept.
        if !way.remote_mcp_oauth.holds(id) {
            return Err(Rejected::invalid("that sign-in was stopped"));
        }
        let Some(wanted) = flow.profile_id.clone() else { return Ok(None) };
        let read = way.record.read(move |store| store.find::<IntegrationProfileRow>(wanted.as_str())).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
        let Some(row) = read else { return Err(Rejected::invalid("that profile was removed while it signed in")) };
        let migrated = way.custom_plugins.for_owner().get(&flow.integration_id).and_then(|entry| migrated_fields(entry, flow, &row));
        // Its server's address changed while it signed in: nothing kept, and
        // whatever is kept for the address it names now is left as it is.
        // Checked on the values the profile keeps once migrated (a select
        // option no longer offered gives way to what this sign-in was given).
        if !still_names_with(way, &row, flow, migrated.as_ref().unwrap_or(&row.fields)) {
            return Err(Rejected::invalid(MOVED_MEANWHILE));
        }
        if lowered_meanwhile(flow, row.capability_tier) {
            // Lowering it let go what was kept before ([`narrow`]): a sign-in
            // kept now was made since, at the lower level, and stands.
            mark_unless_kept(way, &crate::remote_mcp::token_key(&flow.integration_id, Some(row.id.as_str())), &row.id, NARROWED_REASON).await;
            return Err(Rejected::invalid(LOWERED_MEANWHILE));
        }
        let mut update = serde_json::Map::new();
        if row.capability_tier != flow.tier {
            update.insert("capability_tier".into(), json!(flow.tier.as_str()));
        }
        match migrated {
            Some(fields) if fields.is_empty() => {
                update.insert("clear".into(), json!(["fields"]));
            }
            Some(fields) => {
                update.insert("fields".into(), json!(fields));
            }
            None => {}
        }
        if update.is_empty() {
            return Ok(Some(row));
        }
        update.insert("profile".into(), json!(row.id.as_str()));
        #[cfg(test)]
        tests::meanwhile(way, &flow.member, tests::Seam::Level).await;
        let as_read = vec![pill_proto::Expect { row: pill_proto::RowRef::new(pill_proto::RowKind::IntegrationProfile, row.id.as_str()), rev: row.rev }];
        let sent: Step<'_> = Box::pin(way.send_now(Actor::Member { member: flow.member.clone() }, None, "integration.profile_update", Value::Object(update), as_read));
        match sent.await {
            Ok(_) => return Ok(Some(row)),
            Err(Rejected::Expect { .. }) if tries < UPDATE_TRIES => {}
            Err(why) => return Err(failed(format!("the profile could not be updated: {why}"), hidden)),
        }
    }
}

/// Whether a profile now at `level` was lowered since `flow` started, below
/// what it signs in at: it is never raised back, nor its broader sign-in
/// kept. One still as it started is raised as asked; one no lower than the
/// sign-in itself (a legacy `admin` lowered to the `standard` it signs in
/// at) takes it.
fn lowered_meanwhile(flow: &Flow, level: CapabilityTier) -> bool {
    flow.started_tier.is_some_and(|started| lowered_since(started, level, flow.tier))
}

/// [`lowered_meanwhile`], of any sign-in the hub runs: one started with its
/// profile at `started`, to sign in at `tier`, the profile now at `level`.
pub(crate) fn lowered_since(started: CapabilityTier, level: CapabilityTier, tier: CapabilityTier) -> bool {
    level < started && level < tier
}

/// A profile signed in to its hosted server, wiped off the machine it names:
/// a program it ran as before (a CLI with a pasted key) kept its key there,
/// which nothing uses or shows any more. The hub alone calls a hosted server
/// (`hub_direct`), so nothing of this sign-in is on a machine. Only once the
/// sign-in is kept and marked, so one that fails or is called off loses
/// nothing; best effort, in a task of its own.
async fn wipe_machine(way: &WayIn, profile: &pill_proto::IntegrationProfileId) {
    let wanted = profile.clone();
    let target = way
        .record
        .read(move |store| match store.find::<IntegrationProfileRow>(wanted.as_str())? {
            Some(row) => crate::integrations::wipe_target(store, &row),
            None => Ok(None),
        })
        .await;
    match target {
        Ok(target) => crate::integrations::spawn_wipe_profiles(way, target.into_iter().collect()),
        Err(err) => eprintln!("pill-hub: profile {profile}'s machine could not be read, so it was not wiped: {err}"),
    }
}

/// What a profile's values become as its sign-in is kept, where an earlier
/// manifest left it names its way in no longer declares
/// ([`pill_plugin::integration::IntegrationManifest::declared_profile_fields`])
/// or a value no longer taken (a select's option since gone). The first of
/// these the profile would take:
///
/// - those it still declares and, where they alone would not do (a field
///   asked for since), what this sign-in was given for the ones missing;
/// - those it still declares, alone;
/// - what this sign-in was given, whole.
///
/// None where its values are good as they are (its own to change, never this
/// sign-in's), nor where none of these would be taken: a sign-in the server
/// took is never lost to them.
fn migrated_fields(entry: &Entry, flow: &Flow, row: &IntegrationProfileRow) -> Option<BTreeMap<String, String>> {
    // By the way in the profile has now, moved or not since the start.
    let provider = row.provider.as_deref().or(flow.provider.as_deref());
    // Checked as the update itself will be, by the way in the profile keeps.
    let taken = |fields: &BTreeMap<String, String>| crate::integrations::check_profile_values_of(entry, row.provider.as_deref(), fields).is_ok();
    let declared = entry.manifest.declared_profile_fields(provider, &row.fields);
    if declared == row.fields && taken(&declared) {
        return None;
    }
    let mut filled = declared.clone();
    // Asked of the manifest too: a profile left with no value at all is taken
    // as it is, though a field it needs was given now.
    if !taken(&declared) || entry.manifest.check_profile_fields(provider, &declared).is_err() {
        for (name, value) in &flow.fields {
            filled.entry(name.clone()).or_insert_with(|| value.clone());
        }
    }
    [filled, declared, flow.fields.clone()].into_iter().find(|fields| *fields != row.fields && taken(fields))
}

/// How a profile stood once its sign-in was kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum After {
    Kept,
    Removed,
    Lowered,
    Moved,
}

/// What a sign-in whose profile names another address by the time it is
/// finished is told.
const MOVED_MEANWHILE: &str = "the profile's server address changed while it signed in: sign in again";

/// Whether the profile, as `row` has it now, still names the server `flow`
/// signed in at (its host and port): under the way in it signed in with
/// where the row names none.
fn still_names(way: &WayIn, row: &IntegrationProfileRow, flow: &Flow) -> bool {
    still_names_with(way, row, flow, &row.fields)
}

/// Whether `row` with `fields` still names the server `flow` signed in at.
fn still_names_with(way: &WayIn, row: &IntegrationProfileRow, flow: &Flow, fields: &BTreeMap<String, String>) -> bool {
    let provider = row.provider.as_deref().or(flow.provider.as_deref());
    server_of_fields(way, &row.integration_id, provider, fields).is_some_and(|url| same_origin(&url, &flow.mcp_url))
}

/// The hosted server's address a profile's values make now (a bundle's
/// first, where its sign-in is found), taking only the fields its way in
/// still declares — matching `start` for profiles kept from an older CLI
/// manifest; none where they make none.
fn server_of(way: &WayIn, row: &IntegrationProfileRow, provider: Option<&str>) -> Option<String> {
    server_of_fields(way, &row.integration_id, provider, &row.fields)
}

fn server_of_fields(way: &WayIn, integration_id: &str, provider: Option<&str>, fields: &BTreeMap<String, String>) -> Option<String> {
    let entry = way.custom_plugins.for_owner().get(&integration_id.to_lowercase())?.clone();
    let provider = provider.map(str::trim).filter(|provider| !provider.is_empty());
    let fields = entry.manifest.declared_profile_fields(provider, fields);
    entry.remote_mcp_endpoints(provider, &fields).ok()?.into_iter().next().map(|endpoint| endpoint.url)
}

impl After {
    /// What a finish that keeps nothing says; still `Kept`, it was called
    /// off.
    fn said(self) -> &'static str {
        match self {
            After::Removed => "that profile was removed while it signed in",
            After::Moved => MOVED_MEANWHILE,
            After::Lowered => LOWERED_MEANWHILE,
            After::Kept => "that sign-in was stopped",
        }
    }
}

/// How the profile a sign-in (`flow`) is for (`row`, as it was read) stands
/// now. One that does not read is taken as removed: nothing is kept for it.
async fn after_of(way: &WayIn, row: Option<&IntegrationProfileRow>, flow: &Flow) -> After {
    let Some(row) = row else { return After::Kept };
    let wanted = row.id.clone();
    match way.record.read(move |store| store.find::<IntegrationProfileRow>(wanted.as_str())).await {
        Ok(Some(now_row)) if !still_names(way, &now_row, flow) => After::Moved,
        Ok(Some(now_row)) if now_row.capability_tier < flow.tier => After::Lowered,
        Ok(Some(_)) => After::Kept,
        Ok(None) | Err(_) => After::Removed,
    }
}

/// A Read-only grant held by scopes (`oauth_scopes`, `both`) refused where
/// the server granted more than was asked for, or (`require_granted_scope`)
/// said nothing of it: fail-closed, never kept.
fn held_to_level(flow: &Flow, granted: &GrantedScope) -> Result<(), Rejected> {
    use pill_plugin::integration::ReadOnlyEnforcement;
    if flow.tier != CapabilityTier::ReadOnly || flow.auth.enforcement == ReadOnlyEnforcement::ToolAnnotations {
        return Ok(());
    }
    let within = if flow.auth.require_granted_scope { granted.within_required(&flow.requested_scopes) } else { granted.within(&flow.requested_scopes) };
    if within {
        Ok(())
    } else {
        Err(Rejected::invalid("the server granted more than reading, or did not say what it granted: a Read-only sign-in is not kept"))
    }
}

/// How long each of a bundle's other servers is given to take a new
/// sign-in and list its tools ([`probe_bundle`]).
pub const BUNDLE_PROBE_WITHIN: Duration = Duration::from_secs(8);

/// A bundle's other servers (`urls`) each called with a new sign-in as
/// [`probe_tools`] calls one, all at the same time and each for at most
/// `each`: the tools of those that answered, counted. One that refuses it,
/// fails or does not answer in time counts none and holds up none of the
/// rest.
pub async fn probe_bundle<T: Transport>(transport: &T, urls: &[String], headers: &BTreeMap<String, String>, bearer: &str, each: Duration) -> u64 {
    let probes = urls.iter().map(|url| async move { tokio::time::timeout(each, probe_tools(transport, url, headers, bearer)).await });
    futures_util::future::join_all(probes).await.into_iter().filter_map(|probed| probed.ok().and_then(Result::ok)).fold(0u64, u64::saturating_add)
}

/// A hosted server called once with a new sign-in, as the hub calls it:
/// `initialize`, `notifications/initialized`, then every page of
/// `tools/list` (at most [`PROBE_PAGES_MOST`], and as many tools as a
/// proxied session keeps); the session ended after. Every request carries
/// the manifest's fixed `headers`. The tools kept, counted.
pub async fn probe_tools<T: Transport>(transport: &T, url: &str, headers: &BTreeMap<String, String>, bearer: &str) -> Result<u64, String> {
    probe_tools_as(transport, url, headers, Some(bearer)).await
}

/// [`probe_tools`] with a token or none: a server that signs in with
/// nothing (the hub's health check, `crate::integrations::health`) is
/// called with no `Authorization`.
pub async fn probe_tools_as<T: Transport>(transport: &T, url: &str, headers: &BTreeMap<String, String>, bearer: Option<&str>) -> Result<u64, String> {
    probe_session(transport, url, bearer.map(McpAuth::bearer), headers, None).await.map(|tools| tools.len() as u64)
}

/// [`probe_tools`] under any sign-in ([`McpAuth`]: an API key too, or none), its
/// tools as listed, within what a proxied session keeps of them
/// ([`crate::mcp_proxy::TOOLS_KEPT_MOST`],
/// [`crate::mcp_proxy::TOOLS_CACHE_BYTES_MOST`]): a longer list is read no
/// further and is no failure; and, where `call` names one, that tool called once with
/// its fixed arguments before the session ends: only where `policy` lets it
/// through at the server's own list ([`crate::remote_mcp::authorize_tool_call`]),
/// and passing only where its answer is neither a JSON-RPC error nor
/// `isError`. A `401` anywhere is "it refused the key". No error repeats
/// the secret or what the server said.
pub async fn probe_session<T: Transport>(transport: &T, url: &str, auth: Option<McpAuth<'_>>, headers: &BTreeMap<String, String>, call: Option<(&pill_plugin::integration::McpTestTool, &crate::remote_mcp::ToolPolicy)>) -> Result<Vec<Value>, String> {
    let refused = if auth.is_none_or(|auth| auth.header() == "authorization") && call.is_none() { "it refused the token" } else { "it refused the key" };
    let init = json!({
        "jsonrpc": "2.0",
        "id": "pill-hub-probe-init",
        "method": "initialize",
        "params": { "protocolVersion": PROBE_PROTOCOL_VERSION, "capabilities": {}, "clientInfo": { "name": CLIENT_NAME, "version": env!("CARGO_PKG_VERSION") } }
    });
    let opened = mcp_post(transport, url, auth, headers, None, None, &init, PROBE_MOST).await?;
    if opened.unauthorized() {
        return Err(refused.into());
    }
    let answer = opened.answers.iter().find(|answer| answer.get("id").and_then(Value::as_str) == Some("pill-hub-probe-init"));
    let Some(result) = answer.filter(|answer| answer.get("error").is_none()).and_then(|answer| answer.get("result")) else { return Err("it did not open a session".into()) };
    let protocol = result.get("protocolVersion").and_then(Value::as_str).filter(|version| version.len() <= 32 && version.bytes().all(|b| b.is_ascii_graphic())).map(str::to_owned);
    let session = opened.session_id.clone();
    let initialized = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    let _ = mcp_post(transport, url, auth, headers, session.as_deref(), protocol.as_deref(), &initialized, PROBE_MOST).await;
    let mut tools: Vec<Value> = Vec::new();
    let mut bytes = 0usize;
    let mut cursor: Option<Value> = None;
    let mut listed = Err("it did not list its tools".to_owned());
    for page in 0..PROBE_PAGES_MOST {
        let id = format!("pill-hub-probe-list-{page}");
        let params = cursor.as_ref().map_or_else(|| json!({}), |cursor| json!({ "cursor": cursor }));
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": "tools/list", "params": params });
        let posted = match mcp_post(transport, url, auth, headers, session.as_deref(), protocol.as_deref(), &message, PROBE_MOST).await {
            Ok(posted) => posted,
            Err(why) => {
                listed = Err(why);
                break;
            }
        };
        if posted.unauthorized() {
            listed = Err(refused.into());
            break;
        }
        let answer = posted.answers.into_iter().find(|answer| answer.get("id").and_then(Value::as_str) == Some(id.as_str()));
        let Some(result) = answer.as_ref().filter(|answer| answer.get("error").is_none()).and_then(|answer| answer.get("result")) else {
            listed = Err("it did not list its tools".into());
            break;
        };
        let full = crate::mcp_proxy::take_page(&mut tools, &mut bytes, result);
        listed = Ok(());
        cursor = result.get("nextCursor").filter(|cursor| !cursor.is_null()).cloned();
        if cursor.is_none() || full {
            break;
        }
    }
    if let (Ok(()), Some((tool, policy))) = (&listed, call) {
        listed = probe_call(transport, url, auth, headers, session.as_deref(), protocol.as_deref(), &tools, tool, policy, refused).await;
    }
    if let Some(session) = &session {
        mcp_delete(transport, url, auth, headers, session).await;
    }
    listed.map(|()| tools)
}

/// The probe's one tool call ([`probe_session`]).
#[allow(clippy::too_many_arguments)]
async fn probe_call<T: Transport>(transport: &T, url: &str, auth: Option<McpAuth<'_>>, headers: &BTreeMap<String, String>, session: Option<&str>, protocol: Option<&str>, tools: &[Value], tool: &pill_plugin::integration::McpTestTool, policy: &crate::remote_mcp::ToolPolicy, refused: &str) -> Result<(), String> {
    crate::remote_mcp::authorize_tool_call(&tool.name, tools, policy).map_err(|_| format!("its check tool {} is not one this server lists for reading", tool.name))?;
    let message = json!({ "jsonrpc": "2.0", "id": "pill-hub-probe-call", "method": "tools/call", "params": { "name": tool.name, "arguments": tool.arguments } });
    let posted = mcp_post(transport, url, auth, headers, session, protocol, &message, PROBE_MOST).await?;
    if posted.unauthorized() {
        return Err(refused.into());
    }
    let answer = posted.answers.into_iter().find(|answer| answer.get("id").and_then(Value::as_str) == Some("pill-hub-probe-call"));
    match answer.as_ref().and_then(|answer| if answer.get("error").is_some() { None } else { answer.get("result") }) {
        Some(result) if result.get("isError").and_then(Value::as_bool) != Some(true) => Ok(()),
        _ => Err(format!("its check ({}) did not pass", tool.name)),
    }
}

// --------------------------------------------- sign-ins let go with their profile

/// The sign-ins a profile's removal or a connection's disconnect leaves in
/// the key store, read before the command is applied: the profile's own
/// (`remote_mcp:<integration>:<profile id>`), and the integration's default
/// one (`remote_mcp:<integration>:default`) where its connection goes, or
/// its last profile does.
pub fn sign_in_keys(store: &SqliteStore, command: &Command) -> Result<Vec<String>, pill_record::StoreError> {
    let mut keys = Vec::new();
    match command {
        Command::IntegrationProfileRemove(remove) => {
            if let Some(profile) = store.find::<IntegrationProfileRow>(remove.profile.as_str())? {
                keys.push(crate::remote_mcp::token_key(&profile.integration_id, Some(profile.id.as_str())));
                let others = store.all::<IntegrationProfileRow>()?.into_iter().filter(|p| p.integration_id == profile.integration_id && p.id != profile.id).count();
                if others == 0 {
                    keys.push(crate::remote_mcp::token_key(&profile.integration_id, None));
                }
            }
        }
        Command::IntegrationDisconnect(disconnect) => {
            if let Some(connection) = store.find::<IntegrationConnectionRow>(disconnect.connection.as_str())? {
                for profile in store.all::<IntegrationProfileRow>()?.into_iter().filter(|p| p.integration_id == connection.integration_id) {
                    keys.push(crate::remote_mcp::token_key(&profile.integration_id, Some(profile.id.as_str())));
                }
                keys.push(crate::remote_mcp::token_key(&connection.integration_id, None));
            }
        }
        _ => {}
    }
    Ok(keys)
}

/// Lets go of each sign-in in `keys` the key store keeps, of every session
/// the hub holds with a hosted server under one of them and every one a
/// program's MCP server has on its machine, and of what a program's machines
/// were handed ([`crate::integrations::oauth_pkce::let_go_soon`]: after any
/// finish or delivery of it under way, never waited for here). Whether all
/// that was kept is gone.
pub fn forget_sign_ins(way: &WayIn, keys: &[String]) -> bool {
    let mut all = true;
    for key in keys {
        // What each machine was handed of a program's own sign-in
        // (`oauth_pkce`), so one signed in again is always handed over.
        way.remote_mcp_oauth.cli.forget_marks(key);
        if way.keys.secret_set_at(key).is_none() {
            continue;
        }
        if let Err(err) = way.keys.drop_secret(key) {
            eprintln!("pill-hub: a hosted MCP server's sign-in ({key}) could not be let go: {err}");
            all = false;
        }
    }
    if let Some(mcp) = way.mcp.get() {
        for key in keys {
            mcp.forget_remote_sign_in(key);
            if let Some((integration, profile)) = crate::integrations::oauth_pkce::of_key(key) {
                mcp.end_profile_sessions(&integration, &profile);
            }
        }
        mcp.refresh_soon();
    }
    for key in keys {
        crate::integrations::oauth_pkce::let_go_soon(way, key);
    }
    all
}

/// Ends every session the hub holds under the sign-in at `key`, let go.
fn sessions_ended(way: &WayIn, key: &str) {
    if let Some(mcp) = way.mcp.get() {
        mcp.forget_remote_sign_in(key);
        mcp.refresh_soon();
    }
}

/// The four commands of a hosted MCP server's sign-in run by the hub.
pub const COMMANDS: [&str; 4] = [REMOTE_MCP_OAUTH_START_COMMAND, REMOTE_MCP_OAUTH_POLL_COMMAND, REMOTE_MCP_OAUTH_FINISH_COMMAND, REMOTE_MCP_OAUTH_CANCEL_COMMAND];

/// What a profile is told when its level was lowered under a sign-in.
pub const NARROWED_REASON: &str = "Level lowered, sign in again";

/// What a profile is told when its values name another server than the one
/// it is signed in at (another company's subdomain, another region).
pub const MOVED_REASON: &str = "Server address changed, sign in again";

/// After an `integration.profile_update` that changed a profile's values: a
/// hosted MCP server's profile whose kept sign-in (or API key) was made for
/// another address than they make now is said to be signed out at once,
/// never still signed in until the next check, and the hub's sessions under
/// that sign-in end. The sign-in itself stays kept: it is never sent to the
/// new address ([`RemoteMcpTokens::signed_in_for`]), and is used again where
/// the profile names its own again.
pub(crate) async fn signed_out_by_move(way: &WayIn, profile: pill_proto::IntegrationProfileId) {
    let id = profile.clone();
    let Some(row) = way.record.read(move |store| store.find::<IntegrationProfileRow>(id.as_str())).await.ok().flatten() else { return };
    let Some(entry) = way.custom_plugins.for_owner().get(&row.integration_id.to_lowercase()).cloned() else { return };
    if entry.manifest.runtime.mode != RuntimeMode::RemoteMcp || row.auth_state == ProfileAuthState::Expired {
        return;
    }
    let key = crate::remote_mcp::token_key(&row.integration_id, Some(row.id.as_str()));
    let Some((kept, _)) = RemoteMcpTokenStore::new(way.keys.clone()).load(&key) else { return };
    if server_of(way, &row, entry.provider_of(Some(&row))).is_some_and(|url| kept.signed_in_for(&url)) {
        return;
    }
    if let Some(mcp) = way.mcp.get() {
        mcp.forget_remote_sign_in(&key);
        mcp.refresh_soon();
    }
    mark_signed_out(way, &profile, MOVED_REASON).await;
}

/// The key of the sign-in an `integration.profile_update` that names a level
/// is held to ([`narrow`]): a hosted MCP server's (`remote_mcp_oauth`), or a
/// program's own the hub runs, whether one is kept now or not (one may be
/// about to be). None for any other profile, nor for an API key
/// ([`crate::remote_mcp_key`]).
pub(crate) async fn narrowing(way: &WayIn, profile: pill_proto::IntegrationProfileId) -> Option<(pill_proto::IntegrationProfileId, String)> {
    let row = way.record.read(move |store| store.find::<IntegrationProfileRow>(profile.as_str())).await.ok().flatten()?;
    let entry = way.custom_plugins.for_owner().get(&row.integration_id)?.clone();
    let signs_in = if entry.manifest.runtime.mode == RuntimeMode::RemoteMcp {
        // An API key holds no level of its own: the hub holds each call to
        // the profile's level as it is made, so lowering it keeps the key.
        crate::integrations::remote_mcp_auth(&entry, row.provider.as_deref()).map(|auth| auth.signs_in && auth.api_key.is_none()).unwrap_or(true)
    } else {
        // A program's own sign-in the hub keeps: its scopes are its level's,
        // so a lower level signs it out as well.
        crate::integrations::oauth_pkce::signs_in(&entry, row.provider.as_deref())
    };
    signs_in.then(|| (row.id.clone(), crate::remote_mcp::token_key(&row.integration_id, Some(row.id.as_str()))))
}

/// The level `profile` is at now; none once it is removed.
async fn level_of(way: &WayIn, profile: &pill_proto::IntegrationProfileId) -> Result<Option<CapabilityTier>, Rejected> {
    let wanted = profile.clone();
    let row = way.record.read(move |store| store.find::<IntegrationProfileRow>(wanted.as_str())).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
    Ok(row.map(|row| row.capability_tier))
}

/// Whether the record makes `envelope`'s change as it is sent: the member's
/// own, or a thread's on his direct word (the record's own test,
/// `Store::thread_direct_auth_for`). Any other of a thread's is asked of him
/// first (his yes sends it again as him), and one told again is answered with
/// what it did the first time.
async fn made_as_sent(way: &WayIn, envelope: &pill_proto::Envelope) -> bool {
    let id = envelope.id.to_string();
    if way.record.read(move |store| store.recorded(&id)).await.unwrap_or(false) {
        return false;
    }
    match &envelope.actor {
        Actor::Member { .. } => true,
        Actor::Thread { thread } => way.thread_direct_auth(thread, &envelope.command).await.is_some(),
        _ => false,
    }
}

/// Lets go of what is kept under `key`: none where nothing was, else the
/// sign-in, where it read. One renewed between the two (a renewal takes no
/// turn) is read, and let go, as it is now.
fn take_kept(way: &WayIn, store: &RemoteMcpTokenStore, key: &str) -> Result<Option<Option<RemoteMcpTokens>>, String> {
    while let Some(version) = way.keys.secret_version(key) {
        let kept = store.load(key).filter(|(_, read)| *read == version).map(|(tokens, _)| tokens);
        if store.remove_if(key, version)? {
            return Ok(Some(kept));
        }
    }
    Ok(None)
}

/// How a profile stands once a lowering that let its sign-in go is answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stands {
    /// At the level it was signed in under, or a higher one.
    AsBefore,
    /// Lowered, by this change or another, or removed.
    Below,
    /// Not known: the record did not read.
    Unread,
}

/// `before`: its level as the lowering's turn came; `now`: what it is since
/// (none: removed).
fn how_it_stands(before: Option<CapabilityTier>, now: &Result<Option<CapabilityTier>, Rejected>) -> Stands {
    match now {
        Ok(Some(now)) if Some(*now) >= before => Stands::AsBefore,
        Ok(_) => Stands::Below,
        Err(_) => Stands::Unread,
    }
}

/// Keeps a sign-in again that a lowering let go and that was not made. Only
/// where nothing was kept since: a newer one, at whatever level, is never
/// written over. A profile's removal takes no turn, so one removed as this
/// was put back is looked for after: what its removal did not find is let go
/// and revoked here.
async fn put_back(way: &WayIn, store: &RemoteMcpTokenStore, profile: &pill_proto::IntegrationProfileId, key: &str, kept: RemoteMcpTokens) {
    let put = serde_json::to_string(&kept).map_err(|err| err.to_string()).and_then(|text| way.keys.put_hub_secret_if_absent(key, &text, way.clock.now()));
    let version = match put {
        Ok(Some(version)) => version,
        Ok(None) => return,
        Err(err) => {
            eprintln!("pill-hub: profile {profile}'s sign-in could not be kept again after its level was not lowered: {err}");
            return;
        }
    };
    if !matches!(level_of(way, profile).await, Ok(None)) {
        return;
    }
    match store.remove_if(key, version) {
        Ok(true) => {
            sessions_ended(way, key);
            crate::integrations::oauth_broker::spawn_revokes(way, vec![kept]);
        }
        // Its removal found it after all, and sees to it.
        Ok(false) => {}
        Err(err) => eprintln!("pill-hub: removed profile {profile}'s sign-in could not be let go: {err}"),
    }
}

/// An `integration.profile_update` that names a level, of a profile the hub
/// signs in ([`narrowing`]), applied so a broader sign-in never stays under a
/// narrower level and a refused change never signs it out. One at a time
/// with any other, and with a sign-in being kept
/// ([`RemoteMcpOauthRegistry::level_turn`]). Where it lowers the level the
/// profile is at once its turn comes:
///
/// - the sign-in kept under `key` is let go first; one that cannot be let go
///   refuses the change, its level left as it was;
/// - the change refused (or nothing to do), the sign-in is kept again as it
///   was, unless the profile was removed or lowered all the same meanwhile;
/// - the change made, the hub's sessions under it end and the profile is
///   told to sign in again ([`NARROWED_REASON`]), only where one was kept.
///
/// One that lowers nothing by then (another lowered it first, and a sign-in
/// at that level may be kept since) lets nothing go. Nor does one that is not
/// made as it is sent ([`made_as_sent`]): a thread's that is only asked of
/// the member, or one told again after the level was raised since.
pub(crate) async fn narrow(way: &WayIn, envelope: pill_proto::Envelope, profile: pill_proto::IntegrationProfileId, key: String) -> Result<Applied, Rejected> {
    let store = RemoteMcpTokenStore::new(way.keys.clone());
    let target = match &envelope.command {
        Command::IntegrationProfileUpdate(update) => update.capability_tier,
        _ => None,
    };
    let level_turn = way.remote_mcp_oauth.level_turn(&key);
    let level = level_turn.lock().await;
    let before = level_of(way, &profile).await?;
    let lowers = before.zip(target).is_some_and(|(before, target)| target < before);
    let first = lowers && made_as_sent(way, &envelope).await;
    // Where its machine keeps it, before a change that may move it as well.
    let held = if lowers { crate::integrations::oauth_pkce::held_at(way, &profile).await } else { None };
    let mut taken = if first {
        take_kept(way, &store, &key).map_err(|err| Rejected::Failed { error: format!("the profile's sign-in could not be let go, so its level was not lowered: {err}") })?
    } else {
        None
    };
    #[cfg(test)]
    let owner = envelope.actor.member().cloned();
    #[cfg(test)]
    if let Some(member) = &owner {
        tests::meanwhile(way, member, tests::Seam::Narrow).await;
    }
    let applied = way.apply_now(envelope).await;
    let made = matches!(&applied, Ok(done) if !done.replayed && matches!(done.output, Output::Done));
    // A thread's taken to be asked about, made all the same (the member's
    // word reached its turn in between): let go now, never left.
    let mut stuck = false;
    if lowers && made && !first {
        taken = take_kept(way, &store, &key).unwrap_or_else(|err| {
            eprintln!("pill-hub: profile {profile}'s level was lowered, but its sign-in could not be let go: {err}");
            stuck = true;
            Some(None)
        });
    }
    let Some(kept) = taken else { return applied };
    // Not lowered by this change: kept again only where the profile still
    // stands at the level it was signed in under. One removed, or lowered
    // all the same, never gets the broader sign-in back; nor one whose level
    // cannot be read.
    let now = if made { Ok(target) } else { level_of(way, &profile).await };
    let stands = how_it_stands(before, &now);
    if stands == Stands::AsBefore {
        #[cfg(test)]
        if let Some(member) = &owner {
            tests::meanwhile(way, member, tests::Seam::PutBack).await;
        }
        if let Some(kept) = kept {
            put_back(way, &store, &profile, &key, kept).await;
        }
        return applied;
    }
    let now = now.ok().flatten();
    sessions_ended(way, &key);
    // Revoked at its vendor as one removed is, unless a sign-in of this
    // profile is being finished, which may be what lowered it: that one may
    // be to the same company, and sees to this one however it ends itself.
    // Never while the profile does not read: it may stand as it did.
    if stands == Stands::Below {
        let mine = way.remote_mcp_oauth.cli.leave_to_finish(profile.as_str(), kept.into_iter().collect());
        crate::integrations::oauth_broker::spawn_revokes(way, mine);
    }
    if stuck || !store.holds(&key) {
        match stands {
            Stands::Unread => mark_signed_out(way, &profile, "Signed out").await,
            _ if now.is_some() => mark_signed_out(way, &profile, NARROWED_REASON).await,
            _ => {}
        }
    }
    // One removed gives back what it holds with its removal.
    let owed = held.filter(|_| stands == Stands::Unread || now.is_some()).map(|held| crate::integrations::oauth_pkce::owed_back(way, &held));
    // Before a machine is waited on.
    drop(level);
    #[cfg(test)]
    if let Some(member) = &owner {
        tests::meanwhile(way, member, tests::Seam::Lowered).await;
    }
    if let Some(owed) = owed {
        crate::integrations::oauth_pkce::give_back(way, &owed).await;
    }
    if stands == Stands::Unread {
        return applied;
    }
    // Its sign-in let go: what a retention-bound integration lets Pill keep
    // of that profile's data goes with it.
    let id = profile.clone();
    let scope = way
        .record
        .read(move |store| Ok(store.find::<pill_proto::IntegrationProfileRow>(id.as_str())?.map(|row| crate::retention::profile_scope(store, &row))))
        .await
        .ok()
        .flatten();
    if let Some(scope) = scope {
        if let Some(entry) = crate::retention::bound_entry(way, &scope.integration_id) {
            crate::retention::on_disconnect(way, scope, entry);
        }
    }
    applied
}

/// [`mark_signed_out`], only where no sign-in is kept under `key`: one kept
/// since (at the level the profile was lowered to) is good, and stands.
pub(crate) async fn mark_unless_kept(way: &WayIn, key: &str, profile: &pill_proto::IntegrationProfileId, reason: &str) {
    let level_turn = way.remote_mcp_oauth.level_turn(key);
    let _level = level_turn.lock().await;
    if way.keys.secret_set_at(key).is_none() {
        mark_signed_out(way, profile, reason).await;
    }
}

/// A profile whose sign-in was let go, kept so on its row
/// (`hub.integration_profile_checked`: expired, with `reason`). Best effort.
pub(crate) async fn mark_signed_out(way: &WayIn, profile: &pill_proto::IntegrationProfileId, reason: &str) {
    let command = Command::HubIntegrationProfileChecked(pill_proto::IntegrationProfileChecked::quiet(profile.clone(), ProfileAuthState::Expired, Some(reason.to_owned())));
    let id = way.command_id("remote-mcp-narrowed", profile.as_str());
    if let Err(err) = way.record.hub(id, command).await {
        eprintln!("pill-hub: profile {profile}'s sign-out could not be kept: {err}");
    }
}

/// A registry with one flow of `state` waiting: for the front's tests.
#[cfg(test)]
pub(crate) fn waiting_for_tests(state: &str) -> RemoteMcpOauthRegistry {
    let registry = RemoteMcpOauthRegistry::default();
    let _ = registry.add("rmo_front", tests::flow(tests::OWNER, state));
    registry
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::remote_mcp::{start_authorization, AuthorizationServer, RESPONSE_MOST};

    pub(super) const OWNER: &str = "mem_01ARZ3NDEKTSV4RRFFQ69G5F01";
    const OTHER: &str = "mem_01ARZ3NDEKTSV4RRFFQ69G5F02";

    /// A bundle's servers as [`probe_tools`] finds them: each lists two
    /// tools, but one (`stall`) never answers and one (`refuse`) refuses
    /// the token.
    struct BundleServers;

    impl crate::remote_mcp::Transport for BundleServers {
        async fn send(&self, request: crate::remote_mcp::HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
            if request.url.contains("stall") {
                std::future::pending::<()>().await;
            }
            if request.url.contains("refuse") {
                return Ok(crate::remote_mcp::HttpResponse { status: 401, ..Default::default() });
            }
            let message: Value = serde_json::from_slice(&request.body).unwrap_or_default();
            let id = message.get("id").cloned().unwrap_or(Value::Null);
            let result = match message["method"].as_str() {
                Some("initialize") => json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "x" } }),
                Some("tools/list") => json!({ "tools": [{ "name": "a" }, { "name": "b" }] }),
                _ => return Ok(crate::remote_mcp::HttpResponse { status: 202, ..Default::default() }),
            };
            let body = json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string().into_bytes();
            Ok(crate::remote_mcp::HttpResponse { status: 200, headers: vec![("content-type".into(), "application/json".into())], body })
        }
    }

    /// A server that lists its tools to anyone and takes its API key only on
    /// a call, as Browser Use Cloud's: `x-api-key` checked, every request
    /// recorded.
    #[derive(Default)]
    struct KeyServer {
        seen: Mutex<Vec<(String, Option<String>)>>,
    }

    impl crate::remote_mcp::Transport for KeyServer {
        async fn send(&self, request: crate::remote_mcp::HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
            let message: Value = serde_json::from_slice(&request.body).unwrap_or_default();
            let method = message["method"].as_str().unwrap_or(request.method).to_owned();
            self.seen.lock().unwrap().push((method.clone(), request.header("x-api-key").map(str::to_owned)));
            let id = message.get("id").cloned().unwrap_or(Value::Null);
            let result = match method.as_str() {
                "initialize" => json!({ "protocolVersion": "2024-11-05", "capabilities": {}, "serverInfo": { "name": "keyed" } }),
                "tools/list" => json!({ "tools": [{ "name": "list_things" }, { "name": "make_thing" }] }),
                "tools/call" if request.header("x-api-key") != Some("good-key-123") => return Ok(crate::remote_mcp::HttpResponse { status: 401, ..Default::default() }),
                "tools/call" if message["params"]["name"] == "list_things" => json!({ "content": [{ "type": "text", "text": "[]" }] }),
                "tools/call" => json!({ "content": [{ "type": "text", "text": "no" }], "isError": true }),
                _ => return Ok(crate::remote_mcp::HttpResponse { status: 202, ..Default::default() }),
            };
            let body = json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string().into_bytes();
            Ok(crate::remote_mcp::HttpResponse { status: 200, headers: vec![("content-type".into(), "application/json".into())], body })
        }
    }

    /// A key is proved by its one read-only call, never by a listing anyone
    /// gets: a wrong key fails at the call, a check tool off the Read-only
    /// allowlist is never called, and no error repeats the key.
    #[tokio::test]
    async fn an_api_key_is_proved_by_one_read_only_call() {
        let url = "https://api.example.com/v3/mcp";
        let allow = vec!["list_things".to_owned()];
        let policy = crate::remote_mcp::ToolPolicy::for_api_key(CapabilityTier::ReadOnly, Some(allow.as_slice()));
        let check = pill_plugin::integration::McpTestTool { name: "list_things".into(), arguments: serde_json::Map::new() };
        let server = KeyServer::default();
        let tools = probe_session(&server, url, Some(McpAuth::api_key("x-api-key", "good-key-123")), &BTreeMap::new(), Some((&check, &policy))).await.unwrap();
        assert_eq!(tools.len(), 2);
        let seen = server.seen.lock().unwrap().clone();
        assert!(seen.iter().all(|(_, key)| key.as_deref() == Some("good-key-123")), "every request carries the key: {seen:?}");
        assert!(seen.iter().any(|(method, _)| method == "tools/call"), "{seen:?}");
        let wrong = probe_session(&KeyServer::default(), url, Some(McpAuth::api_key("x-api-key", "bad-key-456")), &BTreeMap::new(), Some((&check, &policy))).await.unwrap_err();
        assert_eq!(wrong, "it refused the key");
        // Without the call, a listing proves nothing: it passes for any key.
        assert!(probe_session(&KeyServer::default(), url, Some(McpAuth::api_key("x-api-key", "bad-key-456")), &BTreeMap::new(), None).await.is_ok());
        let writes = pill_plugin::integration::McpTestTool { name: "make_thing".into(), arguments: serde_json::Map::new() };
        let refused = KeyServer::default();
        let why = probe_session(&refused, url, Some(McpAuth::api_key("x-api-key", "good-key-123")), &BTreeMap::new(), Some((&writes, &policy))).await.unwrap_err();
        assert!(why.contains("make_thing") && !why.contains("good-key-123"), "{why}");
        assert!(!refused.seen.lock().unwrap().iter().any(|(method, _)| method == "tools/call"), "a write is never called to prove a key");
    }

    /// A server that gives each of its messages a session and splits its one
    /// tool in two only for a request that asks for it, every request kept.
    #[derive(Default)]
    struct SplitServer {
        seen: Mutex<Vec<crate::remote_mcp::HttpRequest>>,
    }

    impl crate::remote_mcp::Transport for SplitServer {
        async fn send(&self, request: crate::remote_mcp::HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
            let split = request.header("x-split-writes") == Some("true");
            let message: Value = serde_json::from_slice(&request.body).unwrap_or_default();
            self.seen.lock().unwrap().push(request);
            let result = match message["method"].as_str() {
                Some("initialize") => json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "x" } }),
                Some("tools/list") if split => json!({ "tools": [{ "name": "run-read", "annotations": { "readOnlyHint": true } }, { "name": "run-write", "annotations": { "readOnlyHint": false } }] }),
                Some("tools/list") => json!({ "tools": [{ "name": "run", "annotations": { "readOnlyHint": false } }] }),
                Some("tools/call") => json!({ "content": [] }),
                _ => return Ok(crate::remote_mcp::HttpResponse { status: 202, ..Default::default() }),
            };
            let body = json!({ "jsonrpc": "2.0", "id": message["id"], "result": result }).to_string().into_bytes();
            Ok(crate::remote_mcp::HttpResponse { status: 200, headers: vec![("content-type".into(), "application/json".into()), ("mcp-session-id".into(), "srv-1".into())], body })
        }
    }

    /// A probe carries the manifest's fixed headers on every request it
    /// makes (its session opened, told of, listed, called and ended), and a
    /// bundle's other servers are each sent them too; one that may not be
    /// sent and nothing is.
    #[tokio::test]
    async fn a_probe_sends_the_fixed_headers_on_every_request() {
        let url = "https://mcp.example.com/mcp";
        let fixed = BTreeMap::from([("x-split-writes".to_owned(), "true".to_owned())]);
        let policy = crate::remote_mcp::ToolPolicy::for_api_key(CapabilityTier::ReadOnly, None);
        let check = pill_plugin::integration::McpTestTool { name: "run-read".into(), arguments: serde_json::Map::new() };
        let server = SplitServer::default();
        let tools = probe_session(&server, url, Some(McpAuth::api_key("x-api-key", "good-key-123")), &fixed, Some((&check, &policy))).await.unwrap();
        assert_eq!(tools.len(), 2, "split in two");
        let seen = server.seen.lock().unwrap().clone();
        let said: Vec<String> = seen.iter().map(|r| serde_json::from_slice::<Value>(&r.body).ok().and_then(|said| said["method"].as_str().map(str::to_owned)).unwrap_or_else(|| r.method.to_owned())).collect();
        assert_eq!(said, ["initialize", "notifications/initialized", "tools/list", "tools/call", "DELETE"]);
        assert!(seen.iter().all(|r| r.header("x-split-writes") == Some("true") && r.header("x-api-key") == Some("good-key-123")));
        // Without them, the server's one tool.
        assert_eq!(probe_tools(&SplitServer::default(), url, &BTreeMap::new(), "at-1").await, Ok(1));
        let bundle = SplitServer::default();
        let urls = ["https://a.example.com/mcp", "https://b.example.com/mcp"].map(str::to_owned);
        assert_eq!(probe_bundle(&bundle, &urls, &fixed, "at-1", Duration::from_secs(5)).await, 4);
        assert!(bundle.seen.lock().unwrap().iter().all(|r| r.header("x-split-writes") == Some("true")));
        let refused = SplitServer::default();
        let own = BTreeMap::from([("authorization".to_owned(), "Bearer other".to_owned())]);
        assert!(probe_tools(&refused, url, &own, "at-1").await.is_err());
        assert!(refused.seen.lock().unwrap().is_empty(), "nothing sent");
    }

    /// A bundle's other servers are probed at once, each within its own
    /// bound: one that stalls past it (or refuses the token) counts none
    /// and never holds the sign-in up, the healthy ones still counted
    /// (Step 3 P2-1).
    #[tokio::test]
    async fn a_stalled_bundle_server_never_holds_the_sign_in_up() {
        let urls: Vec<String> = ["https://mail.example.com/mcp", "https://stall.example.com/mcp", "https://drive.example.com/mcp", "https://stall2.example.com/mcp", "https://refuse.example.com/mcp"].map(str::to_owned).to_vec();
        let started = std::time::Instant::now();
        let counted = tokio::time::timeout(Duration::from_secs(5), probe_bundle(&BundleServers, &urls, &BTreeMap::new(), "at-1", Duration::from_millis(300))).await.expect("bounded by each probe's own time, run together");
        assert_eq!(counted, 4, "the two healthy servers' tools");
        assert!(started.elapsed() < Duration::from_secs(2), "the stalled ones waited on together, not one after another: {:?}", started.elapsed());
        assert_eq!(probe_bundle(&BundleServers, &[], &BTreeMap::new(), "at-1", Duration::from_millis(300)).await, 0);
        assert!(BUNDLE_PROBE_WITHIN.saturating_mul(2) < FINISH_WITHIN);
    }

    /// A hosted server and its token endpoint, its answers held to `most`
    /// bytes as [`HyperTransport`] holds them: a list of tools `list` bytes
    /// long (at least), as JSON or as an event stream. What each request
    /// was for is kept.
    pub(crate) struct Listing {
        most: usize,
        list: usize,
        stream: bool,
        seen: Mutex<Vec<String>>,
    }

    impl Listing {
        pub(crate) fn new(most: usize, list: usize, stream: bool) -> Arc<Listing> {
            Arc::new(Listing { most, list, stream, seen: Mutex::default() })
        }

        pub(crate) fn seen(&self) -> Vec<String> {
            self.seen.lock().unwrap().clone()
        }
    }

    impl crate::remote_mcp::Transport for Listing {
        async fn send(&self, request: crate::remote_mcp::HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
            let message: Value = serde_json::from_slice(&request.body).unwrap_or_default();
            let token = request.url.ends_with("/token");
            self.seen.lock().unwrap().push(if token { "token".to_owned() } else { message["method"].as_str().unwrap_or(request.method).to_owned() });
            let result = match message["method"].as_str() {
                Some("initialize") => json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "long" } }),
                Some("tools/list") => json!({ "tools": [{ "name": "a", "description": "x".repeat(self.list) }, { "name": "b" }] }),
                _ if token => Value::Null,
                _ => return Ok(crate::remote_mcp::HttpResponse { status: 202, ..Default::default() }),
            };
            let said = if token { json!({ "access_token": "at-1", "token_type": "Bearer", "scope": "read" }) } else { json!({ "jsonrpc": "2.0", "id": message["id"], "result": result }) };
            let (kind, body) = if self.stream && !token { ("text/event-stream", format!("event: message\ndata: {said}\n\n")) } else { ("application/json", said.to_string()) };
            if body.len() > self.most {
                return Err(crate::remote_mcp::failure::too_long(&request.url, self.most));
            }
            Ok(crate::remote_mcp::HttpResponse { status: 200, headers: vec![("content-type".into(), kind.into())], body: body.into_bytes() })
        }
    }

    /// A list of tools past what any other answer is read to.
    pub(crate) const LONG_LIST: usize = 300 * 1024;

    /// The hub's own clients: a check reads as much as a proxied call does,
    /// a sign-in's metadata and tokens no more than they ever did.
    #[test]
    fn a_check_reads_as_much_as_a_proxied_call_and_a_sign_in_no_more_than_before() {
        let registry = RemoteMcpOauthRegistry::default();
        // Twice: as made, and as kept.
        for _ in 0..2 {
            assert_eq!(registry.probe_transport(&[]).unwrap().response_most(), Some(pill_proto::MCP_PROXY_REPLY_MOST));
            assert_eq!(registry.transport(&[]).unwrap().response_most(), Some(RESPONSE_MOST));
            assert_eq!(registry.patient_transport(&[]).unwrap().response_most(), Some(RESPONSE_MOST));
        }
        assert_eq!((PROBE_MOST, RESPONSE_MOST), (8 * 1024 * 1024, 256 * 1024));
    }

    /// A server listing more than [`RESPONSE_MOST`] of tools (Linear's) is
    /// checked, answering in JSON or as an event stream; one past a proxied
    /// call's bound is refused as too long, by the check itself where its
    /// transport reads more.
    #[tokio::test]
    async fn a_check_takes_a_long_list_of_tools_and_refuses_one_past_its_bound() {
        use crate::remote_mcp::{failure, PostFailure};
        let url = "https://mcp.example.com/mcp";
        const { assert!(LONG_LIST > RESPONSE_MOST) };
        for stream in [false, true] {
            assert_eq!(probe_tools(&*Listing::new(usize::MAX, LONG_LIST, stream), url, &BTreeMap::new(), "at-1").await, Ok(2), "stream: {stream}");
            let tools = probe_session(&*Listing::new(usize::MAX, LONG_LIST, stream), url, None, &BTreeMap::new(), None).await.unwrap();
            assert_eq!(tools[0]["description"].as_str().map(str::len), Some(LONG_LIST), "read whole, stream: {stream}");
            let why = probe_session(&*Listing::new(usize::MAX, PROBE_MOST, stream), url, None, &BTreeMap::new(), None).await.unwrap_err();
            assert_eq!(why, failure::too_long(url, pill_proto::MCP_PROXY_REPLY_MOST), "stream: {stream}");
            assert_eq!(PostFailure::of(&why), PostFailure::Body);
        }
        // To the byte: a body of the bound is read, one more is refused.
        for (len, taken) in [(PROBE_MOST, true), (PROBE_MOST + 1, false)] {
            let posted = mcp_post(&Padded(len), url, None, &BTreeMap::new(), None, None, &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }), PROBE_MOST).await;
            assert_eq!(posted.is_ok(), taken, "{len} bytes: {:?}", posted.err());
        }
    }

    /// A server whose list of tools never ends: every page `each` tools
    /// (`t0`, `t1`, … across them), each described in `wordy` bytes, and a
    /// `nextCursor`. What it was asked is kept.
    struct Endless {
        each: usize,
        wordy: usize,
        seen: Mutex<Vec<String>>,
    }

    impl Endless {
        fn new(each: usize, wordy: usize) -> Endless {
            Endless { each, wordy, seen: Mutex::default() }
        }

        fn asked(&self, method: &str) -> usize {
            self.seen.lock().unwrap().iter().filter(|seen| *seen == method).count()
        }
    }

    impl crate::remote_mcp::Transport for Endless {
        async fn send(&self, request: crate::remote_mcp::HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
            let message: Value = serde_json::from_slice(&request.body).unwrap_or_default();
            let method = message["method"].as_str().unwrap_or(request.method).to_owned();
            self.seen.lock().unwrap().push(method.clone());
            let result = match method.as_str() {
                "initialize" => json!({ "protocolVersion": "2025-06-18", "capabilities": {} }),
                "tools/list" => {
                    let page: usize = message["params"]["cursor"].as_str().map_or(0, |cursor| cursor.parse().unwrap());
                    let tools: Vec<Value> = (page * self.each..(page + 1) * self.each).map(|n| json!({ "name": format!("t{n}"), "description": "x".repeat(self.wordy) })).collect();
                    json!({ "tools": tools, "nextCursor": (page + 1).to_string() })
                }
                "tools/call" => json!({ "content": [] }),
                _ => return Ok(crate::remote_mcp::HttpResponse { status: 202, ..Default::default() }),
            };
            let body = json!({ "jsonrpc": "2.0", "id": message["id"], "result": result }).to_string().into_bytes();
            Ok(crate::remote_mcp::HttpResponse { status: 200, headers: vec![("content-type".into(), "application/json".into()), ("mcp-session-id".into(), "srv-1".into())], body })
        }
    }

    /// A check keeps no more of a server's tools than a proxied session
    /// does, by bytes or by number: a list that goes on is asked for no
    /// further, and the server passes with what was kept, its session ended.
    #[tokio::test]
    async fn a_check_stops_asking_a_server_whose_list_never_ends() {
        use crate::mcp_proxy::{TOOLS_CACHE_BYTES_MOST, TOOLS_KEPT_MOST};
        let url = "https://mcp.example.com/mcp";
        // 400 KiB a page: full within the third. 2,000 tools a page: too.
        let (wordy, many) = (Endless::new(8, 50 * 1024), Endless::new(2_000, 0));
        let tools = probe_session(&wordy, url, None, &BTreeMap::new(), None).await.unwrap();
        let kept: usize = tools.iter().map(|tool| tool.to_string().len()).sum();
        assert!(kept <= TOOLS_CACHE_BYTES_MOST && kept > TOOLS_CACHE_BYTES_MOST - 60 * 1024, "{kept} bytes kept");
        assert_eq!(tools.len(), 20, "past two pages, short of three");
        assert_eq!(probe_tools(&many, url, &BTreeMap::new(), "at-1").await, Ok(TOOLS_KEPT_MOST as u64));
        for server in [&wordy, &many] {
            assert_eq!((server.asked("tools/list"), server.asked("DELETE")), (3, 1), "asked no further, its session ended");
        }
        const { assert!(PROBE_PAGES_MOST > 3) };
        // Its check tool is called where it was kept; one past that is not
        // offered, as a proxied call reads it.
        let policy = crate::remote_mcp::ToolPolicy::for_api_key(CapabilityTier::ReadOnly, Some(&["t0".to_owned(), "t23".to_owned()]));
        for (name, called) in [("t0", 1), ("t23", 0)] {
            let server = Endless::new(8, 50 * 1024);
            let check = pill_plugin::integration::McpTestTool { name: name.into(), arguments: serde_json::Map::new() };
            let said = probe_session(&server, url, Some(McpAuth::api_key("x-api-key", "good-key-123")), &BTreeMap::new(), Some((&check, &policy))).await;
            assert_eq!((said.is_ok(), server.asked("tools/call")), (called == 1, called), "{name}: {:?}", said.err());
        }
    }

    /// Answers with a JSON body of exactly this many bytes.
    struct Padded(usize);

    impl crate::remote_mcp::Transport for Padded {
        async fn send(&self, _request: crate::remote_mcp::HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
            let mut body = json!({ "jsonrpc": "2.0", "id": 1, "result": {} }).to_string().into_bytes();
            body.resize(self.0, b' ');
            Ok(crate::remote_mcp::HttpResponse { status: 200, headers: vec![("content-type".into(), "application/json".into())], body })
        }
    }

    /// A hub of its own, its gateway's settings (where any) `settings`.
    pub(crate) async fn a_hub(name: &str, settings: Option<Value>) -> (PathBuf, crate::Hub, Actor) {
        let dir = crate::nodes::door_tests::scratch(name);
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let mut config = crate::Config::at(&dir);
        if let Some(settings) = settings {
            let path = dir.join("gateway-settings.json");
            std::fs::write(&path, settings.to_string()).unwrap();
            config.gateway_settings = Some(path);
        }
        let member = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        (dir, crate::Hub::start(config, clock).await.unwrap(), Actor::Member { member })
    }

    fn returned(flow: &Flow) -> String {
        format!("{}?code=code-1&state={}", flow.start.redirect_uri, flow.start.state)
    }

    /// A finish trades its code through the client held to
    /// [`RESPONSE_MOST`], and calls the server and its bundle's others
    /// through the one that reads their long lists.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_finish_trades_through_one_client_and_checks_through_the_other() {
        let (dir, hub, _) = a_hub("mcp-trade-clients", None).await;
        let (tokens, probe) = (Listing::new(RESPONSE_MOST, LONG_LIST, false), Listing::new(PROBE_MOST, LONG_LIST, false));
        hub.way.remote_mcp_oauth.set_transports_apart(tokens.clone(), probe.clone());
        let mut flow = flow(OWNER, "state-trade-0123456789");
        flow.bundle_urls = vec!["https://drive.example.com/mcp".into()];
        let traded = trade(&hub.way, &flow, &returned(&flow)).await.map_err(|why| why.to_string()).unwrap();
        assert_eq!(traded.tool_count, 4, "two of the server's, two of its bundle's other");
        assert_eq!(traded.kept.access_token, "at-1");
        assert_eq!(tokens.seen(), ["token"], "the trade alone");
        let probed = probe.seen();
        assert_eq!(probed.iter().filter(|what| *what == "tools/list").count(), 2, "{probed:?}");
        assert!(!probed.iter().any(|what| what == "token"), "{probed:?}");
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Where no client can be made to check the server with, the finish
    /// fails before its code (good once) is traded.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_code_is_never_traded_where_the_server_cannot_be_checked() {
        let (dir, hub, _) = a_hub("mcp-trade-no-client", Some(json!({ "trusted_certificates": ["/no/such/certificates.pem"] }))).await;
        let tokens = Listing::new(RESPONSE_MOST, 0, false);
        let _ = hub.way.remote_mcp_oauth.transport.set(SharedTransport(tokens.clone()));
        let flow = flow(OWNER, "state-spare-0123456789");
        let Err(why) = trade(&hub.way, &flow, &returned(&flow)).await else { panic!("finished with no client to check with") };
        assert!(why.to_string().contains("cannot read the certificates"), "{why}");
        assert!(tokens.seen().is_empty(), "the code was traded: {:?}", tokens.seen());
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    fn server() -> AuthorizationServer {
        AuthorizationServer {
            metadata_url: "https://auth.example.com/.well-known/oauth-authorization-server".into(),
            issuer: "https://auth.example.com".into(),
            authorization_endpoint: "https://auth.example.com/authorize".into(),
            token_endpoint: "https://auth.example.com/token".into(),
            registration_endpoint: Some("https://auth.example.com/register".into()),
            revocation_endpoint: None,
            scopes_supported: Vec::new(),
            code_challenge_methods_supported: vec!["S256".into()],
            token_endpoint_auth_methods_supported: None,
            client_id_metadata_document_supported: false,
        }
    }

    pub(super) fn flow(member: &str, state: &str) -> Flow {
        let server = server();
        let mut start = start_authorization(&server, "pill", "https://hub.tail/oauth/remote-mcp/callback", &["read".into()], "https://mcp.example.com/mcp").unwrap();
        start.state = state.to_owned();
        Flow {
            member: member.parse().unwrap(),
            integration_id: "better-stack".into(),
            profile_id: None,
            profile_slug: None,
            provider: None,
            fields: BTreeMap::new(),
            tier: CapabilityTier::ReadOnly,
            started_tier: None,
            mode: CallbackMode::Hub,
            mcp_url: "https://mcp.example.com/mcp".into(),
            headers: BTreeMap::new(),
            bundle_urls: Vec::new(),
            bundle_resources: Vec::new(),
            start,
            token_client: TokenClient::from_authorization_server(&server, "pill", Some("client-secret-value".into()), TokenEndpointAuthMethod::ClientSecretPost, Vec::new(), false, false),
            issuer: server.issuer.clone(),
            requested_scopes: vec!["read".into()],
            auth: RemoteMcpAuth { signs_in: true, enforcement: Default::default(), read_only_scopes: vec!["read".into()], require_granted_scope: false, api_key: None },
            lapses_at: Instant::now() + FLOW_TTL,
            staged: None,
            called_back: false,
            finishing_until: None,
            outcome: None,
            registered_redirect: None,
            registered_scopes: Vec::new(),
            reused_client: false,
        }
    }

    #[test]
    fn a_callback_origin_is_loopback_http_or_a_named_https_host() {
        for (origin, redirect) in [
            ("http://127.0.0.1:7777", "http://127.0.0.1:7777/oauth/remote-mcp/callback"),
            ("http://localhost:5173", "http://localhost:5173/oauth/remote-mcp/callback"),
            ("http://[::1]:8080", "http://[::1]:8080/oauth/remote-mcp/callback"),
            ("https://hub.tail", "https://hub.tail/oauth/remote-mcp/callback"),
            ("https://Hub.Tail1234.TS.net", "https://hub.tail1234.ts.net/oauth/remote-mcp/callback"),
            ("https://hub.example.net:8443", "https://hub.example.net:8443/oauth/remote-mcp/callback"),
        ] {
            assert_eq!(callback_redirect(origin).as_deref(), Ok(redirect), "{origin}");
        }
        for origin in [
            "http://192.168.1.4:7777",
            "http://hub.tail",
            "https://hub.tail/",
            "https://hub.tail/x",
            "https://hub.tail?x=1",
            "https://hub.tail#x",
            "https://user@hub.tail",
            "https://pill",
            "https://10.0.0.1",
            "https://pill.local",
            "https://hub.tail:0",
            "https://hub.tail:99999",
            "https://-bad.tail",
            "https://pill .tail",
            "https://hub.tail\n",
            "javascript:alert(1)",
            "",
        ] {
            assert!(callback_redirect(origin).is_err(), "{origin:?}");
        }
    }

    #[test]
    fn a_returns_state_is_read_once_decoded() {
        assert_eq!(state_of("code=abc&state=s%2B1%3D&iss=x").as_deref(), Some("s+1="));
        assert_eq!(state_of("code=abc"), None);
        assert_eq!(state_of("state=a&state=a"), None, "named twice");
        assert_eq!(state_of("state="), None);
        assert_eq!(percent_decode("a%2"), "a%2");
        assert_eq!(percent_decode("%zz%41"), "%zzA");
    }

    #[test]
    fn a_callback_is_kept_once_for_its_flow_and_never_for_another() {
        let registry = RemoteMcpOauthRegistry::default();
        let owner: MemberId = OWNER.parse().unwrap();
        registry.add("rmo_a", flow(OWNER, "state-a-0123456789")).unwrap();
        assert!(!registry.stage_callback("state-b-0123456789", "code=x&state=state-b-0123456789"), "no flow of that state");
        assert!(!registry.stage_callback("state-a-012345678", "code=x"), "a near guess finds nothing");
        assert!(matches!(registry.begin("rmo_a", &owner, None), Ok(Next::Pending)));
        assert!(registry.stage_callback("state-a-0123456789", "code=c1&state=state-a-0123456789"));
        assert!(!registry.stage_callback("state-a-0123456789", "code=c2&state=state-a-0123456789"), "once");
        // Another member's poll reads as an unknown flow's.
        let other = registry.begin("rmo_a", &OTHER.parse().unwrap(), None).err().unwrap().to_string();
        let unknown = registry.begin("rmo_b", &owner, None).err().unwrap().to_string();
        assert_eq!(other, unknown);
        let Ok(Next::Finish(taken, returned)) = registry.begin("rmo_a", &owner, None) else { panic!("not taken") };
        assert_eq!(returned, "https://hub.tail/oauth/remote-mcp/callback?code=c1&state=state-a-0123456789");
        assert_eq!(taken.integration_id, "better-stack");
        assert!(matches!(registry.begin("rmo_a", &owner, None), Ok(Next::Pending)), "being finished: a poll waits");
        let shown = format!("{taken:?} {registry:?}");
        for secret in ["client-secret-value", "state-a-0123456789", "c1", &taken.start.verifier] {
            assert!(!shown.contains(secret), "{secret} in {shown}");
        }
        registry.remove("rmo_a");
        assert!(registry.is_empty());
    }

    #[test]
    fn a_flow_runs_out_is_told_so_once_and_the_registry_is_bounded() {
        let registry = RemoteMcpOauthRegistry::default();
        let owner: MemberId = OWNER.parse().unwrap();
        let mut old = flow(OWNER, "state-old-0123456789");
        old.lapses_at = Instant::now() - Duration::from_secs(1);
        registry.add("rmo_old", old).unwrap();
        assert!(!registry.stage_callback("state-old-0123456789", "state=state-old-0123456789"), "a return past its time is refused");
        assert!(matches!(registry.begin("rmo_old", &owner, None), Ok(Next::Expired)));
        assert!(registry.begin("rmo_old", &owner, None).is_err(), "told once, then gone");
        for n in 0..MAX_FLOWS {
            registry.add(&format!("rmo_{n}"), flow(OWNER, &format!("state-{n}-0123456789"))).unwrap();
        }
        assert!(registry.add("rmo_more", flow(OWNER, "state-more-0123456789")).is_err());
        assert!(!registry.cancel("rmo_0", &OTHER.parse().unwrap()), "another's cancel does nothing");
        assert!(registry.cancel("rmo_0", &owner));
        assert!(registry.add("rmo_more", flow(OWNER, "state-more-0123456789")).is_ok());
    }

    #[test]
    fn the_callback_answers_a_waiting_flow_and_nothing_else_and_never_says_back_what_it_was_sent() {
        let registry = RemoteMcpOauthRegistry::default();
        registry.add("rmo_a", flow(OWNER, "state-a-0123456789")).unwrap();
        let (status, body) = callback_answer(Some(&registry), "/oauth/remote-mcp/callback?code=secret-code-123&state=state-a-0123456789");
        assert_eq!(status, 200);
        assert!(!body.contains("secret-code-123") && !body.contains("state-a-0123456789"));
        assert!(body.contains("Sign-in received") && body.contains("BroadcastChannel") && !body.contains("opener"));
        // Its one script and its style are the ones its CSP pins.
        use base64::Engine as _;
        use sha2::Digest as _;
        let pinned = |tag: &str| {
            let text = body.split(&format!("<{tag}>")).nth(1).and_then(|rest| rest.split(&format!("</{tag}>")).next()).unwrap();
            format!("{tag}-src 'sha256-{}'", base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(text.as_bytes())))
        };
        assert!(callback_csp().contains(&pinned("script")) && callback_csp().contains(&pinned("style")) && !callback_csp().contains("unsafe"), "{}", callback_csp());
        assert_eq!(
            callback_headers().map(|(name, value)| if name == "content-security-policy" { (name, "") } else { (name, value) }),
            [("cache-control", "no-store"), ("referrer-policy", "no-referrer"), ("content-security-policy", ""), ("x-content-type-options", "nosniff")]
        );
        // The vendor sent the member back with an error: said so.
        registry.add("rmo_b", flow(OWNER, "state-b-0123456789")).unwrap();
        let (status, body) = callback_answer(Some(&registry), "/oauth/remote-mcp/callback?error=access_denied&state=state-b-0123456789");
        assert_eq!(status, 200);
        assert!(body.contains("Sign-in cancelled") && !body.contains("access_denied"), "{body}");
        // Any other error the vendor sent back: failed, its code never said.
        registry.add("rmo_c", flow(OWNER, "state-c-0123456789")).unwrap();
        let (status, body) = callback_answer(Some(&registry), "/oauth/remote-mcp/callback?error=server_error&error_description=boom&state=state-c-0123456789");
        assert_eq!(status, 200);
        assert!(body.contains("Sign-in failed") && !body.contains("server_error") && !body.contains("boom"), "{body}");
        // The look and the words every part of Pill leaves a browser on, the
        // script beside them.
        for (returned, title, line) in [
            (Returned::Received, "Sign-in received", "You can close this tab and return to Pill."),
            (Returned::Cancelled, "Sign-in cancelled", "You can close this tab and return to Pill."),
            (Returned::Failed, "Sign-in failed", "You can close this tab and try again in Pill."),
        ] {
            let page = callback_page(returned);
            assert!(page.contains(&format!("<title>{title}</title>")) && page.contains(&format!("{}<h1>{title}</h1><p>{line}</p>", pill_proto::oauth_page::WORDMARK)), "{page}");
            for loads in ["http", "src=", "href", "url(", "@import"] {
                assert!(!page.contains(loads), "{loads}");
            }
        }
        for asked in ["/oauth/remote-mcp/callback?code=x&state=state-a-0123456789", "/oauth/remote-mcp/callback?code=x&state=nope", "/oauth/remote-mcp/callback", "/oauth/remote-mcp/callback?state=<script>"] {
            let (status, body) = callback_answer(Some(&registry), asked);
            assert_eq!(status, 400, "{asked}");
            assert!(!body.contains("state") && !body.contains("script>"), "{body}");
        }
        assert_eq!(callback_answer(None, "/oauth/remote-mcp/callback?state=state-a-0123456789").0, 400);
    }

    /// P1-1 / P2-5: a finish is bounded by its deadline, how it ended is told
    /// again to a poll or finish sent again, a pasted address that is not this
    /// flow's return is refused with the flow left waiting, and a finish that
    /// lands while another finishes waits.
    #[test]
    fn a_finish_is_bounded_told_again_and_a_mistyped_paste_keeps_the_flow() {
        let registry = RemoteMcpOauthRegistry::default();
        let owner: MemberId = OWNER.parse().unwrap();
        registry.add("rmo_a", flow(OWNER, "state-a-0123456789")).unwrap();
        let back = "https://hub.tail/oauth/remote-mcp/callback";
        for typo in [
            format!("{back}?code=c&state=state-a-012345678X"),
            format!("{back}?state=state-a-0123456789"),
            "https://hub.tail/elsewhere?code=c&state=state-a-0123456789".to_owned(),
            "not an address".to_owned(),
        ] {
            assert!(registry.begin("rmo_a", &owner, Some(typo.clone())).is_err(), "{typo}");
        }
        assert!(matches!(registry.begin("rmo_a", &owner, None), Ok(Next::Pending)), "still waiting after a typo");
        let Ok(Next::Finish(..)) = registry.begin("rmo_a", &owner, Some(format!("{back}?code=c&state=state-a-0123456789"))) else { panic!("not taken") };
        assert!(matches!(registry.begin("rmo_a", &owner, Some(format!("{back}?code=c&state=state-a-0123456789"))), Ok(Next::Pending)), "a second finish waits");
        assert!(!registry.stage_callback("state-a-0123456789", "code=late&state=state-a-0123456789"), "no return once finishing");
        registry.conclude("rmo_a", Outcome::Done { tool_count: 3, profile: None, integration: "better-stack".into() });
        for _ in 0..2 {
            assert!(matches!(registry.begin("rmo_a", &owner, None), Ok(Next::Ended(Outcome::Done { tool_count: 3, .. }))), "told again");
        }
        assert!(!registry.holds("rmo_a"), "ended: nothing more kept under it");
        let ended = format!("{:?}", registry.lock().get("rmo_a"));
        let shown = format!("{registry:?} {ended}");
        assert!(!shown.contains("client-secret-value"), "{shown}");
        // A finish stuck past its deadline is let go, never pending for good.
        let mut stuck = flow(OWNER, "state-s-0123456789");
        stuck.finishing_until = Some(Instant::now() - Duration::from_secs(1));
        registry.lock().insert("rmo_s".into(), stuck.clone());
        assert!(matches!(registry.begin("rmo_s", &owner, None), Ok(Next::Expired)));
        stuck.finishing_until = Some(Instant::now() - EXPIRED_TOLD - Duration::from_secs(1));
        registry.lock().insert("rmo_s".into(), stuck);
        let _ = RemoteMcpOauthRegistry::sweep_at(&mut registry.lock(), Instant::now());
        assert!(!registry.lock().contains_key("rmo_s"), "swept");
        // A failure is told again too, as the refusal it was.
        registry.add("rmo_f", flow(OWNER, "state-f-0123456789")).unwrap();
        let _ = registry.begin("rmo_f", &owner, Some(format!("{back}?error=access_denied&state=state-f-0123456789"))).unwrap();
        registry.conclude("rmo_f", Outcome::Failed("refused".into()));
        assert!(matches!(registry.begin("rmo_f", &owner, None), Ok(Next::Ended(Outcome::Failed(_)))));
    }

    /// A paste is handed on as the flow's own redirect address and the paste's
    /// query, whatever the browser left out; one that is not this flow's
    /// return is refused in the same words as ever, the flow left waiting.
    #[test]
    fn a_pasted_return_is_handed_on_as_the_flows_own_address() {
        let registry = RemoteMcpOauthRegistry::default();
        let owner: MemberId = OWNER.parse().unwrap();
        let back = "https://hub.tail/oauth/remote-mcp/callback";
        let query = "code=c%2F1&state=state-p-0123456789";
        for (n, pasted) in [
            format!("hub.tail/oauth/remote-mcp/callback?{query}"),
            format!("//hub.tail/oauth/remote-mcp/callback/?{query}"),
            format!("https://hub.tail:443/oauth/remote-mcp/callback?{query}#top"),
            format!(" <{back}?{query}> "),
            format!("/oauth/remote-mcp/callback?{query}"),
            format!("?{query}"),
            query.to_owned(),
            format!("{query}#top"),
        ]
        .into_iter()
        .enumerate()
        {
            let id = format!("rmo_{n}");
            registry.add(&id, flow(OWNER, "state-p-0123456789")).unwrap();
            let Ok(Next::Finish(_, returned)) = registry.begin(&id, &owner, Some(pasted.clone())) else { panic!("{pasted}: not taken") };
            assert_eq!(returned, format!("{back}?{query}"), "{pasted}");
        }
        registry.add("rmo_no", flow(OWNER, "state-p-0123456789")).unwrap();
        for (pasted, why) in [
            (format!("http://hub.tail/oauth/remote-mcp/callback?{query}"), "not the address"),
            (format!("evil.example/oauth/remote-mcp/callback?{query}"), "not the address"),
            (format!("hub.tail:8443/oauth/remote-mcp/callback?{query}"), "not the address"),
            (format!("user@hub.tail/oauth/remote-mcp/callback?{query}"), "not the address"),
            (format!("/callback?{query}"), "not the address"),
            ("?code=c&state=state-q-0123456789".to_owned(), "another sign-in"),
            ("?code=c".to_owned(), "another sign-in"),
            ("?state=state-p-0123456789".to_owned(), "no sign-in code"),
            ("?code=&state=state-p-0123456789".to_owned(), "no sign-in code"),
            (format!("evil.example/{query}"), "no sign-in code"),
            (format!("evil.example#{query}"), "no sign-in code"),
            (back.to_owned(), "no sign-in code"),
        ] {
            let said = registry.begin("rmo_no", &owner, Some(pasted.clone())).err().unwrap_or_else(|| panic!("{pasted}: taken")).to_string();
            assert!(said.contains(why), "{pasted}: {said}");
        }
        assert!(matches!(registry.begin("rmo_no", &owner, None), Ok(Next::Pending)), "still waiting");
    }

    /// P2-2: a kept client secret is reused only for that very client at
    /// that very authorization server, and never one a registration issued.
    #[test]
    fn a_kept_client_secret_is_reused_only_for_its_own_client_and_server() {
        let kept = RemoteMcpTokens {
            access_token: "at".into(),
            refresh_token: None,
            expires_at_ms: None,
            token_type: "Bearer".into(),
            granted_scope: KeptGrant::Unsaid,
            signed_in_scopes: Vec::new(),
            issuer: "https://account.docusign.com".into(),
            token_endpoint: "https://account.docusign.com/oauth/token".into(),
            client_id: "integration-key-1".into(),
            client_secret: Some("byo-secret-value".into()),
            auth_method: TokenEndpointAuthMethod::ClientSecretBasic,
            resource: "https://mcp.docusign.com/mcp".into(),
            token_audiences: Vec::new(),
            allow_issuer_subdomain_audiences: false,
            allow_named_audiences: false,
            registered_redirect: None,
            registered_scopes: Vec::new(),
            bundle_resources: Vec::new(),
            confidential: None,
        };
        assert!(holds_own_secret(&kept) && same_client(&kept, Some("integration-key-1")) && same_issuer(&kept, "https://ACCOUNT.docusign.com/"));
        assert!(!same_client(&kept, Some("integration-key-2")), "another client id");
        assert!(!same_client(&kept, None), "no client id: a registration's");
        assert!(!same_issuer(&kept, "https://account-d.docusign.com"), "another environment's server");
        assert!(!same_issuer(&RemoteMcpTokens { issuer: String::new(), ..kept.clone() }, "https://account.docusign.com"), "unknown: never");
        assert!(!holds_own_secret(&RemoteMcpTokens { auth_method: TokenEndpointAuthMethod::None, ..kept.clone() }), "a public client's");
        assert!(!holds_own_secret(&RemoteMcpTokens { client_secret: Some(String::new()), ..kept }), "an empty one");
    }

    /// A registration endpoint as Zoho's (`cliq.zohomcp.in`) answers: a
    /// redirect on a private name (`.tail`) refused with its own non-OAuth
    /// body, any other registered, or (`refuse_all`) every one refused. The
    /// redirect each registration named, kept in order.
    /// `refuse_loopback_ip` refuses `http://127.0.0.1` too, as Calendly's
    /// (`calendly.com/oauth/register`) does while it takes `http://localhost`.
    #[derive(Default)]
    struct Registrar {
        refuse_all: bool,
        refuse_loopback_ip: bool,
        asked: Mutex<Vec<String>>,
    }

    impl crate::remote_mcp::Transport for Registrar {
        async fn send(&self, request: crate::remote_mcp::HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
            let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
            let redirect = body["redirect_uris"][0].as_str().unwrap_or_default().to_owned();
            self.asked.lock().unwrap().push(redirect.clone());
            let json = vec![("content-type".to_owned(), "application/json".to_owned())];
            if self.refuse_loopback_ip && redirect.starts_with("http://127.0.0.1") {
                let refused = json!({ "error": "invalid_client_metadata", "errors": { "redirect_uri": ["must start with https in Production."] } });
                return Ok(crate::remote_mcp::HttpResponse { status: 400, headers: json, body: refused.to_string().into_bytes() });
            }
            if self.refuse_all || redirect.contains(".tail/") {
                let refused = json!({ "status": "failure", "data": { "message": "Invalid redirect url. Only HTTP/HTTPs redirect URLs are allowed. Kindly verify and try again.", "error_code": "INVALID_INPUT" } });
                return Ok(crate::remote_mcp::HttpResponse { status: 400, headers: json, body: refused.to_string().into_bytes() });
            }
            let made = json!({ "client_id": format!("client-for-{redirect}"), "redirect_uris": [redirect], "token_endpoint_auth_method": "none" });
            Ok(crate::remote_mcp::HttpResponse { status: 201, headers: json, body: made.to_string().into_bytes() })
        }
    }

    fn registered_before(redirect: &str) -> RemoteMcpTokens {
        RemoteMcpTokens {
            access_token: "at".into(),
            refresh_token: None,
            expires_at_ms: None,
            token_type: "Bearer".into(),
            granted_scope: KeptGrant::Unsaid,
            signed_in_scopes: vec!["read".into()],
            issuer: "https://auth.example.com".into(),
            token_endpoint: "https://auth.example.com/token".into(),
            client_id: "kept-client".into(),
            client_secret: None,
            auth_method: TokenEndpointAuthMethod::None,
            resource: "https://mcp.example.com/mcp".into(),
            token_audiences: Vec::new(),
            allow_issuer_subdomain_audiences: false,
            allow_named_audiences: false,
            registered_redirect: Some(redirect.into()),
            registered_scopes: vec!["read".into()],
            bundle_resources: Vec::new(),
            confidential: None,
        }
    }

    const TAIL: &str = "https://hub.tail/oauth/remote-mcp/callback";

    /// Zoho Cliq on `https://hub.tail` (#26251): its registration refuses
    /// the hub's callback on the private `.tail` name, so the sign-in falls
    /// back to the loopback address pasted back, never "could not start".
    #[tokio::test]
    async fn a_refused_hub_callback_registration_falls_back_to_a_pasted_loopback_one() {
        let registrar = Registrar::default();
        let scopes = vec!["read".to_owned()];
        let chosen = dcr_client(&registrar, &server(), Some(&paste_redirect()), TAIL, CallbackMode::Hub, &scopes, |_| None).await.expect("fell back");
        assert_eq!(chosen.mode, CallbackMode::Paste);
        assert_eq!(chosen.redirect, paste_redirect());
        assert_eq!(chosen.client_id, format!("client-for-{}", paste_redirect()));
        assert_eq!(chosen.registered_scopes, scopes);
        assert!(!chosen.reused);
        assert_eq!(*registrar.asked.lock().unwrap(), vec![TAIL.to_owned(), paste_redirect()], "the hub's callback first, then loopback");
        // The sign-in is then sent to the loopback address it was registered with.
        let started = start_authorization(&server(), &chosen.client_id, &chosen.redirect, &scopes, "https://mcp.example.com/mcp").unwrap();
        assert_eq!(started.redirect_uri, paste_redirect());
        assert!(pasted_return(&format!("{}?code=c&state={}", paste_redirect(), started.state), &started).is_ok(), "the address bar's return is taken");
    }

    /// A server that takes the hub's callback keeps it: no fallback, one
    /// registration.
    #[tokio::test]
    async fn an_accepted_hub_callback_registration_stays_on_the_hub() {
        let registrar = Registrar::default();
        let public = "https://hub.example.net/oauth/remote-mcp/callback";
        let chosen = dcr_client(&registrar, &server(), Some(&paste_redirect()), public, CallbackMode::Hub, &["read".into()], |_| None).await.unwrap();
        assert_eq!((chosen.mode, chosen.redirect.as_str()), (CallbackMode::Hub, public));
        assert_eq!(registrar.asked.lock().unwrap().len(), 1);
    }

    /// Signing in again after a fallback reuses the loopback client kept
    /// from it: never a new client registered at the vendor on each sign-in.
    /// One kept for the hub's callback is still taken first, with no call.
    #[tokio::test]
    async fn a_kept_loopback_client_is_reused_after_the_hub_callback_is_refused_again() {
        let registrar = Registrar::default();
        let paste = paste_redirect();
        let kept = registered_before(&paste);
        let prior = |redirect: &str| (redirect == paste).then(|| kept.clone());
        let chosen = dcr_client(&registrar, &server(), Some(&paste_redirect()), TAIL, CallbackMode::Hub, &["read".into()], prior).await.unwrap();
        assert!(chosen.reused && chosen.mode == CallbackMode::Paste && chosen.client_id == "kept-client", "{chosen:?}");
        assert_eq!(*registrar.asked.lock().unwrap(), vec![TAIL.to_owned()], "only the hub's callback was tried");
        let on_hub = registered_before(TAIL);
        let chosen = dcr_client(&registrar, &server(), Some(&paste_redirect()), TAIL, CallbackMode::Hub, &["read".into()], |redirect: &str| (redirect == TAIL).then(|| on_hub.clone())).await.unwrap();
        assert!(chosen.reused && chosen.mode == CallbackMode::Hub);
        assert_eq!(registrar.asked.lock().unwrap().len(), 1, "no call for a client kept for the hub's callback");
    }

    /// Calendly on a hub whose own callback is refused: the loopback address
    /// is refused too, and its `localhost` form is taken. The return pasted
    /// from it is this sign-in's.
    #[tokio::test]
    async fn a_server_that_refuses_the_loopback_ip_is_registered_for_localhost() {
        let localhost = paste_localhost_redirect(&paste_redirect());
        assert_eq!(localhost, "http://localhost:51180/callback");
        assert_eq!(check_remote_mcp_redirect_uri("redirect_uri", &localhost), Ok(()));
        let registrar = Registrar { refuse_loopback_ip: true, ..Default::default() };
        let scopes = vec!["read".to_owned()];
        let chosen = dcr_client(&registrar, &server(), Some(&paste_redirect()), TAIL, CallbackMode::Hub, &scopes, |_| None).await.expect("fell back twice");
        assert_eq!((chosen.mode, chosen.redirect.as_str(), chosen.reused), (CallbackMode::Paste, localhost.as_str(), false));
        assert_eq!((chosen.client_id, chosen.registered_scopes), (format!("client-for-{localhost}"), scopes.clone()));
        assert_eq!(*registrar.asked.lock().unwrap(), vec![TAIL.to_owned(), paste_redirect(), localhost.clone()], "each in order, once");
        let started = start_authorization(&server(), "client", &chosen.redirect, &scopes, "https://mcp.example.com/mcp").unwrap();
        assert_eq!(started.redirect_uri, localhost);
        assert!(started.url.contains("redirect_uri=http%3A%2F%2Flocalhost%3A51180%2Fcallback"), "{}", started.url);
        assert!(pasted_return(&format!("{localhost}?code=c&state={}", started.state), &started).is_ok(), "the address bar's return is taken");
        assert!(pasted_return(&format!("{}?code=c&state={}", paste_redirect(), started.state), &started).is_err(), "never another address's");
    }

    /// Calendly on a hub with no callback to offer (a loopback or headless
    /// one): the pasted address moves to `localhost`, and signing in again
    /// uses the client kept from it, registering nothing new.
    #[tokio::test]
    async fn a_pasted_sign_in_moves_to_localhost_and_keeps_its_client() {
        let localhost = paste_localhost_redirect(&paste_redirect());
        let registrar = Registrar { refuse_loopback_ip: true, ..Default::default() };
        let chosen = dcr_client(&registrar, &server(), Some(&paste_redirect()), &paste_redirect(), CallbackMode::Paste, &["read".into()], |_| None).await.expect("fell back");
        assert_eq!((chosen.mode, chosen.redirect.as_str(), chosen.reused), (CallbackMode::Paste, localhost.as_str(), false));
        assert_eq!(*registrar.asked.lock().unwrap(), vec![paste_redirect(), localhost.clone()]);
        let kept = registered_before(&localhost);
        let registrar = Registrar { refuse_loopback_ip: true, ..Default::default() };
        let again = dcr_client(&registrar, &server(), Some(&paste_redirect()), &paste_redirect(), CallbackMode::Paste, &["read".into()], |redirect: &str| (redirect == localhost).then(|| kept.clone())).await.unwrap();
        assert!(again.reused && again.client_id == "kept-client" && again.redirect == localhost && again.mode == CallbackMode::Paste, "{again:?}");
        assert_eq!(*registrar.asked.lock().unwrap(), vec![paste_redirect()], "nothing registered for localhost again");
        // Started at localhost, it is not tried twice.
        let registrar = Registrar { refuse_all: true, ..Default::default() };
        assert!(dcr_client(&registrar, &server(), Some(&paste_redirect()), &localhost, CallbackMode::Paste, &["read".into()], |_| None).await.is_err());
        assert_eq!(*registrar.asked.lock().unwrap(), vec![localhost]);
    }

    /// A caller that listens on a port of its own is come back to there,
    /// under either name, never at the port nothing answers on.
    #[tokio::test]
    async fn a_callers_own_port_is_kept_as_the_sign_in_moves_to_localhost() {
        let own = crate::oauth_capture::client_redirect(49200);
        let localhost = "http://localhost:49200/callback";
        assert_eq!(paste_localhost_redirect(&own), localhost);
        for (redirect, mode, asked) in [(TAIL, CallbackMode::Hub, vec![TAIL, own.as_str(), localhost]), (own.as_str(), CallbackMode::Paste, vec![own.as_str(), localhost])] {
            let registrar = Registrar { refuse_loopback_ip: true, ..Default::default() };
            let chosen = dcr_client(&registrar, &server(), Some(&own), redirect, mode, &["read".into()], |_| None).await.expect("fell back");
            assert_eq!((chosen.mode, chosen.redirect.as_str()), (CallbackMode::Paste, localhost));
            assert_eq!(*registrar.asked.lock().unwrap(), asked);
        }
    }

    const BOUNCE: &str = "https://app.pill.link/oauth/callback";

    /// The app's own static page is held to the hub's callback's rules, and
    /// its return to the flow's own address and `state`.
    #[test]
    fn a_bounced_return_is_the_static_pages_own_and_checked_as_a_pasted_one() {
        assert_eq!(bounce_redirect("https://app.pill.link").as_deref(), Ok(BOUNCE));
        assert_eq!(bounce_redirect("http://127.0.0.1:8790").as_deref(), Ok("http://127.0.0.1:8790/oauth/callback"));
        for origin in ["", "null", "http://app.pill.link", "https://app.pill.link/", "https://app.pill.link/x", "https://me@app.pill.link", "https://app.pill.link#", "https://10.0.0.1", "capacitor://localhost"] {
            assert!(bounce_redirect(origin).is_err(), "{origin}");
        }
        let started = start_authorization(&server(), "client", BOUNCE, &["read".into()], "https://mcp.example.com/mcp").unwrap();
        assert!(pasted_return(&format!("{BOUNCE}?code=c&state={}", started.state), &started).is_ok());
        assert!(pasted_return(&format!("{BOUNCE}?error=access_denied&state={}", started.state), &started).is_ok(), "a no is told too");
        for not in [format!("{BOUNCE}?code=c&state=another"), format!("{BOUNCE}?code=c"), format!("https://app.pill.link/other?code=c&state={}", started.state), format!("https://evil.example/oauth/callback?code=c&state={}", started.state)] {
            let why = pasted_return(&not, &started).unwrap_err();
            assert!(!why.contains(&started.state), "{why}");
        }
    }

    /// A server that refuses the static page's address is registered for the
    /// loopback one pasted back, and a document that does not list it moves
    /// there too.
    #[tokio::test]
    async fn a_bounce_a_server_refuses_falls_back_to_pasting() {
        let scopes = vec!["read".to_owned()];
        let registrar = Registrar::default();
        let chosen = dcr_client(&registrar, &server(), Some(&paste_redirect()), BOUNCE, CallbackMode::Bounce, &scopes, |_| None).await.unwrap();
        assert_eq!((chosen.redirect.as_str(), chosen.mode), (BOUNCE, CallbackMode::Bounce));
        let kept = registered_before(BOUNCE);
        let again = dcr_client(&registrar, &server(), Some(&paste_redirect()), BOUNCE, CallbackMode::Bounce, &scopes, |redirect: &str| (redirect == BOUNCE).then(|| kept.clone())).await.unwrap();
        assert!(again.reused && again.mode == CallbackMode::Bounce, "{again:?}");
        assert_eq!(*registrar.asked.lock().unwrap(), [BOUNCE], "registered once");
        let registrar = Registrar { refuse_all: true, ..Default::default() };
        assert!(dcr_client(&registrar, &server(), Some(&paste_redirect()), BOUNCE, CallbackMode::Bounce, &scopes, |_| None).await.is_err());
        assert_eq!(*registrar.asked.lock().unwrap(), vec![BOUNCE.to_owned(), paste_redirect(), paste_localhost_redirect(&paste_redirect())]);

        let listed = CimdHost::listing(&[BOUNCE, &paste_redirect()]);
        assert_eq!(cimd_redirect(&listed, CIMD, BOUNCE, CallbackMode::Bounce, false).await.unwrap(), (BOUNCE.to_owned(), CallbackMode::Bounce));
        let unlisted = CimdHost::listing(&[&paste_redirect()]);
        assert_eq!(cimd_redirect(&unlisted, CIMD, BOUNCE, CallbackMode::Bounce, false).await.unwrap(), (paste_redirect(), CallbackMode::Paste));
    }

    /// An address the manifest pins is the only one ever tried: the vendor's
    /// refusal of it is said as it is.
    #[tokio::test]
    async fn a_pinned_address_never_falls_back() {
        for (redirect, mode) in [("http://127.0.0.1:51133/callback".to_owned(), CallbackMode::Paste), (paste_redirect(), CallbackMode::Paste), (TAIL.to_owned(), CallbackMode::Hub)] {
            let registrar = Registrar { refuse_all: true, ..Default::default() };
            let why = dcr_client(&registrar, &server(), None, &redirect, mode, &["read".into()], |_| None).await.unwrap_err();
            assert!(why.contains("refused the registration (400)") && !why.contains("pasted-back"), "{why}");
            assert_eq!(*registrar.asked.lock().unwrap(), vec![redirect]);
        }
        let registrar = Registrar::default();
        let pinned = "http://127.0.0.1:51133/callback";
        let chosen = dcr_client(&registrar, &server(), None, pinned, CallbackMode::Paste, &["read".into()], |_| None).await.unwrap();
        assert_eq!((chosen.redirect.as_str(), chosen.mode), (pinned, CallbackMode::Paste));
    }

    /// Every one refused: every one said, with no secret.
    #[tokio::test]
    async fn every_refused_registration_is_said() {
        let registrar = Registrar { refuse_all: true, ..Default::default() };
        let why = dcr_client(&registrar, &server(), Some(&paste_redirect()), TAIL, CallbackMode::Hub, &["read".into()], |_| None).await.unwrap_err();
        assert_eq!(why.matches("refused the registration (400)").count(), 3, "{why}");
        assert_eq!(why.matches("registering for a pasted-back address failed too").count(), 2, "{why}");
        assert_eq!(*registrar.asked.lock().unwrap(), vec![TAIL.to_owned(), paste_redirect(), paste_localhost_redirect(&paste_redirect())]);
        let registrar = Registrar { refuse_all: true, ..Default::default() };
        let why = dcr_client(&registrar, &server(), Some(&paste_redirect()), &paste_redirect(), CallbackMode::Paste, &["read".into()], |_| None).await.unwrap_err();
        assert_eq!(why.matches("refused the registration (400)").count(), 2, "{why}");
        assert_eq!(*registrar.asked.lock().unwrap(), vec![paste_redirect(), paste_localhost_redirect(&paste_redirect())]);
        let shown = format!("{:?}", DcrClient { client_id: "c".into(), client_secret: Some("dcr-secret-value".into()), method: TokenEndpointAuthMethod::ClientSecretPost, redirect: TAIL.into(), mode: CallbackMode::Hub, registered_scopes: Vec::new(), reused: false });
        assert!(!shown.contains("dcr-secret-value"), "{shown}");
    }

    /// A registration endpoint answering every call the same way (`answer`),
    /// or not answering at all (`Err`): what a server down, slow or
    /// unreached does. Its first `refusals` calls are refused (a bare 403)
    /// before that. Its calls are counted.
    struct Answering {
        refusals: usize,
        answer: Result<(u16, Value), String>,
        calls: Mutex<usize>,
    }

    impl crate::remote_mcp::Transport for Answering {
        async fn send(&self, _request: crate::remote_mcp::HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
            let call = {
                let mut calls = self.calls.lock().unwrap();
                *calls += 1;
                *calls
            };
            let (status, body) = if call <= self.refusals { (403, json!({})) } else { self.answer.clone()? };
            Ok(crate::remote_mcp::HttpResponse { status, headers: vec![("content-type".to_owned(), "application/json".to_owned())], body: body.to_string().into_bytes() })
        }
    }

    /// Only the server's own refusal of the hub's callback falls back to
    /// pasting (Review 1 P2-2, Review 2 R2-P2-2): an outage, a timeout, a
    /// server that is not reached or blames itself is said as it is after one
    /// call, whatever error body a 5xx carries (a web framework's
    /// `{"error":"Internal Server Error"}`), and never moves a member whose
    /// hub callback works over to pasting.
    #[tokio::test]
    async fn only_a_refused_registration_falls_back_never_a_server_down_or_unreached() {
        let not_refusals: [Result<(u16, Value), String>; 10] = [
            Ok((408, json!({ "error": "request_timeout" }))),
            Ok((429, json!({ "error": "invalid_client_metadata", "error_description": "too many registrations" }))),
            Ok((503, json!({ "message": "run.cloud is temporarily offline" }))),
            Ok((500, json!({ "error": "server_error" }))),
            Ok((503, json!({ "error": "temporarily_unavailable" }))),
            Ok((500, json!({ "error": "Internal Server Error" }))),
            Ok((503, json!({ "error": { "code": "ServiceUnavailable" } }))),
            Ok((502, json!({ "error": "upstream connect error" }))),
            Err("https://auth.example.com/register did not answer within 30 s".into()),
            Err("https://auth.example.com/register could not be reached".into()),
        ];
        for answer in not_refusals {
            let server_side = Answering { refusals: 0, answer: answer.clone(), calls: Mutex::new(0) };
            let why = dcr_client(&server_side, &server(), Some(&paste_redirect()), TAIL, CallbackMode::Hub, &["read".into()], |_| None).await.unwrap_err();
            assert_eq!(*server_side.calls.lock().unwrap(), 1, "one call, no fallback: {answer:?}");
            assert!(!why.contains("pasted-back") && !why.contains("refused"), "{why}");
            if let Ok((status, _)) = &answer {
                assert!(why.contains(&format!(" answered {status}")), "said as the server's answer: {why}");
            }
            // A pasted-back sign-in's own is said after its one call too.
            let server_side = Answering { refusals: 0, answer: answer.clone(), calls: Mutex::new(0) };
            assert!(dcr_client(&server_side, &server(), Some(&paste_redirect()), &paste_redirect(), CallbackMode::Paste, &["read".into()], |_| None).await.is_err());
            assert_eq!(*server_side.calls.lock().unwrap(), 1, "{answer:?}");
            // Down once the hub's callback was refused: localhost is not tried.
            let server_side = Answering { refusals: 1, answer: answer.clone(), calls: Mutex::new(0) };
            let why = dcr_client(&server_side, &server(), Some(&paste_redirect()), TAIL, CallbackMode::Hub, &["read".into()], |_| None).await.unwrap_err();
            assert_eq!(*server_side.calls.lock().unwrap(), 2, "it stops there: {answer:?}");
            assert!(why.contains("refused the registration (403); registering for a pasted-back address failed too: "), "{why}");
        }
        // An RFC 7591 refusal (400 invalid_redirect_uri) and a bare 4xx both fall back.
        for (status, body) in [(400, json!({ "error": "invalid_redirect_uri", "error_description": "not allowed" })), (403, json!({}))] {
            let refusing = Answering { refusals: 0, answer: Ok((status, body)), calls: Mutex::new(0) };
            let why = dcr_client(&refusing, &server(), Some(&paste_redirect()), TAIL, CallbackMode::Hub, &["read".into()], |_| None).await.unwrap_err();
            assert_eq!(*refusing.calls.lock().unwrap(), 3, "the hub's callback, then loopback, then localhost: {why}");
            assert!(why.contains("registering for a pasted-back address failed too"), "{why}");
        }
        // Its words are never read: a 5xx that says it was "refused the
        // registration" upstream is still the server at fault, one call.
        for (redirect, mode) in [(TAIL.to_owned(), CallbackMode::Hub), (paste_redirect(), CallbackMode::Paste)] {
            let body = json!({ "error": "server_error", "error_description": "upstream refused the registration" });
            let misleading = Answering { refusals: 0, answer: Ok((500, body)), calls: Mutex::new(0) };
            let why = dcr_client(&misleading, &server(), Some(&paste_redirect()), &redirect, mode, &["read".into()], |_| None).await.unwrap_err();
            assert_eq!(*misleading.calls.lock().unwrap(), 1, "{why}");
            assert!(why.contains(" answered 500: server_error") && !why.contains("pasted-back"), "{why}");
        }
    }

    #[test]
    fn a_sign_in_that_names_no_level_is_at_the_profiles_else_the_most_offered() {
        use CapabilityTier::{Admin, ReadOnly, Standard};
        let three = [ReadOnly, Standard, Admin];
        // A new profile: the most offered.
        assert_eq!(sign_in_tier(None, None, &three).unwrap(), Admin);
        assert_eq!(sign_in_tier(Some(&Value::Null), None, &three).unwrap(), Admin);
        assert_eq!(sign_in_tier(None, None, &[ReadOnly, Standard]).unwrap(), Standard);
        assert_eq!(sign_in_tier(None, None, &[ReadOnly]).unwrap(), ReadOnly);
        assert_eq!(sign_in_tier(None, None, &[]).unwrap(), Standard);
        // A kept profile: its own level where it is offered, never raised.
        assert_eq!(sign_in_tier(None, Some(ReadOnly), &three).unwrap(), ReadOnly);
        assert_eq!(sign_in_tier(None, Some(ReadOnly), &[ReadOnly, Standard]).unwrap(), ReadOnly);
        assert_eq!(sign_in_tier(Some(&Value::Null), Some(Standard), &three).unwrap(), Standard);
        assert_eq!(sign_in_tier(None, Some(Admin), &three).unwrap(), Admin);
        // Asked outright: as asked.
        assert_eq!(sign_in_tier(Some(&json!("read_only")), Some(Admin), &three).unwrap(), ReadOnly);
        assert!(sign_in_tier(Some(&json!("root")), None, &three).is_err());
    }

    /// A profile kept at a level its integration's manifest has since
    /// dropped (an `admin` one of a CLI that is a hosted server now) signs in
    /// at the nearest it offers under it, never above it: one below every
    /// level offered stays as it is, and is refused with its scopes until a
    /// level is asked for outright.
    #[test]
    fn a_kept_level_no_longer_offered_signs_in_at_the_nearest_under_it_and_is_never_raised() {
        use CapabilityTier::{Admin, ReadOnly, Standard};
        for unsaid in [None, Some(&Value::Null)] {
            let at = |kept, offered: &[CapabilityTier]| sign_in_tier(unsaid, Some(kept), offered).unwrap();
            // The nearest under it.
            assert_eq!(at(Admin, &[ReadOnly, Standard]), Standard);
            assert_eq!(at(Admin, &[ReadOnly]), ReadOnly);
            assert_eq!(at(Admin, &[Standard]), Standard);
            assert_eq!(at(Standard, &[ReadOnly]), ReadOnly);
            assert_eq!(at(Standard, &[ReadOnly, Admin]), ReadOnly, "never raised where a lower one is offered");
            // None at or under it: never raised.
            assert_eq!(at(ReadOnly, &[Standard]), ReadOnly);
            assert_eq!(at(ReadOnly, &[Standard, Admin]), ReadOnly);
            // No levels offered: kept as it is.
            for kept in [ReadOnly, Standard, Admin] {
                assert_eq!(at(kept, &[]), kept);
            }
        }
        // Which is refused, never signed in at more: Rippling offers
        // `standard` alone.
        let rippling = crate::integrations::catalog().get("rippling").expect("rippling is built in").clone();
        let tier = sign_in_tier(None, Some(ReadOnly), &rippling.offered_tiers()).unwrap();
        assert_eq!(rippling.remote_mcp_scopes(None, tier).unwrap_err(), "read_only is not a level this integration offers");
        // Asked outright: as asked, never held to what is offered here
        // (its scopes refuse one that is not).
        assert_eq!(sign_in_tier(Some(&json!("admin")), Some(Standard), &[ReadOnly, Standard]).unwrap(), Admin);
        assert_eq!(sign_in_tier(Some(&json!("read_only")), Some(Admin), &[ReadOnly, Standard]).unwrap(), ReadOnly);
    }

    #[test]
    fn a_read_only_grant_held_by_scopes_is_refused_past_what_was_asked() {
        use pill_plugin::integration::ReadOnlyEnforcement;
        let mut f = flow(OWNER, "s-0123456789");
        f.auth.enforcement = ReadOnlyEnforcement::OauthScopes;
        assert!(held_to_level(&f, &GrantedScope::Said("read".into())).is_ok());
        assert!(held_to_level(&f, &GrantedScope::Said("read write".into())).is_err());
        assert!(held_to_level(&f, &GrantedScope::Unreadable).is_err());
        assert!(held_to_level(&f, &GrantedScope::Unsaid).is_ok(), "RFC 6749 5.1 unless the manifest asks");
        f.auth.require_granted_scope = true;
        assert!(held_to_level(&f, &GrantedScope::Unsaid).is_err(), "fail-closed");
        f.auth.enforcement = ReadOnlyEnforcement::ToolAnnotations;
        assert!(held_to_level(&f, &GrantedScope::Said("read write".into())).is_ok(), "held by annotations instead");
        f.tier = CapabilityTier::Standard;
        f.auth.enforcement = ReadOnlyEnforcement::Both;
        assert!(held_to_level(&f, &GrantedScope::Said("read write".into())).is_ok());
    }

    /// Google Workspace's Read-only sign-in as Google answers it
    /// (`itm_01M9QDJ6X79W8345RYJQYT7VXV` Review 1 P1-2): asking for
    /// `userinfo.profile` makes Google add `openid` to the granted `scope`,
    /// so the shipped manifest asks for `openid` too and the grant holds;
    /// without it, or with any write scope granted, it fails closed. Read
    /// from the shipped manifest, so a scope edit there is checked here.
    #[test]
    fn google_workspace_read_only_holds_when_google_adds_openid() {
        use crate::remote_mcp::ToolPolicy;
        use pill_plugin::integration::{IntegrationManifest, ReadOnlyEnforcement};
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/google-workspace/pill-plugin.json");
        let manifest = IntegrationManifest::from_json(&std::fs::read_to_string(path).unwrap()).unwrap();
        let spec = manifest.auth.remote_mcp_oauth.clone().unwrap();
        let (enforcement, required) = (spec.read_only_enforcement(), spec.require_granted_scope);
        assert_eq!((enforcement, required), (ReadOnlyEnforcement::Both, true));
        let asked = spec.scopes.for_tier(pill_plugin::integration::CapabilityTier::ReadOnly);
        assert!(asked.iter().any(|s| s == "openid") && asked.iter().any(|s| s.ends_with("/userinfo.profile")), "{asked:?}");

        // Google's answer: every scope asked for, `openid` among them, in
        // its own order.
        let mut said: Vec<&str> = asked.iter().map(String::as_str).collect();
        said.reverse();
        let google = GrantedScope::Said(said.join(" "));
        let mut f = flow(OWNER, "s-google-0123456789");
        f.integration_id = "google-workspace".into();
        f.tier = CapabilityTier::ReadOnly;
        f.requested_scopes = asked.clone();
        f.auth.enforcement = enforcement;
        f.auth.require_granted_scope = required;
        f.auth.read_only_scopes = asked.clone();
        assert!(held_to_level(&f, &google).is_ok(), "a Read-only sign-in is kept");
        let policy = ToolPolicy::new_with_scope_requirement(CapabilityTier::ReadOnly, enforcement, &asked, &google, &asked, required);
        assert!(policy.read_only_scopes_verified());
        let read = json!({ "name": "search_threads", "annotations": { "readOnlyHint": true, "destructiveHint": false } });
        let write = json!({ "name": "send_message", "annotations": { "readOnlyHint": false, "destructiveHint": false } });
        assert!(policy.allows(&read) && !policy.allows(&write), "Read-only lists read tools alone");

        // Had the manifest not asked for `openid`, Google's added one would
        // refuse every Read-only sign-in.
        let without: Vec<String> = asked.iter().filter(|s| *s != "openid").cloned().collect();
        let mut bare = f.clone();
        bare.requested_scopes = without.clone();
        assert!(held_to_level(&bare, &google).is_err());
        assert!(!ToolPolicy::new_with_scope_requirement(CapabilityTier::ReadOnly, enforcement, &without, &google, &without, required).read_only_scopes_verified());

        // A write scope Google adds (one the client was granted before) is
        // refused, and a grant Google does not say is never taken as read.
        let wider = GrantedScope::Said(format!("{} https://www.googleapis.com/auth/gmail.modify", said.join(" ")));
        assert!(held_to_level(&f, &wider).is_err());
        let refused = ToolPolicy::new_with_scope_requirement(CapabilityTier::ReadOnly, enforcement, &asked, &wider, &asked, required);
        assert!(!refused.read_only_scopes_verified() && !refused.allows(&read), "every tool refused");
        assert!(held_to_level(&f, &GrantedScope::Unsaid).is_err(), "require_granted_scope");
    }

    // ------------------------------------------- CIMD redirect negotiation

    const CIMD: &str = "https://pill.dev/oauth/client.json";
    const HUB_CALLBACK: &str = "https://hub.example.com/oauth/remote-mcp/callback";
    const PINNED: &str = "http://localhost:51125/callback";

    /// A host serving one answer for a Client ID Metadata Document; the
    /// addresses it was asked for, kept in order.
    struct CimdHost {
        status: u16,
        body: Vec<u8>,
        headers: Vec<(String, String)>,
        asked: Mutex<Vec<String>>,
    }

    impl CimdHost {
        fn answering(status: u16, body: impl Into<Vec<u8>>) -> CimdHost {
            CimdHost { status, body: body.into(), headers: vec![("content-type".into(), "application/json".into())], asked: Mutex::new(Vec::new()) }
        }

        /// Pill's public document, listing these redirect addresses.
        fn listing(redirects: &[&str]) -> CimdHost {
            let document = crate::remote_mcp::build_cimd_document(CIMD, &redirects.iter().map(|r| (*r).to_owned()).collect::<Vec<_>>(), CLIENT_NAME).unwrap();
            CimdHost::answering(200, document.to_string())
        }

        fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().clone()
        }
    }

    impl crate::remote_mcp::Transport for CimdHost {
        async fn send(&self, request: crate::remote_mcp::HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
            assert_eq!(request.method, "GET", "a document is only ever read");
            self.asked.lock().unwrap().push(request.url);
            Ok(crate::remote_mcp::HttpResponse { status: self.status, headers: self.headers.clone(), body: self.body.clone() })
        }
    }

    fn cimd_server() -> AuthorizationServer {
        AuthorizationServer { registration_endpoint: None, token_endpoint_auth_methods_supported: Some(vec!["none".into()]), client_id_metadata_document_supported: true, ..server() }
    }

    /// One query parameter of an address, decoded.
    fn param(url: &str, key: &str) -> Option<String> {
        let query = url.split_once('?')?.1;
        query.split('&').find_map(|pair| pair.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| percent_decode(v)))
    }

    /// The sign-in a CIMD client starts once its redirect is settled, as
    /// `start` makes it: the plan's token client, the resolved redirect.
    fn cimd_start(redirect: &str) -> (AuthorizationStart, TokenClient) {
        let plan = ClientPlan::Cimd { client_id: CIMD.into() };
        let token_client = TokenClient::from_plan(&cimd_server(), &plan, Vec::new(), false, false).unwrap();
        let started = start_authorization(&cimd_server(), &token_client.client_id, redirect, &["read".into()], "https://mcp.example.com/mcp").unwrap();
        (started, token_client)
    }

    /// Scenario 1: a screen on `https://hub.tail` (the hub's callback there)
    /// with Pill's public document, which lists the loopback address alone:
    /// the sign-in moves to it, pasted back, never "could not start".
    #[tokio::test]
    async fn a_cimd_sign_in_on_an_unlisted_hub_origin_moves_to_the_pasted_loopback_address() {
        let host = CimdHost::listing(&[&paste_redirect()]);
        let (redirect, mode) = cimd_redirect(&host, CIMD, TAIL, CallbackMode::Hub, false).await.expect("moved to loopback");
        assert_eq!((redirect.as_str(), mode), (paste_redirect().as_str(), CallbackMode::Paste));
        assert_eq!(host.asked(), [CIMD.to_owned()], "the document alone, read once");
        let (started, token_client) = cimd_start(&redirect);
        assert_eq!(token_client.client_id, CIMD);
        assert_eq!(param(&started.url, "client_id").as_deref(), Some(CIMD), "{}", started.url);
        assert_eq!(param(&started.url, "redirect_uri").as_deref(), Some("http://127.0.0.1:51180/"), "{}", started.url);
        assert!(started.url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A51180%2F"), "{}", started.url);
        assert!(pasted_return(&format!("{}?code=c&state={}", paste_redirect(), started.state), &started).is_ok(), "the address bar's return is taken");
        // A screen that gave no address of the hub's is pasted back as well.
        let (redirect, mode) = cimd_redirect(&host, CIMD, &paste_redirect(), CallbackMode::Paste, false).await.unwrap();
        assert_eq!((redirect, mode), (paste_redirect(), CallbackMode::Paste));
    }

    /// Scenario 2: a custom document that lists the hub's own callback on
    /// its public address keeps the sign-in on the hub.
    #[tokio::test]
    async fn a_cimd_sign_in_whose_document_lists_the_hub_callback_stays_on_the_hub() {
        let both = CimdHost::listing(&[HUB_CALLBACK, &paste_redirect()]);
        let (redirect, mode) = cimd_redirect(&both, CIMD, HUB_CALLBACK, CallbackMode::Hub, false).await.unwrap();
        assert_eq!((redirect.as_str(), mode), (HUB_CALLBACK, CallbackMode::Hub));
        let hub_only = CimdHost::listing(&[HUB_CALLBACK]);
        let (redirect, mode) = cimd_redirect(&hub_only, CIMD, HUB_CALLBACK, CallbackMode::Hub, false).await.unwrap();
        assert_eq!((redirect.as_str(), mode), (HUB_CALLBACK, CallbackMode::Hub));
        let (started, _) = cimd_start(&redirect);
        assert_eq!(param(&started.url, "redirect_uri").as_deref(), Some(HUB_CALLBACK), "{}", started.url);
        // Another hub origin the document does not list falls to loopback
        // where listed, else is refused.
        let (redirect, mode) = cimd_redirect(&both, CIMD, TAIL, CallbackMode::Hub, false).await.unwrap();
        assert_eq!((redirect, mode), (paste_redirect(), CallbackMode::Paste));
        let why = cimd_redirect(&hub_only, CIMD, TAIL, CallbackMode::Hub, false).await.unwrap_err();
        assert!(why.contains(CIMD) && why.contains("does not list"), "{why}");
        // A pasted-back sign-in never takes a hub callback it did not ask for.
        let why = cimd_redirect(&hub_only, CIMD, &paste_redirect(), CallbackMode::Paste, false).await.unwrap_err();
        assert!(why.contains("does not list"), "{why}");
    }

    /// Scenario 3: an address the manifest pins is held to exactly: taken
    /// where the document lists it, refused where it does not (never
    /// quietly moved to the loopback address, even one the document lists).
    #[tokio::test]
    async fn a_cimd_sign_in_with_a_pinned_redirect_is_held_to_it() {
        let listed = CimdHost::listing(&[PINNED, &paste_redirect()]);
        let (redirect, mode) = cimd_redirect(&listed, CIMD, PINNED, CallbackMode::Paste, true).await.unwrap();
        assert_eq!((redirect.as_str(), mode), (PINNED, CallbackMode::Paste));
        let (started, _) = cimd_start(&redirect);
        assert_eq!(param(&started.url, "redirect_uri").as_deref(), Some(PINNED), "{}", started.url);
        let unlisted = CimdHost::listing(&[&paste_redirect()]);
        let why = cimd_redirect(&unlisted, CIMD, PINNED, CallbackMode::Paste, true).await.unwrap_err();
        assert!(why.contains("pinned redirect") && why.contains(PINNED) && why.contains(CIMD), "{why}");
    }

    /// Scenario 4: a document not found, not JSON, not its own client, not
    /// a public client, reached through a redirect, or listing neither the
    /// sign-in's redirect nor the loopback one stops the sign-in before any
    /// browser is opened, saying why; an address that is no document's is
    /// never even asked.
    #[tokio::test]
    async fn a_cimd_document_unreachable_invalid_or_without_a_usable_redirect_stops_the_sign_in() {
        let good = crate::remote_mcp::build_cimd_document(CIMD, &[paste_redirect()], CLIENT_NAME).unwrap();
        let changed = |change: &dyn Fn(&mut Value)| {
            let mut doc = good.clone();
            change(&mut doc);
            CimdHost::answering(200, doc.to_string())
        };
        let mut redirected = CimdHost::answering(302, "");
        redirected.headers = vec![("location".into(), "https://evil.example.com/client.json".into())];
        let cases: Vec<(&str, CimdHost, &str)> = vec![
            ("not found", CimdHost::answering(404, "not found"), "answered 404"),
            ("server error", CimdHost::answering(500, ""), "answered 500"),
            ("not JSON", CimdHost::answering(200, "<html>"), "is not JSON"),
            ("wrong client_id", changed(&|d| d["client_id"] = json!("https://pill.dev/oauth/other.json")), "client_id is not its own address"),
            ("a secret", changed(&|d| d["client_secret"] = json!("s3cr3t")), "client secret"),
            ("not public", changed(&|d| d["token_endpoint_auth_method"] = json!("client_secret_basic")), "is not none"),
            ("no redirects", changed(&|d| d["redirect_uris"] = json!([])), "no redirect_uris"),
            ("a private redirect", changed(&|d| d["redirect_uris"] = json!(["http://evil.example.com/cb"])), "redirect_uris"),
            ("no loopback", CimdHost::listing(&["http://127.0.0.1:9/"]), "does not list this sign-in's redirect address or Pill's loopback callback"),
            ("a redirect", redirected, "redirect"),
        ];
        for (what, host, says) in cases {
            let why = cimd_redirect(&host, CIMD, TAIL, CallbackMode::Hub, false).await.expect_err(what);
            assert!(why.contains(says), "{what}: {why}");
            assert_eq!(host.asked(), [CIMD.to_owned()], "{what}: the document alone, once");
        }
        // An address no document may live at is refused unasked.
        for bad in ["http://pill.dev/oauth/client.json", "https://127.0.0.1/client.json", "https://pill.dev/", "https://pill.dev/a?x=1"] {
            let host = CimdHost::listing(&[&paste_redirect()]);
            assert!(cimd_redirect(&host, bad, TAIL, CallbackMode::Hub, false).await.is_err(), "{bad}");
            assert!(host.asked().is_empty(), "{bad} was never asked");
        }
    }

    /// Where something may happen between two steps of a sign-in or a level
    /// changed ([`meanwhile`]).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Seam {
        /// Between a finish's read of its profile and its write.
        Level,
        /// Between a finish's profile brought to its level and its turn of
        /// that level.
        Turn,
        /// Between a sign-in kept and its profile looked at again.
        Kept,
        /// Between a machine handed a sign-in, or not, and its profile looked
        /// at again.
        Handed,
        /// Between the sign-in let go by a level changed and the change.
        Narrow,
        /// Between a profile found at the level it had and its sign-in kept
        /// again.
        PutBack,
        /// Between a lowering's turn over and its machines asked for what
        /// they hold.
        Lowered,
    }

    /// What happens there, past every lock: straight to the record or the
    /// key store.
    pub(crate) enum Meanwhile {
        Change(Box<Command>),
        Keep(String, Box<RemoteMcpTokens>),
        /// The flow of this id called off.
        Stop(String),
        Do(Box<dyn FnOnce(&WayIn) + Send>),
    }

    /// `what` happens at the next pass of `seam` with nothing of it yet.
    pub(crate) fn at(way: &WayIn, seam: Seam, what: Meanwhile) {
        way.remote_mcp_oauth.meanwhile.lock().unwrap().push((seam, what));
    }

    /// The next of what happens at `seam`; a sign-in kept with the change
    /// after it, where one follows.
    pub(crate) async fn meanwhile(way: &WayIn, member: &MemberId, seam: Seam) {
        loop {
            let next = {
                let mut waiting = way.remote_mcp_oauth.meanwhile.lock().unwrap();
                waiting.iter().position(|(at, _)| *at == seam).map(|at| waiting.remove(at).1)
            };
            match next {
                Some(Meanwhile::Keep(key, tokens)) => {
                    RemoteMcpTokenStore::new(way.keys.clone()).save(&key, &tokens, 1).unwrap();
                }
                Some(Meanwhile::Do(what)) => {
                    what(way);
                    return;
                }
                Some(Meanwhile::Stop(id)) => {
                    let _ = crate::integrations::oauth_pkce::cancel(way, member, &id);
                    way.remote_mcp_oauth.cancel(&id, member);
                    return;
                }
                Some(Meanwhile::Change(command)) => {
                    let envelope = pill_proto::Envelope::new(way.command_id("meanwhile", "test"), Actor::Member { member: member.clone() }, *command);
                    way.record.apply(envelope).await.unwrap();
                    return;
                }
                None => return,
            }
        }
    }

    /// An `integration.profile_update` of `profile`.
    pub(crate) fn update(profile: &str, mut args: Value) -> Command {
        args["profile"] = json!(profile);
        serde_json::from_value(json!({ "name": "integration.profile_update", "args": args })).unwrap()
    }

    /// Intercom's own entry, its sign-in replaced by `auth` and its server at
    /// one address.
    fn asking(auth: Value) -> Entry {
        let mut entry = crate::integrations::catalog().get("intercom").unwrap().clone();
        entry.raw.edit(|raw| {
            raw["auth"] = auth;
            raw["runtime"]["remote_mcp_url"] = json!("https://mcp.example.com/mcp");
        });
        entry.manifest = serde_json::from_value(entry.raw.read()).unwrap();
        entry
    }

    fn values(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect()
    }

    fn kept_row(provider: Option<&str>, fields: &[(&str, &str)]) -> IntegrationProfileRow {
        serde_json::from_value(json!({
            "id": "ipf_01ARZ3NDEKTSV4RRFFQ69G5FA1", "integration_id": "intercom", "name": "Work", "slug": "work", "capability_tier": "standard",
            "provider": provider, "fields": values(fields), "created_at": 1, "updated_at": 1, "rev": 1, "created_rev": 1
        }))
        .unwrap()
    }

    fn given(provider: Option<&str>, fields: &[(&str, &str)]) -> Flow {
        Flow { provider: provider.map(str::to_owned), fields: values(fields), ..flow(OWNER, "state-fields") }
    }

    /// A profile's leftover values are read by the way in it has now, never
    /// the one the sign-in started with: a move meanwhile keeps the new
    /// way's values. One that names none is read by the sign-in's.
    #[test]
    fn leftover_values_are_read_by_the_profiles_own_way_in() {
        let way = |id: &str, field: &str| json!({ "id": id, "name": id, "flow": "remote_mcp_oauth", "fields": [{ "name": field, "label": field }], "remote_mcp_oauth": { "scopes": ["read"] } });
        let mut auth = json!({ "providers": [way("cloud", "region"), way("server", "realm")] });
        let started = given(Some("cloud"), &[("region", "eu")]);
        let moved = kept_row(Some("server"), &[("realm", "ops"), ("org", "northfield")]);
        assert_eq!(migrated_fields(&asking(auth.clone()), &started, &moved), Some(values(&[("realm", "ops")])));
        let moved = kept_row(Some("server"), &[("realm", "ops")]);
        assert_eq!(migrated_fields(&asking(auth.clone()), &started, &moved), None, "good as it is");
        // No way named by the profile: the sign-in's says what it declares.
        auth["legacy_provider"] = json!("cloud");
        let unnamed = kept_row(None, &[("region", "us"), ("realm", "ops")]);
        assert_eq!(migrated_fields(&asking(auth), &started, &unnamed), Some(values(&[("region", "us")])));
    }

    /// A value kept that its select no longer offers gives way to what the
    /// sign-in was given, with a leftover name beside it or none; a profile
    /// whose values are good is never touched, and one nothing given would
    /// mend is left as it was.
    #[test]
    fn a_value_no_longer_offered_gives_way_to_what_the_sign_in_was_given() {
        let entry = asking(json!({
            "flow": "remote_mcp_oauth",
            "fields": [
                { "name": "site", "label": "Site", "type": "select", "options": [{ "value": "us", "label": "US" }, { "value": "eu", "label": "EU" }] },
                { "name": "team", "label": "Team", "required": true }
            ],
            "remote_mcp_oauth": { "scopes": ["read"] }
        }));
        let good = given(None, &[("site", "eu"), ("team", "ops")]);
        let becomes = |flow: &Flow, fields: &[(&str, &str)]| migrated_fields(&entry, flow, &kept_row(None, fields));
        let whole = Some(values(&[("site", "eu"), ("team", "ops")]));
        assert_eq!(becomes(&good, &[("site", "gov"), ("team", "core")]), whole);
        assert_eq!(becomes(&good, &[("site", "gov"), ("team", "core"), ("org", "northfield")]), whole);
        // Its own values stand wherever they do; what is missing is filled in.
        assert_eq!(becomes(&good, &[("site", "us"), ("team", "core")]), None);
        assert_eq!(becomes(&good, &[("site", "us"), ("team", "core"), ("org", "northfield")]), Some(values(&[("site", "us"), ("team", "core")])));
        assert_eq!(becomes(&good, &[("site", "us")]), Some(values(&[("site", "us"), ("team", "ops")])));
        assert_eq!(becomes(&good, &[("org", "northfield")]), whole, "nothing left of its own: what was given, never dropped");
        // Signed in with none, at the server's default: held to that, never to
        // a value that reaches no server.
        assert_eq!(becomes(&given(None, &[]), &[("site", "gov"), ("team", "core")]), Some(values(&[])));
        // Nothing given would mend it.
        assert_eq!(becomes(&given(None, &[("site", "gov"), ("team", "core")]), &[("site", "gov"), ("team", "core")]), None);
    }

    #[test]
    fn only_a_level_lowered_since_the_start_and_under_the_sign_in_ends_it() {
        use CapabilityTier::{Admin, ReadOnly, Standard};
        for (started, tier, now, lowered) in [
            (Some(Standard), Standard, ReadOnly, true),
            (Some(Admin), Standard, ReadOnly, true),
            (Some(Admin), Standard, Standard, false),
            (Some(Admin), Standard, Admin, false),
            (Some(ReadOnly), Standard, ReadOnly, false),
            (Some(Standard), ReadOnly, ReadOnly, false),
            (Some(ReadOnly), Standard, Admin, false),
            (None, Standard, ReadOnly, false),
        ] {
            let flow = Flow { started_tier: started, tier, ..flow(OWNER, "state-level") };
            assert_eq!(lowered_meanwhile(&flow, now), lowered, "started {started:?}, signing in at {tier:?}, now {now:?}");
        }
    }

    /// A hub with an Intercom profile, and a sign-in of it whose calls out are
    /// done: what is left is [`keep`].
    struct Keeping {
        hub: crate::Hub,
        flow: Flow,
        key: String,
        dir: PathBuf,
    }

    impl Keeping {
        async fn new(name: &str, started: CapabilityTier, tier: CapabilityTier, fields: &[(&str, &str)]) -> Keeping {
            let dir = std::env::temp_dir().join(format!("pill-oauth-keep-{name}-{}-{}", std::process::id(), crate::now_ms()));
            std::fs::create_dir_all(&dir).unwrap();
            let clock = Arc::new(crate::clock::ManualClock::at(1_900_000_000_000));
            let config = crate::Config::at(&dir);
            let member = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
            let hub = crate::Hub::start(config, clock).await.unwrap();
            // Straight to the record: the hub refuses some of these today.
            let add = json!({ "name": "integration.profile_add", "args": { "integration_id": "intercom", "name": "Work", "slug": "work", "capability_tier": started.as_str(), "fields": values(fields) } });
            for (id, command) in [("connect", json!({ "name": "integration.connect", "args": { "integration_id": "intercom" } })), ("add", add)] {
                hub.record.apply(pill_proto::Envelope::new(id, Actor::Member { member: member.clone() }, serde_json::from_value::<Command>(command).unwrap())).await.unwrap_or_else(|why| panic!("{id}: {why:?}"));
            }
            let row = hub.record.read(|store| store.all::<IntegrationProfileRow>()).await.unwrap().into_iter().find(|row| row.integration_id == "intercom").unwrap();
            let mcp_url = server_of(&hub.way, &row, None).unwrap();
            let flow = Flow { integration_id: "intercom".into(), profile_id: Some(row.id.as_str().to_owned()), tier, started_tier: Some(started), mcp_url, ..flow(member.as_str(), "state-keep") };
            hub.way.remote_mcp_oauth.add("rmo_keep", flow.clone()).unwrap();
            let key = crate::remote_mcp::token_key("intercom", Some(row.id.as_str()));
            Keeping { hub, flow, key, dir }
        }

        /// The profile changed between the finish's read of it and its write.
        fn meanwhile(&self, args: Value) {
            self.at(Seam::Level, args);
        }

        /// The profile changed at `seam`, past every lock.
        fn at(&self, seam: Seam, args: Value) {
            at(&self.hub.way, seam, Meanwhile::Change(Box::new(update(self.profile(), args))));
        }

        fn profile(&self) -> &str {
            self.flow.profile_id.as_deref().unwrap()
        }

        /// A sign-in kept under the profile's key, by its access token.
        fn token(&self, access: &str, scopes: &[&str]) -> RemoteMcpTokens {
            RemoteMcpTokens { access_token: access.into(), signed_in_scopes: scopes.iter().map(|scope| (*scope).to_owned()).collect(), ..registered_before("https://hub.tail/oauth/remote-mcp/callback") }
        }

        fn save(&self, tokens: &RemoteMcpTokens) {
            RemoteMcpTokenStore::new(self.hub.keys.clone()).save(&self.key, tokens, 1).unwrap();
        }

        fn access(&self) -> Option<String> {
            RemoteMcpTokenStore::new(self.hub.keys.clone()).load(&self.key).map(|(tokens, _)| tokens.access_token)
        }

        /// The owner's own change of the profile, held to its revision where
        /// `rev` is given, as the hub takes it.
        async fn change(&self, id: &str, args: Value, rev: Option<pill_proto::Revision>) -> Result<Applied, Rejected> {
            let mut envelope = pill_proto::Envelope::new(id, Actor::Member { member: self.flow.member.clone() }, update(self.profile(), args));
            envelope.expect = rev.into_iter().map(|rev| pill_proto::Expect { row: pill_proto::RowRef::new(pill_proto::RowKind::IntegrationProfile, self.profile()), rev }).collect();
            self.hub.way.apply(envelope).await
        }

        async fn keep(&self) -> Result<u64, Rejected> {
            keep(&self.hub.way, "rmo_keep", &self.flow, Traded { kept: registered_before("https://hub.tail/oauth/remote-mcp/callback"), tool_count: 2, hidden: Vec::new() }).await
        }

        async fn row(&self) -> IntegrationProfileRow {
            let id = self.flow.profile_id.clone().unwrap();
            self.hub.record.read(move |store| store.find::<IntegrationProfileRow>(&id)).await.unwrap().unwrap()
        }

        fn signed_in(&self) -> bool {
            self.hub.keys.secret_set_at(&self.key).is_some()
        }

        fn removal(&self) -> Command {
            serde_json::from_value(json!({ "name": "integration.profile_remove", "args": { "profile": self.profile() } })).unwrap()
        }

        /// The version the next sign-in kept here is given: one past every
        /// one ever written, let go since or not.
        fn next_version(&self) -> u64 {
            RemoteMcpTokenStore::new(self.hub.keys.clone()).save(&self.key, &self.token("at-next", &["read"]), 1).unwrap()
        }
    }

    impl Drop for Keeping {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// A profile renamed and tidied on the same server as its sign-in is kept
    /// keeps both: read again, there is nothing of an earlier manifest's to
    /// clear; one moved to another server keeps its new address and refuses
    /// the old server's sign-in.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_change_made_as_a_sign_in_is_kept_is_never_written_over() {
        let keeping = Keeping::new("change", CapabilityTier::Standard, CapabilityTier::Standard, &[("region", "eu"), ("org", "northfield")]).await;
        keeping.meanwhile(json!({ "name": "Operations", "fields": { "region": "eu" } }));
        assert_eq!(keeping.keep().await, Ok(2));
        let row = keeping.row().await;
        assert_eq!((row.name.as_str(), row.fields, row.auth_state), ("Operations", values(&[("region", "eu")]), ProfileAuthState::Ok));
        assert!(keeping.signed_in());

        let moved = Keeping::new("moved", CapabilityTier::Standard, CapabilityTier::Standard, &[("region", "eu"), ("org", "northfield")]).await;
        moved.meanwhile(json!({ "name": "Operations", "fields": { "region": "us" } }));
        assert_eq!(moved.keep().await, Err(Rejected::invalid(MOVED_MEANWHILE)));
        let row = moved.row().await;
        assert_eq!((row.name.as_str(), row.fields), ("Operations", values(&[("region", "us")])));
        assert!(!moved.signed_in());
    }

    /// Lowered between the finish's read and its write, a profile is never
    /// raised back, and the broader sign-in is not kept.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_profile_lowered_as_its_sign_in_is_kept_stays_lowered() {
        // `admin`, from an earlier manifest: signing in at `standard`.
        let keeping = Keeping::new("lowered", CapabilityTier::Admin, CapabilityTier::Standard, &[("region", "eu")]).await;
        keeping.meanwhile(json!({ "capability_tier": "read_only" }));
        assert_eq!(keeping.keep().await, Err(Rejected::invalid(LOWERED_MEANWHILE)));
        let row = keeping.row().await;
        assert_eq!((row.capability_tier, row.auth_state, row.auth_reason.as_deref()), (CapabilityTier::ReadOnly, ProfileAuthState::Expired, Some(NARROWED_REASON)));
        assert!(!keeping.signed_in());
    }

    /// A profile that keeps changing is tried [`UPDATE_TRIES`] times, then
    /// the finish says so with nothing kept.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_profile_that_keeps_changing_is_tried_a_few_times_and_no_more() {
        for (changes, kept) in [(UPDATE_TRIES - 1, true), (UPDATE_TRIES, false)] {
            let keeping = Keeping::new(&format!("tries-{changes}"), CapabilityTier::ReadOnly, CapabilityTier::Standard, &[("region", "eu")]).await;
            for n in 1..=changes {
                keeping.meanwhile(json!({ "name": format!("Work {n}") }));
            }
            let said = keeping.keep().await;
            let row = keeping.row().await;
            assert_eq!((row.name, keeping.signed_in()), (format!("Work {changes}"), kept), "{changes} changes");
            if kept {
                assert_eq!((said, row.capability_tier), (Ok(2), CapabilityTier::Standard), "raised as asked, once it held still");
            } else {
                assert!(said.unwrap_err().to_string().contains("the profile could not be updated"));
                assert_eq!(row.capability_tier, CapabilityTier::ReadOnly);
            }
        }
    }

    /// Another sign-in finished meanwhile, at a lower level it brought the
    /// profile to: this broader one is not kept, and that one stays good.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sign_in_made_meanwhile_at_a_lower_level_stands() {
        let mut keeping = Keeping::new("stands", CapabilityTier::ReadOnly, CapabilityTier::Standard, &[]).await;
        keeping.flow.started_tier = Some(CapabilityTier::Standard);
        let other = RemoteMcpTokens { access_token: "at-reading".into(), ..registered_before("https://hub.tail/oauth/remote-mcp/callback") };
        let store = RemoteMcpTokenStore::new(keeping.hub.keys.clone());
        store.save(&keeping.key, &other, 1).unwrap();
        assert_eq!(keeping.keep().await, Err(Rejected::invalid(LOWERED_MEANWHILE)));
        let row = keeping.row().await;
        assert_eq!((row.capability_tier, row.auth_state), (CapabilityTier::ReadOnly, ProfileAuthState::Ok));
        assert_eq!(store.load(&keeping.key).map(|(tokens, _)| tokens.access_token).as_deref(), Some("at-reading"));
    }

    /// A level changed another way while a lowering had let the sign-in go
    /// (at or under what it lowers to, or between the two), or its profile
    /// removed: the lowering refused, or with nothing left to do, never puts
    /// the broader sign-in back. One refused for anything else does.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_lowering_not_made_puts_its_sign_in_back_only_under_the_level_it_had() {
        use CapabilityTier::{Admin, ReadOnly, Standard};
        for (name, held, meanwhile, now) in [("same", Standard, "read_only", ReadOnly), ("between", Admin, "standard", Standard)] {
            let keeping = Keeping::new(&format!("lost-{name}"), held, held, &[]).await;
            keeping.save(&keeping.token("at-broad", &["read", "write"]));
            keeping.at(Seam::Narrow, json!({ "capability_tier": meanwhile }));
            let rev = keeping.row().await.rev;
            let said = keeping.change("lower", json!({ "capability_tier": "read_only" }), Some(rev)).await;
            assert!(matches!(said, Err(Rejected::Expect { .. })), "{name}: {said:?}");
            assert_eq!(keeping.access(), None, "{name}: never back under a lower level");
            let row = keeping.row().await;
            assert_eq!((row.capability_tier, row.auth_state, row.auth_reason.as_deref()), (now, ProfileAuthState::Expired, Some(NARROWED_REASON)), "{name}");
        }

        // Nothing left to do: skipped, not refused.
        let keeping = Keeping::new("lost-skipped", Standard, Standard, &[]).await;
        keeping.save(&keeping.token("at-broad", &["read", "write"]));
        keeping.at(Seam::Narrow, json!({ "capability_tier": "read_only" }));
        let said = keeping.change("lower", json!({ "capability_tier": "read_only" }), None).await.unwrap();
        assert!(!matches!(said.output, Output::Done), "{:?}", said.output);
        assert_eq!(keeping.access(), None);

        // Removed.
        let keeping = Keeping::new("lost-removed", Standard, Standard, &[]).await;
        keeping.save(&keeping.token("at-broad", &["read", "write"]));
        let remove = serde_json::from_value(json!({ "name": "integration.profile_remove", "args": { "profile": keeping.profile() } })).unwrap();
        at(&keeping.hub.way, Seam::Narrow, Meanwhile::Change(Box::new(remove)));
        assert!(keeping.change("lower", json!({ "capability_tier": "read_only" }), None).await.is_err());
        assert_eq!(keeping.access(), None, "nothing under a profile that is gone");

        // Refused for a change that left the level be: back as it was.
        let keeping = Keeping::new("lost-renamed", Standard, Standard, &[]).await;
        keeping.save(&keeping.token("at-broad", &["read", "write"]));
        keeping.at(Seam::Narrow, json!({ "name": "Operations" }));
        let rev = keeping.row().await.rev;
        assert!(matches!(keeping.change("lower", json!({ "capability_tier": "read_only" }), Some(rev)).await, Err(Rejected::Expect { .. })));
        assert_eq!(keeping.access().as_deref(), Some("at-broad"));
        let row = keeping.row().await;
        assert_eq!((row.capability_tier, row.auth_state), (Standard, ProfileAuthState::Ok), "still signed in");
    }

    /// A sign-in kept at the lower level while a lowering is made, or before
    /// one that waited its turn, is good: neither let go, written over nor
    /// said to be signed out.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_lowering_never_takes_the_sign_in_made_at_the_lower_level() {
        for (name, stale) in [("made", false), ("refused", true)] {
            let keeping = Keeping::new(&format!("newer-{name}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
            keeping.save(&keeping.token("at-broad", &["read", "write"]));
            at(&keeping.hub.way, Seam::Narrow, Meanwhile::Keep(keeping.key.clone(), Box::new(keeping.token("at-reading", &["read"]))));
            let rev = keeping.row().await.rev;
            if stale {
                keeping.at(Seam::Narrow, json!({ "capability_tier": "read_only" }));
            }
            let said = keeping.change("lower", json!({ "capability_tier": "read_only" }), Some(rev)).await;
            assert_eq!(said.is_err(), stale, "{said:?}");
            assert_eq!(keeping.access().as_deref(), Some("at-reading"), "{name}");
            let row = keeping.row().await;
            assert_eq!((row.capability_tier, row.auth_state), (CapabilityTier::ReadOnly, ProfileAuthState::Ok), "{name}");

            // One more, its turn come after both: it lowers nothing.
            let _ = keeping.change("again", json!({ "capability_tier": "read_only" }), Some(rev)).await;
            assert_eq!(keeping.access().as_deref(), Some("at-reading"), "{name}: again");
            assert_eq!(keeping.row().await.auth_state, ProfileAuthState::Ok, "{name}: again");
        }
    }

    /// Lowerings at once, each as it read the profile, or whatever it is now:
    /// one is made, and the broader sign-in is gone for good.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn lowerings_at_once_leave_no_broader_sign_in() {
        let keeping = Keeping::new("at-once", CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
        for round in 0..20 {
            keeping.save(&keeping.token("at-broad", &["read", "write"]));
            let rev = (round % 2 == 0).then_some(keeping.row().await.rev);
            let ids: Vec<String> = (0..4).map(|n| format!("lower-{round}-{n}")).collect();
            let said = futures_util::future::join_all(ids.iter().map(|id| keeping.change(id, json!({ "capability_tier": "read_only" }), rev))).await;
            assert_eq!(said.iter().filter(|said| matches!(said, Ok(done) if matches!(done.output, Output::Done))).count(), 1, "round {round}: {said:?}");
            assert_eq!(keeping.access(), None, "round {round}");
            let row = keeping.row().await;
            assert_eq!((row.capability_tier, row.auth_state), (CapabilityTier::ReadOnly, ProfileAuthState::Expired), "round {round}");
            keeping.change(&format!("raise-{round}"), json!({ "capability_tier": "standard" }), None).await.unwrap();
        }
    }

    /// Lowered as its sign-in is kept: that one is let go, renewed since or
    /// not; another kept in its place is not, nor is its profile said to be
    /// signed out.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sign_in_let_go_as_it_is_kept_takes_no_newer_one_with_it() {
        let traded = registered_before("https://hub.tail/oauth/remote-mcp/callback");
        for (name, put, stands) in [
            ("alone", None, false),
            ("renewed", Some(RemoteMcpTokens { access_token: "at-renewed".into(), ..traded.clone() }), false),
            ("newer", Some(RemoteMcpTokens { access_token: "at-reading".into(), signed_in_scopes: vec!["only.reading".into()], ..traded.clone() }), true),
        ] {
            let keeping = Keeping::new(&format!("cleanup-{name}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
            if let Some(tokens) = put {
                at(&keeping.hub.way, Seam::Kept, Meanwhile::Keep(keeping.key.clone(), Box::new(tokens)));
            }
            keeping.at(Seam::Kept, json!({ "capability_tier": "read_only" }));
            assert_eq!(keeping.keep().await, Err(Rejected::invalid(LOWERED_MEANWHILE)), "{name}");
            let row = keeping.row().await;
            assert_eq!(row.capability_tier, CapabilityTier::ReadOnly, "{name}");
            if stands {
                assert_eq!((keeping.access().as_deref(), row.auth_state), (Some("at-reading"), ProfileAuthState::Ok), "{name}");
            } else {
                assert_eq!((keeping.access(), row.auth_state, row.auth_reason.as_deref()), (None, ProfileAuthState::Expired, Some(NARROWED_REASON)), "{name}");
            }
        }
    }

    /// Lowered, removed or called off as its turn came: the sign-in is never
    /// kept, not even for a moment, nor over one kept since at the lower
    /// level.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sign_in_called_off_before_its_turn_is_never_written() {
        use CapabilityTier::{ReadOnly, Standard};
        for (name, other) in [("alone", false), ("newer", true)] {
            let keeping = Keeping::new(&format!("unwritten-{name}"), Standard, Standard, &[]).await;
            if other {
                at(&keeping.hub.way, Seam::Turn, Meanwhile::Keep(keeping.key.clone(), Box::new(keeping.token("at-reading", &["read"]))));
            }
            keeping.at(Seam::Turn, json!({ "capability_tier": "read_only" }));
            assert_eq!(keeping.keep().await, Err(Rejected::invalid(LOWERED_MEANWHILE)), "{name}");
            let row = keeping.row().await;
            assert_eq!(row.capability_tier, ReadOnly, "{name}");
            if other {
                assert_eq!((keeping.access().as_deref(), row.auth_state), (Some("at-reading"), ProfileAuthState::Ok), "{name}");
                assert_eq!(keeping.hub.keys.secret_version(&keeping.key), Some(1), "{name}: nothing written over it");
            } else {
                assert_eq!((row.auth_state, row.auth_reason.as_deref()), (ProfileAuthState::Expired, Some(NARROWED_REASON)), "{name}");
                assert_eq!(keeping.next_version(), 1, "{name}: nothing was ever written");
            }
        }

        // Called off: the one before it stands.
        let keeping = Keeping::new("unwritten-stopped", Standard, Standard, &[]).await;
        keeping.save(&keeping.token("at-before", &["read", "write"]));
        at(&keeping.hub.way, Seam::Turn, Meanwhile::Stop("rmo_keep".into()));
        assert_eq!(keeping.keep().await, Err(Rejected::invalid("that sign-in was stopped")));
        assert_eq!((keeping.access().as_deref(), keeping.hub.keys.secret_version(&keeping.key)), (Some("at-before"), Some(1)));
        assert_eq!(keeping.row().await.auth_state, ProfileAuthState::Ok);

        // Removed.
        let keeping = Keeping::new("unwritten-removed", Standard, Standard, &[]).await;
        at(&keeping.hub.way, Seam::Turn, Meanwhile::Change(Box::new(keeping.removal())));
        assert_eq!(keeping.keep().await, Err(Rejected::invalid("that profile was removed while it signed in")));
        assert_eq!(keeping.next_version(), 1, "nothing was ever written");
    }

    /// A lowering told again once the level was raised and signed in at since
    /// is answered as it was, and touches nothing: not even let go and put
    /// back (the version kept is the same).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_lowering_told_again_after_a_raise_leaves_the_new_sign_in_alone() {
        let keeping = Keeping::new("replayed", CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
        keeping.save(&keeping.token("at-first", &["read", "write"]));
        assert!(!keeping.change("lower", json!({ "capability_tier": "read_only" }), None).await.unwrap().replayed);
        assert_eq!(keeping.access(), None);
        keeping.change("raise", json!({ "capability_tier": "standard" }), None).await.unwrap();
        assert_eq!(keeping.keep().await, Ok(2));
        let (kept, version, row) = (keeping.access(), keeping.hub.keys.secret_version(&keeping.key), keeping.row().await);
        assert!(kept.is_some());

        let again = keeping.change("lower", json!({ "capability_tier": "read_only" }), None).await.unwrap();
        assert!(again.replayed && matches!(again.output, Output::Done), "{again:?}");
        assert_eq!((keeping.access(), keeping.hub.keys.secret_version(&keeping.key)), (kept, version));
        let now = keeping.row().await;
        assert_eq!((now.rev, now.capability_tier, now.auth_state), (row.rev, CapabilityTier::Standard, ProfileAuthState::Ok), "said to be signed in still");
    }

    /// Its profile removed as a refused lowering keeps the sign-in again:
    /// none is left under a profile that is gone.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sign_in_put_back_as_its_profile_is_removed_is_let_go() {
        for removed in [true, false] {
            let keeping = Keeping::new(&format!("put-back-{removed}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
            keeping.save(&keeping.token("at-broad", &["read", "write"]));
            // Refused for its revision: the level is as it was.
            let rev = keeping.row().await.rev;
            keeping.at(Seam::Narrow, json!({ "name": "Operations" }));
            if removed {
                at(&keeping.hub.way, Seam::PutBack, Meanwhile::Change(Box::new(keeping.removal())));
            }
            assert!(matches!(keeping.change("lower", json!({ "capability_tier": "read_only" }), Some(rev)).await, Err(Rejected::Expect { .. })));
            assert_eq!(keeping.access().as_deref(), (!removed).then_some("at-broad"), "removed: {removed}");
            assert_eq!(keeping.next_version(), 3, "it was put back, then looked at");
        }
    }

    /// What is let go for good (revoked at its vendor, its kept data with it)
    /// is so only where the profile is known to be lowered or gone.
    #[test]
    fn a_profile_that_does_not_read_is_not_taken_as_lowered() {
        use CapabilityTier::{Admin, ReadOnly, Standard};
        let unread = Err(Rejected::Failed { error: "the record is busy".into() });
        for (now, stands) in [
            (Ok(Some(Standard)), Stands::AsBefore),
            (Ok(Some(Admin)), Stands::AsBefore),
            (Ok(Some(ReadOnly)), Stands::Below),
            (Ok(None), Stands::Below),
            (unread, Stands::Unread),
        ] {
            assert_eq!(how_it_stands(Some(Standard), &now), stands, "{now:?}");
        }
    }
}
