//! Antigravity's loopback Cloud Code proxy: how a leased Antigravity
//! sign-in is renewed under a live `agy_acp_server` without ending it.
//!
//! A lease of pill-router's (`pill-router:*`) has no refresh token: the hub
//! renews it and sends the node a new grant before it lapses. Antigravity's
//! server reads `acp_token.json` once, as it starts, and keeps the token in
//! memory; its bundled `google-auth` ignores any `token_uri` the grant
//! names, so a refresh can never be pointed anywhere but Google. What it
//! does honour is `AGY_ACP_CCPA_BASE_URL`: every Cloud Code call after its
//! startup onboarding (`v1internal:streamGenerateContent`,
//! `v1internal:generateContent`, `v1internal/<operation>`) goes there, and
//! a loopback address is never sent through an ambient proxy.
//!
//! So a run on a leased account is given this proxy's address
//! ([`base_url`], set by [`crate::settings`]), and its `acp_token.json` is
//! written with a far expiry ([`SENTINEL_EXPIRY`], by [`crate::grants`]):
//! the server never thinks its token lapsed, and never tries to refresh
//! it. Each call it makes here is passed on to Cloud Code with the newest
//! token of the same account ([`publish`]) in place of the one it sent.
//! The hub's own Google sign-in is served the same way where it comes with
//! no refresh token: in a cloud sandbox or on an Agent-Managed server.
//!
//! - It listens on `127.0.0.1` only, at a path of its own
//!   (`/r/<secret>`, 32 random bytes): a request without it is refused, and
//!   the secret is never logged, shown in `Debug`, or put in an answer.
//! - A request must carry a token the node handed the same account
//!   ([`ActiveLease::accepted_token_digests`]), or one of an account the
//!   lease rotated away from ([`DrainingLease`]): that one is sent on with
//!   its own account's newest token until [`DRAIN_MARGIN_MS`] before it
//!   lapses, never with the account leased now, so a process started on it
//!   finishes its turn. One of an account no longer draining (lapsed, or
//!   let go of past [`MAX_DRAINING_LEASES`]), one the node never handed
//!   out, or any at all once the lease is taken back ([`revoke`]) is
//!   refused `410` (`UNAVAILABLE`): `agy` gives up on it at once rather
//!   than retrying a bearer that never becomes valid again. Not `401`: the
//!   hub would take that as the account's token refused, and spoil a
//!   healthy lease. A token of the lease leased now, lapsed before the
//!   hub's renewal, is refused `410` too: the hub reads its words as the
//!   node's own lapse, drops the stale lease and runs the turn again on a
//!   fresh one, never reporting the account refused.
//! - Every refusal `agy` can meet mid-turn words its `error.message` as
//!   `⚠ request failed (code <passing status>): …`, which `agy` streams as
//!   its reply: the hub fails the turn on it
//!   ([`zeron_proto::bare_request_failed`]) instead of settling it done.
//! - The request's body (bounded in size and time) is read before any
//!   refusal of its token, so a caller still sending it reads the answer,
//!   never a reset connection.
//! - Only `GET` and `POST` to `/v1internal:*` and `/v1internal/*`, with a
//!   loopback `Host`, no upgrade and no absolute-form target.
//! - A call on the lease leased now, within a minute of its expiry, waits
//!   (once per lease version before its expiry, and once more at or past
//!   it) up to [`DEFAULT_WAIT_FOR_RENEWAL`] for the hub's renewal; a
//!   draining account's never waits, since the hub renews no account it
//!   rotated away from.
//! - Hop-by-hop headers, `Host` and the caller's `Authorization` are
//!   dropped; the answer streams back piece by piece, with no total
//!   timeout (a turn's event stream may run for minutes).
//! - One request per connection, at most [`MAX_CONNECTIONS`] at once, and
//!   a connection that sends no headers within [`HEADER_READ_TIMEOUT`] is
//!   dropped, so idle sockets never hold the proxy's slots.
//! - No token, header value or secret is ever logged.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::convert::Infallible;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, StreamBody, combinators::UnsyncBoxBody};
use hyper::body::{Frame, Incoming};
use hyper::{Request, Response, StatusCode};
use pill_proto::sandbox_tunnel::{REQ_BODY_MAX, check_path, strip_hop_by_hop};
use pill_proto::wire::TurnGrant;

use crate::harness_tools::Paths;

/// The expiry a proxied lease's `acp_token.json` is written with: far
/// enough that Antigravity's server never thinks its token lapsed.
pub const SENTINEL_EXPIRY: &str = "2099-01-01T00:00:00Z";
/// The variable Antigravity's server reads its Cloud Code origin from.
pub const BASE_URL_ENV: &str = "AGY_ACP_CCPA_BASE_URL";
/// Cloud Code's origin for an account on Google's consumer terms.
const DEFAULT_UPSTREAM: &str = "https://daily-cloudcode-pa.googleapis.com";
/// Cloud Code's origin for an account on Google Cloud's terms.
const PROD_UPSTREAM: &str = "https://cloudcode-pa.googleapis.com";
/// Where an account's terms are read from.
const LOAD_CODE_ASSIST_URL: &str = "https://cloudcode-pa.googleapis.com/v1internal:loadCodeAssist";
/// The most connections served at once.
pub const MAX_CONNECTIONS: usize = 256;
/// How long a connection has to send its request's headers.
const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a request's body may take to arrive.
const REQUEST_BODY_TIMEOUT: Duration = Duration::from_secs(30);
/// How long Cloud Code may send nothing at all, its answer's head or a
/// piece of its body, before the request is let go.
const UPSTREAM_READ_TIMEOUT: Duration = Duration::from_secs(600);
/// How long reaching Cloud Code may take before a request fails.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// How long reading an account's terms may take.
const LOAD_CODE_ASSIST_TIMEOUT: Duration = Duration::from_secs(5);
/// A lease this close to its expiry waits for the hub's renewal first.
const RENEWAL_WAIT_THRESHOLD_SECS: i64 = 60;
/// How long a request waits for the hub's renewal at most.
const DEFAULT_WAIT_FOR_RENEWAL: Duration = Duration::from_secs(15);
/// The most token digests one account's lease keeps accepting: a process
/// started on one older than all of them is refused, and started again.
const MAX_ACCEPTED_DIGESTS: usize = 4096;
/// The most rotated-out accounts' leases kept draining at once: the oldest
/// is let go first.
const MAX_DRAINING_LEASES: usize = 8;
/// A draining lease stops being served this long before it lapses: a call
/// sent on so close to the end could reach Google (after a connect, a read
/// of the account's terms, or a clock a little off) with its token already
/// lapsed, and its `401` would read as the account refused.
const DRAIN_MARGIN_MS: i64 = 15_000;
/// The least a draining lease must have left for a process on it to be kept
/// for one more turn ([`is_spent_digest`]): the time left the hub asks of a
/// lease it hands a new turn (pill-hub's `grant_broker::REUSE_LEFT_MS`). A
/// turn may wait that long on a job or a timer, and a drain is never
/// renewed under it.
const DRAIN_KEEPS_TURN_MS: i64 = 30 * 60_000;

type Body = UnsyncBoxBody<Bytes, std::io::Error>;

/// The clock the proxy reads a lease's time left by, in Unix milliseconds.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// How a proxy runs: [`Config::default`] in a node; a test names its own
/// upstreams, limits and clock ([`start_with_config`]).
#[derive(Clone)]
pub struct Config {
    /// Every request goes to this origin, the account's terms never read.
    pub fixed_upstream: Option<String>,
    /// Where an account's terms are read (`v1internal:loadCodeAssist`).
    pub load_code_assist_url: String,
    /// The origin for an account on Google Cloud's terms.
    pub prod_upstream: String,
    /// The origin for any other account, or when its terms can't be read.
    pub daily_upstream: String,
    pub max_connections: usize,
    pub header_read_timeout: Duration,
    pub wait_for_renewal: Duration,
    /// Never through an ambient proxy (a test's loopback upstreams).
    pub direct: bool,
    pub now_ms: Clock,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            fixed_upstream: None,
            load_code_assist_url: LOAD_CODE_ASSIST_URL.to_owned(),
            prod_upstream: PROD_UPSTREAM.to_owned(),
            daily_upstream: DEFAULT_UPSTREAM.to_owned(),
            max_connections: MAX_CONNECTIONS,
            header_read_timeout: HEADER_READ_TIMEOUT,
            wait_for_renewal: DEFAULT_WAIT_FOR_RENEWAL,
            direct: false,
            now_ms: Arc::new(crate::node::now_ms),
        }
    }
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("fixed_upstream", &self.fixed_upstream)
            .field("prod_upstream", &self.prod_upstream)
            .field("daily_upstream", &self.daily_upstream)
            .field("max_connections", &self.max_connections)
            .field("header_read_timeout", &self.header_read_timeout)
            .field("wait_for_renewal", &self.wait_for_renewal)
            .finish_non_exhaustive()
    }
}

/// The lease runs on this node are given now: its account, its newest
/// token, and every token of the same account handed out before (a process
/// started on any of them is still served, with the newest).
struct ActiveLease {
    account: String,
    token: String,
    token_digest: String,
    expires_at_ms: i64,
    version: u64,
    /// The digests ([`TurnGrant::token_digest_of`]) of every token of this
    /// account handed out since it became the lease: moved to a
    /// [`DrainingLease`] when the account changes, cleared when the lease is
    /// taken back.
    accepted_token_digests: HashSet<String>,
    /// The account's Cloud Code origin, once read.
    resolved_upstream: Option<String>,
    /// The lease version a request within [`RENEWAL_WAIT_THRESHOLD_SECS`]
    /// of its expiry already waited for the hub's renewal of: at most one
    /// such wait per `(account, version)`.
    waited_late: Option<(String, u64)>,
    /// The lease version a request at or past its expiry already waited
    /// for the hub's renewal of: kept apart from [`Self::waited_late`], so
    /// a wait spent a minute early never leaves a call at the lapse itself
    /// refused without one bounded wait of its own.
    waited_expired: Option<(String, u64)>,
}

/// A lease rotated to another account while its own token still lasts:
/// processes started on any of its tokens finish on its newest one until
/// [`DRAIN_MARGIN_MS`] before it lapses, never given the new account's (their `cloudaicompanionProject`
/// and their turn's grant are this account's). Never renewed, never a new
/// process's.
struct DrainingLease {
    account: String,
    token: String,
    token_digest: String,
    expires_at_ms: i64,
    accepted_token_digests: HashSet<String>,
    resolved_upstream: Option<String>,
}

/// The lease the node holds now, and the accounts rotated out of it still
/// draining (oldest first, at most [`MAX_DRAINING_LEASES`]). Draining is
/// always empty while no lease is held: a take-back clears both.
#[derive(Default)]
struct LeaseState {
    active: Option<ActiveLease>,
    draining: VecDeque<DrainingLease>,
}

impl LeaseState {
    fn clear(&mut self) -> bool {
        let had = self.active.is_some() || !self.draining.is_empty();
        self.active = None;
        self.draining.clear();
        had
    }

    /// Keeps `lease`, rotated out of, draining until it lapses
    /// ([`drains_at`]): one entry per `(account, newest token)`, the newest
    /// last, so a later stint of the same account is an entry of its own,
    /// its processes never sent on with another stint's token.
    fn drain(&mut self, lease: ActiveLease) {
        tracing::info!(account = %lease.account, "Antigravity's Cloud Code proxy: a lease rotated out drains until it lapses");
        let ActiveLease { account, token, token_digest, expires_at_ms, mut accepted_token_digests, mut resolved_upstream, .. } = lease;
        let same = self.draining.iter().position(|entry| entry.account == account && entry.token_digest == token_digest);
        if let Some(older) = same.and_then(|at| self.draining.remove(at)) {
            for digest in older.accepted_token_digests {
                if accepted_token_digests.len() >= MAX_ACCEPTED_DIGESTS {
                    break;
                }
                accepted_token_digests.insert(digest);
            }
            resolved_upstream = resolved_upstream.or(older.resolved_upstream);
            self.draining.push_back(DrainingLease { account, token, token_digest, expires_at_ms: expires_at_ms.max(older.expires_at_ms), accepted_token_digests, resolved_upstream });
            return;
        }
        while self.draining.len() >= MAX_DRAINING_LEASES {
            if let Some(evicted) = self.draining.pop_front() {
                tracing::info!(account = %evicted.account, "Antigravity's Cloud Code proxy: the oldest draining lease is let go before it lapses, past the most kept");
            }
        }
        self.draining.push_back(DrainingLease { account, token, token_digest, expires_at_ms, accepted_token_digests, resolved_upstream });
    }

    /// The draining lease that took `incoming` and is still served at
    /// `now` ([`drains_at`]), the newest first.
    fn draining_of(&self, incoming: &str, now: i64) -> Option<&DrainingLease> {
        self.draining.iter().rev().find(|entry| drains_at(entry.expires_at_ms, now) && entry.accepted_token_digests.contains(incoming))
    }
}

/// Whether a lease lapsing at `expires_at_ms` is still served as draining
/// at `now`: more than [`DRAIN_MARGIN_MS`] before it lapses.
fn drains_at(expires_at_ms: i64, now: i64) -> bool {
    expires_at_ms - now > DRAIN_MARGIN_MS
}

struct Proxy {
    port: u16,
    /// Never logged, never in `Debug` or an answer.
    secret: String,
    config: Config,
    client: reqwest::Client,
    lease: Mutex<LeaseState>,
    /// Woken on every [`publish`] and [`revoke`].
    changed: tokio::sync::Notify,
    /// One read of an account's terms at a time.
    resolving: tokio::sync::Mutex<()>,
    accept: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl std::fmt::Debug for Proxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Proxy").field("port", &self.port).field("config", &self.config).finish_non_exhaustive()
    }
}

/// One node folder's proxy, and how many guards hold it.
struct Entry {
    proxy: Arc<Proxy>,
    holders: usize,
}

/// Each node folder's proxy, by its `paths.data`: one node's, in a node;
/// never one test's another's.
static PROXIES: Mutex<BTreeMap<PathBuf, Entry>> = Mutex::new(BTreeMap::new());

fn proxy_of(paths: &Paths) -> Option<Arc<Proxy>> {
    PROXIES.lock().unwrap_or_else(PoisonError::into_inner).get(&paths.data).map(|entry| entry.proxy.clone())
}

/// Keeps a node folder's proxy listening: dropped (the last of them), it
/// stops, and its folder's runs are given none.
#[must_use]
pub struct ProxyGuard {
    data: PathBuf,
    proxy: Arc<Proxy>,
}

impl std::fmt::Debug for ProxyGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProxyGuard").field("data", &self.data).field("port", &self.proxy.port).finish()
    }
}

impl Drop for ProxyGuard {
    fn drop(&mut self) {
        let mut proxies = PROXIES.lock().unwrap_or_else(PoisonError::into_inner);
        let last = match proxies.get_mut(&self.data) {
            Some(entry) if Arc::ptr_eq(&entry.proxy, &self.proxy) => {
                entry.holders = entry.holders.saturating_sub(1);
                entry.holders == 0
            }
            _ => false,
        };
        if last {
            proxies.remove(&self.data);
        }
        drop(proxies);
        if last {
            self.proxy.lease.lock().unwrap_or_else(PoisonError::into_inner).clear();
            self.proxy.changed.notify_waiters();
            if let Some(accept) = self.proxy.accept.lock().unwrap_or_else(PoisonError::into_inner).take() {
                accept.abort();
            }
        }
    }
}

/// Starts the proxy of the node folder `paths.data` (once: a second start
/// holds the same one), listening on `127.0.0.1` at a port the system picks.
pub async fn start(paths: &Paths) -> anyhow::Result<ProxyGuard> {
    start_with_config(paths, Config::default()).await
}

/// [`start`], run as `config` says (a test's upstreams, limits and clock).
/// A proxy already running for the folder is held as it is.
pub async fn start_with_config(paths: &Paths, config: Config) -> anyhow::Result<ProxyGuard> {
    if let Some(guard) = hold(paths) {
        return Ok(guard);
    }
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let addr = listener.local_addr()?;
    anyhow::ensure!(addr.ip().is_loopback(), "Antigravity's Cloud Code proxy must listen on loopback, not {addr}");
    let secret = random_secret()?;
    let mut client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(CONNECT_TIMEOUT)
        // A silent upstream lets its slot go; a live stream never lapses.
        .read_timeout(UPSTREAM_READ_TIMEOUT)
        .pool_idle_timeout(Duration::from_secs(30));
    if config.direct {
        client = client.no_proxy();
    }
    // No total timeout: a turn's event stream may run for many minutes.
    let client = client.build()?;
    let proxy = Arc::new(Proxy {
        port: addr.port(),
        secret,
        config,
        client,
        lease: Mutex::new(LeaseState::default()),
        changed: tokio::sync::Notify::new(),
        resolving: tokio::sync::Mutex::new(()),
        accept: Mutex::new(None),
    });
    {
        let mut proxies = PROXIES.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = proxies.get_mut(&paths.data) {
            // Started meanwhile by another: that one is held, this one let go.
            entry.holders += 1;
            return Ok(ProxyGuard { data: paths.data.clone(), proxy: entry.proxy.clone() });
        }
        proxies.insert(paths.data.clone(), Entry { proxy: proxy.clone(), holders: 1 });
    }
    let accept = tokio::spawn(accept_loop(listener, Arc::downgrade(&proxy)));
    *proxy.accept.lock().unwrap_or_else(PoisonError::into_inner) = Some(accept);
    tracing::info!(port = addr.port(), "Antigravity's Cloud Code proxy listening on loopback");
    Ok(ProxyGuard { data: paths.data.clone(), proxy })
}

fn hold(paths: &Paths) -> Option<ProxyGuard> {
    let mut proxies = PROXIES.lock().unwrap_or_else(PoisonError::into_inner);
    let entry = proxies.get_mut(&paths.data)?;
    entry.holders += 1;
    Some(ProxyGuard { data: paths.data.clone(), proxy: entry.proxy.clone() })
}

/// 32 bytes from the system's secure random source (`getrandom`, on every
/// OS: `/dev/urandom` is not there on Windows), as hex.
fn random_secret() -> anyhow::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|err| anyhow::anyhow!("no random bytes: {err}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// What a leased Antigravity run is given as [`BASE_URL_ENV`]:
/// `http://127.0.0.1:<port>/r/<secret>`. None where the node folder's proxy
/// is not running.
pub fn base_url(paths: &Paths) -> Option<String> {
    proxy_of(paths).map(|proxy| format!("http://127.0.0.1:{}/r/{}", proxy.port, proxy.secret))
}

/// Whether the node folder's proxy is running.
pub fn is_active(paths: &Paths) -> bool {
    proxy_of(paths).is_some()
}

/// Whether the folder's proxy would still send on a call of a process
/// started on the token whose digest ([`TurnGrant::token_digest_of`]) is
/// `digest`: a token of the lease held now (even one at or past its expiry,
/// whose calls wait for the hub's renewal), or of an account rotated out
/// that still drains ([`drains_at`]), as [`Proxy::authorize`] reads it.
/// False once no lease takes it (taken back, its drain lapsed or let go
/// past [`MAX_DRAINING_LEASES`], or an earlier stint of an account leased
/// again): every call of that process is refused for good (`410`
/// ROTATED/REVOKED), unlike a held lease's lapse (`410` EXPIRED, which
/// the hub's renewal ends). True where the folder's proxy is not running
/// (nothing here to say it is refused).
pub(crate) fn accepts_digest(paths: &Paths, digest: &str) -> bool {
    let Some(proxy) = proxy_of(paths) else { return true };
    let state = proxy.lease.lock().unwrap_or_else(PoisonError::into_inner);
    let now = proxy.now_ms();
    state.active.as_ref().is_some_and(|lease| lease.accepted_token_digests.contains(digest)) || state.draining_of(digest, now).is_some()
}

/// Whether a process started on the token whose digest is `digest` may take
/// no further turn: no lease takes that token any more ([`accepts_digest`]),
/// or only one rotated out does, with less than [`DRAIN_KEEPS_TURN_MS`] of
/// its drain left, so a turn begun in it would most likely be refused `410`
/// ROTATED before it ends. Both are read under one lock of the lease: a
/// drain that lapses or is let go meanwhile is never missed between two
/// looks. False for a token of the lease held now (the hub renews that one),
/// and where the folder's proxy is not running.
pub(crate) fn is_spent_digest(paths: &Paths, digest: &str) -> bool {
    let Some(proxy) = proxy_of(paths) else { return false };
    let state = proxy.lease.lock().unwrap_or_else(PoisonError::into_inner);
    let now = proxy.now_ms();
    let active = state.active.as_ref().is_some_and(|lease| lease.accepted_token_digests.contains(digest));
    !active && state.draining_of(digest, now).is_none_or(|entry| entry.expires_at_ms - DRAIN_MARGIN_MS - now < DRAIN_KEEPS_TURN_MS)
}

/// The hub's lease of `account` is `token` now, lapsing at `expires_at_ms`
/// (`version`): calls from processes started on any token of the same
/// account are sent on with it from now. A lease of another account
/// replaces the one before, which drains: its processes are sent on with
/// its own newest token until it lapses (never with this account's), and a
/// new process is only ever this one's. Wakes any request waiting for a
/// renewal.
pub fn publish(paths: &Paths, account: &str, token: &str, expires_at_ms: i64, version: u64) {
    let Some(proxy) = proxy_of(paths) else { return };
    let digest = TurnGrant::token_digest_of(token);
    let now = proxy.now_ms();
    {
        let mut state = proxy.lease.lock().unwrap_or_else(PoisonError::into_inner);
        state.draining.retain(|entry| drains_at(entry.expires_at_ms, now));
        match state.active.as_mut() {
            Some(held) if held.account == account => {
                if held.accepted_token_digests.len() >= MAX_ACCEPTED_DIGESTS && !held.accepted_token_digests.contains(&digest) {
                    held.accepted_token_digests.clear();
                    held.accepted_token_digests.insert(held.token_digest.clone());
                }
                held.accepted_token_digests.insert(digest.clone());
                held.token = token.to_owned();
                held.token_digest = digest;
                held.expires_at_ms = expires_at_ms;
                held.version = version;
            }
            _ => {
                if let Some(before) = state.active.take()
                    && drains_at(before.expires_at_ms, now)
                {
                    state.drain(before);
                }
                // Its origin, if it drains (an account coming back): never
                // its tokens, which stay its first lease's.
                let resolved_upstream = state.draining.iter().rev().find(|entry| entry.account == account).and_then(|entry| entry.resolved_upstream.clone());
                state.active = Some(ActiveLease {
                    account: account.to_owned(),
                    token: token.to_owned(),
                    token_digest: digest.clone(),
                    expires_at_ms,
                    version,
                    accepted_token_digests: HashSet::from([digest]),
                    resolved_upstream,
                    waited_late: None,
                    waited_expired: None,
                });
            }
        }
    }
    proxy.changed.notify_waiters();
}

/// The lease is taken back: every request is refused from now, those
/// waiting for a renewal and those of accounts still draining included.
pub fn revoke(paths: &Paths) {
    let Some(proxy) = proxy_of(paths) else { return };
    let had = proxy.lease.lock().unwrap_or_else(PoisonError::into_inner).clear();
    proxy.changed.notify_waiters();
    if had {
        tracing::info!("Antigravity's Cloud Code proxy: the lease was taken back");
    }
}

/// Whether the folder's proxy's lease (the active one, never a draining
/// one) takes `token` now (a test's look).
#[cfg(test)]
pub(crate) fn accepts(paths: &Paths, token: &str) -> bool {
    let Some(proxy) = proxy_of(paths) else { return false };
    let digest = TurnGrant::token_digest_of(token);
    proxy.lease.lock().unwrap_or_else(PoisonError::into_inner).active.as_ref().is_some_and(|lease| lease.accepted_token_digests.contains(&digest))
}

/// Whether a rotated-out account's lease, still lasting, takes `token` now
/// (a test's look).
#[cfg(test)]
pub(crate) fn accepts_draining(paths: &Paths, token: &str) -> bool {
    let Some(proxy) = proxy_of(paths) else { return false };
    let digest = TurnGrant::token_digest_of(token);
    let now = proxy.now_ms();
    proxy.lease.lock().unwrap_or_else(PoisonError::into_inner).draining_of(&digest, now).is_some()
}

/// The lease the folder's proxy holds: its account, its newest token's
/// digest, its expiry and version.
pub(crate) fn lease_of(paths: &Paths) -> Option<(String, String, i64, u64)> {
    let proxy = proxy_of(paths)?;
    let state = proxy.lease.lock().unwrap_or_else(PoisonError::into_inner);
    state.active.as_ref().map(|lease| (lease.account.clone(), lease.token_digest.clone(), lease.expires_at_ms, lease.version))
}

/// What a request is sent on with: the lease as it stands, or the draining
/// lease of the account its process was started on.
struct Current {
    account: String,
    token: String,
    token_digest: String,
    /// The node's lease now, not a draining one.
    is_active: bool,
}

/// Why a request was refused before it was sent on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refused {
    /// No lease held: taken back, or the sandbox put to sleep.
    Revoked,
    /// A token the lease does not take: another account's (rotated out and
    /// lapsed, or let go of), or one the node never handed out.
    Rotated,
    /// The lease lapsed before the hub's renewal came.
    Expired,
}

/// A lease taken back or rotated: answered `410 Gone`, since the old
/// process's bearer never becomes valid again, and `agy`'s Cloud Code
/// client fails a `410` on its first attempt where it retries a `5xx` for
/// half a minute. `agy` (`api_errors.py`) streams `error.message` alone,
/// word for word, as its reply: `⚠ request failed (code 502): …` is
/// [`zeron_proto::bare_request_failed`], after tool calls too, so the hub
/// runs the turn again as a provider's passing fault, and none of the
/// words it takes for a refused token (`401`, `unauthorized`,
/// `unauthenticated`, `invalid_grant`, `invalid_token`, `token expired`)
/// is in it.
const REVOKED: &str = "⚠ request failed (code 502): Antigravity leased grant revoked on node.";
const ROTATED: &str = "⚠ request failed (code 502): Antigravity leased grant rotated on node.";
/// A real lapse of the node's lease, answered `410` like a rotation:
/// [`zeron_proto::bare_request_failed`] fails the turn (after tool calls
/// too) instead of settling it done, and the hub reads these words
/// (`grant_broker::is_local_lease_expired`) as the node's own lapse, never
/// the account refused: it drops the stale lease and runs the turn again
/// on a fresh one. No `HTTP 401` in it, so no older classifier takes it
/// for a refused token by its status.
const EXPIRED: &str = "⚠ request failed (code 502): Antigravity leased token expired before renewal.";
/// Cloud Code out of reach, or its call cut: answered `502`, which `agy`
/// retries, worded as a passing fault should its retries run out.
const UNREACHABLE: &str = "⚠ request failed (code 502): Cloud Code could not be reached.";
const UPSTREAM_FAILED: &str = "⚠ request failed (code 502): the request to Cloud Code failed.";
const HEADERS_FAILED: &str = "⚠ request failed (code 502): Cloud Code's headers could not be passed on.";
/// A body that did not arrive in time: answered `408`, worded as a `504`,
/// a passing fault to the hub.
const BODY_TIMEOUT: &str = "⚠ request failed (code 504): the request's body did not arrive in time.";

impl Refused {
    fn response(self) -> Response<Body> {
        match self {
            Refused::Revoked => refuse(StatusCode::GONE, "UNAVAILABLE", REVOKED),
            Refused::Rotated => refuse(StatusCode::GONE, "UNAVAILABLE", ROTATED),
            Refused::Expired => refuse(StatusCode::GONE, "UNAVAILABLE", EXPIRED),
        }
    }
}

impl Proxy {
    fn now_ms(&self) -> i64 {
        (self.config.now_ms)()
    }

    fn late(&self, lease: &ActiveLease) -> bool {
        self.late_at(lease.expires_at_ms)
    }

    fn late_at(&self, expires_at_ms: i64) -> bool {
        expires_at_ms - self.now_ms() <= RENEWAL_WAIT_THRESHOLD_SECS * 1000
    }

    /// The lease a request carrying `incoming` (its token's digest) is sent
    /// on with, once any wait for the hub's renewal is over; or why not. A
    /// token of an account rotated out is sent on with that account's lease
    /// while it lasts, never waiting: the hub renews no account it rotated
    /// out of.
    async fn authorize(&self, incoming: &str) -> Result<Current, Refused> {
        let wait = {
            let mut state = self.lease.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(lease) = state.active.as_mut() else { return Err(Refused::Revoked) };
            if lease.accepted_token_digests.contains(incoming) {
                let key = (lease.account.clone(), lease.version);
                // A wait before the lapse and one at it are counted apart:
                // one spent a minute early never leaves a call at the lapse
                // refused without a bounded wait of its own.
                let expired = lease.expires_at_ms <= self.now_ms();
                let waited = if expired { &mut lease.waited_expired } else { &mut lease.waited_late };
                let wait = self.late_at(lease.expires_at_ms) && waited.as_ref() != Some(&key);
                if wait {
                    *waited = Some(key.clone());
                }
                wait.then_some(key)
            } else {
                None
            }
        };
        if let Some((account, _)) = wait {
            let deadline = tokio::time::Instant::now() + self.config.wait_for_renewal;
            loop {
                // Listened for before looking: a renewal between the look
                // and the wait still wakes it.
                let changed = self.changed.notified();
                tokio::pin!(changed);
                changed.as_mut().enable();
                let over = match self.lease.lock().unwrap_or_else(PoisonError::into_inner).active.as_ref() {
                    None => true,
                    Some(lease) => lease.account != account || !self.late(lease),
                };
                if over || tokio::time::timeout_at(deadline, changed).await.is_err() {
                    break;
                }
            }
        }
        let state = self.lease.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(lease) = state.active.as_ref() else { return Err(Refused::Revoked) };
        let now = self.now_ms();
        if lease.accepted_token_digests.contains(incoming) {
            if lease.expires_at_ms <= now {
                return Err(Refused::Expired);
            }
            return Ok(Current { account: lease.account.clone(), token: lease.token.clone(), token_digest: lease.token_digest.clone(), is_active: true });
        }
        // Rotated out (before the call, or while it waited): its own
        // account's lease while that lasts, else a `410`, never a `401`
        // that would spoil the account leased now.
        match state.draining_of(incoming, now) {
            Some(entry) => Ok(Current { account: entry.account.clone(), token: entry.token.clone(), token_digest: entry.token_digest.clone(), is_active: false }),
            None => Err(Refused::Rotated),
        }
    }

    /// The origin `account`'s terms chose, as the lease or a draining one
    /// keeps it.
    fn cached_upstream(&self, account: &str) -> Option<String> {
        let state = self.lease.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(cached) = state.active.as_ref().filter(|lease| lease.account == account).and_then(|lease| lease.resolved_upstream.clone()) {
            return Some(cached);
        }
        state.draining.iter().rev().filter(|entry| entry.account == account).find_map(|entry| entry.resolved_upstream.clone())
    }

    /// The Cloud Code origin `account`'s calls go to: read once per account
    /// from its terms (`loadCodeAssist`), the consumer origin meanwhile on
    /// a failure (never kept, so the next call reads again).
    async fn upstream_for(&self, current: &Current, user_agent: Option<&str>) -> String {
        if let Some(fixed) = &self.config.fixed_upstream {
            return fixed.clone();
        }
        if let Some(cached) = self.cached_upstream(&current.account) {
            return cached;
        }
        let _one = self.resolving.lock().await;
        if let Some(cached) = self.cached_upstream(&current.account) {
            return cached;
        }
        let Some(upstream) = self.load_code_assist(&current.token, user_agent).await else {
            return self.config.daily_upstream.clone();
        };
        let mut state = self.lease.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(lease) = state.active.as_mut().filter(|lease| lease.account == current.account) {
            lease.resolved_upstream = Some(upstream.clone());
        }
        for entry in state.draining.iter_mut().filter(|entry| entry.account == current.account) {
            entry.resolved_upstream = Some(upstream.clone());
        }
        upstream
    }

    /// The account's origin as its terms say: Google Cloud's for one on its
    /// terms (`paidTier.usesGcpTos`), else the consumer one. None where the
    /// terms could not be read.
    async fn load_code_assist(&self, token: &str, user_agent: Option<&str>) -> Option<String> {
        let mut request = self
            .client
            .post(&self.config.load_code_assist_url)
            .timeout(LOAD_CODE_ASSIST_TIMEOUT)
            .header(hyper::header::AUTHORIZATION, format!("Bearer {token}"))
            .header(hyper::header::CONTENT_TYPE, "application/json")
            .body(r#"{"metadata":{"ideType":"ANTIGRAVITY"}}"#);
        if let Some(agent) = user_agent {
            request = request.header(hyper::header::USER_AGENT, agent);
        }
        let answer = match request.send().await {
            Ok(answer) => answer,
            Err(err) => {
                tracing::debug!(error = %err.without_url(), "Antigravity's Cloud Code proxy: the account's terms could not be read; the consumer origin is used for now");
                return None;
            }
        };
        if answer.status() != reqwest::StatusCode::OK {
            tracing::debug!(status = answer.status().as_u16(), "Antigravity's Cloud Code proxy: the account's terms were refused; the consumer origin is used for now");
            return None;
        }
        let terms: serde_json::Value = answer.json().await.ok()?;
        let gcp = terms.pointer("/paidTier/usesGcpTos").and_then(serde_json::Value::as_bool) == Some(true);
        Some(if gcp { self.config.prod_upstream.clone() } else { self.config.daily_upstream.clone() })
    }

    async fn handle(self: Arc<Self>, request: Request<Incoming>) -> Response<Body> {
        if let Some(host) = request.headers().get(hyper::header::HOST)
            && !host.to_str().is_ok_and(loopback_host)
        {
            return refuse(StatusCode::FORBIDDEN, "PERMISSION_DENIED", "only a loopback Host is served");
        }
        // Absolute-form (`GET http://elsewhere/ HTTP/1.1`): this is no
        // forward proxy.
        if request.uri().scheme().is_some() || request.uri().authority().is_some() {
            return refuse(StatusCode::BAD_REQUEST, "INVALID_ARGUMENT", "an absolute-form target is not passed on");
        }
        let upgrade = request.headers().contains_key(hyper::header::UPGRADE)
            || request.headers().get_all(hyper::header::CONNECTION).iter().any(|value| value.to_str().is_ok_and(|v| v.split(',').any(|t| t.trim().eq_ignore_ascii_case("upgrade"))));
        if upgrade {
            return refuse(StatusCode::BAD_REQUEST, "INVALID_ARGUMENT", "a protocol upgrade is not passed on");
        }
        let method = request.method().clone();
        if method != hyper::Method::GET && method != hyper::Method::POST {
            return refuse(StatusCode::METHOD_NOT_ALLOWED, "INVALID_ARGUMENT", "only GET and POST are passed on");
        }
        let Some(rest) = strip_secret(request.uri().path(), &self.secret) else {
            return refuse(StatusCode::UNAUTHORIZED, "UNAUTHENTICATED", "not this node's Cloud Code proxy");
        };
        let path_and_query = match request.uri().query() {
            Some(query) => format!("{rest}?{query}"),
            None => rest.to_owned(),
        };
        if check_path(&path_and_query).is_err() || !(rest.starts_with("/v1internal:") || rest.starts_with("/v1internal/")) {
            return refuse(StatusCode::NOT_FOUND, "NOT_FOUND", "only Cloud Code's v1internal calls are passed on");
        }
        let declared = request.headers().get(hyper::header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
        if declared.is_some_and(|length| length > REQ_BODY_MAX as u64) {
            return too_large();
        }
        let user_agent = request.headers().get(hyper::header::USER_AGENT).and_then(|v| v.to_str().ok()).map(str::to_owned);
        let headers: Vec<(String, String)> = request
            .headers()
            .iter()
            .filter(|(name, _)| *name != hyper::header::AUTHORIZATION && *name != hyper::header::HOST)
            .filter_map(|(name, value)| value.to_str().ok().map(|value| (name.as_str().to_owned(), value.to_owned())))
            .collect();
        let headers = strip_hop_by_hop(&headers);
        let bearer = bearer_of(request.headers());
        // Its body first (bounded in size and time), then its token: a
        // caller refused while still sending would read a reset connection,
        // never the refusal.
        let body = match tokio::time::timeout(REQUEST_BODY_TIMEOUT, read_body(request.into_body())).await {
            Ok(Ok(body)) => body,
            Ok(Err(response)) => return *response,
            Err(_) => return refuse(StatusCode::REQUEST_TIMEOUT, "DEADLINE_EXCEEDED", BODY_TIMEOUT),
        };
        let Some(incoming) = bearer else {
            return refuse(StatusCode::UNAUTHORIZED, "UNAUTHENTICATED", "no bearer token");
        };
        let incoming = TurnGrant::token_digest_of(&incoming);
        let current = match self.authorize(&incoming).await {
            Ok(current) => current,
            Err(refused) => return refused.response(),
        };
        // A draining account's call never touches the node's grants: its
        // lease is rotated out, not refreshed.
        if current.is_active && incoming != current.token_digest {
            crate::grants::note_proxied_refresh(&current.account, &current.token);
        }
        let upstream = self.upstream_for(&current, user_agent.as_deref()).await;
        let reqwest_method = if method == hyper::Method::POST { reqwest::Method::POST } else { reqwest::Method::GET };
        let mut outbound = self.client.request(reqwest_method, format!("{upstream}{path_and_query}"));
        for (name, value) in &headers {
            outbound = outbound.header(name.as_str(), value.as_str());
        }
        outbound = outbound.header(hyper::header::AUTHORIZATION, format!("Bearer {}", current.token));
        if !body.is_empty() {
            outbound = outbound.body(body);
        }
        let answer = match outbound.send().await {
            Ok(answer) => answer,
            Err(err) => {
                let why = if err.is_connect() { UNREACHABLE } else { UPSTREAM_FAILED };
                tracing::debug!(error = %err.without_url(), "Antigravity's Cloud Code proxy: {why}");
                return refuse(StatusCode::BAD_GATEWAY, "UNAVAILABLE", why);
            }
        };
        let status = StatusCode::from_u16(answer.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
        let headers: Vec<(String, String)> =
            answer.headers().iter().filter_map(|(name, value)| value.to_str().ok().map(|value| (name.as_str().to_owned(), value.to_owned()))).collect();
        let mut response = Response::builder().status(status);
        for (name, value) in strip_hop_by_hop(&headers) {
            response = response.header(name, value);
        }
        let stream = futures::stream::unfold(Some(answer), |state| async move {
            let mut answer = state?;
            match answer.chunk().await {
                Ok(Some(data)) => Some((Ok(Frame::data(data)), Some(answer))),
                Ok(None) => None,
                // Cut, not ended: the harness sees a broken answer, never a
                // short one that looks whole.
                Err(err) => Some((Err(std::io::Error::other(format!("Cloud Code's answer was cut: {}", err.without_url()))), None)),
            }
        });
        response
            .body(BodyExt::boxed_unsync(StreamBody::new(stream)))
            .unwrap_or_else(|_| refuse(StatusCode::BAD_GATEWAY, "UNAVAILABLE", HEADERS_FAILED))
    }
}

/// Whether a `Host` header names loopback: `127.0.0.1`, `localhost` or
/// `[::1]`, with or without a port.
fn loopback_host(host: &str) -> bool {
    let host = host.trim();
    let name = if let Some(v6) = host.strip_prefix('[') {
        match v6.split_once(']') {
            Some((name, rest)) if rest.is_empty() || rest.strip_prefix(':').is_some_and(is_port) => return name == "::1",
            _ => return false,
        }
    } else {
        match host.split_once(':') {
            Some((name, port)) if is_port(port) => name,
            Some(_) => return false,
            None => host,
        }
    };
    name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost")
}

fn is_port(port: &str) -> bool {
    !port.is_empty() && port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit())
}

/// The path after `/r/<secret>`, where `path` starts so (compared in
/// constant time); else None.
fn strip_secret<'a>(path: &'a str, secret: &str) -> Option<&'a str> {
    let after = path.strip_prefix("/r/")?;
    let (candidate, rest) = match after.find('/') {
        Some(at) => (&after[..at], &after[at..]),
        None => (after, ""),
    };
    (constant_time_eq(candidate.as_bytes(), secret.as_bytes()) && !rest.is_empty()).then_some(rest)
}

/// Whether `a` and `b` are the same bytes, in a time that depends on their
/// lengths alone.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b) {
        diff = std::hint::black_box(diff | (x ^ y));
    }
    std::hint::black_box(diff) == 0
}

/// The token of an `Authorization: Bearer <token>` header (the scheme in
/// any case); None where there is none, or it is empty.
fn bearer_of(headers: &hyper::HeaderMap) -> Option<String> {
    let value = headers.get(hyper::header::AUTHORIZATION)?.to_str().ok()?.trim();
    let (scheme, token) = value.split_at_checked(7)?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer ") && !token.is_empty()).then(|| token.to_owned())
}

/// The request's whole body, up to [`REQ_BODY_MAX`].
async fn read_body(mut body: Incoming) -> Result<Bytes, Box<Response<Body>>> {
    let mut whole = Vec::new();
    while let Some(frame) = body.frame().await {
        match frame {
            Ok(frame) => {
                if let Ok(data) = frame.into_data() {
                    whole.extend_from_slice(&data);
                    if whole.len() > REQ_BODY_MAX {
                        return Err(Box::new(too_large()));
                    }
                }
            }
            Err(_) => return Err(Box::new(refuse(StatusCode::BAD_REQUEST, "INVALID_ARGUMENT", "the request's body could not be read"))),
        }
    }
    Ok(Bytes::from(whole))
}

/// A body over [`REQ_BODY_MAX`]: answered `413`.
/// [`zeron_proto::bare_request_failed`] fails the turn instead of settling
/// it done, and the `413` in its words is a permanent fault to the hub,
/// which never runs an oversized request again.
fn too_large_message() -> String {
    format!("⚠ request failed (code 502): a request body over {} MiB is not passed on (HTTP 413).", REQ_BODY_MAX / (1024 * 1024))
}

fn too_large() -> Response<Body> {
    refuse(StatusCode::PAYLOAD_TOO_LARGE, "INVALID_ARGUMENT", &too_large_message())
}

/// The proxy's own refusal, as Google words one (`error.code`,
/// `error.status`, `error.message`), marked `x-pill-origin: antigravity-proxy`
/// and never cached.
fn refuse(status: StatusCode, code: &str, why: &str) -> Response<Body> {
    let body = serde_json::json!({ "error": { "code": status.as_u16(), "message": why, "status": code } }).to_string();
    let mut response = Response::new(Full::new(Bytes::from(body)).map_err(|never| match never {}).boxed_unsync());
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(hyper::header::CONTENT_TYPE, hyper::header::HeaderValue::from_static("application/json"));
    headers.insert(hyper::header::CACHE_CONTROL, hyper::header::HeaderValue::from_static("no-store"));
    headers.insert(hyper::header::HeaderName::from_static("x-pill-origin"), hyper::header::HeaderValue::from_static("antigravity-proxy"));
    response
}

async fn accept_loop(listener: tokio::net::TcpListener, proxy: Weak<Proxy>) {
    let (max, header_read_timeout) = match proxy.upgrade() {
        Some(proxy) => (proxy.config.max_connections.max(1), proxy.config.header_read_timeout),
        None => return,
    };
    let permits = Arc::new(tokio::sync::Semaphore::new(max));
    loop {
        let Ok(permit) = permits.clone().acquire_owned().await else { return };
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            Err(err) => {
                tracing::debug!(error = %err, "Antigravity's Cloud Code proxy: a connection could not be accepted");
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };
        let _ = stream.set_nodelay(true);
        let proxy = proxy.clone();
        tokio::spawn(async move {
            let _permit = permit;
            // A connection that sends nothing is let go as one that sends
            // half its headers is: its slot is never held.
            if !matches!(tokio::time::timeout(header_read_timeout, stream.readable()).await, Ok(Ok(()))) {
                return;
            }
            let service = hyper::service::service_fn(move |request| {
                let proxy = proxy.clone();
                async move {
                    Ok::<_, Infallible>(match proxy.upgrade() {
                        Some(proxy) => proxy.handle(request).await,
                        None => refuse(StatusCode::SERVICE_UNAVAILABLE, "UNAVAILABLE", "the proxy is stopping"),
                    })
                }
            });
            let served = hyper::server::conn::http1::Builder::new()
                .timer(hyper_util::rt::TokioTimer::new())
                .header_read_timeout(header_read_timeout)
                .keep_alive(false)
                .serve_connection(hyper_util::rt::TokioIo::new(stream), service)
                .await;
            if let Err(err) = served {
                tracing::debug!(error = %err, "Antigravity's Cloud Code proxy: a connection ended with an error");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::SocketAddr;
    use std::time::Instant;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn scratch() -> Paths {
        Paths::with_home(&std::env::temp_dir().join(format!("pill-node-ccpa-{}", uuid::Uuid::new_v4())), PathBuf::new())
    }

    fn now() -> i64 {
        crate::node::now_ms()
    }

    /// An hour from now: a lease nowhere near its expiry.
    fn far() -> i64 {
        now() + 3_600_000
    }

    fn config(upstream: SocketAddr) -> Config {
        Config { fixed_upstream: Some(format!("http://{upstream}")), direct: true, header_read_timeout: Duration::from_millis(300), wait_for_renewal: Duration::from_millis(1500), ..Config::default() }
    }

    fn client() -> reqwest::Client {
        reqwest::Client::builder().no_proxy().build().unwrap()
    }

    fn port_of(paths: &Paths) -> u16 {
        reqwest::Url::parse(&base_url(paths).unwrap()).unwrap().port().unwrap()
    }

    fn secret_of(paths: &Paths) -> String {
        base_url(paths).unwrap().rsplit('/').next().unwrap().to_owned()
    }

    /// Reads a request's head and as much body as its `Content-Length` says.
    async fn read_request(stream: &mut tokio::net::TcpStream) -> String {
        let mut buf = vec![0u8; 64 * 1024];
        let mut got = Vec::new();
        loop {
            let n = stream.read(&mut buf).await.unwrap_or(0);
            if n == 0 {
                break;
            }
            got.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&got).into_owned();
            if let Some(end) = text.find("\r\n\r\n") {
                let length = text[..end].lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                if got.len() >= end + 4 + length {
                    break;
                }
            }
        }
        String::from_utf8_lossy(&got).into_owned()
    }

    /// A fake upstream: each request it reads is handed to the test, then
    /// answered as `answer` writes.
    async fn upstream<F, Fut>(answer: F) -> (SocketAddr, tokio::sync::mpsc::UnboundedReceiver<String>)
    where
        F: Fn(tokio::net::TcpStream, String) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let answer = Arc::new(answer);
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else { return };
                let tx = tx.clone();
                let answer = answer.clone();
                tokio::spawn(async move {
                    let request = read_request(&mut stream).await;
                    let _ = tx.send(request.clone());
                    answer(stream, request).await;
                });
            }
        });
        (addr, rx)
    }

    async fn reply(mut stream: tokio::net::TcpStream, status: &str, body: &str) {
        let answer = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        let _ = stream.write_all(answer.as_bytes()).await;
        let _ = stream.shutdown().await;
    }

    /// An upstream that answers every request `200` with `{"ok":true}`.
    async fn ok_upstream() -> (SocketAddr, tokio::sync::mpsc::UnboundedReceiver<String>) {
        upstream(|stream, _| reply(stream, "200 OK", "{\"ok\":true}")).await
    }

    async fn raw(port: u16, request: &str) -> String {
        let mut stream = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut out = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut out)).await;
        String::from_utf8_lossy(&out).into_owned()
    }

    /// A refusal of the proxy's own: `status`, never cached, Google's error
    /// shape with `code` as its status.
    async fn assert_refused(answer: reqwest::Response, status: u16, code: &str) -> String {
        assert_eq!(answer.status().as_u16(), status);
        assert_eq!(answer.headers().get("cache-control").and_then(|v| v.to_str().ok()), Some("no-store"));
        assert_eq!(answer.headers().get("x-pill-origin").and_then(|v| v.to_str().ok()), Some("antigravity-proxy"));
        let body: serde_json::Value = answer.json().await.unwrap();
        assert_eq!(body["error"]["status"], code, "{body}");
        assert_eq!(body["error"]["code"], status, "{body}");
        body["error"]["message"].as_str().unwrap_or_default().to_owned()
    }

    /// The words the hub takes for a token refused (`outcome_of`).
    const REFUSED_TOKEN_WORDS: [&str; 6] = ["401", "unauthorized", "unauthenticated", "invalid_grant", "invalid_token", "token expired"];

    /// A lease's refusal the hub never takes for a token refused: `410`,
    /// `UNAVAILABLE`, `why` as its message, which `agy` passes on alone and
    /// the hub reads as a provider's passing fault.
    async fn assert_gone(answer: reqwest::Response, why: &str) {
        let message = assert_refused(answer, 410, "UNAVAILABLE").await;
        assert_eq!(message, why);
        assert_eq!(zeron_proto::bare_request_failed(&message), Some(message.as_str()));
        let lower = message.to_ascii_lowercase();
        for refused in REFUSED_TOKEN_WORDS {
            assert!(!lower.contains(refused), "{refused} in {message}");
        }
    }

    async fn post(paths: &Paths, path: &str, bearer: &str) -> reqwest::Response {
        client().post(format!("{}{path}", base_url(paths).unwrap())).bearer_auth(bearer).header("content-type", "application/json").body("{}").send().await.unwrap()
    }

    fn header_of(request: &str, name: &str) -> Option<String> {
        let head = request.split("\r\n\r\n").next().unwrap_or_default();
        head.lines().skip(1).find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.trim().eq_ignore_ascii_case(name).then(|| value.trim().to_owned())
        })
    }

    #[test]
    fn only_loopback_hosts_and_this_proxys_secret_are_taken() {
        for yes in ["127.0.0.1", "127.0.0.1:8080", "localhost", "LOCALHOST:1", "[::1]", "[::1]:443"] {
            assert!(loopback_host(yes), "{yes}");
        }
        for no in ["evil.example", "127.0.0.1.evil", "127.0.0.2", "localhost:x", "[::2]", "[::1]x", "[::1]:", "10.0.0.1:80", ""] {
            assert!(!loopback_host(no), "{no}");
        }
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
        assert_eq!(strip_secret("/r/s3cret/v1internal:x", "s3cret"), Some("/v1internal:x"));
        assert_eq!(strip_secret("/r/s3cret", "s3cret"), None);
        assert_eq!(strip_secret("/r/other/v1internal:x", "s3cret"), None);
        assert_eq!(strip_secret("/v1internal:x", "s3cret"), None);
        let mut headers = hyper::HeaderMap::new();
        headers.insert("authorization", "BEARER  ya29.x ".parse().unwrap());
        assert_eq!(bearer_of(&headers).as_deref(), Some("ya29.x"));
        headers.insert("authorization", "Basic abc".parse().unwrap());
        assert_eq!(bearer_of(&headers), None);
        headers.insert("authorization", "Bearer ".parse().unwrap());
        assert_eq!(bearer_of(&headers), None);
    }

    /// A run's event stream is passed on piece by piece, with the newest token
    /// of its lease in place of the one it sent, and everything else of its
    /// request as it was.
    #[tokio::test]
    async fn an_event_stream_is_passed_on_piece_by_piece_with_the_newest_token() {
        let go = Arc::new(tokio::sync::Notify::new());
        let gate = go.clone();
        let (addr, mut seen) = upstream(move |mut stream, _| {
            let gate = gate.clone();
            async move {
                let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n";
                stream.write_all(head.as_bytes()).await.unwrap();
                let one = "data: one\n\n";
                stream.write_all(format!("{:x}\r\n{one}\r\n", one.len()).as_bytes()).await.unwrap();
                stream.flush().await.unwrap();
                gate.notified().await;
                let two = "data: two\n\n";
                stream.write_all(format!("{:x}\r\n{two}\r\n0\r\n\r\n", two.len()).as_bytes()).await.unwrap();
                let _ = stream.shutdown().await;
            }
        })
        .await;
        let paths = scratch();
        let _guard = start_with_config(&paths, config(addr)).await.unwrap();
        publish(&paths, "pill-router:ag-1", "ya29.v1", far(), 1);
        publish(&paths, "pill-router:ag-1", "ya29.v2", far(), 2);
        let mut answer = client()
            .post(format!("{}/v1internal:streamGenerateContent?alt=sse", base_url(&paths).unwrap()))
            .bearer_auth("ya29.v1")
            .header("user-agent", "antigravity/1.5.2 linux/x64")
            .header("content-type", "application/json")
            .body("{\"request\":{\"contents\":[]}}")
            .send()
            .await
            .unwrap();
        assert_eq!(answer.status().as_u16(), 200);
        assert_eq!(answer.headers().get("content-type").unwrap(), "text/event-stream");
        let first = tokio::time::timeout(Duration::from_secs(5), answer.chunk()).await.expect("the first piece comes before the second is written").unwrap().unwrap();
        assert_eq!(&first[..], b"data: one\n\n");
        go.notify_one();
        let mut rest = Vec::new();
        while let Some(piece) = tokio::time::timeout(Duration::from_secs(5), answer.chunk()).await.unwrap().unwrap() {
            rest.extend_from_slice(&piece);
        }
        assert_eq!(rest, b"data: two\n\n");
        let request = seen.recv().await.unwrap();
        assert!(request.starts_with("POST /v1internal:streamGenerateContent?alt=sse HTTP/1.1\r\n"), "{request}");
        assert_eq!(header_of(&request, "authorization").as_deref(), Some("Bearer ya29.v2"), "the newest token, never the one sent");
        assert!(!request.contains("ya29.v1"));
        assert_eq!(header_of(&request, "user-agent").as_deref(), Some("antigravity/1.5.2 linux/x64"));
        assert_eq!(header_of(&request, "content-type").as_deref(), Some("application/json"));
        assert!(!header_of(&request, "host").unwrap_or_default().contains(&port_of(&paths).to_string()), "the proxy's own Host is never passed on");
        assert!(request.ends_with("{\"request\":{\"contents\":[]}}"), "{request}");
        assert!(!request.contains(&secret_of(&paths)), "the secret never leaves the node");
    }

    #[tokio::test]
    async fn only_cloud_code_calls_of_this_nodes_runs_are_passed_on() {
        let (addr, mut seen) = ok_upstream().await;
        let paths = scratch();
        let _guard = start_with_config(&paths, config(addr)).await.unwrap();
        publish(&paths, "pill-router:ag-1", "ya29.v1", far(), 1);
        let base = base_url(&paths).unwrap();
        let secret = secret_of(&paths);
        let port = port_of(&paths);
        // A unary call and an operation's look are passed on.
        let answer = post(&paths, "/v1internal:generateContent", "ya29.v1").await;
        assert_eq!(answer.status().as_u16(), 200);
        assert!(seen.recv().await.unwrap().starts_with("POST /v1internal:generateContent HTTP/1.1"));
        let answer = client().get(format!("{base}/v1internal/operations/123")).bearer_auth("ya29.v1").send().await.unwrap();
        assert_eq!(answer.status().as_u16(), 200);
        assert!(seen.recv().await.unwrap().starts_with("GET /v1internal/operations/123 HTTP/1.1"));
        // Any other method.
        for method in [reqwest::Method::DELETE, reqwest::Method::PUT, reqwest::Method::PATCH] {
            let answer = client().request(method.clone(), format!("{base}/v1internal:generateContent")).bearer_auth("ya29.v1").send().await.unwrap();
            assert_refused(answer, 405, "INVALID_ARGUMENT").await;
        }
        // Anything but `v1internal`, or a path with `..` in it.
        for path in ["/v1beta/models", "/v1internalx", "/", "/v1internal"] {
            assert_refused(post(&paths, path, "ya29.v1").await, 404, "NOT_FOUND").await;
        }
        for path in ["/v1internal/../admin", "/v1internal/%2e%2e/admin"] {
            let answer = raw(port, &format!("POST /r/{secret}{path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer ya29.v1\r\nContent-Length: 0\r\n\r\n")).await;
            assert!(answer.starts_with("HTTP/1.1 404"), "{path}: {answer}");
        }
        // Another Host, an absolute-form target, an upgrade.
        let answer = raw(port, &format!("POST /r/{secret}/v1internal:generateContent HTTP/1.1\r\nHost: evil.example\r\nAuthorization: Bearer ya29.v1\r\nContent-Length: 0\r\n\r\n")).await;
        assert!(answer.starts_with("HTTP/1.1 403"), "{answer}");
        let answer = raw(port, &format!("POST http://127.0.0.1:{port}/r/{secret}/v1internal:generateContent HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer ya29.v1\r\nContent-Length: 0\r\n\r\n")).await;
        assert!(answer.starts_with("HTTP/1.1 400"), "{answer}");
        let answer = raw(port, &format!("GET /r/{secret}/v1internal/x HTTP/1.1\r\nHost: localhost\r\nConnection: upgrade\r\nUpgrade: websocket\r\nAuthorization: Bearer ya29.v1\r\n\r\n")).await;
        assert!(answer.starts_with("HTTP/1.1 400"), "{answer}");
        // Not this proxy's secret, or none.
        let port_base = format!("http://127.0.0.1:{port}");
        for url in [format!("{port_base}/r/{}/v1internal:generateContent", "0".repeat(64)), format!("{port_base}/v1internal:generateContent"), format!("{port_base}/r/"), format!("{port_base}/r/{secret}")] {
            let answer = client().post(&url).bearer_auth("ya29.v1").send().await.unwrap();
            let why = assert_refused(answer, 401, "UNAUTHENTICATED").await;
            assert!(!why.contains(&secret), "{why}");
        }
        // No bearer, or one the node never handed out.
        let answer = client().post(format!("{base}/v1internal:generateContent")).send().await.unwrap();
        assert_refused(answer, 401, "UNAUTHENTICATED").await;
        assert_gone(post(&paths, "/v1internal:generateContent", "ya29.forged").await, ROTATED).await;
        // None of these reached Cloud Code.
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(seen.try_recv().is_err(), "nothing refused was passed on");
    }

    /// The same account renewed: a process on its first token is sent on with
    /// the newest. Rotated to another account: the first's processes drain on
    /// the first's newest token, never given the other's; the other's are
    /// served with its own.
    #[tokio::test]
    async fn a_renewal_is_served_to_every_process_of_the_account_and_a_rotation_drains_the_last() {
        let (addr, mut seen) = ok_upstream().await;
        let paths = scratch();
        let _guard = start_with_config(&paths, config(addr)).await.unwrap();
        publish(&paths, "pill-router:ag-1", "ya29.a1", far(), 1);
        assert_eq!(post(&paths, "/v1internal:generateContent", "ya29.a1").await.status().as_u16(), 200);
        assert_eq!(header_of(&seen.recv().await.unwrap(), "authorization").as_deref(), Some("Bearer ya29.a1"));
        publish(&paths, "pill-router:ag-1", "ya29.a2", far(), 2);
        assert_eq!(post(&paths, "/v1internal:generateContent", "ya29.a1").await.status().as_u16(), 200);
        assert_eq!(header_of(&seen.recv().await.unwrap(), "authorization").as_deref(), Some("Bearer ya29.a2"));
        assert!(accepts(&paths, "ya29.a1") && accepts(&paths, "ya29.a2"));

        publish(&paths, "pill-router:ag-2", "ya29.b1", far(), 3);
        for old in ["ya29.a1", "ya29.a2"] {
            assert_eq!(post(&paths, "/v1internal:generateContent", old).await.status().as_u16(), 200, "{old} drains");
            let request = seen.recv().await.unwrap();
            assert_eq!(header_of(&request, "authorization").as_deref(), Some("Bearer ya29.a2"), "its own account's newest token");
            assert!(!request.contains("ya29.b1"), "never the account leased now");
        }
        assert!(!accepts(&paths, "ya29.a1") && !accepts(&paths, "ya29.a2"), "never the active lease's");
        assert!(accepts_draining(&paths, "ya29.a1") && accepts_draining(&paths, "ya29.a2"));
        assert_eq!(post(&paths, "/v1internal:generateContent", "ya29.b1").await.status().as_u16(), 200);
        assert_eq!(header_of(&seen.recv().await.unwrap(), "authorization").as_deref(), Some("Bearer ya29.b1"));
        assert_gone(post(&paths, "/v1internal:generateContent", "ya29.forged").await, ROTATED).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(seen.try_recv().is_err(), "a token never handed out never reached Cloud Code");
    }

    /// A clock a test moves by hand.
    fn manual_clock(start: i64) -> (Arc<std::sync::atomic::AtomicI64>, Clock) {
        let at = Arc::new(std::sync::atomic::AtomicI64::new(start));
        let read = at.clone();
        (at, Arc::new(move || read.load(std::sync::atomic::Ordering::SeqCst)))
    }

    /// A rotated-out account drains until [`DRAIN_MARGIN_MS`] before its own
    /// lease lapses, then is refused `410` (never `401`, which would spoil
    /// the account leased now) without waiting for a renewal that never
    /// comes.
    #[tokio::test]
    async fn a_draining_lease_is_refused_as_rotated_once_it_lapses() {
        let (addr, mut seen) = ok_upstream().await;
        let paths = scratch();
        let (clock, now_ms) = manual_clock(1_000_000);
        let _guard = start_with_config(&paths, Config { wait_for_renewal: Duration::from_secs(20), now_ms, ..config(addr) }).await.unwrap();
        publish(&paths, "pill-router:ag-1", "ya29.a1", 1_000_000 + 600_000, 1);
        publish(&paths, "pill-router:ag-2", "ya29.b1", 1_000_000 + 3_600_000, 2);
        // Within a minute of its lapse (30s left): still served, and never
        // waiting.
        clock.store(1_000_000 + 570_000, std::sync::atomic::Ordering::SeqCst);
        let began = Instant::now();
        assert_eq!(post(&paths, "/v1internal:generateContent", "ya29.a1").await.status().as_u16(), 200);
        assert!(began.elapsed() < Duration::from_secs(5), "a draining lease never waits for a renewal: {:?}", began.elapsed());
        assert_eq!(header_of(&seen.recv().await.unwrap(), "authorization").as_deref(), Some("Bearer ya29.a1"));

        // Within the margin (10s left): refused at once, though it has not
        // lapsed yet; and once it has.
        for at in [590_000, 600_000] {
            clock.store(1_000_000 + at, std::sync::atomic::Ordering::SeqCst);
            let began = Instant::now();
            assert_gone(post(&paths, "/v1internal:generateContent", "ya29.a1").await, ROTATED).await;
            assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
            assert!(!accepts_draining(&paths, "ya29.a1"));
        }
        assert_eq!(post(&paths, "/v1internal:generateContent", "ya29.b1").await.status().as_u16(), 200);
        seen.recv().await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(seen.try_recv().is_err(), "a lapsed draining token is never sent on");
    }

    /// P2-1(b): a drain is one per `(account, newest token)`: an account
    /// leased again after a rotation drains each stint on its own newest
    /// token, so a process is never sent on with a later stint's token, nor
    /// another account's.
    #[tokio::test]
    async fn each_stint_of_an_account_drains_on_its_own_newest_token() {
        let (addr, mut seen) = ok_upstream().await;
        // A/t1 -> B/t2 -> A/t3 -> C/t4.
        let paths = scratch();
        let _guard = start_with_config(&paths, config(addr)).await.unwrap();
        publish(&paths, "pill-router:ag-a", "ya29.t1", far(), 1);
        publish(&paths, "pill-router:ag-b", "ya29.t2", far(), 2);
        publish(&paths, "pill-router:ag-a", "ya29.t3", far(), 3);
        publish(&paths, "pill-router:ag-c", "ya29.t4", far(), 4);
        for (token, sent) in [("ya29.t1", "Bearer ya29.t1"), ("ya29.t2", "Bearer ya29.t2"), ("ya29.t3", "Bearer ya29.t3"), ("ya29.t4", "Bearer ya29.t4")] {
            assert_eq!(post(&paths, "/v1internal:generateContent", token).await.status().as_u16(), 200, "{token}");
            assert_eq!(header_of(&seen.recv().await.unwrap(), "authorization").as_deref(), Some(sent), "{token}");
        }

        // A/t1 -> A/t2 -> B/t3 -> A/t4 -> C/t5.
        let paths = scratch();
        let _guard = start_with_config(&paths, config(addr)).await.unwrap();
        publish(&paths, "pill-router:ag-a", "ya29.t1", far(), 1);
        publish(&paths, "pill-router:ag-a", "ya29.t2", far(), 2);
        publish(&paths, "pill-router:ag-b", "ya29.t3", far(), 3);
        publish(&paths, "pill-router:ag-a", "ya29.t4", far(), 4);
        publish(&paths, "pill-router:ag-c", "ya29.t5", far(), 5);
        for (token, sent) in [("ya29.t1", "Bearer ya29.t2"), ("ya29.t2", "Bearer ya29.t2"), ("ya29.t3", "Bearer ya29.t3"), ("ya29.t4", "Bearer ya29.t4"), ("ya29.t5", "Bearer ya29.t5")] {
            assert_eq!(post(&paths, "/v1internal:generateContent", token).await.status().as_u16(), 200, "{token}");
            assert_eq!(header_of(&seen.recv().await.unwrap(), "authorization").as_deref(), Some(sent), "{token}");
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(seen.try_recv().is_err());
    }

    /// A late call waiting for its account's renewal is woken by a rotation to
    /// another account and sent on with its own account's draining lease; one
    /// whose lease has lapsed by then is refused as rotated.
    #[tokio::test]
    async fn a_late_call_woken_by_a_rotation_finishes_on_its_draining_lease() {
        let (addr, mut seen) = ok_upstream().await;
        let paths = scratch();
        let _guard = start_with_config(&paths, Config { wait_for_renewal: Duration::from_secs(20), ..config(addr) }).await.unwrap();
        let call = |token: &'static str| {
            let paths = paths.clone();
            tokio::spawn(async move {
                let began = Instant::now();
                let answer = post(&paths, "/v1internal:generateContent", token).await;
                (answer, began.elapsed())
            })
        };

        publish(&paths, "pill-router:ag-1", "ya29.a1", now() + 30_000, 1);
        let waiting = call("ya29.a1");
        tokio::time::sleep(Duration::from_millis(400)).await;
        publish(&paths, "pill-router:ag-2", "ya29.b1", far(), 2);
        let (answer, took) = tokio::time::timeout(Duration::from_secs(10), waiting).await.unwrap().unwrap();
        assert!(took < Duration::from_secs(5), "woken by the rotation: {took:?}");
        assert_eq!(answer.status().as_u16(), 200);
        let request = seen.recv().await.unwrap();
        assert_eq!(header_of(&request, "authorization").as_deref(), Some("Bearer ya29.a1"));
        assert!(!request.contains("ya29.b1"));

        // Lapsed by the time the rotation wakes it: refused as rotated.
        publish(&paths, "pill-router:ag-3", "ya29.c1", now() + 300, 3);
        let waiting = call("ya29.c1");
        tokio::time::sleep(Duration::from_millis(800)).await;
        publish(&paths, "pill-router:ag-4", "ya29.d1", far(), 4);
        let (answer, took) = tokio::time::timeout(Duration::from_secs(10), waiting).await.unwrap().unwrap();
        assert!(took < Duration::from_secs(5), "woken by the rotation: {took:?}");
        assert_gone(answer, ROTATED).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(seen.try_recv().is_err(), "a lapsed token is never sent on");
    }

    /// Each draining account goes to the origin its own terms chose, the
    /// account leased now to its own: never one's another's.
    #[tokio::test]
    async fn a_draining_account_keeps_its_own_cloud_code_origin() {
        let (terms, mut asked) = upstream(|stream, request| async move {
            match header_of(&request, "authorization").as_deref() {
                Some("Bearer ya29.gcp") => reply(stream, "200 OK", "{\"paidTier\":{\"id\":\"g1-pro-tier\",\"usesGcpTos\":true}}").await,
                _ => reply(stream, "200 OK", "{\"currentTier\":{\"id\":\"free-tier\"}}").await,
            }
        })
        .await;
        let (prod, mut at_prod) = ok_upstream().await;
        let (daily, mut at_daily) = ok_upstream().await;
        let paths = scratch();
        let config = Config {
            fixed_upstream: None,
            load_code_assist_url: format!("http://{terms}/v1internal:loadCodeAssist"),
            prod_upstream: format!("http://{prod}"),
            daily_upstream: format!("http://{daily}"),
            ..config(prod)
        };
        let _guard = start_with_config(&paths, config).await.unwrap();
        publish(&paths, "pill-router:ag-1", "ya29.gcp", far(), 1);
        assert_eq!(post(&paths, "/v1internal:generateContent", "ya29.gcp").await.status().as_u16(), 200);
        asked.recv().await.unwrap();
        at_prod.recv().await.unwrap();

        publish(&paths, "pill-router:ag-2", "ya29.free", far(), 2);
        assert_eq!(post(&paths, "/v1internal:generateContent", "ya29.free").await.status().as_u16(), 200);
        asked.recv().await.unwrap();
        assert_eq!(header_of(&at_daily.recv().await.unwrap(), "authorization").as_deref(), Some("Bearer ya29.free"));
        assert_eq!(post(&paths, "/v1internal:generateContent", "ya29.gcp").await.status().as_u16(), 200);
        assert_eq!(header_of(&at_prod.recv().await.unwrap(), "authorization").as_deref(), Some("Bearer ya29.gcp"), "the draining account's own origin");
        assert_eq!(post(&paths, "/v1internal:generateContent", "ya29.free").await.status().as_u16(), 200);
        at_daily.recv().await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(asked.try_recv().is_err(), "each account's terms read once");
        assert!(at_prod.try_recv().is_err() && at_daily.try_recv().is_err());

        // Back to the first account: its origin is known, its terms not read again.
        publish(&paths, "pill-router:ag-1", "ya29.gcp2", far(), 3);
        assert_eq!(post(&paths, "/v1internal:generateContent", "ya29.gcp2").await.status().as_u16(), 200);
        at_prod.recv().await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(asked.try_recv().is_err(), "an account coming back keeps its origin");
    }

    /// At most [`MAX_DRAINING_LEASES`] accounts drain, the oldest let go
    /// first; the same two accounts leased by turns are kept once each, never
    /// letting another go.
    #[tokio::test]
    async fn draining_leases_are_bounded_and_a_ping_pong_is_kept_once() {
        let (addr, mut seen) = ok_upstream().await;
        let paths = scratch();
        let _guard = start_with_config(&paths, config(addr)).await.unwrap();
        publish(&paths, "pill-router:ag-c", "ya29.c1", far(), 1);
        publish(&paths, "pill-router:ag-a", "ya29.a1", far(), 2);
        for round in 0..(MAX_DRAINING_LEASES as u64 * 2) {
            publish(&paths, "pill-router:ag-b", "ya29.b1", far(), 3 + round * 2);
            publish(&paths, "pill-router:ag-a", "ya29.a1", far(), 4 + round * 2);
        }
        assert!(accepts_draining(&paths, "ya29.c1"), "a ping-pong never lets an older account go");
        assert!(accepts_draining(&paths, "ya29.b1"));
        assert!(accepts(&paths, "ya29.a1"));
        assert_eq!(proxy_of(&paths).unwrap().lease.lock().unwrap().draining.len(), 3, "c, a and b once each");

        let others: Vec<String> = (0..MAX_DRAINING_LEASES).map(|at| format!("ya29.x{at}")).collect();
        for (at, token) in others.iter().enumerate() {
            publish(&paths, &format!("pill-router:ag-x{at}"), token, far(), 100 + at as u64);
        }
        assert_eq!(proxy_of(&paths).unwrap().lease.lock().unwrap().draining.len(), MAX_DRAINING_LEASES);
        assert_gone(post(&paths, "/v1internal:generateContent", "ya29.c1").await, ROTATED).await;
        assert_eq!(post(&paths, "/v1internal:generateContent", "ya29.x0").await.status().as_u16(), 200);
        assert_eq!(header_of(&seen.recv().await.unwrap(), "authorization").as_deref(), Some("Bearer ya29.x0"));
    }

    /// Taken back, or the proxy's last guard dropped: every draining account
    /// is refused at once with the lease.
    #[tokio::test]
    async fn a_take_back_clears_every_draining_lease() {
        let (addr, mut seen) = ok_upstream().await;
        let paths = scratch();
        let guard = start_with_config(&paths, config(addr)).await.unwrap();
        publish(&paths, "pill-router:ag-1", "ya29.a1", far(), 1);
        publish(&paths, "pill-router:ag-2", "ya29.b1", far(), 2);
        assert!(accepts_draining(&paths, "ya29.a1"));
        revoke(&paths);
        assert!(!accepts_draining(&paths, "ya29.a1") && !accepts(&paths, "ya29.b1"));
        for token in ["ya29.a1", "ya29.b1"] {
            assert_gone(post(&paths, "/v1internal:generateContent", token).await, REVOKED).await;
        }
        // Leased again: the account taken back never drains.
        publish(&paths, "pill-router:ag-3", "ya29.c1", far(), 3);
        assert_gone(post(&paths, "/v1internal:generateContent", "ya29.a1").await, ROTATED).await;
        publish(&paths, "pill-router:ag-4", "ya29.d1", far(), 4);
        assert!(accepts_draining(&paths, "ya29.c1"));
        let proxy = guard.proxy.clone();
        drop(guard);
        {
            let state = proxy.lease.lock().unwrap();
            assert!(state.active.is_none() && state.draining.is_empty(), "the last guard dropped clears both");
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(seen.try_recv().is_err());
    }

    /// `is_spent_digest`, in one look: a token no lease takes (its drain
    /// lapsed, let go past the most kept, taken back, or never handed out) is
    /// spent, as is one with too little of its drain left; one of the lease
    /// held, even at its expiry, or of a longer drain is not. No proxy:
    /// nothing is spent.
    #[tokio::test]
    async fn a_token_no_lease_takes_or_soon_will_not_is_spent() {
        use std::sync::atomic::Ordering::SeqCst;
        let d = |token: &str| TurnGrant::token_digest_of(token);
        assert!(!is_spent_digest(&scratch(), &d("ya29.none")));
        let paths = scratch();
        let start = 1_000_000;
        let (clock, now_ms) = manual_clock(start);
        let _guard = start_with_config(&paths, Config { now_ms, ..Config::default() }).await.unwrap();
        let hour = 3_600_000;
        publish(&paths, "pill-router:ag-a", "ya29.a1", start + hour, 1);
        clock.store(start + hour, SeqCst);
        assert!(!is_spent_digest(&paths, &d("ya29.a1")), "the lease held, at its expiry");
        assert!(is_spent_digest(&paths, &d("ya29.never")));
        clock.store(start, SeqCst);
        publish(&paths, "pill-router:ag-b", "ya29.b1", start + 10 * hour, 2);
        // The edge of what a turn is kept for, then the drain's own end.
        let edge = start + hour - DRAIN_MARGIN_MS - DRAIN_KEEPS_TURN_MS;
        clock.store(edge, SeqCst);
        assert!(!is_spent_digest(&paths, &d("ya29.a1")));
        for at in [edge + 1, start + hour - DRAIN_MARGIN_MS - 1, start + hour - DRAIN_MARGIN_MS, start + 2 * hour] {
            clock.store(at, SeqCst);
            assert!(is_spent_digest(&paths, &d("ya29.a1")), "{at}");
        }
        assert!(!is_spent_digest(&paths, &d("ya29.b1")));
        // Let go past the most kept, though its token lasts for hours.
        for n in 0..=MAX_DRAINING_LEASES {
            publish(&paths, &format!("pill-router:ag-x{n}"), &format!("ya29.x{n}"), start + 10 * hour, 3 + n as u64);
        }
        assert!(!accepts_digest(&paths, &d("ya29.b1")) && is_spent_digest(&paths, &d("ya29.b1")), "let go");
        // Taken back: every one of them.
        revoke(&paths);
        assert!(is_spent_digest(&paths, &d("ya29.x8")) && is_spent_digest(&paths, &d("ya29.x1")));
    }

    /// `accepts_digest` says what `authorize` would: a token of the lease
    /// held (renewed, or at its expiry awaiting renewal) or of an unexpired
    /// drain is taken; one past its drain, let go past the most kept, taken
    /// back, or of an earlier stint of an account leased again, is not. No
    /// proxy: nothing to refuse it.
    #[tokio::test]
    async fn accepts_digest_says_whether_a_process_token_is_still_sent_on() {
        let d = |token: &str| TurnGrant::token_digest_of(token);
        // (a) No proxy running for the folder.
        assert!(accepts_digest(&scratch(), &d("ya29.none")));

        let paths = scratch();
        let start = 1_000_000;
        let (clock, now_ms) = manual_clock(start);
        let _guard = start_with_config(&paths, Config { now_ms, ..Config::default() }).await.unwrap();
        // (b) The active lease, renewed: both its tokens; at and past its
        // expiry (awaiting the hub's renewal) still.
        publish(&paths, "pill-router:ag-a", "ya29.a1", start + 600_000, 1);
        publish(&paths, "pill-router:ag-a", "ya29.a2", start + 600_000, 2);
        assert!(accepts_digest(&paths, &d("ya29.a1")) && accepts_digest(&paths, &d("ya29.a2")));
        assert!(!accepts_digest(&paths, &d("ya29.never")));
        clock.store(start + 600_000, std::sync::atomic::Ordering::SeqCst);
        assert!(accepts_digest(&paths, &d("ya29.a2")), "an active lease at its expiry waits for renewal, never refused as rotated");
        clock.store(start + 700_000, std::sync::atomic::Ordering::SeqCst);
        assert!(accepts_digest(&paths, &d("ya29.a1")));

        // (c) Rotated out A -> B, A unexpired: A's tokens drain.
        clock.store(start, std::sync::atomic::Ordering::SeqCst);
        publish(&paths, "pill-router:ag-b", "ya29.b1", start + 3_600_000, 3);
        assert!(accepts_digest(&paths, &d("ya29.a1")) && accepts_digest(&paths, &d("ya29.a2")));
        assert!(accepts_digest(&paths, &d("ya29.b1")));
        // (d) Within the drain margin, and once lapsed: refused.
        for at in [600_000 - DRAIN_MARGIN_MS, 600_000] {
            clock.store(start + at, std::sync::atomic::Ordering::SeqCst);
            assert!(!accepts_digest(&paths, &d("ya29.a1")) && !accepts_digest(&paths, &d("ya29.a2")), "{at}");
        }
        assert!(accepts_digest(&paths, &d("ya29.b1")));

        // (g) B -> A again, a new stint: the first stint's tokens, lapsed,
        // are never taken; the new one's are.
        publish(&paths, "pill-router:ag-a", "ya29.a3", start + 3_600_000, 4);
        assert!(!accepts_digest(&paths, &d("ya29.a1")) && !accepts_digest(&paths, &d("ya29.a2")));
        assert!(accepts_digest(&paths, &d("ya29.a3")));
        assert!(accepts_digest(&paths, &d("ya29.b1")), "B drains");

        // (e) Let go past the most draining leases kept: refused before it lapses.
        for at in 0..MAX_DRAINING_LEASES {
            publish(&paths, &format!("pill-router:ag-x{at}"), &format!("ya29.x{at}"), start + 3_600_000, 10 + at as u64);
        }
        assert!(!accepts_digest(&paths, &d("ya29.b1")), "the oldest drain is let go");
        assert!(accepts_digest(&paths, &d("ya29.a3")) && accepts_digest(&paths, &d("ya29.x0")));

        // (f) Taken back: nothing is.
        revoke(&paths);
        let newest = format!("ya29.x{}", MAX_DRAINING_LEASES - 1);
        for token in ["ya29.a3", "ya29.x0", newest.as_str()] {
            assert!(!accepts_digest(&paths, &d(token)), "{token}");
        }
    }

    /// Taken back (a revoke, a sandbox's sleep): refused at once, a request
    /// waiting for a renewal woken and refused too.
    #[tokio::test]
    async fn a_lease_taken_back_is_refused_at_once_its_waiters_too() {
        let (addr, mut seen) = ok_upstream().await;
        let paths = scratch();
        let _guard = start_with_config(&paths, Config { wait_for_renewal: Duration::from_secs(20), ..config(addr) }).await.unwrap();
        // Within a minute of its expiry: a call waits for the renewal.
        publish(&paths, "pill-router:ag-1", "ya29.late", now() + 30_000, 1);
        let waiting = {
            let paths = paths.clone();
            tokio::spawn(async move {
                let began = Instant::now();
                let answer = post(&paths, "/v1internal:generateContent", "ya29.late").await;
                (answer, began.elapsed())
            })
        };
        tokio::time::sleep(Duration::from_millis(400)).await;
        revoke(&paths);
        let (answer, took) = tokio::time::timeout(Duration::from_secs(10), waiting).await.unwrap().unwrap();
        assert!(took < Duration::from_secs(5), "woken by the take-back, never left to its wait: {took:?}");
        assert_gone(answer, REVOKED).await;
        assert_gone(post(&paths, "/v1internal:generateContent", "ya29.late").await, REVOKED).await;
        assert!(lease_of(&paths).is_none());
        assert!(seen.try_recv().is_err());
    }

    /// m1: a large body sent with a token the lease does not take is read
    /// whole before the refusal, so the caller reads a clean `410`, never a
    /// reset connection; the same for a missing bearer's `401`.
    #[tokio::test]
    async fn a_refusal_of_a_large_request_is_answered_once_its_body_is_read() {
        let (addr, mut seen) = ok_upstream().await;
        let paths = scratch();
        let _guard = start_with_config(&paths, config(addr)).await.unwrap();
        publish(&paths, "pill-router:ag-1", "ya29.a1", far(), 1);
        publish(&paths, "pill-router:ag-2", "ya29.b1", far(), 2);
        let big = vec![b'x'; 256 * 1024];
        let url = format!("{}/v1internal:streamGenerateContent?alt=sse", base_url(&paths).unwrap());
        let send = |bearer: Option<&'static str>| {
            let mut request = client().post(&url).header("content-type", "application/json").body(big.clone());
            if let Some(bearer) = bearer {
                request = request.bearer_auth(bearer);
            }
            request.send()
        };
        assert_gone(send(Some("ya29.forged")).await.expect("answered, never reset"), ROTATED).await;
        let why = assert_refused(send(None).await.expect("answered, never reset"), 401, "UNAUTHENTICATED").await;
        assert_eq!(why, "no bearer token");
        revoke(&paths);
        assert_gone(send(Some("ya29.b1")).await.expect("answered, never reset"), REVOKED).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(seen.try_recv().is_err(), "nothing refused was passed on");
    }

    /// Within a minute of its expiry a call waits for the hub's renewal, and
    /// is sent on with it; with none, it waits once per lease version, then is
    /// sent on while the token lasts, and refused once it has lapsed.
    #[tokio::test]
    async fn a_late_call_waits_once_for_the_hubs_renewal() {
        let (addr, mut seen) = ok_upstream().await;
        let paths = scratch();
        let _guard = start_with_config(&paths, config(addr)).await.unwrap();
        let call = |token: &'static str| {
            let paths = paths.clone();
            tokio::spawn(async move {
                let began = Instant::now();
                let answer = post(&paths, "/v1internal:generateContent", token).await;
                (answer, began.elapsed())
            })
        };

        // Renewed while it waits: sent on with the renewal at once.
        publish(&paths, "pill-router:ag-1", "ya29.t1", now() + 30_000, 1);
        let waiting = call("ya29.t1");
        tokio::time::sleep(Duration::from_millis(200)).await;
        publish(&paths, "pill-router:ag-1", "ya29.t2", far(), 2);
        let (answer, took) = waiting.await.unwrap();
        assert_eq!(answer.status().as_u16(), 200);
        assert!(took < Duration::from_millis(1400), "sent on as the renewal came: {took:?}");
        assert_eq!(header_of(&seen.recv().await.unwrap(), "authorization").as_deref(), Some("Bearer ya29.t2"));

        // Late again, and no renewal comes: the first call waits it out, then
        // is sent on (the token still lasts); the next never waits again for
        // the same version.
        publish(&paths, "pill-router:ag-1", "ya29.t3", now() + 30_000, 3);
        let (answer, took) = call("ya29.t1").await.unwrap();
        assert_eq!(answer.status().as_u16(), 200);
        assert!(took >= Duration::from_millis(1400), "waited for a renewal: {took:?}");
        assert_eq!(header_of(&seen.recv().await.unwrap(), "authorization").as_deref(), Some("Bearer ya29.t3"));
        let (answer, took) = call("ya29.t3").await.unwrap();
        assert_eq!(answer.status().as_u16(), 200);
        assert!(took < Duration::from_millis(1000), "never a second wait for the same version: {took:?}");
        seen.recv().await.unwrap();

        // Lapsing before any renewal: refused once the wait is over.
        publish(&paths, "pill-router:ag-1", "ya29.t4", now() + 500, 4);
        let (answer, took) = call("ya29.t4").await.unwrap();
        assert!(took >= Duration::from_millis(1400), "waited for a renewal: {took:?}");
        // A real lapse is refused `410` like a rotation (never `401`), in
        // words the hub reads as the node's own lapse.
        assert_eq!(assert_refused(answer, 410, "UNAVAILABLE").await, EXPIRED);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(seen.try_recv().is_err(), "a lapsed token is never sent on");
    }

    /// A wait spent a minute before the lapse never starves a call at the
    /// lapse itself of a bounded wait of its own: it waits once more for the
    /// renewal, and is sent on with it when it comes; a second call at the
    /// lapse of the same version is refused at once.
    #[tokio::test]
    async fn a_wait_before_the_lapse_leaves_one_for_a_call_at_it() {
        let (addr, mut seen) = ok_upstream().await;
        let paths = scratch();
        let start = 1_000_000;
        let expires = start + 600_000;
        let (clock, now_ms) = manual_clock(start);
        let _guard = start_with_config(&paths, Config { wait_for_renewal: Duration::from_millis(1500), now_ms, ..config(addr) }).await.unwrap();
        publish(&paths, "pill-router:ag-1", "ya29.t1", expires, 1);

        // 55s before the lapse: waits once, then is sent on.
        clock.store(expires - 55_000, std::sync::atomic::Ordering::SeqCst);
        let began = Instant::now();
        assert_eq!(post(&paths, "/v1internal:generateContent", "ya29.t1").await.status().as_u16(), 200);
        assert!(began.elapsed() >= Duration::from_millis(1400), "waited before the lapse: {:?}", began.elapsed());
        assert_eq!(header_of(&seen.recv().await.unwrap(), "authorization").as_deref(), Some("Bearer ya29.t1"));

        // At the lapse: a wait of its own, and the renewal it waits for is
        // the one it is sent on with.
        clock.store(expires, std::sync::atomic::Ordering::SeqCst);
        let waiting = {
            let paths = paths.clone();
            tokio::spawn(async move {
                let began = Instant::now();
                let answer = post(&paths, "/v1internal:generateContent", "ya29.t1").await;
                (answer, began.elapsed())
            })
        };
        tokio::time::sleep(Duration::from_millis(300)).await;
        publish(&paths, "pill-router:ag-1", "ya29.t2", expires + 3_600_000, 2);
        let (answer, took) = waiting.await.unwrap();
        assert_eq!(answer.status().as_u16(), 200, "never refused without a wait at the lapse");
        assert!(took >= Duration::from_millis(250) && took < Duration::from_millis(1400), "sent on as the renewal came: {took:?}");
        assert_eq!(header_of(&seen.recv().await.unwrap(), "authorization").as_deref(), Some("Bearer ya29.t2"));

        // The renewal lapses too: the first call at its lapse waits it out,
        // the next of the same version is refused at once.
        clock.store(expires + 3_600_000, std::sync::atomic::Ordering::SeqCst);
        let began = Instant::now();
        let answer = post(&paths, "/v1internal:generateContent", "ya29.t2").await;
        assert!(began.elapsed() >= Duration::from_millis(1400), "waited at the lapse: {:?}", began.elapsed());
        assert_eq!(assert_refused(answer, 410, "UNAVAILABLE").await, EXPIRED);
        let began = Instant::now();
        let answer = post(&paths, "/v1internal:generateContent", "ya29.t2").await;
        assert!(began.elapsed() < Duration::from_millis(1000), "never a second wait at the same lapse: {:?}", began.elapsed());
        assert_eq!(assert_refused(answer, 410, "UNAVAILABLE").await, EXPIRED);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(seen.try_recv().is_err(), "a lapsed token is never sent on");
    }

    /// An account on Google Cloud's terms is sent to Cloud Code's production
    /// origin, any other to the consumer one; read once per account, again for
    /// another account, and never kept when its terms could not be read.
    #[tokio::test]
    async fn the_accounts_terms_choose_its_cloud_code_origin() {
        let (terms, mut asked) = upstream(|stream, request| async move {
            match header_of(&request, "authorization").as_deref() {
                Some("Bearer ya29.gcp") => reply(stream, "200 OK", "{\"paidTier\":{\"id\":\"g1-pro-tier\",\"usesGcpTos\":true}}").await,
                Some("Bearer ya29.broken") => reply(stream, "500 Internal Server Error", "{}").await,
                _ => reply(stream, "200 OK", "{\"currentTier\":{\"id\":\"free-tier\"}}").await,
            }
        })
        .await;
        let (prod, mut at_prod) = ok_upstream().await;
        let (daily, mut at_daily) = ok_upstream().await;
        let paths = scratch();
        let config = Config {
            fixed_upstream: None,
            load_code_assist_url: format!("http://{terms}/v1internal:loadCodeAssist"),
            prod_upstream: format!("http://{prod}"),
            daily_upstream: format!("http://{daily}"),
            ..config(prod)
        };
        let _guard = start_with_config(&paths, config).await.unwrap();
        let call = |token: &'static str| {
            let paths = paths.clone();
            async move { client().post(format!("{}/v1internal:generateContent", base_url(&paths).unwrap())).bearer_auth(token).header("user-agent", "antigravity/1.5.2").body("{}").send().await.unwrap() }
        };

        publish(&paths, "pill-router:ag-1", "ya29.gcp", far(), 1);
        assert_eq!(call("ya29.gcp").await.status().as_u16(), 200);
        let asked_first = asked.recv().await.unwrap();
        assert!(asked_first.starts_with("POST /v1internal:loadCodeAssist HTTP/1.1"), "{asked_first}");
        assert!(asked_first.ends_with("{\"metadata\":{\"ideType\":\"ANTIGRAVITY\"}}"), "{asked_first}");
        assert_eq!(header_of(&asked_first, "user-agent").as_deref(), Some("antigravity/1.5.2"));
        assert_eq!(header_of(&asked_first, "content-type").as_deref(), Some("application/json"));
        at_prod.recv().await.unwrap();
        assert_eq!(call("ya29.gcp").await.status().as_u16(), 200);
        at_prod.recv().await.unwrap();
        assert!(asked.try_recv().is_err(), "read once per account");

        // Another account: read again, and its own origin.
        publish(&paths, "pill-router:ag-2", "ya29.free", far(), 2);
        assert_eq!(call("ya29.free").await.status().as_u16(), 200);
        asked.recv().await.unwrap();
        at_daily.recv().await.unwrap();

        // Terms that cannot be read: the consumer origin, and read again next time.
        publish(&paths, "pill-router:ag-3", "ya29.broken", far(), 3);
        for _ in 0..2 {
            assert_eq!(call("ya29.broken").await.status().as_u16(), 200);
            asked.recv().await.unwrap();
            at_daily.recv().await.unwrap();
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(at_prod.try_recv().is_err());
    }

    /// P2-1: connections that send nothing (or half a head) never hold the
    /// proxy's slots: each is let go after the header timeout, and a real call
    /// waiting behind them is served.
    #[tokio::test]
    async fn idle_connections_never_starve_the_proxy() {
        let (addr, mut seen) = ok_upstream().await;
        let paths = scratch();
        let _guard = start_with_config(&paths, Config { max_connections: 4, ..config(addr) }).await.unwrap();
        publish(&paths, "pill-router:ag-1", "ya29.v1", far(), 1);
        let port = port_of(&paths);
        let mut idle = Vec::new();
        for at in 0..4 {
            let mut stream = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
            if at == 3 {
                stream.write_all(b"POST /r/").await.unwrap();
            }
            idle.push(stream);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        let began = Instant::now();
        let answer = tokio::time::timeout(Duration::from_secs(5), post(&paths, "/v1internal:generateContent", "ya29.v1")).await.expect("served once the idle ones are let go");
        assert_eq!(answer.status().as_u16(), 200);
        assert!(began.elapsed() < Duration::from_secs(3), "{:?}", began.elapsed());
        seen.recv().await.unwrap();
        for mut stream in idle {
            let mut buf = [0u8; 256];
            let read = tokio::time::timeout(Duration::from_secs(3), stream.read(&mut buf)).await.expect("let go, never held");
            // Closed (or reset), or answered `408` by the server and then closed.
            if let Ok(n) = read
                && n > 0
            {
                assert!(String::from_utf8_lossy(&buf[..n]).starts_with("HTTP/1.1 408"), "{}", String::from_utf8_lossy(&buf[..n]));
            }
        }
    }

    /// P1-R3: every refusal `agy` can meet mid-turn is, word for word, one the
    /// hub fails the turn on ([`zeron_proto::bare_request_failed`]) instead of
    /// settling it done; only a real lapse carries a refused token's words,
    /// and an oversized body its permanent `413`.
    #[test]
    fn every_refusal_agy_streams_mid_turn_fails_the_turn() {
        let too_large = too_large_message();
        let all = [REVOKED, ROTATED, EXPIRED, UNREACHABLE, UPSTREAM_FAILED, HEADERS_FAILED, BODY_TIMEOUT, too_large.as_str()];
        for message in all {
            assert_eq!(zeron_proto::bare_request_failed(message), Some(message), "{message}");
            assert!(zeron_proto::is_bare_provider_error(message), "{message}");
        }
        for message in [REVOKED, ROTATED, UNREACHABLE, UPSTREAM_FAILED, HEADERS_FAILED, BODY_TIMEOUT, too_large.as_str()] {
            let lower = message.to_ascii_lowercase();
            for refused in REFUSED_TOKEN_WORDS {
                assert!(!lower.contains(refused), "{refused} in {message}");
            }
        }
        // The node's own lapse: words the hub matches
        // (`grant_broker::is_local_lease_expired`) and never takes for the
        // account refused, with no `401` an older classifier would.
        let expired = EXPIRED.to_ascii_lowercase();
        assert!(expired.contains("antigravity leased token expired before renewal") && !expired.contains("401"), "{EXPIRED}");
        assert!(too_large.contains("413") && too_large.contains("32 MiB"), "{too_large}");
    }

    /// A body declared over the limit is refused `413` before it is read;
    /// Cloud Code out of reach is a `502` `agy` may retry; both worded as a
    /// request failure the hub fails the turn on.
    #[tokio::test]
    async fn an_oversized_body_and_an_unreachable_cloud_code_are_refused_in_agys_words() {
        let closed = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let addr = closed.local_addr().unwrap();
        drop(closed);
        let paths = scratch();
        let _guard = start_with_config(&paths, config(addr)).await.unwrap();
        publish(&paths, "pill-router:ag-1", "ya29.v1", far(), 1);
        let (port, secret) = (port_of(&paths), secret_of(&paths));
        let answer = raw(
            port,
            &format!("POST /r/{secret}/v1internal:generateContent HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer ya29.v1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", REQ_BODY_MAX + 1),
        )
        .await;
        assert!(answer.starts_with("HTTP/1.1 413"), "{answer}");
        assert!(answer.contains("x-pill-origin: antigravity-proxy"), "{answer}");
        let body: serde_json::Value = serde_json::from_str(answer.split("\r\n\r\n").nth(1).unwrap_or_default()).unwrap();
        assert_eq!(body["error"]["code"], 413, "{body}");
        assert_eq!(body["error"]["status"], "INVALID_ARGUMENT", "{body}");
        assert_eq!(body["error"]["message"], too_large_message(), "{body}");

        let message = assert_refused(post(&paths, "/v1internal:generateContent", "ya29.v1").await, 502, "UNAVAILABLE").await;
        assert_eq!(message, UNREACHABLE);
    }

    /// One proxy per node folder: started again, the same one is held; its last
    /// guard dropped, it stops and its folder's runs are given none.
    #[tokio::test]
    async fn one_proxy_per_node_folder_held_while_any_guard_is() {
        let paths = scratch();
        let other = scratch();
        let first = start(&paths).await.unwrap();
        let again = start(&paths).await.unwrap();
        let elsewhere = start(&other).await.unwrap();
        assert_eq!(base_url(&paths), base_url(&paths));
        assert_ne!(base_url(&paths), base_url(&other), "never one folder's another's");
        let url = base_url(&paths).unwrap();
        assert!(url.starts_with("http://127.0.0.1:") && url.contains("/r/"), "{url}");
        assert_eq!(secret_of(&paths).len(), 64);
        assert!(!format!("{first:?} {:?}", first.proxy).contains(&secret_of(&paths)), "the secret is never in Debug");
        publish(&paths, "pill-router:ag-1", "ya29.v1", far(), 1);
        drop(first);
        assert!(is_active(&paths), "still held");
        assert!(accepts(&paths, "ya29.v1"));
        drop(again);
        assert!(!is_active(&paths) && base_url(&paths).is_none());
        assert!(is_active(&other));
        // Nothing is published to, or taken back from, a folder with none.
        publish(&paths, "pill-router:ag-1", "ya29.v2", far(), 2);
        revoke(&paths);
        assert!(lease_of(&paths).is_none());
        drop(elsewhere);
    }
}
