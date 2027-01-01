//! A harness's own account, handed to the node a turn runs on.
//!
//! Claude Code, Codex, Antigravity, Muse Code and OpenCode run on one account each, through
//! their own unmodified clients, straight against their providers: never
//! through the gateway. The hub keeps each account's sign-in (its refresh
//! token too) and alone renews it. Before each turn on the account it hands
//! the turn's node a short-lived grant ([`HarnessGrant`]): the files the
//! harness reads its sign-in from, holding the access token alone for Claude
//! Code and Codex (an empty refresh token, so no node ever spends one), and
//! Antigravity's own `acp_token.json` and `settings.json`. About ten minutes
//! before a grant lapses the hub renews the account and sends the node a
//! fresh one ([`HubFrame::Grant`]); when the account is gone, or the harness
//! is moved to an API provider, it sends one `revoked`, and the node puts
//! back whatever sign-in of its own it had.
//!
//! - Claude Code: `claudeAiOauth` in `$CLAUDE_CONFIG_DIR/.credentials.json`
//!   (`accessToken`, `refreshToken: ""`, `expiresAt`), every other key of
//!   the file (`mcpOAuth`) kept.
//! - Codex: `$CODEX_HOME/auth.json` with `tokens.access_token`, an empty
//!   `refresh_token`, its account id, and an `id_token` made of the access
//!   token's own claims (Codex reads its plan from them).
//! - Antigravity: `$GEMINI_HOME/antigravity-acp/acp_token.json`, and
//!   `auth` in `settings.json` (every other key kept). Google's refresh tokens do not turn over when used, so
//!   the file holds what Antigravity's own server needs to renew a token
//!   mid-turn; the hub still renews ahead and sends the next one.
//! - Muse Code: `{home}/xdg/config/muse/auth.json` holding the API key the
//!   hub alone minted with its Meta sign-in, and nothing else: Meta's token
//!   never leaves the hub. Meta renews nothing, so the hub mints the key
//!   again ahead of its lapse, or once when a turn on it was refused
//!   ([`Grants::key_rejected`]); once the sign-in lapses, what the nodes
//!   hold is taken back and Muse's turns are refused until it is signed in
//!   again.
//! - OpenCode: `{home}/xdg/state/pill-opencode-grant.json`, the staging file
//!   the node's OpenCode takes its sign-in from: the console's access token,
//!   when it lapses, the console it is for and the org it acts for (with
//!   its name). Never the refresh token (OpenCode's turn over on every
//!   renewal, so only the hub ever spends one) and nothing of the person.
//!
//! Where the workspace puts Antigravity on its pill-router
//! (`harness.set_auth`, `pill_router`), it runs on an account leased from
//! the pill-router the workspace connected (`pill_router.connect`), which the
//! hub takes up as it is connected, changed or disconnected, with no
//! restart ([`Grants::reconfigure_pill_router`]); while pill-router is not
//! connected or is switched off, Antigravity's turns are refused, never run
//! on its own account. Where the hub is told of a grant broker in its
//! environment instead, Antigravity on its own account runs on an account
//! leased from the router as before
//! ([`crate::grant_broker`]): one lease per node (its threads share one
//! `acp_token.json`), its token alone in that file, handed to each turn as it
//! is while it has 30 minutes left and leased anew otherwise (never by the
//! upkeep), and never a sign-in of the node's when the router cannot lease
//! one.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use pill_proto::api::{api_only, harness_auth, harness_display_name, harness_id, harness_kind, EffectiveAuth};
use pill_proto::wire::{GrantFile, GrantWrite, HarnessGrant, HubFrame, TurnAuth, TurnGrant, LEASED_ACCOUNT_PREFIX};
use pill_proto::{Account, AccountKind, AccountState, AccountView, Millis, NodeId, Routing};
use serde_json::{json, Value};

use crate::gateway::Feed;
use crate::grant_broker::{invalid_argument_session, node_session, Broker, FeedbackError, Lease, LeaseError, LeaseRequest, LeaseSource, QuotaInfo, LEAST_LEFT_MS, REUSE_LEFT_MS};
use crate::keys::Keys;
use crate::signed_in::{Held, PENDING};

mod leased_usage;

/// A grant is renewed and sent again this long before it lapses.
pub const RENEW_AHEAD_MS: Millis = 10 * 60_000;
/// How often the grants out are looked at.
const EVERY: Duration = Duration::from_secs(60);
/// A node's grant is kept up this long after its last turn on it.
pub(crate) const KEEP_AFTER_TURN_MS: Millis = 12 * 60 * 60_000;

/// `{"alg":"none","typ":"JWT"}`, base64url.
const NO_SIGNATURE_HEADER: &str = "eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0";
/// `unsigned`, base64url: the third part of an `id_token` made here. Codex
/// never checks it, but reads an empty one as no JWT at all and refuses
/// the whole `auth.json` (`invalid credential JSON`, codex-cli 0.173.0).
const NO_SIGNATURE: &str = "dW5zaWduZWQ";

/// The grant of `account`'s sign-in for `harness`, at `version`. None where
/// the harness has no account of its own, or nothing usable is held (a token
/// still to be renewed, or lapsed).
pub fn grant_of(harness: &str, account: &str, held: &Held, version: u64, now: Millis) -> Option<HarnessGrant> {
    if held.access.trim().is_empty() || held.access == PENDING || held.lapsed(now) {
        return None;
    }
    let id = harness_id(harness);
    let (files, expires_at) = match id.as_str() {
        "claude-code" => (vec![claude_file(held)], held.expires_at),
        // Codex Security shares Codex's ChatGPT sign-in: its own home gets
        // an access token of its own (`homes/codex-security/auth.json`),
        // granted and renewed apart from Codex's, never the refresh token,
        // so the two never race to spend the one the hub keeps.
        "codex" | pill_proto::api::CODEX_SECURITY => (vec![codex_file(held, now)], held.expires_at),
        "antigravity" => (antigravity_files(held), held.expires_at),
        "opencode" => (vec![opencode_file(account, held, version)], held.expires_at),
        // Muse Code: the key the hub minted with the sign-in, alone. The
        // sign-in's own token never leaves the hub.
        "muse" => {
            let key = held.usable_key(now)?;
            let lapses = [held.expires_at, held.key_expires_at].into_iter().flatten().min();
            (vec![muse_file(key)], lapses)
        }
        _ => return None,
    };
    Some(HarnessGrant { harness: id, account: account.to_owned(), version, expires_at, files, revoked: false })
}

/// The console an OpenCode grant is for, where its descriptor names none.
const OPENCODE_SERVER: &str = "https://opencode.ai/console";

/// The console an OpenCode grant names: the `/console` of the OpenCode
/// descriptor's own token address (`https://opencode.ai/console/auth/…`),
/// else [`OPENCODE_SERVER`].
fn opencode_server() -> String {
    let token_url = crate::providers::registry().find("opencode").and_then(|d| d.oauth.as_ref().map(|o| o.token_url.clone())).unwrap_or_default();
    let origin = crate::quota::redeem::origin(&token_url);
    match token_url.find("/console") {
        Some(at) if token_url.starts_with("https://") && token_url[..at] == origin => token_url[..at + "/console".len()].to_owned(),
        _ => OPENCODE_SERVER.to_owned(),
    }
}

/// The most of an account's name an OpenCode grant's id keeps: with its
/// prefix and version the id stays within 128 bytes.
const OPENCODE_ID_ACCOUNT_MOST: usize = 80;

/// The id an OpenCode grant names: the account, as letters, digits, `_`
/// and `-` alone (`default` where none is left) and at most
/// [`OPENCODE_ID_ACCOUNT_MOST`] of them, and its version.
fn opencode_grant_id(account: &str, version: u64) -> String {
    let clean: String = account.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).take(OPENCODE_ID_ACCOUNT_MOST).collect();
    let clean = clean.trim_matches('_');
    let clean = if clean.is_empty() { "default" } else { clean };
    format!("cred_pill_hub_{clean}_v{version}")
}

/// OpenCode's staging grant in its `XDG_STATE_HOME`: the access token, when
/// it lapses, the console and the org (its id and name), where known. The
/// node's OpenCode takes its sign-in from it. Never the refresh token, and
/// never the person's email: only the hub renews.
fn opencode_file(account: &str, held: &Held, version: u64) -> GrantFile {
    let mut body = json!({
        "schema_version": 1,
        "id": opencode_grant_id(account, version),
        "account": account,
        "version": version,
        "integrationID": "opencode",
        "methodID": "device",
        "access": held.access,
        "server": opencode_server(),
    });
    let text = |v: &Option<String>| v.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
    if let Some(expires) = held.expires_at {
        body["expires"] = json!(expires);
    }
    if let Some(org) = text(&held.account_id) {
        body["orgID"] = json!(org);
    }
    if let Some(name) = text(&held.org_name) {
        body["orgName"] = json!(name);
    }
    GrantFile { path: "{home}/xdg/state/pill-opencode-grant.json".into(), write: GrantWrite::Whole { body: format!("{body:#}\n") } }
}

/// Muse Code's `auth.json` in its `XDG_CONFIG_HOME`, as Muse itself writes a
/// stored key under `TBH_CREDENTIAL_BACKEND=file`: the minted key alone, no
/// token, no refresh token and nothing of the person. Muse reads it again
/// on its next request, so a new key reaches a running `muse serve`.
fn muse_file(key: &str) -> GrantFile {
    let body = json!({ "schema_version": 1, "providers": { "meta": { "api_key": key } } });
    GrantFile { path: "{home}/xdg/config/muse/auth.json".into(), write: GrantWrite::Whole { body: format!("{body}\n") } }
}

/// Whether `harness` (an id) runs on a key the hub mints with its account's
/// sign-in (Muse Code): with none usable its turns are refused, never run
/// on whatever sign-in its node holds.
fn runs_on_minted_key(harness: &str) -> bool {
    harness == "muse"
}

/// Whether the sign-in `name` (as the gateway holds it, `view`, or as the
/// record has it, of `accounts`) needs signing in again: its provider
/// refused it, or the key it minted. A key still held for it is never run
/// on again, nor minted again, until it is signed in anew.
fn needs_sign_in(name: &str, view: &AccountView, accounts: &[Account]) -> bool {
    view.state == AccountState::SignIn || accounts.iter().any(|a| a.name == name && a.state == AccountState::SignIn)
}

/// A grant taking back what earlier ones wrote.
pub fn revoked(harness: &str, account: &str, version: u64) -> HarnessGrant {
    HarnessGrant { harness: harness_id(harness), account: account.to_owned(), version, expires_at: None, files: Vec::new(), revoked: true }
}

fn claude_file(held: &Held) -> GrantFile {
    let scopes: Vec<String> = match held.scope.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(scope) => scope.split_whitespace().map(str::to_owned).collect(),
        None => vec!["user:inference".into(), "user:profile".into()],
    };
    let mut value = json!({
        "accessToken": held.access,
        "refreshToken": "",
        "expiresAt": held.expires_at,
        "scopes": scopes,
    });
    if let Some(tier) = held.tier.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        value["subscriptionType"] = json!(tier);
    }
    GrantFile { path: "{home}/.claude/.credentials.json".into(), write: GrantWrite::Key { key: "claudeAiOauth".into(), value } }
}

fn codex_file(held: &Held, now: Millis) -> GrantFile {
    let body = json!({
        "OPENAI_API_KEY": Value::Null,
        "tokens": {
            "id_token": codex_id_token(held, now),
            "access_token": held.access,
            "refresh_token": "",
            "account_id": held.account_id,
        },
        "last_refresh": rfc3339(codex_last_refresh(held, now)),
    });
    GrantFile { path: "{home}/auth.json".into(), write: GrantWrite::Whole { body: format!("{body:#}\n") } }
}

/// When Codex reads its sign-in as last renewed: when its access token was
/// issued (the token's own `iat`), so every grant of one token, turn after
/// turn, writes the same `auth.json` and the node holding it writes nothing
/// again. Codex (codex-cli 0.146.0 to 0.178.0) renews on the access token's
/// own `exp` (5 minutes ahead of it) wherever it can read one, and on
/// `last_refresh` (8 days on) only where it cannot: with an empty refresh
/// token that renewal is refused. So `iat` only where the token's `exp`
/// reads; `now` where it does not, or where the token names no time it was
/// issued, or one still to come.
fn codex_last_refresh(held: &Held, now: Millis) -> Millis {
    crate::signed_in::jwt_claims(&held.access)
        .filter(|claims| claims.get("exp").and_then(Value::as_i64).and_then(|exp| chrono::DateTime::<chrono::Utc>::from_timestamp(exp, 0)).is_some())
        .and_then(|claims| claims.get("iat").and_then(Value::as_i64))
        .filter(|iat| *iat > 0)
        .and_then(|iat| iat.checked_mul(1000))
        .filter(|issued| *issued <= now)
        .unwrap_or(now)
}

/// Where a Google sign-in is renewed, where the held sign-in names none.
const GOOGLE_TOKEN_URI: &str = "https://oauth2.googleapis.com/token";

/// The scopes Antigravity's own server asks for, `aicode` among them: what
/// a sign-in through its descriptor asks for, so what it is granted.
#[cfg(test)]
const ANTIGRAVITY_SCOPES: &[&str] = &[
    "https://www.googleapis.com/auth/cloud-platform",
    "https://www.googleapis.com/auth/userinfo.email",
    "https://www.googleapis.com/auth/userinfo.profile",
    "https://www.googleapis.com/auth/cclog",
    "https://www.googleapis.com/auth/experimentsandconfigs",
    "https://www.googleapis.com/auth/aicode",
];

/// The scopes the held sign-in names: what was granted, else the scope it
/// was kept with. `None` when neither is known.
fn held_scopes(held: &Held) -> Option<Vec<String>> {
    [held.granted_scope.as_deref(), held.scope.as_deref()]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|s| !s.is_empty())
        .map(|scope| scope.split_whitespace().map(str::to_owned).collect())
}

/// Antigravity's `acp_token.json`, as its server's credential manager reads
/// it: `google.oauth2.credentials.Credentials.from_authorized_user_info`,
/// which takes the access token from `token` (without it the token reads as
/// lapsed and is renewed at once). `token_uri` is written as the sign-in
/// names it. `access_token` is kept beside it for readers of the older shape.
///
/// `scopes` names only what the sign-in was granted. A renewal sends the
/// scopes the file names, and one naming a scope never granted is refused
/// (`invalid_scope`), so a sign-in whose grant is not known (kept before
/// it was recorded) gets no `scopes`: renewed without one, Google gives
/// back what was granted.
fn antigravity_files(held: &Held) -> Vec<GrantFile> {
    let mut token = json!({
        "token": held.access,
        "access_token": held.access,
        "token_type": "Bearer",
        "token_uri": held.token_url.as_deref().map(str::trim).filter(|u| !u.is_empty()).unwrap_or(GOOGLE_TOKEN_URI),
        "refresh_token": held.refresh.clone().unwrap_or_default(),
        "client_id": held.client_id,
        "client_secret": held.client_secret,
        "expiry": held.expires_at.map(rfc3339),
    });
    if let Some(scopes) = held_scopes(held) {
        token["scopes"] = json!(scopes);
    }
    vec![
        GrantFile { path: "{home}/.gemini/antigravity-acp/acp_token.json".into(), write: GrantWrite::Whole { body: format!("{token:#}\n") } },
        antigravity_settings(),
    ]
}

/// Antigravity's `settings.json`, as a grant writes it: its `auth` key
/// alone, every other key the node's own settings write there kept
/// (`artifactReviewPolicy`). Written whole, the two would write over each
/// other on every turn.
pub(crate) fn antigravity_settings() -> GrantFile {
    GrantFile { path: "{home}/.gemini/antigravity-acp/settings.json".into(), write: GrantWrite::Key { key: "auth".into(), value: json!({ "type": "oauth-personal" }) } }
}

/// The `id_token` Codex is given: the provider's own, where the sign-in
/// holds a whole one that has not lapsed by `now`, else one made of the
/// access token's claims ([`id_token_of`]). A renewal may bring a new
/// access token and no id token: the one kept from before then lapses
/// first, and Codex is never handed one that has.
fn codex_id_token(held: &Held, now: Millis) -> String {
    held.id_token
        .as_deref()
        .filter(|token| crate::signed_in::whole_jwt(token))
        .filter(|token| !crate::signed_in::jwt_claims(token).and_then(|claims| crate::signed_in::expiry(&claims)).is_some_and(|at| at <= now))
        .map(str::to_owned)
        .unwrap_or_else(|| id_token_of(&held.access))
}

/// An `id_token` Codex can read its account and plan from: the access
/// token's own claims (a ChatGPT access token is a JWT that carries them),
/// unsigned. Codex reads it and never checks a signature; the provider
/// never sees it. Its third part is not empty: Codex refuses a token whose
/// signature part is.
fn id_token_of(access: &str) -> String {
    // Only claims that are themselves a JSON object, in base64url: anything
    // else would make Codex refuse the file all the same.
    let claims = match access.split('.').nth(1) {
        Some(claims)
            if !claims.is_empty()
                && claims.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                && crate::signed_in::jwt_claims(access).is_some() =>
        {
            claims
        }
        _ => "e30",
    };
    format!("{NO_SIGNATURE_HEADER}.{claims}.{NO_SIGNATURE}")
}

fn rfc3339(at: Millis) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(at).map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)).unwrap_or_default()
}

/// A grant a node holds: of which account, and at which version.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Sent {
    account: String,
    version: u64,
    last_turn: Millis,
    /// Leased from the grant broker. None for a sign-in the hub keeps.
    leased: Option<Leased>,
}

/// A node's lease from the grant broker: every Antigravity thread on the
/// node runs on it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Leased {
    /// As the broker gave it; `Debug` never shows its token.
    lease: Lease,
    expires_at: Millis,
    model: Option<String>,
    session: String,
    fetched_at: Millis,
    /// A turn on it failed on a limit, a refused token or a ban: the next
    /// turn on the node is leased anew.
    spoiled: bool,
    /// When it was spoiled (`spoiled`), which the upkeep's grace for the
    /// turn about to lease it anew runs from ([`spoiled_due`]): never when
    /// the node's last turn began, which a long turn left far behind.
    spoiled_at: Option<Millis>,
    /// The broker it was leased from.
    source: LeaseSource,
    /// Not leased again by the upkeep before then: the broker could not
    /// lease it ahead of its lapse a moment ago ([`Grants::lease_again`]).
    renew_after: Millis,
    /// How often in a row the broker could not lease it ahead of its lapse.
    renew_failures: u32,
    /// Handed to turns with no call to the broker until then: the broker
    /// leased or confirmed it [`CONFIRM_FOR_MS`] before, or could not be
    /// reached to confirm it ([`UNCONFIRMED_GRACE_MS`]). Past it, the next
    /// turn asks the broker whether it is still the node's
    /// ([`LeaseRequest::confirm_only`]): an account switched off or set
    /// aside in pill-router is never run on for longer.
    confirmed_until: Millis,
    /// Handed to turns until then (with [`Self::confirmed_until`]) though it
    /// has less left than a lease is reused with: the broker could not be
    /// reached to lease another ([`KEPT_LEAST_MS`]). 0: not kept so.
    short_until: Millis,
    /// The broker refused it when last asked (none of its accounts could be
    /// leased for it, its pool or the key's budget at a limit, the account
    /// set aside): never handed to a turn again, confirmed or not, until a
    /// lease the broker gives clears it. Apart from `spoiled`, which a
    /// failed turn sets, so a refusal never changes which lease a turn's
    /// failure is blamed on.
    refused: bool,
}

/// How long a lease the broker leased or confirmed is handed to turns with
/// no call to it.
pub const CONFIRM_FOR_MS: Millis = 15_000;
/// A spoiled lease this close to its lapse is leased again by the upkeep,
/// even with a turn on its node a moment ago ([`Grants::keep_up`]).
const SPOILED_RENEW_AHEAD_MS: Millis = 2 * 60_000;

/// Whether the upkeep may lease `leased` again now, as far as its being
/// spoiled goes: always where it is not; else once the moment a turn may
/// lease it anew ([`RECENT_FAILURE_MS`] from when it was spoiled, or from
/// the node's `last_turn` where that is not known) has passed with none, or
/// as it nears its lapse ([`SPOILED_RENEW_AHEAD_MS`]): background work its
/// harness holds, or a turn run again on the node, would otherwise meet a
/// lapsed one. [`Grants::keep_up`] and [`Grants::node_up`] read it alike.
fn spoiled_due(leased: &Leased, last_turn: Millis, now: Millis) -> bool {
    !leased.spoiled || now - leased.spoiled_at.unwrap_or(last_turn) >= RECENT_FAILURE_MS || leased.expires_at - now <= SPOILED_RENEW_AHEAD_MS
}

/// How long a node's lease is handed to turns unconfirmed once the broker
/// could not be reached to confirm it (it did not answer in time, failed,
/// or held the hub's key to its rate limit): a router that hangs costs a
/// turn [`crate::grant_broker::CONFIRM_WITHIN`] at most once in this long.
/// A refusal of the account is never waited out on it.
pub const UNCONFIRMED_GRACE_MS: Millis = 120_000;
/// The least a node's lease must have left to be handed to turns while the
/// broker cannot be reached to lease another: less than a lease is reused
/// with otherwise ([`REUSE_LEFT_MS`]), as a lease still good for a while
/// serves a turn better than a wait on a broker that does not answer. The
/// upkeep renews one nearer its lapse than this ([`RENEW_AHEAD_MS`]).
pub const KEPT_LEAST_MS: Millis = RENEW_AHEAD_MS;
/// How long past [`Leased::confirmed_until`] a turn being handed its grant
/// still takes the node's lease as it is: the runner confirmed it before
/// ([`Grants::lease_needed`]), and one that crossed the line in between
/// (its record reads and writes slow under load) is never asked of the
/// broker again inline, on the runner's loop. As long as the window itself.
pub const CONFIRM_SLACK_MS: Millis = CONFIRM_FOR_MS;

/// What the broker's answer to a lease did with the node's lease.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeaseTaken {
    /// Leased or confirmed: the node's lease from now.
    Leased,
    /// The broker could not be reached to confirm it: the node's lease is
    /// handed on as it is, for [`UNCONFIRMED_GRACE_MS`].
    KeptUnconfirmed,
}

/// The least the upkeep waits after the broker could not lease a node's
/// lease ahead of its lapse, doubled with each failure in a row up to
/// [`RENEW_BACKOFF_MOST_MS`], unless the broker said how long to wait.
const RENEW_BACKOFF_MS: Millis = 60_000;
const RENEW_BACKOFF_MOST_MS: Millis = 8 * 60_000;

/// What a node that came back is sent of its lease ([`Grants::node_up`]).
#[derive(Debug, Default)]
pub struct NodeBack {
    /// Its lease as the hub has it out, sent again: what was sent while the
    /// node was away may never have reached it.
    pub grant: Option<HarnessGrant>,
    /// Its lease lapses within [`RENEW_AHEAD_MS`], or has: the upkeep is
    /// to lease it again now.
    pub renew_due: bool,
}

/// A newly leased token is handed to the turns that waited on it while it
/// has [`LEAST_LEFT_MS`] left, for this long; after that, only with
/// [`REUSE_LEFT_MS`] left.
const FRESH_MS: Millis = 60_000;
/// How long after a failed turn's report to the broker is done (bounded by
/// [`crate::grant_broker::FEEDBACK_WITHIN`]) the account it failed on is
/// still left out of every lease from that broker, for any thread: the
/// broker may not have set it aside yet, and a sibling thread on the same
/// node must never be handed it back meanwhile.
pub const RECENT_FAILURE_MS: Millis = 30_000;

/// What a lease refused because every account the turn could lease has
/// failed this turn says: the runner reads it to tell that dead end (to be
/// waited out where those failures were limits) from any other refusal.
pub const EVERY_ACCOUNT_FAILED: &str = "every account it could lease has failed this turn";

/// The limit a thread's turn last stopped at on a leased account: what it
/// said, and when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnLimit {
    pub reason: String,
    pub at: Millis,
}

/// How often a turn is tried again at once on another account, the accounts
/// it failed on left out, before it waits like any other turn at a limit
/// (or, refused or turned away, fails).
pub const MOST_ROTATIONS: u32 = 4;

/// What a turn of a thread was handed: what its failure is reported against.
#[derive(Clone, Debug)]
struct TurnLease {
    /// The message it was handed for.
    message: Option<String>,
    /// The turn (as the record names it), tries of it again included.
    turn: Option<String>,
    node: NodeId,
    lease: Lease,
    model: Option<String>,
    session: String,
    /// The broker it was leased from: the one told of its failure.
    source: LeaseSource,
    /// Its place in the order turns were handed leases
    /// ([`Grants::next_dispatch_seq`]).
    seq: u64,
}

/// The most leases [`Grants`]'s ledger keeps by their node and token's
/// digest (and the most failed turns it remembers having reported by one):
/// past it, the oldest go first.
pub const LEDGER_MOST: usize = 512;

/// A lease the hub handed a node, kept by that node and its token's digest
/// ([`TurnGrant::token_digest_of`]): what a failed turn whose node says the
/// grant it really ran on ([`TurnFailure::grant`]) is blamed on, whatever
/// the node holds now.
#[derive(Clone, Debug)]
struct LedgerEntry {
    /// As the broker gave it; `Debug` never shows its token.
    lease: Lease,
    node: NodeId,
    model: Option<String>,
    session: String,
    source: LeaseSource,
    fetched_at: Millis,
    expires_at: Millis,
}

/// A failed turn's report sent as its end was read off the wire
/// ([`Grants::report_bound_failure_early`]), until the runner takes it up
/// ([`Grants::report_failed_turn_with`]).
struct EarlyReport {
    at: Millis,
    /// How far its delivery to the broker has come.
    done_rx: tokio::sync::watch::Receiver<Delivery>,
}

impl EarlyReport {
    /// How far it has come: one whose sending ended without ever saying how
    /// is [`Delivery::Exhausted`], sent by nobody any more.
    fn delivery(&self) -> Delivery {
        // Looked at first: once the sender is gone, what it last said stands.
        let gone = self.done_rx.has_changed().is_err();
        match *self.done_rx.borrow() {
            Delivery::Sending | Delivery::Retrying if gone => Delivery::Exhausted,
            state => state,
        }
    }
}

/// What an early report is known by: its thread, its token's digest and
/// what it says of the account. Never the outcome's word alone: a ban is
/// told as `rate_limited` too, and a passing limit never stands for one.
type EarlyKey = (String, String, FeedbackKind);

/// How far a failed turn's report has come on its way to the broker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Delivery {
    /// Its first try is still on its way.
    Sending,
    /// The broker did not take its first try: it is sent again in a while
    /// ([`FeedbackQueue::send_again`]).
    Retrying,
    /// Nothing more to send: the broker took it, or a later one that says as
    /// much or more, or refused it for good, or is no longer the hub's.
    Settled,
    /// Let go with the broker never having taken it, every try over or too
    /// many others waiting: the same failure met again is told anew.
    Exhausted,
}

/// What [`Grants::blame_bound`] found of the grant a failed turn says it
/// ran on.
enum Bound {
    /// The lease it names, to blame.
    Found(Box<Blamed>),
    /// Reported already, for the same turn.
    Again,
    /// None the hub knows (a restart forgot it, or it lapsed long ago).
    Unknown,
}

/// The accounts a turn failed on: left out of its leases while it is tried
/// again.
#[derive(Clone, Debug, Default)]
struct Failed {
    turn: Option<String>,
    /// Turned away by Google: never leased again for the turn.
    banned: Vec<String>,
    /// Limited or refused: left out while the turn is tried again at once.
    limited: Vec<String>,
    /// Do not offer the turn's model: never leased again for the turn, as
    /// no wait changes that.
    unadvertised_accounts: Vec<String>,
    rotations: u32,
    at: Millis,
    /// The last limit (never a ban, never a refused token) the turn
    /// stopped at, and when.
    limit: Option<TurnLimit>,
    /// What the last account that does not offer the turn's model said.
    unadvertised: Option<String>,
}

/// What a failed turn says of the leased account it ran on.
#[derive(Clone, Copy, Debug)]
enum LeaseFault {
    /// Told to the broker.
    Feedback(crate::grant_broker::Outcome),
    /// The account does not offer the turn's model
    /// ([`crate::grant_broker::model_not_advertised`]): the broker is told
    /// nothing, and no other thread leaves the account out, as it still
    /// serves its other models.
    Unadvertised,
}

impl LeaseFault {
    /// Google turned the account away.
    fn banned(&self) -> bool {
        matches!(self, LeaseFault::Feedback(outcome) if outcome.banned)
    }

    /// A limit, which passes: never a ban, a refused token or a model the
    /// account does not offer.
    fn limit(&self) -> bool {
        matches!(self, LeaseFault::Feedback(outcome) if !outcome.banned && outcome.outcome != "unauthorized")
    }
}

/// What taking back every grant a node may hold sends
/// ([`Grants::plan_revoke_node`]), and what was out when it was planned.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RevokePlan {
    /// The frames to send it, in the harnesses' order.
    pub frames: Vec<HubFrame>,
    /// The harnesses granted it and out when planned, with their versions
    /// and when a turn last used each.
    out: Vec<(String, u64, Millis)>,
}

impl RevokePlan {
    /// The harnesses granted the node and out when it was planned.
    pub fn harnesses_out(&self) -> Vec<&str> {
        self.out.iter().map(|(harness, _, _)| harness.as_str()).collect()
    }
}

/// Which turn a grant is for: the thread, the message it is handed, the
/// turn as the record names it (the same while it is tried again), and the
/// harness's name for its model.
#[derive(Clone, Copy, Debug, Default)]
pub struct TurnOf<'a> {
    pub thread: Option<&'a str>,
    pub message: Option<&'a str>,
    pub turn: Option<&'a str>,
    pub model: Option<&'a str>,
    /// A multi-source harness's turn on another of its sources than its own
    /// account, while its account is one of them too
    /// ([`pill_proto::api::effective_sources`]): what the hub granted its
    /// node stays, for its next turn on the account.
    pub keeps_grant: bool,
}

/// A failed turn, as the runner tells it ([`Grants::report_failed_turn_with`]):
/// its thread; the message the hub handed it, where it was handed one for
/// this turn (none for a turn its node began on its own); the turn as the
/// record names it; its harness; the node it ran on; its error; whether
/// someone stopped it; and when. It counts towards its turn's tries on
/// another account.
#[derive(Clone, Copy, Debug)]
pub struct TurnFailure<'a> {
    pub thread: &'a str,
    pub message: Option<&'a str>,
    pub turn: Option<&'a str>,
    pub harness: Option<&'a str>,
    pub node: Option<&'a NodeId>,
    pub error: &'a str,
    pub stopped: bool,
    pub now: Millis,
    /// The leased grant its node says the turn's process ran on
    /// ([`pill_proto::wire::TurnMark::Ended`]): blamed on that alone, never
    /// on what the hub meant to hand the thread. None from a node older
    /// than it, or for a turn on no lease.
    pub grant: Option<&'a TurnGrant>,
}

/// The lease a failed turn is reported against.
struct Blamed {
    node: NodeId,
    lease: Lease,
    model: Option<String>,
    session: String,
    source: LeaseSource,
    turn: Option<String>,
    /// What the thread itself was handed for the turn, where that is what
    /// the lease was found by or accounted with: the node and model it was
    /// handed for. The ledger's `model` is its token's last hand-out on its
    /// node, which another thread's model may share; its `node` is another
    /// one only where the turn's own was never handed that token.
    handed: Option<Handed>,
}

/// The node and model a thread's turn was handed its lease for
/// ([`Blamed::handed`]).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Handed {
    node: NodeId,
    model: Option<String>,
}

impl From<TurnLease> for Blamed {
    fn from(handed: TurnLease) -> Blamed {
        let own = Handed { node: handed.node.clone(), model: handed.model.clone() };
        Blamed { node: handed.node, lease: handed.lease, model: handed.model, session: handed.session, source: handed.source, turn: handed.turn, handed: Some(own) }
    }
}

/// How often a report the broker did not take (it could not be reached,
/// or answered 408, 429 or 5xx) is sent again, and how long before each
/// time (a little more of the account's own on top, up to a fifth).
pub const FEEDBACK_RETRY_BACKOFF: [Duration; 3] = [Duration::from_millis(250), Duration::from_secs(1), Duration::from_secs(4)];
/// The most reports waiting to be sent again; past it, the oldest is let go.
pub const MOST_FEEDBACK_RETRIES: usize = 64;

/// What a report says of its account, weakest to strongest for the limits:
/// a passing rate limit, a quota run out, a ban. A refused token stands
/// apart: the broker renews it, and it says nothing of a limit. So does an
/// account Google wants verified: set aside like a ban until someone signs
/// in to verify it, it says more than a passing rate limit. A request
/// Google refused (`invalid_argument`) stands apart too: the router weighs
/// it across sessions, and it says nothing of a limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum FeedbackKind {
    Unauthorized,
    RateLimited,
    QuotaExhausted,
    Banned,
    ValidationRequired,
    InvalidArgument,
}

impl FeedbackKind {
    fn of(outcome: &crate::grant_broker::Outcome) -> FeedbackKind {
        match (outcome.outcome, outcome.banned) {
            ("validation_required", _) => FeedbackKind::ValidationRequired,
            (_, true) => FeedbackKind::Banned,
            (crate::grant_broker::INVALID_ARGUMENT, false) => FeedbackKind::InvalidArgument,
            ("unauthorized", false) => FeedbackKind::Unauthorized,
            ("quota_exhausted", false) => FeedbackKind::QuotaExhausted,
            _ => FeedbackKind::RateLimited,
        }
    }

    /// The kinds of report that, taken by the broker after this one was
    /// made, say all this one says: the same, or a stronger limit.
    fn superseded_by(self) -> &'static [FeedbackKind] {
        match self {
            FeedbackKind::Unauthorized => &[FeedbackKind::Unauthorized],
            FeedbackKind::RateLimited => &[FeedbackKind::RateLimited, FeedbackKind::QuotaExhausted, FeedbackKind::Banned, FeedbackKind::ValidationRequired],
            FeedbackKind::QuotaExhausted => &[FeedbackKind::QuotaExhausted, FeedbackKind::Banned],
            FeedbackKind::Banned => &[FeedbackKind::Banned],
            FeedbackKind::ValidationRequired => &[FeedbackKind::ValidationRequired],
            // Each says a session's own refusal of one model: the router
            // counts them by session, so a later one of another session (or
            // model) never stands for one still to be sent.
            FeedbackKind::InvalidArgument => &[],
        }
    }
}

/// A failed turn's report, as it is sent (and sent again).
#[derive(Clone)]
struct FeedbackReport {
    broker: Arc<Broker>,
    account_id: String,
    access_token: String,
    model: Option<String>,
    session: String,
    outcome: &'static str,
    retry_after_secs: Option<u64>,
    reason: String,
    source: LeaseSource,
    /// What it says of the account.
    kind: FeedbackKind,
    /// Its place among every report and lease handed out: a report of an
    /// account the broker took after this one was made, saying as much or
    /// more ([`FeedbackKind::superseded_by`]), says it all already.
    seq: u64,
    /// What a limit's error said of the quota, told beside it.
    quota: QuotaInfo,
}

impl FeedbackReport {
    async fn send(&self) -> Result<(), FeedbackError> {
        self.broker.feedback_with(&self.account_id, &self.access_token, self.model.as_deref(), Some(&self.session), self.outcome, self.retry_after_secs, &self.reason, &self.quota).await
    }

    fn key(&self) -> (LeaseSource, String) {
        (self.source, self.account_id.clone())
    }
}

/// Reports the broker did not take, sent again a bounded number of times
/// ([`FEEDBACK_RETRY_BACKOFF`]), at most [`MOST_FEEDBACK_RETRIES`] waiting.
#[derive(Default)]
struct FeedbackQueue {
    /// The latest report of each kind of each account (by broker) the
    /// broker took.
    acked: Mutex<HashMap<(LeaseSource, String, FeedbackKind), u64>>,
    /// The reports waiting to be sent again, oldest first, each with what
    /// wakes its wait as it is let go (dropped with it, never sent on).
    pending: Mutex<VecDeque<(u64, tokio::sync::oneshot::Sender<()>)>>,
    /// The waits before each time, where not [`FEEDBACK_RETRY_BACKOFF`].
    backoff: Mutex<Option<Vec<Duration>>>,
}

impl FeedbackQueue {
    fn backoff(&self) -> Vec<Duration> {
        lock(&self.backoff).clone().unwrap_or_else(|| FEEDBACK_RETRY_BACKOFF.to_vec())
    }

    fn ack(&self, report: &FeedbackReport) {
        let mut acked = lock(&self.acked);
        let at = acked.entry((report.source, report.account_id.clone(), report.kind)).or_insert(report.seq);
        *at = (*at).max(report.seq);
    }

    /// The broker took this report, or a later one of the same account that
    /// says as much or more: never a weaker limit, nor a refused token for
    /// a limit (or a limit for a refused token).
    fn superseded(&self, report: &FeedbackReport) -> bool {
        let acked = lock(&self.acked);
        report.kind.superseded_by().iter().any(|kind| acked.get(&(report.source, report.account_id.clone(), *kind)).is_some_and(|at| *at >= report.seq))
    }

    fn is_pending(&self, seq: u64) -> bool {
        lock(&self.pending).iter().any(|(s, _)| *s == seq)
    }

    fn done(&self, seq: u64) {
        lock(&self.pending).retain(|(s, _)| *s != seq);
    }

    /// The longest the reports sent again may take after the first is done.
    fn window(&self, within: Duration) -> Duration {
        let backoff = self.backoff();
        backoff.iter().map(|wait| *wait + *wait / 5 + within).sum()
    }

    /// Sends `report` again in the background, a bounded number of times,
    /// until the broker takes it or refuses it. Never once its broker is no
    /// longer the hub's (`slot`), nor once the broker took a later report of
    /// the same account; let go where more than [`MOST_FEEDBACK_RETRIES`]
    /// wait, its own wait ended at once. `done`, where given, is told how it
    /// ended.
    fn send_again(queue: Arc<FeedbackQueue>, slot: Arc<Mutex<BrokerSlot>>, report: FeedbackReport, done: Option<tokio::sync::watch::Sender<Delivery>>) {
        let (kept, mut let_go) = tokio::sync::oneshot::channel::<()>();
        {
            let mut pending = lock(&queue.pending);
            pending.push_back((report.seq, kept));
            while pending.len() > MOST_FEEDBACK_RETRIES {
                if let Some((dropped, _)) = pending.pop_front() {
                    eprintln!("pill-hub: too many reports to pill-router wait to be sent again; report {dropped} is let go");
                }
            }
        }
        let backoff = queue.backoff();
        let ended = move |how: Delivery| {
            if let Some(done) = &done {
                let _ = done.send(how);
            }
        };
        tokio::spawn(async move {
            for (n, wait) in backoff.iter().enumerate() {
                let jitter = crate::runner::spread(&report.account_id, n as u32, u64::try_from(wait.as_millis() / 5).unwrap_or(u64::MAX));
                tokio::select! {
                    () = tokio::time::sleep(*wait + jitter) => {}
                    _ = &mut let_go => {}
                }
                if !queue.is_pending(report.seq) {
                    ended(Delivery::Exhausted);
                    return;
                }
                if !slot_current(&slot, &report.source) || queue.superseded(&report) {
                    queue.done(report.seq);
                    ended(Delivery::Settled);
                    return;
                }
                match report.send().await {
                    Ok(()) => {
                        queue.ack(&report);
                        queue.done(report.seq);
                        ended(Delivery::Settled);
                        return;
                    }
                    Err(FeedbackError::Permanent(_)) => {
                        queue.done(report.seq);
                        ended(Delivery::Settled);
                        return;
                    }
                    Err(FeedbackError::Retryable(_)) => {}
                }
            }
            queue.done(report.seq);
            ended(Delivery::Exhausted);
            eprintln!("pill-hub: a failed Antigravity turn on `{}` was not reported after {} tries", report.account_id, backoff.len() + 1);
        });
    }
}

/// A failed turn's report to the broker: whether to try the turn again at
/// once on another account, and the report itself, sent within its bounded
/// time (the turn is tried again only after it is done).
pub struct Reported {
    pub rotate: bool,
    pub banned: bool,
    pub done: tokio::task::JoinHandle<()>,
}

/// [`Reported::done`] of a report whose delivery is `told`: done as its
/// first try is over, never waiting for one sent again.
fn when_told(mut told: tokio::sync::watch::Receiver<Delivery>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let _ = told.wait_for(|state| *state != Delivery::Sending).await;
    })
}

/// Leaves the account of `key` out of every thread's leases until `until`,
/// or for longer where it already is.
fn leave_out(recent_failed: &Mutex<HashMap<(LeaseSource, String), Millis>>, key: (LeaseSource, String), until: Millis) {
    let mut recent = lock(recent_failed);
    let at = recent.entry(key).or_insert(until);
    *at = (*at).max(until);
}

/// The grants out, by node and harness, kept up while their nodes run turns
/// on them.
///
/// What is out is held in memory only. A grant the hub no longer remembers
/// (the hub restarted, or the node was away when it was taken back) is
/// taken back all the same: the first turn of an account harness since its
/// node was welcomed that is not to run on a grant of its account carries a
/// `revoked` before it, which a node holding nothing of the harness passes
/// over; and every such turn does where the node was ever granted the
/// harness ([`Grants::take_back_once`]).
///
/// Locked in this order, never another: `out`, `taken_back`, `granted`.
#[derive(Default)]
pub struct Grants {
    out: Mutex<HashMap<(NodeId, String), Sent>>,
    /// The node's harnesses the node was told were taken back since it was
    /// last welcomed: a turn off a grant with none out sends them no other
    /// `revoked`, once per welcome ([`Grants::take_back_once`]). A mark says
    /// a take-back was made, never that the node holds nothing: a grant made
    /// before it may reach the node after it, so a mark alone never keeps a
    /// harness in `granted` from being taken back again. Forgotten for a
    /// node as it is welcomed again, before it shows connected
    /// ([`Grants::node_welcomed`]), and empty as the hub starts.
    taken_back: Mutex<HashSet<(NodeId, String)>>,
    /// The node's harnesses a grant was ever put out for
    /// ([`Grants::put_out`]), though taken back since: one made for a turn,
    /// or renewed, may still be on its way as it is taken back (the turn
    /// waits on its thread's line, or its frame left after the take-back's)
    /// and is written behind it. Which turn that is, and whether it got
    /// there, is not known here, so each turn off the grant takes it back
    /// again. Kept as the node is welcomed again (a turn waiting on a
    /// desktop node outlives the connection); let go once the node is known
    /// to have taken a sleep's take-back, which nothing before it is written
    /// behind ([`Grants::confirm_revoked`]), and with the node
    /// ([`Grants::forget_node`]).
    granted: Mutex<HashSet<(NodeId, String)>>,
    /// Which nodes say the leased grant each turn ran on
    /// ([`Grants::node_reports_grants`]), by node: learnt from the first
    /// leased [`TurnGrant`] a node says, kept while it is welcomed again on
    /// the same version, and forgotten as it comes back on another.
    reports_grants: Mutex<HashMap<NodeId, GrantReporting>>,
    /// The grant brokers Antigravity's account is leased from: the
    /// workspace's pill-router, as it is connected now, and the one the
    /// environment names.
    slot: Arc<Mutex<BrokerSlot>>,
    /// The last version a leased grant was given: each next one is higher,
    /// and higher than any before a restart (they start from the time).
    leased_version: AtomicU64,
    /// What each thread's last Antigravity turn was handed, by thread.
    leases: Mutex<HashMap<String, TurnLease>>,
    /// Every lease handed to a node, by that node and its token's digest
    /// (pill-router hands one token to every node on an account: none's
    /// entry stands for another's), at most [`LEDGER_MOST`] and for as long
    /// as a grant is kept: what a turn that says the grant it ran on is
    /// blamed on. Held in memory only.
    lease_ledger: Mutex<HashMap<(NodeId, String), LedgerEntry>>,
    /// Failed turns blamed on the grant they said they ran on, by thread,
    /// message (or turn) and token digest, and when: each is reported once.
    bound_reported: Mutex<HashMap<(String, String, String), Millis>>,
    /// Failed turns told to the broker as their end was read off the wire,
    /// which the runner has yet to take up
    /// ([`Grants::report_bound_failure_early`]): it then sends no second
    /// report. At most [`LEDGER_MOST`].
    early_reported: Mutex<HashMap<EarlyKey, EarlyReport>>,
    /// The accounts each thread's turn failed on, by thread.
    failed: Mutex<HashMap<String, Failed>>,
    /// Accounts a turn failed on at a limit or a ban just now, by the
    /// broker they were leased from, until when they are left out of every
    /// thread's leases ([`RECENT_FAILURE_MS`] past the report's bound).
    recent_failed: Arc<Mutex<HashMap<(LeaseSource, String), Millis>>>,
    /// The order leases are handed to turns and failed turns reported in
    /// ([`Grants::next_dispatch_seq`]).
    dispatch_seq: AtomicU64,
    /// Failed turns' reports the broker did not take, sent again.
    feedback: Arc<FeedbackQueue>,
    /// Batches of leases' usage on their way to the broker
    /// ([`Grants::report_leased_usage`]), at most
    /// [`leased_usage::MOST_USAGE_BATCHES`].
    usage_batches: Arc<std::sync::atomic::AtomicUsize>,
    /// Every lease handed to each node, in the order handed, bounded
    /// ([`leased_usage::TIMELINE_KEPT_MS`], [`leased_usage::TIMELINE_MOST`]):
    /// what a node's usage is matched to by its time, account and model.
    /// Held in memory only.
    lease_timeline: Mutex<HashMap<NodeId, VecDeque<leased_usage::TimelineEntry>>>,
    /// Wakes [`Grants::run`] at once: the routing or the accounts changed.
    sweep: tokio::sync::Notify,
    /// The nodes connected now, as the runner says ([`Grants::node_up`],
    /// [`Grants::node_down`]): only their leases are leased again ahead of
    /// a lapse. One away is sent its lease when it is back.
    connected: Mutex<HashSet<NodeId>>,
    /// Whether a node is connected now, asked of the hub's own connections
    /// where it is wired ([`Grants::set_connected`]): a connection the hub
    /// cut itself (a sandbox forgotten, a node unpaired) says no runner
    /// `NodeDown`. Unset, `connected` alone is asked.
    #[allow(clippy::type_complexity)]
    live_connected: Mutex<Option<Arc<dyn Fn(&NodeId) -> bool + Send + Sync>>>,
    /// When the broker the environment names was last looked at for the
    /// usage reports it takes ([`Grants::look_at_env_broker`]): none before
    /// the first.
    env_looked_at: Mutex<Option<tokio::time::Instant>>,
    /// The nodes a lease is being leased for as they come back to a hub
    /// that holds none of theirs ([`Grants::rehydrate_node_lease`]): at
    /// most one at a time per node.
    rehydrating: Mutex<HashSet<NodeId>>,
    /// Nodes the broker could not lease a lease for as they came back
    /// ([`Grants::rehydrate_node_lease`]: it failed, said to wait, or leased
    /// one that would not do), with when one may be asked for again and how
    /// many failed in a row. Let go once one is leased for it (as it comes
    /// back, or for a turn) and as it is welcomed again.
    rehydrate_backoff: Mutex<HashMap<NodeId, RehydrateBackoff>>,
    /// Nodes whose grants are being taken back before they sleep, from the
    /// plan ([`Grants::plan_revoke_node`]) to its end, confirmed or not
    /// ([`Grants::revoke_ended`]), with how many such take-backs are under
    /// way: no lease is leased for one as it says it holds work
    /// ([`Grants::rehydrate_node_lease`]) meanwhile, which a sandbox about
    /// to sleep would otherwise keep in its snapshot, out of the plan and
    /// never marked taken back. Written and read under `out`.
    revoking: Mutex<HashMap<NodeId, usize>>,
    /// How often a turn waited on a renewal (its token had lapsed).
    #[cfg(test)]
    renewed_inline: std::sync::atomic::AtomicUsize,
}

/// A node's mark in [`Grants::rehydrating`], cleared however the lease
/// ends (leased, refused, or the task let go).
struct Rehydrating<'a> {
    grants: &'a Grants,
    node: NodeId,
}

impl Drop for Rehydrating<'_> {
    fn drop(&mut self) {
        lock(&self.grants.rehydrating).remove(&self.node);
    }
}

/// A node's wait before a lease is asked for it again as it comes back
/// ([`Grants::rehydrate_later`]).
#[derive(Clone, Copy, Debug, Default)]
struct RehydrateBackoff {
    /// Not asked again before this.
    after: Millis,
    /// Failures in a row.
    failures: u32,
}

/// Whether a node says the leased grant each turn ran on, as learnt on
/// the version it was last welcomed on ([`Grants::node_welcomed`]). No wire
/// feature says it ahead of time: a node says it by doing it
/// ([`Grants::note_turn_grant`]).
#[derive(Default)]
struct GrantReporting {
    version: String,
    reports: bool,
}

/// The grant brokers, as the hub has them now.
#[derive(Default)]
struct BrokerSlot {
    /// The workspace's pill-router, as last taken up: none while it is not
    /// connected. Whether it is on, and why a turn on it is refused, are
    /// read from it.
    pill_router: Option<pill_proto::PillRouter>,
    /// Its broker, while it is connected and on.
    configured: Option<Arc<Broker>>,
    /// What `configured` was made from: its address and its key's version
    /// (none where the hub holds none). Made again when either changes.
    made_of: Option<(String, Option<u64>)>,
    /// Raised each time `configured` is made again or let go: a lease of an
    /// earlier one is taken back.
    generation: u64,
    /// The broker the environment names (`PILL_HUB_ANTIGRAVITY_GRANT_BROKER_URL`):
    /// Antigravity on its own account runs on it, as before pill-router was
    /// connected in the workspace.
    env_fallback: Option<Arc<Broker>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The `revoked` of what was `sent` for `key`, at the version after it; or
/// where none is remembered, of `account` (any, to the node) at version 0.
fn taken_back_of(key: &(NodeId, String), sent: Option<Sent>, account: Option<&str>) -> HarnessGrant {
    match sent {
        Some(sent) => revoked(&key.1, &sent.account, sent.version + 1),
        None => revoked(&key.1, account.unwrap_or_default(), 0),
    }
}

impl Grants {
    pub fn new() -> Arc<Grants> {
        Arc::new(Grants::default())
    }

    /// Grants with Antigravity's account leased from `broker`, the one the
    /// environment names, where there is one.
    pub fn with_antigravity_broker(broker: Option<Arc<Broker>>) -> Arc<Grants> {
        let grants = Grants::default();
        lock(&grants.slot).env_fallback = broker;
        Arc::new(grants)
    }

    /// Whether Antigravity's account may be leased from a grant broker: the
    /// workspace's pill-router is connected and on, or the environment names
    /// one.
    pub fn leases_antigravity(&self) -> bool {
        let slot = lock(&self.slot);
        slot.configured.is_some() || slot.env_fallback.is_some()
    }

    /// Whether the environment names a broker
    /// (`PILL_HUB_ANTIGRAVITY_GRANT_BROKER_URL`).
    pub fn has_env_broker(&self) -> bool {
        lock(&self.slot).env_fallback.is_some()
    }

    /// The broker the environment names, where it names one.
    pub fn broker(&self) -> Option<Arc<Broker>> {
        lock(&self.slot).env_fallback.clone()
    }

    /// The broker a lease of `source` is asked of, while it is still the one
    /// the hub has: none where pill-router was changed, switched off or
    /// disconnected since.
    pub fn broker_for(&self, source: &LeaseSource) -> Option<Arc<Broker>> {
        let slot = lock(&self.slot);
        match source {
            LeaseSource::Env => slot.env_fallback.clone(),
            LeaseSource::PillRouter { generation } if *generation == slot.generation => slot.configured.clone(),
            LeaseSource::PillRouter { .. } => None,
        }
    }

    /// Whether a lease of `source` is of a broker the hub still has: always
    /// for the environment's, and for pill-router's only at the generation
    /// it has now.
    ///
    /// Lock order: `out` before `slot`, never the other way. Nothing that
    /// holds `slot` takes `out` (`reconfigure_pill_router` lets `slot` go
    /// before it wakes the upkeep, and `lease_source` before any look at
    /// `out`), so [`Grants::lease_taken`] may read this under `out`.
    fn still_current(&self, source: &LeaseSource) -> bool {
        slot_current(&self.slot, source)
    }

    /// The next in the order leases are handed and failed turns reported:
    /// each higher than the last.
    fn next_dispatch_seq(&self) -> u64 {
        self.dispatch_seq.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// Reports the broker did not take are sent again after these waits,
    /// not [`FEEDBACK_RETRY_BACKOFF`].
    #[cfg(test)]
    fn with_feedback_backoff(&self, backoff: Vec<Duration>) {
        *lock(&self.feedback.backoff) = Some(backoff);
    }

    /// Takes up the workspace's pill-router as it is now (`None`: not
    /// connected), with the hub's key store to read its key from: at start,
    /// and each time it is connected, changed or disconnected, with no
    /// restart. Its broker is made again where its address or key changed,
    /// and let go where it is switched off or disconnected; either way the
    /// leases of the one before are taken back at once (the upkeep is woken),
    /// and turns on it are refused while it is off. The broker the
    /// environment names is untouched.
    pub fn reconfigure_pill_router(&self, pill_router: Option<&pill_proto::PillRouter>, keys: Option<Arc<Keys>>) {
        let changed = {
            let mut slot = lock(&self.slot);
            // Its version alone, to tell a key put in place of another: the
            // key is not read here, but by the broker as it sends it, and
            // only where it was given for the broker's address
            // (`Broker::key`). So nothing here waits for a change of the two
            // under way, and one read in the middle of it sends nothing amiss.
            let key_version = |pr: &pill_proto::PillRouter| match (&keys, pr.has_key) {
                (Some(keys), true) => keys.secret_version(crate::way_in::PILL_ROUTER_KEY_SECRET),
                _ => None,
            };
            let wanted = pill_router.filter(|pr| pr.enabled).map(|pr| (pr.url.clone(), key_version(pr)));
            let changed = wanted != slot.made_of;
            if changed {
                slot.configured = wanted.as_ref().map(|(url, version)| {
                    let keys = version.and(keys.clone());
                    Arc::new(Broker::pill_router(url.clone(), keys))
                });
                slot.made_of = wanted;
                slot.generation += 1;
            }
            slot.pill_router = pill_router.cloned();
            take_up_feedback_usage(&slot);
            changed
        };
        if changed {
            self.sweep_now();
        }
    }

    /// Takes up the version of usage reports the workspace's pill-router
    /// takes (`grant_feedback_usage`), as its last look says, with nothing else
    /// of it changed: the upkeep reads the record each minute, and a look
    /// changes no setting that would take it up at once.
    fn feedback_usage_said(&self, pill_router: Option<&pill_proto::PillRouter>) {
        let Some(now) = pill_router else { return };
        let mut slot = lock(&self.slot);
        // Another address, on/off or key than the one taken up: left for
        // `reconfigure_pill_router`, never taken from a record ahead of it.
        let Some(held) = slot.pill_router.as_mut().filter(|held| held.url == now.url && held.enabled == now.enabled && held.has_key == now.has_key) else { return };
        held.status = now.status.clone();
        take_up_feedback_usage(&slot);
    }

    /// Why a turn on the workspace's pill-router is refused now: it is not
    /// connected, or it is switched off. None where it can lease.
    fn pill_router_refusal(&self) -> Option<String> {
        let slot = lock(&self.slot);
        pill_proto::api::pill_router_refusal(slot.pill_router.as_ref()).or_else(|| slot.configured.is_none().then(|| "pill-router is not connected: connect it in Settings → Harnesses".to_owned()))
    }

    /// The next version of a leased grant: above the last one given, and
    /// no lower than `now` (so above any given before the hub restarted).
    fn next_version(&self, now: Millis) -> u64 {
        let floor = now.max(1) as u64;
        let mut last = self.leased_version.load(Ordering::Relaxed);
        loop {
            let next = floor.max(last.saturating_add(1));
            match self.leased_version.compare_exchange_weak(last, next, Ordering::AcqRel, Ordering::Relaxed) {
                Ok(_) => return next,
                Err(now_last) => last = now_last,
            }
        }
    }

    /// The broker `harness` (an id) leases from under this routing, where
    /// it runs on a broker lease. Antigravity put on pill-router: the
    /// workspace's pill-router alone, while it is connected and on; never
    /// the environment's broker or a sign-in in its stead. Antigravity on
    /// its own account (a sign-in the hub keeps for it or not: the broker
    /// comes first), or with nothing set up: the broker the environment
    /// names, where it names one. Not on an API provider, and not where the
    /// account it is on is switched off: the leased one ([`leased_off`]) or
    /// a sign-in of its own ([`switched_off`]), whose turns are refused and
    /// whose lease is taken back.
    fn lease_source(&self, id: &str, routing: &Routing, accounts: &[Account]) -> Option<LeaseSource> {
        if id != "antigravity" {
            return None;
        }
        let slot = lock(&self.slot);
        match harness_auth(id, routing, accounts) {
            EffectiveAuth::PillRouter => slot.configured.is_some().then_some(LeaseSource::PillRouter { generation: slot.generation }),
            EffectiveAuth::Account { .. } | EffectiveAuth::NotSetUp => {
                let env = slot.env_fallback.is_some();
                drop(slot);
                (env && leased_off(id, routing, accounts).is_none() && switched_off(id, routing, accounts).is_none()).then_some(LeaseSource::Env)
            }
            EffectiveAuth::Api { .. } => None,
        }
    }

    /// Whether `harness`'s turns run on an account leased from a grant
    /// broker, as the routing and the accounts stand.
    pub fn runs_on_lease(&self, harness: &str, routing: &Routing, accounts: &[Account]) -> bool {
        self.lease_source(&harness_id(harness), routing, accounts).is_some()
    }

    /// Whether `thread`'s Antigravity turn is known to run on an account of
    /// the person's own: no lease is out for it, Antigravity is on its own
    /// account (or nothing is set up: the machine's own sign-in), that
    /// account is there and none a broker leases, and no broker of the
    /// environment's could lease it one. Anything else is not known to be
    /// theirs: on pill-router or an API provider, whose accounts may be a
    /// pool's too, whether or not either is connected now (a hub started
    /// again holds no lease it handed before, and the process it handed one
    /// to may still run).
    pub fn runs_on_own_account(&self, thread: &str, routing: &Routing, accounts: &[Account]) -> bool {
        if lock(&self.leases).contains_key(thread) || lock(&self.slot).env_fallback.is_some() {
            return false;
        }
        match harness_auth("antigravity", routing, accounts) {
            EffectiveAuth::Account { account: Some(name) } => {
                let named: Vec<&Account> = accounts.iter().filter(|account| account.name == name).collect();
                !named.is_empty() && !named.iter().any(|account| account.leased)
            }
            EffectiveAuth::Account { account: None } | EffectiveAuth::NotSetUp => !accounts.iter().any(|account| account.leased),
            EffectiveAuth::PillRouter | EffectiveAuth::Api { .. } => false,
        }
    }

    /// Why a turn of `id` on its account is refused where that account is
    /// the one leased from the grant broker but no lease is to be had: it
    /// is switched off, or this hub is not told of a broker. None where its
    /// account is not a leased one, or it runs on a lease.
    fn leased_refusal(&self, id: &str, routing: &Routing, accounts: &[Account]) -> Option<String> {
        if id != "antigravity" {
            return None;
        }
        if let Some(name) = leased_off(id, routing, accounts) {
            return Some(format!("Antigravity's broker account `{name}` is switched off: turn it on in Settings → Harnesses, or choose an API provider"));
        }
        let name = harness_auth(id, routing, accounts).account().map(str::to_owned)?;
        let leased = accounts.iter().any(|a| a.name == name && a.leased);
        (leased && lock(&self.slot).env_fallback.is_none()).then(|| format!("Antigravity's account `{name}` is leased from pill-router's grant broker, which this hub is not told of (PILL_HUB_ANTIGRAVITY_GRANT_BROKER_URL)"))
    }

    /// The accounts to leave out of a lease for `turn` from `source` at
    /// `now`: those its own turn failed on, then those any thread's turn
    /// failed on at a limit or a ban a moment ago (the second list: shared
    /// alone).
    fn excluded(&self, turn: &TurnOf, source: LeaseSource, now: Millis) -> (Vec<String>, Vec<String>) {
        let mut out = match turn.thread {
            Some(thread) => match lock(&self.failed).get(thread) {
                Some(failed) if failed.turn.as_deref() == turn.turn => {
                    let mut out = failed.banned.clone();
                    let limited = failed.limited.iter().filter(|_| failed.rotations <= MOST_ROTATIONS);
                    for account in failed.unadvertised_accounts.iter().chain(limited) {
                        if !out.contains(account) {
                            out.push(account.clone());
                        }
                    }
                    out
                }
                _ => Vec::new(),
            },
            None => Vec::new(),
        };
        let mut shared: Vec<String> = lock(&self.recent_failed)
            .iter()
            .filter(|((from, account), until)| *from == source && **until > now && !out.contains(account))
            .map(|((_, account), _)| account.clone())
            .collect();
        shared.sort();
        out.extend(shared.iter().cloned());
        (out, shared)
    }

    /// The request for a lease for `turn` on `node` from `source` at `now`.
    fn request_for(&self, node: &NodeId, turn: &TurnOf, source: LeaseSource, now: Millis) -> LeaseRequest {
        let (exclude_accounts, shared_exclusions) = self.excluded(turn, source, now);
        LeaseRequest { model: turn.model.map(str::to_owned), session: node_session(node.as_str()), exclude_accounts, source, shared_exclusions, confirm_only: false }
    }

    /// Whether a node's lease can be handed to a turn asking `request` at
    /// `now`, with no call to the broker: as
    /// [`Grants::reusable_unconfirmed`], and confirmed lately
    /// ([`Leased::confirmed_until`]).
    fn reusable(sent: &Sent, request: &LeaseRequest, now: Millis) -> bool {
        sent.leased.as_ref().is_some_and(|leased| now <= leased.confirmed_until && (Self::reusable_unconfirmed(sent, request, now) || (Self::suits(leased, request) && now <= leased.short_until)))
    }

    /// Whether a node's lease is one a turn asking `request` may run on,
    /// whatever time it has left: not spoiled or refused, and of the broker,
    /// model and accounts asked.
    fn suits(leased: &Leased, request: &LeaseRequest) -> bool {
        !leased.refused && !leased.spoiled && leased.source == request.source && leased.model == request.model && !request.exclude_accounts.contains(&leased.lease.account_id)
    }

    /// Whether a node's lease would do for a turn asking `request` at `now`
    /// were it confirmed: not spoiled or refused, of the broker, model and
    /// accounts asked, with 30 minutes left (29 while fresh).
    fn reusable_unconfirmed(sent: &Sent, request: &LeaseRequest, now: Millis) -> bool {
        let Some(leased) = &sent.leased else { return false };
        let left = leased.expires_at - now;
        Self::suits(leased, request)
            && (left >= REUSE_LEFT_MS || (now - leased.fetched_at <= FRESH_MS && left >= LEAST_LEFT_MS))
    }

    /// The lease a turn of Antigravity on `node` must have fetched first,
    /// where it runs on one and its node's lease cannot be handed to it as
    /// it is. None where it runs on no lease, or the node's will do.
    pub fn lease_needed(&self, node: &NodeId, harness: &str, routing: &Routing, accounts: &[Account], turn: &TurnOf, now: Millis) -> Option<LeaseRequest> {
        let source = self.lease_source(&harness_id(harness), routing, accounts)?;
        self.lease_needed_on(node, turn, source, now)
    }

    /// The broker could not be reached to confirm the lease `node` holds, or
    /// to lease another in place of one with little left: where it suits
    /// `request`, has [`KEPT_LEAST_MS`] left and is of the broker the hub
    /// has now, it is handed on unconfirmed for [`UNCONFIRMED_GRACE_MS`].
    fn keep_unconfirmed(&self, node: &NodeId, request: &LeaseRequest, now: Millis) -> bool {
        let mut out = lock(&self.out);
        // Read under `out`, as in `lease_taken`: a lease of a broker
        // changed since is never handed on.
        if !self.still_current(&request.source) {
            return false;
        }
        let Some(sent) = out.get_mut(&(node.clone(), "antigravity".to_owned())) else { return false };
        let short = !Self::reusable_unconfirmed(sent, request, now);
        let Some(leased) = sent.leased.as_mut().filter(|leased| Self::suits(leased, request) && leased.expires_at - now >= KEPT_LEAST_MS) else { return false };
        leased.confirmed_until = now + UNCONFIRMED_GRACE_MS;
        if short {
            leased.short_until = leased.confirmed_until;
        }
        sent.last_turn = now;
        true
    }

    /// The broker refused `request` (anything but its failing to answer):
    /// where that is a request for the lease `node` holds (of its broker,
    /// model and account, not spoiled), that lease is refused and its
    /// window (a confirmation's or a grace's) ends now. A request that left
    /// the node's account out, or asked for another model, says nothing of
    /// it.
    fn refuse_held(&self, node: &NodeId, request: &LeaseRequest) {
        let mut out = lock(&self.out);
        if !self.still_current(&request.source) {
            return;
        }
        let Some(leased) = out.get_mut(&(node.clone(), "antigravity".to_owned())).and_then(|sent| sent.leased.as_mut()) else { return };
        if !leased.spoiled && leased.source == request.source && leased.model == request.model && !request.exclude_accounts.contains(&leased.lease.account_id) {
            leased.refused = true;
            leased.confirmed_until = 0;
            leased.short_until = 0;
        }
    }

    /// What a refusal of `request` says to the turn that asked.
    fn refusal(&self, request: &LeaseRequest, err: LeaseError) -> LeaseError {
        match err {
            // None of the router's accounts the turn has not failed on: it
            // has run out of accounts to try.
            // Left out only for a sibling's failure a moment ago: never a
            // dead end. It waits like any turn at a limit and asks again
            // once that has passed.
            LeaseError::Retryable { no_eligible: true, message, retry_after, .. } if !request.shared_exclusions.is_empty() => {
                let wait = Duration::from_millis(RECENT_FAILURE_MS as u64);
                LeaseError::Retryable { no_eligible: true, message, retry_after: Some(retry_after.map_or(wait, |after| after.min(wait))), broker_transient: false }
            }
            LeaseError::Retryable { no_eligible: true, message, .. } if !request.exclude_accounts.is_empty() => LeaseError::permanent(format!("{message}; {EVERY_ACCOUNT_FAILED}")),
            err => err,
        }
    }

    /// What the broker answered `request` for `node`: the node's lease from
    /// now (at the version it had, where the broker gave the same token
    /// again), or why there is none.
    ///
    /// Where the broker could not be reached to confirm the lease the node
    /// holds, or to lease another in its place (`broker_transient`), and
    /// that lease would still do ([`KEPT_LEAST_MS`] left) and is of the
    /// broker the hub has now, it is handed on as it is for
    /// [`UNCONFIRMED_GRACE_MS`] ([`LeaseTaken::KeptUnconfirmed`]). Never on
    /// a refusal of the accounts (503, any 429 but the key's rate limit), a
    /// spoiled lease, or one of a broker changed since. A refusal of the
    /// lease the node holds ([`Grants::refuse_held`]) ends its window at
    /// once, and it is never handed on again until the broker leases anew.
    pub fn lease_taken(&self, node: &NodeId, request: &LeaseRequest, result: Result<Lease, LeaseError>, now: Millis) -> Result<LeaseTaken, LeaseError> {
        let lease = match result {
            Ok(lease) => lease,
            Err(err) if err.broker_transient() => {
                if self.keep_unconfirmed(node, request, now) {
                    eprintln!("pill-hub: warning: {node}'s Antigravity lease is kept unconfirmed for {}s: {err}", UNCONFIRMED_GRACE_MS / 1_000);
                    return Ok(LeaseTaken::KeptUnconfirmed);
                }
                return Err(err);
            }
            Err(err) => {
                self.refuse_held(node, request);
                return Err(self.refusal(request, err));
            }
        };
        if request.exclude_accounts.contains(&lease.account_id) {
            // Left out only for a sibling's failure a moment ago: asked
            // again once that has passed, never a dead end.
            if request.shared_exclusions.contains(&lease.account_id) {
                return Err(LeaseError::Retryable {
                    retry_after: Some(Duration::from_millis(RECENT_FAILURE_MS as u64)),
                    message: format!("pill-router leased `{}`, an account another turn failed on a moment ago", lease.account_id),
                    no_eligible: false,
                    broker_transient: false,
                });
            }
            return Err(LeaseError::permanent(format!("pill-router leased `{}`, an account this turn already failed on", lease.account_id)));
        }
        let expires_at = lease.check(now)?;
        let key = (node.clone(), "antigravity".to_owned());
        let mut out = lock(&self.out);
        // pill-router changed (switched off, disconnected, another address
        // or key) while the lease was asked for: refused, never kept. Read
        // under `out`, so either this refuses or the lease is in `out` before
        // the change, and the upkeep the change woke takes it back.
        if !self.still_current(&request.source) {
            return Err(stale_lease());
        }
        let before = out.get(&key);
        let same = before.and_then(|sent| sent.leased.as_ref()).is_some_and(|was| was.lease.account_id == lease.account_id && was.lease.access_token == lease.access_token);
        let version = match before {
            Some(sent) if same => sent.version,
            _ => self.next_version(now),
        };
        // Leased for a turn about to run: stamped now, so the upkeep never
        // takes a fresh lease of an idle node back before that turn is on it.
        let leased = Leased {
            model: request.model.clone(),
            session: request.session.clone(),
            expires_at,
            fetched_at: now,
            spoiled: false,
            spoiled_at: None,
            source: request.source,
            lease,
            renew_after: 0,
            renew_failures: 0,
            confirmed_until: now + CONFIRM_FOR_MS,
            short_until: 0,
            refused: false,
        };
        let noted = LedgerEntry { lease: leased.lease.clone(), node: node.clone(), model: leased.model.clone(), session: leased.session.clone(), source: leased.source, fetched_at: now, expires_at };
        self.put_out(&mut out, key, Sent { account: leased.lease.account(), version, last_turn: now, leased: Some(leased) });
        drop(out);
        lock(&self.rehydrate_backoff).remove(node);
        self.note_in_ledger(noted);
        Ok(LeaseTaken::Leased)
    }

    /// Keeps a lease handed to a node by that node and its token's digest,
    /// at most [`LEDGER_MOST`]. Past it, the oldest a node no longer holds
    /// goes first; one a node still holds goes only when every one kept is
    /// held.
    fn note_in_ledger(&self, entry: LedgerEntry) {
        self.note_in_timeline(&entry);
        let digest = TurnGrant::token_digest_of(&entry.lease.access_token);
        // Read before the ledger: `out` is never taken under it.
        let held: HashSet<(NodeId, String)> = lock(&self.out)
            .iter()
            .filter_map(|((node, _), sent)| Some((node.clone(), TurnGrant::token_digest_of(&sent.leased.as_ref()?.lease.access_token))))
            .collect();
        let mut ledger = lock(&self.lease_ledger);
        ledger.insert((entry.node.clone(), digest), entry);
        while ledger.len() > LEDGER_MOST {
            let oldest = |held_too: bool| ledger.iter().filter(|(key, _)| held_too || !held.contains(*key)).min_by_key(|(_, e)| e.fetched_at).map(|(key, _)| key.clone());
            let Some(oldest) = oldest(false).or_else(|| oldest(true)) else { break };
            ledger.remove(&oldest);
        }
    }

    /// A turn of Antigravity on its node's lease: the node's lease as it
    /// is, where it will do; else leased first (the runner leases before
    /// the turn, off its own loop, so this waits on the broker only where
    /// the lease changed in between).
    async fn leased_turn(&self, node: &NodeId, turn: &TurnOf<'_>, source: LeaseSource, now: Millis) -> Result<HarnessGrant, LeaseError> {
        if let Some(request) = self.lease_needed_for_turn(node, turn, source, now) {
            let Some(broker) = self.broker_for(&request.source) else { return Err(LeaseError::permanent("no grant broker is configured")) };
            let result = broker.lease(&request).await;
            self.lease_taken(node, &request, result, now)?;
        }
        let key = (node.clone(), "antigravity".to_owned());
        let mut out = lock(&self.out);
        let Some(sent) = out.get_mut(&key) else { return Err(LeaseError::permanent("the node's lease was taken back")) };
        let Some(leased) = sent.leased.clone() else { return Err(LeaseError::permanent("the node holds no lease")) };
        // Changed since it was leased (and the upkeep has yet to take it
        // back): never handed to a turn.
        if !self.still_current(&leased.source) {
            return Err(stale_lease());
        }
        // One kept though it has little left ([`Leased::short_until`]) is
        // made as it was when leased (its lapse is the lease's own).
        let made_at = if now <= leased.short_until.saturating_add(CONFIRM_SLACK_MS) { leased.fetched_at } else { now };
        let grant = crate::grant_broker::grant_of(&leased.lease, sent.version, made_at)?;
        sent.last_turn = now;
        drop(out);
        if let Some(thread) = turn.thread {
            let handed = TurnLease {
                message: turn.message.map(str::to_owned),
                turn: turn.turn.map(str::to_owned),
                node: node.clone(),
                lease: leased.lease,
                model: leased.model,
                session: leased.session,
                source: leased.source,
                seq: self.next_dispatch_seq(),
            };
            let mut leases = lock(&self.leases);
            // The same message handed again while its turn's end is still to
            // come (a node that reconnected, a hub looking again): what the
            // turn was handed first is what it runs on, and its failure is
            // blamed on that, never on a lease the node moved to since.
            let kept = turn.message.is_some() && leases.get(thread).is_some_and(|was| was.message.as_deref() == turn.message && was.turn.as_deref() == turn.turn);
            if !kept {
                leases.insert(thread.to_owned(), handed);
            }
            drop(leases);
            // A new hand-out: an early report of an earlier turn the runner
            // never took up (stopped, or cut) must not stand for this one's.
            // The same message handed again keeps its own: its end is still
            // to be taken up.
            if !kept {
                self.forget_early(thread);
            }
        }
        Ok(grant)
    }

    /// Whether a node's lease can be handed to a turn that is being handed
    /// it now: as [`Grants::reusable`], with [`LEAST_LEFT_MS`] left enough
    /// and confirmed up to [`CONFIRM_SLACK_MS`] ago. The runner asked
    /// [`Grants::lease_needed`] a moment before; a lease that crossed from
    /// 30 to 29 minutes left, or past its confirmation, in between is still
    /// handed on, never leased again inline. A turn handed its grant with no
    /// look before (a system job's) has a lease confirmed longer ago asked
    /// of the broker first.
    fn usable_now(sent: &Sent, request: &LeaseRequest, now: Millis) -> bool {
        let Some(leased) = &sent.leased else { return false };
        Self::suits(leased, request)
            && (leased.expires_at - now >= LEAST_LEFT_MS || now <= leased.short_until.saturating_add(CONFIRM_SLACK_MS))
            && now <= leased.confirmed_until.saturating_add(CONFIRM_SLACK_MS)
    }

    /// The lease a turn being handed its grant must have fetched first: none
    /// where its node's will do now ([`Grants::usable_now`]); only a
    /// confirmation where the node's would do were it confirmed.
    fn lease_needed_for_turn(&self, node: &NodeId, turn: &TurnOf, source: LeaseSource, now: Millis) -> Option<LeaseRequest> {
        let mut request = self.request_for(node, turn, source, now);
        match lock(&self.out).get(&(node.clone(), "antigravity".to_owned())) {
            Some(sent) if Self::usable_now(sent, &request, now) => None,
            Some(sent) => {
                request.confirm_only = Self::reusable_unconfirmed(sent, &request, now);
                Some(request)
            }
            None => Some(request),
        }
    }

    /// [`Grants::lease_needed`] for a turn already known to run on a lease:
    /// only a confirmation where the node's would do were it confirmed.
    fn lease_needed_on(&self, node: &NodeId, turn: &TurnOf, source: LeaseSource, now: Millis) -> Option<LeaseRequest> {
        let mut request = self.request_for(node, turn, source, now);
        match lock(&self.out).get(&(node.clone(), "antigravity".to_owned())) {
            Some(sent) if Self::reusable(sent, &request, now) => None,
            Some(sent) => {
                request.confirm_only = Self::reusable_unconfirmed(sent, &request, now);
                Some(request)
            }
            None => Some(request),
        }
    }

    /// A turn of `thread`, handed `message`, failed with `error`
    /// ([`Grants::report_failed_turn_with`], with no node, turn or harness
    /// known).
    pub fn report_failed_turn(&self, thread: &str, message: Option<&str>, error: &str, stopped: bool, now: Millis) -> Option<Reported> {
        self.report_failed_turn_with(TurnFailure { thread, message, turn: None, harness: None, node: None, error, stopped, now, grant: None })
    }

    /// A bare system job (`crate::asker`: a title, a summary, a cleanup)
    /// ran on `node` on the leased Antigravity `grant` it was handed, and
    /// its harness said Google's Terms of Service ban: its answer was the
    /// notice whole ([`crate::grant_broker::is_tos_notice`]), or its error
    /// held the notice's words ([`crate::grant_broker::tos_banned`], as a
    /// thread's failed turn is read). Blamed as a thread's turn on a bound
    /// grant is ([`Grants::blame_bound`]): the broker is told
    /// of a ban for a day, the node's lease is let go while it is still
    /// that account's very token, and every thread leaves the account out
    /// a moment; once per job and token. A job has no turn of its own to
    /// try again on another account (its own harness fallbacks are the
    /// asker's), so nothing counts towards one; and the grant is the hub's
    /// own word, not the node's, so it never says the node tells its grants
    /// ([`Grants::note_turn_grant`]). None for anything that is not the
    /// ban, a grant of no broker's lease, or one the hub no longer knows;
    /// and none once the node's lease is another version than the job was
    /// handed. A job may wait on its node, which never writes a grant older
    /// than the one it holds: it then ran on the newer one, and its answer
    /// does not say which.
    pub fn report_banned_job(&self, job: &str, node: &NodeId, grant: &HarnessGrant, said: &str, now: Millis) -> Option<Reported> {
        // The notice whole is read with its whitespace runs made one space,
        // so it is told (and read as the ban) the same way.
        let error = if crate::grant_broker::tos_banned(&said.to_ascii_lowercase()) {
            said.to_owned()
        } else if crate::grant_broker::is_tos_notice(said) {
            said.lines().map(|line| line.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n")
        } else {
            return None;
        };
        let bound = crate::grant_broker::turn_grant_of(grant)?;
        let outcome = crate::grant_broker::outcome_of(&error)?;
        // By version, not account: a node moved away and back holds the
        // same account at a newer one. Before `blame_bound`, which notes the
        // job and token as reported.
        let unmoved = lock(&self.out).get(&(node.clone(), "antigravity".to_owned())).is_some_and(|sent| sent.version == grant.version);
        if !unmoved {
            return None;
        }
        let Bound::Found(blamed) = self.blame_bound(job, None, None, Some(node), &bound, now) else { return None };
        let broker = self.broker_for(&blamed.source)?;
        if blamed.node == *node {
            self.spoil_held(node, &blamed.lease, now);
        }
        let told = self.send_failure(broker, blamed.source, blamed.lease, blamed.model, blamed.session, &outcome, &error, now);
        Some(Reported { rotate: false, banned: outcome.banned, done: when_told(told) })
    }

    /// A turn failed. Where it ran on a leased account, was not stopped, and
    /// the error is a limit, a refused token or Google turning the account
    /// away, the broker is told (bounded, in the background:
    /// [`Reported::done`]), the node's lease is let go if it is still that
    /// account's, and the account is left out of the turn's next leases.
    /// Once per lease. `rotate`: the turn may be tried again at once on
    /// another account; a turn has [`MOST_ROTATIONS`] of those.
    ///
    /// Which lease it ran on:
    ///
    /// - Handed a message: the lease its thread's turn was handed for that
    ///   very message, or none (a stale message never matches). Reported
    ///   even where another thread's failure let the node's lease go
    ///   already: each thread's own turn is its own failure, once.
    /// - Handed none (its node began it on its own, or it was never
    ///   tagged): the lease its thread's turn was handed with no message;
    ///   else the lease its thread was last handed, on that node (an
    ///   Antigravity process keeps the token it started with, so a turn it
    ///   began on its own ran on that), and only while the node still holds
    ///   it unspoiled, unexpired and of a broker the hub still has: the same
    ///   account for a limit or a ban, the same account and token for a
    ///   refused token. Never a lease the node moved to since (another
    ///   thread's failure, or a hub restart that forgot what the thread was
    ///   handed): nothing is reported then. Such a lease is spoiled as it is
    ///   blamed, so a second untagged failure on it is never reported again.
    ///
    /// Where its node says the grant its process ran on (`grant`), that
    /// alone is blamed, as the hub's ledger knows it by its token's digest:
    /// never what the thread was handed, nor what the node holds now. The
    /// node's lease is let go only while it is still that very account and
    /// token: one the node moved to since is left as it is. A grant the hub
    /// does not know (it restarted) is reported to nobody; where the node
    /// holds another lease now, unspoiled, the turn is tried again at once
    /// on it, the account it said left out ([`Grants::rotate_off_unknown`]),
    /// rather than wait out a limit that was never that lease's.
    ///
    /// Never a turn of another harness. The report is sent once within its
    /// bounded time; one the broker did not take (it could not be reached,
    /// or answered 408, 429 or 5xx) is sent again in the background, a
    /// bounded number of times ([`FEEDBACK_RETRY_BACKOFF`]), and its account
    /// left out of every thread's leases meanwhile (a limit or a ban).
    ///
    /// Google refusing the turn's request with a passing `400
    /// INVALID_ARGUMENT` ([`crate::grant_broker::invalid_argument`]; B96
    /// follow-up 9), wherever in the turn it came (on its first chunk or
    /// mid-turn, after tool calls or thinking), is reported as
    /// `invalid_argument`, with the model the thread was handed the lease
    /// for and the thread's own session on its node
    /// ([`Grants::report_invalid_argument`]), and nothing more: the router
    /// sets the account aside only once two sessions say so, so one
    /// thread's refusal alone never does; here the node's lease is kept,
    /// the account is left out of no lease, and the turn is not tried again
    /// on another account (it runs again on a fresh process, as any passing
    /// fault).
    ///
    /// A failure told to the broker already as its end was read off the wire
    /// ([`Grants::report_bound_failure_early`]) is accounted for here as any
    /// other, with no second report: [`Reported::done`] waits on the first.
    /// One the broker never took, every try over, is told anew here.
    ///
    /// Only against a lease it is known to have run on (the grant its node
    /// says, or the one handed for its message): never one blamed by
    /// guess, which spoils the node's lease, nor one the hub no longer
    /// knows. Not reported where the turn's hand-out names no model.
    ///
    /// An account that does not offer the turn's model
    /// ([`crate::grant_broker::model_not_advertised`]) is blamed the same
    /// way, but nobody is told: the broker has no word for it, and no other
    /// thread leaves the account out, as it still serves its other models.
    /// The node's lease is let go, the account is never leased again for the
    /// turn (a wake of its limits' watch included), and the turn is tried
    /// again on another account, within the same [`MOST_ROTATIONS`], on the
    /// same model: never another.
    pub fn report_failed_turn_with(&self, failure: TurnFailure<'_>) -> Option<Reported> {
        let TurnFailure { thread, message, turn, harness, node, error, stopped, now, grant } = failure;
        if let (Some(node), Some(grant)) = (node, grant) {
            self.note_turn_grant(node, grant);
        }
        if stopped || harness.is_some_and(|h| harness_id(h) != "antigravity") {
            return None;
        }
        let fault = match crate::grant_broker::outcome_of(error) {
            Some(outcome) => LeaseFault::Feedback(outcome),
            None if crate::grant_broker::model_not_advertised(error) => LeaseFault::Unadvertised,
            None if crate::grant_broker::invalid_argument(error) => return self.report_invalid_argument(thread, message, turn, node, grant, error, now),
            None => return None,
        };
        let message = message.map(str::trim).filter(|m| !m.is_empty());
        // A node that says the grant each turn ran on said none: its
        // process's sign-in moved while it started (R1), or it is that
        // process's next turn, still Busy (M3), and the node would not vouch
        // for the account either ran on. It may well have run on a lease of
        // the hub's, just not one the hub can name: nothing is reported, no
        // lease let go, no account left out of other threads' leases
        // ([`Grants::unvouched_failure`]).
        if grant.is_none() && node.is_some_and(|node| self.node_reports_grants(node)) {
            return self.unvouched_failure(thread, message, turn, node?, fault, now, error);
        }
        let (blamed, spoiled) = match (grant, message) {
            (Some(grant), _) => match self.blame_bound(thread, message, turn, node, grant, now) {
                Bound::Found(blamed) => (*blamed, false),
                Bound::Again => return None,
                Bound::Unknown => return self.rotate_off_unknown(thread, message, turn, node, grant, fault, now, error),
            },
            (None, Some(message)) => {
                let mut leases = lock(&self.leases);
                if leases.get(thread)?.message.as_deref() != Some(message) {
                    return None;
                }
                (Blamed::from(leases.remove(thread)?), false)
            }
            (None, None) => self.blame_untagged(thread, turn, harness, node, now)?,
        };
        // Its broker, while it is still the one the hub has: a lease of a
        // pill-router changed since is let go and never reported to the new
        // one (the upkeep takes it back from the node).
        let broker = self.broker_for(&blamed.source)?;
        // The node's lease, still that account's token, on the node the turn
        // ran on: let go.
        if !spoiled && node.is_none_or(|node| *node == blamed.node) {
            self.spoil_held(&blamed.node, &blamed.lease, now);
        }
        let rotate = self.note_failed(thread, blamed.turn.clone(), &blamed.lease.account_id, fault, true, error, now);
        let outcome = match fault {
            LeaseFault::Feedback(outcome) => outcome,
            LeaseFault::Unadvertised => {
                eprintln!("pill-hub: thread {thread}'s Antigravity turn ran on `{}`, which does not offer its model: not reported, and never leased again for the turn", blamed.lease.account_id);
                return Some(Reported { rotate, banned: false, done: tokio::spawn(async {}) });
            }
        };
        // Told already, as its end was read off the wire: no second report,
        // and the account was left out from then on. Not where the broker
        // never took it and every try is over: told anew.
        let early = grant.and_then(|grant| self.take_early(thread, &grant.token_digest, &outcome));
        let told = match early {
            Some(early) => early.done_rx,
            None => self.send_failure(broker, blamed.source, blamed.lease, blamed.model, blamed.session, &outcome, error, now),
        };
        Some(Reported { rotate, banned: outcome.banned, done: when_told(told) })
    }

    /// A turn of `thread` (`turn`, as the record names it) failed on
    /// `account`: left out of the turn's next leases as `fault` says, and one
    /// of its tries on another account counted. Not `vouched` where the hub
    /// cannot say the turn ran on that account: left out only as a limited
    /// one is, never for good. Whether the turn may be tried again at once.
    #[allow(clippy::too_many_arguments)]
    fn note_failed(&self, thread: &str, turn: Option<String>, account: &str, fault: LeaseFault, vouched: bool, error: &str, now: Millis) -> bool {
        let mut failed = lock(&self.failed);
        let entry = failed.entry(thread.to_owned()).or_default();
        if entry.turn != turn {
            *entry = Failed { turn, ..Failed::default() };
        }
        entry.at = now;
        let said = || error.chars().take(2_000).collect::<String>();
        if fault.limit() {
            entry.limit = Some(TurnLimit { reason: said(), at: now });
        }
        if matches!(fault, LeaseFault::Unadvertised) {
            entry.unadvertised = Some(said());
        }
        let list = match fault {
            LeaseFault::Unadvertised if vouched => &mut entry.unadvertised_accounts,
            _ if vouched && fault.banned() => &mut entry.banned,
            _ => &mut entry.limited,
        };
        if !list.iter().any(|left_out| left_out == account) {
            list.push(account.to_owned());
        }
        entry.rotations += 1;
        entry.rotations <= MOST_ROTATIONS
    }

    /// A turn's end just read off `node`'s wire says it failed with `error`
    /// on the leased `grant`, read by its caller as `outcome`
    /// ([`crate::grant_broker::outcome_of`]): its broker is told at once, before the end is
    /// written or the runner hears of it (which, behind a busy runner, took
    /// up to a minute, the spent account leased to other turns meanwhile).
    /// The node's lease is let go where it is still that very account and
    /// token, and, for a limit or a ban, the account is left out of every
    /// thread's leases. Never waits. Whether a report was sent: none where
    /// the same failure was told already and the runner has yet to take it
    /// up, though the lease is let go and the account left out afresh (its
    /// node may have been handed that token again since); one the broker
    /// never took, every try over, is told anew.
    ///
    /// Called with every thread's transcript held
    /// ([`crate::transcripts::Transcripts::take_claiming`]), so `error` is
    /// never read here for what it means: that may take most of a second of
    /// a long one.
    ///
    /// Only what is not the turn's own: its tries on other accounts, what
    /// its thread was handed and whether it was reported stay the runner's
    /// ([`Grants::report_failed_turn_with`]), which takes the report up and
    /// sends no other. A request Google refused (`invalid_argument`) is the
    /// runner's alone, as is a grant the hub does not know.
    pub fn report_bound_failure_early(&self, thread: &str, node: &NodeId, grant: &TurnGrant, error: &str, outcome: crate::grant_broker::Outcome, now: Millis) -> bool {
        self.note_turn_grant(node, grant);
        if !self.leases_antigravity() || !pill_proto::wire::is_leased_account(&grant.account) {
            return false;
        }
        let Some(entry) = self.lookup_bound(Some(node), grant, now) else { return false };
        let Some(broker) = self.broker_for(&entry.source) else { return false };
        let key = (thread.to_owned(), grant.token_digest.clone(), FeedbackKind::of(&outcome));
        let Some(done) = self.reserve_early(key, now) else {
            if entry.node == *node {
                self.spoil_held(node, &entry.lease, now);
            }
            if outcome.outcome != "unauthorized" {
                self.note_recent_failed(entry.source, &entry.lease.account_id, now + crate::grant_broker::FEEDBACK_WITHIN.as_millis() as Millis + RECENT_FAILURE_MS);
            }
            return false;
        };
        // The model its thread was handed that token for, read and left as
        // it is: another thread's turn on the node may have had it leased
        // for another model since.
        let own_model = lock(&self.leases)
            .get(thread)
            .filter(|handed| handed.node == entry.node && TurnGrant::token_digest_of(&handed.lease.access_token) == grant.token_digest)
            .and_then(|handed| handed.model.clone());
        if entry.node == *node {
            self.spoil_held(node, &entry.lease, now);
        }
        self.send_failure_telling(done, broker, entry.source, entry.lease, own_model.or(entry.model), entry.session, &outcome, error, now);
        true
    }

    /// Takes the place of the early report of `key`, about to be sent: looked
    /// for and put in under one lock, so that of two calls at once one alone
    /// sends it. What its sending is told through; none where one stands
    /// already (one the broker never took, every try over, does not). Let go
    /// unsent, it reads as never taken ([`EarlyReport::delivery`]).
    ///
    /// Lets `early_reported` go before its caller takes any other lock.
    fn reserve_early(&self, key: EarlyKey, now: Millis) -> Option<tokio::sync::watch::Sender<Delivery>> {
        let mut early = lock(&self.early_reported);
        if early.get(&key).is_some_and(|told| told.delivery() != Delivery::Exhausted) {
            return None;
        }
        let (done, done_rx) = tokio::sync::watch::channel(Delivery::Sending);
        early.insert(key, EarlyReport { at: now, done_rx });
        while early.len() > LEDGER_MOST {
            let Some(oldest) = early.iter().min_by_key(|(_, report)| report.at).map(|(key, _)| key.clone()) else { break };
            early.remove(&oldest);
        }
        Some(done)
    }

    /// The early report of `thread`'s failure on the token of `digest`,
    /// taken up. An error that names the time its quota resets is read as
    /// `quota_exhausted` or, nearer that time, as `rate_limited`: a quota told
    /// early is the same failure, however late the runner reads it. Never the
    /// other way: a passing limit says less than a quota run out
    /// ([`FeedbackKind::superseded_by`]), which the broker is still to be
    /// told of. A ban is only ever a ban's. One the broker never took, every
    /// try over, stands for nothing: it is let go, and a passing limit takes
    /// up the quota's where that one still stands.
    fn take_early(&self, thread: &str, digest: &str, outcome: &crate::grant_broker::Outcome) -> Option<EarlyReport> {
        let kind = FeedbackKind::of(outcome);
        let stronger_limit = match kind {
            FeedbackKind::RateLimited => Some(FeedbackKind::QuotaExhausted),
            FeedbackKind::QuotaExhausted | FeedbackKind::Banned | FeedbackKind::Unauthorized | FeedbackKind::ValidationRequired | FeedbackKind::InvalidArgument => None,
        };
        let mut early = lock(&self.early_reported);
        [Some(kind), stronger_limit].into_iter().flatten().find_map(|kind| early.remove(&(thread.to_owned(), digest.to_owned(), kind)).filter(|early| early.delivery() != Delivery::Exhausted))
    }

    /// Lets go of `thread`'s early reports the runner never took up.
    fn forget_early(&self, thread: &str) {
        lock(&self.early_reported).retain(|(t, _, _), _| t != thread);
    }

    /// Leaves `account_id` of `source` out of every thread's leases until
    /// `until`, or for longer where it already is.
    fn note_recent_failed(&self, source: LeaseSource, account_id: &str, until: Millis) {
        leave_out(&self.recent_failed, (source, account_id.to_owned()), until);
    }

    /// Spoils `node`'s lease, where it is still `lease`'s very account and
    /// token. One spoiled already keeps the moment it first was: the runner
    /// taking up, a minute late, what was told early never starts the
    /// upkeep's grace ([`spoiled_due`]) again.
    fn spoil_held(&self, node: &NodeId, lease: &Lease, now: Millis) {
        if let Some(leased) = lock(&self.out).get_mut(&(node.clone(), "antigravity".to_owned())).and_then(|sent| sent.leased.as_mut()) {
            if leased.lease.account_id == lease.account_id && leased.lease.access_token == lease.access_token {
                if leased.spoiled {
                    leased.spoiled_at.get_or_insert(now);
                } else {
                    leased.spoiled = true;
                    leased.spoiled_at = Some(now);
                }
            }
        }
    }

    /// Tells `broker` of a turn that failed with `error` on `lease`, in the
    /// background, and how far that has come ([`Delivery`]). One the broker
    /// did not take is sent again ([`FeedbackQueue::send_again`]).
    #[allow(clippy::too_many_arguments)]
    fn send_failure(&self, broker: Arc<Broker>, source: LeaseSource, lease: Lease, model: Option<String>, session: String, outcome: &crate::grant_broker::Outcome, error: &str, now: Millis) -> tokio::sync::watch::Receiver<Delivery> {
        let (done, done_rx) = tokio::sync::watch::channel(Delivery::Sending);
        self.send_failure_telling(done, broker, source, lease, model, session, outcome, error, now);
        done_rx
    }

    /// [`Grants::send_failure`], saying how far it has come through `done`.
    #[allow(clippy::too_many_arguments)]
    fn send_failure_telling(&self, done: tokio::sync::watch::Sender<Delivery>, broker: Arc<Broker>, source: LeaseSource, lease: Lease, model: Option<String>, session: String, outcome: &crate::grant_broker::Outcome, error: &str, now: Millis) {
        // A limit or a ban: every thread on this broker leaves the account
        // out while the report is on its way and a moment after, so a
        // sibling turn leasing meanwhile is never handed it back. A refused
        // token is only renewed by the broker: not left out.
        let left_out = outcome.outcome != "unauthorized";
        if left_out {
            self.note_recent_failed(source, &lease.account_id, now + crate::grant_broker::FEEDBACK_WITHIN.as_millis() as Millis + RECENT_FAILURE_MS);
        }
        // A limit (never a ban, a refused token or a verification): what
        // its error says of the quota goes beside it, never the token.
        let quota = match (outcome.outcome, outcome.banned) {
            ("rate_limited" | "quota_exhausted", false) => QuotaInfo::of_error(error, Some(&lease.access_token)),
            _ => QuotaInfo::default(),
        };
        let report = FeedbackReport {
            broker,
            account_id: lease.account_id,
            access_token: lease.access_token,
            model,
            session,
            outcome: outcome.outcome,
            retry_after_secs: outcome.retry_after_secs,
            // Never a link's query (the verification banner's one-time
            // sign-in token): cut here as well as by the broker.
            reason: crate::grant_broker::sanitize_feedback_reason(error),
            source,
            kind: FeedbackKind::of(outcome),
            seq: self.next_dispatch_seq(),
            quota,
        };
        let (queue, slot, recent) = (self.feedback.clone(), self.slot.clone(), self.recent_failed.clone());
        tokio::spawn(async move {
            match report.send().await {
                Ok(()) => {
                    queue.ack(&report);
                    let _ = done.send(Delivery::Settled);
                }
                Err(FeedbackError::Permanent(_)) => {
                    let _ = done.send(Delivery::Settled);
                }
                Err(FeedbackError::Retryable(_)) => {
                    // Sent again in a while: the account stays left out until
                    // the last of those could be in, and a moment after.
                    if left_out {
                        let window = crate::grant_broker::FEEDBACK_WITHIN + queue.window(report.broker.feedback_within());
                        leave_out(&recent, report.key(), now + window.as_millis() as Millis + RECENT_FAILURE_MS);
                    }
                    let _ = done.send(Delivery::Retrying);
                    FeedbackQueue::send_again(queue, slot, report, Some(done));
                }
            }
        });
    }

    /// Google refused a turn's request with a passing `400 INVALID_ARGUMENT`,
    /// anywhere in the turn ([`Grants::report_failed_turn_with`]): reported as
    /// `invalid_argument` against the lease it is known to have run on, and
    /// nothing else done. One the broker did not take is sent again as any
    /// other ([`FeedbackQueue::send_again`]).
    ///
    /// Its model and node are the thread's own hand-out for the turn, never
    /// the ledger's: the router hands one token to every session on an
    /// account, so the ledger's entry for it is whichever model its node was
    /// handed it for last. Only where the thread's hand-out is not to be
    /// had does the ledger say, and then only for the turn's own node: one
    /// of another node's proves nothing of this turn, and nothing is
    /// reported. A node that says the grant each turn ran on and said none
    /// for this one vouches for no account: nothing is reported either. Its
    /// session is the thread's own on that node
    /// ([`invalid_argument_session`]): the router sets an account aside for
    /// a model once two sessions say so, and one per node would let a hub
    /// of one node never say so twice.
    #[allow(clippy::too_many_arguments)]
    fn report_invalid_argument(&self, thread: &str, message: Option<&str>, turn: Option<&str>, node: Option<&NodeId>, grant: Option<&TurnGrant>, error: &str, now: Millis) -> Option<Reported> {
        let message = message.map(str::trim).filter(|m| !m.is_empty());
        let blamed = match (grant, message) {
            (Some(grant), _) => match self.blame_bound(thread, message, turn, node, grant, now) {
                Bound::Found(blamed) => *blamed,
                Bound::Again | Bound::Unknown => return None,
            },
            // A node that says the grant each turn ran on said none: it
            // would not vouch for the account the turn ran on, so its
            // hand-out is never blamed ([`Grants::unvouched_failure`]).
            (None, Some(_)) if node.is_some_and(|node| self.node_reports_grants(node)) => return None,
            (None, Some(message)) => {
                let mut leases = lock(&self.leases);
                if leases.get(thread)?.message.as_deref() != Some(message) {
                    return None;
                }
                Blamed::from(leases.remove(thread)?)
            }
            (None, None) => return None,
        };
        let (ran_on, model) = match &blamed.handed {
            // Handed for another node than it ran on: not this turn's.
            Some(handed) if node.is_some_and(|node| *node != handed.node) => return None,
            Some(handed) => (handed.node.clone(), handed.model.clone()),
            None if node == Some(&blamed.node) => (blamed.node.clone(), blamed.model.clone()),
            None => return None,
        };
        let model = model.as_deref().map(str::trim).filter(|m| !m.is_empty())?.to_owned();
        let broker = self.broker_for(&blamed.source)?;
        let outcome = crate::grant_broker::Outcome::INVALID_ARGUMENT;
        let report = FeedbackReport {
            broker,
            account_id: blamed.lease.account_id,
            access_token: blamed.lease.access_token,
            model: Some(model),
            session: invalid_argument_session(ran_on.as_str(), thread),
            outcome: outcome.outcome,
            retry_after_secs: None,
            reason: crate::grant_broker::sanitize_feedback_reason(error),
            source: blamed.source,
            kind: FeedbackKind::of(&outcome),
            seq: self.next_dispatch_seq(),
            quota: QuotaInfo::default(),
        };
        let (queue, slot) = (self.feedback.clone(), self.slot.clone());
        let done = tokio::spawn(async move {
            match report.send().await {
                Ok(()) => queue.ack(&report),
                Err(FeedbackError::Permanent(_)) => {}
                Err(FeedbackError::Retryable(_)) => FeedbackQueue::send_again(queue, slot, report, None),
            }
        });
        Some(Reported { rotate: false, banned: false, done })
    }

    /// The lease a failed turn handed no message ran on, as
    /// [`Grants::report_failed_turn_with`] reads it, and whether it was
    /// spoiled in being blamed.
    fn blame_untagged(&self, thread: &str, turn: Option<&str>, harness: Option<&str>, node: Option<&NodeId>, now: Millis) -> Option<(Blamed, bool)> {
        // Its thread's turn was handed a lease with no message.
        {
            let mut leases = lock(&self.leases);
            if leases.get(thread).is_some_and(|handed| handed.message.is_none() && node.is_none_or(|node| *node == handed.node)) {
                return leases.remove(thread).map(|handed| (Blamed::from(handed), false));
            }
        }
        // Else the lease its thread was last handed: the token its process
        // started with. None known (a hub restart forgot it): nothing.
        let handed = lock(&self.leases).get(thread).cloned()?;
        match node {
            // Antigravity on the node it was handed that lease on.
            Some(node) if harness.is_some_and(|h| harness_id(h) == "antigravity") && handed.node == *node => {}
            Some(_) => return None,
            // No node known: only for the same turn.
            None => {
                if let (Some(turn), Some(was)) = (turn, handed.turn.as_deref()) {
                    if turn != was {
                        return None;
                    }
                }
            }
        }
        // The node's lease, only while it is still that account's very token,
        // whatever the failure: never one it moved to since, nor a token of
        // the same account renewed since (the process kept the one it
        // started with, and a failure of that says nothing of the new one).
        let leased = self.spoil_live(&handed.node, now, |leased| leased.lease.account_id == handed.lease.account_id && leased.lease.access_token == handed.lease.access_token)?;
        let mut leases = lock(&self.leases);
        if leases.get(thread).is_some_and(|now_handed| now_handed.seq == handed.seq) {
            leases.remove(thread);
        }
        let own = Handed { node: handed.node.clone(), model: handed.model.clone() };
        let blamed = Blamed { node: handed.node, lease: leased.lease, model: leased.model, session: leased.session, source: leased.source, turn: turn.map(str::to_owned).or(handed.turn), handed: Some(own) };
        Some((blamed, true))
    }

    /// The lease a turn on `node` says it ran on (`grant`), of a broker the
    /// hub still has: as the ledger knows it for that very node; else as the
    /// node holds it, that account and token, unlapsed (the ledger let it go
    /// past [`LEDGER_MOST`]); else as another node was handed it last, whose
    /// entry it then is. With no node known, as any was handed it last.
    fn lookup_bound(&self, node: Option<&NodeId>, grant: &TurnGrant, now: Millis) -> Option<LedgerEntry> {
        if let Some(node) = node {
            let own = lock(&self.lease_ledger).get(&(node.clone(), grant.token_digest.clone())).cloned();
            let own = own.filter(|entry| entry.lease.account() == grant.account && self.still_current(&entry.source));
            if let Some(own) = own.or_else(|| self.held_exactly(node, grant, now)) {
                return Some(own);
            }
        }
        let shared: Vec<LedgerEntry> =
            lock(&self.lease_ledger).iter().filter(|((_, digest), entry)| *digest == grant.token_digest && entry.lease.account() == grant.account).map(|(_, entry)| entry.clone()).collect();
        shared.into_iter().filter(|entry| self.still_current(&entry.source)).max_by_key(|entry| entry.fetched_at)
    }

    /// The lease a failed turn says it ran on (`grant`), as
    /// [`Grants::lookup_bound`] finds it; reported once per thread, message
    /// (or turn) and token. What its thread was handed for that message, or
    /// on that token, is accounted for with it, and says the model where it
    /// was handed on the lease's node: the ledger's is that of whichever
    /// thread's turn there leased the token last.
    fn blame_bound(&self, thread: &str, message: Option<&str>, turn: Option<&str>, node: Option<&NodeId>, grant: &TurnGrant, now: Millis) -> Bound {
        let Some(entry) = self.lookup_bound(node, grant, now) else { return Bound::Unknown };
        if !self.first_bound_report(thread, message.or(turn), &grant.token_digest, now) {
            return Bound::Again;
        }
        let handed = {
            let mut leases = lock(&self.leases);
            let accounted = leases.get(thread).is_some_and(|handed| (message.is_some() && handed.message.as_deref() == message) || TurnGrant::token_digest_of(&handed.lease.access_token) == grant.token_digest);
            if accounted { leases.remove(thread) } else { None }
        };
        let (handed_turn, handed) = match handed {
            Some(handed) => (handed.turn, Some(Handed { node: handed.node, model: handed.model })),
            None => (None, None),
        };
        let own_model = handed.as_ref().filter(|handed| handed.node == entry.node).and_then(|handed| handed.model.clone());
        Bound::Found(Box::new(Blamed { node: entry.node, lease: entry.lease, model: own_model.or(entry.model), session: entry.session, source: entry.source, turn: turn.map(str::to_owned).or(handed_turn), handed }))
    }

    /// `node`'s lease, as a ledger entry, where it is `grant`'s very account
    /// and token, has not lapsed and is of a broker the hub still has.
    fn held_exactly(&self, node: &NodeId, grant: &TurnGrant, now: Millis) -> Option<LedgerEntry> {
        let out = lock(&self.out);
        let leased = out.get(&(node.clone(), "antigravity".to_owned()))?.leased.as_ref()?;
        let exact = leased.lease.account() == grant.account && TurnGrant::token_digest_of(&leased.lease.access_token) == grant.token_digest;
        (exact && leased.expires_at > now && self.still_current(&leased.source)).then(|| LedgerEntry {
            lease: leased.lease.clone(),
            node: node.clone(),
            model: leased.model.clone(),
            session: leased.session.clone(),
            source: leased.source,
            fetched_at: leased.fetched_at,
            expires_at: leased.expires_at,
        })
    }

    /// Whether a failed turn of `thread` for `message` (or its turn) on the
    /// token of `digest` is reported for the first time: noted, so a second
    /// end of it is not. At most [`LEDGER_MOST`] remembered.
    fn first_bound_report(&self, thread: &str, message: Option<&str>, digest: &str, now: Millis) -> bool {
        let key = (thread.to_owned(), message.unwrap_or_default().to_owned(), digest.to_owned());
        let mut seen = lock(&self.bound_reported);
        if seen.contains_key(&key) {
            return false;
        }
        seen.insert(key, now);
        while seen.len() > LEDGER_MOST {
            let Some(oldest) = seen.iter().min_by_key(|(_, at)| **at).map(|(k, _)| k.clone()) else { break };
            seen.remove(&oldest);
        }
        true
    }

    /// A failed turn says it ran on a grant the hub does not know (it
    /// restarted since, or the lease is long gone), and that its node does
    /// not hold as it is ([`Grants::blame_bound`]). Nobody is told: the hub
    /// has no token of it to report. The node's lease now, whatever it is
    /// (none, spoiled, lapsed, or another account's), is never let go for
    /// it. The turn is tried again at once (bounded by [`MOST_ROTATIONS`]),
    /// the account it said left out of its next leases (never leased again
    /// for the turn where Google turned it away or it does not offer the
    /// turn's model), so its next lease is the node's healthy one or a fresh
    /// one, never a wait on a limit that was never that lease's; its node,
    /// starting it on a grant it was not started on, starts its process
    /// again. Nothing where no node is known or no broker is configured to
    /// lease from, nor for a second end of the same turn.
    #[allow(clippy::too_many_arguments)]
    fn rotate_off_unknown(&self, thread: &str, message: Option<&str>, turn: Option<&str>, node: Option<&NodeId>, grant: &TurnGrant, fault: LeaseFault, now: Millis, error: &str) -> Option<Reported> {
        node?;
        if !self.leases_antigravity() || !self.first_bound_report(thread, message.or(turn), &grant.token_digest, now) {
            return None;
        }
        // What the thread was handed for that message, or on that token, is
        // accounted for: never blamed later in its stead.
        {
            let mut leases = lock(&self.leases);
            if leases.get(thread).is_some_and(|handed| (message.is_some() && handed.message.as_deref() == message) || TurnGrant::token_digest_of(&handed.lease.access_token) == grant.token_digest) {
                leases.remove(thread);
            }
        }
        let account = grant.account.strip_prefix(LEASED_ACCOUNT_PREFIX).unwrap_or(&grant.account);
        eprintln!("pill-hub: a failed Antigravity turn ran on `{}`, a lease this hub no longer knows: not reported, the node's lease left as it is; the turn is tried again with that account left out", grant.account);
        let rotate = self.note_failed(thread, turn.map(str::to_owned), account, fault, true, error, now);
        Some(Reported { rotate, banned: fault.banned(), done: tokio::spawn(async {}) })
    }

    /// A failed turn its node (one that says the grant each turn ran on)
    /// said no grant for ([`Grants::report_failed_turn_with`]): never
    /// reported, no lease spoiled, nothing left out of every thread's leases.
    ///
    /// - Handed a lease for that very message on that node: the hub did
    ///   lease the turn, so it is a leased failure all the same. What it was
    ///   handed is accounted for (once: a second end of it finds nothing),
    ///   and the turn is tried again at once, the handed account left out of
    ///   that turn's next leases alone, bounded by [`MOST_ROTATIONS`] as
    ///   [`Grants::rotate_off_unknown`] is. Never None here: the runner would
    ///   take it for a turn on no lease, hold it for the limit's whole wait
    ///   and, on the environment's broker, limit its model for everyone.
    /// - Handed no message (its process began the turn itself, M3) while
    ///   its thread holds a lease handed on that node: a leased failure too,
    ///   but never tried again at once, which would only loop on a process
    ///   that would not say what it runs on. Nothing is accounted for.
    /// - Else nothing says it ran on a lease: None, as for a turn on its own
    ///   sign-in or an API.
    #[allow(clippy::too_many_arguments)]
    fn unvouched_failure(&self, thread: &str, message: Option<&str>, turn: Option<&str>, node: &NodeId, fault: LeaseFault, now: Millis, error: &str) -> Option<Reported> {
        let noop = || tokio::spawn(async {});
        let Some(message) = message else {
            let handed = lock(&self.leases).get(thread).is_some_and(|handed| handed.node == *node);
            return handed.then(|| Reported { rotate: false, banned: fault.banned(), done: noop() });
        };
        let handed = {
            let mut leases = lock(&self.leases);
            if !leases.get(thread).is_some_and(|handed| handed.message.as_deref() == Some(message) && handed.node == *node) {
                return None;
            }
            leases.remove(thread)?
        };
        eprintln!("pill-hub: a failed Antigravity turn of thread {thread} came with no grant from a node that says its grants: not reported, the node's lease left as it is; the turn is tried again with the account it was handed left out");
        // Left out as limited, never as banned (nor as not offering the
        // model): the hub cannot say the failure was that account's, so it
        // may be leased again once the turn's tries at once are spent.
        let turn = handed.turn.or_else(|| turn.map(str::to_owned));
        let rotate = self.note_failed(thread, turn, &handed.lease.account_id, fault, false, error, now);
        Some(Reported { rotate, banned: fault.banned(), done: noop() })
    }

    /// `node`'s lease, spoiled now, where it was not yet, has not lapsed,
    /// is of a broker the hub still has, and is the one `which` wants.
    fn spoil_live(&self, node: &NodeId, now: Millis, which: impl Fn(&Leased) -> bool) -> Option<Leased> {
        let mut out = lock(&self.out);
        let leased = out.get_mut(&(node.clone(), "antigravity".to_owned()))?.leased.as_mut()?;
        if leased.spoiled || leased.expires_at <= now || !which(leased) || !self.still_current(&leased.source) {
            return None;
        }
        leased.spoiled = true;
        leased.spoiled_at = Some(now);
        Some(leased.clone())
    }

    /// The limit `thread`'s current turn last stopped at on a leased
    /// account, where it stopped at one.
    pub fn turn_limit(&self, thread: &str) -> Option<TurnLimit> {
        lock(&self.failed).get(thread).and_then(|failed| failed.limit.clone())
    }

    /// What the last account said that does not offer the model of
    /// `thread`'s current turn, where the turn failed on one
    /// ([`crate::grant_broker::model_not_advertised`]). No limit: nothing
    /// waits for it to pass.
    pub fn turn_unadvertised(&self, thread: &str) -> Option<String> {
        lock(&self.failed).get(thread).and_then(|failed| failed.unadvertised.clone())
    }

    /// A usage-limit watch saw capacity again and wakes or resumes `thread`:
    /// the accounts its turn was limited on are no longer left out, and its
    /// tries on other accounts start over, so its next lease may be the
    /// node's healthy one. The accounts Google turned away, and those that do
    /// not offer the turn's model, stay left out for the turn, and the limit
    /// it stopped at is kept: a woken turn that still finds no account to
    /// lease fails as at a limit, and is watched again. The shared moment
    /// every thread leaves a just-failed account out is left as it is. What
    /// is kept of the turn goes once nothing is left of it. How many
    /// accounts were let back in.
    pub fn clear_limited_for_wake(&self, thread: &str) -> usize {
        let mut failed = lock(&self.failed);
        let Some(entry) = failed.get_mut(thread) else { return 0 };
        let cleared = entry.limited.iter().filter(|account| !entry.banned.contains(account) && !entry.unadvertised_accounts.contains(account)).count();
        entry.limited.clear();
        entry.rotations = 0;
        if entry.banned.is_empty() && entry.unadvertised_accounts.is_empty() && entry.limit.is_none() && entry.unadvertised.is_none() {
            failed.remove(thread);
        }
        cleared
    }

    /// A thread was archived or removed: what was kept of its turns goes.
    pub fn forget_thread(&self, thread: &str) {
        lock(&self.leases).remove(thread);
        lock(&self.failed).remove(thread);
        self.forget_early(thread);
    }

    /// The routing or the accounts changed (`harness.set_auth`,
    /// `account.remove`, a sign-out): the grants out are looked at now, not
    /// at the next minute.
    pub fn sweep_now(&self) {
        self.sweep.notify_one();
    }

    /// `node` is welcomed again (called before it shows connected), on
    /// `version` (its hello's): what it was told was taken back while it
    /// was away may never have reached it, so its next turn off a grant
    /// takes it back once more. Whether it says the grant each turn ran on is
    /// kept only while it comes back on the same version: on another (an
    /// update, or one back to before it said them) it is learnt again.
    pub fn node_welcomed(&self, node: &NodeId, version: &str) {
        lock(&self.taken_back).retain(|(n, _)| n != node);
        lock(&self.rehydrate_backoff).remove(node);
        let mut reporting = lock(&self.reports_grants);
        let known = reporting.entry(node.clone()).or_default();
        if known.version != version {
            *known = GrantReporting { version: version.to_owned(), reports: false };
        }
    }

    /// `node` said a turn ran on `grant` (at its end, or with its failure):
    /// a leased one says the node tells the grant of each turn it can vouch
    /// for, so a failed turn it says none for is never blamed on what its
    /// thread was handed, though it may well have run on a lease of the
    /// hub's ([`Grants::unvouched_failure`]). A key minted for Muse Code
    /// says nothing of Antigravity's leases.
    pub fn note_turn_grant(&self, node: &NodeId, grant: &TurnGrant) {
        if pill_proto::wire::is_leased_account(&grant.account) {
            lock(&self.reports_grants).entry(node.clone()).or_default().reports = true;
        }
    }

    /// Whether `node` says the leased grant each turn ran on
    /// ([`Grants::note_turn_grant`]), on the version it was last welcomed on.
    pub fn node_reports_grants(&self, node: &NodeId) -> bool {
        lock(&self.reports_grants).get(node).is_some_and(|known| known.reports)
    }

    /// What taking back every grant `node` may hold would send, without
    /// changing anything yet: for a cloud thread sandbox about to sleep,
    /// whose disk would otherwise keep them in its snapshot. Each harness
    /// granted there and still out is taken back one version past the one
    /// out; every other account harness is taken back too, of any account
    /// (version 0): a grant written before the hub last started is not
    /// remembered here, and a node holding nothing of a harness passes such
    /// a frame over. In the harnesses' order.
    ///
    /// Nothing is forgotten as out until the node is known to have taken
    /// them ([`Grants::confirm_revoked`]). From now until the caller says
    /// the take-back ended ([`Grants::revoke_ended`]), however it ended, no
    /// lease is leased for the node as it says it holds work: marked under
    /// `out` as what is out is read, so such a lease is either out now, and
    /// in the plan, or never put out behind it.
    pub fn plan_revoke_node(&self, node: &NodeId) -> RevokePlan {
        let out: std::collections::BTreeMap<String, (String, u64, Millis)> = {
            let out = lock(&self.out);
            *lock(&self.revoking).entry(node.clone()).or_default() += 1;
            out.iter()
                .filter(|((n, _), _)| n == node)
                .map(|((_, harness), sent)| (harness.clone(), (sent.account.clone(), sent.version, sent.last_turn)))
                .collect()
        };
        let mut harnesses: std::collections::BTreeSet<String> = out.keys().cloned().collect();
        harnesses.extend(pill_proto::api::ACCOUNT_HARNESSES.iter().filter(|kind| kind.account.is_some()).map(|kind| harness_id(kind.harness)));
        let mut plan = RevokePlan::default();
        for harness in harnesses {
            let grant = match out.get(&harness) {
                Some((account, version, last_turn)) => {
                    plan.out.push((harness.clone(), *version, *last_turn));
                    revoked(&harness, account, version + 1)
                }
                None => revoked(&harness, "", 0),
            };
            plan.frames.push(HubFrame::Grant(grant));
        }
        plan
    }

    /// The node took every frame of `plan` (they were sent, and it answered
    /// an order sent after them): each grant out when it was planned, and
    /// neither granted again nor used by a turn since (a turn may write it
    /// again at the same version, after the answer), is forgotten as out,
    /// and every harness of the plan is marked taken back since the node
    /// was last welcomed: under `out`, as [`Grants::take_back`] does. One
    /// with no grant left out is as if never granted (`granted`): the node
    /// writes nothing it took before that order behind it. The take-back
    /// still holds off leases leased for the node as it comes back until
    /// [`Grants::revoke_ended`]. Nothing where the node was forgotten since
    /// the plan ([`Grants::forget_node`]: a member's stop that went on
    /// without its thread's lock, beside what let the sandbox go): its link
    /// never comes back, so a mark put now would never be cleared.
    pub fn confirm_revoked(&self, node: &NodeId, plan: &RevokePlan) {
        let mut out = lock(&self.out);
        if !lock(&self.revoking).contains_key(node) {
            return;
        }
        for (harness, version, last_turn) in &plan.out {
            let key = (node.clone(), harness.clone());
            if out.get(&key).is_some_and(|sent| sent.version == *version && sent.last_turn == *last_turn) {
                out.remove(&key);
            }
        }
        let mut taken_back = lock(&self.taken_back);
        let mut granted = lock(&self.granted);
        for frame in &plan.frames {
            if let HubFrame::Grant(grant) = frame {
                let key = (node.clone(), grant.harness.clone());
                if !out.contains_key(&key) {
                    granted.remove(&key);
                }
                taken_back.insert(key);
            }
        }
        drop(granted);
        drop(taken_back);
        drop(out);
    }

    /// A take-back planned for `node` ([`Grants::plan_revoke_node`]) ended,
    /// confirmed ([`Grants::confirm_revoked`], called first) or not: leases
    /// may be leased for it as it says it holds work again, once no other
    /// take-back of it is under way. Unconfirmed, what is out stays out
    /// and the node sleeps or is let go: its connection is closed, so none
    /// is put out for it before it is welcomed again.
    pub fn revoke_ended(&self, node: &NodeId) {
        let _out = lock(&self.out);
        let mut revoking = lock(&self.revoking);
        if let Some(count) = revoking.get_mut(node) {
            *count -= 1;
            if *count == 0 {
                revoking.remove(node);
            }
        }
    }

    /// Whether a take-back of `node`'s grants is under way
    /// ([`Grants::plan_revoke_node`] until [`Grants::revoke_ended`]).
    pub fn revoking(&self, node: &NodeId) -> bool {
        lock(&self.revoking).contains_key(node)
    }

    /// Forgets what is held of `node` here: what is out on it, what it was
    /// ever granted and told was taken back, and that it is connected. For a cloud thread
    /// sandbox let go or destroyed, whose link never comes back. What its
    /// threads' turns were handed (`leases`, the lease ledger) still names
    /// it, bounded and let go by the upkeep as any other's is. Its lease
    /// timeline (its tokens) goes now.
    pub fn forget_node(&self, node: &NodeId) {
        // First: what goes below no longer holds off a lease being leased
        // for it, so it is not to show connected by then.
        lock(&self.connected).remove(node);
        {
            // Together under `out`, in the order they are always taken, so
            // whoever holds `out` sees all of it or none: never one out that
            // is not in `granted`, nor a node half forgotten, its take-back
            // gone and its lease still there.
            let mut out = lock(&self.out);
            out.retain(|(n, _), _| n != node);
            lock(&self.taken_back).retain(|(n, _)| n != node);
            lock(&self.granted).retain(|(n, _)| n != node);
            lock(&self.revoking).remove(node);
        }
        lock(&self.lease_timeline).remove(node);
        lock(&self.rehydrate_backoff).remove(node);
        lock(&self.reports_grants).remove(node);
    }

    /// What is held of `node`, sorted: the harnesses granted it and out,
    /// those it was told were taken back since it was last welcomed, and
    /// whether it shows connected. Tests alone.
    #[doc(hidden)]
    pub fn held_of_node_for_tests(&self, node: &NodeId) -> (Vec<String>, Vec<String>, bool) {
        let mut out: Vec<String> = lock(&self.out).keys().filter(|(n, _)| n == node).map(|(_, h)| h.clone()).collect();
        let mut taken_back: Vec<String> = lock(&self.taken_back).iter().filter(|(n, _)| n == node).map(|(_, h)| h.clone()).collect();
        out.sort();
        taken_back.sort();
        (out, taken_back, lock(&self.connected).contains(node))
    }

    /// `node` is connected again: its leases may be leased again ahead of a
    /// lapse from now. Gives its lease as the hub has it out (a grant sent
    /// while it was away, or as it went, may never have reached it), where
    /// that has not lapsed and its broker is still the one the hub has, and
    /// whether that lease is due to be leased again now.
    pub fn node_up(&self, node: &NodeId, now: Millis) -> NodeBack {
        lock(&self.connected).insert(node.clone());
        let out = lock(&self.out);
        let Some(sent) = out.get(&(node.clone(), "antigravity".to_owned())) else { return NodeBack::default() };
        let Some(leased) = &sent.leased else { return NodeBack::default() };
        if !self.still_current(&leased.source) {
            return NodeBack::default();
        }
        // Made as it was when leased (its lapse is the lease's own): the
        // same grant, at the same version, the node may hold already.
        let grant = (leased.expires_at > now).then(|| crate::grant_broker::grant_of(&leased.lease, sent.version, leased.fetched_at).ok()).flatten();
        NodeBack { grant, renew_due: spoiled_due(leased, sent.last_turn, now) && leased.expires_at - now <= RENEW_AHEAD_MS }
    }

    /// `node` is no longer connected: its leases are not leased again until
    /// it is back ([`Grants::node_up`]), and none is committed for it.
    pub fn node_down(&self, node: &NodeId) {
        lock(&self.connected).remove(node);
    }

    /// Whether the hub has an Antigravity lease out to `node`, of any state.
    pub fn lease_out(&self, node: &NodeId) -> bool {
        lock(&self.out).get(&(node.clone(), "antigravity".to_owned())).is_some_and(|sent| sent.leased.is_some())
    }

    /// Whether `node`'s Antigravity lease was taken back since it was last
    /// welcomed (idle, a refused turn, its sign-in switched off): what it
    /// holds in the background never leases it again until a turn does.
    pub fn lease_taken_back(&self, node: &NodeId) -> bool {
        lock(&self.taken_back).contains(&(node.clone(), "antigravity".to_owned()))
    }

    /// Whether a lease may be leased for `node` as it says it holds work
    /// now ([`Grants::rehydrate_node_lease`]), as far as these grants alone
    /// say, cheaply, before anything is read of the record: none is out for
    /// it, none was taken back since it was welcomed, its grants are not
    /// being taken back as it goes to sleep ([`Grants::revoking`]), none is
    /// being leased for it already, and the broker's last failure to lease
    /// one for it asked no wait still running at `now`
    /// ([`Grants::rehydrate_later`]).
    pub fn may_rehydrate(&self, node: &NodeId, now: Millis) -> bool {
        !lock(&self.rehydrating).contains(node) && !self.lease_out(node) && !self.lease_taken_back(node) && !self.revoking(node) && !self.rehydrate_waits(node, now)
    }

    /// Whether `node`'s lease is not to be asked for as it comes back
    /// before a wait the broker's last failure set ([`Grants::rehydrate_later`]).
    fn rehydrate_waits(&self, node: &NodeId, now: Millis) -> bool {
        lock(&self.rehydrate_backoff).get(node).is_some_and(|wait| now < wait.after)
    }

    /// The broker could not lease `node` a lease as it came back (it
    /// failed, said to wait, or leased one that would not do): none is
    /// asked for it that way again before what the broker said to wait,
    /// else a wait that doubles with each failure in a row, as
    /// [`Grants::renew_later`]'s. Gives the wait. Its next turn leases one
    /// as ever, whatever the wait.
    fn rehydrate_later(&self, node: &NodeId, retry_after: Option<Duration>, now: Millis) -> Millis {
        let mut backoffs = lock(&self.rehydrate_backoff);
        let was = backoffs.get(node).copied().unwrap_or_default();
        let backoff = RENEW_BACKOFF_MS.saturating_mul(1 << was.failures.min(8)).min(RENEW_BACKOFF_MOST_MS);
        let wait = retry_after.map_or(backoff, |after| (after.as_millis().min(Millis::MAX as u128) as Millis).max(RENEW_BACKOFF_MS));
        backoffs.insert(node.clone(), RehydrateBackoff { after: now + wait, failures: was.failures.saturating_add(1) });
        wait
    }

    /// A turn on `node` failed on its own Cloud Code proxy refusing a lease
    /// that lapsed there before the hub's renewal came
    /// ([`crate::grant_broker::is_local_lease_expired`]): the node's lease
    /// is stale, so it is spoiled (the next turn, the one run again among
    /// them, is leased anew, never handed it), its confirmation and any
    /// wait on its renewal end now, and the upkeep looks at it at once. No
    /// account is blamed or left out for it. Nothing where the node holds
    /// no lease, nor where the turn said the grant it ran on (`grant`) and
    /// the node holds another token now (one leased again since the turn
    /// began): that newer one never lapsed on the node, and is kept.
    pub fn invalidate_expired_lease(&self, node: &NodeId, grant: Option<&TurnGrant>, now: Millis) {
        {
            let mut out = lock(&self.out);
            let Some(leased) = out.get_mut(&(node.clone(), "antigravity".to_owned())).and_then(|sent| sent.leased.as_mut()) else { return };
            if grant.is_some_and(|grant| TurnGrant::token_digest_of(&leased.lease.access_token) != grant.token_digest) {
                return;
            }
            leased.spoiled = true;
            leased.spoiled_at = Some(now);
            leased.confirmed_until = 0;
            leased.renew_after = 0;
            if leased.expires_at > now {
                eprintln!("pill-hub: {node}'s Antigravity lease was refused as lapsed on the node {}s before its lapse here; it is leased anew", (leased.expires_at - now) / 1_000);
            }
        }
        self.sweep_now();
    }

    /// `node` came back to a hub holding no lease of its (the hub restarted:
    /// what is out is held in memory only), with an Antigravity thread on
    /// it running or run lately: a lease is leased for it now, off the
    /// runner's loop, so the upkeep keeps it up and its harness's work
    /// never meets a lapsed token. Gives the grant to send the node; none
    /// where Antigravity runs on no lease, the node is gone again, a lease
    /// is out for it meanwhile (a turn leased first), one is being leased
    /// for it already, or the broker could not lease now (the next turn
    /// leases as it always does). `last_turn` is when its work last ran a
    /// turn (`now` for one running): the upkeep's idle bound counts from it,
    /// never from the reconnect.
    pub async fn rehydrate_node_lease(&self, node: &NodeId, routing: &Routing, accounts: &[Account], model: Option<&str>, last_turn: Millis, now: Millis) -> Option<HarnessGrant> {
        let key = (node.clone(), "antigravity".to_owned());
        if !lock(&self.rehydrating).insert(node.clone()) {
            return None;
        }
        let _guard = Rehydrating { grants: self, node: node.clone() };
        if !self.is_connected(node) || lock(&self.out).contains_key(&key) || self.lease_taken_back(node) || self.revoking(node) || self.rehydrate_waits(node, now) {
            return None;
        }
        let source = self.lease_source("antigravity", routing, accounts)?;
        let turn = TurnOf { model, ..TurnOf::default() };
        let request = self.request_for(node, &turn, source, now);
        let broker = self.broker_for(&request.source)?;
        let lease = match broker.lease(&request).await {
            Ok(lease) => lease,
            Err(err) => {
                let retry_after = match &err {
                    LeaseError::Retryable { retry_after, .. } => *retry_after,
                    LeaseError::Permanent { .. } => None,
                };
                let wait = self.rehydrate_later(node, retry_after, now);
                eprintln!("pill-hub: warning: {node} came back with Antigravity work and no lease could be leased for it yet (not asked again for {}s; its next turn leases one): {err}", wait / 1_000);
                return None;
            }
        };
        if request.exclude_accounts.contains(&lease.account_id) {
            self.rehydrate_later(node, None, now);
            return None;
        }
        let expires_at = match lease.check(now) {
            Ok(at) => at,
            Err(err) => {
                let wait = self.rehydrate_later(node, None, now);
                eprintln!("pill-hub: warning: {node} came back with Antigravity work and the lease leased for it would not do (not asked again for {}s): {err}", wait / 1_000);
                return None;
            }
        };
        let mut out = lock(&self.out);
        // pill-router changed, the node went, a lease was put out for it (a
        // turn's) while the broker was asked (that one stands), one was
        // taken back meanwhile (it slept, idled or was refused a turn:
        // never put out again behind that), or its grants are being taken
        // back as it goes to sleep (planned, not yet ended: never put out
        // behind the plan). `taken_back` and `revoking` are read under
        // `out`, as [`Grants::take_back`], [`Grants::plan_revoke_node`] and
        // [`Grants::confirm_revoked`] write them.
        if !self.still_current(&request.source) || !self.is_connected(node) || out.contains_key(&key) || lock(&self.taken_back).contains(&key) || lock(&self.revoking).contains_key(node) {
            return None;
        }
        let version = self.next_version(now);
        let grant = match crate::grant_broker::grant_of(&lease, version, now) {
            Ok(grant) => grant,
            Err(err) => {
                drop(out);
                let wait = self.rehydrate_later(node, None, now);
                eprintln!("pill-hub: warning: {node} came back with Antigravity work and the lease leased for it would not do (not asked again for {}s): {err}", wait / 1_000);
                return None;
            }
        };
        let leased = Leased {
            model: request.model.clone(),
            session: request.session.clone(),
            expires_at,
            fetched_at: now,
            spoiled: false,
            spoiled_at: None,
            source: request.source,
            lease,
            renew_after: 0,
            renew_failures: 0,
            confirmed_until: now + CONFIRM_FOR_MS,
            short_until: 0,
            refused: false,
        };
        let noted = LedgerEntry { lease: leased.lease.clone(), node: node.clone(), model: leased.model.clone(), session: leased.session.clone(), source: leased.source, fetched_at: now, expires_at };
        self.put_out(&mut out, key, Sent { account: leased.lease.account(), version, last_turn: last_turn.min(now), leased: Some(leased) });
        drop(out);
        lock(&self.rehydrate_backoff).remove(node);
        self.note_in_ledger(noted);
        eprintln!("pill-hub: {node} came back with Antigravity work and no lease held here; one was leased for it");
        Some(grant)
    }

    /// Asks whether a node is connected of the hub's own connections from
    /// now on ([`Grants::is_connected`]), not only of what the runner says.
    pub fn set_connected(&self, connected: impl Fn(&NodeId) -> bool + Send + Sync + 'static) {
        *lock(&self.live_connected) = Some(Arc::new(connected));
    }

    fn is_connected(&self, node: &NodeId) -> bool {
        // Taken out first: the check runs under no lock of these grants.
        let live = lock(&self.live_connected).clone();
        match live {
            Some(connected) => connected(node),
            None => lock(&self.connected).contains(node),
        }
    }

    /// How `harness`'s turn on `node` is signed in, and the grant it carries.
    /// An account harness not to run on a grant of its account has whatever
    /// grant the node holds of it taken back (`revoked`, sent before the
    /// turn), remembered here or not: once per welcome of its node where
    /// nothing is out, whether the turn runs or is refused
    /// ([`Grants::take_back_once`]); a grant out is always taken back. The
    /// caller sends what this gives whatever came of the turn's sign-in: it
    /// is not given again.
    ///
    /// Never waits on the network for a token still good at `now`: the
    /// grant is made from what is held, and [`Grants::run`] renews it ahead
    /// and sends the next. Only a token already lapsed is renewed first.
    ///
    /// A harness on API with no provider it can run on (the one chosen is
    /// gone, or an older `gemini: api_only` route named none), and one that
    /// runs on API providers alone with none set up (Pi), is
    /// refused (`Err`, why): it is not run on whatever sign-in its node
    /// holds, and what the hub granted there is taken back all the same.
    ///
    /// A harness whose sign-in or API provider is there but switched off by
    /// a member ([`switched_off`]) is refused, as a new thread is
    /// ([`pill_proto::api::auth_ready`]), with what the hub granted taken
    /// back: never run on the node's own sign-in, a broker lease or the
    /// gateway in its stead.
    ///
    /// Antigravity with a grant broker ([`Grants::with_antigravity_broker`])
    /// on its own account (a sign-in the hub keeps for it that is on, or
    /// none), or with nothing set up, runs on its node's lease instead: the
    /// node's lease as it is while it will do, else leased anew; where
    /// nothing can be leased the turn is refused. A turn of a thread on no
    /// lease forgets what its thread's last turn was handed, so a failure of
    /// its own is never reported against a lease.
    ///
    /// A harness put on the workspace's pill-router runs on it alone while
    /// it is connected and on: Antigravity on a lease of it, every other
    /// harness through the gateway to it ([`TurnAuth::Api`]: the gateway's
    /// views of pill-router serve its requests), with whatever the hub
    /// granted an account harness's node taken back. Not connected, or
    /// switched off, its turns are refused with why
    /// ([`pill_proto::api::pill_router_refusal`]): never run on its own
    /// account, the node's sign-in or an API provider in its stead.
    #[allow(clippy::too_many_arguments)]
    pub async fn for_turn(&self, feed: Option<&Feed>, node: &NodeId, harness: &str, routing: &Routing, accounts: &[Account], turn: TurnOf<'_>, now: Millis) -> (Result<TurnAuth, String>, Option<HarnessGrant>) {
        let id = harness_id(harness);
        let key = (node.clone(), id.clone());
        let kind = harness_kind(&id);
        // Codex Security on an Antigravity, Google or Gemini sign-in or API
        // provider: refused (`AntigravityModelBlocked`, the owner's anti-ban
        // rule), with what the hub granted taken back. Never run there, nor
        // on anything else in its stead.
        if pill_proto::api::is_codex_security(&id) {
            if let Some(why) = crate::codex_security::chosen_blocked_reason(&id, routing, accounts) {
                if let Some(thread) = turn.thread {
                    lock(&self.leases).remove(thread);
                }
                return (Err(why), self.take_back_once(&key, None));
            }
        }
        // A harness with no account of its own is never granted one. Pi runs
        // on an API provider alone, and with none it is refused, never sent
        // to the gateway to fail; one on API whose provider is gone is too.
        // The rest (one a member added) run on the sign-in they keep on the
        // node. OpenCode has an account of its own: it is handled below, as
        // Claude Code and Codex are.
        if kind.account.is_none() {
            if let Some(thread) = turn.thread {
                lock(&self.leases).remove(thread);
            }
            if let Some(why) = switched_off(&id, routing, accounts) {
                return (Err(why), None);
            }
            return match harness_auth(&id, routing, accounts) {
                EffectiveAuth::Api { provider: Some(_) } => (Ok(TurnAuth::Api), None),
                EffectiveAuth::Api { provider: None } => (Err(no_provider(&id)), None),
                // On pill-router: through the gateway to it while it is
                // connected and on; refused otherwise, never run on the
                // node's own sign-in or an API provider in its stead.
                // One whose settings never point it at the gateway (none
                // shipped now) is refused: it would run on its own sign-in
                // instead.
                EffectiveAuth::PillRouter => match pill_proto::api::pill_router_unreachable(&id).or_else(|| self.pill_router_refusal()) {
                    Some(why) => (Err(why), None),
                    None => (Ok(TurnAuth::Api), None),
                },
                _ if api_only(&id) => (Err(no_provider_at_all(&id)), None),
                _ => (Ok(TurnAuth::Api), None),
            };
        }
        // Its account is the one leased from the broker, and that is
        // switched off (or the hub is not told of a broker): refused, with
        // what the node holds taken back. Never the broker, and never a
        // sign-in of the node's. Then any sign-in or API provider its auth
        // names that a member switched off: a thread made before it was is
        // refused as a new one would be ([`pill_proto::api::auth_ready`]),
        // never run on the broker, the node's own sign-in or the gateway.
        if let Some(why) = self.leased_refusal(&id, routing, accounts).or_else(|| switched_off(&id, routing, accounts)) {
            if let Some(thread) = turn.thread {
                lock(&self.leases).remove(thread);
            }
            let name = harness_auth(&id, routing, accounts).account().map(str::to_owned);
            return (Err(why), self.take_back_once(&key, name.as_deref()));
        }
        // On pill-router: Antigravity on a lease of the workspace's
        // pill-router, and every other account harness (Claude Code, Codex)
        // through the gateway to it, while it is connected and on; refused
        // otherwise. Either way whatever the hub granted the node is taken
        // back: never run on its own account, the environment's broker or
        // the node's sign-in.
        if matches!(harness_auth(&id, routing, accounts), EffectiveAuth::PillRouter) {
            // One that never reaches the gateway first (none shipped now:
            // Muse Code reaches it like Codex): pill-router can serve it
            // nothing, connected or not.
            let refused = match (id.as_str(), pill_proto::api::pill_router_unreachable(&id).or_else(|| self.pill_router_refusal())) {
                (_, Some(why)) => Some(why),
                ("antigravity", None) => self.lease_source(&id, routing, accounts).is_none().then(|| "pill-router cannot lease Antigravity's account now: connect it again in Settings → Harnesses".to_owned()),
                (_, None) => None,
            };
            if let Some(why) = refused {
                if let Some(thread) = turn.thread {
                    lock(&self.leases).remove(thread);
                }
                return (Err(why), self.take_back_once(&key, None));
            }
            if id != "antigravity" {
                if let Some(thread) = turn.thread {
                    lock(&self.leases).remove(thread);
                }
                let back = (!turn.keeps_grant).then(|| self.take_back_once(&key, None)).flatten();
                return (Ok(TurnAuth::Api), back);
            }
        }
        if let Some(source) = self.lease_source(&id, routing, accounts) {
            return match self.leased_turn(node, &turn, source, now).await {
                Ok(grant) => (Ok(TurnAuth::Account { grant: Some(grant) }), None),
                Err(why) => (Err(why.to_string()), None),
            };
        }
        if let Some(thread) = turn.thread {
            lock(&self.leases).remove(thread);
        }
        let name = match harness_auth(&id, routing, accounts) {
            EffectiveAuth::Account { account: Some(name) } => name,
            // Its account, still to be signed in, or nothing set up: a
            // sign-in of its own on the node is used as it is, once what
            // the hub granted there is taken back.
            EffectiveAuth::Account { account: None } | EffectiveAuth::NotSetUp => return (Ok(TurnAuth::Account { grant: None }), self.take_back_once(&key, None)),
            // On API with no provider it can run on (the one chosen is gone,
            // or an older route named none): refused, never sent to fail.
            EffectiveAuth::Api { provider: None } => return (Err(no_provider(&id)), self.take_back_once(&key, None)),
            // On pill-router: refused, leased or sent to the gateway above;
            // never here.
            EffectiveAuth::PillRouter => {
                let why = self.pill_router_refusal().unwrap_or_else(|| "pill-router cannot run this turn now: connect it again in Settings → Harnesses".to_owned());
                return (Err(why), self.take_back_once(&key, None));
            }
            EffectiveAuth::Api { .. } => return (Ok(TurnAuth::Api), (!turn.keeps_grant).then(|| self.take_back_once(&key, None)).flatten()),
        };
        let Some(feed) = feed else { return (Ok(TurnAuth::Account { grant: None }), None) };
        let Some(view) = feed.accounts_now().iter().find(|v| v.name == name && v.kind == AccountKind::SignIn).cloned() else {
            return (Ok(TurnAuth::Account { grant: None }), self.take_back_once(&key, Some(&name)));
        };
        let Some((held, version)) = feed.held_of(&view) else {
            // Signed out: nothing to grant, and nothing granted stays.
            return (Ok(TurnAuth::Account { grant: None }), self.take_back_once(&key, Some(&name)));
        };
        // A key the hub mints, on a sign-in that needs signing in again
        // (its key refused, and no new one could be minted): refused, and
        // what the node holds taken back, though a key not lapsed is still
        // held. Never run on that key again, minted again for each turn, or
        // run on the node's own sign-in in its stead.
        if runs_on_minted_key(&id) && needs_sign_in(&name, &view, accounts) {
            let why = format!("{}'s sign-in `{}` needs signing in again in Settings → Harnesses", harness_display_name(&id), view.name);
            return (Err(why), self.take_back_once(&key, Some(&name)));
        }
        // A key the hub mints, none of which is usable (the sign-in lapsed,
        // or no key could be minted): refused, and what the node holds taken
        // back. Never run on the node's own sign-in in its stead.
        if runs_on_minted_key(&id) && grant_of(&id, &view.name, &held, version, now).is_none() {
            let grant = fresh(feed, &id, &view, now).await;
            match grant {
                Some(grant) => {
                    self.put_out(&mut lock(&self.out), key, Sent { account: name, version: grant.version, last_turn: now, leased: None });
                    return (Ok(TurnAuth::Account { grant: Some(grant) }), None);
                }
                None => {
                    let why = format!("{}'s sign-in `{}` has no key to run on: sign in again in Settings → Harnesses", harness_display_name(&id), view.name);
                    return (Err(why), self.take_back_once(&key, Some(&name)));
                }
            }
        }
        let grant = match grant_of(&id, &view.name, &held, version, now) {
            Some(grant) => {
                // Good now but lapsing soon: renewed in the background, the
                // next grant sent when it is.
                if held.expires_at.is_some_and(|at| at - now < RENEW_AHEAD_MS) {
                    self.sweep_now();
                }
                Some(grant)
            }
            None => {
                #[cfg(test)]
                self.renewed_inline.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                fresh(feed, &id, &view, now).await
            }
        };
        let mut out = self.out.lock().unwrap_or_else(PoisonError::into_inner);
        // Another account than the one granted before: what that wrote is
        // taken back as the new one is written over it.
        if let Some(grant) = &grant {
            self.put_out(&mut out, key, Sent { account: name, version: grant.version, last_turn: now, leased: None });
        } else if let Some(sent) = out.get_mut(&key) {
            sent.last_turn = now;
        }
        (Ok(TurnAuth::Account { grant }), None)
    }

    /// Puts `sent` out for `key`: the one way a grant is, so each is noted as
    /// ever granted (`granted`) under the same hold of `out`.
    fn put_out(&self, out: &mut HashMap<(NodeId, String), Sent>, key: (NodeId, String), sent: Sent) {
        lock(&self.granted).insert(key.clone());
        out.insert(key, sent);
    }

    /// The grant taking back what the hub granted a node's harness: of the
    /// one out, or where none is remembered, of `account` (any, to the node).
    ///
    /// `out`, then `taken_back` under it: a lease being leased for the node
    /// as it came back ([`Grants::rehydrate_node_lease`]) reads both under
    /// `out` as it puts its lease out, so it sees either the grant still out
    /// or the mark, never neither. A take-back before a sleep
    /// ([`Grants::plan_revoke_node`]) holds such leases off by its own mark
    /// (`revoking`) from its plan to its end, so none is put out between
    /// its plan and its confirmation either ([`Grants::confirm_revoked`]
    /// writes `out` and `taken_back` as this does).
    fn take_back(&self, key: &(NodeId, String), account: Option<&str>) -> HarnessGrant {
        let mut out = lock(&self.out);
        let sent = out.remove(key);
        lock(&self.taken_back).insert(key.clone());
        drop(out);
        taken_back_of(key, sent, account)
    }

    /// As [`Grants::take_back`], for a turn: none where nothing is out, the
    /// node was already told so since it was last welcomed, and it was never
    /// granted the harness. Every turn off a grant (and every new try of a
    /// refused message) would otherwise send the node another `revoked` of
    /// nothing, and a sandbox's node ends its harness's warm consults on one.
    ///
    /// Where it was granted (`granted`), each such turn takes it back again:
    /// a grant on its way as it was taken back may be written behind that
    /// take-back, and only another clears it. Else the turns after it would
    /// run on a sign-in taken back.
    ///
    /// Looked at and marked under one hold of `out`, then `taken_back`, then
    /// `granted`: of two turns at once on a node never granted it, one alone
    /// is given the take-back, and a grant put out meanwhile is either taken
    /// back here or put out after it.
    fn take_back_once(&self, key: &(NodeId, String), account: Option<&str>) -> Option<HarnessGrant> {
        let mut out = lock(&self.out);
        let sent = out.remove(key);
        let mut taken_back = lock(&self.taken_back);
        if sent.is_none() && taken_back.contains(key) && !lock(&self.granted).contains(key) {
            return None;
        }
        taken_back.insert(key.clone());
        drop(taken_back);
        drop(out);
        Some(taken_back_of(key, sent, account))
    }

    /// Looks at each grant out: renews it about ten minutes before it lapses
    /// and sends the node the new one; takes it back where its harness is
    /// no longer on that account (moved to an API provider, the account
    /// removed, signed out or switched off) or where its node ran no turn
    /// on it for twelve hours.
    ///
    /// A node's lease is leased again from its broker about ten minutes
    /// before it lapses (or once it has), while its node still works on it
    /// (a turn on it in the last twelve hours), and the node sent the new
    /// one: Antigravity's server cannot renew a leased token, and work its
    /// harness holds in the background, or a thread that starts after its
    /// node came back, would otherwise meet a lapsed one. A broker that
    /// cannot lease now leaves the lease as it is, never taken back for it.
    /// It is taken back where Antigravity is moved off it (to an API
    /// provider, its account switched off, or the broker gone) or its node
    /// ran no turn on it for twelve hours. A sign-in the hub keeps is looked
    /// at only where there is a `feed`.
    pub async fn keep_up(&self, feed: Option<&Feed>, routing: &Routing, accounts: &[Account], now: Millis) -> Vec<(NodeId, HubFrame)> {
        let out: Vec<((NodeId, String), Sent)> = lock(&self.out).iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        let views = feed.map(Feed::accounts_now).unwrap_or_default();
        let mut frames = Vec::new();
        let back = |key: &(NodeId, String), frames: &mut Vec<(NodeId, HubFrame)>| {
            let grant = self.take_back(key, None);
            frames.push((key.0.clone(), HubFrame::Grant(grant)));
        };
        // What turns were handed, and the accounts they failed on, are kept
        // for as long as a grant would be.
        lock(&self.leases).retain(|_, handed| handed.lease.lapses_at().is_none_or(|at| now - at <= KEEP_AFTER_TURN_MS));
        lock(&self.failed).retain(|_, failed| now - failed.at <= KEEP_AFTER_TURN_MS);
        lock(&self.recent_failed).retain(|_, until| *until > now);
        lock(&self.lease_ledger).retain(|_, entry| now - entry.expires_at.max(entry.fetched_at) <= KEEP_AFTER_TURN_MS);
        self.prune_timelines(now);
        lock(&self.bound_reported).retain(|_, at| now - *at <= KEEP_AFTER_TURN_MS);
        lock(&self.early_reported).retain(|_, report| now - report.at <= KEEP_AFTER_TURN_MS);
        for (key, sent) in out {
            let idle = now - sent.last_turn > KEEP_AFTER_TURN_MS;
            if let Some(leased) = &sent.leased {
                // Taken back where the node ran nothing on it for long, or
                // its harness no longer runs on a lease of that broker: moved
                // off pill-router or onto it, its account switched off, or
                // pill-router changed (address or key), switched off or
                // disconnected since it was leased.
                if idle || self.lease_source(&key.1, routing, accounts) != Some(leased.source) {
                    back(&key, &mut frames);
                    continue;
                }
                // A spoiled lease is leased anew by the next turn on it,
                // with the accounts that turn failed on left out: the upkeep
                // leaves it to that turn while one may be about to run (it
                // was spoiled a moment ago), but not once that moment has
                // passed with no turn, nor as it nears its lapse
                // ([`spoiled_due`]). Only while its node is connected (one
                // away is sent its lease when it is back), and not before
                // the wait the broker last asked for, or a failure in a row
                // earned, is over.
                if spoiled_due(leased, sent.last_turn, now) && leased.expires_at - now <= RENEW_AHEAD_MS && now >= leased.renew_after && self.is_connected(&key.0) {
                    if let Some(grant) = self.lease_again(&key.0, leased, now).await {
                        frames.push((key.0.clone(), HubFrame::Grant(grant)));
                    }
                }
                continue;
            }
            let Some(feed) = feed else { continue };
            // Moved off the account it was granted, or that account switched
            // off by a member: taken back now, never renewed.
            let moved = harness_auth(&key.1, routing, accounts).account() != Some(sent.account.as_str()) || switched_off(&key.1, routing, accounts).is_some();
            let view = views.iter().find(|v| v.name == sent.account && v.kind == AccountKind::SignIn).cloned();
            let held = view.as_ref().and_then(|view| feed.held_of(view));
            let (Some(view), Some(_), false, false) = (view, held, idle, moved) else {
                back(&key, &mut frames);
                continue;
            };
            // A minted key on a sign-in that needs signing in again: taken
            // back from every node now, though it has not lapsed.
            if runs_on_minted_key(&key.1) && needs_sign_in(&sent.account, &view, accounts) {
                back(&key, &mut frames);
                continue;
            }
            // Up to date, or taken back or granted anew while it was
            // renewed: nothing sent. Held but not usable now (a renewal
            // failed): left as it is, and the member is told by the
            // account's state. A minted key with none usable now (its
            // sign-in lapsed, or no new key could be had) is taken back: no
            // stale key stays on a node.
            match fresh(feed, &key.1, &view, now).await {
                Some(grant) => {
                    if let Some(grant) = self.renewed(&key, grant) {
                        frames.push((key.0.clone(), HubFrame::Grant(grant)));
                    }
                }
                None if runs_on_minted_key(&key.1) => back(&key, &mut frames),
                None => {}
            }
        }
        frames
    }

    /// `node`'s lease (`was`, as [`Grants::keep_up`] found it), leased again
    /// from its broker ahead of its lapse: the grant to send the node, at a
    /// new version. None, the lease left as it is, where the broker cannot
    /// lease now (said, never fatal, never a taking back), where it gave
    /// the same token, or where the lease changed meanwhile (taken back, or
    /// leased anew for a turn). When the node last ran a turn is kept: a
    /// renewal never keeps an idle node's lease out.
    async fn lease_again(&self, node: &NodeId, was: &Leased, now: Millis) -> Option<HarnessGrant> {
        let turn = TurnOf { model: was.model.as_deref(), ..TurnOf::default() };
        let request = self.request_for(node, &turn, was.source, now);
        let Some(broker) = self.broker_for(&request.source) else {
            eprintln!("pill-hub: warning: {node}'s Antigravity lease lapses soon and its broker is gone; it is kept as it is");
            return None;
        };
        let lease = match broker.lease(&request).await {
            Ok(lease) => lease,
            Err(err) => {
                let retry_after = match &err {
                    LeaseError::Retryable { retry_after, .. } => *retry_after,
                    LeaseError::Permanent { .. } => None,
                };
                let wait = self.renew_later(node, was, retry_after, now);
                eprintln!("pill-hub: warning: {node}'s Antigravity lease was not leased again ahead of its lapse; it is kept as it is, and asked again in {}s: {err}", wait / 1_000);
                return None;
            }
        };
        if request.exclude_accounts.contains(&lease.account_id) {
            eprintln!("pill-hub: warning: {node}'s Antigravity lease was not leased again: pill-router leased `{}`, an account a turn failed on a moment ago", lease.account_id);
            return None;
        }
        let expires_at = match lease.check(now) {
            Ok(at) => at,
            Err(err) => {
                eprintln!("pill-hub: warning: {node}'s Antigravity lease was not leased again ahead of its lapse; it is kept as it is: {err}");
                return None;
            }
        };
        let key = (node.clone(), "antigravity".to_owned());
        let mut out = lock(&self.out);
        // pill-router changed while it was asked: the upkeep that change
        // woke takes the old one back. Its node gone meanwhile: nothing is
        // committed for it; it is leased again once it is back.
        if !self.still_current(&request.source) || !self.is_connected(node) {
            return None;
        }
        let sent = out.get_mut(&key)?;
        // Leased anew, spoiled or let go meanwhile: left as it is. Only its
        // confirmation (`confirmed_until`, `short_until`, `refused`) may have
        // moved, which this answer, newer, settles.
        let unchanged = sent.leased.as_ref().is_some_and(|now_out| Leased { confirmed_until: was.confirmed_until, short_until: was.short_until, refused: was.refused, ..now_out.clone() } == *was);
        if !unchanged {
            return None;
        }
        let same_token = was.lease.account_id == lease.account_id && was.lease.access_token == lease.access_token;
        if same_token && expires_at <= was.expires_at {
            // The same token again, lapsing no later: the broker still
            // leases it to the node.
            if let Some(leased) = sent.leased.as_mut() {
                leased.confirmed_until = leased.confirmed_until.max(now + CONFIRM_FOR_MS);
                leased.short_until = 0;
                leased.refused = false;
            }
            return None;
        }
        if same_token {
            // The same token, lapsing later (the broker refreshed its
            // lease of it): the node is told its new lapse at a new
            // version, so its proxy never refuses a token still good as
            // lapsed. Spoiled or not, it stays as it was: only the lease as
            // the broker gave it (its lapse) and its confirmation move.
            let version = self.next_version(now);
            let grant = match crate::grant_broker::grant_of(&lease, version, now) {
                Ok(grant) => grant,
                Err(err) => {
                    eprintln!("pill-hub: warning: {node}'s Antigravity lease was not leased again ahead of its lapse; it is kept as it is: {err}");
                    return None;
                }
            };
            let leased = sent.leased.as_mut()?;
            sent.version = version;
            // The lease itself carries its lapse (`Lease::lapses_at`), which
            // every grant made of it later is checked against.
            leased.lease = lease;
            leased.expires_at = expires_at;
            leased.confirmed_until = leased.confirmed_until.max(now + CONFIRM_FOR_MS);
            leased.short_until = 0;
            leased.refused = false;
            leased.renew_after = 0;
            leased.renew_failures = 0;
            let noted = LedgerEntry { lease: leased.lease.clone(), node: node.clone(), model: leased.model.clone(), session: leased.session.clone(), source: leased.source, fetched_at: leased.fetched_at, expires_at };
            drop(out);
            self.note_in_ledger(noted);
            return Some(grant);
        }
        let version = self.next_version(now);
        let grant = match crate::grant_broker::grant_of(&lease, version, now) {
            Ok(grant) => grant,
            Err(err) => {
                eprintln!("pill-hub: warning: {node}'s Antigravity lease was not leased again ahead of its lapse; it is kept as it is: {err}");
                return None;
            }
        };
        sent.account = lease.account();
        sent.version = version;
        let renewed = Leased {
            model: was.model.clone(),
            session: request.session,
            expires_at,
            fetched_at: now,
            spoiled: false,
            spoiled_at: None,
            source: request.source,
            lease,
            renew_after: 0,
            renew_failures: 0,
            confirmed_until: now + CONFIRM_FOR_MS,
            short_until: 0,
            refused: false,
        };
        // Known by its token as any lease handed to a node, so a turn that
        // ran on it is blamed on it even after the node has moved on.
        let noted = LedgerEntry { lease: renewed.lease.clone(), node: node.clone(), model: renewed.model.clone(), session: renewed.session.clone(), source: renewed.source, fetched_at: now, expires_at };
        sent.leased = Some(renewed);
        drop(out);
        self.note_in_ledger(noted);
        Some(grant)
    }

    /// The broker could not lease `node`'s lease (`was`) ahead of its lapse:
    /// the upkeep asks again only after what it said to wait, else after a
    /// wait that doubles with each failure in a row. Gives the wait. The
    /// lease is left as it is, never taken back for it.
    fn renew_later(&self, node: &NodeId, was: &Leased, retry_after: Option<Duration>, now: Millis) -> Millis {
        let backoff = RENEW_BACKOFF_MS.saturating_mul(1 << was.renew_failures.min(8)).min(RENEW_BACKOFF_MOST_MS);
        let wait = retry_after.map_or(backoff, |after| (after.as_millis().min(Millis::MAX as u128) as Millis).max(RENEW_BACKOFF_MS));
        let mut out = lock(&self.out);
        if let Some(leased) = out.get_mut(&(node.clone(), "antigravity".to_owned())).and_then(|sent| sent.leased.as_mut()).filter(|leased| leased.lease == was.lease) {
            leased.renew_after = now + wait;
            leased.renew_failures = was.renew_failures.saturating_add(1);
        }
        wait
    }

    /// A grant [`Grants::keep_up`] renewed for `key`, to send its node, with
    /// what is out brought up to it: none where what was out is no longer
    /// (taken back while it was renewed, by a refused turn or another
    /// upkeep), or is of another account or as new. The node is never sent
    /// a grant the hub does not have out.
    fn renewed(&self, key: &(NodeId, String), grant: HarnessGrant) -> Option<HarnessGrant> {
        let mut out = lock(&self.out);
        let entry = out.get_mut(key)?;
        if entry.account != grant.account || grant.version <= entry.version {
            return None;
        }
        entry.version = grant.version;
        Some(grant)
    }

    /// Runs [`Grants::keep_up`] every minute, and at once when
    /// [`Grants::sweep_now`] is called, sending what it gives. The routing
    /// and accounts are read from the record each time; where it cannot be
    /// read, nothing is taken back.
    pub fn run(self: Arc<Self>, feed: Option<Arc<Feed>>, record: crate::record::Record, send: impl Fn(&NodeId, &HubFrame) + Send + 'static, clock: Arc<dyn crate::clock::Clock>) -> tokio::task::JoinHandle<()> {
        // A key the hub minted anew (Muse Code's, by the sign-ins' upkeep or
        // a refused turn): every node holding the old one is sent it now,
        // not at the next minute.
        if let Some(feed) = &feed {
            let me = Arc::downgrade(&self);
            feed.on_new_key(Box::new(move || {
                if let Some(grants) = me.upgrade() {
                    grants.sweep_now();
                }
            }));
        }
        tokio::spawn(async move {
            let mut every = tokio::time::interval(EVERY);
            every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    _ = every.tick() => {}
                    _ = self.sweep.notified() => {}
                }
                let read = record
                    .read(|store| {
                        let ws = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?;
                        let pill_router = ws.as_ref().and_then(|w| w.pill_router.clone());
                        Ok((ws.map(|w| w.routing).unwrap_or_default(), store.all::<Account>()?, pill_router))
                    })
                    .await;
                let Ok((routing, mut accounts, pill_router)) = read else { continue };
                // The environment names a broker and no account is leased
                // from it, the workspace's pill-router having claimed
                // Antigravity until now: disconnected, switched off or
                // Antigravity put back on its own account, the leased
                // account is made again at once, with no restart.
                if self.has_env_broker() && !accounts.iter().any(|a| a.leased) && !pill_proto::api::pill_router_claims_antigravity(pill_router.as_ref(), &routing) {
                    crate::announce_antigravity_broker(&record, true, clock.now()).await;
                    if let Ok(read) = record.read(|store| store.all::<Account>()).await {
                        accounts = read;
                    }
                }
                self.feedback_usage_said(pill_router.as_ref());
                // The environment's broker looked at as it starts and every
                // five minutes after, off this loop: a look waits on it.
                if self.env_look_due(tokio::time::Instant::now()) {
                    let me = self.clone();
                    tokio::spawn(async move {
                        me.look_at_env_broker().await;
                    });
                }
                for (node, frame) in self.keep_up(feed.as_deref(), &routing, &accounts, clock.now()).await {
                    send(&node, &frame);
                }
            }
        })
    }

    /// A turn on the key minted for `account` (Muse Code's) was refused with
    /// it, as its node said (`grant`: the account, and the digest of the key
    /// the turn ran on). The key is minted again once, at the hub, where it
    /// is still the one held ([`Feed::key_rejected`]: concurrent refusals of
    /// one key mint one new key), and the grants out are looked at at once,
    /// so every node is sent it. Where the sign-in cannot mint one, the
    /// account needs signing in again, and what the nodes hold is taken back.
    pub async fn key_rejected(&self, feed: &Feed, grant: &TurnGrant, now: Millis) {
        use pill_gateway::hub::{Accounts, CredentialError, Learned};
        let Some(view) = feed.accounts_now().iter().find(|v| v.name == grant.account && v.kind == AccountKind::SignIn).cloned() else { return };
        // Known already to need signing in again: a late turn on the key
        // refused before mints nothing; what is still out is taken back.
        if view.state == AccountState::SignIn {
            if lock(&self.out).values().any(|sent| sent.account == view.name) {
                self.sweep_now();
            }
            return;
        }
        match feed.key_rejected(&view, &grant.token_digest).await {
            Ok(true) => {
                eprintln!("pill-hub: the key of `{}` was refused by its provider; a new one was minted", view.name);
                self.sweep_now();
            }
            Ok(false) => {}
            Err(CredentialError::SignIn(cause)) => {
                feed.learned(&view.name, Learned::SignIn { cause }, now).await;
                self.sweep_now();
            }
            Err(CredentialError::Later(why)) => eprintln!("pill-hub: the key of `{}` was refused, and a new one could not be minted now: {why}", view.name),
        }
    }

    /// Whether the broker the environment names is to be looked at now
    /// (`now`): there is one, and it was never looked at, or not in the
    /// last [`crate::pill_router::REFRESH_EVERY`]. Due, it is noted looked
    /// at now, so a look is never asked twice at once.
    fn env_look_due(&self, now: tokio::time::Instant) -> bool {
        if lock(&self.slot).env_fallback.is_none() {
            return false;
        }
        let mut looked = lock(&self.env_looked_at);
        let due = looked.is_none_or(|at| now.saturating_duration_since(at) >= crate::pill_router::REFRESH_EVERY);
        if due {
            *looked = Some(now);
        }
        due
    }

    /// Looks at the broker the environment names for the version of usage
    /// reports it takes (`grant_feedback_usage` in its `/v1/capabilities`,
    /// asked with the key it leases with), so a lease of it is told of
    /// ([`Grants::report_leased_usage`]) and a failed turn's report says
    /// the quota ([`Broker::feedback_with`]) where it takes them. Not
    /// looked at where it is the workspace's pill-router, connected and on,
    /// whose last good look it takes already ([`take_up_feedback_usage`]).
    /// A look that failed keeps the version last known. The version it
    /// takes now; none where the environment names no broker.
    pub async fn look_at_env_broker(&self) -> Option<u32> {
        let env = {
            let slot = lock(&self.slot);
            let env = slot.env_fallback.clone()?;
            if same_router_look(&slot, &env).is_some() {
                return Some(env.feedback_usage_version());
            }
            env
        };
        let before = env.feedback_usage_version();
        let now = env.look_at_feedback_usage().await;
        if now != before {
            eprintln!("pill-hub: the grant broker at {} takes usage reports of version {now} (was {before})", env.url());
        }
        Some(now)
    }

    #[cfg(test)]
    fn version_out(&self, node: &NodeId, harness: &str) -> Option<u64> {
        self.out.lock().unwrap_or_else(PoisonError::into_inner).get(&(node.clone(), harness_id(harness))).map(|s| s.version)
    }
}

/// The workspace's pill-router's broker told the version of usage reports
/// it takes, as its last look (`slot.pill_router`) says: 0 but for a look
/// of it connected and on that says one. The broker the environment names,
/// where it is that same router: what its last good look says, at once (a
/// look that failed leaves the version it has, its own look's or the last
/// one taken up).
fn take_up_feedback_usage(slot: &BrokerSlot) {
    if let Some(broker) = &slot.configured {
        let version = slot.pill_router.as_ref().filter(|pr| pr.enabled && pr.url == broker.url()).and_then(|pr| pr.status.as_ref()).map_or(0, |status| status.grant_feedback_usage);
        broker.set_feedback_usage_version(version);
    }
    if let Some(env) = &slot.env_fallback {
        if let Some(status) = same_router_look(slot, env) {
            env.set_feedback_usage_version(status.grant_feedback_usage);
        }
    }
}

/// The last good look of the workspace's pill-router, where it is connected
/// and on at `broker`'s address ([`same_router`]).
fn same_router_look<'a>(slot: &'a BrokerSlot, broker: &Broker) -> Option<&'a pill_proto::PillRouterStatus> {
    slot.pill_router.as_ref().filter(|pr| pr.enabled && same_router(&pr.url, broker.url())).and_then(|pr| pr.status.as_ref()).filter(|status| status.ok)
}

/// Whether two brokers' addresses are of the same router: the same but for
/// case, spaces, a `/` at the end, or a `/v1` (looked at from above it, as
/// [`crate::pill_router::probe`] does).
pub(crate) fn same_router(a: &str, b: &str) -> bool {
    let root = |url: &str| {
        let base = url.trim().trim_end_matches('/');
        base.strip_suffix("/v1").unwrap_or(base).to_ascii_lowercase()
    };
    root(a) == root(b)
}

/// Whether a lease of `source` is of a broker the hub still has
/// ([`Grants::still_current`]).
fn slot_current(slot: &Mutex<BrokerSlot>, source: &LeaseSource) -> bool {
    match source {
        LeaseSource::Env => true,
        LeaseSource::PillRouter { generation } => {
            let slot = lock(slot);
            slot.configured.is_some() && *generation == slot.generation
        }
    }
}

/// The account `id` runs on, by name, where it is the one leased from the
/// grant broker ([`Account::leased`]) and a member switched it off. A
/// switched-off lease is never leased from, and what was leased is taken
/// back.
fn leased_off(id: &str, routing: &Routing, accounts: &[Account]) -> Option<String> {
    let EffectiveAuth::Account { account: Some(name) } = harness_auth(id, routing, accounts) else { return None };
    accounts.iter().find(|a| a.name == name).is_some_and(|a| a.leased && a.state == AccountState::Off).then_some(name)
}

/// Why a turn of `harness` (an id) is refused where the sign-in or API
/// provider its auth names is there but switched off by a member: what
/// [`pill_proto::api::auth_ready`] reads as nothing to run on. None where
/// it names none, or the one it names is on.
fn switched_off(id: &str, routing: &Routing, accounts: &[Account]) -> Option<String> {
    let off = |name: &str| accounts.iter().any(|a| a.name == name && a.state == AccountState::Off);
    match harness_auth(id, routing, accounts) {
        EffectiveAuth::Account { account: Some(name) } if off(&name) => {
            Some(format!("{}'s sign-in `{name}` is switched off: turn it on in Settings → Harnesses, or choose an API provider", harness_display_name(id)))
        }
        EffectiveAuth::Api { provider: Some(name) } if off(&name) => {
            Some(format!("{}'s API provider `{name}` is switched off: turn it on in Settings → API Providers, or choose another in Settings → Harnesses", harness_display_name(id)))
        }
        _ => None,
    }
}

/// Why a lease of a pill-router changed while it was asked for is refused:
/// never kept or handed on. Worth trying again: the runner's turn asks
/// again (within the tries any turn at a limit has) against pill-router as
/// it is now, and is refused with why where it is off or gone.
pub(crate) fn stale_lease() -> LeaseError {
    LeaseError::Retryable {
        retry_after: Some(Duration::ZERO),
        message: "pill-router was changed, switched off or disconnected while the lease was asked for".into(),
        no_eligible: false,
        broker_transient: false,
    }
}

/// Why a turn of `harness` (an id), which runs on API providers alone and
/// has none, is refused.
fn no_provider_at_all(harness: &str) -> String {
    format!("{} runs on an API provider, and has none it can run on; choose one in Settings → Harnesses", harness_display_name(harness))
}

/// Why a turn of `harness` (an id), on API with no provider it can run on,
/// is refused.
fn no_provider(harness: &str) -> String {
    format!("{} has no API provider it can run on; choose one or switch it to Account in Settings → Harnesses", harness_display_name(harness))
}

/// The account's sign-in, renewed first where it lapses within
/// [`RENEW_AHEAD_MS`], as a grant for `harness`.
async fn fresh(feed: &Feed, harness: &str, view: &AccountView, now: Millis) -> Option<HarnessGrant> {
    if let Err(err) = feed.renew_ahead(view, RENEW_AHEAD_MS).await {
        eprintln!("pill-hub: the sign-in of `{}` was not renewed ahead of a grant: {err}", view.name);
    }
    let (held, version) = feed.held_of(view)?;
    grant_of(harness, &view.name, &held, version, now)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use pill_proto::api::{AuthMode, HarnessAuth};

    const NOW: Millis = 1_800_000_000_000;
    /// The version a node is welcomed on in these tests.
    const VERSION: &str = "0.1.1-redpill.12";

    fn held(access: &str) -> Held {
        let mut held = Held::from_secret(access);
        held.refresh = Some("1//refresh-secret".into());
        held.expires_at = Some(NOW + 3_600_000);
        held.account_id = Some("acct-1".into());
        held.client_id = Some("client".into());
        held.client_secret = Some("client-secret".into());
        held
    }

    fn file<'a>(grant: &'a HarnessGrant, path: &str) -> &'a GrantWrite {
        &grant.files.iter().find(|f| f.path == path).unwrap_or_else(|| panic!("no {path} in {grant:?}")).write
    }

    #[test]
    fn claude_and_codex_get_the_access_token_alone_and_never_the_refresh_token() {
        let claude = grant_of("Claude Code", "Claude Max", &held("sk-ant-oat01-access"), 4, NOW).unwrap();
        assert_eq!((claude.harness.as_str(), claude.account.as_str(), claude.version), ("claude-code", "Claude Max", 4));
        let GrantWrite::Key { key, value } = file(&claude, "{home}/.claude/.credentials.json") else { panic!("a key of the file") };
        assert_eq!(key, "claudeAiOauth");
        assert_eq!((value["accessToken"].as_str(), value["refreshToken"].as_str(), value["expiresAt"].as_i64()), (Some("sk-ant-oat01-access"), Some(""), Some(NOW + 3_600_000)));
        assert!(!value.to_string().contains("refresh-secret"));

        let jwt = format!("{NO_SIGNATURE_HEADER}.eyJodHRwczovL2FwaS5vcGVuYWkuY29tL2F1dGgiOnsiY2hhdGdwdF9wbGFuX3R5cGUiOiJwcm8ifX0.sig");
        let codex = grant_of("codex", "Codex Pro", &held(&jwt), 7, NOW).unwrap();
        let GrantWrite::Whole { body } = file(&codex, "{home}/auth.json") else { panic!("the whole file") };
        let auth: Value = serde_json::from_str(body).unwrap();
        assert_eq!((auth["tokens"]["access_token"].as_str(), auth["tokens"]["refresh_token"].as_str(), auth["tokens"]["account_id"].as_str()), (Some(jwt.as_str()), Some(""), Some("acct-1")));
        assert!(auth["OPENAI_API_KEY"].is_null() && !body.contains("refresh-secret"));
        let id_token = auth["tokens"]["id_token"].as_str().unwrap();
        assert_eq!(id_token.split('.').nth(1), jwt.split('.').nth(1), "Codex reads its plan from the access token's own claims");
        // A token that is not a JWT still gives an id_token Codex can read.
        assert_eq!(id_token_of("opaque").split('.').nth(1), Some("e30"));
    }

    /// codex-cli 0.173.0 refuses an `auth.json` whose `id_token` has an
    /// empty signature part: every part of one made here is whole base64url.
    #[test]
    fn codex_is_given_a_whole_id_token_and_the_providers_own_where_it_is_held() {
        let jwt = format!("{NO_SIGNATURE_HEADER}.eyJodHRwczovL2FwaS5vcGVuYWkuY29tL2F1dGgiOnsiY2hhdGdwdF9wbGFuX3R5cGUiOiJwcm8ifX0.sig");
        for access in [jwt.as_str(), "opaque", "a.b", "x..y", "sk-not.a.jwt!"] {
            let made = codex_id_token(&held(access), NOW);
            let parts: Vec<&str> = made.split('.').collect();
            assert_eq!(parts.len(), 3, "{made}");
            for part in &parts {
                assert!(!part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'), "{made}");
                let bytes = crate::signed_in::base64url(part).unwrap_or_else(|| panic!("{part} of {made}"));
                assert!(!bytes.is_empty(), "{made}");
            }
            let header: Value = serde_json::from_slice(&crate::signed_in::base64url(parts[0]).unwrap()).unwrap();
            assert_eq!(header["alg"], "none");
            let claims: Value = serde_json::from_slice(&crate::signed_in::base64url(parts[1]).unwrap()).unwrap();
            assert!(claims.is_object(), "{made}");
            assert!(crate::signed_in::whole_jwt(&made), "{made}");
        }
        // The plan Codex reads, from the access token's claims.
        let made = codex_id_token(&held(&jwt), NOW);
        let claims: Value = serde_json::from_slice(&crate::signed_in::base64url(made.split('.').nth(1).unwrap()).unwrap()).unwrap();
        assert_eq!(claims["https://api.openai.com/auth"]["chatgpt_plan_type"], "pro");

        // The provider's own id token, where the sign-in holds a whole one,
        // is given as it is.
        let own = format!("{NO_SIGNATURE_HEADER}.eyJlbWFpbCI6ImFAYi5jIn0.c2lnbmVk");
        let mut with_own = held(&jwt);
        with_own.read_claims(Some(&own), true);
        assert_eq!(with_own.id_token.as_deref(), Some(own.as_str()));
        let codex = grant_of("codex", "Codex Pro", &with_own, 1, NOW).unwrap();
        let GrantWrite::Whole { body } = file(&codex, "{home}/auth.json") else { panic!("the whole file") };
        let auth: Value = serde_json::from_str(body).unwrap();
        assert_eq!(auth["tokens"]["id_token"].as_str(), Some(own.as_str()));
        // One with an empty part is not kept: Codex is given one made here.
        let mut broken = held(&jwt);
        broken.read_claims(Some(&format!("{NO_SIGNATURE_HEADER}.eyJlbWFpbCI6ImFAYi5jIn0.")), true);
        assert_eq!(broken.id_token, None);
        assert!(crate::signed_in::whole_jwt(&codex_id_token(&broken, NOW)));
    }

    /// A kept id token that has lapsed (a renewal brought a new access
    /// token and no id token) is never handed to Codex: it is given one
    /// made of the access token instead. One that has not lapsed is still
    /// the one given.
    #[test]
    fn codex_is_never_handed_a_lapsed_id_token() {
        let jwt = format!("{NO_SIGNATURE_HEADER}.eyJodHRwczovL2FwaS5vcGVuYWkuY29tL2F1dGgiOnsiY2hhdGdwdF9wbGFuX3R5cGUiOiJwcm8ifX0.sig");
        let made = id_token_of(&jwt);
        // {"exp":1700000000,...}: lapsed at NOW (1_800_000_000 s).
        let lapsed = format!("{NO_SIGNATURE_HEADER}.eyJleHAiOjE3MDAwMDAwMDAsImVtYWlsIjoiYUBiLmMifQ.c2lnbmVk");
        let mut with_lapsed = held(&jwt);
        with_lapsed.read_claims(Some(&lapsed), true);
        assert_eq!(with_lapsed.id_token.as_deref(), Some(lapsed.as_str()), "kept: it is checked when it is given");
        assert_eq!(codex_id_token(&with_lapsed, NOW), made);
        let codex = grant_of("codex", "Codex Pro", &with_lapsed, 1, NOW).unwrap();
        let GrantWrite::Whole { body } = file(&codex, "{home}/auth.json") else { panic!("the whole file") };
        let auth: Value = serde_json::from_str(body).unwrap();
        assert_eq!(auth["tokens"]["id_token"].as_str(), Some(made.as_str()));
        // {"exp":1900000000,...}: good at NOW, and preferred.
        let current = format!("{NO_SIGNATURE_HEADER}.eyJleHAiOjE5MDAwMDAwMDAsImVtYWlsIjoiYUBiLmMifQ.c2lnbmVk");
        let mut with_current = held(&jwt);
        with_current.read_claims(Some(&current), true);
        assert_eq!(codex_id_token(&with_current, NOW), current);
        // The same one, once its time has come, is not.
        assert_eq!(codex_id_token(&with_current, 1_900_000_000_000), made);
    }

    /// An access token as Codex reads one: unsigned, its claims as given.
    fn codex_jwt(claims: &str) -> String {
        use base64::Engine as _;
        format!("{NO_SIGNATURE_HEADER}.{}.sig", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(claims))
    }

    /// Every grant of one Codex token writes the same `auth.json`, whenever
    /// it is made: `last_refresh` is when the token was issued, never the
    /// turn's own time, so a node holding it skips the write. A token whose
    /// `exp` Codex cannot read, or that names no time it was issued (or one
    /// still to come), is stamped `now`.
    #[test]
    fn codex_grants_of_one_token_are_byte_identical_across_turns() {
        let auth_json = |harness: &str, signed_in: &Held, version: u64, now: Millis| {
            let grant = grant_of(harness, "Codex Pro", signed_in, version, now).unwrap();
            let GrantWrite::Whole { body } = file(&grant, "{home}/auth.json") else { panic!("the whole file") };
            body.clone()
        };
        let issued = held(&codex_jwt(r#"{"iat":1799990000,"exp":1800003600,"https://api.openai.com/auth":{"chatgpt_plan_type":"pro"}}"#));
        let first = auth_json("codex", &issued, 7, NOW);
        for later in [NOW + 1_000, NOW + 61_000, NOW + 30 * 60_000] {
            assert_eq!(auth_json("codex", &issued, 7, later), first, "at {later}");
        }
        let auth: Value = serde_json::from_str(&first).unwrap();
        assert_eq!(auth["last_refresh"].as_str(), Some(rfc3339(1_799_990_000_000).as_str()));
        // Codex Security, on its own grant of the same token, alike.
        assert_eq!(auth_json(pill_proto::api::CODEX_SECURITY, &issued, 3, NOW + 5_000), first);

        // Renewed: a new token, issued later, gives a new file.
        let renewed = held(&codex_jwt(r#"{"iat":1800001000,"exp":1800010000}"#));
        let next: Value = serde_json::from_str(&auth_json("codex", &renewed, 8, NOW + 2_000_000)).unwrap();
        assert_eq!(next["last_refresh"].as_str(), Some(rfc3339(1_800_001_000_000).as_str()));

        // `now`: not a JWT; an `exp` that reads but no `iat` it can use
        // (none, one still to come, not above zero, not a whole number, too
        // large to be a time); an `iat` with no `exp` Codex reads.
        let fallbacks = [
            "opaque".to_owned(),
            codex_jwt(r#"{"exp":1800003600}"#),
            codex_jwt(r#"{"iat":1900000000,"exp":1900003600}"#),
            codex_jwt(r#"{"iat":0,"exp":1800003600}"#),
            codex_jwt(r#"{"iat":-5,"exp":1800003600}"#),
            codex_jwt(r#"{"iat":"1799990000","exp":1800003600}"#),
            codex_jwt(r#"{"iat":1799990000.5,"exp":1800003600}"#),
            codex_jwt(r#"{"iat":9223372036854775807,"exp":1800003600}"#),
            codex_jwt(r#"{"iat":1799990000}"#),
            codex_jwt(r#"{"iat":1799990000,"exp":"1800003600"}"#),
            codex_jwt(r#"{"iat":1799990000,"exp":9223372036854775807}"#),
        ];
        for access in &fallbacks {
            assert_eq!(codex_last_refresh(&held(access), NOW), NOW, "{access}");
        }
        // The same `iat`, beside an `exp` that reads, is the one stamped.
        assert_eq!(codex_last_refresh(&held(&codex_jwt(r#"{"iat":1799990000,"exp":1800003600}"#)), NOW), 1_799_990_000_000);
    }

    #[test]
    fn antigravity_gets_its_own_token_file_and_settings() {
        let grant = grant_of("agy", "Antigravity", &held("ya29.access"), 2, NOW).unwrap();
        assert_eq!(grant.harness, "antigravity");
        let GrantWrite::Whole { body } = file(&grant, "{home}/.gemini/antigravity-acp/acp_token.json") else { panic!("whole") };
        let token: Value = serde_json::from_str(body).unwrap();
        assert_eq!((token["access_token"].as_str(), token["client_id"].as_str()), (Some("ya29.access"), Some("client")));
        // `from_authorized_user_info` reads `token`: without it the token reads as lapsed.
        assert_eq!(token["token"].as_str(), Some("ya29.access"));
        // Google's own token endpoint, where the sign-in names none.
        assert_eq!(token["token_uri"].as_str(), Some("https://oauth2.googleapis.com/token"));
        assert_eq!((token["refresh_token"].as_str(), token["client_secret"].as_str()), (Some("1//refresh-secret"), Some("client-secret")));
        // Seconds, in UTC, with a `Z`: what google-auth parses.
        let expiry = token["expiry"].as_str().unwrap();
        assert_eq!(expiry, rfc3339(NOW + 3_600_000));
        assert!(expiry.ends_with('Z') && !expiry.contains('.') && expiry.len() == "2027-01-15T08:00:00Z".len(), "{expiry}");
        // A sign-in whose grant is not known (kept before it was recorded)
        // names no scopes: a renewal asking for one never granted (`aicode`)
        // would be refused with `invalid_scope`.
        assert!(token.get("scopes").is_none(), "{token}");
        // Its `auth` key alone: the review policy the node's settings write
        // beside it is kept, never written over each turn.
        assert!(*file(&grant, "{home}/.gemini/antigravity-acp/settings.json") == GrantWrite::Key { key: "auth".into(), value: json!({ "type": "oauth-personal" }) }, "its `auth` key alone");

        // What was granted is named, over the renewal scope it was kept with.
        let mut granted = held("ya29.access");
        granted.granted_scope = Some("https://www.googleapis.com/auth/cloud-platform https://www.googleapis.com/auth/aicode".into());
        granted.scope = Some("https://other.example/renew".into());
        let grant = grant_of("antigravity", "Antigravity", &granted, 3, NOW).unwrap();
        let GrantWrite::Whole { body } = file(&grant, "{home}/.gemini/antigravity-acp/acp_token.json") else { panic!("whole") };
        let token: Value = serde_json::from_str(body).unwrap();
        assert_eq!(token["scopes"], json!(["https://www.googleapis.com/auth/cloud-platform", "https://www.googleapis.com/auth/aicode"]));

        // A scope held with the sign-in is used as held; a token URL too.
        let mut scoped = held("ya29.access");
        scoped.scope = Some(" https://a.example/x  https://a.example/y ".into());
        scoped.token_url = Some("https://tokens.example/token".into());
        let grant = grant_of("antigravity", "Antigravity", &scoped, 3, NOW).unwrap();
        let GrantWrite::Whole { body } = file(&grant, "{home}/.gemini/antigravity-acp/acp_token.json") else { panic!("whole") };
        let token: Value = serde_json::from_str(body).unwrap();
        assert_eq!(token["scopes"], json!(["https://a.example/x", "https://a.example/y"]));
        assert_eq!(token["token_uri"].as_str(), Some("https://tokens.example/token"));
    }

    #[test]
    fn the_antigravity_descriptor_asks_for_every_scope_its_server_renews_with() {
        let descriptor: Value = serde_json::from_str(include_str!("../../../providers/google-antigravity.json")).unwrap();
        let asked: Vec<&str> = descriptor["oauth"]["scopes"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        for scope in ANTIGRAVITY_SCOPES {
            assert!(asked.contains(scope), "{scope} is asked for at sign-in: {asked:?}");
        }
    }

    #[test]
    fn a_retired_gemini_cli_harness_is_granted_nothing() {
        assert!(grant_of("acp.gemini", "Gemini", &held("ya29.gemini"), 5, NOW).is_none());
    }

    #[test]
    fn nothing_is_granted_that_cannot_be_used() {
        let mut lapsed = held("tok");
        lapsed.expires_at = Some(NOW - 1);
        assert!(grant_of("claude-code", "a", &lapsed, 1, NOW).is_none());
        assert!(grant_of("claude-code", "a", &held(PENDING), 1, NOW).is_none());
        assert!(grant_of("pi", "a", &held("tok"), 1, NOW).is_none(), "an API-only harness has no account of its own");
        let mut lapsed_oc = held("oc-access");
        lapsed_oc.expires_at = Some(NOW - 1);
        assert!(grant_of("opencode", "a", &lapsed_oc, 1, NOW).is_none(), "a lapsed OpenCode sign-in is never granted");
        let back = revoked("claude", "a", 3);
        assert!(back.revoked && back.files.is_empty() && back.harness == "claude-code");
    }

    fn account(name: &str, kind: AccountKind, provider: &str) -> Account {
        serde_json::from_value(json!({ "name": name, "kind": kind, "provider": provider, "format": "messages", "address": "https://x", "credential": format!("account:{name}"), "state": "ok", "rev": 1, "created_rev": 1 })).unwrap()
    }

    /// P1-2: OpenCode on its account and an API provider at once. A turn
    /// (or a system job) routed to the provider keeps the account's grant on
    /// the node while the account is still one of its sources
    /// ([`pill_proto::api::keeps_account_grant`]); once the account is no
    /// longer among them, the grant is taken back as ever.
    #[tokio::test]
    async fn a_turn_off_a_multi_source_harnesss_account_keeps_its_grant_while_the_account_is_a_source() {
        let grants = Grants::default();
        let node = NodeId::parse("nod_01JD0000000000000000000001").unwrap();
        let accounts = vec![account("OpenCode", AccountKind::SignIn, "opencode"), account("Router", AccountKind::Key, "custom")];
        let mut full = Routing::default();
        full.harness_sources.insert("opencode".into(), pill_proto::api::MultiHarnessSources { account: true, pill_router: false, providers: vec!["Router".into()] });
        let narrowed = pill_proto::api::routing_for_turn("opencode", Some("glm-5.3"), Some("api:Router"), &full, &accounts, None).into_owned();
        assert_eq!(pill_proto::api::harness_auth("opencode", &narrowed, &accounts).api(), Some("Router"));
        assert!(pill_proto::api::keeps_account_grant("opencode", &full, &narrowed, &accounts));
        let out = || Sent { account: "OpenCode".into(), version: 3, last_turn: NOW, leased: None };
        grants.out.lock().unwrap().insert((node.clone(), "opencode".into()), out());
        let kept = TurnOf { keeps_grant: true, ..TurnOf::default() };
        let (auth, back) = grants.for_turn(None, &node, "opencode", &narrowed, &accounts, kept, NOW).await;
        assert_eq!((auth, back), (Ok(TurnAuth::Api), None), "the account's grant stays on the node");
        assert_eq!(grants.version_out(&node, "opencode"), Some(3));
        // The account's own turn narrows to it: nothing to keep.
        let on_account = pill_proto::api::routing_for_turn("opencode", Some("glm-5.3"), Some("account"), &full, &accounts, None).into_owned();
        assert!(!pill_proto::api::keeps_account_grant("opencode", &full, &on_account, &accounts));
        // The account no longer a source: a turn on the provider takes it back.
        full.harness_sources.insert("opencode".into(), pill_proto::api::MultiHarnessSources { account: false, pill_router: false, providers: vec!["Router".into()] });
        let narrowed = pill_proto::api::routing_for_turn("opencode", Some("glm-5.3"), None, &full, &accounts, None).into_owned();
        assert!(!pill_proto::api::keeps_account_grant("opencode", &full, &narrowed, &accounts));
        let (auth, back) = grants.for_turn(None, &node, "opencode", &narrowed, &accounts, TurnOf::default(), NOW).await;
        assert_eq!(auth, Ok(TurnAuth::Api));
        assert!(back.is_some_and(|b| b.revoked && b.harness == "opencode" && b.version == 4), "taken back");
        assert_eq!(grants.version_out(&node, "opencode"), None);
        // A single-source harness never keeps one.
        assert!(!pill_proto::api::keeps_account_grant("claude-code", &full, &full, &accounts));
    }

    #[tokio::test]
    async fn a_turn_runs_on_its_account_or_through_the_gateway_and_a_grant_out_is_taken_back() {
        let grants = Grants::default();
        let node = NodeId::parse("nod_01JD0000000000000000000001").unwrap();
        let accounts = vec![account("Claude Max", AccountKind::SignIn, "claude"), account("Router", AccountKind::Key, "custom")];
        let mut routing = Routing::default();
        // An API-only harness: through the gateway, on its provider; with none, refused.
        let (auth, _) = grants.for_turn(None, &node, "pi", &routing, &accounts, TurnOf::default(), NOW).await;
        assert!(auth.is_err(), "{auth:?}");
        let mut pi = routing.clone();
        pi.harnesses.insert("pi".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("Router".into()) });
        let (auth, back) = grants.for_turn(None, &node, "pi", &pi, &accounts, TurnOf::default(), NOW).await;
        assert_eq!((auth, back), (Ok(TurnAuth::Api), None));
        // OpenCode is an account harness: with no account at the hub, its
        // node's own sign-in; on its provider, through the gateway, with
        // whatever the hub granted it taken back.
        let (auth, back) = grants.for_turn(None, &node, "opencode", &routing, &accounts, TurnOf::default(), NOW).await;
        assert_eq!(auth, Ok(TurnAuth::Account { grant: None }));
        assert!(back.is_some_and(|b| b.revoked && b.harness == "opencode"));
        let mut opencode = routing.clone();
        opencode.harnesses.insert("opencode".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("Router".into()) });
        // Told already since its node was welcomed: nothing more to take back.
        assert_eq!(grants.for_turn(None, &node, "opencode", &opencode, &accounts, TurnOf::default(), NOW).await, (Ok(TurnAuth::Api), None));
        grants.node_welcomed(&node, VERSION);
        let (auth, back) = grants.for_turn(None, &node, "opencode", &opencode, &accounts, TurnOf::default(), NOW).await;
        assert_eq!(auth, Ok(TurnAuth::Api));
        assert!(back.is_some_and(|b| b.revoked && b.harness == "opencode"));
        // Claude Code on its account, with no feed to hold it: its own sign-in on the node.
        let (auth, _) = grants.for_turn(None, &node, "claude-code", &routing, &accounts, TurnOf::default(), NOW).await;
        assert_eq!(auth, Ok(TurnAuth::Account { grant: None }));
        // A grant out, then the harness moved to an API provider: taken back.
        grants.out.lock().unwrap().insert((node.clone(), "claude-code".into()), Sent { account: "Claude Max".into(), version: 5, last_turn: NOW, leased: None });
        routing.harnesses.insert("claude-code".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("Router".into()) });
        let (auth, back) = grants.for_turn(None, &node, "claude-code", &routing, &accounts, TurnOf::default(), NOW).await;
        assert_eq!(auth, Ok(TurnAuth::Api));
        let back = back.expect("taken back");
        assert!(back.revoked && back.version == 6 && back.account == "Claude Max");
        assert_eq!(grants.version_out(&node, "claude-code"), None);
    }

    struct Scratch(std::path::PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A feed over `views`, holding each `(credential, sign-in)` given.
    fn feed_of(views: &[&Account], held: &[(&str, Held)]) -> (Scratch, Arc<crate::keys::Keys>, Arc<Feed>) {
        static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("pill-hub-grants-{}-{}", std::process::id(), MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Arc::new(crate::keys::Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        for (name, sign_in) in held {
            keys.put_secret(name, &sign_in.to_secret(), NOW).unwrap();
        }
        let feed = Feed::for_tests(&dir, keys.clone(), Arc::new(crate::clock::ManualClock::at(NOW)), views.iter().map(|a| a.view(0)).collect());
        (Scratch(dir), keys, feed)
    }

    // --- R1/M3 of #18886: no fallback on a node that says its grants ----

    /// A node welcomed on [`VERSION`] that said a leased grant with a turn
    /// before: it says the grant of every turn.
    fn says_its_grants(grants: &Grants, node: &NodeId) {
        grants.node_welcomed(node, VERSION);
        grants.note_turn_grant(node, &bound("ag-earlier", "tok-earlier"));
        assert!(grants.node_reports_grants(node));
    }

    /// R1: thread 1 is handed Account A's lease for m1, but its process's
    /// sign-in moved while it started, so its node (one that says the grant
    /// each turn ran on) says none with the failure. The hub did lease that
    /// turn, so it is a leased failure, tried again at once with A left out
    /// of that turn's next leases alone (Review 1 P2-1: never None, which
    /// the runner takes for a turn on no lease). A is never blamed: nobody
    /// is told, the node's lease is left as it is, no other thread's lease
    /// leaves A out, and what thread 1 was handed for m1 is accounted for,
    /// so a second end of it is nothing.
    #[tokio::test]
    async fn a_failure_with_no_grant_from_a_node_that_says_its_grants_moves_on_without_blaming_the_handed_lease() {
        let router = Router::start(vec![leased_answer("ag-a", "tok-a", NOW + HOUR), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        let n = node();
        says_its_grants(&grants, &n);
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        let failure = TurnFailure { message: Some("m1"), ..untagged(THREAD, &n, "antigravity", LIMIT_A) };
        let reported = grants.report_failed_turn_with(failure).expect("a leased failure all the same");
        assert!(reported.rotate && !reported.banned, "tried again at once");
        reported.done.await.unwrap();
        assert!(feedback_told(&router).is_empty(), "nobody is told");
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-a".to_owned(), "tok-a".to_owned(), false)), "the node's lease is left as it is");
        let failed = |grants: &Grants| lock(&grants.failed).get(THREAD).map(|f| (f.turn.clone(), f.limited.clone(), f.banned.clone(), f.rotations, f.limit.is_some()));
        assert_eq!(failed(&grants), Some((Some("turn-1".to_owned()), vec!["ag-a".to_owned()], vec![], 1, true)), "A left out of that turn's tries alone");
        assert!(lock(&grants.recent_failed).is_empty(), "never out of every thread's");
        assert!(lock(&grants.leases).get(THREAD).is_none(), "what it was handed for m1 is accounted for");
        // A second end of it: nothing more, and no try more.
        assert!(grants.report_failed_turn_with(failure).is_none());
        assert_eq!(failed(&grants).map(|f| f.3), Some(1));
        // The turn, tried again, asks a lease with A left out; another
        // thread's turn goes on A as it is, with no call to the broker.
        let again = grants.lease_needed(&n, "antigravity", &Routing::default(), &[], &turn(THREAD, "m1"), NOW + 1_000).expect("a lease with A left out");
        assert_eq!((again.exclude_accounts, again.shared_exclusions), (vec!["ag-a".to_owned()], vec![]));
        assert_eq!(grants.lease_needed(&n, "antigravity", &Routing::default(), &[], &turn(OTHER, "o1"), NOW + 1_000), None);
        // A stale message leaves what the thread was handed for its own,
        // and is nothing.
        granted_on_lease(&grants, &n, turn(OTHER, "o1"), NOW).await;
        let stale = TurnFailure { message: Some("o0"), ..untagged(OTHER, &n, "antigravity", LIMIT_A) };
        assert!(grants.report_failed_turn_with(stale).is_none());
        assert_eq!(lock(&grants.leases).get(OTHER).and_then(|h| h.message.clone()).as_deref(), Some("o1"));
        assert!(lock(&grants.failed).get(OTHER).is_none());
        assert_eq!(leases(&router).len(), 1, "never leased again");
    }

    /// The same, turned away by Google (a ban) or with its token refused:
    /// still never reported, and the handed account is left out of the
    /// turn's tries at once as limited, never as banned (the hub cannot say
    /// the ban was that account's). Once the turn's tries at once are
    /// spent, it is not tried again at once.
    #[tokio::test]
    async fn a_ban_or_refusal_with_no_grant_from_a_node_that_says_its_grants_bans_nobody_and_tries_are_bounded() {
        let router = Router::start(vec![leased_answer("ag-a", "tok-a", NOW + HOUR), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        let n = node();
        says_its_grants(&grants, &n);
        for (thread, error, banned) in [(THREAD, "403 PERMISSION_DENIED: TOS_VIOLATION", true), (OTHER, "HTTP 401 Unauthorized", false)] {
            granted_on_lease(&grants, &n, turn(thread, "m1"), NOW).await;
            let reported = grants.report_failed_turn_with(TurnFailure { message: Some("m1"), ..untagged(thread, &n, "antigravity", error) }).expect(error);
            assert_eq!((reported.rotate, reported.banned), (true, banned), "{error}");
            let failed = lock(&grants.failed).get(thread).map(|f| (f.limited.clone(), f.banned.clone(), f.limit.is_some()));
            assert_eq!(failed, Some((vec!["ag-a".to_owned()], vec![], false)), "{error}");
        }
        assert!(feedback_told(&router).is_empty(), "nobody is told");
        assert!(lock(&grants.recent_failed).is_empty());
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-a".to_owned(), "tok-a".to_owned(), false)));
        // Its tries at once spent: no more.
        let spent = "thr_01JD0000000000000000000008";
        granted_on_lease(&grants, &n, turn(spent, "m1"), NOW).await;
        lock(&grants.failed).insert(spent.to_owned(), Failed { turn: Some("turn-1".into()), rotations: MOST_ROTATIONS, ..Failed::default() });
        let reported = grants.report_failed_turn_with(TurnFailure { message: Some("m1"), ..untagged(spent, &n, "antigravity", LIMIT_A) }).expect("a leased failure");
        assert!(!reported.rotate, "past MOST_ROTATIONS");
        assert!(feedback_told(&router).is_empty());
    }

    /// M3: a process whose sign-in moved stays Busy, and its next turn
    /// (handed no message, begun by itself) fails with no grant said, on a
    /// node that says its grants. A thread handed a lease on that node is
    /// still a leased failure (never its model limited for everyone), but
    /// is never tried again at once (it would only loop on that process),
    /// nothing is blamed or left out, and the node's lease stays unspoiled.
    /// A thread handed nothing there is no leased failure at all.
    #[tokio::test]
    async fn an_untagged_failure_with_no_grant_from_a_node_that_says_its_grants_blames_nothing() {
        let router = Router::start(vec![leased_answer("ag-a", "tok-a", NOW + HOUR), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        let n = node();
        says_its_grants(&grants, &n);
        granted_on_lease(&grants, &n, TurnOf { message: None, ..turn(THREAD, "m1") }, NOW).await;
        granted_on_lease(&grants, &n, turn(OTHER, "o1"), NOW).await;
        for thread in [THREAD, OTHER] {
            for error in [LIMIT_A, "HTTP 401 Unauthorized", "403 TOS_VIOLATION"] {
                let reported = grants.report_failed_turn_with(untagged(thread, &n, "antigravity", error)).unwrap_or_else(|| panic!("{thread}: {error}: a leased failure"));
                assert!(!reported.rotate, "{thread}: {error}: never tried again at once");
                reported.done.await.unwrap();
            }
        }
        assert!(feedback_told(&router).is_empty(), "nobody is told");
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-a".to_owned(), "tok-a".to_owned(), false)), "the node's lease is left as it is");
        assert!(lock(&grants.failed).is_empty() && lock(&grants.recent_failed).is_empty(), "no account left out");
        assert!(lock(&grants.leases).get(THREAD).is_some() && lock(&grants.leases).get(OTHER).is_some(), "nothing accounted for");
        assert_eq!(grants.lease_needed(&n, "antigravity", &Routing::default(), &[], &turn(OTHER, "o2"), NOW + 1_000), None);
        // Handed nothing, or handed on another node: no leased failure.
        let elsewhere = NodeId::parse("nod_01JD0000000000000000000002").unwrap();
        says_its_grants(&grants, &elsewhere);
        assert!(grants.report_failed_turn_with(untagged("thr_01JD0000000000000000000009", &n, "antigravity", LIMIT_A)).is_none());
        assert!(grants.report_failed_turn_with(untagged(THREAD, &elsewhere, "antigravity", LIMIT_A)).is_none());
    }

    /// A failure that says the grant it ran on, from a node that says its
    /// grants, is blamed on that grant as ever: reported, the node's lease
    /// let go, the account left out.
    #[tokio::test]
    async fn a_failure_with_its_grant_from_a_node_that_says_its_grants_is_blamed_on_it() {
        let router = Router::start(vec![leased_answer("ag-a", "tok-a", NOW + HOUR), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        let n = node();
        says_its_grants(&grants, &n);
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        let a = bound("ag-a", "tok-a");
        let reported = grants.report_failed_turn_with(TurnFailure { message: Some("m1"), grant: Some(&a), ..untagged(THREAD, &n, "antigravity", LIMIT_A) }).expect("reported against A");
        assert!(reported.rotate && !reported.banned);
        reported.done.await.unwrap();
        let told = feedback_told(&router);
        assert_eq!((told.len(), told[0].body["account_id"].as_str(), told[0].body["access_token"].as_str()), (1, Some("ag-a"), Some("tok-a")));
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-a".to_owned(), "tok-a".to_owned(), true)));
        assert_eq!(lock(&grants.failed).get(THREAD).map(|f| f.limited.clone()), Some(vec!["ag-a".to_owned()]));
        assert!(lock(&grants.recent_failed).contains_key(&(LeaseSource::Env, "ag-a".to_owned())));
    }

    /// A node that never said a leased grant (one older than them, or one
    /// that only ever said a key minted for Muse Code) is blamed as before:
    /// the lease its thread was handed for the message, or, untagged, the
    /// one it was last handed while the node still holds it.
    #[tokio::test]
    async fn a_failure_with_no_grant_from_a_node_that_never_said_one_falls_back_as_before() {
        let ok = (200, json!({ "ok": true }));
        let router = Router::start(vec![leased_answer("ag-a", "tok-a", NOW + HOUR), ok.clone()]).await;
        let grants = router.grants(None, None);
        let n = node();
        grants.node_welcomed(&n, VERSION);
        grants.note_turn_grant(&n, &TurnGrant { account: "Muse".into(), token_digest: TurnGrant::token_digest_of("mk"), auth_rejected: false });
        assert!(!grants.node_reports_grants(&n), "a key minted for Muse Code says nothing of leases");
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        granted_on_lease(&grants, &n, turn(OTHER, "o1"), NOW).await;
        // Tagged: what THREAD was handed for m1.
        let reported = grants.report_failed_turn_with(TurnFailure { message: Some("m1"), ..untagged(THREAD, &n, "antigravity", LIMIT_A) }).expect("reported");
        reported.done.await.unwrap();
        assert_eq!(feedback_told(&router)[0].body["account_id"].as_str(), Some("ag-a"));
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-a".to_owned(), "tok-a".to_owned(), true)));
        // Untagged: the lease OTHER was last handed, while the node holds it.
        router.answer(vec![leased_answer("ag-b", "tok-b", NOW + HOUR), ok]);
        granted_on_lease(&grants, &n, TurnOf { message: None, ..turn(OTHER, "o1") }, NOW + 1_000).await;
        let reported = grants.report_failed_turn_with(untagged(OTHER, &n, "antigravity", LIMIT_A)).expect("reported untagged");
        reported.done.await.unwrap();
        let told = feedback_told(&router);
        assert_eq!((told.len(), told[1].body["account_id"].as_str()), (2, Some("ag-b")));
    }

    /// Whether a node says its grants is kept while it is welcomed again on
    /// the same version, and learnt again on another (an update, or one
    /// back to before it said them): until it says a leased grant again, a
    /// failure with none falls back as before. Forgotten with the node.
    #[tokio::test]
    async fn a_node_welcomed_on_another_version_is_learnt_again() {
        let router = Router::start(vec![leased_answer("ag-a", "tok-a", NOW + HOUR), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        let n = node();
        let other = NodeId::parse("nod_01JD0000000000000000000002").unwrap();
        says_its_grants(&grants, &n);
        says_its_grants(&grants, &other);
        grants.node_welcomed(&n, VERSION);
        assert!(grants.node_reports_grants(&n), "back on the same version: kept");
        grants.node_welcomed(&n, "0.1.1-redpill.1");
        assert!(!grants.node_reports_grants(&n), "back on another: learnt again");
        assert!(grants.node_reports_grants(&other), "another node's is its own");
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        let reported = grants.report_failed_turn_with(TurnFailure { message: Some("m1"), ..untagged(THREAD, &n, "antigravity", LIMIT_A) }).expect("falls back as before");
        reported.done.await.unwrap();
        assert_eq!(feedback_told(&router).len(), 1);
        // Learnt again from the grant a failure says, too.
        let _ = grants.report_failed_turn_with(TurnFailure { grant: Some(&bound("ag-a", "tok-a")), stopped: true, ..untagged(THREAD, &n, "antigravity", LIMIT_A) });
        assert!(grants.node_reports_grants(&n));
        grants.forget_node(&other);
        assert!(!grants.node_reports_grants(&other), "forgotten with the node");
    }

    fn not_renewable(access: &str, expires_at: Millis) -> Held {
        let mut held = Held::from_secret(access);
        held.expires_at = Some(expires_at);
        held
    }

    fn node() -> NodeId {
        NodeId::parse("nod_01JD0000000000000000000001").unwrap()
    }

    fn on_api(provider: &str) -> Routing {
        let mut routing = Routing::default();
        routing.harnesses.insert("claude-code".into(), HarnessAuth { mode: AuthMode::Api, provider: Some(provider.into()) });
        routing
    }

    async fn granted(grants: &Grants, feed: &Feed, routing: &Routing, accounts: &[Account]) {
        let (auth, _) = grants.for_turn(Some(feed), &node(), "claude-code", routing, accounts, TurnOf::default(), NOW).await;
        assert!(matches!(auth, Ok(TurnAuth::Account { grant: Some(_) })), "{auth:?}");
    }

    fn revokes(frames: &[(NodeId, HubFrame)]) -> Vec<&HarnessGrant> {
        frames.iter().filter_map(|(_, f)| match f { HubFrame::Grant(g) if g.revoked => Some(g), _ => None }).collect()
    }

    /// The hub restarted, or the node was away when its grant was taken
    /// back: what it still holds is taken back on its next turn all the
    /// same, though the hub remembers nothing out.
    #[tokio::test]
    async fn a_turn_not_on_a_grant_takes_back_what_the_node_may_hold_remembered_or_not() {
        let claude = account("Claude Max", AccountKind::SignIn, "claude");
        let router = account("Router", AccountKind::Key, "custom");
        let (_dir, _keys, feed) = feed_of(&[&claude, &router], &[]);
        let grants = Grants::default();
        let accounts = vec![claude.clone(), router.clone()];
        // Moved to an API provider: revoked, at version 0, with nothing out.
        let (auth, back) = grants.for_turn(Some(&feed), &node(), "claude-code", &on_api("Router"), &accounts, TurnOf::default(), NOW).await;
        assert_eq!(auth, Ok(TurnAuth::Api));
        let back = back.expect("taken back with nothing remembered");
        assert!(back.revoked && back.version == 0 && back.harness == "claude-code");
        // Not set up (no sign-in, no provider naming it): the node's own sign-in, once the grant is back.
        let (auth, back) = grants.for_turn(Some(&feed), &node(), "codex", &Routing::default(), &accounts, TurnOf::default(), NOW).await;
        assert_eq!(auth, Ok(TurnAuth::Account { grant: None }));
        assert!(back.is_some_and(|b| b.revoked && b.harness == "codex"));
        // Its account signed out (nothing held): taken back, its node welcomed since.
        grants.node_welcomed(&node(), VERSION);
        let (auth, back) = grants.for_turn(Some(&feed), &node(), "claude-code", &Routing::default(), &accounts, TurnOf::default(), NOW).await;
        assert_eq!(auth, Ok(TurnAuth::Account { grant: None }));
        assert!(back.is_some_and(|b| b.revoked && b.account == "Claude Max"));
        // Its account gone from what the gateway holds: taken back.
        let (_dir2, _keys2, empty) = feed_of(&[], &[]);
        grants.node_welcomed(&node(), VERSION);
        let (_, back) = grants.for_turn(Some(&empty), &node(), "claude-code", &Routing::default(), &accounts, TurnOf::default(), NOW).await;
        assert!(back.is_some_and(|b| b.revoked));
        // A harness with no account of its own holds no grant: nothing sent.
        let mut pi = Routing::default();
        pi.harnesses.insert("pi".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("Router".into()) });
        assert_eq!(grants.for_turn(Some(&feed), &node(), "pi", &pi, &accounts, TurnOf::default(), NOW).await, (Ok(TurnAuth::Api), None));
        // M2: Pi with no provider at all, or one that is gone: refused.
        for (harness, routing) in [("pi", Routing::default()), ("pi", on_api("Gone"))] {
            let (auth, back) = grants.for_turn(Some(&feed), &node(), harness, &routing, &[], TurnOf::default(), NOW).await;
            assert!(auth.expect_err("refused").contains("has none it can run on"), "{harness}");
            assert!(back.is_none());
        }
        // OpenCode with nothing set up at the hub runs on its node's own
        // sign-in, as any account harness does.
        assert_eq!(grants.for_turn(Some(&feed), &node(), "opencode", &Routing::default(), &[], TurnOf::default(), NOW).await.0, Ok(TurnAuth::Account { grant: None }));
        // A harness a member added keeps its own sign-in on the node: run on
        // that. Muse Code with no account at the hub runs on the sign-in its
        // node keeps, as an account harness does, once any grant is back.
        // Put on API with its provider gone: refused.
        assert_eq!(grants.for_turn(Some(&feed), &node(), "the first harness", &Routing::default(), &[], TurnOf::default(), NOW).await, (Ok(TurnAuth::Api), None));
        let (auth, back) = grants.for_turn(Some(&feed), &node(), "muse", &Routing::default(), &[], TurnOf::default(), NOW).await;
        assert_eq!(auth, Ok(TurnAuth::Account { grant: None }));
        assert!(back.is_some_and(|b| b.revoked && b.harness == "muse"));
        let mut gone = Routing::default();
        gone.harnesses.insert("the first harness".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("Gone".into()) });
        assert!(grants.for_turn(Some(&feed), &node(), "the first harness", &gone, &[], TurnOf::default(), NOW).await.0.is_err());
    }

    /// Codex Security shares Codex's ChatGPT sign-in, on a grant of its
    /// own: its home gets the access token alone (never the refresh token
    /// the hub keeps), granted, versioned and taken back apart from
    /// Codex's, so the two never race to spend one refresh token. On an
    /// Antigravity, Google or Gemini provider it is refused, never run.
    #[tokio::test]
    async fn codex_security_shares_codexs_sign_in_on_an_access_token_grant_of_its_own() {
        let chatgpt = account("ChatGPT", AccountKind::SignIn, "codex");
        let jwt = format!("{NO_SIGNATURE_HEADER}.eyJodHRwczovL2FwaS5vcGVuYWkuY29tL2F1dGgiOnsiY2hhdGdwdF9wbGFuX3R5cGUiOiJwcm8ifX0.sig");
        let (_dir, _keys, feed) = feed_of(&[&chatgpt], &[("account:ChatGPT", held(&jwt))]);
        let grants = Grants::default();
        let accounts = vec![chatgpt.clone()];
        let mut out: Vec<HarnessGrant> = Vec::new();
        for harness in ["codex", "codex-security"] {
            let (auth, back) = grants.for_turn(Some(&feed), &node(), harness, &Routing::default(), &accounts, TurnOf::default(), NOW).await;
            let Ok(TurnAuth::Account { grant: Some(grant) }) = auth else { panic!("{harness}: {auth:?}") };
            assert!(back.is_none(), "{harness}");
            out.push(grant);
        }
        assert_eq!((out[0].harness.as_str(), out[1].harness.as_str()), ("codex", "codex-security"));
        assert_eq!(out[1].account, "ChatGPT", "Codex's own sign-in");
        let GrantWrite::Whole { body } = file(&out[1], "{home}/auth.json") else { panic!("the whole file") };
        let auth: Value = serde_json::from_str(body).unwrap();
        assert_eq!((auth["tokens"]["access_token"].as_str(), auth["tokens"]["refresh_token"].as_str()), (Some(jwt.as_str()), Some("")));
        assert!(!body.contains("refresh-secret"), "never the refresh token");
        // Before its node sleeps, Codex Security's grant is taken back
        // beside Codex's, each at its own next version.
        let plan = grants.plan_revoke_node(&node());
        let revoked: Vec<(&str, &str, u64)> = plan
            .frames
            .iter()
            .filter_map(|f| match f { HubFrame::Grant(g) if g.revoked && g.harness.starts_with("codex") => Some((g.harness.as_str(), g.account.as_str(), g.version)), _ => None })
            .collect();
        assert_eq!(revoked, [("codex", "ChatGPT", out[0].version + 1), ("codex-security", "ChatGPT", out[1].version + 1)]);
        // On a Google provider: refused, and what was granted taken back.
        let google: Account = serde_json::from_value(json!({
            "name": "Google", "kind": "key", "provider": "api-custom", "format": "openai", "address": "https://generativelanguage.googleapis.com/v1beta/openai",
            "credential": "account:Google", "state": "ok", "rev": 1, "created_rev": 1, "api": { "preset": "custom", "label": "Google", "wire": "openai_compatible" },
        }))
        .unwrap();
        let mut routing = Routing::default();
        routing.harnesses.insert("codex-security".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("Google".into()) });
        let (auth, back) = grants.for_turn(Some(&feed), &node(), "codex-security", &routing, &[chatgpt, google], TurnOf::default(), NOW).await;
        assert!(auth.expect_err("refused").starts_with("AntigravityModelBlocked: "));
        assert!(back.is_some_and(|b| b.revoked && b.harness == "codex-security"));
    }

    fn muse_held(key: Option<&str>, expires_at: Millis) -> Held {
        let mut held = not_renewable("meta-oidc-secret", expires_at);
        held.provider = Some("muse".into());
        held.api_key = key.map(str::to_owned);
        held.api_base_url = key.map(|_| "https://api.meta.ai/v1".to_owned());
        held
    }

    /// OpenCode's staging grant: the access token, its lapse, the console
    /// and the org, exactly as the node's OpenCode takes them; never the
    /// refresh token, the client or anything of the person.
    #[test]
    fn opencode_is_granted_its_staging_file_with_the_access_token_alone() {
        let mut oc = held("oc-access-1");
        oc.refresh = Some("oc-refresh-secret".into());
        oc.account_id = Some("org_01ABC".into());
        oc.org_name = Some("Personal".into());
        oc.provider = Some("opencode".into());
        oc.tier = Some("opencode-go".into());
        let grant = grant_of("OpenCode", "OpenCode Go", &oc, 7, NOW).unwrap();
        assert_eq!((grant.harness.as_str(), grant.account.as_str(), grant.version, grant.expires_at, grant.revoked), ("opencode", "OpenCode Go", 7, Some(NOW + 3_600_000), false));
        assert_eq!(grant.files.len(), 1);
        let GrantWrite::Whole { body } = file(&grant, "{home}/xdg/state/pill-opencode-grant.json") else { panic!("the whole file") };
        let value: Value = serde_json::from_str(body).unwrap();
        assert_eq!(
            value,
            json!({
                "schema_version": 1,
                "id": "cred_pill_hub_OpenCode_Go_v7",
                "account": "OpenCode Go",
                "version": 7,
                "integrationID": "opencode",
                "methodID": "device",
                "access": "oc-access-1",
                "expires": NOW + 3_600_000,
                "server": "https://opencode.ai/console",
                "orgID": "org_01ABC",
                "orgName": "Personal"
            })
        );
        for never in ["oc-refresh-secret", "1//refresh-secret", "client-secret", "refresh", "@"] {
            assert!(!body.contains(never), "{never} in {body}");
        }
        // Nothing known of the org or the lapse: left out, never `null`.
        let mut bare = Held::from_secret("oc-access-2");
        bare.refresh = Some("r".into());
        let grant = grant_of("opencode", "a/b c", &bare, 1, NOW).unwrap();
        let GrantWrite::Whole { body } = file(&grant, "{home}/xdg/state/pill-opencode-grant.json") else { panic!("whole") };
        let value: Value = serde_json::from_str(body).unwrap();
        for absent in ["orgID", "orgName", "expires"] {
            assert!(value.get(absent).is_none(), "{absent} in {body}");
        }
        assert_eq!(value["id"], "cred_pill_hub_a_b_c_v1");
        assert_eq!(grant.expires_at, None);
        // An account with nothing a file id may hold is `default`.
        assert_eq!(opencode_grant_id("é!", 3), "cred_pill_hub_default_v3");
        assert_eq!(opencode_grant_id("", 3), "cred_pill_hub_default_v3");
        // A long name is cut: the id stays within 128 bytes, whatever the version.
        let long = "x".repeat(300);
        let id = opencode_grant_id(&long, u64::MAX);
        assert!(id.len() <= 128, "{} bytes", id.len());
        assert_eq!(id, format!("cred_pill_hub_{}_v{}", "x".repeat(80), u64::MAX));
        let wide = "é".repeat(300);
        assert_eq!(opencode_grant_id(&wide, 1), "cred_pill_hub_default_v1", "only `_` left: none of the name");
        assert!(opencode_grant_id(&format!("{}!", "a".repeat(300)), 2).len() <= 128);
        // The console it names is the descriptor's own.
        assert_eq!(opencode_server(), "https://opencode.ai/console");
        // Taken back like any account harness's.
        let back = revoked("OpenCode", "OpenCode Go", 8);
        assert!(back.revoked && back.files.is_empty() && back.harness == "opencode");
        assert_eq!(harness_display_name("opencode"), "OpenCode");
        // Every node sleeping is told to take it back, with the other account harnesses.
        let plan = Grants::default().plan_revoke_node(&node());
        assert!(plan.frames.iter().any(|f| matches!(f, HubFrame::Grant(g) if g.harness == "opencode" && g.revoked)));
    }

    /// Muse Code's grant is the key the hub minted, alone, in the file Muse
    /// itself writes a stored key to: never the sign-in's token, a refresh
    /// token or anything of the person.
    #[test]
    fn muse_code_is_granted_the_minted_key_alone() {
        let held = muse_held(Some("mk-live"), NOW + 3_600_000);
        let grant = grant_of("Muse Code", "Muse", &held, 3, NOW).unwrap();
        assert_eq!((grant.harness.as_str(), grant.account.as_str(), grant.version, grant.expires_at), ("muse", "Muse", 3, Some(NOW + 3_600_000)));
        let GrantWrite::Whole { body } = file(&grant, "{home}/xdg/config/muse/auth.json") else { panic!("the whole file") };
        let value: Value = serde_json::from_str(body).unwrap();
        assert_eq!(value, json!({ "schema_version": 1, "providers": { "meta": { "api_key": "mk-live" } } }));
        assert!(!body.contains("meta-oidc-secret") && !body.contains("refresh") && !body.contains("expires"), "{body}");
        assert_eq!(grant.files.len(), 1);
        // No key, a lapsed key, or a lapsed sign-in: nothing to grant.
        assert!(grant_of("muse", "Muse", &muse_held(None, NOW + 3_600_000), 3, NOW).is_none());
        assert!(grant_of("muse", "Muse", &muse_held(Some("mk"), NOW - 1), 3, NOW).is_none());
        let mut key_lapsed = muse_held(Some("mk"), NOW + 3_600_000);
        key_lapsed.key_expires_at = Some(NOW - 1);
        assert!(grant_of("muse", "Muse", &key_lapsed, 3, NOW).is_none());
        // A key lapsing before the sign-in: the grant lapses with it.
        key_lapsed.key_expires_at = Some(NOW + 60_000);
        assert_eq!(grant_of("muse", "Muse", &key_lapsed, 3, NOW).unwrap().expires_at, Some(NOW + 60_000));
        assert_eq!(harness_display_name("muse"), "Muse");
    }

    /// A Muse Code turn on the hub's account runs on its key; with no key
    /// usable (its sign-in lapsed) it is refused and what the node holds is
    /// taken back, never run on the node's own sign-in.
    #[tokio::test]
    async fn a_muse_turn_runs_on_the_hubs_key_or_is_refused() {
        let mut muse = account("Muse", AccountKind::SignIn, "muse");
        muse.format = "responses".into();
        let accounts = vec![muse.clone()];
        let (_dir, keys, feed) = feed_of(&[&muse], &[("account:Muse", muse_held(Some("mk-live"), NOW + 3_600_000))]);
        let grants = Grants::default();
        let (auth, back) = grants.for_turn(Some(&feed), &node(), "muse", &Routing::default(), &accounts, TurnOf::default(), NOW).await;
        let Ok(TurnAuth::Account { grant: Some(grant) }) = auth else { panic!("{auth:?}") };
        assert!(back.is_none() && grant.account == "Muse" && !grant.revoked);
        assert!(grants.version_out(&node(), "muse").is_some());
        // Lapsed: refused, and the grant out taken back; the upkeep takes it back too.
        keys.put_secret("account:Muse", &muse_held(Some("mk-live"), NOW - 1).to_secret(), NOW).unwrap();
        let (auth, back) = grants.for_turn(Some(&feed), &node(), "muse", &Routing::default(), &accounts, TurnOf::default(), NOW).await;
        assert!(auth.expect_err("refused").contains("sign in again"));
        assert!(back.is_some_and(|b| b.revoked && b.account == "Muse"));
        assert_eq!(grants.version_out(&node(), "muse"), None);
        grants.out.lock().unwrap().insert((node(), "muse".into()), Sent { account: "Muse".into(), version: 9, last_turn: NOW, leased: None });
        let frames = grants.keep_up(Some(&feed), &Routing::default(), &accounts, NOW).await;
        assert_eq!(revokes(&frames).len(), 1, "a key that can no longer be used is taken back from the node");
    }

    /// What a turn's refused key comes to at the hub (the runner hands it
    /// over when a turn's grant says `auth_rejected`): a key no longer the
    /// one held is left alone; one refused on a lapsed sign-in has the
    /// account need signing in again, minting nothing.
    #[tokio::test]
    async fn a_refused_muse_key_on_a_lapsed_sign_in_needs_signing_in_again() {
        let mut muse = account("Muse", AccountKind::SignIn, "muse");
        muse.format = "responses".into();
        let mut held = muse_held(Some("mk-old"), NOW - 1);
        held.key_minted_at_ms = Some(NOW - 60 * 60_000);
        let (_dir, _keys, feed) = feed_of(&[&muse], &[("account:Muse", held)]);
        let grants = Grants::default();
        let other = TurnGrant { account: "Muse".into(), token_digest: TurnGrant::token_digest_of("mk-another"), auth_rejected: true };
        grants.key_rejected(&feed, &other, NOW).await;
        assert_eq!(feed.accounts_now()[0].state, AccountState::Ok, "not the key held: left alone");
        let refused = TurnGrant { account: "Muse".into(), token_digest: TurnGrant::token_digest_of("mk-old"), auth_rejected: true };
        grants.key_rejected(&feed, &refused, NOW).await;
        assert_eq!(feed.accounts_now()[0].state, AccountState::SignIn, "lapsed: signed in again");
        // A grant naming no account the hub keeps: nothing.
        grants.key_rejected(&feed, &TurnGrant { account: "Gone".into(), ..refused }, NOW).await;
    }

    /// A Muse sign-in that needs signing in again (its key refused, and no
    /// new one could be minted) while a key not lapsed is still held: its
    /// turns are refused and what the nodes hold is taken back, never run on
    /// that key or minted again for each turn; a late refusal of the key
    /// mints nothing. Signed in again, its turns are granted again.
    #[tokio::test]
    async fn a_muse_sign_in_that_needs_signing_in_again_is_never_run_or_minted_on_its_old_key() {
        use pill_gateway::hub::{Accounts, Learned};
        let mut muse = account("Muse", AccountKind::SignIn, "muse");
        muse.format = "responses".into();
        let accounts = vec![muse.clone()];
        let mut live = muse_held(Some("mk-live"), NOW + 3_600_000);
        live.key_minted_at_ms = Some(NOW - 60 * 60_000);
        let (_dir, keys, feed) = feed_of(&[&muse], &[("account:Muse", live.clone())]);
        let grants = Grants::default();
        let (auth, _) = grants.for_turn(Some(&feed), &node(), "muse", &Routing::default(), &accounts, TurnOf::default(), NOW).await;
        assert!(matches!(auth, Ok(TurnAuth::Account { grant: Some(_) })), "{auth:?}");
        assert!(grants.version_out(&node(), "muse").is_some());
        // Its key refused, no new one minted: the account needs signing in
        // again, while the old key is still held and not lapsed.
        feed.learned("Muse", Learned::SignIn { cause: "Muse gave no new key".into() }, NOW).await;
        assert_eq!(feed.accounts_now()[0].state, AccountState::SignIn);
        assert!(feed.held_of(&feed.accounts_now()[0]).unwrap().0.usable_key(NOW).is_some(), "the old key is still held");
        // The upkeep takes the grant back from the node now.
        let frames = grants.keep_up(Some(&feed), &Routing::default(), &accounts, NOW).await;
        assert_eq!(revokes(&frames).len(), 1, "taken back though the key has not lapsed");
        assert_eq!(grants.version_out(&node(), "muse"), None);
        // A turn is refused, never granted the old key.
        grants.out.lock().unwrap().insert((node(), "muse".into()), Sent { account: "Muse".into(), version: 9, last_turn: NOW, leased: None });
        let (auth, back) = grants.for_turn(Some(&feed), &node(), "muse", &Routing::default(), &accounts, TurnOf::default(), NOW).await;
        assert!(auth.expect_err("refused").contains("needs signing in again"));
        assert!(back.is_some_and(|b| b.revoked && b.account == "Muse"));
        assert_eq!(grants.version_out(&node(), "muse"), None);
        // A late refusal of the old key: nothing minted, nothing kept.
        let (_, version) = keys.secret("account:Muse").unwrap();
        let late = TurnGrant { account: "Muse".into(), token_digest: TurnGrant::token_digest_of("mk-live"), auth_rejected: true };
        grants.key_rejected(&feed, &late, NOW).await;
        assert_eq!(feed.renewal_locks(), 0, "early return never touched remint");
        assert_eq!(keys.secret("account:Muse").unwrap().1, version, "no mint kept a new key");
        assert_eq!(feed.accounts_now()[0].state, AccountState::SignIn);
        // As the record has it (the gateway's copy not yet told): refused too.
        let (_dir2, _keys2, unknowing) = feed_of(&[&muse], &[("account:Muse", live.clone())]);
        let mut needs = muse.clone();
        needs.state = AccountState::SignIn;
        let (auth, _) = grants.for_turn(Some(&unknowing), &node(), "muse", &Routing::default(), std::slice::from_ref(&needs), TurnOf::default(), NOW).await;
        assert!(auth.expect_err("refused").contains("needs signing in again"));
        // Signed in again on the same feed: a new key kept, the account ok
        // again as the record gives it, granted again.
        let mut again = muse_held(Some("mk-new"), NOW + 3_600_000);
        again.key_minted_at_ms = Some(NOW);
        keys.put_secret("account:Muse", &again.to_secret(), NOW).unwrap();
        feed.set_accounts_for_tests(accounts.iter().map(|a| a.view(0)).collect());
        assert_eq!(feed.accounts_now()[0].state, AccountState::Ok);
        let (auth, _) = grants.for_turn(Some(&feed), &node(), "muse", &Routing::default(), &accounts, TurnOf::default(), NOW).await;
        let Ok(TurnAuth::Account { grant: Some(grant) }) = auth else { panic!("{auth:?}") };
        assert!(!grant.revoked && grant.account == "Muse");
        let GrantWrite::Whole { body } = file(&grant, "{home}/xdg/config/muse/auth.json") else { panic!("the whole file") };
        assert!(body.contains("mk-new") && !body.contains("mk-live"), "the new key, never the refused one: {body}");
    }

    /// Antigravity on a Gemini API provider: through the gateway, never on
    /// whatever sign-in its node holds, and a grant out is taken back. Back
    /// on its account, it is granted its sign-in again.
    #[tokio::test]
    async fn antigravity_on_a_gemini_provider_runs_through_the_gateway_and_its_grant_is_taken_back() {
        let ag = account("Antigravity", AccountKind::SignIn, "google-antigravity");
        let gemini: Account = serde_json::from_value(json!({
            "name": "router-gemini", "kind": "key", "provider": "api-custom", "format": "gemini", "address": "http://127.0.0.1:18080",
            "credential": "account:router-gemini", "state": "ok", "rev": 1, "created_rev": 1,
            "api": { "preset": "custom", "label": "Router", "wire": "gemini", "harnesses": ["antigravity"] },
        }))
        .unwrap();
        let (_dir, _keys, feed) = feed_of(&[&ag, &gemini], &[]);
        let grants = Grants::default();
        let accounts = vec![ag, gemini];
        let mut routing = Routing::default();
        routing.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("router-gemini".into()) });
        // Nothing remembered out: through the gateway, revoked at version 0.
        let (auth, back) = grants.for_turn(Some(&feed), &node(), "antigravity", &routing, &accounts, TurnOf::default(), NOW).await;
        assert_eq!(auth, Ok(TurnAuth::Api));
        let back = back.expect("taken back with nothing remembered");
        assert!(back.revoked && back.version == 0 && back.harness == "antigravity");
        // A grant out: taken back past its version.
        grants.put_out(&mut lock(&grants.out), (node(), "antigravity".into()), Sent { account: "Antigravity".into(), version: 3, last_turn: NOW, leased: None });
        let (auth, back) = grants.for_turn(Some(&feed), &node(), "agy", &routing, &accounts, TurnOf::default(), NOW).await;
        assert_eq!(auth, Ok(TurnAuth::Api));
        let back = back.expect("taken back");
        assert!(back.revoked && back.version == 4 && back.account == "Antigravity");
        assert_eq!(grants.version_out(&node(), "antigravity"), None);
        // An older `gemini: api_only` route (on API, none named), or a provider of another wire named:
        // refused, never run on its account nor sent to the gateway to fail. Nothing is out, but the
        // node was granted it: taken back again, in case that grant came behind the take-back.
        let legacy: Routing = serde_json::from_value(json!({ "api": { "gemini": { "policy": "api_only" } } })).unwrap();
        let mut other = Routing::default();
        other.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("Antigravity".into()) });
        for routing in [legacy, other] {
            let (auth, back) = grants.for_turn(Some(&feed), &node(), "antigravity", &routing, &accounts, TurnOf::default(), NOW).await;
            let why = auth.expect_err("refused");
            assert!(why.contains("Antigravity has no API provider it can run on") && why.contains("Settings → Harnesses"), "{why}");
            assert!(back.is_some_and(|b| b.revoked && b.version == 0 && b.harness == "antigravity"), "granted before");
        }
        // Claude Code too, its provider removed.
        let (auth, _) = grants.for_turn(Some(&feed), &node(), "claude-code", &on_api("Gone"), &accounts, TurnOf::default(), NOW).await;
        assert!(auth.expect_err("refused").starts_with("Claude has no API provider"));
    }

    /// A token still good is granted as held: the dispatch never waits on
    /// a renewal at its provider. Only a lapsed one is renewed first.
    #[tokio::test]
    async fn a_turn_on_a_token_still_good_is_granted_without_renewing_it() {
        let claude = account("Claude Max", AccountKind::SignIn, "claude");
        // Lapses within the renewal lead, but is good now.
        let (_dir, keys, feed) = feed_of(&[&claude], &[("account:Claude Max", not_renewable("sk-ant-oat01-good", NOW + 5 * 60_000))]);
        let grants = Grants::default();
        let accounts = vec![claude.clone()];
        let held_version = feed.held_of(&claude.view(0)).unwrap().1;
        let (auth, back) = grants.for_turn(Some(&feed), &node(), "claude-code", &Routing::default(), &accounts, TurnOf::default(), NOW).await;
        assert_eq!(back, None);
        let Ok(TurnAuth::Account { grant: Some(grant) }) = auth else { panic!("a grant: {auth:?}") };
        assert_eq!(grant.version, held_version);
        assert_eq!(grants.renewed_inline.load(std::sync::atomic::Ordering::Relaxed), 0, "no renewal waited on");
        assert_eq!(grants.version_out(&node(), "claude-code"), Some(held_version));
        // Lapsed: renewed first (here it cannot be, so nothing is granted).
        keys.put_secret("account:Claude Max", &not_renewable("sk-ant-oat01-old", NOW - 1).to_secret(), NOW).unwrap();
        let (auth, _) = grants.for_turn(Some(&feed), &node(), "claude-code", &Routing::default(), &accounts, TurnOf::default(), NOW).await;
        assert_eq!(auth, Ok(TurnAuth::Account { grant: None }));
        assert_eq!(grants.renewed_inline.load(std::sync::atomic::Ordering::Relaxed), 1);
    }

    /// A sign-in or API provider switched off after a thread was made on
    /// it: the thread's next turn is refused with why, as a new thread's
    /// would be (`auth_ready`), never run on the node's own sign-in or sent
    /// to the gateway, and a grant out is taken back. Switched on again, it
    /// runs as before.
    #[tokio::test]
    async fn a_turn_on_a_switched_off_sign_in_or_provider_is_refused_and_its_grant_taken_back() {
        let claude = account("Claude Max", AccountKind::SignIn, "claude");
        let router = account("Router", AccountKind::Key, "custom");
        let (_dir, _keys, feed) = feed_of(&[&claude, &router], &[("account:Claude Max", not_renewable("sk-ant-oat01-good", NOW + HOUR))]);
        let grants = Grants::default();
        let on = vec![claude.clone(), router.clone()];
        let turned_off = |name: &str| on.iter().cloned().map(|mut a| {
            if a.name == name {
                a.state = AccountState::Off;
            }
            a
        }).collect::<Vec<_>>();
        // Its sign-in switched off, whether chosen or found: refused with why, the grant out taken back.
        let mut chosen = Routing::default();
        chosen.harnesses.insert("claude-code".into(), HarnessAuth { mode: AuthMode::Account, provider: None });
        for routing in [Routing::default(), chosen] {
            // On its sign-in: granted, and the grant is out.
            granted(&grants, &feed, &Routing::default(), &on).await;
            let version = grants.version_out(&node(), "claude-code").expect("out");
            let (auth, back) = grants.for_turn(Some(&feed), &node(), "claude-code", &routing, &turned_off("Claude Max"), turn(THREAD, "m1"), NOW).await;
            let why = auth.expect_err("refused");
            assert!(why.starts_with("Claude's sign-in `Claude Max` is switched off") && why.contains("Settings → Harnesses"), "{why}");
            let back = back.expect("taken back");
            assert!(back.revoked && back.harness == "claude-code" && back.account == "Claude Max" && back.version == version + 1, "{back:?}");
            assert_eq!(grants.version_out(&node(), "claude-code"), None);
        }
        // On again: granted as before.
        granted(&grants, &feed, &Routing::default(), &on).await;
        // On an API provider switched off: refused, never sent to the gateway, and the grant taken back.
        let (auth, back) = grants.for_turn(Some(&feed), &node(), "claude-code", &on_api("Router"), &turned_off("Router"), TurnOf::default(), NOW).await;
        let why = auth.expect_err("refused");
        assert!(why.starts_with("Claude's API provider `Router` is switched off") && why.contains("Settings → API Providers"), "{why}");
        assert!(back.is_some_and(|b| b.revoked && b.account == "Claude Max"));
        // Its sign-in off, on an API provider that is on: the sign-in is no matter.
        assert_eq!(grants.for_turn(Some(&feed), &node(), "claude-code", &on_api("Router"), &turned_off("Claude Max"), TurnOf::default(), NOW).await.0, Ok(TurnAuth::Api));
        // OpenCode and Pi on a provider switched off, chosen or linked: refused, nothing to take back.
        let mut linked = router.clone();
        linked.api = Some(serde_json::from_value(json!({ "preset": "custom", "label": "Router", "wire": "anthropic", "harnesses": ["opencode", "pi"] })).unwrap());
        let mut linked_off = linked.clone();
        linked_off.state = AccountState::Off;
        for harness in ["opencode", "pi"] {
            let mut chosen = Routing::default();
            chosen.harnesses.insert(harness.into(), HarnessAuth { mode: AuthMode::Api, provider: Some("Router".into()) });
            // OpenCode, an account harness, has whatever the hub granted it
            // taken back as it goes to the gateway; Pi was granted nothing.
            if harness == "opencode" {
                for routing in [chosen, Routing::default()] {
                    let (auth, _) = grants.for_turn(Some(&feed), &node(), harness, &routing, std::slice::from_ref(&linked_off), turn(THREAD, "m2"), NOW).await;
                    assert!(auth.expect_err("refused").contains("API provider `Router` is switched off"), "{harness}");
                    let (auth, _) = grants.for_turn(Some(&feed), &node(), harness, &routing, std::slice::from_ref(&linked), turn(THREAD, "m3"), NOW).await;
                    assert_eq!(auth, Ok(TurnAuth::Api), "{harness} on again");
                }
                continue;
            }
            for routing in [chosen, Routing::default()] {
                let (auth, back) = grants.for_turn(Some(&feed), &node(), harness, &routing, std::slice::from_ref(&linked_off), turn(THREAD, "m2"), NOW).await;
                let why = auth.expect_err("refused");
                assert!(why.contains("API provider `Router` is switched off"), "{harness}: {why}");
                assert!(back.is_none(), "{harness}");
                assert_eq!(grants.for_turn(Some(&feed), &node(), harness, &routing, std::slice::from_ref(&linked), turn(THREAD, "m3"), NOW).await, (Ok(TurnAuth::Api), None), "{harness} on again");
            }
        }
        // As the record's `auth_ready` has it, harness by harness: refused exactly where it is not ready.
        let routings = [Routing::default(), on_api("Router")];
        for harness in ["claude-code", "codex", "opencode", "pi"] {
            for routing in &routings {
                for accounts in [on.clone(), turned_off("Claude Max"), turned_off("Router")] {
                    let ready = pill_proto::api::auth_ready(harness, routing, &accounts);
                    let off = switched_off(&harness_id(harness), routing, &accounts).is_some();
                    assert!(!(ready && off), "{harness}: ready, yet refused as switched off");
                }
            }
        }
    }

    /// The grants out are kept up with no turn on the node: the next one
    /// sent once renewed, and taken back when the harness moves to an API
    /// provider, its account is removed, or its node ran no turn for 12 h.
    #[tokio::test]
    async fn grants_out_are_renewed_and_taken_back_with_no_turn_on_the_node() {
        let claude = account("Claude Max", AccountKind::SignIn, "claude");
        let router = account("Router", AccountKind::Key, "custom");
        let far = NOW + 48 * 3_600_000;
        let (_dir, keys, feed) = feed_of(&[&claude, &router], &[("account:Claude Max", not_renewable("tok-1", far))]);
        let accounts = vec![claude.clone(), router.clone()];
        let on_account = Routing::default();
        let grants = Grants::default();
        granted(&grants, &feed, &on_account, &accounts).await;
        let first = grants.version_out(&node(), "claude-code").unwrap();
        // Up to date: nothing sent.
        assert!(grants.keep_up(Some(&feed), &Routing::default(), &[claude.clone(), router.clone()], NOW).await.is_empty());
        // Renewed (by the hub's upkeep): the node is sent the next grant.
        let next = keys.put_secret("account:Claude Max", &not_renewable("tok-2", far).to_secret(), NOW).unwrap();
        let frames = grants.keep_up(Some(&feed), &Routing::default(), &[claude.clone(), router.clone()], NOW).await;
        assert!(next > first);
        assert!(matches!(&frames[..], [(_, HubFrame::Grant(g))] if !g.revoked && g.version == next));
        assert_eq!(grants.version_out(&node(), "claude-code"), Some(next));

        // Moved to an API provider, with no turn on the node: taken back.
        let frames = grants.keep_up(Some(&feed), &on_api("Router"), &[claude.clone(), router.clone()], NOW).await;
        assert_eq!(revokes(&frames).len(), 1);
        assert_eq!(grants.version_out(&node(), "claude-code"), None);

        // The account removed: taken back.
        let grants = Grants::default();
        granted(&grants, &feed, &on_account, &accounts).await;
        let (_dir2, _keys2, without) = feed_of(&[&router], &[]);
        let frames = grants.keep_up(Some(&without), &Routing::default(), std::slice::from_ref(&router), NOW).await;
        assert!(matches!(&revokes(&frames)[..], [g] if g.account == "Claude Max"));

        // No turn on it for twelve hours: taken back, not forgotten silently.
        let grants = Grants::default();
        granted(&grants, &feed, &on_account, &accounts).await;
        assert!(grants.keep_up(Some(&feed), &Routing::default(), &[claude.clone(), router.clone()], NOW + KEEP_AFTER_TURN_MS).await.is_empty());
        let frames = grants.keep_up(Some(&feed), &Routing::default(), &[claude.clone(), router.clone()], NOW + KEEP_AFTER_TURN_MS + 1).await;
        assert_eq!(revokes(&frames).len(), 1);
        assert_eq!(grants.version_out(&node(), "claude-code"), None);
    }

    /// m4: a refused turn with no grant out sends the node a `revoked` of
    /// nothing once (the hub may have restarted with one out), never again
    /// on each retry; and a node welcomed again is told once more. A grant
    /// out is always taken back, and from then on each retry takes it back
    /// again: it may have come behind the first. Another node is no matter.
    #[tokio::test]
    async fn a_refused_turn_with_nothing_out_takes_back_once() {
        let claude = account("Claude Max", AccountKind::SignIn, "claude");
        let (_dir, _keys, feed) = feed_of(&[&claude], &[("account:Claude Max", not_renewable("sk-ant-oat01-good", NOW + HOUR))]);
        let grants = Grants::default();
        let on = vec![claude.clone()];
        let mut off = claude.clone();
        off.state = AccountState::Off;
        let off = vec![off];
        let refuse = |node: NodeId| {
            let grants = &grants;
            let feed = &feed;
            let off = &off;
            async move {
                let (auth, back) = grants.for_turn(Some(feed), &node, "claude-code", &Routing::default(), off, turn(THREAD, "m1"), NOW).await;
                assert!(auth.expect_err("refused").contains("is switched off"));
                back
            }
        };
        // A hub just started knows of nothing out: told once, then never again.
        let back = refuse(node()).await.expect("told once");
        assert!(back.revoked && back.account == "Claude Max" && back.version == 0, "{back:?}");
        for _ in 0..3 {
            assert_eq!(refuse(node()).await, None);
        }
        // Another node is told once of its own.
        let other = NodeId::parse("nod_01JD0000000000000000000002").unwrap();
        assert!(refuse(other.clone()).await.is_some_and(|b| b.revoked && b.version == 0));
        assert_eq!(refuse(other).await, None);
        // A grant out, then refused: always taken back, at its next version.
        granted(&grants, &feed, &Routing::default(), &on).await;
        let version = grants.version_out(&node(), "claude-code").expect("out");
        let back = refuse(node()).await.expect("taken back");
        assert!(back.revoked && back.version == version + 1, "{back:?}");
        assert!(refuse(node()).await.is_some_and(|b| b.revoked && b.version == 0), "granted before: again");
        // The other node, never granted, is told once more as it is welcomed.
        let other = NodeId::parse("nod_01JD0000000000000000000002").unwrap();
        assert_eq!(refuse(other.clone()).await, None);
        grants.node_welcomed(&other, VERSION);
        assert!(refuse(other.clone()).await.is_some_and(|b| b.revoked && b.version == 0));
        assert_eq!(refuse(other).await, None);
    }

    /// #2407 Minor 3: refused on API with no provider it can run on, as m4:
    /// a node never granted the harness is told once per welcome, never on
    /// each retry; what is out is always taken back, and again on each retry.
    #[tokio::test]
    async fn a_turn_on_a_provider_that_is_gone_takes_back_once() {
        let claude = account("Claude Max", AccountKind::SignIn, "claude");
        let (_dir, _keys, feed) = feed_of(&[&claude], &[("account:Claude Max", not_renewable("sk-ant-oat01-good", NOW + HOUR))]);
        let on = vec![claude.clone()];
        let gone = on_api("Gone");
        let grants = Grants::default();
        let refuse = || {
            let (grants, feed, gone, on) = (&grants, &feed, &gone, &on);
            async move {
                let (auth, back) = grants.for_turn(Some(feed), &node(), "claude-code", gone, on, TurnOf::default(), NOW).await;
                assert!(auth.expect_err("refused").contains("has no API provider it can run on"));
                back
            }
        };
        for _ in 0..2 {
            assert!(refuse().await.is_some_and(|b| b.revoked && b.version == 0));
            for _ in 0..3 {
                assert_eq!(refuse().await, None);
            }
            grants.node_welcomed(&node(), VERSION);
        }
        granted(&grants, &feed, &Routing::default(), &on).await;
        let version = grants.version_out(&node(), "claude-code").expect("out");
        assert!(refuse().await.is_some_and(|b| b.revoked && b.version == version + 1));
        for _ in 0..3 {
            assert!(refuse().await.is_some_and(|b| b.revoked && b.version == 0));
        }
    }

    /// A turn that runs off a grant (through the gateway to an API provider
    /// or pill-router, on its node's own sign-in with nothing set up, or on
    /// an account signed out or gone) sends its node a `revoked` of nothing
    /// once per welcome, never before every turn: a sandbox's node ended its
    /// harness's warm consults on each. A grant put out since is always
    /// taken back, at its next version, and again before every turn after
    /// it, welcomed again or not: one on its way as it was taken back may be
    /// written behind that. Once a sleep's take-back is confirmed, which
    /// nothing is written behind, it is once per welcome again.
    #[tokio::test]
    async fn a_turn_that_runs_off_a_grant_takes_back_once_per_welcome() {
        let claude = account("Claude Max", AccountKind::SignIn, "claude");
        let router = account("Router", AccountKind::Key, "custom");
        let accounts = vec![claude.clone(), router.clone()];
        let (_dir, _keys, feed) = feed_of(&[&claude, &router], &[("account:Claude Max", not_renewable("sk-ant-oat01-good", NOW + HOUR))]);
        let (_dir2, _keys2, signed_out) = feed_of(&[&claude, &router], &[]);
        let (_dir3, _keys3, gone) = feed_of(&[&router], &[]);
        let own = TurnAuth::Account { grant: None };
        type Case<'a> = (&'a str, &'a Feed, Routing, &'a [Account], TurnAuth, &'a str);
        let cases: [Case<'_>; 5] = [
            ("pill-router", &feed, on_pill_router_with("claude-code"), &accounts, TurnAuth::Api, ""),
            ("an API provider", &feed, on_api("Router"), &accounts, TurnAuth::Api, ""),
            ("nothing set up", &feed, Routing::default(), &[], own.clone(), ""),
            ("signed out", &signed_out, Routing::default(), &accounts, own.clone(), "Claude Max"),
            ("its account gone", &gone, Routing::default(), &accounts, own, "Claude Max"),
        ];
        for (name, on, routing, listed, want, of) in cases {
            let grants = Grants::default();
            grants.reconfigure_pill_router(Some(&pill_router_at("https://router.example", true, false)), None);
            let run = || {
                let (grants, routing, want) = (&grants, &routing, &want);
                async move {
                    let (auth, back) = grants.for_turn(Some(on), &node(), "claude-code", routing, listed, TurnOf::default(), NOW).await;
                    assert_eq!(auth.as_ref(), Ok(want), "{name}");
                    back
                }
            };
            // (a) Told once, then never again.
            let back = run().await.unwrap_or_else(|| panic!("{name}: told once"));
            assert!(back.revoked && back.version == 0 && back.harness == "claude-code" && back.account == of, "{name}: {back:?}");
            for _ in 0..3 {
                assert_eq!(run().await, None, "{name}: told already");
            }
            // (b) Welcomed again: told once more.
            grants.node_welcomed(&node(), VERSION);
            assert!(run().await.is_some_and(|b| b.revoked && b.version == 0), "{name}: welcomed again");
            assert_eq!(run().await, None, "{name}");
            // (c) A grant put out since the mark: taken back all the same.
            granted(&grants, &feed, &Routing::default(), &accounts).await;
            let version = grants.version_out(&node(), "claude-code").expect("out");
            let back = run().await.unwrap_or_else(|| panic!("{name}: a grant out is taken back"));
            assert!(back.revoked && back.account == "Claude Max" && back.version == version + 1, "{name}: {back:?}");
            assert_eq!(grants.version_out(&node(), "claude-code"), None, "{name}");
            // (d) And before every turn after it, across a welcome.
            for welcomed in [false, true] {
                if welcomed {
                    grants.node_welcomed(&node(), VERSION);
                }
                for _ in 0..2 {
                    assert!(run().await.is_some_and(|b| b.revoked && b.version == 0 && b.harness == "claude-code"), "{name}: again, welcomed {welcomed}");
                }
            }
            // The sandbox's sleep takes every harness's back, told or not.
            // Not confirmed, nothing is let go.
            let plan = grants.plan_revoke_node(&node());
            assert!(plan.frames.iter().any(|f| matches!(f, HubFrame::Grant(g) if g.revoked && g.harness == "claude-code")), "{name}: a sleep's take-back");
            grants.revoke_ended(&node());
            grants.node_welcomed(&node(), VERSION);
            for _ in 0..2 {
                assert!(run().await.is_some(), "{name}: a sleep not confirmed");
            }
            // (e) Confirmed: once per welcome again.
            let plan = grants.plan_revoke_node(&node());
            grants.confirm_revoked(&node(), &plan);
            grants.revoke_ended(&node());
            assert_eq!(run().await, None, "{name}: marked as the sleep's take-back was confirmed");
            grants.node_welcomed(&node(), VERSION);
            assert!(run().await.is_some_and(|b| b.revoked && b.version == 0), "{name}: woken");
            assert_eq!(run().await, None, "{name}: woken, told once");
        }
    }

    /// Every way a grant is put out notes its harness as granted, so each
    /// turn off it takes it back again: a lease of the broker's for a turn,
    /// and one as its node came back (a sign-in's is
    /// [`a_turn_that_runs_off_a_grant_takes_back_once_per_welcome`]'s). Its
    /// node alone, and that harness alone.
    #[tokio::test]
    async fn a_lease_put_out_is_taken_back_on_every_turn_off_it() {
        let own = account("Antigravity", AccountKind::SignIn, "google-antigravity");
        let mut off = own.clone();
        off.state = AccountState::Off;
        let other = NodeId::parse("nod_01JD0000000000000000000002").unwrap();
        for back_with_work in [false, true] {
            let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
            let grants = router.grants(None, None);
            if back_with_work {
                grants.node_up(&node(), NOW);
                grants.rehydrate_node_lease(&node(), &Routing::default(), &[], Some("gemini-4-neon-high"), NOW, NOW).await.expect("leased");
            } else {
                granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
            }
            let refuse = |node: NodeId, harness: &'static str| {
                let (grants, off) = (&grants, &off);
                async move {
                    let (auth, back) = grants.for_turn(None, &node, harness, &Routing::default(), std::slice::from_ref(off), turn(THREAD, "m2"), NOW).await;
                    assert_eq!(auth.is_err(), harness == "antigravity", "{harness}: {auth:?}");
                    back
                }
            };
            assert!(refuse(node(), "antigravity").await.is_some_and(|b| b.revoked && b.version > 0), "{back_with_work}");
            for _ in 0..2 {
                assert!(refuse(node(), "antigravity").await.is_some_and(|b| b.revoked && b.version == 0), "{back_with_work}");
            }
            for (node, harness) in [(node(), "codex"), (other.clone(), "antigravity")] {
                assert!(refuse(node.clone(), harness).await.is_some(), "{harness}");
                assert_eq!(refuse(node, harness).await, None, "{harness}: never granted");
            }
        }
    }

    /// (d) A turn that keeps its harness's grant changes neither what is out
    /// nor what its node was told was taken back.
    #[tokio::test]
    async fn a_turn_that_keeps_its_grant_touches_neither_what_is_out_nor_what_was_taken_back() {
        let router = account("Router", AccountKind::Key, "custom");
        let accounts = std::slice::from_ref(&router);
        let kept = TurnOf { keeps_grant: true, ..TurnOf::default() };
        for routing in [on_api("Router"), on_pill_router_with("claude-code")] {
            let grants = Grants::default();
            grants.reconfigure_pill_router(Some(&pill_router_at("https://router.example", true, false)), None);
            assert_eq!(grants.for_turn(None, &node(), "claude-code", &routing, accounts, kept, NOW).await, (Ok(TurnAuth::Api), None));
            assert!(lock(&grants.taken_back).is_empty(), "not marked: the next turn off it is still told");
            lock(&grants.out).insert((node(), "claude-code".into()), Sent { account: "Claude Max".into(), version: 3, last_turn: NOW, leased: None });
            assert_eq!(grants.for_turn(None, &node(), "claude-code", &routing, accounts, kept, NOW).await, (Ok(TurnAuth::Api), None));
            assert_eq!(grants.version_out(&node(), "claude-code"), Some(3));
            assert!(lock(&grants.taken_back).is_empty());
            let (_, back) = grants.for_turn(None, &node(), "claude-code", &routing, accounts, TurnOf::default(), NOW).await;
            assert!(back.is_some_and(|b| b.revoked && b.version == 4), "one that does not keep it");
        }
    }

    /// Of many turns at once on a node never granted their harness, one alone
    /// is given the take-back: looked at and marked in one step. Where a
    /// grant was out, one alone takes that back, and every other takes back
    /// again whatever of it may still come.
    #[test]
    fn turns_at_once_take_back_once_between_them() {
        for out in [None, Some(7)] {
            let grants = Grants::default();
            let key = (node(), "claude-code".to_owned());
            if let Some(version) = out {
                grants.put_out(&mut lock(&grants.out), key.clone(), Sent { account: "Claude Max".into(), version, last_turn: NOW, leased: None });
            }
            let start = std::sync::Barrier::new(8);
            let given: Vec<HarnessGrant> = std::thread::scope(|scope| {
                let turns: Vec<_> = (0..8)
                    .map(|_| {
                        scope.spawn(|| {
                            start.wait();
                            grants.take_back_once(&key, None)
                        })
                    })
                    .collect();
                turns.into_iter().filter_map(|turn| turn.join().unwrap()).collect()
            });
            let mut versions: Vec<u64> = given.iter().map(|g| g.version).collect();
            versions.sort_unstable();
            assert_eq!(versions, out.map_or(vec![0], |version| [vec![0; 7], vec![version + 1]].concat()));
        }
    }

    /// #2407 Minor 1: a grant the upkeep renews is sent only while it is
    /// still out. One taken back while it was renewed (a refused turn
    /// during the renewal) is never sent, so a node is never left holding
    /// a grant the hub has neither out nor will take back again.
    #[tokio::test]
    async fn a_grant_taken_back_while_the_upkeep_renews_it_is_never_sent() {
        let claude = account("Claude Max", AccountKind::SignIn, "claude");
        let far = NOW + 48 * 3_600_000;
        let (_dir, keys, feed) = feed_of(&[&claude], &[("account:Claude Max", not_renewable("tok-1", far))]);
        let on = vec![claude.clone()];
        let mut off = claude.clone();
        off.state = AccountState::Off;
        let key = (node(), harness_id("claude-code"));
        let grants = Grants::default();
        granted(&grants, &feed, &Routing::default(), &on).await;
        let first = grants.version_out(&node(), "claude-code").expect("out");
        let renew = |access: &'static str| {
            let (keys, feed) = (&keys, &feed);
            async move {
                let version = keys.put_secret("account:Claude Max", &not_renewable(access, far).to_secret(), NOW).unwrap();
                let view = feed.accounts_now().iter().find(|v| v.name == "Claude Max").cloned().unwrap();
                let grant = fresh(feed, "claude-code", &view, NOW).await.expect("renewed");
                assert_eq!(grant.version, version);
                grant
            }
        };

        // Renewed, then taken back by a refused turn before it is sent: not sent.
        let grant = renew("tok-2").await;
        assert!(grant.version > first);
        let (auth, back) = grants.for_turn(Some(&feed), &node(), "claude-code", &Routing::default(), std::slice::from_ref(&off), TurnOf::default(), NOW).await;
        assert!(auth.is_err() && back.is_some_and(|b| b.revoked && b.version == first + 1));
        assert_eq!(grants.renewed(&key, grant), None);
        assert_eq!(grants.version_out(&node(), "claude-code"), None, "nothing put back out");

        // Still out: sent, and what is out brought up to it.
        granted(&grants, &feed, &Routing::default(), &on).await;
        let out = grants.version_out(&node(), "claude-code").expect("out");
        let grant = renew("tok-3").await;
        let version = grant.version;
        assert!(version > out);
        assert!(grants.renewed(&key, grant).is_some_and(|g| !g.revoked && g.version == version));
        assert_eq!(grants.version_out(&node(), "claude-code"), Some(version));

        // One no newer than what is out (a turn granted anew meanwhile): not sent.
        let stale = grant_of("claude-code", "Claude Max", &not_renewable("tok-3", far), version, NOW).expect("a grant");
        assert_eq!(grants.renewed(&key, stale), None);
        assert_eq!(grants.version_out(&node(), "claude-code"), Some(version));
    }

    /// A sign-in switched off by a member while its grant is out, with no
    /// turn on the node: taken back at the next upkeep (the runner sweeps at
    /// once on any account change), never renewed. Switched on again, the
    /// next turn is granted anew.
    #[tokio::test]
    async fn a_grant_out_on_a_sign_in_switched_off_is_taken_back_by_the_upkeep() {
        let claude = account("Claude Max", AccountKind::SignIn, "claude");
        let router = account("Router", AccountKind::Key, "custom");
        let far = NOW + 48 * 3_600_000;
        let (_dir, keys, feed) = feed_of(&[&claude, &router], &[("account:Claude Max", not_renewable("tok-1", far))]);
        let on = vec![claude.clone(), router.clone()];
        let mut off_claude = claude.clone();
        off_claude.state = AccountState::Off;
        let off = vec![off_claude, router.clone()];
        let grants = Grants::default();
        granted(&grants, &feed, &Routing::default(), &on).await;
        let out = grants.version_out(&node(), "claude-code").expect("a grant out");
        // Renewed while on, it would be sent: switched off, it is taken back instead.
        keys.put_secret("account:Claude Max", &not_renewable("tok-2", far).to_secret(), NOW).unwrap();
        let frames = grants.keep_up(Some(&feed), &Routing::default(), &off, NOW + 1_000).await;
        assert!(matches!(&revokes(&frames)[..], [g] if g.account == "Claude Max" && g.harness == "claude-code" && g.version == out + 1), "{frames:?}");
        assert_eq!(frames.len(), 1, "no renewed grant beside the take-back: {frames:?}");
        assert_eq!(grants.version_out(&node(), "claude-code"), None);
        // Nothing out any more: the next upkeep sends nothing.
        assert!(grants.keep_up(Some(&feed), &Routing::default(), &off, NOW + 2_000).await.is_empty());
        // Chosen as its account, switched off: taken back all the same.
        granted(&grants, &feed, &Routing::default(), &on).await;
        let mut chosen = Routing::default();
        chosen.harnesses.insert("claude-code".into(), HarnessAuth { mode: AuthMode::Account, provider: None });
        assert_eq!(revokes(&grants.keep_up(Some(&feed), &chosen, &off, NOW + 3_000).await).len(), 1);
        // On again: granted on its next turn.
        granted(&grants, &feed, &Routing::default(), &on).await;
        assert!(grants.version_out(&node(), "claude-code").is_some());
    }

    // ------------------------------------------------- leased from pill-router

    /// A request the mock router took: its path, its `authorization`, its body.
    #[derive(Clone, Debug)]
    pub(crate) struct Took {
        pub(crate) path: String,
        pub(crate) authorization: Option<String>,
        pub(crate) body: Value,
    }

    /// A stand-in for pill-router: answers each request with the next of
    /// `answers` (the last one again once they run out), noting what it took.
    pub(crate) struct Router {
        url: String,
        took: Arc<Mutex<Vec<Took>>>,
        answers: Arc<Mutex<std::collections::VecDeque<(u16, Value)>>>,
        /// What an answer marked `__held` waits on ([`Router::let_go`]).
        held: Arc<tokio::sync::Semaphore>,
        _serving: tokio::task::JoinHandle<()>,
    }

    impl Router {
        pub(crate) async fn start(answers: Vec<(u16, Value)>) -> Router {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let took = Arc::new(Mutex::new(Vec::new()));
            let answers = Arc::new(Mutex::new(std::collections::VecDeque::from(answers)));
            let held = Arc::new(tokio::sync::Semaphore::new(0));
            let (took2, answers2, held2) = (took.clone(), answers.clone(), held.clone());
            let serving = tokio::spawn(async move {
                loop {
                    let Ok((mut stream, _)) = listener.accept().await else { return };
                    let (took, answers, held) = (took2.clone(), answers2.clone(), held2.clone());
                    tokio::spawn(async move {
                        let mut read = Vec::new();
                        let mut chunk = [0u8; 4096];
                        let head_end = loop {
                            let Ok(n) = stream.read(&mut chunk).await else { return };
                            if n == 0 {
                                return;
                            }
                            read.extend_from_slice(&chunk[..n]);
                            if let Some(at) = read.windows(4).position(|w| w == b"\r\n\r\n") {
                                break at + 4;
                            }
                        };
                        let head = String::from_utf8_lossy(&read[..head_end]).to_string();
                        let length: usize = head
                            .lines()
                            .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0)))
                            .unwrap_or(0);
                        while read.len() < head_end + length {
                            let Ok(n) = stream.read(&mut chunk).await else { return };
                            if n == 0 {
                                break;
                            }
                            read.extend_from_slice(&chunk[..n]);
                        }
                        let path = head.split_whitespace().nth(1).unwrap_or_default().to_owned();
                        let authorization = head.lines().find_map(|l| {
                            let (name, value) = l.split_once(':')?;
                            name.trim().eq_ignore_ascii_case("authorization").then(|| value.trim().to_owned())
                        });
                        let body = serde_json::from_slice(&read[head_end..]).unwrap_or(Value::Null);
                        took.lock().unwrap().push(Took { path, authorization, body });
                        let (status, answer) = {
                            let mut answers = answers.lock().unwrap();
                            if answers.len() > 1 { answers.pop_front().unwrap() } else { answers.front().cloned().unwrap_or((500, json!({}))) }
                        };
                        // `__retry_after` in an answer is sent as its `Retry-After` header;
                        // `__delay_ms` is waited before answering, and one that is `__held`
                        // is answered only once let go.
                        let mut answer = answer;
                        let header = answer.as_object_mut().and_then(|o| o.remove("__retry_after")).map(|v| format!("retry-after: {}\r\n", v.as_u64().unwrap_or(0))).unwrap_or_default();
                        let delay = answer.as_object_mut().and_then(|o| o.remove("__delay_ms")).and_then(|v| v.as_u64()).unwrap_or(0);
                        tokio::time::sleep(Duration::from_millis(delay)).await;
                        if answer.as_object_mut().and_then(|o| o.remove("__held")).is_some() {
                            held.acquire().await.unwrap().forget();
                        }
                        let answer = answer.to_string();
                        let reply = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\n{header}content-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len());
                        let _ = stream.write_all(reply.as_bytes()).await;
                        let _ = stream.shutdown().await;
                    });
                }
            });
            Router { url, took, answers, held, _serving: serving }
        }

        fn took(&self) -> Vec<Took> {
            self.took.lock().unwrap().clone()
        }

        fn answer(&self, answers: Vec<(u16, Value)>) {
            *self.answers.lock().unwrap() = answers.into();
        }

        /// Lets one `__held` answer go.
        fn let_go(&self) {
            self.held.add_permits(1);
        }

        pub(crate) fn grants(&self, key: Option<&str>, keys: Option<Arc<crate::keys::Keys>>) -> Grants {
            let settings = crate::grant_broker::BrokerSettings { url: self.url.clone(), key: key.map(str::to_owned) };
            let grants = Grants::default();
            lock(&grants.slot).env_fallback = Some(Arc::new(Broker::new(settings, keys)));
            grants
        }
    }

    pub(crate) fn leased_answer(account: &str, token: &str, expires_at_ms: Millis) -> (u16, Value) {
        (
            200,
            json!({
                "account_id": account, "account_label": account, "plan_tier": "ultra", "access_token": token, "token_type": "Bearer",
                "expires_at": rfc3339(expires_at_ms), "expires_at_ms": expires_at_ms, "token_uri": "https://oauth2.googleapis.com/token",
                "scopes": null, "project_id": "proj-7",
            }),
        )
    }

    fn token_file(grant: &HarnessGrant) -> Value {
        let GrantWrite::Whole { body } = file(grant, "{home}/.gemini/antigravity-acp/acp_token.json") else { panic!("whole") };
        serde_json::from_str(body).unwrap()
    }

    pub(crate) const THREAD: &str = "thr_01JD0000000000000000000001";
    const OTHER: &str = "thr_01JD0000000000000000000002";
    pub(crate) const HOUR: Millis = 3_600_000;

    pub(crate) fn turn<'a>(thread: &'a str, message: &'a str) -> TurnOf<'a> {
        TurnOf { thread: Some(thread), message: Some(message), turn: Some("turn-1"), model: Some("gemini-4-neon-high"), keeps_grant: false }
    }

    fn leases(router: &Router) -> Vec<Took> {
        router.took().into_iter().filter(|t| t.path == "/v1/grants/antigravity").collect()
    }

    pub(crate) async fn granted_on_lease(grants: &Grants, node: &NodeId, turn: TurnOf<'_>, now: Millis) -> HarnessGrant {
        let (auth, back) = grants.for_turn(None, node, "antigravity", &Routing::default(), &[], turn, now).await;
        assert_eq!(back, None);
        match auth {
            Ok(TurnAuth::Account { grant: Some(grant) }) => grant,
            other => panic!("a leased grant: {other:?}"),
        }
    }

    /// Antigravity with a broker, nothing set up or on a sign-in the hub
    /// keeps: leased for its node, as its own files with the token alone,
    /// and asked for 30 minutes.
    #[tokio::test]
    async fn antigravity_runs_on_a_lease_for_its_node() {
        let router = Router::start(vec![leased_answer("ag-ar770", "ya29.leased-1", NOW + HOUR)]).await;
        let grants = router.grants(Some("broker-key"), None);
        assert!(grants.leases_antigravity());
        let grant = granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        assert_eq!((grant.harness.as_str(), grant.account.as_str(), grant.expires_at), ("antigravity", "pill-router:ag-ar770", Some(NOW + HOUR)));
        assert!(grant.version >= NOW as u64, "versions start from the time, above any before a restart");
        let token = token_file(&grant);
        assert_eq!((token["token"].as_str(), token["refresh_token"].as_str(), token["client_id"].as_str(), token["client_secret"].as_str()), (Some("ya29.leased-1"), Some(""), Some(""), Some("")));
        assert_eq!(token["project_id"], "proj-7");
        // Its `auth` key alone: the review policy the node's settings write
        // beside it is kept, never written over each turn.
        assert!(*file(&grant, "{home}/.gemini/antigravity-acp/settings.json") == GrantWrite::Key { key: "auth".into(), value: json!({ "type": "oauth-personal" }) }, "its `auth` key alone");
        let took = leases(&router);
        assert_eq!(took.len(), 1);
        assert_eq!(took[0].authorization.as_deref(), Some("Bearer broker-key"));
        let session = format!("node:{}", node());
        assert_eq!(took[0].body, json!({ "model": "gemini-4-neon-high", "session": session, "min_validity_secs": 1800, "exclude_accounts": [] }));

        // A sign-in the hub keeps for Antigravity: the broker still comes first.
        let ag = account("Antigravity", AccountKind::SignIn, "google-antigravity");
        let (_dir, _keys, feed) = feed_of(&[&ag], &[("account:Antigravity", held("ya29.local"))]);
        let (auth, _) = grants.for_turn(Some(&feed), &node(), "agy", &Routing::default(), std::slice::from_ref(&ag), turn(THREAD, "m2"), NOW).await;
        let Ok(TurnAuth::Account { grant: Some(next) }) = auth else { panic!("{auth:?}") };
        assert_eq!(next.account, "pill-router:ag-ar770");
        assert!(!token_file(&next).to_string().contains("refresh-secret"));

        // Claude Code and Codex are never leased.
        for harness in ["claude-code", "codex"] {
            let (auth, _) = grants.for_turn(None, &node(), harness, &Routing::default(), &[], turn(THREAD, "m3"), NOW).await;
            assert_eq!(auth, Ok(TurnAuth::Account { grant: None }), "{harness}");
        }
        assert_eq!(leases(&router).len(), 1);
    }

    /// Two turns in a row on a lease still good for 30 minutes: within
    /// [`CONFIRM_FOR_MS`] the second is handed it with no call to the broker
    /// and at the same version (so the node writes the same token and its
    /// Antigravity process is kept); later, the broker is asked only to
    /// confirm it, and the same token again keeps its version. Under 30
    /// minutes it is asked for again; the same token again keeps its
    /// version, a new one gets a higher one.
    #[tokio::test]
    async fn a_nodes_lease_is_reused_at_the_same_version_while_it_has_thirty_minutes() {
        let router = Router::start(vec![leased_answer("ag-ar770", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let first = granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        // Confirmed a moment ago: no call, the same grant.
        let soon = NOW + CONFIRM_FOR_MS;
        assert_eq!(grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), soon), None);
        let second = granted_on_lease(&grants, &node(), turn(THREAD, "m2"), soon).await;
        assert_eq!(second, first, "the same grant, at the same version");
        assert_eq!(leases(&router).len(), 1);
        // Later, with 30 minutes still left: asked only to confirm it, and
        // the same token again is the same grant.
        let later = NOW + 20 * 60_000;
        let confirm = grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), later).expect("confirmed only lately");
        assert!(confirm.confirm_only);
        let again = granted_on_lease(&grants, &node(), turn(THREAD, "m2"), later).await;
        assert_eq!(again, first, "the same grant, at the same version");
        assert_eq!(leases(&router).len(), 2);
        assert_eq!(leases(&router)[1].body, leases(&router)[0].body, "a confirmation is asked as any lease");
        assert_eq!(grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), later + CONFIRM_FOR_MS), None, "confirmed");
        // Another model: asked for again, and the same token again keeps the version.
        let other_model = TurnOf { model: Some("gemini-4-flash"), ..turn(THREAD, "m3") };
        assert!(grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &other_model, later).is_some_and(|r| !r.confirm_only));
        let third = granted_on_lease(&grants, &node(), other_model, later).await;
        assert_eq!(third.version, first.version);
        assert_eq!(leases(&router).len(), 3);
        // Under 30 minutes left: asked for again. The router's renewed token is
        // a new version; until then the fresh answer is handed to the turns that
        // waited on it even with under 30 (but over 29) minutes left.
        let late = NOW + HOUR - REUSE_LEFT_MS + 1;
        let request = grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m4"), late).expect("under 30 minutes left");
        assert!(!request.confirm_only, "leased anew, not confirmed");
        router.answer(vec![leased_answer("ag-ar770", "ya29.one", NOW + HOUR)]);
        let answer = Broker::new(crate::grant_broker::BrokerSettings { url: router.url.clone(), key: None }, None).lease(&request).await;
        grants.lease_taken(&node(), &request, answer, late).unwrap();
        assert_eq!(grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m4"), late), None, "fresh");
        assert_eq!(grants.version_out(&node(), "antigravity"), Some(first.version), "the same token: the same version");
        router.answer(vec![leased_answer("ag-ar770", "ya29.two", NOW + 2 * HOUR)]);
        let fourth = granted_on_lease(&grants, &node(), turn(THREAD, "m5"), late + FRESH_MS + 1).await;
        assert!(fourth.version > first.version && token_file(&fourth)["token"] == "ya29.two");
    }

    /// Two threads on one node share its lease: the second is handed it as
    /// it is, each turn's failure is reported against what that turn was
    /// handed, and a failure lets the node's lease go so the next turn there
    /// is leased anew.
    #[tokio::test]
    async fn threads_on_one_node_share_its_lease_and_report_their_own_turns() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        let a = granted_on_lease(&grants, &node(), turn(THREAD, "a1"), NOW).await;
        let b = granted_on_lease(&grants, &node(), turn(OTHER, "b1"), NOW + 1_000).await;
        assert_eq!(a, b);
        assert_eq!(leases(&router).len(), 1);
        assert_eq!(lock(&grants.out).get(&(node(), "antigravity".into())).unwrap().last_turn, NOW + 1_000);
        // A failure reported against another message than the turn handed: nothing.
        assert!(grants.report_failed_turn(THREAD, Some("a0"), "429 Too Many Requests", false, NOW).is_none());
        let reported = grants.report_failed_turn(THREAD, Some("a1"), "429 Too Many Requests", false, NOW).expect("reported");
        reported.done.await.unwrap();
        let told = router.took().into_iter().find(|t| t.path.ends_with("/feedback")).expect("told");
        assert_eq!((told.body["account_id"].as_str(), told.body["access_token"].as_str(), told.body["outcome"].as_str()), (Some("ag-1"), Some("ya29.one"), Some("rate_limited")));
        assert_eq!(told.body["session"], format!("node:{}", node()));
        // The node's lease is let go: the other thread's next turn is leased anew.
        assert!(grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(OTHER, "b2"), NOW + 2_000).is_some());
        router.answer(vec![leased_answer("ag-2", "ya29.two", NOW + HOUR), (200, json!({ "ok": true }))]);
        let b2 = granted_on_lease(&grants, &node(), turn(OTHER, "b2"), NOW + 2_000).await;
        assert_eq!(b2.account, "pill-router:ag-2");
        // B's own turn on the first lease is not reported twice, nor against A's.
        assert!(grants.report_failed_turn(OTHER, Some("b1"), "429", false, NOW).is_none());
        // A stopped turn is never reported.
        assert!(grants.report_failed_turn(OTHER, Some("b2"), "429 Too Many Requests", true, NOW).is_none());
        assert!(grants.report_failed_turn(OTHER, Some("b2"), "HTTP 401 Unauthorized", false, NOW).is_some_and(|r| r.rotate && !r.banned));
    }

    /// Antigravity's usage-limit banner on a leased account is reported as
    /// `quota_exhausted` with its whole reset, and until the report is in
    /// (and a moment after) no sibling thread on the same broker is leased
    /// that account: a lease that leaves no account but it waits, never
    /// fails, and the account comes back once the window has passed.
    #[tokio::test]
    async fn an_exhausted_account_is_left_out_for_sibling_threads_while_it_is_reported() {
        const BANNER: &str = "Usage Limit Reached\n\nYou have reached your current quota for this period. Your limit will reset in 51 minutes, 9 seconds.";
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        granted_on_lease(&grants, &node(), turn(THREAD, "a1"), NOW).await;
        granted_on_lease(&grants, &node(), turn(OTHER, "b1"), NOW).await;
        let reported = grants.report_failed_turn(THREAD, Some("a1"), BANNER, false, NOW).expect("reported");
        assert!(reported.rotate && !reported.banned);
        // Read before the report is in: the sibling is never handed ag-1.
        let sibling = grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(OTHER, "b2"), NOW + 1_000).expect("leased anew");
        assert_eq!(sibling.exclude_accounts, vec!["ag-1".to_owned()]);
        assert_eq!(sibling.shared_exclusions, vec!["ag-1".to_owned()]);
        reported.done.await.unwrap();
        let told = router.took().into_iter().find(|t| t.path.ends_with("/feedback")).expect("told");
        assert_eq!(told.body["outcome"], "quota_exhausted");
        assert_eq!(told.body["retry_after_secs"], 51 * 60 + 9);
        assert!(told.body["reason"].as_str().unwrap().starts_with("Usage Limit Reached"));
        // ag-1 handed back to the sibling anyway: never handed on, and asked
        // again once the window has passed (never a dead end).
        let handed_back = grants.lease_taken(&node(), &sibling, Ok(crate::grant_broker::tests::lease("ag-1", "ya29.one", NOW + HOUR)), NOW + 1_000);
        assert!(matches!(handed_back, Err(LeaseError::Retryable { .. })), "{handed_back:?}");
        // Nothing else to lease: the sibling waits (never refused for good),
        // and asks again within the window.
        let none = grants.lease_taken(&node(), &sibling, Err(LeaseError::Retryable { retry_after: None, message: "no eligible account".into(), no_eligible: true, broker_transient: false }), NOW + 1_000);
        assert!(matches!(&none, Err(LeaseError::Retryable { retry_after: Some(wait), .. }) if *wait <= Duration::from_millis(RECENT_FAILURE_MS as u64)), "{none:?}");
        let longer = grants.lease_taken(&node(), &sibling, Err(LeaseError::Retryable { retry_after: Some(Duration::from_secs(5)), message: "limited".into(), no_eligible: true, broker_transient: false }), NOW + 1_000);
        assert!(matches!(&longer, Err(LeaseError::Retryable { retry_after: Some(wait), .. }) if *wait == Duration::from_secs(5)), "{longer:?}");
        // Past the window: nothing left out, and the upkeep forgets it.
        let past = NOW + crate::grant_broker::FEEDBACK_WITHIN.as_millis() as Millis + RECENT_FAILURE_MS;
        let later = grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &TurnOf { turn: Some("turn-9"), ..turn(OTHER, "b4") }, past);
        assert!(later.is_none_or(|request| request.exclude_accounts.is_empty()));
        let _ = grants.keep_up(None, &Routing::default(), &[], past).await;
        assert!(lock(&grants.recent_failed).is_empty());
    }

    /// Review 1 P1-1: the banner on the last account a turn can lease
    /// (one pooled account): its retry is refused as every account having
    /// failed, and the limit it hit (what it said, when) is kept for the
    /// runner, which watches the thread rather than leave it refused. A ban
    /// or a refused token keeps none.
    #[tokio::test]
    async fn the_last_accounts_limit_is_kept_for_the_watch() {
        const BANNER: &str = "Usage Limit Reached\n\nYou have reached your current quota for this period. Your limit will reset in 51 minutes, 9 seconds.";
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        let reported = grants.report_failed_turn(THREAD, Some("m1"), BANNER, false, NOW).expect("reported");
        assert!(reported.rotate);
        reported.done.await.unwrap();
        let again = TurnOf { message: Some("again-1"), ..turn(THREAD, "m1") };
        let request = grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &again, NOW + 1_000).expect("leased anew");
        assert_eq!(request.exclude_accounts, vec!["ag-1".to_owned()]);
        assert!(request.shared_exclusions.is_empty(), "its own failure, not a sibling's");
        let none = grants.lease_taken(&node(), &request, Err(LeaseError::Retryable { retry_after: None, message: "no eligible account".into(), no_eligible: true, broker_transient: false }), NOW + 1_000);
        assert!(matches!(&none, Err(LeaseError::Permanent { message, .. }) if message.contains(EVERY_ACCOUNT_FAILED)), "{none:?}");
        assert_eq!(grants.turn_limit(THREAD), Some(TurnLimit { reason: BANNER.to_owned(), at: NOW }));
        // A ban keeps no limit to wait out.
        let banned = router.grants(None, None);
        router.answer(vec![leased_answer("ag-3", "ya29.three", NOW + HOUR), (200, json!({ "ok": true }))]);
        granted_on_lease(&banned, &node(), turn(OTHER, "o1"), NOW).await;
        banned.report_failed_turn(OTHER, Some("o1"), "403 TOS_VIOLATION", false, NOW).expect("reported").done.await.unwrap();
        assert_eq!(banned.turn_limit(OTHER), None);
    }

    /// A refused token (401) is only renewed by the broker: no other thread
    /// leaves its account out.
    #[tokio::test]
    async fn a_refused_token_is_not_left_out_for_sibling_threads() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        granted_on_lease(&grants, &node(), turn(THREAD, "a1"), NOW).await;
        let reported = grants.report_failed_turn(THREAD, Some("a1"), "HTTP 401 Unauthorized", false, NOW).expect("reported");
        reported.done.await.unwrap();
        let sibling = grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(OTHER, "b1"), NOW + 1_000).expect("leased anew");
        assert!(sibling.exclude_accounts.is_empty(), "{sibling:?}");
    }

    /// C1: a turn Google turned away (403 `TOS_VIOLATION`) is reported as a
    /// day-long limit, which the router takes as locking the account and
    /// unbinding it, never as `unauthorized`; tried again, it leaves that
    /// account out, takes another, and is refused if handed it again. A turn
    /// is tried again on another account at most [`MOST_ROTATIONS`] times,
    /// and refused once no account is left it has not failed on.
    #[tokio::test]
    async fn a_turn_turned_away_by_google_never_gets_that_account_again() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (200, json!({ "ok": true, "locked": true }))]).await;
        let grants = router.grants(None, None);
        granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        let reported = grants.report_failed_turn(THREAD, Some("m1"), "cloudcode-pa answered 403 PERMISSION_DENIED: TOS_VIOLATION", false, NOW).expect("reported");
        assert!(reported.rotate && reported.banned);
        reported.done.await.unwrap();
        let told = router.took().into_iter().find(|t| t.path.ends_with("/feedback")).expect("told");
        assert_eq!(told.body["outcome"], "rate_limited");
        assert_eq!(told.body["retry_after_secs"], 86_400);
        assert_eq!(told.body["access_token"], "ya29.one");
        // Tried again (another message, the same turn): ag-1 left out.
        let again = TurnOf { message: Some("again-1"), ..turn(THREAD, "m1") };
        let request = grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &again, NOW + 1_000).expect("leased anew");
        assert_eq!(request.exclude_accounts, vec!["ag-1".to_owned()]);
        router.answer(vec![leased_answer("ag-2", "ya29.two", NOW + HOUR)]);
        let rotated = granted_on_lease(&grants, &node(), again, NOW + 1_000).await;
        assert_eq!(rotated.account, "pill-router:ag-2");
        assert_eq!(leases(&router).last().unwrap().body["exclude_accounts"], json!(["ag-1"]));
        // The router handing back the banned account: refused, never handed on.
        let handed_back = grants.lease_taken(&node(), &request, Ok(crate::grant_broker::tests::lease("ag-1", "ya29.one", NOW + HOUR)), NOW + 2_000);
        assert!(matches!(handed_back, Err(LeaseError::Permanent { .. })), "{handed_back:?}");
        // No account left: refused, not held.
        let none = grants.lease_taken(&node(), &request, Err(LeaseError::Retryable { retry_after: None, message: "no eligible account".into(), no_eligible: true, broker_transient: false }), NOW + 2_000);
        assert!(matches!(&none, Err(LeaseError::Permanent { message, .. }) if message.contains("every account")), "{none:?}");
        // At most MOST_ROTATIONS tries again at once on another account.
        let mut rotations = 1;
        let mut account = 2;
        loop {
            let message = format!("again-{account}");
            let try_again = TurnOf { message: Some(&message), ..turn(THREAD, "m1") };
            router.answer(vec![leased_answer(&format!("ag-{}", account + 1), &format!("ya29.{account}"), NOW + HOUR), (200, json!({ "ok": true }))]);
            granted_on_lease(&grants, &node(), try_again, NOW + 3_000).await;
            let reported = grants.report_failed_turn(THREAD, Some(&message), "403 TOS_VIOLATION", false, NOW).expect("reported");
            // Told before the next answers are set: the router answers in turn.
            reported.done.await.unwrap();
            rotations += 1;
            if !reported.rotate {
                break;
            }
            account += 1;
            assert!(rotations <= MOST_ROTATIONS, "rotated past the cap");
        }
        assert_eq!(rotations, MOST_ROTATIONS + 1);
        // Every account it was turned away on stays left out, past the cap too.
        let after = TurnOf { message: Some("last"), ..turn(THREAD, "m1") };
        let left_out = grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &after, NOW + 4_000).unwrap().exclude_accounts;
        assert_eq!(left_out.len(), MOST_ROTATIONS as usize + 1, "{left_out:?}");
        // A new turn of the thread leaves out only what any thread's turn
        // was turned away on a moment ago; once that has passed, none.
        let fresh_turn = TurnOf { turn: Some("turn-2"), ..turn(THREAD, "n1") };
        let fresh = grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &fresh_turn, NOW + 4_000).unwrap();
        assert_eq!(fresh.exclude_accounts, fresh.shared_exclusions);
        let past = NOW + crate::grant_broker::FEEDBACK_WITHIN.as_millis() as Millis + RECENT_FAILURE_MS;
        assert!(grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &fresh_turn, past).unwrap().exclude_accounts.is_empty());
        grants.forget_thread(THREAD);
        assert!(lock(&grants.failed).get(THREAD).is_none());
    }

    /// M4: a thread whose next turn runs on no lease (Antigravity moved to an
    /// API provider, or the thread on another harness) forgets what its last
    /// turn was handed: its own failures are never reported to the broker.
    #[tokio::test]
    async fn a_thread_off_its_lease_never_reports_to_the_broker() {
        let router = Router::start(vec![leased_answer("ag-ar770", "ya29.leased", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let grant = granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        let gemini: Account = serde_json::from_value(json!({
            "name": "router-gemini", "kind": "key", "provider": "api-custom", "format": "gemini", "address": "http://127.0.0.1:18080",
            "credential": "account:router-gemini", "state": "ok", "rev": 1, "created_rev": 1,
            "api": { "preset": "custom", "label": "Router", "wire": "gemini", "harnesses": ["antigravity"] },
        }))
        .unwrap();
        let mut routing = Routing::default();
        routing.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("router-gemini".into()) });
        assert_eq!(grants.lease_needed(&node(), "antigravity", &routing, std::slice::from_ref(&gemini), &turn(THREAD, "m2"), NOW), None);
        let (auth, back) = grants.for_turn(None, &node(), "antigravity", &routing, std::slice::from_ref(&gemini), turn(THREAD, "m2"), NOW).await;
        assert_eq!(auth, Ok(TurnAuth::Api));
        let back = back.expect("taken back");
        assert!(back.revoked && back.account == "pill-router:ag-ar770" && back.version == grant.version + 1, "{back:?}");
        // Its API provider's 429: not the broker's to hear.
        assert!(grants.report_failed_turn(THREAD, Some("m2"), "429 Too Many Requests", false, NOW).is_none());
        // Another harness for the thread: the same.
        granted_on_lease(&grants, &node(), turn(OTHER, "o1"), NOW).await;
        let (auth, _) = grants.for_turn(None, &node(), "claude-code", &Routing::default(), &[], turn(OTHER, "o2"), NOW).await;
        assert_eq!(auth, Ok(TurnAuth::Account { grant: None }));
        assert!(grants.report_failed_turn(OTHER, Some("o2"), "HTTP 401 Unauthorized", false, NOW).is_none());
        let opencode_routing = {
            let mut r = Routing::default();
            r.harnesses.insert("opencode".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("router-gemini".into()) });
            r
        };
        granted_on_lease(&grants, &node(), turn(OTHER, "o3"), NOW).await;
        let _ = grants.for_turn(None, &node(), "opencode", &opencode_routing, std::slice::from_ref(&gemini), turn(OTHER, "o4"), NOW).await;
        assert!(grants.report_failed_turn(OTHER, Some("o4"), "429", false, NOW).is_none());
        assert_eq!(router.took().iter().filter(|t| t.path.ends_with("/feedback")).count(), 0);
    }

    /// The broker's answers, read as worth trying again (429 with its
    /// `Retry-After`, 503, 5xx, unreachable, silent, a token under 29
    /// minutes) or not (its key, the model, subscriptions, Google, nothing
    /// usable), each with what to tell a member.
    #[tokio::test]
    async fn the_brokers_refusals_are_read_as_worth_trying_again_or_not() {
        let request = LeaseRequest { model: Some("gemini-4-neon-high".into()), session: node_session("nod_1"), exclude_accounts: Vec::new(), source: LeaseSource::Env, shared_exclusions: Vec::new(), confirm_only: false };
        let retryable: Vec<((u16, Value), Option<Duration>, &str)> = vec![
            ((429, json!({ "__retry_after": 7, "error": { "type": "rate_limit_error", "message": "every account is limited" } })), Some(Duration::from_secs(7)), "429"),
            ((429, json!({ "error": { "message": "limited, retry after 90s" } })), Some(Duration::from_secs(90)), "429"),
            ((503, json!({ "error": { "type": "no_eligible_account" } })), None, "503"),
            ((502, json!({})), None, "502"),
        ];
        for (answer, wait, says) in retryable {
            let router = Router::start(vec![answer]).await;
            let broker = Broker::new(crate::grant_broker::BrokerSettings { url: router.url.clone(), key: None }, None);
            match broker.lease(&request).await {
                Err(LeaseError::Retryable { retry_after, message, .. }) => {
                    assert_eq!(retry_after, wait, "{says}");
                    assert!(message.contains(says), "{says}: {message}");
                }
                other => panic!("{says}: {other:?}"),
            }
        }
        let permanent: Vec<((u16, Value), &str, &str)> = vec![
            ((401, json!({ "error": "bad key" })), "PILL_HUB_ANTIGRAVITY_GRANT_BROKER_KEY", "§"),
            ((403, json!({ "error": { "type": "authentication_error" } })), "PILL_HUB_ANTIGRAVITY_GRANT_BROKER_KEY", "§"),
            ((403, json!({ "error": { "type": "model_not_allowed", "message": "not on this plan" } })), "model_not_allowed", "KEY"),
            ((403, json!({ "error": { "type": "permission_error", "message": "subscription_refusal" } })), "subscriptions refuse", "KEY"),
            ((403, json!({ "error": { "status": "PERMISSION_DENIED", "message": "TOS_VIOLATION" } })), "turned away by Google", "KEY"),
            ((200, json!({ "nothing": true })), "JSON", "§"),
            ((404, json!({})), "404", "§"),
        ];
        for (answer, says, never) in permanent {
            let router = Router::start(vec![answer]).await;
            let broker = Broker::new(crate::grant_broker::BrokerSettings { url: router.url.clone(), key: None }, None);
            match broker.lease(&request).await {
                Err(err @ LeaseError::Permanent { .. }) => {
                    let message = err.message();
                    assert!(message.contains(says) && !message.contains(never), "{says}: {message}");
                    // Only a refusal of the model asked for is that model's
                    // alone: every other is the harness's, whatever the model.
                    assert_eq!(err.model_only(), says == "model_not_allowed", "{says}: {err:?}");
                }
                other => panic!("{says}: {other:?}"),
            }
        }
        // Nothing listening there, or nothing answering: worth trying again.
        let gone = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", gone.local_addr().unwrap());
        drop(gone);
        let broker = Broker::new(crate::grant_broker::BrokerSettings { url, key: None }, None);
        assert!(matches!(broker.lease(&request).await, Err(LeaseError::Retryable { message, .. }) if message.contains("cannot be reached")));
        let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", silent.local_addr().unwrap());
        let broker = Broker::new(crate::grant_broker::BrokerSettings { url, key: None }, None).with_timeouts(Duration::from_millis(300), Duration::from_millis(300));
        assert!(matches!(broker.lease(&request).await, Err(LeaseError::Retryable { message, .. }) if message.contains("did not answer")));
        drop(silent);
        // A turn on a lease refused: never a grant of none (a sign-in of the node's).
        let router = Router::start(vec![(401, json!({}))]).await;
        let grants = router.grants(None, None);
        let (auth, back) = grants.for_turn(None, &node(), "antigravity", &Routing::default(), &[], turn(THREAD, "m1"), NOW).await;
        assert!(auth.expect_err("refused").starts_with("Antigravity's account could not be leased"));
        assert_eq!(back, None);
        // A token with under 29 minutes left: asked for again, never handed on.
        let grants = Grants::default();
        let short = grants.lease_taken(&node(), &request, Ok(crate::grant_broker::tests::lease("ag-1", "ya29.x", NOW + LEAST_LEFT_MS - 1)), NOW);
        assert!(matches!(short, Err(LeaseError::Retryable { .. })), "{short:?}");
        assert_eq!(grants.version_out(&node(), "antigravity"), None);
    }

    /// P0 (Antigravity isn't signed in): a node's lease is leased again by
    /// the upkeep about ten minutes before it lapses, or once it has, while
    /// its node still works on it, and the node is sent the new one; a
    /// broker that cannot lease then leaves the lease out as it is, never
    /// taken back. Far from its lapse, nothing is asked. It is taken back
    /// once its node ran no turn on it for twelve hours (a renewal never
    /// counts as one), or Antigravity moved off it.
    #[tokio::test]
    async fn the_upkeep_leases_again_ahead_of_a_lapse_and_takes_idle_leases_back() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let first = granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        assert!(grants.node_up(&node(), NOW).grant.is_some(), "connected");
        // Far from its lapse: no call.
        assert!(grants.keep_up(None, &Routing::default(), &[], NOW + HOUR - RENEW_AHEAD_MS - 60_000).await.is_empty());
        assert_eq!(leases(&router).len(), 1);

        // Near its lapse, the broker failing: kept as it is, nothing sent,
        // and not asked again before its wait is over.
        router.answer(vec![(503, json!({ "error": { "type": "no_eligible_account", "message": "none now" } }))]);
        let near = NOW + HOUR - 5 * 60_000;
        assert!(grants.keep_up(None, &Routing::default(), &[], near).await.is_empty(), "a failed renewal takes nothing back");
        assert_eq!(leases(&router).len(), 2, "asked");
        assert_eq!(grants.version_out(&node(), "antigravity"), Some(first.version));
        assert!(grants.keep_up(None, &Routing::default(), &[], near + RENEW_BACKOFF_MS - 1).await.is_empty());
        assert_eq!(leases(&router).len(), 2, "not asked again within its wait");

        // Then leased again: the node is sent the new token at a new version.
        router.answer(vec![leased_answer("ag-2", "ya29.two", near + HOUR)]);
        let frames = grants.keep_up(None, &Routing::default(), &[], near + RENEW_BACKOFF_MS).await;
        let renewed: Vec<&HarnessGrant> = frames.iter().filter_map(|(n, f)| match f { HubFrame::Grant(g) if *n == node() && !g.revoked => Some(g), _ => None }).collect();
        assert!(matches!(&renewed[..], [g] if g.account == "pill-router:ag-2" && g.version > first.version), "{frames:?}");
        assert_eq!(token_file(renewed[0])["token"], "ya29.two");
        let took = leases(&router);
        assert_eq!(took.len(), 3);
        assert_eq!(took[2].body["session"], format!("node:{}", node()), "the node's own session");
        assert_eq!(took[2].body["model"], "gemini-4-neon-high", "the model it was leased for");
        let sent = lock(&grants.out).get(&(node(), "antigravity".into())).cloned().unwrap();
        assert_eq!(sent.last_turn, NOW, "a renewal is no turn");
        assert_eq!(sent.version, renewed[0].version);
        // The next turn on the node is handed it as it is, with no call: a
        // renewal confirms it.
        let next = granted_on_lease(&grants, &node(), turn(THREAD, "m2"), near + RENEW_BACKOFF_MS + CONFIRM_FOR_MS).await;
        assert_eq!((next.version, token_file(&next)["token"].as_str()), (renewed[0].version, Some("ya29.two")));
        assert_eq!(leases(&router).len(), 3);

        // Lapsed already, its node not idle: leased again all the same.
        router.answer(vec![leased_answer("ag-2", "ya29.three", near + 3 * HOUR)]);
        let frames = grants.keep_up(None, &Routing::default(), &[], near + HOUR + 60_000).await;
        assert!(frames.iter().any(|(_, f)| matches!(f, HubFrame::Grant(g) if !g.revoked && g.account == "pill-router:ag-2")), "{frames:?}");

        // Twelve hours with no turn: taken back, never leased again.
        let before = leases(&router).len();
        let idle = near + RENEW_BACKOFF_MS + CONFIRM_FOR_MS + KEEP_AFTER_TURN_MS + 1;
        let frames = grants.keep_up(None, &Routing::default(), &[], idle).await;
        assert!(matches!(&revokes(&frames)[..], [g] if g.account == "pill-router:ag-2"), "{frames:?}");
        assert_eq!(leases(&router).len(), before, "an idle node's lease costs the router nothing");
        assert_eq!(grants.version_out(&node(), "antigravity"), None);
        // Moved to an API provider: taken back at once.
        granted_on_lease(&grants, &node(), turn(THREAD, "m2"), NOW).await;
        let mut routing = Routing::default();
        routing.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("Gone".into()) });
        let frames = grants.keep_up(None, &routing, &[], NOW).await;
        assert_eq!(revokes(&frames).len(), 1);
    }

    /// The broker's key, where the environment names none, is the hub
    /// secret kept for it.
    #[tokio::test]
    async fn the_brokers_key_is_read_from_the_hubs_secrets() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.x", NOW + HOUR)]).await;
        let (_dir, keys, _feed) = feed_of(&[], &[]);
        keys.put_secret(crate::grant_broker::KEY_SECRET, "kept-key", NOW).unwrap();
        let request = LeaseRequest { model: None, session: node_session("nod_1"), exclude_accounts: Vec::new(), source: LeaseSource::Env, shared_exclusions: Vec::new(), confirm_only: false };
        let lease = |key: Option<&str>, keys: Option<Arc<crate::keys::Keys>>| Broker::new(crate::grant_broker::BrokerSettings { url: router.url.clone(), key: key.map(str::to_owned) }, keys);
        lease(None, Some(keys.clone())).lease(&request).await.unwrap();
        assert_eq!(router.took()[0].authorization.as_deref(), Some("Bearer kept-key"));
        // The environment's wins.
        lease(Some("env-key"), Some(keys)).lease(&request).await.unwrap();
        assert_eq!(router.took()[1].authorization.as_deref(), Some("Bearer env-key"));
        // None at all: no header.
        lease(None, None).lease(&request).await.unwrap();
        assert_eq!(router.took()[2].authorization, None);
    }

    /// A lease that crossed from 30 to 29 minutes left between the runner's
    /// look ([`Grants::lease_needed`]) and the turn being handed its grant is
    /// handed on as it is: no inline call to the broker. Under 29 minutes it
    /// is leased anew.
    #[tokio::test]
    async fn a_lease_crossing_thirty_minutes_mid_dispatch_is_handed_on_without_a_call() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let first = granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        // The runner looked while 30 minutes were left, the lease confirmed
        // a moment before (and long past fresh): nothing to lease.
        let looked = NOW + HOUR - REUSE_LEFT_MS;
        confirmed_at(&grants, &node(), looked);
        assert_eq!(grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), looked), None);
        // Handed a moment later, with just under 30 left (and long past fresh).
        let handed = looked + 1;
        assert!(grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), handed).is_some(), "the runner would lease again");
        let second = granted_on_lease(&grants, &node(), turn(THREAD, "m2"), handed).await;
        assert_eq!(second, first, "the node's lease, as it is");
        assert_eq!(leases(&router).len(), 1, "no call to the broker in the turn");
        // At exactly 29 minutes left: still handed on.
        confirmed_at(&grants, &node(), NOW + HOUR - LEAST_LEFT_MS);
        granted_on_lease(&grants, &node(), turn(THREAD, "m3"), NOW + HOUR - LEAST_LEFT_MS).await;
        assert_eq!(leases(&router).len(), 1);
        // Under 29: leased anew, inline.
        router.answer(vec![leased_answer("ag-1", "ya29.two", NOW + 2 * HOUR)]);
        let leased_at = NOW + HOUR - LEAST_LEFT_MS + 1;
        let third = granted_on_lease(&grants, &node(), turn(THREAD, "m4"), leased_at).await;
        assert_eq!(leases(&router).len(), 2);
        assert_eq!(token_file(&third)["token"], "ya29.two");
        // A spoiled lease, another model or an excluded account is never handed on.
        let other_model = TurnOf { model: Some("gemini-4-flash"), ..turn(THREAD, "m5") };
        let out = lock(&grants.out).get(&(node(), "antigravity".into())).cloned().unwrap();
        let request = |turn: &TurnOf, exclude: Vec<String>| LeaseRequest { model: turn.model.map(str::to_owned), session: node_session(node().as_str()), exclude_accounts: exclude, source: LeaseSource::Env, shared_exclusions: Vec::new(), confirm_only: false };
        let at = leased_at + CONFIRM_FOR_MS;
        assert!(Grants::usable_now(&out, &request(&turn(THREAD, "m5"), Vec::new()), at));
        assert!(!Grants::usable_now(&out, &request(&other_model, Vec::new()), at));
        assert!(!Grants::usable_now(&out, &request(&turn(THREAD, "m5"), vec!["ag-1".into()]), at));
        let mut spoiled = out.clone();
        spoiled.leased.as_mut().unwrap().spoiled = true;
        assert!(!Grants::usable_now(&spoiled, &request(&turn(THREAD, "m5"), Vec::new()), at));
        // Confirmed too long ago, past the slack: never handed on as it is.
        assert!(Grants::usable_now(&out, &request(&turn(THREAD, "m5"), Vec::new()), at + CONFIRM_SLACK_MS));
        assert!(!Grants::usable_now(&out, &request(&turn(THREAD, "m5"), Vec::new()), at + CONFIRM_SLACK_MS + 1));
    }

    /// A lease the broker answering `request` with `answer` gave, or why not.
    async fn asked(router: &Router, request: &LeaseRequest, answer: (u16, Value)) -> Result<Lease, LeaseError> {
        router.answer(vec![answer]);
        Broker::new(crate::grant_broker::BrokerSettings { url: router.url.clone(), key: None }, None).lease(request).await
    }

    /// The broker could not be reached to confirm a node's lease: it failed
    /// (5xx but 503) or held the hub's key to its rate limit. The lease is
    /// handed on as it is for [`UNCONFIRMED_GRACE_MS`], with no call, then
    /// confirmed again, and once confirmed is handed on for
    /// [`CONFIRM_FOR_MS`] alone.
    #[tokio::test]
    async fn a_lease_the_broker_cannot_confirm_is_kept_for_a_grace() {
        let down = [
            (429, json!({ "error": { "type": "rate_limit_error", "message": "API key rate limit" } })),
            (429, json!({ "error": { "message": "api key rate limit" } })),
            (500, json!({ "error": { "message": "boom" } })),
            (502, json!({})),
            (504, json!({})),
        ];
        for answer in down {
            let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
            let grants = router.grants(None, None);
            let first = granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
            let at = NOW + CONFIRM_FOR_MS + 1;
            let request = grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), at).expect("to be confirmed");
            assert!(request.confirm_only, "{answer:?}");
            let result = asked(&router, &request, answer.clone()).await;
            assert!(result.as_ref().is_err_and(LeaseError::broker_transient), "{answer:?}: {result:?}");
            assert_eq!(grants.lease_taken(&node(), &request, result, at), Ok(LeaseTaken::KeptUnconfirmed), "{answer:?}");
            assert_eq!(grants.version_out(&node(), "antigravity"), Some(first.version));
            assert_eq!(grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), at + UNCONFIRMED_GRACE_MS), None, "{answer:?}: kept for the grace");
            let kept = granted_on_lease(&grants, &node(), turn(THREAD, "m2"), at + UNCONFIRMED_GRACE_MS).await;
            assert_eq!(kept, first, "{answer:?}");
            assert_eq!(leases(&router).len(), 2, "{answer:?}: no call within the grace");
            // Past the grace (and the slack a turn handed its grant has):
            // confirmed again, the router back.
            let after = at + UNCONFIRMED_GRACE_MS + CONFIRM_SLACK_MS + 1;
            assert!(grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m3"), after).is_some_and(|r| r.confirm_only), "{answer:?}");
            router.answer(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]);
            assert_eq!(granted_on_lease(&grants, &node(), turn(THREAD, "m3"), after).await, first, "{answer:?}");
            assert_eq!(leases(&router).len(), 3, "{answer:?}");
            assert_eq!(grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m4"), after + CONFIRM_FOR_MS), None, "{answer:?}");
            assert!(grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m4"), after + CONFIRM_FOR_MS + 1).is_some(), "{answer:?}: confirmed for {CONFIRM_FOR_MS} ms alone");
        }
    }

    /// The router refusing the accounts (none it can lease, every one
    /// limited, the key's budget spent, or any 429 not known to be the key's
    /// rate limit) is never waited out on the node's lease: the turn is
    /// refused, and the next is still to confirm it. A pool at its limits
    /// still names no account none can be leased for, so a turn rotating off
    /// its accounts waits rather than failing.
    #[tokio::test]
    async fn a_refusal_of_the_accounts_never_keeps_the_nodes_lease() {
        let refused = [
            (503, json!({ "error": { "type": "no_eligible_account", "message": "no enabled Antigravity account is configured for this request" } })),
            (429, json!({ "error": { "type": "rate_limit_error", "message": "every eligible Antigravity account is rate limited or out of quota" } })),
            (429, json!({ "error": { "type": "budget_exceeded", "message": "API key monthly USD cap reached" } })),
            (429, json!({ "error": { "type": "budget_exceeded", "message": "API key rate limit" } })),
            (429, json!({ "error": { "type": "rate_limit_error", "message": "slow down" } })),
            (429, json!({})),
        ];
        for answer in refused {
            let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
            let grants = router.grants(None, None);
            granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
            // Past the slack: a turn handed its grant now confirms it first.
            let at = NOW + CONFIRM_FOR_MS + CONFIRM_SLACK_MS + 1;
            let request = grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), at).expect("to be confirmed");
            let result = asked(&router, &request, answer.clone()).await;
            assert!(result.as_ref().is_err_and(|err| !err.broker_transient()), "{answer:?}: {result:?}");
            let taken = grants.lease_taken(&node(), &request, result, at);
            assert!(matches!(taken, Err(LeaseError::Retryable { broker_transient: false, .. })), "{answer:?}: {taken:?}");
            assert!(grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), at).is_some_and(|r| !r.confirm_only), "{answer:?}: refused, so leased anew");
            // A turn handed its grant now is refused, never run on it.
            let (auth, _) = grants.for_turn(None, &node(), "antigravity", &Routing::default(), &[], turn(THREAD, "m2"), at).await;
            assert!(auth.is_err(), "{answer:?}: {auth:?}");
            assert_eq!(leases(&router).len(), 3, "{answer:?}");
        }
        // A pool at its limits, for a turn rotating off an account: waited
        // out, never a dead end.
        let router = Router::start(vec![(429, json!({ "error": { "type": "rate_limit_error", "message": "every eligible Antigravity account is rate limited or out of quota" } }))]).await;
        let grants = router.grants(None, None);
        let request = LeaseRequest { model: None, session: node_session(node().as_str()), exclude_accounts: vec!["ag-x".into()], source: LeaseSource::Env, shared_exclusions: Vec::new(), confirm_only: false };
        let result = Broker::new(crate::grant_broker::BrokerSettings { url: router.url.clone(), key: None }, None).lease(&request).await;
        assert!(matches!(grants.lease_taken(&node(), &request, result, NOW), Err(LeaseError::Retryable { no_eligible: false, broker_transient: false, .. })));
    }

    /// The broker failing to answer, as a router restarting or a hung one
    /// would: no lease, the key's limit not hit either.
    fn unanswered() -> Result<Lease, LeaseError> {
        Err(LeaseError::Retryable { retry_after: None, message: "pill-router did not answer within 5 s".into(), no_eligible: false, broker_transient: true })
    }

    /// Review 1 P1-1: a refusal of the node's lease is kept on it. The
    /// broker then failing to answer (a 502, the key's rate limit, no
    /// answer in time) never hands it on: the turn is refused, and asks for
    /// a lease anew, never only a confirmation. Only a lease the broker
    /// gives clears it.
    #[tokio::test]
    async fn a_refused_lease_is_never_handed_on_when_the_broker_then_fails() {
        let refusals = [
            (503, json!({ "error": { "type": "no_eligible_account", "message": "no enabled Antigravity account is configured for this request" } })),
            (429, json!({ "error": { "type": "rate_limit_error", "message": "every eligible Antigravity account is rate limited or out of quota" } })),
        ];
        let failures = [Some((502, json!({}))), Some((429, json!({ "error": { "type": "rate_limit_error", "message": "API key rate limit" } }))), None];
        for refusal in refusals {
            for failure in failures.clone() {
                let case = format!("{refusal:?} then {failure:?}");
                let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
                let grants = router.grants(None, None);
                let first = granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
                let at = NOW + CONFIRM_FOR_MS + CONFIRM_SLACK_MS + 1;
                let confirm = grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), at).expect("to be confirmed");
                assert!(confirm.confirm_only, "{case}");
                let refused = asked(&router, &confirm, refusal.clone()).await;
                assert!(grants.lease_taken(&node(), &confirm, refused, at).is_err(), "{case}");
                let again = grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), at).expect("refused");
                assert!(!again.confirm_only, "{case}: leased anew, never only confirmed");
                let failed = match &failure {
                    Some(answer) => asked(&router, &again, answer.clone()).await,
                    None => unanswered(),
                };
                assert!(failed.as_ref().is_err_and(LeaseError::broker_transient), "{case}: {failed:?}");
                let taken = grants.lease_taken(&node(), &again, failed, at);
                assert!(matches!(taken, Err(LeaseError::Retryable { broker_transient: true, .. })), "{case}: {taken:?}");
                {
                    let out = lock(&grants.out);
                    assert!(!Grants::usable_now(out.get(&(node(), "antigravity".into())).unwrap(), &again, at), "{case}");
                }
                // A turn handed its grant now asks for a lease anew, which
                // the broker, still failing, does not give: refused.
                router.answer(vec![failure.clone().unwrap_or((502, json!({})))]);
                let (auth, _) = grants.for_turn(None, &node(), "antigravity", &Routing::default(), &[], turn(THREAD, "m2"), at).await;
                assert!(auth.is_err(), "{case}: {auth:?}");
                // The broker leasing it again (the same token) clears it.
                router.answer(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]);
                assert_eq!(granted_on_lease(&grants, &node(), turn(THREAD, "m3"), at).await, first, "{case}: the same token, the same grant");
                assert_eq!(grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m4"), at + CONFIRM_FOR_MS), None, "{case}: handed on again");
                assert_eq!(grants.lease_taken(&node(), &confirm, unanswered(), at + CONFIRM_FOR_MS + 1), Ok(LeaseTaken::KeptUnconfirmed), "{case}: a grace again");
            }
        }
    }

    /// Review 1 P1-1: a refusal of the node's lease that lands while it is
    /// handed on (in a grace, or in its confirmation's window) ends that at
    /// once, and the broker then failing to answer never starts another.
    #[tokio::test]
    async fn a_refusal_ends_the_nodes_grace_or_window_at_once() {
        let no_account = (503, json!({ "error": { "type": "no_eligible_account", "message": "no eligible account" } }));
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        let at = NOW + CONFIRM_FOR_MS + CONFIRM_SLACK_MS + 1;
        let confirm = grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), at).expect("to be confirmed");
        assert_eq!(grants.lease_taken(&node(), &confirm, unanswered(), at), Ok(LeaseTaken::KeptUnconfirmed));
        let within = at + 1_000;
        assert_eq!(grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), within), None, "in its grace");
        // A refusal of the same lease (a watch's probe, another turn's ask)
        // lands in the grace.
        let refused = asked(&router, &confirm, no_account.clone()).await;
        assert!(grants.lease_taken(&node(), &confirm, refused, within).is_err());
        assert!(grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), within).is_some_and(|r| !r.confirm_only), "the grace ended");
        {
            let out = lock(&grants.out);
            assert!(!Grants::usable_now(out.get(&(node(), "antigravity".into())).unwrap(), &confirm, within));
        }
        assert!(grants.lease_taken(&node(), &confirm, unanswered(), within + 1_000).is_err(), "never kept again");
        let (auth, _) = grants.for_turn(None, &node(), "antigravity", &Routing::default(), &[], turn(THREAD, "m3"), within + 1_000).await;
        assert!(auth.is_err(), "{auth:?}");

        // Within the window of a lease the broker gave a moment ago, too.
        router.answer(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]);
        let later = within + 2_000;
        granted_on_lease(&grants, &node(), turn(THREAD, "m4"), later).await;
        assert_eq!(grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m5"), later + 1_000), None);
        let refused = asked(&router, &confirm, no_account).await;
        assert!(grants.lease_taken(&node(), &confirm, refused, later + 1_000).is_err());
        assert!(grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m5"), later + 1_000).is_some(), "the window ended");
    }

    /// Review 1 P1-1: a refusal of a request that left the node's account
    /// out, or asked for another model, says nothing of the node's lease:
    /// it is handed on as before. One of the very lease, for good or not,
    /// refuses it.
    #[tokio::test]
    async fn a_refusal_of_another_account_or_model_leaves_the_nodes_lease_alone() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let first = granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        let asking = |model: &str, exclude: &[&str]| LeaseRequest {
            model: Some(model.into()),
            session: node_session(node().as_str()),
            exclude_accounts: exclude.iter().map(|a| a.to_string()).collect(),
            source: LeaseSource::Env,
            shared_exclusions: Vec::new(),
            confirm_only: false,
        };
        let none = || Err(LeaseError::Retryable { retry_after: None, message: "no eligible account".into(), no_eligible: true, broker_transient: false });
        let at = NOW + 1_000;
        assert!(grants.lease_taken(&node(), &asking("gemini-4-neon-high", &["ag-1"]), none(), at).is_err());
        assert!(grants.lease_taken(&node(), &asking("gemini-4-flash", &[]), none(), at).is_err());
        assert!(grants.lease_taken(&node(), &asking("gemini-4-flash", &[]), Err(LeaseError::permanent("pill-router refused the hub (403)")), at).is_err());
        assert_eq!(grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), at), None, "still the node's");
        assert_eq!(granted_on_lease(&grants, &node(), turn(THREAD, "m2"), at).await, first);
        assert_eq!(leases(&router).len(), 1);
        // Refused for good, the very lease: never handed on.
        assert!(grants.lease_taken(&node(), &asking("gemini-4-neon-high", &[]), Err(LeaseError::permanent("pill-router refused the hub (403)")), at).is_err());
        assert!(grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), at).is_some_and(|r| !r.confirm_only));
    }

    /// A spoiled lease, or one of a broker changed since, is never handed on
    /// unconfirmed, however the broker failed.
    #[tokio::test]
    async fn a_spoiled_or_stale_lease_is_never_kept_unconfirmed() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        let at = NOW + CONFIRM_FOR_MS + 1;
        let mut request = grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), at).expect("to be confirmed");
        let down = || Err(LeaseError::Retryable { retry_after: None, message: "pill-router did not answer".into(), no_eligible: false, broker_transient: true });
        let edit = |change: &dyn Fn(&mut Leased)| {
            let mut out = lock(&grants.out);
            change(out.get_mut(&(node(), "antigravity".into())).and_then(|sent| sent.leased.as_mut()).unwrap());
        };
        edit(&|leased| leased.spoiled = true);
        assert!(matches!(grants.lease_taken(&node(), &request, down(), at), Err(LeaseError::Retryable { broker_transient: true, .. })), "spoiled");
        edit(&|leased| leased.spoiled = false);
        // Of a pill-router the hub no longer has.
        let gone = LeaseSource::PillRouter { generation: 1 };
        edit(&|leased| leased.source = gone);
        request.source = gone;
        assert!(matches!(grants.lease_taken(&node(), &request, down(), at), Err(LeaseError::Retryable { broker_transient: true, .. })), "stale");
        edit(&|leased| leased.source = LeaseSource::Env);
        request.source = LeaseSource::Env;
        // An account the turn already failed on.
        let mut excluded = request.clone();
        excluded.exclude_accounts = vec!["ag-1".into()];
        assert!(grants.lease_taken(&node(), &excluded, down(), at).is_err(), "excluded");
        assert_eq!(grants.lease_taken(&node(), &request, down(), at), Ok(LeaseTaken::KeptUnconfirmed));
    }

    /// A lease with less left than one is reused with is handed on while the
    /// broker cannot be reached to lease another, so a turn never waits on a
    /// broker's outage with a good lease on its node: for the grace alone,
    /// down to [`KEPT_LEAST_MS`], and never once the broker refused the
    /// accounts.
    #[tokio::test]
    async fn a_short_but_good_lease_is_kept_while_the_broker_cannot_answer() {
        const MINUTE: Millis = 60_000;
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let first = granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        let needed = |at: Millis| grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), at);
        // Twenty minutes left: another is asked for, and cannot be had.
        let at = NOW + HOUR - 20 * MINUTE;
        let request = needed(at).expect("another lease");
        assert!(!request.confirm_only);
        assert_eq!(grants.lease_taken(&node(), &request, unanswered(), at), Ok(LeaseTaken::KeptUnconfirmed));
        assert_eq!(needed(at + UNCONFIRMED_GRACE_MS), None, "kept for the grace");
        let kept = granted_on_lease(&grants, &node(), turn(THREAD, "m2"), at + UNCONFIRMED_GRACE_MS).await;
        assert_eq!(kept, first, "the node's own, its lapse unchanged");
        assert_eq!(leases(&router).len(), 1, "never asked inline");
        assert!(needed(at + UNCONFIRMED_GRACE_MS + 1).is_some(), "asked for again past it");

        // Refused by the broker: its window ends, and no outage reopens it.
        let none = Err(LeaseError::Retryable { retry_after: None, message: "no eligible account".into(), no_eligible: true, broker_transient: false });
        assert!(grants.lease_taken(&node(), &request, none, at).is_err());
        assert!(needed(at).is_some());
        assert!(grants.lease_taken(&node(), &request, unanswered(), at).is_err(), "refused");

        // Too little left: never kept.
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        assert!(grants.lease_taken(&node(), &request, unanswered(), NOW + HOUR - KEPT_LEAST_MS + 1).is_err());
    }

    /// A renewal under way as the node's lease is kept short (the broker did
    /// not answer a turn's own ask meanwhile) is taken all the same: being
    /// kept is no change of the lease. An answer taken of it (another token,
    /// the same one for longer or no longer) or a refusal ends its being
    /// kept.
    #[tokio::test]
    async fn a_renewal_is_taken_though_the_lease_was_kept_short_meanwhile() {
        // Too little left to be reused, yet enough for the broker's same
        // token to be taken again.
        let at = NOW + HOUR - (LEAST_LEFT_MS + REUSE_LEFT_MS) / 2;
        let of = |grants: &Grants| lock(&grants.out).get(&(node(), "antigravity".to_owned())).and_then(|sent| sent.leased.clone()).expect("a lease out");
        let cases = [
            ("another account", leased_answer("ag-2", "ya29.two", at + HOUR), true),
            ("the same token, for longer", leased_answer("ag-1", "ya29.one", at + HOUR), true),
            ("the same token, no longer", leased_answer("ag-1", "ya29.one", NOW + HOUR), false),
        ];
        for (case, answer, granted) in cases {
            let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
            let grants = router.grants(None, None);
            granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
            assert!(grants.node_up(&node(), NOW).grant.is_some(), "connected");
            // The upkeep read the lease, and asks; meanwhile it is kept.
            let was = of(&grants);
            let request = grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), at).expect("another lease");
            assert_eq!(grants.lease_taken(&node(), &request, unanswered(), at), Ok(LeaseTaken::KeptUnconfirmed), "{case}");
            assert_eq!(of(&grants).short_until, at + UNCONFIRMED_GRACE_MS, "{case}");
            router.answer(vec![answer]);
            let renewed = grants.lease_again(&node(), &was, at).await;
            assert_eq!(renewed.is_some(), granted, "{case}: {renewed:?}");
            assert_eq!(of(&grants).short_until, 0, "{case}: kept so no longer");
        }

        // Refused: kept so no longer either.
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        let request = grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), at).expect("another lease");
        assert_eq!(grants.lease_taken(&node(), &request, unanswered(), at), Ok(LeaseTaken::KeptUnconfirmed));
        assert!(grants.lease_taken(&node(), &request, Err(LeaseError::permanent("refused")), at).is_err());
        assert_eq!((of(&grants).refused, of(&grants).short_until), (true, 0));
    }

    /// A confirmation that moves the node to another account (its own
    /// switched off in pill-router) is a new grant at once.
    #[tokio::test]
    async fn a_confirmation_onto_another_account_is_a_new_version_at_once() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let first = granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        router.answer(vec![leased_answer("ag-2", "ya29.two", NOW + HOUR)]);
        let moved = granted_on_lease(&grants, &node(), turn(THREAD, "m2"), NOW + CONFIRM_FOR_MS + CONFIRM_SLACK_MS + 1).await;
        assert!(moved.account == "pill-router:ag-2" && moved.version > first.version, "{moved:?}");
        assert_eq!(leases(&router).len(), 2);
    }

    /// A turn handed its grant with no look before (a system job's) has a
    /// lease confirmed longer than [`CONFIRM_SLACK_MS`] past its confirmation
    /// confirmed first; within the slack, never inline. A router that hangs
    /// costs that confirmation [`crate::grant_broker::CONFIRM_WITHIN`], not
    /// a lease's whole wait, and the lease is kept for the grace.
    #[tokio::test]
    async fn a_direct_turn_confirms_a_stale_lease_and_a_hung_router_costs_only_the_confirmation() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let first = granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        let edge = NOW + CONFIRM_FOR_MS + CONFIRM_SLACK_MS;
        assert!(grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), edge).is_some(), "the runner would confirm it");
        assert_eq!(granted_on_lease(&grants, &node(), turn(THREAD, "m2"), edge).await, first);
        assert_eq!(leases(&router).len(), 1, "never inline within the slack");
        let past = edge + 1;
        assert_eq!(granted_on_lease(&grants, &node(), turn(THREAD, "m3"), past).await, first);
        assert_eq!(leases(&router).len(), 2, "confirmed first");

        // The router hangs.
        let hung = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", hung.local_addr().unwrap());
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((stream, _)) = hung.accept().await {
                held.push(stream);
            }
        });
        let broker = Broker::new(crate::grant_broker::BrokerSettings { url, key: None }, None).with_timeouts(Duration::from_secs(30), Duration::from_secs(1)).with_confirm_within(Duration::from_millis(200));
        lock(&grants.slot).env_fallback = Some(Arc::new(broker));
        let stale = past + CONFIRM_FOR_MS + CONFIRM_SLACK_MS + 1;
        let started = std::time::Instant::now();
        let kept = granted_on_lease(&grants, &node(), turn(THREAD, "m4"), stale).await;
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
        assert_eq!(kept, first, "kept as it is");
        assert_eq!(grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m5"), stale + UNCONFIRMED_GRACE_MS), None, "kept for the grace");
        assert!(grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m5"), stale + UNCONFIRMED_GRACE_MS + 1).is_some());
    }

    /// The node's lease, as if the broker confirmed it at `at` (as a
    /// renewal giving the same token does: never fresh again for it).
    fn confirmed_at(grants: &Grants, node: &NodeId, at: Millis) {
        let mut out = lock(&grants.out);
        out.get_mut(&(node.clone(), "antigravity".into())).and_then(|sent| sent.leased.as_mut()).expect("a lease out").confirmed_until = at + CONFIRM_FOR_MS;
    }

    /// P1-2: a node's lease is never leased again, nor anything committed
    /// for it, while its node is away; back, it is sent the lease the hub
    /// has out (leased again meanwhile or not), and told whether it is due
    /// to be leased again now. The broker's `Retry-After` is honoured.
    #[tokio::test]
    async fn a_lease_is_leased_again_only_while_its_node_is_connected() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let first = granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        // Never said to be connected (or gone): near its lapse, not asked.
        let near = NOW + HOUR - 5 * 60_000;
        router.answer(vec![leased_answer("ag-2", "ya29.two", near + HOUR)]);
        assert!(grants.keep_up(None, &Routing::default(), &[], near).await.is_empty());
        grants.node_up(&node(), NOW);
        grants.node_down(&node());
        assert!(grants.keep_up(None, &Routing::default(), &[], near).await.is_empty(), "away: not leased again");
        assert_eq!(leases(&router).len(), 1);
        assert_eq!(grants.version_out(&node(), "antigravity"), Some(first.version), "nothing committed for it");

        // Back: sent what is out, the same grant it was sent, and due.
        let back = grants.node_up(&node(), near);
        let resent = back.grant.expect("its lease, sent again");
        assert_eq!((resent.version, resent.account.as_str()), (first.version, "pill-router:ag-1"));
        assert_eq!(token_file(&resent)["token"], "ya29.one");
        assert!(back.renew_due, "within ten minutes of its lapse");
        let frames = grants.keep_up(None, &Routing::default(), &[], near).await;
        assert!(frames.iter().any(|(n, f)| *n == node() && matches!(f, HubFrame::Grant(g) if !g.revoked && g.account == "pill-router:ag-2")), "{frames:?}");
        // Far from its lapse once leased again: sent again on a welcome, not due.
        let back = grants.node_up(&node(), near + 60_000);
        assert!(!back.renew_due);
        assert_eq!(back.grant.map(|g| token_file(&g)["token"].clone()), Some(json!("ya29.two")));

        // The broker says to wait: not asked again before then.
        router.answer(vec![(429, json!({ "__retry_after": 600, "error": { "type": "rate_limit_error" } }))]);
        let late = near + HOUR - 5 * 60_000;
        assert!(grants.keep_up(None, &Routing::default(), &[], late).await.is_empty());
        let asked = leases(&router).len();
        assert!(grants.keep_up(None, &Routing::default(), &[], late + 9 * 60_000).await.is_empty());
        assert_eq!(leases(&router).len(), asked, "its Retry-After honoured");
        // Lapsed while away: nothing sent again on its welcome, but due.
        grants.node_down(&node());
        let back = grants.node_up(&node(), late + 2 * HOUR);
        assert!(back.grant.is_none() && back.renew_due);
        // No lease out: nothing.
        let none = grants.node_up(&NodeId::parse("nod_01JD0000000000000000000009").unwrap(), NOW);
        assert!(none.grant.is_none() && !none.renew_due);
    }

    /// P2-2: a connection the hub cut itself (no runner `NodeDown`) stops
    /// renewals all the same, where the hub's own connections are asked.
    #[tokio::test]
    async fn a_connection_the_hub_cut_stops_renewals() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        // The runner said it is connected, and never that it went.
        grants.node_up(&node(), NOW);
        let live = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let seen = live.clone();
        grants.set_connected(move |_| seen.load(Ordering::SeqCst));
        let near = NOW + HOUR - 5 * 60_000;
        router.answer(vec![leased_answer("ag-2", "ya29.two", near + HOUR)]);
        assert!(grants.keep_up(None, &Routing::default(), &[], near).await.is_empty(), "its connection cut: not leased again");
        assert_eq!(leases(&router).len(), 1);
        // Connected again: leased again.
        live.store(true, Ordering::SeqCst);
        let frames = grants.keep_up(None, &Routing::default(), &[], near).await;
        assert!(frames.iter().any(|(n, f)| *n == node() && matches!(f, HubFrame::Grant(g) if !g.revoked && g.account == "pill-router:ag-2")), "{frames:?}");
    }

    /// A lease taken for an idle node is stamped as just used: the upkeep
    /// never takes it back before the turn it was leased for is on it.
    #[tokio::test]
    async fn a_fresh_lease_on_an_idle_node_is_not_taken_back_at_once() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        // Idle for longer than a lease is kept; the next turn's lease comes in.
        let later = NOW + KEEP_AFTER_TURN_MS + 60_000;
        let request = grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), later).expect("the old lease lapsed");
        grants.lease_taken(&node(), &request, Ok(crate::grant_broker::tests::lease("ag-2", "ya29.two", later + HOUR)), later).unwrap();
        assert_eq!(lock(&grants.out).get(&(node(), "antigravity".into())).unwrap().last_turn, later);
        // The upkeep runs before the turn stamps it: nothing is taken back.
        assert!(revokes(&grants.keep_up(None, &Routing::default(), &[], later).await).is_empty());
        // The same token again keeps its version, and is stamped too.
        let again = later + 1_000;
        let version = grants.version_out(&node(), "antigravity");
        grants.lease_taken(&node(), &request, Ok(crate::grant_broker::tests::lease("ag-2", "ya29.two", later + HOUR)), again).unwrap();
        assert_eq!(grants.version_out(&node(), "antigravity"), version);
        assert_eq!(lock(&grants.out).get(&(node(), "antigravity".into())).unwrap().last_turn, again);
    }

    pub(crate) fn feedback_told(router: &Router) -> Vec<Took> {
        router.took().into_iter().filter(|t| t.path.ends_with("/feedback")).collect()
    }

    /// Waits (a few seconds at most) until `router` has been told `n`
    /// reports.
    pub(crate) async fn told_at_least(router: &Router, n: usize) {
        let until = tokio::time::Instant::now() + Duration::from_secs(5);
        while feedback_told(router).len() < n {
            assert!(tokio::time::Instant::now() < until, "told {} reports, not {n}", feedback_told(router).len());
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    fn untagged<'a>(thread: &'a str, node: &'a NodeId, harness: &'a str, error: &'a str) -> TurnFailure<'a> {
        TurnFailure { thread, message: None, turn: Some("turn-1"), harness: Some(harness), node: Some(node), error, stopped: false, now: NOW, grant: None }
    }

    pub(crate) fn spoiled_out(grants: &Grants, node: &NodeId) -> Option<(String, String, bool)> {
        lock(&grants.out).get(&(node.clone(), "antigravity".to_owned())).and_then(|sent| sent.leased.as_ref()).map(|l| (l.lease.account_id.clone(), l.lease.access_token.clone(), l.spoiled))
    }

    /// The accounts `thread`'s turn was limited on, and its tries on others.
    pub(crate) fn failed_of(grants: &Grants, thread: &str) -> Option<(Vec<String>, u32)> {
        lock(&grants.failed).get(thread).map(|failed| (failed.limited.clone(), failed.rotations))
    }

    /// A failed turn its node began on its own (no message of the hub's, or
    /// an empty one) on Antigravity is reported against the lease its
    /// thread was last handed, while the node still holds it, once: the
    /// lease is let go, the account left out of the turn's next leases and,
    /// for a limit, every thread's for a while. Another harness's, a stopped
    /// one, one that is no limit and a stale message are never reported; a
    /// second untagged failure on the lease already let go is not reported
    /// again, while a thread's own tagged turn on it still is, once.
    #[tokio::test]
    async fn an_untagged_antigravity_turn_is_reported_against_its_threads_lease_once() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        let n = node();
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        granted_on_lease(&grants, &n, turn(OTHER, "o0"), NOW).await;
        // Another harness's turn on the node: never the lease's.
        for harness in ["claude-code", "codex", "opencode"] {
            assert!(grants.report_failed_turn_with(untagged(THREAD, &n, harness, "429 Too Many Requests")).is_none(), "{harness}");
        }
        // A message that is not the one the turn was handed, a stopped turn,
        // or no limit: nothing.
        assert!(grants.report_failed_turn(THREAD, Some("m0"), "429 Too Many Requests", false, NOW).is_none());
        assert!(grants.report_failed_turn_with(TurnFailure { stopped: true, ..untagged(THREAD, &n, "antigravity", "429 Too Many Requests") }).is_none());
        assert!(grants.report_failed_turn_with(untagged(THREAD, &n, "antigravity", "the model said something wrong")).is_none());
        assert!(feedback_told(&router).is_empty());
        assert_eq!(grants.lease_needed(&n, "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), NOW + 1_000), None, "nothing let go yet");

        // Antigravity's own, with no message (and with an empty one): the
        // lease it was handed, reported once and tried again on another
        // account.
        let reported = grants.report_failed_turn_with(TurnFailure { message: Some("  "), ..untagged(OTHER, &n, "agy", "429 Too Many Requests") }).expect("reported");
        assert!(reported.rotate && !reported.banned);
        reported.done.await.unwrap();
        let told = feedback_told(&router);
        assert_eq!(told.len(), 1);
        assert_eq!((told[0].body["account_id"].as_str(), told[0].body["access_token"].as_str(), told[0].body["outcome"].as_str()), (Some("ag-1"), Some("ya29.one"), Some("rate_limited")));
        assert_eq!(told[0].body["session"], format!("node:{n}"));
        let next = grants.lease_needed(&n, "antigravity", &Routing::default(), &[], &turn(OTHER, "o1"), NOW + 1_000).expect("leased anew");
        assert_eq!(next.exclude_accounts, vec!["ag-1".to_owned()]);
        // The cooldowns stay apart: the turn's own limited account, none
        // banned, and every thread's short window.
        let failed = lock(&grants.failed).get(OTHER).cloned().unwrap();
        assert_eq!((failed.turn.as_deref(), failed.limited.clone(), failed.banned.len()), (Some("turn-1"), vec!["ag-1".to_owned()], 0));
        assert!(lock(&grants.recent_failed).contains_key(&(LeaseSource::Env, "ag-1".to_owned())));

        // Once: the lease already let go is not blamed again untagged.
        assert!(grants.report_failed_turn_with(untagged(OTHER, &n, "antigravity", "429 Too Many Requests")).is_none());
        assert!(grants.report_failed_turn_with(untagged(THREAD, &n, "antigravity", "429 Too Many Requests")).is_none());
        assert_eq!(feedback_told(&router).len(), 1);
        // THREAD's own turn, handed m1 on that lease, is its own failure:
        // reported against what it was handed, once.
        grants.report_failed_turn(THREAD, Some("m1"), "429 Too Many Requests", false, NOW).expect("its own turn").done.await.unwrap();
        assert!(grants.report_failed_turn(THREAD, Some("m1"), "429 Too Many Requests", false, NOW).is_none(), "m1 once");
        assert_eq!(feedback_told(&router).len(), 2);

        // A turn handed a lease with no message: blamed on that lease.
        router.answer(vec![leased_answer("ag-2", "ya29.two", NOW + HOUR), (200, json!({ "ok": true }))]);
        let quiet = "thr_01JD0000000000000000000003";
        granted_on_lease(&grants, &n, TurnOf { message: None, ..turn(quiet, "x") }, NOW + 2_000).await;
        let before = feedback_told(&router).len();
        let reported = grants.report_failed_turn(quiet, None, "HTTP 401 Unauthorized", false, NOW + 2_000).expect("reported");
        reported.done.await.unwrap();
        let told = feedback_told(&router);
        assert_eq!(told.len(), before + 1);
        assert_eq!((told[before].body["account_id"].as_str(), told[before].body["outcome"].as_str()), (Some("ag-2"), Some("unauthorized")));
        assert!(!lock(&grants.recent_failed).contains_key(&(LeaseSource::Env, "ag-2".to_owned())), "a refused token is not left out for others");
        assert!(grants.report_failed_turn(quiet, None, "HTTP 401 Unauthorized", false, NOW + 2_000).is_none(), "once");
    }

    /// Review 1 P1: a thread's process keeps the token it started with. Its
    /// node moved to another account since (another thread failed and was
    /// leased anew), or the hub forgot what it was handed (a restart): an
    /// untagged failure of it is reported against nothing, and the node's
    /// lease now, a healthy account's, is never let go for it.
    #[tokio::test]
    async fn an_untagged_turn_never_blames_a_lease_its_node_moved_to() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        let n = node();
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        granted_on_lease(&grants, &n, turn(OTHER, "o1"), NOW).await;
        // OTHER fails on ag-1 and is leased ag-2.
        grants.report_failed_turn(OTHER, Some("o1"), "429 RESOURCE_EXHAUSTED: resets in 3 hours", false, NOW).expect("reported").done.await.unwrap();
        router.answer(vec![leased_answer("ag-2", "ya29.two", NOW + HOUR), (200, json!({ "ok": true }))]);
        granted_on_lease(&grants, &n, TurnOf { message: Some("o2"), ..turn(OTHER, "o1") }, NOW + 1_000).await;
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-2".to_owned(), "ya29.two".to_owned(), false)));
        // THREAD's process, still on ag-1's token, wakes and fails: nothing.
        for error in ["429 RESOURCE_EXHAUSTED: resets in 3 hours", "403 PERMISSION_DENIED: TOS_VIOLATION", "HTTP 401 Unauthorized"] {
            assert!(grants.report_failed_turn_with(untagged(THREAD, &n, "antigravity", error)).is_none(), "{error}");
            let no_node = TurnFailure { node: None, harness: None, ..untagged(THREAD, &n, "antigravity", error) };
            assert!(grants.report_failed_turn_with(no_node).is_none(), "{error}, no node");
        }
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-2".to_owned(), "ya29.two".to_owned(), false)), "the healthy lease stays");
        assert_eq!(feedback_told(&router).len(), 1, "only OTHER's");
        assert!(lock(&grants.failed).get(THREAD).is_none());

        // After a restart nothing is known of what THREAD was handed: its
        // untagged failure blames nothing, whatever the node holds.
        lock(&grants.leases).clear();
        assert!(grants.report_failed_turn_with(untagged(OTHER, &n, "antigravity", "429 Too Many Requests")).is_none());
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-2".to_owned(), "ya29.two".to_owned(), false)));
        assert_eq!(feedback_told(&router).len(), 1);
    }

    /// The node's lease renewed for the same account (a new token): the
    /// thread's process still runs on the old one, and an untagged failure
    /// of it (a limit, a ban or a refused token alike) never blames the new
    /// token, nor lets it go (P0 grant-feedback misattribution).
    #[tokio::test]
    async fn an_untagged_failure_blames_only_the_token_it_ran_on() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.t1", NOW + HOUR), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        let n = node();
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        let request = LeaseRequest { model: Some("gemini-4-neon-high".into()), session: node_session(n.as_str()), exclude_accounts: Vec::new(), source: LeaseSource::Env, shared_exclusions: Vec::new(), confirm_only: false };
        grants.lease_taken(&n, &request, Ok(crate::grant_broker::tests::lease("ag-1", "ya29.t2", NOW + 2 * HOUR)), NOW + 1_000).unwrap();
        for error in ["HTTP 401 Unauthorized", "429 Too Many Requests", "403 PERMISSION_DENIED: TOS_VIOLATION"] {
            assert!(grants.report_failed_turn_with(untagged(THREAD, &n, "antigravity", error)).is_none(), "{error}");
            assert_eq!(spoiled_out(&grants, &n), Some(("ag-1".to_owned(), "ya29.t2".to_owned(), false)), "{error}");
        }
        assert!(feedback_told(&router).is_empty());
    }

    /// With no node known, an untagged failure is blamed on the lease its
    /// thread was last handed, only for the same turn and while its node
    /// still holds that lease unspoiled.
    #[tokio::test]
    async fn an_untagged_turn_with_no_node_known_is_blamed_on_its_threads_lease() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        let no_node = TurnFailure { thread: THREAD, message: None, turn: Some("turn-9"), harness: None, node: None, error: "429 Too Many Requests", stopped: false, now: NOW, grant: None };
        assert!(grants.report_failed_turn_with(no_node).is_none(), "another turn");
        let reported = grants.report_failed_turn_with(TurnFailure { turn: Some("turn-1"), ..no_node }).expect("reported");
        reported.done.await.unwrap();
        assert_eq!(feedback_told(&router).len(), 1);
        assert!(grants.report_failed_turn(THREAD, None, "429 Too Many Requests", false, NOW).is_none(), "once");
        assert!(grants.report_failed_turn(THREAD, Some("m1"), "429 Too Many Requests", false, NOW).is_none(), "its lease was consumed");
    }

    /// A report the broker did not take (503) is sent again in the
    /// background until it takes it, and its account is left out of every
    /// thread's leases for as long as that may take. Once taken, it is never
    /// sent again.
    #[tokio::test]
    async fn a_report_the_broker_did_not_take_is_sent_again_until_it_is() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (503, json!({})), (503, json!({})), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        grants.with_feedback_backoff(vec![Duration::from_millis(20), Duration::from_millis(20), Duration::from_millis(20)]);
        granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        let reported = grants.report_failed_turn(THREAD, Some("m1"), "429 Too Many Requests", false, NOW).expect("reported");
        assert!(reported.rotate);
        reported.done.await.unwrap();
        // The first try was turned away: the account is left out past the
        // report's usual window, until the tries again could be in.
        let usual = NOW + crate::grant_broker::FEEDBACK_WITHIN.as_millis() as Millis + RECENT_FAILURE_MS;
        let until = *lock(&grants.recent_failed).get(&(LeaseSource::Env, "ag-1".to_owned())).unwrap();
        assert!(until > usual, "{until} <= {usual}");
        told_at_least(&router, 3).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        let told = feedback_told(&router);
        assert_eq!(told.len(), 3, "sent again until taken, then never");
        assert!(told.iter().all(|t| t.body["account_id"] == "ag-1" && t.body["access_token"] == "ya29.one"));
        assert!(lock(&grants.feedback.pending).is_empty());
    }

    /// A report the broker refused (400, 401, 403, 404, 422) is never sent
    /// again, and its account is left out only for the usual window.
    #[tokio::test]
    async fn a_report_the_broker_refused_is_never_sent_again() {
        for status in [400, 401, 403, 404, 422] {
            let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (status, json!({ "error": "no" }))]).await;
            let grants = router.grants(None, None);
            grants.with_feedback_backoff(vec![Duration::from_millis(10); 3]);
            granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
            grants.report_failed_turn(THREAD, Some("m1"), "429 Too Many Requests", false, NOW).expect("reported").done.await.unwrap();
            tokio::time::sleep(Duration::from_millis(150)).await;
            assert_eq!(feedback_told(&router).len(), 1, "{status}");
            assert!(lock(&grants.feedback.pending).is_empty(), "{status}");
            let usual = NOW + crate::grant_broker::FEEDBACK_WITHIN.as_millis() as Millis + RECENT_FAILURE_MS;
            assert_eq!(lock(&grants.recent_failed).get(&(LeaseSource::Env, "ag-1".to_owned())), Some(&usual), "{status}");
        }
    }

    /// A report waiting to be sent again is let go once the broker took a
    /// later report of the same account: the later one says it all.
    #[tokio::test]
    async fn a_later_report_taken_supersedes_one_waiting_to_be_sent_again() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (503, json!({})), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        // A first wait long enough that B's report is always in before it.
        grants.with_feedback_backoff(vec![Duration::from_millis(1_500), Duration::from_millis(300), Duration::from_millis(300)]);
        granted_on_lease(&grants, &node(), turn(THREAD, "a1"), NOW).await;
        granted_on_lease(&grants, &node(), turn(OTHER, "b1"), NOW).await;
        // A's report is turned away and waits to be sent again; B's, made
        // after it, is taken.
        grants.report_failed_turn(THREAD, Some("a1"), "429 Too Many Requests", false, NOW).expect("a").done.await.unwrap();
        assert_eq!(lock(&grants.feedback.pending).len(), 1);
        grants.report_failed_turn(OTHER, Some("b1"), "429 Too Many Requests", false, NOW).expect("b").done.await.unwrap();
        assert_eq!(feedback_told(&router).len(), 2);
        // A's wait ends and it is let go, never sent.
        let until = tokio::time::Instant::now() + Duration::from_secs(10);
        while !lock(&grants.feedback.pending).is_empty() {
            assert!(tokio::time::Instant::now() < until, "A's report still waits");
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(feedback_told(&router).len(), 2, "A's report was sent again after B's was taken");
    }

    /// Antigravity's verification banner as agy streams it, its link's
    /// one-time sign-in token and all.
    const VERIFY_RAW: &str = "Verify your account to continue.\n\nVerify your account: https://accounts.google.com/v3/signin/continue?plt=AKeyQtoken&continue=https://developers.google.com/gemini-code-assist/auth/auth_success_gemini&sarp=1&scc=1&flowName=GlifWebSignIn&authuser";

    /// A turn Google asked to verify its account on is reported as
    /// `validation_required` (never with the link's token), its lease let
    /// go, the account set aside like a ban for every thread a moment and
    /// for the turn for good (no limit kept to wait out), and the turn is
    /// tried again at once on another account.
    #[tokio::test]
    async fn a_turn_google_wants_verified_is_reported_and_rotated_off_without_its_token() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (200, json!({ "ok": true, "locked": true }))]).await;
        let grants = router.grants(None, None);
        granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        let reported = grants.report_failed_turn(THREAD, Some("m1"), VERIFY_RAW, false, NOW).expect("reported");
        assert!(reported.rotate && reported.banned);
        reported.done.await.unwrap();
        let told = feedback_told(&router);
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].body["outcome"], "validation_required");
        assert_eq!(told[0].body["retry_after_secs"], Value::Null);
        assert_eq!(told[0].body["account_id"], "ag-1");
        assert_eq!(told[0].body["access_token"], "ya29.one");
        assert_eq!(told[0].body["reason"], "Verify your account to continue.\n\nVerify your account: https://accounts.google.com/v3/signin/continue");
        let said = told[0].body.to_string();
        for token in ["plt=", "AKeyQtoken", "authuser", "flowName"] {
            assert!(!said.contains(token), "{token} in {said}");
        }
        // The node's lease of it is spoiled; the turn keeps no limit to wait
        // out, and has the account among those Google turned away.
        assert_eq!(spoiled_out(&grants, &node()), Some(("ag-1".to_owned(), "ya29.one".to_owned(), true)));
        assert_eq!(grants.turn_limit(THREAD), None);
        {
            let failed = lock(&grants.failed);
            let entry = failed.get(THREAD).expect("its turn's failures");
            assert_eq!((entry.banned.clone(), entry.limited.clone(), entry.limit.clone()), (vec!["ag-1".to_owned()], vec![], None));
        }
        assert!(lock(&grants.recent_failed).keys().any(|(_, account)| account == "ag-1"));
        // A sibling thread leasing meanwhile leaves it out too.
        let sibling = grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(OTHER, "b1"), NOW + 1_000).expect("leased anew");
        assert_eq!(sibling.exclude_accounts, vec!["ag-1".to_owned()]);
        // Tried again (another message, the same turn): on another account.
        let again = TurnOf { message: Some("again-1"), ..turn(THREAD, "m1") };
        let request = grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &again, NOW + 1_000).expect("leased anew");
        assert_eq!(request.exclude_accounts, vec!["ag-1".to_owned()]);
        router.answer(vec![leased_answer("ag-2", "ya29.two", NOW + HOUR)]);
        let rotated = granted_on_lease(&grants, &node(), again, NOW + 1_000).await;
        assert_eq!(rotated.account, "pill-router:ag-2");
        assert_eq!(leases(&router).last().unwrap().body["exclude_accounts"], json!(["ag-1"]));
        // The router handing it back for the turn: refused, never handed on.
        let handed_back = grants.lease_taken(&node(), &request, Ok(crate::grant_broker::tests::lease("ag-1", "ya29.one", NOW + HOUR)), NOW + 2_000);
        assert!(matches!(handed_back, Err(LeaseError::Permanent { .. })), "{handed_back:?}");
        // Once the moment every thread leaves it out has passed, a new turn
        // leaves it out no more (the router keeps it set aside till verified).
        // (The node holds ag-2 still good, so none is leased: asked of the
        // exclusions themselves.)
        let fresh_turn = TurnOf { turn: Some("turn-2"), ..turn(THREAD, "n1") };
        assert_eq!(grants.excluded(&fresh_turn, request.source, NOW + 2_000).0, vec!["ag-1".to_owned()]);
        let past = NOW + crate::grant_broker::FEEDBACK_WITHIN.as_millis() as Millis + RECENT_FAILURE_MS;
        assert!(grants.excluded(&fresh_turn, request.source, past).0.is_empty());
    }

    /// Whatever error a turn fails on, its report never carries a link's
    /// query to the router.
    #[tokio::test]
    async fn a_reported_error_never_carries_a_links_query() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        let error = "429 Too Many Requests: see https://ai.google.dev/limits?plt=AKeyQtoken#frag for ya29.one";
        grants.report_failed_turn(THREAD, Some("m1"), error, false, NOW).expect("reported").done.await.unwrap();
        let told = feedback_told(&router);
        assert_eq!(told[0].body["outcome"], "rate_limited");
        assert_eq!(told[0].body["reason"], "429 Too Many Requests: see https://ai.google.dev/limits for <token>");
        // Nothing said of the quota: nothing of it sent.
        for key in ["quotaResetDelay", "quotaResetTimeStamp", "message", "usage"] {
            assert!(told[0].body.get(key).is_none(), "{key}: {}", told[0].body);
        }
    }

    /// A limit's error that says when its quota resets (Google's
    /// `ErrorInfo`: `quotaResetDelay`, `quotaResetTimeStamp`) and its own
    /// `message` has them told beside the report, top-level, never with the
    /// token, to a router that takes usage reports (`grant_feedback_usage`
    /// 1 or later); to one that does not, the report is as it always was.
    /// A ban tells none of them.
    #[tokio::test]
    async fn a_limits_quota_reset_and_message_are_told_beside_its_report() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        grants.broker().unwrap().set_feedback_usage_version(1);
        granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        let error = r#"429 RESOURCE_EXHAUSTED: {"error":{"code":429,"message":"You have exhausted your capacity on this model (token ya29.one).","status":"RESOURCE_EXHAUSTED","details":[{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":"QUOTA_EXHAUSTED","metadata":{"quotaResetDelay":"3h2m1s","quotaResetTimeStamp":"2027-01-15T12:00:00Z"}}]}}"#;
        let reported = grants.report_failed_turn(THREAD, Some("m1"), error, false, NOW).expect("reported");
        reported.done.await.unwrap();
        let told = feedback_told(&router);
        assert!(matches!(told[0].body["outcome"].as_str(), Some("quota_exhausted" | "rate_limited")), "{}", told[0].body);
        assert_eq!(told[0].body["access_token"], "ya29.one");
        assert_eq!(told[0].body["quotaResetDelay"], "3h2m1s");
        assert_eq!(told[0].body["quotaResetTimeStamp"], "2027-01-15T12:00:00Z");
        assert_eq!(told[0].body["message"], "You have exhausted your capacity on this model (token <token>).");
        assert!(told[0].body.get("usage").is_none());

        // A router that takes no usage reports: none of them.
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        grants.report_failed_turn(THREAD, Some("m1"), error, false, NOW).expect("reported").done.await.unwrap();
        let told = feedback_told(&router);
        assert!(matches!(told[0].body["outcome"].as_str(), Some("quota_exhausted" | "rate_limited")), "{}", told[0].body);
        let mut keys: Vec<&str> = told[0].body.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        let legacy = if told[0].body.get("retry_after_secs").is_some() { vec!["access_token", "account_id", "model", "outcome", "reason", "retry_after_secs", "session"] } else { vec!["access_token", "account_id", "model", "outcome", "reason", "session"] };
        assert_eq!(keys, legacy, "{}", told[0].body);

        // A ban: none of them.
        let router = Router::start(vec![leased_answer("ag-2", "ya29.two", NOW + HOUR), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        grants.broker().unwrap().set_feedback_usage_version(1);
        granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        let error = r#"403 PERMISSION_DENIED: {"error":{"message":"TOS_VIOLATION","details":[{"metadata":{"quotaResetDelay":"60s"}}]}}"#;
        grants.report_failed_turn(THREAD, Some("m1"), error, false, NOW).expect("reported").done.await.unwrap();
        let told = feedback_told(&router);
        assert_eq!(told[0].body["outcome"], "rate_limited");
        for key in ["quotaResetDelay", "quotaResetTimeStamp", "message"] {
            assert!(told[0].body.get(key).is_none(), "{key}: {}", told[0].body);
        }
    }

    /// The workspace's pill-router, taken up as a look says it takes usage
    /// reports (version 1), is told a limit's message beside the report
    /// (Antigravity's checkpoint error as it comes); once a look says 0,
    /// the report is as it always was.
    #[tokio::test]
    async fn a_pill_router_taking_usage_is_told_a_limits_message_until_it_no_longer_does() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (200, json!({ "ok": true })), leased_answer("ag-2", "ya29.two", NOW + HOUR), (200, json!({ "ok": true }))]).await;
        let grants = Grants::default();
        let mut pr = pill_router_at(&router.url, true, false);
        pr.status = Some(pill_proto::PillRouterStatus { ok: true, antigravity_broker: true, capabilities_endpoint: true, grant_feedback_usage: 1, ..Default::default() });
        grants.reconfigure_pill_router(Some(&pr), None);
        let checkpoint = "CORTEX_STEP_TYPE_CHECKPOINT: Error 429, Message: Individual quota reached for gemini-4-neon-high. Resets in 2h29m5s., Status: RESOURCE_EXHAUSTED, reason: QUOTA_EXHAUSTED";
        let (auth, _) = grants.for_turn(None, &node(), "antigravity", &on_pill_router(), &[], turn(THREAD, "m1"), NOW).await;
        assert!(matches!(auth, Ok(TurnAuth::Account { grant: Some(_) })), "{auth:?}");
        grants.report_failed_turn(THREAD, Some("m1"), checkpoint, false, NOW).expect("reported").done.await.unwrap();
        let told = feedback_told(&router);
        assert_eq!(told.len(), 1);
        assert_eq!((told[0].body["account_id"].as_str(), told[0].body["message"].as_str()), (Some("ag-1"), Some("Individual quota reached for gemini-4-neon-high. Resets in 2h29m5s.")), "{}", told[0].body);
        assert!(told[0].body.get("quotaResetDelay").is_none() && told[0].body.get("quotaResetTimeStamp").is_none(), "never made up from prose: {}", told[0].body);
        // A later look says it takes none: the next report is as it was.
        pr.status.as_mut().unwrap().grant_feedback_usage = 0;
        grants.feedback_usage_said(Some(&pr));
        let (auth, _) = grants.for_turn(None, &node(), "antigravity", &on_pill_router(), &[], turn(THREAD, "m2"), NOW + 1_000).await;
        assert!(matches!(auth, Ok(TurnAuth::Account { grant: Some(_) })), "{auth:?}");
        grants.report_failed_turn(THREAD, Some("m2"), checkpoint, false, NOW + 1_000).expect("reported").done.await.unwrap();
        let told = feedback_told(&router);
        assert_eq!(told.len(), 2);
        assert_eq!(told[1].body["account_id"], "ag-2");
        assert!(told[1].body.get("message").is_none(), "{}", told[1].body);
    }

    /// Only a report that says as much or more supersedes one waiting: a
    /// ban is never let go for a rate limit, a quota for a rate limit, nor a
    /// limit for a refused token.
    #[test]
    fn a_report_is_superseded_only_by_one_as_strong() {
        use FeedbackKind::{Banned, QuotaExhausted, RateLimited, Unauthorized, ValidationRequired};
        let broker = Arc::new(Broker::new(crate::grant_broker::BrokerSettings { url: "http://127.0.0.1:1".into(), key: None }, None));
        let report = |kind: FeedbackKind, seq: u64| FeedbackReport {
            broker: broker.clone(),
            account_id: "ag-1".into(),
            access_token: "ya29.x".into(),
            model: None,
            session: "node:n".into(),
            outcome: "rate_limited",
            retry_after_secs: None,
            reason: "429".into(),
            source: LeaseSource::Env,
            kind,
            seq,
            quota: QuotaInfo::default(),
        };
        let superseded = |pending: FeedbackKind, acked: FeedbackKind| {
            let queue = FeedbackQueue::default();
            queue.ack(&report(acked, 10));
            queue.superseded(&report(pending, 5))
        };
        for (pending, acked, expected) in [
            (Banned, RateLimited, false),
            (Banned, QuotaExhausted, false),
            (Banned, Unauthorized, false),
            (Banned, Banned, true),
            (QuotaExhausted, RateLimited, false),
            (QuotaExhausted, Unauthorized, false),
            (QuotaExhausted, QuotaExhausted, true),
            (QuotaExhausted, Banned, true),
            (RateLimited, Unauthorized, false),
            (RateLimited, RateLimited, true),
            (RateLimited, QuotaExhausted, true),
            (RateLimited, Banned, true),
            (Unauthorized, RateLimited, false),
            (Unauthorized, Banned, false),
            (Unauthorized, Unauthorized, true),
            (Unauthorized, ValidationRequired, false),
            (RateLimited, ValidationRequired, true),
            (QuotaExhausted, ValidationRequired, false),
            (Banned, ValidationRequired, false),
            (ValidationRequired, ValidationRequired, true),
            (ValidationRequired, Banned, false),
            (ValidationRequired, QuotaExhausted, false),
            (ValidationRequired, RateLimited, false),
            (ValidationRequired, Unauthorized, false),
        ] {
            assert_eq!(superseded(pending, acked), expected, "{pending:?} pending, {acked:?} taken");
        }
        // An earlier report taken never supersedes a later one.
        let queue = FeedbackQueue::default();
        queue.ack(&report(Banned, 3));
        assert!(!queue.superseded(&report(RateLimited, 5)));
        // Read from the outcome.
        let outcome = |error: &str| FeedbackKind::of(&crate::grant_broker::outcome_of(error).unwrap());
        assert_eq!(outcome("403 TOS_VIOLATION"), Banned);
        assert_eq!(outcome("HTTP 401 Unauthorized"), Unauthorized);
        assert_eq!(outcome("You have hit your usage limit"), QuotaExhausted);
        assert_eq!(outcome("429 Too Many Requests"), RateLimited);
        assert_eq!(outcome(VERIFY_RAW), ValidationRequired);
        assert_eq!(outcome(crate::grant_broker::tests::TOS_NOTICE_LIVE), Banned);
        assert_eq!(outcome("Verify your account to continue.\n\nVerify your account: https://accounts.google.com/v3/signin/continue"), ValidationRequired);
    }

    /// A turn that ended on Google's Terms of Service ban notice (agy
    /// streams it as the reply; the harness's banner gate makes it the
    /// turn's error) is reported as a ban for a day, the node's lease of the
    /// account let go, every thread on the node moved off it, and the turn
    /// tried again at once on another account, the banned one left out.
    #[tokio::test]
    async fn a_turn_on_an_account_google_banned_is_reported_and_rotated_off() {
        let tos = crate::grant_broker::tests::TOS_NOTICE_LIVE;
        let router = Router::start(vec![leased_answer("ag-ar078", "ya29.banned", NOW + HOUR), (200, json!({ "ok": true, "locked": true }))]).await;
        let grants = router.grants(None, None);
        granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        // A sibling thread on the same node is handed the node's lease as it is.
        assert!(grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(OTHER, "b0"), NOW).is_none());
        let reported = grants.report_failed_turn(THREAD, Some("m1"), tos, false, NOW).expect("reported");
        assert!(reported.rotate && reported.banned);
        reported.done.await.unwrap();
        let told = feedback_told(&router);
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].body["outcome"], "rate_limited");
        assert_eq!(told[0].body["retry_after_secs"], json!(crate::grant_broker::BANNED_FOR_SECS));
        assert_eq!(told[0].body["account_id"], "ag-ar078");
        assert_eq!(told[0].body["access_token"], "ya29.banned");
        assert_eq!(told[0].body["reason"], tos);
        assert_eq!(spoiled_out(&grants, &node()), Some(("ag-ar078".to_owned(), "ya29.banned".to_owned(), true)));
        assert_eq!(grants.turn_limit(THREAD), None, "a ban keeps no limit to wait out");
        {
            let failed = lock(&grants.failed);
            let entry = failed.get(THREAD).expect("its turn's failures");
            assert_eq!((entry.banned.clone(), entry.limited.clone()), (vec!["ag-ar078".to_owned()], vec![]));
        }
        // The sibling's next turn no longer takes the node's lease as it is:
        // it leases anew, leaving the banned account out.
        let sibling = grants.lease_needed(&node(), "antigravity", &Routing::default(), &[], &turn(OTHER, "b1"), NOW + 1_000).expect("leased anew");
        assert_eq!(sibling.exclude_accounts, vec!["ag-ar078".to_owned()]);
        // Tried again at once, on another account.
        let again = TurnOf { message: Some("again-1"), ..turn(THREAD, "m1") };
        router.answer(vec![leased_answer("ag-2", "ya29.two", NOW + HOUR)]);
        let rotated = granted_on_lease(&grants, &node(), again, NOW + 1_000).await;
        assert_eq!(rotated.account, "pill-router:ag-2");
        assert_eq!(leases(&router).last().unwrap().body["exclude_accounts"], json!(["ag-ar078"]));
        // The same notice again is reported once only.
        assert!(grants.report_failed_turn(THREAD, Some("m1"), tos, false, NOW + 2_000).is_none());
    }

    /// M7: a bare system job (a title, a summary) on a leased Antigravity
    /// account that answered with Google's ban notice, or failed on it, is
    /// reported as a ban for a day against the very lease it was handed,
    /// the node's lease let go and the account left out of every thread's
    /// next leases, once per job; nothing counts towards a thread's tries.
    /// Anything but the ban, and a grant of no broker's lease, is reported
    /// to nobody.
    #[tokio::test]
    async fn a_system_job_on_an_account_google_banned_is_reported_and_its_lease_let_go() {
        let tos = crate::grant_broker::tests::TOS_NOTICE_LIVE;
        let router = Router::start(vec![leased_answer("ag-ar078", "ya29.banned", NOW + HOUR), (200, json!({ "ok": true, "locked": true }))]).await;
        let grants = router.grants(None, None);
        let n = node();
        // A system job leases as a turn of no thread does.
        let job = TurnOf { model: Some("gemini-4-neon-high"), ..TurnOf::default() };
        let grant = granted_on_lease(&grants, &n, job, NOW).await;
        // Not the ban: nobody is told, the lease is left as it is.
        assert!(grants.report_banned_job("ask:naming:1", &n, &grant, "429 Too Many Requests", NOW).is_none());
        assert!(grants.report_banned_job("ask:naming:1", &n, &grant, "Submit Appeal: https://antigravity.google.com/appeal", NOW).is_none());
        // A grant of no broker's lease names nothing to blame.
        let own = HarnessGrant { account: "Work".into(), ..grant.clone() };
        assert!(grants.report_banned_job("ask:naming:1", &n, &own, tos, NOW).is_none());
        // Nor does a lease the hub no longer knows.
        let unknown = HarnessGrant { account: "pill-router:ag-gone".into(), ..grant.clone() };
        assert!(grants.report_banned_job("ask:naming:1", &n, &unknown, tos, NOW).is_none());
        assert!(feedback_told(&router).is_empty(), "nobody is told");
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-ar078".to_owned(), "ya29.banned".to_owned(), false)));
        // The notice as its answer, its whitespace askew: the ban.
        let askew = tos.replace("disabled in this account", "disabled  in   this account").replace("Submit Appeal: ", "Submit   Appeal:  ");
        assert!(!crate::grant_broker::tos_banned(&askew.to_ascii_lowercase()), "read whole only");
        let reported = grants.report_banned_job("ask:naming:1", &n, &grant, &askew, NOW).expect("reported");
        assert!(reported.banned && !reported.rotate, "a job has no turn to try again");
        reported.done.await.unwrap();
        let told = feedback_told(&router);
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].body["outcome"], "rate_limited");
        assert_eq!(told[0].body["retry_after_secs"], json!(crate::grant_broker::BANNED_FOR_SECS));
        assert_eq!((told[0].body["account_id"].as_str(), told[0].body["access_token"].as_str()), (Some("ag-ar078"), Some("ya29.banned")));
        assert_eq!(told[0].body["reason"], tos);
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-ar078".to_owned(), "ya29.banned".to_owned(), true)));
        assert!(lock(&grants.failed).is_empty(), "no thread's tries counted");
        assert!(!grants.node_reports_grants(&n), "the grant was the hub's word, not the node's");
        // Every thread's next lease leaves the banned account out.
        let next = grants.lease_needed(&n, "antigravity", &Routing::default(), &[], &turn(THREAD, "m1"), NOW + 1_000).expect("leased anew");
        assert_eq!(next.shared_exclusions, vec!["ag-ar078".to_owned()]);
        // The same job's harness error holding the words is told no more.
        let error = format!("Antigravity ended the turn on a provider error: {tos}");
        assert!(grants.report_banned_job("ask:naming:1", &n, &grant, &error, NOW + 2_000).is_none());
        assert_eq!(feedback_told(&router).len(), 1);
    }

    /// M7: a system job's ban is never blamed on the lease it was handed
    /// once its node was moved to another: the job may have waited there and
    /// run on the newer one. Nobody is told, neither account is let go or
    /// left out, and the job is not noted as reported. A node moved back to
    /// the same account and token holds it at a newer version: still not the
    /// job's.
    #[tokio::test]
    async fn a_system_jobs_ban_is_not_blamed_on_a_lease_its_node_moved_off() {
        let tos = crate::grant_broker::tests::TOS_NOTICE_LIVE;
        let a = leased_answer("ag-a", "ya29.a", NOW + HOUR);
        let b = leased_answer("ag-b", "ya29.b", NOW + HOUR);
        let router = Router::start(vec![a.clone(), b, a, (200, json!({ "ok": true, "locked": true }))]).await;
        let grants = router.grants(None, None);
        let n = node();
        let job = || TurnOf { model: Some("gemini-4-neon-high"), ..TurnOf::default() };
        let on_a = granted_on_lease(&grants, &n, job(), NOW).await;
        // While the job waits on the node, a thread's turn on another model
        // moves the node to B.
        let on_b = granted_on_lease(&grants, &n, TurnOf { model: Some("gemini-4-neon-low"), ..turn(THREAD, "m1") }, NOW + 1_000).await;
        assert_eq!((on_a.account.as_str(), on_b.account.as_str()), ("pill-router:ag-a", "pill-router:ag-b"));
        assert!(on_b.version > on_a.version);
        assert!(grants.report_banned_job("ask:naming:1", &n, &on_a, tos, NOW + 2_000).is_none());
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-b".to_owned(), "ya29.b".to_owned(), false)), "B is not let go");
        assert!(lock(&grants.bound_reported).is_empty(), "not noted as reported");
        // Nor is A left out of the next lease.
        let next = grants.lease_needed(&n, "antigravity", &Routing::default(), &[], &job(), NOW + 2_000).expect("another model's lease");
        assert!(next.exclude_accounts.is_empty() && next.shared_exclusions.is_empty(), "{next:?}");
        // Back on A, its very token, at a newer version: not the job's.
        let back = granted_on_lease(&grants, &n, job(), NOW + 3_000).await;
        assert_eq!(back.account, on_a.account);
        assert!(back.version > on_b.version);
        assert!(grants.report_banned_job("ask:naming:1", &n, &on_a, tos, NOW + 4_000).is_none());
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-a".to_owned(), "ya29.a".to_owned(), false)));
        assert!(feedback_told(&router).is_empty(), "nobody is told");
        // On the lease the node holds now, the ban is reported.
        let reported = grants.report_banned_job("ask:naming:1", &n, &back, tos, NOW + 4_000).expect("reported");
        reported.done.await.unwrap();
        let told = feedback_told(&router);
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].body["account_id"], "ag-a");
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-a".to_owned(), "ya29.a".to_owned(), true)));
    }

    /// At most [`MOST_FEEDBACK_RETRIES`] reports wait to be sent again: the
    /// oldest is let go, never sent. One of a broker the hub no longer has
    /// is never sent again.
    #[tokio::test]
    async fn reports_waiting_to_be_sent_again_are_bounded_and_dropped_when_their_broker_changes() {
        let router = Router::start(vec![(503, json!({}))]).await;
        let broker = Arc::new(Broker::new(crate::grant_broker::BrokerSettings { url: router.url.clone(), key: None }, None));
        let report = |seq: u64, source: LeaseSource| FeedbackReport {
            broker: broker.clone(),
            account_id: format!("ag-{seq}"),
            access_token: "ya29.x".into(),
            model: None,
            session: "node:n".into(),
            outcome: "rate_limited",
            retry_after_secs: None,
            reason: "429".into(),
            source,
            kind: FeedbackKind::RateLimited,
            seq,
            quota: QuotaInfo::default(),
        };
        let queue = Arc::new(FeedbackQueue::default());
        *lock(&queue.backoff) = Some(vec![Duration::from_secs(60)]);
        let slot = Arc::new(Mutex::new(BrokerSlot::default()));
        for seq in 1..=(MOST_FEEDBACK_RETRIES as u64 + 6) {
            FeedbackQueue::send_again(queue.clone(), slot.clone(), report(seq, LeaseSource::Env), None);
        }
        let pending: Vec<u64> = lock(&queue.pending).iter().map(|(seq, _)| *seq).collect();
        assert_eq!(pending.len(), MOST_FEEDBACK_RETRIES);
        assert_eq!(pending.first(), Some(&7), "the oldest let go");
        // A pill-router since changed (no longer at this generation): let go
        // at its next try, never sent.
        let changed = Arc::new(FeedbackQueue::default());
        *lock(&changed.backoff) = Some(vec![Duration::from_millis(10); 3]);
        FeedbackQueue::send_again(changed.clone(), slot, report(1, LeaseSource::PillRouter { generation: 4 }), None);
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert!(lock(&changed.pending).is_empty());
        assert!(router.took().is_empty(), "sent to a broker the hub no longer has");
        // Each report and lease handed is later than the last.
        let grants = Grants::default();
        let (a, b) = (grants.next_dispatch_seq(), grants.next_dispatch_seq());
        assert!(b > a);
    }

    /// Antigravity's account as the hub keeps it with a broker: the sign-in
    /// row leased from it, on or switched off.
    fn leased_row(state: &str) -> Account {
        serde_json::from_value(json!({
            "name": "pill-router-antigravity", "kind": "sign_in", "provider": "google-antigravity", "format": "gemini",
            "address": "https://daily-cloudcode-pa.googleapis.com", "credential": "", "state": state, "leased": true, "rev": 1, "created_rev": 1,
        }))
        .unwrap()
    }

    /// M2: the leased account switched off. No lease is asked for, a turn is
    /// refused with why (never the broker, never a sign-in of the node's)
    /// and what the node holds is taken back, and the upkeep takes back a
    /// node's lease at once. Switched on again, it leases as before.
    #[tokio::test]
    async fn a_switched_off_leased_account_leases_nothing_and_refuses_its_turns() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let on = vec![leased_row("ok")];
        let off = vec![leased_row("off")];
        let routing = Routing::default();
        // On: leased as ever.
        let (auth, _) = grants.for_turn(None, &node(), "antigravity", &routing, &on, turn(THREAD, "m1"), NOW).await;
        let Ok(TurnAuth::Account { grant: Some(grant) }) = auth else { panic!("{auth:?}") };
        assert_eq!(leases(&router).len(), 1);
        // Off: nothing to lease, for a node with a lease or none.
        assert_eq!(grants.lease_needed(&node(), "antigravity", &routing, &off, &turn(THREAD, "m2"), NOW + HOUR), None);
        let other = NodeId::parse("nod_01JD0000000000000000000002").unwrap();
        assert_eq!(grants.lease_needed(&other, "antigravity", &routing, &off, &turn(OTHER, "o1"), NOW), None);
        // The upkeep takes the node's lease back at once.
        let frames = grants.keep_up(None, &routing, &off, NOW + 1_000).await;
        assert!(matches!(&revokes(&frames)[..], [g] if g.account == "pill-router:ag-1" && g.version == grant.version + 1), "{frames:?}");
        assert_eq!(grants.version_out(&node(), "antigravity"), None);
        // A turn: refused with why, and whatever the node holds taken back.
        for routing in [Routing::default(), {
            let mut r = Routing::default();
            r.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::Account, provider: None });
            r
        }] {
            let (auth, back) = grants.for_turn(None, &node(), "agy", &routing, &off, turn(THREAD, "m3"), NOW + 2_000).await;
            let why = auth.expect_err("refused");
            assert!(why.contains("`pill-router-antigravity` is switched off") && why.contains("Settings"), "{why}");
            // The upkeep took the lease back already, but that lease may have come behind it: once more.
            assert!(back.is_some_and(|b| b.revoked && b.version == 0), "{routing:?}");
        }
        // Welcomed again, the node may have missed that: its next refused turn takes it back too.
        grants.node_welcomed(&node(), VERSION);
        let (auth, back) = grants.for_turn(None, &node(), "agy", &routing, &off, turn(THREAD, "m3"), NOW + 2_000).await;
        assert!(auth.is_err(), "{auth:?}");
        assert!(back.is_some_and(|b| b.revoked && b.harness == "antigravity" && b.version == 0));
        // With a feed holding a sign-in of the hub's too: still refused, never that.
        let ag = account("Antigravity", AccountKind::SignIn, "google-antigravity");
        let (_dir, _keys, feed) = feed_of(&[&ag], &[("account:Antigravity", held("ya29.local"))]);
        let with_own = vec![leased_row("off"), ag.clone()];
        let (auth, _) = grants.for_turn(Some(&feed), &node(), "antigravity", &routing, &with_own, turn(THREAD, "m4"), NOW + 3_000).await;
        assert!(auth.is_err(), "{auth:?}");
        // Nothing was asked of the broker while off, and nothing is reported.
        assert_eq!(leases(&router).len(), 1);
        assert!(grants.report_failed_turn(THREAD, Some("m3"), "429 Too Many Requests", false, NOW).is_none());
        // On again: leased anew.
        router.answer(vec![leased_answer("ag-1", "ya29.two", NOW + 2 * HOUR)]);
        let (auth, _) = grants.for_turn(None, &node(), "antigravity", &routing, &on, turn(THREAD, "m5"), NOW + 4_000).await;
        assert!(matches!(auth, Ok(TurnAuth::Account { grant: Some(_) })), "{auth:?}");
        assert_eq!(leases(&router).len(), 2);
        // On an API provider, the switched-off lease is no matter.
        let gemini: Account = serde_json::from_value(json!({
            "name": "router-gemini", "kind": "key", "provider": "api-custom", "format": "gemini", "address": "http://127.0.0.1:18080",
            "credential": "account:router-gemini", "state": "ok", "rev": 1, "created_rev": 1,
            "api": { "preset": "custom", "label": "Router", "wire": "gemini", "harnesses": ["antigravity"] },
        }))
        .unwrap();
        let mut on_api = Routing::default();
        on_api.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::Api, provider: Some("router-gemini".into()) });
        let (auth, _) = grants.for_turn(None, &node(), "antigravity", &on_api, &[leased_row("off"), gemini], turn(THREAD, "m6"), NOW + 5_000).await;
        assert_eq!(auth, Ok(TurnAuth::Api));
    }

    /// A leased account left in the record by a hub that is no longer told
    /// of a broker: its turns are refused, never run on a sign-in of the
    /// node's.
    #[tokio::test]
    async fn a_leased_account_with_no_broker_is_refused() {
        let grants = Grants::default();
        let (auth, back) = grants.for_turn(None, &node(), "antigravity", &Routing::default(), &[leased_row("ok")], turn(THREAD, "m1"), NOW).await;
        assert!(auth.expect_err("refused").contains("not told of"));
        assert!(back.is_some_and(|b| b.revoked));
    }

    /// Antigravity's own sign-in (not one leased) switched off by a member,
    /// on a hub told of a broker: refused as the record has it, never
    /// leased from the broker in its stead.
    #[tokio::test]
    async fn a_switched_off_sign_in_of_antigravitys_is_never_leased_around() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let mut own = account("Antigravity", AccountKind::SignIn, "google-antigravity");
        own.state = AccountState::Off;
        let (auth, back) = grants.for_turn(None, &node(), "antigravity", &Routing::default(), std::slice::from_ref(&own), turn(THREAD, "m1"), NOW).await;
        let why = auth.expect_err("refused");
        assert!(why.starts_with("Antigravity's sign-in `Antigravity` is switched off"), "{why}");
        assert!(back.is_some_and(|b| b.revoked && b.harness == "antigravity"));
        assert!(leases(&router).is_empty(), "the broker was never asked");
        // On again: leased as ever (the broker comes first).
        own.state = AccountState::Ok;
        let (auth, _) = grants.for_turn(None, &node(), "antigravity", &Routing::default(), std::slice::from_ref(&own), turn(THREAD, "m2"), NOW).await;
        assert!(matches!(auth, Ok(TurnAuth::Account { grant: Some(_) })), "{auth:?}");
        assert_eq!(leases(&router).len(), 1);
    }

    /// A node's broker lease while Antigravity's own sign-in is on, then
    /// that sign-in switched off: the upkeep takes the lease back at once,
    /// and nothing is leased for the node while it is off.
    #[tokio::test]
    async fn a_lease_out_is_taken_back_when_antigravitys_own_sign_in_is_switched_off() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let own = account("Antigravity", AccountKind::SignIn, "google-antigravity");
        let mut off = own.clone();
        off.state = AccountState::Off;
        let routing = Routing::default();
        let (auth, _) = grants.for_turn(None, &node(), "antigravity", &routing, std::slice::from_ref(&own), turn(THREAD, "m1"), NOW).await;
        let Ok(TurnAuth::Account { grant: Some(grant) }) = auth else { panic!("{auth:?}") };
        assert!(grants.version_out(&node(), "antigravity").is_some());
        // Still on: the upkeep keeps it.
        assert!(revokes(&grants.keep_up(None, &routing, std::slice::from_ref(&own), NOW + 1_000).await).is_empty());
        // Switched off: taken back at once, past the version out.
        let frames = grants.keep_up(None, &routing, std::slice::from_ref(&off), NOW + 2_000).await;
        assert!(matches!(&revokes(&frames)[..], [g] if g.account == "pill-router:ag-1" && g.version == grant.version + 1), "{frames:?}");
        assert_eq!(grants.version_out(&node(), "antigravity"), None);
        // Nothing to lease while it is off.
        assert_eq!(grants.lease_needed(&node(), "antigravity", &routing, std::slice::from_ref(&off), &turn(THREAD, "m3"), NOW + 3_000), None);
    }

    fn pill_router_at(url: &str, enabled: bool, has_key: bool) -> pill_proto::PillRouter {
        pill_proto::PillRouter { url: url.to_owned(), enabled, has_key, status: None, models: Default::default() }
    }

    /// `harness` alone put on the workspace's pill-router.
    fn on_pill_router_with(harness: &str) -> Routing {
        let mut routing = Routing::default();
        routing.harnesses.insert(harness.into(), HarnessAuth { mode: AuthMode::PillRouter, provider: None });
        routing
    }

    fn on_pill_router() -> Routing {
        let mut routing = Routing::default();
        routing.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::PillRouter, provider: None });
        routing
    }

    /// Only an account known to be the person's own is theirs to verify:
    /// never one on pill-router or an API provider, connected or not, nor
    /// one a broker leases or may, though this hub holds no lease of it (it
    /// was started again since, and the node's process was not).
    #[tokio::test]
    async fn only_an_account_known_to_be_the_persons_is_theirs_to_verify() {
        let own = account("Antigravity", AccountKind::SignIn, "google-antigravity");
        let mut leased = own.clone();
        leased.leased = true;
        let mut leased_off = leased.clone();
        leased_off.state = AccountState::Off;
        let key = account("Router", AccountKind::Key, "custom");
        let on = |mode: AuthMode, provider: Option<&str>| {
            let mut routing = Routing::default();
            routing.harnesses.insert("antigravity".into(), HarnessAuth { mode, provider: provider.map(str::to_owned) });
            routing
        };
        let accounts = [own.clone(), key.clone()];
        let grants = Grants::default();
        for (routing, accounts, theirs, case) in [
            (Routing::default(), &accounts[..], true, "their sign-in the hub keeps"),
            (on(AuthMode::Account, None), &accounts[..], true, "chosen"),
            (Routing::default(), &[][..], true, "the machine's own"),
            (on(AuthMode::Account, None), &[][..], true, "still to be signed in here"),
            // Nothing of pill-router's is connected: still never theirs.
            (on_pill_router(), &accounts[..], false, "on pill-router, not connected"),
            (on(AuthMode::Api, Some("Router")), &accounts[..], false, "on an API provider"),
            (on(AuthMode::Api, None), &accounts[..], false, "on one that is gone"),
            (Routing::default(), std::slice::from_ref(&leased), false, "leased, its broker unknown here"),
            (on(AuthMode::Account, None), std::slice::from_ref(&leased_off), false, "leased, switched off"),
        ] {
            assert_eq!(grants.runs_on_own_account(THREAD, &routing, accounts), theirs, "{case}");
        }
        // A pill-router beside an account of their own leases it nothing.
        grants.reconfigure_pill_router(Some(&pill_router_at("http://127.0.0.1:1", true, false)), None);
        assert!(grants.runs_on_own_account(THREAD, &Routing::default(), &accounts));
        assert!(!grants.runs_on_own_account(THREAD, &on_pill_router(), &accounts));

        // The environment's broker comes before the sign-in: whatever the
        // accounts say, one may be out.
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        for accounts in [&accounts[..], &[]] {
            assert!(!grants.runs_on_own_account(THREAD, &Routing::default(), accounts));
        }
        // A lease handed to the thread stands while its process may run on it.
        granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        lock(&grants.slot).env_fallback = None;
        assert!(!grants.runs_on_own_account(THREAD, &Routing::default(), &accounts));
        assert!(grants.runs_on_own_account(OTHER, &Routing::default(), &accounts));
    }

    /// The workspace's pill-router, taken up with no restart: connected, it
    /// leases with the key the hub keeps; its key rotated or its address
    /// changed, the node's lease is taken back at once and the next turn
    /// leases from it as it is now; switched off, the lease is taken back
    /// and turns are refused, never run on Antigravity's own sign-in; on
    /// again, it leases again; disconnected, refused.
    #[tokio::test]
    async fn pill_router_is_taken_up_changed_and_let_go_with_no_restart() {
        let first = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let second = Router::start(vec![leased_answer("ag-2", "ya29.two", NOW + 2 * HOUR)]).await;
        let own = account("Antigravity", AccountKind::SignIn, "google-antigravity");
        let (_dir, keys, feed) = feed_of(&[&own], &[("account:Antigravity", held("ya29.local"))]);
        keys.put_pill_router_key("router-key-1", &first.url, NOW).unwrap();
        let accounts = std::slice::from_ref(&own);
        let routing = on_pill_router();
        let grants = Grants::default();
        assert!(!grants.leases_antigravity());
        // Not connected: refused, never Antigravity's own sign-in.
        let (auth, back) = grants.for_turn(Some(&feed), &node(), "antigravity", &routing, accounts, turn(THREAD, "m1"), NOW).await;
        assert!(auth.expect_err("refused").contains("not connected"));
        assert!(back.is_some_and(|b| b.revoked && b.harness == "antigravity"));

        // Connected, with its key: leased from it.
        grants.reconfigure_pill_router(Some(&pill_router_at(&first.url, true, true)), Some(keys.clone()));
        assert!(grants.leases_antigravity());
        let (auth, back) = grants.for_turn(Some(&feed), &node(), "antigravity", &routing, accounts, turn(THREAD, "m2"), NOW).await;
        let Ok(TurnAuth::Account { grant: Some(grant) }) = auth else { panic!("{auth:?}") };
        assert_eq!((grant.account.as_str(), back), ("pill-router:ag-1", None));
        assert_eq!(token_file(&grant)["token"], "ya29.one");
        assert_eq!(leases(&first)[0].authorization.as_deref(), Some("Bearer router-key-1"));
        // Taken up again as it is: nothing changes, nothing is taken back.
        grants.reconfigure_pill_router(Some(&pill_router_at(&first.url, true, true)), Some(keys.clone()));
        assert!(revokes(&grants.keep_up(Some(&feed), &routing, accounts, NOW + 1_000).await).is_empty());

        // Its key rotated: the lease is taken back, and leased anew with the new key.
        keys.put_pill_router_key("router-key-2", &first.url, NOW + 2_000).unwrap();
        grants.reconfigure_pill_router(Some(&pill_router_at(&first.url, true, true)), Some(keys.clone()));
        let frames = grants.keep_up(Some(&feed), &routing, accounts, NOW + 2_000).await;
        assert!(matches!(&revokes(&frames)[..], [g] if g.account == "pill-router:ag-1" && g.version == grant.version + 1), "{frames:?}");
        // A failure of a turn on the old lease is reported to nobody.
        assert!(grants.report_failed_turn(THREAD, Some("m2"), "429 Too Many Requests", false, NOW + 2_000).is_none());
        let (auth, _) = grants.for_turn(Some(&feed), &node(), "antigravity", &routing, accounts, turn(THREAD, "m3"), NOW + 3_000).await;
        assert!(matches!(auth, Ok(TurnAuth::Account { grant: Some(_) })), "{auth:?}");
        assert_eq!(leases(&first).len(), 2);
        assert_eq!(leases(&first)[1].authorization.as_deref(), Some("Bearer router-key-2"));

        // Another address, with its key: taken back, and leased from the new one.
        keys.put_pill_router_key("router-key-3", &second.url, NOW + 4_000).unwrap();
        grants.reconfigure_pill_router(Some(&pill_router_at(&second.url, true, true)), Some(keys.clone()));
        assert_eq!(revokes(&grants.keep_up(Some(&feed), &routing, accounts, NOW + 4_000).await).len(), 1);
        let (auth, _) = grants.for_turn(Some(&feed), &node(), "antigravity", &routing, accounts, turn(THREAD, "m4"), NOW + 5_000).await;
        let Ok(TurnAuth::Account { grant: Some(grant) }) = auth else { panic!("{auth:?}") };
        assert_eq!(grant.account, "pill-router:ag-2");
        assert_eq!(leases(&first).len(), 2, "the old address is never asked again");
        assert_eq!(leases(&second)[0].authorization.as_deref(), Some("Bearer router-key-3"));

        // Switched off: taken back, refused with why, nothing leased, never the sign-in.
        grants.reconfigure_pill_router(Some(&pill_router_at(&second.url, false, true)), Some(keys.clone()));
        assert!(!grants.leases_antigravity());
        assert_eq!(revokes(&grants.keep_up(Some(&feed), &routing, accounts, NOW + 6_000).await).len(), 1);
        assert_eq!(grants.lease_needed(&node(), "antigravity", &routing, accounts, &turn(THREAD, "m5"), NOW + 6_000), None);
        let (auth, back) = grants.for_turn(Some(&feed), &node(), "antigravity", &routing, accounts, turn(THREAD, "m5"), NOW + 6_000).await;
        let why = auth.expect_err("refused");
        assert!(why.contains("pill-router is switched off") && why.contains("Settings → Harnesses"), "{why}");
        assert!(back.is_some_and(|b| b.revoked && b.version == 0), "taken back by the upkeep already, and again: that lease may have come behind it");
        assert_eq!(leases(&second).len(), 1);

        // On again: leased again.
        grants.reconfigure_pill_router(Some(&pill_router_at(&second.url, true, true)), Some(keys.clone()));
        let (auth, _) = grants.for_turn(Some(&feed), &node(), "antigravity", &routing, accounts, turn(THREAD, "m6"), NOW + 7_000).await;
        assert!(matches!(auth, Ok(TurnAuth::Account { grant: Some(_) })), "{auth:?}");
        assert_eq!(leases(&second).len(), 2);

        // Antigravity moved to its own account: the pill-router lease is taken back.
        let mut own_account = Routing::default();
        own_account.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::Account, provider: None });
        let frames = grants.keep_up(Some(&feed), &own_account, accounts, NOW + 8_000).await;
        assert!(matches!(&revokes(&frames)[..], [g] if g.account == "pill-router:ag-2"), "{frames:?}");

        // Disconnected: refused as not connected.
        grants.reconfigure_pill_router(None, Some(keys.clone()));
        let (auth, _) = grants.for_turn(Some(&feed), &node(), "antigravity", &routing, accounts, turn(THREAD, "m7"), NOW + 9_000).await;
        assert!(auth.expect_err("refused").contains("not connected"));
        assert_eq!(leases(&second).len(), 2);
    }

    /// A pill-router's broker is given the key kept for its own address
    /// alone: one put in place of another there is used at once; one given
    /// for another address, before the runner has made the broker anew, is
    /// never sent to it, nor is it asked without one. Asked while the two
    /// change, it waits for them.
    #[tokio::test]
    async fn a_pill_routers_broker_never_sends_another_addresss_key() {
        let first = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let (_dir, keys, _feed) = feed_of(&[], &[]);
        // Time enough for every answer that comes, however loaded the machine.
        let ample = Duration::from_secs(60);
        let broker = Broker::pill_router(first.url.clone(), Some(keys.clone())).with_timeouts(ample, ample);
        let request = LeaseRequest { session: node_session("nod_1"), source: LeaseSource::PillRouter { generation: 1 }, ..LeaseRequest::default() };
        for key in ["key-1", "key-2"] {
            keys.put_pill_router_key(key, &first.url, NOW).unwrap();
            broker.lease(&request).await.unwrap();
            assert_eq!(leases(&first).last().unwrap().authorization.as_deref(), Some(format!("Bearer {key}").as_str()));
        }
        keys.put_pill_router_key("key-elsewhere", "https://router.example", NOW).unwrap();
        let asked = leases(&first).len();
        let refused = broker.lease(&request).await;
        assert!(matches!(&refused, Err(LeaseError::Retryable { message, no_eligible: false, broker_transient: false, .. }) if message.contains(&first.url) && !message.contains("key-elsewhere")), "{refused:?}");
        assert!(matches!(broker.feedback("ag-1", "ya29.one", None, None, "rate_limited", None, "429").await, Err(FeedbackError::Retryable(_))));
        assert_eq!(broker.look_at_feedback_usage().await, 0);
        assert_eq!((leases(&first).len(), first.took().len()), (asked, asked), "it was not asked");

        // A change under way for longer than a lease may take: not asked. Its
        // short time always runs out, as the change is held throughout.
        let changing = keys.pill_router_change.clone().write_owned().await;
        let hurried = Broker::pill_router(first.url.clone(), Some(keys.clone())).with_timeouts(Duration::from_millis(50), Duration::from_millis(50));
        let waited = hurried.lease(&request).await.expect_err("within its time");
        assert!(waited.broker_transient() && waited.message().contains("still under way") && !waited.message().contains("did not answer"), "{waited}");
        assert_eq!(first.took().len(), asked);
        // Asked while it is under way, and settled only then: it waits for it.
        let mut waiting = std::pin::pin!(broker.lease(&request));
        assert!(futures_util::poll!(waiting.as_mut()).is_pending(), "it waits for the change");
        keys.put_pill_router_key("key-2", &first.url, NOW).unwrap();
        drop(changing);
        waiting.await.expect("leased once it is settled");
        assert_eq!(leases(&first).last().unwrap().authorization.as_deref(), Some("Bearer key-2"));
    }

    /// A router that answers each lease only once `gate` opens: how many it
    /// was asked, and its address.
    async fn held_router(gate: Arc<tokio::sync::Notify>, account: &'static str, expires_at_ms: Millis) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = asked.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else { return };
                let (gate, counted) = (gate.clone(), counted.clone());
                tokio::spawn(async move {
                    let mut chunk = [0u8; 8192];
                    let mut read = Vec::new();
                    while !read.windows(4).any(|w| w == b"\r\n\r\n") {
                        let Ok(n) = stream.read(&mut chunk).await else { return };
                        if n == 0 {
                            return;
                        }
                        read.extend_from_slice(&chunk[..n]);
                    }
                    counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    gate.notified().await;
                    let (_, body) = leased_answer(account, "ya29.late", expires_at_ms);
                    let body = body.to_string();
                    let reply = format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                    let _ = stream.write_all(reply.as_bytes()).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        (url, asked)
    }

    /// A lease asked of pill-router that lands after it was switched off,
    /// moved to another address or disconnected while the turn waited on it
    /// is refused and never kept: no stale lease is left out for a node,
    /// and nothing is handed to the turn.
    #[tokio::test]
    async fn a_lease_that_lands_after_pill_router_changed_is_refused_and_never_kept() {
        let other = Router::start(vec![leased_answer("ag-new", "ya29.new", NOW + HOUR)]).await;
        for change in ["switched off", "another address", "disconnected"] {
            let gate = Arc::new(tokio::sync::Notify::new());
            let (url, asked) = held_router(gate.clone(), "ag-old", NOW + HOUR).await;
            let grants = Arc::new(Grants::default());
            grants.reconfigure_pill_router(Some(&pill_router_at(&url, true, false)), None);
            let waiting = grants.clone();
            let turn = tokio::spawn(async move { waiting.for_turn(None, &node(), "antigravity", &on_pill_router(), &[], turn(THREAD, "m1"), NOW).await });
            // The router has the request, and holds its answer.
            for _ in 0..200 {
                if asked.load(std::sync::atomic::Ordering::SeqCst) == 1 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1, "{change}");
            match change {
                "switched off" => grants.reconfigure_pill_router(Some(&pill_router_at(&url, false, false)), None),
                "another address" => grants.reconfigure_pill_router(Some(&pill_router_at(&other.url, true, false)), None),
                _ => grants.reconfigure_pill_router(None, None),
            }
            gate.notify_one();
            let (auth, _) = turn.await.unwrap();
            let why = auth.expect_err(change);
            assert!(why.contains("while the lease was asked for"), "{change}: {why}");
            assert_eq!(grants.version_out(&node(), "antigravity"), None, "{change}: no stale lease is kept");
            assert!(grants.report_failed_turn(THREAD, Some("m1"), "429 Too Many Requests", false, NOW).is_none());
            // The runner's way (a lease asked off its loop, taken after): refused the same.
            let request = LeaseRequest { model: None, session: node_session(node().as_str()), exclude_accounts: Vec::new(), source: LeaseSource::PillRouter { generation: 1 }, shared_exclusions: Vec::new(), confirm_only: false };
            let late = grants.lease_taken(&node(), &request, Ok(crate::grant_broker::tests::lease("ag-old", "ya29.late", NOW + HOUR)), NOW);
            assert!(matches!(late, Err(LeaseError::Retryable { .. })), "{change}: {late:?}");
            assert_eq!(grants.version_out(&node(), "antigravity"), None);
        }
        // The new address was never asked by the stale turn.
        assert!(leases(&other).is_empty());
    }

    /// The environment's broker set, Antigravity put on pill-router, and
    /// pill-router then disconnected (the record leaves it on API with no
    /// provider) or merely gone from the slot: refused, never leased from
    /// the environment's broker in its stead.
    #[tokio::test]
    async fn antigravity_on_a_disconnected_pill_router_never_leases_from_the_environment() {
        let env = Router::start(vec![leased_answer("ag-env", "ya29.env", NOW + HOUR)]).await;
        let grants = env.grants(None, None);
        grants.reconfigure_pill_router(Some(&pill_router_at("https://router.example", true, false)), None);
        grants.reconfigure_pill_router(None, None);
        // Still on pill-router (the record not yet changed): refused as not connected.
        let (auth, back) = grants.for_turn(None, &node(), "antigravity", &on_pill_router(), &[], turn(THREAD, "m1"), NOW).await;
        assert!(auth.expect_err("refused").contains("not connected"));
        assert!(back.is_some_and(|b| b.revoked));
        assert_eq!(grants.lease_needed(&node(), "antigravity", &on_pill_router(), &[], &turn(THREAD, "m1"), NOW), None);
        // As the record leaves it after a disconnect: on API with no provider.
        let mut after = Routing::default();
        after.harnesses.insert("antigravity".into(), HarnessAuth { mode: AuthMode::Api, provider: None });
        let (auth, _) = grants.for_turn(None, &node(), "antigravity", &after, &[], turn(THREAD, "m2"), NOW).await;
        assert!(auth.expect_err("refused").contains("no API provider"));
        assert_eq!(grants.lease_needed(&node(), "antigravity", &after, &[], &turn(THREAD, "m2"), NOW), None);
        assert!(leases(&env).is_empty(), "the environment's broker was never asked");
    }

    /// pill-router connected with no key the hub holds: leased with none.
    #[tokio::test]
    async fn pill_router_with_no_key_leases_with_none() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let (_dir, keys, _feed) = feed_of(&[], &[]);
        // A key left in the store while the record says none: never sent.
        keys.put_pill_router_key("stale", &router.url, NOW).unwrap();
        let grants = Grants::default();
        grants.reconfigure_pill_router(Some(&pill_router_at(&router.url, true, false)), Some(keys));
        let (auth, _) = grants.for_turn(None, &node(), "antigravity", &on_pill_router(), &[], turn(THREAD, "m1"), NOW).await;
        assert!(matches!(auth, Ok(TurnAuth::Account { grant: Some(_) })), "{auth:?}");
        assert_eq!(leases(&router)[0].authorization, None);
    }

    /// The environment's broker, as before pill-router was connected in the
    /// workspace: Antigravity on its own account (or nothing set up) leases
    /// from it, pill-router connected or not; on pill-router it never does.
    #[tokio::test]
    async fn the_environments_broker_still_leases_for_antigravity_on_its_own_account() {
        let env = Router::start(vec![leased_answer("ag-env", "ya29.env", NOW + HOUR)]).await;
        let workspace = Router::start(vec![leased_answer("ag-ws", "ya29.ws", NOW + HOUR)]).await;
        let grants = env.grants(None, None);
        grants.reconfigure_pill_router(None, None);
        let grant = granted_on_lease(&grants, &node(), turn(THREAD, "m1"), NOW).await;
        assert_eq!(grant.account, "pill-router:ag-env");
        // pill-router connected: Antigravity on its own account still leases from the environment's.
        grants.reconfigure_pill_router(Some(&pill_router_at(&workspace.url, true, false)), None);
        assert!(revokes(&grants.keep_up(None, &Routing::default(), &[], NOW + 1_000).await).is_empty(), "the environment's lease stays");
        let other = NodeId::parse("nod_01JD0000000000000000000002").unwrap();
        let grant = granted_on_lease(&grants, &other, turn(OTHER, "o1"), NOW + 1_000).await;
        assert_eq!(grant.account, "pill-router:ag-env");
        assert!(leases(&workspace).is_empty());
        // Put on pill-router: the environment's lease is taken back, and the workspace's leased.
        let frames = grants.keep_up(None, &on_pill_router(), &[], NOW + 2_000).await;
        assert_eq!(revokes(&frames).len(), 2, "{frames:?}");
        let (auth, _) = grants.for_turn(None, &node(), "antigravity", &on_pill_router(), &[], turn(THREAD, "m2"), NOW + 3_000).await;
        let Ok(TurnAuth::Account { grant: Some(grant) }) = auth else { panic!("{auth:?}") };
        assert_eq!(grant.account, "pill-router:ag-ws");
        // Switched off: refused, never the environment's broker in its stead.
        grants.reconfigure_pill_router(Some(&pill_router_at(&workspace.url, false, false)), None);
        let (auth, _) = grants.for_turn(None, &other, "antigravity", &on_pill_router(), &[], turn(OTHER, "o2"), NOW + 4_000).await;
        assert!(auth.expect_err("refused").contains("switched off"));
        assert_eq!(leases(&env).len(), 2);
    }

    /// A harness other than Antigravity put on pill-router: through the
    /// gateway to it while it is connected and on, with whatever the hub
    /// granted an account harness's node taken back; refused with why while
    /// it is not connected or switched off, never run on its own sign-in,
    /// the node's or an API provider, and never sent to the gateway.
    #[tokio::test]
    async fn other_harnesses_on_pill_router_run_through_the_gateway_or_are_refused() {
        let grants = Grants::default();
        let own = account("Claude", AccountKind::SignIn, "claude");
        let (_dir, _keys, feed) = feed_of(&[&own], &[("account:Claude", held("sk-ant-oat-local"))]);
        let mut routing = Routing::default();
        for harness in ["claude-code", "codex", "opencode", "muse"] {
            routing.harnesses.insert(harness.into(), HarnessAuth { mode: AuthMode::PillRouter, provider: None });
        }
        let accounts = std::slice::from_ref(&own);
        // Not connected: refused, Muse Code as any (it reaches the gateway
        // over OpenAI's Responses API).
        for harness in ["claude-code", "codex", "opencode", "muse"] {
            let (auth, back) = grants.for_turn(Some(&feed), &node(), harness, &routing, accounts, turn(THREAD, "m1"), NOW).await;
            assert!(auth.expect_err(harness).contains("not connected"), "{harness}");
            // An account harness (Muse Code among them) has whatever the
            // hub granted taken back.
            let account_harness = matches!(harness, "claude-code" | "codex" | "muse" | "opencode");
            assert_eq!(back.is_some_and(|b| b.revoked && b.harness == harness), account_harness, "{harness}");
        }
        // Connected and on: through the gateway, every harness on it. An
        // account harness has what the hub granted its node taken back; one
        // with no account of its own was granted nothing.
        grants.reconfigure_pill_router(Some(&pill_router_at("https://router.example", true, false)), None);
        // Their nodes welcomed since they were refused, so told once more.
        grants.node_welcomed(&node(), VERSION);
        // OpenCode is an account harness now: it too has what the hub
        // granted taken back.
        for harness in ["claude-code", "codex", "muse", "opencode"] {
            let (auth, back) = grants.for_turn(Some(&feed), &node(), harness, &routing, accounts, turn(THREAD, "m2"), NOW).await;
            assert_eq!(auth, Ok(TurnAuth::Api), "{harness}");
            assert!(back.is_some_and(|b| b.revoked && b.harness == harness), "{harness}");
        }
        // Never a lease of pill-router's for a harness but Antigravity.
        assert_eq!(grants.lease_needed(&node(), "claude-code", &routing, accounts, &turn(THREAD, "m3"), NOW), None);
        // Switched off: refused, never the gateway or the node's sign-in.
        grants.reconfigure_pill_router(Some(&pill_router_at("https://router.example", false, false)), None);
        for harness in ["claude-code", "codex", "opencode", "muse"] {
            let (auth, _) = grants.for_turn(Some(&feed), &node(), harness, &routing, accounts, turn(THREAD, "m4"), NOW).await;
            assert!(auth.expect_err(harness).contains("switched off"), "{harness}");
        }
        // Disconnected: refused as not connected.
        grants.reconfigure_pill_router(None, None);
        let (auth, _) = grants.for_turn(Some(&feed), &node(), "opencode", &routing, accounts, turn(THREAD, "m5"), NOW).await;
        assert!(auth.expect_err("refused").contains("not connected"));
    }

    #[test]
    fn leased_versions_only_go_up() {
        let grants = Grants::default();
        let a = grants.next_version(NOW);
        let b = grants.next_version(NOW);
        let c = grants.next_version(NOW - 10_000);
        assert!(a == NOW as u64 && b > a && c > b, "{a} {b} {c}");
        assert_eq!(grants.next_version(NOW + 1_000_000), (NOW + 1_000_000) as u64);
    }

    // --- P0: grant-rotation feedback misattribution ------------------------

    /// A quota error of Account A's, as the incident's (`9120s`).
    const LIMIT_A: &str = "429 RESOURCE_EXHAUSTED: You have exhausted your capacity on this model. Your quota will reset after 2h32m0s.";

    /// A failed turn's end as its node's reader takes it: what its error says
    /// is read first, and only one that says something of its account is told
    /// ([`Grants::report_bound_failure_early`]).
    fn told_early(grants: &Grants, thread: &str, node: &NodeId, grant: &TurnGrant, error: &str, now: Millis) -> bool {
        crate::grant_broker::outcome_of(error).is_some_and(|outcome| grants.report_bound_failure_early(thread, node, grant, error, outcome, now))
    }

    pub(crate) fn bound(account: &str, token: &str) -> TurnGrant {
        TurnGrant { account: format!("{LEASED_ACCOUNT_PREFIX}{account}"), token_digest: TurnGrant::token_digest_of(token), auth_rejected: false }
    }

    /// How the end of thread 1's turn reaches the hub, in the exact
    /// production race.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Told {
        /// A node that says the grant its process ran on.
        Bound,
        /// A node older than that: the message alone.
        Legacy,
    }

    /// The 2026-12-11 20:25Z race (`waves/active #8120`): threads 1 and 2
    /// both run on Account A. Thread 2 fails on A's quota (T+0), and the
    /// node is leased Account B (T+1.43s); the hub looks at thread 1 again
    /// meanwhile and hands it (the same message) B's grant. Thread 1's
    /// process, still on A, fails 3.17s later (T+4.60s) with A's quota
    /// error. Only A, with A's token, is ever reported; B stays the node's,
    /// unspoiled, and thread 1 is tried again at once on it.
    async fn the_production_race(told: Told) {
        let ok = (200, json!({ "ok": true }));
        let router = Router::start(vec![leased_answer("ag-missspy333", "tok-a", NOW + HOUR), ok.clone()]).await;
        let grants = router.grants(None, None);
        let n = node();
        let a = bound("ag-missspy333", "tok-a");
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        granted_on_lease(&grants, &n, turn(OTHER, "o1"), NOW).await;
        // T+0: thread 2 fails on A.
        let failed = grants.report_failed_turn_with(TurnFailure { message: Some("o1"), grant: (told == Told::Bound).then_some(&a), ..untagged(OTHER, &n, "antigravity", LIMIT_A) }).expect("thread 2 reported");
        assert!(failed.rotate);
        failed.done.await.unwrap();
        // T+1.43s: the node is leased B for thread 2's retry.
        router.answer(vec![leased_answer("ag-mmarketingmonika", "tok-b", NOW + HOUR), ok]);
        let b_grant = granted_on_lease(&grants, &n, turn(OTHER, "o1"), NOW + 1_430).await;
        assert_eq!(b_grant.account, "pill-router:ag-mmarketingmonika");
        // The hub looks again at thread 1 (a reconnect): handed B's grant,
        // but what its turn was handed first stays what it is blamed on.
        let again = granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW + 2_000).await;
        assert_eq!(again.account, "pill-router:ag-mmarketingmonika");
        assert_eq!(lock(&grants.leases).get(THREAD).map(|h| h.lease.account_id.clone()), Some("ag-missspy333".to_owned()), "the open turn's lease is never overwritten");
        // T+4.60s: thread 1's process, on A, fails with A's quota error.
        let failure = TurnFailure { message: Some("m1"), now: NOW + 4_600, grant: (told == Told::Bound).then_some(&a), ..untagged(THREAD, &n, "antigravity", LIMIT_A) };
        let reported = grants.report_failed_turn_with(failure).expect("thread 1 reported");
        assert!(reported.rotate && !reported.banned, "{told:?}: tried again at once");
        reported.done.await.unwrap();
        let told_router = feedback_told(&router);
        assert_eq!(told_router.len(), 2, "{told:?}");
        for report in &told_router {
            assert_eq!((report.body["account_id"].as_str(), report.body["access_token"].as_str()), (Some("ag-missspy333"), Some("tok-a")), "{told:?}: only A, with A's token");
        }
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-mmarketingmonika".to_owned(), "tok-b".to_owned(), false)), "{told:?}: B is left as it is");
        assert!(!lock(&grants.recent_failed).keys().any(|(_, account)| account == "ag-mmarketingmonika"), "{told:?}: B is never left out");
        let failed = lock(&grants.failed).get(THREAD).cloned().unwrap();
        assert_eq!((failed.limited.clone(), failed.banned.len()), (vec!["ag-missspy333".to_owned()], 0));
        // Its retry goes on B as it is, with no call to the broker.
        assert_eq!(grants.lease_needed(&n, "antigravity", &Routing::default(), &[], &turn(THREAD, "m1"), NOW + 5_000), None, "{told:?}: retried on B");
        // A second end of the same turn is reported no more.
        let failure = TurnFailure { message: Some("m1"), now: NOW + 4_700, grant: (told == Told::Bound).then_some(&a), ..untagged(THREAD, &n, "antigravity", LIMIT_A) };
        assert!(grants.report_failed_turn_with(failure).is_none(), "{told:?}: once");
        assert_eq!(feedback_told(&router).len(), 2);
    }

    #[tokio::test]
    async fn the_production_race_blames_only_account_a_with_a_bound_grant() {
        the_production_race(Told::Bound).await;
    }

    #[tokio::test]
    async fn the_production_race_blames_only_account_a_from_an_older_node() {
        the_production_race(Told::Legacy).await;
    }

    /// A failure that says the grant it ran on is blamed on that alone, by
    /// its token, never on what its thread was last handed: a thread
    /// handed B whose process still ran on A (a delayed turn that wrote A
    /// back, or one it began itself) reports A, and B is left be.
    #[tokio::test]
    async fn a_bound_grant_is_blamed_whatever_its_thread_was_handed() {
        let ok = (200, json!({ "ok": true }));
        let router = Router::start(vec![leased_answer("ag-a", "tok-a", NOW + HOUR), ok.clone()]).await;
        let grants = router.grants(None, None);
        let n = node();
        granted_on_lease(&grants, &n, turn(OTHER, "o1"), NOW).await;
        // Another thread's failure moves the node to B; THREAD is handed B.
        grants.report_failed_turn(OTHER, Some("o1"), LIMIT_A, false, NOW).expect("reported").done.await.unwrap();
        router.answer(vec![leased_answer("ag-b", "tok-b", NOW + HOUR), ok]);
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW + 1_000).await;
        // Its process ran on A all the same, and fails, untagged.
        let a = bound("ag-a", "tok-a");
        let reported = grants.report_failed_turn_with(TurnFailure { grant: Some(&a), ..untagged(THREAD, &n, "antigravity", LIMIT_A) }).expect("reported against A");
        assert!(reported.rotate);
        reported.done.await.unwrap();
        let told = feedback_told(&router);
        assert_eq!((told.len(), told[1].body["account_id"].as_str(), told[1].body["access_token"].as_str()), (2, Some("ag-a"), Some("tok-a")));
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-b".to_owned(), "tok-b".to_owned(), false)));
        // And a failure bound to B is B's: let go, as its own.
        let b = bound("ag-b", "tok-b");
        let reported = grants.report_failed_turn_with(TurnFailure { message: Some("m1"), grant: Some(&b), ..untagged(THREAD, &n, "antigravity", "429 Too Many Requests") }).expect("reported against B");
        reported.done.await.unwrap();
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-b".to_owned(), "tok-b".to_owned(), true)));
        let told = feedback_told(&router);
        assert_eq!((told[2].body["account_id"].as_str(), told[2].body["access_token"].as_str()), (Some("ag-b"), Some("tok-b")));
        // A grant whose account is not its token's, or a lease of a broker
        // the hub no longer has, is not blamed on what the ledger holds:
        // nobody is told and the node's lease (B, spoiled already) is left
        // as it is; the turn is tried again at once, on a fresh lease
        // (Review 1 P2-1a), never parked on a limit that was not its own.
        let forged = TurnGrant { account: "pill-router:ag-b".into(), token_digest: TurnGrant::token_digest_of("tok-a"), auth_rejected: false };
        let reported = grants.report_failed_turn_with(TurnFailure { turn: Some("turn-2"), grant: Some(&forged), ..untagged(THREAD, &n, "antigravity", LIMIT_A) }).expect("tried again");
        assert!(reported.rotate && !reported.banned);
        reported.done.await.unwrap();
        assert_eq!(feedback_told(&router).len(), 3, "nobody is told");
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-b".to_owned(), "tok-b".to_owned(), true)));
    }

    /// The hub restarted while thread 1 ran on A (scenario 4; Review 1
    /// P2-1). Its end names a grant the hub no longer knows. Nobody is told
    /// and the node's lease is never let go for it, whatever the node holds:
    /// (1) nothing, or a spoiled lease: the turn is tried again at once, A
    /// left out, so it leases afresh rather than wait out A's limit; (2)
    /// another account's healthy lease, B: tried again at once on B, B left
    /// as it is; (3) the very lease it ran on, the ledger having let it go:
    /// blamed on it as the node holds it, and let go.
    #[tokio::test]
    async fn a_grant_the_hub_forgot_moves_the_turn_onto_the_nodes_lease_now() {
        let ok = (200, json!({ "ok": true }));
        let a = bound("ag-a", "tok-a");
        let n = node();
        let failure = TurnFailure { message: Some("m1"), grant: Some(&a), ..untagged(THREAD, &n, "antigravity", LIMIT_A) };

        // (1) Nothing out on the node: tried again, A left out, nobody told.
        let router = Router::start(vec![leased_answer("ag-c", "tok-c", NOW + HOUR), ok.clone()]).await;
        let grants = router.grants(None, None);
        let reported = grants.report_failed_turn_with(failure).expect("tried again");
        assert!(reported.rotate && !reported.banned);
        reported.done.await.unwrap();
        assert!(feedback_told(&router).is_empty(), "nobody is told");
        assert_eq!(lock(&grants.failed).get(THREAD).map(|f| f.limited.clone()), Some(vec!["ag-a".to_owned()]));
        let next = grants.lease_needed(&n, "antigravity", &Routing::default(), &[], &turn(THREAD, "m1"), NOW + 1_000).expect("leased afresh");
        assert_eq!(next.exclude_accounts, vec!["ag-a".to_owned()]);
        assert!(grants.report_failed_turn_with(failure).is_none(), "once");
        // Its node's lease spoiled (another thread failed on it): the same.
        granted_on_lease(&grants, &n, turn(OTHER, "o1"), NOW).await;
        grants.report_failed_turn(OTHER, Some("o1"), "429 Too Many Requests", false, NOW).expect("reported").done.await.unwrap();
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-c".to_owned(), "tok-c".to_owned(), true)));
        let reported = grants.report_failed_turn_with(TurnFailure { message: Some("m2"), turn: Some("turn-2"), ..failure }).expect("tried again");
        assert!(reported.rotate);
        assert_eq!(feedback_told(&router).len(), 1, "only OTHER's own");
        // Turned away by Google: never leased again for the turn.
        let banned = grants.report_failed_turn_with(TurnFailure { message: Some("m3"), turn: Some("turn-3"), error: "403 PERMISSION_DENIED: TOS_VIOLATION", ..failure }).expect("tried again");
        assert!(banned.rotate && banned.banned);
        assert_eq!(lock(&grants.failed).get(THREAD).map(|f| (f.banned.clone(), f.limited.len())), Some((vec!["ag-a".to_owned()], 0)));
        // No node known, or no broker to lease from: nothing.
        assert!(grants.report_failed_turn_with(TurnFailure { message: Some("m4"), node: None, ..failure }).is_none());
        assert!(Grants::default().report_failed_turn_with(TurnFailure { message: Some("m5"), ..failure }).is_none());

        // (2) The node holds B now: tried again on it, B untouched.
        let router = Router::start(vec![leased_answer("ag-b", "tok-b", NOW + HOUR), ok.clone()]).await;
        let grants = router.grants(None, None);
        granted_on_lease(&grants, &n, turn(OTHER, "o1"), NOW).await;
        let reported = grants.report_failed_turn_with(failure).expect("tried again");
        assert!(reported.rotate && !reported.banned);
        reported.done.await.unwrap();
        assert!(feedback_told(&router).is_empty(), "nobody is told");
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-b".to_owned(), "tok-b".to_owned(), false)), "B is left as it is");
        assert!(lock(&grants.recent_failed).is_empty());
        assert!(grants.turn_limit(THREAD).is_some());
        assert_eq!(grants.lease_needed(&n, "antigravity", &Routing::default(), &[], &turn(THREAD, "m1"), NOW + 1_000), None, "tried again on B");
        // Bounded like any rotation.
        for k in 2..=MOST_ROTATIONS + 1 {
            let message = format!("m{k}");
            let reported = grants.report_failed_turn_with(TurnFailure { message: Some(&message), ..failure }).expect("tried again");
            assert_eq!(reported.rotate, k <= MOST_ROTATIONS, "rotation {k}");
        }
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-b".to_owned(), "tok-b".to_owned(), false)));
        assert!(feedback_told(&router).is_empty());

        // A turn on another node that says it ran on B is reported against
        // B as the ledger knows it, but never lets this node's lease go.
        let b = bound("ag-b", "tok-b");
        let elsewhere = NodeId::parse("nod_01JD0000000000000000000009").unwrap();
        let reported = grants.report_failed_turn_with(TurnFailure { thread: OTHER, message: Some("o9"), turn: Some("turn-9"), node: Some(&elsewhere), grant: Some(&b), ..failure }).expect("reported");
        reported.done.await.unwrap();
        assert_eq!(feedback_told(&router).len(), 1);
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-b".to_owned(), "tok-b".to_owned(), false)), "another node's failure lets go of nothing here");

        // (3) The ledger let B go while the node still holds it: a turn that
        // says it ran on B is blamed on B, as held, with B's token.
        lock(&grants.lease_ledger).clear();
        let reported = grants.report_failed_turn_with(TurnFailure { thread: OTHER, message: Some("o1"), grant: Some(&b), ..failure }).expect("blamed on B as held");
        assert!(reported.rotate);
        reported.done.await.unwrap();
        let told = feedback_told(&router);
        assert_eq!(told.len(), 2);
        assert_eq!((told[1].body["account_id"].as_str(), told[1].body["access_token"].as_str()), (Some("ag-b"), Some("tok-b")));
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-b".to_owned(), "tok-b".to_owned(), true)), "let go");
    }

    // --- itm_01MAG0T162: told as the end is read, and as its own node's ---

    /// Antigravity's own banner for an account's quota run out.
    pub(crate) const BANNER: &str = "Usage Limit Reached: You have reached your current quota for this model. Your quota will reset in 7 days.";
    const FLASH: &str = "gemini-4-flash";

    /// How a failed turn's end reaches [`Grants`]: read off the wire first,
    /// then by the runner; or by the runner alone.
    const EARLY_THEN_RUNNER: [bool; 2] = [true, false];

    /// pill-router hands one token to every node on an account. A failure on
    /// one node is told with that node's own session and model, and lets go
    /// of that node's lease alone, whichever node was handed the token last;
    /// for a refused token too, which leaves no account out.
    #[tokio::test]
    async fn a_failure_on_a_token_two_nodes_share_is_told_as_its_own_nodes() {
        for early in EARLY_THEN_RUNNER {
            for (error, outcome, left_out) in [(BANNER, "quota_exhausted", true), ("HTTP 401 Unauthorized", "unauthorized", false)] {
                let what = format!("{outcome}, early: {early}");
                let leased = || leased_answer("ag-1", "ya29.shared", NOW + HOUR);
                let router = Router::start(vec![leased(), leased(), (200, json!({ "ok": true }))]).await;
                let grants = router.grants(None, None);
                let (a, b) = (node(), NodeId::parse("nod_01JD0000000000000000000002").unwrap());
                granted_on_lease(&grants, &a, turn(THREAD, "m1"), NOW).await;
                granted_on_lease(&grants, &b, TurnOf { model: Some(FLASH), ..turn(OTHER, "o1") }, NOW + 100).await;
                // THREAD's hand-out gone: A's own entry alone says it.
                lock(&grants.leases).remove(THREAD);
                let shared = bound("ag-1", "ya29.shared");
                if early {
                    assert!(told_early(&grants, THREAD, &a, &shared, error, NOW + 1_000), "{what}");
                    assert_eq!(spoiled_out(&grants, &a).map(|(_, _, spoiled)| spoiled), Some(true), "{what}: at once");
                }
                let reported = grants.report_failed_turn_with(TurnFailure { message: Some("m1"), now: NOW + 2_000, grant: Some(&shared), ..untagged(THREAD, &a, "antigravity", error) }).expect("reported");
                assert!(reported.rotate && !reported.banned, "{what}");
                reported.done.await.unwrap();
                let told = feedback_told(&router);
                assert_eq!(told.len(), 1, "{what}: {told:?}");
                let body = &told[0].body;
                let session = node_session(a.as_str());
                assert_eq!((body["outcome"].as_str(), body["session"].as_str(), body["model"].as_str()), (Some(outcome), Some(session.as_str()), Some("gemini-4-neon-high")), "{what}");
                assert_eq!(spoiled_out(&grants, &a).map(|(_, _, spoiled)| spoiled), Some(true), "{what}: its own node's is let go");
                assert_eq!(spoiled_out(&grants, &b).map(|(_, _, spoiled)| spoiled), Some(false), "{what}: the other's is left");
                assert_eq!(lock(&grants.recent_failed).keys().map(|(_, account)| account.clone()).collect::<Vec<_>>(), if left_out { vec!["ag-1".to_owned()] } else { Vec::new() }, "{what}");
            }
        }
    }

    /// Two threads of one node on one token, leased again for the second's
    /// model: the first's failure is told with the model it was handed the
    /// lease for, once.
    #[tokio::test]
    async fn a_failure_is_told_with_its_own_threads_model_not_its_nodes_last() {
        for early in EARLY_THEN_RUNNER {
            let leased = || leased_answer("ag-1", "ya29.shared", NOW + HOUR);
            let router = Router::start(vec![leased(), leased(), (200, json!({ "ok": true }))]).await;
            let grants = router.grants(None, None);
            let n = node();
            granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
            granted_on_lease(&grants, &n, TurnOf { model: Some(FLASH), ..turn(OTHER, "o1") }, NOW + 100).await;
            let shared = bound("ag-1", "ya29.shared");
            assert_eq!(lock(&grants.lease_ledger).get(&(n.clone(), shared.token_digest.clone())).and_then(|entry| entry.model.clone()).as_deref(), Some(FLASH));
            if early {
                assert!(told_early(&grants, THREAD, &n, &shared, BANNER, NOW + 1_000));
                assert!(lock(&grants.leases).contains_key(THREAD), "its hand-out is the runner's to account for");
                assert!(lock(&grants.bound_reported).is_empty() && lock(&grants.failed).is_empty());
            }
            let reported = grants.report_failed_turn_with(TurnFailure { message: Some("m1"), now: NOW + 2_000, grant: Some(&shared), ..untagged(THREAD, &n, "antigravity", BANNER) }).expect("reported");
            reported.done.await.unwrap();
            assert!(!lock(&grants.leases).contains_key(THREAD));
            assert!(lock(&grants.early_reported).is_empty(), "taken up");
            let told = feedback_told(&router);
            assert_eq!(told.len(), 1, "early: {early}: {told:?}");
            assert_eq!(told[0].body["model"], "gemini-4-neon-high", "early: {early}");
        }
    }

    /// An early report the router failed is sent again as any, its account
    /// left out meanwhile. One the runner never takes up stands for no later
    /// turn's: it goes as its thread is handed a new turn's lease, is
    /// forgotten, or after as long as a grant is kept; the same message
    /// handed again keeps it. A limit the runner reads as the other kind
    /// (its reset nearer by then) is the same failure.
    #[tokio::test]
    async fn an_early_report_is_sent_again_and_never_stands_for_a_later_turns() {
        let leased = || leased_answer("ag-1", "ya29.one", NOW + HOUR);
        let ok = || (200, json!({ "ok": true }));
        let router = Router::start(vec![leased(), (500, json!({ "error": "busy" })), ok()]).await;
        let grants = router.grants(None, None);
        grants.with_feedback_backoff(vec![Duration::from_millis(50)]);
        let n = node();
        let one = bound("ag-1", "ya29.one");
        let early = |now| told_early(&grants, THREAD, &n, &one, BANNER, now);
        let waiting = || lock(&grants.early_reported).len();
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        assert!(early(NOW));
        assert!(!early(NOW), "one on its way already");
        told_at_least(&router, 2).await;
        let usual = NOW + crate::grant_broker::FEEDBACK_WITHIN.as_millis() as Millis + RECENT_FAILURE_MS;
        assert!(lock(&grants.recent_failed)[&(LeaseSource::Env, "ag-1".to_owned())] > usual, "left out until it could be in");

        // The runner takes it up, reading a passing limit by then.
        let failure = TurnFailure { message: Some("m1"), grant: Some(&one), ..untagged(THREAD, &n, "antigravity", "429 Too Many Requests") };
        grants.report_failed_turn_with(failure).expect("a leased failure").done.await.unwrap();
        assert_eq!((waiting(), feedback_told(&router).len()), (0, 2), "no second report");

        // Never taken up: the same message handed again keeps it, a new
        // turn's lease lets it go.
        let later = NOW + 10 * 60_000;
        router.answer(vec![leased(), ok()]);
        lock(&grants.recent_failed).clear();
        lock(&grants.failed).clear();
        granted_on_lease(&grants, &n, turn(THREAD, "m2"), later).await;
        assert!(early(later));
        told_at_least(&router, 3).await;
        lock(&grants.recent_failed).clear();
        router.answer(vec![leased(), ok()]);
        granted_on_lease(&grants, &n, turn(THREAD, "m2"), later + 1_000).await;
        assert_eq!(waiting(), 1, "the same turn: its end is still to be taken up");
        granted_on_lease(&grants, &n, turn(OTHER, "o1"), later + 1_000).await;
        assert_eq!(waiting(), 1, "another thread's");
        granted_on_lease(&grants, &n, turn(THREAD, "m3"), later + 1_000).await;
        assert_eq!(waiting(), 0, "a new turn");
        assert!(early(later + 2_000), "told as its own");
        told_at_least(&router, 4).await;

        // The thread is forgotten.
        grants.forget_thread(THREAD);
        assert_eq!(waiting(), 0);
        assert!(early(later + 3_000));
        // Or it is long past.
        grants.keep_up(None, &Routing::default(), &[], later + 3_000 + KEEP_AFTER_TURN_MS + 1).await;
        assert_eq!(waiting(), 0);
    }

    /// How far the early report of `kind` of `THREAD`'s failure on `grant`
    /// has come.
    fn early_state(grants: &Grants, grant: &TurnGrant, kind: FeedbackKind) -> Option<Delivery> {
        lock(&grants.early_reported).get(&(THREAD.to_owned(), grant.token_digest.clone(), kind)).map(EarlyReport::delivery)
    }

    /// Waits (a few seconds at most) until that early report is `state`.
    async fn early_comes_to(grants: &Grants, grant: &TurnGrant, kind: FeedbackKind, state: Delivery) {
        let until = tokio::time::Instant::now() + Duration::from_secs(5);
        while early_state(grants, grant, kind) != Some(state) {
            assert!(tokio::time::Instant::now() < until, "{:?}, not {state:?}", early_state(grants, grant, kind));
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// Until when an account that failed at `at` is left out of every
    /// thread's leases, its report not sent again.
    fn left_out_from(at: Millis) -> Millis {
        at + crate::grant_broker::FEEDBACK_WITHIN.as_millis() as Millis + RECENT_FAILURE_MS
    }

    /// A ban is told as `rate_limited` too, but is never the passing limit
    /// told early on the same thread and token: read off the wire or by the
    /// runner, it is told as its own, with a ban's day. Nor does a ban told
    /// early stand for a passing limit.
    #[tokio::test]
    async fn an_early_limit_never_stands_for_a_ban_on_the_same_token() {
        const PASSING: &str = "429 Too Many Requests";
        let kind = |error: &str| FeedbackKind::of(&crate::grant_broker::outcome_of(error).unwrap());
        for ban in ["403 PERMISSION_DENIED: TOS_VIOLATION", crate::grant_broker::tests::TOS_NOTICE_LIVE] {
            for (first, then) in [(PASSING, ban), (ban, PASSING)] {
                for early in EARLY_THEN_RUNNER {
                    let what = format!("{first:?} then {then:?}, early: {early}");
                    let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (200, json!({ "ok": true }))]).await;
                    let grants = router.grants(None, None);
                    let n = node();
                    let one = bound("ag-1", "ya29.one");
                    granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
                    assert!(told_early(&grants, THREAD, &n, &one, first, NOW), "{what}");
                    early_comes_to(&grants, &one, kind(first), Delivery::Settled).await;
                    if early {
                        assert!(told_early(&grants, THREAD, &n, &one, then, NOW + 1_000), "{what}: told as its own");
                    }
                    let failure = TurnFailure { message: Some("m1"), now: NOW + 2_000, grant: Some(&one), ..untagged(THREAD, &n, "antigravity", then) };
                    let reported = grants.report_failed_turn_with(failure).expect("reported");
                    assert_eq!(reported.banned, then == ban, "{what}");
                    reported.done.await.unwrap();
                    let told = feedback_told(&router);
                    assert_eq!(told.len(), 2, "{what}: {told:?}");
                    let bans = told.iter().filter(|t| t.body["retry_after_secs"] == json!(crate::grant_broker::BANNED_FOR_SECS)).count();
                    assert!(bans == 1 && told.iter().all(|t| t.body["outcome"] == "rate_limited"), "{what}: {told:?}");
                    assert_eq!((early_state(&grants, &one, kind(first)), early_state(&grants, &one, kind(then))), (Some(Delivery::Settled), None), "{what}: only its own is taken up");
                }
            }
        }
    }

    /// Only a quota run out stands for another kind, the passing limit it is
    /// read as later: never a passing limit for a quota.
    #[test]
    fn an_early_report_is_taken_up_only_by_its_own_kind_or_a_weaker_limit() {
        use FeedbackKind::{Banned, InvalidArgument, QuotaExhausted, RateLimited, Unauthorized, ValidationRequired};
        let kinds = [
            (RateLimited, "429 Too Many Requests"),
            (QuotaExhausted, BANNER),
            (Banned, "403 TOS_VIOLATION"),
            (Unauthorized, "HTTP 401 Unauthorized"),
            (ValidationRequired, VERIFY_RAW),
        ];
        for told in [RateLimited, QuotaExhausted, Banned, Unauthorized, ValidationRequired, InvalidArgument] {
            for (kind, error) in kinds {
                let grants = Grants::default();
                let (_done, done_rx) = tokio::sync::watch::channel(Delivery::Settled);
                lock(&grants.early_reported).insert((THREAD.to_owned(), "digest".to_owned(), told), EarlyReport { at: NOW, done_rx });
                let outcome = crate::grant_broker::outcome_of(error).unwrap();
                assert_eq!(FeedbackKind::of(&outcome), kind, "{error}");
                let same = told == kind || (told, kind) == (QuotaExhausted, RateLimited);
                assert_eq!(grants.take_early(THREAD, "digest", &outcome).is_some(), same, "{told:?} told, {kind:?} read");
            }
        }
    }

    /// A limit told early as both kinds: a passing one the broker never took
    /// never hides the quota's, which the runner takes up with no second
    /// report. A quota the broker never took is never hidden by the passing
    /// one: nothing is taken up, and it is told anew. A report whose sending ended without saying how was never taken; one
    /// settled stands, its sender gone as it always is by then.
    #[test]
    fn a_limit_told_as_both_kinds_is_taken_up_by_the_one_that_stands() {
        use FeedbackKind::{QuotaExhausted, RateLimited};
        for (error, own, other, falls_through) in [(BANNER, QuotaExhausted, RateLimited, false), ("429 Too Many Requests", RateLimited, QuotaExhausted, true)] {
            let outcome = crate::grant_broker::outcome_of(error).unwrap();
            for (own_told, other_told, sender_gone, taken, left) in [
                (Delivery::Exhausted, Some(Delivery::Settled), false, Some(Delivery::Settled), 0),
                (Delivery::Exhausted, Some(Delivery::Retrying), false, Some(Delivery::Retrying), 0),
                (Delivery::Exhausted, Some(Delivery::Settled), true, Some(Delivery::Settled), 0),
                (Delivery::Exhausted, Some(Delivery::Exhausted), false, None, 0),
                (Delivery::Exhausted, None, false, None, 0),
                (Delivery::Settled, Some(Delivery::Settled), false, Some(Delivery::Settled), 1),
                (Delivery::Retrying, Some(Delivery::Settled), false, Some(Delivery::Retrying), 1),
                (Delivery::Sending, None, true, None, 0),
                (Delivery::Retrying, None, true, None, 0),
                (Delivery::Settled, None, true, Some(Delivery::Settled), 0),
            ] {
                // Where the other says less, it is neither taken nor let go.
                let (taken, left) = if own_told == Delivery::Exhausted && !falls_through { (None, usize::from(other_told.is_some())) } else { (taken, left) };
                let what = format!("{own:?} {own_told:?}, {other:?} {other_told:?}, sender gone: {sender_gone}");
                let grants = Grants::default();
                let mut senders = Vec::new();
                for (kind, told) in [(own, Some(own_told)), (other, other_told)] {
                    let Some(told) = told else { continue };
                    let (done, done_rx) = tokio::sync::watch::channel(told);
                    if !sender_gone {
                        senders.push(done);
                    }
                    lock(&grants.early_reported).insert((THREAD.to_owned(), "digest".to_owned(), kind), EarlyReport { at: NOW, done_rx });
                }
                assert_eq!(grants.take_early(THREAD, "digest", &outcome).map(|early| early.delivery()), taken, "{what}");
                assert_eq!(lock(&grants.early_reported).len(), left, "{what}");
            }
        }
    }

    /// A quota told early that the broker never took, with a passing limit it
    /// did take on the same token: the runner tells the quota anew, so the
    /// broker learns of it.
    #[tokio::test]
    async fn a_quota_the_broker_never_took_is_told_anew_past_a_passing_limit_it_did() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        let n = node();
        let one = bound("ag-1", "ya29.one");
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        for (kind, told) in [(FeedbackKind::QuotaExhausted, Delivery::Exhausted), (FeedbackKind::RateLimited, Delivery::Settled)] {
            let (_, done_rx) = tokio::sync::watch::channel(told);
            lock(&grants.early_reported).insert((THREAD.to_owned(), one.token_digest.clone(), kind), EarlyReport { at: NOW, done_rx });
        }
        let failure = TurnFailure { message: Some("m1"), now: NOW + 1_000, grant: Some(&one), ..untagged(THREAD, &n, "antigravity", BANNER) };
        grants.report_failed_turn_with(failure).expect("reported").done.await.unwrap();
        let told = feedback_told(&router);
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!(told[0].body["outcome"], "quota_exhausted");
    }

    /// The same failure read off the wire twice at once is told once: the
    /// second call finds the first's place taken though its report is yet to
    /// be sent, and neither waits on the other.
    #[tokio::test]
    async fn an_early_report_met_twice_at_once_is_told_once() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        let n = node();
        let one = bound("ag-1", "ya29.one");
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        let runtime = tokio::runtime::Handle::current();
        let (said, told) = std::sync::mpsc::channel();
        std::thread::scope(|calls| {
            // Held: a call that is to send stops short of sending, as it reads
            // the model its thread was handed.
            let held = lock(&grants.leases);
            for _ in 0..2 {
                let (said, grants, n, one, runtime) = (said.clone(), &grants, &n, &one, runtime.clone());
                calls.spawn(move || {
                    let _in = runtime.enter();
                    said.send(told_early(grants, THREAD, n, one, BANNER, NOW)).unwrap();
                });
            }
            assert_eq!(told.recv_timeout(Duration::from_secs(30)), Ok(false), "one finds it told, the other yet to send");
            drop(held);
            assert_eq!(told.recv_timeout(Duration::from_secs(30)), Ok(true), "the other sends it");
        });
        early_comes_to(&grants, &one, FeedbackKind::QuotaExhausted, Delivery::Settled).await;
        assert_eq!(feedback_told(&router).len(), 1, "once");
    }

    /// An early report whose sending ended without saying how is told anew,
    /// read off the wire again or by the runner.
    #[tokio::test]
    async fn an_early_report_nobody_sends_any_more_is_told_anew() {
        for early in EARLY_THEN_RUNNER {
            let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (200, json!({ "ok": true }))]).await;
            let grants = router.grants(None, None);
            let n = node();
            let one = bound("ag-1", "ya29.one");
            granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
            let (done, done_rx) = tokio::sync::watch::channel(Delivery::Sending);
            drop(done);
            lock(&grants.early_reported).insert((THREAD.to_owned(), one.token_digest.clone(), FeedbackKind::QuotaExhausted), EarlyReport { at: NOW, done_rx });
            if early {
                assert!(told_early(&grants, THREAD, &n, &one, BANNER, NOW + 1_000), "told anew");
            }
            let failure = TurnFailure { message: Some("m1"), now: NOW + 2_000, grant: Some(&one), ..untagged(THREAD, &n, "antigravity", BANNER) };
            grants.report_failed_turn_with(failure).expect("reported").done.await.unwrap();
            assert_eq!(feedback_told(&router).len(), 1, "early: {early}: once");
            assert!(lock(&grants.early_reported).is_empty(), "taken up");
        }
    }

    /// The runner taking up, a minute late, what was told early leaves the
    /// moment the lease was spoiled as it first was: the upkeep's grace is
    /// not started again.
    #[tokio::test]
    async fn a_lease_spoiled_again_keeps_when_it_first_was() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        let n = node();
        let one = bound("ag-1", "ya29.one");
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        assert!(told_early(&grants, THREAD, &n, &one, BANNER, NOW));
        assert_eq!(leased_of(&grants, &n).spoiled_at, Some(NOW));
        let late = NOW + 57_000;
        let failure = TurnFailure { message: Some("m1"), now: late, grant: Some(&one), ..untagged(THREAD, &n, "antigravity", BANNER) };
        grants.report_failed_turn_with(failure).expect("reported").done.await.unwrap();
        let leased = leased_of(&grants, &n);
        assert_eq!((leased.spoiled, leased.spoiled_at), (true, Some(NOW)));
        assert!(spoiled_due(&leased, NOW, late), "the upkeep may lease it again at once");
        // Spoiled at a moment not known: known from now on. Another token
        // spoils nothing.
        let edit = |edit: &dyn Fn(&mut Leased)| edit(lock(&grants.out).get_mut(&(n.clone(), "antigravity".to_owned())).unwrap().leased.as_mut().unwrap());
        edit(&|leased| leased.spoiled_at = None);
        grants.spoil_held(&n, &leased.lease, late);
        assert_eq!(leased_of(&grants, &n).spoiled_at, Some(late));
        edit(&|leased| (leased.spoiled, leased.spoiled_at) = (false, None));
        grants.spoil_held(&n, &crate::grant_broker::tests::lease("ag-1", "ya29.other", NOW + HOUR), late);
        assert_eq!((leased_of(&grants, &n).spoiled, leased_of(&grants, &n).spoiled_at), (false, None));
    }

    /// The same failure read off the wire again before the runner took up
    /// the first is told no second time, but the token its node was handed
    /// again meanwhile is let go afresh, and its account left out afresh (a
    /// refused token's never is).
    #[tokio::test]
    async fn an_early_report_met_again_lets_go_of_the_lease_with_no_second_report() {
        for (error, kind, left_out) in [(BANNER, FeedbackKind::QuotaExhausted, true), ("HTTP 401 Unauthorized", FeedbackKind::Unauthorized, false)] {
            let leased = || leased_answer("ag-1", "ya29.one", NOW + HOUR);
            let router = Router::start(vec![leased(), (200, json!({ "ok": true }))]).await;
            let grants = router.grants(None, None);
            let n = node();
            let one = bound("ag-1", "ya29.one");
            let recent = || lock(&grants.recent_failed).get(&(LeaseSource::Env, "ag-1".to_owned())).copied();
            granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
            assert!(told_early(&grants, THREAD, &n, &one, error, NOW), "{error}");
            early_comes_to(&grants, &one, kind, Delivery::Settled).await;
            assert_eq!(recent(), left_out.then(|| left_out_from(NOW)), "{error}");

            // The same turn handed its lease again: the broker gives the
            // very token back.
            let later = NOW + 5 * 60_000;
            lock(&grants.recent_failed).clear();
            router.answer(vec![leased(), (200, json!({ "ok": true }))]);
            granted_on_lease(&grants, &n, turn(THREAD, "m1"), later).await;
            assert_eq!(spoiled_out(&grants, &n), Some(("ag-1".to_owned(), "ya29.one".to_owned(), false)), "{error}: leased anew");

            assert!(!told_early(&grants, THREAD, &n, &one, error, later + 1_000), "{error}: told already");
            assert_eq!(leased_of(&grants, &n).spoiled_at, Some(later + 1_000), "{error}: let go afresh");
            assert_eq!(recent(), left_out.then(|| left_out_from(later + 1_000)), "{error}: left out afresh");
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert_eq!(feedback_told(&router).len(), 1, "{error}: once");
        }
    }

    /// So is one met again while the first is still on its way, or waits to be
    /// sent again.
    #[tokio::test]
    async fn an_early_report_still_being_sent_lets_go_of_the_lease_when_met_again() {
        // The first is held on its way until the end, however slow the machine.
        for (state, answer) in [(Delivery::Sending, (200, json!({ "__held": true }))), (Delivery::Retrying, (500, json!({})))] {
            let leased = || leased_answer("ag-1", "ya29.one", NOW + HOUR);
            let router = Router::start(vec![leased(), answer]).await;
            let grants = router.grants(None, None);
            let ample = Duration::from_secs(600);
            let broker = Broker::new(crate::grant_broker::BrokerSettings { url: router.url.clone(), key: None }, None).with_timeouts(ample, ample);
            lock(&grants.slot).env_fallback = Some(Arc::new(broker));
            grants.with_feedback_backoff(vec![Duration::from_secs(600)]);
            let n = node();
            let one = bound("ag-1", "ya29.one");
            granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
            assert!(told_early(&grants, THREAD, &n, &one, BANNER, NOW), "{state:?}");
            told_at_least(&router, 1).await;
            early_comes_to(&grants, &one, FeedbackKind::QuotaExhausted, state).await;

            let later = NOW + 5 * 60_000;
            lock(&grants.recent_failed).clear();
            router.answer(vec![leased()]);
            granted_on_lease(&grants, &n, turn(THREAD, "m1"), later).await;
            assert_eq!(spoiled_out(&grants, &n), Some(("ag-1".to_owned(), "ya29.one".to_owned(), false)), "{state:?}: leased anew");

            assert!(!told_early(&grants, THREAD, &n, &one, BANNER, later + 1_000), "{state:?}: told already");
            assert_eq!(early_state(&grants, &one, FeedbackKind::QuotaExhausted), Some(state), "still so");
            assert_eq!(leased_of(&grants, &n).spoiled_at, Some(later + 1_000), "{state:?}: let go afresh");
            assert_eq!(lock(&grants.recent_failed).get(&(LeaseSource::Env, "ag-1".to_owned())), Some(&left_out_from(later + 1_000)), "{state:?}: left out afresh");
            if state == Delivery::Sending {
                router.let_go();
                early_comes_to(&grants, &one, FeedbackKind::QuotaExhausted, Delivery::Settled).await;
            }
            assert_eq!(feedback_told(&router).len(), 1, "{state:?}: once");
        }
    }

    /// Met again on a node that was never handed the token, known only as
    /// another node's: the account is left out afresh, but neither node's
    /// lease is let go.
    #[tokio::test]
    async fn an_early_report_met_again_leaves_another_nodes_lease() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), leased_answer("ag-2", "ya29.two", NOW + HOUR), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        let (holder, n) = (node(), NodeId::parse("nod_01JD0000000000000000000002").unwrap());
        let one = bound("ag-1", "ya29.one");
        granted_on_lease(&grants, &holder, turn(OTHER, "o1"), NOW).await;
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        let leases = || (spoiled_out(&grants, &holder), spoiled_out(&grants, &n));
        let held = (Some(("ag-1".to_owned(), "ya29.one".to_owned(), false)), Some(("ag-2".to_owned(), "ya29.two".to_owned(), false)));
        assert_eq!(leases(), held);
        assert!(told_early(&grants, THREAD, &n, &one, BANNER, NOW));
        early_comes_to(&grants, &one, FeedbackKind::QuotaExhausted, Delivery::Settled).await;
        assert_eq!(leases(), held, "told");

        lock(&grants.recent_failed).clear();
        assert!(!told_early(&grants, THREAD, &n, &one, BANNER, NOW + 60_000), "told already");
        assert_eq!(leases(), held, "met again");
        assert_eq!(lock(&grants.recent_failed).get(&(LeaseSource::Env, "ag-1".to_owned())), Some(&left_out_from(NOW + 60_000)));
        assert_eq!(feedback_told(&router).len(), 1, "once");
    }

    /// An early report the broker never took, every try over, stands for
    /// nothing: the runner tells it anew, as does the same failure read off
    /// the wire again.
    #[tokio::test]
    async fn an_early_report_the_broker_never_took_is_told_anew() {
        for early_again in [false, true] {
            let busy = || (500, json!({ "error": "busy" }));
            let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), busy()]).await;
            let grants = router.grants(None, None);
            grants.with_feedback_backoff(vec![Duration::from_millis(10); 2]);
            let n = node();
            let one = bound("ag-1", "ya29.one");
            granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
            assert!(told_early(&grants, THREAD, &n, &one, BANNER, NOW));
            early_comes_to(&grants, &one, FeedbackKind::QuotaExhausted, Delivery::Exhausted).await;
            assert_eq!(feedback_told(&router).len(), 3, "every try");
            assert!(lock(&grants.feedback.pending).is_empty());

            lock(&grants.recent_failed).clear();
            router.answer(vec![(200, json!({ "ok": true }))]);
            if early_again {
                assert!(told_early(&grants, THREAD, &n, &one, BANNER, NOW + 1_000), "told anew");
                assert!(!told_early(&grants, THREAD, &n, &one, BANNER, NOW + 1_000), "once");
            }
            let failure = TurnFailure { message: Some("m1"), now: NOW + 2_000, grant: Some(&one), ..untagged(THREAD, &n, "antigravity", BANNER) };
            grants.report_failed_turn_with(failure).expect("reported").done.await.unwrap();
            let told = feedback_told(&router);
            assert_eq!(told.len(), 4, "early again: {early_again}: {told:?}");
            assert_eq!((told[3].body["account_id"].as_str(), told[3].body["outcome"].as_str()), (Some("ag-1"), Some("quota_exhausted")));
            assert_eq!(lock(&grants.recent_failed).get(&(LeaseSource::Env, "ag-1".to_owned())), Some(&left_out_from(if early_again { NOW + 1_000 } else { NOW + 2_000 })));
            assert!(lock(&grants.early_reported).is_empty(), "taken up");
        }
    }

    /// The runner taking up an early report still being sent again sends no
    /// other, and its turn never waits for the tries still to come.
    #[tokio::test]
    async fn a_report_being_sent_again_holds_no_turn_back() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (500, json!({ "error": "busy" }))]).await;
        let grants = router.grants(None, None);
        grants.with_feedback_backoff(vec![Duration::from_secs(600)]);
        let n = node();
        let one = bound("ag-1", "ya29.one");
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        assert!(told_early(&grants, THREAD, &n, &one, BANNER, NOW));
        early_comes_to(&grants, &one, FeedbackKind::QuotaExhausted, Delivery::Retrying).await;
        let failure = TurnFailure { message: Some("m1"), now: NOW + 1_000, grant: Some(&one), ..untagged(THREAD, &n, "antigravity", BANNER) };
        let reported = grants.report_failed_turn_with(failure).expect("reported");
        tokio::time::timeout(Duration::from_secs(5), reported.done).await.expect("done with its first try").unwrap();
        assert_eq!(feedback_told(&router).len(), 1, "no second report");
        assert_eq!(lock(&grants.feedback.pending).len(), 1, "still to be sent again");
    }

    /// How a report sent again ends: settled as the broker takes it or
    /// refuses it for good, as a later one says it all, or as its broker is
    /// no longer the hub's; exhausted once every try is over, or let go for
    /// newer ones.
    #[tokio::test]
    async fn a_report_sent_again_says_how_it_ended() {
        let slot = Arc::new(Mutex::new(BrokerSlot::default()));
        let report = |url: &str, seq: u64, source: LeaseSource| FeedbackReport {
            broker: Arc::new(Broker::new(crate::grant_broker::BrokerSettings { url: url.to_owned(), key: None }, None)),
            account_id: "ag-1".into(),
            access_token: "ya29.x".into(),
            model: None,
            session: "node:n".into(),
            outcome: "rate_limited",
            retry_after_secs: None,
            reason: "429".into(),
            source,
            kind: FeedbackKind::RateLimited,
            seq,
            quota: QuotaInfo::default(),
        };
        async fn ended(mut told: tokio::sync::watch::Receiver<Delivery>) -> Delivery {
            let state = tokio::time::timeout(Duration::from_secs(5), told.wait_for(|state| *state != Delivery::Retrying)).await.expect("it ended").expect("it said how");
            *state
        }
        let gone = LeaseSource::PillRouter { generation: 4 };
        for (what, status, source, acked, expected, sent) in [
            ("taken", 200, LeaseSource::Env, None, Delivery::Settled, 1),
            ("refused", 403, LeaseSource::Env, None, Delivery::Settled, 1),
            ("superseded", 200, LeaseSource::Env, Some(9), Delivery::Settled, 0),
            ("its broker gone", 200, gone, None, Delivery::Settled, 0),
            ("never taken", 503, LeaseSource::Env, None, Delivery::Exhausted, 2),
        ] {
            let router = Router::start(vec![(status, json!({}))]).await;
            let queue = Arc::new(FeedbackQueue::default());
            *lock(&queue.backoff) = Some(vec![Duration::from_millis(10); 2]);
            if let Some(seq) = acked {
                queue.ack(&report(&router.url, seq, source));
            }
            let (done, told) = tokio::sync::watch::channel(Delivery::Retrying);
            FeedbackQueue::send_again(queue.clone(), slot.clone(), report(&router.url, 1, source), Some(done));
            assert_eq!(ended(told).await, expected, "{what}");
            assert_eq!(router.took().len(), sent, "{what}");
            assert!(lock(&queue.pending).is_empty(), "{what}");
        }

        // Let go for newer ones, never sent.
        let router = Router::start(vec![(200, json!({}))]).await;
        let queue = Arc::new(FeedbackQueue::default());
        *lock(&queue.backoff) = Some(vec![Duration::from_millis(50)]);
        let told: Vec<_> = (1..=MOST_FEEDBACK_RETRIES as u64 + 1)
            .map(|seq| {
                let (done, told) = tokio::sync::watch::channel(Delivery::Retrying);
                FeedbackQueue::send_again(queue.clone(), slot.clone(), report(&router.url, seq, LeaseSource::Env), Some(done));
                told
            })
            .collect();
        let mut ends = Vec::new();
        for told in told {
            ends.push(ended(told).await);
        }
        assert_eq!(ends[0], Delivery::Exhausted, "the oldest");
        assert!(ends[1..].iter().all(|end| *end == Delivery::Settled), "{ends:?}");

        // Said at once as it is let go, never once its wait is over.
        let queue = Arc::new(FeedbackQueue::default());
        *lock(&queue.backoff) = Some(vec![Duration::from_secs(600)]);
        let told: Vec<_> = (1..=MOST_FEEDBACK_RETRIES as u64 + 1)
            .map(|seq| {
                let (done, told) = tokio::sync::watch::channel(Delivery::Retrying);
                FeedbackQueue::send_again(queue.clone(), slot.clone(), report(&router.url, seq, LeaseSource::Env), Some(done));
                told
            })
            .collect();
        assert_eq!(ended(told[0].clone()).await, Delivery::Exhausted, "the oldest");
        assert!(told[1..].iter().all(|told| *told.borrow() == Delivery::Retrying), "the others still wait");
    }

    /// Early reports the runner never takes up are bounded: past
    /// [`LEDGER_MOST`], the oldest goes and the newest is kept.
    #[tokio::test]
    async fn early_reports_are_bounded_and_the_oldest_goes_first() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        let n = node();
        let one = bound("ag-1", "ya29.one");
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        let key = |k: usize| (format!("thr-{k}"), one.token_digest.clone(), FeedbackKind::QuotaExhausted);
        let (_done, done_rx) = tokio::sync::watch::channel(Delivery::Settled);
        // The oldest is neither the first nor the last put in.
        let at = |k: usize| NOW + if k == 7 { 0 } else { 1 + k as Millis };
        for k in 0..LEDGER_MOST {
            lock(&grants.early_reported).insert(key(k), EarlyReport { at: at(k), done_rx: done_rx.clone() });
        }
        let after = NOW + 10_000;
        assert!(told_early(&grants, THREAD, &n, &one, BANNER, after));
        {
            let early = lock(&grants.early_reported);
            assert_eq!(early.len(), LEDGER_MOST);
            assert!(!early.contains_key(&key(7)), "the oldest goes");
            assert!((0..LEDGER_MOST).filter(|k| *k != 7).all(|k| early.contains_key(&key(k))), "every other is kept");
            assert_eq!(early.get(&(THREAD.to_owned(), one.token_digest.clone(), FeedbackKind::QuotaExhausted)).map(|report| report.at), Some(after), "the newest is kept");
        }
        // And the next oldest after it.
        assert!(told_early(&grants, OTHER, &n, &one, BANNER, after + 1));
        let early = lock(&grants.early_reported);
        assert_eq!(early.len(), LEDGER_MOST);
        assert!(!early.contains_key(&key(0)) && early.contains_key(&key(1)));
    }

    // --- P1: limit-watch wake clears the turn's limited accounts ---------

    /// A thread's turn failed at a limit on every account it rotated
    /// through (`ag-a`..`ag-d`, `MOST_ROTATIONS` of them), on tokens the hub
    /// no longer holds, while its node now holds `ag-b`'s healthy lease.
    async fn limited_on_every_rotation(grants: &Grants, n: &NodeId) {
        granted_on_lease(grants, n, turn(OTHER, "o1"), NOW).await;
        for (k, account) in ["ag-a", "ag-b", "ag-c", "ag-d"].into_iter().enumerate() {
            let (message, grant) = (format!("m{k}"), bound(account, &format!("tok-old-{k}")));
            let reported = grants.report_failed_turn_with(TurnFailure { message: Some(&message), grant: Some(&grant), ..untagged(THREAD, n, "antigravity", LIMIT_A) }).expect("tried again");
            assert!(reported.rotate && !reported.banned, "rotation {k}");
        }
    }

    /// itm_01M9Q9STNRRZ24BHBQKCRAK3E0: a usage-limit watch that saw
    /// capacity again lets a held turn lease the accounts it was limited
    /// on. Before, the node's healthy lease on one of them was refused and
    /// the broker asked with every one left out, which it answers 429: the
    /// turn was held and woken again every 30s, for ever. Cleared, the node's
    /// lease is handed to it with no call to the broker, and its turn has
    /// every rotation again; the limit it stopped at is kept (Review 1
    /// P2-1), so finding no account after all still fails it as at a limit.
    #[tokio::test]
    async fn a_limit_watch_wake_lets_the_turn_lease_its_limited_accounts_again() {
        let router = Router::start(vec![leased_answer("ag-b", "tok-b", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let n = node();
        limited_on_every_rotation(&grants, &n).await;
        let at = NOW + 1_000;
        let stale = grants.lease_needed(&n, "antigravity", &Routing::default(), &[], &turn(THREAD, "m1"), at).expect("the node's lease refused");
        assert_eq!(stale.exclude_accounts, vec!["ag-a", "ag-b", "ag-c", "ag-d"], "every account it was limited on");
        assert!(stale.shared_exclusions.is_empty());
        let limit = grants.turn_limit(THREAD).expect("the limit it stopped at");

        assert_eq!(grants.clear_limited_for_wake(THREAD), 4, "every limited account let back in");
        let kept = lock(&grants.failed).get(THREAD).cloned().expect("kept for its limit");
        assert_eq!((kept.turn.as_deref(), kept.banned.len(), kept.limited.len(), kept.rotations), (Some("turn-1"), 0, 0, 0));
        assert_eq!(grants.turn_limit(THREAD), Some(limit), "the limit it stopped at is kept");
        assert_eq!(grants.lease_needed(&n, "antigravity", &Routing::default(), &[], &turn(THREAD, "m1"), at), None, "the node's healthy lease on `ag-b` is handed to it");
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-b".to_owned(), "tok-b".to_owned(), false)));
        assert_eq!(leases(&router).len(), 1, "the broker is never asked again");
        // Its turn has every rotation again.
        for k in 1..=MOST_ROTATIONS + 1 {
            let (message, grant) = (format!("again-{k}"), bound("ag-z", &format!("tok-again-{k}")));
            let reported = grants.report_failed_turn_with(TurnFailure { message: Some(&message), grant: Some(&grant), ..untagged(THREAD, &n, "antigravity", LIMIT_A) }).expect("tried again");
            assert_eq!(reported.rotate, k <= MOST_ROTATIONS, "rotation {k}");
        }
    }

    /// An account Google turned away stays left out of the turn's leases
    /// through a wake: only the limited ones are leased again. The node's
    /// healthy lease, on the banned account, is still refused, and a lease
    /// is asked for with it alone left out.
    #[tokio::test]
    async fn a_limit_watch_wake_keeps_the_turns_banned_accounts_left_out() {
        let router = Router::start(vec![leased_answer("ag-b", "tok-b", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let n = node();
        limited_on_every_rotation(&grants, &n).await;
        let tos = bound("ag-b", "tok-old-tos");
        let banned = grants.report_failed_turn_with(TurnFailure { message: Some("m-tos"), grant: Some(&tos), ..untagged(THREAD, &n, "antigravity", "403 PERMISSION_DENIED: TOS_VIOLATION") }).expect("reported");
        assert!(banned.banned);

        let limit = grants.turn_limit(THREAD).expect("the limit it stopped at");
        assert_eq!(grants.clear_limited_for_wake(THREAD), 3, "the limited accounts but the banned one");
        let kept = lock(&grants.failed).get(THREAD).cloned().expect("kept for its ban");
        assert_eq!((kept.turn.as_deref(), kept.banned.clone(), kept.limited.len(), kept.rotations), (Some("turn-1"), vec!["ag-b".to_owned()], 0, 0));
        assert_eq!(grants.turn_limit(THREAD), Some(limit), "the limit it stopped at is kept");
        let next = grants.lease_needed(&n, "antigravity", &Routing::default(), &[], &turn(THREAD, "m1"), NOW + 1_000).expect("the node's lease on the banned account is refused");
        assert_eq!(next.exclude_accounts, vec!["ag-b"], "the ban alone");
        // Another turn of the thread is not held to it.
        let later = TurnOf { turn: Some("turn-2"), ..turn(THREAD, "m2") };
        assert_eq!(grants.lease_needed(&n, "antigravity", &Routing::default(), &[], &later, NOW + 1_000), None);
    }

    /// A turn the record names no turn for (`None`, matched by any lease
    /// that names none either) is cleared alike; a thread with nothing
    /// kept is left be, as is every other thread's and the shared moment a
    /// just-failed account is left out of every thread's leases. One with
    /// neither a ban nor a limit left is forgotten.
    #[tokio::test]
    async fn a_limit_watch_wake_clears_a_turn_with_no_name_and_nothing_else() {
        let grants = Grants::default();
        assert_eq!(grants.clear_limited_for_wake(THREAD), 0);
        assert!(lock(&grants.failed).is_empty(), "nothing kept: a no-op");

        let limited = |turn: Option<&str>| Failed { turn: turn.map(str::to_owned), limited: vec!["ag-a".into()], rotations: 3, at: NOW, limit: Some(TurnLimit { reason: LIMIT_A.into(), at: NOW }), ..Failed::default() };
        lock(&grants.failed).insert(THREAD.to_owned(), limited(None));
        lock(&grants.failed).insert(OTHER.to_owned(), limited(Some("turn-9")));
        lock(&grants.recent_failed).insert((LeaseSource::Env, "ag-a".to_owned()), NOW + 30_000);
        let unnamed = TurnOf { turn: None, ..turn(THREAD, "m1") };
        assert_eq!(grants.excluded(&unnamed, LeaseSource::Env, NOW + 60_000).0, vec!["ag-a"], "a turn with no name matches the stale entry");

        assert_eq!(grants.clear_limited_for_wake(THREAD), 1);
        assert_eq!(lock(&grants.failed).get(THREAD).map(|f| (f.limited.len(), f.rotations, f.limit.is_some())), Some((0, 0, true)), "kept for its limit");
        assert!(grants.excluded(&unnamed, LeaseSource::Env, NOW + 60_000).0.is_empty());
        // Neither a ban nor a limit (a refused token alone): forgotten.
        lock(&grants.failed).insert(THREAD.to_owned(), Failed { limit: None, ..limited(None) });
        assert_eq!(grants.clear_limited_for_wake(THREAD), 1);
        assert!(lock(&grants.failed).get(THREAD).is_none(), "nothing left of it");
        assert_eq!(lock(&grants.failed).get(OTHER).map(|f| (f.limited.clone(), f.rotations)), Some((vec!["ag-a".to_owned()], 3)), "another thread's is left be");
        assert!(lock(&grants.recent_failed).contains_key(&(LeaseSource::Env, "ag-a".to_owned())), "the shared moment is left be");
    }

    // --- An account that does not offer the turn's model ---------------

    const NOT_OFFERED: &str = "harness protocol error: agent does not advertise requested model gemini-4-neon-high; available models: gemini-helium, gemini-4-hydrogen";

    /// The accounts that do not offer a turn's model, those it was limited
    /// on, those banned, and its tries.
    type Kept = (Vec<String>, Vec<String>, Vec<String>, u32);

    /// What is kept of `thread`'s failed turn.
    fn kept_of(grants: &Grants, thread: &str) -> Option<Kept> {
        lock(&grants.failed).get(thread).map(|f| (f.unadvertised_accounts.clone(), f.limited.clone(), f.banned.clone(), f.rotations))
    }

    /// itm_01MARJKEF6446M2YJA965PA7P1: a turn whose leased account does not
    /// offer its model, however the hub knows the lease it ran on: the
    /// node's lease is let go and the turn asks for the same model with that
    /// account left out, once. Nobody is told, and no other thread leaves
    /// the account out.
    #[tokio::test]
    async fn an_account_that_does_not_offer_the_model_is_left_out_of_that_turn_alone_and_never_reported() {
        let a = bound("ag-a", "tok-a");
        for (what, message, grant) in [("bound", Some("m1"), Some(&a)), ("handed", Some("m1"), None), ("untagged", None, None)] {
            let router = Router::start(vec![leased_answer("ag-a", "tok-a", NOW + HOUR), leased_answer("ag-b", "tok-b", NOW + HOUR)]).await;
            let grants = router.grants(None, None);
            let n = node();
            granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
            let failure = TurnFailure { message, grant, ..untagged(THREAD, &n, "antigravity", NOT_OFFERED) };
            let reported = grants.report_failed_turn_with(failure).expect(what);
            assert!(reported.rotate && !reported.banned, "{what}");
            reported.done.await.unwrap();
            assert_eq!(spoiled_out(&grants, &n), Some(("ag-a".to_owned(), "tok-a".to_owned(), true)), "{what}: the node's lease is let go");
            assert_eq!(kept_of(&grants, THREAD), Some((vec!["ag-a".to_owned()], vec![], vec![], 1)), "{what}");
            assert_eq!(grants.turn_limit(THREAD), None, "{what}: no limit to wait out");
            assert_eq!(grants.turn_unadvertised(THREAD).as_deref(), Some(NOT_OFFERED), "{what}");
            assert!(lock(&grants.recent_failed).is_empty(), "{what}: never out of every thread's leases");
            // A second end of it: nothing more, and no try more.
            assert!(grants.report_failed_turn_with(failure).is_none(), "{what}: once");
            assert_eq!(kept_of(&grants, THREAD).map(|kept| kept.3), Some(1), "{what}");
            // Another thread, and the thread's next turn, leave nothing out.
            for other in [turn(OTHER, "o1"), TurnOf { turn: Some("turn-2"), ..turn(THREAD, "m2") }] {
                let asked = grants.lease_needed(&n, "antigravity", &Routing::default(), &[], &other, NOW + 1_000).expect("the lease was let go");
                assert!(asked.exclude_accounts.is_empty(), "{what}: {asked:?}");
            }
            // The turn, tried again: the same model, on another account.
            let again = granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW + 1_000).await;
            assert_eq!(again.account, "pill-router:ag-b", "{what}");
            let asked = leases(&router);
            assert_eq!(asked.len(), 2, "{what}");
            assert_eq!((&asked[1].body["exclude_accounts"], &asked[1].body["model"]), (&json!(["ag-a"]), &asked[0].body["model"]), "{what}");
            assert!(feedback_told(&router).is_empty(), "{what}: nobody is told");
        }
    }

    /// A lease the hub no longer knows, and one its node would not vouch for:
    /// the turn moves on, the node's lease left as it is. Only the account a
    /// node named is left out for good.
    #[tokio::test]
    async fn an_account_not_offering_the_model_on_an_unknown_or_unvouched_lease_leaves_the_nodes_lease_be() {
        let router = Router::start(vec![leased_answer("ag-a", "tok-a", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let n = node();
        says_its_grants(&grants, &n);
        for thread in [THREAD, OTHER] {
            granted_on_lease(&grants, &n, turn(thread, "m1"), NOW).await;
        }
        let gone = bound("ag-gone", "tok-gone");
        let unknown = grants.report_failed_turn_with(TurnFailure { message: Some("m1"), grant: Some(&gone), ..untagged(THREAD, &n, "antigravity", NOT_OFFERED) }).expect("moved on");
        assert!(unknown.rotate && !unknown.banned);
        unknown.done.await.unwrap();
        assert_eq!(kept_of(&grants, THREAD), Some((vec!["ag-gone".to_owned()], vec![], vec![], 1)));
        let unvouched = grants.report_failed_turn_with(TurnFailure { message: Some("m1"), ..untagged(OTHER, &n, "antigravity", NOT_OFFERED) }).expect("moved on");
        assert!(unvouched.rotate && !unvouched.banned);
        unvouched.done.await.unwrap();
        assert_eq!(kept_of(&grants, OTHER), Some((vec![], vec!["ag-a".to_owned()], vec![], 1)), "never for good: the hub cannot say it was that account");
        for thread in [THREAD, OTHER] {
            assert_eq!((grants.turn_limit(thread), grants.turn_unadvertised(thread).as_deref()), (None, Some(NOT_OFFERED)), "{thread}");
        }
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-a".to_owned(), "tok-a".to_owned(), false)), "the node's lease is left as it is");
        assert!(feedback_told(&router).is_empty() && lock(&grants.recent_failed).is_empty());
        // Let back in by a wake, with what it said kept.
        assert_eq!(grants.clear_limited_for_wake(OTHER), 1);
        assert_eq!(kept_of(&grants, OTHER), Some((vec![], vec![], vec![], 0)));
        assert_eq!(grants.turn_unadvertised(OTHER).as_deref(), Some(NOT_OFFERED));
    }

    /// The turn has [`MOST_ROTATIONS`] tries on other accounts, and every one
    /// that does not offer its model stays left out past them, and through
    /// its limits' watch waking it, which lets back only the limited one.
    #[tokio::test]
    async fn accounts_not_offering_the_model_stay_left_out_past_the_tries_and_through_a_wake() {
        let router = Router::start(vec![leased_answer("ag-z", "tok-z", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let n = node();
        let mut left_out = Vec::new();
        for k in 1..=MOST_ROTATIONS + 1 {
            let (message, account) = (format!("m{k}"), format!("ag-{k}"));
            let grant = bound(&account, &format!("tok-{k}"));
            let reported = grants.report_failed_turn_with(TurnFailure { message: Some(&message), grant: Some(&grant), ..untagged(THREAD, &n, "antigravity", NOT_OFFERED) }).expect("a leased failure");
            assert_eq!(reported.rotate, k <= MOST_ROTATIONS, "try {k}");
            left_out.push(account);
        }
        let excluded = |grants: &Grants| grants.excluded(&turn(THREAD, "m1"), LeaseSource::Env, NOW + 1_000);
        assert_eq!(excluded(&grants), (left_out.clone(), vec![]), "past its tries too");
        // Nothing limited: a wake lets nothing back in, and forgets nothing.
        assert_eq!(grants.clear_limited_for_wake(THREAD), 0);
        assert_eq!(excluded(&grants), (left_out.clone(), vec![]));
        // One limited beside them, and one of them limited too.
        for (message, account) in [("l1", "ag-limited"), ("l2", "ag-1")] {
            let grant = bound(account, "tok-limited");
            assert!(grants.report_failed_turn_with(TurnFailure { message: Some(message), grant: Some(&grant), ..untagged(THREAD, &n, "antigravity", LIMIT_A) }).expect("a leased failure").rotate);
        }
        assert_eq!(excluded(&grants).0, [left_out.clone(), vec!["ag-limited".to_owned()]].concat(), "each once");
        assert_eq!(grants.clear_limited_for_wake(THREAD), 1, "the limited one alone");
        assert_eq!(excluded(&grants).0, left_out);
        assert_eq!(grants.turn_limit(THREAD).map(|limit| limit.reason).as_deref(), Some(LIMIT_A));
        assert!(feedback_told(&router).is_empty());
    }

    /// No other account to lease: refused for good, naming the dead end.
    /// What the last account said is what the runner tells, as no limit.
    #[tokio::test]
    async fn no_account_left_that_offers_the_model_is_a_dead_end_and_no_limit() {
        let router = Router::start(vec![leased_answer("ag-a", "tok-a", NOW + HOUR), (503, json!({ "error": { "type": "no_eligible_account", "message": "no eligible account" } }))]).await;
        let grants = router.grants(None, None);
        let n = node();
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        grants.report_failed_turn(THREAD, Some("m1"), NOT_OFFERED, false, NOW).expect("a leased failure");
        let (none, _) = grants.for_turn(None, &n, "antigravity", &Routing::default(), &[], turn(THREAD, "m1"), NOW + 1_000).await;
        assert!(none.as_ref().is_err_and(|why| why.contains(EVERY_ACCOUNT_FAILED)), "{none:?}");
        assert_eq!((grants.turn_limit(THREAD), grants.turn_unadvertised(THREAD).as_deref()), (None, Some(NOT_OFFERED)));
        assert!(feedback_told(&router).is_empty());
    }

    /// What says nothing of the account moves no turn: one stopped, another
    /// harness's, the model listed at another effort or by its base name, or
    /// a session that listed none (B129). Read off the wire, before the
    /// runner takes it up, even the real one does nothing.
    #[tokio::test]
    async fn a_model_refused_for_any_other_reason_moves_no_turn() {
        let router = Router::start(vec![leased_answer("ag-a", "tok-a", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let n = node();
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        let a = bound("ag-a", "tok-a");
        let failure = TurnFailure { message: Some("m1"), grant: Some(&a), ..untagged(THREAD, &n, "antigravity", NOT_OFFERED) };
        for other in [
            TurnFailure { stopped: true, ..failure },
            TurnFailure { harness: Some("codex"), ..failure },
            TurnFailure { error: "harness protocol error: agent does not advertise requested model gemini-4-neon-high; available models: gemini-4-neon, gemini-helium", ..failure },
            TurnFailure { error: "harness protocol error: agent does not advertise requested model gemini-4-neon-high; available models: gemini-4-neon-low", ..failure },
            TurnFailure { error: "harness protocol error: agent does not advertise requested model gemini-4-neon-high: the session advertised no models", ..failure },
        ] {
            assert!(grants.report_failed_turn_with(other).is_none(), "{other:?}");
        }
        assert!(!told_early(&grants, THREAD, &n, &a, NOT_OFFERED, NOW));
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-a".to_owned(), "tok-a".to_owned(), false)));
        assert!(lock(&grants.failed).is_empty() && lock(&grants.recent_failed).is_empty() && lock(&grants.early_reported).is_empty());
        assert!(feedback_told(&router).is_empty());
        assert!(grants.report_failed_turn_with(failure).expect("then the real one").rotate);
    }

    /// The ledger is bounded, and lets go first the oldest leases no node
    /// holds any longer: a lease a node still holds stays known.
    #[tokio::test]
    async fn the_ledger_keeps_the_leases_nodes_hold() {
        let router = Router::start(vec![leased_answer("ag-held", "tok-held", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let n = node();
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        let held = TurnGrant::token_digest_of("tok-held");
        for k in 0..LEDGER_MOST + 8 {
            let lease = crate::grant_broker::tests::lease(&format!("ag-{k}"), &format!("tok-{k}"), NOW + HOUR);
            grants.note_in_ledger(LedgerEntry { lease, node: n.clone(), model: None, session: node_session(n.as_str()), source: LeaseSource::Env, fetched_at: NOW + 1 + k as Millis, expires_at: NOW + HOUR });
        }
        let ledger = lock(&grants.lease_ledger);
        assert_eq!(ledger.len(), LEDGER_MOST);
        assert!(ledger.contains_key(&(n.clone(), held)), "the oldest, but held: kept");
        assert!(!ledger.contains_key(&(n.clone(), TurnGrant::token_digest_of("tok-0"))), "the oldest not held: let go");
    }

    /// Two nodes were handed one token and one of them moved on: past the
    /// ledger's bound, the entry of the node still holding it is kept and
    /// that of the node that moved is let go, though the token is one.
    #[tokio::test]
    async fn the_ledger_keeps_a_shared_token_only_for_the_node_that_holds_it() {
        let shared = || leased_answer("ag-1", "tok-shared", NOW + HOUR);
        let router = Router::start(vec![shared(), shared(), leased_answer("ag-b", "tok-b", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let (a, b) = (node(), NodeId::parse("nod_01JD0000000000000000000002").unwrap());
        granted_on_lease(&grants, &a, turn(THREAD, "m1"), NOW).await;
        granted_on_lease(&grants, &b, turn(OTHER, "o1"), NOW + 1).await;
        granted_on_lease(&grants, &b, TurnOf { model: Some(FLASH), ..turn(OTHER, "o2") }, NOW + 2).await;
        assert_eq!(spoiled_out(&grants, &a).map(|(_, token, _)| token).as_deref(), Some("tok-shared"));
        assert_eq!(spoiled_out(&grants, &b).map(|(_, token, _)| token).as_deref(), Some("tok-b"));
        let key = |node: &NodeId, token: &str| (node.clone(), TurnGrant::token_digest_of(token));
        assert!([key(&a, "tok-shared"), key(&b, "tok-shared"), key(&b, "tok-b")].iter().all(|k| lock(&grants.lease_ledger).contains_key(k)));
        for k in 0..LEDGER_MOST + 8 {
            let lease = crate::grant_broker::tests::lease(&format!("ag-{k}"), &format!("tok-{k}"), NOW + HOUR);
            grants.note_in_ledger(LedgerEntry { lease, node: a.clone(), model: None, session: node_session(a.as_str()), source: LeaseSource::Env, fetched_at: NOW + 3 + k as Millis, expires_at: NOW + HOUR });
        }
        let ledger = lock(&grants.lease_ledger);
        assert_eq!(ledger.len(), LEDGER_MOST);
        assert!(ledger.contains_key(&key(&a, "tok-shared")), "A holds it still");
        assert!(ledger.contains_key(&key(&b, "tok-b")), "B's own");
        assert!(!ledger.contains_key(&key(&b, "tok-shared")), "B moved off it");
    }

    /// A lease the upkeep leased again ahead of its lapse is known by its
    /// token like any handed to a node: a turn that ran on it, ending after
    /// the node has moved on to the next one, is reported against it with
    /// its own token, and the node's lease now is left as it is.
    #[tokio::test]
    async fn a_lease_renewed_ahead_of_its_lapse_is_blamed_as_any() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let n = node();
        granted_on_lease(&grants, &n, turn(OTHER, "o1"), NOW).await;
        assert!(grants.node_up(&n, NOW).grant.is_some(), "connected");
        // Leased again ahead of its lapse: ag-2.
        router.answer(vec![leased_answer("ag-2", "ya29.two", NOW + 2 * HOUR)]);
        let near = NOW + HOUR - 5 * 60_000;
        assert!(!grants.keep_up(None, &Routing::default(), &[], near).await.is_empty(), "renewed");
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-2".to_owned(), "ya29.two".to_owned(), false)));
        // And again: the node moves on to ag-3.
        router.answer(vec![leased_answer("ag-3", "ya29.three", NOW + 3 * HOUR)]);
        let later = NOW + 2 * HOUR - 5 * 60_000;
        assert!(!grants.keep_up(None, &Routing::default(), &[], later).await.is_empty(), "renewed again");
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-3".to_owned(), "ya29.three".to_owned(), false)));
        // A turn that ran on ag-2 ends: blamed on ag-2, with ag-2's token.
        router.answer(vec![(200, json!({ "ok": true }))]);
        let two = bound("ag-2", "ya29.two");
        let reported = grants.report_failed_turn_with(TurnFailure { message: Some("m1"), grant: Some(&two), now: later + 1_000, ..untagged(THREAD, &n, "antigravity", LIMIT_A) }).expect("reported");
        assert!(reported.rotate);
        reported.done.await.unwrap();
        let told = feedback_told(&router);
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!((told[0].body["account_id"].as_str(), told[0].body["access_token"].as_str()), (Some("ag-2"), Some("ya29.two")));
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-3".to_owned(), "ya29.three".to_owned(), false)), "the node's lease now is left as it is");
    }

    /// pill-router answers 403 to a report (the token is no longer the
    /// account's lease): taken as final, never sent again, and the turn is
    /// still tried again at once. A report with no token is never sent. No
    /// raw token is ever said in what the hub logs or sends a node.
    #[tokio::test]
    async fn a_refused_report_is_final_and_no_token_is_ever_said() {
        let router = Router::start(vec![leased_answer("ag-a", "tok-a-secret", NOW + HOUR), (403, json!({ "error": { "message": "lease mismatch" } }))]).await;
        let grants = router.grants(None, None);
        grants.with_feedback_backoff(vec![Duration::from_millis(1), Duration::from_millis(1)]);
        let n = node();
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        let a = bound("ag-a", "tok-a-secret");
        let reported = grants.report_failed_turn_with(TurnFailure { message: Some("m1"), grant: Some(&a), ..untagged(THREAD, &n, "antigravity", LIMIT_A) }).expect("reported");
        assert!(reported.rotate);
        tokio::time::timeout(Duration::from_secs(5), reported.done).await.expect("done at once").unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        let told = feedback_told(&router);
        assert_eq!(told.len(), 1, "never sent again");
        assert_eq!(told[0].body["access_token"].as_str(), Some("tok-a-secret"), "the router matches the lease by its token");
        assert!(lock(&grants.feedback.pending).is_empty());

        let broker = grants.broker().unwrap();
        match broker.feedback("ag-a", "tok-a-secret", None, None, "quota_exhausted", None, "429 on tok-a-secret").await {
            Err(FeedbackError::Permanent(why)) => assert!(why.contains("403") && !why.contains("tok-a-secret"), "{why}"),
            other => panic!("403 is final: {other:?}"),
        }
        let before = router.took().len();
        for empty in ["", "   "] {
            assert!(matches!(broker.feedback("ag-a", empty, None, None, "rate_limited", None, "429").await, Err(FeedbackError::Permanent(_))));
        }
        assert_eq!(router.took().len(), before, "a report with no token is never sent");

        // What a node says of it carries a digest, never the token.
        let frame = serde_json::to_string(&pill_proto::wire::TurnMark::Ended { outcome: pill_proto::wire::TurnOutcome::Failed, error: Some(LIMIT_A.into()), how: None, grant: Some(a.clone()), prompt_persisted: false, turn_id: None }).unwrap();
        assert!(!frame.contains("tok-a-secret") && !format!("{a:?}").contains("tok-a-secret"), "{frame}");
        assert!(!format!("{:?}", lock(&grants.lease_ledger).values().collect::<Vec<_>>()).contains("tok-a-secret"));
    }

    fn sent(account: &str, version: u64) -> Sent {
        Sent { account: account.into(), version, last_turn: NOW, leased: None }
    }

    fn planned(plan: &RevokePlan) -> Vec<(String, String, u64, bool)> {
        plan.frames
            .iter()
            .map(|f| match f {
                HubFrame::Grant(g) => (g.harness.clone(), g.account.clone(), g.version, g.revoked),
                other => panic!("not a grant: {other:?}"),
            })
            .collect()
    }

    /// A sandbox about to sleep is planned a take-back of every grant out on
    /// it, one version past the one out, and of every other account harness
    /// at version 0 (a grant from before the hub last started), in the
    /// harnesses' order. Planning changes nothing: what is out stays out
    /// until the node is known to have taken them.
    #[test]
    fn a_planned_revoke_covers_every_account_harness_and_changes_nothing() {
        let grants = Grants::default();
        let other = NodeId::parse("nod_01JD0000000000000000000002").unwrap();
        {
            let mut out = grants.out.lock().unwrap();
            out.insert((node(), "codex".into()), sent("ChatGPT", 4));
            out.insert((node(), "claude-code".into()), sent("Claude Max", 1));
            out.insert((other.clone(), "claude-code".into()), sent("Claude Max", 2));
        }
        let plan = grants.plan_revoke_node(&node());
        assert_eq!(
            planned(&plan),
            vec![
                ("antigravity".into(), String::new(), 0, true),
                ("claude-code".into(), "Claude Max".into(), 2, true),
                ("codex".into(), "ChatGPT".into(), 5, true),
                // Codex Security shares Codex's ChatGPT sign-in, granted to
                // a home of its own: an account harness too.
                ("codex-security".into(), String::new(), 0, true),
                // Muse Code runs on the hub's minted key: an account harness too.
                ("muse".into(), String::new(), 0, true),
                // OpenCode signs in at the hub: an account harness too.
                ("opencode".into(), String::new(), 0, true),
            ]
        );
        assert_eq!(plan.harnesses_out(), vec!["claude-code", "codex"]);
        for harness in ["claude-code", "codex"] {
            assert!(grants.version_out(&node(), harness).is_some(), "{harness} stays out until confirmed");
        }
        assert!(lock(&grants.taken_back).is_empty(), "nothing is marked taken back yet");
        // A node with nothing out is planned the account harnesses alone.
        let none = Grants::default().plan_revoke_node(&node());
        assert!(none.harnesses_out().is_empty());
        assert_eq!(planned(&none).iter().map(|(h, a, v, r)| (h.as_str(), a.as_str(), *v, *r)).collect::<Vec<_>>(), vec![("antigravity", "", 0, true), ("claude-code", "", 0, true), ("codex", "", 0, true), ("codex-security", "", 0, true), ("muse", "", 0, true), ("opencode", "", 0, true)]);
    }

    /// Confirmed, what was out when planned is forgotten as out and every
    /// harness of the plan is marked taken back; a grant made again since
    /// it was planned (another version) stays out, and another node's is
    /// never touched.
    #[test]
    fn a_confirmed_revoke_forgets_only_what_was_out_when_planned() {
        let grants = Grants::default();
        let other = NodeId::parse("nod_01JD0000000000000000000002").unwrap();
        {
            let mut out = grants.out.lock().unwrap();
            grants.put_out(&mut out, (node(), "codex".into()), sent("ChatGPT", 4));
            grants.put_out(&mut out, (node(), "claude-code".into()), sent("Claude Max", 1));
            grants.put_out(&mut out, (other.clone(), "claude-code".into()), sent("Claude Max", 2));
        }
        let plan = grants.plan_revoke_node(&node());
        // Granted again between the plan and its confirmation.
        grants.out.lock().unwrap().insert((node(), "codex".into()), sent("ChatGPT", 9));
        grants.confirm_revoked(&node(), &plan);
        assert_eq!(grants.version_out(&node(), "claude-code"), None);
        assert_eq!(grants.version_out(&node(), "codex"), Some(9), "a grant made since stays out");
        assert_eq!(grants.version_out(&other, "claude-code"), Some(2), "another node's grant stays");
        let marked: Vec<String> = {
            let mut marked: Vec<String> = lock(&grants.taken_back).iter().filter(|(n, _)| *n == node()).map(|(_, h)| h.clone()).collect();
            marked.sort();
            marked
        };
        assert_eq!(marked, vec!["antigravity", "claude-code", "codex", "codex-security", "muse", "opencode"]);
        // As if never granted, but for the one still out and another node's.
        assert_eq!(*lock(&grants.granted), HashSet::from([(node(), "codex".to_owned()), (other.clone(), "claude-code".to_owned())]));
        assert!(!lock(&grants.taken_back).contains(&(other.clone(), "claude-code".to_owned())));
    }

    /// A node's Antigravity lease taken back is said so
    /// ([`Grants::lease_taken_back`]) until the node is welcomed again;
    /// another harness's, or another node's, never.
    #[test]
    fn a_lease_taken_back_is_said_so_until_its_node_is_welcomed_again() {
        let grants = Grants::default();
        let other = NodeId::parse("nod_01JD0000000000000000000002").unwrap();
        assert!(!grants.lease_taken_back(&node()));
        grants.take_back(&(node(), "codex".to_owned()), None);
        assert!(!grants.lease_taken_back(&node()), "another harness's");
        grants.take_back(&(node(), "antigravity".to_owned()), None);
        assert!(grants.lease_taken_back(&node()));
        assert!(!grants.lease_taken_back(&other), "another node's");
        grants.node_welcomed(&node(), "1.0.0");
        assert!(!grants.lease_taken_back(&node()), "welcomed again");
    }

    /// A turn handed the node between the plan and its confirmation may
    /// write a grant again at the same version (a reused lease, an account
    /// turn at the feed's version), after the node answered: that grant
    /// stays out, so the next revoke takes it back; one no turn used since
    /// is forgotten.
    #[test]
    fn a_confirmed_revoke_keeps_a_grant_a_turn_used_since_the_plan() {
        let grants = Grants::default();
        {
            let mut out = grants.out.lock().unwrap();
            out.insert((node(), "codex".into()), sent("ChatGPT", 4));
            out.insert((node(), "claude-code".into()), sent("Claude Max", 1));
        }
        let plan = grants.plan_revoke_node(&node());
        // Same version, used by a turn since.
        grants.out.lock().unwrap().get_mut(&(node(), "codex".into())).unwrap().last_turn = NOW + 1;
        grants.confirm_revoked(&node(), &plan);
        assert_eq!(grants.version_out(&node(), "codex"), Some(4), "a grant a turn used since stays out");
        assert_eq!(grants.version_out(&node(), "claude-code"), None);
        // The next revoke takes it back.
        let again = grants.plan_revoke_node(&node());
        assert_eq!(again.harnesses_out(), vec!["codex"]);
        grants.confirm_revoked(&node(), &again);
        assert_eq!(grants.version_out(&node(), "codex"), None);
    }

    /// A sandbox let go for good leaves nothing of it behind: what was out,
    /// what it was told was taken back, and that it was connected. Another
    /// node's are untouched.
    #[test]
    fn forget_node_drops_all_that_is_held_of_the_node_alone() {
        let grants = Grants::default();
        let other = NodeId::parse("nod_01JD0000000000000000000002").unwrap();
        {
            let mut out = grants.out.lock().unwrap();
            grants.put_out(&mut out, (node(), "claude-code".into()), sent("Claude Max", 1));
            grants.put_out(&mut out, (other.clone(), "claude-code".into()), sent("Claude Max", 2));
        }
        lock(&grants.taken_back).insert((node(), "codex".into()));
        lock(&grants.taken_back).insert((other.clone(), "codex".into()));
        grants.node_up(&node(), NOW);
        grants.node_up(&other, NOW);
        grants.forget_node(&node());
        assert_eq!(grants.version_out(&node(), "claude-code"), None);
        assert!(!lock(&grants.taken_back).iter().any(|(n, _)| *n == node()));
        assert!(!lock(&grants.connected).contains(&node()));
        assert_eq!(*lock(&grants.granted), HashSet::from([(other.clone(), "claude-code".to_owned())]));
        assert_eq!(grants.version_out(&other, "claude-code"), Some(2));
        assert!(lock(&grants.taken_back).contains(&(other.clone(), "codex".to_owned())));
        assert!(lock(&grants.connected).contains(&other));
        // Forgetting a node with nothing held is a no-op.
        grants.forget_node(&node());
    }

    /// #44174 residuals audit: a node is forgotten in one step as `out`
    /// guards it: while its marks are still to go (`taken_back`, held here),
    /// `out` is held too, so none reads it half forgotten.
    #[test]
    fn forget_node_holds_what_is_out_until_its_marks_are_gone_too() {
        let grants = Grants::default();
        {
            let mut out = lock(&grants.out);
            grants.put_out(&mut out, (node(), "claude-code".into()), sent("Claude Max", 1));
        }
        lock(&grants.taken_back).insert((node(), "codex".into()));
        let _ = grants.plan_revoke_node(&node());
        // Said once out of the scope: its thread ends only as the marks are
        // let go of.
        let held = std::thread::scope(|scope| {
            let marks = lock(&grants.taken_back);
            scope.spawn(|| grants.forget_node(&node()));
            let until = std::time::Instant::now() + Duration::from_secs(5);
            let mut looks = 0;
            while looks < 50 && std::time::Instant::now() < until {
                // Held for good, never caught between two steps.
                looks = if grants.out.try_lock().is_err() { looks + 1 } else { 0 };
                std::thread::sleep(Duration::from_millis(1));
            }
            drop(marks);
            looks == 50
        });
        assert!(held, "`out` let go of with the node's marks still there");
        assert_eq!(grants.held_of_node_for_tests(&node()), (Vec::new(), Vec::new(), false));
        assert!(!grants.revoking(&node()));
    }

    /// #44174 residuals audit: a take-back confirmed once its node was
    /// forgotten (a member's stop that went on without the thread's lock, as
    /// the thread's sandbox was let go) marks nothing: the link never comes
    /// back to have its marks cleared. Another node's is confirmed as ever.
    #[test]
    fn a_revoke_confirmed_after_its_node_was_forgotten_marks_nothing() {
        let grants = Grants::default();
        let other = NodeId::parse("nod_01JD0000000000000000000002").unwrap();
        for (n, version) in [(node(), 1), (other.clone(), 2)] {
            let mut out = lock(&grants.out);
            grants.put_out(&mut out, (n, "claude-code".into()), sent("Claude Max", version));
        }
        let (plan, others) = (grants.plan_revoke_node(&node()), grants.plan_revoke_node(&other));
        grants.forget_node(&node());
        grants.confirm_revoked(&node(), &plan);
        grants.revoke_ended(&node());
        assert_eq!(grants.held_of_node_for_tests(&node()), (Vec::new(), Vec::new(), false));
        assert!(!grants.revoking(&node()));

        grants.confirm_revoked(&other, &others);
        grants.revoke_ended(&other);
        let (out, taken_back, _) = grants.held_of_node_for_tests(&other);
        assert!(out.is_empty(), "{out:?}");
        assert!(taken_back.contains(&"claude-code".to_owned()), "{taken_back:?}");
    }

    /// The environment's broker is looked at for the usage reports it takes
    /// (`/v1/capabilities`, with the key it leases with): what a good look
    /// says is taken up, down as well as up; a look that failed (refused,
    /// unreachable) keeps the version last known.
    #[tokio::test]
    async fn the_env_brokers_capabilities_say_the_usage_it_takes() {
        use crate::grant_broker::BrokerSettings;
        use crate::pill_router::tests::{capabilities, stub};
        let said = |version: u32| {
            let mut caps = capabilities();
            caps["grant_feedback_usage"] = json!(version);
            serde_json::to_vec(&caps).unwrap()
        };
        let router = stub(vec![("/v1/capabilities|Bearer k-env", 200, "", said(1)), ("/v1/capabilities", 401, "", b"{}".to_vec())]).await;
        let env = |url: &str, key: &str| Arc::new(Broker::new(BrokerSettings { url: url.to_owned(), key: Some(key.to_owned()) }, None));
        let grants = Grants::with_antigravity_broker(Some(env(&router.url, "k-env")));
        assert_eq!(grants.look_at_env_broker().await, Some(1));
        assert!(grants.broker().unwrap().takes_usage());
        assert_eq!(router.seen().last().unwrap().authorization.as_deref(), Some("Bearer k-env"), "the key it leases with");
        // Refused (another key), or not reached: the last known stays.
        let refused = env(&router.url, "k-other");
        refused.set_feedback_usage_version(1);
        assert_eq!(refused.look_at_feedback_usage().await, 1);
        let gone = Grants::with_antigravity_broker(Some(env("http://127.0.0.1:1", "k-env")));
        gone.broker().unwrap().set_feedback_usage_version(2);
        assert_eq!(gone.look_at_env_broker().await, Some(2));
        // A good look that says none: none.
        let older = stub(vec![("/v1/capabilities", 200, "", said(0))]).await;
        let grants = Grants::with_antigravity_broker(Some(env(&older.url, "k-env")));
        grants.broker().unwrap().set_feedback_usage_version(1);
        assert_eq!(grants.look_at_env_broker().await, Some(0));
        assert!(!grants.broker().unwrap().takes_usage());
        // No broker in the environment: nothing looked at.
        assert_eq!(Grants::default().look_at_env_broker().await, None);
    }

    /// The upkeep looks at the environment's broker as it starts: one whose
    /// capabilities say usage reports is told them, with no look asked by
    /// hand.
    #[tokio::test]
    async fn the_upkeep_looks_at_the_env_broker() {
        use crate::grant_broker::BrokerSettings;
        use crate::pill_router::tests::{capabilities, stub};
        let mut caps = capabilities();
        caps["grant_feedback_usage"] = json!(1);
        let router = stub(vec![("/v1/capabilities", 200, "", serde_json::to_vec(&caps).unwrap())]).await;
        let dir = std::env::temp_dir().join(format!("pill-hub-grants-env-look-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(NOW));
        let path = dir.join("record.db");
        crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(16), tx.clone()).unwrap();
        let record = crate::record::Record::open(&path, transcripts.said().unwrap(), clock.clone(), tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let grants = Grants::with_antigravity_broker(Some(Arc::new(Broker::new(BrokerSettings { url: router.url.clone(), key: None }, None))));
        assert!(!grants.broker().unwrap().takes_usage());
        let upkeep = grants.clone().run(None, record, |_: &NodeId, _: &HubFrame| {}, clock);
        let looked = tokio::time::timeout(Duration::from_secs(10), async {
            while !grants.broker().unwrap().takes_usage() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
        upkeep.abort();
        assert!(looked.is_ok(), "the upkeep never looked at the environment's broker");
        assert!(router.seen().iter().any(|seen| seen.path == "/v1/capabilities"), "{:?}", router.seen());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The environment names a broker while the workspace's pill-router
    /// claims Antigravity: no leased account is made beside it. Once
    /// Antigravity is put back on its own account, the upkeep makes the
    /// leased account again at once, with no restart.
    #[tokio::test]
    async fn the_upkeep_brings_the_env_brokers_leased_account_back_once_pill_router_lets_antigravity_go() {
        use crate::grant_broker::BrokerSettings;
        let dir = std::env::temp_dir().join(format!("pill-hub-grants-env-back-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(NOW));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(16), tx.clone()).unwrap();
        let record = crate::record::Record::open(&path, transcripts.said().unwrap(), clock.clone(), tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let member = pill_proto::Actor::Member { member: owner };
        let send = |id: &str, name: &str, args: serde_json::Value| {
            let command: pill_proto::Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            let record = record.clone();
            let envelope = pill_proto::Envelope::new(id.to_owned(), member.clone(), command);
            async move { record.apply(envelope).await.unwrap() }
        };
        send("c1", "pill_router.connect", json!({ "url": "http://127.0.0.1:8317", "verify": false, "has_key": false })).await;
        send("c2", "harness.set_auth", json!({ "harness": "antigravity", "mode": "pill_router" })).await;
        let leased = |record: crate::record::Record| async move { record.read(|store| store.all::<Account>()).await.unwrap().into_iter().filter(|a| a.leased).count() };
        let grants = Grants::with_antigravity_broker(Some(Arc::new(Broker::new(BrokerSettings { url: "http://127.0.0.1:1".into(), key: None }, None))));
        assert!(grants.has_env_broker() && !Grants::new().has_env_broker());
        let upkeep = grants.clone().run(None, record.clone(), |_: &NodeId, _: &HubFrame| {}, clock);
        // The upkeep's first look: pill-router claims Antigravity.
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(leased(record.clone()).await, 0, "no leased account beside pill-router");
        send("c3", "harness.set_auth", json!({ "harness": "antigravity", "mode": "account" })).await;
        grants.sweep_now();
        let back = tokio::time::timeout(Duration::from_secs(10), async {
            while leased(record.clone()).await == 0 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
        upkeep.abort();
        assert!(back.is_ok(), "the leased account never came back");
        assert_eq!(leased(record.clone()).await, 1, "made once");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The environment's broker at the address of the workspace's
    /// pill-router (connected and on) takes up pill-router's good look at
    /// once, and is not looked at itself; a failed look of pill-router
    /// leaves its version as it was, and a pill-router elsewhere none of it.
    #[tokio::test]
    async fn the_env_broker_takes_up_the_same_routers_look() {
        use crate::grant_broker::BrokerSettings;
        let env = Arc::new(Broker::new(BrokerSettings { url: "http://127.0.0.1:1".into(), key: None }, None));
        let grants = Grants::with_antigravity_broker(Some(env.clone()));
        let status = |ok: bool, version: u32| Some(pill_proto::PillRouterStatus { ok, antigravity_broker: true, capabilities_endpoint: true, grant_feedback_usage: version, ..Default::default() });
        let mut pr = pill_proto::PillRouter { url: "http://127.0.0.1:1/".into(), enabled: true, has_key: false, status: status(true, 1), models: Default::default() };
        grants.reconfigure_pill_router(Some(&pr), None);
        assert_eq!(env.feedback_usage_version(), 1, "the same router's look, at once");
        // Not looked at (nothing answers there): pill-router's look stands.
        assert_eq!(grants.look_at_env_broker().await, Some(1));
        pr.status = status(false, 0);
        grants.feedback_usage_said(Some(&pr));
        assert_eq!(env.feedback_usage_version(), 1, "a failed look keeps the last known");
        pr.status = status(true, 0);
        grants.feedback_usage_said(Some(&pr));
        assert_eq!(env.feedback_usage_version(), 0);
        let elsewhere = pill_proto::PillRouter { url: "http://127.0.0.1:2".into(), status: status(true, 3), ..pr.clone() };
        grants.reconfigure_pill_router(Some(&elsewhere), None);
        assert_eq!(env.feedback_usage_version(), 0, "another router's look is not the environment's broker's");
        let off = pill_proto::PillRouter { enabled: false, status: status(true, 3), ..pr };
        grants.reconfigure_pill_router(Some(&off), None);
        assert_eq!(env.feedback_usage_version(), 0, "switched off: not taken up");
    }

    /// Two addresses are one router's but for case, spaces, a `/` at the
    /// end or a `/v1`.
    #[test]
    fn the_same_router_is_known_at_its_addresses() {
        assert!(same_router("http://127.0.0.1:8317", " http://127.0.0.1:8317/ "));
        assert!(same_router("http://127.0.0.1:8317/v1", "HTTP://127.0.0.1:8317"));
        assert!(!same_router("http://127.0.0.1:8317", "http://127.0.0.1:8318"));
        assert!(!same_router("https://router.example.com", "http://router.example.com"));
    }

    /// The environment's broker is looked at first at once, then once each
    /// five minutes; with none in the environment, never.
    #[test]
    fn the_env_broker_is_looked_at_every_five_minutes() {
        use crate::grant_broker::BrokerSettings;
        let start = tokio::time::Instant::now();
        assert!(!Grants::default().env_look_due(start));
        let grants = Grants::with_antigravity_broker(Some(Arc::new(Broker::new(BrokerSettings { url: "http://127.0.0.1:1".into(), key: None }, None))));
        assert!(grants.env_look_due(start));
        assert!(!grants.env_look_due(start + Duration::from_secs(60)));
        assert!(!grants.env_look_due(start + crate::pill_router::REFRESH_EVERY - Duration::from_millis(1)));
        assert!(grants.env_look_due(start + crate::pill_router::REFRESH_EVERY));
        assert!(!grants.env_look_due(start + crate::pill_router::REFRESH_EVERY + Duration::from_secs(1)));
    }

    /// B96 follow-up 9: Google refusing a turn's request with a passing
    /// `400 INVALID_ARGUMENT`, wherever in the turn (mid-turn, after tool
    /// calls, as every hit of the 2026-12-18 burst), is reported as
    /// `invalid_argument`, with the lease's model and session, once, and
    /// nothing else is done: the node's lease is kept, no account is left
    /// out, and the turn is not tried again on another account. A lease
    /// with no model, a turn its node began on its own with no grant said,
    /// and a grant the hub does not know report nothing. Limits and bans
    /// are as before.
    #[tokio::test]
    async fn an_invalid_argument_is_reported_with_its_model_and_session_and_nothing_else() {
        const REFUSED: &str = "Antigravity ended the turn on a provider error: Request contains an invalid argument.";
        let ok = (200, json!({ "ok": true }));
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), ok.clone()]).await;
        let grants = router.grants(None, None);
        let n = node();
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        let failure = TurnFailure { message: Some("m1"), now: NOW + 1_000, ..untagged(THREAD, &n, "antigravity", REFUSED) };

        // Reported, wherever in the turn it came, and the turn not tried
        // elsewhere.
        let reported = grants.report_failed_turn_with(failure).expect("reported");
        assert!(!reported.rotate && !reported.banned);
        reported.done.await.unwrap();
        let told = feedback_told(&router);
        assert_eq!(told.len(), 1, "{told:?}");
        let body = &told[0].body;
        assert_eq!((body["account_id"].as_str(), body["access_token"].as_str(), body["outcome"].as_str()), (Some("ag-1"), Some("ya29.one"), Some("invalid_argument")));
        // The thread's own session on its node, not the node's lease one.
        assert_eq!((body["model"].as_str(), body["session"].as_str()), (Some("gemini-4-neon-high"), Some(format!("node:{n}/{THREAD}").as_str())));
        assert!(body.get("retry_after_secs").is_none(), "{body}");
        // Nothing set aside here: the node's lease is kept, unspoiled, and
        // handed on with no call to the broker; no account is left out, and
        // the turn keeps no limit or tries.
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-1".to_owned(), "ya29.one".to_owned(), false)));
        assert!(lock(&grants.recent_failed).is_empty());
        assert!(lock(&grants.failed).get(THREAD).is_none());
        assert_eq!(grants.lease_needed(&n, "antigravity", &Routing::default(), &[], &turn(OTHER, "o1"), NOW + 2_000), None);
        assert_eq!(leases(&router).len(), 1);
        // Once: its end told again reports nothing more.
        assert!(grants.report_failed_turn_with(failure).is_none());

        // The grant its node says it ran on: reported
        // once; one the hub does not know is reported to nobody, and tried
        // nowhere else.
        granted_on_lease(&grants, &n, turn(THREAD, "m2"), NOW + 3_000).await;
        let one = bound("ag-1", "ya29.one");
        let bound_failure = TurnFailure { message: Some("m2"), now: NOW + 3_500, grant: Some(&one), ..untagged(THREAD, &n, "antigravity", REFUSED) };
        grants.report_failed_turn_with(bound_failure).expect("reported").done.await.unwrap();
        assert!(grants.report_failed_turn_with(bound_failure).is_none(), "once per message and token");
        let forged = bound("ag-9", "ya29.forged");
        assert!(grants.report_failed_turn_with(TurnFailure { message: Some("m3"), grant: Some(&forged), ..bound_failure }).is_none());
        // A turn its node began on its own, with no grant said: nothing (its
        // lease would be blamed by guess, and spoiled).
        assert!(grants.report_failed_turn_with(TurnFailure { ..untagged(THREAD, &n, "antigravity", REFUSED) }).is_none());
        let told = feedback_told(&router);
        assert_eq!(told.len(), 2, "{told:?}");
        assert!(told.iter().all(|t| t.body["outcome"] == "invalid_argument" && t.body["account_id"] == "ag-1"), "{told:?}");
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-1".to_owned(), "ya29.one".to_owned(), false)));
        assert!(lock(&grants.failed).get(THREAD).is_none());

        // A lease with no model: the router passes over such a report, so
        // none is sent.
        // (Then the next model's lease again, for the limit below.)
        router.answer(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), leased_answer("ag-1", "ya29.one", NOW + HOUR), ok]);
        // (The node says the grant each turn ran on since `m2`: so do these.)
        granted_on_lease(&grants, &n, TurnOf { model: None, ..turn(OTHER, "o2") }, NOW + 4_000).await;
        assert!(grants.report_failed_turn_with(TurnFailure { message: Some("o2"), now: NOW + 4_500, grant: Some(&one), ..untagged(OTHER, &n, "antigravity", REFUSED) }).is_none());
        assert_eq!(feedback_told(&router).len(), 2);

        // A limit is still a limit: the node's lease is
        // let go, the account left out, and the turn tried elsewhere.
        granted_on_lease(&grants, &n, turn(THREAD, "m4"), NOW + 5_000).await;
        let limited = grants.report_failed_turn_with(TurnFailure { message: Some("m4"), now: NOW + 5_500, grant: Some(&one), ..untagged(THREAD, &n, "antigravity", "429 Too Many Requests") }).expect("reported");
        assert!(limited.rotate && !limited.banned);
        limited.done.await.unwrap();
        assert_eq!(feedback_told(&router).last().unwrap().body["outcome"], "rate_limited");
        assert_eq!(spoiled_out(&grants, &n).map(|(_, _, spoiled)| spoiled), Some(true));
        assert!(lock(&grants.recent_failed).keys().any(|(_, account)| account == "ag-1"));
    }

    /// B96 follow-up 9 (Review 1, P2-1 and P2-2): the router hands one token
    /// to every session on an account, so each node's entry in the ledger
    /// keeps it as whichever model it was handed it for last. An `invalid_argument` report
    /// names the thread's own hand-out's model and node, and the thread's
    /// own session on it, never the ledger's: two threads, of two nodes and
    /// two models, sharing a token are told apart, each with its own model.
    /// Where the thread's hand-out is gone, the ledger is believed only for
    /// the turn's own node; another node's entry, or a hand-out for another
    /// node than the turn ran on, reports nothing.
    #[tokio::test]
    async fn an_invalid_argument_names_the_threads_own_model_node_and_session_never_the_ledgers() {
        const REFUSED: &str = "Antigravity ended the turn on a provider error: Request contains an invalid argument.";
        const THIRD: &str = "thr_01JD0000000000000000000003";
        const PRO: &str = "gemini-4-pro";
        let leased = || leased_answer("ag-1", "ya29.shared", NOW + HOUR);
        let router = Router::start(vec![leased(), leased(), leased(), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        let (a, b) = (node(), NodeId::parse("nod_01JD0000000000000000000002").unwrap());
        // Node A: THREAD on the high model; then THIRD on another model,
        // leased again on the same token (A's entry now says `PRO`); then
        // node B: OTHER on `PRO`, the same token (B's own entry, beside A's).
        let c = &NodeId::parse("nod_01JD0000000000000000000003").unwrap();
        granted_on_lease(&grants, &a, turn(THREAD, "m1"), NOW).await;
        granted_on_lease(&grants, &a, TurnOf { model: Some(PRO), ..turn(THIRD, "t1") }, NOW + 100).await;
        granted_on_lease(&grants, &b, TurnOf { model: Some(PRO), ..turn(OTHER, "o1") }, NOW + 200).await;
        let (a, b) = (&a, &b);
        assert_eq!(leases(&router).len(), 3);
        {
            let ledger = lock(&grants.lease_ledger);
            assert_eq!(ledger.len(), 2, "one for each node");
            for node in [a, b] {
                let entry = ledger.get(&(node.clone(), TurnGrant::token_digest_of("ya29.shared"))).expect("kept");
                assert_eq!((&entry.node, entry.model.as_deref(), entry.session.as_str()), (node, Some(PRO), node_session(node.as_str()).as_str()));
            }
        }
        let shared = bound("ag-1", "ya29.shared");
        fn refused<'a>(thread: &'a str, node: &'a NodeId, message: &'a str, grant: &'a TurnGrant) -> TurnFailure<'a> {
            TurnFailure { message: Some(message), grant: Some(grant), now: NOW + 1_000, ..untagged(thread, node, "antigravity", REFUSED) }
        }

        // THREAD on A: its own model and its own session on A, though the
        // ledger says `PRO` (another thread's model).
        grants.report_failed_turn_with(refused(THREAD, a, "m1", &shared)).expect("reported").done.await.unwrap();
        // OTHER on B: its own, too; a second session of the same account.
        grants.report_failed_turn_with(refused(OTHER, b, "o1", &shared)).expect("reported").done.await.unwrap();
        let told = feedback_told(&router);
        let said: Vec<(Option<&str>, Option<&str>)> = told.iter().map(|t| (t.body["model"].as_str(), t.body["session"].as_str())).collect();
        let (thread_session, other_session) = (format!("node:{a}/{THREAD}"), format!("node:{b}/{OTHER}"));
        assert_eq!(said, vec![(Some("gemini-4-neon-high"), Some(thread_session.as_str())), (Some(PRO), Some(other_session.as_str()))], "{told:?}");
        assert!(told.iter().all(|t| t.body["outcome"] == "invalid_argument" && t.body["account_id"] == "ag-1"), "{told:?}");

        // THREAD on C, never handed that token, its hand-out accounted for
        // already: the ledger alone says the token, and only as A's and B's.
        // Nothing is reported.
        assert!(grants.report_failed_turn_with(refused(THREAD, c, "m9", &shared)).is_none());
        // OTHER again on B, its hand-out gone too: the ledger is B's, its
        // own node, and is believed (B's model, OTHER's session on B).
        grants.report_failed_turn_with(refused(OTHER, b, "o9", &shared)).expect("reported").done.await.unwrap();
        // THIRD, handed its lease on A, says it ran on B: its hand-out is
        // not this turn's, and nothing is reported (the hand-out is spent).
        assert!(grants.report_failed_turn_with(refused(THIRD, b, "t1", &shared)).is_none());
        let told = feedback_told(&router);
        assert_eq!(told.len(), 3, "{told:?}");
        assert_eq!((told[2].body["model"].as_str(), told[2].body["session"].as_str()), (Some(PRO), Some(other_session.as_str())));
        // Nothing set aside on either node, nor any account left out.
        assert!(lock(&grants.recent_failed).is_empty());
        assert_eq!(spoiled_out(&grants, a).map(|(_, _, spoiled)| spoiled), Some(false));
        assert_eq!(spoiled_out(&grants, b).map(|(_, _, spoiled)| spoiled), Some(false));
    }

    /// B96 follow-up 9 (Review 2, m3): on the message-matched path (no
    /// grant said, the turn's message the one its thread was handed a lease
    /// for), a hand-out for another node than the turn ran on is not this
    /// turn's: nothing is reported, nothing is spoiled or left out, and the
    /// hand-out is spent. The same turn on its own node is reported, until
    /// the node says the grant each turn ran on: then one it said none for
    /// is never blamed on its hand-out.
    #[tokio::test]
    async fn a_message_matched_invalid_argument_on_another_node_than_handed_reports_nothing() {
        const REFUSED: &str = "Antigravity ended the turn on a provider error: Request contains an invalid argument.";
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        let (a, b) = (node(), NodeId::parse("nod_01JD0000000000000000000002").unwrap());
        granted_on_lease(&grants, &a, turn(THREAD, "m1"), NOW).await;
        let on = |node, message| TurnFailure { message: Some(message), now: NOW + 1_000, ..untagged(THREAD, node, "antigravity", REFUSED) };

        // Handed on A, said to have run on B: nothing, and the hand-out spent.
        assert!(grants.report_failed_turn_with(on(&b, "m1")).is_none());
        assert!(feedback_told(&router).is_empty());
        assert!(lock(&grants.leases).get(THREAD).is_none(), "the hand-out is spent");
        assert!(lock(&grants.recent_failed).is_empty());
        assert!(lock(&grants.failed).get(THREAD).is_none());
        assert_eq!(spoiled_out(&grants, &a).map(|(_, _, spoiled)| spoiled), Some(false));
        // Spent: the same message on A reports nothing either.
        assert!(grants.report_failed_turn_with(on(&a, "m1")).is_none());

        // Handed again on A, run on A: reported, the thread's own session on A.
        granted_on_lease(&grants, &a, turn(THREAD, "m2"), NOW + 2_000).await;
        grants.report_failed_turn_with(on(&a, "m2")).expect("reported").done.await.unwrap();
        let told = feedback_told(&router);
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!((told[0].body["outcome"].as_str(), told[0].body["model"].as_str(), told[0].body["session"].as_str()), (Some("invalid_argument"), Some("gemini-4-neon-high"), Some(format!("node:{a}/{THREAD}").as_str())));
        assert_eq!(spoiled_out(&grants, &a).map(|(_, _, spoiled)| spoiled), Some(false));

        // A node that says the grant each turn ran on, saying none for this
        // one, vouches for no account: its hand-out is never blamed.
        grants.note_turn_grant(&a, &bound("ag-1", "ya29.one"));
        granted_on_lease(&grants, &a, turn(THREAD, "m3"), NOW + 3_000).await;
        assert!(grants.report_failed_turn_with(on(&a, "m3")).is_none());
        assert_eq!(feedback_told(&router).len(), 1, "nothing more sent");
        assert!(lock(&grants.recent_failed).is_empty());
        assert_eq!(spoiled_out(&grants, &a).map(|(_, _, spoiled)| spoiled), Some(false));
    }

    /// B96 follow-up 9 (Review 1, M1 and M4): an `invalid_argument` report
    /// the router failed (503) is sent again, and leaves no account out
    /// meanwhile, unlike a limit. Another session's report of the same
    /// account, taken first, never stands for it: the router counts each
    /// session's own, so both reach it.
    #[tokio::test]
    async fn a_failed_invalid_argument_report_is_sent_again_leaves_nothing_out_and_is_never_superseded() {
        const REFUSED: &str = "Antigravity ended the turn on a provider error: Request contains an invalid argument.";
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), (503, json!({ "error": { "message": "busy" } })), (200, json!({ "ok": true }))]).await;
        let grants = router.grants(None, None);
        grants.with_feedback_backoff(vec![Duration::from_millis(300), Duration::from_millis(300), Duration::from_millis(300)]);
        let n = node();
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        granted_on_lease(&grants, &n, turn(OTHER, "o1"), NOW + 100).await;
        assert_eq!(leases(&router).len(), 1, "one lease for the node");
        let refused = |thread, message| TurnFailure { message: Some(message), now: NOW + 1_000, ..untagged(thread, &n, "antigravity", REFUSED) };

        // THREAD's report is answered 503: waiting to be sent again, and
        // the account left out of nothing meanwhile.
        let first = grants.report_failed_turn_with(refused(THREAD, "m1")).expect("reported");
        assert!(!first.rotate && !first.banned);
        first.done.await.unwrap();
        assert_eq!(feedback_told(&router).len(), 1);
        assert!(lock(&grants.recent_failed).is_empty(), "a refused request sets no account aside, even unsent");
        assert!(lock(&grants.failed).get(THREAD).is_none());
        assert_eq!(spoiled_out(&grants, &n).map(|(_, _, spoiled)| spoiled), Some(false));

        // OTHER's, of the same account and model, is taken at once: it does
        // not stand for THREAD's, which is still sent again.
        grants.report_failed_turn_with(refused(OTHER, "o1")).expect("reported").done.await.unwrap();
        told_at_least(&router, 3).await;
        let sessions: Vec<String> = feedback_told(&router).iter().map(|t| t.body["session"].as_str().unwrap_or_default().to_owned()).collect();
        let (thread_session, other_session) = (format!("node:{n}/{THREAD}"), format!("node:{n}/{OTHER}"));
        assert_eq!(sessions, vec![thread_session.clone(), other_session, thread_session]);
        assert!(lock(&grants.recent_failed).is_empty());
    }

    /// Grant feedback follow-up (B96 follow-up 9, M3): pill-router
    /// answering `invalid_argument` reports `locked: true` (the account
    /// paused for the model) needs nothing more of the hub. The node's
    /// lease, kept, is handed on with no call for [`CONFIRM_FOR_MS`] alone,
    /// then the runner's look asks the router to confirm it, and the router
    /// never leases a sticky session a paused pair: it leases another
    /// account, and the node's lease is swapped for it; with no other, it
    /// refuses, and the node's lease is never handed on again. So the
    /// node's next turn past the window never runs on the paused pair.
    #[tokio::test]
    async fn a_pause_the_router_answers_moves_the_node_off_the_pair_at_its_next_confirmation() {
        const REFUSED: &str = "Antigravity ended the turn on a provider error: Request contains an invalid argument.";
        let n = node();
        let paused = |router: &Router, grants: &Grants| {
            let refused = |thread, message| TurnFailure { message: Some(message), now: NOW + 1_000, ..untagged(thread, &n, "antigravity", REFUSED) };
            let (a, b) = (grants.report_failed_turn_with(refused(THREAD, "m1")).expect("reported"), grants.report_failed_turn_with(refused(OTHER, "o1")).expect("reported"));
            let router_took = router.took.clone();
            async move {
                a.done.await.unwrap();
                b.done.await.unwrap();
                let told = router_took.lock().unwrap().iter().filter(|t| t.path.ends_with("/feedback")).count();
                assert_eq!(told, 2);
            }
        };

        // Two sessions' reports: the router pauses (ag-1, model).
        let locked = (200, json!({ "ok": true, "locked": true }));
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), locked.clone()]).await;
        let grants = router.grants(None, None);
        let first = granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        granted_on_lease(&grants, &n, turn(OTHER, "o1"), NOW + 100).await;
        paused(&router, &grants).await;
        // Kept as it is, and handed on with no call within its window.
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-1".to_owned(), "ya29.one".to_owned(), false)));
        assert_eq!(grants.lease_needed(&n, "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), NOW + CONFIRM_FOR_MS), None);
        // Past it: confirmed first, for the paused model, on the node's
        // session (the one the router keeps sticky).
        let at = NOW + CONFIRM_FOR_MS + 1;
        let request = grants.lease_needed(&n, "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), at).expect("to be confirmed");
        assert!(request.confirm_only);
        assert_eq!((request.model.as_deref(), request.session.as_str()), (Some("gemini-4-neon-high"), format!("node:{n}").as_str()));
        assert!(request.exclude_accounts.is_empty(), "an invalid argument leaves no account out");
        // The router leases ag-2 instead: the node's lease is swapped.
        let result = asked(&router, &request, leased_answer("ag-2", "ya29.two", NOW + HOUR)).await;
        assert_eq!(grants.lease_taken(&n, &request, result, at), Ok(LeaseTaken::Leased));
        assert_ne!(grants.version_out(&n, "antigravity"), Some(first.version));
        let moved = granted_on_lease(&grants, &n, turn(THREAD, "m2"), at).await;
        assert_eq!(moved.account, "pill-router:ag-2");
        assert_eq!(leases(&router).len(), 2, "handed on with no call once swapped");
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-2".to_owned(), "ya29.two".to_owned(), false)));

        // The only account paused: the router refuses, and the turn is
        // refused, never run on the paused pair.
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR), locked]).await;
        let grants = router.grants(None, None);
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        granted_on_lease(&grants, &n, turn(OTHER, "o1"), NOW + 100).await;
        paused(&router, &grants).await;
        let request = grants.lease_needed(&n, "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), at).expect("to be confirmed");
        assert!(request.confirm_only);
        let none = (503, json!({ "error": { "type": "no_eligible_account", "message": "no Antigravity account is eligible for gemini-4-neon-high" }, "__retry_after": 600 }));
        let result = asked(&router, &request, none).await;
        assert!(result.as_ref().is_err_and(|err| !err.broker_transient()), "{result:?}");
        assert!(matches!(grants.lease_taken(&n, &request, result, at), Err(LeaseError::Retryable { broker_transient: false, .. })));
        assert!(grants.lease_needed(&n, "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), at).is_some_and(|r| !r.confirm_only), "refused, so leased anew");
        let (auth, _) = grants.for_turn(None, &n, "antigravity", &Routing::default(), &[], turn(THREAD, "m2"), at).await;
        assert!(auth.is_err(), "{auth:?}");
    }

    /// The node's last turn on its lease is stamped at `at`, as a turn
    /// handed it would.
    fn turned_at(grants: &Grants, node: &NodeId, at: Millis) {
        lock(&grants.out).get_mut(&(node.clone(), "antigravity".into())).expect("a lease out").last_turn = at;
    }

    fn leased_of(grants: &Grants, node: &NodeId) -> Leased {
        lock(&grants.out).get(&(node.clone(), "antigravity".into())).and_then(|sent| sent.leased.clone()).expect("a lease out")
    }

    fn renewed_grants(frames: &[(NodeId, HubFrame)], node: &NodeId) -> Vec<HarnessGrant> {
        frames.iter().filter_map(|(n, f)| match f { HubFrame::Grant(g) if n == node && !g.revoked => Some(g.clone()), _ => None }).collect()
    }

    /// #44174 fix 1: a turn failed on the node's own proxy refusing a lease
    /// that lapsed there before the hub's renewal came: the node's lease is
    /// spoiled, its confirmation and any wait on its renewal end, and the
    /// next turn (the one run again) is leased anew. No account is blamed,
    /// left out or reported to the broker. A node holding no lease: nothing.
    #[tokio::test]
    async fn a_lease_refused_as_lapsed_on_its_node_is_leased_anew() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let n = node();
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        grants.node_up(&n, NOW);
        lock(&grants.out).get_mut(&(n.clone(), "antigravity".into())).and_then(|sent| sent.leased.as_mut()).unwrap().renew_after = NOW + HOUR;
        assert!(grants.lease_needed(&n, "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), NOW + 1_000).is_none(), "confirmed: handed on as it is");

        grants.invalidate_expired_lease(&n, None, NOW + 1_000);
        let leased = leased_of(&grants, &n);
        assert!(leased.spoiled && leased.confirmed_until == 0 && leased.renew_after == 0, "{leased:?}");
        let again = grants.lease_needed(&n, "antigravity", &Routing::default(), &[], &turn(THREAD, "m2"), NOW + 1_000).expect("leased anew");
        assert!(!again.confirm_only && again.exclude_accounts.is_empty(), "no account left out: {again:?}");
        assert!(lock(&grants.recent_failed).is_empty(), "no account left out for any thread");
        assert!(router.took().iter().all(|t| !t.path.ends_with("/feedback")), "the broker is told nothing");

        // The run again is leased afresh: the broker refreshed the same
        // account, and the node holds it unspoiled.
        router.answer(vec![leased_answer("ag-1", "ya29.one-b", NOW + 2 * HOUR)]);
        let fresh = granted_on_lease(&grants, &n, turn(THREAD, "m2"), NOW + 2_000).await;
        assert_eq!(token_file(&fresh)["token"], "ya29.one-b");
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-1".to_owned(), "ya29.one-b".to_owned(), false)));

        // No lease out on another node: nothing, and nothing made.
        let other = NodeId::parse("nod_01JD0000000000000000000009").unwrap();
        grants.invalidate_expired_lease(&other, None, NOW);
        assert!(!grants.lease_out(&other));
    }

    /// #44174 fix 4: a spoiled lease is left to the next turn while one may
    /// be about to run (a turn on it a moment ago), but leased again by the
    /// upkeep once that moment has passed with no turn, or as it nears its
    /// lapse: background work or a turn run again never meets a lapsed one.
    #[tokio::test]
    async fn the_upkeep_leases_a_spoiled_lease_again_once_no_turn_is_about_to_run() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let n = node();
        let first = granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        grants.node_up(&n, NOW);
        router.answer(vec![leased_answer("ag-2", "ya29.two", NOW + 2 * HOUR)]);

        // Five minutes left, spoiled a moment ago by a turn that began ten
        // minutes before (#44174 Review 1 M3: the grace runs from the
        // spoiling, never from when the turn began): left to the next turn.
        let near = NOW + HOUR - 5 * 60_000;
        turned_at(&grants, &n, near - 10 * 60_000);
        grants.invalidate_expired_lease(&n, None, near);
        assert_eq!(leased_of(&grants, &n).spoiled_at, Some(near));
        assert!(grants.keep_up(None, &Routing::default(), &[], near).await.is_empty());
        assert!(grants.keep_up(None, &Routing::default(), &[], near + RECENT_FAILURE_MS - 1).await.is_empty());
        assert_eq!(leases(&router).len(), 1, "not asked");

        // That moment passed with no turn: leased again, unspoiled.
        let frames = grants.keep_up(None, &Routing::default(), &[], near + RECENT_FAILURE_MS).await;
        let renewed = renewed_grants(&frames, &n);
        assert!(matches!(&renewed[..], [g] if g.account == "pill-router:ag-2" && g.version > first.version), "{frames:?}");
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-2".to_owned(), "ya29.two".to_owned(), false)));
        assert_eq!(leased_of(&grants, &n).spoiled_at, None, "a fresh lease is unspoiled");

        // Within two minutes of its lapse, a turn on it a moment ago all the
        // same: leased again.
        let grants = router.grants(None, None);
        router.answer(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]);
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        grants.node_up(&n, NOW);
        router.answer(vec![leased_answer("ag-3", "ya29.three", NOW + 2 * HOUR)]);
        let close = NOW + HOUR - 90_000;
        grants.invalidate_expired_lease(&n, None, close);
        turned_at(&grants, &n, close - 1_000);
        let frames = grants.keep_up(None, &Routing::default(), &[], close).await;
        assert!(matches!(&renewed_grants(&frames, &n)[..], [g] if g.account == "pill-router:ag-3"), "{frames:?}");
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-3".to_owned(), "ya29.three".to_owned(), false)));
    }

    /// #44174 fix 4: the broker leasing the node's own token again, lapsing
    /// later (it refreshed its lease of it): the node is sent its new lapse
    /// at a new version, never left to refuse a token still good as lapsed;
    /// the lease's own fields stay, and the next turn is handed it with no
    /// call.
    #[tokio::test]
    async fn the_same_token_leased_again_lapsing_later_is_sent_at_a_new_version() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let n = node();
        let first = granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        grants.node_up(&n, NOW);
        let near = NOW + HOUR - 5 * 60_000;
        router.answer(vec![leased_answer("ag-1", "ya29.one", NOW + 2 * HOUR)]);
        let frames = grants.keep_up(None, &Routing::default(), &[], near).await;
        let renewed = renewed_grants(&frames, &n);
        assert!(matches!(&renewed[..], [g] if g.account == "pill-router:ag-1" && g.version > first.version && g.expires_at == Some(NOW + 2 * HOUR)), "{frames:?}");
        assert_eq!(token_file(&renewed[0])["token"], "ya29.one");
        let leased = leased_of(&grants, &n);
        assert_eq!((leased.expires_at, leased.fetched_at, leased.spoiled), (NOW + 2 * HOUR, NOW, false));
        assert_eq!(leased.lease.lapses_at(), Some(NOW + 2 * HOUR), "the lease as the broker gave it now");
        assert_eq!(grants.version_out(&n, "antigravity"), Some(renewed[0].version));
        assert_eq!(lock(&grants.lease_ledger).get(&(n.clone(), TurnGrant::token_digest_of("ya29.one"))).map(|e| e.expires_at), Some(NOW + 2 * HOUR));
        // Far from its new lapse: nothing asked.
        assert!(grants.keep_up(None, &Routing::default(), &[], near + 60_000).await.is_empty());
        assert_eq!(leases(&router).len(), 2);
        let next = granted_on_lease(&grants, &n, turn(THREAD, "m2"), near + 1_000).await;
        assert_eq!(next.version, renewed[0].version);
        assert_eq!(leases(&router).len(), 2, "confirmed by the renewal: no call");
    }

    /// #44174 fix 2: a node back to a restarted hub (nothing out for it)
    /// with Antigravity work is leased a lease for its node, at a new
    /// version, known in the ledger, which the upkeep keeps up and the next
    /// turn is handed with no call. Never for a node away, one a lease is out
    /// for already, one being leased for already, nor where Antigravity runs
    /// on no lease; a broker that cannot lease leaves nothing out.
    #[tokio::test]
    async fn a_node_back_to_a_restarted_hub_is_leased_for_its_antigravity_work() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let n = node();
        let model = Some("gemini-4-neon-high");
        // Away: nothing asked.
        assert!(grants.rehydrate_node_lease(&n, &Routing::default(), &[], model, NOW, NOW).await.is_none());
        assert_eq!(leases(&router).len(), 0);

        assert!(grants.node_up(&n, NOW).grant.is_none(), "nothing out");
        assert!(!grants.lease_out(&n));
        let grant = grants.rehydrate_node_lease(&n, &Routing::default(), &[], model, NOW, NOW).await.expect("leased");
        assert_eq!((grant.account.as_str(), grant.expires_at), ("pill-router:ag-1", Some(NOW + HOUR)));
        assert!(grant.version >= NOW as u64);
        assert_eq!(token_file(&grant)["token"], "ya29.one");
        assert!(grants.lease_out(&n));
        assert_eq!(spoiled_out(&grants, &n), Some(("ag-1".to_owned(), "ya29.one".to_owned(), false)));
        assert_eq!(grants.version_out(&n, "antigravity"), Some(grant.version));
        assert!(lock(&grants.lease_ledger).contains_key(&(n.clone(), TurnGrant::token_digest_of("ya29.one"))));
        let took = leases(&router);
        assert_eq!(took.len(), 1);
        assert_eq!(took[0].body["session"], format!("node:{n}"), "the node's own session");
        assert_eq!(took[0].body["model"], "gemini-4-neon-high");

        // A lease out now: never again.
        assert!(grants.rehydrate_node_lease(&n, &Routing::default(), &[], model, NOW + 1_000, NOW + 1_000).await.is_none());
        assert_eq!(leases(&router).len(), 1);
        // The next turn is handed it as it is.
        let next = granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW + 1_000).await;
        assert_eq!(next.version, grant.version);
        assert_eq!(leases(&router).len(), 1);
        // The upkeep keeps it up ahead of its lapse.
        router.answer(vec![leased_answer("ag-2", "ya29.two", NOW + 2 * HOUR)]);
        let frames = grants.keep_up(None, &Routing::default(), &[], NOW + HOUR - 5 * 60_000).await;
        assert!(matches!(&renewed_grants(&frames, &n)[..], [g] if g.account == "pill-router:ag-2"), "{frames:?}");

        // Being leased already for that node: nothing more.
        let other = NodeId::parse("nod_01JD0000000000000000000009").unwrap();
        grants.node_up(&other, NOW);
        lock(&grants.rehydrating).insert(other.clone());
        assert!(grants.rehydrate_node_lease(&other, &Routing::default(), &[], model, NOW, NOW).await.is_none());
        assert!(!grants.lease_out(&other));
        lock(&grants.rehydrating).remove(&other);
        // A broker that cannot lease: nothing out, and the mark goes.
        router.answer(vec![(503, json!({ "error": { "type": "no_eligible_account", "message": "none now" } }))]);
        assert!(grants.rehydrate_node_lease(&other, &Routing::default(), &[], model, NOW, NOW).await.is_none());
        assert!(!grants.lease_out(&other));
        assert!(lock(&grants.rehydrating).is_empty(), "the mark goes however it ends");
        // Antigravity on no lease (no broker): nothing asked.
        let none = Grants::default();
        none.node_up(&other, NOW);
        assert!(none.rehydrate_node_lease(&other, &Routing::default(), &[], model, NOW, NOW).await.is_none());
    }

    /// #44174 Review 1 M1: a turn that says the grant it ran on and failed on
    /// its node's proxy refusing that lease as lapsed spoils it only while
    /// the node still holds that very token: a newer one leased since the
    /// turn began never lapsed on the node, and is kept as it is.
    #[tokio::test]
    async fn a_lapse_said_of_an_older_token_leaves_the_nodes_newer_one() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let n = node();
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        grants.node_up(&n, NOW);
        let older = TurnGrant { account: "pill-router:ag-0".into(), token_digest: TurnGrant::token_digest_of("ya29.zero"), auth_rejected: false };
        grants.invalidate_expired_lease(&n, Some(&older), NOW + 1_000);
        let kept = leased_of(&grants, &n);
        assert!(!kept.spoiled && kept.spoiled_at.is_none() && kept.confirmed_until > 0, "{kept:?}");
        // The very token it holds: spoiled.
        let held = TurnGrant { account: "pill-router:ag-1".into(), token_digest: TurnGrant::token_digest_of("ya29.one"), auth_rejected: false };
        grants.invalidate_expired_lease(&n, Some(&held), NOW + 2_000);
        let spoiled = leased_of(&grants, &n);
        assert!(spoiled.spoiled && spoiled.spoiled_at == Some(NOW + 2_000) && spoiled.confirmed_until == 0, "{spoiled:?}");
    }

    /// #44174 Review 1 M4: a node back with a spoiled lease near its lapse
    /// is leased again at once ([`Grants::node_up`]'s `renew_due`) as the
    /// upkeep would ([`spoiled_due`]): not while a turn may be about to
    /// lease it anew (spoiled a moment ago), but once that moment has
    /// passed, or within two minutes of its lapse.
    #[tokio::test]
    async fn a_node_back_with_a_spoiled_lease_is_due_as_the_upkeep_says() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + HOUR)]).await;
        let grants = router.grants(None, None);
        let n = node();
        granted_on_lease(&grants, &n, turn(THREAD, "m1"), NOW).await;
        let near = NOW + HOUR - 5 * 60_000;
        assert!(grants.node_up(&n, near).renew_due, "unspoiled, near its lapse");
        grants.invalidate_expired_lease(&n, None, near);
        assert!(!grants.node_up(&n, near + 1_000).renew_due, "spoiled a moment ago: left to the next turn");
        assert!(grants.node_up(&n, near + RECENT_FAILURE_MS).renew_due, "that moment passed with no turn");
        let close = NOW + HOUR - 90_000;
        grants.invalidate_expired_lease(&n, None, close);
        assert!(grants.node_up(&n, close).renew_due, "within two minutes of its lapse");
        assert!(!grants.node_up(&n, NOW + 1_000).renew_due, "far from its lapse");
    }

    /// #44174 Review 1 M2: a lease leased for a node back to a restarted hub
    /// keeps when its work last ran a turn, so the upkeep's idle bound is
    /// never started afresh by a reconnect: work idle for nearly the whole
    /// bound is taken back once it is past, not a whole bound later.
    #[tokio::test]
    async fn a_lease_leased_for_a_node_back_keeps_its_works_last_turn() {
        let router = Router::start(vec![leased_answer("ag-1", "ya29.one", NOW + 20 * HOUR)]).await;
        let grants = router.grants(None, None);
        let n = node();
        grants.node_up(&n, NOW);
        let last = NOW - KEEP_AFTER_TURN_MS + HOUR;
        grants.rehydrate_node_lease(&n, &Routing::default(), &[], Some("gemini-4-neon-high"), last, NOW).await.expect("leased");
        assert_eq!(lock(&grants.out).get(&(n.clone(), "antigravity".into())).map(|sent| sent.last_turn), Some(last));
        let frames = grants.keep_up(None, &Routing::default(), &[], NOW + HOUR + 1).await;
        assert!(frames.iter().any(|(at, f)| at == &n && matches!(f, HubFrame::Grant(g) if g.revoked)), "taken back once idle past the bound: {frames:?}");
        // One said later than now is held to now.
        let other = NodeId::parse("nod_01JD0000000000000000000009").unwrap();
        grants.node_up(&other, NOW);
        grants.rehydrate_node_lease(&other, &Routing::default(), &[], Some("gemini-4-neon-high"), NOW + HOUR, NOW).await.expect("leased");
        assert_eq!(lock(&grants.out).get(&(other.clone(), "antigravity".into())).map(|sent| sent.last_turn), Some(NOW));
    }

    /// #44174 Review 1 P2-1: a broker that cannot lease a node's lease as
    /// it comes back (at its limit, saying how long to wait; unavailable;
    /// leasing one that would not do) is not asked again that way before
    /// the wait is over: what it said, else 60s doubling up to 8m. A lease
    /// leased then lets the wait go; so does the node welcomed again, and
    /// a lease a turn leases.
    #[tokio::test]
    async fn a_node_back_is_not_leased_for_again_before_the_brokers_wait() {
        let model = Some("gemini-4-neon-high");
        let router = Router::start(vec![(429, json!({ "__retry_after": 120, "error": { "type": "rate_limit_error", "message": "slow down" } }))]).await;
        let grants = router.grants(None, None);
        let n = node();
        grants.node_up(&n, NOW);
        assert!(grants.may_rehydrate(&n, NOW));
        assert!(grants.rehydrate_node_lease(&n, &Routing::default(), &[], model, NOW, NOW).await.is_none());
        assert_eq!(leases(&router).len(), 1);
        // Within what it said to wait: not asked, whatever the frames.
        for at in [NOW + 1, NOW + 60_000, NOW + 120_000 - 1] {
            assert!(!grants.may_rehydrate(&n, at), "{at}");
            assert!(grants.rehydrate_node_lease(&n, &Routing::default(), &[], model, at, at).await.is_none());
        }
        assert_eq!(leases(&router).len(), 1, "asked once until its wait is over");
        // Past it: asked again; unavailable, with no wait said, it waits
        // twice the least, the second failure in a row.
        router.answer(vec![(503, json!({ "error": { "type": "overloaded_error", "message": "busy" } }))]);
        let second = NOW + 120_000;
        assert!(grants.may_rehydrate(&n, second));
        assert!(grants.rehydrate_node_lease(&n, &Routing::default(), &[], model, second, second).await.is_none());
        assert_eq!(leases(&router).len(), 2);
        assert!(!grants.may_rehydrate(&n, second + 2 * RENEW_BACKOFF_MS - 1));
        assert!(grants.rehydrate_node_lease(&n, &Routing::default(), &[], model, second + 2 * RENEW_BACKOFF_MS - 1, second + 2 * RENEW_BACKOFF_MS - 1).await.is_none());
        assert_eq!(leases(&router).len(), 2);
        // A lease that would not do (lapsing too soon): a failure too.
        let third = second + 2 * RENEW_BACKOFF_MS;
        router.answer(vec![leased_answer("ag-1", "ya29.short", third + 60_000)]);
        assert!(grants.rehydrate_node_lease(&n, &Routing::default(), &[], model, third, third).await.is_none());
        assert_eq!(leases(&router).len(), 3);
        assert!(!grants.lease_out(&n));
        assert!(!grants.may_rehydrate(&n, third + 4 * RENEW_BACKOFF_MS - 1), "the third in a row: four times the least");
        // Past it, leased: the wait is let go.
        let fourth = third + 4 * RENEW_BACKOFF_MS;
        router.answer(vec![leased_answer("ag-1", "ya29.one", fourth + HOUR)]);
        assert!(grants.rehydrate_node_lease(&n, &Routing::default(), &[], model, fourth, fourth).await.is_some());
        assert_eq!(leases(&router).len(), 4);
        assert!(!lock(&grants.rehydrate_backoff).contains_key(&n));

        // The wait never grows past the most, and goes as the node is
        // welcomed again.
        let other = NodeId::parse("nod_01JD0000000000000000000009").unwrap();
        grants.node_up(&other, NOW);
        for failures in 0..12 {
            grants.rehydrate_later(&other, None, NOW);
            assert!(lock(&grants.rehydrate_backoff)[&other].after - NOW <= RENEW_BACKOFF_MOST_MS, "{failures}");
        }
        assert_eq!(lock(&grants.rehydrate_backoff)[&other].after - NOW, RENEW_BACKOFF_MOST_MS);
        assert!(!grants.may_rehydrate(&other, NOW + 1));
        grants.node_welcomed(&other, "1.0.0");
        assert!(grants.may_rehydrate(&other, NOW + 1), "welcomed again: asked at once");
        // And as a turn leases one for the node.
        grants.rehydrate_later(&other, None, NOW);
        router.answer(vec![leased_answer("ag-1", "ya29.turn", NOW + HOUR)]);
        granted_on_lease(&grants, &other, turn(THREAD, "m1"), NOW).await;
        assert!(!lock(&grants.rehydrate_backoff).contains_key(&other), "a turn's lease lets the wait go");
    }

    /// #44174 Review 1 m1: a node's lease taken back (it slept, idled, a
    /// turn was refused) is never leased for it as it says it holds work
    /// until it is welcomed again: not asked of the broker, and one being
    /// leased as it was taken back is never put out behind that.
    #[tokio::test]
    async fn a_lease_taken_back_is_never_leased_again_for_a_node_back() {
        let model = Some("gemini-4-neon-high");
        let mut slow = leased_answer("ag-1", "ya29.slow", NOW + HOUR);
        slow.1["__delay_ms"] = json!(400);
        let router = Router::start(vec![slow]).await;
        let grants = Arc::new(router.grants(None, None));
        let n = node();
        grants.node_up(&n, NOW);
        grants.take_back(&(n.clone(), "antigravity".to_owned()), None);
        assert!(!grants.may_rehydrate(&n, NOW));
        assert!(grants.rehydrate_node_lease(&n, &Routing::default(), &[], model, NOW, NOW).await.is_none());
        assert!(leases(&router).is_empty(), "never asked");

        // Taken back while the broker is asked: nothing put out.
        grants.node_welcomed(&n, "1.0.0");
        let leasing = {
            let grants = grants.clone();
            let n = n.clone();
            tokio::spawn(async move { grants.rehydrate_node_lease(&n, &Routing::default(), &[], model, NOW, NOW).await })
        };
        for _ in 0..200 {
            if !leases(&router).is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(leases(&router).len(), 1, "asked");
        assert!(!grants.may_rehydrate(&n, NOW), "being leased already");
        grants.take_back(&(n.clone(), "antigravity".to_owned()), None);
        assert!(leasing.await.unwrap().is_none());
        assert!(!grants.lease_out(&n), "never out behind the take-back");
        assert!(lock(&grants.rehydrating).is_empty());
    }

    /// #44174 residuals Review 2 r1: a node whose grants are being taken
    /// back as it goes to sleep, from the plan to its end (confirmed or
    /// not), is never leased for as it says it holds work: not asked of the
    /// broker, and one being leased as the plan is made is never put out
    /// behind it, though nothing was out to plan (the hub restarted) and
    /// the take-back is not yet confirmed (nor ever is). Two take-backs
    /// under way at once hold it off until both end.
    #[tokio::test]
    async fn a_node_whose_grants_are_being_taken_back_is_never_leased_for_as_it_comes_back() {
        let model = Some("gemini-4-neon-high");
        let mut slow = leased_answer("ag-1", "ya29.slow", NOW + HOUR);
        slow.1["__delay_ms"] = json!(400);
        let router = Router::start(vec![slow]).await;
        let grants = Arc::new(router.grants(None, None));
        let n = node();
        let other = NodeId::parse("nod_01JD0000000000000000000002").unwrap();
        grants.node_up(&n, NOW);
        grants.node_up(&other, NOW);

        // Planned: held off until it ends, confirmed or not.
        let plan = grants.plan_revoke_node(&n);
        assert!(plan.harnesses_out().is_empty(), "nothing out to plan");
        assert!(grants.revoking(&n) && !grants.revoking(&other));
        assert!(!grants.may_rehydrate(&n, NOW));
        assert!(grants.may_rehydrate(&other, NOW), "another node's");
        assert!(grants.rehydrate_node_lease(&n, &Routing::default(), &[], model, NOW, NOW).await.is_none());
        assert!(leases(&router).is_empty(), "never asked");
        grants.revoke_ended(&n);
        assert!(!grants.revoking(&n));
        assert!(grants.may_rehydrate(&n, NOW), "unconfirmed and ended: as it was");

        // Planned while the broker is asked: nothing put out, unconfirmed.
        let leasing = {
            let grants = grants.clone();
            let n = n.clone();
            tokio::spawn(async move { grants.rehydrate_node_lease(&n, &Routing::default(), &[], model, NOW, NOW).await })
        };
        for _ in 0..200 {
            if !leases(&router).is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(leases(&router).len(), 1, "asked");
        let plan = grants.plan_revoke_node(&n);
        assert!(leasing.await.unwrap().is_none(), "never put out behind the plan");
        assert!(!grants.lease_out(&n));
        assert!(lock(&grants.taken_back).is_empty(), "nothing marked: not confirmed");

        // Confirmed: marked taken back under `out`, and still held off by
        // the plan until it ends; then by the mark, until welcomed again.
        grants.confirm_revoked(&n, &plan);
        assert!(grants.lease_taken_back(&n));
        assert!(grants.revoking(&n));
        grants.revoke_ended(&n);
        assert!(!grants.revoking(&n));
        assert!(!grants.may_rehydrate(&n, NOW), "taken back");
        assert!(grants.rehydrate_node_lease(&n, &Routing::default(), &[], model, NOW, NOW).await.is_none());
        assert_eq!(leases(&router).len(), 1, "never asked again");
        grants.node_welcomed(&n, "1.0.0");
        assert!(grants.may_rehydrate(&n, NOW), "welcomed again");

        // Two at once (a member's stop past its wait, beside a sleep):
        // held off until both end. Forgotten with the node.
        let _ = grants.plan_revoke_node(&n);
        let _ = grants.plan_revoke_node(&n);
        grants.revoke_ended(&n);
        assert!(grants.revoking(&n), "one still under way");
        assert!(!grants.may_rehydrate(&n, NOW));
        grants.revoke_ended(&n);
        assert!(grants.may_rehydrate(&n, NOW));
        let _ = grants.plan_revoke_node(&n);
        grants.forget_node(&n);
        assert!(!grants.revoking(&n));
        grants.revoke_ended(&n);
        assert!(!grants.revoking(&n), "an end after the node was forgotten is nothing");
    }
}
