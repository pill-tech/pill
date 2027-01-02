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
//!   A client the member made is sent only the one address the sheet showed
//!   them to register, and a vendor takes it by its own rules: the route the
//!   screen is connected by, in [`connected_redirect`]'s order.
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
//! held to the server ([`crate::remote_mcp::verify_audience`]), a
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
use pill_proto::oauth_page::{Returned, PAGE_STYLE_SHA256, SCRUB_URL_SCRIPT, SCRUB_URL_SCRIPT_SHA256};
use pill_proto::integrations_exec::{REMOTE_MCP_OAUTH_CANCEL_COMMAND, REMOTE_MCP_OAUTH_FINISH_COMMAND, REMOTE_MCP_OAUTH_POLL_COMMAND, REMOTE_MCP_OAUTH_START_COMMAND};
use pill_proto::{Actor, Applied, CapabilityTier, Command, IntegrationConnectionRow, IntegrationProfileRow, MemberId, Output, ProfileAuthState, Rejected, ThreadId};
use pill_record::SqliteStore;
use serde_json::{json, Value};

use crate::integrations::{Entry, RemoteMcpAuth};
use crate::mcp_held::Held;
use crate::remote_mcp::{
    client_info, discover, discover_message, discovered_stateless, exchange_code, failure, mcp_delete, mcp_post_held, percent_decode, plan_client, register_client, same_resource, scopes_to_request, scrub_text, start_authorization_with_params, verify_audience, AuthorizationStart, ClientPlan, GrantedScope, HyperTransport, KeptGrant, McpAuth, McpEra, McpMessage,
    RegisterError, RemoteMcpTokenStore, RemoteMcpTokens, SharedTransport, SignInHosts, TokenClient, Tokens, Transport, VersionsNamed, CLIENT_NAME, PROBE_PROTOCOL_VERSION,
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
/// The most pages of tools the sign-in's check reads. One that calls a
/// tool to prove a key reads as many as a call of it does
/// ([`crate::mcp_proxy::HYDRATE_PAGES_MOST`]), since it calls none off a
/// list with a page left unread.
const PROBE_PAGES_MOST: usize = 8;
/// What the sign-in's check reads of one answer at most: as much as a
/// proxied call's, so a server whose tools can be called can be signed in to
/// (a long list of them runs past [`crate::remote_mcp::RESPONSE_MOST`]).
const PROBE_MOST: usize = pill_proto::MCP_PROXY_REPLY_MOST;
/// What it reads of an answer that opens its session (`initialize`,
/// `server/discover`): as much as of any of a sign-in's own.
const PROBE_OPEN_MOST: usize = crate::remote_mcp::RESPONSE_MOST;
/// What it reads of an answer to a notification, which has none.
const PROBE_NOTICE_MOST: usize = 16 * 1024;
/// The most memory one answer's JSON takes, beside a list's tools
/// ([`crate::mcp_held`]).
const PROBE_HELD_MOST: usize = 4 * 1024 * 1024;
/// The most memory the tools of a whole list take as read. How much text
/// that is goes by its shape: [`PROBE_MOST`] of wordy tools, about 600 KiB
/// of nothing but `{"type":"string"}`, or about 250 KiB of nothing but
/// `{"":0}`. [`PROBE_MOST`] of those last would take over a gigabyte.
const PROBE_TOOLS_HELD_MOST: usize = 32 * 1024 * 1024;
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
    /// The thread that started it for the owner (TP-4: the
    /// `integration_remote_mcp_oauth_*` setup tools), which alone polls or
    /// calls it off; none for one the member's own screen started.
    thread: Option<ThreadId>,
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
    /// The version of the sign-in kept for the profile as this one started
    /// (none kept: none): a thread's never takes the place of one kept since
    /// ([`would_replace`]).
    stood: Option<u64>,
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
    /// Where the sign-in is revoked once let go
    /// ([`crate::remote_mcp::SignInHosts::revocation_endpoint`]).
    revocation_endpoint: Option<String>,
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
            .field("thread", &self.thread)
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
    /// How many sign-ins each thread is starting now, each counted from
    /// before its vendor is asked for anything to its flow kept
    /// ([`ThreadSlot`]). Taken before `flows` and `cli`'s, never after.
    starting: Mutex<HashMap<ThreadId, usize>>,
    /// One lock per sign-in key ([`RemoteMcpOauthRegistry::level_turn`]).
    levels: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// The sign-ins lowerings have out of the key store for now, by key
    /// ([`Aside`]): none for one that did not read. In memory alone.
    aside: Mutex<HashMap<String, Option<RemoteMcpTokens>>>,
    /// What is being revoked, and was lately
    /// ([`crate::integrations::oauth_broker::revoke`]).
    pub(crate) revocations: crate::integrations::oauth_broker::Revocations,
    /// What happens at a [`tests::Seam`], one a pass, in order (tests).
    #[cfg(test)]
    meanwhile: Mutex<Vec<(tests::Seam, tests::Meanwhile)>>,
}

impl std::fmt::Debug for RemoteMcpOauthRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteMcpOauthRegistry").field("flows", &self.lock().len()).finish()
    }
}

/// One of a thread's [`MAX_THREAD_FLOWS`] sign-ins, held for one it is
/// starting ([`RemoteMcpOauthRegistry::reserve`]) from before its vendor is
/// asked for anything, so several started at once never leave a client
/// registered for a sign-in then refused. Turned into the flow it started
/// ([`Self::keep`]), or let go with the start.
pub(crate) struct ThreadSlot<'a> {
    flows: &'a RemoteMcpOauthRegistry,
    thread: ThreadId,
    held: bool,
}

impl ThreadSlot<'_> {
    pub(crate) fn thread(&self) -> &ThreadId {
        &self.thread
    }

    /// Turned into the flow `add` keeps: never counted twice, nor not at all.
    pub(crate) fn keep(mut self, add: impl FnOnce() -> Result<(), Rejected>) -> Result<(), Rejected> {
        let flows = self.flows;
        let mut starting = flows.starting();
        let added = add();
        Self::let_go(&mut starting, &self.thread);
        self.held = false;
        added
    }

    fn let_go(starting: &mut HashMap<ThreadId, usize>, thread: &ThreadId) {
        if let Some(count) = starting.get_mut(thread) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                starting.remove(thread);
            }
        }
    }
}

impl Drop for ThreadSlot<'_> {
    fn drop(&mut self) {
        if self.held {
            Self::let_go(&mut self.flows.starting(), &self.thread);
        }
    }
}

impl RemoteMcpOauthRegistry {
    fn starting(&self) -> std::sync::MutexGuard<'_, HashMap<ThreadId, usize>> {
        self.starting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Room for one more sign-in `thread` starts, of either kind: refused
    /// where it has [`MAX_THREAD_FLOWS`] already, hosted servers', programs'
    /// own and those it is starting now counted together.
    pub(crate) fn reserve(&self, thread: &ThreadId) -> Result<ThreadSlot<'_>, Rejected> {
        let mut starting = self.starting();
        let under_way = starting.get(thread).copied().unwrap_or_default();
        if self.kept_for(thread) + self.cli.kept_for(thread) + under_way >= MAX_THREAD_FLOWS {
            return Err(thread_full());
        }
        starting.insert(thread.clone(), under_way + 1);
        Ok(ThreadSlot { flows: self, thread: thread.clone(), held: true })
    }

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

    /// Keeps a new flow: refused when [`MAX_FLOWS`] still wait. A thread's
    /// is kept through the slot it reserved ([`ThreadSlot::keep`]).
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
    /// `turn` is held too, or a hosted server's renewal's
    /// ([`crate::mcp_proxy`]), that one is taken first.
    pub(crate) fn level_turn(&self, key: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut levels = self.levels.lock().unwrap_or_else(PoisonError::into_inner);
        if levels.len() > 1024 {
            levels.retain(|_, lock| Arc::strong_count(lock) > 1);
        }
        levels.entry(key.to_owned()).or_default().clone()
    }

    /// The sign-ins lowerings have out of the key store for now ([`Aside`]).
    /// Taken after any turn and before the key store alone, and held for the
    /// key store alone, never over a wait: with it held, a sign-in is in one
    /// of the two.
    pub(crate) fn aside(&self) -> std::sync::MutexGuard<'_, HashMap<String, Option<RemoteMcpTokens>>> {
        self.aside.lock().unwrap_or_else(PoisonError::into_inner)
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

    /// Whether the flow `id` is kept and was started by `thread`.
    fn started_by(&self, id: &str, thread: &ThreadId) -> bool {
        self.lock().get(id).is_some_and(|flow| flow.thread.as_ref() == Some(thread))
    }

    /// How many hosted servers' sign-ins `thread` started are kept.
    fn kept_for(&self, thread: &ThreadId) -> usize {
        let mut flows = self.lock();
        let dead = Self::sweep_at(&mut flows, Instant::now());
        self.bury(dead);
        flows.values().filter(|flow| flow.thread.as_ref() == Some(thread)).count()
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

/// The origin of the app's own static page, the only one a sign-in through
/// the member's own client goes back to ([`connected_redirect`]).
pub const APP_ORIGIN: &str = "https://app.pill.link";

/// Where the browser of a sign-in through a client the member made comes back,
/// and how: the one address the sheet shows them to register there. In order,
///
/// 1. the hub's own callback on `origin`, the hub's address the screen is
///    connected straight to, where a vendor takes it
///    ([`crate::integrations::oauth_pkce::public_callback`]: this machine, a
///    public name, a tailnet's `*.ts.net`; never a private one such as
///    `https://hub.tail`);
/// 2. the app's own static page on `bounce`, given where that screen can have
///    its return: [`APP_ORIGIN`] alone, never another host's, which would be
///    sent the code;
/// 3. the loopback address pasted back, or caught on the member's machine:
///    `fallback` (the manifest's `fallback_redirect_uri`), else
///    [`paste_redirect`].
///
/// `fallback`'s host is also the name the vendor takes this machine by (Xero:
/// `localhost`, never `127.0.0.1`): the hub's callback on this machine is sent
/// under it. An origin neither can sit on is passed over, never a refusal.
pub(crate) fn connected_redirect(origin: Option<&str>, bounce: Option<&str>, fallback: Option<&str>) -> (CallbackMode, String) {
    if let Some(redirect) = origin.and_then(|origin| callback_redirect(origin).ok()).filter(|redirect| crate::integrations::oauth_pkce::public_callback(redirect)) {
        if let Some(redirect) = named_as(redirect, fallback) {
            return (CallbackMode::Hub, redirect);
        }
    }
    if let Some(redirect) = bounce.filter(|bounce| *bounce == APP_ORIGIN).and_then(|bounce| bounce_redirect(bounce).ok()) {
        return (CallbackMode::Bounce, redirect);
    }
    (CallbackMode::Paste, fallback.map_or_else(paste_redirect, str::to_owned))
}

/// Whether the app that starts a sign-in shows the member the address their
/// own client is sent, by how its screen is connected
/// ([`connected_redirect`]): it says so (`connected_redirect: true`), as it
/// does in `integration.catalog`'s `draws`
/// ([`crate::integrations::CATALOG_DRAWS_CONNECTED_REDIRECT`]). One from
/// before says nothing, and is sent what it shows: the address its manifest
/// pins for it ([`crate::integrations::before_connected_redirect`]).
pub(crate) fn shows_connected_redirect(args: &Value) -> bool {
    args.get("connected_redirect").and_then(Value::as_bool) == Some(true)
}

/// Whether a hosted sign-in's address is its manifest's alone, whatever route
/// the screen is connected by: one it pins, or, for an app from before
/// ([`shows_connected_redirect`]), the `fallback_redirect_uri` it is served as
/// pinned.
fn address_pinned(spec: Option<&pill_plugin::integration::RemoteMcpOauthSpec>, shows: bool) -> bool {
    spec.is_some_and(|spec| spec.redirect_uri.is_some() || (!shows && spec.fallback_redirect_uri.is_some()))
}

/// The hub's callback at `redirect` with this machine named as `fallback`
/// names it; none for one that names it in a way of its own (`[::1]`). As it
/// is where it is on another host, or there is no `fallback`.
fn named_as(redirect: String, fallback: Option<&str>) -> Option<String> {
    let (Some(ours), Some(name)) = (redirect.strip_prefix("http://"), fallback.and_then(|uri| uri.strip_prefix("http://")).and_then(|rest| rest.split([':', '/']).next())) else { return Some(redirect) };
    ["127.0.0.1", "localhost"].iter().find_map(|host| ours.strip_prefix(host)).filter(|rest| rest.starts_with([':', '/'])).map(|rest| format!("http://{name}{rest}"))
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


/// The callback page's one script: it takes the code and the `state` off the
/// page's address ([`SCRUB_URL_SCRIPT`]'s own words, before anything else),
/// wakes the sheet waiting on the same origin (every tab of it,
/// `BroadcastChannel`) and closes the page where it may. Pinned by its hash in
/// the page's CSP ([`callback_headers`]), never `'unsafe-inline'`. The sheet
/// opens the vendor's page with `noopener`, so there is no opener to tell.
const CALLBACK_SCRIPT: &str = "(function(){try{history.replaceState(null,\"\",location.pathname.replace(/^\\/+/,\"/\"))}catch(e){}try{var c=new BroadcastChannel(\"pill-remote-mcp-oauth\");c.postMessage({type:\"callback\"});c.close()}catch(e){}setTimeout(function(){try{window.close()}catch(e){}},600)})();";

/// The page the callback answers a browser's return with, as every part of
/// Pill does ([`pill_proto::oauth_page`]): no code, no state and nothing it
/// was sent, said back.
pub fn callback_page(returned: Returned) -> String {
    returned.page(Some(CALLBACK_SCRIPT))
}

/// The callback page's CSP: nothing but its own style and its one script,
/// each pinned by `sha256-`; never framed, no base, no form.
pub fn callback_csp() -> &'static str {
    callback_csp_for(200)
}

/// The CSP of the callback's answer with `status`: a `200` may run
/// [`CALLBACK_SCRIPT`] alone, any other [`SCRUB_URL_SCRIPT`] alone.
pub fn callback_csp_for(status: u16) -> &'static str {
    static CAUGHT: OnceLock<String> = OnceLock::new();
    static REFUSED: OnceLock<String> = OnceLock::new();
    let policy = |script: &str| format!("default-src 'none'; script-src 'sha256-{script}'; style-src 'sha256-{PAGE_STYLE_SHA256}'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'");
    if status == 200 {
        CAUGHT.get_or_init(|| {
            use base64::Engine as _;
            use sha2::Digest as _;
            policy(&base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(CALLBACK_SCRIPT.as_bytes())))
        })
    } else {
        REFUSED.get_or_init(|| policy(SCRUB_URL_SCRIPT_SHA256))
    }
}

/// The callback page's own headers: never cached, never sent on as a
/// referrer (its address carries the code), its script pinned.
pub fn callback_headers() -> [(&'static str, &'static str); 4] {
    callback_headers_for(200)
}

/// [`callback_headers`], for the callback's answer with `status`
/// ([`callback_csp_for`]).
pub fn callback_headers_for(status: u16) -> [(&'static str, &'static str); 4] {
    [("cache-control", "no-store"), ("referrer-policy", "no-referrer"), ("content-security-policy", callback_csp_for(status)), ("x-content-type-options", "nosniff")]
}

/// What the callback answers a request for `path_and_query` (its path
/// [`CALLBACK_PATH`]) with: `200` and [`callback_page`] where its `state`
/// is a flow's waiting for its return (kept beside it, once), else a `400`
/// whose page says the sign-in failed and nothing of why. That one is a page
/// too: a browser titles an answer that has no title by its address, the code
/// in it. It wakes no sheet and closes no tab.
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
        (400, Returned::Failed.page(Some(SCRUB_URL_SCRIPT)))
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
        REMOTE_MCP_OAUTH_START_COMMAND if signs_in_cli(way, None, args)? => oauth_pkce::start(way, member, None, args).await?,
        REMOTE_MCP_OAUTH_START_COMMAND => start(way, member, None, args).await?,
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

/// The integrations a sign-in may be started for, or a setup step run on:
/// the owner's own, a plugin still in test too; for a thread, what agents see
/// ([`crate::custom_plugins::CustomPlugins::for_agents`]), so one in test is
/// neither reached nor told from one that is not there.
pub(crate) fn known_to(way: &WayIn, thread: Option<&ThreadId>) -> crate::custom_plugins::Known {
    match thread {
        Some(_) => way.custom_plugins.for_agents(),
        None => way.custom_plugins.for_owner(),
    }
}

/// Whether a start names a local program's integration with a way the hub
/// signs in itself ([`crate::integrations::oauth_pkce::signs_in`]).
fn signs_in_cli(way: &WayIn, thread: Option<&ThreadId>, args: &Value) -> Result<bool, Rejected> {
    let Some(integration) = crate::integrations::opt_text(args, "integration_id")? else { return Ok(false) };
    let catalog = known_to(way, thread);
    let Some(entry) = catalog.get(&integration.to_lowercase()) else { return Ok(false) };
    Ok(entry.manifest.runtime.mode != RuntimeMode::RemoteMcp && entry.manifest.auth.ways().iter().any(|way| way.hub_pkce()))
}

/// What a thread's `integration_remote_mcp_oauth_start` passes on: never
/// a secret's value (`secrets`: a client secret is the owner's to enter,
/// in Settings, or the one the kept sign-in holds), never a level (`tier`:
/// a thread's sign-in is at the profile's own level, else the lowest the
/// integration offers; raising it is `integration_profile_update`, asked of
/// the member), nor anything else (a port or a page of its caller's own to
/// come back to). A named profile's own `fields` win over any given
/// ([`for_thread`]).
const THREAD_START_KEYS: [&str; 5] = ["integration_id", "profile_id", "provider", "fields", "callback_origin"];

/// The most sign-ins one thread has at once, hosted servers' and programs'
/// own together, those it is starting and ended ones still told of too: one
/// that starts them in a loop never fills [`MAX_FLOWS`] for the member.
pub const MAX_THREAD_FLOWS: usize = 4;

/// Why a thread's start names no `callback_origin`: its sign-in comes back
/// to the hub, never to an address the owner pastes.
pub const THREAD_CALLBACK_NEEDED: &str = "name the `callback_origin` (the address the owner opens Pill on, e.g. `https://hub.example.com`): a thread's sign-in comes back to the hub";

/// Why a thread's `callback_origin` is refused: the vendor would send the
/// owner's code to whatever it named ([`own_origin`]).
pub const THREAD_ORIGIN_REFUSED: &str = "`callback_origin` is no address of this hub's: name the one the owner opens Pill on (its tailnet address, the one set in Settings, or this machine's own)";

/// Why a thread is refused a sign-in whose return the owner must paste
/// (the vendor pinned the address, or would not take the hub's): the owner
/// signs it in from Settings.
pub const THREAD_PASTE_REFUSED: &str = "this sign-in comes back to an address the owner pastes into Settings: the owner signs it in from Settings";

/// Why a thread is refused finishing a sign-in: the address it comes back
/// to carries the vendor's code, the owner's own to paste, from Settings.
pub const THREAD_FINISH_REFUSED: &str = "finishing a hosted MCP server's sign-in carries its code: the owner's own, from Settings";

/// What a thread's sign-in is told where the profile's level is no longer
/// the one it started at: it changes none.
pub(crate) const LEVEL_CHANGED: &str = "the profile's level was changed while it signed in: sign in again";

/// Why a thread is refused signing in a profile whose sign-in stands
/// ([`stands`]), or one signed in since its own started: another account
/// would silently take the place of the one the owner's work runs on.
pub const THREAD_SIGNED_IN_REFUSED: &str = "this profile is signed in already, and a thread never replaces a sign-in that works: to use another account, the owner signs it out or in again from Settings";

/// Whether a profile's sign-in stands, so that a thread's never takes its
/// place: found good, or kept (`kept`: its version) and never found to have
/// ended ([`ProfileAuthState::Expired`]): one whose server did not answer, or
/// not checked since it was made, may well be good. `state` is none for a
/// sign-in of no profile.
fn stands(state: Option<ProfileAuthState>, kept: Option<u64>) -> bool {
    state == Some(ProfileAuthState::Ok) || (kept.is_some() && state != Some(ProfileAuthState::Expired))
}

/// Refuses a thread's start on a profile whose sign-in `key` stands
/// ([`stands`]); the version of the one kept there that does not, for
/// [`would_replace`] once it is finished. Refused too where the key store
/// cannot tell whether one is kept: never taken as none.
pub(crate) fn may_sign_in(way: &WayIn, state: Option<ProfileAuthState>, key: &str) -> Result<Option<u64>, Rejected> {
    let kept = way.keys.try_secret_version(key).map_err(|error| Rejected::Failed { error })?;
    if stands(state, kept) {
        return Err(Rejected::not_allowed(THREAD_SIGNED_IN_REFUSED));
    }
    Ok(kept)
}

/// Whether a thread's sign-in being finished would take the place of one
/// that stands now, or of one kept since it started (`stood`,
/// [`may_sign_in`]'s): the member signed the profile in meanwhile. So it is
/// where the profile, or what is kept, cannot be read. One whose profile is
/// gone is told so where it is kept.
pub(crate) async fn would_replace(way: &WayIn, profile: Option<&str>, key: &str, stood: Option<u64>) -> bool {
    let state = match profile {
        None => None,
        Some(profile) => {
            let wanted = profile.to_owned();
            match way.record.read(move |store| store.find::<IntegrationProfileRow>(&wanted)).await {
                Ok(Some(row)) => Some(row.auth_state),
                Ok(None) => return false,
                Err(_) => return true,
            }
        }
    };
    let Ok(kept) = way.keys.try_secret_version(key) else { return true };
    stands(state, kept) || (kept.is_some() && kept != stood)
}

/// What a named profile that is not there, or one the caller does not
/// see, is told: one answer for both, so neither is told apart.
fn no_profile(integration: &str, named: &str) -> Rejected {
    Rejected::invalid(format!("{integration} has no profile `{named}`"))
}

/// What a thread with [`MAX_THREAD_FLOWS`] sign-ins is told.
pub(crate) fn thread_full() -> Rejected {
    Rejected::invalid(format!("this thread has {MAX_THREAD_FLOWS} sign-ins waiting already: finish or call one off (`integration_remote_mcp_oauth_cancel`), then retry"))
}

/// Whether `origin` is one screens open this hub on, as the hub or the owner
/// said ([`pill_proto::places::HubConnection`]): its tailnet address, the
/// owner's own, or the loopback one (by any of its names, on the hub's port).
/// Never the relay's, whose pages are not the hub's callback.
fn is_own_origin(connection: &pill_proto::places::HubConnection, origin: &str) -> bool {
    use pill_proto::places::Via;
    let Ok(wanted) = callback_redirect(origin) else { return false };
    let is = |base: &str| callback_redirect(base).is_ok_and(|own| own == wanted);
    if [Via::Tailscale, Via::Custom, Via::Local].into_iter().filter_map(|via| connection.base(via)).any(|base| is(&base)) {
        return true;
    }
    let port = connection.base(Via::Local).and_then(|local| pill_proto::wire::oauth_loopback_of(&format!("{local}/")).map(|(_, port, _)| port));
    port.is_some_and(|port| ["127.0.0.1", "localhost", "[::1]"].iter().any(|host| is(&format!("http://{host}:{port}"))))
}

/// A thread's `callback_origin` held to the hub's own addresses
/// ([`is_own_origin`]).
async fn own_origin(way: &WayIn, origin: &str) -> Result<(), Rejected> {
    let connection = way
        .record
        .read(|store| Ok(store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.map(|ws| ws.connection)))
        .await
        .map_err(|err| Rejected::Failed { error: err.to_string() })?;
    if connection.is_some_and(|connection| is_own_origin(&connection, origin)) {
        Ok(())
    } else {
        Err(Rejected::invalid(THREAD_ORIGIN_REFUSED))
    }
}

/// One of the sign-in's setup tools a thread calls for the owner (TP-4,
/// `architecture/mcp-tool-parity` §2.3:
/// `integration_remote_mcp_oauth_{start,poll,cancel}`), a hosted MCP server's
/// or a program's own the hub runs ([`crate::integrations::oauth_pkce`]), run
/// as `owner` ([`crate::integrations::setup_thread_owner`]): a start names
/// only what [`THREAD_START_KEYS`] keeps, only an integration agents see and
/// a profile the thread sees, and comes back to the hub's own address alone
/// ([`own_origin`]); a poll or a call-off only of a flow this very thread
/// started. The finish, whose return carries the vendor's code, is never a
/// thread's ([`THREAD_FINISH_REFUSED`]): the owner's browser returns to the
/// hub and a poll ends it.
pub(crate) async fn for_thread(way: &WayIn, owner: &Actor, thread: &ThreadId, name: &str, args: &Value) -> Result<Applied, Rejected> {
    use crate::integrations::oauth_pkce;
    crate::integrations::owner_only(way, owner, name).await?;
    let Actor::Member { member } = owner else { return Err(Rejected::MembersOnly { command: name.to_owned() }) };
    // A flow of this very thread's, of either kind; any other reads as none
    // it started.
    let its_flow = || {
        let id = flow_arg(args)?;
        let its = if oauth_pkce::owns(&id) { way.remote_mcp_oauth.cli.started_by(&id, thread) } else { way.remote_mcp_oauth.started_by(&id, thread) };
        if its { Ok(id) } else { Err(Rejected::invalid("that sign-in is not one this thread started")) }
    };
    let output = match name {
        REMOTE_MCP_OAUTH_START_COMMAND => {
            let mut kept: serde_json::Map<String, Value> = THREAD_START_KEYS.iter().filter_map(|key| args.get(*key).map(|value| ((*key).to_owned(), value.clone()))).collect();
            let Some(origin) = crate::integrations::opt_text(args, "callback_origin")? else {
                return Err(Rejected::invalid(THREAD_CALLBACK_NEEDED));
            };
            if let Some(named) = crate::integrations::opt_text(args, "profile_id")? {
                let integration = crate::integrations::opt_text(args, "integration_id")?.unwrap_or_default().to_lowercase();
                // No such integration (one in test alike): `start` says so.
                let label = known_to(way, Some(thread)).get(&integration).map(|entry| entry.name().to_owned());
                if let Some(label) = label {
                    let (by, wanted) = (thread.clone(), named.clone());
                    let seen = way
                        .record
                        .read(move |store| {
                            let row = store.integration_profiles_of(&integration)?.into_iter().find(|p| p.id.as_str() == wanted || p.slug == wanted);
                            Ok(match row {
                                Some(row) => crate::reads::thread_sees_integration_profile(store, &by, &row)?,
                                None => false,
                            })
                        })
                        .await
                        .map_err(|err| Rejected::Failed { error: err.to_string() })?;
                    // A profile the thread does not see reads as one that is
                    // not there, word for word.
                    if !seen {
                        return Err(no_profile(&label, &named));
                    }
                    // Its own fields (region, resource) are the ones it signs
                    // in with, never the caller's.
                    kept.remove("fields");
                }
            }
            own_origin(way, &origin).await?;
            // Before a vendor is asked for anything: a client registered for
            // a sign-in then refused would be left there.
            let slot = way.remote_mcp_oauth.reserve(thread)?;
            let kept = Value::Object(kept);
            if signs_in_cli(way, Some(thread), &kept)? {
                oauth_pkce::start(way, member, Some(slot), &kept).await?
            } else {
                start(way, member, Some(slot), &kept).await?
            }
        }
        REMOTE_MCP_OAUTH_POLL_COMMAND => {
            let id = its_flow()?;
            if oauth_pkce::owns(&id) {
                oauth_pkce::settle(way, member, &id, None).await?
            } else {
                settle(way, member, &id, None).await?
            }
        }
        REMOTE_MCP_OAUTH_CANCEL_COMMAND => {
            let id = its_flow()?;
            if oauth_pkce::owns(&id) {
                oauth_pkce::cancel(way, member, &id)
            } else {
                Output::IntegrationRemoteMcpOauthCancelled { cancelled: way.remote_mcp_oauth.cancel(&id, member), flow_id: id }
            }
        }
        REMOTE_MCP_OAUTH_FINISH_COMMAND => return Err(Rejected::not_allowed(THREAD_FINISH_REFUSED)),
        other => return Err(Rejected::invalid(format!("`{other}` is not a hosted MCP server's sign-in command"))),
    };
    Ok(Applied { revision: way.record.revision(), events: Vec::new(), output, replayed: false })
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

/// `integration.remote_mcp_oauth_start`; a thread's, by the `slot` it
/// reserved.
async fn start(way: &WayIn, member: &MemberId, slot: Option<ThreadSlot<'_>>, args: &Value) -> Result<Output, Rejected> {
    let by = slot.as_ref().map(|slot| slot.thread().clone());
    let thread = by.as_ref();
    let integration = crate::integrations::opt_text(args, "integration_id")?.ok_or_else(|| Rejected::invalid("name the `integration_id`"))?.to_lowercase();
    let entry: Entry = known_to(way, thread).get(&integration).ok_or_else(|| Rejected::invalid(format!("no integration `{integration}` in the catalog")))?.clone();
    if entry.manifest.runtime.mode != RuntimeMode::RemoteMcp {
        return Err(Rejected::invalid(format!("{} is not a hosted MCP server", entry.name())));
    }
    // A built-in held back is refused here as at `integration.connect`, before
    // its vendor is asked for anything: it could be signed in with no
    // connection otherwise. One connected before signs in all the same.
    if crate::integrations::is_withheld_built_in(&entry.id, |feature| way.offers_feature(feature)) {
        let key = entry.id.clone();
        let connected = way.record.read(move |store| Ok(store.integration_connection_of(&key)?.is_some())).await.map_err(|err| Rejected::Failed { error: err.to_string() })?;
        if !connected {
            return Err(Rejected::invalid(format!("{} is not offered yet", entry.id)));
        }
    }
    // The profile it signs in, by its id or its slug, of this integration.
    let named = crate::integrations::opt_text(args, "profile_id")?;
    let (key, wanted) = (entry.id.clone(), named.clone());
    let row: Option<IntegrationProfileRow> = way
        .record
        .read(move |store| {
            let Some(wanted) = wanted else { return Ok(None) };
            Ok(store.integration_profiles_of(&key)?.into_iter().find(|p| p.id.as_str() == wanted || p.slug == wanted))
        })
        .await
        .map_err(|err| Rejected::Failed { error: err.to_string() })?;
    if named.is_some() && row.is_none() {
        return Err(no_profile(entry.name(), &named.unwrap_or_default()));
    }
    let given_provider = crate::integrations::opt_text(args, "provider")?;
    let provider = row.as_ref().and_then(|p| p.provider.clone()).or(given_provider);
    let way_in = entry.manifest.way(provider.as_deref()).map_err(Rejected::invalid)?;
    if way_in.flow != AuthFlow::RemoteMcpOauth {
        return Err(Rejected::invalid(format!("{} does not sign in with remote_mcp_oauth", entry.name())));
    }
    // Before anything is asked of the vendor.
    let stood = match thread {
        Some(_) => may_sign_in(way, row.as_ref().map(|p| p.auth_state), &crate::remote_mcp::token_key(&entry.id, row.as_ref().map(|p| p.id.as_str())))?,
        None => None,
    };
    let offered = entry.offered_tiers();
    let tier = match (thread, &row) {
        // A thread's, of no profile whose level the member set: the least.
        (Some(_), None) => offered.iter().copied().min().unwrap_or(CapabilityTier::Standard),
        _ => sign_in_tier(args.get("tier"), row.as_ref().map(|p| p.capability_tier), &offered)?,
    };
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
    let shows = shows_connected_redirect(args);
    let pinned = address_pinned(way_in.remote_mcp_oauth, shows);
    // A thread's sign-in comes back to the hub alone: one whose return the
    // owner must paste is started from Settings.
    if pinned && thread.is_some() {
        return Err(Rejected::invalid(THREAD_PASTE_REFUSED));
    }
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
    // A client the member made takes the one address the sheet showed them:
    // by the route the screen is connected by. An app from before that shows
    // none for one with no address in its manifest, and is answered as it was.
    let own_client = shows && !pinned && client.client_id.is_some();
    let mut mode = if pinned {
        CallbackMode::Paste
    } else if own_client {
        let fallback = way_in.remote_mcp_oauth.and_then(|spec| spec.fallback_redirect_uri.as_deref());
        let bounce = crate::integrations::opt_text(args, "bounce_origin")?.filter(|_| way.offers_feature(crate::oauth_capture::FEATURE));
        let (mode, redirect) = connected_redirect(crate::integrations::opt_text(args, "callback_origin")?.as_deref(), bounce.as_deref(), fallback);
        client.redirect_uri = redirect;
        mode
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
    // sit on: for a client registered now, or one whose document lists it (the
    // member's own is settled above). A caller that listens itself needs none.
    let bounce = match crate::integrations::opt_text(args, "bounce_origin")? {
        Some(origin) if mode == CallbackMode::Paste && !pinned && !own_client && args.get("redirect_port").is_none_or(Value::is_null) && way.offers_feature(crate::oauth_capture::FEATURE) => Some(bounce_redirect(&origin).map_err(Rejected::invalid)?),
        _ => None,
    };
    let mut redirect = client.redirect_uri.clone();
    let transport = way.remote_mcp_oauth.transport(&way.trusted).map_err(|why| Rejected::Failed { error: why })?;
    // One company's own subdomain: its sign-in stays on it. Any other
    // server's stays on the hosts its manifest names.
    let tenant = entry.manifest.tenant_sign_in_hosts();
    let hosts = tenant.as_deref().map_or(SignInHosts::Network(&entry.manifest.permissions), SignInHosts::Tenant);
    let found = discover(&transport, &mcp_url, hosts).await.map_err(|why| failed(why, &hidden))?;
    if reused.as_ref().is_some_and(|kept| !same_issuer(kept, &found.server.issuer)) {
        return Err(ask_again());
    }
    let bundle_resources = crate::remote_mcp::discover_bundle(&transport, &found, &bundle_urls).await.map_err(|why| failed(why, &hidden))?;
    let scopes = scopes_to_request(&manifest_scopes, found.challenge.as_ref(), &found.protected);
    let plan = plan_client(&client, &found.server).map_err(|why| failed(why, &hidden))?;
    // Its `token_audiences`, and whether one counts on a subdomain of the
    // issuer's host, as a name, as the root of the server's own origin or for
    // any UUID: an integration Pill ships alone.
    let (audiences, subdomains, named, origin, uuids) = (client.token_audiences.clone(), client.allow_issuer_subdomain_audiences, client.allow_named_audiences, client.allow_resource_origin_audiences, client.allow_uuid_audiences);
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
            // A thread's is registered for the hub's callback alone: a client
            // made for an address to paste would be left at the vendor, its
            // sign-in refused.
            let or_pasted = (!pinned && thread.is_none()).then_some(paste.as_str());
            let chosen = dcr_client(&transport, &found.server, or_pasted, &redirect, mode, &scopes, prior).await.map_err(|why| match thread {
                Some(_) if why.refused => Rejected::invalid(THREAD_PASTE_REFUSED),
                _ => failed(why, &hidden),
            })?;
            redirect = chosen.redirect;
            mode = chosen.mode;
            registered_redirect = Some(redirect.clone());
            registered_scopes = chosen.registered_scopes;
            reused_client = chosen.reused;
            TokenClient::from_authorization_server(&found.server, chosen.client_id, chosen.client_secret, chosen.method, audiences, subdomains, named, origin, uuids)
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
            TokenClient::from_plan(&found.server, &plan, audiences, subdomains, named, origin, uuids).map_err(|why| failed(why, &hidden))?
        }
        plan => TokenClient::from_plan(&found.server, plan, audiences, subdomains, named, origin, uuids).map_err(|why| failed(why, &hidden))?,
    };
    // However the client was made: an integration Pill ships alone has any.
    let token_client = TokenClient { sibling_audiences: client.sibling_audiences.clone(), ..token_client };
    // Moved to a pasted return (a Client ID Metadata Document that does not
    // list the hub's callback, [`cimd_redirect`]): never a thread's.
    if thread.is_some() && mode != CallbackMode::Hub {
        return Err(Rejected::invalid(THREAD_PASTE_REFUSED));
    }
    let started = start_authorization_with_params(&found.server, &token_client.client_id, &redirect, &scopes, &found.resource, &client.extra_params).map_err(|why| failed(why, &hidden))?;
    let flow_id = random_id()?;
    let authorize_url = started.url.clone();
    let revocation_endpoint = hosts.revocation_endpoint(&found.server, &mcp_url);
    let flow = Flow {
        member: member.clone(),
        thread: thread.cloned(),
        integration_id: entry.id.clone(),
        profile_id: row.as_ref().map(|p| p.id.as_str().to_owned()),
        profile_slug: row.as_ref().map(|p| p.slug.clone()),
        provider,
        fields,
        tier,
        started_tier: row.as_ref().map(|p| p.capability_tier),
        stood,
        mode,
        mcp_url,
        headers,
        bundle_urls,
        bundle_resources,
        start: started,
        token_client,
        revocation_endpoint,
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
    match slot {
        Some(slot) => slot.keep(|| way.remote_mcp_oauth.add(&flow_id, flow))?,
        None => way.remote_mcp_oauth.add(&flow_id, flow)?,
    }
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

/// Why no client was registered ([`dcr_client`]).
#[derive(Debug)]
struct NotRegistered {
    why: String,
    /// The server refused every address tried; else one try failed another
    /// way (a server down, slow or answering nonsense).
    refused: bool,
}

impl std::ops::Deref for NotRegistered {
    type Target = str;

    fn deref(&self) -> &str {
        &self.why
    }
}

impl AsRef<str> for NotRegistered {
    fn as_ref(&self) -> &str {
        &self.why
    }
}

impl std::fmt::Display for NotRegistered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.why)
    }
}

/// A dynamically registered client for a sign-in sending the browser to
/// `redirect` (`mode`): one registered before for that very redirect
/// (`prior`, [`reusable_registration`]), else a new registration.
///
/// An address the manifest pins, or a thread's sign-in names (no `paste`), is
/// the only one tried. Any other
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
async fn dcr_client<T: Transport>(transport: &T, server: &crate::remote_mcp::AuthorizationServer, paste: Option<&str>, redirect: &str, mode: CallbackMode, scopes: &[String], prior: impl Fn(&str) -> Option<RemoteMcpTokens>) -> Result<DcrClient, NotRegistered> {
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
    let mut refused = true;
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
                refused = false;
                break;
            }
        }
    }
    Err(NotRegistered { why: refusals.join("; registering for a pasted-back address failed too: "), refused })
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
/// secret was sent to ([`crate::remote_mcp::same_issuer`]).
fn same_issuer(kept: &RemoteMcpTokens, issuer: &str) -> bool {
    crate::remote_mcp::same_issuer(&kept.issuer, issuer)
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
    seen_through(way, id, flow, traded_and_kept(way, id, flow, returned)).await
}

/// `finish`, the flow `id`'s, with what a level lowered meanwhile lets go of
/// its profile's ([`narrow`]) left to it: revoked at its server only once this
/// has ended, however it did. By then the sign-in the profile keeps says
/// whether revoking the one before could end it
/// ([`crate::integrations::oauth_broker::kept_to`]). While another sign-in of
/// that profile is still being finished, it is left to that one.
///
/// In a turn of the profile's level, so what is kept is never read between a
/// refused lowering's letting it go and keeping it again, and a lowering under
/// way has left what it let go.
async fn seen_through<T>(way: &WayIn, id: &str, flow: &Flow, finish: impl std::future::Future<Output = T>) -> T {
    let Some(profile) = flow.profile_id.as_deref() else { return finish.await };
    let flows = &way.remote_mcp_oauth.cli;
    let finishing = flows.finishing(id, profile);
    let ended = finish.await;
    // The turn is over before any server is asked: what else is kept is read
    // in it, and the revoking is a task of its own.
    let level_turn = way.remote_mcp_oauth.level_turn(&crate::remote_mcp::token_key(&flow.integration_id, Some(profile)));
    let _level = level_turn.lock().await;
    // Read first: what was left is revoked with no wait between. Its own
    // profile may be removed by now, or another's sign-in be there still.
    let past = removed_profiles_past(way).await;
    let gone = flows.leave_to_finish(profile, finishing.end());
    crate::integrations::oauth_broker::spawn_revokes_past(way, gone, past);
    ended
}

/// [`finish_within`]'s steps.
async fn traded_and_kept(way: &WayIn, id: &str, flow: &Flow, returned: &str) -> Outcome {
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
    way.keys.not_moving()?;
    let tokens: Tokens = exchange_code(&transport, &flow.token_client, &code, &flow.start.verifier, &flow.start.redirect_uri, &flow.start.resource).await.map_err(|why| failed(why, &hidden))?;
    hidden.extend([Some(tokens.access_token.clone()), tokens.refresh_token.clone()].into_iter().flatten());
    verify_audience(&tokens.access_token, &flow.start.resource, &flow.token_client).map_err(|why| failed(why, &hidden))?;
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
        revocation_endpoint: flow.revocation_endpoint.clone(),
        client_id: flow.token_client.client_id.clone(),
        client_secret: flow.token_client.client_secret.clone().filter(|_| flow.token_client.method != TokenEndpointAuthMethod::None),
        auth_method: flow.token_client.method,
        resource: flow.start.resource.clone(),
        token_audiences: flow.token_client.token_audiences.clone(),
        allow_issuer_subdomain_audiences: flow.token_client.allow_issuer_subdomain_audiences,
        allow_named_audiences: flow.token_client.allow_named_audiences,
        allow_resource_origin_audiences: flow.token_client.allow_resource_origin_audiences,
        allow_uuid_audiences: flow.token_client.allow_uuid_audiences,
        sibling_audiences: flow.token_client.sibling_audiences.clone(),
        registered_redirect: flow.registered_redirect.clone(),
        registered_scopes: flow.registered_scopes.clone(),
        bundle_resources: flow.bundle_resources.clone(),
        confidential: None,
    };
    // The server called with the new sign-in before anything is kept: one
    // it will not take is never kept, and one kept before is left as it is.
    let mut tool_count = probe_new_sign_in(&probe_transport, &flow.mcp_url, &flow.headers, &kept.access_token).await.map_err(|why| failed(format!("{} did not take the new sign-in: {why}", flow.integration_id), &hidden))?;
    // A bundle's other servers counted where they answer, a few at once,
    // each within its own bound and all within one: one the account has not
    // turned on (an API not enabled), or one that stalls, leaves the rest
    // usable and never holds the sign-in past FINISH_WITHIN.
    tool_count = tool_count.saturating_add(probe_bundle(&probe_transport, &flow.bundle_urls, &flow.headers, &kept.access_token, BUNDLE_PROBE_WITHIN).await);
    Ok(Traded { kept, tool_count, hidden })
}

/// A finish's own tail, after its calls out: the profile's level, the
/// sign-in kept and the profile marked signed in, each checked again against
/// a cancel, a removal or a lowering meanwhile. The tools the server listed.
async fn keep(way: &WayIn, id: &str, flow: &Flow, traded: Traded) -> Result<u64, Rejected> {
    let Traded { kept, tool_count, hidden } = traded;
    let now = way.clock.now();
    let key = crate::remote_mcp::token_key(&flow.integration_id, flow.profile_id.as_deref());
    // Signed in by the member while a thread's waited: nothing of theirs is
    // touched, the level before it included.
    if flow.thread.is_some() && would_replace(way, flow.profile_id.as_deref(), &key, flow.stood).await {
        return Err(Rejected::not_allowed(THREAD_SIGNED_IN_REFUSED));
    }
    // The profile's level first: a lower one wipes what was kept for it
    // ([`narrowing`]), so the sign-in is kept only after.
    let row = brought_to_level(way, id, flow, &hidden).await?;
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
    // Again in this turn, which the member's own sign-in is kept in too.
    if flow.thread.is_some() && would_replace(way, flow.profile_id.as_deref(), &key, flow.stood).await {
        return Err(Rejected::not_allowed(THREAD_SIGNED_IN_REFUSED));
    }
    // Until it is known to be wanted still, or let go again.
    let writing = way.vault_writing().await?;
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
        let gone = let_go_kept(way, &store, &key, &kept, version);
        if gone {
            sessions_ended(way, &key);
        }
        let reason = match after {
            After::Removed => None,
            After::Moved => Some(MOVED_REASON),
            After::Lowered => Some(NARROWED_REASON),
            After::Raised => Some(RAISED_REASON),
            After::Kept => Some("Signed out"),
        };
        // Never where another sign-in stands in its place: that one is good.
        if let (Some(row), Some(reason), true) = (&row, reason, gone) {
            mark_signed_out(way, &row.id, reason).await;
        }
        return Err(Rejected::invalid(after.said()));
    }
    drop(writing);
    if let Some(row) = &row {
        let checked = Command::HubIntegrationProfileChecked(pill_proto::IntegrationProfileChecked::found(row.id.clone(), ProfileAuthState::Ok, None));
        match way.record.hub(way.command_id("remote-mcp-signed-in", row.id.as_str()), checked).await {
            Ok(_) => wipe_machine(way, &row.id).await,
            Err(err) => eprintln!("pill-hub: profile {}'s sign-in could not be marked: {err}", row.id),
        }
        // Moved between the look above and the mark: the move's own sign-out
        // ([`signed_out_by_move`]) waits for this turn, and would find nothing
        // kept, so it is said here. One that lands after this look finds this
        // sign-in, and says so.
        let wanted = row.id.clone();
        let now_row = way.record.read(move |store| store.find::<IntegrationProfileRow>(wanted.as_str())).await.ok().flatten();
        if now_row.is_some_and(|now_row| !still_names(way, &now_row, flow)) {
            if let_go_kept(way, &store, &key, &kept, version) {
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
/// is logged: the profile is told all the same). One that does not read stands
/// for nobody, and may be this very one renewed: let go too, as
/// [`take_kept`] does.
fn let_go_kept(way: &WayIn, store: &RemoteMcpTokenStore, key: &str, kept: &RemoteMcpTokens, mut version: u64) -> bool {
    loop {
        match store.remove_if(key, version) {
            Ok(true) => return true,
            Ok(false) => {}
            Err(err) => {
                eprintln!("pill-hub: a hosted MCP server's sign-in ({key}) could not be let go: {err}");
                return true;
            }
        }
        // Before it is read: one that does not is let go only as the version
        // that did not, never one put in its place in between.
        let Some(seen) = way.keys.secret_version(key) else { return !store.holds(key) };
        match store.load(key) {
            // A renewal keeps all of these ([`RemoteMcpTokens::renewed`]).
            Some((now, newer)) if (&now.client_id, &now.issuer, &now.resource, &now.signed_in_scopes) == (&kept.client_id, &kept.issuer, &kept.resource, &kept.signed_in_scopes) => version = newer,
            Some(_) => return false,
            None => version = seen,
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
        // A thread's changes no level the member set while it waited, either
        // way: one raised is not brought back down to where it started.
        if flow.thread.is_some() && flow.started_tier != Some(row.capability_tier) && row.capability_tier != flow.tier {
            return Err(Rejected::invalid(LEVEL_CHANGED));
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
        way.remote_mcp_oauth.cli.lowering(id, flow.tier < row.capability_tier);
        let sent = sent.await;
        way.remote_mcp_oauth.cli.lowering(id, false);
        match sent {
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
/// nothing; best effort, in a task of its own. The sign-in is good whatever
/// comes of it, and there is mostly nothing there to wipe: one that fails is
/// logged alone, never told to the owner's assistant.
async fn wipe_machine(way: &WayIn, profile: &pill_proto::IntegrationProfileId) {
    let wanted = profile.clone();
    match way.record.read(move |store| left_on_machine(store, &wanted)).await {
        Ok(target) => crate::integrations::spawn_wipe_profiles(way, target.into_iter().collect()),
        Err(err) => eprintln!("pill-hub: profile {profile}'s machine could not be read, so it was not wiped: {err}"),
    }
}

/// What [`wipe_machine`] has to wipe.
pub(crate) fn left_on_machine(store: &pill_record::SqliteStore, profile: &pill_proto::IntegrationProfileId) -> Result<Option<crate::integrations::WipeTarget>, pill_record::StoreError> {
    let Some(row) = store.find::<IntegrationProfileRow>(profile.as_str())? else { return Ok(None) };
    Ok(crate::integrations::wipe_target(store, &row)?.map(crate::integrations::WipeTarget::without_assistant_alert))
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
    /// Raised past a thread's sign-in, which was made for the level before
    /// and is never kept as good for the new one.
    Raised,
    Moved,
}

/// What a profile is told when its level was raised as a thread's narrower
/// sign-in was kept.
const RAISED_REASON: &str = "Level raised, sign in again";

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
    server_of_fields(way, &row.integration_id, provider, fields).is_some_and(|url| same_resource(&url, &flow.mcp_url))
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
            After::Raised => LEVEL_CHANGED,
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
        // Brought to the flow's own level just before ([`brought_to_level`]),
        // which is not always the one it started from.
        Ok(Some(now_row)) if flow.thread.is_some() && now_row.capability_tier != flow.tier => After::Raised,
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

/// How long a server that failed for now is left before a new sign-in is
/// tried on it again ([`probe_new_sign_in`]).
const PROBE_AGAIN_AFTER: Duration = Duration::from_secs(1);

/// [`probe_tools`] with a sign-in just traded for, tried once more where the
/// server failed for now ([`crate::remote_mcp::PostFailure::retryable`]: a
/// timeout, the network, a `429` or a `5xx`). The code it was traded from is
/// spent, so a passing failure would otherwise send the owner back to sign in
/// all over again. A server that refuses the sign-in is never asked twice.
async fn probe_new_sign_in<T: Transport + Sync>(transport: &T, url: &str, headers: &BTreeMap<String, String>, bearer: &str) -> Result<u64, String> {
    match probe_tools(transport, url, headers, bearer).await {
        Err(why) if crate::remote_mcp::PostFailure::of(&why).retryable() => {
            tokio::time::sleep(PROBE_AGAIN_AFTER).await;
            probe_tools(transport, url, headers, bearer).await
        }
        probed => probed,
    }
}

/// How long each of a bundle's other servers is given to take a new
/// sign-in and list its tools ([`probe_bundle`]).
pub const BUNDLE_PROBE_WITHIN: Duration = Duration::from_secs(8);
/// How many of a bundle's other servers are called at once: each may have a
/// whole answer in memory.
const BUNDLE_PROBES_AT_ONCE: usize = 5;
/// How many times one server's time they all have between them.
const BUNDLE_PROBE_ROUNDS: u32 = 3;

/// A bundle's other servers (`urls`) each called with a new sign-in as
/// [`probe_tools`] calls one, [`BUNDLE_PROBES_AT_ONCE`] at the same time,
/// each for at most `each` and all for at most [`BUNDLE_PROBE_ROUNDS`] of
/// it: the tools of those that answered, counted. One that refuses it,
/// fails or does not answer in time counts none, and the next takes its
/// place.
pub async fn probe_bundle<T: Transport + Sync>(transport: &T, urls: &[String], headers: &BTreeMap<String, String>, bearer: &str, each: Duration) -> u64 {
    use futures_util::stream::StreamExt;
    let probes: Vec<_> = urls.iter().map(|url| async move { tokio::time::timeout(each, probe_tools(transport, url, headers, bearer)).await }).collect();
    let mut probed = futures_util::stream::iter(probes).buffer_unordered(BUNDLE_PROBES_AT_ONCE);
    let mut count = 0u64;
    let all = async {
        while let Some(one) = probed.next().await {
            count = count.saturating_add(one.ok().and_then(Result::ok).unwrap_or(0));
        }
    };
    // Out of time: those that answered count all the same.
    let _ = tokio::time::timeout(each.saturating_mul(BUNDLE_PROBE_ROUNDS), all).await;
    count
}

/// A hosted server called once with a new sign-in, as the hub calls it:
/// `initialize`, `notifications/initialized`, then every page of
/// `tools/list` (at most [`PROBE_PAGES_MOST`], and as many tools as a
/// proxied session keeps); the session ended after. Every request carries
/// the manifest's fixed `headers`. The tools kept, counted.
pub async fn probe_tools<T: Transport + Sync>(transport: &T, url: &str, headers: &BTreeMap<String, String>, bearer: &str) -> Result<u64, String> {
    probe_tools_as(transport, url, headers, Some(bearer)).await
}

/// [`probe_tools`] with a token or none: a server that signs in with
/// nothing (the hub's health check, `crate::integrations::health`) is
/// called with no `Authorization`.
pub async fn probe_tools_as<T: Transport + Sync>(transport: &T, url: &str, headers: &BTreeMap<String, String>, bearer: Option<&str>) -> Result<u64, String> {
    probe_session(transport, url, bearer.map(McpAuth::bearer), headers, None).await.map(|tools| tools.len() as u64)
}

/// [`probe_tools`] under any sign-in ([`McpAuth`]: an API key too, or none), its
/// tools as listed, within what a proxied session keeps of them
/// ([`crate::mcp_proxy::TOOLS_KEPT_MOST`],
/// [`crate::mcp_proxy::TOOLS_CACHE_BYTES_MOST`]) and within what they take
/// in memory ([`PROBE_TOOLS_HELD_MOST`]), at most [`PROBE_PAGES_MOST`] pages
/// of them, or [`crate::mcp_proxy::HYDRATE_PAGES_MOST`] where `call` names a
/// tool: a longer list is read no further and is no failure; and, where
/// `call` names one, that tool called once with its fixed arguments before
/// the session ends: never off a list read in
/// part (cut short in memory, or with a page left unread), whose unread end
/// may list it again; only where `policy` lets it
/// through at the server's own list ([`crate::remote_mcp::authorize_tool_call`]),
/// and passing only where its answer is neither a JSON-RPC error nor
/// `isError`. A `401` anywhere is "it refused the key". No error repeats
/// the secret or what the server said. A server that speaks 2026-07-28
/// alone ([`crate::remote_mcp::McpEra`]) is listed and called with no
/// session opened or ended; one that asks for something first has not
/// answered.
pub async fn probe_session<T: Transport + Sync>(transport: &T, url: &str, auth: Option<McpAuth<'_>>, headers: &BTreeMap<String, String>, call: Option<(&pill_plugin::integration::McpTestTool, &crate::remote_mcp::ToolPolicy)>) -> Result<Vec<Value>, String> {
    let refused = if auth.is_none_or(|auth| auth.header() == "authorization") && call.is_none() { "it refused the token" } else { "it refused the key" };
    let init = json!({
        "jsonrpc": "2.0",
        "id": "pill-hub-probe-init",
        "method": "initialize",
        "params": { "protocolVersion": PROBE_PROTOCOL_VERSION, "capabilities": {}, "clientInfo": { "name": CLIENT_NAME, "version": env!("CARGO_PKG_VERSION") } }
    });
    let client = client_info(CLIENT_NAME);
    let (mut era, mut session, mut protocol) = (McpEra::Legacy, None, None);
    let counted = || Held::counted(PROBE_HELD_MOST);
    match mcp_post_held(transport, url, auth, headers, None, None, &init, PROBE_OPEN_MOST, &mut counted()).await {
        Ok(opened) if opened.unauthorized() => return Err(refused.into()),
        Ok(opened) => {
            let answer = opened.answers.iter().find(|answer| answer.get("id").and_then(Value::as_str) == Some("pill-hub-probe-init"));
            let Some(result) = answer.filter(|answer| answer.get("error").is_none()).and_then(|answer| answer.get("result")) else { return Err("it did not open a session".into()) };
            protocol = result.get("protocolVersion").and_then(Value::as_str).filter(|version| version.len() <= 32 && version.bytes().all(|b| b.is_ascii_graphic())).map(str::to_owned);
            session = opened.session_id;
            let initialized = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
            let _ = mcp_post_held(transport, url, auth, headers, session.as_deref(), protocol.as_deref(), &initialized, PROBE_NOTICE_MOST, &mut counted()).await;
        }
        Err(why) => {
            match failure::versions_named(&why) {
                Some(VersionsNamed::Stateless) => {}
                Some(VersionsNamed::Unsaid) => {
                    let discover = discover_message("pill-hub-probe-discover", &client, false);
                    let said = mcp_post_held(transport, url, auth, headers, None, None, &discover, PROBE_OPEN_MOST, &mut counted()).await?;
                    if said.unauthorized() {
                        return Err(refused.into());
                    }
                    if !discovered_stateless(&said, "pill-hub-probe-discover") {
                        return Err(why);
                    }
                }
                Some(VersionsNamed::Others) | None => return Err(why),
            }
            era = McpEra::Stateless2026;
        }
    }
    let mut tools: Vec<Value> = Vec::new();
    let mut bytes = 0usize;
    let (mut tools_left, mut cut) = (PROBE_TOOLS_HELD_MOST, false);
    let mut cursor: Option<Value> = None;
    let mut listed = Err("it did not list its tools".to_owned());
    let pages_most = if call.is_some() { crate::mcp_proxy::HYDRATE_PAGES_MOST } else { PROBE_PAGES_MOST };
    for page in 0..pages_most {
        let id = format!("pill-hub-probe-list-{page}");
        let params = cursor.as_ref().map_or_else(|| json!({}), |cursor| json!({ "cursor": cursor }));
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": "tools/list", "params": params });
        let mut held = Held::listing(PROBE_HELD_MOST, tools_left);
        let posted = match mcp_post_held(transport, url, auth, headers, session.as_deref(), protocol.as_deref(), era.dressed(&message, &client, false).as_ref(), PROBE_MOST, &mut held).await {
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
        let refusal = posted.refused_code();
        let answer = posted.answers.into_iter().find(|answer| answer.get("id").and_then(Value::as_str) == Some(id.as_str()));
        let Some(result) = answer.as_ref().filter(|answer| answer.get("error").is_none() && era.settles(answer)).and_then(|answer| answer.get("result")) else {
            listed = Err(refusal.map_or_else(|| "it did not list its tools".to_owned(), |code| format!("it did not list its tools (JSON-RPC error {code})")));
            break;
        };
        let full = crate::mcp_proxy::take_page(&mut tools, &mut bytes, result);
        (tools_left, cut) = (held.tools_left(), held.cut());
        listed = Ok(());
        cursor = crate::remote_mcp::next_cursor(result);
        if cursor.is_none() || full || cut {
            break;
        }
    }
    if let (Ok(()), Some((tool, policy))) = (&listed, call) {
        // Read in part, it says nothing of what is past the end: the same
        // tool listed again, as something else.
        listed = if cut {
            Err(failure::too_dense(&crate::remote_mcp::shown(url)))
        } else if cursor.is_some() {
            Err(failure::list_too_long(&crate::remote_mcp::shown(url)))
        } else {
            probe_call(transport, url, auth, headers, (era, &client), session.as_deref(), protocol.as_deref(), &tools, tool, policy, refused).await
        };
    }
    if let Some(session) = &session {
        mcp_delete(transport, url, auth, headers, session).await;
    }
    listed.map(|()| tools)
}

/// The probe's one tool call ([`probe_session`]).
#[allow(clippy::too_many_arguments)]
async fn probe_call<T: Transport + Sync>(transport: &T, url: &str, auth: Option<McpAuth<'_>>, headers: &BTreeMap<String, String>, (era, client): (McpEra, &Value), session: Option<&str>, protocol: Option<&str>, tools: &[Value], tool: &pill_plugin::integration::McpTestTool, policy: &crate::remote_mcp::ToolPolicy, refused: &str) -> Result<(), String> {
    crate::remote_mcp::authorize_tool_call(&tool.name, tools, &policy.clone().speaking(era)).map_err(|_| format!("its check tool {} is not one this server lists for reading", tool.name))?;
    let message = json!({ "jsonrpc": "2.0", "id": "pill-hub-probe-call", "method": "tools/call", "params": { "name": tool.name, "arguments": tool.arguments } });
    let sent = era.dressed(&message, client, false);
    let mirrored = era.mirrored(tools, &message)?;
    let posted = mcp_post_held(transport, url, auth, headers, session, protocol, McpMessage::mirroring(&sent, &mirrored), PROBE_MOST, &mut Held::outcome(PROBE_HELD_MOST)).await?;
    if posted.unauthorized() {
        return Err(refused.into());
    }
    let answer = posted.answers.into_iter().find(|answer| answer.get("id").and_then(Value::as_str) == Some("pill-hub-probe-call"));
    match answer.as_ref().and_then(|answer| if answer.get("error").is_some() || !era.settles(answer) { None } else { answer.get("result") }) {
        Some(result) if result.get("isError").and_then(Value::as_bool) != Some(true) => Ok(()),
        _ => Err(format!("its check ({}) did not pass", tool.name)),
    }
}

// --------------------------------------------- sign-ins let go with their profile

/// The sign-ins a profile's removal or a connection's disconnect leaves in
/// the key store, read before the command is applied: the profile's own
/// (`remote_mcp:<integration>:<profile id>`), and the integration's default
/// one (`remote_mcp:<integration>:default`) where its connection goes, or
/// its last profile does. That integration's rows alone are read, as the
/// record reads them to make the change: another's that does not read never
/// refuses it.
pub fn sign_in_keys(store: &SqliteStore, command: &Command) -> Result<Vec<String>, pill_record::StoreError> {
    let mut keys = Vec::new();
    match command {
        Command::IntegrationProfileRemove(remove) => {
            if let Some(profile) = store.find::<IntegrationProfileRow>(remove.profile.as_str())? {
                keys.push(crate::remote_mcp::token_key(&profile.integration_id, Some(profile.id.as_str())));
                if store.integration_profiles_of(&profile.integration_id)?.iter().all(|other| other.id == profile.id) {
                    keys.push(crate::remote_mcp::token_key(&profile.integration_id, None));
                }
            }
        }
        Command::IntegrationDisconnect(disconnect) => {
            if let Some(connection) = store.find::<IntegrationConnectionRow>(disconnect.connection.as_str())? {
                for profile in store.integration_profiles_of(&connection.integration_id)? {
                    keys.push(crate::remote_mcp::token_key(&profile.integration_id, Some(profile.id.as_str())));
                }
                keys.push(crate::remote_mcp::token_key(&connection.integration_id, None));
            }
        }
        _ => {}
    }
    Ok(keys)
}

/// [`let_go`], of sign-ins nobody revokes: whether all that was kept is gone.
pub fn forget_sign_ins(way: &WayIn, keys: &[String]) -> bool {
    let_go(way, keys, false).all
}

/// [`let_go`], of the sign-ins of profiles and connections the record has
/// removed ([`sign_in_keys`]), each revoked at its vendor
/// ([`revoke_past_removed`]): beside any other kept, and never held back by
/// one of those profiles' own, which a lowering may have [aside](Aside) or
/// keep again for a moment, or the key store may not let go; nor by one of a
/// profile removed before them, there still.
pub(crate) fn let_go_removed(way: &WayIn, keys: &[String]) {
    let (gone, past) = let_go_past(way, keys, false);
    revoke_past_removed(way, gone, past);
}

/// [`let_go_removed`]'s first half: what was let go, its caller's to revoke
/// at once, and what it is revoked past.
fn let_go_past(way: &WayIn, keys: &[String], late: bool) -> (Vec<RemoteMcpTokens>, crate::integrations::oauth_broker::PassedOver) {
    let LetGo { gone, mut past, .. } = let_go(way, keys, late);
    past.removed(keys);
    #[cfg(test)]
    tests::at_once(way, tests::Seam::Gone);
    (gone, past)
}

/// Revokes those of `gone` that need it, past `past` and whatever removed
/// profiles still have kept ([`removed_profiles_past`]), for a caller that
/// waits for nothing: in the task given back, over once what else is kept was
/// read. None, and nothing read, where none needs it.
///
/// That is a moment later, once the record was read, and in no turn: a sign-in
/// kept in that moment is told as having been there all along
/// ([`oauth_broker::kept_to`](crate::integrations::oauth_broker::kept_to)). By
/// the same client at the same server, it only holds a hosted server's back. A
/// brokered one's is revoked all the same, and one to the same company that
/// came in that moment does not call off its later tries, as one that comes
/// after it does ([`crate::integrations::oauth_broker::revoke`]): only where
/// the first try failed is it tried again beside the new one.
pub(crate) fn revoke_past_removed(way: &WayIn, gone: Vec<RemoteMcpTokens>, past: crate::integrations::oauth_broker::PassedOver) -> Option<tokio::task::JoinHandle<()>> {
    revoke_past(way, gone, past, false)
}

/// [`revoke_past_removed`]; `late`: long after what let them go was asked
/// for, so none is that could end a sign-in kept by then
/// ([`oauth_broker::spawn_revokes`](crate::integrations::oauth_broker::spawn_revokes)).
fn revoke_past(way: &WayIn, mut gone: Vec<RemoteMcpTokens>, mut past: crate::integrations::oauth_broker::PassedOver, late: bool) -> Option<tokio::task::JoinHandle<()>> {
    use crate::integrations::oauth_broker;
    gone.retain(oauth_broker::is_revoked);
    if gone.is_empty() {
        return None;
    }
    let Some(way) = way.me.get().and_then(std::sync::Weak::upgrade) else {
        oauth_broker::spawn_revokes(way, gone, past, late);
        return None;
    };
    Some(tokio::spawn(async move {
        past.and(removed_profiles_past(&way).await);
        oauth_broker::spawn_revokes(&way, gone, past, late);
    }))
}

/// The profiles' own keys a sign-in is kept under now, in the key store or
/// [aside](Aside): both in one look, so none between the two is missed.
fn profile_keys(way: &WayIn) -> Result<Vec<String>, String> {
    let aside = way.remote_mcp_oauth.aside();
    let mut keys = way.keys.secret_names_under(crate::remote_mcp::TOKEN_PREFIX)?;
    keys.extend(aside.keys().cloned());
    keys.retain(|key| crate::integrations::oauth_pkce::of_key(key).is_some());
    Ok(keys)
}

/// The integration whose own sign-in, no profile's, `key` is of
/// ([`crate::remote_mcp::token_key`]); none for a profile's.
fn default_of(key: &str) -> Option<&str> {
    key.strip_prefix(crate::remote_mcp::TOKEN_PREFIX)?.strip_suffix(":default").filter(|integration| !integration.is_empty())
}

/// The integrations' own keys a sign-in is kept under now. None is ever
/// [aside](Aside): a lowering is of a profile.
fn default_keys(way: &WayIn) -> Result<Vec<String>, String> {
    let mut keys = way.keys.secret_names_under(crate::remote_mcp::TOKEN_PREFIX)?;
    keys.retain(|key| default_of(key).is_some());
    Ok(keys)
}

/// The integrations' own sign-ins kept now, each by its key and version, or
/// why they could not be told. The hub reads them before anything listens, for
/// [`sweep_removed_profiles`]: one signed in to once it is up, which needs no
/// connection yet, is never among them.
pub(crate) fn own_sign_ins(way: &WayIn) -> Result<Vec<(String, u64)>, String> {
    let mut own = Vec::new();
    for key in default_keys(way)? {
        if let Some(version) = way.keys.try_secret_version(&key)? {
            own.push((key, version));
        }
    }
    Ok(own)
}

/// Those of `keys` ([`default_keys`]) no one is left to use: their
/// integration has neither a connection nor a profile, and was disconnected
/// once. An integration's own sign-in is used through its connection alone (a
/// turn's servers, a trigger's poll, a View), so one there still was left by
/// what removed it ([`sign_in_keys`]), and the next connection would be signed
/// in by it.
///
/// One whose integration never had a connection was left by nothing: it is
/// signed in first and connected after ([`start`]), and waits for that, however
/// often the hub starts meanwhile. One signed in anew once its integration was
/// disconnected, and not connected again yet, is not known from the one left.
///
/// One whose connection stands is live, though its last profile is gone: it
/// is not known from one signed in to since. An error where the record does
/// not read: never some of them.
async fn stranded_of(way: &WayIn, keys: Vec<String>) -> Result<Vec<String>, String> {
    if keys.is_empty() {
        return Ok(keys);
    }
    let stranded = way.record.read(move |store| {
        let connections = store.all::<IntegrationConnectionRow>()?;
        let mut stranded = Vec::new();
        for key in keys {
            let Some(integration) = default_of(&key) else { continue };
            if !connections.iter().any(|connection| connection.integration_id == integration) && store.integration_profiles_of(integration)?.is_empty() && store.integration_was_disconnected(integration)? {
                stranded.push(key);
            }
        }
        Ok(stranded)
    });
    stranded.await.map_err(|err| err.to_string())
}

/// The sign-ins under [stranded](stranded_of) keys. Read before the record
/// is: one kept there since, by a connection made since, is another, and never
/// told as this one.
async fn stranded_sign_ins(way: &WayIn) -> Result<Vec<(String, RemoteMcpTokens)>, String> {
    let store = RemoteMcpTokenStore::new(way.keys.clone());
    let mut kept: Vec<(String, RemoteMcpTokens)> = default_keys(way)?.into_iter().filter_map(|key| store.load(&key).map(|(tokens, _)| (key, tokens))).collect();
    let stranded = stranded_of(way, kept.iter().map(|(key, _)| key.clone()).collect()).await?;
    kept.retain(|(key, _)| stranded.contains(key));
    Ok(kept)
}

/// What a sign-in let go, whatever let it go, is revoked past
/// ([`crate::integrations::oauth_broker::spawn_revokes_past`]): whatever is
/// under the key of a profile the record has removed, and the very sign-ins
/// left under a [stranded](stranded_of) integration's own. They may be there
/// still, their removal about to let go of them or not able to. Read by a
/// lowering, a
/// finish, a move and a renewal, and by all that lets go of a removed
/// profile's own: its removal ([`let_go_removed`]), and what looks for one
/// left or kept again after it ([`crate::integrations::oauth_pkce`]'s
/// `let_go_soon` and `settle_gone`).
///
/// Only a profile the record had and has no more: one it never had is not
/// known to be anyone's or no one's, and is told as any other; and so is the
/// own sign-in of an integration never connected yet. Nothing is
/// passed over where the key store or the record does not read (of either
/// kind, where what tells that kind does not). The keys are
/// read first, and a removed profile never comes back, so none is taken for
/// removed that is not.
pub(crate) async fn removed_profiles_past(way: &WayIn) -> crate::integrations::oauth_broker::PassedOver {
    let mut past = crate::integrations::oauth_broker::PassedOver::default();
    match removed_profile_keys(way).await {
        Ok(removed) => past.removed(&removed),
        Err(why) => eprintln!("pill-hub: the sign-ins of removed profiles could not be told: {why}"),
    }
    match stranded_sign_ins(way).await {
        Ok(stranded) => stranded.iter().for_each(|(key, tokens)| past.stuck(key, tokens)),
        Err(why) => eprintln!("pill-hub: the sign-ins of disconnected integrations could not be told: {why}"),
    }
    past
}

/// The keys something is kept under of profiles the record had and has no more
/// ([`removed_profiles_past`]), each once and in order. An error where the key
/// store or the record does not read: never some of them.
async fn removed_profile_keys(way: &WayIn) -> Result<Vec<String>, String> {
    let mut keys = profile_keys(way)?;
    keys.sort();
    keys.dedup();
    let removed = way.record.read(move |store| {
        let mut removed = Vec::new();
        for key in keys {
            let Some((_, profile)) = crate::integrations::oauth_pkce::of_key(&key) else { continue };
            if store.id_taken(pill_proto::RowKind::IntegrationProfile, profile.as_str())? && store.find::<IntegrationProfileRow>(profile.as_str())?.is_none() {
                removed.push(key);
            }
        }
        Ok(removed)
    });
    removed.await.map_err(|err| err.to_string())
}

/// What removed profiles and disconnected integrations left signed in, let go
/// as their removal would have ([`let_go_removed`]): a hub that stopped between
/// the two, or a key store that did not let go of it then, left it kept with
/// nothing to look for it again. At every start of the hub; nothing is let go
/// where what is kept, or whose it is, does not read. Over once it is let go
/// here: its vendor is told in a task of its own.
///
/// Revoked as a removal's is, but for a brokered one while another is kept to
/// the same company, or that cannot be told: a removal revokes it all the
/// same, as the member asks for it, and can sign the other in again there
/// and then. This is long after, the other may have been signed in since, and
/// the vendor does not say that revoking the one leaves the other be. It is
/// let go here, and left to run out at its vendor.
///
/// An integration's own is let go only as it was before the start (`own`,
/// [`own_sign_ins`]), in the turn a finish keeps one in, where whose it is
/// is read: neither one signed in to since, its connection made or not, nor
/// one connected again meanwhile, is taken for the one left.
pub(crate) async fn sweep_removed_profiles(way: &WayIn, own: Result<Vec<(String, u64)>, String>) {
    match removed_profile_keys(way).await {
        Ok(keys) if keys.is_empty() => {}
        Ok(keys) => {
            eprintln!("pill-hub: {} sign-in(s) kept under removed profiles are let go", keys.len());
            let_go_late(way, &keys);
        }
        Err(why) => eprintln!("pill-hub: whether removed profiles left sign-ins could not be told, so none is let go: {why}"),
    }
    let own = own.unwrap_or_else(|why| {
        eprintln!("pill-hub: whether disconnected integrations left sign-ins could not be told, so none is let go: {why}");
        Vec::new()
    });
    for (key, version) in own {
        let level_turn = way.remote_mcp_oauth.level_turn(&key);
        let _level = level_turn.lock().await;
        match way.keys.try_secret_version(&key) {
            Ok(kept) if kept == Some(version) => {}
            Ok(_) => continue,
            Err(why) => {
                eprintln!("pill-hub: whether a disconnected integration's sign-in ({key}) is the one it left could not be told, so it is not let go: {why}");
                continue;
            }
        }
        match stranded_of(way, vec![key]).await {
            Ok(stranded) if stranded.is_empty() => {}
            Ok(stranded) => {
                eprintln!("pill-hub: the sign-in a disconnected integration left ({}) is let go", stranded.join(", "));
                let_go_late(way, &stranded);
            }
            Err(why) => eprintln!("pill-hub: whether a disconnected integration left a sign-in could not be told, so it is not let go: {why}"),
        }
    }
}

/// [`let_go_removed`], by a start of the hub ([`sweep_removed_profiles`]).
fn let_go_late(way: &WayIn, keys: &[String]) {
    let (gone, past) = let_go_past(way, keys, true);
    revoke_past(way, gone, past, true);
}

/// What [`let_go`] let go.
struct LetGo {
    /// The sign-ins, its caller's to revoke, past those of them kept still
    /// (`past`).
    gone: Vec<RemoteMcpTokens>,
    past: crate::integrations::oauth_broker::PassedOver,
    /// Whether all that was kept is gone.
    all: bool,
}

/// Lets go of each sign-in in `keys` the key store keeps, of every session
/// the hub holds with a hosted server under one of them and every one a
/// program's MCP server has on its machine, and of what a program's machines
/// were handed ([`crate::integrations::oauth_pkce::let_go_soon`]: after any
/// finish or delivery of it under way, never waited for here).
///
/// Each is read and let go as one ([`take_kept`]), so one a refused lowering
/// keeps again meanwhile ([`put_back`]) is either told here or still there for
/// that lowering to let go and revoke, never gone with neither knowing. One
/// that does not read is let go and not told; one that could not be let go is
/// told all the same, as nothing is to use it any more, and keeps neither
/// itself nor another from being revoked ([`LetGo::past`]).
///
/// `late`: by a start of the hub, so what `let_go_soon` still finds is revoked
/// as [`let_go_late`] has it.
fn let_go(way: &WayIn, keys: &[String], late: bool) -> LetGo {
    #[cfg(test)]
    tests::at_once(way, tests::Seam::Forget);
    let store = RemoteMcpTokenStore::new(way.keys.clone());
    let (mut gone, mut past, mut all) = (Vec::new(), crate::integrations::oauth_broker::PassedOver::default(), true);
    for key in keys {
        // What each machine was handed of a program's own sign-in
        // (`oauth_pkce`), so one signed in again is always handed over.
        way.remote_mcp_oauth.cli.forget_marks(key);
        match take_kept(way, &store, key) {
            Ok(kept) => gone.extend(kept.flatten()),
            Err(err) => {
                eprintln!("pill-hub: a hosted MCP server's sign-in ({key}) could not be let go: {err}");
                all = false;
                if let Some((tokens, _)) = store.load(key) {
                    past.stuck(key, &tokens);
                    gone.push(tokens);
                }
            }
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
        crate::integrations::oauth_pkce::let_go_soon(way, key, late);
    }
    LetGo { gone, past, all }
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
///
/// Looked at and said in one turn of the profile's level, which a finish keeps
/// its sign-in and marks its profile in ([`keep`]): one signed in at the new
/// address meanwhile is never said to be signed out for the one before it.
/// Its callers hold no turn, neither this one nor the sign-in's own (`turn`,
/// which comes before it), and only the record is waited for in it.
pub(crate) async fn signed_out_by_move(way: &WayIn, profile: pill_proto::IntegrationProfileId) {
    let read = || {
        let id = profile.clone();
        async { way.record.read(move |store| store.find::<IntegrationProfileRow>(id.as_str())).await.ok().flatten() }
    };
    // For its key alone: an integration's profile is never another's.
    let Some(row) = read().await else { return };
    let Some(entry) = way.custom_plugins.for_owner().get(&row.integration_id.to_lowercase()).cloned() else { return };
    if entry.manifest.runtime.mode != RuntimeMode::RemoteMcp {
        return;
    }
    let key = crate::remote_mcp::token_key(&row.integration_id, Some(row.id.as_str()));
    let turn = way.remote_mcp_oauth.level_turn(&key).lock_owned();
    #[cfg(test)]
    let turn = tests::in_line(turn, async { tests::meanwhile(way, &tests::OWNER.parse().unwrap(), tests::Seam::Moved).await });
    let _level = turn.await;
    let Some(row) = read().await.filter(|row| row.auth_state != ProfileAuthState::Expired) else { return };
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
/// ([`crate::remote_mcp_key`]). An error where the profile does not read:
/// never none, which would lower it with its broader sign-in kept.
pub(crate) async fn narrowing(way: &WayIn, profile: pill_proto::IntegrationProfileId) -> Result<Option<(pill_proto::IntegrationProfileId, String)>, Rejected> {
    #[cfg(test)]
    tests::at_once(way, tests::Seam::Narrowing);
    let row = way.record.read(move |store| store.find::<IntegrationProfileRow>(profile.as_str())).await;
    #[cfg(test)]
    tests::at_once(way, tests::Seam::Narrowing);
    let Some(row) = row.map_err(|err| Rejected::Failed { error: err.to_string() })? else { return Ok(None) };
    let Some(entry) = way.custom_plugins.for_owner().get(&row.integration_id).cloned() else { return Ok(None) };
    let signs_in = if entry.manifest.runtime.mode == RuntimeMode::RemoteMcp {
        // An API key holds no level of its own: the hub holds each call to
        // the profile's level as it is made, so lowering it keeps the key.
        crate::integrations::remote_mcp_auth(&entry, row.provider.as_deref()).map(|auth| auth.signs_in && auth.api_key.is_none()).unwrap_or(true)
    } else {
        // A program's own sign-in the hub keeps: its scopes are its level's,
        // so a lower level signs it out as well.
        crate::integrations::oauth_pkce::signs_in(&entry, row.provider.as_deref())
    };
    Ok(signs_in.then(|| (row.id.clone(), crate::remote_mcp::token_key(&row.integration_id, Some(row.id.as_str())))))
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
/// sign-in, where it read. One renewed between the two (a renewal is kept
/// in no turn) is read, and let go, as it is now. An error where the key store
/// cannot tell whether one is kept, or let it go: never none.
fn take_kept(way: &WayIn, store: &RemoteMcpTokenStore, key: &str) -> Result<Option<Option<RemoteMcpTokens>>, String> {
    while let Some(version) = way.keys.try_secret_version(key)? {
        let kept = store.load(key).filter(|(_, read)| *read == version).map(|(tokens, _)| tokens);
        if store.remove_if(key, version)? {
            return Ok(Some(kept));
        }
    }
    Ok(None)
}

/// A sign-in a lowering let go and may keep again: out of the key store, and
/// kept all the same to whoever asks what else is, for any profile
/// ([`crate::integrations::oauth_broker::kept_to`]), which waits for no
/// profile's turn. Until it is kept [again](Aside::back), or dropped: the
/// lowering made, or cut short.
struct Aside<'a> {
    flows: &'a RemoteMcpOauthRegistry,
    key: String,
    /// It is aside still.
    open: bool,
}

impl Aside<'_> {
    /// Kept again by `put`, and no longer aside, as one.
    fn back<T>(mut self, put: impl FnOnce() -> T) -> T {
        let mut aside = self.flows.aside();
        let done = put();
        aside.remove(&self.key);
        self.open = false;
        done
    }
}

impl Drop for Aside<'_> {
    fn drop(&mut self) {
        if self.open {
            self.flows.aside().remove(&self.key);
        }
    }
}

/// [`take_kept`], what it took set [aside](Aside) as it goes.
fn set_aside<'a>(way: &'a WayIn, store: &RemoteMcpTokenStore, key: &str) -> Result<Option<(Option<RemoteMcpTokens>, Aside<'a>)>, String> {
    let flows = &way.remote_mcp_oauth;
    let mut aside = flows.aside();
    let Some(kept) = take_kept(way, store, key)? else { return Ok(None) };
    aside.insert(key.to_owned(), kept.clone());
    drop(aside);
    Ok(Some((kept, Aside { flows, key: key.to_owned(), open: true })))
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

/// Keeps a sign-in again that a lowering let go and that was not made, no
/// longer `aside` as it is. Only where nothing was kept since: a newer one, at
/// whatever level, is never written over. A profile's removal takes no turn,
/// so one removed as this was put back is looked for after: what its removal
/// did not find ([`let_go`]) is let go and revoked here, as it is by then. A
/// renewal, kept in no turn either, may have written over it since: both are
/// revoked, a token they share once
/// ([`crate::integrations::oauth_broker::Revocations`]), and no other removed
/// profile's holds them back ([`removed_profiles_past`]). One that cannot be
/// let go is revoked all the same, as in [`let_go`].
async fn put_back(way: &WayIn, store: &RemoteMcpTokenStore, profile: &pill_proto::IntegrationProfileId, key: &str, kept: RemoteMcpTokens, aside: Option<Aside<'_>>) {
    let put = serde_json::to_string(&kept).map_err(|err| err.to_string()).and_then(|text| {
        let put = || way.keys.put_hub_secret_if_absent(key, &text, way.clock.now());
        match aside {
            Some(aside) => aside.back(put),
            None => put(),
        }
    });
    match put {
        Ok(Some(_)) => {}
        Ok(None) => return,
        Err(err) => {
            eprintln!("pill-hub: profile {profile}'s sign-in could not be kept again after its level was not lowered: {err}");
            return;
        }
    }
    #[cfg(test)]
    tests::meanwhile(way, &tests::OWNER.parse().unwrap(), tests::Seam::Back).await;
    if !matches!(level_of(way, profile).await, Ok(None)) {
        return;
    }
    // Told before anything is let go: what was is revoked with no wait between.
    let mut past = removed_profiles_past(way).await;
    // Whatever is there by now: nothing is kept for a removed profile again.
    let taken = match take_kept(way, store, key) {
        // Its removal found it after all, and revokes it.
        Ok(None) => return,
        Ok(Some(taken)) => taken,
        Err(err) => {
            eprintln!("pill-hub: removed profile {profile}'s sign-in could not be let go: {err}");
            let left = store.load(key).map(|(left, _)| left);
            // Whether or not its profile could be told to be removed above.
            if let Some(left) = &left {
                past.stuck(key, left);
            }
            left
        }
    };
    sessions_ended(way, key);
    // What does not read any more is let go all the same, and the one it was
    // kept as revoked.
    let renewed = taken.filter(|taken| !crate::integrations::oauth_pkce::same_tokens(taken, &kept));
    crate::integrations::oauth_broker::spawn_revokes_past(way, renewed.into_iter().chain([kept]).collect(), past);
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
///
/// The same update may change its values, move or rename the profile as well
/// (`fields_moved`, `moving`, `renaming`): whatever sign-in it still has then
/// (its level raised, or as it was) is settled as any other moved
/// ([`crate::integrations::oauth_pkce::settle_changed`]), once this turn is
/// over, as settling takes the sign-in's own `turn`, which comes before it.
///
/// In a task of its own once its turn has come: it runs to its end though its
/// caller goes meanwhile (its line closed), so a sign-in let go is always
/// kept again or revoked, and one moved always settled. A caller gone before
/// its turn has changed nothing.
pub(crate) async fn narrow(way: &WayIn, envelope: pill_proto::Envelope, profile: pill_proto::IntegrationProfileId, key: String, fields_moved: Option<pill_proto::IntegrationProfileId>, moving: Vec<(pill_proto::IntegrationProfileId, bool)>, renaming: crate::integrations::Renaming) -> Result<Applied, Rejected> {
    let Some(way) = way.me.get().and_then(std::sync::Weak::upgrade) else { return Err(Rejected::Failed { error: "the hub is starting or stopping: try again in a moment".into() }) };
    let turn = way.remote_mcp_oauth.level_turn(&key).lock_owned();
    #[cfg(test)]
    let turn = tests::in_line(turn, async { tests::meanwhile(&way, &tests::OWNER.parse().unwrap(), tests::Seam::Queued).await });
    let level = turn.await;
    let narrowed = tokio::spawn(crate::reads::built_on_heap(|| async move {
        // Its turn is over as this returns, however it does: it is given it.
        let applied = crate::reads::built_on_heap(|| narrow_in_turn(way.clone(), envelope, profile, key, level)).await?;
        crate::integrations::oauth_pkce::settle_changed(&way, &applied, fields_moved, moving, renaming).await;
        Ok(applied)
    }));
    narrowed.await.unwrap_or_else(|err| Err(Rejected::Failed { error: format!("the profile's change was cut short: {err}") }))
}

/// What [`narrow`] does in its turn (`level`), over by the time this is. Run to
/// its end, never dropped on the way.
async fn narrow_in_turn(way: Arc<WayIn>, envelope: pill_proto::Envelope, profile: pill_proto::IntegrationProfileId, key: String, level: tokio::sync::OwnedMutexGuard<()>) -> Result<Applied, Rejected> {
    let way = &*way;
    let store = RemoteMcpTokenStore::new(way.keys.clone());
    let target = match &envelope.command {
        Command::IntegrationProfileUpdate(update) => update.capability_tier,
        _ => None,
    };
    let before = level_of(way, &profile).await?;
    let lowers = before.zip(target).is_some_and(|(before, target)| target < before);
    let first = lowers && made_as_sent(way, &envelope).await;
    // Where its machine keeps it, before a change that may move it as well.
    let held = if lowers { crate::integrations::oauth_pkce::held_at(way, &profile).await } else { None };
    // Held from before the sign-in goes until the record took the lower level,
    // or it is kept again: a move that copied the hub in between would leave
    // the profile signed out there for a change that was refused.
    let writing = if first { Some(way.vault_writing().await?) } else { None };
    let out = if first {
        set_aside(way, &store, &key).map_err(|err| Rejected::Failed { error: format!("the profile's sign-in could not be let go, so its level was not lowered: {err}") })?
    } else {
        None
    };
    let (mut taken, aside) = out.unzip();
    #[cfg(test)]
    let owner = envelope.actor.member().cloned().or_else(|| tests::OWNER.parse().ok());
    #[cfg(test)]
    if let Some(member) = &owner {
        tests::meanwhile(way, member, tests::Seam::Narrow).await;
    }
    let (told, mut writing) = way.tell_record(envelope, writing).await;
    let made = told.as_ref().ok().and_then(crate::way_in::Told::done).is_some_and(|done| !done.replayed && matches!(done.output, Output::Done));
    if made {
        writing = None;
    }
    // Not made, nothing follows from it that waits on anyone.
    let applied = way.follow(told).await;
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
    #[cfg(test)]
    if let Some(member) = &owner {
        tests::meanwhile(way, member, tests::Seam::Stands).await;
    }
    if stands == Stands::AsBefore {
        #[cfg(test)]
        if let Some(member) = &owner {
            tests::meanwhile(way, member, tests::Seam::PutBack).await;
        }
        if let Some(kept) = kept {
            put_back(way, &store, &profile, &key, kept, aside).await;
        }
        drop(writing);
        return applied;
    }
    // Let go for good: it keeps no other from being revoked, nor itself.
    drop(aside);
    drop(writing);
    let now = now.ok().flatten();
    sessions_ended(way, &key);
    // Revoked at its vendor as one removed is, unless a sign-in of this
    // profile is being finished, which may be what lowered it: that one may
    // be to the same company, and sees to this one however it ends itself.
    // Never while the profile does not read: it may stand as it did. It is not
    // held back by those of removed profiles, removed with it or not.
    if stands == Stands::Below {
        let past = removed_profiles_past(way).await;
        let mine = way.remote_mcp_oauth.cli.leave_to_finish(profile.as_str(), kept.into_iter().collect());
        crate::integrations::oauth_broker::spawn_revokes_past(way, mine, past);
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
    // of that profile's data goes with it. Not read, nothing is purged: it
    // could take a sibling's.
    let id = profile.clone();
    let scope = way.record.read(move |store| store.find::<pill_proto::IntegrationProfileRow>(id.as_str())?.map(|row| crate::retention::profile_scope(store, &row)).transpose()).await;
    let scope = scope.unwrap_or_else(|err| {
        eprintln!("pill-hub: what is kept of profile {profile}'s data was not purged, as the record could not be read: {err}");
        None
    });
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
    use crate::integrations::oauth_broker::{self, PassedOver};
    use crate::integrations::oauth_pkce;
    use crate::remote_mcp::{start_authorization, AuthorizationServer, RESPONSE_MOST};
    use pill_plugin::integration::ApiKeyAuthScheme;
    use std::sync::atomic::{AtomicUsize, Ordering};

    pub(crate) const OWNER: &str = "mem_01ARZ3NDEKTSV4RRFFQ69G5F01";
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

    /// A server that speaks 2026-07-28 alone is probed as any other: every
    /// page listed and the key's check called, each request on its own and
    /// saying it can be asked nothing; a check that asks for something
    /// first has not passed, and one that speaks neither revision is not
    /// probed.
    #[tokio::test]
    async fn a_stateless_server_is_listed_and_its_key_checked() {
        use crate::remote_mcp::strict::{Strict, ECHOED};
        use crate::remote_mcp::{HttpRequest, HttpResponse, ToolPolicy, Transport};
        let url = "https://api.example.com/v3/mcp";
        let policy = ToolPolicy::for_api_key(CapabilityTier::ReadOnly, Some(&["list_things".to_owned()]));
        let check = pill_plugin::integration::McpTestTool { name: "list_things".into(), arguments: serde_json::Map::from_iter([("zone".to_owned(), json!("a"))]) };
        let things = || vec![vec![json!({ "name": "make_thing" })], vec![json!({ "name": "list_things", "inputSchema": { "type": "object", "properties": { "zone": { "type": "string", "x-mcp-header": "Zone" } } } })]];
        for names in [true, false] {
            let mut server = Strict::new(things(), |_, _| json!({ "content": [] }));
            server.names = names;
            *server.takes.lock().unwrap() = Some("good-key-123".into());
            let tools = probe_session(&server, url, Some(McpAuth::bearer("good-key-123")), &BTreeMap::new(), Some((&check, &policy))).await.unwrap();
            assert_eq!(tools.len(), 2);
            let mut methods = vec!["initialize", "server/discover", "tools/list", "tools/list", "tools/call"];
            if names {
                methods.remove(1);
            }
            assert_eq!(server.methods(), methods);
            server.assert_stateless(|_| false);
            let wrong = probe_session(&server, url, Some(McpAuth::bearer("bad-key-456")), &BTreeMap::new(), Some((&check, &policy))).await.unwrap_err();
            assert_eq!(wrong, "it refused the key");
        }
        for asks in [json!({ "requestState": "s", "resultType": "input_required" }), json!({ "resultType": "input_required", "inputRequests": { "a": { "method": "elicitation/create", "params": { "message": "?" } } } }), json!({ "resultType": "task" })] {
            let server = Strict::new(things(), move |_, _| asks.clone());
            assert_eq!(probe_session(&server, url, None, &BTreeMap::new(), Some((&check, &policy))).await.unwrap_err(), "its check (list_things) did not pass");
        }

        /// Refuses every version, naming `0`.
        struct Neither(Value);
        impl Transport for Neither {
            async fn send(&self, _: HttpRequest) -> Result<HttpResponse, String> {
                let body = json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32022, "message": ECHOED, "data": self.0 } }).to_string().into_bytes();
                Ok(HttpResponse { status: 400, headers: vec![("content-type".into(), "application/json".into())], body })
            }
        }
        for data in [json!({ "supported": ["2025-03-26"] }), Value::Null] {
            let why = probe_session(&Neither(data), url, None, &BTreeMap::new(), None).await.unwrap_err();
            assert!(why.contains("-32022") && why.ends_with("answered 400") && !why.contains(ECHOED), "{why}");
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
        let tools = probe_session(&server, url, Some(McpAuth::api_key("x-api-key", ApiKeyAuthScheme::Bearer, "good-key-123")), &BTreeMap::new(), Some((&check, &policy))).await.unwrap();
        assert_eq!(tools.len(), 2);
        let seen = server.seen.lock().unwrap().clone();
        assert!(seen.iter().all(|(_, key)| key.as_deref() == Some("good-key-123")), "every request carries the key: {seen:?}");
        assert!(seen.iter().any(|(method, _)| method == "tools/call"), "{seen:?}");
        let wrong = probe_session(&KeyServer::default(), url, Some(McpAuth::api_key("x-api-key", ApiKeyAuthScheme::Bearer, "bad-key-456")), &BTreeMap::new(), Some((&check, &policy))).await.unwrap_err();
        assert_eq!(wrong, "it refused the key");
        // Without the call, a listing proves nothing: it passes for any key.
        assert!(probe_session(&KeyServer::default(), url, Some(McpAuth::api_key("x-api-key", ApiKeyAuthScheme::Bearer, "bad-key-456")), &BTreeMap::new(), None).await.is_ok());
        let writes = pill_plugin::integration::McpTestTool { name: "make_thing".into(), arguments: serde_json::Map::new() };
        let refused = KeyServer::default();
        let why = probe_session(&refused, url, Some(McpAuth::api_key("x-api-key", ApiKeyAuthScheme::Bearer, "good-key-123")), &BTreeMap::new(), Some((&writes, &policy))).await.unwrap_err();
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
        let tools = probe_session(&server, url, Some(McpAuth::api_key("x-api-key", ApiKeyAuthScheme::Bearer, "good-key-123")), &fixed, Some((&check, &policy))).await.unwrap();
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

    /// A bundle's other servers are probed [`BUNDLE_PROBES_AT_ONCE`] at a
    /// time, each within its own bound: one that stalls past it (or refuses
    /// the token) counts none and never holds the sign-in up, the healthy
    /// ones still counted (Step 3 P2-1). No bound is too long to be added up.
    #[tokio::test]
    async fn a_stalled_bundle_server_never_holds_the_sign_in_up() {
        let urls: Vec<String> = ["https://mail.example.com/mcp", "https://stall.example.com/mcp", "https://drive.example.com/mcp", "https://stall2.example.com/mcp", "https://refuse.example.com/mcp"].map(str::to_owned).to_vec();
        let started = std::time::Instant::now();
        let counted = tokio::time::timeout(Duration::from_secs(5), probe_bundle(&BundleServers, &urls, &BTreeMap::new(), "at-1", Duration::from_millis(300))).await.expect("bounded by each probe's own time, run together");
        assert_eq!(counted, 4, "the two healthy servers' tools");
        assert!(started.elapsed() < Duration::from_secs(2), "the stalled ones waited on together, not one after another: {:?}", started.elapsed());
        assert_eq!(probe_bundle(&BundleServers, &[], &BTreeMap::new(), "at-1", Duration::from_millis(300)).await, 0);
        assert_eq!(probe_bundle(&BundleServers, &urls[..1], &BTreeMap::new(), "at-1", Duration::MAX).await, 2, "however long it is given");
        assert!(BUNDLE_PROBE_WITHIN.saturating_mul(BUNDLE_PROBE_ROUNDS).saturating_mul(2) < FINISH_WITHIN);
    }

    /// Lists one tool, a moment after each message, and keeps count of how
    /// many it was answering at once; with `stall`, it never answers.
    #[derive(Default)]
    struct Busy {
        stall: bool,
        now: AtomicUsize,
        most: AtomicUsize,
        called: AtomicUsize,
    }

    impl crate::remote_mcp::Transport for Busy {
        async fn send(&self, request: crate::remote_mcp::HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
            self.called.fetch_add(1, Ordering::SeqCst);
            self.most.fetch_max(self.now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
            if self.stall {
                std::future::pending::<()>().await;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
            self.now.fetch_sub(1, Ordering::SeqCst);
            let message: Value = serde_json::from_slice(&request.body).unwrap_or_default();
            let body = json!({ "jsonrpc": "2.0", "id": message["id"], "result": { "protocolVersion": "2025-06-18", "tools": [{ "name": "a" }] } }).to_string().into_bytes();
            Ok(crate::remote_mcp::HttpResponse { status: 200, headers: vec![("content-type".into(), "application/json".into())], body })
        }
    }

    /// However many servers a bundle has, a few are called at once, every one
    /// in its turn; and where none answers, all are let go within a bound
    /// that leaves the sign-in its time.
    #[tokio::test(start_paused = true)]
    async fn a_bundles_servers_are_called_a_few_at_once() {
        let urls: Vec<String> = (0..15).map(|n| format!("https://s{n}.example.com/mcp")).collect();
        let busy = Busy::default();
        assert_eq!(probe_bundle(&busy, &urls, &BTreeMap::new(), "at-1", BUNDLE_PROBE_WITHIN).await, 15, "each counted");
        assert_eq!(busy.most.load(Ordering::SeqCst), BUNDLE_PROBES_AT_ONCE);
        for (servers, called) in [(15, 15), (40, 15)] {
            let stalled = Busy { stall: true, ..Busy::default() };
            let urls: Vec<String> = (0..servers).map(|n| format!("https://s{n}.example.com/mcp")).collect();
            let started = tokio::time::Instant::now();
            assert_eq!(probe_bundle(&stalled, &urls, &BTreeMap::new(), "at-1", BUNDLE_PROBE_WITHIN).await, 0);
            assert!(started.elapsed() <= BUNDLE_PROBE_WITHIN * BUNDLE_PROBE_ROUNDS + Duration::from_millis(10), "{servers}: {:?}", started.elapsed());
            let asked = stalled.called.load(Ordering::SeqCst);
            assert!((called..=called + BUNDLE_PROBES_AT_ONCE).contains(&asked), "{servers}: {asked} called");
        }
    }

    /// A server that answers `long` in `bytes` (its own answer, then
    /// spaces), and everything else as it should; its tools are `tools`, as
    /// written. What it was asked is kept.
    struct Overlong {
        long: &'static str,
        bytes: usize,
        tools: String,
        stream: bool,
        seen: Mutex<Vec<String>>,
    }

    impl Overlong {
        fn new(long: &'static str, bytes: usize, tools: &str, stream: bool) -> Overlong {
            Overlong { long, bytes, tools: tools.to_owned(), stream, seen: Mutex::default() }
        }

        fn asked(&self, method: &str) -> usize {
            self.seen.lock().unwrap().iter().filter(|seen| *seen == method).count()
        }
    }

    impl crate::remote_mcp::Transport for Overlong {
        async fn send(&self, request: crate::remote_mcp::HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
            let message: Value = serde_json::from_slice(&request.body).unwrap_or_default();
            let method = message["method"].as_str().unwrap_or(request.method).to_owned();
            self.seen.lock().unwrap().push(method.clone());
            let result = match method.as_str() {
                "initialize" => r#"{"protocolVersion":"2025-06-18","capabilities":{}}"#.to_owned(),
                "tools/list" => format!(r#"{{"tools":[{}],"nextCursor":"more"}}"#, self.tools),
                _ => "{}".to_owned(),
            };
            let mut said = format!(r#"{{"jsonrpc":"2.0","result":{result},"id":{}}}"#, message["id"]);
            if method == self.long {
                said.push_str(&" ".repeat(self.bytes.saturating_sub(said.len())));
            }
            let (kind, body) = if self.stream { ("text/event-stream", format!("data: {said}\n\n")) } else { ("application/json", said) };
            Ok(crate::remote_mcp::HttpResponse { status: 200, headers: vec![("content-type".into(), kind.into()), ("mcp-session-id".into(), "srv-1".into())], body: body.into_bytes() })
        }
    }

    /// Only a list of tools is read as long as a proxied call's answer: what
    /// opens the session is read as a sign-in's answers are, and what is said
    /// to a notification or to its end never fails the check.
    #[tokio::test]
    async fn a_check_reads_little_of_what_is_not_a_list() {
        use crate::remote_mcp::{failure, PostFailure};
        let url = "https://mcp.example.com/mcp";
        let probe = |long: &'static str, bytes: usize| async move {
            let server = Overlong::new(long, bytes, r#"{"name":"a"}"#, false);
            let said = probe_tools(&server, url, &BTreeMap::new(), "at-1").await;
            (said, server.asked("tools/list"), server.asked("DELETE"))
        };
        assert_eq!(probe("initialize", PROBE_OPEN_MOST).await, (Ok(PROBE_PAGES_MOST as u64), PROBE_PAGES_MOST, 1));
        let (said, listed, _) = probe("initialize", PROBE_OPEN_MOST + 1).await;
        assert_eq!((said.as_ref().unwrap_err(), listed), (&failure::too_long(url, PROBE_OPEN_MOST), 0));
        assert_eq!(PostFailure::of(&said.unwrap_err()), PostFailure::Body);
        for ignored in ["notifications/initialized", "DELETE"] {
            assert_eq!(probe(ignored, PROBE_MOST + 1).await, (Ok(PROBE_PAGES_MOST as u64), PROBE_PAGES_MOST, 1), "{ignored}");
        }
    }

    /// A list within its bytes that would take a gigabyte as read is cut: the
    /// server passes with the tools before that, asked for no more; but none
    /// is called, since what the rest lists is not known.
    #[tokio::test]
    async fn a_check_holds_little_of_a_list_of_tiny_objects() {
        use crate::remote_mcp::{failure, PostFailure, ToolPolicy};
        let url = "https://mcp.example.com/mcp";
        // One tool to call, then over a million objects of seven bytes.
        let dense = format!(r#"{{"name":"t0"}},{{"name":"t1","x":[{}]}}"#, vec![r#"{"":0}"#; 1_100_000].join(","));
        assert!(dense.len() > 7_000_000 && dense.len() + 1024 < PROBE_MOST);
        let policy = ToolPolicy::for_api_key(CapabilityTier::ReadOnly, Some(&["t0".to_owned()]));
        let check = pill_plugin::integration::McpTestTool { name: "t0".into(), arguments: serde_json::Map::new() };
        for stream in [false, true] {
            let server = Overlong::new("", 0, &dense, stream);
            assert_eq!(probe_session(&server, url, None, &BTreeMap::new(), None).await, Ok(vec![json!({ "name": "t0" })]), "stream: {stream}");
            assert_eq!((server.asked("tools/list"), server.asked("DELETE")), (1, 1));
            let server = Overlong::new("", 0, &dense, stream);
            let why = probe_session(&server, url, Some(McpAuth::api_key("x-api-key", ApiKeyAuthScheme::Bearer, "good-key-123")), &BTreeMap::new(), Some((&check, &policy))).await.unwrap_err();
            assert_eq!((why.as_str(), PostFailure::of(&why)), (failure::too_dense(url).as_str(), PostFailure::Body));
            assert_eq!((server.asked("tools/call"), server.asked("DELETE")), (0, 1));
        }
        // The same said anywhere else is refused.
        let server = Overlong::new("", 0, &format!(r#"{{"name":"t0"}}],"_meta":[{}"#, vec![r#"{"":0}"#; 100_000].join(",")), false);
        assert_eq!(probe_tools(&server, url, &BTreeMap::new(), "at-1").await, Err(failure::too_dense(url)));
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
            let posted = crate::remote_mcp::mcp_post(&Padded(len), url, None, &BTreeMap::new(), None, None, &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }), PROBE_MOST).await;
            assert_eq!(posted.is_ok(), taken, "{len} bytes: {:?}", posted.err());
        }
    }

    /// A server whose list of tools never ends, or ends after `pages`: every
    /// page `each` tools (`t0`, `t1`, … across them), each described in
    /// `wordy` bytes, and a `nextCursor`. It lists them to anyone, and takes
    /// its key (`good-key-123`) only on a call. What it was asked is kept.
    struct Endless {
        each: usize,
        wordy: usize,
        pages: usize,
        seen: Mutex<Vec<String>>,
    }

    impl Endless {
        fn new(each: usize, wordy: usize) -> Endless {
            Endless { each, wordy, pages: usize::MAX, seen: Mutex::default() }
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
                    json!({ "tools": tools, "nextCursor": (page + 1 < self.pages).then(|| (page + 1).to_string()) })
                }
                "tools/call" if request.header("x-api-key") != Some("good-key-123") => return Ok(crate::remote_mcp::HttpResponse { status: 401, ..Default::default() }),
                "tools/call" => json!({ "content": [] }),
                _ => return Ok(crate::remote_mcp::HttpResponse { status: 202, ..Default::default() }),
            };
            let body = json!({ "jsonrpc": "2.0", "id": message["id"], "result": result }).to_string().into_bytes();
            Ok(crate::remote_mcp::HttpResponse { status: 200, headers: vec![("content-type".into(), "application/json".into()), ("mcp-session-id".into(), "srv-1".into())], body })
        }
    }

    /// A server that fails in some way for its first `fails` messages, then
    /// answers; its list ends with an empty `nextCursor`.
    struct Shaky {
        fails: Mutex<usize>,
        how: Result<u16, &'static str>,
        seen: Mutex<Vec<String>>,
    }

    impl crate::remote_mcp::Transport for Shaky {
        async fn send(&self, request: crate::remote_mcp::HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
            let message: Value = serde_json::from_slice(&request.body).unwrap_or_default();
            let method = message["method"].as_str().unwrap_or(request.method).to_owned();
            self.seen.lock().unwrap().push(method.clone());
            {
                let mut fails = self.fails.lock().unwrap();
                if *fails > 0 {
                    *fails -= 1;
                    return self.how.map(|status| crate::remote_mcp::HttpResponse { status, ..Default::default() }).map_err(str::to_owned);
                }
            }
            let result = match method.as_str() {
                "initialize" => json!({ "protocolVersion": "2025-06-18", "capabilities": {} }),
                "tools/list" => json!({ "tools": [{ "name": "search" }], "nextCursor": "" }),
                _ => return Ok(crate::remote_mcp::HttpResponse { status: 202, ..Default::default() }),
            };
            let body = json!({ "jsonrpc": "2.0", "id": message["id"], "result": result }).to_string().into_bytes();
            Ok(crate::remote_mcp::HttpResponse { status: 200, headers: vec![("content-type".into(), "application/json".into())], body })
        }
    }

    /// A sign-in just traded for is tried once more where the server failed
    /// for now, its code being spent, and never where it was refused; and a
    /// list that ends with an empty cursor is asked for no further.
    #[tokio::test(start_paused = true)]
    async fn a_new_sign_in_is_tried_again_only_where_its_server_failed_for_now() {
        let probe = |fails: usize, how: Result<u16, &'static str>| async move {
            let server = Shaky { fails: Mutex::new(fails), how, seen: Mutex::default() };
            let said = probe_new_sign_in(&server, "https://mcp.example.com/mcp", &BTreeMap::new(), "at-1").await;
            let seen = server.seen.lock().unwrap().clone();
            let asked = |what: &str| seen.iter().filter(|seen| *seen == what).count();
            (said, asked("initialize"), asked("tools/list"))
        };
        assert_eq!(probe(0, Ok(503)).await, (Ok(1), 1, 1), "at once, its one page");
        for passing in [Ok(503), Ok(429), Ok(500), Err("https://mcp.example.com/mcp could not be reached"), Err("https://mcp.example.com/mcp did not answer within 30 s")] {
            assert_eq!(probe(1, passing).await, (Ok(1), 2, 1), "{passing:?}: once more");
            let (said, asked, _) = probe(9, passing).await;
            assert!(said.is_err() && asked == 2, "{passing:?}: no more than once: {said:?}");
        }
        for refused in [Ok(400), Ok(401), Ok(403), Err("https://mcp.example.com/mcp is not an https:// address")] {
            let (said, asked, _) = probe(1, refused).await;
            assert!(said.is_err() && asked == 1, "{refused:?}: never asked twice: {said:?}");
        }
    }

    /// A check keeps no more of a server's tools than a proxied session
    /// does, by bytes or by number: a list that goes on is asked for no
    /// further, and the server passes with what was kept, its session ended.
    #[tokio::test]
    async fn a_check_stops_asking_a_server_whose_list_never_ends() {
        use crate::mcp_proxy::{TOOLS_CACHE_BYTES_MOST, TOOLS_KEPT_MOST};
        let url = "https://mcp.example.com/mcp";
        // 20 tools of 400 KiB fit, 8 a page: full within the third. 2,000
        // tools a page: too.
        const WORDY: usize = 400 * 1024;
        const { assert!(TOOLS_CACHE_BYTES_MOST / WORDY == 20) };
        let (wordy, many) = (Endless::new(8, WORDY), Endless::new(2_000, 0));
        let tools = probe_session(&wordy, url, None, &BTreeMap::new(), None).await.unwrap();
        let kept: usize = tools.iter().map(|tool| tool.to_string().len()).sum();
        assert!(kept <= TOOLS_CACHE_BYTES_MOST && kept > TOOLS_CACHE_BYTES_MOST - WORDY - 1024, "{kept} bytes kept");
        assert_eq!(tools.len(), 20, "past two pages, short of three");
        assert_eq!(probe_tools(&many, url, &BTreeMap::new(), "at-1").await, Ok(TOOLS_KEPT_MOST as u64));
        for server in [&wordy, &many] {
            assert_eq!((server.asked("tools/list"), server.asked("DELETE")), (3, 1), "asked no further, its session ended");
        }
        const { assert!(PROBE_PAGES_MOST > 3) };
    }

    /// A check's tool is never called off a list with a page left unread,
    /// which may list it again as something else, whichever bound stopped
    /// the reading. One read to its end is called where it was kept, though
    /// the list was full; one past that is not offered.
    #[tokio::test]
    async fn a_check_calls_no_tool_off_a_list_with_a_page_unread() {
        use crate::mcp_proxy::HYDRATE_PAGES_MOST;
        use crate::remote_mcp::failure;
        let url = "https://mcp.example.com/mcp";
        let unread = || Err(failure::list_too_long(url));
        let policy = crate::remote_mcp::ToolPolicy::for_api_key(CapabilityTier::ReadOnly, Some(&["t0".to_owned(), "t23".to_owned()]));
        const WORDY: usize = 400 * 1024;
        for (name, each, wordy, pages, listed, said) in [
            // Full within the third page, by its bytes; by its number.
            ("t0", 8, WORDY, usize::MAX, 3, unread()),
            ("t0", 8, WORDY, 4, 3, unread()),
            ("t0", 2_000, 0, usize::MAX, 3, unread()),
            // As many pages as are read, and one more.
            ("t0", 1, 0, HYDRATE_PAGES_MOST + 1, HYDRATE_PAGES_MOST, unread()),
            // The same, read to their end.
            ("t0", 1, 0, HYDRATE_PAGES_MOST, HYDRATE_PAGES_MOST, Ok(HYDRATE_PAGES_MOST)),
            ("t0", 8, WORDY, 3, 3, Ok(20)),
            ("t23", 8, WORDY, 3, 3, Err("its check tool t23 is not one this server lists for reading".to_owned())),
        ] {
            let server = Endless { pages, ..Endless::new(each, wordy) };
            let check = pill_plugin::integration::McpTestTool { name: name.into(), arguments: serde_json::Map::new() };
            let probed = probe_session(&server, url, Some(McpAuth::api_key("x-api-key", ApiKeyAuthScheme::Bearer, "good-key-123")), &BTreeMap::new(), Some((&check, &policy))).await.map(|tools| tools.len());
            assert_eq!(probed, said, "{name}: {each} a page, {pages} pages");
            assert_eq!((server.asked("tools/list"), server.asked("tools/call"), server.asked("DELETE")), (listed, usize::from(said.is_ok()), 1), "{name}: {each} a page, {pages} pages");
        }
    }

    /// `itm_01MBAZ8N5ZSJXQS8VFXPX01TV6`: a key is checked off as many pages
    /// as a call of its server's tools reads, so one that works passes and one
    /// revoked is refused, never said unread. A check that calls nothing reads
    /// no more than it did.
    #[tokio::test]
    async fn a_key_is_checked_off_as_many_pages_as_a_call_reads() {
        use crate::mcp_proxy::HYDRATE_PAGES_MOST;
        let url = "https://mcp.example.com/mcp";
        const { assert!(PROBE_PAGES_MOST < HYDRATE_PAGES_MOST) };
        for pages in PROBE_PAGES_MOST + 1..=HYDRATE_PAGES_MOST {
            // Listed on its last page alone.
            let last = format!("t{}", pages - 1);
            let policy = crate::remote_mcp::ToolPolicy::for_api_key(CapabilityTier::ReadOnly, Some(std::slice::from_ref(&last)));
            let check = pill_plugin::integration::McpTestTool { name: last, arguments: serde_json::Map::new() };
            for (key, said) in [("good-key-123", Ok(pages)), ("revoked-key-456", Err("it refused the key".to_owned()))] {
                let server = Endless { pages, ..Endless::new(1, 0) };
                let probed = probe_session(&server, url, Some(McpAuth::api_key("x-api-key", ApiKeyAuthScheme::Bearer, key)), &BTreeMap::new(), Some((&check, &policy))).await.map(|tools| tools.len());
                assert_eq!(probed, said, "{pages} pages");
                assert!(probed.as_ref().err().is_none_or(|why| crate::remote_mcp_key::judge(why)), "{pages} pages: read as refused");
                assert_eq!((server.asked("tools/list"), server.asked("tools/call"), server.asked("DELETE")), (pages, 1, 1), "{pages} pages");
            }
            let server = Endless { pages, ..Endless::new(1, 0) };
            assert_eq!(probe_tools(&server, url, &BTreeMap::new(), "at-1").await, Ok(PROBE_PAGES_MOST as u64), "{pages} pages");
            assert_eq!(server.asked("tools/list"), PROBE_PAGES_MOST, "{pages} pages");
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
        a_hub_at(name, settings, Arc::new(crate::ManualClock::at(1_900_000_000_000))).await
    }

    /// [`a_hub`] on a clock its test moves.
    pub(crate) async fn a_hub_at(name: &str, settings: Option<Value>, clock: Arc<crate::ManualClock>) -> (PathBuf, crate::Hub, Actor) {
        a_hub_told(name, settings, clock, None).await
    }

    /// [`a_hub_at`], told which features it offers
    /// (`crate::Config::features_override`).
    pub(crate) async fn a_hub_told(name: &str, settings: Option<Value>, clock: Arc<crate::ManualClock>, features: Option<&str>) -> (PathBuf, crate::Hub, Actor) {
        let dir = crate::nodes::door_tests::scratch(name);
        let mut config = crate::Config::at(&dir);
        config.features_override = features.map(str::to_owned);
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
            authorization_response_iss_parameter_supported: false,
        }
    }

    pub(super) fn flow(member: &str, state: &str) -> Flow {
        let server = server();
        let mut start = start_authorization(&server, "pill", "https://hub.tail/oauth/remote-mcp/callback", &["read".into()], "https://mcp.example.com/mcp").unwrap();
        start.state = state.to_owned();
        Flow {
            member: member.parse().unwrap(),
            thread: None,
            integration_id: "better-stack".into(),
            profile_id: None,
            profile_slug: None,
            provider: None,
            fields: BTreeMap::new(),
            tier: CapabilityTier::ReadOnly,
            started_tier: None,
            stood: None,
            mode: CallbackMode::Hub,
            mcp_url: "https://mcp.example.com/mcp".into(),
            headers: BTreeMap::new(),
            bundle_urls: Vec::new(),
            bundle_resources: Vec::new(),
            start,
            token_client: TokenClient::from_authorization_server(&server, "pill", Some("client-secret-value".into()), TokenEndpointAuthMethod::ClientSecretPost, Vec::new(), false, false, false, false),
            revocation_endpoint: None,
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
        assert!(body.contains("<title>Sign-in received</title>") && body.contains("BroadcastChannel") && !body.contains("opener"));
        // The code leaves the address before anything else is run.
        assert!(CALLBACK_SCRIPT.starts_with(&format!("(function(){{{SCRUB_URL_SCRIPT}try{{var c=new BroadcastChannel(")), "{CALLBACK_SCRIPT}");
        assert!(!CALLBACK_SCRIPT.contains("location.search") && !CALLBACK_SCRIPT.contains("location.href"));
        // Its one script and its style are the ones its CSP pins.
        use base64::Engine as _;
        use sha2::Digest as _;
        let pinned = |body: &str, tag: &str| {
            let text = body.split(&format!("<{tag}>")).nth(1).and_then(|rest| rest.split(&format!("</{tag}>")).next()).unwrap();
            format!("{tag}-src 'sha256-{}'", base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(text.as_bytes())))
        };
        let policy = |body: &str| format!("default-src 'none'; {}; {}; frame-ancestors 'none'; base-uri 'none'; form-action 'none'", pinned(body, "script"), pinned(body, "style"));
        let caught = policy(&body);
        assert_eq!((callback_csp(), callback_csp_for(200)), (caught.as_str(), caught.as_str()));
        assert_eq!(callback_headers(), callback_headers_for(200));
        for status in [200, 400] {
            assert_eq!(
                callback_headers_for(status),
                [("cache-control", "no-store"), ("referrer-policy", "no-referrer"), ("content-security-policy", callback_csp_for(status)), ("x-content-type-options", "nosniff")]
            );
        }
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
        // Any other return (had already, unknown, called off, none, or no
        // sign-ins here at all) is refused with one page, whatever it was
        // sent: titled, its address scrubbed, no sheet told, no tab closed.
        registry.add("rmo_d", flow(OWNER, "state-d-0123456789")).unwrap();
        assert!(registry.cancel("rmo_d", &OWNER.parse().unwrap()));
        let refused = Returned::Failed.page(Some(SCRUB_URL_SCRIPT));
        for (registry, asked) in [
            (Some(&registry), "/oauth/remote-mcp/callback?code=secret-code-123&state=state-a-0123456789"),
            (Some(&registry), "/oauth/remote-mcp/callback?code=secret-code-123&state=state-d-0123456789"),
            (Some(&registry), "/oauth/remote-mcp/callback?code=secret-code-123&state=nope"),
            (Some(&registry), "/oauth/remote-mcp/callback?code=secret-code-123"),
            (Some(&registry), "/oauth/remote-mcp/callback"),
            (Some(&registry), "/oauth/remote-mcp/callback?state=<script>alert(1)</script>"),
            (None, "/oauth/remote-mcp/callback?code=secret-code-123&state=state-a-0123456789"),
        ] {
            assert_eq!(callback_answer(registry, asked), (400, refused.clone()), "{asked}");
        }
        assert!(refused.contains("<title>Sign-in failed</title>") && refused.contains("history.replaceState(null,\"\",location.pathname.replace(/^\\/+/,\"/\"))"), "{refused}");
        assert!(!refused.contains("BroadcastChannel") && !refused.contains("window.close") && refused.matches("<script").count() == 1, "{refused}");
        assert_eq!(callback_csp_for(400), policy(&refused), "its own script and style, and no other");
        assert_ne!(callback_csp_for(400), callback_csp_for(200));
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
            revocation_endpoint: None,
            client_id: "integration-key-1".into(),
            client_secret: Some("byo-secret-value".into()),
            auth_method: TokenEndpointAuthMethod::ClientSecretBasic,
            resource: "https://mcp.docusign.com/mcp".into(),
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
            revocation_endpoint: None,
            client_id: "kept-client".into(),
            client_secret: None,
            auth_method: TokenEndpointAuthMethod::None,
            resource: "https://mcp.example.com/mcp".into(),
            token_audiences: Vec::new(),
            allow_issuer_subdomain_audiences: false,
            allow_named_audiences: false,
            allow_resource_origin_audiences: false,
            allow_uuid_audiences: false,
            sibling_audiences: Vec::new(),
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

    /// The addresses a thread's sign-in may come back to: the tailnet's and
    /// the owner's own while they are on, and this machine's by any loopback
    /// name on the hub's own port. Never the relay's, nor another port.
    #[test]
    fn a_threads_sign_in_comes_back_to_the_hubs_own_addresses_alone() {
        let mut connection = pill_proto::places::HubConnection { local: "http://127.0.0.1:7420".into(), custom: Some("https://pill.example.com:8443".into()), ..Default::default() };
        connection.tailscale.found = Some("https://hub.tail1234.ts.net".into());
        connection.lan.found = Some("http://192.168.1.5:7420".into());
        connection.relay = pill_proto::places::Relay { on: true, available: true, hub_id: Some("a".repeat(32)), hub_key: Some("k".repeat(43)), ..Default::default() };
        for own in ["https://hub.tail1234.ts.net", "https://HUB.tail1234.ts.net", "https://pill.example.com:8443", "http://127.0.0.1:7420", "http://localhost:7420", "http://[::1]:7420"] {
            assert!(is_own_origin(&connection, own), "{own}");
        }
        for other in ["https://pill.example.com", "https://hub.tail1234.ts.net:8443", "https://hub.tail1234.ts.net.example.com", "http://localhost:51180", "http://127.0.0.1", "http://192.168.1.5:7420", "https://pill.link", "https://app.pill.link", ""] {
            assert!(!is_own_origin(&connection, other), "{other}");
        }
        connection.tailscale.on = false;
        assert!(!is_own_origin(&connection, "https://hub.tail1234.ts.net"), "turned off");
        assert!(!is_own_origin(&Default::default(), "http://127.0.0.1:7420"), "none found, none its own");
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
        let token_client = TokenClient::from_plan(&cimd_server(), &plan, Vec::new(), false, false, false, false).unwrap();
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
        /// Just before the profile of an update that names a level is read, and
        /// just after: never waited in ([`at_once`]).
        Narrowing,
        /// Between a level changed asking for its turn, while that is
        /// another's, and the turn come: in line for it by then ([`in_line`]).
        Queued,
        /// Between the sign-in let go by a level changed and the change.
        Narrow,
        /// Between how a profile stands after a lowering read, or not, and
        /// what was let go seen to.
        Stands,
        /// Between a profile found at the level it had and its sign-in kept
        /// again.
        PutBack,
        /// Between a sign-in kept again and its profile looked for.
        Back,
        /// Between a profile removed and its sign-ins let go: in no turn, and
        /// never waited in ([`at_once`]).
        Forget,
        /// Between a removed profile's sign-ins let go and what else is kept
        /// looked at: never waited in either.
        Gone,
        /// Between a lowering's turn over and its machines asked for what
        /// they hold.
        Lowered,
        /// Between a program's finish told which profiles are removed and its
        /// own looked at.
        Told,
        /// Between a program's renewed sign-in kept and its profile marked.
        Renewed,
        /// Between a program's profile looked at once its renewal worked, or
        /// was refused for its scopes, and its mark.
        Marking,
        /// Between a program's sign-in found out for a moment and it read
        /// again.
        Again,
        /// Between a program's sign-in asked for in its level's turn, while
        /// that is another's, and the turn come: in line for it by then
        /// ([`in_line`]).
        InLine,
        /// Just before what a removal leaves is read, and just after: never
        /// waited in ([`at_once`]).
        Removing,
        /// Between a removal or a move the record made and what is done of it
        /// after.
        Made,
        /// Between a profile whose server moved asking for its level's turn,
        /// while that is another's, and the turn come: in line for it by then
        /// ([`in_line`]).
        Moved,
    }

    /// [`Seam::Made`] passed.
    pub(crate) async fn made(way: &WayIn) {
        meanwhile(way, &OWNER.parse().unwrap(), Seam::Made).await;
    }

    /// `command` as `member`, its caller gone (its line closed) at `seam`: under
    /// way still then, and let go on after.
    pub(crate) async fn caller_gone(way: &Arc<WayIn>, member: &MemberId, seam: Seam, command: Command) {
        let ((reached, under_way), (go_on, may_go)) = (tokio::sync::oneshot::channel(), tokio::sync::oneshot::channel::<()>());
        at(way, seam, Meanwhile::Wait(Box::pin(async move {
            reached.send(()).unwrap();
            may_go.await.unwrap();
        })));
        let asked = tokio::spawn({
            let (way, envelope) = (way.clone(), pill_proto::Envelope::new("caller-gone", Actor::Member { member: member.clone() }, command));
            async move { way.apply(envelope).await }
        });
        soon(under_way, "under way").await.unwrap();
        asked.abort();
        assert!(asked.await.unwrap_err().is_cancelled());
        assert!(go_on.send(()).is_ok(), "under way still, its caller gone");
    }

    /// `turn`, waited for; where it is another's still, `waiting` happens once
    /// this is in line for it, ahead of whoever asks after.
    pub(crate) async fn in_line<T>(turn: impl std::future::Future<Output = T>, waiting: impl std::future::Future<Output = ()>) -> T {
        // Never held back for how much its task did already: asked for here.
        let mut turn = std::pin::pin!(tokio::task::unconstrained(turn));
        let asked = std::future::poll_fn(|cx| std::task::Poll::Ready(std::future::Future::poll(turn.as_mut(), cx))).await;
        if let std::task::Poll::Ready(turn) = asked {
            return turn;
        }
        waiting.await;
        turn.await
    }

    /// Told once whatever next asks for a level's turn that is another's is in
    /// line for it ([`Seam::InLine`]).
    pub(crate) fn told_in_line(way: &WayIn) -> tokio::sync::oneshot::Receiver<()> {
        let (told, in_line) = tokio::sync::oneshot::channel();
        at(way, Seam::InLine, Meanwhile::Do(Box::new(move |_| {
            // Nobody may care, as for one that never comes.
            let _ = told.send(());
        })));
        in_line
    }

    /// `what`, which comes within a while.
    pub(crate) async fn soon<T>(what: impl std::future::Future<Output = T>, name: &str) -> T {
        tokio::time::timeout(Duration::from_secs(30), what).await.unwrap_or_else(|_| panic!("{name}: never came"))
    }

    /// What happens there, past every lock: straight to the record or the
    /// key store.
    pub(crate) enum Meanwhile {
        Change(Box<Command>),
        Keep(String, Box<RemoteMcpTokens>),
        /// The flow of this id called off.
        Stop(String),
        Do(Box<dyn FnOnce(&WayIn) + Send>),
        /// Waited for there.
        Wait(futures_util::future::BoxFuture<'static, ()>),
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
                Some(Meanwhile::Wait(what)) => {
                    what.await;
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

    /// [`meanwhile`] where nothing is waited for: a [`Meanwhile::Do`] alone.
    pub(crate) fn at_once(way: &WayIn, seam: Seam) {
        let next = {
            let mut waiting = way.remote_mcp_oauth.meanwhile.lock().unwrap();
            waiting.iter().position(|(at, _)| *at == seam).map(|at| waiting.remove(at).1)
        };
        match next {
            Some(Meanwhile::Do(what)) => what(way),
            Some(_) => panic!("{seam:?}: nothing is waited for there"),
            None => {}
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
            self.keep_as(registered_before("https://hub.tail/oauth/remote-mcp/callback")).await
        }

        /// [`Self::keep`], of the sign-in `kept`.
        async fn keep_as(&self, kept: RemoteMcpTokens) -> Result<u64, Rejected> {
            let way = &self.hub.way;
            seen_through(way, "rmo_keep", &self.flow, keep(way, "rmo_keep", &self.flow, Traded { kept, tool_count: 2, hidden: Vec::new() })).await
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

        async fn disconnection(&self) -> Command {
            let connection = self.hub.record.read(|store| store.all::<pill_proto::IntegrationConnectionRow>()).await.unwrap().into_iter().find(|row| row.integration_id == "intercom").unwrap();
            serde_json::from_value(json!({ "name": "integration.disconnect", "args": { "connection": connection.id } })).unwrap()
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

    /// Lowered as its sign-in is kept, what is kept by then not readable: it
    /// may be that very one renewed, so it is let go and its profile told to
    /// sign in again, never left said to be signed in.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sign_in_that_no_longer_reads_is_let_go_with_the_one_kept() {
        for (name, unreadable) in [("sealed", "UPDATE secret SET value = substr(value, 1, 20), version = version + 1 WHERE name = ?1"), ("text", "")] {
            let keeping = Keeping::new(&format!("unread-{name}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
            let (way, key, keys_at, member) = (keeping.hub.way.clone(), keeping.key.clone(), keeping.hub.config.keys_path(), keeping.flow.member.clone());
            let lower = update(keeping.profile(), json!({ "capability_tier": "read_only" }));
            at(
                &keeping.hub.way,
                Seam::Kept,
                Meanwhile::Wait(Box::pin(async move {
                    if unreadable.is_empty() {
                        way.keys.put_hub_secret(&key, "no sign-in at all", 1).unwrap();
                    } else {
                        let raw = rusqlite::Connection::open(keys_at).unwrap();
                        raw.busy_timeout(Duration::from_secs(10)).unwrap();
                        assert_eq!(raw.execute(unreadable, [&key]).unwrap(), 1);
                    }
                    let store = RemoteMcpTokenStore::new(way.keys.clone());
                    assert!(store.holds(&key) && store.load(&key).is_none(), "the premise: kept, and not readable");
                    way.record.apply(pill_proto::Envelope::new("lower", Actor::Member { member }, lower)).await.unwrap();
                })),
            );
            assert_eq!(keeping.keep().await, Err(Rejected::invalid(LOWERED_MEANWHILE)), "{name}");
            assert!(!keeping.signed_in(), "{name}: nothing is left under it");
            let row = keeping.row().await;
            assert_eq!((row.auth_state, row.auth_reason.as_deref()), (ProfileAuthState::Expired, Some(NARROWED_REASON)), "{name}");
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

    impl Keeping {
        /// As one a thread started for the owner, on a profile whose sign-in
        /// before had ended.
        async fn for_a_thread(mut self) -> Keeping {
            let ended = pill_proto::IntegrationProfileChecked::found(self.profile().parse().unwrap(), ProfileAuthState::Expired, None);
            self.hub.record.hub("ended", Command::HubIntegrationProfileChecked(ended)).await.unwrap();
            self.flow.thread = Some(THREAD.parse().unwrap());
            self.flow.stood = self.hub.keys.secret_version(&self.key);
            self
        }
    }

    const THREAD: &str = "thr_01ARZ3NDEKTSV4RRFFQ69G5F03";

    /// Step 4 F6: only a profile with no sign-in, or one found to have ended,
    /// is a thread's to sign in.
    #[test]
    fn a_sign_in_stands_unless_there_is_none_or_it_ended() {
        use ProfileAuthState::{Expired, Locked, MissingBinary, Ok as Good, PermissionRevoked, Unchecked, Unreachable};
        for (state, kept, standing) in [
            (Some(Good), Some(1), true),
            (Some(Good), None, true),
            (Some(Unchecked), None, false),
            (Some(Unchecked), Some(1), true),
            (Some(Unreachable), Some(1), true),
            (Some(Locked), Some(1), true),
            (Some(PermissionRevoked), Some(1), true),
            (Some(MissingBinary), None, false),
            (Some(Expired), Some(1), false),
            (Some(Expired), None, false),
            (None, None, false),
            (None, Some(1), true),
        ] {
            assert_eq!(stands(state, kept), standing, "{state:?}, kept {kept:?}");
        }
    }

    /// Step 4 F6: a sign-in the member makes while a thread's is finished
    /// stands, whatever was kept before it; the thread's own is kept where
    /// nothing came of it meanwhile, a legacy level held down included.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_threads_sign_in_finished_after_the_members_own_leaves_it_be() {
        use CapabilityTier::{Admin, Standard};
        for before in [false, true] {
            let keeping = Keeping::new(&format!("thread-meanwhile-{before}"), Standard, Standard, &[]).await;
            if before {
                keeping.save(&keeping.token("at-ended", &["read"]));
            }
            let keeping = keeping.for_a_thread().await;
            at(&keeping.hub.way, Seam::Turn, Meanwhile::Keep(keeping.key.clone(), Box::new(keeping.token("at-the-members", &["read"]))));
            assert_eq!(keeping.keep().await, Err(Rejected::not_allowed(THREAD_SIGNED_IN_REFUSED)), "one kept before: {before}");
            assert_eq!(keeping.access().as_deref(), Some("at-the-members"), "one kept before: {before}");

            // Found good before the thread's return is even finished.
            let good = pill_proto::IntegrationProfileChecked::found(keeping.profile().parse().unwrap(), ProfileAuthState::Ok, None);
            keeping.hub.record.hub("good-again", Command::HubIntegrationProfileChecked(good)).await.unwrap();
            assert_eq!(keeping.keep().await, Err(Rejected::not_allowed(THREAD_SIGNED_IN_REFUSED)));
        }
        for (name, started) in [("same", Standard), ("legacy", Admin)] {
            let keeping = Keeping::new(&format!("thread-kept-{name}"), started, Standard, &[]).await;
            keeping.save(&keeping.token("at-ended", &["read"]));
            let keeping = keeping.for_a_thread().await;
            assert_eq!(keeping.keep().await, Ok(2), "{name}");
            let row = keeping.row().await;
            assert_eq!((row.capability_tier, row.auth_state), (Standard, ProfileAuthState::Ok), "{name}");
            assert_ne!(keeping.access().as_deref(), Some("at-ended"), "{name}");
        }
    }

    /// Where the key store cannot tell what is kept, a thread's sign-in is
    /// neither started nor kept: never taken as there being none to take the
    /// place of. A profile that is gone is told so all the same.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_threads_sign_in_is_refused_where_the_key_store_cannot_tell_what_is_kept() {
        for (name, spoil, mend) in UNTOLD {
            let keeping = Keeping::new(&format!("thread-untold-{name}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
            keeping.save(&keeping.token("at-ended", &["read"]));
            let keeping = keeping.for_a_thread().await;
            let (way, profile, stood) = (&keeping.hub.way, Some(keeping.profile()), keeping.flow.stood);
            let may = |state| may_sign_in(way, Some(state), &keeping.key);
            assert_eq!((may(ProfileAuthState::Expired), stood), (Ok(Some(1)), Some(1)), "{name}");
            assert!(!would_replace(way, profile, &keeping.key, stood).await, "{name}: ended");

            in_keys(&keeping.hub.config.keys_path(), spoil);
            for state in [ProfileAuthState::Expired, ProfileAuthState::Unchecked] {
                assert!(matches!(may(state), Err(Rejected::Failed { .. })), "{name}: {state:?}: {:?}", may(state));
            }
            assert!(would_replace(way, profile, &keeping.key, stood).await, "{name}");
            assert!(would_replace(way, None, &keeping.key, stood).await, "{name}: of no profile");
            assert!(!would_replace(way, Some("ipf_01ARZ3NDEKTSV4RRFFQ69G5F05"), &keeping.key, stood).await, "{name}: gone");
            assert_eq!(keeping.keep().await, Err(Rejected::not_allowed(THREAD_SIGNED_IN_REFUSED)), "{name}");
            in_keys(&keeping.hub.config.keys_path(), mend);

            assert_eq!(keeping.access().as_deref(), Some("at-ended"), "{name}: as it was");
            assert_eq!(keeping.keep().await, Ok(2), "{name}: able to tell again");
        }
    }

    /// Step 4 MC-2: a level the member raises as a thread's narrower sign-in
    /// is kept is never marked signed in with it; the member's own sign-in is
    /// kept under it as before.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_level_raised_as_a_threads_sign_in_is_kept_is_not_signed_in_by_it() {
        use CapabilityTier::{ReadOnly, Standard};
        for seam in [Seam::Turn, Seam::Kept] {
            let keeping = Keeping::new(&format!("thread-raised-{seam:?}"), ReadOnly, ReadOnly, &[]).await.for_a_thread().await;
            keeping.at(seam, json!({ "capability_tier": "standard" }));
            assert_eq!(keeping.keep().await, Err(Rejected::invalid(LEVEL_CHANGED)), "{seam:?}");
            let row = keeping.row().await;
            assert_eq!((row.capability_tier, row.auth_state, keeping.access()), (Standard, ProfileAuthState::Expired, None), "{seam:?}");

            let keeping = Keeping::new(&format!("member-raised-{seam:?}"), ReadOnly, ReadOnly, &[]).await;
            keeping.at(seam, json!({ "capability_tier": "standard" }));
            assert_eq!(keeping.keep().await, Ok(2), "{seam:?}: the member's own");
        }
    }

    /// Step 4 F8: a thread's few sign-ins are counted together, a hosted
    /// server's, a program's own and those it is starting now; one let go,
    /// dropped or refused as it is kept makes room, and one kept is counted
    /// once. Another thread has its own.
    #[test]
    fn a_threads_sign_ins_of_every_kind_are_counted_together() {
        let registry = RemoteMcpOauthRegistry::default();
        let (thread, other): (ThreadId, ThreadId) = (THREAD.parse().unwrap(), "thr_01ARZ3NDEKTSV4RRFFQ69G5F04".parse().unwrap());
        let hosted = |state: &str| Flow { thread: Some(thread.clone()), ..flow(OWNER, state) };
        let full = |registry: &RemoteMcpOauthRegistry| registry.reserve(&thread).err() == Some(thread_full());
        registry.reserve(&thread).unwrap().keep(|| registry.add("rmo_1", hosted("state-1"))).unwrap();
        registry.reserve(&thread).unwrap().keep(|| crate::integrations::oauth_pkce::tests::add_for(&registry.cli, "opk_1", &thread)).unwrap();
        let (third, fourth) = (registry.reserve(&thread).unwrap(), registry.reserve(&thread).unwrap());
        assert!(full(&registry), "two kept, one of each kind, and two being started");
        drop(registry.reserve(&other).expect("another thread's own"));
        drop(third);
        let third = registry.reserve(&thread).expect("one that failed makes room");
        assert!(full(&registry));
        assert!(fourth.keep(|| Err(Rejected::invalid("no room for it"))).is_err());
        third.keep(|| registry.add("rmo_2", hosted("state-2"))).unwrap();
        registry.reserve(&thread).unwrap().keep(|| crate::integrations::oauth_pkce::tests::add_for(&registry.cli, "opk_2", &thread)).unwrap();
        assert!(full(&registry), "two of each kind");
        assert!(registry.starting().is_empty(), "each counted once: as kept");
        registry.remove("rmo_1");
        assert!(!full(&registry), "one called off makes room");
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

    /// A lowering a move overtakes is refused, and the sign-in it let go is
    /// kept again before the hub is copied: never signed out there for a
    /// change that was not made.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sign_in_let_go_for_a_lowering_a_move_overtakes_is_kept_again_first() {
        let keeping = Keeping::new("moving", CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
        keeping.save(&keeping.token("at-broad", &["read", "write"]));
        let (tell, copied) = tokio::sync::oneshot::channel();
        let (record, keys, key) = (keeping.hub.record.clone(), keeping.hub.keys.clone(), keeping.key.clone());
        at(&keeping.hub.way, Seam::Narrow, Meanwhile::Wait(Box::pin(async move {
            assert!(keys.secret(&key).is_none(), "the premise: let go");
            record.freeze(true).await;
            // As the move goes on: closed once nothing is to be put back.
            tokio::spawn(async move {
                keys.closed_for_copy().await;
                let _ = tell.send(keys.secret(&key).is_some());
            });
        })));
        let refused = keeping.change("lower", json!({ "capability_tier": "read_only" }), None).await.unwrap_err();
        assert!(crate::record::is_frozen_out(&refused), "{refused:?}");
        assert!(copied.await.unwrap(), "in the copy");
        assert_eq!(keeping.access().as_deref(), Some("at-broad"));
        keeping.hub.keys.opened_after_copy();
        keeping.hub.record.freeze(false).await;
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

    /// An authorization server that takes revocations, its first `away`
    /// answers `503`.
    #[derive(Default)]
    pub(crate) struct Revokes {
        away: AtomicUsize,
        forms: Mutex<Vec<String>>,
        /// What happens as the second token comes, before it is answered.
        meanwhile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    }

    const REVOKE: &str = "https://auth.example.com/revoke";

    impl crate::remote_mcp::Transport for Revokes {
        async fn send(&self, request: crate::remote_mcp::HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
            if request.url != REVOKE {
                return Ok(crate::remote_mcp::HttpResponse { status: 404, ..Default::default() });
            }
            let nth = {
                let mut forms = self.forms.lock().unwrap();
                forms.push(String::from_utf8(request.body).unwrap());
                forms.len()
            };
            if let Some(meanwhile) = self.meanwhile.lock().unwrap().take_if(|_| nth == 2) {
                meanwhile();
            }
            let away = self.away.try_update(Ordering::SeqCst, Ordering::SeqCst, |left| left.checked_sub(1)).is_ok();
            Ok(crate::remote_mcp::HttpResponse { status: if away { 503 } else { 200 }, ..Default::default() })
        }
    }

    impl Revokes {
        /// What was sent to be revoked, once there are `n` or a while passed.
        pub(crate) async fn sent(&self, n: usize) -> Vec<String> {
            for _ in 0..500 {
                if self.forms.lock().unwrap().len() >= n {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            // One more than expected is told as well.
            tokio::time::sleep(Duration::from_millis(100)).await;
            self.forms.lock().unwrap().clone()
        }
    }

    /// The form that revokes `token` as [`registered_before`]'s public client.
    fn revoking(token: &str, hint: &str) -> String {
        format!("token={token}&token_type_hint={hint}&client_id=kept-client")
    }

    /// Every way a hosted server's sign-in is let go revokes both its tokens
    /// where its server said to: its integration disconnected, its profile
    /// removed, its level lowered, or put back as its profile was removed. One
    /// kept again is not, nor one whose server named nowhere to.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hosted_sign_in_let_go_is_revoked_at_its_server() {
        for case in ["disconnected", "removed", "lowered", "put-back-removed", "put-back", "unnamed"] {
            let keeping = Keeping::new(&format!("revoked-{case}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
            let vendor = Arc::new(Revokes::default());
            keeping.hub.way.remote_mcp_oauth.set_transport(vendor.clone());
            let endpoint = (case != "unnamed").then(|| REVOKE.to_owned());
            keeping.save(&RemoteMcpTokens { refresh_token: Some("rt-kept".into()), revocation_endpoint: endpoint, ..keeping.token("at-kept", &["read", "write"]) });
            let me = Actor::Member { member: keeping.flow.member.clone() };
            match case {
                "disconnected" => {
                    keeping.hub.way.apply(pill_proto::Envelope::new("disconnect", me, keeping.disconnection().await)).await.unwrap();
                }
                "removed" | "unnamed" => {
                    keeping.hub.way.apply(pill_proto::Envelope::new("remove", me, keeping.removal())).await.unwrap();
                }
                "lowered" => {
                    keeping.change("lower", json!({ "capability_tier": "read_only" }), None).await.unwrap();
                }
                _ => {
                    let rev = keeping.row().await.rev;
                    keeping.at(Seam::Narrow, json!({ "name": "Operations" }));
                    if case == "put-back-removed" {
                        at(&keeping.hub.way, Seam::PutBack, Meanwhile::Change(Box::new(keeping.removal())));
                    }
                    assert!(keeping.change("lower", json!({ "capability_tier": "read_only" }), Some(rev)).await.is_err());
                }
            }
            let expected = if matches!(case, "put-back" | "unnamed") { vec![] } else { vec![revoking("rt-kept", "refresh_token"), revoking("at-kept", "access_token")] };
            assert_eq!(vendor.sent(expected.len()).await, expected, "{case}");
            assert_eq!(keeping.access().as_deref(), (case == "put-back").then_some("at-kept"), "{case}");
        }
    }

    pub(crate) const AS_KEPT: (&str, &str) = ("kept-client", "https://auth.example.com");

    /// A hosted sign-in by the client `by`, at the issuer `by`, revoked at
    /// [`REVOKE`].
    pub(crate) fn revocable(name: &str, by: (&str, &str)) -> RemoteMcpTokens {
        RemoteMcpTokens { access_token: format!("at-{name}"), refresh_token: Some(format!("rt-{name}")), client_id: by.0.into(), issuer: by.1.into(), revocation_endpoint: Some(REVOKE.into()), ..registered_before("https://hub.tail/oauth/remote-mcp/callback") }
    }

    pub(crate) fn both(name: &str) -> Vec<String> {
        vec![revoking(&format!("rt-{name}"), "refresh_token"), revoking(&format!("at-{name}"), "access_token")]
    }

    fn sorted(mut forms: Vec<String>) -> Vec<String> {
        forms.sort();
        forms
    }

    /// [`oauth_broker::kept_to`], with nothing passed over.
    fn kept_to(way: &WayIn, gone: &RemoteMcpTokens) -> Option<oauth_broker::KeptTo> {
        oauth_broker::kept_to(way, gone, &PassedOver::default())
    }

    /// [`oauth_broker::revoke`], with nothing passed over.
    async fn revoke(way: &WayIn, tokens: &RemoteMcpTokens, there: Option<&oauth_broker::KeptTo>, tries: &[Duration]) -> Result<(), String> {
        oauth_broker::revoke(way, tokens, there, &PassedOver::default(), tries, false).await
    }

    /// A refused lowering keeps a sign-in again as its profile is removed, or
    /// its integration disconnected: just before the removal lets go of what
    /// is kept, which finds it, or once it has, and the lowering finds the
    /// profile gone. Either way it is let go, and revoked once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_sign_in_put_back_around_its_removal_is_always_revoked() {
        for (how, found) in [("removed", true), ("removed", false), ("disconnected", true), ("disconnected", false)] {
            let name = format!("{how}-{}", if found { "found" } else { "missed" });
            let keeping = Keeping::new(&format!("around-{name}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
            let way = keeping.hub.way.clone();
            let vendor = Arc::new(Revokes::default());
            way.remote_mcp_oauth.set_transport(vendor.clone());
            keeping.save(&revocable("kept", AS_KEPT));
            let me = Actor::Member { member: keeping.flow.member.clone() };
            let removal = if how == "removed" { keeping.removal() } else { keeping.disconnection().await };

            // Refused for its revision, and about to keep it again.
            let mut lower = pill_proto::Envelope::new("lower", me.clone(), update(keeping.profile(), json!({ "capability_tier": "read_only" })));
            lower.expect = vec![pill_proto::Expect { row: pill_proto::RowRef::new(pill_proto::RowKind::IntegrationProfile, keeping.profile()), rev: keeping.row().await.rev }];
            keeping.at(Seam::Narrow, json!({ "name": "Operations" }));
            let ((reached, about_to), (go_on, told)) = (tokio::sync::oneshot::channel(), tokio::sync::oneshot::channel::<()>());
            at(&way, Seam::PutBack, Meanwhile::Wait(Box::pin(async move {
                reached.send(()).unwrap();
                told.await.unwrap();
            })));
            // Kept again, its profile not looked for yet.
            let ((kept, again), (look, may_look)) = (std::sync::mpsc::channel(), tokio::sync::oneshot::channel::<()>());
            at(&way, Seam::Back, Meanwhile::Wait(Box::pin(async move {
                kept.send(()).unwrap();
                may_look.await.unwrap();
            })));
            let lowering = tokio::spawn({
                let way = way.clone();
                async move { way.apply(lower).await }
            });
            soon(about_to, &name).await.unwrap();
            assert_eq!(keeping.access(), None, "{name}: out for a moment");

            let go_on = if found {
                at(&way, Seam::Forget, Meanwhile::Do(Box::new(move |_| {
                    go_on.send(()).unwrap();
                    tokio::task::block_in_place(|| again.recv_timeout(Duration::from_secs(30))).expect("kept again");
                })));
                None
            } else {
                Some(go_on)
            };
            let done = way.apply(pill_proto::Envelope::new("remove", me, removal)).await.unwrap();
            assert!(matches!(done.output, Output::Done), "{name}: {:?}", done.output);
            assert_eq!(keeping.access(), None, "{name}: let go");
            // The removal's own to revoke where it found it, and no one's yet
            // where there was none.
            let expected = if found { both("kept") } else { vec![] };
            assert_eq!(vendor.sent(expected.len()).await, expected, "{name}: by its removal");
            if let Some(go_on) = go_on {
                go_on.send(()).unwrap();
            }
            look.send(()).unwrap();
            let said = soon(lowering, &name).await.unwrap();
            assert!(matches!(said, Err(Rejected::Expect { .. })), "{name}: {said:?}");
            assert_eq!(vendor.sent(2).await, both("kept"), "{name}: once");
            assert_eq!(keeping.access(), None, "{name}: none left under a profile that is gone");
            assert!(way.remote_mcp_oauth.aside().is_empty(), "{name}");
        }
    }

    /// A sign-in kept again once its removed profile's removal let go of what
    /// was kept, and renewed (in no turn) before the lowering looks for the
    /// profile: none is left under a profile that is gone, and both are
    /// revoked, a token they share once. One that does not read by then goes
    /// too, and the one kept again is revoked all the same.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sign_in_renewed_as_it_is_put_back_goes_with_its_removed_profile() {
        for case in ["rotated", "access-alone", "unread"] {
            let keeping = Keeping::new(&format!("renewed-back-{case}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
            let way = keeping.hub.way.clone();
            let vendor = Arc::new(Revokes::default());
            way.remote_mcp_oauth.set_transport(vendor.clone());
            let kept = revocable("kept", AS_KEPT);
            keeping.save(&kept);
            // Refused for its revision, and its profile removed while out.
            let rev = keeping.row().await.rev;
            keeping.at(Seam::Narrow, json!({ "name": "Operations" }));
            let remove = pill_proto::Envelope::new("remove", Actor::Member { member: keeping.flow.member.clone() }, keeping.removal());
            at(&way, Seam::PutBack, {
                let way = way.clone();
                Meanwhile::Wait(Box::pin(async move {
                    way.apply(remove).await.unwrap();
                }))
            });
            // What a renewal keeps, over the very version put back.
            let renewed = match case {
                "rotated" => revocable("renewed", AS_KEPT),
                _ => RemoteMcpTokens { access_token: "at-renewed".into(), ..kept.clone() },
            };
            let (over, over_it) = (Arc::new(AtomicUsize::new(0)), keeping.key.clone());
            at(&way, Seam::Back, {
                let over = over.clone();
                Meanwhile::Do(Box::new(move |way| {
                    let store = RemoteMcpTokenStore::new(way.keys.clone());
                    let (back, version) = store.load(&over_it).expect("kept again");
                    assert_eq!(back.access_token, "at-kept");
                    if case == "unread" {
                        way.keys.put_hub_secret(&over_it, "{", 1).unwrap();
                    } else {
                        assert!(store.save_if(&over_it, &renewed, version, 1).unwrap().is_some());
                    }
                    over.fetch_add(1, Ordering::SeqCst);
                }))
            });
            let said = keeping.change("lower", json!({ "capability_tier": "read_only" }), Some(rev)).await;
            assert!(matches!(said, Err(Rejected::Expect { .. })), "{case}: {said:?}");
            assert_eq!(over.load(Ordering::SeqCst), 1, "{case}: written over as it was put back");
            assert!(!keeping.signed_in(), "{case}: none left under a profile that is gone");
            let expected = match case {
                "rotated" => [both("kept"), both("renewed")].concat(),
                "access-alone" => [both("kept"), vec![revoking("at-renewed", "access_token")]].concat(),
                _ => both("kept"),
            };
            assert_eq!(sorted(vendor.sent(expected.len()).await), sorted(expected), "{case}");
        }
    }

    /// What is let go with its profile is told to its caller, to be revoked:
    /// not one that does not read, which goes all the same, nor does one that
    /// cannot be let go keep the others, or itself, from being revoked. Another
    /// that stays, by the same client at the same server, does.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn sign_ins_forgotten_are_told_whatever_became_of_another() {
        for beside in [false, true] {
            let keeping = Keeping::new(&format!("forgotten-{beside}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
            let way = &keeping.hub.way;
            let vendor = Arc::new(Revokes::default());
            way.remote_mcp_oauth.set_transport(vendor.clone());
            let store = RemoteMcpTokenStore::new(keeping.hub.keys.clone());
            if beside {
                keeping.save(&revocable("beside", AS_KEPT));
            }
            let keys: Vec<String> = ["unread", "stuck", "good", "none"].iter().map(|name| crate::remote_mcp::token_key("intercom", Some(name))).collect();
            for (key, name) in keys.iter().zip(["unread", "stuck", "good"]) {
                store.save(key, &revocable(name, AS_KEPT), 1).unwrap();
            }
            let raw = rusqlite::Connection::open(keeping.hub.config.keys_path()).unwrap();
            raw.busy_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(raw.execute("UPDATE secret SET value = substr(value, 1, 20) WHERE name = ?1", [&keys[0]]).unwrap(), 1);
            raw.execute_batch(&never_let_go(&keys[1])).unwrap();

            let LetGo { gone, past, all } = let_go(way, &keys, false);
            assert_eq!(gone.iter().map(|tokens| tokens.access_token.as_str()).collect::<Vec<_>>(), ["at-stuck", "at-good"]);
            assert!(!all, "one is kept still");
            assert_eq!(keys.iter().map(|key| store.holds(key)).collect::<Vec<_>>(), [false, true, false, false]);

            oauth_broker::spawn_revokes_past(way, gone, past);
            let expected = if beside { vec![] } else { [both("stuck"), both("good")].concat() };
            assert_eq!(sorted(vendor.sent(expected.len()).await), sorted(expected), "beside another: {beside}");
        }
    }

    /// What is passed over is no more than was let go: a sign-in that could
    /// not be, until its key is signed in anew, and whatever is under a removed
    /// profile's key, kept again there for a moment or out of the key store. A
    /// new one under the integration's default key, or any other profile's,
    /// calls a later try off.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_is_passed_over_never_hides_a_sign_in_that_stays() {
        for (name, tries) in [("none", 2), ("removed", 2), ("default", 1), ("another", 1)] {
            let keeping = Keeping::new(&format!("past-{name}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
            let way = &keeping.hub.way;
            let store = RemoteMcpTokenStore::new(keeping.hub.keys.clone());
            let default = crate::remote_mcp::token_key("intercom", None);
            let another = crate::remote_mcp::token_key("intercom", Some("ipf_01ARZ3NDEKTSV4RRFFQ69G5F05"));
            // Let go with its connection, and kept still.
            let old = revocable("old", AS_KEPT);
            store.save(&default, &old, 1).unwrap();
            let mut past = PassedOver::default();
            past.stuck(&default, &old);
            past.removed(&[keeping.key.clone(), default.clone()]);

            let lands = match name {
                "removed" => Some(keeping.key.clone()),
                "default" => Some(default),
                "another" => Some(another.clone()),
                _ => None,
            };
            let meanwhile = lands.map(|key| -> Box<dyn FnOnce() + Send> {
                let store = store.clone();
                Box::new(move || {
                    store.save(&key, &revocable("new", AS_KEPT), 1).unwrap();
                })
            });
            let vendor = Arc::new(Revokes { away: AtomicUsize::new(2), meanwhile: Mutex::new(meanwhile), ..Revokes::default() });
            way.remote_mcp_oauth.set_transport(vendor.clone());
            let there = oauth_broker::kept_to(way, &old, &past);
            assert_eq!(there, Some(Default::default()), "{name}");
            let said = oauth_broker::revoke(way, &old, there.as_ref(), &past, &[Duration::ZERO; 2], false).await;
            assert_eq!(said.is_ok(), tries == 2, "{name}: {said:?}");
            assert_eq!(*vendor.forms.lock().unwrap(), vec![both("old"); tries].concat(), "{name}");

            // Out of the key store and not read: only another's could be anyone's.
            if name == "none" {
                for (key, told) in [(&keeping.key, Some(Default::default())), (&another, None)] {
                    way.remote_mcp_oauth.aside().insert(key.clone(), None);
                    assert_eq!(oauth_broker::kept_to(way, &old, &past), told, "{key}");
                    way.remote_mcp_oauth.aside().remove(key);
                }
            }
        }
    }

    /// Two profiles of one integration signed in by one client at one server,
    /// as `first` ([`Keeping`]'s own) and `second`, about to be disconnected
    /// together; and a `third` by that client there, of another integration.
    struct Together {
        keeping: Keeping,
        vendor: Arc<Revokes>,
        store: RemoteMcpTokenStore,
        second: String,
        third: String,
        disconnect: pill_proto::Envelope,
    }

    /// `third`: "live", a profile's the record has; "unrecorded", one it never
    /// had; "alone", not signed in.
    async fn together(name: &str, third: &str) -> Together {
        let keeping = Keeping::new(&format!("together-{name}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
        let vendor = Arc::new(Revokes::default());
        keeping.hub.way.remote_mcp_oauth.set_transport(vendor.clone());
        let second = another_profile(&keeping.hub.way, &keeping.flow.member, "intercom").await;
        let store = RemoteMcpTokenStore::new(keeping.hub.keys.clone());
        keeping.save(&revocable("first", AS_KEPT));
        store.save(&second, &revocable("second", AS_KEPT), 1).unwrap();
        let beside = if third == "live" { another_profile(&keeping.hub.way, &keeping.flow.member, "better-stack").await } else { crate::remote_mcp::token_key("better-stack", Some("ipf_01ARZ3NDEKTSV4RRFFQ69G5F05")) };
        if third != "alone" {
            store.save(&beside, &revocable("third", AS_KEPT), 1).unwrap();
        }
        let disconnect = pill_proto::Envelope::new("disconnect", Actor::Member { member: keeping.flow.member.clone() }, keeping.disconnection().await);
        Together { keeping, vendor, store, second, third: beside, disconnect }
    }

    /// The sign-in key of a profile added to `integration`, connected first
    /// where it is not.
    pub(crate) async fn another_profile(way: &WayIn, member: &MemberId, integration: &str) -> String {
        let record = &way.record;
        let mut commands = vec![json!({ "name": "integration.profile_add", "args": { "integration_id": integration, "name": "Home", "slug": "home", "capability_tier": "standard", "fields": {} } })];
        let connections = record.read(|store| store.all::<IntegrationConnectionRow>()).await.unwrap();
        if !connections.iter().any(|row| row.integration_id == integration) {
            commands.insert(0, json!({ "name": "integration.connect", "args": { "integration_id": integration } }));
        }
        for command in commands {
            let me = Actor::Member { member: member.clone() };
            record.apply(pill_proto::Envelope::new(way.command_id("another", integration), me, serde_json::from_value::<Command>(command).unwrap())).await.unwrap();
        }
        let row = record.read(|store| store.all::<IntegrationProfileRow>()).await.unwrap().into_iter().find(|row| row.integration_id == integration && row.slug == "home").unwrap();
        crate::remote_mcp::token_key(integration, Some(row.id.as_str()))
    }

    /// The profile whose sign-in is under `key` removed, straight to the
    /// record: what is kept there is so still, its removal about to let go of
    /// it, or not able to.
    pub(crate) async fn removed_alone(way: &WayIn, member: &MemberId, key: &str) {
        let (_, id) = oauth_pkce::of_key(key).unwrap();
        let remove = json!({ "name": "integration.profile_remove", "args": { "profile": id } });
        let me = Actor::Member { member: member.clone() };
        way.record.apply(pill_proto::Envelope::new(format!("remove-{id}"), me, serde_json::from_value::<Command>(remove).unwrap())).await.unwrap();
    }

    /// `integration` disconnected, straight to the record, as
    /// [`removed_alone`] removes a profile.
    async fn disconnected_alone(way: &WayIn, member: &MemberId, integration: &str) {
        let rows = way.record.read(|store| store.all::<IntegrationConnectionRow>()).await.unwrap();
        let connection = &rows.iter().find(|row| row.integration_id == integration).unwrap().id;
        let disconnect = json!({ "name": "integration.disconnect", "args": { "connection": connection } });
        let me = Actor::Member { member: member.clone() };
        way.record.apply(pill_proto::Envelope::new(format!("disconnect-{connection}"), me, serde_json::from_value::<Command>(disconnect).unwrap())).await.unwrap();
    }

    /// `integration` connected, a profile of it added, and disconnected again:
    /// whatever is kept under its own key was left there.
    pub(crate) async fn connected_before(way: &WayIn, member: &MemberId, integration: &str) {
        another_profile(way, member, integration).await;
        disconnected_alone(way, member, integration).await;
    }

    /// What happens as the hub started next at a data folder is about to let
    /// anything in ([`listens`]).
    type AsItListens = (PathBuf, Box<dyn FnOnce(&WayIn) + Send>);

    static AS_IT_LISTENS: Mutex<Vec<AsItListens>> = Mutex::new(Vec::new());

    /// `what` happens as the hub started next at `data` is about to listen, as
    /// what comes in first would have it.
    pub(crate) fn as_it_listens(data: &std::path::Path, what: impl FnOnce(&WayIn) + Send + 'static) {
        AS_IT_LISTENS.lock().unwrap().push((data.to_owned(), Box::new(what)));
    }

    /// A hub starting has read all it reads before it listens.
    pub(crate) fn listens(way: &WayIn) {
        let next = {
            let mut waiting = AS_IT_LISTENS.lock().unwrap();
            waiting.iter().position(|(data, _)| *data == way.data).map(|at| waiting.remove(at).1)
        };
        if let Some(what) = next {
            what(way);
        }
    }

    /// `sql`, straight to the key store at `path`.
    pub(crate) fn in_keys(path: &std::path::Path, sql: &str) {
        let raw = rusqlite::Connection::open(path).unwrap();
        raw.busy_timeout(Duration::from_secs(10)).unwrap();
        raw.execute_batch(sql).unwrap();
    }

    /// `sql`, a change of one row, straight to the store at `path`: never of
    /// none, which would leave its test nothing to say, nor of more.
    pub(crate) fn in_one_row(path: &std::path::Path, sql: &str) {
        let raw = rusqlite::Connection::open(path).unwrap();
        raw.busy_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(raw.execute(sql, []).unwrap(), 1, "{sql}");
    }

    /// How the key store is made unable to tell what is kept, by name, and
    /// able to again.
    const UNTOLD: [(&str, &str, &str); 2] = [("away", "ALTER TABLE secret RENAME TO secret_away", "ALTER TABLE secret_away RENAME TO secret"), ("version", "UPDATE secret SET version = 'x' || version", "UPDATE secret SET version = CAST(substr(version, 2) AS INTEGER)")];

    /// What keeps the secret under `key` from being let go from then on.
    pub(crate) fn never_let_go(key: &str) -> String {
        format!("CREATE TRIGGER stuck BEFORE DELETE ON secret WHEN OLD.name = '{key}' BEGIN SELECT RAISE(ABORT, 'stuck'); END")
    }

    /// An integration disconnected with two profiles signed in by one client at
    /// one server, one of them out for a moment to a lowering: the other is
    /// revoked at once, not held back by the one that goes with it, and that
    /// one by its lowering, however it ends. One out that does not read holds
    /// nothing back either. A third that stays holds both back.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn profiles_disconnected_together_never_hold_each_others_sign_in_back() {
        for (case, beside) in [("lowered", false), ("lowered", true), ("put-back", false), ("put-back", true), ("unread", false), ("unread", true)] {
            let name = format!("{case}-{beside}");
            let Together { keeping, vendor, store, second, third, disconnect } = together(&name, if beside { "live" } else { "alone" }).await;
            let way = keeping.hub.way.clone();
            if case == "unread" {
                way.keys.put_hub_secret(&keeping.key, "{", 1).unwrap();
            }

            let rev = keeping.row().await.rev;
            let seam = if case == "put-back" { Seam::PutBack } else { Seam::Narrow };
            if case == "put-back" {
                // Refused for its revision, so about to be kept again.
                keeping.at(Seam::Narrow, json!({ "name": "Operations" }));
            }
            let by_disconnect = if beside { vec![] } else { both("second") };
            let disconnected = Arc::new(AtomicUsize::new(0));
            at(&way, seam, {
                let (way, first, vendor, expected, name, disconnected) = (way.clone(), keeping.key.clone(), vendor.clone(), by_disconnect.clone(), name.clone(), disconnected.clone());
                Meanwhile::Wait(Box::pin(async move {
                    let out = || way.remote_mcp_oauth.aside().contains_key(&first);
                    assert!(out(), "{name}: out for a moment");
                    let done = way.apply(disconnect).await.unwrap();
                    assert!(matches!(done.output, Output::Done), "{name}: {:?}", done.output);
                    assert_eq!(vendor.sent(expected.len()).await, expected, "{name}: by the disconnect");
                    assert!(out(), "{name}: out still");
                    disconnected.fetch_add(1, Ordering::SeqCst);
                }))
            });
            let said = keeping.change("lower", json!({ "capability_tier": "read_only" }), Some(rev)).await;
            assert!(said.is_err(), "{name}: {said:?}");
            assert_eq!(disconnected.load(Ordering::SeqCst), 1, "{name}");

            let by_lowering = if beside || case == "unread" { vec![] } else { both("first") };
            let expected = [by_disconnect, by_lowering].concat();
            assert_eq!(vendor.sent(expected.len()).await, expected, "{name}: each once");
            assert_eq!([&keeping.key, &second, &third].map(|key| store.holds(key)), [false, false, beside], "{name}");
            assert!(way.remote_mcp_oauth.aside().is_empty(), "{name}");
        }
    }

    /// The same, the lowering told its profile is gone (by the change, or once
    /// it was kept again) while the other's sign-in is there still: the
    /// disconnect made and about to let go of both ("paused"), or done and not
    /// able to let go of the other ("stuck"). The lowering's is revoked at
    /// once, and the other by the disconnect. A third that stays, whether the
    /// record knows its profile or never did, holds both back.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_lowering_is_never_held_back_by_what_was_removed_with_its_profile() {
        let cases = ["lowered", "put-back"].into_iter().flat_map(|path| ["paused", "stuck"].map(|other| (path, other)));
        for ((path, other), third) in cases.flat_map(|case| ["alone", "live", "unrecorded"].map(|third| (case, third))) {
            let name = format!("{path}-{other}-{third}");
            let Together { keeping, vendor, store, second, third: beside, disconnect } = together(&name, third).await;
            let way = keeping.hub.way.clone();
            let alone = third == "alone";
            let rev = keeping.row().await.rev;
            if path == "put-back" {
                // Refused for its revision, so about to be kept again.
                keeping.at(Seam::Narrow, json!({ "name": "Operations" }));
            }
            let ((reached, about_to), (go_on, may_go)) = (tokio::sync::oneshot::channel(), std::sync::mpsc::channel::<()>());
            if other == "paused" {
                at(&way, Seam::Forget, Meanwhile::Do(Box::new(move |_| {
                    reached.send(()).unwrap();
                    tokio::task::block_in_place(|| may_go.recv_timeout(Duration::from_secs(30))).expect("told to go on");
                })));
            } else {
                in_keys(&keeping.hub.config.keys_path(), &never_let_go(&second));
            }
            let (started, disconnecting) = tokio::sync::oneshot::channel();
            at(&way, if path == "put-back" { Seam::PutBack } else { Seam::Narrow }, {
                let (way, first, vendor, name) = (way.clone(), keeping.key.clone(), vendor.clone(), name.clone());
                Meanwhile::Wait(Box::pin(async move {
                    assert!(way.remote_mcp_oauth.aside().contains_key(&first), "{name}: out for a moment");
                    let mut disconnecting = tokio::spawn({
                        let way = way.clone();
                        async move { way.apply(disconnect).await }
                    });
                    if other == "paused" {
                        soon(about_to, &name).await.unwrap();
                    } else {
                        let done = soon(&mut disconnecting, &name).await.unwrap();
                        disconnecting = tokio::spawn(async move { done });
                        let expected = if alone { both("second") } else { vec![] };
                        assert_eq!(vendor.sent(expected.len()).await, expected, "{name}: by the disconnect");
                    }
                    started.send(disconnecting).unwrap();
                }))
            });
            let said = keeping.change("lower", json!({ "capability_tier": "read_only" }), Some(rev)).await;
            assert!(said.is_err(), "{name}: {said:?}");
            assert!(store.holds(&second), "{name}: there still");
            if other == "paused" {
                let expected = if alone { both("first") } else { vec![] };
                assert_eq!(vendor.sent(expected.len()).await, expected, "{name}: by the lowering, before the disconnect let any go");
                go_on.send(()).unwrap();
            }
            let done = soon(disconnecting.await.unwrap(), &name).await.unwrap().unwrap();
            assert!(matches!(done.output, Output::Done), "{name}: {:?}", done.output);

            let expected = if alone { [both("first"), both("second")].concat() } else { vec![] };
            assert_eq!(sorted(vendor.sent(expected.len()).await), sorted(expected), "{name}: each once");
            assert_eq!([&keeping.key, &second, &beside].map(|key| store.holds(key)), [false, other == "stuck", !alone], "{name}");
            assert!(way.remote_mcp_oauth.aside().is_empty(), "{name}");
        }
    }

    /// The same, the lowering's kept again in the key store as the disconnect
    /// goes on: before it lets go of what is there ("found"), so both are its
    /// to revoke; or once it has, and before it looks at what else is kept
    /// ("missed"), so the other's is its own and this one the lowering's.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_sign_in_kept_again_as_its_integration_goes_holds_no_other_back() {
        for (how, third) in ["found", "missed"].into_iter().flat_map(|how| ["alone", "live"].map(|third| (how, third))) {
            let name = format!("again-{how}-{third}");
            let Together { keeping, vendor, store, second, third: beside, disconnect } = together(&name, third).await;
            let way = keeping.hub.way.clone();
            let alone = third == "alone";
            let rev = keeping.row().await.rev;
            keeping.at(Seam::Narrow, json!({ "name": "Operations" }));
            let ((reached, about_to), (kept, again)) = (tokio::sync::oneshot::channel(), std::sync::mpsc::channel::<()>());
            at(&way, if how == "found" { Seam::Forget } else { Seam::Gone }, Meanwhile::Do(Box::new(move |_| {
                reached.send(()).unwrap();
                tokio::task::block_in_place(|| again.recv_timeout(Duration::from_secs(30))).expect("kept again");
            })));
            let (started, disconnecting) = tokio::sync::oneshot::channel();
            at(&way, Seam::PutBack, {
                let (way, name) = (way.clone(), name.clone());
                Meanwhile::Wait(Box::pin(async move {
                    started.send(tokio::spawn({
                        let way = way.clone();
                        async move { way.apply(disconnect).await }
                    })).unwrap();
                    soon(about_to, &name).await.unwrap();
                }))
            });
            let by_disconnect = match (alone, how) {
                (false, _) => vec![],
                (true, "found") => [both("first"), both("second")].concat(),
                (true, _) => both("second"),
            };
            let looked = Arc::new(AtomicUsize::new(0));
            at(&way, Seam::Back, {
                let (store, first, vendor, expected, name, looked) = (store.clone(), keeping.key.clone(), vendor.clone(), by_disconnect.clone(), name.clone(), looked.clone());
                Meanwhile::Wait(Box::pin(async move {
                    assert!(store.holds(&first), "{name}: kept again");
                    kept.send(()).unwrap();
                    let done = soon(disconnecting.await.unwrap(), &name).await.unwrap().unwrap();
                    assert!(matches!(done.output, Output::Done), "{name}: {:?}", done.output);
                    assert_eq!(sorted(vendor.sent(expected.len()).await), sorted(expected), "{name}: by the disconnect");
                    assert_eq!(store.holds(&first), how == "missed", "{name}");
                    looked.fetch_add(1, Ordering::SeqCst);
                }))
            });
            let said = keeping.change("lower", json!({ "capability_tier": "read_only" }), Some(rev)).await;
            assert!(matches!(said, Err(Rejected::Expect { .. })), "{name}: {said:?}");
            assert_eq!(looked.load(Ordering::SeqCst), 1, "{name}");

            let expected = if alone { [both("first"), both("second")].concat() } else { vec![] };
            assert_eq!(sorted(vendor.sent(expected.len()).await), sorted(expected), "{name}: each once");
            assert_eq!([&keeping.key, &second, &beside].map(|key| store.holds(key)), [false, false, !alone], "{name}");
        }
    }

    /// Kept again under a profile just removed, a sign-in the key store will
    /// not let go ("stuck", or "renewed" over as well) is revoked all the same,
    /// and so is one it cannot be asked for ("unseen"): never taken as let go
    /// by its removal. Another that stays holds a hosted server's back.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sign_in_put_back_that_will_not_go_is_revoked_all_the_same() {
        for (case, beside) in [("stuck", false), ("stuck", true), ("renewed", false), ("unseen", false)] {
            let name = format!("{case}-{beside}");
            let keeping = Keeping::new(&format!("put-back-{name}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
            let way = keeping.hub.way.clone();
            let vendor = Arc::new(Revokes::default());
            way.remote_mcp_oauth.set_transport(vendor.clone());
            // A company's is revoked whatever else is kept, or cannot be read.
            let company = oauth_broker::Confidential { revoke_url: Some(REVOKE.into()), env: "production".into(), ..Default::default() };
            keeping.save(&RemoteMcpTokens { confidential: (case == "unseen").then_some(company), ..revocable("kept", AS_KEPT) });
            let store = RemoteMcpTokenStore::new(keeping.hub.keys.clone());
            if beside {
                store.save(&another_profile(&way, &keeping.flow.member, "better-stack").await, &revocable("beside", AS_KEPT), 1).unwrap();
            }
            let rev = keeping.row().await.rev;
            keeping.at(Seam::Narrow, json!({ "name": "Operations" }));
            let remove = pill_proto::Envelope::new("remove", Actor::Member { member: keeping.flow.member.clone() }, keeping.removal());
            at(&way, Seam::PutBack, {
                let way = way.clone();
                Meanwhile::Wait(Box::pin(async move {
                    way.apply(remove).await.unwrap();
                }))
            });
            let (keys_path, key) = (keeping.hub.config.keys_path(), keeping.key.clone());
            at(&way, Seam::Back, Meanwhile::Do(Box::new(move |way| {
                let store = RemoteMcpTokenStore::new(way.keys.clone());
                if case == "renewed" {
                    let (_, version) = store.load(&key).expect("kept again");
                    assert!(store.save_if(&key, &revocable("renewed", AS_KEPT), version, 1).unwrap().is_some());
                }
                let sql = if case == "unseen" { "ALTER TABLE secret RENAME TO secret_away".to_owned() } else { never_let_go(&key) };
                in_keys(&keys_path, &sql);
            })));
            let said = keeping.change("lower", json!({ "capability_tier": "read_only" }), Some(rev)).await;
            assert!(matches!(said, Err(Rejected::Expect { .. })), "{name}: {said:?}");
            let expected = match (case, beside) {
                (_, true) => vec![],
                ("renewed", _) => [both("kept"), both("renewed")].concat(),
                ("unseen", _) => vec![json!({ "token": "rt-kept" }).to_string()],
                _ => both("kept"),
            };
            assert_eq!(sorted(vendor.sent(expected.len()).await), sorted(expected), "{name}");
            if case == "unseen" {
                in_keys(&keeping.hub.config.keys_path(), "ALTER TABLE secret_away RENAME TO secret");
            }
            assert!(store.holds(&keeping.key), "{name}: there still");
        }
    }

    /// The same, though the removed profiles cannot be told (the record fails
    /// to read one of those signed in): the one that would not go never holds
    /// itself back, and another that stays still does.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sign_in_that_will_not_go_never_holds_itself_back_where_the_record_does_not_read() {
        for beside in [false, true] {
            let keeping = Keeping::new(&format!("stuck-unread-{beside}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
            let way = keeping.hub.way.clone();
            let vendor = Arc::new(Revokes::default());
            way.remote_mcp_oauth.set_transport(vendor.clone());
            let store = RemoteMcpTokenStore::new(keeping.hub.keys.clone());
            keeping.save(&revocable("kept", AS_KEPT));
            // By another client, so it holds nothing back itself.
            let unread = another_profile(&way, &keeping.flow.member, "intercom").await;
            store.save(&unread, &revocable("unread", ("other-client", AS_KEPT.1)), 1).unwrap();
            if beside {
                store.save(&another_profile(&way, &keeping.flow.member, "better-stack").await, &revocable("beside", AS_KEPT), 1).unwrap();
            }
            let rev = keeping.row().await.rev;
            keeping.at(Seam::Narrow, json!({ "name": "Operations" }));
            at(&way, Seam::PutBack, Meanwhile::Change(Box::new(keeping.removal())));
            let (keys_path, record_path, key) = (keeping.hub.config.keys_path(), keeping.hub.config.record_path(), keeping.key.clone());
            let (_, id) = oauth_pkce::of_key(&unread).unwrap();
            at(&way, Seam::Back, Meanwhile::Do(Box::new(move |_| {
                in_keys(&keys_path, &never_let_go(&key));
                in_keys(&record_path, &format!("UPDATE r_integration_profile SET body = '~' || body WHERE id = '{id}'"));
            })));
            let said = keeping.change("lower", json!({ "capability_tier": "read_only" }), Some(rev)).await;
            assert!(matches!(said, Err(Rejected::Expect { .. })), "beside another: {beside}: {said:?}");
            let expected = if beside { vec![] } else { both("kept") };
            assert_eq!(vendor.sent(expected.len()).await, expected, "beside another: {beside}");

            assert!(store.holds(&keeping.key), "there still");
            let past = removed_profiles_past(&way).await;
            let told = oauth_broker::kept_to(&way, &revocable("old", AS_KEPT), &past).unwrap().len();
            assert_eq!(told, 1 + usize::from(beside), "no removed profile was told: its own sign-in is, but for being stuck");
        }
    }

    /// A lowering the key store cannot tell a sign-in to is refused, its level
    /// and its sign-in left as they were: never taken as having none to let go,
    /// which would leave the broader one under the lower level. Nor is one
    /// forgotten then said to be gone.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_lowering_is_refused_where_the_key_store_cannot_tell_what_is_kept() {
        for (name, spoil, mend) in UNTOLD {
            let keeping = Keeping::new(&format!("untold-{name}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
            let way = &keeping.hub.way;
            let vendor = Arc::new(Revokes::default());
            way.remote_mcp_oauth.set_transport(vendor.clone());
            keeping.save(&revocable("kept", AS_KEPT));
            let before = keeping.row().await;
            let keys_path = keeping.hub.config.keys_path();

            in_keys(&keys_path, spoil);
            let store = RemoteMcpTokenStore::new(keeping.hub.keys.clone());
            assert!(set_aside(way, &store, &keeping.key).is_err(), "{name}");
            let said = keeping.change("lower", json!({ "capability_tier": "read_only" }), None).await;
            assert!(matches!(&said, Err(Rejected::Failed { error }) if error.contains("its level was not lowered")), "{name}: {said:?}");
            let LetGo { gone, all, .. } = let_go(way, std::slice::from_ref(&keeping.key), false);
            assert!(gone.is_empty() && !all, "{name}: not known to be gone");
            in_keys(&keys_path, mend);

            let row = keeping.row().await;
            assert_eq!((row.capability_tier, row.auth_state, row.rev), (CapabilityTier::Standard, before.auth_state, before.rev), "{name}");
            assert_eq!(keeping.access().as_deref(), Some("at-kept"), "{name}");
            assert!(way.remote_mcp_oauth.aside().is_empty(), "{name}");
            assert!(vendor.sent(0).await.is_empty(), "{name}: never revoked");
            // Able to tell again, it is lowered, and the sign-in goes.
            keeping.change("again", json!({ "capability_tier": "read_only" }), None).await.unwrap();
            assert_eq!((keeping.row().await.capability_tier, keeping.access()), (CapabilityTier::ReadOnly, None), "{name}");
            assert_eq!(vendor.sent(2).await, both("kept"), "{name}");
        }
    }

    /// A lowering whose profile does not read for a moment, as it is looked for
    /// a sign-in to let go, is refused, its level and its sign-in left as they
    /// were: never made as one with none.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_lowering_is_refused_where_its_profile_does_not_read() {
        let keeping = Keeping::new("narrowing-unread", CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
        let way = &keeping.hub.way;
        let vendor = Arc::new(Revokes::default());
        way.remote_mcp_oauth.set_transport(vendor.clone());
        keeping.save(&revocable("kept", AS_KEPT));
        let before = keeping.row().await;
        // For that one read alone: the record could make the change after it.
        for body in ["'~' || body", "substr(body, 2)"] {
            let (path, sql) = (keeping.hub.config.record_path(), format!("UPDATE r_integration_profile SET body = {body} WHERE id = '{}'", keeping.profile()));
            at(way, Seam::Narrowing, Meanwhile::Do(Box::new(move |_| in_keys(&path, &sql))));
        }
        let said = keeping.change("lower", json!({ "capability_tier": "read_only" }), None).await;
        assert!(matches!(said, Err(Rejected::Failed { .. })), "{said:?}");
        assert!(way.remote_mcp_oauth.meanwhile.lock().unwrap().is_empty(), "read, and reads again");
        let row = keeping.row().await;
        assert_eq!((row.capability_tier, row.auth_state, row.rev), (CapabilityTier::Standard, before.auth_state, before.rev));
        assert_eq!(keeping.access().as_deref(), Some("at-kept"));
        assert!(vendor.sent(0).await.is_empty(), "never revoked");

        keeping.change("again", json!({ "capability_tier": "read_only" }), None).await.unwrap();
        assert_eq!((keeping.row().await.capability_tier, keeping.access()), (CapabilityTier::ReadOnly, None));
        assert_eq!(vendor.sent(2).await, both("kept"));
    }

    /// A profile removed, one by the same client at the same server removed
    /// before it and its sign-in there still (the key store would not let it
    /// go): revoked all the same. One of a profile that stays holds it back.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_removal_is_never_held_back_by_an_earlier_ones_sign_in() {
        for live in [false, true] {
            let keeping = Keeping::new(&format!("removed-after-{live}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
            let (way, member) = (&keeping.hub.way, &keeping.flow.member);
            let vendor = Arc::new(Revokes::default());
            way.remote_mcp_oauth.set_transport(vendor.clone());
            let store = RemoteMcpTokenStore::new(keeping.hub.keys.clone());
            keeping.save(&revocable("kept", AS_KEPT));
            let earlier = another_profile(way, member, "better-stack").await;
            store.save(&earlier, &revocable("earlier", AS_KEPT), 1).unwrap();
            if live {
                store.save(&another_profile(way, member, "intercom").await, &revocable("live", AS_KEPT), 1).unwrap();
            }
            in_keys(&keeping.hub.config.keys_path(), &never_let_go(&earlier));
            let (_, id) = oauth_pkce::of_key(&earlier).unwrap();
            let remove = serde_json::from_value::<Command>(json!({ "name": "integration.profile_remove", "args": { "profile": id } })).unwrap();
            for (id, command, expected) in [("earlier", remove, vec![]), ("kept", keeping.removal(), if live { vec![] } else { both("kept") })] {
                way.apply(pill_proto::Envelope::new(id, Actor::Member { member: member.clone() }, command)).await.unwrap();
                assert_eq!(vendor.sent(expected.len()).await, expected, "{id} removed, one live: {live}");
            }
            assert!(store.holds(&earlier) && !keeping.signed_in(), "one live: {live}");
        }
    }

    /// A hosted server's sign-in kept again under a profile just removed, and
    /// the key store then failing whole: whether it is there cannot be told,
    /// nor what else is, so it stays kept and is not revoked, which could end
    /// another. A start of the hub ([`sweep_removed_profiles`]) lets go of it
    /// once the store is able to, and of nothing before.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hosted_sign_in_put_back_is_left_be_where_the_key_store_does_not_read() {
        let keeping = Keeping::new("put-back-untold", CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
        let way = &keeping.hub.way;
        let vendor = Arc::new(Revokes::default());
        way.remote_mcp_oauth.set_transport(vendor.clone());
        let store = RemoteMcpTokenStore::new(keeping.hub.keys.clone());
        removed_alone(way, &keeping.flow.member, &keeping.key).await;
        let (path, (_, spoil, mend)) = (keeping.hub.config.keys_path(), UNTOLD[0]);
        at(way, Seam::Back, Meanwhile::Do(Box::new({
            let (path, key) = (path.clone(), keeping.key.clone());
            move |way| {
                assert_eq!(way.keys.try_secret_version(&key), Ok(Some(1)), "kept again");
                in_keys(&path, spoil);
            }
        })));
        put_back(way, &store, &keeping.profile().parse().unwrap(), &keeping.key, revocable("kept", AS_KEPT), None).await;
        assert!(way.keys.try_secret_version(&keeping.key).is_err() && store.load(&keeping.key).is_none(), "nothing is told of it");
        sweep_removed_profiles(way, own_sign_ins(way)).await;
        assert!(vendor.sent(0).await.is_empty(), "never revoked");
        in_keys(&path, mend);
        assert_eq!(keeping.access().as_deref(), Some("at-kept"), "kept still");

        sweep_removed_profiles(way, own_sign_ins(way)).await;
        assert_eq!((keeping.access(), vendor.sent(2).await), (None, both("kept")));
    }

    /// What removed profiles left signed in is let go as the hub starts, and
    /// revoked: none held back by another of them, not even by one the key store
    /// will not let go. A live profile's by the same client holds them back, and
    /// is left as it is, as is every other. Nothing is let go while a profile
    /// does not read.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_removed_profiles_left_signed_in_is_let_go_at_a_start() {
        for live in [false, true] {
            let keeping = Keeping::new(&format!("swept-{live}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
            let (way, member) = (&keeping.hub.way, &keeping.flow.member);
            let vendor = Arc::new(Revokes::default());
            way.remote_mcp_oauth.set_transport(vendor.clone());
            let store = RemoteMcpTokenStore::new(keeping.hub.keys.clone());
            keeping.save(&revocable("kept", AS_KEPT));
            let earlier = another_profile(way, member, "better-stack").await;
            store.save(&earlier, &revocable("earlier", AS_KEPT), 1).unwrap();
            let stays = another_profile(way, member, "intercom").await;
            store.save(&stays, &revocable("stays", if live { AS_KEPT } else { ("other-client", AS_KEPT.1) }), 1).unwrap();
            for gone in [&earlier, &keeping.key] {
                removed_alone(way, member, gone).await;
            }
            in_keys(&keeping.hub.config.keys_path(), &never_let_go(&earlier));
            let held = || [&keeping.key, &earlier, &stays].map(|key| store.holds(key));

            let (path, (_, id)) = (keeping.hub.config.record_path(), oauth_pkce::of_key(&stays).unwrap());
            in_keys(&path, &format!("UPDATE r_integration_profile SET body = '~' || body WHERE id = '{id}'"));
            sweep_removed_profiles(way, own_sign_ins(way)).await;
            assert_eq!((held(), vendor.sent(0).await), ([true; 3], vec![]), "not read, one live: {live}");
            in_keys(&path, &format!("UPDATE r_integration_profile SET body = substr(body, 2) WHERE id = '{id}'"));

            sweep_removed_profiles(way, own_sign_ins(way)).await;
            let expected = if live { vec![] } else { sorted([both("earlier"), both("kept")].concat()) };
            assert_eq!(sorted(vendor.sent(expected.len()).await), expected, "one live: {live}");
            assert_eq!(held(), [false, true, true], "one live: {live}");
        }
    }

    /// A hub that stopped between a profile removed, or an integration
    /// disconnected, and its sign-in let go: the next start lets it go, before
    /// it is settled, and leaves a live profile's and a live connection's. A
    /// shadow of it, or a copy a move left, lets go of nothing, and is settled
    /// all the same.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hub_started_again_lets_go_of_what_a_removed_profile_left() {
        for how in ["again", "demoted"] {
            let (dir, hub, actor) = a_hub(&format!("removed-swept-at-start-{how}"), None).await;
            let Actor::Member { member } = &actor else { unreachable!() };
            let own = |integration: &str| crate::remote_mcp::token_key(integration, None);
            let (removed, live) = (another_profile(&hub.way, member, "better-stack").await, another_profile(&hub.way, member, "intercom").await);
            another_profile(&hub.way, member, "splunk").await;
            let keys = [removed.clone(), own("splunk"), live, own("intercom")];
            let held = |hub: &crate::Hub| keys.each_ref().map(|key| RemoteMcpTokenStore::new(hub.keys.clone()).holds(key));
            for key in &keys {
                // Its server names nowhere to revoke it: nothing is called.
                RemoteMcpTokenStore::new(hub.keys.clone()).save(key, &registered_before(TAIL), 1).unwrap();
            }
            removed_alone(&hub.way, member, &removed).await;
            disconnected_alone(&hub.way, member, "splunk").await;
            hub.settle().await;
            assert_eq!(held(&hub), [true; 4], "{how}: left by their removal");
            if how == "demoted" {
                let moving = json!({ "name": "workspace.move_hub", "args": { "dest": { "kind": "new", "mode": "standalone" }, "digest": format!("sha256:{}", "ab".repeat(32)) } });
                hub.record.apply(pill_proto::Envelope::new("move", actor.clone(), serde_json::from_value(moving).unwrap())).await.unwrap();
                let demoted = pill_proto::command::HubDemoted { to: "another machine".into(), export_id: "exp-1".into() };
                hub.record.hub("demoted", Command::HubDemoted(demoted)).await.unwrap();
            }
            hub.stop().await;

            let start = async |shadow: bool| {
                let config = crate::Config { shadow, ..crate::Config::at(&dir) };
                let hub = crate::Hub::start(config, Arc::new(crate::ManualClock::at(1_900_000_000_000))).await.unwrap();
                soon(hub.settle(), how).await;
                hub
            };
            let shadow = start(true).await;
            assert_eq!(held(&shadow), [true; 4], "{how}: a shadow's");
            shadow.stop().await;
            let hub = start(false).await;
            assert_eq!(held(&hub), if how == "again" { [false, false, true, true] } else { [true; 4] }, "{how}");
            hub.stop().await;
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// What a disconnected integration left under its own key is let go as the
    /// hub starts, and revoked, beside a removed profile's by the same client,
    /// neither held back by the other. One whose connection stands, or a
    /// profile of it alone, is left as it is, and holds the other back; and so
    /// is every one while the key store or the record does not read.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_a_disconnected_integration_left_signed_in_is_let_go_at_a_start() {
        for case in ["stranded", "connected", "profile-alone", "unread-keys", "unread-connections"] {
            let keeping = Keeping::new(&format!("swept-default-{case}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
            let (way, member) = (&keeping.hub.way, &keeping.flow.member);
            let vendor = Arc::new(Revokes::default());
            way.remote_mcp_oauth.set_transport(vendor.clone());
            let store = RemoteMcpTokenStore::new(keeping.hub.keys.clone());
            let (keys_path, record_path) = (keeping.hub.config.keys_path(), keeping.hub.config.record_path());
            keeping.save(&revocable("kept", AS_KEPT));
            let (left, connected) = (crate::remote_mcp::token_key("better-stack", None), crate::remote_mcp::token_key("intercom", None));
            store.save(&left, &revocable("left", AS_KEPT), 1).unwrap();
            // By another client, so it holds nothing back itself.
            store.save(&connected, &revocable("connected", ("other-client", AS_KEPT.1)), 1).unwrap();
            another_profile(way, member, "better-stack").await;
            match case {
                "connected" => {}
                "profile-alone" => in_keys(&record_path, "UPDATE r_integration_connection SET gone = 1 WHERE integration_id = 'better-stack'"),
                _ => disconnected_alone(way, member, "better-stack").await,
            }
            let held = || [&keeping.key, &left, &connected].map(|key| store.holds(key));
            let untold = match case {
                "unread-keys" => Some((&keys_path, UNTOLD[0].1, UNTOLD[0].2, [true; 3])),
                "unread-connections" => {
                    // Whose the profile's is reads still: that one is let go.
                    Some((&record_path, "UPDATE r_integration_connection SET body = '~' || body", "UPDATE r_integration_connection SET body = substr(body, 2)", [false, true, true]))
                }
                _ => None,
            };
            if let Some((path, spoil, mend, left_so)) = untold {
                in_keys(path, spoil);
                sweep_removed_profiles(way, own_sign_ins(way)).await;
                in_keys(path, mend);
                assert_eq!((held(), vendor.sent(0).await), ([true; 3], vec![]), "{case}: not told");
                removed_alone(way, member, &keeping.key).await;
                in_keys(path, spoil);
                sweep_removed_profiles(way, own_sign_ins(way)).await;
                assert!(vendor.sent(0).await.is_empty(), "{case}: never revoked beside what cannot be told");
                in_keys(path, mend);
                assert_eq!(held(), left_so, "{case}");
            } else {
                removed_alone(way, member, &keeping.key).await;
            }

            sweep_removed_profiles(way, own_sign_ins(way)).await;
            let live = matches!(case, "connected" | "profile-alone");
            let expected = match case {
                _ if live => vec![],
                "unread-connections" => both("left"),
                _ => sorted([both("kept"), both("left")].concat()),
            };
            assert_eq!(sorted(vendor.sent(expected.len()).await), sorted(expected), "{case}");
            assert_eq!(held(), [false, live, true], "{case}");
        }
    }

    /// Signed in under an integration's own key and not connected yet, which
    /// comes after: no start of the hub takes it for one a disconnected
    /// integration left, however many come before it is connected. One that
    /// was left goes at the first.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sign_in_whose_integration_was_never_connected_outlives_every_start() {
        let (dir, hub, actor) = a_hub("swept-never-connected", None).await;
        let Actor::Member { member } = &actor else { unreachable!() };
        let keys = ["better-stack", "splunk"].map(|integration| crate::remote_mcp::token_key(integration, None));
        connected_before(&hub.way, member, "splunk").await;
        for key in &keys {
            // Its server names nowhere to revoke it: nothing is called.
            RemoteMcpTokenStore::new(hub.keys.clone()).save(key, &registered_before(TAIL), 1).unwrap();
        }
        let versions = |hub: &crate::Hub| keys.each_ref().map(|key| hub.keys.try_secret_version(key).unwrap());
        assert_eq!(versions(&hub), [Some(1); 2]);
        hub.settle().await;
        hub.stop().await;
        for start in ["the first start", "the next"] {
            let hub = crate::Hub::start(crate::Config::at(&dir), Arc::new(crate::ManualClock::at(1_900_000_000_000))).await.unwrap();
            soon(hub.settle(), start).await;
            assert_eq!(versions(&hub), [Some(1), None], "{start}");
            hub.stop().await;
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Signed in anew under an integration's own key once the hub is up, or
    /// connected again, or both, before a start looks at what was left there:
    /// never taken for the one left, though its sign-in comes before its
    /// connection.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_integration_signed_in_again_as_the_hub_starts_stays_signed_in() {
        for (connected, signed_in) in [(true, true), (true, false), (false, true), (false, false)] {
            let (dir, hub, actor) = a_hub(&format!("swept-default-again-{connected}-{signed_in}"), None).await;
            let Actor::Member { member } = &actor else { unreachable!() };
            let (way, store) = (hub.way.clone(), RemoteMcpTokenStore::new(hub.keys.clone()));
            way.remote_mcp_oauth.set_transport(Arc::new(Revokes::default()));
            let key = crate::remote_mcp::token_key("better-stack", None);
            store.save(&key, &revocable("left", AS_KEPT), 1).unwrap();
            connected_before(&way, member, "better-stack").await;
            // The turn a finish keeps it in.
            let finishing = way.remote_mcp_oauth.level_turn(&key).lock_owned().await;
            let sweeping = tokio::spawn({
                let way = way.clone();
                let own = own_sign_ins(&way);
                async move { sweep_removed_profiles(&way, own).await }
            });
            tokio::time::sleep(Duration::from_millis(200)).await;
            assert!(!sweeping.is_finished() && store.holds(&key), "its turn has not come");
            if connected {
                another_profile(&way, member, "better-stack").await;
            }
            if signed_in {
                store.save(&key, &revocable("new", AS_KEPT), 1).unwrap();
            }
            drop(finishing);
            soon(sweeping, "swept").await.unwrap();
            let stays = if signed_in { Some("at-new") } else { connected.then_some("at-left") };
            assert_eq!(store.load(&key).map(|(kept, _)| kept.access_token).as_deref(), stays, "connected: {connected}, signed in: {signed_in}");
            hub.stop().await;
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// Passed over as a removed profile's is: the very sign-in a disconnected
    /// integration left under its own key, and never one signed in to since,
    /// nor one whose integration was never connected yet.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn only_the_sign_in_a_disconnected_integration_left_is_passed_over() {
        let keeping = Keeping::new("stranded-past", CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
        let (way, store) = (&keeping.hub.way, RemoteMcpTokenStore::new(keeping.hub.keys.clone()));
        let key = crate::remote_mcp::token_key("better-stack", None);
        let old = revocable("old", AS_KEPT);
        store.save(&key, &revocable("left", AS_KEPT), 1).unwrap();
        let past = removed_profiles_past(way).await;
        assert_eq!(oauth_broker::kept_to(way, &old, &past).unwrap().len(), 1, "never connected: to be yet");
        connected_before(way, &keeping.flow.member, "better-stack").await;
        let past = removed_profiles_past(way).await;
        assert_eq!(oauth_broker::kept_to(way, &old, &past).unwrap().len(), 0, "no one's");
        store.save(&key, &revocable("new", AS_KEPT), 1).unwrap();
        assert_eq!(oauth_broker::kept_to(way, &old, &past).unwrap().len(), 1, "signed in to since");
        another_profile(way, &keeping.flow.member, "better-stack").await;
        let past = removed_profiles_past(way).await;
        assert_eq!(oauth_broker::kept_to(way, &old, &past).unwrap().len(), 1, "connected");
    }

    /// A removal whose sign-ins do not read just before it is refused, its
    /// profile and its sign-in left as they were: never made with the sign-in
    /// left in the key store. Made once they read.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_removal_is_refused_where_the_sign_ins_it_leaves_do_not_read() {
        for how in ["removed", "disconnected"] {
            let keeping = Keeping::new(&format!("unread-{how}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
            let way = &keeping.hub.way;
            let vendor = Arc::new(Revokes::default());
            way.remote_mcp_oauth.set_transport(vendor.clone());
            keeping.save(&revocable("kept", AS_KEPT));
            let rev = keeping.row().await.rev;
            let command = if how == "removed" { keeping.removal() } else { keeping.disconnection().await };
            let remove = |id: &str| way.apply(pill_proto::Envelope::new(id, Actor::Member { member: keeping.flow.member.clone() }, command.clone()));
            // For that one read alone: the record could make the removal after it.
            for body in ["'~' || body", "substr(body, 2)"] {
                let (path, sql) = (keeping.hub.config.record_path(), format!("UPDATE r_integration_profile SET body = {body} WHERE id = '{}'", keeping.profile()));
                at(way, Seam::Removing, Meanwhile::Do(Box::new(move |_| in_keys(&path, &sql))));
            }
            let said = remove("unread").await;
            assert!(matches!(said, Err(Rejected::Failed { .. })), "{how}: {said:?}");
            assert!(way.remote_mcp_oauth.meanwhile.lock().unwrap().is_empty(), "{how}: read, and reads again");
            assert_eq!((keeping.row().await.rev, keeping.access().as_deref()), (rev, Some("at-kept")), "{how}");
            assert!(vendor.sent(0).await.is_empty(), "{how}: never revoked");

            remove("again").await.unwrap();
            assert_eq!((keeping.access(), vendor.sent(2).await), (None, both("kept")), "{how}");
            let id = keeping.profile().to_owned();
            assert!(way.record.read(move |store| store.find::<IntegrationProfileRow>(&id)).await.unwrap().is_none(), "{how}");
        }
    }

    /// A profile of another integration that does not read refuses no removal:
    /// nothing of that one's is left by it. Its own sign-ins go, the
    /// integration's own with its last profile.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_removal_is_never_refused_for_another_integrations_profile() {
        for how in ["removed", "disconnected"] {
            let keeping = Keeping::new(&format!("unread-another-{how}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
            let way = &keeping.hub.way;
            let vendor = Arc::new(Revokes::default());
            way.remote_mcp_oauth.set_transport(vendor.clone());
            let (store, own) = (RemoteMcpTokenStore::new(keeping.hub.keys.clone()), crate::remote_mcp::token_key("intercom", None));
            keeping.save(&revocable("kept", AS_KEPT));
            store.save(&own, &revocable("own", AS_KEPT), 1).unwrap();
            let another = another_profile(way, &keeping.flow.member, "better-stack").await;
            let (_, id) = oauth_pkce::of_key(&another).unwrap();
            in_one_row(&keeping.hub.config.record_path(), &format!("UPDATE r_integration_profile SET body = '~' || body WHERE id = '{id}'"));

            let command = if how == "removed" { keeping.removal() } else { keeping.disconnection().await };
            way.apply(pill_proto::Envelope::new("remove", Actor::Member { member: keeping.flow.member.clone() }, command)).await.unwrap_or_else(|why| panic!("{how}: {why:?}"));
            assert_eq!((keeping.access(), store.holds(&own)), (None, false), "{how}");
            assert_eq!(sorted(vendor.sent(4).await), sorted([both("kept"), both("own")].concat()), "{how}");
            let gone = keeping.profile().to_owned();
            assert!(way.record.read(move |store| store.find::<IntegrationProfileRow>(&gone)).await.unwrap().is_none(), "{how}");
        }
    }

    /// A removal whose caller goes (its line closed) once the record made it:
    /// what Pill keeps of a retention-bound integration's data is purged all the
    /// same, what a thread wrote of it and its provider's hold on the account
    /// with its synced documents.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_removal_whose_caller_goes_purges_what_is_kept_of_its_data() {
        use crate::deliverable_providers::{google_workspace, MemoryCredentials, ProviderToken};
        const GWS: &str = "google-workspace";
        for how in ["removed", "disconnected"] {
            let (dir, hub, actor) = a_hub(&format!("purge-caller-gone-{how}"), None).await;
            let Actor::Member { member } = &actor else { unreachable!() };
            let key = another_profile(&hub.way, member, GWS).await;
            let (_, id) = oauth_pkce::of_key(&key).unwrap();
            assert!(crate::retention::bound_entry(&hub.way, GWS).is_some_and(|entry| entry.manifest.retention.is_some_and(|policy| policy.purge_on_disconnect)), "the premise");
            let credentials = MemoryCredentials::new();
            credentials.set(google_workspace::ID, (how == "removed").then_some(id.as_str()), ProviderToken::new("ya29.test", false));
            hub.way.deliverable_providers().registry().register(Arc::new(google_workspace::GoogleWorkspaceProvider::new(Hangs, credentials.clone())));

            let apply = async |n: &str, command: Value| {
                hub.way.apply(pill_proto::Envelope::new(n, actor.clone(), serde_json::from_value::<Command>(command).unwrap())).await.unwrap_or_else(|why| panic!("{n}: {why:?}"));
            };
            apply("project", json!({ "name": "project.create", "args": { "name": "Docs" } })).await;
            let project = hub.record.read(|store| store.all::<pill_proto::Project>()).await.unwrap().into_iter().find(|row| row.name == "Docs").unwrap().id;
            apply("thread", json!({ "name": "thread.create", "args": { "project": project, "title": "Read the drive" } })).await;
            let thread = hub.record.read(|store| store.all::<pill_proto::Thread>()).await.unwrap().into_iter().find(|row| row.title == "Read the drive").unwrap().id;
            hub.transcripts.taint(&thread, GWS, None, Some("drive_search"), hub.way.clock.now());
            let (said, refused) = Box::pin(hub.tools.call_as_thread(&thread, "wrote", "wiki_write", json!({ "slug": "figures", "title": "Figures", "body": "Zephyrine revenue." }))).await;
            assert!(refused.is_none(), "{how}: {said} {refused:?}");
            let body = async || hub.record.read(|store| store.all::<pill_proto::WikiPage>()).await.unwrap().into_iter().find(|page| page.slug == "figures").unwrap().body;
            assert_eq!((body().await.as_str(), credentials.holds(google_workspace::ID)), ("Zephyrine revenue.", true), "{how}");

            let connection = hub.record.read(|store| store.all::<IntegrationConnectionRow>()).await.unwrap().into_iter().find(|row| row.integration_id == GWS).unwrap().id;
            let command = if how == "removed" { json!({ "name": "integration.profile_remove", "args": { "profile": id } }) } else { json!({ "name": "integration.disconnect", "args": { "connection": connection } }) };
            caller_gone(&hub.way, member, Seam::Made, serde_json::from_value(command).unwrap()).await;
            soon(async { while body().await != pill_proto::REDACTED_RECORD_TEXT || credentials.holds(google_workspace::ID) { tokio::time::sleep(Duration::from_millis(20)).await } }, how).await;
            hub.stop().await;
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// The same of an integration a deliverable provider stands for that bounds
    /// nothing Pill keeps: its provider's hold on the account goes with it, and
    /// with one profile, that one's alone.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_removal_whose_caller_goes_lets_go_of_what_is_synced_where_nothing_else_is_bound() {
        use crate::deliverable_providers::{google_workspace, hub_credentials, provider_of_integration, MemoryCredentials, ProviderCallCtx, ProviderCredentials as _, ProviderToken};
        // The provider's other name, which no entry that bounds anything has.
        const UNBOUND: &str = hub_credentials::GOOGLE_WORKSPACE_MANIFEST;
        for how in ["removed", "disconnected"] {
            let (dir, hub, actor) = a_hub(&format!("synced-caller-gone-{how}"), None).await;
            let Actor::Member { member } = &actor else { unreachable!() };
            let key = another_profile(&hub.way, member, UNBOUND).await;
            let (_, id) = oauth_pkce::of_key(&key).unwrap();
            assert!(crate::retention::bound_entry(&hub.way, UNBOUND).is_none() && provider_of_integration(UNBOUND) == Some(google_workspace::ID), "the premise");
            let credentials = MemoryCredentials::new();
            for account in [id.as_str(), "another"] {
                credentials.set(google_workspace::ID, Some(account), ProviderToken::new("ya29.test", false));
            }
            hub.way.deliverable_providers().registry().register(Arc::new(google_workspace::GoogleWorkspaceProvider::new(Hangs, credentials.clone())));
            let held = async |account: &str| credentials.token(google_workspace::ID, &ProviderCallCtx { actor: None, project: None, account: Some(account.to_owned()) }).await.is_ok();
            assert!(held(id.as_str()).await && held("another").await, "{how}");

            let connection = hub.record.read(|store| store.all::<IntegrationConnectionRow>()).await.unwrap().into_iter().find(|row| row.integration_id == UNBOUND).unwrap().id;
            let command = if how == "removed" { json!({ "name": "integration.profile_remove", "args": { "profile": id } }) } else { json!({ "name": "integration.disconnect", "args": { "connection": connection } }) };
            caller_gone(&hub.way, member, Seam::Made, serde_json::from_value(command).unwrap()).await;
            soon(async { while held(id.as_str()).await { tokio::time::sleep(Duration::from_millis(20)).await } }, how).await;
            assert_eq!(held("another").await, how == "removed", "{how}: another account's");
            hub.stop().await;
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// A removal whose caller goes (its line closed) once the record made it:
    /// its sign-in is let go and revoked all the same.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_removal_whose_caller_goes_lets_its_sign_in_go() {
        for how in ["removed", "disconnected"] {
            let keeping = Keeping::new(&format!("caller-gone-{how}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
            let vendor = Arc::new(Revokes::default());
            keeping.hub.way.remote_mcp_oauth.set_transport(vendor.clone());
            keeping.save(&revocable("kept", AS_KEPT));
            let command = if how == "removed" { keeping.removal() } else { keeping.disconnection().await };
            caller_gone(&keeping.hub.way, &keeping.flow.member, Seam::Made, command).await;
            assert_eq!((vendor.sent(2).await, keeping.access()), (both("kept"), None), "{how}");
        }
    }

    /// A hosted server that takes a message and never answers.
    struct Hangs;

    impl crate::remote_mcp::Transport for Hangs {
        async fn send(&self, _: crate::remote_mcp::HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
            std::future::pending().await
        }
    }

    /// `profile`'s sign-in kept as one made at the server it names now, and a
    /// session of the hub's own open under it.
    async fn in_session(way: &Arc<WayIn>, integration: &'static str, profile: &str) -> tokio::task::JoinHandle<Result<Value, String>> {
        let id = profile.to_owned();
        let row = way.record.read(move |store| store.find::<IntegrationProfileRow>(&id)).await.unwrap().unwrap();
        let resource = server_of(way, &row, None).unwrap();
        RemoteMcpTokenStore::new(way.keys.clone()).save(&crate::remote_mcp::token_key(integration, Some(profile)), &RemoteMcpTokens { resource, ..revocable("kept", AS_KEPT) }, 1).unwrap();
        let mcp = way.mcp.get().unwrap().clone();
        mcp.set_remote_transport(Arc::new(Hangs));
        let calling = tokio::spawn({
            let (mcp, profile) = (mcp.clone(), row.id);
            async move { mcp.session_tool_call(&THREAD.parse().unwrap(), integration, Some(&profile), None, "search", json!({})).await }
        });
        soon(async { while mcp.remote_sessions() == 0 { tokio::time::sleep(Duration::from_millis(5)).await } }, "its session").await;
        calling
    }

    /// Values that name another server, given with a level (raised, or as it
    /// was) or a new slug: the profile is said to be signed out at once, as by
    /// the values alone, and its sessions end. Its sign-in stays kept, for its
    /// own server. Values that name the same one end nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_server_moved_with_anything_else_is_said_to_be_signed_out() {
        use CapabilityTier::{ReadOnly, Standard};
        let us = json!({ "region": "us" });
        for (case, started, change, moved) in [
            ("alone", Standard, json!({ "fields": us }), true),
            ("raised", ReadOnly, json!({ "fields": us, "capability_tier": "standard" }), true),
            ("level-kept", Standard, json!({ "fields": us, "capability_tier": "standard" }), true),
            ("cleared", Standard, json!({ "clear": ["fields"], "capability_tier": "standard" }), true),
            ("renamed", Standard, json!({ "fields": us, "slug": "operations" }), true),
            ("same-server", ReadOnly, json!({ "fields": { "region": "eu" }, "capability_tier": "standard" }), false),
        ] {
            let keeping = Keeping::new(&format!("server-moved-{case}"), started, Standard, &[("region", "eu")]).await;
            let way = &keeping.hub.way;
            let vendor = Arc::new(Revokes::default());
            way.remote_mcp_oauth.set_transport(vendor.clone());
            let calling = in_session(way, "intercom", keeping.profile()).await;
            let before = keeping.row().await;
            keeping.change("move", change, None).await.unwrap();
            let row = keeping.row().await;
            assert_eq!(row.capability_tier, Standard, "{case}");
            let told = if moved { (ProfileAuthState::Expired, Some(MOVED_REASON)) } else { (before.auth_state, before.auth_reason.as_deref()) };
            assert_eq!((row.auth_state, row.auth_reason.as_deref()), told, "{case}");
            assert_eq!(way.mcp.get().unwrap().remote_sessions(), usize::from(!moved), "{case}");
            assert_eq!((keeping.access().as_deref(), vendor.sent(0).await), (Some("at-kept"), vec![]), "{case}");
            calling.abort();
        }
    }

    /// Moved to another server as a sign-in at that very one is being kept,
    /// whichever comes to its level's turn first: the profile ends signed in,
    /// never said to be signed out for the sign-in there before.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_server_moved_as_it_is_signed_in_to_is_never_said_to_be_signed_out() {
        for first in ["finish", "move"] {
            let mut keeping = Keeping::new(&format!("server-moved-finish-{first}"), CapabilityTier::Standard, CapabilityTier::Standard, &[("region", "eu")]).await;
            let way = keeping.hub.way.clone();
            keeping.save(&RemoteMcpTokens { resource: keeping.flow.mcp_url.clone(), ..revocable("before", AS_KEPT) });
            // Made, and not settled yet: signed in to where it is now meanwhile.
            let moved = pill_proto::Envelope::new("move", Actor::Member { member: keeping.flow.member.clone() }, update(keeping.profile(), json!({ "fields": { "region": "us" } })));
            way.record.apply(moved).await.unwrap();
            let row = keeping.row().await;
            let url = server_of(&way, &row, None).unwrap();
            assert_ne!(url, keeping.flow.mcp_url, "the premise");
            keeping.flow = Flow { mcp_url: url.clone(), fields: row.fields, ..keeping.flow.clone() };

            let turn = way.remote_mcp_oauth.level_turn(&keeping.key).lock_owned().await;
            // Each in line for it as it says so: all are of this one task.
            let ((finish_told, finish_in_line), (move_told, move_in_line)) = (tokio::sync::oneshot::channel(), tokio::sync::oneshot::channel());
            at(&way, Seam::Turn, Meanwhile::Do(Box::new(move |_| finish_told.send(()).unwrap())));
            at(&way, Seam::Moved, Meanwhile::Do(Box::new(move |_| move_told.send(()).unwrap())));
            // Boxed: both ways round together are more than a test's stack holds.
            let finish = Box::pin(keeping.keep_as(RemoteMcpTokens { resource: url, ..revocable("new", AS_KEPT) }));
            let settle = Box::pin(signed_out_by_move(&way, row.id));
            let kept = if first == "finish" {
                let settle = async {
                    finish_in_line.await.unwrap();
                    settle.await;
                };
                let over = async {
                    move_in_line.await.unwrap();
                    drop(turn);
                };
                soon(Box::pin(async { tokio::join!(finish, settle, over).0 }), first).await
            } else {
                let finish = async {
                    move_in_line.await.unwrap();
                    finish.await
                };
                let over = async {
                    finish_in_line.await.unwrap();
                    drop(turn);
                };
                soon(Box::pin(async { tokio::join!(finish, settle, over).0 }), first).await
            };
            assert_eq!(kept, Ok(2), "{first} first");
            let row = keeping.row().await;
            assert_eq!((row.auth_state, row.auth_reason.as_deref(), keeping.access().as_deref()), (ProfileAuthState::Ok, None, Some("at-new")), "{first} first");
        }
    }

    /// The same of a profile that signs in with an API key, lowered as its
    /// server moves: a key holds no level, so it is kept.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_api_keys_server_moved_with_a_level_named_is_said_to_be_signed_out() {
        let (dir, hub, actor) = a_hub("key-server-moved", None).await;
        let Actor::Member { member } = &actor else { unreachable!() };
        let key = another_profile(&hub.way, member, "splunk").await;
        let (_, id) = oauth_pkce::of_key(&key).unwrap();
        let at = |host: &str| json!({ "endpoint": format!("https://{host}.splunkcloud.com/services/mcp") });
        hub.record.apply(pill_proto::Envelope::new("acme", actor.clone(), update(id.as_str(), json!({ "fields": at("acme") })))).await.unwrap();
        let calling = in_session(&hub.way, "splunk", id.as_str()).await;
        hub.way.apply(pill_proto::Envelope::new("move", actor.clone(), update(id.as_str(), json!({ "fields": at("other"), "capability_tier": "read_only" })))).await.unwrap();
        let row = hub.record.read(move |store| store.find::<IntegrationProfileRow>(id.as_str())).await.unwrap().unwrap();
        assert_eq!((row.capability_tier, row.auth_state, row.auth_reason.as_deref()), (CapabilityTier::ReadOnly, ProfileAuthState::Expired, Some(MOVED_REASON)));
        assert_eq!((hub.way.mcp.get().unwrap().remote_sessions(), RemoteMcpTokenStore::new(hub.keys.clone()).holds(&key)), (0, true));
        calling.abort();
        hub.stop().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Values that name another server, their caller gone once the record made
    /// the change, or in its level's turn: said to be signed out all the same.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_server_moved_whose_caller_goes_is_said_to_be_signed_out() {
        for (case, seam, change) in [("alone", Seam::Made, json!({ "fields": { "region": "us" } })), ("level", Seam::Narrow, json!({ "fields": { "region": "us" }, "capability_tier": "standard" }))] {
            let keeping = Keeping::new(&format!("server-moved-caller-gone-{case}"), CapabilityTier::Standard, CapabilityTier::Standard, &[("region", "eu")]).await;
            keeping.save(&RemoteMcpTokens { resource: keeping.flow.mcp_url.clone(), ..revocable("kept", AS_KEPT) });
            caller_gone(&keeping.hub.way, &keeping.flow.member, seam, update(keeping.profile(), change)).await;
            soon(async { while keeping.row().await.auth_state != ProfileAuthState::Expired { tokio::time::sleep(Duration::from_millis(5)).await } }, case).await;
            assert_eq!((keeping.row().await.auth_reason.as_deref(), keeping.access().as_deref()), (Some(MOVED_REASON), Some("at-kept")), "{case}");
        }
    }

    /// A lowering whose caller goes (its line closed) once its sign-in is out:
    /// seen to its end all the same. Made, the sign-in is revoked and its
    /// profile told; refused, it is kept again; and where its profile was
    /// removed as it was, let go and revoked.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_lowering_whose_caller_goes_is_seen_to_its_end() {
        for (case, seam) in [("lowered", Seam::Narrow), ("put-back", Seam::PutBack), ("put-back-removed", Seam::Back)] {
            let keeping = Keeping::new(&format!("caller-gone-{case}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
            let way = keeping.hub.way.clone();
            let vendor = Arc::new(Revokes::default());
            way.remote_mcp_oauth.set_transport(vendor.clone());
            keeping.save(&revocable("kept", AS_KEPT));
            let mut lower = pill_proto::Envelope::new("lower", Actor::Member { member: keeping.flow.member.clone() }, update(keeping.profile(), json!({ "capability_tier": "read_only" })));
            lower.expect = vec![pill_proto::Expect { row: pill_proto::RowRef::new(pill_proto::RowKind::IntegrationProfile, keeping.profile()), rev: keeping.row().await.rev }];
            if case != "lowered" {
                // Refused for its revision, so kept again.
                keeping.at(Seam::Narrow, json!({ "name": "Operations" }));
            }
            if case == "put-back-removed" {
                at(&way, Seam::PutBack, Meanwhile::Change(Box::new(keeping.removal())));
            }
            let ((reached, out), (go_on, may_go)) = (tokio::sync::oneshot::channel(), tokio::sync::oneshot::channel::<()>());
            at(&way, seam, Meanwhile::Wait(Box::pin(async move {
                reached.send(()).unwrap();
                may_go.await.unwrap();
            })));
            let asked = tokio::spawn({
                let way = way.clone();
                async move { way.apply(lower).await }
            });
            soon(out, case).await.unwrap();
            asked.abort();
            assert!(asked.await.unwrap_err().is_cancelled(), "{case}");
            assert!(go_on.send(()).is_ok(), "{case}: under way still, its caller gone");

            // Its turn over, however it ended.
            drop(soon(way.remote_mcp_oauth.level_turn(&keeping.key).lock_owned(), case).await);
            assert!(way.remote_mcp_oauth.aside().is_empty(), "{case}");
            assert_eq!(keeping.access().as_deref(), (case == "put-back").then_some("at-kept"), "{case}");
            let expected = if case == "put-back" { vec![] } else { both("kept") };
            assert_eq!(vendor.sent(expected.len()).await, expected, "{case}");
            if case != "put-back-removed" {
                let row = keeping.row().await;
                let stands = if case == "lowered" { (CapabilityTier::ReadOnly, Some(NARROWED_REASON)) } else { (CapabilityTier::Standard, None) };
                assert_eq!((row.capability_tier, row.auth_reason.as_deref()), stands, "{case}");
            }
        }
    }

    /// One whose caller goes before its turn has come changes nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_lowering_whose_caller_goes_before_its_turn_changes_nothing() {
        let keeping = Keeping::new("caller-gone-early", CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
        let way = keeping.hub.way.clone();
        keeping.save(&revocable("kept", AS_KEPT));
        let lower = pill_proto::Envelope::new("lower", Actor::Member { member: keeping.flow.member.clone() }, update(keeping.profile(), json!({ "capability_tier": "read_only" })));
        let level_turn = way.remote_mcp_oauth.level_turn(&keeping.key);
        let another = level_turn.lock().await;
        let (told, queued) = tokio::sync::oneshot::channel();
        at(&way, Seam::Queued, Meanwhile::Do(Box::new(move |_| told.send(()).unwrap())));
        let asked = tokio::spawn({
            let way = way.clone();
            async move { way.apply(lower).await }
        });
        soon(queued, "in line").await.unwrap();
        asked.abort();
        assert!(asked.await.unwrap_err().is_cancelled(), "in line still");
        // Behind it, had it stayed in line: turns come in the order asked for.
        let mut after = std::pin::pin!(level_turn.lock());
        assert!(futures_util::poll!(after.as_mut()).is_pending());
        drop(another);
        drop(soon(after, "its turn over").await);
        assert_eq!((keeping.row().await.capability_tier, keeping.access().as_deref()), (CapabilityTier::Standard, Some("at-kept")));
    }

    /// A lowering made on a profile that stays, another by the same client at
    /// the same server removed and its sign-in there still: revoked all the
    /// same, by the lowering or by a sign-in of the profile being finished that
    /// it is left to. A third that stays holds it back.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_lowering_made_is_never_held_back_by_a_removed_profiles_sign_in() {
        for (left, third) in [false, true].into_iter().flat_map(|left| ["alone", "live", "unrecorded"].map(|third| (left, third))) {
            let name = format!("made-{left}-{third}");
            let Together { keeping, vendor, store, second, .. } = together(&name, third).await;
            let way = keeping.hub.way.clone();
            removed_alone(&way, &keeping.flow.member, &second).await;
            let finishing = if left {
                let ((began, under_way), (end, ends)) = (tokio::sync::oneshot::channel(), tokio::sync::oneshot::channel::<()>());
                let ending = tokio::spawn({
                    let (way, flow) = (way.clone(), keeping.flow.clone());
                    async move {
                        seen_through(&way, "rmo_other", &flow, async {
                            began.send(()).unwrap();
                            ends.await.unwrap();
                        })
                        .await
                    }
                });
                soon(under_way, &name).await.unwrap();
                Some((end, ending))
            } else {
                None
            };
            keeping.change("lower", json!({ "capability_tier": "read_only" }), None).await.unwrap();
            assert_eq!(keeping.access(), None, "{name}");
            if let Some((end, ending)) = finishing {
                assert!(vendor.sent(0).await.is_empty(), "{name}: left to it");
                end.send(()).unwrap();
                soon(ending, &name).await.unwrap();
            }
            let expected = if third == "alone" { both("first") } else { vec![] };
            assert_eq!(vendor.sent(expected.len()).await, expected, "{name}");
            assert!(store.holds(&second), "{name}: its removal's to let go");
        }
    }

    /// Passed over by a lowering whose profile is gone: what is under the key
    /// of a profile the record had and has no more, in the key store or out of
    /// it. Never a live profile's, one's the record never had, nor an
    /// integration's default one; and nothing while the record does not read.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn only_what_the_record_has_removed_is_passed_over() {
        let keeping = Keeping::new("removed-past", CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
        let way = &keeping.hub.way;
        let store = RemoteMcpTokenStore::new(keeping.hub.keys.clone());
        let removed = another_profile(way, &keeping.flow.member, "intercom").await;
        removed_alone(way, &keeping.flow.member, &removed).await;
        let unrecorded = crate::remote_mcp::token_key("intercom", Some("ipf_01ARZ3NDEKTSV4RRFFQ69G5F05"));
        let default = crate::remote_mcp::token_key("intercom", None);
        let old = revocable("old", AS_KEPT);
        let told = async || {
            let past = removed_profiles_past(way).await;
            oauth_broker::kept_to(way, &old, &past).unwrap().len()
        };
        for (key, tells) in [(&removed, 0), (&keeping.key, 1), (&unrecorded, 1), (&default, 1)] {
            store.save(key, &revocable("other", AS_KEPT), 1).unwrap();
            assert_eq!(told().await, tells, "{key}: in the key store");
            assert!(store.remove(key).unwrap());
            way.remote_mcp_oauth.aside().insert(key.clone(), Some(revocable("other", AS_KEPT)));
            assert_eq!(told().await, tells, "{key}: out of it");
            way.remote_mcp_oauth.aside().remove(key);
        }

        // A profile that does not read, among them.
        store.save(&removed, &revocable("other", AS_KEPT), 1).unwrap();
        way.remote_mcp_oauth.aside().insert(keeping.key.clone(), Some(revocable("live", ("other-client", AS_KEPT.1))));
        assert_eq!(told().await, 0);
        let raw = rusqlite::Connection::open(keeping.hub.config.record_path()).unwrap();
        raw.busy_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(raw.execute("UPDATE r_integration_profile SET body = '~' || body WHERE id = ?1", [keeping.profile()]).unwrap(), 1);
        assert_eq!(told().await, 1, "nothing is passed over");
    }

    /// One profile removed beside another signed in by the same client at the
    /// same server: nothing is sent, which could sign the other out. By
    /// another client, or at another server, both its tokens are revoked.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sign_in_let_go_is_not_revoked_beside_one_that_shares_its_grant() {
        for (name, other, sent) in [("shared", AS_KEPT, false), ("client", ("other-client", AS_KEPT.1), true), ("issuer", (AS_KEPT.0, "https://login.example.com"), true)] {
            let keeping = Keeping::new(&format!("beside-{name}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
            let vendor = Arc::new(Revokes::default());
            keeping.hub.way.remote_mcp_oauth.set_transport(vendor.clone());
            // Another profile's, of any integration.
            let store = RemoteMcpTokenStore::new(keeping.hub.keys.clone());
            store.save(&crate::remote_mcp::token_key("intercom", Some("ipf_01ARZ3NDEKTSV4RRFFQ69G5F05")), &revocable("other", other), 1).unwrap();
            keeping.save(&revocable("kept", AS_KEPT));
            let me = Actor::Member { member: keeping.flow.member.clone() };
            keeping.hub.way.apply(pill_proto::Envelope::new("remove", me, keeping.removal())).await.unwrap();
            assert_eq!(keeping.access(), None, "{name}: gone here all the same");
            let expected = if sent { both("kept") } else { vec![] };
            assert_eq!(vendor.sent(expected.len()).await, expected, "{name}");
        }
    }

    /// A server away as a sign-in is let go is asked again for its tokens,
    /// unless the same client signed in there anew meanwhile.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_later_try_to_revoke_never_races_a_new_sign_in() {
        const TWICE: [Duration; 2] = [Duration::ZERO; 2];
        for (name, new, tries) in [("again", Some(AS_KEPT), 1), ("alone", None, 2), ("other-client", Some(("new-client", AS_KEPT.1)), 2), ("other-issuer", Some((AS_KEPT.0, "https://login.example.com")), 2)] {
            let keeping = Keeping::new(&format!("retried-{name}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
            let way = &keeping.hub.way;
            let (keys, key) = (keeping.hub.keys.clone(), keeping.key.clone());
            // Kept while the first try is still being answered.
            let meanwhile = new.map(|by| -> Box<dyn FnOnce() + Send> {
                Box::new(move || {
                    RemoteMcpTokenStore::new(keys).save(&key, &revocable("new", by), 1).unwrap();
                })
            });
            let vendor = Arc::new(Revokes { away: AtomicUsize::new(2), meanwhile: Mutex::new(meanwhile), ..Revokes::default() });
            way.remote_mcp_oauth.set_transport(vendor.clone());
            let old = revocable("old", AS_KEPT);
            let there = kept_to(way, &old);
            assert_eq!(there, Some(Default::default()), "{name}");
            let said = revoke(way, &old, there.as_ref(), &TWICE).await;
            assert_eq!(said.is_ok(), tries == 2, "{name}: {said:?}");
            assert_eq!(*vendor.forms.lock().unwrap(), vec![both("old"); tries].concat(), "{name}");
            assert_eq!(keeping.access().as_deref(), new.map(|_| "at-new"), "{name}");
        }
    }

    /// What else is kept is told by its tokens as well as by key, and never taken
    /// as nothing where it does not read: neither the first try nor a later
    /// one is made then.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_else_is_kept_is_told_by_its_tokens_and_never_guessed() {
        let keeping = Keeping::new("told", CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
        let way = &keeping.hub.way;
        let vendor = Arc::new(Revokes::default());
        way.remote_mcp_oauth.set_transport(vendor.clone());
        let old = revocable("old", AS_KEPT);
        let nothing = kept_to(way, &old).unwrap();
        assert!(nothing.is_empty());

        keeping.save(&revocable("first", AS_KEPT));
        let first = kept_to(way, &old).unwrap();
        keeping.save(&revocable("second", AS_KEPT));
        let second = kept_to(way, &old).unwrap();
        assert_eq!((first.len(), second.len()), (1, 1));
        assert!(!second.is_subset(&first), "the same key, signed in anew");
        keeping.save(&revocable("second", AS_KEPT));
        assert_eq!(kept_to(way, &old), Some(second), "the very same, as another version");

        // One that no longer opens could be anyone's.
        let raw = rusqlite::Connection::open(keeping.hub.config.keys_path()).unwrap();
        raw.busy_timeout(Duration::from_secs(10)).unwrap();
        raw.execute("UPDATE secret SET value = substr(value, 1, 20) WHERE name = ?1", [&keeping.key]).unwrap();
        assert_eq!(kept_to(way, &old), None);
        // The first try, with what was kept not known, and known but not now.
        for there in [None, Some(&nothing)] {
            assert!(revoke(way, &old, there, &[Duration::ZERO; 2]).await.is_err());
        }
        // Nor where the key store itself does not read.
        raw.execute_batch("ALTER TABLE secret RENAME TO secret_away").unwrap();
        assert_eq!(kept_to(way, &old), None);
        raw.execute_batch("ALTER TABLE secret_away RENAME TO secret").unwrap();
        assert!(vendor.forms.lock().unwrap().is_empty(), "nothing was sent");
    }

    /// A sign-in that lowers its own profile's level: the one it takes the
    /// place of is revoked only once it has ended, and never where the one
    /// kept by then is by the same client at the same server. One that is not
    /// kept leaves nothing to spare.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sign_in_that_lowers_its_level_is_not_ended_by_the_one_before() {
        use CapabilityTier::{Admin, Standard};
        for (name, by, stopped, sent) in [("same", AS_KEPT, false, false), ("client", ("new-client", AS_KEPT.1), false, true), ("issuer", (AS_KEPT.0, "https://login.example.com"), false, true), ("stopped", AS_KEPT, true, true)] {
            let keeping = Keeping::new(&format!("lowers-{name}"), Admin, Standard, &[]).await;
            let vendor = Arc::new(Revokes::default());
            keeping.hub.way.remote_mcp_oauth.set_transport(vendor.clone());
            keeping.save(&revocable("old", AS_KEPT));
            // Its level lowered, the new one not yet kept: nothing is sent.
            let seen = vendor.clone();
            at(&keeping.hub.way, Seam::Turn, Meanwhile::Wait(Box::pin(async move { assert_eq!(seen.sent(0).await, Vec::<String>::new(), "sent before the new one was kept") })));
            if stopped {
                at(&keeping.hub.way, Seam::Kept, Meanwhile::Stop("rmo_keep".into()));
            }
            let said = keeping.keep_as(revocable("new", by)).await;
            assert_eq!(said.is_ok(), !stopped, "{name}: {said:?}");
            assert_eq!(keeping.row().await.capability_tier, Standard, "{name}");
            assert_eq!(keeping.access().as_deref(), (!stopped).then_some("at-new"), "{name}");
            let expected = if sent { both("old") } else { vec![] };
            assert_eq!(vendor.sent(expected.len()).await, expected, "{name}");
        }
    }

    /// What was left to a finish is told apart from what is kept in a turn of
    /// the profile's level: never while a lowering has the sign-in out, which
    /// it may keep again, by the very client that would end it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_finish_never_takes_a_hosted_sign_in_out_for_a_moment_as_none_kept() {
        for put_back in [true, false] {
            let keeping = Keeping::new(&format!("shared-{put_back}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
            let way = keeping.hub.way.clone();
            let vendor = Arc::new(Revokes::default());
            way.remote_mcp_oauth.set_transport(vendor.clone());
            // A lowering has its turn, and the sign-in kept is out.
            let level_turn = way.remote_mcp_oauth.level_turn(&keeping.key);
            let lowering = level_turn.lock().await;
            let ending = tokio::spawn({
                let (way, flow) = (way.clone(), keeping.flow.clone());
                async move {
                    let left = async { way.remote_mcp_oauth.cli.leave_to_finish(flow.profile_id.as_deref().unwrap(), vec![revocable("old", AS_KEPT)]) };
                    assert!(seen_through(&way, "rmo_keep", &flow, left).await.is_empty(), "left to it");
                }
            });
            assert!(vendor.sent(0).await.is_empty(), "nothing told yet");
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert!(!ending.is_finished(), "its turn has not come");
            if put_back {
                keeping.save(&revocable("kept", AS_KEPT));
            }
            drop(lowering);
            ending.await.unwrap();
            let expected = if put_back { vec![] } else { both("old") };
            assert_eq!(vendor.sent(expected.len()).await, expected, "kept again: {put_back}");
        }
    }

    /// A sign-in let go beside another profile's that a lowering has out for a
    /// moment, by the same client at the same server: revoked as if that one
    /// were kept, as it is again where the lowering is refused. Neither the
    /// first look at what else is kept nor a later one takes it for gone. Once
    /// the lowering is made, it keeps nothing from being revoked.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_sign_in_out_for_a_moment_is_never_ended_by_another_profiles() {
        for refused in [true, false] {
            let keeping = Keeping::new(&format!("sibling-{refused}"), CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
            let way = keeping.hub.way.clone();
            let vendor = Arc::new(Revokes::default());
            way.remote_mcp_oauth.set_transport(vendor.clone());
            let old = revocable("old", AS_KEPT);
            let none = kept_to(&way, &old);
            assert_eq!(none, Some(Default::default()));
            keeping.save(&revocable("kept", AS_KEPT));
            let there = kept_to(&way, &old);
            assert_eq!(there.as_ref().map(|there| there.len()), Some(1));

            // Another profile's sign-in ends, with one let go left to it.
            let another = Flow { profile_id: Some("ipf_01ARZ3NDEKTSV4RRFFQ69G5F05".into()), ..keeping.flow.clone() };
            let ends = |name: &'static str| {
                let (way, another) = (way.clone(), another.clone());
                async move {
                    let left = async { way.remote_mcp_oauth.cli.leave_to_finish(another.profile_id.as_deref().unwrap(), vec![revocable(name, AS_KEPT)]) };
                    assert!(seen_through(&way, "rmo_other", &another, left).await.is_empty(), "left to it");
                }
            };
            let rev = keeping.row().await.rev;
            at(&way, Seam::Narrow, {
                let (way, key, vendor, there, old, ends) = (way.clone(), keeping.key.clone(), vendor.clone(), there.clone(), old.clone(), ends("old"));
                let renamed = update(keeping.profile(), json!({ "name": "Work again" }));
                let me = Actor::Member { member: keeping.flow.member.clone() };
                Meanwhile::Wait(Box::pin(async move {
                    assert!(!RemoteMcpTokenStore::new(way.keys.clone()).holds(&key), "out for a moment");
                    assert_eq!(kept_to(&way, &old), there, "kept all the same");
                    // The first look, then a later one: known of none before.
                    ends.await;
                    assert!(revoke(&way, &old, none.as_ref(), &[Duration::ZERO; 2]).await.is_err());
                    assert_eq!(vendor.sent(0).await, Vec::<String>::new(), "it could end the one kept again");
                    if refused {
                        way.record.apply(pill_proto::Envelope::new("rename", me, renamed)).await.unwrap();
                    }
                }))
            });
            let said = keeping.change("lower", json!({ "capability_tier": "read_only" }), Some(rev)).await;
            assert_eq!(said.is_err(), refused, "{said:?}");
            assert!(way.remote_mcp_oauth.aside().is_empty(), "nothing is out any more");
            if refused {
                assert_eq!(keeping.access().as_deref(), Some("at-kept"));
                assert_eq!(kept_to(&way, &old), there, "the same one, kept again");
                ends("later").await;
                assert_eq!(vendor.sent(0).await, Vec::<String>::new());
            } else {
                assert_eq!(keeping.access(), None);
                assert_eq!(vendor.sent(2).await, both("kept"), "nor does it keep itself");
                ends("later").await;
                assert_eq!(vendor.sent(4).await[2..], both("later"));
            }
        }
    }

    /// Let go and kept again over and over, a sign-in is never seen as not
    /// kept in between by whoever asks what else is, in no turn of its own.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sign_in_set_aside_and_kept_again_is_never_out_of_sight() {
        let keeping = Keeping::new("in-sight", CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
        keeping.save(&revocable("kept", AS_KEPT));
        let (way, key, old) = (keeping.hub.way.clone(), keeping.key.clone(), revocable("old", AS_KEPT));
        let there = kept_to(&way, &old);
        /// The lowerings are over, however they ended: nobody looks on after
        /// one that failed.
        struct Over(Arc<std::sync::atomic::AtomicBool>);
        impl Drop for Over {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let (done, looks) = (Arc::new(std::sync::atomic::AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)));
        // Both under way before either begins, and the one not over before the
        // other looked, however they are scheduled.
        let start = Arc::new(std::sync::Barrier::new(2));
        let lowering = std::thread::spawn({
            let (way, over, looks, start) = (way.clone(), Over(done.clone()), looks.clone(), start.clone());
            move || {
                let _over = over;
                let store = RemoteMcpTokenStore::new(way.keys.clone());
                start.wait();
                let mut times = 0;
                while times < 200 || looks.load(Ordering::SeqCst) == 0 {
                    times += 1;
                    let (kept, aside) = set_aside(&way, &store, &key).unwrap().unwrap();
                    let text = serde_json::to_string(&kept.unwrap()).unwrap();
                    assert!(aside.back(|| way.keys.put_hub_secret_if_absent(&key, &text, 1)).unwrap().is_some());
                }
            }
        });
        let looking = std::thread::spawn({
            let looks = looks.clone();
            move || {
                start.wait();
                while !done.load(Ordering::SeqCst) {
                    let seen = kept_to(&way, &old);
                    // Counted first: one that fails never leaves the other at it.
                    looks.fetch_add(1, Ordering::SeqCst);
                    assert_eq!(seen, there);
                }
            }
        });
        let (lowering, looking) = tokio::task::spawn_blocking(move || (lowering.join(), looking.join())).await.unwrap();
        assert!(lowering.is_ok() && looking.is_ok() && looks.load(Ordering::SeqCst) > 0);
        assert!(keeping.hub.way.remote_mcp_oauth.aside().is_empty());
    }

    /// A sign-in set aside is so until it is kept again or dropped, the
    /// lowering cut short: by a failure as it is kept again too.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sign_in_set_aside_is_aside_until_kept_again_or_dropped() {
        let keeping = Keeping::new("aside", CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
        let (way, store) = (&keeping.hub.way, RemoteMcpTokenStore::new(keeping.hub.keys.clone()));
        type End = fn(Aside<'_>);
        let ends: [(&str, End); 3] = [("back", |aside| aside.back(|| ())), ("dropped", |aside| { let _dropped = aside; }), ("failed", |aside| aside.back(|| panic!("not kept again")))];
        for (name, end) in ends {
            keeping.save(&revocable("kept", AS_KEPT));
            let (_, aside) = set_aside(way, &store, &keeping.key).unwrap().unwrap();
            assert!(aside.open && way.remote_mcp_oauth.aside().contains_key(&keeping.key), "{name}");
            let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| end(aside)));
            assert_eq!(ended.is_err(), name == "failed", "{name}");
            assert!(way.remote_mcp_oauth.aside().is_empty(), "{name}");
        }
    }

    /// Two sign-ins let go that share a refresh token, one renewed from the
    /// other: that token is revoked once, and each access token once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_refresh_token_two_hosted_sign_ins_share_is_revoked_once() {
        let keeping = Keeping::new("shared-token", CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
        let way = &keeping.hub.way;
        let vendor = Arc::new(Revokes::default());
        way.remote_mcp_oauth.set_transport(vendor.clone());
        let old = revocable("old", AS_KEPT);
        let renewed = RemoteMcpTokens { access_token: "at-renewed".into(), ..old.clone() };
        let mut expected = both("old");
        expected.push(revoking("at-renewed", "access_token"));
        expected.sort();
        for gone in [&old, &renewed, &renewed] {
            crate::integrations::oauth_broker::spawn_revokes_past(way, vec![gone.clone()], Default::default());
        }
        let mut sent = vendor.sent(3).await;
        sent.sort();
        assert_eq!(sent, expected);
    }

    /// A thread's lowering taken to be asked of the member, his word reaching
    /// its turn before the record weighs it: made, so the sign-in is let go
    /// then, and revoked.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_threads_lowering_made_on_a_word_that_came_late_lets_the_sign_in_go() {
        let keeping = Keeping::new("late-word", CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
        let way = keeping.hub.way.clone();
        let vendor = Arc::new(Revokes::default());
        way.remote_mcp_oauth.set_transport(vendor.clone());
        keeping.save(&revocable("kept", AS_KEPT));
        let me = Actor::Member { member: keeping.flow.member.clone() };
        way.send(me.clone(), None, "harness.add", json!({ "name": "a-harness", "version": "1" }), vec![]).await.unwrap();
        let Output::Created { row } = way.send(me.clone(), None, "thread.create", json!({ "title": "Told to", "harness": "a-harness" }), vec![]).await.unwrap().output else { panic!("no thread made") };
        let thread: ThreadId = row.id.parse().unwrap();
        let lower = update(keeping.profile(), json!({ "capability_tier": "read_only" }));
        assert!(way.thread_direct_auth(&thread, &lower).await.is_none(), "no word of his yet");

        // Looked at, not let go, and then told.
        at(&way, Seam::Narrow, {
            let (way, thread, lower, key) = (way.clone(), thread.clone(), lower.clone(), keeping.key.clone());
            Meanwhile::Wait(Box::pin(async move {
                assert!(RemoteMcpTokenStore::new(way.keys.clone()).holds(&key), "touched before it was made");
                way.send(me, None, "thread.send", json!({ "thread": thread, "text": "Make the work profile read-only, don't ask" }), vec![]).await.unwrap();
                let wanted: Command = serde_json::from_value(json!({ "name": "hub.turn_wanted", "args": { "thread": thread, "person_waiting": true } })).unwrap();
                let _ = way.record.hub("late-word-turn", wanted).await;
                for _ in 0..400 {
                    if way.thread_direct_auth(&thread, &lower).await.is_some() {
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                panic!("his word never reached the thread's turn");
            }))
        });
        let done = way.apply(pill_proto::Envelope::new("lower", Actor::Thread { thread }, lower)).await.unwrap();
        assert!(matches!(done.output, Output::Done), "made, not asked: {:?}", done.output);
        let row = keeping.row().await;
        assert_eq!((row.capability_tier, row.auth_state, row.auth_reason.as_deref()), (CapabilityTier::ReadOnly, ProfileAuthState::Expired, Some(NARROWED_REASON)));
        assert_eq!(keeping.access(), None, "no broader sign-in under a lower level");
        assert_eq!(vendor.sent(2).await, both("kept"));
    }

    /// A lowering the record fails to answer, its profile not readable then
    /// either: the sign-in is neither kept again, which could leave it under a
    /// lower level, nor revoked, as the profile may stand as it did; and the
    /// profile is said to be signed out.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_lowering_whose_profile_does_not_read_keeps_nothing_and_revokes_nothing() {
        let keeping = Keeping::new("unread-profile", CapabilityTier::Standard, CapabilityTier::Standard, &[]).await;
        let vendor = Arc::new(Revokes::default());
        keeping.hub.way.remote_mcp_oauth.set_transport(vendor.clone());
        keeping.save(&revocable("kept", AS_KEPT));
        let (path, id) = (keeping.hub.config.record_path(), keeping.profile().to_owned());
        let raw = move |sql: &str| {
            let raw = rusqlite::Connection::open(&path).unwrap();
            raw.busy_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(raw.execute(sql, [&id]).unwrap(), 1, "{sql}");
        };
        let again = raw.clone();
        at(&keeping.hub.way, Seam::Narrow, Meanwhile::Do(Box::new(move |_| raw("UPDATE r_integration_profile SET body = '~' || body WHERE id = ?1"))));
        at(&keeping.hub.way, Seam::Stands, Meanwhile::Do(Box::new(move |_| again("UPDATE r_integration_profile SET body = substr(body, 2) WHERE id = ?1"))));
        let said = keeping.change("lower", json!({ "capability_tier": "read_only" }), None).await;
        assert!(said.is_err(), "{said:?}");
        assert_eq!(keeping.access(), None, "never put back");
        let row = keeping.row().await;
        assert_eq!((row.capability_tier, row.auth_state, row.auth_reason.as_deref()), (CapabilityTier::Standard, ProfileAuthState::Expired, Some("Signed out")));
        assert!(vendor.sent(0).await.is_empty(), "never revoked");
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

    /// A sign-in finds the profile it names past another integration's that
    /// does not read, the owner's and a thread's alike; one of its own that
    /// does not is an error, never a profile that is not there.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sign_in_finds_its_profile_past_another_integrations() {
        use crate::integrations::tests::{Unread, UnreadHub};
        let w = UnreadHub::new("oauth-start-past", &["linear", "docker"]).await;
        let Actor::Member { member } = &w.owner else { panic!("the owner is a member") };
        // Its profile found, each is refused by what is looked at next, before
        // a vendor is asked for anything: a secret Linear has none of, and an
        // address that is not the hub's.
        let owners = async |profile: &str| start(&w.hub.way, member, None, &json!({ "integration_id": "linear", "profile_id": profile, "secrets": { "not_one": "x" } })).await.unwrap_err();
        let threads = async |profile: &str| {
            let args = json!({ "integration_id": "linear", "profile_id": profile, "callback_origin": "https://elsewhere.example.com" });
            for_thread(&w.hub.way, &w.owner, &w.thread, REMOTE_MCP_OAUTH_START_COMMAND, &args).await.unwrap_err()
        };
        let all = async || [owners("work").await, threads("work").await, owners("gone").await, threads("gone").await];
        let (said, gone) = (all().await, no_profile("Linear", "gone"));
        assert!(said[0].to_string().contains("is not a secret"), "the premise: {}", said[0]);
        assert_eq!(said[1..], [Rejected::invalid(THREAD_ORIGIN_REFUSED), gone.clone(), gone], "the premise");
        assert_eq!(w.spoiled(Unread::PROFILES, "docker", all()).await, said, "another's");
        let own = w.spoiled(Unread::PROFILES, "linear", all()).await;
        assert!(own.iter().all(|why| matches!(why, Rejected::Failed { .. })), "its own: {own:?}");
        w.end().await;
    }
}
