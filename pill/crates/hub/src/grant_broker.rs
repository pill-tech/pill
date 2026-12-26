//! Antigravity's account, leased from pill-router's pool.
//!
//! Where the hub is told of a grant broker
//! (`PILL_HUB_ANTIGRAVITY_GRANT_BROKER_URL`, pill-router), Antigravity on
//! its own account runs on one of the router's accounts. A configured broker
//! takes precedence over a sign-in the hub keeps for Antigravity: with one,
//! that sign-in is not used for Antigravity's turns.
//!
//! The hub asks the router for a short-lived access token
//! (`POST /v1/grants/antigravity`) once per node, not per turn: every
//! Antigravity thread on a node reads the one `acp_token.json` in that
//! node's Antigravity home, so the lease's session is the node
//! (`node:<id>`), and a lease good for 30 more minutes is handed to the next
//! turn there as it is, at the same version: with no call to the router for
//! [`crate::grants::CONFIRM_FOR_MS`] after the router leased or confirmed it,
//! and after that once the router confirms it is still the node's (asked
//! again for the session, it gives the same token). A router that cannot be
//! reached to confirm it leaves it handed on for
//! [`crate::grants::UNCONFIRMED_GRACE_MS`]; one that refuses it ends it.
//! It is handed to the node as a grant of Antigravity's own files:
//! `acp_token.json`, holding the access token alone (an empty refresh token,
//! client id and secret: the router keeps those), and `auth` in
//! `settings.json` naming `oauth-personal` (its other keys kept).
//! Antigravity's own server then talks to Google with that token.
//!
//! Every lease asks for a token good for 30 minutes
//! (`min_validity_secs: 1800`), and one with less than 29 left is refused (a
//! minute for the clocks to differ). Antigravity's server keeps the token it
//! started with and cannot renew it, so a turn runs for at least 29 minutes
//! and at most about an hour on it: longer turns fail when the token lapses.
//!
//! A turn that fails on a limit, a refused token or Google turning the
//! account away is told to the router (`POST /v1/grants/antigravity/feedback`,
//! with the lease's token), so the account is set aside, and the turn tried
//! again names the accounts it already failed on (`exclude_accounts`).
//!
//! A turn whose account no longer offers its model
//! ([`model_not_advertised`]) is tried again on another account too, on the
//! same model, but the router is told nothing: it has no word for it, and
//! the account still serves its other models.
//!
//! A turn Google refused with a passing `400 INVALID_ARGUMENT` (B96
//! follow-up 9), wherever in the turn it came (on its first chunk or
//! mid-turn, after tool calls), is told to the router as
//! `invalid_argument`, with its model and session: an account near the end of its usage window
//! answers that way rather than with a limit, and the router sets the
//! account aside for the model once two sessions say so. The session is
//! the thread's own on its node ([`invalid_argument_session`]), not the
//! node's lease session, so two threads of one node count as two. Nothing
//! is set aside here for it: one session's refusal says too little of the
//! account. A router from before it answers such a report 400 naming the
//! outcome: taken as one that does not know it yet, quietly; any other 400
//! is logged as a malformed report, and never sent again either.
//!
//! Nothing here falls back to a sign-in of the node's: a broker that cannot
//! lease refuses the turn, or holds it while the router says to wait.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use pill_proto::wire::{GrantFile, GrantWrite, HarnessGrant, TurnGrant};
use pill_proto::Millis;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use zeroize::Zeroizing;

use crate::decisions::Https;
use crate::keys::Keys;

/// The hub secret the broker's key is read from where
/// `PILL_HUB_ANTIGRAVITY_GRANT_BROKER_KEY` is not set.
pub const KEY_SECRET: &str = "antigravity-grant-broker-key";
/// How long a lease may take.
pub const LEASE_WITHIN: Duration = Duration::from_secs(15);
/// How long asking the router again for a lease the node already holds
/// may take ([`LeaseRequest::confirm_only`]): short, as a router that does
/// not answer leaves the turn on the lease it has
/// ([`crate::grants::UNCONFIRMED_GRACE_MS`]).
///
/// Accepted residual: where the node's account was switched off and the
/// router rotates the session onto an account it has yet to discover a
/// project for, its answer can take longer than this (its project
/// discovery is bounded at 20 s). That confirmation times out and the node
/// keeps its lease for one grace while the router's discovery finishes and
/// keeps the project; the next confirmation then moves the node at once.
/// An account Google turned away is not run on meanwhile: its turns fail
/// and rotate off it ([`crate::grants::Grants::report_failed_turn`]).
pub const CONFIRM_WITHIN: Duration = Duration::from_secs(5);
/// How long a report of a failed turn may take.
pub const FEEDBACK_WITHIN: Duration = Duration::from_secs(5);
/// How long every token leased must still be good for, as the router is
/// asked (`min_validity_secs`).
pub const MIN_VALIDITY_SECS: u64 = 1800;
/// A token leased with less than this left is refused: the 30 minutes asked
/// for, less a minute for the clocks to differ.
pub const LEAST_LEFT_MS: Millis = 1_740_000;
/// A node's lease is handed to the next turn as it is while it has this
/// much left (and the router confirmed it lately:
/// [`crate::grants::CONFIRM_FOR_MS`]).
pub const REUSE_LEFT_MS: Millis = 1_800_000;
/// How long a lease the router says to wait out for a refused account or a
/// turn Google turned away is set aside: the router's longest, which locks
/// the account and unbinds it.
pub const BANNED_FOR_SECS: u64 = 86_400;
/// The most of an answer that is read.
const MOST: usize = 64 * 1024;
/// What a turn Google refused with a passing `400 INVALID_ARGUMENT` is told
/// to the router as ([`invalid_argument`]).
pub const INVALID_ARGUMENT: &str = "invalid_argument";
/// The account a broker grant names on the node: `pill-router:<id>`.
pub const ACCOUNT_PREFIX: &str = pill_proto::wire::LEASED_ACCOUNT_PREFIX;

const GOOGLE_TOKEN_URI: &str = "https://oauth2.googleapis.com/token";

/// Where the broker is, and the key the hub shows it. The key is never
/// printed: not in `Debug`, not in an error.
#[derive(Clone, PartialEq, Eq)]
pub struct BrokerSettings {
    /// Its address, checked, with no `/` at the end.
    pub url: String,
    pub key: Option<String>,
}

impl std::fmt::Debug for BrokerSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BrokerSettings").field("url", &self.url).field("key", &self.key.as_ref().map(|_| "<set>")).finish()
    }
}

/// A broker's address as the hub is told it, checked as pill-router's
/// address always is ([`pill_proto::api::check_pill_router_url`]): `https://`
/// anywhere, or `http://` to this machine, a private network or the tailnet
/// only (the tokens it gives must not cross the internet in the clear). No
/// user, query or fragment; the `/` at its end taken off.
pub fn broker_url(text: &str) -> Result<String, String> {
    const NAME: &str = "PILL_HUB_ANTIGRAVITY_GRANT_BROKER_URL";
    if text.trim().is_empty() {
        return Err(format!("{NAME} is empty"));
    }
    pill_proto::api::check_pill_router_url(text).map_err(|why| format!("{NAME}: {why}"))
}

/// Which broker a lease is asked of: the one the environment names
/// (`PILL_HUB_ANTIGRAVITY_GRANT_BROKER_URL`), or the workspace's
/// pill-router as it was connected at `generation`. A lease of one is never
/// handed to a turn that is to run on the other, and a lease of pill-router
/// at an earlier generation (its address, key or on/off changed since) is
/// taken back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LeaseSource {
    #[default]
    Env,
    PillRouter { generation: u64 },
}

/// What a lease is asked for: a model, the node's session, and the
/// accounts the turn has already failed on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LeaseRequest {
    pub model: Option<String>,
    /// `node:<id>`: every Antigravity thread on a node reads one token.
    pub session: String,
    pub exclude_accounts: Vec<String>,
    /// The broker it is asked of: never sent to it.
    pub source: LeaseSource,
    /// Of `exclude_accounts`, those left out only because a sibling turn on
    /// the same broker failed on them a moment ago (the report of it may
    /// still be on its way): never sent apart. Where they are what left no
    /// account to lease, the turn waits for them rather than failing.
    pub shared_exclusions: Vec<String>,
    /// Only to confirm the lease the node already holds is still the
    /// router's to hand (not disabled, rotated or set aside since): asked
    /// within [`CONFIRM_WITHIN`], not [`LEASE_WITHIN`]. Never sent.
    pub confirm_only: bool,
}

impl LeaseRequest {
    fn body(&self) -> Value {
        json!({
            "model": self.model,
            "session": self.session,
            "min_validity_secs": MIN_VALIDITY_SECS,
            "exclude_accounts": self.exclude_accounts,
        })
    }
}

/// The session a node's lease is asked for under.
pub fn node_session(node: &str) -> String {
    format!("node:{node}")
}

/// The session an `invalid_argument` report ([`INVALID_ARGUMENT`]) names: the
/// thread's own on its node, stable across its turns. The router sets an
/// account aside for a model once two sessions report it, so it is told
/// each thread apart, never the node's one lease session
/// ([`node_session`]), which every thread on the node shares. Leases, and
/// every other report, keep the node's.
pub fn invalid_argument_session(node: &str, thread: &str) -> String {
    format!("{}/{thread}", node_session(node))
}

/// Why nothing was leased, and whether to try again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LeaseError {
    /// Worth trying again: the router's accounts are all limited (429,
    /// waiting `retry_after` where it says), none can be leased now (503),
    /// the router failed (5xx), could not be reached or did not answer.
    /// `no_eligible` where it said none of its accounts can be leased.
    ///
    /// `broker_transient` where the router itself could not answer for its
    /// accounts: it could not be reached, did not answer in time or
    /// readably, failed (5xx but 503), or held the hub's key to its rate
    /// limit (429 `API key rate limit`). Only then may a node's lease be
    /// handed on unconfirmed ([`crate::grants::UNCONFIRMED_GRACE_MS`]). A
    /// refusal of the accounts (503, a 429 of the pool, of the key's budget,
    /// or any 429 not known to be the key's rate limit) never is.
    Retryable { retry_after: Option<Duration>, message: String, no_eligible: bool, broker_transient: bool },
    /// Not worth trying again as it is: the router refused the hub (its
    /// key) or the model, its accounts were turned away, or it answered
    /// with nothing usable. `model_only` where it refused the model asked
    /// for alone (`403 model_not_allowed`): another model may still be
    /// leased. Every other refusal is the harness's, whatever the model.
    Permanent { message: String, model_only: bool },
}

impl LeaseError {
    pub fn message(&self) -> &str {
        match self {
            LeaseError::Retryable { message, .. } | LeaseError::Permanent { message, .. } => message,
        }
    }

    /// Whether it refuses the model asked for alone, not the harness: a
    /// lease for another model may still be granted.
    pub fn model_only(&self) -> bool {
        matches!(self, LeaseError::Permanent { model_only: true, .. })
    }

    /// Worth trying again, and no failure of the router's to reach it.
    fn retryable(message: impl Into<String>) -> LeaseError {
        LeaseError::Retryable { retry_after: None, message: message.into(), no_eligible: false, broker_transient: false }
    }

    /// The router could not be reached or failed: worth trying again.
    fn unreachable(message: impl Into<String>) -> LeaseError {
        LeaseError::Retryable { retry_after: None, message: message.into(), no_eligible: false, broker_transient: true }
    }

    /// Whether the router itself could not answer for its accounts
    /// (`broker_transient`).
    pub fn broker_transient(&self) -> bool {
        matches!(self, LeaseError::Retryable { broker_transient: true, .. })
    }

    /// A refusal of the harness, whatever the model.
    pub(crate) fn permanent(message: impl Into<String>) -> LeaseError {
        LeaseError::Permanent { message: message.into(), model_only: false }
    }

    /// A refusal of the model asked for alone.
    fn model_refused(message: impl Into<String>) -> LeaseError {
        LeaseError::Permanent { message: message.into(), model_only: true }
    }
}

impl std::fmt::Display for LeaseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Antigravity's account could not be leased: {}", self.message())
    }
}

/// What the broker leases: one account's access token, and nothing to
/// renew it with.
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct Lease {
    pub account_id: String,
    #[serde(default)]
    pub account_label: Option<String>,
    #[serde(default)]
    pub plan_tier: Option<String>,
    pub access_token: String,
    #[serde(default)]
    pub token_type: Option<String>,
    #[serde(default)]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub expires_at_ms: Option<i64>,
    #[serde(default)]
    pub token_uri: Option<String>,
    #[serde(default)]
    pub scopes: Option<Vec<String>>,
    #[serde(default)]
    pub project_id: Option<String>,
}

impl std::fmt::Debug for Lease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lease").field("account_id", &self.account_id).field("expires_at_ms", &self.expires_at_ms).finish_non_exhaustive()
    }
}

impl Lease {
    /// When the token lapses: `expires_at_ms`, else `expires_at` read.
    pub fn lapses_at(&self) -> Option<Millis> {
        self.expires_at_ms.or_else(|| {
            let text = self.expires_at.as_deref()?.trim();
            chrono::DateTime::parse_from_rfc3339(text).ok().map(|t| t.timestamp_millis())
        })
    }

    /// The account the grant names on the node.
    pub fn account(&self) -> String {
        format!("{ACCOUNT_PREFIX}{}", self.account_id)
    }

    /// Whether it can be handed to a node at `now`: when it lapses; else
    /// why not. One with too little left is worth asking for again (the
    /// router renews ahead); one with nothing usable in it is not.
    pub fn check(&self, now: Millis) -> Result<Millis, LeaseError> {
        let id = self.account_id.trim();
        if id.is_empty() || id.len() > 200 || id.chars().any(|c| c.is_control()) {
            return Err(LeaseError::permanent("pill-router leased a token with no usable account id"));
        }
        if self.access_token.trim().is_empty() {
            return Err(LeaseError::permanent(format!("pill-router leased an empty token for `{id}`")));
        }
        if self.token_type.as_deref().is_some_and(|t| !t.trim().is_empty() && !t.trim().eq_ignore_ascii_case("bearer")) {
            return Err(LeaseError::permanent(format!("pill-router leased a token of a kind Antigravity does not take for `{id}`")));
        }
        let Some(at) = self.lapses_at() else {
            return Err(LeaseError::permanent(format!("pill-router leased a token for `{id}` with no expiry")));
        };
        if at - now < LEAST_LEFT_MS {
            return Err(LeaseError::retryable(format!("pill-router leased a token for `{id}` that lapses within 29 minutes, under the 30 asked for")));
        }
        Ok(at)
    }
}

/// Where a leased Antigravity grant writes its token, under the harness's
/// home.
const ANTIGRAVITY_TOKEN_FILE: &str = ".gemini/antigravity-acp/acp_token.json";

/// The grant of a lease, at `version`: Antigravity's `acp_token.json`, and
/// `auth` in its `settings.json` ([`crate::grants::antigravity_settings`]).
///
/// `acp_token.json` is read by its server's credential manager with
/// `google.oauth2.credentials.Credentials.from_authorized_user_info`, which
/// needs the keys `refresh_token`, `client_id` and `client_secret` there
/// (empty is taken), the token in `token`, and `expiry` as
/// `%Y-%m-%dT%H:%M:%S` in UTC (a `Z` and fractions are cut off). With no
/// refresh token, its manager never writes the file back (it refuses to
/// keep a sign-in it cannot renew). `project_id`, where the router knows
/// it, is the project the server adopts instead of asking for it.
pub fn grant_of(lease: &Lease, version: u64, now: Millis) -> Result<HarnessGrant, LeaseError> {
    let at = lease.check(now)?;
    let mut token = json!({
        "token": lease.access_token,
        "access_token": lease.access_token,
        "token_type": "Bearer",
        "token_uri": lease.token_uri.as_deref().map(str::trim).filter(|u| !u.is_empty()).unwrap_or(GOOGLE_TOKEN_URI),
        "refresh_token": "",
        "client_id": "",
        "client_secret": "",
        "expiry": rfc3339(at),
    });
    if let Some(scopes) = lease.scopes.as_ref().filter(|s| !s.is_empty()) {
        token["scopes"] = json!(scopes);
    }
    if let Some(project) = lease.project_id.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        token["project_id"] = json!(project);
    }
    Ok(HarnessGrant {
        harness: "antigravity".into(),
        account: lease.account(),
        version,
        expires_at: Some(at),
        files: vec![
            GrantFile { path: format!("{{home}}/{ANTIGRAVITY_TOKEN_FILE}"), write: GrantWrite::Whole { body: format!("{token:#}\n") } },
            crate::grants::antigravity_settings(),
        ],
        revoked: false,
    })
}

fn rfc3339(at: Millis) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(at).map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)).unwrap_or_default()
}

/// What a failed turn on a leased account says of it, as the router is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// `rate_limited`, `quota_exhausted`, `unauthorized`,
    /// `validation_required` or `invalid_argument` ([`INVALID_ARGUMENT`]).
    pub outcome: &'static str,
    pub retry_after_secs: Option<u64>,
    /// Google turned the account away (403 `PERMISSION_DENIED`,
    /// `TOS_VIOLATION`): it is set aside for the router's longest
    /// ([`BANNED_FOR_SECS`]), and never leased again for the turn.
    pub banned: bool,
}

/// What a failed turn on a leased account says of it:
///
/// - Google asking for the account to be verified (Antigravity's `Verify
///   your account to continue.` banner: [`validation_required`]):
///   `validation_required`, set aside like a ban, as no other turn on it
///   can run until someone signs in to verify it.
/// - Google turning the account away (403 `PERMISSION_DENIED` or
///   `TOS_VIOLATION`, a 403 forbidden, or Google's Terms of Service ban
///   notice, which agy streams as the turn's reply and the harness's banner
///   gate makes the turn's error: [`tos_banned`]): `rate_limited` for a day, which
///   the router takes as locking the account and unbinding it; never
///   `unauthorized`, which would only have its token renewed and handed out
///   again.
/// - A refused token (401, `unauthorized`, an invalid or lapsed token):
///   `unauthorized`, which has the router renew it.
/// - A quota or usage allowance run out (Antigravity's `Usage Limit
///   Reached` banner, a usage limit, or a quota resetting five minutes or
///   more from now that is no per-minute limit: [`quota_exhausted`]):
///   `quota_exhausted`, for as long as it says.
/// - Any other limit (429, `rate limit`, `too many requests`):
///   `rate_limited`, for as long as it says.
///
/// None for anything else, and for an MCP server that failed to start
/// (B97, [`crate::runner::mcp_init_failure`] in the error's headline):
/// whatever it says of a limit, a sign-in or a ban is that server's, never
/// the leased account's.
///
/// A 401 or 403 and the common words of a refusal (`unauthorized`,
/// `unauthenticated`, `permission_denied`, `forbidden`) count only in the
/// error's first line, the harness's own headline: what follows may be a
/// tool's (`HTTP 401 unauthorized` from a registry is no refusal of the
/// account). Google's and OAuth's own structured words (`TOS_VIOLATION`,
/// `invalid_grant`, `invalid_token`, …) count wherever they are.
///
/// None too for the node's own Cloud Code proxy refusing a lease that
/// lapsed on the node before the hub's renewal reached it, said in the
/// error's headline ([`is_local_lease_expired`]): the account is healthy,
/// so pill-router is never told it was refused and it is never set aside.
/// Google's validation and bans are read first, wherever they are.
///
/// A model reply stream a gateway answered with an HTTP failure is read by
/// its status line alone ([`crate::runner::stream_chunk_headline`]): what its
/// headers hold (`X-Quota-Project`, `X-Error: invalid_grant`) is no word on
/// the account. How long to wait is still read from them (`Retry-After`).
pub fn outcome_of(error: &str) -> Option<Outcome> {
    let said = crate::runner::stream_chunk_headline(error).unwrap_or(error);
    let lower = said.to_lowercase();
    let first_line = lower.lines().next().unwrap_or_default();
    if crate::runner::mcp_init_failure(first_line) {
        return None;
    }
    if validation_required(said) {
        return Some(Outcome { outcome: "validation_required", retry_after_secs: None, banned: true });
    }
    // A file's "permission denied" (with a space) is not Google's.
    let forbidden = lower.contains("tos_violation")
        || tos_banned(&lower)
        || first_line.contains("permission_denied")
        || (crate::runner::status_code(first_line, "403") && (first_line.contains("forbidden") || first_line.contains("permission")));
    if forbidden {
        return Some(Outcome { outcome: "rate_limited", retry_after_secs: Some(BANNED_FOR_SECS), banned: true });
    }
    // Read after Google's validation and bans (they win wherever they are)
    // and before any refusal: the node's own proxy's `401` (an older
    // node's) is never the account's `unauthorized`.
    if is_local_lease_expired(first_line) {
        return None;
    }
    // The node's own proxy's words said lower down (`… leased token expired
    // before renewal`) are no `token expired` of Google's or OAuth's.
    let structured = lower.replace(LOCAL_LEASE_EXPIRED, "");
    let refused = crate::runner::status_code(first_line, "401")
        || ["unauthorized", "unauthenticated"].iter().any(|said| first_line.contains(said))
        || ["invalid_grant", "invalid authentication credentials", "invalid_token", "token has been expired or revoked", "token expired"].iter().any(|said| structured.contains(said));
    if refused {
        return Some(Outcome { outcome: "unauthorized", retry_after_secs: None, banned: false });
    }
    if crate::runner::limit_of_account(&lower) {
        // Read from the error as it was written: a reset at a time
        // (`quotaResetTimeStamp`, an HTTP date) is read the same either way.
        let after = crate::runner::retry_after(error);
        let wait = after.map(|d| d.as_secs().max(1));
        let outcome = if quota_exhausted(&lower, after) { "quota_exhausted" } else { "rate_limited" };
        return Some(Outcome { outcome, retry_after_secs: wait, banned: false });
    }
    None
}

/// What the harness says of a model its session does not offer, before the
/// model's name, lowercase (`zeron_harness`'s ACP client).
const NOT_ADVERTISED: &str = "agent does not advertise requested model ";
/// What it says between that name and the models the session does offer.
const ADVERTISED_ARE: &str = "; available models:";

/// Whether a failed turn's `error` says the account it ran on does not offer
/// its model at all, at any effort: `agent does not advertise requested model
/// <model>; available models: <list>` in the error's first line, the
/// harness's own headline, with at least one model listed and none of them
/// the one asked for, nor another effort of it. Another account may still
/// offer it, so the turn is tried again on one
/// ([`crate::grants::Grants::report_failed_turn_with`]).
///
/// Never where the list has the model at another effort, or by its base
/// name: the account offers it, and only the name the hub asked by is wrong,
/// as it would be on every account. Never where the session listed no model
/// (B129's `: the session advertised no models`, or an empty list): agy
/// itself failed to start, which says nothing of the account. Never an MCP
/// server that failed to start ([`crate::runner::mcp_init_failure`]).
///
/// No [`Outcome`] ([`outcome_of`] stays None for it): the router is never
/// told, as the account is healthy for every other model.
pub(crate) fn model_not_advertised(error: &str) -> bool {
    let first = error.lines().next().unwrap_or_default().trim().to_ascii_lowercase();
    if crate::runner::mcp_init_failure(&first) {
        return false;
    }
    let Some((requested, listed)) = first.split_once(NOT_ADVERTISED).and_then(|(_, rest)| rest.split_once(ADVERTISED_ARE)) else { return false };
    let requested = base_model(requested);
    let mut listed = listed.split(',').map(base_model).filter(|model| !model.is_empty()).peekable();
    !requested.is_empty() && listed.peek().is_some() && listed.all(|model| model != requested)
}

/// A model's name with no effort: neither Cloud Code's in brackets
/// (`gemini-4-neon-high(high)`) nor the slug's own after its last dash, as
/// `harness_route::antigravity_slug` reads them.
fn base_model(name: &str) -> &str {
    let name = name.trim();
    let bare = name
        .strip_suffix(')')
        .and_then(|name| name.split_once('('))
        .filter(|(base, effort)| !base.trim().is_empty() && pill_proto::catalog::effort_rank(effort).is_some())
        .map_or(name, |(base, _)| base.trim());
    pill_proto::catalog::split_effort(bare).0
}

/// The words of the node's Cloud Code proxy refusing a call on a lease that
/// lapsed on the node before the hub's renewal reached it, lowercase:
/// `pill-node`'s `antigravity_ccpa_proxy::EXPIRED`, as older nodes word it
/// (`… before renewal (HTTP 401).`, answered `401`) and newer ones (`…
/// before renewal.`, answered `410`).
const LOCAL_LEASE_EXPIRED: &str = "antigravity leased token expired before renewal";

/// Whether a failed turn's `error` is the node's own Cloud Code proxy
/// refusing a lease that lapsed on the node before the hub's renewal came
/// (any case, either wording), said in its first line, the harness's own
/// headline: never the account refused by Google, so it is no
/// `unauthorized` of the account's ([`outcome_of`]), no sign-in of the
/// harness's refused (`runner::signin_refused`), and the turn runs again
/// on a fresh lease (`runner::transient_resume_kind`). Said lower down
/// only (a tool's output, an earlier attempt quoted), it is not the cause
/// the turn ended on, and whatever its headline says stands.
pub(crate) fn is_local_lease_expired(error: &str) -> bool {
    error.lines().next().unwrap_or_default().to_lowercase().contains(LOCAL_LEASE_EXPIRED)
}

/// Google's Terms of Service ban notice, as agy streams it as the reply of
/// every turn on an account Google disabled, lowercase: `This service has
/// been disabled in this account for violation of Terms of Service. Please
/// submit an appeal to continue using this product.` then `Submit Appeal:
/// https://antigravity.google.com/appeal`.
const TOS_NOTICE: &str = "disabled in this account for violation of terms of service";

/// Whether `lower` (an error, lowercase) holds Google's Terms of Service ban
/// notice's words, wherever they are. Like `TOS_VIOLATION`, they are
/// Google's own. They reach [`outcome_of`] as a turn's error mostly where
/// the harness's banner gate caught the notice: the reply was nothing but
/// its whole lines and the turn ended on it (`zeron_harness`'s
/// `quota_banner`). They can come other ways too: a session restore error
/// (`session/load`, `session/resume`, the agent's stderr meanwhile) the
/// harness did not divert (it diverts any holding these words,
/// `is_tos_restore_error`, as a replay of the session's persisted reply),
/// or agy's own provider error behind `Agent execution error:` (B96-4).
/// Any of them reads as the ban. Its appeal link alone is no ban.
pub(crate) fn tos_banned(lower: &str) -> bool {
    lower.contains(TOS_NOTICE)
}

/// The ban notice's first sentence, lowercase.
const TOS_SENTENCE: &str = "this service has been disabled in this account for violation of terms of service.";
/// The ban notice's second sentence, lowercase: on the first line after the
/// first sentence, or on a line of its own.
const TOS_APPEAL: &str = "please submit an appeal to continue using this product.";
/// The ban notice's appeal link line, lowercase: a query or fragment may
/// follow the link.
const TOS_LINK: &str = "submit appeal: https://antigravity.google.com/appeal";

/// One line of the ban notice ([`is_tos_notice`]), its whitespace runs made
/// one space, trimmed and lowercase: its first line (the first sentence,
/// the second after it or not), or any later line (the second sentence, or
/// the appeal link with its query or fragment, if any).
fn tos_notice_line(line: &str, first: bool) -> bool {
    if first {
        return line == TOS_SENTENCE || line.strip_prefix(TOS_SENTENCE).is_some_and(|rest| rest.trim_start() == TOS_APPEAL);
    }
    line == TOS_APPEAL || line == TOS_LINK || line.strip_prefix(TOS_LINK).is_some_and(|rest| rest.starts_with(['?', '#']) && !rest.contains(char::is_whitespace))
}

/// Whether `text` is Google's Terms of Service ban notice whole, as agy
/// streams it as a reply: its first non-empty line is the notice's first
/// sentence (the second after it or not), and every other non-empty line is
/// the second sentence or the appeal link, whitespace runs and ASCII case
/// aside. Prose that quotes, explains or goes on past it is no notice.
///
/// The hub's copy of the one whole-line reading the harness's banner gate
/// (`zeron_harness`'s `quota_banner::is_tos_banner`) and the engine's
/// history replay (`zeron_proto::is_antigravity_tos_banner`) share: the hub
/// does not depend on `zeron-proto`, so `tos_notice_reads_as_the_engines`
/// pins the same shapes. Stricter than [`tos_banned`] (the notice's words
/// anywhere, which an error is read by): it screens a system job's answer
/// (`crate::asker`), a model's own words, where only the notice whole is
/// Google's.
pub(crate) fn is_tos_notice(text: &str) -> bool {
    let mut first = true;
    for line in text.lines().map(|line| line.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase()).filter(|line| !line.is_empty()) {
        if !tos_notice_line(&line, first) {
            return false;
        }
        first = false;
    }
    !first
}

/// What a leased Antigravity grant ([`grant_of`]) runs on, as a node says it
/// of a turn ([`TurnGrant`]): its account and its access token's digest,
/// read from the token file the grant writes. None for a grant of another
/// harness, of an account not leased from a broker, or one with no token.
pub(crate) fn turn_grant_of(grant: &HarnessGrant) -> Option<TurnGrant> {
    if pill_proto::api::harness_id(&grant.harness) != "antigravity" || !grant.account.starts_with(ACCOUNT_PREFIX) || grant.revoked {
        return None;
    }
    let token = grant.files.iter().find_map(|file| match &file.write {
        GrantWrite::Whole { body } if file.path.ends_with(ANTIGRAVITY_TOKEN_FILE) => serde_json::from_str::<serde_json::Value>(body).ok(),
        _ => None,
    })?;
    let access = token.get("access_token").and_then(serde_json::Value::as_str).map(str::trim).filter(|token| !token.is_empty())?;
    Some(TurnGrant { account: grant.account.clone(), token_digest: TurnGrant::token_digest_of(access), auth_rejected: false })
}

impl Outcome {
    /// A turn Google refused with a passing `400 INVALID_ARGUMENT`
    /// ([`invalid_argument`]): told to the router, never a limit, a refused
    /// token or a ban of the hub's own.
    pub const INVALID_ARGUMENT: Outcome = Outcome { outcome: INVALID_ARGUMENT, retry_after_secs: None, banned: false };

    /// Whether it is [`Outcome::INVALID_ARGUMENT`].
    pub fn invalid_argument(&self) -> bool {
        self.outcome == INVALID_ARGUMENT
    }
}

/// Whether a failed turn's error is Google refusing its request with a
/// passing `400 INVALID_ARGUMENT` (B96 follow-up 9), in the error's first
/// line, the harness's own headline: Antigravity streaming Google's
/// `Request contains an invalid argument.` as its reply (`… ended the turn
/// on a provider error: …`, maybe behind `Agent execution error:`), or a
/// 400 naming `INVALID_ARGUMENT`. Only where the hub runs it again on a
/// fresh process as a passing fault of the provider
/// ([`crate::runner::ResumeKind::Provider`]): never one naming a cause no
/// account changes (a malformed request, a context too long, a model
/// refused), never an MCP server that failed to start
/// ([`crate::runner::mcp_init_failure`]), and never what [`outcome_of`]
/// reads as a limit, a refused token or a ban.
///
/// Never a file or image Google could not decode either
/// ([`crate::runner::ResumeKind::FileDecode`]: `The provided file is
/// malformed or corrupted and could not be decoded.` in the headline,
/// whatever 400 envelope wraps it), which the hub reads as no passing
/// fault of the provider's: the bad file is the session's, which a fresh
/// session gets past, never the account's.
///
/// Never the session's own history refused either
/// ([`crate::runner::poisoned_history`], anywhere in the error: a missing
/// `thought_signature`, a function-response part count), though Gemini
/// answers it in the same `400 … INVALID_ARGUMENT` envelope and the hub
/// runs it again too: as a refused history
/// ([`crate::runner::ResumeKind::PoisonedHistory`]) when the refusal is in
/// its headline, as a passing provider fault
/// ([`crate::runner::ResumeKind::Provider`]) when it sits below a passing
/// headline (`400 Bad Request: INVALID_ARGUMENT` over `Corrupted thought
/// signature.`). Either way its cause is the session's, which a fresh
/// session gets past, never the account's.
///
/// Wherever in the turn it came: on the first chunk or mid-turn, after
/// tool calls or thinking (as every hit of the 2026-12-18 burst did). One
/// thread's refusal alone is not the account's: pill-router sets an
/// account aside only once two distinct sessions report it.
pub fn invalid_argument(error: &str) -> bool {
    let lower = error.to_lowercase();
    let first = lower.lines().next().unwrap_or_default();
    if crate::runner::mcp_init_failure(first) {
        return false;
    }
    let said = first.contains("request contains an invalid argument")
        || (crate::runner::status_code(first, "400") && (first.contains("invalid_argument") || first.contains("invalid argument")));
    said && !crate::runner::poisoned_history(&lower) && crate::runner::transient_resume_kind(error) == Some(crate::runner::ResumeKind::Provider) && outcome_of(error).is_none()
}

/// The title line of Antigravity's account-verification banner.
const VERIFY_TITLE: &str = "verify your account to continue.";
/// How the verification banner's link line opens.
const VERIFY_BODY: &str = "verify your account:";
/// Where the verification banner's link points.
const VERIFY_URL: &str = "https://accounts.google.com/";

/// Whether `error` is Antigravity's account-verification banner, as the
/// harness's banner gate catches it (`zeron_harness`'s `quota_banner`):
/// its first non-empty trimmed line is `Verify your account to continue.`
/// and the next is `Verify your account:` with a Google sign-in link in it
/// (ASCII case-insensitive), whether the link still has its query or was
/// cut of it. Anchored: prose that quotes it is no banner.
pub(crate) fn validation_required(error: &str) -> bool {
    let mut lines = error.lines().map(str::trim).filter(|l| !l.is_empty());
    let (Some(title), Some(link)) = (lines.next(), lines.next()) else {
        return false;
    };
    title.eq_ignore_ascii_case(VERIFY_TITLE)
        && link.get(..VERIFY_BODY.len()).is_some_and(|head| head.eq_ignore_ascii_case(VERIFY_BODY))
        && link.to_ascii_lowercase().contains(VERIFY_URL)
}

/// `reason` with the query (`?…`) and fragment (`#…`) cut from every
/// `http://` and `https://` link in it, before it goes to the router: the
/// verification banner's link carries a one-time sign-in token (`plt=`).
/// The harness cuts it already; this holds for an error said any other way.
/// A link runs to the first whitespace, quote or angle bracket.
pub(crate) fn sanitize_feedback_reason(reason: &str) -> String {
    // ASCII lowercasing keeps every byte offset.
    let lower = reason.to_ascii_lowercase();
    let mut out = String::with_capacity(reason.len());
    let mut from = 0;
    // One pass: each `http` is looked at once.
    let mut at = 0;
    while let Some(found) = lower[at..].find("http") {
        let start = at + found;
        if !(lower[start..].starts_with("https://") || lower[start..].starts_with("http://")) {
            at = start + "http".len();
            continue;
        }
        out.push_str(&reason[from..start]);
        let end = reason[start..].find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`')).map_or(reason.len(), |at| start + at);
        let keep = reason[start..end].find(['?', '#']).map_or(end, |at| start + at);
        out.push_str(&reason[start..keep]);
        from = end;
        at = end;
    }
    out.push_str(&reason[from..]);
    out
}

/// The least reset a bare quota error must name to be reported as the
/// account's quota run out rather than a passing rate limit.
pub const QUOTA_RESET_LEAST: Duration = Duration::from_secs(5 * 60);

/// Whether a limit (`lower`, lowercase, resetting `after` where it says) is
/// the account's quota or usage allowance run out, rather than a passing rate
/// limit: Antigravity's `Usage Limit Reached` banner (`You have reached your
/// current quota`), a usage limit, or a quota (`quota`, `RESOURCE_EXHAUSTED`)
/// that resets [`QUOTA_RESET_LEAST`] or more from now and is no per-minute
/// limit. pill-router takes `quota_exhausted` as a hard lock of the account
/// for the model until the reset it is told (an hour where told none), where
/// `rate_limited` is a short one: Google answers a burst past a per-minute
/// quota with `429 RESOURCE_EXHAUSTED: Quota exceeded … per minute`, which
/// must never lock an account for an hour.
fn quota_exhausted(lower: &str, after: Option<Duration>) -> bool {
    if ["usage limit reached", "reached your current quota", "usage limit", "usage_limit"].iter().any(|said| lower.contains(said)) {
        return true;
    }
    let quota = ["quota", "resource_exhausted", "resource exhausted"].iter().any(|said| lower.contains(said));
    let per_minute = ["per minute", "per-minute", "perminute", "_per_minute", "rpm", "tpm", "requests per", "tokens per"].iter().any(|said| lower.contains(said));
    quota && !per_minute && after.is_some_and(|after| after >= QUOTA_RESET_LEAST)
}

/// Why a failed turn's report did not reach the broker: worth sending again
/// (it could not be reached, did not answer in time, or answered 408, 429
/// or 5xx), or not (any other answer, such as 400, 401, 403, 404 or 422:
/// sent again, it is refused the same way).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FeedbackError {
    Retryable(String),
    Permanent(String),
}

impl FeedbackError {
    /// Whether an answer of `status` is worth sending again.
    fn of_status(status: u16, why: String) -> FeedbackError {
        if status == 408 || status == 429 || (500..=599).contains(&status) {
            FeedbackError::Retryable(why)
        } else {
            FeedbackError::Permanent(why)
        }
    }
}

/// An answer the broker gave: its status, how long it said to wait, its body.
struct Answer {
    status: u16,
    retry_after: Option<Duration>,
    body: Bytes,
}

/// Why the broker gave no answer.
enum Unsent {
    /// It was not asked: the hub holds no key it may send it
    /// ([`Broker::key`]).
    NoKey(String),
    /// It could not be reached, or did not answer in time or readably; or a
    /// change of its key and address outlasted the time there was to ask it.
    Failed(String),
}

impl From<String> for Unsent {
    fn from(why: String) -> Unsent {
        Unsent::Failed(why)
    }
}

impl std::fmt::Display for Unsent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Unsent::NoKey(why) | Unsent::Failed(why)) = self;
        f.write_str(why)
    }
}

/// The broker, as the hub talks to it.
pub struct Broker {
    settings: BrokerSettings,
    /// Where its key is kept, where the environment names none.
    keys: Option<Arc<Keys>>,
    /// The name its key is kept under in `keys`: [`KEY_SECRET`] for the
    /// broker the environment names, `pill-router:key` for the workspace's
    /// pill-router. Read at each call ([`Broker::key`]), so a rotated key
    /// is used at once.
    key_secret: &'static str,
    client: tokio::sync::OnceCell<Result<Https, String>>,
    lease_within: Duration,
    /// How long a lease asked only to confirm the node's may take.
    confirm_within: Duration,
    feedback_within: Duration,
    /// The version of the per-interval usage reports of a lease it takes
    /// (`outcome: "usage"`), as pill-router's `/v1/capabilities` says
    /// (`grant_feedback_usage`): 0 for none. For the broker the environment
    /// names, as its own look says ([`Broker::look_at_feedback_usage`]), or
    /// the workspace's pill-router's where it is the same router. Changed
    /// in place as each look says it, so a broker is never made again (nor
    /// its leases taken back) for it.
    feedback_usage: AtomicU32,
    /// It answered 400 to an `invalid_argument` report (a router from
    /// before it took them): said once, not at every report.
    invalid_argument_unknown: std::sync::atomic::AtomicBool,
}

impl Broker {
    pub fn new(settings: BrokerSettings, keys: Option<Arc<Keys>>) -> Broker {
        Broker { settings, keys, key_secret: KEY_SECRET, client: tokio::sync::OnceCell::new(), lease_within: LEASE_WITHIN, confirm_within: CONFIRM_WITHIN, feedback_within: FEEDBACK_WITHIN, feedback_usage: AtomicU32::new(0), invalid_argument_unknown: std::sync::atomic::AtomicBool::new(false) }
    }

    /// The version of the per-interval usage reports of a lease it takes:
    /// 0 for none.
    pub fn feedback_usage_version(&self) -> u32 {
        self.feedback_usage.load(Ordering::Acquire)
    }

    /// Whether it takes per-interval usage reports of a lease: version
    /// [`USAGE_REPORTS_SINCE`] or later.
    pub fn takes_usage(&self) -> bool {
        self.feedback_usage_version() >= USAGE_REPORTS_SINCE
    }

    /// Takes up the version of usage reports it takes.
    pub fn set_feedback_usage_version(&self, version: u32) {
        self.feedback_usage.store(version, Ordering::Release);
    }

    /// Looks at its `/v1/capabilities` ([`crate::pill_router::probe`]),
    /// with the key it leases with, and takes up the version of usage
    /// reports it says it takes (`grant_feedback_usage`). A look that
    /// failed (unreachable, refused, not a pill-router) changes nothing:
    /// the last one known stays, as the record keeps pill-router's. The
    /// version it takes now.
    pub async fn look_at_feedback_usage(&self) -> u32 {
        let Ok(key) = self.key().await else { return self.feedback_usage_version() };
        let probed = crate::pill_router::probe(self.url(), key.as_ref().map(|key| key.as_str())).await;
        if probed.status.ok {
            self.set_feedback_usage_version(probed.status.grant_feedback_usage);
        }
        self.feedback_usage_version()
    }

    /// The broker of the workspace's pill-router at `url` (checked), its key
    /// read from `keys` under `pill-router:key` at each call where there is
    /// one (`keys` is none where the hub holds no key for it). It is this
    /// `url`'s broker to its end: a key given for another address since is
    /// never sent to it ([`Broker::key`]).
    pub fn pill_router(url: String, keys: Option<Arc<Keys>>) -> Broker {
        let mut broker = Broker::new(BrokerSettings { url, key: None }, keys);
        broker.key_secret = crate::way_in::PILL_ROUTER_KEY_SECRET;
        broker
    }

    /// Where its key is set, in words for a refusal.
    fn key_at(&self) -> String {
        if self.key_secret == KEY_SECRET {
            format!("set its key in PILL_HUB_ANTIGRAVITY_GRANT_BROKER_KEY or the hub secret `{KEY_SECRET}`")
        } else {
            "paste its key in Settings → Harnesses → pill-router".to_owned()
        }
    }

    /// How long a report of a failed turn may take.
    pub fn feedback_within(&self) -> Duration {
        self.feedback_within
    }

    /// A lease within `lease` (a confirmation within as long, or
    /// [`CONFIRM_WITHIN`] where that is shorter), a report within `feedback`.
    #[cfg(test)]
    pub fn with_timeouts(mut self, lease: Duration, feedback: Duration) -> Broker {
        self.lease_within = lease;
        self.confirm_within = self.confirm_within.min(lease);
        self.feedback_within = feedback;
        self
    }

    /// A confirmation of the node's lease within `confirm`.
    #[cfg(test)]
    pub fn with_confirm_within(mut self, confirm: Duration) -> Broker {
        self.confirm_within = confirm;
        self
    }

    /// How long a lease asking `request` may take.
    fn within(&self, request: &LeaseRequest) -> Duration {
        if request.confirm_only {
            self.confirm_within
        } else {
            self.lease_within
        }
    }

    pub fn url(&self) -> &str {
        &self.settings.url
    }

    /// The key to send it: none where it takes none. The workspace's
    /// pill-router's is read once no change of it is under way, and only
    /// where it was given for this broker's address. A change taken since
    /// this broker was made (the runner is about to make it anew), or a key
    /// not held for its address, is an error: it is then asked nothing,
    /// rather than sent another address's key or taken to need none.
    async fn key(&self) -> Result<Option<Zeroizing<String>>, Unsent> {
        let kept = |value: &str| Some(value.trim()).filter(|k| !k.is_empty()).map(|k| Zeroizing::new(k.to_owned()));
        if let Some(key) = self.settings.key.as_deref().and_then(kept) {
            return Ok(Some(key));
        }
        let Some(keys) = &self.keys else { return Ok(None) };
        if self.key_secret != crate::way_in::PILL_ROUTER_KEY_SECRET {
            return Ok(keys.secret(self.key_secret).and_then(|(value, _)| kept(&value)));
        }
        let _unchanging = keys.pill_router_change.read().await;
        match keys.pill_router_key(&self.settings.url).and_then(|(value, _)| kept(&value)) {
            Some(key) => Ok(Some(key)),
            None => Err(Unsent::NoKey(format!("the hub holds no key given for pill-router at {}: if pill-router was not just changed, {}", self.settings.url, self.key_at()))),
        }
    }

    async fn client(&self) -> Result<&Https, String> {
        self.client.get_or_init(|| async { crate::decisions::https(&[]) }).await.as_ref().map_err(Clone::clone)
    }

    /// Posts `body` to `path`, within `within`, a wait for its key to be
    /// settled ([`Broker::key`]) counted.
    async fn post(&self, path: &str, body: &Value, within: Duration) -> Result<Answer, Unsent> {
        let url = format!("{}{path}", self.settings.url);
        let client = self.client().await?;
        let until = tokio::time::Instant::now() + within;
        // Out of time before it was asked: said so, never as its silence.
        let key = tokio::time::timeout_at(until, self.key())
            .await
            .map_err(|_| format!("a change of pill-router at {} was still under way after {} s: it was not asked", self.settings.url, within.as_secs()))??;
        tokio::time::timeout_at(until, async {
            let mut request = hyper::Request::post(&url).header("content-type", "application/json").header("accept", "application/json");
            if let Some(key) = key {
                request = request.header("authorization", format!("Bearer {}", key.as_str()));
            }
            let request = request.body(Full::new(Bytes::from(body.to_string()))).map_err(|_| format!("{url} cannot be asked"))?;
            let response = client.request(request).await.map_err(|err| match pill_gateway::tls::handshake_failure(&err) {
                // A certificate refused is said as it is: hyper's own words
                // for it are only `client error (Connect)`.
                Some(why) => format!("pill-router at {}: {}", self.settings.url, crate::pill_router::tls_refused(&why)),
                None => format!("pill-router at {} cannot be reached: {err}", self.settings.url),
            })?;
            let status = response.status().as_u16();
            let retry_after = response.headers().get(hyper::header::RETRY_AFTER).and_then(|v| v.to_str().ok()).and_then(retry_after_header);
            let body = Limited::new(response.into_body(), MOST).collect().await.map_err(|err| format!("pill-router at {} answered unreadably: {err}", self.settings.url))?.to_bytes();
            Ok(Answer { status, retry_after, body })
        })
        .await
        .map_err(|_| format!("pill-router at {} did not answer within {} s", self.settings.url, within.as_secs()))?
    }

    /// A lease, as `request` asks for it.
    pub async fn lease(&self, request: &LeaseRequest) -> Result<Lease, LeaseError> {
        let answer = self.post("/v1/grants/antigravity", &request.body(), self.within(request)).await.map_err(|err| match err {
            // The router was not asked: never taken for one that failed.
            Unsent::NoKey(why) => LeaseError::retryable(why),
            Unsent::Failed(why) => LeaseError::unreachable(why),
        })?;
        let Answer { status, retry_after, body } = answer;
        let kind = error_type(&body);
        let model = request.model.as_deref().unwrap_or("its default model");
        match status {
            200..=299 => serde_json::from_slice::<Lease>(&body).map_err(|_| LeaseError::permanent("pill-router answered a lease with JSON Antigravity cannot use")),
            401 => Err(LeaseError::permanent(format!("pill-router refused the hub (401): {}", self.key_at()))),
            403 => Err(match kind.as_str() {
                "model_not_allowed" => LeaseError::model_refused(format!("pill-router leases no Antigravity account for {model} (403 model_not_allowed){}", said(&body))),
                "permission_error" | "subscription_refusal" => LeaseError::permanent(format!("pill-router's Antigravity subscriptions refuse this (403 {kind}){}", said(&body))),
                _ if google_refused(&body) => LeaseError::permanent(format!("pill-router's Antigravity accounts were turned away by Google (403){}", said(&body))),
                _ => LeaseError::permanent(format!("pill-router refused the hub (403{}): {}", if kind.is_empty() { String::new() } else { format!(" {kind}") }, self.key_at())),
            }),
            429 => {
                let retry_after = retry_after.or_else(|| crate::runner::retry_after(&String::from_utf8_lossy(&body)));
                let key_limited = key_rate_limited(&body);
                let message = if key_limited {
                    format!("pill-router held the hub's key to its rate limit (429){}", said(&body))
                } else {
                    format!("pill-router has no Antigravity account with room now (429 rate limit){}", said(&body))
                };
                Err(LeaseError::Retryable { retry_after, message, no_eligible: false, broker_transient: key_limited })
            }
            503 => Err(LeaseError::Retryable { retry_after, message: format!("pill-router has no Antigravity account it can lease (503){}", said(&body)), no_eligible: true, broker_transient: false }),
            500..=599 => Err(LeaseError::Retryable { retry_after, message: format!("pill-router failed a lease ({status}){}", said(&body)), no_eligible: false, broker_transient: true }),
            _ => Err(LeaseError::permanent(format!("pill-router answered {status} to a lease{}", said(&body)))),
        }
    }

    /// Tells the broker how a turn on `account_id` went (`outcome`), with
    /// the access token it was leased: the broker checks the lease is the
    /// hub's by it, and renews a token refused. Within its bounded time; what
    /// goes wrong is logged (never the token) and said: worth sending again
    /// or not ([`FeedbackError`]). The caller decides whether to.
    ///
    /// An `invalid_argument` report ([`INVALID_ARGUMENT`]) goes only with a
    /// model and a session (the router passes over one without either).
    /// One the router answers 400 is taken as done, never sent again: where
    /// the answer names the outcome (a router from before it took them),
    /// said once; else (a report it found malformed) said each time.
    #[allow(clippy::too_many_arguments)]
    pub async fn feedback(&self, account_id: &str, access_token: &str, model: Option<&str>, session: Option<&str>, outcome: &str, retry_after_secs: Option<u64>, reason: &str) -> Result<(), FeedbackError> {
        self.feedback_with(account_id, access_token, model, session, outcome, retry_after_secs, reason, &QuotaInfo::default()).await
    }

    /// [`Broker::feedback`], with what a limit's error says of the quota
    /// (`quota`, [`QuotaInfo::of_error`]) beside it, each where said
    /// ([`feedback_body`]): only to a router that takes usage reports
    /// ([`Broker::takes_usage`]). To any other, the report is byte for byte
    /// as it was before them.
    #[allow(clippy::too_many_arguments)]
    pub async fn feedback_with(&self, account_id: &str, access_token: &str, model: Option<&str>, session: Option<&str>, outcome: &str, retry_after_secs: Option<u64>, reason: &str, quota: &QuotaInfo) -> Result<(), FeedbackError> {
        // The router matches a report to the lease it handed by its token: a
        // report with none can only be refused, or blamed on whatever it
        // holds for the account now. Never sent.
        if access_token.trim().is_empty() {
            let why = format!("a failed Antigravity turn on `{account_id}` has no token to report it by: not sent");
            eprintln!("pill-hub: {why}");
            return Err(FeedbackError::Permanent(why));
        }
        let invalid_argument = outcome == INVALID_ARGUMENT;
        let named = |said: Option<&str>| said.is_some_and(|said| !said.trim().is_empty());
        if invalid_argument && !(named(model) && named(session)) {
            return Err(FeedbackError::Permanent(format!("a refused request on `{account_id}` names no model or session: the router passes over it, so it is not sent")));
        }
        let unsaid = QuotaInfo::default();
        let quota = if self.takes_usage() { quota } else { &unsaid };
        let body = feedback_body(account_id, access_token, model, session, outcome, retry_after_secs, reason, quota);
        match self.post("/v1/grants/antigravity/feedback", &body, self.feedback_within).await {
            Ok(Answer { status: 200..=299, .. }) => Ok(()),
            // A router from before `invalid_argument` refuses it as an
            // outcome it does not know; one that knows it refuses a report
            // it finds malformed. Neither is worth sending again, nor a
            // failure of the turn's: only what is said differs.
            Ok(Answer { status: 400, body, .. }) if invalid_argument => {
                if outcome_unknown(&body) {
                    if !self.invalid_argument_unknown.swap(true, std::sync::atomic::Ordering::Relaxed) {
                        eprintln!("pill-hub: pill-router at {} does not take `invalid_argument` reports yet (400); refused requests are not reported to it", self.settings.url);
                    }
                } else {
                    let why = format!("pill-router refused (400) an `invalid_argument` report on `{account_id}` as malformed{}; not sent again", said(&body)).replace(access_token, "<token>");
                    eprintln!("pill-hub: {why}");
                }
                Ok(())
            }
            // The token is no longer the one the router leased that account
            // under (renewed, or leased to another session since): it says
            // nothing of the lease the router holds now, and sent again it is
            // refused the same way. Never sent again.
            Ok(Answer { status: 403, body, .. }) => {
                let why = format!("pill-router refused (403) the report of a failed Antigravity turn on `{account_id}`: the token it ran on is not that account's lease now{}; not sent again", said(&body)).replace(access_token, "<token>");
                eprintln!("pill-hub: {why}");
                Err(FeedbackError::Permanent(why))
            }
            Ok(Answer { status, body, .. }) => {
                let why = format!("pill-router answered {status} to the report of a failed Antigravity turn on `{account_id}`{}", said(&body)).replace(access_token, "<token>");
                eprintln!("pill-hub: {why}");
                Err(FeedbackError::of_status(status, why))
            }
            Err(why) => {
                let why = why.to_string().replace(access_token, "<token>");
                eprintln!("pill-hub: a failed Antigravity turn on `{account_id}` was not reported: {why}");
                Err(FeedbackError::Retryable(why))
            }
        }
    }

    /// Tells the broker what a lease used over one interval (`report`):
    /// `outcome: "usage"`, which records it and says nothing of the
    /// account's health (never `ok`, which would). Only while it takes them
    /// ([`Broker::takes_usage`]): an older router refuses an outcome it
    /// does not know. The token it was leased is sent where the hub still
    /// has it, never another broker's; with none, the report is still
    /// sent, by its account. Within its bounded time; what goes wrong is
    /// logged (never the token) and said: worth sending again or not
    /// ([`FeedbackError`]). Sent again, its `report_id` makes it the same
    /// report to the router, kept once.
    pub async fn usage(&self, report: &UsageReport) -> Result<(), FeedbackError> {
        if !self.takes_usage() {
            return Err(FeedbackError::Permanent("pill-router takes no usage reports".into()));
        }
        let body = usage_body(report);
        let token = report.access_token.as_deref().map(str::trim).filter(|t| !t.is_empty());
        let hide = |why: String| redact(&why, token);
        let account_id = &report.account_id;
        match self.post("/v1/grants/antigravity/feedback", &body, self.feedback_within).await {
            Ok(Answer { status: 200..=299, .. }) => Ok(()),
            Ok(Answer { status, body, .. }) => {
                let why = hide(format!("pill-router answered {status} to the usage of a lease of `{account_id}`{}", said(&body)));
                eprintln!("pill-hub: {why}");
                Err(FeedbackError::of_status(status, why))
            }
            Err(why) => {
                let why = hide(why.to_string());
                eprintln!("pill-hub: the usage of a lease of `{account_id}` was not reported: {why}");
                Err(FeedbackError::Retryable(why))
            }
        }
    }
}

/// The first version of `grant_feedback_usage` that takes usage reports,
/// and the quota's fields beside a failed turn's report.
pub const USAGE_REPORTS_SINCE: u32 = 1;

/// The most of a quota error's message the router is told.
pub const QUOTA_MESSAGE_MOST: usize = 300;
/// The most characters of a quota's reset (`quotaResetDelay`,
/// `quotaResetTimeStamp`) the router is told: longer is cut.
pub const QUOTA_VALUE_MOST: usize = 128;
/// The most characters of a usage report's `node`.
pub const NODE_MOST: usize = 128;

/// What a limit's error says of the quota, as Google's `ErrorInfo` says it
/// (`quotaResetDelay`, `quotaResetTimeStamp`, `message`): told the router
/// beside a `rate_limited` or `quota_exhausted` report, each where said.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QuotaInfo {
    /// `quotaResetDelay`, as said (`3600s`, `51m9s`).
    pub reset_delay: Option<String>,
    /// `quotaResetTimeStamp`, as said (an RFC 3339 time).
    pub reset_timestamp: Option<String>,
    /// The error's own `message`: at most [`QUOTA_MESSAGE_MOST`]
    /// characters, never a token nor a link's query.
    pub message: Option<String>,
}

impl QuotaInfo {
    /// What `error` says of the quota: `"quotaResetDelay": "…"` (JSON, as
    /// Google's `ErrorInfo` metadata has it), `quotaResetDelay: …` or
    /// `quotaResetDelay=…`, the same of `quotaResetTimeStamp` (as said,
    /// never made up from prose: the wait read from it goes as
    /// `retry_after_secs`), and the error's message: its JSON
    /// `"message": "…"` (a bare `message` in prose is no field), else
    /// Antigravity's checkpoint `Error 429, Message: …, Status: …`; all of
    /// them within the error's first [`MESSAGE_WITHIN`] bytes (a tool's
    /// output further on is not the provider's); else its `Usage Limit
    /// Reached` banner's line. `token` (the lease's) and anything like an access
    /// token are cut from all of them.
    pub fn of_error(error: &str, token: Option<&str>) -> QuotaInfo {
        let value = |key: &str| field(head(error, MESSAGE_WITHIN), key, false).map(|v| redact(&v, token)).filter(|v| !v.is_empty() && !v.chars().any(|c| c.is_control() || c == '<')).map(|v| v.chars().take(QUOTA_VALUE_MOST).collect::<String>());
        let message = field(head(error, MESSAGE_WITHIN), "message", true)
            .or_else(|| checkpoint_message(head(error, MESSAGE_WITHIN)))
            .or_else(|| banner_message(error))
            .map(|m| sanitize_feedback_reason(&redact(&m, token)).chars().filter(|c| !c.is_control() || *c == '\n').take(QUOTA_MESSAGE_MOST).collect::<String>())
            .map(|m| m.trim().to_owned())
            .filter(|m| !m.is_empty());
        QuotaInfo { reset_delay: value("quotaResetDelay"), reset_timestamp: value("quotaResetTimeStamp"), message }
    }

    pub fn is_empty(&self) -> bool {
        self.reset_delay.is_none() && self.reset_timestamp.is_none() && self.message.is_none()
    }
}

/// How far into an error its provider's message is looked for.
pub const MESSAGE_WITHIN: usize = 2 * 1024;

/// The first `most` bytes of `text`, cut back to a character's edge.
fn head(text: &str, most: usize) -> &str {
    let mut end = most.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Antigravity's checkpoint error's message: what follows `Message: ` in
/// `Error 429, Message: Individual quota reached for gemini-4-neon-high.
/// Resets in 2h29m5s., Status: RESOURCE_EXHAUSTED, …`, to `, Status:`, a
/// quote or the end of its line.
fn checkpoint_message(text: &str) -> Option<String> {
    let at = text.find("Message: ")?;
    let before = text[..at].trim_end();
    if !(before.is_empty() || before.ends_with(',') || before.ends_with(':')) {
        return None;
    }
    let rest = &text[at + "Message: ".len()..];
    let end = [rest.find(", Status:"), rest.find(['"', '\n', '\r'])].into_iter().flatten().min().unwrap_or(rest.len());
    let message = rest[..end].trim();
    (!message.is_empty()).then(|| message.to_owned())
}

/// The line of Antigravity's usage-limit banner that says it: the first
/// non-empty line is `Usage Limit Reached` and the next starts `You have
/// reached your current quota` (case aside; anchored as the harness's
/// banner gate is).
fn banner_message(text: &str) -> Option<String> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let (title, said) = (lines.next()?, lines.next()?);
    let opens = "you have reached your current quota";
    (title.eq_ignore_ascii_case("usage limit reached") && said.get(..opens.len()).is_some_and(|h| h.eq_ignore_ascii_case(opens))).then(|| said.to_owned())
}

/// The value of `key` in `text`, the first place it is said: `"key": "…"`
/// (a JSON string, unescaped), or, unless `json_only`, `key: …` or
/// `key=…` (quoted or running to a space, `,`, `;`, `&`, `}` or `]`). The
/// key must stand alone: `xquotaResetDelay` is not it.
fn field(text: &str, key: &str, json_only: bool) -> Option<String> {
    let mut from = 0;
    while let Some(found) = text[from..].find(key) {
        let start = from + found;
        from = start + key.len();
        let before = text[..start].chars().next_back();
        if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        let quoted_key = before == Some('"');
        if json_only && !quoted_key {
            continue;
        }
        let mut rest = &text[from..];
        // JSON said inside a string of another's has its quotes escaped.
        let escaped_json = quoted_key && text[..start - 1].ends_with('\\');
        if quoted_key {
            let close = if escaped_json { "\\\"" } else { "\"" };
            let Some(after) = rest.strip_prefix(close) else { continue };
            rest = after;
        } else if rest.chars().next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        let rest = rest.trim_start();
        let Some(rest) = rest.strip_prefix(':').or_else(|| if json_only { None } else { rest.strip_prefix('=') }) else { continue };
        let rest = rest.trim_start();
        if let Some(inner) = rest.strip_prefix("\\\"") {
            // An escaped JSON string: to its escaped closing quote.
            // Its escapes are read twice: once for the string it is in,
            // once for its own.
            let Some(end) = inner.find("\\\"") else { continue };
            let raw = &inner[..end];
            let once = serde_json::from_str::<String>(&format!("\"{raw}\"")).unwrap_or_else(|_| raw.to_owned());
            let twice = serde_json::from_str::<String>(&format!("\"{once}\"")).unwrap_or(once);
            return Some(twice.trim().to_owned());
        }
        if rest.starts_with('"') {
            // A JSON string: to its closing quote, escapes read.
            let mut escaped = false;
            let end = rest.char_indices().skip(1).find(|&(_, c)| {
                let close = c == '"' && !escaped;
                escaped = c == '\\' && !escaped;
                close
            });
            let Some((end, _)) = end else { continue };
            match serde_json::from_str::<String>(&rest[..=end]) {
                Ok(value) => return Some(value.trim().to_owned()),
                Err(_) => continue,
            }
        }
        if json_only {
            continue;
        }
        let end = rest.find(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '&' | '}' | ']' | '"' | '\'')).unwrap_or(rest.len());
        let value = rest[..end].trim();
        if !value.is_empty() {
            return Some(value.to_owned());
        }
    }
    None
}

/// `text` with `token` (where given) and anything like a Google access
/// token (`ya29.` and what follows it) said as `<token>`.
pub(crate) fn redact(text: &str, token: Option<&str>) -> String {
    let text = match token.map(str::trim).filter(|t| !t.is_empty()) {
        Some(token) => text.replace(token, "<token>"),
        None => text.to_owned(),
    };
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(at) = rest.find("ya29.") {
        out.push_str(&rest[..at]);
        out.push_str("<token>");
        let tail = &rest[at + "ya29.".len()..];
        let end = tail.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '~' | '+' | '/' | '='))).unwrap_or(tail.len());
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// A failed turn's report, as it is posted: the account, the token it was
/// leased, the model and session, the outcome and its reason (at most 500
/// characters, never the token nor a link's query), `retry_after_secs`
/// where said, and what the error said of the quota (`quotaResetDelay`,
/// `quotaResetTimeStamp`, each at most 128 characters, and `message`, at
/// most 300: top-level, each where said). With none of those said, byte
/// for byte the report as it was before them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn feedback_body(account_id: &str, access_token: &str, model: Option<&str>, session: Option<&str>, outcome: &str, retry_after_secs: Option<u64>, reason: &str, quota: &QuotaInfo) -> Value {
    let reason: String = sanitize_feedback_reason(&reason.replace(access_token, "<token>")).chars().take(500).collect();
    let mut body = json!({ "account_id": account_id, "access_token": access_token, "model": model, "session": session, "outcome": outcome, "reason": reason });
    if let Some(secs) = retry_after_secs {
        body["retry_after_secs"] = json!(secs);
    }
    if let Some(delay) = &quota.reset_delay {
        body["quotaResetDelay"] = json!(delay);
    }
    if let Some(at) = &quota.reset_timestamp {
        body["quotaResetTimeStamp"] = json!(at);
    }
    if let Some(message) = &quota.message {
        body["message"] = json!(message);
    }
    body
}

/// What a lease used over one interval, in tokens and requests, as the
/// router is told it (`usage`), one for one with the hub's own counts:
/// `input` the prompt not read from the cache, `cache_read` the prompt
/// read from it, `cache_write` every cache write (short and long),
/// `output` everything generated, reasoning included; `reasoning` the part
/// of `output` that was reasoning, said only where any was (never added on
/// top).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct LeaseUsage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub reasoning: u64,
    pub requests: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

impl LeaseUsage {
    /// Nothing used: no request and no token. Never reported.
    pub fn is_idle(&self) -> bool {
        self.requests == 0 && self.input == 0 && self.output == 0 && self.cache_read == 0 && self.cache_write == 0
    }

    /// Each count at most `i64::MAX`, as the router keeps them.
    pub fn capped(self) -> LeaseUsage {
        let cap = |n: u64| n.min(i64::MAX as u64);
        LeaseUsage { input: cap(self.input), output: cap(self.output), cache_read: cap(self.cache_read), cache_write: cap(self.cache_write), reasoning: cap(self.reasoning), requests: cap(self.requests) }
    }
}

/// One interval's usage of a lease, as it is reported
/// ([`Broker::usage`]).
#[derive(Clone, PartialEq, Eq)]
pub struct UsageReport {
    /// The router's id of the account, never `pill-router:`-prefixed.
    pub account_id: String,
    /// The token the requests were served with, where the hub still has
    /// it; `Debug` never shows it.
    pub access_token: Option<String>,
    pub model: Option<String>,
    /// `node:<id>`.
    pub session: String,
    pub node: String,
    pub usage: LeaseUsage,
    /// When its first and last requests ended, Unix ms.
    pub interval_start: i64,
    pub interval_end: i64,
    /// The same for the same interval however often it is sent (at most
    /// 64 characters): the router keeps a report once by it.
    pub report_id: String,
}

impl std::fmt::Debug for UsageReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UsageReport")
            .field("account_id", &self.account_id)
            .field("access_token", &self.access_token.as_ref().map(|_| "<set>"))
            .field("model", &self.model)
            .field("session", &self.session)
            .field("node", &self.node)
            .field("usage", &self.usage)
            .field("interval_start", &self.interval_start)
            .field("interval_end", &self.interval_end)
            .field("report_id", &self.report_id)
            .finish()
    }
}

/// A usage report, as it is posted: `outcome: "usage"`, each count at most
/// `i64::MAX`, `node` at most 128 characters, `access_token` and `model`
/// (the router's, of the lease) only where known, `report_id` where it is one (1 to 64 printable ASCII
/// characters), and no `reason`.
pub(crate) fn usage_body(report: &UsageReport) -> Value {
    let mut body = json!({
        "account_id": report.account_id,
        "session": report.session,
        "outcome": "usage",
        "usage": report.usage.capped(),
        "interval_start": report.interval_start,
        "interval_end": report.interval_end,
        "node": report.node.chars().take(NODE_MOST).collect::<String>(),
    });
    if let Some(token) = report.access_token.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        body["access_token"] = json!(token);
    }
    if let Some(model) = report.model.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
        body["model"] = json!(model);
    }
    let report_id = report.report_id.trim();
    if (1..=REPORT_ID_MOST).contains(&report_id.len()) && report_id.bytes().all(|b| b.is_ascii_graphic() || b == b' ') {
        body["report_id"] = json!(report_id);
    }
    body
}

/// The most characters of a usage report's `report_id`.
pub const REPORT_ID_MOST: usize = 64;

/// A `Retry-After` header's wait: seconds, or a date: RFC 2822 first (any
/// zone, with or without a weekday), then any of RFC 7231's three HTTP-date
/// forms or an ISO-8601 time ([`crate::runner::time_said`]).
fn retry_after_header(value: &str) -> Option<Duration> {
    retry_after_header_at(value, chrono::Utc::now().timestamp_millis())
}

/// [`retry_after_header`] as of `now`: a time already past waits nothing,
/// and no wait is longer than [`crate::runner::MAX_PARSED_RETRY_AFTER`].
fn retry_after_header_at(value: &str, now: Millis) -> Option<Duration> {
    let value = value.trim();
    if let Ok(secs) = value.parse::<u64>() {
        return Some(Duration::from_secs(secs).min(crate::runner::MAX_PARSED_RETRY_AFTER));
    }
    let at = match chrono::DateTime::parse_from_rfc2822(value) {
        Ok(at) => at.timestamp_millis(),
        Err(_) => crate::runner::time_said(value)?,
    };
    Some(crate::runner::wait_until(at, now))
}

/// Whether a 400 to an `invalid_argument` report is a router's from before
/// it took them: an `invalid_request_error` (or a plain text) naming the
/// `outcome` as one it does not know, never one listing `invalid_argument`
/// among those it does.
fn outcome_unknown(answer: &[u8]) -> bool {
    let text = String::from_utf8_lossy(answer).to_lowercase();
    let typed = error_type(answer);
    (typed.is_empty() || typed == "invalid_request_error") && text.contains("outcome") && !text.contains(INVALID_ARGUMENT)
}

/// An error answer's `error.type` (or `error.code`), lowercase.
fn error_type(answer: &[u8]) -> String {
    let Ok(value) = serde_json::from_slice::<Value>(answer) else { return String::new() };
    let error = &value["error"];
    let found = [error["type"].as_str(), error["code"].as_str(), error["status"].as_str(), value["type"].as_str()]
        .into_iter()
        .flatten()
        .find(|s| !s.trim().is_empty())
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    found
}

/// What pill-router says when the hub's key is over its own rate limit
/// (per minute): the one 429 that says nothing of its accounts.
const KEY_RATE_LIMIT: &str = "api key rate limit";

/// Whether a 429 answer is pill-router holding the hub's key to its rate
/// limit (`error.type` `rate_limit_error` or none, `error.message` `API key
/// rate limit`), not its accounts all limited, the key's budget spent, or
/// anything else: those, and any 429 said otherwise, are refusals of the
/// accounts.
fn key_rate_limited(answer: &[u8]) -> bool {
    let Ok(value) = serde_json::from_slice::<Value>(answer) else { return false };
    let error = &value["error"];
    let kind = error["type"].as_str().map(str::trim).unwrap_or_default();
    let message = error["message"].as_str().map(str::trim).unwrap_or_default();
    (kind.is_empty() || kind.eq_ignore_ascii_case("rate_limit_error")) && message.eq_ignore_ascii_case(KEY_RATE_LIMIT)
}

/// Whether a 403 answer is Google's refusal of the accounts
/// (`PERMISSION_DENIED`, `TOS_VIOLATION`, its ban notice), not the
/// router's of the hub.
fn google_refused(answer: &[u8]) -> bool {
    let text = String::from_utf8_lossy(answer).to_ascii_uppercase();
    text.contains("PERMISSION_DENIED") || text.contains("TOS_VIOLATION") || tos_banned(&text.to_ascii_lowercase())
}

/// What an error answer says, short, for a message: its `error.message`,
/// `error.type`, `error`, or the start of its text.
fn said(answer: &[u8]) -> String {
    let text = match serde_json::from_slice::<Value>(answer) {
        Ok(value) => {
            let error = &value["error"];
            [error["message"].as_str(), error["type"].as_str(), error.as_str(), value["message"].as_str()].into_iter().flatten().find(|s| !s.trim().is_empty()).map(str::to_owned)
        }
        Err(_) => Some(String::from_utf8_lossy(answer).into_owned()),
    };
    match text.map(|t| t.trim().chars().filter(|c| !c.is_control()).take(200).collect::<String>()).filter(|t| !t.is_empty()) {
        Some(text) => format!(": {text}"),
        None => String::new(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const NOW: Millis = 1_800_000_000_000;

    pub(crate) fn lease(account: &str, token: &str, expires_at_ms: Millis) -> Lease {
        Lease {
            account_id: account.into(),
            account_label: Some(account.into()),
            plan_tier: Some("ultra".into()),
            access_token: token.into(),
            token_type: Some("Bearer".into()),
            expires_at: None,
            expires_at_ms: Some(expires_at_ms),
            token_uri: Some("https://oauth2.googleapis.com/token".into()),
            scopes: None,
            project_id: None,
        }
    }

    fn whole(grant: &HarnessGrant, path: &str) -> Value {
        match &grant.files.iter().find(|f| f.path == path).unwrap().write {
            GrantWrite::Whole { body } => serde_json::from_str::<Value>(body).unwrap(),
            _ => panic!("the whole file"),
        }
    }

    #[test]
    fn broker_addresses_are_checked() {
        for good in ["http://127.0.0.1:8317", "http://127.0.0.1:8317/", "http://localhost:8317", "http://[::1]:8317", "http://10.0.0.5:8317", "http://192.168.1.2", "http://100.101.2.3:8317", "http://router.tail", "http://box.tail1234.ts.net:8317", "https://router.example.com/base/"] {
            let url = broker_url(good).unwrap_or_else(|why| panic!("{good}: {why}"));
            assert!(!url.ends_with('/'), "{url}");
        }
        assert_eq!(broker_url(" http://127.0.0.1:8317/ ").unwrap(), "http://127.0.0.1:8317");
        for bad in ["", "   ", "127.0.0.1:8317", "ftp://127.0.0.1", "http://example.com:8317", "http://8.8.8.8", "http://100.128.0.1", "http://user:pw@127.0.0.1:8317", "http://127.0.0.1:8317/?k=v", "http://127.0.0.1#x", "not a url"] {
            assert!(broker_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_key_never_shows_in_debug() {
        let settings = BrokerSettings { url: "http://127.0.0.1:8317".into(), key: Some("sk-broker-secret".into()) };
        let shown = format!("{settings:?}");
        assert!(!shown.contains("sk-broker-secret") && shown.contains("<set>"), "{shown}");
        let shown = format!("{:?}", lease("ag-1", "ya29.secret", NOW + 3_600_000));
        assert!(!shown.contains("ya29.secret"), "{shown}");
    }

    /// A broker whose certificate the hub does not trust is said as a TLS
    /// failure, never hyper's bare `client error (Connect)`.
    #[tokio::test]
    async fn an_untrusted_certificate_is_said_as_a_tls_failure() {
        let url = crate::pill_router::tests::untrusted_tls().await;
        let broker = Broker::new(BrokerSettings { url: url.clone(), key: Some("sk-broker-secret".into()) }, None);
        let request = LeaseRequest { model: Some("gemini-4-neon-high".into()), session: node_session("nod_1"), exclude_accounts: Vec::new(), source: LeaseSource::PillRouter { generation: 1 }, shared_exclusions: Vec::new(), confirm_only: false };
        let Err(LeaseError::Retryable { message, .. }) = broker.lease(&request).await else { panic!("a TLS failure is retryable") };
        assert!(message.contains(&url) && message.contains("not trusted (UnknownIssuer)") && message.contains("and restart the hub"), "{message}");
        let said = message.strip_prefix(&format!("pill-router at {url}: ")).expect("said after the address");
        assert!(said.len() <= 240 && crate::pill_router::tests::plain_enough(said), "{said}");
        assert!(!message.contains("client error (Connect)") && !message.contains("sk-broker-secret"), "{message}");
    }

    #[test]
    fn a_lease_asks_for_thirty_minutes_and_names_the_accounts_to_leave_out() {
        let request = LeaseRequest { model: Some("gemini-4-neon-high".into()), session: node_session("nod_1"), exclude_accounts: vec!["ag-1".into()], source: LeaseSource::PillRouter { generation: 3 }, shared_exclusions: Vec::new(), confirm_only: false };
        assert_eq!(request.body(), json!({ "model": "gemini-4-neon-high", "session": "node:nod_1", "min_validity_secs": 1800, "exclude_accounts": ["ag-1"] }));
    }

    #[test]
    fn a_lease_is_granted_as_antigravitys_own_files_with_no_way_to_renew() {
        let mut leased = lease("ag-ar770", "ya29.leased", NOW + 3_600_000);
        leased.project_id = Some("proj-1".into());
        leased.scopes = Some(vec!["https://www.googleapis.com/auth/cloud-platform".into()]);
        let grant = grant_of(&leased, 7, NOW).unwrap();
        assert_eq!((grant.harness.as_str(), grant.account.as_str(), grant.version, grant.expires_at, grant.revoked), ("antigravity", "pill-router:ag-ar770", 7, Some(NOW + 3_600_000), false));
        let token = whole(&grant, "{home}/.gemini/antigravity-acp/acp_token.json");
        assert_eq!(token["token"], "ya29.leased");
        assert_eq!(token["access_token"], "ya29.leased");
        // Present and empty: `from_authorized_user_info` needs the keys.
        for key in ["refresh_token", "client_id", "client_secret"] {
            assert_eq!(token[key], "", "{key}");
        }
        let expiry = token["expiry"].as_str().unwrap();
        assert!(chrono::NaiveDateTime::parse_from_str(expiry.trim_end_matches('Z'), "%Y-%m-%dT%H:%M:%S").is_ok(), "{expiry}");
        assert_eq!(chrono::DateTime::parse_from_rfc3339(expiry).unwrap().timestamp_millis(), NOW + 3_600_000);
        assert_eq!(token["project_id"], "proj-1");
        assert_eq!(token["scopes"], json!(["https://www.googleapis.com/auth/cloud-platform"]));
        assert!(grant.files.iter().find(|f| f.path == "{home}/.gemini/antigravity-acp/settings.json").unwrap().write == GrantWrite::Key { key: "auth".into(), value: json!({ "type": "oauth-personal" }) }, "its `auth` key alone");
        // No project or scopes known: none named.
        let grant = grant_of(&lease("ag-1", "ya29.x", NOW + 3_600_000), 1, NOW).unwrap();
        let token = whole(&grant, "{home}/.gemini/antigravity-acp/acp_token.json");
        assert!(token.get("project_id").is_none() && token.get("scopes").is_none(), "{token}");
    }

    #[test]
    fn a_lease_that_cannot_be_used_is_refused() {
        let permanent = |l: &Lease| matches!(grant_of(l, 1, NOW), Err(LeaseError::Permanent { .. }));
        assert!(grant_of(&lease("ag-1", "", NOW + 3_600_000), 1, NOW).unwrap_err().message().contains("empty"));
        assert!(permanent(&lease("ag-1", "", NOW + 3_600_000)));
        assert!(permanent(&lease("", "ya29.x", NOW + 3_600_000)));
        // Under 29 minutes left: asked for again, not handed to a node.
        for left in [-1, 60_000, LEAST_LEFT_MS - 1] {
            let err = grant_of(&lease("ag-1", "ya29.x", NOW + left), 1, NOW).unwrap_err();
            assert!(matches!(err, LeaseError::Retryable { .. }) && err.message().contains("29 minutes"), "{left}: {err:?}");
        }
        assert!(grant_of(&lease("ag-1", "ya29.x", NOW + LEAST_LEFT_MS), 1, NOW).is_ok());
        let mut none = lease("ag-1", "ya29.x", NOW);
        none.expires_at_ms = None;
        assert!(grant_of(&none, 1, NOW).unwrap_err().message().contains("no expiry"));
        // The RFC 3339 time alone is read.
        none.expires_at = Some(rfc3339(NOW + 3_600_000));
        assert_eq!(grant_of(&none, 1, NOW).unwrap().expires_at, Some(NOW + 3_600_000));
        let mut mac = lease("ag-1", "ya29.x", NOW + 3_600_000);
        mac.token_type = Some("MAC".into());
        assert!(permanent(&mac));
    }

    #[test]
    fn failed_turns_are_read_as_limits_refusals_or_bans() {
        let limited = |secs| Some(Outcome { outcome: "rate_limited", retry_after_secs: secs, banned: false });
        let exhausted = |secs| Some(Outcome { outcome: "quota_exhausted", retry_after_secs: secs, banned: false });
        let refused = Some(Outcome { outcome: "unauthorized", retry_after_secs: None, banned: false });
        let banned = Some(Outcome { outcome: "rate_limited", retry_after_secs: Some(86_400), banned: true });
        // A quota that resets in five minutes or more: run out.
        assert_eq!(outcome_of("Error 429: RESOURCE_EXHAUSTED, retry after 300s"), exhausted(Some(300)));
        assert_eq!(outcome_of("You have exhausted your quota; it resets in 3 hours"), exhausted(Some(3 * 3_600)));
        // A bare quota, a short one, or a per-minute one: a passing limit.
        assert_eq!(outcome_of("You have exhausted your quota"), limited(None));
        assert_eq!(outcome_of("Error 429: RESOURCE_EXHAUSTED, retry after 299s"), limited(Some(299)));
        assert_eq!(outcome_of("429 RESOURCE_EXHAUSTED: Quota exceeded for quota metric 'Generate requests' per minute. Retry after 3600s"), limited(Some(3_600)));
        assert_eq!(outcome_of("429 RESOURCE_EXHAUSTED: Quota exceeded for aiplatform.googleapis.com/generate_content_requests_per_minute"), limited(None));
        assert_eq!(outcome_of("429 Too Many Requests"), limited(None));
        assert_eq!(outcome_of("rate limit exceeded, retry in 20s"), limited(Some(20)));
        // Antigravity's banner, its reset of several parts read whole.
        assert_eq!(
            outcome_of("Usage Limit Reached\n\nYou have reached your current quota for this period. Your limit will reset in 51 minutes, 9 seconds."),
            exhausted(Some(51 * 60 + 9))
        );
        // Google's `reset after <duration>`, compact: its wait is told.
        assert_eq!(
            outcome_of("429 RESOURCE_EXHAUSTED: You have exhausted your capacity on this model. Your quota will reset after 2h32m0s."),
            exhausted(Some(2 * 3_600 + 32 * 60))
        );
        assert_eq!(outcome_of("429 RESOURCE_EXHAUSTED: Your quota will reset after 2m10s."), limited(Some(130)));
        assert_eq!(outcome_of("You have hit your usage limit"), exhausted(None));
        assert_eq!(outcome_of("usage_limit_reached"), exhausted(None));
        assert_eq!(outcome_of("resource exhausted"), limited(None));
        assert_eq!(outcome_of("HTTP 401 Unauthorized"), refused);
        assert_eq!(outcome_of("Request had invalid authentication credentials."), refused);
        assert_eq!(outcome_of("invalid_token: token expired"), refused);
        // Google turning the account away: set aside for a day, never just renewed.
        assert_eq!(outcome_of("403 PERMISSION_DENIED: The caller does not have permission"), banned);
        assert_eq!(outcome_of("cloudcode-pa answered 403: TOS_VIOLATION"), banned);
        assert_eq!(outcome_of("HTTP 403 Forbidden"), banned);
        assert_eq!(outcome_of("cat: /etc/shadow: Permission denied (os error 13)"), None);
        assert_eq!(outcome_of("the model said something wrong"), None);
        assert_eq!(outcome_of("context too long"), None);
        // A tool's 401, 403 or refusal words after the headline are not the
        // account's; a provider's structured words still are.
        assert_eq!(outcome_of("the build failed\nHTTP 401 unauthorized from the registry"), None);
        assert_eq!(outcome_of("the build failed\nHTTP 403 Forbidden: permission_denied on the bucket"), None);
        assert_eq!(outcome_of("You have hit your usage limit\nHTTP 403 Forbidden from a tool"), exhausted(None));
        assert_eq!(outcome_of("429 Too Many Requests\ncurl: 401 Unauthorized"), limited(None));
        assert_eq!(outcome_of("the turn ended\n{\"error\":\"invalid_grant\"}"), refused);
        assert_eq!(outcome_of("the turn ended\nstatus: TOS_VIOLATION"), banned);
    }

    /// Google's ban notice as agy streams it as the reply (2026-12-16,
    /// `ag-ar078`).
    pub(crate) const TOS_NOTICE_LIVE: &str = "This service has been disabled in this account for violation of Terms of Service. Please submit an appeal to continue using this product.\n\nSubmit Appeal: https://antigravity.google.com/appeal";

    /// The ban notice, made the turn's error by the harness's banner gate,
    /// is Google turning the account away: set aside for a day, as a 403
    /// `TOS_VIOLATION` is, never just renewed.
    #[test]
    fn googles_ban_notice_is_a_ban() {
        let banned = Some(Outcome { outcome: "rate_limited", retry_after_secs: Some(BANNED_FOR_SECS), banned: true });
        for said in [
            TOS_NOTICE_LIVE,
            "This service has been disabled in this account for violation of Terms of Service. Please submit an appeal to continue using this product.",
            "THIS SERVICE HAS BEEN DISABLED IN THIS ACCOUNT FOR VIOLATION OF TERMS OF SERVICE.",
            "Antigravity ended the turn on a provider error: This service has been disabled in this account for violation of Terms of Service.",
        ] {
            assert_eq!(outcome_of(said), banned, "{said}");
        }
        // Read ahead of any limit words after it.
        assert_eq!(outcome_of(&format!("{TOS_NOTICE_LIVE}\n429 Too Many Requests")), banned);
        // Its appeal link has no query to cut: the reason the router is told keeps it.
        assert_eq!(sanitize_feedback_reason(TOS_NOTICE_LIVE), TOS_NOTICE_LIVE);
        assert_eq!(outcome_of("This service has been disabled for maintenance"), None);
        assert_eq!(outcome_of("see https://antigravity.google.com/appeal"), None);
        assert!(google_refused(TOS_NOTICE_LIVE.as_bytes()));
    }

    /// M7: the hub's whole-line reading of the ban notice
    /// ([`is_tos_notice`]) takes exactly the shapes `zeron_proto`'s
    /// `is_antigravity_tos_banner` (and the harness's `quota_banner::is_tos_banner`)
    /// take, its `only_googles_whole_tos_ban_notice_is_one` cases word for word:
    /// the hub does not depend on `zeron-proto`, so this pins the two alike.
    #[test]
    fn tos_notice_reads_as_the_engines() {
        for notice in [
            TOS_NOTICE_LIVE,
            "This service has been disabled in this account for violation of Terms of Service.",
            "This service has been disabled in this account for violation of Terms of Service. Please submit an appeal to continue using this product.",
            "This service has been disabled in this account for violation of Terms of Service.\nPlease submit an appeal to continue using this product.\nSubmit Appeal: https://antigravity.google.com/appeal",
            "  THIS SERVICE HAS BEEN DISABLED   in this account for violation of terms of service.  \r\n\r\n submit appeal:   https://antigravity.google.com/appeal?hl=en&src=agy \n",
            "This service has been disabled in this account for violation of Terms of Service.\n\nSubmit Appeal: https://antigravity.google.com/appeal#form",
        ] {
            assert!(is_tos_notice(notice), "{notice:?}");
        }
        let goes_on = format!("{TOS_NOTICE_LIVE}\nI'll keep going on the other account.");
        let quoted = format!("The last turn ended on:\n{TOS_NOTICE_LIVE}");
        for prose in [
            "",
            "   \n\n",
            "Submit Appeal: https://antigravity.google.com/appeal",
            "Please submit an appeal to continue using this product.",
            "Google said: This service has been disabled in this account for violation of Terms of Service.",
            "> This service has been disabled in this account for violation of Terms of Service.",
            "`This service has been disabled in this account for violation of Terms of Service.`",
            "This service has been disabled in this account for violation of Terms of Service. I will switch accounts.",
            goes_on.as_str(),
            quoted.as_str(),
            "This service has been disabled in this account for violation of Terms of Service.\n\nSubmit Appeal: https://antigravity.google.com/appeal now",
            "This service has been disabled in this account for violation of Terms of Service.\n\nSubmit Appeal: https://antigravity.google.com/appeals",
            "This service has been disabled in this account for violation of Terms of Service\n",
            "Why would a service be disabled in this account for violation of Terms of Service?",
        ] {
            assert!(!is_tos_notice(prose), "{prose:?}");
        }
    }

    /// M7: a leased grant names what it runs on as a node says it of a turn
    /// (its account, its token's digest); a grant of another harness, of an
    /// account of no broker's, taken back, or with no token names nothing.
    #[test]
    fn a_leased_grant_names_its_account_and_token_digest() {
        let grant = grant_of(&lease("ag-ar078", "ya29.banned", NOW + 3_600_000), 3, NOW).unwrap();
        assert_eq!(turn_grant_of(&grant), Some(TurnGrant { account: "pill-router:ag-ar078".into(), token_digest: TurnGrant::token_digest_of("ya29.banned"), auth_rejected: false }));
        let other = HarnessGrant { harness: "claude-code".into(), ..grant.clone() };
        assert_eq!(turn_grant_of(&other), None);
        let own = HarnessGrant { account: "Work".into(), ..grant.clone() };
        assert_eq!(turn_grant_of(&own), None);
        let revoked = HarnessGrant { revoked: true, ..grant.clone() };
        assert_eq!(turn_grant_of(&revoked), None);
        let no_token = HarnessGrant { files: vec![crate::grants::antigravity_settings()], ..grant };
        assert_eq!(turn_grant_of(&no_token), None);
    }

    /// Review 1, P2-3: an MCP server that failed to start says nothing of
    /// the leased account, whatever it says of a limit, a quota, a sign-in
    /// or a ban; the account's own refusals still read as before.
    #[test]
    fn an_mcp_server_failing_to_start_says_nothing_of_the_account() {
        const FIX_IT: &str = ". Fix the MCP server, or remove it from your configuration and start a new session, to continue.";
        for cause in [
            "Post \"http://127.0.0.1:7001/mcp/docs\": 429 Too Many Requests",
            "the server hit its rate limit",
            "quota exceeded for the server",
            "RESOURCE_EXHAUSTED",
            "Post \"http://127.0.0.1:7001/mcp/docs\": 401 Unauthorized",
            "Post \"http://127.0.0.1:7001/mcp/docs\": 403 Forbidden",
            "403 PERMISSION_DENIED",
            // redpill.26, on Pill's own server too.
            "context canceled",
        ] {
            let said = format!("Antigravity ended the turn on a provider error: The MCP server 'docs' failed to initialize: {cause}{FIX_IT}");
            let core = format!("Antigravity ended the turn on a provider error: The MCP server 'pill' failed to initialize: {cause}{FIX_IT}");
            assert_eq!(outcome_of(&core), None, "{core}");
            assert_eq!(outcome_of(&said), None, "{said}");
            let raw = format!("Agent execution error: MCP load failed for docs: {cause}");
            assert_eq!(outcome_of(&raw), None, "{raw}");
        }
        // Only its headline says so: an account's refusal with an MCP
        // server's words after it is still the account's.
        let refused = Some(Outcome { outcome: "unauthorized", retry_after_secs: None, banned: false });
        assert_eq!(outcome_of("HTTP 401 Unauthorized\nThe MCP server 'docs' failed to initialize: EOF"), refused);
        let limited = Some(Outcome { outcome: "rate_limited", retry_after_secs: None, banned: false });
        assert_eq!(outcome_of("Error 429: RESOURCE_EXHAUSTED"), limited);
    }

    /// The account a turn ran on does not offer its model, at any effort:
    /// read from the harness's own headline alone. The router is told
    /// nothing of it, whatever its shape.
    #[test]
    fn a_model_the_account_does_not_offer_is_read_from_the_headline() {
        let said = |requested: &str, listed: &str| format!("harness protocol error: agent does not advertise requested model {requested}; available models: {listed}");
        for missing in [
            said("gemini-4-neon-high", "gemini-helium, gemini-4-hydrogen"),
            said("gemini-4-neon", "gemini-helium, gemini-4-hydrogen"),
            said("gemini-4-neon-high", "gemini-helium-high, gemini-4-hydrogen-medium"),
            said("gemini-4-neon-high(high)", "gemini-helium(high)"),
            said("Gemini-4-Neon-High", " , gemini-helium,"),
            // A longer name is another model, not an effort of this one.
            said("gemini-4-neon-high", "gemini-4-neon-lite"),
            said("gemini-4-neon-high", "gemini-helium").to_uppercase(),
            // Lower lines are not the harness's own.
            format!("{}\nThe MCP server 'docs' failed to initialize: EOF\navailable models: gemini-4-neon-high", said("gemini-4-neon-high", "gemini-helium")),
        ] {
            assert!(model_not_advertised(&missing), "{missing}");
            assert_eq!(outcome_of(&missing), None, "{missing}");
            assert!(!invalid_argument(&missing), "{missing}");
        }
        for other in [
            // The model is there, by its base name or at another effort.
            said("gemini-4-neon-high", "gemini-4-neon, gemini-helium"),
            said("gemini-4-neon-xhigh", "gemini-4-neon-high, gemini-4-neon-low"),
            said("gemini-4-neon", "gemini-helium, gemini-4-neon-high"),
            said("gemini-4-neon-high", "GEMINI-4-NEON(low)"),
            said("gemini-4-neon-high", "gemini-helium, gemini-4-neon-high"),
            // No model listed, or none asked for.
            said("gemini-4-neon-high", ""),
            said("gemini-4-neon-high", " , ,"),
            said("", "gemini-helium"),
            "harness protocol error: agent does not advertise requested model gemini-4-neon-high".into(),
            "harness protocol error: agent does not advertise requested model gemini-4-neon-high: the session advertised no models".into(),
            "harness protocol error: agent does not advertise requested model gemini-4-neon-high: the session advertised no models; stderr: failed to construct executor".into(),
            // Quoted below the headline.
            format!("the tool failed\n{}", said("gemini-4-neon-high", "gemini-helium")),
            format!("\n{}", said("gemini-4-neon-high", "gemini-helium")),
            // An MCP server's failure to start.
            format!("The MCP server 'docs' failed to initialize: {}", said("gemini-4-neon-high", "gemini-helium")),
            String::new(),
        ] {
            assert!(!model_not_advertised(&other), "{other}");
            assert_eq!(outcome_of(&other), None, "{other}");
        }
    }

    /// Antigravity's account-verification banner, cut of its link's query
    /// by the harness or whole, is `validation_required`: set aside like a
    /// ban, ahead of any refusal or limit words its link may hold.
    #[test]
    fn the_verification_banner_is_validation_required() {
        let required = Some(Outcome { outcome: "validation_required", retry_after_secs: None, banned: true });
        let raw = "Verify your account to continue.\n\nVerify your account: https://accounts.google.com/v3/signin/continue?plt=AKeyQ&continue=https://developers.google.com/gemini-code-assist/auth/auth_success_gemini&sarp=1&scc=1&flowName=GlifWebSignIn&authuser";
        for said in [
            "Verify your account to continue.\n\nVerify your account: https://accounts.google.com/v3/signin/continue",
            raw,
            "  VERIFY YOUR ACCOUNT TO CONTINUE.\r\n\r\n  verify your account: HTTPS://ACCOUNTS.GOOGLE.COM/v3/signin/continue",
            // Words of a limit or a refusal in its link are its link's.
            "Verify your account to continue.\n\nVerify your account: https://accounts.google.com/x?reason=429%20quota%20unauthorized",
        ] {
            assert!(validation_required(said), "{said}");
            assert_eq!(outcome_of(said), required, "{said}");
        }
        for not in [
            "Verify your account to continue.",
            "Verify your account to continue.\n\nVerify your account: https://example.com/signin?plt=x",
            "Verify your account to continue.\nSee https://accounts.google.com/ for help.",
            "Note: Verify your account to continue.\nVerify your account: https://accounts.google.com/x",
            "Verify your account: https://accounts.google.com/x",
            "Verify your account to continue.\nthe build failed\nVerify your account: https://accounts.google.com/x",
            "",
        ] {
            assert!(!validation_required(not), "{not}");
            assert_eq!(outcome_of(not), None, "{not}");
        }
        // An MCP server that failed to start, quoting it, says nothing of the account.
        assert_eq!(outcome_of(&format!("Antigravity ended the turn on a provider error: The MCP server 'docs' failed to initialize: {raw}")), None);
    }

    #[test]
    fn feedback_reasons_never_carry_a_links_query() {
        for (raw, cut) in [
            (
                "Verify your account to continue.\n\nVerify your account: https://accounts.google.com/v3/signin/continue?plt=AKeyQ&continue=https://developers.google.com/x&authuser",
                "Verify your account to continue.\n\nVerify your account: https://accounts.google.com/v3/signin/continue",
            ),
            ("see http://a.example/p#frag and HTTPS://B.example/q?x=1.", "see http://a.example/p and HTTPS://B.example/q"),
            ("\"https://a.example/?t=1\" then <https://b.example/c#d>", "\"https://a.example/\" then <https://b.example/c>"),
            ("429 Too Many Requests, retry after 20s", "429 Too Many Requests, retry after 20s"),
            ("no link? none # here", "no link? none # here"),
        ] {
            assert_eq!(sanitize_feedback_reason(raw), cut, "{raw}");
        }
    }

    #[test]
    fn retry_after_headers_are_read() {
        assert_eq!(retry_after_header("120"), Some(Duration::from_secs(120)));
        assert_eq!(retry_after_header(" 7 "), Some(Duration::from_secs(7)));
        assert_eq!(retry_after_header("Wed, 21 Oct 2015 07:28:00 GMT"), Some(Duration::ZERO));
        assert_eq!(retry_after_header("soon"), None);
    }

    /// RFC 7231's three HTTP-date forms and ISO-8601 times, whatever their
    /// case, count from the clock given; one past waits nothing, and no
    /// wait is absurdly long.
    #[test]
    fn retry_after_headers_read_every_date_form_from_the_clock_given() {
        // 2026-10-21T07:28:00Z, less 90 s.
        let at = chrono::DateTime::parse_from_rfc3339("2026-10-21T07:28:00Z").unwrap().timestamp_millis();
        let now = at - 90_000;
        let ninety = Some(Duration::from_secs(90));
        for value in [
            "Wed, 21 Oct 2026 07:28:00 GMT",
            "wed, 21 oct 2026 07:28:00 gmt",
            "Wednesday, 21-Oct-26 07:28:00 GMT",
            "Wed Oct 21 07:28:00 2026",
            "2026-10-21T07:28:00Z",
            "2026-10-21t07:28:00z",
            "2026-10-21T11:28:00+04:00",
            "2026-10-21T07:28:00.000Z",
        ] {
            assert_eq!(retry_after_header_at(value, now), ninety, "{value}");
        }
        assert_eq!(retry_after_header_at("Wed Oct  7 07:28:00 2026", chrono::DateTime::parse_from_rfc3339("2026-10-07T07:27:00Z").unwrap().timestamp_millis()), Some(Duration::from_secs(60)));
        assert_eq!(retry_after_header_at("2026-10-21T07:28:00Z", at + 1), Some(Duration::ZERO), "past: nothing to wait");
        assert_eq!(retry_after_header_at("99999999999", now), Some(crate::runner::MAX_PARSED_RETRY_AFTER), "capped");
        assert_eq!(retry_after_header_at("Wed, 41 Oct 2026 07:28:00 GMT", now), None);
        // RFC 2822 as before: a numeric zone is read as that zone, and a
        // date with no weekday is read too.
        assert_eq!(retry_after_header_at("Wed, 21 Oct 2026 02:28:00 -0500", now), ninety);
        assert_eq!(retry_after_header_at("Wed, 21 Oct 2026 09:28:00 +0200", now), ninety);
        assert_eq!(retry_after_header_at("21 Oct 2026 07:28:00 GMT", now), ninety);
        assert_eq!(retry_after_header_at("21 Oct 2026 07:28:00 +0000", now), ninety);
    }

    /// A report the broker refused is not worth sending again; one it never
    /// took (unreachable, silent, 408, 429, 5xx) is. Neither logs the token.
    #[tokio::test]
    async fn a_report_says_whether_it_is_worth_sending_again() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        async fn answering(status: u16) -> String {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            tokio::spawn(async move {
                while let Ok((mut stream, _)) = listener.accept().await {
                    let mut chunk = [0u8; 8192];
                    let _ = stream.read(&mut chunk).await;
                    let body = r#"{"error":{"message":"no"}}"#;
                    let reply = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                    let _ = stream.write_all(reply.as_bytes()).await;
                    let _ = stream.shutdown().await;
                }
            });
            url
        }
        let feedback = |url: String| async move {
            Broker::new(BrokerSettings { url, key: None }, None).with_timeouts(Duration::from_millis(500), Duration::from_millis(500)).feedback("ag-1", "ya29.secret", None, Some("node:n"), "rate_limited", Some(5), "429 for ya29.secret").await
        };
        assert_eq!(feedback(answering(200).await).await, Ok(()));
        for status in [408, 429, 500, 502, 503] {
            assert!(matches!(feedback(answering(status).await).await, Err(FeedbackError::Retryable(why)) if why.contains(&status.to_string()) && !why.contains("ya29.secret")), "{status}");
        }
        for status in [400, 401, 403, 404, 422] {
            assert!(matches!(feedback(answering(status).await).await, Err(FeedbackError::Permanent(why)) if !why.contains("ya29.secret")), "{status}");
        }
        let gone = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", gone.local_addr().unwrap());
        drop(gone);
        assert!(matches!(feedback(url).await, Err(FeedbackError::Retryable(_))));
    }

    /// A stand-in router answering every request `status` with `body`.
    async fn answering_with(status: u16, body: Value) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut chunk = [0u8; 8192];
                let _ = stream.read(&mut chunk).await;
                let body = body.to_string();
                let reply = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                let _ = stream.write_all(reply.as_bytes()).await;
                let _ = stream.shutdown().await;
            }
        });
        url
    }

    fn a_request(confirm_only: bool) -> LeaseRequest {
        LeaseRequest { model: Some("gemini-4-neon-high".into()), session: node_session("nod_1"), exclude_accounts: Vec::new(), source: LeaseSource::Env, shared_exclusions: Vec::new(), confirm_only }
    }

    /// Only the router failing to answer for its accounts is
    /// `broker_transient`: unreachable, silent, 5xx but 503, or the hub's
    /// key at its rate limit. A 503, a pool at its limits, a budget spent
    /// and any other 429 are refusals of the accounts.
    #[tokio::test]
    async fn only_a_router_that_cannot_answer_for_its_accounts_is_transient() {
        let ask = |url: String| async move { Broker::new(BrokerSettings { url, key: None }, None).with_timeouts(Duration::from_millis(500), Duration::from_millis(500)).lease(&a_request(true)).await };
        let transient = [
            (429, json!({ "error": { "type": "rate_limit_error", "message": "API key rate limit" } })),
            (429, json!({ "error": { "message": " API KEY RATE LIMIT " } })),
            (500, json!({ "error": { "message": "boom" } })),
            (502, json!({})),
            (504, json!({})),
        ];
        for (status, body) in transient {
            let said = ask(answering_with(status, body.clone()).await).await;
            assert!(matches!(&said, Err(LeaseError::Retryable { broker_transient: true, no_eligible: false, .. })), "{status} {body}: {said:?}");
        }
        let refused = [
            (503, json!({ "error": { "type": "no_eligible_account", "message": "no enabled Antigravity account is configured for this request" } }), true),
            (429, json!({ "error": { "type": "rate_limit_error", "message": "every eligible Antigravity account is rate limited or out of quota" } }), false),
            (429, json!({ "error": { "type": "budget_exceeded", "message": "API key monthly USD cap reached" } }), false),
            (429, json!({ "error": { "type": "budget_exceeded", "message": "API key rate limit" } }), false),
            (429, json!({ "error": { "type": "rate_limit_error", "message": "API key rate limit exceeded for the pool" } }), false),
            (429, json!({ "error": "API key rate limit" }), false),
            (429, json!({}), false),
        ];
        for (status, body, no_eligible) in refused {
            let said = ask(answering_with(status, body.clone()).await).await;
            assert!(matches!(&said, Err(LeaseError::Retryable { broker_transient: false, no_eligible: n, .. }) if *n == no_eligible), "{status} {body}: {said:?}");
        }
        assert!(matches!(ask(answering_with(401, json!({})).await).await, Err(LeaseError::Permanent { .. })));
        let gone = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", gone.local_addr().unwrap());
        drop(gone);
        assert!(ask(url).await.as_ref().is_err_and(LeaseError::broker_transient), "unreachable");
        // A token too short, and a lease of a router changed since, are no
        // failure of the router's to reach it.
        assert!(!crate::grants::stale_lease().broker_transient());
        let short = lease("ag-1", "ya29.x", NOW + LEAST_LEFT_MS - 1).check(NOW);
        assert!(matches!(short, Err(LeaseError::Retryable { broker_transient: false, .. })), "{short:?}");
    }

    /// A lease asked only to confirm the node's waits [`CONFIRM_WITHIN`]
    /// on a router that hangs, a lease anew its whole [`LEASE_WITHIN`]; both
    /// are transient. `confirm_only` is never sent.
    #[tokio::test]
    async fn a_confirmation_waits_less_than_a_lease_on_a_hung_router() {
        assert!(CONFIRM_WITHIN < LEASE_WITHIN);
        assert_eq!(a_request(true).body(), a_request(false).body(), "never sent");
        let broker = Broker::new(BrokerSettings { url: "http://127.0.0.1:1".into(), key: None }, None);
        assert_eq!((broker.within(&a_request(true)), broker.within(&a_request(false))), (CONFIRM_WITHIN, LEASE_WITHIN));
        assert_eq!(broker.with_timeouts(Duration::from_secs(1), Duration::from_secs(1)).within(&a_request(true)), Duration::from_secs(1), "never longer than a lease");
        let hung = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", hung.local_addr().unwrap());
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((stream, _)) = hung.accept().await {
                held.push(stream);
            }
        });
        let broker = Broker::new(BrokerSettings { url, key: None }, None).with_timeouts(Duration::from_millis(1_500), Duration::from_millis(500)).with_confirm_within(Duration::from_millis(100));
        let started = std::time::Instant::now();
        let confirmed = broker.lease(&a_request(true)).await;
        let confirm_took = started.elapsed();
        assert!(confirmed.as_ref().is_err_and(LeaseError::broker_transient), "{confirmed:?}");
        assert!(confirm_took < Duration::from_millis(1_000), "{confirm_took:?}");
        let started = std::time::Instant::now();
        let leased = broker.lease(&a_request(false)).await;
        let lease_took = started.elapsed();
        assert!(leased.as_ref().is_err_and(LeaseError::broker_transient), "{leased:?}");
        assert!(lease_took >= Duration::from_millis(1_400), "{lease_took:?}");
    }

    /// B96 follow-up 9: Google's passing `400 INVALID_ARGUMENT`, in the
    /// harness's headline, is read as such; one naming a cause no account
    /// changes, an MCP server failing to start, words below the headline,
    /// and a limit, refusal or ban are not. None of them is any other
    /// outcome: [`outcome_of`] still says nothing of it.
    #[test]
    fn a_passing_invalid_argument_is_read_apart_from_limits_and_refusals() {
        for error in [
            "Antigravity ended the turn on a provider error: Request contains an invalid argument.",
            "Antigravity ended the turn on a provider error: Agent execution error: rpc error: code = InvalidArgument desc = Request contains an invalid argument.",
            "Error 400, Message: Request contains an invalid argument., Status: INVALID_ARGUMENT",
            "400 Bad Request: INVALID_ARGUMENT",
        ] {
            assert!(invalid_argument(error), "{error}");
            assert_eq!(outcome_of(error), None, "{error}");
        }
        for error in [
            // A cause no account changes.
            "Antigravity ended the turn on a provider error: Agent execution error: Request contains an invalid argument: the input context is too long",
            "Antigravity ended the turn on a provider error: Agent execution error: Invalid JSON payload received. Unknown name \"mode\": Request contains an invalid argument.",
            "400 INVALID_ARGUMENT: model not found",
            // An MCP server's, whatever it says.
            "The MCP server 'docs' failed to initialize: 400 INVALID_ARGUMENT: Request contains an invalid argument. EOF",
            // Below another headline: a tool's.
            "the build failed\ncurl said: Request contains an invalid argument.",
            // Not a 400 refusal at all.
            "400 Bad Request",
            "429 Too Many Requests: RESOURCE_EXHAUSTED",
            "403 PERMISSION_DENIED: TOS_VIOLATION",
            "",
        ] {
            assert!(!invalid_argument(error), "{error}");
        }
        // Grant feedback follow-up (m1): the session's own history refused
        // in the same envelope is the session's, never the account's,
        // though the hub runs it again: as a refused history in its
        // headline, as a passing provider fault below one (m-a).
        use crate::runner::ResumeKind::{PoisonedHistory, Provider};
        for (error, kind) in [
            ("Error 400, Message: Please ensure that function call turn comes immediately after a user turn or after a function response turn. Function call is missing a thought_signature., Status: INVALID_ARGUMENT", PoisonedHistory),
            ("400 INVALID_ARGUMENT: Please ensure that the number of function response parts is equal to the number of function call parts of the function call turn.", PoisonedHistory),
            ("Antigravity ended the turn on a provider error: Agent execution error: 400 INVALID_ARGUMENT: Function call is missing a `thought_signature` in functionCall parts.", PoisonedHistory),
            ("400 Bad Request: INVALID_ARGUMENT\n{\"error\": {\"message\": \"Corrupted thought signature.\"}}", Provider),
        ] {
            assert!(crate::runner::transient_resume(error), "still run again: {error}");
            assert_eq!(crate::runner::transient_resume_kind(error), Some(kind), "{error}");
            assert!(!invalid_argument(error), "{error}");
        }
        // B96 follow-up 9 (hub): a file or image the provider could not
        // decode is the session's, which a fresh session gets past, never
        // the account's, whatever 400 envelope wraps it; nor run again as
        // a passing fault of the provider.
        for error in [
            "400 INVALID_ARGUMENT: The provided file is malformed or corrupted and could not be decoded.",
            "Antigravity ended the turn on a provider error: The provided file is malformed or corrupted and could not be decoded.",
            "Antigravity ended the turn on a provider error: Agent execution error: 400 INVALID_ARGUMENT: Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "Error 400, Message: The provided file is malformed or corrupted and could not be decoded., Status: INVALID_ARGUMENT",
        ] {
            assert!(!crate::runner::transient_resume(error), "{error}");
            assert!(!invalid_argument(error), "{error}");
            assert_eq!(outcome_of(error), None, "{error}");
        }
        assert_eq!(Outcome::INVALID_ARGUMENT, Outcome { outcome: "invalid_argument", retry_after_secs: None, banned: false });
        assert!(Outcome::INVALID_ARGUMENT.invalid_argument());
    }

    /// An `invalid_argument` report goes with a model and a session only; a
    /// router from before it took them answers it 400, which is taken as
    /// done, never as a failure to send again. Any other report answered
    /// 400 is still refused as before.
    #[tokio::test]
    async fn an_invalid_argument_report_needs_a_model_and_session_and_an_older_router_is_passed_over() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let took = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
        let answering = |status: u16| {
            let took = took.clone();
            async move {
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let url = format!("http://{}", listener.local_addr().unwrap());
                tokio::spawn(async move {
                    while let Ok((mut stream, _)) = listener.accept().await {
                        let mut read = Vec::new();
                        let mut chunk = [0u8; 8192];
                        // The whole request: its head, then the body it says.
                        while let Ok(n) = stream.read(&mut chunk).await {
                            if n == 0 {
                                break;
                            }
                            read.extend_from_slice(&chunk[..n]);
                            let Some(at) = read.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                            let head = String::from_utf8_lossy(&read[..at]).to_ascii_lowercase();
                            let length: usize = head.lines().find_map(|l| l.strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0))).unwrap_or(0);
                            if read.len() >= at + 4 + length {
                                took.lock().unwrap().push(serde_json::from_slice(&read[at + 4..at + 4 + length]).unwrap_or(Value::Null));
                                break;
                            }
                        }
                        let body = r#"{"error":{"message":"`outcome` must be one of `rate_limited`, `quota_exhausted`, `unauthorized`, `validation_required`, `ok`"}}"#;
                        let reply = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                        let _ = stream.write_all(reply.as_bytes()).await;
                        let _ = stream.shutdown().await;
                    }
                });
                url
            }
        };
        let broker = |url: String| Broker::new(BrokerSettings { url, key: None }, None).with_timeouts(Duration::from_millis(500), Duration::from_millis(500));
        const REFUSED: &str = "Antigravity ended the turn on a provider error: Request contains an invalid argument.";

        // Taken: sent with its model and session, and no wait.
        let ok = broker(answering(200).await);
        assert_eq!(ok.feedback("ag-1", "ya29.secret", Some("gemini-4-neon-high"), Some("node:n"), INVALID_ARGUMENT, None, REFUSED).await, Ok(()));
        let sent = took.lock().unwrap().clone();
        assert_eq!(sent.len(), 1);
        assert_eq!((sent[0]["outcome"].as_str(), sent[0]["model"].as_str(), sent[0]["session"].as_str(), sent[0]["account_id"].as_str()), (Some("invalid_argument"), Some("gemini-4-neon-high"), Some("node:n"), Some("ag-1")));
        assert!(sent[0].get("retry_after_secs").is_none(), "{}", sent[0]);

        // No model or no session (or blank ones): never sent.
        for (model, session) in [(None, Some("node:n")), (Some("gemini-4-neon-high"), None), (Some("  "), Some("node:n")), (Some("gemini-4-neon-high"), Some(""))] {
            assert!(matches!(ok.feedback("ag-1", "ya29.secret", model, session, INVALID_ARGUMENT, None, REFUSED).await, Err(FeedbackError::Permanent(_))), "{model:?} {session:?}");
        }
        assert_eq!(took.lock().unwrap().len(), 1, "nothing more sent");

        // A router from before it: 400 is taken as done, every time, quietly.
        let older = broker(answering(400).await);
        for _ in 0..2 {
            assert_eq!(older.feedback("ag-1", "ya29.secret", Some("gemini-4-neon-high"), Some("node:n"), INVALID_ARGUMENT, None, REFUSED).await, Ok(()));
        }
        assert!(older.invalid_argument_unknown.load(std::sync::atomic::Ordering::Relaxed), "said once");
        // Any other outcome answered 400 is refused as before.
        assert!(matches!(older.feedback("ag-1", "ya29.secret", Some("gemini-4-neon-high"), Some("node:n"), "rate_limited", Some(5), "429").await, Err(FeedbackError::Permanent(_))));
        // And an `invalid_argument` report the router failed is worth sending again.
        let failing = broker(answering(503).await);
        assert!(matches!(failing.feedback("ag-1", "ya29.secret", Some("gemini-4-neon-high"), Some("node:n"), INVALID_ARGUMENT, None, REFUSED).await, Err(FeedbackError::Retryable(_))));
    }

    /// B96 follow-up 9 (Review 2, m1): a 400 to an `invalid_argument` report
    /// from a router that knows the outcome (one naming another field, one
    /// listing `invalid_argument` among the outcomes it takes, one of
    /// another error type) is a malformed report: taken as done, never sent
    /// again, and never taken for an older router's, so that one's notice
    /// is not used up by it.
    #[tokio::test]
    async fn a_malformed_invalid_argument_report_is_done_and_never_taken_for_an_older_router() {
        const REFUSED: &str = "Antigravity ended the turn on a provider error: Request contains an invalid argument.";
        let malformed = [
            json!({ "error": { "type": "invalid_request_error", "message": "`session` must be a non-empty string" } }),
            json!({ "error": { "type": "invalid_request_error", "message": "`outcome` must be one of `rate_limited`, `quota_exhausted`, `unauthorized`, `validation_required`, `invalid_argument`, `ok`" } }),
            json!({ "error": { "type": "validation_error", "message": "unknown `outcome`" } }),
        ];
        assert!(malformed.iter().all(|body| !outcome_unknown(body.to_string().as_bytes())));
        for body in malformed {
            let url = answering_with(400, body.clone()).await;
            let broker = Broker::new(BrokerSettings { url, key: None }, None).with_timeouts(Duration::from_millis(500), Duration::from_millis(500));
            for _ in 0..2 {
                assert_eq!(broker.feedback("ag-1", "ya29.secret", Some("gemini-4-neon-high"), Some("node:n/thr_1"), INVALID_ARGUMENT, None, REFUSED).await, Ok(()), "{body}");
            }
            assert!(!broker.invalid_argument_unknown.load(std::sync::atomic::Ordering::Relaxed), "not an older router's: {body}");
        }
        // An older router's answer is still told apart.
        let naming = json!({ "error": { "type": "invalid_request_error", "message": "unknown `outcome`: invalid_argument is not one of rate_limited, ok" } });
        assert!(!outcome_unknown(naming.to_string().as_bytes()), "one naming invalid_argument is never taken for an older router's");
        assert!(outcome_unknown(br#"{"error":{"type":"invalid_request_error","message":"`outcome` must be one of `rate_limited`, `ok`"}}"#));
        assert!(outcome_unknown(b"unknown outcome"));
    }

    /// A reset at a time in a failed turn's error is read whatever its case:
    /// the original error, not a lowercased copy, is what is read.
    #[test]
    fn a_quota_reset_at_a_time_is_read_from_the_error_as_written() {
        let later = chrono::Utc::now() + chrono::Duration::hours(2);
        let error = format!("429 RESOURCE_EXHAUSTED: quota exceeded. quotaResetTimeStamp: \"{}\"", later.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
        let outcome = outcome_of(&error).expect("a limit");
        assert_eq!(outcome.outcome, "quota_exhausted", "{error}");
        let secs = outcome.retry_after_secs.unwrap();
        assert!((7_100..=7_200).contains(&secs), "{secs}");
    }

    /// #32234: the error `zeron_harness` gives a turn agy_acp_server ended
    /// on a 429 or 503 it only wrote to stderr (`acp::provider_error::
    /// stderr_turn_error`, pinned there word for word): the hub reads it as
    /// the limit or outage it was, never as a refusal, and tells the router
    /// the quota's reset and message.
    #[test]
    fn antigravitys_stderr_provider_error_reads_as_the_limit_it_was() {
        const SILENT_429: &str = concat!(
            "Antigravity ended the turn on a provider error: HTTP 429 RESOURCE_EXHAUSTED (QUOTA_EXHAUSTED); quotaResetDelay: 1h13m47s; quotaResetTimeStamp: 2026-12-19T18:21:55Z\n",
            r#"Error 429, Message: Individual quota reached for gemini-4-neon-high. Resets in 1h13m47s., Status: RESOURCE_EXHAUSTED, Details: [{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":"QUOTA_EXHAUSTED","domain":"cloudcode-pa.googleapis.com","metadata":{"model":"gemini-4-neon-high","quotaResetDelay":"1h13m47s","quotaResetTimeStamp":"2026-12-19T18:21:55Z"}}]"#,
            "\n(HTTP 429): Agent execution terminated due to error. (agent executor error: Error 429, Message: Individual quota reached for gemini-4-neon-high. Resets in 1h13m47s., Status: RESOURCE_EXHAUSTED)",
        );
        let outcome = outcome_of(SILENT_429).expect("a limit");
        assert_eq!(outcome.outcome, "quota_exhausted", "{SILENT_429}");
        assert_eq!(outcome.retry_after_secs, Some(4_427));
        assert!(!outcome.banned);
        assert!(!invalid_argument(SILENT_429));
        let info = QuotaInfo::of_error(SILENT_429, None);
        assert_eq!(info.reset_delay.as_deref(), Some("1h13m47s"));
        assert_eq!(info.reset_timestamp.as_deref(), Some("2026-12-19T18:21:55Z"));
        assert_eq!(info.message.as_deref(), Some("Individual quota reached for gemini-4-neon-high. Resets in 1h13m47s."));
        // Held and waited out as a limit, for as long as it said.
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-19T17:08:08Z").unwrap().timestamp_millis();
        assert_eq!(crate::runner::retry_after_at(SILENT_429, now), Some(std::time::Duration::from_secs(4_427)));
        assert!(crate::runner::retryable(SILENT_429));
        assert!(crate::runner::limit_stop(SILENT_429));
        assert!(!crate::runner::outage_stop(SILENT_429));

        // agy's own line alone: still a limit, the CLI's message read.
        const STEP_ONLY: &str = "Antigravity ended the turn on a provider error: HTTP 429 RESOURCE_EXHAUSTED\n(HTTP 429): Agent execution terminated due to error. (agent executor error: Error 429, Message: Resource has been exhausted (e.g. check quota)., Status: RESOURCE_EXHAUSTED)";
        let outcome = outcome_of(STEP_ONLY).expect("a limit");
        assert_eq!(outcome.outcome, "rate_limited", "no reset said: {STEP_ONLY}");
        assert!(crate::runner::retryable(STEP_ONLY) && crate::runner::limit_stop(STEP_ONLY));
        assert_eq!(QuotaInfo::of_error(STEP_ONLY, None).message.as_deref(), Some("Resource has been exhausted (e.g. check quota)."));

        // A 503: an outage of the provider's, retried, no account's limit.
        const SILENT_503: &str = "Antigravity ended the turn on a provider error: HTTP 503 UNAVAILABLE\n(HTTP 503): Agent execution terminated due to error. (agent executor error: Error 503, Message: The service is currently unavailable., Status: UNAVAILABLE)";
        assert_eq!(outcome_of(SILENT_503), None);
        assert!(crate::runner::retryable(SILENT_503));
        assert!(!crate::runner::limit_stop(SILENT_503));
        assert!(crate::runner::outage_stop(SILENT_503));
    }

    /// #41939: the node's Cloud Code proxy refused agy's request (`410`
    /// for a leased grant rotated or revoked, `408` for a body cut short)
    /// and agy swallowed it as a 429: the harness's error (as
    /// `zeron-harness`'s `the_node_proxys_410_and_408_are_read_with_their_passing_status`
    /// writes it) is no limit to hold nor an account to blame, and runs the
    /// turn again on a fresh process with the new lease.
    #[test]
    fn antigravitys_stderr_proxy_refusal_runs_again_unheld() {
        const ROTATED: &str = concat!(
            "Antigravity ended the turn on a provider error: HTTP 410 UNAVAILABLE \u{2014} \u{26a0} request failed (code 502): Antigravity leased grant rotated on node.\n",
            "Error 410, Message: \u{26a0} request failed (code 502): Antigravity leased grant rotated on node., Status: UNAVAILABLE\n",
            "(HTTP 410): Agent execution terminated due to error. (agent executor error: Error 410, Message: \u{26a0} request failed (code 502): Antigravity leased grant rotated on node., Status: UNAVAILABLE)",
        );
        const BODY_TIMEOUT: &str = concat!(
            "Antigravity ended the turn on a provider error: HTTP 408 DEADLINE_EXCEEDED \u{2014} \u{26a0} request failed (code 504): the request's body did not arrive in time.\n",
            "(HTTP 408): Agent execution terminated due to error. (agent executor error: Error 408, Message: \u{26a0} request failed (code 504): the request's body did not arrive in time., Status: DEADLINE_EXCEEDED)",
        );
        for error in [ROTATED, BODY_TIMEOUT] {
            assert!(!crate::runner::retryable(error), "no limit held: {error}");
            assert!(crate::runner::transient_resume(error), "runs again: {error}");
            assert_eq!(outcome_of(error), None, "no account's limit: {error}");
            assert!(!crate::runner::signin_refused(error), "{error}");
        }
    }

    /// #44174: the node's proxy refusing a lease that lapsed on the node
    /// before the hub's renewal came, as older nodes say it (`401`, `(HTTP
    /// 401)`) and newer ones (`410`): never the account's `unauthorized`,
    /// whatever case; a refusal of Google's beside other words still is.
    #[test]
    fn a_lease_lapsed_on_the_node_is_never_the_accounts_refusal() {
        const LEGACY: &str = "Antigravity ended the turn on a provider error: HTTP 401 UNAUTHENTICATED \u{2014} \u{26a0} request failed (code 502): Antigravity leased token expired before renewal (HTTP 401).";
        const GONE: &str = "Antigravity ended the turn on a provider error: HTTP 410 UNAVAILABLE \u{2014} \u{26a0} request failed (code 502): Antigravity leased token expired before renewal.";
        for error in [LEGACY, GONE, "ANTIGRAVITY LEASED TOKEN EXPIRED BEFORE RENEWAL"] {
            assert!(is_local_lease_expired(error), "{error}");
            assert_eq!(outcome_of(error), None, "{error}");
        }
        for error in ["Antigravity ended the turn on a provider error: HTTP 401 UNAUTHENTICATED \u{2014} token expired", "invalid_grant: Token has been expired or revoked."] {
            assert!(!is_local_lease_expired(error), "{error}");
            assert_eq!(outcome_of(error).map(|o| o.outcome), Some("unauthorized"), "{error}");
        }
    }

    /// #44174 Review 1 P2-1: the node's proxy's words said only below
    /// another cause's headline (a tool's output, an earlier attempt
    /// quoted) are not what the turn ended on: a ban of Google's is still a
    /// ban, a limit still a limit, a refusal of Google's still the
    /// account's `unauthorized`. In the headline, beside Google's ban words
    /// further down, the ban still wins.
    #[test]
    fn a_lease_lapse_said_below_another_headline_leaves_that_headline_standing() {
        const LAPSE: &str = "\u{26a0} request failed (code 502): Antigravity leased token expired before renewal.";
        let banned = format!("403 PERMISSION_DENIED: TOS_VIOLATION\nSubmit an appeal.\n{LAPSE}");
        assert!(!is_local_lease_expired(&banned));
        let outcome = outcome_of(&banned).expect("a ban");
        assert!(outcome.banned && outcome.retry_after_secs == Some(BANNED_FOR_SECS), "{outcome:?}");

        let limited = format!("429 RESOURCE_EXHAUSTED: You have exhausted your capacity on this model.\nretrying\n{LAPSE}");
        assert!(!is_local_lease_expired(&limited));
        let outcome = outcome_of(&limited).expect("a limit");
        assert!(!outcome.banned && matches!(outcome.outcome, "rate_limited" | "quota_exhausted"), "{outcome:?}");

        let refused = format!("HTTP 401 UNAUTHENTICATED \u{2014} invalid credentials\nretrying\n{LAPSE}");
        assert!(!is_local_lease_expired(&refused));
        assert_eq!(outcome_of(&refused).map(|o| o.outcome), Some("unauthorized"));

        // In the headline, with Google's own ban words lower down: the ban.
        let both = format!("{LAPSE}\nThis service has been disabled in this account for violation of Terms of Service.");
        assert!(is_local_lease_expired(&both));
        assert!(outcome_of(&both).is_some_and(|o| o.banned), "Google's ban wins");
    }

    /// #32234 Step 3 P2-1: agy's stderr said its agent run failed on a
    /// cause naming no status, which the harness now heads the turn's error
    /// with: a connection the provider reset runs the turn again, no limit
    /// and no refusal; an MCP server that failed to start is read as one.
    #[test]
    fn antigravitys_stderr_cause_with_no_status_reads_as_what_it_was() {
        const RESET: &str = r#"Antigravity ended the turn on a provider error: Post "https://cloudcode-pa.googleapis.com/v1internal:streamGenerateContent?alt=sse": read tcp 10.0.0.2:51234->142.250.1.95:443: read: connection reset by peer"#;
        assert!(crate::runner::transient_resume(RESET), "{RESET}");
        assert_eq!(outcome_of(RESET), None, "no account's limit");
        assert!(!invalid_argument(RESET));
        const MCP: &str = r#"Antigravity ended the turn on a provider error: MCP load failed for dia: calling "initialize": dial tcp 127.0.0.1:9222: connect: connection refused"#;
        assert!(crate::runner::mcp_init_failure(&MCP.to_lowercase()), "{MCP}");
        assert_eq!(outcome_of(MCP), None);
    }

    #[test]
    fn error_types_are_read_from_the_answer() {
        assert_eq!(error_type(br#"{"error":{"type":"model_not_allowed","message":"no"}}"#), "model_not_allowed");
        assert_eq!(error_type(br#"{"error":{"code":"SUBSCRIPTION_REFUSAL"}}"#), "subscription_refusal");
        assert_eq!(error_type(b"not json"), "");
        assert!(google_refused(br#"{"error":{"status":"PERMISSION_DENIED","message":"TOS_VIOLATION"}}"#));
        assert!(!google_refused(br#"{"error":"bad key"}"#));
    }

    /// A failed turn's report with nothing said of the quota is byte for
    /// byte the report as it was before quotas were told (no new field).
    #[test]
    fn a_failure_report_with_no_quota_said_is_as_it_was() {
        for (model, session, secs) in [(Some("gemini-4-neon-high"), Some("node:n"), Some(30)), (None, None, None)] {
            let reason = "429 for ya29.secret: see https://x.example/p?q=1";
            let before = {
                let reason: String = sanitize_feedback_reason(&reason.replace("ya29.secret", "<token>")).chars().take(500).collect();
                let mut body = json!({ "account_id": "ag-1", "access_token": "ya29.secret", "model": model, "session": session, "outcome": "rate_limited", "reason": reason });
                if let Some(secs) = secs {
                    body["retry_after_secs"] = json!(secs);
                }
                body.to_string()
            };
            let now = feedback_body("ag-1", "ya29.secret", model, session, "rate_limited", secs, reason, &QuotaInfo::default()).to_string();
            assert_eq!(now, before);
            for key in ["usage", "interval_start", "interval_end", "node", "quotaResetDelay", "quotaResetTimeStamp", "message"] {
                assert!(!now.contains(&format!("\"{key}\"")), "{key}: {now}");
            }
        }
    }

    /// What a limit's error says of the quota is read in each form Google
    /// and Antigravity say it, top-level on the report, each where said,
    /// never with a token.
    #[test]
    fn a_quotas_reset_and_message_are_read_and_told_top_level() {
        let google = r#"429 RESOURCE_EXHAUSTED: {"error":{"code":429,"message":"Resource has been exhausted (check quota) for ya29.lease-token.","status":"RESOURCE_EXHAUSTED","details":[{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":"RATE_LIMIT_EXCEEDED","metadata":{"quotaResetDelay":"1h30m5.25s","quotaResetTimeStamp":"2027-01-15T09:30:05Z"}}]}}"#;
        let info = QuotaInfo::of_error(google, Some("ya29.lease-token"));
        assert_eq!(info.reset_delay.as_deref(), Some("1h30m5.25s"));
        assert_eq!(info.reset_timestamp.as_deref(), Some("2027-01-15T09:30:05Z"));
        assert_eq!(info.message.as_deref(), Some("Resource has been exhausted (check quota) for <token>."));
        // JSON inside a string of another's, its quotes escaped.
        let escaped = r#"agent error: "{\"error\":{\"message\":\"Quota exceeded \\u00e9\",\"details\":[{\"metadata\":{\"quotaResetDelay\":\"42s\"}}]}}""#;
        let info = QuotaInfo::of_error(escaped, None);
        assert_eq!((info.reset_delay.as_deref(), info.message.as_deref()), (Some("42s"), Some("Quota exceeded é")));
        // `key=value` and `key: value` forms.
        let info = QuotaInfo::of_error("429 quota exceeded; quotaResetDelay=3600s, quotaResetTimeStamp=2027-01-15T10:00:00Z", None);
        assert_eq!((info.reset_delay.as_deref(), info.reset_timestamp.as_deref(), info.message.as_deref()), (Some("3600s"), Some("2027-01-15T10:00:00Z"), None));
        let info = QuotaInfo::of_error("quota exceeded. quotaResetTimeStamp: \"2027-01-15T10:00:00Z\"", None);
        assert_eq!(info.reset_timestamp.as_deref(), Some("2027-01-15T10:00:00Z"));
        // Not a field of its own, a bare `message` in prose, or a token
        // where a reset should be: none.
        for not in ["xquotaResetDelay=5s", "quotaResetDelayed=5s", "the message: is prose", "quotaResetDelay=ya29.abc", "quotaResetDelay=", ""] {
            assert!(QuotaInfo::of_error(not, None).is_empty(), "{not}");
        }
        // A long reset is cut to 128 characters.
        let long = format!("quotaResetTimeStamp={}", "9".repeat(300));
        assert_eq!(QuotaInfo::of_error(&long, None).reset_timestamp.map(|v| v.len()), Some(QUOTA_VALUE_MOST));
        // A long message is cut to 300 characters, a link's query cut.
        let long = format!(r#"{{"message":"see https://a.example/x?plt=secret {}"}}"#, "é".repeat(800));
        let message = QuotaInfo::of_error(&long, None).message.unwrap();
        assert!(message.chars().count() <= QUOTA_MESSAGE_MOST && message.starts_with("see https://a.example/x ") && !message.contains("plt="), "{message}");
        // Told top-level beside the report, the old fields as they were.
        let info = QuotaInfo::of_error(google, Some("ya29.lease-token"));
        let body = feedback_body("ag-1", "ya29.lease-token", None, Some("node:n"), "quota_exhausted", Some(5_405), google, &info);
        assert_eq!(body["quotaResetDelay"], "1h30m5.25s");
        assert_eq!(body["quotaResetTimeStamp"], "2027-01-15T09:30:05Z");
        assert_eq!(body["message"], "Resource has been exhausted (check quota) for <token>.");
        assert_eq!((body["outcome"].as_str(), body["retry_after_secs"].as_u64(), body["access_token"].as_str()), (Some("quota_exhausted"), Some(5_405), Some("ya29.lease-token")));
        assert!(!body["reason"].as_str().unwrap().contains("ya29.lease-token") && body.get("usage").is_none());
    }

    #[test]
    fn tokens_are_redacted_wherever_they_are() {
        assert_eq!(redact("a ya29.A0b-c_d.e~f+g/h= b", None), "a <token> b");
        assert_eq!(redact("tok-123 and ya29.x", Some("tok-123")), "<token> and <token>");
        assert_eq!(redact("nothing here", Some("  ")), "nothing here");
        assert_eq!(redact("ya29.", None), "<token>");
    }

    /// A usage report's shape: `outcome: "usage"` (never `ok`), its usage
    /// (reasoning said only where any was) and interval top-level, its
    /// `report_id`, the token only where known, no `reason`; and it is
    /// never shown in `Debug`.
    #[test]
    fn a_usage_report_is_shaped_as_the_router_takes_it() {
        let mut report = UsageReport {
            account_id: "ag-1".into(),
            access_token: Some("ya29.secret".into()),
            model: Some("gemini-4-neon".into()),
            session: "node:nod_1".into(),
            node: "nod_1".into(),
            usage: LeaseUsage { input: 10, output: 20, cache_read: 30, cache_write: 40, reasoning: 5, requests: 2 },
            interval_start: NOW - 1_000,
            interval_end: NOW,
            report_id: "r".repeat(REPORT_ID_MOST),
        };
        assert_eq!(
            usage_body(&report),
            json!({
                "account_id": "ag-1", "access_token": "ya29.secret", "model": "gemini-4-neon", "session": "node:nod_1", "outcome": "usage",
                "usage": { "input": 10, "output": 20, "cache_read": 30, "cache_write": 40, "reasoning": 5, "requests": 2 },
                "interval_start": NOW - 1_000, "interval_end": NOW, "node": "nod_1", "report_id": "r".repeat(REPORT_ID_MOST),
            })
        );
        assert!(!format!("{report:?}").contains("ya29.secret"));
        // Past the router's limits: counts capped at `i64::MAX`, `node` cut
        // to 128; a `report_id` too long, or not printable ASCII, left out.
        let mut big = report.clone();
        big.usage.input = u64::MAX;
        big.usage.requests = i64::MAX as u64 + 1;
        big.node = "n".repeat(200);
        let body = usage_body(&big);
        assert_eq!((body["usage"]["input"].as_u64(), body["usage"]["requests"].as_u64(), body["usage"]["output"].as_u64()), (Some(i64::MAX as u64), Some(i64::MAX as u64), Some(20)));
        assert_eq!(body["node"].as_str().unwrap().len(), NODE_MOST);
        for bad in ["r".repeat(REPORT_ID_MOST + 1), "ré".into(), "a\tb".into(), "  ".into()] {
            big.report_id = bad.clone();
            assert!(usage_body(&big).get("report_id").is_none(), "{bad:?}");
        }
        report.usage.reasoning = 0;
        report.report_id = String::new();
        let body = usage_body(&report);
        assert!(body["usage"].get("reasoning").is_none() && body.get("report_id").is_none(), "{body}");
        for none in [None, Some(" ".to_owned())] {
            report.access_token = none.clone();
            report.model = none;
            let body = usage_body(&report);
            assert!(body.get("access_token").is_none() && body.get("model").is_none() && body.get("reason").is_none() && body["outcome"] == "usage", "{body}");
        }
    }

    /// A broker sends usage only while it takes it (version 1 or later):
    /// never on its own say (the environment's), and refused at once
    /// otherwise.
    #[tokio::test]
    async fn usage_is_sent_only_while_the_broker_takes_it() {
        let broker = Broker::new(BrokerSettings { url: "http://127.0.0.1:1".into(), key: None }, None).with_timeouts(Duration::from_millis(200), Duration::from_millis(200));
        assert!(!broker.takes_usage() && broker.feedback_usage_version() == 0);
        let report = UsageReport { account_id: "ag-1".into(), access_token: None, model: None, session: "node:n".into(), node: "n".into(), usage: LeaseUsage::default(), interval_start: 0, interval_end: 0, report_id: "r1".into() };
        assert!(matches!(broker.usage(&report).await, Err(FeedbackError::Permanent(why)) if why.contains("no usage reports")));
        for version in [1, 2] {
            broker.set_feedback_usage_version(version);
            assert!(broker.takes_usage());
            assert!(matches!(broker.usage(&report).await, Err(FeedbackError::Retryable(_))), "sent, and nothing there");
        }
        broker.set_feedback_usage_version(0);
        assert!(matches!(broker.usage(&report).await, Err(FeedbackError::Permanent(_))));
    }

    /// Antigravity's own limit errors, as they come: the checkpoint's
    /// `Message: …` and the usage-limit banner's line are the message; no
    /// reset is made up from their prose.
    #[test]
    fn antigravitys_live_limit_errors_give_their_message() {
        let checkpoint = "CORTEX_STEP_TYPE_CHECKPOINT: Error 429, Message: Individual quota reached for gemini-4-neon-high. Resets in 2h29m5s., Status: RESOURCE_EXHAUSTED, reason: QUOTA_EXHAUSTED";
        let info = QuotaInfo::of_error(checkpoint, None);
        assert_eq!(info, QuotaInfo { message: Some("Individual quota reached for gemini-4-neon-high. Resets in 2h29m5s.".into()), ..QuotaInfo::default() });
        let quoted = "\"Error 429, Message: Individual quota reached, Status: RESOURCE_EXHAUSTED\"";
        assert_eq!(QuotaInfo::of_error(quoted, None).message.as_deref(), Some("Individual quota reached"));
        let banner = "Usage Limit Reached\n\nYou have reached your current quota for this period. Your limit will reset in 51 minutes, 9 seconds.";
        let info = QuotaInfo::of_error(banner, None);
        assert_eq!(info, QuotaInfo { message: Some("You have reached your current quota for this period. Your limit will reset in 51 minutes, 9 seconds.".into()), ..QuotaInfo::default() });
        // Prose that quotes them is neither.
        assert!(QuotaInfo::of_error("the tool printed: please see the Message: field", None).message.is_none());
        assert!(QuotaInfo::of_error("Note: Usage Limit Reached\nYou have reached your current quota", None).message.is_none());
        // A JSON `message` past the error's opening is a tool's, not the provider's.
        let far = format!("429 RESOURCE_EXHAUSTED\n{}\n{{\"message\":\"a tool said this\"}}", "x".repeat(MESSAGE_WITHIN));
        assert!(QuotaInfo::of_error(&far, None).message.is_none());
        let far = format!("429 RESOURCE_EXHAUSTED\n{}\nquotaResetDelay=60s quotaResetTimeStamp=2027-01-15T10:00:00Z", "x".repeat(MESSAGE_WITHIN));
        let info = QuotaInfo::of_error(&far, None);
        assert!(info.reset_delay.is_none() && info.reset_timestamp.is_none(), "a tool's, past the error's opening: {info:?}");
        let near = "429 RESOURCE_EXHAUSTED {\"message\":\"the provider said this\"}";
        assert_eq!(QuotaInfo::of_error(near, None).message.as_deref(), Some("the provider said this"));
        // A cut never splits a character.
        let wide = "é".repeat(MESSAGE_WITHIN);
        assert!(head(&wide, MESSAGE_WITHIN).len() <= MESSAGE_WITHIN);
    }
}
